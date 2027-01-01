//! Questions, their answers and the deciders that escalate them.
use super::*;

fn eligible_failure(conn: &Connection, id: &str, updated: &str) -> Res<bool> {
    Ok(query_one(
        conn,
        "SELECT 1 FROM threads t
         WHERE t.id = ?1 AND t.state = 'failed' AND t.updated_at = ?2
           AND NOT EXISTS (
             SELECT 1 FROM questions q
             WHERE q.from_thread = t.id AND q.status = 'open'
           )
           AND NOT EXISTS (
             SELECT 1 FROM decider_incidents di
             WHERE di.kind = 'failed-thread'
               AND di.item_key = t.id
               AND di.generation = t.updated_at
               AND di.handled_at IS NOT NULL
           )",
        params![id, updated],
        |_| Ok(()),
    )?
    .is_some())
}

impl QuestionRecord {
    /// The answer in words, the option's label or else the text, and the text
    /// given beside an option.
    pub(crate) fn answer_words(&self) -> Option<(String, Option<String>)> {
        let answer = self.answer.as_ref()?;
        let label = answer.key.as_ref().and_then(|key| {
            self.options
                .iter()
                .find(|option| &option.key == key)
                .map(|option| option.label.clone())
        });
        let note = label.as_ref().and(answer.text.clone());
        let words = label
            .or_else(|| answer.text.clone())
            .or_else(|| answer.key.clone());
        Some((words.unwrap_or_default(), note))
    }
}

impl Storage {
    /// `recordQuestion`: the record and whether this call created it.
    pub fn record_question(
        &self,
        question: &NewQuestion,
    ) -> Result<(QuestionRecord, bool), StorageError> {
        self.with("record question", |conn| {
            batchable(conn, false, || record_question_in(conn, question))
        })
    }

    /// `askQuestion`: a thread session's question, recorded with what it
    /// changes in one transaction: handed to the coordinator when asked so,
    /// and, once created, the open questions earlier sessions of its thread
    /// left on its chain withdrawn; an open question asked again moves to
    /// the asking session.
    pub fn ask_question(
        &self,
        question: &NewQuestion,
        coordinator: bool,
        plan: bool,
    ) -> Result<(QuestionRecord, bool), StorageError> {
        self.with("ask question", |conn| {
            transaction(conn, false, || {
                let order = question_order(conn, question)?;
                let (mut record, created) = insert_question(conn, question, order.as_deref())?;
                if created && plan {
                    execute(
                        conn,
                        "UPDATE questions SET plan = 1 WHERE id = ?",
                        params![record.id],
                    )?;
                }
                let reopened = !created
                    && record.status == QuestionStatus::Withdrawn
                    && execute(
                        conn,
                        "UPDATE questions SET status = 'open', session_id = ?, factory_order = ?, coordinator = ?, answer_key = NULL, answer_text = NULL, answered_at = NULL, delivered_at = NULL, escalated_at = NULL, reminded_at = NULL, escalation = NULL, recommended = NULL, recommended_text = NULL, answered_by = NULL, decider_at = NULL, tick = NULL, opened = opened + 1 WHERE id = ? AND status = 'withdrawn'",
                        params![question.session_id, order, coordinator, record.id],
                    )? == 1;
                if !created && !reopened {
                    execute(
                        conn,
                        "UPDATE questions SET session_id = ?, factory_order = ? WHERE id = ? AND status = 'open'",
                        params![question.session_id, order, record.id],
                    )?;
                    return Ok((record, false));
                }
                if reopened {
                    record.status = QuestionStatus::Open;
                    record.answer = None;
                    record.coordinator = coordinator;
                    record.escalated_at = None;
                    record.escalation = None;
                    record.recommended = None;
                    record.recommended_text = None;
                    record.answered_by = None;
                    record.decider_at = None;
                    record.opened += 1;
                    journal::journal_in(
                        conn,
                        "question",
                        match &question.from {
                            QuestionFrom::Thread(thread) => Some(thread.as_str()),
                            QuestionFrom::Agent(_) => None,
                        },
                        &record.id,
                        &format!("asked again {} ({})", question.chain, record.opened),
                    )?;
                    // The reopened question is notified again.
                    execute(
                        conn,
                        "DELETE FROM interruptions WHERE key = ?",
                        params![format!("question:{}", record.id)],
                    )?;
                }
                if coordinator {
                    execute(
                        conn,
                        "UPDATE questions SET coordinator = 1 WHERE id = ?",
                        params![record.id],
                    )?;
                }
                record.coordinator = coordinator;
                if let QuestionFrom::Thread(thread) = &question.from {
                    execute(
                        conn,
                        "UPDATE questions SET status = 'withdrawn' WHERE from_thread = ? AND chain = ? AND status = 'open' AND session_id IS NOT ?",
                        params![thread, question.chain, question.session_id],
                    )?;
                }
                if reopened {
                    return Ok((record, false));
                }
                Ok((record, true))
            })
        })
    }

