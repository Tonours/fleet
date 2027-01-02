//! What GitHub and git say of an order's change, read in one pass. The change
//! itself is read from the local repository by commit, so no page is cut short.

use super::Orders;
use super::limits::not_kept;
use super::rest::Rest;
use crate::daemon::gh::{self, Api, Limit};
use crate::daemon::threads::env_with_gh;
use crate::exec::{ExecError, ExecOptions, exec_file};
use crate::harness::run::{
    READ_COMMAND_BYTES, ReadCommandOptions, read_command, read_command_up_to,
};
use crate::json::sha256_hex;
use crate::storage::db::Order;
use crate::time::{now_ms, parse_ms};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::LazyLock;

const TIMEOUT_MS: u64 = 30_000;
pub(super) const PAGE: u64 = 100;
/// A page of REST holds each entry whole, a hundred times what is read of it.
const ANSWER_BYTES: usize = 16 * 1024 * 1024;
/// How much of an error of GitHub an order repeats.
const SAID_CHARS: usize = 300;
const SHOWN: usize = 5;
const BATCH_CHECK: &str = "--batch-check=%(objectname) %(objecttype)";

const READ: &str = "query($owner:String!,$name:String!,$branch:String!,$others:Boolean!){repository(owner:$owner,name:$name){others:pullRequests(states:OPEN,first:50,orderBy:{field:UPDATED_AT,direction:DESC}) @include(if:$others){totalCount nodes{number title url headRefName baseRefName isCrossRepository files(first:100){totalCount nodes{path}}}} defaultBranchRef{name rules(first:100){totalCount nodes{type parameters{... on RequiredStatusChecksParameters{requiredStatusChecks{context integrationId}}}}} branchProtectionRule{requiredStatusChecks{context app{databaseId}}} refUpdateRule{requiredStatusCheckContexts}} pullRequests(headRefName:$branch,first:100,orderBy:{field:CREATED_AT,direction:DESC}){totalCount nodes{number url state isDraft mergeable isCrossRepository createdAt headRefName headRefOid baseRefName mergeCommit{oid} baseRef{target{oid} rules(first:100){totalCount nodes{type parameters{... on RequiredStatusChecksParameters{requiredStatusChecks{context integrationId}}}}} branchProtectionRule{requiredStatusChecks{context app{databaseId}}} refUpdateRule{requiredStatusCheckContexts}} commits(last:1){nodes{commit{oid statusCheckRollup{contexts(first:100){totalCount pageInfo{endCursor} nodes{... on CheckRun{name status conclusion checkSuite{databaseId app{databaseId}}} ... on StatusContext{context state}}}}}}}}}}}";
/// The checks of one PR past the first page.
const MORE: &str = "query($owner:String!,$name:String!,$number:Int!,$after:String!){repository(owner:$owner,name:$name){pullRequest(number:$number){commits(last:1){nodes{commit{oid statusCheckRollup{contexts(first:100,after:$after){totalCount pageInfo{endCursor} nodes{... on CheckRun{name status conclusion checkSuite{databaseId app{databaseId}}} ... on StatusContext{context state}}}}}}}}}}";
/// How many times the last facts of REST are read until two reads agree.
const CONFIRMS: usize = 3;
/// A PR with more pages of checks than this has none that is read.
pub(super) const MORE_PAGES: usize = 9;
/// What reports on a commit, asked only when its base requires no check, or when one
/// that it requires is absent and no listed one that runs can give it.
const SUITES: &str = "query($owner:String!,$name:String!,$head:GitObjectID!){repository(owner:$owner,name:$name){object(oid:$head){... on Commit{checkSuites(first:100){totalCount nodes{databaseId status conclusion app{databaseId} workflowRun{runNumber event workflow{databaseId name}}}}}}}}";
/// How long the checks that no rule asks for have to stay the same before Fleet
/// takes them for all there is.
const QUIET_MS: i64 = 60_000;
/// How long a commit is too young for that: a CI can take a moment to report.
const YOUNG_MS: i64 = 180_000;
/// How long before the owner is told that nothing reports on it.
const SILENT_MS: i64 = 600_000;
/// How long an order waits for required checks before its owner is told.
const LONG_WAIT_MS: i64 = 2 * 3_600_000;

/// Where a required check stands on the head commit. Only `Passed` is a pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckState {
    Passed,
    Running,
    Failed,
    /// Skipped or neutral: GitHub lets it through, and it proves nothing.
    Skipped,
    Missing,
    /// The commit has more checks than one read holds.
    Unread,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub name: String,
    /// The GitHub App it must come from, when the rule names one.
    pub app: Option<i64>,
    pub state: CheckState,
}

/// What became of the checks that nothing requires. It holds nothing back: it is
/// read by who merges.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Optional {
    /// The first names of those that failed. Two apps can use one name.
    pub failed: Vec<String>,
    /// How many more failed.
    pub more: usize,
    /// Whether some still run, one that failed and runs again included.
    pub running: bool,
    /// Whether every run was read, and every rule that says which are required.
    pub whole: bool,
}

impl Optional {
    /// What `next` adds of them to what the owner does: nothing when all passed.
    pub fn told(&self) -> String {
        let mut told = String::new();
        if !self.failed.is_empty() {
            told.push_str("; look first at its optional checks that failed: ");
            told.push_str(&self.failed.join(", "));
        }
        if self.more > 0 {
            told.push_str(&format!(" and {} more", self.more));
        }
        if self.running {
            told.push_str(if self.failed.is_empty() {
                "; its optional checks still run"
            } else {
                "; others still run"
            });
        }
        if !self.whole {
            told.push_str("; its optional checks could not all be read");
        }
        told
    }
}

/// Among what a change weakens, says that Fleet could not look for all of it.
pub const UNREAD_MARKS: &str = "marks not looked for: its diff cannot be read";
/// Ends the name of a file that tells a CI what to run.
pub const CI: &str = " (CI)";

/// Older snapshots predate diff readings. Keep that distinction when a
/// cached pull is written back as a new fact for the same head.
fn unread_marks() -> Vec<String> {
    vec![UNREAD_MARKS.to_owned()]
}

/// What Fleet knows of the checks of a head whose base requires none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unruled {
    /// When this head was first read, in milliseconds.
    pub head: i64,
    /// Since when its checks are the ones read now.
    pub since: i64,
    /// Whether one still runs, or all ended too early to be sure that no other comes.
    pub waits: bool,
}

/// The required checks that GitHub can still give on the head commit, whatever became
/// of the others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Awaited {
    /// What still runs there, when a required check has no run of its own yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<String>,
    /// The absent or unread checks that nothing left there can give.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lost: Vec<Check>,
    /// When Fleet first saw this head wait, in milliseconds. GitHub dates a run from
    /// its first try, which a new one can follow days later.
    pub since: i64,
    /// Whether it is time that the owner knows.
    pub late: bool,
}

/// One open pull request coming from an order's branches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenPull {
    pub number: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

/// The PR of an order, bound to the commits it was read at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pull {
    pub number: i64,
    pub url: String,
    /// As GitHub writes it: `OPEN`, `CLOSED` or `MERGED`.
    pub state: String,
    pub draft: bool,
    /// How many open PRs the order's branches have.
    pub open: usize,
    /// Each of them with its branch, the one that carries the order first, when
    /// there are several. An earlier Fleet kept their number alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub several: Vec<String>,
    /// Structured list of open PRs when there are several.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub open_pulls: Vec<OpenPull>,
    pub base: String,
    pub head: String,
    /// What the base branch asks for, or whatever reported when it asks for nothing.
    pub checks: Vec<Check>,
    /// Set when the base branch asks for nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unruled: Option<Unruled>,
    /// The checks that the base does not ask for, once the owner can merge or merged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub optional: Option<Optional>,
    /// Whether the base has commits the head lacks.
    pub behind: bool,
    /// The commit of the base the change starts from. Empty in a PR read before
    /// Fleet kept it: an open order is read again before anything uses it.
    #[serde(default)]
    pub fork: String,
    /// The digest of each file before and after: equal only for the same change
    /// on the same files.
    pub change: String,
    /// The first path that asks for more than the order's tier.
    pub raised: Option<String>,
    /// The first path that asks for a Threat review of each version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opened: Option<String>,
    /// Where the change removes a test or keeps one from running. It proves
    /// nothing wrong: it is what the reviewer and the owner look at first.
    #[serde(default = "unread_marks")]
    pub weakened: Vec<String>,
    /// Set while a required check runs, or is absent and can still come.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub awaited: Option<Awaited>,
    /// The tip of the base that GitHub says cannot be merged into the head.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflicts: Option<String>,
    /// The tip of the base that an open PR was read against. An order does not keep it.
    #[serde(skip)]
    pub tip: String,
}

impl Pull {
    /// Whether `now`, as GitHub tells it, is this PR at the same place. Its checks can
    /// have moved.
    fn is(&self, now: &Self) -> bool {
        let of = |pull: &Self| {
            let bare = pull.unruled.is_some();
            (
                pull.number,
                pull.draft,
                pull.open,
                pull.several.clone(),
                bare,
            )
        };
        // Where the change starts, and whether it is behind, were told of that tip alone.
        let at = |pull: &Self| [&pull.state, &pull.base, &pull.head, &pull.tip].map(String::clone);
        of(self) == of(now) && at(self) == at(now)
    }

    /// This PR with the checks that `now` has, and what can still come of them.
    fn with(self, now: Self) -> Self {
        Self {
            unruled: now.unruled,
            awaited: now.awaited,
            conflicts: now.conflicts,
            checks: now.checks,
            optional: now.optional,
            ..self
        }
    }

    /// As its order keeps it. Where the owner `merges`, or merged, its optional
    /// checks are told as unread until a look gives them. Anywhere else they go:
    /// a read that differs by them alone would drop a wake that is on its way. When
    /// the base requires no check, none is optional: each one counts.
    pub fn kept(self, merges: bool) -> Self {
        let told = merges && self.unruled.is_none();
        Self {
            optional: told.then(|| self.optional.unwrap_or_default()),
            ..self
        }
    }
}

