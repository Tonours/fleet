//! The PR of an order through GitHub's REST API, while its GraphQL one is over its
//! limit. Each answer is put in the shape of the GraphQL one, so that the same rules
//! read both. What REST leaves out is an error: nothing is taken as read.

use super::Orders;
use super::look::{MORE_PAGES, PAGE, Unread};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// The app of GitHub Actions, whose checks each belong to the run of a workflow.
const ACTIONS: &str = "github-actions";
/// The events whose runs GraphQL counts among the checks of a commit. REST lists the
/// others too, such as a workflow that answers a comment: one of these must not pass
/// for a check of the same name. Nor does a job started by hand count, a failed one that
/// shares its name included: the rollup of `vercel/next.js` at `0f0e9e5657bd` leaves out
/// the one of run 51074516035. A called workflow needs no entry: its jobs belong to the
/// run of the one that calls it, under the event of that one.
const COUNTED: [&str; 5] = [
    "merge_group",
    "pull_request",
    "pull_request_review",
    "pull_request_target",
    "push",
];

/// The run of a workflow behind each suite of a commit.
type Turns = HashMap<i64, Value>;

pub(super) struct Rest<'a> {
    orders: &'a Orders,
    gh: &'a str,
    /// As GitHub names it now: it filters by the owner's name, and says nothing of
    /// an old one.
    slug: String,
    owner: String,
    pub main: String,
    /// Whether GraphQL would show the classic protection of a branch.
    admin: bool,
}

fn lacks(what: &str) -> Unread {
    Unread::later(format!("GitHub's REST API gave no {what}"))
}

/// What is gone, or what this login may not see: GraphQL has no other answer.
fn missing(unread: Unread) -> Unread {
    if unread.why.contains("(HTTP 404)") {
        return Unread::sure(unread.why);
    }
    unread
}

fn encoded(part: &str) -> String {
    let plain = |byte: &u8| byte.is_ascii_alphanumeric() || b"-._~".contains(byte);
    let one = |byte: u8| match byte {
        byte if plain(&byte) => char::from(byte).to_string(),
        byte => format!("%{byte:02X}"),
    };
    part.bytes().map(one).collect()
}

/// A word as GraphQL writes it, null when there is none.
fn upper(word: &Value) -> Value {
    json!(word.as_str().map(str::to_uppercase))
}

/// A page that is full can have a next one, which is not asked for.
fn one_page(nodes: Vec<Value>) -> Value {
    let total = nodes.len() + usize::from(nodes.len() as u64 >= PAGE);
    json!({ "totalCount": total, "nodes": nodes })
}

/// A PR of `branch`, without its base and its checks. A filter that GitHub did not
/// apply lists the ones of other branches.
fn pr(told: &Value, branch: &str) -> Option<Value> {
    let (head, base) = (&told["head"], &told["base"]);
    if head["ref"] != branch {
        return None;
    }
    let state = match told["state"].as_str()? {
        _ if told.get("merged_at")?.is_string() => "MERGED",
        "open" => "OPEN",
        "closed" => "CLOSED",
        _ => return None,
    };
    Some(json!({
        "number": told["number"].as_i64()?,
        "url": told["html_url"].as_str()?,
        "state": state,
        "isDraft": told["draft"].as_bool()?,
        // A list of PRs leaves it out.
        "mergeable": "UNKNOWN",
        // The repository of a fork can be gone.
        "isCrossRepository": head["repo"]["id"].as_i64() != Some(base["repo"]["id"].as_i64()?),
        "createdAt": told["created_at"].as_str()?,
        "headRefName": branch,
        "headRefOid": head["sha"].as_str()?,
        "baseRefName": base["ref"].as_str()?,
        "mergeCommit": { "oid": told["merge_commit_sha"] },
    }))
}

/// The app that a check must come from, null for any. Another word is no answer.
fn app(told: &Value) -> Option<&Value> {
    (told.is_null() || told.is_i64()).then_some(told)
}