    pub fn question(&self, id: &str) -> Result<Option<QuestionRecord>, StorageError> {
        self.with("read question", |conn| {
            query_one(
                conn,
                "SELECT * FROM questions WHERE id = ?",
                params![id],
                question_row,
            )
        })
    }

    pub(crate) fn linear_question_approved(
        &self,
        project: &str,
        chain: &str,
        digest: &str,
    ) -> Result<bool, StorageError> {
        self.with("read Linear approval", |conn| {
            Ok(query_value::<i64>(conn,
                "SELECT 1 FROM questions WHERE from_agent IS NOT NULL AND project = ? AND chain = ? AND digest = ? AND session_id IS NULL AND status = 'answered' AND answer_key = 'go' AND answered_by = 'owner'",
                params![project, chain, digest],
            )?.is_some())
        })
    }

    pub fn question_chain(&self, id: &str) -> Result<Option<String>, StorageError> {
        self.with("read question chain", |conn| {
            query_value(
                conn,
                "SELECT chain FROM questions WHERE id = ?",
                params![id],
            )
        })
    }

    pub fn answer_question(&self, id: &str, answer: &QuestionAnswer) -> Result<bool, StorageError> {
        self.with("answer question", |conn| answer_in(conn, id, answer, None))
    }

    pub fn answer_question_by(
        &self,
        id: &str,
        answer: &QuestionAnswer,
        by: &str,
    ) -> Result<bool, StorageError> {
        self.with("answer question", |conn| {
            answer_in(conn, id, answer, Some(by))
        })
    }

    pub fn withdraw_question(&self, id: &str) -> Result<bool, StorageError> {
        self.with("withdraw question", |conn| {
            Ok(execute(
                conn,
                "UPDATE questions SET status = 'withdrawn' WHERE id = ? AND status = 'open'",
                params![id],
            )? == 1)
        })
    }

    /// Whether the plan of a thread is settled: its owner answered it, or an order
    /// it carried, closed since, had it handed over.
    pub fn plan_answered(&self, thread: &str) -> Result<bool, StorageError> {
        self.with("read plan answered", |conn| {
            exists(
                conn,
                "SELECT 1 FROM questions WHERE from_thread = ?1 AND plan = 1 AND status = 'answered' AND answered_by = 'owner'
                 UNION ALL SELECT 1 FROM factory_orders o JOIN factory_facts f ON f.order_id = o.id WHERE o.thread = ?1 AND f.kind = 'plan'",
                params![thread],
            )
        })
    }

    pub fn is_plan_question(&self, id: &str) -> Result<bool, StorageError> {
        self.with("read plan question", |conn| {
            Ok(
                query_value::<i64>(conn, "SELECT plan FROM questions WHERE id = ?", params![id])?
                    .is_some_and(|plan| plan != 0),
            )
        })
    }

    /// Hands an open question to the owner with its rephrasing and the
    /// recommended option key; whether it changed.
    pub fn escalate_question(
        &self,
        id: &str,
        text: &str,
        recommended: Option<&str>,
        at: &str,
    ) -> Result<bool, StorageError> {
        self.escalate_question_with_recommendation(id, text, recommended, None, at)
    }

    /// Hands a question to the owner with an option key or a free-text recommendation.
    pub fn escalate_question_with_recommendation(
        &self,
        id: &str,
        text: &str,
        recommended: Option<&str>,
        recommended_text: Option<&str>,
        at: &str,
    ) -> Result<bool, StorageError> {
        self.with("escalate question", |conn| {
            escalate_in(conn, id, text, recommended, recommended_text, at)
        })
    }

