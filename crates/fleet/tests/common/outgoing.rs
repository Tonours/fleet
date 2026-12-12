//! An owner, an actual published section and simulated Slack destinations.
use super::*;
use crate::slack_support::{idle_chief, idle_topo, slack_actions};
use fleet::config::schema::SlackConfig;
use fleet::daemon::slack::{Slack, SlackOptions, api::SlackApi, create_slack};

fn messenger(f: &Fake) -> Rc<Slack> {
    let bin = |name: &str| f.bin.join(name).display().to_string();
    write_script(
        &f.bin.join("test-helper"),
        "#!/bin/sh\necho xoxb-localtestonly\n",
    );
    write_script(
        &f.bin.join("test-post"),
        include_str!("../fixtures/review-slack.py"),
    );
    let mut config = SlackConfig {
        owner: "UOWNER".into(),
        review_request_channel: Some("CTEST".into()),
        ..Default::default()
    };
    for (name, id) in [
        ("lea", "ULEA"),
        ("dup1", "UAA"),
        ("dup2", "UAA"),
        ("self", "UOWNER"),
    ] {
        config.users.insert(name.into(), id.into());
    }
    create_slack(SlackOptions {
        source_policy: None,
        storage: f.storage.clone(),
        api: SlackApi::new(&bin("test-post"), &bin("test-helper")),
        config,
        timezone: "UTC".into(),
        log: Rc::new(|_| {}),
        on_fatal: Rc::new(|e| panic!("{}", e.message())),
        now: None,
        mono: None,
        sweep_ms: None,
        sleep: None,
        actions: slack_actions(
            &f.storage,
            idle_topo(),
            Rc::new(String::new),
            idle_chief(),
            None,
        ),
    })
}
struct Case {
    f: Fake,
    l: Rc<Linear>,
    env: Env,
    api: Rc<Proofs>,
    slack: Rc<Slack>,
    v: Value,
}
async fn ready() -> Case {
    let (f, l, env, api) = setup().await;
    report_ui(&api, "first").await;
    let v = detail(&f, &api).await;
    let preview = owner_call(&f, &api, action(&v, "preview", "local")).await;
    let mut send = action(&v, "publish", "publish");
    send["preview"] = preview["preview"].clone();
    assert_eq!(owner_call(&f, &api, send).await["state"], "verified");
    let slack = messenger(&f);
    Case {
        f,
        l,
        env,
        api,
        slack,
        v,
    }
}
impl Case {
    fn payload(&self, mut req: Value) -> Value {
        req["epoch"] = json!(self.f.storage.journal_epoch().unwrap());
        req["repo"] = json!("Acme/App");
        req["number"] = json!(7);
        req
    }
    async fn call(&self, req: Value) -> Value {
        self.api
            .review(Some(self.slack.clone()), Some(self.payload(req)))
            .await
            .unwrap()
    }
    fn preview(&self, route: &str) -> Value {
        json!({"action":"preview","route":route,"head":self.v["head"],"seen":self.v["seen"],"text":"Peux-tu relire l’export ?"})
    }
    async fn confirm(&self, route: &str, key: &str) -> Value {
        let mut req = self.preview(route);
        let prepared = self.call(req.clone()).await;
        assert_eq!(prepared["state"], "prepared", "{prepared}");
        assert_eq!(prepared["proposal"]["missing"], 1);
        assert_eq!(prepared["proposal"]["scopeVersion"], 1);
        req["action"] = json!("confirm");
        req["operation"] = json!(key);
        req["preview"] = prepared["preview"].clone();
        req
    }
    fn mode(&self, mode: &str) {
        fs::write(self.f.bin.join("mode"), mode).unwrap()
    }
    fn posts(&self) -> Vec<Value> {
        fs::read_to_string(self.f.bin.join("posts"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
    async fn check(&self) -> Value {
        self.call(json!({"action":"check","target":"send"})).await
    }
    async fn revoke(&self) -> Value {
        self.call(json!({"action":"revoke","target":"send","operation":"stop"}))
            .await
    }
}

#[test]
fn first_request_rechecks_revision_and_never_reroutes_or_double_posts() {
    run(async {
        let c = ready().await;
        let mut methods = Methods::new();
        c.api.register_review(&mut methods, Default::default());
        assert_eq!(methods["desktop-review"].access, Access::OwnerTerminal);
        assert_eq!(
            c.call(json!({"action":"detail"})).await["routes"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        let req = c.confirm("channel", "send").await;
        assert!(c.posts().is_empty());
        let mut changed = req.clone();
        changed["text"] = json!("Un autre message");
        assert_eq!(c.call(changed.clone()).await["state"], "changed");
        c.mode("shared");
        assert_eq!(c.call(req.clone()).await["state"], "changed");
        c.mode("");
        let original = read(&c.f);
        let mut pr = original.clone();
        pr["headRefOid"] = json!("a".repeat(40));
        write(&c.f, &pr);
        assert_eq!(c.call(req.clone()).await["state"], "changed");
        pr = original.clone();
        pr["isDraft"] = json!(true);
        write(&c.f, &pr);
        assert_eq!(c.call(req.clone()).await["state"], "draft");
        assert_eq!(detail(&c.f, &c.api).await["held"], Value::Null);
        pr["state"] = json!("CLOSED");
        write(&c.f, &pr);
        assert_eq!(c.call(req.clone()).await["state"], "closed");
        pr["state"] = json!("OPEN");
        pr["isDraft"] = json!(false);
        pr["body"] = json!("Manual edit");
        write(&c.f, &pr);
        assert_eq!(c.call(req.clone()).await["state"], "evidence");
        write(&c.f, &original);
        assert!(c.posts().is_empty());
        let (a, b) = tokio::join!(c.call(req.clone()), c.call(req.clone()));
        assert!(
            a["state"] == "delivered" || b["state"] == "delivered",
            "{a} {b}"
        );
        let posts = c.posts();
        assert_eq!(posts.len(), 1);
        assert_eq!(
            posts[0]["text"],
            "Peux-tu relire l’export ?\nhttps://github.com/acme/app/pull/7\nVérifications dans la PR · https://github.com/acme/app/pull/7#v%C3%A9rifications"
        );
        assert_eq!(posts[0]["channel"], "CTEST");
        fs::write(c.f.bin.join("offline"), "").unwrap();
        assert_eq!(
            c.api
                .review(None, Some(c.payload(req.clone())))
                .await
                .unwrap()["state"],
            "delivered"
        );
        assert!(c.api.review(None, Some(c.payload(changed))).await.is_err());
        assert!(c.revoke().await["request"]["revoked"].is_number());
        assert!(
            c.f.storage
                .tech_pr_links("CTEST")
                .unwrap()
                .contains(&("acme/app".into(), 7))
        );
        assert!(c.f.storage.tech_pr_links("COTHER").unwrap().is_empty());
        assert!(
            c.f.storage
                .tech_pr_message_for("CTEST", "acme/app", 7)
                .unwrap()
                .is_none()
        );
        fs::remove_file(c.f.bin.join("offline")).unwrap();
        let mut stale = req;
        stale["operation"] = json!("stale");
        assert_eq!(c.call(stale).await["state"], "changed");
        assert_eq!(c.posts().len(), 1);
    });
}

#[test]
fn unknown_dm_can_only_be_proven_on_its_original_channel_and_stays_revoked() {
    run(async {
        let mut c = ready().await;
        let req = c.confirm("dm:lea", "send").await;
        c.mode("lost");
        let row = c.call(req.clone()).await;
        assert_eq!(row["state"], "unknown", "{row}");
        assert_eq!(row["request"]["channel"], "DTEST");
        assert_eq!(c.posts().len(), 1);
        c.api = service(&c.f, &c.env);
        c.slack = messenger(&c.f);
        let op = json!({"action":"operation","operation":"send"});
        assert_eq!(
            c.api.review(None, Some(c.payload(op))).await.unwrap()["state"],
            "unknown"
        );
        for mode in ["other", "marker", "absent", "move"] {
            c.mode(mode);
            assert_eq!(c.check().await["state"], "unknown");
        }
        let revoked = c.revoke().await;
        assert_eq!(revoked["state"], "unknown");
        assert_eq!(c.revoke().await, revoked);
        assert_eq!(c.call(c.preview("channel")).await["state"], "active");
        c.slack.stop().await;
        c.mode("exact");
        assert_eq!(c.check().await["state"], "unknown");
        let found = c
            .call(json!({"action":"check","target":"send","ts":"123.000456"}))
            .await;
        assert_eq!(found["state"], "delivered");
        assert_eq!(found["request"]["revoked"], revoked["request"]["revoked"]);
        c.f.storage.prune("2099").unwrap();
        assert_eq!(c.call(req).await, found);
        assert!(c.f.storage.tech_pr_links("DTEST").unwrap().is_empty());
        assert_eq!(c.posts().len(), 1);
        let calls = fs::read_to_string(c.f.bin.join("slack-calls")).unwrap();
        assert_eq!(
            calls.lines().filter(|l| *l == "conversations.open").count(),
            1
        );
    });
}

#[test]
fn only_a_confirmed_refusal_unlocks_a_new_first_post() {
    run(async {
        let c = ready().await;
        for text in [
            "@here",
            "~/local/output.png",
            "<on-call>",
            "xoxb-fake-example",
        ] {
            let mut req = c.preview("channel");
            req["text"] = json!(text);
            assert_eq!(c.call(req).await["state"], "invalid");
        }
        for mode in ["deleted", "team", "bot", "stranger", "app"] {
            c.mode(mode);
            assert_eq!(
                c.call(c.preview("dm:lea")).await["state"],
                "destination",
                "{mode}"
            );
        }
        c.mode("wrong");
        let wrong = c.confirm("dm:lea", "wrong").await;
        assert_eq!(c.call(wrong).await["state"], "cancelled");
        assert!(c.posts().is_empty());
        c.mode("refused");
        let req = c.confirm("channel", "send").await;
        assert_eq!(c.call(req.clone()).await["state"], "refused");
        let mut stale = req;
        stale["operation"] = json!("try");
        assert_eq!(c.call(stale).await["state"], "changed");
        c.mode("malformed");
        let new = c.confirm("channel", "try").await;
        let mut other = new.clone();
        other["operation"] = json!("race");
        let (a, b) = tokio::join!(c.call(new), c.call(other));
        assert!(a["state"] == "unknown" || b["state"] == "unknown");
        assert_eq!(c.call(c.preview("dm:lea")).await["state"], "active");
        assert_eq!(c.posts().len(), 2);
    });
}

async fn waiting(c: &Case) {
    tokio::time::timeout(std::time::Duration::from_secs(12), async {
        while !c.f.bin.join("waiting").exists() {
            tokio::time::sleep(std::time::Duration::from_millis(8)).await;
        }
    })
    .await
    .expect("Slack barrier");
}

#[test]
fn cancellation_before_and_after_the_dispatch_claim_have_different_receipts() {
    run(async {
        for (mode, initial, end, count) in [
            ("hold-open", "reserved", "cancelled", 0),
            ("hold-post", "unknown", "unknown", 1),
        ] {
            let c = ready().await;
            let req = c.confirm("dm:lea", "send").await;
            c.mode(mode);
            let op = json!({"action":"operation","operation":"send"});
            {
                let mut confirm = Box::pin(c.call(req));
                tokio::select! {
                    res = &mut confirm => panic!("unexpected completion {res}"),
                    () = waiting(&c) => {}
                }
                assert_eq!(c.call(op.clone()).await["state"], initial);
                assert!(
                    tokio::time::timeout(std::time::Duration::from_millis(10), confirm)
                        .await
                        .is_err()
                );
            }
            assert_eq!(c.call(op).await["state"], end);
            assert_eq!(c.posts().len(), count);
            assert_eq!(
                c.call(c.preview("channel")).await["state"],
                if count == 0 { "prepared" } else { "active" }
            );
        }
    });
}

#[test]
fn pause_revoke_or_a_late_push_while_opening_a_dm_stops_the_post() {
    run(async {
        for race in ["pause", "revoke", "push", "change", "rename"] {
            let c = ready().await;
            let req = c.confirm("dm:lea", "send").await;
            c.mode("hold-open");
            let (reply, ()) = tokio::join!(c.call(req), async {
                waiting(&c).await;
                match race {
                    "pause" => {
                        mission_action(&c.f, &c.l, "pause", "wait", None).await;
                    }
                    "revoke" => {
                        assert_eq!(c.revoke().await["state"], "cancelled");
                    }
                    "push" => {
                        let mut p = read(&c.f);
                        p["headRefOid"] = json!("b".repeat(40));
                        write(&c.f, &p);
                    }
                    "rename" => c.mode("rename"),
                    _ => c.mode("move"),
                }
                fs::write(c.f.bin.join("continue"), "").unwrap();
            });
            assert_eq!(reply["state"], "cancelled", "{race}");
            let reason = match race {
                "pause" => "paused",
                "revoke" => "withdrawn",
                "change" => "destination",
                _ => "changed",
            };
            assert_eq!(reply["request"]["reason"], reason, "{race}");
            assert!(c.posts().is_empty(), "{race}");
        }
    });
}

#[test]
fn outgoing_request_stays_private_on_the_real_socket() {
    run(async {
        let (f, _, _, api) = setup().await;
        let dir = temp_dir();
        let socket = dir.path().join("fleet.sock");
        let mut methods = Methods::new();
        api.register_review(&mut methods, Default::default());
        let mut options = SocketServerOptions::new(
            Rc::new(|_| {
                Ok(Caller::Session {
                    session_id: "worker".into(),
                })
            }),
            Rc::new(|error| panic!("{error}")),
        );
        options.acts_as_owner = Rc::new(|_| true);
        let server = create_socket_server(methods, options);
        server.listen(&socket).unwrap();
        let epoch = f.storage.journal_epoch().unwrap();
        let reply=tokio::task::spawn_blocking(move||fleet::client::request(&socket,
        &json!({"id":"audience","method":"desktop-review","params":{"repo":"acme/app","number":7,"epoch":epoch,"action":"detail"}}),5000)).await.unwrap().unwrap();
        server.stop().await;
        assert_eq!(reply["code"], "forbidden", "{reply}");
    });
}

#[test]
fn confirmation_rechecks_the_owner_visibility_observations_and_mission() {
    run(async {
        let c = ready().await;
        let req = c.confirm("channel", "send").await;
        for (flag, expected) in [("viewer", "unavailable"), ("visibility", "changed")] {
            let path = c.f.bin.join(flag);
            fs::write(&path, "").unwrap();
            assert_eq!(c.call(req.clone()).await["state"], expected);
            fs::remove_file(path).unwrap();
        }
        let original = read(&c.f);
        let mut pr = original.clone();
        pr["author"]["login"] = json!("another");
        write(&c.f, &pr);
        assert_eq!(c.call(req.clone()).await["state"], "unavailable");
        write(&c.f, &original);
        report_ui(&c.api, "replacement").await;
        assert_eq!(c.call(req).await["state"], "changed");
        let v = detail(&c.f, &c.api).await;
        let mut preview = c.preview("channel");
        preview["seen"] = v["seen"].clone();
        mission_action(&c.f, &c.l, "abandon", "end", None).await;
        assert_eq!(c.call(preview.clone()).await["state"], "paused");
        pr = original.clone();
        pr["body"] = json!("");
        write(&c.f, &pr);
        preview["seen"] = detail(&c.f, &c.api).await["seen"].clone();
        assert_eq!(c.call(preview).await["state"], "paused");
        assert!(c.posts().is_empty());
    });
}

#[test]
fn review_rechecks_published_captures_before_sending() {
    run(async {
        let mut c = ready().await;
        let (_, shared) = upload(&c.f, &c.api, &c.v, "pair").await;
        assert_eq!(shared["state"], "verified");
        c.v = detail(&c.f, &c.api).await;
        let mut send = action(&c.v, "preview", "preview");
        let preview = owner_call(&c.f, &c.api, send.clone()).await;
        send["action"] = json!("publish");
        send["preview"] = preview["preview"].clone();
        assert_eq!(owner_call(&c.f, &c.api, send).await["state"], "verified");
        let mut req = c.preview("channel");
        let prepared = c.call(req.clone()).await;
        assert_eq!(prepared["proposal"]["missing"], 0, "{prepared}");
        req["action"] = json!("confirm");
        req["preview"] = prepared["preview"].clone();
        req["operation"] = json!("send");
        fs::write(c.f.bin.join("corrupt"), "").unwrap();
        let reply = c.call(req).await;
        assert_eq!(reply["state"], "evidence", "{reply}");
        assert!(c.posts().is_empty());
    });
}

#[test]
fn a_delivery_storage_error_propagates_and_the_claim_survives() {
    run(async {
        let c = ready().await;
        let req = c.confirm("channel", "send").await;
        let db = rusqlite::Connection::open(format!("{}/fleet.sqlite", c.env.dir)).unwrap();
        db.execute_batch(
            "CREATE TRIGGER fail_delivery BEFORE UPDATE OF state ON review_requests
            WHEN NEW.state='delivered' BEGIN SELECT RAISE(ABORT,'disk error'); END;",
        )
        .unwrap();
        let reply = c
            .api
            .review(Some(c.slack.clone()), Some(c.payload(req.clone())))
            .await;
        assert!(
            matches!(reply, Err(fleet::daemon::socket::CallError::Storage(_))),
            "{reply:?}"
        );
        db.execute_batch("DROP TRIGGER fail_delivery").unwrap();
        assert_eq!(c.call(req).await["state"], "unknown");
        assert_eq!(c.check().await["state"], "delivered");
        assert_eq!(c.posts().len(), 1);
    });
}

#[test]
fn slack_rejections_and_ambiguous_responses_have_distinct_receipts() {
    run(async {
        for ambiguous in ["request_timeout", "ratelimited"] {
            let c = ready().await;
            for refusal in ["invalid_auth", "missing_scope"] {
                c.mode(refusal);
                let req = c.confirm("channel", refusal).await;
                assert_eq!(c.call(req).await["state"], "refused");
            }
            c.mode(ambiguous);
            let req = c.confirm("channel", "send").await;
            assert_eq!(c.call(req).await["state"], "unknown");
            assert_eq!(c.call(c.preview("channel")).await["state"], "active");
            assert_eq!(c.posts().len(), 3);
        }
    });
}
