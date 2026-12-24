//! `fleet-daemon`: starts the daemon in the foreground.
//!
//! Difference: only storage errors are fatal in the Rust daemon, and a panic
//! logs `fatal: <message>` (no stack) and exits 1 as the uncaught exception
//! handler does.

use fleet::daemon::call_guard::{PanicAction, panic_action};
use fleet::daemon::daemon::{Daemon, DaemonOptions, one_line, start_daemon};
use fleet::paths::{default_config_dir, default_data_dir};
use fleet::service::manager::OwnJob;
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
    /// The service job this process runs as; only such a daemon can restart.
    job: Option<OwnJob>,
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
    let state = Rc::clone(state);
    let restarts = signal == "restart";
    tokio::task::spawn_local(async move {
        if let Err(error) = daemon.stop().await {
            fail(error.message());
        }
        if restarts
            && let Some(job) = &state.job
            && let Err(error) = job.start_again().await
        {
            log(&format!("restart request failed: {error}"));
        }
        exit(0);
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
        job: OwnJob::current(),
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
    if state.job.is_some() {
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
        let location = info.location().map(ToString::to_string);
        match panic_action(info.payload(), location.as_deref()) {
            PanicAction::Contain(line) => log(&line),
            PanicAction::Fatal(message) => fail(&message),
        }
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
