//! The execution evidence shown when the owner selects a schedule.
use crate::time::parse_ms;
use serde::Serialize;

pub const HISTORY_LIMIT: usize = 20;

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub id: String,
    pub state: String,
    pub at: String,
    pub admitted: Option<String>,
    pub started: Option<String>,
    pub ended: Option<String>,
    pub session: Option<String>,
    pub exit: Option<i64>,
    pub summary: Option<String>,
    pub duration_ms: Option<i64>,
}

impl Run {
    pub fn with_duration(mut self) -> Self {
        self.duration_ms = self
            .started
            .as_deref()
            .and_then(parse_ms)
            .zip(self.ended.as_deref().and_then(parse_ms))
            .and_then(|(start, end)| end.checked_sub(start))
            .filter(|ms| *ms >= 0);
        self
    }
}

#[derive(Debug, Serialize)]
pub struct Skip {
    pub at: String,
    pub reason: String,
}

#[derive(Debug, Default, Serialize)]
pub struct History {
    pub runs: Vec<Run>,
    pub skips: Vec<Skip>,
    /// Source unreadable, incomplete, changed during the read, or older records omitted.
    pub partial: bool,
}

impl History {
    pub fn newest(runs: Vec<Run>) -> Self {
        let mut history = Self {
            runs,
            ..Default::default()
        };
        history.bound();
        history
    }

    pub fn bound(&mut self) {
        self.partial |= self.runs.len() > HISTORY_LIMIT || self.skips.len() > HISTORY_LIMIT;
        while self.runs.len() > HISTORY_LIMIT {
            let last = self
                .runs
                .iter()
                .rposition(|run| run.state != "running")
                .unwrap_or(self.runs.len() - 1);
            self.runs.remove(last);
        }
        self.skips.truncate(HISTORY_LIMIT);
    }
}
