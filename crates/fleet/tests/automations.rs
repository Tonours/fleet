mod common;

use common::database::open_storage;
use common::support::run;
use fleet::config::schema::{AutomationMode, AutomationOn, AutomationSpec};
use fleet::daemon::automations::{
    Automations, AutomationsDeps, DispatchError, DispatchEvent, create_automations,
};
use fleet::storage::db::{EventChanges, EventKind, LiveStart, NewEvent, OwnerEvent, Storage};
use fleet::time::iso_string;
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const T0: i64 = 1_800_000_000_000;
const MINUTE: i64 = 60_000;

struct Rig {
    _dir: tempfile::TempDir,
    storage: Rc<Storage>,
    clock: Rc<Cell<i64>>,
    acted: Rc<RefCell<Vec<(String, String)>>>,
    failure: Rc<RefCell<Option<String>>>,
    held: Rc<RefCell<Option<String>>>,
    stop_in_act: Rc<RefCell<Option<Rc<Automations>>>>,
}

impl Rig {
    fn new() -> Rig {
        let dir = common::temp_dir();
        let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).expect("open"));
        Rig {
            _dir: dir,
            storage,
            clock: Rc::new(Cell::new(T0)),
            acted: Rc::new(RefCell::new(Vec::new())),
            failure: Rc::new(RefCell::new(None)),
            held: Rc::new(RefCell::new(None)),
            stop_in_act: Rc::new(RefCell::new(None)),
        }
    }

    fn engine(&self, rules: Vec<AutomationSpec>) -> Rc<Automations> {
        let acted = Rc::clone(&self.acted);
        let failure = Rc::clone(&self.failure);
        let stop_in_act = Rc::clone(&self.stop_in_act);
        let storage = Rc::clone(&self.storage);
        let act: DispatchEvent = Rc::new(move |event: OwnerEvent, action: String| {
            acted.borrow_mut().push((event.id.clone(), action.clone()));
            let storage = Rc::clone(&storage);
            let failure = failure.borrow().clone();
            let stopping = stop_in_act.borrow_mut().take();
            Box::pin(async move {
                if let Some(engine) = stopping {
                    engine.stop().await;
                    return Err(DispatchError::Uncertain("daemon stopped".into()));
                }
                if let Some(message) = failure {
                    return Err(DispatchError::Refused(message));
                }
                if action == "start" {
                    storage
                        .confirm_pr_event_start(&event.id, "worker", &event.created_at)
                        .expect("link");
                }
                Ok(())
            })
        });
        let clock = Rc::clone(&self.clock);
        create_automations(AutomationsDeps {
            held: {
                let held = Rc::clone(&self.held);
                Rc::new(move |_: OwnerEvent| {
                    let held = Rc::clone(&held);
                    Box::pin(async move { Ok(held.borrow().clone()) })
                })
            },
            storage: Rc::clone(&self.storage),
            rules,
            act,
            log: Rc::new(|_| {}),
            on_fatal: Rc::new(|error| panic!("fatal: {}", error.message())),
            poll_ms: None,
            now: Some(Rc::new(move || clock.get())),
        })
    }

    fn later(&self, minutes: i64) {
        self.clock.set(self.clock.get() + minutes * MINUTE);
    }

    fn event(&self, kind: EventKind, subject: &str) -> String {
        let repo = subject.split('#').next().unwrap_or_default();
        let mut body = json!({ "repo": repo, "number": 1 });
        if matches!(kind, EventKind::Feedback) {
            body["wakes"] = json!([{ "id": "w1", "trusted": true }]);
        }
        self.storage
            .apply_events(
                &EventChanges {
                    events: vec![NewEvent {
                        kind,
                        subject: subject.to_string(),
                        body,
                        thread: None,
                    }],
                    ..EventChanges::default()
                },
                &iso_string(self.clock.get()),
            )
            .expect("event")
            .into_iter()
            .next()
            .expect("event id")
    }

    fn untrusted_feedback(&self, subject: &str) -> String {
        let repo = subject.split('#').next().unwrap_or_default();
        self.storage
            .apply_events(
                &EventChanges {
                    events: vec![NewEvent {
                        kind: EventKind::Feedback,
                        subject: subject.to_string(),
                        body: json!({ "repo": repo, "number": 1, "wakes": [] }),
                        thread: None,
                    }],
                    ..EventChanges::default()
                },
                &iso_string(self.clock.get()),
            )
            .expect("event")
            .into_iter()
            .next()
            .expect("event id")
    }

    fn acted(&self) -> Vec<(String, String)> {
        self.acted.borrow().clone()
    }

    fn outcomes(&self) -> Vec<(String, String, String)> {
        let mut runs: Vec<(String, String, String)> = self
            .storage
            .automation_runs_since("")
            .expect("runs")
            .into_iter()
            .map(|run| (run.automation, run.event, run.outcome))
            .collect();
        runs.sort();
        runs
    }
}

