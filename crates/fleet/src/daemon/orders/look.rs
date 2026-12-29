//! What GitHub and git say of an order's change, read in one pass. The change
//! itself is read from the local repository by commit, so no page is cut short.

use super::Orders;
use crate::daemon::reviews::ORIGIN;
use crate::daemon::threads::env_with_gh;
use crate::harness::run::{ReadCommandOptions, read_command};
use crate::json::sha256_hex;
use crate::storage::db::Order;
use crate::time::parse_ms;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::LazyLock;

const TIMEOUT_MS: u64 = 30_000;
const PAGE: u64 = 100;
const SHOWN: usize = 5;

const READ: &str = "query($owner:String!,$name:String!,$branch:String!){repository(owner:$owner,name:$name){pullRequests(headRefName:$branch,first:100,orderBy:{field:CREATED_AT,direction:DESC}){totalCount nodes{number url state isDraft isCrossRepository createdAt headRefOid baseRefName mergeCommit{oid} baseRef{target{oid} rules(first:100){totalCount nodes{type parameters{... on RequiredStatusChecksParameters{requiredStatusChecks{context integrationId}}}}} branchProtectionRule{requiredStatusChecks{context app{databaseId}}} refUpdateRule{requiredStatusCheckContexts}} commits(last:1){nodes{commit{oid statusCheckRollup{contexts(first:100){totalCount pageInfo{endCursor} nodes{... on CheckRun{name status conclusion checkSuite{app{databaseId}}} ... on StatusContext{context state}}}}}}}}}}}";
/// The checks of one PR past the first page.
const MORE: &str = "query($owner:String!,$name:String!,$number:Int!,$after:String!){repository(owner:$owner,name:$name){pullRequest(number:$number){commits(last:1){nodes{commit{oid statusCheckRollup{contexts(first:100,after:$after){totalCount pageInfo{endCursor} nodes{... on CheckRun{name status conclusion checkSuite{app{databaseId}}} ... on StatusContext{context state}}}}}}}}}}";
/// A PR with more pages of checks than this has none that is read.
const MORE_PAGES: usize = 9;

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

/// Among what a change weakens, says that Fleet could not look for all of it.
pub const UNREAD_MARKS: &str = "marks not looked for: its diff cannot be read";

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
    pub base: String,
    pub head: String,
    /// What the base branch asks for. Empty when it asks for nothing.
    pub checks: Vec<Check>,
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
    /// Where the change removes a test or keeps one from running. It proves
    /// nothing wrong: it is what the reviewer and the owner look at first.
    #[serde(default)]
    pub weakened: Vec<String>,
}