/// Why GitHub did not say how a PR stands.
#[derive(Debug)]
pub struct Unread {
    pub why: String,
    /// Set when time alone mends it: GitHub limits the calls.
    pub wait: Option<Limit>,
    /// Whether it is an answer, which no other read would change.
    pub sure: bool,
    /// The commit of the open PR, when that much was read.
    pub head: Option<String>,
    /// Why no submission can be of the PR that speaks, when it was read and is not open.
    /// The other API is still asked: a merge ends the order.
    pub closed: Option<String>,
    /// Whether the PR that speaks is merged, when that merge was not read whole.
    pub merged: bool,
}

impl From<String> for Unread {
    fn from(why: String) -> Self {
        Self {
            why,
            wait: None,
            sure: false,
            head: None,
            closed: None,
            merged: false,
        }
    }
}

impl From<&str> for Unread {
    fn from(why: &str) -> Self {
        why.to_string().into()
    }
}

impl Unread {
    /// What another try can bring, at a time that nobody gave.
    pub fn later(why: String) -> Self {
        Self {
            wait: Some(Limit::default()),
            ..why.into()
        }
    }

    /// What GitHub said for good.
    pub fn sure(why: String) -> Self {
        Self {
            sure: true,
            ..why.into()
        }
    }

    /// Whether no other try would change it: an answer, or a login that GitHub denies.
    fn stands(&self) -> bool {
        self.wait.is_none() && (self.sure || gh::denied(&self.why))
    }

    /// What GitHub said, without the command that asked.
    pub(super) fn said(&self) -> String {
        let said = self
            .why
            .split_once('\n')
            .map_or(&*self.why, |(_, said)| said);
        let words: Vec<&str> = said.split_whitespace().collect();
        words.join(" ").chars().take(SAID_CHARS).collect()
    }

    /// A fact that REST did not give: GraphQL can, once its limit ends. What GitHub
    /// denies to this login stays refused.
    pub(super) fn or_later(self) -> Self {
        if self.wait.is_some() || self.stands() {
            return self;
        }
        Self {
            wait: Some(Limit::default()),
            ..self
        }
    }

    /// GitHub wants no call at all for now.
    fn alone(self) -> Self {
        if let Some(why) = self.closed {
            return Self::sure(why);
        }
        Self {
            why: format!("GitHub limits the calls of this account ({})", self.said()),
            ..self
        }
    }

    /// Neither API said it: `self` for the limit of GraphQL, `rest` for what REST
    /// lacked. What REST refuses for good is refused.
    fn and(self, rest: Self) -> Self {
        let Some((graph, other)) = self.wait.zip(rest.wait) else {
            return rest;
        };
        if let Some(why) = self.closed.clone().filter(|_| rest.head.is_none()) {
            return Self::sure(why);
        }
        let (limit, lack) = (self.said(), rest.said());
        let merged = self.merged || rest.merged;
        Self {
            why: if merged {
                format!(
                    "the PR is merged, and GitHub does not say all of its merge yet (GraphQL: {limit}; REST: {lack})"
                )
            } else {
                format!(
                    "GitHub limits the calls to its GraphQL API ({limit}), and its REST API does not say all that is needed ({lack})"
                )
            },
            wait: Some(graph.or(other)),
            sure: false,
            // The last one read.
            head: rest.head.or(self.head),
            closed: None,
            merged,
        }
    }
}

/// What GitHub says of the PRs of an order.
struct Told {
    found: Option<Read>,
    /// Its default branch, which an order with no PR starts from, when it was read.
    base: Option<Value>,
    /// Whether REST said it, whose calls each tell of their own moment.
    rest: bool,
}

/// What `graph` says, or what `rest` does while GitHub limits GraphQL alone.
async fn either<T>(
    graph: Result<T, Unread>,
    rest: impl Future<Output = Result<T, Unread>>,
) -> Result<T, Unread> {
    match graph {
        Err(limited) if limited.wait.is_some_and(|wait| wait.secondary) => Err(limited.alone()),
        Err(limited) if limited.wait.is_some() => {
            rest.await.map_err(|rest| limited.and(rest.or_later()))
        }
        told => told,
    }
}

/// Why the rest of a PR is not read, with what is known of it all the same.
fn known_pr(pr: &Value, unread: Unread) -> Unread {
    // A merge ends the order once it is read whole. Until then another try can.
    if pr["state"] == "MERGED" {
        return Unread {
            merged: true,
            ..unread.or_later()
        };
    }
    if unread.wait.is_none() {
        return unread;
    }
    if pr["state"] == "OPEN" {
        let head = pr["headRefOid"].as_str().map(str::to_string);
        return Unread { head, ..unread };
    }
    let state = pr["state"].as_str().unwrap_or_default().to_lowercase();
    let number = &pr["number"];
    let closed = format!(
        "PR #{number} is {state}, open the draft PR of this branch first ({})",
        unread.said()
    );
    Unread {
        closed: Some(closed),
        ..unread
    }
}

/// The same once no other API is left to ask. A try that comes later would find no more
/// of a PR that is not open that a submission can be of.
fn seen_pr(pr: &Value, unread: Unread) -> Unread {
    let known = known_pr(pr, unread);
    match known.closed {
        Some(why) => Unread::sure(why),
        None => known,
    }
}

/// One entry of the answer, before git is asked.
struct Read {
    pull: Pull,
    /// Its head commit, with its checks.
    commit: Value,
    /// The tip of the base, or the commit a merge landed on.
    onto: Onto,
    /// Whether GitHub still works out if the base conflicts.
    unsure: bool,
    /// Whether a check still runs, when the base requires none.
    running: bool,
    /// What can still give required checks, when something can.
    left: Option<Left>,
}

/// The names of what still runs, and the required checks that none of it can give.
type Left = (Vec<String>, Vec<Check>);

impl Read {
    /// Reads what reported on the commit beside the required checks, or may still give one,
    /// from its `suites` when they were asked.
    fn count(&mut self, suites: Option<&Vec<Value>>) -> Result<(), String> {
        if self.pull.unruled.is_some() {
            self.running = count_all(&mut self.pull, &self.commit, suites)?;
        } else {
            self.left = left(&self.pull, &self.commit, suites);
        }
        Ok(())
    }

    /// Dates what the PR waits for from the one of `order` as last read.
    fn dated(mut self, order: &Order) -> Self {
        let (seen, now) = (super::seen(order), now_ms());
        let pull = &mut self.pull;
        if self.unsure {
            // What GitHub said holds for these two commits alone.
            let same = seen.as_ref().filter(|seen| seen.head == pull.head);
            let known = same.and_then(|seen| seen.conflicts.clone());
            pull.conflicts = known.filter(|known| *known == pull.tip);
        }
        let left = self.left.take();
        pull.awaited = left.map(|left| awaited(seen.as_ref(), pull, left, now));
        if pull.unruled.is_some() {
            pull.unruled = Some(unruled(seen, pull, self.running, now));
        }
        self
    }
}

enum Onto {
    Tip(String),
    Merge(String),
}

fn text(value: &Value) -> Result<String, String> {
    let text = value.as_str().map(str::to_string);
    text.ok_or_else(|| "GitHub's answer lacks a field".to_string())
}

/// Every node of a connection of one page, else none.
fn whole(connection: &Value) -> Option<&Vec<Value>> {
    let nodes = connection["nodes"].as_array()?;
    (connection["totalCount"].as_u64()? == nodes.len() as u64).then_some(nodes)
}

/// The checks the base's rules and its classic protection ask for. GitHub shows
/// that protection to an administrator alone. It tells anyone else who may write
/// the names, without the app that each check must come from.
fn required(base: &Value) -> Result<Vec<(String, Option<i64>)>, String> {
    let rules =
        whole(&base["rules"]).ok_or_else(|| format!("its base has more than {PAGE} rules"))?;
    let of_rules = rules
        .iter()
        .filter_map(|rule| rule["parameters"]["requiredStatusChecks"].as_array())
        .flatten()
        .map(|check| (&check["context"], check["integrationId"].as_i64()));
    let of_protection = base["branchProtectionRule"]["requiredStatusChecks"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|check| (&check["context"], check["app"]["databaseId"].as_i64()));
    let mut asked = Vec::new();
    for (name, app) in of_rules.chain(of_protection) {
        let check = (text(name)?, app);
        if !asked.contains(&check) {
            asked.push(check);
        }
    }
    if base["branchProtectionRule"].is_null() {
        let names = base["refUpdateRule"]["requiredStatusCheckContexts"].as_array();
        for name in names.into_iter().flatten() {
            let name = text(name)?;
            if !asked.iter().any(|(known, _)| *known == name) {
                asked.push((name, None));
            }
        }
    }
    Ok(asked)
}

/// Where a run, a status or a suite stands.
fn ended(run: &Value) -> CheckState {
    match run["conclusion"].as_str().or(run["state"].as_str()) {
        Some("SUCCESS") => CheckState::Passed,
        Some("SKIPPED" | "NEUTRAL") => CheckState::Skipped,
        None | Some("PENDING" | "EXPECTED") => CheckState::Running,
        Some(_) => CheckState::Failed,
    }
}

/// Whether a run is of the check `name`, from `app` when the rule names one.
fn answers(run: &Value, name: &str, app: Option<i64>) -> bool {
    let from = run["checkSuite"]["app"]["databaseId"].as_i64();
    (run["name"] == name || run["context"] == name) && (app.is_none() || from == app)
}

/// Two jobs can share a name: the worst one speaks for it.
fn state_of(name: &str, app: Option<i64>, runs: &[Value]) -> CheckState {
    let same = runs.iter().filter(|run| answers(run, name, app));
    let found: Vec<CheckState> = same.map(ended).collect();
    [
        CheckState::Failed,
        CheckState::Running,
        CheckState::Skipped,
        CheckState::Passed,
    ]
    .into_iter()
    .find(|state| found.contains(state))
    .unwrap_or(CheckState::Missing)
}

/// The runs and statuses of a commit, none when there are more than were read.
fn runs(commit: &Value) -> Option<&[Value]> {
    let rollup = &commit["statusCheckRollup"];
    if rollup.is_null() {
        return Some(&[]);
    }
    whole(&rollup["contexts"]).map(Vec::as_slice)
}

