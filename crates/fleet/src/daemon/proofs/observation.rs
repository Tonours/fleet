//! Fetch one authoritative PR, never infer state from search results.
//! A partial connection is not a complete list of remaining work.
use super::*;
use crate::{daemon::prs::gh_author_trusted, storage::db::review_tracking::Source, time::parse_ms};
use std::collections::BTreeMap;

const READ: &str = r#"query FollowReview($owner:String!,$name:String!,$number:Int!) {
 viewer{login} repository(owner:$owner,name:$name){
 id nameWithOwner visibility pullRequest(number:$number){
 id isDraft number state body headRefOid baseRefOid headRefName
 headRepository{nameWithOwner} author{login} reviewDecision mergeable
 latestOpinionatedReviews(first:100){pageInfo{hasNextPage} nodes{
 state commit{oid} author{login __typename} authorAssociation
 }}
 commits(last:1){nodes{commit{oid statusCheckRollup{state contexts(first:100){
 pageInfo{hasNextPage} nodes{__typename ... on CheckRun{status conclusion} ... on StatusContext{state}}
 }}}}}
 comments(first:100){pageInfo{hasNextPage} nodes{id createdAt url body author{login __typename} authorAssociation}}
 reviews(first:100){pageInfo{hasNextPage} nodes{id submittedAt url body author{login __typename} authorAssociation state commit{oid}}}
 reviewThreads(first:100){pageInfo{hasNextPage} nodes{isResolved comments(first:20){
 pageInfo{hasNextPage} nodes{id fullDatabaseId createdAt url body author{login __typename} authorAssociation pullRequestReview{id state}}
 }}}
 }}
}"#;

#[derive(PartialEq, Eq)]
pub(super) struct Observation {
    pub remote: Remote,
    pub state: String,
    pub green: bool,
    pub mergeable: Option<bool>,
    pub approved: bool,
    pub inspect: Option<String>,
    pub inspection: Option<String>,
    manual: Vec<(String, String)>,
    pub sources: Vec<Source>,
    pub receipts: BTreeMap<String, String>,
}

