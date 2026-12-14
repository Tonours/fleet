//! One newline-JSON request over a unix socket (blocking `std` implementation).

use crate::errno;
use serde_json::Value;
use socket2::{Domain, SockAddr, Socket, Type};
use std::fmt;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

pub const DEFAULT_TIMEOUT_MS: u64 = 5000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientError {
    /// The socket is absent or refused the connection (`UnreachableError`).
    Unreachable(String),
    /// A socket wait exceeded its deadline.
    Timeout(String),
    /// Any other connect, I/O or protocol failure.
    Failed(String),
}

impl ClientError {
    pub fn is_unreachable(&self) -> bool {
        matches!(self, Self::Unreachable(_))
    }
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(message) | Self::Timeout(message) | Self::Failed(message) => {
                f.write_str(message)
            }
        }
    }
}

impl std::error::Error for ClientError {}

fn failure(error: &io::Error, timeout_ms: u64) -> ClientError {
    match error.kind() {
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => {
            ClientError::Timeout(format!("no answer within {timeout_ms} ms"))
        }
        _ => ClientError::Failed(error.to_string()),
    }
}

fn socket_io<T>(
    stream: &mut UnixStream,
    interest: libc::c_short,
    deadline: Instant,
    mut operation: impl FnMut(&mut UnixStream) -> io::Result<T>,
) -> io::Result<T> {
    let mut descriptor = libc::pollfd {
        fd: stream.as_raw_fd(),
        events: interest,
        revents: 0,
    };
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let timeout = remaining
            .as_nanos()
            .div_ceil(1_000_000)
            .min(i32::MAX as u128) as i32;
        // SAFETY: the stream owns the descriptor throughout the call, and the
        // kernel may write the revents field of this single initialized pollfd.
        match unsafe { libc::poll(&mut descriptor, 1, timeout) } {
            -1 => {
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    return Err(error);
                }
            }
            0 => continue,
            _ => {
                if Instant::now() >= deadline {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                match operation(stream) {
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                        ) =>
                    {
                        continue;
                    }
                    result => return result,
                }
            }
        }
    }
}

/// Send `body` as one JSON line and return the first answer line, parsed.
/// `timeout_ms` bounds the connection, write and reply.
pub fn request(socket_path: &Path, body: &Value, timeout_ms: u64) -> Result<Value, ClientError> {
    let budget = Duration::from_millis(timeout_ms.max(1));
    let deadline = Instant::now() + budget;
    let connect = || {
        let address = SockAddr::unix(socket_path)?;
        let socket = Socket::new(Domain::UNIX, Type::STREAM, None)?;
        socket.connect_timeout(&address, budget)?;
        Ok::<UnixStream, io::Error>(socket.into())
    };
    let mut stream = connect().map_err(|error| {
        let message = errno::connect_message(&error, &socket_path.to_string_lossy());
        match error.raw_os_error() {
            Some(libc::ECONNREFUSED)
                if socket_path
                    .metadata()
                    .is_ok_and(|meta| !meta.file_type().is_socket()) =>
            {
                ClientError::Failed(message)
            }
            Some(libc::ENOENT | libc::ECONNREFUSED) => ClientError::Unreachable(message),
            _ if error.kind() == io::ErrorKind::TimedOut => failure(&error, timeout_ms),
            _ => ClientError::Failed(message),
        }
    })?;
    stream
        .set_nonblocking(true)
        .map_err(|error| failure(&error, timeout_ms))?;
    let line = format!("{body}\n");
    let mut outgoing = line.as_bytes();
    while !outgoing.is_empty() {
        let written = socket_io(&mut stream, libc::POLLOUT, deadline, |stream| {
            stream.write(outgoing)
        })
        .map_err(|error| failure(&error, timeout_ms))?;
        if written == 0 {
            return Err(ClientError::Failed(
                "connection closed while writing".into(),
            ));
        }
        outgoing = &outgoing[written..];
    }
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let read = socket_io(&mut stream, libc::POLLIN, deadline, |stream| {
            stream.read(&mut chunk)
        })
        .map_err(|error| failure(&error, timeout_ms))?;
        if read == 0 {
            return Err(ClientError::Failed("connection closed".to_string()));
        }
        let start = buffer.len();
        buffer.extend_from_slice(&chunk[..read]);
        if let Some(offset) = chunk[..read].iter().position(|byte| *byte == b'\n') {
            let line = String::from_utf8_lossy(&buffer[..start + offset]);
            return serde_json::from_str(&line)
                .map_err(|error| ClientError::Failed(error.to_string()));
        }
    }
}
