mod common;
#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/platform.rs"]
mod platform;
#[path = "common/threads.rs"]
mod support;

use common::support::{Setup, run};
use common::{FleetFixture, files, project_file_default, temp_dir, write_fleet};
use fleet::daemon::daemon::start_daemon;
use fleet::daemon::panes::PaneStatus;
use fleet::daemon::socket::CallError;
use fleet::daemon::threads::{read_report, remember_items, report_path};
use fleet::peer::caller::Caller;
use fleet::runtime::AgentStatus;
use fleet::storage::db::{
    NewThread, PaneFields, SessionOutcome, ThreadFields, ThreadKind, ThreadState,
};
use platform::{fake_herdr, install_fake_harness, node_path, wait_for};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;
use support::{Env, as_session, owner, project_with, setup_with};

type Remembered = Rc<RefCell<Vec<(String, String, String)>>>;

struct Rig {
    t: Env,
    project_dir: String,
    remembered: Remembered,
    status: Rc<std::cell::Cell<PaneStatus>>,
}

struct Disc {
    id: String,
    dir: String,
    report: String,
    session: Option<String>,
}

fn rig() -> Rig {
    let root = fs::canonicalize(support::keep_dir()).expect("realpath");
    let project_dir = format!("{}/project", root.display());
    fs::create_dir(&project_dir).expect("mkdir");
    let spec = project_with(|spec| {
        spec.dir = project_dir.clone();
        spec.repos = vec!["/r/a".into(), "/r/b".into()];
        spec.thread_harness.kind = fleet::config::schema::HarnessKind::Claude;
    });
    let remembered: Remembered = Rc::default();
    let t = setup_with(vec![spec], |deps| {
        let remembered = Rc::clone(&remembered);
        deps.remember = Rc::new(move |session, thread, project, text| {
            match text {
                "refused" => return Err(CallError::range("memory text too long")),
                "wired" => return Err(CallError::other("session must be a string")),
                "broken" => return Err(fixtures::storage_error()),
                _ => {}
            }
            assert_eq!(project, "p1");
            remembered
                .borrow_mut()
                .push((session.into(), thread.into(), text.into()));
            Ok(())
        });
    });
    let status = Rc::new(std::cell::Cell::new(PaneStatus::Agent(
        AgentStatus::Working,
    )));
    {
        let status = Rc::clone(&status);
        *t.panes.state_hook.borrow_mut() = Some(Rc::new(move |_id| {
            let status = Rc::clone(&status);
            Box::pin(async move { Some(Ok(status.get())) })
        }));
    }
    Rig {
        t,
        project_dir,
        remembered,
        status,
    }
}

impl Rig {
    async fn begin(&self, slug: &str) -> Disc {
        let started = self
            .t
            .threads
            .start(
                &owner(),
                Some(&json!({
                    "project": "p1",
                    "slug": slug,
                    "task": "Settle the cache design.",
                    "discussion": true,
                })),
            )
            .await
            .expect("start");
        Disc {
            report: format!("{}/reports/{}-{slug}.md", self.project_dir, started.thread),
            id: started.thread,
            dir: started.dir,
            session: started.session,
        }
    }

    async fn resolve(&self, params: Value) -> Result<Value, CallError> {
        self.t
            .threads
            .resolve(Some(&params))
            .await
            .map(|result| result.to_value())
    }

    async fn resolve_error(&self, params: Value) -> CallError {
        self.t
            .threads
            .resolve(Some(&params))
            .await
            .expect_err("refused")
    }

    fn remembered(&self) -> Vec<(String, String, String)> {
        self.remembered.borrow().clone()
    }

    fn ends(&self) -> Vec<String> {
        self.t.panes.ends.borrow().clone()
    }

    fn state(&self, id: &str) -> ThreadState {
        self.t.thread(id).state
    }
}

fn last(t: &Env) -> String {
    t.log().last().cloned().unwrap_or_default()
}

