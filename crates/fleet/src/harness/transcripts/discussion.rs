//! Text visible in a thread's own harness conversation. A directory can contain
//! unrelated sessions, including other workers using the same checkout.
use super::resume::{Mark, Stamp, stamp};
use super::*;
use crate::time::parse_ms;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub(crate) struct Speech {
    pub id: String,
    pub at: i64,
    pub assistant: bool,
    pub text: String,
}

#[derive(Default)]
pub(crate) struct Discussion {
    pub rows: Vec<Speech>,
    pub matched: bool,
    pub partial: bool,
}

fn visible(kind: TranscriptKind, row: &Json) -> Option<(bool, String)> {
    if row.get("isSidechain") == Some(&Value::Bool(true))
        || row.get("isMeta") == Some(&Value::Bool(true))
    {
        return None;
    }
    let ty = str_of(row, "type")?;
    let msg = match kind {
        TranscriptKind::Claude if matches!(ty, "assistant" | "user") => object(row.get("message"))?,
        TranscriptKind::Pi if ty == "message" => object(row.get("message"))?,
        TranscriptKind::Codex if ty == "response_item" => {
            let item = object(row.get("payload"))?;
            if str_of(item, "type") != Some("message") {
                return None;
            }
            item
        }
        _ => return None,
    };
    let role = str_of(msg, "role").or_else(|| (kind == TranscriptKind::Claude).then_some(ty))?;
    if !matches!(role, "user" | "assistant") || (kind == TranscriptKind::Claude && role != ty) {
        return None;
    }
    let content = msg.get("content");
    if has_block(content, "tool_result") {
        return None;
    }
    let field = match (kind, role) {
        (TranscriptKind::Codex, "assistant") => "output_text",
        (TranscriptKind::Codex, _) => "input_text",
        _ => "text",
    };
    let text = texts(content, field);
    (!text.trim().is_empty()).then_some((role == "assistant", text))
}

/// The bytes read of one transcript: its head, which names the conversation,
/// and the window at its end.
#[derive(Clone, Copy)]
struct Reach {
    head: usize,
    window: usize,
}

const REACH: Reach = Reach {
    head: CHUNK_BYTES,
    window: MAX_SCAN_BYTES,
};

/// What a transcript said up to its last whole line, kept to read on from there.
#[derive(Default)]
struct Reading {
    version: Stamp,
    mark: Mark,
    /// The end of the opening message; `None` in a transcript of another conversation.
    start: Option<u64>,
    /// No byte still to come can change `start`.
    settled: bool,
    /// The window left out the lines after `start`.
    cut: bool,
    /// A whole line was not readable.
    damaged: bool,
    rows: Vec<(u64, Speech)>,
}

impl Reading {
    fn open(
        kind: TranscriptKind,
        input: &mut File,
        forms: &[String],
        marker: &str,
        reach: Reach,
    ) -> io::Result<Self> {
        let mut head = Vec::new();
        input.take(reach.head as u64).read_to_end(&mut head)?;
        let same_dir =
            |row: &Json| str_of(row, "cwd").is_some_and(|cwd| forms.iter().any(|f| f == cwd));
        let mut result = Self {
            settled: head.len() == reach.head,
            ..Self::default()
        };
        let mut first = true;
        for raw in head.split_inclusive(|b| *b == b'\n') {
            result.mark.advance(raw);
            let opening = std::mem::take(&mut first);
            let Some(row) = std::str::from_utf8(raw).ok().and_then(parse) else {
                continue;
            };
            if kind != TranscriptKind::Claude && opening {
                let valid = match kind {
                    TranscriptKind::Pi => str_of(&row, "type") == Some("session") && same_dir(&row),
                    TranscriptKind::Codex => {
                        str_of(&row, "type") == Some("session_meta")
                            && object(row.get("payload")).is_some_and(same_dir)
                    }
                    _ => false,
                };
                if !valid {
                    result.settled |= raw.ends_with(b"\n");
                    return Ok(result);
                }
            }
            let Some((false, text)) = visible(kind, &row) else {
                continue;
            };
            if (kind != TranscriptKind::Claude || same_dir(&row))
                && text.lines().any(|line| {
                    line.strip_prefix(marker).is_some_and(|suffix| {
                        suffix.starts_with(", working in ") || suffix.starts_with(", in ")
                    })
                })
            {
                // The opening handoff contains internal instructions. The daemon supplies
                // the original task separately, once, even after many session rotations.
                result.start = Some(result.mark.offset);
            }
            result.settled |= raw.ends_with(b"\n");
            break;
        }
        Ok(result)
    }

