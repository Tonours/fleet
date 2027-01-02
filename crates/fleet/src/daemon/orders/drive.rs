//! What keeps an order moving: its agent, once at rest, is woken with what is
//! left for it to give. No model decides it, and it ends by itself.

use super::judge::{BASE, CHECKS, HoldReason, PLAN, Piece, RESERVED, Standing};
use super::look::{CheckState, Pull};
use super::review::{Axis, cut, unended};
use super::{Orders, WAKES, asked, pending};
use crate::daemon::socket::CallResult;
use crate::harness::run::{ReadCommandOptions, read_command};
use crate::storage::db::{OrderFact, Storage, StorageError};
use serde_json::{Value, json};
use std::rc::Rc;

/// How long the agent rests before the first of them. The next ones wait longer.
const REST_MS: i64 = 180_000;
/// How long before a wake that finds work in the background of its pane, such as
/// a server nobody stops.
const LONGEST_MS: i64 = 9 * REST_MS;
/// How long Fleet's own command may take to answer nothing: what a guard waits.
const ANSWERS_MS: u64 = 10_000;
const WAKE: &str = "wake";
const STALLED: &str = "stalled";
const LOST: &str = "lost";
const BACK: &str = "back";

/// What says that the owner put the order aside, or took it up again.
const ASIDE: [&str; 2] = ["suspend", "resume"];

/// The facts from the last one back, without the reads of the PR, the time aside
/// and the losses of Fleet's own command: nothing of these is what the agent gave.
fn given(facts: &[OrderFact]) -> impl Iterator<Item = &OrderFact> {
    let others = |kind: &str| ["pull", LOST, BACK].contains(&kind) || ASIDE.contains(&kind);
    facts.iter().rev().filter(move |fact| !others(&fact.kind))
}

/// Why its owner put the order aside, until they take it up again.
pub fn suspended(facts: &[OrderFact]) -> Option<&str> {
    let mut acts = facts.iter().rev();
    let last = acts.find(|fact| ASIDE.contains(&fact.kind.as_str()))?;
    (last.kind == "suspend").then(|| last.body["reason"].as_str().unwrap_or_default())
}

/// Whether the thread carries an order that its owner put aside.
pub fn put_aside(storage: &Storage, thread: &str) -> Result<bool, StorageError> {
    let Some(order) = storage.open_order_of(thread)? else {
        return Ok(false);
    };
    Ok(suspended(&storage.order_facts(&order.id)?).is_some())
}

/// What a wake or a stall is about: the same pieces missing of the same change.
fn about(owed: &[(String, String)], pull: Option<&Pull>) -> Value {
    let names: Vec<&str> = owed.iter().map(|(name, _)| name.as_str()).collect();
    json!({ "lacks": names, "change": pull.map(|pull| &pull.change) })
}

fn is_about(fact: &OrderFact, kind: &str, about: &Value) -> bool {
    let same = |key: &str| fact.body[key] == about[key];
    fact.kind == kind && same("lacks") && same("change")
}

/// Why the agent can run no command at all: its guard asks Fleet's own first, which
/// did not run when Fleet last tried it.
pub fn refused(facts: &[OrderFact]) -> Option<&OrderFact> {
    let mut tries = facts.iter().rev();
    let last = tries.find(|fact| [LOST, BACK].contains(&fact.kind.as_str()))?;
    (last.kind == LOST).then_some(last)
}

/// The first lacking piece, in the same order that a change moves.
fn first_lacking(evidence: &[Piece]) -> Option<&Piece> {
    let rank = |piece: &&Piece| match piece.name.as_str() {
        PLAN => 0,
        RESERVED => 1,
        _ => 2,
    };
    evidence
        .iter()
        .filter(|piece| piece.state == Standing::Missing && piece.contested == 0)
        .min_by_key(rank)
}

/// Why the order waits for its owner, when it lacks something of such an agent. A base
/// that moved is such a thing only once Fleet could not bring it in: `tried` in vain.
pub fn lost(
    evidence: &[Piece],
    facts: &[OrderFact],
    pull: Option<&Pull>,
    tried: bool,
) -> Option<(HoldReason, String)> {
    let fact = refused(facts)?;
    let why = fact.body["why"].as_str().unwrap_or_default();
    let file = fact.body["gone"]
        .as_str()
        .filter(|path| !path.is_empty())
        .map(str::to_string);
    let mut owed = owed(evidence, pull).into_iter();
    owed.any(|(name, _)| tried || name != BASE).then(|| {
        (
            HoldReason::Command {
                file,
                reason: why.to_string(),
            },
            format!(
                "Fleet's own command does not run, so every command of its agent is refused: {why}. Once it runs again, Fleet goes on by itself"
            ),
        )
    })
}