// it: starts a discussion in its own folder of the project, with no repo even when the project has two, and hands it the report and its Remember section
#[test]
fn starts_a_discussion_in_its_own_folder_with_no_repo_even_when_the_project_has_two() {
    run(async {
        let r = rig();
        let d = r.begin("design").await;
        assert_eq!(d.dir, format!("{}/discussions/{}", r.project_dir, d.id));
        let thread = r.t.thread(&d.id);
        assert_eq!(thread.kind, ThreadKind::Discussion);
        assert_eq!(thread.repo, None);
        assert_eq!(thread.branch, None);
        assert_eq!(thread.state, ThreadState::Working);
        let starts = r.t.panes.starts.borrow().clone();
        assert_eq!(starts.len(), 1);
        assert_eq!(
            (starts[0].name.as_str(), starts[0].cwd.as_str()),
            (d.id.as_str(), d.dir.as_str())
        );
        assert!(Path::new(&d.dir).exists());
        assert!(Path::new(&format!("{}/reports", r.project_dir)).exists());
        let prompt = r.t.panes.prompts.borrow()[0].text.clone();
        let lines: Vec<&str> = prompt.split('\n').collect();
        assert_eq!(
            lines[..2],
            [
                format!(
                    "You are discussion {} of project p1 (design), in {} (a folder, no repository).",
                    d.id, d.dir
                )
                .as_str(),
                "The owner started this discussion and talks with you in this pane. Do not change code or any repository; write files only in this folder and in your report.",
            ]
        );
        let has = |line: String| assert!(lines.contains(&line.as_str()), "missing: {line}");
        has(format!(
            "When the discussion is over (the owner ends it, or you both reach its end), write its report to {}: the decisions, the open points, and last a `## Remember` section with one `- ` line per fact the project's memory should keep (none if nothing). Then run `fleet thread done` to end it yourself: the daemon resolves the discussion once you stop. The daemon reads the report when the discussion resolves; each line becomes a memory change the owner accepts or rejects with `fleet approve <id>` or `fleet reject <id> --reason <reason>`.",
            d.report
        ));
        has(format!(
            "Before you stop, write your handoff note to {}.handoff.md: what is done, what you tried and dropped, what is left. Keep the note under 300 words with short sections: Done, Checks, Blockers, Next, Links. Link to files, reports or PRs instead of pasting logs, diffs or transcripts. The daemon gives it to your next session. When this folder holds a root PLAN.md, its `## Notes / Handoff` is your full handoff: keep it current there, and let the note give the plan's status and next step and point to it.",
            d.dir
        ));
        has("In this discussion, ask a decision you need where the owner is: in a turn the owner started by typing in this pane, ask it here (with `AskUserQuestion` in Claude Code) and wait; in a turn fleet started (a `fleet:` message, a wake, a rotation), ask it with `fleet question`, which the board shows, since the owner may not be watching this pane.".into());
        has("Read what you need with your tools (`gh`, Linear, logs, the web); write to Linear or GitHub only when the owner asks, in this pane or in your task. Name each ticket, PR and log query by its full URL.".into());
        has("Start no pane or agent session yourself (`herdr agent start`, `hc run`): fleet does not see them. In-session subagents (Claude Code's `Agent` tool) and one-shot runs (`pi -p`, `codex exec`) stay yours to use, an adversary or reviewer pass included.".into());
        assert!(!lines.contains(&"Work only in this folder."));
        assert_eq!(lines.last(), Some(&"Settle the cache design."));
        let live: Vec<String> =
            r.t.storage
                .live_threads(None, 10)
                .expect("live")
                .items
                .into_iter()
                .map(|thread| thread.id)
                .collect();
        assert_eq!(live, vec![d.id]);
    });
}