/// Where each check of `asked` stands on a commit. On a list cut short only a failure
/// is known: no run left out can undo it.
fn checks(asked: Vec<(String, Option<i64>)>, commit: &Value) -> Vec<Check> {
    let whole = runs(commit);
    let listed = commit["statusCheckRollup"]["contexts"]["nodes"].as_array();
    let listed = whole.or(listed.map(Vec::as_slice)).unwrap_or_default();
    asked
        .into_iter()
        .map(|(name, app)| Check {
            state: match state_of(&name, app, listed) {
                CheckState::Failed => CheckState::Failed,
                state if whole.is_some() => state,
                _ => CheckState::Unread,
            },
            name,
            app,
        })
        .collect()
}

/// The run of a workflow behind a suite: the workflow, its event and its number.
fn turn(suite: &Value) -> Option<(i64, &str, i64)> {
    let run = &suite["workflowRun"];
    let workflow = run["workflow"]["databaseId"].as_i64()?;
    Some((workflow, run["event"].as_str()?, run["runNumber"].as_i64()?))
}

/// All that reported on a commit, each once by name and app, and whether one still
/// runs. The worst speaks for a name.
///
/// A job is left out once a newer run of its workflow did it again, for the same
/// change: a new title for the PR, or a cancelled run, whose verdict job is red. Two
/// runs started by hand can have other inputs: only a cancelled one is left out.
fn every(runs: &[Value], suites: &[Value]) -> Result<(Vec<Check>, bool), String> {
    let of: HashMap<i64, &Value> = suites
        .iter()
        .filter_map(|suite| Some((suite["databaseId"].as_i64()?, suite)))
        .collect();
    let suite_of = |run: &Value| {
        let id = run["checkSuite"]["databaseId"].as_i64()?;
        of.get(&id).copied()
    };
    // The last run that did a job, by name, and that did any.
    let mut last: HashMap<(i64, &str, Option<&str>), i64> = HashMap::new();
    for run in runs.iter().filter(|run| ended(run) != CheckState::Skipped) {
        if let Some((workflow, event, number)) = suite_of(run).and_then(turn) {
            for job in [None, run["name"].as_str()] {
                let known = last.entry((workflow, event, job)).or_insert(number);
                *known = number.max(*known);
            }
        }
    }
    let replaced = |suite: &Value, job: Option<&str>| {
        turn(suite).is_some_and(|(workflow, event, number)| {
            let last = last.get(&(workflow, event, job));
            let again = ["pull_request", "pull_request_target", "push"].contains(&event);
            (again || suite["conclusion"] == "CANCELLED") && last.is_some_and(|last| *last > number)
        })
    };
    let mut all: BTreeMap<(String, Option<i64>), CheckState> = BTreeMap::new();
    let mut add = |name: &Value, app: &Value, state: CheckState| -> Result<(), String> {
        let rank = |state: CheckState| match state {
            CheckState::Failed => 0,
            CheckState::Running => 1,
            CheckState::Passed => 2,
            _ => 3,
        };
        let known = all.entry((text(name)?, app["databaseId"].as_i64()));
        let known = known.or_insert(state);
        if rank(state) < rank(*known) {
            *known = state;
        }
        Ok(())
    };
    let mut running = false;
    for run in runs {
        let name = if run["name"].is_null() {
            &run["context"]
        } else {
            &run["name"]
        };
        if !suite_of(run).is_some_and(|suite| replaced(suite, name.as_str())) {
            running |= ended(run) == CheckState::Running;
            add(name, &run["checkSuite"]["app"], ended(run))?;
        }
    }
    // A job that needs another is listed in its turn, and a workflow that cannot
    // start lists none: its run then says what no job does.
    for suite in suites.iter().filter(|suite| turn(suite).is_some()) {
        let state = if suite["status"] == "COMPLETED" {
            ended(suite)
        } else {
            CheckState::Running
        };
        // A run can have done, or still list, a job that the newer one skipped.
        let counts = match state {
            CheckState::Running => true,
            CheckState::Failed => suite["conclusion"] != "CANCELLED" || !replaced(suite, None),
            _ => false,
        };
        let said = |run: &Value| {
            run["checkSuite"]["databaseId"] == suite["databaseId"] && ended(run) == state
        };
        running |= state == CheckState::Running;
        if counts && !runs.iter().any(said) {
            add(
                &suite["workflowRun"]["workflow"]["name"],
                &suite["app"],
                state,
            )?;
        }
    }
    let all = all.into_iter();
    let checks = all.map(|((name, app), state)| Check { name, app, state });
    Ok((checks.collect(), running))
}

/// What became of the checks of a commit beside the ones that are `asked`. Its suites
/// are not read for them: a job that ran twice counts by its worst run.
fn others(asked: &[(String, Option<i64>)], commit: &Value) -> Optional {
    let read = commit["statusCheckRollup"]["contexts"]["nodes"].as_array();
    let beside = |run: &&Value| !asked.iter().any(|(name, app)| answers(run, name, *app));
    let beside: Vec<Value> = read.into_iter().flatten().filter(beside).cloned().collect();
    let Ok((all, running)) = every(&beside, &[]) else {
        return Optional::default();
    };
    let failed = all
        .into_iter()
        .filter(|one| one.state == CheckState::Failed);
    let mut failed: Vec<String> = failed.map(|one| one.name).collect();
    let more = failed.len().saturating_sub(SHOWN);
    failed.truncate(SHOWN);
    Optional {
        failed,
        more,
        running,
        whole: runs(commit).is_some(),
    }
}

/// Counts whatever reported on the head of a PR whose base requires no check, and says
/// whether one still runs.
fn count_all(pull: &mut Pull, commit: &Value, suites: Option<&Vec<Value>>) -> Result<bool, String> {
    let (Some(runs), Some(suites)) = (runs(commit), suites) else {
        return Err("not all the checks of its last commit were read".into());
    };
    let running;
    (pull.checks, running) = every(runs, suites)?;
    Ok(running)
}

/// The PRs of the branches of an order, as they are read.
#[derive(Default)]
struct Lists {
    now: Vec<Value>,
    earlier: Vec<Value>,
    unread: Option<Unread>,
}

impl Lists {
    /// Adds the PRs of one branch. False once a limit makes the other reads vain. It does not
    /// hide what GitHub refused of another branch, which waiting does not mend.
    fn add(&mut self, order: &Order, branch: &String, prs: Result<Vec<Value>, Unread>) -> bool {
        match prs {
            Ok(prs) if order.branch.as_ref() == Some(branch) => self.now = prs,
            Ok(prs) => self.earlier.extend(prs),
            Err(why) => {
                let limited = why.wait.is_some();
                if !self.unread.as_ref().is_some_and(Unread::stands) {
                    self.unread = Some(why);
                }
                return !limited;
            }
        }
        true
    }

    /// The open PRs, by number.
    fn open(&self) -> BTreeSet<Option<i64>> {
        let all = self.now.iter().chain(&self.earlier);
        let open = all.filter(|pr| pr["state"] == "OPEN");
        open.map(|pr| pr["number"].as_i64()).collect()
    }

    /// Gives the PR of this `number` what its list leaves out.
    fn fill(&mut self, number: &Value, base: Value, commit: Value) {
        let mut all = self.now.iter_mut().chain(&mut self.earlier);
        if let Some(pr) = all.find(|pr| pr["number"] == *number) {
            pr["baseRef"] = base;
            pr["commits"] = serde_json::json!({ "nodes": [{ "commit": commit }] });
        }
    }

    fn read(&mut self) -> Result<Option<Read>, Unread> {
        let found = read(&self.now, &self.earlier)?;
        // A merge is final, whatever another branch would have said.
        let merged = found.as_ref();
        let merged = merged.is_some_and(|found| found.pull.state == "MERGED");
        match self.unread.take() {
            Some(why) if !merged => Err(why),
            _ => Ok(found),
        }
    }
}

/// Whether the checks of `pull` can still change, against the PR as last read.
fn unruled(seen: Option<Pull>, pull: &Pull, running: bool, now: i64) -> Unruled {
    let seen = seen.filter(|seen| seen.head == pull.head);
    let same = seen.as_ref().is_some_and(|seen| seen.checks == pull.checks);
    let known = seen.and_then(|seen| seen.unruled);
    // A clock that was set back holds nothing for ever.
    let head = known.as_ref().map_or(now, |known| known.head.min(now));
    let since = known.filter(|_| same);
    let since = since.map_or(now, |known| known.since.min(now));
    let any = |state| pull.checks.iter().any(|check| check.state == state);
    let young = if any(CheckState::Passed) {
        YOUNG_MS
    } else {
        SILENT_MS
    };
    let early = !any(CheckState::Failed) && (now - since < QUIET_MS || now - head < young);
    Unruled {
        head,
        since,
        waits: running || (pull.state == "OPEN" && early),
    }
}

/// Whether what comes from `app` can still give this check. GitHub does not always tell
/// the app of a run, nor the one a rule asks for: only two known ones that differ rule
/// it out.
fn can_give(app: &Value, check: &Check) -> bool {
    let from = app["databaseId"].as_i64();
    from.is_none() || check.app.is_none() || from == check.app
}

/// The names in `runs` that have not ended, each once, the first ones alone. Those of
/// required checks go before the others.
fn unended<'a>(runs: impl Iterator<Item = &'a Value>, required: &[&str]) -> Vec<String> {
    let names = runs.filter_map(Value::as_str);
    let names: BTreeSet<(bool, &str)> = names
        .map(|name| (!required.contains(&name), name))
        .collect();
    let names: Vec<&str> = names.into_iter().map(|(_, name)| name).collect();
    let more = names.len().saturating_sub(SHOWN);
    let mut names: Vec<String> = names.into_iter().take(SHOWN).map(String::from).collect();
    if more > 0 {
        names.push(format!("{more} more"));
    }
    names
}

