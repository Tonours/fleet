//! Node's `child_process.execFile` for `tokio`: spawn, collect bounded
//! stdout and stderr, kill on a deadline, and report failures the way Node's
//! error does (code, killed, signal, `Command failed: ...` message). Shared
//! by `harness::run::read_command` and `herdr::cli`.

use crate::errno;
use std::future::{Future, poll_fn};
use std::io;
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::Stdio;
use std::task::Poll;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, Command};
use tokio::time::sleep;

#[derive(Debug, Default)]
pub(crate) struct ExecOptions {
    pub health: Option<crate::health::Recorder>,
    pub timeout_ms: u64,
    pub max_buffer: usize,
    pub cwd: Option<PathBuf>,
    /// The whole environment of the child; `None` inherits (Node's `env`).
    pub env: Option<Vec<(String, String)>>,
    /// Removed from that environment, inherited or not.
    pub unset: &'static [&'static str],
    /// Bytes written to the child's stdin while its output is read, then
    /// the pipe is closed; `None` leaves stdin open and unused.
    pub stdin: Option<Vec<u8>>,
}

#[derive(Debug)]
pub(crate) struct ExecOutput {
    pub stdout: String,
}

#[derive(Debug)]
pub(crate) enum ExecError {
    /// The process did not start; `message` is Node's `spawn x ENOENT`.
    Spawn { message: String },
    /// stdout or stderr went over `max_buffer`; the child was killed.
    MaxBuffer,
    /// The deadline passed; the child was killed.
    Killed,
    /// The child ran and failed: `code` is its exit code, `signal` the
    /// signal that ended it.
    Exited {
        code: Option<i32>,
        signal: Option<String>,
        message: String,
        stdout: String,
        stderr: String,
    },
}

const ARG_CHARS: usize = 80;

/// Starts `command`. Linux refuses to run a file that any process still has
/// open for writing, and a process forked while that file was written keeps it
/// open until its own exec: that refusal is tried again for a tenth of a second.
pub(crate) async fn spawn(command: &mut Command) -> io::Result<Child> {
    let until = Instant::now() + Duration::from_millis(100);
    loop {
        match command.spawn() {
            Err(error)
                if cfg!(target_os = "linux")
                    && error.kind() == io::ErrorKind::ExecutableFileBusy
                    && Instant::now() < until =>
            {
                sleep(Duration::from_millis(2)).await;
            }
            started => return started,
        }
    }
}

