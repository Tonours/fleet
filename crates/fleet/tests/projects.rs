//! Port of `test/projects.test.ts`. A `CallError::Other` is both the
//! `TypeError` and the plain `Error` of the TS, so the expectations that
//! name `TypeError` read `Error` here.

mod common;
#[path = "common/fixtures.rs"]
mod fixtures;

use common::database::open_storage;
use common::support::{Setup, call, run};
use common::{
    FleetFixture, agent_file_default, files, project_file_default, temp_dir, write_fleet,
};
use fixtures::subset;
use fleet::config::load::check_project;
use fleet::config::schema::{Binaries, FleetSpec, HarnessKind, HarnessProfile, ProjectSpec, Rules};
use fleet::daemon::daemon::start_daemon;
use fleet::daemon::exchange::INTERLOCUTOR;
use fleet::daemon::projects::{
    ProjectArgs, Projects, ProjectsOptions, create_projects, project_summary,
};
use fleet::daemon::proposals::{PROJECT_TOOL, ProposalsOptions, create_proposals};
use fleet::daemon::socket::{CallError, CallResult};
use fleet::daemon::tasks::Slot;
use fleet::peer::caller::Caller;
use fleet::storage::db::{
    NewThread, PaneFields, ProposalStatus, SessionEnd, SessionOutcome, Storage, ThreadFields,
    ThreadState,
};
use platform::wait_for;
use regex::Regex;
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use tempfile::TempDir;

#[path = "common/platform.rs"]
mod platform;

fn binaries() -> Binaries {
    Binaries {
        node: Some("/bin/node".to_string()),
        herdr: Some("/bin/herdr".to_string()),
        hc: None,
        herdr_app: None,
        git: "/usr/bin/git".to_string(),
        gh: None,
        claude: Some("/bin/claude".to_string()),
        codex: None,
        pi: None,
        curl: None,
        security: None,
    }
}

fn exchange() -> Caller {
    Caller::Session {
        session_id: "exchange".to_string(),
    }
}

struct Unit {
    config_dir: TempDir,
    data_dir: TempDir,
    storage: Rc<Storage>,
    proposals: Rc<fleet::daemon::proposals::Proposals>,
    projects: Rc<Projects>,
    restarts: Rc<Cell<usize>>,
    auto: Rc<Cell<bool>>,
    _db: TempDir,
}

fn pane(cwd: &str, agent: &str) -> PaneFields {
    PaneFields {
        agent_name: agent.to_string(),
        cwd: cwd.to_string(),
        thread: None,
    }
}

fn unit() -> Unit {
    let config_dir = temp_dir();
    let data_dir = temp_dir();
    let db = temp_dir();
    let storage = Rc::new(open_storage(db.path().join("fleet.sqlite")).expect("open"));
    let (run, _) = storage.begin_run(1).expect("run");
    storage
        .begin_session(
            "exchange",
            run.id,
            "claude",
            Some(&pane("/e", INTERLOCUTOR)),
            Some(INTERLOCUTOR),
            None,
            None,
        )
        .expect("session");
    storage
        .begin_session(
            "other",
            run.id,
            "claude",
            Some(&pane("/w", "alpha")),
            Some("alpha"),
            None,
            None,
        )
        .expect("session");
    storage
        .begin_session(
            "ended",
            run.id,
            "claude",
            Some(&pane("/e", INTERLOCUTOR)),
            Some(INTERLOCUTOR),
            None,
            None,
        )
        .expect("session");
    storage
        .end_session(
            "ended",
            &SessionEnd {
                outcome: SessionOutcome::Ok,
                exit_code: Some(0),
                tokens: None,
            },
        )
        .expect("end session");
    let restarts = Rc::new(Cell::new(0_usize));
    let auto = Rc::new(Cell::new(false));
    let holder: Rc<Slot<Projects>> = Rc::new(Slot::default());
    let mut options = ProposalsOptions::new(
        Rc::clone(&storage),
        FleetSpec {
            timezone: "Europe/Paris".to_string(),
            agents: Vec::new(),
            projects: Vec::new().into(),
        },
        Rc::new(HashMap::new()),
    );
    options.appliers.insert(PROJECT_TOOL.to_string(), {
        let holder = Rc::clone(&holder);
        Rc::new(move |args| match holder.get() {
            Some(projects) => projects.apply(args),
            None => Ok(String::new()),
        })
    });
    let proposals = create_proposals(options);
    let projects = Rc::new(create_projects(ProjectsOptions {
        config_dir: config_dir.path().to_path_buf(),
        data_dir: data_dir.path().to_path_buf(),
        binaries: binaries(),
        storage: Rc::clone(&storage),
        propose: {
            let proposals = Rc::clone(&proposals);
            let auto = Rc::clone(&auto);
            Rc::new(move |session, args, summary| {
                let created =
                    proposals.reserve(session, PROJECT_TOOL, &args.to_value(), summary)?;
                let created = if auto.get() {
                    proposals.proposed(session, created)?
                } else {
                    created
                };
                Ok(created.to_value())
            })
        },
        restart: {
            let restarts = Rc::clone(&restarts);
            Rc::new(move || {
                restarts.set(restarts.get() + 1);
                "restarting".to_string()
            })
        },
    }));
    holder.set(Rc::clone(&projects));
    Unit {
        config_dir,
        data_dir,
        storage,
        proposals,
        projects,
        restarts,
        auto,
        _db: db,
    }
}

