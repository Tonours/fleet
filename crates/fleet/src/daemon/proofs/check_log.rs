//! On-demand, bounded log excerpts for one failed GitHub Actions check on a pull
//! request's exact head commit. Untrusted text stays in memory for the single
//! reply and is never persisted, logged, or forwarded to an agent.
use super::github::ReadPull;
use super::personal::{PERSONAL_READ, https_url, is_bidi};
use super::*;
use crate::daemon::{gh, threads::env_with_gh};
use crate::exec::spawn;
use crate::time::parse_ms;
use std::collections::VecDeque;
use std::process::Stdio;
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::time::{Duration, sleep, timeout};

const MAX_LOG_LINES: usize = 120;
const MAX_LOG_BYTES: usize = 16 * 1024;
const MAX_LINE_BYTES: usize = 512;
const MAX_RAW_LINE_BYTES: usize = 8 * 1024;
const MAX_DOWNLOAD_BYTES: usize = 32 * 1024 * 1024;
const MAX_STDERR_BYTES: usize = 4 * 1024;
const MAX_FAILED_STEPS: usize = 20;
const MAX_STEP_NAME_BYTES: usize = 256;
const LOG_TIMEOUT_MS: u64 = 12_000;

const CHECK_READ: &str = "query PersonalCheck($owner:String!,$name:String!,$number:Int!) {
  viewer { login }
  repository(owner:$owner,name:$name) {
    id nameWithOwner visibility pullRequest(number:$number) {
      id isDraft number state headRefOid baseRefOid headRefName
      headRepository { nameWithOwner } author { login }
      reviewRequests(first:50) {
        pageInfo { hasNextPage }
        nodes { requestedReviewer { __typename ... on User { login } } }
      }
      commits(last:1) { nodes { commit {
        oid
        statusCheckRollup { contexts(first:100) {
          pageInfo { hasNextPage }
          nodes {
            __typename
            ... on CheckRun {
              databaseId name status conclusion detailsUrl
              checkSuite { app { slug } }
            }
            ... on StatusContext { context state targetUrl }
          }
        }}
      }}}
    }
  }
}";

enum MatchedCheck {
    Actions {
        job_id: i64,
        status: String,
        url: Value,
    },
    Other {
        status: String,
        url: Value,
    },
}

enum CheckLookup {
    Found(MatchedCheck),
    Refused,
    Unavailable,
}

