//! The owner's access checks over the real storage schema, temporary Git
//! layouts and a synthetic Claude config. No installed file is read.
use super::*;
use crate::config::schema::{HarnessKind, HarnessProfile, ProjectSpec, Rules};
use crate::database::open_storage;
use rusqlite::{Connection, params};
use serde_json::json;
use std::cell::Cell;
use std::fs;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Condvar, Mutex};
use std::time::Instant;

const NOW: i64 = 1_790_000_000_000;
/// Part of every synthetic path: no reply may carry it.
const SECRET: &str = "customer-private";

/// Holds the worker inside its read until `open`.
#[derive(Default)]
struct Gate {
    state: Mutex<(usize, bool)>,
    moved: Condvar,
}

impl Gate {
    fn hold(&self) {
        let mut state = self.state.lock().unwrap();
        state.0 += 1;
        self.moved.notify_all();
        while !state.1 {
            state = self.moved.wait(state).unwrap();
        }
    }

    fn entered(&self) -> usize {
        self.state.lock().unwrap().0
    }

    fn open(&self) {
        self.state.lock().unwrap().1 = true;
        self.moved.notify_all();
    }
}

struct Rig {
    _dir: tempfile::TempDir,
    root: PathBuf,
    raw: Connection,
    clock: Rc<Cell<i64>>,
    access: Rc<DesktopAccess>,
}

fn spec(slug: &str, kind: HarnessKind, repos: &[&Path]) -> ProjectSpec {
    ProjectSpec {
        slug: slug.into(),
        goal: "Goal".into(),
        dir: format!("/{SECRET}"),
        repos: repos.iter().map(|p| p.to_str().unwrap().into()).collect(),
        instructions: String::new(),
        thread_harness: HarnessProfile {
            kind,
            model: None,
            args: None,
            context_limit: None,
        },
        follow_up_profile: None,
        relay: None,
        rules: Rules::default(),
        can_ask: Vec::new(),
        linear: None,
        setup: None,
        worktree: Default::default(),
        queue: None,
        orders: false,
    }
}

fn claude(slug: &str, repos: &[&Path]) -> ProjectSpec {
    spec(slug, HarnessKind::Claude, repos)
}

fn fresh(rig: &Rig) -> DesktopAccess {
    let clock = Rc::clone(&rig.clock);
    let mut access = DesktopAccess::new(
        Rc::clone(&rig.access.storage),
        rig.access.projects.clone(),
        rig.access.file.clone(),
    );
    access.clock = Box::new(move || clock.get());
    access
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap().join(SECRET);
    fs::create_dir(&root).unwrap();
    let path = dir.path().join("fleet.sqlite");
    let storage = Rc::new(open_storage(&path).unwrap());
    let raw = Connection::open(path).unwrap();
    raw.execute_batch("PRAGMA foreign_keys=OFF").unwrap();
    let access = DesktopAccess::new(
        storage,
        ProjectCatalog::default(),
        root.join(".claude.json"),
    );
    let mut rig = Rig {
        _dir: dir,
        root,
        raw,
        clock: Rc::new(Cell::new(NOW)),
        access: Rc::new(access),
    };
    rig.access = Rc::new(fresh(&rig));
    rig.trust(&[]);
    rig
}

impl Rig {
    fn repo(&self, name: &str) -> PathBuf {
        let dir = self.root.join(name);
        let git = dir.join(".git");
        fs::create_dir_all(git.join("objects")).unwrap();
        fs::create_dir_all(git.join("refs")).unwrap();
        fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        dir
    }

    fn trust(&self, entries: &[(&Path, Value)]) {
        let projects: serde_json::Map<_, _> = entries
            .iter()
            .map(|(p, v)| (p.to_str().unwrap().to_owned(), v.clone()))
            .collect();
        fs::write(
            &self.access.file,
            json!({"projects":projects,"oauthToken":SECRET}).to_string(),
        )
        .unwrap();
    }

    fn projects(&self, specs: Vec<ProjectSpec>) {
        self.access.projects.replace(specs);
    }

    fn thread(&self, id: &str, project: &str, harness: &str, state: &str, kept: Option<&str>) {
        self.raw.execute("INSERT INTO threads (id,project,slug,dir,task,state,created_by,created_at,updated_at,harness,kept) VALUES (?1,?2,?1,'/x','task',?3,'owner','2026','2026',?4,?5)", params![id, project, state, harness, kept]).unwrap();
    }