    /// Reads the whole lines between the mark and the end of this version.
    fn follow(&mut self, kind: TranscriptKind, input: &File, window: usize) -> io::Result<()> {
        let Some(start) = self.start else {
            return Ok(());
        };
        let (dev, ino, .., end) = self.version;
        let floor = end.saturating_sub(window as u64);
        self.cut = floor > start;
        let mut skip = false;
        if self.cut {
            self.rows.retain(|(at, _)| *at > floor);
            if floor >= self.mark.offset {
                self.mark = Mark::at(floor);
                skip = true;
            }
        }
        let size = usize::try_from(end.saturating_sub(self.mark.offset)).unwrap_or(usize::MAX);
        let mut bytes = vec![0; size];
        input.read_exact_at(&mut bytes, self.mark.offset)?;
        for raw in bytes.split_inclusive(|b| *b == b'\n') {
            if !raw.ends_with(b"\n") {
                break;
            }
            let at = self.mark.offset;
            self.mark.advance(raw);
            if std::mem::take(&mut skip) {
                continue;
            }
            let Some(row) = std::str::from_utf8(raw).ok().and_then(parse) else {
                self.damaged = true;
                continue;
            };
            let Some((assistant, text)) = visible(kind, &row) else {
                continue;
            };
            let Some(said) = str_of(&row, "timestamp").and_then(parse_ms) else {
                self.damaged = true;
                continue;
            };
            let speech = Speech {
                id: crate::json::sha256_hex(&format!("{dev}:{ino}:{at}")),
                at: said,
                assistant,
                text,
            };
            self.rows.push((at, speech));
        }
        Ok(())
    }

    /// The memory it holds, with the room that rows out of the window left behind.
    fn bytes(&self) -> usize {
        let texts = self
            .rows
            .iter()
            .map(|(_, row)| row.text.capacity() + row.id.capacity() + ROW_OVERHEAD);
        FILE_OVERHEAD
            + self.rows.capacity() * std::mem::size_of::<(u64, Speech)>()
            + texts.sum::<usize>()
    }
}

/// What the allocator adds to the two texts of a row.
const ROW_OVERHEAD: usize = 32;
/// The tail of a mark, the path and the fields of a reading.
const FILE_OVERHEAD: usize = 5 * 1024;

/// The reading of `file` as it stands, which goes on from `saved` when the
/// file only grew since.
fn read_file(
    kind: TranscriptKind,
    file: &Candidate,
    forms: &[String],
    marker: &str,
    saved: Option<Reading>,
    reach: Reach,
) -> io::Result<Reading> {
    let mut input = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&file.path)?;
    let meta = input.metadata()?;
    if !meta.is_file() || (meta.dev(), meta.ino()) != (file.identity.0, file.identity.1) {
        return Err(io::Error::other("transcript changed"));
    }
    let version = stamp(&meta);
    let mut reading = match saved {
        Some(saved) if saved.version == version => return Ok(saved),
        Some(saved) if saved.settled && saved.mark.continues(&input, saved.version, version) => {
            saved
        }
        _ => Reading::open(kind, &mut input, forms, marker, reach)?,
    };
    reading.version = version;
    reading.follow(kind, &input, reach.window)?;
    let after = stamp(&input.metadata()?);
    if after != version && after.6 <= version.6 {
        reading.version = Stamp::default();
        reading.settled = false;
    }
    Ok(reading)
}

/// The most bytes of first lines that one answer reads to learn whose files
/// they are: about 2,800 Codex rollouts. The next answer goes on from there.
const OWNER_BYTES: usize = 64 * CHUNK_BYTES;
const KNOWN_OWNERS: usize = 16_384;

/// The folder that the first line of a Codex or Pi transcript names. The line
/// is read again only when the file changed.
fn owner(kind: TranscriptKind, file: &Candidate, left: &mut usize) -> io::Result<Option<String>> {
    type Version = ((u64, u64, i64, i64), u64, u64);
    type Owners = HashMap<String, (Version, Option<String>)>;
    static KNOWN: LazyLock<Mutex<Owners>> = LazyLock::new(Default::default);
    let known = || KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let version = (file.identity, file.mtime_ms.to_bits(), file.len);
    if let Some((read, folder)) = known().get(&file.path)
        && *read == version
    {
        return Ok(folder.clone());
    }
    if *left == 0 {
        return Err(io::Error::other("too many transcripts of unknown folders"));
    }
    let (line, _, bytes) = read_first_line(&file.path, CHUNK_BYTES)?;
    *left = left.saturating_sub(bytes);
    let first = parse(&String::from_utf8_lossy(&line));
    let folder = first.as_ref().and_then(|row| match kind {
        TranscriptKind::Codex if str_of(row, "type") == Some("session_meta") => {
            str_of(object(row.get("payload"))?, "cwd")
        }
        TranscriptKind::Pi if str_of(row, "type") == Some("session") => str_of(row, "cwd"),
        _ => None,
    });
    let folder = folder.map(str::to_owned);
    let mut known = known();
    if known.len() >= KNOWN_OWNERS {
        known.clear();
    }
    known.insert(file.path.clone(), (version, folder.clone()));
    Ok(folder)
}

