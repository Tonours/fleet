//! Port of `test/effect-daemon.ts`: the daemon with a fake effect tool
//! registered, configured by environment variables (never part of a release).
//! The test binary runs itself again as this daemon, so no other build starts.

use super::fake_effect::{FAKE_EFFECT, fake_effect};
use fleet::daemon::daemon::{Daemon, DaemonOptions, start_daemon};
use fleet::storage::db::StorageError;
use fleet::time::{iso_string, now_ms};
use fleet::tools::registry::builtin_tools;
use std::cell::RefCell;
use std::io::Write;
use std::process::{Command, exit};
use std::rc::Rc;
use tokio::signal::unix::{SignalKind, signal};

fn log(line: &str) {
    let _ = writeln!(std::io::stderr(), "{} fleet: {line}", iso_string(now_ms()));
}

fn fail(message: &str) -> ! {
    log(&format!("fatal: {message}"));
    exit(1);
}

struct State {
    daemon: RefCell<Option<Rc<Daemon>>>,
    stop_signal: RefCell<Option<String>>,
}

fn stop(state: &Rc<State>, signal: &str) {
    if state.stop_signal.borrow().is_some() {
        return;
    }
    *state.stop_signal.borrow_mut() = Some(signal.to_string());
    let Some(daemon) = state.daemon.borrow().clone() else {
        return;
    };
    log(&format!("{signal} received, stopping"));
    tokio::task::spawn_local(async move {
        match daemon.stop().await {
            Ok(()) => exit(0),
            Err(error) => fail(error.message()),
        }
    });
}

fn number(name: &str) -> Option<i64> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.is_empty())
        .and_then(|value| value.parse().ok())
}

async fn run() {
    let (Ok(source), Ok(config_dir), Ok(data_dir)) = (
        std::env::var("FAKE_EFFECT_DIR"),
        std::env::var("FLEET_CONFIG_DIR"),
        std::env::var("FLEET_DATA_DIR"),
    ) else {
        log("FAKE_EFFECT_DIR, FLEET_CONFIG_DIR and FLEET_DATA_DIR are required");
        exit(1);
    };
    if source.is_empty() || config_dir.is_empty() || data_dir.is_empty() {
        log("FAKE_EFFECT_DIR, FLEET_CONFIG_DIR and FLEET_DATA_DIR are required");
        exit(1);
    }
    let state = Rc::new(State {
        daemon: RefCell::new(None),
        stop_signal: RefCell::new(None),
    });
    for (kind, name) in [
        (SignalKind::terminate(), "SIGTERM"),
        (SignalKind::interrupt(), "SIGINT"),
    ] {
        let Ok(mut stream) = signal(kind) else {
            fail(&format!("cannot listen for {name}"));
        };
        let state = Rc::clone(&state);
        tokio::task::spawn_local(async move {
            while stream.recv().await.is_some() {
                stop(&state, name);
            }
        });
    }
    let mut registry = builtin_tools();
    registry.insert(FAKE_EFFECT.to_string(), fake_effect(source));
    let mut options = DaemonOptions::new(
        config_dir,
        data_dir,
        Rc::new(|error: &StorageError| fail(error.message())),
    );
    options.cli = Some(env!("CARGO_BIN_EXE_fleet").into());
    options.registry = Some(Rc::new(registry));
    options.log = Some(Rc::new(log));
    options.proposal_ttl_ms = number("FAKE_PROPOSAL_TTL_MS");
    options.interrupt_sweep_ms = number("FAKE_INTERRUPT_SWEEP_MS").map(|ms| ms as u64);
    options.thread_sweep_ms = number("FAKE_THREAD_SWEEP_MS").map(|ms| ms as u64);
    options.thread_pr_sweep_ms = number("FAKE_THREAD_PR_SWEEP_MS").map(|ms| ms as u64);
    options.thread_sleep_after_ms = number("FAKE_THREAD_SLEEP_AFTER_MS").map(|ms| ms as u64);
    options.thread_size_ms = number("FAKE_THREAD_SIZE_MS").map(|ms| ms as u64);
    let daemon = match start_daemon(options).await {
        Ok(daemon) => Rc::new(daemon),
        Err(error) => {
            log(&error.to_string());
            exit(1);
        }
    };
    *state.daemon.borrow_mut() = Some(Rc::clone(&daemon));
    log(&format!("daemon ready {}", daemon.socket_path.display()));
    let pending = state.stop_signal.borrow_mut().take();
    if let Some(signal) = pending {
        stop(&state, &signal);
    }
    std::future::pending::<()>().await;
}

/// This test binary, running only [`serve`].
pub fn command() -> Command {
    let (_, module) = module_path!().split_once("::").expect("a module");
    let mut command = Command::new(std::env::current_exe().expect("test binary"));
    command.args([
        "--exact",
        &format!("{module}::serve"),
        "--ignored",
        "--nocapture",
    ]);
    command
}

/// The daemon process: it exits with the daemon's status and never returns.
#[test]
#[ignore = "the daemon process of the crash tests"]
fn serve() {
    std::panic::set_hook(Box::new(|info| {
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|text| (*text).to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "panic".to_string());
        fail(&message);
    }));
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => fail(&error.to_string()),
    };
    let local = tokio::task::LocalSet::new();
    local.block_on(&runtime, run());
}
