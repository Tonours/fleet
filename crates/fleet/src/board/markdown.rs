//! Port of `src/board/markdown.ts`: a light highlighter that only adds tones.
//!
//! The TS patterns use lookaround and a backreference, which the `regex`
//! crate lacks: the fence opener and the inline matcher are hand-written to
//! the same semantics. The inline limits count UTF-16 units like the TS
//! pattern (no `u` flag), so the line is matched as code units.

use super::style::{Part, Tone, tone};
use regex::Regex;
use std::sync::LazyLock;

static CLOSING: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"^ {0,3}(`{3,}|~{3,})[ \t]*\r?$").expect("valid pattern")
});
static HEADING: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"^ {0,3}#{1,6}(?: |$)").expect("valid pattern")
});
static QUOTE: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"^ {0,3}>").expect("valid pattern")
});
static LIST: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"^( *)([-*+]|[0-9]{1,9}[.)])( |$)").expect("valid pattern")
});

const TICK: u16 = b'`' as u16;
const STAR: u16 = b'*' as u16;
const MAX_CODE: usize = 255;
const MAX_BOLD: usize = 256;

/// `FENCE`: up to three spaces, then a run of three or more backticks with
/// no other backtick after it, or of three or more tildes. Returns the run.
fn fence_of(line: &str) -> Option<&str> {
    let rest = line.trim_start_matches(' ');
    if line.len() - rest.len() > 3 {
        return None;
    }
    let first = rest.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let run = rest.chars().take_while(|char| *char == first).count();
    if run < 3 {
        return None;
    }
    if first == '`' && rest[run..].contains('`') {
        return None;
    }
    Some(&rest[..run])
}

/// JS `\s` on one UTF-16 unit.
fn is_space(unit: u16) -> bool {
    matches!(
        unit,
        0x09..=0x0d
            | 0x20
            | 0xa0
            | 0x1680
            | 0x2000..=0x200a
            | 0x2028
            | 0x2029
            | 0x202f
            | 0x205f
            | 0x3000
            | 0xfeff
    )
}

/// The inline code alternative at `at`: ``(?<!`)(`+)(?!`).{0,255}?[^`]\1(?!`)``.
fn code_at(units: &[u16], at: usize) -> Option<usize> {
    if units[at] != TICK || (at > 0 && units[at - 1] == TICK) {
        return None;
    }
    let run = units[at..].iter().take_while(|unit| **unit == TICK).count();
    let body = at + run;
    // The lazy `.{0,255}?` then a non-backtick, then exactly `run` backticks.
    for skipped in 0..=MAX_CODE {
        let closer = body + skipped;
        if closer >= units.len() {
            return None;
        }
        if units[closer] == TICK {
            continue;
        }
        let ticks_from = closer + 1;
        let ticks = units[ticks_from..]
            .iter()
            .take_while(|unit| **unit == TICK)
            .count();
        if ticks == run {
            return Some(ticks_from + run);
        }
    }
    None
}

/// The bold alternative at `at`: `\*\*(?!\s).{1,256}?(?<!\s)\*\*`.
fn bold_at(units: &[u16], at: usize) -> Option<usize> {
    if units[at] != STAR || units.get(at + 1) != Some(&STAR) {
        return None;
    }
    let body = at + 2;
    if units.get(body).is_some_and(|unit| is_space(*unit)) {
        return None;
    }
    for length in 1..=MAX_BOLD {
        let end = body + length;
        if end + 2 > units.len() {
            return None;
        }
        if units[end] == STAR && units[end + 1] == STAR && !is_space(units[end - 1]) {
            return Some(end + 2);
        }
    }
    None
}

fn slice(units: &[u16], from: usize, to: usize) -> String {
    String::from_utf16_lossy(&units[from..to])
}

fn inline(text: &str) -> Vec<Part> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut parts = Vec::new();
    let mut at = 0;
    let mut scan = 0;
    while scan < units.len() {
        let matched = code_at(&units, scan)
            .map(|end| (end, Tone::Cyan))
            .or_else(|| bold_at(&units, scan).map(|end| (end, Tone::Bold)));
        match matched {
            Some((end, name)) => {
                if scan > at {
                    parts.push(Part::Plain(slice(&units, at, scan)));
                }
                parts.push(tone(name, slice(&units, scan, end)));
                at = end;
                scan = end;
            }
            None => scan += 1,
        }
    }
    if at < units.len() {
        parts.push(Part::Plain(slice(&units, at, units.len())));
    }
    parts
}

/// `highlight`: one list of parts per line, joining back to the line.
pub fn highlight(lines: &[String]) -> Vec<Vec<Part>> {
    let mut fence: Option<String> = None;
    lines
        .iter()
        .map(|line| {
            if let Some(open) = &fence {
                let closing = CLOSING
                    .captures(line)
                    .and_then(|captures| captures.get(1))
                    .map(|found| found.as_str());
                let closes = closing.is_some_and(|run| {
                    run.chars().next() == open.chars().next() && run.len() >= open.len()
                });
                if !closes {
                    return vec![tone(Tone::Cyan, line.as_str())];
                }
                fence = None;
                return vec![tone(Tone::Dim, line.as_str())];
            }
            fence = fence_of(line).map(str::to_string);
            if fence.is_some() {
                return vec![tone(Tone::Dim, line.as_str())];
            }
            if HEADING.is_match(line) {
                return vec![tone(Tone::Title, line.as_str())];
            }
            if QUOTE.is_match(line) {
                return vec![tone(Tone::Dim, line.as_str())];
            }
            let Some(list) = LIST.captures(line) else {
                return inline(line);
            };
            let lead = list.get(0).map_or(0, |found| found.end());
            let indent = list.get(1).map_or("", |found| found.as_str());
            let marker = list.get(2).map_or("", |found| found.as_str());
            let gap = list.get(3).map_or("", |found| found.as_str());
            let mut parts = Vec::new();
            if !indent.is_empty() {
                parts.push(Part::Plain(indent.to_string()));
            }
            parts.push(tone(Tone::Yellow, marker));
            if !gap.is_empty() {
                parts.push(Part::Plain(gap.to_string()));
            }
            parts.extend(inline(&line[lead..]));
            parts
        })
        .collect()
}