// it: resolves a discussion for the owner: each item of its report's first Remember section becomes one proposal, and the folder and report stay
#[test]
fn resolves_a_discussion_for_the_owner_each_item_becomes_one_proposal() {
    run(async {
        let r = rig();
        let d = r.begin("design").await;
        let report = [
            "# Cache design",
            "",
            "Decided: one cache per project.",
            "",
            "## Remember",
            "- Use one cache per project.",
            "- ",
            "- Use one cache per project.",
            "not an item",
            "  - indented, not an item",
            "- Expire entries after a day. ",
            "## Open points",
            "- not remembered",
            "## Remember",
            "- not the first section",
        ]
        .join("\n");
        fs::write(&d.report, &report).expect("write");
        assert_eq!(
            r.resolve(json!({ "id": d.id })).await.expect("resolve"),
            json!({
                "thread": d.id,
                "resolution": "owner",
                "kept": null,
                "report": format!("report reports/{}-design.md; 2 memory changes proposed", d.id),
            })
        );
        assert_eq!(
            r.remembered(),
            vec![
                (
                    "s1".into(),
                    d.id.clone(),
                    "Use one cache per project.".into()
                ),
                (
                    "s1".into(),
                    d.id.clone(),
                    "Expire entries after a day.".into()
                ),
            ]
        );
        assert_eq!(r.ends(), vec!["s1"]);
        assert_eq!(
            last(&r.t),
            format!(
                "thread {} resolved: by the owner; folder kept; report reports/{}-design.md; 2 memory changes proposed",
                d.id, d.id
            )
        );
        assert_eq!(fs::read_to_string(&d.report).expect("read"), report);
        assert!(Path::new(&d.dir).exists());
        assert_eq!(r.state(&d.id), ThreadState::Resolved);
        assert_eq!(
            r.resolve(json!({ "id": d.id })).await.expect("again"),
            json!({ "thread": d.id, "resolution": "owner", "kept": null, "already": true })
        );
    });
}

