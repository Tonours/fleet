use super::keys::{Entry, EntryKind};
use super::model::{
    BoardBlocked, BoardOneShot, BoardPane, BoardThread, Question, Snapshot, ThreadActivity,
    TicketItem,
};
use super::render::{Clock, age, clean, clock, ms_of};
use crate::storage::db::QuestionFrom;

pub const PANES_GROUP: u8 = 7;
pub const LE_CHIEF: &str = "le chief décide";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    Needs,
    Triage,
    Progress,
    Checks,
    Review,
    Done,
    Failed,
}

impl Stage {
    pub fn group(self) -> u8 {
        self as u8
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Needs => "Needs you",
            Self::Triage => "Triage",
            Self::Progress => "In progress",
            Self::Checks => "Checks",
            Self::Review => "In review",
            Self::Done => "Done (24 h)",
            Self::Failed => "Failed / stopped",
        }
    }

    pub const ALL: [Stage; 7] = [
        Self::Needs,
        Self::Triage,
        Self::Progress,
        Self::Checks,
        Self::Review,
        Self::Done,
        Self::Failed,
    ];
}

#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    pub thread: BoardThread,
    pub stage: Stage,
    pub fact: String,
    /// The fact before its activity signals: what family summaries compare.
    pub base: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    pub kind: EntryKind,
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Topic {
    pub stage: Stage,
    pub kind: EntryKind,
    pub id: String,
    pub name: String,
    pub fact: String,
    pub age: Option<String>,
    pub excerpt: Option<String>,
    pub members: Vec<Member>,
    pub panes: Vec<BoardPane>,
    pub decisions: Vec<Decision>,
    pub ticket_state: Option<String>,
}

impl Topic {
    pub fn next_actor(&self, snapshot: &Snapshot) -> super::model::ActorEvidence {
        use super::model::ActorEvidence;
        let unknown = |reason: &str| ActorEvidence {
            actor: "unknown".into(),
            label: "Unknown".into(),
            reason: reason.into(),
            at: None,
        };
        if let Some(question) = snapshot
            .needs_you
            .questions
            .items
            .iter()
            .find(|q| q.status == "open" && self.decisions.iter().any(|d| d.id == q.id))
        {
            return ActorEvidence {
                actor: "owner".into(),
                label: "You".into(),
                reason: format!("Open question {} escalated to you", clean(&question.id)),
                at: question.escalated_at.clone(),
            };
        }
        if matches!(self.kind, EntryKind::Proposal | EntryKind::Unknown) {
            return ActorEvidence {
                actor: "owner".into(),
                label: "You".into(),
                reason: format!("Decision {} awaits you", clean(&self.id)),
                at: None,
            };
        }
        let mut facts = self
            .members
            .iter()
            .filter_map(|m| m.thread.next_actor.as_ref());
        if let Some(owner) = facts.clone().find(|f| f.actor == "owner") {
            return owner.clone();
        }
        let Some(first) = facts.next() else {
            return unknown("No current routing evidence");
        };
        if facts.any(|f| f.actor != first.actor || f.label != first.label) {
            return unknown("Members are waiting on different actors");
        }
        first.clone()
    }

    pub fn entry(&self) -> Entry {
        let session = match (self.kind, self.panes.as_slice()) {
            (EntryKind::Topic, [pane]) => Some(pane.session.clone()),
            _ => None,
        };
        Entry {
            kind: self.kind,
            id: self.id.clone(),
            name: self.name.clone(),
            session,
            group: self.stage.group(),
        }
    }

