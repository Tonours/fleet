mod common;
#[path = "common/threads.rs"]
mod support;

use common::support::{Setup, call, run};
use fleet::daemon::daemon::start_daemon;
use fleet::daemon::routing::{owner_reply, recall, source_id, steer, subscription};
use fleet::peer::caller::Caller;
use fleet::storage::db::{
    MIGRATIONS, NewThread, PaneFields, SCHEMA_VERSION, Storage, ThreadFields, ThreadState,
};
use fleet::time::{iso_string, now_ms};
use rusqlite::Connection;
use serde_json::json;

fn thread(db: &Storage, id: &str, state: ThreadState, parent: Option<&str>) {
    db.record_thread(&NewThread {
        id: id.into(),
        project: "p1".into(),
        slug: id.into(),
        repo: None,
        dir: format!("/tmp/{id}"),
        task: "Test".into(),
        created_by: "owner".into(),
        kind: None,
        parent: parent.map(str::to_string),
        model: None,
        effort: None,
        harness: None,
        profile: None,
        done_when: None,
    })
    .expect("thread");
    db.set_thread_state(id, state, &ThreadFields::default())
        .expect("state");
}

#[test]
fn subscriptions_deliver_many_to_many_once_and_handback_survives_rotation_and_reopen() {
    let dir = common::temp_dir();
    let path = dir.path().join("fleet.sqlite");
    let db = Storage::open(&path).expect("open");
    for id in ["t1", "t2"] {
        thread(&db, id, ThreadState::Working, None);
    }
    for (id, key) in [
        ("t1", "D01234567:1.0"),
        ("t2", "D01234567:1.0"),
        ("t1", "D01234567:2.0"),
    ] {
        subscription(
            &db,
            &Caller::Owner,
            Some(&json!({"id":id,"source":"slack","key":key})),
            true,
        )
        .expect("follow");
    }
    let at = iso_string(now_ms());
    assert_eq!(
        owner_reply(&db, "D01234567", "1.0", "3.0", "New direction", None, &at).expect("reply"),
        2
    );
    owner_reply(&db, "D01234567", "1.0", "3.0", "New direction", None, &at).expect("duplicate");
    assert_eq!(db.thread_asks(&at).expect("asks").len(), 2);
    let event = source_id("slack", "D01234567:1.0", "3.0");
    assert_eq!(db.source_links(Some(&event), None).expect("links").len(), 2);
    subscription(
        &db,
        &Caller::Owner,
        Some(&json!({"id":"t1","source":"slack","key":"D01234567:1.0"})),
        false,
    )
    .expect("handback");
    let (run, _) = db.begin_run(123).expect("run");
    db.begin_session(
        "rotated",
        run.id,
        "claude",
        Some(&PaneFields {
            agent_name: "t1".into(),
            cwd: "/tmp".into(),
            thread: Some("t1".into()),
        }),
        None,
        None,
        None,
    )
    .expect("rotation session");
    db.set_thread_state(
        "t1",
        ThreadState::Working,
        &ThreadFields {
            session_id: Some("rotated".into()),
            error: None,
        },
    )
    .expect("rotation");
    // Session ID is deliberately not part of the subscription identity.
    db.close().expect("close");
    let db = Storage::open(&path).expect("reopen");
    assert_eq!(
        db.subscribers("slack", "D01234567:1.0", Some("t1"))
            .expect("subs"),
        vec!["t2"]
    );
    assert_eq!(
        db.subscribers("slack", "D01234567:2.0", None)
            .expect("subs"),
        vec!["t1"]
    );
    db.set_thread_state("t2", ThreadState::Resolved, &ThreadFields::default())
        .expect("resolve");
    assert!(
        db.subscribers("slack", "D01234567:1.0", Some("t2"))
            .expect("subs")
            .is_empty()
    );
}

#[test]
fn owner_inputs_are_durable_under_pause_and_recall_preserves_event_thread_session_links() {
    let dir = common::temp_dir();
    let db = Storage::open(dir.path().join("fleet.sqlite")).expect("open");
    thread(&db, "t1", ThreadState::Sleeping, None);
    db.set_paused(true).expect("pause");
    let sent = steer(
        &db,
        &Caller::Owner,
        Some(&json!({"id":"t1","request":"Investigate the failure"})),
    )
    .expect("steer while paused");
    let recalled = recall(&db, &Caller::Owner, Some(&json!({"event":sent["event"]})))
        .expect("recall")
        .expect("event");
    assert_eq!(recalled["links"][0]["thread"], "t1");
    assert_eq!(
        db.thread_asks("2099-01-01T00:00:00.000Z")
            .expect("asks")
            .len(),
        1
    );
    assert!(recall(&db, &Caller::Owner, Some(&json!({"event":"unknown"}))).is_err());
    assert!(
        recall(
            &db,
            &Caller::Owner,
            Some(&json!({"event":sent["event"],"thread":"t1"}))
        )
        .is_err()
    );
    assert!(
        steer(
            &db,
            &Caller::Unknown {
                reason: "unknown".into()
            },
            Some(&json!({"id":"t1","request":"x"}))
        )
        .is_err()
    );
}

