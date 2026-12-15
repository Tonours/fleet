//! Text visible in a thread's own harness conversation. A directory can contain
//! unrelated sessions, including other workers using the same checkout.
use super::*;
use crate::time::parse_ms;
use std::os::unix::fs::OpenOptionsExt;

#[derive(Clone, Debug)]
pub(crate) struct Speech {
    pub id: String,
    pub at: i64,
    pub assistant: bool,
    pub text: String,
}

#[derive(Clone, Default)]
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

fn read_file(
    kind: TranscriptKind,
    file: &Candidate,
    forms: &[String],
    marker: &str,
) -> io::Result<Discussion> {
    let mut input = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&file.path)?;
    let meta = input.metadata()?;
    if !meta.is_file() || (meta.dev(), meta.ino()) != (file.identity.0, file.identity.1) {
        return Err(io::Error::other("transcript changed"));
    }
    let mut result = Discussion::default();
    let mut head = Vec::new();
    (&mut input)
        .take(CHUNK_BYTES as u64)
        .read_to_end(&mut head)?;
    let same_dir =
        |row: &Json| str_of(row, "cwd").is_some_and(|cwd| forms.iter().any(|f| f == cwd));
    let mut start = None;
    let mut offset = 0;
    for raw in head.split_inclusive(|b| *b == b'\n') {
        offset += raw.len();
        let Some(row) = std::str::from_utf8(raw).ok().and_then(parse) else {
            continue;
        };
        if kind != TranscriptKind::Claude && offset == raw.len() {
            let valid = match kind {
                TranscriptKind::Pi => str_of(&row, "type") == Some("session") && same_dir(&row),
                TranscriptKind::Codex => {
                    str_of(&row, "type") == Some("session_meta")
                        && object(row.get("payload")).is_some_and(same_dir)
                }
                _ => false,
            };
            if !valid {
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
            start = Some(offset);
        }
        break;
    }
    // The opening handoff contains internal instructions. The daemon supplies
    // the original task separately, once, even after many session rotations.
    let Some(mut offset) = start else {
        return Ok(result);
    };
    result.matched = true;
    let end = usize::try_from(meta.len()).unwrap_or(usize::MAX);
    let tail = end.saturating_sub(MAX_SCAN_BYTES);
    if tail > offset {
        result.partial = true;
        offset = tail;
    }
    let mut bytes = vec![0; end.saturating_sub(offset)];
    input.read_exact_at(&mut bytes, offset as u64)?;
    let mut skip = result.partial;
    for raw in bytes.split_inclusive(|b| *b == b'\n') {
        let pos = offset;
        offset += raw.len();
        if skip {
            skip = false;
            continue;
        }
        if !raw.ends_with(b"\n") {
            break;
        }
        let Some(row) = std::str::from_utf8(raw).ok().and_then(parse) else {
            result.partial = true;
            continue;
        };
        let Some((assistant, text)) = visible(kind, &row) else {
            continue;
        };
        let Some(at) = str_of(&row, "timestamp").and_then(parse_ms) else {
            result.partial = true;
            continue;
        };
        let id = crate::json::sha256_hex(&format!("{}:{}:{pos}", meta.dev(), meta.ino()));
        result.rows.push(Speech {
            id,
            at,
            assistant,
            text,
        });
    }
    Ok(result)
}

pub(crate) fn read(
    homes: &Homes,
    cwd: &str,
    since: i64,
    marker: &str,
    harnesses: Vec<String>,
) -> Discussion {
    let forms = cwd_forms(cwd);
    let mut result = Discussion::default();
    let mut budget = 64 * CHUNK_BYTES;
    let mut seen = HashSet::new();
    for harness in harnesses {
        let Some(kind) = TranscriptKind::parse(&harness) else {
            result.partial = true;
            continue;
        };
        for file in candidates(kind, &forms, since as f64, homes.of(kind)) {
            if !seen.insert((file.identity.0, file.identity.1)) {
                continue;
            }
            let size = file.len.min(MAX_SCAN_BYTES as u64) as usize;
            if size > budget || seen.len() > 128 {
                result.partial = true;
                return result;
            }
            budget -= size;
            static CACHE: LazyLock<Tails<Discussion>> = LazyLock::new(Default::default);
            let records = memo(&CACHE, kind, &forms, &file, Some(marker), || {
                let read = read_file(kind, &file, &forms, marker)?;
                let cacheable = !read.partial
                    && read.rows.iter().map(|r| r.text.len()).sum::<usize>() <= 128 * 1024;
                Ok((Some(read), cacheable))
            });
            match records {
                Ok(Some(read)) => {
                    result.matched |= read.matched;
                    result.partial |= read.partial;
                    result
                        .rows
                        .extend(read.rows.into_iter().filter(|r| r.at >= since));
                }
                _ => result.partial = true,
            }
        }
    }
    result
}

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
        let read = |cwd: &str, marker: &str| read_file(kind, &file, &[cwd.into()], marker).unwrap();
        let view = read("/work", prompt);
        assert!(view.matched);
        assert_eq!(view.rows.len(), 1);
        assert_eq!(view.rows[0].text, "ok");
        assert!(read("/else", prompt).rows.is_empty());
        assert!(read("/work", "You are thread t2").rows.is_empty());
    }
}
