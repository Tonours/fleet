//! Block Kit rendering of the owner's Slack messages: pure functions from the
//! current records to a message body. Untrusted text never goes in `mrkdwn`.

use super::redact::{redact, redact_value};
use crate::board::render::clean;
use crate::daemon::orders::left_to_read;
use crate::daemon::proposals::REJECT_REASONS;
use crate::storage::db::{
    EventKind, OwnerEvent, PrState, ProposalRecord, ProposalStatus, QuestionOption, QuestionRecord,
    QuestionStatus, SlackMode, ThreadRecord, ThreadState, TicketRecord,
};
use serde_json::{Value, json};

/// Characters a `section` text may hold.
pub const SECTION_MAX: usize = 3000;
const REPORT_EXCERPT: usize = 150;
/// Characters a button label may hold.
pub const BUTTON_MAX: usize = 75;
/// Characters of the notification fallback text.
pub const FALLBACK_MAX: usize = 150;
/// Sections a question or a proposal may use before it is cut or too large.
const SECTIONS_MAX: usize = 4;
/// Characters of a question's text shown in Slack. Slack answers
/// `msg_blocks_too_long` once a message holds too much text in total, well
/// below the 50-block and 3000-char limits (reported near 12k characters, not
/// documented), so each field of a question is capped to keep the sum under
/// 10k.
pub const QUESTION_TEXT_MAX: usize = 4000;
/// Characters of a question's escalation or recommended text shown in Slack.
pub const QUESTION_NOTE_MAX: usize = 1000;
/// Characters of one option label shown in the list (the input allows 200).
const OPTION_LABEL_MAX: usize = 200;
/// Buttons an `actions` block may hold.
const ACTIONS_MAX: usize = 25;

const HEADER_MAX: usize = 150;
const HOME_BLOCKS_MAX: usize = 100;
pub const MODAL_ANSWER_MAX: usize = 3000;
pub const REVIEW_ACTION: &str = "review";
pub const WORDS_ACTION: &str = "answer_words";
pub const WORDS_CALLBACK: &str = "answer_words";
pub const WORDS_BLOCK: &str = "answer";
pub const WORDS_INPUT: &str = "text";

/// `text` redacted until another pass changes nothing: a cut can expose a new
/// word boundary, and every section redacts its text once more.
fn settled(text: &str) -> String {
    let mut out = redact(text).into_owned();
    for _ in 0..3 {
        let again = redact(&out);
        if again == out {
            break;
        }
        out = again.into_owned();
    }
    out
}

/// Splits `text` into parts of at most `max` chars, on char boundaries and
/// after a newline when the part holds one.
pub fn split_text(text: &str, max: usize) -> Vec<String> {
    let text = settled(text);
    let mut parts = Vec::new();
    let mut rest = &*text;
    while !rest.is_empty() {
        let mut cut = match rest.char_indices().nth(max) {
            Some((end, _)) => rest[..end].rfind('\n').map_or(end, |newline| newline + 1),
            None => rest.len(),
        };
        // Sections redact their text again: a part must not grow past `max`.
        while cut > 0 && settled(&rest[..cut]).chars().count() > max {
            cut = rest[..cut]
                .char_indices()
                .next_back()
                .map_or(0, |(at, _)| at);
        }
        if cut == 0 {
            cut = rest.chars().next().map_or(0, char::len_utf8);
        }
        parts.push(rest[..cut].to_string());
        rest = &rest[cut..];
    }
    parts
}

/// `text` (already redacted) cut to at most `max` chars, ending in `marker`.
/// The cut backs off until redacting it again changes nothing, so a cut inside
/// a secret's value drops the whole `key=` rather than leaving `key=` and the
/// marker for the next pass to mask.
fn stable_cut(text: &str, max: usize, marker: &str) -> String {
    let room = max.saturating_sub(marker.chars().count());
    let mut end = text
        .char_indices()
        .nth(room)
        .map_or(text.len(), |(at, _)| at);
    loop {
        let cut = format!("{}{marker}", &text[..end]);
        if end == 0 || (cut.chars().count() <= max && redact(&cut) == cut.as_str()) {
            return cut;
        }
        end = text[..end]
            .char_indices()
            .next_back()
            .map_or(0, |(at, _)| at);
    }
}

