mod common;
#[path = "common/platform.rs"]
mod platform;
#[path = "common/threads.rs"]
mod support;

use common::support::run;
use common::temp_dir;
use fleet::daemon::jobs::{Jobs, JobsOptions, create_jobs};
use fleet::daemon::panes::PaneStatus;
use fleet::daemon::tasks::{Done, spawn_eager};
use fleet::daemon::threads::{
    Placed, Setup, ThreadStartResult, thread_handoff, thread_handoff_with,
};
use fleet::peer::native::process_info;
use fleet::runtime::AgentStatus;
use fleet::storage::db::{
    NewWake, SessionOutcome, ThreadFields, ThreadKind, ThreadState, WakeRuleName,
};
use platform::wait_for;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::rc::Rc;
use support::{Env, StartCall, git, owner, params, project_with, repos, setup, setup_with};
use tempfile::TempDir;

const OUT: &str =
    r#"printf '%s %s %s %s' "$FLEET_THREAD" "$FLEET_REPO" "$HOME" "$FLEET_TEST_PANE" > setup.out"#;

fn attach(env: &Env) -> (Rc<Jobs>, TempDir) {
    attach_with(env, |_| {})
}

fn attach_with(env: &Env, observe: impl Fn(&str) + 'static) -> (Rc<Jobs>, TempDir) {
    let data = temp_dir();
    let jobs = create_jobs(JobsOptions {
        storage: Rc::clone(&env.storage),
        data_dir: data.path().to_path_buf(),
        log: {
            let log = Rc::clone(&env.log);
            Rc::new(move |line: &str| {
                log.borrow_mut().push(line.to_string());
                observe(line);
            })
        },
        on_fatal: Rc::new(|error| panic!("fatal: {}", error.message())),
        wake: {
            let threads = Rc::clone(&env.threads);
            Rc::new(move |thread: &str| threads.woken(thread))
        },
        process_info: Rc::new(process_info),
        max_ms: None,
    });
    env.threads.set_jobs(Rc::clone(&jobs));
    env.threads.set_setup_env(vec![
        (
            "PATH".to_string(),
            std::env::var("PATH").unwrap_or_default(),
        ),
        ("FLEET_TEST_PANE".to_string(), "1".to_string()),
    ]);
    (jobs, data)
}

fn repo_env(setup_command: Option<&str>) -> (Env, String, TempDir, Rc<Jobs>) {
    let repo = repos();
    let command = setup_command.map(str::to_string);
    let env = setup(vec![project_with(|spec| {
        spec.repos = vec![repo.clone.clone()];
        spec.setup = command.clone();
    })]);
    let (jobs, data) = attach(&env);
    (env, repo.clone, data, jobs)
}

async fn prompts(env: &Env, count: usize) -> Vec<String> {
    let stub = Rc::clone(&env.panes);
    wait_for(|| stub.prompts.borrow().len() >= count, 5000).await;
    stub.prompts
        .borrow()
        .iter()
        .map(|prompt| prompt.text.clone())
        .collect()
}

async fn started(env: &Env, value: &Value) -> ThreadStartResult {
    env.threads
        .start(&owner(), Some(value))
        .await
        .expect("start")
}

