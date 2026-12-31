//! When GitHub can be asked again. It says so with each limit, and a call made before
//! that time only makes the wait longer: orders make none, whoever asks.

use super::look::Unread;
use crate::daemon::gh::Limit;
use crate::time::now_ms;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::path::PathBuf;

/// How long a secondary limit lasts when GitHub does not say.
const SECONDARY_MS: i64 = 60_000;
/// No limit of GitHub lasts longer: a later time is a mistake.
pub(super) const HORIZON_MS: i64 = 24 * 3_600_000;

/// The two APIs, which each have a budget of their own.
#[derive(Clone, Copy)]
pub(super) enum Api {
    Graph,
    Rest,
}

#[derive(Clone, Serialize, Deserialize)]
struct Held {
    until: i64,
    why: String,
}

impl Held {
    fn holds(&self, now: i64) -> bool {
        self.until > now && self.until <= now + HORIZON_MS
    }
}

/// The last limit of each API, then the one on every call of the account.
type Slots = [Option<Held>; 3];

const EVERY: usize = 2;

/// Kept in a file: another daemon makes no call that this one would not.
pub(super) struct Limits {
    slots: RefCell<Slots>,
    file: PathBuf,
}

impl Limits {
    /// The limits that the last daemon left. A file that cannot be read holds none.
    pub fn open(file: PathBuf) -> Self {
        let kept = std::fs::read(&file).ok();
        let kept = kept.and_then(|kept| serde_json::from_slice(&kept).ok());
        Self {
            slots: RefCell::new(kept.unwrap_or_default()),
            file,
        }
    }

    /// Keeps the time that came with an error, when it is a limit. Two calls can be on
    /// their way at once: the later of their times holds.
    pub fn note(&self, api: Api, unread: &Unread) -> std::io::Result<()> {
        let Some(limit) = unread.wait else {
            return Ok(());
        };
        let now = now_ms();
        let guess = limit.secondary.then_some(now + SECONDARY_MS);
        let Some(until) = limit.back.or(guess) else {
            return Ok(());
        };
        let at = if limit.secondary { EVERY } else { api as usize };
        let why = unread.said();
        let told = Held { until, why };
        let known = |held: &Held| held.holds(now) && held.until >= until;
        if !told.holds(now) || self.slots.borrow()[at].as_ref().is_some_and(known) {
            return Ok(());
        }
        self.slots.borrow_mut()[at] = Some(told);
        self.save()
    }

    fn save(&self) -> std::io::Result<()> {
        if let Some(folder) = self.file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let new = self.file.with_extension("new");
        std::fs::write(&new, serde_json::to_vec(&*self.slots.borrow())?)?;
        std::fs::rename(new, &self.file)
    }

    /// Why `api` is not asked now, if it is not.
    pub fn held(&self, api: Api) -> Option<Unread> {
        let now = now_ms();
        let slots = self.slots.borrow();
        [EVERY, api as usize].into_iter().find_map(|at| {
            let held = slots[at].as_ref()?;
            held.holds(now).then(|| Unread {
                why: held.why.clone(),
                wait: Some(Limit {
                    back: Some(held.until),
                    secondary: at == EVERY,
                }),
                sure: false,
                head: None,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Api, HORIZON_MS, Limits, now_ms};
    use crate::daemon::gh::Limit;
    use crate::daemon::orders::look::Unread;

    fn told(back: Option<i64>, secondary: bool) -> Unread {
        Unread {
            why: "gh failed: x\ngh: rate limit".into(),
            wait: Some(Limit { back, secondary }),
            sure: false,
            head: None,
        }
    }

    #[test]
    fn each_api_waits_for_its_own_time_and_both_for_a_secondary_limit() {
        let folder = tempfile::tempdir().expect("folder");
        let file = folder.path().join("orders/limits.json");
        let limits = Limits::open(file.clone());
        let note = |api, back, secondary| {
            let noted = limits.note(api, &told(back, secondary));
            noted.expect("saved");
        };
        let back = |api| limits.held(api).and_then(|held| held.wait?.back);
        note(Api::Graph, None, false);
        note(Api::Graph, Some(now_ms() - 1), false);
        note(Api::Graph, Some(now_ms() + 2 * HORIZON_MS), false);
        limits.note(Api::Graph, &"HTTP 401".into()).expect("none");
        assert!(back(Api::Graph).is_none(), "no time that can be");
        let soon = now_ms() + 100_000;
        note(Api::Graph, Some(soon), false);
        note(Api::Graph, Some(soon - 50_000), false);
        assert_eq!((back(Api::Graph), back(Api::Rest)), (Some(soon), None));
        let long = now_ms() + 300_000;
        note(Api::Graph, Some(long), true);
        note(Api::Rest, Some(long - 240_000), true);
        note(Api::Rest, None, true);
        let other = Limits::open(file.clone());
        for limits in [&limits, &other] {
            let held = limits.held(Api::Rest).expect("every call waits");
            assert_eq!(held.why, "gh: rate limit");
            let wait = held.wait.expect("a limit");
            assert_eq!((wait.back, wait.secondary), (Some(long), true));
        }
        std::fs::write(&file, "{").expect("write");
        assert!(Limits::open(file).held(Api::Graph).is_none());
    }
}
