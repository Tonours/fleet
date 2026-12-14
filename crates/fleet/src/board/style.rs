//! Tones, display columns, cutting and painting.
//!
//! Differences: widths and limits are `i64` where the TS arithmetic can go
//! negative (a cut to `free - GAP` columns); `tone` returns a [`Part`]. The
//! interactive board draws through ratatui: [`ColorMode`] and [`style_of`] map
//! a tone to a ratatui style, [`spans`] is the one `Part` to `Span`
//! conversion, and [`agrees`] keeps fleet and ratatui on the same widths.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use regex::Regex;
use std::sync::LazyLock;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Title,
    Bold,
    Dim,
    Alert,
    Red,
    Yellow,
    Green,
    Cyan,
    Primary,
    /// The selected row of a cockpit list: one bar across the row.
    Lit,
}

/// `Part`: a plain string or a toned span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Plain(String),
    Tone(Tone, String),
}

impl Part {
    pub fn text(&self) -> &str {
        match self {
            Self::Plain(text) | Self::Tone(_, text) => text,
        }
    }
}

impl From<&str> for Part {
    fn from(text: &str) -> Self {
        Self::Plain(text.to_string())
    }
}

impl From<String> for Part {
    fn from(text: String) -> Self {
        Self::Plain(text)
    }
}

impl From<&String> for Part {
    fn from(text: &String) -> Self {
        Self::Plain(text.clone())
    }
}

fn sgr(tone: Tone) -> &'static str {
    match tone {
        Tone::Title => "1;35",
        Tone::Bold => "1",
        Tone::Dim => "2",
        Tone::Alert => "1;31",
        Tone::Red => "31",
        Tone::Yellow => "33",
        Tone::Green => "32",
        Tone::Cyan => "36",
        Tone::Primary => "35",
        Tone::Lit => "7",
    }
}

fn truecolor(tone: Tone) -> &'static str {
    match tone {
        Tone::Title => "1;38;2;250;178;131",
        Tone::Bold => "1;38;2;238;238;238",
        Tone::Dim => "38;2;128;128;128",
        Tone::Alert => "1;38;2;224;108;117",
        Tone::Red => "38;2;224;108;117",
        Tone::Yellow => "38;2;245;167;66",
        Tone::Green => "38;2;127;216;143",
        Tone::Cyan => "38;2;86;182;194",
        Tone::Primary => "38;2;250;178;131",
        Tone::Lit => "1;38;2;250;250;250;48;2;74;56;44",
    }
}

static MARK: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"^[\p{Mn}\p{Me}]$").expect("valid pattern")
});
static EMOJI: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"^\p{Emoji_Presentation}$").expect("valid pattern")
});
static CONTROL: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"[\p{Cc}\p{Cf}]").expect("valid pattern")
});
const EMOJI_SELECTOR: u32 = 0xfe0f;
const WIDE: [(u32, u32); 21] = [
    (0x1100, 0x115f),
    (0x2329, 0x232a),
    (0x2630, 0x2637),
    (0x268a, 0x268f),
    (0x2e3a, 0x2e3b),
    (0x2e80, 0x303e),
    (0x3041, 0x33ff),
    (0x3400, 0x9fff),
    (0xa000, 0xa4cf),
    (0xa960, 0xa97f),
    (0xac00, 0xd7a3),
    (0xf900, 0xfaff),
    (0xfe10, 0xfe19),
    (0xfe30, 0xfe6f),
    (0xff00, 0xff60),
    (0xffe0, 0xffe6),
    (0x16fe0, 0x18dff),
    (0x1aff0, 0x1b2ff),
    (0x1d300, 0x1d376),
    (0x1f200, 0x1f265),
    (0x20000, 0x3fffd),
];

pub fn tone(name: Tone, text: impl Into<String>) -> Part {
    Part::Tone(name, text.into())
}

pub fn plain(parts: &[Part]) -> String {
    parts.iter().map(Part::text).collect()
}

fn matches_char(pattern: &Regex, char: char) -> bool {
    let mut buffer = [0u8; 4];
    pattern.is_match(char.encode_utf8(&mut buffer))
}

