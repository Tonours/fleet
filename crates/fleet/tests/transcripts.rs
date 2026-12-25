//! Port of `test/transcripts.test.ts`.

mod common;

use common::{temp_dir, text};
use fleet::config::schema::ConfiguredHomes;
use fleet::harness::transcripts::{
    Budget, Failed, Homes, Turn, TurnCache, UsageEntry, limit_reset, read_context_size, read_turn,
    read_turn_cached, read_usage, resolve_homes,
};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde_json::{Value, json};
use std::fs::{self, File, FileTimes};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tempfile::TempDir;

const MIB: usize = 1024 * 1024;

fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_millis() as f64
}

struct Ctx {
    _root: TempDir,
    homes: Homes,
}

fn homes() -> Ctx {
    let root = temp_dir();
    let at = |name: &str| text(&root.path().join(name));
    let homes = Homes {
        claude: at("claude"),
        codex: at("codex"),
        pi: at("pi"),
    };
    Ctx { _root: root, homes }
}

fn work_dir() -> (TempDir, String) {
    let dir = temp_dir();
    let real = text(&fs::canonicalize(dir.path()).expect("realpath"));
    (dir, real)
}

fn jsonl(entries: &[Value]) -> String {
    let mut out = String::new();
    for entry in entries {
        match entry {
            Value::String(raw) => out.push_str(raw),
            other => out.push_str(&other.to_string()),
        }
        out.push('\n');
    }
    out
}

fn write(path: &str, body: &str, mtime_ms: f64) -> String {
    let path_buf = Path::new(path);
    fs::create_dir_all(path_buf.parent().expect("parent")).expect("mkdir");
    fs::write(path_buf, body).expect("write");
    File::options()
        .write(true)
        .open(path_buf)
        .expect("open")
        .set_times(
            FileTimes::new()
                .set_modified(UNIX_EPOCH + Duration::from_micros((mtime_ms * 1000.0) as u64)),
        )
        .expect("utimes");
    path.to_string()
}

fn join(parts: &[&str]) -> String {
    let mut path = PathBuf::new();
    for part in parts {
        path.push(part);
    }
    text(&path)
}

fn claude_dir(home: &str, cwd: &str) -> String {
    let name: String = cwd
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    join(&[home, "projects", &name])
}

fn claude_turn(cwd: &str, usage: Value, extra: Value) -> Value {
    let mut turn = json!({
        "type": "assistant",
        "isSidechain": false,
        "cwd": cwd,
        "message": {"role": "assistant", "usage": usage},
    });
    if let (Some(turn), Some(extra)) = (turn.as_object_mut(), extra.as_object()) {
        for (key, value) in extra {
            turn.insert(key.clone(), value.clone());
        }
    }
    turn
}

fn claude_usage(input: u64, created: u64, read: u64, out: u64) -> Value {
    json!({
        "input_tokens": input,
        "cache_creation_input_tokens": created,
        "cache_read_input_tokens": read,
        "output_tokens": out,
    })
}

fn turn(cwd: &str, input: u64) -> Value {
    claude_turn(cwd, claude_usage(input, 0, 0, 0), json!({}))
}

fn codex_dir(home: &str, at_ms: f64) -> String {
    let date = Timestamp::from_millisecond(at_ms as i64)
        .expect("timestamp")
        .to_zoned(TimeZone::system())
        .strftime("%Y/%m/%d")
        .to_string();
    join(&[home, "sessions", &date])
}

fn codex_meta(cwd: &str) -> Value {
    json!({"type": "session_meta", "payload": {"id": "s1", "cwd": cwd}})
}

fn codex_count(total: Option<u64>) -> Value {
    let info = match total {
        None => Value::Null,
        Some(total) => json!({
            "total_token_usage": {"total_tokens": total * 10},
            "last_token_usage": {
                "input_tokens": total.saturating_sub(100),
                "cached_input_tokens": 0,
                "output_tokens": 100,
                "total_tokens": total,
            },
        }),
    };
    json!({"type": "event_msg", "payload": {"type": "token_count", "info": info}})
}

fn pi_dir(home: &str, cwd: &str) -> String {
    let name = cwd
        .trim_start_matches(['/', '\\'])
        .replace(['/', '\\', ':'], "-");
    join(&[home, "sessions", &format!("--{name}--")])
}

fn pi_header(cwd: &str) -> Value {
    json!({"type": "session", "version": 3, "id": "p1", "timestamp": "2026-10-17T00:00:00.000Z", "cwd": cwd})
}

fn pi_turn(usage: Value, stop: &str) -> Value {
    json!({"type": "message", "message": {"role": "assistant", "stopReason": stop, "usage": usage}})
}

fn pi_total(total: u64) -> Value {
    pi_turn(json!({"totalTokens": total}), "stop")
}

fn since() -> f64 {
    now_ms() - 60_000.0
}

fn tokens(found: Option<fleet::harness::transcripts::ContextSize>) -> Option<(u64, String)> {
    found.map(|size| (size.tokens, size.transcript))
}

fn read(
    kind: &str,
    cwd: &str,
    since_ms: f64,
    homes: &Homes,
) -> Option<fleet::harness::transcripts::ContextSize> {
    read_context_size(kind, cwd, since_ms, homes, None)
}

// it: counts Claude Code's compactions in the transcript, before and after its last usage
#[test]
fn counts_claude_codes_compactions() {
    let h = homes();
    let (_keep, cwd) = work_dir();
    let none = json!({});
    let boundary = json!({"type": "system", "subtype": "compact_boundary", "content": "Conversation compacted"});
    let dir = claude_dir(&h.homes.claude, &cwd);
    write(
        &join(&[&dir, "s1.jsonl"]),
        &jsonl(&[
            boundary.clone(),
            claude_turn(&cwd, claude_usage(1, 1, 1, 1), none.clone()),
            boundary.clone(),
            claude_turn(&cwd, claude_usage(2, 2, 2, 2), none),
            boundary,
            json!({"type": "user", "message": {"content": "compact_boundary"}}),
        ]),
        now_ms(),
    );
    let size = read("claude", &cwd, since(), &h.homes).expect("size");
    assert_eq!((size.tokens, size.compactions), (8, 3));
}

// it: reads Claude Code's last main-thread usage in the session's folder, skipping sidechains, other folders, zero usages and malformed lines
#[test]
fn reads_claude_codes_last_main_thread_usage() {
    let h = homes();
    let (_keep, cwd) = work_dir();
    let none = json!({});
    let dir = claude_dir(&h.homes.claude, &cwd);
    let path = write(
        &join(&[&dir, "s1.jsonl"]),
        &jsonl(&[
            claude_turn(&cwd, claude_usage(1, 2, 3, 4), none.clone()),
            claude_turn(&cwd, claude_usage(2, 2108, 147_979, 327), none.clone()),
            json!({"type": "user", "message": {"content": "usage"}}),
            claude_turn(&cwd, claude_usage(9, 9, 9, 9), json!({"isSidechain": true})),
            claude_turn("/elsewhere", claude_usage(8, 8, 8, 8), none.clone()),
            claude_turn(&cwd, claude_usage(0, 0, 0, 0), none.clone()),
            claude_turn(
                &cwd,
                json!({"input_tokens": -1, "output_tokens": 5}),
                none.clone(),
            ),
            claude_turn(
                &cwd,
                json!({"input_tokens": 1, "cache_read_input_tokens": "9"}),
                none.clone(),
            ),
            json!({"type": "assistant", "cwd": cwd, "message": {"usage": null}}),
            json!(["usage"]),
            json!("{\"type\":\"assistant\",\"usage\": broken"),
        ]),
        now_ms(),
    );
    write(
        &join(&[&dir, "s1", "subagents", "agent-1.jsonl"]),
        &jsonl(&[claude_turn(&cwd, claude_usage(7, 7, 7, 7), none)]),
        now_ms(),
    );
    let size = read("claude", &cwd, since(), &h.homes).expect("size");
    assert_eq!(size.tokens, 2 + 2108 + 147_979 + 327);
    assert_eq!(size.transcript, path);
    assert!(size.at.parse::<Timestamp>().expect("iso").as_millisecond() as f64 > since());
}

