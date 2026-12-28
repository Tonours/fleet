//! Port of `test/board-detail.test.ts`.
//!
//! Differences: Rust strings hold no lone surrogate, so the corpus sample
//! `"lone \ud800 surrogate \udfff"` is left out; a TS `args: undefined` is
//! `null` (the daemon never sends it).

use fleet::board::detail::{DetailOptions, overflows, render_detail, tail, wrap};
use fleet::board::markdown::highlight;
use fleet::board::model::BoardItem;
use fleet::board::style::{PaintOptions, Part, Tone, paint, plain, tone, visible, width};
use fleet::json::js_stringify;
use regex::Regex;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;
use std::time::Duration;
use unicode_width::UnicodeWidthStr;

const AT: &str = "2026-10-17T10:00:00.000Z";

static GUTTER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)^ *(\d+|↪)? ▏(.*)$").expect("valid pattern"));
static KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_.-]*").expect("valid pattern"));
static COUNT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+ l").expect("valid pattern"));
static STYLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\p{Cc}\[[0-9;]*m").expect("valid pattern"));
static ESCAPE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\\u\{([0-9a-f]+)\}").expect("valid pattern"));
static JSON_ESCAPE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\\\\|\\u\{([0-9a-f]+)\}").expect("valid pattern"));
static CONTROLS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{Cc}\p{Cf}]").expect("valid pattern"));

/// The CPU time of this thread, which a busy machine does not stretch.
fn cpu_time() -> Duration {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    let read = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) };
    assert_eq!(read, 0, "read the CPU clock");
    Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
}

fn merged(mut base: Value, over: Value) -> Value {
    if let (Some(base), Some(over)) = (base.as_object_mut(), over.as_object()) {
        for (key, value) in over {
            base.insert(key.clone(), value.clone());
        }
    }
    base
}

fn proposal(over: Value) -> Value {
    json!({
        "kind": "proposal",
        "proposal": merged(
            json!({
                "id": "P1",
                "agent": "alpha",
                "project": null,
                "tool": "gh.comment",
                "args": { "repo": "o/r", "body": "LGTM" },
                "summary": "Post LGTM",
                "preconditions": [],
                "status": "pending",
                "createdAt": AT,
                "expiresAt": "2026-10-17T10:30:00.000Z",
                "decision": null,
                "attempts": 0,
                "externalRef": null,
                "settledAt": null,
                "failure": null,
            }),
            over,
        ),
    })
}

fn question(over: Value) -> Value {
    json!({
        "kind": "question",
        "question": merged(
            json!({
                "id": "Q1",
                "from": { "agent": "beta" },
                "project": null,
                "text": "Which base?\nmain or next",
                "options": [
                    { "key": "1a", "label": "main" },
                    { "key": "2", "label": "next" },
                ],
                "status": "open",
                "createdAt": AT,
                "answer": null,
            }),
            over,
        ),
    })
}

fn item(value: &Value) -> BoardItem {
    BoardItem::from_value(value.clone()).expect("a board item")
}

fn nest(depth: usize) -> Value {
    let mut value = json!(1);
    for _ in 0..depth {
        value = Value::Array(vec![value]);
    }
    value
}

fn paris(width: i64) -> DetailOptions {
    DetailOptions {
        width,
        timezone: "Europe/Paris".to_string(),
    }
}

fn utc(width: i64) -> DetailOptions {
    DetailOptions {
        width,
        timezone: "UTC".to_string(),
    }
}

fn colored() -> PaintOptions {
    PaintOptions {
        color: true,
        ..PaintOptions::default()
    }
}

fn rows_of(value: &Value, options: &DetailOptions) -> Vec<Vec<Part>> {
    render_detail(&item(value), options).expect("render")
}

fn shown_in(value: &Value, room: i64) -> Vec<String> {
    rows_of(value, &paris(room))
        .iter()
        .map(|row| {
            let painted = paint(row, room, colored());
            STYLE
                .replace_all(&painted, "")
                .trim_end_matches(' ')
                .to_string()
        })
        .collect()
}

fn shown(value: &Value) -> Vec<String> {
    shown_in(value, 80)
}

fn strs(rows: &[&str]) -> Vec<String> {
    rows.iter().map(|row| (*row).to_string()).collect()
}

fn plain_part(text: &str) -> Part {
    Part::Plain(text.to_string())
}

fn argument_lines(rows: &[String]) -> Vec<String> {
    let from = rows
        .iter()
        .position(|row| row == "arguments:")
        .expect("title")
        + 1;
    let to = rows
        .iter()
        .position(|row| row == "preconditions:")
        .expect("preconditions");
    rows[from..to].to_vec()
}

fn code_of(hex: &str, all: &str) -> String {
    u32::from_str_radix(hex, 16)
        .ok()
        .and_then(char::from_u32)
        .map_or_else(|| all.to_string(), |char| char.to_string())
}

fn unraw(text: &str) -> String {
    ESCAPE
        .replace_all(text, |captures: &regex::Captures<'_>| {
            code_of(&captures[1], &captures[0])
        })
        .into_owned()
}