/// `text` on one line, at most `max` chars, ending in `…` when cut, and
/// unchanged by the redaction a sent text goes through.
pub(super) fn flat(text: &str, max: usize) -> String {
    let line = clean(&settled(text));
    if line.chars().count() <= max {
        return line;
    }
    stable_cut(&line, max, "…")
}

pub(super) fn plain(text: &str) -> Value {
    json!({ "type": "plain_text", "text": redact(text), "emoji": false })
}

fn sections(text: &str) -> Vec<Value> {
    split_text(text, SECTION_MAX)
        .iter()
        .map(|part| json!({ "type": "section", "text": plain(part) }))
        .collect()
}

fn context(text: &str) -> Value {
    json!({ "type": "context", "elements": [plain(text)] })
}

fn header(text: &str) -> Value {
    json!({ "type": "header", "text": plain(&flat(text, HEADER_MAX)) })
}

pub(super) fn text(text: &str) -> Value {
    json!({ "type": "text", "text": redact(text) })
}

pub(super) fn bold(text: &str) -> Value {
    json!({ "type": "text", "text": redact(text), "style": { "bold": true } })
}

pub(super) fn link(url: &str, label: &str, strong: bool) -> Value {
    if !url.starts_with("https://") || url.chars().any(char::is_whitespace) {
        return if strong { bold(label) } else { text(label) };
    }
    let mut link = json!({ "type": "link", "url": url, "text": redact(label) });
    if strong {
        link["style"] = json!({ "bold": true });
    }
    link
}

fn rich(elements: Vec<Value>) -> Value {
    json!({
        "type": "rich_text",
        "elements": [{ "type": "rich_text_section", "elements": elements }],
    })
}

fn labeled(label: &str, value: &str) -> Vec<Value> {
    split_text(value, SECTION_MAX)
        .iter()
        .enumerate()
        .map(|(index, part)| {
            if index == 0 {
                rich(vec![bold(&format!("{label} ")), text(part)])
            } else {
                rich(vec![text(part)])
            }
        })
        .collect()
}

fn list(style: &str, items: Vec<Vec<Value>>) -> Value {
    let elements: Vec<Value> = items
        .into_iter()
        .map(|item| json!({ "type": "rich_text_section", "elements": item }))
        .collect();
    json!({
        "type": "rich_text",
        "elements": [{ "type": "rich_text_list", "style": style, "elements": elements }],
    })
}

fn preformatted(code: &str) -> Vec<Value> {
    split_text(code, SECTION_MAX)
        .iter()
        .map(|part| {
            json!({
                "type": "rich_text",
                "elements": [{ "type": "rich_text_preformatted", "elements": [text(part)] }],
            })
        })
        .collect()
}

fn outcome(outcome: &str) -> Value {
    rich(vec![bold(outcome)])
}

fn button(action_id: &str, label: &str, value: &str) -> Value {
    json!({
        "type": "button",
        "action_id": action_id,
        "text": plain(&flat(label, BUTTON_MAX)),
        "value": value,
    })
}

fn styled(mut button: Value, style: &str) -> Value {
    button["style"] = json!(style);
    button
}

fn actions(buttons: Vec<Value>) -> Vec<Value> {
    buttons
        .chunks(ACTIONS_MAX)
        .map(|chunk| json!({ "type": "actions", "elements": chunk }))
        .collect()
}

fn message(fallback: &str, blocks: Vec<Value>) -> Value {
    json!({ "text": escaped(&flat(fallback, FALLBACK_MAX)), "blocks": blocks })
}

pub(super) fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn option_label<'a>(options: &'a [QuestionOption], key: &'a str) -> &'a str {
    options
        .iter()
        .find(|option| option.key == key)
        .map_or(key, |option| option.label.as_str())
}

/// `text` redacted, and cut to `max` chars ending in `…` when longer, with
/// whether it was cut. Redacting the cut again changes nothing.
fn clipped(text: &str, max: usize) -> (String, bool) {
    let text = settled(text);
    if text.chars().count() <= max {
        return (text, false);
    }
    (stable_cut(&text, max, "…"), true)
}