type Readings = HashMap<(TranscriptKind, String), Reading>;

/// Reads every transcript of the conversation, and returns with it what the
/// next read goes on from: a transcript that went away is not in it.
fn gather(
    homes: &Homes,
    forms: &[String],
    since: i64,
    marker: &str,
    harnesses: Vec<String>,
    mut saved: Readings,
    reach: Reach,
) -> (Discussion, Readings) {
    let mut result = Discussion::default();
    let mut kept = Readings::new();
    let mut budget = 4 * reach.window;
    let mut unknown = OWNER_BYTES;
    let mut seen = HashSet::new();
    for harness in harnesses {
        let Some(kind) = TranscriptKind::parse(&harness) else {
            result.partial = true;
            continue;
        };
        for file in candidates(kind, forms, since as f64, homes.of(kind)) {
            if kind != TranscriptKind::Claude {
                match owner(kind, &file, &mut unknown) {
                    Ok(Some(folder)) if forms.contains(&folder) => {}
                    Ok(_) => continue,
                    Err(_) => {
                        result.partial = true;
                        continue;
                    }
                }
            }
            if !seen.insert((file.identity.0, file.identity.1)) {
                continue;
            }
            let size = file.len.min(reach.window as u64) as usize;
            if size > budget || seen.len() > 128 {
                result.partial = true;
                return (result, kept);
            }
            budget -= size;
            let key = (kind, file.path.clone());
            let before = saved.remove(&key);
            let Ok(reading) = read_file(kind, &file, forms, marker, before, reach) else {
                result.partial = true;
                continue;
            };
            result.matched |= reading.start.is_some();
            result.partial |= reading.cut || reading.damaged;
            let rows = reading.rows.iter().map(|(_, row)| row);
            result
                .rows
                .extend(rows.filter(|row| row.at >= since).cloned());
            kept.insert(key, reading);
        }
    }
    (result, kept)
}

/// The readings of one open dialogue.
struct Dialogue {
    read_at: Instant,
    bytes: usize,
    files: Readings,
}

/// The dialogues of the desktop, by the folder and the marker of their thread.
#[derive(Default)]
struct Dialogues(HashMap<(Vec<String>, String), Dialogue>);

/// The most memory the readings of every dialogue hold together.
const HELD_BYTES: usize = 16 * 1024 * 1024;
/// An open dialogue is read every 2 s: past this delay it is closed.
const CLOSED_AFTER: Duration = Duration::from_secs(30);

impl Dialogues {
    /// Keeps the readings if they fit beside those of the other dialogues. Without
    /// room they are dropped, and the next read starts from zero.
    fn keep(&mut self, key: (Vec<String>, String), files: Readings, now: Instant) {
        self.0.remove(&key);
        self.close_idle(now);
        let bytes = files.values().map(Reading::bytes).sum();
        if self.held() + bytes <= HELD_BYTES {
            let read_at = now;
            self.0.insert(
                key,
                Dialogue {
                    read_at,
                    bytes,
                    files,
                },
            );
        }
    }

    fn held(&self) -> usize {
        self.0.values().map(|dialogue| dialogue.bytes).sum()
    }

    fn close_idle(&mut self, now: Instant) {
        self.0
            .retain(|_, dialogue| now.duration_since(dialogue.read_at) < CLOSED_AFTER);
    }
}

fn dialogues() -> MutexGuard<'static, Dialogues> {
    static OPEN: LazyLock<Mutex<Dialogues>> = LazyLock::new(Default::default);
    OPEN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Frees what the dialogues that nobody reads any more still hold.
pub(crate) fn close_idle() {
    dialogues().close_idle(Instant::now());
}