/// Why the order waits for its owner, when its agent brought nothing new.
pub fn stalled(
    evidence: &[Piece],
    facts: &[OrderFact],
    pull: Option<&Pull>,
) -> Option<(HoldReason, String)> {
    let last = given(facts).next()?;
    let woken = last.body["woken"].as_u64().unwrap_or(WAKES as u64);
    let times = if woken == 1 {
        "once"
    } else {
        &format!("{woken} times")
    };
    is_about(last, STALLED, &about(&owed(evidence, pull), pull)).then(|| {
        let reason = match (first_lacking(evidence), pull) {
            (Some(piece), Some(pull)) if piece.name == RESERVED => match &pull.raised {
                Some(file) => HoldReason::Reserved {
                    file: file.clone(),
                    base: pull.base.clone(),
                },
                None => HoldReason::Stalled { count: woken },
            },
            _ => HoldReason::Stalled { count: woken },
        };
        (
            reason,
            format!(
                "its agent was woken {times} and brought nothing new: look at its thread, then `fleet order retry <id>`"
            ),
        )
    })
}

/// Whether a wake asked for when the record held `at` facts still says what is
/// left. A PR that moved since is judged again first. The time aside changes nothing.
pub fn still_due(facts: &[OrderFact], at: usize) -> bool {
    let mut since = facts.iter().skip(at).map(|fact| fact.kind.as_str());
    since.all(|kind| kind == WAKE || ASIDE.contains(&kind))
}

/// What the agent has to give now, none while anything else runs or is unknown.
fn owed(evidence: &[Piece], pull: Option<&Pull>) -> Vec<(String, String)> {
    let unsettled = |pull: &Pull| {
        let mut states = pull.checks.iter().map(|check| check.state);
        states.any(|state| matches!(state, CheckState::Running | CheckState::Unread))
            || pull.unruled.as_ref().is_some_and(|unruled| unruled.waits)
    };
    let is = |name: &str, state: Standing| {
        let mut all = evidence.iter();
        all.any(|piece| piece.name == name && piece.state == state)
    };
    // A review that waits for red checks, or for a reserved path, waits for the agent.
    let red = is(CHECKS, Standing::Missing) || is(RESERVED, Standing::Missing);
    let others = evidence.iter().any(|piece| match piece.state {
        Standing::Unread => true,
        Standing::Waiting => !red,
        _ => false,
    });
    if others || pull.is_some_and(unsettled) {
        return Vec::new();
    }
    if pull.is_none() && !is(PLAN, Standing::Missing) {
        let build = "build the plan, then open its draft PR and hand it over";
        return vec![("the change".into(), build.into())];
    }
    evidence
        .iter()
        .filter(|piece| piece.state == Standing::Missing && piece.contested == 0)
        // Before the PR, each other piece only says that there is none.
        .filter(|piece| pull.is_some() || piece.name == PLAN)
        .map(|piece| {
            let why = piece.why.clone().unwrap_or_else(|| "missing".into());
            (piece.name.clone(), why)
        })
        .collect()
}