impl Unit {
    fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.config_dir.path().join("projects"))
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    fn file(&self, slug: &str) -> PathBuf {
        self.config_dir
            .path()
            .join("projects")
            .join(format!("{slug}.md"))
    }

    fn add(&self, caller: &Caller, params: &Value) -> CallResult<Value> {
        self.projects.add(caller, Some(params))
    }

    fn outcome(&self, params: &Value) -> String {
        outcome(self.add(&Caller::Owner, params))
    }

    fn as_caller(&self, caller: &Caller, params: &Value) -> String {
        outcome(self.add(caller, params))
    }
}

fn params(overrides: &[(&str, Value)]) -> Value {
    let mut value = json!({
        "slug": "gateway",
        "goal": "Build the gateway.",
        "repos": ["/r/agent", "/r/server"],
        "threadHarness": {"kind": "claude", "model": "sonnet", "args": ["--effort", "high"]},
        "instructions": "Read AGENTS.md first.",
    });
    for (key, replacement) in overrides {
        value[*key] = replacement.clone();
    }
    value
}

fn outcome<T>(result: CallResult<T>) -> String {
    match result {
        Ok(_) => "ok".to_string(),
        Err(CallError::Refused(message)) => format!("RefusedError: {message}"),
        Err(CallError::Range(message)) => format!("RangeError: {message}"),
        Err(CallError::Storage(error)) => format!("StorageError: {}", error.message()),
        Err(error) => format!("Error: {}", error.message()),
    }
}

fn read(slug: &str, path: &std::path::Path) -> Result<ProjectSpec, Vec<String>> {
    check_project(
        slug,
        &fs::read_to_string(path).expect("read project file"),
        &binaries(),
    )
}

fn string(value: &Value, key: &str) -> String {
    value[key].as_str().expect("a string").to_string()
}

// it: writes the project file for the owner, which the loader reads back, then restarts
#[test]
fn writes_the_project_file_for_the_owner_which_the_loader_reads_back_then_restarts() {
    let unit = unit();
    let added = unit
        .add(
            &Caller::Owner,
            &params(&[("instructions", json!("  Two\nlines.\n"))]),
        )
        .expect("add");
    let file = unit.file("gateway");
    assert_eq!(
        added,
        json!({"project": "gateway", "file": file.to_string_lossy(), "restart": "restarting"})
    );
    assert_eq!(unit.restarts.get(), 1);
    assert_eq!(unit.files(), vec!["gateway.md".to_string()]);
    assert_eq!(
        read("gateway", &file),
        Ok(ProjectSpec {
            slug: "gateway".to_string(),
            goal: "Build the gateway.".to_string(),
            dir: unit
                .data_dir
                .path()
                .join("projects")
                .join("gateway")
                .to_string_lossy()
                .into_owned(),
            repos: vec!["/r/agent".to_string(), "/r/server".to_string()],
            thread_harness: HarnessProfile {
                kind: HarnessKind::Claude,
                model: Some("sonnet".to_string()),
                args: Some(vec!["--effort".to_string(), "high".to_string()]),
                context_limit: None,
            },
            follow_up_profile: None,
            relay: None,
            rules: Rules::default(),
            can_ask: Vec::new(),
            instructions: "Two\nlines.".to_string(),
            linear: None,
            setup: None,
            worktree: Default::default(),
            queue: None,
            orders: false,
        })
    );
}

