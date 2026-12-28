//! Relations used for one board render. Keep these maps local to the read.
use super::*;
use std::rc::Rc;

pub(crate) struct ThreadLinks {
    open_parents: HashSet<String>,
    tickets: BTreeMap<String, TicketRecord>,
}

impl ThreadLinks {
    pub fn parent<'a>(&self, thread: &'a ThreadRecord) -> Option<&'a str> {
        thread.parent.as_deref().filter(|id| {
            matches!(thread.state, ThreadState::Resolved | ThreadState::Failed)
                || self.open_parents.contains(*id)
        })
    }

    pub fn ticket(&self, thread: &ThreadRecord) -> Option<&TicketRecord> {
        self.tickets
            .get(&thread.id)
            .or_else(|| self.tickets.get(self.parent(thread)?))
    }
}

struct CiRead {
    pr: String,
    head: String,
    at: String,
    running: bool,
}

pub(crate) struct BoardRows {
    ci: BTreeMap<String, CiRead>,
    pub links: Rc<ThreadLinks>,
    pub sessions: BTreeMap<String, SessionRecord>,
    pub steps: BTreeMap<String, Vec<ThreadStep>>,
    pub incidents: BTreeMap<String, Vec<CiIncident>>,
    pub wakes: BTreeMap<String, WakeRecord>,
    pub questions: BTreeMap<String, QuestionRecord>,
    pub titles: BTreeMap<String, String>,
}

impl BoardRows {
    pub fn allows_pending(&self, thread: &str, pr: &str, head: &str, at: &str) -> bool {
        self.ci.get(thread).is_none_or(|r| {
            r.at.as_str() < at || (r.running && r.pr.eq_ignore_ascii_case(pr) && r.head == head)
        })
    }

    pub fn session(&self, thread: &ThreadRecord) -> Option<&SessionRecord> {
        self.sessions
            .get(thread.session_id.as_deref()?)
            .filter(|s| s.ended_at.is_none())
    }
}

impl Storage {
    pub(crate) fn threads_by_id(
        &self,
        ids: &[&str],
    ) -> Result<BTreeMap<String, ThreadRecord>, StorageError> {
        self.with("read linked threads", |c| {
            Ok(query_all(
                c,
                "SELECT * FROM threads WHERE id IN (SELECT value FROM json_each(?))",
                [json_text(ids)?],
                thread_row,
            )?
            .into_iter()
            .map(|t| (t.id.clone(), t))
            .collect())
        })
    }

    pub(crate) fn tickets_by_id(
        &self,
        ids: &[&str],
    ) -> Result<BTreeMap<String, TicketRecord>, StorageError> {
        self.with("read mission tickets", |c| {
            Ok(query_all(
                c,
                "SELECT * FROM tickets WHERE id IN (SELECT value FROM json_each(?))",
                [json_text(ids)?],
                ticket_row,
            )?
            .into_iter()
            .map(|t| (t.id.clone(), t))
            .collect())
        })
    }

