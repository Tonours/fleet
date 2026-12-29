//! Private desktop records. The daemon holds one transaction over each command.
use super::*;
use serde_json::json;

#[derive(Deserialize, Serialize, Clone, PartialEq, Debug)]
pub struct ReadPoint {
    pub epoch: String,
    pub seq: i64,
    pub witness: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ProfileIdentity {
    pub id: String,
    pub provider: String,
    pub model: String,
    pub fingerprint: String,
}

#[derive(Serialize)]
pub struct Turn {
    pub seq: i64,
    pub operation: String,
    pub conversation: String,
    pub previous: i64,
    pub message: String,
    pub recipient: String,
    pub sent: i64,
    pub state: String,
    pub reply: Option<String>,
    pub finished: Option<i64>,
    #[serde(rename = "profileIdentity")]
    pub profile_identity: Option<ProfileIdentity>,
    #[serde(skip)]
    pub(crate) profile_epoch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steps: Option<Value>,
}

fn turn(row: &Row<'_>) -> rusqlite::Result<Turn> {
    let steps_raw: Option<String> = row.get("steps")?;
    let steps = steps_raw.and_then(|s| serde_json::from_str::<Value>(&s).ok());
    let profile_identity = match row.get("profile_id")? {
        Some(id) => Some(ProfileIdentity {
            id,
            provider: row.get("profile_provider")?,
            model: row.get("profile_model")?,
            fingerprint: row.get("profile_fingerprint")?,
        }),
        None => None,
    };
    Ok(Turn {
        seq: row.get("seq")?,
        operation: row.get("operation")?,
        conversation: row.get("conversation")?,
        previous: row.get("previous")?,
        message: row.get("message")?,
        recipient: row.get("recipient")?,
        sent: row.get("sent")?,
        state: row.get("state")?,
        reply: row.get("reply")?,
        finished: row.get("finished")?,
        profile_identity,
        profile_epoch: row.get("profile_epoch")?,
        steps,
    })
}

pub(crate) struct NewTurn<'a> {
    pub operation: &'a str,
    pub conversation: &'a str,
    pub previous: i64,
    pub message: &'a str,
    pub recipient: &'a str,
    pub at: i64,
    pub profile: Option<(&'a str, &'a ProfileIdentity)>,
}

impl Storage {
    pub(crate) fn desktop_alias(&self, alias: &str) -> Result<Option<String>, StorageError> {
        self.with("resolve conversation", |c| {
            query_one(
                c,
                "SELECT conversation FROM desktop_aliases WHERE alias=?",
                [alias],
                |r| r.get(0),
            )
        })
    }

    pub(crate) fn bind_conversation(
        &self,
        id: &str,
        root: Option<&str>,
        key: &str,
        label: &str,
        at: i64,
    ) -> Result<(), StorageError> {
        self.with("bind conversation", |c| {
            execute(c,
                "INSERT INTO desktop_conversations(id,label,root,created) VALUES (?,?,?,?)
                 ON CONFLICT(id) DO UPDATE SET root=excluded.root, label=excluded.label
                 WHERE excluded.root IS NOT NULL AND (
                     desktop_conversations.root IS NULL OR EXISTS (
                        SELECT 1 FROM threads WHERE id=excluded.root AND state NOT IN ('resolved','failed')
                     )
                 )",
                params![id, label, root, at],
            )?;
            for alias in root
                .map(|s| format!("thread:{s}"))
                .iter()
                .map(String::as_str)
                .chain([key])
            {
                execute(c,
                    "INSERT OR IGNORE INTO desktop_aliases VALUES (?,?)",
                    params![alias, id],
                )?;
            }
            Ok(())
        })
    }