// it: keeps values YAML would read differently exactly as given
#[test]
fn keeps_values_yaml_would_read_differently_exactly_as_given() {
    let unit = unit();
    let tricky_args = ["--allowedTools", "Bash(git:*)", "- x", "---", "'\"", "true"];
    let tricky = params(&[
        ("slug", json!("folder")),
        ("goal", json!("yes: no # null")),
        ("dir", json!("/w/.fleet/folder")),
        ("repos", json!([])),
        (
            "threadHarness",
            json!({"kind": "claude", "model": "1.0", "args": tricky_args}),
        ),
        (
            "instructions",
            json!("---\nnot: frontmatter\n---\n# Heading"),
        ),
    ]);
    let added = unit.add(&Caller::Owner, &tricky).expect("add");
    assert_eq!(added["project"], "folder");
    let read = read("folder", &unit.file("folder")).expect("reads back");
    assert_eq!(read.goal, "yes: no # null");
    assert_eq!(read.dir, "/w/.fleet/folder");
    assert_eq!(read.repos, Vec::<String>::new());
    assert_eq!(
        read.thread_harness,
        HarnessProfile {
            kind: HarnessKind::Claude,
            model: Some("1.0".to_string()),
            args: Some(tricky_args.iter().map(|arg| arg.to_string()).collect()),
            context_limit: None,
        }
    );
    assert_eq!(read.instructions, "---\nnot: frontmatter\n---\n# Heading");
}

// it: refuses bad input, an existing file, a harness without its binary and other callers, writing nothing
#[test]
fn refuses_bad_input_an_existing_file_a_harness_without_its_binary_and_other_callers_writing_nothing()
 {
    let unit = unit();
    let add = |value: Value| unit.outcome(&value);
    let slug_error = "RangeError: slug must match [a-z][a-z0-9-]* in 30 characters";
    for slug in ["Gateway", "-a", "a_b", &"a".repeat(31), ""] {
        assert_eq!(add(params(&[("slug", json!(slug))])), slug_error);
    }
    let goal_error =
        "RangeError: goal must be one line of 1 to 200 characters without control characters";
    for goal in ["", "  ", "two\nlines", "tab\there", &"x".repeat(201)] {
        assert_eq!(add(params(&[("goal", json!(goal))])), goal_error);
    }
    assert_eq!(
        add(params(&[("instructions", json!(" \n"))])),
        "RangeError: instructions must be 1 to 131072 bytes"
    );
    for repo in ["r", "/a/../b", "/a/"] {
        assert_eq!(
            add(params(&[("repos", json!([repo]))])),
            format!("RangeError: repos must be an absolute normalized path: {repo}")
        );
    }
    assert_eq!(
        add(params(&[("dir", json!("rel"))])),
        "RangeError: dir must be an absolute normalized path: rel"
    );
    assert_eq!(
        add(params(&[("repos", json!(["/a", "/a"]))])),
        "RangeError: repos must not repeat a path"
    );
    assert_eq!(
        add(params(&[("repos", json!("/a"))])),
        "Error: repos must be an array of strings"
    );
    let many: Vec<String> = (0..33).map(|i| format!("/r{i}")).collect();
    assert_eq!(
        add(params(&[("repos", json!(many))])),
        "RangeError: repos has at most 32 entries"
    );
    assert_eq!(
        add(params(&[("wait", json!(true))])),
        "Error: project-add takes only slug, goal, dir, repos, threadHarness and instructions"
    );
    assert_eq!(
        add(params(&[("threadHarness", json!({"kind": "vim"}))])),
        "RangeError: threadHarness.kind must be one of pi, claude, codex"
    );
    for model in ["".to_string(), "m".repeat(101)] {
        assert_eq!(
            add(params(&[(
                "threadHarness",
                json!({"kind": "claude", "model": model})
            )])),
            "RangeError: threadHarness.model must be 1 to 100 characters"
        );
    }
    assert_eq!(
        add(params(&[(
            "threadHarness",
            json!({"kind": "claude", "args": ["a".repeat(501)]})
        )])),
        "RangeError: threadHarness.args must each be at most 500 characters"
    );
    assert_eq!(
        add(params(&[(
            "threadHarness",
            json!({"kind": "claude", "env": {}})
        )])),
        "Error: threadHarness takes only kind, model, args and contextLimit"
    );
    assert_eq!(
        add(params(&[(
            "threadHarness",
            json!({"kind": "claude", "contextLimit": 100})
        )])),
        "RangeError: threadHarness.contextLimit must be an integer from 4000 to 2000000"
    );
    assert_eq!(
        add(params(&[("threadHarness", json!({"kind": "codex"}))])),
        "RangeError: fleet.toml: binaries.codex: required, harness \"codex\" is used by projects/gateway.md"
    );
    assert_eq!(add(json!("x")), "Error: params must be an object");
    assert_eq!(
        unit.as_caller(
            &Caller::Unknown {
                reason: "x".to_string()
            },
            &params(&[])
        ),
        "RefusedError: project add refused: cannot verify the caller"
    );
    for session_id in ["other", "ended", "missing"] {
        assert_eq!(
            unit.as_caller(
                &Caller::Session {
                    session_id: session_id.to_string()
                },
                &params(&[])
            ),
            format!(
                "RefusedError: project add refused: only the owner, {INTERLOCUTOR}, a specialist or a coordinator thread adds a project"
            )
        );
    }
    assert_eq!(unit.files(), Vec::<String>::new());
    assert_eq!(unit.restarts.get(), 0);

    assert_eq!(add(params(&[])), "ok");
    assert_eq!(
        add(params(&[("goal", json!("Again."))])),
        "RangeError: projects/gateway.md already exists"
    );
    assert_eq!(
        unit.as_caller(&exchange(), &params(&[])),
        "RangeError: projects/gateway.md already exists"
    );
    assert_eq!(unit.files(), vec!["gateway.md".to_string()]);
    assert_eq!(unit.restarts.get(), 1);
}