/// The listed runs that go on and can give a required check of `pull` that is absent or
/// unread, then the ones of these that none of them can give.
fn listed<'a>(pull: &Pull, commit: &'a Value) -> (Vec<&'a Value>, Vec<Check>) {
    let absent = |check: &&Check| matches!(check.state, CheckState::Missing | CheckState::Unread);
    let mut lost: Vec<Check> = pull.checks.iter().filter(absent).cloned().collect();
    // A list cut short still names some that run.
    let runs = commit["statusCheckRollup"]["contexts"]["nodes"].as_array();
    let runs = runs
        .into_iter()
        .flatten()
        .filter(|run| ended(run) == CheckState::Running && gives(&run["checkSuite"]["app"], &lost));
    let runs: Vec<&Value> = runs.collect();
    lost.retain(|check| {
        let mut apps = runs.iter().map(|run| &run["checkSuite"]["app"]);
        !apps.any(|app| can_give(app, check))
    });
    (runs, lost)
}

fn gives(app: &Value, lost: &[Check]) -> bool {
    lost.iter().any(|check| can_give(app, check))
}

/// Whether the suites of a commit say more of its checks: each one counts when the base
/// requires none, and a job that needs another is listed in its turn, when only its
/// workflow runs.
fn asks_suites(pull: &Pull, commit: &Value) -> bool {
    let missing = |check: &Check| check.state == CheckState::Missing;
    pull.unruled.is_some() || (pull.state == "OPEN" && listed(pull, commit).1.iter().any(missing))
}

/// What can still give required checks of `pull`. None when nothing is left to wait for.
/// Without `suites`, a check that no listed run can give is missing.
fn left(pull: &Pull, commit: &Value, suites: Option<&Vec<Value>>) -> Option<Left> {
    if pull.state != "OPEN" {
        return None;
    }
    let (listed, mut lost) = listed(pull, commit);
    // An app that runs nothing here leaves its suite open for ever.
    let suites = suites.into_iter().flatten().filter(|suite| {
        turn(suite).is_some() && suite["status"] != "COMPLETED" && gives(&suite["app"], &lost)
    });
    let suites: Vec<&Value> = suites.collect();
    lost.retain(|check| !suites.iter().any(|suite| can_give(&suite["app"], check)));
    let required: Vec<&str> = pull.checks.iter().map(|check| &*check.name).collect();
    let names = listed
        .iter()
        .flat_map(|run| [&run["name"], &run["context"]]);
    let flows = suites
        .iter()
        .map(|suite| &suite["workflowRun"]["workflow"]["name"]);
    let names = unended(names.chain(flows), &required);
    let mut states = pull.checks.iter().map(|check| check.state);
    let running = states.any(|state| state == CheckState::Running);
    (running || !names.is_empty()).then_some((names, lost))
}

/// The wait of `pull` for `runs`, which cannot give the checks that are `lost`. It goes
/// on from the PR as last read.
fn awaited(
    seen: Option<&Pull>,
    pull: &Pull,
    (runs, lost): (Vec<String>, Vec<Check>),
    now: i64,
) -> Awaited {
    let seen = seen.filter(|seen| seen.head == pull.head);
    let known = seen.and_then(|seen| seen.awaited.as_ref());
    // A clock that was set back starts the wait again.
    let since = known.map_or(now, |known| known.since.min(now));
    Awaited {
        runs,
        lost,
        since,
        late: now - since >= LONG_WAIT_MS,
    }
}

/// The PRs of one branch opened since the order began, the newest first. A fork
/// can have a branch of the same name, and earlier work can have used it: their
/// PRs are none of this order's.
fn own(list: &Value, since: &str) -> Result<Vec<Value>, String> {
    let since = parse_ms(since);
    let recent = |pr: &&Value| pr["createdAt"].as_str().and_then(parse_ms) >= since;
    let nodes = list["nodes"].as_array();
    // A page that reaches back past the order holds all of its PRs.
    let found = nodes
        .filter(|nodes| nodes.iter().any(|pr| !recent(&pr)))
        .or_else(|| whole(list))
        .ok_or("GitHub's answer holds no complete list of PRs")?;
    let ours = found
        .iter()
        .filter(|pr| pr["isCrossRepository"] == false)
        .filter(recent);
    Ok(ours.cloned().collect())
}

/// The PR that speaks for the order: one merged from any of its branches, else
/// the open one, else the newest, of the branch it works on now.
fn speaks<'a>(now: &'a [Value], earlier: &'a [Value]) -> Option<&'a Value> {
    let is = |state: &'static str| move |pr: &&Value| pr["state"] == state;
    let mut all = now.iter().chain(earlier);
    all.find(is("MERGED"))
        .or_else(|| now.iter().find(is("OPEN")))
        .or(now.first())
}

fn read(now: &[Value], earlier: &[Value]) -> Result<Option<Read>, String> {
    let Some(pr) = speaks(now, earlier) else {
        return Ok(None);
    };
    let base = &pr["baseRef"];
    let merged = pr["state"] == "MERGED";
    // The base of a merged PR can go: what it asked for is then lost.
    if base.is_null() && !merged {
        return Err(format!("its base branch {} is gone", pr["baseRefName"]));
    }
    let asked = match required(base) {
        Err(_) if merged => None,
        asked => Some(asked?),
    };
    let head = text(&pr["headRefOid"])?;
    let commit = &pr["commits"]["nodes"][0]["commit"];
    if commit["oid"] != head.as_str() {
        return Err("GitHub is still taking the last push in".into());
    }
    let onto = if merged {
        Onto::Merge(text(&pr["mergeCommit"]["oid"])?)
    } else {
        Onto::Tip(text(&base["target"]["oid"])?)
    };
    let tip = match &onto {
        Onto::Tip(tip) => tip.clone(),
        Onto::Merge(_) => String::new(),
    };
    let conflicts = match &onto {
        Onto::Tip(tip) if pr["mergeable"] == "CONFLICTING" => Some(tip.clone()),
        _ => None,
    };
    let open_pulls: Vec<OpenPull> = now
        .iter()
        .chain(earlier)
        .filter(|pr| pr["state"] == "OPEN")
        .map(|pr| {
            Ok(OpenPull {
                number: pr["number"].as_i64().ok_or("GitHub gave no PR number")?,
                branch: Some(text(&pr["headRefName"])?),
            })
        })
        .collect::<Result<_, String>>()?;
    let named: Vec<String> = open_pulls
        .iter()
        .map(|pr| {
            format!(
                "#{} ({})",
                pr.number,
                pr.branch.as_deref().unwrap_or_default()
            )
        })
        .collect();
    Ok(Some(Read {
        pull: Pull {
            number: pr["number"].as_i64().ok_or("GitHub gave no PR number")?,
            url: text(&pr["url"])?,
            state: text(&pr["state"])?,
            draft: pr["isDraft"] == true,
            open: named.len(),
            several: if named.len() > 1 { named } else { Vec::new() },
            open_pulls: if open_pulls.len() > 1 {
                open_pulls
            } else {
                Vec::new()
            },
            base: text(&pr["baseRefName"])?,
            unruled: asked
                .as_ref()
                .filter(|asked| asked.is_empty())
                .map(|_| Unruled {
                    head: 0,
                    since: 0,
                    waits: false,
                }),
            optional: Some(
                asked
                    .as_ref()
                    .map_or_else(Optional::default, |asked| others(asked, commit)),
            ),
            checks: checks(asked.unwrap_or_default(), commit),
            head,
            behind: true,
            fork: String::new(),
            change: String::new(),
            raised: None,
            opened: None,
            weakened: Vec::new(),
            awaited: None,
            conflicts,
            tip,
        },
        commit: commit.clone(),
        onto,
        unsure: pr["mergeable"] == "UNKNOWN",
        running: false,
        left: None,
    }))
}

/// Each file of `git diff-tree --raw -z`: a header, then its path.
fn files(raw: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut parts = raw.split('\0');
    std::iter::from_fn(move || Some((parts.next()?, parts.next()?)))
}

/// What says two changes are the same. An added archive of a plan is left out:
/// it is written once the rest is read. A link of that name is no archive, nor is a
/// file that asks for a review.
fn print(raw: &str, floors: &Reach) -> String {
    let may = floors.rule();
    let kept: Vec<String> = files(raw)
        .filter(|(header, path)| {
            let archive = path.starts_with("docs/plan/") && path.ends_with(".md");
            let added = header.starts_with(":000000 100644 ") && header.ends_with(" A");
            !(archive && added) || may(path) == Some(true)
        })
        .map(|(header, path)| format!("{header}\0{path}\0"))
        .collect();
    sha256_hex(&kept.concat())
}

/// What keeps a test from running, or runs it alone, by language.
static MUTED: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
    let js = r"\b(?:it|test|describe|suite)\.(?:skip|only|fixme|todo)\b|\bx(?:it|describe|test)\(";
    [
        ("rs", r"#\[(?:cfg_attr\(.*)?ignore\b"),
        ("js jsx mjs cjs ts tsx mts cts vue svelte", js),
        (
            "py",
            r"\bskip(?:if|If|Unless|Test)?\(|@pytest\.mark\.(?:skip|xfail)",
        ),
        ("go", r"\b[tb]\.Skip"),
        ("java kt scala", r"@(?:Disabled|Ignore)\b"),
        ("rb", r"\bx(?:it|describe|context)\b|\bskip\b"),
    ]
    .into_iter()
    .map(|(ends, mark)| (ends, Regex::new(mark).expect("a valid pattern")))
    .collect()
});

fn is_test(path: &str) -> bool {
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    let named = [".test.", ".spec.", "_test.", "_spec."];
    folder
        .split('/')
        .any(|part| ["test", "tests", "__tests__", "spec"].contains(&part))
        || named.iter().any(|part| name.contains(part))
        || name.starts_with("test_")
}

