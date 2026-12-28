//! The owner's open PRs grouped by their next action, one list for every board client
//! (`docs/board.md` § Pull requests). The PR pass stores what it read; each snapshot
//! classifies it again with the threads and the announcement channel as they are then.
use super::prs::{
    POLL_MS, RequestedPr, SeenPr, branch_order, pr_conflicting, pr_red, select_owner,
};
use super::slack::TECH_PR_WINDOW_MS as WINDOW_MS;
use crate::storage::db::{Checkout, Followup, Storage, StorageError, TechPrScan};
use crate::time::iso_string;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

/// The last open-PR search the PR pass parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrRead {
    pub read_at: i64,
    /// GitHub's `issueCount`: more than `prs` holds when the search was cut.
    pub total: i64,
    pub prs: Vec<SeenPr>,
    /// The PRs whose review is requested from the owner, oldest first; none when the
    /// answer carried no such list.
    pub requests: Option<Vec<RequestedPr>>,
    /// The watched `(repository slug lowercased, checkout dir)` pairs of that pass.
    pub watched: Vec<(String, String)>,
}

/// Written by the PR pass, read by the board snapshot; empty until the first read.
pub type PrSlot = Rc<RefCell<Option<PrRead>>>;

/// What the board snapshot needs for its `prs`.
pub struct PrFeed {
    pub slot: PrSlot,
    /// `[slack] tech_pr_channel`: none, nothing is to announce.
    pub channel: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Merge,
    Feedback,
    Blocked,
    Announce,
    Waiting,
    Progress,
}

impl Group {
    pub const ALL: [Group; 6] = [
        Group::Merge,
        Group::Feedback,
        Group::Blocked,
        Group::Announce,
        Group::Waiting,
        Group::Progress,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Group::Merge => "merge",
            Group::Feedback => "feedback",
            Group::Blocked => "blocked",
            Group::Announce => "announce",
            Group::Waiting => "waiting",
            Group::Progress => "progress",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Group::Merge => "To merge",
            Group::Feedback => "Feedback",
            Group::Blocked => "CI / conflicts",
            Group::Announce => "To announce",
            Group::Waiting => "Waiting for review",
            Group::Progress => "Drafts and running checks",
        }
    }

    /// Whether a row of this group shows the thread that holds its PR.
    fn handled(self) -> bool {
        matches!(self, Group::Blocked | Group::Feedback)
    }
}

/// What the announcement channel tells about a PR.
#[derive(Debug, Clone, Copy)]
pub enum Announced<'a> {
    /// No `[slack] tech_pr_channel`: nothing is to announce.
    Off,
    /// The channel scan is not finished or not fresh: absence proves nothing.
    Unchecked,
    /// The PRs linked from the stored channel messages, `(repo lowercased, number)`.
    Known(&'a HashSet<(String, i64)>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classed {
    pub group: Group,
    pub fact: String,
    /// When the row's age starts, in milliseconds.
    pub since: Option<i64>,
    /// `approved` or `opened`.
    pub since_kind: &'static str,
}

const NOT_CHECKED: &str = "Green · announcement not checked";

/// Whether the channel scan is finished (equal bounds) and started less than two polls
/// before `now`, so its stored messages hold every announcement of the window.
pub fn coverage(scan: Option<&TechPrScan>, now: i64) -> bool {
    let Some(scan) = scan else {
        return false;
    };
    let started = scan
        .latest
        .split_once('.')
        .map_or(scan.latest.as_str(), |(seconds, _)| seconds)
        .parse::<i64>()
        .ok()
        .map(|seconds| seconds.saturating_mul(1000));
    scan.oldest == scan.latest
        && started.is_some_and(|started| {
            now.saturating_sub(started) < i64::try_from(POLL_MS * 2).unwrap_or(i64::MAX)
        })
}

fn feedback_fact(pr: &SeenPr) -> Option<String> {
    if pr.review_changes || pr.review_decision.as_deref() == Some("CHANGES_REQUESTED") {
        Some("Changes requested".to_string())
    } else if pr.open_threads > 0 {
        let plural = if pr.open_threads == 1 { "" } else { "s" };
        Some(format!("{} open review thread{plural}", pr.open_threads))
    } else if pr.review_inline_unknown || pr.feedback.iter().any(|item| item.what == "inline") {
        Some("New inline comments".to_string())
    } else {
        None
    }
}

