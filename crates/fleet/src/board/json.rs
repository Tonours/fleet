//! `fleet topo --json`: the versioned board feed for machine clients,
//! from the same `topics()` the text board renders.

use super::keys::EntryKind;
use super::model::{PrGroup, PrOverview, PrRow, ReviewWatch, Routines, Snapshot, TicketItem};
use super::render::{
    Clock, agent_facts, agent_state, brief_text, clean, hidden_needs, home_path, hours_away, ms_of,
    need_count, pr_fact, pr_handled, pr_notes, rounded_mb, routine_fact, try_clock,
};
use super::topic::{Decision, Member, Stage, Topic, stalled_minutes, topics};
use crate::config::schema::js_trim;
use crate::storage::db::QuestionFrom;
use regex::Regex;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

/// Characters that draw as nothing or as something else: controls, format,
/// private use, unassigned, line and paragraph separators, ignorables and the
/// braille blank. Newlines and tabs pass here (a label refuses them apart),
/// as do the emoji joiner and variation selectors 1-16.
static SUSPECT: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(
        r"[[\p{Cc}\p{Cf}\p{Co}\p{Cn}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}\x{2800}]--[\n\t\x{200D}\x{FE00}-\x{FE0F}]]",
    )
    .expect("valid pattern")
});

/// Blanks and controls a question's text folds to one space, keeping the
/// emoji joiner.
static TEXT_BLANKS: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"[[\s\p{Cc}\p{Cf}]--\x{200D}]+").expect("valid pattern")
});

/// A label as it looks: joiners and variation selectors gone, canonical
/// twins (`e` + U+0301 and `é`, U+212B and `Å`) composed alike, blanks
/// folded.
/// Whether a recommendation text shows as written: nothing hidden or
/// reordering in it, and something of it visible. The daemon refuses advice
/// the board could not show.
pub(crate) fn shows_advice(text: &str) -> bool {
    !SUSPECT.is_match(text) && !look(text).is_empty()
}

/// A text as the owner reads it: its lines, with their blanks and controls folded.
pub(crate) fn clean_lines(text: &str) -> String {
    let lines: Vec<String> = text
        .trim()
        .lines()
        .map(|line| js_trim(&TEXT_BLANKS.replace_all(line, " ")).to_string())
        .collect();
    lines.join("\n")
}

fn look(label: &str) -> String {
    let shown: String = label
        .chars()
        .filter(|c| *c != '\u{200D}' && !('\u{FE00}'..='\u{FE0F}').contains(c))
        .nfc()
        .collect();
    clean(&shown)
}

pub(crate) fn stage_key(stage: Stage) -> &'static str {
    match stage {
        Stage::Needs => "needs",
        Stage::Triage => "triage",
        Stage::Progress => "progress",
        Stage::Checks => "checks",
        Stage::Review => "review",
        Stage::Done => "done",
        Stage::Failed => "failed",
    }
}

fn kind_key(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Unknown => "unknown",
        EntryKind::Proposal => "proposal",
        EntryKind::Question => "question",
        EntryKind::Blocked => "blocked",
        EntryKind::Trust => "trust",
        EntryKind::Pane => "pane",
        EntryKind::Topic => "topic",
        EntryKind::Decided => "decided",
        EntryKind::More => "more",
    }
}

