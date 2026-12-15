//! Port of `test/board-style.test.ts`.

use fleet::board::backend::FleetBackend;
use fleet::board::style::{
    ColorMode, PaintOptions, Part, Tone, agrees, clip, color_wanted, columns, cut, paint, plain,
    style_of, tone, visible, width,
};
use ratatui::backend::Backend;
use ratatui::buffer::Cell;
use ratatui::layout::Size;

fn plain_part(text: &str) -> Part {
    Part::Plain(text.to_string())
}

fn cols(text: &str) -> Vec<usize> {
    text.chars().map(columns).collect()
}

fn widths(items: &[&str]) -> Vec<usize> {
    items.iter().map(|item| width(item)).collect()
}

fn colored(color: bool) -> PaintOptions {
    PaintOptions {
        color,
        ..PaintOptions::default()
    }
}

fn env_of(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
    move |name| {
        pairs
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).to_string())
    }
}

// it: counts display columns as herdr draws them: two for wide scripts, emoji and a symbol with the emoji selector, one for symbols, arrows, narrow scripts and a spacing mark, none for a combining mark
#[test]
fn counts_display_columns() {
    assert_eq!(cols("aé→■◇⌂·│"), vec![1, 1, 1, 1, 1, 1, 1, 1]);
    assert_eq!(cols("漢한カ😀✅Ｆ"), vec![2, 2, 2, 2, 2, 2]);
    assert_eq!(columns('\u{301}'), 0);
    assert_eq!(width("é漢→"), 4);
    assert_eq!(cols("ếἀΩｱि"), vec![1, 1, 1, 1, 1]);
    assert_eq!(
        widths(&["⚠️", "✔️", "❤️", "1️⃣", "⚠︎", "हि", "🈀"]),
        vec![2, 2, 2, 2, 1, 2, 2]
    );
}

// it: counts two columns for the symbols Unicode 16 made wide and for the two- and three-em dashes, and one for a symbol with no emoji selector, as herdr draws them
#[test]
fn counts_unicode_16_wide_symbols() {
    assert_eq!(cols("☰⚊䷀𝌆𝍠⸺⸻"), vec![2, 2, 2, 2, 2, 2, 2]);
    assert_eq!(cols("⚠✔❤☺©↔"), vec![1, 1, 1, 1, 1, 1]);
    assert_eq!(width("⸻⸻"), 4);
}

// it: cuts toned parts on display columns, keeping each part's tone
#[test]
fn clips_toned_parts() {
    assert_eq!(
        clip(
            &[plain_part("ab"), tone(Tone::Dim, "漢字"), plain_part("cd")],
            5
        ),
        vec![plain_part("ab"), tone(Tone::Dim, "漢")]
    );
    assert_eq!(
        clip(&[plain_part("ab"), tone(Tone::Red, "c")], 9),
        vec![plain_part("ab"), tone(Tone::Red, "c")]
    );
    assert_eq!(
        clip(&[tone(Tone::Red, "abc"), plain_part("d")], 3),
        vec![tone(Tone::Red, "abc"), plain_part("")]
    );
    assert_eq!(clip(&[plain_part("abc")], 0), vec![plain_part("")]);
}

// it: writes control and format characters as \u{hex} and counts them as written, so no text it paints moves the cursor or clears the screen
#[test]
fn writes_controls_as_hex() {
    assert_eq!(
        paint(&[plain_part("a\x1b[2J\x1b[Hb")], 80, colored(false)),
        "a\\u{1b}[2J\\u{1b}[Hb"
    );
    assert_eq!(
        paint(&[tone(Tone::Red, "x\x07\u{202e}")], 80, colored(true)),
        "\x1b[31mx\\u{7}\\u{202e}\x1b[22;39m"
    );
    assert_eq!(
        paint(&[plain_part("\x1b]0;t\x07")], 4, colored(false)),
        "\\u{…"
    );
}

// it: paints plain text cut on display columns to one column less and an ellipsis, never wider than the width
#[test]
fn paints_plain_text_cut_on_columns() {
    let line = [plain_part("ab"), tone(Tone::Red, "漢字"), plain_part("cd")];
    assert_eq!(paint(&line, 80, colored(false)), "ab漢字cd");
    assert_eq!(paint(&line, 8, colored(false)), "ab漢字cd");
    assert_eq!(paint(&line, 7, colored(false)), "ab漢字…");
    assert_eq!(paint(&line, 5, colored(false)), "ab漢…");
    assert_eq!(paint(&line, 3, colored(false)), "ab…");
    assert_eq!(paint(&[plain_part("漢")], 1, colored(false)), "…");
    assert_eq!(paint(&[plain_part("a⚠️b")], 4, colored(false)), "a⚠️b");
    assert_eq!(paint(&[plain_part("a⚠️b")], 3, colored(false)), "a⚠…");
    assert_eq!(paint(&[plain_part("abc")], 0, colored(false)), "…");
    let shown: Vec<usize> = [7, 5, 3, 1]
        .iter()
        .map(|max| width(&paint(&line, *max, colored(false))))
        .collect();
    assert_eq!(shown, vec![7, 5, 3, 1]);
}

