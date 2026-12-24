//! Raw, tracked commands for native workflows. No model arguments or output parser.

use super::run::{AbortSignal, ProcessScanner, Tracker, terminate};
use crate::peer::native::{self, ProcessTable};
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::Stdio;
use std::rc::Rc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Complete,
    Interrupted,
    Timeout,
    OutputTooLarge,
    SpawnFailed,
}

#[derive(Debug)]
pub struct Exit {
    pub outcome: Outcome,
    pub code: Option<i32>,
    pub signal: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Exit {
    pub fn success(&self) -> bool {
        self.outcome == Outcome::Complete && self.code == Some(0) && self.signal.is_none()
    }
    pub fn text(&self) -> String {
        format!(
            "{}\n{}",
            String::from_utf8_lossy(&self.stdout),
            String::from_utf8_lossy(&self.stderr)
        )
    }
    pub fn reproduced(&self, marker: &str) -> bool {
        self.outcome == Outcome::Complete
            && self.signal.is_none()
            && self.code.is_some_and(|code| (1..=125).contains(&code))
            && self.text().contains(marker)
    }
}

pub struct Options {
    pub binary: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    pub input: Option<Vec<u8>>,
    pub timeout_ms: u64,
    pub max_bytes: usize,
    pub signal: Rc<AbortSignal>,
    /// What the kernel must hold the command to. Without it, no spawn.
    pub fence: Option<fn(&mut std::process::Command)>,
    pub table: Rc<dyn ProcessTable>,
    pub scanner: Rc<ProcessScanner>,
    #[allow(clippy::type_complexity)]
    pub on_spawn: Box<dyn Fn(&Rc<Tracker>) -> Result<(), String>>,
}

struct KillOnDrop(Rc<Tracker>);
impl Drop for KillOnDrop {
    fn drop(&mut self) {
        self.0.signal(libc::SIGKILL);
    }
}

pub async fn run(options: Options) -> Result<Exit, String> {
    let mut command = Command::new(&options.binary);
    command
        .args(&options.args)
        .current_dir(&options.cwd)
        .env_clear()
        .envs(options.env.iter().cloned())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    native::detach_session(command.as_std_mut());
    if let Some(fence) = options.fence {
        fence(command.as_std_mut());
    }
    let mut child = match crate::exec::spawn(&mut command).await {
        Ok(child) => child,
        Err(error) => {
            return Ok(Exit {
                outcome: Outcome::SpawnFailed,
                code: None,
                signal: None,
                stdout: Vec::new(),
                stderr: error.to_string().into_bytes(),
            });
        }
    };
    let pid = child.id().ok_or("command has no pid")? as i32;
    let tracker = Rc::new(Tracker::detached_child(Rc::clone(&options.table), pid));
    let _kill = KillOnDrop(Rc::clone(&tracker));
    if tracker.root_started_at_ms().is_none() {
        let _ = native::kill(-pid, libc::SIGKILL);
        let _ = child.wait().await;
        return Err("cannot establish command process identity".into());
    }
    if let Err(error) = (options.on_spawn)(&tracker) {
        tracker.signal(libc::SIGKILL);
        let _ = child.wait().await;
        return Err(error);
    }
    let _scanning = options.scanner.add(Rc::clone(&tracker));
    let mut input = child.stdin.take();
    let bytes = options.input.unwrap_or_default();
    let writing = async move {
        if let Some(mut stdin) = input.take() {
            let _ = stdin.write_all(&bytes).await;
        }
    };
    tokio::pin!(writing);
    let mut feeding = true;
    let mut stdout = child.stdout.take().ok_or("command stdout unavailable")?;
    let mut stderr = child.stderr.take().ok_or("command stderr unavailable")?;
    let mut out = Vec::new();
    let mut err = Vec::new();
    let (mut out_open, mut err_open) = (true, true);
    let mut out_chunk = vec![0; 16384];
    let mut err_chunk = vec![0; 16384];
    let mut status = None;
    let mut outcome = Outcome::Complete;
    let deadline = tokio::time::sleep(Duration::from_millis(options.timeout_ms));
    tokio::pin!(deadline);
    let mut drain = None;
    while status.is_none() || out_open || err_open {
        tokio::select! {
            biased;
            () = options.signal.wait_aborted(), if outcome == Outcome::Complete => {
                outcome = Outcome::Interrupted;
                terminate(Rc::clone(&tracker), 200, |tree| tree.survivors().is_empty()).await;
            }
            () = &mut deadline, if outcome == Outcome::Complete => {
                outcome = Outcome::Timeout;
                terminate(Rc::clone(&tracker), 200, |tree| tree.survivors().is_empty()).await;
            }
            result = child.wait(), if status.is_none() => {
                status = Some(result);
                tracker.signal(libc::SIGKILL);
                drain = Some(tokio::time::Instant::now() + Duration::from_millis(1000));
            }
            () = &mut writing, if feeding => feeding = false,
            read = stdout.read(&mut out_chunk), if out_open => {
                let n = read.unwrap_or(0);
                out_open = n > 0;
                if out.len() + err.len() + n > options.max_bytes {
                    outcome = Outcome::OutputTooLarge;
                    tracker.signal(libc::SIGKILL);
                } else { out.extend_from_slice(&out_chunk[..n]); }
            }
            read = stderr.read(&mut err_chunk), if err_open => {
                let n = read.unwrap_or(0);
                err_open = n > 0;
                if out.len() + err.len() + n > options.max_bytes {
                    outcome = Outcome::OutputTooLarge;
                    tracker.signal(libc::SIGKILL);
                } else { err.extend_from_slice(&err_chunk[..n]); }
            }
            () = async { if let Some(at) = drain { tokio::time::sleep_until(at).await; } else { std::future::pending::<()>().await; } }, if drain.is_some() => {
                out_open = false;
                err_open = false;
            }
        }
    }
    tracker.signal(libc::SIGKILL);
    let (code, signal) = match status {
        Some(Ok(status)) => (status.code(), status.signal()),
        _ => (None, None),
    };
    Ok(Exit {
        outcome,
        code,
        signal,
        stdout: out,
        stderr: err,
    })
}