fn rule(name: &str, on: AutomationOn, mode: AutomationMode) -> AutomationSpec {
    AutomationSpec {
        name: name.to_string(),
        on,
        mode,
        repos: Vec::new(),
        per_day: 10,
        per_subject: 2,
        description: "Why.".to_string(),
    }
}

fn pass(engine: &Automations) {
    run(engine.pass()).expect("pass");
}

#[test]
fn acts_once_on_each_new_event_of_its_kind_and_repo() {
    let rig = Rig::new();
    let mut feedback = rule("fix", AutomationOn::Feedback, AutomationMode::Live);
    feedback.repos = vec!["o/r".to_string()];
    let engine = rig.engine(vec![feedback]);
    pass(&engine);
    rig.later(1);
    let matching = rig.event(EventKind::Feedback, "O/R#1");
    rig.event(EventKind::Feedback, "x/y#2");
    rig.event(EventKind::Red, "o/r#3");
    pass(&engine);
    pass(&engine);
    assert_eq!(rig.acted(), vec![(matching.clone(), "start".to_string())]);
    assert_eq!(
        rig.outcomes(),
        vec![("fix".to_string(), matching.clone(), "acted".to_string())]
    );
    let event = rig.storage.event(&matching).expect("read").expect("event");
    assert!(event.acted_at.is_some());
    assert!(event.closed_at.is_none());
}

#[test]
fn holds_a_feedback_automation_whose_event_has_no_trusted_wake() {
    let rig = Rig::new();
    let feedback = rule("fix", AutomationOn::Feedback, AutomationMode::Live);
    let engine = rig.engine(vec![feedback]);
    pass(&engine);
    rig.later(1);
    let held = rig.untrusted_feedback("o/r#1");
    pass(&engine);
    pass(&engine);
    assert!(rig.acted().is_empty());
    assert!(rig.outcomes().is_empty());
    let event = rig.storage.event(&held).expect("read").expect("event");
    assert!(event.acted_at.is_none());
}

#[test]
fn shadows_without_acting_and_never_acts_on_a_shadowed_event() {
    let rig = Rig::new();
    let engine = rig.engine(vec![
        rule("watch", AutomationOn::Red, AutomationMode::Shadow),
        rule("idle", AutomationOn::Red, AutomationMode::Off),
    ]);
    pass(&engine);
    rig.later(1);
    let red = rig.event(EventKind::Red, "o/r#1");
    pass(&engine);
    assert!(rig.acted().is_empty());
    assert_eq!(
        rig.outcomes(),
        vec![("watch".to_string(), red.clone(), "shadowed".to_string())]
    );
    let live = rig.engine(vec![rule("watch", AutomationOn::Red, AutomationMode::Live)]);
    pass(&live);
    assert!(rig.acted().is_empty());
    rig.later(1);
    let turned_on = rig.engine(vec![rule("idle", AutomationOn::Red, AutomationMode::Live)]);
    pass(&turned_on);
    assert!(
        rig.acted().is_empty(),
        "an off rule is first seen when turned on"
    );
}

#[test]
fn skips_the_events_older_than_the_rule_across_restarts() {
    let rig = Rig::new();
    let old = rig.event(EventKind::Red, "o/r#1");
    rig.later(1);
    let rules = || vec![rule("fix", AutomationOn::Red, AutomationMode::Live)];
    pass(&rig.engine(rules()));
    rig.later(60);
    pass(&rig.engine(rules()));
    assert!(rig.acted().is_empty());
    let new = rig.event(EventKind::Red, "o/r#2");
    rig.later(1);
    pass(&rig.engine(rules()));
    assert_eq!(rig.acted(), vec![(new, "start".to_string())]);
    assert!(!rig.storage.automation_ran("fix", &old).expect("ran"));
}