/// Where a change removes a test file or adds what keeps a test from running.
fn weakened(raw: &str, diff: &str) -> Vec<String> {
    let gone = files(raw).filter(|(header, path)| header.ends_with(" D") && is_test(path));
    let mut found: Vec<String> = gone.map(|(_, path)| format!("{path} (deleted)")).collect();
    let (mut file, mut mark, mut head) = ("", None, true);
    // What the lines a hunk removes already had: a line that moves adds nothing.
    let mut had: Vec<&str> = Vec::new();
    for line in diff.lines() {
        if line.starts_with("diff --git ") {
            head = true;
        } else if line.starts_with("@@ ") {
            head = false;
            had.clear();
        } else if let Some(path) = line.strip_prefix("+++ b/").filter(|_| head) {
            file = path;
            let end = path.rsplit_once('.').map_or("", |(_, end)| end);
            let of = |(ends, _): &&(&str, Regex)| ends.split(' ').any(|one| one == end);
            mark = MUTED.iter().find(of).map(|(_, mark)| mark);
        } else if !head && let Some(said) = mark.and_then(|mark: &Regex| mark.find(line)) {
            let said = said.as_str();
            if line.starts_with('-') {
                had.push(said);
                continue;
            }
            if let Some(at) = had.iter().position(|one| *one == said) {
                had.remove(at);
                continue;
            }
            let said = format!("{file} (adds `{said}`)");
            if !found.contains(&said) {
                found.push(said);
            }
        }
    }
    let more = found.len().saturating_sub(SHOWN);
    found.truncate(SHOWN);
    if more > 0 {
        found.push(format!("{more} more"));
    }
    found
}

/// The files of a change that tell the usual CIs what to run.
fn ci(raw: &str) -> Vec<String> {
    let tells = |path: &str| {
        let path = path.to_lowercase();
        let own = [
            ".circleci",
            ".buildkite",
            ".woodpecker",
            ".gitlab-ci.yml",
            ".travis.yml",
            ".cirrus.yml",
            ".drone.yml",
            "appveyor.yml",
            "azure-pipelines.yml",
            "bitbucket-pipelines.yml",
            "jenkinsfile",
        ];
        path.starts_with(".github/workflows/")
            || path.starts_with(".github/actions/")
            || path.split('/').any(|part| own.contains(&part))
    };
    let mut found: Vec<String> = files(raw)
        .map(|(_, path)| path)
        .filter(|path| tells(path))
        .map(|path| format!("{path}{CI}"))
        .collect();
    let more = found.len().saturating_sub(SHOWN);
    found.truncate(SHOWN);
    if more > 0 {
        found.push(format!("{more} more{CI}"));
    }
    found
}

/// The names of files and folders that say what an order may change, in any case. Of
/// the recipe's, the first one of a path decides: an open folder opens what it holds.
#[derive(Debug)]
pub struct Reach {
    /// What no order may change.
    pub reserved: Vec<String>,
    /// What an order may, for a Threat review of each version.
    pub open: Vec<String>,
    /// What the project reserves itself, in an open folder too.
    pub kept: Vec<String>,
    /// Specific relative subpaths unlocked on this order for a Threat review of each version.
    pub allowed_paths: Vec<String>,
}

fn lowered(names: &[String]) -> Vec<String> {
    names.iter().map(|name| name.to_lowercase()).collect()
}

