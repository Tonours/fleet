//! The agent inspector joins a selected topic's thread to its observed events.

use super::frame::Line;
use super::journal::Journal;
use crate::board::model::Snapshot;
use crate::board::render::{clean, clock};
use crate::board::style::{Part, Tone, tone};
use crate::board::topic::{Topic, thread_name};
use crate::storage::db::QuestionFrom;
use crate::time::parse_ms;

#[derive(Debug, Clone)]
pub(super) struct Selection {
    pub topic: String,
    pub member: usize,
    pub members: Vec<String>,
    pub question: Option<String>,
    pub url: Option<String>,
}

/// A topic's display ID becomes the question's ID while it needs an answer.
pub(super) fn topic_key(topic: &Topic) -> &str {
    topic.members.first().map_or(topic.id.as_str(), |member| {
        member.thread.parent.as_deref().unwrap_or(&member.thread.id)
    })
}

impl Selection {
    pub fn for_topic(snapshot: &Snapshot, topic: &Topic, preferred: Option<&str>) -> Option<Self> {
        let members: Vec<_> = topic.members.iter().map(|m| m.thread.id.clone()).collect();
        let member = preferred
            .and_then(|id| members.iter().position(|member| member == id))
            .unwrap_or(0);
        let thread = &topic.members.get(member)?.thread;
        let question = snapshot.needs_you.questions.items.iter().find(|q| {
            q.status == "open" && matches!(&q.from, QuestionFrom::Thread(id) if id == &thread.id)
        });
        Some(Self {
            topic: topic_key(topic).to_string(),
            member,
            members,
            question: question.map(|q| q.id.clone()),
            url: thread.pr.as_ref().and_then(|pr| pr.url.clone()),
        })
    }

    pub fn member_id(&self) -> &str {
        &self.members[self.member]
    }

    pub fn step(&mut self, direction: isize) {
        self.member = self
            .member
            .saturating_add_signed(direction)
            .min(self.members.len() - 1);
    }
}

pub(super) fn lines(
    snapshot: &Snapshot,
    topic: &Topic,
    selection: &Selection,
    journal: Option<&Journal>,
    room: usize,
) -> Vec<Line> {
    let member = &topic.members[selection.member];
    let thread = &member.thread;
    let time = clock(&snapshot.timezone);
    let mut title = vec![tone(Tone::Bold, thread_name(thread))];
    if selection.members.len() > 1 {
        title.push(tone(
            Tone::Dim,
            format!("  {}/{}", selection.member + 1, selection.members.len()),
        ));
    }
    let mut out = vec![Line::Title(title)];
    let body = |text: String| Line::Body(vec![Part::Plain(text)]);
    let actor = if selection.question.is_some() {
        Line::Body(vec![
            tone(Tone::Alert, "Next · You"),
            Part::Plain(" · Answer the question".into()),
        ])
    } else if let Some(actor) = &thread.next_actor {
        body(format!(
            "Next · {} · {}",
            clean(&actor.label),
            clean(&actor.reason)
        ))
    } else {
        body("Next · Unknown · No current routing evidence".into())
    };
    out.push(actor);
    let note_at = thread.note_at.as_deref().and_then(parse_ms);
    let activity = thread.activity.as_ref().map(|activity| {
        let at = activity
            .tool
            .as_ref()
            .and(activity.tool_at.as_deref())
            .and_then(parse_ms)
            .or_else(|| parse_ms(&activity.at));
        (activity, at)
    });
    let observed_at =
        |at: Option<i64>| at.map_or_else(|| "time unknown".into(), |at| time.at_ms(at));
    let latest = match (&thread.note, activity) {
        (Some(note), _) if activity.is_none_or(|(_, at)| at <= note_at) => {
            format!("Agent note · {} · {}", observed_at(note_at), clean(note))
        }
        (_, Some((activity, at))) => {
            let at = observed_at(at);
            match &activity.tool {
                Some(tool) => format!("Last observed tool · {at} · {}", clean(tool)),
                None => format!("Last observed activity · {at}"),
            }
        }
        _ => "Agent activity · No observation yet".into(),
    };
    out.push(body(latest));
    out.push(body(format!(
        "CI · {}   Review · {}",
        thread
            .checks
            .as_deref()
            .map_or_else(|| "unknown".into(), clean),
        thread
            .review
            .as_deref()
            .map_or_else(|| "unknown".into(), clean)
    )));
    // Keep room for the journal heading and one event, or its unavailable row.
    let reserved = if journal.is_some() { 2 } else { 1 };
    if room.saturating_sub(out.len()) > reserved
        && let Some(progress) = &thread.progress
        && !progress.visits.is_empty()
    {
        let visits: Vec<String> = progress.visits.iter().map(|visit| clean(visit)).collect();
        out.push(body(format!("Recorded stages · {}", visits.join(" › "))));
    }
    let event_room = room.saturating_sub(out.len());
    if let Some(journal) = journal {
        out.extend(journal.thread_lines(snapshot, &thread.id, event_room));
    } else if event_room > 0 {
        out.push(body("Recent events · Journal unavailable".into()));
    }
    out
}
