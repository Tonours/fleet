//! GitHub is read live for every decision. Never retry a write through
//! the generic transient-error path. Input goes through stdin.
use super::*;
use crate::daemon::{gh, threads::env_with_gh};
use crate::harness::run::{READ_COMMAND_BYTES, ReadCommandOptions, read_command_up_to};
use base64::prelude::*;

/// What the headers that `gh api -i` prints can take, on top of the body.
const HEADER_BYTES: usize = 64 * 1024;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Remote {
    pub repository: Option<String>,
    pub pull: Option<String>,
    pub draft: Option<bool>,
    pub head: String,
    pub base: String,
    pub branch: String,
    pub open: bool,
    pub viewer: String,
    pub visibility: String,
    pub body: String,
}

/// Read-only pull request metadata for `desktop-personal` (`detail` and `files`).
/// Kept separate from `Remote` so proofs, demo, publication, review requests,
/// tracking and retirement cannot accept a colleague's pull request by mistake.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct ReadablePull {
    pub own: bool,
    pub pull: Option<String>,
    pub head: String,
    pub base: String,
    pub branch: String,
    pub author: String,
    pub body: Option<String>,
}

pub(super) enum ReadPull {
    Allowed(Box<ReadablePull>, Value),
    Refused,
    Unavailable,
}

fn requested_by_viewer(pr: &Value, viewer: &str) -> Option<bool> {
    let requests = pr.get("reviewRequests")?;
    let nodes = requests.get("nodes")?.as_array()?;
    if nodes.iter().any(|node| {
        let reviewer = &node["requestedReviewer"];
        reviewer["__typename"].as_str() == Some("User")
            && reviewer["login"]
                .as_str()
                .is_some_and(|login| login.eq_ignore_ascii_case(viewer))
    }) {
        return Some(true);
    }
    match requests["pageInfo"]["hasNextPage"].as_bool() {
        Some(false) => Some(false),
        _ => None,
    }
}

/// Classifies a live GraphQL pull request reply under the `desktop-personal` guard:
/// allows the viewer's own PR or an open, non-draft PR directly requested for the viewer.
pub(super) fn classify_readable_pull(reply: &Value, k: &Pull, allow_order: bool) -> ReadPull {
    if !reply["errors"].is_null() {
        return ReadPull::Unavailable;
    }
    let Some(viewer) = reply["data"]["viewer"]["login"].as_str() else {
        return ReadPull::Unavailable;
    };
    let repo = &reply["data"]["repository"];
    let pr = &repo["pullRequest"];
    let (Some(head), Some(base), Some(branch), Some(author), Some(pr_state)) = (
        pr["headRefOid"].as_str(),
        pr["baseRefOid"].as_str(),
        pr["headRefName"].as_str(),
        pr["author"]["login"].as_str(),
        pr["state"].as_str(),
    ) else {
        return ReadPull::Unavailable;
    };
    if !sha(head)
        || !sha(base)
        || pr["number"].as_i64() != Some(k.number)
        || !repo["nameWithOwner"]
            .as_str()
            .is_some_and(|n| n.eq_ignore_ascii_case(&k.repo))
    {
        return ReadPull::Unavailable;
    }
    let own = author.eq_ignore_ascii_case(viewer);
    if !own && !allow_order {
        if !bounded(author, 256) || !bounded(branch, 512) {
            return ReadPull::Unavailable;
        }
        let Some(is_draft) = pr["isDraft"].as_bool() else {
            return ReadPull::Unavailable;
        };
        if pr_state != "OPEN" || is_draft {
            return ReadPull::Refused;
        }
        match requested_by_viewer(pr, viewer) {
            Some(true) => {}
            Some(false) => return ReadPull::Refused,
            None => return ReadPull::Unavailable,
        }
    }
    ReadPull::Allowed(
        Box::new(ReadablePull {
            own,
            pull: pr["id"].as_str().map(str::to_owned),
            head: head.into(),
            base: base.into(),
            branch: branch.into(),
            author: if own { viewer.into() } else { author.into() },
            body: pr["body"].as_str().map(str::to_owned),
        }),
        pr.clone(),
    )
}