#[derive(Clone, Debug)]
struct StepWindow {
    start_ms: Option<i64>,
    end_ms: Option<i64>,
    next_name: Option<String>,
    skip_headers: usize,
    ambiguous: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct Excerpt {
    lines: Vec<String>,
    truncated: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum StreamResult {
    Excerpt(Excerpt),
    UnknownFlag,
    Unavailable,
}

/// Rolling line buffer for one failing step, keeping memory bounded regardless
/// of log size while anchoring at the last `##[error]` line when present.
#[derive(Default)]
struct LineBuffer {
    tail: VecDeque<(String, bool)>,
    dropped_before_tail: bool,
    error_snapshot: Option<Vec<(String, bool)>>,
    dropped_before_error: bool,
    lines_after_error: usize,
}

impl LineBuffer {
    fn push(&mut self, line: String, line_cut: bool) {
        let is_error = line.starts_with("##[error]");
        if self.tail.len() == MAX_LOG_LINES {
            self.tail.pop_front();
            self.dropped_before_tail = true;
        }
        self.tail.push_back((line, line_cut));
        if is_error {
            self.error_snapshot = Some(self.tail.iter().cloned().collect());
            self.dropped_before_error = self.dropped_before_tail;
            self.lines_after_error = 0;
        } else if self.error_snapshot.is_some() {
            self.lines_after_error += 1;
        }
    }

    fn has_error(&self) -> bool {
        self.error_snapshot.is_some()
    }

    fn finalize(self, ambiguous: bool) -> Excerpt {
        let (source, dropped_before, dropped_after) = match self.error_snapshot {
            Some(snapshot) => (
                snapshot,
                self.dropped_before_error,
                self.lines_after_error > 0,
            ),
            None => (
                self.tail.into_iter().collect(),
                self.dropped_before_tail,
                false,
            ),
        };
        let mut kept_rev: Vec<String> = Vec::new();
        let mut total_bytes: usize = 0;
        let mut truncated = ambiguous || dropped_before || dropped_after;
        for (line, line_cut) in source.into_iter().rev() {
            let sep = usize::from(!kept_rev.is_empty());
            if kept_rev.len() >= MAX_LOG_LINES || total_bytes + sep + line.len() > MAX_LOG_BYTES {
                truncated = true;
                break;
            }
            total_bytes += sep + line.len();
            truncated |= line_cut;
            kept_rev.push(line);
        }
        kept_rev.reverse();
        Excerpt {
            lines: kept_rev,
            truncated,
        }
    }
}

/// Incremental streaming parser for raw GitHub Actions job logs.
struct LogCollector {
    window: Option<StepWindow>,
    raw_line: Vec<u8>,
    raw_line_overflow: bool,
    first_line: bool,
    current_ts: Option<i64>,
    skip_headers: usize,
    step_started: bool,
    stopped_at_step_end: bool,
    step_lines: LineBuffer,
}

impl LogCollector {
    fn new(window: Option<StepWindow>) -> Self {
        let skip_headers = window.as_ref().map_or(0, |w| w.skip_headers);
        Self {
            window,
            raw_line: Vec::new(),
            raw_line_overflow: false,
            first_line: true,
            current_ts: None,
            skip_headers,
            step_started: false,
            stopped_at_step_end: false,
            step_lines: LineBuffer::default(),
        }
    }

    fn stopped_at_step_end(&self) -> bool {
        self.stopped_at_step_end
    }

    fn push_chunk(&mut self, bytes: &[u8]) {
        if self.stopped_at_step_end {
            return;
        }
        let mut start = 0;
        for (idx, &byte) in bytes.iter().enumerate() {
            if byte == b'\n' {
                self.append_raw(&bytes[start..idx]);
                self.finish_line();
                if self.stopped_at_step_end {
                    return;
                }
                start = idx + 1;
            }
        }
        if start < bytes.len() {
            self.append_raw(&bytes[start..]);
        }
    }

    fn append_raw(&mut self, slice: &[u8]) {
        if self.raw_line_overflow || slice.is_empty() {
            return;
        }
        let remaining = MAX_RAW_LINE_BYTES.saturating_sub(self.raw_line.len());
        if slice.len() <= remaining {
            self.raw_line.extend_from_slice(slice);
        } else {
            self.raw_line.extend_from_slice(&slice[..remaining]);
            self.raw_line_overflow = true;
        }
    }

    fn finish_line(&mut self) {
        let raw = std::mem::take(&mut self.raw_line);
        let overflow = std::mem::replace(&mut self.raw_line_overflow, false);
        let decoded = String::from_utf8_lossy(&raw);
        let mut line = decoded.strip_suffix('\r').unwrap_or(&decoded);
        if self.first_line {
            self.first_line = false;
            line = line.strip_prefix('\u{FEFF}').unwrap_or(line);
        }
        let (ts, rest) = strip_timestamp(line);
        if let Some(ms) = ts {
            self.current_ts = Some(ms);
        }
        let (clean, cut) = sanitize_line(rest, MAX_LINE_BYTES);
        let line_cut = cut || overflow;
        let Some(window) = &self.window else {
            self.step_lines.push(clean, line_cut);
            return;
        };
        let Some(ts) = self.current_ts else {
            return;
        };
        if window.start_ms.is_some_and(|start| ts < start) {
            return;
        }
        if window.end_ms.is_some_and(|end| ts > end) {
            self.stopped_at_step_end = true;
            return;
        }
        let in_first_second = window
            .start_ms
            .is_some_and(|start| ts <= start.saturating_add(999));
        let in_last_second = window
            .end_ms
            .is_some_and(|end| ts >= end.saturating_sub(999));
        if in_first_second && !self.step_started && clean.starts_with("##[group]Run ") {
            if self.skip_headers > 0 {
                self.skip_headers -= 1;
            } else {
                self.step_lines = LineBuffer::default();
                self.step_started = true;
            }
            self.step_lines.push(clean, line_cut);
            return;
        }
        if in_last_second
            && (is_cleanup_marker(&clean)
                || (self.step_lines.has_error()
                    && starts_next_step(&clean, window.next_name.as_deref())))
        {
            self.stopped_at_step_end = true;
            return;
        }
        self.step_lines.push(clean, line_cut);
    }

    fn finalize(mut self) -> Excerpt {
        if !self.stopped_at_step_end && (!self.raw_line.is_empty() || self.raw_line_overflow) {
            self.finish_line();
        }
        let ambiguous = self.window.as_ref().is_some_and(|w| w.ambiguous);
        self.step_lines.finalize(ambiguous)
    }
}

fn is_cleanup_marker(clean: &str) -> bool {
    clean == "Post job cleanup." || clean == "Cleaning up orphan processes"
}

fn starts_next_step(clean: &str, next_name: Option<&str>) -> bool {
    clean.starts_with("##[group]Run ")
        || is_cleanup_marker(clean)
        || next_name.is_some_and(|next| clean.strip_prefix("##[group]") == Some(next))
}

/// Strips a leading GitHub Actions UTC ISO-8601 timestamp and optional single
/// separating space, returning the parsed Unix millisecond timestamp.
fn strip_timestamp(line: &str) -> (Option<i64>, &str) {
    let (head, rest) = line.split_once(' ').unwrap_or((line, ""));
    if head.ends_with('Z')
        && let Some(ms) = parse_ms(head)
    {
        return (Some(ms), rest);
    }
    (None, line)
}

/// Removes ANSI/terminal escape sequences and control characters, expands tabs
/// to spaces, renders bidirectional marks visibly as `[U+XXXX]`, and cuts at
/// `max_bytes` on a UTF-8 boundary.
fn sanitize_line(input: &str, max_bytes: usize) -> (String, bool) {
    let stripped = strip_ansi(input);
    let mut out = String::with_capacity(stripped.len().min(max_bytes));
    let mut cut = false;
    for ch in stripped.chars() {
        if is_bidi(ch) {
            let tag = format!("[U+{:04X}]", ch as u32);
            if out.len() + tag.len() > max_bytes {
                cut = true;
                break;
            }
            out.push_str(&tag);
        } else if ch == '\t' {
            if out.len() + 4 > max_bytes {
                let space = max_bytes.saturating_sub(out.len());
                for _ in 0..space {
                    out.push(' ');
                }
                cut = true;
                break;
            }
            out.push_str("    ");
        } else if ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}') {
            continue;
        } else {
            let len = ch.len_utf8();
            if out.len() + len > max_bytes {
                cut = true;
                break;
            }
            out.push(ch);
        }
    }
    (out, cut)
}