pub(crate) fn read(
    homes: &Homes,
    cwd: &str,
    since: i64,
    marker: &str,
    harnesses: Vec<String>,
) -> Discussion {
    let key = (cwd_forms(cwd), marker.to_owned());
    let saved = dialogues().0.remove(&key);
    let saved = saved.map_or_else(Readings::new, |dialogue| dialogue.files);
    let (result, files) = gather(homes, &key.0, since, marker, harnesses, saved, REACH);
    dialogues().keep(key, files, Instant::now());
    result
}

#[cfg(test)]
mod tests;

#[test]
fn scoped_visible_conversation_only() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.jsonl");
    let prompt = "You are thread t of project p (s)";
    for (kind, head, answer) in [
        (
            TranscriptKind::Claude,
            vec![
                json!({"type":"user","cwd":"/work","message":{"content":format!("prefix\n{prompt}, working in /work.")}}),
            ],
            json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"thinking","thinking":"private"},{"type":"text","text":"ok"},{"type":"tool_use","input":"secret"}]}}),
        ),
        (
            TranscriptKind::Pi,
            vec![
                json!({"type":"session","cwd":"/work"}),
                json!({"type":"message","message":{"role":"user","content":format!("{prompt}, in /work.")}}),
            ],
            json!({"type":"message","message":{"role":"assistant","content":[{"type":"toolCall","arguments":"private"},{"type":"text","text":"ok"}]}}),
        ),
        (
            TranscriptKind::Codex,
            vec![
                json!({"type":"session_meta","payload":{"cwd":"/work"}}),
                json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":format!("{prompt}, in /work.")}]}}),
            ],
            json!({"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"ok"}]}}),
        ),
    ] {
        let mut lines = head;
        lines.push(json!({"type":"user","message":{"role":"user","content":[{"type":"tool_result","text":"private"}]}}));
        lines.push(json!({"type":"assistant","isSidechain":true,"message":{"content":"private"}}));
        lines.push(answer);
        for line in &mut lines {
            line["timestamp"] = json!("2026-12-15T12:00:00Z");
        }
        fs::write(
            &path,
            lines
                .into_iter()
                .map(|line| format!("{line}\n"))
                .collect::<String>(),
        )
        .unwrap();
        let file = candidates_in(&[dir.path().display().to_string()], is_jsonl, 0.)
            .pop()
            .unwrap();
        let read = |cwd: &str, marker: &str| {
            read_file(kind, &file, &[cwd.into()], marker, None, REACH).unwrap()
        };
        let view = read("/work", prompt);
        assert!(view.start.is_some());
        assert_eq!(view.rows.len(), 1);
        assert_eq!(view.rows[0].1.text, "ok");
        assert!(read("/else", prompt).rows.is_empty());
        assert!(read("/work", "You are thread t2").rows.is_empty());
    }
}

#[cfg(test)]
mod crowd {
    use super::*;
    use serde_json::json;
    use std::time::{Duration, UNIX_EPOCH};

    const CWD: &str = "/work/a-b";
    const MARKER: &str = "You are thread t of project p (s)";

    struct Home(tempfile::TempDir);

    impl Home {
        fn new() -> Self {
            Self(tempfile::tempdir().unwrap())
        }

        fn folder(&self, kind: TranscriptKind) -> PathBuf {
            let folder = self.0.path().join(match kind {
                TranscriptKind::Claude => format!("projects/{}", claude_folder(CWD)),
                TranscriptKind::Codex => "sessions/2090/01/01".into(),
                TranscriptKind::Pi => format!("sessions/{}", pi_folder(CWD)),
            });
            fs::create_dir_all(&folder).unwrap();
            folder
        }

        /// Writes a transcript last written at second `at`, `len` bytes long at least.
        fn write(&self, kind: TranscriptKind, name: &str, at: u64, text: &str, len: u64) {
            let path = self.folder(kind).join(format!("rollout-{name}.jsonl"));
            fs::write(&path, text).unwrap();
            let file = File::options().write(true).open(&path).unwrap();
            if len > text.len() as u64 {
                file.set_len(len).unwrap();
            }
            file.set_modified(UNIX_EPOCH + Duration::from_secs(2_000_000_000 + at))
                .unwrap();
        }

        fn read(&self, kind: TranscriptKind) -> Discussion {
            let home = self.0.path().display().to_string();
            let homes = Homes {
                claude: home.clone(),
                codex: home.clone(),
                pi: home,
            };
            let name = match kind {
                TranscriptKind::Claude => "claude",
                TranscriptKind::Codex => "codex",
                TranscriptKind::Pi => "pi",
            };
            read(&homes, CWD, 0, MARKER, vec![name.into()])
        }
    }