fn question_body(question: &QuestionRecord) -> Vec<Value> {
    let mut cut = false;
    let mut blocks = vec![header("Question for you")];
    let (body, text_cut) = clipped(&question.text, QUESTION_TEXT_MAX);
    cut |= text_cut;
    blocks.extend(sections(&body));
    if let Some(escalation) = question.escalation.as_deref().filter(|e| !e.is_empty()) {
        let (note, note_cut) = clipped(escalation, QUESTION_NOTE_MAX);
        cut |= note_cut;
        blocks.extend(labeled("Why you:", &note));
    }
    if let Some(key) = &question.recommended {
        let number = question
            .options
            .iter()
            .position(|option| &option.key == key)
            .map_or(String::new(), |index| format!("{}. ", index + 1));
        let (label, label_cut) = clipped(option_label(&question.options, key), OPTION_LABEL_MAX);
        cut |= label_cut;
        blocks.extend(labeled("Recommended:", &format!("{number}{label}")));
    }
    if let Some(advice) = &question.recommended_text {
        let (note, note_cut) = clipped(advice, QUESTION_NOTE_MAX);
        cut |= note_cut;
        blocks.extend(labeled("Recommended:", &note));
    }
    let labels: Vec<String> = question
        .options
        .iter()
        .map(|option| {
            let (label, label_cut) = clipped(&option.label, OPTION_LABEL_MAX);
            cut |= label_cut;
            label
        })
        .filter(|label| !label.is_empty())
        .collect();
    if !labels.is_empty() {
        blocks.push(list(
            "ordered",
            labels.iter().map(|label| vec![text(label)]).collect(),
        ));
    }
    if cut {
        blocks.extend(sections(&format!(
            "Cut here: read the full question with `fleet context --question {}`.",
            question.id
        )));
    }
    blocks
}

fn question_fallback(question: &QuestionRecord) -> String {
    format!(
        "fleet question: {}",
        question.escalation.as_deref().unwrap_or(&question.text)
    )
}

/// An escalated question with one button per option; `rev` is the post's.
pub fn question_message(question: &QuestionRecord, rev: i64) -> Value {
    let mut blocks = question_body(question);
    let mut buttons = question
        .options
        .iter()
        .enumerate()
        .map(|(index, option)| {
            let number = index + 1;
            let answer = button(
                &format!("answer_{number}"),
                &format!("{number} · {}", option.label),
                &format!("answer:{rev}:{number}"),
            );
            if question.recommended.as_ref() == Some(&option.key) {
                styled(answer, "primary")
            } else {
                answer
            }
        })
        .collect::<Vec<_>>();
    buttons.push(button(
        WORDS_ACTION,
        "Answer in my words",
        &format!("words:{rev}"),
    ));
    blocks.extend(actions(buttons));
    blocks.push(context("Reply in this thread to answer in your own words."));
    message(&question_fallback(question), blocks)
}

fn proposal_args(proposal: &ProposalRecord) -> String {
    let mut args = proposal.args.clone();
    redact_value(&mut args);
    serde_json::to_string_pretty(&args).unwrap_or_default()
}

fn proposal_text(proposal: &ProposalRecord) -> String {
    let args = proposal_args(proposal);
    format!(
        "Tool: {}\nSummary: {}\n\n{args}",
        proposal.tool, proposal.summary
    )
}

/// Whether the proposal needs more than Slack may show: it can only be rejected.
pub fn proposal_too_large(proposal: &ProposalRecord) -> bool {
    split_text(&proposal_text(proposal), SECTION_MAX).len() > SECTIONS_MAX
}

fn proposal_body(proposal: &ProposalRecord) -> Vec<Value> {
    let mut blocks = vec![header(&format!("Proposal · {}", proposal.tool))];
    blocks.extend(sections(&proposal.summary));
    if proposal_too_large(proposal) {
        blocks.extend(sections(&format!(
            "Too large for Slack: decide it in `fleet control`, or read it with `fleet context --proposal {0}`, then `fleet approve {0}` or `fleet reject {0} --reason <reason>`.",
            proposal.id
        )));
    } else {
        blocks.extend(preformatted(&proposal_args(proposal)));
    }
    blocks
}

fn proposal_fallback(proposal: &ProposalRecord) -> String {
    format!("fleet proposal: {} · {}", proposal.tool, proposal.summary)
}

