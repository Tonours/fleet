//! Port of `test/config-files.test.ts`. A thrown error is a `CallError`; the
//! expectations compare its message (`toThrow(string)` is a substring match,
//! `toThrow(/re/)` a regex match).

mod common;
#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/platform.rs"]
mod platform;

use common::database::open_storage;
use common::support::{Setup, call, run};
use common::{
    Fleet, FleetFixture, agent_file, agent_file_default, files, project_file_default, temp_dir,
    write_fleet,
};
use fixtures::subset;
use fleet::config::schema::{AgentSpec, FleetSpec, HarnessKind, HarnessProfile};
use fleet::daemon::config_files::{ConfigFiles, ConfigFilesOptions, create_config_files, diff_of};
use fleet::daemon::daemon::start_daemon;
use fleet::daemon::exchange::INTERLOCUTOR;
use fleet::daemon::proposals::{CONFIG_TOOL, Proposals, ProposalsOptions, create_proposals};
use fleet::daemon::socket::CallResult;
use fleet::daemon::tasks::Slot;
use fleet::json::sha256_hex;
use fleet::peer::caller::Caller;
use fleet::storage::db::{
    NewAsk, NewDispatch, NewThread, NewTick, PaneFields, ProposalDecision, ProposalStatus,
    Resolved, SessionEnd, SessionOutcome, Storage, ThreadFields, ThreadKind, ThreadResolution,
    ThreadState, TickOutcome,
};
use fleet::tools::registry::{ToolRegistry, builtin_tools};
use platform::wait_for;
use regex::Regex;
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;
use std::rc::Rc;
use tempfile::TempDir;

fn exchange() -> Caller {
    Caller::Session {
        session_id: "exchange".to_string(),
    }
}

fn shot() -> Caller {
    Caller::Session {
        session_id: "shot".to_string(),
    }
}

fn other() -> Caller {
    Caller::Session {
        session_id: "other".to_string(),
    }
}

fn alpha() -> AgentSpec {
    AgentSpec {
        harness_profile: None,
        pane_profile: None,
        specialist: None,
        slack: false,
        name: "alpha".to_string(),
        role: "r".to_string(),
        harness: HarnessProfile {
            kind: HarnessKind::Claude,
            model: None,
            args: None,
            context_limit: None,
        },
        project: Some("p1".to_string()),
        triggers: Vec::new(),
        tools: Vec::new(),
        autonomy: Vec::new(),
        can_ask: Vec::new(),
        allow: Vec::new(),
    }
}

fn p1() -> String {
    project_file_default("goal: First\ndir: /w/p1\nthreadHarness:\n  kind: claude")
}

fn p2() -> String {
    project_file_default("goal: Second\ndir: /w/p2\nthreadHarness:\n  kind: claude")
}

fn alpha_file() -> String {
    agent_file_default("harness:\n  kind: claude\nproject: p1")
}

fn beta_file() -> String {
    agent_file("harness:\n  kind: claude", "You review.")
}

fn pane(cwd: &str, agent: &str) -> PaneFields {
    PaneFields {
        agent_name: agent.to_string(),
        cwd: cwd.to_string(),
        thread: None,
    }
}

struct Unit {
    fleet: Fleet,
    storage: Rc<Storage>,
    run_id: i64,
    proposals: Rc<Proposals>,
    files: Rc<ConfigFiles>,
    restarts: Rc<Cell<usize>>,
    logs: Rc<std::cell::RefCell<Vec<String>>>,
    auto: Rc<Cell<bool>>,
    _db: TempDir,
}