#[test]
fn caps_the_acts_per_day_and_per_subject() {
    let rig = Rig::new();
    let mut fix = rule("fix", AutomationOn::Red, AutomationMode::Live);
    fix.per_day = 2;
    fix.per_subject = 1;
    let engine = rig.engine(vec![fix]);
    pass(&engine);
    rig.later(1);
    let first = rig.event(EventKind::Red, "o/r#1");
    pass(&engine);
    rig.storage
        .close_event(&first, "Resolved", &iso_string(rig.clock.get()))
        .expect("close");
    rig.later(1);
    rig.event(EventKind::Red, "o/r#1");
    pass(&engine);
    assert_eq!(rig.acted().len(), 1, "one per subject a day");
    let second = rig.event(EventKind::Red, "o/r#2");
    rig.event(EventKind::Red, "o/r#3");
    pass(&engine);
    assert_eq!(
        rig.acted()
            .iter()
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>(),
        vec![first, second],
        "two a day"
    );
    rig.later(24 * 60 + 5);
    pass(&engine);
    assert_eq!(rig.acted().len(), 4, "the window moves on");
}

#[test]
fn acts_on_nothing_while_paused() {
    let rig = Rig::new();
    let engine = rig.engine(vec![rule("fix", AutomationOn::Red, AutomationMode::Live)]);
    pass(&engine);
    rig.later(1);
    rig.event(EventKind::Red, "o/r#1");
    rig.storage.set_paused(true).expect("pause");
    pass(&engine);
    assert!(rig.acted().is_empty());
    assert!(rig.outcomes().is_empty());
}

#[test]
fn records_a_failure_releases_the_event_and_does_not_retry_it() {
    let rig = Rig::new();
    let engine = rig.engine(vec![rule(
        "fix",
        AutomationOn::Feedback,
        AutomationMode::Live,
    )]);
    pass(&engine);
    rig.later(1);
    let id = rig.event(EventKind::Feedback, "o/r#1");
    *rig.failure.borrow_mut() = Some("No project lists o/r.".to_string());
    pass(&engine);
    pass(&engine);
    assert_eq!(rig.acted().len(), 1);
    let runs = rig.storage.automation_runs_since("").expect("runs");
    assert_eq!(runs[0].outcome, "failed");
    assert_eq!(runs[0].detail.as_deref(), Some("No project lists o/r."));
    let event = rig.storage.event(&id).expect("read").expect("event");
    assert!(event.acted_at.is_none(), "the Slack button works again");
}

#[test]
fn leaves_an_event_a_click_holds_or_a_thread_owns() {
    let rig = Rig::new();
    let engine = rig.engine(vec![rule(
        "fix",
        AutomationOn::Feedback,
        AutomationMode::Live,
    )]);
    pass(&engine);
    rig.later(1);
    let clicked = rig.event(EventKind::Feedback, "o/r#1");
    let at = iso_string(rig.clock.get());
    assert!(rig.storage.claim_event(&clicked, &at, &at).expect("claim"));
    rig.storage
        .apply_events(
            &EventChanges {
                events: vec![NewEvent {
                    kind: EventKind::Feedback,
                    subject: "o/r#2".to_string(),
                    body: json!({ "repo": "o/r", "number": 2 }),
                    thread: Some("t1".to_string()),
                }],
                ..EventChanges::default()
            },
            &at,
        )
        .expect("owned event");
    pass(&engine);
    assert!(rig.acted().is_empty());
    assert!(rig.outcomes().is_empty());
}

#[test]
fn closes_a_retried_thread_event_as_relaunched() {
    let rig = Rig::new();
    let engine = rig.engine(vec![rule(
        "relaunch",
        AutomationOn::Thread,
        AutomationMode::Live,
    )]);
    pass(&engine);
    rig.later(1);
    let id = rig.event(EventKind::Thread, "t7");
    pass(&engine);
    assert_eq!(rig.acted(), vec![(id.clone(), "retry".to_string())]);
    let event = rig.storage.event(&id).expect("read").expect("event");
    assert_eq!(event.outcome.as_deref(), Some("Relaunched"));
    assert!(event.closed_at.is_some());
}