fn matches_prefix(path: &str, prefix: &str) -> bool {
    path == prefix
        || path
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

impl Reach {
    /// `opens` says which of the `reserved` an order may change.
    pub fn new(reserved: Vec<String>, opens: &[String]) -> Self {
        let opens = lowered(opens);
        let opened = |name: &String| opens.contains(&name.to_lowercase());
        let (open, reserved) = reserved.into_iter().partition(opened);
        Self {
            reserved,
            open,
            kept: Vec::new(),
            allowed_paths: Vec::new(),
        }
    }

    /// With what a project reserves itself, an open folder among it.
    pub fn keeping(mut self, kept: &[String]) -> Self {
        let lower = lowered(kept);
        self.open
            .retain(|name| !lower.contains(&name.to_lowercase()));
        self.kept = kept.to_vec();
        self
    }

    /// Unlocks extra path-part names or exact relative subpath prefixes for this order,
    /// requiring a Threat review on every version touching them.
    pub fn allowing(mut self, extra: &[String]) -> Self {
        for entry in extra {
            let trimmed = entry.trim().trim_matches('/');
            if trimmed.is_empty() {
                continue;
            }
            let lower = trimmed.to_lowercase();
            if trimmed.contains('/') {
                if !self.allowed_paths.contains(&lower) {
                    self.allowed_paths.push(lower);
                }
            } else {
                self.reserved.retain(|name| name.to_lowercase() != lower);
                self.kept.retain(|name| name.to_lowercase() != lower);
                if !self.open.iter().any(|name| name.to_lowercase() == lower) {
                    self.open.push(trimmed.to_string());
                }
            }
        }
        self
    }

    /// Everything that no order may change, as it is written.
    pub fn all(&self) -> Vec<String> {
        [&self.reserved[..], &self.kept].concat()
    }

    /// Says of a path whether an order may change it, when one of its names tells.
    fn rule(&self) -> impl Fn(&str) -> Option<bool> + use<> {
        let [reserved, open, kept] = [&self.reserved, &self.open, &self.kept].map(|of| lowered(of));
        let allowed_paths = self.allowed_paths.clone();
        move |path| {
            let path = path.to_lowercase();
            if let Some(prefix) = allowed_paths
                .iter()
                .find(|prefix| matches_prefix(&path, prefix))
            {
                let tail = path
                    .strip_prefix(prefix.as_str())
                    .unwrap_or_default()
                    .trim_start_matches('/');
                if !tail.is_empty()
                    && tail
                        .split('/')
                        .any(|part| kept.iter().any(|name| name == part))
                {
                    return Some(false);
                }
                return Some(true);
            }
            let at = |names: &[String]| {
                path.split('/')
                    .position(|part| names.iter().any(|name| name == part))
            };
            let free = at(&open);
            let held = at(&reserved).is_some_and(|held| free.is_none_or(|free| held < free));
            if held || at(&kept).is_some() {
                return Some(false);
            }
            free.map(|_| true)
        }
    }

    /// The first of `raw`'s paths that no order may change, and the first of those
    /// that ask for a Threat review.
    fn touched(&self, raw: &str) -> (Option<String>, Option<String>) {
        let may = self.rule();
        let first = |wanted: bool| {
            let mut paths = files(raw).map(|(_, path)| path);
            paths
                .find(|path| may(path) == Some(wanted))
                .map(str::to_string)
        };
        (first(false), first(true))
    }

    /// The names that `text` writes as the path of what no order may change: what
    /// `touched` looks for, in a text. Such a name is a whole part, with a `/` beside it
    /// or a dot of its own. Alone, `workflow` is a word of a sentence.
    pub fn named(&self, text: &str) -> Vec<String> {
        let text = text.to_lowercase();
        let open = lowered(&self.open);
        let allowed_paths = &self.allowed_paths;
        let goes_on = |c: char| c.is_alphanumeric() || ".-_".contains(c);
        // `@scope` is a part of a path, and the sign of `@.claude/a` is none.
        let in_open = |before: &str| {
            let path = before.rsplit(|c| !goes_on(c) && !"/@+".contains(c)).next();
            path.is_some_and(|path| {
                path.trim_start_matches(['@', '+'])
                    .split('/')
                    .any(|part| open.iter().any(|name| name == part))
            })
        };
        let in_allowed = |before: &str, name: &str, after: &str, kept: bool| {
            if allowed_paths.is_empty() {
                return false;
            }
            let start = before
                .rsplit(|c| !goes_on(c) && !"/@+".contains(c))
                .next()
                .unwrap_or_default();
            let rest = after
                .split(|c| !goes_on(c) && c != '/')
                .next()
                .unwrap_or_default();
            let token = format!("{start}{name}{rest}");
            let token = token
                .trim_start_matches(['@', '+'])
                .trim_start_matches("./")
                .trim_end_matches('.');
            allowed_paths.iter().any(|prefix| {
                matches_prefix(token, prefix)
                    && (!kept || prefix.split('/').any(|part| part == name))
            })
        };
        let mut seen = HashSet::new();
        let mut written = |name: &&String, kept: bool| {
            let name = name.to_lowercase();
            let found = text.match_indices(&name).any(|(at, _)| {
                let (before, after) = (&text[..at], &text[at + name.len()..]);
                let whole = !before.ends_with(goes_on)
                    && !after.trim_start_matches('.').starts_with(goes_on);
                let path = name.contains('.') || before.ends_with('/') || after.starts_with('/');
                whole
                    && path
                    && !in_allowed(before, &name, after, kept)
                    && (kept || !in_open(before))
            });
            found && seen.insert(name)
        };
        let mut names: Vec<String> = Vec::new();
        names.extend(
            self.reserved
                .iter()
                .filter(|name| written(name, false))
                .cloned(),
        );
        names.extend(self.kept.iter().filter(|name| written(name, true)).cloned());
        names
    }
}

/// Whether `repo` lacks the commit of a full id. Only the line that git has for that very
/// id says it: `None` when git failed, or has something else there.
pub(super) async fn lacks(git: &str, repo: &str, commit: &str) -> Option<bool> {
    let args = ["-C", repo, "cat-file", BATCH_CHECK].map(str::to_string);
    let options = ReadCommandOptions {
        cwd: Some(PathBuf::from(repo)),
        stdin: Some(format!("{commit}\n")),
        ..ReadCommandOptions::default()
    };
    let told = read_command(git, &args, TIMEOUT_MS, Some(&options)).await;
    match told.ok()?.strip_prefix(commit)? {
        " missing\n" => Some(true),
        " commit\n" => Some(false),
        _ => None,
    }
}

impl Orders {
    pub(super) async fn git(&self, repo: &str, args: &[&str]) -> Result<String, String> {
        let args: Vec<String> = ["-C", repo]
            .iter()
            .chain(args)
            .map(ToString::to_string)
            .collect();
        let options = ReadCommandOptions {
            cwd: Some(PathBuf::from(repo)),
            ..ReadCommandOptions::default()
        };
        read_command(&self.git, &args, TIMEOUT_MS, Some(&options)).await
    }

    /// Whether `commit` descends from `ancestor`, or is it. `None` when git did not say: it
    /// timed out, did not start, or does not have one of them.
    pub(super) async fn is_ancestor(
        &self,
        repo: &str,
        ancestor: &str,
        commit: &str,
    ) -> Option<bool> {
        let args: Vec<String> = ["-C", repo, "merge-base", "--is-ancestor", ancestor, commit]
            .map(str::to_string)
            .to_vec();
        let options = ExecOptions {
            timeout_ms: TIMEOUT_MS,
            max_buffer: READ_COMMAND_BYTES,
            cwd: Some(PathBuf::from(repo)),
            ..ExecOptions::default()
        };
        match exec_file(&self.git, &args, &options).await {
            Ok(_) => Some(true),
            Err(ExecError::Exited { code: Some(1), .. }) => Some(false),
            Err(_) => None,
        }
    }

    async fn holds(&self, repo: &str, commit: &str) -> bool {
        let commit = format!("{commit}^{{commit}}");
        self.git(repo, &["cat-file", "-e", &commit]).await.is_ok()
    }

    /// The object id of a revision.
    async fn name(&self, repo: &str, revision: &str) -> Result<String, String> {
        let id = self.git(repo, &["rev-parse", "--verify", revision]).await?;
        Ok(id.trim().to_string())
    }

    pub(super) async fn ask(
        &self,
        gh: &str,
        query: &str,
        fields: &[&str],
    ) -> Result<Value, Unread> {
        let mut args = vec!["graphql".to_string()];
        args.extend(fields.iter().map(ToString::to_string));
        args.extend(["-f".into(), format!("query={query}")]);
        self.api(gh, args).await
    }

    /// Notes the limit behind an error of GitHub, when it is one.
    pub(super) fn met(&self, api: Api, unread: &Unread) {
        if let Err(error) = self.limits.note(api, unread) {
            (self.log)(&not_kept(&error));
        }
    }

    /// Asks `gh api`, whose headers say when a limit ends.
    pub(super) async fn api(&self, gh: &str, asked: Vec<String>) -> Result<Value, Unread> {
        let api = if asked.first().is_some_and(|first| first == "graphql") {
            Api::Graph
        } else {
            Api::Rest
        };
        if let Some(held) = self.limits.held(api) {
            return Err(held);
        }
        super::pending::asks();
        let mut args = vec!["api".to_string()];
        args.extend(asked);
        args.extend(["-i", "--hostname", "github.com"].map(String::from));
        let options = ReadCommandOptions {
            health: self.storage.health_recorder(),
            env: Some(env_with_gh()),
            ..ReadCommandOptions::default()
        };
        let answer = read_command_up_to(gh, &args, TIMEOUT_MS, ANSWER_BYTES, Some(&options)).await;
        let (answer, printed) = match answer {
            Ok(answer) => (Ok(answer), String::new()),
            Err((why, printed)) => (Err(why), printed),
        };
        let answer = answer.map_err(|why| {
            let wait = gh::limit(&why, gh::headed(&printed).0);
            gh::pause(&why, Some(api), wait, |line| (self.log)(line));
            Unread { wait, ..why.into() }
        });
        let answer = answer.inspect_err(|unread| self.met(api, unread))?;
        serde_json::from_str(gh::headed(&answer).1).map_err(|error| error.to_string().into())
    }

    /// Reads the PRs of a branch, with the open ones of the repository when they are
    /// due. They never cost the order its own PR: it is asked again without them, unless
    /// GitHub limits the calls or denies the login, which that would not change.
    async fn ask_with_others(
        &self,
        gh: &str,
        slug: &str,
        fields: &[&str],
    ) -> Result<Value, Unread> {
        let others = self.asks_open(slug);
        let with = |others: bool| {
            let asked = if others {
                "others=true"
            } else {
                "others=false"
            };
            [fields, &["-F", asked]].concat()
        };
        let answer = self.ask(gh, READ, &with(others)).await;
        if !others {
            return answer;
        }
        let list = answer.as_ref().ok();
        self.keep_open(
            slug,
            list.map(|answer| &answer["data"]["repository"]["others"]),
        );
        match answer {
            Err(unread)
                if unread.wait.is_none()
                    && !unread.stands()
                    && !gh::paused()
                    && !gh::unreachable(&unread.why) =>
            {
                self.ask(gh, READ, &with(false)).await
            }
            answer => answer,
        }
    }

    /// Adds the checks of a PR that its first page left out. One that cannot be read
    /// leaves the list short, and a short list proves nothing. A limit is told apart:
    /// REST can still have the whole list. So is a login that GitHub denies, which is
    /// refused as on the first page.
    async fn complete(
        &self,
        gh: &str,
        owner: &str,
        name: &str,
        pr: &mut Value,
    ) -> Result<(), Unread> {
        let number = format!("number={}", pr["number"]);
        for _ in 0..MORE_PAGES {
            let commit = &mut pr["commits"]["nodes"][0]["commit"];
            let contexts = &commit["statusCheckRollup"]["contexts"];
            let Some(after) = contexts["pageInfo"]["endCursor"].as_str() else {
                return Ok(());
            };
            if whole(contexts).is_some() {
                return Ok(());
            }
            let after = format!("after={after}");
            let fields = ["-F", &number, "-f", &after, "-f", owner, "-f", name];
            let answer = match self.ask(gh, MORE, &fields).await {
                Ok(answer) => answer,
                Err(error) if error.wait.is_some() || gh::denied(&error.why) => {
                    return Err(error);
                }
                Err(_) => return Ok(()),
            };
            let next =
                &answer["data"]["repository"]["pullRequest"]["commits"]["nodes"][0]["commit"];
            let page = &next["statusCheckRollup"]["contexts"];
            let (true, Some(more)) = (next["oid"] == commit["oid"], page["nodes"].as_array())
            else {
                return Ok(());
            };
            let known = &mut commit["statusCheckRollup"]["contexts"];
            known["totalCount"] = page["totalCount"].clone();
            known["pageInfo"] = page["pageInfo"].clone();
            if let Some(nodes) = known["nodes"].as_array_mut() {
                nodes.extend(more.iter().cloned());
            }
        }
        Ok(())
    }

    /// Reads the suites of the head that was `found`, when they say more of its checks.
    async fn read_suites(
        &self,
        gh: &str,
        (owner, name): (&str, &str),
        found: &mut Read,
    ) -> Result<(), Unread> {
        if !asks_suites(&found.pull, &found.commit) {
            return Ok(found.count(None)?);
        }
        let head = format!("head={}", found.pull.head);
        let fields = ["-f", &head, "-f", owner, "-f", name];
        let answer = match self.ask(gh, SUITES, &fields).await {
            // It says nothing of what runs: a required check is then missing. REST can tell
            // what a limit hides.
            Err(why) if why.wait.is_none() && found.pull.unruled.is_none() => {
                return Ok(found.count(None)?);
            }
            answer => answer?,
        };
        let suites = whole(&answer["data"]["repository"]["object"]["checkSuites"]);
        Ok(found.count(suites)?)
    }

    /// Keeps the name of the branch an order starts from when it requires no check.
    /// Its PR says more, once there is one.
    fn starts_from(&self, order: &str, base: &Value) {
        let bare = required(base).is_ok_and(|asked| asked.is_empty());
        let name = base["name"].as_str().filter(|_| bare);
        let mut bases = self.bases.borrow_mut();
        if bases.get(order).map(String::as_str) != name {
            match name {
                Some(name) => bases.insert(order.into(), name.into()),
                None => bases.remove(order),
            };
            self.turns.set(self.turns.get() + 1);
        }
    }

    /// What GraphQL says of the PRs of an order.
    async fn graph(&self, gh: &str, order: &Order, slug: &str) -> Result<Told, Unread> {
        let (owner, name) = slug.split_once('/').unwrap_or_default();
        let (owner, name) = (format!("owner={owner}"), format!("name={name}"));
        let mut base = Value::Null;
        let mut lists = Lists::default();
        for branch in &order.branches {
            let on = format!("branch={branch}");
            let fields = ["-f", &on, "-f", &owner, "-f", &name];
            let mut answer = self.ask_with_others(gh, slug, &fields).await;
            if let Ok(answer) = &mut answer {
                base = answer["data"]["repository"]["defaultBranchRef"].take();
            }
            let prs = answer.and_then(|answer| {
                let list = &answer["data"]["repository"]["pullRequests"];
                Ok(own(list, &order.created_at)?)
            });
            if !lists.add(order, branch, prs) {
                break;
            }
        }
        // The checks of another PR say nothing of the order.
        let mut spoken = speaks(&lists.now, &lists.earlier).cloned();
        if let Some(pr) = &mut spoken
            && lists.unread.is_none()
        {
            lists.unread = self.complete(gh, &owner, &name, pr).await.err();
            let commit = pr["commits"]["nodes"][0]["commit"].clone();
            lists.fill(&pr["number"], pr["baseRef"].clone(), commit);
        }
        let mut found = lists.read().map_err(|why| match &spoken {
            Some(pr) => known_pr(pr, why),
            None => why,
        })?;
        if let Some(found) = &mut found {
            let read = self.read_suites(gh, (&owner, &name), found).await;
            // A merge closes the order, whatever its checks said.
            if let Err(why) = read
                && found.pull.state != "MERGED"
            {
                let pull = &found.pull;
                let pr = serde_json::json!({"number": pull.number, "state": pull.state,
                    "headRefOid": pull.head});
                return Err(known_pr(&pr, why));
            }
        }
        Ok(Told {
            found,
            base: Some(base),
            rest: false,
        })
    }

    /// The same through REST, whose calls each tell of their own moment: a PR that
    /// moved between the first and the last is read once more.
    async fn rest(&self, gh: &str, order: &Order, slug: &str) -> Result<Told, Unread> {
        let rest = Rest::open(self, gh, slug).await?;
        let mut last = Value::Null;
        for _ in 0..2 {
            match self.rest_once(&rest, order).await? {
                Ok(told) => return Ok(told),
                Err(now) => last = now,
            }
        }
        let moved = Unread::later("the PR moved while it was read".into());
        // Where it was last seen still says whether a submission can be of it.
        Err(if last.is_null() {
            moved
        } else {
            seen_pr(&last, moved)
        })
    }

    /// One read through REST, or the PR as last seen when it moved meanwhile. The base and the checks
    /// of a PR take several calls: they are read for the one that speaks for the order
    /// alone.
    async fn rest_once(
        &self,
        rest: &Rest<'_>,
        order: &Order,
    ) -> Result<Result<Told, Value>, Unread> {
        let mut lists = Lists::default();
        for branch in &order.branches {
            let prs = rest.prs(branch).await;
            let prs = prs.and_then(|list| Ok(own(&list, &order.created_at)?));
            if !lists.add(order, branch, prs) {
                break;
            }
        }
        let Some(pr) = speaks(&lists.now, &lists.earlier).cloned() else {
            return Ok(Ok(Told {
                found: lists.read()?,
                // No PR is an answer of its own: this one is only for the status.
                base: rest.base(&rest.main).await.ok(),
                rest: true,
            }));
        };
        let read = self.rest_pr(rest, order, lists, &pr).await;
        read.map_err(|unread| seen_pr(&pr, unread.or_later()))
    }

    /// The rest of what is needed of `pr`, or the PR that speaks now when it moved meanwhile.
    async fn rest_pr(
        &self,
        rest: &Rest<'_>,
        order: &Order,
        mut lists: Lists,
        pr: &Value,
    ) -> Result<Result<Told, Value>, Unread> {
        let (name, head) = (text(&pr["baseRefName"])?, text(&pr["headRefOid"])?);
        if pr["state"] == "MERGED" {
            let told = self.rest_merged(rest, lists, pr, (&name, &head)).await;
            return told.map(Ok);
        }
        // An open PR may not be the one that speaks: another branch is not read.
        if let Some(why) = lists.unread.take() {
            return Err(why);
        }
        let opened = lists.open();
        let open = pr["state"] == "OPEN";
        let (commit, turns) = rest.commit(&head).await?;
        let base = rest.base(&name).await?;
        if base.is_null() && open {
            return Err(Unread::sure(format!("its base branch {name} is gone")));
        }
        lists.fill(&pr["number"], base.clone(), commit);
        let mut found = lists.read()?;
        if let Some(found) = &mut found {
            let suites = if asks_suites(&found.pull, &found.commit) {
                Some(rest.suites(&head, &turns).await?)
            } else {
                None
            };
            found.count(suites.as_ref())?;
        }
        // The checks were asked by commit: only the PR says that it still is at it, and
        // only its base that nothing landed there meanwhile, and that it asks for the same.
        // Another PR of the order can open or merge meanwhile.
        let mut now = Lists::default();
        for one in &order.branches {
            let prs = own(&rest.prs(one).await?, &order.created_at)?;
            now.add(order, one, Ok(prs));
        }
        let spoken = speaks(&now.now, &now.earlier);
        let same = ["number", "state", "isDraft", "baseRefName", "headRefOid"]
            .iter()
            .all(|field| spoken.is_some_and(|now| now[field] == pr[field]))
            && now.open() == opened
            && (!open || rest.base(&name).await? == base);
        if !same {
            return Ok(Err(spoken.cloned().unwrap_or_default()));
        }
        Ok(Ok(Told {
            found,
            base: None,
            rest: true,
        }))
    }

    /// The same for a PR that its list shows merged. That is final: what its checks and its
    /// base say comes beside it, and holds back no delivery. What is not read is told as
    /// unread, as when GraphQL gives it in part.
    async fn rest_merged(
        &self,
        rest: &Rest<'_>,
        mut lists: Lists,
        pr: &Value,
        (base, head): (&str, &str),
    ) -> Result<Told, Unread> {
        let (commit, turns) = match rest.commit(head).await {
            Ok((commit, turns)) => (commit, Some(turns)),
            Err(_) => {
                let unread = serde_json::json!({ "contexts": null });
                let commit = serde_json::json!({ "oid": head, "statusCheckRollup": unread });
                (commit, None)
            }
        };
        let base = rest.base(base).await.unwrap_or_default();
        lists.fill(&pr["number"], base, commit);
        let mut found = lists.read()?;
        if let Some(found) = &mut found
            && found.pull.unruled.is_some()
        {
            let suites = match &turns {
                Some(turns) => rest.suites(head, turns).await.ok(),
                None => None,
            };
            let _ = found.count(suites.as_ref());
        }
        Ok(Told {
            found,
            base: None,
            rest: true,
        })
    }

    /// The command that asks GitHub, and the repository of an order there.
    async fn place(&self, order: &Order) -> Result<(&str, String), Unread> {
        let gh = self.gh.as_deref().ok_or("no [binaries] gh in fleet.toml")?;
        let repo = &order.repo;
        let (_, slug) = self.read_origin(repo).await?;
        let slug = slug.ok_or_else(|| format!("{repo} has no GitHub origin"))?;
        if self.anew.borrow_mut().remove(repo) {
            self.ask_open_of(&slug);
        }
        Ok((gh, slug))
    }

    /// What either API says of the PRs of an order.
    async fn on_github(&self, order: &Order) -> Result<Told, Unread> {
        let (gh, slug) = self.place(order).await?;
        let told = self.graph(gh, order, &slug).await;
        either(told, self.rest(gh, order, &slug)).await
    }

    /// The open PR that was read, with its checks as they are now: git took its time
    /// since GitHub answered, and a check can run again on the same commit. None when the
    /// PR or its base moved. Says too whether it took REST to read it.
    pub(super) async fn again(
        &self,
        order: &Order,
        pull: Pull,
    ) -> Result<Option<(Pull, bool)>, Unread> {
        let Told { found, rest, .. } = self.on_github(order).await?;
        let found = found.filter(|now| pull.is(&now.pull));
        Ok(found.map(|now| (pull.with(now.dated(order).pull), rest)))
    }

    /// The open PR that REST gave, once two reads in a row agree on all that is judged:
    /// its calls each tell of their own moment, where GraphQL has one answer. All was so
    /// at once between the two reads. None when the PR or its base moved.
    pub(super) async fn confirmed(
        &self,
        order: &Order,
        mut pull: Pull,
    ) -> Result<Option<Pull>, Unread> {
        let (gh, slug) = self.place(order).await?;
        let head = pull.head.clone();
        // As at the first read, a fact that REST did not give is no refusal.
        let of = |unread: Unread| Unread {
            head: Some(head.clone()),
            ..unread.or_later()
        };
        let rest = Rest::open(self, gh, &slug).await.map_err(of)?;
        for _ in 0..CONFIRMS {
            let now = self.rest_now(&rest, order, &pull).await.map_err(of)?;
            let Some(now) = now else {
                return Ok(None);
            };
            let judged = |pull: &Pull| {
                let waits = pull.unruled.as_ref().map(|unruled| unruled.waits);
                let lost = pull.awaited.as_ref().map(|wait| wait.lost.clone());
                (pull.checks.clone(), waits, lost)
            };
            let known = judged(&pull);
            pull = pull.with(now);
            if known == judged(&pull) {
                return Ok(Some(pull));
            }
        }
        let why = "its checks moved while they were read";
        Err(of(Unread::later(why.into())))
    }

    /// `pull` as it is now, with its checks and what can still come of them, asked at once
    /// with the base and what that asks for. The PRs of the order come last: another one
    /// can open while the checks are read. None when one of these moved.
    async fn rest_now(
        &self,
        rest: &Rest<'_>,
        order: &Order,
        pull: &Pull,
    ) -> Result<Option<Pull>, Unread> {
        let reported = async {
            let (commit, turns) = rest.commit(&pull.head).await?;
            // What the base asks for now is read beside this: one that changed shows a check
            // that the next read asks about.
            let asked = pull.checks.iter();
            let asked = asked.map(|check| (check.name.clone(), check.app)).collect();
            let now = Pull {
                checks: checks(asked, &commit),
                ..pull.clone()
            };
            let suites = if asks_suites(&now, &commit) {
                Some(rest.suites(&pull.head, &turns).await?)
            } else {
                None
            };
            Ok::<_, Unread>((commit, suites))
        };
        let (base, reported) = tokio::join!(rest.base(&pull.base), reported);
        // What no other try would change is told before a limit that the other read met.
        let (base, (commit, suites)) = match (base, reported) {
            (Err(_), Err(refused)) if refused.stands() => return Err(refused),
            (base, reported) => (base?, reported?),
        };
        let mut lists = Lists::default();
        for branch in &order.branches {
            let prs = own(&rest.prs(branch).await?, &order.created_at)?;
            lists.add(order, branch, Ok(prs));
        }
        let at = |pr: &&Value| {
            pr["number"] == pull.number
                && pr["state"] == *pull.state
                && pr["headRefOid"] == *pull.head
                && pr["baseRefName"] == *pull.base
        };
        let spoken = speaks(&lists.now, &lists.earlier).filter(at);
        if spoken.is_none() || base.is_null() {
            return Ok(None);
        }
        lists.fill(&pull.number.into(), base, commit);
        let Some(mut now) = lists.read()? else {
            return Ok(None);
        };
        if !pull.is(&now.pull) {
            return Ok(None);
        }
        now.count(suites.as_ref())?;
        Ok(Some(now.dated(order).pull))
    }

    /// The order's PR as it stands, none when its branches have none, and whether it
    /// took REST to read it.
    pub(super) async fn look(
        &self,
        order: &Order,
        floors: &Reach,
    ) -> Result<(Option<Pull>, bool), Unread> {
        let repo = &order.repo;
        let Told { found, base, rest } = self.on_github(order).await?;
        let found = found.map(|found| found.dated(order));
        let Some(Read { mut pull, onto, .. }) = found else {
            if let Some(base) = base {
                self.starts_from(&order.id, &base);
            }
            return Ok((None, rest));
        };
        let seen = super::seen(order);
        let (Onto::Tip(landed) | Onto::Merge(landed)) = &onto;
        if !self.holds(repo, landed).await || !self.holds(repo, &pull.head).await {
            // By commit: a merged branch may be gone.
            let args = [
                "fetch",
                "--quiet",
                "--no-tags",
                "origin",
                landed,
                &pull.head,
            ];
            self.git(repo, &args).await?;
        }
        let before = match &onto {
            Onto::Tip(tip) => tip.clone(),
            Onto::Merge(merge) => self.name(repo, &format!("{merge}^1")).await?,
        };
        let args = ["merge-base", &before, &pull.head];
        let fork = self.git(repo, &args).await?;
        let fork = fork.trim();
        pull.behind = match &onto {
            Onto::Tip(tip) => fork != tip,
            // However GitHub merged it: the result is the tree that was checked,
            // or the base brought more.
            Onto::Merge(merge) => {
                self.name(repo, &format!("{merge}^{{tree}}")).await?
                    != self.name(repo, &format!("{}^{{tree}}", pull.head)).await?
            }
        };
        let from = [fork, &pull.head];
        let args = ["diff-tree", "-r", "-z", "--raw", "--no-renames"];
        let raw = self.git(repo, &[&args[..], &from].concat()).await?;
        pull.change = print(&raw, floors);
        pull.fork = fork.to_string();
        (pull.raised, pull.opened) = floors.touched(&raw);
        pull.weakened = match seen {
            Some(seen) if (&seen.fork, &seen.head) == (&pull.fork, &pull.head) => seen.weakened,
            _ => {
                let args = ["-c", "core.quotePath=false", "diff", "-U0", "--no-color"];
                let plain = ["--no-ext-diff", "--no-textconv", "--no-renames"];
                let diff = [&args[..], &plain, &[fork, &pull.head]].concat();
                // A diff too long to read hides no more than the marks.
                match self.git(repo, &diff).await {
                    Ok(diff) => weakened(&raw, &diff),
                    Err(_) => {
                        let mut found = weakened(&raw, "");
                        found.push(UNREAD_MARKS.into());
                        found
                    }
                }
            }
        };
        // Without a rule, the change itself says which checks run.
        pull.weakened.retain(|what| !what.ends_with(CI));
        if pull.unruled.is_some() {
            pull.weakened.extend(ci(&raw));
        }
        Ok((Some(pull), rest))
    }
}

#[cfg(test)]
mod tests {
    use super::{Reach, lacks, print, weakened};
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    fn names(of: &[&str]) -> Vec<String> {
        of.iter().map(ToString::to_string).collect()
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_commit_is_lacked_only_when_git_says_so_of_its_id() {
        let dir = tempfile::tempdir().expect("a folder");
        let repo = dir.path().to_str().expect("a path");
        let git = |args: &[&str]| {
            let who = ["-c", "user.name=t", "-c", "user.email=t@t"];
            let mut command = Command::new("git");
            let out = command.current_dir(repo).args(who).args(args).output();
            let out = out.expect("git runs");
            assert!(out.status.success(), "{args:?}: {out:?}");
            String::from_utf8(out.stdout)
                .expect("text")
                .trim()
                .to_string()
        };
        git(&["init", "-q"]);
        let tree = git(&["write-tree"]);
        let commit = git(&["commit-tree", &tree, "-m", "x"]);
        let absent = "1".repeat(40);
        assert_eq!(lacks("git", repo, &absent).await, Some(true));
        assert_eq!(lacks("git", repo, &commit).await, Some(false));
        assert_eq!(lacks("git", repo, &tree).await, None, "no commit");
        assert_eq!(lacks("git", repo, &commit[..8]).await, None, "a short id");
        assert_eq!(lacks("/no/git", repo, &absent).await, None, "no git");
        let none = tempfile::tempdir().expect("a folder");
        let none = none.path().to_str().expect("a path");
        assert_eq!(lacks("git", none, &absent).await, None, "no repository");

        let fake = dir.path().join("fake");
        let other = "2".repeat(40);
        for (body, told) in [
            (format!("echo '{absent} missing'"), Some(true)),
            (format!("echo '{absent} missing'; exit 128"), None),
            (format!("echo '{other} missing'"), None),
            (format!("echo '{absent} missing'; echo more"), None),
            (format!("echo '{absent} ambiguous'"), None),
            (String::new(), None),
        ] {
            let script = format!("#!/bin/sh\ncat >/dev/null\n{body}\n");
            std::fs::write(&fake, script).expect("script");
            let mode = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(&fake, mode).expect("mode");
            let fake = fake.to_str().expect("a path");
            assert_eq!(lacks(fake, repo, &absent).await, told, "{body}");
        }
    }

    #[test]
    fn a_test_removed_or_kept_from_running_is_named() {
        let raw = ":100644 000000 a b D\0tests/gone.rs\0:100644 000000 a b D\0src/old.rs\0:100644 100644 a b M\0src/a.rs\0";
        let diff = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1 +1,2 @@\n-let a = 1;\n+    #[ignore = \"slow\"]\n+let rest = all.skip(1);\n\
            diff --git a/web/a.test.ts b/web/a.test.ts\n--- a/web/a.test.ts\n+++ b/web/a.test.ts\n@@ -1,0 +2 @@\n+test.skip('x', () => {});\n+++ b/not/a/file.rs\n@@ -9 +10 @@\n-it.skip('old')\n+it.skip('new')\n\
            diff --git a/notes.md b/notes.md\n--- a/notes.md\n+++ b/notes.md\n@@ -1,0 +2 @@\n+it.skip is a word here\n";
        assert_eq!(
            weakened(raw, diff),
            [
                "tests/gone.rs (deleted)",
                "src/a.rs (adds `#[ignore`)",
                "web/a.test.ts (adds `test.skip`)"
            ]
        );
    }

    #[test]
    fn an_archive_of_a_plan_leaves_the_change_as_it_was_read() {
        let opens = names(&[".tools"]);
        let floors = Reach::new(opens.clone(), &opens);
        let of = |path: &str| print(&format!(":000000 100644 0 b A\0{path}\0"), &floors);
        assert_eq!(of("docs/plan/20261230-a.md"), print("", &floors));
        // One that asks for a review is a change like another.
        assert_ne!(of("docs/plan/.tools/a.md"), print("", &floors));
    }

    #[test]
    fn a_request_names_what_it_writes_as_a_path() {
        let reserved = names(&[".github", "agents.md", "scripts", "sécurité", "workflow"]);
        let floors = Reach::new(reserved, &[]).keeping(&names(&["Scripts"]));
        let none: &[&str] = &[];
        for (request, found) in [
            ("Range `scripts/run.sh` ailleurs.", &["scripts"][..]),
            (
                "Tout crates/x/Scripts, puis ./workflow.",
                &["scripts", "workflow"],
            ),
            ("Relis AGENTS.md et .github", &[".github", "agents.md"]),
            ("(scripts/**) et SÉCURITÉ/a", &["scripts", "sécurité"]),
            ("Le workflow de release et ses scripts.", none),
            ("Un `workflow` : test, scripts / build", none),
            ("GitHub, agents, mon-agents.md, agents.md.bak", none),
        ] {
            assert_eq!(floors.named(request), found, "{request}");
        }
    }

    #[test]
    fn a_path_is_named_when_an_order_may_not_change_it() {
        let reserved = names(&[".github", "agents.md", "Scripts", ".tools"]);
        let opens = names(&[".Tools", "docs"]);
        let floors = Reach::new(reserved, &opens).keeping(&names(&["migrations"]));
        for (path, held) in [
            ("scripts/run.sh", true),
            ("crates/x/SCRIPTS/run.sh", true),
            ("docs/AGENTS.md", true),
            ("a/.github/ci.yml", true),
            ("AGENTS.md", true),
            ("my-scripts/run.sh", false),
            ("my_scripts/run.sh", false),
            (".scripts/run.sh", false),
            ("src/scripts.ts", false),
            ("src/scripts_old", false),
            ("a.github/ci.yml", false),
            (".tools/run.sh", false),
            (".tools/x/scripts/run.sh", false),
            ("a/.TOOLS/AGENTS.md", false),
            ("scripts/.tools/run.sh", true),
            (".tools.old/scripts/run.sh", true),
            (".tools/x/migrations/1.sql", true),
            (".tools/@scope/scripts/run.sh", false),
            ("pkg+.tools/scripts/run.sh", true),
        ] {
            let raw = format!(":100644 100644 a b M\0{path}\0");
            let (raised, opened) = floors.touched(&raw);
            assert_eq!(raised.is_some(), held, "{path}");
            let open = path.to_lowercase().contains(".tools/") && !held;
            assert_eq!(opened.is_some(), open, "{path}");
            let request = format!("Change {path}.");
            assert_eq!(!floors.named(&request).is_empty(), held, "{path}");
        }
        // The sign that some write before a path is no part of it.
        let none: [&str; 0] = [];
        assert_eq!(floors.named("Look at @.tools/scripts/a.sh"), none);
        // One name can be written in both places.
        let both = "Change .tools/scripts/a.sh and scripts/b.sh";
        assert_eq!(floors.named(both), ["Scripts"]);
        let raw = ":1 1 a b M\0.tools/a\0:1 1 a b M\0scripts/b\0:1 1 a b M\0docs/c\0";
        let (raised, opened) = floors.touched(raw);
        assert_eq!(
            (raised.as_deref(), opened.as_deref()),
            (Some("scripts/b"), Some(".tools/a"))
        );
    }

    #[test]
    fn allowing_unlocks_subpaths_and_names_for_threat_review_without_opening_siblings() {
        let reserved = names(&[".claude", "scripts", ".github"]);
        let floors = Reach::new(reserved, &[])
            .keeping(&names(&["migrations"]))
            .allowing(&names(&[
                ".claude/skills/verify-zendesk",
                "scripts/db",
                "scripts",
            ]));
        for (path, held, open) in [
            (".claude/skills/verify-zendesk/SKILL.md", false, true),
            (".claude/skills/verify-zendesk", false, true),
            (".claude/skills/verify-zendesk-other/SKILL.md", true, false),
            (".claude/settings.json", true, false),
            ("a/.claude/skills/verify-zendesk/SKILL.md", true, false),
            ("scripts/run.sh", false, true),
            ("sub/scripts/run.sh", false, true),
            ("scripts/db/query.sql", false, true),
            ("scripts/db/migrations/1.sql", true, false),
            ("scripts/migrations/1.sql", true, false),
            (".github/workflows/ci.yml", true, false),
        ] {
            let raw = format!(":100644 100644 a b M\0{path}\0");
            let (raised, opened) = floors.touched(&raw);
            assert_eq!(raised.is_some(), held, "raised: {path}");
            assert_eq!(opened.is_some(), open, "opened: {path}");
        }
        assert!(
            floors
                .named("Update .claude/skills/verify-zendesk. Also scripts/run.sh.")
                .is_empty()
        );
        assert_eq!(floors.named("Update .claude/settings.json"), [".claude"]);
        assert_eq!(
            floors.named("Update scripts/db/migrations/1.sql"),
            ["migrations"]
        );
    }
}