fn failed_fact(pr: &SeenPr) -> String {
    match pr.failed.split_first() {
        None => "Checks failed".to_string(),
        Some((first, [])) => format!("Checks failed: {first}"),
        Some((first, rest)) => format!("Checks failed: {first} +{}", rest.len()),
    }
}

fn merge_fact(pr: &SeenPr) -> String {
    let review = match pr.review_decision.as_deref() {
        Some("APPROVED") => "Approved",
        None => "No review required",
        Some(_) => "Mergeable",
    };
    if pr.rollup.is_none() {
        format!("{review} · no checks")
    } else {
        review.to_string()
    }
}

fn waiting_fact(pr: &SeenPr) -> &'static str {
    match (pr.review_decision.as_deref(), pr.merge_state.as_str()) {
        (Some("APPROVED"), "BLOCKED") => "Approved · blocked by branch rules",
        (Some("REVIEW_REQUIRED"), _) => "Review required",
        (_, "CLEAN" | "HAS_HOOKS") => "No write access",
        (_, "BLOCKED") => "Blocked by branch rules",
        (_, "UNSTABLE") => "Some checks not passing",
        (_, "UNKNOWN") => "Merge state unknown",
        _ => "Waiting",
    }
}

/// The group and fact of `pr`, by the first rule that matches (`docs/board.md`):
/// draft, failed or conflicting or behind, feedback, running checks, mergeable, to announce,
/// waiting.
pub fn classify(pr: &SeenPr, announced: Announced<'_>, now: i64) -> Classed {
    let (group, fact) = if pr.draft {
        (Group::Progress, "Draft".to_string())
    } else if pr_red(pr) {
        (Group::Blocked, failed_fact(pr))
    } else if pr.mergeable == "CONFLICTING" {
        (Group::Blocked, "Conflicts with base".to_string())
    } else if pr.merge_state == "BEHIND" {
        (Group::Blocked, "Behind base".to_string())
    } else if let Some(fact) = feedback_fact(pr) {
        (Group::Feedback, fact)
    } else if matches!(pr.rollup.as_deref(), Some("PENDING" | "EXPECTED")) {
        (Group::Progress, "Checks running".to_string())
    } else if matches!(pr.merge_state.as_str(), "CLEAN" | "HAS_HOOKS") && pr.writable {
        (Group::Merge, merge_fact(pr))
    } else {
        let candidate =
            pr.own && pr.rollup.as_deref() == Some("SUCCESS") && pr.mergeable == "MERGEABLE";
        let in_window = pr
            .created_at
            .is_some_and(|at| at >= now.saturating_sub(WINDOW_MS));
        match announced {
            Announced::Unchecked if candidate => (Group::Waiting, NOT_CHECKED.to_string()),
            Announced::Known(_) if candidate && !in_window => {
                (Group::Waiting, NOT_CHECKED.to_string())
            }
            Announced::Known(links)
                if candidate && !links.contains(&(pr.repo.to_lowercase(), pr.number)) =>
            {
                (Group::Announce, "Green · not announced".to_string())
            }
            _ => (Group::Waiting, waiting_fact(pr).to_string()),
        }
    };
    let approved = pr.review_approvals.iter().filter_map(|(_, at)| *at).max();
    let (since, since_kind) = match approved {
        Some(at) if group == Group::Merge => (Some(at), "approved"),
        _ => (pr.created_at, "opened"),
    };
    Classed {
        group,
        fact,
        since,
        since_kind,
    }
}