// it: turns the interlocutor's project into a pending proposal that the owner's approval writes
#[test]
fn turns_the_interlocutors_project_into_a_pending_proposal_that_the_owners_approval_writes() {
    let unit = unit();
    let proposed = unit.add(&exchange(), &params(&[])).expect("propose");
    let dir = unit
        .data_dir
        .path()
        .join("projects")
        .join("gateway")
        .to_string_lossy()
        .into_owned();
    let stored = ProjectArgs {
        slug: "gateway".to_string(),
        goal: "Build the gateway.".to_string(),
        dir: dir.clone(),
        repos: vec!["/r/agent".to_string(), "/r/server".to_string()],
        thread_harness: HarnessProfile {
            kind: HarnessKind::Claude,
            model: Some("sonnet".to_string()),
            args: Some(vec!["--effort".to_string(), "high".to_string()]),
            context_limit: None,
        },
        instructions: "Read AGENTS.md first.".to_string(),
    };
    subset(
        &proposed,
        &json!({
            "agent": INTERLOCUTOR,
            "tool": "fleet.project",
            "args": stored.to_value(),
            "summary": format!("add project gateway · claude sonnet · 2 repos · args --effort high · dir {dir}"),
            "status": "pending",
            "created": true,
        }),
    );
    let twin = unit
        .add(&exchange(), &params(&[("goal", json!("Other goal."))]))
        .expect("propose twin");
    assert_eq!(unit.files(), Vec::<String>::new());
    assert_eq!(unit.restarts.get(), 0);
    let id = string(&proposed, "id");
    assert_eq!(
        outcome(
            unit.proposals
                .settle(&Caller::Owner, Some(&json!({"id": id, "outcome": "done"})))
        ),
        format!("Error: proposal {id} is a fleet.project proposal; it cannot be settled")
    );

    let file = unit.file("gateway");
    let approved = unit
        .proposals
        .approve(&Caller::Owner, Some(&json!({"id": id, "via": "board"})))
        .expect("approve");
    assert_eq!(approved.status, ProposalStatus::Done);
    assert_eq!(
        approved.external_ref.as_deref(),
        Some(file.to_string_lossy().as_ref())
    );
    assert_eq!(approved.decision.expect("decision").via, "board");
    assert_eq!(unit.files(), vec!["gateway.md".to_string()]);
    assert_eq!(
        read("gateway", &file).expect("reads back").goal,
        "Build the gateway."
    );
    let twin_id = string(&twin, "id");
    assert_eq!(
        outcome(
            unit.proposals
                .approve(&Caller::Owner, Some(&json!({"id": twin_id})))
        ),
        "RangeError: projects/gateway.md already exists"
    );
    let rejected = unit
        .proposals
        .reject(
            &Caller::Owner,
            Some(&json!({"id": twin_id, "reason": "unneeded"})),
        )
        .expect("reject");
    assert_eq!(rejected.status, ProposalStatus::Rejected);
    assert!(
        fs::read_to_string(&file)
            .expect("read")
            .contains("Build the gateway.")
    );
}

