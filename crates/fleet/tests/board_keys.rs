//! Port of `test/board-keys.test.ts`.
//!
//! Differences: the TS `toEqual({ view })` ignores undefined fields, so the
//! Rust expectations spell the whole [`Pressed`] through `only`; a reply
//! error is its message string.

use fleet::board::keys::{
    Call, DetailScreen, Entry, EntryKind, Footer, Frame, Landing, ListScreen, MAX_ANSWER, Pressed,
    Prompt, Read, Screen, View, clamp, footer, gather, held_wait, initial_view, land, let_go,
    mark_read, press, sync, window_size,
};
use serde_json::{Value, json};

const AT: &str = "2026-10-17T10:00:00.000Z";
const WAITING: &str = "waiting for the daemon…";

fn entry(kind: EntryKind, id: &str, name: &str) -> Entry {
    Entry {
        kind,
        id: id.to_string(),
        name: name.to_string(),
        session: None,
        group: match kind {
            EntryKind::Pane => 2,
            EntryKind::Topic => 1,
            _ => 0,
        },
    }
}

fn thread(id: &str, name: &str, session: Option<&str>) -> Entry {
    Entry {
        session: session.map(str::to_string),
        ..entry(EntryKind::Topic, id, name)
    }
}

fn entries() -> Vec<Entry> {
    vec![
        entry(EntryKind::Unknown, "U1", "fake.post"),
        entry(EntryKind::Proposal, "P1", "gh.comment"),
        entry(EntryKind::Question, "Q1", "beta"),
        entry(EntryKind::Blocked, "s1", "ex"),
    ]
}

fn frame() -> Frame {
    Frame {
        entries: entries(),
        lines: 0,
        rows: 24,
        width: 80,
        layout: 1,
        broken: false,
        hidden: None,
        default_action: None,
    }
}

fn lines(lines: i64) -> Frame {
    Frame { lines, ..frame() }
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
                "args": {},
                "summary": "Post LGTM",
                "preconditions": [],
                "status": "pending",
                "createdAt": AT,
                "expiresAt": AT,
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
                "text": "which?",
                "options": [
                    { "key": "1a", "label": "main" },
                    { "key": "2", "label": "next" },
                ],
                "status": "open",
                "createdAt": AT,
                "seen": "S1",
                "answer": null,
            }),
            over,
        ),
    })
}

fn open_call() -> Call {
    Call {
        method: "item",
        params: json!({}),
        landing: Landing::Open,
    }
}

fn landed_view(item: Value) -> View {
    let start = View {
        busy: true,
        ..initial_view()
    };
    land(&start, &open_call(), Ok(item)).expect("land").view
}

fn landed(item: Value) -> View {
    landed_view(item)
}

fn opened_at(item: Value, at: &Frame) -> View {
    mark_read(&clamp(&landed(item), at), at)
}

fn opened(item: Value, count: i64) -> View {
    opened_at(item, &lines(count))
}

fn viewed(start: &View, sequence: &[&str], at: &Frame) -> View {
    let mut view = start.clone();
    for key in sequence {
        view = mark_read(&press(&view, key, at).view, at);
    }
    view
}

fn keys(start: &View, sequence: &[&str], at: &Frame) -> (View, Vec<Pressed>) {
    let mut view = start.clone();
    let mut results = Vec::new();
    for key in sequence {
        let pressed = press(&view, key, at);
        view = pressed.view.clone();
        results.push(pressed);
    }
    (view, results)
}

fn only(view: View) -> Pressed {
    Pressed {
        view,
        call: None,
        refresh: false,
        quit: false,
    }
}

fn detail(view: &View) -> &DetailScreen {
    match &view.screen {
        Screen::Detail(screen) => screen,
        Screen::List(_) => panic!("not a detail"),
    }
}

fn list(view: &View) -> &ListScreen {
    match &view.screen {
        Screen::List(screen) => screen,
        Screen::Detail(_) => panic!("not a list"),
    }
}

fn cursor(view: &View) -> i64 {
    match &view.screen {
        Screen::List(screen) => screen.cursor as i64,
        Screen::Detail(_) => -1,
    }
}

fn place(view: &View) -> (usize, usize) {
    let screen = list(view);
    (screen.cursor, screen.below.unwrap_or(0))
}

fn at_list(cursor: usize, selected: Option<Entry>, below: Option<usize>) -> Screen {
    Screen::List(ListScreen {
        cursor,
        selected,
        below,
    })
}

fn call_of(method: &'static str, params: Value, landing: Landing) -> Option<Call> {
    Some(Call {
        method,
        params,
        landing,
    })
}

fn decided(status: &str) -> Landing {
    Landing::Decided {
        status: status.to_string(),
    }
}

fn action(view: &View, at: &Frame) -> String {
    footer(view, at).action
}

fn answer_line(view: &View, at: &Frame) -> Option<String> {
    footer(view, at).answer
}

fn waiting_only(view: &View) -> Pressed {
    only(View {
        status: Some(WAITING.to_string()),
        ..view.clone()
    })
}

// it: moves with j, k and both arrow forms, stopping at the ends, quits, refreshes, and ignores the rest
#[test]
fn moves_with_j_k_and_arrows() {
    let at = frame();
    let (down, _) = keys(&initial_view(), &["j", "\x1b[B", "\x1bOB", "j", "j"], &at);
    assert_eq!(cursor(&down), 3);
    assert_eq!(list(&down).selected, Some(entries()[3].clone()));
    let (up, _) = keys(&down, &["k", "\x1b[A", "\x1bOA", "k"], &at);
    assert_eq!(cursor(&up), 0);
    assert!(press(&up, "q", &at).quit);
    assert!(press(&up, "\u{3}", &at).quit);
    assert!(press(&up, "r", &at).refresh);
    for key in ["x", "\x1b[", "\x1bj", " ", "\x7f", "jj"] {
        assert_eq!(press(&up, key, &at), only(up.clone()), "{key}");
    }
    assert_eq!(
        press(&up, "\x1b", &at),
        Pressed {
            quit: true,
            ..only(up.clone())
        }
    );
    let told = View {
        status: Some("focused ex".to_string()),
        ..up.clone()
    };
    assert_eq!(press(&told, "\x1b", &at), only(up.clone()));
    let none = Frame {
        entries: Vec::new(),
        ..frame()
    };
    assert_eq!(press(&initial_view(), "\r", &none), only(initial_view()));
    assert_eq!(cursor(&press(&initial_view(), "j", &none).view), 0);
}

