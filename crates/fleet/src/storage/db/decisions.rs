//! Durable links between independently owned questions. All writes below run
//! inside the handler's immediate snapshot, including the answer journal.
use super::*;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OptionRender {
    pub key: String,
    pub png: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Member {
    pub id: String,
    pub seen: String,
    pub mode: String,
    pub min: Option<usize>,
    pub max: Option<usize>,
    pub reason: Option<String>,
    pub comparison: Option<String>,
    // Omit absent renders to preserve the digest of existing registrations.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renders: Option<[OptionRender; 2]>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Registration {
    pub request: String,
    pub title: String,
    pub cost: Option<String>,
    pub replaces: Option<String>,
    pub members: Vec<Member>,
}

pub(crate) struct Decision {
    pub id: String,
    pub root: String,
    pub active: bool,
    pub definition: Registration,
}

pub(super) fn group(row: &Row<'_>) -> rusqlite::Result<Decision> {
    Ok(Decision {
        id: row.get("id")?,
        root: row.get("root")?,
        active: row.get("active")?,
        definition: json_column(row, "definition")?,
    })
}

impl Storage {
    pub(crate) fn registration(
        &self,
        actor: &str,
        request: &str,
    ) -> Result<Option<(String, String)>, StorageError> {
        self.with("read group request", |c| {
            query_one(
                c,
                "SELECT id,digest FROM decision_groups WHERE actor=? AND request=?",
                [actor, request],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
        })
    }

    pub(crate) fn insert_group(
        &self,
        g: &Decision,
        actor: &str,
        digest: &str,
        threads: &[String],
    ) -> Result<(), StorageError> {
        self.with("group questions", |c| {
            let d = &g.definition;
            execute(
                c,
                "INSERT INTO decision_groups(id,actor,request,digest,root,replaces,definition)
                 VALUES (?,?,?,?,?,?,?)",
                params![
                    g.id,
                    actor,
                    d.request,
                    digest,
                    g.root,
                    d.replaces,
                    json_text(d)?
                ],
            )?;
            for (member, thread) in d.members.iter().zip(threads) {
                execute(
                    c,
                    "INSERT INTO decision_members VALUES(?,?,?)",
                    params![g.id, member.id, thread],
                )?;
            }
            Ok(())
        })
    }

    pub(crate) fn decision(&self, id: &str) -> Result<Option<Decision>, StorageError> {
        self.with("read decision", |c| {
            query_one(c, "SELECT * FROM decision_groups WHERE id=?", [id], group)
        })
    }

    pub(crate) fn successor(&self, id: &str) -> Result<Option<String>, StorageError> {
        self.with("read replacement", |c| {
            query_value(
                c,
                "SELECT id FROM decision_groups WHERE replaces=? AND active=1",
                [id],
            )
        })
    }

    pub(crate) fn membership(&self, question: &str) -> Result<Option<Decision>, StorageError> {
        self.with("read decision membership", |c| {
            query_one(
                c,
                "SELECT g.* FROM decision_members m JOIN decision_groups g ON g.id=m.decision
             WHERE m.question=? ORDER BY m.rowid DESC LIMIT 1",
                [question],
                group,
            )
        })
    }

    pub(crate) fn predecessors(&self, root: &str) -> Result<Vec<Decision>, StorageError> {
        self.with("read interrupted decisions", |c| {
            query_all(
                c,
                "SELECT g.* FROM decision_groups g WHERE root=? AND active=0 AND EXISTS (
                SELECT 1 FROM decision_members m JOIN questions q ON q.id=m.question
                WHERE m.decision=g.id AND q.status='open')
             ORDER BY g.rowid DESC LIMIT 10",
                [root],
                group,
            )
        })
    }
}

impl Storage {
    pub(crate) fn answer_member(
        &self,
        id: &str,
        answer: &QuestionAnswer,
    ) -> Result<bool, StorageError> {
        self.with("apply owner decision", |c| {
            write_answer(c, id, answer, Some("owner"))
        })
    }

    pub(crate) fn record_receipt(
        &self,
        operation: &str,
        digest: &str,
        id: &str,
        answers: &Value,
        at: &str,
    ) -> Result<(), StorageError> {
        self.with("commit owner receipt", |c| {
            execute(
                c,
                "INSERT INTO decision_receipts VALUES(?,?,?,?,?)",
                params![operation, digest, id, json_text(answers)?, at],
            )?;
            Ok(())
        })
    }

    pub(crate) fn enqueue_answers(
        &self,
        operation: &str,
        thread: &str,
        ids: &[String],
        payload: &str,
    ) -> Result<(), StorageError> {
        let representative = &ids[0];
        self.with("queue recipient answers", |c| {
            for id in ids {
                execute(c,
                    "INSERT INTO decision_deliveries(question,representative,operation,thread,payload)
                     VALUES(?,?,?,?,?)",
                    params![id, representative, operation, thread, (id == representative).then_some(payload)],
                )?;
            }
            Ok(())
        })
    }

    pub(crate) fn receipt(&self, op: &str) -> Result<Option<(String, Value)>, StorageError> {
        use serde_json::json;
        self.with("read owner receipt", |c| {
            let Some((digest, id, at)) = query_one(
                c,
                "SELECT digest,decision,committed FROM decision_receipts WHERE operation=?",
                [op],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                },
            )?
            else {
                return Ok(None);
            };
            let recipients = query_all(
                c,
                concat!(
                    "SELECT d.thread, t.slug, ",
                    delivery!("d.delivered"),
                    " FROM decision_deliveries d LEFT JOIN threads t ON t.id=d.thread
                     WHERE d.operation=? AND d.question=d.representative ORDER BY d.thread"
                ),
                [op],
                |r| {
                    Ok(json!({
                        "thread": r.get::<_, String>(0)?,
                        "label": r.get::<_, Option<String>>(1)?,
                        "state": r.get::<_, String>(2)?,
                    }))
                },
            )?;
            let receipt = json!({
                "version": 1, "id": id, "operation": op, "committed": at,
                "state": "committed", "recipients": recipients,
            });
            Ok(Some((digest, receipt)))
        })
    }

    /// What became of the answers to these questions, in the words of a receipt.
    /// One that no thread waits for is left out.
    pub(crate) fn deliveries(
        &self,
        questions: &[&str],
    ) -> Result<BTreeMap<String, String>, StorageError> {
        self.with("read what became of answers", |c| {
            Ok(query_all(
                c,
                concat!(
                    "SELECT questions.id, ",
                    delivery!("questions.delivered_at"),
                    " FROM questions LEFT JOIN threads t ON t.id=questions.from_thread
                     WHERE questions.id IN (SELECT value FROM json_each(?))
                       AND questions.from_thread IS NOT NULL AND ",
                    thread_chain!(questions)
                ),
                [json_text(questions)?],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?
            .into_iter()
            .collect())
        })
    }

    /// The decision that each of these questions was answered with, by the id in its
    /// receipt. An answer given elsewhere than in the app has none and is left out.
    pub(crate) fn answered_with(
        &self,
        questions: &[&str],
    ) -> Result<BTreeMap<String, String>, StorageError> {
        self.with("read what answers were sent with", |c| {
            Ok(query_all(
                c,
                "SELECT d.question, r.decision FROM decision_deliveries d
                 JOIN decision_receipts r ON r.operation=d.operation
                 WHERE d.question IN (SELECT value FROM json_each(?))",
                [json_text(questions)?],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?
            .into_iter()
            .collect())
        })
    }

    pub(crate) fn delivery_payload(&self, id: &str) -> Result<Option<String>, StorageError> {
        self.with("read answer batch", |c| {
            query_value(
                c,
                "SELECT payload FROM decision_deliveries WHERE question=? AND representative=question",
                [id],
            )
        })
    }

    /// The wake budget can omit this answer. Completed wake keys stay unique,
    /// so a second sleep needs a successor even though the question is unchanged.
    pub(crate) fn answer_wake_key(&self, thread: &str, id: &str) -> Result<String, StorageError> {
        self.with("read previous answer wake", |c| {
            let previous: Option<i64> = query_value(
                c,
                "SELECT id FROM wakes WHERE thread=? AND question_id=?
                 AND started_at IS NOT NULL ORDER BY id DESC LIMIT 1",
                [thread, id],
            )?;
            let key = format!("{thread}:question-answered:{id}");
            Ok(match previous {
                None => key,
                Some(n) => format!("{key}:{n}"),
            })
        })
    }
}
