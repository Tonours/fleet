//! The ticket's ordinary approval and an owner-reviewed mission plan
//! are independent. In particular owner and PR starts still need the latter.
use super::*;
use crate::config::schema::LinearMode;
use crate::storage::db::{MissionBinding, TicketState};

pub(super) const MISSION_HELD: &str = "mission paused or waiting for approval";
pub(super) const SUPERSEDED: &str = "mission start superseded or outside the approved plan";

impl Threads {
    pub(crate) fn review_project(&self, t: &crate::storage::db::TicketRecord, repo: &str) -> bool {
        self.projects.get(&t.project).is_some_and(|p| {
            p.repos.iter().any(|r| r == repo)
                && p.linear
                    .as_ref()
                    .is_some_and(|l| l.team == t.team && l.mode == LinearMode::Live)
        })
    }
    pub(crate) fn mission_held(&self, id: &str) -> Result<bool, StorageError> {
        if self.storage.mission_holds_thread(id)? {
            return Ok(true);
        }
        let Some(link) = self.storage.mission_binding(id)? else {
            return Ok(false);
        };
        let Some(t) = self.storage.ticket(&link.issue)? else {
            return Ok(true);
        };
        let Some(plan) = self.storage.mission_plan(&t.id)? else {
            return Ok(true);
        };
        if t.state == TicketState::Done {
            return Ok(!self.review_project(&t, &plan.repo));
        }
        let mut current = t.clone();
        if current.state == TicketState::Started {
            current.starts -= 1;
        }
        Ok(!super::super::linear::desktop::context(
            &self.storage,
            &current,
            plan.destination.as_deref(),
        )?
        .is_some_and(|(key, _)| key == plan.context)
            || !self.review_project(&t, &plan.repo))
    }

    /// Resolve the stored parent before any name matching. A version
    /// embedded in a task cannot authorize the caller or pick its role.
    pub(super) fn mission_start(
        &self,
        thread: &crate::storage::db::NewThread,
        branch: Option<&str>,
        pr: bool,
        check: bool,
    ) -> CallResult<Option<MissionBinding>> {
        if thread.kind == Some(ThreadKind::Discussion) {
            return Ok(None);
        }
        let db = &self.storage;
        let parent = thread
            .parent
            .as_deref()
            .map(|id| db.mission_binding(id))
            .transpose()?
            .flatten();
        let marker = thread.task.lines().next().unwrap_or("");
        let mut issue = parent.as_ref().map(|p| p.issue.clone());
        if let Some(id) = marker
            .strip_prefix("Fleet-plan ")
            .and_then(|s| s.split_once(' '))
            .map(|p| p.0)
        {
            if issue.as_deref().is_some_and(|i| i != id) {
                return Err(CallError::refused(SUPERSEDED));
            }
            issue = Some(id.into());
        }
        for name in [Some(thread.slug.as_str()), branch].into_iter().flatten() {
            if let Some(ticket) = ticket_of(name)
                && let Some(id) = db.managed_identifier(&ticket)?
            {
                if issue.as_ref().is_some_and(|i| *i != id) {
                    return Err(CallError::refused(SUPERSEDED));
                }
                issue = Some(id);
            }
        }
        let Some(issue) = issue else { return Ok(None) };
        let stale = || CallError::refused(SUPERSEDED);
        let held = || CallError::refused(MISSION_HELD);
        let m = db.mission(&issue)?.ok_or_else(stale)?;
        let mut t = db.ticket(&issue)?.ok_or_else(stale)?;
        if m.abandoned || !m.managed {
            return Err(stale());
        }
        let Some(p) = db.mission_plan(&issue)? else {
            return Err(held());
        };
        if pr
            && matches!(
                t.state,
                TicketState::Done
                    | TicketState::Stopped
                    | TicketState::Failed
                    | TicketState::Skipped
            )
        {
            let approved = thread.project == t.project
                && db.approved_branch(&issue, thread.repo.as_deref(), branch)?;
            return if approved { Ok(None) } else { Err(stale()) };
        }
        if m.paused && pr {
            return Err(held());
        }
        let grant = p.marker();
        if (!pr && grant != marker) || p.state != "approved" {
            return Err(stale());
        }
        let role = if pr {
            if t.state != TicketState::Started
                || thread.project != t.project
                || thread.repo.as_ref() != Some(&p.repo)
                || branch != Some(&p.branch)
                || thread.parent.is_some()
            {
                return Err(stale());
            }
            "implementation"
        } else if let Some(parent) = parent {
            if parent.grant != marker
                || parent.role != "coordinator"
                || thread.project != t.project
                || !matches!(t.state, TicketState::Started | TicketState::Starting)
                || thread.repo.as_ref() != Some(&p.repo)
            {
                return Err(stale());
            }
            if branch == Some(&p.branch) {
                "implementation"
            } else if branch == Some(&p.verification_branch()) {
                "verification"
            } else {
                return Err(stale());
            }
        } else {
            if t.state != TicketState::Starting
                || self.intake.as_deref() != Some(&thread.project)
                || thread.slug != t.identifier.to_ascii_lowercase()
                || thread.parent.is_some()
            {
                return Err(stale());
            }
            if let Some(agent) = &p.destination {
                let s = db.session(&thread.created_by)?.ok_or_else(stale)?;
                if s.agent.as_ref() != Some(agent)
                    || t.tick.is_none()
                    || s.chain != t.tick
                    || branch != Some(&p.branch)
                    || thread.repo.as_ref() != Some(&p.repo)
                {
                    return Err(stale());
                }
                "implementation"
            } else {
                if thread.created_by != "owner" || branch.is_some() || thread.repo.is_some() {
                    return Err(stale());
                }
                "coordinator"
            }
        };
        if !self.projects.get(&t.project).is_some_and(|project| {
            project.repos.contains(&p.repo)
                && project
                    .linear
                    .as_ref()
                    .is_some_and(|l| l.team == t.team && l.mode == LinearMode::Live)
        }) {
            return Err(held());
        }
        if t.state == TicketState::Started {
            t.starts -= 1;
        }
        if !super::super::linear::desktop::context(db, &t, p.destination.as_deref())?
            .is_some_and(|(key, _)| key == p.context)
        {
            return Err(stale());
        }
        if !check && m.paused {
            return Err(held());
        }
        for b in db.mission_threads(&issue)? {
            if b.grant == grant
                && b.role == role
                && db.thread(&b.thread)?.is_some_and(|th| {
                    !matches!(th.state, ThreadState::Failed | ThreadState::Resolved)
                })
            {
                return Err(stale());
            }
        }
        Ok(Some(MissionBinding {
            issue,
            thread: thread.id.clone(),
            grant,
            role: role.into(),
        }))
    }
}