// it: starts the project's setup as a job of the thread only after the start handoff, with the pane env plus the thread and the repo
#[test]
fn starts_the_setup_job_after_the_start_handoff_with_the_thread_and_the_repo_in_its_env() {
    run(async {
        let (env, repo, _data, jobs) = repo_env(Some(OUT));
        let gate = Done::new();
        *env.panes.start_gate.borrow_mut() = Some(gate.clone());
        let result: Rc<RefCell<Option<ThreadStartResult>>> = Rc::default();
        let pending = {
            let env_threads = Rc::clone(&env.threads);
            let result = Rc::clone(&result);
            spawn_eager(async move {
                let began = env_threads
                    .start(&owner(), Some(&params(&[])))
                    .await
                    .expect("start");
                *result.borrow_mut() = Some(began);
            })
        };
        let storage = Rc::clone(&env.storage);
        wait_for(
            || {
                storage
                    .live_threads(None, 10)
                    .map(|live| live.total == 1)
                    .unwrap_or(false)
            },
            5000,
        )
        .await;
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let id = env.storage.live_threads(None, 10).expect("live").items[0]
            .id
            .clone();
        assert!(jobs.listed(&id).is_empty());
        assert!(env.panes.prompts.borrow().is_empty());
        gate.finish();
        pending.wait().await;
        let began = result.borrow().clone().expect("started");
        let out = Path::new(&began.dir).join("setup.out");
        wait_for(
            || fs::read_to_string(&out).is_ok_and(|text| !text.is_empty()),
            5000,
        )
        .await;
        assert_eq!(
            fs::read_to_string(&out).expect("out"),
            format!("{id} {repo} {} 1", std::env::var("HOME").expect("home"))
        );
        let texts = prompts(&env, 2).await;
        let quoted = format!(
            "'{}'",
            format!("cd '{}' && {OUT}", began.dir).replace('\'', "'\\''")
        );
        assert!(texts[0].contains(&format!(
            "The project's setup (`{OUT}`) runs as a fleet job (`jobs` in `fleet context`) and fleet wakes you when it ends: do not install dependencies or git hooks yourself, and wait for that wake before you run tests or commit. If it failed, its log says why: fix the cause, then run it again through your harness with `env FLEET_REPO='{repo}' sh -c {quoted}`."
        )));
        assert!(texts[1].contains("exited 0"), "{}", texts[1]);
    });
}

// it: starts the setup when a blocked start gets its handoff on a later sweep
#[test]
fn starts_the_setup_when_a_blocked_start_gets_its_handoff_on_a_later_sweep() {
    run(async {
        let (env, repo, _data, jobs) = repo_env(Some(OUT));
        env.panes.start_with.set("blocked");
        let began = started(&env, &params(&[])).await;
        assert!(jobs.listed(&began.thread).is_empty());
        env.panes
            .push_state(Ok(PaneStatus::Agent(AgentStatus::Idle)));
        env.threads.sweep().await.expect("sweep");
        let out = Path::new(&began.dir).join("setup.out");
        wait_for(
            || fs::read_to_string(&out).is_ok_and(|text| !text.is_empty()),
            5000,
        )
        .await;
        assert_eq!(
            fs::read_to_string(&out).expect("out"),
            format!(
                "{} {repo} {} 1",
                began.thread,
                std::env::var("HOME").expect("home")
            )
        );
        let texts = prompts(&env, 2).await;
        assert!(texts[0].contains("The project's setup ("), "{}", texts[0]);
        assert!(texts[1].contains("exited 0"), "{}", texts[1]);
    });
}

// it: starts the setup when a recovery sweep finds the start's handoff already working
#[test]
fn starts_the_setup_when_a_sweep_finds_the_handoff_already_working() {
    run(async {
        let (env, repo, _data, jobs) = repo_env(Some(OUT));
        env.panes.start_with.set("blocked");
        let began = started(&env, &params(&[])).await;
        assert!(jobs.listed(&began.thread).is_empty());
        env.panes
            .push_state(Ok(PaneStatus::Agent(AgentStatus::Working)));
        env.threads.sweep().await.expect("sweep");
        let out = Path::new(&began.dir).join("setup.out");
        wait_for(
            || fs::read_to_string(&out).is_ok_and(|text| !text.is_empty()),
            5000,
        )
        .await;
        assert_eq!(
            fs::read_to_string(&out).expect("out"),
            format!(
                "{} {repo} {} 1",
                began.thread,
                std::env::var("HOME").expect("home")
            )
        );
        let notice = env
            .storage
            .wake(&format!("{}:setup-notice", began.thread))
            .expect("wake")
            .expect("notice");
        assert!(
            notice.event.contains(&format!("`{OUT}`")),
            "{}",
            notice.event
        );
        assert!(notice.event.contains("wait for that wake"));
    });
}