#[test]
fn lists_each_rule_with_its_runs_of_the_day() {
    let rig = Rig::new();
    let engine = rig.engine(vec![
        rule("watch", AutomationOn::Red, AutomationMode::Shadow),
        rule("relaunch", AutomationOn::Thread, AutomationMode::Off),
    ]);
    pass(&engine);
    rig.later(1);
    let red = rig.event(EventKind::Red, "o/r#1");
    pass(&engine);
    let listed = engine.list().expect("list");
    assert_eq!(
        listed["automations"][0],
        json!({
            "name": "watch",
            "on": "red",
            "do": "start",
            "mode": "shadow",
            "repos": [],
            "limits": { "perDay": 10, "perSubject": 2 },
            "description": "Why.",
            "runs": [{
                "automation": "watch",
                "event": red,
                "subject": "o/r#1",
                "action": "start",
                "outcome": "shadowed",
                "detail": null,
                "createdAt": iso_string(rig.clock.get()),
            }],
        })
    );
    assert_eq!(listed["automations"][1]["mode"], "off");
    assert_eq!(listed["automations"][1]["runs"], json!([]));
}

#[test]
fn holds_an_event_interrupted_after_dispatch_across_restart() {
    let rig = Rig::new();
    let rules = || vec![rule("fix", AutomationOn::Red, AutomationMode::Live)];
    let engine = rig.engine(rules());
    pass(&engine);
    rig.later(1);
    let id = rig.event(EventKind::Red, "o/r#1");
    *rig.stop_in_act.borrow_mut() = Some(Rc::clone(&engine));
    pass(&engine);
    let reopened = rig.engine(rules());
    pass(&reopened);
    assert_eq!(
        rig.acted().len(),
        1,
        "an interrupted dispatch must not run twice"
    );
    assert_eq!(
        rig.outcomes(),
        vec![("fix".into(), id, "verify-needed".into())]
    );
}

#[test]
fn acts_before_the_specialist_and_leaves_it_the_events_its_ticks_took() {
    let rig = Rig::new();
    rig.storage
        .set_specialists([("acmeco".to_string(), vec!["o/r".to_string()])]);
    let engine = rig.engine(vec![rule("fix", AutomationOn::Red, AutomationMode::Live)]);
    pass(&engine);
    rig.later(1);
    let owned = rig.event(EventKind::Red, "O/R#1");
    let other = rig.event(EventKind::Red, "x/y#2");
    pass(&engine);
    let mut acted = rig.acted();
    acted.sort();
    let mut expected = vec![(owned, "start".to_string()), (other, "start".to_string())];
    expected.sort();
    assert_eq!(
        acted, expected,
        "a specialist's repo does not stop a live rule"
    );
    rig.later(1);
    let ticked = rig.event(EventKind::Red, "o/r#3");
    let raw = rusqlite::Connection::open(rig._dir.path().join("fleet.sqlite")).unwrap();
    raw.execute(
        "UPDATE owner_events SET tick='legacy-missing' WHERE id=?",
        [&ticked],
    )
    .unwrap();
    rig.storage.set_specialists([]);
    pass(&engine);
    assert!(!rig.storage.automation_ran("fix", &ticked).unwrap());
    assert_eq!(
        rig.acted().len(),
        2,
        "an event a specialist tick took must not start another worker"
    );
}

#[test]
fn a_specialist_gets_a_pr_event_only_when_no_live_start_takes_it() {
    let rig = Rig::new();
    rig.storage
        .set_specialists([("acmeco".to_string(), vec!["o/r".to_string()])]);
    rig.storage.set_live_starts([
        LiveStart {
            name: "fix".into(),
            kind: EventKind::Red,
            repos: Vec::new(),
        },
        LiveStart {
            name: "reply".into(),
            kind: EventKind::Feedback,
            repos: vec!["o/r".into()],
        },
    ]);
    let owner = |id: &str| {
        rig.storage
            .event_specialist(&rig.storage.event(id).unwrap().unwrap())
            .unwrap()
    };
    let acmeco = Some("acmeco".to_string());
    let early = rig.event(EventKind::Red, "o/r#1");
    assert_eq!(owner(&early), acmeco, "a rule that never ran takes nothing");
    let engine = rig.engine(vec![
        rule("fix", AutomationOn::Red, AutomationMode::Live),
        rule("reply", AutomationOn::Feedback, AutomationMode::Live),
    ]);
    rig.later(1);
    pass(&engine);
    assert_eq!(owner(&early), acmeco, "an event older than the rule stays");
    rig.later(1);
    let red = rig.event(EventKind::Red, "o/r#2");
    let trusted = rig.event(EventKind::Feedback, "o/r#3");
    let untrusted = rig.untrusted_feedback("o/r#4");
    assert_eq!(owner(&red), None);
    assert_eq!(owner(&trusted), None);
    assert_eq!(
        owner(&untrusted),
        acmeco,
        "no rule acts on untrusted feedback"
    );
    *rig.failure.borrow_mut() = Some("branch is gone".into());
    pass(&engine);
    assert_eq!(
        owner(&red),
        acmeco,
        "a refused start goes back to the specialist"
    );
    assert_eq!(owner(&trusted), acmeco);
}