// it: opens an item or jumps to a blocked pane with one call at a time
#[test]
fn opens_an_item_or_jumps_with_one_call_at_a_time() {
    let at = frame();
    for enter in ["\r", "\n", "\r\n"] {
        assert_eq!(
            press(&initial_view(), enter, &at),
            Pressed {
                view: View {
                    busy: true,
                    status: Some(WAITING.to_string()),
                    ..initial_view()
                },
                call: call_of("item", json!({ "id": "U1" }), Landing::Open),
                refresh: false,
                quit: false,
            }
        );
    }
    let (busy, results) = keys(&initial_view(), &["j", "j", "j", "\r"], &at);
    assert_eq!(
        results.last().and_then(|pressed| pressed.call.clone()),
        call_of("jump", json!({ "session": "s1" }), Landing::Jumped)
    );
    for key in ["j", "q", "\r", "r"] {
        assert_eq!(press(&busy, key, &at), waiting_only(&busy), "{key}");
    }
    let mut more = entries();
    more.push(entry(EntryKind::Topic, "t1", "login"));
    more.push(entry(EntryKind::Trust, "/r/a", "p1"));
    let kept = Frame {
        entries: more,
        ..frame()
    };
    let (on_kept, results) = keys(&initial_view(), &["j", "j", "j", "j", "\r"], &kept);
    assert_eq!(results.last(), Some(&only(on_kept.clone())));
    assert!(!on_kept.busy);
    let (on_trust, results) = keys(&initial_view(), &["j", "j", "j", "j", "j", "\r"], &kept);
    assert_eq!(results.last(), Some(&only(on_trust.clone())));
    assert!(!on_trust.busy);
    assert!(press(&busy, "\u{3}", &at).quit);
}

// it: moves by section (needs, threads, panes) with the arrows, by eight with ctrl-d and ctrl-u, to the ends with home, end and G, and focuses a pane or a thread with an open pane

// it: scrolls past the last entry through what the frame hides below it, a line or eight at a time or to the end, back before the cursor moves, and keeps it across a refresh
#[test]
fn scrolls_past_the_last_entry() {
    let at = Frame {
        hidden: Some(3),
        ..frame()
    };
    let (end, _) = keys(&initial_view(), &["G"], &at);
    assert_eq!(place(&end), (3, 0));
    assert_eq!(place(&keys(&end, &["j"], &at).0), (3, 1));
    assert_eq!(
        place(&keys(&end, &["j", "\x1b[B", "\x1bOB", "j"], &at).0),
        (3, 3)
    );
    for key in ["\u{4}", "G", "\x1b[F", "\x1bOF", "\x1b[4~"] {
        assert_eq!(place(&keys(&end, &[key], &at).0), (3, 3), "{key}");
    }
    let (deep, _) = keys(&end, &["G"], &at);
    assert_eq!(deep.screen, at_list(3, Some(entries()[3].clone()), Some(3)));
    assert_eq!(place(&keys(&deep, &["k"], &at).0), (3, 2));
    assert_eq!(
        place(&keys(&deep, &["k", "\x1b[A", "\x1bOA", "k"], &at).0),
        (2, 0)
    );
    assert_eq!(
        keys(&deep, &["\u{15}"], &at).0.screen,
        at_list(3, Some(entries()[3].clone()), None)
    );
    assert_eq!(place(&keys(&deep, &["\u{15}", "\u{15}"], &at).0), (0, 0));
    assert_eq!(place(&keys(&deep, &["\x1b[H"], &at).0), (0, 0));
    let shorter = Frame {
        hidden: Some(1),
        ..frame()
    };
    assert_eq!(place(&keys(&deep, &["j"], &shorter).0), (3, 1));
    assert_eq!(place(&keys(&deep, &["k"], &shorter).0), (3, 0));
    assert_eq!(place(&sync(&deep, &entries())), (3, 3));
    assert_eq!(
        press(&deep, "\r", &at).call,
        call_of("jump", json!({ "session": "s1" }), Landing::Jumped)
    );
    let bare = Frame {
        entries: Vec::new(),
        hidden: Some(5),
        ..frame()
    };
    assert_eq!(place(&keys(&initial_view(), &["j", "j"], &bare).0), (0, 2));
    assert_eq!(place(&keys(&initial_view(), &["G"], &bare).0), (0, 5));
    assert_eq!(
        place(&keys(&initial_view(), &["G", "j", "k"], &frame()).0),
        (2, 0)
    );
}

// it: keeps the cursor on the same item across refreshes, else at the same index clamped, in the list or behind a detail
#[test]
fn keeps_the_cursor_across_refreshes() {
    let at = frame();
    let all = entries();
    let (on_question, _) = keys(&initial_view(), &["j", "j"], &at);
    let moved = sync(&on_question, &[all[2].clone(), all[0].clone()]);
    assert_eq!(moved.screen, at_list(0, Some(all[2].clone()), None));
    let gone = sync(&moved, &[all[0].clone(), all[1].clone()]);
    assert_eq!(gone.screen, at_list(0, Some(all[0].clone()), None));
    let (at_end, _) = keys(&initial_view(), &["j", "j", "j"], &at);
    assert_eq!(
        sync(&at_end, &[all[0].clone()]).screen,
        at_list(0, Some(all[0].clone()), None)
    );
    assert_eq!(sync(&at_end, &[]).screen, at_list(0, None, None));
    let behind = sync(&opened(question(json!({})), 6), &[all[1].clone()]);
    assert_eq!(
        detail(&behind).back,
        ListScreen {
            cursor: 0,
            selected: Some(all[1].clone()),
            below: None
        }
    );
}

