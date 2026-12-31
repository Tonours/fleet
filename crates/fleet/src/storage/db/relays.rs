//! A thread's relay (migration 55): its move from a plan profile to an
//! implement profile, and the questions only the owner answers.

use super::*;
use crate::config::schema::RelayGo;

/// One row of `relays`. The sweep is its only writer of transitions; a
/// running adversary only stores its verdict under its attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayRecord {
    pub thread: String,
    pub plan_profile: String,
    pub implement_profile: String,
    pub phase: RelayPhase,
    /// Every family the thread planned on since it last entered `planning`.
    pub authors: Vec<String>,
    /// The print of the plan text judged, or bound by the open question.
    pub print: Option<String>,
    pub attempt: Option<String>,
    pub adversary: Option<String>,
    /// The adversary's family, resolved when it was launched.
    pub adversary_family: Option<String>,
    pub verdict: Option<String>,
    pub findings: Option<String>,
    pub question: Option<String>,
    /// Text still to type into the planner's pane.
    pub message: Option<String>,
    pub contests: i64,
    pub returns: i64,
    pub runs: i64,
    /// The `go` of the project relay on the machine that placed the thread
    /// here; none: the project of this machine says it.
    pub go: Option<RelayGo>,
}

impl RelayRecord {
    pub fn new(thread: &str, plan: &str, implement: &str, family: &str) -> Self {
        Self {
            thread: thread.to_string(),
            plan_profile: plan.to_string(),
            implement_profile: implement.to_string(),
            phase: RelayPhase::Planning,
            authors: vec![family.to_string()],
            print: None,
            attempt: None,
            adversary: None,
            adversary_family: None,
            verdict: None,
            findings: None,
            question: None,
            message: None,
            contests: 0,
            returns: 0,
            runs: 0,
            go: None,
        }
    }
}

fn relay_row(row: &Row<'_>) -> rusqlite::Result<RelayRecord> {
    Ok(RelayRecord {
        thread: row.get("thread")?,
        plan_profile: row.get("plan_profile")?,
        implement_profile: row.get("implement_profile")?,
        phase: row.get("phase")?,
        authors: json_column(row, "authors")?,
        print: row.get("print")?,
        attempt: row.get("attempt")?,
        adversary: row.get("adversary")?,
        adversary_family: row.get("adversary_family")?,
        verdict: row.get("verdict")?,
        findings: row.get("findings")?,
        question: row.get("question")?,
        message: row.get("message")?,
        contests: row.get("contests")?,
        returns: row.get("returns")?,
        runs: row.get("runs")?,
        go: row
            .get::<_, Option<String>>("go")?
            .and_then(|go| RelayGo::parse(&go)),
    })
}

/// Withdraws the thread's open relay questions, so one a crash left
/// beside the relay row does not outlive the step that replaces it.
fn withdraw_relay_questions_in(conn: &Connection, thread: &str) -> Res<()> {
    execute(
        conn,
        "UPDATE questions SET status = 'withdrawn' WHERE from_thread = ? AND chain LIKE 'relay:%' AND status = 'open'",
        params![thread],
    )?;
    Ok(())
}

/// Writes `relay` over its row while the row is still in `from`; whether it did.
fn put_relay_in(conn: &Connection, relay: &RelayRecord, from: RelayPhase) -> Res<bool> {
    let changed = execute(
        conn,
        "UPDATE relays SET phase = ?, authors = ?, print = ?, attempt = ?, adversary = ?, adversary_family = ?, verdict = ?, findings = ?, question = ?, message = ?, contests = ?, returns = ?, runs = ?, updated_at = ? WHERE thread = ? AND phase = ?",
        params![
            relay.phase,
            json_text(&relay.authors)?,
            relay.print,
            relay.attempt,
            relay.adversary,
            relay.adversary_family,
            relay.verdict,
            relay.findings,
            relay.question,
            relay.message,
            relay.contests,
            relay.returns,
            relay.runs,
            now(),
            relay.thread,
            from,
        ],
    )? == 1;
    if changed && relay.phase != from {
        journal::journal_in(
            conn,
            "relay",
            Some(&relay.thread),
            &relay.thread,
            &format!("{} -> {}", from.as_str(), relay.phase.as_str()),
        )?;
    }
    Ok(changed)
}