fn rule(told: &Value) -> Option<Value> {
    let kind = told["type"].as_str()?;
    if kind != "required_status_checks" {
        return Some(json!({ "type": kind, "parameters": {} }));
    }
    let asked = told["parameters"]["required_status_checks"].as_array()?;
    let checks = asked.iter().map(|check| {
        let name = check["context"].as_str()?;
        // GitHub leaves it out of a rule that takes the check from any app, and gives it
        // to a login that can only read: `grafana/grafana` has one of each.
        let app = app(check.get("integration_id").unwrap_or(&Value::Null))?;
        Some(json!({ "context": name, "integrationId": app }))
    });
    let checks: Vec<Value> = checks.collect::<Option<_>>()?;
    Some(json!({ "type": kind, "parameters": { "requiredStatusChecks": checks } }))
}

/// What the classic protection of a branch asks for: the rule itself for an
/// administrator, and the names alone for anyone else, as GraphQL shows them. GitHub may
/// leave its checks out when it requires none. Its schema leaves `enabled` optional too: a
/// branch that says it is not protected needs no more.
fn protection(branch: &Value, admin: bool) -> Option<(Value, Value)> {
    let told = &branch["protection"];
    let untold = (told.is_null() || told.is_object()) && told["enabled"].is_null();
    let bare = untold && branch["protected"] == false;
    if bare || !told["enabled"].as_bool()? {
        return Some((Value::Null, Value::Null));
    }
    let none = json!({ "contexts": [], "checks": [] });
    let asked = match &told["required_status_checks"] {
        Value::Null => &none,
        asked => asked,
    };
    let names = asked["contexts"].as_array()?;
    if !admin {
        let rule = json!({ "requiredStatusCheckContexts": names });
        return Some((Value::Null, rule));
    }
    let checks = asked["checks"].as_array()?;
    let known = |name: &Value| checks.iter().any(|check| check["context"] == *name);
    if !names.iter().all(known) {
        return None;
    }
    let checks = checks.iter().map(|check| {
        let app = json!({ "databaseId": app(check.get("app_id")?)? });
        Some(json!({ "context": check["context"], "app": app }))
    });
    let checks: Vec<Value> = checks.collect::<Option<_>>()?;
    Some((json!({ "requiredStatusChecks": checks }), Value::Null))
}

fn turn(told: &Value) -> Option<(i64, Value)> {
    let name = told["name"].as_str().or(told["path"].as_str())?;
    let turn = json!({
        "runNumber": told["run_number"].as_i64()?,
        "event": told["event"].as_str()?,
        "workflow": { "databaseId": told["workflow_id"].as_i64()?, "name": name },
    });
    Some((told["check_suite_id"].as_i64()?, turn))
}

/// The run of a workflow that a suite is of, none for the suite of another app.
fn turn_of<'a>(turns: &'a Turns, suite: i64, app: &Value) -> Option<Option<&'a Value>> {
    let turn = turns.get(&suite);
    (turn.is_some() || app["slug"] != ACTIONS).then_some(turn)
}

/// A check run, or nothing when GraphQL would leave it out.
fn run(told: &Value, turns: &Turns) -> Option<Option<Value>> {
    let (suite, app) = (told["check_suite"]["id"].as_i64()?, &told["app"]);
    let event = turn_of(turns, suite, app)?.and_then(|turn| turn["event"].as_str());
    if event.is_some_and(|event| !COUNTED.contains(&event)) {
        return Some(None);
    }
    Some(Some(json!({
        "name": told["name"].as_str()?,
        "status": upper(&told["status"]),
        "conclusion": upper(told.get("conclusion")?),
        "checkSuite": { "databaseId": suite, "app": { "databaseId": app["id"].as_i64()? } },
    })))
}

fn suite(told: &Value, turns: &Turns) -> Option<Value> {
    let (id, app) = (told["id"].as_i64()?, &told["app"]);
    Some(json!({
        "databaseId": id,
        "status": told["status"].as_str()?.to_uppercase(),
        "conclusion": upper(told.get("conclusion")?),
        "app": { "databaseId": app["id"].as_i64()? },
        "workflowRun": turn_of(turns, id, app)?,
    }))
}