// it: approves only once every line has been on screen, then with y, and rejects with a reason

// it: jumps to the end with G and the End keys, clamps on resize, opens unread, and reads a short effect at once

// it: counts the lines never on screen in this layout, starts over on a new layout, and refuses on a broken draw

// it: settles an unknown effect with d or f and y, and offers no decision on other statuses
#[test]
fn settles_an_unknown_effect() {
    let at = lines(5);
    let unknown = opened(proposal(json!({ "status": "unknown" })), 5);
    assert_eq!(
        action(&unknown, &at),
        "d done · f failed · ↑/↓/space/G scroll · esc back"
    );
    for (key, outcome) in [("d", "done"), ("f", "failed")] {
        let armed = press(&unknown, key, &at).view;
        assert_eq!(
            action(&armed, &at),
            format!("settle P1 as {outcome}? y confirms, any other key cancels")
        );
        assert_eq!(
            press(&armed, "y", &at).call,
            call_of(
                "settle",
                json!({ "id": "P1", "outcome": outcome }),
                decided(&format!("settled P1 {outcome}"))
            )
        );
    }
    assert_eq!(press(&unknown, "a", &at), only(unknown.clone()));
    let approved = opened(proposal(json!({ "status": "approved" })), 5);
    assert_eq!(action(&approved, &at), "↑/↓/space/G scroll · esc back");
    for key in ["a", "x", "d", "f", "z"] {
        assert_eq!(press(&approved, key, &at), only(approved.clone()), "{key}");
    }
    assert_eq!(
        footer(&opened(proposal(json!({})), 5), &at),
        Footer {
            position: "lines 1-5 of 5".to_string(),
            answer: None,
            action: "a approve · x reject · ↑/↓/space/G scroll · esc back".to_string(),
        }
    );
}

fn refused(pressed: &Pressed, status: &str) {
    assert_eq!(pressed.call, None);
    assert_eq!(pressed.view.status.as_deref(), Some(status));
    assert_eq!(detail(&pressed.view).prompt, None);
}

const NARROW: &str = "widen the pane to 20 columns to decide";

// it: lets every decision and every decision prompt through at 20 columns and refuses each at 19

// it: refuses when the rows hold the footer but no line of the item, counting the prompt a key would open

// it: types an answer, sends a key, confirms a text, and treats q, j, k, G and space as text
#[test]
fn types_an_answer() {
    let at = lines(6);
    let start = opened(question(json!({})), 6);
    assert_eq!(
        footer(&start, &at),
        Footer {
            position: "lines 1-6 of 6".to_string(),
            answer: Some("answer: ".to_string()),
            action: "type an option key or a text, enter to send · ↑/↓/end scroll · esc back"
                .to_string(),
        }
    );
    let (typed, _) = keys(&start, &["1", "a"], &at);
    let sure = press(&typed, "\r", &at);
    assert_eq!(sure.call, None);
    assert_eq!(
        action(&sure.view, &at),
        "answer Q1 with 1a (main)? y confirms"
    );
    assert_eq!(
        press(&sure.view, "y", &at).call,
        call_of(
            "answer-question",
            json!({ "id": "Q1", "key": "1a", "seen": "S1" }),
            decided("answered Q1")
        )
    );
    assert_eq!(press(&sure.view, "n", &at).call, None);
    let (text, _) = keys(
        &start,
        &["q", "j", "k", "G", " ", "x", "\x7f", "\u{8}"],
        &at,
    );
    assert_eq!(detail(&text).answer, "qjkG");
    let confirm = press(&text, "\n", &at).view;
    assert_eq!(
        action(&confirm, &at),
        "answer Q1 with text \"qjkG\" (4 characters, not an option)? y confirms · v view"
    );
    assert_eq!(
        press(&confirm, "y", &at).call,
        call_of(
            "answer-question",
            json!({ "id": "Q1", "text": "qjkG", "seen": "S1" }),
            decided("answered Q1")
        )
    );
    let cancelled = press(&confirm, "n", &at).view;
    assert_eq!(detail(&cancelled).prompt, None);
    assert_eq!(detail(&cancelled).answer, "qjkG");
    assert_eq!(press(&start, "\r", &at), only(start.clone()));
    let free = opened(question(json!({ "options": [] })), 6);
    let ok = press(&keys(&free, &["ok"], &at).0, "\r", &at);
    assert_eq!(ok.call, None);
    assert_eq!(
        press(&ok.view, "y", &at).call,
        call_of(
            "answer-question",
            json!({ "id": "Q1", "text": "ok", "seen": "S1" }),
            decided("answered Q1")
        )
    );
}