    /// Replace the reader; every other part stays the real one.
    fn reading(&mut self, read: Arc<Read>, budget: Duration) {
        let mut access = fresh(self);
        access.read = read;
        access.budget = budget;
        self.access = Rc::new(access);
    }

    fn gated(&mut self, budget: Duration) -> Arc<Gate> {
        let gate = Arc::new(Gate::default());
        let held = Arc::clone(&gate);
        self.reading(
            Arc::new(move |file, repos, cancelled| {
                held.hold();
                check(file, repos, cancelled)
            }),
            budget,
        );
        gate
    }

    fn epoch(&self) -> String {
        self.access.storage.journal_epoch().unwrap()
    }

    async fn ask(&self, params: Value) -> CallResult<Value> {
        ask(&self.access, params).await
    }

    async fn call(&self, params: Value) -> Value {
        self.ask(params).await.unwrap()
    }

    async fn first(&self) -> Value {
        let page = self.call(json!({"epoch":self.epoch()})).await;
        assert_eq!(page["state"], "page", "{page}");
        page
    }

    async fn next(&self, page: &Value) -> Value {
        self.call(json!({"epoch":self.epoch(),"instance":page["instance"],"cursor":page["next"]}))
            .await
    }

    async fn select(&self, page: &Value, row: usize) -> Value {
        self.call(json!({"epoch":self.epoch(),"instance":page["instance"],
            "row":{"reference":page["rows"][row]["reference"]}}))
            .await
    }
}

async fn ask(access: &Rc<DesktopAccess>, params: Value) -> CallResult<Value> {
    let reply = Rc::clone(access)
        .call(Some(params), Rc::new(AbortSignal::default()))
        .await;
    let said = format!("{reply:?}");
    assert!(!said.contains(SECRET), "{said}");
    assert!(!said.contains(".claude"), "{said}");
    reply
}

fn counts(page: &Value) -> [u64; 3] {
    ["checked", "notTrusted", "unresolved"].map(|key| page["counts"][key].as_u64().unwrap())
}

fn stale(reply: &Value) -> bool {
    *reply == json!({"version":1,"state":"stale"})
}

fn yes() -> Value {
    json!({"hasTrustDialogAccepted":true})
}