#[test]
fn subscription_authority_is_bound_to_current_session_and_coordinators_own_workers() {
    let dir = common::temp_dir();
    let db = Storage::open(dir.path().join("fleet.sqlite")).expect("open");
    let (run, _) = db.begin_run(123).expect("run");
    thread(&db, "c", ThreadState::Working, None);
    thread(&db, "t1", ThreadState::Working, Some("c"));
    thread(&db, "other", ThreadState::Working, None);
    for (session, id) in [("s-c", "c"), ("s-t1", "t1"), ("s-old", "t1")] {
        db.begin_session(
            session,
            run.id,
            "claude",
            Some(&PaneFields {
                agent_name: id.into(),
                cwd: "/tmp".into(),
                thread: Some(id.into()),
            }),
            None,
            None,
            None,
        )
        .expect("session");
    }
    db.set_thread_state(
        "c",
        ThreadState::Working,
        &ThreadFields {
            session_id: Some("s-c".into()),
            error: None,
        },
    )
    .expect("current");
    db.set_thread_state(
        "t1",
        ThreadState::Working,
        &ThreadFields {
            session_id: Some("s-t1".into()),
            error: None,
        },
    )
    .expect("current");
    let params = json!({"id":"t1","source":"github","key":"o/r#1"});
    for session in ["s-c", "s-t1"] {
        subscription(
            &db,
            &Caller::Session {
                session_id: session.into(),
            },
            Some(&params),
            true,
        )
        .expect("authorized");
    }
    assert!(
        subscription(
            &db,
            &Caller::Session {
                session_id: "s-old".into()
            },
            Some(&params),
            false
        )
        .is_err()
    );
    assert!(
        subscription(
            &db,
            &Caller::Session {
                session_id: "s-c".into()
            },
            Some(&json!({"id":"other","source":"github","key":"o/r#1"})),
            true
        )
        .is_err()
    );
    assert!(
        subscription(
            &db,
            &Caller::Owner,
            Some(&json!({"id":"t1","source":"unknown","key":"x"})),
            true
        )
        .is_err()
    );
}

#[test]
fn read_only_open_sees_wal_refuses_writes_and_mismatched_or_missing_schema() {
    let dir = common::temp_dir();
    let path = dir.path().join("fleet.sqlite");
    assert!(Storage::open_read_only(&path).is_err());
    assert!(!path.exists());
    let db = Storage::open(&path).expect("open");
    thread(&db, "t1", ThreadState::Sleeping, None);
    let before = std::fs::read(&path).expect("bytes");
    let reader = Storage::open_read_only(&path).expect("read-only live WAL");
    assert!(reader.thread("t1").expect("thread").is_some());
    assert!(reader.set_paused(true).is_err());
    assert_eq!(std::fs::read(&path).expect("bytes"), before);
    reader.close().expect("close");
    db.close().expect("close");
    // Cleanly checkpointed DBs remain readable without sidecars; never use immutable=1.
    let reader = Storage::open_read_only(&path).expect("checkpointed read-only");
    reader.close().expect("close");
    let raw = Connection::open(&path).expect("raw");
    for version in [SCHEMA_VERSION - 1, SCHEMA_VERSION + 1] {
        raw.pragma_update(None, "user_version", version)
            .expect("version");
        assert!(
            Storage::open_read_only(&path)
                .expect_err("version skew")
                .to_string()
                .contains("upgrade the daemon and watchdog together")
        );
    }
}

#[test]
fn upgrades_populated_v36_and_preserves_existing_asks_and_session_pruning() {
    let dir = common::temp_dir();
    let path = dir.path().join("fleet.sqlite");
    let conn = Connection::open(&path).expect("raw");
    for sql in MIGRATIONS.iter().take(36) {
        conn.execute_batch(sql).expect("migration");
    }
    conn.pragma_update(None, "user_version", 36)
        .expect("version");
    conn.execute_batch("INSERT INTO daemon_runs(id,pid,started_at) VALUES (1,123,'2020-01-01T00:00:00.000Z'); INSERT INTO sessions(id,run_id,harness,kind,started_at) VALUES ('s1',1,'claude','one-shot','2020-01-01T00:00:00.000Z'); INSERT INTO asks(id,from_agent,to_agent,chain,stack,request,session_id,status,created_at,deadline_at) VALUES ('a1','chief','other','c','[]','old','s1','open','2020-01-01T00:00:00.000Z','9999-01-01T00:00:00.000Z')").expect("populate");
    drop(conn);
    let db = Storage::open(&path).expect("upgrade");
    assert_eq!(db.ask("a1").expect("ask").expect("row").request, "old");
    thread(&db, "t1", ThreadState::Sleeping, None);
    steer(
        &db,
        &Caller::Owner,
        Some(&json!({"id":"t1","request":"New"})),
    )
    .expect("nullable owner input");
    db.prune("2021-01-01T00:00:00.000Z").expect("prune");
    let raw = Connection::open(&path).expect("raw");
    assert_eq!(
        raw.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r
            .get::<_, i64>(
            0
        ))
        .expect("fk"),
        0
    );
}

