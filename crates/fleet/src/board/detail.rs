//! Port of `src/board/detail.ts`: the whole-effect view of a proposal or a
//! question, wrapped to a width with every hidden character revealed.
//!
//! Differences: the `HIDDEN` pattern is rewritten for the `regex` crate
//! (`\P{Assigned}` for `\p{Cn}`, no `\p{Cs}`: a Rust string holds no lone
//! surrogate); units are single-character [`Part`]s.

use super::markdown::highlight;
use super::model::{BoardItem, Precondition, Proposal, Question};
use super::render::{Clock, RenderError, asker_label, try_clock};
use super::style::{
    Part, Tone, agrees, columns, cut, graphemes, parts_width, plain, tone, visible, width,
};
use crate::daemon::proposals::{MAX_ARGS_DEPTH, deeper_than};
use crate::json::{js_entries, js_stringify, js_stringify_pretty};
use regex::Regex;
use serde_json::Value;
use std::fmt::Write;
use std::sync::LazyLock;
use unicode_width::UnicodeWidthStr;

pub(crate) static HIDDEN: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(
        r"[\p{Cc}\p{Cf}\p{Co}\P{Assigned}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}\x{2800}[\p{Zs}--[ ]]]",
    )
    .expect("valid pattern")
});
static BARE: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"^[A-Za-z_][A-Za-z0-9_.-]*$").expect("valid pattern")
});
const VALUE_ROOM: i64 = 10;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Raw,
    Typed,
    Json,
}

#[derive(Clone, Copy)]
struct Unit {
    tone: Option<Tone>,
    ch: char,
    escaped: bool,
    cols: i64,
}

fn escaped_width(ch: char) -> i64 {
    let point = ch as u32;
    let digits = if point < 0x10 {
        1
    } else if point < 0x100 {
        2
    } else if point < 0x1000 {
        3
    } else if point < 0x10000 {
        4
    } else if point < 0x100000 {
        5
    } else {
        6
    };
    4 + digits
}

impl Unit {
    fn plain(tone: Option<Tone>, ch: char, cols: i64) -> Self {
        Self {
            tone,
            ch,
            escaped: false,
            cols,
        }
    }

    fn escaped(ch: char) -> Self {
        Self {
            tone: Some(Tone::Alert),
            ch,
            escaped: true,
            cols: escaped_width(ch),
        }
    }

    fn push_into(self, out: &mut String) {
        if self.escaped {
            let _ = write!(out, "\\u{{{:x}}}", self.ch as u32);
        } else {
            out.push(self.ch);
        }
    }
}

fn is_hidden(ch: char) -> bool {
    if (' '..='~').contains(&ch) {
        return false;
    }
    let mut buf = [0u8; 4];
    HIDDEN.is_match(ch.encode_utf8(&mut buf))
}

fn is_space(unit: Option<&Unit>) -> bool {
    unit.is_some_and(|unit| !unit.escaped && unit.ch == ' ')
}

fn at(units: &[Unit], index: usize) -> Option<&Unit> {
    units.get(index)
}