    /// The open questions the decider has not seen, oldest first.
    pub fn decider_questions(&self, limit: i64) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read decider questions", |conn| {
            query_all(
                conn,
                concat!(
                    "SELECT * FROM questions WHERE status = 'open' AND (coordinator = 0 OR EXISTS (SELECT 1 FROM threads w WHERE w.id = questions.from_thread AND w.parent IS NOT NULL AND NOT ",
                    open_coordinator!("w"),
                    ")) AND escalated_at IS NULL AND decider_at IS NULL ORDER BY created_at, rowid LIMIT ?"
                ),
                params![limit],
                question_row,
            )
        })
    }

    /// The pending or unknown proposals the decider has not seen, oldest first.
    pub fn decider_proposals(&self, limit: i64) -> Result<Vec<ProposalRecord>, StorageError> {
        self.with("read decider proposals", |conn| {
            query_all(
                conn,
                "SELECT * FROM proposals WHERE status IN ('pending', 'unknown') AND decider_at IS NULL ORDER BY created_at, rowid LIMIT ?",
                params![limit],
                proposal_row,
            )
        })
    }

    pub fn mark_decider(
        &self,
        question_ids: &[String],
        proposal_ids: &[String],
        thread_ids: &[String],
        at: &str,
    ) -> Result<(), StorageError> {
        self.with("mark decider items", |conn| {
            transaction(conn, false, || {
                for id in question_ids {
                    execute(
                        conn,
                        "UPDATE questions SET decider_at = ? WHERE id = ?",
                        params![at, id],
                    )?;
                }
                for id in proposal_ids {
                    execute(
                        conn,
                        "UPDATE proposals SET decider_at = ? WHERE id = ?",
                        params![at, id],
                    )?;
                }
                for id in thread_ids {
                    execute(
                        conn,
                        "UPDATE threads SET decider_at = ? WHERE id = ?",
                        params![at, id],
                    )?;
                }
                Ok(())
            })
        })
    }

    pub fn incident_attempts(
        &self,
        kind: &str,
        item_key: &str,
        generation: &str,
    ) -> Result<i64, StorageError> {
        self.with("read decider incident attempts", |conn| {
            Ok(query_one(
                conn,
                "SELECT attempts FROM decider_incidents WHERE kind = ? AND item_key = ? AND generation = ?",
                params![kind, item_key, generation],
                |row| row.get::<_, i64>(0),
            )?
            .unwrap_or(0))
        })
    }

    pub fn bump_incident_attempt(
        &self,
        kind: &str,
        item_key: &str,
        generation: &str,
        at: &str,
    ) -> Result<i64, StorageError> {
        self.with("bump decider incident attempt", |conn| {
            conn.execute(
                "INSERT INTO decider_incidents (kind, item_key, generation, attempts, updated_at)
                 VALUES (?1, ?2, ?3, 1, ?4)
                 ON CONFLICT(kind, item_key, generation) DO UPDATE SET
                   attempts = attempts + 1,
                   updated_at = excluded.updated_at",
                params![kind, item_key, generation, at],
            )?;
            let count: i64 = conn.query_row(
                "SELECT attempts FROM decider_incidents WHERE kind = ? AND item_key = ? AND generation = ?",
                params![kind, item_key, generation],
                |row| row.get(0),
            )?;
            Ok(count)
        })
    }

    pub fn mark_incident_handled(
        &self,
        kind: &str,
        item_key: &str,
        generation: &str,
        question_id: Option<&str>,
        at: &str,
    ) -> Result<(), StorageError> {
        self.with("mark decider incident handled", |conn| {
            conn.execute(
                "INSERT INTO decider_incidents (kind, item_key, generation, attempts, handled_at, question_id, updated_at)
                 VALUES (?1, ?2, ?3, 0, ?5, ?4, ?5)
                 ON CONFLICT(kind, item_key, generation) DO UPDATE SET
                   handled_at = excluded.handled_at,
                   question_id = COALESCE(excluded.question_id, decider_incidents.question_id),
                   updated_at = excluded.updated_at",
                params![kind, item_key, generation, question_id, at],
            )?;
            Ok(())
        })
    }

    pub fn clear_incident(
        &self,
        kind: &str,
        item_key: &str,
        generation: &str,
    ) -> Result<(), StorageError> {
        self.with("clear decider incident", |conn| {
            execute(
                conn,
                "DELETE FROM decider_incidents WHERE kind = ? AND item_key = ? AND generation = ?",
                params![kind, item_key, generation],
            )?;
            Ok(())
        })
    }

    /// Atomically verifies `opened == expected_opened` and `status = 'open' AND escalated_at IS NULL`,
    /// escalates the question, and clears its `decider_incidents` retry row.
    pub fn escalate_question_for_decider(
        &self,
        id: &str,
        expected_opened: i64,
        text: &str,
        at: &str,
    ) -> Result<bool, StorageError> {
        let generation = expected_opened.to_string();
        self.with("escalate decider question atomically", |conn| {
            // Reserve the writer before validating the opening. A concurrent board write
            // can otherwise make a deferred read transaction impossible to upgrade.
            transaction(conn, true, || {
                let matches = query_one(
                    conn,
                    "SELECT 1 FROM questions WHERE id = ? AND status = 'open' AND escalated_at IS NULL AND opened = ?",
                    params![id, expected_opened],
                    |_| Ok(()),
                )?
                .is_some();
                if !matches {
                    return Ok(false);
                }
                let escalated = escalate_in(conn, id, text, None, None, at)?;
                if escalated {
                    execute(
                        conn,
                        "DELETE FROM decider_incidents WHERE kind = 'question' AND item_key = ? AND generation = ?",
                        params![id, generation],
                    )?;
                }
                Ok(escalated)
            })
        })
    }

    /// Each surviving failure retains its attempts when the group grows or shrinks.
    /// Count one sweep in a single transaction even for a large group.
    pub(crate) fn bump_failure_attempts(
        &self,
        members: &[ThreadRecord],
        at: &str,
    ) -> Result<i64, StorageError> {
        self.with("count retries for failed threads", |conn| {
            transaction(conn, true, || {
                let mut highest = 0;
                let mut bump = conn.prepare_cached(
                    "INSERT INTO decider_incidents (kind, item_key, generation, attempts, updated_at)
                     VALUES ('failed-thread', ?1, ?2, 1, ?3)
                     ON CONFLICT(kind, item_key, generation) DO UPDATE SET
                        attempts = attempts + 1, updated_at = excluded.updated_at
                     RETURNING attempts",
                )?;
                for thread in members {
                    if eligible_failure(conn, &thread.id, &thread.updated_at)? {
                        let count: i64 = bump.query_row(params![thread.id, thread.updated_at, at], |r| r.get(0))?;
                        highest = highest.max(count);
                    }
                }
                Ok(highest)
            })
        })
    }

    /// Atomically revalidates failed group members, builds the escalation copy and digest
    /// from only the surviving eligible members, creates and escalates the single
    /// `failed-group` question, marks every remaining member handled in `decider_incidents`,
    /// and clears any legacy group retry counter.
    pub fn escalate_failed_group_atomic<F>(
        &self,
        members: &[(String, String)],
        group_key: &str,
        group_gen: &str,
        at: &str,
        build: F,
    ) -> Result<Option<(QuestionRecord, usize)>, StorageError>
    where
        F: FnOnce(&[(&str, &str)]) -> (NewQuestion, String),
    {
        self.with("escalate failed group atomically", |conn| {
            // Reserve the writer before revalidation, just as for one question.
            transaction(conn, true, || {
                let mut still_failed = Vec::new();
                for (tid, expected_updated) in members {
                    if eligible_failure(conn, tid, expected_updated)? {
                        still_failed.push((tid.as_str(), expected_updated.as_str()));
                    }
                }
                if still_failed.is_empty() {
                    execute(
                        conn,
                        "DELETE FROM decider_incidents WHERE kind = 'failed-group' AND item_key = ? AND generation = ?",
                        params![group_key, group_gen],
                    )?;
                    return Ok(None);
                }
                let (question, body) = build(&still_failed);
                let (record, _) = record_question_in(conn, &question)?;
                if record.escalated_at.is_none() {
                    escalate_in(conn, &record.id, &body, None, None, at)?;
                }
                for (tid, updated_at) in &still_failed {
                    conn.execute(
                        "INSERT INTO decider_incidents (kind, item_key, generation, attempts, handled_at, question_id, updated_at)
                         VALUES ('failed-thread', ?1, ?2, 0, ?4, ?3, ?4)
                         ON CONFLICT(kind, item_key, generation) DO UPDATE SET
                           handled_at = excluded.handled_at,
                           question_id = COALESCE(excluded.question_id, decider_incidents.question_id),
                           updated_at = excluded.updated_at",
                        params![tid, updated_at, record.id, at],
                    )?;
                }
                execute(
                    conn,
                    "DELETE FROM decider_incidents WHERE kind = 'failed-group' AND item_key = ? AND generation = ?",
                    params![group_key, group_gen],
                )?;
                Ok(Some((record, still_failed.len())))
            })
        })
    }

    /// True while a question has an active transient-retry incident in decider
    /// (between 1 and 2 failed attempts, not yet handled/escalated).
    pub fn question_retrying_in_decider(
        &self,
        question_id: &str,
        opened: i64,
    ) -> Result<bool, StorageError> {
        let generation = opened.to_string();
        self.with("check question retrying in decider", |conn| {
            Ok(query_one(
                conn,
                "SELECT 1 FROM decider_incidents
                 WHERE kind = 'question' AND item_key = ? AND generation = ?
                   AND attempts > 0 AND attempts < 3 AND handled_at IS NULL",
                params![question_id, generation],
                |_| Ok(()),
            )?
            .is_some())
        })
    }

    pub fn escalated_questions(&self) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read escalated questions", |conn| {
            query_all(
                conn,
                "SELECT * FROM questions WHERE status = 'open' AND escalated_at IS NOT NULL ORDER BY created_at, rowid",
                [],
                question_row,
            )
        })
    }

    /// Marks each open plan question escalated at or before `escalated_before` and
    /// not yet reminded as reminded at `at`; the ids it marked. Once per question.
    pub fn remind_plan_questions(
        &self,
        escalated_before: &str,
        at: &str,
    ) -> Result<Vec<String>, StorageError> {
        self.with("remind plan questions", |conn| {
            transaction(conn, true, || {
                let ids: Vec<String> = query_all(
                    conn,
                    "SELECT id FROM questions WHERE status = 'open' AND plan = 1 AND escalated_at IS NOT NULL AND escalated_at <= ? AND reminded_at IS NULL ORDER BY created_at, rowid",
                    params![escalated_before],
                    |row| row.get(0),
                )?;
                for id in &ids {
                    execute(
                        conn,
                        "UPDATE questions SET reminded_at = ? WHERE id = ?",
                        params![at, id],
                    )?;
                }
                Ok(ids)
            })
        })
    }

    /// The open questions reminded at or after `since`.
    pub fn reminded_questions(&self, since: &str) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read reminded questions", |conn| {
            query_all(
                conn,
                "SELECT * FROM questions WHERE status = 'open' AND reminded_at >= ? ORDER BY reminded_at, rowid",
                params![since],
                question_row,
            )
        })
    }

    pub fn waiting_questions(
        &self,
        since: &str,
        before: &str,
    ) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read waiting questions", |conn| {
            query_all(
                conn,
                concat!(
                    "SELECT * FROM questions WHERE status = 'open' AND escalated_at IS NULL AND (coordinator = 0 OR EXISTS (SELECT 1 FROM threads w WHERE w.id = questions.from_thread AND w.parent IS NOT NULL AND NOT ",
                    open_coordinator!("w"),
                    ")) AND created_at <= ? AND created_at >= ? ORDER BY created_at, rowid"
                ),
                params![before, since],
                question_row,
            )
        })
    }

    pub fn owner_proposals(&self) -> Result<Vec<ProposalRecord>, StorageError> {
        self.with("read owner proposals", |conn| {
            query_all(
                conn,
                "SELECT * FROM proposals WHERE status IN ('pending', 'unknown') AND decider_at IS NOT NULL ORDER BY created_at, rowid",
                [],
                proposal_row,
            )
        })
    }

    /// The decisions since `since` the owner did not make, oldest first.
    pub fn decided_since(&self, since: &str) -> Result<Vec<Decided>, StorageError> {
        self.with("read decided", |conn| {
            let questions = query_all(
                conn,
                "SELECT * FROM questions WHERE status = 'answered' AND answered_at > ? AND answered_by IS NOT NULL AND answered_by != 'owner'",
                params![since],
                question_row,
            )?;
            let mut decided: Vec<Decided> = questions
                .into_iter()
                .filter_map(|question| {
                    let (answer, note) = question.answer_words()?;
                    let from = match &question.from {
                        QuestionFrom::Agent(name) | QuestionFrom::Thread(name) => name.clone(),
                    };
                    Some(Decided {
                        at: question.answer?.at,
                        by: question.answered_by?,
                        what: question.text,
                        answer,
                        kind: "question".to_string(),
                        project: question.project,
                        from: Some(from),
                        note,
                    })
                })
                .collect();
            decided.extend(query_all(
                conn,
                "SELECT decided_at AS at, decided_via AS by, summary AS what, status AS answer, project, agent, note FROM proposals WHERE decided_at > ? AND decided_via IS NOT NULL AND decided_via NOT IN ('board', 'cli', 'slack') UNION ALL SELECT settled_at, settled_via, summary, status, project, agent, note FROM proposals WHERE settled_at > ? AND settled_via IS NOT NULL AND settled_via NOT IN ('board', 'cli', 'slack')",
                params![since, since],
                |row| {
                    Ok(Decided {
                        at: row.get("at")?,
                        by: row.get("by")?,
                        what: row.get("what")?,
                        answer: row.get("answer")?,
                        kind: "proposal".to_string(),
                        project: row.get("project")?,
                        from: Some(row.get("agent")?),
                        note: row.get("note")?,
                    })
                },
            )?);
            decided.sort_by(|a, b| a.at.cmp(&b.at));
            Ok(decided)
        })
    }

    /// The questions of agents that someone else than the owner answered in the
    /// journal interval `(from, through]`, oldest first.
    pub(crate) fn decided_between(
        &self,
        from: i64,
        through: i64,
    ) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read what was decided", |conn| {
            query_all(
                conn,
                concat!(
                    "SELECT q.* FROM journal j JOIN questions q ON q.id = j.subject
                     WHERE j.seq > ? AND j.seq <= ? AND j.kind = 'question' AND j.text GLOB 'answered *'
                       AND q.status = 'answered' AND q.answered_by <> 'owner' AND NOT ",
                    own_check!("q"),
                    " ORDER BY j.seq"
                ),
                params![from, through],
                question_row,
            )
        })
    }

    /// The newest `limit` questions of agents the owner answered from `from` and
    /// before `until`, oldest first, wherever they did: the app, a terminal, or
    /// Slack, which takes an answer from the owner alone. The app says when it got as many, since older
    /// ones can be left out. Answers sent at once have one time: they keep the
    /// order of their decision, the one the owner read them in.
    pub(crate) fn owner_answers(
        &self,
        from: Option<&str>,
        until: Option<&str>,
        limit: i64,
    ) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read the owner's answers", |conn| {
            let mut answers = query_all(
                conn,
                concat!(
                    "SELECT q.* FROM questions q
                     WHERE q.status = 'answered' AND q.answered_by = 'owner'
                       AND (?1 IS NULL OR q.answered_at >= ?1) AND (?2 IS NULL OR q.answered_at < ?2)
                       AND NOT ",
                    own_check!("q"),
                    " ORDER BY q.answered_at DESC,
                       (SELECT max(m.rowid) FROM decision_members m WHERE m.question = q.id) DESC,
                       q.rowid DESC LIMIT ?3"
                ),
                params![from, until, limit],
                question_row,
            )?;
            answers.reverse();
            Ok(answers)
        })
    }

    /// What was answered to the questions that the agent of a thread asked, not to those
    /// that Fleet asks about it, the first answer first. Those of one moment keep the
    /// order in which they were written.
    pub(crate) fn answers_to_thread(
        &self,
        thread: &str,
    ) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read the answers to a thread", |conn| {
            query_all(
                conn,
                "SELECT q.* FROM questions q
                 WHERE q.from_thread = ?1 AND q.chain = ?1 AND q.status = 'answered'
                 ORDER BY q.answered_at,
                   (SELECT max(j.seq) FROM journal j
                    WHERE j.thread = ?1 AND j.kind = 'question' AND j.subject = q.id),
                   q.rowid",
                params![thread],
                question_row,
            )
        })
    }

    pub fn open_questions(
        &self,
        project: Option<&str>,
        limit: i64,
    ) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read open questions", |conn| match project {
            None => query_all(
                conn,
                "SELECT * FROM questions WHERE status = 'open' ORDER BY created_at DESC, rowid DESC LIMIT ?",
                params![limit],
                question_row,
            ),
            Some(project) => query_all(
                conn,
                "SELECT * FROM questions WHERE status = 'open' AND project = ? ORDER BY created_at DESC, rowid DESC LIMIT ?",
                params![project, limit],
                question_row,
            ),
        })
    }

    pub fn open_questions_for_topics(
        &self,
        decision_ids: &[&str],
        thread_ids: &[&str],
        limit: i64,
    ) -> Result<Vec<QuestionRecord>, StorageError> {
        if decision_ids.is_empty() && thread_ids.is_empty() {
            return Ok(Vec::new());
        }
        self.with("read open questions for visible topics", |conn| {
            let decisions = json_text(decision_ids)?;
            let threads = json_text(thread_ids)?;
            query_all(
                conn,
                "SELECT * FROM questions
                 WHERE status = 'open'
                   AND (id IN (SELECT value FROM json_each(?1))
                        OR from_thread IN (SELECT value FROM json_each(?2)))
                 ORDER BY created_at DESC, rowid DESC
                 LIMIT ?3",
                params![decisions, threads, limit],
                question_row,
            )
        })
    }

    pub fn open_question_count(&self, project: Option<&str>) -> Result<i64, StorageError> {
        self.with("count open questions", |conn| {
            Ok(conn.prepare_cached("SELECT count(*) FROM questions WHERE status = 'open' AND (?1 IS NULL OR project = ?1)")?.query_row(
                params![project],
                |row| row.get(0),
            )?)
        })
    }

    pub fn questions_from(
        &self,
        agent: &str,
        limit: i64,
    ) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read questions from agent", |conn| {
            query_all(
                conn,
                "SELECT * FROM questions WHERE from_agent = ? ORDER BY created_at DESC, rowid DESC LIMIT ?",
                params![agent, limit],
                question_row,
            )
        })
    }

    pub fn recent_questions_from(
        &self,
        agent: &str,
        since: &str,
        limit: i64,
    ) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read recent questions from agent", |conn| {
            query_all(
                conn,
                "SELECT * FROM questions WHERE from_agent = ?1 \
                 AND (status = 'open' OR COALESCE(answered_at, created_at) > ?2) \
                 ORDER BY CASE WHEN status = 'open' THEN 0 ELSE 1 END, \
                          CASE WHEN status = 'open' THEN created_at \
                               ELSE COALESCE(answered_at, created_at) END DESC, \
                          rowid DESC \
                 LIMIT ?3",
                params![agent, since, limit],
                question_row,
            )
        })
    }

    pub fn questions_from_thread(
        &self,
        thread: &str,
        limit: i64,
    ) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read questions from thread", |conn| {
            query_all(
                conn,
                concat!(
                    "SELECT * FROM questions WHERE from_thread = ? AND ",
                    thread_chain!(),
                    " ORDER BY created_at DESC, rowid DESC LIMIT ?"
                ),
                params![thread, limit],
                question_row,
            )
        })
    }

    /// Thread-scoped `self.questions` reader: open questions always sort ahead
    /// of recently answered ones so the 20-item cap never evicts an open one.
    pub fn recent_questions_from_thread(
        &self,
        thread: &str,
        since: &str,
        limit: i64,
    ) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read recent questions from thread", |conn| {
            query_all(
                conn,
                concat!(
                    "SELECT * FROM questions WHERE from_thread = ?1 AND ",
                    thread_chain!(),
                    " AND (status = 'open' OR COALESCE(answered_at, created_at) > ?2) ",
                    "ORDER BY CASE WHEN status = 'open' THEN 0 ELSE 1 END, ",
                    "CASE WHEN status = 'open' THEN created_at ELSE COALESCE(answered_at, created_at) END DESC, ",
                    "rowid DESC ",
                    "LIMIT ?3"
                ),
                params![thread, since, limit],
                question_row,
            )
        })
    }

    /// The owner-facing projection gives an escalated question priority even
    /// when it falls outside the global questions page.
    pub fn board_thread_question(
        &self,
        thread: &str,
    ) -> Result<Option<QuestionRecord>, StorageError> {
        self.with("read recipient of thread question", |conn| {
            query_one(conn, concat!(
                "SELECT * FROM questions WHERE from_thread=? AND status='open' AND ",
                thread_chain!(),
                " ORDER BY (escalated_at IS NOT NULL) DESC, coordinator DESC, created_at, rowid LIMIT 1"
            ), params![thread],question_row)
        })
    }

    /// The open question a thread raised in one chain, if any.
    pub fn open_thread_question_in(
        &self,
        thread: &str,
        chain: &str,
    ) -> Result<Option<String>, StorageError> {
        self.with("read open thread question", |conn| {
            query_value(
                conn,
                "SELECT id FROM questions WHERE from_thread = ? AND chain = ? AND status = 'open' ORDER BY created_at, rowid LIMIT 1",
                params![thread, chain],
            )
        })
    }

    pub fn open_thread_question(&self, thread: &str) -> Result<Option<String>, StorageError> {
        self.with("read open thread question", |conn| {
            query_value(
                conn,
                concat!(
                    "SELECT id FROM questions WHERE from_thread = ? AND status = 'open' AND ",
                    thread_chain!(),
                    " ORDER BY coordinator DESC, created_at, rowid LIMIT 1"
                ),
                params![thread],
            )
        })
    }

    /// `undeliveredAnswers`: `(thread, question)` pairs.
    pub fn undelivered_answers(&self) -> Result<Vec<(String, QuestionRecord)>, StorageError> {
        self.with("read undelivered answers", |conn| {
            query_all(
                conn,
                concat!(
                    "SELECT questions.*, from_thread AS thread FROM questions JOIN threads ON threads.id = questions.from_thread WHERE threads.state IN ('working', 'blocked', 'sleeping') AND questions.status = 'answered' AND questions.delivered_at IS NULL AND ",
                    thread_chain!(questions),
                    " AND NOT EXISTS (SELECT 1 FROM decision_deliveries d WHERE d.question=questions.id AND d.representative<>questions.id)",
                    " ORDER BY questions.answered_at, questions.rowid LIMIT 100"
                ),
                [],
                |row| Ok((row.get("thread")?, question_row(row)?)),
            )
        })
    }

    pub fn workers_question(&self, thread: &str) -> Result<bool, StorageError> {
        self.with("read workers question", |conn| {
            exists(
                conn,
                "SELECT 1 FROM questions JOIN threads ON threads.id = questions.from_thread WHERE threads.parent = ? AND questions.status = 'open' AND questions.coordinator = 1",
                params![thread],
            )
        })
    }

    pub fn waiting_answer(&self, thread: &str) -> Result<bool, StorageError> {
        self.with("read waiting answer", |conn| {
            exists(
                conn,
                concat!(
                    "SELECT 1 FROM questions WHERE from_thread = ? AND status = 'answered' AND delivered_at IS NULL AND ",
                    thread_chain!()
                ),
                params![thread],
            )
        })
    }

    pub fn delivered(&self, id: &str) -> Result<bool, StorageError> {
        self.with("read answer delivered", |conn| {
            exists(
                conn,
                "SELECT 1 FROM questions WHERE id = ? AND delivered_at IS NOT NULL",
                params![id],
            )
        })
    }

    pub fn mark_delivered(&self, id: &str) -> Result<(), StorageError> {
        self.with("mark answer delivered", |conn| {
            execute(
                conn,
                "UPDATE questions SET delivered_at = ? WHERE id = ? AND delivered_at IS NULL",
                params![now(), id],
            )?;
            Ok(())
        })
    }

    pub fn latest_question(
        &self,
        from: &QuestionFrom,
        chain: &str,
    ) -> Result<Option<QuestionRecord>, StorageError> {
        self.with("read latest question", |conn| match from {
            QuestionFrom::Agent(agent) => query_one(
                conn,
                "SELECT * FROM questions WHERE from_agent = ? AND chain = ? ORDER BY created_at DESC, rowid DESC LIMIT 1",
                params![agent, chain],
                question_row,
            ),
            QuestionFrom::Thread(thread) => query_one(
                conn,
                "SELECT * FROM questions WHERE from_thread = ? AND chain = ? ORDER BY created_at DESC, rowid DESC LIMIT 1",
                params![thread, chain],
                question_row,
            ),
        })
    }

    pub fn pane_questions(&self, created_before: &str) -> Result<Vec<PaneQuestion>, StorageError> {
        self.with("read pane questions", |conn| {
            query_all(
                conn,
                "SELECT q.* FROM questions q JOIN sessions s ON s.id = q.session_id WHERE q.status = 'open' AND s.kind = 'pane' AND q.created_at <= ? ORDER BY q.created_at, q.rowid",
                params![created_before],
                |row| {
                    Ok(PaneQuestion {
                        question: question_row(row)?,
                        session_id: row.get("session_id")?,
                    })
                },
            )
        })
    }

    pub fn sessionless_questions(
        &self,
        created_before: &str,
    ) -> Result<Vec<QuestionRecord>, StorageError> {
        self.with("read session-less questions", |conn| {
            query_all(
                conn,
                "SELECT * FROM questions WHERE status = 'open' AND session_id IS NULL AND created_at <= ? ORDER BY created_at, rowid",
                params![created_before],
                question_row,
            )
        })
    }
}