#[test]
fn an_open_tick_on_a_closed_sibling_reserves_the_specialists_new_event_after_restart() {
    use fleet::storage::db::{NewTick, TickItems, TickOutcome};
    let rig = Rig::new();
    let engine = rig.engine(vec![rule("fix", AutomationOn::Red, AutomationMode::Live)]);
    pass(&engine);
    rig.later(1);
    let at = iso_string(rig.clock.get());
    let event = |kind| {
        rig.storage
            .apply_events(
                &EventChanges {
                    events: vec![NewEvent {
                        kind,
                        subject: "o/r#1".into(),
                        thread: None,
                        body: json!({"repo":"o/r","number":1,"branch":"fix","head":"ab"}),
                    }],
                    ..Default::default()
                },
                &at,
            )
            .unwrap()
            .remove(0)
    };
    let first = event(EventKind::Feedback);
    let tick = NewTick {
        id: "active".into(),
        agent: "acmeco".into(),
        trigger: "events".into(),
        slot: at.clone(),
        admitted_at: at.clone(),
    };
    rig.storage
        .admit_event_tick(
            &tick,
            &TickItems {
                events: vec![first.clone()],
                ..Default::default()
            },
        )
        .unwrap();
    rig.storage
        .close_event(&first, "feedback settled", &at)
        .unwrap();
    let waiting = event(EventKind::Red);
    let restarted = rig.engine(vec![rule("fix", AutomationOn::Red, AutomationMode::Live)]);
    pass(&restarted);
    assert!(rig.acted().is_empty());
    assert!(!rig.storage.automation_ran("fix", &waiting).unwrap());
    rig.storage
        .end_tick(&tick.id, TickOutcome::Ok, None, &at)
        .unwrap();
    pass(&restarted);
    assert_eq!(rig.acted(), vec![(waiting, "start".into())]);
}

fn reserve(rig: &Rig, event: &str, action: &str) -> fleet::storage::db::AutomationRun {
    let subject = rig
        .storage
        .event(event)
        .unwrap()
        .unwrap()
        .subject
        .to_lowercase();
    let at = iso_string(rig.clock.get());
    let row = fleet::storage::db::AutomationRun {
        automation: "fix".into(),
        subject,
        event: event.into(),
        outcome: "reserved".into(),
        detail: None,
        action: Some(action.into()),
        created_at: at.clone(),
        settled_at: None,
    };
    let mut invalid = row.clone();
    invalid.action = Some("unsupported".into());
    assert!(
        rig.storage
            .reserve_automation(&invalid, &at, &at, 10, 2)
            .is_err()
    );
    assert!(
        rig.storage
            .event(event)
            .unwrap()
            .unwrap()
            .acted_at
            .is_none(),
        "a failed reservation rolls back its event claim"
    );
    assert!(
        rig.storage
            .reserve_automation(&row, &at, &at, 10, 2)
            .unwrap()
    );
    row
}

