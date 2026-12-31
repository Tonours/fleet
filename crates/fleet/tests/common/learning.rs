//! Coverage of the owner boundary, including the two RPC entry points.

use super::*;

fn record(id: &str, revision: i64, change: Value) -> Value {
    json!({"act":"learn","id":id,"revision":revision,"change":change})
}

fn assessment(orders: &Orders, id: &str) -> Value {
    orders.page(Some(&json!({"order":id}))).unwrap()["order"]["learning"].clone()
}

#[test]
fn correct_an_owner_outcome_after_restart_without_altering_the_record() {
    run(async {
        let made = Studied::new(1, true, None);
        let shown = |orders: &Orders| orders.show(Some(&json!({"id":"o-n0"}))).unwrap();
        let before = shown(&made.orders);
        let mark = made.orders.page(None).unwrap()["mark"].clone();
        assert_eq!(before["learning"]["outcome"], "unknown");
        assert!(before["learning"]["at"].is_null());
        let change = json!({"kind":"outcome","outcome":"escaped","cause":"execution","pr":24});
        let first = record("o-n0", 0, change);
        let done = made.orders.act(Some(&first)).await.unwrap();
        assert_eq!(done, json!({"version":1,"order":"o-n0","refused":null}));
        assert_ne!(made.orders.page(None).unwrap()["mark"], mark);
        let reopened = orders(&made.env, spec(&made.repo));
        let result = assessment(&reopened, "o-n0");
        assert_eq!(result, shown(&reopened)["learning"]);
        assert_eq!(result["outcome"], "escaped");
        assert_eq!(result["source"], "owner");
        assert_eq!(result["cause"], "execution");
        assert_eq!(result["pr"], 24);
        assert!(result["at"].is_i64());
        assert!(why(made.call(first).await).contains("changed"));
        let revision = result["revision"].as_i64().unwrap();
        let fix = json!({"kind":"outcome","outcome":"clear","cause":"unknown"});
        made.call(record("o-n0", revision, fix)).await.unwrap();
        let after = shown(&reopened);
        assert_eq!(after["learning"]["outcome"], "clear");
        assert!(after["learning"]["pr"].is_null());
        assert_eq!(before["facts"], after["facts"]);
        assert_eq!(before["phase"], after["phase"]);
        assert_eq!(before["closedAt"], after["closedAt"]);
    });
}

#[test]
fn abandoned_orders_keep_their_phase_and_only_link_later_work_in_the_same_repo() {
    run(async {
        let made = Studied::new(6, true, None);
        let conn = db(&made.env);
        conn.execute(
            "UPDATE factory_orders SET phase='abandoned' WHERE id='o-n0'",
            [],
        )
        .unwrap();
        conn.execute("UPDATE factory_orders SET created_at='2026-12-02T00:00:00.000Z', closed_at='2026-12-03T00:00:00.000Z' WHERE id IN ('o-n2','o-n3','o-n4')", []).unwrap();
        conn.execute(
            "UPDATE factory_orders SET repo='another' WHERE id='o-n3'",
            [],
        )
        .unwrap();
        conn.execute("UPDATE factory_orders SET project='p2' WHERE id='o-n4'", [])
            .unwrap();
        conn.execute(
            "UPDATE factory_orders SET phase='planning',closed_at=NULL WHERE id='o-n5'",
            [],
        )
        .unwrap();
        let mut outcome = json!({"kind":"outcome","outcome":"unknown","cause":"plan"});
        assert!(made.call(record("o-n5", 0, outcome.clone())).await.is_err());
        for invalid in [
            json!({"outcome":"clear"}),
            json!({"pr":0}),
            json!({"reason":"go"}),
            json!({"cause":"owner"}),
            json!({"outcome":"merged"}),
        ] {
            let mut bad = outcome.clone();
            bad.as_object_mut()
                .unwrap()
                .extend(invalid.as_object().unwrap().clone());
            let reply = made
                .orders
                .act(Some(&record("o-n0", 0, bad)))
                .await
                .unwrap();
            assert!(reply["refused"].is_string(), "{invalid}");
        }
        for other in ["o-n0", "o-n1", "o-n3", "o-n4", "o-missing"] {
            outcome["restart"] = json!(other);
            assert!(
                made.call(record("o-n0", 0, outcome.clone())).await.is_err(),
                "{other}"
            );
        }
        outcome["restart"] = json!("o-n2");
        made.call(record("o-n0", 0, outcome)).await.unwrap();
        let after = assessment(&made.orders, "o-n0");
        assert_eq!(after["outcome"], "abandoned");
        assert_eq!(after["restart"], "o-n2");
        assert_eq!(after["restartSource"], "owner");
        assert_eq!(after["cause"], "plan");
        conn.execute(
            "UPDATE factory_orders SET phase='abandoned' WHERE id='o-n1'",
            [],
        )
        .unwrap();
        conn.execute(
            "UPDATE factory_orders SET request='o-n1' WHERE id='o-n2'",
            [],
        )
        .unwrap();
        let matched = assessment(&made.orders, "o-n1");
        assert_eq!(matched["restart"], "o-n2");
        assert_eq!(matched["restartSource"], "request");
    });
}