fn decision(snapshot: &Snapshot, decision: &Decision) -> Value {
    let mut out = json!({
        "kind": kind_key(decision.kind),
        "id": decision.id,
        "label": decision.label,
    });
    if decision.kind == EntryKind::Question
        && let Some(question) = snapshot
            .needs_you
            .questions
            .items
            .iter()
            .find(|question| question.id == decision.id)
    {
        out["text"] = json!(clean_lines(&question.text));
        let mut labels = HashSet::new();
        let faithful = !SUSPECT.is_match(&question.text)
            && question.options.iter().all(|option| {
                let look = look(&option.label);
                clean(&option.key) == option.key
                    && !SUSPECT.is_match(&option.key)
                    && !SUSPECT.is_match(&option.label)
                    && !option.label.contains(['\n', '\t'])
                    && !look.is_empty()
                    && labels.insert(look)
            });
        // Without the token a client has no reply to send.
        if question.grouped {
            out["grouped"] = json!(true);
        }
        out["seen"] = json!(
            question
                .seen
                .as_ref()
                .filter(|_| faithful && !question.grouped)
        );
        out["options"] = if faithful {
            question
                .options
                .iter()
                .map(|option| json!({ "key": option.key, "label": option.label }))
                .collect()
        } else {
            json!([])
        };
        out["recommended"] = json!(question.recommended);
        out["recommendedText"] = json!(
            question
                .recommended_text
                .as_ref()
                // Advice may name an option key, so it shows only beside
                // faithful options, and only when something of it is visible.
                .filter(|text| faithful && shows_advice(text))
        );
    }
    out
}

/// What a proposal or unknown effect topic would do; null for another topic.
fn proposal(snapshot: &Snapshot, topic: &Topic) -> Value {
    let needs = &snapshot.needs_you;
    let list = match topic.kind {
        EntryKind::Proposal => &needs.proposals,
        EntryKind::Unknown => &needs.unknown,
        _ => return Value::Null,
    };
    let Some(proposal) = list.items.iter().find(|item| item.id == topic.id) else {
        return Value::Null;
    };
    json!({
        "summary": clean(&proposal.summary),
        "tool": clean(&proposal.tool),
        "agent": clean(&proposal.agent),
        "project": proposal.project.as_deref().map(clean),
        "expiresAt": proposal.expires_at,
        // A client approves in place only what shows as written.
        "args": (proposal.args.as_ref())
            .filter(|args| !SUSPECT.is_match(args) && !SUSPECT.is_match(&proposal.summary)),
    })
}

/// A thread of a topic, for the board view's cards.
fn member(snapshot: &Snapshot, member: &Member) -> Value {
    let thread = &member.thread;
    let now = ms_of(&snapshot.at);
    let pane = thread
        .session
        .as_deref()
        .and_then(|session| snapshot.panes.iter().find(|pane| pane.session == session));
    // The page of questions stops at 100. Who a thread waits for is read for each thread.
    let asks = (thread.next_actor.as_ref()).is_some_and(|next| next.actor == "owner")
        || (snapshot.needs_you.questions.items.iter())
            .any(|question| matches!(&question.from, QuestionFrom::Thread(id) if *id == thread.id));
    let pane_json = pane
        .map(|pane| {
            json!({
                "state": clean(&pane.state),
                "agent": pane.agent.as_deref().map(clean),
                "harness": clean(&pane.harness),
            })
        })
        .or_else(|| {
            if !thread.remote {
                return None;
            }
            let state = thread
                .pane
                .as_deref()
                .map(clean)
                .or_else(|| (thread.open == Some(true)).then(|| "working".to_string()))?;
            Some(json!({
                "state": state,
                "agent": Value::Null,
                "harness": "",
            }))
        });
    let mut out = json!({
        "id": thread.id,
        "project": clean(&thread.project),
        "slug": clean(&thread.slug),
        "state": thread.state,
        "stage": stage_key(member.stage),
        "fact": member.fact,
        // The fact without its signals, for a client that writes its own sentence.
        // The fact of a blocked thread names the chief, even when it asks the owner.
        "base": if asks { "Answer question" } else { member.base.as_str() },
        "branch": thread.branch.as_deref().map(clean),
        "limitedUntil": thread.limited_until,
        "activity": thread.activity.as_ref().map(|activity| json!({
            "tool": activity.tool.as_deref().map(clean),
            "running": activity.running,
            "at": activity.at,
            "toolAt": activity.tool_at,
            "stalled": activity.stalled,
            "minutes": stalled_minutes(activity, now),
        })),
        "wake": thread.wake.as_deref().map(clean),
        "checks": thread.checks.as_deref().map(clean),
        "review": thread.review.as_deref().map(clean),
        "note": thread.note.as_deref().map(clean),
        "noteAt": thread.note_at,
        // A resolved thread whose worktree was kept can resolve again.
        "kept": thread.kept.is_some(),
        "session": pane.map(|pane| &pane.session),
        "pane": pane_json,
        "pr": thread.pr.as_ref().map(|pr| json!({
            "number": pr.number,
            "title": pr.title.as_deref().map(clean),
            "state": pr.state,
            "waiting": pr.waiting,
            "url": pr.url,
        })),
        "ticket": thread.ticket.as_ref().map(|ticket| ticket_link(&ticket.identifier, &ticket.title, ticket.url.as_deref())),
    });
    if thread.remote {
        out["remote"] = json!(true);
        out["kind"] = json!(clean(&thread.kind));
    }
    out
}