fn unit() -> Unit {
    let fleet = write_fleet(FleetFixture {
        toml: None,
        agents: files(&[("alpha.md", &alpha_file())]),
        projects: files(&[("p1.md", &p1()), ("p2.md", &p2())]),
    });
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
            "shot",
            run.id,
            "claude",
            None,
            Some(INTERLOCUTOR),
            None,
            None,
        )
        .expect("one-shot session");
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
    let restarts = Rc::new(Cell::new(0_usize));
    let auto = Rc::new(Cell::new(false));
    let logs = Rc::new(std::cell::RefCell::new(Vec::new()));
    let holder: Rc<Slot<ConfigFiles>> = Rc::new(Slot::default());
    let mut options = ProposalsOptions::new(
        Rc::clone(&storage),
        FleetSpec {
            timezone: "Europe/Paris".to_string(),
            agents: vec![alpha()],
            projects: Vec::new().into(),
        },
        Rc::new(HashMap::new()),
    );
    options.appliers.insert(CONFIG_TOOL.to_string(), {
        let holder = Rc::clone(&holder);
        Rc::new(move |args| match holder.get() {
            Some(files) => files.apply(args),
            None => Ok(String::new()),
        })
    });
    let proposals = create_proposals(options);
    let config_files = Rc::new(create_config_files(ConfigFilesOptions {
        config_dir: fleet.config_dir(),
        registry: Rc::new(builtin_tools()),
        storage: Rc::clone(&storage),
        log: {
            let logs = Rc::clone(&logs);
            Rc::new(move |line| logs.borrow_mut().push(line.to_string()))
        },
        propose: {
            let proposals = Rc::clone(&proposals);
            let auto = Rc::clone(&auto);
            Rc::new(move |session, change, summary| {
                let created =
                    proposals.reserve(session, CONFIG_TOOL, &change.to_value(), summary)?;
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
    holder.set(Rc::clone(&config_files));
    Unit {
        fleet,
        storage,
        run_id: run.id,
        proposals,
        files: config_files,
        restarts,
        logs,
        auto,
        _db: db,
    }
}

impl Unit {
    fn dir(&self) -> PathBuf {
        self.fleet.config_dir()
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.dir().join(file)).expect("read config file")
    }

    fn exists(&self, file: &str) -> bool {
        self.dir().join(file).exists()
    }

    fn put(&self, caller: &Caller, file: &str, content: &str) -> CallResult<Value> {
        self.files
            .put(caller, Some(&json!({"file": file, "content": content})))
    }

    fn remove(&self, caller: &Caller, file: &str) -> CallResult<Value> {
        self.files.remove(caller, Some(&json!({"file": file})))
    }

    fn approve(&self, id: &str) -> CallResult<fleet::storage::db::ProposalRecord> {
        self.proposals
            .approve(&Caller::Owner, Some(&json!({"id": id})))
    }
}

fn message<T>(result: CallResult<T>) -> String {
    match result {
        Ok(_) => "no error".to_string(),
        Err(error) => error.message().to_string(),
    }
}

/// `expect(() => ...).toThrow("text")`.
#[track_caller]
fn throws<T>(result: CallResult<T>, expected: &str) {
    let text = message(result);
    assert!(text.contains(expected), "{text:?} lacks {expected:?}");
}

/// `expect(() => ...).toThrow(/pattern/)`.
#[track_caller]
fn throws_like<T>(result: CallResult<T>, pattern: &str) {
    let text = message(result);
    assert!(
        Regex::new(pattern).expect("regex").is_match(&text),
        "{text:?} does not match {pattern}"
    );
}

fn id_of(value: &Value) -> String {
    value["id"].as_str().expect("an id").to_string()
}

fn sha(text: &str) -> String {
    sha256_hex(text)
}

fn iso_now() -> String {
    fleet::time::iso_string(fleet::time::now_ms())
}

fn thread(id: &str, project: &str, slug: &str, task: &str) -> NewThread {
    NewThread {
        id: id.to_string(),
        project: project.to_string(),
        slug: slug.to_string(),
        repo: None,
        dir: format!("/w/{project}"),
        task: task.to_string(),
        created_by: "owner".to_string(),
        kind: None,
        parent: None,
        model: None,
        effort: None,
        harness: None,
        profile: None,
        done_when: None,
    }
}

fn ended(storage: &Storage, id: &str) {
    storage
        .end_session(
            id,
            &SessionEnd {
                outcome: SessionOutcome::Ok,
                exit_code: Some(0),
                tokens: None,
            },
        )
        .expect("end session");
}

// it: writes each kind of file for the owner, then restarts
#[test]
fn writes_each_kind_of_file_for_the_owner_then_restarts() {
    let unit = unit();
    let project = p1().replace("First", "First, renamed");
    assert_eq!(
        unit.put(&Caller::Owner, "projects/p1.md", &project)
            .expect("put"),
        json!({"file": "projects/p1.md", "restart": "restarting"})
    );
    assert_eq!(unit.read("projects/p1.md"), project);
    unit.put(&Caller::Owner, "agents/beta.md", &beta_file())
        .expect("put");
    assert_eq!(unit.read("agents/beta.md"), beta_file());
    let toml = unit
        .read("fleet.toml")
        .replace("Europe/Paris", "Europe/London");
    unit.put(&Caller::Owner, "fleet.toml", &toml).expect("put");
    assert_eq!(unit.read("fleet.toml"), toml);
    assert_eq!(unit.restarts.get(), 3);
    assert_eq!(
        unit.files
            .show(Some(&json!({"file": "fleet.toml"})))
            .expect("show"),
        json!({"file": "fleet.toml", "content": toml})
    );
    assert_eq!(
        unit.files
            .show(Some(&json!({"file": "agents/nobody.md"})))
            .expect("show"),
        json!({"file": "agents/nobody.md", "content": null})
    );
    assert!(!unit.exists(&format!("agents/.beta.md.{}.tmp", std::process::id())));
}

// it: refuses a fleet.toml that breaks only an inactive mode
#[test]
fn refuses_a_fleet_toml_that_breaks_only_an_inactive_mode() {
    let unit = unit();
    let before = unit.read("fleet.toml");
    let broken = format!("{before}[modes.away]\nhomes.claude = \"/nonexistent-fleet-home\"\n");
    throws_like(
        unit.put(&Caller::Owner, "fleet.toml", &broken),
        "(?s)under mode away: .*is not a directory",
    );
    assert_eq!(unit.read("fleet.toml"), before);
    assert_eq!(unit.restarts.get(), 0);
    let fine = format!("{before}[modes.away]\n");
    unit.put(&Caller::Owner, "fleet.toml", &fine).expect("put");
    assert_eq!(unit.read("fleet.toml"), fine);
}

// it: keeps the mode of the file it replaces
#[test]
fn keeps_the_mode_of_the_file_it_replaces() {
    let unit = unit();
    let path = unit.dir().join("projects").join("p1.md");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("chmod");
    unit.put(
        &Caller::Owner,
        "projects/p1.md",
        &p1().replace("First", "Again"),
    )
    .expect("put");
    let mode = fs::metadata(&path).expect("stat").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

// it: refuses a change that would not start, leaving the file untouched
#[test]
fn refuses_a_change_that_would_not_start_leaving_the_file_untouched() {
    let unit = unit();
    let cases = [
        (
            "projects/p1.md",
            "---\ngoal: [\n---\nx\n".to_string(),
            r"projects/p1\.md: invalid YAML",
        ),
        (
            "agents/beta.md",
            agent_file_default("harness:\n  kind: claude\nproject: nowhere"),
            r#"agents/beta\.md: project: "nowhere" names no project"#,
        ),
        (
            "agents/beta.md",
            agent_file_default("harness:\n  kind: claude\ntools: [gh.merge]"),
            r#"(?s)startup checks failed for .*agents/beta\.md: tools: "gh\.merge" is not in the tool registry"#,
        ),
        (
            "fleet.toml",
            "timezone = ".to_string(),
            r"fleet\.toml: invalid TOML",
        ),
    ];
    for (file, content, pattern) in cases {
        throws_like(unit.put(&Caller::Owner, file, &content), pattern);
    }
    throws(
        unit.put(&Caller::Owner, "projects/p1.md", "x"),
        &format!("invalid configuration in {}:", unit.dir().display()),
    );
    assert_eq!(unit.read("projects/p1.md"), p1());
    assert!(!unit.exists("agents/beta.md"));
    assert_eq!(unit.restarts.get(), 0);
}

// it: takes only the configuration files, never through a link
#[test]
fn takes_only_the_configuration_files_never_through_a_link() {
    let unit = unit();
    for file in [
        "agents/../fleet.toml",
        "projects/p1.txt",
        "/etc/hosts",
        "agents/Beta.md",
        "fleet.toml.bak",
        "agents/sub/x.md",
        &format!("agents/{}.md", "a".repeat(65)),
    ] {
        throws(
            unit.put(&Caller::Owner, file, "x"),
            "file must be fleet.toml, agents/<name>.md, projects/<slug>.md or automations/<name>.md",
        );
    }
    throws(
        unit.files.put(
            &Caller::Owner,
            Some(&json!({"file": "projects/p1.md", "content": p1(), "extra": 1})),
        ),
        "config-put takes only file and content",
    );
    throws(
        unit.put(&Caller::Owner, "projects/p1.md", &p1()),
        "projects/p1.md already has this content",
    );
    throws(
        unit.put(&Caller::Owner, "projects/p1.md", "a\0b"),
        "content has a NUL byte",
    );
    let real_dir = temp_dir();
    let real = real_dir.path().join("real.md");
    fs::write(&real, p1()).expect("write");
    symlink(&real, unit.dir().join("projects").join("linked.md")).expect("symlink");
    throws(
        unit.put(
            &Caller::Owner,
            "projects/linked.md",
            &p1().replace("First", "Linked"),
        ),
        "projects/linked.md is a symbolic link; change it where it points",
    );
    assert_eq!(fs::read_to_string(&real).expect("read"), p1());
}

// it: removes only a project that nothing uses
#[test]
fn removes_only_a_project_that_nothing_uses() {
    let unit = unit();
    throws(
        unit.remove(&Caller::Owner, "fleet.toml"),
        "only a project, agent or automation file can be removed",
    );
    throws(
        unit.remove(&Caller::Owner, "projects/p9.md"),
        "projects/p9.md does not exist",
    );
    throws_like(
        unit.remove(&Caller::Owner, "projects/p1.md"),
        r#"agents/alpha\.md: project: "p1" names no project"#,
    );
    let away = NewDispatch {
        id: "d1".into(),
        project: "p2".into(),
        slug: "away".into(),
        kind: ThreadKind::Thread,
        machine: "mini".into(),
        ssh: "mini".into(),
        fleet: "there".into(),
        repo: "acme/web".into(),
        branch: None,
    };
    unit.storage.record_dispatch(&away).expect("dispatch");
    throws(
        unit.remove(&Caller::Owner, "projects/p2.md"),
        "project p2 has live threads; resolve them first",
    );
    assert!(unit.storage.fail_dispatch("d1", "gone").expect("fail"));
    unit.storage
        .record_thread(&thread("t1", "p2", "login", "Fix the login."))
        .expect("thread");
    throws(
        unit.remove(&Caller::Owner, "projects/p2.md"),
        "project p2 has live threads; resolve them first",
    );
    unit.storage
        .set_thread_state("t1", ThreadState::Failed, &ThreadFields::default())
        .expect("state");
    unit.storage
        .resolve_thread(
            "t1",
            &Resolved {
                resolution: ThreadResolution::Owner,
                head: None,
                kept: None,
            },
        )
        .expect("resolve");
    let memory = unit
        .proposals
        .remember(
            "other",
            Some(&json!({"text": "p1 lesson", "scope": "project"})),
        )
        .expect("remember");
    assert_eq!(memory.proposal.project.as_deref(), Some("p1"));
    unit.remove(&Caller::Owner, "projects/p2.md")
        .expect("remove");
    assert!(!unit.exists("projects/p2.md"));
    unit.put(&Caller::Owner, "agents/alpha.md", &beta_file())
        .expect("put");
    throws(
        unit.remove(&Caller::Owner, "projects/p1.md"),
        "project p1 has open proposals; decide them first",
    );
    assert_eq!(unit.restarts.get(), 2);
}

// it: turns the interlocutor's changes into proposals with an exact diff
#[test]
fn turns_the_interlocutors_changes_into_proposals_with_an_exact_diff() {
    let unit = unit();
    throws(
        unit.put(&exchange(), "fleet.toml", "x"),
        "only the owner changes fleet.toml",
    );
    throws(
        unit.put(&shot(), "agents/alpha.md", &beta_file()),
        "only the owner replaces an agent file",
    );
    throws(
        unit.put(&shot(), "fleet.toml", "x"),
        "only the owner changes fleet.toml",
    );
    throws(
        unit.put(&other(), "agents/beta.md", &beta_file()),
        &format!(
            "config put refused: only the owner, {INTERLOCUTOR}, a specialist or a coordinator thread changes the configuration"
        ),
    );
    throws_like(
        unit.put(&exchange(), "agents/beta.md", "x"),
        "invalid configuration in",
    );

    let added = unit
        .put(&exchange(), "agents/beta.md", &beta_file())
        .expect("propose");
    subset(
        &added,
        &json!({
            "tool": CONFIG_TOOL,
            "status": "pending",
            "summary": "add agents/beta.md · -0 +6 lines",
            "args": {
                "file": "agents/beta.md",
                "content": beta_file(),
                "base": null,
                "diff": "+---\n+harness:\n+  kind: claude\n+---\n+You review.\n+",
            },
        }),
    );
    let renamed = p1().replace("First", "Renamed");
    let replaced = unit
        .put(&exchange(), "projects/p1.md", &renamed)
        .expect("propose");
    subset(
        &replaced,
        &json!({
            "summary": "replace projects/p1.md · -1 +1 lines",
            "args": {"base": sha(&p1()), "diff": "-goal: First\n+goal: Renamed"},
        }),
    );
    let removed = unit.remove(&exchange(), "projects/p2.md").expect("propose");
    subset(
        &removed,
        &json!({
            "summary": "remove projects/p2.md · -8 +0 lines",
            "args": {"content": null, "base": sha(&p2())},
        }),
    );
    assert_eq!(unit.read("projects/p1.md"), p1());
    assert_eq!(unit.restarts.get(), 0);

    let approved = unit.approve(&id_of(&added)).expect("approve");
    assert_eq!(approved.status, ProposalStatus::Done);
    assert_eq!(unit.read("agents/beta.md"), beta_file());
    throws(
        unit.approve(&id_of(&added)),
        &format!("proposal {} is done", id_of(&added)),
    );
    unit.approve(&id_of(&replaced)).expect("approve");
    assert_eq!(unit.read("projects/p1.md"), renamed);
    unit.approve(&id_of(&removed)).expect("approve");
    assert!(fs::read_to_string(unit.dir().join("projects/p2.md")).is_err());
}

// it: settles a proposal whose file was written before a crash
#[test]
fn settles_a_proposal_whose_file_was_written_before_a_crash() {
    let unit = unit();
    let changed = unit
        .put(
            &exchange(),
            "projects/p1.md",
            &p1().replace("First", "Mine"),
        )
        .expect("propose");
    let proposal = unit
        .storage
        .proposal(&id_of(&changed))
        .expect("read")
        .expect("proposal");
    unit.files.apply(&proposal.args).expect("apply");
    assert_eq!(
        unit.storage
            .proposal(&id_of(&changed))
            .expect("read")
            .expect("proposal")
            .status,
        ProposalStatus::Pending
    );

    let approved = unit.approve(&id_of(&changed)).expect("approve");
    assert_eq!(approved.status, ProposalStatus::Done);
    assert!(approved.external_ref.is_some());
    assert_eq!(unit.read("projects/p1.md"), p1().replace("First", "Mine"));

    let removal = unit.remove(&exchange(), "projects/p2.md").expect("propose");
    let args = unit
        .storage
        .proposal(&id_of(&removal))
        .expect("read")
        .expect("proposal")
        .args;
    unit.files.apply(&args).expect("apply");
    let removed = unit.approve(&id_of(&removal)).expect("approve");
    assert_eq!(removed.status, ProposalStatus::Done);
    assert!(fs::read_to_string(unit.dir().join("projects/p2.md")).is_err());
}

// it: re-checks a proposal against the files when the owner approves it
#[test]
fn re_checks_a_proposal_against_the_files_when_the_owner_approves_it() {
    let unit = unit();
    let changed = unit
        .put(
            &exchange(),
            "projects/p1.md",
            &p1().replace("First", "Mine"),
        )
        .expect("propose");
    fs::write(
        unit.dir().join("projects").join("p1.md"),
        p1().replace("First", "Hand"),
    )
    .expect("write");
    throws(
        unit.approve(&id_of(&changed)),
        "projects/p1.md changed since the proposal; propose it again",
    );
    assert_eq!(
        unit.storage
            .proposal(&id_of(&changed))
            .expect("read")
            .expect("proposal")
            .status,
        ProposalStatus::Pending
    );

    let created = unit
        .put(&exchange(), "agents/beta.md", &beta_file())
        .expect("propose");
    fs::write(
        unit.dir().join("agents").join("beta.md"),
        agent_file("harness:\n  kind: claude", "You review by hand."),
    )
    .expect("write");
    throws(
        unit.approve(&id_of(&created)),
        "agents/beta.md changed since the proposal; propose it again",
    );

    let removal = unit.remove(&exchange(), "projects/p2.md").expect("propose");
    unit.storage
        .record_thread(&thread("t2", "p2", "late", "Started after the proposal."))
        .expect("thread");
    throws(
        unit.approve(&id_of(&removal)),
        "project p2 has live threads; resolve them first",
    );
    assert_eq!(unit.read("projects/p2.md"), p2());

    throws(
        unit.files.apply(&json!({
            "file": "projects/p2.md",
            "content": p2().replace("Second", "Forged"),
            "base": sha(&p2()),
            "diff": "+nothing to see",
        })),
        "the proposal's diff does not match its content",
    );
    let toml = unit.read("fleet.toml");
    throws(
        unit.files.apply(&json!({
            "file": "fleet.toml",
            "content": "timezone = 'UTC'",
            "base": sha(&toml),
            "diff": diff_of(Some(&toml), Some("timezone = 'UTC'")).diff,
        })),
        "only the owner changes fleet.toml",
    );
    throws(
        unit.files.apply(&json!({
            "file": "projects/p2.md",
            "content": null,
            "base": null,
            "diff": "",
            "x": 1,
        })),
        "fleet.config takes only file, content, base, diff and owner",
    );
}

// it: refuses a linked folder, a target that is not a file and bad content sizes
#[test]
fn refuses_a_linked_folder_a_target_that_is_not_a_file_and_bad_content_sizes() {
    let unit = unit();
    let elsewhere = temp_dir();
    fs::remove_dir_all(unit.dir().join("projects")).expect("remove projects");
    symlink(elsewhere.path(), unit.dir().join("projects")).expect("symlink");
    throws(
        unit.put(&Caller::Owner, "projects/p3.md", &p2()),
        "projects is a symbolic link; change projects/p3.md where it points",
    );
    fs::create_dir(unit.dir().join("agents").join("beta.md")).expect("mkdir");
    throws(
        unit.put(&Caller::Owner, "agents/beta.md", &beta_file()),
        "agents/beta.md is not a file",
    );
    for content in ["".to_string(), "a".repeat(131_073)] {
        throws(
            unit.put(&Caller::Owner, "agents/gamma.md", &content),
            "content must be 1 to 131072 bytes",
        );
    }
}

// it: replaces a temporary file left by a crash
#[test]
fn replaces_a_temporary_file_left_by_a_crash() {
    let unit = unit();
    let temp = unit
        .dir()
        .join("projects")
        .join(format!(".p1.md.{}.tmp", std::process::id()));
    fs::write(&temp, "stale").expect("write");
    let content = p1().replace("First", "Fresh");
    unit.put(&Caller::Owner, "projects/p1.md", &content)
        .expect("put");
    assert_eq!(unit.read("projects/p1.md"), content);
    assert!(!temp.exists());
}

// it: keeps the interlocutor's own agent file with the owner alone (its `allow` is merge authority), even when absent
#[test]
fn keeps_the_interlocutors_own_agent_file_with_the_owner_alone() {
    let unit = unit();
    let file = format!("agents/{INTERLOCUTOR}.md");
    throws(
        unit.put(&shot(), &file, &beta_file()),
        &format!("only the owner changes {file}"),
    );
    throws(
        unit.remove(&shot(), &file),
        &format!("only the owner changes {file}"),
    );
    throws(
        unit.put(&other(), &file, &beta_file()),
        "config put refused",
    );
    throws(
        unit.put(&exchange(), &file, &beta_file()),
        &format!("only the owner changes {file}"),
    );
    throws(
        unit.remove(&exchange(), &file),
        &format!("only the owner changes {file}"),
    );
    assert!(!unit.exists(&file));
    unit.put(&Caller::Owner, &file, &beta_file())
        .expect("owner");
    assert_eq!(unit.read(&file), beta_file());
}

// it: lets the chief pane replace an agent file at once, as the owner does
#[test]
fn lets_the_chief_pane_replace_an_agent_file_at_once() {
    let unit = unit();
    let written = unit
        .put(&exchange(), "agents/alpha.md", &beta_file())
        .expect("replace");
    assert_eq!(written["restart"], "restarting");
    assert_eq!(unit.read("agents/alpha.md"), beta_file());
    let line = format!(
        "config: agents/alpha.md written by {INTERLOCUTOR} (exchange): sha256 {}..{}",
        &sha(&alpha_file())[..8],
        &sha(&beta_file())[..8]
    );
    assert_eq!(*unit.logs.borrow(), vec![line]);
    unit.put(&Caller::Owner, "agents/alpha.md", &alpha_file())
        .expect("owner");
    assert_eq!(unit.logs.borrow().len(), 1, "the owner is not logged");
    throws(
        unit.put(&exchange(), "fleet.toml", "x"),
        "only the owner changes fleet.toml",
    );
}

// it: refuses removing an agent with an approved proposal, and lets the interlocutor change a project named like itself
#[test]
fn refuses_removing_an_agent_with_an_approved_proposal_and_lets_the_interlocutor_change_a_project_named_like_itself()
 {
    let unit = unit();
    let memory = unit
        .proposals
        .remember("other", Some(&json!({"text": "a lesson"})))
        .expect("remember");
    unit.storage
        .decide_proposal(
            &memory.proposal.id,
            ProposalStatus::Approved,
            &ProposalDecision {
                at: iso_now(),
                via: "cli".to_string(),
                reason: None,
                note: None,
            },
        )
        .expect("decide");
    throws(
        unit.remove(&Caller::Owner, "agents/alpha.md"),
        "agent alpha has open sessions, proposals; finish them first",
    );
    let own = p2().replace("Second", "Named like the interlocutor");
    fs::write(
        unit.dir()
            .join("projects")
            .join(format!("{INTERLOCUTOR}.md")),
        p2(),
    )
    .expect("write");
    let proposed = unit
        .put(&exchange(), &format!("projects/{INTERLOCUTOR}.md"), &own)
        .expect("propose");
    assert_eq!(proposed["status"], "pending");
}

// it: removes only an agent with nothing open
#[test]
fn removes_only_an_agent_with_nothing_open() {
    let unit = unit();
    let at = iso_now();
    let gone = || !unit.exists("agents/beta.md");
    let refused = |what: &str| {
        throws(
            unit.remove(&Caller::Owner, "agents/beta.md"),
            &format!("agent beta has open {what}; finish them first"),
        );
    };
    unit.put(&Caller::Owner, "agents/beta.md", &beta_file())
        .expect("put");
    throws(
        unit.remove(&Caller::Owner, "agents/alpha.md"),
        "agent alpha has open sessions; finish them first",
    );
    let begin = |id: &str| {
        unit.storage
            .begin_session(
                id,
                unit.run_id,
                "claude",
                Some(&pane("/w", "beta")),
                Some("beta"),
                None,
                None,
            )
            .expect("session");
    };
    begin("b1");
    refused("sessions");
    ended(&unit.storage, "b1");
    unit.storage
        .advance_schedule(
            "beta",
            "daily",
            &at,
            Some(&NewTick {
                id: "k1".to_string(),
                agent: "beta".to_string(),
                trigger: "daily".to_string(),
                slot: at.clone(),
                admitted_at: at.clone(),
            }),
        )
        .expect("schedule");
    refused("ticks");
    unit.storage
        .end_tick("k1", TickOutcome::Ok, None, &at)
        .expect("end tick");
    unit.storage
        .record_ask(&NewAsk {
            id: "a1".to_string(),
            from: "alpha".to_string(),
            to: "beta".to_string(),
            chain: "c".to_string(),
            stack: vec!["alpha".to_string()],
            request: "r".to_string(),
            session_id: "other".to_string(),
            created_at: at.clone(),
            deadline_at: fleet::time::iso_string(fleet::time::now_ms() + 60_000),
        })
        .expect("ask");
    refused("asks");
    unit.storage
        .answer_ask("a1", "done", "other", &at)
        .expect("answer");
    begin("b3");
    let memory = unit
        .proposals
        .remember("b3", Some(&json!({"text": "a lesson"})))
        .expect("remember");
    ended(&unit.storage, "b3");
    refused("proposals");
    unit.proposals
        .reject(
            &Caller::Owner,
            Some(&json!({"id": memory.proposal.id, "reason": "other"})),
        )
        .expect("reject");
    unit.put(
        &Caller::Owner,
        "agents/alpha.md",
        &agent_file_default("harness:\n  kind: claude\nproject: p1\ncanAsk: [beta]"),
    )
    .expect("put");
    throws_like(
        unit.remove(&Caller::Owner, "agents/beta.md"),
        r#"agents/alpha\.md: canAsk: "beta" is not an agent"#,
    );
    unit.put(&Caller::Owner, "agents/alpha.md", &alpha_file())
        .expect("put");
    let removal = unit.remove(&exchange(), "agents/beta.md").expect("propose");
    subset(
        &removal,
        &json!({
            "summary": "remove agents/beta.md · -6 +0 lines",
            "args": {"content": null, "base": sha(&beta_file())},
        }),
    );
    begin("b2");
    throws(
        unit.approve(&id_of(&removal)),
        "agent beta has open sessions; finish them first",
    );
    ended(&unit.storage, "b2");
    assert!(!gone());
    unit.approve(&id_of(&removal)).expect("approve");
    assert!(gone());
    assert_eq!(unit.restarts.get(), 3);
}

// it: refuses an approval once the configuration it lands in would not start
#[test]
fn refuses_an_approval_once_the_configuration_it_lands_in_would_not_start() {
    let unit = unit();
    let removal = unit.remove(&exchange(), "projects/p2.md").expect("propose");
    fs::write(
        unit.dir().join("agents").join("beta.md"),
        agent_file_default("harness:\n  kind: claude\nproject: p2"),
    )
    .expect("write");
    throws_like(
        unit.approve(&id_of(&removal)),
        r#"agents/beta\.md: project: "p2" names no project"#,
    );
    assert_eq!(
        unit.storage
            .proposal(&id_of(&removal))
            .expect("read")
            .expect("proposal")
            .status,
        ProposalStatus::Pending
    );
    assert_eq!(unit.read("projects/p2.md"), p2());
}

// it: records a fresh proposal when a decided change is proposed again
#[test]
fn records_a_fresh_proposal_when_a_decided_change_is_proposed_again() {
    let unit = unit();
    let put = || {
        unit.put(
            &exchange(),
            "projects/p1.md",
            &p1().replace("First", "Again"),
        )
        .expect("propose")
    };
    let first = put();
    assert_eq!(id_of(&put()), id_of(&first));
    unit.proposals
        .reject(
            &Caller::Owner,
            Some(&json!({"id": id_of(&first), "reason": "other"})),
        )
        .expect("reject");
    let second = put();
    assert_ne!(id_of(&second), id_of(&first));
    assert_eq!(second["status"], "pending");
}

// it: diffs only the lines that change
#[test]
fn diffs_only_the_lines_that_change() {
    let check = |before: Option<&str>, after: Option<&str>, diff: &str, removed, added| {
        let found = diff_of(before, after);
        assert_eq!(
            (found.diff.as_str(), found.removed, found.added),
            (diff, removed, added)
        );
    };
    check(
        Some("a\nb\nc\nd"),
        Some("a\nx\ny\nd"),
        "-b\n-c\n+x\n+y",
        2,
        2,
    );
    check(Some("a\na"), Some("a\na\na"), "+a", 0, 1);
    check(None, Some("a"), "+a", 0, 1);
    check(Some("a"), None, "-a", 1, 0);
}

// it: reloads a project edit under the running mode without a restart
#[test]
fn reloads_a_project_edit_under_the_running_mode() {
    run(async {
        let fleet = write_fleet(FleetFixture {
            toml: None,
            agents: None,
            projects: files(&[("p1.md", &p1())]),
        });
        let config_dir = fleet.config_dir();
        let home = temp_dir();
        let toml = config_dir.join("fleet.toml");
        let text = fs::read_to_string(&toml).unwrap();
        fs::write(
            &toml,
            format!(
                "{text}[modes.perso]\nhomes.claude = \"{}\"\n",
                home.path().display()
            ),
        )
        .unwrap();
        let setup = Setup::with_fleet(fleet);
        fs::create_dir_all(setup.data_dir()).unwrap();
        fs::write(setup.data_dir().join("mode"), "perso\n").unwrap();
        let restarted = Rc::new(Cell::new(0_usize));
        let mut options = setup.options();
        options.restart = Some({
            let restarted = Rc::clone(&restarted);
            Rc::new(move || restarted.set(restarted.get() + 1))
        });
        let daemon = start_daemon(options).await.expect("start");
        let renamed = p1().replace("First", "Renamed");
        let put = call(
            &daemon.socket_path,
            json!({"method": "config-put", "params": {"file": "projects/p1.md", "content": renamed}}),
        )
        .await;
        assert_eq!(put["result"]["restart"], "reloaded", "{put}");
        assert_eq!(restarted.get(), 0);
        daemon.stop().await.expect("stop");
    });
}

// it: reloads project files written by the owner and an approved proposal
#[test]
fn reloads_owner_and_approved_project_edits_without_a_restart() {
    run(async {
        let fleet = write_fleet(FleetFixture {
            toml: None,
            agents: None,
            projects: files(&[("p1.md", &p1())]),
        });
        let config_dir = fleet.config_dir();
        let setup = Setup::with_fleet(fleet);
        let restarted = Rc::new(Cell::new(0_usize));
        let mut options = setup.options();
        options.restart = Some({
            let restarted = Rc::clone(&restarted);
            Rc::new(move || restarted.set(restarted.get() + 1))
        });
        let daemon = start_daemon(options).await.expect("start");
        let socket = daemon.socket_path.clone();
        let side = Rc::new(open_storage(setup.data_dir().join("fleet.sqlite")).expect("open"));
        let renamed = p1().replace("First", "Renamed");
        assert_eq!(
            call(
                &socket,
                json!({"method": "config-put", "params": {"file": "projects/p1.md", "content": renamed}}),
            )
            .await,
            json!({"ok": true, "result": {"file": "projects/p1.md", "restart": "reloaded"}})
        );
        let context = call(
            &socket,
            json!({"method":"context", "params":{"project":"p1"}}),
        )
        .await;
        assert_eq!(context["result"]["project"]["goal"], "Renamed", "{context}");
        assert_eq!(restarted.get(), 0);
        let reformatted = renamed.replace("goal: ", "goal:  ");
        let same = call(
            &socket,
            json!({"method":"config-put",
            "params":{"file":"projects/p1.md","content": reformatted}}),
        )
        .await;
        assert_eq!(same["result"]["restart"], "unchanged", "{same}");
        assert_eq!(
            call(
                &socket,
                json!({"method": "config-show", "params": {"file": "projects/p1.md"}}),
            )
            .await,
            json!({"ok": true, "result": {"file": "projects/p1.md", "content": reformatted}})
        );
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
        let content = p1().replace("First", "Proposed");
        let registry: Rc<ToolRegistry> = Rc::new(HashMap::new());
        let proposed = create_proposals(ProposalsOptions::new(
            Rc::clone(&side),
            FleetSpec {
                timezone: "Europe/Paris".to_string(),
                agents: Vec::new(),
                projects: Vec::new().into(),
            },
            registry,
        ))
        .reserve(
            "exchange",
            CONFIG_TOOL,
            &json!({
                "file": "projects/p1.md",
                "content": content,
                "base": sha(&reformatted),
                "diff": diff_of(Some(&reformatted), Some(&content)).diff,
            }),
            "replace projects/p1.md · -1 +1 lines",
        )
        .expect("reserve");
        let approved = call(
            &socket,
            json!({"method": "approve", "params": {"id": proposed.proposal.id}}),
        )
        .await;
        subset(
            &approved,
            &json!({
                "ok": true,
                "result": {
                    "status": "done",
                    "externalRef": config_dir.join("projects").join("p1.md").to_string_lossy(),
                    "restart": "reloaded",
                },
            }),
        );
        assert_eq!(
            fs::read_to_string(config_dir.join("projects").join("p1.md")).expect("read"),
            content
        );
        let context = call(
            &socket,
            json!({"method":"context", "params":{"project":"p1"}}),
        )
        .await;
        assert_eq!(
            context["result"]["project"]["goal"], "Proposed",
            "{context}"
        );
        assert_eq!(restarted.get(), 0);
        let edited = fs::read_to_string(config_dir.join("fleet.toml"))
            .expect("fleet.toml")
            .replace("Europe/Paris", "UTC");
        let changed = call(
            &socket,
            json!({"method":"config-put",
            "params":{"file":"fleet.toml","content":edited}}),
        )
        .await;
        assert_eq!(changed["result"]["restart"], "restarting", "{changed}");
        wait_for(|| restarted.get() == 1, 10_000).await;
        assert_eq!(
            call(
                &socket,
                json!({"method": "config-remove", "params": {"file": "fleet.toml"}}),
            )
            .await,
            json!({"ok": false, "code": "invalid", "error": "only a project, agent or automation file can be removed"})
        );
        side.close().expect("close");
        daemon.stop().await.expect("stop");
    });
}

fn thread_session(unit: &Unit, session: &str, id: &str, parent: Option<&str>) {
    unit.storage
        .record_thread(&NewThread {
            parent: parent.map(str::to_string),
            ..thread(id, "p1", id, "t")
        })
        .expect("thread");
    unit.storage.prepare_thread(id, None).expect("prepare");
    unit.storage
        .begin_session(
            session,
            unit.run_id,
            "claude",
            Some(&PaneFields {
                agent_name: id.to_string(),
                cwd: "/w/p1".to_string(),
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

// it: approves a coordinator thread's change at creation, within the exchange's limits, and refuses its worker's
#[test]
fn approves_a_coordinator_threads_change_at_creation_and_refuses_its_workers() {
    let unit = unit();
    unit.auto.set(true);
    thread_session(&unit, "sc", "lead", None);
    thread_session(&unit, "sw", "part", Some("lead"));
    let coordinator = Caller::Session {
        session_id: "sc".to_string(),
    };
    throws(
        unit.put(&coordinator, "fleet.toml", "x"),
        "only the owner changes fleet.toml",
    );
    throws(
        unit.put(
            &Caller::Session {
                session_id: "sw".to_string(),
            },
            "agents/beta.md",
            &beta_file(),
        ),
        &format!(
            "config put refused: only the owner, {INTERLOCUTOR}, a specialist or a coordinator thread changes the configuration"
        ),
    );
    let added = unit
        .put(&coordinator, "agents/beta.md", &beta_file())
        .expect("propose");
    subset(
        &added,
        &json!({
            "tool": CONFIG_TOOL,
            "status": "done",
            "agent": "lead",
            "project": "p1",
            "decision": { "via": "proposer" },
        }),
    );
    assert_eq!(unit.read("agents/beta.md"), beta_file());
}

// it: approves the interlocutor's change at creation and leaves it pending when nothing decides at creation
#[test]
fn approves_the_interlocutors_change_at_creation_through_the_proposer() {
    let unit = unit();
    let exchange = Caller::Session {
        session_id: "exchange".to_string(),
    };
    let held = unit
        .put(&exchange, "agents/beta.md", &beta_file())
        .expect("propose");
    assert_eq!(held["status"], "pending");
    assert!(!unit.exists("agents/beta.md"));
    unit.auto.set(true);
    let removed = unit.remove(&exchange, "projects/p2.md").expect("propose");
    assert_eq!(removed["status"], "done");
    assert_eq!(removed["decision"]["via"], "proposer");
    assert!(!unit.exists("projects/p2.md"));
}

#[test]
fn takes_an_automation_file_from_the_owner_only() {
    let unit = unit();
    let rule = "---\non: red\ndo: start\n---\nFix the red checks.\n";
    for caller in [shot(), other()] {
        assert!(unit.put(&caller, "automations/pr-red.md", rule).is_err());
    }
    throws(
        unit.put(&shot(), "automations/pr-red.md", rule),
        "only the owner changes automations/pr-red.md",
    );
    assert!(!unit.exists("automations/pr-red.md"));
    throws_like(
        unit.put(
            &Caller::Owner,
            "automations/pr-red.md",
            "---\non: red\ndo: retry\n---\nX.\n",
        ),
        "automations/pr-red.md: do: \"retry\" does not apply to red events",
    );
    unit.put(&Caller::Owner, "automations/pr-red.md", rule)
        .expect("put");
    assert_eq!(unit.read("automations/pr-red.md"), rule);
    throws(
        unit.remove(&shot(), "automations/pr-red.md"),
        "only the owner changes automations/pr-red.md",
    );
    unit.remove(&Caller::Owner, "automations/pr-red.md")
        .expect("remove");
    assert!(!unit.exists("automations/pr-red.md"));
}

#[test]
fn lets_the_chief_pane_change_an_automation_file() {
    let unit = unit();
    let rule = "---\non: red\ndo: start\n---\nFix the red checks.\n";
    let written = unit
        .put(&exchange(), "automations/pr-red.md", rule)
        .expect("put");
    assert_eq!(written["restart"], "restarting");
    assert_eq!(unit.read("automations/pr-red.md"), rule);
    unit.remove(&exchange(), "automations/pr-red.md")
        .expect("remove");
    assert!(!unit.exists("automations/pr-red.md"));
}

fn specialist_file(routing: &str) -> String {
    agent_file(
        &format!(
            "harness:\n  kind: claude\nproject: p1\nallow: [\"Bash(fleet day)\"]\nspecialist: {{ repos: [], routing: \"{routing}\" }}"
        ),
        "You hold the 1:1.",
    )
}

// it: leaves a specialist's definition to the owner alone, never approved at creation or by the decider
#[test]
fn leaves_a_specialists_definition_to_the_owner_alone() {
    let unit = unit();
    unit.auto.set(true);
    let plain = unit
        .put(&exchange(), "agents/beta.md", &beta_file())
        .expect("propose");
    subset(&plain, &json!({"status": "done"}));
    assert_eq!(plain["args"].get("owner"), None);
    unit.storage.set_specialists([
        ("alpha".to_string(), Vec::new()),
        ("beta".to_string(), Vec::new()),
    ]);
    let changed = unit
        .put(
            &exchange(),
            "agents/alpha.md",
            &specialist_file("Playbooks"),
        )
        .expect("propose");
    subset(
        &changed,
        &json!({"status": "pending", "args": {"file": "agents/alpha.md", "owner": true}}),
    );
    let id = id_of(&changed);
    let record = unit.storage.proposal(&id).expect("read").expect("proposal");
    assert!(record.decider_at.is_some(), "it goes straight to the owner");
    assert!(
        unit.storage
            .decider_proposals(10)
            .expect("queue")
            .iter()
            .all(|proposal| proposal.id != id)
    );
    for caller in [shot(), other()] {
        throws(
            unit.proposals.approve(&caller, Some(&json!({"id": id}))),
            "approve refused: only the owner decides a specialist's definition",
        );
        throws(
            unit.proposals
                .reject(&caller, Some(&json!({"id": id, "reason": "other"}))),
            "reject refused: only the owner decides a specialist's definition",
        );
    }
    assert_eq!(unit.read("agents/alpha.md"), alpha_file());
    unit.approve(&id).expect("the owner approves");
    assert_eq!(unit.read("agents/alpha.md"), specialist_file("Playbooks"));

    let removed = unit.remove(&exchange(), "agents/beta.md").expect("propose");
    subset(
        &removed,
        &json!({"status": "pending", "args": {"owner": true}}),
    );

    unit.storage
        .set_specialists(Vec::<(String, Vec<String>)>::new());
    let added = unit
        .put(&exchange(), "agents/ops.md", &specialist_file("Ops"))
        .expect("propose");
    subset(
        &added,
        &json!({"status": "pending", "args": {"owner": true}}),
    );
}

// it: refuses a change approved as plain that a specialist's definition became since
#[test]
fn refuses_a_plain_change_once_it_touches_a_specialists_definition() {
    let unit = unit();
    let pending = unit
        .put(&exchange(), "agents/beta.md", &beta_file())
        .expect("propose");
    unit.storage
        .set_specialists([("beta".to_string(), Vec::new())]);
    throws(
        unit.approve(&id_of(&pending)),
        "agents/beta.md is a specialist's definition now; propose it again",
    );
    assert!(!unit.exists("agents/beta.md"));

    let content = specialist_file("Ops");
    throws(
        unit.files.apply(&json!({
            "file": "agents/ops.md",
            "content": content,
            "base": null,
            "diff": diff_of(None, Some(&content)).diff,
        })),
        "agents/ops.md is a specialist's definition now; propose it again",
    );
    assert!(!unit.exists("agents/ops.md"));

    unit.put(&Caller::Owner, "agents/ops.md", &content)
        .expect("put");
    let removal = unit.remove(&exchange(), "agents/ops.md").expect("propose");
    subset(
        &removal,
        &json!({"status": "pending", "args": {"content": null, "owner": true}}),
    );
    for action in ["approve", "reject"] {
        let params = json!({"id": id_of(&removal), "reason": "other"});
        let result = if action == "approve" {
            unit.proposals.approve(&shot(), Some(&params))
        } else {
            unit.proposals.reject(&shot(), Some(&params))
        };
        throws(
            result,
            &format!("{action} refused: only the owner decides a specialist's definition"),
        );
    }
    assert!(unit.exists("agents/ops.md"));
}

// it: leaves every specialist's definition, which carries permissions, to the owner
#[test]
fn leaves_every_specialists_definition_to_the_owner() {
    let unit = unit();
    unit.storage.set_specialists([
        ("alpha".to_string(), Vec::new()),
        ("generalist".to_string(), Vec::new()),
    ]);
    for file in ["agents/alpha.md", "agents/generalist.md"] {
        let proposed = unit
            .put(&exchange(), file, &specialist_file("Playbooks"))
            .expect("propose");
        let id = id_of(&proposed);
        for caller in [exchange(), shot()] {
            throws(
                unit.proposals.approve(&caller, Some(&json!({"id": id}))),
                "approve refused: only the owner decides a specialist's definition",
            );
            throws(
                unit.proposals
                    .reject(&caller, Some(&json!({"id": id, "reason": "other"}))),
                "reject refused: only the owner decides a specialist's definition",
            );
        }
        unit.approve(&id).expect("the owner approves");
        assert_eq!(unit.read(file), specialist_file("Playbooks"));
    }
}

// it: turns an ordinary agent into a specialist only through the owner
#[test]
fn refuses_the_chief_pane_turning_an_ordinary_agent_into_a_specialist() {
    let unit = unit();
    unit.put(&Caller::Owner, "agents/generalist.md", &beta_file())
        .expect("ordinary generalist");
    for file in ["agents/alpha.md", "agents/generalist.md"] {
        throws(
            unit.put(&exchange(), file, &specialist_file("Ops")),
            "only the owner replaces an agent file",
        );
        assert_ne!(unit.read(file), specialist_file("Ops"));
    }
    assert!(unit.logs.borrow().is_empty());
}

// it: refuses the chief pane replacing a specialist's definition the roster does not know yet
#[test]
fn refuses_the_chief_pane_replacing_a_definition_newer_than_the_roster() {
    let unit = unit();
    unit.put(&Caller::Owner, "agents/alpha.md", &specialist_file("Ops"))
        .expect("owner definition, no restart");
    throws(
        unit.put(&exchange(), "agents/alpha.md", &beta_file()),
        "only the owner replaces an agent file",
    );
    assert_eq!(unit.read("agents/alpha.md"), specialist_file("Ops"));
    assert!(unit.logs.borrow().is_empty());
}

const BRIEF: &str = "agent:alpha:brief";

fn schedule_params(id: &str, revision: &Value, changes: Value) -> Value {
    json!({"id":id, "revision":revision, "changes":changes})
}

#[test]
fn schedule_edit_adds_and_removes_the_first_description_in_both_yaml_styles() {
    // Before trigger descriptions, schedule mappings accepted precisely these four keys.
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct LegacySchedule {
        #[serde(rename = "id")]
        _id: String,
        #[serde(rename = "kind")]
        _kind: String,
        #[serde(rename = "cron")]
        _cron: String,
        #[serde(rename = "catchUp")]
        _catch_up: Option<String>,
    }
    let legacy_accepts = |file: &str| {
        let yaml = file.split("---").nth(1).unwrap();
        let doc: Value = serde_yaml_ng::from_str(yaml).unwrap();
        serde_json::from_value::<Vec<LegacySchedule>>(doc["triggers"].clone()).is_ok()
    };
    for (mapping, styled) in [
        (
            "  - { id: brief, kind: schedule, cron: '0 9 * * *' } # morning",
            "  - { id: brief, kind: schedule, cron: '0 9 * * *', description: \"Résumé, #1\" } # morning",
        ),
        (
            "  - id: brief\n    kind: schedule\n    cron: '0 9 * * *' # morning",
            "  - id: brief\n    kind: schedule\n    cron: '0 9 * * *' # morning\n    description: \"Résumé, #1\"",
        ),
    ] {
        let u = unit();
        let input = agent_file(
            &format!(
                "harness: {{ kind: claude }}\ntriggers:\n{mapping}\n  # separate job\n  - {{ id: evening, kind: schedule, cron: '0 17 * * *' }}"
            ),
            "Shared rôle\n---\nInstructions remain verbatim.",
        );
        let input = format!("\u{feff}{}", input.replace('\n', "\r\n"));
        let file = u.dir().join("agents/alpha.md");
        fs::write(&file, &input).unwrap();
        let opened = u.files.schedule_editor(BRIEF).unwrap();
        assert_eq!(
            opened["fields"],
            json!({"cron":"0 9 * * *","catchUp":"latest","description":null})
        );
        assert_eq!(opened["revision"], sha256_hex(&input));
        let patch = |revision: &Value, changes| {
            u.files.edit_schedule(
                &Caller::Owner,
                Some(&schedule_params(BRIEF, revision, changes)),
            )
        };
        let set = patch(&opened["revision"], json!({"description":"Résumé, #1"})).unwrap();
        let styled = input.replace(
            &mapping.replace('\n', "\r\n"),
            &styled.replace('\n', "\r\n"),
        );
        assert_eq!(u.read("agents/alpha.md"), styled);
        assert_eq!(
            set,
            json!({"status":"restarting","revision":sha256_hex(&styled),"restart":"restarting"})
        );
        assert!(!legacy_accepts(&styled));
        let readback = u.files.schedule_editor(BRIEF).unwrap();
        assert_eq!(readback["fields"]["description"], "Résumé, #1");
        assert_eq!(
            patch(
                &readback["revision"],
                json!({"description":"Résumé, #1","catchUp":"latest"})
            )
            .unwrap()["status"],
            "unchanged"
        );
        assert_eq!(u.restarts.get(), 1);
        // Downgrade: stripping the optional key must restore exactly the legacy input.
        patch(&readback["revision"], json!({"description":null})).unwrap();
        assert_eq!(fs::read(&file).unwrap(), input.as_bytes());
        assert!(legacy_accepts(&u.read("agents/alpha.md")));
        let changed = patch(
            &opened["revision"],
            json!({"cron":"0 11 * * *", "catchUp":"skip"}),
        )
        .unwrap();
        let reopened = u.files.schedule_editor(BRIEF).unwrap();
        assert_eq!(reopened["revision"], changed["revision"]);
        assert_eq!(
            reopened["fields"],
            json!({"cron":"0 11 * * *","catchUp":"skip","description":null})
        );
    }
}

#[test]
fn schedule_edit_refuses_stale_invalid_ambiguous_and_non_owner_writes() {
    use fleet::daemon::socket::CallError;
    let u = unit();
    let source = agent_file_default(
        "harness: {kind: claude}\ntriggers:\n  - {id: brief, kind: schedule, cron: '0 9 * * *'}",
    );
    let path = u.dir().join("agents/alpha.md");
    fs::write(&path, &source).unwrap();
    let edit = |caller: &Caller, rev: &Value, changes| {
        u.files
            .edit_schedule(caller, Some(&schedule_params(BRIEF, rev, changes)))
    };
    let rev = u.files.schedule_editor(BRIEF).unwrap()["revision"].clone();
    for caller in [
        exchange(),
        shot(),
        other(),
        Caller::Unknown {
            reason: "unclassified".into(),
        },
    ] {
        assert!(matches!(
            edit(&caller, &rev, json!({"catchUp":"skip"})),
            Err(CallError::Refused(_))
        ));
    }
    for changes in [
        json!({"cron":"bad"}),
        json!({"description":"a".repeat(201)}),
        json!({"description":"\\n\n"}),
        json!({"catchUp":"all"}),
        json!({"id":"new-id"}),
    ] {
        assert!(edit(&Caller::Owner, &rev, changes).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), source);
    }
    let updated = source.replace(
        "  - {id: brief",
        "  - {id: sibling, kind: schedule, cron: '0 13 * * *'}\n  - {id: brief",
    );
    fs::write(&path, &updated).unwrap();
    assert_eq!(
        edit(&Caller::Owner, &rev, json!({"catchUp":"skip"})),
        Err(CallError::ScheduleConflict)
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), updated);
    let ambiguous = source.replace("  - {id: brief", "  - &anchored {id: brief");
    fs::write(&path, &ambiguous).unwrap();
    let rev = u.files.schedule_editor(BRIEF).unwrap()["revision"].clone();
    assert_eq!(
        edit(&Caller::Owner, &rev, json!({"catchUp":"skip"})),
        Err(CallError::ScheduleLayout)
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), ambiguous);
    let poll = source.replace(
        "{id: brief, kind: schedule, cron: '0 9 * * *'}",
        "{id: brief, kind: poll, source: inbox, everyMs: 60000}",
    );
    fs::write(&path, &poll).unwrap();
    throws(
        edit(
            &Caller::Owner,
            &json!(sha256_hex(&poll)),
            json!({"description":"x"}),
        ),
        "schedule changed or is no longer configured",
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), poll);
    fs::write(&path, &source).unwrap();
    fs::write(u.dir().join("projects/p1.md"), "invalid unrelated file").unwrap();
    throws(
        edit(
            &Caller::Owner,
            &json!(sha256_hex(&source)),
            json!({"catchUp":"skip"}),
        ),
        "projects/p1.md",
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
    assert_eq!(u.restarts.get(), 0);
}

#[test]
fn schedule_edit_recap_keeps_comments_and_validates_weekday_times() {
    let u = unit();
    let original = u.read("fleet.toml")
        + "\n[slack]\nowner = 'U01ABC'\ntech_pr_channel = 'C123'\nrecap_at = [\n  '09:00', # first, local time\n  \"14:00\", # second\n] # weekdays\n";
    fs::write(u.dir().join("fleet.toml"), &original).unwrap();
    let patch = |times| {
        let opened = u.files.schedule_editor("recap:prs").unwrap();
        u.files.edit_schedule(
            &Caller::Owner,
            Some(&schedule_params(
                "recap:prs",
                &opened["revision"],
                json!({"times":times}),
            )),
        )
    };
    for times in [json!([]), json!(["01:00"]), json!(["09:00", "09:30"])] {
        assert!(patch(times).is_err());
        assert_eq!(u.read("fleet.toml"), original);
    }
    assert_eq!(
        patch(json!(["14:00", "09:00"])).unwrap()["status"],
        "unchanged"
    );
    patch(json!(["10:00", "15:00", "17:00"])).unwrap();
    let expected = original
        .replace("09:00", "10:00")
        .replace("\"14:00\"", "\"15:00\", \"17:00\"");
    assert_eq!(u.read("fleet.toml"), expected);
    patch(json!(["10:00"])).unwrap();
    assert_eq!(
        u.files.schedule_editor("recap:prs").unwrap()["fields"],
        json!({"times":["10:00"]})
    );
    assert_eq!(
        u.read("fleet.toml"),
        original
            .replace("'09:00',", "'10:00'")
            .replace("\"14:00\"", " ")
    );
    assert_eq!(u.restarts.get(), 2);
}

#[test]
fn schedule_edit_socket_rereads_saved_fields_while_restart_is_pending() {
    use fleet::peer::native::{Native, NativeError, ProcessInfo, ProcessTable};
    struct FixturePeer(Rc<Cell<i32>>);
    impl ProcessTable for FixturePeer {
        fn process_info(&self, pid: i32) -> Option<ProcessInfo> {
            Some(ProcessInfo {
                ppid: 1,
                pgid: pid,
                sid: pid,
                started_at_ms: 1.0,
            })
        }
        fn list_pids(&self) -> Result<Vec<i32>, NativeError> {
            Ok(Vec::new())
        }
    }
    impl Native for FixturePeer {
        fn peer_pid(&self, _: std::os::fd::RawFd) -> Result<i32, NativeError> {
            Ok(self.0.get())
        }
    }

    run(async {
        let body = agent_file_default(
            "harness: {kind: claude}\ntriggers:\n  - {id: brief, kind: schedule, cron: '0 0 31 2 *', catchUp: skip}",
        );
        let setup = Setup::with_fleet(write_fleet(FleetFixture {
            toml: None,
            agents: files(&[("alpha.md", &body)]),
            projects: None,
        }));
        let pid = Rc::new(Cell::new(std::process::id() as i32));
        let mut options = setup.options();
        options.native = Some({
            let pid = pid.clone();
            Rc::new(move || Ok(Rc::new(FixturePeer(pid.clone()))))
        });
        let daemon = start_daemon(options).await.unwrap();
        let socket = &daemon.socket_path;
        let show = json!({"method":"schedule-show","params":{"id":BRIEF}});
        let before = call(socket, show.clone()).await;
        let editor = &before["result"]["editor"];
        assert_eq!(editor["revision"], sha256_hex(&body));
        let edit = json!({"method":"schedule-edit","params":schedule_params(BRIEF,&editor["revision"], json!({"description":"Review PRs"}))});
        pid.set(1);
        assert_eq!(call(socket, edit.clone()).await["ok"], false);
        pid.set(std::process::id() as i32);
        let saved = call(socket, edit.clone()).await;
        assert_eq!(saved["result"]["status"], "restart-pending", "{saved}");
        let stale = call(socket, edit).await;
        assert_eq!(stale["errorCode"], "conflict");
        let after = call(socket, show).await;
        assert_eq!(after["result"]["task"]["description"], Value::Null);
        assert_eq!(
            after["result"]["editor"]["fields"]["description"],
            "Review PRs"
        );
        assert_eq!(
            after["result"]["editor"]["revision"],
            saved["result"]["revision"]
        );
        daemon.stop().await.unwrap();
    });
}

#[test]
fn owner_cli_edits_and_reopens_a_registered_mac_schedule() {
    use common::support::{capture, spawn_daemon};
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    run(async {
        let setup = Setup::new();
        let private_home = temp_dir();
        let records = private_home.path().join("observed routines");
        let name = "fleet-improvement";
        let folder = records.join(name);
        fs::create_dir_all(&folder).unwrap();
        let source = folder.join("routine.json");
        fs::write(&source,json!({"v":1,"source":"native","name":name,"label":"com.tonours.fleet-improvement","adopted":"2026-01-01T00:00:00Z","tz":"Europe/Paris","slots":[{"weekday":null,"hour":9,"minute":0}]}).to_string()).unwrap();
        let toml = setup.config_dir().join("fleet.toml");
        let initial = fs::read_to_string(&toml).unwrap();
        fs::write(
            toml,
            format!(
                "{initial}\n[sources]\nroutines = {:?}\n",
                records.to_str().unwrap()
            ),
        )
        .unwrap();
        let writer = private_home.path().join(".local/bin/fleet-improvement");
        fs::create_dir_all(writer.parent().unwrap()).unwrap();
        // A disposable producer. The daemon must use the fixed executable and the observed registry.
        fs::write(&writer,r#"#!/usr/bin/perl
use strict; use warnings; use JSON::PP; use Digest::SHA qw(sha256_hex);
my ($op,$name,$revision,$raw) = @ARGV;
if ($op eq 'capabilities') { print '{"routine_editor":1}'; exit 0 }
die unless $name eq 'fleet-improvement';
my $path = "$ENV{ETABLI_ROUTINES_DIR}/$name/routine.json";
open my $in,'<',$path or die; my $bytes = do {local $/; <$in>}; close $in;
my $m=decode_json($bytes);
if ($op eq 'edit') {
  if (sha256_hex($bytes) ne $revision) { print '{"status":"error","code":"conflict","message":"Manifest changed."}'; exit 1 }
  my $change=decode_json($raw); @{$m}{keys %$change}=values %$change;
  $bytes=encode_json($m); open my $out,'>',$path or die; print {$out} $bytes; close $out;
}
print encode_json({status=>'applied', revision=>sha256_hex($bytes), fields=>{slots=>$m->{slots},description=>$m->{description}//''}});
"#).unwrap();
        fs::set_permissions(&writer, fs::Permissions::from_mode(0o700)).unwrap();
        let mut daemon = spawn_daemon(
            &setup.config_dir(),
            &setup.data_dir(),
            &[("HOME", private_home.path().to_str().unwrap())],
        );
        daemon.ready().await.unwrap();
        let env = vec![
            ("HOME".into(), private_home.path().display().to_string()),
            ("FLEET_SOCKET".into(), setup.socket().display().to_string()),
            (
                "FLEET_DATA_DIR".into(),
                setup.data_dir().display().to_string(),
            ),
        ];
        let cli = |args: &[&str]| capture(Path::new(env!("CARGO_BIN_EXE_fleet")), args, &env);
        let id = "routine:fleet-improvement";
        let show = || {
            let reply = cli(&["schedule", "show", id]);
            assert_eq!(reply.status, Some(0), "{}", reply.stderr);
            serde_json::from_str::<Value>(&reply.stdout).unwrap()
        };
        let initial = show();
        assert_eq!(initial["editor"]["fields"]["description"], "", "{initial}");
        let rev = format!(
            "--revision={}",
            initial["editor"]["revision"].as_str().unwrap()
        );
        let args = [
            "schedule",
            "edit",
            id,
            &rev,
            r#"--changes={"slots":[{"weekday":1,"hour":10,"minute":15}],"description":"Back up reports"}"#,
        ];
        let saved = cli(&args);
        assert_eq!(saved.status, Some(0), "{}", saved.stderr);
        let after = show();
        assert_eq!(after["task"]["description"], "Back up reports");
        assert_eq!(after["editor"]["fields"]["slots"][0]["weekday"], 1);
        assert!(cli(&args).stderr.contains("conflict"));
        // The periodic board stops at 50. The next page and explicit detail still resolve this registration.
        for n in 0..50 {
            let extra = format!("a-{n:02}");
            let folder = records.join(&extra);
            fs::create_dir(&folder).unwrap();
            let m = json!({"v":1,"name":extra,"source":"native","label":format!("com.test.{extra}"),"tz":"UTC","adopted":"2026-01-01T00:00:00Z","slots":[{"hour":9,"minute":0}]});
            fs::write(folder.join("routine.json"), m.to_string()).unwrap();
        }
        let page = cli(&["schedule", "list", "a-49"]);
        assert_eq!(page.status, Some(0), "{}", page.stderr);
        assert_eq!(
            serde_json::from_str::<Value>(&page.stdout).unwrap()["tasks"][0]["id"],
            id
        );
        assert_eq!(show()["editor"]["fields"]["description"], "Back up reports");
        daemon.signal(libc::SIGTERM);
        daemon.exit().await;
    });
}
