//! A lab result is owner-provided evidence. It never sets a route. Recompute
//! every aggregate from bounded paired outcomes before admitting a report.

use super::learning::Metric;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

// Digest of the trusted Etabli suite, including its judges. Update together
// with both shared fixtures and the process-boundary test.
pub(super) const SUITE: &str = "e39f2f08a4740492272ab01ac05cee9ffc2288c81b316aa359585d3d7c518159";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Report {
    #[serde(rename = "schema_version")]
    schema_version: u8,
    suite: String,
    baseline: String,
    runner: String,
    pub binding: String,
    pub metric: Metric,
    trials: usize,
    max_trial_cents: u64,
    budget_cents: u64,
    timeout_seconds: u32,
    variants: Vec<Variant>,
    summary: Summary,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Variant {
    id: String,
    model: String,
    effort: String,
    prompt: String,
    rules: String,
    pairs: Vec<Pair>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pair {
    trial: usize,
    task: Trial,
    control: Trial,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Trial {
    status: Status,
    elapsed_ms: u64,
    cost_micros: Option<u64>,
    fresh: Option<u64>,
    effective: Option<String>,
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Status {
    Passed,
    Failed,
    SetupFailed,
    JudgeFailed,
    NotFinished,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Summary {
    status: String,
    reason: Option<String>,
    suggestion: Option<String>,
    scores: Vec<Score>,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Score {
    id: String,
    effective: Option<String>,
    passed: usize,
    controls: usize,
    wins: usize,
    losses: usize,
    cost_micros: Option<u64>,
    elapsed_ms: u64,
    fresh: Option<u64>,
}

fn digest(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn label(s: &str, model: bool) -> bool {
    let Some(rest) = (if model {
        s.strip_prefix("claude-")
    } else {
        Some(s)
    }) else {
        return false;
    };
    let allowed = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    rest.len() <= if model { 56 } else { 32 }
        && rest.bytes().next().is_some_and(|b| {
            if model {
                allowed(b)
            } else {
                b.is_ascii_lowercase()
            }
        })
        && rest
            .bytes()
            .all(|b| allowed(b) || b == b'-' || model && b == b'.')
}

impl Variant {
    fn rows(&self) -> impl Iterator<Item = &Trial> {
        self.pairs.iter().flat_map(|p| [&p.task, &p.control])
    }

    fn score(&self, base: &BTreeMap<usize, Status>) -> Score {
        use Status::{Failed, Passed};
        let first = &self.pairs[0].task.effective;
        let paired = |before, after| {
            self.pairs
                .iter()
                .filter(|p| base.get(&p.trial) == Some(&before) && p.task.status == after)
                .count()
        };
        Score {
            id: self.id.clone(),
            effective: first
                .clone()
                .filter(|_| self.rows().all(|t| t.effective == *first)),
            passed: self
                .pairs
                .iter()
                .filter(|p| p.task.status == Passed)
                .count(),
            controls: self
                .pairs
                .iter()
                .filter(|p| p.control.status == Passed)
                .count(),
            wins: paired(Failed, Passed),
            losses: paired(Passed, Failed),
            cost_micros: self.rows().map(|t| t.cost_micros).sum(),
            elapsed_ms: self.rows().map(|t| t.elapsed_ms).sum(),
            fresh: self.rows().map(|t| t.fresh).sum(),
        }
    }
}

impl Report {
    pub fn changes_rules(&self) -> bool {
        self.variants.iter().any(|v| v.rules != self.baseline)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != 2
            || self.suite != SUITE
            || !digest(&self.baseline, 40)
            || !digest(&self.binding, 64)
            || !matches!(self.runner.as_str(), "offline" | "claude")
            || !(1..=10).contains(&self.trials)
            || !(2..=4).contains(&self.variants.len())
            || !(1..=900).contains(&self.timeout_seconds)
            || !(1..=2500).contains(&self.max_trial_cents)
            || self.budget_cents > 100_000
            || self.budget_cents
                < (2 * self.variants.len() * self.trials) as u64 * self.max_trial_cents
            || self.variants[0].rules != self.baseline
        {
            return Err("invalid experiment suite, baseline or budget".into());
        }
        let mut ids = BTreeSet::new();
        let mut arms = BTreeSet::new();
        let timeout_ms = u64::from(self.timeout_seconds) * 1000;
        for v in &self.variants {
            let trials: BTreeSet<_> = v.pairs.iter().map(|p| p.trial).collect();
            if !label(&v.id, false)
                || !ids.insert(&v.id)
                || !digest(&v.rules, 40)
                || !label(&v.model, true)
                || !matches!(v.prompt.as_str(), "standard" | "evidence" | "minimal")
                || !matches!(
                    v.effort.as_str(),
                    "low" | "medium" | "high" | "xhigh" | "max"
                )
                || !arms.insert((&v.model, &v.effort, &v.prompt, &v.rules))
                || v.pairs.len() != self.trials
                || trials.len() != self.trials
                || trials.iter().any(|id| *id >= self.trials)
                || v.rows().any(|row| {
                    row.elapsed_ms > 1_800_000
                        || row.fresh.is_some_and(|n| n > 1_000_000_000)
                        || row.cost_micros.is_some_and(|n| n > 10_000_000_000)
                        || row.effective.as_deref().is_some_and(|s| !label(s, true))
                })
            {
                return Err("invalid variant or incomplete experiment pairs".into());
            }
            // Stopping a timed-out client can take extra time. Keep that
            // diagnostic, but never score an overrun as a win or a loss.
            if v.rows().any(|row| {
                matches!(row.status, Status::Passed | Status::Failed) && row.elapsed_ms > timeout_ms
            }) {
                return Err("a scored trial exceeded its timeout".into());
            }
        }
        let baseline = self.variants[0]
            .pairs
            .iter()
            .map(|pair| (pair.trial, pair.task.status))
            .collect();
        let scores: Vec<_> = self.variants.iter().map(|v| v.score(&baseline)).collect();
        let (status, reason, suggestion) = self.screen(&scores);
        if self.summary.status != status
            || self.summary.reason.as_deref() != reason
            || self.summary.suggestion.as_deref() != suggestion
            || self.summary.scores != scores
        {
            return Err("the report disagrees with the trial outcomes".into());
        }
        Ok(())
    }

    fn screen<'a>(
        &self,
        scores: &'a [Score],
    ) -> (&'static str, Option<&'static str>, Option<&'a str>) {
        let stop = |reason| ("inconclusive", Some(reason), None);
        let rows = || self.variants.iter().flat_map(Variant::rows);
        if self.runner == "offline" {
            return stop("offline");
        }
        if rows().any(|t| {
            t.cost_micros
                .is_some_and(|n| n > self.max_trial_cents * 10_000)
        }) {
            return stop("budget");
        }
        if rows().any(|t| !matches!(t.status, Status::Passed | Status::Failed))
            || scores.iter().zip(&self.variants).any(|(s, v)| {
                s.effective.as_ref() != Some(&v.model)
                    || s.cost_micros.is_none()
                    || s.fresh.is_none()
            })
        {
            return stop("incomplete");
        }
        if scores.iter().any(|s| s.controls != self.trials) {
            return stop("control");
        }
        if scores.iter().any(|s| s.losses > 0) {
            return ("regressed", Some("loss"), None);
        }
        if self.trials < 3 {
            return stop("small_sample");
        }
        if scores[0].passed == self.trials {
            return stop("no_failure");
        }
        // Match Etabli's agent-evals/factory/report.mjs. The cost task tests
        // whether the answer fits four tool calls. Savings alone cannot turn
        // a failed answer into a win.
        let winner = scores[1..]
            .iter()
            .filter(|s| s.wins >= 2)
            .filter(|s| self.metric != Metric::Cost || s.fresh < scores[0].fresh)
            .min_by_key(|s| (std::cmp::Reverse(s.wins), s.cost_micros));
        match winner {
            Some(s) => ("promising", None, Some(&s.id)),
            None => ("no_gain", Some("insufficient_wins"), None),
        }
    }
}

impl Report {
    pub fn brief(&self) -> String {
        use std::fmt::Write;
        let mut text = format!(
            "\n\nSynthetic replay ({}, suite {}, baseline {}, {} paired trials): {}. Verify the change on this repository before proposing adoption.",
            self.runner,
            &self.suite[..12],
            &self.baseline[..12],
            self.trials,
            self.summary.status
        );
        for (arm, score) in self.variants.iter().zip(&self.summary.scores) {
            let _ = write!(
                text,
                "\n- {} (requested {}, {}, {}, rules {}): {}/{} tasks, {}/{} controls, {} wins, {} losses.",
                arm.id,
                arm.model,
                arm.effort,
                arm.prompt,
                &arm.rules[..12],
                score.passed,
                self.trials,
                score.controls,
                self.trials,
                score.wins,
                score.losses
            );
        }
        text
    }
}