#[test]
fn isolated_socket_exposes_subscription_steering_and_recall_methods() {
    run(async {
        let setup = Setup::new();
        let daemon = start_daemon(setup.options()).await.expect("start");
        let writer = Storage::open(setup.data_dir().join("fleet.sqlite")).expect("fixture writer");
        thread(&writer, "t1", ThreadState::Sleeping, None);
        let run = writer.latest_run().expect("run").expect("latest");
        writer
            .begin_session(
                "recipient-history",
                run.id,
                "claude",
                Some(&PaneFields {
                    agent_name: "worker".into(),
                    cwd: "/tmp/t1".into(),
                    thread: Some("t1".into()),
                }),
                None,
                None,
                None,
            )
            .expect("recipient session provenance");
        writer
            .begin_session("foreign-reader", run.id, "claude", None, None, None, None)
            .expect("unattributed reader");
        for method in ["thread-follow", "thread-handback"] {
            let response=call(&daemon.socket_path,json!({"id":1,"method":method,"params":{"id":"t1","source":"slack","key":"D01234567:1.0"}})).await;
            assert_eq!(response["ok"], true, "{response}");
        }
        let sent = call(
            &daemon.socket_path,
            json!({"id":2,"method":"thread-steer","params":{"id":"t1","request":"Please inspect"}}),
        )
        .await;
        assert_eq!(sent["ok"], true, "{sent}");
        let context = call(
            &daemon.socket_path,
            json!({"id":3,"method":"context","params":{"thread":"t1"}}),
        )
        .await;
        assert_eq!(context["ok"], true, "{context}");
        let event = sent["result"]["event"]
            .as_str()
            .expect("steer event")
            .to_string();
        let by_event = call(
            &daemon.socket_path,
            json!({"id":4,"method":"context","params":{"event":event}}),
        )
        .await;
        assert_eq!(by_event["ok"], true, "{by_event}");
        assert_eq!(by_event["result"]["event"]["id"], event);
        assert_eq!(by_event["result"]["links"][0]["thread"], "t1");
        assert_eq!(
            by_event["result"]["sessions"][0]["sessions"][0]["id"],
            "recipient-history"
        );
        assert!(
            recall(
                &writer,
                &Caller::Session {
                    session_id: "foreign-reader".into()
                },
                Some(&json!({"event":event}))
            )
            .is_err(),
            "a valid unrelated one-shot must not read the event"
        );
        let key = format!("o/r:ci:{}", "f".repeat(40));
        let generation = "ahead:ci:fixture";
        let shadow_event = source_id("github", &key, generation);
        let at = iso_string(now_ms());
        let shadow = fleet::storage::db::AheadJob {
            id: "ahead-fixture".into(),
            event: shadow_event.clone(),
            repo: "o/r".into(),
            key: key.clone(),
            kind: "ci".into(),
            number: 1,
            base: "f".repeat(40),
            base_branch: "main".into(),
            rule_hash: "fixture".into(),
            state: "observed".into(),
            phase: "admitted".into(),
            candidate: None,
            gitdir: None,
            session_id: None,
            url: None,
            note: None,
            created_at: at.clone(),
            updated_at: at.clone(),
        };
        writer
            .record_ahead(
                &shadow,
                &fleet::storage::db::SourceEvent {
                    id: shadow_event.clone(),
                    source: "github".into(),
                    key,
                    generation: generation.into(),
                    text: "shadow provenance".into(),
                    mode: "observe".into(),
                    state: "observed".into(),
                    policy_version: 1,
                    created_at: at,
                    decision: Some(json!({"ahead":shadow.id}).to_string()),
                },
            )
            .expect("persisted shadow receipt");
        assert!(
            recall(
                &writer,
                &Caller::Session {
                    session_id: "foreign-reader".into()
                },
                Some(&json!({"event":shadow_event}))
            )
            .is_err()
        );
        for (event, is_shadow) in [(event, false), (shadow_event, true)] {
            let socket = daemon.socket_path.clone();
            let printed = tokio::task::spawn_blocking(move || {
                std::process::Command::new(env!("CARGO_BIN_EXE_fleet"))
                    .args(["context", "--event", &event])
                    .env("FLEET_SOCKET", socket)
                    .output()
                    .expect("real context CLI")
            })
            .await
            .expect("join CLI");
            assert!(
                printed.status.success(),
                "{}",
                String::from_utf8_lossy(&printed.stderr)
            );
            let cli: serde_json::Value = serde_json::from_slice(&printed.stdout).expect("CLI JSON");
            if is_shadow {
                assert_eq!(cli["ahead"]["id"], "ahead-fixture");
                assert_eq!(cli["ahead"]["state"], "observed");
            } else {
                assert_eq!(cli["links"][0]["thread"], "t1");
                assert_eq!(cli["sessions"][0]["sessions"][0]["id"], "recipient-history");
            }
        }
        daemon.stop().await.expect("stop");
    });
}