fn review_count(snapshot: &Snapshot) -> usize {
    let watched = match &snapshot.reviews {
        Some(ReviewWatch::Watch { watched, .. }) => usize::try_from(*watched).unwrap_or(0),
        _ => 0,
    };
    watched + snapshot.pr_reviews.as_ref().map_or(0, Vec::len)
}

fn review_details(snapshot: &Snapshot) -> Value {
    let (off, more, error, watched, watchers) = match &snapshot.reviews {
        Some(ReviewWatch::Watch {
            off,
            more,
            prs,
            watchers,
            ..
        }) => (
            Some(*off),
            *more,
            None,
            prs.iter()
                .map(|pr| {
                    json!({
                        "repo": clean(&pr.repo), "number": pr.number, "state": clean(&pr.state),
                        "sha": pr.sha.as_deref().map(clean), "mode": pr.mode.as_deref().map(clean),
                        "attempt": pr.attempt, "exitCode": pr.exit_code,
                        "updatedAt": pr.updated_at.as_deref().map(clean),
                        "approvalPending": pr.approval_pending,
                        "tooBig": pr.too_big.as_deref().map(clean),
                        "seenSha": pr.seen_sha.as_deref().map(clean),
                        "seenAt": pr.seen_at.as_deref().map(clean),
                        "source": pr.source.as_deref().map(clean),
                        "reason": pr.reason.as_deref().map(clean),
                    })
                })
                .collect::<Vec<_>>(),
            watchers
                .iter()
                .map(|w| json!({"name": clean(&w.name), "health": clean(&w.health), "lastTick": w.last_tick}))
                .collect::<Vec<_>>(),
        ),
        Some(ReviewWatch::Error { error }) => (None, 0, Some(clean(error)), Vec::new(), Vec::new()),
        None => (None, 0, None, Vec::new(), Vec::new()),
    };
    json!({
        "off": off, "more": more, "error": error, "watched": watched, "watchers": watchers,
        "requestsMore": snapshot.review_requests.as_ref().map_or(0, |page| page.more),
        "requests": snapshot.review_requests.as_ref().map(|page| page.items.iter().map(|request| json!({
            "id": clean(&request.id), "repo": clean(&request.repo), "number": request.number,
            "head": clean(&request.head), "executor": clean(&request.executor),
            "threadState": request.thread_state.as_deref().map(clean),
            "intake": clean(&request.intake), "verifying": request.verifying,
            "verdict": request.verdict.as_deref().map(clean), "delivery": clean(&request.delivery),
            "createdAt": clean(&request.created_at), "completedAt": request.completed_at.as_deref().map(clean),
        })).collect::<Vec<_>>()),
        "records": snapshot.pr_reviews.as_deref().unwrap_or_default().iter().map(|pr| json!({
            "repo": clean(&pr.repo), "number": pr.number, "head": clean(&pr.head),
            "state": clean(&pr.state), "note": pr.note.as_deref().map(clean),
            "verdict": pr.verdict.as_deref().map(clean),
        })).collect::<Vec<_>>(),
    })
}