#[test]
fn an_old_open_reservation_holds_its_cap_and_event_until_the_owner_acknowledges_it() {
    use fleet::peer::caller::Caller;
    let mut rig = Rig::new();
    let mut fix = rule("fix", AutomationOn::Thread, AutomationMode::Live);
    fix.per_day = 1;
    let engine = rig.engine(vec![fix.clone()]);
    pass(&engine);
    rig.later(1);
    let held = rig.event(EventKind::Thread, "T1");
    let run = reserve(&rig, &held, "retry-thread");
    assert_eq!(
        engine.list().unwrap()["automations"][0]["runs"][0]["outcome"],
        "reserved"
    );
    assert!(
        engine.acknowledge(&Caller::Owner, &held).is_err(),
        "live dispatcher"
    );
    assert!(
        !rig.storage
            .reserve_automation(&run, "later", "", 10, 2)
            .unwrap()
    );
    drop(engine);
    rig.storage.close().unwrap();
    rig.storage = Rc::new(open_storage(rig._dir.path().join("fleet.sqlite")).unwrap());
    rig.later(8 * 24 * 60);
    let at = iso_string(rig.clock.get());
    rig.storage.recover_automation_runs(&at).unwrap();
    let current = rig.engine(vec![fix.clone()]);
    let unrelated = rig.event(EventKind::Thread, "T2");
    pass(&current);
    assert!(
        rig.acted().is_empty(),
        "unresolved run still takes its daily slot"
    );
    let off = rig.engine(vec![rule("fix", AutomationOn::Ticket, AutomationMode::Off)]);
    assert_eq!(
        off.list().unwrap()["automations"][0]["runs"][0]["action"],
        "retry-thread"
    );
    let removed = rig.engine(vec![]);
    pass(&removed);
    let listed = removed.list().unwrap();
    assert_eq!(listed["orphanRuns"][0]["event"], held);
    assert_eq!(listed["orphanRuns"][0]["outcome"], "verify-needed");
    rig.storage.release_claims().unwrap();
    rig.storage.release_event(&held).unwrap();
    assert!(
        rig.storage
            .event(&held)
            .unwrap()
            .unwrap()
            .acted_at
            .is_some()
    );
    assert!(
        !rig.storage.claim_event(&held, &at, &at).unwrap(),
        "even a stale or reset claim is fenced"
    );
    let other = rig.engine(vec![rule(
        "other",
        AutomationOn::Thread,
        AutomationMode::Live,
    )]);
    // Make the rule eligible for the old event, to exercise arbitration rather than the backlog filter.
    rig.storage.automation_since("other", "").unwrap();
    pass(&other);
    assert_eq!(rig.acted(), vec![(unrelated, "retry".into())]);
    assert!(!rig.storage.automation_ran("other", &held).unwrap());
    for caller in [
        Caller::Session {
            session_id: "chief".into(),
        },
        Caller::Unknown {
            reason: "unknown".into(),
        },
    ] {
        assert!(removed.acknowledge(&caller, &held).is_err());
    }
    assert!(!rig.storage.claim_event(&held, &at, &at).unwrap());
    let ack = removed.acknowledge(&Caller::Owner, &held).unwrap();
    assert_eq!(ack["outcome"], "acknowledged");
    assert_eq!(removed.acknowledge(&Caller::Owner, &held).unwrap(), ack);
    let list = removed.list().unwrap();
    let acknowledged = list["orphanRuns"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["event"] == held)
        .unwrap();
    assert_eq!(acknowledged["settledAt"], at);
    assert_eq!(
        acknowledged["detail"],
        "Owner acknowledged; outcome unverified"
    );
    // No other rule implicitly retries after the owner has only acknowledged.
    pass(&other);
    assert!(!rig.storage.automation_ran("other", &held).unwrap());
    assert!(rig.storage.claim_event(&held, &at, &at).unwrap());
    rig.later(1);
    let third = rig.event(EventKind::Thread, "T3");
    rig.storage.automation_since("fix", "").unwrap();
    pass(&current);
    assert!(
        rig.acted().contains(&(third, "retry".into())),
        "cap released"
    );
}

#[test]
fn recovery_uses_only_the_event_worker_link_or_the_committed_retry_result() {
    use fleet::peer::caller::Caller;
    use fleet::storage::db::AutomationResult;
    for (kind, action) in [
        (EventKind::Feedback, "start"),
        (EventKind::Red, "start"),
        (EventKind::Thread, "retry-thread"),
        (EventKind::Ticket, "retry-ticket"),
    ] {
        let rig = Rig::new();
        let id = rig.event(kind, "subject");
        let row = reserve(&rig, &id, action);
        let other = rig.event(kind, "other");
        let at = &iso_string(rig.clock.get());
        let link = |id: &str| {
            rig.storage
                .apply_events(
                    &EventChanges {
                        threads: vec![(id.into(), "T7".into())],
                        ..Default::default()
                    },
                    at,
                )
                .unwrap();
        };
        link(&other);
        rig.storage.recover_automation_runs(at).unwrap();
        let engine = rig.engine(vec![]);
        assert_eq!(
            engine.list().unwrap()["orphanRuns"][0]["outcome"],
            "verify-needed"
        );
        link(&id);
        if action == "start" {
            assert_eq!(
                engine.list().unwrap()["orphanRuns"][0]["outcome"],
                "verify-needed",
                "a poll associating the same branch with another PR is not a receipt"
            );
            rig.storage.confirm_pr_event_start(&id, "T7", at).unwrap();
            assert_eq!(
                engine.acknowledge(&Caller::Owner, &id).unwrap()["outcome"],
                "acted"
            );
        } else {
            assert_eq!(
                engine.list().unwrap()["orphanRuns"][0]["outcome"],
                "verify-needed"
            );
            rig.storage.close_event(&id, "Relaunched", at).unwrap();
            rig.storage.prune_automation_runs("9999").unwrap();
            rig.storage.prune("9999").unwrap();
            assert!(
                rig.storage.event(&id).unwrap().is_some(),
                "retain evidence until settlement"
            );
            assert_eq!(
                engine.acknowledge(&Caller::Owner, &id).unwrap()["outcome"],
                "closed-unverified"
            );
        }
        // A stale completion cannot rewrite an already settled attempt.
        rig.storage
            .finish_automation_run(&row, AutomationResult::Refused("late"), at)
            .unwrap();
        rig.storage.recover_automation_runs(at).unwrap();
        assert_eq!(
            engine.list().unwrap()["orphanRuns"][0]["outcome"],
            if action == "start" {
                "acted"
            } else {
                "closed-unverified"
            }
        );
    }
}