fn reveal(parts: &[Part], mode: Mode) -> Vec<Unit> {
    let capacity: usize = parts.iter().map(|part| part.text().len()).sum();
    let mut units: Vec<Unit> = Vec::with_capacity(capacity);
    let mut clusters: Vec<(usize, usize, bool)> = Vec::new();
    for part in parts {
        let part_tone = match part {
            Part::Plain(_) => None,
            Part::Tone(name, _) => Some(*name),
        };
        let text = part.text();
        if text.bytes().all(|byte| (0x20..0x7f).contains(&byte)) {
            units.extend(
                text.bytes()
                    .map(|byte| Unit::plain(part_tone, byte as char, 1)),
            );
        } else {
            for cluster in graphemes(text) {
                let start = units.len();
                units.extend(
                    cluster
                        .chars()
                        .map(|ch| Unit::plain(part_tone, ch, columns(ch) as i64)),
                );
                let odd = !agrees(cluster);
                if odd || units.len() - start > 1 {
                    clusters.push((start, units.len(), odd));
                }
            }
        }
    }
    let mut end = units.len();
    if mode == Mode::Raw {
        while end > 0 && is_space(at(&units, end - 1)) {
            end -= 1;
        }
    }
    let mut hide: Vec<bool> = units
        .iter()
        .enumerate()
        .map(|(index, unit)| {
            let escape = mode != Mode::Json
                && unit.ch == '\\'
                && units.get(index + 1).is_some_and(|next| next.ch == 'u')
                && units.get(index + 2).is_some_and(|next| next.ch == '{');
            index >= end || is_hidden(unit.ch) || escape
        })
        .collect();
    // A cluster is drawn whole or not at all: a mark left behind would attach
    // to the revealed text before it.
    for (start, stop, odd) in clusters {
        if odd || hide[start..stop].iter().any(|hidden| *hidden) {
            hide[start..stop].fill(true);
        }
    }
    for (unit, hidden) in units.iter_mut().zip(hide) {
        if hidden {
            *unit = Unit::escaped(unit.ch);
        }
    }
    units
}

fn rows(units: &[Unit], room: i64, exact: bool) -> Vec<(usize, usize, bool)> {
    let space = escaped_width(' ');
    let mut done: Vec<(usize, usize, bool)> = Vec::new();
    let mut start = 0usize;
    loop {
        let mut end = start;
        let mut used = 0i64;
        while end < units.len() {
            let step = units[end].cols;
            if end > start && used + step > room {
                break;
            }
            used += step;
            end += 1;
        }
        if end >= units.len() {
            done.push((start.min(units.len()), units.len(), false));
            return done;
        }
        let mut next = end;
        if exact {
            let mut run = end;
            while run > start && (!is_space(at(units, run)) || is_space(at(units, run - 1))) {
                run -= 1;
            }
            if run > start {
                next = run;
            } else if units[start..end].iter().all(|unit| is_space(Some(unit))) {
                let kept = (room - space).min(end as i64 - start as i64 - 1).max(0) as usize;
                done.push((start, start + kept, true));
                start += kept + 1;
                continue;
            }
        } else if is_space(at(units, end)) {
            done.push((start, end, false));
            start = end + 1;
            continue;
        } else {
            let mut space_at = end - 1;
            while space_at > start && !is_space(at(units, space_at)) {
                space_at -= 1;
            }
            if space_at > start
                && !units[start..space_at]
                    .iter()
                    .all(|unit| is_space(Some(unit)))
            {
                next = space_at + 1;
            }
        }
        done.push((start, next, false));
        start = next;
    }
}

fn push_unit(parts: &mut Vec<Part>, unit: Unit) {
    match (parts.last_mut(), unit.tone) {
        (Some(Part::Plain(last)), None) => unit.push_into(last),
        (Some(Part::Tone(name, last)), Some(other)) if *name == other => unit.push_into(last),
        (_, None) => {
            let mut text = String::new();
            unit.push_into(&mut text);
            parts.push(Part::Plain(text));
        }
        (_, Some(name)) => {
            let mut text = String::new();
            unit.push_into(&mut text);
            parts.push(tone(name, text));
        }
    }
}

fn merge(units: &[Unit], trailing_space: bool) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    for &unit in units {
        push_unit(&mut parts, unit);
    }
    if trailing_space {
        push_unit(&mut parts, Unit::escaped(' '));
    }
    parts
}

fn plain_units(units: &[Unit]) -> String {
    let mut out = String::with_capacity(units.len());
    for &unit in units {
        unit.push_into(&mut out);
    }
    out
}