/// One entry of the answer, before git is asked.
struct Read {
    pull: Pull,
    /// The tip of the base, or the commit a merge landed on.
    onto: Onto,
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

/// Two jobs can share a name: the worst one speaks for it.
fn state_of(name: &str, app: Option<i64>, runs: &[Value]) -> CheckState {
    let same = |run: &&Value| {
        let from = run["checkSuite"]["app"]["databaseId"].as_i64();
        (run["name"] == name || run["context"] == name) && (app.is_none() || from == app)
    };
    let worst = |run: &Value| match run["conclusion"].as_str().or(run["state"].as_str()) {
        Some("SUCCESS") => CheckState::Passed,
        Some("SKIPPED" | "NEUTRAL") => CheckState::Skipped,
        None | Some("PENDING" | "EXPECTED") => CheckState::Running,
        Some(_) => CheckState::Failed,
    };
    let found: Vec<CheckState> = runs.iter().filter(same).map(worst).collect();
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

fn checks(base: &Value, commit: &Value) -> Result<Vec<Check>, String> {
    let rollup = &commit["statusCheckRollup"];
    let none = Vec::new();
    let runs = if rollup.is_null() {
        Some(&none)
    } else {
        whole(&rollup["contexts"])
    };
    Ok(required(base)?
        .into_iter()
        .map(|(name, app)| Check {
            state: runs.map_or(CheckState::Unread, |runs| state_of(&name, app, runs)),
            name,
            app,
        })
        .collect())
}

/// The PRs of one branch opened since the order began, the newest first. A fork
/// can have a branch of the same name, and earlier work can have used it: their
/// PRs are none of this order's.
fn own(answer: &Value, since: &str) -> Result<Vec<Value>, String> {
    let list = &answer["data"]["repository"]["pullRequests"];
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
fn read(now: &[Value], earlier: &[Value]) -> Result<Option<Read>, String> {
    let is = |state: &'static str| move |pr: &&Value| pr["state"] == state;
    let all = || now.iter().chain(earlier);
    let Some(pr) = all()
        .find(is("MERGED"))
        .or_else(|| now.iter().find(is("OPEN")))
        .or(now.first())
    else {
        return Ok(None);
    };
    let base = &pr["baseRef"];
    let merged = pr["state"] == "MERGED";
    // The base of a merged PR can go: what it asked for is then lost.
    if base.is_null() && !merged {
        return Err(format!("its base branch {} is gone", pr["baseRefName"]));
    }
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
    Ok(Some(Read {
        pull: Pull {
            number: pr["number"].as_i64().ok_or("GitHub gave no PR number")?,
            url: text(&pr["url"])?,
            state: text(&pr["state"])?,
            draft: pr["isDraft"] == true,
            open: all().filter(is("OPEN")).count(),
            base: text(&pr["baseRefName"])?,
            checks: if base.is_null() {
                Vec::new()
            } else {
                checks(base, commit)?
            },
            head,
            behind: true,
            fork: String::new(),
            change: String::new(),
            raised: None,
            weakened: Vec::new(),
        },
        onto,
    }))
}

/// Each file of `git diff-tree --raw -z`: a header, then its path.
fn files(raw: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut parts = raw.split('\0');
    std::iter::from_fn(move || Some((parts.next()?, parts.next()?)))
}

/// What says two changes are the same. An added archive of a plan is left out:
/// it is written once the rest is read. A link of that name is no archive.
fn print(raw: &str) -> String {
    let kept: Vec<String> = files(raw)
        .filter(|(header, path)| {
            let archive = path.starts_with("docs/plan/") && path.ends_with(".md");
            let added = header.starts_with(":000000 100644 ") && header.ends_with(" A");
            !(archive && added)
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

/// The first of `raw`'s paths with a part that `floors` names, whatever its case.
fn raised(raw: &str, floors: &[String]) -> Option<String> {
    let floors: Vec<String> = floors.iter().map(|floor| floor.to_lowercase()).collect();
    files(raw)
        .map(|(_, path)| path)
        .find(|path| {
            path.split('/')
                .any(|part| floors.contains(&part.to_lowercase()))
        })
        .map(str::to_string)
}

impl Orders {
    pub(super) async fn git(&self, repo: &str, args: &[&str]) -> Result<String, String> {
        let args: Vec<String> = ["-C", repo]
            .iter()
            .chain(args)
            .map(ToString::to_string)
            .collect();
        read_command(&self.git, &args, TIMEOUT_MS, None).await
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

    async fn ask(&self, gh: &str, query: &str, fields: &[&str]) -> Result<Value, String> {
        let mut args = vec!["api".to_string(), "graphql".into()];
        args.extend(fields.iter().map(ToString::to_string));
        args.extend(["--hostname".into(), "github.com".into()]);
        args.extend(["-f".into(), format!("query={query}")]);
        let options = ReadCommandOptions {
            health: self.storage.health_recorder(),
            env: Some(env_with_gh()),
            ..ReadCommandOptions::default()
        };
        let answer = read_command(gh, &args, TIMEOUT_MS, Some(&options)).await;
        let answer = crate::daemon::gh::checked(answer, |line| (self.log)(line))?;
        serde_json::from_str(&answer).map_err(|error| error.to_string())
    }

    /// Adds the checks of a PR that its first page left out. One that cannot be read
    /// leaves the list short, and a short list proves nothing.
    async fn complete(&self, gh: &str, owner: &str, name: &str, pr: &mut Value) {
        let number = format!("number={}", pr["number"]);
        for _ in 0..MORE_PAGES {
            let commit = &mut pr["commits"]["nodes"][0]["commit"];
            let contexts = &commit["statusCheckRollup"]["contexts"];
            let Some(after) = contexts["pageInfo"]["endCursor"].as_str() else {
                return;
            };
            if whole(contexts).is_some() {
                return;
            }
            let after = format!("after={after}");
            let fields = ["-F", &number, "-f", &after, "-f", owner, "-f", name];
            let Ok(answer) = self.ask(gh, MORE, &fields).await else {
                return;
            };
            let next =
                &answer["data"]["repository"]["pullRequest"]["commits"]["nodes"][0]["commit"];
            let page = &next["statusCheckRollup"]["contexts"];
            let (true, Some(more)) = (next["oid"] == commit["oid"], page["nodes"].as_array())
            else {
                return;
            };
            let known = &mut commit["statusCheckRollup"]["contexts"];
            known["totalCount"] = page["totalCount"].clone();
            known["pageInfo"] = page["pageInfo"].clone();
            if let Some(nodes) = known["nodes"].as_array_mut() {
                nodes.extend(more.iter().cloned());
            }
        }
    }

    /// The order's PR as it stands, none when its branches have none.
    pub(super) async fn look(
        &self,
        order: &Order,
        floors: &[String],
    ) -> Result<Option<Pull>, String> {
        let gh = self.gh.as_deref().ok_or("no [binaries] gh in fleet.toml")?;
        let repo = &order.repo;
        let origin = self.git(repo, &["remote", "get-url", "origin"]).await?;
        let slug = ORIGIN
            .captures(origin.trim())
            .ok_or_else(|| format!("{repo} has no GitHub origin"))?[1]
            .to_string();
        let (owner, name) = slug.split_once('/').unwrap_or_default();
        let (owner, name) = (format!("owner={owner}"), format!("name={name}"));
        let (mut now, mut earlier, mut unread) = (Vec::new(), Vec::new(), None);
        for branch in &order.branches {
            let on = format!("branch={branch}");
            let answer = self
                .ask(gh, READ, &["-f", &on, "-f", &owner, "-f", &name])
                .await;
            let mut prs = answer.and_then(|answer| own(&answer, &order.created_at));
            for pr in prs.iter_mut().flatten() {
                self.complete(gh, &owner, &name, pr).await;
            }
            match prs {
                Ok(prs) if order.branch.as_ref() == Some(branch) => now = prs,
                Ok(prs) => earlier.extend(prs),
                Err(why) => unread = Some(why),
            }
        }
        let found = read(&now, &earlier)?;
        // A merge is final, whatever another branch would have said.
        if let Some(why) = unread
            && found
                .as_ref()
                .is_none_or(|found| found.pull.state != "MERGED")
        {
            return Err(why);
        }
        let Some(Read { mut pull, onto }) = found else {
            return Ok(None);
        };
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
        pull.change = print(&raw);
        pull.fork = fork.to_string();
        pull.raised = raised(&raw, floors);
        pull.weakened = match super::seen(order) {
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
        Ok(Some(pull))
    }
}

#[cfg(test)]
mod tests {
    use super::weakened;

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
}