/// The board snapshot's `prs`: the six groups in order, rows oldest first, each `blocked` and
/// `feedback` row with the live thread holding its branch now (none for a fork PR, whose
/// branch lives in another repository). `forYou` counts the rows to
/// merge or announce and the blocked or feedback rows no thread handles.
pub fn overview_json(
    storage: &Storage,
    read: &PrRead,
    projects: &[(String, String)],
    channel: Option<&str>,
    now: i64,
) -> Result<Value, StorageError> {
    let links;
    let announced = match channel {
        None => Announced::Off,
        Some(channel) if coverage(storage.tech_pr_scan(channel)?.as_ref(), now) => {
            links = storage.tech_pr_links(channel)?;
            Announced::Known(&links)
        }
        Some(_) => Announced::Unchecked,
    };
    let watched = || {
        read.watched
            .iter()
            .map(|(slug, dir)| (slug.as_str(), dir.as_str()))
    };
    let checkouts: Vec<_> = projects
        .iter()
        .map(|(project, dir)| Checkout {
            project: project.clone(),
            dir: dir.clone(),
            upstream: read
                .watched
                .iter()
                .find(|(_, path)| path == dir)
                .map(|(repo, _)| repo.clone()),
        })
        .collect();
    let mut rows = Vec::new();
    let branches: Vec<_> = read
        .prs
        .iter()
        .filter(|p| !p.fork)
        .map(|p| p.branch.as_str())
        .collect();
    let owners = storage.branch_threads(&branches)?;
    let reads: Vec<_> = read
        .prs
        .iter()
        .filter(|p| !p.fork)
        .map(|p| crate::storage::db::FollowupRead {
            repo: &p.repo,
            number: p.number,
            branch: &p.branch,
            head: &p.head,
            red: pr_red(p),
            conflict: pr_conflicting(p),
        })
        .collect();
    let mut followups = storage
        .specialist_pr_followups(&reads, &checkouts)?
        .into_iter();
    for pr in &read.prs {
        let mut classed = classify(pr, announced, now);
        if matches!(classed.group, Group::Merge | Group::Announce)
            && !pr.fork
            && let Some(order) = branch_order(storage, watched(), &pr.repo, &pr.branch)?
        {
            classed.group = Group::Progress;
            classed.fact = format!("Order {order} says when it may ship");
        }
        let thread = if classed.group.handled() && !pr.fork {
            select_owner(
                &owners,
                watched(),
                &pr.repo,
                &pr.branch,
                Some((pr.number, &pr.url)),
            )
            .map_or(
                Value::Null,
                |thread| json!({ "slug": thread.slug, "state": thread.state.as_str() }),
            )
        } else {
            Value::Null
        };
        let mut owner_action = classed.group.handled() && thread.is_null();
        if !pr.fork
            && let Some((status, posted)) = followups.next().flatten()
        {
            let status = if status == Followup::Missing
                && (read.read_at > now || now.saturating_sub(read.read_at) > (POLL_MS * 2) as i64)
            {
                Followup::Unknown
            } else {
                status
            };
            classed.fact.push_str(" · ");
            classed.fact.push_str(status.fact());
            if posted && status == Followup::Missing {
                classed.fact.push_str(" · see the PR event in Slack");
            }
            owner_action = matches!(status, Followup::Missing | Followup::Unknown);
            if owner_action && matches!(classed.group, Group::Waiting | Group::Progress) {
                classed.group = if pr_red(pr) {
                    Group::Blocked
                } else {
                    Group::Feedback
                };
            }
        }
        owner_action |= matches!(classed.group, Group::Merge | Group::Announce);
        rows.push((classed, pr, thread, owner_action));
    }
    rows.sort_by(|(a, a_pr, ..), (b, b_pr, ..)| {
        (a.since.is_none(), a.since, &a_pr.repo, a_pr.number).cmp(&(
            b.since.is_none(),
            b.since,
            &b_pr.repo,
            b_pr.number,
        ))
    });
    let for_you = rows
        .iter()
        .filter(|(_, _, _, owner_action)| *owner_action)
        .count();
    let groups: Vec<Value> = Group::ALL
        .iter()
        .map(|group| {
            let items: Vec<Value> = rows
                .iter()
                .filter(|(classed, ..)| classed.group == *group)
                .map(|(classed, pr, thread, owner_action)| {
                    json!({
                        "repo": pr.repo,
                        "number": pr.number,
                        "url": pr.url,
                        "title": pr.title,
                        "fact": classed.fact,
                        "since": classed.since.map(iso_string),
                        "sinceKind": classed.since_kind,
                        "updatedAt":pr.updated_at.map(iso_string), "head":pr.head,
                        "thread": thread,
                        "forYou": owner_action,
                    })
                })
                .collect();
            json!({
                "key": group.key(),
                "title": group.title(),
                "count": items.len(),
                "forYou": rows.iter().filter(|(classed, _, _, owner_action)| classed.group == *group && *owner_action).count(),
                "items": items,
            })
        })
        .collect();
    Ok(json!({
        "readAt": iso_string(read.read_at),
        "total": read.total,
        "read": read.prs.len(),
        "forYou": for_you,
        "groups": groups,
        "requests": read.requests.as_ref().map(|requests| requests.iter().map(|pr| json!({
            "repo": pr.repo,
            "number": pr.number,
            "title": pr.title,
            "author": pr.author,
            "createdAt": pr.created_at.map(iso_string),
        })).collect::<Vec<_>>()),
    }))
}