fn strip_ansi(input: &str) -> String {
    #[derive(Clone, Copy)]
    enum Mode {
        Plain,
        Esc,
        Csi,
        StringSeq { bel_ends: bool },
        StringEsc { bel_ends: bool },
        EscIntermediate,
    }
    let mut out = String::with_capacity(input.len());
    let mut mode = Mode::Plain;
    for ch in input.chars() {
        match mode {
            Mode::Plain => match ch {
                '\x1b' => mode = Mode::Esc,
                '\u{009B}' => mode = Mode::Csi,
                '\u{009D}' => mode = Mode::StringSeq { bel_ends: true },
                '\u{0090}' | '\u{0098}' | '\u{009E}' | '\u{009F}' => {
                    mode = Mode::StringSeq { bel_ends: false };
                }
                _ => out.push(ch),
            },
            Mode::Esc => match ch {
                '[' => mode = Mode::Csi,
                ']' => mode = Mode::StringSeq { bel_ends: true },
                'P' | 'X' | '^' | '_' => mode = Mode::StringSeq { bel_ends: false },
                '\x20'..='\x2F' => mode = Mode::EscIntermediate,
                '\x30'..='\x7E' => mode = Mode::Plain,
                '\x1b' => mode = Mode::Esc,
                _ => mode = Mode::Plain,
            },
            Mode::EscIntermediate => match ch {
                '\x20'..='\x2F' => {}
                '\x30'..='\x7E' => mode = Mode::Plain,
                '\x1b' => mode = Mode::Esc,
                _ => mode = Mode::Plain,
            },
            Mode::Csi => match ch {
                '\x20'..='\x3F' => {}
                '\x40'..='\x7E' => mode = Mode::Plain,
                '\x1b' => mode = Mode::Esc,
                _ => mode = Mode::Plain,
            },
            Mode::StringSeq { bel_ends } => match ch {
                '\u{009C}' => mode = Mode::Plain,
                '\x07' if bel_ends => mode = Mode::Plain,
                '\x1b' => mode = Mode::StringEsc { bel_ends },
                _ => {}
            },
            Mode::StringEsc { bel_ends } => match ch {
                '\\' => mode = Mode::Plain,
                '\x1b' => mode = Mode::StringEsc { bel_ends },
                _ => mode = Mode::StringSeq { bel_ends },
            },
        }
    }
    out
}

fn sanitize_label(raw: &str, max_bytes: usize) -> String {
    sanitize_line(raw, max_bytes).0
}

fn is_failed_conclusion(conclusion: &str) -> bool {
    !matches!(conclusion, "SUCCESS" | "SKIPPED" | "NEUTRAL")
}

fn is_failed_step_conclusion(conclusion: &str) -> bool {
    !matches!(conclusion, "success" | "skipped" | "neutral")
}

fn parse_step_end_ms(iso: &str) -> Option<i64> {
    let ms = parse_ms(iso)?;
    if iso.contains('.') {
        Some(ms)
    } else {
        Some(ms.saturating_add(999))
    }
}

/// Extracts the failed step names and the time window of the first failed step
/// from a GitHub Actions job payload.
fn extract_steps(job: &Value) -> (Option<String>, Vec<String>, Option<StepWindow>) {
    let mut steps: Vec<&Value> = job["steps"]
        .as_array()
        .map(|list| list.iter().collect())
        .unwrap_or_default();
    steps.sort_by_key(|step| step["number"].as_u64().unwrap_or(u64::MAX));
    let failed_indices: Vec<usize> = steps
        .iter()
        .enumerate()
        .filter_map(|(idx, step)| {
            step["conclusion"]
                .as_str()
                .filter(|c| is_failed_step_conclusion(c))
                .map(|_| idx)
        })
        .collect();
    let failed_steps: Vec<String> = failed_indices
        .iter()
        .take(MAX_FAILED_STEPS)
        .filter_map(|&idx| {
            steps[idx]["name"]
                .as_str()
                .map(|name| sanitize_label(name, MAX_STEP_NAME_BYTES))
                .filter(|name| !name.is_empty())
        })
        .collect();
    let Some(&idx) = failed_indices.first() else {
        return (None, failed_steps, None);
    };
    let target = steps[idx];
    let step_name = target["name"]
        .as_str()
        .map(|name| sanitize_label(name, MAX_STEP_NAME_BYTES))
        .filter(|name| !name.is_empty());
    let start_ms = target["started_at"].as_str().and_then(parse_ms);
    let end_ms = target["completed_at"].as_str().and_then(parse_step_end_ms);
    let next_started = steps[idx + 1..]
        .iter()
        .find(|step| step["started_at"].as_str().is_some());
    let next_name = next_started.and_then(|step| {
        step["name"]
            .as_str()
            .map(|name| sanitize_label(name, MAX_STEP_NAME_BYTES))
            .filter(|name| !name.is_empty())
    });
    let prev_overlap = step_name.as_deref().is_some_and(|name| {
        steps[..idx].iter().any(|step| {
            step["name"]
                .as_str()
                .map(|n| sanitize_label(n, MAX_STEP_NAME_BYTES))
                .as_deref()
                == Some(name)
                && match (
                    start_ms,
                    step["completed_at"].as_str().and_then(parse_step_end_ms),
                ) {
                    (Some(start), Some(prev_end)) => prev_end >= start,
                    _ => true,
                }
        })
    });
    let next_overlap = step_name.as_deref().is_some_and(|name| {
        steps[idx + 1..].iter().any(|step| {
            step["name"]
                .as_str()
                .map(|n| sanitize_label(n, MAX_STEP_NAME_BYTES))
                .as_deref()
                == Some(name)
                && match (end_ms, step["started_at"].as_str().and_then(parse_ms)) {
                    (Some(end), Some(next_start)) => next_start <= end,
                    _ => true,
                }
        })
    });
    let skip_headers = start_ms.map_or(0, |start| {
        steps[..idx]
            .iter()
            .filter(|step| {
                step["started_at"].as_str().and_then(parse_ms) == Some(start)
                    && step["name"].as_str() != Some("Set up job")
                    && step["conclusion"].as_str() != Some("skipped")
            })
            .count()
    });
    let window = if start_ms.is_some() || end_ms.is_some() {
        Some(StepWindow {
            start_ms,
            end_ms,
            next_name,
            skip_headers,
            ambiguous: prev_overlap || next_overlap,
        })
    } else {
        None
    };
    (step_name, failed_steps, window)
}