async fn get(orders: &Orders, gh: &str, slug: &str, place: &str) -> Result<Value, Unread> {
    let read = orders.api(gh, vec![format!("repos/{slug}{place}")]).await;
    read.map_err(Unread::or_later)
}

/// The commit that a branch is at, with all that GitHub says of it. None once it is gone,
/// or has another name: GitHub answers with the new branch for one that was renamed, and
/// GraphQL has null. An open PR follows its base to the new name.
async fn tip(
    orders: &Orders,
    gh: &str,
    slug: &str,
    branch: &str,
) -> Result<Option<(String, Value)>, Unread> {
    let place = format!("/branches/{}", encoded(branch));
    let told = match get(orders, gh, slug, &place).await {
        Err(error) if error.why.contains("(HTTP 404)") => return Ok(None),
        told => told?,
    };
    let read = told["name"].as_str().zip(told["commit"]["sha"].as_str());
    let (name, tip) = read.ok_or_else(|| lacks("base branch"))?;
    let tip = (name == branch).then(|| tip.to_string());
    Ok(tip.map(|tip| (tip, told)))
}

impl<'a> Rest<'a> {
    pub async fn open(orders: &'a Orders, gh: &'a str, slug: &str) -> Result<Self, Unread> {
        let mut rest = Self {
            orders,
            gh,
            slug: slug.into(),
            owner: String::new(),
            main: String::new(),
            admin: false,
        };
        let repo = rest.get("").await.map_err(missing)?;
        let word = |value: &Value| value.as_str().map(str::to_string);
        let named = word(&repo["full_name"]).zip(word(&repo["owner"]["login"]));
        let named = named.zip(word(&repo["default_branch"]));
        let ((slug, owner), main) = named.ok_or_else(|| lacks("name of the repository"))?;
        // Without a word on it, a rule could be missed.
        let admin = repo["permissions"]["admin"].as_bool();
        rest.admin = admin.ok_or_else(|| lacks("rights on the repository"))?;
        (rest.slug, rest.owner, rest.main) = (slug, owner, main);
        Ok(rest)
    }

    async fn get(&self, place: &str) -> Result<Value, Unread> {
        get(self.orders, self.gh, &self.slug, place).await
    }

    /// Every entry of a list that says how many it has.
    async fn all(&self, place: &str, key: &str) -> Result<Vec<Value>, Unread> {
        let (mut found, mut known, mut total) = (Vec::new(), HashSet::new(), 0);
        for page in 1..=MORE_PAGES + 1 {
            let place = format!("{place}per_page={PAGE}&page={page}");
            let answer = self.get(&place).await?;
            let told = answer["total_count"].as_u64().zip(answer[key].as_array());
            let (count, nodes) = told.ok_or_else(|| lacks(key))?;
            total = count;
            // A list that grows meanwhile shows an entry again on the next page.
            let new = |node: &&Value| node["id"].as_i64().is_none_or(|id| known.insert(id));
            found.extend(nodes.iter().filter(new).cloned());
            if nodes.is_empty() || found.len() as u64 >= total {
                break;
            }
        }
        if found.len() as u64 != total {
            let read = format!("full list of {key}: {} of {total}", found.len());
            return Err(lacks(&read));
        }
        Ok(found)
    }

    /// The PRs of a branch, the newest first, without their bases and their checks.
    pub async fn prs(&self, branch: &str) -> Result<Value, Unread> {
        let head = encoded(&format!("{}:{branch}", self.owner));
        let place =
            format!("/pulls?state=all&sort=created&direction=desc&per_page={PAGE}&head={head}");
        // Only a repository that is gone has no list of PRs. Other paths also miss a branch.
        let answer = self.get(&place).await.map_err(missing)?;
        let told = answer.as_array().into_iter().flatten();
        let prs: Option<Vec<Value>> = told.map(|told| pr(told, branch)).collect();
        let prs = prs.filter(|_| answer.is_array());
        Ok(one_page(prs.ok_or_else(|| lacks("list of PRs"))?))
    }