// it: turns a pasted newline or tab into a space, drops the other control and format characters, caps the answer, shows its tail, and keeps scroll keys and esc
#[test]
fn cleans_pasted_answers() {
    let at = lines(60);
    let start = opened(question(json!({})), 60);
    let pasted = press(&start, "yes\x1b[2J\u{202e}\u{7} sure", &at).view;
    assert_eq!(detail(&pasted).answer, "yes[2J sure");
    let paste = |text: &str| {
        detail(&press(&start, &format!("\x1b[200~{text}\x1b[201~"), &at).view)
            .answer
            .clone()
    };
    assert_eq!(paste("then\nopen"), "then open");
    assert_eq!(paste("a\r\nb\rc\td\n\ne"), "a b c d  e");
    assert_eq!(paste("x\u{85}y\u{200b}z"), "xyz");
    for key in ["\x1b[C", "\x1b[D", "\x1b[3~", "\x1bOP"] {
        assert_eq!(press(&pasted, key, &at), only(pasted.clone()), "{key}");
    }
    let long = press(&start, &"é".repeat(MAX_ANSWER + 10), &at).view;
    assert_eq!(detail(&long).answer.chars().count(), MAX_ANSWER);
    let narrow = Frame {
        width: 20,
        ..lines(60)
    };
    assert_eq!(
        answer_line(&long, &narrow),
        Some(format!("answer: {}", "é".repeat(12)))
    );
    let wide = press(&start, "漢字漢字", &at).view;
    let thirteen = Frame {
        width: 13,
        ..lines(60)
    };
    assert_eq!(
        answer_line(&wide, &thirteen),
        Some("answer: 漢字".to_string())
    );
    let (scrolled, _) = keys(&start, &["\x1b[B", "\x1b[B", "\x1b[4~"], &at);
    assert_eq!(detail(&scrolled).offset, 39);
    assert_eq!(detail(&scrolled).answer, "");
    assert_eq!(footer(&scrolled, &at).position, "lines 40-60 of 60");
    assert_eq!(detail(&press(&start, "\x1b[F", &at).view).answer, "");
    let (split, _) = keys(&start, &["\x1b", "[B"], &at);
    assert_eq!(split.screen, initial_view().screen);
    let answered = opened(
        question(json!({ "status": "answered", "answer": { "key": "2", "at": AT } })),
        60,
    );
    assert_eq!(
        footer(&answered, &at),
        Footer {
            position: "lines 1-22 of 60".to_string(),
            answer: None,
            action: "↑/↓/space/G scroll · esc back".to_string(),
        }
    );
    assert_eq!(detail(&press(&answered, " ", &at).view).offset, 22);
    assert_eq!(detail(&press(&answered, "G", &at).view).offset, 38);
}

// it: shows the hidden characters of a typed answer as escapes on the answer line and in the text confirmation, and never cuts one
#[test]
fn shows_hidden_characters_of_an_answer() {
    let at = Frame {
        width: 120,
        ..lines(6)
    };
    let typed = press(
        &opened(question(json!({})), 6),
        "\x1b[200~a\u{3164}b\u{a0}c\u{2028}d\x1b[201~",
        &at,
    )
    .view;
    assert_eq!(detail(&typed).answer, "a\u{3164}b\u{a0}c\u{2028}d");
    assert_eq!(
        answer_line(&typed, &at),
        Some("answer: a\\u{3164}b\\u{a0}c\\u{2028}d".to_string())
    );
    assert_eq!(
        action(&press(&typed, "\r", &at).view, &at),
        "answer Q1 with text \"a\\u{3164}b\\u{a0}c\\u{2028}d\" (7 characters, not an option)? y confirms · v view"
    );
    let seventeen = Frame {
        width: 17,
        ..lines(6)
    };
    assert_eq!(
        answer_line(&typed, &seventeen),
        Some("answer: \\u{2028}d".to_string())
    );
    let sixteen = Frame {
        width: 16,
        ..lines(6)
    };
    assert_eq!(answer_line(&typed, &sixteen), Some("answer: d".to_string()));
}

// it: tells a typed escape from the hidden character it spells on the answer line, and shows trailing spaces as typed
#[test]
fn tells_a_typed_escape_from_a_hidden_character() {
    let at = lines(6);
    let start = opened(question(json!({ "options": [] })), 6);
    let hidden = press(&start, "\x1b[200~a\u{3164}b \x1b[201~", &at).view;
    let spelled = press(&start, "\x1b[200~a\\u{3164}b \x1b[201~", &at).view;
    assert_eq!(detail(&hidden).answer, "a\u{3164}b ");
    assert_eq!(detail(&spelled).answer, "a\\u{3164}b ");
    assert_eq!(
        answer_line(&hidden, &at),
        Some("answer: a\\u{3164}b ".to_string())
    );
    assert_eq!(
        answer_line(&spelled, &at),
        Some("answer: a\\u{5c}u{3164}b ".to_string())
    );
    let twenty_two = Frame {
        width: 22,
        ..lines(6)
    };
    assert_eq!(
        answer_line(&spelled, &twenty_two),
        Some("answer: u{3164}b ".to_string())
    );
    let narrow = Frame {
        width: 20,
        ..lines(6)
    };
    assert_eq!(
        answer_line(&press(&start, "yes  ", &narrow).view, &narrow),
        Some("answer: yes  ".to_string())
    );
    assert_eq!(
        answer_line(&press(&start, "no  ", &narrow).view, &narrow),
        Some("answer: no  ".to_string())
    );
}

fn call_with(landing: Landing) -> Call {
    Call {
        method: "m",
        params: json!({}),
        landing,
    }
}

// it: shows errors escaped and stays put, shows the focused pane, and returns to the list after a decision with a refresh

// it: moves to the first entry of the intent's kind and opens it, says when there is none, and replaces a detail

// it: opens a named item by id, even one that is not its topic's first decision, and shows the daemon's refusal of an unknown id without opening another

// it: lands a reject intent with the reasons asked only on a pending proposal

fn gathered(held: &str, chunk: &str, expected: &[&str], rest: &str) {
    let (got, left) = gather(held, chunk);
    let want: Vec<String> = expected.iter().map(|key| (*key).to_string()).collect();
    assert_eq!((got, left.as_str()), (want, rest), "{held:?} + {chunk:?}");
}

// it: holds an escape sequence a read cuts before its last byte until the rest comes, and gives back each key it completes
#[test]
fn holds_a_cut_escape_sequence() {
    gathered("", "j", &["j"], "");
    gathered("", "\x1b", &[], "\x1b");
    gathered("\x1b", "[", &[], "\x1b[");
    gathered("\x1b[", "B", &["\x1b[B"], "");
    gathered("\x1b", "[B", &["\x1b[B"], "");
    gathered("", "\x1b[1;5", &[], "\x1b[1;5");
    gathered("\x1b[1;5", "A", &["\x1b[1;5A"], "");
    gathered("", "\x1bO", &[], "\x1bO");
    gathered("\x1bO", "B", &["\x1bOB"], "");
    gathered("", "j\x1b[", &["j"], "\x1b[");
    gathered("", "\x1b[B", &["\x1b[B"], "");
    gathered("", "\x1bx", &["\x1bx"], "");
    gathered(
        "",
        "yes\x1b[2J sure",
        &["y", "e", "s", "\x1b[2J", " ", "s", "u", "r", "e"],
        "",
    );
}