/// A pending proposal in `mode`; a proposal too large for Slack never gets an
/// Approve or Confirm button.
pub fn proposal_message(proposal: &ProposalRecord, rev: i64, mode: SlackMode) -> Value {
    let mut blocks = proposal_body(proposal);
    let buttons = match (mode, proposal_too_large(proposal)) {
        (SlackMode::Reasons, _) => {
            let mut buttons: Vec<Value> = REJECT_REASONS
                .iter()
                .map(|reason| {
                    button(
                        &format!("reason_{reason}"),
                        reason,
                        &format!("reason:{rev}:{reason}"),
                    )
                })
                .collect();
            buttons.push(button("cancel", "Cancel", &format!("cancel:{rev}")));
            buttons
        }
        (_, true) => vec![styled(
            button("reject", "Reject", &format!("reject:{rev}")),
            "danger",
        )],
        (SlackMode::Buttons, false) => vec![
            styled(
                button("approve", "Approve", &format!("approve:{rev}")),
                "primary",
            ),
            styled(
                button("reject", "Reject", &format!("reject:{rev}")),
                "danger",
            ),
        ],
        (SlackMode::Confirm, false) => {
            blocks.push(outcome(&format!(
                "Confirm: {} · {}",
                proposal.tool, proposal.summary
            )));
            vec![
                styled(
                    button("confirm", "Confirm", &format!("confirm:{rev}")),
                    "primary",
                ),
                button("cancel", "Cancel", &format!("cancel:{rev}")),
            ]
        }
    };
    blocks.extend(actions(buttons));
    message(&proposal_fallback(proposal), blocks)
}

/// An effect whose outcome is unknown: information only, settled from the CLI.
pub fn unknown_message(proposal: &ProposalRecord) -> Value {
    let mut blocks = vec![header(&format!("Outcome unknown · {}", proposal.tool))];
    blocks.extend(sections(&proposal.summary));
    blocks.push(context(&format!(
        "The outcome of this effect is unknown. Settle it in `fleet control`, or read it with `fleet context --proposal {0}`, then `fleet settle {0} done` or `fleet settle {0} failed`.",
        proposal.id
    )));
    message(
        &format!(
            "fleet effect unknown: {} · {}",
            proposal.tool, proposal.summary
        ),
        blocks,
    )
}

pub struct ReadyCard<'a> {
    pub number: i64,
    pub url: &'a str,
    pub ticket: Option<&'a TicketRecord>,
    pub slug: &'a str,
    pub project: &'a str,
}

/// A ready PR: no buttons.
pub fn ready_message(card: &ReadyCard) -> Value {
    let number = card.number;
    let topic = match card.ticket {
        Some(ticket) => {
            let mut line = vec![link(&ticket.url, &ticket.identifier, true)];
            if !ticket.title.is_empty() {
                line.push(text(&format!(" {}", ticket.title)));
            }
            line
        }
        None => vec![bold(card.slug)],
    };
    let blocks = vec![
        header(&format!("PR #{number} ready")),
        rich(topic),
        rich(vec![link(card.url, &format!("Open PR #{number}"), false)]),
        context(&format!("{} · {}", card.project, card.slug)),
    ];
    let name = card.ticket.map_or(card.slug.to_string(), |ticket| {
        format!("{} {}", ticket.identifier, ticket.title)
    });
    message(&format!("PR #{number} ready · {name}"), blocks)
}

/// The `Review` offer under a DM that holds one PR link. The button value
/// names the owner's message, whose text the click reads back.
pub fn review_offer(repo: &str, number: i64, message_ts: &str) -> Vec<Value> {
    let mut blocks = vec![context(&format!(
        "Review https://github.com/{repo}/pull/{number} ?"
    ))];
    blocks.extend(actions(vec![styled(
        button(
            REVIEW_ACTION,
            "Review",
            &format!("{REVIEW_ACTION}:{message_ts}"),
        ),
        "primary",
    )]));
    blocks
}

pub struct EventCard<'a> {
    pub verify_automation: bool,
    pub event: &'a OwnerEvent,
    pub draft: bool,
    pub thread: Option<&'a ThreadRecord>,
    pub mode: SlackMode,
}