/// `columns`: display columns of one character.
pub fn columns(char: char) -> usize {
    let point = char as u32;
    if point == EMOJI_SELECTOR {
        return 1;
    }
    // No mark, emoji presentation or wide range starts below U+0300,
    // nor inside Box Drawing / Block Elements (U+2500..=U+259F).
    if point < 0x300 || (0x2500..=0x259f).contains(&point) {
        return 1;
    }
    if matches_char(&MARK, char) {
        return 0;
    }
    if matches_char(&EMOJI, char) {
        return 2;
    }
    if point >= WIDE[0].0
        && WIDE
            .binary_search_by(|&(low, high)| {
                if point < low {
                    std::cmp::Ordering::Greater
                } else if point > high {
                    std::cmp::Ordering::Less
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .is_ok()
    {
        2
    } else {
        1
    }
}

pub fn width(text: &str) -> usize {
    text.chars().map(columns).sum()
}

pub fn parts_width(parts: &[Part]) -> usize {
    parts.iter().map(|part| width(part.text())).sum()
}

fn env_set(env: &dyn Fn(&str) -> Option<String>, name: &str) -> Option<String> {
    env(name)
}

/// `colorWanted`: a terminal without `NO_COLOR` (an empty value counts as
/// unset, like the JS truthiness test) and not a dumb one.
pub fn color_wanted(is_tty: bool, env: &dyn Fn(&str) -> Option<String>) -> bool {
    is_tty
        && env_set(env, "NO_COLOR").is_none_or(|value| value.is_empty())
        && env_set(env, "TERM").as_deref() != Some("dumb")
}

pub fn truecolor_wanted(env: &dyn Fn(&str) -> Option<String>) -> bool {
    matches!(
        env_set(env, "COLORTERM").as_deref(),
        Some("truecolor" | "24bit")
    )
}

fn is_printable_ascii(text: &str) -> bool {
    text.bytes().all(|byte| (0x20..0x7f).contains(&byte))
}

/// `visible`: control and format characters as `\u{hex}`, then every
/// grapheme cluster whose width fleet and ratatui disagree on.
pub fn visible(text: &str) -> String {
    if is_printable_ascii(text) {
        return text.to_string();
    }
    let escaped = CONTROL.replace_all(text, |captures: &regex::Captures<'_>| {
        let point = captures[0].chars().next().map_or(0, |char| char as u32);
        format!("\\u{{{point:x}}}")
    });
    if escaped.is_ascii() {
        return escaped.into_owned();
    }
    let mut shown = String::with_capacity(escaped.len());
    for cluster in graphemes(&escaped) {
        if cluster.len() == 1 || agrees(cluster) {
            shown.push_str(cluster);
        } else {
            for char in cluster.chars() {
                shown.push_str(&format!("\\u{{{:x}}}", char as u32));
            }
        }
    }
    shown
}

/// The grapheme clusters of a text.
pub fn graphemes(text: &str) -> impl Iterator<Item = &str> {
    text.graphemes(true)
}

/// Whether ratatui and fleet draw `cluster` on the same, non-zero number of
/// columns; a cluster they disagree on is revealed, not drawn.
pub fn agrees(cluster: &str) -> bool {
    let drawn = UnicodeWidthStr::width(cluster);
    drawn >= 1 && drawn == width(cluster)
}

fn with_text(part: &Part, text: String) -> Part {
    match part {
        Part::Plain(_) => Part::Plain(text),
        Part::Tone(tone, _) => Part::Tone(*tone, text),
    }
}

/// `clip`: keep what fits in `max` columns, each part keeping its tone.
pub fn clip(parts: &[Part], max: i64) -> Vec<Part> {
    let mut kept = Vec::new();
    let mut used: i64 = 0;
    for part in parts {
        let mut piece = String::new();
        let mut full = false;
        for char in part.text().chars() {
            let size = columns(char) as i64;
            if used + size > max {
                full = true;
                break;
            }
            piece.push(char);
            used += size;
        }
        kept.push(with_text(part, piece));
        if full {
            break;
        }
    }
    kept
}

fn trim_end_spaces(text: &str) -> &str {
    text.trim_end_matches(' ')
}

/// `cut`: end a too wide line with an ellipsis in the tone of its last part.
pub fn cut(parts: &[Part], max: i64) -> Vec<Part> {
    if parts_width(parts) as i64 <= max {
        return parts.to_vec();
    }
    let mut kept: Vec<Part> = clip(parts, (max - 1).max(0))
        .into_iter()
        .filter(|part| !part.text().is_empty())
        .collect();
    let end = kept.pop().unwrap_or_else(|| Part::Plain(String::new()));
    let text = format!("{}…", trim_end_spaces(end.text()));
    kept.push(with_text(&end, text));
    kept
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PaintOptions {
    pub color: bool,
    pub truecolor: bool,
}

/// What `paint` and `spans` show of a line: escaped, then cut to `max`.
pub fn shown(parts: &[Part], max: i64) -> Vec<Part> {
    cut(
        &parts
            .iter()
            .map(|part| with_text(part, visible(part.text())))
            .collect::<Vec<_>>(),
        max.max(1),
    )
}

/// `paint`: one line cut to `max` columns, optionally colored.
pub fn paint(parts: &[Part], max: i64, options: PaintOptions) -> String {
    let room = max.max(1);
    let kept = shown(parts, room);
    let mut text = String::new();
    for part in &kept {
        match part {
            Part::Tone(tone, body) if options.color && !body.is_empty() => {
                let code = if options.truecolor {
                    truecolor(*tone)
                } else {
                    sgr(*tone)
                };
                text.push_str(&format!("\x1b[{code}m{body}\x1b[22;39m"));
            }
            other => text.push_str(other.text()),
        }
    }
    text
}

/// How the interactive board colors: not at all (`NO_COLOR`), the 16 tones,
/// or the truecolor palette with panel backgrounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorMode {
    None,
    Ansi16,
    True,
}

impl ColorMode {
    pub fn of(color: bool, truecolor: bool) -> Self {
        match (color, truecolor) {
            (false, _) => Self::None,
            (true, false) => Self::Ansi16,
            (true, true) => Self::True,
        }
    }
}

const fn rgb(red: u8, green: u8, blue: u8) -> Color {
    Color::Rgb(red, green, blue)
}

/// The ratatui style of a tone: the backend turns it back into the codes of
/// `sgr` or `truecolor`.
pub fn style_of(tone: Tone, mode: ColorMode) -> Style {
    let bold = Style::new().add_modifier(Modifier::BOLD);
    match mode {
        ColorMode::None => Style::new(),
        ColorMode::Ansi16 => match tone {
            Tone::Title => bold.fg(Color::Magenta),
            Tone::Bold => bold,
            Tone::Dim => Style::new().add_modifier(Modifier::DIM),
            Tone::Alert => bold.fg(Color::Red),
            Tone::Red => Style::new().fg(Color::Red),
            Tone::Yellow => Style::new().fg(Color::Yellow),
            Tone::Green => Style::new().fg(Color::Green),
            Tone::Cyan => Style::new().fg(Color::Cyan),
            Tone::Primary => Style::new().fg(Color::Magenta),
            Tone::Lit => Style::new().add_modifier(Modifier::REVERSED),
        },
        ColorMode::True => match tone {
            Tone::Title => bold.fg(rgb(250, 178, 131)),
            Tone::Bold => bold.fg(rgb(238, 238, 238)),
            Tone::Dim => Style::new().fg(rgb(128, 128, 128)),
            Tone::Alert => bold.fg(rgb(224, 108, 117)),
            Tone::Red => Style::new().fg(rgb(224, 108, 117)),
            Tone::Yellow => Style::new().fg(rgb(245, 167, 66)),
            Tone::Green => Style::new().fg(rgb(127, 216, 143)),
            Tone::Cyan => Style::new().fg(rgb(86, 182, 194)),
            Tone::Primary => Style::new().fg(rgb(250, 178, 131)),
            Tone::Lit => bold.fg(rgb(250, 250, 250)).bg(rgb(74, 56, 44)),
        },
    }
}

/// The panel background (`PANEL`), only in truecolor.
pub fn panel_style(mode: ColorMode) -> Style {
    if mode == ColorMode::True {
        Style::new().bg(rgb(20, 20, 20))
    } else {
        Style::new()
    }
}

/// The one `Part` to `Span` conversion of the interactive board: every text
/// goes through `visible` and the cut, like `paint`.
pub fn spans(parts: &[Part], max: i64, mode: ColorMode) -> Vec<Span<'static>> {
    shown(parts, max)
        .into_iter()
        .map(|part| match part {
            Part::Plain(text) => Span::raw(text),
            Part::Tone(name, text) => Span::styled(text, style_of(name, mode)),
        })
        .collect()
}

/// Draws a row of parts at line `y` of a buffer, cut to its width, on the
/// panel background when asked.
pub fn put_row(buffer: &mut Buffer, y: u16, parts: &[Part], panel: bool, mode: ColorMode) {
    let area = Rect::new(buffer.area.x, y, buffer.area.width, 1).intersection(buffer.area);
    if panel {
        buffer.set_style(area, panel_style(mode));
    }
    let room = i64::from(area.width.max(1));
    buffer.set_line(area.x, y, &Line::from(spans(parts, room, mode)), area.width);
}
