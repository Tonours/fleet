//! A relay's plan adversary, shown while it runs: its output goes to a private
//! log beside the thread folder, followed in a tab of the thread's workspace.
//! The adversary stays a one-shot of the daemon. The tab only reads the log,
//! and nothing here fails the run.

use crate::config::schema::HarnessKind;
use crate::exec::shell_quote;
use crate::runtime::{PaneRuntime, RuntimeError, code as runtime_code};
use serde_json::Value;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::time::{Duration, Instant};

const COMMAND_CHARS: usize = 200;
const SHELL_READY: Duration = Duration::from_secs(10);
const SHELL_READY_POLL: Duration = Duration::from_millis(200);

/// Follows the log `$1` until its closing line, the end of daemon `$2` or the
/// log's removal, then gives the pane back to its shell: the reaper closes a
/// tab left on an idle shell. No single quote: some shells the line is typed
/// in, such as fish, do not read the quoting of one as `sh` does.
const FOLLOW: &str = r#"clear; tail -n +1 -f "$1" & t=$!; trap "kill $t 2>/dev/null" EXIT; trap exit INT TERM HUP; while [ -f "$1" ] && kill -0 "$2" 2>/dev/null; do case "$(tail -n 1 "$1")" in "== end: "*) sleep 1; break;; esac; sleep 1; done"#;

pub fn log_path(dir: &str) -> String {
    format!("{dir}.adversary.log")
}

pub struct AdversaryLog {
    file: File,
    kind: HarnessKind,
}

impl AdversaryLog {
    /// Starts the log over. The old file is removed rather than truncated, so
    /// a link left at `path` is never written through.
    pub fn create(path: &str, kind: HarnessKind, title: &str) -> std::io::Result<Self> {
        if let Err(error) = fs::remove_file(path)
            && error.kind() != ErrorKind::NotFound
        {
            return Err(error);
        }
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?;
        writeln!(file, "== {}", printable(title))?;
        Ok(Self { file, kind })
    }

    /// Adds what one line of the harness's JSON output shows, if anything.
    pub fn line(&mut self, line: &str) -> std::io::Result<()> {
        match render(self.kind, line) {
            Some(text) => self.file.write_all(text.as_bytes()),
            None => Ok(()),
        }
    }

    pub fn end(&mut self, outcome: &str) -> std::io::Result<()> {
        let outcome = printable(outcome).replace('\n', " ");
        writeln!(self.file, "\n== end: {outcome}")
    }
}

/// The agent's messages and the commands it starts, indented so that none
/// reads as the log's own closing line. A tool's output is left out.
fn render(kind: HarnessKind, line: &str) -> Option<String> {
    let event: Value = serde_json::from_str(line).ok()?;
    let mut shown = String::new();
    match kind {
        HarnessKind::Codex => {
            let item = &event["item"];
            match (event["type"].as_str()?, item["type"].as_str()?) {
                ("item.completed", "agent_message") => say(&mut shown, &item["text"]),
                ("item.started", "command_execution") => {
                    run(&mut shown, item["command"].as_str().unwrap_or_default());
                }
                _ => {}
            }
        }
        HarnessKind::Pi | HarnessKind::Claude => {
            let message = &event["message"];
            let whole = match kind {
                HarnessKind::Pi => event["type"] == "message_end" && message["role"] == "assistant",
                _ => event["type"] == "assistant",
            };
            if !whole {
                return None;
            }
            for part in message["content"].as_array()? {
                let input = match part["type"].as_str() {
                    Some("text") => {
                        say(&mut shown, &part["text"]);
                        continue;
                    }
                    Some("toolCall") => &part["arguments"],
                    Some("tool_use") => &part["input"],
                    _ => continue,
                };
                let name = part["name"].as_str().unwrap_or("tool");
                run(&mut shown, &format!("{name} {input}"));
            }
        }
    }
    (!shown.is_empty()).then_some(shown)
}

fn say(shown: &mut String, text: &Value) {
    let text = printable(text.as_str().unwrap_or_default());
    if text.trim().is_empty() {
        return;
    }
    shown.push('\n');
    for line in text.trim_end().lines() {
        shown.push_str("  ");
        shown.push_str(line);
        shown.push('\n');
    }
}