fn ticket_link(identifier: &str, title: &str, url: Option<&str>) -> Value {
    json!({ "identifier": clean(identifier), "title": clean(title), "url": url.and_then(super::model::linear_issue_url) })
}

// Decision IDs change when questions attach; work identity and project do not.
fn work_identity<'a>(snapshot: &'a Snapshot, topic: &Topic) -> (String, Option<&'a TicketItem>) {
    let root = topic
        .members
        .first()
        .map(|member| member.thread.parent.as_deref().unwrap_or(&member.thread.id));
    let ticket = snapshot.tickets.items.iter().find(|ticket| {
        topic.id == format!("ticket:{}", ticket.id)
            || (topic.ticket_state.is_some() && ticket.question.as_deref() == Some(&topic.id))
            || ticket.thread.as_deref().is_some_and(|thread| {
                Some(thread) == root
                    || topic
                        .members
                        .iter()
                        .any(|member| member.thread.id == thread)
            })
    });
    match (ticket, root) {
        (Some(ticket), _) => (format!("ticket:{}", ticket.id), Some(ticket)),
        (None, Some(root)) => (format!("thread:{root}"), None),
        (None, None) => (format!("{}:{}", kind_key(topic.kind), topic.id), None),
    }
}

/// The feed line `fleet topo --json` prints:
/// the panel's data, or `{"ok":false,"error":"down"|"timeout"|"error",
/// "detail":<cause>}`, the cause cleaned and cut to 300 characters.
/// `fetched` is the `board` result, or the error word and its cause.
pub fn feed_json(fetched: Result<Value, (&str, String)>, home: Option<&str>) -> Value {
    let failed = |word: &str, cause: &str| {
        let detail: String = clean(cause).chars().take(300).collect();
        json!({ "ok": false, "error": word, "detail": detail })
    };
    match fetched {
        Ok(value) => Snapshot::from_value(value)
            .and_then(|snapshot| board_json(&snapshot, home))
            .unwrap_or_else(|cause| failed("error", &cause)),
        Err((word, cause)) => failed(word, &cause),
    }
}

/// An object that takes its parts. `json!` copies every value it is given, which
/// costs a large answer one copy per level.
pub(crate) fn object<const N: usize>(parts: [(&str, Value); N]) -> Value {
    parts
        .into_iter()
        .map(|(name, part)| (name.to_string(), part))
        .collect()
}