    pub(crate) fn conversation(
        &self,
        id: &str,
    ) -> Result<Option<(String, Option<String>)>, StorageError> {
        self.with("find conversation", |c| {
            query_one(
                c,
                "SELECT label, root FROM desktop_conversations WHERE id=?",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
        })
    }

    /// The last turn left out of the Chief's context; 0 keeps every turn.
    pub(crate) fn desktop_fresh(&self, id: &str) -> Result<i64, StorageError> {
        self.with("read conversation start", |c| {
            Ok(query_value(
                c,
                "SELECT fresh FROM desktop_conversations WHERE id=?",
                [id],
            )?
            .unwrap_or(0))
        })
    }

    /// Start the Chief's context after the conversation's latest turn.
    pub(crate) fn start_fresh(&self, id: &str) -> Result<i64, StorageError> {
        self.with("start fresh conversation", |c| {
            execute(
                c,
                "UPDATE desktop_conversations
                 SET fresh=(SELECT coalesce(max(seq),0) FROM desktop_turns WHERE conversation=?1)
                 WHERE id=?1",
                [id],
            )?;
            Ok(query_value(
                c,
                "SELECT fresh FROM desktop_conversations WHERE id=?",
                [id],
            )?
            .unwrap_or(0))
        })
    }

    pub(crate) fn desktop_index(&self, offset: i64) -> Result<Vec<Value>, StorageError> {
        self.with("list conversations", |c| {
            query_all(
                c,
                "SELECT id,label FROM desktop_conversations WHERE id <> 'global'
                 ORDER BY coalesce((SELECT max(sent) FROM desktop_turns WHERE conversation=id),created)
                 DESC,id LIMIT 21 OFFSET ?",
                [offset],
                |r| Ok(json!({"id":r.get::<_,String>(0)?,"label":r.get::<_,String>(1)?})),
            )
        })
    }

    pub(crate) fn desktop_turns(&self, id: &str, before: i64) -> Result<Vec<Turn>, StorageError> {
        self.with("read conversation", |c| {
            query_all(
                c,
                "SELECT * FROM desktop_turns WHERE conversation=? AND seq<? ORDER BY seq DESC LIMIT 21",
                params![id,before],
                turn,
            )
        })
    }

    pub(crate) fn desktop_operation(&self, op: &str) -> Result<Option<Turn>, StorageError> {
        self.with("read desktop operation", |c| {
            query_one(
                c,
                "SELECT * FROM desktop_turns WHERE operation=?",
                [op],
                turn,
            )
        })
    }

    /// When the first turn from `seq` on was sent: a page of older turns ends there.
    pub(crate) fn turn_sent(&self, id: &str, seq: i64) -> Result<Option<i64>, StorageError> {
        self.with("read when a turn was sent", |c| {
            query_value(
                c,
                "SELECT sent FROM desktop_turns WHERE conversation=? AND seq>=? ORDER BY seq LIMIT 1",
                params![id, seq],
            )
        })
    }

    pub(crate) fn start_turn(&self, turn: NewTurn<'_>) -> Result<(), StorageError> {
        let profile = turn.profile.map(|(_, identity)| identity);
        self.with("start desktop turn", |c| {
            execute(
                c,
                "INSERT INTO desktop_turns(
                     operation,conversation,previous,message,recipient,sent,state,
                     profile_id,profile_provider,profile_model,profile_fingerprint,profile_epoch
                 ) VALUES (?,?,?,?,?,?,'pending',?,?,?,?,?)",
                params![
                    turn.operation,
                    turn.conversation,
                    turn.previous,
                    turn.message,
                    turn.recipient,
                    turn.at,
                    profile.map(|p| &p.id),
                    profile.map(|p| &p.provider),
                    profile.map(|p| &p.model),
                    profile.map(|p| &p.fingerprint),
                    turn.profile.map(|(epoch, _)| epoch),
                ],
            )?;
            Ok(())
        })
    }

