use super::*;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CiIncident {
    pub pr: String,
    pub failed_head: String,
    pub failed_at: String,
    steps: Vec<CiStep>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CiStep {
    kind: String,
    head: String,
    at: String,
}

impl CiIncident {
    pub fn timeline(&self, until: &str) -> String {
        let mut labels = Vec::new();
        let mut delivered = false;
        let mut advanced = false;
        for step in self.steps.iter().filter(|step| step.at.as_str() <= until) {
            let original = self.failed_head == step.head;
            let head = step.head.chars().take(8).collect::<String>();
            let label = match step.kind.as_str() {
                "failure" => format!("CI failed on {head}"),
                "delivered" => {
                    delivered = true;
                    "wake delivered".into()
                }
                "commit" => {
                    advanced = true;
                    format!("new commit {head} observed")
                }
                "running" if original => "CI rerunning on the original commit".into(),
                "passed" if original => {
                    advanced = true;
                    "CI passed on the original commit".into()
                }
                "failed" if original => "CI failed again on the original commit".into(),
                state => format!("CI {state} on {head}"),
            };
            labels.push(format!("{} {label}", step.at));
        }
        if !delivered {
            labels.push("Wake delivery unconfirmed".into());
        } else if !advanced {
            labels.push("Awaiting a new commit".into());
        }
        format!("{} · {}", self.pr, labels.join(" → "))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CiChecks {
    Failed,
    Running,
    Passed,
    Unknown,
}

impl CiChecks {
    fn name(self) -> &'static str {
        match self {
            Self::Failed => "failed",
            Self::Running => "running",
            Self::Passed => "passed",
            Self::Unknown => "unknown",
        }
    }
}

fn push_step(conn: &Connection, incident: i64, kind: &str, head: &str, at: &str) -> Res<()> {
    execute(
        conn,
        "INSERT INTO ci_steps(incident,kind,head,at) VALUES(?,?,?,?)",
        params![incident, kind, head, at],
    )?;
    journal::journal_ci(conn, incident, kind, head)?;
    // Keep the original failure, delivery, first new head and the last 32 changes.
    execute(
        conn,
        "DELETE FROM ci_steps WHERE incident=?1 AND kind NOT IN ('failure','delivered')
        AND id <> COALESCE((SELECT min(id) FROM ci_steps WHERE incident=?1 AND kind='commit'),0)
        AND id < (SELECT id FROM ci_steps WHERE incident=?1 ORDER BY id DESC LIMIT 1 OFFSET 31)",
        params![incident],
    )?;
    Ok(())
}

fn read_incident(conn: &Connection, row: &Row<'_>) -> rusqlite::Result<CiIncident> {
    let id: i64 = row.get("id")?;
    let mut stmt =
        conn.prepare_cached("SELECT kind,head,at FROM ci_steps WHERE incident=? ORDER BY at,id")?;
    let steps = stmt
        .query_map([id], |r| {
            Ok(CiStep {
                kind: r.get(0)?,
                head: r.get(1)?,
                at: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(CiIncident {
        pr: row.get("pr")?,
        failed_head: row.get("failed_head")?,
        failed_at: row.get("failed_at")?,
        steps,
    })
}

struct CiRead {
    pr: String,
    head: String,
    checks: String,
    at: String,
    incident: Option<i64>,
    failed_head: Option<String>,
}

fn ci_read(row: &Row<'_>) -> rusqlite::Result<CiRead> {
    Ok(CiRead {
        pr: row.get(0)?,
        head: row.get(1)?,
        checks: row.get(2)?,
        at: row.get(3)?,
        incident: row.get(4)?,
        failed_head: row.get(5)?,
    })
}

/// What the database keeps of the last PR read of a thread.
pub struct CiSeen {
    pub pr: String,
    pub head: String,
    checks: String,
}

impl CiSeen {
    /// Whether the same result came last. A read without a result keeps the
    /// one before it, so it changes nothing.
    pub fn keeps(&self, checks: CiChecks) -> bool {
        checks == CiChecks::Unknown || self.checks == checks.name()
    }
}

#[derive(Default)]
pub struct CiResults {
    pub terminal: bool,
    pub checks: Vec<(String, Option<i64>)>,
}

impl Storage {
    /// Use the poll start time to fence responses that arrive out of order.
    pub fn observe_ci(
        &self,
        thread: &str,
        pr: &str,
        head: &str,
        checks: CiChecks,
        at: &str,
    ) -> Result<(), StorageError> {
        self.observe_ci_results(thread, pr, head, checks, at, &CiResults::default())
    }

    /// The rollup may be neutral or skipped. Only named successes are results.
    pub fn observe_ci_results(
        &self,
        thread: &str,
        pr: &str,
        head: &str,
        checks: CiChecks,
        at: &str,
        results: &CiResults,
    ) -> Result<(), StorageError> {
        self.with("observe PR checks", |conn| batchable(conn, true, || {
            let previous = query_one(
                conn,
                "SELECT r.pr,r.head,r.checks,r.read_at,r.incident,i.failed_head FROM ci_reads r
                 LEFT JOIN ci_incidents i ON i.id=r.incident WHERE r.thread=?",
                [thread], ci_read,
            )?;
            if previous.as_ref().is_some_and(|read| read.at.as_str() > at) {
                return Ok(());
            }
            if let Some(observed) = crate::time::parse_ms(at) {
                for (label, completed) in &results.checks {
                    if completed.is_some_and(|at| at <= 0 || at > observed) { continue; }
                    if results.terminal && completed.is_none() &&
                        !previous.as_ref().is_some_and(|read|read.pr==pr && read.head==head) { continue; }
                    work_results::record(conn, thread, &work_results::WorkResult {
                        source: "ci".into(), reference: format!("{pr}:{label}"),
                        revision: head.into(), label: label.clone(), completed: *completed, observed,
                    })?;
                }
            }
            let (pr,head,checks) = if results.terminal { ("","",CiChecks::Unknown) } else { (pr,head,checks) };
            let previous = previous.filter(|read| read.pr == pr);
            let mut active = previous.as_ref().and_then(|read| read.incident);
            if let (Some(id), Some(read)) = (active, previous) {
                let changed_head = read.head != head;
                if changed_head {
                    push_step(conn, id, "commit", head, at)?;
                }
                if checks != CiChecks::Unknown && (changed_head || read.checks != checks.name()) {
                    push_step(conn, id, checks.name(), head, at)?;
                }
                let different_failure = checks == CiChecks::Failed && read.failed_head.as_deref() != Some(head);
                if checks == CiChecks::Passed || different_failure {
                    active = None;
                }
            }
            if checks == CiChecks::Failed && active.is_none() {
                execute(conn,"INSERT INTO ci_incidents(thread,pr,failed_head,failed_at) VALUES(?,?,?,?)",params![thread,pr,head,at])?;
                let id = conn.last_insert_rowid();
                push_step(conn,id,"failure",head,at)?;
                active = Some(id);
                execute(conn, "DELETE FROM ci_incidents WHERE thread=?1 AND id NOT IN
                    (SELECT id FROM ci_incidents WHERE thread=?1 ORDER BY id DESC LIMIT 100)",params![thread])?;
            }
            execute(conn, "INSERT INTO ci_reads(thread,pr,head,checks,read_at,incident) VALUES(?,?,?,?,?,?)
                ON CONFLICT(thread) DO UPDATE SET pr=excluded.pr,head=excluded.head,
                checks=CASE WHEN excluded.checks='unknown' AND ci_reads.pr=excluded.pr AND ci_reads.head=excluded.head THEN ci_reads.checks ELSE excluded.checks END,
                unobserved=excluded.checks='unknown',
                read_at=excluded.read_at,incident=excluded.incident",params![thread,pr,head,checks.name(),at,active])?;
            Ok(())
        }))
    }

    /// A later read fences the whole PR answer, including any action it would take.
    pub(crate) fn ci_read_after(&self, thread: &str, at: &str) -> Result<bool, StorageError> {
        self.with("check PR read order", |conn| {
            exists(
                conn,
                "SELECT 1 FROM ci_reads WHERE thread=? AND read_at>?",
                params![thread, at],
            )
        })
    }

    /// The PR, commit and check result of the last read that found one.
    pub fn last_ci_read(&self, thread: &str) -> Result<Option<CiSeen>, StorageError> {
        self.with("read the last PR read", |conn| {
            query_one(
                conn,
                "SELECT pr,head,checks FROM ci_reads WHERE thread=? AND pr<>''",
                [thread],
                |row| {
                    Ok(CiSeen {
                        pr: row.get(0)?,
                        head: row.get(1)?,
                        checks: row.get(2)?,
                    })
                },
            )
        })
    }

    /// An incomplete provider read advances the ordering fence without ending
    /// an incident that the next identified PR read can still resolve.
    pub fn mark_ci_unobserved(&self, thread: &str, at: &str) -> Result<(), StorageError> {
        self.with("mark incomplete PR read", |conn| {
            execute(
                conn,
                "INSERT INTO ci_reads(thread,pr,head,checks,read_at) VALUES(?1,'','','unknown',?2)
                ON CONFLICT(thread) DO UPDATE SET read_at=excluded.read_at,unobserved=1
                WHERE ci_reads.read_at<=excluded.read_at",
                params![thread, at],
            )?;
            Ok(())
        })
    }

    /// A board cache cannot attribute responsibility to CI over newer incompatible evidence.
    pub fn ci_allows_pending(
        &self,
        thread: &str,
        pr: &str,
        head: &str,
        at: &str,
    ) -> Result<bool, StorageError> {
        self.with("check pending CI observation", |conn| {
            Ok(!exists(
                conn,
                "SELECT 1 FROM ci_reads WHERE thread=?1 AND read_at>=?4
                AND (pr<>?2 COLLATE NOCASE OR head<>?3 OR unobserved=1 OR checks<>'running')",
                params![thread, pr, head, at],
            )?)
        })
    }

    pub fn ci_incidents(&self, thread: &str) -> Result<Vec<CiIncident>, StorageError> {
        self.with("read thread CI history", |conn| {
            Ok(incident_rows(conn, &json_text(&[thread])?)?
                .remove(thread)
                .unwrap_or_default())
        })
    }

    pub fn changed_ci(
        &self,
        since: &str,
        until: &str,
        limit: i64,
    ) -> Result<Page<CiIncident>, StorageError> {
        self.with("read CI changes", |conn| {
            let rows = query_all(conn, "WITH changed AS (SELECT incident FROM ci_steps
                WHERE at>?1 AND at<=?2 GROUP BY incident)
                SELECT i.*, count(*) OVER () AS total FROM changed JOIN ci_incidents i ON i.id=changed.incident
                ORDER BY i.failed_at,i.id LIMIT ?3",params![since,until,limit],
                |r| Ok((read_incident(conn,r)?,r.get("total")?)))?;
            let total = rows.first().map_or(0,|(_,n)| *n);
            Ok(Page {total,items:rows.into_iter().map(|(incident,_)|incident).collect()})
        })
    }
}

pub(super) fn incident_rows(
    conn: &Connection,
    ids: &str,
) -> Res<BTreeMap<String, Vec<CiIncident>>> {
    let mut stmt = conn.prepare_cached(
        "WITH recent AS (
                     SELECT i.id, i.thread, i.pr, i.failed_head, i.failed_at
                     FROM json_each(?1) k JOIN ci_incidents i ON i.id IN (
                         SELECT id FROM ci_incidents WHERE thread=k.value ORDER BY id DESC LIMIT 5
                     )
                 )
                 SELECT r.id, r.pr, r.failed_head, r.failed_at, s.kind, s.head, s.at, r.thread
                 FROM recent r
                 LEFT JOIN ci_steps s ON s.incident = r.id
                 ORDER BY r.id DESC, s.at ASC, s.id ASC",
    )?;
    let mut rows = stmt.query([ids])?;
    let mut all = BTreeMap::<String, Vec<(i64, CiIncident)>>::new();
    while let Some(row) = rows.next()? {
        let incidents = all.entry(row.get(7)?).or_default();
        let incident_id: i64 = row.get(0)?;
        let incident = match incidents.last_mut() {
            Some((id, incident)) if *id == incident_id => incident,
            _ => {
                incidents.push((
                    incident_id,
                    CiIncident {
                        pr: row.get(1)?,
                        failed_head: row.get(2)?,
                        failed_at: row.get(3)?,
                        steps: Vec::new(),
                    },
                ));
                &mut incidents.last_mut().expect("pushed incident").1
            }
        };
        if let Some(kind) = row.get::<_, Option<String>>(4)? {
            incident.steps.push(CiStep {
                kind,
                head: row.get(5)?,
                at: row.get(6)?,
            });
        }
    }
    Ok(all
        .into_iter()
        .map(|(id, rows)| (id, rows.into_iter().map(|(_, incident)| incident).collect()))
        .collect())
}