/// The panel's view of a snapshot; `Err` when its timezone is unusable. A
/// question's options are left out (answered in the board, which reveals
/// hidden characters) unless the panel shows them as they are.
pub fn board_json(snapshot: &Snapshot, home: Option<&str>) -> Result<Value, String> {
    let time = try_clock(&snapshot.timezone).map_err(|error| error.to_string())?;
    let now = ms_of(&snapshot.at);
    let path = home_path(home);
    let all = topics(snapshot);
    let stages: Vec<Value> = Stage::ALL
        .into_iter()
        .filter_map(|stage| {
            let group: Vec<Value> = all
                .list
                .iter()
                .filter(|topic| topic.stage == stage)
                .map(|topic| {
                    let (work_id, ticket) = work_identity(snapshot, topic);
                    let link = ticket
                        .map(|t| ticket_link(&t.identifier, &t.title, t.url.as_deref()))
                        .or_else(|| {
                            topic
                                .members
                                .iter()
                                .find_map(|m| m.thread.ticket.as_ref())
                                .map(|t| ticket_link(&t.identifier, &t.title, t.url.as_deref()))
                        });
                    let decisions = topic.decisions.iter().map(|item| decision(snapshot, item));
                    let members = topic.members.iter().map(|item| member(snapshot, item));
                    object([
                        ("kind", json!(kind_key(topic.kind))),
                        ("id", json!(topic.id)),
                        ("workId", json!(work_id)),
                        ("nextActor", json!(topic.next_actor(snapshot))),
                        ("name", json!(topic.name)),
                        ("fact", json!(topic.fact)),
                        ("age", json!(topic.age)),
                        ("excerpt", json!(topic.excerpt)),
                        (
                            "sessions",
                            topic
                                .panes
                                .iter()
                                .map(|pane| pane.session.clone())
                                .collect(),
                        ),
                        ("decisions", decisions.collect()),
                        ("proposal", proposal(snapshot, topic)),
                        ("members", members.collect()),
                        (
                            "ciHistory",
                            topic
                                .members
                                .iter()
                                .flat_map(|member| {
                                    member
                                        .thread
                                        .ci_history
                                        .iter()
                                        .map(|incident| clean(&incident.timeline(&snapshot.at)))
                                })
                                .collect(),
                        ),
                        ("ticketState", json!(topic.ticket_state)),
                        ("project", json!(ticket.map(|t| clean(&t.project)))),
                        ("ticket", link.unwrap_or_default()),
                    ])
                })
                .collect();
            (!group.is_empty()).then(|| {
                object([
                    ("stage", json!(stage_key(stage))),
                    ("title", json!(stage.title())),
                    ("count", json!(group.len())),
                    ("topics", Value::Array(group)),
                ])
            })
        })
        .collect();
    let others: Vec<Value> = all
        .others
        .iter()
        .map(|pane| {
            json!({
                "session": pane.session,
                "name": clean(&pane.name),
                "state": pane.state,
                "path": path(&pane.cwd),
            })
        })
        .collect();
    let agents: Vec<Value> = snapshot
        .agents
        .iter()
        .map(|agent| {
            json!({
                "name": clean(&agent.name),
                "project": agent.project.as_deref().map(clean),
                "state": agent_state(agent).as_str(),
                "fact": agent_facts(agent, now),
            })
        })
        .collect();
    let brief = snapshot.brief.as_ref().map(|brief| {
        json!({
            "away": hours_away(&brief.since, &brief.until),
            "since": time.day(&brief.since),
            "lines": brief_text(brief),
            "changes": brief.changes.iter().map(|line| clean(line)).collect::<Vec<_>>(),
        })
    });
    let decided = snapshot.decided.iter().map(|decision| {
        json!({
            "at": time.at(&decision.at),
            "by": clean(&decision.by),
            "what": clean(&decision.what),
            "answer": clean(&decision.answer),
            "kind": decision.kind,
            "project": decision.project.as_deref().map(clean),
            "from": decision.from.as_deref().map(clean),
            "note": decision.note.as_deref().map(clean),
        })
    });
    let sources = snapshot.sources.iter().map(|source| {
        json!({
            "name": clean(&source.name),
            "readAt": source.read_at,
            "limitMs": source.limit_ms,
            "stale": source.stale,
        })
    });
    let more_live = snapshot.threads.more.saturating_add(snapshot.tickets.more);
    let more_work = more_live
        .saturating_add(snapshot.recent.more)
        .saturating_add(snapshot.one_shots.more);
    let mut board = object([
        ("ok", json!(true)),
        ("version", json!(1)),
        ("clock", json!(time.at(&snapshot.at))),
        ("at", json!(snapshot.at)),
        ("paused", json!(snapshot.paused)),
        ("need", json!(need_count(snapshot, &all))),
        ("hidden", json!(hidden_needs(snapshot))),
        ("moreWork", json!(more_work)),
        ("moreLive", json!(more_live)),
        ("daemonMb", json!(rounded_mb(snapshot))),
        ("stages", Value::Array(stages)),
        ("decided", json!(snapshot.decided.len())),
        ("decidedItems", decided.collect()),
        ("sources", sources.collect()),
        ("reviews", json!(review_count(snapshot))),
        ("reviewDetails", review_details(snapshot)),
        ("others", Value::Array(others)),
        ("agents", Value::Array(agents)),
        ("brief", brief.unwrap_or_default()),
    ]);
    if let Some(tasks) = &snapshot.scheduled_tasks {
        board["scheduledTasks"] = json!(tasks);
    }
    if let Some(routines) = &snapshot.routines {
        board["routines"] = routines_json(routines, now, &time);
    }
    if let Some(prs) = &snapshot.prs {
        board["prs"] = prs
            .as_ref()
            .map_or(Value::Null, |prs| pr_json(snapshot, prs, now));
    }
    if snapshot.desktop_quiet {
        board["desktopQuiet"] = json!(true);
    }
    if !snapshot.elsewhere.is_empty() {
        let threads = snapshot.elsewhere.iter().map(|thread| {
            json!({
                "thread": thread.thread,
                "project": clean(&thread.project),
                "slug": clean(&thread.slug),
                "machine": clean(&thread.machine),
                "state": thread.state,
                "error": thread.error.as_deref().map(clean),
                "readAt": thread.read_at,
                "stale": thread.old(),
            })
        });
        board["elsewhere"] = threads.collect();
    }
    if let Some(waiting) = &snapshot.proposals_elsewhere {
        board["proposalsElsewhere"] =
            json!({ "count": waiting.count, "stale": waiting.stale, "unread": waiting.unread });
    }
    if !snapshot.lost_starts.is_empty() {
        let starts = snapshot.lost_starts.iter().map(|start| {
            json!({
                "project": clean(&start.project),
                "slug": clean(&start.slug),
                "machine": clean(&start.machine),
                "at": start.at,
                "error": start.error.as_deref().map(clean),
            })
        });
        board["lostStarts"] = starts.collect();
    }
    Ok(board)
}