    pub fn is_work(&self) -> bool {
        !self.members.is_empty() || self.ticket_state.is_some()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Topics {
    pub list: Vec<Topic>,
    pub others: Vec<BoardPane>,
}

pub fn thread_name(thread: &BoardThread) -> String {
    match &thread.ticket {
        Some(ticket) => clean(&format!("{} {}", ticket.identifier, ticket.title)),
        None => clean(&thread.slug),
    }
}

fn ticket_name(ticket: &TicketItem) -> String {
    clean(&format!("{} {}", ticket.identifier, ticket.title))
}

fn numbered(number: Option<i64>, text: &str) -> String {
    match number {
        Some(number) => format!("#{number} · {text}"),
        None => text.to_string(),
    }
}

fn saved(kept: &str) -> String {
    let reason = clean(kept);
    if let Some(reason) = reason.strip_prefix("cleanup failed:") {
        return format!("Cleanup failed: {}", reason.trim());
    }
    let reason = reason.strip_prefix("worktree kept:").unwrap_or(&reason);
    format!("Saved work: {}", reason.trim())
}

/// The fact plus the thread's live signals: `stalled N min · last tool X`
/// (or `last tool X 3m ago`), the wake still waiting to be delivered, and the
/// checks and review state when the fact does not already say them.
fn with_activity(base: &str, thread: &BoardThread, now: i64) -> String {
    let mut out = base.to_string();
    if let Some(activity) = &thread.activity {
        let tool = activity.tool.as_deref().map(clean);
        if activity.stalled {
            out.push_str(&format!(
                " · stalled {} min",
                stalled_minutes(activity, now)
            ));
            if let Some(tool) = &tool {
                out.push_str(&format!(" · last tool {tool}"));
            }
        } else if let Some(tool) = &tool {
            match &activity.tool_at {
                Some(at) => out.push_str(&format!(" · last tool {tool} {} ago", age(now, at))),
                // The entry carries no time of its own: the file's is all there is.
                None => out.push_str(&format!(
                    " · last tool {tool} · active {} ago",
                    age(now, &activity.at)
                )),
            }
        }
    }
    if let Some(wake) = &thread.wake {
        out.push_str(&format!(" · wake pending: {}", clean(wake)));
    }
    if let Some(note) = thread
        .note
        .as_deref()
        .map(clean)
        .filter(|note| !note.is_empty())
    {
        out.push_str(&match &thread.note_at {
            Some(at) => format!(" · note: {note} ({} ago)", age(now, at)),
            None => format!(" · note: {note}"),
        });
    }
    let seen = base.to_lowercase();
    if let Some(checks) = &thread.checks
        && !seen.contains(&format!("checks {checks}"))
    {
        out.push_str(&format!(" · checks {}", clean(checks)));
    }
    if let Some(review) = &thread.review {
        let said = match review.as_str() {
            "awaiting" => "awaiting review",
            "changes-requested" => "changes requested",
            "approved" => "ready to merge",
            other => other,
        };
        if !seen.contains(said) {
            out.push_str(&format!(" · review {}", clean(review)));
        }
    }
    out
}

/// Whole minutes since the last tool call.
pub fn stalled_minutes(activity: &ThreadActivity, now: i64) -> i64 {
    (now - ms_of(&activity.at)).max(0) / 60_000
}

/// `Limited until 15:00`, with the day when the reset is a day or more away.
fn limited(until: &str, clock: &Clock, now: i64) -> String {
    let when = if ms_of(until) - now >= DAY_MS {
        clock.day(until)
    } else {
        clock.at(until)
    };
    format!("Limited until {when}")
}

const DAY_MS: i64 = 24 * 60 * 60_000;

/// The step a thread is at, from its stored columns alone: the migration 69
/// trigger computes the same value in SQL, so any change here changes it too.
pub fn thread_stage(thread: &BoardThread) -> Stage {
    if thread.state == "resolved" {
        return if thread.kept.is_some() {
            Stage::Failed
        } else {
            Stage::Done
        };
    }
    if thread.state == "failed" {
        return Stage::Failed;
    }
    let Some(pr) = thread.pr.as_ref() else {
        return Stage::Progress;
    };
    if matches!(pr.state.as_str(), "MERGED" | "CLOSED") {
        return Stage::Progress;
    }
    match pr.waiting.as_deref() {
        Some("checks running" | "checks failed") => Stage::Checks,
        Some("draft") => Stage::Progress,
        Some("awaiting review" | "changes requested" | "approved, waiting for a merge") => {
            Stage::Review
        }
        _ if thread.pr_ready == Some(true) => Stage::Review,
        _ => Stage::Progress,
    }
}

fn judge(
    thread: &BoardThread,
    pane: Option<&BoardPane>,
    clock: &Clock,
    now: i64,
) -> (Stage, String) {
    (thread_stage(thread), thread_fact(thread, pane, clock, now))
}

fn thread_fact(thread: &BoardThread, pane: Option<&BoardPane>, clock: &Clock, now: i64) -> String {
    let pr = thread.pr.as_ref();
    let number = pr.map(|pr| pr.number);
    let activity = pane.map_or(thread.pane.as_deref(), |pane| Some(pane.state.as_str()));
    if thread.state == "resolved" {
        if let Some(kept) = &thread.kept {
            return saved(kept);
        }
        return match thread.resolution.as_deref() {
            Some("merged") => numbered(number, "Merged"),
            Some("done") if thread.kind == "discussion" => "Report complete".to_string(),
            Some("done") => "Finished".to_string(),
            Some("closed") => numbered(number, "PR closed"),
            _ => "Stopped".to_string(),
        };
    }
    if thread.state == "failed" {
        let why = thread
            .error
            .as_deref()
            .map(clean)
            .filter(|error| !error.is_empty());
        return why.map_or_else(|| "Failed".to_string(), |why| format!("Failed: {why}"));
    }
    if thread.state == "blocked" {
        return LE_CHIEF.to_string();
    }
    match pr {
        Some(pr) if pr.state == "MERGED" => "Finishing after merge".to_string(),
        Some(pr) if pr.state == "CLOSED" => "Finishing after close".to_string(),
        Some(pr) => match pr.waiting.as_deref() {
            Some("checks running") => numbered(number, "Checks running"),
            Some("checks failed") => numbered(number, "Checks failed"),
            Some("draft") => format!("Draft PR #{}", pr.number),
            Some("awaiting review") => numbered(number, "Awaiting review"),
            Some("changes requested") => numbered(number, "Changes requested"),
            Some("approved, waiting for a merge") => numbered(number, "Ready to merge"),
            _ if thread.pr_ready == Some(true) => numbered(number, "Awaiting review"),
            _ => numbered(number, "Status unavailable"),
        },
        None => match thread.state.as_str() {
            _ if thread.blocked.is_some() || activity == Some("blocked") => {
                "Pane blocked".to_string()
            }
            "starting" => "Starting".to_string(),
            "sleeping" => match &thread.limited_until {
                Some(until) => limited(until, clock, now),
                None => "Sleeping".to_string(),
            },
            _ => match activity {
                None if thread.open == Some(true) || (thread.remote && thread.open.is_none()) => {
                    "Working".to_string()
                }
                None | Some("gone" | "unreadable") => "No agent running".to_string(),
                Some("idle" | "done") => match &thread.limited_until {
                    Some(until) => limited(until, clock, now),
                    None => "Idle".to_string(),
                },
                Some(_) => "Working".to_string(),
            },
        },
    }
}

fn summary(chosen: &[&Member]) -> String {
    if let [only] = chosen {
        return only.fact.clone();
    }
    let count = chosen.len();
    let first = chosen
        .first()
        .map(|member| member.base.as_str())
        .unwrap_or("");
    let same = chosen.iter().all(|member| member.base == first);
    let stalled = chosen
        .iter()
        .filter(|member| member.thread.activity.as_ref().is_some_and(|a| a.stalled))
        .count();
    let text = first.split(" · ").last().unwrap_or(first);
    let prs = chosen.iter().all(|member| member.thread.pr.is_some());
    let unit = if prs { "PRs" } else { "threads" };
    if chosen.iter().all(|member| member.stage == Stage::Failed) {
        return format!("{count} threads failed or stopped");
    }
    let head = if same {
        format!("{count} {unit} · {text}")
    } else {
        format!("{count} {unit}")
    };
    if stalled > 0 {
        format!("{head} · {stalled} stalled")
    } else {
        head
    }
}

fn reduce(members: &[Member], root: &str) -> (Stage, String) {
    let children = members
        .iter()
        .any(|member| member.thread.parent.as_deref() == Some(root));
    let pool: Vec<&Member> = members
        .iter()
        .filter(|member| {
            !children
                || member.thread.parent.as_deref() == Some(root)
                || member.thread.pr.is_some()
                || member.thread.state == "resolved"
                || member.thread.state == "failed"
        })
        .collect();
    for stage in [Stage::Failed, Stage::Progress, Stage::Checks, Stage::Review] {
        let chosen: Vec<&Member> = pool.iter().copied().filter(|m| m.stage == stage).collect();
        if !chosen.is_empty() {
            return (stage, summary(&chosen));
        }
    }
    let done: Vec<&Member> = pool.to_vec();
    (Stage::Done, summary(&done))
}

fn ticket_stage(ticket: &TicketItem, asked: bool) -> (Stage, String) {
    match ticket.state.as_str() {
        "waiting" => (Stage::Triage, "Waiting for triage".into()),
        "triaging" => (Stage::Triage, "Triaging".into()),
        "queued" => (Stage::Triage, "Queued".into()),
        "shadowed" => (Stage::Triage, "Preview only".into()),
        "trust" => (Stage::Triage, "Waits for folder trust".into()),
        "asking" if asked => (Stage::Needs, "Answer question".into()),
        "asking" => (Stage::Triage, LE_CHIEF.into()),
        "starting" => (Stage::Progress, "Starting".into()),
        "started" => (Stage::Progress, "Working".into()),
        "stopping" => (Stage::Progress, "Stopping".into()),
        "done" => (Stage::Done, "Done".into()),
        "failed" => (Stage::Failed, "Failed".into()),
        "skipped" => (Stage::Done, "Skipped".into()),
        "stopped" => (Stage::Done, "Stopped".into()),
        _ => (Stage::Failed, "Stopped".into()),
    }
}

/// A one-shot run as a row: `Running 3m`, `Done in 4m`, `Failed (timeout)
/// after 2m`. The request is the excerpt, for local views only.
fn one_shot_topic(shot: &BoardOneShot, now: i64) -> Topic {
    let (stage, fact) = match (&shot.ended_at, shot.outcome.as_deref()) {
        (None, _) => (
            Stage::Progress,
            format!("Running {}", age(now, &shot.started_at)),
        ),
        (Some(ended), Some("ok")) => (
            Stage::Done,
            format!("Done in {}", age(ms_of(ended), &shot.started_at)),
        ),
        // An interrupted ask is delivered again at the next start: not a failure.
        (Some(ended), Some("interrupted")) => (
            Stage::Done,
            format!("Interrupted after {}", age(ms_of(ended), &shot.started_at)),
        ),
        (Some(ended), outcome) => (
            Stage::Failed,
            format!(
                "Failed ({}) after {}",
                clean(outcome.unwrap_or("no outcome")),
                age(ms_of(ended), &shot.started_at)
            ),
        ),
    };
    Topic {
        stage,
        kind: EntryKind::Topic,
        id: format!("oneshot:{}", shot.id),
        name: clean(&format!(
            "{} · {}",
            shot.agent.as_deref().unwrap_or("fleet"),
            shot.kind
        )),
        fact,
        age: None,
        excerpt: shot
            .request
            .as_deref()
            .map(clean)
            .filter(|text| !text.is_empty()),
        members: Vec::new(),
        panes: Vec::new(),
        decisions: Vec::new(),
        ticket_state: None,
    }
}

fn decision_of(question: &Question) -> Decision {
    Decision {
        kind: EntryKind::Question,
        id: question.id.clone(),
        label: clean(&question.text),
    }
}

fn needing(topic: &mut Topic, questions: &[&Question], now: i64) {
    let Some(first) = questions.first() else {
        return;
    };
    topic.stage = Stage::Needs;
    topic.kind = EntryKind::Question;
    topic.id = first.id.clone();
    topic.fact = "Answer question".to_string();
    topic.age = Some(age(now, &first.created_at));
    let advice = first.recommended.as_ref().and_then(|key| {
        first
            .options
            .iter()
            .find(|option| &option.key == key)
            .map(|option| {
                format!(
                    "le chief conseille {} ({}) · ",
                    clean(key),
                    clean(&option.label)
                )
            })
    });
    topic.excerpt = Some(format!(
        "{}{}",
        advice
            .or_else(|| {
                first
                    .recommended_text
                    .as_ref()
                    .map(|text| format!("le chief conseille {} · ", clean(text)))
            })
            .unwrap_or_default(),
        clean(&first.text)
    ));
    topic.decisions = questions.iter().map(|q| decision_of(q)).collect();
}

struct Family<'a> {
    root: String,
    threads: Vec<&'a BoardThread>,
}

fn blocked_standalone<'a>(
    blocked: &'a BoardBlocked,
    attached: &[String],
) -> Option<&'a BoardBlocked> {
    (!attached.contains(&blocked.session)).then_some(blocked)
}

