mod common;
#[path = "common/platform.rs"]
mod platform;
#[path = "common/scripted.rs"]
mod scripted;
#[path = "common/threads.rs"]
mod support;

use common::support::run;
use common::temp_dir;
use fleet::daemon::jobs::{Jobs, JobsOptions, MAX_JOB_MS, create_jobs};
use fleet::daemon::socket::CallError;
use fleet::peer::native::{ProcessInfo, kill, process_info};
use fleet::storage::db::{
    NewThread, NewWake, PaneFields, SessionOutcome, ThreadFields, ThreadState, WakeRecord,
    WakeRuleName,
};
use platform::wait_for;
use scripted::{Scripted, scripted};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command};
use std::rc::Rc;
use std::time::Duration;
use support::{Env, project_with};
use tempfile::TempDir;

struct J {
    env: Env,
    panes: Rc<Scripted>,
    jobs: Rc<Jobs>,
    woken: Rc<RefCell<Vec<String>>>,
    dir: String,
    data: TempDir,
    _root: TempDir,
}

fn setup(max_ms: Option<u64>) -> J {
    setup_with(max_ms, Rc::new(process_info))
}

fn setup_with(max_ms: Option<u64>, info: Rc<dyn Fn(i32) -> Option<ProcessInfo>>) -> J {
    let root = temp_dir();
    let dir = fs::canonicalize(root.path())
        .expect("realpath")
        .join("t1")
        .to_string_lossy()
        .into_owned();
    fs::create_dir_all(&dir).expect("mkdir");
    let (env, panes) = scripted(vec![project_with(|_| {})], true, |_| {});
    env.storage
        .record_thread(&NewThread {
            id: "t1".into(),
            project: "p1".into(),
            slug: "login".into(),
            repo: None,
            dir: dir.clone(),
            task: "task".into(),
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
    let data = temp_dir();
    let woken: Rc<RefCell<Vec<String>>> = Rc::default();
    let jobs = create_jobs(JobsOptions {
        storage: Rc::clone(&env.storage),
        data_dir: data.path().to_path_buf(),
        log: {
            let log = Rc::clone(&env.log);
            Rc::new(move |line: &str| log.borrow_mut().push(line.to_string()))
        },
        on_fatal: Rc::new(|error| panic!("fatal: {}", error.message())),
        wake: {
            let woken = Rc::clone(&woken);
            Rc::new(move |thread: &str| woken.borrow_mut().push(thread.to_string()))
        },
        process_info: info,
        max_ms,
    });
    env.threads.set_jobs(Rc::clone(&jobs));
    let j = J {
        env,
        panes,
        jobs,
        woken,
        dir,
        data,
        _root: root,
    };
    j.begin("s1");
    j.state(ThreadState::Working, Some("s1"));
    j
}

impl J {
    fn begin(&self, id: &str) {
        self.env
            .storage
            .begin_session(
                id,
                self.env.run_id,
                "claude",
                Some(&PaneFields {
                    agent_name: "t1".into(),
                    cwd: self.dir.clone(),
                    thread: Some("t1".into()),
                }),
                None,
                None,
                None,
            )
            .expect("session");
    }

    fn state(&self, state: ThreadState, session: Option<&str>) {
        self.env
            .storage
            .set_thread_state(
                "t1",
                state,
                &ThreadFields {
                    session_id: session.map(str::to_string),
                    error: None,
                },
            )
            .expect("state");
    }

    fn params(&self, command: &[&str], cwd: &str) -> Value {
        json!({
            "thread": "t1",
            "command": command,
            "cwd": cwd,
            "env": { "PATH": "/usr/bin:/bin", "A": "1" },
        })
    }

    fn start(&self, command: &[&str]) -> Value {
        self.jobs
            .run(Some(&self.params(command, &self.dir)))
            .expect("run")
    }

    fn pending(&self) -> Vec<WakeRecord> {
        self.env.storage.pending_wakes("t1").expect("pending")
    }

    async fn done(&self) -> WakeRecord {
        wait_for(|| !self.pending().is_empty(), 10_000).await;
        self.pending().remove(0)
    }

    fn refused(&self, params: &Value) -> String {
        match self.jobs.run(Some(params)) {
            Err(CallError::Refused(message)) => message,
            other => panic!("expected a refusal: {other:?}"),
        }
    }
}

fn gone(pid: i32) -> bool {
    kill(pid, 0).is_err()
}

fn pid_of(path: &str) -> i32 {
    fs::read_to_string(path)
        .expect("pid file")
        .trim()
        .parse()
        .expect("pid")
}

// it: starts a daemon child with the exact env and cwd, logs to the 0700 jobs folder and wakes with the exit code and the log tail
#[test]
fn a_job_exit_records_a_job_done_wake_with_the_exit_code_and_the_log_tail() {
    run(async {
        let j = setup(None);
        let script = "pwd; env; i=1; while [ $i -le 12 ]; do echo line$i; i=$((i+1)); done; echo oops >&2; exit 3";
        let started = j.start(&["sh", "-c", script]);
        let id = started["job"].as_str().expect("job").to_string();
        let log = started["log"].as_str().expect("log").to_string();
        assert_eq!(log, format!("{}/jobs/{id}.log", j.data.path().display()));
        let wake = j.done().await;
        assert_eq!(wake.rule, WakeRuleName::JobDone);
        assert_eq!(wake.key, format!("t1:job:{id}"));
        assert_eq!(wake.session_id.as_deref(), Some("s1"));
        let (head, rest) = wake.event.split_once('\n').expect("tail");
        assert_eq!(
            head,
            format!("job {id} (`sh -c {script}`) exited 3 after 0 min; log {log}")
        );
        let lines: Vec<&str> = rest.lines().collect();
        assert_eq!(lines.len(), 10);
        assert_eq!(lines[0], "line4");
        assert_eq!(lines[9], "oops");
        assert_eq!(*j.woken.borrow(), vec!["t1".to_string()]);
        let text = fs::read_to_string(&log).expect("log");
        assert!(text.starts_with(&format!("{}\n", j.dir)));
        assert!(text.contains("A=1\n"));
        assert!(!text.contains("HOME="));
        let mode = fs::metadata(j.data.path().join("jobs"))
            .expect("jobs")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
    });
}

#[test]
fn a_job_that_ends_while_its_thread_is_starting_still_wakes_it() {
    run(async {
        let j = setup(None);
        let started = j.start(&["sh", "-c", "sleep 1"]);
        let id = started["job"].as_str().expect("job").to_string();
        j.state(ThreadState::Starting, Some("s1"));
        let wake = j.done().await;
        assert_eq!(wake.key, format!("t1:job:{id}"));
        assert_eq!(wake.session_id.as_deref(), Some("s1"));
    });
}

#[test]
fn a_job_that_ends_after_its_thread_failed_keeps_its_wake_for_the_relaunch() {
    run(async {
        let j = setup(None);
        let started = j.start(&["sh", "-c", "sleep 1"]);
        let id = started["job"].as_str().expect("job").to_string();
        j.state(ThreadState::Failed, Some("s1"));
        let wake = j.done().await;
        assert_eq!(wake.key, format!("t1:job:{id}"));
    });
}

// it: cuts each log line to 160 characters
#[test]
fn a_job_wake_cuts_each_log_line_to_160_characters() {
    run(async {
        let j = setup(None);
        j.start(&["sh", "-c", "printf '%0300d\\n' 0"]);
        let wake = j.done().await;
        let line = wake.event.lines().nth(1).expect("line");
        assert_eq!(line.len(), 160);
    });
}

// it: refuses a thread not running, an empty command and a cwd outside the folder
#[test]
fn run_is_refused_for_the_wrong_state_an_empty_command_and_a_cwd_outside_the_folder() {
    run(async {
        let j = setup(None);
        let ok = j.params(&["true"], &j.dir);
        assert_eq!(
            j.refused(&j.params(&[], &j.dir)),
            "run refused: the command is empty"
        );
        assert_eq!(
            j.refused(&j.params(&[""], &j.dir)),
            "run refused: the command is empty"
        );
        let outside = format!("{}/..", j.dir);
        assert_eq!(
            j.refused(&j.params(&["true"], &outside)),
            format!(
                "run refused: {outside} is outside thread t1's folder {}",
                j.dir
            )
        );
        let elsewhere = temp_dir();
        let link = format!("{}/link", j.dir);
        symlink(elsewhere.path(), &link).expect("symlink");
        assert!(
            j.refused(&j.params(&["true"], &link))
                .contains("is outside thread t1's folder")
        );
        j.state(ThreadState::Resolved, Some("s1"));
        assert_eq!(j.refused(&ok), "run refused: thread t1 is resolved");
        assert!(j.pending().is_empty());
    });
}

#[test]
fn run_is_refused_while_the_fleet_is_paused_and_works_again_after_the_resume() {
    run(async {
        let j = setup(None);
        let ok = j.params(&["true"], &j.dir);
        j.env.storage.set_paused(true).expect("pause");
        let error = j.jobs.run(Some(&ok)).expect_err("run while paused");
        assert_eq!(error.to_string(), "the fleet is paused");
        assert!(j.pending().is_empty());
        j.env.storage.set_paused(false).expect("resume");
        j.jobs.run(Some(&ok)).expect("run after resume");
    });
}

// it: kills a background grandchild when the leader exits
#[test]
fn a_background_grandchild_is_killed_when_the_leader_exits() {
    run(async {
        let j = setup(None);
        let pidfile = format!("{}/pid", j.dir);
        j.start(&["sh", "-c", &format!("sleep 60 & echo $! > {pidfile}")]);
        j.done().await;
        let pid = pid_of(&pidfile);
        wait_for(|| gone(pid), 5000).await;
    });
}

// it: kills the group of a job that runs past the limit and says so
#[test]
fn a_job_past_the_limit_has_its_group_killed_and_the_line_says_so() {
    run(async {
        let j = setup(Some(1000));
        let pidfile = format!("{}/pid", j.dir);
        let started = j.start(&["sh", "-c", &format!("sleep 60 & echo $! > {pidfile}; wait")]);
        let id = started["job"].as_str().expect("job");
        let wake = j.done().await;
        assert!(
            wake.event.starts_with(&format!(
                "job {id} (`sh -c sleep 60 & echo $! > {pidfile}; wait`) killed after 1 s; log "
            )),
            "{}",
            wake.event
        );
        assert!(gone(pid_of(&pidfile)));
        assert_eq!(MAX_JOB_MS, 3 * 60 * 60 * 1000);
    });
}

// it: kills the jobs of a thread without a wake and waits for them
#[test]
fn killing_a_threads_jobs_ends_their_group_and_records_no_wake() {
    run(async {
        let j = setup(None);
        let pidfile = format!("{}/pid", j.dir);
        j.start(&["sh", "-c", &format!("sleep 60 & echo $! > {pidfile}; wait")]);
        wait_for(|| fs::metadata(&pidfile).is_ok_and(|m| m.len() > 0), 5000).await;
        let pid = pid_of(&pidfile);
        j.jobs.kill_thread("t1").await;
        assert!(gone(pid));
        assert!(j.pending().is_empty());
        assert!(j.woken.borrow().is_empty());
    });
}

// it: a daemon stop during a resolve keeps the resolve's cut, with no wake
#[test]
fn a_stop_during_a_resolve_records_no_wake() {
    run(async {
        let j = setup(None);
        j.start(&["sleep", "60"]);
        tokio::join!(j.jobs.kill_thread("t1"), j.jobs.stop());
        assert!(j.pending().is_empty());
        assert!(j.woken.borrow().is_empty());
    });
}

// it: resolving the thread kills its jobs before it ends, with no wake
#[test]
fn resolving_a_thread_kills_its_jobs() {
    run(async {
        let j = setup(None);
        let pidfile = format!("{}/pid", j.dir);
        j.start(&["sh", "-c", &format!("sleep 60 & echo $! > {pidfile}; wait")]);
        wait_for(|| fs::metadata(&pidfile).is_ok_and(|m| m.len() > 0), 5000).await;
        let pid = pid_of(&pidfile);
        j.env
            .threads
            .resolve(Some(&json!({ "id": "t1" })))
            .await
            .expect("resolve");
        assert!(gone(pid));
        assert!(j.pending().is_empty());
    });
}

// it: lists a thread's running jobs for fleet context
#[test]
fn lists_the_running_jobs_of_a_thread() {
    run(async {
        let j = setup(None);
        assert!(j.jobs.listed("t1").is_empty());
        let started = j.start(&["sleep", "60"]);
        let listed = j.jobs.listed("t1");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["job"], started["job"]);
        assert_eq!(listed[0]["command"], json!("sleep 60"));
        assert_eq!(listed[0]["log"], started["log"]);
        assert!(listed[0]["startedAt"].is_string());
        assert!(j.jobs.listed("t2").is_empty());
        j.jobs.stop().await;
        assert!(j.jobs.listed("t1").is_empty());
    });
}

fn shell(script: &str) -> String {
    let out = std::process::Command::new("sh")
        .args(["-c", script])
        .output()
        .expect("sh");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

// it: knows a process orphaned inside a running job's group as that job, until the job ends
#[test]
fn knows_an_orphan_in_a_running_jobs_group_as_that_job() {
    run(async {
        let j = setup(None);
        let started = j.start(&["sh", "-c", "(sleep 61 &); sleep 62"]);
        let id = started["job"].as_str().expect("job").to_string();
        wait_for(|| !shell("pgrep -f '^sleep 61$'").is_empty(), 10_000).await;
        let orphan = shell("pgrep -f '^sleep 61$'");
        let pid: i32 = orphan.parse().expect("pid");
        wait_for(
            || {
                process_info(pid)
                    .and_then(|info| process_info(info.ppid).map(|parent| parent.pgid != info.pgid))
                    .unwrap_or(false)
            },
            10_000,
        )
        .await;
        let group: i32 = shell(&format!("ps -o pgid= -p {orphan}"))
            .parse()
            .expect("pgid");
        assert_eq!(j.jobs.group(group), Some(id));
        j.jobs.stop().await;
        assert_eq!(j.jobs.group(group), None);
        assert!(shell(&format!("ps -o pid= -p {orphan}")).is_empty());
    });
}

// it: finds a running job by its leader pid and start time, or by pid alone when the start is unknown
#[test]
fn finds_a_running_job_by_leader_pid_and_start_time() {
    run(async {
        let j = setup(None);
        let id = j.start(&["sleep", "63"])["job"]
            .as_str()
            .expect("job")
            .to_string();
        wait_for(|| !shell("pgrep -f '^sleep 63$'").is_empty(), 10_000).await;
        let pid: i32 = shell("pgrep -f '^sleep 63$'").parse().expect("pid");
        let started = process_info(pid).expect("info").started_at_ms;
        let classify = |pgid| {
            fleet::peer::caller::classify_caller(
                pid + 1,
                &|_, _| None,
                &|_, info| j.jobs.group(info.pgid),
                &|_| {
                    Some(ProcessInfo {
                        ppid: 1,
                        pgid,
                        sid: pid,
                        started_at_ms: started,
                    })
                },
                started,
            )
        };
        assert_eq!(
            classify(pid),
            fleet::peer::caller::Caller::Unknown {
                reason: format!("caller is fleet job {id}")
            }
        );
        assert_eq!(classify(pid + 1), fleet::peer::caller::Caller::Owner);
        assert_eq!(j.jobs.find(pid, started), Some(id));
        assert_eq!(j.jobs.find(pid, started + 1000.0), None);
        assert_eq!(j.jobs.find(pid + 1, started), None);
        j.jobs.stop().await;

        let unknown = setup_with(None, Rc::new(|_| None));
        let id = unknown.start(&["sleep", "64"])["job"]
            .as_str()
            .expect("job")
            .to_string();
        wait_for(|| !shell("pgrep -f '^sleep 64$'").is_empty(), 10_000).await;
        let pid: i32 = shell("pgrep -f '^sleep 64$'").parse().expect("pid");
        assert_eq!(unknown.jobs.find(pid, 1.0), Some(id));
        assert_eq!(unknown.jobs.find(pid + 1, 1.0), None);
        unknown.jobs.stop().await;
    });
}

// it: stopping the daemon kills running jobs and records the stop wake
#[test]
fn stopping_kills_running_jobs_and_records_the_stop_wake() {
    run(async {
        let j = setup(None);
        let started = j.start(&["sleep", "60"]);
        let id = started["job"].as_str().expect("job");
        j.jobs.stop().await;
        let wake = j.pending().remove(0);
        assert_eq!(
            wake.event,
            format!("job {id} (`sleep 60`) ended: the daemon stopped; run it again")
        );
        assert_eq!(wake.rule, WakeRuleName::JobDone);
        let refused = j.refused(&j.params(&["true"], &j.dir));
        assert_eq!(refused, "run refused: the daemon is stopping");
    });
}

#[test]
fn a_job_that_already_exited_keeps_its_exit_line_when_the_daemon_stops() {
    run(async {
        let j = setup(None);
        let started = j.start(&["true"]);
        let id = started["job"].as_str().expect("job");
        std::thread::sleep(std::time::Duration::from_millis(300));
        j.jobs.stop().await;
        let wake = j.pending().remove(0);
        assert!(
            wake.event
                .starts_with(&format!("job {id} (`true`) exited 0 after ")),
            "{}",
            wake.event
        );
    });
}

// it: delivers a job-done wake that names an old session after a rotation, leaving the old session's other wakes pending
#[test]
fn a_job_done_wake_naming_an_old_session_is_delivered_after_a_rotation() {
    run(async {
        let j = setup(None);
        j.env.end_session("s1", SessionOutcome::Gone);
        j.begin("s2");
        j.state(ThreadState::Working, Some("s2"));
        j.env
            .storage
            .record_wakes(
                "t1",
                &[NewWake {
                    head: None,
                    key: "t1:checks-failed:x".into(),
                    rule: WakeRuleName::ChecksFailed,
                    event: "lint".into(),
                    cause: None,
                    question_id: None,
                    session_id: Some("s1".into()),
                }],
            )
            .expect("record");
        j.panes.set_screen("──────\n❯\n──────");
        j.env.threads.sweep().await.expect("sweep");
        assert_eq!(j.panes.prompt_count(), 0);
        j.env
            .storage
            .record_wakes(
                "t1",
                &[NewWake {
                    head: None,
                    key: "t1:job:j1".into(),
                    rule: WakeRuleName::JobDone,
                    event: "job j1 (`true`) exited 0 after 0 min; log /l".into(),
                    cause: None,
                    question_id: None,
                    session_id: Some("s1".into()),
                }],
            )
            .expect("record");
        j.env.threads.sweep().await.expect("sweep");
        assert_eq!(j.panes.prompt_count(), 1);
        assert!(j.panes.texts()[0].contains("job j1 (`true`) exited 0"));
        assert!(!j.panes.texts()[0].contains("lint"));
        assert_eq!(j.pending().len(), 1);
    });
}

fn leftover(j: &J, started_shift: f64) -> (Child, std::path::PathBuf) {
    let child = Command::new("sleep")
        .arg("60")
        .process_group(0)
        .spawn()
        .expect("spawn");
    let pid = i32::try_from(child.id()).expect("pid");
    let started = process_info(pid).expect("info").started_at_ms + started_shift;
    let jobs = j.data.path().join("jobs");
    fs::create_dir_all(&jobs).expect("jobs folder");
    let record = jobs.join("jleft.pid");
    fs::write(&record, format!("{pid} {started} t1")).expect("record");
    (child, record)
}

// it: kills the group of a leftover job whose leader already exited
#[test]
fn the_startup_sweep_kills_the_group_of_a_leftover_job_whose_leader_exited() {
    run(async {
        let j = setup(None);
        let leader = Command::new("sh")
            .args(["-c", "sleep 60 >/dev/null & echo $!"])
            .process_group(0)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("spawn");
        let pid = i32::try_from(leader.id()).expect("pid");
        let output = leader.wait_with_output().expect("wait");
        let member: i32 = String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse()
            .expect("member");
        let jobs = j.data.path().join("jobs");
        fs::create_dir_all(&jobs).expect("jobs folder");
        fs::write(jobs.join("jleft.pid"), format!("{pid} 0 t1")).expect("record");
        j.jobs.sweep();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while process_info(member).is_some() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(process_info(member).is_none());
        assert_eq!(j.pending().len(), 1);
    });
}

// it: drops the first line of a log tail cut mid-line
#[test]
fn a_log_tail_never_starts_mid_line() {
    run(async {
        let j = setup(None);
        j.start(&[
            "sh",
            "-c",
            "head -c 70000 /dev/zero | tr '\\0' x; echo; echo end",
        ]);
        let wake = j.done().await;
        let (_, rest) = wake.event.split_once('\n').expect("tail");
        assert_eq!(rest.lines().collect::<Vec<_>>(), vec!["end"]);
    });
}

// it: keeps a record of a running job's leader and removes it when the job ends
#[test]
fn a_running_job_has_a_record_that_goes_when_it_ends() {
    run(async {
        let j = setup(None);
        let started = j.start(&["sh", "-c", "sleep 0.5"]);
        let id = started["job"].as_str().expect("job").to_string();
        let record = j.data.path().join("jobs").join(format!("{id}.pid"));
        let text = fs::read_to_string(&record).expect("record");
        let fields: Vec<&str> = text.split(' ').collect();
        let [pid, at, thread] = fields[..] else {
            panic!("pid, start and thread: {text}");
        };
        assert_eq!(thread, "t1");
        let pid: i32 = pid.parse().expect("pid");
        assert_eq!(
            process_info(pid).expect("info").started_at_ms,
            at.parse::<f64>().expect("start")
        );
        j.done().await;
        assert!(!record.exists());
    });
}

// it: kills a job group left by a dead daemon when its start time matches, and only removes a record whose start time differs
#[test]
fn the_startup_sweep_kills_a_leftover_job_group_and_spares_a_reused_pid() {
    run(async {
        let j = setup(None);
        let (mut child, record) = leftover(&j, 0.0);
        j.jobs.sweep();
        assert_eq!(child.wait().expect("wait").signal(), Some(libc::SIGKILL));
        wait_for(|| !record.exists(), 5000).await;
        assert!(
            j.env
                .log
                .borrow()
                .iter()
                .any(|line| line == "job jleft outlived its daemon; its processes were killed")
        );
        let woken = j.pending();
        assert_eq!(woken.len(), 1);
        assert_eq!(woken[0].key, "t1:job:jleft");
        assert!(
            woken[0].event.starts_with(
                "job jleft ended with the daemon, its result unknown; run it again; log "
            ),
            "{}",
            woken[0].event
        );
        assert_eq!(*j.woken.borrow(), vec!["t1".to_string()]);
        let (mut other, record) = leftover(&j, 1000.0);
        j.jobs.sweep();
        assert!(!record.exists());
        assert!(other.try_wait().expect("try wait").is_none());
        other.kill().expect("kill");
        other.wait().expect("wait");
    });
}

#[test]
fn explicit_stop_kills_the_group_and_wakes_once_with_current_session_authority() {
    run(async {
        let t = setup(None);
        let job = t.start(&["/bin/sh", "-c", "sleep 120 & wait"]);
        let id = job["job"].as_str().expect("job id");
        assert!(
            t.jobs
                .stop_job(
                    &fleet::peer::caller::Caller::Unknown {
                        reason: "unknown".into()
                    },
                    id
                )
                .await
                .is_err()
        );
        assert!(
            t.jobs
                .stop_job(
                    &fleet::peer::caller::Caller::Session {
                        session_id: "other".into()
                    },
                    id
                )
                .await
                .is_err()
        );
        t.env
            .storage
            .record_thread(&NewThread {
                id: "t2".into(),
                project: "p1".into(),
                slug: "other".into(),
                repo: None,
                dir: t.dir.clone(),
                task: "Other live worker".into(),
                created_by: "owner".into(),
                kind: None,
                parent: None,
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .expect("other thread");
        t.env
            .storage
            .begin_session(
                "s2",
                t.env.run_id,
                "claude",
                Some(&PaneFields {
                    agent_name: "t2".into(),
                    cwd: t.dir.clone(),
                    thread: Some("t2".into()),
                }),
                None,
                None,
                None,
            )
            .expect("other live session");
        t.env
            .storage
            .set_thread_state(
                "t2",
                ThreadState::Working,
                &ThreadFields {
                    session_id: Some("s2".into()),
                    error: None,
                },
            )
            .expect("other working thread");
        t.env
            .storage
            .begin_session("one-shot", t.env.run_id, "claude", None, None, None, None)
            .expect("unattributed model");
        for session in ["s2", "one-shot"] {
            assert!(
                t.jobs
                    .stop_job(
                        &fleet::peer::caller::Caller::Session {
                            session_id: session.into(),
                        },
                        id
                    )
                    .await
                    .is_err(),
                "{session} must not stop another worker's job"
            );
            assert_eq!(t.jobs.listed("t1").len(), 1);
            assert!(t.pending().is_empty());
        }
        t.jobs
            .stop_job(
                &fleet::peer::caller::Caller::Session {
                    session_id: "s1".into(),
                },
                id,
            )
            .await
            .expect("stop own job");
        assert_eq!(t.pending().len(), 1);
        assert!(t.pending()[0].event.contains("stopped by request"));
        assert_eq!(t.woken.borrow().len(), 1);
        assert!(t.jobs.listed("t1").is_empty());
        t.jobs.stop().await;
        assert_eq!(t.pending().len(), 1);
    });
}

#[test]
fn resolve_takes_precedence_over_an_explicit_job_stop() {
    run(async {
        let t = setup(None);
        let job = t.start(&["/bin/sleep", "120"]);
        let id = job["job"].as_str().expect("id").to_string();
        let jobs = Rc::clone(&t.jobs);
        let mut stop = Box::pin(async move {
            jobs.stop_job(&fleet::peer::caller::Caller::Owner, &id)
                .await
        });
        // Poll the stop once by hand: it marks the job killed and parks on
        // its end, and no other task runs before the thread resolves.
        let parked = std::future::poll_fn(|cx| {
            std::task::Poll::Ready(std::future::Future::poll(stop.as_mut(), cx))
        })
        .await;
        assert!(parked.is_pending(), "the stop waits for the job to end");
        // The thread is still working while the job settles, so a stop that
        // won the cut would record "stopped by request"; resolve records none.
        t.jobs.kill_thread("t1").await;
        t.state(ThreadState::Resolved, Some("s1"));
        let _ = stop.await;
        assert!(t.pending().is_empty());
        assert!(t.woken.borrow().is_empty());
    });
}

impl J {
    fn start_on(&self, resource: &str, command: &[&str]) -> Value {
        let mut params = self.params(command, &self.dir);
        params["resource"] = json!(resource);
        self.jobs.run(Some(&params)).expect("run")
    }

    fn logged(&self) -> String {
        self.env.log.borrow().join("\n")
    }

    async fn ended(&self, id: &str) -> WakeRecord {
        let key = format!("t1:job:{id}");
        wait_for(|| self.pending().iter().any(|wake| wake.key == key), 10_000).await;
        self.pending()
            .into_iter()
            .find(|wake| wake.key == key)
            .expect("wake")
    }
}

fn job_of(started: &Value) -> String {
    started["job"].as_str().expect("job").to_string()
}

#[test]
fn a_resource_runs_its_jobs_one_at_a_time_first_in_first_out() {
    run(async {
        let j = setup(None);
        let first = j.start_on("bench", &["sh", "-c", "sleep 1; echo first"]);
        let second = j.start_on("bench", &["sh", "-c", "echo second"]);
        let third = j.start_on("bench", &["sh", "-c", "echo third"]);
        let other = j.start_on("web", &["sh", "-c", "echo web"]);
        let plain = j.start(&["true"]);
        assert_eq!(first["queued"], json!(0));
        assert_eq!(second["queued"], json!(1));
        assert_eq!(third["queued"], json!(2));
        assert_eq!(other["queued"], json!(0), "another resource runs at once");
        assert_eq!(plain.get("queued"), None);
        let (second, third) = (job_of(&second), job_of(&third));
        assert!(
            j.logged().contains(&format!(
                "job {second} of thread t1: sh -c echo second queued for bench"
            )),
            "{}",
            j.logged()
        );
        let listed = j.jobs.listed("t1");
        let waiting = listed
            .iter()
            .find(|job| job["job"] == json!(second))
            .expect("listed");
        assert_eq!(waiting["resource"], json!("bench"));
        assert!(waiting["queuedAt"].is_string() && waiting.get("startedAt").is_none());
        let running = listed
            .iter()
            .find(|job| job["job"] == first["job"])
            .expect("running");
        assert_eq!(running["resource"], json!("bench"));

        j.ended(&job_of(&other)).await;
        let held = j.jobs.listed("t1");
        assert!(
            held.iter()
                .find(|job| job["job"] == json!(second))
                .is_some_and(|job| job["queuedAt"].is_string()),
            "another resource's end leaves bench busy: {held:?}"
        );
        j.ended(&job_of(&first)).await;
        let wake = j.ended(&third).await;
        assert!(wake.event.contains("exited 0"), "{}", wake.event);
        let log = |id: &str| {
            fs::read_to_string(j.data.path().join("jobs").join(format!("{id}.log"))).expect("log")
        };
        assert_eq!(log(&second), "second\n");
        assert_eq!(log(&third), "third\n");
        let logged = j.logged();
        let started = |id: &str, word: &str| {
            logged
                .find(&format!(
                    "job {id} of thread t1: sh -c echo {word} started in"
                ))
                .expect("started")
        };
        let order = [started(&second, "second"), started(&third, "third")];
        assert!(order[0] < order[1], "{}", j.logged());
        j.jobs.stop().await;
    });
}

#[test]
fn a_bad_resource_name_is_refused() {
    run(async {
        let j = setup(None);
        for name in ["", "-bench", "a b", &"x".repeat(65)] {
            let mut params = j.params(&["true"], &j.dir);
            params["resource"] = json!(name);
            assert_eq!(
                j.refused(&params),
                format!("run refused: invalid resource {name}")
            );
        }
    });
}

#[test]
fn a_pause_holds_a_waiting_job_until_the_resume() {
    run(async {
        let j = setup(None);
        let first = j.start_on("bench", &["sh", "-c", "sleep 1"]);
        let second = job_of(&j.start_on("bench", &["sh", "-c", "echo second"]));
        j.env.storage.set_paused(true).expect("pause");
        j.ended(&job_of(&first)).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(
            j.jobs.listed("t1")[0]["queuedAt"].is_string(),
            "held while paused"
        );
        j.env.storage.set_paused(false).expect("resume");
        j.jobs.dispatch();
        let wake = j.ended(&second).await;
        assert!(wake.event.contains("exited 0"), "{}", wake.event);
        j.jobs.stop().await;
    });
}

#[test]
fn a_waiting_job_stops_drops_or_fails_without_running() {
    run(async {
        let j = setup(None);
        let first = j.start_on("bench", &["sh", "-c", "sleep 1"]);
        let stopped = job_of(&j.start_on("bench", &["sh", "-c", "echo stopped"]));
        let missing = job_of(&j.start_on("bench", &["/nonexistent/bench"]));
        j.jobs
            .stop_job(
                &fleet::peer::caller::Caller::Session {
                    session_id: "s1".into(),
                },
                &stopped,
            )
            .await
            .expect("stop a waiting job");
        assert_eq!(
            j.ended(&stopped).await.event,
            format!("job {stopped} (`sh -c echo stopped`) stopped by request before it started")
        );
        j.ended(&job_of(&first)).await;
        let wake = j.ended(&missing).await;
        assert!(
            wake.event
                .starts_with(&format!("job {missing} (`/nonexistent/bench`) could not start: run refused: cannot start /nonexistent/bench")),
            "{}",
            wake.event
        );
        assert!(
            !j.data
                .path()
                .join("jobs")
                .join(format!("{stopped}.log"))
                .exists()
        );

        let running = job_of(&j.start_on("bench", &["sleep", "60"]));
        let dropped = job_of(&j.start_on("bench", &["sh", "-c", "echo dropped"]));
        j.state(ThreadState::Resolved, None);
        j.jobs
            .stop_job(&fleet::peer::caller::Caller::Owner, &running)
            .await
            .expect("stop");
        wait_for(
            || {
                j.logged().contains(&format!(
                    "job {dropped} of thread t1: dropped, its thread no longer runs"
                ))
            },
            10_000,
        )
        .await;
        j.jobs.stop().await;
    });
}

#[test]
fn a_resolve_drops_a_waiting_job_and_a_stop_wakes_it() {
    run(async {
        let j = setup(None);
        j.start_on("bench", &["sleep", "60"]);
        j.start_on("bench", &["sh", "-c", "echo resolved"]);
        j.jobs.kill_thread("t1").await;
        assert!(j.jobs.listed("t1").is_empty());
        assert!(j.pending().is_empty(), "a resolve wakes nothing");
        let records = || {
            fs::read_dir(j.data.path().join("jobs"))
                .expect("jobs dir")
                .flatten()
                .filter(|entry| entry.path().extension().is_some_and(|e| e == "waiting"))
                .count()
        };
        assert_eq!(records(), 0, "a resolve removes the record");

        j.start_on("bench", &["sleep", "60"]);
        let waiting = job_of(&j.start_on("bench", &["sh", "-c", "echo later"]));
        j.jobs.stop().await;
        let wake = j
            .pending()
            .into_iter()
            .find(|wake| wake.key == format!("t1:job:{waiting}"))
            .expect("stop wake");
        assert_eq!(
            wake.event,
            format!("job {waiting} (`sh -c echo later`) ended: the daemon stopped; run it again")
        );
        assert_eq!(records(), 0, "a daemon stop removes the record");
    });
}

#[test]
fn a_waiting_job_left_by_a_crash_wakes_its_thread_on_the_next_start() {
    run(async {
        let j = setup(None);
        let jobs_dir = j.data.path().join("jobs");
        let first = job_of(&j.start_on("bench", &["sh", "-c", "sleep 1"]));
        let second = job_of(&j.start_on("bench", &["true"]));
        let stopped = job_of(&j.start_on("bench", &["true"]));
        let record = |id: &str| jobs_dir.join(format!("{id}.waiting"));
        assert_eq!(
            fs::read_to_string(record(&second)).expect("record"),
            "t1 bench"
        );
        j.jobs
            .stop_job(
                &fleet::peer::caller::Caller::Session {
                    session_id: "s1".into(),
                },
                &stopped,
            )
            .await
            .expect("stop");
        assert!(!record(&stopped).exists());
        j.ended(&first).await;
        j.ended(&second).await;
        assert!(!record(&second).exists(), "its start removes it");

        fs::write(record("job-left"), "t1 bench").expect("leftover");
        j.jobs.sweep();
        assert_eq!(
            j.ended("job-left").await.event,
            "job job-left waiting for bench ended with the daemon before it started; run it again"
        );
        assert!(!record("job-left").exists());
        j.jobs.stop().await;
    });
}