#[test]
fn index_references_recover_exact_originals_as_chief_and_coordinator() {
    run(async {
        use fleet::daemon::asks::{AsksOptions, create_asks};
        use fleet::daemon::coordination_context::handoff_index as index;
        use std::cell::RefCell;
        use std::rc::Rc;
        let holder = Rc::new(RefCell::new(None));
        let env = support::setup_with(vec![support::project()], |deps| {
            *holder.borrow_mut() = Some(create_asks(AsksOptions::new(
                Rc::clone(&deps.storage),
                deps.fleet.clone(),
            )));
        });
        let asks = holder.borrow().as_ref().unwrap().clone();
        let coordinator = env
            .threads
            .start(&Caller::Owner, Some(&support::params(&[])))
            .await
            .unwrap()
            .thread;
        let coordinator_session = env.thread(&coordinator).session_id.unwrap();
        thread(
            &env.storage,
            "private-child",
            ThreadState::Working,
            Some(&coordinator),
        );
        let diagnostic = "EXACT DIAGNOSTIC 界".repeat(200);
        env.storage
            .set_thread_state(
                "private-child",
                ThreadState::Failed,
                &ThreadFields {
                    error: Some(diagnostic.clone()),
                    ..ThreadFields::default()
                },
            )
            .unwrap();
        for (id, agent) in [
            ("chief-reader", Some("chief-of-staff")),
            ("foreign-reader", None),
        ] {
            env.storage
                .begin_session(
                    id,
                    env.run_id,
                    "claude",
                    Some(&PaneFields {
                        agent_name: id.into(),
                        cwd: env.dir.clone(),
                        thread: None,
                    }),
                    agent,
                    None,
                    None,
                )
                .unwrap();
        }
        steer(
            &env.storage,
            &Caller::Owner,
            Some(&json!({"id":coordinator,"request":"OWNER ORIGINAL 界".repeat(200)})),
        )
        .unwrap();
        for session in ["chief-reader", coordinator_session.as_str()] {
            let caller = Caller::Session {
                session_id: session.into(),
            };
            let full = asks.context(&caller, None).unwrap();
            let compact = index(&full);
            let ask = compact["asks"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a.get("contextOmitted").is_some())
                .unwrap();
            let read = &ask["contextOmitted"]["read"];
            let original = asks.ask_result_by(&caller, Some(&read["params"])).unwrap();
            assert_eq!(original.request, "OWNER ORIGINAL 界".repeat(200));
            assert!(
                asks.ask_result_by(
                    &Caller::Session {
                        session_id: "foreign-reader".into()
                    },
                    Some(&read["params"])
                )
                .is_err()
            );
            let entry = compact["threads"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["id"] == "private-child")
                .unwrap();
            let recovered = asks
                .context(&caller, Some(&entry["contextOmitted"]["read"]["params"]))
                .unwrap();
            assert_eq!(recovered["threads"], full["threads"]);
        }
        let other = env
            .threads
            .start(
                &Caller::Owner,
                Some(&support::params(&[("slug", json!("other-coordinator"))])),
            )
            .await
            .unwrap()
            .thread;
        let unrelated = support::as_session(&env.thread(&other).session_id.unwrap());
        assert!(
            recall(
                &env.storage,
                &unrelated,
                Some(&json!({"thread":"private-child"}))
            )
            .is_err()
        );
        let compact = index(&asks.context(&unrelated, None).unwrap());
        let item = compact["threads"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == "private-child")
            .unwrap();
        let full = asks
            .context(&unrelated, Some(&item["contextOmitted"]["read"]["params"]))
            .unwrap();
        assert!(
            full["threads"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["id"] == "private-child" && t["error"] == diagnostic)
        );
        let foreign = Caller::Session {
            session_id: "foreign-reader".into(),
        };
        assert!(
            recall(
                &env.storage,
                &foreign,
                Some(&json!({"thread":"private-child"}))
            )
            .is_err()
        );
    });
}

