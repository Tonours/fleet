//! `fleet-daemon`: starts the daemon in the foreground.
//!
//! Difference: only storage errors are fatal in the Rust daemon, and a panic
//! logs `fatal: <message>` (no stack) and exits 1 as the uncaught exception
//! handler does.

use fleet::daemon::call_guard::active_call;
use fleet::daemon::daemon::{Daemon, DaemonOptions, one_line, start_daemon};
use fleet::paths::{LABEL, default_config_dir, default_data_dir};
use fleet::storage::db::StorageError;
use fleet::time::{iso_string, now_ms};
use std::cell::{Cell, RefCell};
use std::io::Write;
use std::path::PathBuf;
use std::process::exit;
use std::rc::Rc;
use tokio::signal::unix::{SignalKind, signal};

fn log(line: &str) {
    let _ = writeln!(
        std::io::stderr(),
        "{} fleet: {}",
        iso_string(now_ms()),
        one_line(line)
    );
}

fn fail(message: &str) -> ! {
    log(&format!("fatal: {message}"));
    exit(1);
}

struct State {
    daemon: RefCell<Option<Rc<Daemon>>>,
    stop_signal: RefCell<Option<String>>,
    stopping: Cell<bool>,
}

fn stop(state: &Rc<State>, signal: &str) {
    if state.stop_signal.borrow().is_some() {
        return;
    }
    *state.stop_signal.borrow_mut() = Some(signal.to_string());
    let Some(daemon) = state.daemon.borrow().clone() else {
        return;
    };
    state.stopping.set(true);
    log(&if signal == "restart" {
        "restart requested, stopping".to_string()
    } else {
        format!("{signal} received, stopping")
    });
    tokio::task::spawn_local(async move {
        match daemon.stop().await {
            Ok(()) => exit(0),
            Err(error) => fail(error.message()),
        }
    });
}

fn env_path(name: &str, default: fn() -> PathBuf) -> PathBuf {
    match std::env::var(name) {
        Ok(value) => PathBuf::from(value),
        Err(_) => default(),
    }
}

async fn run() {
    let state = Rc::new(State {
        daemon: RefCell::new(None),
        stop_signal: RefCell::new(None),
        stopping: Cell::new(false),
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
    let Ok(mut hangup) = signal(SignalKind::hangup()) else {
        fail("cannot listen for SIGHUP");
    };
    tokio::task::spawn_local(async move {
        while hangup.recv().await.is_some() {
            log("SIGHUP ignored");
        }
    });

    let mut options = DaemonOptions::new(
        env_path("FLEET_CONFIG_DIR", default_config_dir),
        env_path("FLEET_DATA_DIR", default_data_dir),
        Rc::new(|error: &StorageError| fail(error.message())),
    );
    options.log = Some(Rc::new(log));
    options.native_notifier = Some(fleet::platform::notify::install);
    let launchd = std::env::var("XPC_SERVICE_NAME").is_ok_and(|name| name == LABEL)
        && std::os::unix::process::parent_id() == 1;
    if launchd {
        let state = Rc::clone(&state);
        options.restart = Some(Rc::new(move || stop(&state, "restart")));
    }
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

fn main() {
    fleet::peer::native::file_limits::raise(&log);
    std::panic::set_hook(Box::new(|info| {
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|text| (*text).to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "panic".to_string());
        if let Some(method) = active_call() {
            let at = info
                .location()
                .map_or_else(String::new, |at| format!(" at {at}"));
            log(&format!("panic in socket call {method}: {message}{at}"));
            return;
        }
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
