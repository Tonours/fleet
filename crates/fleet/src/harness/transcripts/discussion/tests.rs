use super::*;
use serde_json::json;
use std::io::Write as _;
use std::path::Path;

const CWD: &str = "/work/none";
const MARKER: &str = "You are thread t of project p (s)";
const SMALL: Reach = Reach {
    head: 4 * 1024,
    window: 8 * 1024,
};
const KINDS: [(TranscriptKind, &str); 3] = [
    (TranscriptKind::Claude, "claude"),
    (TranscriptKind::Codex, "codex"),
    (TranscriptKind::Pi, "pi"),
];

/// Numbers that follow from a seed, so that a failure replays.
struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }
}

fn message(kind: TranscriptKind, role: &str, text: &str) -> String {
    let at = "2026-12-15T12:00:00Z";
    let row = match kind {
        TranscriptKind::Claude => json!({"timestamp": at, "type": role, "cwd": CWD,
            "message": {"role": role, "content": [{"type": "text", "text": text}]}}),
        TranscriptKind::Pi => json!({"timestamp": at, "type": "message",
            "message": {"role": role, "content": [{"type": "text", "text": text}]}}),
        TranscriptKind::Codex => {
            let block = if role == "user" {
                "input_text"
            } else {
                "output_text"
            };
            json!({"timestamp": at, "type": "response_item", "payload":
                {"type": "message", "role": role, "content": [{"type": block, "text": text}]}})
        }
    };
    format!("{row}\n")
}

fn opening(kind: TranscriptKind, cwd: &str, marker: &str) -> String {
    let first = match kind {
        TranscriptKind::Claude => String::new(),
        TranscriptKind::Pi => format!("{}\n", json!({"type": "session", "cwd": cwd})),
        TranscriptKind::Codex => {
            format!(
                "{}\n",
                json!({"type": "session_meta", "payload": {"cwd": cwd}})
            )
        }
    };
    first + &message(kind, "user", &format!("{marker}, in {cwd}."))
}

struct World {
    root: tempfile::TempDir,
    homes: Homes,
    clock: u64,
    said: usize,
}

impl World {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let home = |name: &str| root.path().join(name).display().to_string();
        let homes = Homes {
            claude: home("claude"),
            codex: home("codex"),
            pi: home("pi"),
        };
        Self {
            root,
            homes,
            clock: 2_000_000_000,
            said: 0,
        }
    }

    fn file(&self, kind: TranscriptKind, name: usize) -> PathBuf {
        let dir = match kind {
            TranscriptKind::Claude => format!("claude/projects/{}", claude_folder(CWD)),
            TranscriptKind::Pi => format!("pi/sessions/{}", pi_folder(CWD)),
            TranscriptKind::Codex => "codex/sessions/2090/01/01".into(),
        };
        let dir = self.root.path().join(dir);
        fs::create_dir_all(&dir).unwrap();
        dir.join(format!("rollout-{name}.jsonl"))
    }

    /// Gives each version its own time, which two writes in one tick of an older kernel lack.
    fn touch(&mut self, path: &Path) {
        self.clock += 1;
        let at = UNIX_EPOCH + Duration::from_secs(self.clock);
        let file = fs::OpenOptions::new().append(true).open(path).unwrap();
        file.set_modified(at).unwrap();
    }

    fn write(&mut self, path: &Path, bytes: &[u8]) {
        fs::write(path, bytes).unwrap();
        self.touch(path);
    }

    fn append(&mut self, path: &Path, bytes: &[u8]) {
        let mut file = fs::OpenOptions::new().append(true).open(path).unwrap();
        file.write_all(bytes).unwrap();
        self.touch(path);
    }

    fn line(&mut self, kind: TranscriptKind, dice: &mut Dice) -> Vec<u8> {
        self.said += 1;
        let said = self.said;
        match dice.below(14) {
            0 => b"{not json}\n".to_vec(),
            1 => b"{\"type\":\"\xff\"}\n".to_vec(),
            2 => b"\n".to_vec(),
            3 => message(kind, "assistant", "undated")
                .replace("timestamp", "written")
                .into_bytes(),
            4 => format!(
                "{}\n",
                json!({"type": "tool", "n": said, "out": "x".repeat(3000)})
            )
            .into_bytes(),
            5 => message(kind, "assistant", &"y".repeat(SMALL.window + said)).into_bytes(),
            6..=8 => message(kind, "user", &format!("ask {said}")).into_bytes(),
            _ => message(kind, "assistant", &format!("say {said}")).into_bytes(),
        }
    }

    fn read(&self, saved: Readings, reach: Reach) -> (Discussion, Readings) {
        let harnesses = KINDS.iter().map(|(_, name)| (*name).to_string()).collect();
        let forms = [CWD.to_string()];
        gather(&self.homes, &forms, 0, MARKER, harnesses, saved, reach)
    }

    /// Reads on from `saved`, and checks the answer against a read of everything.
    fn check(&self, saved: &mut Readings, reach: Reach, step: &str) -> Discussion {
        let (answer, kept) = self.read(std::mem::take(saved), reach);
        *saved = kept;
        let (whole, _) = self.read(Readings::new(), reach);
        let view = |seen: &Discussion| {
            let rows: Vec<_> = seen
                .rows
                .iter()
                .map(|row| (row.id.clone(), row.at, row.assistant, row.text.clone()))
                .collect();
            (rows, seen.matched, seen.partial)
        };
        assert!(view(&answer) == view(&whole), "{step}");
        answer
    }
}