// it: starts the setup on the handover of a thread that failed before its start handoff, and only once
#[test]
fn starts_the_setup_once_on_the_handover_of_a_thread_that_failed_before_its_handoff() {
    run(async {
        let (env, _repo, _data, jobs) = repo_env(Some(OUT));
        env.panes.start_with.set("blocked");
        let began = started(&env, &params(&[])).await;
        assert!(jobs.listed(&began.thread).is_empty());
        env.storage
            .set_thread_state(
                &began.thread,
                ThreadState::Failed,
                &ThreadFields {
                    session_id: None,
                    error: Some("cannot send the handoff: x".into()),
                },
            )
            .expect("fail");
        env.panes.start_with.set("started");
        let hand = |step: &str| json!({"id": began.thread, "step": step});
        env.threads
            .handover(&owner(), Some(&hand("Go on.")))
            .await
            .expect("handover");
        let out = Path::new(&began.dir).join("setup.out");
        wait_for(
            || fs::read_to_string(&out).is_ok_and(|text| !text.is_empty()),
            5000,
        )
        .await;
        assert!(jobs.set_up(&began.thread));
        fs::remove_file(&out).expect("remove");
        assert!(
            env.storage
                .wake(&format!("{}:setup-notice", began.thread))
                .expect("wake")
                .is_some()
        );
        wait_for(|| jobs.listed(&began.thread).is_empty(), 5000).await;
        env.threads
            .handover(&owner(), Some(&hand("Again.")))
            .await
            .expect("handover");
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert!(!out.exists());
    });
}

// it: gives a failing setup's exit code in the wake, 127 for a missing command
#[test]
fn gives_a_failing_setups_exit_code_in_the_wake_and_127_for_a_missing_command() {
    run(async {
        for (command, code) in [
            ("exit 3", "exited 3"),
            ("no-such-setup-command-xyz", "exited 127"),
        ] {
            let (env, _repo, _data, _jobs) = repo_env(Some(command));
            started(&env, &params(&[])).await;
            let texts = prompts(&env, 2).await;
            assert!(texts[1].contains(code), "{}", texts[1]);
        }
    });
}

// it: starts no job for a discussion, a folder thread or a project without setup
#[test]
fn starts_no_setup_job_for_a_discussion_a_folder_thread_or_a_project_without_setup() {
    run(async {
        let (env, _repo, _data, jobs) = repo_env(Some(OUT));
        let discussion = started(&env, &params(&[("discussion", json!(true))])).await;
        let (plain, _plain_repo, _plain_data, plain_jobs) = repo_env(None);
        let thread = started(&plain, &params(&[])).await;
        let folder_env = setup(vec![project_with(|spec| spec.setup = Some(OUT.into()))]);
        let (folder_jobs, _folder_data) = attach(&folder_env);
        let folder = started(&folder_env, &params(&[])).await;
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert!(jobs.listed(&discussion.thread).is_empty());
        assert!(plain_jobs.listed(&thread.thread).is_empty());
        assert!(folder_jobs.listed(&folder.thread).is_empty());
        for (dir, env) in [
            (&discussion.dir, &env),
            (&thread.dir, &plain),
            (&folder.dir, &folder_env),
        ] {
            assert!(!Path::new(dir).join("setup.out").exists());
            assert_eq!(env.panes.prompts.borrow().len(), 1);
        }
        assert!(
            !env.panes.prompts.borrow()[0]
                .text
                .contains("The project's setup")
        );
    });
}

// it: logs a setup that cannot start and records a job-done wake saying so
#[test]
fn logs_a_setup_that_cannot_start_and_records_a_job_done_wake_saying_so() {
    run(async {
        let (env, _repo, _data, jobs) = repo_env(Some(OUT));
        jobs.stop().await;
        let began = started(&env, &params(&[])).await;
        let id = began.thread;
        assert!(
            env.log()
                .iter()
                .any(|line| line.starts_with(&format!("thread {id}: setup cannot start: ")))
        );
        let wakes = env.storage.pending_wakes(&id).expect("wakes");
        assert_eq!(wakes.len(), 1);
        assert_eq!(wakes[0].key, format!("{id}:setup"));
        assert_eq!(wakes[0].rule, WakeRuleName::JobDone);
        assert!(wakes[0].event.contains("setup cannot start"));
    });
}

