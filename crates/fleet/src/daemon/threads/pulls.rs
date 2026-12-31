//! How a thread's PR is asked to GitHub: alone, or with every other due one.

use super::*;

/// One read costs one command and one rate-limit point up to this many PRs,
/// and stays far under the output limit of a command.
pub(super) const PRS_PER_READ: usize = 40;
const PAGE: usize = 100;

/// The thread as it was when its PR was asked.
pub(super) struct PrReading {
    pub(super) current: ThreadRecord,
    pub(super) awake_now: bool,
    pub(super) cwd: String,
    pub(super) read_at: String,
    target: Option<String>,
}

impl PrReading {
    /// Whether both were taken of the same thread in the same state.
    pub(super) fn same_as(&self, other: &Self) -> bool {
        self.current == other.current
            && self.awake_now == other.awake_now
            && self.cwd == other.cwd
            && self.target == other.target
    }
}

/// What GitHub can be asked without a checkout.
pub(super) struct KnownPr {
    pub(super) branch: String,
    /// Where `gh` would look for the branch, None for a PR assigned by its address.
    pub(super) checkout: Option<String>,
    repo: String,
    /// None for a branch that had no PR.
    number: Option<i64>,
}

/// The repository `gh` chooses, from what `git remote -v` and the
/// `gh-resolved` settings say. Its rules between several repositories depend on
/// names, logins and SSH settings, so only `gh` can tell unless there is just one.
fn only_repository(remotes: &str, resolved: &str) -> Option<String> {
    // `gh` needs `ssh` to know that `ssh.github.com` is GitHub, else it drops it.
    if !resolved.is_empty() || remotes.contains("ssh.github.com") {
        return None;
    }
    // Git can add the filter of a partial clone after `(fetch)`.
    let mut repositories = remotes.lines().map(|line| {
        let (_, address) = line.split_once('\t')?;
        let url = address.split_once(" (").map_or(address, |(url, _)| url);
        Some(GITHUB_ORIGIN.captures(url.trim())?[1].to_lowercase())
    });
    let first = repositories.next()??;
    repositories
        .all(|other| other.as_ref() == Some(&first))
        .then_some(first)
}

impl Threads {
    pub(super) fn pr_reading(&self, thread: &ThreadRecord) -> CallResult<PrReading> {
        let current = self
            .storage
            .thread(&thread.id)?
            .unwrap_or_else(|| thread.clone());
        let open = self.open_session(&current)?;
        let awake_now = match &open {
            None => false,
            Some(_) if current.state == ThreadState::Sleeping => false,
            Some(open) => !self
                .storage
                .pending_wakes(&thread.id)?
                .iter()
                .any(|wake| wake.session_id.as_deref() == Some(open.id.as_str())),
        };
        Ok(PrReading {
            current,
            awake_now,
            cwd: gh_cwd(thread),
            read_at: iso_string(now_ms()),
            target: self.storage.thread_pr_target(&thread.id)?,
        })
    }

    /// The PR to ask with others, None when only a read from the checkout can
    /// tell which PR it is.
    pub(super) fn known_pr(&self, thread: &ThreadRecord) -> CallResult<Option<KnownPr>> {
        let Some(branch) = thread.branch.clone() else {
            return Ok(None);
        };
        let target = self.storage.thread_pr_target(&thread.id)?;
        let checkout = match target {
            Some(_) => None,
            None => Some(gh_cwd(thread)),
        };
        let open = thread.pr.as_ref().filter(|pr| pr.state == PrState::Open);
        let url = target.or_else(|| open.map(|pr| pr.url.clone()));
        Ok(url.and_then(|url| match pr_ref(&url)? {
            (number, Some(repo)) => Some(KnownPr {
                branch,
                checkout,
                repo,
                number: Some(number),
            }),
            _ => None,
        }))
    }

    /// The branch of a thread without a PR, None when only a read from the
    /// checkout can tell which branch and repository to ask for.
    pub(super) async fn bare_branch(&self, thread: &ThreadRecord) -> CallResult<Option<KnownPr>> {
        let Some(branch) = thread.branch.clone() else {
            return Ok(None);
        };
        if thread.pr.is_some()
            || self.storage.thread_pr_target(&thread.id)?.is_some()
            || self.head_branch(&thread.dir).await.as_ref() != Some(&branch)
        {
            return Ok(None);
        }
        let repo = self.followed_from(&thread.dir).await;
        Ok(repo.map(|repo| KnownPr {
            branch,
            checkout: Some(thread.dir.clone()),
            repo,
            number: None,
        }))
    }

    /// Where `gh` looks for a branch when it runs in a checkout, None when only
    /// `gh` can tell.
    async fn followed_from(&self, checkout: &str) -> Option<String> {
        if ["GH_REPO", "GH_HOST"].map(std::env::var_os) != [None, None] {
            return None;
        }
        // Git applies its own `insteadOf` rules to the addresses it lists here, and
        // `gh` takes the Git of the `PATH`, whose settings can differ from Fleet's.
        let remotes = ["-C", checkout, "remote", "-v"];
        // Without this setting Git answers nothing and fails.
        let resolved = ["-C", checkout, "config", "--get-regexp", r"\.gh-resolved$"];
        let (remotes, resolved) = tokio::join!(
            self.git_with("git", &remotes),
            self.git_with("git", &resolved)
        );
        only_repository(&remotes.ok()?, &resolved.unwrap_or_default())
    }

