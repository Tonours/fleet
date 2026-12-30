//! Tells the owner's phones how many requests wait for them, through Firebase Cloud Messaging (ADR 0071).
//!
//! A message is a state, never an order: the phone counts the opaque ids that it holds, and rings for one that it has
//! not seen. What goes is the state of that moment, never a queue of the former ones (`docs/spec/phone-link.md`).

mod google;

use super::call_guard::named_loop;
use super::interruptions::waiting_for_owner;
use super::socket::{CallError, CallResult};
use crate::config::schema::FirebaseConfig;
use crate::harness::run::AbortSignal;
use crate::health::Recorder;
use crate::phones::{self, Phone};
use crate::storage::db::{Storage, StorageError};
use crate::time::now_ms;
use google::{Failure, Google, Miss, Reason};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use tokio::task::JoinHandle;

const DEFAULT_LOOK_MS: u64 = 10_000;
const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MINUTE_MS;
/// How old the last message is before one that rings nothing: past 20 in a row, Google lets one go every 3 minutes.
const QUIET_MS: i64 = 3 * MINUTE_MS;
/// How many of the ids that it was sent a phone is known to have.
const MAX_SENT: usize = 500;

pub struct PushOptions {
    pub storage: Rc<Storage>,
    pub data_dir: PathBuf,
    pub config: FirebaseConfig,
    pub curl: String,
    pub security: String,
    pub health: Recorder,
    pub log: Rc<dyn Fn(&str)>,
    pub on_fatal: Rc<dyn Fn(&StorageError)>,
    pub look_ms: Option<u64>,
}

pub struct Push {
    storage: Rc<Storage>,
    data_dir: PathBuf,
    log: Rc<dyn Fn(&str)>,
    on_fatal: Rc<dyn Fn(&StorageError)>,
    pause: Duration,
    google: Google,
    memory: RefCell<Memory>,
    /// The `at` of the last message. The next one is later, also when the clock goes back.
    last_at: Cell<i64>,
    task: RefCell<Option<JoinHandle<()>>>,
    stopping: AbortSignal,
}

#[derive(Default)]
struct Memory {
    /// Google took a message since the start: the key, the role and the API are right.
    is_proved: bool,
    trial: Option<Wait>,
    phones: Vec<(Phone, Told)>,
}

impl Memory {
    fn of(&mut self, phone: &Phone) -> &mut Told {
        let known = self.phones.iter().position(|(known, _)| known == phone);
        let index = known.unwrap_or_else(|| {
            self.phones.push((phone.clone(), Told::default()));
            self.phones.len() - 1
        });
        &mut self.phones[index].1
    }

    fn prove(&mut self) {
        self.is_proved = true;
        self.trial = None;
    }

    /// Nothing is left to send there. A trial says whether what failed works again.
    fn rest(&mut self, phone: &Phone) {
        if let Some(wait) = self.of(phone).wait.take() {
            self.is_proved = false;
            self.trial = Some(wait);
        }
    }

    fn failure(&self) -> Option<Reason> {
        let waits = self.phones.iter().map(|(_, told)| told.wait);
        let wait = std::iter::once(self.trial).chain(waits).flatten().next();
        wait.map(|wait| wait.reason)
    }
}

/// What a phone was told, at one address. Another address starts afresh.
#[derive(Default)]
struct Told {
    /// The last state that Google took, and when.
    state: Option<(Vec<String>, i64)>,
    /// The last ids that went there, the newest last.
    sent: Vec<String>,
    wait: Option<Wait>,
}

