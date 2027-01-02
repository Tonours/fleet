//! When GitHub can be asked again. It says so with each limit, and a call made before
//! that time only makes the wait longer: orders make none, whoever asks.

use super::look::Unread;
use crate::daemon::gh::{self, Api, HORIZON_MS, Limit, SECONDARY_MS};
use crate::time::now_ms;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::path::PathBuf;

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

/// The last limit of each API, the one on every call of the account, then the hourly one of
/// GraphQL, which holds all the background reads and no call of an order through REST.
type Slots = [Option<Held>; 4];

const EVERY: usize = 2;
const BACKGROUND: usize = 3;

pub(super) fn not_kept(error: &std::io::Error) -> String {
    format!("orders: the limit of GitHub is not kept: {error}")
}

/// Kept in a file, which is read once: a restart does not shorten them. A second daemon
/// never runs on the same folder, whose socket refuses it.
pub(super) struct Limits {
    slots: RefCell<Slots>,
    /// For each API, the end of a limit for which GitHub gave no time that is still to
    /// come. It is Fleet's own guess, so it holds the orders of this daemon alone.
    guessed: RefCell<[Option<Held>; 2]>,
    file: PathBuf,
}

impl Limits {
    /// The limits that the last daemon left, which hold the background reads too. A file
    /// that cannot be read holds none.
    pub fn open(file: PathBuf) -> Self {
        let kept = std::fs::read(&file).ok();
        let kept = kept.and_then(|kept| serde_json::from_slice(&kept).ok());
        let limits = Self {
            slots: RefCell::new(kept.unwrap_or_default()),
            guessed: RefCell::default(),
            file,
        };
        for api in [Api::Graph, Api::Rest] {
            for at in [api as usize, EVERY, BACKGROUND] {
                if let Some(held) = limits.told(at) {
                    gh::hold(api, held.until);
                }
            }
        }
        limits
    }

    /// Keeps the times that came with an error, when it is a limit, no later than the
    /// horizon: the one for every call, and the one of `api` alone, which the background
    /// reads all wait for when it is the hourly one of GraphQL. Two calls can be on
    /// their way at once: the later of their times holds.
    pub fn note(&self, api: Api, unread: &Unread) -> std::io::Result<()> {
        let Some(limit) = unread.wait else {
            return Ok(());
        };
        let now = now_ms();
        if !limit.secondary && limit.back.is_none_or(|back| back <= now) {
            self.guessed.borrow_mut()[api as usize] = Some(Held {
                until: now + SECONDARY_MS,
                why: unread.said(),
            });
        }
        let times = if limit.secondary {
            let every = limit.back.unwrap_or(now + SECONDARY_MS);
            [
                (EVERY, Some(every)),
                (api as usize, limit.own),
                (BACKGROUND, None),
            ]
        } else {
            let all = matches!(api, Api::Graph) && !gh::server_out(&unread.why);
            [
                (EVERY, None),
                (api as usize, limit.back),
                (BACKGROUND, limit.back.filter(|_| all)),
            ]
        };
        let mut moved = false;
        for (at, until) in times {
            let Some(until) = until.map(|until| until.min(now + HORIZON_MS)) else {
                continue;
            };
            let why = unread.said();
            let told = Held { until, why };
            let known = |held: &Held| held.holds(now) && held.until >= until;
            let slot = &mut self.slots.borrow_mut()[at];
            if told.holds(now) && !slot.as_ref().is_some_and(known) {
                *slot = Some(told);
                moved = true;
            }
        }
        if moved { self.save() } else { Ok(()) }
    }

    fn save(&self) -> std::io::Result<()> {
        if let Some(folder) = self.file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let new = self.file.with_extension("new");
        std::fs::write(&new, serde_json::to_vec(&*self.slots.borrow())?)?;
        std::fs::rename(new, &self.file)
    }

    fn told(&self, at: usize) -> Option<Held> {
        let now = now_ms();
        self.slots.borrow()[at]
            .clone()
            .filter(|held| held.holds(now))
    }

