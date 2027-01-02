//! The daemon's socket methods: each name, its access and its handler.

use super::asks::{optional_text, record, text, thread_activities, to_json};
use super::board::{BoardDeps, board_for, board_item};
use super::daemon::{
    Core, DaemonOptions, async_method, cli_path, config_applied, context_pane_states, no_params,
    sync_method, timeline,
};
use super::desktop_access::DesktopAccess;
use super::desktop_blockages::DesktopBlockages;
use super::exchange::{INTERLOCUTOR, actor, owner_or_direct_chief, owner_or_exchange};
use super::jobs::Jobs;
use super::machine::{self, Machine};
use super::panes::{PaneStateFn, Panes};
use super::socket::{Access, CallError, CallResult, Methods};
use super::tasks::Slot;
use super::threads::cost::Cost;
use crate::config::checks::check_start_in;
use crate::config::schema::{FleetConfig, ProjectCatalog};
use crate::harness::transcripts::{Budget, TurnCache, homedir};
use crate::peer::caller::Caller;
use crate::storage::db::{RunRecord, Storage};
use crate::time::{iso_string, now_ms, parse_ms};
use crate::tools::registry::ToolRegistry;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Emoji names a `react` call may list, per list.
const REACT_MAX: usize = 10;

/// What the socket methods read: the daemon's parts, built by `start_daemon` before the socket.
pub(super) struct MethodDeps<'a> {
    pub ahead_slot: Rc<Slot<super::ahead::Ahead>>,
    pub asks: Rc<super::asks::Asks>,
    pub automations_slot: Rc<Slot<super::automations::Automations>>,
    pub board_deps: Rc<BoardDeps>,
    pub routine_detail: tokio::sync::watch::Receiver<super::routines::Published>,
    pub config: &'a FleetConfig,
    pub config_slot: Rc<Slot<super::config_files::ConfigFiles>>,
    pub core: Rc<Core>,
    pub dispatcher: Rc<super::dispatch::Dispatcher>,
    pub exchanges: Rc<Vec<Rc<super::exchange::Exchange>>>,
    pub jobs: Rc<Jobs>,
    pub linear_slot: Rc<Slot<super::linear::Linear>>,
    pub orders_slot: Rc<Slot<super::orders::Orders>>,
    pub jump: Rc<super::jump::Jump>,
    pub log: Rc<dyn Fn(&str)>,
    pub machine: Rc<Machine>,
    pub mode_fn: Rc<dyn Fn() -> CallResult<Value>>,
    pub options: &'a DaemonOptions,
    pub push: Option<Rc<super::push::Push>>,
    pub panes: Rc<Panes>,
    pub pane_state: PaneStateFn,
    pub pause_fn: Rc<dyn Fn() -> CallResult<Value>>,
    pub projects_slot: Rc<Slot<super::projects::Projects>>,
    pub proposals: Rc<super::proposals::Proposals>,
    pub prs_slot: Rc<Slot<super::prs::Prs>>,
    pub registry: Rc<ToolRegistry>,
    pub reload: Rc<dyn Fn() -> String>,
    pub restart: Rc<dyn Fn() -> String>,
    pub resume_fn: Rc<dyn Fn() -> CallResult<Value>>,
    pub review_slot: Rc<RefCell<Option<super::slack::ReviewStartFn>>>,
    pub run: &'a RunRecord,
    pub slack_slot: Rc<Slot<super::slack::Slack>>,
    pub proofs: Rc<super::proofs::Proofs>,
    pub spend_lock: Rc<tokio::sync::Mutex<()>>,
    pub storage: Rc<Storage>,
    pub threads: Rc<super::threads::Threads>,
}

pub(super) fn mission_methods(
    methods: &mut Methods,
    linear_slot: &Rc<Slot<super::linear::Linear>>,
) {
    for name in ["desktop-ticket", "desktop-plan"] {
        let slot = Rc::clone(linear_slot);
        methods.insert(
            name.into(),
            async_method(Access::OwnerTerminal, move |params, _| {
                let service = slot.get();
                async move {
                    match service {
                        Some(linear) => linear.desktop(name, params).await,
                        None => Ok(json!({"version":1,"state":"unconfigured"})),
                    }
                }
            }),
        );
    }
}

pub(super) fn decision_methods(
    methods: &mut Methods,
    storage: &Rc<Storage>,
    after: impl Fn(&str, &crate::storage::db::QuestionRecord) -> CallResult<()> + 'static,
) {
    let reader = Rc::clone(storage);
    methods.insert(
        "desktop-decision".into(),
        sync_method(Access::OwnerTerminal, move |params, _| {
            super::decisions::read(&reader, params)
        }),
    );
    let writer = Rc::clone(storage);
    methods.insert(
        "desktop-answer".into(),
        sync_method(Access::OwnerTerminal, move |params, _| {
            super::decisions::submit(&writer, params, &after)
        }),
    );
    let reader = Rc::clone(storage);
    let queue = super::desktop_attention::Attention::default();
    methods.insert(
        super::desktop_attention::METHOD.into(),
        sync_method(Access::OwnerTerminal, move |params, _| {
            queue.call(&reader, params)
        }),
    );
}

/// What another Fleet of the owner calls to place a thread on this machine,
/// then to act on it with the other `methods`.
fn machine_methods(methods: &mut Methods, here: Rc<Machine>) {
    let reader = Rc::clone(&here);
    methods.insert(
        machine::READ.into(),
        async_method(Access::OwnerTerminal, move |params, _| {
            let here = Rc::clone(&reader);
            async move { here.read(params.as_ref()).await }
        }),
    );
    let settler = Rc::clone(&here);
    methods.insert(
        machine::SETTLE.into(),
        sync_method(Access::OwnerTerminal, move |params, _| {
            settler.settle(params.as_ref())
        }),
    );
    let viewer = Rc::clone(&here);
    methods.insert(
        machine::VIEW.into(),
        async_method(Access::OwnerTerminal, move |params, _| {
            let here = Rc::clone(&viewer);
            async move { here.view(params.as_ref()).await }
        }),
    );
    let starter = Rc::clone(&here);
    methods.insert(
        machine::START.into(),
        async_method(Access::OwnerTerminal, move |params, _| {
            let here = Rc::clone(&starter);
            async move { here.start(params.as_ref()).await }
        }),
    );
    let relayed: Methods = machine::RELAYED
        .iter()
        .filter_map(|name| Some(((*name).to_string(), methods.get(*name)?.clone())))
        .collect();
    methods.insert(
        machine::CALL.into(),
        async_method(Access::OwnerTerminal, move |params, ctx| {
            let run = here.relayed(params.as_ref()).and_then(|(name, params)| {
                let method = relayed
                    .get(&name)
                    .ok_or_else(|| CallError::other(format!("unknown method {name}")))?;
                Ok((method.handler)(Some(params), ctx))
            });
            async move { run?.await }
        }),
    );
}

/// The owner's access checks. They alone wait for files before they answer.
pub(super) fn access_methods(
    methods: &mut Methods,
    storage: &Rc<Storage>,
    projects: &ProjectCatalog,
    claude_config: PathBuf,
) {
    let access = Rc::new(DesktopAccess::new(
        Rc::clone(storage),
        projects.clone(),
        claude_config,
    ));
    methods.insert(
        super::desktop_access::METHOD.into(),
        async_method(Access::OwnerTerminal, move |params, ctx| {
            Rc::clone(&access).call(params, ctx.signal)
        }),
    );
}

/// The owner's dated look at the blocked agents. It waits for the host.
pub(super) fn blockage_methods(methods: &mut Methods, storage: &Rc<Storage>, panes: &Rc<Panes>) {
    let blockages = Rc::new(DesktopBlockages::new(Rc::clone(storage), Rc::clone(panes)));
    methods.insert(
        super::desktop_blockages::METHOD.into(),
        async_method(Access::OwnerTerminal, move |params, ctx| {
            Rc::clone(&blockages).call(params, ctx.signal)
        }),
    );
}