    /// A branch that PRs go to, and what it asks of them. Null once it is gone.
    pub async fn base(&self, branch: &str) -> Result<Value, Unread> {
        let Some((tip, told)) = tip(self.orders, self.gh, &self.slug, branch).await? else {
            return Ok(Value::Null);
        };
        let guarded = protection(&told, self.admin);
        let (rule, names) = guarded.ok_or_else(|| lacks("protection of the base"))?;
        let place = format!("/rules/branches/{}?per_page={PAGE}", encoded(branch));
        let answer = self.get(&place).await?;
        let rules: Option<Vec<Value>> = answer
            .as_array()
            .into_iter()
            .flatten()
            .map(self::rule)
            .collect();
        let rules = rules.filter(|_| answer.is_array());
        Ok(json!({
            "name": branch,
            "target": { "oid": tip },
            "rules": one_page(rules.ok_or_else(|| lacks("rules of the base"))?),
            "branchProtectionRule": rule,
            "refUpdateRule": names,
        }))
    }

    /// A commit with every check that reported on it, and the workflows that ran.
    pub async fn commit(&self, head: &str) -> Result<(Value, Turns), Unread> {
        let place = format!("/commits/{head}/check-runs?filter=latest&");
        let runs = self.all(&place, "check_runs").await?;
        let place = format!("/commits/{head}/status?");
        let statuses = self.all(&place, "statuses").await?;
        let place = format!("/actions/runs?head_sha={head}&");
        let turns = self.all(&place, "workflow_runs").await?;
        let turns: Option<Turns> = turns.iter().map(turn).collect();
        let turns = turns.ok_or_else(|| lacks("event of a workflow run"))?;
        let runs: Option<Vec<Option<Value>>> = runs.iter().map(|told| run(told, &turns)).collect();
        let runs = runs.ok_or_else(|| lacks("workflow run of a check"))?;
        let mut nodes: Vec<Value> = runs.into_iter().flatten().collect();
        for told in &statuses {
            let named = told["context"].as_str().zip(told["state"].as_str());
            let (name, state) = named.ok_or_else(|| lacks("state of a check"))?;
            nodes.push(json!({ "context": name, "state": state.to_uppercase() }));
        }
        let contexts = json!({ "totalCount": nodes.len(), "nodes": nodes });
        let rollup = json!({ "contexts": contexts });
        Ok((json!({ "oid": head, "statusCheckRollup": rollup }), turns))
    }

    /// The suites of a commit, asked only when they say more of its checks.
    pub async fn suites(&self, head: &str, turns: &Turns) -> Result<Vec<Value>, Unread> {
        let place = format!("/commits/{head}/check-suites?");
        let suites = self.all(&place, "check_suites").await?;
        let suites: Option<Vec<Value>> = suites.iter().map(|told| suite(told, turns)).collect();
        suites.ok_or_else(|| lacks("workflow run of a suite"))
    }
}

/// What GitHub itself answered on 2027-01-01 to a login that can only read, through both
/// APIs at the same moment, less the fields that are not read here.
#[cfg(test)]
mod tests {
    use super::{Turns, protection, rule, run, turn};
    use serde_json::{Value, json};

    /// The `main` of `grafana/grafana`: `policy-bot` must come from one app, and
    /// `license/cla` can come from any. REST leaves the app out where GraphQL has null,
    /// and there alone.
    #[test]
    fn a_rule_names_its_app_to_a_login_that_can_only_read() {
        let rest = json!({"type": "required_status_checks", "ruleset_id": 8549069,
            "parameters": {"required_status_checks": [
                {"context": "policy-bot", "integration_id": 3306711},
                {"context": "license/cla"}]}});
        let graph = json!([{"context": "policy-bot", "integrationId": 3306711},
            {"context": "license/cla", "integrationId": null}]);
        let read = rule(&rest).expect("a rule");
        assert_eq!(read["parameters"]["requiredStatusChecks"], graph);
    }

