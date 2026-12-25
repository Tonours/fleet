//! Port of `test/effects.test.ts`. The first daemon test proposes through a
//! session that runs `fleet propose`. `fleet settle` is sent as the `settle`
//! method the CLI maps it to. The registry whose `get` throws has no Rust
//! counterpart (`ToolRegistry` is a `HashMap`).

mod common;
#[path = "common/effect_daemon.rs"]
mod effect_daemon;
#[path = "common/fake_effect.rs"]
mod fake_effect;
#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/platform.rs"]
mod platform;
#[path = "common/sessions.rs"]
mod sessions;

use common::database::open_storage;
use common::support::{call, run, spawn_daemon_command};
use common::{
    Fleet, FleetFixture, agent_file_default, files, temp_dir, text as path_text, write_fleet,
};
use fake_effect::{FAKE_EFFECT, FakeCall, fake_calls, fake_effect};
use fixtures::{raw_rows, subset};
use fleet::daemon::daemon::start_daemon;
use fleet::daemon::effects::{Effects, EffectsOptions, create_effects};
use fleet::storage::db::{
    EffectEnd, EffectFields, NewProposal, Precondition, ProposalRecord, ProposalStatus, RunEnd,
    SessionEnd, SessionOutcome, Storage,
};
use fleet::tools::registry::{
    ApplyResult, CheckResult, EffectTool, LocalFuture, ReconcileResult, ToolEntry, ToolError,
    ToolRegistry, builtin_tools,
};
use platform::{install_fake_harness, wait_for};
use regex::Regex;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

const WAIT: u64 = 10_000;

fn sha() -> String {
    "a".repeat(40)
}

fn other_sha() -> String {
    "b".repeat(40)
}

fn marker(id: &str) -> String {
    format!("fleet:proposal:{id}")
}

fn flag(dir: &Path, name: &str) {
    fs::write(dir.join(name), "").expect("write flag");
}

fn clear(dir: &Path, name: &str) {
    fs::remove_file(dir.join(name)).expect("remove flag");
}

fn iso_now() -> String {
    fleet::time::iso_string(fleet::time::now_ms())
}

fn fields(id: &str) -> NewProposal {
    NewProposal {
        id: id.to_string(),
        agent: "alpha".to_string(),
        project: None,
        chain: "seed".to_string(),
        digest: id.to_string(),
        session_id: "seed".to_string(),
        tool: FAKE_EFFECT.to_string(),
        args: json!({"text": format!("post {id}")}),
        summary: format!("post {id}"),
        preconditions: Vec::new(),
        status: ProposalStatus::Approved,
        created_at: iso_now(),
        expires_at: fleet::time::iso_string(fleet::time::now_ms() + 3_600_000),
        decision: Some(fleet::storage::db::ProposalDecision {
            at: iso_now(),
            via: "cli".to_string(),
            reason: None,
            note: None,
        }),
    }
}

fn seed_session(storage: &Storage) -> i64 {
    let (run, _) = storage.begin_run(1).expect("run");
    storage
        .begin_session("seed", run.id, "claude", None, Some("alpha"), None, None)
        .expect("session");
    storage
        .end_session(
            "seed",
            &SessionEnd {
                outcome: SessionOutcome::Ok,
                exit_code: Some(0),
                tokens: None,
            },
        )
        .expect("end session");
    run.id
}

/// The `fakeEffect(source)` tool with some behavior replaced: what the TS
/// tests build with object spreads.
struct Variant {
    name: String,
    inner: Rc<dyn EffectTool>,
    empty_check: bool,
    no_ref_apply: bool,
    reconcile: Reconcile,
}

#[derive(Clone, Copy)]
enum Reconcile {
    Inner,
    Missing,
    Throws,
    Invalid,
}

fn inner_of(source: &Path) -> Rc<dyn EffectTool> {
    match fake_effect(source) {
        ToolEntry::Effect(tool) => tool,
        ToolEntry::Read { .. } => unreachable!("the fake tool is an effect"),
    }
}

fn variant(source: &Path, name: &str) -> Variant {
    Variant {
        name: name.to_string(),
        inner: inner_of(source),
        empty_check: false,
        no_ref_apply: false,
        reconcile: Reconcile::Inner,
    }
}

impl EffectTool for Variant {
    fn name(&self) -> &str {
        &self.name
    }

    fn check<'a>(
        &'a self,
        args: &'a Value,
        preconditions: &'a [Precondition],
    ) -> LocalFuture<'a, Result<CheckResult, ToolError>> {
        if self.empty_check {
            return Box::pin(async { Ok(CheckResult::Failed(String::new())) });
        }
        self.inner.check(args, preconditions)
    }

    fn apply<'a>(
        &'a self,
        args: &'a Value,
        marker: &'a str,
    ) -> LocalFuture<'a, Result<ApplyResult, ToolError>> {
        if !self.no_ref_apply {
            return self.inner.apply(args, marker);
        }
        Box::pin(async move {
            self.inner.apply(args, marker).await?;
            Ok(ApplyResult {
                external_ref: String::new(),
            })
        })
    }

    fn reconcile<'a>(
        &'a self,
        args: &'a Value,
        marker: &'a str,
    ) -> Option<LocalFuture<'a, Result<ReconcileResult, ToolError>>> {
        match self.reconcile {
            Reconcile::Inner => self.inner.reconcile(args, marker),
            Reconcile::Missing => None,
            Reconcile::Throws => Some(Box::pin(async {
                Err(ToolError("the source is down".to_string()))
            })),
            Reconcile::Invalid => Some(Box::pin(async {
                Ok(ReconcileResult::Applied(ApplyResult {
                    external_ref: String::new(),
                }))
            })),
        }
    }
}