/// The buttons an event can offer: action, label and whether it is primary.
pub fn event_actions(
    event: &OwnerEvent,
    thread: Option<&ThreadRecord>,
) -> Vec<(&'static str, &'static str, bool)> {
    let resolve = ("resolve", "Resolve", false);
    match event.kind {
        EventKind::Ready => vec![("ready", "Mark ready for review", true)],
        EventKind::Feedback => vec![("start", "Handle feedback", true)],
        EventKind::Red => vec![("start", "Fix CI", true)],
        EventKind::Conflict => vec![("start", "Fix conflicts", true)],
        EventKind::Thread if event.text("why") == "order" => Vec::new(),
        EventKind::Thread => vec![("retry", "Relaunch", true), resolve],
        EventKind::Ticket => vec![("retry", "Relaunch", true)],
        EventKind::Pane if thread.is_none() => Vec::new(),
        EventKind::Pane if event.text("why") == "idle" => {
            vec![("handover", "Relaunch", true), resolve]
        }
        EventKind::Pane => vec![resolve],
        EventKind::Budget => vec![("extend", "Extend", true), resolve],
        EventKind::Spend => vec![("dismiss", "Dismiss", false)],
        EventKind::Ended | EventKind::Report | EventKind::Approved => Vec::new(),
    }
}

/// A report's `items` as one rich-text block: a heading and a bullet list of links per
/// section, and the `footer` lines as plain text. Titles are plain text elements, never markup.
fn report_items(items: &[Value]) -> Value {
    let mut elements: Vec<Value> = Vec::new();
    let mut at = 0;
    while at < items.len() {
        let section = items[at]["section"].as_str().unwrap_or_default();
        let end = items[at..]
            .iter()
            .position(|item| item["section"].as_str().unwrap_or_default() != section)
            .map_or(items.len(), |len| at + len);
        let group = &items[at..end];
        if section == "footer" {
            for item in group {
                elements.push(json!({
                    "type": "rich_text_section",
                    "elements": [text(item["label"].as_str().unwrap_or_default())],
                }));
            }
        } else {
            let heading = match section {
                "ready" => "Ready to announce",
                "moved" => "Merged or closed since the last working day",
                "attention" => "Open PRs that need you",
                other => other,
            };
            elements.push(json!({
                "type": "rich_text_section",
                "elements": [bold(heading)],
            }));
            let lines: Vec<Value> = group
                .iter()
                .map(|item| {
                    let label = item["label"].as_str().unwrap_or_default();
                    let mut line = vec![match item["url"].as_str() {
                        Some(url) => link(url, label, false),
                        None => text(label),
                    }];
                    if let Some(note) = item["note"].as_str().filter(|note| !note.is_empty()) {
                        line.push(text(&format!(" · {note}")));
                    }
                    json!({ "type": "rich_text_section", "elements": line })
                })
                .collect();
            elements.push(json!({
                "type": "rich_text_list",
                "style": "bullet",
                "elements": lines,
            }));
        }
        at = end;
    }
    json!({ "type": "rich_text", "elements": elements })
}

fn event_title(event: &OwnerEvent) -> String {
    let body = &event.body;
    let number = body["number"].as_i64().unwrap_or_default();
    match event.kind {
        EventKind::Ready => format!("PR #{number} ready for review{}", left_to_read(event)),
        EventKind::Approved => format!("PR #{number} approved by {}", event.text("reviewer")),
        EventKind::Feedback => format!("Review feedback on PR #{number}"),
        EventKind::Red => format!("CI failed on PR #{number}"),
        EventKind::Conflict => format!("Merge conflict on PR #{number}"),
        EventKind::Ended if body["merged"].as_bool() == Some(true) => {
            format!("PR #{number} merged")
        }
        EventKind::Ended => format!("PR #{number} closed"),
        EventKind::Pane if event.text("why") == "idle" => "Thread idle".to_string(),
        EventKind::Pane => "Pane blocked".to_string(),
        EventKind::Thread if event.text("why") == "order" => "Order waits for you".to_string(),
        EventKind::Thread => "Thread failed".to_string(),
        EventKind::Ticket if body["state"].as_str() == Some("starting") => {
            "Ticket stuck starting".to_string()
        }
        EventKind::Ticket => "Ticket failed".to_string(),
        EventKind::Budget => "Thread over budget".to_string(),
        EventKind::Spend => "Thread over its daily token threshold".to_string(),
        EventKind::Report => format!(
            "Report · {} · {}",
            event.text("agent"),
            event.text("trigger")
        ),
    }
}