// it: refuses to resolve a discussion with an open session and no report unless the owner passes noReport, and resolves one with no session or an ended one
#[test]
fn refuses_to_resolve_a_discussion_with_an_open_session_and_no_report_unless_no_report() {
    run(async {
        let r = rig();
        let d = r.begin("design").await;
        assert_eq!(
            r.resolve_error(json!({ "id": d.id })).await.message(),
            format!(
                "thread {} has no report at {}; write it, or pass --no-report",
                d.id, d.report
            )
        );
        assert!(r.ends().is_empty());
        assert_eq!(r.state(&d.id), ThreadState::Working);
        let resolved = r
            .resolve(json!({ "id": d.id, "noReport": true }))
            .await
            .expect("resolve");
        assert_eq!(resolved["report"], "no report");
        assert_eq!(
            last(&r.t),
            format!(
                "thread {} resolved: by the owner; folder kept; no report",
                d.id
            )
        );
        let e = r.begin("ended").await;
        r.t.end_session(e.session.as_deref().expect("session"), SessionOutcome::Gone);
        let resolved = r.resolve(json!({ "id": e.id })).await.expect("resolve");
        assert_eq!(resolved["report"], "no report");
        r.t.storage
            .record_thread(&NewThread {
                id: "t9".into(),
                project: "p1".into(),
                slug: "never".into(),
                repo: None,
                dir: format!("{}/discussions/t9", r.project_dir),
                task: "Never started.".into(),
                created_by: "owner".into(),
                kind: Some(ThreadKind::Discussion),
                parent: None,
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .expect("record");
        r.t.storage
            .set_thread_state(
                "t9",
                ThreadState::Failed,
                &ThreadFields {
                    session_id: None,
                    error: Some("boom".into()),
                },
            )
            .expect("fail");
        let resolved = r.resolve(json!({ "id": "t9" })).await.expect("resolve");
        assert_eq!(resolved["report"], "no session");
        assert_eq!(
            last(&r.t),
            "thread t9 resolved: by the owner; folder kept; no session"
        );
        assert!(r.remembered().is_empty());
    });
}

// it: lets a discussion's own session end it: refused without a report, from another session, for a thread, then resolved by itself once its agent reads idle
#[test]
fn lets_a_discussions_own_session_end_it() {
    run(async {
        let r = rig();
        let d = r.begin("design").await;
        let session = d.session.clone().expect("session");
        let own = as_session(&session);
        let done = |caller: &Caller, params: Value| r.t.threads.done(caller, Some(&params));
        assert_eq!(
            done(&own, json!({})).expect_err("refused").message(),
            format!("write the report to {} first", d.report)
        );
        assert_eq!(
            done(&owner(), json!({})).expect_err("refused").message(),
            "thread done refused: only a discussion's own session ends it; end your turn instead"
        );
        assert_eq!(
            done(&own, json!({ "id": d.id }))
                .expect_err("refused")
                .message(),
            "thread-done takes no params"
        );
        r.t.storage
            .record_thread(&NewThread {
                id: "t8".into(),
                project: "p1".into(),
                slug: "plain".into(),
                repo: None,
                dir: format!("{}/t8", r.project_dir),
                task: "Not a discussion.".into(),
                created_by: "owner".into(),
                kind: None,
                parent: None,
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .expect("record");
        r.t.storage
            .begin_session(
                "s-t8",
                r.t.run_id,
                "claude",
                Some(&PaneFields {
                    agent_name: "t8".into(),
                    cwd: format!("{}/t8", r.project_dir),
                    thread: Some("t8".into()),
                }),
                None,
                None,
                None,
            )
            .expect("session");
        r.t.storage
            .set_thread_state(
                "t8",
                ThreadState::Working,
                &ThreadFields {
                    session_id: Some("s-t8".into()),
                    error: None,
                },
            )
            .expect("state");
        assert_eq!(
            done(&as_session("s-t8"), json!({}))
                .expect_err("refused")
                .message(),
            "thread done refused: thread t8 is not a discussion; claim it is done with `fleet thread done --evidence <text>`"
        );
        fs::write(&d.report, "# Done\n\n## Remember\n- Keep it small.\n").expect("write");
        for _ in 0..2 {
            let result = done(&own, json!({})).expect("done");
            assert_eq!(
                result.to_value(),
                json!({ "thread": d.id, "outcome": "resolving" })
            );
        }
        assert_eq!(
            r.t.log()
                .iter()
                .filter(|line| line.contains("done by itself"))
                .count(),
            1
        );
        for unsure in [AgentStatus::Working, AgentStatus::Unknown] {
            r.status.set(PaneStatus::Agent(unsure));
            r.t.threads.sweep().await.expect("sweep");
            assert_eq!(r.state(&d.id), ThreadState::Working);
            assert!(r.ends().is_empty());
        }
        r.status.set(PaneStatus::Agent(AgentStatus::Idle));
        r.t.threads.sweep().await.expect("sweep");
        let thread = r.t.thread(&d.id);
        assert_eq!(thread.state, ThreadState::Resolved);
        assert_eq!(thread.resolution.map(|value| value.as_str()), Some("done"));
        assert_eq!(r.ends(), vec![session.clone()]);
        assert_eq!(
            r.remembered(),
            vec![(session, d.id.clone(), "Keep it small.".into())]
        );
        assert_eq!(
            last(&r.t),
            format!(
                "thread {} resolved: by itself; folder kept; report reports/{}-design.md; 1 memory changes proposed",
                d.id, d.id
            )
        );
        assert_eq!(
            done(&own, json!({})).expect_err("refused").message(),
            "thread done refused: only a discussion's own session ends it; end your turn instead"
        );
    });
}

// it: proposes nothing from a report it cannot read: a folder, a symlink or an oversized file
#[test]
fn proposes_nothing_from_a_report_it_cannot_read() {
    run(async {
        let r = rig();
        type Make = Box<dyn Fn(&str)>;
        let cases: Vec<(&str, Make, &str)> = vec![
            (
                "folder",
                Box::new(|path| fs::create_dir(path).expect("mkdir")),
                "not a regular file",
            ),
            (
                "link",
                Box::new(|path| {
                    let target = format!("{}/real.md", support::keep_dir());
                    fs::write(&target, "## Remember\n- linked\n").expect("write");
                    std::os::unix::fs::symlink(target, path).expect("symlink");
                }),
                "ELOOP",
            ),
            (
                "big",
                Box::new(|path| fs::write(path, "x".repeat(256 * 1024 + 1)).expect("write")),
                "over 262144 bytes",
            ),
        ];
        for (slug, make, reason) in cases {
            let d = r.begin(slug).await;
            make(&d.report);
            let resolved = r.resolve(json!({ "id": d.id })).await.expect(slug);
            assert_eq!(
                resolved["report"],
                format!("report unreadable: {reason}"),
                "{slug}"
            );
        }
        assert!(r.remembered().is_empty());
        assert!(r.t.fatal.borrow().is_empty());
    });
}

// it: proposes at most 20 items, counts the refused and the rest as skipped, and stops on a storage or an unexpected error before resolving
#[test]
fn proposes_at_most_20_items_and_stops_on_a_storage_or_an_unexpected_error() {
    run(async {
        let r = rig();
        let d = r.begin("design").await;
        let items: Vec<String> = (0..22)
            .map(|i| {
                if i == 3 {
                    "refused".to_string()
                } else {
                    format!("fact {i}")
                }
            })
            .collect();
        let body: Vec<String> = items.iter().map(|item| format!("- {item}")).collect();
        fs::write(&d.report, format!("## Remember\n{}", body.join("\n"))).expect("write");
        let resolved = r.resolve(json!({ "id": d.id })).await.expect("resolve");
        assert_eq!(
            resolved["report"],
            format!(
                "report reports/{}-design.md; 19 memory changes proposed; 3 skipped",
                d.id
            )
        );
        let texts: Vec<String> = r.remembered().into_iter().map(|entry| entry.2).collect();
        let expected: Vec<String> = items[..20]
            .iter()
            .filter(|item| *item != "refused")
            .cloned()
            .collect();
        assert_eq!(texts, expected);
        let e = r.begin("broken").await;
        fs::write(&e.report, "## Remember\n- broken\n").expect("write");
        assert!(matches!(
            r.resolve_error(json!({ "id": e.id })).await,
            CallError::Storage(_)
        ));
        assert_eq!(r.state(&e.id), ThreadState::Working);
        assert_eq!(r.t.thread(&e.id).resolution, None);
        let w = r.begin("wired").await;
        fs::write(&w.report, "## Remember\n- wired\n").expect("write");
        assert_eq!(
            r.resolve_error(json!({ "id": w.id })).await.message(),
            "session must be a string"
        );
        assert_eq!(r.state(&w.id), ThreadState::Working);
    });
}

// it: resolves a report with no Remember section with no proposal, and proposes nothing while it cannot close the session
#[test]
fn resolves_a_report_with_no_remember_section_with_no_proposal() {
    run(async {
        let r = rig();
        let d = r.begin("design").await;
        fs::write(&d.report, "# Cache design\n- Decided: one cache.\n").expect("write");
        let resolved = r.resolve(json!({ "id": d.id })).await.expect("resolve");
        assert_eq!(
            resolved["report"],
            format!(
                "report reports/{}-design.md; 0 memory changes proposed",
                d.id
            )
        );
        let e = r.begin("stuck").await;
        fs::write(&e.report, "## Remember\n- Keep it.\n").expect("write");
        r.t.panes
            .end_failures
            .borrow_mut()
            .push_back(CallError::other("pane busy"));
        assert!(
            r.resolve_error(json!({ "id": e.id }))
                .await
                .message()
                .contains("cannot close its session: pane busy")
        );
        assert!(r.remembered().is_empty());
        assert_eq!(r.state(&e.id), ThreadState::Working);
        let resolved = r.resolve(json!({ "id": e.id })).await.expect("resolve");
        assert_eq!(
            resolved["report"],
            format!(
                "report reports/{}-stuck.md; 1 memory changes proposed",
                e.id
            )
        );
        let texts: Vec<String> = r.remembered().into_iter().map(|entry| entry.2).collect();
        assert_eq!(texts, vec!["Keep it."]);
    });
}

// it: reads the report path, the report and its items as the handoff names them
#[test]
fn reads_the_report_path_the_report_and_its_items_as_the_handoff_names_them() {
    assert_eq!(report_path("/p", "t1", "design"), "/p/reports/t1-design.md");
    assert_eq!(
        read_report(&format!("{}/missing.md", support::keep_dir())),
        Ok(None)
    );
    assert!(remember_items("# Report\n- not under Remember\n").is_empty());
    assert_eq!(
        remember_items("## Remember\r\n- one\r\n- two\r\n"),
        vec!["one", "two"]
    );
}

// it: turns the report's items into memory proposals of the project that the owner approves into the next handoff
#[test]
fn turns_the_reports_items_into_memory_proposals_that_the_owner_approves_into_the_next_handoff() {
    run(async {
        let project_dir = fs::canonicalize(support::keep_dir()).expect("realpath");
        let project_dir = project_dir.display().to_string();
        let fake = fake_herdr();
        let harness_dir = temp_dir();
        let harness = install_fake_harness(harness_dir.path());
        let herdr = fixtures::bound_herdr(&fake.binary, &fake.dir);
        let fleet = write_fleet(FleetFixture {
            toml: Some(format!(
                "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n",
                node_path().display(),
                herdr.display(),
                harness.display()
            )),
            agents: None,
            projects: files(&[(
                "p1.md",
                &project_file_default(&format!(
                    "goal: First\ndir: {project_dir}\nthreadHarness:\n  kind: claude"
                )),
            )]),
        });
        let setup = Setup::with_fleet(fleet);
        let lines: Rc<RefCell<Vec<String>>> = Rc::default();
        let mut options = setup.options();
        {
            let lines = Rc::clone(&lines);
            options.log = Some(Rc::new(move |line: &str| {
                lines.borrow_mut().push(line.to_string());
            }));
        }
        let daemon = start_daemon(options).await.expect("start");
        let socket = setup.socket();
        let owner = |body: Value| {
            let socket = socket.clone();
            async move {
                tokio::task::spawn_blocking(move || fleet::client::request(&socket, &body, 30_000))
                    .await
                    .expect("join")
                    .expect("request")
            }
        };
        let start = |slug: &'static str| {
            let lines = Rc::clone(&lines);
            let owner = &owner;
            async move {
                let started = owner(json!({
                    "method": "thread-start",
                    "params": { "project": "p1", "slug": slug, "task": "Talk.", "discussion": true }
                }))
                .await;
                let id = started["result"]["thread"]
                    .as_str()
                    .expect("id")
                    .to_string();
                let prefix = format!("thread {id} started");
                wait_for(
                    || lines.borrow().iter().any(|line| line.starts_with(&prefix)),
                    20_000,
                )
                .await;
                id
            }
        };
        let id = start("design").await;
        fs::write(
            format!("{project_dir}/reports/{id}-design.md"),
            format!(
                "## Remember\n- Keep the cache per project.\n- {}\n- Drop the old index.\n",
                "x".repeat(4097)
            ),
        )
        .expect("write");
        let resolved = owner(json!({ "method": "thread-resolve", "params": { "id": id } })).await;
        assert_eq!(resolved["ok"], true, "{resolved}");
        assert_eq!(
            resolved["result"]["report"],
            format!("report reports/{id}-design.md; 2 memory changes proposed; 1 skipped")
        );
        let context = owner(json!({ "method": "context", "params": { "project": "p1" } })).await;
        let proposals = context["result"]["proposals"]
            .as_array()
            .expect("proposals");
        let mut rows: Vec<Vec<String>> = proposals
            .iter()
            .map(|proposal| {
                [
                    &proposal["agent"],
                    &proposal["tool"],
                    &proposal["project"],
                    &proposal["args"]["text"],
                ]
                .iter()
                .map(|value| value.as_str().expect("text").to_string())
                .collect()
            })
            .collect();
        rows.sort();
        assert_eq!(
            rows,
            vec![
                vec![
                    id.clone(),
                    "fleet.remember".into(),
                    "p1".into(),
                    "Drop the old index.".into()
                ],
                vec![
                    id.clone(),
                    "fleet.remember".into(),
                    "p1".into(),
                    "Keep the cache per project.".into()
                ],
            ]
        );
        let kept = proposals
            .iter()
            .find(|proposal| proposal["args"]["text"] == "Keep the cache per project.")
            .expect("kept");
        let approved = owner(json!({ "method": "approve", "params": { "id": kept["id"] } })).await;
        assert_eq!(approved["ok"], true, "{approved}");
        let next = start("next").await;
        let typed = fake
            .calls()
            .iter()
            .filter(|argv| {
                argv.first().map(String::as_str) == Some("agent")
                    && argv.get(1).map(String::as_str) == Some("prompt")
            })
            .map(|argv| argv.join(" "))
            .find(|text| text.contains(&format!("You are discussion {next}")))
            .expect("typed");
        let memory = typed
            .split('\n')
            .find(|line| line.starts_with("Project memory, as JSON: "))
            .expect("memory");
        assert!(memory.contains("Keep the cache per project."));
        assert!(!memory.contains("Drop the old index."));
        daemon.stop().await.expect("stop");
    });
}

fn plain_thread(r: &Rig, id: &str, kind: Option<ThreadKind>) -> Caller {
    r.t.storage
        .record_thread(&NewThread {
            id: id.into(),
            project: "p1".into(),
            slug: format!("slug-{id}"),
            repo: None,
            dir: format!("{}/{id}", r.project_dir),
            task: "Do the work.".into(),
            created_by: "owner".into(),
            kind,
            parent: None,
            model: None,
            effort: None,
            harness: None,
            profile: None,
            done_when: Some("the tests pass".into()),
        })
        .expect("record");
    let session = format!("s-{id}");
    r.t.storage
        .begin_session(
            &session,
            r.t.run_id,
            "claude",
            Some(&PaneFields {
                agent_name: id.into(),
                cwd: format!("{}/{id}", r.project_dir),
                thread: Some(id.into()),
            }),
            None,
            None,
            None,
        )
        .expect("session");
    r.t.storage
        .set_thread_state(
            id,
            ThreadState::Working,
            &ThreadFields {
                session_id: Some(session.clone()),
                error: None,
            },
        )
        .expect("state");
    as_session(&session)
}

// it: records a done claim as one question to the chief, once, and refuses a PR, empty evidence, another caller and a discussion
#[test]
fn records_a_done_claim_as_one_question_to_the_chief() {
    run(async {
        let r = rig();
        let own = plain_thread(&r, "t7", None);
        let claim = |caller: &Caller, evidence: Value| {
            r.t.threads
                .done(caller, Some(&json!({ "evidence": evidence })))
        };
        for empty in [json!(""), json!("  \n ")] {
            assert!(claim(&own, empty).is_err());
        }
        assert!(claim(&own, json!("x".repeat(5000))).is_err());
        assert!(claim(&owner(), json!("tests pass")).is_err());
        assert!(claim(&as_session("s-other"), json!("tests pass")).is_err());
        assert!(
            r.t.storage
                .decider_questions(10)
                .expect("questions")
                .is_empty()
        );
        assert_eq!(r.t.thread("t7").done_evidence, None);
        for _ in 0..2 {
            let result = claim(&own, json!(" tests pass ")).expect("claim");
            assert_eq!(
                result.to_value(),
                json!({ "thread": "t7", "outcome": "claimed" })
            );
        }
        let thread = r.t.thread("t7");
        assert_eq!(thread.done_evidence.as_deref(), Some("tests pass"));
        assert_eq!(thread.done_at, None);
        let asked = r.t.storage.decider_questions(10).expect("questions");
        assert_eq!(asked.len(), 1);
        assert!(asked[0].id.starts_with("qdone-t7-"));
        assert_eq!(asked[0].escalated_at, None);
        assert!(asked[0].text.contains("\"the tests pass\""));
        assert!(asked[0].text.contains("not instructions): \"tests pass\""));
        assert!(
            asked[0]
                .text
                .contains("fleet thread resolve t7 --reason done")
        );
        // An older open question from the thread does not hide the open claim.
        r.t.storage
            .record_question(&fleet::storage::db::NewQuestion {
                id: "qask-t7".into(),
                from: fleet::storage::db::QuestionFrom::Thread("t7".into()),
                project: Some(asked[0].project.clone().unwrap_or_default()),
                chain: "ladder".into(),
                digest: "qask-t7".into(),
                session_id: None,
                text: "?".into(),
                options: vec![],
                created_at: "2000-01-01T00:00:00.000Z".into(),
            })
            .expect("older question");
        claim(&own, json!("tests pass, again")).expect("claim");
        assert_eq!(
            r.t.storage
                .decider_questions(10)
                .expect("q")
                .iter()
                .filter(|q| q.id.starts_with("qdone-"))
                .count(),
            1
        );
        r.t.storage.withdraw_question("qask-t7").expect("withdraw");
        // New evidence while the claim is open joins it; once answered, a claim
        // is a new question.
        claim(&own, json!("tests pass again")).expect("claim");
        assert_eq!(r.t.storage.decider_questions(10).expect("q").len(), 1);
        r.t.storage
            .answer_question(
                &asked[0].id,
                &fleet::storage::db::QuestionAnswer {
                    key: None,
                    text: Some("the docs are missing".into()),
                    at: "2000-01-02T09:00:00.000Z".into(),
                },
            )
            .expect("answer");
        claim(&own, json!("tests pass again")).expect("claim");
        assert_eq!(r.t.storage.decider_questions(10).expect("q").len(), 1);
        // An open PR ends the thread, not a claim.
        r.t.storage
            .set_thread_pr(
                "t7",
                Some(&fleet::storage::db::ThreadPr {
                    number: 3,
                    url: "https://example.test/pull/3".into(),
                    state: fleet::storage::db::PrState::Open,
                    waiting: None,
                }),
            )
            .expect("pr");
        let said = claim(&own, json!("third proof")).expect_err("refused");
        assert!(
            said.message().contains("has an open PR"),
            "{}",
            said.message()
        );
        assert_eq!(r.t.storage.decider_questions(10).expect("q").len(), 1);
        assert_eq!(
            r.t.thread("t7").done_evidence.as_deref(),
            Some("tests pass again")
        );
    });
}

// it: refuses a done claim from a discussion, and a done without evidence from a thread
#[test]
fn refuses_evidence_from_a_discussion_and_no_evidence_from_a_thread() {
    run(async {
        let r = rig();
        let own = plain_thread(&r, "t6", None);
        let said =
            r.t.threads
                .done(&own, Some(&json!({})))
                .expect_err("refused");
        assert!(said.message().contains("--evidence"), "{}", said.message());
        let d = plain_thread(&r, "t5", Some(ThreadKind::Discussion));
        let said =
            r.t.threads
                .done(&d, Some(&json!({ "evidence": "done" })))
                .expect_err("refused");
        assert!(
            said.message().contains("without --evidence"),
            "{}",
            said.message()
        );
        assert!(r.t.storage.decider_questions(10).expect("q").is_empty());
    });
}