/// `wrap`: a plain line cut to rows of at most `room` columns.
pub fn wrap(line: &str, room: i64) -> Vec<String> {
    let units: Vec<Unit> = line
        .chars()
        .map(|ch| Unit::plain(None, ch, columns(ch) as i64))
        .collect();
    rows(&units, room, false)
        .into_iter()
        .map(|(start, end, _)| plain_units(&units[start..end]))
        .collect()
}

fn text(parts: &[Part], room: i64) -> Vec<Vec<Part>> {
    let units = reveal(parts, Mode::Raw);
    rows(&units, room, false)
        .into_iter()
        .map(|(start, end, trailing_space)| merge(&units[start..end], trailing_space))
        .collect()
}

fn line(text_: &str, room: i64) -> Vec<Vec<Part>> {
    text(&[Part::Plain(text_.to_string())], room)
}

fn pad_start(label: &str, digits: usize) -> String {
    let count = label.chars().count();
    format!("{}{label}", " ".repeat(digits.saturating_sub(count)))
}

fn block(lines: &[Vec<Unit>], indent: usize, room: i64, numbered: bool) -> Vec<Vec<Part>> {
    let digits = if numbered {
        lines.len().to_string().len()
    } else {
        1
    };
    let inside = (room - indent as i64 - digits as i64 - 2).max(1);
    let mut out = Vec::new();
    for (index, units) in lines.iter().enumerate() {
        for (part, (start, end, trailing_space)) in
            rows(units, inside, true).into_iter().enumerate()
        {
            let label = if part > 0 {
                "↪".to_string()
            } else if numbered {
                (index + 1).to_string()
            } else {
                String::new()
            };
            let mut shown = Vec::new();
            if indent > 0 {
                shown.push(Part::Plain(" ".repeat(indent)));
            }
            shown.push(tone(Tone::Dim, format!("{} ▏", pad_start(&label, digits))));
            shown.extend(merge(&units[start..end], trailing_space));
            out.push(shown);
        }
    }
    out
}

fn json_lines(value: &Value, pretty: bool) -> Vec<Vec<Unit>> {
    let text = if pretty {
        js_stringify_pretty(value)
    } else {
        js_stringify(value)
    };
    text.split('\n')
        .map(|row| reveal(&[Part::Plain(row.to_string())], Mode::Json))
        .collect()
}

fn raw_lines(value: &str) -> Vec<Vec<Unit>> {
    let lines: Vec<String> = value.split('\n').map(str::to_string).collect();
    highlight(&lines)
        .iter()
        .map(|parts| reveal(parts, Mode::Raw))
        .collect()
}

fn argument_rows(args: &Value, room: i64) -> Vec<Vec<Part>> {
    let deep = deeper_than(args, MAX_ARGS_DEPTH);
    let title = line(
        &if deep {
            format!("arguments (compact, nested deeper than {MAX_ARGS_DEPTH} levels):")
        } else {
            "arguments:".to_string()
        },
        room,
    );
    let entries: Vec<(&String, &Value)> = match args {
        Value::Object(map) if !deep => js_entries(map),
        _ => Vec::new(),
    };
    let fields: Vec<(Vec<Part>, &Value)> = entries
        .into_iter()
        .map(|(key, value)| {
            let shown = if BARE.is_match(key) {
                vec![Part::Plain(key.clone())]
            } else {
                merge(
                    &reveal(
                        &[Part::Plain(js_stringify(&Value::String(key.clone())))],
                        Mode::Json,
                    ),
                    false,
                )
            };
            (shown, value)
        })
        .collect();
    let widest = fields
        .iter()
        .map(|(key, _)| parts_width(key) as i64)
        .max()
        .unwrap_or(0);
    let rest = room - widest - 4;
    if fields.is_empty() || rest < VALUE_ROOM {
        let mut out = title;
        out.extend(block(&json_lines(args, !deep), 2, room, true));
        return out;
    }
    let mut out = title;
    for (key, value) in fields {
        let mut lead = vec![Part::Plain("  ".to_string())];
        lead.extend(key.iter().cloned());
        let gap = Part::Plain(" ".repeat((widest - parts_width(&key) as i64 + 2) as usize));
        if let Value::String(string) = value
            && string.contains('\n')
        {
            let count = string.chars().count();
            let about = format!(
                "{} lines · {count} {}",
                string.split('\n').count(),
                if count == 1 {
                    "character"
                } else {
                    "characters"
                }
            );
            let mut head = lead;
            head.push(gap);
            head.extend(cut(&[tone(Tone::Dim, about)], rest));
            out.push(head);
            out.extend(block(&raw_lines(string), 4, room, true));
            continue;
        }
        let inline = json_lines(value, false)
            .into_iter()
            .next()
            .unwrap_or_default();
        let inline_width: i64 = inline.iter().map(|unit| unit.cols).sum();
        if inline_width <= rest {
            let mut row = lead;
            row.push(gap);
            row.extend(merge(&inline, false));
            out.push(row);
        } else {
            out.push(lead);
            out.extend(block(&json_lines(value, true), 4, room, true));
        }
    }
    out
}

