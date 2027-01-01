//! Diagnostics and rule health use the same evidence for submitted versions.
//! A failure is an event. A clean result needs the latest reading of every head.

use super::look::{CI, CheckState, Pull, UNREAD_MARKS};
use crate::storage::db::OrderFact;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Handovers {
    pub unruled: bool,
    pub checks_complete: bool,
    pub failed: BTreeSet<String>,
    /// Names that passed on every submitted head.
    pub passed: BTreeSet<String>,
    /// A known test loss, a complete clean reading, or an unknown outcome.
    pub weakened: Option<bool>,
}

pub(super) fn handovers(facts: &[OrderFact]) -> Handovers {
    let submitted: BTreeSet<_> = facts
        .iter()
        .filter(|f| f.kind == "submit")
        .filter_map(|f| f.body["head"].as_str().filter(|head| !head.is_empty()))
        .collect();
    let mut result = Handovers::default();
    let mut seen = BTreeSet::new();
    let mut passes = BTreeMap::<String, usize>::new();
    let (mut checked, mut read) = (0, 0);
    for fact in facts.iter().rev().filter(|f| f.kind == "pull") {
        let raw = &fact.body["pull"];
        let Some(head) = raw["head"].as_str() else {
            continue;
        };
        if head.is_empty() || !submitted.contains(head) {
            continue;
        }
        let latest = seen.insert(head);
        let Ok(pull) = serde_json::from_value::<Pull>(raw.clone()) else {
            continue;
        };
        if pull
            .weakened
            .iter()
            .any(|m| m != UNREAD_MARKS && !m.ends_with(CI))
        {
            result.weakened = Some(true);
        }
        if latest && pull.weakened.iter().all(|m| m != UNREAD_MARKS) {
            read += 1;
        }
        if pull.unruled.is_some() {
            result.unruled = true;
            continue;
        }
        // A rule names one check. Other checks can still be running, but
        // every app reporting that name must have passed on this head.
        let mut names = BTreeMap::new();
        for check in pull.checks {
            if check.state == CheckState::Failed {
                result.failed.insert(check.name.clone());
            }
            if latest {
                *names.entry(check.name).or_insert(true) &= check.state == CheckState::Passed;
            }
        }
        if !names.is_empty() && names.values().all(|passed| *passed) {
            checked += 1;
        }
        for (name, passed) in names {
            if passed {
                *passes.entry(name).or_default() += 1;
            }
        }
    }
    let complete = |n| !submitted.is_empty() && n == submitted.len();
    result.checks_complete = complete(checked);
    result.passed = passes
        .into_iter()
        .filter_map(|(name, n)| complete(n).then_some(name))
        .collect();
    if complete(read) {
        result.weakened.get_or_insert(false);
    }
    result
}
