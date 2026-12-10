//! The daemon's stop is bounded: every step waits against one shared deadline,
//! and a step that overruns is logged by name and abandoned, so a stuck step
//! cannot hold the process until launchd kills it and the run reads `crashed`.

use super::tasks::{Done, spawn_eager};
use std::cell::RefCell;
use std::future::Future;
use std::rc::Rc;
use std::time::Duration;
use tokio::time::Instant;

/// Time the stop steps may take in total. 12 s fits the slowest bounded step
/// (Slack, 8 s) plus the later ones and leaves room, under the plist's 20 s
/// `ExitTimeOut`, for the clean marker and the close (two SQLite busy waits of
/// 2 s).
pub const STOP_DEADLINE: Duration = Duration::from_millis(12000);

/// Minimum time every step gets, even past the shared deadline, so a step that
/// would finish in a few milliseconds is not blamed for an earlier stuck one.
/// At most 23 steps follow the first, so even if all of them stall the stop adds
/// about 1.2 s, inside the room left under the plist's `ExitTimeOut`.
const STEP_FLOOR: Duration = Duration::from_millis(50);

/// Steps at least this slow are logged even when they finish in time.
const SLOW_STEP: Duration = Duration::from_millis(500);

pub struct StopTrace {
    started: Instant,
    deadline: Instant,
    log: Rc<dyn Fn(&str)>,
    overran: RefCell<Vec<&'static str>>,
}

impl StopTrace {
    pub fn new(deadline: Duration, log: Rc<dyn Fn(&str)>) -> Self {
        let started = Instant::now();
        Self {
            started,
            deadline: started + deadline,
            log,
            overran: RefCell::new(Vec::new()),
        }
    }

    /// Start `work` at once, as a detached task that survives the deadline, and
    /// log its own duration when it is slow, however late it is joined.
    pub fn spawn(&self, name: &'static str, work: impl Future<Output = ()> + 'static) -> Done {
        let log = Rc::clone(&self.log);
        spawn_eager(async move {
            let begun = Instant::now();
            work.await;
            let took = begun.elapsed();
            if took >= SLOW_STEP {
                log(&format!("stop: step {name} took {} ms", took.as_millis()));
            }
        })
    }

    /// Start `work` like `spawn` when the part exists, keeping its name for
    /// the wait, so each stopped part is named once.
    pub fn begin(
        &self,
        name: &'static str,
        work: Option<impl Future<Output = ()> + 'static>,
    ) -> (&'static str, Option<Done>) {
        (name, work.map(|work| self.spawn(name, work)))
    }

    /// Wait for `step`, giving up when the shared deadline passes. Returns
    /// whether it finished. A step reached after the deadline still gets `STEP_FLOOR`.
    pub async fn step(&self, name: &'static str, step: impl Future<Output = ()>) -> bool {
        let begun = Instant::now();
        let limit = self.deadline.max(begun + STEP_FLOOR);
        let finished = tokio::time::timeout_at(limit, step).await.is_ok();
        if !finished {
            self.overran.borrow_mut().push(name);
            (self.log)(&format!(
                "stop: step {name} still running after {} ms, abandoned at the {} ms deadline",
                begun.elapsed().as_millis(),
                (self.deadline - self.started).as_millis()
            ));
        }
        finished
    }

    pub fn finish(&self) {
        let overran = self.overran.borrow();
        let total = self.started.elapsed().as_millis();
        if overran.is_empty() {
            (self.log)(&format!("stop: done in {total} ms"));
        } else {
            (self.log)(&format!(
                "stop: done in {total} ms, abandoned {}",
                overran.join(", ")
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn trace(deadline_ms: u64) -> (StopTrace, Rc<RefCell<Vec<String>>>) {
        let lines = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&lines);
        let log: Rc<dyn Fn(&str)> = Rc::new(move |line| sink.borrow_mut().push(line.to_string()));
        (
            StopTrace::new(Duration::from_millis(deadline_ms), log),
            lines,
        )
    }

    #[tokio::test]
    async fn a_step_that_never_finishes_is_abandoned_at_the_deadline_and_named() {
        let (trace, lines) = trace(60);
        let began = Instant::now();
        assert!(trace.step("quick", async {}).await);
        assert!(!trace.step("stuck", std::future::pending()).await);
        assert!(began.elapsed() < Duration::from_millis(1000));
        // The deadline is shared: a later slow step gets no new budget.
        let late = Instant::now();
        assert!(
            !trace
                .step("late", tokio::time::sleep(Duration::from_secs(30)))
                .await
        );
        assert!(late.elapsed() < Duration::from_millis(200));
        assert!(trace.step("after", async {}).await);
        // A later step that needs a few milliseconds is not blamed either.
        assert!(
            trace
                .step("brief", tokio::time::sleep(Duration::from_millis(10)))
                .await
        );
        trace.finish();
        let lines = lines.borrow();
        assert!(lines[0].starts_with("stop: step stuck still running"));
        assert!(lines.iter().any(|line| line.contains("step late")));
        assert!(lines.last().unwrap().ends_with("abandoned stuck, late"));
    }

    #[tokio::test]
    async fn steps_inside_the_deadline_leave_a_quiet_clean_trace() {
        let (trace, lines) = trace(5000);
        assert!(trace.step("a", async {}).await);
        assert!(
            trace
                .step("b", tokio::time::sleep(Duration::from_millis(5)))
                .await
        );
        trace.finish();
        let lines = lines.borrow();
        assert_eq!(lines.len(), 1);
        assert!(lines[0].starts_with("stop: done in "));
        assert!(!lines[0].contains("abandoned"));
    }

    #[tokio::test]
    async fn begin_starts_a_present_part_at_once_and_skips_a_missing_one() {
        tokio::task::LocalSet::new()
            .run_until(async {
                let (trace, _) = trace(5000);
                let started = Rc::new(std::cell::Cell::new(false));
                let flag = Rc::clone(&started);
                let (name, present) = trace.begin(
                    "present",
                    Some(async move {
                        flag.set(true);
                    }),
                );
                assert_eq!(name, "present");
                assert!(started.get());
                assert!(trace.step(name, present.expect("started").wait()).await);
                let (name, missing) = trace.begin("missing", None::<std::future::Ready<()>>);
                assert_eq!(name, "missing");
                assert!(missing.is_none());
            })
            .await;
    }

    #[tokio::test]
    async fn an_abandoned_task_keeps_running_and_logs_its_own_duration() {
        tokio::task::LocalSet::new()
            .run_until(async {
                let (trace, lines) = trace(30);
                let finished = Rc::new(std::cell::Cell::new(false));
                let flag = Rc::clone(&finished);
                let slow = trace.spawn("slow", async move {
                    tokio::time::sleep(Duration::from_millis(600)).await;
                    flag.set(true);
                });
                assert!(!trace.step("slow", slow.wait()).await);
                assert!(!finished.get());
                slow.wait().await;
                assert!(finished.get());
                let lines = lines.borrow();
                assert!(lines.iter().any(|l| l.starts_with("stop: step slow took ")));
            })
            .await;
    }
}