    pub(crate) fn desktop_operation_session(
        &self,
        op: &str,
    ) -> Result<Option<(String, Option<String>)>, StorageError> {
        self.with("read desktop operation session", |c| {
            query_one(
                c,
                "SELECT state, session FROM desktop_turns WHERE operation=?",
                [op],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
        })
    }

    pub(crate) fn bind_turn_session(&self, op: &str, session: &str) -> Result<(), StorageError> {
        self.with("bind desktop turn session", |c| {
            execute(c,
                "UPDATE desktop_turns SET session=? WHERE operation=? AND state='pending' AND session IS NULL",
                params![session, op],
            )?;
            Ok(())
        })
    }

    pub(crate) fn save_turn_steps(&self, op: &str, steps_json: &str) -> Result<(), StorageError> {
        self.with("save desktop turn steps", |c| {
            execute(
                c,
                "UPDATE desktop_turns SET steps=? WHERE operation=?",
                params![steps_json, op],
            )?;
            Ok(())
        })
    }

    pub(crate) fn end_turn(
        &self,
        op: &str,
        reply: Option<&str>,
        session: Option<&str>,
    ) -> Result<(), StorageError> {
        self.with("record desktop reply", |c| {
            let state = if reply.is_some() {
                "answered"
            } else {
                "failed"
            };
            execute(
                c,
                "UPDATE desktop_turns SET reply=?,session=?,finished=?,state=?
                 WHERE operation=? AND state='pending'",
                params![reply, session, now_ms(), state, op],
            )?;
            Ok(())
        })
    }

    /// The owner stopped this turn. Its reply is what was written until then, and may be empty: an
    /// interrupted turn without a reply was cut by a restart or a pause.
    pub(crate) fn stop_turn(&self, op: &str, written: &str) -> Result<(), StorageError> {
        self.with("stop desktop turn", |c| {
            execute(
                c,
                "UPDATE desktop_turns SET state='interrupted',reply=?,finished=?
                 WHERE operation=? AND state='pending'",
                params![written, now_ms(), op],
            )?;
            Ok(())
        })
    }

    pub(crate) fn recover_turns(&self) -> Result<(), StorageError> {
        self.with("recover desktop operations", |c| {
            execute(
                c,
                "UPDATE desktop_turns SET state='interrupted',finished=? WHERE state='pending'",
                [now_ms()],
            )?;
            Ok(())
        })
    }

    pub(crate) fn read_point(&self, space: &str) -> Result<Option<ReadPoint>, StorageError> {
        self.with("read desktop position", |c| {
            query_one(
                c,
                "SELECT epoch,seq,witness FROM desktop_reads WHERE space=?",
                [space],
                |r| {
                    Ok(ReadPoint {
                        epoch: r.get(0)?,
                        seq: r.get(1)?,
                        witness: r.get(2)?,
                    })
                },
            )
        })
    }

    pub(crate) fn mark_point(
        &self,
        space: &str,
        p: &ReadPoint,
        summary: Option<&str>,
        now: i64,
    ) -> Result<(), StorageError> {
        self.with("save desktop position",|c|{
            execute(c,"INSERT OR REPLACE INTO desktop_reads VALUES (?,?,?,?)",params![space,p.epoch,p.seq,p.witness])?;
            if let Some(text)=summary {
                execute(c,"INSERT INTO desktop_returns(at,summary) VALUES (?,?)",params![now,text])?;
                execute(c,"DELETE FROM desktop_returns WHERE id <= (SELECT max(id) FROM desktop_returns)-50",[])?;
            }
            Ok(())
        })
    }

    pub(crate) fn desktop_returns(&self) -> Result<Vec<Value>, StorageError> {
        self.with("read summaries", |c| {
            query_all(
                c,
                "SELECT at,summary FROM desktop_returns ORDER BY id DESC LIMIT 50",
                [],
                |r| Ok(json!({"at":r.get::<_,i64>(0)?,"text":r.get::<_,String>(1)?})),
            )
        })
    }

    /// Records a confirmed autonomous business transition in `journal`,
    /// deduplicated by `(entity_kind, entity_id, transition)` so retries or
    /// diagnostic-only Q&A never inflate the autonomous return count.
    pub fn record_autonomous(
        &self,
        entity_kind: &str,
        entity_id: &str,
        transition: &str,
        thread: Option<&str>,
        text: &str,
    ) -> Result<(), StorageError> {
        let subject = format!("{entity_kind}:{entity_id}:{transition}");
        let at = crate::time::iso_string(now_ms());
        self.with("record autonomous resolution", |c| {
            let exists: Option<i64> = query_one(
                c,
                "SELECT seq FROM journal WHERE kind='autonomous' AND subject=? ORDER BY seq DESC LIMIT 1",
                [&subject],
                |r| r.get(0),
            )?;
            if exists.is_some() {
                return Ok(());
            }
            execute(c,
                "INSERT INTO journal(at,kind,thread,subject,text) VALUES (?1,'autonomous',?2,?3,?4)",
                params![at, thread, subject, text],
            )?;
            Ok(())
        })
    }

    // Scan the full interval, not just the visible journal page.
    pub(crate) fn changes_since(&self, start: i64, end: i64) -> Result<ReturnCounts, StorageError> {
        self.with("count journal changes", |c| {
            Ok(c.prepare_cached(&format!(
                "SELECT count(*), count(*) FILTER(WHERE kind='question'),
                 count(*) FILTER(WHERE {RETURN_UPDATE}),
                 count(*) FILTER(WHERE kind='autonomous'),
                 count(*) FILTER(WHERE {RETURN_RELAUNCH})
                 FROM journal WHERE seq>? AND seq<=?"
            ))?
            .query_row(params![start, end], |r| {
                Ok(ReturnCounts {
                    total: r.get(0)?,
                    questions: r.get(1)?,
                    updates: r.get(2)?,
                    autonomous: r.get(3)?,
                    relaunches: r.get(4)?,
                })
            })?)
        })
    }

    /// How many proposals the Chief sorted in `(start, end]`, each one once: a
    /// row's subject is `proposal:<id>:<transition>`.
    pub(crate) fn proposals_sorted(&self, start: i64, end: i64) -> Result<i64, StorageError> {
        self.with("count sorted proposals", |c| {
            Ok(c.prepare_cached(
                "SELECT count(DISTINCT rtrim(rtrim(subject,'abcdefghijklmnopqrstuvwxyz'),':'))
                 FROM journal WHERE seq>? AND seq<=? AND kind='autonomous' AND subject GLOB 'proposal:*'",
            )?
            .query_row(params![start, end], |r| r.get(0))?)
        })
    }

    /// The rows the return recap counts in `(start, end]`, one by one from the
    /// oldest, as long as `take` goes on.
    pub(crate) fn return_facts(
        &self,
        start: i64,
        end: i64,
        mut take: impl FnMut(JournalEvent) -> bool,
    ) -> Result<(), StorageError> {
        self.with("read return facts", |c| {
            let mut statement = c.prepare_cached(&format!(
                "SELECT j.seq,j.at,j.kind,j.thread,j.subject,j.text,t.slug,t.project
                 FROM (SELECT * FROM journal WHERE seq>?1 AND seq<=?2
                       AND (kind IN ('question','autonomous') OR {RETURN_UPDATE})) j
                 LEFT JOIN threads t ON t.id=j.thread ORDER BY j.seq"
            ))?;
            let mut rows = statement.query(params![start, end])?;
            while let Some(row) = rows.next()? {
                if !take(journal::event_row(row)?) {
                    break;
                }
            }
            Ok(())
        })
    }

    /// When a journal row was written. None once it is pruned.
    pub(crate) fn journal_time(&self, seq: i64) -> Result<Option<String>, StorageError> {
        self.with("read the time of a journal row", |c| {
            query_value(c, "SELECT at FROM journal WHERE seq=?", [seq])
        })
    }

    /// The position before the first journal row written from `since` on, `end` at most.
    /// The `+` keeps SQLite on the index of the times, not on the whole journal.
    pub(crate) fn journal_start(&self, since: &str, end: i64) -> Result<i64, StorageError> {
        self.with("read the start of a day", |c| {
            let first: Option<Option<i64>> =
                query_value(c, "SELECT min(+seq) FROM journal WHERE at>=?", [since])?;
            Ok(first.flatten().map_or(end, |seq| end.min(seq - 1)))
        })
    }

    /// The threads that hold these PRs, by lowercase address. The last one of an
    /// address has its news: an open one, else the newest.
    pub(crate) fn pr_holders(&self, urls: &[&str]) -> Result<Vec<(String, String)>, StorageError> {
        self.with("read the holders of PRs", |c| {
            query_all(
                c,
                "SELECT lower(pr_url),id FROM threads
                 WHERE lower(pr_url) IN (SELECT value FROM json_each(?))
                 ORDER BY state NOT IN ('resolved', 'failed'),created_at,rowid",
                [json_text(urls)?],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
        })
    }

    /// How many of these threads reviewed a PR for Fleet. A deleted one keeps its record.
    pub(crate) fn reviews_among(&self, ids: &[&str]) -> Result<i64, StorageError> {
        self.with("count the reviews of threads", |c| {
            Ok(query_value(
                c,
                "SELECT count(*) FROM slack_reviews WHERE thread IN (SELECT value FROM json_each(?))",
                [json_text(ids)?],
            )?
            .unwrap_or(0))
        })
    }
}

/// Mission news the recap counts. Rotation, resumption and relaunch wakes are bookkeeping, and
/// the owner knows what they wrote to an agent: `<thread>:asked:<ask>` is the wake of an ask.
const RETURN_UPDATE: &str = "(kind='event' OR (kind='wake' AND
    text NOT GLOB 'dropped *' AND text NOT GLOB 'rotated*' AND
    text NOT GLOB 'resumed*' AND text NOT GLOB 'handover*' AND
    NOT EXISTS (SELECT 1 FROM desktop_agent_messages
                WHERE wake=substr(journal.subject,length(journal.thread)+8))))";