fn event_body(event: &OwnerEvent) -> (Vec<Value>, String) {
    let body = &event.body;
    let said = |key: &str| event.text(key).to_string();
    let mut blocks = Vec::new();
    let name = match event.kind {
        EventKind::Ready
        | EventKind::Feedback
        | EventKind::Red
        | EventKind::Conflict
        | EventKind::Ended
        | EventKind::Approved => {
            let label = format!("{}#{}", said("repo"), body["number"]);
            blocks.push(rich(vec![
                link(&said("url"), &label, true),
                text(&format!(" {}", said("title"))),
            ]));
            said("title")
        }
        EventKind::Pane => {
            let mut line = vec![bold(&said("name"))];
            if let Some(thread) = body["thread"].as_str() {
                line.push(text(&format!(" · thread {thread}")));
            }
            blocks.push(rich(line));
            blocks.push(context(if event.text("why") == "idle" {
                "Idle for over 30 min while its thread is working. Check its pane, ask it where it stands, or resolve it."
            } else {
                "Blocked for over 5 min. Answer it in its pane."
            }));
            said("name")
        }
        EventKind::Thread => {
            blocks.push(rich(vec![
                bold(&said("slug")),
                text(&format!(" · {}", said("project"))),
            ]));
            if let Some(error) = body["error"].as_str().filter(|error| !error.is_empty()) {
                let order = event.text("why") == "order";
                blocks.extend(labeled(if order { "Why:" } else { "Error:" }, error));
            }
            said("slug")
        }
        EventKind::Ticket => {
            blocks.push(rich(vec![
                link(&said("url"), &said("identifier"), true),
                text(&format!(" {}", said("title"))),
            ]));
            if let Some(note) = body["note"].as_str().filter(|note| !note.is_empty()) {
                blocks.extend(labeled("Note:", note));
            }
            format!("{} {}", said("identifier"), said("title"))
        }
        EventKind::Budget => {
            blocks.push(rich(vec![
                bold(&said("slug")),
                text(&format!(" · {}", said("project"))),
            ]));
            blocks.push(rich(vec![text(
                "Its panes have run for over 4 h since it started or since its last Extend.",
            )]));
            said("slug")
        }
        EventKind::Spend => {
            blocks.push(rich(vec![
                bold(&said("slug")),
                text(&format!(" · {}", said("project"))),
            ]));
            blocks.push(rich(vec![text(&format!(
                "{} fresh tokens today, threshold {}{}",
                body["tokens"].as_u64().unwrap_or(0),
                body["threshold"].as_u64().unwrap_or(0),
                if body["partial"].as_bool() == Some(true) {
                    " (partial read)"
                } else {
                    ""
                }
            ))]));
            said("slug")
        }
        EventKind::Report => {
            match body["items"].as_array() {
                Some(items) => blocks.push(report_items(items)),
                None => blocks.extend(labeled("Report:", &said("text"))),
            }
            flat(&said("text"), REPORT_EXCERPT)
        }
    };
    if event.kind == EventKind::Approved {
        blocks.push(context(&format!(
            "{} approved commit {}. Checks and merge status are separate.",
            said("reviewer"),
            said("head")
        )));
    }
    if event.kind == EventKind::Feedback {
        let items: Vec<Vec<Value>> = body["items"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|item| {
                let said = |key: &str| item[key].as_str().unwrap_or_default().to_string();
                vec![
                    bold(&said("who")),
                    text(&format!(" ({}): {} ", said("what"), said("text"))),
                    link(&said("url"), "open", false),
                ]
            })
            .collect();
        if !items.is_empty() {
            blocks.push(list("bullet", items));
        }
        if let Some(more) = body["more"].as_u64().filter(|more| *more > 0) {
            blocks.push(context(&format!("{more} more on GitHub.")));
        }
    }
    if event.kind == EventKind::Red {
        let checks = event.checks();
        let failed = if checks.is_empty() {
            "see the PR checks".to_string()
        } else {
            checks.join(", ")
        };
        blocks.extend(labeled("Failed:", &failed));
        blocks.push(context(&format!(
            "Head {}",
            crate::daemon::prs::short_sha(event.text("head"))
        )));
    }
    (blocks, name)
}

pub(super) fn event_line(event: &OwnerEvent) -> String {
    let (_, name) = event_body(event);
    flat(&format!("{} · {name}", event_title(event)), FALLBACK_MAX)
}