// it: records a project proposal whose file was written before a crash when the owner approves it again
#[test]
fn records_a_project_proposal_whose_file_was_written_before_a_crash_when_the_owner_approves_it_again()
 {
    let unit = unit();
    let proposed = unit.add(&exchange(), &params(&[])).expect("propose");
    let id = string(&proposed, "id");
    let args = unit
        .storage
        .proposal(&id)
        .expect("read")
        .expect("proposal")
        .args;
    let file = unit.file("gateway");
    assert_eq!(
        unit.projects.apply(&args).expect("apply"),
        file.to_string_lossy()
    );
    let written = fs::read_to_string(&file).expect("read");
    assert_eq!(
        unit.storage
            .proposal(&id)
            .expect("read")
            .expect("proposal")
            .status,
        ProposalStatus::Pending
    );

    let approved = unit
        .proposals
        .approve(&Caller::Owner, Some(&json!({"id": id})))
        .expect("approve");
    assert_eq!(approved.status, ProposalStatus::Done);
    assert_eq!(
        approved.external_ref.as_deref(),
        Some(file.to_string_lossy().as_ref())
    );
    assert_eq!(unit.files(), vec!["gateway.md".to_string()]);
    assert_eq!(fs::read_to_string(&file).expect("read"), written);
}

// it: takes the interlocutor's project while the fleet is paused, like a memory change
#[test]
fn takes_the_interlocutors_project_while_the_fleet_is_paused_like_a_memory_change() {
    let unit = unit();
    unit.storage.set_paused(true).expect("pause");
    let proposed = unit.add(&exchange(), &params(&[])).expect("propose");
    subset(
        &proposed,
        &json!({"tool": "fleet.project", "status": "pending"}),
    );
    assert_eq!(unit.files(), Vec::<String>::new());
}

// it: re-checks a stored proposal in full when the owner approves it
#[test]
fn re_checks_a_stored_proposal_in_full_when_the_owner_approves_it() {
    let unit = unit();
    let forged = unit
        .proposals
        .reserve(
            "exchange",
            PROJECT_TOOL,
            &params(&[("threadHarness", json!({"kind": "claude", "args": [1]}))]),
            "add project gateway",
        )
        .expect("reserve");
    let id = forged.proposal.id.clone();
    assert_eq!(
        outcome(
            unit.proposals
                .approve(&Caller::Owner, Some(&json!({"id": id})))
        ),
        "Error: threadHarness.args must be an array of strings"
    );
    assert_eq!(
        unit.storage
            .proposal(&id)
            .expect("read")
            .expect("proposal")
            .status,
        ProposalStatus::Pending
    );
    assert_eq!(unit.files(), Vec::<String>::new());
}

// it: builds a one-line summary cut to 200 characters
#[test]
fn builds_a_one_line_summary_cut_to_200_characters() {
    let base = ProjectArgs {
        slug: "z".to_string(),
        goal: "g".to_string(),
        dir: "/d".to_string(),
        repos: vec!["/r".to_string()],
        thread_harness: HarnessProfile {
            kind: HarnessKind::Pi,
            model: None,
            args: None,
            context_limit: None,
        },
        instructions: "i".to_string(),
    };
    assert_eq!(
        project_summary(&base),
        "add project z · pi · 1 repo · args none · dir /d"
    );
    assert_eq!(
        project_summary(&ProjectArgs {
            thread_harness: HarnessProfile {
                context_limit: Some(64_000),
                ..base.thread_harness.clone()
            },
            ..base.clone()
        }),
        "add project z · pi · 1 repo · contextLimit 64000 · args none · dir /d"
    );
    let long_with_limit = project_summary(&ProjectArgs {
        thread_harness: HarnessProfile {
            kind: HarnessKind::Codex,
            model: None,
            args: Some(vec!["x".repeat(300)]),
            context_limit: Some(4_000),
        },
        ..base.clone()
    });
    assert_eq!(long_with_limit.chars().count(), 200);
    assert!(
        Regex::new(r"^add project z · codex · 1 repo · contextLimit 4000 · args x+…$")
            .expect("regex")
            .is_match(&long_with_limit),
        "{long_with_limit}"
    );
    let long = project_summary(&ProjectArgs {
        thread_harness: HarnessProfile {
            kind: HarnessKind::Codex,
            model: None,
            args: Some(vec!["a\nb".to_string(), "x".repeat(300)]),
            context_limit: None,
        },
        ..base.clone()
    });
    assert_eq!(long.chars().count(), 200);
    assert!(
        Regex::new(r"^add project z · codex · 1 repo · args a b x+…$")
            .expect("regex")
            .is_match(&long),
        "{long}"
    );
    let deep = project_summary(&ProjectArgs {
        dir: format!("/{}", "d".repeat(180)),
        thread_harness: HarnessProfile {
            kind: HarnessKind::Claude,
            model: None,
            args: Some(vec!["--effort".to_string(), "high".to_string()]),
            context_limit: None,
        },
        ..base
    });
    assert!(
        Regex::new(r"^add project z · claude · 1 repo · args --effort high · dir /d+…$")
            .expect("regex")
            .is_match(&deep),
        "{deep}"
    );
}