struct Harness {
    storage: Rc<Storage>,
    source: TempDir,
    _db: TempDir,
    lines: Rc<RefCell<Vec<String>>>,
    fatal: Rc<RefCell<Vec<String>>>,
    effects: Rc<Effects>,
}

fn registry_of(tools: Vec<Rc<dyn EffectTool>>) -> Rc<ToolRegistry> {
    let mut registry = ToolRegistry::new();
    for tool in tools {
        registry.insert(tool.name().to_string(), ToolEntry::Effect(tool));
    }
    Rc::new(registry)
}

fn executor() -> Harness {
    executor_with(|source| vec![inner_of(source)], None)
}

fn executor_with(
    tools: impl FnOnce(&Path) -> Vec<Rc<dyn EffectTool>>,
    stop_wait_ms: Option<u64>,
) -> Harness {
    let source = temp_dir();
    let db = temp_dir();
    let storage = Rc::new(open_storage(db.path().join("fleet.sqlite")).expect("open"));
    seed_session(&storage);
    let lines = Rc::new(RefCell::new(Vec::<String>::new()));
    let fatal = Rc::new(RefCell::new(Vec::<String>::new()));
    let effects = create_effects(EffectsOptions {
        storage: Rc::clone(&storage),
        registry: registry_of(tools(source.path())),
        log: {
            let lines = Rc::clone(&lines);
            Rc::new(move |line| lines.borrow_mut().push(line.to_string()))
        },
        on_fatal: {
            let fatal = Rc::clone(&fatal);
            Rc::new(move |error| fatal.borrow_mut().push(error.message().to_string()))
        },
        stop_wait_ms,
    });
    Harness {
        storage,
        source,
        _db: db,
        lines,
        fatal,
        effects,
    }
}

impl Harness {
    fn dir(&self) -> &Path {
        self.source.path()
    }

    fn add(&self, id: &str) -> String {
        self.add_with(id, |_| {})
    }

    fn add_with(&self, id: &str, change: impl FnOnce(&mut NewProposal)) -> String {
        let mut proposal = fields(id);
        change(&mut proposal);
        self.storage.record_proposal(&proposal).expect("proposal");
        id.to_string()
    }

    fn proposal(&self, id: &str) -> ProposalRecord {
        self.storage
            .proposal(id)
            .expect("read proposal")
            .expect("a proposal")
    }

    async fn ended(&self, id: &str) {
        wait_for(
            || {
                matches!(
                    self.storage.proposal(id).expect("read").map(|p| p.status),
                    Some(ProposalStatus::Done | ProposalStatus::Failed | ProposalStatus::Unknown)
                )
            },
            WAIT,
        )
        .await;
    }

    fn lines_of(&self, id: &str) -> Vec<String> {
        let prefix = format!("effect {id} ");
        self.lines
            .borrow()
            .iter()
            .filter(|line| line.starts_with(&prefix))
            .cloned()
            .collect()
    }

    fn has_line(&self, line: &str) -> bool {
        self.lines.borrow().iter().any(|found| found == line)
    }

    fn calls(&self) -> Vec<FakeCall> {
        fake_calls(self.dir())
    }

    fn markers(&self) -> Vec<String> {
        self.calls().into_iter().map(|call| call.marker).collect()
    }

    fn intents(&self, id: &str) -> Vec<String> {
        let prefix = format!("effect {id} intent");
        self.lines
            .borrow()
            .iter()
            .filter(|line| line.starts_with(&prefix))
            .cloned()
            .collect()
    }
}

fn failure_of(proposal: &ProposalRecord) -> Option<&str> {
    proposal.failure.as_deref()
}

// it: runs an approved proposal once: intent, check, apply, done with its external ref
#[test]
fn runs_an_approved_proposal_once_intent_check_apply_done_with_its_external_ref() {
    run(async {
        let h = executor();
        let id = h.add("P1");
        h.effects.dispatch();
        h.ended(&id).await;
        let proposal = h.proposal(&id);
        assert_eq!(proposal.status, ProposalStatus::Done);
        assert_eq!(proposal.attempts, 1);
        assert_eq!(proposal.external_ref.as_deref(), Some("fake:1"));
        assert_eq!(proposal.failure, None);
        assert!(proposal.settled_at.is_some());
        assert_eq!(
            h.calls(),
            vec![FakeCall {
                marker: marker(&id),
                args: json!({"text": "post P1"})
            }]
        );
        assert_eq!(
            h.lines_of(&id),
            vec![
                format!("effect {id} intent committed (attempt 1)"),
                format!("effect {id} applied"),
                format!("effect {id} done: fake:1"),
            ]
        );
        h.effects.dispatch();
        h.effects.stop().await;
        assert_eq!(h.calls().len(), 1);
    });
}

// it: reconciles before any apply from the second attempt
#[test]
fn reconciles_before_any_apply_from_the_second_attempt() {
    run(async {
        let h = executor();
        let found = h.add("FOUND");
        let absent = h.add("ABSENT");
        for id in [&found, &absent] {
            h.storage.begin_effect(id).expect("begin effect");
        }
        fs::write(
            h.dir().join("calls.jsonl"),
            format!("{}\n", json!({"marker": marker(&found), "args": {}})),
        )
        .expect("calls");
        h.effects.dispatch();
        h.ended(&found).await;
        h.ended(&absent).await;
        let proposal = h.proposal(&found);
        assert_eq!(proposal.status, ProposalStatus::Done);
        assert_eq!(proposal.attempts, 2);
        assert_eq!(proposal.external_ref.as_deref(), Some("fake:1"));
        flag(h.dir(), "cannot-tell");
        let unsure = h.add("UNSURE");
        h.storage.begin_effect(&unsure).expect("begin effect");
        h.effects.dispatch();
        h.ended(&unsure).await;
        let proposal = h.proposal(&absent);
        assert_eq!(proposal.status, ProposalStatus::Done);
        assert_eq!(proposal.external_ref.as_deref(), Some("fake:2"));
        let proposal = h.proposal(&unsure);
        assert_eq!(proposal.status, ProposalStatus::Unknown);
        assert_eq!(proposal.attempts, 2);
        assert_eq!(proposal.external_ref, None);
        assert_eq!(proposal.settled_at, None);
        assert_eq!(h.markers(), vec![marker(&found), marker(&absent)]);
        assert_eq!(
            h.lines_of(&found),
            vec![
                format!("effect {found} intent committed (attempt 2)"),
                format!("effect {found} done: found fake:1"),
            ]
        );
        assert_eq!(
            h.lines_of(&unsure),
            vec![
                format!("effect {unsure} intent committed (attempt 2)"),
                format!("effect {unsure} unknown: reconcile cannot tell"),
            ]
        );
        h.effects.stop().await;
    });
}

