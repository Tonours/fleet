//! The lines a cockpit view is made of, drawn in a rounded frame on the live
//! screen or as flat rules for `--once`.

use crate::board::style::{Part, Tone, plain, shown, tone, width as text_width};

/// One line of a view before it is drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// A panel title: the top border of a frame, a divider below it.
    Title(Vec<Part>),
    Body(Vec<Part>),
    /// The selected row, drawn as one bar.
    Lit(Vec<Part>),
}

/// `─ Title ───` titles and bodies indented by two spaces, cut to `width`.
pub fn flat(lines: Vec<Line>, width: usize) -> Vec<Vec<Part>> {
    lines
        .into_iter()
        .map(|line| match line {
            Line::Title(label) => rule(tone(Tone::Dim, "─ "), label, tone(Tone::Dim, ""), width),
            Line::Body(parts) | Line::Lit(parts) => {
                let mut row = vec![Part::Plain("  ".to_string())];
                row.extend(parts);
                shown(&row, width as i64)
            }
        })
        .collect()
}

/// `start label ─────end`, exactly `width` columns.
fn rule(start: Part, label: Vec<Part>, end: Part, width: usize) -> Vec<Part> {
    let room = width.saturating_sub(text_width(start.text()) + text_width(end.text()));
    let mut line = vec![start];
    if !label.is_empty() {
        line.extend(shown(&label, room.saturating_sub(3) as i64));
        line.push(Part::Plain(" ".to_string()));
    }
    let used = text_width(&plain(&line));
    let fill = (width.saturating_sub(text_width(end.text()))).saturating_sub(used);
    line.push(tone(Tone::Dim, "─".repeat(fill)));
    if !end.text().is_empty() {
        line.push(end);
    }
    line
}

/// The lines in a rounded frame `width` columns wide and, when `height` is
/// given, exactly that tall: a first title in the top border, later titles as
/// dividers, the bottom border last. Lines past the room are dropped.
pub fn framed(lines: Vec<Line>, width: usize, height: Option<usize>) -> Vec<Vec<Part>> {
    let inner = width.saturating_sub(4);
    let mut lines = lines.into_iter().peekable();
    let top = match lines.next_if(|line| matches!(line, Line::Title(_))) {
        Some(Line::Title(label)) => label,
        _ => Vec::new(),
    };
    let start = if top.is_empty() { "╭" } else { "╭─ " };
    let mut out = vec![rule(
        tone(Tone::Dim, start),
        top,
        tone(Tone::Dim, "╮"),
        width,
    )];
    let room = height.map(|height| height.saturating_sub(1));
    for line in lines {
        if room.is_some_and(|room| out.len() >= room) {
            break;
        }
        out.push(match line {
            Line::Title(label) => rule(tone(Tone::Dim, "├─ "), label, tone(Tone::Dim, "┤"), width),
            Line::Body(parts) => side(parts, inner, None),
            Line::Lit(parts) => side(parts, inner, Some(Tone::Lit)),
        });
    }
    if let Some(room) = room {
        while out.len() < room {
            out.push(side(Vec::new(), inner, None));
        }
    }
    out.push(rule(
        tone(Tone::Dim, "╰"),
        Vec::new(),
        tone(Tone::Dim, "╯"),
        width,
    ));
    out
}

/// `│ parts │`, the parts cut and padded to `inner`, all in `lit` when set.
fn side(parts: Vec<Part>, inner: usize, lit: Option<Tone>) -> Vec<Part> {
    let mut body = shown(&parts, inner as i64);
    if parts.is_empty() {
        body.clear();
    }
    let used = text_width(&plain(&body));
    body.push(Part::Plain(" ".repeat(inner.saturating_sub(used))));
    let mut row = vec![tone(Tone::Dim, "│")];
    match lit {
        Some(lit) => row.push(tone(lit, format!(" {} ", plain(&body)))),
        None => {
            row.push(Part::Plain(" ".to_string()));
            row.extend(body);
            row.push(Part::Plain(" ".to_string()));
        }
    }
    row.push(tone(Tone::Dim, "│"));
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(rows: &[Vec<Part>]) -> Vec<String> {
        rows.iter().map(|row| plain(row)).collect()
    }

    #[test]
    fn a_frame_fills_its_height_with_titles_in_its_borders() {
        let rows = framed(
            vec![
                Line::Title(vec![Part::from("You")]),
                Line::Body(vec![Part::from("login")]),
                Line::Title(vec![Part::from("Failing")]),
                Line::Lit(vec![Part::from("billing")]),
            ],
            20,
            Some(6),
        );
        assert_eq!(
            text(&rows),
            [
                "╭─ You ────────────╮",
                "│ login            │",
                "├─ Failing ────────┤",
                "│ billing          │",
                "│                  │",
                "╰──────────────────╯",
            ]
        );
        assert_eq!(rows[3][1], tone(Tone::Lit, " billing          "));
    }

    #[test]
    fn a_frame_without_a_title_or_room_keeps_its_borders_and_width() {
        let rows = framed(
            vec![
                Line::Body(vec![Part::from("a long line that does not fit")]),
                Line::Body(vec![Part::from("dropped")]),
            ],
            12,
            Some(3),
        );
        assert_eq!(
            text(&rows),
            ["╭──────────╮", "│ a long…  │", "╰──────────╯"]
        );
    }

    #[test]
    fn flat_lines_keep_the_once_rules() {
        let rows = flat(
            vec![
                Line::Title(vec![Part::from("Loops")]),
                Line::Body(vec![Part::from("ci")]),
            ],
            12,
        );
        assert_eq!(text(&rows), ["─ Loops ────", "  ci"]);
    }
}