// it: cuts a read into keys, lets a held sequence go before a control key, and keeps a paste whole over several reads
#[test]
fn cuts_a_read_into_keys() {
    gathered("", "kkk", &["k", "k", "k"], "");
    gathered("", "\r\x1b[", &["\r"], "\x1b[");
    gathered("", "y\x1b[", &["y"], "\x1b[");
    gathered("\x1b[", "\u{3}", &["\x1b[", "\u{3}"], "");
    gathered("\x1b[", "\r", &["\x1b[", "\r"], "");
    gathered("\x1bO", "\r", &["\x1bO", "\r"], "");
    gathered("", "a\r\nb", &["a", "\r\n", "b"], "");
    gathered("", "é😀", &["é", "😀"], "");
    gathered(
        "",
        "\x1b[200~a\rb\x1b[201~\r",
        &["\x1b[200~a\rb\x1b[201~", "\r"],
        "",
    );
    gathered("", "\x1b[200~ab\x1b[20", &[], "\x1b[200~ab\x1b[20");
    gathered(
        "\x1b[200~ab\x1b[20",
        "1~x",
        &["\x1b[200~ab\x1b[201~", "x"],
        "",
    );
    gathered("\x1b[20", "0~hi", &[], "\x1b[200~hi");
    gathered("\x1b[200~\x1b[20", "1~", &[], "");
    let (_, held) = gather("", &format!("\x1b[200~{}", "a".repeat(70_000)));
    assert_eq!(held.chars().count(), "\x1b[200~".len() + 64 * 1024);
    let (_, capped) = gather("", &format!("\x1b[200~{}\x1b[201x", "a".repeat(65_531)));
    let whole = format!("\x1b[200~{}[201x~\r\x1b[201~", "a".repeat(65_531));
    gathered(&capped, "~\r\x1b[201~", &[&whole], "");
    gathered("", "\x1b[200~a\x1b[Ab", &[], "\x1b[200~a[Ab");
}

// it: waits 50 ms on a lone Esc and a second on a paste whose end has not come, then lets each go as what it holds
#[test]
fn waits_on_a_held_escape_or_paste() {
    assert_eq!(held_wait("\x1b"), Some(50));
    assert_eq!(held_wait("\x1b[200~ab"), Some(1000));
    assert_eq!(held_wait("\x1b["), None);
    assert_eq!(held_wait(""), None);
    assert_eq!(let_go("\x1b"), vec!["\x1b".to_string()]);
    assert_eq!(
        let_go("\x1b[200~ab"),
        vec!["\x1b[200~ab\x1b[201~".to_string()]
    );
    assert_eq!(let_go("\x1b[200~"), Vec::<String>::new());
    let (_, held) = gather("", "\x1b[200~hello\x1b[201");
    assert_eq!(let_go(&held), vec!["\x1b[200~hello\x1b[201~".to_string()]);
    assert_eq!(let_go("\x1b[200~\x1b[20"), Vec::<String>::new());
}

// it: gives a held Esc back as Esc before a read that does not continue it, and a held cut sequence before a new one
#[test]
fn gives_a_held_escape_back_first() {
    gathered("\x1b", "q", &["\x1b", "q"], "");
    gathered("\x1b", "\x1b", &["\x1b"], "\x1b");
    gathered("\x1b", "\x1b[B", &["\x1b", "\x1b[B"], "");
    gathered("\x1b[", "\x1b[B", &["\x1b[", "\x1b[B"], "");
    gathered("\x1b[", "\x1b", &["\x1b["], "\x1b");
}

// it: refuses an answer to an item the daemon sent without a seen token, and carries the token it did send
#[test]
fn refuses_an_item_without_seen() {
    let at = lines(6);
    let old = opened(question(json!({ "seen": null })), 6);
    let typed = keys(&old, &["1", "a"], &at).0;
    let pressed = press(&typed, "\r", &at);
    assert_eq!(pressed.call, None);
    assert_eq!(
        pressed.view.status.as_deref(),
        Some("this daemon predates fleet control decisions; run fleet-service update")
    );
    assert_eq!(detail(&pressed.view).prompt, None);
}

// it: sends a write only on y after a Confirm, never on the key that opened it
#[test]
fn sends_a_write_only_on_y_after_a_confirm() {
    let at = lines(6);
    let typed = keys(&opened(question(json!({})), 6), &["1", "a"], &at).0;
    let mut view = typed.clone();
    for key in ["\r", "x", "\r", "\n", "j", " ", "q", "y"] {
        let pressed = press(&view, key, &at);
        assert_eq!(pressed.call, None, "{key} sends nothing");
        view = pressed.view;
    }
    let confirm = press(&typed, "\r", &at).view;
    assert!(press(&confirm, "y", &at).call.is_some());
}

fn approving(tool: &str) -> String {
    format!("approve {tool} P1 with these arguments? y confirms, any other key cancels")
}

fn confirming(view: &View) -> bool {
    matches!(&detail(view).prompt, Some(Prompt::Confirm { .. }))
}

const BROKEN: &str = "cannot decide: the cockpit could not draw this item whole";

/// Presses `y` on a Confirm view and returns the call it sends.
fn sent_by_y(view: &View, at: &Frame) -> Option<Call> {
    assert!(confirming(view), "no Confirm to answer");
    press(view, "y", at).call
}