    /// Whether `gh`, run in the checkout, would still look for the PR's branch
    /// in the PR's repository. Without a PR, a checkout on another branch can
    /// have one there.
    pub(super) async fn still_followed(&self, pull: &KnownPr) -> bool {
        let Some(checkout) = &pull.checkout else {
            return true;
        };
        let on_branch = async {
            pull.number.is_some() || self.head_branch(checkout).await.as_ref() == Some(&pull.branch)
        };
        let (on_branch, repo) = tokio::join!(on_branch, self.followed_from(checkout));
        on_branch && repo.is_some_and(|repo| repo.eq_ignore_ascii_case(&pull.repo))
    }

    pub(super) async fn ask_alone(
        &self,
        branch: &str,
        reading: &PrReading,
        gh: &str,
    ) -> Result<Option<GhPr>, String> {
        let fields = if reading.awake_now {
            PR_FIELDS
        } else {
            WAKE_FIELDS
        };
        match &reading.target {
            Some(url) => {
                let fields = format!("{fields},headRefName");
                let args = ["pr", "view", url, "--json", &fields];
                let output = self.gh_read(gh, &args, &reading.cwd).await?;
                let value = serde_json::from_str(&output).map_err(|error| error.to_string())?;
                assigned_pr(&value, url, branch)
            }
            None => {
                let args = [
                    "pr", "list", "--head", branch, "--state", "all", "--json", fields, "--limit",
                    "100",
                ];
                thread_pr(&self.gh_read(gh, &args, &reading.cwd).await?)
            }
        }
    }

    /// The open PRs of `group`, or that a branch still has none, open or not.
    /// None for a thread this answer does not settle: it is then asked alone.
    /// A PR that is no longer open is one of these, since it ends its thread
    /// and could be reopened before the turn of the thread.
    pub(super) async fn ask_together(
        &self,
        group: &[(ThreadRecord, KnownPr)],
        readings: &[PrReading],
        gh: &str,
    ) -> Result<Vec<Option<Option<GhPr>>>, String> {
        let asked = group.iter().zip(readings).enumerate();
        let selections: Vec<String> = asked
            .map(|(index, ((_, known), reading))| selection(index, known, reading))
            .collect();
        let query = format!("query=query {{ {} }}", selections.join(" "));
        let args = ["api", "graphql", "--hostname", "github.com", "-f", &query];
        // The PRs are asked by address, so any directory that still exists will do.
        let cwds = || readings.iter().map(|reading| &*reading.cwd);
        let cwd = cwds()
            .find(|cwd| std::path::Path::new(cwd).is_dir())
            .unwrap_or(&readings[0].cwd);
        // `gh` fails when one PR is missing, and still prints the others.
        let read = self.gh_read_or_partial(gh, &args, cwd).await;
        let (output, error) = match read {
            Ok(output) => (output, None),
            Err((error, partial)) => (partial, Some(error)),
        };
        let answer: Value = match serde_json::from_str(&output) {
            Ok(answer) => answer,
            Err(unread) => return Err(error.unwrap_or(unread.to_string())),
        };
        let errors = answer["errors"].as_array().into_iter().flatten();
        let refused: Vec<_> = errors.map(|error| error["path"][0].as_str()).collect();
        if !answer["data"].is_object() || refused.contains(&None) {
            return Err(error.unwrap_or("GitHub refused the whole query".into()));
        }
        let asked = group.iter().zip(readings).enumerate();
        Ok(asked
            .map(|(index, ((_, known), reading))| {
                let alias = format!("t{index}");
                if refused.contains(&Some(&alias)) {
                    return None;
                }
                let repository = &answer["data"][alias];
                let Some(number) = known.number else {
                    return (repository["pullRequests"]["totalCount"] == 0).then_some(None);
                };
                let pr = as_gh_prints(&repository["pullRequest"], reading.awake_now)?;
                let found = match &reading.target {
                    Some(url) => assigned_pr(&pr, url, &known.branch),
                    None if newest_on_branch(&repository["pullRequests"])? == number => {
                        thread_pr(&json!([pr]).to_string())
                    }
                    None => return None,
                };
                let checks = |pr: &GhPr| pr.status_check_rollup.clone().unwrap_or_default();
                found
                    .ok()
                    .flatten()
                    .filter(|pr| pr.state == PrState::Open)
                    .filter(|pr| checks(pr).iter().all(GhCheck::has_observation))
                    .map(Some)
            })
            .collect())
    }
}

