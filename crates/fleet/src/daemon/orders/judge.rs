//! How far an order is, from what is recorded and what was last read. Nothing
//! here asks anyone: the same record always gives the same answer.

use super::drive::{self, lost, stalled, suspended};
use super::look::{Check, CheckState, OpenPull, Pull};
use super::review::{Axis, Stuck, Turn, attack_tests, runs, turn};
use super::workflow::step_of;
use super::{Evidence, WAY_OUT, last, pending, plan_digest};
use crate::storage::db::{OrderFact, OrderPhase};
use crate::time::iso_string;
use serde::Serialize;
use serde_json::Value;

pub const PLAN: &str = "plan.ready";
const LOCAL: &str = "checks.local";
const SPEC: &str = "review.spec";
const TESTS: &str = "review.attack_tests";
pub const ARCHIVE: &str = "plan.archived";
pub const CHECKS: &str = "checks.required";
pub const BASE: &str = "base.current";
/// Only an order that touches one has it, whatever its recipe.
pub const RESERVED: &str = "paths.reserved";
const NO_PR: &str = "the branch has no PR";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Standing {
    Given,
    /// Its agent says so, of this very change. Fleet did not check it.
    Declared,
    /// Something outside runs.
    Waiting,
    /// It was given for the PR as last read, which can have moved since.
    Unread,
    Missing,
}

impl Standing {
    pub fn is_given(self) -> bool {
        matches!(self, Self::Given | Self::Declared)
    }
}

/// One piece of evidence: whether the order has it, else what it lacks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Piece {
    pub name: String,
    pub from: String,
    /// The recipe's condition for asking it, when it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    /// What a step of the project's own asks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask: Option<String>,
    pub state: Standing,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// The blocking objections that its agent alone answered: the owner gives
    /// this piece, and nobody else.
    #[serde(skip)]
    pub contested: usize,
}

/// Closed set of structured hold kinds the owner's window tells apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum HoldKind {
    Closed,
    Several,
    Unchecked,
    Moving,
    Unread,
    Contested,
    Command,
    Reserved,
    Stalled,
    ThreadGone,
    ThreadResolved,
    ThreadFailed,
    Terminal,
    Paused,
}

/// How this Fleet was installed, when that decides which update command repairs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Install {
    Clone,
    Plugin,
    Linked,
}

/// Structured hold payload sent only on `desktop-orders` to the owner's window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Held {
    pub kind: HoldKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install: Option<Install>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub axis: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pulls: Vec<OpenPull>,
}

/// Typed hold reason captured at the exact place that holds an order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HoldReason {
    Closed,
    Several {
        count: usize,
        pulls: Vec<OpenPull>,
    },
    Unchecked {
        base: String,
    },
    Moving {
        axis: Axis,
        count: usize,
    },
    Unread {
        axis: Axis,
        count: usize,
        command: Option<String>,
        reason: String,
    },
    Contested {
        count: usize,
    },
    Command {
        file: Option<String>,
        reason: String,
    },
    Reserved {
        file: String,
        base: String,
    },
    Stalled {
        count: u64,
    },
    ThreadGone,
    ThreadResolved,
    ThreadFailed,
    Terminal,
    Paused,
}

impl HoldReason {
    /// An earlier Fleet named the open PRs in the sentence alone: a window reads them there.
    pub fn is_whole(&self) -> bool {
        !matches!(self, Self::Several { pulls, .. } if pulls.is_empty())
    }

    pub fn kind(&self) -> HoldKind {
        match self {
            Self::Closed => HoldKind::Closed,
            Self::Several { .. } => HoldKind::Several,
            Self::Unchecked { .. } => HoldKind::Unchecked,
            Self::Moving { .. } => HoldKind::Moving,
            Self::Unread { .. } => HoldKind::Unread,
            Self::Contested { .. } => HoldKind::Contested,
            Self::Command { .. } => HoldKind::Command,
            Self::Reserved { .. } => HoldKind::Reserved,
            Self::Stalled { .. } => HoldKind::Stalled,
            Self::ThreadGone => HoldKind::ThreadGone,
            Self::ThreadResolved => HoldKind::ThreadResolved,
            Self::ThreadFailed => HoldKind::ThreadFailed,
            Self::Terminal => HoldKind::Terminal,
            Self::Paused => HoldKind::Paused,
        }
    }