// it: reads Codex's last token count from the rollout whose session_meta names the folder, skipping null info and zero totals
#[test]
fn reads_codexs_last_token_count() {
    let h = homes();
    let (_keep, cwd) = work_dir();
    let today = codex_dir(&h.homes.codex, now_ms());
    let mine = write(
        &join(&[&today, "rollout-a.jsonl"]),
        &jsonl(&[
            codex_meta(&cwd),
            codex_count(Some(5000)),
            codex_count(Some(77_068)),
            codex_count(None),
            codex_count(Some(0)),
            json!({"type": "event_msg", "payload": "token_count"}),
            json!({"type": "event_msg", "payload": {"type": "token_count", "info": {"last_token_usage": null}}}),
        ]),
        now_ms() - 5000.0,
    );
    write(
        &join(&[&today, "rollout-b.jsonl"]),
        &jsonl(&[codex_meta("/elsewhere"), codex_count(Some(999))]),
        now_ms(),
    );
    write(
        &join(&[&today, "other.jsonl"]),
        &jsonl(&[codex_meta(&cwd), codex_count(Some(1))]),
        now_ms(),
    );
    assert_eq!(
        tokens(read("codex", &cwd, since(), &h.homes)),
        Some((77_068, mine))
    );
}

// it: finds a Codex rollout in the day folder before the session's day, never older ones
#[test]
fn finds_a_codex_rollout_in_the_day_folder_before_the_sessions_day() {
    let h = homes();
    let (_keep, cwd) = work_dir();
    let start = now_ms();
    let day = 24.0 * 3_600_000.0;
    let path = write(
        &join(&[&codex_dir(&h.homes.codex, start - day), "rollout-y.jsonl"]),
        &jsonl(&[codex_meta(&cwd), codex_count(Some(1234))]),
        now_ms(),
    );
    write(
        &join(&[
            &codex_dir(&h.homes.codex, start - 3.0 * day),
            "rollout-z.jsonl",
        ]),
        &jsonl(&[codex_meta(&cwd), codex_count(Some(4321))]),
        now_ms(),
    );
    assert_eq!(
        tokens(read("codex", &cwd, start - 1000.0, &h.homes)),
        Some((1234, path.clone()))
    );
    fs::remove_file(&path).expect("rm");
    assert_eq!(tokens(read("codex", &cwd, start - 1000.0, &h.homes)), None);
}

// it: reads Pi's last assistant usage, skipping error and aborted turns and zero usages, with Pi's fallback sum
#[test]
fn reads_pis_last_assistant_usage() {
    let h = homes();
    let (_keep, cwd) = work_dir();
    let dir = pi_dir(&h.homes.pi, &cwd);
    let usage = |input, output, read, write, total: Option<u64>| {
        let mut usage =
            json!({"input": input, "output": output, "cacheRead": read, "cacheWrite": write});
        if let Some(total) = total {
            usage["totalTokens"] = json!(total);
        }
        usage
    };
    let path = write(
        &join(&[&dir, "2026-10-17_a.jsonl"]),
        &jsonl(&[
            pi_header(&cwd),
            pi_turn(usage(1, 1, 1, 0, Some(3)), "stop"),
            pi_turn(usage(52, 7, 10_432, 0, Some(10_491)), "stop"),
            pi_turn(usage(5, 5, 5, 5, Some(20)), "error"),
            pi_turn(usage(6, 6, 6, 6, Some(24)), "aborted"),
            pi_turn(usage(0, 0, 0, 0, Some(0)), "stop"),
            json!({"type": "message", "message": "usage"}),
            json!({"type": "message", "message": {"role": "user", "usage": {"totalTokens": 5}}}),
        ]),
        now_ms(),
    );
    assert_eq!(
        tokens(read("pi", &cwd, since(), &h.homes)),
        Some((10_491, path))
    );
    write(
        &join(&[&dir, "2026-10-17_b.jsonl"]),
        &jsonl(&[pi_header(&cwd), pi_turn(usage(100, 20, 3, 4, None), "stop")]),
        now_ms() + 1000.0,
    );
    assert_eq!(
        read("pi", &cwd, since(), &h.homes).map(|size| size.tokens),
        Some(127)
    );
}

// it: ignores a Pi file whose header names another folder
#[test]
fn ignores_a_pi_file_whose_header_names_another_folder() {
    let h = homes();
    let (_keep, cwd) = work_dir();
    let dir = pi_dir(&h.homes.pi, &cwd);
    write(
        &join(&[&dir, "header-only.jsonl"]),
        &pi_header(&cwd).to_string(),
        now_ms(),
    );
    write(
        &join(&[&dir, "x.jsonl"]),
        &jsonl(&[pi_header("/elsewhere"), pi_total(50)]),
        now_ms(),
    );
    assert_eq!(tokens(read("pi", &cwd, since(), &h.homes)), None);
}

// it: takes the newest valid transcript started after the session, and nothing older than the session
#[test]
fn takes_the_newest_valid_transcript_started_after_the_session() {
    let h = homes();
    let (_keep, cwd) = work_dir();
    let dir = claude_dir(&h.homes.claude, &cwd);
    let start = now_ms() - 10_000.0;
    write(
        &join(&[&dir, "old.jsonl"]),
        &jsonl(&[turn(&cwd, 1)]),
        start - 5000.0,
    );
    assert_eq!(tokens(read("claude", &cwd, start, &h.homes)), None);
    write(
        &join(&[&dir, "a.jsonl"]),
        &jsonl(&[turn(&cwd, 10)]),
        start + 1000.0,
    );
    let newer = write(
        &join(&[&dir, "b.jsonl"]),
        &jsonl(&[turn(&cwd, 20)]),
        start + 2000.0,
    );
    write(
        &join(&[&dir, "c.jsonl"]),
        &jsonl(&[turn("/elsewhere", 30)]),
        start + 3000.0,
    );
    assert_eq!(
        tokens(read("claude", &cwd, start, &h.homes)),
        Some((20, newer))
    );
}

// it: takes, with a marker, the newest transcript whose user message names it within its first MiB, never one that has it only in a tool result or an assistant turn
#[test]
fn takes_with_a_marker_the_newest_transcript_whose_user_message_names_it() {
    let h = homes();
    let (_keep, cwd) = work_dir();
    let dir = claude_dir(&h.homes.claude, &cwd);
    let start = now_ms() - 10_000.0;
    let marker = format!("tt92nas6zq of project security-fixes (ticket-pick), in {cwd}");
    let opening = format!(
        "<pasted_content id=\"3d95\">\nYou are discussion {marker} (a folder, no repository)."
    );
    let user_text = |content: &str| json!({"type": "user", "message": {"content": [{"type": "text", "text": content}]}});
    let mine = write(
        &join(&[&dir, "coordinator.jsonl"]),
        &jsonl(&[
            json!({"type": "user", "message": {"content": "/clear"}}),
            json!({"type": "user", "message": {"content": opening}}),
            turn(&cwd, 90_000),
        ]),
        start + 1000.0,
    );
    let worker = write(
        &join(&[&dir, "worker.jsonl"]),
        &jsonl(&[
            json!({"type": "user", "message": {"content": "Read common.md"}}),
            json!({"type": "user", "message": {"content": [{"type": "tool_result", "content": opening}]}}),
            json!({"type": "assistant", "cwd": cwd, "message": {"content": [{"type": "text", "text": opening}]}}),
            turn(&cwd, 230_000),
        ]),
        start + 2000.0,
    );
    let with = |marker: &str| read_context_size("claude", &cwd, start, &h.homes, Some(marker));
    assert_eq!(
        read("claude", &cwd, start, &h.homes).map(|size| size.transcript),
        Some(worker)
    );
    assert_eq!(tokens(with(&marker)), Some((90_000, mine.clone())));
    write(
        &mine,
        &jsonl(&[
            json!({"type": "user", "message": {"content": "x".repeat(MIB)}}),
            user_text(&opening),
            turn(&cwd, 90_000),
        ]),
        start + 1000.0,
    );
    assert_eq!(tokens(with(&marker)), None);
    write(
        &mine,
        &jsonl(&[user_text(&opening), turn(&cwd, 90_000)]),
        start + 1000.0,
    );
    assert_eq!(with(&marker).map(|size| size.transcript), Some(mine));
    assert_eq!(tokens(with("nothing of project x")), None);

    let today = codex_dir(&h.homes.codex, now_ms());
    let user_item = |content: &str, role: &str| {
        json!({"type": "response_item", "payload": {"type": "message", "role": role,
            "content": [{"type": "input_text", "text": content}]}})
    };
    let rollout = write(
        &join(&[&today, "rollout-a.jsonl"]),
        &jsonl(&[
            codex_meta(&cwd),
            user_item(&opening, "user"),
            codex_count(Some(80_000)),
        ]),
        now_ms() - 5000.0,
    );
    write(
        &join(&[&today, "rollout-b.jsonl"]),
        &jsonl(&[
            codex_meta(&cwd),
            user_item(&opening, "developer"),
            codex_count(Some(200_000)),
        ]),
        now_ms(),
    );
    let codex = |marker: &str| read_context_size("codex", &cwd, since(), &h.homes, Some(marker));
    assert_eq!(tokens(codex(&marker)), Some((80_000, rollout)));
    assert_eq!(tokens(codex("nothing of project x")), None);

    let pis = pi_dir(&h.homes.pi, &cwd);
    let pi_user = |content: &str, role: &str| json!({"type": "message", "message": {"role": role, "content": [{"type": "text", "text": content}]}});
    let session = write(
        &join(&[&pis, "a.jsonl"]),
        &jsonl(&[pi_header(&cwd), pi_user(&opening, "user"), pi_total(70_000)]),
        now_ms() - 5000.0,
    );
    write(
        &join(&[&pis, "b.jsonl"]),
        &jsonl(&[
            pi_header(&cwd),
            pi_user(&opening, "toolResult"),
            pi_total(200_000),
        ]),
        now_ms(),
    );
    let pi = |marker: &str| read_context_size("pi", &cwd, since(), &h.homes, Some(marker));
    assert_eq!(tokens(pi(&marker)), Some((70_000, session)));
    assert_eq!(tokens(pi("nothing of project x")), None);
}