pub fn digest_message(lines: &[String], more: usize, total: usize) -> Value {
    let items = lines.iter().map(|line| vec![text(line)]).collect();
    let mut blocks = vec![header("Digest"), list("bullet", items)];
    if more > 0 {
        blocks.push(context(&format!("{more} more.")));
    }
    message(&format!("fleet digest · {total} items"), blocks)
}

pub fn home_view(mut blocks: Vec<Value>) -> Value {
    if blocks.is_empty() {
        blocks.push(context("Nothing to show."));
    }
    if blocks.len() > HOME_BLOCKS_MAX {
        let more = blocks.len() - (HOME_BLOCKS_MAX - 1);
        blocks.truncate(HOME_BLOCKS_MAX - 1);
        blocks.push(context(&format!("{more} more.")));
    }
    json!({ "type": "home", "blocks": blocks })
}

pub fn answer_modal(metadata: &str) -> Value {
    json!({
        "type": "modal",
        "callback_id": WORDS_CALLBACK,
        "title": { "type": "plain_text", "text": "Answer" },
        "submit": { "type": "plain_text", "text": "Send" },
        "close": { "type": "plain_text", "text": "Cancel" },
        "private_metadata": metadata,
        "blocks": [{
            "type": "input",
            "block_id": WORDS_BLOCK,
            "label": { "type": "plain_text", "text": "Your answer" },
            "element": {
                "type": "plain_text_input",
                "action_id": WORDS_INPUT,
                "multiline": true,
                "max_length": MODAL_ANSWER_MAX,
            },
        }],
    })
}

pub fn event_message(card: &EventCard, rev: i64) -> Value {
    let event = card.event;
    let title = event_title(event);
    let (body, name) = event_body(event);
    let mut blocks = vec![header(&title)];
    blocks.extend(body);
    if event.kind == EventKind::Conflict {
        blocks.push(context(
            "GitHub reports conflicts with the base branch. A start waits while another thread holds the branch.",
        ));
    }
    if !left_to_read(event).is_empty() {
        blocks.push(rich(vec![text(&format!(
            "Read them before you merge, in Fleet Desktop or with `fleet order show {}`.",
            event.text("order")
        ))]));
    }
    let owned = matches!(
        event.kind,
        EventKind::Feedback | EventKind::Red | EventKind::Conflict
    );
    if event.closed_at.is_some() {
        if let Some(result) = &event.outcome {
            blocks.push(outcome(result));
        }
    } else if card.verify_automation {
        blocks.push(context(&format!("Automation outcome needs verification. Inspect it with fleet automation list, then run fleet automation acknowledge {} to release it.", event.id)));
    } else if let (true, Some(id)) = (owned, &event.thread) {
        let slug = card
            .thread
            .map_or(id.as_str(), |thread| thread.slug.as_str());
        blocks.push(rich(vec![
            text("Thread "),
            bold(slug),
            text(" handles it."),
        ]));
    } else if event.acted_at.is_some() {
        blocks.push(context("Working on it…"));
    } else if card.mode == SlackMode::Confirm {
        let slug = card.thread.map_or_else(
            || event.text("slug").to_string(),
            |thread| thread.slug.clone(),
        );
        blocks.push(outcome(&format!("Confirm: resolve thread {slug}")));
        blocks.extend(actions(vec![
            styled(
                button("confirm", "Confirm", &format!("confirm:{rev}")),
                "primary",
            ),
            button("cancel", "Cancel", &format!("cancel:{rev}")),
        ]));
    } else {
        let buttons: Vec<Value> = event_actions(event, card.thread)
            .into_iter()
            .filter(|(action, _, _)| *action != "ready" || card.draft)
            .map(|(action, label, primary)| {
                let made = button(
                    &format!("event_{action}"),
                    label,
                    &format!("{action}:{rev}"),
                );
                if primary {
                    styled(made, "primary")
                } else {
                    made
                }
            })
            .collect();
        if !buttons.is_empty() {
            blocks.extend(actions(buttons));
        }
    }
    message(&format!("{title} · {name}"), blocks)
}