async fn until(mut ready: impl FnMut() -> bool) {
    let started = Instant::now();
    while !ready() {
        assert!(started.elapsed() < Duration::from_secs(5), "never ready");
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
}

#[tokio::test]
async fn a_page_separates_checked_refused_and_unresolved() {
    let t = rig();
    let (good, bad, odd) = (t.repo("good"), t.repo("bad"), t.repo("odd"));
    t.projects(vec![
        claude("portal", &[&good, &bad, &odd, &t.root.join("gone")]),
        spec("notes", HarnessKind::Codex, &[&bad]),
    ]);
    t.trust(&[(&good, yes()), (&odd, json!({}))]);
    let page = t.first().await;
    assert_eq!(counts(&page), [2, 1, 2]);
    assert_eq!(page["version"], 1);
    assert_eq!(page["source"], "read");
    assert_eq!(page["at"], NOW);
    assert_eq!(page["epoch"], t.epoch());
    assert_eq!(
        (&page["observed"], &page["omitted"]),
        (&json!(1), &json!(0))
    );
    assert_eq!(page["next"], Value::Null);
    let row = &page["rows"][0];
    let reference = row["reference"].as_str().unwrap();
    assert_eq!(reference.len(), 64);
    assert_eq!(
        *row,
        json!({"reference":reference,"project":"portal","repository":{"ordinal":2,"total":4},
            "actor":"owner","state":"notTrusted","route":"ownerTerminal"})
    );
    let chosen = t.select(&page, 0).await;
    assert_eq!(
        chosen,
        json!({"version":1,"state":"selected","instance":page["instance"],
            "epoch":t.epoch(),"at":NOW,"row":row})
    );
}

#[tokio::test]
async fn an_unrecognized_source_counts_every_binding_and_shows_no_row() {
    let t = rig();
    let repo = t.repo("app");
    t.projects(vec![claude("a", &[&repo]), claude("b", &[&repo])]);
    let before = t.first().await;
    assert_eq!(counts(&before), [2, 2, 0]);
    for body in ["", "{}", r#"{"projects":{"/x":{}}}"#] {
        fs::write(&t.access.file, body).unwrap();
        let page = t.first().await;
        assert_eq!(page["source"], "unresolved");
        assert_eq!(counts(&page), [0, 0, 2]);
        assert_eq!(page["rows"], json!([]));
        assert!(stale(&t.select(&before, 0).await));
    }
}

#[tokio::test]
async fn nothing_verified_is_told_apart_from_everything_trusted() {
    let t = rig();
    let page = t.first().await;
    assert_eq!(
        (counts(&page), &page["source"]),
        ([0, 0, 0], &json!("read"))
    );
    t.projects(vec![claude("a", &[&t.root.join("gone")])]);
    assert_eq!(counts(&t.first().await), [0, 0, 1]);
    let repo = t.repo("app");
    t.trust(&[(&repo, yes())]);
    t.projects(vec![claude("a", &[&repo])]);
    assert_eq!(counts(&t.first().await), [1, 0, 0]);
}

#[tokio::test]
async fn live_claude_threads_bring_their_project_in() {
    let t = rig();
    let repo = t.repo("app");
    t.projects(
        ["codex", "resolved", "kept", "live", "pi"]
            .iter()
            .map(|slug| spec(slug, HarnessKind::Codex, &[&repo]))
            .collect(),
    );
    t.thread("t1", "codex", "codex", "working", None);
    t.thread("t2", "resolved", "claude", "resolved", None);
    t.thread("t3", "kept", "claude", "resolved", Some("2026"));
    t.thread("t4", "live", "claude", "working", None);
    t.thread("t5", "pi", "pi", "working", None);
    t.thread("t6", "removed", "claude", "working", None);
    let page = t.first().await;
    let names: Vec<_> = page["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["project"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["kept", "live"]);
    assert_eq!(counts(&page), [2, 2, 1], "a project out of the catalog");
}

#[tokio::test]
async fn the_101st_live_claude_thread_counts() {
    let t = rig();
    let repo = t.repo("app");
    t.projects(
        ["busy", "last"]
            .iter()
            .map(|slug| spec(slug, HarnessKind::Codex, &[&repo]))
            .collect(),
    );
    for at in 0..100 {
        t.thread(&format!("t{at}"), "busy", "claude", "working", None);
    }
    t.thread("t100", "last", "claude", "working", None);
    assert_eq!(counts(&t.first().await), [2, 2, 0]);
}

#[tokio::test]
async fn the_101st_binding_is_on_the_second_page() {
    let t = rig();
    let repos: Vec<_> = (0..101).map(|at| t.repo(&format!("r{at}"))).collect();
    let paths: Vec<_> = repos.iter().map(PathBuf::as_path).collect();
    t.projects(vec![claude("portal", &paths)]);
    let page = t.first().await;
    assert_eq!(counts(&page), [101, 101, 0]);
    assert_eq!(page["rows"].as_array().unwrap().len(), PAGE);
    assert_eq!(
        (&page["observed"], &page["omitted"]),
        (&json!(100), &json!(1))
    );
    assert!(page.to_string().len() < 256 * 1024);
    t.clock.set(NOW + 5000);
    let next = t.next(&page).await;
    assert_eq!(next["state"], "page", "{next}");
    assert_eq!(next["at"], NOW, "one date per traversal");
    assert_eq!(
        next["rows"][0]["repository"],
        json!({"ordinal":101,"total":101})
    );
    assert_eq!(
        (&next["observed"], &next["omitted"]),
        (&json!(101), &json!(0))
    );
    assert_eq!(next["next"], Value::Null);
    assert_eq!(t.select(&next, 0).await["row"], next["rows"][0]);
}

#[tokio::test]
async fn a_traversal_ends_after_two_minutes_and_on_any_change() {
    let t = rig();
    let repos: Vec<_> = (0..102).map(|at| t.repo(&format!("r{at}"))).collect();
    let paths: Vec<_> = repos.iter().map(PathBuf::as_path).collect();
    t.projects(vec![claude("portal", &paths)]);
    let page = t.first().await;
    for (at, ended) in [
        (NOW + 119_999, false),
        (NOW + 120_000, true),
        (NOW - 1, true),
    ] {
        t.clock.set(at);
        assert_eq!(stale(&t.next(&page).await), ended, "{at}");
    }
    t.clock.set(NOW);
    // Already shown, still to come, and one that stays unresolved.
    for (changed, entry) in [(0, yes()), (101, yes()), (101, json!({}))] {
        t.trust(&[(&repos[changed], entry), (Path::new("/x"), yes())]);
        assert!(stale(&t.next(&page).await), "{changed}");
    }
    t.trust(&[]);
    assert_eq!(
        t.next(&page).await["state"],
        "page",
        "the same facts resume"
    );
    fs::write(&t.access.file, "{").unwrap();
    assert!(stale(&t.next(&page).await));
}

#[tokio::test]
async fn references_and_cursors_die_with_the_daemon() {
    let mut t = rig();
    let repos: Vec<_> = (0..101).map(|at| t.repo(&format!("r{at}"))).collect();
    let paths: Vec<_> = repos.iter().map(PathBuf::as_path).collect();
    t.projects(vec![claude("portal", &paths)]);
    let page = t.first().await;
    let epoch = t.epoch();
    t.access = Rc::new(fresh(&t));
    let again = t.first().await;
    assert_ne!(page["instance"], again["instance"]);
    assert_ne!(page["rows"][0]["reference"], again["rows"][0]["reference"]);
    assert!(stale(&t.next(&page).await));
    assert!(stale(&t.select(&page, 0).await));
    // An old reference under the new instance, then a foreign epoch.
    let moved = json!({"epoch":epoch,"instance":again["instance"],
        "row":{"reference":page["rows"][0]["reference"]}});
    assert!(stale(&t.call(moved).await));
    assert!(stale(&t.call(json!({"epoch":"other"})).await));
    let forged = json!({"epoch":epoch,"instance":again["instance"],"cursor":page["next"]});
    assert!(matches!(t.ask(forged).await, Err(CallError::Range(_))));
}

#[tokio::test]
async fn malformed_requests_are_refused_before_any_read() {
    let mut t = rig();
    let reads = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&reads);
    t.reading(
        Arc::new(move |file, repos, cancelled| {
            seen.fetch_add(1, SeqCst);
            check(file, repos, cancelled)
        }),
        BUDGET,
    );
    let epoch = t.epoch();
    let (id, hex) = ("0".repeat(32), "0".repeat(64));
    for params in [
        json!(null),
        json!({}),
        json!({"epoch":"e".repeat(129)}),
        json!({"epoch":epoch,"instance":id}),
        json!({"epoch":epoch,"cursor":"x"}),
        json!({"epoch":epoch,"instance":"0","cursor":"x"}),
        json!({"epoch":epoch,"instance":id,"row":{"reference":"short"}}),
        json!({"epoch":epoch,"instance":id,"row":{"reference":hex,"path":"/x"}}),
        json!({"epoch":epoch,"instance":id,"cursor":"x","row":{"reference":hex}}),
        json!({"epoch":epoch,"repo":"/x"}),
    ] {
        let reply = t.ask(params.clone()).await;
        assert!(matches!(reply, Err(CallError::Range(_))), "{params}");
    }
    assert!(stale(&t.call(json!({"epoch":"other"})).await));
    assert_eq!(reads.load(SeqCst), 0);
}

#[tokio::test]
async fn bindings_keep_their_project_and_their_rank() {
    let t = rig();
    let (one, two) = (t.repo("x/api"), t.repo("y/api"));
    let alias = t.root.join("alias");
    std::os::unix::fs::symlink(&one, &alias).unwrap();
    // Out of order on purpose: the list sorts projects, never repositories.
    t.projects(vec![
        claude("web", &[&one]),
        claude("app", &[&two, &one, &alias, &one]),
    ]);
    let page = t.first().await;
    let rows = page["rows"].as_array().unwrap();
    let names: Vec<_> = rows
        .iter()
        .map(|r| {
            format!(
                "{} {}/{}",
                r["project"].as_str().unwrap(),
                r["repository"]["ordinal"],
                r["repository"]["total"]
            )
        })
        .collect();
    assert_eq!(
        names,
        ["app 1/4", "app 2/4", "app 3/4", "app 4/4", "web 1/1"]
    );
    let mut references: Vec<_> = rows.iter().map(|r| r["reference"].to_string()).collect();
    references.sort();
    references.dedup();
    assert_eq!(references.len(), 5);
    for (at, row) in rows.iter().enumerate() {
        assert_eq!(&t.select(&page, at).await["row"], row);
    }
    t.trust(&[(&one, yes())]);
    let page = t.first().await;
    assert_eq!(counts(&page), [5, 1, 0]);
    assert_eq!(
        page["rows"][0]["repository"],
        json!({"ordinal":1,"total":4})
    );
}

#[tokio::test]
async fn an_unsafe_project_name_is_left_out() {
    let t = rig();
    let repo = t.repo("app");
    t.projects(vec![claude(&format!("/{SECRET}/x"), &[&repo])]);
    assert_eq!(t.first().await["rows"][0]["project"], Value::Null);
}

#[tokio::test]
async fn an_activation_reads_everything_again() {
    let t = rig();
    let (one, two) = (t.repo("one"), t.repo("two"));
    let alias = t.root.join("alias");
    std::os::unix::fs::symlink(&one, &alias).unwrap();
    t.projects(vec![claude("app", &[&alias, &two])]);
    let page = t.first().await;
    // Trusted since, then unreadable, then back.
    t.trust(&[(&one, yes())]);
    assert!(stale(&t.select(&page, 0).await));
    assert_eq!(
        t.select(&page, 1).await["state"],
        "selected",
        "its neighbour"
    );
    t.trust(&[(&one, json!({})), (&two, yes())]);
    assert!(stale(&t.select(&page, 0).await));
    t.trust(&[]);
    assert_eq!(t.select(&page, 0).await["state"], "selected");
    // The same folder now leads to another checkout.
    fs::remove_file(&alias).unwrap();
    std::os::unix::fs::symlink(&two, &alias).unwrap();
    assert!(stale(&t.select(&page, 0).await));
    // The configured list moved.
    let page = t.first().await;
    t.projects(vec![claude("app", &[&two, &alias])]);
    assert!(stale(&t.select(&page, 0).await));
}

#[tokio::test]
async fn a_scope_changed_during_the_read_is_stale() {
    let mut t = rig();
    let repo = t.repo("shared");
    let both = || vec![claude("a", &[&repo]), claude("b", &[&repo])];
    for change in ["none", "catalog", "same catalog again", "thread", "epoch"] {
        t.projects(both());
        let gate = t.gated(Duration::from_secs(5));
        let params = json!({"epoch":t.epoch()});
        let (reply, ()) = tokio::join!(ask(&t.access, params), async {
            until(|| gate.entered() == 1).await;
            match change {
                "catalog" => t.projects(vec![claude("a", &[&repo])]),
                "same catalog again" => t.projects(both()),
                "thread" => t.thread("late", "a", "claude", "working", None),
                "epoch" => {
                    t.raw
                        .execute("UPDATE journal_meta SET epoch='moved'", [])
                        .unwrap();
                }
                _ => {}
            }
            gate.open();
        });
        let reply = reply.unwrap();
        assert_eq!(stale(&reply), change != "none", "{change}: {reply}");
    }
}

#[tokio::test]
async fn a_traversal_can_expire_while_it_reads() {
    let mut t = rig();
    let repos: Vec<_> = (0..101).map(|at| t.repo(&format!("r{at}"))).collect();
    let paths: Vec<_> = repos.iter().map(PathBuf::as_path).collect();
    t.projects(vec![claude("portal", &paths)]);
    let gate = t.gated(Duration::from_secs(5));
    gate.open();
    let page = t.first().await;
    let closed = Arc::new(Gate::default());
    let held = Arc::clone(&closed);
    // The same instance, with a reader that now waits.
    let spare = Rc::new(fresh(&t));
    let mut access = Rc::into_inner(std::mem::replace(&mut t.access, spare)).unwrap();
    access.read = Arc::new(move |file, repos, cancelled| {
        held.hold();
        check(file, repos, cancelled)
    });
    t.access = Rc::new(access);
    let params = json!({"epoch":t.epoch(),"instance":page["instance"],"cursor":page["next"]});
    let (reply, ()) = tokio::join!(ask(&t.access, params), async {
        until(|| closed.entered() == 1).await;
        t.clock.set(NOW + 120_000);
        closed.open();
    });
    assert!(stale(&reply.unwrap()));
}

#[tokio::test]
async fn a_blocked_read_holds_its_place_until_it_really_ends() {
    let mut t = rig();
    let repo = t.repo("app");
    t.projects(vec![claude("app", &[&repo])]);
    let gate = t.gated(Duration::from_millis(80));
    let params = json!({"epoch":t.epoch()});
    let started = Instant::now();
    let reply = t.call(params.clone()).await;
    assert_eq!(reply, json!({"version":1,"state":"timedOut"}));
    // The reply left, the worker did not: the next one is busy, storage answers.
    for _ in 0..2 {
        let (reply, ()) = tokio::join!(ask(&t.access, params.clone()), async {
            t.access.storage.live_threads(None, 100).unwrap();
        });
        assert_eq!(reply.unwrap(), json!({"version":1,"state":"busy"}));
    }
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(gate.entered(), 1, "one worker at a time");
    gate.open();
    until(|| t.access.worker.available_permits() == 1).await;
    assert_eq!(counts(&t.first().await), [1, 1, 0]);
}

#[tokio::test]
async fn admission_and_reading_share_one_deadline() {
    let mut t = rig();
    let gate = t.gated(Duration::from_millis(300));
    let params = json!({"epoch":t.epoch()});
    let permit = Arc::clone(&t.access.worker).acquire_owned().await.unwrap();
    let started = Instant::now();
    let (reply, ()) = tokio::join!(ask(&t.access, params), async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        drop(permit);
    });
    assert_eq!(reply.unwrap()["state"], "timedOut");
    assert!(started.elapsed() < Duration::from_millis(480));
    gate.open();
}

