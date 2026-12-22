//! The progress estimate of a thread: how long each working step took in
//! comparable resolved threads, and how much of that is left for this one.
//!
//! Pure: it reads the recorded steps (`storage::db::ThreadStep`) and a clock
//! value, never the database. Active time of a step is the sum of its visits
//! minus the owner waits inside them; `failed` and `done` accrue nothing.

use crate::board::model::{ActiveMs, StepEstimate, ThreadProgress};
use crate::storage::db::ThreadStep;
use crate::time::parse_ms;

/// The resolved threads an estimate needs before it shows.
pub const MIN_SAMPLE: usize = 5;
/// The stage values `visits` keeps.
const VISITS: usize = 12;
/// The working steps, in the order a thread goes through them.
const STEPS: [&str; 3] = ["progress", "checks", "review"];

/// Where the thread stands for its estimate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Open, its PR (if any) still open: every later step is still ahead.
    Open,
    /// Open with a merged or closed PR: finishing, so no checks or review is ahead.
    Finishing,
    /// Resolved: the trail only, never an estimate.
    Resolved,
}

/// Active time per working step, or `None` when a row's `at` does not parse.
fn active(steps: &[ThreadStep], now: i64) -> Option<[i64; 3]> {
    let mut stages: Vec<(i64, &str)> = Vec::new();
    let mut waits: Vec<(i64, bool)> = Vec::new();
    for step in steps {
        let at = parse_ms(&step.at)?;
        match step.kind.as_str() {
            "stage" => stages.push((at, step.value.as_str())),
            _ => waits.push((at, step.value == "open")),
        }
    }
    let mut closed: Vec<(i64, i64)> = Vec::new();
    for (index, (start, open)) in waits.iter().enumerate() {
        if *open {
            let end = waits.get(index + 1).map_or(now, |next| next.0);
            closed.push((*start, end.max(*start)));
        }
    }
    let mut total = [0i64; 3];
    for (index, (start, value)) in stages.iter().enumerate() {
        let Some(slot) = STEPS.iter().position(|step| step == value) else {
            continue;
        };
        let end = stages.get(index + 1).map_or(now, |next| next.0).max(*start);
        let waited: i64 = closed
            .iter()
            .map(|(from, to)| (end.min(*to) - (*start).max(*from)).max(0))
            .sum();
        total[slot] += (end - start - waited).max(0);
    }
    Some(total)
}

/// The middle value; the floor of the two middles for an even count.
fn median(mut values: Vec<i64>) -> i64 {
    values.sort_unstable();
    let middle = values.len() / 2;
    if values.len() % 2 == 1 {
        values[middle]
    } else {
        (values[middle - 1] + values[middle]) / 2
    }
}

/// What the comparable resolved threads took, worked out once for every thread
/// they are compared with. A thread with a row that does not parse is left out.
#[derive(Default)]
pub struct Sample {
    size: usize,
    middles: [i64; 3],
}

impl Sample {
    pub fn of(rows: &[Vec<ThreadStep>], now: i64) -> Self {
        let known: Vec<[i64; 3]> = rows
            .iter()
            .filter_map(|thread| active(thread, now))
            .collect();
        if known.is_empty() {
            return Self::default();
        }
        Self {
            size: known.len(),
            middles: std::array::from_fn(|slot| {
                median(known.iter().map(|thread| thread[slot]).collect())
            }),
        }
    }
}