fn fleet_setup() -> (Setup, TempDir) {
    let dir = temp_dir();
    let fleet = write_fleet(FleetFixture {
        toml: None,
        agents: files(&[("alpha.md", &agent_file_default("harness:\n  kind: claude"))]),
        projects: files(&[(
            "p1.md",
            &project_file_default(&format!(
                "goal: First\ndir: {}\nthreadHarness:\n  kind: claude",
                dir.path().display()
            )),
        )]),
    });
    (Setup::with_fleet(fleet), dir)
}

fn counting(restarted: &Rc<Cell<usize>>) -> Rc<dyn Fn()> {
    let restarted = Rc::clone(restarted);
    Rc::new(move || restarted.set(restarted.get() + 1))
}

fn listing(config_dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(config_dir.join("projects"))
        .expect("read projects")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

// it: restarts only after a valid configuration, after replying
#[test]
fn restarts_only_after_a_valid_configuration_after_replying() {
    run(async {
        let (setup, _dir) = fleet_setup();
        let config_dir = setup.config_dir();
        let restarted = Rc::new(Cell::new(0_usize));
        let mut options = setup.options();
        options.restart = Some(counting(&restarted));
        let daemon = start_daemon(options).await.expect("start");
        let socket = daemon.socket_path.clone();
        assert_eq!(
            call(&socket, json!({"method": "restart", "params": {"now": 1}})).await,
            json!({"ok": false, "code": "error", "error": "restart takes no params"})
        );
        let bad = config_dir.join("projects").join("bad.md");
        fs::write(
            &bad,
            project_file_default(
                "goal: Bad\ndir: /b\nthreadHarness:\n  kind: claude\ncanAsk: [nobody]",
            ),
        )
        .expect("write bad");
        assert_eq!(
            call(&socket, json!({"method": "restart"})).await,
            json!({
                "ok": false,
                "code": "error",
                "error": format!(
                    "startup checks failed for {}:\nprojects/bad.md: canAsk: \"nobody\" is not an agent",
                    config_dir.display()
                ),
            })
        );
        fs::write(&bad, "no frontmatter").expect("write bad");
        assert_eq!(
            call(&socket, json!({"method": "restart"})).await,
            json!({
                "ok": false,
                "code": "error",
                "error": format!(
                    "invalid configuration in {}:\nprojects/bad.md: must start with a --- line",
                    config_dir.display()
                ),
            })
        );
        assert_eq!(restarted.get(), 0);

        let added = call(
            &socket,
            json!({
                "method": "project-add",
                "params": params(&[("slug", json!("gateway")), ("repos", json!([]))]),
            }),
        )
        .await;
        assert_eq!(added["ok"], true);
        assert_eq!(added["result"]["project"], "gateway");
        assert!(
            Regex::new("^invalid configuration in ")
                .expect("regex")
                .is_match(added["result"]["restart"].as_str().expect("restart")),
            "{added}"
        );
        assert_eq!(
            listing(&config_dir),
            vec![
                "bad.md".to_string(),
                "gateway.md".to_string(),
                "p1.md".to_string()
            ]
        );
        fs::write(
            &bad,
            project_file_default("goal: Fixed\ndir: /b\nthreadHarness:\n  kind: claude"),
        )
        .expect("write fixed");
        assert_eq!(
            call(&socket, json!({"method": "restart"})).await,
            json!({"ok": true, "result": {"restarting": true}})
        );
        wait_for(|| restarted.get() == 1, 10_000).await;
        daemon.stop().await.expect("stop");
    });
}

// it: reloads the interlocutor's approved project through the socket while paused
#[test]
fn approves_the_interlocutors_project_through_the_socket_replying_with_the_reload_also_while_paused()
 {
    run(async {
        let (setup, _dir) = fleet_setup();
        let config_dir = setup.config_dir();
        let restarted = Rc::new(Cell::new(0_usize));
        let mut options = setup.options();
        options.restart = Some(counting(&restarted));
        let daemon = start_daemon(options).await.expect("start");
        let socket = daemon.socket_path.clone();
        let side = Rc::new(open_storage(setup.data_dir().join("fleet.sqlite")).expect("open"));
        side.begin_session(
            "exchange",
            daemon.run.id,
            "claude",
            Some(&pane("/e", INTERLOCUTOR)),
            Some(INTERLOCUTOR),
            None,
            None,
        )
        .expect("session");
        let args = ProjectArgs {
            slug: "marketdesk".to_string(),
            goal: "Build the Marketdesk app.".to_string(),
            dir: "/w/marketdesk".to_string(),
            repos: Vec::new(),
            thread_harness: HarnessProfile {
                kind: HarnessKind::Claude,
                model: None,
                args: None,
                context_limit: None,
            },
            instructions: "Run the lint.".to_string(),
        };
        let proposed = create_proposals(ProposalsOptions::new(
            Rc::clone(&side),
            FleetSpec {
                timezone: "Europe/Paris".to_string(),
                agents: Vec::new(),
                projects: Vec::new().into(),
            },
            Rc::new(HashMap::new()),
        ))
        .reserve(
            "exchange",
            PROJECT_TOOL,
            &args.to_value(),
            &project_summary(&args),
        )
        .expect("reserve");
        let id = proposed.proposal.id.clone();
        assert_eq!(
            call(&socket, json!({"method": "pause"})).await,
            json!({"ok": true, "result": {"paused": true}})
        );
        let file = config_dir.join("projects").join("marketdesk.md");
        let approved = call(&socket, json!({"method": "approve", "params": {"id": id}})).await;
        subset(
            &approved,
            &json!({
                "ok": true,
                "result": {
                    "id": id,
                    "status": "done",
                    "externalRef": file.to_string_lossy(),
                    "restart": "reloaded",
                },
            }),
        );
        assert_eq!(
            read("marketdesk", &file).expect("reads back").goal,
            "Build the Marketdesk app."
        );
        let context = call(
            &socket,
            json!({"method":"context", "params":{"project":"marketdesk"}}),
        )
        .await;
        assert_eq!(
            context["result"]["project"]["slug"], "marketdesk",
            "{context}"
        );
        assert_eq!(restarted.get(), 0);
        assert_eq!(
            call(&socket, json!({"method": "restart"})).await,
            json!({"ok": true, "result": {"restarting": true}})
        );
        wait_for(|| restarted.get() == 1, 10_000).await;
        side.close().expect("close");
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn refuses_to_restart_a_daemon_that_no_service_manager_supervises() {
    run(async {
        let (setup, _dir) = fleet_setup();
        let daemon = start_daemon(setup.options()).await.expect("start");
        let socket = daemon.socket_path.clone();
        let refusal = format!(
            "restart needs the {}; restart the daemon yourself",
            if cfg!(target_os = "macos") {
                "launchd agent com.tonours.fleet"
            } else {
                "systemd unit com.tonours.fleet.service"
            }
        );
        assert_eq!(
            call(&socket, json!({"method": "restart"})).await,
            json!({"ok": false, "code": "error", "error": refusal})
        );
        let added = call(
            &socket,
            json!({
                "method": "project-add",
                "params": params(&[("slug", json!("folder")), ("repos", json!([]))]),
            }),
        )
        .await;
        subset(
            &added,
            &json!({"ok": true, "result": {"project": "folder", "restart": "reloaded"}}),
        );
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn a_pr_start_rechecks_its_project_after_async_preparation() {
    use std::os::unix::fs::PermissionsExt;
    run(async {
        let dir = temp_dir();
        let gh = dir.path().join("gh");
        let reading = dir.path().join("reading");
        let release = dir.path().join("release");
        let reply = json!({"state":"OPEN", "isCrossRepository":false,
            "headRefOid":"1111111111111111111111111111111111111111", "url":"https://github.com/example/repo/pull/1"});
        fs::write(
            &gh,
            format!(
                r#"#!/bin/sh
if [ "$1" = pr ] && [ "$2" = view ]; then
  touch '{}'
  while [ ! -e '{}' ]; do sleep 0.02; done
  printf '%s\n' '{}'
fi
"#,
                reading.display(),
                release.display(),
                reply
            ),
        )
        .unwrap();
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o700)).unwrap();
        let definition = project_file_default(&format!(
            "goal: First\ndir: {}\nrepos: [{}]\nthreadHarness: {{ kind: claude }}",
            dir.path().display(),
            json!(dir.path()),
        ));
        let fleet = write_fleet(FleetFixture {
            projects: files(&[("p1.md", &definition)]),
            ..Default::default()
        });
        let config = fleet.config_dir().join("fleet.toml");
        let mut toml = fs::read_to_string(&config).unwrap();
        toml.push_str(&format!("gh = {}\n", json!(gh)));
        fs::write(config, toml).unwrap();
        let setup = Setup::with_fleet(fleet);
        let daemon = start_daemon(setup.options()).await.expect("daemon");
        let socket = daemon.socket_path.clone();
        let request = {
            let socket = socket.clone();
            tokio::task::spawn_local(async move {
                call(&socket, json!({"method":"thread-start",
                    "params":{"project":"p1","slug":"review","task":"Review the PR","discussion":true,"pr":1}})).await
            })
        };
        wait_for(|| reading.exists(), 3_000).await;

        let removed = call(
            &socket,
            json!({"method":"config-remove",
            "params":{"file":"projects/p1.md"}}),
        )
        .await;
        fs::write(&release, "").unwrap();
        assert_eq!(removed["result"]["restart"], "reloaded", "{removed}");
        let reply = request.await.unwrap();
        assert_eq!(reply["ok"], false, "{reply}");
        assert_eq!(
            reply["error"],
            "project p1 changed while preparing the thread; retry"
        );
        let db = Storage::open_read_only(setup.data_dir().join("fleet.sqlite")).unwrap();
        assert!(db.live_threads(Some("p1"), 1).unwrap().items.is_empty());
        daemon.stop().await.unwrap();
    });
}

// it: approves a coordinator thread's project at creation and refuses its worker's
#[test]
fn approves_a_coordinator_threads_project_at_creation_and_refuses_its_workers() {
    let unit = unit();
    unit.auto.set(true);
    let (run, _) = unit.storage.begin_run(2).expect("run");
    for (id, session, parent) in [("lead", "sc", None), ("part", "sw", Some("lead"))] {
        unit.storage
            .record_thread(&NewThread {
                id: id.to_string(),
                project: "p1".to_string(),
                slug: id.to_string(),
                repo: None,
                dir: format!("/w/{id}"),
                task: "t".to_string(),
                created_by: "owner".to_string(),
                kind: None,
                parent: parent.map(str::to_string),
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .expect("thread");
        unit.storage.prepare_thread(id, None).expect("prepare");
        unit.storage
            .begin_session(
                session,
                run.id,
                "claude",
                Some(&PaneFields {
                    agent_name: id.to_string(),
                    cwd: format!("/w/{id}"),
                    thread: Some(id.to_string()),
                }),
                None,
                None,
                None,
            )
            .expect("session");
        unit.storage
            .set_thread_state(
                id,
                ThreadState::Working,
                &ThreadFields {
                    session_id: Some(session.to_string()),
                    error: None,
                },
            )
            .expect("working");
    }
    let session = |id: &str| Caller::Session {
        session_id: id.to_string(),
    };
    assert_eq!(
        unit.as_caller(&session("sw"), &params(&[])),
        format!(
            "RefusedError: project add refused: only the owner, {INTERLOCUTOR}, a specialist or a coordinator thread adds a project"
        )
    );
    let proposed = unit.add(&session("sc"), &params(&[])).expect("propose");
    subset(
        &proposed,
        &json!({"agent": "lead", "project": "p1", "tool": "fleet.project", "status": "done", "decision": {"via": "proposer"}}),
    );
    assert_eq!(unit.files().len(), 1);
}

#[test]
fn project_add_round_trips_context_limit() {
    let unit = unit();
    let input = params(&[(
        "threadHarness",
        json!({"kind": "claude", "model": "sonnet", "contextLimit": 48_000}),
    )]);
    unit.add(&Caller::Owner, &input).expect("add with limit");
    let spec = read("gateway", &unit.file("gateway")).expect("read back");
    assert_eq!(spec.thread_harness.context_limit, Some(48_000));

    let float_unit = unit_with_float_limit();
    let float_spec = read("gateway", &float_unit.file("gateway")).expect("read back float");
    assert_eq!(float_spec.thread_harness.context_limit, Some(40_000));
}

fn unit_with_float_limit() -> Unit {
    let u = unit();
    let bad = params(&[(
        "threadHarness",
        json!({"kind": "claude", "model": "sonnet", "contextLimit": 40_000.5}),
    )]);
    assert_eq!(
        u.as_caller(&Caller::Owner, &bad),
        "RangeError: threadHarness.contextLimit must be an integer from 4000 to 2000000"
    );
    let ok = params(&[(
        "threadHarness",
        json!({"kind": "claude", "model": "sonnet", "contextLimit": 40_000.0}),
    )]);
    u.add(&Caller::Owner, &ok)
        .expect("add with integral float limit");
    u
}