impl Storage {
    pub fn create_relay(&self, relay: &RelayRecord) -> Result<(), StorageError> {
        self.with("create relay", |conn| transaction(conn, false, || {
            let at = now();
            execute(
                conn,
                "INSERT INTO relays (thread, plan_profile, implement_profile, phase, authors, go, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    relay.thread,
                    relay.plan_profile,
                    relay.implement_profile,
                    relay.phase,
                    json_text(&relay.authors)?,
                    relay.go.map(RelayGo::as_str),
                    at,
                    at,
                ],
            )?;
            journal::journal_in(
                conn,
                "relay",
                Some(&relay.thread),
                &relay.thread,
                relay.phase.as_str(),
            )
        }))
    }

    pub fn relay(&self, thread: &str) -> Result<Option<RelayRecord>, StorageError> {
        self.with("read relay", |conn| {
            query_one(
                conn,
                "SELECT * FROM relays WHERE thread = ?",
                params![thread],
                relay_row,
            )
        })
    }

    /// The relays still running, oldest first.
    pub fn live_relays(&self) -> Result<Vec<RelayRecord>, StorageError> {
        self.with("read live relays", |conn| {
            query_all(
                conn,
                "SELECT * FROM relays WHERE phase <> 'stopped' ORDER BY created_at, rowid",
                [],
                relay_row,
            )
        })
    }

    /// Writes `relay` while its row is still in `from`; whether it did.
    pub fn put_relay(&self, relay: &RelayRecord, from: RelayPhase) -> Result<bool, StorageError> {
        self.with("write relay", |conn| {
            transaction(conn, false, || put_relay_in(conn, relay, from))
        })
    }

    /// An adversary's result, kept only while the relay still waits for
    /// this attempt.
    pub fn relay_verdict(
        &self,
        thread: &str,
        attempt: &str,
        verdict: &str,
        findings: &str,
    ) -> Result<bool, StorageError> {
        self.with("store relay verdict", |conn| {
            Ok(execute(
                conn,
                "UPDATE relays SET verdict = ?, findings = ?, updated_at = ? WHERE thread = ? AND attempt = ? AND phase = 'judging' AND verdict IS NULL",
                params![verdict, findings, now(), thread, attempt],
            )? == 1)
        })
    }

    /// Adds `family` to the authors of the thread's relay, unless it
    /// implements or stopped.
    pub fn relay_author(&self, thread: &str, family: &str) -> Result<(), StorageError> {
        self.with("record relay author", |conn| {
            execute(
                conn,
                "UPDATE relays SET authors = json_insert(authors, '$[#]', ?1), updated_at = ?2 WHERE thread = ?3 AND phase NOT IN ('implementing', 'stopped') AND NOT EXISTS (SELECT 1 FROM json_each(relays.authors) WHERE value = ?1)",
                params![family, now(), thread],
            )?;
            Ok(())
        })
    }

    /// The relay's handover and its row, in one transaction: nothing is
    /// written unless the row is still in `from`. It withdraws the thread's
    /// open relay questions, none of which the new phase answers.
    pub fn relay_hand_over(
        &self,
        next: &Handover,
        relay: &RelayRecord,
        from: RelayPhase,
    ) -> Result<Option<ThreadRecord>, StorageError> {
        self.with("relay hand over", |conn| {
            transaction(conn, false, || {
                if !put_relay_in(conn, relay, from)? {
                    return Ok(None);
                }
                withdraw_relay_questions_in(conn, &relay.thread)?;
                hand_over_in(conn, &relay.thread, next, None).map(Some)
            })
        })
    }

    /// A daemon question only the owner answers: recorded as a plan
    /// question and escalated, in one transaction. It withdraws the thread's
    /// open relay questions first, so a crash before the relay row stored the
    /// last one leaves no orphan beside it.
    pub fn ask_owner(
        &self,
        question: &NewQuestion,
        recommended: Option<&str>,
    ) -> Result<QuestionRecord, StorageError> {
        self.with("ask owner", |conn| {
            transaction(conn, false, || {
                if let QuestionFrom::Thread(thread) = &question.from {
                    withdraw_relay_questions_in(conn, thread)?;
                }
                let (record, created) = record_question_in(conn, question)?;
                if created {
                    execute(
                        conn,
                        "UPDATE questions SET plan = 1 WHERE id = ?",
                        params![record.id],
                    )?;
                    escalate_in(
                        conn,
                        &record.id,
                        &question.text,
                        recommended,
                        None,
                        &question.created_at,
                    )?;
                }
                query_one(
                    conn,
                    "SELECT * FROM questions WHERE id = ?",
                    params![record.id],
                    question_row,
                )?
                .ok_or_else(|| {
                    Failure::Storage(StorageError::new("storage: question row vanished"))
                })
            })
        })
    }
}
