//! Follow the work by its admission identity. Merging and enabling a change
//! are separate events. Its author cannot mark it effective.

use super::{OrderPhase, Orders, learning::changed, signals::Readings};
use crate::daemon::socket::{CallError, CallResult};
use crate::daemon::threads::pr_ref;
use crate::storage::db::{Improvement, ImprovementState, Learning, Subject};
use crate::time::parse_ms;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Finding {
    verdict: Verdict,
    finding: String,
    orders: Vec<String>,
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Verdict {
    Helped,
    Ineffective,
    Harmed,
    Inconclusive,
}

impl Finding {
    pub(super) fn validate(&self) -> Result<(), String> {
        if self.finding.trim().is_empty()
            || self.finding.contains('\0')
            || self.finding.chars().count() > 2000
            || self.orders.len() > 10
            || self.orders.iter().any(|id| id.is_empty() || id.len() > 128)
            || (self.verdict != Verdict::Inconclusive && self.orders.is_empty())
            || self.orders.iter().collect::<BTreeSet<_>>().len() != self.orders.len()
        {
            return Err(
                "give a finding and cite up to ten distinct subsequent orders for a conclusion"
                    .into(),
            );
        }
        Ok(())
    }
}

#[derive(Default, PartialEq)]
struct Work {
    stage: &'static str,
    pr: Option<i64>,
    pruned: bool,
    /// Origin and number of the last open PR of a thread Fleet no longer polls.
    verify: Option<(String, i64)>,
}

fn thread_stage(row: &Value) -> &'static str {
    if row["prState"] == "MERGED" || row["resolution"] == "merged" {
        return "merged";
    }
    if row["prState"] == "OPEN" {
        return match row["state"].as_str() {
            Some("resolved" | "failed") | None => "unknown",
            _ => "working",
        };
    }
    match row["state"].as_str() {
        Some("resolved") if row["resolution"] == "closed" || row["prState"] == "CLOSED" => {
            "abandoned"
        }
        Some("resolved") | None => "unknown",
        Some("failed" | "blocked") => "blocked",
        _ => "working",
    }
}

impl Orders {
    fn work(&self, one: &Improvement, record: &Learning) -> CallResult<Work> {
        let stage = |stage| Work {
            stage,
            ..Work::default()
        };
        match one.state {
            ImprovementState::Open => return Ok(stage("open")),
            ImprovementState::Dismissed => return Ok(stage("dismissed")),
            ImprovementState::Started => {}
        }
        let launch = record.get("launch");
        let Some(id) = one.work.as_deref().filter(|id| launch["id"] == *id) else {
            return Ok(stage("unknown"));
        };
        match launch["kind"].as_str() {
            Some("order") => {
                let Some(order) = self.storage.order(id)?.filter(|o| {
                    launch["createdAt"] == o.created_at && launch["project"] == o.project
                }) else {
                    return Ok(stage("unknown"));
                };
                let state = match order.phase {
                    OrderPhase::Delivered => "merged",
                    OrderPhase::Abandoned => "abandoned",
                    _ => "working",
                };
                Ok(Work {
                    pr: super::seen(&order).map(|p| p.number),
                    ..stage(state)
                })
            }
            Some("thread") => {
                let receipt = record.get("receipt");
                let pruned = !receipt.is_null();
                let row = if pruned {
                    receipt.clone()
                } else {
                    let Some(thread) = self.storage.thread(id)?.filter(|t| {
                        launch["createdAt"] == t.created_at && launch["project"] == t.project
                    }) else {
                        return Ok(stage("unknown"));
                    };
                    json!({
                        "state": thread.state, "resolution": thread.resolution,
                        "prState": thread.pr.as_ref().map(|pr| pr.state),
                        "pr": thread.pr.as_ref().map(|pr| pr.number),
                        "prUrl": thread.pr.map(|pr| pr.url),
                    })
                };
                let pr = row["pr"].as_i64();
                let stage = if pruned && row["prState"] == "OPEN" && row["resolution"] != "merged" {
                    "unknown"
                } else {
                    thread_stage(&row)
                };
                let verify = match row["prUrl"].as_str().and_then(pr_ref) {
                    Some((number, Some(repo)))
                        if stage == "unknown" && row["prState"] == "OPEN" && pr == Some(number) =>
                    {
                        Some((repo, number))
                    }
                    _ => None,
                };
                Ok(Work {
                    stage,
                    pr,
                    pruned,
                    verify,
                })
            }
            _ => Ok(stage("unknown")),
        }
    }