    pub(crate) fn thread_links<'a>(
        &self,
        threads: impl Iterator<Item = &'a ThreadRecord>,
    ) -> Result<ThreadLinks, StorageError> {
        let ids: HashSet<_> = threads
            .flat_map(|t| std::iter::once(&t.id).chain(t.parent.iter()))
            .collect();
        self.with("read thread links", |c| {
            let ids = json_text(&ids)?;
            let open_parents = query_all(c,"SELECT id FROM threads WHERE id IN (SELECT value FROM json_each(?)) AND state NOT IN ('failed','resolved')",
                [&ids],|r|r.get(0))?.into_iter().collect();
            let tickets = query_all(c,"SELECT * FROM tickets WHERE rowid IN (
                SELECT (SELECT rowid FROM tickets WHERE thread=k.value ORDER BY updated_at DESC,rowid DESC LIMIT 1)
                FROM json_each(?) k)",[&ids],|r|Ok((r.get("thread")?, ticket_row(r)?)))?.into_iter().collect();
            Ok(ThreadLinks {open_parents,tickets})
        })
    }

    /// The title of the PR of each thread. No event tells that a title changed: while GitHub lists the PR as
    /// the owner's, the last poll has it. The case is ignored there alone: a thread that starts on a PR has the
    /// address of its checkout, until GitHub is read for it. Else the newest event that names this PR has it: a
    /// thread can have events of another kind or of another PR. The end of a PR has its last title and names no
    /// thread: its subject is `owner/repo#7`. A PR that Fleet found already open, then merged without any event,
    /// was told to nobody: it has no title here, and Desktop writes « PR 7 », as docs/desktop.md says of a name
    /// without a title.
    pub(crate) fn pull_titles(
        &self,
        threads: &[&str],
    ) -> Result<BTreeMap<String, String>, StorageError> {
        self.with("read PR titles", |c| {
            Ok(query_all(
                c,
                "SELECT t.id,coalesce(
                    (SELECT title FROM owner_prs WHERE number=t.pr_number AND url=t.pr_url COLLATE NOCASE),
                    (SELECT json_extract(body,'$.title') FROM owner_events WHERE (thread=t.id OR kind='ended'
                        AND subject=replace(replace(t.pr_url,'https://github.com/',''),'/pull/','#'))
                     AND json_extract(body,'$.number')=t.pr_number AND json_extract(body,'$.title')<>''
                     ORDER BY created_at DESC,rowid DESC LIMIT 1))
                 FROM threads t WHERE t.id IN (SELECT value FROM json_each(?))",
                [json_text(threads)?],
                |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?)),
            )?
            .into_iter()
            .filter_map(|(id, title)| Some((id, title?)))
            .collect())
        })
    }

    pub(crate) fn board_rows(&self, threads: &[&ThreadRecord]) -> Result<BoardRows, StorageError> {
        let links = Rc::new(self.thread_links(threads.iter().copied())?);
        let titles =
            self.pull_titles(&threads.iter().map(|t| t.id.as_str()).collect::<Vec<_>>())?;
        let ids: HashSet<_> = threads.iter().map(|t| &t.id).collect();
        let session_ids: HashSet<_> = threads
            .iter()
            .flat_map(|t| t.session_id.iter().chain(std::iter::once(&t.created_by)))
            .collect();
        self.with("read board relations", |c| {
            let ids = json_text(&ids)?;
            let sessions = query_all(c,"SELECT * FROM sessions WHERE id IN (SELECT value FROM json_each(?))",
                [json_text(&session_ids)?],session_row)?.into_iter().map(|s|(s.id.clone(),s)).collect();
            let mut steps = BTreeMap::<String,Vec<ThreadStep>>::new();
            for (id,step) in query_all(c,"SELECT * FROM thread_steps WHERE thread IN (SELECT value FROM json_each(?)) ORDER BY thread,seq",
                [&ids],|r|Ok((r.get("thread")?,thread_steps::step_row(r)?)))? {
                steps.entry(id).or_default().push(step);
            }
            let wakes = query_all(c,"SELECT * FROM wakes WHERE id IN (
                SELECT (SELECT id FROM wakes WHERE thread=k.value AND started_at IS NULL ORDER BY id LIMIT 1) FROM json_each(?) k)",
                [&ids],wake_row)?.into_iter().map(|w|(w.thread.clone(),w)).collect();
            let questions = query_all(c,concat!("SELECT * FROM questions WHERE rowid IN (
                SELECT (SELECT rowid FROM questions WHERE from_thread=k.value AND status='open' AND ",thread_chain!(),
                " ORDER BY (escalated_at IS NOT NULL) DESC, coordinator DESC, created_at, rowid LIMIT 1) FROM json_each(?) k)"),
                [&ids],|r|Ok((r.get("from_thread")?,question_row(r)?)))?.into_iter().collect();
            let ci=query_all(c,"SELECT thread,pr,head,read_at,unobserved<>1 AND checks='running' FROM ci_reads WHERE thread IN (SELECT value FROM json_each(?))",
            [&ids],|r|Ok((r.get(0)?,CiRead{pr:r.get(1)?,head:r.get(2)?,at:r.get(3)?,running:r.get(4)?})))?.into_iter().collect();
            let incidents = ci_recovery::incident_rows(c,&ids)?;
            Ok(BoardRows {ci,links,sessions,steps,incidents,wakes,questions,titles})
        })
    }

    /// The active group of each question. Images stay in SQLite: the caller
    /// gets the member ids, their digests and the registration digest.
    pub(crate) fn memberships(
        &self,
        ids: &[&str],
    ) -> Result<BTreeMap<String, Grouping>, StorageError> {
        self.with("read decision memberships", |c| {
            Ok(query_all(
                c,
                "SELECT m.question,g.id,g.root,g.digest,json_extract(g.definition,'$.title') AS title,
                    (SELECT json_group_array(json_array(
                        json_extract(g.definition,'$.members['||e.key||'].id'),
                        json_extract(g.definition,'$.members['||e.key||'].seen')))
                     FROM json_each(g.definition,'$.members') e) AS members
                 FROM decision_members m JOIN decision_groups g ON g.id=m.decision
                 WHERE g.active=1 AND m.rowid IN (SELECT (SELECT rowid FROM decision_members
                    WHERE question=k.value ORDER BY rowid DESC LIMIT 1) FROM json_each(?) k)",
                [json_text(ids)?],
                |r| {
                    Ok((
                        r.get("question")?,
                        Grouping {
                            id: r.get("id")?,
                            root: r.get("root")?,
                            digest: r.get("digest")?,
                            title: r.get("title")?,
                            members: json_column(r, "members")?,
                        },
                    ))
                },
            )?
            .into_iter()
            .collect())
        })
    }

    pub(crate) fn open_questions_by_thread(
        &self,
        ids: &[&str],
    ) -> Result<BTreeMap<String, String>, StorageError> {
        self.with("read linked questions", |c| {
            Ok(query_all(
                c,
                concat!(
                    "SELECT from_thread,id FROM questions WHERE rowid IN (
             SELECT (SELECT rowid FROM questions WHERE from_thread=k.value AND status='open' AND ",
                    thread_chain!(),
                    " ORDER BY coordinator DESC,created_at,rowid LIMIT 1) FROM json_each(?) k)"
                ),
                [json_text(ids)?],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?
            .into_iter()
            .collect())
        })
    }

    pub(crate) fn recent_shot_count(&self, since: &str) -> Result<i64, StorageError> {
        self.with("count recent one-shots", |c| Ok(query_value(c,
            "SELECT count(*) FROM sessions WHERE kind='one-shot' AND (ended_at IS NULL OR ended_at>?)",[since])?.unwrap_or_default()))
    }
}

/// An active group without its images.
pub(crate) struct Grouping {
    pub id: String,
    pub root: String,
    /// Digest of the immutable registration, images included.
    pub digest: String,
    pub title: String,
    /// Id and registered `seen` digest, in the order of the registration.
    pub members: Vec<(String, String)>,
}

pub(crate) struct QuestionInfo {
    pub label: Option<String>,
    pub actionable: bool,
    pub blocked: Option<String>,
    pub coordinator: Option<String>,
}

impl Storage {
    pub(crate) fn question_info(
        &self,
        ids: &[&str],
    ) -> Result<BTreeMap<String, QuestionInfo>, StorageError> {
        self.with("read question sources", |c| {
            Ok(query_all(
                c,
                "SELECT q.id, t.project || '/' || t.slug,
                    coalesce(q.status='open' AND q.escalated_at IS NOT NULL AND q.plan=0
                       AND q.chain=t.id AND t.state NOT IN ('failed','resolved'),0),
                    CASE WHEN t.state='blocked' THEN t.id END, p.id
             FROM questions q LEFT JOIN threads t ON t.id=q.from_thread
             LEFT JOIN threads p ON p.id=t.parent AND p.state NOT IN ('failed','resolved')
             WHERE q.id IN (SELECT value FROM json_each(?))",
                [json_text(ids)?],
                |r| {
                    Ok((
                        r.get(0)?,
                        QuestionInfo {
                            label: r.get(1)?,
                            actionable: r.get(2)?,
                            blocked: r.get(3)?,
                            coordinator: r.get(4)?,
                        },
                    ))
                },
            )?
            .into_iter()
            .collect())
        })
    }
}

pub(crate) type BranchThreads = BTreeMap<String, Vec<(ThreadRecord, Option<String>)>>;

impl Storage {
    pub(crate) fn branch_threads(&self, branches: &[&str]) -> Result<BranchThreads, StorageError> {
        self.with("read PR owners",|c|{
            let mut owners=BranchThreads::new();
            for (branch,thread,target) in query_all(c,
             "SELECT t.*,p.url AS target_url FROM threads t LEFT JOIN thread_pr_targets p ON p.thread=t.id
              WHERE t.branch IN (SELECT value FROM json_each(?)) AND t.repo IS NOT NULL
              ORDER BY t.created_at DESC,t.rowid DESC",
             [json_text(branches)?],|r|Ok((r.get("branch")?,thread_row(r)?,r.get("target_url")?)))?{
                owners.entry(branch).or_default().push((thread,target));
            }
            Ok(owners)
        })
    }
}