// it: ends a cut line with an ellipsis in the tone of the last part it keeps, dropping the parts it empties
#[test]
fn cuts_with_an_ellipsis_in_the_last_tone() {
    assert_eq!(
        cut(&[plain_part("ab"), tone(Tone::Dim, "cdef")], 4),
        vec![plain_part("ab"), tone(Tone::Dim, "c…")]
    );
    assert_eq!(
        cut(&[tone(Tone::Red, "ab"), plain_part("cdef")], 3),
        vec![tone(Tone::Red, "ab…")]
    );
    assert_eq!(
        cut(&[plain_part("ab"), tone(Tone::Red, "")], 2),
        vec![plain_part("ab"), tone(Tone::Red, "")]
    );
    assert_eq!(cut(&[plain_part("abc")], 0), vec![plain_part("…")]);
}

// it: colors toned spans with the 16 ANSI colors and draws no reverse video
#[test]
fn colors_with_ansi_and_no_reverse_video() {
    let line = [
        tone(Tone::Title, "Needs you"),
        plain_part(" "),
        tone(Tone::Dim, "(2)"),
    ];
    assert_eq!(plain(&line), "Needs you (2)");
    assert_eq!(
        paint(&line, 80, colored(true)),
        "\x1b[1;35mNeeds you\x1b[22;39m \x1b[2m(2)\x1b[22;39m"
    );
    assert_eq!(paint(&line, 4, colored(true)), "\x1b[1;35mNee…\x1b[22;39m");
    assert_eq!(
        paint(
            &[plain_part("ab"), tone(Tone::Red, "cdef")],
            4,
            colored(true)
        ),
        "ab\x1b[31mc…\x1b[22;39m"
    );
    assert_eq!(
        paint(&[plain_part("ab"), tone(Tone::Red, "")], 6, colored(true)),
        "ab"
    );
    assert!(!paint(&[tone(Tone::Bold, "x")], 6, colored(true)).contains("7m"));
}

// it: wants color only on a terminal without NO_COLOR, and not on a dumb one
#[test]
fn wants_color_only_on_a_plain_terminal() {
    assert!(color_wanted(true, &env_of(&[])));
    assert!(color_wanted(true, &env_of(&[("NO_COLOR", "")])));
    assert!(!color_wanted(true, &env_of(&[("NO_COLOR", "1")])));
    assert!(!color_wanted(true, &env_of(&[("TERM", "dumb")])));
    assert!(!color_wanted(false, &env_of(&[])));
    // `colorWanted({}, {})`: a stream with no isTTY flag is not a terminal.
    assert!(!color_wanted(false, &env_of(&[])));
}

const TONES: [Tone; 9] = [
    Tone::Title,
    Tone::Bold,
    Tone::Dim,
    Tone::Alert,
    Tone::Red,
    Tone::Yellow,
    Tone::Green,
    Tone::Cyan,
    Tone::Primary,
];

fn cells(backend: &mut FleetBackend, cells: &[(u16, u16, Cell)]) -> String {
    backend
        .draw(cells.iter().map(|(x, y, cell)| (*x, *y, cell)))
        .expect("draw");
    backend.take()
}

fn cell(symbol: &'static str, tone: Option<Tone>, mode: ColorMode) -> Cell {
    let mut cell = Cell::new(symbol);
    if let Some(tone) = tone {
        cell.set_style(style_of(tone, mode));
    }
    cell
}