#[test]
fn reading_on_answers_like_a_full_read() {
    let (mut matched, mut whole, mut cut) = (0, 0, 0);
    for seed in 1..=60_u64 {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut world = World::new();
        let mut saved = Readings::new();
        for step in 0..60 {
            let (kind, _) = KINDS[dice.below(3)];
            let path = world.file(kind, dice.below(2));
            let act = dice.below(12);
            let place = format!("seed {seed}, step {step}, act {act}, {kind:?}");
            let old = fs::read(&path).unwrap_or_default();
            let mut lines = Vec::new();
            for _ in 0..=dice.below(4) {
                lines.extend(world.line(kind, &mut dice));
            }
            match act {
                _ if !path.exists() => {
                    let (cwd, marker) = match dice.below(6) {
                        0 => ("/else", MARKER),
                        1 => (CWD, "You are thread u"),
                        _ => (CWD, MARKER),
                    };
                    let mut bytes = opening(kind, cwd, marker).into_bytes();
                    bytes.truncate(if dice.below(5) == 0 {
                        dice.below(bytes.len())
                    } else {
                        bytes.len()
                    });
                    world.write(&path, &bytes);
                }
                0..=4 => world.append(&path, &lines),
                5 | 6 => {
                    lines.truncate(1 + dice.below(lines.len()));
                    world.append(&path, &lines);
                }
                7 => world.write(&path, &old[..dice.below(old.len() + 1)]),
                8 => {
                    let mut bytes = old[..dice.below(old.len() + 1)].to_vec();
                    while bytes.len() <= old.len() {
                        bytes.extend(world.line(kind, &mut dice));
                    }
                    world.write(&path, &bytes);
                }
                9 => {
                    let new = path.with_extension("new");
                    let mut bytes = match dice.below(2) {
                        0 => old,
                        _ => opening(kind, CWD, MARKER).into_bytes(),
                    };
                    bytes.extend(lines);
                    world.write(&new, &bytes);
                    fs::rename(&new, &path).unwrap();
                }
                10 => {
                    world.check(&mut saved, SMALL, &place);
                    let letters = old.iter().enumerate();
                    let letters: Vec<_> = letters.filter(|(_, b)| b.is_ascii_lowercase()).collect();
                    let mut bytes = old.clone();
                    if !letters.is_empty() {
                        bytes[letters[dice.below(letters.len())].0] = b'q';
                    }
                    world.write(&path, &bytes);
                }
                _ => fs::remove_file(&path).unwrap(),
            }
            if act == 10 || dice.below(4) > 0 {
                let seen = world.check(&mut saved, SMALL, &place);
                matched += usize::from(!seen.rows.is_empty());
                whole += usize::from(!seen.partial);
                cut += saved.values().filter(|reading| reading.cut).count();
            }
        }
    }
    assert!(
        matched > 500 && whole > 100 && cut > 500,
        "{matched} {whole} {cut}"
    );
}