pub(super) const READ: &str = "query Evidence($owner:String!,$name:String!,$number:Int!) {
    viewer { login } repository(owner:$owner,name:$name) {
        id nameWithOwner visibility pullRequest(number:$number) {
            id isDraft number state body headRefOid baseRefOid headRefName
            headRepository { nameWithOwner } author { login }
        }
    }
}";

impl Proofs {
    pub(super) async fn api(&self, path: &str, method: &str, body: Option<Value>) -> Option<Value> {
        self.filtered_api(path, method, body, None).await
    }

    pub(super) async fn filtered_api(
        &self,
        path: &str,
        method: &str,
        body: Option<Value>,
        filter: Option<&str>,
    ) -> Option<Value> {
        self.run_gh(path, method, body, filter, 12000, READ_COMMAND_BYTES)
            .await
            .ok()
    }

    /// Runs `gh api` with explicit timeout and byte bounds, returning the command error when present.
    pub(super) async fn run_gh(
        &self,
        path: &str,
        method: &str,
        body: Option<Value>,
        filter: Option<&str>,
        timeout_ms: u64,
        max_bytes: usize,
    ) -> Result<Value, Option<String>> {
        let api = if path == "graphql" {
            gh::Api::Graph
        } else {
            gh::Api::Rest
        };
        if gh::paused_on(api) || self.threads.halted() || timeout_ms == 0 {
            return Err(None);
        }
        let mut args = vec!["api".into(), path.into(), "--method".into(), method.into()];
        args.push("-i".into());
        if let Some(filter) = filter {
            args.extend(["--jq".into(), filter.into()]);
        }
        if body.is_some() {
            args.extend(["--input".into(), "-".into()]);
        }
        let gh_bin = self.gh.as_deref().ok_or(None)?;
        let data = read_command_up_to(
            gh_bin,
            &args,
            timeout_ms,
            max_bytes + HEADER_BYTES,
            Some(&ReadCommandOptions {
                health: self.db.health_recorder(),
                cwd: None,
                env: Some(env_with_gh()),
                stdin: body.map(|b| b.to_string()),
            }),
        )
        .await;
        match gh::checked_on(api, data, |_| {}) {
            Ok(output) if output.len() > max_bytes => {
                Err(Some(format!("{gh_bin} printed over {max_bytes} bytes")))
            }
            Ok(output) => serde_json::from_str(&output).map_err(|_| None),
            Err(err) => Err(Some(err)),
        }
    }

    pub(super) async fn remote(&self, k: &Pull) -> Option<Remote> {
        self.read_pull(k, READ).await.map(|p| p.0)
    }
    pub(super) async fn read_pull(&self, k: &Pull, query: &str) -> Option<(Remote, Value)> {
        let (remote, pr) = self.viewer_pull(k, query, None).await?;
        // Proofs and review actions require the branch in the same repository.
        if !(pr["headRepository"].is_null()
            && matches!(pr["state"].as_str(), Some("CLOSED" | "MERGED"))
            || pr["headRepository"]["nameWithOwner"]
                .as_str()?
                .eq_ignore_ascii_case(&k.repo))
        {
            return None;
        }
        Some((remote, pr))
    }

    pub(super) async fn viewer_pull(
        &self,
        k: &Pull,
        query: &str,
        filter: Option<&str>,
    ) -> Option<(Remote, Value)> {
        let (owner, name) = k.repo.split_once('/')?;
        let reply = self
            .filtered_api(
                "graphql",
                "POST",
                Some(json!({"query":query,"variables":{
                    "owner":owner,"name":name,"number":k.number
                }})),
                filter,
            )
            .await?;
        if !reply["errors"].is_null() {
            return None;
        }
        let viewer = reply["data"]["viewer"]["login"].as_str()?;
        let repo = &reply["data"]["repository"];
        let pr = &repo["pullRequest"];
        let head = pr["headRefOid"].as_str()?;
        let base = pr["baseRefOid"].as_str()?;
        if !sha(head)
            || !sha(base)
            || pr["number"].as_i64() != Some(k.number)
            || !pr["author"]["login"].as_str()?.eq_ignore_ascii_case(viewer)
            || !repo["nameWithOwner"]
                .as_str()?
                .eq_ignore_ascii_case(&k.repo)
        {
            return None;
        }
        Some((
            Remote {
                repository: repo["id"].as_str().map(str::to_owned),
                pull: pr["id"].as_str().map(str::to_owned),
                draft: pr["isDraft"].as_bool(),
                head: head.into(),
                base: base.into(),
                branch: pr["headRefName"].as_str()?.into(),
                open: pr["state"].as_str()? == "OPEN",
                viewer: viewer.into(),
                visibility: repo["visibility"].as_str()?.into(),
                body: pr["body"].as_str()?.into(),
            },
            pr.clone(),
        ))
    }