impl Orders {
    /// Wakes the agent of an order that rests while the next piece is its own.
    pub(super) async fn drive(self: &Rc<Self>, id: &str) -> CallResult<()> {
        let Some(order) = self.storage.order(id)? else {
            return Ok(());
        };
        let facts = self.storage.order_facts(id)?;
        let owns_thread = || {
            self.storage
                .open_order_of(&order.thread)
                .map(|current| current.is_some_and(|current| current.id == id))
        };
        if order.closed_at.is_some() || !owns_thread()? {
            return Ok(());
        }
        if refused(&facts).is_some() && suspended(&facts).is_none() {
            self.runs(id, &facts).await?;
            return Ok(());
        }
        let Some(rested) = self.threads.rests(&order.thread)? else {
            return Ok(());
        };
        let (judgement, pull) = self.judged(&order)?;
        // What it handed over waits for GitHub. Only a required check that failed on that
        // very commit asks it for another one: GitHub can still show the one before a push.
        let red = |pull: &Pull| {
            let mut states = pull.checks.iter().map(|check| check.state);
            judgement.asks(CHECKS) && states.any(|state| state == CheckState::Failed)
        };
        if let Some(kept) = pending::kept(&facts)
            && !pull
                .as_ref()
                .is_some_and(|pull| kept.body["head"] == pull.head && red(pull))
        {
            return Ok(());
        }
        let owed = owed(&judgement.evidence, pull.as_ref());
        if owed.is_empty() || judgement.hold.is_some() || judgement.suspended.is_some() {
            return Ok(());
        }
        let mut body = about(&owed, pull.as_ref());
        let wakes = asked(&order.recipe).map_or(WAKES, |asked| asked.added.wakes.unwrap_or(WAKES));
        // Red checks do not hide a review of the version before.
        if Axis::ALL
            .iter()
            .any(|axis| unended(&facts, *axis).is_some())
        {
            return Ok(());
        }
        let woken = given(&facts).take_while(|fact| is_about(fact, WAKE, &body));
        let woken = woken.count();
        let patience = REST_MS * [1, 3, 9][woken.min(2)];
        if rested < patience
            || (rested < LONGEST_MS && self.threads.works_aside(&order.thread).await?)
        {
            return Ok(());
        }
        if !self.runs(id, &facts).await? {
            return Ok(());
        }
        // Both looks left time for the owner, or for a step.
        let Some(thread) = self.storage.thread(&order.thread)? else {
            return Ok(());
        };
        let rests = self.threads.rests(&order.thread)?;
        let moved = !owns_thread()?
            || rests.is_none_or(|rested| rested < patience)
            || self.storage.order(id)?.as_ref() != Some(&order);
        if moved || (self.stopping)() || self.storage.paused()? {
            return Ok(());
        }
        // The last wake before a loss may have been in vain: one more is due.
        let mut since = facts.iter().rev().map(|fact| fact.kind.as_str());
        let back = since.find(|kind| [WAKE, BACK].contains(kind)) == Some(BACK);
        if woken >= wakes && !back {
            body["woken"] = json!(woken);
            self.note(id, STALLED, &body)?;
            return Ok(());
        }
        let mut event = String::from(
            "your order is not finished, and what it lacks is yours to give. `fleet order status` shows it in full; if you cannot give it, ask the owner with `fleet question`.",
        );
        if back {
            event.push_str(" Fleet's own command was missing, so yours were refused: it is back.");
        }
        for (name, why) in &owed {
            event.push_str(&format!("\n  - {name}: {why}"));
        }
        // The same record wakes once, even if Fleet stops before the fact is written.
        self.threads
            .record_run_wake(&thread, &format!("order:{id}:{}", facts.len()), event);
        self.note(id, WAKE, &body)?;
        Ok(())
    }

    /// Whether Fleet's own command runs for the guard of each agent. The record says
    /// when it is lost and when it is back.
    async fn runs(&self, id: &str, facts: &[OrderFact]) -> CallResult<bool> {
        let answer = self.answers().await;
        if (self.stopping)() {
            return Ok(false);
        }
        let lost = refused(facts);
        let Err((gone, why)) = answer else {
            if lost.is_some() {
                self.note(id, BACK, &json!({}))?;
            }
            return Ok(true);
        };
        let gone = json!(gone);
        // The words of the same failure can change each time, such as its pid.
        if lost.is_none_or(|last| last.body["gone"] != gone) {
            self.note(id, LOST, &json!({ "gone": gone, "why": why }))?;
        }
        Ok(false)
    }