#[tokio::test]
async fn a_cancelled_or_dropped_call_stops_its_worker() {
    let mut t = rig();
    for dropped in [false, true] {
        let (running, stopped) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );
        let (began, ended) = (Arc::clone(&running), Arc::clone(&stopped));
        t.reading(
            Arc::new(move |_, _, cancelled| {
                began.store(true, SeqCst);
                while !cancelled() {
                    std::thread::sleep(Duration::from_millis(1));
                }
                ended.store(true, SeqCst);
                None
            }),
            Duration::from_secs(30),
        );
        let signal = Rc::new(AbortSignal::default());
        let params = json!({"epoch":t.epoch()});
        let mut call = Box::pin(Rc::clone(&t.access).call(Some(params), Rc::clone(&signal)));
        tokio::select! {
            biased;
            _ = &mut call => panic!("answered while reading"),
            () = until(|| running.load(SeqCst)) => {}
        }
        if dropped {
            drop(call);
        } else {
            signal.abort();
            let reply = call.await;
            assert!(
                matches!(&reply, Err(CallError::Other(m)) if m.contains("cancelled")),
                "{reply:?}"
            );
        }
        until(|| stopped.load(SeqCst) && t.access.worker.available_permits() == 1).await;
    }
}

#[tokio::test]
async fn a_failed_worker_is_an_error_and_frees_its_place() {
    let mut t = rig();
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&calls);
    t.reading(
        Arc::new(move |file, repos, cancelled| {
            if seen.fetch_add(1, SeqCst) == 0 {
                // As the daemon's hook reads it, on the worker's own thread.
                assert!(crate::daemon::call_guard::active_call().is_some());
                panic!("{SECRET}");
            }
            check(file, repos, cancelled)
        }),
        BUDGET,
    );
    let params = json!({"epoch":t.epoch()});
    let reply = t.ask(params).await;
    assert!(matches!(reply, Err(CallError::Other(_))), "{reply:?}");
    until(|| t.access.worker.available_permits() == 1).await;
    assert_eq!(t.first().await["state"], "page");
}

#[test]
fn a_stuck_worker_does_not_hold_the_runtime() {
    let mut t = rig();
    let gate = t.gated(Duration::from_millis(20));
    let started = Instant::now();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let params = json!({"epoch":t.epoch()});
        assert_eq!(t.call(params).await["state"], "timedOut");
    });
    drop(runtime);
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(gate.entered(), 1);
    gate.open();
}

#[tokio::test]
async fn reading_writes_nothing_to_the_database() {
    let t = rig();
    let repo = t.repo("app");
    t.projects(vec![claude("app", &[&repo])]);
    let version = || -> i64 {
        t.raw
            .query_row("PRAGMA data_version", [], |row| row.get(0))
            .unwrap()
    };
    let source = fs::read(&t.access.file).unwrap();
    let before = version();
    let page = t.first().await;
    t.select(&page, 0).await;
    assert_eq!(version(), before);
    assert_eq!(fs::read(&t.access.file).unwrap(), source);
}