#[test]
fn an_opening_still_being_written_is_read_again() {
    for (kind, _) in KINDS {
        let text = opening(kind, CWD, MARKER);
        let header = text.find('\n').unwrap() + 1;
        for cut in [header - 1, header, text.len() / 2, text.len() - 1] {
            let mut world = World::new();
            let path = world.file(kind, 0);
            let mut saved = Readings::new();
            world.write(&path, &text.as_bytes()[..cut]);
            world.check(&mut saved, REACH, &format!("{kind:?} cut at {cut}"));
            world.append(&path, &text.as_bytes()[cut..]);
            world.append(&path, message(kind, "assistant", "ok").as_bytes());
            let seen = world.check(&mut saved, REACH, &format!("{kind:?} whole after {cut}"));
            assert!(seen.matched && !seen.partial);
            assert_eq!(seen.rows.len(), 1);
        }
    }
}

/// The head no longer changes once it is full, so an opening it cuts matches
/// neither from the start nor from a saved reading.
#[test]
fn an_opening_that_reaches_past_the_head_answers_like_a_full_read() {
    let mut matched = 0;
    for (kind, _) in KINDS {
        let short = opening(kind, CWD, MARKER);
        for size in [SMALL.head - 1, SMALL.head, SMALL.head + 1, SMALL.head + 900] {
            let pad = format!("in {CWD}.{}", "x".repeat(size - short.len()));
            let text = short.replace(&format!("in {CWD}."), &pad);
            assert_eq!(text.len(), size);
            let mut world = World::new();
            let path = world.file(kind, 0);
            let mut saved = Readings::new();
            world.write(&path, b"");
            let mut at = 0;
            for end in [size - 900, SMALL.head - 1, SMALL.head, size - 1, size] {
                if (at + 1..=size).contains(&end) {
                    world.append(&path, &text.as_bytes()[at..end]);
                    world.check(&mut saved, SMALL, &format!("{kind:?} {size} at {end}"));
                    at = end;
                }
            }
            world.append(&path, message(kind, "assistant", "ok").as_bytes());
            let seen = world.check(&mut saved, SMALL, &format!("{kind:?} {size} answered"));
            assert_eq!(seen.rows.len(), usize::from(size <= SMALL.head + 1));
            matched += usize::from(seen.matched);
        }
    }
    assert_eq!(matched, 9);
}

#[test]
fn a_transcript_over_the_window_reads_on() {
    for (kind, _) in KINDS {
        let mut world = World::new();
        let path = world.file(kind, 0);
        let mut bytes = opening(kind, CWD, MARKER).into_bytes();
        for index in 0..18 {
            bytes.extend(message(kind, "assistant", &format!("old {index}")).into_bytes());
            let filler = json!({"type": "tool", "out": "x".repeat(CHUNK_BYTES)});
            bytes.extend(format!("{filler}\n").into_bytes());
        }
        world.write(&path, &bytes);
        let mut saved = Readings::new();
        let seen = world.check(&mut saved, REACH, "over the window");
        assert!(seen.partial && seen.matched);
        let mut first = seen.rows[0].text.clone();
        for index in 0..2 {
            let line = message(kind, "assistant", &"new ".repeat(CHUNK_BYTES / 3));
            world.append(&path, line.as_bytes());
            let seen = world.check(&mut saved, REACH, &format!("line {index}"));
            assert!(seen.rows.last().unwrap().text.starts_with("new"));
            assert_ne!(seen.rows[0].text, first, "the window did not move");
            first = seen.rows[0].text.clone();
        }
    }
}