// it: moves by section with the arrows, by eight with ctrl-d and ctrl-u, to the ends with home, end and G, and jumps on a blocked pane only
#[test]
fn moves_by_section_page_and_ends() {
    let mixed = vec![
        entry(EntryKind::Unknown, "U1", "fake.post"),
        entry(EntryKind::Blocked, "s1", "ex"),
        thread("t1", "login", Some("s3")),
        thread("t2", "draft", None),
        entry(EntryKind::Pane, "s1", "ex"),
        entry(EntryKind::Pane, "s2", "talk"),
    ];
    let at = Frame {
        entries: mixed.clone(),
        ..frame()
    };
    let walk_in = |start: usize, sequence: &[&str], at: &Frame| {
        let placed = View {
            screen: at_list(start, at.entries.get(start).cloned(), None),
            ..initial_view()
        };
        cursor(&keys(&placed, sequence, at).0)
    };
    let walk = |start: usize, sequence: &[&str]| walk_in(start, sequence, &at);
    assert_eq!(walk(0, &["\x1b[C"]), 2);
    assert_eq!(walk(1, &["\x1bOC"]), 2);
    assert_eq!(walk(3, &["\x1b[C"]), 4);
    assert_eq!(walk(4, &["\x1b[C"]), 4);
    assert_eq!(walk(5, &["\x1b[D"]), 2);
    assert_eq!(walk(3, &["\x1bOD"]), 0);
    assert_eq!(walk(0, &["\x1b[D"]), 0);
    assert_eq!(walk(0, &["\x1b[C", "\x1b[C", "\x1b[D", "\x1b[D"]), 0);
    let no_panes = Frame {
        entries: mixed
            .iter()
            .filter(|entry| entry.kind != EntryKind::Pane)
            .cloned()
            .collect(),
        ..frame()
    };
    assert_eq!(walk_in(0, &["\x1b[C"], &no_panes), 2);
    assert_eq!(walk_in(3, &["\x1b[D"], &no_panes), 0);
    assert_eq!(walk(0, &["\u{4}"]), 5);
    assert_eq!(walk(5, &["\u{15}"]), 0);
    for end in ["G", "\x1b[F", "\x1bOF", "\x1b[4~"] {
        assert_eq!(walk(1, &[end]), 5, "{end}");
    }
    for home in ["\x1b[H", "\x1bOH", "\x1b[1~"] {
        assert_eq!(walk(4, &[home]), 0, "{home}");
    }
    let empty = Frame {
        entries: Vec::new(),
        ..frame()
    };
    assert_eq!(walk_in(0, &["\x1b[C"], &empty), 0);
    let enter = |index: usize| {
        let placed = View {
            screen: at_list(index, mixed.get(index).cloned(), None),
            ..initial_view()
        };
        press(&placed, "\r", &at)
    };
    assert_eq!(
        enter(1).call,
        call_of("jump", json!({ "session": "s1" }), Landing::Jumped)
    );
    assert_eq!(
        enter(0).call,
        call_of("item", json!({ "id": "U1" }), Landing::Open)
    );
    for index in [2, 3, 4, 5] {
        assert_eq!(enter(index).call, None, "{index}");
    }
}

// it: approves only once every line has been on screen, then with y, and rejects with a reason and y
#[test]
fn approves_after_every_line_was_shown() {
    let at = lines(50);
    let start = opened(proposal(json!({})), 50);
    let first = detail(&start);
    assert_eq!(first.offset, 0);
    assert_eq!(
        first.read,
        Some(Read {
            layout: 1,
            ranges: vec![(0, 22)]
        })
    );
    assert_eq!(first.prompt, None);
    assert_eq!(first.answer, "");
    let early = press(&start, "a", &at);
    assert_eq!(
        early.view.status.as_deref(),
        Some("scroll through the whole effect before approving: 28 lines not shown")
    );
    assert_eq!(early.call, None);
    assert_eq!(detail(&early.view).prompt, None);
    let paged = viewed(&start, &[" "], &at);
    assert_eq!(detail(&paged).offset, 22);
    assert_eq!(
        detail(&paged).read,
        Some(Read {
            layout: 1,
            ranges: vec![(0, 44)]
        })
    );
    let end = viewed(&paged, &[" "], &at);
    assert_eq!(detail(&end).offset, 28);
    assert_eq!(
        detail(&end).read,
        Some(Read {
            layout: 1,
            ranges: vec![(0, 50)]
        })
    );
    let back = viewed(&end, &["\x1b[A", "\x1bOA"], &at);
    assert_eq!(detail(&back).offset, 26);
    let pressed = press(&back, "a", &at);
    assert_eq!(pressed.call, None, "a opens a Confirm, it sends nothing");
    let armed = pressed.view;
    assert!(confirming(&armed));
    assert_eq!(action(&armed, &at), approving("gh.comment"));
    assert_eq!(detail(&press(&armed, "n", &at).view).prompt, None);
    assert_eq!(detail(&press(&armed, "\x1b", &at).view).prompt, None);
    assert_eq!(
        sent_by_y(&armed, &at),
        call_of(
            "approve",
            json!({ "id": "P1", "via": "board" }),
            decided("approved P1")
        )
    );
    let rejecting = press(&start, "x", &at).view;
    assert_eq!(
        action(&rejecting, &at),
        "reject: w wrong · u unneeded · s style · o other · esc cancel"
    );
    for (key, reason) in [
        ("w", "wrong"),
        ("u", "unneeded"),
        ("s", "style"),
        ("o", "other"),
    ] {
        let asked = press(&rejecting, key, &at);
        assert_eq!(asked.call, None, "{key} opens a Confirm");
        assert_eq!(
            action(&asked.view, &at),
            format!("reject P1 as {reason}? y confirms, any other key cancels")
        );
        assert_eq!(
            sent_by_y(&asked.view, &at),
            call_of(
                "reject",
                json!({ "id": "P1", "reason": reason, "via": "board" }),
                decided(&format!("rejected P1 ({reason})"))
            )
        );
    }
    assert_eq!(detail(&press(&rejecting, "y", &at).view).prompt, None);
    for key in ["constructor", "toString", "__proto__"] {
        let pressed = press(&rejecting, key, &at);
        assert_eq!(pressed.call, None, "{key}");
        assert_eq!(detail(&pressed.view).prompt, None);
    }
}