    /// The `main` of `Tonours/fleet`, which rulesets alone protect, and the one of
    /// `grafana/grafana`, which has a classic protection too. Both say `protected`. The
    /// `master` of `octocat/Hello-World` does not, and GitHub gives its `protection` all the
    /// same: 9 such branches of 3 repositories have it, `enabled` being false.
    #[test]
    fn a_branch_says_whether_it_has_a_classic_protection() {
        for (protected, enabled, names) in [
            (true, false, Value::Null),
            (true, true, json!({"requiredStatusCheckContexts": []})),
            (false, false, Value::Null),
        ] {
            let rest = json!({"protected": protected, "protection": {"enabled": enabled,
                "required_status_checks":
                    {"enforcement_level": "off", "contexts": [], "checks": []}}});
            let read = protection(&rest, false);
            assert_eq!(read, Some((Value::Null, names)));
        }
    }

    /// The schema of GitHub leaves the checks of a protection optional.
    #[test]
    fn a_protection_without_checks_requires_none_and_one_that_makes_no_sense_is_unread() {
        let names = json!({"requiredStatusCheckContexts": []});
        let rule = json!({"requiredStatusChecks": []});
        for told in [
            json!({"enabled": true}),
            json!({"enabled": true, "required_status_checks": null}),
        ] {
            let told = json!({"protected": true, "protection": told});
            let read = protection(&told, false);
            assert_eq!(read, Some((Value::Null, names.clone())));
            let read = protection(&told, true);
            assert_eq!(read, Some((rule.clone(), Value::Null)));
        }
        for asked in [
            json!({}),
            json!([]),
            json!({"contexts": null}),
            json!(false),
        ] {
            let told = json!({"protection": {"enabled": true, "required_status_checks": asked}});
            for admin in [false, true] {
                assert_eq!(protection(&told, admin), None, "{told}");
            }
        }
        // Only a branch that says it is not protected needs no word on its protection.
        for short in [
            json!({}),
            json!({"protection": null}),
            json!({"protection": {}}),
        ] {
            for (protected, read) in [
                (json!(false), Some((Value::Null, Value::Null))),
                (json!(true), None),
                (json!(null), None),
            ] {
                let mut told = short.clone();
                told["protected"] = protected;
                assert_eq!(protection(&told, false), read, "{told}");
                assert_eq!(protection(&told, true), read, "{told}");
            }
            assert_eq!(protection(&short, false), None, "{short}");
        }
        let odd = json!({"protected": false, "protection": "x"});
        assert_eq!(protection(&odd, false), None);
    }

    /// `vercel/next.js` at `421ead18dfc9766c7f235262f57fbeb2cfa4ec8e`, the head of a PR to
    /// `canary`, whose rules require `thank you, build`. The job started by hand failed,
    /// and the one of the PR passed. The rollup of GraphQL has 72 entries, of which one
    /// has that name.
    #[test]
    fn a_job_started_by_hand_is_no_check_beside_the_one_of_the_pr() {
        let turns = [
            json!({"check_suite_id": 137_556_623_193_i64, "run_number": 163626,
                "event": "workflow_dispatch", "workflow_id": 58813578, "name": "build-and-deploy"}),
            json!({"check_suite_id": 137_530_758_720_i64, "run_number": 163621,
                "event": "pull_request", "workflow_id": 58813578, "name": "build-and-deploy"}),
        ];
        let turns: Turns = turns
            .iter()
            .map(|told| turn(told).expect("a run"))
            .collect();
        let job = |id: i64, suite: i64, end: &str| {
            json!({"id": id, "name": "thank you, build", "status": "completed",
                "conclusion": end, "check_suite": {"id": suite},
                "app": {"id": 15368, "slug": "github-actions"}})
        };
        let rest = [
            job(157_174_092_637, 137_556_623_193, "failure"),
            job(157_134_252_851, 137_530_758_720, "success"),
        ];
        let graph = json!({"name": "thank you, build", "status": "COMPLETED",
            "conclusion": "SUCCESS", "checkSuite":
                {"databaseId": 137_530_758_720_i64, "app": {"databaseId": 15368}}});
        let read = rest.iter().map(|told| run(told, &turns).expect("a job"));
        let read: Vec<Value> = read.flatten().collect();
        assert_eq!(read, [graph]);
    }
}