/// Matches a real GitHub Actions job URL for `repo` and `job_id`, excluding
/// API-created check runs owned by the `github-actions` app that have no job.
fn is_actions_job_url(url: &Value, repo: &str, job_id: i64) -> bool {
    let Some(raw) = url.as_str() else {
        return false;
    };
    let Some(after_scheme) = raw.strip_prefix("https://") else {
        return false;
    };
    let Some((host, path)) = after_scheme.split_once('/') else {
        return false;
    };
    if !host.eq_ignore_ascii_case("github.com") {
        return false;
    }
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let parts: Vec<&str> = path.split('/').collect();
    let [owner, name, "actions", "runs", run_id, "job", id] = parts.as_slice() else {
        return false;
    };
    format!("{owner}/{name}").eq_ignore_ascii_case(repo)
        && !run_id.is_empty()
        && run_id.bytes().all(|b| b.is_ascii_digit())
        && id.parse::<i64>().ok() == Some(job_id)
}

fn collect_matching_check(
    nodes: &[Value],
    repo: &str,
    wanted: &str,
    best: &mut Option<MatchedCheck>,
) {
    for node in nodes {
        let is_check_run =
            node["__typename"].as_str() == Some("CheckRun") || node["name"].is_string();
        if is_check_run {
            if node["name"].as_str() != Some(wanted) {
                continue;
            }
            let Some(conclusion) = node["conclusion"].as_str() else {
                continue;
            };
            if !is_failed_conclusion(conclusion) {
                continue;
            }
            let url = https_url(&node["detailsUrl"]);
            let is_actions_app =
                node["checkSuite"]["app"]["slug"].as_str() == Some("github-actions");
            if is_actions_app
                && let Some(job_id) = node["databaseId"].as_i64().filter(|&id| id > 0)
                && is_actions_job_url(&url, repo, job_id)
            {
                let replace = match best {
                    Some(MatchedCheck::Actions {
                        job_id: prev_id, ..
                    }) => job_id >= *prev_id,
                    _ => true,
                };
                if replace {
                    *best = Some(MatchedCheck::Actions {
                        job_id,
                        status: conclusion.to_owned(),
                        url,
                    });
                }
            } else if !matches!(best, Some(MatchedCheck::Actions { .. })) {
                *best = Some(MatchedCheck::Other {
                    status: conclusion.to_owned(),
                    url,
                });
            }
        } else if node["context"].as_str() == Some(wanted) {
            let Some(state) = node["state"].as_str() else {
                continue;
            };
            if !matches!(state, "FAILURE" | "ERROR") {
                continue;
            }
            if !matches!(best, Some(MatchedCheck::Actions { .. })) {
                *best = Some(MatchedCheck::Other {
                    status: state.to_owned(),
                    url: https_url(&node["targetUrl"]),
                });
            }
        }
    }
}

/// Where the body starts in what `gh api -i` printed so far, none until its headers end.
fn body_at(printed: &[u8]) -> Option<usize> {
    let mark = b"HTTP/";
    let seen = printed.len().min(mark.len());
    if printed[..seen] != mark[..seen] || printed.len() > gh::HEADER_BYTES {
        return Some(0);
    }
    let end = |mark: &[u8]| {
        let at = printed.windows(mark.len()).position(|part| part == mark)?;
        Some(at + mark.len())
    };
    end(b"\r\n\r\n").into_iter().chain(end(b"\n\n")).min()
}