fn unjson(text: &str) -> String {
    JSON_ESCAPE
        .replace_all(text, |captures: &regex::Captures<'_>| {
            match captures.get(1) {
                None => captures[0].to_string(),
                Some(hex) => code_of(hex.as_str(), &captures[0]),
            }
        })
        .into_owned()
}

fn joined(rows: &[String]) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for row in rows {
        let found = GUTTER
            .captures(row)
            .unwrap_or_else(|| panic!("not a block row: {row}"));
        let rest = found.get(2).map_or("", |rest| rest.as_str());
        if found.get(1).map(|label| label.as_str()) == Some("↪") {
            let last = lines.pop().unwrap_or_else(|| "?".to_string());
            lines.push(format!("{last}{rest}"));
        } else {
            lines.push(rest.to_string());
        }
    }
    lines
}

fn block_at(rows: &[String], from: usize) -> Vec<String> {
    let start = rows
        .iter()
        .enumerate()
        .position(|(at, row)| at >= from && GUTTER.is_match(row))
        .expect("a block");
    let end = rows
        .iter()
        .enumerate()
        .position(|(at, row)| at > start && !GUTTER.is_match(row))
        .unwrap_or(rows.len());
    rows[start..end].to_vec()
}

fn quoted_key(row: &str) -> String {
    let chars: Vec<char> = row.chars().collect();
    let mut at = 1;
    while at < chars.len() {
        if chars[at] == '\\' {
            at += 1;
        } else if chars[at] == '"' {
            return chars[..=at].iter().collect();
        }
        at += 1;
    }
    panic!("no key in {row}");
}

fn parse(text: &str) -> Value {
    serde_json::from_str(&unjson(text)).unwrap_or_else(|error| panic!("{error}: {text}"))
}