impl Told {
    /// The priority with which `waiting` goes now, if it goes.
    fn due(&self, waiting: &[String], now: i64) -> Option<&'static str> {
        if waiting.iter().any(|id| !self.sent.contains(id)) {
            return Some("HIGH");
        }
        let is_due = self
            .state
            .as_ref()
            .is_none_or(|(state, at)| state != waiting && !(0..QUIET_MS).contains(&(now - at)));
        is_due.then_some("NORMAL")
    }

    fn took(&mut self, waiting: Vec<String>, at: i64) {
        self.sent.retain(|id| !waiting.contains(id));
        self.sent.extend(waiting.iter().cloned());
        let extra = self.sent.len().saturating_sub(MAX_SENT);
        self.sent.drain(..extra);
        self.state = Some((waiting, at));
        self.wait = None;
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
            storage: options.storage,
            data_dir: options.data_dir,
            log: options.log,
            on_fatal: options.on_fatal,
            pause: Duration::from_millis(options.look_ms.unwrap_or(DEFAULT_LOOK_MS)),
            google: Google {
                config: options.config,
                curl: options.curl,
                security: options.security,
                health: options.health,
                session: RefCell::default(),
            },
            memory: RefCell::default(),
            last_at: Cell::default(),
            task: RefCell::default(),
            stopping: AbortSignal::default(),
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
                if let Err(error) = this.look().await {
                    return (this.on_fatal)(&error);
                }
                tokio::time::sleep(this.pause).await;
            }
        })));
    }

    /// Leaves a request on its way unfinished: the next start tells each phone the state of then.
    pub async fn stop(&self) {
        self.stopping.abort();
        let task = self.task.borrow_mut().take();
        if let Some(task) = task {
            task.abort();
            let _ = task.await;
        }
    }

    pub async fn look(&self) -> Result<(), StorageError> {
        let phones = phones::alerted(&self.data_dir);
        self.note(|memory| memory.phones.retain(|(phone, _)| phones.contains(phone)));
        if self.is_trial_due() {
            let trial =
                json!({"validate_only": true, "message": {"topic": "fleet", "data": {"v": "1"}}});
            let failure = match self.google.send(|| Ok(Some(((), trial.clone())))).await {
                Ok(_) => None,
                Err(Miss::Failed(failure)) => Some(failure),
                Err(Miss::Gone) => Some(Reason::Unexpected.into()),
                Err(Miss::Storage(error)) => return Err(error),
            };
            self.note(|memory| match failure {
                Some(failure) => memory.trial = Some(Wait::after(memory.trial, failure)),
                None => memory.prove(),
            });
        }
        for phone in &phones {
            if self
                .memory
                .borrow_mut()
                .of(phone)
                .wait
                .is_some_and(Wait::is_on)
            {
                continue;
            }
            match self.deliver(phone, || self.state_for(phone)).await {
                Ok(Some((waiting, at))) => self.note(|memory| {
                    memory.prove();
                    memory.of(phone).took(waiting, at);
                }),
                Err(Miss::Failed(failure)) => self.note(|memory| {
                    let told = memory.of(phone);
                    told.wait = Some(Wait::after(told.wait, failure));
                }),
                Ok(None) => self.note(|memory| memory.rest(phone)),
                Err(Miss::Gone) => {}
                Err(Miss::Storage(error)) => return Err(error),
            }
        }
        Ok(())
    }

    /// Sends a message that only says that alerts work, to one phone or to each one that takes them, and says what came
    /// of it. What the phones are told of the requests stays as it is.
    pub async fn test(&self, id: Option<&str>) -> CallResult<Value> {
        let mut phones = phones::alerted(&self.data_dir);
        phones.retain(|phone| id.is_none_or(|id| phone.id == id));
        if phones.is_empty() {
            return Err(CallError::refused(match id {
                Some(id) => format!("{id} is not a phone that takes alerts"),
                None => "no phone takes alerts".into(),
            }));
        }
        let mut answers = Vec::new();
        for phone in &phones {
            let message = || Ok(Some(((), self.message(phone, "HIGH", "test", "1"))));
            let sent = tokio::select! {
                sent = self.deliver(phone, message) => sent,
                () = self.stopping.wait_aborted() => return Err(CallError::other("the daemon stops")),
            };
            let answer = match sent {
                Ok(Some(())) => {
                    self.note(|memory| {
                        memory.prove();
                        memory.of(phone).wait = None;
                    });
                    "sent".into()
                }
                Ok(None) => "not sent: it takes no alert any more".into(),
                Err(Miss::Gone) => {
                    "not sent: Google does not know it any more. Open Fleet on it".into()
                }
                Err(Miss::Failed(failure)) => format!("not sent: {}", failure.reason),
                Err(Miss::Storage(error)) => return Err(error.into()),
            };
            answers.push(json!({"id": phone.id, "name": phone.name, "answer": answer}));
        }
        Ok(Value::Array(answers))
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

    /// Sends to a phone that is still paired and still at this address. One that Google does not know loses it, and
    /// gives another when Fleet opens there.
    async fn deliver<T>(
        &self,
        phone: &Phone,
        message: impl Fn() -> Result<Option<(T, Value)>, StorageError>,
    ) -> Result<Option<T>, Miss> {
        let message = || {
            if phones::alerted(&self.data_dir).contains(phone) {
                message()
            } else {
                Ok(None)
            }
        };
        let sent = self.google.send(message).await;
        if let (Err(Miss::Gone), Some(fid)) = (&sent, &phone.fid) {
            phones::forget(&self.data_dir, fid)
                .map_err(|_| Failure::from(Reason::PhonesUnwritable))?;
        }
        sent
    }

    /// What waits for the owner, when `phone` is to be told, with the message that tells it.
    fn state_for(
        &self,
        phone: &Phone,
    ) -> Result<Option<((Vec<String>, i64), Value)>, StorageError> {
        let now = now_ms();
        let waiting = waiting_for_owner(&self.storage, now)?;
        let due = self.memory.borrow_mut().of(phone).due(&waiting, now);
        Ok(due.map(|priority| {
            let message = self.message(phone, priority, "waiting", &waiting.join(" "));
            ((waiting, now), message)
        }))
    }

    fn message(&self, phone: &Phone, priority: &str, name: &str, value: &str) -> Value {
        let at = now_ms().max(self.last_at.get() + 1);
        self.last_at.set(at);
        let mut data = json!({"v": "1", "phone": phone.id, "at": at.to_string()});
        data[name] = value.into();
        json!({"message": {
            "fid": phone.fid,
            "android": {"priority": priority, "collapse_key": name},
            "data": data,
        }})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phone_is_known_to_have_the_last_500_ids() {
        let mut told = Told::default();
        let ids = |from: usize, to: usize| -> Vec<String> {
            (from..to).map(|id| id.to_string()).collect()
        };
        for from in (0..500).step_by(100) {
            told.took(ids(from, from + 100), 0);
        }
        assert_eq!(told.due(&ids(0, 100), QUIET_MS), Some("NORMAL"));
        told.took(ids(0, 1), 0);
        told.took(ids(500, 501), 0);
        assert_eq!(told.due(&ids(0, 1), QUIET_MS), Some("NORMAL"), "sent again");
        assert_eq!(told.due(&ids(1, 2), QUIET_MS), Some("HIGH"), "the oldest");
        assert_eq!(told.due(&ids(2, 3), QUIET_MS), Some("NORMAL"));
        assert_eq!(told.sent.len(), MAX_SENT);
    }
}
