//! Observations are append-only. Only the owner can turn a local check
//! into an external effect, and then only against the reviewed PR head.
mod check_log;
mod github;
mod media;
pub(super) use media::decode as decode_png;
mod observation;
mod personal;
pub(crate) use personal::{cut_bytes, is_bidi};
mod publication;
mod retirement;
mod review_request;
mod since_read;
pub(super) mod tracking;

use super::asks::Asks;
use super::socket::{CallError, CallResult};
use super::threads::{Threads, pr_ref};
use crate::json::sha256_hex;
use crate::storage::db::proofs::*;
use crate::storage::db::{
    AskStatus, MissionBinding, SourceEvent, Storage, ThreadRecord, ThreadState,
};
use crate::time::{iso_string, now_ms};
use github::Remote;
use serde::Deserialize;
use serde_json::{Value, json};
use std::rc::Rc;
use std::time::Duration;

pub const GUIDE: &str = r#"
Before ending your turn after PR creation and each push, run the approved checks on the actual implementation PR head. Compare a clean merge-base and head with identical test data. Report each observation using fleet proof --json '{"action":"detail","repo":"org/repo","number":123}' first for epoch, head and seen. Confirm head is the commit tested. Use the implementation PR even as verifier. If waiting for a link, check again once the PR exists.
Then fleet proof --json '{"action":"record","repo":"org/repo","number":123,"epoch":"...","head":"...","seen":"...","operation":"unique-per-observation","check":{"scenario":"stable-key","title":"...","kind":"ui","result":"passed","base":"full comparison SHA","data":"test fixture","before":"observed before","after":"observed after","steps":"how to reproduce"}}' --before before.png --after after.png
Use two PNGs up to 300 KiB each. For api use input and output instead of before and after, without files. Use failed for an observed failure. If unable to test, use blocked with reason and steps, no files. Never fabricate results or use private data. Reread detail before each report. A lost reply can be checked with action operation and the original operation key. Do not publish evidence yourself.
"#;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Request {
    action: String,
    repo: String,
    number: i64,
    epoch: Option<String>,
    head: Option<String>,
    seen: Option<String>,
    operation: Option<String>,
    before: Option<i64>,
    check: Option<Check>,
    images: Option<[String; 2]>,
    proof: Option<i64>,
    request: Option<String>,
    preview: Option<String>,
    text_only: Option<bool>,
    side: Option<String>,
    offset: Option<usize>,
    digest: Option<String>,
}

fn invalid() -> CallError {
    CallError::range("invalid PR verification request")
}
fn state(s: &str) -> Value {
    json!({"state":s,"version":1})
}
fn bounded(s: &str, n: usize) -> bool {
    !s.trim().is_empty() && s.len() <= n && !s.contains('\0')
}
fn sha(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn active(t: &ThreadRecord) -> bool {
    matches!(
        t.state,
        ThreadState::Working | ThreadState::Blocked | ThreadState::Sleeping
    )
}

pub struct Proofs {
    orgs: Vec<String>,
    files: std::cell::RefCell<std::collections::VecDeque<media::Verified>>,
    db: Rc<Storage>,
    threads: Rc<Threads>,
    asks: Rc<Asks>,
    gh: Option<String>,
    since_deadline: Duration,
    confirming: std::cell::RefCell<std::collections::HashSet<String>>,
    publishing: std::cell::RefCell<std::collections::HashSet<String>>,
}

// Do not retire a publication or mark a transfer interrupted while
// the write is still running. Cancellation leaves its receipt intact.
struct Posting<'a>(&'a Proofs, &'a str);
impl Drop for Posting<'_> {
    fn drop(&mut self) {
        self.0.publishing.borrow_mut().remove(self.1);
    }
}

struct View {
    pull: Pull,
    remote: Remote,
    current: Vec<Proof>,
    seen: String,
    recipient: Option<String>,
}

impl Proofs {
    pub fn new(
        db: Rc<Storage>,
        threads: Rc<Threads>,
        asks: Rc<Asks>,
        gh: Option<String>,
        orgs: Vec<String>,
    ) -> Self {
        Self {
            db,
            threads,
            asks,
            gh,
            orgs,
            since_deadline: Duration::from_secs(30),
            files: Default::default(),
            confirming: Default::default(),
            publishing: Default::default(),
        }
    }

    /// Overrides the shared deadline for `since` comparisons (used in tests).
    pub fn with_since_deadline(mut self, deadline: Duration) -> Self {
        self.since_deadline = deadline;
        self
    }