    /// Asks Fleet's own command what a guard does, of no tool. Which file of it is
    /// gone, if one is, and why it did not run.
    async fn answers(&self) -> Result<(), (Option<String>, String)> {
        // A guard drops the allow list that it inherits.
        let env = std::env::vars().filter(|(name, _)| name != "FLEET_ALLOW");
        let options = ReadCommandOptions {
            env: Some(env.collect()),
            stdin: Some(String::new()),
            ..ReadCommandOptions::default()
        };
        let fleet = self.fleet[0].to_string_lossy();
        let ran = read_command(&fleet, &["hook".into()], ANSWERS_MS, Some(&options)).await;
        // It has nothing to say of no tool, and a guard refuses what it cannot read.
        let ran = ran.and_then(|said| match said.trim() {
            "" => Ok(()),
            said => Err(format!("{fleet} answers {said}")),
        });
        ran.map_err(|why| {
            let mut files = self.fleet.iter().filter(|file| !file.exists());
            let gone = files.next().map(|file| file.display().to_string());
            let why = match &gone {
                Some(file) => format!("{file} is gone"),
                None => cut(&why),
            };
            (gone, why)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::judge::{BASE, CHECKS, Piece, Standing, contested};
    use super::owed;
    use serde_json::json;

    /// Each piece in each state that it has: given, missing, waiting, or its owner's.
    #[test]
    fn an_order_that_is_not_ready_waits_for_somebody() {
        let archive = "plan.archived";
        let names = [
            CHECKS,
            "review.spec",
            "review.logic",
            "review.threat",
            archive,
            BASE,
        ];
        let states = [Standing::Given, Standing::Missing, Standing::Waiting];
        let pull = json!({"number": 1, "url": "u", "state": "OPEN", "draft": true, "open": 1,
            "base": "main", "head": "h", "checks": [], "behind": false, "change": "c", "raised": null});
        let pull = serde_json::from_value(pull).expect("a PR");
        for case in 0..4_usize.pow(6) {
            let piece = |(at, name): (usize, &&str)| {
                let state = case / 4_usize.pow(u32::try_from(at).expect("small")) % 4;
                // Nobody runs an archive or a base, and only a review is contested.
                let is_review = name.starts_with("review.l") || name.starts_with("review.t");
                let state = if [archive, BASE].contains(name) {
                    state % 2
                } else {
                    state
                };
                Piece {
                    name: (*name).into(),
                    from: String::new(),
                    when: None,
                    ask: None,
                    state: states.get(state).copied().unwrap_or(Standing::Missing),
                    why: None,
                    contested: usize::from(state == 3 && is_review),
                }
            };
            let evidence: Vec<Piece> = names.iter().enumerate().map(piece).collect();
            let runs = evidence
                .iter()
                .any(|piece| piece.state == Standing::Waiting);
            let owed = owed(&evidence, Some(&pull));
            let asks = !contested(&evidence).is_empty();
            let ready = evidence.iter().all(|piece| piece.state.is_given());
            assert!(ready || asks || runs || !owed.is_empty(), "{evidence:?}");
            // Its owner is asked as soon as nobody else has anything to do before them.
            let after = |(name, _): &(String, String)| [archive, BASE].contains(&name.as_str());
            let theirs = evidence.iter().any(|piece| piece.contested > 0);
            assert_eq!(
                asks,
                theirs && !runs && owed.iter().all(after),
                "{evidence:?}"
            );
        }
    }

    #[test]
    fn lost_and_stalled_produce_structured_command_reserved_and_stalled_reasons() {
        use super::super::judge::{HoldReason, RESERVED};
        use super::{lost, stalled};
        use crate::storage::db::OrderFact;

        let fact = |kind: &str, body: serde_json::Value| OrderFact {
            kind: kind.into(),
            producer: "daemon".into(),
            body,
            observed_at: "2026-01-01T00:00:00Z".into(),
        };
        let pull = |raised: Option<&str>| {
            serde_json::from_value(json!({
                "number": 7, "url": "https://github.com/acme/web/pull/7", "state": "OPEN",
                "draft": true, "open": 1, "base": "main", "head": "h", "checks": [],
                "behind": false, "change": "c1", "raised": raised
            }))
            .expect("pull")
        };
        let piece = |name: &str, state: Standing| Piece {
            name: name.into(),
            from: "author".into(),
            when: None,
            ask: None,
            state,
            why: None,
            contested: 0,
        };

        let missing_file = vec![fact(
            "lost",
            json!({ "gone": "/opt/fleet/bin/fleet", "why": "/opt/fleet/bin/fleet is gone" }),
        )];
        let (reason, _) = lost(
            &[piece(CHECKS, Standing::Missing)],
            &missing_file,
            Some(&pull(None)),
            false,
        )
        .expect("command hold");
        assert_eq!(
            reason,
            HoldReason::Command {
                file: Some("/opt/fleet/bin/fleet".into()),
                reason: "/opt/fleet/bin/fleet is gone".into(),
            }
        );

        let failed_cmd = vec![fact(
            "lost",
            json!({ "gone": null, "why": "fleet timed out after 10000 ms" }),
        )];
        let (reason, _) = lost(
            &[piece(CHECKS, Standing::Missing)],
            &failed_cmd,
            Some(&pull(None)),
            false,
        )
        .expect("command error hold");
        assert_eq!(
            reason,
            HoldReason::Command {
                file: None,
                reason: "fleet timed out after 10000 ms".into(),
            }
        );

        let reserved_ev = vec![
            piece(RESERVED, Standing::Missing),
            piece(CHECKS, Standing::Missing),
        ];
        let reserved_facts = vec![fact(
            "stalled",
            json!({ "lacks": [RESERVED, CHECKS], "change": "c1", "woken": 3 }),
        )];
        let (reason, _) = stalled(
            &reserved_ev,
            &reserved_facts,
            Some(&pull(Some("config/routes.yml"))),
        )
        .expect("reserved hold");
        assert_eq!(
            reason,
            HoldReason::Reserved {
                file: "config/routes.yml".into(),
                base: "main".into(),
            }
        );

        let stalled_ev = vec![piece(CHECKS, Standing::Missing)];
        let stalled_facts = vec![fact(
            "stalled",
            json!({ "lacks": [CHECKS], "change": "c1", "woken": 2 }),
        )];
        let (reason, _) =
            stalled(&stalled_ev, &stalled_facts, Some(&pull(None))).expect("stalled hold");
        assert_eq!(reason, HoldReason::Stalled { count: 2 });
    }
}
