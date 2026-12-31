//! Follow-up is a projection of the original PR event, its tick and current
//! work. Nothing is admitted when a tick ends or when a board reads it.
use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkout {
    pub project: String,
    pub dir: String,
    pub upstream: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Followup {
    InTick,
    Handled,
    Queued,
    Unknown,
    Missing,
    /// A thread started for another task holds this PR's branch.
    Busy,
}

impl Followup {
    pub fn fact(self) -> &'static str {
        match self {
            Self::InTick => "specialist tick unfinished",
            Self::Handled => "follow-up already handled or claimed",
            Self::Queued => "follow-up start queued",
            Self::Unknown => "follow-up target unknown",
            Self::Missing => "no follow-up observed",
            Self::Busy => {
                "a thread started for another task holds this PR's branch; the conflict stays open"
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecialistStart {
    event: String,
    tick: Option<String>,
    agent: String,
    claim: Option<String>,
    pub repo: String,
    pub number: i64,
    pub branch: String,
    pub head: String,
    pub kind: EventKind,
    checkouts: Vec<Checkout>,
}

pub(crate) struct SpecialistOwner {
    pub tick: Option<String>,
    pub agent: Option<String>,
    active: bool,
}

impl SpecialistOwner {
    pub(crate) fn covered_by_live_sibling(&self) -> bool {
        self.tick.is_none() && self.active
    }
}

pub(super) fn specialist_assignment(
    conn: &Connection,
    event: &str,
) -> Res<Option<SpecialistOwner>> {
    query_one(
        conn,
        "WITH source AS (SELECT * FROM owner_events WHERE id=? AND kind IN ('red','feedback','conflict')),
         candidates AS (
           SELECT tick AS original,tick,1 AS direct,0 AS seq,closed_at FROM source WHERE tick IS NOT NULL
           UNION ALL
           SELECT s.tick,e.tick,0,e.rowid,e.closed_at FROM source s JOIN owner_events e
             ON e.subject=s.subject COLLATE NOCASE AND e.id<>s.id
             AND (e.kind IN ('red','feedback') AND s.kind IN ('red','feedback') OR e.kind='conflict' AND s.kind='conflict')
             AND json_extract(e.body,'$.head')=json_extract(s.body,'$.head')
             AND json_extract(e.body,'$.branch')=json_extract(s.body,'$.branch')
           WHERE e.tick IS NOT NULL
         )
         SELECT c.original,t.agent,(t.id IS NOT NULL AND t.ended_at IS NULL) AS active
         FROM candidates c LEFT JOIN ticks t ON t.id=c.tick AND t.trigger='events'
         WHERE c.direct OR c.closed_at IS NULL OR (t.id IS NOT NULL AND t.ended_at IS NULL)
         ORDER BY c.direct DESC,active DESC,(t.id IS NULL) DESC,c.seq DESC LIMIT 1",
        [event],
        |row| Ok(SpecialistOwner { tick:row.get(0)?, agent:row.get(1)?, active:row.get(2)? }),
    )
}

#[derive(Serialize)]
pub(crate) struct FollowupRead<'a> {
    pub repo: &'a str,
    pub number: i64,
    pub head: &'a str,
    pub branch: &'a str,
    pub red: bool,
    pub conflict: bool,
}

/// For each PR in `?1`, its first open conflict and its first open feedback or red event.
/// The `+` keeps `kind` from choosing the index: without statistics SQLite
/// would read every event of these kinds and compare each with every PR.
#[doc(hidden)]
pub const PR_FOLLOWUPS: &str = "WITH candidates AS (
      SELECT k.key AS idx,e.*,e.rowid AS seq,t.ended_at AS ended,
       EXISTS(SELECT 1 FROM slack_posts p WHERE p.kind='event' AND p.item=e.id AND p.generation='' AND p.closed_at IS NULL) AS posted
      FROM json_each(?1) k JOIN owner_events e ON e.subject=((k.value->>'repo')||'#'||(k.value->>'number')) COLLATE NOCASE
      LEFT JOIN ticks t ON e.tick=t.id AND t.trigger='events'
      WHERE e.closed_at IS NULL AND (+e.kind='feedback' OR (+e.kind='red' AND k.value->>'red') OR (+e.kind='conflict' AND k.value->>'conflict'))
       AND e.body->>'repo'=k.value->>'repo' COLLATE NOCASE AND e.body->>'number'=k.value->>'number'
       AND e.body->>'head'=k.value->>'head' AND e.body->>'branch'=k.value->>'branch'
    ), ranked AS (
     SELECT *,row_number() OVER (PARTITION BY idx,kind='conflict'
     ORDER BY (tick IS NOT NULL) DESC,(ended IS NOT NULL) DESC,posted DESC,created_at DESC,seq DESC) AS priority FROM candidates
    ) SELECT * FROM ranked WHERE priority=1 ORDER BY idx,kind='conflict'";

impl Storage {
    /// An event assignment survives roster changes. Old installations could
    /// prune the tick row and leave only its id on the event.
    pub(crate) fn specialist_pr_owner(
        &self,
        event: &OwnerEvent,
    ) -> Result<Option<SpecialistOwner>, StorageError> {
        let assigned = self.with("read specialist event assignment", |conn| {
            specialist_assignment(conn, &event.id)
        })?;
        Ok(assigned.or_else(|| {
            self.repo_specialist(event.text("repo"))
                .map(|agent| SpecialistOwner {
                    tick: None,
                    agent: Some(agent),
                    active: false,
                })
        }))
    }

    /// Read the live event worker again immediately before admission. A
    /// checkout can share the same origin with another project's clone.
    pub(crate) fn pr_worker_conflict(
        &self,
        dir: &str,
        upstream: Option<&str>,
        branch: &str,
    ) -> Result<Option<String>, StorageError> {
        self.with("check PR worker admission", |conn| {
            let worker=query_one(conn,
                "SELECT t.id,CASE WHEN ?2 IS NULL THEN (t.repo=?1) IS TRUE ELSE (json_extract(e.body,'$.repo')=?2 COLLATE NOCASE) IS TRUE END AS confirmed
                 FROM owner_events e JOIN threads t ON t.id=e.thread
                 WHERE e.kind IN ('red','feedback','conflict') AND json_extract(e.body,'$.branch')=?3
                 AND (t.branch IS NULL OR t.branch=?3) AND t.state IN ('starting','working','blocked','sleeping')
                 AND (?2 IS NULL OR json_extract(e.body,'$.repo') IS NULL OR json_extract(e.body,'$.repo')=?2 COLLATE NOCASE)
                 ORDER BY confirmed DESC LIMIT 1",
                params![dir,upstream,branch], |row| Ok((row.get::<_,String>(0)?,row.get::<_,bool>(1)?)))?;
            Ok(worker.map(|(id,confirmed)| if confirmed { format!("Thread {id} already handles the PR on {branch}.") }
                else {format!("Cannot identify this checkout's origin while a PR worker holds branch {branch}.")}))
        })
    }

    /// Project a single original event on the observed head, even if feedback
    /// and red CI reached the same tick. Only a terminal tick can report it.
    #[allow(clippy::too_many_arguments)]
    pub fn specialist_pr_followup(
        &self,
        repo: &str,
        number: i64,
        head: &str,
        branch: &str,
        red: bool,
        conflict: bool,
        checkouts: &[Checkout],
    ) -> Result<Option<(Followup, bool)>, StorageError> {
        Ok(self.specialist_pr_followups(
            &[FollowupRead {
                repo,
                number,
                head,
                branch,
                red,
                conflict,
            }],
            checkouts,
        )?[0])
    }

    pub(crate) fn specialist_pr_followups(
        &self,
        prs: &[FollowupRead<'_>],
        checkouts: &[Checkout],
    ) -> Result<Vec<Option<(Followup, bool)>>, StorageError> {
        self.with("read specialist PR follow-ups", |conn| {
            // Rank conflicts separately. A handled review must never hide an open conflict.
            let rows = query_all(conn, PR_FOLLOWUPS, [json_text(prs)?], |r| {
                Ok((
                    r.get::<_, u32>("idx")? as usize,
                    event_row(r)?,
                    r.get::<_, bool>("posted")?,
                ))
            })?;
            let mut results = vec![None; prs.len()];
            let rank = |status: Followup| match status {
                Followup::Missing => 0,
                Followup::Unknown => 1,
                Followup::Busy => 2,
                Followup::Queued => 3,
                Followup::InTick => 4,
                Followup::Handled => 5,
            };
            for (idx, event, posted) in rows {
                let Some(owner) = specialist_assignment(conn, &event.id)? else {
                    continue;
                };
                let choice = if let Some(agent) = owner.agent {
                    (
                        SpecialistStart::for_event(
                            &event,
                            owner.tick.as_deref(),
                            &agent,
                            checkouts,
                        )
                        .status_on(conn, false)?,
                        posted,
                    )
                } else {
                    (Followup::Unknown, false)
                };
                if results[idx].is_none_or(|(status, _)| rank(choice.0) < rank(status)) {
                    results[idx] = Some(choice);
                }
            }
            Ok(results)
        })
    }
}

impl SpecialistStart {
    pub fn for_event(
        event: &OwnerEvent,
        tick: Option<&str>,
        agent: &str,
        checkouts: &[Checkout],
    ) -> Self {
        Self {
            event: event.id.clone(),
            tick: tick.map(str::to_owned),
            agent: agent.into(),
            claim: event.acted_at.clone(),
            repo: event.text("repo").to_lowercase(),
            number: event.body["number"].as_i64().unwrap_or_default(),
            branch: event.text("branch").into(),
            head: event.text("head").into(),
            kind: event.kind,
            checkouts: checkouts.to_vec(),
        }
    }

    /// A live thread that was not started for this event. Only a conflict is
    /// left open by it: a red or feedback event counts as handled, as before.
    fn held_by_another_kind(&self) -> Followup {
        if self.kind == EventKind::Conflict {
            Followup::Busy
        } else {
            Followup::Handled
        }
    }

    pub fn status(&self, storage: &Storage, dispatch: bool) -> Result<Followup, StorageError> {
        storage.with("check specialist PR follow-up", |conn| {
            self.status_on(conn, dispatch)
        })
    }

    fn queue_status(&self, conn: &Connection) -> Res<Followup> {
        // Enqueue accepts a branch and a local checkout, never a PR number.
        // Include every waiting item, irrespective of its operator-page position.
        let waiting = query_all(conn, "SELECT q.project,json_extract(q.params,'$.repo'),json_extract(q.params,'$.branch'),s.agent
             FROM queued_starts q LEFT JOIN sessions s ON s.id=q.created_by
             WHERE q.state='queued' AND COALESCE(json_extract(q.params,'$.discussion'),0)=0
             AND (json_extract(q.params,'$.branch') IS NULL OR json_extract(q.params,'$.branch')=?)", [&self.branch],
            |r| Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,Option<String>>(2)?,r.get::<_,Option<String>>(3)?)))?;
        let mut status = Followup::Missing;
        for (project, dir, branch, controller) in waiting {
            let mut candidates = self
                .checkouts
                .iter()
                .filter(|c| c.project == project && dir.as_ref().is_none_or(|dir| dir == &c.dir));
            let first = candidates.next();
            if let Some(repo) = first
                .and_then(|c| c.upstream.as_deref())
                .filter(|_| candidates.next().is_none())
            {
                if repo.eq_ignore_ascii_case(&self.repo) {
                    if branch.is_some() {
                        return Ok(Followup::Queued);
                    }
                    status = Followup::Unknown;
                }
            } else if controller.as_ref() == Some(&self.agent)
                || self.checkouts.iter().any(|c| {
                    c.project == project
                        && c.upstream
                            .as_ref()
                            .is_none_or(|up| up.eq_ignore_ascii_case(&self.repo))
                })
            {
                status = Followup::Unknown;
            }
        }
        Ok(status)
    }

    pub(super) fn status_on(&self, conn: &Connection, dispatch: bool) -> Res<Followup> {
        if review_tracking::owned(conn, &self.repo, self.number)? {
            return Ok(Followup::Handled);
        }
        let url = format!("https://github.com/{}/pull/{}", self.repo, self.number);
        let Some(event) = query_one(
            conn,
            "SELECT e.* FROM owner_events e LEFT JOIN ticks t ON e.tick=t.id AND t.trigger='events'
             WHERE e.id=? AND e.tick IS ? AND (t.id IS NULL OR t.agent=?) AND e.closed_at IS NULL",
            params![self.event, self.tick, self.agent],
            event_row,
        )?
        else {
            return Ok(Followup::Handled);
        };
        if self.branch.is_empty()
            || self.head.is_empty()
            || self.repo.is_empty()
            || self.number <= 0
            || !matches!(
                self.kind,
                EventKind::Red | EventKind::Feedback | EventKind::Conflict
            )
            || !event
                .subject
                .eq_ignore_ascii_case(&format!("{}#{}", self.repo, self.number))
            || event.kind != self.kind
            || !event.text("repo").eq_ignore_ascii_case(&self.repo)
            || event.body["number"].as_i64() != Some(self.number)
            || event.text("head") != self.head
            || event.text("branch") != self.branch
        {
            return Ok(Followup::Unknown);
        }
        if dispatch {
            let current = query_one(
                conn,
                "SELECT * FROM owner_prs WHERE repo=? COLLATE NOCASE AND number=?",
                params![self.repo, self.number],
                owner_pr_row,
            )?;
            if !event.text("url").eq_ignore_ascii_case(&url)
                || !current.as_ref().is_some_and(|pr| {
                    pr.review.as_ref().is_some_and(|r| r.head == self.head)
                        && pr.url.eq_ignore_ascii_case(&url)
                        && (self.kind != EventKind::Red || pr.red.as_ref() == Some(&self.head))
                        && (self.kind != EventKind::Conflict
                            || pr.conflict.as_ref() == Some(&self.head))
                })
            {
                return Ok(Followup::Unknown);
            }
        }
        if event.thread.is_some()
            || if dispatch {
                event.acted_at != self.claim || self.claim.is_none()
            } else {
                event.acted_at.is_some()
            }
        {
            return Ok(Followup::Handled);
        }
        // A tick can still be working after its own event closes, including a red
        // event and feedback taken by different specialists' ticks.
        let same_kind = if self.kind == EventKind::Conflict {
            ("e.kind='conflict'", "kind='conflict'")
        } else {
            ("e.kind IN ('red','feedback')", "kind IN ('red','feedback')")
        };
        let pending=query_one(conn,
            &format!("SELECT t.id IS NULL AS missing FROM owner_events e LEFT JOIN ticks t ON e.tick=t.id AND t.trigger='events'
             WHERE e.subject=? COLLATE NOCASE AND (e.closed_at IS NULL OR t.ended_at IS NULL AND t.id IS NOT NULL) AND {}
             AND e.tick IS NOT NULL AND json_extract(e.body,'$.head')=? AND json_extract(e.body,'$.branch')=?
             AND (t.id IS NULL OR t.outcome IS NULL OR t.ended_at IS NULL)
             ORDER BY missing DESC LIMIT 1", same_kind.0),
            params![event.subject,self.head,self.branch], |r|r.get::<_,bool>(0))?;
        if let Some(missing) = pending {
            return Ok(if missing {
                Followup::Unknown
            } else {
                Followup::InTick
            });
        }
        let claimed: bool = conn.query_row(&format!("SELECT EXISTS(SELECT 1 FROM owner_events WHERE subject=? COLLATE NOCASE AND id<>? AND json_extract(body,'$.head')=? AND json_extract(body,'$.branch')=? AND closed_at IS NULL AND {} AND (acted_at IS NOT NULL OR thread IS NOT NULL))", same_kind.1),
            params![event.subject,self.event,self.head,self.branch], |r| r.get(0))?;
        if claimed {
            return Ok(Followup::Handled);
        }
        let live = query_all(
            conn,
            "SELECT * FROM threads WHERE kind='thread' AND state IN ('starting','working','blocked','sleeping') AND (branch=? OR (branch IS NULL AND state='starting') OR pr_url=? COLLATE NOCASE)",
            params![self.branch, url],
            thread_row,
        )?;
        let mut uncertain = false;
        for worker in live {
            let checkout = self
                .checkouts
                .iter()
                .find(|c| c.project == worker.project && worker.repo.as_ref() == Some(&c.dir));
            let upstream = checkout.and_then(|c| c.upstream.as_deref());
            if worker.pr.as_ref().is_some_and(|pr| {
                pr.number == self.number
                    && pr.url.eq_ignore_ascii_case(&url)
                    && pr.state == PrState::Open
            }) {
                return Ok(self.held_by_another_kind());
            }
            if upstream.is_none() && worker.repo.is_some() {
                uncertain = true;
            }
            if upstream.is_some_and(|up| up.eq_ignore_ascii_case(&self.repo)) {
                // A conflict waits for any worker on its branch, whatever PR it tracks.
                if worker.branch.as_ref() == Some(&self.branch)
                    && (worker.pr.is_none() || self.kind == EventKind::Conflict)
                {
                    return Ok(self.held_by_another_kind());
                }
                uncertain = true;
            }
        }
        let queue = self.queue_status(conn)?;
        if queue != Followup::Missing {
            return Ok(queue);
        }
        if uncertain
            || !self.checkouts.iter().any(|c| {
                c.upstream
                    .as_ref()
                    .is_some_and(|up| up.eq_ignore_ascii_case(&self.repo))
            })
        {
            return Ok(Followup::Unknown);
        }
        Ok(Followup::Missing)
    }

    pub(super) fn bind(&self, conn: &Connection, thread: &str) -> Res<()> {
        let bound = execute(
            conn,
            "UPDATE owner_events SET thread=? WHERE id=? AND tick IS ? AND closed_at IS NULL AND thread IS NULL AND acted_at=?",
            params![thread, self.event, self.tick, self.claim],
        )?;
        if bound != 1 {
            return Err(Failure::Message(
                "The PR event changed during admission.".into(),
            ));
        }
        execute(conn, BUMP_EVENT_POSTS, [&self.event])?;
        Ok(())
    }
}