fn run(shown: &mut String, command: &str) {
    let command = printable(command).replace('\n', " ");
    shown.push_str("  $ ");
    shown.extend(command.chars().take(COMMAND_CHARS));
    if command.chars().nth(COMMAND_CHARS).is_some() {
        shown.push('…');
    }
    shown.push('\n');
}

/// Without the control characters that would drive the terminal.
fn printable(text: &str) -> String {
    text.chars()
        .filter(|char| matches!(char, '\n' | '\t') || !char.is_control())
        .collect()
}

/// Opens a tab of `workspace_id` that follows `log` until the run ends or
/// `daemon_pid` dies.
pub async fn open_tab(
    herdr: &dyn PaneRuntime,
    workspace_id: &str,
    cwd: &str,
    label: &str,
    log: &str,
    daemon_pid: u32,
) -> Result<String, RuntimeError> {
    let line = format!(
        "sh -c {} fleet-adversary {} {daemon_pid}",
        shell_quote(FOLLOW),
        shell_quote(log)
    );
    let tab = herdr.tab_create(workspace_id, cwd, label, &[]).await?;
    let deadline = Instant::now() + SHELL_READY;
    loop {
        match herdr.pane_run(&tab.pane_id, &line).await {
            Ok(()) => return Ok(tab.tab_id),
            Err(error) if error.code != runtime_code::PANE_BUSY || Instant::now() >= deadline => {
                return Err(error);
            }
            Err(_) => tokio::time::sleep(SHELL_READY_POLL).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_messages_and_commands_of_each_harness() {
        let codex = |line| render(HarnessKind::Codex, line);
        assert_eq!(
            codex(
                r#"{"type":"item.completed","item":{"type":"agent_message","text":"a\n== end: ok"}}"#
            ),
            Some("\n  a\n  == end: ok\n".to_string())
        );
        assert_eq!(
            codex(
                r#"{"type":"item.started","item":{"type":"command_execution","command":"cat a.txt"}}"#
            ),
            Some("  $ cat a.txt\n".to_string())
        );
        assert_eq!(
            codex(
                r#"{"type":"item.completed","item":{"type":"command_execution","command":"cat a.txt","aggregated_output":"secret"}}"#
            ),
            None
        );
        assert_eq!(codex(r#"{"type":"turn.started"}"#), None);
        assert_eq!(codex("not json"), None);
        assert_eq!(
            render(
                HarnessKind::Pi,
                r#"{"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":"Reading."},{"type":"toolCall","name":"read","arguments":{"path":"a.txt"}}]}}"#
            ),
            Some("\n  Reading.\n  $ read {\"path\":\"a.txt\"}\n".to_string())
        );
        assert_eq!(
            render(
                HarnessKind::Pi,
                r#"{"type":"message_end","message":{"role":"user","content":[{"type":"text","text":"prompt"}]}}"#
            ),
            None
        );
        assert_eq!(
            render(
                HarnessKind::Claude,
                r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Bash","input":{"command":"ls"}}]}}"#
            ),
            Some("  $ Bash {\"command\":\"ls\"}\n".to_string())
        );
    }

    #[test]
    fn a_shown_text_cannot_drive_the_terminal() {
        assert_eq!(
            render(
                HarnessKind::Codex,
                r#"{"type":"item.completed","item":{"type":"agent_message","text":"\u001b]52;c;eA==\u0007x\ty"}}"#
            ),
            Some("\n  ]52;c;eA==x\ty\n".to_string())
        );
    }

    #[test]
    fn a_new_log_never_writes_through_a_link() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir().expect("dir");
        let target = dir.path().join("target");
        fs::write(&target, "kept").expect("target");
        let path = log_path(&dir.path().join("wt").to_string_lossy());
        symlink(&target, &path).expect("link");
        let mut log = AdversaryLog::create(&path, HarnessKind::Codex, "a").expect("log");
        log.end("error: one\ntwo").expect("end");
        assert_eq!(fs::read_to_string(&target).expect("target"), "kept");
        assert_eq!(
            fs::read_to_string(&path).expect("log"),
            "== a\n\n== end: error: one two\n"
        );
        let mode = fs::metadata(&path).expect("meta").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