pub(crate) fn command_line(binary: &str, args: &[String]) -> String {
    std::iter::once(binary)
        .chain(args.iter().map(String::as_str))
        .map(|arg| {
            let line = arg.lines().next().unwrap_or_default();
            if line.len() == arg.len() && arg.chars().count() <= ARG_CHARS {
                arg.to_string()
            } else {
                format!("{}…", line.chars().take(ARG_CHARS).collect::<String>())
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Read into `buffer`; `Ok(false)` at end of file.
async fn read_some<R: AsyncReadExt + Unpin>(reader: &mut R, buffer: &mut Vec<u8>) -> bool {
    reader.read_buf(buffer).await.is_ok_and(|read| read > 0)
}

/// Write some of `bytes` to the child's stdin; `None` when the pipe is gone.
async fn write_some(stdin: &mut Option<ChildStdin>, bytes: &[u8]) -> Option<usize> {
    stdin.as_mut()?.write(bytes).await.ok()
}

pub(crate) async fn exec_file(
    binary: &str,
    args: &[String],
    options: &ExecOptions,
) -> Result<ExecOutput, ExecError> {
    let span = options.health.as_ref().map(|health| health.command(binary));
    let result = exec_file_inner(binary, args, options).await;
    if let Some(span) = span {
        span.finish(match &result {
            Ok(_) => crate::health::Outcome::Ok,
            Err(ExecError::Killed) => crate::health::Outcome::Timeout,
            Err(_) => crate::health::Outcome::Failed,
        });
    }
    result
}

async fn exec_file_inner(
    binary: &str,
    args: &[String],
    options: &ExecOptions,
) -> Result<ExecOutput, ExecError> {
    let mut command = Command::new(binary);
    command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(cwd) = &options.cwd {
        command.current_dir(cwd);
    }
    if let Some(env) = &options.env {
        command.env_clear();
        command.envs(env.iter().map(|(key, value)| (key, value)));
    }
    for name in options.unset {
        command.env_remove(name);
    }
    let mut child = spawn(&mut command)
        .await
        .map_err(|error| ExecError::Spawn {
            message: errno::code_name(&error).map_or_else(
                || error.to_string(),
                |code| format!("spawn {binary} {code}"),
            ),
        })?;
    // Node leaves the child's stdin open and unused; keep it open too, unless
    // there is input: that is written in the loop below, then the pipe closed.
    let mut stdin = child.stdin.take();
    let mut unsent: &[u8] = options.stdin.as_deref().unwrap_or_default();
    let feeding = options.stdin.is_some();
    if feeding && unsent.is_empty() {
        stdin = None;
    }
    let (Some(mut stdout), Some(mut stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return Err(ExecError::Killed);
    };
    let mut out = Vec::new();
    let mut err = Vec::new();
    let (mut out_open, mut err_open) = (true, true);
    let mut status = None;
    let (mut killed, mut exceeded) = (false, false);
    let deadline = sleep(Duration::from_millis(options.timeout_ms));
    tokio::pin!(deadline);
    while status.is_none() || out_open || err_open {
        tokio::select! {
            more = read_some(&mut stdout, &mut out), if out_open => {
                out_open = more;
                if out.len() > options.max_buffer {
                    out.truncate(options.max_buffer);
                    exceeded = true;
                    let _ = child.start_kill();
                }
            }
            more = read_some(&mut stderr, &mut err), if err_open => {
                err_open = more;
                if err.len() > options.max_buffer {
                    err.truncate(options.max_buffer);
                    exceeded = true;
                    let _ = child.start_kill();
                }
            }
            wrote = write_some(&mut stdin, unsent), if feeding && stdin.is_some() => {
                // A failed write: the child closed its stdin, stop writing.
                match wrote {
                    Some(count) if count > 0 => {
                        unsent = &unsent[count..];
                        if unsent.is_empty() {
                            stdin = None;
                        }
                    }
                    _ => stdin = None,
                }
            }
            waited = child.wait(), if status.is_none() => {
                status = Some(waited);
            }
            () = &mut deadline, if !killed => {
                killed = true;
                // Descendants may keep either pipe open after the direct child
                // exits. Stop collecting at the original deadline.
                out_open = false;
                err_open = false;
                stdin = None;
                if status.is_none() {
                    let _ = child.start_kill();
                }
            }
        }
    }
    let stdout = String::from_utf8_lossy(&out).into_owned();
    let stderr = String::from_utf8_lossy(&err).into_owned();
    if exceeded {
        return Err(ExecError::MaxBuffer);
    }
    if killed {
        return Err(ExecError::Killed);
    }
    match status {
        Some(Ok(status)) if status.success() => Ok(ExecOutput { stdout }),
        Some(Ok(status)) => Err(ExecError::Exited {
            code: status.code(),
            signal: status.signal().map(errno::signal_name),
            message: format!("Command failed: {}\n{stderr}", command_line(binary, args)),
            stdout,
            stderr,
        }),
        Some(Err(error)) => Err(ExecError::Exited {
            code: None,
            signal: None,
            message: error.to_string(),
            stdout,
            stderr,
        }),
        None => Err(ExecError::Killed),
    }
}

/// `Promise.allSettled` over futures of one type: poll them all on the
/// current task and return their outputs in order.
pub(crate) async fn join_all<F: Future>(futures: Vec<F>) -> Vec<F::Output> {
    let mut pending: Vec<Pin<Box<F>>> = futures.into_iter().map(Box::pin).collect();
    let mut outputs: Vec<Option<F::Output>> = pending.iter().map(|_| None).collect();
    poll_fn(|context| {
        let mut done = true;
        for (future, output) in pending.iter_mut().zip(outputs.iter_mut()) {
            if output.is_some() {
                continue;
            }
            match future.as_mut().poll(context) {
                Poll::Ready(value) => *output = Some(value),
                Poll::Pending => done = false,
            }
        }
        if done { Poll::Ready(()) } else { Poll::Pending }
    })
    .await;
    outputs.into_iter().flatten().collect()
}

/// Wraps `value` in single quotes so a POSIX shell reads it as one word.
pub(crate) fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::{ExecError, ExecOptions, exec_file};
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    use std::time::Duration;

    #[tokio::test(flavor = "current_thread")]
    async fn a_program_still_open_for_writing_runs_once_it_is_closed() {
        let dir = tempfile::tempdir().expect("folder");
        let program = dir.path().join("program");
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o700)
            .open(&program)
            .expect("program");
        file.write_all(b"#!/bin/sh\necho ran\n").expect("write");
        let binary = program.to_string_lossy();
        let options = ExecOptions {
            timeout_ms: 5000,
            max_buffer: 1024,
            ..ExecOptions::default()
        };
        let refused = exec_file(&binary, &[], &options).await;
        assert!(
            matches!(&refused, Err(ExecError::Spawn { message }) if message.contains("busy")),
            "{refused:?}"
        );
        let writer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            drop(file);
        });
        let ran = exec_file(&binary, &[], &options).await.expect("run");
        assert_eq!(ran.stdout, "ran\n");
        writer.join().expect("writer");
    }
}