#[test]
fn keep_only_named_measurements_and_quotes_from_this_study_up_to_three() {
    run(async {
        let good = |slug: &str| {
            let mut item = improvement(slug, "p1");
            item["metric"] = json!("tests");
            item["remedy"] = json!("check");
            item
        };
        let mut bad = good("off");
        bad["evidence"][0]["order"] = json!("o-elsewhere");
        let mut metric = good("wrong");
        metric["metric"] = json!("custom");
        let mut empty = good("empty");
        empty["evidence"] = json!([]);
        let made = Studied::new(
            1,
            true,
            Some(&[
                bad,
                good("one"),
                metric,
                empty,
                good("one"),
                improvement("gone", "p9"),
                good("two"),
                good("three"),
                good("four"),
            ]),
        );
        made.call(json!({"act":"run"})).await.unwrap();
        let reply = made.settled().await;
        assert_eq!(reply["last"]["refused"], 7, "{reply}");
        let kept = reply["improvements"].as_array().unwrap();
        assert_eq!(kept.len(), 3);
        assert!(kept.iter().all(|i| i["metric"] == "tests"
            && i["remedy"] == "check"
            && i["learning"]["bound"] == true));
        assert!(kept.iter().all(|i| i.get("binding").is_none()));
        assert!(kept.iter().all(|i| i["learning"]["revision"] == 0));
    });
}

#[test]
fn a_new_checkout_with_the_same_name_needs_a_new_study() {
    run(async {
        let made = Studied::new(1, true, Some(&[improvement("one", "p1")]));
        made.call(json!({"act":"run"})).await.unwrap();
        let reply = made.settled().await;
        assert_eq!(reply["improvements"][0]["learning"]["bound"], true);
        let path = Path::new(&made.repo);
        std::fs::rename(path, path.with_extension("old")).unwrap();
        std::fs::create_dir(path).unwrap();
        assert!(why(made.call(json!({"act":"start","id":"i1-1"})).await).contains("target"));
        assert_eq!(count(&made.env, "threads"), 0);
        let changed = made.call(json!({})).await.unwrap();
        assert_eq!(changed["improvements"][0]["learning"]["bound"], false);
        let dismiss = json!({"kind":"dismiss","reason":"scope"});
        assert!(made.call(record("i1-1", 1, dismiss.clone())).await.is_err());
        assert!(
            made.call(record(
                "i1-1",
                0,
                json!({"kind":"dismiss","reason":"other"})
            ))
            .await
            .is_err()
        );
        made.call(record("i1-1", 0, dismiss)).await.unwrap();
        let decided = made.call(json!({})).await.unwrap();
        assert_eq!(decided["improvements"][0]["learning"]["reason"], "scope");
        assert_eq!(decided["improvements"][0]["state"], "dismissed");
    });
}

#[test]
fn the_edited_launch_and_the_work_commit_together_even_when_admission_races() {
    run(async {
        use fleet::storage::db::Subject;
        for takes in [true, false] {
            let made = Studied::new(1, takes, Some(&[improvement("one", "p1")]));
            made.call(json!({"act":"run"})).await.unwrap();
            made.settled().await;
            let act = |rev| {
                record(
                    "i1-1",
                    rev,
                    json!({"kind":"launch","request":"Use a fixture with no clock."}),
                )
            };
            assert!(made.call(act(1)).await.is_err());
            for bad in [" ".to_owned(), "x".repeat(4001)] {
                assert!(
                    made.call(record("i1-1", 0, json!({"kind":"launch","request":bad})))
                        .await
                        .is_err()
                );
            }
            // Simulate a changed decision at the last possible moment.
            let conn = db(&made.env);
            conn.execute_batch(
                "CREATE TRIGGER racing AFTER INSERT ON threads BEGIN
                INSERT INTO factory_learning(improvement,kind,body,recorded_at)
                VALUES ('i1-1','report','{}','2026-12-02T00:00:00.000Z'); END;",
            )
            .unwrap();
            assert!(made.call(act(0)).await.is_err());
            assert_eq!(count(&made.env, "threads"), 0);
            assert_eq!(count(&made.env, "factory_orders"), 1);
            assert_eq!(count(&made.env, "factory_learning"), 0);
            conn.execute_batch("DROP TRIGGER racing").unwrap();
            let done = made.call(act(0)).await.unwrap();
            assert!(made.call(act(0)).await.is_err());
            let storage = &made.env.storage;
            let kept = storage.learning(Subject::Improvement("i1-1")).unwrap();
            let launch = kept.get("launch");
            assert_eq!(launch["id"], done["id"]);
            assert_eq!(launch["edited"], true);
            assert_eq!(launch["kind"], if takes { "order" } else { "thread" });
            let work = storage.improvement("i1-1").unwrap().unwrap().work.unwrap();
            assert_eq!(done["id"], work);
            let thread = if takes {
                storage.order(&work).unwrap().unwrap().thread
            } else {
                work
            };
            let thread = storage.thread(&thread).unwrap().unwrap();
            assert_eq!(launch["createdAt"], thread.created_at);
            assert!(thread.task.contains("Use a fixture with no clock."));
            assert!(thread.task.contains("The test fails before."));
            assert!(!thread.task.contains("Say which fixture"));
            assert!(!launch.to_string().contains("no clock"));
        }
    });
}

#[test]
fn fleet_cannot_judge_a_change_to_its_own_daemon() {
    run(async {
        let made = Studied::new(1, true, Some(&[improvement("one", "p1")]));
        let root = Path::new(&made.repo).join("crates/fleet");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("Cargo.toml"), "").unwrap();
        made.call(json!({"act":"run"})).await.unwrap();
        let reply = made.settled().await;
        assert_eq!(reply["improvements"][0]["learning"]["route"], "fleet");
        let done = made
            .call(record("i1-1", 0, json!({"kind":"launch"})))
            .await
            .unwrap();
        let thread = made
            .env
            .storage
            .thread(done["id"].as_str().unwrap())
            .unwrap()
            .unwrap();
        assert!(thread.task.ends_with("the owner merges it."));
        assert!(made.env.storage.open_orders().unwrap().is_empty());
    });
}
