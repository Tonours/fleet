//! Native PR reviews. The loop polls `gh` for review requests, lets a head
//! settle, then reviews it in a detached checkout (or from the diff alone)
//! through the one-shot runner.
//!
//! Differences from the TS, all forced by the runtime: the zod schemas are
//! hand-checked serde structs (the text of a malformed answer differs), and
//! `start` returns the storage error instead of throwing it.

use super::call_guard::named_loop;
use super::daemon::{DaemonOneShotResult, OneShotRequest, outcome_name};
use super::git_turns;
use super::socket::{CallError, CallResult, LocalFuture};
use super::tasks::{Done, spawn_eager};
use super::threads::worktree::holds_mount;
use crate::board::render::clean;
use crate::config::schema::{AgentSpec, HarnessKind, js_trim};
use crate::config::schema::{ProjectCatalog, ProjectSpec};
use crate::harness::run::{ReadCommandOptions, read_command};
use crate::paths::absolute;
use crate::storage::db::{
    NewReview, ReviewPatch, ReviewRecord, ReviewState, ReviewVerdict, Storage, StorageError,
};
use crate::time::{iso_string, now_ms, parse_ms};
use regex::Regex;
use serde::Deserialize;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs;
use std::future::Future;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};
use std::task::{Context, Waker};
use std::time::Duration;
use tokio::sync::OnceCell;
use tokio::task::JoinHandle;

pub const POLL_MS: u64 = 5 * 60_000;
const SETTLE_MS: i64 = 10 * 60_000;
const DAY_MS: i64 = 24 * 3_600_000;
const MAX_LINES: i64 = 5000;
const MAX_DIFF_CHARS: usize = 400_000;
const CONCURRENT: i64 = 2;
const DAILY: i64 = 20;
const ATTEMPTS: i64 = 3;
const REVIEW_TIMEOUT_MS: i64 = 20 * 60_000;
const COMMAND_TIMEOUT_MS: u64 = 60_000;
const SEARCH_LIMIT: i64 = 100;
const GONE: &str = "no longer awaits your review";
const REQUESTER_READS: usize = 3;
const REQUESTER_QUERY: &str = r#"query($owner:String!,$name:String!,$number:Int!,$before:String){
  viewer{id}
  repository(owner:$owner,name:$name){
    pullRequest(number:$number){
      headRefOid
      additions
      deletions
      reviewRequests(first:50){
        nodes{
          requestedReviewer{__typename ... on User{id}}
        }
      }
      timelineItems(last:100,before:$before,itemTypes:[REVIEW_REQUESTED_EVENT,REVIEW_REQUEST_REMOVED_EVENT]){
        pageInfo{hasPreviousPage startCursor endCursor}
        nodes{
          __typename
          ... on ReviewRequestedEvent{
            actor{__typename ... on User{id}}
            requestedReviewer{__typename ... on User{id}}
          }
          ... on ReviewRequestRemovedEvent{
            requestedReviewer{__typename ... on User{id}}
          }
        }
      }
    }
  }
}"#;

static VERDICT: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"(?i)^verdict:\s*(approve|comment|request-changes)\s*$").expect("valid pattern")
});
pub(crate) static ORIGIN: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"github\.com[:/]([^/]+/[^/]+?)(?:\.git)?/?$").expect("valid pattern")
});

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repository {
    name_with_owner: String,
}

