//! Node's `child_process.execFile` for `tokio`: spawn, collect bounded
//! stdout and stderr, kill on a deadline, and report failures the way Node's
//! error does (code, killed, signal, `Command failed: ...` message). Shared
//! by `harness::run::read_command` and `herdr::cli`.

use crate::errno;
use std::future::{Future, poll_fn};
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::Stdio;
use std::task::Poll;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{ChildStdin, Command};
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
    let mut child = command.spawn().map_err(|error| ExecError::Spawn {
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