// it: the backend turns the style of a tone back into the codes paint writes, in 16 colors and in truecolor, and none without color
#[test]
fn writes_the_codes_of_each_tone() {
    for (mode, truecolor) in [(ColorMode::Ansi16, false), (ColorMode::True, true)] {
        for tone_name in TONES {
            let painted = paint(
                &[tone(tone_name, "x")],
                5,
                PaintOptions {
                    color: true,
                    truecolor,
                },
            );
            let code = painted
                .strip_prefix("\u{1b}[")
                .and_then(|rest| rest.split('m').next())
                .expect("a code")
                .to_string();
            let mut backend = FleetBackend::new(mode, Size::new(10, 2));
            let out = cells(&mut backend, &[(0, 0, cell("x", Some(tone_name), mode))]);
            assert_eq!(
                out,
                format!("\u{1b}[?2026h\u{1b}[1;1H\u{1b}[{code}mx\u{1b}[0m\u{1b}[?2026l"),
                "{tone_name:?} {mode:?}"
            );
        }
    }
    let mut backend = FleetBackend::new(ColorMode::None, Size::new(10, 2));
    let out = cells(
        &mut backend,
        &[(0, 0, cell("x", Some(Tone::Alert), ColorMode::Ansi16))],
    );
    assert_eq!(out, "\u{1b}[?2026h\u{1b}[1;1Hx\u{1b}[?2026l");
}

// it: the backend moves the cursor only before a cell that does not follow the last one, and after any non-ASCII symbol
#[test]
fn moves_the_cursor_after_a_wide_or_emoji_cell() {
    let mut backend = FleetBackend::new(ColorMode::None, Size::new(10, 2));
    let plain = Cell::new("a");
    let out = cells(
        &mut backend,
        &[
            (0, 0, plain.clone()),
            (1, 0, plain.clone()),
            (2, 0, Cell::new("漢")),
            (4, 0, plain.clone()),
            (5, 0, Cell::new("😀")),
            (7, 0, plain.clone()),
            (8, 0, Cell::new("é")),
            (9, 0, plain.clone()),
            (0, 1, plain),
        ],
    );
    assert_eq!(
        out,
        "\u{1b}[?2026h\u{1b}[1;1Haa漢\u{1b}[1;5Ha😀\u{1b}[1;8Haé\u{1b}[1;10Ha\u{1b}[2;1Ha\u{1b}[?2026l"
    );
    let mut backend = FleetBackend::new(ColorMode::None, Size::new(10, 2));
    let out = cells(
        &mut backend,
        &[(0, 0, Cell::new("e\u{301}")), (1, 0, Cell::new("X"))],
    );
    assert_eq!(
        out,
        "\u{1b}[?2026h\u{1b}[1;1He\u{301}\u{1b}[1;2HX\u{1b}[?2026l"
    );
    let mut backend = FleetBackend::new(ColorMode::None, Size::new(10, 2));
    backend.clear().expect("clear");
    assert_eq!(backend.take(), "\u{1b}[?2026h\u{1b}[2J\u{1b}[?2026l");
}

// it: reveals a cluster fleet and ratatui measure differently, and keeps one they agree on
#[test]
fn reveals_a_cluster_the_widths_disagree_on() {
    assert!(!agrees("\u{17d8}"));
    assert_eq!(visible("a\u{17d8}b"), "a\\u{17d8}b");
    assert_eq!(visible("\u{1f46a}\u{1f3fb}X"), "\\u{1f46a}\\u{1f3fb}X");
    assert_eq!(visible("\u{301}x"), "\\u{301}x");
    assert_eq!(visible("e\u{301}x"), "e\u{301}x");
    assert_eq!(visible("漢字😀"), "漢字😀");
}

#[test]
fn fast_paths_match_box_drawing_and_printable_ascii_widths() {
    let mark = regex::Regex::new(r"^[\p{Mn}\p{Me}]$").expect("mark");
    let emoji = regex::Regex::new(r"^\p{Emoji_Presentation}$").expect("emoji");
    let control = regex::Regex::new(r"[\p{Cc}\p{Cf}]").expect("control");
    for point in 0x20u32..=0x7eu32 {
        let ch = char::from_u32(point).expect("ascii");
        let text = ch.to_string();
        assert!(!control.is_match(&text));
        assert_eq!(columns(ch), 1);
        assert_eq!(visible(&text), text);
    }
    for point in 0x2500u32..=0x259fu32 {
        let ch = char::from_u32(point).expect("box/block");
        let text = ch.to_string();
        assert!(!mark.is_match(&text), "U+{point:04X}");
        assert!(!emoji.is_match(&text), "U+{point:04X}");
        assert_eq!(columns(ch), 1, "U+{point:04X}");
    }
}

#[test]
fn unchanged_frames_emit_no_synchronized_update() {
    let mut backend = FleetBackend::new(ColorMode::None, Size::new(10, 2));
    assert!(backend.take().is_empty());
    assert!(!cells(&mut backend, &[(0, 0, Cell::new("x"))]).is_empty());
    assert!(backend.take().is_empty());
}