/// The `Routines` page for the native dashboard: rows attention first, text facts cleaned.
fn routines_json(routines: &Routines, now: i64, time: &Clock) -> Value {
    match routines {
        Routines::Error { error } => {
            json!({"error": clean(error), "more": 0, "attention": 0, "rows": []})
        }
        Routines::Rows { rows, more } => json!({
            "error": null,
            "more": more,
            "attention": rows.iter().filter(|row| row.attention).count(),
            "rows": rows.iter().map(|row| json!({
                "name": clean(&row.name),
                "label": row.label.as_deref().map(clean),
                "state": clean(&row.state),
                "attention": row.attention,
                "fact": routine_fact(row, now, time),
                "summary": row.summary.as_deref().map(clean),
            })).collect::<Vec<_>>(),
        }),
    }
}

/// The owner flag an older daemon left out, derived like its group count: every
/// row to merge or announce, and rows of a handled group that no thread handles.
fn pr_for_you(group: &PrGroup, row: &PrRow) -> bool {
    matches!(group.key.as_str(), "merge" | "announce")
        || (pr_handled(group) && row.thread.is_none())
}

/// The `Pull requests` section for the native dashboard: the text facts, cleaned.
fn pr_json(snapshot: &Snapshot, prs: &PrOverview, now: i64) -> Value {
    json!({
        "total": prs.total,
        "read": prs.read,
        "forYou": prs.for_you,
        "notes": pr_notes(snapshot, prs, now),
        "requests": prs.requests.as_ref().map(|requests| requests.iter().map(|pr| json!({
            "repo": clean(&pr.repo),
            "number": pr.number,
            "title": clean(&pr.title),
            "author": clean(&pr.author),
            "createdAt": pr.created_at,
        })).collect::<Vec<_>>()),
        "groups": prs.groups.iter().map(|group| json!({
            "key": clean(&group.key),
            "title": clean(&group.title),
            "count": group.count,
            "forYou": group.for_you.unwrap_or_else(|| if matches!(group.key.as_str(), "merge" | "announce") {
                group.count
            } else {
                group.items.iter().filter(|row| pr_for_you(group, row)).count()
            }),
            "items": group.items.iter().map(|row| json!({
                "repo": clean(&row.repo),
                "number": row.number,
                "title": clean(&row.title),
                "fact": pr_fact(group, row, now),
                "forYou": row.for_you.unwrap_or_else(|| pr_for_you(group, row)),
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}
