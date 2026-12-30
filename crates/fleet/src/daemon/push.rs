//! The owner's Firebase project, which carries the alerts to their phones (ADR 0071). The daemon signs in when it
//! starts, and has Google check one message without sending it: `fleet status` then says whether the key, the role and
//! the API are right (`docs/spec/phone-link.md`).

mod google;

use super::call_guard::named_loop;
use crate::config::schema::FirebaseConfig;
use crate::health::Recorder;
use crate::time::now_ms;
use google::{Failure, Google, Reason};
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;
use tokio::task::JoinHandle;

const DEFAULT_LOOK_MS: u64 = 10_000;
const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MINUTE_MS;

pub struct PushOptions {
    pub config: FirebaseConfig,
    pub curl: String,
    pub security: String,
    pub health: Recorder,
    pub log: Rc<dyn Fn(&str)>,
    pub look_ms: Option<u64>,
}

pub struct Push {
    log: Rc<dyn Fn(&str)>,
    pause: Duration,
    google: Google,
    memory: RefCell<Memory>,
    task: RefCell<Option<JoinHandle<()>>>,
}

#[derive(Default)]
struct Memory {
    /// Google took a message since the start: the key, the role and the API are right.
    is_proved: bool,
    trial: Option<Wait>,
}

impl Memory {
    fn prove(&mut self) {
        self.is_proved = true;
        self.trial = None;
    }

    fn failure(&self) -> Option<Reason> {
        self.trial.map(|wait| wait.reason)
    }
}

/// A failure, and when to try again.
#[derive(Clone, Copy)]
struct Wait {
    reason: Reason,
    tries: u32,
    until: i64,
}

impl Wait {
    /// Google is asked less and less often. Without a network nobody is asked, so Fleet tries every minute: what waits
    /// goes as soon as the network is back.
    fn after(before: Option<Self>, failure: Failure) -> Self {
        let tries = match before {
            Some(wait) if failure.reason != Reason::Unreachable => wait.tries + 1,
            _ => 0,
        };
        let pause = failure
            .retry_after_ms
            .unwrap_or(MINUTE_MS << tries.min(6))
            .min(HOUR_MS);
        Self {
            reason: failure.reason,
            tries,
            until: now_ms() + pause,
        }
    }

    /// One that a clock set back would make longer than an hour is over.
    fn is_on(self) -> bool {
        (1..=HOUR_MS).contains(&(self.until - now_ms()))
    }
}

impl Push {
    pub fn new(options: PushOptions) -> Rc<Self> {
        Rc::new(Self {
            log: options.log,
            pause: Duration::from_millis(options.look_ms.unwrap_or(DEFAULT_LOOK_MS)),
            google: Google {
                config: options.config,
                curl: options.curl,
                security: options.security,
                health: options.health,
                session: RefCell::default(),
            },
            memory: RefCell::default(),
            task: RefCell::default(),
        })
    }

    pub fn status(&self) -> String {
        let memory = self.memory.borrow();
        match memory.failure() {
            Some(reason) => format!("failing: {reason}"),
            None if memory.is_proved => "ready".into(),
            None => "connecting".into(),
        }
    }

    pub fn start(self: &Rc<Self>) {
        let this = Rc::clone(self);
        *self.task.borrow_mut() = Some(tokio::task::spawn_local(named_loop("push", async move {
            loop {
                this.look().await;
                tokio::time::sleep(this.pause).await;
            }
        })));
    }

    /// Leaves a request on its way unfinished.
    pub async fn stop(&self) {
        let task = self.task.borrow_mut().take();
        if let Some(task) = task {
            task.abort();
            let _ = task.await;
        }
    }

    pub async fn look(&self) {
        if !self.is_trial_due() {
            return;
        }
        let trial =
            json!({"validate_only": true, "message": {"topic": "fleet", "data": {"v": "1"}}});
        let sent = self.google.send(&trial).await;
        self.note(|memory| match sent {
            Ok(()) => memory.prove(),
            Err(failure) => memory.trial = Some(Wait::after(memory.trial, failure)),
        });
    }

    fn is_trial_due(&self) -> bool {
        let memory = self.memory.borrow();
        !memory.is_proved && !memory.trial.is_some_and(Wait::is_on)
    }

    /// Changes what is known, and logs a failure that starts or ends.
    fn note(&self, change: impl FnOnce(&mut Memory)) {
        let mut memory = self.memory.borrow_mut();
        let before = memory.failure();
        change(&mut memory);
        let after = memory.failure();
        drop(memory);
        if before.is_some() != after.is_some() {
            (self.log)(&format!("push: {}", self.status()));
        }
    }
}
