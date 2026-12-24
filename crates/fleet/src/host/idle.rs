//! The idle time of the machine, the smallest of what each configured command
//! reports.

use crate::exec::join_all;
use crate::harness::run::read_command;
use crate::time::now_ms;
use regex::Regex;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::LazyLock;

/// A binary and its arguments.
pub type IdleCommand = Vec<String>;

#[cfg(not(target_os = "linux"))]
pub fn local_idle() -> IdleCommand {
    ["/usr/sbin/ioreg", "-c", "IOHIDSystem", "-d", "4"]
        .iter()
        .map(|part| (*part).to_string())
        .collect()
}

/// logind's hint for the session on the owner's screen, which is what `auto` names
/// for a service. The hint of the user as a whole stays `no` as long as one ssh
/// connection is open: such a session never turns idle.
#[cfg(target_os = "linux")]
pub fn local_idle() -> IdleCommand {
    [
        "/usr/bin/loginctl",
        "show-session",
        "auto",
        "-p",
        "IdleHint",
        "-p",
        "IdleSinceHint",
    ]
    .iter()
    .map(|part| (*part).to_string())
    .collect()
}

pub const IDLE_TIMEOUT_MS: u64 = 5000;

static HID_IDLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""HIDIdleTime" = ([0-9]+)"#).expect("valid pattern"));

/// The first `HIDIdleTime` of an `ioreg` output, in milliseconds.
pub fn parse_hid_idle(text: &str) -> Result<i64, String> {
    let digits = HID_IDLE
        .captures(text)
        .and_then(|found| found.get(1))
        .ok_or_else(|| "no HIDIdleTime in the ioreg output".to_string())?;
    let nanoseconds: f64 = digits.as_str().parse().unwrap_or(f64::INFINITY);
    Ok((nanoseconds / 1_000_000.0).floor() as i64)
}

static IDLE_HINT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^IdleHint=(yes|no)$").expect("valid pattern"));
static IDLE_SINCE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^IdleSinceHint=([0-9]+)$").expect("valid pattern"));

/// The idle time in the output of an idle command, in milliseconds: the
/// `HIDIdleTime` of `ioreg` if there is one, or the idle hint of `loginctl` read
/// at `now`.
pub fn parse_idle(text: &str, now: i64) -> Result<i64, String> {
    match IDLE_HINT
        .captures(text)
        .filter(|_| !HID_IDLE.is_match(text))
    {
        None => parse_hid_idle(text),
        Some(hint) if &hint[1] == "no" => Ok(0),
        Some(_) => {
            let since = IDLE_SINCE
                .captures(text)
                .and_then(|found| found[1].parse::<i64>().ok())
                .filter(|since| *since > 0)
                .ok_or_else(|| "logind has no session to read the idle time of".to_string())?;
            let idle = now - since / 1000;
            if idle < 0 {
                return Err("logind's idle hint is in the future".to_string());
            }
            Ok(idle)
        }
    }
}

pub struct IdleReader {
    health: Option<crate::health::Recorder>,
    commands: Vec<IdleCommand>,
    log: Rc<dyn Fn(&str)>,
    timeout_ms: u64,
    logged: RefCell<HashMap<usize, String>>,
}

pub fn create_idle_reader(
    commands: Vec<IdleCommand>,
    log: Rc<dyn Fn(&str)>,
    timeout_ms: u64,
) -> IdleReader {
    IdleReader {
        health: None,
        commands,
        log,
        timeout_ms,
        logged: RefCell::new(HashMap::new()),
    }
}

impl IdleReader {
    pub fn with_health(mut self, health: crate::health::Recorder) -> Self {
        self.health = Some(health);
        self
    }

    /// The smallest idle time of the readable sources; an error with every
    /// source's error when none is readable. A source that fails beside a
    /// readable one is logged once per distinct error until it reads again.
    pub async fn read(&self) -> Result<i64, String> {
        let results = join_all(
            self.commands
                .iter()
                .map(|command| async move {
                    let Some((binary, args)) = command.split_first() else {
                        return Err("empty idle command".to_string());
                    };
                    parse_idle(
                        &read_command(
                            binary,
                            args,
                            self.timeout_ms,
                            Some(&crate::harness::run::ReadCommandOptions {
                                health: self.health.clone(),
                                ..Default::default()
                            }),
                        )
                        .await?,
                        now_ms(),
                    )
                })
                .collect(),
        )
        .await;
        let idles: Vec<i64> = results
            .iter()
            .filter_map(|result| result.as_ref().ok().copied())
            .collect();
        let Some(smallest) = idles.iter().min().copied() else {
            return Err(results
                .iter()
                .filter_map(|result| result.as_ref().err().map(String::as_str))
                .collect::<Vec<_>>()
                .join("; "));
        };
        for (index, result) in results.iter().enumerate() {
            match result {
                Ok(_) => {
                    self.logged.borrow_mut().remove(&index);
                }
                Err(text) => {
                    if self.logged.borrow().get(&index) == Some(text) {
                        continue;
                    }
                    self.logged.borrow_mut().insert(index, text.clone());
                    (self.log)(&format!("host idle: host.idle.{index} unreadable: {text}"));
                }
            }
        }
        Ok(smallest)
    }
}
