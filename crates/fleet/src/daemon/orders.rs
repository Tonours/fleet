//! `fleet order`: one request carried as one change. The daemon records the
//! order with the thread that works on it, against the recipe Etabli installed.

use super::asks::{Asks, bytes_between, optional_text, record, text};
use super::daemon::{async_method, no_params, sync_method};
use super::methods::session_of;
use super::projects::only;
use super::socket::{Access, CallError, CallResult, Methods};
use super::threads::Threads;
use super::threads::relay::{PlanStatus, only_plan_status, plan_text};
use crate::config::schema::ProjectCatalog;
use crate::json::sha256_hex;
use crate::storage::db::{
    NewOrder, Order, OrderFact, OrderPhase, Storage, ThreadRecord, ThreadState,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;

/// The only tier an order runs at (ADR 0055).
const TIER: &str = "standard";
/// The evidence a plan handed over gives.
const PLAN: &str = "plan.ready";
const SCHEMA: i64 = 1;
const MAX_RECIPE_BYTES: usize = 65_536;
const MAX_REASON_BYTES: usize = 500;

/// The part of Etabli's `factory-recipe.json` read here. The order keeps the whole text.
#[derive(Debug, Deserialize)]
struct Recipe {
    tiers: BTreeMap<String, Tier>,
}

#[derive(Debug, Deserialize)]
struct Tier {
    evidence: Vec<Evidence>,
}

#[derive(Debug, Deserialize)]
struct Evidence {
    name: String,
    from: String,
    when: Option<String>,
}

fn evidence(recipe: &str) -> Result<Vec<Evidence>, String> {
    let value: Value = serde_json::from_str(recipe).map_err(|error| error.to_string())?;
    if value["schema_version"] != SCHEMA {
        return Err(format!("its schema_version is not {SCHEMA}"));
    }
    let mut parsed: Recipe = serde_json::from_value(value).map_err(|error| error.to_string())?;
    let tier = parsed
        .tiers
        .remove(TIER)
        .ok_or_else(|| format!("it has no {TIER} tier"))?;
    if tier.evidence.is_empty() {
        return Err(format!("its {TIER} tier asks for no evidence"));
    }
    Ok(tier.evidence)
}

pub struct Orders {
    storage: Rc<Storage>,
    threads: Rc<Threads>,
    projects: ProjectCatalog,
    recipe: PathBuf,
}

impl Orders {
    /// `claude_home` holds the installed `workflow/`, never a branch under review.
    pub fn new(
        storage: Rc<Storage>,
        threads: Rc<Threads>,
        projects: ProjectCatalog,
        claude_home: &str,
    ) -> Self {
        Self {
            storage,
            threads,
            projects,
            recipe: PathBuf::from(claude_home).join("workflow/runtime/factory-recipe.json"),
        }
    }

    fn installed_recipe(&self) -> CallResult<String> {
        let refused = |why: String| {
            CallError::Refused(format!(
                "order start refused: {} cannot be used: {why}",
                self.recipe.display()
            ))
        };
        let text = std::fs::read_to_string(&self.recipe).map_err(|e| refused(e.to_string()))?;
        if text.len() > MAX_RECIPE_BYTES {
            return Err(refused(format!("it is over {MAX_RECIPE_BYTES} bytes")));
        }
        evidence(&text).map_err(refused)?;
        Ok(text)
    }

    /// Admits a request, once: the same request answers its open order.
    pub async fn start(&self, params: Option<&Value>) -> CallResult<Value> {
        let mut fields = record(params)?;
        only(&fields, &["project", "slug", "task", "repo"], "order-start")?;
        let project = text(&fields, "project")?;
        let slug = text(&fields, "slug")?;
        let task = text(&fields, "task")?;
        let Some(spec) = self.projects.get(&project) else {
            return Err(CallError::Range(format!("unknown project {project}")));
        };
        if !spec.orders {
            return Err(CallError::Refused(format!(
                "order start refused: project {project} takes no order; set `orders: true` in its file"
            )));
        }
        let repo = match optional_text(&fields, "repo")? {
            Some(repo) => repo,
            None => match spec.repos.as_slice() {
                [only] => only.clone(),
                [] => {
                    return Err(CallError::Range(format!(
                        "project {project} has no repo: an order changes one"
                    )));
                }
                many => {
                    return Err(CallError::Range(format!(
                        "project {project} has {} repos: pass --repo",
                        many.len()
                    )));
                }
            },
        };
        let request = sha256_hex(&json!([project, slug, repo, task]).to_string());
        if let Some(order) = self.storage.open_order_for(&request)? {
            return self.started(&order, false);
        }
        let recipe = self.installed_recipe()?;
        let order = NewOrder {
            id: self.threads.order_id()?,
            request: request.clone(),
            tier: TIER.into(),
            recipe_digest: sha256_hex(&recipe),
            recipe,
        };
        let id = order.id.clone();
        fields.insert("repo".into(), Value::from(repo));
        // An order asks for its plan itself: neither the project's relay nor
        // its plan adversary runs on it.
        fields.insert("plan".into(), Value::Bool(true));
        let launched = self.threads.start_order(fields, order).await;
        match (self.storage.open_order_for(&request)?, launched) {
            // Another call admitted the same request while this one prepared.
            (Some(order), _) if order.id != id => self.started(&order, false),
            (Some(order), Ok(outcome)) => {
                let mut shown = self.started(&order, true)?;
                shown["outcome"] = json!(outcome.as_str());
                Ok(shown)
            }
            (Some(_), Err(error)) => Err(CallError::other(format!(
                "order {id} is recorded, but its thread did not start: {}; see `fleet order show {id}`",
                error.message()
            ))),
            (None, Err(error)) => Err(error),
            (None, Ok(_)) => Err(CallError::other("the order closed while it started")),
        }
    }

    fn started(&self, order: &Order, created: bool) -> CallResult<Value> {
        let mut shown = self.summary(order)?;
        shown["created"] = Value::Bool(created);
        Ok(shown)
    }

    fn summary(&self, order: &Order) -> CallResult<Value> {
        let state = self
            .storage
            .thread(&order.thread)?
            .map(|thread| thread.state);
        let (who, action) = next(&self.storage, order, state)?;
        Ok(json!({
            "id": order.id,
            "project": order.project,
            "slug": order.slug,
            "phase": order.phase,
            "thread": { "id": order.thread, "state": state },
            "next": { "who": who, "action": action },
        }))
    }

    /// One order in full, or every open one.
    pub fn show(&self, params: Option<&Value>) -> CallResult<Value> {
        let fields = record(params)?;
        only(&fields, &["id"], "order-show")?;
        let Some(id) = optional_text(&fields, "id")? else {
            let open = self.storage.open_orders()?;
            let shown: CallResult<Vec<Value>> =
                open.iter().map(|order| self.summary(order)).collect();
            return Ok(json!({ "orders": shown? }));
        };
        let order = self.known(&id)?;
        let mut shown = self.summary(&order)?;
        let asked = evidence(&order.recipe).map_err(|why| {
            CallError::other(format!("order {id}: its recipe is unusable: {why}"))
        })?;
        let recorded = self.storage.order_facts(&id)?;
        let missing: Vec<Value> = asked
            .iter()
            .filter(|e| e.name != PLAN || plan_digest(&recorded).is_none())
            .map(|e| json!({ "name": e.name, "from": e.from, "when": e.when }))
            .collect();
        let facts: Vec<Value> = recorded
            .into_iter()
            .map(|fact| {
                json!({
                    "at": fact.observed_at,
                    "kind": fact.kind,
                    "by": fact.producer,
                    "body": fact.body,
                })
            })
            .collect();
        for (key, value) in [
            ("repo", json!(order.repo)),
            ("tier", json!(order.tier)),
            ("recipe", json!(order.recipe_digest)),
            ("missing", json!(missing)),
            ("facts", json!(facts)),
            ("createdAt", json!(order.created_at)),
            ("closedAt", json!(order.closed_at)),
        ] {
            shown[key] = value;
        }
        Ok(shown)
    }

    /// Closes an order the owner gives up. Its thread and its branch stay as they are.
    pub fn abandon(&self, params: Option<&Value>) -> CallResult<Value> {
        let fields = record(params)?;
        only(&fields, &["id", "reason"], "order-abandon")?;
        let id = text(&fields, "id")?;
        let reason = text(&fields, "reason")?;
        bytes_between(&reason, MAX_REASON_BYTES, "reason")?;
        let order = self.known(&id)?;
        if !self
            .storage
            .move_order(&order, OrderPhase::Abandoned, "owner", &reason)?
        {
            return Err(CallError::Refused(format!(
                "order abandon refused: order {id} is already {}",
                order.phase
            )));
        }
        self.summary(&self.known(&id)?)
    }

    /// Hands the plan of `thread`'s order over to its build, once Fleet has read
    /// that it is ready. Nobody else says go (ADR 0055).
    pub fn plan(&self, thread: &ThreadRecord) -> CallResult<Value> {
        let refused = |why: String| CallError::refused(format!("order plan refused: {why}"));
        let order = self
            .storage
            .open_order_of(&thread.id)?
            .ok_or_else(|| refused(format!("thread {} carries no open order", thread.id)))?;
        let text = plan_text(&thread.dir).ok_or_else(|| {
            refused("there is no readable PLAN.md at the root of this folder".into())
        })?;
        match only_plan_status(&text) {
            Ok(PlanStatus::Ready) => {}
            Ok(PlanStatus::Draft) => {
                return Err(refused("PLAN.md is a DRAFT: finish it first".into()));
            }
            Ok(PlanStatus::Challenged) => {
                return Err(refused(
                    "PLAN.md is CHALLENGED: ask the owner with `fleet question` what blocks it"
                        .into(),
                ));
            }
            Err(why) => return Err(refused(format!("PLAN.md cannot be used: {why}"))),
        }
        let digest = sha256_hex(&text);
        let facts = self.storage.order_facts(&order.id)?;
        if plan_digest(&facts) != Some(&digest) {
            let phase = match order.phase {
                OrderPhase::Admitted | OrderPhase::Planning => OrderPhase::Building,
                later => later,
            };
            let body = json!({ "digest": digest });
            if !self
                .storage
                .step_order(&order, phase, "plan", "daemon", &body)?
            {
                return Err(refused(format!(
                    "order {} moved meanwhile: run it again",
                    order.id
                )));
            }
        }
        Ok(json!({ "order": order.id, "plan": digest, "answer": "go" }))
    }

    fn known(&self, id: &str) -> CallResult<Order> {
        self.storage
            .order(id)?
            .ok_or_else(|| CallError::Range(format!("unknown order {id}")))
    }
}

/// The digest of the plan last handed over.
fn plan_digest(facts: &[OrderFact]) -> Option<&str> {
    facts
        .iter()
        .rfind(|fact| fact.kind == "plan")
        .and_then(|fact| fact.body["digest"].as_str())
}

/// Who acts next on an order, and on what. A thread's state says nothing of
/// how far its work is: only the phase tells planning from building.
fn next(
    storage: &Storage,
    order: &Order,
    thread: Option<ThreadState>,
) -> CallResult<(&'static str, String)> {
    if order.closed_at.is_some() {
        return Ok(("nobody", format!("the order is {}", order.phase)));
    }
    let abandon = format!(
        "`fleet order abandon {} --reason <text>`, then start it again",
        order.id
    );
    let action = match thread {
        None => format!("its thread is gone: {abandon}"),
        Some(ThreadState::Resolved) => format!("its thread is resolved: {abandon}"),
        Some(ThreadState::Failed) => format!(
            "its thread failed: `fleet thread resolve {}`, {abandon}",
            order.thread
        ),
        Some(ThreadState::Starting) if storage.paused()? => {
            "Fleet is paused: `fleet resume` starts its agent".into()
        }
        Some(ThreadState::Starting) => format!(
            "its agent is starting; if this lasts, look for a dialog in the pane of {}",
            order.thread
        ),
        Some(ThreadState::Blocked) => match storage.open_thread_question(&order.thread)? {
            Some(question) => format!("answer its question: `fleet context --question {question}`"),
            None => format!("its agent is blocked: look at the pane of {}", order.thread),
        },
        Some(ThreadState::Sleeping) => format!(
            "its agent sleeps until an event wakes it, or `fleet thread steer {}`",
            order.thread
        ),
        Some(ThreadState::Working) => {
            let work = match order.phase {
                OrderPhase::Admitted | OrderPhase::Planning => "its agent writes the plan",
                _ => "its agent is at work",
            };
            return Ok(("agent", work.into()));
        }
    };
    Ok(("owner", action))
}

pub(super) fn order_methods(methods: &mut Methods, orders: Orders, asks: &Rc<Asks>) {
    let orders = Rc::new(orders);
    let (plan, asks) = (Rc::clone(&orders), Rc::clone(asks));
    methods.insert(
        "order-plan".into(),
        sync_method(Access::Session, move |params, ctx| {
            no_params(&params, "order-plan")?;
            let states = [ThreadState::Working, ThreadState::Blocked];
            let (_, thread) = asks.thread_caller(&session_of(&(ctx.caller)())?, &states)?;
            plan.plan(&thread)
        }),
    );
    let start = Rc::clone(&orders);
    methods.insert(
        "order-start".into(),
        async_method(Access::OwnerTerminal, move |params, _| {
            let orders = Rc::clone(&start);
            async move { orders.start(params.as_ref()).await }
        }),
    );
    let show = Rc::clone(&orders);
    methods.insert(
        "order-show".into(),
        sync_method(Access::OwnerTerminal, move |params, _| {
            show.show(params.as_ref())
        }),
    );
    methods.insert(
        "order-abandon".into(),
        sync_method(Access::OwnerTerminal, move |params, _| {
            orders.abandon(params.as_ref())
        }),
    );
}