// it: matches a symlinked folder by its real path, keeps a removed folder as given, and returns null without a home or for another kind
#[test]
fn matches_a_symlinked_folder_by_its_real_path() {
    let h = homes();
    let (_keep, real) = work_dir();
    let links = temp_dir();
    let link = text(&links.path().join("link"));
    symlink(&real, &link).expect("symlink");
    write(
        &join(&[&claude_dir(&h.homes.claude, &real), "s.jsonl"]),
        &jsonl(&[turn(&real, 3)]),
        now_ms(),
    );
    assert_eq!(
        read("claude", &link, since(), &h.homes).map(|size| size.tokens),
        Some(3)
    );
    let gone_root = temp_dir();
    let gone = text(&gone_root.path().join("removed-worktree"));
    write(
        &join(&[&pi_dir(&h.homes.pi, &gone), "s.jsonl"]),
        &jsonl(&[pi_header(&gone), pi_total(44)]),
        now_ms(),
    );
    assert_eq!(
        read("pi", &gone, since(), &h.homes).map(|size| size.tokens),
        Some(44)
    );
    assert_eq!(tokens(read("codex", &real, since(), &h.homes)), None);
    assert_eq!(tokens(read("fake", &real, since(), &h.homes)), None);
}

// it: reads backwards in bounded chunks: a split line, a multi-byte character on the boundary, a line longer than a chunk, nothing past 16 MiB
#[test]
fn reads_backwards_in_bounded_chunks() {
    let h = homes();
    let (_keep, base) = work_dir();
    let cwd = join(&[&base, "café"]);
    fs::create_dir(&cwd).expect("mkdir");
    let dir = claude_dir(&h.homes.claude, &cwd);
    let usage = format!("{}\n", turn(&cwd, 11));
    let accent = usage[..usage.find('é').expect("accent")].len();
    let suffix = MIB + accent + 1 - usage.len();
    write(
        &join(&[&dir, "split.jsonl"]),
        &format!("{}\n{usage}{}\n", "x".repeat(100), "y".repeat(suffix - 1)),
        now_ms(),
    );
    assert_eq!(
        read("claude", &cwd, since(), &h.homes).map(|size| size.tokens),
        Some(11)
    );
    fs::remove_dir_all(&dir).expect("rm");

    let long = claude_turn(
        &cwd,
        claude_usage(12, 0, 0, 0),
        json!({"padding": "z".repeat(3 * MIB)}),
    );
    write(
        &join(&[&dir, "long.jsonl"]),
        &format!("{long}\n{}\n", "w".repeat(100)),
        now_ms(),
    );
    assert_eq!(
        read("claude", &cwd, since(), &h.homes).map(|size| size.tokens),
        Some(12)
    );
    fs::remove_dir_all(&dir).expect("rm");

    let filler = format!("{}\n", "f".repeat(MIB - 1)).repeat(16);
    write(
        &join(&[&dir, "far.jsonl"]),
        &format!("{}\n{filler}", turn(&cwd, 13)),
        now_ms(),
    );
    assert_eq!(tokens(read("claude", &cwd, since(), &h.homes)), None);
}

// it: defaults each harness home under the user's home and keeps configured ones
#[test]
fn defaults_each_harness_home_under_the_users_home() {
    let defaults = resolve_homes(&ConfiguredHomes::default(), Some("/work/me"));
    assert_eq!(
        (
            defaults.claude.as_str(),
            defaults.codex.as_str(),
            defaults.pi.as_str()
        ),
        ("/work/me/.claude", "/work/me/.codex", "/work/me/.pi/agent")
    );
    let configured = ConfiguredHomes {
        codex: Some("/x/codex".to_string()),
        ..ConfiguredHomes::default()
    };
    assert_eq!(
        resolve_homes(&configured, Some("/work/me")).codex,
        "/x/codex"
    );
}

fn probe(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_fleet-context-size"))
        .args(args)
        .output()
        .expect("run probe")
}

// it: prints the size as JSON, exits 1 when there is none, 2 on a usage error
#[test]
fn context_size_prints_json_exits_1_without_a_size_and_2_on_a_usage_error() {
    let h = homes();
    let (_keep, cwd) = work_dir();
    write(
        &join(&[&pi_dir(&h.homes.pi, &cwd), "s.jsonl"]),
        &jsonl(&[pi_header(&cwd), pi_total(321)]),
        now_ms(),
    );
    let found = probe(&["--harness", "pi", "--cwd", &cwd, "--home", &h.homes.pi]);
    assert_eq!(found.status.code(), Some(0));
    let value: Value = serde_json::from_slice(&found.stdout).expect("json");
    assert_eq!(value["tokens"], 321);
    let none = probe(&[
        "--harness",
        "claude",
        "--cwd",
        &cwd,
        "--home",
        &h.homes.claude,
    ]);
    assert_eq!(none.status.code(), Some(1));
    assert!(none.stdout.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&none.stderr),
        format!("no transcript with a context size for claude in {cwd}\n")
    );
    let later = Timestamp::from_millisecond(now_ms() as i64 + 3_600_000)
        .expect("timestamp")
        .strftime("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string();
    let later = probe(&[
        "--harness",
        "pi",
        "--cwd",
        &cwd,
        "--home",
        &h.homes.pi,
        "--since",
        &later,
    ]);
    assert_eq!(later.status.code(), Some(1));
    let bad: Vec<Vec<&str>> = vec![
        vec![],
        vec!["--harness", "gemini", "--cwd", &cwd],
        vec!["--harness", "pi"],
        vec!["--harness", "pi", "--cwd", "relative"],
        vec!["--harness", "pi", "--cwd", &cwd, "--since", "yesterday"],
        vec!["--harness", "pi", "--cwd", &cwd, "--extra"],
    ];
    for args in bad {
        let result = probe(&args);
        assert_eq!(result.status.code(), Some(2), "{}", args.join(" "));
        assert!(String::from_utf8_lossy(&result.stderr).contains("\nusage: context-size "));
    }
}

fn claude_call(cwd: &str, name: &str, input: Value, sidechain: bool) -> Value {
    json!({
        "type": "assistant",
        "isSidechain": sidechain,
        "cwd": cwd,
        "message": {"role": "assistant", "content": [{"type": "tool_use", "id": "t", "name": name, "input": input}]},
    })
}