/// Runs `binary` with `args`, streaming stdout into `collector` up to
/// `max_download_bytes` and `timeout_ms`, killing the child immediately once
/// the download cap, failing-step boundary, or timeout is reached.
async fn stream_bounded_log(
    binary: &str,
    args: &[String],
    env: Option<Vec<(String, String)>>,
    health: Option<crate::health::Recorder>,
    timeout_ms: u64,
    max_download_bytes: usize,
    window: Option<StepWindow>,
) -> StreamResult {
    let span = health.as_ref().map(|h| h.command(binary));
    let mut command = Command::new(binary);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(env) = env {
        command.env_clear();
        command.envs(env);
    }
    let Ok(mut child) = spawn(&mut command).await else {
        if let Some(span) = span {
            span.finish(crate::health::Outcome::Failed);
        }
        return StreamResult::Unavailable;
    };
    let (Some(mut stdout), Some(mut stderr)) = (child.stdout.take(), child.stderr.take()) else {
        let _ = child.start_kill();
        if let Some(span) = span {
            span.finish(crate::health::Outcome::Failed);
        }
        return StreamResult::Unavailable;
    };
    let mut collector = LogCollector::new(window);
    let mut out_buf = vec![0u8; 16 * 1024];
    let mut err_buf = vec![0u8; 4 * 1024];
    let mut err_bytes = Vec::new();
    let mut total_bytes: usize = 0;
    let mut head = Vec::new();
    let mut in_head = true;
    let mut out_open = true;
    let mut err_open = true;
    let mut status: Option<std::io::Result<std::process::ExitStatus>> = None;
    let mut download_capped = false;
    let mut timed_out = false;
    let deadline = sleep(Duration::from_millis(timeout_ms));
    tokio::pin!(deadline);

    while status.is_none() || out_open || err_open {
        tokio::select! {
            read = stdout.read(&mut out_buf), if out_open => {
                match read {
                    Ok(0) | Err(_) => out_open = false,
                    Ok(n) => {
                        let remaining = max_download_bytes.saturating_sub(total_bytes);
                        let take = n.min(remaining);
                        total_bytes += take;
                        if in_head {
                            head.extend_from_slice(&out_buf[..take]);
                            if let Some(at) = body_at(&head) {
                                in_head = false;
                                collector.push_chunk(&head[at..]);
                                head.truncate(at);
                            }
                        } else {
                            collector.push_chunk(&out_buf[..take]);
                        }
                        if collector.stopped_at_step_end() {
                            let _ = child.start_kill();
                            break;
                        }
                        if take < n || total_bytes >= max_download_bytes {
                            download_capped = true;
                            let _ = child.start_kill();
                            break;
                        }
                    }
                }
            }
            read = stderr.read(&mut err_buf), if err_open => {
                match read {
                    Ok(0) | Err(_) => err_open = false,
                    Ok(n) => {
                        let remaining = MAX_STDERR_BYTES.saturating_sub(err_bytes.len());
                        if remaining > 0 {
                            err_bytes.extend_from_slice(&err_buf[..n.min(remaining)]);
                        }
                    }
                }
            }
            waited = child.wait(), if status.is_none() => {
                status = Some(waited);
            }
            () = &mut deadline => {
                timed_out = true;
                let _ = child.start_kill();
                break;
            }
        }
    }
    drop(stdout);
    drop(stderr);
    if status.is_none() {
        let _ = timeout(Duration::from_millis(500), child.wait()).await;
    }
    if timed_out {
        if let Some(span) = span {
            span.finish(crate::health::Outcome::Timeout);
        }
        return StreamResult::Unavailable;
    }
    if download_capped {
        if let Some(span) = span {
            span.finish(crate::health::Outcome::Failed);
        }
        return StreamResult::Unavailable;
    }
    if collector.stopped_at_step_end() {
        if let Some(span) = span {
            span.finish(crate::health::Outcome::Ok);
        }
        return StreamResult::Excerpt(collector.finalize());
    }
    let ok = matches!(status, Some(Ok(exit)) if exit.success());
    if !ok {
        let err_text = String::from_utf8_lossy(&err_bytes).into_owned();
        let unknown_flag = err_text.to_ascii_lowercase().contains("unknown flag");
        if unknown_flag {
            if let Some(span) = span {
                span.finish(crate::health::Outcome::Ok);
            }
            return StreamResult::UnknownFlag;
        }
        // As the other commands tell it: what gh said comes after the first line.
        let error = format!("{binary} failed: job log\n{err_text}");
        let headers = String::from_utf8_lossy(&head).into_owned();
        let _ = gh::checked_on(gh::Api::Rest, Err((error, headers)), |_| {});
        if let Some(span) = span {
            span.finish(crate::health::Outcome::Failed);
        }
        return StreamResult::Unavailable;
    }
    if let Some(span) = span {
        span.finish(crate::health::Outcome::Ok);
    }
    StreamResult::Excerpt(collector.finalize())
}

impl Proofs {
    fn find_failed_check(repo: &str, pr: &Value, head: &str, wanted: &str) -> CheckLookup {
        let commit = &pr["commits"]["nodes"][0]["commit"];
        if commit["oid"].as_str() != Some(head) {
            return CheckLookup::Unavailable;
        }
        let rollup = &commit["statusCheckRollup"];
        if rollup.is_null() {
            return CheckLookup::Refused;
        }
        let contexts = &rollup["contexts"];
        let Some(nodes) = contexts["nodes"].as_array() else {
            return CheckLookup::Unavailable;
        };
        let mut best = None;
        collect_matching_check(nodes, repo, wanted, &mut best);
        let has_next = contexts["pageInfo"]["hasNextPage"].as_bool() != Some(false);
        match best {
            Some(found) => CheckLookup::Found(found),
            None if has_next => CheckLookup::Unavailable,
            None => CheckLookup::Refused,
        }
    }