fn arguments_of(rows: &[String]) -> Value {
    let title = rows
        .iter()
        .position(|row| row.starts_with("arguments"))
        .expect("title");
    let from = rows
        .iter()
        .enumerate()
        .position(|(at, row)| at > title && row.starts_with("  "))
        .expect("arguments");
    let to = rows
        .iter()
        .position(|row| row == "preconditions:")
        .expect("preconditions");
    let lines = &rows[from..to];
    if lines.first().is_some_and(|line| GUTTER.is_match(line)) {
        return parse(&joined(lines).join("\n"));
    }
    let mut args = Map::new();
    let mut at = 0;
    while at < lines.len() {
        let row: String = lines[at].chars().skip(2).collect();
        let quoted = row.starts_with('"');
        let key = if quoted {
            quoted_key(&row)
        } else {
            KEY.find(&row)
                .map_or_else(String::new, |found| found.as_str().to_string())
        };
        let rest: String = row
            .chars()
            .skip(key.chars().count())
            .collect::<String>()
            .trim_start()
            .to_string();
        let mut block: Vec<String> = Vec::new();
        at += 1;
        while at < lines.len() && GUTTER.is_match(&lines[at]) {
            block.push(lines[at].clone());
            at += 1;
        }
        let name = if quoted {
            match parse(&key) {
                Value::String(name) => name,
                other => panic!("not a key: {other}"),
            }
        } else {
            key
        };
        let value = if block.is_empty() {
            parse(&rest)
        } else if COUNT.is_match(&rest) {
            Value::String(
                joined(&block)
                    .iter()
                    .map(|line| unraw(line))
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        } else {
            parse(&joined(&block).join("\n"))
        };
        args.insert(name, value);
    }
    Value::Object(args)
}

fn corpus() -> Vec<String> {
    [
        "## Heading with `code` and **bold**",
        "```ts",
        "const x = 1;",
        "~~~",
        "> a quote",
        "- a list item",
        "12. a numbered item",
        "controls \u{0}\u{7}\u{1b}[2J\u{7f}\u{85} end",
        "bidi \u{202e}\u{2066}\u{200f}\u{61c} end",
        "line sep \u{2028} para sep \u{2029} end",
        "cgj \u{34f} vs1 \u{fe00} vs16 \u{2764}\u{fe0f}",
        "nbsp\u{a0}ideo\u{3000}braille\u{2800}figure\u{2007}end",
        "wide \u{6f22}\u{5b57}\u{30ab}\u{30ca}\u{d55c}\u{ad6d}\u{c5b4} \u{ff46}\u{ff55}\u{ff4c}\u{ff4c}",
        "combining e\u{301} a\u{308} \u{301} start",
        "emoji \u{1f600} \u{2705} \u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467} 1\u{fe0f}\u{20e3}",
        "crlf\u{d}",
        "tab\u{9}here\u{9}and\u{9}",
        "trailing spaces   ",
        "                                        forty-space indent",
        "literal \\u{41} and \\\\u{42} and \\u{ and \\ and \u{b7}",
        "",
        "tag \u{e0041}\u{e007f} end",
        "soft hyphen \u{ad} zwsp \u{200b} bom \u{feff}",
        "private \u{e000} nonchar \u{ffff} unassigned \u{40000} end",
    ]
    .iter()
    .map(|text| (*text).to_string())
    .collect()
}

fn texts() -> Vec<String> {
    let all = corpus();
    let mut texts = vec![
        all.join("\n"),
        "\n".to_string(),
        "a\n".to_string(),
        "\n\nb\n\n".to_string(),
    ];
    texts.extend(all.iter().map(|sample| format!("{sample}\n{sample}")));
    texts
}

fn edges(room: usize) -> Vec<String> {
    let mut out = Vec::new();
    for count in [room - 2, room - 1, room, room + 1, room + 2] {
        let a = "a".repeat(count);
        let space = " ".repeat(count);
        out.push(format!("{a} b\nz"));
        out.push(format!("{a}   b\nz"));
        out.push(format!("{a}漢b\nz"));
        out.push(format!("{a}\u{202e}b\nz"));
        out.push(format!("{a}éb\nz"));
        out.push(format!("{a} \nz"));
        out.push(format!("{space}b\nz"));
        out.push(format!("{}b\nz", " ".repeat(3 * count)));
        out.push(format!("a b{space}c\nz"));
    }
    out
}

fn label(room: i64, text: &str) -> String {
    format!("{room} {}", js_stringify(&Value::String(text.to_string())))
}

// it: shows a proposal's tool, target, arguments as key and value lines and preconditions with the summary as a labelled header
#[test]
fn shows_a_proposal() {
    assert_eq!(
        shown(&proposal(json!({}))),
        strs(&[
            "proposal P1 · gh.comment · pending",
            "agent alpha · project - · expires 17 Oct, 12:30 · attempts 0",
            "summary (the agent's words, not checked): Post LGTM",
            "arguments:",
            "  repo  \"o/r\"",
            "  body  \"LGTM\"",
            "preconditions:",
            "  none",
        ])
    );
    let sha = "a".repeat(40);
    let full = proposal(json!({
        "project": "p1",
        "args": null,
        "status": "failed",
        "attempts": 2,
        "preconditions": [
            { "kind": "pr-head", "repo": "o/r", "number": 4, "sha": sha },
            { "kind": "pr-open", "repo": "o/r", "number": 4 },
            { "kind": "ticket-updated", "key": "FA-1", "updatedAt": "2026-10-16T08:00:00Z" },
        ],
        "decision": { "at": AT, "via": "board", "reason": "style", "note": "tone" },
        "externalRef": "https://x/1",
        "failure": "precondition pr-head failed",
    }));
    assert_eq!(
        shown(&full),
        vec![
            "proposal P1 · gh.comment · failed".to_string(),
            "agent alpha · project p1 · expires 17 Oct, 12:30 · attempts 2".to_string(),
            "summary (the agent's words, not checked): Post LGTM".to_string(),
            "arguments:".to_string(),
            "  1 ▏null".to_string(),
            "preconditions:".to_string(),
            format!("  pr-head o/r#4 at {sha}"),
            "  pr-open o/r#4".to_string(),
            "  ticket-updated FA-1 at 2026-10-16T08:00:00Z".to_string(),
            "decision board at 12:00 · reason style · note tone".to_string(),
            "external ref https://x/1".to_string(),
            "failure precondition pr-head failed".to_string(),
        ]
    );
    let cli = shown(&proposal(json!({ "decision": { "at": AT, "via": "cli" } })));
    assert!(cli.contains(&"decision cli at 12:00".to_string()));
}

// it: shows a question's whole text as a block, its options with bold keys or that a text is expected, and its answer
#[test]
fn shows_a_question() {
    assert_eq!(
        shown(&question(json!({}))),
        strs(&[
            "question Q1 · from beta · open",
            "  ▏Which base?",
            "  ▏main or next",
            "options:",
            "  1a  main",
            "  2  next",
        ])
    );
    assert_eq!(
        rows_of(&question(json!({})), &paris(80))[4],
        vec![
            plain_part("  "),
            tone(Tone::Bold, "1a"),
            plain_part("  main")
        ]
    );
    let free = shown(&question(json!({
        "options": [],
        "status": "answered",
        "answer": { "text": "use \"next\"", "at": AT },
    })));
    assert_eq!(
        free[free.len() - 3..],
        strs(&[
            "options:",
            "  none, answer with a text",
            "answer \"use \\\"next\\\"\" at 12:00",
        ])
    );
    assert_eq!(
        shown(&question(json!({ "recommended": "2" })))
            .last()
            .map(String::as_str),
        Some("recommended 2")
    );
    let advised = shown(&question(json!({
        "options": [],
        "recommendedText": "Wait\n\nthen ship",
    })));
    assert_eq!(
        advised[advised.len() - 4..],
        strs(&["recommended:", "  ▏Wait", "  ▏", "  ▏then ship"])
    );
    let keyed = shown(&question(
        json!({ "status": "answered", "answer": { "key": "2", "at": AT } }),
    ));
    assert_eq!(keyed.last().map(String::as_str), Some("answer 2 at 12:00"));
    let empty = shown(&question(json!({ "answer": { "at": AT } })));
    assert_eq!(
        empty.last().map(String::as_str),
        Some("answer \"\" at 12:00")
    );
}

// it: paints the header, arguments:, options: and preconditions: lines without any style
#[test]
fn paints_label_lines_without_style() {
    let painted = |value: &Value| -> Vec<String> {
        rows_of(value, &paris(80))
            .iter()
            .map(|row| paint(row, 80, colored()))
            .collect()
    };
    let rows = painted(&proposal(json!({})));
    assert_eq!(rows[0], "proposal P1 · gh.comment · pending");
    assert!(rows.contains(&"arguments:".to_string()));
    assert!(rows.contains(&"preconditions:".to_string()));
    let asked = painted(&question(json!({})));
    assert_eq!(asked[0], "question Q1 · from beta · open");
    assert!(asked.contains(&"options:".to_string()));
}

// it: names a thread asker by its display label and falls back to the stored asker
#[test]
fn names_a_thread_asker_by_its_display_label() {
    let labelled = question(json!({ "from": { "thread": "t1" }, "asker": "p1/login" }));
    assert_eq!(
        shown_in(&labelled, 80)[0],
        "question Q1 · from p1/login · open"
    );
    let bare = question(json!({ "from": { "thread": "t1" } }));
    assert_eq!(shown_in(&bare, 80)[0], "question Q1 · from t1 · open");
}

// it: shows hidden characters as bold red escapes on every line, a newline of a plain line too, and a long value as a whole block
#[test]
fn shows_hidden_characters_as_escapes() {
    // A value nested 5000 levels deep recurses past the default test stack.
    let worker = std::thread::Builder::new()
        .stack_size(512 * 1024 * 1024)
        .spawn(shows_hidden_characters)
        .expect("spawn");
    worker.join().expect("the checks pass");
}

fn shows_hidden_characters() {
    assert_eq!(
        visible("a\u{202e}b\u{1b}[2Jc\u{7}"),
        "a\\u{202e}b\\u{1b}[2Jc\\u{7}"
    );
    let value = proposal(json!({
        "summary": "Post \u{202e}MTGL",
        "args": { "body": "ok\u{202e}done" },
        "preconditions": [
            { "kind": "ticket-updated", "key": "K\u{1b}[31m", "updatedAt": "t" },
        ],
        "failure": "boom\u{1b}]0;x\u{7}",
        "decision": { "at": AT, "via": "board", "note": "a\nb" },
    }));
    let lines = shown(&value);
    let has = |text: &str| assert!(lines.contains(&text.to_string()), "{text}");
    has("summary (the agent's words, not checked): Post \\u{202e}MTGL");
    has("  body  \"ok\\u{202e}done\"");
    has("  ticket-updated K\\u{1b}[31m at t");
    has("decision board at 12:00 · note a\\u{a}b");
    has("failure boom\\u{1b}]0;x\\u{7}");
    let odd = shown(&proposal(
        json!({ "args": { "body": "a\u{e000}b\u{ffff}c\u{40000}" } }),
    ));
    assert!(odd.contains(&"  body  \"a\\u{e000}b\\u{ffff}c\\u{40000}\"".to_string()));
    assert!(!CONTROLS.is_match(&lines.join("")));
    let alerts: Vec<String> = rows_of(&value, &paris(80))
        .into_iter()
        .flatten()
        .filter_map(|part| match part {
            Part::Tone(Tone::Alert, text) => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(
        alerts,
        strs(&[
            "\\u{202e}",
            "\\u{202e}",
            "\\u{1b}",
            "\\u{a}",
            "\\u{1b}",
            "\\u{7}"
        ])
    );
    let crlf = shown(&question(json!({ "text": "line\r\nnext\u{2066}" })));
    assert_eq!(crlf[1..3], strs(&["  ▏line\\u{d}", "  ▏next\\u{2066}"]));

    let long = shown_in(
        &proposal(json!({ "args": { "body": "é".repeat(10_000) } })),
        100,
    );
    assert!(long.iter().all(|row| width(row) <= 100));
    assert_eq!(long[4], "  body");
    assert_eq!(long[5], format!("    1 ▏\"{}", "é".repeat(92)));
    assert_eq!(long[6], format!("    ↪ ▏{}", "é".repeat(93)));
    assert_eq!(arguments_of(&long), json!({ "body": "é".repeat(10_000) }));
    assert!(long[1].contains("expires 17 Oct, 12:30"));

    let nested = shown(&proposal(json!({ "args": { "a": nest(31) } })));
    assert_eq!(
        nested[3..5],
        vec![
            "arguments:".to_string(),
            format!("  a  {}", js_stringify(&nest(31)))
        ]
    );
    let deep = shown(&proposal(json!({ "args": nest(5000) })));
    assert_eq!(
        deep[3],
        "arguments (compact, nested deeper than 32 levels):"
    );
    assert_eq!(joined(&block_at(&deep, 4)), vec![js_stringify(&nest(5000))]);
}

// it: wraps and takes a tail by display columns, a wide character counting two and an arrow one
#[test]
fn wraps_and_tails_by_columns() {
    assert_eq!(wrap("漢字漢字漢", 4), strs(&["漢字", "漢字", "漢"]));
    assert_eq!(wrap("a→b■c", 2), strs(&["a→", "b■", "c"]));
    assert_eq!(tail("x→漢", 3), "→漢");
    assert_eq!(wrap("a漢b", 2), strs(&["a", "漢", "b"]));
    assert_eq!(wrap("漢", 1), strs(&["漢"]));
    assert_eq!(tail("ab漢字", 5), "b漢字");
    assert_eq!(tail("漢字", 3), "字");
    assert_eq!(tail("", 3), "");
}

// it: wraps by code points and keeps an empty line
#[test]
fn wraps_by_code_points() {
    assert_eq!(wrap("", 3), strs(&[""]));
    assert_eq!(wrap("ééééé", 2), strs(&["éé", "éé", "é"]));
    assert_eq!(wrap("abc", 0), strs(&["a", "b", "c"]));
}

// it: wraps a plain line after its last space, at the column inside a word, never at its indent, and lets the space at a break go
#[test]
fn wraps_a_plain_line_after_its_last_space() {
    assert_eq!(
        wrap("approve fake.post P1 with these arguments? y confirms", 20),
        strs(&[
            "approve fake.post P1",
            "with these ",
            "arguments? y ",
            "confirms",
        ])
    );
    assert_eq!(wrap("    abcdefgh", 6), strs(&["    ab", "cdefgh"]));
    assert_eq!(wrap("ab  cd", 3), strs(&["ab ", "cd"]));
    assert_eq!(wrap("answer: ", 20), strs(&["answer: "]));
}

// it: gives back every raw block, JSON value, quoted key and question text from the painted rows at 20, 60 and 132 columns, no row wider than the pane
#[test]
fn gives_back_every_value_from_the_painted_rows() {
    let body_line = Regex::new(r"^ {2}body {2}\d+ l").expect("valid pattern");
    for room in [20i64, 60, 132] {
        let mut samples = texts();
        samples.extend(edges(room as usize - 7));
        for text in &samples {
            let rows = shown_in(&proposal(json!({ "args": { "body": text } })), room);
            let name = label(room, text);
            assert!(rows.iter().all(|row| width(row) <= room as usize), "{name}");
            let first = argument_lines(&rows).into_iter().next().unwrap_or_default();
            assert!(body_line.is_match(&first), "{name}");
            assert_eq!(arguments_of(&rows), json!({ "body": text }), "{name}");
            let asked = shown_in(&question(json!({ "text": text })), room);
            let back: Vec<String> = joined(&block_at(&asked, 1))
                .iter()
                .map(|line| unraw(line))
                .collect();
            assert_eq!(back.join("\n"), *text, "{name}");
        }
        let mut every = corpus();
        every.extend(texts());
        for sample in &every {
            let name = label(room, sample);
            let mut args = Map::new();
            args.insert("value".to_string(), json!(sample));
            args.insert(
                "list".to_string(),
                json!([sample, { "inner": sample, "n": 1.5, "ok": true, "none": null }]),
            );
            args.insert(sample.clone(), json!(sample));
            let args = Value::Object(args);
            let rows = shown_in(&proposal(json!({ "args": args })), room);
            assert!(rows.iter().all(|row| width(row) <= room as usize), "{name}");
            assert_eq!(arguments_of(&rows), args, "{name}");
            for whole in [json!([sample]), json!(sample)] {
                assert_eq!(
                    arguments_of(&shown_in(&proposal(json!({ "args": whole })), room)),
                    whole,
                    "{name}"
                );
            }
            let asked = shown_in(&question(json!({ "text": sample })), room);
            let back: Vec<String> = joined(&block_at(&asked, 1))
                .iter()
                .map(|line| unraw(line))
                .collect();
            assert_eq!(back.join("\n"), *sample, "{name}");
        }
    }
}

// it: shows a multi-line string as a numbered raw block under its key, a value too wide for its row as a JSON block, and the rest inline
#[test]
fn shows_multi_line_and_wide_values() {
    let rows = shown_in(
        &proposal(json!({
            "args": { "short": "abc", "long": "y".repeat(100), "text": "a\nb" },
        })),
        60,
    );
    assert_eq!(
        rows[3..11],
        vec![
            "arguments:".to_string(),
            "  short  \"abc\"".to_string(),
            "  long".to_string(),
            format!("    1 ▏\"{}", "y".repeat(52)),
            format!("    ↪ ▏{}\"", "y".repeat(48)),
            "  text   2 lines · 3 characters".to_string(),
            "    1 ▏a".to_string(),
            "    2 ▏b".to_string(),
        ]
    );
    assert_eq!(
        shown(&proposal(json!({ "args": { "text": "\n" } })))[4],
        "  text  2 lines · 1 character"
    );
    let styled = rows_of(&proposal(json!({ "args": { "text": "a\nb" } })), &paris(80));
    assert_eq!(
        styled[4..6],
        vec![
            vec![
                plain_part("  "),
                plain_part("text"),
                plain_part("  "),
                tone(Tone::Dim, "2 lines · 3 characters"),
            ],
            vec![plain_part("    "), tone(Tone::Dim, "1 ▏"), plain_part("a")],
        ]
    );
}

// it: numbers each source line with a gutter as wide as the last number, marks a soft-wrap row with a dim arrow, and moves an escape whole to the next row
#[test]
fn numbers_source_lines_and_marks_soft_wraps() {
    let lines = |count: usize| {
        (0..count)
            .map(|at| format!("line {}", at + 1))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let ten = shown(&proposal(json!({ "args": { "body": lines(10) } })));
    assert_eq!(
        ten[4..6],
        vec![
            format!(
                "  body  10 lines · {} characters",
                lines(10).chars().count()
            ),
            "     1 ▏line 1".to_string(),
        ]
    );
    assert_eq!(ten[14], "    10 ▏line 10");
    let hundred = shown(&proposal(json!({ "args": { "body": lines(100) } })));
    assert_eq!(hundred[5], "      1 ▏line 1");
    assert_eq!(hundred[104], "    100 ▏line 100");

    let body = format!("{}\u{202e}b\n{}", "a".repeat(20), "c".repeat(30));
    let narrow = rows_of(&proposal(json!({ "args": { "body": body } })), &utc(30));
    let title = narrow
        .iter()
        .position(|row| plain(row) == "arguments:")
        .expect("title");
    let start = title + 2;
    let shown_rows: Vec<String> = narrow[start..start + 4]
        .iter()
        .map(|row| plain(row))
        .collect();
    assert_eq!(
        shown_rows,
        vec![
            format!("    1 ▏{}", "a".repeat(20)),
            "    ↪ ▏\\u{202e}b".to_string(),
            format!("    2 ▏{}", "c".repeat(23)),
            format!("    ↪ ▏{}", "c".repeat(7)),
        ]
    );
    assert_eq!(
        narrow[start + 1],
        vec![
            plain_part("    "),
            tone(Tone::Dim, "↪ ▏"),
            tone(Tone::Alert, "\\u{202e}"),
            plain_part("b"),
        ]
    );
}

// it: breaks a block row before its last run of spaces, so a wrapped space starts the next row, and ends a row made only of spaces with an escaped one
#[test]
fn breaks_a_block_row_before_its_spaces() {
    let rows = shown_in(
        &proposal(json!({
            "args": { "body": format!("{}  bb\n{}x", "a".repeat(20), " ".repeat(30)) },
        })),
        30,
    );
    assert_eq!(
        argument_lines(&rows)[1..],
        vec![
            format!("    1 ▏{}", "a".repeat(20)),
            "    ↪ ▏  bb".to_string(),
            format!("    2 ▏{}\\u{{20}}", " ".repeat(17)),
            format!("    ↪ ▏{}x", " ".repeat(12)),
        ]
    );
}

// it: shows a key bare when it is a plain name and JSON-quoted otherwise, aligns the values, and falls back to one JSON block when a key leaves under 10 columns
#[test]
fn shows_keys_bare_or_quoted_and_aligns_values() {
    let args = json!({
        "repo": "o/r",
        "odd key": 1,
        "": 2,
        "a\u{202e}b": 3,
        "ok.key-1_x": 4,
        "9lives": 5,
    });
    assert_eq!(
        shown(&proposal(json!({ "args": args })))[4..10],
        vec![
            format!("  repo{}\"o/r\"", " ".repeat(10)),
            format!("  \"odd key\"{}1", " ".repeat(5)),
            format!("  \"\"{}2", " ".repeat(12)),
            "  \"a\\u{202e}b\"  3".to_string(),
            format!("  ok.key-1_x{}4", " ".repeat(4)),
            format!("  \"9lives\"{}5", " ".repeat(6)),
        ]
    );
    let wide = json!({ "k".repeat(40): 1, "b": "x" });
    assert_eq!(
        argument_lines(&shown_in(&proposal(json!({ "args": wide })), 54)),
        vec![
            format!("  {}  1", "k".repeat(40)),
            format!("  b{}\"x\"", " ".repeat(41)),
        ]
    );
    let fallback = shown_in(&proposal(json!({ "args": wide })), 53);
    assert_eq!(
        argument_lines(&fallback),
        vec![
            "  1 ▏{".to_string(),
            format!("  2 ▏  \"{}\": 1,", "k".repeat(40)),
            "  3 ▏  \"b\": \"x\"".to_string(),
            "  4 ▏}".to_string(),
        ]
    );
    assert_eq!(arguments_of(&fallback), wide);
}

// it: shows other arguments as one JSON block: an array, a string, a number, null and an empty object
#[test]
fn shows_other_arguments_as_one_json_block() {
    let block = |args: Value| {
        let rows = shown(&proposal(json!({ "args": args })));
        rows[4..rows.len() - 2].to_vec()
    };
    assert_eq!(
        block(json!([1, 2])),
        strs(&["  1 ▏[", "  2 ▏  1,", "  3 ▏  2", "  4 ▏]"])
    );
    assert_eq!(block(json!("text")), strs(&["  1 ▏\"text\""]));
    assert_eq!(block(json!(3)), strs(&["  1 ▏3"]));
    assert_eq!(block(Value::Null), strs(&["  1 ▏null"]));
    assert_eq!(block(json!({})), strs(&["  1 ▏{}"]));
}

// it: puts a unit wider than its row alone on it, which only happens at very small widths
#[test]
fn puts_a_wide_unit_alone_on_its_row() {
    let value = proposal(json!({ "args": { "body": "a\u{202e}\nb" } }));
    let rows = |room: i64| -> Vec<String> {
        rows_of(&value, &utc(room))
            .iter()
            .map(|row| plain(row))
            .collect()
    };
    assert!(rows(20).iter().all(|row| width(row) <= 20));
    let tight = rows(12);
    assert_eq!(
        tight
            .iter()
            .filter(|row| width(row) > 12)
            .cloned()
            .collect::<Vec<_>>(),
        strs(&["  ↪ ▏\\u{202e}"])
    );
    assert!(!rows(1).is_empty());
}

// it: adds styles only, so every highlighted line joins back to its source
#[test]
fn highlighting_joins_back_to_the_source() {
    let mut lines = corpus();
    lines.extend(
        [
            "```",
            "unclosed `tick",
            "**open bold",
            "* * *",
            "#nospace",
            "   ### three-space heading",
            "    # four-space",
        ]
        .iter()
        .map(|line| (*line).to_string()),
    );
    for text in texts() {
        lines.extend(text.split('\n').map(str::to_string));
    }
    let joined_back: Vec<String> = highlight(&lines).iter().map(|row| plain(row)).collect();
    assert_eq!(joined_back, lines);
    for line in &lines {
        let one = highlight(std::slice::from_ref(line));
        assert_eq!(plain(&one[0]), *line);
    }
}

// it: colors fences and their code, headings, quotes, list markers, inline code and bold, and leaves unmatched marks plain
#[test]
fn colors_markdown_marks() {
    let input = |lines: &[&str]| -> Vec<String> { strs(lines) };
    assert_eq!(
        highlight(&input(&[
            "# Title",
            "> quoted",
            "- item `code` and **bold**",
            "  12) step",
            "```ts",
            "# not a heading",
            "",
            "```",
            "after",
        ])),
        vec![
            vec![tone(Tone::Title, "# Title")],
            vec![tone(Tone::Dim, "> quoted")],
            vec![
                tone(Tone::Yellow, "-"),
                plain_part(" "),
                plain_part("item "),
                tone(Tone::Cyan, "`code`"),
                plain_part(" and "),
                tone(Tone::Bold, "**bold**"),
            ],
            vec![
                plain_part("  "),
                tone(Tone::Yellow, "12)"),
                plain_part(" "),
                plain_part("step"),
            ],
            vec![tone(Tone::Dim, "```ts")],
            vec![tone(Tone::Cyan, "# not a heading")],
            vec![tone(Tone::Cyan, "")],
            vec![tone(Tone::Dim, "```")],
            vec![plain_part("after")],
        ]
    );
    assert_eq!(
        highlight(&input(&[
            "``x`",
            "**open",
            "a ** b **",
            "`` a ` b ``",
            "~~~",
            "```",
            "~~~~",
        ])),
        vec![
            vec![plain_part("``x`")],
            vec![plain_part("**open")],
            vec![plain_part("a ** b **")],
            vec![tone(Tone::Cyan, "`` a ` b ``")],
            vec![tone(Tone::Dim, "~~~")],
            vec![tone(Tone::Cyan, "```")],
            vec![tone(Tone::Dim, "~~~~")],
        ]
    );
    assert_eq!(
        highlight(&input(&["-", "  1."])),
        vec![
            vec![tone(Tone::Yellow, "-")],
            vec![plain_part("  "), tone(Tone::Yellow, "1.")],
        ]
    );
}

// it: styles inline code and bold of at most 256 characters, opens no fence on a backtick line with a backtick after its run, and stays fast on a line of unclosed marks
#[test]
fn limits_inline_styles_and_stays_fast() {
    let fit = "x".repeat(256);
    let over = "x".repeat(257);
    assert_eq!(
        highlight(&[format!("**{fit}**"), format!("`{fit}`")]),
        vec![
            vec![tone(Tone::Bold, format!("**{fit}**"))],
            vec![tone(Tone::Cyan, format!("`{fit}`"))],
        ]
    );
    assert_eq!(
        highlight(&[format!("**{over}**"), format!("`{over}`")]),
        vec![
            vec![plain_part(&format!("**{over}**"))],
            vec![plain_part(&format!("`{over}`"))],
        ]
    );
    assert_eq!(
        highlight(&strs(&["```code```", "**next**", "~~~ `x`", "y"])),
        vec![
            vec![tone(Tone::Cyan, "```code```")],
            vec![tone(Tone::Bold, "**next**")],
            vec![tone(Tone::Dim, "~~~ `x`")],
            vec![tone(Tone::Cyan, "y")],
        ]
    );
    assert_eq!(
        highlight(&strs(&[
            "```",
            "body",
            "```\u{a0}",
            "**still code**",
            "``` \t",
            "**after**",
        ])),
        vec![
            vec![tone(Tone::Dim, "```")],
            vec![tone(Tone::Cyan, "body")],
            vec![tone(Tone::Cyan, "```\u{a0}")],
            vec![tone(Tone::Cyan, "**still code**")],
            vec![tone(Tone::Dim, "``` \t")],
            vec![tone(Tone::Bold, "**after**")],
        ]
    );
    assert_eq!(
        highlight(&strs(&["~~~\r", "body\r", "~~~\r", "**after**\r"])),
        vec![
            vec![tone(Tone::Dim, "~~~\r")],
            vec![tone(Tone::Cyan, "body\r")],
            vec![tone(Tone::Dim, "~~~\r")],
            vec![tone(Tone::Bold, "**after**"), plain_part("\r")],
        ]
    );
    let started = cpu_time();
    highlight(&[" **a".repeat(32_760), "`a``".repeat(32_760)]);
    assert!(cpu_time() - started < Duration::from_millis(500));
}

// it: reveals a mark that starts a part and a cluster the widths disagree on, so the rows hold the text whole
#[test]
fn reveals_the_clusters_the_widths_disagree_on() {
    let rows = shown_in(&question(json!({ "text": "a\n\u{301}x" })), 60).join("\n");
    assert!(rows.contains("\\u{301}x"), "{rows}");
    let rows = shown_in(
        &question(json!({ "text": "k\u{1f46a}\u{1f3fb}X e\u{301}" })),
        60,
    )
    .join("\n");
    assert!(rows.contains("k\\u{1f46a}\\u{1f3fb}X e\u{301}"), "{rows}");
}

// it: marks a row as not drawable whole when its text as drawn, clusters the widths disagree on revealed, exceeds the pane
#[test]
fn counts_a_row_by_its_width_as_drawn() {
    // U+17D8 is one column to fleet and wider to unicode-width; a family with a
    // skin tone is the other way round. Both are drawn revealed.
    let khmer = "a\u{17d8}";
    let family = "\u{1f46a}\u{1f3fb}";
    assert!(UnicodeWidthStr::width(khmer) > width(khmer));
    assert!(width(family) > UnicodeWidthStr::width(family));
    for text in [khmer, family] {
        let drawn = width(&visible(text));
        let rows = vec![vec![Part::Plain(text.to_string())]];
        assert!(overflows(&rows, drawn as i64 - 1), "{text}");
        assert!(!overflows(&rows, drawn as i64), "{text}");
    }
    // Wrapping at the space of " \u{301}" leaves the mark alone at a row start.
    let lone = vec![vec![Part::Plain(format!("\u{301}{}", "B".repeat(74)))]];
    assert!(overflows(&lone, 80));
    assert!(!overflows(&lone, 81));
    assert!(!overflows(
        &[vec![Part::Plain("plain".into())], Vec::new()],
        5
    ));
    assert!(overflows(&[vec![Part::Plain("plain".into())]], 4));
}

#[test]
fn ascii_fast_path_and_stack_units_preserve_escapes_and_wrapping() {
    let hidden = Regex::new(
        r"[\p{Cc}\p{Cf}\p{Co}\P{Assigned}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}\x{2800}[\p{Zs}--[ ]]]",
    )
    .expect("hidden");
    for point in 0x20u32..=0x7eu32 {
        let ch = char::from_u32(point).expect("ascii");
        assert!(!hidden.is_match(&ch.to_string()), "U+{point:04X}");
    }
    // Literal `\u{` inside toned markdown and trailing spaces are still escaped in Raw mode.
    let rows = shown_in(&question(json!({ "text": "prefix **\\u{1b}**  " })), 60).join("\n");
    assert!(rows.contains("**\\u{5c}u{1b}**\\u{20}\\u{20}"), "{rows}");
    assert_eq!(tail("abc\\u{1b}", 14), "abc\\u{5c}u{1b}");
    assert_eq!(tail("abc\\u{1b}", 12), "c\\u{5c}u{1b}");
    // Large ASCII wrap stays fast and respects width bounds.
    let big = "word ".repeat(4000);
    let started = cpu_time();
    let wrapped = wrap(&big, 80);
    assert!(cpu_time() - started < Duration::from_millis(500));
    assert!(wrapped.iter().all(|row| width(row) <= 80));
}