/// The recorded steps of a thread, with an estimate while it is unresolved;
/// once its PR merged, only the current step's remainder is left.
/// `None` when it has no stage row.
pub fn progress(
    steps: &[ThreadStep],
    sample: &Sample,
    now: i64,
    phase: Phase,
) -> Option<ThreadProgress> {
    let stages: Vec<&str> = steps
        .iter()
        .filter(|step| step.kind == "stage")
        .map(|step| step.value.as_str())
        .collect();
    let current = *stages.last()?;
    let waiting = steps
        .iter()
        .rev()
        .find(|step| step.kind == "wait")
        .is_some_and(|step| step.value == "open");
    let spent = active(steps, now);
    let middles = sample.middles;
    let estimate = match (spent, STEPS.iter().position(|step| *step == current)) {
        (Some(spent), Some(at))
            if phase != Phase::Resolved && !waiting && sample.size >= MIN_SAMPLE =>
        {
            let late = spent[at] > middles[at];
            let mut remaining = if late { 0 } else { middles[at] - spent[at] };
            if phase == Phase::Open {
                for slot in at + 1..STEPS.len() {
                    remaining += (middles[slot] - spent[slot]).max(0);
                }
            }
            let elapsed: i64 = spent.iter().sum();
            let total = elapsed + remaining;
            let percent = if total == 0 {
                0
            } else {
                (elapsed.saturating_mul(100) / total).min(99)
            };
            Some(StepEstimate {
                elapsed_ms: elapsed,
                remaining_ms: remaining,
                percent,
                late,
            })
        }
        _ => None,
    };
    let spent = spent.unwrap_or([0; 3]);
    Some(ThreadProgress {
        visits: stages
            .iter()
            .skip(stages.len().saturating_sub(VISITS))
            .map(|stage| (*stage).to_string())
            .collect(),
        active_ms: ActiveMs {
            progress: spent[0],
            checks: spent[1],
            review: spent[2],
        },
        waiting,
        sample: i64::try_from(sample.size).unwrap_or(0),
        estimate,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::iso_string;

    const MIN: i64 = 60_000;
    const T0: i64 = 1_800_000_000_000;

    fn progress(
        steps: &[ThreadStep],
        rows: &[Vec<ThreadStep>],
        now: i64,
        phase: Phase,
    ) -> Option<ThreadProgress> {
        super::progress(steps, &Sample::of(rows, now), now, phase)
    }

    fn row(kind: &str, value: &str, at: i64) -> ThreadStep {
        ThreadStep {
            seq: 0,
            kind: kind.into(),
            value: value.into(),
            at: iso_string(T0 + at),
        }
    }

    fn stage(value: &str, at: i64) -> ThreadStep {
        row("stage", value, at)
    }

    fn wait(value: &str, at: i64) -> ThreadStep {
        row("wait", value, at)
    }

    /// A resolved thread: progress, checks and review of the given minutes.
    fn done(progress: i64, checks: i64, review: i64) -> Vec<ThreadStep> {
        let mut at = 0;
        let mut steps = Vec::new();
        for (name, minutes) in [
            ("progress", progress),
            ("checks", checks),
            ("review", review),
        ] {
            if minutes > 0 {
                steps.push(stage(name, at * MIN));
                at += minutes;
            }
        }
        steps.push(stage("done", at * MIN));
        steps
    }

    fn five(progress: i64, checks: i64, review: i64) -> Vec<Vec<ThreadStep>> {
        (0..5).map(|_| done(progress, checks, review)).collect()
    }

    fn estimate(
        steps: &[ThreadStep],
        sample: &[Vec<ThreadStep>],
        now: i64,
    ) -> Option<StepEstimate> {
        progress(steps, sample, T0 + now, Phase::Open)?.estimate
    }

    #[test]
    fn a_sample_of_four_gives_none_and_five_gives_one() {
        let steps = [stage("progress", 0)];
        assert_eq!(estimate(&steps, &five(10, 10, 10)[..4], 5 * MIN), None);
        let shown = estimate(&steps, &five(10, 10, 10), 5 * MIN).expect("estimate");
        assert_eq!(shown.elapsed_ms, 5 * MIN);
        assert_eq!(shown.remaining_ms, 25 * MIN);
        assert_eq!(shown.percent, 16);
        assert!(!shown.late);
    }

    #[test]
    fn an_open_wait_a_failed_step_and_a_resolved_thread_give_none() {
        let sample = five(10, 10, 10);
        let waiting = [stage("progress", 0), wait("open", MIN)];
        assert_eq!(estimate(&waiting, &sample, 5 * MIN), None);
        let view = progress(&waiting, &sample, T0 + 5 * MIN, Phase::Open).expect("rows");
        assert!(view.waiting);
        let closed = [
            stage("progress", 0),
            wait("open", MIN),
            wait("closed", 2 * MIN),
        ];
        assert!(estimate(&closed, &sample, 5 * MIN).is_some());
        let failed = [stage("progress", 0), stage("failed", 3 * MIN)];
        assert_eq!(estimate(&failed, &sample, 5 * MIN), None);
        let resolved = [stage("progress", 0), stage("done", 3 * MIN)];
        let view = progress(&resolved, &sample, T0 + 5 * MIN, Phase::Resolved).expect("rows");
        assert_eq!(view.estimate, None);
        assert_eq!(view.visits, ["progress", "done"]);
        assert_eq!(progress(&[], &sample, T0, Phase::Open), None);
    }

    #[test]
    fn a_merged_pr_leaves_only_the_current_step() {
        let sample = five(10, 10, 20);
        let merged = [
            stage("progress", 0),
            stage("checks", 5 * MIN),
            stage("progress", 10 * MIN),
        ];
        let open = progress(&merged, &sample, T0 + 11 * MIN, Phase::Open)
            .and_then(|view| view.estimate)
            .expect("estimate");
        assert_eq!(open.remaining_ms, 4 * MIN + 5 * MIN + 20 * MIN);
        let finishing = progress(&merged, &sample, T0 + 11 * MIN, Phase::Finishing)
            .and_then(|view| view.estimate)
            .expect("estimate");
        assert_eq!(finishing.remaining_ms, 4 * MIN);
        assert_eq!(finishing.elapsed_ms, 11 * MIN);
        assert!(!finishing.late);
    }

    #[test]
    fn the_median_is_the_middle_or_the_floor_of_the_two_middles() {
        assert_eq!(median(vec![5, 1, 9]), 5);
        assert_eq!(median(vec![1, 2, 4, 9]), 3);
        assert_eq!(median(vec![1, 2, 3, 9]), 2);
        let odd: Vec<_> = [4, 10, 8, 6, 12].iter().map(|m| done(*m, 0, 0)).collect();
        let steps = [stage("progress", 0)];
        let shown = estimate(&steps, &odd, 2 * MIN).expect("estimate");
        assert_eq!(shown.remaining_ms, 6 * MIN);
        let even: Vec<_> = [4, 10, 8, 7, 12, 1]
            .iter()
            .map(|m| done(*m, 0, 0))
            .collect();
        let shown = estimate(&steps, &even, 2 * MIN).expect("estimate");
        assert_eq!(shown.remaining_ms, 5 * MIN + MIN / 2);
    }

    #[test]
    fn at_the_median_it_is_not_late_and_one_ms_past_it_is() {
        let sample = five(10, 10, 10);
        let steps = [stage("checks", 0)];
        let at = estimate(&steps, &sample, 10 * MIN).expect("estimate");
        assert!(!at.late);
        assert_eq!(at.remaining_ms, 10 * MIN);
        assert_eq!(at.elapsed_ms, 10 * MIN);
        let past = estimate(&steps, &sample, 10 * MIN + 1).expect("estimate");
        assert!(past.late);
        assert_eq!(past.remaining_ms, 10 * MIN);
        assert_eq!(past.elapsed_ms, 10 * MIN + 1);
    }

    #[test]
    fn every_median_zero_gives_zero_percent_then_ninety_nine() {
        let sample = five(0, 0, 0);
        let steps = [stage("progress", 0)];
        let none = estimate(&steps, &sample, 0).expect("estimate");
        assert_eq!(
            (none.elapsed_ms, none.remaining_ms, none.percent),
            (0, 0, 0)
        );
        assert!(!none.late);
        let later = estimate(&steps, &sample, MIN).expect("estimate");
        assert_eq!(
            (later.remaining_ms, later.percent, later.late),
            (0, 99, true)
        );
    }

    #[test]
    fn the_percent_never_passes_99() {
        let sample = five(1, 0, 0);
        let steps = [stage("progress", 0)];
        let shown = estimate(&steps, &sample, MIN).expect("estimate");
        assert_eq!((shown.remaining_ms, shown.percent), (0, 99));
    }

    #[test]
    fn a_skipped_step_counts_zero_in_the_median() {
        let mut sample = vec![done(10, 0, 20), done(10, 0, 20), done(10, 0, 20)];
        sample.extend(five(10, 5, 20)[..2].iter().cloned());
        let steps = [stage("progress", 0)];
        let shown = estimate(&steps, &sample, 10 * MIN).expect("estimate");
        assert_eq!(shown.remaining_ms, 20 * MIN);
    }

    #[test]
    fn alternating_visits_add_up_and_a_wait_is_subtracted() {
        let sample = five(10, 10, 20);
        let steps = [
            stage("progress", 0),
            stage("review", 10 * MIN),
            stage("checks", 20 * MIN),
            stage("review", 30 * MIN),
        ];
        let shown = estimate(&steps, &sample, 40 * MIN).expect("estimate");
        assert_eq!(shown.remaining_ms, 0);
        assert!(!shown.late);
        let view = progress(&steps, &sample, T0 + 40 * MIN, Phase::Open).expect("rows");
        assert_eq!(
            (
                view.active_ms.progress,
                view.active_ms.checks,
                view.active_ms.review
            ),
            (10 * MIN, 10 * MIN, 20 * MIN)
        );
        let paused = [
            stage("progress", 0),
            wait("open", 2 * MIN),
            wait("closed", 8 * MIN),
            stage("checks", 10 * MIN),
        ];
        let view = progress(&paused, &sample, T0 + 10 * MIN, Phase::Open).expect("rows");
        assert_eq!(view.active_ms.progress, 4 * MIN);
        let crossing = [
            stage("progress", 0),
            wait("open", 8 * MIN),
            stage("checks", 10 * MIN),
            wait("closed", 12 * MIN),
        ];
        let view = progress(&crossing, &sample, T0 + 20 * MIN, Phase::Open).expect("rows");
        assert_eq!(view.active_ms.progress, 8 * MIN);
        assert_eq!(view.active_ms.checks, 8 * MIN);
    }

    #[test]
    fn failed_and_done_time_accrue_nothing() {
        let steps = [
            stage("progress", 0),
            stage("failed", 5 * MIN),
            stage("progress", 50 * MIN),
            stage("done", 55 * MIN),
        ];
        let view = progress(&steps, &[], T0 + 500 * MIN, Phase::Resolved).expect("rows");
        assert_eq!(view.active_ms.progress, 10 * MIN);
        assert_eq!((view.active_ms.checks, view.active_ms.review), (0, 0));
    }

    #[test]
    fn the_end_time_does_not_drift_while_the_thread_is_active() {
        let sample = five(10, 10, 10);
        let steps = [stage("progress", 0), stage("checks", 12 * MIN)];
        let first = estimate(&steps, &sample, 14 * MIN).expect("estimate");
        let second = estimate(&steps, &sample, 21 * MIN).expect("estimate");
        assert_eq!(
            14 * MIN + first.remaining_ms,
            21 * MIN + second.remaining_ms
        );
    }

    #[test]
    fn a_clock_step_backwards_clamps_to_zero() {
        let sample = five(10, 10, 10);
        let steps = [stage("progress", 30 * MIN), stage("checks", 10 * MIN)];
        let view = progress(&steps, &sample, T0 + 15 * MIN, Phase::Open).expect("rows");
        assert_eq!(view.active_ms.progress, 0);
        assert_eq!(view.active_ms.checks, 5 * MIN);
        let before = [stage("progress", 30 * MIN)];
        let view = progress(&before, &sample, T0 + 10 * MIN, Phase::Open).expect("rows");
        assert_eq!(view.active_ms.progress, 0);
    }

    #[test]
    fn a_row_that_does_not_parse_gives_no_estimate_and_leaves_a_sample_thread_out() {
        let mut broken = stage("progress", 0);
        broken.at = "later".into();
        let sample = five(10, 10, 10);
        assert_eq!(estimate(&[broken.clone()], &sample, MIN), None);
        let mut with_broken = sample.clone();
        with_broken.push(vec![broken]);
        let view =
            progress(&[stage("progress", 0)], &with_broken, T0 + MIN, Phase::Open).expect("rows");
        assert_eq!(view.sample, 5);
        assert!(view.estimate.is_some());
    }

    #[test]
    fn visits_keep_the_last_twelve_oldest_first() {
        let steps: Vec<_> = (0..15)
            .map(|index| {
                stage(
                    if index % 2 == 0 { "progress" } else { "checks" },
                    index * MIN,
                )
            })
            .collect();
        let view = progress(&steps, &[], T0 + 20 * MIN, Phase::Open).expect("rows");
        assert_eq!(view.visits.len(), 12);
        assert_eq!(view.visits[0], "checks");
        assert_eq!(view.visits[11], "progress");
    }
}
