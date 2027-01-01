//! An owner, an actual published section and simulated Slack destinations.
use super::common::database::open_storage;
use super::*;
use crate::slack_support::{idle_chief, idle_topo, slack_actions};
use fleet::config::schema::SlackConfig;
use fleet::daemon::slack::{Slack, SlackOptions, api::SlackApi, create_slack};

fn messenger(f: &Fake) -> Rc<Slack> {
    messenger_with_storage(f, f.storage.clone())
}
fn messenger_with_storage(f: &Fake, storage: Rc<Storage>) -> Rc<Slack> {
    let bin = |name: &str| f.bin.join(name).display().to_string();
    write_script(
        &f.bin.join("test-helper"),
        "#!/bin/sh\necho xoxb-localtestonly\n",
    );
    if !f.bin.join("test-post").exists() {
        f.stub("test-post", review_slack::answer);
    }
    let mut config = SlackConfig {
        review_followup: f.bin.join("follow").exists(),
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
        storage: storage.clone(),
        api: SlackApi::new(&bin("test-post"), &bin("test-helper")),
        config,
        auto_verdict: false,
        timezone: "UTC".into(),
        log: Rc::new(|_| {}),
        on_fatal: Rc::new(|e| panic!("{}", e.message())),
        now: None,
        mono: None,
        sweep_ms: None,
        sleep: None,
        actions: slack_actions(
            &storage,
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
    async fn enable(&mut self) {
        self.enable_route("channel").await;
    }
    async fn enable_route(&mut self, route: &str) {
        fs::write(self.f.bin.join("follow"), "").unwrap();
        self.slack = messenger(&self.f);
        let mut req = self.preview(route);
        let preview = self.call(req.clone()).await;
        assert_eq!(preview["proposal"]["scopeVersion"], 2, "{preview}");
        req["action"] = json!("confirm");
        req["preview"] = preview["preview"].clone();
        req["operation"] = json!("send");
        let posted = self.call(req.clone()).await;
        assert_eq!(posted["state"], "delivered", "{posted}");
        assert_eq!(self.call(req.clone()).await["state"], "delivered");
        req["text"] = json!("Autre demande");
        assert!(
            self.api
                .review(None, Some(self.payload(req)))
                .await
                .is_err()
        );
        assert_eq!(self.posts().len(), 1);
    }
    async fn step(&self) -> Value {
        fleet::time::skew_clock(301000);
        self.api.follow_reviews(&self.slack).await.unwrap();
        let v = self.call(json!({"action":"detail"})).await;
        v["history"][0]["watch"].clone()
    }
    async fn assignment(&self) -> Value {
        cli(&self.api, "s2", request("detail"), false).await["assignment"].clone()
    }
    fn feedback(&self) {
        let mut pr = read(&self.f);
        let page = |nodes: Value| json!({"pageInfo":{"hasNextPage":false},"nodes":nodes});
        let one = json!({"id":"IC_1","fullDatabaseId":"3100000000","createdAt":"2099-01-01T12:00:00Z","body":"Correct the export","author":{"login":"lea","__typename":"User"},"authorAssociation":"MEMBER","url":"https://github.com/acme/app/pull/7#discussion_r3100000000","pullRequestReview":{"id":"R1","state":"COMMENTED"}});
        let mut other = one.clone();
        other["id"] = json!("C2");
        other["body"] = json!("Include suspended users?");
        pr["comments"] = page(json!([other]));
        pr["reviews"] = page(json!([]));
        pr["latestOpinionatedReviews"] = page(json!([]));
        pr["reviewThreads"] =
            page(json!([{"isResolved":false,"comments":page(json!([one.clone(),one]))}]));
        pr["mergeable"] = json!("MERGEABLE");
        pr["commits"] = json!({"nodes":[{"commit":{"oid":pr["headRefOid"],"statusCheckRollup":{"state":"SUCCESS","contexts":page(json!([{"__typename":"StatusContext","state":"SUCCESS"}]))}}}]});
        write(&self.f, &pr)
    }
    fn push(&self, ch: &str, ci: &str) {
        let mut p = read(&self.f);
        p["headRefOid"] = json!(ch.repeat(40));
        p["commits"]["nodes"][0]["commit"]["oid"] = p["headRefOid"].clone();
        p["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["state"] = json!(ci);
        write(&self.f, &p)
    }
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
        for (refusal, ambiguous) in [
            ("invalid_auth", "request_timeout"),
            ("missing_scope", "ratelimited"),
            ("restricted_action", "internal_error"),
            ("access_denied", "fatal_error"),
        ] {
            let c = ready().await;
            c.mode(refusal);
            let req = c.confirm("channel", refusal).await;
            assert_eq!(c.call(req).await["state"], "refused", "{refusal}");
            c.mode(ambiguous);
            let req = c.confirm("channel", "send").await;
            assert_eq!(c.call(req).await["state"], "unknown");
            assert_eq!(c.call(c.preview("channel")).await["state"], "active");
            assert_eq!(c.posts().len(), 2);
        }
    });
}

#[test]
fn delegated_review_tracks_the_decision_and_recovers_each_lost_receipt() {
    run(async {
        let mut c = ready().await;
        c.enable().await;
        c.feedback();
        let f = &c.f;
        let v = c.step().await;
        assert_eq!(v["phase"], "working", "{v}");
        let id = c.assignment().await;
        assert!(id.is_string(), "{id}");
        assert_eq!(c.step().await["phase"], "working");
        assert_eq!(id, c.assignment().await);
        let asks = create_asks(AsksOptions::new(
            f.storage.clone(),
            FleetSpec {
                timezone: "UTC".into(),
                agents: vec![],
                projects: f.deps(LinearMode::Live).projects.into(),
            },
        ));
        let choice=asks.question("s2",Some(&json!({"text":"Include suspended users?","options":[{"key":"no","label":"Keep current scope"}]}))).unwrap();
        let q = &choice["id"];
        let reply = |assignment: &Value, ch: &str| json!({"id":assignment,"answer":json!({"assignment":assignment,"head":ch.repeat(40),"items":[{"id":"IC_1","technical":true,"reply":"Export corrigé"},{"id":"C2","technical":false,"decision":q,"reply":"Périmètre conservé"}]}).to_string()});
        c.push("b", "FAILURE");
        assert_eq!(c.step().await["phase"], "decision");
        assert_eq!(c.posts().len(), 1);
        c.push("b", "SUCCESS");
        assert!(asks.answer("s2", Some(&reply(&id, "b"))).is_err());
        let early = json!({"assignment":id,"head":"b".repeat(40),"items":[{"id":"IC_1","technical":true,"reply":"Export corrigé"},{"id":"C2","technical":true,"reply":"Déjà fait"}]});
        assert!(
            asks.answer("s2", Some(&json!({"id":id,"answer":early.to_string()})))
                .is_err()
        );
        assert_eq!(c.step().await["phase"], "decision");
        assert_eq!(c.posts().len(), 1);
        report_ui(&c.api, "before-decision").await;
        asks.answer_question(Some(&json!({"id":q,"key":"no"})))
            .unwrap();
        c.push("c", "FAILURE");
        asks.answer("s2", Some(&reply(&id, "c"))).unwrap();
        assert_eq!(c.step().await["phase"], "checks");
        report_ui(&c.api, "after-decision").await;
        assert_eq!(c.step().await["phase"], "ci");
        c.push("d", "SUCCESS");
        assert_eq!(c.step().await["phase"], "working");
        let second = c.assignment().await;
        assert_ne!(id, second);
        asks.answer("s2", Some(&reply(&second, "d"))).unwrap();
        report_ui(&c.api, "after-push").await;
        fs::write(f.bin.join("lose"), "").unwrap();
        assert_eq!(c.step().await["phase"], "unknown");
        assert_eq!(c.step().await["phase"], "unavailable");
        fs::remove_file(f.bin.join("offline")).unwrap();
        fs::write(f.bin.join("loseReply"), "").unwrap();
        c.api = service(f, &c.env);
        assert_eq!(c.step().await["phase"], "unknown");
        fs::remove_file(f.bin.join("loseReply")).unwrap();
        assert_eq!(c.step().await["phase"], "reply");
        c.mode("lost");
        assert_eq!(c.step().await["phase"], "unknown");
        c.mode("absent");
        assert_eq!(c.step().await["phase"], "unknown");
        c.mode("");
        assert_eq!(c.step().await["phase"], "updated");
        assert_eq!(c.step().await["phase"], "active");
        c.push("e", "SUCCESS");
        assert_eq!(c.step().await["phase"], "active");
        assert_eq!(calls(f, "pulls/7/comments/3100000000/replies"), 1);
        assert_eq!(calls(f, "issues/7/comments"), 1);
        let posts = c.posts();
        assert_eq!(posts.len(), 2);
        assert_eq!(posts[1]["channel"], posts[0]["channel"]);
        assert_eq!(posts[1]["thread_ts"], "123.000456");
        assert_eq!(posts[1]["reply_broadcast"], false);
        // Recreate the desktop-facing services and read the complete chain
        // from the same isolated database after the owner has been away.
        let expected = desktop(f, &c.l, json!({"action":"detail","id":"uuid"})).await;
        let reopened = Rc::new(open_storage(format!("{}/fleet.sqlite", c.env.dir)).unwrap());
        let mut deps = f.deps(LinearMode::Live);
        deps.storage = reopened.clone();
        let linear = create_linear(deps);
        let fresh = desktop(f, &linear, json!({"action":"detail","id":"uuid"})).await;
        assert_eq!(fresh["mission"]["id"], "uuid");
        assert_eq!(fresh["plan"]["state"], "approved");
        assert_eq!(fresh["plan"]["revision"], 1);
        assert!(fresh["plan"]["fingerprint"].is_string());
        assert_eq!(fresh["plan"], expected["plan"]);
        assert_eq!(fresh["prs"][0]["number"], 7);
        let api = service_with_storage(f, &c.env, reopened);
        let result = detail(f, &api).await;
        assert_eq!(result["head"], "e".repeat(40));
        assert_eq!(result["current"], json!([]));
        assert!(
            result["history"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["head"] == "d".repeat(40))
        );
        let query = c.payload(json!({"action":"detail"}));
        let review = api.review(None, Some(query)).await.unwrap();
        let row = &review["history"][0];
        assert_eq!(row["proposal"]["issue"], "uuid");
        assert_eq!(row["proposal"]["audience"]["id"], posts[0]["channel"]);
        assert_eq!(row["watch"]["phase"], "disabled");
        let actions = row["activity"].as_array().unwrap();
        assert_eq!(
            actions
                .iter()
                .filter(|a| a["kind"] == "reply" && a["outcome"] == "verified")
                .count(),
            2
        );
        assert_eq!(
            actions
                .iter()
                .filter(|a| a["kind"] == "reminder" && a["outcome"] == "verified")
                .count(),
            1
        );
        assert_eq!(c.posts().len(), 2);
        c.revoke().await;
        let mut closed = read(f);
        closed["state"] = json!("CLOSED");
        write(f, &closed);
        assert_eq!(c.step().await["phase"], "withdrawn");
    })
}

#[test]
fn delegated_review_only_resumes_the_pinned_done_ticket_after_prune() {
    run(async {
        let mut c = ready().await;
        c.enable().await;
        let e = &c.env;
        let f = &c.f;
        let ids: Vec<_> = e
            .panes
            .starts
            .borrow()
            .iter()
            .map(|p| p.thread.clone().unwrap())
            .collect();
        let worker = e.thread(&ids[1]);
        let repo = worker.repo.as_deref().unwrap();
        let branch = worker.branch.as_deref().unwrap();
        mission_support::git(
            repo,
            &["push", "origin", &format!("HEAD:refs/heads/{branch}")],
        );
        let head = mission_support::git(repo, &["rev-parse", "HEAD"]);
        for id in ids.iter().rev() {
            let t = e.thread(id);
            e.threads.resolve(Some(&json!({"id":id}))).await.unwrap();
            if t.repo.is_some() && Path::new(&t.dir).exists() {
                mission_support::git(repo, &["worktree", "remove", &t.dir]);
            }
            e.storage.set_thread_kept(id, None).unwrap();
        }
        f.storage
            .set_ticket(
                "uuid",
                &TicketPatch {
                    state: Some(TicketState::Done),
                    ..Default::default()
                },
                "2026",
            )
            .unwrap();
        e.storage.prune("2099").unwrap();
        assert!(e.storage.thread(&ids[1]).unwrap().is_none());
        c.feedback();
        let mut pr = read(f);
        pr["headRefOid"] = json!(head);
        pr["commits"]["nodes"][0]["commit"]["oid"] = json!(head);
        write(f, &pr);
        assert_eq!(c.step().await["phase"], "starting");
        assert_eq!(c.step().await["phase"], "working");
        let started = e
            .panes
            .starts
            .borrow()
            .last()
            .unwrap()
            .thread
            .clone()
            .unwrap();
        assert!(e.thread(&started).task.starts_with("Fleet-plan uuid "));
        assert_eq!(f.ticket("uuid").starts, 1);
        let session = e.thread(&started).session_id.unwrap();
        let status = cli(&c.api, &session, request("detail"), false).await;
        assert!(status["assignment"].is_string(), "{status}");
        let mut record = action(&status, "record", "after-done");
        record["check"] = json!({"scenario":"api","title":"API","kind":"api","result":"passed","steps":"Relire","input":"un","output":"ok"});
        assert_eq!(
            cli(&c.api, &session, record, false).await["state"],
            "recorded"
        );
        // The worker completed its report just before another comment arrived.
        let asks = create_asks(AsksOptions::new(
            f.storage.clone(),
            FleetSpec {
                timezone: "UTC".into(),
                agents: vec![],
                projects: f.deps(LinearMode::Live).projects.into(),
            },
        ));
        let id = &status["assignment"];
        let report = json!({"assignment":id,"head":head,"items":[
            {"id":"IC_1","technical":true,"reply":"Corrigé"},
            {"id":"C2","technical":true,"reply":"Vérifié"}]});
        asks.answer(
            &session,
            Some(&json!({"id":id,"answer":report.to_string()})),
        )
        .unwrap();
        let mut next = pr["comments"]["nodes"][0].clone();
        next["id"] = json!("C3");
        pr["comments"]["nodes"].as_array_mut().unwrap().push(next);
        write(f, &pr);
        let mut previous = started;
        let mut session = session;
        // The replacement itself exits before reporting. Both cases must recover.
        for _ in 0..2 {
            let t = e.thread(&previous);
            e.threads
                .resolve(Some(&json!({"id":previous})))
                .await
                .unwrap();
            if Path::new(&t.dir).exists() {
                mission_support::git(repo, &["worktree", "remove", &t.dir]);
            }
            assert_eq!(c.step().await["phase"], "starting");
            assert_eq!(c.step().await["phase"], "working");
            let replacement = e
                .panes
                .starts
                .borrow()
                .last()
                .unwrap()
                .thread
                .clone()
                .unwrap();
            assert_ne!(replacement, previous);
            previous = replacement;
            session = e.thread(&previous).session_id.unwrap();
            let latest = cli(&c.api, &session, request("detail"), false).await;
            assert!(latest["assignment"].is_string(), "{latest}");
            assert_ne!(latest["assignment"], *id);
            assert_eq!(c.posts().len(), 1);
        }
        let letters = e.panes.prompts.borrow().len();
        c.revoke().await;
        e.threads.sweep().await.unwrap();
        assert_eq!(e.panes.prompts.borrow().len(), letters);
        assert_eq!(
            cli(&c.api, &session, request("detail"), false).await["state"],
            "paused"
        );
        assert_eq!(c.posts().len(), 1);
    })
}

#[test]
fn delegated_review_sources_are_versioned_and_stops_are_terminal() {
    run(async {
        for terminal in ["MERGED", "CLOSED", "withdrawn"] {
            let mut c = ready().await;
            c.enable().await;
            c.feedback();
            let f = &c.f;
            let v = c.step().await;
            let first = c.assignment().await;
            assert_eq!(v["phase"], "working");
            assert!(v["attempted"].as_i64().is_some());
            assert_eq!(v["due"], v["observed"].as_i64().unwrap() + 120000);
            let reads = calls(f, "graphql");
            c.api.follow_reviews(&c.slack).await.unwrap();
            assert_eq!(calls(f, "graphql"), reads);
            let mut p = read(f);
            p["comments"]["pageInfo"]["hasNextPage"] = json!(true);
            write(f, &p);
            let unavailable = c.step().await;
            assert_eq!(unavailable["phase"], "unavailable");
            assert_eq!(unavailable["observed"], v["observed"]);
            assert_eq!(
                unavailable["due"],
                unavailable["attempted"].as_i64().unwrap() + 300000
            );
            fleet::time::skew_clock(601000);
            assert_eq!(
                c.call(json!({"action":"detail"})).await["history"][0]["watch"]["phase"],
                "stalled"
            );
            p["comments"]["pageInfo"]["hasNextPage"] = json!(false);
            p["comments"]["nodes"][0]["authorAssociation"] = json!("NONE");
            write(f, &p);
            assert_eq!(c.step().await["phase"], "inspect");
            p["comments"]["nodes"][0]["authorAssociation"] = json!("MEMBER");
            p["comments"]["nodes"][0]["body"] = json!("Updated text");
            write(f, &p);
            assert!(c.assignment().await.is_null());
            assert_eq!(c.step().await["phase"], "working");
            assert_ne!(first, c.assignment().await);
            if terminal == "withdrawn" {
                c.revoke().await;
            } else {
                p["state"] = json!(terminal);
                write(f, &p);
            }
            assert_eq!(c.step().await["phase"], terminal.to_lowercase());
            p["state"] = json!("OPEN");
            write(f, &p);
            assert_eq!(c.step().await["phase"], terminal.to_lowercase());
            assert!(c.assignment().await.is_null());
            let prompts = c.env.panes.prompts.borrow().len();
            c.env.threads.sweep().await.unwrap();
            assert_eq!(c.env.panes.prompts.borrow().len(), prompts);
            assert_eq!(c.posts().len(), 1);
            assert_eq!(calls(f, "issues/7/comments"), 0);
        }
    })
}

#[test]
fn delegated_review_distinguishes_permission_from_activation_and_keeps_unrelated_ticks() {
    use fleet::storage::db::{EventChanges, EventKind, NewEvent};
    run(async {
        let mut c = ready().await;
        let prepared = c.call(c.preview("channel")).await;
        assert_eq!(prepared["proposal"]["scopeVersion"], 1);
        assert!(
            prepared["proposal"]["scope"]
                .as_str()
                .unwrap()
                .contains("sans suivi automatique")
        );
        c.enable().await;
        c.feedback();
        let f = &c.f;
        let events=[7,8].into_iter().map(|number|NewEvent{kind:EventKind::Feedback,subject:format!("acme/app#{number}"),body:json!({"repo":"Acme/App","number":number,"wakes":[{"id":"R1","trusted":true}]}),thread:None}).collect();
        f.storage
            .apply_events(
                &EventChanges {
                    events,
                    ..Default::default()
                },
                "2026",
            )
            .unwrap();
        let ordinary = || {
            f.storage
                .unticked_events()
                .unwrap()
                .into_iter()
                .filter(|e| e.kind == EventKind::Feedback)
                .map(|e| e.subject)
                .collect::<Vec<_>>()
        };
        assert_eq!(ordinary(), vec!["acme/app#8"]);
        use fleet::storage::db::{NewTick, TickItems};
        let owned = f
            .storage
            .open_events()
            .unwrap()
            .into_iter()
            .find(|e| e.subject == "acme/app#7")
            .unwrap();
        let competing = NewTick {
            id: "unrelated".into(),
            agent: "chief".into(),
            trigger: "event".into(),
            slot: "1".into(),
            admitted_at: "2026".into(),
        };
        let items = TickItems {
            events: vec![owned.id.clone()],
            ..Default::default()
        };
        assert!(!f.storage.admit_event_tick(&competing, &items).unwrap());
        f.storage.set_paused(true).unwrap();
        assert_eq!(c.step().await["phase"], "paused");
        assert!(f.storage.thread_asks("2026").unwrap().is_empty());
        f.storage.set_paused(false).unwrap();
        fs::remove_file(f.bin.join("follow")).unwrap();
        c.slack = messenger(f);
        assert_eq!(c.step().await["phase"], "disabled");
        assert_eq!(ordinary(), vec!["acme/app#8"]);
        fs::write(f.bin.join("follow"), "").unwrap();
        c.slack = messenger(f);
        assert_eq!(c.step().await["phase"], "working");
        let id = c.assignment().await;
        let asks = create_asks(AsksOptions::new(
            f.storage.clone(),
            FleetSpec {
                timezone: "UTC".into(),
                agents: vec![],
                projects: f.deps(LinearMode::Live).projects.into(),
            },
        ));
        // A pre-delegation GitHub wake must not keep an awake worker busy.
        use fleet::storage::db::{NewWake, SourceEvent, WakeRuleName};
        let worker = c.env.panes.starts.borrow()[1].thread.clone().unwrap();
        let event = SourceEvent {
            id: "previous".into(),
            source: "github".into(),
            key: owned.subject,
            generation: owned.id,
            text: "old delivery".into(),
            mode: "auto".into(),
            state: "done".into(),
            policy_version: 1,
            created_at: "2026".into(),
            decision: None,
        };
        f.storage
            .record_source_event(&event, std::slice::from_ref(&worker), None)
            .unwrap();
        let old = format!(
            "a{}",
            fleet::json::sha256_hex(&format!("previous:{worker}"))
        );
        let key = format!("{worker}:asked:{old}");
        f.storage
            .record_wakes(
                &worker,
                &[NewWake {
                    head: None,
                    key: key.clone(),
                    rule: WakeRuleName::Asked,
                    event: "old delivery".into(),
                    cause: None,
                    question_id: None,
                    session_id: None,
                }],
            )
            .unwrap();
        c.env.threads.sweep().await.unwrap();
        assert!(f.storage.wake(&key).unwrap().is_none());
        c.env.panes.set_state("s2", mission_support::IDLE);
        c.env.panes.set_screen("s2", "❯");
        c.env.threads.sweep().await.unwrap();
        assert!(
            f.storage
                .ask(id.as_str().unwrap())
                .unwrap()
                .unwrap()
                .typed_at
                .is_some()
        );
        for reply in ["a/message", "@mention", "x\u{200b}z", "<link>"] {
            let a = json!({"assignment":id,"head":read(f)["headRefOid"],"items":[{"id":"C2","reply":reply,"technical":true},{"id":"IC_1","reply":"ok","technical":true}]});
            assert!(
                asks.answer("s2", Some(&json!({"id":id,"answer":a.to_string()})))
                    .is_err()
            );
        }
        c.revoke().await;
        assert_eq!(ordinary(), vec!["acme/app#8"]);
        assert_eq!(c.posts().len(), 1);
    })
}

#[test]
fn delegated_review_stops_on_close_even_when_comment_list_is_truncated() {
    run(async {
        let mut c = ready().await;
        c.enable().await;
        c.feedback();
        assert_eq!(c.step().await["phase"], "working");
        let mut p = read(&c.f);
        p["state"] = json!("CLOSED");
        p["comments"]["pageInfo"]["hasNextPage"] = json!(true);
        write(&c.f, &p);
        assert_eq!(c.step().await["phase"], "closed");
        p["state"] = json!("OPEN");
        p["comments"]["pageInfo"]["hasNextPage"] = json!(false);
        write(&c.f, &p);
        assert_eq!(c.step().await["phase"], "closed");
        assert!(c.assignment().await.is_null());
    })
}

fn approve_with_text(p: &mut Value) {
    p["reviews"]["nodes"] = json!([{
        "id":"R1", "state":"APPROVED", "author":{"login":"lea","__typename":"User"},
        "authorAssociation":"MEMBER", "submittedAt":"2099-01-01T12:00:00Z",
        "commit":{"oid":p["headRefOid"]}, "body":"Ship it!",
        "url":"https://github.com/acme/app/pull/7#pullrequestreview-1"
    }]);
    p["latestOpinionatedReviews"] = p["reviews"].clone();
}

#[test]
fn delegated_review_approval_suppresses_reminder_but_preserves_replies() {
    run(async {
        for decision in [json!("APPROVED"), Value::Null] {
            let mut c = ready().await;
            c.enable().await;
            c.feedback();
            let f = &c.f;
            let mut p = read(f);
            p["reviewDecision"] = decision;
            approve_with_text(&mut p);
            for comment in p["reviewThreads"]["nodes"][0]["comments"]["nodes"]
                .as_array_mut()
                .unwrap()
            {
                comment["pullRequestReview"]["state"] = json!("APPROVED");
            }
            write(f, &p);
            assert_eq!(c.step().await["phase"], "working");
            let id = c.assignment().await;
            let asks = create_asks(AsksOptions::new(
                f.storage.clone(),
                FleetSpec {
                    timezone: "UTC".into(),
                    agents: vec![],
                    projects: f.deps(LinearMode::Live).projects.into(),
                },
            ));
            let report = json!({"assignment":id,"head":p["headRefOid"],"items":[{"id":"IC_1","technical":true,"reply":"Export corrigé"},{"id":"C2","technical":true,"reply":"Déjà vérifié"}]});
            asks.answer("s2", Some(&json!({"id":id,"answer":report.to_string()})))
                .unwrap();
            assert_eq!(c.step().await["phase"], "checks");
            report_ui(&c.api, "after").await;
            for _ in 0..5 {
                if c.step().await["phase"] == "approved" {
                    break;
                }
            }
            assert_eq!(calls(f, "issues/7/comments"), 1);
            assert_eq!(calls(f, "pulls/7/comments/3100000000/replies"), 1);
            assert_eq!(c.posts().len(), 1);
            let history = c.call(json!({"action":"detail"})).await;
            assert_eq!(history["history"][0]["watch"]["phase"], "approved");
            let actions = history["history"][0]["activity"].as_array().unwrap();
            assert!(
                actions
                    .iter()
                    .any(|a| a["kind"] == "approved" && a["head"] == p["headRefOid"])
            );
            assert!(!actions.iter().any(|a| a["kind"] == "reminder"));
        }
    })
}

#[test]
fn delegated_review_dm_requires_fresh_checks_after_the_last_choice_on_the_same_head() {
    run(async {
        let mut c = ready().await;
        c.enable_route("dm:lea").await;
        c.feedback();
        let f = &c.f;
        assert_eq!(c.step().await["phase"], "working");
        let id = c.assignment().await;
        let asks = create_asks(AsksOptions::new(
            f.storage.clone(),
            FleetSpec {
                timezone: "UTC".into(),
                agents: vec![],
                projects: f.deps(LinearMode::Live).projects.into(),
            },
        ));
        let choice=asks.question("s2",Some(&json!({"text":"Change the default?","options":[{"key":"no","label":"Keep current scope"}]}))).unwrap();
        let q = &choice["id"];
        report_ui(&c.api, "prechoice").await;
        asks.answer_question(Some(&json!({"id":q,"key":"no"})))
            .unwrap();
        let report = json!({"assignment":id,"head":read(f)["headRefOid"],"items":[{"id":"IC_1","technical":true,"reply":"Export corrigé"},{"id":"C2","technical":false,"decision":q,"reply":"Périmètre conservé"}]});
        asks.answer("s2", Some(&json!({"id":id,"answer":report.to_string()})))
            .unwrap();
        let wait = c.step().await;
        assert_eq!(wait["phase"], "checks");
        assert!(
            wait["detail"]
                .as_str()
                .unwrap()
                .contains("Export des contacts")
        );
        for result in ["blocked", "failed", "passed"] {
            let v = detail(f, &c.api).await;
            let mut record = action(&v, "record", result);
            record["check"] = json!({"title":"Export des contacts","scenario":"contacts","steps":"Exporter","kind":"manual","result":result,"after":"État constaté","reason":"Confirmation manuelle"});
            assert_eq!(owner_call(f, &c.api, record).await["state"], "recorded");
            if result != "passed" {
                assert_eq!(c.step().await["phase"], "checks");
            }
        }
        let mut p = read(f);
        let contexts =
            p["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]["nodes"].take();
        p["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]["nodes"] = json!([]);
        write(f, &p);
        assert_eq!(c.step().await["phase"], "ci");
        p["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]["nodes"] = contexts;
        for (state, reason) in [("CONFLICTING", "conflicting"), ("UNKNOWN", "mergeability")] {
            p["mergeable"] = json!(state);
            write(f, &p);
            assert_eq!(c.step().await["phase"], reason);
        }
        p["mergeable"] = json!("MERGEABLE");
        write(f, &p);
        assert_eq!(c.step().await["phase"], "publication");
        assert_eq!(c.step().await["phase"], "reply");
        assert_eq!(c.step().await["phase"], "reply");
        c.mode("other-dm");
        assert_eq!(c.step().await["phase"], "destination");
        c.mode("rename");
        assert_eq!(c.step().await["phase"], "destination");
        assert_eq!(c.posts().len(), 1);
        c.mode("lost");
        assert_eq!(c.step().await["phase"], "unknown");
        c.mode("");
        assert_eq!(c.step().await["phase"], "updated");
        let posts = c.posts();
        assert_eq!(posts.len(), 2);
        assert_eq!(posts[1]["channel"], "DTEST");
        assert_eq!(posts[1]["thread_ts"], "123.000456");
        assert_eq!(
            fs::read_to_string(f.bin.join("slack-calls"))
                .unwrap()
                .matches("conversations.open")
                .count(),
            1
        );
    })
}
async fn ready_to_remind() -> Case {
    let mut c = ready().await;
    c.enable().await;
    c.feedback();
    let f = &c.f;
    assert_eq!(c.step().await["phase"], "working");
    let id = c.assignment().await;
    let asks = create_asks(AsksOptions::new(
        f.storage.clone(),
        FleetSpec {
            timezone: "UTC".into(),
            agents: vec![],
            projects: f.deps(LinearMode::Live).projects.into(),
        },
    ));
    let report = json!({"assignment":id,"head":read(f)["headRefOid"],"items":[{"id":"IC_1","technical":true,"reply":"Export corrigé"},{"id":"C2","technical":true,"reply":"Comportement vérifié"}]});
    asks.answer("s2", Some(&json!({"id":id,"answer":report.to_string()})))
        .unwrap();
    report_ui(&c.api, "latest").await;
    for _ in 0..3 {
        if calls(f, "pulls/7/comments/3100000000/replies") == 1 {
            break;
        }
        c.step().await;
    }
    c
}

#[test]
fn delegated_review_refusal_and_revocation_during_route_verification_never_retry() {
    run(async {
        let c = ready_to_remind().await;
        c.mode("refused");
        assert_eq!(c.step().await["phase"], "destination");
        c.mode("");
        assert_eq!(c.step().await["phase"], "destination");
        assert_eq!(c.posts().len(), 2);

        let c = ready_to_remind().await;
        c.mode("hold-route");
        let (v, ()) = tokio::join!(c.step(), async {
            waiting(&c).await;
            c.revoke().await;
            fs::write(c.f.bin.join("continue"), "").unwrap();
        });
        assert_eq!(v["phase"], "withdrawn");
        assert_eq!(c.posts().len(), 1);
    })
}

#[test]
fn delegated_review_late_receipt_closes_the_original_round_after_partial_removal() {
    run(async {
        let c = ready_to_remind().await;
        let f = &c.f;
        c.mode("lost");
        assert_eq!(c.step().await["phase"], "unknown");
        let mut p = read(f);
        p["reviewThreads"]["nodes"][0]["isResolved"] = json!(true);
        write(f, &p);
        c.mode("absent");
        assert_eq!(c.step().await["phase"], "unknown");
        c.mode("");
        c.step().await;
        assert_eq!(c.step().await["phase"], "active");
        assert!(c.assignment().await.is_null());
        assert_eq!(c.posts().len(), 2);
    })
}

#[test]
fn delegated_review_withdrawn_question_never_blocks_a_replacement_or_two_decisions() {
    run(async {
        let mut c = ready().await;
        c.enable().await;
        c.feedback();
        let f = &c.f;
        let mut p = read(f);
        p["reviewThreads"]["nodes"] = json!([]);
        write(f, &p);
        assert_eq!(c.step().await["phase"], "working");
        let id = c.assignment().await;
        let asks = create_asks(AsksOptions::new(
            f.storage.clone(),
            FleetSpec {
                timezone: "UTC".into(),
                agents: vec![],
                projects: f.deps(LinearMode::Live).projects.into(),
            },
        ));
        let ask = |text: &str| {
            asks.question(
                "s2",
                Some(&json!({"text":text,"options":[{"key":"no","label":"Keep current scope"}]})),
            )
            .unwrap()["id"]
                .clone()
        };
        let first = ask("Change the default?");
        assert_eq!(c.step().await["phase"], "decision");
        asks.withdraw_question("s2", Some(&json!({"id":first})))
            .unwrap();
        assert_eq!(c.step().await["phase"], "working");
        let a = ask("Change the default?");
        let b = ask("Include suspended users?");
        for q in [&a, &b] {
            asks.answer_question(Some(&json!({"id":q,"key":"no"})))
                .unwrap();
        }
        let finish = |extra: Value| {
            let report = json!({"assignment":id,"head":read(f)["headRefOid"],"decisions":extra,"items":[{"id":"C2","technical":false,"decision":a,"reply":"Périmètre conservé"}]});
            asks.answer("s2", Some(&json!({"id":id,"answer":report.to_string()})))
        };
        assert!(finish(json!([])).is_err());
        assert!(finish(json!([b, "foreign-id"])).is_err());
        finish(json!([b])).unwrap();
        assert_eq!(c.step().await["phase"], "checks");
        assert_eq!(c.posts().len(), 1);
    })
}
#[test]
fn delegated_review_inspects_unattributed_feedback_and_requires_the_latest_version_before_push() {
    run(async {
        let mut c = ready().await;
        c.enable().await;
        c.feedback();
        let f = &c.f;
        let mut p = read(f);
        let mut ghost = p["comments"]["nodes"][0].clone();
        ghost["id"] = json!("ghost");
        ghost["author"] = Value::Null;
        ghost["createdAt"] = json!("2001-01-01T00:00:00Z");
        p["comments"]["nodes"].as_array_mut().unwrap().push(ghost);
        write(f, &p);
        assert_eq!(c.step().await["phase"], "working");
        let first = c.assignment().await;
        assert!(first.is_string());
        p["comments"]["nodes"][1]["createdAt"] = json!("2099-01-01T00:00:00Z");
        write(f, &p);
        let inspect = c.step().await;
        assert_eq!(inspect["phase"], "inspect");
        assert_eq!(inspect["detail"], p["comments"]["nodes"][1]["url"]);
        p["comments"]["nodes"][0]["body"] = json!("A revised request");
        write(f, &p);
        assert!(c.assignment().await.is_null());
        assert_eq!(c.step().await["phase"], "inspect");
        fs::write(f.bin.join("viewer"), "").unwrap();
        assert_eq!(c.step().await["phase"], "unavailable");
        fs::remove_file(f.bin.join("viewer")).unwrap();
        assert_eq!(c.posts().len(), 1);
    })
}

#[test]
fn delegated_review_refused_first_send_does_not_leave_a_waiting_watch() {
    run(async {
        let mut c = ready().await;
        fs::write(c.f.bin.join("follow"), "").unwrap();
        c.slack = messenger(&c.f);
        let mut r = c.preview("channel");
        let p = c.call(r.clone()).await;
        r["preview"] = p["preview"].clone();
        r["operation"] = json!("review-failed");
        r["action"] = json!("confirm");
        c.mode("refused");
        assert_eq!(c.call(r.clone()).await["state"], "refused");
        assert_eq!(c.call(r).await["state"], "refused");
        let row = &c.call(json!({"action":"detail"})).await["history"][0];
        assert_eq!(row["state"], "refused");
        assert!(row["watch"].is_null());
        assert_eq!(c.posts().len(), 1);
    })
}

#[test]
fn delegated_review_revisited_source_set_keeps_the_open_owner_choice() {
    run(async {
        let mut c = ready().await;
        c.enable().await;
        c.feedback();
        let f = &c.f;
        assert_eq!(c.step().await["phase"], "working");
        let first = c.assignment().await;
        let asks = create_asks(AsksOptions::new(
            f.storage.clone(),
            FleetSpec {
                timezone: "UTC".into(),
                agents: vec![],
                projects: f.deps(LinearMode::Live).projects.into(),
            },
        ));
        let q=asks.question("s2",Some(&json!({"text":"Change the default?","options":[{"key":"no","label":"Keep current scope"}]}))).unwrap()["id"].clone();
        let mut p = read(f);
        let original = p["reviewThreads"]["nodes"][0]["comments"]["nodes"].clone();
        for entry in p["reviewThreads"]["nodes"][0]["comments"]["nodes"]
            .as_array_mut()
            .unwrap()
        {
            entry["body"] = json!("Recheck the export");
        }
        write(f, &p);
        assert!(c.assignment().await.is_null());
        assert_eq!(c.step().await["phase"], "changed");
        assert_eq!(c.step().await["phase"], "working");
        assert_eq!(c.step().await["phase"], "decision");
        asks.answer_question(Some(&json!({"id":q,"key":"no"})))
            .unwrap();
        p["reviewThreads"]["nodes"][0]["comments"]["nodes"] = original;
        write(f, &p);
        assert_eq!(c.step().await["phase"], "changed");
        assert_eq!(c.step().await["phase"], "working");
        let next = c.assignment().await;
        assert!(next.is_string());
        assert_ne!(first, next);
        let report = json!({"assignment":next,"head":p["headRefOid"],"items":[{"id":"IC_1","technical":true,"reply":"Export corrigé"},{"id":"C2","technical":false,"decision":q,"reply":"Périmètre conservé"}]});
        asks.answer("s2", Some(&json!({"id":next,"answer":report.to_string()})))
            .unwrap();
        use fleet::storage::db::{NewWake, WakeRuleName};
        let worker = c.env.panes.starts.borrow()[1].thread.clone().unwrap();
        let key = format!("{worker}:question-answered:{}", q.as_str().unwrap());
        f.storage
            .record_wakes(
                &worker,
                &[NewWake {
                    head: None,
                    key: key.clone(),
                    rule: WakeRuleName::QuestionAnswered,
                    event: "previous answer".into(),
                    cause: None,
                    question_id: Some(q.as_str().unwrap().into()),
                    session_id: None,
                }],
            )
            .unwrap();
        c.env.threads.sweep().await.unwrap();
        assert!(f.storage.wake(&key).unwrap().is_none());
        assert_eq!(c.step().await["phase"], "checks");
        assert_eq!(c.posts().len(), 1);
    })
}

#[test]
fn delegated_review_holds_sleeping_work_on_identity_loss_and_drops_a_revoked_wake() {
    run(async {
        use fleet::storage::db::SessionOutcome;
        let mut c = ready().await;
        c.enable().await;
        c.feedback();
        let e = &c.env;
        let id = e.panes.starts.borrow()[1].thread.clone().unwrap();
        e.end_session("s2", SessionOutcome::Gone);
        e.storage
            .set_thread_state(
                &id,
                ThreadState::Sleeping,
                &ThreadFields {
                    session_id: None,
                    error: None,
                },
            )
            .unwrap();
        assert_eq!(c.step().await["phase"], "working");
        let ask = e.storage.thread_asks("2026").unwrap().pop().unwrap();
        fs::write(c.f.bin.join("viewer"), "").unwrap();
        assert_eq!(c.step().await["phase"], "unavailable");
        e.threads.sweep().await.unwrap();
        assert_eq!(e.storage.thread_asks("2026").unwrap().len(), 1);
        fs::remove_file(c.f.bin.join("viewer")).unwrap();
        assert_eq!(c.step().await["phase"], "working");
        mission_action(&c.f, &c.l, "pause", "wait", None).await;
        e.threads.sweep().await.unwrap();
        assert_eq!(e.storage.thread_asks("2026").unwrap().len(), 1);
        mission_action(&c.f, &c.l, "resume", "go-again", None).await;
        e.panes.start_with.set("paused");
        e.threads.sweep().await.unwrap();
        let wakes = || {
            e.storage
                .pending_wakes(&id)
                .unwrap()
                .iter()
                .filter(|w| w.key.contains(&ask.id))
                .count()
        };
        assert_eq!(wakes(), 1);
        let starts = e.panes.starts.borrow().len();
        c.revoke().await;
        e.threads.sweep().await.unwrap();
        assert_eq!(wakes(), 0);
        assert!(
            e.panes.starts.borrow()[starts..]
                .iter()
                .all(|s| s.thread.as_ref() != Some(&id))
        );
        assert_eq!(c.posts().len(), 1);
    })
}

#[test]
fn delegated_review_replaces_a_worker_under_its_live_coordinator_and_renews_a_choice() {
    replacement(Replacement::Overlap)
}

#[test]
fn delegated_review_replaces_a_worker_after_the_original_feedback_disappears() {
    replacement(Replacement::Disjoint)
}

#[test]
fn delegated_review_owner_retires_an_obsolete_choice_before_reassigning() {
    replacement(Replacement::Retire)
}

#[test]
fn delegated_review_revocation_invalidates_an_unconfirmed_retirement() {
    replacement(Replacement::Revoked)
}

#[test]
fn delegated_review_owner_recovers_an_already_assigned_batch() {
    replacement(Replacement::InFlight)
}

#[test]
fn delegated_review_legacy_owner_answer_requires_renewed_proofs() {
    replacement(Replacement::Answer)
}

#[derive(Clone, Copy, PartialEq)]
enum Replacement {
    Overlap,
    Disjoint,
    Retire,
    Revoked,
    InFlight,
    Answer,
}

async fn rejected_retirements(
    c: &Case,
    raw: &rusqlite::Connection,
    retire: &Value,
    earlier: &Value,
) {
    let f = &c.f;
    assert_eq!(
        c.api
            .review(None, Some(c.payload(retire.clone())))
            .await
            .unwrap()["state"],
        "changed"
    );
    f.storage.set_paused(true).unwrap();
    assert_eq!(c.call(retire.clone()).await["state"], "changed");
    f.storage.set_paused(false).unwrap();
    let old: String = raw
        .query_row(
            "SELECT proposal FROM review_requests WHERE operation='send'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    for field in ["viewer", "project", "branch", "grant"] {
        raw.execute(
            "UPDATE review_requests SET proposal=json_set(proposal,?1,'other') WHERE operation='send'",
            [format!("$.delegation.{field}")],
        ).unwrap();
        assert_eq!(c.call(retire.clone()).await["state"], "changed", "{field}");
        raw.execute(
            "UPDATE review_requests SET proposal=?1 WHERE operation='send'",
            [&old],
        )
        .unwrap();
    }
    let original: Option<String> = raw
        .query_row(
            "SELECT escalation FROM questions WHERE id=?",
            [earlier["question"].as_str().unwrap()],
            |r| r.get(0),
        )
        .unwrap();
    let rephrase = |text: Option<&str>| {
        raw.execute(
            "UPDATE questions SET escalation=?1 WHERE id=?2",
            rusqlite::params![text, earlier["question"].as_str().unwrap()],
        )
        .unwrap();
    };
    rephrase(None);
    let initial = c.call(json!({"action":"detail"})).await;
    rephrase(Some("Change the default?"));
    let same = c.call(json!({"action":"detail"})).await;
    assert_ne!(
        same["history"][0]["earlierChoice"]["preview"],
        initial["history"][0]["earlierChoice"]["preview"]
    );
    rephrase(Some("Keep the previous default?"));
    let revised = c.call(json!({"action":"detail"})).await;
    let text = revised["history"][0]["earlierChoice"]["text"]
        .as_str()
        .unwrap();
    assert!(text.contains("Change the default?") && text.contains("Keep the previous default?"));
    assert_eq!(c.call(retire.clone()).await["state"], "changed");
    rephrase(original.as_deref());
    for (delay, undo) in [
        (
            "UPDATE review_requests SET number=9 WHERE operation='send'",
            "UPDATE review_requests SET number=7 WHERE operation='send'",
        ),
        (
            "UPDATE questions SET chain='other' WHERE text='Change the default?'",
            "UPDATE questions SET chain=from_thread WHERE text='Change the default?'",
        ),
        (
            "UPDATE review_tracking SET stopped=NULL WHERE request='send'",
            "UPDATE review_tracking SET stopped='withdrawn' WHERE request='send'",
        ),
        (
            "UPDATE mission_threads SET role='verification' WHERE thread=(SELECT from_thread FROM questions WHERE text='Change the default?')",
            "UPDATE mission_threads SET role='implementation' WHERE role='verification' AND thread=(SELECT from_thread FROM questions WHERE text='Change the default?')",
        ),
        (
            "UPDATE questions SET opened=opened+1 WHERE text='Change the default?'",
            "UPDATE questions SET opened=opened-1 WHERE text='Change the default?'",
        ),
        (
            "UPDATE mission_threads SET grant_id='other' WHERE thread=(SELECT from_thread FROM questions WHERE text='Change the default?')",
            "UPDATE mission_threads SET grant_id=(SELECT json_extract(proposal,'$.delegation.grant') FROM review_requests WHERE operation='send2') WHERE grant_id='other'",
        ),
        (
            "INSERT INTO mission_prs SELECT 'other',thread,url,number,state FROM mission_prs LIMIT 1",
            "DELETE FROM mission_prs WHERE issue='other'",
        ),
        (
            "UPDATE threads SET state='working' WHERE state='failed'",
            "UPDATE threads SET state='failed' WHERE id=(SELECT from_thread FROM questions WHERE text='Change the default?')",
        ),
        (
            "INSERT INTO decision_groups VALUES('g','owner','r','d','root',NULL,'{}',1); INSERT INTO decision_members SELECT 'g',id,from_thread FROM questions WHERE text='Change the default?'",
            "DELETE FROM decision_members WHERE decision='g'; DELETE FROM decision_groups WHERE id='g'",
        ),
    ] {
        raw.execute_batch(delay).unwrap();
        assert_eq!(c.call(retire.clone()).await["state"], "changed", "{delay}");
        raw.execute_batch(undo).unwrap();
    }
    raw.execute_batch(
        "CREATE TRIGGER reject_receipt BEFORE INSERT ON review_actions
        WHEN NEW.kind='retired' BEGIN SELECT RAISE(ABORT,'no receipt'); END;",
    )
    .unwrap();
    assert!(
        c.api
            .review(Some(c.slack.clone()), Some(c.payload(retire.clone())))
            .await
            .is_err()
    );
    raw.execute_batch("DROP TRIGGER reject_receipt").unwrap();
    assert_eq!(
        c.call(json!({"action":"detail"})).await["history"][0]["earlierChoice"],
        *earlier
    );
}

fn replacement(mode: Replacement) {
    let overlap = mode == Replacement::Overlap;
    let fresh = !matches!(mode, Replacement::Overlap | Replacement::Disjoint);
    let issued = matches!(mode, Replacement::InFlight | Replacement::Answer);
    run(async move {
        let mut c = ready().await;
        c.enable().await;
        let e = &c.env;
        let f = &c.f;
        let ids: Vec<_> = e
            .panes
            .starts
            .borrow()
            .iter()
            .map(|p| p.thread.clone().unwrap())
            .collect();
        let worker = e.thread(&ids[1]);
        let repo = worker.repo.as_deref().unwrap();
        let branch = worker.branch.as_deref().unwrap();
        mission_support::git(
            repo,
            &["push", "origin", &format!("HEAD:refs/heads/{branch}")],
        );
        let head = mission_support::git(repo, &["rev-parse", "HEAD"]);
        let asks = create_asks(AsksOptions::new(
            f.storage.clone(),
            FleetSpec {
                timezone: "UTC".into(),
                agents: vec![],
                projects: f.deps(LinearMode::Live).projects.into(),
            },
        ));
        let separate = asks
            .question(
                "s2",
                Some(&json!({"text":"Which format?","options":[{"key":"list","label":"A list"}]})),
            )
            .unwrap()["id"]
            .clone();
        c.feedback();
        let mut pr = read(f);
        if !fresh {
            pr["headRefOid"] = json!(head);
            pr["commits"]["nodes"][0]["commit"]["oid"] = json!(head);
            write(f, &pr);
        }
        assert_eq!(c.step().await["phase"], "working");
        let before = c.assignment().await;
        let done = asks
            .question(
                "s2",
                Some(
                    &json!({"text":"Which group?","options":[{"key":"all","label":"All groups"}]}),
                ),
            )
            .unwrap()["id"]
            .clone();
        asks.answer_question(Some(&json!({"id":done,"key":"all"})))
            .unwrap();
        let q = asks.question("s2",Some(&json!({"text":"Change the default?","options":[{"key":"no","label":"Keep current scope"}]}))).unwrap()["id"].clone();
        e.end_session("s2", fleet::storage::db::SessionOutcome::Gone);
        e.storage
            .set_thread_state(
                &ids[1],
                ThreadState::Failed,
                &ThreadFields {
                    session_id: None,
                    error: Some("fixture".into()),
                },
            )
            .unwrap();
        if Path::new(&worker.dir).exists() {
            mission_support::git(repo, &["worktree", "remove", &worker.dir]);
        }
        let raw = rusqlite::Connection::open(format!("{}/fleet.sqlite", c.env.dir)).unwrap();
        if fresh {
            c.revoke().await;
            let v2 = detail(f, &c.api).await;
            let mut req = c.preview("channel");
            req["seen"] = v2["seen"].clone();
            let viewed = c.call(req.clone()).await;
            assert_eq!(viewed["state"], "prepared", "{viewed}");
            req["action"] = json!("confirm");
            req["operation"] = json!("send2");
            req["preview"] = viewed["preview"].clone();
            assert_eq!(c.call(req).await["state"], "delivered");
            if issued {
                // Recreate L7 ordering. The old decision surfaces only once
                // the new assignment has already reached its worker.
                raw.execute("UPDATE threads SET state='resolved' WHERE id=?", [&ids[1]])
                    .unwrap();
            }
            pr["headRefOid"] = json!(head);
            pr["commits"]["nodes"][0]["commit"]["oid"] = json!(head);
            write(f, &pr);
        }
        if !overlap {
            pr["reviewThreads"]["nodes"][0]["isResolved"] = json!(true);
            pr["comments"]["nodes"][0]["id"] = json!("C3");
            pr["comments"]["nodes"][0]["body"] = json!("Correct the date");
            write(f, &pr);
            if !fresh {
                assert_eq!(c.step().await["phase"], "changed");
            }
            if matches!(mode, Replacement::Retire | Replacement::Revoked) {
                assert_eq!(c.step().await["phase"], "decision");
                let row = c.call(json!({"action":"detail"})).await;
                let earlier = &row["history"][0]["earlierChoice"];
                assert_eq!(earlier["question"], q, "{row}");
                assert_eq!(earlier["request"], "send");
                assert_eq!(earlier["text"], "Change the default?");
                assert!(c.call(json!({"action":"detail","before":999})).await["history"][0]["earlierChoice"].is_null());
                let retire =
                    json!({"action":"retire","target":"send2","preview":earlier["preview"]});
                if mode == Replacement::Revoked {
                    c.call(json!({"action":"revoke","target":"send2","operation":"stop2"}))
                        .await;
                    assert_eq!(c.call(retire).await["state"], "changed");
                    assert!(
                        c.call(json!({"action":"detail"})).await["history"][0]["earlierChoice"]
                            .is_null()
                    );
                    assert!(
                        f.storage
                            .question(q.as_str().unwrap())
                            .unwrap()
                            .unwrap()
                            .status
                            == fleet::storage::db::QuestionStatus::Open
                    );
                    return;
                }
                rejected_retirements(&c, &raw, &retire, earlier).await;
                c.slack.stop().await;
                fs::remove_file(f.bin.join("follow")).unwrap();
                let db = Rc::new(open_storage(format!("{}/fleet.sqlite", e.dir)).unwrap());
                let off = messenger_with_storage(f, db.clone());
                let fresh = service_with_storage(f, e, db);
                fresh.follow_reviews(&off).await.unwrap();
                let query = c.payload(json!({"action":"detail"}));
                let history = fresh.review(Some(off.clone()), Some(query)).await.unwrap();
                let row = &history["history"][0];
                assert_eq!(row["watch"]["phase"], "disabled");
                assert!(row["earlierChoice"].is_null());
                let cmd = c.payload(retire.clone());
                assert_eq!(
                    fresh.review(Some(off.clone()), Some(cmd)).await.unwrap()["state"],
                    "changed"
                );
                off.stop().await;
                fs::write(f.bin.join("follow"), "").unwrap();
                c.slack = messenger(f);
                assert_eq!(c.step().await["phase"], "decision");
                assert_eq!(c.posts().len(), 2);
                assert_eq!(e.panes.starts.borrow().len(), ids.len());
                assert_eq!(c.call(retire.clone()).await["state"], "retired");
                fs::remove_file(f.bin.join("follow")).unwrap();
                let reopened = Rc::new(open_storage(format!("{}/fleet.sqlite", e.dir)).unwrap());
                let off = messenger_with_storage(f, reopened.clone());
                let cold = service_with_storage(f, e, reopened);
                assert_eq!(
                    cold.review(Some(off.clone()), Some(c.payload(retire.clone())))
                        .await
                        .unwrap()["state"],
                    "retired"
                );
                off.stop().await;
                fs::write(f.bin.join("follow"), "").unwrap();
                f.storage.set_paused(true).unwrap();
                assert_eq!(c.call(retire.clone()).await["state"], "retired");
                f.storage.set_paused(false).unwrap();
                assert_eq!(
                    c.call(json!({"action":"retire","target":"send","preview":earlier["preview"]}))
                        .await["state"],
                    "changed"
                );
                let detail = c.call(json!({"action":"detail"})).await;
                let row = &detail["history"][0];
                assert_eq!(row["watch"]["phase"], "decision");
                assert!(row["earlierChoice"].is_null());
                let log = row["activity"].as_array().unwrap();
                assert_eq!(log.len(), 1);
                assert_eq!(log[0]["head"], row["watch"]["head"]);
                assert_eq!(log[0]["head"], head);
                assert_ne!(log[0]["head"], detail["history"][1]["watch"]["head"]);
                assert_eq!(log[0]["kind"], "retired");
                assert_eq!(log[0]["reference"], q);
                assert!(!log[0].to_string().contains("Change the default?"));
                assert_eq!(e.panes.starts.borrow().len(), ids.len());
            }
        }
        let status = c.step().await;
        assert_eq!(
            status["phase"],
            "starting",
            "{status} branch={branch} coordinator={}",
            e.thread(&ids[0]).slug
        );
        assert_eq!(c.step().await["phase"], "working");
        let replacement = e
            .panes
            .starts
            .borrow()
            .last()
            .unwrap()
            .thread
            .clone()
            .unwrap();
        let session = e.thread(&replacement).session_id.unwrap();
        let assignment =
            cli(&c.api, &session, request("detail"), false).await["assignment"].clone();
        assert_ne!(before, assignment);
        assert!(assignment.is_string());
        let ask = e
            .storage
            .ask(assignment.as_str().unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(ask.request.contains("All groups"), overlap);
        assert_eq!(ask.request.contains("Change the default?"), overlap);
        if issued {
            raw.execute("UPDATE threads SET state='failed' WHERE id=?", [&ids[1]])
                .unwrap();
        } else {
            assert_eq!(
                e.storage
                    .question(q.as_str().unwrap())
                    .unwrap()
                    .unwrap()
                    .status,
                fleet::storage::db::QuestionStatus::Withdrawn
            );
        }
        // The separate, pre-assignment mission question still holds this round.
        assert_eq!(c.step().await["phase"], "decision");
        assert!(
            f.storage
                .withdraw_question(separate.as_str().unwrap())
                .unwrap()
        );
        if issued {
            let report = json!({"assignment":assignment,"head":head,"items":[{"id":"C3","technical":true,"reply":"Date corrigée"}]});
            assert!(
                asks.answer(
                    &session,
                    Some(&json!({"id":assignment,"answer":report.to_string()}))
                )
                .is_err()
            );
            let mark = || {
                raw.query_row("SELECT watermark FROM review_batches WHERE request='send2' AND finished IS NULL",[],|r|r.get::<_,i64>(0)).unwrap()
            };
            let before_mark = mark();
            let mut record = action(&detail(f, &c.api).await, "record", "new-proof");
            record["check"] = json!({"title":"Date","scenario":"date","steps":"Exporter","kind":"manual","result":"passed","after":"Date visible"});
            assert_eq!(owner_call(f, &c.api, record).await["state"], "recorded");
            if mode == Replacement::Answer {
                asks.answer_question(Some(&json!({"id":q,"key":"no"})))
                    .unwrap();
                assert!(mark() > before_mark);
            } else {
                let v = c.call(json!({"action":"detail"})).await;
                let op = &v["history"][0]["earlierChoice"]["preview"];
                assert!(op.is_string(), "{v}");
                let assigned = &v["history"][0]["activity"][0]["operation"];
                assert_eq!(
                    c.call(json!({"action":"retire","target":"send2","preview":assigned}))
                        .await["state"],
                    "changed"
                );
                let request = json!({"action":"retire","target":"send2","preview":op});
                let proof = detail(f, &c.api).await;
                assert_eq!(c.call(request.clone()).await["state"], "retired");
                assert_eq!(mark(), before_mark);
                assert_eq!(detail(f, &c.api).await["current"], proof["current"]);
                assert_eq!(
                    c.call(json!({"action":"detail"})).await["history"][0]["watch"]["phase"],
                    "scheduled"
                );
                assert!(
                    e.storage
                        .question(q.as_str().unwrap())
                        .unwrap()
                        .unwrap()
                        .answer
                        .is_none()
                );
            }
        }
        assert_eq!(c.step().await["phase"], "working");
        if !overlap {
            let report = json!({"assignment":assignment,"head":head,"items":[{"id":"C3","technical":true,"reply":"Date corrigée"}]});
            asks.answer(
                &session,
                Some(&json!({"id":assignment,"answer":report.to_string()})),
            )
            .unwrap();
            assert_eq!(c.step().await["phase"], "checks");
            assert_eq!(c.posts().len(), if fresh { 2 } else { 1 });
            if mode == Replacement::InFlight {
                let key: String = raw.query_row(
                    "SELECT operation FROM review_actions WHERE request='send2' AND kind='retired'",
                    [], |row| row.get(0)
                ).unwrap();
                c.call(json!({"action":"revoke","target":"send2","operation":"stop2"}))
                    .await;
                assert_eq!(
                    c.call(json!({"action":"retire","target":"send2","preview":key}))
                        .await["state"],
                    "retired"
                );
            }
            return;
        }
        let q = asks.question(&session,Some(&json!({"text":"Change the default?","options":[{"key":"no","label":"Keep current scope"}]}))).unwrap()["id"].clone();
        assert_eq!(c.step().await["phase"], "decision");
        asks.answer_question(Some(&json!({"id":q,"key":"no"})))
            .unwrap();
        let pending = e.storage.undelivered_answers().unwrap();
        assert!(
            pending
                .iter()
                .any(|(target, question)| target == &replacement && q == question.id),
            "{pending:?}"
        );
        e.threads.sweep().await.unwrap();
        assert!(
            e.panes
                .prompts
                .borrow()
                .iter()
                .any(|p| p.id == session && p.text.contains("Keep current scope"))
        );
        assert_eq!(f.ticket("uuid").starts, 1);
        assert_eq!(c.posts().len(), 1);
    })
}

#[test]
fn delegated_review_disabled_at_confirm_rejects_rebinding_and_never_acts() {
    run(async {
        let mut c = ready().await;
        let req = c.confirm("channel", "send").await;
        fs::write(c.f.bin.join("follow"), "").unwrap();
        c.slack = messenger(&c.f);
        assert_eq!(c.call(req.clone()).await["state"], "changed");
        fs::remove_file(c.f.bin.join("follow")).unwrap();
        c.slack = messenger(&c.f);
        assert_eq!(c.call(req).await["state"], "delivered");
        fs::write(c.f.bin.join("follow"), "").unwrap();
        c.slack = messenger(&c.f);
        c.feedback();
        assert!(c.step().await.is_null());
        assert!(c.assignment().await.is_null());
        assert_eq!(c.posts().len(), 1);
    })
}

#[test]
fn delegated_review_manual_handling_applies_only_to_the_inspected_version() {
    run(async {
        let mut c = ready().await;
        c.enable().await;
        c.feedback();
        let mut p = read(&c.f);
        p["reviewThreads"]["nodes"] = json!([]);
        p["comments"]["nodes"][0]["authorAssociation"] = json!("NONE");
        write(&c.f, &p);
        assert_eq!(c.step().await["phase"], "inspect");
        let preview = json!({"action":"inspect","target":"send"});
        let first = c.call(preview.clone()).await;
        assert_eq!(first["state"], "inspection");
        assert_eq!(first["reference"], p["comments"]["nodes"][0]["url"]);
        let ack =
            |row: &Value| json!({"action":"inspect","target":"send","preview":row["preview"]});
        p["comments"]["nodes"][0]["body"] = json!("A different question");
        write(&c.f, &p);
        assert_eq!(c.call(ack(&first)).await["state"], "changed");
        let next = c.call(preview.clone()).await;
        assert_ne!(first["preview"], next["preview"]);
        p["comments"]["pageInfo"]["hasNextPage"] = json!(true);
        write(&c.f, &p);
        assert_eq!(c.call(ack(&next)).await["state"], "unavailable");
        p["comments"]["pageInfo"]["hasNextPage"] = json!(false);
        write(&c.f, &p);
        for _ in 0..2 {
            assert_eq!(c.call(ack(&next)).await["state"], "inspected");
        }
        let history = c.call(json!({"action":"detail"})).await;
        let watch = &history["history"][0]["watch"];
        assert_eq!(watch["phase"], "scheduled");
        assert!(watch["detail"].is_null());
        assert_eq!(
            history["history"][0]["activity"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|a| a["kind"] == "inspected")
                .count(),
            1
        );
        assert_eq!(c.step().await["phase"], "active");
        let id = p["comments"]["nodes"][0]["id"].take();
        p["comments"]["nodes"][0]["id"] = json!("i".repeat(181));
        write(&c.f, &p);
        let malformed = c.step().await;
        assert_eq!(malformed["phase"], "inspect");
        assert!(
            !malformed["detail"]
                .as_str()
                .unwrap()
                .starts_with("https://")
        );
        assert_eq!(c.call(preview.clone()).await["state"], "changed");
        p["comments"]["nodes"][0]["id"] = id;
        p["comments"]["nodes"][0]["body"] = json!("Edited after reading");
        write(&c.f, &p);
        assert_eq!(c.step().await["phase"], "inspect");
        assert!(c.assignment().await.is_null());
        let third = c.call(preview).await;
        c.revoke().await;
        assert_eq!(c.call(ack(&third)).await["state"], "changed");
        assert_eq!(c.posts().len(), 1);
    })
}

#[test]
fn delegated_review_never_assigns_a_partial_set_over_the_limit() {
    run(async {
        let mut c = ready().await;
        c.enable().await;
        c.feedback();
        let mut p = read(&c.f);
        let mut nodes = Vec::new();
        for n in 0..24 {
            let mut item = p["comments"]["nodes"][0].clone();
            item["id"] = json!(format!("item{n}"));
            nodes.push(item);
        }
        p["comments"]["nodes"] = json!(nodes);
        write(&c.f, &p);
        let v = c.step().await;
        assert_eq!(v["phase"], "inspect");
        assert!(v["detail"].as_str().unwrap().contains("24"));
        assert!(c.assignment().await.is_null());
        assert_eq!(c.posts().len(), 1);
    })
}

#[test]
fn delegated_review_approval_without_feedback_records_one_observation_per_revision() {
    run(async {
        let mut c = ready().await;
        c.enable().await;
        c.feedback();
        let mut p = read(&c.f);
        p["comments"]["nodes"] = json!([]);
        p["reviewThreads"]["nodes"] = json!([]);
        p["reviewDecision"] = json!("APPROVED");
        approve_with_text(&mut p);
        write(&c.f, &p);
        for _ in 0..2 {
            assert_eq!(c.step().await["phase"], "approved");
        }
        let history = c.call(json!({"action":"detail"})).await;
        let activity = history["history"][0]["activity"].as_array().unwrap();
        assert_eq!(activity.len(), 1);
        assert_eq!(activity[0]["kind"], "approved");
        assert_eq!(activity[0]["head"], p["headRefOid"]);
        c.push("b", "SUCCESS");
        assert_eq!(c.step().await["phase"], "active");
        let mut p = read(&c.f);
        p["latestOpinionatedReviews"]["nodes"][0]["commit"]["oid"] = p["headRefOid"].clone();
        write(&c.f, &p);
        for _ in 0..2 {
            assert_eq!(c.step().await["phase"], "approved");
        }
        let history = c.call(json!({"action":"detail"})).await;
        let activity = history["history"][0]["activity"].as_array().unwrap();
        assert_eq!(activity.len(), 2);
        assert_eq!(activity[0]["kind"], "approved");
        assert_eq!(activity[0]["head"], p["headRefOid"]);
        assert_ne!(activity[0]["head"], activity[1]["head"]);
        assert!(c.assignment().await.is_null());
        assert_eq!(c.posts().len(), 1);
    })
}

#[test]
fn delegated_review_late_reply_after_manual_confirmation() {
    run(async {
        let mut c = ready().await;
        c.enable().await;
        c.feedback();
        let mut p = read(&c.f);
        p["comments"]["nodes"][0]["authorAssociation"] = json!("NONE");
        write(&c.f, &p);
        let first = c.call(json!({"action":"inspect","target":"send"})).await;
        assert_eq!(first["state"], "inspection");
        let dir = &c.f.bin;
        fs::write(dir.join("barrier1"), "").unwrap();
        let ack = async {
            for _ in 0..600 {
                if dir.join("readwait").exists() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            assert!(dir.join("readwait").exists());
            let checked = c
                .call(json!({"action":"inspect","target":"send","preview":first["preview"]}))
                .await;
            assert_eq!(checked["state"], "inspected");
            fs::write(dir.join("release"), "").unwrap();
        };
        let (after, ()) = tokio::join!(c.step(), ack);
        assert!(after["detail"].is_null(), "{after}");
        assert_eq!(after["phase"], "changed", "{after}");
        assert_eq!(c.posts().len(), 1);
    })
}

#[test]
fn requested_colleague_pull_is_still_refused_on_review_requests_tracking_and_retirement() {
    run(async {
        // 1) Before any active review request: review preview/confirm on a colleague's requested PR refuses via remote().
        let c0 = ready().await;
        let mut pr = read(&c0.f);
        pr["author"] = json!({"login": "colleague"});
        pr["reviewRequests"] = json!({
            "pageInfo": { "hasNextPage": false },
            "nodes": [{ "requestedReviewer": { "__typename": "User", "login": "owner" } }]
        });
        write(&c0.f, &pr);
        assert_eq!(c0.call(c0.preview("channel")).await["state"], "unavailable");
        assert_eq!(c0.posts().len(), 0);

        // 2) On an existing tracked review whose PR author is now a colleague with a direct review request:
        // inspect, follow_reviews (observe_pull -> read_pull -> viewer_pull), and retire refuse with no writes.
        let mut c = ready().await;
        c.enable().await;
        c.feedback();
        let mut pr = read(&c.f);
        pr["author"] = json!({"login": "colleague"});
        pr["reviewRequests"] = json!({
            "pageInfo": { "hasNextPage": false },
            "nodes": [{ "requestedReviewer": { "__typename": "User", "login": "owner" } }]
        });
        write(&c.f, &pr);

        let posts_before = c.posts().len();
        assert_eq!(
            c.call(json!({"action":"inspect","target":"send"})).await["state"],
            "unavailable"
        );
        assert_eq!(
            c.call(json!({"action":"retire","target":"send","preview":"any"}))
                .await["state"],
            "changed"
        );
        c.api.follow_reviews(&c.slack).await.unwrap();
        assert_eq!(c.posts().len(), posts_before);
        assert_eq!(calls(&c.f, "issues/7/comments"), 0);
        assert!(c.assignment().await.is_null());
    })
}