#[test]
fn socket_context_index_is_explicit_and_rejects_invalid_selectors() {
    run(async {
        let setup = Setup::new();
        let daemon = start_daemon(setup.options()).await.unwrap();
        let writer = Storage::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        thread(&writer, "failed", ThreadState::Failed, None);
        writer
            .set_thread_state(
                "failed",
                ThreadState::Failed,
                &ThreadFields {
                    error: Some("DIAGNOSTIC".repeat(500)),
                    ..ThreadFields::default()
                },
            )
            .unwrap();
        let full = call(
            &daemon.socket_path,
            json!({"id":1,"method":"context","params":{}}),
        )
        .await;
        let compact = call(
            &daemon.socket_path,
            json!({"id":2,"method":"context","params":{"index":true}}),
        )
        .await;
        assert_eq!(compact["ok"], true, "{compact}");
        assert!(full["result"]["threads"][0]["error"].is_string());
        assert_eq!(compact["result"]["threads"], json!([]));
        assert_eq!(
            compact["result"]["threadStubs"][0]["ids"],
            json!(["failed"])
        );
        let recovered = call(
            &daemon.socket_path,
            json!({"id":3,"method":"context","params":{"ids":"failed"}}),
        )
        .await;
        assert_eq!(recovered["result"]["threads"], full["result"]["threads"]);
        assert!(recovered["result"]["threads"][0].get("pane").is_some());
        for params in [
            json!({"index":"true"}),
            json!({"index":true,"thread":"failed"}),
            json!({"index":true,"event":"missing"}),
            json!({"index":false,"event":"missing"}),
            json!({"index":true,"project":"missing"}),
            json!({"ids":["failed"]}),
            json!({"ids":"failed","memory":false}),
            json!({"ids":"failed","question":null}),
        ] {
            let result = call(
                &daemon.socket_path,
                json!({"id":3,"method":"context","params":params}),
            )
            .await;
            assert_eq!(result["ok"], false, "{result}");
        }
        daemon.stop().await.unwrap();
    });
}

#[test]
fn ticket_and_review_references_read_current_state_even_after_project_removal() {
    run(async {
        use fleet::daemon::asks::{AsksOptions, create_asks};
        use fleet::daemon::coordination_context::handoff_index as index;
        use fleet::storage::db::{
            NewReview, NewTicket, ReviewPatch, ReviewState, TicketPatch, TicketState,
        };
        use std::cell::RefCell;
        use std::rc::Rc;
        let holder = Rc::new(RefCell::new(None));
        let env = support::setup_with(vec![support::project()], |deps| {
            let mut options = AsksOptions::new(Rc::clone(&deps.storage), deps.fleet.clone());
            let storage = Rc::clone(&deps.storage);
            options.pr_reviews = Some(Rc::new(move || {
                Some(storage.reviews_in(&[ReviewState::Waiting], 20).unwrap())
            }));
            *holder.borrow_mut() = Some(create_asks(options));
        });
        let asks = holder.borrow().as_ref().unwrap().clone();
        env.storage
            .begin_session(
                "chief",
                env.run_id,
                "claude",
                Some(&PaneFields {
                    agent_name: "chief".into(),
                    cwd: env.dir.clone(),
                    thread: None,
                }),
                Some("chief-of-staff"),
                None,
                None,
            )
            .unwrap();
        let caller = Caller::Session {
            session_id: "chief".into(),
        };
        let at = iso_string(now_ms());
        let old_note = "OLD DIAGNOSTIC 界".repeat(300);
        env.storage
            .record_ticket(&NewTicket {
                id: "ticket".into(),
                identifier: "ENG-1".into(),
                team: "ENG".into(),
                team_id: "team".into(),
                project: "removed".into(),
                title: "Retained ticket".into(),
                url: "https://linear.app/issue/ENG-1".into(),
                state: TicketState::Waiting,
                seen_updated_at: at.clone(),
                note: Some(old_note.clone()),
                created_at: at.clone(),
            })
            .unwrap();
        let triage = json!({"tier":"standard","security":false,"axes":{"requirements":0.9,"repo":0.8,"scope":0.7},"repo":"a/b","slug":"work","type":"fix","reason":"clear"});
        env.storage
            .set_ticket(
                "ticket",
                &TicketPatch {
                    triage: Some(Some(triage.to_string())),
                    ..TicketPatch::default()
                },
                &at,
            )
            .unwrap();
        env.storage
            .record_review(&NewReview {
                id: "review".into(),
                repo: "a/b".into(),
                number: 1,
                head: "abc".into(),
                url: "https://github.com/a/b/pull/1".into(),
                title: "Review".into(),
                author: None,
                state: ReviewState::Waiting,
                note: Some(old_note.clone()),
                seen_at: at.clone(),
                ended_at: None,
            })
            .unwrap();
        let full = asks.context(&caller, None).unwrap();
        let compact = index(&full);
        assert!(
            asks.context(&caller, Some(&json!({"project":"removed"})))
                .is_err()
        );
        for (collection, field) in [("tickets", "identifier"), ("prReviews", "id")] {
            let item = &compact[collection][0];
            let recovered = asks
                .context(&caller, Some(&item["contextOmitted"]["read"]["params"]))
                .unwrap();
            assert_eq!(item["contextOmitted"]["freshness"], "current");
            assert_eq!(item["contextOmitted"]["read"]["params"], json!({}));
            let record = recovered[collection]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry[field] == item[field])
                .unwrap();
            assert_eq!(record["note"], old_note);
        }
        assert_eq!(compact["tickets"][0]["axes"], full["tickets"][0]["axes"]);
        env.storage
            .set_ticket(
                "ticket",
                &TicketPatch {
                    note: Some(Some("CURRENT TICKET".into())),
                    ..TicketPatch::default()
                },
                &at,
            )
            .unwrap();
        env.storage
            .set_review(
                "review",
                &ReviewPatch {
                    note: Some(Some("CURRENT REVIEW".into())),
                    ..ReviewPatch::default()
                },
            )
            .unwrap();
        let now = asks
            .context(
                &caller,
                Some(&compact["tickets"][0]["contextOmitted"]["read"]["params"]),
            )
            .unwrap();
        assert_eq!(now["tickets"][0]["note"], "CURRENT TICKET");
        assert_eq!(now["prReviews"][0]["note"], "CURRENT REVIEW");
    });
}