/// `exact`: a text with every hidden character spelled out.
pub fn exact(text: &str) -> String {
    plain_units(&reveal(&[Part::Plain(text.to_string())], Mode::Json))
}

/// `tail`: the last `room` columns of a typed text.
pub fn tail(text: &str, room: i64) -> String {
    let units = reveal(&[Part::Plain(text.to_string())], Mode::Typed);
    let mut start = units.len();
    let mut used = 0i64;
    while start > 0 {
        let step = units[start - 1].cols;
        if used + step > room {
            break;
        }
        used += step;
        start -= 1;
    }
    plain_units(&units[start..])
}

fn condition(precondition: &Precondition) -> String {
    match precondition {
        Precondition::PrHead { repo, number, sha } => {
            format!("pr-head {repo}#{number} at {sha}")
        }
        Precondition::PrOpen { repo, number } => format!("pr-open {repo}#{number}"),
        Precondition::TicketUpdated { key, updated_at } => {
            format!("ticket-updated {key} at {updated_at}")
        }
    }
}

fn proposal_rows(proposal: &Proposal, room: i64, time: &Clock) -> Vec<Vec<Part>> {
    let mut out = line(
        &format!(
            "proposal {} · {} · {}",
            proposal.id, proposal.tool, proposal.status
        ),
        room,
    );
    out.extend(line(
        &format!(
            "agent {} · project {} · expires {} · attempts {}",
            proposal.agent,
            proposal.project.as_deref().unwrap_or("-"),
            time.day(&proposal.expires_at),
            proposal.attempts
        ),
        room,
    ));
    out.extend(line(
        &format!(
            "summary (the agent's words, not checked): {}",
            proposal.summary
        ),
        room,
    ));
    out.extend(argument_rows(&proposal.args, room));
    out.extend(line("preconditions:", room));
    if proposal.preconditions.is_empty() {
        out.extend(line("  none", room));
    } else {
        for precondition in &proposal.preconditions {
            out.extend(line(&format!("  {}", condition(precondition)), room));
        }
    }
    if let Some(decision) = &proposal.decision {
        let mut pieces = vec![format!(
            "decision {} at {}",
            decision.via,
            time.at(&decision.at)
        )];
        if let Some(reason) = decision
            .reason
            .as_deref()
            .filter(|reason| !reason.is_empty())
        {
            pieces.push(format!("reason {reason}"));
        }
        if let Some(note) = &decision.note {
            pieces.push(format!("note {note}"));
        }
        out.extend(line(&pieces.join(" · "), room));
    }
    if let Some(reference) = &proposal.external_ref {
        out.extend(line(&format!("external ref {reference}"), room));
    }
    if let Some(failure) = &proposal.failure {
        out.extend(line(&format!("failure {failure}"), room));
    }
    out
}