#[test]
fn each_returned_retry_success_and_its_closure_survive_reopening_together() {
    for (on, kind) in [
        (AutomationOn::Thread, EventKind::Thread),
        (AutomationOn::Ticket, EventKind::Ticket),
    ] {
        let rig = Rig::new();
        let engine = rig.engine(vec![rule("retry", on, AutomationMode::Live)]);
        pass(&engine);
        rig.later(1);
        let id = rig.event(kind, "subject");
        pass(&engine);
        let db = open_storage(rig._dir.path().join("fleet.sqlite")).unwrap();
        db.recover_automation_runs(&iso_string(rig.clock.get()))
            .unwrap();
        assert_eq!(
            db.event(&id).unwrap().unwrap().outcome.as_deref(),
            Some("Relaunched")
        );
        assert_eq!(db.automation_runs_since("").unwrap()[0].outcome, "acted");
        pass(&engine);
        assert_eq!(rig.acted().len(), 1);
    }
}

#[test]
fn migration_preserves_populated_v61_and_v62_automation_history() {
    use fleet::storage::db::MIGRATIONS;
    use rusqlite::Connection;
    for version in [61, 62] {
        let dir = common::temp_dir();
        let path = dir.path().join("fleet.sqlite");
        let raw = Connection::open(&path).unwrap();
        for migration in &MIGRATIONS[..version] {
            raw.execute_batch(migration).unwrap();
        }
        raw.pragma_update(None, "user_version", version as i64)
            .unwrap();
        for prior in ["acted", "shadowed", "failed"] {
            raw.execute("INSERT INTO automation_runs VALUES ('retired',?1,'same-subject',?1,'historical','old')", [prior]).unwrap();
        }
        drop(raw);
        let db = open_storage(&path).unwrap();
        db.recover_automation_runs("today").unwrap();
        let rows = db.automation_runs_since("").unwrap();
        assert_eq!(rows.len(), 3);
        for row in rows {
            assert_eq!(row.outcome, row.event);
            assert_eq!(row.detail.as_deref(), Some("historical"));
            assert!(row.action.is_none());
        }
    }
}

#[test]
fn conflict_start_confirms_worker_and_settles_run() {
    let rig = Rig::new();
    let engine = rig.engine(vec![rule(
        "fix",
        AutomationOn::Conflict,
        AutomationMode::Live,
    )]);
    pass(&engine);
    rig.later(1);
    let id = rig.event(EventKind::Conflict, "o/r#7");
    pass(&engine);
    pass(&engine);
    assert_eq!(rig.acted(), vec![(id.clone(), "start".to_string())]);
    assert_eq!(
        rig.outcomes(),
        vec![("fix".to_string(), id.clone(), "acted".to_string())]
    );
    let event = rig.storage.event(&id).expect("read").expect("event");
    assert_eq!(event.thread.as_deref(), Some("worker"));
}

#[test]
fn a_conflict_rule_reserves_nothing_while_the_branch_is_held() {
    let rig = Rig::new();
    let engine = rig.engine(vec![rule(
        "fix",
        AutomationOn::Conflict,
        AutomationMode::Live,
    )]);
    pass(&engine);
    rig.later(1);
    let id = rig.event(EventKind::Conflict, "o/r#7");
    *rig.held.borrow_mut() = Some("p1/fix-7".into());
    pass(&engine);
    pass(&engine);
    assert!(rig.acted().is_empty());
    assert!(rig.outcomes().is_empty());
    assert!(
        rig.storage
            .event(&id)
            .expect("read")
            .expect("event")
            .acted_at
            .is_none()
    );
    *rig.held.borrow_mut() = None;
    pass(&engine);
    assert_eq!(rig.acted(), vec![(id.clone(), "start".to_string())]);
}