// it: ends unknown on a retry when the tool cannot reconcile, throws or answers nonsense
#[test]
fn ends_unknown_on_a_retry_when_the_tool_cannot_reconcile_throws_or_answers_nonsense() {
    run(async {
        let h = executor_with(
            |source| {
                let mut bare = variant(source, "bare.post");
                bare.reconcile = Reconcile::Missing;
                let mut broken = variant(source, "broken.post");
                broken.reconcile = Reconcile::Throws;
                let mut odd = variant(source, "odd.post");
                odd.reconcile = Reconcile::Invalid;
                vec![Rc::new(bare), Rc::new(broken), Rc::new(odd)]
            },
            None,
        );
        let ids: Vec<String> = ["bare", "broken", "odd"]
            .iter()
            .map(|name| {
                h.add_with(&name.to_uppercase(), |proposal| {
                    proposal.tool = format!("{name}.post");
                })
            })
            .collect();
        for id in &ids {
            h.storage.begin_effect(id).expect("begin effect");
        }
        h.effects.dispatch();
        for id in &ids {
            h.ended(id).await;
        }
        let statuses: Vec<ProposalStatus> = ids.iter().map(|id| h.proposal(id).status).collect();
        assert_eq!(statuses, vec![ProposalStatus::Unknown; 3]);
        let last: Vec<Option<String>> = ids
            .iter()
            .map(|id| h.lines_of(id).last().cloned())
            .collect();
        assert_eq!(
            last,
            vec![
                Some("effect BARE unknown: bare.post cannot reconcile".to_string()),
                Some("effect BROKEN unknown: reconcile: the source is down".to_string()),
                Some("effect ODD unknown: reconcile returned an invalid result".to_string()),
            ]
        );
        assert_eq!(h.calls(), Vec::<FakeCall>::new());
        h.effects.stop().await;
    });
}

fn head(sha: &str) -> Vec<Precondition> {
    vec![Precondition::PrHead {
        repo: "o/r".to_string(),
        number: 4,
        sha: sha.to_string(),
    }]
}

// it: ends failed with the reason when check fails or throws, without calling apply
#[test]
fn ends_failed_with_the_reason_when_check_fails_or_throws_without_calling_apply() {
    run(async {
        let h = executor_with(
            |source| {
                let mut odd = variant(source, "odd.post");
                odd.empty_check = true;
                let mut empty = variant(source, "empty.post");
                empty.empty_check = true;
                vec![inner_of(source), Rc::new(odd), Rc::new(empty)]
            },
            None,
        );
        fs::write(
            h.dir().join("heads.json"),
            json!({"o/r#4": sha()}).to_string(),
        )
        .expect("heads");
        let moved = h.add_with("MOVED", |p| p.preconditions = head(&other_sha()));
        let odd = h.add_with("ODD", |p| p.tool = "odd.post".to_string());
        let empty = h.add_with("EMPTY", |p| p.tool = "empty.post".to_string());
        h.effects.dispatch();
        h.ended(&moved).await;
        h.ended(&odd).await;
        h.ended(&empty).await;
        flag(h.dir(), "check-throws");
        let down = h.add_with("DOWN", |p| p.preconditions = head(&sha()));
        h.effects.dispatch();
        h.ended(&down).await;
        let seen: Vec<(ProposalStatus, Option<String>, bool)> = [&moved, &odd, &empty, &down]
            .iter()
            .map(|id| {
                let proposal = h.proposal(id);
                (
                    proposal.status,
                    proposal.failure.clone(),
                    proposal.settled_at.is_some(),
                )
            })
            .collect();
        let neither = "check: check returned neither ok nor { failed }".to_string();
        assert_eq!(
            seen,
            vec![
                (
                    ProposalStatus::Failed,
                    Some(format!("o/r#4 head is {}", sha())),
                    true
                ),
                (ProposalStatus::Failed, Some(neither.clone()), true),
                (ProposalStatus::Failed, Some(neither), true),
                (
                    ProposalStatus::Failed,
                    Some("check: the source is down".to_string()),
                    true
                ),
            ]
        );
        assert_eq!(
            h.lines_of(&moved).last().cloned(),
            Some(format!("effect {moved} failed: o/r#4 head is {}", sha()))
        );
        assert_eq!(h.calls(), Vec::<FakeCall>::new());
        clear(h.dir(), "check-throws");
        let fine = h.add_with("FINE", |p| p.preconditions = head(&sha()));
        h.effects.dispatch();
        h.ended(&fine).await;
        assert_eq!(h.proposal(&fine).status, ProposalStatus::Done);
        h.effects.stop().await;
    });
}