    pub async fn call(
        &self,
        method: &str,
        session: Option<&str>,
        params: Option<Value>,
    ) -> CallResult<Value> {
        let input = params.ok_or_else(invalid)?;
        if session.is_none()
            && !super::gh::in_orgs(&self.orgs, input["repo"].as_str().unwrap_or_default())
        {
            return Err(invalid());
        }
        let raw = input.to_string();
        let image_bytes = input
            .get("images")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::len)
            .sum::<usize>();
        if raw.len() > 900 * 1024 || raw.len().saturating_sub(image_bytes) > 32 * 1024 {
            return Err(invalid());
        }
        if method == "desktop-personal" && session.is_none() {
            return self.personal(input).await;
        }
        let mut r: Request = serde_json::from_value(input).map_err(|_| invalid())?;
        r.repo.make_ascii_lowercase();
        let url = format!("https://github.com/{}/pull/{}", r.repo, r.number);
        if pr_ref(&url) != Some((r.number, Some(r.repo.clone())))
            || r.repo.split('/').any(|p| matches!(p, "." | ".."))
            || (method == "proof-report") != session.is_some()
            || (method == "desktop-proof-file") != (r.action == "file")
            || (session.is_some()
                && !matches!(r.action.as_str(), "detail" | "record" | "operation"))
        {
            return Err(invalid());
        }
        let digest = sha256_hex(&raw);
        let work = self.handle(session, r, &digest);
        match tokio::time::timeout(Duration::from_secs(165), work).await {
            Ok(result) => result,
            Err(_) => Ok(state("uncertain")),
        }
    }

    fn worker(&self, session: &str) -> CallResult<MissionBinding> {
        let (_, t) = self
            .asks
            .thread_caller(session, &[ThreadState::Working, ThreadState::Blocked])?;
        self.db
            .mission_binding(&t.id)?
            .filter(|b| matches!(b.role.as_str(), "implementation" | "verification"))
            .ok_or_else(|| CallError::refused("only a managed worker reports checks"))
    }

    fn links(&self, repo_name: &str, number: i64) -> CallResult<Vec<(String, String)>> {
        Ok(self
            .db
            .proof_links(number)?
            .into_iter()
            .filter_map(|(issue, thread, url)| {
                let (n, repo) = pr_ref(&url)?;
                (n == number && repo? == repo_name).then_some((issue, thread))
            })
            .collect())
    }

    pub(super) fn is_order_pull(&self, k: &Pull) -> CallResult<bool> {
        Ok(self
            .db
            .order_pull_urls(k.number)?
            .into_iter()
            .any(|url| pr_ref(&url) == Some((k.number, Some(k.repo.clone())))))
    }

    fn implementations(&self, issue: &str, grant: &str) -> CallResult<Vec<ThreadRecord>> {
        let mut workers = Vec::new();
        for b in self.db.mission_threads(issue)? {
            if b.role == "implementation"
                && b.grant == grant
                && let Some(t) = self.db.thread(&b.thread)?
            {
                workers.push(t);
            }
        }
        Ok(workers)
    }

    async fn handle(
        &self,
        session: Option<&str>,
        mut r: Request,
        digest: &str,
    ) -> CallResult<Value> {
        let epoch = self.db.journal_epoch()?;
        if (session.is_none() || r.action != "detail") && r.epoch.as_deref() != Some(&epoch) {
            return Err(invalid());
        }
        let worker = session.map(|s| self.worker(s)).transpose()?;
        let actor = worker.as_ref().map_or("owner", |b| b.thread.as_str());
        let op = r.operation.as_deref().unwrap_or("");
        let mutation = matches!(
            r.action.as_str(),
            "record" | "correct" | "share" | "publish"
        );
        if mutation || matches!(r.action.as_str(), "operation" | "release") {
            if !bounded(op, 100) || (mutation && op.starts_with("followup:")) {
                return Err(invalid());
            }
            if let Some(old) = self.db.proof_receipt(actor, op)? {
                if old.pull.repo != r.repo
                    || old.pull.number != r.number
                    || (mutation && old.digest != digest)
                {
                    return Err(invalid());
                }
                if r.action == "release" || r.action == "operation" && old.action == "publish" {
                    return self.recheck_publication(&old, &r).await;
                }
                return self.status(&old).await;
            }
            if !mutation {
                return Ok(state("absent"));
            }
        }
        if let Some(w) = &worker {
            if self.db.paused()? || self.threads.mission_held(&w.thread)? {
                return Ok(state("paused"));
            }
            let workers = self.implementations(&w.issue, &w.grant)?;
            let linked = self.links(&r.repo, r.number)?;
            if !workers
                .iter()
                .any(|t| linked.iter().any(|(_, id)| id == &t.id))
            {
                let live = workers.iter().filter(|t| active(t)).collect::<Vec<_>>();
                let [t] = live.as_slice() else {
                    return Ok(state("waiting"));
                };
                if !self.threads.refresh_proof_link(t).await? {
                    return Ok(state("busy"));
                }
            }
        }
        let links = self.links(&r.repo, r.number)?;
        let Some((issue, _)) = links.first() else {
            return Ok(state(if session.is_some() {
                "waiting"
            } else {
                "unlinked"
            }));
        };
        if links.iter().any(|(i, _)| i != issue) {
            return Ok(state("ambiguous"));
        }
        let pull = Pull {
            issue: issue.clone(),
            repo: r.repo.clone(),
            number: r.number,
        };
        if let Some(w) = &worker
            && w.issue != *issue
        {
            return Err(invalid());
        }
        if r.action == "file" {
            return self.file(&pull, &r);
        }
        let Some(remote) = self.remote(&pull).await else {
            return Ok(state("unavailable"));
        };
        if !self.linked(&pull)? {
            return Ok(state("changed"));
        }
        if let (Some(s), Some(w)) = (session, &worker) {
            let now = self.worker(s)?;
            let links = self.links(&r.repo, r.number)?;
            if now.thread != w.thread
                || now.grant != w.grant
                || self.threads.mission_held(&w.thread)?
                || !self.implementations(issue, &w.grant)?.iter().any(|t| {
                    t.branch.as_ref() == Some(&remote.branch)
                        && links.iter().any(|(_, id)| *id == t.id)
                })
            {
                return Err(invalid());
            }
        }
        let view = self.view(pull, remote)?;
        if r.action == "detail" {
            if let Some(w) = worker {
                let assignment = self.active_assignment(&view, &w.thread).await?;
                return Ok(
                    json!({"version":1,"state":"ok","assignment":assignment,"epoch":epoch,"head":view.remote.head,"base":view.remote.base,"seen":view.seen}),
                );
            }
            return self.detail(&view, r.before);
        }
        if !mutation && !matches!(r.action.as_str(), "preview" | "prepare") {
            return Err(invalid());
        }
        if let Some(old) = self.db.proof_receipt(actor, op)?
            && mutation
        {
            if old.digest != digest {
                return Err(invalid());
            }
            return self.status(&old).await;
        }
        if let Some(reason) = self.held(&view)? {
            return Ok(state(reason));
        }
        if r.head.as_deref() != Some(&view.remote.head) || r.seen.as_deref() != Some(&view.seen) {
            return Ok(state("changed"));
        }
        let mut receipt = ProofOperation {
            actor: actor.into(),
            operation: op.into(),
            digest: digest.into(),
            pull: view.pull.clone(),
            head: view.remote.head.clone(),
            action: r.action.clone(),
            recorded: iso_string(now_ms()),
            subject: None,
            expected: None,
            outcome: "recorded".into(),
        };
        match r.action.as_str() {
            "record" => {
                let role = worker.as_ref().map_or("owner", |b| b.role.as_str());
                self.record(
                    &view,
                    &mut receipt,
                    r.check.take().ok_or_else(invalid)?,
                    r.images.take(),
                    role,
                )
            }
            "correct" => self.correct(
                &view,
                &mut receipt,
                r.request.as_deref().ok_or_else(invalid)?,
            ),
            "prepare" | "share" => self.share(&view, &r, &mut receipt).await,
            _ => self.publish(&view, &r, &mut receipt).await,
        }
    }

    fn linked(&self, k: &Pull) -> CallResult<bool> {
        let mut found = false;
        for (issue, _, url) in self.db.proof_links(k.number)? {
            if pr_ref(&url) == Some((k.number, Some(k.repo.clone()))) {
                if issue != k.issue {
                    return Ok(false);
                }
                found = true;
            }
        }
        Ok(found)
    }

    fn view(&self, pull: Pull, remote: Remote) -> CallResult<View> {
        let current = self.db.proof_set(&pull, &remote.head)?;
        let grant = self.db.mission_plan(&pull.issue)?.map(|p| p.marker());
        let recipient = self.recipient(&pull, &remote)?;
        let seen = sha256_hex(
            &json!([
                pull,
                remote.head,
                remote.branch,
                remote.viewer,
                remote.visibility,
                grant,
                recipient,
                current
            ])
            .to_string(),
        );
        Ok(View {
            pull,
            remote,
            current,
            seen,
            recipient,
        })
    }

    fn held(&self, v: &View) -> CallResult<Option<&'static str>> {
        let Some(m) = self.db.mission(&v.pull.issue)? else {
            return Ok(Some("unlinked"));
        };
        if self.threads.halted() || self.db.paused()? || m.paused || m.abandoned {
            return Ok(Some("paused"));
        }
        if !v.remote.open {
            return Ok(Some("closed"));
        }
        if !self.linked(&v.pull)? || self.view(v.pull.clone(), v.remote.clone())?.seen != v.seen {
            return Ok(Some("changed"));
        }
        Ok(None)
    }

    fn recipient(&self, pull: &Pull, remote: &Remote) -> CallResult<Option<String>> {
        let Some(p) = self.db.mission_plan(&pull.issue)? else {
            return Ok(None);
        };
        let mut target = None;
        for t in self.implementations(&pull.issue, &p.marker())? {
            if active(&t)
                && t.branch.as_ref() == Some(&remote.branch)
                && t.pr.is_some_and(|pr| {
                    pr_ref(&pr.url) == Some((pull.number, Some(pull.repo.clone())))
                })
                && !self.threads.mission_held(&t.id)?
            {
                if target.is_some() {
                    return Ok(None);
                }
                target = Some(t.id);
            }
        }
        Ok(target)
    }

    fn detail(&self, v: &View, before: Option<i64>) -> CallResult<Value> {
        let mut history =
            self.db
                .proof_history(&v.pull, &v.remote.head, before.unwrap_or(i64::MAX))?;
        let more = history.len() > 12;
        history.truncate(12);
        let correction = self.db.last_proof_action(&v.pull, "correct")?;
        let publication = self.db.last_proof_action(&v.pull, "publish")?;
        Ok(
            json!({"version":1,"state":"ok","head":v.remote.head,"base":v.remote.base,
                "seen":v.seen,"current":v.current,"repeat":self.db.outstanding_checks(&v.pull,&v.remote.head)?,"history":history,"more":more,
                "visibility":v.remote.visibility,"held":self.held(v)?,
                "canCorrect":v.recipient.is_some(),
                "correction":correction.as_ref().map(|r|self.outcome(r)).transpose()?,
                "publication":publication.as_ref().map(|r|self.outcome(r)).transpose()?,
            }),
        )
    }

    fn correct(&self, v: &View, receipt: &mut ProofOperation, request: &str) -> CallResult<Value> {
        if !bounded(request, 4096) {
            return Err(invalid());
        }
        self.db.snapshot(true,||{
            let Some(thread)=v.recipient.clone() else{return Ok(state("noWorker"))};
            let generation=crate::ids::ulid(now_ms());
            let id=super::routing::source_id("owner",&thread,&generation);
            let ask=format!("a{}",sha256_hex(&format!("{id}:{thread}")));
            self.db.record_steer_in(&SourceEvent {
                id,source:"owner".into(),key:thread,generation,
                text:format!("Correction for {}#{} at {}. Recheck the PR head before changing it. Repeat affected scenarios and report fresh observations after pushing.\n{}",v.pull.repo,v.pull.number,v.remote.head,request),
                mode:"auto".into(),state:"done".into(),policy_version:1,
                created_at:receipt.recorded.clone(),decision:Some("owner steer".into()),
            })?;
            if self.db.ask(&ask)?.is_none(){return Err(invalid())}
            receipt.subject=Some(ask);
            self.db.reserve_proof(receipt)?;
            self.outcome(receipt)
        })
    }

    fn outcome(&self, r: &ProofOperation) -> CallResult<Value> {
        let outcome = if r.action == "correct" && r.outcome != "answered" {
            match self.db.ask(r.subject.as_deref().ok_or_else(invalid)?)? {
                Some(a) if a.status == AskStatus::Answered => "answered",
                Some(a)
                    if a.status == AskStatus::Open
                        && self
                            .db
                            .thread(a.to.trim_start_matches("thread:"))?
                            .is_some_and(|t| active(&t)) =>
                {
                    "waiting"
                }
                _ => "unreachable",
            }
        } else {
            &r.outcome
        };
        Ok(
            json!({"version":1,"state":outcome,"operation":r.operation,"action":r.action,"head":r.head,"at":r.recorded}),
        )
    }
}