#[test]
fn source_recall_and_ask_reads_are_private_to_recipients_and_controllers() {
    let dir = common::temp_dir();
    let db = std::rc::Rc::new(Storage::open(dir.path().join("fleet.sqlite")).expect("db"));
    let (run, _) = db.begin_run(123).expect("run");
    for id in ["t1", "t2"] {
        thread(&db, id, ThreadState::Working, None);
    }
    for (sid, thread_id, agent) in [
        ("s1", Some("t1"), None),
        ("s2", Some("t2"), None),
        ("tainted", None, None),
        ("chief", None, Some("chief-of-staff")),
    ] {
        db.begin_session(
            sid,
            run.id,
            "claude",
            thread_id
                .map(|id| PaneFields {
                    agent_name: id.into(),
                    cwd: "/tmp".into(),
                    thread: Some(id.into()),
                })
                .as_ref(),
            agent,
            None,
            None,
        )
        .expect("session");
        if let Some(id) = thread_id {
            db.set_thread_state(
                id,
                ThreadState::Working,
                &ThreadFields {
                    session_id: Some(sid.into()),
                    error: None,
                },
            )
            .expect("current");
        }
    }
    assert!(
        steer(
            &db,
            &Caller::Session {
                session_id: "s1".into()
            },
            Some(&json!({"id":"t1","request":"x"})),
        )
        .is_err(),
        "even the current worker cannot impersonate owner steering"
    );
    db.begin_session(
        "chief-pane",
        run.id,
        "claude",
        Some(&PaneFields {
            agent_name: "chief-of-staff".into(),
            cwd: "/tmp".into(),
            thread: None,
        }),
        Some("chief-of-staff"),
        None,
        None,
    )
    .expect("chief pane");
    let chief = |session_id: &str| Caller::Session {
        session_id: session_id.into(),
    };
    assert!(
        steer(
            &db,
            &chief("chief"),
            Some(&json!({"id":"t1","request":"x"})),
        )
        .expect_err("a chief one-shot reads colleagues' text")
        .message()
        .contains("steers it; ask with `fleet question`")
    );
    assert!(
        steer(
            &db,
            &Caller::Unknown {
                reason: "test".into()
            },
            Some(&json!({"id":"t1","request":"x"})),
        )
        .expect_err("an unverified caller steers nothing")
        .message()
        .ends_with("steers it"),
        "an unverified caller may not run `fleet question`"
    );
    steer(
        &db,
        &chief("chief-pane"),
        Some(&json!({"id":"t1","request":"From the chief pane"})),
    )
    .expect("the chief pane steers as the owner");
    let event = steer(
        &db,
        &Caller::Owner,
        Some(&json!({"id":"t1","request":"PRIVATE_OWNER_CANARY"})),
    )
    .expect("owner");
    let eid = event["event"].as_str().expect("event");
    let ask = db.source_links(Some(eid), None).expect("links")[0]["ask"]
        .as_str()
        .expect("ask")
        .to_string();
    let asks = fleet::daemon::asks::create_asks(fleet::daemon::asks::AsksOptions::new(
        std::rc::Rc::clone(&db),
        fleet::config::schema::FleetSpec {
            timezone: "UTC".into(),
            agents: vec![],
            projects: vec![].into(),
        },
    ));
    for sid in ["tainted", "s2"] {
        let caller = Caller::Session {
            session_id: sid.into(),
        };
        assert!(recall(&db, &caller, Some(&json!({"event":eid}))).is_err());
        assert!(recall(&db, &caller, Some(&json!({"thread":"t1"}))).is_err());
        assert!(
            asks.ask_result_by(&caller, Some(&json!({"id":ask})))
                .is_err()
        );
        assert!(
            !asks
                .context(&caller, None)
                .expect("context")
                .to_string()
                .contains("PRIVATE_OWNER_CANARY")
        );
    }
    for caller in [
        Caller::Owner,
        Caller::Session {
            session_id: "s1".into(),
        },
        Caller::Session {
            session_id: "chief".into(),
        },
    ] {
        assert!(
            recall(&db, &caller, Some(&json!({"event":eid})))
                .expect("allowed")
                .expect("event")
                .to_string()
                .contains("PRIVATE_OWNER_CANARY")
        );
        assert_eq!(
            asks.ask_result_by(&caller, Some(&json!({"id":ask})))
                .expect("allowed")
                .request,
            "PRIVATE_OWNER_CANARY"
        );
    }
}

