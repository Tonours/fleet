//! The `fleet` command.

use fleet::cli::run::{Output, run};
use fleet::daemon::shows::hook_refusal;
use std::io::{IsTerminal, Read, Write};

struct Terminal;

impl Output for Terminal {
    fn stdout(&mut self, text: &str) {
        let mut out = std::io::stdout().lock();
        let written = out.write_all(text.as_bytes()).and_then(|()| out.flush());
        if written.is_err_and(|error| error.kind() == std::io::ErrorKind::BrokenPipe) {
            std::process::exit(0);
        }
    }

    fn stderr(&mut self, text: &str) {
        let mut err = std::io::stderr().lock();
        let _ = err.write_all(text.as_bytes());
        let _ = err.flush();
    }

    fn is_tty(&self) -> bool {
        std::io::stdout().is_terminal()
    }
}

fn main() {
    let argv: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    if argv.first().is_some_and(|arg| arg == "watchdog") {
        std::process::exit(fleet::watchdog::main_entry(&argv[1..]));
    }
    if argv == ["hook"] {
        let mut input = String::new();
        if std::io::stdin().read_to_string(&mut input).is_ok()
            && let Some(refusal) = hook_refusal(&input, allow_env().as_deref())
        {
            Terminal.stdout(&format!("{}\n", refusal.reply));
            report_refusal(&refusal);
        }
        return;
    }
    if argv == ["machine", "serve"] {
        let env = |name: &str| std::env::var_os(name).map(|v| v.to_string_lossy().into_owned());
        let served = fleet::daemon::machine_link::serve(&fleet::paths::socket_path(&env));
        if let Err(error) = served {
            Terminal.stderr(&format!("fleet: {error}\n"));
            std::process::exit(1);
        }
        return;
    }
    if argv == ["hook-write"] {
        std::process::exit(run_hook_write());
    }
    let env = |name: &str| std::env::var_os(name).map(|v| v.to_string_lossy().into_owned());
    std::process::exit(run(&argv, &env, &mut Terminal));
}

/// Tells the daemon a hook denied a tool, so the denial is counted in its log.
/// Best effort and short: the deny is already printed, and a daemon that is
/// down or slow must not hold the session's tool call.
fn report_refusal(refusal: &fleet::daemon::shows::HookRefusal) {
    let env = |name: &str| std::env::var_os(name).map(|v| v.to_string_lossy().into_owned());
    let body = serde_json::json!({
        "method": "friction",
        "params": {
            "source": "hook",
            "rule": refusal.rule,
            "tool": fleet::daemon::shows::friction_tool(&refusal.tool),
        },
    });
    let _ = fleet::client::request(&fleet::paths::socket_path(&env), &body, 500);
}

fn run_hook_write() -> i32 {
    let Some(allow) = allow_env() else {
        Terminal.stderr("fleet: FLEET_ALLOW is required for hook-write\n");
        return 1;
    };
    let mut input = String::new();
    if let Err(err) = std::io::stdin().read_to_string(&mut input) {
        Terminal.stderr(&format!("fleet: cannot read hook-write input: {err}\n"));
        return 1;
    }
    let parsed: serde_json::Value = match serde_json::from_str(&input) {
        Ok(val) => val,
        Err(err) => {
            Terminal.stderr(&format!("fleet: invalid hook-write input: {err}\n"));
            return 1;
        }
    };
    let Some(path) = parsed.get("path").and_then(serde_json::Value::as_str) else {
        Terminal.stderr("fleet: hook-write requires a string path\n");
        return 1;
    };
    let Some(content) = parsed.get("content").and_then(serde_json::Value::as_str) else {
        Terminal.stderr("fleet: hook-write requires string content\n");
        return 1;
    };
    match fleet::harness::allow::write_allowed_file(&allow, path, content.as_bytes()) {
        Ok(()) => 0,
        Err(err) => {
            Terminal.stderr(&format!("{err}\n"));
            if fleet::harness::allow::is_write_refusal(&err) {
                report_refusal(&fleet::daemon::shows::HookRefusal {
                    reply: String::new(),
                    rule: fleet::daemon::shows::RULE_ALLOW,
                    tool: "Write".to_string(),
                });
            }
            1
        }
    }
}

/// The agent's `allow` list fleet gives a Pi one-shot in `FLEET_ALLOW`; an
/// unreadable value allows nothing beyond the read-only tools.
fn allow_env() -> Option<Vec<String>> {
    let value = std::env::var("FLEET_ALLOW").ok()?;
    Some(serde_json::from_str(&value).unwrap_or_default())
}