    /// Reads either a PR authored by the viewer or an open, non-draft PR where the viewer
    /// is directly requested as reviewer in the same live GraphQL response.
    /// Team review requests are ignored, matching `prs` and `reviews`.
    pub(super) async fn readable_pull(
        &self,
        k: &Pull,
        query: &str,
        filter: Option<&str>,
    ) -> ReadPull {
        self.readable_pull_for(k, query, filter, false).await
    }

    /// Reads a PR allowed by `readable_pull`, or also a PR already recorded on a
    /// Fleet order when `allow_order` is true.
    pub(super) async fn readable_pull_for(
        &self,
        k: &Pull,
        query: &str,
        filter: Option<&str>,
        allow_order: bool,
    ) -> ReadPull {
        let Some((owner, name)) = k.repo.split_once('/') else {
            return ReadPull::Unavailable;
        };
        let Some(reply) = self
            .filtered_api(
                "graphql",
                "POST",
                Some(json!({"query":query,"variables":{
                    "owner":owner,"name":name,"number":k.number
                }})),
                filter,
            )
            .await
        else {
            return ReadPull::Unavailable;
        };
        classify_readable_pull(&reply, k, allow_order)
    }

    pub(super) async fn verify_file(
        &self,
        k: &Pull,
        commit: &str,
        side: &str,
        image: &ImageInfo,
    ) -> Option<bool> {
        if !sha(commit) {
            return Some(false);
        }
        let file = self
            .api(
                &format!("repos/{}/contents/{side}.png?ref={commit}", k.repo),
                "GET",
                None,
            )
            .await?;
        if file["encoding"] != "base64" || file["type"] != "file" {
            return Some(false);
        }
        let content = file["content"]
            .as_str()?
            .split_ascii_whitespace()
            .collect::<String>();
        let Ok(bytes) = BASE64_STANDARD.decode(content) else {
            return Some(false);
        };
        Some(bytes.len() == image.bytes && media::checksum(&bytes) == image.digest)
    }

    async fn stage_object(&self, v: &View, kind: &str, body: Value) -> CallResult<Option<String>> {
        if self.held(v)?.is_some() {
            return Ok(None);
        }
        let path = format!("repos/{}/git/{kind}", v.pull.repo);
        Ok(self
            .api(&path, "POST", Some(body))
            .await
            .and_then(|r| r["sha"].as_str().filter(|s| sha(s)).map(String::from)))
    }

    async fn upload(
        &self,
        v: &View,
        p: &Proof,
        info: &[ImageInfo; 2],
        reference: &str,
        op: &str,
    ) -> CallResult<()> {
        let mut tree = Vec::new();
        for (side, image) in ["before", "after"].into_iter().zip(info) {
            let Some(bytes) = self.db.proof_file(p.id, side, &image.digest)? else {
                return Ok(());
            };
            if media::checksum(&bytes) != image.digest {
                return Ok(());
            }
            let Some(blob) = self
                .stage_object(
                    v,
                    "blobs",
                    json!({"content":BASE64_STANDARD.encode(bytes),"encoding":"base64"}),
                )
                .await?
            else {
                return Ok(());
            };
            tree.push(
                json!({"path":format!("{side}.png"),"type":"blob","mode":"100644","sha":blob}),
            );
        }
        let Some(tree) = self.stage_object(v, "trees", json!({"tree":tree})).await? else {
            return Ok(());
        };
        let commit = json!({
            "message": format!("Verification of #{} at {}",v.pull.number,p.head),
            "tree":tree,
            "parents":[]
        });
        let Some(commit) = self.stage_object(v, "commits", commit).await? else {
            return Ok(());
        };
        let Some(now) = self.remote(&v.pull).await else {
            return Ok(());
        };
        if !v.remote.same_target(&now) || self.held(v)?.is_some() {
            return Ok(());
        }
        self.db.advance_proof(op, Some(&commit), "unknown")?;
        self.api(
            &format!("repos/{}/git/refs", v.pull.repo),
            "POST",
            Some(json!({"ref":reference,"sha":commit})),
        )
        .await;
        Ok(())
    }