/// More newer transcripts of another folder than one answer reads stand before
/// the conversation at each read.
#[test]
fn a_dialogue_among_newer_ones_reads_on() {
    for (kind, _) in KINDS.into_iter().skip(1) {
        let mut world = World::new();
        let path = world.file(kind, 0);
        let mut saved = Readings::new();
        let mut read = |world: &mut World, step: &str| {
            for name in 1..=130 {
                let other = world.file(kind, name);
                world.write(&other, opening(kind, "/else", MARKER).as_bytes());
            }
            let seen = world.check(&mut saved, SMALL, &format!("{kind:?}, {step}"));
            assert!(seen.matched && saved.len() == 1, "{kind:?}, {step}");
            let texts: Vec<_> = seen.rows.into_iter().map(|row| row.text).collect();
            (texts, seen.partial)
        };
        let says = |text: &str| message(kind, "assistant", text);
        let start = opening(kind, CWD, MARKER) + &says("first");
        world.write(&path, start.as_bytes());
        assert_eq!(read(&mut world, "first read").0, ["first"]);

        let line = says("second");
        let (one, two) = line.as_bytes().split_at(line.len() / 2);
        world.append(&path, one);
        assert_eq!(read(&mut world, "half a row").0, ["first"]);
        world.append(&path, two);
        let (texts, partial) = read(&mut world, "the other half");
        assert_eq!(texts, ["first", "second"]);
        assert!(!partial);

        for index in 0..12 {
            world.append(
                &path,
                says(&format!("{index} {}", "x".repeat(1000))).as_bytes(),
            );
            let (texts, _) = read(&mut world, &format!("part {index}"));
            assert!(texts.last().unwrap().starts_with(&format!("{index} ")));
        }
        assert!(read(&mut world, "over the window").1);

        world.write(&path, start.as_bytes());
        assert_eq!(read(&mut world, "cut").0, ["first"]);
        let new = path.with_extension("new");
        let text = opening(kind, CWD, MARKER) + &says("replaced") + &says(&"z".repeat(5000));
        world.write(&new, text.as_bytes());
        fs::rename(&new, &path).unwrap();
        assert_eq!(read(&mut world, "replaced").0[0], "replaced");

        let text = text.replace("replaced", "modified") + &says("last");
        world.write(&path, text.as_bytes());
        let (seen, _) = world.read(saved, SMALL);
        assert_eq!(seen.rows[0].text, "replaced", "{kind:?} was read from zero");
        assert_eq!(seen.rows[2].text, "last");
    }
}

/// A line changed far back by the writes that also added one stays as it was
/// read: only the end of the known part is compared.
#[test]
fn only_what_was_added_is_read() {
    let mut world = World::new();
    let path = world.file(TranscriptKind::Claude, 0);
    let mut text = opening(TranscriptKind::Claude, CWD, MARKER);
    text += &message(TranscriptKind::Claude, "assistant", "first");
    text += &message(TranscriptKind::Claude, "assistant", &"z".repeat(5000));
    world.write(&path, text.as_bytes());
    let (_, saved) = world.read(Readings::new(), REACH);
    text = text.replace("first", "other");
    text += &message(TranscriptKind::Claude, "assistant", "last");
    world.write(&path, text.as_bytes());
    let (seen, _) = world.read(saved, REACH);
    let texts: Vec<_> = seen.rows.iter().map(|row| row.text.as_str()).collect();
    assert_eq!((texts[0], texts[2]), ("first", "last"));
}

