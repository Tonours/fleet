//! When GitHub can be asked again. It says so with each limit, and a call made before
//! that time only makes the wait longer: orders make none, whoever asks.

use super::look::Unread;
use crate::daemon::gh::Limit;
use crate::time::now_ms;
use std::cell::RefCell;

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

struct Held {
    until: i64,
    why: String,
}

/// The last limit of each API, then the one on every call of the account.
#[derive(Default)]
pub(super) struct Limits(RefCell<[Option<Held>; 3]>);

const EVERY: usize = 2;

impl Limits {
    /// Keeps the time that came with an error, when it is a limit.
    pub fn note(&self, api: Api, unread: &Unread) {
        let Some(limit) = unread.wait else {
            return;
        };
        let guess = limit.secondary.then(|| now_ms() + SECONDARY_MS);
        let Some(until) = limit.back.or(guess) else {
            return;
        };
        let at = if limit.secondary { EVERY } else { api as usize };
        let why = unread.said();
        self.0.borrow_mut()[at] = Some(Held { until, why });
    }

    /// Why `api` is not asked now, if it is not.
    pub fn held(&self, api: Api) -> Option<Unread> {
        let now = now_ms();
        let slots = self.0.borrow();
        [EVERY, api as usize].into_iter().find_map(|at| {
            let held = slots[at].as_ref()?;
            let holds = held.until > now && held.until <= now + HORIZON_MS;
            holds.then(|| Unread {
                why: held.why.clone(),
                wait: Some(Limit {
                    back: Some(held.until),
                    secondary: at == EVERY,
                }),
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
        }
    }

    #[test]
    fn each_api_waits_for_its_own_time_and_both_for_a_secondary_limit() {
        let limits = Limits::default();
        let back = |api| limits.held(api).and_then(|held| held.wait?.back);
        let soon = now_ms() + 100_000;
        limits.note(Api::Graph, &told(Some(soon), false));
        assert_eq!((back(Api::Graph), back(Api::Rest)), (Some(soon), None));
        limits.note(Api::Graph, &told(Some(now_ms() - 1), false));
        assert!(back(Api::Graph).is_none(), "it is over");
        limits.note(Api::Graph, &told(Some(now_ms() + 2 * HORIZON_MS), false));
        assert!(back(Api::Graph).is_none(), "no limit lasts that long");
        limits.note(Api::Graph, &told(None, false));
        limits.note(Api::Graph, &"HTTP 401".into());
        assert!(back(Api::Graph).is_none(), "no time was given");
        limits.note(Api::Graph, &told(None, true));
        let held = limits.held(Api::Rest).expect("every call waits");
        assert_eq!(held.why, "gh: rate limit");
        assert!(held.wait.is_some_and(|wait| wait.secondary));
    }
}