// it: reconciles an apply that throws once and never applies it twice
#[test]
fn reconciles_an_apply_that_throws_once_and_never_applies_it_twice() {
    run(async {
        let h = executor_with(
            |source| {
                let mut odd = variant(source, "odd.post");
                odd.no_ref_apply = true;
                vec![inner_of(source), Rc::new(odd)]
            },
            None,
        );
        let step = |id: &'static str, flags: &'static [&'static str], tool: &'static str| {
            let h = &h;
            async move {
                for name in flags {
                    flag(h.dir(), name);
                }
                h.add_with(id, |p| p.tool = tool.to_string());
                h.effects.dispatch();
                h.ended(id).await;
                for name in flags {
                    clear(h.dir(), name);
                }
                h.proposal(id)
            }
        };
        let lost = step("LOST", &["lose-reply"], FAKE_EFFECT).await;
        assert_eq!(lost.status, ProposalStatus::Done);
        assert_eq!(lost.external_ref.as_deref(), Some("fake:1"));
        let refused = step("REFUSED", &["refuse-apply"], FAKE_EFFECT).await;
        assert_eq!(refused.status, ProposalStatus::Failed);
        assert_eq!(failure_of(&refused), Some("apply: the source refused"));
        let unsure = step("UNSURE", &["lose-reply", "cannot-tell"], FAKE_EFFECT).await;
        assert_eq!(unsure.status, ProposalStatus::Unknown);
        assert_eq!(unsure.failure, None);
        let odd = step("ODD", &[], "odd.post").await;
        assert_eq!(odd.status, ProposalStatus::Done);
        assert_eq!(odd.external_ref.as_deref(), Some("fake:3"));
        assert_eq!(
            h.lines_of("LOST"),
            vec![
                "effect LOST intent committed (attempt 1)".to_string(),
                "effect LOST apply: the reply was lost; reconciling".to_string(),
                "effect LOST done: found fake:1".to_string(),
            ]
        );
        assert_eq!(
            h.lines_of("ODD")[1],
            "effect ODD apply: apply returned no externalRef; reconciling"
        );
        h.effects.dispatch();
        h.effects.stop().await;
        assert_eq!(
            h.markers(),
            vec![marker("LOST"), marker("UNSURE"), marker("ODD")]
        );
        let attempts: Vec<i64> = ["LOST", "REFUSED", "UNSURE", "ODD"]
            .iter()
            .map(|id| h.proposal(id).attempts)
            .collect();
        assert_eq!(attempts, vec![1, 1, 1, 1]);
    });
}

// it: logs an end it could not record because the proposal left executing
#[test]
fn logs_an_end_it_could_not_record_because_the_proposal_left_executing() {
    run(async {
        let h = executor();
        flag(h.dir(), "hold-apply");
        let id = h.add("P");
        h.effects.dispatch();
        wait_for(|| h.calls().len() == 1, WAIT).await;
        h.storage
            .end_effect(
                &id,
                EffectEnd::Failed,
                &EffectFields {
                    external_ref: None,
                    failure: Some("another writer".to_string()),
                },
                "2026-10-17T00:00:00.000Z",
            )
            .expect("end effect");
        clear(h.dir(), "hold-apply");
        h.ended(&id).await;
        wait_for(|| h.lines_of(&id).len() == 3, WAIT).await;
        assert_eq!(
            h.lines_of(&id).last().cloned(),
            Some(format!(
                "effect {id} done: fake:1 (not recorded: no longer executing)"
            ))
        );
        let proposal = h.proposal(&id);
        assert_eq!(proposal.status, ProposalStatus::Failed);
        assert_eq!(failure_of(&proposal), Some("another writer"));
        h.effects.stop().await;
    });
}

// it: runs one job per proposal while dispatches repeat during a held check
#[test]
fn runs_one_job_per_proposal_while_dispatches_repeat_during_a_held_check() {
    run(async {
        let h = executor();
        flag(h.dir(), "hold-check");
        let first = h.add("FIRST");
        h.effects.dispatch();
        wait_for(
            || h.has_line(&format!("effect {first} intent committed (attempt 1)")),
            WAIT,
        )
        .await;
        let second = h.add("SECOND");
        for _ in 0..5 {
            h.effects.dispatch();
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        assert_eq!(h.proposal(&first).attempts, 1);
        assert_eq!(h.proposal(&second).attempts, 1);
        for id in [&first, &second] {
            assert_eq!(
                h.intents(id),
                vec![format!("effect {id} intent committed (attempt 1)")]
            );
        }
        clear(h.dir(), "hold-check");
        h.effects.dispatch();
        h.ended(&first).await;
        h.ended(&second).await;
        for id in [&first, &second] {
            assert_eq!(
                h.intents(id),
                vec![format!("effect {id} intent committed (attempt 1)")]
            );
        }
        let mut actual = h.markers();
        actual.sort();
        let mut expected = vec![marker(&first), marker(&second)];
        expected.sort();
        assert_eq!(actual, expected);
        h.effects.stop().await;
    });
}

// it: pauses before apply and leaves the proposal executing until a later run reconciles it
#[test]
fn pauses_before_apply_and_leaves_the_proposal_executing_until_a_later_run_reconciles_it() {
    run(async {
        let h = executor();
        let id = h.add("P");
        h.storage.set_paused(true).expect("pause");
        h.effects.dispatch();
        tokio::time::sleep(Duration::from_millis(50)).await;
        let proposal = h.proposal(&id);
        assert_eq!(proposal.status, ProposalStatus::Approved);
        assert_eq!(proposal.attempts, 0);
        h.storage.set_paused(false).expect("resume");
        flag(h.dir(), "hold-check");
        h.effects.dispatch();
        wait_for(
            || h.has_line(&format!("effect {id} intent committed (attempt 1)")),
            WAIT,
        )
        .await;
        h.storage.set_paused(true).expect("pause");
        clear(h.dir(), "hold-check");
        wait_for(
            || h.has_line(&format!("effect {id} left executing: paused")),
            WAIT,
        )
        .await;
        let proposal = h.proposal(&id);
        assert_eq!(proposal.status, ProposalStatus::Executing);
        assert_eq!(proposal.attempts, 1);
        assert_eq!(h.calls(), Vec::<FakeCall>::new());
        h.storage.set_paused(false).expect("resume");
        h.effects.dispatch();
        h.ended(&id).await;
        let proposal = h.proposal(&id);
        assert_eq!(proposal.status, ProposalStatus::Done);
        assert_eq!(proposal.attempts, 2);
        assert_eq!(h.calls().len(), 1);
        h.effects.stop().await;
    });
}

// it: never throws from dispatch: storage errors are fatal, others are logged, a foreign tool is reported once
#[test]
fn never_throws_from_dispatch_storage_errors_are_fatal_others_are_logged_a_foreign_tool_is_reported_once()
 {
    run(async {
        let h = executor_with(
            |source| {
                vec![
                    inner_of(source),
                    Rc::new(variant(source, "fleet.post")) as Rc<dyn EffectTool>,
                ]
            },
            None,
        );
        let gone = h.add_with("GONE", |p| p.tool = "gone.post".to_string());
        let reserved = h.add_with("RESERVED", |p| p.tool = "fleet.post".to_string());
        h.effects.dispatch();
        h.effects.dispatch();
        assert_eq!(
            *h.lines.borrow(),
            vec![
                format!(
                    "effect {gone} left approved: gone.post is not an effect tool of this daemon"
                ),
                format!(
                    "effect {reserved} left approved: fleet.post is not an effect tool of this daemon"
                ),
            ]
        );
        h.effects.stop().await;
        h.storage.close().expect("close");
        let closed = executor();
        closed.storage.close().expect("close");
        closed.effects.dispatch();
        assert_eq!(closed.fatal.borrow().len(), 1);
        // not ported: the TS registry whose `get` throws a plain `Error`
        // (logged as `effects: registry exploded`, never fatal) cannot be
        // built from a `HashMap`.
        assert!(h.fatal.borrow().is_empty());
    });
}

// it: stops within its bound, then a late job touches no storage, and the next run reconciles it
#[test]
fn stops_within_its_bound_then_a_late_job_touches_no_storage_and_the_next_run_reconciles_it() {
    run(async {
        let db = temp_dir();
        let path = db.path().join("fleet.sqlite");
        let source = temp_dir();
        let lines = Rc::new(RefCell::new(Vec::<String>::new()));
        let fatal = Rc::new(RefCell::new(Vec::<String>::new()));
        let make = |storage: &Rc<Storage>| {
            let lines = Rc::clone(&lines);
            let fatal = Rc::clone(&fatal);
            create_effects(EffectsOptions {
                storage: Rc::clone(storage),
                registry: registry_of(vec![inner_of(source.path())]),
                log: Rc::new(move |line| lines.borrow_mut().push(line.to_string())),
                on_fatal: Rc::new(move |error| {
                    fatal.borrow_mut().push(error.message().to_string())
                }),
                stop_wait_ms: Some(300),
            })
        };
        let storage = Rc::new(open_storage(&path).expect("open"));
        seed_session(&storage);
        storage.record_proposal(&fields("HELD")).expect("proposal");
        let first = make(&storage);
        flag(source.path(), "hold-apply");
        first.dispatch();
        wait_for(|| fake_calls(source.path()).len() == 1, WAIT).await;
        let started = Instant::now();
        first.stop().await;
        let waited = started.elapsed();
        assert!(waited >= Duration::from_millis(290), "{waited:?}");
        assert!(waited < Duration::from_millis(1000), "{waited:?}");
        storage.close().expect("close");
        clear(source.path(), "hold-apply");
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(fatal.borrow().is_empty());
        assert!(!lines.borrow().contains(&"effect HELD applied".to_string()));
        let reopened = Rc::new(Storage::open(&path).expect("reopen"));
        let held = reopened.proposal("HELD").expect("read").expect("held");
        assert_eq!(held.status, ProposalStatus::Executing);
        assert_eq!(held.attempts, 1);
        let second = make(&reopened);
        second.dispatch();
        wait_for(
            || {
                reopened
                    .proposal("HELD")
                    .expect("read")
                    .is_some_and(|p| p.status == ProposalStatus::Done)
            },
            WAIT,
        )
        .await;
        let held = reopened.proposal("HELD").expect("read").expect("held");
        assert_eq!(held.attempts, 2);
        assert_eq!(held.external_ref.as_deref(), Some("fake:1"));
        assert_eq!(fake_calls(source.path()).len(), 1);
        second.stop().await;
        reopened.close().expect("close");
    });
}

// it: touches no storage after an abandoning stop, whether the job was in check or in a failing apply
#[test]
fn touches_no_storage_after_an_abandoning_stop_whether_the_job_was_in_check_or_in_a_failing_apply()
{
    run(async {
        for flags in [&["hold-check"][..], &["hold-apply", "lose-reply"][..]] {
            let h = executor_with(|source| vec![inner_of(source)], Some(100));
            for name in flags {
                flag(h.dir(), name);
            }
            let id = h.add("P");
            h.effects.dispatch();
            wait_for(
                || h.has_line(&format!("effect {id} intent committed (attempt 1)")),
                WAIT,
            )
            .await;
            if flags.contains(&"hold-apply") {
                wait_for(|| h.calls().len() == 1, WAIT).await;
            }
            h.effects.stop().await;
            h.storage.close().expect("close");
            clear(h.dir(), flags[0]);
            tokio::time::sleep(Duration::from_millis(150)).await;
            assert!(h.fatal.borrow().is_empty());
            assert_eq!(
                h.lines_of(&id),
                vec![format!("effect {id} intent committed (attempt 1)")]
            );
        }
    });
}

// it: sends a storage error inside a job to onFatal
#[test]
fn sends_a_storage_error_inside_a_job_to_on_fatal() {
    run(async {
        let h = executor();
        flag(h.dir(), "hold-check");
        let id = h.add("P");
        h.effects.dispatch();
        wait_for(
            || h.has_line(&format!("effect {id} intent committed (attempt 1)")),
            WAIT,
        )
        .await;
        h.storage.close().expect("close");
        clear(h.dir(), "hold-check");
        wait_for(|| h.fatal.borrow().len() == 1, WAIT).await;
        h.effects.stop().await;
    });
}

// it: stops a job held in check before its apply
#[test]
fn stops_a_job_held_in_check_before_its_apply() {
    run(async {
        let h = executor_with(|source| vec![inner_of(source)], Some(2000));
        flag(h.dir(), "hold-check");
        let id = h.add("P");
        h.effects.dispatch();
        wait_for(
            || h.has_line(&format!("effect {id} intent committed (attempt 1)")),
            WAIT,
        )
        .await;
        // Rust futures are lazy: `stop` runs on its own task and sets
        // `stopping` before the check is released.
        let stopped = {
            let effects = Rc::clone(&h.effects);
            tokio::task::spawn_local(async move { effects.stop().await })
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
        clear(h.dir(), "hold-check");
        stopped.await.expect("stop");
        assert!(h.has_line(&format!("effect {id} left executing: daemon stopping")));
        assert_eq!(h.proposal(&id).status, ProposalStatus::Executing);
        assert_eq!(h.calls(), Vec::<FakeCall>::new());
    });
}

struct Fixture {
    fleet: Fleet,
    data: TempDir,
    source: TempDir,
    _harness: TempDir,
}

impl Fixture {
    fn config_dir(&self) -> PathBuf {
        self.fleet.config_dir()
    }

    fn data_dir(&self) -> PathBuf {
        self.data.path().join("data")
    }

    fn source(&self) -> &Path {
        self.source.path()
    }
}

fn fleet() -> Fixture {
    let harness = temp_dir();
    let fake = install_fake_harness(harness.path());
    let fleet = write_fleet(FleetFixture {
        toml: Some(format!(
            "timezone = \"UTC\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n",
            platform::node_path().display(),
            fake.display(),
            fake.display()
        )),
        agents: files(&[
            (
                "alpha.md",
                &agent_file_default(&format!(
                    "harness:\n  kind: claude\ntools: [{FAKE_EFFECT}]\nautonomy:\n  {FAKE_EFFECT}: propose"
                )),
            ),
            (
                "beta.md",
                &agent_file_default(&format!(
                    "harness:\n  kind: claude\ntools: [{FAKE_EFFECT}]\nautonomy:\n  {FAKE_EFFECT}: act"
                )),
            ),
        ]),
        projects: None,
    });
    Fixture {
        fleet,
        data: temp_dir(),
        source: temp_dir(),
        _harness: harness,
    }
}

fn seed(fixture: &Fixture, body: impl FnOnce(&Storage)) {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(fixture.data_dir())
        .expect("data dir");
    let storage = open_storage(fixture.data_dir().join("fleet.sqlite")).expect("open");
    let run = seed_session(&storage);
    body(&storage);
    storage.end_run(run, RunEnd::Clean).expect("end run");
    storage.close().expect("close");
}

fn proposal_of(fixture: &Fixture, id: &str) -> Value {
    let rows = raw_rows(
        &fixture.data_dir(),
        "SELECT status, attempts, external_ref FROM proposals WHERE id = ?",
        &[&id],
    );
    Value::Object(rows.into_iter().next().expect("a proposal"))
}

fn runs_of(fixture: &Fixture) -> Vec<Value> {
    raw_rows(
        &fixture.data_dir(),
        "SELECT clean, reason FROM daemon_runs ORDER BY id",
        &[],
    )
    .into_iter()
    .map(Value::Object)
    .collect()
}

async fn with_daemon<F, Fut>(fixture: &Fixture, body: F)
where
    F: FnOnce(Rc<fleet::daemon::daemon::Daemon>, Rc<RefCell<Vec<String>>>) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let lines = Rc::new(RefCell::new(Vec::<String>::new()));
    let mut options = fleet::daemon::daemon::DaemonOptions::new(
        fixture.config_dir(),
        fixture.data_dir(),
        common::support::panic_on_fatal(),
    );
    options.cli = Some(env!("CARGO_BIN_EXE_fleet").into());
    let mut registry = builtin_tools();
    registry.insert(FAKE_EFFECT.to_string(), fake_effect(fixture.source()));
    options.registry = Some(Rc::new(registry));
    let sink = Rc::clone(&lines);
    options.log = Some(Rc::new(move |line| {
        sink.borrow_mut().push(line.to_string())
    }));
    let daemon = Rc::new(start_daemon(options).await.expect("start"));
    body(Rc::clone(&daemon), Rc::clone(&lines)).await;
    daemon.stop().await.expect("stop");
}

async fn owner(socket: &Path, method: &str) -> Value {
    call(socket, json!({"method": method, "params": {}})).await
}

fn has(lines: &Rc<RefCell<Vec<String>>>, line: &str) -> bool {
    lines.borrow().iter().any(|found| found == line)
}

async fn propose(
    daemon: &fleet::daemon::daemon::Daemon,
    files: &sessions::Files,
    agent: &str,
    summary: &str,
) -> Value {
    let args = files.file(&json!({"text": summary}).to_string());
    let (ran, _) = sessions::session(
        daemon,
        Some(agent),
        &[sessions::argv(&[
            "fleet",
            "propose",
            FAKE_EFFECT,
            "--args-file",
            &args,
            "--summary",
            summary,
        ])],
    )
    .await;
    assert_eq!(ran[0].status, 0, "propose failed: {}", ran[0].stderr);
    ran[0].json()
}

async fn owner_with(socket: &Path, method: &str, params: Value) -> Value {
    call(socket, json!({"method": method, "params": params})).await
}

fn intents(lines: &Rc<RefCell<Vec<String>>>, id: &str) -> Vec<String> {
    lines
        .borrow()
        .iter()
        .filter(|line| line.starts_with(&format!("effect {id} intent")))
        .cloned()
        .collect()
}

// it: runs a proposal on approve, an act proposal without approval, and stops before apply while paused until resume
#[test]
fn runs_a_proposal_on_approve_an_act_proposal_without_approval_and_stops_before_apply_while_paused_until_resume()
 {
    run(async {
        let fixture = fleet();
        let source = fixture.source().to_path_buf();
        with_daemon(&fixture, |daemon, lines| async move {
            let files = sessions::Files::new();
            let socket = daemon.socket_path.clone();
            let pending = propose(&daemon, &files, "alpha", "needs approval").await;
            assert_eq!(pending["status"], json!("pending"));
            let pending_id = pending["id"].as_str().expect("id").to_string();
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert!(fake_calls(&source).is_empty());
            let approved = owner_with(&socket, "approve", json!({"id": pending_id})).await;
            subset(
                &approved,
                &json!({"ok": true, "result": {"status": "approved"}}),
            );
            let done = format!("effect {pending_id} done: fake:1");
            wait_for(|| has(&lines, &done), WAIT).await;

            let acted = propose(&daemon, &files, "beta", "acts at once").await;
            assert_eq!(acted["status"], json!("approved"));
            let acted_id = acted["id"].as_str().expect("id").to_string();
            let done = format!("effect {acted_id} done: fake:2");
            wait_for(|| has(&lines, &done), WAIT).await;

            let later = propose(&daemon, &files, "alpha", "approved while held").await;
            let later_id = later["id"].as_str().expect("id").to_string();
            flag(&source, "hold-check");
            let held = propose(&daemon, &files, "beta", "held in check").await;
            let held_id = held["id"].as_str().expect("id").to_string();
            let committed = |id: &str| format!("effect {id} intent committed (attempt 1)");
            wait_for(|| has(&lines, &committed(&held_id)), WAIT).await;
            for _ in 0..3 {
                owner_with(&socket, "resume", json!({})).await;
            }
            owner_with(&socket, "approve", json!({"id": later_id})).await;
            wait_for(|| has(&lines, &committed(&later_id)), WAIT).await;
            assert_eq!(intents(&lines, &held_id), [committed(&held_id)]);
            owner_with(&socket, "pause", json!({})).await;
            clear(&source, "hold-check");
            for id in [&held_id, &later_id] {
                let paused = format!("effect {id} left executing: paused");
                wait_for(|| has(&lines, &paused), WAIT).await;
            }
            assert_eq!(fake_calls(&source).len(), 2);
            owner_with(&socket, "resume", json!({})).await;
            for id in [&held_id, &later_id] {
                let prefix = format!("effect {id} done: fake:");
                wait_for(
                    || lines.borrow().iter().any(|line| line.starts_with(&prefix)),
                    WAIT,
                )
                .await;
                assert_eq!(
                    intents(&lines, id),
                    [
                        format!("effect {id} intent committed (attempt 1)"),
                        format!("effect {id} intent committed (attempt 2)"),
                    ]
                );
            }
            let markers: Vec<String> = fake_calls(&source)
                .into_iter()
                .map(|call| call.marker)
                .collect();
            assert_eq!(markers[..2], [marker(&pending_id), marker(&acted_id)]);
            let mut rest = markers[2..].to_vec();
            rest.sort();
            let mut expected = vec![marker(&held_id), marker(&later_id)];
            expected.sort();
            assert_eq!(rest, expected);
        })
        .await;
    });
}

// it: reconciles at start a proposal left executing, and runs nothing while paused at start
#[test]
fn reconciles_at_start_a_proposal_left_executing_and_runs_nothing_while_paused_at_start() {
    run(async {
        let fixture = fleet();
        seed(&fixture, |storage| {
            storage.record_proposal(&fields("LEFT")).expect("proposal");
            storage.begin_effect("LEFT").expect("begin effect");
            storage
                .record_proposal(&fields("WAITING"))
                .expect("proposal");
            storage.set_paused(true).expect("pause");
        });
        fs::write(
            fixture.source().join("calls.jsonl"),
            format!("{}\n", json!({"marker": marker("LEFT"), "args": {}})),
        )
        .expect("calls");
        with_daemon(&fixture, |daemon, lines| async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            let started: Vec<String> = lines
                .borrow()
                .iter()
                .filter(|line| line.starts_with("effect "))
                .cloned()
                .collect();
            assert_eq!(started, Vec::<String>::new());
            owner(&daemon.socket_path, "resume").await;
            wait_for(|| has(&lines, "effect WAITING done: fake:2"), WAIT).await;
            assert!(has(&lines, "effect LEFT done: found fake:1"));
        })
        .await;
        assert_eq!(
            proposal_of(&fixture, "LEFT"),
            json!({"status": "done", "attempts": 2, "external_ref": "fake:1"})
        );
        assert_eq!(fake_calls(fixture.source()).len(), 2);
    });
}

// it: ends the run clean within the stop bound while an apply holds, and the restart reconciles it with one call
#[test]
fn ends_the_run_clean_within_the_stop_bound_while_an_apply_holds_and_the_restart_reconciles_it_with_one_call()
 {
    run(async {
        let fixture = fleet();
        seed(&fixture, |storage| {
            storage.record_proposal(&fields("HELD")).expect("proposal");
        });
        flag(fixture.source(), "hold-apply");
        let started = Rc::new(RefCell::new(Instant::now()));
        let mark = Rc::clone(&started);
        let source = fixture.source().to_path_buf();
        with_daemon(&fixture, |_daemon, _lines| async move {
            wait_for(|| fake_calls(&source).len() == 1, WAIT).await;
            *mark.borrow_mut() = Instant::now();
        })
        .await;
        let waited = started.borrow().elapsed();
        assert!(waited >= Duration::from_millis(1900), "{waited:?}");
        assert!(waited < Duration::from_millis(4000), "{waited:?}");
        assert_eq!(
            runs_of(&fixture).last().cloned(),
            Some(json!({"clean": 1, "reason": "clean"}))
        );
        clear(fixture.source(), "hold-apply");
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(proposal_of(&fixture, "HELD")["status"], "executing");
        with_daemon(&fixture, |_daemon, lines| async move {
            wait_for(|| has(&lines, "effect HELD done: found fake:1"), WAIT).await;
        })
        .await;
        assert_eq!(fake_calls(fixture.source()).len(), 1);
    });
}

struct Crashed {
    first: common::support::SpawnedDaemon,
    second: common::support::SpawnedDaemon,
    calls_at_kill: usize,
}

async fn crash(fixture: &Fixture, hold: &str, reached: impl Fn(&str) -> bool) -> Crashed {
    let source = path_text(fixture.source());
    let env = [("FAKE_EFFECT_DIR", source.as_str())];
    let start = || {
        spawn_daemon_command(
            effect_daemon::command(),
            &fixture.config_dir(),
            &fixture.data_dir(),
            &env,
        )
    };
    flag(fixture.source(), hold);
    let mut first = start();
    first.ready().await.expect("first daemon");
    wait_for(|| reached(&first.stderr()), WAIT).await;
    first.signal(sigkill());
    first.exit().await;
    let calls_at_kill = fake_calls(fixture.source()).len();
    clear(fixture.source(), hold);
    let mut second = start();
    second.ready().await.expect("second daemon");
    Crashed {
        first,
        second,
        calls_at_kill,
    }
}

fn sigkill() -> i32 {
    9
}

fn sigterm() -> i32 {
    15
}

// it: kill -9 on effect intent committed: the restart applies once and records done
#[test]
fn kill_9_on_effect_intent_committed_the_restart_applies_once_and_records_done() {
    run(async {
        let fixture = fleet();
        seed(&fixture, |storage| {
            storage.record_proposal(&fields("P")).expect("proposal");
        });
        let mut crashed = crash(&fixture, "hold-check", |stderr| {
            stderr.contains("effect P intent committed (attempt 1)")
        })
        .await;
        assert_eq!(crashed.calls_at_kill, 0);
        wait_for(
            || crashed.second.stderr().contains("effect P done: fake:1"),
            WAIT,
        )
        .await;
        crashed.second.signal(sigterm());
        assert_eq!(crashed.second.exit().await, Some(0));
        assert!(!crashed.first.stderr().contains("effect P applied"));
        assert!(
            crashed
                .second
                .stderr()
                .contains("effect P intent committed (attempt 2)")
        );
        assert_eq!(
            fake_calls(fixture.source()),
            vec![FakeCall {
                marker: marker("P"),
                args: json!({"text": "post P"})
            }]
        );
        assert_eq!(
            proposal_of(&fixture, "P"),
            json!({"status": "done", "attempts": 2, "external_ref": "fake:1"})
        );
    });
}

// it: kill -9 after the apply is counted: the restart reconciles to done without a second call
#[test]
fn kill_9_after_the_apply_is_counted_the_restart_reconciles_to_done_without_a_second_call() {
    run(async {
        let fixture = fleet();
        seed(&fixture, |storage| {
            storage.record_proposal(&fields("P")).expect("proposal");
        });
        let source = fixture.source().to_path_buf();
        let mut crashed = crash(&fixture, "hold-apply", |_| fake_calls(&source).len() == 1).await;
        assert_eq!(crashed.calls_at_kill, 1);
        wait_for(
            || {
                crashed
                    .second
                    .stderr()
                    .contains("effect P done: found fake:1")
            },
            WAIT,
        )
        .await;
        crashed.second.signal(sigterm());
        assert_eq!(crashed.second.exit().await, Some(0));
        assert!(!crashed.first.stderr().contains("effect P applied"));
        assert!(!crashed.second.stderr().contains("effect P applied"));
        assert_eq!(fake_calls(fixture.source()).len(), 1);
        assert_eq!(
            proposal_of(&fixture, "P"),
            json!({"status": "done", "attempts": 2, "external_ref": "fake:1"})
        );
    });
}

// it: kill -9 after the apply with cannot-tell: the restart records unknown with one call, and settle settles it
#[test]
fn kill_9_after_the_apply_with_cannot_tell_the_restart_records_unknown_with_one_call_and_settle_settles_it()
 {
    run(async {
        let fixture = fleet();
        seed(&fixture, |storage| {
            storage.record_proposal(&fields("P")).expect("proposal");
        });
        flag(fixture.source(), "cannot-tell");
        let source = fixture.source().to_path_buf();
        let mut crashed = crash(&fixture, "hold-apply", |_| fake_calls(&source).len() == 1).await;
        assert_eq!(crashed.calls_at_kill, 1);
        wait_for(
            || {
                crashed
                    .second
                    .stderr()
                    .contains("effect P unknown: reconcile cannot tell")
            },
            WAIT,
        )
        .await;
        assert_eq!(proposal_of(&fixture, "P")["status"], "unknown");
        let stderr = crashed.second.stderr();
        let socket = Regex::new(r"daemon ready (\S+)")
            .expect("regex")
            .captures(&stderr)
            .map(|found| found[1].to_string())
            .expect("the socket path");
        let settled = call(
            Path::new(&socket),
            json!({"method": "settle", "params": {"id": "P", "outcome": "done"}}),
        )
        .await;
        subset(&settled, &json!({"ok": true, "result": {"status": "done"}}));
        crashed.second.signal(sigterm());
        assert_eq!(crashed.second.exit().await, Some(0));
        assert_eq!(fake_calls(fixture.source()).len(), 1);
    });
}