fn claude_result(sidechain: bool) -> Value {
    json!({
        "type": "user",
        "isSidechain": sidechain,
        "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t", "content": "ok"}]},
    })
}

fn pi_call(name: &str, arguments: Value) -> Value {
    json!({
        "type": "message",
        "timestamp": "2026-10-30T10:00:00.000Z",
        "message": {"role": "assistant", "stopReason": "toolUse", "content": [
            {"type": "text", "text": "go"},
            {"type": "toolCall", "id": "c", "name": name, "arguments": arguments},
        ]},
    })
}

fn pi_result() -> Value {
    json!({"type": "message", "message": {"role": "toolResult", "toolCallId": "c", "content": [{"type": "text", "text": "ok"}]}})
}

fn pi_user() -> Value {
    json!({"type": "message", "message": {"role": "user", "content": [{"type": "text", "text": "continue"}]}})
}

fn pi_stop(reason: &str, message: &str) -> Value {
    json!({
        "type": "message",
        "timestamp": "2026-10-30T10:05:00.000Z",
        "message": {"role": "assistant", "stopReason": reason, "errorMessage": message, "content": []},
    })
}

fn turn_of(kind: &str, entries: &[Value]) -> Option<Turn> {
    let h = homes();
    let (_keep, cwd) = work_dir();
    let (dir, header) = match kind {
        "pi" => (pi_dir(&h.homes.pi, &cwd), pi_header(&cwd)),
        _ => (
            claude_dir(&h.homes.claude, &cwd),
            json!({"type": "summary"}),
        ),
    };
    let mut all = vec![header];
    all.extend(entries.iter().cloned());
    write(&join(&[&dir, "a.jsonl"]), &jsonl(&all), now_ms());
    read_turn(kind, &cwd, since(), &h.homes, None)
}

// it: reads no turn for Codex even when its rollout names the folder
#[test]
fn reads_no_turn_for_a_codex_rollout() {
    let h = homes();
    let (_keep, cwd) = work_dir();
    let today = codex_dir(&h.homes.codex, now_ms());
    write(
        &join(&[&today, "rollout-a.jsonl"]),
        &jsonl(&[codex_meta(&cwd), codex_count(Some(5000))]),
        now_ms(),
    );
    assert_eq!(read_turn("codex", &cwd, since(), &h.homes, None), None);
}

// it: reads Claude's newest main-chain tool call, running until a result follows, ignoring sidechains
#[test]
fn reads_claudes_newest_main_chain_tool_call() {
    let cwd = "/x";
    let running = turn_of(
        "claude",
        &[
            claude_call(cwd, "Read", json!({"file_path": "/a"}), false),
            claude_result(false),
            claude_call(
                cwd,
                "Bash",
                json!({"command": "cargo test", "description": "d"}),
                false,
            ),
            claude_call(cwd, "Task", json!({"prompt": "side"}), true),
            claude_result(true),
        ],
    )
    .expect("turn");
    assert_eq!(running.tool.as_deref(), Some("Bash: cargo test"));
    assert!(running.running);
    assert_eq!(running.failed, None);
    let finished = turn_of(
        "claude",
        &[
            claude_call(cwd, "Grep", json!({"pattern": "p"}), false),
            claude_result(false),
        ],
    )
    .expect("turn");
    assert_eq!(finished.tool.as_deref(), Some("Grep: p"));
    assert!(!finished.running);
    let bare = turn_of("claude", &[claude_call(cwd, "Skill", json!({}), false)]).expect("turn");
    assert_eq!(bare.tool.as_deref(), Some("Skill"));
    let long = turn_of(
        "claude",
        &[claude_call(
            cwd,
            "Bash",
            json!({"command": "x".repeat(300)}),
            false,
        )],
    )
    .expect("turn");
    assert_eq!(long.tool.map(|tool| tool.len()), Some("Bash: ".len() + 120));
}

// it: names a command by its first line, and a reply to the owner by its command alone
#[test]
fn names_a_command_by_its_first_line_and_a_private_reply_by_its_command_alone() {
    for (command, shown) in [
        ("cargo test\ngit status", "cargo test"),
        ("\n  cargo test\ngit status", "cargo test"),
        (
            "cat > note.md <<'END'\nPrivate words\nEND",
            "cat > note.md <<'END'",
        ),
        (
            "fleet inbox op --file /dev/stdin <<'REPLY_op'\nPrivate words\nREPLY_op",
            "fleet inbox",
        ),
        ("fleet inbox op --text 'Private words'", "fleet inbox"),
        (
            "printf 'Private words' | fleet inbox op --file /dev/stdin",
            "fleet inbox",
        ),
        ("fleet  inbox op --text 'Private words'", "fleet inbox"),
        ("fleet\tinbox op --text 'Private words'", "fleet inbox"),
        ("fleet \\\n  inbox op --text 'Private words'", "fleet inbox"),
        ("fleet in\\\nbox op --text 'Private words'", "fleet inbox"),
        ("'fleet' \"inbox\" op --text 'Private words'", "fleet inbox"),
        (
            "'/opt/an app/fleet' inbox op --text 'Private words'",
            "fleet inbox",
        ),
        (
            "cd /work && A=1 /opt/fleet  inbox op --text 'Private words'",
            "fleet inbox",
        ),
        (
            "printf 'Private words' > r.md; fleet  inbox op --file r.md",
            "fleet inbox",
        ),
    ] {
        for (kind, name, call) in [
            (
                "claude",
                "Bash",
                claude_call("/x", "Bash", json!({"command": command}), false),
            ),
            ("pi", "bash", pi_call("bash", json!({"command": command}))),
        ] {
            let tool = turn_of(kind, &[call]).expect("turn").tool;
            assert_eq!(tool, Some(format!("{name}: {shown}")), "{kind}: {command}");
        }
    }
}

/// A command can answer under another name of the program. No other tool can.
#[test]
fn names_the_tool_alone_when_its_command_can_hold_a_private_reply() {
    for (name, input, shown) in [
        (
            "Bash",
            json!({"command": "$FLEET inbox op --text 'Private words'"}),
            "Bash",
        ),
        (
            "Bash",
            json!({"command": "\"${FLEET}\" \"inbox\" op --text 'Private words'"}),
            "Bash",
        ),
        (
            "Bash",
            json!({"command": "x=; fleet in${x}box op --file <(printf 'Private words')"}),
            "Bash",
        ),
        (
            "Bash",
            json!({"command": "fleet --pretty inbox op --text 'Private words'"}),
            "Bash",
        ),
        (
            "Bash",
            json!({"command": "cat inboxes.md"}),
            "Bash: cat inboxes.md",
        ),
        ("Grep", json!({"pattern": "inbox"}), "Grep: inbox"),
        ("Read", json!({"file_path": "/inbox"}), "Read: /inbox"),
    ] {
        let what = input.to_string();
        let turn = turn_of("claude", &[claude_call("/x", name, input, false)]).expect("turn");
        assert_eq!(turn.tool.as_deref(), Some(shown), "{what}");
    }
}

// it: reads a Claude transcript with no tool call as no tool and not running
#[test]
fn reads_a_transcript_with_no_tool_call() {
    let turn = turn_of("claude", &[turn("/x", 5)]).expect("turn");
    assert_eq!(turn.tool, None);
    assert!(!turn.running);
}

// it: reads Pi's newest tool call and whether its result follows
#[test]
fn reads_pis_newest_tool_call() {
    let running = turn_of(
        "pi",
        &[
            pi_call("read", json!({"file_path": "/a"})),
            pi_result(),
            pi_call("bash", json!({"command": "sleep 900"})),
        ],
    )
    .expect("turn");
    assert_eq!(running.tool.as_deref(), Some("bash: sleep 900"));
    assert!(running.running);
    assert_eq!(running.failed, None);
    let finished = turn_of(
        "pi",
        &[pi_call("bash", json!({"command": "ls"})), pi_result()],
    )
    .expect("turn");
    assert!(!finished.running);
    let mut call = pi_call("bash", json!({"command": "ls"}));
    call["message"]["content"][1]
        .as_object_mut()
        .expect("call")
        .remove("id");
    let mut result = pi_result();
    result["message"]
        .as_object_mut()
        .expect("result")
        .remove("toolCallId");
    let anonymous = turn_of("pi", &[call.clone()]).expect("turn");
    assert!(anonymous.running);
    let anonymous = turn_of("pi", &[call, result]).expect("turn");
    assert!(!anonymous.running);
    assert_eq!(turn_of("pi", &[]).expect("turn").tool, None);
}