#[test]
fn slack_subscription_keys_are_bound_to_the_thread_and_chief_roots_require_owner_consent() {
    let dir = common::temp_dir();
    let db = Storage::open(dir.path().join("fleet.sqlite")).expect("db");
    let (run, _) = db.begin_run(123).expect("run");
    thread(&db, "c", ThreadState::Working, None);
    thread(&db, "w", ThreadState::Working, Some("c"));
    thread(&db, "other", ThreadState::Working, None);
    db.begin_session(
        "sw",
        run.id,
        "claude",
        Some(&PaneFields {
            agent_name: "w".into(),
            cwd: "/tmp".into(),
            thread: Some("w".into()),
        }),
        None,
        None,
        None,
    )
    .expect("session");
    db.set_thread_state(
        "w",
        ThreadState::Working,
        &ThreadFields {
            session_id: Some("sw".into()),
            error: None,
        },
    )
    .expect("current");
    let caller = Caller::Session {
        session_id: "sw".into(),
    };
    let params = json!({"id":"w","source":"slack","key":"D01234567:100.1"});
    assert!(subscription(&db, &caller, Some(&params), true).is_err());
    db.insert_slack_post(&fleet::storage::db::NewSlackPost {
        channel: "D01234567".into(),
        ts: "100.1".into(),
        kind: fleet::storage::db::SlackKind::Ready,
        item: "other:1".into(),
        thread: Some("other".into()),
        generation: "head".into(),
        posted_at: iso_string(now_ms()),
    })
    .expect("other post");
    assert!(subscription(&db, &caller, Some(&params), true).is_err());
    db.insert_slack_post(&fleet::storage::db::NewSlackPost {
        channel: "D01234567".into(),
        ts: "200.1".into(),
        kind: fleet::storage::db::SlackKind::Ready,
        item: "w:1".into(),
        thread: Some("w".into()),
        generation: "head".into(),
        posted_at: iso_string(now_ms()),
    })
    .expect("own post");
    subscription(
        &db,
        &caller,
        Some(&json!({"id":"w","source":"slack","key":"D01234567:200.1"})),
        true,
    )
    .expect("own post allowed");
    db.insert_slack_inbox(&fleet::storage::db::SlackInboxRow {
        channel: "D01234567".into(),
        ts: "300.1".into(),
        thread_ts: None,
        kind: fleet::storage::db::SlackInboxKind::Chief,
        target: None,
        text: "Chief request".into(),
        state: fleet::storage::db::SlackInboxState::Done,
        created_at: iso_string(now_ms()),
    })
    .expect("chief root");
    let chief_params = json!({"id":"w","source":"slack","key":"D01234567:300.1"});
    assert!(subscription(&db, &caller, Some(&chief_params), true).is_err());
    subscription(&db, &Caller::Owner, Some(&chief_params), true).expect("owner consent");
    db.begin_session(
        "chief-pane",
        run.id,
        "claude",
        Some(&PaneFields {
            agent_name: "chief-of-staff".into(),
            cwd: "/tmp".into(),
            thread: None,
        }),
        Some("chief-of-staff"),
        None,
        None,
    )
    .expect("chief pane");
    db.begin_session(
        "chief-shot",
        run.id,
        "claude",
        None,
        Some("chief-of-staff"),
        None,
        None,
    )
    .expect("chief one-shot");
    let chief = |session_id: &str| Caller::Session {
        session_id: session_id.into(),
    };
    assert!(
        subscription(&db, &chief("chief-shot"), Some(&chief_params), true)
            .expect_err("a chief one-shot binds nothing")
            .message()
            .contains("only the owner or chief-of-staff binds")
    );
    subscription(&db, &chief("chief-pane"), Some(&chief_params), true)
        .expect("the chief pane consents as the owner");
}

#[test]
fn a_recipient_ending_during_evaluation_keeps_an_interrupted_receipt_instead_of_a_false_delivery() {
    let dir = common::temp_dir();
    let db = Storage::open(dir.path().join("fleet.sqlite")).expect("db");
    thread(&db, "t1", ThreadState::Working, None);
    let event = fleet::storage::db::SourceEvent {
        id: "e1".into(),
        source: "github".into(),
        key: "o/r#1".into(),
        generation: "g1".into(),
        text: "Source".into(),
        mode: "auto".into(),
        state: "queued".into(),
        policy_version: 1,
        created_at: iso_string(now_ms()),
        decision: None,
    };
    db.record_source_event(&event, &[], None).expect("event");
    db.claim_source_event("e1").expect("claim");
    db.set_thread_state("t1", ThreadState::Resolved, &ThreadFields::default())
        .expect("ended");
    db.finish_source_event("e1", "done", "deliver", Some("t1"))
        .expect("finish");
    assert_eq!(
        db.source_event("e1").expect("event").expect("row").state,
        "interrupted"
    );
    assert!(db.source_links(Some("e1"), None).expect("links").is_empty());
}