#[test]
fn conflict_deferral_releases_the_run_and_starts_once_later() {
    let rig = Rig::new();
    let lines = Rc::new(RefCell::new(Vec::new()));
    let deferred = Rc::new(Cell::new(true));
    let act: DispatchEvent = {
        let storage = Rc::clone(&rig.storage);
        let deferred = Rc::clone(&deferred);
        Rc::new(move |event: OwnerEvent, _action: String| {
            let storage = Rc::clone(&storage);
            let deferred = Rc::clone(&deferred);
            Box::pin(async move {
                if deferred.get() {
                    return Err(DispatchError::Deferred(
                        "GitHub is still computing whether this PR conflicts; try again shortly."
                            .into(),
                    ));
                }
                storage
                    .confirm_pr_event_start(&event.id, "worker", &event.created_at)
                    .expect("link");
                Ok(())
            })
        })
    };
    let log = {
        let lines = Rc::clone(&lines);
        Rc::new(move |line: &str| lines.borrow_mut().push(line.to_string()))
    };
    let clock = Rc::clone(&rig.clock);
    let engine = create_automations(AutomationsDeps {
        storage: Rc::clone(&rig.storage),
        rules: vec![rule("fix", AutomationOn::Conflict, AutomationMode::Live)],
        act,
        held: {
            let held = Rc::clone(&rig.held);
            Rc::new(move |_: OwnerEvent| {
                let held = Rc::clone(&held);
                Box::pin(async move { Ok(held.borrow().clone()) })
            })
        },
        log,
        on_fatal: Rc::new(|error| panic!("fatal: {}", error.message())),
        poll_ms: None,
        now: Some(Rc::new(move || clock.get())),
    });
    pass(&engine);
    rig.later(1);
    let id = rig.event(EventKind::Conflict, "o/r#7");
    pass(&engine);
    pass(&engine);
    assert!(rig.outcomes().is_empty(), "a deferral leaves no run");
    assert!(
        rig.storage
            .event(&id)
            .expect("read")
            .expect("event")
            .acted_at
            .is_none()
    );
    let waits = lines
        .borrow()
        .iter()
        .filter(|line| line.contains("still computing"))
        .count();
    assert_eq!(waits, 1, "a repeated deferral is logged once");
    deferred.set(false);
    pass(&engine);
    assert_eq!(
        rig.outcomes(),
        vec![("fix".to_string(), id.clone(), "acted".to_string())]
    );
}

#[test]
fn thread_retry_ignores_order_events_and_still_retries_ordinary_threads() {
    let rig = Rig::new();
    let engine = rig.engine(vec![rule(
        "thread-retry",
        AutomationOn::Thread,
        AutomationMode::Live,
    )]);
    pass(&engine);
    rig.later(1);

    let order_event = rig.event(EventKind::Thread, "order:o6ne0gyhmk");
    let why_order_event = rig
        .storage
        .apply_events(
            &EventChanges {
                events: vec![NewEvent {
                    kind: EventKind::Thread,
                    subject: "t999999999".into(),
                    body: json!({ "why": "order" }),
                    thread: None,
                }],
                ..EventChanges::default()
            },
            &iso_string(rig.clock.get()),
        )
        .expect("why order event")
        .into_iter()
        .next()
        .expect("why order event id");
    let thread_event = rig.event(EventKind::Thread, "t123456789");
    pass(&engine);

    assert_eq!(
        rig.acted(),
        vec![(thread_event.clone(), "retry".to_string())]
    );
    assert_eq!(
        rig.outcomes(),
        vec![(
            "thread-retry".to_string(),
            thread_event,
            "acted".to_string()
        )]
    );
    assert!(
        rig.storage
            .event(&order_event)
            .expect("read")
            .expect("order event")
            .acted_at
            .is_none(),
        "an order hold event is never claimed by thread-retry"
    );
    assert!(
        rig.storage
            .event(&why_order_event)
            .expect("read")
            .expect("why order event")
            .acted_at
            .is_none(),
        "a thread event with body why=order is never claimed by thread-retry"
    );
}