    /// Keeps the limit that another reader of GitHub met: the one that came with its
    /// headers, when it read them, or the time of a secondary one.
    pub fn hear(&self, error: &str, met: Option<(Api, Limit)>) -> std::io::Result<()> {
        if let Some((api, limit)) = met {
            let unread = Unread {
                wait: Some(limit),
                ..error.to_string().into()
            };
            self.note(api, &unread)?;
        }
        let Some(until) = gh::no_call_until() else {
            return Ok(());
        };
        // The one that came with words is named when both end at once.
        if self.told(EVERY).is_some_and(|held| held.until >= until) {
            return Ok(());
        }
        self.slots.borrow_mut()[EVERY] = Some(Held {
            until,
            why: "gh: a secondary rate limit, which another read of GitHub met".into(),
        });
        self.save()
    }

    /// Whether neither API can be asked now.
    pub fn all_held(&self) -> bool {
        [Api::Graph, Api::Rest]
            .into_iter()
            .all(|api| self.held(api).is_some())
    }

    /// Why `api` is not asked now, if it is not.
    pub fn held(&self, api: Api) -> Option<Unread> {
        let every = self.told(EVERY).map(|held| (held, true));
        let guessed = || {
            let guessed = self.guessed.borrow()[api as usize].clone();
            guessed.filter(|held| held.holds(now_ms()))
        };
        let own = || self.told(api as usize).or_else(guessed);
        let (held, secondary) = every.or_else(|| Some((own()?, false)))?;
        Some(Unread {
            wait: Some(Limit {
                back: Some(held.until),
                secondary,
                own: None,
            }),
            ..held.why.into()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Api, HORIZON_MS, Limits, now_ms};
    use crate::daemon::gh::{self, Limit};
    use crate::daemon::orders::look::Unread;
    use std::rc::Rc;

    fn told(back: Option<i64>, secondary: bool) -> Unread {
        Unread {
            why: "gh failed: x\ngh: rate limit".into(),
            wait: Some(Limit {
                back,
                secondary,
                own: None,
            }),
            sure: false,
            head: None,
            closed: None,
            merged: false,
        }
    }

    #[test]
    fn a_limit_without_a_time_holds_its_own_api_for_a_minute_in_memory_alone() {
        let folder = tempfile::tempdir().expect("folder");
        let file = folder.path().join("limits.json");
        let next = std::thread::spawn(move || {
            for back in [None, Some(now_ms() - 1)] {
                let limits = Limits::open(file.clone());
                let held = || [Api::Graph, Api::Rest].map(|api| limits.held(api).is_some());
                let note = |api| limits.note(api, &told(back, false)).expect("noted");
                note(Api::Graph);
                assert_eq!((held(), limits.all_held()), ([true, false], false));
                assert!(!gh::paused_on(Api::Graph), "no other reader waits for it");
                note(Api::Rest);
                assert!(limits.all_held());
                let other = Limits::open(file.clone());
                assert!(!file.exists() && other.held(Api::Graph).is_none());
                crate::time::skew_clock(61_000);
                assert_eq!(held(), [false; 2]);
            }
        });
        next.join().expect("held");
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
        limits.note(Api::Graph, &"HTTP 401".into()).expect("none");
        assert!(back(Api::Graph).is_none(), "no time to wait for");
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
        // GitHub can ask for more than a day.
        let days = now_ms() + 90_000_000;
        note(Api::Rest, Some(days), true);
        assert_eq!(back(Api::Graph), Some(days));
        let before = now_ms();
        note(Api::Rest, Some(before + 2 * HORIZON_MS), true);
        for limits in [&limits, &Limits::open(file.clone())] {
            let held = limits.held(Api::Graph).and_then(|held| held.wait?.back);
            let held = held.expect("a longer time than Fleet waits is no mistake");
            assert!((before + HORIZON_MS..=now_ms() + HORIZON_MS).contains(&held));
        }
        std::fs::write(&file, "{").expect("write");
        assert!(Limits::open(file).held(Api::Graph).is_none());
    }

    #[test]
    fn a_budget_used_up_under_a_secondary_limit_holds_its_own_api_alone() {
        let folder = tempfile::tempdir().expect("folder");
        for after in [None, Some(300_000)] {
            let limits = Limits::open(folder.path().join(format!("{after:?}.json")));
            let now = now_ms();
            let own = now + 600_000;
            let mut unread = told(after.map(|after| now + after), true);
            unread.wait.as_mut().expect("a limit").own = Some(own);
            limits.note(Api::Graph, &unread).expect("saved");
            for api in [Api::Graph, Api::Rest] {
                let held = limits.held(api).and_then(|held| held.wait);
                let held = held.expect("every call waits");
                let late = held.back.expect("a time") - now - after.unwrap_or(60_000);
                assert!(held.secondary && (0..1_000).contains(&late), "{late}");
            }
            // Once the time for every call is over.
            limits.slots.borrow_mut()[super::EVERY] = None;
            let back = |api| limits.held(api).and_then(|held| held.wait?.back);
            assert_eq!((back(Api::Graph), back(Api::Rest)), (Some(own), None));
        }
    }

    #[test]
    fn a_limit_that_another_reader_met_is_kept_before_any_order_asks() {
        let folder = tempfile::tempdir().expect("folder");
        let file = folder.path().join("orders/limits.json");
        let limits = Rc::new(Limits::open(file.clone()));
        let kept = Rc::clone(&limits);
        gh::kept_by(move |error, met| kept.hear(error, met).expect("saved"));
        let words = "gh failed: x\ngh: You have exceeded a secondary rate limit";
        let _ = gh::checked(Err(words.into()), |_| {});
        let until = gh::no_call_until();
        // The next daemon heard nothing itself.
        let next = std::thread::spawn(move || {
            let limits = Limits::open(file);
            assert!(gh::no_call_until().is_none() && limits.all_held());
            assert!(gh::paused_on(Api::Graph) && gh::paused_on(Api::Rest));
            let back = |api| limits.held(api).and_then(|held| held.wait?.back);
            [back(Api::Graph), back(Api::Rest)]
        });
        assert_eq!(next.join().expect("read"), [until, until]);
    }

    #[test]
    fn a_limit_read_with_its_headers_holds_its_own_api_for_every_reader_of_the_next_daemon() {
        let folder = tempfile::tempdir().expect("folder");
        let reset = now_ms() / 1000 + 600;
        let hourly = format!(
            "HTTP/2.0 403 Forbidden\r\nX-RateLimit-Remaining: 0\r\nX-RateLimit-Reset: {reset}\r\n\r\n{{}}"
        );
        let out = "HTTP/2.0 503 Service Unavailable\r\nRetry-After: 120\r\n\r\n{}";
        // The hourly limit of GraphQL holds the background reads of both, and no order of REST.
        for (name, api, said, printed) in [
            (
                "graph",
                Api::Graph,
                "gh: API rate limit exceeded (HTTP 403)",
                &*hourly,
            ),
            (
                "hourly",
                Api::Rest,
                "gh: API rate limit exceeded (HTTP 403)",
                &*hourly,
            ),
            ("out", Api::Graph, "gh: HTTP 503", out),
        ] {
            let file = folder.path().join(name);
            let [at, next] = [file.clone(), file];
            // Each daemon knows what its own thread heard.
            let holds = move |limits: &Limits| {
                for one in [Api::Graph, Api::Rest] {
                    let same = one as usize == api as usize;
                    assert_eq!(gh::paused_on(one), same || name == "graph", "{name}");
                    assert_eq!(limits.held(one).is_some(), same, "{name}");
                }
            };
            let read = Err((format!("gh failed: x\n{said}"), printed.to_string()));
            let heard = std::thread::spawn(move || {
                let limits = Rc::new(Limits::open(at));
                let kept = Rc::clone(&limits);
                gh::kept_by(move |error, met| kept.hear(error, met).expect("saved"));
                gh::checked_on(api, read, |_| {}).expect_err("a limit");
                holds(&limits);
            });
            heard.join().expect("held");
            let next = std::thread::spawn(move || holds(&Limits::open(next)));
            next.join().expect("held by the next daemon");
        }
    }

    #[test]
    fn a_budget_used_up_under_a_secondary_limit_holds_no_other_read_of_the_next_daemon() {
        let folder = tempfile::tempdir().expect("folder");
        let file = folder.path().join("limits.json");
        let mut unread = told(Some(now_ms() + 60_000), true);
        unread.wait.as_mut().expect("a limit").own = Some(now_ms() + 600_000);
        let noted = Limits::open(file.clone()).note(Api::Graph, &unread);
        noted.expect("saved");
        let next = std::thread::spawn(move || {
            crate::time::skew_clock(61_000);
            Limits::open(file);
            [Api::Graph, Api::Rest].map(gh::paused_on)
        });
        assert_eq!(next.join().expect("read"), [true, false]);
    }
}
