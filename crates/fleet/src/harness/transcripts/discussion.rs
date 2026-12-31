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
    let mut seen = HashSet::new();
    for harness in harnesses {
        let Some(kind) = TranscriptKind::parse(&harness) else {
            result.partial = true;
            continue;
        };
        for file in candidates(kind, forms, since as f64, homes.of(kind)) {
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