    pub(super) async fn check_log(
        &self,
        k: &Pull,
        head: &str,
        base: Option<&str>,
        wanted: &str,
    ) -> CallResult<Value> {
        let is_order = self.is_order_pull(k)?;
        let (remote, pr) = match self.readable_pull_for(k, CHECK_READ, None, is_order).await {
            ReadPull::Allowed(remote, pr) => (remote, pr),
            ReadPull::Refused => return Ok(state("refused")),
            ReadPull::Unavailable => return Ok(state("unavailable")),
        };
        if head != remote.head || base.is_some_and(|b| b != remote.base) {
            return Ok(state("changed"));
        }
        let matched = match Self::find_failed_check(&k.repo, &pr, &remote.head, wanted) {
            CheckLookup::Found(found) => found,
            CheckLookup::Refused => return Ok(state("refused")),
            CheckLookup::Unavailable => return Ok(state("unavailable")),
        };
        let mut out = state("ok");
        match matched {
            MatchedCheck::Other { status, url } => {
                out["log"] = json!({
                    "name": wanted,
                    "status": status,
                    "url": url,
                    "actions": false,
                    "step": Value::Null,
                    "failedSteps": [],
                    "lines": [],
                    "truncated": false,
                });
            }
            MatchedCheck::Actions {
                job_id,
                status,
                url,
            } => {
                let job_path = format!("repos/{}/actions/jobs/{job_id}", k.repo);
                let Some(job) = self.api(&job_path, "GET", None).await else {
                    return Ok(state("unavailable"));
                };
                if job["id"].as_i64() != Some(job_id) {
                    return Ok(state("unavailable"));
                }
                let Some(job_head) = job["head_sha"].as_str() else {
                    return Ok(state("unavailable"));
                };
                if !sha(job_head) {
                    return Ok(state("unavailable"));
                }
                if job_head != remote.head {
                    return Ok(state("changed"));
                }
                let link = if url.is_null() {
                    https_url(&job["html_url"])
                } else {
                    url
                };
                let (step, failed_steps, window) = extract_steps(&job);
                if gh::paused_on(gh::Api::Rest) || self.threads.halted() {
                    return Ok(state("unavailable"));
                }
                let Some(gh_bin) = self.gh.as_deref() else {
                    return Ok(state("unavailable"));
                };
                let log_args = vec![
                    "api".into(),
                    format!("repos/{}/actions/jobs/{job_id}/logs", k.repo),
                    "--method".into(),
                    "GET".into(),
                    "-i".into(),
                    "--allow-escape-sequences".into(),
                ];
                let first = stream_bounded_log(
                    gh_bin,
                    &log_args,
                    Some(env_with_gh()),
                    self.db.health_recorder(),
                    LOG_TIMEOUT_MS,
                    MAX_DOWNLOAD_BYTES,
                    window.clone(),
                )
                .await;
                let excerpt = match first {
                    StreamResult::Excerpt(excerpt) => excerpt,
                    StreamResult::UnknownFlag => {
                        match stream_bounded_log(
                            gh_bin,
                            &log_args[..log_args.len() - 1],
                            Some(env_with_gh()),
                            self.db.health_recorder(),
                            LOG_TIMEOUT_MS,
                            MAX_DOWNLOAD_BYTES,
                            window,
                        )
                        .await
                        {
                            StreamResult::Excerpt(excerpt) => excerpt,
                            StreamResult::UnknownFlag | StreamResult::Unavailable => {
                                return Ok(state("unavailable"));
                            }
                        }
                    }
                    StreamResult::Unavailable => return Ok(state("unavailable")),
                };
                let still_order = self.is_order_pull(k)?;
                let after = match self
                    .readable_pull_for(k, PERSONAL_READ, None, still_order)
                    .await
                {
                    ReadPull::Allowed(after, _) => after,
                    ReadPull::Refused => return Ok(state("refused")),
                    ReadPull::Unavailable => return Ok(state("unavailable")),
                };
                if remote.head != after.head
                    || remote.base != after.base
                    || remote.pull != after.pull
                {
                    return Ok(state("changed"));
                }
                out["log"] = json!({
                    "name": wanted,
                    "status": status,
                    "url": link,
                    "actions": true,
                    "step": step,
                    "failedSteps": failed_steps,
                    "lines": excerpt.lines,
                    "truncated": excerpt.truncated,
                });
            }
        }
        out["at"] = json!(iso_string(now_ms()));
        out["head"] = json!(remote.head);
        out["base"] = json!(remote.base);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_timestamp_handles_actions_precision_and_plain_lines() {
        let (ts, rest) = strip_timestamp("2026-12-15T10:01:15.1234567Z hello");
        assert!(ts.is_some());
        assert_eq!(rest, "hello");

        let (ts_sec, rest_sec) = strip_timestamp("2026-12-15T10:01:15Z");
        assert!(ts_sec.is_some());
        assert_eq!(rest_sec, "");

        let (none, plain) = strip_timestamp("plain text without timestamp");
        assert!(none.is_none());
        assert_eq!(plain, "plain text without timestamp");
    }

    #[test]
    fn sanitize_strips_ansi_controls_and_renders_all_bidi_marks() {
        let raw = concat!(
            "\x1b[1;31merr\x1b[0m ",
            "\x1b]8;;https://example.test\x07click\x1b]8;;\x1b\\ ",
            "\x1bPignored\x1b\\\x1b(B\u{009B}32mgreen ",
            "\x00\x07\x08\x7f\u{0085}\u{2028}\u{2029}\t",
            "\u{061C}\u{200E}\u{200F}\u{202A}\u{202E}\u{2066}\u{2069}"
        );
        let (clean, cut) = sanitize_line(raw, MAX_LINE_BYTES);
        assert!(!cut);
        assert_eq!(
            clean,
            "err click green     [U+061C][U+200E][U+200F][U+202A][U+202E][U+2066][U+2069]"
        );
        assert!(!clean.chars().any(char::is_control));
        assert!(!clean.chars().any(is_bidi));
    }

    #[test]
    fn line_buffer_enforces_16kib_and_120_lines_backwards_from_last_error() {
        let mut buf = LineBuffer::default();
        for i in 0..80 {
            buf.push(format!("line {i:03} {}", "a".repeat(300)), false);
        }
        buf.push("##[error]boom".into(), false);
        let excerpt = buf.finalize(false);
        assert!(excerpt.truncated);
        assert_eq!(excerpt.lines.last().unwrap(), "##[error]boom");
        assert!(excerpt.lines.len() < 80);
        let joined = excerpt.lines.join("\n");
        assert!(joined.len() <= MAX_LOG_BYTES);
    }

    #[test]
    fn collector_stops_at_next_step_only_after_error() {
        let window = StepWindow {
            start_ms: parse_ms("2026-12-15T10:00:10Z"),
            end_ms: parse_step_end_ms("2026-12-15T10:00:10Z"),
            next_name: Some("Post Checkout".into()),
            skip_headers: 0,
            ambiguous: false,
        };
        let mut collector = LogCollector::new(Some(window));
        collector.push_chunk(
            concat!(
                "2026-12-15T10:00:10.050Z ##[group]Run tests\n",
                "2026-12-15T10:00:10.100Z failing step line\n",
                "2026-12-15T10:00:10.150Z ##[error]step boom\n",
                "2026-12-15T10:00:10.200Z ##[group]Run actions/upload-artifact@v4\n",
                "2026-12-15T10:00:10.300Z ##[error]post error\n",
            )
            .as_bytes(),
        );
        assert!(collector.stopped_at_step_end());
        let excerpt = collector.finalize();
        assert_eq!(
            excerpt.lines,
            vec![
                "##[group]Run tests",
                "failing step line",
                "##[error]step boom"
            ]
        );
        assert!(!excerpt.truncated);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn stream_bounded_log_stops_reading_infinite_output_and_kills_child() {
        let dir = tempfile::tempdir().expect("tempdir");
        let pid_file = dir.path().join("pid");
        let script = format!(
            "echo $$ > '{}'; while true; do printf '2026-12-15T10:00:15.0000000Z spam line 0123456789abcdef\\n'; done",
            pid_file.display()
        );
        let args = vec!["-c".into(), script];
        let result = stream_bounded_log(
            "/bin/sh",
            &args,
            None,
            None,
            5_000,
            64 * 1024,
            Some(StepWindow {
                start_ms: parse_ms("2026-12-15T10:00:10Z"),
                end_ms: parse_step_end_ms("2026-12-15T10:00:20Z"),
                next_name: None,
                skip_headers: 0,
                ambiguous: false,
            }),
        )
        .await;
        assert_eq!(result, StreamResult::Unavailable);
        let pid: i32 = std::fs::read_to_string(&pid_file)
            .expect("child pid")
            .trim()
            .parse()
            .expect("numeric pid");
        assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn stream_bounded_log_leaves_out_headers_that_come_in_parts() {
        for (head, lines) in [
            (
                r"HT' 'TP/2.0 200 OK\nA: b\r\n\r' '\n",
                vec!["one", "", "two"],
            ),
            ("", vec!["one", "", "two"]),
            (
                r"HTTP/2.0 200 OK\nA: b\r\n\r\nHTTP/1.1\n",
                vec!["HTTP/1.1", "one", "", "two"],
            ),
        ] {
            let script = format!(
                "for part in '{head}' 'one\\n\\ntwo\\n'; do printf \"$part\"; sleep 0.05; done"
            );
            let args = ["-c".into(), script];
            let result = stream_bounded_log("/bin/sh", &args, None, None, 5_000, 64 * 1024, None);
            let StreamResult::Excerpt(excerpt) = result.await else {
                panic!("no excerpt");
            };
            assert_eq!(excerpt.lines, lines);
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn stream_bounded_log_times_out_and_returns_none() {
        let args = vec!["-c".into(), "sleep 10".into()];
        let result = stream_bounded_log("/bin/sh", &args, None, None, 150, 64 * 1024, None).await;
        assert_eq!(result, StreamResult::Unavailable);
    }

    fn collect_for_job(job: &Value, log: &str) -> Excerpt {
        let (_, _, window) = extract_steps(job);
        let mut collector = LogCollector::new(window);
        collector.push_chunk(log.as_bytes());
        collector.finalize()
    }

    #[test]
    fn background_step_keeps_real_error_twenty_minutes_after_tolerated_error() {
        let job = json!({
            "steps": [
                {
                    "name": "Test the other half of the interface",
                    "number": 4,
                    "conclusion": "failure",
                    "started_at": "2026-12-15T04:11:36Z",
                    "completed_at": "2026-12-15T04:31:42Z"
                },
                {
                    "name": "Fetch the daemon",
                    "number": 5,
                    "conclusion": "success",
                    "started_at": "2026-12-15T04:12:00Z",
                    "completed_at": "2026-12-15T04:12:30Z"
                },
                {
                    "name": "Upload report",
                    "number": 6,
                    "conclusion": "success",
                    "started_at": "2026-12-15T04:31:42Z",
                    "completed_at": "2026-12-15T04:31:45Z"
                }
            ]
        });
        let log = concat!(
            "2026-12-15T04:11:36.100Z ##[group]Run npx playwright test\n",
            "2026-12-15T04:12:26.000Z ##[error]No files were found with the provided path\n",
            "2026-12-15T04:12:53.000Z ##[group]Run cargo test --locked\n",
            "2026-12-15T04:31:41.000Z Timed out waiting 1200s for the test suite to run\n",
            "2026-12-15T04:31:42.100Z ##[error]Process completed with exit code 1.\n",
            "2026-12-15T04:31:42.500Z ##[group]Run actions/upload-artifact@v4\n",
            "2026-12-15T04:31:43.000Z uploaded\n",
        );
        let excerpt = collect_for_job(&job, log);
        assert_eq!(
            excerpt.lines.last().map(String::as_str),
            Some("##[error]Process completed with exit code 1.")
        );
        assert!(
            excerpt
                .lines
                .iter()
                .any(|line| line.contains("Timed out waiting 1200s"))
        );
        assert!(!excerpt.truncated);
    }

    #[test]
    fn case_a_and_n2_reset_buffer_on_failed_steps_own_header_in_first_second() {
        let job = json!({
            "steps": [
                {
                    "name": "Set up job",
                    "number": 1,
                    "conclusion": "success",
                    "started_at": "2026-12-15T10:00:08Z",
                    "completed_at": "2026-12-15T10:00:10Z"
                },
                {
                    "name": "Skipped check",
                    "number": 2,
                    "conclusion": "skipped",
                    "started_at": "2026-12-15T10:00:10Z",
                    "completed_at": "2026-12-15T10:00:10Z"
                },
                {
                    "name": "Continue on error",
                    "number": 3,
                    "conclusion": "success",
                    "started_at": "2026-12-15T10:00:10Z",
                    "completed_at": "2026-12-15T10:00:10Z"
                },
                {
                    "name": "Require the lint and every shard",
                    "number": 4,
                    "conclusion": "failure",
                    "started_at": "2026-12-15T10:00:10Z",
                    "completed_at": "2026-12-15T10:00:12Z"
                }
            ]
        });
        let log = concat!(
            "2026-12-15T10:00:10.010Z Current runner version: 2.320.0\n",
            "2026-12-15T10:00:10.050Z ##[group]Run tolerated-tool\n",
            "2026-12-15T10:00:10.080Z ##[error]tolerated error\n",
            "2026-12-15T10:00:10.200Z ##[group]Run test \"success\" = \"failure\"\n",
            "2026-12-15T10:00:11.000Z shard 2 failed\n",
            "2026-12-15T10:00:12.100Z ##[error]Process completed with exit code 1.\n",
        );
        let excerpt = collect_for_job(&job, log);
        assert_eq!(
            excerpt.lines,
            vec![
                "##[group]Run test \"success\" = \"failure\"",
                "shard 2 failed",
                "##[error]Process completed with exit code 1.",
            ]
        );
        assert!(!excerpt.truncated);
    }

    #[test]
    fn case_b_composite_group_after_error_mid_step_does_not_end_step() {
        let job = json!({
            "steps": [
                {
                    "name": "Install toolchain",
                    "number": 2,
                    "conclusion": "failure",
                    "started_at": "2026-12-15T10:00:10Z",
                    "completed_at": "2026-12-15T10:00:25Z"
                }
            ]
        });
        let log = concat!(
            "2026-12-15T10:00:10.100Z ##[group]Run dtolnay/rust-toolchain@stable\n",
            "2026-12-15T10:00:12.000Z ##[error]first annotation\n",
            "2026-12-15T10:00:13.000Z ##[group]Run rustup component add clippy\n",
            "2026-12-15T10:00:24.000Z clippy failed on src/lib.rs\n",
            "2026-12-15T10:00:25.100Z ##[error]real composite failure\n",
        );
        let excerpt = collect_for_job(&job, log);
        assert_eq!(
            excerpt.lines.last().map(String::as_str),
            Some("##[error]real composite failure")
        );
        assert!(!excerpt.truncated);
    }

    #[test]
    fn cleanup_markers_in_last_second_end_step_without_error() {
        let job = json!({
            "steps": [
                {
                    "name": "Run tests",
                    "number": 2,
                    "conclusion": "cancelled",
                    "started_at": "2026-12-15T10:00:10Z",
                    "completed_at": "2026-12-15T10:00:20Z"
                }
            ]
        });
        for marker in ["Post job cleanup.", "Cleaning up orphan processes"] {
            let log = format!(
                concat!(
                    "2026-12-15T10:00:10.100Z ##[group]Run cargo test\n",
                    "2026-12-15T10:00:19.000Z running test_alpha\n",
                    "2026-12-15T10:00:20.200Z {marker}\n",
                    "2026-12-15T10:00:20.300Z Terminate orphan process: pid 99\n",
                    "2026-12-15T10:00:20.400Z ##[error]No files were found\n",
                ),
                marker = marker
            );
            let excerpt = collect_for_job(&job, &log);
            assert_eq!(
                excerpt.lines,
                vec!["##[group]Run cargo test", "running test_alpha"],
                "marker={marker}"
            );
            assert!(!excerpt.truncated, "marker={marker}");
        }
    }
}