#[test]
fn a_transcript_written_during_the_reads_loses_no_line() {
    let mut world = World::new();
    let kind = TranscriptKind::Claude;
    let path = world.file(kind, 0);
    world.write(&path, opening(kind, CWD, MARKER).as_bytes());
    let mut out = fs::OpenOptions::new().append(true).open(&path).unwrap();
    let writer = std::thread::spawn(move || {
        for index in 0..3000 {
            let line = message(kind, "assistant", &format!("say {index}"));
            let (one, two) = line.as_bytes().split_at(index % line.len());
            out.write_all(one).unwrap();
            out.write_all(two).unwrap();
        }
    });
    let mut saved = Readings::new();
    while !writer.is_finished() {
        let (seen, kept) = world.read(saved, REACH);
        assert!(seen.matched && !seen.partial);
        saved = kept;
    }
    writer.join().unwrap();
    let seen = world.check(&mut saved, REACH, "after the writer");
    assert_eq!(seen.rows.len(), 3000);
}

#[test]
fn the_room_of_rows_out_of_the_window_counts() {
    let kind = TranscriptKind::Claude;
    let mut world = World::new();
    let path = world.file(kind, 0);
    let mut text = opening(kind, CWD, MARKER);
    while text.len() < SMALL.window {
        text += &message(kind, "assistant", "ok");
    }
    world.write(&path, text.as_bytes());
    let (_, saved) = world.read(Readings::new(), SMALL);
    world.append(&path, "\n".repeat(SMALL.window).as_bytes());
    let (seen, saved) = world.read(saved, SMALL);
    assert!(seen.rows.is_empty());
    let reading = saved.values().next().unwrap();
    let room = reading.rows.capacity() * std::mem::size_of::<(u64, Speech)>();
    assert!(room > 0 && reading.bytes() >= FILE_OVERHEAD + room);

    let row = std::mem::size_of::<(u64, Speech)>();
    let reading = Reading {
        rows: Vec::with_capacity(HELD_BYTES / row + 1),
        ..Reading::default()
    };
    let mut open = Dialogues::default();
    let files = Readings::from([((kind, String::new()), reading)]);
    open.keep((Vec::new(), String::new()), files, Instant::now());
    assert!(open.0.is_empty(), "over the limit without a row");
}

#[test]
fn a_dialogue_frees_what_it_no_longer_reads() {
    let mut world = World::new();
    for name in 0..2 {
        let path = world.file(TranscriptKind::Pi, name);
        let text = opening(TranscriptKind::Pi, CWD, MARKER)
            + &message(TranscriptKind::Pi, "assistant", "ok");
        world.write(&path, text.as_bytes());
    }
    let (_, saved) = world.read(Readings::new(), REACH);
    assert_eq!(saved.len(), 2);
    fs::remove_file(world.file(TranscriptKind::Pi, 0)).unwrap();
    let (_, saved) = world.read(saved, REACH);
    assert_eq!(saved.len(), 1);

    let reading = |bytes: usize| {
        let speech = Speech {
            id: "i".repeat(64),
            at: 0,
            assistant: true,
            text: "x".repeat(bytes),
        };
        let reading = Reading {
            rows: vec![(0, speech)],
            ..Reading::default()
        };
        Readings::from([((TranscriptKind::Pi, String::new()), reading)])
    };
    let key = |name: &str| (Vec::new(), name.to_string());
    let start = Instant::now();
    let mut open = Dialogues::default();
    open.keep(key("a"), reading(HELD_BYTES / 2), start);
    open.keep(key("b"), reading(HELD_BYTES / 2), start);
    assert_eq!(open.0.len(), 1, "no room beside the first");
    open.keep(key("a"), reading(HELD_BYTES), start);
    assert_eq!(open.held(), 0, "over the limit alone");
    open.keep(key("a"), reading(10), start);
    open.keep(key("b"), reading(10), start + CLOSED_AFTER / 2);
    open.close_idle(start + CLOSED_AFTER);
    assert!(!open.0.contains_key(&key("a")) && open.0.contains_key(&key("b")));
    open.close_idle(start + CLOSED_AFTER * 2);
    assert_eq!(open.held(), 0);
    open.keep(key("a"), reading(HELD_BYTES / 2), start);
    open.keep(key("b"), reading(HELD_BYTES / 2), start + CLOSED_AFTER);
    assert!(
        open.0.contains_key(&key("b")),
        "a closed dialogue took the room"
    );
}