// it: jumps to the end with G and the End keys, clamps on resize, opens unread, and reads a short effect at once
#[test]
fn jumps_to_the_end_and_clamps() {
    let at = lines(50);
    let start = opened(proposal(json!({})), 50);
    for key in ["G", "\x1b[F", "\x1bOF", "\x1b[4~"] {
        assert_eq!(detail(&press(&start, key, &at).view).offset, 28, "{key}");
    }
    let end = press(&start, "G", &at).view;
    assert_eq!(detail(&clamp(&end, &lines(30))).offset, 8);
    assert_eq!(detail(&clamp(&end, &lines(120))).offset, 28);
    let short_rows = Frame {
        rows: 10,
        ..lines(50)
    };
    assert_eq!(detail(&clamp(&end, &short_rows)).offset, 28);
    let escaped = press(&end, "\x1b", &at).view;
    assert_eq!(escaped.screen, initial_view().screen);
    assert_eq!(detail(&landed(proposal(json!({})))).read, None);
    let short = opened(proposal(json!({})), 5);
    assert_eq!(detail(&short).offset, 0);
    assert_eq!(
        detail(&short).read,
        Some(Read {
            layout: 1,
            ranges: vec![(0, 5)]
        })
    );
    let armed = press(&short, "a", &lines(5)).view;
    assert_eq!(action(&armed, &lines(5)), approving("gh.comment"));
    assert!(confirming(&armed));
    assert_eq!(detail(&press(&start, "\x1b[A", &at).view).offset, 0);
    let one_row = Frame {
        rows: 1,
        ..lines(50)
    };
    assert_eq!(detail(&clamp(&start, &one_row)).offset, 0);
}

// it: counts the lines never on screen in this layout, starts over on a new layout, asks again at y, and refuses on a broken draw
#[test]
fn counts_unshown_lines_per_layout() {
    let at = lines(50);
    let unshown = |count: &str| {
        Some(format!(
            "scroll through the whole effect before approving: {count} not shown"
        ))
    };
    let start = opened(proposal(json!({})), 50);
    let jumped = viewed(&start, &["G"], &at);
    assert_eq!(
        detail(&jumped).read,
        Some(Read {
            layout: 1,
            ranges: vec![(0, 22), (28, 50)]
        })
    );
    let skipped = press(&jumped, "a", &at);
    assert_eq!(skipped.view.status, unshown("6 lines"));
    assert_eq!(detail(&skipped.view).prompt, None);
    let almost = viewed(&jumped, &["\x1b[A"; 5], &at);
    assert_eq!(detail(&almost).offset, 23);
    assert_eq!(press(&almost, "a", &at).view.status, unshown("1 line"));
    let read = viewed(&start, &[" ", " "], &at);
    let armed = press(&read, "a", &at).view;
    assert!(confirming(&armed));
    let relaid = Frame {
        layout: 2,
        ..lines(50)
    };
    assert_eq!(press(&read, "a", &relaid).view.status, unshown("50 lines"));
    let redrawn = mark_read(&read, &relaid);
    assert_eq!(
        detail(&redrawn).read,
        Some(Read {
            layout: 2,
            ranges: vec![(28, 50)]
        })
    );
    assert_eq!(
        press(&redrawn, "a", &relaid).view.status,
        unshown("28 lines")
    );
    let late = press(&mark_read(&armed, &relaid), "y", &relaid);
    assert_eq!(late.call, None);
    assert_eq!(late.view.status, unshown("28 lines"));
    assert_eq!(detail(&late.view).prompt, None);
    assert_eq!(
        press(&armed, "y", &at).call.map(|call| call.method),
        Some("approve")
    );
    let broken = Frame {
        broken: true,
        ..lines(50)
    };
    assert_eq!(mark_read(&start, &broken), start);
    let rejecting = press(&read, "x", &at).view;
    for (view, key) in [(&read, "a"), (&armed, "y")] {
        let refused = press(view, key, &broken);
        assert_eq!(refused.call, None, "{key}");
        assert_eq!(refused.view.status.as_deref(), Some(BROKEN));
        assert_eq!(detail(&refused.view).prompt, None);
    }
    let reason = press(&rejecting, "w", &broken);
    assert_eq!(reason.call, None);
    assert_eq!(reason.view.status.as_deref(), Some(BROKEN));
    assert_eq!(detail(&reason.view).prompt, None);
}

// it: lets every decision prompt and every send through at 20 columns and refuses each at 19
#[test]
fn guards_every_decision_by_width() {
    let wide = Frame {
        width: 20,
        ..lines(5)
    };
    let thin = Frame {
        width: 19,
        ..lines(5)
    };
    let pending = opened_at(proposal(json!({})), &wide);
    let unknown = opened_at(proposal(json!({ "status": "unknown" })), &wide);
    let rejecting = press(&pending, "x", &wide).view;
    let asked = opened_at(question(json!({})), &wide);
    let free = opened_at(question(json!({ "options": [] })), &wide);
    let mut openers: Vec<(String, &View, &str)> = vec![
        ("approve".to_string(), &pending, "a"),
        ("reject".to_string(), &pending, "x"),
        ("done".to_string(), &unknown, "d"),
        ("failed".to_string(), &unknown, "f"),
    ];
    let option = viewed(&asked, &["2"], &wide);
    let typed = viewed(&free, &["h", "i"], &wide);
    let texting = viewed(&asked, &["z"], &wide);
    openers.push(("answer key".to_string(), &option, "\r"));
    openers.push(("answer text".to_string(), &typed, "\r"));
    openers.push(("confirm text".to_string(), &texting, "\r"));
    for (name, view, key) in &openers {
        let through = press(view, key, &wide);
        assert_eq!(through.call, None, "{name} only asks");
        assert_ne!(detail(&through.view).prompt, None, "{name}");
        refused(&press(view, key, &thin), NARROW);
    }
    for key in ["w", "u", "s", "o"] {
        let through = press(&rejecting, key, &wide);
        assert_eq!(through.call, None, "{key} only asks");
        assert!(confirming(&through.view), "{key}");
        let thinned = press(&rejecting, key, &thin);
        assert_eq!(thinned.call, None, "{key}");
        assert_eq!(thinned.view.status.as_deref(), Some(NARROW), "{key}");
        assert!(!confirming(&thinned.view), "{key}");
    }
    let confirms = [
        ("approve", press(&pending, "a", &wide).view, "approve"),
        ("settle", press(&unknown, "f", &wide).view, "settle"),
        ("reject", press(&rejecting, "w", &wide).view, "reject"),
        (
            "answer key",
            press(&option, "\r", &wide).view,
            "answer-question",
        ),
        (
            "answer text",
            press(&typed, "\r", &wide).view,
            "answer-question",
        ),
    ];
    for (name, view, method) in &confirms {
        assert_eq!(
            sent_by_y(view, &wide).map(|call| call.method),
            Some(*method),
            "{name}"
        );
        refused(&press(view, "y", &thin), NARROW);
    }
}

