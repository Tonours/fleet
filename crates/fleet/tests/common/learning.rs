//! Coverage of the owner boundary, including the two RPC entry points.

use super::*;
use std::os::unix::fs::PermissionsExt;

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
        assert_eq!(made.orders.page(None).unwrap()["learning"], true);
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
        let made = Studied::new(2, true, None);
        let conn = db(&made.env);
        // n1 was in flight at abandonment. Only n2 and later came after it.
        conn.execute_batch(
            "UPDATE factory_orders SET phase='abandoned',seq=2 WHERE id='o-n0';
             INSERT INTO factory_facts(order_id,source_key,kind,producer,body,observed_at)
             SELECT id,'end','phase','daemon',json_object('phase',phase),closed_at
             FROM factory_orders WHERE id='o-n0';",
        )
        .unwrap();
        for n in 2..6 {
            closed(
                &made.env,
                &made.repo,
                &format!("n{n}"),
                None,
                &[("phase", json!({"phase":"admitted"}))],
            );
        }
        conn.execute(
            "UPDATE factory_orders SET created_at='2026-11-30T00:00:00.000Z' WHERE id='o-n1'",
            [],
        )
        .unwrap();
        conn.execute("UPDATE factory_orders SET created_at='2026-12-02T00:00:00.000Z', closed_at='2026-12-03T00:00:00.000Z' WHERE id IN ('o-n2','o-n3','o-n4')", []).unwrap();
        conn.execute(
            "UPDATE factory_orders SET repo='another',checkout='fixture:another' WHERE id='o-n3'",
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
            json!({"pr":24,"cause":"unknown"}),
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

/// Admissions and closure share a millisecond. n0 started earlier and n2
/// was in flight when n1 closed. Only retry and next followed the closure.
fn tied_orders(abandoned: bool) -> Studied {
    let made = Studied::new(3, true, None);
    let conn = db(&made.env);
    let phase = if abandoned { "abandoned" } else { "delivered" };
    conn.execute(
        "UPDATE factory_orders SET phase=?1,seq=2 WHERE id='o-n1'",
        [phase],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO factory_facts(order_id,source_key,kind,producer,body,observed_at)
         SELECT id,'end','phase','daemon',json_object('phase',phase),closed_at
         FROM factory_orders WHERE id='o-n1'",
        [],
    )
    .unwrap();
    for slug in ["retry", "next"] {
        closed(
            &made.env,
            &made.repo,
            slug,
            None,
            &[("phase", json!({"phase":"admitted"}))],
        );
    }
    conn.execute(
        "UPDATE factory_orders SET request='again',seen=json_object('number',
         CASE slug WHEN 'retry' THEN 14 WHEN 'next' THEN 15 ELSE 12 END)",
        [],
    )
    .unwrap();
    // Accounting can finish after the next admission.
    let storage = &made.env.storage;
    let original = storage.order("o-n1").unwrap().unwrap();
    storage.count_order(&original, &json!({})).unwrap();
    made
}

#[test]
fn owner_restarts_distinguish_admissions_around_a_same_millisecond_closure() {
    run(async {
        let made = tied_orders(true);
        let link = |id| {
            record(
                "o-n1",
                0,
                json!({
                    "kind":"outcome", "outcome":"unknown", "cause":"plan", "restart":id
                }),
            )
        };
        for id in ["o-n0", "o-n1", "o-n2"] {
            assert!(made.call(link(id)).await.is_err(), "{id}");
        }
        made.call(link("o-next")).await.unwrap();
        let shown = assessment(&made.orders, "o-n1");
        assert_eq!(shown["restart"], "o-next");
        assert_eq!(shown["restartSource"], "owner");
    });
}

#[test]
fn the_first_exact_repeat_after_a_same_millisecond_closure_is_the_restart() {
    run(async {
        let made = tied_orders(true);
        let shown = assessment(&made.orders, "o-n1");
        assert_eq!(shown["restart"], "o-retry");
        assert_eq!(shown["restartSource"], "request");
    });
}

#[test]
fn without_facts_a_same_millisecond_restart_must_still_be_admitted_later() {
    run(async {
        let made = Studied::new(0, true, None);
        for slug in ["first", "old", "new"] {
            closed(&made.env, &made.repo, slug, None, &[]);
        }
        db(&made.env)
            .execute(
                "UPDATE factory_orders SET phase='abandoned',request='same'",
                [],
            )
            .unwrap();
        assert_eq!(assessment(&made.orders, "o-old")["restart"], "o-new");
        assert!(assessment(&made.orders, "o-new")["restart"].is_null());
    });
}

#[test]
fn follow_up_suggestions_exclude_work_already_in_flight_in_the_same_millisecond() {
    run(async {
        let made = tied_orders(false);
        assert_eq!(
            assessment(&made.orders, "o-n1")["suggestions"],
            json!([14, 15])
        );
    });
}

#[test]
fn restarts_and_pull_suggestions_follow_the_facts_across_clock_changes() {
    run(async {
        let made = tied_orders(true);
        db(&made.env)
            .execute_batch(
                "UPDATE factory_orders SET created_at='2026-12-02T00:00:00.000Z' WHERE slug='n2';
                 UPDATE factory_orders SET created_at='2026-11-30T00:00:00.000Z' WHERE slug='retry';
                 UPDATE factory_orders SET created_at='2026-11-29T00:00:00.000Z' WHERE slug='next';",
            )
            .unwrap();
        let order = made.env.storage.order("o-n1").unwrap().unwrap();
        assert_eq!(made.env.storage.later_pulls(&order).unwrap(), [14, 15]);
        assert_eq!(assessment(&made.orders, "o-n1")["restart"], "o-retry");
        let restart = |id| {
            record(
                "o-n1",
                0,
                json!({
                    "kind":"outcome", "outcome":"unknown", "cause":"plan", "restart":id
                }),
            )
        };
        assert!(made.call(restart("o-n2")).await.is_err());
        made.call(restart("o-next")).await.unwrap();
        assert_eq!(assessment(&made.orders, "o-n1")["restart"], "o-next");
    });
}