pub fn topics(snapshot: &Snapshot) -> Topics {
    let now = ms_of(&snapshot.at);
    let needs = &snapshot.needs_you;
    let mut threads: Vec<&BoardThread> = Vec::new();
    for thread in snapshot
        .threads
        .items
        .iter()
        .chain(&needs.kept.items)
        .chain(&snapshot.recent.items)
    {
        if !threads.iter().any(|other| other.id == thread.id) {
            threads.push(thread);
        }
    }
    let mut families: Vec<Family<'_>> = Vec::new();
    for thread in &threads {
        let root = thread.parent.clone().unwrap_or_else(|| thread.id.clone());
        match families.iter_mut().find(|family| family.root == root) {
            Some(family) => family.threads.push(thread),
            None => families.push(Family {
                root,
                threads: vec![thread],
            }),
        }
    }
    let tickets = &snapshot.tickets.items;
    let family_of_thread = |id: &str| {
        families
            .iter()
            .position(|family| family.threads.iter().any(|thread| thread.id == id))
    };
    let ticket_family: Vec<Option<usize>> = tickets
        .iter()
        .map(|ticket| ticket.thread.as_deref().and_then(family_of_thread))
        .collect();
    let mut family_questions: Vec<Vec<&Question>> = vec![Vec::new(); families.len()];
    let mut ticket_questions: Vec<Vec<&Question>> = vec![Vec::new(); tickets.len()];
    let mut alone: Vec<&Question> = Vec::new();
    for question in &needs.questions.items {
        let by_thread = match &question.from {
            QuestionFrom::Thread(id) => family_of_thread(id),
            QuestionFrom::Agent(_) => None,
        };
        let by_ticket = tickets
            .iter()
            .position(|ticket| ticket.question.as_deref() == Some(question.id.as_str()));
        match (by_thread, by_ticket) {
            (Some(at), _) => family_questions[at].push(question),
            (None, Some(at)) => match ticket_family[at] {
                Some(family) => family_questions[family].push(question),
                None => ticket_questions[at].push(question),
            },
            (None, None) => alone.push(question),
        }
    }
    let pane_of = |thread: &BoardThread| {
        thread
            .session
            .as_deref()
            .and_then(|session| snapshot.panes.iter().find(|pane| pane.session == session))
    };
    let clock = clock(&snapshot.timezone);
    let mut attached: Vec<String> = Vec::new();
    let mut work: Vec<Topic> = Vec::new();
    for (at, family) in families.iter().enumerate() {
        let members: Vec<Member> = family
            .threads
            .iter()
            .map(|thread| {
                let (stage, fact) = judge(thread, pane_of(thread), &clock, now);
                Member {
                    thread: (*thread).clone(),
                    stage,
                    fact: with_activity(&fact, thread, now),
                    base: fact,
                }
            })
            .collect();
        let panes: Vec<BoardPane> = family
            .threads
            .iter()
            .filter_map(|thread| pane_of(thread).cloned())
            .collect();
        attached.extend(panes.iter().map(|pane| pane.session.clone()));
        let ticket = members
            .iter()
            .find_map(|member| member.thread.ticket.clone())
            .map(|ticket| clean(&format!("{} {}", ticket.identifier, ticket.title)))
            .or_else(|| {
                ticket_family
                    .iter()
                    .position(|found| *found == Some(at))
                    .map(|index| ticket_name(&tickets[index]))
            });
        let root_member = members
            .iter()
            .find(|member| member.thread.id == family.root)
            .or_else(|| members.first());
        let name = ticket
            .or_else(|| root_member.map(|member| thread_name(&member.thread)))
            .unwrap_or_default();
        let (stage, fact) = reduce(&members, &family.root);
        let mut topic = Topic {
            stage,
            kind: EntryKind::Topic,
            id: family.root.clone(),
            name,
            fact,
            age: None,
            excerpt: None,
            members,
            panes,
            decisions: Vec::new(),
            ticket_state: None,
        };
        needing(&mut topic, &family_questions[at], now);
        let dialog = needs.blocked.items.iter().find(|blocked| {
            topic
                .panes
                .iter()
                .any(|pane| pane.session == blocked.session)
        });
        let mut there = topic.members.iter();
        let there = there.find_map(|member| member.thread.blocked.as_deref());
        let dialog = dialog
            .map(|blocked| blocked.since.as_deref())
            .or(there.map(Some));
        if let (true, Some(since)) = (topic.decisions.is_empty(), dialog) {
            topic.age = since.map(|since| age(now, since));
            topic.stage = Stage::Needs;
            topic.fact = "Pane blocked".to_string();
        }
        work.push(topic);
    }
    for (at, ticket) in tickets.iter().enumerate() {
        if ticket_family[at].is_some() {
            continue;
        }
        let (stage, fact) = ticket_stage(ticket, !ticket_questions[at].is_empty());
        let mut topic = Topic {
            stage,
            kind: EntryKind::Topic,
            id: format!("ticket:{}", ticket.id),
            name: ticket_name(ticket),
            fact,
            age: None,
            excerpt: None,
            members: Vec::new(),
            panes: Vec::new(),
            decisions: Vec::new(),
            ticket_state: Some(ticket.state.clone()),
        };
        needing(&mut topic, &ticket_questions[at], now);
        work.push(topic);
    }
    work.extend(
        snapshot
            .one_shots
            .items
            .iter()
            .map(|shot| one_shot_topic(shot, now)),
    );
    let standalone = |stage: Stage, kind: EntryKind, id: &str, name: String, fact: &str| Topic {
        stage,
        kind,
        id: id.to_string(),
        name,
        fact: fact.to_string(),
        age: None,
        excerpt: None,
        members: Vec::new(),
        panes: Vec::new(),
        decisions: Vec::new(),
        ticket_state: None,
    };
    let mut list: Vec<Topic> = Vec::new();
    for proposal in &needs.unknown.items {
        let mut topic = standalone(
            Stage::Needs,
            EntryKind::Unknown,
            &proposal.id,
            clean(&proposal.tool),
            "Check outcome",
        );
        topic.excerpt = Some(clean(&proposal.summary));
        list.push(topic);
    }
    for proposal in &needs.proposals.items {
        let mut topic = standalone(
            Stage::Needs,
            EntryKind::Proposal,
            &proposal.id,
            clean(&proposal.tool),
            "Approve proposal",
        );
        topic.excerpt = Some(clean(&proposal.summary));
        list.push(topic);
    }
    let (mut asked, rest): (Vec<Topic>, Vec<Topic>) = work
        .into_iter()
        .partition(|topic| topic.stage == Stage::Needs);
    for question in alone {
        let mut topic = standalone(
            Stage::Needs,
            EntryKind::Question,
            &question.id,
            clean(super::render::asker_label(question)),
            "Answer question",
        );
        needing(&mut topic, &[question], now);
        topic.name = clean(super::render::asker_label(question));
        asked.push(topic);
    }
    asked.sort_by_key(|topic| topic.age.is_none());
    list.extend(asked);
    for pane in &needs.blocked.items {
        if blocked_standalone(pane, &attached).is_none() {
            continue;
        }
        let mut topic = standalone(
            Stage::Needs,
            EntryKind::Blocked,
            &pane.session,
            clean(&pane.name),
            "Pane blocked",
        );
        topic.age = pane.since.as_deref().map(|since| age(now, since));
        list.push(topic);
    }
    for item in &needs.trust.items {
        let mut topic = standalone(
            Stage::Needs,
            EntryKind::Trust,
            &item.repo,
            clean(&item.project),
            "Trust repository",
        );
        topic.excerpt = Some(clean(&item.repo));
        list.push(topic);
    }
    let mut rest = rest;
    rest.sort_by_key(|topic| topic.stage);
    list.extend(rest);
    let standalone_blocked: Vec<&str> = needs
        .blocked
        .items
        .iter()
        .filter(|pane| !attached.contains(&pane.session))
        .map(|pane| pane.session.as_str())
        .collect();
    let others = snapshot
        .panes
        .iter()
        .filter(|pane| {
            !attached.contains(&pane.session)
                && !standalone_blocked.contains(&pane.session.as_str())
        })
        .cloned()
        .collect();
    Topics { list, others }
}

pub fn topic_of(snapshot: &Snapshot, entry: &Entry) -> Option<Topic> {
    topics(snapshot).list.into_iter().find(|topic| {
        topic.kind == entry.kind && topic.id == entry.id
            || topic.decisions.iter().any(|d| d.id == entry.id)
    })
}

pub fn matches(topic: &Topic, filter: &str) -> bool {
    let wanted = filter.to_lowercase();
    let mut names = vec![topic.name.to_lowercase()];
    for member in &topic.members {
        names.push(member.thread.slug.to_lowercase());
        names.push(member.thread.project.to_lowercase());
        names.push(format!("{}/{}", member.thread.project, member.thread.slug).to_lowercase());
        if let Some(ticket) = &member.thread.ticket {
            names.push(ticket.identifier.to_lowercase());
            names.push(ticket.title.to_lowercase());
        }
    }
    names.iter().any(|name| name.contains(&wanted))
}