// it: reads a Pi turn that stopped on an error, never an aborted one or one followed by a user entry
#[test]
fn reads_a_pi_turn_that_stopped_on_an_error() {
    let call = pi_call("bash", json!({"command": "ls"}));
    let failed = turn_of(
        "pi",
        &[
            call.clone(),
            pi_result(),
            pi_stop("error", &"429 rate limit ".repeat(30)),
        ],
    )
    .expect("turn");
    let Some(Failed { at, message, until }) = failed.failed else {
        panic!("failed");
    };
    assert_eq!(at, "2026-10-30T10:05:00.000Z");
    assert_eq!(message.chars().count(), 200);
    assert_eq!(until, None);
    assert_eq!(failed.tool.as_deref(), Some("bash: ls"));
    assert_eq!(
        turn_of("pi", &[call.clone(), pi_stop("aborted", "x")])
            .expect("turn")
            .failed,
        None
    );
    assert_eq!(
        turn_of("pi", &[call, pi_stop("error", "x"), pi_user()])
            .expect("turn")
            .failed,
        None
    );
    assert_eq!(
        turn_of("pi", &[pi_user(), pi_stop("error", "boom")])
            .expect("turn")
            .failed,
        Some(Failed {
            at: "2026-10-30T10:05:00.000Z".into(),
            message: "boom".into(),
            until: None,
        })
    );
}

fn until_of(kind: &str, entry: Value) -> Option<String> {
    turn_of(kind, &[entry]).and_then(|turn| turn.failed)?.until
}

fn claude_user(text: &str) -> Value {
    json!({"type": "user", "message": {"role": "user", "content": text}})
}

fn claude_error(error: &str, text: &str) -> Value {
    json!({
        "type": "assistant",
        "timestamp": "2026-10-30T10:05:00.000Z",
        "isApiErrorMessage": true,
        "error": error,
        "message": {"role": "assistant", "content": [{"type": "text", "text": text}]},
    })
}

// it: reads a usage limit and its reset from a Pi error, never from a transient 429
#[test]
fn reads_a_usage_limit_from_a_pi_error() {
    let cases = [
        (
            "Cloud Code Assist API error (429): You have exhausted your capacity on this model. Your quota will reset after 1h49m1s.",
            Some("2026-10-30T11:54:01.000Z"),
        ),
        (
            "Codex error: The usage limit has been reached",
            Some("2026-10-30T11:05:00.000Z"),
        ),
        (
            "429 Insufficient balance or no resource package. Please recharge.",
            Some("2026-10-30T11:05:00.000Z"),
        ),
        (
            "You've hit your usage limit for Opus. Your usage limits will reset when your monthly cycle ends",
            Some("2026-10-30T11:05:00.000Z"),
        ),
        (
            "429 You exceeded your current quota, please check your plan and billing details.",
            Some("2026-10-30T11:05:00.000Z"),
        ),
        (
            r#"429: {"code":"1302","message":"Rate limit reached for requests"}"#,
            None,
        ),
        (
            "429 Quota exceeded for quota metric 'Generate requests' and limit 'requests per minute'",
            None,
        ),
        (
            r#"429 {"error":{"type":"rate_limit_error","message":"The engine is currently overloaded, please try again later"},"type":"error"}"#,
            None,
        ),
    ];
    for (text, until) in cases {
        assert_eq!(
            until_of("pi", pi_stop("error", text)).as_deref(),
            until,
            "{text}"
        );
    }
}

// it: reads a Claude usage-limit stop and its reset, never another Claude API error or a rate_limit that names no limit
#[test]
fn reads_a_usage_limit_from_a_claude_api_error() {
    let text = "You've hit your individual spend limit \u{b7} run /usage-credits to ask your admin for a higher limit \u{b7} your session limit resets 3pm (Europe/Paris)";
    let failed = turn_of("claude", &[claude_error("rate_limit", text)])
        .and_then(|turn| turn.failed)
        .expect("limit");
    assert_eq!(failed.at, "2026-10-30T10:05:00.000Z");
    assert_eq!(failed.message, text);
    assert_eq!(failed.until.as_deref(), Some("2026-10-30T14:00:00.000Z"));
    assert_eq!(
        turn_of("claude", &[claude_error("server_error", "API Error: 500")])
            .expect("turn")
            .failed,
        None
    );
    assert_eq!(
        turn_of(
            "claude",
            &[claude_error("rate_limit", "API Error: 429 rate limited")]
        )
        .expect("turn")
        .failed,
        None
    );
    assert_eq!(
        turn_of(
            "claude",
            &[claude_error("rate_limit", text), claude_user("go on")]
        )
        .expect("turn")
        .failed,
        None
    );
}

// it: resets a limit at the named clock time after the stop, a named date, or a duration, else an hour later
#[test]
fn resets_a_limit_at_the_time_it_names() {
    let at: Timestamp = "2026-10-30T10:05:00Z".parse().expect("at");
    let reset = |text: &str| limit_reset(text, at).to_string();
    assert_eq!(reset("· resets 3pm (Europe/Paris)"), "2026-10-30T14:00:00Z");
    assert_eq!(
        reset("· resets 8am (Europe/London)"),
        "2026-10-31T08:00:00Z"
    );
    assert_eq!(
        reset("resets 12:30am (Europe/Paris)"),
        "2026-10-30T23:30:00Z"
    );
    assert_eq!(reset("resets 12pm (Europe/Paris)"), "2026-10-30T11:00:00Z");
    assert_eq!(
        reset("your weekly limit resets Nov 2 at 9am (Europe/Paris)"),
        "2026-11-02T08:00:00Z"
    );
    assert_eq!(
        reset("your weekly limit resets Oct 5 at 9am (Europe/Paris)"),
        "2027-10-05T07:00:00Z"
    );
    assert_eq!(reset("quota will reset after 2d3m"), "2026-11-01T10:08:00Z");
    assert_eq!(reset("resets 3pm (Mars/Olympus)"), "2026-10-30T11:05:00Z");
    assert_eq!(reset("limit reached"), "2026-10-30T11:05:00Z");
}

fn claude_parallel(id: &str, name: &str) -> Value {
    json!({
        "type": "assistant",
        "cwd": "/x",
        "message": {"role": "assistant", "content": [{"type": "tool_use", "id": id, "name": name, "input": {}}]},
    })
}

fn claude_done(id: &str) -> Value {
    json!({
        "type": "user",
        "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": id, "content": "ok"}]},
    })
}