// it: carries the thread id on the start and wake-restart requests and says the setup in the start handoff only
#[test]
fn carries_the_thread_id_on_the_start_and_wake_restart_requests_and_says_the_setup_in_the_start_handoff_only()
 {
    run(async {
        let (env, _repo, _data, _jobs) = repo_env(Some("true"));
        let began = started(&env, &params(&[])).await;
        let id = began.thread.clone();
        let texts = prompts(&env, 2).await;
        assert!(texts[0].contains("The project's setup (`true`)"));
        assert!(texts[0].contains("`$FLEET_THREAD` is this thread's id: suffix with it a test database or any resource two threads must not share."));
        env.end_session("s1", SessionOutcome::Gone);
        env.storage
            .record_wakes(
                &id,
                &[NewWake {
                    head: None,
                    key: format!("{id}:review-commented:r1"),
                    rule: WakeRuleName::ReviewCommented,
                    event: "review r1".into(),
                    cause: None,
                    question_id: None,
                    session_id: None,
                }],
            )
            .expect("wake");
        env.threads.woken(&id);
        let stub = Rc::clone(&env.panes);
        wait_for(|| stub.starts.borrow().len() == 2, 5000).await;
        let texts = prompts(&env, 3).await;
        assert!(!texts[2].contains("The project's setup"), "{}", texts[2]);
        assert!(texts[2].contains("`$FLEET_THREAD` is this thread's id"));
        let calls: Vec<Option<String>> = env
            .panes
            .starts
            .borrow()
            .iter()
            .map(|call: &StartCall| call.thread.clone())
            .collect();
        assert_eq!(calls, [Some(id.clone()), Some(id)]);
    });
}

fn placed(branch: Option<&str>, kind: ThreadKind) -> Placed {
    Placed {
        id: "t0123456789".into(),
        project: "p1".into(),
        slug: "fix-login".into(),
        dir: "/p/threads/t0123456789".into(),
        branch: branch.map(str::to_string),
        base: branch.map(|_| "origin/main".to_string()),
        task: "Fix.".into(),
        kind,
        parent: None,
        harness: None,
        step: None,
        plan: false,
        relay: None,
        order: None,
        line: Vec::new(),
        alone: false,
        done_when: None,
    }
}

// it: tells a repo thread its id for per-thread resources, and a folder thread or a discussion not; the setup line only when given
#[test]
fn tells_a_repo_thread_its_id_for_per_thread_resources_and_a_folder_thread_or_a_discussion_not() {
    let line = "`$FLEET_THREAD` is this thread's id: suffix with it a test database or any resource two threads must not share.";
    let handoff = |thread: &Placed| thread_handoff(thread, "i", &json!({}), &json!({}), "");
    assert!(handoff(&placed(Some("b"), ThreadKind::Thread)).contains(line));
    assert!(!handoff(&placed(None, ThreadKind::Thread)).contains(line));
    assert!(!handoff(&placed(None, ThreadKind::Discussion)).contains(line));
    let with = thread_handoff_with(
        &placed(Some("b"), ThreadKind::Thread),
        "i",
        &json!({}),
        &json!({}),
        0,
        "",
        Some(Setup {
            command: "npm ci",
            repo: "/r",
            dir: "/p/threads/t0123456789",
        }),
    );
    assert!(with.contains("The project's setup (`npm ci`) runs as a fleet job"));
    assert!(with.contains("run it again through your harness with `env FLEET_REPO='/r' sh -c 'cd '\\''/p/threads/t0123456789'\\'' && npm ci'`."));
    assert!(!handoff(&placed(Some("b"), ThreadKind::Thread)).contains("The project's setup"));
}