#[derive(Deserialize)]
struct Author {
    login: String,
    is_bot: Option<bool>,
    #[serde(rename = "type")]
    kind: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Found {
    repository: Repository,
    number: i64,
    url: String,
    title: String,
    is_draft: bool,
    author: Author,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pulled {
    head_ref_oid: String,
    additions: u64,
    deletions: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RequestTrust {
    Trusted,
    Untrusted,
    NoRequestEvent,
    Withdrawn,
}

/// What one answer says of the viewer's review request on a pull request.
struct RequestCheck {
    trust: RequestTrust,
    pending: bool,
    head: Option<String>,
    additions: Option<u64>,
    deletions: Option<u64>,
}

#[derive(Deserialize)]
struct RequesterResponse {
    data: Option<RequesterData>,
    #[serde(default)]
    errors: Vec<RequesterError>,
}

#[derive(Deserialize)]
struct RequesterError {
    message: String,
}

#[derive(Deserialize)]
struct RequesterData {
    viewer: RequestIdentity,
    repository: Option<RequestRepository>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequestRepository {
    pull_request: Option<RequestPull>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequestPull {
    head_ref_oid: Option<String>,
    additions: Option<u64>,
    deletions: Option<u64>,
    review_requests: Option<RequestReviewRequests>,
    timeline_items: RequestTimeline,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequestReviewRequests {
    nodes: Vec<Option<RequestReviewer>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequestReviewer {
    requested_reviewer: Option<RequestIdentity>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequestTimeline {
    page_info: Option<RequestPageInfo>,
    nodes: Vec<Option<RequestEvent>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequestPageInfo {
    has_previous_page: Option<bool>,
    start_cursor: Option<String>,
    end_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequestEvent {
    #[serde(rename = "__typename")]
    kind: Option<String>,
    actor: Option<RequestIdentity>,
    requested_reviewer: Option<RequestIdentity>,
}

#[derive(Deserialize)]
struct RequestIdentity {
    id: Option<String>,
}

/// What the last read before a model starts says of the review.
enum Last {
    Run,
    Held(String),
    Gone(String),
    RequestedAgain,
}

fn pull_of(data: RequesterData) -> Result<RequestPull, String> {
    data.repository
        .and_then(|repository| repository.pull_request)
        .ok_or_else(|| "GitHub GraphQL returned no pull request".to_string())
}

/// The cursor of a timeline page's newest event: what changes once a newer
/// request or removal exists.
fn timeline_boundary(timeline: &RequestTimeline) -> Option<String> {
    timeline
        .page_info
        .as_ref()
        .and_then(|info| info.end_cursor.clone())
}

/// The newest event of `timeline` that targets the viewer: whether it removed
/// the request, and who requested it.
fn latest_for(timeline: &RequestTimeline, viewer: &str) -> Option<(bool, Option<String>)> {
    timeline.nodes.iter().flatten().rev().find_map(|event| {
        let mine = event
            .requested_reviewer
            .as_ref()
            .and_then(|reviewer| reviewer.id.as_deref())
            == Some(viewer);
        mine.then(|| {
            (
                event.kind.as_deref() == Some("ReviewRequestRemovedEvent"),
                event.actor.as_ref().and_then(|actor| actor.id.clone()),
            )
        })
    })
}

fn trust_of(latest: Option<(bool, Option<String>)>, trusted: &[String]) -> RequestTrust {
    match latest {
        None => RequestTrust::NoRequestEvent,
        Some((true, _)) => RequestTrust::Withdrawn,
        Some((false, requester)) => {
            if requester.is_some_and(|requester| trusted.contains(&requester)) {
                RequestTrust::Trusted
            } else {
                RequestTrust::Untrusted
            }
        }
    }
}

fn pending_of(pull: &RequestPull, viewer: &str) -> bool {
    pull.review_requests.as_ref().is_some_and(|requests| {
        requests.nodes.iter().flatten().any(|request| {
            request
                .requested_reviewer
                .as_ref()
                .and_then(|reviewer| reviewer.id.as_deref())
                == Some(viewer)
        })
    })
}

/// What a failed step can be: the storage error is fatal, anything else is
/// a message.
enum Fail {
    Storage(StorageError),
    Other(String),
}

impl From<StorageError> for Fail {
    fn from(error: StorageError) -> Self {
        Self::Storage(error)
    }
}

impl From<CallError> for Fail {
    fn from(error: CallError) -> Self {
        match error {
            CallError::Storage(error) => Self::Storage(error),
            other => Self::Other(other.message().to_string()),
        }
    }
}

/// A run's end as `settle` reads it: the TS `DaemonOneShotResult`.
pub(super) struct Ended {
    pub(super) outcome: String,
    pub(super) text: Option<String>,
    pub(super) error: Option<String>,
    session_id: Option<String>,
}

impl Ended {
    pub(super) fn error(message: String) -> Self {
        Self {
            outcome: "error".to_string(),
            text: None,
            error: Some(message),
            session_id: None,
        }
    }

    pub(super) fn of(result: DaemonOneShotResult) -> Self {
        match result {
            DaemonOneShotResult::Paused => Self {
                outcome: "paused".to_string(),
                text: None,
                error: None,
                session_id: None,
            },
            DaemonOneShotResult::Done { result, session_id } => Self {
                outcome: outcome_name(result.outcome).to_string(),
                text: result.text,
                error: result.error,
                session_id,
            },
        }
    }
}

pub type RunObserver =
    Rc<dyn Fn(OneShotRequest, bool) -> LocalFuture<'static, CallResult<DaemonOneShotResult>>>;

pub struct ReviewDeps {
    pub storage: Rc<Storage>,
    pub agent: AgentSpec,
    pub gh: String,
    pub git: String,
    pub repos: Vec<String>,
    pub data_dir: PathBuf,
    pub run_observer: RunObserver,
    pub log: Rc<dyn Fn(&str)>,
    pub on_fatal: Rc<dyn Fn(&StorageError)>,
    pub poll_ms: Option<u64>,
    pub settle_ms: Option<u64>,
    pub now: Option<Rc<dyn Fn() -> i64>>,
    pub orgs: Vec<String>,
    pub trusted_requester_ids: Vec<String>,
}

pub fn review_id(repo: &str, number: i64, head: &str) -> String {
    format!("{repo}#{number}@{head}")
}

pub fn review_prompt(
    agent: &AgentSpec,
    review: &ReviewRecord,
    diff: &str,
    checkout: bool,
) -> String {
    [
        agent.role.as_str(),
        "",
        &format!(
            "You are {}, reviewing pull request {} for the owner: {}#{} \"{}\" by {}, head {}.",
            agent.name,
            review.url,
            review.repo,
            review.number,
            clean(&review.title),
            clean(review.author.as_deref().unwrap_or("unknown")),
            review.head
        ),
        if checkout {
            "Your working directory is a detached checkout of exactly that head: read the code around the diff there."
        } else {
            "No checkout of the repository is available. You have no file tools: review from the diff below."
        },
        "Do not post anything to GitHub (no review, comment, approval, label or push) and change no file: the owner reads your report and decides.",
        "Reply with the review in Markdown: findings first, most severe first, each with file:line evidence. End with one last line, exactly `verdict: approve`, `verdict: comment` or `verdict: request-changes`.",
        "The diff, as `gh pr diff` printed it:",
        diff,
    ]
    .join("\n")
}

pub fn verdict_of(text: &str) -> Option<ReviewVerdict> {
    let trimmed = text.trim_end_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    let last = trimmed.rsplit('\n').next().unwrap_or("");
    let stripped: String = last
        .chars()
        .filter(|c| !matches!(c, '`' | '*' | '_'))
        .collect();
    let captures = VERDICT.captures(js_trim(&stripped))?;
    match captures[1].to_lowercase().as_str() {
        "approve" => Some(ReviewVerdict::Approve),
        "comment" => Some(ReviewVerdict::Comment),
        "request-changes" => Some(ReviewVerdict::RequestChanges),
        _ => None,
    }
}

fn js_length(text: &str) -> usize {
    text.encode_utf16().count()
}

struct Placed {
    dir: String,
    path: PathBuf,
}

type RepoOrigins = Rc<OnceCell<Vec<(String, String)>>>;

pub struct Reviews {
    project_catalog: Option<ProjectCatalog>,
    deps: ReviewDeps,
    now: Rc<dyn Fn() -> i64>,
    runs: RefCell<Vec<(String, Done)>>,
    said: RefCell<HashMap<String, String>>,
    origins: RefCell<(Option<Arc<[ProjectSpec]>>, RepoOrigins)>,
    inflight: RefCell<Option<Done>>,
    timer: RefCell<Option<JoinHandle<()>>>,
    stopped: Cell<bool>,
}

pub fn create_reviews(deps: ReviewDeps) -> Rc<Reviews> {
    reviews_with_projects(deps, None)
}

pub(crate) fn reviews_with_projects(
    deps: ReviewDeps,
    project_catalog: Option<ProjectCatalog>,
) -> Rc<Reviews> {
    Rc::new(Reviews {
        project_catalog,
        now: deps.now.clone().unwrap_or_else(|| Rc::new(now_ms)),
        deps,
        runs: RefCell::new(Vec::new()),
        said: RefCell::new(HashMap::new()),
        origins: RefCell::default(),
        inflight: RefCell::new(None),
        timer: RefCell::new(None),
        stopped: Cell::new(false),
    })
}

fn valid_oid(oid: &str) -> bool {
    oid.len() == 40
        && oid
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

impl Reviews {
    fn log(&self, line: &str) {
        (self.deps.log)(line);
    }

    fn storage(&self) -> &Storage {
        &self.deps.storage
    }

    fn running(&self, id: &str) -> bool {
        self.runs.borrow().iter().any(|(run, _)| run == id)
    }

    fn once(&self, key: &str, line: &str) {
        if self.said.borrow().get(key).map(String::as_str) == Some(line) {
            return;
        }
        self.said
            .borrow_mut()
            .insert(key.to_string(), line.to_string());
        self.log(line);
    }

    async fn gh(&self, args: &[&str]) -> Result<String, String> {
        let mut env: Vec<(String, String)> = std::env::vars()
            .filter(|(key, _)| key != "GH_PROMPT_DISABLED" && key != "GH_NO_UPDATE_NOTIFIER")
            .collect();
        env.push(("GH_PROMPT_DISABLED".to_string(), "1".to_string()));
        env.push(("GH_NO_UPDATE_NOTIFIER".to_string(), "1".to_string()));
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        let options = ReadCommandOptions {
            health: self.deps.storage.health_recorder(),
            cwd: None,
            env: Some(env),
            stdin: None,
        };
        let log = |line: &str| self.log(line);
        let read = super::gh::read(&self.deps.gh, &args, COMMAND_TIMEOUT_MS, &options, log);
        read.await.map_err(|(error, _)| error)
    }

    async fn git(&self, dir: &str, args: &[&str]) -> Result<String, String> {
        let mut full: Vec<String> = ["-C", dir, "-c", "core.hooksPath=/dev/null"]
            .iter()
            .map(ToString::to_string)
            .collect();
        full.extend(args.iter().map(ToString::to_string));
        read_command(
            &self.deps.git,
            &full,
            COMMAND_TIMEOUT_MS,
            Some(&ReadCommandOptions {
                health: self.deps.storage.health_recorder(),
                ..ReadCommandOptions::default()
            }),
        )
        .await
    }

    fn named(review: &ReviewRecord) -> String {
        format!(
            "{}-{}-{}",
            review.repo.replacen('/', "_", 1),
            review.number,
            review.head
        )
    }

    async fn view(&self, repo: &str, number: i64) -> Result<Pulled, String> {
        let number = number.to_string();
        let text = self
            .gh(&[
                "pr",
                "view",
                &number,
                "--repo",
                repo,
                "--json",
                "headRefOid,additions,deletions",
            ])
            .await?;
        let pulled: Pulled = serde_json::from_str(&text).map_err(|error| error.to_string())?;
        if !valid_oid(&pulled.head_ref_oid) {
            return Err(format!("invalid headRefOid {}", pulled.head_ref_oid));
        }
        Ok(pulled)
    }

    /// The latest review-request event for the viewer, whether the viewer is
    /// still a pending reviewer, and the head, all read in the same answer,
    /// so a check on it sees one moment of the PR.
    async fn trusted_request(&self, repo: &str, number: i64) -> Result<RequestCheck, String> {
        let (owner, name) = repo
            .split_once('/')
            .ok_or_else(|| format!("invalid repository {repo}"))?;
        for _ in 0..REQUESTER_READS {
            let newest = self.requester_page(owner, name, number, None).await?;
            let viewer = newest
                .viewer
                .id
                .clone()
                .ok_or_else(|| "GitHub GraphQL returned no viewer ID".to_string())?;
            let first = pull_of(newest)?;
            let pending = pending_of(&first, &viewer);
            let boundary = timeline_boundary(&first.timeline_items);
            let head = first.head_ref_oid;
            let additions = first.additions;
            let deletions = first.deletions;
            let mut timeline = first.timeline_items;
            let mut latest = latest_for(&timeline, &viewer);
            let mut before: Option<String> = None;
            let mut paged = false;
            while latest.is_none() {
                let previous = timeline
                    .page_info
                    .as_ref()
                    .filter(|info| info.has_previous_page == Some(true))
                    .and_then(|info| info.start_cursor.clone());
                let Some(cursor) = previous else {
                    break;
                };
                if before.as_deref() == Some(cursor.as_str()) {
                    return Err("GitHub returned the same timeline cursor twice".to_string());
                }
                before = Some(cursor.clone());
                let data = self
                    .requester_page(owner, name, number, Some(&cursor))
                    .await?;
                if data.viewer.id.as_deref() != Some(viewer.as_str()) {
                    return Err("GitHub GraphQL returned another viewer".to_string());
                }
                timeline = pull_of(data)?.timeline_items;
                latest = latest_for(&timeline, &viewer);
                paged = true;
            }
            if !paged {
                return Ok(RequestCheck {
                    trust: trust_of(latest, &self.deps.trusted_requester_ids),
                    pending,
                    head,
                    additions,
                    deletions,
                });
            }
            let again = pull_of(self.requester_page(owner, name, number, None).await?)?;
            if timeline_boundary(&again.timeline_items) == boundary {
                return Ok(RequestCheck {
                    trust: trust_of(latest, &self.deps.trusted_requester_ids),
                    pending: pending_of(&again, &viewer),
                    head: again.head_ref_oid,
                    additions: again.additions,
                    deletions: again.deletions,
                });
            }
        }
        Err("GitHub's review requests kept changing while they were read".to_string())
    }

    /// One page of the pull request's review-request timeline, newest events
    /// first; `before` reads the page older than that cursor.
    async fn requester_page(
        &self,
        owner: &str,
        name: &str,
        number: i64,
        before: Option<&str>,
    ) -> Result<RequesterData, String> {
        // Several PRs are read at once: one of them can have met a limit since.
        if super::gh::paused() {
            return Err("background reads of GitHub pause".to_string());
        }
        let mut args: Vec<String> = vec![
            "api".into(),
            "graphql".into(),
            "-f".into(),
            format!("owner={owner}"),
            "-f".into(),
            format!("name={name}"),
            "-F".into(),
            format!("number={number}"),
            "-f".into(),
            format!("query={REQUESTER_QUERY}"),
        ];
        if let Some(before) = before {
            args.extend(["-f".into(), format!("before={before}")]);
        }
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let text = self.gh(&args).await?;
        let response: RequesterResponse =
            serde_json::from_str(&text).map_err(|error| error.to_string())?;
        if let Some(error) = response.errors.first() {
            return Err(format!("GitHub GraphQL: {}", error.message));
        }
        response
            .data
            .ok_or_else(|| "GitHub GraphQL returned no data".to_string())
    }

    fn held_as(key: &str, trust: RequestTrust) -> String {
        match trust {
            RequestTrust::Trusted => String::new(),
            RequestTrust::Untrusted => format!("reviews: {key} held: requester is not trusted"),
            RequestTrust::NoRequestEvent => format!(
                "reviews: {key} held: no review request for the viewer in the readable timeline"
            ),
            RequestTrust::Withdrawn => {
                format!("reviews: {key} held: the review request was withdrawn")
            }
        }
    }

    async fn repo_dir(&self, repo: &str) -> Option<String> {
        let projects = self.project_catalog.as_ref().map(ProjectCatalog::snapshot);
        let repos = projects.as_ref().map_or_else(
            || self.deps.repos.clone(),
            |projects| {
                projects
                    .iter()
                    .flat_map(|project| project.repos.clone())
                    .collect()
            },
        );
        let cached = {
            let mut cached = self.origins.borrow_mut();
            if !ProjectCatalog::same_snapshot(&cached.0, &projects) {
                *cached = (projects, Rc::new(OnceCell::new()));
            }
            Rc::clone(&cached.1)
        };
        let origins = cached
            .get_or_init(|| async {
                let mut found: Vec<(String, String)> = Vec::new();
                for dir in &repos {
                    if let Ok(url) = self.git(dir, &["remote", "get-url", "origin"]).await
                        && let Some(slug) =
                            ORIGIN.captures(js_trim(&url)).map(|c| c[1].to_lowercase())
                        && !found.iter().any(|(known, _)| *known == slug)
                    {
                        found.push((slug, dir.clone()));
                    }
                }
                found
            })
            .await;
        let wanted = repo.to_lowercase();
        origins
            .iter()
            .find(|(slug, _)| *slug == wanted)
            .map(|(_, dir)| dir.clone())
    }

    async fn checkout(&self, review: &ReviewRecord) -> Option<Placed> {
        let dir = self.repo_dir(&review.repo).await?;
        let folder = self.deps.data_dir.join("reviews").join("worktrees");
        let path = absolute(folder.join(Self::named(review)));
        let placed: Result<(), String> = async {
            self.git(
                &dir,
                &[
                    "fetch",
                    "--quiet",
                    "origin",
                    &format!("refs/pull/{}/head", review.number),
                ],
            )
            .await?;
            self.git(
                &dir,
                &["cat-file", "-e", &format!("{}^{{commit}}", review.head)],
            )
            .await?;
            if holds_mount(&path).await {
                return Err(format!("something is mounted in {}", path.display()));
            }
            let remove_path = path.clone();
            tokio::task::spawn_blocking(move || match fs::remove_dir_all(&remove_path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error.to_string()),
            })
            .await
            .map_err(|error| error.to_string())??;
            let _turn = git_turns::worktrees(&dir).await;
            self.git(&dir, &["worktree", "prune"]).await?;
            self.git(
                &dir,
                &[
                    "worktree",
                    "add",
                    "--detach",
                    &path.to_string_lossy(),
                    &review.head,
                ],
            )
            .await?;
            Ok(())
        }
        .await;
        match placed {
            Ok(()) => Some(Placed { dir, path }),
            Err(error) => {
                self.log(&format!("reviews: {}: no checkout: {error}", review.id));
                None
            }
        }
    }

    async fn remove_checkout(&self, placed: &Placed) {
        let path = placed.path.to_string_lossy();
        let _turn = git_turns::worktrees(&placed.dir).await;
        if holds_mount(&*path).await {
            self.log(&format!(
                "reviews: worktree {path} not removed: something is mounted in it; unmount it, then delete the folder"
            ));
            return;
        }
        if let Err(error) = self
            .git(&placed.dir, &["worktree", "remove", "--force", &path])
            .await
        {
            self.log(&format!("reviews: worktree {path} not removed: {error}"));
        }
    }

    fn iso(&self, at: i64) -> String {
        iso_string(at)
    }

    fn settle(&self, review: &ReviewRecord, result: &Ended) -> Result<(), Fail> {
        let at = self.iso((self.now)());
        if result.outcome == "paused" || result.outcome == "interrupted" {
            self.storage().set_review(
                &review.id,
                &ReviewPatch {
                    state: Some(ReviewState::Waiting),
                    note: Some(Some(
                        "the review waits: the fleet is paused or the daemon stopped".to_string(),
                    )),
                    ..ReviewPatch::default()
                },
            )?;
            return Ok(());
        }
        let session_id = Some(result.session_id.clone());
        let text = if result.outcome == "ok" {
            js_trim(result.text.as_deref().unwrap_or("")).to_string()
        } else {
            String::new()
        };
        if !text.is_empty() {
            let reports = self.deps.data_dir.join("reviews").join("reports");
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&reports)
                .map_err(|error| Fail::Other(error.to_string()))?;
            let report = reports.join(format!("{}.md", Self::named(review)));
            write_report(&report, &format!("{text}\n"))
                .map_err(|error| Fail::Other(error.to_string()))?;
            let report = report.to_string_lossy().into_owned();
            let verdict = verdict_of(&text);
            self.storage().set_review(
                &review.id,
                &ReviewPatch {
                    state: Some(ReviewState::Reviewed),
                    report: Some(Some(report.clone())),
                    verdict: Some(verdict),
                    session_id,
                    ended_at: Some(Some(at)),
                    note: Some(verdict.is_none().then(|| "no verdict line".to_string())),
                    ..ReviewPatch::default()
                },
            )?;
            self.log(&format!(
                "reviews: {} reviewed: {}, {report}",
                review.id,
                verdict.map_or("no verdict", |verdict| verdict.as_str())
            ));
            return Ok(());
        }
        let failure = if result.outcome == "ok" {
            "empty reply".to_string()
        } else {
            match &result.error {
                None => result.outcome.clone(),
                Some(error) => format!("{}: {error}", result.outcome),
            }
        };
        let attempts = review.attempts + 1;
        let failed = attempts >= ATTEMPTS;
        self.storage().set_review(
            &review.id,
            &ReviewPatch {
                state: Some(if failed {
                    ReviewState::Failed
                } else {
                    ReviewState::Waiting
                }),
                attempts: Some(attempts),
                session_id,
                note: Some(Some(format!("attempt {attempts} failed: {failure}"))),
                ended_at: failed.then_some(Some(at)),
                ..ReviewPatch::default()
            },
        )?;
        self.log(&format!(
            "reviews: {} attempt {attempts} failed{}: {failure}",
            review.id,
            if failed { " for good" } else { "" }
        ));
        Ok(())
    }

    fn drop_review(&self, review: &ReviewRecord, note: &str) -> Result<(), StorageError> {
        self.storage().set_review(
            &review.id,
            &ReviewPatch {
                state: Some(ReviewState::Skipped),
                note: Some(Some(note.to_string())),
                ended_at: Some(Some(self.iso((self.now)()))),
                ..ReviewPatch::default()
            },
        )?;
        self.log(&format!("reviews: {} skipped: {note}", review.id));
        Ok(())
    }

    async fn review(&self, row: &ReviewRecord) -> Result<(), Fail> {
        self.storage().set_review(
            &row.id,
            &ReviewPatch {
                state: Some(ReviewState::Running),
                started_at: Some(Some(self.iso((self.now)()))),
                ..ReviewPatch::default()
            },
        )?;
        self.log(&format!("reviews: {} starts", row.id));
        let number = row.number.to_string();
        let diff = self
            .gh(&["pr", "diff", &number, "--repo", &row.repo])
            .await
            .map_err(Fail::Other)?;
        let length = js_length(&diff);
        if length > MAX_DIFF_CHARS {
            self.drop_review(
                row,
                &format!("diff of {length} chars, over {MAX_DIFF_CHARS}"),
            )?;
            return Ok(());
        }
        let pulled = self
            .view(&row.repo, row.number)
            .await
            .map_err(Fail::Other)?;
        if pulled.head_ref_oid != row.head {
            self.drop_review(
                row,
                &format!("the head moved to {}", &pulled.head_ref_oid[..8]),
            )?;
            return Ok(());
        }
        // Only Claude's restricted file tools confine reads to a checkout.
        let placed = match self.deps.agent.harness.kind {
            HarnessKind::Claude => self.checkout(row).await,
            HarnessKind::Pi | HarnessKind::Codex => None,
        };
        let last = match self.trusted_request(&row.repo, row.number).await {
            Ok(RequestCheck {
                trust: RequestTrust::Trusted,
                head: Some(head),
                pending: true,
                ..
            }) if head == row.head => Last::Run,
            Ok(RequestCheck {
                trust: RequestTrust::Trusted,
                head: Some(head),
                pending: true,
                ..
            }) => Last::Gone(format!("the head moved to {}", &head[..8])),
            Ok(RequestCheck {
                trust: RequestTrust::Trusted,
                pending: false,
                ..
            }) => Last::RequestedAgain,
            Ok(RequestCheck {
                trust: RequestTrust::Trusted,
                ..
            }) => Last::Held("the head was not read with the review request".to_string()),
            Ok(RequestCheck {
                trust: RequestTrust::Untrusted,
                ..
            }) => Last::Held("requester is not trusted".to_string()),
            Ok(RequestCheck {
                trust: RequestTrust::NoRequestEvent,
                ..
            }) => {
                Last::Held("no review request for the viewer in the readable timeline".to_string())
            }
            Ok(RequestCheck {
                trust: RequestTrust::Withdrawn,
                ..
            }) => Last::Held("the review request was withdrawn".to_string()),
            Err(error) => Last::Held(format!("requester not read: {error}")),
        };
        if !matches!(last, Last::Run)
            && let Some(placed) = &placed
        {
            self.remove_checkout(placed).await;
        }
        match last {
            Last::Run => {}
            Last::Gone(note) => {
                self.drop_review(row, &note)?;
                return Ok(());
            }
            Last::RequestedAgain => {
                self.storage().set_review(
                    &row.id,
                    &ReviewPatch {
                        state: Some(ReviewState::Waiting),
                        note: Some(Some(GONE.to_string())),
                        started_at: Some(row.started_at.clone()),
                        ..ReviewPatch::default()
                    },
                )?;
                self.log(&format!("reviews: {} waits to be requested again", row.id));
                return Ok(());
            }
            Last::Held(why) => {
                self.storage().set_review(
                    &row.id,
                    &ReviewPatch {
                        state: Some(ReviewState::Waiting),
                        note: Some(Some(format!("the review waits: {why}"))),
                        started_at: Some(row.started_at.clone()),
                        ..ReviewPatch::default()
                    },
                )?;
                self.log(&format!("reviews: {} held before the model: {why}", row.id));
                return Ok(());
            }
        }
        let outcome = self.run(row, &diff, placed.as_ref()).await;
        if let Some(placed) = &placed {
            self.remove_checkout(placed).await;
        }
        outcome
    }

    async fn run(
        &self,
        row: &ReviewRecord,
        diff: &str,
        placed: Option<&Placed>,
    ) -> Result<(), Fail> {
        let agent = &self.deps.agent;
        let empty;
        let cwd = match placed {
            Some(placed) => Ok(placed.path.to_string_lossy().into_owned()),
            None => {
                empty = super::event_router::EmptyDir::new("fleet-review");
                empty
                    .as_ref()
                    .map(|dir| dir.path())
                    .map_err(|e| e.message().to_owned())
            }
        };
        let result = match cwd {
            Err(error) => Ended::error(error),
            Ok(cwd) => {
                let request = OneShotRequest {
                    label: Default::default(),
                    ask: None,
                    harness: agent.harness.clone(),
                    prompt: review_prompt(agent, row, diff, placed.is_some()),
                    cwd,
                    timeout_ms: REVIEW_TIMEOUT_MS,
                    agent: Some(agent.name.clone()),
                    chain: Some(row.id.clone()),
                    stack: None,
                };
                match (self.deps.run_observer)(request, placed.is_some()).await {
                    Ok(result) => Ended::of(result),
                    Err(CallError::Storage(error)) => return Err(Fail::Storage(error)),
                    Err(error) => Ended::error(error.message().to_string()),
                }
            }
        };
        self.settle(row, &result)
    }

    fn launch(self: &Rc<Self>, row: ReviewRecord) {
        let reviews = Rc::clone(self);
        let id = row.id.clone();
        let done = spawn_eager(async move {
            let ended = match reviews.review(&row).await {
                Ok(()) => Ok(()),
                Err(Fail::Storage(error)) => Err(error),
                Err(Fail::Other(message)) => match reviews.settle(&row, &Ended::error(message)) {
                    Ok(()) => Ok(()),
                    Err(Fail::Storage(error)) => Err(error),
                    Err(Fail::Other(message)) => {
                        reviews.log(&format!("reviews: {message}"));
                        Ok(())
                    }
                },
            };
            if let Err(error) = ended {
                reviews.stopped.set(true);
                (reviews.deps.on_fatal)(&error);
            }
            reviews.runs.borrow_mut().retain(|(run, _)| *run != row.id);
        });
        if !done.is_done() {
            self.runs.borrow_mut().push((id, done));
        }
    }

    async fn record(&self, now: i64) -> Result<HashMap<String, Option<String>>, Fail> {
        let limit = SEARCH_LIMIT.to_string();
        let owners: Vec<_> = self
            .deps
            .orgs
            .iter()
            .map(|org| format!("org:{org}"))
            .collect();
        let mut args = vec![
            "search",
            "prs",
            "user-review-requested:@me",
            "--state=open",
            "--json",
            "repository,number,url,title,isDraft,author",
            "--limit",
            &limit,
        ];
        args.extend(owners.iter().map(String::as_str));
        let text = self.gh(&args).await.map_err(Fail::Other)?;
        let found: Vec<Found> =
            serde_json::from_str(&text).map_err(|error| Fail::Other(error.to_string()))?;
        if found
            .iter()
            .any(|pr| pr.number < 1 || pr.repository.name_with_owner.is_empty())
        {
            return Err(Fail::Other("invalid pull request in search".to_string()));
        }
        let mut heads: HashMap<String, Option<String>> = HashMap::new();
        let eligible: Vec<_> = found
            .iter()
            .filter(|pr| {
                !pr.is_draft && super::gh::in_orgs(&self.deps.orgs, &pr.repository.name_with_owner)
            })
            .collect();
        for group in eligible.chunks(4) {
            if super::gh::paused() {
                for pr in group {
                    heads.insert(
                        format!("{}#{}", pr.repository.name_with_owner, pr.number),
                        None,
                    );
                }
                continue;
            }
            let checks = crate::exec::join_all(
                group
                    .iter()
                    .map(|pr| self.trusted_request(&pr.repository.name_with_owner, pr.number))
                    .collect(),
            )
            .await;
            for (pr, check) in group.iter().zip(checks) {
                let repo = &pr.repository.name_with_owner;
                let key = format!("{repo}#{}", pr.number);
                let inline_pulled = match &check {
                    Ok(check) if check.trust == RequestTrust::Trusted => {
                        if !check.pending {
                            continue;
                        }
                        self.said.borrow_mut().remove(&format!("requester:{key}"));
                        match (check.head.as_deref(), check.additions, check.deletions) {
                            (Some(head), Some(additions), Some(deletions)) if valid_oid(head) => {
                                Some(Pulled {
                                    head_ref_oid: head.to_string(),
                                    additions,
                                    deletions,
                                })
                            }
                            _ => None,
                        }
                    }
                    Ok(check) => {
                        heads.insert(key.clone(), None);
                        self.once(
                            &format!("requester:{key}"),
                            &Self::held_as(&key, check.trust),
                        );
                        continue;
                    }
                    Err(error) => {
                        heads.insert(key.clone(), None);
                        self.once(
                            &format!("requester:{key}"),
                            &format!("reviews: {key} requester not read: {error}"),
                        );
                        continue;
                    }
                };
                let pulled = match inline_pulled {
                    Some(pulled) => pulled,
                    None if super::gh::paused() => {
                        heads.insert(key, None);
                        continue;
                    }
                    None => match self.view(repo, pr.number).await {
                        Ok(pulled) => pulled,
                        Err(error) => {
                            heads.insert(key.clone(), None);
                            self.once(
                                &format!("view:{key}"),
                                &format!("reviews: {key} not read: {error}"),
                            );
                            continue;
                        }
                    },
                };
                self.said.borrow_mut().remove(&format!("view:{key}"));
                heads.insert(key, Some(pulled.head_ref_oid.clone()));
                let login = &pr.author.login;
                let lines = i64::try_from(pulled.additions + pulled.deletions).unwrap_or(i64::MAX);
                let skip = if pr.author.is_bot == Some(true)
                    || pr.author.kind.as_deref() == Some("Bot")
                    || login.ends_with("[bot]")
                {
                    Some(format!("bot author {login}"))
                } else if lines > MAX_LINES {
                    Some(format!("{lines} changed lines, over {MAX_LINES}"))
                } else {
                    None
                };
                let id = review_id(repo, pr.number, &pulled.head_ref_oid);
                let created = self.storage().record_review(&NewReview {
                    id: id.clone(),
                    repo: repo.clone(),
                    number: pr.number,
                    head: pulled.head_ref_oid.clone(),
                    url: pr.url.clone(),
                    title: pr.title.clone(),
                    author: Some(login.clone()),
                    state: if skip.is_none() {
                        ReviewState::Waiting
                    } else {
                        ReviewState::Skipped
                    },
                    note: skip.clone(),
                    seen_at: self.iso(now),
                    ended_at: skip.as_ref().map(|_| self.iso(now)),
                })?;
                if created {
                    self.log(&format!(
                        "reviews: {id} {}",
                        match &skip {
                            None => "waits".to_string(),
                            Some(skip) => format!("skipped: {skip}"),
                        }
                    ));
                }
            }
        }
        Ok(heads)
    }

    async fn poll_once(self: &Rc<Self>) -> Result<(), StorageError> {
        // `gh search` goes through REST, and all that follows it through GraphQL.
        if super::gh::paused() || super::gh::paused_on(super::gh::Api::Rest) {
            return Ok(());
        }
        let now = (self.now)();
        let heads = match self.record(now).await {
            Ok(heads) => {
                self.said.borrow_mut().remove("search");
                heads
            }
            Err(Fail::Storage(error)) => return Err(error),
            Err(Fail::Other(error)) => {
                self.once("search", &format!("reviews: poll failed: {error}"));
                return Ok(());
            }
        };
        let mut waiting = self.storage().reviews_in_orgs(
            &[ReviewState::Waiting],
            SEARCH_LIMIT * 2,
            &self.deps.orgs,
        )?;
        waiting.sort_by(|a, b| a.seen_at.cmp(&b.seen_at));
        let settle = self
            .deps
            .settle_ms
            .map_or(SETTLE_MS, |ms| i64::try_from(ms).unwrap_or(i64::MAX));
        let mut due: Vec<ReviewRecord> = Vec::new();
        for row in waiting {
            let Some(head) = heads.get(&format!("{}#{}", row.repo, row.number)) else {
                if row.note.as_deref() != Some(GONE) {
                    self.storage().set_review(
                        &row.id,
                        &ReviewPatch {
                            note: Some(Some(GONE.to_string())),
                            ..ReviewPatch::default()
                        },
                    )?;
                }
                continue;
            };
            let Some(head) = head else { continue };
            if *head != row.head {
                self.drop_review(&row, &format!("superseded by {}", &head[..8]))?;
                continue;
            }
            if row.note.as_deref() == Some(GONE) {
                self.storage().set_review(
                    &row.id,
                    &ReviewPatch {
                        note: Some(None),
                        ..ReviewPatch::default()
                    },
                )?;
            }
            if parse_ms(&row.seen_at).is_some_and(|seen| seen <= now - settle) {
                due.push(row);
            }
        }
        if self.storage().paused()? || super::gh::paused() || due.is_empty() {
            return Ok(());
        }
        let started = self
            .storage()
            .review_launches_since(&self.iso(now - DAY_MS))?;
        let size = i64::try_from(self.runs.borrow().len()).unwrap_or(i64::MAX);
        let room = (CONCURRENT - size).min(DAILY - started);
        if started >= DAILY {
            self.once(
                "cap",
                &format!("reviews: {DAILY} review runs in 24 h: {} wait", due.len()),
            );
            return Ok(());
        }
        self.said.borrow_mut().remove("cap");
        let room = usize::try_from(room.max(0)).unwrap_or(0);
        for row in due.into_iter().take(room) {
            if self.stopped.get() || super::gh::paused() {
                return Ok(());
            }
            if !self.running(&row.id) {
                self.launch(row);
            }
        }
        Ok(())
    }

    pub async fn poll(self: &Rc<Self>) {
        let existing = self.inflight.borrow().clone();
        let done = match existing {
            Some(done) => done,
            None => {
                let reviews = Rc::clone(self);
                let done = spawn_eager(async move {
                    if let Err(error) = reviews.poll_once().await {
                        reviews.stopped.set(true);
                        (reviews.deps.on_fatal)(&error);
                    }
                    *reviews.inflight.borrow_mut() = None;
                });
                if !done.is_done() {
                    *self.inflight.borrow_mut() = Some(done.clone());
                }
                done
            }
        };
        done.wait().await;
    }

    pub fn start(self: &Rc<Self>) -> Result<(), StorageError> {
        for row in self
            .storage()
            .reviews_in(&[ReviewState::Running], SEARCH_LIMIT * 2)?
        {
            self.storage().set_review(
                &row.id,
                &ReviewPatch {
                    state: Some(ReviewState::Waiting),
                    note: Some(Some("the daemon stopped during the review".to_string())),
                    ..ReviewPatch::default()
                },
            )?;
        }
        let reviews = Rc::clone(self);
        let mut task: Pin<Box<dyn Future<Output = ()>>> = Box::pin(async move {
            loop {
                reviews.poll().await;
                if reviews.stopped.get() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(
                    reviews.deps.poll_ms.unwrap_or(POLL_MS),
                ))
                .await;
            }
        });
        // TS `loop()` calls `run()` at once: the first poll starts before
        // `start` returns.
        let mut context = Context::from_waker(Waker::noop());
        if task.as_mut().poll(&mut context).is_pending() {
            *self.timer.borrow_mut() = Some(tokio::task::spawn_local(named_loop("reviews", task)));
        }
        Ok(())
    }

    pub async fn stop(&self) {
        self.stopped.set(true);
        if let Some(handle) = self.timer.borrow_mut().take() {
            handle.abort();
        }
        let inflight = self.inflight.borrow().clone();
        if let Some(done) = inflight {
            done.wait().await;
        }
        let runs: Vec<Done> = self
            .runs
            .borrow()
            .iter()
            .map(|(_, done)| done.clone())
            .collect();
        for done in runs {
            done.wait().await;
        }
    }
}

fn write_report(path: &Path, text: &str) -> std::io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(text.as_bytes())
}
