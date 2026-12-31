//! The owner may label existing work and act on proposals. Only the local
//! terminal imports trial data. This bridge carries the resulting counts.

use super::named;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Cause {
    Plan,
    Execution,
    Base,
    Ci,
    Review,
    ChangedRequest,
    Unknown,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    Fixed,
    FalsePositive,
    Costly,
    Alternative,
    Later,
    Scope,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Helped,
    Ineffective,
    Harmed,
    Inconclusive,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Corrected,
    Reverted,
    Escaped,
    Clear,
    Unknown,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Change {
    Outcome {
        outcome: Outcome,
        cause: Cause,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pr: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        restart: Option<String>,
    },
    Activate {},
    Verdict {
        verdict: Verdict,
        finding: String,
        orders: Vec<String>,
    },
    Dismiss {
        reason: Reason,
    },
    Launch {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request: Option<String>,
        #[serde(
            rename = "includeReport",
            default,
            skip_serializing_if = "std::ops::Not::not"
        )]
        include_report: bool,
    },
}

impl Change {
    pub(crate) fn valid(&self) -> bool {
        let text = |s: &str, limit| {
            !s.trim().is_empty() && s.chars().count() <= limit && !s.contains('\0')
        };
        match self {
            Self::Launch { request, .. } => request.as_ref().is_none_or(|s| text(s, 4000)),
            Self::Outcome { pr, restart, .. } => {
                pr.is_none_or(|n| (1..=i32::MAX as u32).contains(&n))
                    && restart.as_deref().is_none_or(named)
            }
            Self::Verdict {
                verdict,
                finding,
                orders,
            } => {
                text(finding, 2000)
                    && (*verdict == Verdict::Inconclusive || !orders.is_empty())
                    && orders.len() <= 10
                    && orders.iter().all(|id| named(id))
                    && orders.iter().collect::<BTreeSet<_>>().len() == orders.len()
            }
            Self::Dismiss { .. } | Self::Activate {} => true,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Traces {
    complete: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    counters_complete: Option<bool>,
    traces: Option<u32>,
    repeated_reads: Option<u32>,
    repeated_calls: Option<u32>,
    failed_calls: Option<u32>,
    #[serde(default)]
    harnesses: Vec<String>,
    #[serde(default)]
    requested_models: Vec<String>,
    #[serde(default)]
    effective_models: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OutcomeRecord {
    revision: u64,
    outcome: String,
    cause: Cause,
    at: Option<i64>,
    source: Option<String>,
    pr: Option<u32>,
    restart: Option<String>,
    restart_source: Option<String>,
    suggestions: Vec<u32>,
    traces: Option<Traces>,
}

#[derive(Debug, Serialize, Deserialize, Eq, PartialEq, Ord, PartialOrd)]
#[serde(rename_all = "lowercase")]
pub(super) enum Metric {
    Check,
    Tests,
    Threat,
    Review,
    Expectation,
    Stall,
    Attention,
    Plan,
    Rework,
    Cost,
    Context,
    Tool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Remedy {
    Code,
    Test,
    Check,
    Tool,
    Skill,
    Workflow,
    Guidance,
}

#[derive(Debug, Serialize, Deserialize)]
struct Counter {
    eligible: u64,
    unknown: u64,
    affected: Option<u64>,
    interval: Option<[f64; 2]>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Recurrence {
    metric: Metric,
    affected: u64,
    projects: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Elapsed {
    known: u64,
    ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
struct Consumption {
    whole: u64,
    partial: u64,
    missing: u64,
    tokens: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct Variation {
    distinct: u64,
    unknown: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct Provenance {
    rules: Variation,
    recipe: Variation,
    model: Variation,
    effort: Variation,
}

#[derive(Debug, Serialize, Deserialize)]
struct Sample {
    orders: u64,
    provenance: Option<Provenance>,
    metrics: BTreeMap<Metric, Counter>,
    recurring: Vec<Recurrence>,
    causes: BTreeMap<String, u64>,
    outcomes: BTreeMap<String, u64>,
    restarted: u64,
    questions: u64,
    retries: u64,
    contested: u64,
    reviews: u64,
    submissions: u64,
    unruled: u64,
    elapsed: Elapsed,
    cost: Consumption,
    truncated: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct Pilot {
    orders: u64,
    planned: u64,
    unknown: u64,
    failures: u64,
    decision: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Diagnostics {
    #[serde(flatten)]
    sample: Sample,
    pilot: Pilot,
}

#[derive(Debug, Serialize, Deserialize)]
struct Window {
    #[serde(flatten)]
    sample: Sample,
    scanned: u64,
    unknown: u64,
    ids: Vec<String>,
    available: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Comparison {
    trigger: u64,
    from: Option<i64>,
    provenance: Option<Provenance>,
    before: Window,
    after: Option<Window>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Score {
    id: String,
    model: String,
    effective: Option<String>,
    effort: String,
    prompt: String,
    rules: String,
    wins: u64,
    losses: u64,
    passed: u64,
    controls: u64,
    fresh: Option<u64>,
    elapsed_ms: u64,
    cost_micros: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Report {
    at: Option<i64>,
    runner: String,
    metric: Metric,
    suite: String,
    baseline: String,
    trials: u64,
    scores: Vec<Score>,
    status: String,
    suggestion: Option<String>,
    reason: Option<String>,
    budget_cents: Option<u64>,
    max_trial_cents: Option<u64>,
    timeout_seconds: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Stage {
    Open,
    Dismissed,
    Working,
    Blocked,
    Abandoned,
    Merged,
    Observing,
    Evaluated,
    Unknown,
}

#[derive(Debug, Serialize, Deserialize)]
struct Finding {
    value: Verdict,
    finding: String,
    orders: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Witness {
    project: String,
    slug: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Progress {
    revision: u64,
    stage: Stage,
    bound: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    needs_confirmation: Option<bool>,
    route: Option<String>,
    work_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    work_generation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    can_verify: Option<bool>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    witnesses: BTreeMap<String, Witness>,
    pr: Option<i64>,
    pruned: bool,
    edited: Option<bool>,
    reason: Option<Reason>,
    activated_at: Option<i64>,
    verdict: Option<Finding>,
    judged_at: Option<i64>,
    rollback: bool,
    horizon: u64,
    guardrails: Vec<Metric>,
    comparison: Option<Comparison>,
    report: Option<Report>,
    report_included: bool,
}