/// A thread's live state; resolved, it only states the outcome.
pub fn progress_message(
    thread: &ThreadRecord,
    open_questions: usize,
    retry_hold: Option<&str>,
    rev: i64,
    mode: SlackMode,
) -> Value {
    let state = thread.state;
    let mut context_line = format!("{} · {}", thread.project, thread.kind);
    if let Some(harness) = thread.harness {
        context_line.push_str(&format!(" · {}", harness.as_str()));
    }
    let mut lines = vec![vec![text(&format!("State: {state}"))]];
    if let Some(branch) = &thread.branch {
        lines.push(vec![text(&format!("Branch: {branch}"))]);
    }
    if let Some(pr) = &thread.pr {
        let wait = match pr.state {
            PrState::Open => pr.waiting.as_deref().unwrap_or("status unavailable"),
            PrState::Merged => "merged",
            PrState::Closed => "closed",
        };
        lines.push(vec![
            link(&pr.url, &format!("PR #{}", pr.number), false),
            text(&format!(" · {wait}")),
        ]);
    }
    if let Some(event) = retry_hold {
        lines.push(vec![text(&format!(
            "Verify automation event {event} before relaunching."
        ))]);
    }
    if open_questions > 0 {
        lines.push(vec![text(&format!("Open questions: {open_questions}"))]);
    }
    let mut blocks = vec![
        header(&format!("Thread {}", thread.slug)),
        context(&context_line),
        list("bullet", lines),
    ];
    if state == ThreadState::Resolved {
        blocks.push(outcome("Resolved"));
    } else if mode == SlackMode::Confirm {
        blocks.push(outcome(&format!("Confirm: resolve thread {}", thread.slug)));
        blocks.extend(actions(vec![
            styled(
                button("confirm", "Confirm", &format!("confirm:{rev}")),
                "primary",
            ),
            button("cancel", "Cancel", &format!("cancel:{rev}")),
        ]));
    } else {
        let mut buttons = vec![button(
            "progress_activity",
            "Activity",
            &format!("activity:{rev}"),
        )];
        if state == ThreadState::Failed && retry_hold.is_none() {
            buttons.push(styled(
                button("progress_retry", "Relaunch", &format!("retry:{rev}")),
                "primary",
            ));
        }
        buttons.push(button(
            "progress_resolve",
            "Resolve",
            &format!("resolve:{rev}"),
        ));
        blocks.extend(actions(buttons));
    }
    message(&format!("Thread {} · {state}", thread.slug), blocks)
}

fn closed(mut blocks: Vec<Value>, result: &str, fallback: &str) -> Value {
    blocks.push(outcome(result));
    message(&format!("{result} · {fallback}"), blocks)
}

/// A question that left the open state, or was reopened since the post.
pub fn closed_question_message(question: &QuestionRecord) -> Value {
    let outcome = match (&question.status, &question.answer) {
        (QuestionStatus::Answered, Some(answer)) => {
            let what = match (&answer.key, &answer.text) {
                (Some(key), _) => option_label(&question.options, key),
                (None, Some(text)) => text,
                (None, None) => "",
            };
            let who = question.answered_by.as_deref().unwrap_or("unknown");
            let (what, _) = clipped(what, QUESTION_NOTE_MAX);
            format!("Answered: {what} · by {who}")
        }
        _ => "Withdrawn".to_string(),
    };
    closed(
        question_body(question),
        &outcome,
        &question_fallback(question),
    )
}

/// A proposal or unknown effect that left its open state.
pub fn closed_proposal_message(proposal: &ProposalRecord) -> Value {
    let via = proposal
        .decision
        .as_ref()
        .map_or("unknown", |d| d.via.as_str());
    let outcome = match proposal.status {
        ProposalStatus::Approved | ProposalStatus::Executing => format!("Approved · by {via}"),
        ProposalStatus::Done => format!("Done · by {via}"),
        ProposalStatus::Failed => "Failed".to_string(),
        ProposalStatus::Rejected => {
            let reason = proposal
                .decision
                .as_ref()
                .and_then(|decision| decision.reason.as_ref())
                .map_or(String::new(), |reason| format!(" ({})", reason.as_str()));
            format!("Rejected{reason} · by {via}")
        }
        ProposalStatus::Expired => "Expired".to_string(),
        ProposalStatus::Unknown => format!("Approved · by {via} · outcome unknown"),
        ProposalStatus::Pending => "Withdrawn".to_string(),
    };
    closed(
        proposal_body(proposal),
        &outcome,
        &proposal_fallback(proposal),
    )
}

/// An item that no longer exists.
pub fn gone_message() -> Value {
    message("Gone", sections("Gone"))
}