fn question_rows(
    question: &Question,
    room: i64,
    time: &Clock,
    mut choices: Option<&mut Vec<usize>>,
) -> Vec<Vec<Part>> {
    let mut out = line(
        &format!(
            "question {} · from {} · {}",
            question.id,
            asker_label(question),
            question.status
        ),
        room,
    );
    let mut answer_rows = question
        .answer
        .as_ref()
        .map(|answer| {
            let shown = match &answer.key {
                Some(key) => {
                    if choices.is_some() {
                        question
                            .options
                            .iter()
                            .find(|option| &option.key == key)
                            .map_or_else(
                                || key.clone(),
                                |option| format!("{key}  {}", option.label),
                            )
                    } else {
                        key.clone()
                    }
                }
                None => js_stringify(&Value::String(answer.text.clone().unwrap_or_default())),
            };
            line(&format!("answer {shown} at {}", time.at(&answer.at)), room)
        })
        .unwrap_or_default();
    if choices.is_some() {
        out.extend(line(
            &format!("asked at {}", time.at(&question.created_at)),
            room,
        ));
        out.append(&mut answer_rows);
    }
    let lines = raw_lines(&question.text);
    out.extend(block(&lines, 0, room, false));
    if !question.options.is_empty() || choices.is_none() {
        out.extend(line("options:", room));
    }
    if question.options.is_empty() && choices.is_none() {
        out.extend(line("  none, answer with a text", room));
    }
    for (index, option) in question.options.iter().enumerate() {
        let lead = if let Some(choices) = choices.as_mut() {
            choices.push(out.len());
            format!("  {}. ", (index + 1) % 10)
        } else {
            "  ".to_string()
        };
        out.extend(text(
            &[
                Part::Plain(lead),
                tone(Tone::Bold, option.key.as_str()),
                Part::Plain(format!("  {}", option.label)),
            ],
            room,
        ));
    }
    if let Some(choices) = choices.as_mut()
        && question.status == "open"
    {
        choices.push(out.len());
        out.extend(line("  Write a reply", room));
    }
    if let Some(key) = &question.recommended {
        out.extend(line(&format!("recommended {key}"), room));
    }
    if let Some(advice) = &question.recommended_text {
        out.extend(line("recommended:", room));
        out.extend(block(&raw_lines(advice), 0, room, false));
    }
    out.extend(answer_rows);
    out
}

pub struct DetailOptions {
    pub width: i64,
    pub timezone: String,
}

/// `renderDetail`: the rows of an item, one `Vec<Part>` per row.
pub fn render_detail(
    item: &BoardItem,
    options: &DetailOptions,
) -> Result<Vec<Vec<Part>>, RenderError> {
    let room = options.width.max(1);
    let time = try_clock(&options.timezone)?;
    Ok(match item {
        BoardItem::Proposal { proposal } => proposal_rows(proposal, room, &time),
        BoardItem::Question { question } => question_rows(question, room, &time, None),
    })
}

pub(crate) struct QuestionLayout {
    pub rows: Vec<Vec<Part>>,
    pub choices: Vec<usize>,
}

pub(crate) fn render_question_choices(
    question: &Question,
    options: &DetailOptions,
) -> Result<QuestionLayout, RenderError> {
    let time = try_clock(&options.timezone)?;
    let mut choices = Vec::new();
    let rows = question_rows(question, options.width.max(1), &time, Some(&mut choices));
    Ok(QuestionLayout { rows, choices })
}

/// A row the board cannot draw whole: wider than the pane by fleet's width or
/// by the one ratatui draws with.
pub fn overflows(rows: &[Vec<Part>], room: i64) -> bool {
    rows.iter().any(|row| {
        // As drawn: wrapping can leave a cluster alone that `visible` then reveals.
        let text = visible(&plain(row));
        width(&text) as i64 > room || UnicodeWidthStr::width(text.as_str()) as i64 > room
    })
}
