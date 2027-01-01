mod common;
#[path = "common/threads.rs"]
mod support;

use common::support::run;
use rusqlite::{Connection, params};
use serde_json::json;
use std::collections::HashSet;
use std::fs;
use support::{Env, git, keep_dir, project, repos, setup};

const OLD: &str = "2026-01-01T00:00:00.000Z";

fn db(env: &Env) -> Connection {
    let db = Connection::open(format!("{}/fleet.sqlite", env.dir)).unwrap();
    db.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    db
}

fn resolved(env: &Env, id: &str) {
    env.record(id, "p1");
    db(env)
        .execute(
            "UPDATE threads SET state='resolved', resolution='owner', resolved_at=? WHERE id=?",
            params![OLD, id],
        )
        .unwrap();
}

fn allowed(ids: &[&str]) -> HashSet<String> {
    ids.iter().map(|id| id.to_string()).collect()
}

// it: prunes only chosen metadata, models dry-run session references and leaves files and unrelated history intact
#[test]
fn prune_is_scoped_and_dry_run_is_read_only() {
    run(async {
        let env = setup(vec![project()]);
        resolved(&env, "t000000001");
        resolved(&env, "t000000002");
        env.session("s1", "t000000001", "worker");
        env.end_session("s1", fleet::storage::db::SessionOutcome::Error);
        env.session("s2", "t000000001", "worker");
        env.end_session("s2", fleet::storage::db::SessionOutcome::Gone);
        let db = db(&env);
        db.execute_batch("INSERT INTO questions (id, from_agent, chain, digest, text, options, status, created_at, session_id) VALUES ('q','chief','q','q','q','[]','answered','2026-01-01','s2'); INSERT INTO owner_events (id,kind,subject,body,created_at,closed_at) VALUES ('history','thread','other','{}','2026-01-01','2026-01-01')").unwrap();
        let snapshot = env.thread("t000000001");
        let before: String = db
            .query_row("SELECT group_concat(id) FROM threads", [], |r| r.get(0))
            .unwrap();
        let kept_steps = env.storage.thread_steps("t000000002").unwrap();
        assert_eq!(
            env.storage
                .thread_steps(&snapshot.id)
                .unwrap()
                .iter()
                .map(|step| step.value.as_str())
                .collect::<Vec<_>>(),
            ["progress", "done"]
        );
        let preview = env
            .storage
            .prune_threads(
                std::slice::from_ref(&snapshot),
                &allowed(&[&snapshot.id]),
                i64::MAX,
                true,
            )
            .unwrap();
        assert_eq!(
            preview.removed.as_slice(),
            std::slice::from_ref(&snapshot.id)
        );
        assert_eq!((preview.sessions, preview.retained_sessions), (1, 1));
        assert_eq!(env.storage.thread_steps(&snapshot.id).unwrap().len(), 2);
        assert_eq!(
            db.query_row("SELECT group_concat(id) FROM threads", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            before
        );
        let result = env
            .storage
            .prune_threads(
                std::slice::from_ref(&snapshot),
                &allowed(&[&snapshot.id]),
                i64::MAX,
                false,
            )
            .unwrap();
        assert_eq!(result.sessions, 1);
        assert!(env.storage.thread(&snapshot.id).unwrap().is_none());
        assert!(env.storage.thread_steps(&snapshot.id).unwrap().is_empty());
        assert_eq!(env.storage.thread_steps("t000000002").unwrap(), kept_steps);
        assert!(env.storage.thread("t000000002").unwrap().is_some());
        assert!(env.storage.session("s1").unwrap().is_none());
        assert!(env.storage.session("s2").unwrap().is_some());
        assert_eq!(
            db.query_row("SELECT count(*) FROM owner_events", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert!(
            !db.prepare("PRAGMA foreign_key_check")
                .unwrap()
                .exists([])
                .unwrap()
        );
        assert!(
            env.storage
                .prune_threads(&[snapshot], &allowed(&["t000000001"]), i64::MAX, false)
                .unwrap()
                .removed
                .is_empty()
        );
    });
}

// it: revalidates full snapshots and prevents removal of parents with surviving children or open sessions
#[test]
fn prune_revalidates_and_protects_active_families() {
    run(async {
        let env = setup(vec![project()]);
        for id in ["t000000001", "t000000002", "t000000003"] {
            resolved(&env, id);
        }
        let snapshots: Vec<_> = ["t000000001", "t000000002", "t000000003"]
            .map(|id| env.thread(id))
            .into();
        env.storage.kept_retry("t000000001", 1, None).unwrap();
        env.record("t000000004", "p1");
        db(&env)
            .execute(
                "UPDATE threads SET parent='t000000002' WHERE id='t000000004'",
                [],
            )
            .unwrap();
        env.session("open", "t000000003", "worker");
        let result = env
            .storage
            .prune_threads(
                &snapshots,
                &allowed(&["t000000001", "t000000002", "t000000003"]),
                i64::MAX,
                false,
            )
            .unwrap();
        assert!(result.removed.is_empty());
        assert_eq!(
            result.retained["t000000001"],
            "thread changed during inspection"
        );
        assert_eq!(result.retained["t000000002"], "surviving child thread");
        assert_eq!(result.retained["t000000003"], "open session row");
    });
}

// it: protects pending non-FK work including open tickets, starting adoption and source events not yet terminal
#[test]
fn prune_protects_pending_work() {
    run(async {
        for (seed, reason) in [
            (
                "INSERT INTO wakes (key,thread,rule,event,created_at) VALUES ('w','t000000001','resumed','e','2026-01-01')",
                "pending wake",
            ),
            (
                "INSERT INTO questions (id,from_thread,chain,digest,text,options,status,created_at) VALUES ('q','t000000001','q','q','q','[]','open','2026-01-01')",
                "open question",
            ),
            (
                "INSERT INTO asks (id,from_agent,to_agent,chain,stack,request,status,created_at,deadline_at) VALUES ('a','alpha','thread:t000000001','c','[]','q','open','2026-01-01','2026-01-01')",
                "open thread ask",
            ),
            (
                "INSERT INTO owner_events (id,kind,subject,body,thread,created_at) VALUES ('e','thread','t000000001','{}','t000000001','2026-01-01')",
                "open owner event",
            ),
            (
                "INSERT INTO slack_reviews (thread,channel,root_ts,request_ts,repo,number,head,reviewer,own,baseline_review,created_at) VALUES ('t000000001','D','1','1','o/r',1,'h','me',0,0,'2026-01-01')",
                "pending Slack review",
            ),
            (
                "INSERT INTO tickets (id,identifier,team,team_id,project,title,url,state,seen_updated_at,thread,created_at,updated_at) VALUES ('ticket','ENG-1','t','t','p','t','u','stopped','2026-01-01','t000000001','2026-01-01','2026-01-01')",
                "open Linear ticket",
            ),
            (
                "UPDATE threads SET slug='eng-1'; INSERT INTO tickets (id,identifier,team,team_id,project,title,url,state,seen_updated_at,starting_at,created_at,updated_at) VALUES ('ticket','ENG-1','t','t','p','t','u','starting','2026-01-01','2000-01-01','2026-01-01','2026-01-01')",
                "Linear adoption candidate",
            ),
            (
                "UPDATE threads SET decider_at='2026-01-01'",
                "decider owns the thread",
            ),
            (
                "INSERT INTO asks (id,from_agent,to_agent,chain,stack,request,status,created_at,deadline_at) VALUES ('a','alpha','beta','c','[]','q','answered','2026-01-01','2026-01-01'); INSERT INTO source_events (id,source,source_key,generation,text,mode,state,policy_version,created_at) VALUES ('e','owner','k','g','q','auto','observed',1,'2026-01-01'); INSERT INTO source_deliveries VALUES ('e','t000000001','a')",
                "pending source delivery",
            ),
        ] {
            let env = setup(vec![project()]);
            resolved(&env, "t000000001");
            db(&env).execute_batch(seed).unwrap();
            let result = env
                .storage
                .prune_threads(
                    &[env.thread("t000000001")],
                    &allowed(&["t000000001"]),
                    i64::MAX,
                    false,
                )
                .unwrap();
            assert_eq!(result.retained["t000000001"], reason);
        }
    });
}

// it: reassesses stale Git errors against a real linked worktree while protecting dirt, commits and ignored recovery files
#[test]
fn prune_assesses_real_git_and_force_never_removes_files() {
    run(async {
        let repos = repos();
        let dir = format!("{}/work", keep_dir());
        git(
            &repos.clone,
            &["worktree", "add", "-b", "fix/prune", &dir, "HEAD"],
        );
        let env = setup(vec![project()]);
        resolved(&env, "t000000001");
        db(&env).execute("UPDATE threads SET repo=?, dir=?, branch='fix/prune', kept='worktree kept: fatal: this operation must be run in a work tree' WHERE id='t000000001'",params![repos.clone,dir]).unwrap();
        let preview = env
            .threads
            .prune(Some(&json!({"dryRun":true})))
            .await
            .unwrap();
        assert_eq!(preview["wouldRemove"], 1, "{preview}");
        fs::write(format!("{dir}/dirty"), "save me").unwrap();
        let kept = env.threads.prune(Some(&json!({}))).await.unwrap();
        assert_eq!(kept["removed"], 0, "{kept}");
        assert_eq!(kept["threads"][0]["savedWork"], "uncommitted changes");
        let forced = env
            .threads
            .prune(Some(&json!({"force":true})))
            .await
            .unwrap();
        assert_eq!(forced["removed"], 1, "{forced}");
        assert_eq!(
            fs::read_to_string(format!("{dir}/dirty")).unwrap(),
            "save me"
        );
        assert!(
            !git(
                &repos.clone,
                &[
                    "for-each-ref",
                    "--format=%(refname)",
                    "refs/heads/fix/prune"
                ]
            )
            .is_empty()
        );
    });
}

// it: treats bare-linked worktrees as clean, keeps ignored recovery, and refuses parent repository discovery
#[test]
fn prune_checks_bare_worktree_identity_and_ignored_plans() {
    run(async {
        let repos = repos();
        let dir = format!("{}/linked", repos.clone);
        git(
            &repos.origin,
            &["worktree", "add", "-b", "fix/prune", &dir, "HEAD"],
        );
        let env = setup(vec![project()]);
        resolved(&env, "t000000001");
        db(&env).execute("UPDATE threads SET repo=?, dir=?, branch='fix/prune', resolution='merged', resolved_head=? WHERE id='t000000001'",params![repos.origin,dir,git(&dir,&["rev-parse","HEAD"])]).unwrap();
        let clean = env
            .threads
            .prune(Some(&json!({"dryRun":true})))
            .await
            .unwrap();
        assert_eq!(clean["wouldRemove"], 1, "{clean}");
        fs::write(format!("{}/info/exclude", repos.origin), "docs/plan/\n").unwrap();
        fs::create_dir_all(format!("{dir}/docs/plan")).unwrap();
        fs::write(format!("{dir}/docs/plan/20260101-prune.md"), "recovery").unwrap();
        let kept = env
            .threads
            .prune(Some(&json!({"dryRun":true})))
            .await
            .unwrap();
        assert_eq!(kept["wouldRemove"], 0);
        assert_eq!(
            kept["threads"][0]["savedWork"],
            "ignored plan recovery files remain"
        );
        fs::remove_dir_all(format!("{dir}/docs")).unwrap();
        // A missing .git must not bind the parent repository's index to this directory.
        fs::remove_file(format!("{dir}/.git")).unwrap();
        let unknown = env
            .threads
            .prune(Some(&json!({"dryRun":true})))
            .await
            .unwrap();
        assert_eq!(unknown["wouldRemove"], 0, "{unknown}");
        assert!(
            unknown["threads"][0]["savedWork"]
                .as_str()
                .unwrap()
                .starts_with("unknown:")
        );
    });
}

// it: retains plan archives in a bare worktree with a stable reason instead of copying them into its gitdir
#[test]
fn resolving_bare_worktree_keeps_archives_without_a_destination() {
    run(async {
        let repos = repos();
        let dir = format!("{}/linked", keep_dir());
        git(
            &repos.origin,
            &["worktree", "add", "-b", "fix/archive", &dir, "HEAD"],
        );
        fs::write(format!("{}/info/exclude", repos.origin), "docs/plan/\n").unwrap();
        fs::create_dir_all(format!("{dir}/docs/plan")).unwrap();
        fs::write(format!("{dir}/docs/plan/20260101-archive.md"), "recovery").unwrap();
        git(&repos.origin, &["remote", "add", "origin", &repos.seed]);
        fs::write(format!("{dir}.handoff.md"), "Finished.").unwrap();
        let env = setup(vec![project()]);
        env.record("t000000001", "p1");
        db(&env).execute("UPDATE threads SET state='sleeping', repo=?, dir=?, branch='fix/archive' WHERE id='t000000001'",params![repos.origin,dir]).unwrap();
        env.threads
            .resolve(Some(&json!({"id":"t000000001"})))
            .await
            .unwrap();
        let thread = env.thread("t000000001");
        let reason = thread.kept.as_deref().expect("worktree retained");
        if cfg!(any(target_os = "macos", target_os = "linux")) {
            assert!(
                reason.contains("has no destination in bare repo"),
                "{reason}"
            );
            assert!(!fleet::daemon::threads::transient_kept(reason));
        } else {
            // The portable fallback stops before inspecting archive destinations.
            assert_eq!(reason, "worktree kept: contains a mount point");
        }
        assert!(std::path::Path::new(&format!("{dir}/docs/plan/20260101-archive.md")).exists());
        assert!(!std::path::Path::new(&format!("{}/docs", repos.origin)).exists());
    });
}

// it: respects age and open-session guards even with force and exposes a cursor for batches
#[test]
fn prune_force_cannot_override_active_work_and_batches_are_resumable() {
    run(async {
        let env = setup(vec![project()]);
        for n in 0..51 {
            resolved(&env, &format!("t{n:09}"));
        }
        env.session("open", "t000000000", "worker");
        let first = env
            .threads
            .prune(Some(&json!({"dryRun":true,"force":true})))
            .await
            .unwrap();
        assert_eq!(first["remaining"], 1);
        assert_eq!(first["next"], "t000000049");
        assert_eq!(first["threads"][0]["reason"], "open session row");
        let last = env
            .threads
            .prune(Some(&json!({"dryRun":true,"after":first["next"]})))
            .await
            .unwrap();
        assert_eq!(last["threads"].as_array().unwrap().len(), 1);
        assert_eq!(last["remaining"], 0);
        db(&env)
            .execute(
                "UPDATE threads SET resolved_at='bad' WHERE id='t000000050'",
                [],
            )
            .unwrap();
        let unknown = env
            .threads
            .prune(Some(&json!({"force":true,"after":"t000000049"})))
            .await
            .unwrap();
        assert_eq!(unknown["removed"], 0);
        assert_eq!(unknown["threads"][0]["reason"], "unknown resolved_at");
        env.record("t999999999", "p1");
        let sleeping = env
            .threads
            .prune(Some(&json!({"force":true,"after":"t999999998"})))
            .await
            .unwrap();
        assert!(sleeping["threads"].as_array().unwrap().is_empty());
    });
}

// it: distinguishes merged head divergence from non-merged unpushed commits and a missing branch
#[test]
fn prune_protects_local_commits_without_blocking_pushed_owner_branches() {
    run(async {
        let repos = repos();
        git(&repos.clone, &["branch", "fix/prune"]);
        let tip = git(&repos.clone, &["rev-parse", "HEAD"]);
        let env = setup(vec![project()]);
        resolved(&env, "t000000001");
        db(&env).execute("UPDATE threads SET repo=?, branch='fix/prune', resolution='owner' WHERE id='t000000001'",params![repos.clone]).unwrap();
        let clean = env
            .threads
            .prune(Some(&json!({"dryRun":true})))
            .await
            .unwrap();
        assert_eq!(clean["wouldRemove"], 1, "{clean}");
        git(&repos.clone, &["checkout", "fix/prune"]);
        fs::write(format!("{}/two", repos.clone), "two").unwrap();
        git(&repos.clone, &["add", "two"]);
        git(&repos.clone, &["commit", "-m", "two"]);
        let kept = env
            .threads
            .prune(Some(&json!({"dryRun":true})))
            .await
            .unwrap();
        assert_eq!(kept["threads"][0]["savedWork"], "unpushed local commits");
        db(&env)
            .execute(
                "UPDATE threads SET resolution='merged', resolved_head=?",
                [tip],
            )
            .unwrap();
        let merged = env
            .threads
            .prune(Some(&json!({"dryRun":true})))
            .await
            .unwrap();
        assert_eq!(
            merged["threads"][0]["savedWork"],
            "local commits after the PR head"
        );
        db(&env)
            .execute("UPDATE threads SET branch='missing'", [])
            .unwrap();
        let absent = env
            .threads
            .prune(Some(&json!({"dryRun":true})))
            .await
            .unwrap();
        assert_eq!(absent["wouldRemove"], 1, "{absent}");
    });
}

// it: protects a worktree that moved past its recorded pushed branch onto unpushed local commits
#[test]
fn prune_assesses_the_actual_worktree_head_not_only_the_recorded_branch() {
    run(async {
        let repos = repos();
        let dir = format!("{}/work", keep_dir());
        git(
            &repos.clone,
            &["worktree", "add", "-b", "fix/prune", &dir, "HEAD"],
        );
        let resolved_head = git(&dir, &["rev-parse", "HEAD"]);
        git(&repos.clone, &["push", "--quiet", "origin", "fix/prune"]);
        git(&dir, &["checkout", "--quiet", "-b", "local/aside"]);
        fs::write(format!("{dir}/aside"), "save me").unwrap();
        git(&dir, &["add", "aside"]);
        git(&dir, &["commit", "--quiet", "-m", "aside"]);
        let env = setup(vec![project()]);
        resolved(&env, "t000000001");
        db(&env).execute("UPDATE threads SET repo=?, dir=?, branch='fix/prune', resolution='merged', resolved_head=? WHERE id='t000000001'",params![repos.clone,dir,resolved_head]).unwrap();
        let merged = env
            .threads
            .prune(Some(&json!({"dryRun":true})))
            .await
            .unwrap();
        assert_eq!(merged["wouldRemove"], 0, "{merged}");
        assert_eq!(
            merged["threads"][0]["savedWork"],
            "worktree HEAD differs from the resolved PR head"
        );
        db(&env)
            .execute(
                "UPDATE threads SET resolution='owner', resolved_head=NULL",
                [],
            )
            .unwrap();
        let owner = env
            .threads
            .prune(Some(&json!({"dryRun":true})))
            .await
            .unwrap();
        assert_eq!(owner["wouldRemove"], 0, "{owner}");
        assert_eq!(owner["threads"][0]["savedWork"], "unpushed local commits");
        git(&dir, &["push", "--quiet", "origin", "local/aside"]);
        let pushed = env
            .threads
            .prune(Some(&json!({"dryRun":true})))
            .await
            .unwrap();
        assert_eq!(pushed["wouldRemove"], 1, "{pushed}");
    });
}

// it: canonicalizes a symlinked repository path while refusing a symlinked worktree directory
#[test]
fn prune_accepts_a_symlinked_repository_but_not_a_symlinked_worktree() {
    run(async {
        use std::os::unix::fs::symlink;
        let repos = repos();
        let root = keep_dir();
        let dir = format!("{root}/work");
        git(
            &repos.clone,
            &["worktree", "add", "-b", "fix/prune", &dir, "HEAD"],
        );
        git(&repos.clone, &["push", "--quiet", "origin", "fix/prune"]);
        let link = format!("{root}/repo-link");
        symlink(&repos.clone, &link).unwrap();
        let env = setup(vec![project()]);
        resolved(&env, "t000000001");
        db(&env)
            .execute(
                "UPDATE threads SET repo=?, dir=?, branch='fix/prune' WHERE id='t000000001'",
                params![link, dir],
            )
            .unwrap();
        let clean = env
            .threads
            .prune(Some(&json!({"dryRun":true})))
            .await
            .unwrap();
        assert_eq!(clean["wouldRemove"], 1, "{clean}");
        let aliased = format!("{root}/work-link");
        symlink(&dir, &aliased).unwrap();
        db(&env)
            .execute("UPDATE threads SET dir=?", [aliased])
            .unwrap();
        let unknown = env
            .threads
            .prune(Some(&json!({"dryRun":true})))
            .await
            .unwrap();
        assert_eq!(unknown["wouldRemove"], 0, "{unknown}");
        assert_eq!(
            unknown["threads"][0]["savedWork"],
            "unknown: worktree directory is a symlink"
        );
    });
}

// it: drops pruned threads from the board's recent and live listings while kept work stays visible
#[test]
fn prune_updates_board_listings_for_forgotten_threads() {
    run(async {
        let env = setup(vec![project()]);
        resolved(&env, "t000000001");
        resolved(&env, "t000000002");
        db(&env)
            .execute(
                "UPDATE threads SET kept='worktree kept: dirty' WHERE id='t000000002'",
                [],
            )
            .unwrap();
        let ids = |page: fleet::storage::db::Page<fleet::storage::db::ThreadRecord>| {
            page.items
                .into_iter()
                .map(|thread| thread.id)
                .collect::<Vec<_>>()
        };
        let since = OLD;
        assert_eq!(
            ids(env.storage.recent_families(since, 10).unwrap()),
            ["t000000001", "t000000002"]
        );
        assert_eq!(
            ids(env.storage.live_threads(None, 10).unwrap()),
            ["t000000002"]
        );
        let done = env.threads.prune(Some(&json!({}))).await.unwrap();
        assert_eq!(done["removed"], 1, "{done}");
        assert_eq!(
            done["threads"][0]["id"], "t000000001",
            "the thread with recorded saved work must stay{done}"
        );
        assert_eq!(
            ids(env.storage.recent_families(since, 10).unwrap()),
            ["t000000002"]
        );
        assert_eq!(
            ids(env.storage.live_threads(None, 10).unwrap()),
            ["t000000002"]
        );
        assert_eq!(ids(env.storage.kept_threads(10).unwrap()), ["t000000002"]);
    });
}

// it: retains every candidate while a decider run is open, whatever force says
#[test]
fn prune_retains_all_rows_while_a_decider_run_is_open() {
    run(async {
        let env = setup(vec![project()]);
        resolved(&env, "t000000001");
        env.record("t000000002", "p1");
        env.session("s1", "t000000002", "chief-of-staff");
        db(&env)
            .execute("UPDATE sessions SET chain='decider' WHERE id='s1'", [])
            .unwrap();
        let result = env
            .threads
            .prune(Some(&json!({"dryRun":true,"force":true})))
            .await
            .unwrap();
        assert_eq!(result["wouldRemove"], 0, "{result}");
        assert_eq!(result["threads"][0]["reason"], "a decider run is open");
    });
}

// it: deletes terminal FK dependents but preserves live tickets and their resolved descendants
#[test]
fn prune_removes_completed_dependencies_and_preserves_ticket_descendants() {
    run(async {
        let env = setup(vec![project()]);
        for id in ["t000000001", "t000000002", "t000000003"] {
            resolved(&env, id);
        }
        let db = db(&env);
        db.execute_batch("INSERT INTO asks (id,from_agent,to_agent,chain,stack,request,status,created_at,deadline_at) VALUES ('a','alpha','beta','c','[]','q','answered','2026-01-01','2026-01-01'); INSERT INTO source_events (id,source,source_key,generation,text,mode,state,policy_version,created_at) VALUES ('e','owner','k','g','q','auto','done',1,'2026-01-01'); INSERT INTO source_deliveries VALUES ('e','t000000001','a'); INSERT INTO subscriptions VALUES ('t000000001','github','o/r#1',0); INSERT INTO watchdog_reports VALUES ('r','t000000001',0,'2026-01-01'); INSERT INTO wakes (key,thread,rule,event,created_at,started_at) VALUES ('w','t000000001','resumed','e','2026-01-01','2026-01-01'); UPDATE threads SET parent='t000000002' WHERE id='t000000003'; INSERT INTO tickets (id,identifier,team,team_id,project,title,url,state,seen_updated_at,thread,created_at,updated_at) VALUES ('ticket','ENG-1','t','t','p','t','u','started','2026-01-01','t000000002','2026-01-01','2026-01-01')").unwrap();
        let rows = ["t000000001", "t000000002", "t000000003"].map(|id| env.thread(id));
        let done = env
            .storage
            .prune_threads(
                &rows,
                &allowed(&["t000000001", "t000000002", "t000000003"]),
                i64::MAX,
                false,
            )
            .unwrap();
        assert_eq!(done.removed, ["t000000001"]);
        assert_eq!(done.retained["t000000002"], "open Linear ticket");
        assert_eq!(done.retained["t000000003"], "open Linear ticket");
        assert_eq!(
            db.query_row("SELECT count(*) FROM source_deliveries", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(
            db.query_row("SELECT count(*) FROM asks", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert!(
            !db.prepare("PRAGMA foreign_key_check")
                .unwrap()
                .exists([])
                .unwrap()
        );
    });
}

// it: catches files written after the first status and leaves the Git index byte-identical during dry-run
#[test]
fn prune_rechecks_worktree_evidence_before_commit() {
    run(async {
        use std::os::unix::fs::PermissionsExt;
        let repos = repos();
        let root = keep_dir();
        let dir = format!("{root}/linked");
        git(
            &repos.clone,
            &["worktree", "add", "-b", "fix/prune", &dir, "HEAD"],
        );
        let index = git(
            &dir,
            &["rev-parse", "--path-format=absolute", "--git-path", "index"],
        );
        let index_before = fs::read(&index).unwrap();
        let wrapper = format!("{root}/git");
        let dirty = serde_json::to_string(&format!("{dir}/late")).unwrap();
        let program = format!(
            r#"#!/bin/sh
{} "$@"
status=$?
case " $* " in *" for-each-ref "*) printf 'late change' > {dirty} ;; esac
exit $status
"#,
            common::git_path()
        );
        fs::write(&wrapper, program).unwrap();
        fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).unwrap();
        let env = support::setup_with(vec![project()], |deps| deps.git = wrapper);
        resolved(&env, "t000000001");
        db(&env)
            .execute(
                "UPDATE threads SET repo=?,dir=?,branch='fix/prune' WHERE id='t000000001'",
                params![repos.clone, dir],
            )
            .unwrap();
        let result = env
            .threads
            .prune(Some(&json!({"dryRun":true})))
            .await
            .unwrap();
        assert_eq!(result["wouldRemove"], 0, "{result}");
        assert_eq!(
            result["threads"][0]["reason"],
            "saved work changed during inspection"
        );
        assert_eq!(fs::read(index).unwrap(), index_before);
        assert!(env.storage.thread("t000000001").unwrap().is_some());
    });
}

// it: skips a thread held by an in-flight coordinator operation even when its row becomes resolved
#[test]
fn prune_skips_inflight_operations() {
    run(async {
        use fleet::daemon::tasks::{Done, spawn_eager};
        use std::rc::Rc;
        let env = setup(vec![project()]);
        let gate = Done::new();
        *env.panes.start_gate.borrow_mut() = Some(gate.clone());
        let threads = Rc::clone(&env.threads);
        let started = spawn_eager(async move {
            let _ = threads
                .start(&support::owner(), Some(&support::params(&[])))
                .await;
        });
        while env.storage.starting_threads().unwrap().is_empty() {
            tokio::task::yield_now().await;
        }
        let id = env.storage.starting_threads().unwrap()[0].id.clone();
        db(&env)
            .execute(
                "UPDATE threads SET state='resolved',resolution='owner',resolved_at=? WHERE id=?",
                params![OLD, id],
            )
            .unwrap();
        let preview = env
            .threads
            .prune(Some(&json!({"dryRun":true,"force":true})))
            .await
            .unwrap();
        assert_eq!(
            preview["threads"][0]["reason"],
            "thread operation is in progress"
        );
        assert_eq!(preview["wouldRemove"], 0);
        gate.finish();
        started.wait().await;
    });
}

// it: stops assessment within the run budget and cannot force-delete unassessed rows
#[test]
fn prune_bounds_slow_git_assessment() {
    run(async {
        use std::os::unix::fs::PermissionsExt;
        use std::time::Instant;
        let root = keep_dir();
        let wrapper = format!("{root}/git");
        fs::write(&wrapper, "#!/bin/sh\nexec /bin/sleep 10\n").unwrap();
        fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).unwrap();
        let env = support::setup_with(vec![project()], |deps| deps.git = wrapper);
        for n in 0..44 {
            let id = format!("t{n:09}");
            resolved(&env, &id);
            db(&env)
                .execute(
                    "UPDATE threads SET repo='/absent',branch='missing' WHERE id=?",
                    [id],
                )
                .unwrap();
        }
        tokio::time::pause();
        let (budget, wall) = (tokio::time::Instant::now(), Instant::now());
        let result = env
            .threads
            .prune(Some(&json!({"dryRun":true,"force":true})))
            .await
            .unwrap();
        assert!(budget.elapsed().as_secs() < 36, "{result}");
        assert!(wall.elapsed().as_secs() < 36, "{result}");
        assert_eq!(result["wouldRemove"], 0, "{result}");
        assert!(
            result["threads"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["reason"] == "not assessed: time budget exhausted")
        );
        assert_eq!(env.storage.thread_prune_page("", 50).unwrap().0.len(), 44);
    });
}

#[test]
fn prune_runs_no_repo_command() {
    run(async {
        use std::path::Path;
        use std::process::Command;

        let markers = Path::new(&keep_dir()).join("markers");
        fs::create_dir_all(&markers).unwrap();
        let r = repos();
        let dir = format!("{}/wt", keep_dir());
        git(
            &r.clone,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                "fix/prune-cmd",
                &dir,
                "main",
            ],
        );
        fs::write(format!("{dir}/.gitattributes"), "one filter=c1\n").unwrap();
        git(&dir, &["add", ".gitattributes"]);
        git(&dir, &["commit", "--quiet", "-m", "attr"]);
        git(&dir, &["push", "--quiet", "origin", "HEAD:fix/prune-cmd"]);
        let head = git(&dir, &["rev-parse", "HEAD"]);
        git(
            &r.clone,
            &[
                "config",
                "filter.c1.clean",
                &format!("sh -c 'touch {} && cat'", markers.join("clean").display()),
            ],
        );
        assert!(
            Command::new("touch")
                .args(["-t", "203001010000", &format!("{dir}/one")])
                .status()
                .unwrap()
                .success()
        );
        let env = setup(vec![project()]);
        resolved(&env, "t000000001");
        db(&env)
            .execute(
                "UPDATE threads SET repo=?, dir=?, branch='fix/prune-cmd', resolution='merged', resolved_head=? WHERE id='t000000001'",
                params![r.clone, dir, head],
            )
            .unwrap();
        let result = env
            .threads
            .prune(Some(&json!({"dryRun": true})))
            .await
            .unwrap();
        assert_eq!(result["wouldRemove"], 1, "{result}");
        assert!(
            !markers.join("clean").exists(),
            "repo command ran during prune"
        );
    });
}

#[test]
fn prune_handles_sparse_checkout_clean_and_dirty_outside_cone() {
    run(async {
        let r = repos();
        fs::create_dir_all(format!("{}/a", r.seed)).unwrap();
        fs::create_dir_all(format!("{}/b", r.seed)).unwrap();
        fs::write(format!("{}/a/in.txt", r.seed), "in\n").unwrap();
        fs::write(format!("{}/b/out.txt", r.seed), "out\n").unwrap();
        git(&r.seed, &["add", "."]);
        git(&r.seed, &["commit", "--quiet", "-m", "dirs"]);
        git(&r.seed, &["push", "--quiet", "origin", "HEAD:main"]);
        git(&r.clone, &["pull", "--quiet", "--ff-only"]);

        let dir = format!("{}/wt", keep_dir());
        git(
            &r.clone,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                "fix/sparse",
                &dir,
                "main",
            ],
        );
        git(
            &dir,
            &["sparse-checkout", "set", "--cone", "--sparse-index", "a"],
        );
        git(&dir, &["push", "--quiet", "origin", "HEAD:fix/sparse"]);
        let head = git(&dir, &["rev-parse", "HEAD"]);

        let env = setup(vec![project()]);
        resolved(&env, "t000000001");
        db(&env)
            .execute(
                "UPDATE threads SET repo=?, dir=?, branch='fix/sparse', resolution='merged', resolved_head=? WHERE id='t000000001'",
                params![r.clone, dir, head],
            )
            .unwrap();
        let clean = env
            .threads
            .prune(Some(&json!({"dryRun": true})))
            .await
            .unwrap();
        assert_eq!(clean["wouldRemove"], 1, "{clean}");

        fs::create_dir_all(format!("{dir}/b")).unwrap();
        fs::write(format!("{dir}/b/draft.txt"), "local\n").unwrap();
        let dirty = env
            .threads
            .prune(Some(&json!({"dryRun": true})))
            .await
            .unwrap();
        assert_eq!(dirty["wouldRemove"], 0, "{dirty}");
        assert_eq!(dirty["threads"][0]["savedWork"], "uncommitted changes");
    });
}