    fn header(kind: TranscriptKind, cwd: &str) -> String {
        match kind {
            TranscriptKind::Claude => String::new(),
            TranscriptKind::Codex => {
                format!("{}\n", json!({"type":"session_meta","payload":{"cwd":cwd}}))
            }
            TranscriptKind::Pi => format!("{}\n", json!({"type":"session","cwd":cwd})),
        }
    }

    fn conversation(kind: TranscriptKind, cwd: &str, marker: &str) -> String {
        let at = "2026-12-15T12:00:00Z";
        let says = |role: &str, text: &str| match kind {
            TranscriptKind::Codex => {
                let block = if role == "user" {
                    "input_text"
                } else {
                    "output_text"
                };
                json!({"timestamp":at,"type":"response_item","payload":{"type":"message","role":role,"content":[{"type":block,"text":text}]}})
            }
            TranscriptKind::Pi => {
                json!({"timestamp":at,"type":"message","message":{"role":role,"content":[{"type":"text","text":text}]}})
            }
            TranscriptKind::Claude => {
                json!({"timestamp":at,"type":role,"cwd":cwd,"message":{"role":role,"content":[{"type":"text","text":text}]}})
            }
        };
        let prompt = says("user", &format!("{marker}, in {cwd}."));
        format!(
            "{}{prompt}\n{}\n",
            header(kind, cwd),
            says("assistant", "ok")
        )
    }

    #[test]
    fn newer_transcripts_of_other_folders_hide_nothing() {
        for kind in [TranscriptKind::Codex, TranscriptKind::Pi] {
            for (others, len) in [(267, 0), (5, MAX_SCAN_BYTES as u64)] {
                let home = Home::new();
                home.write(kind, "own", 0, &conversation(kind, CWD, MARKER), 0);
                let other = conversation(kind, "/work/a/b", MARKER);
                for index in 0..others {
                    home.write(kind, &index.to_string(), 1 + index, &other, len);
                }
                let seen = home.read(kind);
                assert!(seen.matched && !seen.partial, "{kind:?}, {others} others");
                assert_eq!(seen.rows.len(), 1);
            }
        }
    }

    #[test]
    fn a_folder_with_too_many_transcripts_says_partial() {
        for kind in [
            TranscriptKind::Claude,
            TranscriptKind::Codex,
            TranscriptKind::Pi,
        ] {
            let home = Home::new();
            home.write(kind, "own", 0, &conversation(kind, CWD, MARKER), 0);
            let other = conversation(kind, CWD, "You are thread u");
            for index in 0..127 {
                home.write(kind, &index.to_string(), 1 + index, &other, 0);
            }
            let seen = home.read(kind);
            assert!(
                seen.matched && !seen.partial,
                "{kind:?}, 128 of this folder"
            );
            home.write(kind, "last", 1000, &other, 0);
            let seen = home.read(kind);
            assert!(
                !seen.matched && seen.partial,
                "{kind:?}, 129 of this folder"
            );
        }
    }

    /// Each file costs one chunk, and there is one more than an answer can read:
    /// the next answer pays for that one alone, then for the conversation.
    #[test]
    fn a_search_for_the_owners_cut_short_says_partial_then_goes_on() {
        let kind = TranscriptKind::Codex;
        let home = Home::new();
        home.write(kind, "own", 0, &conversation(kind, CWD, MARKER), 0);
        let others = OWNER_BYTES / CHUNK_BYTES + 1;
        for index in 0..others as u64 {
            let name = index.to_string();
            home.write(kind, &name, 1 + index, "", CHUNK_BYTES as u64);
        }
        let seen = home.read(kind);
        assert!(!seen.matched && seen.partial);
        let seen = home.read(kind);
        assert!(seen.matched && !seen.partial);
    }

    #[test]
    fn a_transcript_that_changed_is_asked_again_for_its_folder() {
        let kind = TranscriptKind::Codex;
        let home = Home::new();
        let text = conversation(kind, CWD, MARKER);
        home.write(kind, "own", 0, &text[..20], 0);
        assert!(!home.read(kind).matched);
        home.write(kind, "own", 1, &text, 0);
        assert!(home.read(kind).matched);
        home.write(kind, "own", 2, &conversation(kind, "/else", MARKER), 0);
        assert!(!home.read(kind).matched);
        home.write(kind, "own", 3, "", 0);
        assert!(!home.read(kind).matched);
        let other = text.replace(CWD, "/work/a-c");
        assert_eq!(other.len(), text.len());
        home.write(kind, "own", 4, &other, 0);
        assert!(!home.read(kind).matched);
        home.write(kind, "own", 5, &text, 0);
        assert!(home.read(kind).matched);
    }
}