// it: keeps the newest tool call running while only an older parallel call's result follows it
#[test]
fn keeps_the_newest_call_running_past_an_older_parallel_result() {
    let running = turn_of(
        "claude",
        &[
            claude_parallel("a", "Read"),
            claude_parallel("b", "Task"),
            claude_done("a"),
        ],
    )
    .expect("turn");
    assert_eq!(running.tool.as_deref(), Some("Task"));
    assert!(running.running);
    let done = turn_of(
        "claude",
        &[
            claude_parallel("a", "Read"),
            claude_parallel("b", "Task"),
            claude_done("a"),
            claude_done("b"),
        ],
    )
    .expect("turn");
    assert!(!done.running);
    let anonymous = turn_of(
        "claude",
        &[
            claude_parallel("a", "Read"),
            claude_parallel("b", "Task"),
            json!({"type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "content": "ok"}]}}),
        ],
    )
    .expect("turn");
    assert!(anonymous.running);
}

// it: finds a tool call within 1000 lines of the settled entry and not past them
#[test]
fn finds_the_tool_call_only_within_a_thousand_lines_of_the_settled_entry() {
    let with_filler = |count: usize| {
        let mut entries = vec![claude_parallel("a", "Read"), claude_done("a")];
        entries.extend((0..count).map(|_| json!({"type": "system"})));
        entries.push(turn("/x", 5));
        turn_of("claude", &entries).expect("turn")
    };
    assert_eq!(with_filler(998).tool.as_deref(), Some("Read"));
    assert_eq!(with_filler(999).tool, None);
}

// it: reads a Pi error that carries a partial tool call, and drops it after a branch summary
#[test]
fn reads_a_pi_error_with_a_partial_tool_call_and_drops_it_after_a_branch_summary() {
    let mut partial = pi_call("bash", json!({"command": "ls"}));
    partial["timestamp"] = json!("2026-10-30T10:05:00.000Z");
    partial["message"]["stopReason"] = json!("error");
    partial["message"]["errorMessage"] = json!("429");
    let failed = turn_of("pi", &[partial.clone()]).expect("turn");
    assert_eq!(
        failed.failed,
        Some(Failed {
            at: "2026-10-30T10:05:00.000Z".into(),
            message: "429".into(),
            until: None,
        })
    );
    assert_eq!(
        turn_of(
            "pi",
            &[
                pi_stop("error", "x"),
                json!({"type": "branch_summary", "summary": "s"})
            ]
        )
        .expect("turn")
        .failed,
        None
    );
}

fn at(iso: &str) -> i64 {
    fleet::time::parse_ms(iso).expect("instant")
}

fn usage(at_iso: &str, input: u64, cached: u64, output: u64) -> UsageEntry {
    UsageEntry {
        at_ms: at(at_iso),
        input,
        cached,
        output,
    }
}

fn claude_snapshot(cwd: &str, id: &str, at_iso: &str, out: u64, extra: Value) -> Value {
    let mut call = claude_turn(cwd, claude_usage(10, 20, 30, out), extra);
    call["timestamp"] = json!(at_iso);
    call["message"]["id"] = json!(id);
    call
}

// it: sums Claude calls once per message id, in this cwd only, with subagents and without print-mode runs
#[test]
fn sums_claude_calls_once_per_message_id_in_this_cwd_only() {
    let ctx = homes();
    let root = temp_dir();
    let cwd = join(&[&text(&fs::canonicalize(root.path()).expect("real")), "a-b"]);
    let foreign = join(&[&text(&fs::canonicalize(root.path()).expect("real")), "a_b"]);
    fs::create_dir_all(&cwd).expect("cwd");
    let dir = claude_dir(&ctx.homes.claude, &cwd);
    assert_eq!(dir, claude_dir(&ctx.homes.claude, &foreign));
    write(
        &join(&[&dir, "s1.jsonl"]),
        &jsonl(&[
            claude_snapshot(&cwd, "m1", "2026-11-14T10:00:02.000Z", 8, json!({})),
            claude_snapshot(&cwd, "m1", "2026-11-14T10:00:01.000Z", 4, json!({})),
            claude_snapshot(&cwd, "m1", "2026-11-14T12:00:03.000+02:00", 8, json!({})),
            claude_snapshot(&foreign, "m2", "2026-11-14T10:00:04.000Z", 5, json!({})),
            claude_snapshot(
                &cwd,
                "m3",
                "2026-11-14T10:00:05.000Z",
                6,
                json!({"entrypoint": "sdk-cli"}),
            ),
            json!({"type": "user", "cwd": cwd, "timestamp": "2026-11-14T10:00:00.000Z"}),
        ]),
        now_ms(),
    );
    write(
        &join(&[&dir, "s1", "subagents", "agent-a.jsonl"]),
        &jsonl(&[claude_snapshot(
            &cwd,
            "m4",
            "2026-11-14T10:00:06.000Z",
            7,
            json!({"isSidechain": true}),
        )]),
        now_ms(),
    );
    let read = read_usage(
        "claude",
        &cwd,
        since(),
        since(),
        &ctx.homes,
        &mut Budget::default(),
    )
    .expect("kind");
    assert_eq!(
        read.entries,
        [
            usage("2026-11-14T10:00:01.000Z", 60, 30, 8),
            usage("2026-11-14T10:00:06.000Z", 60, 30, 7),
        ]
    );
    assert_eq!(read.files, 2);
    assert!(!read.partial && !read.no_home);
    assert_eq!(read.lines.first(), Some(&at("2026-11-14T10:00:00.000Z")));
    assert!(!read.lines.contains(&at("2026-11-14T10:00:04.000Z")));
}

fn codex_rollout(cwd: &str, source: &str, totals: &[(&str, u64, u64, u64)]) -> String {
    let mut lines = vec![
        json!({"type": "session_meta", "timestamp": "2026-11-14T09:00:00.000Z", "payload": {"id": "r1", "cwd": cwd, "source": source}}),
    ];
    for (at_iso, input, cached, output) in totals {
        lines.push(json!({"timestamp": at_iso, "type": "event_msg", "payload": {"type": "token_count", "info": {"total_token_usage": {"input_tokens": input, "cached_input_tokens": cached, "output_tokens": output, "total_tokens": input + output}}}}));
    }
    jsonl(&lines)
}

// it: adds the increase of each cumulative Codex total, per rollout, in the day folders since the thread began
#[test]
fn adds_the_increase_of_each_cumulative_codex_total() {
    let ctx = homes();
    let (_dir, cwd) = work_dir();
    let old_day = codex_dir(&ctx.homes.codex, now_ms() - 3.0 * 86_400_000.0);
    let today = codex_dir(&ctx.homes.codex, now_ms());
    write(
        &join(&[&old_day, "rollout-a.jsonl"]),
        &codex_rollout(
            &cwd,
            "cli",
            &[
                ("2026-11-14T10:00:00.000Z", 100, 10, 5),
                ("2026-11-14T10:00:01.000Z", 100, 10, 5),
                ("2026-11-14T10:00:02.000Z", 300, 50, 20),
            ],
        ),
        now_ms(),
    );
    write(
        &join(&[&today, "rollout-b.jsonl"]),
        &codex_rollout(
            &cwd,
            "cli",
            &[
                ("2026-11-14T10:00:03.000Z", 40, 0, 2),
                ("2026-11-14T10:00:03.500Z", 10, 0, 1),
            ],
        ),
        now_ms(),
    );
    write(
        &join(&[&today, "rollout-exec.jsonl"]),
        &codex_rollout(&cwd, "exec", &[("2026-11-14T10:00:04.000Z", 999, 0, 9)]),
        now_ms(),
    );
    write(
        &join(&[&today, "rollout-foreign.jsonl"]),
        &codex_rollout(
            "/elsewhere",
            "cli",
            &[("2026-11-14T10:00:05.000Z", 999, 0, 9)],
        ),
        now_ms(),
    );
    let thread_began = now_ms() - 4.0 * 86_400_000.0;
    let read = read_usage(
        "codex",
        &cwd,
        since(),
        thread_began,
        &ctx.homes,
        &mut Budget::default(),
    )
    .expect("kind");
    assert_eq!(
        read.entries,
        [
            usage("2026-11-14T10:00:00.000Z", 100, 10, 5),
            usage("2026-11-14T10:00:02.000Z", 200, 40, 15),
            usage("2026-11-14T10:00:03.000Z", 40, 0, 2),
            usage("2026-11-14T10:00:03.500Z", 10, 0, 1),
        ]
    );
    assert_eq!(read.files, 2);
    let late = read_usage(
        "codex",
        &cwd,
        since(),
        now_ms(),
        &ctx.homes,
        &mut Budget::default(),
    )
    .expect("kind");
    assert_eq!(
        late.entries,
        [
            usage("2026-11-14T10:00:03.000Z", 40, 0, 2),
            usage("2026-11-14T10:00:03.500Z", 10, 0, 1),
        ]
    );
}

// it: counts Pi's cache reads and writes as input
#[test]
fn counts_pis_cache_reads_and_writes_as_input() {
    let ctx = homes();
    let (_dir, cwd) = work_dir();
    let mut turn = pi_turn(
        json!({"input": 100, "output": 7, "cacheRead": 50, "cacheWrite": 3, "totalTokens": 160}),
        "aborted",
    );
    turn["timestamp"] = json!("2026-11-14T10:00:00.000Z");
    write(
        &join(&[&pi_dir(&ctx.homes.pi, &cwd), "p.jsonl"]),
        &jsonl(&[pi_header(&cwd), turn]),
        now_ms(),
    );
    write(
        &join(&[&pi_dir(&ctx.homes.pi, &cwd), "other.jsonl"]),
        &jsonl(&[
            pi_header("/elsewhere"),
            json!({"type": "message", "timestamp": "2026-11-14T10:00:09.000Z", "message": {"role": "assistant", "usage": {"input": 1}}}),
        ]),
        now_ms(),
    );
    let read = read_usage(
        "pi",
        &cwd,
        since(),
        since(),
        &ctx.homes,
        &mut Budget::default(),
    )
    .expect("kind");
    assert_eq!(
        read.entries,
        [usage("2026-11-14T10:00:00.000Z", 153, 50, 7)]
    );
    assert_eq!(read.files, 1);
}

// it: marks a read partial past a file cap or the request budget, and names a missing home
#[test]
fn marks_a_read_partial_past_a_cap_and_names_a_missing_home() {
    let ctx = homes();
    let (_dir, cwd) = work_dir();
    let dir = claude_dir(&ctx.homes.claude, &cwd);
    let first = jsonl(&[claude_snapshot(
        &cwd,
        "m1",
        "2026-11-14T10:00:00.000Z",
        1,
        json!({}),
    )]);
    let body = format!(
        "{first}{}",
        jsonl(&[claude_snapshot(
            &cwd,
            "m2",
            "2026-11-14T10:00:01.000Z",
            1,
            json!({})
        )])
    );
    write(&join(&[&dir, "s.jsonl"]), &body, now_ms());
    let mut capped = Budget {
        file_bytes: first.len() as u64,
        left: u64::MAX,
    };
    let read = read_usage("claude", &cwd, since(), since(), &ctx.homes, &mut capped).expect("kind");
    assert_eq!(read.entries.len(), 1);
    assert!(read.partial);
    let mut spent = Budget {
        file_bytes: u64::MAX,
        left: 10,
    };
    let read = read_usage("claude", &cwd, since(), since(), &ctx.homes, &mut spent).expect("kind");
    assert!(read.entries.is_empty() && read.partial);
    assert_eq!(spent.left, 0);
    let read = read_usage(
        "pi",
        &cwd,
        since(),
        since(),
        &ctx.homes,
        &mut Budget::default(),
    )
    .expect("kind");
    assert!(read.no_home && read.entries.is_empty());
    assert_eq!(
        read_usage("other", &cwd, 0.0, 0.0, &ctx.homes, &mut Budget::default()),
        None
    );
}

// it: charges ownership probes of foreign Codex rollouts to the request budget
#[test]
fn charges_ownership_probes_to_the_request_budget() {
    let ctx = homes();
    let (_dir, cwd) = work_dir();
    let today = codex_dir(&ctx.homes.codex, now_ms());
    let foreign = codex_rollout(
        "/elsewhere",
        "cli",
        &[("2026-11-14T10:00:00.000Z", 1, 0, 1)],
    );
    for name in ["rollout-1.jsonl", "rollout-2.jsonl"] {
        write(&join(&[&today, name]), &foreign, now_ms());
    }
    write(
        &join(&[&today, "rollout-3.jsonl"]),
        &codex_rollout(&cwd, "cli", &[("2026-11-14T10:00:00.000Z", 1, 0, 1)]),
        now_ms(),
    );
    let mut budget = Budget {
        file_bytes: u64::MAX,
        left: 2 * foreign.len() as u64,
    };
    let read = read_usage("codex", &cwd, since(), since(), &ctx.homes, &mut budget).expect("kind");
    assert!(read.entries.is_empty() && read.partial);
}

/// it: counts once a Pi reply a forked session copied with its id and time
#[test]
fn counts_a_pi_reply_copied_by_a_fork_once() {
    let ctx = homes();
    let (_dir, cwd) = work_dir();
    let reply = |id: &str, at: &str| json!({"type": "message", "id": id, "timestamp": at, "message": {"role": "assistant", "usage": {"input": 10, "output": 1, "cacheRead": 0, "cacheWrite": 0}}});
    let folder = pi_dir(&ctx.homes.pi, &cwd);
    write(
        &join(&[&folder, "a.jsonl"]),
        &jsonl(&[pi_header(&cwd), reply("e1", "2026-11-14T10:00:00.000Z")]),
        now_ms(),
    );
    write(
        &join(&[&folder, "b.jsonl"]),
        &jsonl(&[
            pi_header(&cwd),
            reply("e1", "2026-11-14T10:00:00.000Z"),
            reply("e1", "2026-11-14T10:05:00.000Z"),
        ]),
        now_ms(),
    );
    let read = read_usage(
        "pi",
        &cwd,
        since(),
        since(),
        &ctx.homes,
        &mut Budget::default(),
    )
    .expect("kind");
    assert_eq!(
        read.entries,
        [
            usage("2026-11-14T10:00:00.000Z", 10, 0, 1),
            usage("2026-11-14T10:05:00.000Z", 10, 0, 1),
        ]
    );
}

/// it: marks a read partial when a subagent folder cannot be listed or a
/// Codex first line is longer than the ownership probe
#[test]
fn marks_a_read_partial_on_an_unlisted_folder_or_an_unjudged_header() {
    use std::os::unix::fs::PermissionsExt;
    let ctx = homes();
    let (_dir, cwd) = work_dir();
    let dir = claude_dir(&ctx.homes.claude, &cwd);
    let call = claude_snapshot(&cwd, "m1", "2026-11-14T10:00:00.000Z", 1, json!({}));
    write(&join(&[&dir, "s.jsonl"]), &jsonl(&[call]), now_ms());
    let agents = join(&[&dir, "s", "subagents"]);
    fs::create_dir_all(&agents).expect("subagents");
    fs::set_permissions(&agents, fs::Permissions::from_mode(0o000)).expect("chmod");
    let read = read_usage(
        "claude",
        &cwd,
        since(),
        since(),
        &ctx.homes,
        &mut Budget::default(),
    )
    .expect("kind");
    fs::set_permissions(&agents, fs::Permissions::from_mode(0o700)).expect("chmod back");
    assert_eq!(read.entries.len(), 1);
    assert!(read.partial);
    let mut rollout = codex_rollout(&cwd, "cli", &[("2026-11-14T10:00:01.000Z", 5, 0, 1)]);
    rollout.insert_str(
        rollout.find("\"source\"").expect("source"),
        &format!("\"base\": \"{}\", ", "x".repeat(1024 * 1024)),
    );
    write(
        &join(&[&codex_dir(&ctx.homes.codex, now_ms()), "rollout-big.jsonl"]),
        &rollout,
        now_ms(),
    );
    let read = read_usage(
        "codex",
        &cwd,
        since(),
        since(),
        &ctx.homes,
        &mut Budget::default(),
    )
    .expect("kind");
    assert!(read.entries.is_empty() && read.partial);
}

#[test]
fn read_usage_streaming_parser_preserves_duplicate_keys_and_type_lenience() {
    let ctx = homes();
    let (_dir, cwd) = work_dir();
    let big_ignored = "x".repeat(128 * 1024);
    let claude_path = join(&[&claude_dir(&ctx.homes.claude, &cwd), "dup.jsonl"]);
    let claude_lines = [
        // Duplicate keys (last wins), float whole count, invalid negative/string/array counts, large ignored field
        format!(
            "{{\"type\":\"assistant\",\"cwd\":\"{cwd}\",\"timestamp\":\"2026-11-14T10:00:00.000Z\",\"big\":\"{big_ignored}\",\"message\":{{\"id\":\"m1\",\"usage\":{{\"input_tokens\":1,\"input_tokens\":10.0,\"cache_creation_input_tokens\":-5,\"cache_read_input_tokens\":\"bad\",\"output_tokens\":2.0}},\"content\":[{{\"type\":\"text\",\"text\":\"{big_ignored}\"}}]}}}}"
        ),
        // Non-object message still records line timestamp without failing
        format!(
            "{{\"type\":\"assistant\",\"cwd\":\"{cwd}\",\"timestamp\":\"2026-11-14T10:00:01.000Z\",\"message\":\"not-an-object\"}}"
        ),
        // Duplicate timestamp where last is non-string drops line
        format!(
            "{{\"type\":\"assistant\",\"cwd\":\"{cwd}\",\"timestamp\":\"2026-11-14T10:00:02.000Z\",\"timestamp\":123}}"
        ),
        // Non-object and malformed JSON skipped
        "[\"not-an-object\"]".to_string(),
        format!("{{\"cwd\":\"{cwd}\",\"timestamp\":\"2026-11-14T10:00:03.000Z\",\"broken\":"),
        // Fractional float treated as missing (0), oversized >1.8e19 treated as missing (0)
        format!(
            "{{\"type\":\"assistant\",\"cwd\":\"{cwd}\",\"timestamp\":\"2026-11-14T10:00:04.000Z\",\"message\":{{\"id\":\"m2\",\"usage\":{{\"input_tokens\":1.5,\"cache_read_input_tokens\":1e20,\"output_tokens\":3}}}}}}"
        ),
        // Invalid JSON inside ignored fields (lone surrogate, overflowing exponent, excessive nesting)
        // must reject the entire line just like `serde_json::Value`.
        format!(
            "{{\"type\":\"assistant\",\"cwd\":\"{cwd}\",\"timestamp\":\"2026-11-14T10:00:05.000Z\",\"message\":{{\"id\":\"m3\",\"content\":\"\\uD800\",\"usage\":{{\"input_tokens\":99,\"output_tokens\":9}}}}}}"
        ),
        format!(
            "{{\"type\":\"assistant\",\"cwd\":\"{cwd}\",\"timestamp\":\"2026-11-14T10:00:06.000Z\",\"extra\":1e999,\"message\":{{\"id\":\"m4\",\"usage\":{{\"input_tokens\":99,\"output_tokens\":9}}}}}}"
        ),
        format!(
            "{{\"type\":\"assistant\",\"cwd\":\"{cwd}\",\"timestamp\":\"2026-11-14T10:00:07.000Z\",\"deep\":{}{},\"message\":{{\"id\":\"m5\",\"usage\":{{\"input_tokens\":99,\"output_tokens\":9}}}}}}",
            "[".repeat(200),
            "]".repeat(200)
        ),
    ];
    write(
        &claude_path,
        &format!("{}\n", claude_lines.join("\n")),
        now_ms(),
    );
    let read = read_usage(
        "claude",
        &cwd,
        since(),
        since(),
        &ctx.homes,
        &mut Budget::default(),
    )
    .expect("claude");
    assert_eq!(
        read.entries,
        [
            usage("2026-11-14T10:00:00.000Z", 10, 0, 2),
            usage("2026-11-14T10:00:04.000Z", 0, 0, 3),
        ]
    );
    assert_eq!(read.lines.len(), 3);
}

#[test]
fn turn_cache_isolates_distinct_markers_in_same_directory() {
    let ctx = homes();
    let (_dir, cwd) = work_dir();
    let dir = claude_dir(&ctx.homes.claude, &cwd);
    let now = now_ms();
    write(
        &join(&[&dir, "shared.jsonl"]),
        &jsonl(&[
            json!({"type": "user", "cwd": cwd, "message": {"role": "user", "content": "marker-beta"}}),
            json!({"type": "assistant", "cwd": cwd, "timestamp": "2026-11-14T10:00:00.000Z", "message": {"role": "assistant", "content": [{"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": "ls"}}]}}),
        ]),
        now,
    );
    let mut cache = TurnCache::default();
    cache.begin();
    // Thread A misses on shared.jsonl (caches None for marker-alpha)
    let alpha = read_turn_cached(
        "claude",
        &cwd,
        since(),
        &ctx.homes,
        Some("marker-alpha"),
        Some((&mut cache, now as i64)),
    );
    assert!(alpha.is_none());
    // Thread B in the same cwd MUST still find shared.jsonl for marker-beta
    let beta = read_turn_cached(
        "claude",
        &cwd,
        since(),
        &ctx.homes,
        Some("marker-beta"),
        Some((&mut cache, now as i64)),
    );
    assert_eq!(
        beta.as_ref().and_then(|t| t.tool.as_deref()),
        Some("Bash: ls")
    );
    // Second read for marker-beta hits cache (0 extra reads)
    let before = cache.reads;
    let beta_again = read_turn_cached(
        "claude",
        &cwd,
        since(),
        &ctx.homes,
        Some("marker-beta"),
        Some((&mut cache, now as i64)),
    );
    assert_eq!(beta_again, beta);
    assert_eq!(cache.reads, before);
    cache.finish();
}

#[test]
fn usage_resumes_at_complete_records_and_resets_after_replacement() {
    let ctx = homes();
    let (_dir, cwd) = work_dir();
    let path = join(&[
        &codex_dir(&ctx.homes.codex, now_ms()),
        "rollout-cached.jsonl",
    ]);
    let a = "2026-11-14T10:00:00.000Z";
    let b = "2026-11-14T10:00:01.000Z";
    let read = || {
        read_usage(
            "codex",
            &cwd,
            since(),
            since(),
            &ctx.homes,
            &mut Budget::default(),
        )
        .unwrap()
        .entries
    };
    let first = codex_rollout(&cwd, "cli", &[(a, 100, 10, 5)]);
    let both = codex_rollout(&cwd, "cli", &[(a, 100, 10, 5), (b, 130, 12, 8)]);
    write(&path, &first, now_ms());
    assert_eq!(read(), [usage(a, 100, 10, 5)]);
    assert_eq!(read(), [usage(a, 100, 10, 5)]);
    write(&path, &both, now_ms());
    assert_eq!(read(), [usage(a, 100, 10, 5), usage(b, 30, 2, 3)]);
    write(&path, &both[..both.len() - 5], now_ms());
    assert_eq!(read(), [usage(a, 100, 10, 5)]);
    write(&path, &both, now_ms());
    assert_eq!(read().len(), 2);
    let other = format!("{path}.new");
    write(
        &other,
        &codex_rollout(&cwd, "cli", &[(a, 42, 1, 1)]),
        now_ms(),
    );
    fs::rename(other, path).unwrap();
    assert_eq!(read(), [usage(a, 42, 1, 1)]);
}

#[test]
fn usage_merges_a_claude_call_across_appends_even_after_a_budget_cut() {
    let ctx = homes();
    let (_dir, cwd) = work_dir();
    let path = join(&[&claude_dir(&ctx.homes.claude, &cwd), "cached.jsonl"]);
    let a = "2026-11-14T10:00:00.000Z";
    let b = "2026-11-14T10:00:01.000Z";
    let read = |budget: &mut Budget| {
        read_usage("claude", &cwd, since(), since(), &ctx.homes, budget).unwrap()
    };
    let first = claude_snapshot(&cwd, "one", a, 1, json!({}));
    write(&path, &jsonl(std::slice::from_ref(&first)), now_ms());
    assert_eq!(read(&mut Budget::default()).entries[0].output, 1);
    assert!(
        read(&mut Budget {
            file_bytes: 5,
            ..Budget::default()
        })
        .partial
    );
    write(
        &path,
        &jsonl(&[first, claude_snapshot(&cwd, "one", b, 10, json!({}))]),
        now_ms(),
    );
    assert_eq!(read(&mut Budget::default()).entries, [usage(a, 60, 30, 10)]);
}

#[test]
fn claude_usage_follows_session_links_and_ignores_non_directory_subagents() {
    let ctx = homes();
    let (_dir, cwd) = work_dir();
    let folder = claude_dir(&ctx.homes.claude, &cwd);
    let other = temp_dir();
    let at = "2026-11-14T10:00:00.000Z";
    write(
        &join(&[&text(other.path()), "subagents", "agent-a.jsonl"]),
        &jsonl(&[claude_snapshot(&cwd, "call", at, 5, json!({}))]),
        now_ms(),
    );
    write(
        &join(&[&folder, "other", "subagents"]),
        "regular file",
        now_ms(),
    );
    std::os::unix::fs::symlink(other.path(), join(&[&folder, "linked"])).unwrap();
    let result = read_usage(
        "claude",
        &cwd,
        since(),
        since(),
        &ctx.homes,
        &mut Budget::default(),
    )
    .unwrap();
    assert!(!result.partial);
    assert_eq!(result.entries, [usage(at, 60, 30, 5)]);
}