    pub fn into_held(self, machine: Option<String>, install: Option<Install>) -> Held {
        let mut held = Held {
            kind: self.kind(),
            machine,
            file: None,
            command: None,
            install: None,
            count: None,
            axis: None,
            base: None,
            reason: None,
            pulls: Vec::new(),
        };
        match self {
            Self::Closed
            | Self::ThreadGone
            | Self::ThreadResolved
            | Self::ThreadFailed
            | Self::Terminal
            | Self::Paused => {}
            Self::Several { count, pulls } => {
                held.count = Some(count as u64);
                held.pulls = pulls;
            }
            Self::Unchecked { base } => {
                held.base = Some(base);
            }
            Self::Moving { axis, count } => {
                held.axis = Some(axis.as_str().to_string());
                held.count = Some(count as u64);
            }
            Self::Unread {
                axis,
                count,
                command,
                reason,
            } => {
                held.axis = Some(axis.as_str().to_string());
                held.count = Some(count as u64);
                held.command = command;
                held.reason = Some(reason);
            }
            Self::Contested { count } => {
                held.count = Some(count as u64);
            }
            Self::Command { file, reason } => {
                held.reason = file.is_none().then_some(reason);
                held.file = file;
                held.install = install;
            }
            Self::Reserved { file, base } => {
                held.file = Some(file);
                held.base = Some(base);
            }
            Self::Stalled { count } => {
                held.count = Some(count);
            }
        }
        held
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judgement {
    pub phase: OrderPhase,
    /// What stops the order until the owner acts.
    pub hold: Option<String>,
    /// Structured reason matching `hold`, when the order is held.
    pub hold_reason: Option<HoldReason>,
    /// Whether that is the wait for GitHub alone, which a question of its agent goes before.
    pub waits_long: bool,
    /// The axes whose objections they arbitrate, while that is what stops it.
    pub contested: Vec<&'static str>,
    /// The axes currently in `Turn::Stuck`, whose review cap or failure count
    /// an explicit owner retry resets.
    pub stuck: Vec<&'static str>,
    /// Why its owner put it aside. Nothing holds it then: it waits for nobody.
    pub suspended: Option<String>,
    pub evidence: Vec<Piece>,
    /// The review that runs, even of an earlier version: its agent is not woken before it ends.
    pub review: Option<String>,
    /// The names of what its agent can give now, whatever checks run. None while a review runs.
    pub owes: Vec<String>,
    /// Whether the change is worth a reviewer: an open PR the owner need not
    /// look at, whose required checks passed, of an order nobody put aside.
    pub reviewable: bool,
}

impl Judgement {
    /// Takes back what only the PR could prove, once its last read is old.
    pub fn doubt(&mut self) {
        let of_pr = |piece: &&mut Piece| ![PLAN, ARCHIVE].contains(&piece.name.as_str());
        for piece in self.evidence.iter_mut().filter(of_pr) {
            if piece.state.is_given() {
                // What was said of a version nobody can name now says nothing.
                piece.why = None;
                piece.state = Standing::Unread;
            }
        }
    }

    pub fn asks(&self, name: &str) -> bool {
        self.evidence.iter().any(|piece| piece.name == name)
    }

    /// The piece to give first: the plan, then a check that did not pass, then
    /// the others in the recipe's order, and last what the owner arbitrates. What its
    /// agent can give now goes before what something outside runs for. While the checks
    /// run, all but the plan comes after them in any recipe.
    pub fn first_missing(&self) -> Option<&Piece> {
        let run = |piece: &Piece| piece.name == CHECKS && piece.state == Standing::Waiting;
        let run = self.evidence.iter().any(run);
        let rank = |piece: &&Piece| match piece.name.as_str() {
            PLAN => 0,
            CHECKS if piece.state == Standing::Missing => 1,
            CHECKS => 2,
            _ if !run && piece.contested == 0 => 2,
            _ => 3,
        };
        let missing = self.evidence.iter().filter(|piece| !piece.state.is_given());
        let first = missing.min_by_key(rank)?;
        let owed = || {
            let mut all = self.evidence.iter();
            all.find(|piece| self.owes.first() == Some(&piece.name))
        };
        match first.state {
            Standing::Waiting => owed().or(Some(first)),
            _ => Some(first),
        }
    }

    /// The names of what is not given yet.
    pub fn missing(&self) -> Vec<&str> {
        self.evidence
            .iter()
            .filter(|piece| !piece.state.is_given())
            .map(|piece| piece.name.as_str())
            .collect()
    }
}

/// The required checks in this state.
fn in_state(pull: &Pull, state: CheckState) -> Vec<&Check> {
    // Nobody asked for one that was skipped when the base requires none.
    if state == CheckState::Skipped && pull.unruled.is_some() {
        return Vec::new();
    }
    let all = pull.checks.iter();
    all.filter(|check| check.state == state).collect()
}

/// The required checks that the agent can act on now, by state. One that failed or was
/// skipped is its own at once, any other only when nothing that runs can give it.
pub fn actionable(pull: &Pull) -> Vec<(CheckState, Vec<&Check>)> {
    let runs = !in_state(pull, CheckState::Running).is_empty();
    let own = |check: &&Check| match (check.state, &pull.awaited) {
        (CheckState::Failed | CheckState::Skipped, _) => true,
        (_, Some(wait)) => wait.lost.contains(check),
        (_, None) => !runs,
    };
    let states = [
        CheckState::Failed,
        CheckState::Skipped,
        CheckState::Unread,
        CheckState::Missing,
    ];
    let all = states.into_iter().map(|state| {
        let held = in_state(pull, state).into_iter();
        (state, held.filter(own).collect::<Vec<_>>())
    });
    all.filter(|(_, held)| !held.is_empty()).collect()
}

/// The checks that the piece speaks of while the agent can act on none: those in the
/// first state that holds one.
fn waited(pull: &Pull) -> Option<(CheckState, Vec<&Check>)> {
    // What the missing ones wait for is named then, before any other that runs.
    let both = pull.awaited.as_ref().is_some_and(|wait| {
        !wait.runs.is_empty() && !in_state(pull, CheckState::Missing).is_empty()
    });
    let states = [CheckState::Unread, CheckState::Running, CheckState::Missing];
    let mut held = states
        .into_iter()
        .filter(|state| !(both && *state == CheckState::Running))
        .map(|state| (state, in_state(pull, state)));
    held.find(|(_, checks)| !checks.is_empty())
}

fn checks(pull: &Pull) -> (Standing, Option<String>) {
    let own = actionable(pull);
    if !own.is_empty() {
        let each: Vec<String> = own.iter().map(|(state, held)| says(*state, held)).collect();
        return (Standing::Missing, Some(each.join("; ")));
    }
    if let Some((state, held)) = waited(pull) {
        let since = pull.awaited.as_ref().map(|wait| iso_string(wait.since));
        let said = says(state, &held);
        let (standing, why) = match (state, &pull.awaited, since) {
            (CheckState::Missing, Some(wait), Some(since)) => (
                Standing::Waiting,
                format!(
                    "{} waits for earlier checks on this commit: {}; awaited since {since}",
                    names(&held),
                    wait.runs.join(", ")
                ),
            ),
            (CheckState::Unread, Some(wait), Some(since)) => (
                Standing::Waiting,
                format!(
                    "{said}, and some still run: {}; awaited since {since}",
                    wait.runs.join(", ")
                ),
            ),
            (CheckState::Running, _, Some(since)) => {
                (Standing::Waiting, format!("{said}; awaited since {since}"))
            }
            (CheckState::Running, ..) => (Standing::Waiting, said),
            _ => (Standing::Missing, said),
        };
        return (standing, Some(why));
    }
    if let Some(unruled) = &pull.unruled {
        let all = pull.checks.iter();
        let passed = all
            .filter(|check| check.state == CheckState::Passed)
            .count();
        let (state, why) = match (passed, unruled.waits) {
            (0, true) => (Standing::Waiting, "no check has run yet".into()),
            (0, false) => (Standing::Missing, "no check ran on this commit".into()),
            (_, true) => (
                Standing::Waiting,
                format!("{passed} passed, and another can still come"),
            ),
            (_, false) => (
                Standing::Given,
                format!(
                    "{} requires no check: {passed} passed on this commit",
                    pull.base
                ),
            ),
        };
        return (state, Some(why));
    }
    if pull.checks.is_empty() {
        return (
            Standing::Missing,
            Some(format!("no check {} requires is known", pull.base)),
        );
    }
    (Standing::Given, None)
}

/// Where a piece stands that the agent handed over, and that waits for GitHub: it took
/// the place of what was handed over before it.
fn waits(facts: &[OrderFact]) -> Option<(Standing, Option<String>)> {
    pending::kept(facts)?;
    let why = "it was handed over, and waits for GitHub to say how the PR stands";
    Some((Standing::Waiting, Some(why.into())))
}

/// What became of these checks, as each message says it.
fn says(state: CheckState, held: &[&Check]) -> String {
    let says = match state {
        CheckState::Failed => "failed",
        CheckState::Skipped => "was skipped, which is no pass",
        CheckState::Unread => "is among too many checks to read",
        CheckState::Running => "runs",
        CheckState::Missing | CheckState::Passed => "has not run on this commit",
    };
    format!("{} {says}", names(held))
}

fn names(held: &[&Check]) -> String {
    let names: Vec<&str> = held.iter().map(|check| check.name.as_str()).collect();
    names.join(", ")
}

/// Whether the agent handed over the very change of `pull`, and what it said at `said`.
fn submitted(facts: &[OrderFact], pull: Option<&Pull>, said: &str) -> (Standing, Option<String>) {
    if let Some(waits) = waits(facts) {
        return waits;
    }
    let change = pull.map(|pull| pull.change.as_str());
    let of_now = |fact: &&OrderFact| change.is_some_and(|change| fact.body["change"] == change);
    let taken = pending::taken(facts).map(|(_, fact)| fact);
    if let Some(fact) = taken.filter(of_now) {
        let said = fact
            .body
            .pointer(said)
            .and_then(Value::as_str)
            .map(str::to_string);
        return (Standing::Declared, said);
    }
    let why = match pull {
        Some(_) => "this version was not handed over with `fleet order submit`",
        None => NO_PR,
    };
    (Standing::Missing, Some(why.into()))
}

fn axis_of(name: &str) -> Option<Axis> {
    Axis::ALL.into_iter().find(|axis| axis.evidence() == name)
}

fn standing(turn: Turn, facts: &[OrderFact], pull: &Pull) -> (Standing, Option<String>) {
    match turn {
        Turn::Agent(why) => waits(facts).unwrap_or((Standing::Missing, Some(why))),
        // What waits can be of a commit that GitHub does not show yet.
        Turn::Read => waits(facts).unwrap_or((Standing::Given, None)),
        Turn::Declared(said) => (Standing::Declared, Some(said)),
        Turn::Stuck(_, why) | Turn::Contested { why, .. } => (Standing::Missing, Some(why)),
        Turn::Due { round, .. } => (
            Standing::Waiting,
            Some(if pull.unruled.is_some() {
                format!("round {round} starts once the checks pass")
            } else {
                format!("round {round} starts once the required checks pass")
            }),
        ),
        Turn::Runs { round } => (Standing::Waiting, Some(format!("round {round} runs"))),
    }
}

/// Whether the plan last handed over is the one archived.
fn archived(facts: &[OrderFact]) -> bool {
    let kept = last(facts, "archive").and_then(|fact| fact.body["plan"].as_str());
    kept.is_some() && kept == plan_digest(facts)
}

fn piece(asked: &Evidence, facts: &[OrderFact], pull: Option<&Pull>) -> Piece {
    let no_pr = || (Standing::Missing, Some(NO_PR.to_string()));
    let mut contested = 0;
    let (state, why) = match asked.name.as_str() {
        PLAN if plan_digest(facts).is_some() => (Standing::Given, None),
        PLAN => (
            Standing::Missing,
            Some("no READY plan was handed over with `fleet order plan`".into()),
        ),
        CHECKS => pull.map_or_else(no_pr, checks),
        LOCAL => submitted(facts, pull, "/checks"),
        SPEC if pending::taken(facts).is_some_and(|(_, fact)| {
            // It answers one plan.
            fact.body["plan"].as_str() != plan_digest(facts)
        }) =>
        {
            (
                Standing::Missing,
                Some(
                    "the plan changed: say how the change answers it with `fleet order submit`"
                        .into(),
                ),
            )
        }
        SPEC => submitted(facts, pull, "/spec"),
        TESTS => pull.map_or_else(no_pr, |pull| {
            standing(attack_tests(facts, pull), facts, pull)
        }),
        name if axis_of(name).is_some() => match (axis_of(name), pull) {
            (Some(axis), Some(pull)) => {
                let turn = turn(axis, asked.each, facts, pull);
                if let Turn::Contested { blocking, .. } = turn {
                    contested = blocking;
                }
                standing(turn, facts, pull)
            }
            _ => no_pr(),
        },
        name if step_of(name).is_some() => {
            let said = format!("/steps/{}", step_of(name).unwrap_or_default());
            submitted(facts, pull, &said)
        }
        ARCHIVE if archived(facts) => (Standing::Given, None),
        ARCHIVE => (
            Standing::Missing,
            Some("the plan is not archived with `fleet order archive <path>`".into()),
        ),
        BASE => match pull {
            None => no_pr(),
            Some(pull) if pull.behind => (
                Standing::Missing,
                Some(format!("{} moved: merge it into the branch", pull.base)),
            ),
            Some(_) => (Standing::Given, None),
        },
        _ => (
            Standing::Missing,
            Some("this version of Fleet does not record it yet".into()),
        ),
    };
    Piece {
        name: asked.name.clone(),
        from: if contested > 0 {
            "owner".into()
        } else {
            asked.from.clone()
        },
        when: asked.when.clone(),
        ask: asked.ask.clone(),
        state,
        why,
        contested,
    }
}

/// What a change to a reserved path has to give up. Its agent can: the owner is
/// only called if it does not.
fn reserved(pull: &Pull) -> Option<Piece> {
    let path = pull.raised.as_ref()?;
    Some(Piece {
        name: RESERVED.into(),
        from: "author".into(),
        when: None,
        ask: None,
        state: Standing::Missing,
        why: Some(format!(
            "it changes {path}, which no order may: put it back as it is on {}. When the request cannot do without it, {WAY_OUT}",
            pull.base
        )),
        contested: 0,
    })
}

/// The reviews that wait for the owner, once their decision is all that is left.
/// The base and the archive of the plan come after it.
pub fn contested(evidence: &[Piece]) -> Vec<&Piece> {
    let left = evidence.iter().filter(|piece| !piece.state.is_given());
    let (owners, others): (Vec<&Piece>, Vec<&Piece>) = left.partition(|piece| piece.contested > 0);
    let after = |piece: &&Piece| [BASE, ARCHIVE].contains(&piece.name.as_str());
    if others.iter().all(after) {
        owners
    } else {
        Vec::new()
    }
}

/// What the owner is asked about that many objections.
fn arbitration(blocking: usize) -> String {
    let objections = if blocking == 1 {
        "objection"
    } else {
        "objections"
    };
    format!(
        "{blocking} blocking {objections} that only its agent answered: `fleet order retry <id>` has the change checked again, or merge its PR on GitHub as it is"
    )
}

fn hold(pull: &Pull) -> Option<(HoldReason, String)> {
    let Pull { number, base, .. } = pull;
    if pull.state == "CLOSED" {
        return Some((
            HoldReason::Closed,
            format!("PR #{number} is closed: reopen it or abandon the order"),
        ));
    }
    if pull.open > 1 && pull.state == "OPEN" {
        let named = if pull.several.is_empty() {
            format!("#{number}")
        } else {
            pull.several.join(", ")
        };
        return Some((
            HoldReason::Several {
                count: pull.open,
                pulls: pull.open_pulls.clone(),
            },
            format!(
                "{} open PRs come from its folder: {named}. Only #{number} carries the order. Close any other on GitHub without merging it, since its merge would end the order. Its work can open again from a branch that this folder was never on",
                pull.open
            ),
        ));
    }
    let unruled = pull.unruled.as_ref()?;
    let mut states = pull.checks.iter().map(|check| check.state);
    let silent = !unruled.waits && states.all(|state| state == CheckState::Skipped);
    silent.then(|| {
        (
            HoldReason::Unchecked { base: base.clone() },
            format!(
                "no check ran on PR #{number} and {base} requires none, so nothing proves the change. You need no administrator rights: take the PR out of draft if its CI skips drafts, start a workflow on its branch, or add one to {base} and merge {base} into the branch. The order goes on by itself once a check reports"
            ),
        )
    })
}

/// Why the owner hears of an order that waits for GitHub alone, once that lasts. It
/// names no run: each one that ends would tell them again.
fn long_wait(pull: &Pull) -> Option<String> {
    let since = iso_string(pull.awaited.as_ref().filter(|wait| wait.late)?.since);
    Some(format!(
        "a long wait on GitHub since {since}: its CI has not ended on the last commit of PR #{}, and its agent has nothing to do. Look at its runs on GitHub. The order goes on by itself once they end",
        pull.number
    ))
}

/// `tried` says that Fleet could not bring the base in by itself.
pub fn judge(
    asked: &[Evidence],
    facts: &[OrderFact],
    pull: Option<&Pull>,
    tried: bool,
) -> Judgement {
    // Asked of every order, whatever the recipe says (ADR 0055).
    let always = [CHECKS, BASE].map(|name| Evidence {
        name: name.into(),
        from: "github".into(),
        when: None,
        ask: None,
        each: false,
    });
    let unsaid = always
        .iter()
        .filter(|floor| asked.iter().all(|asked| asked.name != floor.name));
    let owed = asked
        .iter()
        .chain(unsaid)
        .map(|asked| piece(asked, facts, pull));
    let reserved = pull.and_then(reserved);
    let evidence: Vec<Piece> = reserved.into_iter().chain(owed).collect();
    let given = |name: &str| {
        evidence
            .iter()
            .all(|piece| piece.name != name || piece.state.is_given())
    };
    let outside = pull.and_then(hold);
    let suspended = suspended(facts).map(str::to_string);
    let reviewable = outside.is_none()
        && suspended.is_none()
        && given(RESERVED)
        && given(PLAN)
        && given(CHECKS)
        && pull.is_some_and(|pull| pull.state == "OPEN");
    let stuck_turns: Vec<(&'static str, HoldReason, String)> = pull
        .map(|pull| {
            asked
                .iter()
                .filter_map(|asked| Some((axis_of(&asked.name)?, asked.each)))
                .filter_map(|(axis, each)| match turn(axis, each, facts, pull) {
                    Turn::Stuck(stuck, why) => {
                        let reason = match stuck {
                            Stuck::Moving { axis, reads } => {
                                HoldReason::Moving { axis, count: reads }
                            }
                            Stuck::Failed {
                                axis,
                                attempts,
                                command,
                                reason,
                            } => HoldReason::Unread {
                                axis,
                                count: attempts,
                                command,
                                reason,
                            },
                        };
                        Some((
                            axis.as_str(),
                            reason,
                            format!("{why}. Mend it, then `fleet order retry <id>`"),
                        ))
                    }
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    let stuck: Vec<&'static str> = stuck_turns.iter().map(|(axis, _, _)| *axis).collect();
    let other = outside.or_else(|| {
        stuck_turns
            .into_iter()
            .next()
            .map(|(_, reason, why)| (reason, why))
    });
    let contested = if other.is_none() && suspended.is_none() {
        contested(&evidence)
    } else {
        Vec::new()
    };
    let blocking = contested.iter().map(|piece| piece.contested).sum();
    let contested: Vec<&str> = contested
        .iter()
        .filter_map(|piece| axis_of(&piece.name).map(Axis::as_str))
        .collect();
    let owes: Vec<String> = drive::owed(&evidence, pull)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    let hold_pair = other
        .or_else(|| {
            (blocking > 0).then(|| {
                (
                    HoldReason::Contested { count: blocking },
                    arbitration(blocking),
                )
            })
        })
        .or_else(|| lost(&evidence, facts, pull, tried))
        .or_else(|| stalled(&evidence, facts, pull));
    let (hold_reason, hold) = match hold_pair.filter(|_| suspended.is_none()) {
        Some((reason, text)) => (Some(reason), Some(text)),
        None => (None, None),
    };
    let review = runs(facts);
    let alone = hold.is_none() && suspended.is_none() && owes.is_empty() && review.is_none();
    let long = pull.filter(|_| alone).and_then(long_wait);
    let waits_long = long.is_some();
    let hold = hold.or(long);
    let phase = match pull.map(|pull| pull.state.as_str()) {
        None if plan_digest(facts).is_some() => OrderPhase::Building,
        None => OrderPhase::Planning,
        Some("MERGED") => OrderPhase::Delivered,
        Some(_) if !given(CHECKS) => OrderPhase::Checking,
        Some(_) if hold.is_none() && evidence.iter().all(|p| p.state.is_given()) => {
            OrderPhase::Ready
        }
        Some(_) => OrderPhase::Reviewing,
    };
    Judgement {
        phase,
        hold,
        waits_long,
        hold_reason,
        contested,
        stuck,
        suspended,
        evidence,
        owes: if review.is_some() { Vec::new() } else { owes },
        review,
        reviewable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::orders::look::{Check, Unruled};
    use serde_json::json;

    fn sample_pull() -> Pull {
        Pull {
            number: 7,
            url: "https://github.com/acme/web/pull/7".into(),
            state: "OPEN".into(),
            draft: false,
            open: 1,
            several: Vec::new(),
            open_pulls: Vec::new(),
            base: "main".into(),
            head: "h1".into(),
            checks: vec![Check {
                name: "tests".into(),
                app: None,
                state: CheckState::Passed,
            }],
            unruled: None,
            optional: None,
            behind: false,
            fork: "f0".into(),
            change: "c1".into(),
            raised: None,
            opened: None,
            weakened: Vec::new(),
            awaited: None,
            conflicts: None,
            tip: String::new(),
        }
    }

    fn fact(kind: &str, body: Value) -> OrderFact {
        OrderFact {
            kind: kind.into(),
            producer: "daemon".into(),
            body,
            observed_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn hold_produces_closed_several_and_unchecked_reasons() {
        let mut closed = sample_pull();
        closed.state = "CLOSED".into();
        let (reason, _) = hold(&closed).expect("closed hold");
        assert_eq!(reason, HoldReason::Closed);

        let mut several = sample_pull();
        several.open = 2;
        several.several = vec!["#7 (fleet/a)".into(), "#9 (fleet/b)".into()];
        several.open_pulls = vec![
            OpenPull {
                number: 7,
                branch: Some("fleet/a".into()),
            },
            OpenPull {
                number: 9,
                branch: Some("fleet/b".into()),
            },
        ];
        let (reason, _) = hold(&several).expect("several hold");
        assert_eq!(
            reason,
            HoldReason::Several {
                count: 2,
                pulls: several.open_pulls.clone(),
            }
        );
        assert!(reason.is_whole());
        several.open_pulls.clear();
        let (older, said) = hold(&several).expect("several hold of an earlier Fleet");
        assert!(!older.is_whole());
        assert!(said.contains("#7 (fleet/a), #9 (fleet/b)"));

        let mut unchecked = sample_pull();
        unchecked.checks = vec![Check {
            name: "lint".into(),
            app: None,
            state: CheckState::Skipped,
        }];
        unchecked.unruled = Some(Unruled {
            head: 0,
            since: 0,
            waits: false,
        });
        let (reason, _) = hold(&unchecked).expect("unchecked hold");
        assert_eq!(
            reason,
            HoldReason::Unchecked {
                base: "main".into(),
            }
        );
    }

    #[test]
    fn judge_produces_contested_hold_reason_and_serializes_install_only_for_command() {
        let pull = sample_pull();
        let asked = vec![
            Evidence {
                name: PLAN.into(),
                from: "author".into(),
                when: None,
                ask: None,
                each: false,
            },
            Evidence {
                name: "review.logic".into(),
                from: "reviewer".into(),
                when: None,
                ask: None,
                each: false,
            },
        ];
        let facts = vec![
            fact("plan", json!({ "digest": "p1" })),
            fact(
                "review_end",
                json!({
                    "axis": "logic",
                    "round": 2,
                    "status": "complete",
                    "change": "c0",
                    "verdict": "BLOCK",
                    "findings": [
                        { "severity": "high", "text": "one" },
                        { "severity": "high", "text": "two" }
                    ],
                    "questions": []
                }),
            ),
            fact(
                "submit",
                json!({ "change": "c1", "plan": "p1", "findings": "answered both" }),
            ),
        ];
        let judged = judge(&asked, &facts, Some(&pull), false);
        assert_eq!(judged.hold_reason, Some(HoldReason::Contested { count: 2 }));

        let serialized = serde_json::to_value(
            judged
                .hold_reason
                .expect("contested")
                .into_held(Some("atelier".into()), Some(Install::Plugin)),
        )
        .expect("json");
        assert_eq!(
            serialized,
            json!({ "kind": "contested", "machine": "atelier", "count": 2 })
        );

        let command = serde_json::to_value(
            HoldReason::Command {
                file: Some("/opt/fleet/bin/fleet".into()),
                reason: "/opt/fleet/bin/fleet is gone".into(),
            }
            .into_held(Some("atelier".into()), Some(Install::Plugin)),
        )
        .expect("json");
        assert_eq!(
            command,
            json!({
                "kind": "command",
                "machine": "atelier",
                "file": "/opt/fleet/bin/fleet",
                "install": "plugin"
            })
        );

        let reserved = serde_json::to_value(
            HoldReason::Reserved {
                file: "config/routes.yml".into(),
                base: "main".into(),
            }
            .into_held(Some("atelier".into()), Some(Install::Plugin)),
        )
        .expect("json");
        assert_eq!(
            reserved,
            json!({
                "kind": "reserved",
                "machine": "atelier",
                "file": "config/routes.yml",
                "base": "main"
            })
        );
    }

    #[test]
    fn judge_produces_moving_hold_reason() {
        use super::{HoldReason, PLAN, judge};
        use crate::daemon::orders::Evidence;
        use crate::daemon::orders::review::Axis;
        use crate::storage::db::OrderFact;

        let fact = |kind: &str, body: serde_json::Value| OrderFact {
            kind: kind.into(),
            producer: "daemon".into(),
            body,
            observed_at: "2026-01-01T00:00:00Z".into(),
        };
        let pull = serde_json::from_value(json!({
            "number": 7, "url": "https://github.com/acme/web/pull/7", "state": "OPEN",
            "draft": false, "open": 1, "base": "main", "head": "h6", "checks": [],
            "behind": false, "change": "c6", "raised": null
        }))
        .expect("pull");
        let asked = vec![
            Evidence {
                name: PLAN.into(),
                from: "author".into(),
                when: None,
                ask: None,
                each: false,
            },
            Evidence {
                name: "review.logic".into(),
                from: "reviewer".into(),
                when: None,
                ask: None,
                each: false,
            },
        ];

        let mut moving_facts = vec![fact("plan", json!({ "digest": "p1" }))];
        for i in 1..=5 {
            moving_facts.push(fact(
                "review_end",
                json!({
                    "axis": "logic",
                    "round": 1,
                    "status": "complete",
                    "change": format!("c{i}"),
                    "verdict": "PASS",
                    "findings": [],
                    "questions": []
                }),
            ));
        }
        moving_facts.push(fact("submit", json!({ "change": "c6", "plan": "p1" })));
        let judged_moving = judge(&asked, &moving_facts, Some(&pull), false);
        assert_eq!(
            judged_moving.hold_reason,
            Some(HoldReason::Moving {
                axis: Axis::Logic,
                count: 5
            })
        );
    }

    #[test]
    fn judge_produces_unread_hold_reason_with_exact_count() {
        use super::{HoldReason, PLAN, judge};
        use crate::daemon::orders::Evidence;
        use crate::daemon::orders::review::Axis;
        use crate::storage::db::OrderFact;

        let fact = |kind: &str, body: serde_json::Value| OrderFact {
            kind: kind.into(),
            producer: "daemon".into(),
            body,
            observed_at: "2026-01-01T00:00:00Z".into(),
        };
        let pull = serde_json::from_value(json!({
            "number": 7, "url": "https://github.com/acme/web/pull/7", "state": "OPEN",
            "draft": false, "open": 1, "base": "main", "head": "h6", "checks": [],
            "behind": false, "change": "c6", "raised": null
        }))
        .expect("pull");
        let asked = vec![
            Evidence {
                name: PLAN.into(),
                from: "author".into(),
                when: None,
                ask: None,
                each: false,
            },
            Evidence {
                name: "review.logic".into(),
                from: "reviewer".into(),
                when: None,
                ask: None,
                each: false,
            },
        ];

        let unread_facts = vec![
            fact("plan", json!({ "digest": "p1" })),
            fact("submit", json!({ "change": "c6", "plan": "p1" })),
            fact(
                "review_end",
                json!({
                    "axis": "logic",
                    "round": 1,
                    "status": "void",
                    "runner": "codex",
                    "reason": "REVIEWER_TIMEOUT: codex was stopped after 1500 s"
                }),
            ),
            fact(
                "review_end",
                json!({
                    "axis": "logic",
                    "round": 1,
                    "status": "void",
                    "runner": "codex",
                    "reason": "REVIEWER_TIMEOUT: codex was stopped after 1500 s"
                }),
            ),
        ];
        let judged_unread = judge(&asked, &unread_facts, Some(&pull), false);
        assert_eq!(
            judged_unread.hold_reason,
            Some(HoldReason::Unread {
                axis: Axis::Logic,
                count: 2,
                command: Some("codex".into()),
                reason: "REVIEWER_TIMEOUT: codex was stopped after 1500 s".into(),
            })
        );
    }
}