impl super::proofs::Proofs {
    pub fn register_review(
        self: &Rc<Self>,
        methods: &mut Methods,
        slack: Rc<Slot<super::slack::Slack>>,
    ) {
        let proofs = self.clone();
        methods.insert(
            "desktop-review".into(),
            async_method(Access::OwnerTerminal, move |params, _| {
                let proofs = proofs.clone();
                let service = slack.get();
                async move { proofs.review(service, params).await }
            }),
        );
    }

    pub fn register(self: &Rc<Self>, methods: &mut Methods) {
        for (name, gate) in [
            ("desktop-personal", Access::OwnerTerminal),
            ("desktop-proof", Access::OwnerTerminal),
            ("desktop-proof-file", Access::OwnerTerminal),
            ("proof-report", Access::Session),
        ] {
            let proofs = Rc::clone(self);
            methods.insert(
                name.into(),
                async_method(gate, move |params, ctx| {
                    let proofs = proofs.clone();
                    async move {
                        let session = if name == "proof-report" {
                            Some(session_of(&(ctx.caller)())?)
                        } else {
                            None
                        };
                        proofs.call(name, session.as_deref(), params).await
                    }
                }),
            );
        }
    }
}

/// Every socket method except `hello`, whose manifest lists these.
pub(super) fn socket_methods(deps: MethodDeps<'_>) -> Methods {
    let MethodDeps {
        ahead_slot,
        asks,
        automations_slot,
        board_deps,
        routine_detail,
        config,
        config_slot,
        core,
        dispatcher,
        exchanges,
        jobs,
        linear_slot,
        orders_slot,
        jump,
        log,
        machine,
        mode_fn,
        options,
        push,
        panes,
        pane_state,
        pause_fn,
        projects_slot,
        proposals,
        prs_slot,
        registry,
        reload,
        restart,
        resume_fn,
        review_slot,
        run,
        slack_slot,
        spend_lock,
        proofs,
        storage,
        threads,
    } = deps;
    let mut methods: Methods = HashMap::new();
    {
        // The one review route: the Slack callers and every other entry end here.
        let slot = Rc::clone(&review_slot);
        let storage = Rc::clone(&storage);
        methods.insert(
            "review".into(),
            async_method(Access::Owner, move |params, ctx| {
                let route = slot.borrow().clone();
                // The route runs as the owner, so only the owner and the chief
                // they write to may use it: a specialist, a coordinator or a
                // run for a Slack message keeps its own limits.
                let caller = (ctx.caller)();
                let does = "asks for a review";
                let allowed = owner_or_direct_chief(&storage, &caller, "review", does);
                async move {
                    allowed?;
                    let params = record(params.as_ref())?;
                    if params.keys().any(|key| key != "url") {
                        return Err(CallError::other("review takes only url"));
                    }
                    let url = text(&params, "url")?;
                    let Some((repo, number)) = super::slack::intent::pr_link(&url) else {
                        return Err(CallError::refused(
                            "review refused: give exactly one GitHub pull request URL",
                        ));
                    };
                    let route = route.ok_or_else(|| CallError::other("review is not ready yet"))?;
                    let started = route(
                        json!({ "repo": repo, "number": number }),
                        super::slack::ReviewOrigin::local(iso_string(now_ms())),
                    )
                    .await
                    .map_err(|reason| CallError::refused(format!("review refused: {reason}")))?;
                    Ok(json!({ "thread": started.thread, "label": started.label }))
                }
            }),
        );
    }
    {
        let slot = Rc::clone(&slack_slot);
        let storage = Rc::clone(&storage);
        methods.insert(
            "react".into(),
            async_method(Access::Any, move |params, ctx| {
                let allowed = super::exchange::owner_or_session(&storage, &(ctx.caller)(), "react");
                let slack = slot.get();
                async move {
                    allowed?;
                    let (channel, ts, remove, add) = react_params(params.as_ref())?;
                    let slack = slack
                        .ok_or_else(|| CallError::refused("react needs [slack] configured"))?;
                    let results = slack
                        .change_reactions(&channel, &ts, &remove, &add)
                        .await
                        .map_err(CallError::other)?;
                    Ok(json!({ "channel": channel, "ts": ts, "results": results }))
                }
            }),
        );
    }
    {
        let slot = Rc::clone(&slack_slot);
        let storage = Rc::clone(&storage);
        let core = Rc::clone(&core);
        methods.insert(
            "say".into(),
            async_method(Access::Any, move |params, ctx| {
                let caller = (ctx.caller)();
                let storage_check = Rc::clone(&storage);
                let core_check = Rc::clone(&core);
                let check = move || -> CallResult<()> {
                    super::exchange::owner_or_slack_chief(
                        &storage_check,
                        &caller,
                        |id| core_check.is_inspection(id),
                        "say",
                        "may post to Slack",
                    )?;
                    if storage_check.paused()? {
                        return Err(CallError::refused("say refused: fleet is paused"));
                    }
                    Ok(())
                };
                let initial = check();
                let slack = slot.get();
                async move {
                    initial?;
                    let (target, text, key) = say_params(params.as_ref())?;
                    let slack =
                        slack.ok_or_else(|| CallError::refused("say needs [slack] configured"))?;
                    let may_send = || check().map_err(|err| err.message().to_string());
                    let posted = slack
                        .post_verbatim(&target, &text, key.as_deref(), &may_send)
                        .await
                        .map_err(|reason| {
                            if reason.starts_with("say refused:") {
                                CallError::refused(reason)
                            } else {
                                CallError::other(reason)
                            }
                        })?;
                    Ok(json!({
                        "channel": posted.channel,
                        "ts": posted.ts,
                        "threadTs": posted.thread_ts,
                        "permalink": posted.permalink,
                    }))
                }
            }),
        );
    }
    {
        let (slot, storage) = (Rc::clone(&prs_slot), Rc::clone(&storage));
        methods.insert(
            "merge".into(),
            async_method(Access::Owner, move |params, ctx| {
                let target = super::prs::merge_target(&storage, &(ctx.caller)(), params.as_ref());
                let prs = slot.get();
                async move {
                    let (repo, number) = target?;
                    let prs = prs.ok_or_else(|| CallError::other("gh is not set up"))?;
                    prs.merge(&repo, number).await
                }
            }),
        );
    }
    {
        let slot = Rc::clone(&automations_slot);
        methods.insert(
            "automation-list".into(),
            sync_method(Access::Owner, move |params, _ctx| {
                no_params(&params, "automation-list")?;
                slot.get()
                    .ok_or_else(|| CallError::other("automations are starting"))?
                    .list()
                    .map_err(|error| CallError::other(error.message()))
            }),
        );
    }
    {
        let slot = Rc::clone(&automations_slot);
        methods.insert(
            "automation-acknowledge".into(),
            sync_method(Access::Owner, move |params, ctx| {
                let input = record(params.as_ref())?;
                super::projects::only(&input, &["event"], "automation-acknowledge")?;
                let id = text(&input, "event")?;
                slot.get()
                    .ok_or_else(|| CallError::other("automations are starting"))?
                    .acknowledge(&(ctx.caller)(), &id)
            }),
        );
    }
    {
        let storage = Rc::clone(&storage);
        methods.insert(
            "series".into(),
            sync_method(Access::Any, move |params, ctx| {
                super::exchange::owner_or_session(&storage, &(ctx.caller)(), "series")?;
                no_params(&params, "series")?;
                storage
                    .series(now_ms())
                    .map_err(|error| CallError::other(error.message()))
            }),
        );
    }
    {
        let storage = Rc::clone(&storage);
        let gh = config.binaries.gh.clone();
        methods.insert("metrics".into(), async_method(Access::Any, move |params, ctx| {
            let storage = Rc::clone(&storage);
            let gh = gh.clone();
            let allowed = super::exchange::owner_or_session(&storage, &(ctx.caller)(), "metrics");
            async move {
                allowed?;
                let input = record(params.as_ref())?;
                if input.keys().any(|key| key != "since") {
                    return Err(CallError::range("metrics takes only since"));
                }
                let window = optional_text(&input, "since")?.unwrap_or_else(|| "7d".into());
                let age = super::threads::prune_age_ms(&window).filter(|ms| *ms > 0)
                    .ok_or_else(|| CallError::range("metrics since needs a positive integer s, m, h or d (at most 36500d)"))?;
                let until = now_ms();
                storage.flush_health().map_err(|error| CallError::other(error.message()))?;
                let (mut metrics, reviews) = storage.metrics(&iso_string(until-age), &iso_string(until))?;
                crate::health::set_open_files_limit(&mut metrics["health"], crate::peer::native::file_limits::read().map(|limit|limit.soft));
                metrics_github(&mut metrics, &reviews, gh.as_deref()).await;
                Ok(metrics)
            }
        }));
    }
    {
        let storage = Rc::clone(&storage);
        methods.insert(
            "timeline".into(),
            sync_method(Access::Any, move |params, ctx| {
                super::exchange::owner_or_session(&storage, &(ctx.caller)(), "timeline")?;
                timeline(&storage, params.as_ref())
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        let storage = Rc::clone(&storage);
        methods.insert(
            "day".into(),
            sync_method(Access::Any, move |params, ctx| {
                super::exchange::owner_or_session(&storage, &(ctx.caller)(), "day")?;
                asks.day(params.as_ref())
            }),
        );
    }
    for (name, action) in [("ahead-list", "list"), ("ahead-cancel", "cancel")] {
        let slot = Rc::clone(&ahead_slot);
        methods.insert(
            name.into(),
            sync_method(Access::Owner, move |params, ctx| {
                let ahead = slot
                    .get()
                    .ok_or_else(|| CallError::other("ahead is starting"))?;
                let caller = (ctx.caller)();
                match action {
                    "list" => ahead.list(&caller, params.as_ref()),
                    _ => ahead.cancel(&caller, params.as_ref()),
                }
            }),
        );
    }
    for name in ["ahead-show", "ahead-retry", "ahead-settle", "ahead-publish"] {
        let slot = Rc::clone(&ahead_slot);
        methods.insert(
            name.into(),
            async_method(Access::Owner, move |params, ctx| {
                let ahead = slot.get();
                let caller = (ctx.caller)();
                async move {
                    let ahead = ahead.ok_or_else(|| CallError::other("ahead is starting"))?;
                    match name {
                        "ahead-show" => ahead.show(&caller, params.as_ref()).await,
                        "ahead-retry" => ahead.retry(&caller, params.as_ref()).await,
                        "ahead-settle" => ahead.settle(&caller, params.as_ref()).await,
                        _ => ahead.publish(&caller, params.as_ref()).await,
                    }
                }
            }),
        );
    }
    {
        let storage = Rc::clone(&storage);
        let slack = Rc::clone(&slack_slot);
        let push = push.clone();
        let run_id = run.id;
        let mode = config.mode.clone();
        methods.insert(
            "status".into(),
            sync_method(Access::Public, move |_, _| {
                Ok(json!({
                    "pid": std::process::id(),
                    "run": to_json(&storage.run(run_id)?),
                    "previousRun": to_json(&storage.previous_run(run_id)?),
                    "storage": to_json(&storage.settings()?),
                    "paused": storage.paused()?,
                    "mode": mode,
                    "modeError": storage.mode_hold(),
                    "slack": slack
                        .get()
                        .map_or_else(|| super::slack::SlackStatus::Off.to_string(), |slack| slack.status()),
                    "push": push.as_ref().map_or_else(|| "off".to_string(), |push| push.status()),
                }))
            }),
        );
    }
    {
        let deps = Rc::clone(&board_deps);
        let dir = config.sources.routines.clone();
        methods.insert(
            "schedule-list".into(),
            async_method(Access::Any, move |params, ctx| {
                let deps = Rc::clone(&deps);
                let dir = dir.clone();
                let caller = (ctx.caller)();
                async move {
                    super::exchange::owner_or_session(&deps.storage, &caller, "schedule-list")?;
                    super::schedules::page(&deps, dir.as_deref(), params.as_ref()).await
                }
            }),
        );
    }
    {
        let deps = Rc::clone(&board_deps);
        let slot = Rc::clone(&config_slot);
        let dir = config.sources.routines.clone();
        methods.insert(
            "schedule-show".into(),
            async_method(Access::Owner, move |params, ctx| {
                let deps = Rc::clone(&deps);
                let previous = routine_detail.borrow().1.clone();
                let files = slot.get();
                let dir = dir.clone();
                let caller = (ctx.caller)();
                async move {
                    let mut detail =
                        super::schedules::show_with_previous(&deps, params.as_ref(), previous)
                            .await?;
                    let task = &detail["task"];
                    let id = task["id"]
                        .as_str()
                        .ok_or_else(|| CallError::range("Missing task identity."))?;
                    let external = task["source"] == "routine";
                    let editor = if !matches!(caller, Caller::Owner) {
                        Err(CallError::refused("Only the owner can edit this schedule."))
                    } else if external {
                        let timezone = deps.fleet.timezone.clone();
                        let name = id.to_owned();
                        let producer = tokio::task::spawn_blocking(move || {
                            super::schedules::producer_for(
                                dir.as_deref(),
                                &name,
                                &timezone,
                                Path::new(&homedir()),
                            )
                        })
                        .await
                        .map_err(|e| CallError::other(e.to_string()))?;
                        match producer {
                            Ok(producer) => producer.invoke(None).await,
                            Err(error) => Err(error),
                        }
                    } else {
                        files
                            .ok_or_else(|| CallError::other("config files are not ready"))?
                            .schedule_editor(id)
                    };
                    detail["editor"] =
                        editor.unwrap_or_else(|error| json!({"error":error.message()}));
                    Ok(detail)
                }
            }),
        );
    }
    {
        let storage = Rc::clone(&storage);
        methods.insert(
            "group-questions".into(),
            sync_method(Access::Any, move |params, ctx| {
                super::decisions::register(&storage, &(ctx.caller)(), params)
            }),
        );
    }
    mission_methods(&mut methods, &linear_slot);
    proofs.register(&mut methods);
    proofs.register_review(&mut methods, slack_slot.clone());
    let catalog = Rc::new(super::conversation::ProfileCatalog {
        agent: config
            .agents
            .iter()
            .find(|a| a.name == super::exchange::INTERLOCUTOR)
            .cloned(),
        profiles: config.profiles.clone(),
        github_orgs: config.github.orgs.clone(),
    });
    {
        let db = Rc::clone(&storage);
        let homes = core.homes.clone();
        methods.insert(
            super::conversation::stream::METHOD.into(),
            async_method(Access::OwnerTerminal, move |params, _| {
                super::conversation::stream::call(Rc::clone(&db), homes.clone(), params)
            }),
        );
    }
    {
        let draft = Rc::new(super::draft_change::DraftChange::new(
            Rc::clone(&storage),
            Rc::clone(&dispatcher),
            config.binaries.git.clone(),
            options.data_dir.join("draft-change"),
        ));
        methods.insert(
            super::draft_change::METHOD.into(),
            async_method(Access::OwnerTerminal, move |params, ctx| {
                Rc::clone(&draft).call(params, ctx.signal)
            }),
        );
    }
    {
        let core = Rc::clone(&core);
        let db = Rc::clone(&storage);
        methods.insert(
            super::conversation::skills::METHOD.into(),
            async_method(Access::OwnerTerminal, {
                let homes = core.homes.clone();
                move |params, _| {
                    super::conversation::skills::call(
                        homes.clone(),
                        crate::harness::transcripts::homedir(),
                        params,
                    )
                }
            }),
        );
        methods.insert(
            super::conversation::stop::METHOD.into(),
            sync_method(Access::OwnerTerminal, move |params, _| {
                super::conversation::stop::call(&db, &core, params)
            }),
        );
    }
    for name in [
        "desktop-conversation",
        "desktop-message",
        "desktop-fresh",
        "desktop-agent-history",
        "desktop-agent-message",
        "desktop-advice",
        "desktop-approve-advice",
        "desktop-operation",
        "desktop-read",
        "desktop-watch",
    ] {
        let core = Rc::clone(&core);
        let on_fatal = Rc::clone(&options.on_fatal);
        let exchange_dir = options
            .data_dir
            .join("exchange")
            .to_string_lossy()
            .into_owned();
        let catalog = Rc::clone(&catalog);
        let threads = Rc::clone(&threads);
        let board = Rc::clone(&board_deps);
        methods.insert(
            name.into(),
            sync_method(Access::OwnerTerminal, move |params, _| {
                let value = super::conversation::call(
                    Rc::clone(&board),
                    Rc::clone(&core),
                    &catalog,
                    &exchange_dir,
                    Rc::clone(&on_fatal),
                    name,
                    params,
                )?;
                if name == "desktop-agent-message"
                    && let Some(thread) = value["message"]["thread"].as_str()
                {
                    threads.messaged(thread);
                }
                Ok(value)
            }),
        );
    }
    {
        let threads = Rc::clone(&threads);
        decision_methods(&mut methods, &storage, move |t, q| threads.answered(t, q));
    }
    access_methods(
        &mut methods,
        &storage,
        &board_deps.fleet.projects,
        core.claude_trust.clone(),
    );
    blockage_methods(&mut methods, &storage, &panes);
    orders_slot.set(Rc::new(super::orders::Orders::new(
        Rc::clone(&storage),
        Rc::clone(&threads),
        board_deps.fleet.projects.clone(),
        &core.homes.claude,
        super::orders::OrderTools {
            gh: config.binaries.gh.clone(),
            git: config.binaries.git.clone(),
            log: Rc::clone(&log),
            stopping: {
                let core = Rc::clone(&core);
                Rc::new(move || core.stopping.get())
            },
            data: options.data_dir.join("orders"),
            lines: options.config_dir.join("workflows"),
            homes: core.homes.clone(),
            reading: Rc::clone(&spend_lock),
            fleet: [options.data_dir.join("bin/fleet"), cli_path(&options.cli)],
            machine: crate::peer::native::host_name(),
            install: super::orders::detect_install(
                &cli_path(&options.cli),
                &options.data_dir,
                std::env::var("HERDR_PLUGIN_ROOT").ok().as_deref(),
            ),
        },
    )));
    if let Some(orders) = orders_slot.get() {
        super::orders::order_methods(&mut methods, orders, &asks);
    }
    for name in ["desktop-feed", "desktop-reviews"] {
        let orgs = config.github.orgs.clone();
        let storage = Rc::clone(&storage);
        methods.insert(
            name.into(),
            sync_method(Access::Any, move |params, ctx| {
                super::exchange::owner_or_session(&storage, &(ctx.caller)(), name)?;
                if name == "desktop-feed" {
                    super::desktop::feed(&storage, params.as_ref())
                } else {
                    super::desktop::reviews_in_orgs(&storage, params.as_ref(), &orgs)
                }
            }),
        );
    }
    {
        let deps = Rc::clone(&board_deps);
        let hub = Rc::clone(&dispatcher);
        let chief = config.agents.iter().find(|a| a.name == INTERLOCUTOR);
        let message_capability =
            super::conversation::default_message_capability(chief, &config.profiles);
        methods.insert(
            "desktop-snapshot".into(),
            async_method(Access::Any, move |params, ctx| {
                let deps = Rc::clone(&deps);
                let hub = Rc::clone(&hub);
                let message_capability = message_capability.clone();
                async move {
                    let caller = (ctx.caller)();
                    super::exchange::owner_or_session(&deps.storage, &caller, "desktop-snapshot")?;
                    let window = super::desktop::window(params.as_ref(), true)?;
                    let elsewhere =
                        matches!(caller, Caller::Owner).then(|| hub.elsewhere_views(now_ms()));
                    let mut snap =
                        super::board::snapshot_with_window(&deps, Some(window), elsewhere).await?;
                    super::board::withhold_arguments(&deps.storage, &caller, &mut snap)?;
                    if let Some(desktop) = snap.get_mut("desktop").and_then(Value::as_object_mut) {
                        desktop.insert("chiefActions".into(), json!(message_capability.available));
                        desktop.insert("messageCapability".into(), json!(message_capability));
                    }
                    Ok(snap)
                }
            }),
        );
    }
    {
        let deps = Rc::clone(&board_deps);
        let hub = Rc::clone(&dispatcher);
        methods.insert(
            "board".into(),
            async_method(Access::Any, move |params, ctx| {
                let (deps, hub) = (Rc::clone(&deps), Rc::clone(&hub));
                async move {
                    super::exchange::owner_or_session(&deps.storage, &(ctx.caller)(), "board")?;
                    no_params(&params, "board")?;
                    let caller = (ctx.caller)();
                    let mut board = board_for(&deps, &caller).await?;
                    hub.show(&caller, &mut board, now_ms());
                    Ok(board)
                }
            }),
        );
    }
    {
        let storage = Rc::clone(&storage);
        methods.insert(
            "item".into(),
            sync_method(Access::Owner, move |params, ctx| {
                if !super::routing::trusted_reader(&storage, &(ctx.caller)())? {
                    return Err(CallError::refused(format!(
                        "item refused: only the owner or {INTERLOCUTOR} reads dashboard details"
                    )));
                }
                board_item(&storage, params.as_ref(), None)
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        let pane_state = Rc::clone(&pane_state);
        let storage = Rc::clone(&storage);
        let core = Rc::clone(&core);
        let jobs = Rc::clone(&jobs);
        let starts = Rc::clone(&threads);
        let board = Rc::clone(&board_deps);
        let context_turns = Arc::new(Mutex::new(TurnCache::default()));
        methods.insert(
            "context".into(),
            async_method(Access::Any, move |params, ctx| {
                let asks = Rc::clone(&asks);
                let pane_state = Rc::clone(&pane_state);
                let storage = Rc::clone(&storage);
                let core = Rc::clone(&core);
                let jobs = Rc::clone(&jobs);
                let starts = Rc::clone(&starts);
                let board = Rc::clone(&board);
                let context_turns = Arc::clone(&context_turns);
                async move {
                    // A late scan may hide a session: refuse (retryable)
                    // rather than answer it with the reduced view.
                    ctx.refuse_if_late_and_unknown()?;
                    if super::coordination_context::memory_requested(params.as_ref())? {
                        return asks.memory(&(ctx.caller)());
                    }
                    let index = super::coordination_context::requested(params.as_ref())?;
                    let ids = super::coordination_context::ids_requested(params.as_ref())?;
                    if let Some(recalled) = super::routing::recall(&storage, &(ctx.caller)(), params.as_ref())? {
                        return Ok(recalled);
                    }
                    let mut context = match asks.context_view(&(ctx.caller)(), params.as_ref(), index)? {
                        Value::Object(map) => map,
                        other => return Ok(other),
                    };
                    let listed = match context.get("threads") {
                        Some(Value::Array(listed)) => listed.iter().filter(|row| {
                            ids.as_ref().is_none_or(|ids| super::coordination_context::matches_id(row, ids))
                        }).cloned().collect::<Vec<_>>(),
                        _ => Vec::new(),
                    };
                    let states = context_pane_states(&listed, &pane_state).await?;
                    let activity_items: Vec<(String, Value)> = listed
                        .iter()
                        .zip(&states)
                        .map(|(thread, pane)| {
                            let id = thread
                                .as_object()
                                .and_then(|map| map.get("id"))
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string();
                            (id, pane.clone())
                        })
                        .collect();
                    let full_listing =
                        ids.is_none() && context.get("project").is_none_or(Value::is_null);
                    let activities = thread_activities(
                        &storage,
                        &core.homes,
                        &activity_items,
                        now_ms(),
                        context_turns,
                        full_listing,
                    )
                    .await?;
                    let mut threads = Vec::with_capacity(listed.len());
                    for ((mut thread, pane), activity) in
                        listed.into_iter().zip(states).zip(activities)
                    {
                        if let Value::Object(map) = &mut thread {
                            let id = map
                                .get("id")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string();
                            map.insert("activity".into(), activity);
                            map.insert("jobs".into(), Value::Array(jobs.listed(&id)));
                            map.insert("pane".into(), pane);
                        }
                        threads.push(thread);
                    }
                    if let Some(ids) = ids {
                        let questions = context.get("questions").and_then(Value::as_array)
                            .into_iter().flatten().filter(|row| super::coordination_context::matches_id(row, &ids))
                            .collect::<Vec<_>>();
                        return Ok(json!({"threads":threads,"questions":questions}));
                    }
                    context.insert("threads".into(), Value::Array(threads));
                    if super::routing::trusted_reader(&storage,&(ctx.caller)())? {
                        let recent=storage.recent_source_events(20)?;
                        if !recent.is_empty() {context.insert("sourceEvents".into(),json!(recent.iter().map(|event|json!({"id":event.id,"source":event.source,"key":event.key,"state":event.state,
                            "summary":super::slack::redact::redact(&event.text).chars().take(300).collect::<String>(),"context":format!("fleet context --event {}",event.id)})).collect::<Vec<_>>()));}
                        match starts.queue_list()?.get("items") {
                            Some(Value::Array(items)) if !items.is_empty() => {
                                context.insert("queue".into(), Value::Array(items.clone()));
                            }
                            _ => {}
                        }
                    }
                    if index {
                        return super::coordination_context::index(&Value::Object(context));
                    }
                    if super::exchange::direct_chief(&storage, &(ctx.caller)())?
                        && let Some(messages) = super::conversation::owner_messages(&storage, &board.fleet.timezone)?
                    {
                        // First: a harness shows the start of a long output, and the
                        // next pane gets the end of this screen.
                        context.shift_insert(0, "ownerMessages".into(), messages);
                    }
                    Ok(Value::Object(context))
                }
            }),
        );
    }
    for method in ["watchdog-snapshot", "watchdog-report"] {
        let storage = Rc::clone(&storage);
        let panes = Rc::clone(&panes);
        let core = Rc::clone(&core);
        let threads = Rc::clone(&threads);
        let policy = config.superagent.watchdog.clone();
        let has_interlocutor = config
            .agents
            .iter()
            .any(|agent| agent.name == super::exchange::INTERLOCUTOR);
        let inspection = config
            .agents
            .iter()
            .find(|agent| agent.name == "chief-of-staff")
            .map(|agent| {
                json!({
                    "harness": crate::config::schema::harness_value(&agent.harness),
                    "binary": config.binaries.harness(agent.harness.kind),
                })
            });
        let launch = json!({
            "mode": config.mode,
            "homes": {
                "claude": config.homes.claude,
                "codex": config.homes.codex,
                "pi": config.homes.pi,
            },
            "inspection": inspection,
        });
        methods.insert(
            method.into(),
            async_method(Access::Owner, move |params, ctx| {
                let storage = Rc::clone(&storage);
                let panes = Rc::clone(&panes);
                let core = Rc::clone(&core);
                let threads = Rc::clone(&threads);
                let policy = policy.clone();
                let launch = launch.clone();
                async move {
                    super::watchdog::owner_only(&(ctx.caller)())?;
                    if method == "watchdog-snapshot" {
                        let fields = record(params.as_ref())?;
                        if fields.keys().any(|key| key != "id") {
                            return Err(CallError::range("watchdog-snapshot takes only id"));
                        }
                        let mut snapshot = super::watchdog::snapshot(
                            &storage,
                            &panes,
                            &core.homes,
                            &text(&fields, "id")?,
                        )
                        .await?;
                        // The mode and homes this daemon runs, so the
                        // watchdog judges under them.
                        if let Some(fields) = snapshot.as_object_mut()
                            && fields.get("paused") != Some(&Value::Bool(true))
                        {
                            fields.insert("launch".into(), launch);
                        }
                        Ok(snapshot)
                    } else {
                        super::watchdog::report_for_daemon(
                            &storage,
                            &panes,
                            &core.homes,
                            &threads,
                            &policy,
                            &(ctx.caller)(),
                            params.as_ref(),
                            has_interlocutor,
                        )
                        .await
                    }
                }
            }),
        );
    }
    for (method, following) in [("thread-follow", true), ("thread-handback", false)] {
        let storage = Rc::clone(&storage);
        methods.insert(
            method.into(),
            sync_method(Access::Any, move |params, ctx| {
                super::routing::subscription(&storage, &(ctx.caller)(), params.as_ref(), following)
            }),
        );
    }
    {
        let storage = Rc::clone(&storage);
        let threads = Rc::clone(&threads);
        methods.insert(
            "thread-steer".into(),
            sync_method(Access::Owner, move |params, ctx| {
                let sent = super::routing::steer(&storage, &(ctx.caller)(), params.as_ref())?;
                let thread = params
                    .as_ref()
                    .and_then(|params| params["id"].as_str())
                    .and_then(|id| super::asks::thread_of_ref(&storage, id).ok());
                if let Some(thread) = thread {
                    threads.steered(&thread.id);
                }
                Ok(sent)
            }),
        );
    }
    {
        let jobs = Rc::clone(&jobs);
        methods.insert(
            "job-stop".into(),
            async_method(Access::Any, move |params, ctx| {
                let jobs = Rc::clone(&jobs);
                async move {
                    let input = record(params.as_ref())?;
                    if input.keys().any(|key| key != "id") {
                        return Err(CallError::range("job-stop takes only id"));
                    }
                    jobs.stop_job(&(ctx.caller)(), &text(&input, "id")?).await
                }
            }),
        );
    }
    let starter = Rc::clone(&dispatcher);
    methods.insert(
        "thread-start".into(),
        async_method(Access::Any, move |params, ctx| {
            let dispatcher = Rc::clone(&starter);
            async move { dispatcher.start(&(ctx.caller)(), params.as_ref()).await }
        }),
    );
    {
        let threads = Rc::clone(&threads);
        methods.insert(
            "queue".into(),
            sync_method(Access::Any, move |params, _| {
                no_params(&params, "queue")?;
                threads.queue_list()
            }),
        );
    }
    {
        let storage = Rc::clone(&storage);
        methods.insert(
            "followup-add".into(),
            sync_method(Access::Any, move |params, ctx| {
                super::followups::add(&storage, &(ctx.caller)(), params.as_ref(), now_ms())
            }),
        );
    }
    {
        let storage = Rc::clone(&storage);
        methods.insert(
            "followup-list".into(),
            sync_method(Access::Any, move |params, ctx| {
                no_params(&params, "followup-list")?;
                super::followups::list(&storage, &(ctx.caller)())
            }),
        );
    }
    {
        let storage = Rc::clone(&storage);
        methods.insert(
            "followup-cancel".into(),
            sync_method(Access::Any, move |params, ctx| {
                super::followups::cancel(&storage, &(ctx.caller)(), params.as_ref(), now_ms())
            }),
        );
    }
    {
        let threads = Rc::clone(&threads);
        methods.insert(
            "queue-remove".into(),
            sync_method(Access::Any, move |params, ctx| {
                threads.queue_remove(&(ctx.caller)(), params.as_ref())
            }),
        );
    }
    {
        let threads = Rc::clone(&threads);
        methods.insert(
            "queue-max".into(),
            sync_method(Access::Any, move |params, ctx| {
                threads.queue_max(&(ctx.caller)(), params.as_ref())
            }),
        );
    }
    {
        let threads = Rc::clone(&threads);
        methods.insert(
            "queue-hold".into(),
            sync_method(Access::Any, move |params, ctx| {
                threads.queue_hold(&(ctx.caller)(), params.as_ref())
            }),
        );
    }
    {
        let slot = Rc::clone(&projects_slot);
        methods.insert(
            "project-add".into(),
            sync_method(Access::Any, move |params, ctx| match slot.get() {
                Some(projects) => projects.add(&(ctx.caller)(), params.as_ref()),
                None => Err(CallError::other("projects are not ready")),
            }),
        );
    }
    {
        let slot = Rc::clone(&config_slot);
        let storage = Rc::clone(&storage);
        methods.insert(
            "config-show".into(),
            sync_method(Access::Owner, move |params, ctx| {
                if !super::routing::trusted_reader(&storage, &(ctx.caller)())? {
                    return Err(CallError::refused(format!(
                        "config show refused: only the owner or {INTERLOCUTOR} reads configuration"
                    )));
                }
                match slot.get() {
                    Some(files) => files.show(params.as_ref()),
                    None => Err(CallError::other("config files are not ready")),
                }
            }),
        );
    }
    {
        let slot = Rc::clone(&config_slot);
        let dir = config.sources.routines.clone();
        let timezone = config.timezone.clone();
        methods.insert(
            "schedule-edit".into(),
            async_method(Access::Owner, move |params, ctx| {
                let caller = (ctx.caller)();
                let files = slot.get();
                let dir = dir.clone();
                let timezone = timezone.clone();
                async move {
                    if !matches!(caller, Caller::Owner) {
                        return Err(CallError::refused("only the owner can edit schedules"));
                    }
                    if params
                        .as_ref()
                        .and_then(|p| p["id"].as_str())
                        .is_some_and(|id| id.starts_with("routine:"))
                    {
                        let (id, rev, changes) =
                            super::schedules::producer::edit_args(params.as_ref())?;
                        let producer = tokio::task::spawn_blocking(move || {
                            super::schedules::producer_for(
                                dir.as_deref(),
                                &id,
                                &timezone,
                                Path::new(&homedir()),
                            )
                        })
                        .await
                        .map_err(|e| CallError::other(e.to_string()))??;
                        return producer.invoke(Some((rev, changes))).await;
                    }
                    files
                        .ok_or_else(|| CallError::other("config files are not ready"))?
                        .edit_schedule(&caller, params.as_ref())
                }
            }),
        );
    }
    {
        let slot = Rc::clone(&config_slot);
        methods.insert(
            "config-put".into(),
            sync_method(Access::Any, move |params, ctx| match slot.get() {
                Some(files) => files.put(&(ctx.caller)(), params.as_ref()),
                None => Err(CallError::other("config files are not ready")),
            }),
        );
    }
    {
        let slot = Rc::clone(&config_slot);
        methods.insert(
            "config-remove".into(),
            sync_method(Access::Any, move |params, ctx| match slot.get() {
                Some(files) => files.remove(&(ctx.caller)(), params.as_ref()),
                None => Err(CallError::other("config files are not ready")),
            }),
        );
    }
    {
        let restart = Rc::clone(&restart);
        methods.insert(
            "restart".into(),
            sync_method(Access::Owner, move |params, _| {
                no_params(&params, "restart")?;
                let outcome = restart();
                if outcome != "restarting" {
                    return Err(CallError::other(outcome));
                }
                Ok(json!({ "restarting": true }))
            }),
        );
    }
    {
        let threads = Rc::clone(&threads);
        let storage = Rc::clone(&storage);
        methods.insert(
            "thread-handover".into(),
            async_method(Access::Any, move |params, ctx| {
                let (threads, storage) = (Rc::clone(&threads), Rc::clone(&storage));
                async move {
                    let caller = (ctx.caller)();
                    actor(&storage, &caller, "thread handover", "hands a thread over")?;
                    if params
                        .as_ref()
                        .is_none_or(|fields| fields.get("cancel").is_none())
                    {
                        threads
                            .when_free(params.as_ref(), &super::threads::HANDOVER_PARAMS)
                            .await;
                    }
                    Ok(threads.handover(&caller, params.as_ref()).await?.to_value())
                }
            }),
        );
    }
    {
        let threads = Rc::clone(&threads);
        methods.insert(
            "thread-resolve".into(),
            async_method(Access::Owner, move |params, ctx| {
                let threads = Rc::clone(&threads);
                async move {
                    let caller = (ctx.caller)();
                    Ok(threads
                        .resolve_for(&caller, params.as_ref())
                        .await?
                        .to_value())
                }
            }),
        );
    }
    {
        let threads = Rc::clone(&threads);
        methods.insert(
            "thread-sleep".into(),
            async_method(Access::Owner, move |params, _| {
                let threads = Rc::clone(&threads);
                async move { threads.sleep_owner(params.as_ref()).await }
            }),
        );
    }
    {
        let threads = Rc::clone(&threads);
        let storage = Rc::clone(&storage);
        methods.insert(
            "thread-prune".into(),
            async_method(Access::Owner, move |params, ctx| {
                let threads = Rc::clone(&threads);
                let storage = Rc::clone(&storage);
                async move {
                    owner_or_exchange(&storage, &(ctx.caller)(), "thread prune", "prunes threads")?;
                    threads.prune(params.as_ref()).await
                }
            }),
        );
    }
    {
        let cost = Rc::new(Cost {
            storage: Rc::clone(&storage),
            homes: core.homes.clone(),
            lock: Rc::clone(&spend_lock),
            budget: Budget::default(),
        });
        methods.insert(
            "thread-cost".into(),
            async_method(Access::Any, move |params, ctx| {
                let cost = Rc::clone(&cost);
                async move { cost.call(&(ctx.caller)(), params.as_ref()).await }
            }),
        );
    }
    {
        let threads = Rc::clone(&threads);
        methods.insert(
            "thread-done".into(),
            sync_method(Access::Session, move |params, ctx| {
                Ok(threads.done(&(ctx.caller)(), params.as_ref())?.to_value())
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        methods.insert(
            "ask-result".into(),
            sync_method(Access::Any, move |params, ctx| {
                Ok(to_json(
                    &asks.ask_result_by(&(ctx.caller)(), params.as_ref())?,
                ))
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        methods.insert(
            "ask".into(),
            async_method(Access::Session, move |params, ctx| {
                let asks = Rc::clone(&asks);
                async move {
                    let session = session_of(&(ctx.caller)())?;
                    asks.ask(&session, params.as_ref(), &ctx.signal).await
                }
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        methods.insert(
            "ask-thread".into(),
            async_method(Access::Session, move |params, ctx| {
                let asks = Rc::clone(&asks);
                async move {
                    let session = session_of(&(ctx.caller)())?;
                    asks.ask_thread(&session, params.as_ref(), &ctx.signal)
                        .await
                }
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        methods.insert(
            "answer".into(),
            sync_method(Access::Session, move |params, ctx| {
                asks.answer(&session_of(&(ctx.caller)())?, params.as_ref())
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        methods.insert(
            "question".into(),
            sync_method(Access::Session, move |params, ctx| {
                asks.question(&session_of(&(ctx.caller)())?, params.as_ref())
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        methods.insert(
            "answer-question".into(),
            sync_method(Access::Owner, move |params, ctx| {
                Ok(to_json(&asks.answer_by(&(ctx.caller)(), params.as_ref())?))
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        let storage = Rc::clone(&storage);
        methods.insert(
            "escalate".into(),
            sync_method(Access::Owner, move |params, _| {
                let q = asks.escalate(params.as_ref())?;
                let mut result = to_json(&q);
                super::decisions::annotate(&storage, &q, &mut result)?;
                Ok(result)
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        methods.insert(
            "answer-worker".into(),
            sync_method(Access::Session, move |params, ctx| {
                Ok(to_json(&asks.answer_worker(
                    &session_of(&(ctx.caller)())?,
                    params.as_ref(),
                )?))
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        methods.insert(
            "withdraw-question".into(),
            sync_method(Access::Session, move |params, ctx| {
                Ok(to_json(&asks.withdraw_question(
                    &session_of(&(ctx.caller)())?,
                    params.as_ref(),
                )?))
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        methods.insert(
            "agent-inbox".into(),
            sync_method(Access::Session, move |params, ctx| {
                asks.private_inbox(&session_of(&(ctx.caller)())?, params.as_ref())
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        methods.insert(
            "work-report".into(),
            sync_method(Access::Session, move |params, ctx| {
                asks.report_work(&session_of(&(ctx.caller)())?, params.as_ref())
            }),
        );
    }
    {
        let asks = Rc::clone(&asks);
        methods.insert(
            "note".into(),
            sync_method(Access::Session, move |params, ctx| {
                asks.note(&session_of(&(ctx.caller)())?, params.as_ref())
            }),
        );
    }
    {
        let proposals = Rc::clone(&proposals);
        methods.insert(
            "propose".into(),
            sync_method(Access::Session, move |params, ctx| {
                Ok(proposals
                    .propose(&session_of(&(ctx.caller)())?, params.as_ref())?
                    .to_value())
            }),
        );
    }
    {
        let proposals = Rc::clone(&proposals);
        methods.insert(
            "remember".into(),
            sync_method(Access::Session, move |params, ctx| {
                Ok(proposals
                    .remember(&session_of(&(ctx.caller)())?, params.as_ref())?
                    .to_value())
            }),
        );
    }
    {
        let jobs = Rc::clone(&jobs);
        methods.insert(
            "run".into(),
            sync_method(Access::OwnerTerminal, move |params, _| {
                jobs.run(params.as_ref())
            }),
        );
    }
    {
        let proposals = Rc::clone(&proposals);
        let restart = Rc::clone(&reload);
        methods.insert(
            "approve".into(),
            sync_method(Access::Owner, move |params, ctx| {
                let approved = proposals.approve(&(ctx.caller)(), params.as_ref())?;
                Ok(config_applied(&approved, to_json(&approved), &restart))
            }),
        );
    }
    {
        let proposals = Rc::clone(&proposals);
        methods.insert(
            "reject".into(),
            sync_method(Access::Owner, move |params, ctx| {
                Ok(to_json(
                    &proposals.reject(&(ctx.caller)(), params.as_ref())?,
                ))
            }),
        );
    }
    {
        let proposals = Rc::clone(&proposals);
        methods.insert(
            "settle".into(),
            sync_method(Access::Owner, move |params, ctx| {
                Ok(to_json(
                    &proposals.settle(&(ctx.caller)(), params.as_ref())?,
                ))
            }),
        );
    }
    {
        let jump = Rc::clone(&jump);
        methods.insert(
            "jump".into(),
            async_method(Access::Owner, move |params, _| {
                let jump = Rc::clone(&jump);
                async move { jump.jump(params.as_ref()).await }
            }),
        );
    }
    {
        let pause = Rc::clone(&pause_fn);
        methods.insert(
            "pause".into(),
            sync_method(Access::Owner, move |_, _| pause()),
        );
    }
    {
        let resume = Rc::clone(&resume_fn);
        methods.insert(
            "resume".into(),
            sync_method(Access::Owner, move |_, _| resume()),
        );
    }
    {
        let mode = Rc::clone(&mode_fn);
        methods.insert(
            "mode".into(),
            sync_method(Access::Public, move |params, _| {
                no_params(&params, "mode")?;
                mode()
            }),
        );
    }
    {
        let fleet = options.data_dir.join("bin").join("fleet");
        methods.insert(
            "phone-pair".into(),
            sync_method(Access::OwnerTerminal, move |params, _| {
                no_params(&params, "phone-pair")?;
                Ok(json!({ "fleet": fleet.to_string_lossy() }))
            }),
        );
    }
    methods.insert(
        "phone-test".into(),
        async_method(Access::OwnerTerminal, move |params, _| {
            let push = push.clone();
            async move {
                let phone = optional_text(&record(params.as_ref())?, "phone")?;
                let push = push.ok_or_else(|| {
                    CallError::refused("fleet.toml has no [firebase], so no alert goes to a phone")
                })?;
                push.test(phone.as_deref()).await
            }
        }),
    );
    {
        let core = Rc::clone(&core);
        let restart = Rc::clone(&restart);
        let launchd = options.restart.is_some();
        let running = config.mode.clone();
        let held = storage.mode_hold().is_some();
        let config_dir = options.config_dir.clone();
        let data_dir = options.data_dir.clone();
        let registry = Rc::clone(&registry);
        let storage = Rc::clone(&storage);
        let log = Rc::clone(&log);
        methods.insert(
            "mode-set".into(),
            sync_method(Access::OwnerTerminal, move |params, _| {
                let params = record(params.as_ref())?;
                if params
                    .keys()
                    .any(|key| key != "name" && key != "force" && key != "from")
                {
                    return Err(CallError::other("mode-set takes only name, force and from"));
                }
                let name = text(&params, "name")?;
                let force = match params.get("force") {
                    None => false,
                    Some(Value::Bool(force)) => *force,
                    Some(_) => return Err(CallError::other("force must be a boolean")),
                };
                // `from` is the mode the caller saw running (null: the base
                // config); a stale one is refused.
                let from = match params.get("from") {
                    None => None,
                    Some(Value::Null) => Some(None),
                    Some(Value::String(from)) => Some(Some(from.as_str())),
                    Some(_) => return Err(CallError::other("from must be a string or null")),
                };
                if let Some(from) = from
                    && from != running.as_deref()
                {
                    let said = |mode: Option<&str>| {
                        mode.map_or("the base config".to_string(), |mode| format!("mode {mode}"))
                    };
                    return Err(CallError::refused(format!(
                        "mode-set refused: the daemon runs {}, not {}",
                        said(running.as_deref()),
                        said(from)
                    )));
                }
                check_start_in(&config_dir, &registry, None, Some(&name))
                    .map_err(|error| CallError::refused(format!("mode-set refused: {error}")))?;
                if !held && running.as_deref() == Some(name.as_str()) {
                    super::modes::write_mode(&data_dir, &name).map_err(CallError::other)?;
                    return Ok(json!({ "mode": name, "status": "unchanged" }));
                }
                // A message to the Chief has no run yet while it waits for the board.
                let waits = |operation: &&String| {
                    let turn = storage.desktop_operation_session(operation);
                    !matches!(turn, Ok(Some((_, Some(_)))))
                };
                let waiting = core.live_turns.borrow().keys().filter(waits).count();
                let one_shots = core.running.borrow().len() + waiting;
                if one_shots > 0 && !force {
                    return Err(CallError::refused(format!(
                        "mode-set refused: {one_shots} one-shot session(s) running would be stopped; wait for them or pass force"
                    )));
                }
                let previous = super::modes::read_mode(&data_dir);
                super::modes::write_mode(&data_dir, &name).map_err(CallError::other)?;
                log(&format!("mode set to {name}"));
                if !launchd {
                    return Ok(json!({ "mode": name, "status": "restart-pending" }));
                }
                core.stopping.set(true);
                let outcome = restart();
                if outcome != "restarting" {
                    core.stopping.set(false);
                    let restored = match previous {
                        Ok(Some(previous)) => super::modes::write_mode(&data_dir, &previous),
                        Ok(None) => super::modes::clear_mode(&data_dir),
                        Err(error) => Err(error),
                    };
                    if let Err(error) = restored {
                        log(&format!("mode: could not restore the mode file: {error}"));
                    }
                    return Err(CallError::other(outcome));
                }
                Ok(json!({ "mode": name, "status": "restarting" }))
            }),
        );
    }
    {
        let exchanges = Rc::clone(&exchanges);
        methods.insert(
            "fresh".into(),
            async_method(Access::Owner, move |params, _| {
                let exchanges = Rc::clone(&exchanges);
                async move {
                    let params = record(params.as_ref())?;
                    if params.keys().any(|key| key != "agent") {
                        return Err(CallError::other("fresh takes only agent"));
                    }
                    let agent = optional_text(&params, "agent")?
                        .unwrap_or_else(|| INTERLOCUTOR.to_string());
                    let Some(exchange) = exchanges.iter().find(|exchange| exchange.name() == agent)
                    else {
                        return Err(CallError::refused(format!(
                            "fresh refused: {agent} has no exchange"
                        )));
                    };
                    Ok(exchange.fresh().await?.to_value())
                }
            }),
        );
    }

    // A hook runs in its own process, so it reports each deny here and the
    // daemon log counts it with the socket's refusals. Any caller may write
    // one line, so each field is checked against a fixed list first. The
    // report is self-reported telemetry: a local process can send one that no
    // hook denied, so the count is a friction signal, not an audit trail.
    methods.insert("friction".into(), {
        let log = Rc::clone(&log);
        sync_method(Access::Any, move |params, ctx| {
            let fields = record(params.as_ref())?;
            let text = |name: &str| fields.get(name).and_then(Value::as_str).unwrap_or_default();
            if text("source") != "hook" || !super::shows::RULES.contains(&text("rule")) {
                return Err(CallError::range("friction takes a hook source and rule"));
            }
            if fields.get("tool").and_then(Value::as_str).is_none() {
                return Err(CallError::range("friction needs a tool"));
            }
            let tool = super::shows::friction_tool(text("tool"));
            log(&super::socket::friction_line(
                "hook",
                text("rule"),
                &[("tool", tool)],
                Some(&(ctx.caller)()),
            ));
            Ok(Value::Null)
        })
    });
    // The calls of another machine take the methods of this one, not the relay.
    machine_methods(&mut methods, machine);
    super::relay::relay_methods(&mut methods, &storage, &dispatcher);
    methods
}

pub(super) fn session_of(caller: &Caller) -> CallResult<String> {
    match caller {
        Caller::Session { session_id } => Ok(session_id.clone()),
        _ => Err(CallError::other(
            "session command refused: the caller is not a fleet session",
        )),
    }
}

/// The message and the emoji lists of a `react` call: `url` is one Slack
/// message permalink or identifier `<channel>:<ts>`; `remove` and `add` hold
/// emoji names, colons allowed.
fn react_params(params: Option<&Value>) -> CallResult<(String, String, Vec<String>, Vec<String>)> {
    let params = record(params)?;
    if let Some(key) = params
        .keys()
        .find(|key| !matches!(key.as_str(), "url" | "add" | "remove"))
    {
        return Err(CallError::other(format!("react does not take {key}")));
    }
    let Some((channel, ts)) = super::slack::intent::message_ref(&text(&params, "url")?) else {
        return Err(CallError::refused(
            "react refused: give one Slack message link (https://<workspace>.slack.com/archives/<channel>/p<ts>) or identifier <channel>:<ts>",
        ));
    };
    let emoji = |name: &str| -> CallResult<Vec<String>> {
        let Some(value) = params.get(name) else {
            return Ok(Vec::new());
        };
        let Some(entries) = value.as_array() else {
            return Err(CallError::other(format!(
                "{name} must be an array of strings"
            )));
        };
        if entries.len() > REACT_MAX {
            return Err(CallError::range(format!(
                "{name} has at most {REACT_MAX} entries"
            )));
        }
        entries
            .iter()
            .map(|entry| {
                let raw = entry.as_str().ok_or_else(|| {
                    CallError::other(format!("{name} must be an array of strings"))
                })?;
                let bare = raw.trim_matches(':');
                let valid = (1..=100).contains(&bare.len())
                    && bare.bytes().all(|b| {
                        b.is_ascii_lowercase() || b.is_ascii_digit() || b"_+-'".contains(&b)
                    });
                if valid {
                    Ok(bare.to_string())
                } else {
                    Err(CallError::other(format!(
                        "{name}: not an emoji name: {raw}"
                    )))
                }
            })
            .collect()
    };
    let (remove, add) = (emoji("remove")?, emoji("add")?);
    if remove.is_empty() && add.is_empty() {
        return Err(CallError::other("react needs at least one add or remove"));
    }
    Ok((channel, ts, remove, add))
}

fn say_params(
    params: Option<&Value>,
) -> CallResult<(super::slack::say::SayTarget, String, Option<String>)> {
    let params = record(params)?;
    if let Some(key) = params
        .keys()
        .find(|key| !matches!(key.as_str(), "target" | "text" | "key"))
    {
        return Err(CallError::other(format!("say does not take {key}")));
    }
    let raw_target = text(&params, "target")?;
    let Some(target) = super::slack::say::parse_target(&raw_target) else {
        return Err(CallError::refused(
            "say refused: give one Slack message permalink, <channel>:<ts>, or channel ID (<channel>)",
        ));
    };
    let body = params
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(|| CallError::other("text must be a string"))?
        .to_string();
    if body.trim().is_empty() {
        return Err(CallError::refused("say refused: text must not be empty"));
    }
    let key = optional_text(&params, "key")?;
    if let Some(k) = key.as_deref() {
        super::slack::say::validate_key(k).map_err(CallError::refused)?;
    }
    Ok((target, body, key))
}

async fn metrics_github(
    metrics: &mut Value,
    reviews: &[crate::storage::db::SlackReview],
    gh: Option<&str>,
) {
    use crate::storage::db::{metrics_review_endpoint, metrics_review_matches};
    let Some(gh) = gh else {
        return;
    };
    // Keep the complete command below the CLI's ten-second socket timeout.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(7);
    for review in reviews {
        let timeout = deadline
            .saturating_duration_since(tokio::time::Instant::now())
            .as_millis()
            .min(2000) as u64;
        if timeout == 0 {
            break;
        }
        let Some(endpoint) = metrics_review_endpoint(review) else {
            continue;
        };
        let args = vec!["api".into(), "--method".into(), "GET".into(), endpoint];
        let read = metrics_gh_read(gh, &args, Duration::from_millis(timeout)).await;
        let Some(actual) = read
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .filter(|v| {
                v["state"].is_string()
                    && v["commit_id"].is_string()
                    && v["user"]["login"].is_string()
                    && v["html_url"].is_string()
                    && v["submitted_at"].as_str().and_then(parse_ms).is_some()
            })
        else {
            continue;
        };
        let key = if metrics_review_matches(review, &actual) {
            "matched"
        } else {
            "mismatched"
        };
        let counts = &mut metrics["githubVerdicts"];
        counts[key] = json!(counts[key].as_u64().unwrap_or(0) + 1);
        counts["unavailable"] = json!(counts["unavailable"].as_u64().unwrap_or(0) - 1);
    }
}

/// One bounded `gh` read in its own process group. Output stops at 1 MiB and
/// the read at `timeout`; the whole group is then killed before the leader is
/// reaped, so its pid still names this group and a descendant that keeps the
/// pipes open never outlives the read.
async fn metrics_gh_read(gh: &str, args: &[String], timeout: Duration) -> Option<String> {
    use tokio::io::AsyncReadExt;
    const LIMIT: usize = 1 << 20;
    let mut command = tokio::process::Command::new(gh);
    command
        .args(args)
        .env_clear()
        .envs(super::threads::env_with_gh())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .process_group(0);
    let mut child = crate::exec::spawn(&mut command).await.ok()?;
    let group = child.id().and_then(|pid| i32::try_from(pid).ok());
    let mut stdout = child.stdout.take()?;
    let mut out = Vec::new();
    let read = tokio::time::timeout(timeout, async {
        let mut chunk = [0u8; 8192];
        loop {
            let count = stdout.read(&mut chunk).await.ok()?;
            if count == 0 {
                return Some(());
            }
            if out.len() + count > LIMIT {
                return None;
            }
            out.extend_from_slice(&chunk[..count]);
        }
    })
    .await;
    if let Some(group) = group {
        let _ = crate::peer::native::kill(-group, libc::SIGKILL);
    }
    let status = child.wait().await.ok()?;
    (read.ok()?.is_some() && status.success()).then(|| String::from_utf8_lossy(&out).into_owned())
}