// it: refuses when the rows hold the footer but no line of the item, counting the prompt a key would open
#[test]
fn refuses_when_the_pane_is_too_short() {
    let at = |rows: i64, width: i64| Frame {
        rows,
        width,
        ..lines(1)
    };
    let pending = opened_at(proposal(json!({})), &at(3, 80));
    refused(
        &press(&pending, "a", &at(2, 80)),
        "make the pane 3 rows tall to decide",
    );
    let armed = press(&pending, "a", &at(3, 80)).view;
    assert_eq!(action(&armed, &at(3, 80)), approving("gh.comment"));
    refused(
        &press(&armed, "y", &at(2, 80)),
        "make the pane 3 rows tall to decide",
    );
    assert_eq!(
        press(&armed, "y", &at(3, 80)).call.map(|call| call.method),
        Some("approve")
    );
    let asked = viewed(
        &opened_at(question(json!({})), &at(5, 80)),
        &["2"],
        &at(5, 80),
    );
    refused(
        &press(&asked, "\r", &at(3, 80)),
        "make the pane 4 rows tall to decide",
    );
    let confirm = press(&asked, "\r", &at(4, 80)).view;
    assert!(confirming(&confirm));
    assert_eq!(
        press(&confirm, "y", &at(4, 80))
            .call
            .map(|call| call.params),
        Some(json!({ "id": "Q1", "key": "2", "seen": "S1" }))
    );
    let narrow = opened_at(proposal(json!({})), &at(8, 20));
    assert_eq!(
        action(&narrow, &at(8, 20)),
        "a approve · x reject · ↑/↓/space/G scroll · esc back"
    );
    let rows = (1..=12)
        .find(|rows| confirming(&press(&narrow, "a", &at(*rows, 20)).view))
        .expect("a height that decides");
    refused(
        &press(&narrow, "a", &at(rows - 1, 20)),
        &format!("make the pane {} rows tall to decide", rows),
    );
}

// it: shows errors escaped and stays put, disarms a Confirm on a refusal, and returns to the list after a decision with a refresh
#[test]
fn lands_replies() {
    let start = View {
        busy: true,
        ..opened(proposal(json!({})), 5)
    };
    let refused = land(
        &start,
        &call_with(decided("approved P1")),
        Err("proposal P1 is expired\u{1b}[2J".to_string()),
    )
    .expect("land");
    assert_eq!(
        refused.view,
        View {
            busy: false,
            status: Some("fleet control: proposal P1 is expired\\u{1b}[2J".to_string()),
            ..start.clone()
        }
    );
    assert!(!refused.refresh);
    assert_eq!(
        action(&refused.view, &lines(5)),
        "fleet control: proposal P1 is expired\\u{1b}[2J"
    );
    let armed = press(&opened(proposal(json!({})), 5), "a", &lines(5));
    assert!(confirming(&armed.view));
    let sent = press(&armed.view, "y", &lines(5));
    let sent_call = sent.call.expect("a call");
    let disarmed = land(
        &sent.view,
        &sent_call,
        Err("proposal P1 is rejected".to_string()),
    )
    .expect("land")
    .view;
    assert_eq!(detail(&disarmed).prompt, None);
    assert_eq!(
        press(&disarmed, "y", &lines(5)),
        only(View {
            status: None,
            ..disarmed.clone()
        })
    );
    assert_eq!(
        land(&start, &call_with(Landing::Open), Err("gone".to_string()))
            .expect("land")
            .view
            .status
            .as_deref(),
        Some("fleet control: gone")
    );
    let busy = View {
        busy: true,
        ..initial_view()
    };
    let missing = land(
        &busy,
        &call_with(Landing::Jumped),
        Err("no open pane session s1".to_string()),
    )
    .expect("land");
    assert_eq!(
        missing.view,
        View {
            status: Some("fleet control: no open pane session s1".to_string()),
            ..initial_view()
        }
    );
    assert!(!missing.refresh);
    let done = land(&start, &call_with(decided("approved P1")), Ok(json!({}))).expect("land");
    assert_eq!(
        done.view,
        View {
            screen: initial_view().screen,
            status: Some("approved P1".to_string()),
            busy: false,
        }
    );
    assert!(done.refresh);
    let jumped = land(
        &busy,
        &call_with(Landing::Jumped),
        Ok(json!({ "session": "s1", "name": "ex\u{202e}" })),
    )
    .expect("land");
    assert_eq!(
        jumped.view,
        View {
            status: Some("focused ex\\u{202e}".to_string()),
            ..initial_view()
        }
    );
    assert!(!jumped.refresh);
    assert_eq!(window_size(&initial_view(), &frame()), 24);
    assert_eq!(
        footer(&initial_view(), &frame()),
        Footer {
            position: String::new(),
            answer: None,
            action: String::new(),
        }
    );
    assert_eq!(press(&jumped.view, "j", &frame()).view.status, None);
}