    pub(super) async fn share(
        &self,
        v: &View,
        r: &Request,
        op: &mut ProofOperation,
    ) -> CallResult<Value> {
        let p = v
            .current
            .iter()
            .find(|p| Some(p.id) == r.proof)
            .ok_or_else(invalid)?;
        let info = p.observation.images.as_ref().ok_or_else(invalid)?;
        if p.upload.is_some() {
            return Ok(state("reserved"));
        }
        let reference = reference(&v.pull, p, info);
        let token = sha256_hex(&json!([v.seen, reference]).to_string());
        if r.action == "prepare" {
            return Ok(
                json!({"version":1,"state":"prepared","preview":token,"reference":reference,"visibility":v.remote.visibility}),
            );
        }
        if r.preview.as_ref() != Some(&token) {
            return Ok(state("changed"));
        }
        let path = format!(
            "repos/{}/git/matching-refs/{}",
            v.pull.repo,
            &reference[5..]
        );
        let Some(existing) = self.api(&path, "GET", None).await else {
            return Ok(state("unavailable"));
        };
        if existing
            .as_array()
            .is_none_or(|a| a.iter().any(|e| e["ref"] == reference))
        {
            return Ok(state("conflict"));
        }
        if let Some(reason) = self.held(v)? {
            return Ok(state(reason));
        }
        if self.db.proof_receipt("owner", &op.operation)?.is_some() {
            return Ok(state("changed"));
        }
        op.subject = Some(p.id.to_string());
        op.outcome = "unknown".into();
        self.db.reserve_proof(op)?;
        // Staging our own operation changes the projection once.
        let reserved = self.view(v.pull.clone(), v.remote.clone())?;
        {
            self.publishing.borrow_mut().insert(op.operation.clone());
            let _guard = Posting(self, &op.operation);
            self.upload(&reserved, p, info, &reference, &op.operation)
                .await?;
        }
        let saved = self
            .db
            .proof_receipt("owner", &op.operation)?
            .ok_or_else(invalid)?;
        self.status(&saved).await
    }

    pub(super) async fn verify_share(&self, op: &ProofOperation, commit: &str) -> CallResult<bool> {
        let id = op
            .subject
            .as_deref()
            .and_then(|s| s.parse().ok())
            .ok_or_else(invalid)?;
        let Some(p) = self.db.proof(&op.pull, id)? else {
            return Ok(false);
        };
        let info = p.observation.images.as_ref().ok_or_else(invalid)?;
        let name = reference(&op.pull, &p, info);
        let path = format!("repos/{}/git/ref/{}", op.pull.repo, &name[5..]);
        let Some(reply) = self.api(&path, "GET", None).await else {
            return Ok(false);
        };
        if reply["ref"] != name || reply["object"]["sha"] != commit {
            return Ok(false);
        }
        let (a, b) = tokio::join!(
            self.verify_file(&op.pull, commit, "before", &info[0]),
            self.verify_file(&op.pull, commit, "after", &info[1])
        );
        Ok(a == Some(true) && b == Some(true))
    }
}

fn reference(k: &Pull, p: &Proof, info: &[ImageInfo; 2]) -> String {
    let digest = sha256_hex(&format!("{}{}", info[0].digest, info[1].digest));
    format!("refs/heads/fleet-evidence/{}/{}-{digest}", k.number, p.id)
}

impl Remote {
    pub(super) fn same_target(&self, other: &Self) -> bool {
        self.head == other.head
            && self.branch == other.branch
            && self.viewer == other.viewer
            && self.visibility == other.visibility
            && other.open
    }
}