    pub(super) fn progress(
        &self,
        one: &Improvement,
        record: &Learning,
        readings: &mut Readings,
    ) -> CallResult<Value> {
        let work = self.work(one, record)?;
        let verdict = record.get("verdict");
        let launch = record.get("launch");
        let active = record.at("activate").and_then(parse_ms);
        let stage = if !verdict.is_null() {
            "evaluated"
        } else if active.is_some() {
            "observing"
        } else {
            work.stage
        };
        Ok(json!({
            "revision": record.revision, "stage": stage, "workKind": launch["kind"],
            "pr": work.pr, "pruned": work.pruned, "edited": launch["edited"],
            "canVerify": stage == "unknown" && work.verify.is_some() && self.gh.is_some(),
            "reason": record.get("dismiss")["reason"], "activatedAt": active,
            "verdict": verdict, "judgedAt": record.at("verdict").and_then(parse_ms),
            "rollback": verdict["value"] == "harmed",
            "horizon": super::comparison::HORIZON, "guardrails": ["rework", "tests"],
            "comparison": self.comparison(one, record, readings)?,
            "report": super::experiment::latest(record),
            "reportIncluded": launch["report"].is_string(),
        }))
    }

    pub(super) fn scope(&self, one: &Improvement) -> CallResult<BTreeSet<(String, String)>> {
        let mut scope = BTreeSet::new();
        for entry in one.body["evidence"].as_array().into_iter().flatten() {
            if let Some(id) = entry["order"].as_str()
                && let Some(order) = self.storage.order(id)?
            {
                scope.insert((order.project, order.repo));
            }
        }
        Ok(scope)
    }

    /// Showing the study is local. Only an explicit activation may refresh a
    /// stale observation, using the same PR that belonged to this launch.
    async fn confirmed_merge(&self, repo: &str, number: i64) -> bool {
        let Some(gh) = self.gh.as_deref() else {
            return false;
        };
        let Some((owner, name)) = repo.split_once('/') else {
            return false;
        };
        let query = "query($owner:String!,$name:String!,$number:Int!) {
            repository(owner:$owner,name:$name) { pullRequest(number:$number) { number state url } }
        }";
        let answer = self
            .ask(
                gh,
                query,
                &[
                    "-f",
                    &format!("owner={owner}"),
                    "-f",
                    &format!("name={name}"),
                    "-F",
                    &format!("number={number}"),
                ],
            )
            .await;
        let Ok(answer) = answer else { return false };
        let pr = &answer["data"]["repository"]["pullRequest"];
        answer["errors"].is_null()
            && pr["state"] == "MERGED"
            && pr["number"] == number
            && pr["url"].as_str().and_then(pr_ref) == Some((number, Some(repo.to_string())))
    }

    pub(super) async fn assess_work(
        &self,
        id: &str,
        revision: i64,
        finding: Option<Finding>,
    ) -> CallResult<()> {
        let subject = Subject::Improvement(id);
        let one = self
            .storage
            .improvement(id)?
            .ok_or_else(|| CallError::refused("no such improvement"))?;
        let record = self.storage.learning(subject)?;
        if record.revision != revision {
            return Err(changed());
        }
        let (kind, body) = if let Some(f) = finding {
            let Some(active) = record.at("activate") else {
                return Err(CallError::refused(
                    "activate the change before assessing its effect",
                ));
            };
            let scope = self.scope(&one)?;
            for id in &f.orders {
                let order = self.known(id)?;
                if order.closed_at.is_none()
                    || order.created_at.as_str() <= active
                    || one.work.as_ref() == Some(id)
                    || !scope.contains(&(order.project, order.repo))
                {
                    return Err(CallError::refused(
                        "evidence must be closed work started after activation on a contributing project and repository",
                    ));
                }
            }
            (
                "verdict",
                json!({"value":f.verdict,"finding":f.finding.trim(),"orders":f.orders}),
            )
        } else {
            if record.at("activate").is_some() || !self.still_bound(&one, &record)? {
                return Err(CallError::refused(
                    "only a merged change on the original target can be activated once",
                ));
            }
            let work = self.work(&one, &record)?;
            let mut proof = json!({"source":"owner"});
            if let Some((repo, number)) = &work.verify {
                if !self.confirmed_merge(repo, *number).await {
                    return Err(CallError::refused(
                        "the original pull request could not be confirmed as merged",
                    ));
                }
                if !self.still_bound(&one, &record)? || self.work(&one, &record)? != work {
                    return Err(changed());
                }
                proof["confirmed"] = json!({"repo":repo,"number":number});
            } else if work.stage != "merged" {
                return Err(CallError::refused(
                    "only a merged change on the original target can be activated once",
                ));
            }
            ("activate", proof)
        };
        if !self
            .storage
            .record_learning(subject, revision, kind, &body)?
        {
            return Err(changed());
        }
        Ok(())
    }
}