#[test]
fn automatic_restarts_require_both_original_expectations() {
    run(async {
        let made = Studied::new(0, true, None);
        let conn = db(&made.env);
        let admitted =
            json!({"phase":"admitted","expected":"shows all orders","mustNotChange":"filters"});
        closed(
            &made.env,
            &made.repo,
            "first",
            None,
            &[("phase", admitted.clone())],
        );
        conn.execute(
            "UPDATE factory_orders SET phase='abandoned' WHERE id='o-first'",
            [],
        )
        .unwrap();
        for (slug, facts) in [
            (
                "other",
                json!({"phase":"admitted","expected":"shows open orders","mustNotChange":"filters"}),
            ),
            (
                "scope",
                json!({"phase":"admitted","expected":"shows all orders","mustNotChange":"sorting"}),
            ),
            (
                "removed",
                json!({"phase":"admitted","expected":"shows all orders"}),
            ),
            ("same", admitted),
        ] {
            dated(
                &made,
                &made.repo,
                slug,
                "2026-12-02T00:00:00.000Z",
                &[("phase", facts)],
            );
            conn.execute(
                "UPDATE factory_orders SET request='o-first' WHERE slug=?",
                [slug],
            )
            .unwrap();
            let outcome = assessment(&made.orders, "o-first");
            if slug == "same" {
                assert_eq!(outcome["restart"], "o-same");
                assert_eq!(outcome["restartSource"], "request");
            } else {
                assert!(outcome["restart"].is_null(), "{slug}: {outcome}");
            }
        }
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
fn study_guard_refuses_a_non_utf8_target_behind_a_utf8_link() {
    use std::os::unix::{ffi::OsStrExt, fs::symlink};

    run(async {
        let made = Studied::new(1, true, Some(&[improvement("one", "p1")]));
        made.call(json!({"act":"run"})).await.unwrap();
        let reply = made.settled().await;
        assert_eq!(reply["improvements"][0]["learning"]["bound"], true);
        let link = Path::new(&made.repo);
        let root = link.with_file_name(std::ffi::OsStr::from_bytes(b"checkout-\xff"));
        if let Err(error) = std::fs::rename(link, &root) {
            // APFS rejects this directory name. The link can still point
            // there, and Fleet must refuse the unresolved target too.
            assert_eq!(error.raw_os_error(), Some(libc::EILSEQ), "{error}");
            std::fs::rename(link, link.with_extension("old")).unwrap();
        }
        symlink(&root, link).unwrap();
        assert_eq!(std::fs::read_link(link).unwrap(), root);
        assert!(why(made.call(json!({"act":"start","id":"i1-1"})).await).contains("target"));
        assert_eq!(count(&made.env, "threads"), 0);
        let unbound = made.call(json!({})).await.unwrap();
        assert_eq!(unbound["improvements"][0]["learning"]["bound"], false);
        closed(&made.env, &made.repo, "again", None, &[]);
        made.call(json!({"act":"run"})).await.unwrap();
        let reply = made.settled().await;
        assert_eq!(reply["last"]["status"], "complete");
        assert_eq!(reply["last"]["refused"], 2);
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
fn surrounding_spaces_in_a_proposal_do_not_count_as_an_owner_edit() {
    run(async {
        let mut item = measured("tests");
        item["request"] = json!("  Add the missing fixture.\n");
        let made = Studied::new(1, true, Some(&[item]));
        work(&made).await;
        assert_eq!(proposal(&made).await["learning"]["edited"], false);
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

async fn proposal(made: &Studied) -> Value {
    made.call(json!({})).await.unwrap()["improvements"][0].clone()
}

async fn work(made: &Studied) -> String {
    made.call(json!({"act":"run"})).await.unwrap();
    made.settled().await;
    made.call(record("i1-1", 0, json!({"kind":"launch"})))
        .await
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn revision(one: &Value) -> i64 {
    one["learning"]["revision"].as_i64().unwrap()
}

/// Run the upgrade with only the fields recorded by schema 108.
fn upgrade_learning(env: &Env) {
    db(env)
        .execute_batch(
            "DROP TABLE factory_told;
             DROP TABLE order_wakes;
             DROP TABLE factory_learning;
             DROP INDEX factory_orders_thread;
             DROP TRIGGER factory_session;
             DROP TRIGGER factory_orders_branch;
             ALTER TABLE sessions DROP COLUMN factory_order;
             ALTER TABLE questions DROP COLUMN factory_order;
             ALTER TABLE factory_orders DROP COLUMN checkout;
             ALTER TABLE factory_orders DROP COLUMN thread_pruned;
             ALTER TABLE factory_orders DROP COLUMN pruned_owner_questions;
             DROP INDEX factory_improvement_work;
             CREATE TRIGGER factory_orders_branch AFTER UPDATE OF branch ON threads WHEN NEW.branch IS NOT NULL BEGIN
                 UPDATE factory_orders SET branch = NEW.branch, branches = (
                     SELECT json_group_array(value) FROM (
                         SELECT value FROM json_each(factory_orders.branches) UNION SELECT NEW.branch
                     )
                 ) WHERE thread = NEW.id AND closed_at IS NULL;
             END;
             UPDATE factory_improvements SET body=json_remove(body,'$.binding','$.proposedRoute','$.metric','$.remedy');
             PRAGMA user_version=108;",
        )
        .unwrap();
    fleet::storage::db::Storage::open(Path::new(&env.dir).join("fleet.sqlite"))
        .unwrap()
        .close()
        .unwrap();
}

#[test]
fn upgraded_open_proposals_require_the_owner_to_confirm_the_checkout_and_route() {
    run(async {
        for takes in [true, false] {
            let made = Studied::new(1, takes, Some(&[improvement("one", "p1")]));
            made.call(json!({"act":"run"})).await.unwrap();
            let first = made.settled().await;
            assert_eq!(first["unread"], 0);
            let root = Path::new(&made.repo);
            let repo = root.canonicalize().unwrap();
            let route = if takes { "order" } else { "thread" };
            let confirm = |offer: &Value| {
                record(
                    "i1-1",
                    0,
                    json!({
                        "kind":"launchLegacy","repo":repo,"route":route,"confirmation":offer["confirmation"]
                    }),
                )
            };
            assert!(
                made.call(confirm(&json!({"confirmation":"a".repeat(64)})))
                    .await
                    .is_err()
            );
            upgrade_learning(&made.env);
            let old = proposal(&made).await;
            assert_eq!(old["learning"]["bound"], false);
            assert!(old["learning"]["route"].is_null());
            assert!(!old.to_string().contains(&made.repo));
            let offer = &old["learning"]["legacyTarget"];
            assert_eq!(offer["route"], route);
            assert_eq!(offer["confirmation"].as_str().unwrap().len(), 64);
            let page = made.orders.page(None).unwrap();
            let window = &page["study"]["improvements"][0]["learning"];
            assert_eq!(window["needsConfirmation"], true);
            assert!(window.get("legacyTarget").is_none());
            let action = confirm(offer);
            let mut stale = action.clone();
            stale["revision"] = json!(1);
            for invalid in [
                json!({"act":"start","id":"i1-1"}),
                record("i1-1", 0, json!({"kind":"launch"})),
                stale,
            ] {
                assert!(made.call(invalid).await.is_err());
            }
            for (field, wrong) in [
                ("repo", json!(root.with_extension("other"))),
                ("route", json!(if takes { "thread" } else { "order" })),
                ("confirmation", json!("b".repeat(64))),
            ] {
                let mut invalid = action.clone();
                invalid["change"][field] = wrong;
                assert!(made.call(invalid).await.is_err());
            }
            let blocked = made.orders.act(Some(&action)).await.unwrap();
            assert!(blocked["refused"].is_string());
            let away = root.with_extension("before");
            std::fs::rename(root, &away).unwrap();
            std::fs::create_dir(root).unwrap();
            assert!(made.call(action.clone()).await.is_err());
            std::fs::remove_dir(root).unwrap();
            std::fs::rename(away, root).unwrap();
            let conn = db(&made.env);
            conn.execute_batch(
                "CREATE TRIGGER refusal BEFORE INSERT ON factory_learning BEGIN
                     SELECT RAISE(ABORT, 'no admission'); END;",
            )
            .unwrap();
            assert!(made.call(action.clone()).await.is_err());
            conn.execute_batch("DROP TRIGGER refusal").unwrap();
            assert_eq!(proposal(&made).await, old);
            assert_eq!(count(&made.env, "threads"), 0);
            assert_eq!(count(&made.env, "factory_orders"), 1);
            let work = made.call(action.clone()).await.unwrap();
            assert!(made.call(action).await.is_err());
            let started = proposal(&made).await;
            assert_eq!(started["work"], work["id"]);
            assert_eq!(started["learning"]["route"], route);
            assert_eq!(started["learning"]["bound"], true);
            assert!(started["learning"]["legacyTarget"].is_null());
            assert_eq!(started["request"], old["request"]);
            assert!(!started.to_string().contains(&made.repo));
            assert_eq!(made.runs(), 1);
            let merged = if takes {
                "UPDATE factory_orders SET phase='delivered',closed_at=created_at WHERE id=?"
            } else {
                "UPDATE threads SET state='resolved',resolution='merged',resolved_at=created_at WHERE id=?"
            };
            assert_eq!(
                conn.execute(merged, [work["id"].as_str().unwrap()])
                    .unwrap(),
                1
            );
            made.call(record(
                "i1-1",
                revision(&started),
                json!({"kind":"activate"}),
            ))
            .await
            .unwrap();
            assert_eq!(proposal(&made).await["learning"]["stage"], "observing");
        }
    });
}

fn confirm_work(one: &Value, repo: &Path) -> Value {
    let offer = &one["learning"]["legacyTarget"];
    record(
        "i1-1",
        revision(one),
        json!({
            "kind":"launchLegacy","repo":repo.canonicalize().unwrap(),
            "route":offer["route"],"confirmation":offer["confirmation"]
        }),
    )
}

#[test]
fn a_confirmed_legacy_order_matches_only_follow_ups_on_its_confirmed_checkout() {
    run(async {
        let made = Studied::new(1, true, Some(&[improvement("one", "p1")]));
        let id = work(&made).await;
        upgrade_learning(&made.env);
        let storage = &made.env.storage;
        let original = storage.order(&id).unwrap().unwrap();
        assert!(
            storage
                .move_order(&original, OrderPhase::Abandoned, "owner", "retry")
                .unwrap()
        );
        let alias = Path::new(&made.repo).with_extension("alias");
        std::os::unix::fs::symlink(&made.repo, &alias).unwrap();
        let conn = db(&made.env);
        let request: String = conn
            .query_row(
                "SELECT request FROM factory_orders WHERE id=?",
                [&id],
                |row| row.get(0),
            )
            .unwrap();
        let other = repos();
        for (slug, repo, number) in [
            ("other", Path::new(&other.clone), 42),
            ("same", alias.as_path(), 43),
        ] {
            let next = admit_request(
                &made.env,
                slug,
                slug,
                repo.to_str().unwrap(),
                "p1",
                &request,
            );
            assert!(
                storage
                    .move_order(&next, OrderPhase::Abandoned, "owner", "retry")
                    .unwrap()
            );
            conn.execute(
                "UPDATE factory_orders SET seen=json_object('number',?) WHERE id=?",
                rusqlite::params![number, next.id],
            )
            .unwrap();
        }
        assert!(storage.resumed_as(&original).unwrap().is_none());
        assert!(storage.later_pulls(&original).unwrap().is_empty());
        let offer = proposal(&made).await;
        made.call(confirm_work(&offer, &alias)).await.unwrap();
        assert_eq!(
            storage.resumed_as(&original).unwrap().as_deref(),
            Some("o-same")
        );
        assert_eq!(storage.later_pulls(&original).unwrap(), [43]);
        let restart = |id| {
            record(
                &original.id,
                0,
                json!({"kind":"outcome","outcome":"unknown","cause":"base","restart":id}),
            )
        };
        assert!(why(made.call(restart("o-other")).await).contains("restart"));
        made.call(restart("o-same")).await.unwrap();
    });
}

#[test]
fn an_older_replacement_at_upgrade_cannot_inherit_a_launch() {
    use std::os::unix::fs::symlink;

    run(async {
        let made = Studied::new(1, true, Some(&[improvement("one", "p1")]));
        let link = Path::new(&made.repo);
        let original = link.with_extension("original");
        std::fs::rename(link, &original).unwrap();
        symlink(&original, link).unwrap();
        let other = repos();
        let work = work(&made).await;
        std::fs::remove_file(link).unwrap();
        symlink(&other.clone, link).unwrap();
        upgrade_learning(&made.env);
        db(&made.env)
            .execute(
                "UPDATE factory_orders SET phase='delivered',closed_at=created_at WHERE id=?",
                [&work],
            )
            .unwrap();
        let old = proposal(&made).await;
        assert_eq!(old["learning"]["stage"], "merged");
        assert_eq!(old["learning"]["bound"], false);
        assert_eq!(old["learning"]["needsConfirmation"], true);
        assert!(
            made.call(record("i1-1", revision(&old), json!({"kind":"activate"})))
                .await
                .is_err()
        );
        let stale = confirm_work(&old, link);
        std::fs::remove_file(link).unwrap();
        symlink(&original, link).unwrap();
        assert!(made.call(stale).await.is_err());
        let current = proposal(&made).await;
        assert_ne!(
            old["learning"]["legacyTarget"],
            current["learning"]["legacyTarget"]
        );
        let confirm = confirm_work(&current, link);
        assert_eq!(made.call(confirm).await.unwrap()["id"], work);
        let confirmed = proposal(&made).await;
        assert!(revision(&confirmed) > revision(&current));
        assert_eq!(confirmed["learning"]["stage"], "merged");
        assert_eq!(confirmed["learning"]["bound"], true);
        assert!(confirmed["learning"].get("legacyTarget").is_none());
        std::fs::remove_file(link).unwrap();
        symlink(&other.clone, link).unwrap();
        let changed = proposal(&made).await;
        assert_eq!(changed["learning"]["bound"], false);
        assert!(changed["learning"].get("legacyTarget").is_none());
        assert!(
            made.call(record(
                "i1-1",
                revision(&changed),
                json!({"kind":"activate"})
            ))
            .await
            .is_err()
        );
    });
}

#[test]
fn upgraded_work_binds_the_original_checkout_through_a_symlink() {
    use std::os::unix::fs::symlink;

    run(async {
        let made = Studied::new(1, true, Some(&[improvement("one", "p1")]));
        let link = Path::new(&made.repo);
        let original = link.with_extension("original");
        std::fs::rename(link, &original).unwrap();
        symlink(&original, link).unwrap();
        let other = repos();
        let id = work(&made).await;
        upgrade_learning(&made.env);
        let offer = proposal(&made).await;
        assert_eq!(offer["learning"]["bound"], false);
        made.call(confirm_work(&offer, link)).await.unwrap();
        let one = proposal(&made).await;
        assert_eq!(one["learning"]["bound"], true);
        assert!(!one.to_string().contains(&made.repo));
        db(&made.env)
            .execute(
                "UPDATE factory_orders SET phase='delivered',closed_at=created_at WHERE id=?",
                [&id],
            )
            .unwrap();
        let activate = record("i1-1", revision(&one), json!({"kind":"activate"}));
        std::fs::remove_file(link).unwrap();
        symlink(&other.clone, link).unwrap();
        assert_eq!(proposal(&made).await["learning"]["bound"], false);
        assert!(made.call(activate.clone()).await.is_err());
        std::fs::remove_file(link).unwrap();
        symlink(&original, link).unwrap();
        made.call(activate).await.unwrap();
        assert_eq!(proposal(&made).await["learning"]["stage"], "observing");
    });
}

#[test]
fn upgraded_work_accepts_a_new_alias_for_the_same_checkout() {
    run(async {
        let made = Studied::new(1, true, Some(&[improvement("one", "p1")]));
        let id = work(&made).await;
        upgrade_learning(&made.env);
        db(&made.env)
            .execute(
                "UPDATE factory_orders SET phase='delivered',closed_at=created_at WHERE id=?",
                [&id],
            )
            .unwrap();
        let one = proposal(&made).await;
        let alias = Path::new(&made.repo).with_extension("alias");
        std::os::unix::fs::symlink(&made.repo, &alias).unwrap();
        let reopened = orders(&made.env, spec(alias.to_str().unwrap()));
        reopened
            .study_call(Some(&confirm_work(&one, &alias)))
            .await
            .unwrap();
        let one = proposal(&made).await;
        let action = record("i1-1", revision(&one), json!({"kind":"activate"}));
        reopened.study_call(Some(&action)).await.unwrap();
        assert_eq!(proposal(&made).await["learning"]["stage"], "observing");
    });
}

#[test]
fn upgraded_work_can_be_confirmed_after_the_recorded_path_disappears() {
    run(async {
        let made = Studied::new(1, true, Some(&[improvement("one", "p1")]));
        let other = repos();
        let id = work(&made).await;
        upgrade_learning(&made.env);
        db(&made.env)
            .execute(
                "UPDATE factory_orders SET phase='delivered',closed_at=created_at WHERE id=?",
                [&id],
            )
            .unwrap();
        let original = Path::new(&made.repo);
        let renamed = original.with_extension("renamed");
        let alias = original.with_extension("alias");
        let second_alias = original.with_extension("second-alias");
        std::fs::rename(original, &renamed).unwrap();
        for path in [&alias, &second_alias] {
            std::os::unix::fs::symlink(&renamed, path).unwrap();
        }
        assert!(!original.exists());

        let mut project = spec(alias.to_str().unwrap());
        project.repos.push(other.clone.clone());
        let ambiguous = orders(&made.env, project);
        let shown = ambiguous.study_call(Some(&json!({}))).await.unwrap();
        assert!(shown["improvements"][0]["learning"]["legacyTarget"].is_null());

        let mut project = spec(alias.to_str().unwrap());
        project.repos.push(second_alias.to_str().unwrap().into());
        let reopened = orders(&made.env, project);
        let shown = reopened.study_call(Some(&json!({}))).await.unwrap();
        let one = &shown["improvements"][0];
        assert_eq!(one["learning"]["bound"], false);
        assert_eq!(one["learning"]["legacyTarget"]["route"], "order");
        assert!(
            reopened
                .study_call(Some(&record(
                    "i1-1",
                    revision(one),
                    json!({"kind":"activate"})
                )))
                .await
                .is_err()
        );
        assert_eq!(
            reopened
                .study_call(Some(&confirm_work(one, &alias)))
                .await
                .unwrap()["id"],
            id
        );
        let shown = reopened.study_call(Some(&json!({}))).await.unwrap();
        let one = &shown["improvements"][0];
        assert_eq!(one["learning"]["bound"], true);
        reopened
            .study_call(Some(&record(
                "i1-1",
                revision(one),
                json!({"kind":"activate"}),
            )))
            .await
            .unwrap();
        let shown = reopened.study_call(Some(&json!({}))).await.unwrap();
        assert_eq!(shown["improvements"][0]["learning"]["stage"], "observing");
    });
}

#[test]
fn upgraded_work_can_bind_a_directory_without_git_metadata() {
    run(async {
        let made = Studied::new(1, true, Some(&[improvement("one", "p1")]));
        let id = work(&made).await;
        // The old record only knew the path. At upgrade there is no Git entry.
        let root = Path::new(&made.repo);
        std::fs::rename(root.join(".git"), root.with_extension("metadata")).unwrap();
        upgrade_learning(&made.env);
        db(&made.env)
            .execute(
                "UPDATE factory_orders SET phase='delivered',closed_at=created_at WHERE id=?",
                [&id],
            )
            .unwrap();
        let offer = proposal(&made).await;
        assert_eq!(offer["learning"]["bound"], false);
        made.call(confirm_work(&offer, root)).await.unwrap();
        let one = proposal(&made).await;
        assert_eq!(one["learning"]["bound"], true);
        made.call(record("i1-1", revision(&one), json!({"kind":"activate"})))
            .await
            .unwrap();
        assert_eq!(proposal(&made).await["learning"]["stage"], "observing");
    });
}

#[test]
fn upgraded_work_requires_confirmation_when_a_missing_checkout_returns() {
    run(async {
        let made = Studied::new(1, true, Some(&[improvement("one", "p1")]));
        let id = work(&made).await;
        let root = Path::new(&made.repo);
        let away = root.with_extension("before");
        std::fs::rename(root, &away).unwrap();
        upgrade_learning(&made.env);
        let missing = proposal(&made).await;
        assert_eq!(missing["learning"]["bound"], false);
        assert!(missing["learning"].get("legacyTarget").is_none());
        std::fs::rename(away, root).unwrap();
        db(&made.env)
            .execute(
                "UPDATE factory_orders SET phase='delivered',closed_at=created_at WHERE id=?",
                [&id],
            )
            .unwrap();
        let one = proposal(&made).await;
        assert_eq!(one["learning"]["stage"], "merged");
        assert_eq!(one["learning"]["bound"], false);
        assert!(
            made.call(record("i1-1", revision(&one), json!({"kind":"activate"})))
                .await
                .is_err()
        );
        made.call(confirm_work(&one, root)).await.unwrap();
        assert_eq!(proposal(&made).await["learning"]["bound"], true);
    });
}

#[test]
fn upgraded_work_follows_the_original_order_through_activation() {
    run(async {
        for rollback in [false, true] {
            let made = Studied::new(1, true, Some(&[improvement("one", "p1")]));
            let work = work(&made).await;
            let conn = db(&made.env);
            if rollback {
                // The study clock was ahead. The original checkout still
                // predates the order, as required for legacy confirmation.
                let order = made.env.storage.order(&work).unwrap().unwrap();
                let ended = iso_string(parse_ms(&order.created_at).unwrap() + 1);
                conn.execute("UPDATE factory_studies SET ended_at=?", [&ended])
                    .unwrap();
            }
            upgrade_learning(&made.env);
            let one = proposal(&made).await;
            assert_eq!(one["learning"]["workKind"], "order");
            assert!(one["learning"]["route"].is_null());
            assert_eq!(one["learning"]["stage"], "working");
            assert_eq!(one["learning"]["bound"], false);
            assert_eq!(one["learning"]["legacyTarget"]["route"], "order");
            assert_eq!(one["learning"]["needsConfirmation"], true);
            let page = made.orders.page(None).unwrap();
            let window = &page["study"]["improvements"][0]["learning"];
            assert_eq!(window["needsConfirmation"], true);
            assert!(window.get("legacyTarget").is_none());
            assert!(!one.to_string().contains(&made.repo));
            let confirm = confirm_work(&one, Path::new(&made.repo));
            assert!(made.orders.act(Some(&confirm)).await.unwrap()["refused"].is_string());
            for (field, wrong) in [
                (
                    "repo",
                    json!(Path::new(&made.repo).with_extension("another")),
                ),
                ("route", json!("thread")),
                ("confirmation", json!("a".repeat(64))),
            ] {
                let mut invalid = confirm.clone();
                invalid["change"][field] = wrong;
                assert!(made.call(invalid).await.is_err());
            }
            let mut stale = confirm.clone();
            stale["revision"] = json!(0);
            assert!(made.call(stale).await.is_err());
            conn.execute_batch(
                "CREATE TRIGGER refusal BEFORE UPDATE ON factory_improvements BEGIN
                     SELECT RAISE(ABORT, 'no binding'); END;",
            )
            .unwrap();
            assert!(made.call(confirm.clone()).await.is_err());
            conn.execute_batch("DROP TRIGGER refusal").unwrap();
            assert_eq!(proposal(&made).await, one);
            let before = (
                count(&made.env, "factory_orders"),
                count(&made.env, "threads"),
            );
            assert_eq!(made.call(confirm.clone()).await.unwrap()["id"], work);
            assert!(made.call(confirm.clone()).await.is_err());
            assert_eq!(
                (
                    count(&made.env, "factory_orders"),
                    count(&made.env, "threads")
                ),
                before
            );
            assert_eq!(made.runs(), 1);
            let one = proposal(&made).await;
            let mut repeat = confirm;
            repeat["revision"] = json!(revision(&one));
            assert!(made.call(repeat).await.is_err());
            assert_eq!(one["learning"]["stage"], "working");
            assert!(one["learning"]["route"].is_null());
            assert_eq!(one["learning"]["bound"], true);
            assert!(one["learning"]["edited"].is_null());
            assert!(!one.to_string().contains(&made.repo));
            let activate = record("i1-1", revision(&one), json!({"kind":"activate"}));
            assert!(made.call(activate.clone()).await.is_err());
            let merged =
                "UPDATE factory_orders SET phase='delivered',closed_at=created_at WHERE id=?";
            assert_eq!(conn.execute(merged, [&work]).unwrap(), 1);
            assert_eq!(proposal(&made).await["learning"]["stage"], "merged");
            let root = Path::new(&made.repo);
            let away = root.with_extension("before");
            std::fs::rename(root, &away).unwrap();
            assert_eq!(proposal(&made).await["learning"]["bound"], false);
            assert!(made.call(activate.clone()).await.is_err());
            std::fs::rename(away, root).unwrap();
            made.call(activate).await.unwrap();
            let active = proposal(&made).await;
            let other = repos();
            for (slug, repo) in [("wrong", Path::new(&other.clone)), ("next", root)] {
                let later = admit_sample(&made.env, slug, slug, repo.to_str().unwrap(), "p1");
                assert!(
                    made.env
                        .storage
                        .move_order(&later, OrderPhase::Delivered, "daemon", "merged")
                        .unwrap()
                );
            }
            let finding = |orders: Value| {
                record(
                    "i1-1",
                    revision(&active),
                    json!({
                        "kind":"verdict","verdict":"helped","orders":orders,"finding":"The new order passed."
                    }),
                )
            };
            for bad in [json!(["o-n0"]), json!(["o-wrong"])] {
                assert!(made.call(finding(bad)).await.is_err());
            }
            made.call(finding(json!(["o-next"]))).await.unwrap();
            assert_eq!(proposal(&made).await["learning"]["stage"], "evaluated");
        }
    });
}

#[test]
fn upgraded_thread_launches_have_no_proven_admission() {
    run(async {
        for reused in [false, true] {
            let made = Studied::new(1, false, Some(&[improvement("one", "p1")]));
            let work = work(&made).await;
            if reused {
                // Only the replacement remains. Its clock happens to put
                // it inside the study-to-decision window of the original.
                db(&made.env).execute(
                    "UPDATE threads SET created_at=(SELECT decided_at FROM factory_improvements WHERE id='i1-1'),
                         task='Unrelated work', state='resolved', resolution='merged' WHERE id=?",
                    [&work],
                ).unwrap();
            }
            upgrade_learning(&made.env);
            let one = proposal(&made).await;
            assert_eq!(one["state"], "started");
            assert_eq!(one["work"], work);
            assert_eq!(one["learning"]["stage"], "unknown");
            assert_eq!(one["learning"]["bound"], false);
            assert!(one["learning"]["workKind"].is_null());
            assert!(one["learning"]["legacyTarget"].is_null());
            assert!(
                made.call(record("i1-1", revision(&one), json!({"kind":"activate"})))
                    .await
                    .is_err()
            );
        }
    });
}

fn admit_sample(env: &Env, slug: &str, thread_id: &str, repo: &str, project: &str) -> Order {
    admit_request(env, slug, thread_id, repo, project, &format!("o-{slug}"))
}

fn admit_request(
    env: &Env,
    slug: &str,
    thread_id: &str,
    repo: &str,
    project: &str,
    request: &str,
) -> Order {
    let storage = &env.storage;
    let id = format!("o-{slug}");
    let thread = NewThread {
        id: thread_id.into(),
        project: project.into(),
        slug: slug.into(),
        repo: Some(repo.into()),
        dir: format!("/d/{slug}"),
        task: "Test the change.".into(),
        created_by: "owner".into(),
        kind: None,
        parent: None,
        model: None,
        effort: None,
        harness: None,
        profile: None,
        done_when: None,
    };
    let order = NewOrder {
        id: id.clone(),
        request: request.into(),
        tier: "standard".into(),
        recipe: RECIPE.into(),
        recipe_digest: "d".into(),
        expectations: Map::new(),
    };
    storage.record_order_thread(&thread, &order).unwrap();
    storage.order(&id).unwrap().unwrap()
}

#[test]
fn migration_cannot_assign_an_older_replacement_to_a_historical_order() {
    use std::os::unix::fs::symlink;

    run(async {
        let made = Studied::new(0, true, None);
        let storage = &made.env.storage;
        let link = Path::new(&made.repo).with_extension("current");
        let other = repos();
        symlink(&made.repo, &link).unwrap();
        let admit =
            |slug| admit_request(&made.env, slug, slug, link.to_str().unwrap(), "p1", "same");
        let original = admit("first");
        assert!(
            storage
                .move_order(&original, OrderPhase::Abandoned, "owner", "retry")
                .unwrap()
        );
        std::fs::remove_file(&link).unwrap();
        symlink(&other.clone, &link).unwrap();
        upgrade_learning(&made.env);
        let replacement = admit("replacement");
        let conn = db(&made.env);
        conn.execute(
            "UPDATE factory_orders SET seen=json_object('number',42) WHERE id=?",
            [&replacement.id],
        )
        .unwrap();
        assert_eq!(count(&made.env, "factory_orders WHERE checkout IS NULL"), 1);
        assert!(storage.resumed_as(&original).unwrap().is_none());
        assert!(storage.later_pulls(&original).unwrap().is_empty());
        let link = record(
            &original.id,
            0,
            json!({"kind":"outcome","outcome":"unknown","cause":"base","restart":replacement.id}),
        );
        assert!(why(made.call(link).await).contains("restart"));
    });
}

#[test]
fn unidentified_checkouts_at_the_same_link_cannot_supply_a_restart_or_follow_up() {
    use std::os::unix::{ffi::OsStrExt, fs::symlink};

    run(async {
        let made = Studied::new(0, true, None);
        let storage = &made.env.storage;
        let link = Path::new(&made.repo).with_extension("alias");
        let admit = |slug: &str, name: &[u8]| {
            let checkout = link.with_file_name(std::ffi::OsStr::from_bytes(name));
            if let Err(error) = std::fs::create_dir(&checkout) {
                // APFS rejects this name. A dangling link also lacks a known checkout.
                assert_eq!(error.raw_os_error(), Some(libc::EILSEQ), "{error}");
            }
            symlink(&checkout, &link).unwrap();
            admit_request(&made.env, slug, slug, link.to_str().unwrap(), "p1", "same")
        };
        let original = admit("first", b"first-\xff");
        assert!(
            storage
                .move_order(&original, OrderPhase::Abandoned, "owner", "retry")
                .unwrap()
        );
        std::fs::remove_file(&link).unwrap();
        let other = admit("second", b"second-\xff");
        let conn = db(&made.env);
        conn.execute(
            "UPDATE factory_orders SET seen=json_object('number',42) WHERE id=?",
            [&other.id],
        )
        .unwrap();
        assert_eq!(storage.resumed_as(&original).unwrap(), None);
        assert!(storage.later_pulls(&original).unwrap().is_empty());
        let link = record(
            &original.id,
            0,
            json!({"kind":"outcome","outcome":"unknown","cause":"base","restart":other.id}),
        );
        assert!(why(made.call(link).await).contains("restart"));
        assert!(assessment(&made.orders, &original.id)["restart"].is_null());
    });
}

#[test]
fn unidentified_checkouts_are_not_comparable_or_valid_verdict_evidence() {
    run(async {
        let made = Studied::new(1, true, Some(&[measured("check")]));
        let launched = work(&made).await;
        let conn = db(&made.env);
        conn.execute(
            "UPDATE factory_orders SET phase='delivered',closed_at=created_at WHERE id=?",
            [&launched],
        )
        .unwrap();
        let one = proposal(&made).await;
        made.call(record("i1-1", revision(&one), json!({"kind":"activate"})))
            .await
            .unwrap();
        closed(&made.env, &made.repo, "again", None, &failed("test"));
        for id in ["o-again", "o-n0"] {
            conn.execute("UPDATE factory_orders SET checkout=NULL WHERE id=?", [id])
                .unwrap();
            let active = proposal(&made).await;
            assert_eq!(active["learning"]["comparison"]["after"]["ids"], json!([]));
            let verdict = record(
                "i1-1",
                revision(&active),
                json!({"kind":"verdict","verdict":"ineffective","orders":["o-again"],"finding":"Still fails."}),
            );
            assert!(made.call(verdict).await.is_err());
        }
    });
}

#[test]
fn owner_restarts_follow_the_admitted_checkout_when_a_link_is_retargeted() {
    run(async {
        let made = Studied::new(0, true, None);
        let alias = Path::new(&made.repo).with_extension("alias");
        let other = Path::new(&made.repo).with_extension("other");
        std::fs::create_dir(&other).unwrap();
        std::os::unix::fs::symlink(&made.repo, &alias).unwrap();
        let path = alias.to_str().unwrap();
        let original = admit_sample(&made.env, "old", "t1", path, "p1");
        let storage = &made.env.storage;
        assert!(
            storage
                .move_order(&original, OrderPhase::Abandoned, "owner", "retry")
                .unwrap()
        );
        std::fs::remove_file(&alias).unwrap();
        std::os::unix::fs::symlink(&other, &alias).unwrap();
        let replacement = admit_sample(&made.env, "replacement", "t2", path, "p1");
        let same = admit_sample(&made.env, "same", "t3", &made.repo, "p1");
        let link = |id| {
            record(
                &original.id,
                0,
                json!({"kind":"outcome","outcome":"unknown","cause":"base","restart":id}),
            )
        };
        assert!(made.call(link(&replacement.id)).await.is_err());
        made.call(link(&same.id)).await.unwrap();
        assert_eq!(assessment(&made.orders, &original.id)["restart"], same.id);
    });
}

#[test]
fn comparisons_and_verdicts_use_the_checkout_at_admission_across_alias_changes() {
    run(async {
        let made = Studied::new(0, true, Some(&[measured("stall")]));
        let storage = &made.env.storage;
        let admit = |slug: &str, repo: &str, project: &str| {
            let current = admit_sample(&made.env, slug, &format!("t-{slug}"), repo, project);
            assert!(
                storage
                    .step_order(
                        &current,
                        OrderPhase::Delivered,
                        "stalled",
                        "daemon",
                        &json!({})
                    )
                    .unwrap()
            );
        };
        upgrade_learning(&made.env);
        admit("n0", &made.repo, "p1");
        let launched = work(&made).await;
        let current = storage.order(&launched).unwrap().unwrap();
        assert!(
            storage
                .move_order(&current, OrderPhase::Delivered, "daemon", "merged")
                .unwrap()
        );
        let one = proposal(&made).await;
        made.call(record("i1-1", revision(&one), json!({"kind":"activate"})))
            .await
            .unwrap();
        let alias = Path::new(&made.repo).with_extension("alias");
        let other = Path::new(&made.repo).with_extension("other");
        std::fs::create_dir(&other).unwrap();
        std::os::unix::fs::symlink(&made.repo, &alias).unwrap();
        let repo = alias.to_str().unwrap();
        let reopened = orders(&made.env, spec(repo));
        admit("alias", repo, "p1");
        admit("another-project", repo, "p2");
        let shown = reopened.study_call(Some(&json!({}))).await.unwrap();
        let progress = &shown["improvements"][0]["learning"];
        assert_eq!(progress["bound"], true);
        assert_eq!(progress["comparison"]["after"]["ids"], json!(["o-alias"]));
        std::fs::remove_file(&alias).unwrap();
        std::os::unix::fs::symlink(&other, &alias).unwrap();
        admit("replacement", repo, "p1");
        let updated = proposal(&made).await;
        let after = &updated["learning"]["comparison"]["after"];
        assert_eq!(after["ids"], json!(["o-alias"]));
        let cite = |id| {
            record(
                "i1-1",
                revision(&updated),
                json!({"kind":"verdict","verdict":"ineffective","orders":[id],"finding":"Still stalls."}),
            )
        };
        assert!(made.call(cite("o-replacement")).await.is_err());
        assert!(made.call(cite("o-another-project")).await.is_err());
        made.call(cite("o-alias")).await.unwrap();
    });
}

#[test]
fn activation_separates_same_millisecond_admissions_for_both_comparison_and_verdict() {
    run(async {
        let made = Studied::new(1, true, Some(&[measured("check")]));
        let launched = work(&made).await;
        let conn = db(&made.env);
        conn.execute(
            "UPDATE factory_orders SET phase='delivered',closed_at=created_at WHERE id=?",
            [&launched],
        )
        .unwrap();
        closed(&made.env, &made.repo, "already", None, &failed("test"));
        let one = proposal(&made).await;
        made.call(record("i1-1", revision(&one), json!({"kind":"activate"})))
            .await
            .unwrap();
        let active = proposal(&made).await;
        let same = iso_string(active["learning"]["activatedAt"].as_i64().unwrap());
        conn.execute(
            "UPDATE factory_orders SET created_at=?1,closed_at=?1 WHERE slug='already'",
            [&same],
        )
        .unwrap();
        dated(&made, &made.repo, "next", &same, &failed("test"));
        let shown = proposal(&made).await;
        let after = &shown["learning"]["comparison"]["after"];
        assert_eq!(after["ids"], json!(["o-next"]));
        dated(
            &made,
            &made.repo,
            "rollback",
            "2026-10-01T00:00:00.000Z",
            &failed("test"),
        );
        let updated = proposal(&made).await;
        let comparison = &updated["learning"]["comparison"];
        assert_eq!(comparison["after"]["ids"], json!(["o-next", "o-rollback"]));
        assert_eq!(comparison["before"]["ids"], json!([]));
        let cite = |id| {
            record(
                "i1-1",
                revision(&shown),
                json!({
                    "kind":"verdict","verdict":"ineffective","orders":[id],"finding":"Check still fails."
                }),
            )
        };
        assert!(made.call(cite("o-already")).await.is_err());
        made.call(cite("o-next")).await.unwrap();
    });
}

#[test]
fn an_owner_observes_merged_work_then_corrects_their_verdict_using_comparable_orders() {
    run(async {
        let made = Studied::new(1, true, Some(&[improvement("one", "p1")]));
        let launched = work(&made).await;
        let pending = proposal(&made).await;
        assert_eq!(pending["learning"]["stage"], "working");
        let rev = revision(&pending);
        let activate = record("i1-1", rev, json!({"kind":"activate"}));
        assert!(made.call(activate.clone()).await.is_err());
        let mark = made.orders.page(None).unwrap()["mark"].clone();
        db(&made.env)
            .execute(
                "UPDATE factory_orders SET phase='delivered',closed_at=created_at WHERE id=?",
                [&launched],
            )
            .unwrap();
        assert_eq!(proposal(&made).await["learning"]["stage"], "merged");
        made.call(activate.clone()).await.unwrap();
        assert!(made.call(activate).await.is_err());
        assert_ne!(made.orders.page(None).unwrap()["mark"], mark);
        let active = proposal(&made).await;
        assert_eq!(active["learning"]["stage"], "observing");
        let at = active["learning"]["activatedAt"].as_i64().unwrap();
        let decide = |rev, verdict: &str, ids: Value| {
            record(
                "i1-1",
                rev,
                json!({"kind":"verdict","verdict":verdict,"finding":"Material difference in the test.","orders":ids}),
            )
        };
        let rev = revision(&active);
        for bad in [
            json!([]),
            json!(["o-n0"]),
            json!([launched]),
            json!(["missing"]),
        ] {
            assert!(made.call(decide(rev, "helped", bad)).await.is_err());
        }
        closed(&made.env, "elsewhere", "wrong", None, &[]);
        closed(&made.env, &made.repo, "next", None, &[]);
        let after = fleet::time::iso_string(at + 1);
        db(&made.env).execute("UPDATE factory_orders SET created_at=?1,closed_at=?1 WHERE slug IN ('wrong','next')",[&after]).unwrap();
        for bad in [json!(["o-wrong"]), json!(["o-next", "o-next"])] {
            assert!(made.call(decide(rev, "helped", bad)).await.is_err());
        }
        made.call(decide(rev, "helped", json!(["o-next"])))
            .await
            .unwrap();
        assert!(
            made.call(decide(rev, "ineffective", json!(["o-next"])))
                .await
                .is_err()
        );
        let seen = proposal(&made).await;
        assert_eq!(seen["learning"]["stage"], "evaluated");
        assert_eq!(
            seen["learning"]["witnesses"]["o-next"],
            json!({"slug":"next","project":"p1"})
        );
        assert!(seen["learning"]["witnesses"]["o-wrong"].is_null());
        assert_eq!(seen["learning"]["verdict"]["value"], "helped");
        made.call(decide(revision(&seen), "harmed", json!(["o-next"])))
            .await
            .unwrap();
        let latest = proposal(&made).await;
        assert_eq!(latest["learning"]["verdict"]["value"], "harmed");
        assert_eq!(latest["learning"]["rollback"], true);
        assert!(made.env.storage.open_orders().unwrap().is_empty());
        made.call(decide(revision(&latest), "inconclusive", json!([])))
            .await
            .unwrap();
        assert_eq!(proposal(&made).await["learning"]["rollback"], false);
    });
}

#[test]
fn both_prune_paths_keep_the_improvement_receipt_after_removal() {
    run(async {
        for general in [false, true] {
            let made = Studied::new(1, false, Some(&[improvement("one", "p1")]));
            let id = work(&made).await;
            let storage = &made.env.storage;
            let mut pr = ThreadPr {
                number: 17,
                url: "https://github.com/acme/a/pull/17".into(),
                state: PrState::Open,
                waiting: None,
            };
            storage.set_thread_pr(&id, Some(&pr)).unwrap();
            let live = proposal(&made).await;
            assert_eq!(
                live["learning"]["workGeneration"].as_str().unwrap().len(),
                64
            );
            let mark = made.orders.page(None).unwrap()["mark"].clone();
            pr.state = PrState::Merged;
            storage.set_thread_pr(&id, Some(&pr)).unwrap();
            assert_ne!(made.orders.page(None).unwrap()["mark"], mark);
            made.env
                .end_session("s1", fleet::storage::db::SessionOutcome::Gone);
            db(&made.env).execute("UPDATE threads SET state='resolved',resolution='merged',resolved_at='2020-01-01T00:00:00.000Z' WHERE id=?",[&id]).unwrap();
            let snapshot = made.env.thread(&id);
            assert_eq!(proposal(&made).await["learning"]["stage"], "merged");
            if general {
                storage.prune("2099-01-01T00:00:00.000Z").unwrap();
            } else {
                let pruned = storage
                    .prune_threads(&[snapshot], &[id.clone()].into(), i64::MAX, false)
                    .unwrap();
                assert_eq!(
                    pruned.removed,
                    std::slice::from_ref(&id),
                    "{:?}",
                    pruned.retained
                );
            }
            assert!(storage.thread(&id).unwrap().is_none());
            let merged = proposal(&made).await;
            assert_eq!(merged["learning"]["stage"], "merged");
            assert_eq!(merged["learning"]["pr"], 17);
            assert!(merged["learning"]["workGeneration"].is_null());
            assert!(merged["learning"]["pruned"].as_bool().unwrap());
            made.call(record(
                "i1-1",
                revision(&merged),
                json!({"kind":"activate"}),
            ))
            .await
            .unwrap();
        }
    });
}

#[test]
fn a_reused_thread_cannot_supply_a_merge_and_an_abandoned_order_cannot_activate() {
    run(async {
        for takes in [false, true] {
            let made = Studied::new(1, takes, Some(&[improvement("one", "p1")]));
            let id = work(&made).await;
            let (sql, expected) = if takes {
                (
                    "UPDATE factory_orders SET phase='abandoned',closed_at=created_at WHERE id=?",
                    "abandoned",
                )
            } else {
                (
                    "UPDATE threads SET created_at='2010-01-01T00:00:00.000Z',resolution='merged',state='resolved' WHERE id=?",
                    "unknown",
                )
            };
            db(&made.env).execute(sql, [&id]).unwrap();
            let one = proposal(&made).await;
            assert_eq!(one["learning"]["stage"], expected);
            assert!(
                made.call(record("i1-1", revision(&one), json!({"kind":"activate"})))
                    .await
                    .is_err()
            );
        }
    });
}

#[test]
fn pilot_keeps_the_first_thirteen_admissions_when_the_clock_moves_back() {
    run(async {
        let made = Studied::new(0, true, None);
        for n in 0..14 {
            closed(&made.env, &made.repo, &format!("admission-{n}"), None, &[]);
        }
        db(&made.env)
            .execute(
                "UPDATE factory_orders SET created_at='2026-11-30T23:59:59.999Z'
                 WHERE id='o-admission-13'",
                [],
            )
            .unwrap();
        let pilot = made.env.storage.pilot_orders().unwrap();
        assert_eq!(
            pilot.into_iter().map(|one| one.id).collect::<Vec<_>>(),
            (0..13)
                .map(|n| format!("o-admission-{n}"))
                .collect::<Vec<_>>()
        );
    });
}

#[test]
fn closing_an_order_keeps_owner_questions_before_either_prune_path() {
    run(async {
        for (general, owners, late) in [(true, 2, false), (false, 2, false), (true, 0, true)] {
            let line = Line::new(RECIPE).await;
            let storage = &line.env.storage;
            let order = storage.order(&line.id).unwrap().unwrap();
            for (id, by) in [
                ("other", "interlocutor"),
                ("first", "owner"),
                ("second", "owner"),
            ]
            .into_iter()
            .take(1 + owners)
            {
                // The first owner question follows admission despite an earlier clock reading.
                asks(&line, id, |q| {
                    if id != "first" {
                        q.created_at = order.created_at.clone();
                    } else {
                        q.created_at = "2001-01-01T00:00:00.000Z".into();
                        // A session bound at admission proves its origin despite the clock.
                        q.session_id = Some("s1".into());
                    }
                });
                let answer = QuestionAnswer {
                    key: None,
                    text: Some("private answer".into()),
                    at: order.created_at.clone(),
                };
                assert!(storage.answer_question_by(id, &answer, by).unwrap());
            }
            // A pruned thread in another project can leave its answers
            // behind when its id is reused by this order.
            asks(&line, "prior", |q| q.project = Some("p2".into()));
            answered(&line, "prior", 1, [None, Some("prior answer")], "owner");
            if late {
                asks(&line, "late-owner", |q| q.session_id = Some("s1".into()));
                asks(&line, "late-other", |q| {
                    q.created_at = order.created_at.clone()
                });
            }
            // Before schema 109 neither the question nor its session kept an admission.
            if !general {
                upgrade_learning(&line.env);
            }
            line.env
                .end_session("s1", fleet::storage::db::SessionOutcome::Gone);
            db(&line.env)
                .execute(
                    "UPDATE threads SET state='resolved',resolution='owner',resolved_at=created_at
                     WHERE id=?",
                    [&order.thread],
                )
                .unwrap();
            if !general {
                let snapshot = line.thread();
                let pruned = storage
                    .prune_threads(&[snapshot], &[order.thread.clone()].into(), i64::MAX, false)
                    .unwrap();
                assert_eq!(
                    pruned.removed,
                    std::slice::from_ref(&order.thread),
                    "{:?}",
                    pruned.retained
                );
            }
            storage.prune("2099-01-01T00:00:00.000Z").unwrap();
            assert!(storage.thread(&order.thread).unwrap().is_none());
            assert_eq!(count(&line.env, "questions"), if late { 2 } else { 0 });
            if late {
                let question = NewQuestion {
                    id: "after-prune".into(),
                    from: QuestionFrom::Thread(order.thread.clone()),
                    project: Some(order.project.clone()),
                    chain: order.thread.clone(),
                    digest: "after-prune".into(),
                    session_id: Some("s1".into()),
                    text: "A question asked by the retained session".into(),
                    options: Vec::new(),
                    created_at: order.created_at.clone(),
                };
                let answer = QuestionAnswer {
                    key: None,
                    text: Some("private answer".into()),
                    at: order.created_at.clone(),
                };
                assert!(
                    storage
                        .answer_question_by("late-owner", &answer, "owner")
                        .unwrap()
                );
                assert!(
                    !storage
                        .answer_question_by("late-owner", &answer, "owner")
                        .unwrap()
                );
                assert!(
                    storage
                        .answer_question_by("late-other", &answer, "interlocutor")
                        .unwrap()
                );
                assert!(storage.ask_question(&question, false, false).unwrap().1);
                assert!(
                    storage
                        .answer_question_by("after-prune", &answer, "owner")
                        .unwrap()
                );
            }
            assert!(
                storage
                    .move_order(&order, OrderPhase::Delivered, "daemon", "merged")
                    .unwrap()
            );
            let facts = storage.order_facts(&order.id).unwrap();
            let last = &facts.last().unwrap().body;
            let expected = if general {
                json!(owners + 2 * usize::from(late))
            } else {
                Value::Null
            };
            assert_eq!(last.get("ownerQuestions"), Some(&expected));
            assert!(!last.to_string().contains("private answer"));
        }
    });
}

#[test]
fn a_late_unattributed_answer_can_invalidate_a_pruned_count() {
    run(async {
        for (project, expected) in [(None, Value::Null), (Some("p2"), json!(0))] {
            let line = Line::new(RECIPE).await;
            let storage = &line.env.storage;
            let order = storage.order(&line.id).unwrap().unwrap();
            line.env
                .end_session("s1", fleet::storage::db::SessionOutcome::Gone);
            db(&line.env)
                .execute(
                    "UPDATE threads SET state='resolved',resolution='owner',resolved_at=created_at WHERE id=?",
                    [&order.thread],
                )
                .unwrap();
            storage.prune("2099-01-01T00:00:00.000Z").unwrap();
            assert!(storage.thread(&order.thread).unwrap().is_none());
            let question = NewQuestion {
                id: "late".into(),
                from: QuestionFrom::Thread(order.thread.clone()),
                project: project.map(str::to_string),
                chain: order.thread.clone(),
                digest: "late".into(),
                session_id: None,
                text: "A delayed question".into(),
                options: Vec::new(),
                created_at: order.created_at.clone(),
            };
            storage.record_question(&question).unwrap();
            answered(&line, "late", 1, [None, Some("reply")], "owner");
            storage.prune("2099-01-01T00:00:00.000Z").unwrap();
            assert_eq!(count(&line.env, "questions"), 0);
            assert!(
                storage
                    .move_order(&order, OrderPhase::Delivered, "daemon", "merged")
                    .unwrap()
            );
            let facts = storage.order_facts(&order.id).unwrap();
            assert_eq!(facts.last().unwrap().body["ownerQuestions"], expected);
        }
    });
}

#[test]
fn an_open_bound_question_leaves_the_closing_count_unknown() {
    run(async {
        for prune in [false, true] {
            let line = Line::new(RECIPE).await;
            let storage = &line.env.storage;
            let order = storage.order(&line.id).unwrap().unwrap();
            asks(&line, "still-open", |q| q.session_id = Some("s1".into()));
            if prune {
                line.env
                    .end_session("s1", fleet::storage::db::SessionOutcome::Gone);
                db(&line.env)
                    .execute(
                        "UPDATE threads SET state='resolved',resolution='owner',resolved_at=created_at WHERE id=?",
                        [&order.thread],
                    )
                    .unwrap();
                storage.prune("2099-01-01T00:00:00.000Z").unwrap();
                assert!(storage.thread(&order.thread).unwrap().is_none());
            }
            assert!(
                storage
                    .move_order(&order, OrderPhase::Delivered, "daemon", "merged")
                    .unwrap()
            );
            let facts = storage.order_facts(&order.id).unwrap();
            let closed = &facts.last().unwrap().body;
            assert_eq!(closed.get("ownerQuestions"), Some(&Value::Null));
            answered(&line, "still-open", 1, [None, Some("reply")], "owner");
            let facts = storage.order_facts(&order.id).unwrap();
            assert_eq!(&facts.last().unwrap().body, closed);
        }
    });
}

#[test]
fn legacy_questions_remain_unbound_when_their_thread_id_was_reused() {
    run(async {
        let line = Line::new(RECIPE).await;
        let storage = &line.env.storage;
        let prior = storage.order(&line.id).unwrap().unwrap();
        // Retention leaves the answers behind. A later question timestamp
        // cannot make the previous session belong to the replacement.
        asks(&line, "stale", |q| {
            q.created_at = "2099-01-01T00:00:00.000Z".into();
            q.session_id = Some("s1".into());
        });
        answered(&line, "stale", 0, [None, Some("old answer")], "owner");
        asks(&line, "sessionless", |q| {
            q.created_at = "2099-01-01T00:00:00.000Z".into()
        });
        answered(&line, "sessionless", 1, [None, Some("old answer")], "owner");
        line.env
            .end_session("s1", fleet::storage::db::SessionOutcome::Gone);
        db(&line.env)
            .execute_batch(
                "UPDATE threads SET state='resolved',resolution='owner',resolved_at=created_at;
             UPDATE sessions SET started_at='2099-01-01T00:00:00.000Z' WHERE id='s1';",
            )
            .unwrap();
        let pruned = storage
            .prune_threads(
                &[line.thread()],
                &[prior.thread.clone()].into(),
                i64::MAX,
                false,
            )
            .unwrap();
        assert_eq!(pruned.removed, std::slice::from_ref(&prior.thread));
        assert_eq!(count(&line.env, "questions"), 2);
        let order = admit_sample(
            &line.env,
            &prior.slug,
            &prior.thread,
            &prior.repo,
            &prior.project,
        );
        // Both orders are open before the migration and only one thread is live.
        line.env.session("s2", &order.thread, "worker");
        db(&line.env)
            .execute(
                "UPDATE threads SET session_id='s2' WHERE id=?",
                [&order.thread],
            )
            .unwrap();
        asks(&line, "before", |q| q.session_id = Some("s2".into()));
        answered(&line, "before", 1, [None, Some("before")], "owner");
        upgrade_learning(&line.env);
        let stale: i64 = db(&line.env)
            .query_row(
                "SELECT count(*) FROM questions WHERE id IN ('stale','sessionless') AND factory_order IS NULL",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stale, 2);
        asks(&line, "after", |q| q.created_at = order.created_at.clone());
        answered(&line, "after", 2, [None, Some("after")], "owner");
        // Even a question recorded *now* can come from the retained old session.
        for (id, session) in [("delayed", "s1"), ("current", "s2")] {
            asks(&line, id, |q| q.session_id = Some(session.into()));
            answered(&line, id, 3, [None, Some("reply")], "owner");
        }
        let binding = |id| {
            db(&line.env)
                .query_row(
                    "SELECT factory_order FROM questions WHERE id=?",
                    [id],
                    |r| r.get::<_, Option<String>>(0),
                )
                .unwrap()
        };
        assert_eq!(binding("after"), None);
        assert_eq!(binding("current"), None);
        assert_eq!(binding("before"), None);
        assert_eq!(binding("delayed"), None);
        assert!(storage.open_order_of(&order.thread).unwrap().is_none());
        for (id, expected) in [
            (order.id.as_str(), Value::Null),
            (prior.id.as_str(), Value::Null),
        ] {
            let current = storage.order(id).unwrap().unwrap();
            assert!(
                storage
                    .move_order(&current, OrderPhase::Delivered, "daemon", "merged")
                    .unwrap()
            );
            let facts = storage.order_facts(id).unwrap();
            assert_eq!(facts.last().unwrap().body["ownerQuestions"], expected);
        }
    });
}

#[test]
fn a_reused_thread_with_the_same_time_preserves_a_pruned_unknown_count() {
    run(async {
        let line = Line::new(RECIPE).await;
        let storage = &line.env.storage;
        let prior = storage.order(&line.id).unwrap().unwrap();
        asks(&line, "unattributed", |q| {
            q.created_at = "2001-01-01T00:00:00.000Z".into()
        });
        line.env
            .end_session("s1", fleet::storage::db::SessionOutcome::Gone);
        let conn = db(&line.env);
        conn.execute(
            "UPDATE threads SET state='resolved',resolution='owner',resolved_at=created_at WHERE id=?",
            [&prior.thread],
        ).unwrap();
        storage.prune("2099-01-01T00:00:00.000Z").unwrap();
        assert!(storage.thread(&prior.thread).unwrap().is_none());
        let snapshot = || {
            conn.query_row(
                "SELECT thread_pruned, pruned_owner_questions FROM factory_orders WHERE id=?",
                [&prior.id],
                |r| Ok((r.get::<_, bool>(0)?, r.get::<_, Option<i64>>(1)?)),
            )
            .unwrap()
        };
        assert_eq!(snapshot(), (true, None));

        let next = admit_sample(
            &line.env,
            &prior.slug,
            &prior.thread,
            &prior.repo,
            &prior.project,
        );
        conn.execute(
            "UPDATE threads SET created_at=?1 WHERE id=?2",
            [&prior.created_at, &prior.thread],
        )
        .unwrap();
        conn.execute(
            "UPDATE factory_orders SET created_at=?1 WHERE id=?2",
            [&prior.created_at, &next.id],
        )
        .unwrap();
        line.env.session("s2", &next.thread, "worker");
        asks(&line, "delayed", |q| {
            q.created_at = prior.created_at.clone()
        });
        asks(&line, "current", |q| q.session_id = Some("s2".into()));
        let binding = |id| {
            conn.query_row(
                "SELECT factory_order FROM questions WHERE id=?",
                [id],
                |r| r.get::<_, Option<String>>(0),
            )
            .unwrap()
        };
        assert_eq!(binding("delayed"), None);
        assert_eq!(binding("current").as_deref(), Some(next.id.as_str()));
        assert_eq!(snapshot(), (true, None));
        assert!(
            storage
                .move_order(&prior, OrderPhase::Delivered, "daemon", "merged")
                .unwrap()
        );
        let facts = storage.order_facts(&prior.id).unwrap();
        assert_eq!(
            facts.last().unwrap().body.get("ownerQuestions"),
            Some(&Value::Null)
        );
    });
}

#[test]
fn a_replacement_thread_does_not_inherit_the_pruned_open_order() {
    run(async {
        let line = Line::new(RECIPE).await;
        let storage = &line.env.storage;
        let order = storage.order(&line.id).unwrap().unwrap();
        let conn = db(&line.env);
        let request: String = conn
            .query_row(
                "SELECT request FROM factory_orders WHERE id=?",
                [&order.id],
                |row| row.get(0),
            )
            .unwrap();
        let current = || storage.open_order_of(&order.thread).unwrap();
        let requested = || storage.order_thread_for(&request).unwrap();
        assert_eq!(current().unwrap().id, order.id);
        assert_eq!(requested().unwrap().id, order.thread);

        line.env
            .end_session("s1", fleet::storage::db::SessionOutcome::Gone);
        conn.execute(
            "UPDATE threads SET state='resolved',resolution='owner',resolved_at=created_at WHERE id=?",
            [&order.thread],
        ).unwrap();
        storage.prune("2099-01-01T00:00:00.000Z").unwrap();
        assert!(storage.thread(&order.thread).unwrap().is_none());
        assert!(current().is_none());

        conn.execute(
            "INSERT INTO threads (id, project, slug, repo, dir, task, state, created_by, created_at, updated_at)
             SELECT thread, project, slug, repo, '/replacement', 'Different work', 'working', 'owner', created_at, created_at
             FROM factory_orders WHERE id=?",
            [&order.id],
        ).unwrap();
        assert!(current().is_none());
        assert!(requested().is_none());
        assert!(
            storage
                .move_order(&order, OrderPhase::Abandoned, "owner", "give up")
                .unwrap()
        );
    });
}

#[test]
fn migration_cannot_bind_a_colliding_thread_to_an_open_order() {
    run(async {
        let line = Line::new(RECIPE).await;
        let storage = &line.env.storage;
        let order = storage.order(&line.id).unwrap().unwrap();
        let conn = db(&line.env);
        line.env
            .end_session("s1", fleet::storage::db::SessionOutcome::Gone);
        conn.execute(
            "UPDATE threads SET state='resolved',resolution='owner',resolved_at=created_at WHERE id=?",
            [&order.thread],
        ).unwrap();
        storage.prune("2099-01-01T00:00:00.000Z").unwrap();
        assert!(storage.thread(&order.thread).unwrap().is_none());
        assert_eq!(count(&line.env, "sessions WHERE id='s1'"), 0);
        conn.execute(
            "INSERT INTO threads (id, project, slug, repo, dir, task, state, created_by, created_at, updated_at)
             SELECT thread, project, slug, repo, '/replacement', 'Different work', 'working', 'owner', created_at, created_at
             FROM factory_orders WHERE id=?",
            [&order.id],
        ).unwrap();
        line.env.session("s2", &order.thread, "worker");
        conn.execute(
            "UPDATE threads SET session_id='s2' WHERE id=?",
            [&order.thread],
        )
        .unwrap();
        asks(&line, "before-upgrade", |q| {
            q.session_id = Some("s2".into())
        });
        answered(&line, "before-upgrade", 1, [None, Some("reply")], "owner");
        upgrade_learning(&line.env);

        assert!(storage.open_order_of(&order.thread).unwrap().is_none());
        line.env.session("s3", &order.thread, "worker");
        asks(&line, "after-upgrade", |q| q.session_id = Some("s3".into()));
        answered(&line, "after-upgrade", 2, [None, Some("reply")], "owner");
        conn.execute(
            "UPDATE threads SET branch='replacement' WHERE id=?",
            [&order.thread],
        )
        .unwrap();
        for table in ["sessions", "questions"] {
            let bound: i64 = conn
                .query_row(
                    &format!("SELECT count(*) FROM {table} WHERE factory_order=?"),
                    [&order.id],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(bound, 0, "{table}");
        }
        let refreshed = storage.order(&order.id).unwrap().unwrap();
        assert_eq!(refreshed.branch, order.branch);
        assert!(
            storage
                .move_order(&refreshed, OrderPhase::Abandoned, "owner", "give up")
                .unwrap()
        );
        let facts = storage.order_facts(&order.id).unwrap();
        assert_eq!(
            facts.last().unwrap().body.get("ownerQuestions"),
            Some(&Value::Null)
        );
    });
}

#[test]
fn a_closed_orders_pruned_thread_cannot_claim_a_replacement_session() {
    run(async {
        for (threads_only, upgrade) in [(false, false), (true, false), (false, true)] {
            let line = Line::new(RECIPE).await;
            let storage = &line.env.storage;
            let order = storage.order(&line.id).unwrap().unwrap();
            let conn = db(&line.env);
            assert!(
                storage
                    .move_order(&order, OrderPhase::Delivered, "daemon", "merged")
                    .unwrap()
            );
            line.env
                .end_session("s1", fleet::storage::db::SessionOutcome::Gone);
            conn.execute(
                "UPDATE threads SET state='resolved',resolution='owner',resolved_at=created_at WHERE id=?",
                [&order.thread],
            ).unwrap();
            if threads_only {
                let pruned = storage
                    .prune_threads(
                        &[line.thread()],
                        &[order.thread.clone()].into(),
                        i64::MAX,
                        false,
                    )
                    .unwrap();
                assert_eq!(pruned.removed, std::slice::from_ref(&order.thread));
            } else {
                storage.prune("2099-01-01T00:00:00.000Z").unwrap();
            }
            assert!(storage.thread(&order.thread).unwrap().is_none());
            if upgrade {
                upgrade_learning(&line.env);
            }

            // A plain thread reuses the full admission tuple. Its new session's
            // wall clock is behind the old closure, even though it opened later.
            conn.execute(
                "INSERT INTO threads (id, project, slug, repo, dir, task, state, created_by, created_at, updated_at)
                 SELECT thread, project, slug, repo, '/replacement', 'Different work', 'working', 'owner', created_at, created_at
                 FROM factory_orders WHERE id=?",
                [&order.id],
            ).unwrap();
            conn.execute(
                "INSERT INTO sessions (id, run_id, kind, harness, thread, started_at)
                 VALUES ('replacement', ?1, 'pane', 'claude', ?2, '2000-01-01T00:00:00.000Z')",
                rusqlite::params![line.env.run_id, order.thread],
            )
            .unwrap();
            let binding: Option<String> = conn
                .query_row(
                    "SELECT factory_order FROM sessions WHERE id='replacement'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(binding, None);

            let snapshot: (bool, Option<i64>) = conn
                .query_row(
                    "SELECT thread_pruned, pruned_owner_questions FROM factory_orders WHERE id=?",
                    [&order.id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap();
            assert_eq!(snapshot, (true, None));
            let facts = storage.order_facts(&order.id).unwrap();
            assert_eq!(facts.last().unwrap().body["ownerQuestions"], 0);
        }
    });
}

#[test]
fn clock_rollback_questions_stay_unknown_through_pruning() {
    run(async {
        for (migrate, prune) in [(false, false), (false, true), (true, false), (true, true)] {
            let line = Line::new(RECIPE).await;
            let storage = &line.env.storage;
            let order = storage.order(&line.id).unwrap().unwrap();
            asks(&line, "earlier", |q| {
                q.created_at = "2001-01-01T00:00:00.000Z".into();
            });
            if migrate {
                upgrade_learning(&line.env);
            }
            if prune {
                line.env
                    .end_session("s1", fleet::storage::db::SessionOutcome::Gone);
                db(&line.env).execute(
                    "UPDATE threads SET state='resolved',resolution='owner',resolved_at=created_at WHERE id=?",
                    [&order.thread],
                ).unwrap();
                storage.prune("2099-01-01T00:00:00.000Z").unwrap();
                assert!(storage.thread(&order.thread).unwrap().is_none());
            }
            answered(&line, "earlier", 1, [None, Some("private answer")], "owner");
            if prune {
                storage.prune("2099-01-01T00:00:00.000Z").unwrap();
                assert_eq!(count(&line.env, "questions"), 0);
            }
            assert!(
                storage
                    .move_order(&order, OrderPhase::Delivered, "daemon", "merged")
                    .unwrap()
            );
            let facts = storage.order_facts(&order.id).unwrap();
            assert_eq!(
                facts.last().unwrap().body.get("ownerQuestions"),
                Some(&Value::Null)
            );
        }
    });
}

#[test]
fn asking_again_binds_the_answer_to_the_order_of_the_asking_session() {
    run(async {
        let line = Line::new(RECIPE).await;
        let storage = &line.env.storage;
        let prior = storage.order(&line.id).unwrap().unwrap();
        asks(&line, "reopen", |q| q.session_id = Some("s1".into()));
        assert!(storage.withdraw_question("reopen").unwrap());
        line.env
            .end_session("s1", fleet::storage::db::SessionOutcome::Gone);
        db(&line.env)
            .execute(
                "UPDATE threads SET state='resolved',resolution='owner',resolved_at=created_at",
                [],
            )
            .unwrap();
        let gone = storage
            .prune_threads(
                &[line.thread()],
                &[prior.thread.clone()].into(),
                i64::MAX,
                false,
            )
            .unwrap();
        assert_eq!(gone.removed, std::slice::from_ref(&prior.thread));
        let order = admit_sample(
            &line.env,
            &prior.slug,
            &prior.thread,
            &prior.repo,
            &prior.project,
        );
        line.env.session("s2", &order.thread, "worker");

        for id in ["reopen", "move"] {
            if id == "move" {
                // This question is still open when the new session takes it over.
                asks(&line, id, |q| q.session_id = Some("s1".into()));
            }
            let again = NewQuestion {
                id: format!("second-{id}"),
                from: QuestionFrom::Thread(order.thread.clone()),
                project: Some(order.project.clone()),
                chain: order.thread.clone(),
                digest: id.into(),
                session_id: Some("s2".into()),
                text: format!("What about {id}?"),
                options: Vec::new(),
                created_at: order.created_at.clone(),
            };
            let (row, _) = storage.ask_question(&again, false, false).unwrap();
            assert_eq!(row.id, id);
            assert_eq!(row.opened, if id == "reopen" { 1 } else { 0 });
            answered(&line, id, 0, [None, Some("from the new order")], "owner");
            let bound: Option<String> = db(&line.env)
                .query_row(
                    "SELECT factory_order FROM questions WHERE id=?",
                    [id],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(bound.as_deref(), Some(order.id.as_str()), "{id}");
        }
        assert!(
            storage
                .move_order(&order, OrderPhase::Delivered, "daemon", "merged")
                .unwrap()
        );
        let facts = storage.order_facts(&order.id).unwrap();
        assert_eq!(facts.last().unwrap().body["ownerQuestions"], 2);
    });
}

#[test]
fn closing_an_order_ignores_answers_from_a_replacement_thread() {
    run(async {
        let line = Line::new(RECIPE).await;
        let storage = &line.env.storage;
        let order = storage.order(&line.id).unwrap().unwrap();
        db(&line.env)
            .execute(
                "UPDATE threads SET slug='other' WHERE id=?",
                [&order.thread],
            )
            .unwrap();
        asks(&line, "other", |q| q.created_at = order.created_at.clone());
        answered(&line, "other", 1, [None, Some("other answer")], "owner");
        assert!(
            storage
                .move_order(&order, OrderPhase::Delivered, "daemon", "merged")
                .unwrap()
        );
        let facts = storage.order_facts(&order.id).unwrap();
        assert_eq!(facts.last().unwrap().body["ownerQuestions"], Value::Null);
    });
}

#[test]
fn open_pilot_plans_are_not_failed_orders_with_unknown_causes() {
    run(async {
        let made = Studied::new(0, true, None);
        for slug in ["first", "second"] {
            closed(&made.env, &made.repo, slug, None, &[("plan", json!({}))]);
        }
        db(&made.env)
            .execute(
                "UPDATE factory_orders SET phase='building',closed_at=NULL",
                [],
            )
            .unwrap();
        let page = made.orders.page(None).unwrap();
        assert_eq!(
            page["study"]["diagnostics"]["pilot"],
            json!({
                "orders":2, "planned":2, "failures":0, "unknown":0, "decision":"monitor"
            })
        );
    });
}

#[test]
fn a_rerun_with_an_incomplete_result_withholds_a_pass_but_keeps_an_observed_failure() {
    run(async {
        let made = Studied::new(0, true, None);
        let pass = handed_over(&json!([{"name":"lint","state":"passed"}]), &json!([]));
        let pending = handed_over(&json!([{"name":"lint","state":"running"}]), &json!([]));
        let mut unruled = pass[1].clone();
        unruled.1["pull"]["unruled"] = json!({"head":0,"since":0,"waits":false});
        for (slug, mut facts, latest) in [
            ("rerun", pass.clone(), pending[1].clone()),
            ("optional", pass.clone(), unruled),
            ("failed", failed("lint"), pending[1].clone()),
            ("recovered", failed("lint"), pass[1].clone()),
            ("finished", pending.clone(), pass[1].clone()),
        ] {
            facts.push(latest);
            closed(&made.env, &made.repo, slug, None, &facts);
        }
        let result = made.call(json!({})).await.unwrap();
        let check = &result["diagnostics"]["metrics"]["check"];
        assert_eq!(check["unknown"], 2);
        assert_eq!(check["eligible"], 3);
        assert_eq!(check["affected"], 2);
    });
}

#[test]
fn legacy_submissions_without_a_head_leave_identifiable_handovers_measurable() {
    run(async {
        let made = Studied::new(0, true, None);
        let mut clean = handed_over(&json!([{"name":"test","state":"passed"}]), &json!([]));
        clean.insert(0, ("submit", json!({})));
        clean.insert(1, ("submit", json!({"head":""})));
        closed(&made.env, &made.repo, "clean", None, &clean);
        closed(
            &made.env,
            &made.repo,
            "unknown",
            None,
            &[("submit", json!({})), clean.last().unwrap().clone()],
        );
        let shown = made.call(json!({})).await.unwrap();
        let metrics = &shown["diagnostics"]["metrics"];
        for key in ["check", "tests"] {
            assert_eq!(metrics[key]["eligible"], 1, "{key}");
            assert_eq!(metrics[key]["affected"], 0, "{key}");
            assert_eq!(metrics[key]["unknown"], 1, "{key}");
        }
    });
}

#[test]
fn legacy_pulls_without_a_diff_reading_cannot_retire_a_test_rule() {
    run(async {
        let made = Studied::new(0, true, None);
        let active = json!({"steps":[{"name":"weakened-tests","ask":"Name the removed tests."}]});
        let line = line_of(&made.orders);
        set_line(&made.orders, &line["revision"], &active).unwrap();
        let mut legacy = handed_over(&json!([{"name":"test","state":"passed"}]), &json!([]));
        legacy[1].1["pull"]
            .as_object_mut()
            .unwrap()
            .remove("weakened");
        for n in 0..10 {
            closed(
                &made.env,
                &made.repo,
                &format!("old{n}"),
                Some(&active),
                &legacy,
            );
        }
        let rule = &line_of(&made.orders)["health"]["rules"][0];
        assert_eq!(rule["exposures"], 10);
        assert_eq!(rule["eligible"], 0);
        assert!(rule["suggestion"].is_null());
        let result = made.call(json!({})).await.unwrap();
        let metrics = &result["diagnostics"]["metrics"];
        assert_eq!(metrics["tests"]["unknown"], 10);
        assert_eq!(metrics["check"]["eligible"], 10);
    });
}

#[test]
fn a_partially_unread_diff_keeps_known_test_losses_without_proving_a_clean_change() {
    run(async {
        let made = Studied::new(0, true, None);
        let unread = "marks not looked for: its diff cannot be read";
        for (slug, marks) in [
            ("loss", json!(["a.test.ts (deleted)", unread])),
            ("uncertain", json!(["checks.yml (CI)", unread])),
            ("clean", json!(["checks.yml (CI)"])),
        ] {
            closed(
                &made.env,
                &made.repo,
                slug,
                None,
                &handed_over(&json!([]), &marks),
            );
        }
        let result = made.call(json!({})).await.unwrap();
        let tests = &result["diagnostics"]["metrics"]["tests"];
        assert_eq!(tests["affected"], 1);
        assert_eq!(tests["unknown"], 1);
        assert_eq!(tests["eligible"], 2);
    });
}

#[test]
fn stalls_without_wake_facts_count_once_per_order_in_diagnostics_and_cases() {
    run(async {
        let made = Studied::new(0, true, Some(&[measured("stall")]));
        for slug in ["n0", "n1"] {
            closed(
                &made.env,
                &made.repo,
                slug,
                None,
                &[("stalled", json!({})), ("stalled", json!({}))],
            );
        }
        closed(&made.env, &made.repo, "woke", None, &[("wake", json!({}))]);
        closed(&made.env, &made.repo, "unknown", None, &[]);
        let page = made.call(json!({})).await.unwrap();
        let diag = &page["diagnostics"];
        let stall = &diag["metrics"]["stall"];
        assert_eq!(stall["eligible"], 3);
        assert_eq!(stall["unknown"], 1);
        assert_eq!(stall["affected"], 2);
        assert_eq!(
            diag["recurring"],
            json!([{"metric":"stall","affected":2,"projects":["p1"]}])
        );
        made.call(json!({"act":"run"})).await.unwrap();
        made.settled().await;
        let case = made
            .call(json!({"act":"experiment","id":"i1-1"}))
            .await
            .unwrap();
        assert_eq!(case["signals"]["eligible"], 3);
        assert_eq!(case["signals"]["affected"], 2);
    });
}

#[test]
fn diagnostics_follow_closing_events_across_clock_changes_and_late_costs() {
    run(async {
        let made = Studied::new(0, true, None);
        // First to start, last to close, with the clock set back.
        dated(
            &made,
            &made.repo,
            "long",
            "2001-01-01T00:00:00.000Z",
            &[("wake", json!({}))],
        );
        for n in 0..40 {
            closed(
                &made.env,
                &made.repo,
                &format!("recent{n}"),
                None,
                &[("wake", json!({}))],
            );
        }
        db(&made.env)
            .execute_batch(
                "INSERT INTO factory_facts(order_id,source_key,kind,producer,body,observed_at)
             VALUES ('o-long','stall','stalled','daemon','{}','2001'),
                    ('o-long','done','phase','daemon','{\"phase\":\"delivered\"}','2001'),
                    ('o-recent0','cost','cost','daemon','{}','2099');",
            )
            .unwrap();
        let page = made.call(json!({})).await.unwrap();
        let sample = &page["diagnostics"];
        assert_eq!(sample["orders"], 40);
        assert_eq!(sample["truncated"], true);
        assert_eq!(sample["metrics"]["stall"]["affected"], 1);
        let storage = &made.env.storage;
        assert_eq!(storage.closed_orders(None, 1).unwrap()[0].id, "o-long");
        let rest = storage.closed_orders(Some("o-long"), 40).unwrap();
        assert_eq!(rest.len(), 40);
        assert_eq!(rest[0].id, "o-recent39");
        assert_eq!(rest[39].id, "o-recent0");
        assert_eq!(storage.closed_orders_of("p1", 1).unwrap()[0].id, "o-long");
    });
}

#[test]
fn clean_review_metrics_require_coverage_of_every_submitted_change() {
    run(async {
        let made = Studied::new(0, true, None);
        let submission = |change: &str| ("submit", json!({"change":change}));
        let review = |axis: &str, change: &str, status: &str, verdict: &str| {
            (
                "review_end",
                json!({"axis":axis,"change":change,"status":status,"verdict":verdict,"findings":[]}),
            )
        };
        for (slug, later, reviewed, threat, first) in [
            ("complete", "two", "two", "complete", "GO"),
            ("one-axis", "two", "two", "void", "GO"),
            ("blocking", "two", "", "", "BLOCK"),
            ("other-change", "two", "other", "complete", "GO"),
            ("no-change-id", "", "", "", "GO"),
        ] {
            let mut facts = vec![
                submission("one"),
                review("logic", "one", "complete", first),
                review("threat", "one", "complete", first),
                submission(later),
            ];
            if !reviewed.is_empty() {
                facts.push(review("logic", reviewed, "complete", "GO"));
                facts.push(review("threat", reviewed, threat, "GO"));
            }
            closed(&made.env, &made.repo, slug, None, &facts);
        }
        let diagnostics = made.call(json!({})).await.unwrap();
        let metrics = &diagnostics["diagnostics"]["metrics"];
        for (axis, eligible, unknown) in [("review", 3, 2), ("threat", 5, 0)] {
            assert_eq!(metrics[axis]["eligible"], eligible, "{axis}");
            assert_eq!(metrics[axis]["unknown"], unknown, "{axis}");
            assert_eq!(metrics[axis]["affected"], 1, "{axis}");
        }
    });
}

#[test]
fn threat_metrics_require_each_review_only_where_the_workflow_requires_it() {
    run(async {
        let made = Studied::new(0, true, None);
        let always = json!({"threatAlways":true});
        for (slug, line, opened, covered, verdict) in [
            ("carry-over", None, false, false, "GO"),
            ("always-missing", Some(&always), false, false, "GO"),
            ("opened-missing", None, true, false, "GO"),
            ("always-reviewed", Some(&always), false, true, "GO"),
            ("opened-reviewed", None, true, true, "GO"),
            ("always-blocked", Some(&always), false, false, "BLOCK"),
        ] {
            let mut further = handed_over(&json!([]), &json!([]));
            further[0].1["change"] = json!("two");
            further[1].1["pull"]["change"] = json!("two");
            if opened {
                further[1].1["pull"]["opened"] = json!("privileged/route.rs");
            }
            let review = |change: &str, verdict: &str| {
                (
                    "review_end",
                    json!({"axis":"threat","change":change,"status":"complete","verdict":verdict,"findings":[]}),
                )
            };
            let mut facts = vec![("submit", json!({"change":"one"})), review("one", verdict)];
            facts.extend(further);
            if covered {
                facts.push(review("two", "GO"));
            }
            closed(&made.env, &made.repo, slug, line, &facts);
        }
        let shown = made.call(json!({})).await.unwrap();
        let threat = &shown["diagnostics"]["metrics"]["threat"];
        assert_eq!(threat["affected"], 1);
        assert_eq!(threat["eligible"], 4);
        assert_eq!(threat["unknown"], 2);
    });
}

#[test]
fn expectation_evidence_comes_from_the_last_complete_logic_review() {
    run(async {
        let made = Studied::new(0, true, None);
        let review = |state: &str| {
            let mut end = json!({"axis":"logic","change":"c","status":"complete","findings":[],
                "expectations":{"expected":{"state":"shown"}}});
            if !state.is_empty() {
                end["expectations"]["mustNotChange"] = json!({"state":state});
            }
            ("review_end", end)
        };
        for (slug, first, last) in [
            ("unchecked", "shown", "unchecked"),
            ("missing", "shown", ""),
            ("fixed", "contradicted", "shown"),
            ("broken", "shown", "contradicted"),
        ] {
            let facts = [
                (
                    "phase",
                    json!({"expected":"works","mustNotChange":"still works"}),
                ),
                review(first),
                review(last),
                ("review_end", json!({"axis":"logic","status":"failed"})),
                (
                    "review_end",
                    json!({"axis":"threat","status":"complete","findings":[]}),
                ),
            ];
            closed(&made.env, &made.repo, slug, None, &facts);
            let pull = handed_over(&json!([]), &json!([]))[1].1["pull"].to_string();
            db(&made.env)
                .execute(
                    "UPDATE factory_orders SET seen=?1 WHERE id=?2",
                    rusqlite::params![pull, format!("o-{slug}")],
                )
                .unwrap();
        }
        let diagnostics = made.call(json!({})).await.unwrap();
        let metrics = &diagnostics["diagnostics"]["metrics"];
        assert_eq!(metrics["expectation"]["eligible"], 2);
        assert_eq!(metrics["expectation"]["affected"], 1);
        assert_eq!(metrics["expectation"]["unknown"], 2);
        assert_eq!(metrics["review"]["eligible"], 4);
    });
}

#[test]
fn expectation_metrics_retain_current_contradictions_despite_unchecked_expectations() {
    run(async {
        let made = Studied::new(0, true, None);
        for (slug, phase, change, behind, submitted, unchanged) in [
            ("current", "delivered", "c", false, "c", "shown"),
            ("new-version", "delivered", "d", false, "d", "shown"),
            ("stale-pull", "delivered", "c", false, "d", "shown"),
            ("abandoned", "abandoned", "c", false, "c", "shown"),
            ("merge-moved", "delivered", "c", true, "c", "shown"),
            ("unchecked", "delivered", "c", false, "c", "unchecked"),
        ] {
            let facts = [
                (
                    "phase",
                    json!({"expected":"works", "mustNotChange":"still works"}),
                ),
                ("submit", json!({"change":"c"})),
                (
                    "review_end",
                    json!({"axis":"logic","change":"c","status":"complete","findings":[],
                    "expectations":{"expected":{"state":"contradicted"},"mustNotChange":{"state":unchanged}}}),
                ),
                ("submit", json!({"change":submitted})),
            ];
            closed(&made.env, &made.repo, slug, None, &facts);
            let mut pull = handed_over(&json!([]), &json!([]))[1].1["pull"].clone();
            pull["change"] = json!(change);
            pull["behind"] = json!(behind);
            db(&made.env)
                .execute(
                    "UPDATE factory_orders SET phase=?1,seen=?2 WHERE id=?3",
                    rusqlite::params![phase, pull.to_string(), format!("o-{slug}")],
                )
                .unwrap();
        }
        let shown = made.call(json!({})).await.unwrap();
        let expectation = &shown["diagnostics"]["metrics"]["expectation"];
        assert_eq!(expectation["affected"], 2);
        assert_eq!(expectation["eligible"], 2);
        assert_eq!(expectation["unknown"], 4);
    });
}

#[test]
fn diagnostics_keep_unknowns_out_of_the_denominator_and_count_planned_orders_only() {
    run(async {
        let made = Studied::new(0, true, None);
        let mut bad = vec![
            ("phase", json!({"expected":"works"})),
            ("plan", json!({})),
            ("wake", json!({})),
            ("stalled", json!({})),
            ("retry", json!({"contested":["logic"]})),
        ];
        bad.extend(handed_over(
            &json!([{"name":"test","state":"failed"}]),
            &json!(["test.js"]),
        ));
        bad.extend([
            ("review_end",json!({"axis":"logic","change":"c","status":"complete","findings":[{"severity":"high"}],"expectations":{"expected":{"state":"contradicted"}}})),
            ("review_end",json!({"axis":"threat","status":"complete","findings":[]})),
            ("cost",json!({"whole":false,"total":900})),
            ("phase",json!({"ownerQuestions":2})),
        ]);
        closed(&made.env, &made.repo, "bad", None, &bad);
        db(&made.env)
            .execute(
                "UPDATE factory_orders SET seen=? WHERE id='o-bad'",
                [bad.iter().find(|(kind, _)| *kind == "pull").unwrap().1["pull"].to_string()],
            )
            .unwrap();
        let mut no_rules = handed_over(&json!([{"name":"lint","state":"failed"}]), &json!([]));
        no_rules[1].1["pull"]["unruled"] = json!({"head":0,"since":0,"waits":false});
        no_rules.extend([
            ("plan", json!({})),
            ("cost", json!({"total":101,"whole":true})),
            ("phase", json!({"ownerQuestions":0})),
        ]);
        closed(&made.env, &made.repo, "bare", None, &no_rules);
        closed(&made.env, &made.repo, "empty", None, &[]);
        let diag = async || {
            let diagnostics = made.call(json!({})).await.unwrap()["diagnostics"].clone();
            let page = made.orders.page(None).unwrap();
            assert_eq!(page["study"]["diagnostics"], diagnostics);
            diagnostics
        };
        let initial = diag().await;
        assert_eq!(initial["pilot"]["planned"], 2);
        assert_eq!(initial["pilot"]["decision"], "undecided");
        assert_eq!(initial["metrics"]["rework"]["eligible"], 0);
        assert!(initial["metrics"]["rework"]["interval"].is_null());
        for metric in [
            "check",
            "tests",
            "review",
            "expectation",
            "attention",
            "stall",
        ] {
            assert_eq!(
                initial["metrics"][metric]["affected"], 1,
                "{metric} {initial}"
            );
        }
        assert_eq!(initial["metrics"]["attention"]["eligible"], 2);
        assert_eq!(initial["metrics"]["check"]["eligible"], 1);
        assert_eq!(initial["metrics"]["check"]["unknown"], 2);
        assert_eq!(initial["metrics"]["threat"]["affected"], 0);
        assert_eq!(initial["unruled"], 1);
        assert_eq!(initial["contested"], 1);
        assert_eq!(initial["questions"], 2);
        assert_eq!(
            initial["cost"],
            json!({"whole":1,"partial":1,"missing":1,"tokens":101})
        );
        let incident = json!({"kind":"outcome","outcome":"reverted","cause":"plan"});
        for id in ["o-bad", "o-empty"] {
            made.call(record(id, 0, incident.clone())).await.unwrap();
        }
        let updated = diag().await;
        assert_eq!(updated["pilot"]["failures"], 1);
        assert_eq!(updated["pilot"]["decision"], "undecided");
        assert_eq!(updated["metrics"]["rework"]["affected"], 2);
        assert_eq!(updated["metrics"]["rework"]["eligible"], 2);
        let lo = updated["metrics"]["rework"]["interval"][0]
            .as_f64()
            .unwrap();
        assert!((0.34..0.35).contains(&lo));
        made.call(record("o-bare", 0, incident)).await.unwrap();
        assert_eq!(diag().await["pilot"]["decision"], "reopen");
    });
}

#[test]
fn study_guard_keeps_counters_when_model_labels_vary() {
    run(async {
        let made = Studied::new(2, true, None);
        let row = |id: &str, requested: Value, effective: Value| {
            json!({
                "order":id, "complete":true, "traces":1, "harnesses":["claude"],
                "repeatedReads":1, "repeatedCalls":0, "failedCalls":0,
                "requestedModels":requested,"effectiveModels":effective
            })
        };
        made.answers(
            &json!([
                row(
                    "o-n0",
                    json!(["provider/model[1m]@beta"]),
                    json!(["claude-sonnet@20250514"])
                ),
                row(
                    "o-n1",
                    json!([
                        "model with spaces",
                        "sonnet[1m]",
                        "/home/private",
                        "someone@example.test"
                    ]),
                    json!(["", "x".repeat(121), "ordinary"])
                )
            ]),
            &[],
        );
        made.call(json!({"act":"run"})).await.unwrap();
        let reply = made.settled().await;
        let metrics = &reply["diagnostics"]["metrics"];
        assert_eq!(metrics["context"]["eligible"], 2);
        assert_eq!(metrics["tool"]["eligible"], 2);
        let body = made.env.storage.last_study().unwrap().unwrap().body;
        let coverage = &body["coverage"];
        assert_eq!(
            coverage["o-n0"]["requestedModels"],
            json!(["provider/model[1m]@beta"])
        );
        assert_eq!(
            coverage["o-n0"]["effectiveModels"],
            json!(["claude-sonnet@20250514"])
        );
        assert_eq!(coverage["o-n1"]["requestedModels"], json!(["sonnet[1m]"]));
        assert_eq!(coverage["o-n1"]["effectiveModels"], json!(["ordinary"]));
    });
}

const NODE_STUDY: &str = r#"#!/usr/bin/env node
const fs = require('node:fs');
const { dirname, join } = require('node:path');
const here = dirname(process.argv[1]);
fs.appendFileSync(join(here, 'studies'), 'called\n');
fs.copyFileSync(process.argv[3], join(here, 'asked.json'));
fs.copyFileSync(join(here, 'study.json'), process.argv[5]);
"#;

#[test]
fn study_guard_does_not_attribute_a_reader_changed_while_running() {
    run(async {
        let made = Studied::new(1, true, Some(&[]));
        let lib = made.scripts.join("lib");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(lib.join("factory-events.mjs"), "initial reader").unwrap();
        let script = format!(
            "{NODE_STUDY}\nfs.writeFileSync(join(here, 'lib/factory-events.mjs'), 'changed');\n"
        );
        std::fs::write(made.scripts.join("factory-study"), script).unwrap();
        made.call(json!({"act":"run"})).await.unwrap();
        let reply = made.settled().await;
        assert_eq!(reply["last"]["status"], "complete");
        assert!(reply["last"]["reader"].is_null());
        closed(&made.env, &made.repo, "again", None, &[]);
        made.call(json!({"act":"run"})).await.unwrap();
        let stable = made.settled().await;
        assert_eq!(stable["last"]["reader"].as_str().unwrap().len(), 64);
    });
}

#[test]
fn a_present_reader_module_without_a_digest_invalidates_the_reader() {
    run(async {
        let made = Studied::new(1, true, Some(&[]));
        let lib = made.scripts.join("lib");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(made.scripts.join("factory-study"), NODE_STUDY).unwrap();
        let module = lib.join("factory-events.mjs");
        std::fs::write(&module, vec![b'x'; 2 * 1024 * 1024 + 1]).unwrap();
        made.call(json!({"act":"run"})).await.unwrap();
        let first = made.settled().await;
        assert_eq!(first["last"]["status"], "complete");
        assert!(first["last"]["reader"].is_null());

        closed(&made.env, &made.repo, "again", None, &[]);
        std::fs::write(lib.join("verified-usage.mjs"), "present").unwrap();
        std::fs::remove_file(&module).unwrap();
        std::os::unix::fs::symlink("missing", &module).unwrap();
        made.call(json!({"act":"run"})).await.unwrap();
        assert!(made.settled().await["last"]["reader"].is_null());
    });
}

#[test]
fn a_symlinked_reader_tracks_the_modules_beside_its_target() {
    run(async {
        let made = Studied::new(1, true, Some(&[]));
        let entry = made.scripts.join("factory-study");
        let target = made.scripts.join("checkout/factory-study");
        let module = "lib/factory-events.mjs";
        for dir in [made.scripts.as_path(), target.parent().unwrap()] {
            std::fs::create_dir_all(dir.join("lib")).unwrap();
            std::fs::write(dir.join(module), "initial").unwrap();
        }
        std::fs::rename(&entry, &target).unwrap();
        std::os::unix::fs::symlink("checkout/factory-study", &entry).unwrap();
        let change = |path: &str| {
            let script = format!(
                "{NODE_STUDY}\nfs.writeFileSync(join(here, {}), 'changed');\n",
                json!(path)
            );
            std::fs::write(&target, script).unwrap();
        };
        change(&format!("checkout/{module}"));
        made.call(json!({"act":"run"})).await.unwrap();
        let changed = made.settled().await;
        assert_eq!(changed["last"]["status"], "complete");
        assert!(changed["last"]["reader"].is_null());

        // Only the file beside the link changes on the second run.
        closed(&made.env, &made.repo, "again", None, &[]);
        change(module);
        made.call(json!({"act":"run"})).await.unwrap();
        let stable = made.settled().await;
        assert_eq!(stable["last"]["reader"].as_str().unwrap().len(), 64);
    });
}

#[test]
fn an_opaque_reader_wrapper_has_no_reader_fingerprint() {
    run(async {
        let made = Studied::new(1, true, Some(&[]));
        let reader = made.scripts.join("actual-reader");
        std::fs::write(&reader, STUDY).unwrap();
        std::fs::set_permissions(&reader, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(
            made.scripts.join("factory-study"),
            "#!/bin/sh\nexec \"$(dirname \"$0\")/actual-reader\" \"$@\"\n",
        )
        .unwrap();
        made.call(json!({"act":"run"})).await.unwrap();
        let reply = made.settled().await;
        assert_eq!(reply["last"]["status"], "complete");
        assert!(reply["last"]["reader"].is_null());
    });
}

#[test]
fn partial_or_conflicting_trace_coverage_never_counts_as_a_clean_run() {
    run(async {
        let made = Studied::new(4, true, None);
        let mut coverage = json!([]);
        for (id, complete, traces) in [
            ("o-n0", true, 1),
            ("o-n1", false, 1),
            ("o-n2", true, 0),
            ("o-n3", true, 1),
            ("o-n3", true, 1),
        ] {
            coverage.as_array_mut().unwrap().push(json!({"order":id,"complete":complete,"traces":traces,"repeatedReads":1,"repeatedCalls":0,"failedCalls":0}));
        }
        made.answers(&coverage, &[]);
        made.call(json!({"act":"run"})).await.unwrap();
        let reply = made.settled().await;
        let metrics = &reply["diagnostics"]["metrics"];
        assert_eq!(metrics["context"]["eligible"], 1);
        assert_eq!(metrics["context"]["affected"], 1);
        assert_eq!(metrics["tool"]["eligible"], 1);
        assert_eq!(metrics["tool"]["affected"], 0);
        let storage = &made.env.storage;
        let body = storage.last_study().unwrap().unwrap().body;
        assert_eq!(body["partial"], 2);
        assert_eq!(body["coverage"]["o-n0"]["repeatedReads"], 1);
        assert!(body["coverage"]["o-n3"].is_null());
    });
}

fn measured(metric: &str) -> Value {
    let mut found = improvement("repair", "p1");
    found["metric"] = json!(metric);
    found["remedy"] = json!("test");
    found
}

fn dated(made: &Studied, repo: &str, slug: &str, at: &str, facts: &[(&str, Value)]) {
    closed(&made.env, repo, slug, None, facts);
    db(&made.env)
        .execute(
            "UPDATE factory_orders SET created_at=?1,closed_at=?1 WHERE slug=?2",
            [at, slug],
        )
        .unwrap();
}

/// Admit the discovery batch after its references, even if a fixture
/// gives the references earlier timestamps.
fn discovery_batch(made: &Studied) {
    for n in 0..10 {
        closed(
            &made.env,
            &made.repo,
            &format!("n{n}"),
            None,
            &[("submit", json!({"checks":"npm test"}))],
        );
    }
}

#[test]
fn the_next_reply_applies_a_correction_to_every_overlapping_window() {
    run(async {
        let mut plan = measured("plan");
        plan["slug"] = json!("plan");
        let made = Studied::new(0, true, Some(&[measured("rework"), plan]));
        dated(
            &made,
            &made.repo,
            "prior",
            "2026-10-01T00:00:00.000Z",
            &[("plan", json!({}))],
        );
        discovery_batch(&made);
        let first = made.sweep().await;
        assert_eq!(first["improvements"].as_array().unwrap().len(), 2);
        let mut revision = 0;
        for (outcome, cause, affected) in [("reverted", "plan", 1), ("clear", "unknown", 0)] {
            let change = json!({"kind": "outcome", "outcome": outcome, "cause": cause});
            made.call(record("o-prior", revision, change))
                .await
                .unwrap();
            revision = assessment(&made.orders, "o-prior")["revision"]
                .as_i64()
                .unwrap();
            let reply = made.call(json!({})).await.unwrap();
            assert_eq!(reply["diagnostics"]["pilot"]["failures"], affected);
            for item in reply["improvements"].as_array().unwrap() {
                let before = &item["learning"]["comparison"]["before"];
                assert_eq!(before["ids"], json!(["o-prior"]));
                for metric in ["plan", "rework"] {
                    assert_eq!(before["metrics"][metric]["affected"], affected);
                    assert_eq!(
                        reply["diagnostics"]["metrics"][metric]["affected"],
                        affected
                    );
                }
            }
        }
    });
}

#[test]
fn the_whole_discovery_batch_is_excluded_and_the_first_ten_comparable_orders_stay_put() {
    run(async {
        let mut found = measured("check");
        found["evidence"] = json!([{"order":"o-n0","quote":"failure in npm test"},{"order":"o-n1","quote":"failure in npm test"},{"order":"o-n2","quote":"failure in npm test"}]);
        let made = Studied::new(0, true, Some(&[found]));
        let early = "2026-10-01T00:00:00.000Z";
        let pass = handed_over(&json!([{"name":"test","state":"passed"}]), &json!([]));
        dated(&made, &made.repo, "old", early, &failed("test"));
        dated(&made, "elsewhere", "foreign", early, &pass);
        for n in 0..10 {
            closed(&made.env, &made.repo, &format!("n{n}"), None, &pass);
        }
        let id = work(&made).await;
        let reply = proposal(&made).await;
        let comparison = &reply["learning"]["comparison"];
        assert_eq!(comparison["trigger"], 10);
        assert_eq!(comparison["before"]["ids"], json!(["o-old"]));
        assert_eq!(comparison["before"]["metrics"]["check"]["affected"], 1);
        assert!(comparison["after"].is_null());
        db(&made.env)
            .execute(
                "UPDATE factory_orders SET phase='delivered',closed_at=created_at WHERE id=?",
                [&id],
            )
            .unwrap();
        made.call(record("i1-1", revision(&reply), json!({"kind":"activate"})))
            .await
            .unwrap();
        let active = proposal(&made).await;
        let at = active["learning"]["activatedAt"].as_i64().unwrap();
        let next = fleet::time::iso_string(at + 1);
        dated(&made, &made.repo, "absent", &next, &[]);
        dated(&made, "elsewhere", "other", &next, &failed("test"));
        for n in 0..11 {
            let at = fleet::time::iso_string(at + 2 + n);
            let fail = failed("test");
            dated(
                &made,
                &made.repo,
                &format!("a{n}"),
                &at,
                if n == 10 { &fail } else { &pass },
            );
        }
        let after = &proposal(&made).await["learning"]["comparison"]["after"];
        assert_eq!(after["metrics"]["check"]["affected"], 0, "{after}");
        assert_eq!(after["metrics"]["check"]["eligible"], 10);
        assert_eq!(after["unknown"], 1);
        assert_eq!(after["scanned"], 11);
        assert_eq!(after["truncated"], true);
        assert_eq!(after["cost"]["missing"], 10);
        assert_eq!(after["ids"][9], "o-a9");
    });
}

#[test]
fn a_new_study_gets_scoped_decisions_and_outcomes_without_copying_unrelated_briefs() {
    run(async {
        let made = Studied::new(1, true, Some(&[measured("rework")]));
        made.call(json!({"act":"run"})).await.unwrap();
        made.settled().await;
        made.call(record(
            "i1-1",
            0,
            json!({"kind":"dismiss","reason":"costly"}),
        ))
        .await
        .unwrap();
        made.answers(&json!([]), &[]);
        let read = async || {
            made.call(json!({"act":"run"})).await.unwrap();
            made.settled().await;
            serde_json::from_slice::<Value>(
                &std::fs::read(made.scripts.join("asked.json")).unwrap(),
            )
            .unwrap()
        };
        closed(&made.env, "elsewhere", "other", None, &[]);
        assert_eq!(read().await["settled"], json!([]));
        // A busy unrelated repository cannot fill the whole feedback window.
        db(&made.env)
            .execute(
                "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<21)
                 INSERT INTO factory_improvements (id,study,body,state,decided_at)
                 SELECT 'other-'||i,2,?,'dismissed','2099-01-01' FROM n",
                [json!({"title":"Unrelated","evidence":[{"order":"o-other"}]}).to_string()],
            )
            .unwrap();
        closed(&made.env, &made.repo, "again", None, &failed("test"));
        made.call(record(
            "o-again",
            0,
            json!({"kind":"outcome","outcome":"corrected","cause":"execution"}),
        ))
        .await
        .unwrap();
        let asked = read().await;
        assert_eq!(asked["settled"].as_array().unwrap().len(), 1);
        assert_eq!(asked["settled"][0]["reason"], "costly");
        assert_eq!(asked["settled"][0]["metric"], "rework");
        assert_eq!(asked["orders"][0]["outcome"]["cause"], "execution");
        assert_eq!(asked["orders"][0]["signals"]["check"], 1);
        assert!(asked["diagnostics"]["metrics"]["check"]["eligible"].is_u64());
    });
}

#[test]
fn a_step_keeps_its_history_when_the_owner_rewords_its_ask() {
    run(async {
        let made = Studied::new(0, true, None);
        let step = |ask: &str| json!({"steps":[{"name":"weakened-tests","ask":ask}]});
        let prior = step("Name the removed tests.");
        for slug in ["one", "two"] {
            closed(
                &made.env,
                &made.repo,
                slug,
                Some(&prior),
                &handed_over(&json!([]), &json!(["test.js"])),
            );
        }
        let line = line_of(&made.orders);
        let changed = set_line(
            &made.orders,
            &line["revision"],
            &step("Explain every removed test."),
        )
        .unwrap();
        let rule = &changed["health"]["rules"][0];
        assert_eq!(rule["label"], "weakened-tests");
        assert_eq!(rule["exposures"], 2);
        assert_eq!(rule["eligible"], 2);
        assert_eq!(rule["recurrences"], 2);
        assert_eq!(rule["suggestion"], "promote");
    });
}

#[test]
fn rule_exposure_breaks_equal_start_times_by_admission_even_when_closures_are_reversed() {
    run(async {
        let made = Studied::new(0, true, None);
        let rule = json!({"guidance":["Use a stable fixture"]});
        let revision = line_of(&made.orders)["revision"].clone();
        set_line(&made.orders, &revision, &rule).unwrap();
        closed(&made.env, &made.repo, "first", Some(&rule), &[]);
        closed(&made.env, &made.repo, "second", None, &[]);
        db(&made.env)
            .execute(
                "UPDATE factory_orders SET closed_at='2026-12-02T00:00:00.000Z' WHERE slug='first'",
                [],
            )
            .unwrap();
        let health = || line_of(&made.orders)["health"]["rules"][0].clone();
        assert_eq!(health()["exposures"], 0);
        db(&made.env)
            .execute(
                "UPDATE factory_orders SET created_at='2026-11-30T00:00:00.000Z' WHERE slug='second'",
                [],
            )
            .unwrap();
        assert_eq!(
            health()["exposures"],
            0,
            "the newer admission did not carry the rule"
        );
        closed(&made.env, &made.repo, "third", Some(&rule), &[]);
        assert_eq!(health()["exposures"], 1);
    });
}

#[test]
fn a_clock_rollback_cannot_push_the_newest_admission_out_of_rule_history() {
    run(async {
        let made = Studied::new(0, true, None);
        let rule = json!({"guidance":["Use a stable fixture"]});
        let revision = line_of(&made.orders)["revision"].clone();
        set_line(&made.orders, &revision, &rule).unwrap();
        for n in 0..40 {
            closed(&made.env, &made.repo, &format!("old{n}"), Some(&rule), &[]);
        }
        dated(&made, &made.repo, "latest", "2001-01-01T00:00:00.000Z", &[]);
        let health = line_of(&made.orders)["health"]["rules"][0].clone();
        assert_eq!(health["exposures"], 0);
    });
}

#[test]
fn a_full_line_keeps_a_proposal_visible_and_reports_exposure_without_removing_a_rule() {
    run(async {
        let made = Studied::new(0, true, None);
        for n in 0..2 {
            closed(
                &made.env,
                &made.repo,
                &format!("lint{n}"),
                None,
                &failed("lint"),
            );
        }
        let line = line_of(&made.orders);
        let text = line["lessons"][0]["add"]["guidance"].clone();
        let full: Vec<_> = (0..10).map(|n| format!("Read file {n}")).collect();
        let full = set_line(&made.orders, &line["revision"], &json!({"guidance":full})).unwrap();
        assert_eq!(full["lessons"], json!([]));
        assert_eq!(
            full["health"]["capacity"]["guidance"],
            json!({"used":10,"max":10})
        );
        assert_eq!(full["health"]["blocked"][0]["id"], "check:lint");
        assert_eq!(full["health"]["blocked"][0]["add"]["guidance"], text);
        assert_eq!(full["health"]["rules"][0]["suggestion"], "consolidate");
        assert!(full["health"]["rules"][0]["lastUsed"].is_null());
        let page = made.orders.page(None).unwrap();
        assert!(page["lessons"]["p1"].is_null());
        assert_eq!(page["blockedLessons"]["p1"], 1);
        let active = json!({"guidance":[text]});
        set_line(&made.orders, &full["revision"], &active).unwrap();
        for n in 0..10 {
            closed(
                &made.env,
                &made.repo,
                &format!("unread{n}"),
                Some(&active),
                &[],
            );
        }
        let health = || line_of(&made.orders)["health"].clone();
        let rule = || health()["rules"][0].clone();
        assert_eq!(rule()["exposures"], 10);
        assert!(
            rule()["suggestion"].is_null(),
            "missing checks cannot prove a rule obsolete"
        );
        let pass = handed_over(&json!([{"name":"lint","state":"passed"}]), &json!([]));
        for n in 0..10 {
            closed(
                &made.env,
                &made.repo,
                &format!("passed{n}"),
                Some(&active),
                &pass,
            );
        }
        assert_eq!(rule()["suggestion"], "retire");
        assert!(rule()["lastUsed"].is_i64());
        for n in 0..2 {
            closed(
                &made.env,
                &made.repo,
                &format!("again{n}"),
                Some(&active),
                &failed("lint"),
            );
        }
        assert_eq!(rule()["suggestion"], "promote");
        assert_eq!(rule()["recurrences"], 2);
        assert_eq!(
            line_of(&made.orders)["workflow"]["guidance"],
            active["guidance"]
        );
    });
}

#[test]
fn a_study_keeps_its_pane_after_a_clock_rollback_but_not_a_predecessors_retained_pane() {
    run(async {
        let made = Studied::new(1, true, Some(&[]));
        let conn = db(&made.env);
        conn.execute_batch(
            "UPDATE factory_orders SET created_at='2026-12-01T00:10:00.000Z',
                closed_at='2026-12-01T00:20:00.000Z';",
        )
        .unwrap();
        let pane = |id, from, to| {
            conn.execute(
                "INSERT INTO sessions(id,run_id,kind,harness,cwd,thread,started_at,ended_at,outcome,launch)
                 VALUES(?1,?2,'pane','codex','/work','o-n0',?3,?4,'ended',json_object('home',?5))",
                rusqlite::params![id, made.env.run_id, from, to, format!("{}/codex", made.env.dir)],
            ).unwrap();
        };
        // The predecessor was pruned. Its retained session looks newer.
        pane(
            "other",
            "2026-12-01T00:13:00.000Z",
            "2026-12-01T00:14:00.000Z",
        );
        made.keep_threads();
        let from = "2026-12-01T00:05:00.000Z";
        let to = "2026-12-01T00:06:00.000Z";
        pane("ours", from, to);
        made.call(json!({"act":"run"})).await.unwrap();
        let shown = made.settled().await;
        let asked: Value =
            serde_json::from_slice(&std::fs::read(made.scripts.join("asked.json")).unwrap())
                .unwrap();
        let windows = &asked["orders"][0]["windows"];
        assert_eq!(windows.as_array().unwrap().len(), 1);
        assert_eq!(windows[0]["from"], from);
        assert_eq!(windows[0]["to"], to);
        assert_eq!(shown["last"]["tools"], json!({"codex":1}));
    });
}

#[test]
fn a_study_skips_the_sessions_of_pruned_and_reused_thread_ids() {
    run(async {
        let made = Studied::new(4, true, Some(&[]));
        let conn = db(&made.env);
        conn.execute_batch("UPDATE factory_orders SET created_at='2026-11-29T00:00:00.000Z'")
            .unwrap();
        made.keep_threads();
        conn.execute_batch(
            "DELETE FROM threads WHERE id='o-n0';
             UPDATE threads SET created_at='2026-11-30T00:00:00.000Z' WHERE id='o-n1';
             UPDATE threads SET project='p2' WHERE id='o-n2';",
        )
        .unwrap();
        for id in ["o-n0", "o-n1", "o-n2"] {
            made.session(id, "codex", "2026-11-30", "ended");
        }
        made.session("o-n3", "pi", "2026-11-30", "ended");
        conn.execute_batch("UPDATE sessions SET cwd='/work/'||thread")
            .unwrap();
        made.call(json!({"act":"run"})).await.unwrap();
        let shown = made.settled().await;
        let asked: Value =
            serde_json::from_slice(&std::fs::read(made.scripts.join("asked.json")).unwrap())
                .unwrap();
        for order in asked["orders"].as_array().unwrap() {
            if order["id"] == "o-n3" {
                assert_eq!(order["request"], "the original request");
                assert_eq!(order["windows"].as_array().unwrap().len(), 1);
            } else {
                assert_eq!(order["windows"], json!([]), "{order}");
                assert_eq!(order["omittedSessions"], 0);
                assert!(!order["request"].as_str().unwrap().contains("original"));
            }
        }
        assert_eq!(shown["last"]["tools"], json!({"pi":1, "unknown":3}));
    });
}

#[test]
fn trace_windows_exclude_aliases_of_a_shared_cwd_and_assign_a_handover_once() {
    run(async {
        let made = Studied::new(1, true, Some(&[]));
        let conn = db(&made.env);
        conn.execute(
            "UPDATE factory_orders SET created_at='2026-11-29T00:00:00.000Z'",
            [],
        )
        .unwrap();
        made.keep_threads();
        let real = Path::new(&made.env.dir).join("work");
        let alias = real.with_file_name("link");
        std::fs::create_dir_all(&real).unwrap();
        std::os::unix::fs::symlink(&real, &alias).unwrap();
        let from = "2026-11-30T00:00:00.000Z";
        let middle = "2026-11-30T00:01:00.000Z";
        let end = "2026-11-30T00:02:00.000Z";
        for (id, harness, cwd, thread, start, stop) in [
            ("own", "codex", &real, "o-n0", from, end),
            ("shared", "codex", &alias, "other", from, middle),
            ("first", "claude", &real, "o-n0", from, middle),
            ("second", "claude", &alias, "o-n0", middle, end),
        ] {
            conn.execute("INSERT INTO sessions(id, run_id,kind,harness,cwd,thread,started_at,ended_at,outcome,launch)
                VALUES(?1,?2,'pane',?3,?4,?5,?6,?7,'ended',json_object('home',?8))",
                rusqlite::params![id,made.env.run_id,harness,cwd.to_str().unwrap(),thread,start,stop,format!("{}/{harness}",made.env.dir)]).unwrap();
        }
        made.call(json!({"act":"run"})).await.unwrap();
        made.settled().await;
        let asked: Value =
            serde_json::from_slice(&std::fs::read(made.scripts.join("asked.json")).unwrap())
                .unwrap();
        let order = &asked["orders"][0];
        let windows = order["windows"].as_array().unwrap();
        assert_eq!(order["omittedSessions"], 1);
        assert_eq!(windows.len(), 2);
        assert!(windows.iter().all(|pane| pane["harness"] == "claude"));
        assert_eq!(windows[0]["to"], "2026-11-30T00:00:59.999Z");
        assert_eq!(windows[1]["from"], middle);
        assert_eq!(windows[1]["to"], end);
    });
}

#[test]
fn an_overlap_at_a_handover_omits_both_ambiguous_windows() {
    run(async {
        let made = Studied::new(1, true, Some(&[]));
        let conn = db(&made.env);
        conn.execute(
            "UPDATE factory_orders SET created_at='2026-11-29T00:00:00.000Z'",
            [],
        )
        .unwrap();
        made.keep_threads();
        for (id, thread, start, stop) in [
            ("before", "o-n0", "00:00", "00:02"),
            ("overlap", "other", "00:01", "00:03"),
            ("after", "o-n0", "00:02", "00:04"),
        ] {
            conn.execute(
                "INSERT INTO sessions(id,run_id,kind,harness,cwd,thread,started_at,ended_at,outcome,launch)
                 VALUES(?1,?2,'pane','codex',?3,?4,?5,?6,'ended',json_object('home',?7))",
                rusqlite::params![id, made.env.run_id, made.repo, thread,
                    format!("2026-11-30T{start}:00.000Z"), format!("2026-11-30T{stop}:00.000Z"),
                    format!("{}/codex", made.env.dir)],
            ).unwrap();
        }
        made.call(json!({"act":"run"})).await.unwrap();
        made.settled().await;
        let asked: Value =
            serde_json::from_slice(&std::fs::read(made.scripts.join("asked.json")).unwrap())
                .unwrap();
        assert_eq!(asked["orders"][0]["omittedSessions"], 2);
        assert_eq!(asked["orders"][0]["windows"], json!([]));
    });
}

#[test]
fn a_session_starting_during_a_study_window_can_overlap_after_a_clock_rollback() {
    run(async {
        for (start, omitted) in [("00:01", 0), ("00:03", 1)] {
            let made = Studied::new(1, true, Some(&[]));
            let conn = db(&made.env);
            conn.execute(
                "UPDATE factory_orders SET created_at='2026-11-29T00:00:00.000Z'",
                [],
            )
            .unwrap();
            made.keep_threads();
            for (id, thread, from, to) in [
                ("ours", "o-n0", "00:02", "00:04"),
                ("other", "other", start, "00:02"),
            ] {
                conn.execute(
                    "INSERT INTO sessions(id,run_id,kind,harness,cwd,thread,started_at,ended_at,outcome,launch)
                     VALUES(?1,?2,'pane','codex',?3,?4,?5,?6,'ended',json_object('home',?7))",
                    rusqlite::params![id, made.env.run_id, made.repo, thread,
                        format!("2026-11-30T{from}:00.000Z"), format!("2026-11-30T{to}:00.000Z"),
                        format!("{}/codex", made.env.dir)],
                ).unwrap();
            }
            made.call(json!({"act":"run"})).await.unwrap();
            made.settled().await;
            let asked: Value =
                serde_json::from_slice(&std::fs::read(made.scripts.join("asked.json")).unwrap())
                    .unwrap();
            let order = &asked["orders"][0];
            assert_eq!(order["omittedSessions"], omitted);
            assert_eq!(order["windows"].as_array().unwrap().len(), 1 - omitted);
        }
    });
}

fn written_at(path: &Path, at: i64) {
    let modified = std::time::UNIX_EPOCH + std::time::Duration::from_millis(at.try_into().unwrap());
    std::fs::File::open(path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
}

#[test]
fn a_study_does_not_read_the_current_home_for_an_unrecorded_launch() {
    run(async {
        let made = Studied::new(1, true, Some(&[]));
        let conn = db(&made.env);
        conn.execute(
            "UPDATE factory_orders SET created_at='2026-11-29T00:00:00.000Z'",
            [],
        )
        .unwrap();
        made.keep_threads();
        let folder = Path::new(&made.env.dir).join("codex/sessions/2026/11/30");
        std::fs::create_dir_all(&folder).unwrap();
        let transcript = folder.join("rollout-current-home.jsonl");
        let start = fleet::time::parse_ms("2026-11-30T00:00:00.000Z").unwrap();
        std::fs::write(
            &transcript,
            "{\"type\":\"session_meta\",\"payload\":{\"cwd\":\"/work\",\"source\":\"cli\"}}\n",
        )
        .unwrap();
        written_at(&transcript, start + 500);
        for (index, launch) in [
            None,
            Some("unreadable"),
            Some(r#"{"harness":{"kind":"codex"}}"#),
            Some(r#"{"home":null}"#),
        ]
        .into_iter()
        .enumerate()
        {
            let from = start + i64::try_from(index).unwrap() * 2_000;
            conn.execute(
                "INSERT INTO sessions(id, run_id, kind, harness, cwd, thread, started_at, ended_at, outcome, launch)
                 VALUES(?1,?2,'pane','codex','/work','o-n0',?3,?4,'ended',?5)",
                rusqlite::params![format!("pane-{index}"), made.env.run_id,
                    fleet::time::iso_string(from), fleet::time::iso_string(from + 1_000), launch],
            ).unwrap();
        }
        made.call(json!({"act":"run"})).await.unwrap();
        made.settled().await;
        let input = std::fs::read(made.scripts.join("asked.json")).unwrap();
        let asked: Value = serde_json::from_slice(&input).unwrap();
        assert_eq!(asked["orders"][0]["windows"], json!([]));
        assert_eq!(asked["orders"][0]["omittedSessions"], 4);
    });
}

#[test]
fn study_windows_use_real_session_bounds_and_only_owned_files_with_no_concurrent_session() {
    run(async {
        let made = Studied::new(1, true, Some(&[]));
        let conn = db(&made.env);
        conn.execute(
            "UPDATE factory_orders SET created_at='2026-11-29T00:00:00.000Z'",
            [],
        )
        .unwrap();
        made.keep_threads();
        let from = "2026-11-30T00:00:00.000Z";
        let to = "2026-11-30T00:12:34.000Z";
        for (id, harness, thread) in [
            ("s10", "codex", "o-n0"),
            ("s11", "pi", "o-n0"),
            ("s12", "pi", "other"),
            ("s13", "claude", "o-n0"),
        ] {
            let launch = json!({
                "harness":{"kind":"codex","model":"proposed","args":["private-argument"]},
                "home":null,
                "traceHome":format!("{}/{harness}", made.env.dir)
            });
            conn.execute("INSERT INTO sessions(id, run_id,kind,harness,cwd,thread,started_at,ended_at,outcome,launch) VALUES(?1,?2,'pane',?3,'/work',?4,?5,?6,'ended',?7)",
                rusqlite::params![id,made.env.run_id,harness,thread,from,to,launch.to_string()]).unwrap();
        }
        let folder = Path::new(&made.env.dir).join("codex/sessions/2026/11/30");
        std::fs::create_dir_all(&folder).unwrap();
        for (name, cwd, source) in [
            ("one", "/work", "cli"),
            ("else", "/else", "cli"),
            ("exec", "/work", "exec"),
        ] {
            let path = folder.join(format!("rollout-{name}.jsonl"));
            std::fs::write(
                &path,
                format!(
                    "{}\n",
                    json!({"type":"session_meta","payload":{"cwd":cwd,"source":source}})
                ),
            )
            .unwrap();
            written_at(&path, fleet::time::parse_ms(to).unwrap());
        }
        // More sessions than the per-window limit, all in this same directory,
        // but none can supply evidence for the order that just ended.
        let contents = std::fs::read(folder.join("rollout-one.jsonl")).unwrap();
        for n in 0..65 {
            let path = folder.join(format!("rollout-after-{n}.jsonl"));
            // Keep the new files' real times. Setting a historical mtime can
            // also change a fixture's birth time.
            std::fs::write(path, &contents).unwrap();
        }
        made.call(json!({"act":"run"})).await.unwrap();
        made.settled().await;
        let asked: Value =
            serde_json::from_slice(&std::fs::read(made.scripts.join("asked.json")).unwrap())
                .unwrap();
        let order = &asked["orders"][0];
        let windows = order["windows"].as_array().unwrap();
        assert_eq!(windows.len(), 2, "{order}");
        assert_eq!(order["omittedSessions"], 1);
        assert!(
            order["sessions"].as_array().unwrap().is_empty(),
            "old readers cannot guess ownership"
        );
        let codex = windows
            .iter()
            .find(|win| win["harness"] == "codex")
            .unwrap();
        assert_eq!(codex["from"], from);
        assert_eq!(codex["to"], to);
        assert_eq!(codex["requestedModel"], "proposed");
        if folder
            .join("rollout-after-0.jsonl")
            .metadata()
            .unwrap()
            .created()
            .is_ok()
        {
            assert_eq!(codex["files"].as_array().unwrap().len(), 1);
            assert!(
                codex["files"][0]
                    .as_str()
                    .unwrap()
                    .ends_with("/rollout-one.jsonl")
            );
        } else {
            // With no birth times these could be resumptions. The 64-file cap applies.
            assert_eq!(codex.get("files"), Some(&Value::Null));
        }
        assert!(!asked.to_string().contains("private-argument"));
        assert!(
            !made
                .env
                .storage
                .last_study()
                .unwrap()
                .unwrap()
                .body
                .to_string()
                .contains("rollout-one")
        );
    });
}

#[test]
fn an_order_keeps_its_admission_versions_even_after_etabli_changes() {
    run(async {
        let made = Studied::new(0, true, None);
        std::fs::write(made.scripts.join("factory-study"), NODE_STUDY).unwrap();
        let lib = made.scripts.join("lib");
        std::fs::create_dir_all(&lib).unwrap();
        let parser = lib.join("factory-events.mjs");
        let usage = lib.join("verified-usage.mjs");
        let rules = made
            .scripts
            .parent()
            .unwrap()
            .join("workflow/agent-rules.md");
        std::fs::write(&rules, "first rules").unwrap();
        std::fs::write(&parser, "first reader").unwrap();
        std::fs::write(&usage, "first cache counter").unwrap();
        let order = start(&made.orders).await.unwrap();
        let id = id_of(&order);
        let read = || made.env.storage.order_facts(&id).unwrap()[1].body["provenance"].clone();
        let known = read();
        assert_eq!(known["fleet"], env!("CARGO_PKG_VERSION"));
        assert_eq!(
            known["recipe"],
            made.env.storage.order(&id).unwrap().unwrap().recipe_digest
        );
        assert_eq!(known["study"].as_str().unwrap().len(), 64);
        assert_eq!(known["rules"].as_str().unwrap().len(), 64);
        std::fs::write(&rules, "updated rules").unwrap();
        std::fs::write(&parser, "second reader").unwrap();
        let other = made
            .orders
            .start(Some(&params(&[
                ("slug", json!("another-order")),
                ("task", json!("Check the other workflow.")),
            ])))
            .await
            .unwrap();
        let next = made.env.storage.order_facts(&id_of(&other)).unwrap();
        assert_ne!(next[1].body["provenance"]["study"], known["study"]);
        assert_ne!(next[1].body["provenance"]["rules"], known["rules"]);
        assert_eq!(
            next[1].body["provenance"]["recipeFile"],
            known["recipeFile"]
        );
        assert_eq!(known["recipeFile"].as_str().unwrap().len(), 64);
        std::fs::write(&usage, "updated cache counter").unwrap();
        let changed = made
            .orders
            .start(Some(&params(&[
                ("slug", json!("recount")),
                ("task", json!("Count cache writes.")),
            ])))
            .await
            .unwrap();
        let last = made.env.storage.order_facts(&id_of(&changed)).unwrap();
        assert_ne!(
            last[1].body["provenance"]["study"],
            next[1].body["provenance"]["study"]
        );
        std::fs::write(made.scripts.join("factory-study"), "changed").unwrap();
        assert_eq!(read(), known);
        db(&made.env)
            .execute(
                "UPDATE factory_orders SET phase='abandoned',closed_at=created_at WHERE id=?",
                [&id],
            )
            .unwrap();
        let study = made.call(json!({})).await.unwrap();
        let settings = &study["diagnostics"]["provenance"];
        assert_eq!(settings["rules"], json!({"distinct":1, "unknown":0}));
        for key in ["model", "effort"] {
            let supplied = known["requested"][key]
                .as_str()
                .is_some_and(|s| !s.is_empty());
            assert_eq!(settings[key]["distinct"], u8::from(supplied));
        }
    });
}

fn lab() -> Option<std::path::PathBuf> {
    let dir = std::env::var_os("FLEET_ETABLI_EVALS")?;
    Some(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(dir)
            .canonicalize()
            .unwrap(),
    )
}

#[test]
fn factory_experiment_shares_the_study_reader_with_etabli() {
    let Some(lab) = lab() else { return };
    run(async {
        let made = Studied::new(0, true, None);
        closed(&made.env, &made.repo, "port", None, &[]);
        db(&made.env)
            .execute(
                "UPDATE factory_orders SET id='ofeedbeef1',thread='ofeedbeef1'",
                [],
            )
            .unwrap();
        made.keep_threads();
        made.session("ofeedbeef1", "pi", "2026-12-01", "ended");
        let dir = Path::new(&made.env.dir).join("pi/sessions/--work--");
        std::fs::create_dir_all(&dir).unwrap();
        let event = json!({"type":"message","timestamp":"2026-12-01T00:00:00.000Z","message":{"role":"assistant","model":"author-1","content":"The fixture is missing."}});
        std::fs::write(
            dir.join("log.jsonl"),
            format!("{}\n{event}\n", json!({"type":"session","cwd":"/work"})),
        )
        .unwrap();
        written_at(
            &dir.join("log.jsonl"),
            fleet::time::parse_ms("2026-12-01T00:00:00.000Z").unwrap(),
        );

        // Run Etabli, with two local reviewer executables and an isolated home.
        let bin = made.scripts.join("bin");
        std::fs::create_dir(&bin).unwrap();
        let mut measured = measured("tests");
        measured["evidence"] = json!([{"order":"ofeedbeef1","quote":"The fixture is missing."}]);
        let text = format!(
            "```json\n{}\n```\n\nSTATUS: complete",
            json!({"improvements":[measured]})
        );
        let answer = json!({"type":"assistant","message":{"model":"claude-opus-5-6","content":[{"type":"text","text":text}]}});
        let done = json!({"type":"result","subtype":"success","is_error":false,"result":text,"usage":{"input_tokens":5,"output_tokens":3}});
        std::fs::write(made.scripts.join("reply"), format!("{answer}\n{done}\n")).unwrap();
        for (name, script) in [
            ("claude", "cat >/dev/null; cat \"$HOME/reply\""),
            ("codex", "exit 1"),
        ] {
            let path = bin.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::os::unix::fs::symlink(
            lab.join("scripts/factory-study"),
            made.scripts.join("reader"),
        )
        .unwrap();
        std::fs::write(
            made.scripts.join("factory-study"),
            r#"#!/bin/sh
set -eu
export HOME="$(dirname "$0")"
export PATH="$HOME/bin:$PATH"
exec node "$HOME/reader" "$@"
"#,
        )
        .unwrap();
        made.call(json!({"act":"run"})).await.unwrap();
        let reply = made.settled().await;
        assert_eq!(reply["last"]["status"], "complete", "{reply}");
        assert!(reply["last"]["reader"].is_null(), "{reply}");
        assert_eq!(reply["improvements"][0]["metric"], "tests", "{reply}");
        assert_eq!(reply["last"]["traces"]["whole"], 1);
        let counts = made.env.storage.trace_counts("ofeedbeef1").unwrap();
        assert_eq!(counts["effectiveModels"], json!(["author-1"]));
        assert_eq!(counts["harnesses"], json!(["pi"]));
        assert!(counts["requestedModels"].as_array().unwrap().is_empty());
        assert!(!counts.to_string().contains("fixture"));
        assert!(made.env.storage.open_orders().unwrap().is_empty());
    });
}

#[test]
fn factory_experiment_exports_bounded_counts_with_no_incident_text_or_work() {
    run(async {
        let made = Studied::new(
            1,
            true,
            Some(&[measured("tests"), improvement("old", "p1")]),
        );
        made.call(json!({"act":"run"})).await.unwrap();
        made.settled().await;
        let export = |id: &str| made.call(json!({"act":"experiment","id":id}));
        let case = export("i1-1").await.unwrap();
        let digest = case["binding"].as_str().unwrap();
        assert_eq!(digest.len(), 64);
        assert!(digest.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(
            case,
            json!({
                "schema_version":1,"id":"i1-1","revision":0,"binding":digest,"metric":"tests",
                "suite":serde_json::from_str::<Value>(include_str!("../fixtures/factory/case.json")).unwrap()["suite"],
                "target":"project","signals":{"orders":1,"cited":1,"eligible":0,"affected":0}
            })
        );
        assert_eq!(export("i1-1").await.unwrap(), case);
        for id in ["i1-2", "i1-3", "missing"] {
            assert!(export(id).await.is_err());
        }
        made.call(record(
            "i1-1",
            0,
            json!({"kind":"dismiss","reason":"later"}),
        ))
        .await
        .unwrap();
        assert!(export("i1-1").await.is_err());
        assert_eq!(count(&made.env, "threads"), 0);
    });
}

#[path = "experiments.rs"]
mod experiments;

async fn correct_outcome(made: &Studied, id: &str) {
    let change = json!({"kind":"outcome","outcome":"clear","cause":"unknown"});
    made.call(record(id, 0, change)).await.unwrap();
}

#[test]
fn a_correction_does_not_hide_new_work_after_a_failed_study() {
    run(async {
        let made = Studied::new(10, true, None);
        assert_eq!(made.sweep().await["last"]["status"], "failed");
        correct_outcome(&made, "o-n0").await;
        made.sweep().await;
        assert_eq!(made.runs(), 1, "same failed batch");
        skew_clock(1_000);
        dated(&made, &made.repo, "new", &iso_string(now_ms()), &[]);
        skew_clock(1_000);
        correct_outcome(&made, "o-n1").await;
        let unread = made.env.storage.unstudied_orders(10).unwrap();
        assert_ne!(unread[0], "o-new");
        assert!(unread.iter().any(|id| id == "o-new"));
        made.sweep().await;
        assert_eq!(made.runs(), 2);
        made.sweep().await;
        assert_eq!(made.runs(), 2, "the new failed batch also waits");
    });
}

#[test]
fn a_failed_study_retries_when_corrections_push_a_new_closure_off_the_page() {
    run(async {
        let made = Studied::new(10, true, None);
        assert_eq!(made.sweep().await["last"]["status"], "failed");
        skew_clock(1_000);
        dated(&made, &made.repo, "new", &iso_string(now_ms()), &[]);
        skew_clock(1_000);
        for n in 0..10 {
            correct_outcome(&made, &format!("o-n{n}")).await;
        }
        let page = made.env.storage.unstudied_orders(10).unwrap();
        assert_eq!(page.len(), 10);
        assert!(!page.iter().any(|id| id == "o-new"));
        let retried = made.sweep().await;
        assert_eq!(made.runs(), 2);
        assert_eq!(retried["last"]["orders"], 10);
        assert_eq!(retried["unread"], 11);
        made.sweep().await;
        assert_eq!(made.runs(), 2, "one closure unlocks only one retry");
    });
}

#[test]
fn a_failed_study_of_one_older_order_still_waits_after_nine_corrections() {
    run(async {
        let made = Studied::new(10, true, Some(&[]));
        dated(&made, &made.repo, "older", "2026-11-30T00:00:00.000Z", &[]);
        let initial = made.sweep().await;
        assert_eq!(initial["last"]["orders"], 10);
        assert_eq!(initial["unread"], 1);
        std::fs::remove_file(made.scripts.join("study.json")).unwrap();
        made.call(json!({"act":"run"})).await.unwrap();
        assert_eq!(made.settled().await["last"]["status"], "failed");
        let last = made.env.storage.last_study().unwrap().unwrap();
        assert_eq!(last.orders, ["o-older"]);
        for n in 0..9 {
            correct_outcome(&made, &format!("o-n{n}")).await;
        }
        assert_eq!(made.sweep().await["unread"], 10);
        assert_eq!(made.runs(), 2, "corrections cannot start a paid retry");
        made.call(json!({"act":"run"})).await.unwrap();
        made.settled().await;
        assert_eq!(made.runs(), 3, "the owner can still retry");
    });
}

#[test]
fn a_failed_study_distinguishes_closures_on_either_side_of_the_same_millisecond() {
    run(async {
        let made = Studied::new(10, true, None);
        let failed = made.sweep().await;
        assert_eq!(failed["last"]["status"], "failed");
        let end = iso_string(failed["last"]["endedAt"].as_i64().unwrap());
        db(&made.env)
            .execute(
                "UPDATE factory_orders SET closed_at = ? WHERE id = 'o-n0'",
                [&end],
            )
            .unwrap();
        made.sweep().await;
        assert_eq!(made.runs(), 1, "the first closure preceded the failure");
        dated(&made, &made.repo, "after", &end, &[]);
        made.sweep().await;
        assert_eq!(made.runs(), 2, "the second closure followed it");
        made.sweep().await;
        assert_eq!(made.runs(), 2, "one closure pays for one retry");
    });
}

#[test]
fn a_tenth_closure_during_a_failed_study_unlocks_one_retry() {
    run(async {
        let made = Studied::new(9, true, None);
        made.call(json!({"act":"run"})).await.unwrap();
        let running = made.call(json!({})).await.unwrap();
        assert_eq!(running["last"]["status"], "running");
        assert_eq!(running["last"]["orders"], 9);
        closed(&made.env, &made.repo, "tenth", None, &[]);
        // A competing request must not move the start of the active attempt.
        assert!(made.call(json!({"act":"run"})).await.is_err());
        let failed = made.settled().await;
        assert_eq!(failed["last"]["status"], "failed");
        assert_eq!(failed["unread"], 10);
        let retried = made.sweep().await;
        assert_eq!(made.runs(), 2, "the reader missed the tenth closure");
        assert_eq!(retried["last"]["orders"], 10);
        assert_eq!(retried["last"]["status"], "failed");
        made.sweep().await;
        assert_eq!(made.runs(), 2, "a retry needs its own new closure");
    });
}

#[test]
fn a_failed_study_retries_after_the_clock_moves_back() {
    run(async {
        let made = Studied::new(10, true, None);
        let failed = made.sweep().await;
        let end = failed["last"]["endedAt"].as_i64().unwrap();
        dated(&made, &made.repo, "after", &iso_string(end - 1_000), &[]);
        made.sweep().await;
        assert_eq!(made.runs(), 2);
    });
}

#[test]
fn a_failed_study_includes_orders_closed_before_restart_recovery() {
    run(async {
        let made = Studied::new(10, true, None);
        let storage = &made.env.storage;
        let batch = storage.unstudied_orders(10).unwrap();
        storage
            .begin_study(&batch, storage.study_snapshot().unwrap())
            .unwrap()
            .unwrap();
        dated(&made, &made.repo, "during", &iso_string(now_ms()), &[]);
        skew_clock(-60_000);
        let recovered = made.sweep().await;
        assert_eq!(recovered["last"]["reason"], "Fleet stopped while it ran");
        made.sweep().await;
        assert_eq!(made.runs(), 0, "the order closed before recovery");
        dated(&made, &made.repo, "later", &iso_string(now_ms()), &[]);
        made.sweep().await;
        assert_eq!(made.runs(), 1);
        made.sweep().await;
        assert_eq!(made.runs(), 1, "the old timestamp cannot force a retry");
    });
}

#[test]
fn a_closure_between_selecting_and_recording_a_study_earns_a_retry() {
    run(async {
        let made = Studied::new(10, true, None);
        let storage = &made.env.storage;
        let snapshot = storage.study_snapshot().unwrap();
        let batch = storage.unstudied_orders(10).unwrap();
        dated(
            &made,
            &made.repo,
            "during-preparation",
            &iso_string(now_ms()),
            &[],
        );
        let study = storage.begin_study(&batch, snapshot).unwrap().unwrap();
        let started = storage.study(study).unwrap().unwrap();
        assert_eq!(started.body["closedOrders"], 10);
        assert_ne!(started.body["reference"]["order"], "o-during-preparation");
        storage
            .end_study(
                study,
                fleet::storage::db::StudyStatus::Failed,
                &json!({"reason":"no answer"}),
                &[],
            )
            .unwrap();
        made.sweep().await;
        assert_eq!(made.runs(), 1);
        let input: Value =
            serde_json::from_slice(&std::fs::read(made.scripts.join("asked.json")).unwrap())
                .unwrap();
        assert!(
            input["orders"]
                .as_array()
                .unwrap()
                .iter()
                .any(|order| order["id"] == "o-during-preparation")
        );
    });
}

#[test]
fn a_failed_legacy_study_can_retry_after_a_closure_during_the_attempt() {
    run(async {
        let made = Studied::new(10, true, None);
        let failed = made.sweep().await;
        let end = failed["last"]["endedAt"].as_i64().unwrap() + 10;
        db(&made.env)
            .execute(
                "UPDATE factory_studies SET body=json_object('reason','legacy'), ended_at=?",
                [iso_string(end)],
            )
            .unwrap();
        dated(&made, &made.repo, "during", &iso_string(end - 1), &[]);
        made.sweep().await;
        assert_eq!(made.runs(), 2);
    });
}

#[test]
fn a_failed_study_from_an_older_daemon_waits_for_a_later_closure() {
    run(async {
        let made = Studied::new(10, true, None);
        let failed = made.sweep().await;
        db(&made.env)
            .execute(
                "UPDATE factory_studies SET body = json_object('reason', 'legacy')",
                [],
            )
            .unwrap();
        correct_outcome(&made, "o-n0").await;
        made.sweep().await;
        assert_eq!(made.runs(), 1);
        let end = failed["last"]["endedAt"].as_i64().unwrap();
        dated(&made, &made.repo, "after", &iso_string(end + 1), &[]);
        made.sweep().await;
        assert_eq!(made.runs(), 2);
    });
}

#[test]
fn a_late_delivery_result_is_citable_once_per_revision_even_if_it_changes_during_a_study() {
    run(async {
        let made = Studied::new(1, true, Some(&[]));
        let study = || made.call(json!({"act":"run"}));
        study().await.unwrap();
        assert_eq!(made.settled().await["unread"], 0);
        let escaped = json!({"kind":"outcome", "outcome":"escaped", "cause":"execution"});
        made.call(record("o-n0", 0, escaped)).await.unwrap();
        assert_eq!(made.sweep().await["unread"], 1);
        assert_eq!(made.runs(), 1, "one label does not launch a paid study");
        let revision = assessment(&made.orders, "o-n0")["revision"]
            .as_i64()
            .unwrap();
        made.answers(&json!([]), &[measured("rework")]);
        study().await.unwrap();
        let cleared = json!({"kind":"outcome", "outcome":"clear", "cause":"unknown"});
        made.call(record("o-n0", revision, cleared)).await.unwrap();
        let second = made.settled().await;
        assert_eq!(second["improvements"][0]["id"], "i2-1");
        let observed = || {
            let input = std::fs::read(made.scripts.join("asked.json")).unwrap();
            serde_json::from_slice::<Value>(&input).unwrap()["orders"][0]["outcome"].clone()
        };
        assert_eq!(observed()["outcome"], "escaped");
        assert_eq!(second["unread"], 1, "correction arrived after the snapshot");
        made.answers(&json!([]), &[]);
        study().await.unwrap();
        assert_eq!(made.settled().await["unread"], 0);
        assert_eq!(observed()["outcome"], "clear");
        assert!(study().await.is_err());
        assert_eq!(made.runs(), 3);
    });
}

#[test]
fn a_legacy_truncated_quote_keeps_the_older_readers_final_ellipsis() {
    run(async {
        let quoted = |slug: &str, suffix: &str| {
            let mut item = improvement(slug, "p1");
            item["evidence"][0]["quote"] = json!(format!("{}{suffix}", "a".repeat(400)));
            item
        };
        let made = Studied::new(
            1,
            true,
            Some(&[
                quoted("old", "…"),
                quoted("plain", "x"),
                quoted("long", "a…"),
            ]),
        );
        made.call(json!({"act":"run"})).await.unwrap();
        let reply = made.settled().await;
        // The script itself also reported one refusal.
        assert_eq!(reply["last"]["refused"], 3);
        assert_eq!(reply["improvements"][0]["slug"], "old");
    });
}

#[test]
fn rule_health_needs_the_latest_measurement_on_every_submitted_head() {
    run(async {
        let made = Studied::new(0, true, None);
        for slug in ["first", "second"] {
            closed(&made.env, &made.repo, slug, None, &failed("lint"));
        }
        let line = line_of(&made.orders);
        let active = json!({"guidance": [line["lessons"][0]["add"]["guidance"]]});
        set_line(&made.orders, &line["revision"], &active).unwrap();
        let rule = || line_of(&made.orders)["health"]["rules"][0].clone();
        let passed = handed_over(&json!([{"name":"lint","state":"passed"}]), &json!([]));
        let running = handed_over(&json!([{"name":"lint","state":"running"}]), &json!([]));
        let mut multiple = passed.clone();
        multiple.push(("submit", json!({"head":"def","change":"d"})));
        let mut latest = running[1].clone();
        latest.1["pull"]["head"] = json!("def");
        multiple.push(latest.clone());
        let mut rerun = passed.clone();
        rerun.push(running[1].clone());
        for n in 0..10 {
            let facts = if n % 2 == 0 { &multiple } else { &rerun };
            closed(
                &made.env,
                &made.repo,
                &format!("partial{n}"),
                Some(&active),
                facts,
            );
        }
        assert_eq!(rule()["exposures"], 10);
        assert_eq!(rule()["eligible"], 0);
        assert!(rule()["suggestion"].is_null());
        latest.1["pull"]["checks"][0]["state"] = json!("passed");
        multiple.push(latest);
        closed(&made.env, &made.repo, "finished", Some(&active), &multiple);
        assert_eq!(rule()["eligible"], 1);
        for (slug, other, expected) in [("unrelated", "build", 2), ("same-name", "lint", 2)] {
            let checks = json!([
                {"name":"lint", "state":"passed", "app":1},
                {"name":other, "state":"running", "app":2},
            ]);
            closed(
                &made.env,
                &made.repo,
                slug,
                Some(&active),
                &handed_over(&checks, &json!([])),
            );
            assert_eq!(rule()["eligible"], expected, "{slug}");
        }
        let mut failed_then_pending = failed("lint");
        failed_then_pending.push(running[1].clone());
        closed(
            &made.env,
            &made.repo,
            "known",
            Some(&active),
            &failed_then_pending,
        );
        assert_eq!(rule()["eligible"], 3);
        assert_eq!(rule()["recurrences"], 1);
    });
}

#[test]
fn blocked_lesson_count_includes_items_beyond_the_display_limit() {
    run(async {
        let made = Studied::new(0, true, None);
        let full: Vec<_> = (0..10).map(|n| format!("Read file {n}")).collect();
        let revision = line_of(&made.orders)["revision"].clone();
        set_line(&made.orders, &revision, &json!({"guidance":full})).unwrap();
        let findings: Vec<_> = (0..21)
            .map(|n| json!({"severity":"medium","text":format!("file: src/item{n}.rs")}))
            .collect();
        let facts = [(
            "review_end",
            json!({
                "axis":"logic", "status":"complete", "findings":findings
            }),
        )];
        for slug in ["first", "second", "third"] {
            closed(&made.env, &made.repo, slug, None, &facts);
        }
        let line = line_of(&made.orders);
        assert_eq!(line["health"]["blocked"].as_array().unwrap().len(), 20);
        assert_eq!(made.orders.page(None).unwrap()["blockedLessons"]["p1"], 21);
    });
}

#[test]
fn a_silent_block_counts_in_threat_rule_health() {
    run(async {
        let made = Studied::new(0, true, None);
        let active = json!({"threatAlways": true});
        let revision = line_of(&made.orders)["revision"].clone();
        set_line(&made.orders, &revision, &active).unwrap();
        let end = [(
            "review_end",
            json!({
                "axis":"threat", "status":"complete", "verdict":"BLOCK", "findings":[]
            }),
        )];
        for slug in ["first-block", "second-block"] {
            closed(&made.env, &made.repo, slug, Some(&active), &end);
        }
        let line = line_of(&made.orders);
        let rule = &line["health"]["rules"][0];
        assert_eq!(rule["recurrences"], 2, "{rule}");
        assert_eq!(rule["suggestion"], "promote");
    });
}

#[test]
fn a_prevented_check_failure_stays_measurable_when_no_failed_order_remains() {
    run(async {
        let made = Studied::new(0, true, None);
        for n in 0..2 {
            closed(
                &made.env,
                &made.repo,
                &format!("old{n}"),
                None,
                &failed("lint"),
            );
        }
        let line = line_of(&made.orders);
        let active = json!({"guidance": [line["lessons"][0]["add"]["guidance"]]});
        set_line(&made.orders, &line["revision"], &active).unwrap();
        let pass = handed_over(&json!([{"name":"lint","state":"passed"}]), &json!([]));
        for n in 0..40 {
            closed(
                &made.env,
                &made.repo,
                &format!("passed{n}"),
                Some(&active),
                &pass,
            );
        }
        let rule = &line_of(&made.orders)["health"]["rules"][0];
        assert_eq!(rule["eligible"], 10);
        assert_eq!(rule["recurrences"], 0);
        assert_eq!(rule["suggestion"], "retire");
        closed(
            &made.env,
            &made.repo,
            "unreadable",
            Some(&json!(true)),
            &pass,
        );
        let rule = &line_of(&made.orders)["health"]["rules"][0];
        assert_eq!(rule["exposures"], 0);
        assert!(rule["suggestion"].is_null());
    });
}

#[test]
fn the_closing_pane_and_small_headers_survive_a_busy_codex_home() {
    run(async {
        let made = Studied::new(1, true, Some(&[]));
        let conn = db(&made.env);
        conn.execute(
            "UPDATE factory_orders SET created_at='2026-11-29T00:00:00.000Z'",
            [],
        )
        .unwrap();
        made.keep_threads();
        let folder = Path::new(&made.env.dir).join("codex/sessions/2026/11/30");
        std::fs::create_dir_all(&folder).unwrap();
        let start = fleet::time::parse_ms("2026-11-30T00:00:00.000Z").unwrap();
        for n in 0..15 {
            let path = folder.join(format!("rollout-{n}.jsonl"));
            let cwd = if n == 0 { "/work" } else { "/other" };
            let header = json!({"type": "session_meta", "payload": {"cwd":cwd, "source":"cli"}});
            std::fs::write(&path, format!("{header}\n")).unwrap();
            if n > 0 {
                std::fs::OpenOptions::new()
                    .write(true)
                    .open(&path)
                    .unwrap()
                    .set_len(1024 * 1024)
                    .unwrap();
            }
            written_at(&path, start + 1_000);
        }
        let pane_file = |n| {
            if n == 0 {
                "rollout-0.jsonl".into()
            } else {
                format!("rollout-pane-{n}.jsonl")
            }
        };
        let mut panes = Vec::new();
        for n in 0..11 {
            let name = pane_file(n);
            let path = folder.join(&name);
            if n > 0 {
                std::fs::copy(folder.join("rollout-0.jsonl"), &path).unwrap();
                written_at(&path, start + 3000 * n + 1_000);
            }
            let born = path
                .metadata()
                .unwrap()
                .created()
                .ok()
                .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|at| at.as_millis());
            panes.push((name, born));
            let from = fleet::time::iso_string(start + 3000 * n);
            let end = (n < 10).then(|| fleet::time::iso_string(start + 3000 * n + 2000));
            conn.execute(
                "INSERT INTO sessions(id, run_id,kind,harness,cwd,thread,started_at,ended_at,outcome,launch)
                 VALUES(?1,?2,'pane','codex','/work','o-n0',?3,?4,CASE WHEN ?4 IS NOT NULL THEN 'ended' END,json_object('home',?5))",
                rusqlite::params![format!("pane{n}"),made.env.run_id,from,end,format!("{}/codex",made.env.dir)],
            ).unwrap();
        }
        made.call(json!({"act":"run"})).await.unwrap();
        made.settled().await;
        let input = std::fs::read(made.scripts.join("asked.json")).unwrap();
        let asked: Value = serde_json::from_slice(&input).unwrap();
        let order = &asked["orders"][0];
        let windows = order["windows"].as_array().unwrap();
        assert_eq!(windows.len(), 11, "{order}");
        assert_eq!(order["omittedSessions"], 0);
        assert!(
            windows
                .iter()
                .any(|win| win["to"] == "2026-12-01T00:00:00.000Z")
        );
        for win in windows {
            let from = fleet::time::parse_ms(win["from"].as_str().unwrap()).unwrap();
            let end = fleet::time::parse_ms(win["to"].as_str().unwrap()).unwrap() as u128;
            let n = ((from - start) / 3000) as usize;
            // Backdating mtime can backdate birth as well. Include later
            // panes while their metadata still allows for a resumption.
            let expected: Vec<_> = panes
                .iter()
                .enumerate()
                .skip(n)
                .filter(|(index, (_, birth))| *index == n || birth.is_none_or(|at| at <= end))
                .collect();
            let files = win["files"].as_array().unwrap();
            assert_eq!(files.len(), expected.len(), "{win}");
            for (_, (name, _)) in expected {
                assert!(
                    files
                        .iter()
                        .any(|file| Path::new(file.as_str().unwrap()).ends_with(name)),
                    "{win}"
                );
            }
        }
    });
}

#[test]
fn clipping_the_digest_preserves_validated_counts_and_a_partial_reread_cannot_erase_them() {
    run(async {
        let made = Studied::new(2, true, None);
        made.answers(&json!([
            {"order":"o-n0","complete":false,"countersComplete":true,"traces":1,"repeatedReads":1,"repeatedCalls":1,"failedCalls":0},
            {"order":"o-n1","complete":true,"countersComplete":true,"traces":1,"repeatedReads":null,"repeatedCalls":0,"failedCalls":0}
        ]), &[]);
        made.call(json!({"act":"run"})).await.unwrap();
        let reply = made.settled().await;
        let metrics = &reply["diagnostics"]["metrics"];
        assert_eq!(metrics["context"]["eligible"], 1);
        assert_eq!(metrics["context"]["affected"], 1);
        assert_eq!(metrics["tool"]["eligible"], 2);
        assert_eq!(reply["last"]["partial"], 1);
        made.call(record(
            "o-n0",
            0,
            json!({"kind":"outcome","outcome":"clear","cause":"unknown"}),
        ))
        .await
        .unwrap();
        made.answers(
            &json!([{"order":"o-n0","complete":false,"countersComplete":false,"traces":0}]),
            &[],
        );
        made.call(json!({"act":"run"})).await.unwrap();
        let next = made.settled().await;
        assert_eq!(next["last"]["partial"], 1);
        assert_eq!(next["diagnostics"]["metrics"]["context"]["affected"], 1);
    });
}

#[test]
fn a_project_becoming_fleet_keeps_the_launched_order_but_blocks_a_pending_one() {
    run(async {
        let made = Studied::new(
            1,
            true,
            Some(&[measured("check"), improvement("later", "p1")]),
        );
        let id = work(&made).await;
        db(&made.env)
            .execute(
                "UPDATE factory_orders SET phase='delivered',closed_at=created_at WHERE id=?",
                [&id],
            )
            .unwrap();
        let root = Path::new(&made.repo);
        let marker = root.join("crates/fleet");
        std::fs::create_dir_all(&marker).unwrap();
        std::fs::write(marker.join("Cargo.toml"), "").unwrap();
        let page = made.call(json!({})).await.unwrap();
        let item = |id: &str| {
            page["improvements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["id"] == id)
                .unwrap()
        };
        let one = item("i1-1");
        assert_eq!(one["learning"]["stage"], "merged");
        assert_eq!(one["learning"]["route"], "order");
        assert_eq!(one["learning"]["bound"], true);
        assert_eq!(item("i1-2")["learning"]["bound"], false);
        assert!(made.call(json!({"act":"start","id":"i1-2"})).await.is_err());
        let case = made
            .call(json!({"act":"experiment","id":"i1-1"}))
            .await
            .unwrap();
        assert_eq!(case["target"], "project");
        let activate = record("i1-1", revision(one), json!({"kind":"activate"}));
        let away = root.with_extension("before");
        std::fs::rename(root, &away).unwrap();
        std::fs::create_dir(root).unwrap();
        assert!(made.call(activate.clone()).await.is_err());
        assert!(
            made.call(json!({"act":"experiment","id":"i1-1"}))
                .await
                .is_err()
        );
        std::fs::remove_dir(root).unwrap();
        std::fs::rename(away, root).unwrap();
        made.call(activate).await.unwrap();
    });
}

#[test]
fn delivered_shared_work_keeps_its_route_even_when_the_marker_disappears() {
    run(async {
        let made = Studied::new(1, true, Some(&[measured("check")]));
        let conn = db(&made.env);
        conn.execute(
            "UPDATE factory_orders SET project='p2', repo='/elsewhere' WHERE id='o-n0'",
            [],
        )
        .unwrap();
        let marker = Path::new(&made.repo).join("crates/fleet");
        std::fs::create_dir_all(&marker).unwrap();
        let manifest = marker.join("Cargo.toml");
        std::fs::write(&manifest, "").unwrap();
        let id = work(&made).await;
        assert_eq!(conn.execute(
            "UPDATE threads SET state='resolved',resolution='merged',resolved_at=created_at WHERE id=?",
            [&id],
        ).unwrap(), 1);
        std::fs::remove_file(manifest).unwrap();
        let one = proposal(&made).await;
        assert_eq!(one["learning"]["route"], "fleet");
        assert_eq!(one["learning"]["bound"], true);
        let case = made
            .call(json!({"act":"experiment","id":"i1-1"}))
            .await
            .unwrap();
        assert_eq!(case["target"], "fleet");
        made.call(record("i1-1", revision(&one), json!({"kind":"activate"})))
            .await
            .unwrap();
    });
}

#[test]
fn a_new_delivery_route_does_not_invalidate_the_merged_work() {
    run(async {
        let made = Studied::new(1, false, Some(&[measured("check")]));
        let id = work(&made).await;
        made.env
            .storage
            .set_thread_pr(
                &id,
                Some(&ThreadPr {
                    number: 17,
                    url: "https://github.com/acme/a/pull/17".into(),
                    state: PrState::Merged,
                    waiting: None,
                }),
            )
            .unwrap();
        let next = orders(&made.env, spec(&made.repo));
        let one = &next.study_call(Some(&json!({}))).await.unwrap()["improvements"][0];
        assert_eq!(one["learning"]["stage"], "merged");
        assert_eq!(one["learning"]["route"], "thread");
        assert_eq!(one["learning"]["bound"], true);
        next.study_call(Some(&record(
            "i1-1",
            revision(one),
            json!({"kind":"activate"}),
        )))
        .await
        .unwrap();
        assert_eq!(proposal(&made).await["learning"]["stage"], "observing");
    });
}

#[test]
fn shared_decisions_and_pending_suggestions_remain_visible_to_the_next_project() {
    run(async {
        let made = Studied::new(
            1,
            true,
            Some(&[measured("check"), improvement("later", "p1")]),
        );
        let marker = Path::new(&made.repo).join("crates/fleet");
        std::fs::create_dir_all(&marker).unwrap();
        std::fs::write(marker.join("Cargo.toml"), "").unwrap();
        made.call(json!({"act":"run"})).await.unwrap();
        made.settled().await;
        made.call(record(
            "i1-1",
            0,
            json!({"kind":"dismiss","reason":"costly"}),
        ))
        .await
        .unwrap();
        let conn = db(&made.env);
        conn.execute(
            "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<21)
             INSERT INTO factory_improvements (id,study,body,state,decided_at)
             SELECT 'prior-'||i,1,body,'dismissed','2010-01-01' FROM n, factory_improvements WHERE id='i1-1'", []
        ).unwrap();
        conn.execute("INSERT INTO factory_improvements (id,study,body,state) SELECT 'stale',1,json_set(body,'$.binding','old'),'open' FROM factory_improvements WHERE id='i1-1'", []).unwrap();
        closed(&made.env, "elsewhere", "other", None, &[]);
        made.answers(&json!([]), &[]);
        made.call(json!({"act":"run"})).await.unwrap();
        made.settled().await;
        let input = std::fs::read(made.scripts.join("asked.json")).unwrap();
        let asked: Value = serde_json::from_slice(&input).unwrap();
        let settled = asked["settled"].as_array().unwrap();
        assert!(
            settled
                .iter()
                .any(|one| one["id"] == "i1-1" && one["reason"] == "costly")
        );
        assert!(
            settled
                .iter()
                .any(|one| one["id"] == "i1-2" && one["state"] == "waiting")
        );
        assert!(!settled.iter().any(|one| one["id"] == "stale"));
        assert_eq!(settled.len(), 21);
    });
}

#[test]
fn a_change_of_pull_url_alone_invalidates_the_orders_mark() {
    run(async {
        let made = Studied::new(1, false, Some(&[measured("tests")]));
        let thread = work(&made).await;
        let storage = &made.env.storage;
        let mark = |org| {
            storage
                .set_thread_pr(
                    &thread,
                    Some(&ThreadPr {
                        number: 17,
                        url: format!("https://github.com/{org}/a/pull/17"),
                        state: PrState::Open,
                        waiting: None,
                    }),
                )
                .unwrap();
            storage.orders_mark().unwrap()
        };
        let first = mark("acme");
        assert_eq!(first, mark("acme"));
        assert_ne!(first, mark("new-owner"));
    });
}

#[test]
fn the_owner_can_verify_an_open_pr_after_resolution_and_after_pruning() {
    run(async {
        for prune in [false, true] {
            let made = Studied::new(1, false, Some(&[measured("tests")]));
            let thread = work(&made).await;
            let storage = &made.env.storage;
            let url = "https://github.com/acme/a/pull/17";
            storage
                .set_thread_pr(
                    &thread,
                    Some(&ThreadPr {
                        number: 17,
                        url: url.into(),
                        state: PrState::Open,
                        waiting: None,
                    }),
                )
                .unwrap();
            db(&made.env)
                .execute("UPDATE threads SET state='blocked' WHERE id=?", [&thread])
                .unwrap();
            assert_eq!(proposal(&made).await["learning"]["stage"], "blocked");
            made.env
                .end_session("s1", fleet::storage::db::SessionOutcome::Gone);
            db(&made.env).execute("UPDATE threads SET state='resolved',resolved_at='2020-01-01T00:00:00.000Z' WHERE id=?",[&thread]).unwrap();
            let unresolved = proposal(&made).await;
            assert_eq!(unresolved["learning"]["stage"], "unknown");
            assert_eq!(
                unresolved["learning"]["canVerify"], false,
                "gh is unavailable"
            );
            if prune {
                storage.prune("2099-01-01T00:00:00.000Z").unwrap();
                assert!(storage.thread(&thread).unwrap().is_none());
            }
            let gh = fake_gh();
            let mut project = spec(&made.repo);
            project.orders = false;
            let reopened = orders_reading(&made.env, project, Some(&gh));
            let one = &reopened.study_call(Some(&json!({}))).await.unwrap()["improvements"][0];
            assert_eq!(one["learning"]["stage"], "unknown");
            assert_eq!(one["learning"]["canVerify"], true);
            assert_eq!(one["learning"]["pruned"], prune);
            assert!(gh.calls().is_empty(), "showing a study stays local");
            let change = record("i1-1", revision(one), json!({"kind":"activate"}));
            let verify = async || reopened.study_call(Some(&change)).await;
            let answer = |state: &str, url: &str| {
                let body = json!({"data":{"repository":{"pullRequest":{"number":17,"state":state,"url":url}}}});
                gh.set(&json!({"stdout":body.to_string()}));
            };
            for (state, address) in [
                ("OPEN", url),
                ("CLOSED", url),
                ("MERGED", "https://github.com/acme/b/pull/17"),
            ] {
                answer(state, address);
                assert!(verify().await.is_err());
                assert_eq!(revision(&proposal(&made).await), revision(one));
            }
            answer("MERGED", url);
            verify().await.unwrap();
            assert_eq!(proposal(&made).await["learning"]["stage"], "observing");
            assert!(verify().await.is_err());
            assert_eq!(gh.calls().len(), 4);
        }
    });
}

#[test]
fn a_terminal_abandonment_can_age_out_but_an_unjudged_merge_stays_visible() {
    run(async {
        for takes in [true, false] {
            let made = Studied::new(1, takes, Some(&[measured("tests")]));
            let work = work(&made).await;
            let conn = db(&made.env);
            let settle = |merge: bool| {
                if takes {
                    conn.execute(
                        "UPDATE factory_orders SET phase=?1,closed_at=created_at WHERE id=?2",
                        [if merge { "delivered" } else { "abandoned" }, work.as_str()],
                    )
                    .unwrap();
                } else {
                    conn.execute(
                        "UPDATE threads SET state='resolved',resolution=?1,pr_state=?2 WHERE id=?3",
                        if merge {
                            ["merged", "MERGED", work.as_str()]
                        } else {
                            ["closed", "CLOSED", work.as_str()]
                        },
                    )
                    .unwrap();
                }
            };
            let shown = || made.env.storage.improvements(0).unwrap().len();
            assert_eq!(shown(), 1);
            settle(true);
            assert_eq!(shown(), 1);
            settle(false);
            assert_eq!(shown(), 0);
            assert_eq!(proposal(&made).await["learning"]["stage"], "abandoned");
        }
    });
}

#[test]
fn a_finding_mentions_a_file_without_proving_how_many_orders_reviewed_it() {
    run(async {
        let made = Studied::new(0, true, None);
        let facts = [(
            "review_end",
            json!({"status":"complete","axis":"logic","findings":[{"severity":"medium","text":"file: src/view.ts"}]}),
        )];
        for n in 0..3 {
            closed(&made.env, &made.repo, &format!("old{n}"), None, &facts);
        }
        let line = line_of(&made.orders);
        let active = json!({"guidance": [line["lessons"][0]["add"]["guidance"]]});
        set_line(&made.orders, &line["revision"], &active).unwrap();
        closed(&made.env, &made.repo, "next", Some(&active), &facts);
        let rule = &line_of(&made.orders)["health"]["rules"][0];
        assert_eq!(rule["recurrences"], 1);
        assert_eq!(rule["eligible"], 0);
        assert!(rule["suggestion"].is_null());
    });
}

#[test]
fn an_open_proposal_never_silently_switches_between_a_thread_and_an_order() {
    run(async {
        let made = Studied::new(1, false, Some(&[measured("tests")]));
        made.call(json!({"act":"run"})).await.unwrap();
        made.settled().await;
        let next = orders(&made.env, spec(&made.repo));
        let one = &next.study_call(Some(&json!({}))).await.unwrap()["improvements"][0];
        assert_eq!(one["learning"]["bound"], false);
        assert!(
            next.study_call(Some(&json!({"act":"start","id":"i1-1"})))
                .await
                .is_err()
        );
        assert!(
            next.study_call(Some(&json!({"act":"experiment","id":"i1-1"})))
                .await
                .is_err()
        );
        assert_eq!(count(&made.env, "threads"), 0);
    });
}

#[test]
fn comparisons_distinguish_mixed_settings_from_missing_evidence() {
    run(async {
        let made = Studied::new(0, true, Some(&[measured("check")]));
        let writer =
            |slug: &str, at: &str, rules: &str, model: &str| {
                let mut rows = failed("test");
                rows.insert(0, ("phase", json!({
                "phase": "planning",
                "provenance":{"rules": rules, "requested":{"model":model, "effort":"high"}}
            })));
                rows.insert(0, ("phase", json!({"phase":"admitted"})));
                dated(&made, &made.repo, slug, at, &rows);
            };
        let early = "2026-10-01T00:00:00.000Z";
        writer("before", early, "initial", "model-a");
        discovery_batch(&made);
        let id = work(&made).await;
        let reply = proposal(&made).await;
        let before = &reply["learning"]["comparison"]["before"];
        assert_eq!(
            before["provenance"]["model"],
            json!({"distinct":1, "unknown":0})
        );
        db(&made.env)
            .execute(
                "UPDATE factory_orders SET phase='delivered',closed_at=created_at WHERE id=?",
                [&id],
            )
            .unwrap();
        made.call(record("i1-1", revision(&reply), json!({"kind":"activate"})))
            .await
            .unwrap();
        let reply = proposal(&made).await;
        let added = reply["learning"]["activatedAt"].as_i64().unwrap();
        let at = fleet::time::iso_string(added + 2000);
        writer("new", &at, "next", "model-b");
        writer("one", &at, "next", "model-a");
        dated(&made, &made.repo, "legacy", &at, &failed("test"));
        let comparison = &proposal(&made).await["learning"]["comparison"];
        let settings = &comparison["after"]["provenance"];
        assert_eq!(settings["rules"], json!({"distinct":1,"unknown":1}));
        assert_eq!(settings["model"], json!({"distinct":2,"unknown":1}));
        assert_eq!(settings["effort"], json!({"distinct":1,"unknown":1}));
        assert_eq!(settings["recipe"], json!({"distinct":1,"unknown":0}));
        assert_eq!(comparison["provenance"]["rules"]["distinct"], 2);
        assert_eq!(comparison["provenance"]["model"]["distinct"], 2);
        assert_eq!(comparison["provenance"]["effort"]["distinct"], 1);
        assert!(!comparison.to_string().contains("model-a"));
    });
}

#[test]
fn the_admission_fingerprint_covers_the_routing_spec_and_nested_shared_skills() {
    run(async {
        let made = Studied::new(0, true, None);
        let root = made.scripts.parent().unwrap();
        let spec = root.join("workflow/spec.md");
        let nested = root.join("skills/shared/plan-loop/guide.md");
        std::fs::create_dir_all(nested.parent().unwrap()).unwrap();
        std::fs::write(root.join("workflow/agent-rules.md"), "unchanged").unwrap();
        let observe = async |slug: &str| {
            let item = made
                .orders
                .start(Some(&params(&[
                    ("slug", json!(slug)),
                    ("task", json!("Compare the current instructions.")),
                ])))
                .await
                .unwrap();
            made.env.storage.order_facts(&id_of(&item)).unwrap()[1].body["provenance"]["rules"]
                .clone()
        };
        let first = observe("initial-snapshot").await;
        assert!(first.is_string());
        std::fs::write(&spec, "routing").unwrap();
        let second = observe("after-spec").await;
        assert_ne!(first, second);
        std::fs::write(&nested, "plan").unwrap();
        let third = observe("after-skill").await;
        assert_ne!(second, third);
        std::fs::write(nested.with_extension("tmp"), "unused").unwrap();
        assert_eq!(third, observe("same-skill").await);
        std::fs::write(&nested, vec![b'x'; 2 * 1024 * 1024 + 1]).unwrap();
        assert!(observe("incomplete").await.is_null());
        let shared = root.join("skills/shared");
        std::fs::rename(&shared, root.join("skills/aside")).unwrap();
        assert_eq!(second, observe("optional-root-absent").await);
        std::os::unix::fs::symlink("missing", &shared).unwrap();
        assert!(observe("dangling-shared").await.is_null());
        let skills = root.join("skills");
        std::fs::rename(&skills, root.join("skills-aside")).unwrap();
        std::os::unix::fs::symlink("missing", &skills).unwrap();
        assert!(observe("dangling-skills").await.is_null());
    });
}

#[test]
fn the_next_study_knows_the_launch_was_edited_without_receiving_the_edit() {
    run(async {
        let made = Studied::new(1, true, Some(&[measured("check")]));
        made.call(json!({"act":"run"})).await.unwrap();
        made.settled().await;
        made.call(record(
            "i1-1",
            0,
            json!({
                "kind":"launch", "request":"Use the private fixture instead."
            }),
        ))
        .await
        .unwrap();
        made.answers(&json!([]), &[]);
        closed(&made.env, &made.repo, "subsequent", None, &[]);
        made.call(json!({"act":"run"})).await.unwrap();
        made.settled().await;
        let asked: Value =
            serde_json::from_slice(&std::fs::read(made.scripts.join("asked.json")).unwrap())
                .unwrap();
        assert_eq!(asked["settled"][0]["id"], "i1-1");
        assert_eq!(asked["settled"][0]["edited"], true);
        assert!(!asked["settled"].to_string().contains("private fixture"));
    });
}

#[test]
fn the_reference_window_breaks_closure_ties_at_the_first_discovery_admission() {
    run(async {
        let made = Studied::new(0, true, Some(&[]));
        let at = "2026-06-08T10:00:00.000Z";
        for slug in ["reference", "overlap"] {
            dated(&made, &made.repo, slug, at, &failed("test"));
        }
        made.call(json!({"act":"run"})).await.unwrap();
        made.settled().await;
        dated(&made, &made.repo, "n0", at, &failed("test"));
        // A late cost reading does not close an order. The other order
        // finished after the new admission, despite its earlier rowid.
        db(&made.env).execute_batch(
            "INSERT INTO factory_facts(order_id,source_key,kind,producer,body,observed_at)
             SELECT id,id||':last',CASE slug WHEN 'reference' THEN 'cost' ELSE 'phase' END,
                    'daemon','{}',closed_at FROM factory_orders WHERE slug IN ('reference','overlap')"
        ).unwrap();
        // The second admission must not move the boundary past the overlap.
        dated(&made, &made.repo, "n1", at, &failed("test"));
        made.answers(&json!([]), &[measured("check")]);
        made.call(json!({"act":"run"})).await.unwrap();
        let reply = made.settled().await;
        let comparison = &reply["improvements"][0]["learning"]["comparison"];
        assert_eq!(comparison["before"]["ids"], json!(["o-reference"]));
        dated(
            &made,
            &made.repo,
            "later",
            "2026-05-01T00:00:00.000Z",
            &failed("test"),
        );
        let changed = proposal(&made).await;
        assert_eq!(
            changed["learning"]["comparison"]["before"]["ids"],
            json!(["o-reference"])
        );
    });
}

#[test]
fn a_factless_first_admission_excludes_unproven_closure_ties() {
    run(async {
        let made = Studied::new(0, true, Some(&[]));
        let at = "2026-06-08T10:00:00.001Z";
        dated(
            &made,
            &made.repo,
            "reference",
            "2026-06-08T10:00:00.000Z",
            &failed("test"),
        );
        dated(&made, &made.repo, "overlap", at, &failed("test"));
        made.call(json!({"act":"run"})).await.unwrap();
        made.settled().await;

        dated(&made, &made.repo, "n0", at, &[]);
        let late_fact =
            |order: &str| {
                db(&made.env).execute(
                "INSERT INTO factory_facts(order_id,source_key,kind,producer,body,observed_at)
                 VALUES (?1,?1||':last','phase','daemon','{}',?2)",
                rusqlite::params![order, at],
            ).unwrap();
            };
        late_fact("o-overlap");
        dated(&made, &made.repo, "n1", at, &failed("test"));
        made.answers(&json!([]), &[measured("check")]);
        made.call(json!({"act":"run"})).await.unwrap();
        let reply = made.settled().await;
        assert_eq!(
            reply["improvements"][0]["learning"]["comparison"]["before"]["ids"],
            json!(["o-reference"])
        );

        late_fact("o-n0");
        let one = proposal(&made).await;
        assert_eq!(
            one["learning"]["comparison"]["before"]["ids"],
            json!(["o-reference"])
        );
    });
}

#[test]
fn the_study_starts_at_its_first_admission_even_after_clock_rollback() {
    run(async {
        let made = Studied::new(0, true, Some(&[measured("check")]));
        let first = "2026-06-08T10:00:00.000Z";
        dated(&made, &made.repo, "n0", first, &failed("test"));
        dated(
            &made,
            &made.repo,
            "n1",
            "2026-06-07T10:00:00.000Z",
            &failed("test"),
        );
        made.call(json!({"act":"run"})).await.unwrap();
        let study = made.settled().await;
        let comparison = &study["improvements"][0]["learning"]["comparison"];
        assert_eq!(comparison["from"], fleet::time::parse_ms(first).unwrap());
    });
}

#[test]
fn a_late_correction_does_not_move_the_reference_back_to_the_original_order() {
    run(async {
        for fresh in [true, false] {
            let made = Studied::new(0, true, Some(&[]));
            let original = "2026-01-01T10:00:00.000Z";
            let middle = "2026-04-04T10:00:00.000Z";
            let recent = "2026-06-08T10:00:00.000Z";
            dated(&made, &made.repo, "n0", original, &failed("test"));
            dated(&made, &made.repo, "reference", middle, &failed("test"));
            made.call(json!({"act":"run"})).await.unwrap();
            made.settled().await;
            made.call(record(
                "o-n0",
                0,
                json!({
                    "kind":"outcome", "outcome":"escaped", "cause":"execution"
                }),
            ))
            .await
            .unwrap();
            if fresh {
                dated(&made, &made.repo, "new", recent, &failed("test"));
            }
            made.answers(&json!([]), &[measured("check")]);
            made.call(json!({"act":"run"})).await.unwrap();
            let reply = made.settled().await;
            let comparison = &reply["improvements"][0]["learning"]["comparison"];
            let study = made.env.storage.study(2).unwrap().unwrap();
            let expected = if fresh {
                recent
            } else {
                study.started_at.as_str()
            };
            assert_eq!(comparison["trigger"], if fresh { 2 } else { 1 });
            assert_eq!(
                comparison["from"],
                fleet::time::parse_ms(expected).unwrap(),
                "{comparison}"
            );
            assert_eq!(comparison["before"]["ids"], json!(["o-reference"]));
            dated(&made, &made.repo, "later", original, &failed("test"));
            let revised = proposal(&made).await;
            assert_eq!(
                revised["learning"]["comparison"]["before"]["ids"],
                json!(["o-reference"])
            );
        }
    });
}

#[test]
fn local_study_history_follows_the_admitted_checkout_across_aliases_and_replacements() {
    run(async {
        let mut made = Studied::new(0, true, Some(&[measured("stall")]));
        let alias = Path::new(&made.repo).with_extension("alias");
        std::os::unix::fs::symlink(&made.repo, &alias).unwrap();
        let path = alias.to_str().unwrap();
        made.orders = orders(&made.env, spec(path));
        let storage = &made.env.storage;
        let original = admit_sample(&made.env, "n0", "t0", path, "p1");
        assert!(
            storage
                .step_order(
                    &original,
                    OrderPhase::Delivered,
                    "stalled",
                    "daemon",
                    &json!({})
                )
                .unwrap()
        );
        made.call(json!({"act":"run"})).await.unwrap();
        let study = made.settled().await;
        assert_eq!(study["improvements"][0]["id"], "i1-1", "{}", study["last"]);
        let same = admit_sample(&made.env, "same", "t1", &made.repo, "p1");
        let other_project = admit_sample(&made.env, "other", "t2", &made.repo, "p2");
        std::fs::remove_file(&alias).unwrap();
        std::fs::create_dir(&alias).unwrap();
        let replacement = admit_sample(&made.env, "replacement", "t3", path, "p1");
        let history = |order: &Order| {
            storage
                .previous_improvements(std::slice::from_ref(&order.id), &[], 20)
                .unwrap()
        };
        let expected = history(&original);
        assert_eq!(expected.len(), 1);
        assert_eq!(history(&same), expected);
        assert!(history(&other_project).is_empty());
        assert!(history(&replacement).is_empty());
        db(&made.env)
            .execute("UPDATE factory_orders SET checkout=NULL", [])
            .unwrap();
        assert!(history(&original).is_empty());
    });
}

#[test]
fn the_next_study_keeps_the_last_verdict_when_twenty_decisions_share_its_timestamp() {
    run(async {
        let made = Studied::new(1, true, Some(&[measured("tests")]));
        let work = work(&made).await;
        let conn = db(&made.env);
        conn.execute(
            "UPDATE factory_orders SET phase='delivered',closed_at=created_at WHERE id=?",
            [&work],
        )
        .unwrap();
        let active = proposal(&made).await;
        made.call(record(
            "i1-1",
            revision(&active),
            json!({"kind":"activate"}),
        ))
        .await
        .unwrap();
        conn.execute_batch(
            "INSERT INTO factory_studies(orders,status,started_at,ended_at)
             SELECT orders,status,started_at,ended_at FROM factory_studies WHERE seq=1;
             WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<20)
             INSERT INTO factory_improvements (id,study,body,state,decided_at)
             SELECT 'other-'||n.i,2,p.body,'dismissed',p.decided_at FROM n, factory_improvements p WHERE p.id='i1-1';
             INSERT INTO factory_learning(improvement,kind,body,recorded_at)
             SELECT id,'dismiss','{}',decided_at FROM factory_improvements WHERE study=2;
             INSERT INTO factory_learning(improvement,kind,body,recorded_at)
             SELECT id,'verdict','{\"value\":\"inconclusive\"}',decided_at FROM factory_improvements WHERE id='i1-1';"
        ).unwrap();
        let history = made
            .env
            .storage
            .previous_improvements(&["o-n0".into()], &[], 20)
            .unwrap();
        assert_eq!(history.len(), 20);
        assert_eq!(history[0].id, "i1-1");
        conn.execute(
            "INSERT INTO factory_learning(improvement,kind,body,recorded_at)
             SELECT improvement,kind,body,'2001-01-01T00:00:00.000Z' FROM factory_learning
             WHERE improvement='i1-1' AND kind='verdict'",
            [],
        )
        .unwrap();
        let storage = &made.env.storage;
        let related = storage
            .previous_improvements(&["o-n0".into()], &[], 20)
            .unwrap();
        assert_eq!(related[0].id, "i1-1");
        assert_eq!(storage.improvements(20).unwrap()[0].id, "i1-1");
    });
}

#[test]
fn a_new_verdict_remains_visible_after_twenty_newer_launch_decisions() {
    run(async {
        let made = Studied::new(1, true, Some(&[measured("rework")]));
        let id = work(&made).await;
        db(&made.env)
            .execute(
                "UPDATE factory_orders SET phase='delivered',closed_at=created_at WHERE id=?",
                [&id],
            )
            .unwrap();
        let reply = proposal(&made).await;
        made.call(record("i1-1", revision(&reply), json!({"kind":"activate"})))
            .await
            .unwrap();
        let active = proposal(&made).await;
        let conn = db(&made.env);
        made.call(record(
            "i1-1",
            revision(&active),
            json!({
                "kind":"verdict","verdict":"inconclusive","finding":"No further orders.","orders":[]
            }),
        ))
        .await
        .unwrap();
        let verdict = revision(&proposal(&made).await);
        for n in 1..=20 {
            let slug = format!("later-{n}");
            let order = admit_sample(&made.env, &slug, &format!("t-{n}"), &made.repo, "p1");
            let params = rusqlite::params![slug, order.id, order.created_at];
            conn.execute(
                "INSERT INTO factory_improvements (id,study,body,state,work,decided_at)
                 SELECT ?1,study,json_set(body,'$.slug',?1),'started',?2,?3
                 FROM factory_improvements WHERE id='i1-1'",
                params,
            )
            .unwrap();
            conn.execute(
                "INSERT INTO factory_learning(improvement,kind,body,recorded_at)
                 SELECT ?1,'launch',json_set(body,'$.id',?2,'$.createdAt',?3),?3
                 FROM factory_learning WHERE improvement='i1-1' AND kind='launch'",
                params,
            )
            .unwrap();
            assert!(
                made.env
                    .storage
                    .move_order(&order, OrderPhase::Abandoned, "daemon", "stopped")
                    .unwrap()
            );
        }
        let recent = made.env.storage.improvements(20).unwrap();
        assert_eq!(recent.len(), 21);
        assert_eq!(recent.last().unwrap().id, "i1-1");
        let shown = made.call(json!({})).await.unwrap();
        let rows = shown["improvements"].as_array().unwrap();
        assert!(rows[..20].iter().all(|row| revision(row) > verdict));
        assert_eq!(rows[20]["learning"]["verdict"]["value"], "inconclusive");
    });
}

#[test]
fn either_tool_failure_or_repetition_proves_a_hit_but_zero_needs_both_counts() {
    run(async {
        let made = Studied::new(4, true, Some(&[]));
        made.answers(
            &json!([
                {"order":"o-n0","complete":true,"traces":1,"repeatedCalls":null,"failedCalls":1},
                {"order":"o-n1","complete":true,"traces":1,"repeatedCalls":1,"failedCalls":null},
                {"order":"o-n2","complete":true,"traces":1,"repeatedCalls":null,"failedCalls":0},
                {"order":"o-n3","complete":true,"traces":1,"repeatedCalls":0,"failedCalls":0}
            ]),
            &[],
        );
        made.call(json!({"act":"run"})).await.unwrap();
        let report = made.settled().await;
        let tool = &report["diagnostics"]["metrics"]["tool"];
        assert_eq!(tool["eligible"], 3);
        assert_eq!(tool["affected"], 2);
        assert_eq!(tool["unknown"], 1);
    });
}

#[test]
fn the_window_hears_the_edited_decision_before_its_worker_starts() {
    run(async {
        for takes in [true, false] {
            let made = Studied::new(1, takes, Some(&[improvement("one", "p1")]));
            made.call(json!({"act":"run"})).await.unwrap();
            made.settled().await;
            let gate = Done::new();
            *made.env.panes.start_gate.borrow_mut() = Some(gate.clone());
            let change = record(
                "i1-1",
                0,
                json!({"kind":"launch","request":"Save the empty test case."}),
            );
            let told = timeout(Duration::from_secs(5), made.orders.act(Some(&change)))
                .await
                .expect("a receipt before the agent starts")
                .unwrap();
            let id = told["order"].as_str().expect("work id");
            let saved = proposal(&made).await;
            assert_eq!(saved["state"], "started");
            assert_eq!(saved["work"], id);
            assert_eq!(saved["learning"]["edited"], true);
            let thread = made
                .env
                .storage
                .order(id)
                .unwrap()
                .map_or_else(|| id.to_string(), |order| order.thread);
            let worker = made.env.storage.thread(&thread).unwrap().unwrap();
            assert!(worker.task.starts_with("Save the empty test case."));
            assert_eq!(worker.state, ThreadState::Starting);
            let again = made.orders.act(Some(&change)).await.unwrap();
            assert!(
                again["refused"]
                    .as_str()
                    .unwrap()
                    .contains("no improvement")
            );
            gate.finish();
            begun(&made.env, &thread).await;
            assert_eq!(proposal(&made).await["work"], id);
        }
    });
}