/// An accepted relaunch, matched on the thread column so ids may hold colons.
/// It must agree with `relaunch` in `daemon::conversation::resumption`.
const RETURN_RELAUNCH: &str = "(kind='autonomous' AND thread IS NOT NULL
    AND substr(subject,1,length(thread)+8)='thread:'||thread||':'
    AND (substr(subject,length(thread)+9)='handover'
         OR substr(subject,length(thread)+9) GLOB 'handover:wake:?*'
         OR substr(subject,length(thread)+9) GLOB 'handover:deferred:?*'
         OR substr(subject,length(thread)+9) GLOB 'watchdog-recovery:?*'))";

/// Journal totals over one interval of the return recap.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ReturnCounts {
    pub total: i64,
    pub questions: i64,
    pub updates: i64,
    pub autonomous: i64,
    pub relaunches: i64,
}

impl ReturnCounts {
    /// Rows the recap shows as facts.
    pub(crate) fn eligible(&self) -> i64 {
        self.questions + self.updates + self.autonomous
    }
}

pub(crate) struct MissionAdvice {
    pub mission: String,
    pub root: String,
    pub evidence: String,
    pub proposal: Option<String>,
    pub deliveries: Option<String>,
}

impl Storage {
    pub(crate) fn advice(&self, op: &str) -> Result<Option<MissionAdvice>, StorageError> {
        self.with("read mission advice", |c| {
            query_one(c, "SELECT mission,root,evidence,proposal,deliveries FROM desktop_advice WHERE operation=?", [op], |r| Ok(MissionAdvice {
                mission:r.get(0)?,root:r.get(1)?,evidence:r.get(2)?,proposal:r.get(3)?,deliveries:r.get(4)?
            }))
        })
    }

    pub(crate) fn start_advice(
        &self,
        op: &str,
        mission: &str,
        root: &str,
        evidence: &str,
    ) -> Result<(), StorageError> {
        self.with("bind mission advice", |c| {
            execute(
                c,
                "INSERT INTO desktop_advice(operation,mission,root,evidence) VALUES(?,?,?,?)",
                params![op, mission, root, evidence],
            )?;
            Ok(())
        })
    }

    pub(crate) fn propose(&self, op: &str, proposal: &str) -> Result<(), StorageError> {
        self.with("save coordination proposal", |c| {
            execute(
                c,
                "UPDATE desktop_advice SET proposal=? WHERE operation=? AND proposal IS NULL",
                params![proposal, op],
            )?;
            Ok(())
        })
    }

    pub(crate) fn coordinate(&self, op: &str, deliveries: &str) -> Result<(), StorageError> {
        self.with("record coordination", |c| {
            execute(
                c,
                "UPDATE desktop_advice SET deliveries=? WHERE operation=? AND deliveries IS NULL",
                params![deliveries, op],
            )?;
            Ok(())
        })
    }
}