#[test]
fn prune_removes_superagent_dependents_without_exposing_asks_and_daemon_can_restart() {
    run(async {
        let setup = Setup::new();
        std::fs::create_dir_all(setup.data_dir()).expect("data dir");
        let path = setup.data_dir().join("fleet.sqlite");
        let db = std::rc::Rc::new(Storage::open(&path).expect("db"));
        let mut ids = Vec::new();
        for id in ["gone", "live", "kept", "recent"] {
            thread(&db, id, ThreadState::Sleeping, None);
            db.set_subscription(&fleet::storage::db::Subscription {
                thread: id.into(),
                source: "github".into(),
                key: "o/r#1".into(),
                following: true,
            })
            .expect("follow");
            let event = steer(
                &db,
                &Caller::Owner,
                Some(&json!({"id":id,"request":"PRIVATE_PRUNE_CANARY"})),
            )
            .expect("steer");
            let ask = db
                .source_links(Some(event["event"].as_str().expect("event")), None)
                .expect("links")[0]["ask"]
                .as_str()
                .expect("ask")
                .to_string();
            ids.push((id, ask));
            db.claim_watchdog_report(id, id, false, 3, "2020-01-01T00:00:00.000Z")
                .expect("report");
        }
        let raw = Connection::open(&path).expect("fixture");
        raw.execute_batch("UPDATE threads SET state='resolved', resolution='owner', resolved_at='2020-01-01T00:00:00.000Z' WHERE id IN ('gone','kept'); UPDATE threads SET kept='keep worktree' WHERE id='kept'; UPDATE threads SET state='resolved', resolution='owner', resolved_at='9999-01-01T00:00:00.000Z' WHERE id='recent';").expect("resolved fixture");
        let (run, _) = db.begin_run(123).expect("run");
        thread(&db, "foreign", ThreadState::Working, None);
        db.begin_session(
            "foreign-session",
            run.id,
            "claude",
            Some(&PaneFields {
                agent_name: "foreign".into(),
                cwd: "/tmp".into(),
                thread: Some("foreign".into()),
            }),
            None,
            None,
            None,
        )
        .expect("foreign session");
        db.set_thread_state(
            "foreign",
            ThreadState::Working,
            &ThreadFields {
                session_id: Some("foreign-session".into()),
                error: None,
            },
        )
        .expect("current");
        assert_eq!(
            db.prune("2021-01-01T00:00:00.000Z").expect("prune").threads,
            1
        );
        assert!(db.thread("gone").expect("gone").is_none());
        let asks = fleet::daemon::asks::create_asks(fleet::daemon::asks::AsksOptions::new(
            std::rc::Rc::clone(&db),
            fleet::config::schema::FleetSpec {
                timezone: "UTC".into(),
                agents: vec![],
                projects: vec![].into(),
            },
        ));
        for (id, ask) in ids {
            if id == "gone" {
                assert!(db.ask(&ask).expect("removed ask").is_none());
                assert!(
                    asks.ask_result_by(&Caller::Owner, Some(&json!({"id":ask})))
                        .is_err()
                );
            } else {
                assert!(db.ask(&ask).expect("kept ask").is_some());
                assert_eq!(db.subscriptions(id).expect("subs").len(), 1);
                assert_eq!(db.source_links(None, Some(id)).expect("links").len(), 1);
                assert!(
                    asks.ask_result_by(
                        &Caller::Session {
                            session_id: "foreign-session".into()
                        },
                        Some(&json!({"id":ask}))
                    )
                    .is_err()
                );
            }
        }
        for table in ["subscriptions", "source_deliveries", "watchdog_reports"] {
            let count: i64 = raw
                .query_row(
                    &format!("SELECT count(*) FROM {table} WHERE thread='gone'"),
                    [],
                    |row| row.get(0),
                )
                .expect("count");
            assert_eq!(count, 0, "{table}");
            let count: i64 = raw
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .expect("count");
            assert_eq!(count, 3, "preserve other {table}");
        }
        drop(asks);
        drop(raw);
        db.close().expect("close");
        let lines = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let sink = std::rc::Rc::clone(&lines);
        let mut options = setup.options();
        options.log = Some(std::rc::Rc::new(move |line| {
            sink.borrow_mut().push(line.to_string())
        }));
        let daemon = start_daemon(options)
            .await
            .expect("restart without fatal prune");
        let reply = call(&daemon.socket_path, json!({"id":1,"method":"status"})).await;
        assert_eq!(reply["ok"], true, "{reply}");
        daemon.stop().await.expect("stop");
        let lines = lines.borrow();
        assert!(
            !lines
                .iter()
                .any(|line| line.starts_with("storage: prune failed")),
            "{lines:?}"
        );
    });
}