/// The worktree of the thread, or its repository once the worktree is gone.
fn gh_cwd(thread: &ThreadRecord) -> String {
    match &thread.repo {
        Some(repo) if !std::path::Path::new(&thread.dir).exists() => repo.clone(),
        _ => thread.dir.clone(),
    }
}

fn selection(index: usize, known: &KnownPr, reading: &PrReading) -> String {
    let (owner, name) = known.repo.split_once('/').unwrap_or_default();
    let (owner, name, branch) = (json!(owner), json!(name), json!(known.branch));
    let Some(number) = known.number else {
        return format!(
            "t{index}: repository(owner: {owner}, name: {name}) {{ pullRequests(headRefName: {branch}, states: [OPEN, CLOSED, MERGED], first: 1) {{ totalCount }} }}"
        );
    };
    let wake = if reading.awake_now {
        String::new()
    } else {
        format!(
            "isDraft author {{ login }} reviews(first: {PAGE}) {{ totalCount nodes {{ id author {{ login }} state submittedAt body }} }}"
        )
    };
    let siblings = if reading.target.is_some() {
        String::new()
    } else {
        format!(
            "pullRequests(headRefName: {branch}, states: [OPEN, CLOSED, MERGED], first: {PAGE}) {{ totalCount nodes {{ number isCrossRepository }} }}"
        )
    };
    format!(
        "t{index}: repository(owner: {owner}, name: {name}) {{ pullRequest(number: {number}) {{ number url state headRefOid headRefName isCrossRepository reviewDecision {wake} commits(last: 1) {{ nodes {{ commit {{ statusCheckRollup {{ contexts(first: {PAGE}) {{ totalCount nodes {{ ... on CheckRun {{ name status conclusion completedAt }} ... on StatusContext {{ context state }} }} }} }} }} }} }} }} {siblings} }}"
    )
}

/// Every node of a connection, or None when the page does not hold them all.
fn whole(connection: &Value) -> Option<&Vec<Value>> {
    let nodes = connection["nodes"].as_array()?;
    (connection["totalCount"].as_u64()? == nodes.len() as u64).then_some(nodes)
}

fn newest_on_branch(connection: &Value) -> Option<i64> {
    whole(connection)?
        .iter()
        .filter(|pr| pr["isCrossRepository"] == false)
        .filter_map(|pr| pr["number"].as_i64())
        .max()
}

/// A GraphQL pull request in the shape of `gh pr view --json`. None when it
/// lacks something `gh` always prints.
fn as_gh_prints(pull: &Value, awake: bool) -> Option<Value> {
    let mut pr = pull.as_object()?.clone();
    let mut asked = vec![
        "number",
        "url",
        "state",
        "headRefOid",
        "headRefName",
        "isCrossRepository",
    ];
    if !awake {
        asked.extend(["isDraft", "author"]);
    }
    if asked.iter().any(|field| pull[field].is_null()) {
        return None;
    }
    let commits = pr.remove("commits")?;
    let rollup = commits.pointer("/nodes/0/commit/statusCheckRollup")?;
    let checks = if rollup.is_null() {
        json!([])
    } else {
        json!(whole(&rollup["contexts"])?)
    };
    pr.insert("statusCheckRollup".into(), checks);
    if !awake {
        let reviews = json!(whole(pr.get("reviews")?)?);
        pr.insert("reviews".into(), reviews);
    }
    Some(Value::Object(pr))
}

/// Whether both reads ask for the same thing. A check that ends well while others
/// run asks for nothing. For no decision, `gh` prints an empty text and GitHub's
/// API answers null.
pub(super) fn same_answer(one: &GhPr, other: &GhPr) -> bool {
    let checks = |pr: &GhPr| {
        let stopped = failed_where(pr, |why| why == "CANCELLED");
        (waiting_of(pr), failed_where(pr, |_| true), stopped)
    };
    let rest = |pr: &GhPr| GhPr {
        review_decision: pr.review_decision.clone().filter(|text| !text.is_empty()),
        status_check_rollup: None,
        ..pr.clone()
    };
    checks(one) == checks(other) && rest(one) == rest(other)
}

/// The PR `url` names, when it is still the one of `branch`.
fn assigned_pr(value: &Value, url: &str, branch: &str) -> Result<Option<GhPr>, String> {
    let mut issues = Issues(Vec::new());
    let pr = parse_pr(&mut issues, "", value);
    if !issues.0.is_empty() {
        return Err(format!("unexpected gh output: {}", prettify(&issues)));
    }
    let pr = pr.ok_or_else(|| "missing assigned PR".to_string())?;
    if pr
        .status_check_rollup
        .iter()
        .flatten()
        .any(|check| !check.has_observation())
    {
        return Err("assigned PR contains a check without an observed state".into());
    }
    if !pr.is_cross_repository
        && pr.url.eq_ignore_ascii_case(url)
        && pr_ref(url).is_some_and(|(number, _)| number == pr.number)
        && value["headRefName"].as_str() == Some(branch)
    {
        Ok(Some(pr))
    } else {
        Err("assigned PR identity or branch changed".into())
    }
}