#[test]
fn copies_private_env_files_then_preserves_overrides_and_links() {
    run(async {
        let repo = repos();
        fs::write(format!("{}/.git/info/exclude", repo.clone), ".env*\n").unwrap();
        let source = Path::new(&repo.clone).join(".env");
        fs::write(&source, "FIXTURE=template\n").unwrap();
        std::os::unix::fs::symlink(&source, Path::new(&repo.clone).join(".env.local")).unwrap();
        let env = setup(vec![project_with(|spec| {
            spec.repos = vec![repo.clone.clone()];
            spec.worktree.env_files = vec![".env.local".into(), ".env".into()];
        })]);
        let first = started(&env, &params(&[("slug", json!("first"))])).await;
        let second = started(&env, &params(&[("slug", json!("second"))])).await;
        let a = Path::new(&first.dir).join(".env");
        let b = Path::new(&second.dir).join(".env");
        assert_eq!(
            fs::metadata(&a).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(fs::read(&a).unwrap(), fs::read(&source).unwrap());
        assert!(!Path::new(&first.dir).join(".env.local").exists());
        fs::write(&a, "FIXTURE=override\n").unwrap();
        assert_eq!(fs::read(&b).unwrap(), fs::read(&source).unwrap());
        for start in [&first, &second] {
            fs::write(format!("{}.handoff.md", start.dir), "Finished.").unwrap();
        }
        let resolve = |id: &str| Some(json!({"id":id}));
        let kept = env
            .threads
            .resolve(resolve(&first.thread).as_ref())
            .await
            .unwrap();
        assert_eq!(
            kept.kept.as_deref(),
            Some("worktree kept: local environment file: .env")
        );
        assert_eq!(fs::read_to_string(&a).unwrap(), "FIXTURE=override\n");
        let removed = env
            .threads
            .resolve(resolve(&second.thread).as_ref())
            .await
            .unwrap();
        assert_eq!(removed.kept, None);
        assert!(!b.exists());
    });
}

#[test]
fn sleep_requires_quiescence_and_rebuilds_only_the_purged_worktree_on_wake() {
    run(async {
        for blocked_by in [
            "job",
            "other-job",
            "pane",
            "old-pane",
            "close-error",
            "nothing",
        ] {
            let repo = repos();
            fs::write(
                format!("{}/.git/info/exclude", repo.clone),
                "node_modules/\n/target/\n/.cache\n!/packages/exception/node_modules/\n/packages/exception/node_modules/*\n!/packages/exception/node_modules/keep.txt\n",
            )
            .unwrap();
            let gh = common::gh::fake_gh();
            let head = git(&repo.clone, &["rev-parse", "HEAD"]);
            let env = setup_with(
                vec![project_with(|spec| {
                    spec.repos = vec![repo.clone.clone()];
                    spec.setup = Some("mkdir -p node_modules/pkg packages/app/node_modules/pkg; printf x >> setup.out".into());
                    spec.worktree.sleep_caches = vec![
                        "node_modules".into(),
                        "packages/*/node_modules".into(),
                        "target".into(),
                        ".cache".into(),
                    ];
                })],
                |deps| {
                    deps.gh = Some(gh.binary.to_string_lossy().into_owned());
                    deps.sleep_after_ms = Some(0);
                },
            );
            let (jobs, data) = attach(&env);
            let began = started(&env, &params(&[])).await;
            gh.set(&json!({"prs":[{
                "number":7, "url":"https://example.test/pull/7", "headRefName":began.branch,
                "state":"OPEN", "headRefOid":head, "isCrossRepository":false,
                "reviewDecision":null, "statusCheckRollup":null,
            }]}));
            let id = &began.thread;
            let root = Path::new(&began.dir);
            prompts(&env, 2).await;
            let local = root.join("node_modules/pkg/local");
            fs::write(&local, "generated").unwrap();
            let nested = root.join("packages/app/node_modules/pkg");
            let exception = root.join("packages/exception/node_modules");
            fs::create_dir_all(&exception).unwrap();
            fs::write(exception.join("keep.txt"), "local").unwrap();
            let shared = temp_dir();
            fs::write(shared.path().join("value"), "keep").unwrap();
            std::os::unix::fs::symlink(shared.path(), root.join(".cache")).unwrap();
            fs::create_dir(root.join("target")).unwrap();
            fs::write(root.join("target/source"), "tracked").unwrap();
            git(&began.dir, &["add", "-f", "target/source"]);
            if matches!(blocked_by, "job" | "other-job") {
                let job_thread = if blocked_by == "job" {
                    id
                } else {
                    "another-thread"
                };
                jobs.start(
                    job_thread,
                    vec!["/bin/sleep".into(), "30".into()],
                    root,
                    Vec::new(),
                )
                .unwrap();
            }
            if blocked_by == "pane" {
                env.panes.cleanup_proven.set(false);
            }
            if blocked_by == "old-pane" {
                env.session("prior-pane", id, "login");
                env.end_session("prior-pane", SessionOutcome::Ended);
                env.panes
                    .cleanup_survivors
                    .borrow_mut()
                    .insert("prior-pane".into());
            }
            if blocked_by == "close-error" {
                *env.panes.end_error.borrow_mut() = Some("cannot close pane".into());
            }
            env.threads.sweep().await.unwrap();
            env.threads.pr_sweep().await.unwrap();
            assert_eq!(
                env.thread(id).state,
                ThreadState::Sleeping,
                "{blocked_by}: {:?}",
                env.log()
            );
            assert_eq!(local.exists(), blocked_by != "nothing", "{blocked_by}");
            assert_eq!(nested.exists(), blocked_by != "nothing", "{blocked_by}");
            assert_eq!(
                fs::read_to_string(root.join("target/source")).unwrap(),
                "tracked"
            );
            assert_eq!(
                fs::read_to_string(shared.path().join("value")).unwrap(),
                "keep"
            );
            assert_eq!(
                fs::read_to_string(exception.join("keep.txt")).unwrap(),
                "local"
            );
            if blocked_by == "nothing" {
                let marker = data.path().join(format!("jobs/{id}.cache-purged"));
                assert!(marker.is_file());
                env.storage
                    .record_wakes(
                        id,
                        &[NewWake {
                            head: None,
                            key: format!("{id}:fixture-wake"),
                            rule: WakeRuleName::ReviewCommented,
                            event: "Review arrived.".into(),
                            cause: None,
                            question_id: None,
                            session_id: None,
                        }],
                    )
                    .unwrap();
                env.threads.woken(id);
                let messages = prompts(&env, 4).await;
                assert!(
                    messages
                        .iter()
                        .any(|text| text.contains("Fleet removed regenerable caches"))
                );
                assert_eq!(fs::read_to_string(root.join("setup.out")).unwrap(), "xx");
                assert!(nested.is_dir());
                assert!(!marker.exists());
            }
            jobs.stop().await;
        }
    });
}

#[test]
fn wakes_with_a_warning_when_purged_caches_have_no_setup_to_rebuild_them() {
    run(async {
        let repo = repos();
        let env = setup(vec![project_with(|spec| {
            spec.repos = vec![repo.clone.clone()];
        })]);
        let (jobs, data) = attach(&env);
        let began = started(&env, &params(&[])).await;
        let id = &began.thread;
        let before = prompts(&env, 1).await.len();
        env.storage
            .set_thread_state(id, ThreadState::Sleeping, &ThreadFields::default())
            .unwrap();
        let marker = data.path().join(format!("jobs/{id}.cache-purged"));
        fs::create_dir_all(marker.parent().unwrap()).unwrap();
        fs::write(&marker, "").unwrap();
        env.storage
            .record_wakes(
                id,
                &[NewWake {
                    head: None,
                    key: format!("{id}:fixture-wake"),
                    rule: WakeRuleName::ReviewCommented,
                    event: "Review arrived.".into(),
                    cause: None,
                    question_id: None,
                    session_id: None,
                }],
            )
            .unwrap();
        env.threads.woken(id);
        let messages = prompts(&env, before + 1).await;
        assert!(
            messages[before..]
                .iter()
                .any(|text| text.contains("no longer has a setup to rebuild them")),
            "{messages:?}"
        );
        assert!(!marker.exists());
        jobs.stop().await;
    });
}

#[test]
fn reruns_cache_setup_on_a_later_wake_after_a_restart_interrupted_it() {
    run(async {
        let repo = repos();
        let env = setup(vec![project_with(|spec| {
            spec.repos = vec![repo.clone.clone()];
            spec.setup = Some("printf x >> setup.out".into());
        })]);
        let (jobs, data) = attach(&env);
        let began = started(&env, &params(&[])).await;
        let id = &began.thread;
        let out = Path::new(&began.dir).join("setup.out");
        wait_for(
            || fs::read_to_string(&out).is_ok_and(|text| text == "x"),
            5000,
        )
        .await;
        let before = prompts(&env, 2).await.len();
        env.storage
            .set_thread_state(id, ThreadState::Working, &ThreadFields::default())
            .unwrap();
        let session = env
            .storage
            .thread_sessions(id)
            .unwrap()
            .into_iter()
            .find(|session| session.ended_at.is_none())
            .map(|session| session.id);
        let marker = data.path().join(format!("jobs/{id}.cache-purged"));
        fs::create_dir_all(marker.parent().unwrap()).unwrap();
        fs::write(&marker, "").unwrap();
        env.storage
            .record_wakes(
                id,
                &[NewWake {
                    head: None,
                    key: format!("{id}:fixture-wake"),
                    rule: WakeRuleName::ReviewCommented,
                    event: "Review arrived.".into(),
                    cause: None,
                    question_id: None,
                    session_id: session,
                }],
            )
            .unwrap();
        env.threads.woken(id);
        let messages = prompts(&env, before + 1).await;
        assert!(
            messages[before..]
                .iter()
                .any(|text| text.contains("Fleet runs the project setup now")),
            "{messages:?}"
        );
        wait_for(
            || fs::read_to_string(&out).is_ok_and(|text| text == "xx"),
            5000,
        )
        .await;
        wait_for(|| !marker.exists(), 5000).await;
        jobs.stop().await;
    });
}

#[test]
fn final_cleanup_keeps_an_env_copy_edited_during_git_checks() {
    run(async {
        let repo = repos();
        fs::write(format!("{}/.git/info/exclude", repo.clone), ".env\n").unwrap();
        fs::write(format!("{}/.env", repo.clone), "FIXTURE=template\n").unwrap();
        let controls = temp_dir();
        let wrapper = controls.path().join("git");
        let called = controls.path().join("seen");
        fs::write(
            &wrapper,
            format!(
                r#"#!/bin/sh
case " $* " in
    *" status --porcelain "*)
        if [ -f '{called}' ]; then
            printf 'FIXTURE=override\n' > "$2/.env"
        else
            touch '{called}'
        fi
        ;;
esac
exec /usr/bin/git "$@"
"#,
                called = called.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).unwrap();
        let env = setup_with(
            vec![project_with(|spec| {
                spec.repos = vec![repo.clone.clone()];
                spec.worktree.env_files = vec![".env".into()];
            })],
            |options| options.git = wrapper.to_string_lossy().into_owned(),
        );
        let began = started(&env, &params(&[])).await;
        fs::write(format!("{}.handoff.md", began.dir), "Finished.").unwrap();
        let resolved = env
            .threads
            .resolve(Some(&json!({"id":began.thread})))
            .await
            .unwrap();
        assert_eq!(
            resolved.kept.as_deref(),
            Some("worktree kept: worktree changed during cleanup")
        );
        assert_eq!(
            fs::read_to_string(format!("{}/.env", began.dir)).unwrap(),
            "FIXTURE=override\n"
        );
    });
}

#[cfg(target_os = "macos")]
#[test]
fn yarn_sharing_uses_the_setup_result_and_stops_while_the_job_is_ending() {
    run(async {
        for mode in ["share", "stop", "failure", "busy"] {
            let repo = repos();
            let staging = temp_dir();
            let cache = staging.path().join("v6");
            let source = cache.join("npm-fixture-1.0.0-integrity/node_modules/fixture");
            fs::create_dir_all(&source).unwrap();
            let manifest = r#"{"name":"fixture","version":"1.0.0"}"#;
            fs::write(source.join("package.json"), manifest).unwrap();
            fs::write(source.join("stock.js"), [0; 8192]).unwrap();
            let command = format!(
                "mkdir -p node_modules/fixture; printf '%s' '{manifest}' > node_modules/fixture/package.json; \
                dd if=/dev/zero of=node_modules/fixture/stock.js bs=8192 count=1 2>/dev/null;                 while [ ! -f release-setup ]; do sleep 0.01; done{}",
                if mode == "failure" { "; exit 2" } else { "" }
            );
            let env = setup(vec![project_with(|spec| {
                spec.repos = vec![repo.clone.clone()];
                spec.setup = Some(command.clone());
                spec.worktree.yarn_classic_cache = Some(cache.to_string_lossy().into_owned());
            })]);
            let observing = Rc::new(RefCell::new(std::rc::Weak::<Jobs>::new()));
            let stopped = Rc::new(RefCell::new(None));
            let context = Rc::new(RefCell::new(None::<(String, String)>));
            let (jobs, _data) = {
                let observing = Rc::clone(&observing);
                let stopped = Rc::clone(&stopped);
                let context = Rc::clone(&context);
                let storage = Rc::clone(&env.storage);
                attach_with(&env, move |line| {
                    let Some(id) = line.strip_prefix("job ").and_then(|line| {
                        line.strip_suffix(": inspecting Yarn cache for APFS sharing")
                    }) else {
                        return;
                    };
                    let jobs = observing.borrow().upgrade().unwrap();
                    let (thread, cwd) = context.borrow().clone().unwrap();
                    assert!(
                        storage
                            .wake(&format!("{thread}:job:{id}"))
                            .unwrap()
                            .is_none()
                    );
                    let refused = jobs
                        .start(
                            &thread,
                            vec!["/usr/bin/true".into()],
                            Path::new(&cwd),
                            Vec::new(),
                        )
                        .unwrap_err();
                    assert!(
                        refused
                            .message()
                            .contains("dependency setup is still finishing")
                    );
                    if mode == "stop" {
                        let id = id.to_string();
                        let stopped = Rc::clone(&stopped);
                        spawn_eager(async move {
                            let start = std::time::Instant::now();
                            let result = jobs.stop_job(&owner(), &id).await.unwrap();
                            *stopped.borrow_mut() = Some((result, start.elapsed()));
                        });
                    }
                })
            };
            *observing.borrow_mut() = Rc::downgrade(&jobs);
            let begun = started(&env, &params(&[])).await;
            *context.borrow_mut() = Some((begun.thread.clone(), begun.dir.clone()));
            if mode == "busy" {
                jobs.start(
                    "another-job-owner",
                    vec!["/bin/sleep".into(), "30".into()],
                    Path::new(&begun.dir),
                    Vec::new(),
                )
                .unwrap();
            }
            let supports_clone = if mode == "share" {
                use std::ffi::CString;
                let into = Path::new(&begun.dir).join(".clone-probe");
                let into_name = CString::new(into.as_os_str().as_encoded_bytes()).unwrap();
                let from = source.join("stock.js");
                let from_name = CString::new(from.as_os_str().as_encoded_bytes()).unwrap();
                if unsafe { libc::clonefile(from_name.as_ptr(), into_name.as_ptr(), 0) } == 0 {
                    fs::remove_file(into).unwrap();
                    true
                } else {
                    let error = std::io::Error::last_os_error();
                    assert!(
                        matches!(error.raw_os_error(), Some(libc::ENOTSUP | libc::EXDEV)),
                        "{error}"
                    );
                    false
                }
            } else {
                false
            };
            fs::write(Path::new(&begun.dir).join("release-setup"), "").unwrap();
            let messages = prompts(&env, 2).await;
            let completed = if mode == "failure" {
                "exited 2"
            } else {
                "exited 0"
            };
            assert!(messages.iter().any(|text| text.contains(completed)));
            assert_eq!(
                env.log()
                    .iter()
                    .any(|line| line.contains("shared 1 Yarn files")),
                supports_clone
            );
            assert_eq!(
                env.log()
                    .iter()
                    .any(|line| line.contains("inspecting Yarn cache")),
                matches!(mode, "share" | "stop")
            );
            if mode == "stop" {
                wait_for(|| stopped.borrow().is_some(), 5000).await;
                let (result, elapsed) = stopped.borrow_mut().take().unwrap();
                assert_eq!(result["stopped"], true);
                assert!(elapsed < std::time::Duration::from_secs(15));
            }
            assert_eq!(
                fs::read(format!("{}/node_modules/fixture/stock.js", begun.dir)).unwrap(),
                vec![0; 8192]
            );
            jobs.stop().await;
        }
    });
}