fn nodes(connection: &Value) -> Option<&Vec<Value>> {
    if connection["pageInfo"]["hasNextPage"] != false {
        return None;
    }
    connection["nodes"].as_array()
}
fn ci(pr: &Value) -> Option<bool> {
    let commit = &pr["commits"]["nodes"][0]["commit"];
    if commit["oid"] != pr["headRefOid"] {
        return None;
    }
    let rollup = commit.get("statusCheckRollup")?;
    if rollup.is_null() {
        return Some(false);
    }
    let checks = nodes(&rollup["contexts"])?;
    let mut passed = false;
    for check in checks {
        match check["__typename"].as_str()? {
            "CheckRun" if check["status"] == "COMPLETED" => match check["conclusion"].as_str()? {
                "SUCCESS" => passed = true,
                "SKIPPED" | "NEUTRAL" => (),
                _ => return Some(false),
            },
            "StatusContext" if check["state"] == "SUCCESS" => passed = true,
            _ => return Some(false),
        }
    }
    Some(passed && rollup["state"] == "SUCCESS")
}
impl Observation {
    fn collect(
        &mut self,
        entry: &Value,
        since: i64,
        root: Option<u64>,
        review: bool,
        resolved: bool,
    ) -> Option<()> {
        let id = entry["id"].as_str()?;
        let author = &entry["author"];
        let login = author["login"].as_str().unwrap_or_default();
        let body = entry["body"].as_str()?;
        if login.eq_ignore_ascii_case(&self.remote.viewer) {
            if let Some((_, marker)) = body.trim_end().rsplit_once("<!-- fleet:feedback:")
                && let Some(key) = marker.strip_suffix(" -->")
            {
                self.receipts.insert(key.into(), id.into());
            }
            return Some(());
        }
        let parent = &entry["pullRequestReview"];
        if resolved
            || parent["state"] == "DISMISSED"
            || entry["state"] == "DISMISSED"
            || entry["state"] == "PENDING"
            // Approval is recorded from latestOpinionatedReviews. Inline comments stay actionable.
            || (review && entry["state"] == "APPROVED")
            || (author["__typename"] == "Bot" && !review && root.is_none())
        {
            return Some(());
        }
        let when = parse_ms(entry[if review { "submittedAt" } else { "createdAt" }].as_str()?)?;
        if when / 1000 < since / 1000 {
            return Some(());
        }
        let trusted = !login.is_empty()
            && author["__typename"] == "User"
            && gh_author_trusted(
                entry["authorAssociation"].as_str(),
                author["__typename"].as_str(),
            );
        if body.trim().is_empty() && entry["state"] != "CHANGES_REQUESTED" {
            return Some(());
        }
        let url = entry["url"].as_str()?;
        if !bounded(id, 180) || !bounded(url, 512) || !url.starts_with("https://github.com/") {
            self.inspect.get_or_insert_with(|| {
                if bounded(url, 512) && url.starts_with("https://github.com/") {
                    format!("Référence à vérifier sur GitHub · {url}")
                } else {
                    format!(
                        "Référence à vérifier sur GitHub · {}",
                        id.chars().take(180).collect::<String>()
                    )
                }
            });
            return Some(());
        }
        let version = sha256_hex(&json!([id, login, body, root, entry["state"]]).to_string());
        if !trusted {
            self.manual.push((version, url.to_owned()));
            return Some(());
        }
        let source = Source {
            id: id.into(),
            version,
            url: url.into(),
            root,
            review: parent["id"].as_str().map(str::to_owned),
        };
        if let Some(other) = self.sources.iter().find(|s| s.id == id) {
            return (*other == source).then_some(());
        }
        self.sources.push(source);
        Some(())
    }
}
impl Proofs {
    pub(super) async fn observe_pull(
        &self,
        k: &Pull,
        request: &crate::storage::db::review_requests::ReviewRequest,
    ) -> Option<Observation> {
        let since = request.dispatched?;
        let (remote, p) = self.read_pull(k, READ).await?;
        let state = p["state"].as_str()?;
        if !matches!(state, "MERGED" | "CLOSED" | "OPEN") {
            return None;
        }
        let mut o = Observation {
            remote,
            state: state.into(),
            approved: false,
            green: false,
            mergeable: match p["mergeable"].as_str() {
                Some("MERGEABLE") => Some(true),
                Some("CONFLICTING") => Some(false),
                _ => None,
            },
            inspect: None,
            inspection: None,
            manual: Vec::new(),
            sources: Vec::new(),
            receipts: BTreeMap::new(),
        };
        // Closure is authoritative independently of review pagination. Still
        // collect positive receipts from complete connections after a stop.
        let feedback = o.feedback(&p, since);
        if o.remote.open {
            feedback?;
            for (version, url) in o.manual.drain(..) {
                if o.inspect.is_some() {
                    break;
                }
                let op =
                    sha256_hex(&json!(["inspected", request.operation, version, url]).to_string());
                if !self.db.review_inspected(&request.operation, &op).ok()? {
                    o.inspect = Some(url);
                    o.inspection = Some(op);
                }
            }
            o.green = ci(&p)?;
            let decision = p.get("reviewDecision")?;
            let opinions = nodes(&p["latestOpinionatedReviews"])?;
            o.approved = (decision.is_null() || decision == "APPROVED")
                && !opinions.iter().any(|r| r["state"] == "CHANGES_REQUESTED")
                && opinions.iter().any(|r| {
                    let author = &r["author"];
                    r["state"] == "APPROVED"
                        && r["commit"]["oid"] == o.remote.head
                        && author["__typename"] == "User"
                        && author["login"]
                            .as_str()
                            .is_some_and(|login| !login.eq_ignore_ascii_case(&o.remote.viewer))
                        && gh_author_trusted(r["authorAssociation"].as_str(), Some("User"))
                });
            if !decision.is_null()
                && !matches!(
                    decision.as_str()?,
                    "APPROVED" | "REVIEW_REQUIRED" | "CHANGES_REQUESTED"
                )
            {
                return None;
            }
        }
        Some(o)
    }
}
impl Observation {
    fn feedback(&mut self, p: &Value, since: i64) -> Option<()> {
        for comment in nodes(&p["comments"])? {
            self.collect(comment, since, None, false, false)?
        }
        for review in nodes(&p["reviews"])? {
            self.collect(review, since, None, true, false)?
        }
        for thread in nodes(&p["reviewThreads"])? {
            let resolved = thread["isResolved"].as_bool()?;
            let comments = nodes(&thread["comments"])?;
            let n = &comments.first()?["fullDatabaseId"];
            let root = n
                .as_u64()
                .or_else(|| n.as_str()?.parse().ok())
                .filter(|n| *n > 0)?;
            for comment in comments {
                self.collect(comment, since, Some(root), false, resolved)?
            }
        }
        self.sources.sort_by(|a, b| a.id.cmp(&b.id));
        Some(())
    }
}
