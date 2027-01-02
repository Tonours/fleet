//! The managed mission harness launches real threads with simulated panes.
//! Only the GitHub process and caller identity are substituted here.
use super::*;
use fleet::config::schema::FleetSpec;
use fleet::daemon::asks::{AsksOptions, create_asks};
use fleet::daemon::proofs::Proofs;
use fleet::daemon::socket::{Access, Methods, SocketServerOptions, create_socket_server};
use fleet::peer::caller::Caller;

const CAPTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../app/desktop/tests/results"
);
fn service(f: &Fake, e: &Env) -> Rc<Proofs> {
    service_with_storage(f, e, e.storage.clone())
}
fn service_with_storage(f: &Fake, e: &Env, storage: Rc<Storage>) -> Rc<Proofs> {
    let asks = create_asks(AsksOptions::new(
        storage.clone(),
        FleetSpec {
            timezone: "UTC".into(),
            agents: vec![],
            projects: vec![].into(),
        },
    ));
    Rc::new(Proofs::new(
        storage,
        e.threads.clone(),
        asks,
        Some(f.bin.join("gh").to_string_lossy().into()),
        vec![],
    ))
}
fn data() -> Value {
    serde_json::from_slice(&fs::read(format!("{CAPTURES}/captures.json")).unwrap()).unwrap()
}
fn read(f: &Fake) -> Value {
    serde_json::from_slice(&fs::read(f.bin.join("pull")).unwrap()).unwrap()
}
fn write(f: &Fake, p: &Value) {
    fs::write(f.bin.join("pull"), p.to_string()).unwrap()
}
fn calls(f: &Fake, path: &str) -> usize {
    fs::read_to_string(f.bin.join("calls"))
        .unwrap()
        .lines()
        .filter(|l| l.ends_with(path))
        .count()
}

async fn setup() -> (Fake, Rc<Linear>, Env, Rc<Proofs>) {
    let (f, l, e, params) = managed(false, None).await;
    let worker = e
        .threads
        .start(&as_session("s1"), Some(&params))
        .await
        .unwrap();
    assert!(e.thread(&worker.thread).task.contains("fleet proof --json"));
    let mut verify = params.clone();
    verify["branch"] = json!("test/eng-1-verify");
    verify["slug"] = json!("checks");
    let other = e
        .threads
        .start(&as_session("s1"), Some(&verify))
        .await
        .unwrap();
    assert!(e.thread(&other.thread).task.contains("fleet proof --json"));
    let captures = data();
    write(
        &f,
        &json!({
            "id":"pr-7","number":7,"url":"https://github.com/Acme/App/pull/7","state":"OPEN",
            "author":{"login":"owner"},"isCrossRepository":false,"reviewDecision":null,
            "isDraft":false,"statusCheckRollup":[],"reviews":[],
            "headRepository":{"nameWithOwner":"Acme/App"},"headRefName":params["branch"],
            "headRefOid":captures[1]["head"],"baseRefOid":captures[0]["head"],
            "body":"Human intro\r\n"
        }),
    );
    f.stub("gh", proof_gh::answer);
    let api = service(&f, &e);
    (f, l, e, api)
}

fn request(action: &str) -> Value {
    json!({"action":action,"repo":"Acme/App","number":7})
}
async fn owner_call(f: &Fake, api: &Rc<Proofs>, mut req: Value) -> Value {
    req["epoch"] = json!(f.storage.journal_epoch().unwrap());
    let method = if req["action"] == "file" {
        "desktop-proof-file"
    } else {
        "desktop-proof"
    };
    api.call(method, None, Some(req)).await.unwrap()
}
async fn detail(f: &Fake, api: &Rc<Proofs>) -> Value {
    let v = owner_call(f, api, request("detail")).await;
    assert_eq!(v["state"], "ok", "{v}");
    v
}
fn action(v: &Value, name: &str, key: &str) -> Value {
    let mut req = request(name);
    req["operation"] = json!(key);
    for field in ["head", "seen", "epoch"] {
        if !v[field].is_null() {
            req[field] = v[field].clone()
        }
    }
    req
}

// Exercise the shipping command parser and PNG reader. The isolated socket
// assigns the harness session in place of the macOS caller scan.
async fn cli(api: &Rc<Proofs>, session: &str, q: Value, pair: bool) -> Value {
    let dir = temp_dir();
    let socket = dir.path().join("fleet.sock");
    let mut methods = Methods::new();
    api.register(&mut methods);
    assert_eq!(methods["proof-report"].access, Access::Session);
    let simulated = session.to_owned();
    let server = create_socket_server(
        methods,
        SocketServerOptions::new(
            Rc::new(move |_| {
                Ok(Caller::Session {
                    session_id: simulated.clone(),
                })
            }),
            Rc::new(|err| panic!("{err}")),
        ),
    );
    server.listen(&socket).unwrap();
    let id = session.to_string();
    let cli = tokio::task::spawn_blocking(move || {
        struct Capture(String);
        impl fleet::cli::run::Output for Capture {
            fn stdout(&mut self, s: &str) {
                self.0.push_str(s)
            }
            fn stderr(&mut self, s: &str) {
                panic!("proof CLI: {s}")
            }
        }
        let mut args = vec!["proof".to_string(), "--json".into(), q.to_string()];
        if pair {
            for side in ["before", "after"] {
                args.extend([format!("--{side}"), format!("{CAPTURES}/{side}.png")]);
            }
        }
        let mut output = Capture(String::new());
        let code = fleet::cli::run::run(
            &args,
            &|key| match key {
                "FLEET_SOCKET" => Some(socket.display().to_string()),
                "FLEET_SESSION_ID" => Some(id.clone()),
                _ => None,
            },
            &mut output,
        );
        assert_eq!(code, 0);
        serde_json::from_str::<Value>(&output.0).unwrap()
    });
    let result = cli.await.unwrap();
    server.stop().await;
    result
}
async fn report_ui(api: &Rc<Proofs>, key: &str) -> Value {
    let v = cli(api, "s3", request("detail"), false).await;
    assert_eq!(v["state"], "ok", "{v}");
    let mut q = action(&v, "record", key);
    q["check"] = json!({"scenario":"contacts","title":"Export des contacts","base":data()[0]["head"],"kind":"ui","result":"passed",
        "steps":"Ouvrir Contacts","data":"Lina Morel sans permission","before":"Action absente","after":"Exporter désactivé"});
    cli(api, "s3", q, true).await
}

#[test]
fn managed_checks_start_before_the_poll_and_keep_the_actual_head_and_provenance() {
    run(async {
        let (f, _l, e, api) = setup().await;
        assert_eq!(
            owner_call(&f, &api, request("detail")).await["state"],
            "unlinked"
        );
        assert!(
            api.call("proof-report", Some("s1"), Some(request("detail")))
                .await
                .is_err()
        );
        assert_eq!(report_ui(&api, "ui").await["state"], "recorded");
        let v = detail(&f, &api).await;
        assert!(!v.to_string().contains("iVBOR"));
        let p = &v["current"][0];
        assert_eq!(p["role"], "verification");
        let mut file = request("file");
        file["proof"] = p["id"].clone();
        file["side"] = json!("before");
        file["offset"] = json!(0);
        file["digest"] = data()[0]["digest"].clone();
        let image = owner_call(&f, &api, file.clone()).await;
        assert_eq!(image["bytes"], data()[0]["bytes"]);
        assert_eq!(owner_call(&f, &api, file.clone()).await, image);
        let db = rusqlite::Connection::open(format!("{}/fleet.sqlite", e.dir)).unwrap();
        let id = p["id"].as_i64().unwrap();
        let original: Vec<u8> = db
            .query_row(
                "SELECT png FROM proof_files WHERE proof=? AND side='before'",
                [id],
                |row| row.get(0),
            )
            .unwrap();
        db.execute(
            "UPDATE proof_files SET png=x'00' WHERE proof=? AND side='before'",
            [id],
        )
        .unwrap();
        assert_eq!(owner_call(&f, &api, file.clone()).await["state"], "corrupt");
        db.execute(
            "UPDATE proof_files SET png=? WHERE proof=? AND side='before'",
            rusqlite::params![original, id],
        )
        .unwrap();
        assert_eq!(owner_call(&f, &api, file.clone()).await, image);
        file["digest"] = data()[1]["digest"].clone();
        assert_eq!(owner_call(&f, &api, file).await["state"], "absent");
        let v = cli(&api, "s2", request("detail"), false).await;
        let mut q = action(&v, "record", "api");
        q["check"] = json!({"scenario":"permissions","title":"API","kind":"api","result":"passed","steps":"Lire la permission",
              "input":data()[1]["input"].to_string(),"output":data()[1]["output"].to_string()});
        assert_eq!(cli(&api, "s2", q.clone(), false).await["state"], "recorded");
        let latest = cli(&api, "s2", request("detail"), false).await;
        let mut blocked = action(&latest, "record", "offline");
        blocked["check"] = json!({"scenario":"offline","title":"Sans réseau","kind":"ui","result":"blocked","reason":"Navigateur indisponible","steps":"Couper le réseau"});
        cli(&api, "s2", blocked, false).await;
        let v = detail(&f, &api).await;
        assert_eq!(v["current"].as_array().unwrap().len(), 3);
        let mut manual = action(&v, "record", "owned");
        manual["check"] = json!({"scenario":"offline","kind":"manual","result":"failed","title":"Sans réseau","steps":"Couper le réseau","after":"La page a disparu"});
        assert_eq!(owner_call(&f, &api, manual).await["state"], "recorded");
        let v = detail(&f, &api).await;
        assert_eq!(v["current"][1]["role"], "owner");
        assert_eq!(v["history"][0]["role"], "implementation");
        let mut pr = read(&f);
        pr["baseRefOid"] = json!("a".repeat(40));
        write(&f, &pr);
        assert_eq!(detail(&f, &api).await["seen"], v["seen"]);
        let v_a = v["current"].clone();
        pr["headRefOid"] = json!("b".repeat(40));
        write(&f, &pr);
        let v = detail(&f, &api).await;
        assert_eq!(v["current"], json!([]));
        assert_eq!(v["repeat"].as_array().unwrap().len(), 3);
        assert_eq!(v["history"][0]["head"], data()[1]["head"]);
        assert_eq!(cli(&api, "s2", q.clone(), false).await["state"], "recorded");
        q["operation"] = json!("late");
        assert_eq!(cli(&api, "s2", q, false).await["state"], "changed");
        assert_eq!(detail(&f, &service(&f, &e)).await["current"], json!([]));
        // A -> B -> A cannot require a check that is already current on A.
        let mut again = action(&v, "record", "second");
        again["check"] = json!({"scenario":"offline","kind":"manual","result":"passed","title":"Sans réseau","steps":"Déconnecter","after":"Résultat sur B"});
        assert_eq!(owner_call(&f, &api, again).await["state"], "recorded");
        assert_eq!(
            detail(&f, &api).await["repeat"].as_array().unwrap().len(),
            2
        );
        pr["headRefOid"] = data()[1]["head"].clone();
        write(&f, &pr);
        let back = detail(&f, &api).await;
        assert_eq!(back["current"], v_a);
        assert_eq!(back["repeat"], json!([]));
    })
}
async fn upload(f: &Fake, api: &Rc<Proofs>, v: &Value, key: &str) -> (String, Value) {
    let mut req = action(v, "prepare", key);
    req["proof"] = v["current"][0]["id"].clone();
    let preview = owner_call(f, api, req.clone()).await;
    assert_eq!(preview["state"], "prepared", "{preview}");
    req["action"] = json!("share");
    req["preview"] = preview["preview"].clone();
    let result = owner_call(f, api, req).await;
    (preview["reference"].as_str().unwrap().into(), result)
}

#[test]
fn separate_evidence_refs_reconcile_and_publishing_preserves_human_text() {
    run(async {
        let (f, l, e, api) = setup().await;
        report_ui(&api, "first").await;
        let v = detail(&f, &api).await;
        let preview = owner_call(&f, &api, action(&v, "preview", "local")).await;
        assert!(
            preview["markdown"]
                .as_str()
                .unwrap()
                .contains("Captures indisponibles")
        );
        fs::write(f.bin.join("lose"), "").unwrap();
        let (reference, result) = upload(&f, &api, &v, "upload").await;
        assert_eq!(result["state"], "unknown", "{result}");
        assert_eq!(calls(&f, "git/refs"), 1);
        fs::remove_file(f.bin.join("offline")).unwrap();
        let api = service(&f, &e);
        let done = owner_call(&f, &api, action(&v, "operation", "upload")).await;
        assert_eq!(done["state"], "verified");
        let v = detail(&f, &api).await;
        let sha = fs::read_to_string(f.bin.join(&reference)).unwrap();
        let commit: Value = serde_json::from_slice(&fs::read(f.bin.join(&sha)).unwrap()).unwrap();
        assert_eq!(commit["parents"], json!([]));
        assert_eq!(read(&f)["headRefOid"], data()[1]["head"]);
        fs::write(f.bin.join("corrupt"), "").unwrap();
        let missing = owner_call(&f, &api, action(&v, "preview", "bad")).await;
        assert!(!missing["markdown"].as_str().unwrap().contains("/blob/"));
        fs::remove_file(f.bin.join("corrupt")).unwrap();
        let preview = owner_call(&f, &api, action(&v, "preview", "preview")).await;
        let md = preview["markdown"].as_str().unwrap();
        assert!(md.contains("Agent de vérification"));
        for side in ["before", "after"] {
            assert!(md.contains(&format!(
                "https://github.com/acme/app/blob/{sha}/{side}.png"
            )));
        }
        let mut send = action(&v, "publish", "publish");
        send["preview"] = preview["preview"].clone();
        let mut pr = read(&f);
        pr["body"] = json!("New note\r\n");
        write(&f, &pr);
        assert_eq!(owner_call(&f, &api, send.clone()).await["state"], "changed");
        let preview = owner_call(&f, &api, action(&v, "preview", "new")).await;
        send["preview"] = preview["preview"].clone();
        mission_action(&f, &l, "pause", "wait", None).await;
        assert_eq!(owner_call(&f, &api, send.clone()).await["state"], "paused");
        assert_eq!(calls(&f, "pulls/7"), 0);
        mission_action(&f, &l, "resume", "resume", None).await;
        assert_eq!(owner_call(&f, &api, send.clone()).await["state"], "unknown");
        assert_eq!(calls(&f, "pulls/7"), 1);
        fs::remove_file(f.bin.join("offline")).unwrap();
        fs::remove_file(f.bin.join("lose")).unwrap();
        let api = service(&f, &e);
        let mut pr = read(&f);
        assert_eq!(pr["body"], format!("New note\r\n\n\n{md}"));
        read_links(&f.bin, pr["body"].as_str().unwrap());
        pr["body"] = json!(format!(
            "Notes\r\n{}\r\nHuman follow-up",
            md.replace('\n', "\r\n")
        ));
        write(&f, &pr);
        assert_eq!(
            owner_call(&f, &api, send.clone()).await["state"],
            "verified"
        );
        let preview = owner_call(&f, &api, action(&v, "preview", "same")).await;
        send["operation"] = json!("unchanged");
        send["preview"] = preview["preview"].clone();
        assert_eq!(owner_call(&f, &api, send).await["state"], "verified");
        assert_eq!(calls(&f, "pulls/7"), 1);
        pr["headRefOid"] = json!("d".repeat(40));
        write(&f, &pr);
        report_ui(&api, "next").await;
        let v = detail(&f, &api).await;
        let (other, result) = upload(&f, &api, &v, "upload2").await;
        assert_ne!(other, reference);
        assert_eq!(result["state"], "verified");
        let v = detail(&f, &api).await;
        let preview = owner_call(&f, &api, action(&v, "preview", "again")).await;
        let mut send = action(&v, "publish", "next-head");
        send["preview"] = preview["preview"].clone();
        assert_eq!(owner_call(&f, &api, send).await["state"], "verified");
        let mut pr = read(&f);
        let body = pr["body"].as_str().unwrap();
        assert!(body.starts_with("Notes\r\n") && body.ends_with("\r\nHuman follow-up"));
        assert_eq!(body.matches("## Vérifications").count(), 1);
        let original = body.to_owned();
        pr["body"] = json!(original.replace("Vérifications", "Edited"));
        write(&f, &pr);
        assert_eq!(
            owner_call(&f, &api, action(&v, "preview", "conflict")).await["state"],
            "conflict"
        );
        pr["body"] = json!(format!("{}{original}", "é".repeat(30000)));
        write(&f, &pr);
        assert_eq!(
            owner_call(&f, &api, action(&v, "preview", "large")).await["state"],
            "tooLong"
        );
    })
}

#[test]
fn one_correction_waits_for_the_actual_answer_after_pause() {
    run(async {
        let (f, l, e, api) = setup().await;
        cli(&api, "s2", request("detail"), false).await;
        let v = detail(&f, &api).await;
        assert_eq!(v["canCorrect"], true);
        let mut send = action(&v, "correct", "owner-change");
        send["request"] = json!("Masquer le bouton");
        let first = owner_call(&f, &api, send.clone()).await;
        assert_eq!(first["state"], "waiting");
        mission_action(&f, &l, "pause", "pause", None).await;
        let api = service(&f, &e);
        fs::write(f.bin.join("offline"), "").unwrap();
        assert_eq!(owner_call(&f, &api, send.clone()).await, first);
        fs::remove_file(f.bin.join("offline")).unwrap();
        send["operation"] = json!("other");
        assert_eq!(owner_call(&f, &api, send).await["state"], "paused");
        let pending = || e.storage.thread_asks("2026").unwrap();
        let ask = pending().pop().unwrap();
        assert_eq!(pending().len(), 1);
        assert!(ask.request.contains(v["head"].as_str().unwrap()));
        e.panes.set_state("s2", mission_support::IDLE);
        e.panes.set_screen("s2", "❯");
        e.threads.sweep().await.unwrap();
        assert_eq!(pending().len(), 1);
        mission_action(&f, &l, "resume", "resume", None).await;
        e.threads.sweep().await.unwrap();
        assert!(
            pending().is_empty(),
            "{:?} {:?} {:?}",
            e.log(),
            e.storage
                .pending_wakes(ask.to.trim_start_matches("thread:")),
            e.panes.prompts.borrow().len()
        );
        assert_eq!(detail(&f, &api).await["correction"]["state"], "waiting");
        assert!(e.storage.answer_ask(&ask.id, "done", "s2", "2026").unwrap());
        // The general prune also expires old answered asks while their
        // recipient is still active. Nothing read the answer before pruning.
        e.storage.prune("2099").unwrap();
        assert!(e.storage.ask(&ask.id).unwrap().is_none());
        let api = service(&f, &e);
        assert_eq!(detail(&f, &api).await["correction"]["state"], "answered");
        let status = action(&v, "operation", "owner-change");
        assert_eq!(owner_call(&f, &api, status).await["state"], "answered");
    })
}

#[test]
fn pruning_a_resolved_worker_distinguishes_answered_and_expired_corrections() {
    run(async {
        let (f, _l, e, api) = setup().await;
        cli(&api, "s2", request("detail"), false).await;
        let v = detail(&f, &api).await;
        let mut asks = Vec::new();
        for key in ["completed", "expired"] {
            let mut req = action(&v, "correct", key);
            req["request"] = json!(key);
            assert_eq!(owner_call(&f, &api, req).await["state"], "waiting");
            let ask = e.storage.thread_asks("2026").unwrap().pop().unwrap();
            if key == "completed" {
                assert!(e.storage.answer_ask(&ask.id, "done", "s2", "2026").unwrap());
            }
            asks.push(ask.id);
        }
        e.storage.expire_asks("2099").unwrap();
        let id = e.panes.starts.borrow()[1].thread.clone().unwrap();
        e.threads.resolve(Some(&json!({"id":id}))).await.unwrap();
        // Model completed worktree cleanup independently of host mount detection.
        e.storage.set_thread_kept(&id, None).unwrap();
        e.storage.prune("2099").unwrap();
        assert!(e.storage.thread(&id).unwrap().is_none());
        assert!(asks.iter().all(|id| e.storage.ask(id).unwrap().is_none()));
        let api = service(&f, &e);
        for (key, state) in [("completed", "answered"), ("expired", "unreachable")] {
            assert_eq!(
                owner_call(&f, &api, action(&v, "operation", key)).await["state"],
                state
            );
        }
    })
}

#[test]
fn proof_links_are_per_repository_and_unambiguous_across_retained_threads() {
    run(async {
        let (f, _l, e, api) = setup().await;
        cli(&api, "s2", request("detail"), false).await;
        let db = rusqlite::Connection::open(format!("{}/fleet.sqlite", e.dir)).unwrap();
        let link = |issue: &str, id: &str, repo: &str| {
            db.execute(
                "INSERT INTO mission_prs VALUES(?,?,?,7,'OPEN')",
                rusqlite::params![issue, id, format!("https://github.com/{repo}/pull/7")],
            )
            .unwrap();
        };
        link("another", "old", "elsewhere/app");
        link("uuid", "former", "acme/app");
        let v = detail(&f, &api).await;
        assert!(v["current"].as_array().unwrap().is_empty());
        link("another", "clash", "ACME/APP");
        let mut correction = action(&v, "correct", "other");
        correction["request"] = json!("Recheck");
        for q in [correction, request("detail")] {
            assert_eq!(owner_call(&f, &api, q).await["state"], "ambiguous");
        }
        assert!(e.storage.thread_asks("2026").unwrap().is_empty());
    })
}

#[test]
fn interrupted_transfer_never_overwrites_a_ref_or_prevents_text_only_publication() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        assert_eq!(report_ui(&api, "first").await["state"], "recorded");
        let v = detail(&f, &api).await;
        let mut prepare = action(&v, "prepare", "pair");
        prepare["proof"] = v["current"][0]["id"].clone();
        let path = owner_call(&f, &api, prepare).await;
        let name = f.bin.join(path["reference"].as_str().unwrap());
        fs::create_dir_all(name.parent().unwrap()).unwrap();
        fs::write(&name, "another commit").unwrap();
        assert_eq!(
            upload(&f, &api, &v, "collision").await.1["state"],
            "conflict"
        );
        assert_eq!(fs::read_to_string(&name).unwrap(), "another commit");
        fs::remove_file(name).unwrap();
        fs::write(f.bin.join("interrupt"), "").unwrap();
        assert_eq!(upload(&f, &api, &v, "pair").await.1["state"], "interrupted");
        assert_eq!(detail(&f, &api).await["current"][0]["interrupted"], true);
        assert_eq!(
            owner_call(&f, &api, action(&v, "operation", "pair")).await["state"],
            "interrupted"
        );
        assert_eq!(calls(&f, "git/blobs"), 1);
        assert_eq!(calls(&f, "git/refs"), 0);
        let v = detail(&f, &api).await;
        let mut q = action(&v, "preview", "text");
        q["textOnly"] = json!(true);
        let ready = owner_call(&f, &api, q.clone()).await;
        assert!(
            ready["markdown"]
                .as_str()
                .unwrap()
                .contains("Captures indisponibles")
        );
        q["preview"] = ready["preview"].clone();
        q["action"] = json!("publish");
        assert_eq!(owner_call(&f, &api, q).await["state"], "verified");
        assert_eq!(calls(&f, "pulls/7"), 1);
    })
}

#[test]
fn sleeping_correction_does_not_claim_a_response_for_a_held_or_failed_wake() {
    run(async {
        use fleet::storage::db::SessionOutcome;
        let (f, l, e, api) = setup().await;
        cli(&api, "s2", request("detail"), false).await;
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
        let v = detail(&f, &api).await;
        let mut q = action(&v, "correct", "sleep");
        q["request"] = json!("Recheck the mobile menu");
        assert_eq!(owner_call(&f, &api, q.clone()).await["state"], "waiting");
        let ask = e.storage.thread_asks("2026").unwrap().pop().unwrap();
        mission_action(&f, &l, "pause", "wait", None).await;
        e.threads.sweep().await.unwrap();
        assert_eq!(e.storage.thread_asks("2026").unwrap().len(), 1);
        assert!(
            e.storage
                .pending_wakes(&id)
                .unwrap()
                .iter()
                .all(|w| !w.key.contains(&ask.id))
        );
        mission_action(&f, &l, "resume", "go-again", None).await;
        e.panes.start_with.set("paused");
        e.threads.sweep().await.unwrap();
        assert_eq!(
            e.storage
                .pending_wakes(&id)
                .unwrap()
                .iter()
                .filter(|w| w.key.contains(&ask.id))
                .count(),
            1
        );
        assert!(e.storage.thread_asks("2026").unwrap().is_empty());
        assert_eq!(owner_call(&f, &api, q.clone()).await["state"], "waiting");
        e.panes.start_with.set("failed");
        e.threads.sweep().await.unwrap();
        let result = owner_call(&f, &api, q.clone()).await;
        assert_ne!(result["state"], "answered");
        assert!(e.storage.thread_asks("2026").unwrap().is_empty());
        assert_eq!(owner_call(&f, &api, q).await, result);
    })
}

// Resolve the two links as an independent repository reader, using only
// the rendered Markdown and the objects in the mock Git store.
fn read_links(root: &Path, body: &str) {
    use base64::prelude::*;
    let object =
        |id: &str| serde_json::from_slice::<Value>(&fs::read(root.join(id)).unwrap()).unwrap();
    let link =
        Regex::new(r"https://github.com/acme/app/blob/([0-9a-f]{40})/(before|after)\.png").unwrap();
    let mut names = Vec::new();
    for found in link.captures_iter(body) {
        let commit = object(&found[1]);
        let tree = object(commit["tree"].as_str().unwrap());
        let name = format!("{}.png", &found[2]);
        let entry = tree["tree"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["path"] == name)
            .unwrap();
        let blob = object(entry["sha"].as_str().unwrap());
        assert_eq!(
            BASE64_STANDARD
                .decode(blob["content"].as_str().unwrap())
                .unwrap(),
            fs::read(format!("{CAPTURES}/{name}")).unwrap()
        );
        names.push(name);
    }
    assert_eq!(names, ["before.png", "after.png"]);
}

#[test]
fn stale_recipient_and_oversized_scenarios_never_create_an_operation() {
    run(async {
        let (f, _l, e, api) = setup().await;
        cli(&api, "s2", request("detail"), false).await;
        let v = detail(&f, &api).await;
        let mut req = action(&v, "record", "invalid");
        req["epoch"] = json!(f.storage.journal_epoch().unwrap());
        req["check"] = json!({"scenario":"case","kind":"manual","result":"passed","title":"Test","after":"Checked","steps":"x".repeat(33*1024)});
        assert!(api.call("desktop-proof", None, Some(req)).await.is_err());
        let id = e.panes.starts.borrow()[1].thread.clone().unwrap();
        e.threads.resolve(Some(&json!({"id":id}))).await.unwrap();
        let mut q = action(&v, "correct", "late");
        q["request"] = json!("Recheck the mobile menu");
        assert_eq!(owner_call(&f, &api, q.clone()).await["state"], "changed");
        let done = detail(&f, &api).await;
        assert_eq!(done["canCorrect"], false);
        q["seen"] = done["seen"].clone();
        assert_eq!(owner_call(&f, &api, q).await["state"], "noWorker");
        for key in ["late", "invalid"] {
            assert_eq!(
                owner_call(&f, &api, action(&done, "operation", key)).await["state"],
                "absent"
            );
        }
    })
}

#[test]
fn managed_handover_keeps_the_proof_command_and_original_grant() {
    run(async {
        let (_f, _l, e, _api) = setup().await;
        for index in [1, 2] {
            let id = e.panes.starts.borrow()[index].thread.clone().unwrap();
            let original = e.thread(&id).task;
            assert!(
                original
                    .lines()
                    .next()
                    .unwrap()
                    .starts_with("Fleet-plan uuid 1 ")
            );
            let session = format!("s{}", index + 1);
            e.panes.set_state(&session, mission_support::IDLE);
            e.panes.set_screen(&session, "❯");
            e.threads
                .handover_now(&owner(), Some(&json!({"id":id,"step":"continue"})))
                .await
                .unwrap();
            assert_eq!(e.thread(&id).task, original);
            assert!(
                e.panes
                    .prompts
                    .borrow()
                    .last()
                    .unwrap()
                    .text
                    .contains("fleet proof --json")
            );
        }
    })
}

#[test]
fn an_unobserved_patch_needs_live_reconciliation_and_a_new_owner_preview() {
    run(async {
        let (f, l, e, api) = setup().await;
        report_ui(&api, "first").await;
        let v = detail(&f, &api).await;
        let preview = owner_call(&f, &api, action(&v, "preview", "first")).await;
        let mut q = action(&v, "publish", "first");
        q["preview"] = preview["preview"].clone();
        assert_eq!(owner_call(&f, &api, q).await["state"], "verified");
        let mut pr = read(&f);
        let prior = pr["body"].clone();
        pr["headRefOid"] = json!("d".repeat(40));
        write(&f, &pr);
        report_ui(&api, "second").await;
        let v = detail(&f, &api).await;
        let preview = owner_call(&f, &api, action(&v, "preview", "next")).await;
        let mut q = action(&v, "publish", "next");
        q["preview"] = preview["preview"].clone();
        fs::write(f.bin.join("reject"), "").unwrap();
        let reply = owner_call(&f, &api, q.clone()).await;
        assert!(matches!(
            reply["state"].as_str(),
            Some("unknown" | "notObserved")
        ));
        assert_eq!(read(&f)["body"], prior);
        fs::remove_file(f.bin.join("reject")).unwrap();
        let api = service(&f, &e);
        let check = action(&v, "operation", "next");
        let observed = owner_call(&f, &api, check.clone()).await;
        assert_eq!(observed["state"], "notObserved");
        let mut release = action(&v, "release", "next");
        release["preview"] = observed["preview"].clone();
        mission_action(&f, &l, "pause", "wait", None).await;
        assert_eq!(
            owner_call(&f, &api, release.clone()).await["state"],
            "paused"
        );
        mission_action(&f, &l, "resume", "again", None).await;
        pr["body"] = json!(format!("A note\n{}", prior.as_str().unwrap()));
        write(&f, &pr);
        assert_eq!(
            owner_call(&f, &api, release.clone()).await["state"],
            "changed"
        );
        let observed = owner_call(&f, &api, check).await;
        release["preview"] = observed["preview"].clone();
        assert_eq!(
            owner_call(&f, &api, release.clone()).await["state"],
            "released"
        );
        assert_eq!(owner_call(&f, &api, release).await["state"], "released");
        assert_eq!(owner_call(&f, &api, q.clone()).await["state"], "released");
        assert_eq!(calls(&f, "pulls/7"), 2);
        let preview = owner_call(&f, &api, action(&v, "preview", "fresh")).await;
        assert_eq!(preview["state"], "prepared");
        q["operation"] = json!("new");
        q["preview"] = preview["preview"].clone();
        assert_eq!(owner_call(&f, &api, q).await["state"], "verified");
        assert_eq!(calls(&f, "pulls/7"), 3);
        assert!(read(&f)["body"].as_str().unwrap().starts_with("A note\n"));
    })
}

#[path = "outgoing.rs"]
mod outgoing;
#[path = "since_read.rs"]
mod since_read;

#[test]
fn personal_detail_reads_unlinked_work_and_discards_files_across_a_push() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let mut pr = read(&f);
        pr["headRepository"]["nameWithOwner"] = json!("Alice/App");
        fs::write(f.bin.join("large"), "").unwrap();
        pr["baseRefName"] = json!("main");
        pr["changedFiles"] = json!(2);
        write(&f, &pr);
        let mut req = json!({"epoch": f.storage.journal_epoch().unwrap(), "repo":"Acme/App", "number":7, "head":pr["headRefOid"]});
        let get = |q| api.call("desktop-personal", None, Some(q));
        let v = get(req.clone()).await.unwrap();
        assert_eq!(v["detail"]["body"], pr["body"]);
        assert_eq!(
            v["detail"]["comments"]["items"].as_array().unwrap().len(),
            20
        );
        assert_eq!(v["state"], "ok");
        assert_eq!(
            v["detail"]["comments"]["items"][0]["text"],
            "😀".repeat(750)
        );
        assert_eq!(
            v["detail"]["threads"][19]["discussion"]["items"][4]["text"],
            "😀".repeat(750)
        );
        assert_eq!(v["detail"]["comments"]["partial"], true);
        assert_eq!(v["detail"]["threads"][0]["originalLine"], 42);
        assert!(v["detail"]["threads"][0]["line"].is_null());
        let mut demo = req.clone();
        demo["demo"] = json!(true);
        assert_eq!(get(demo).await.unwrap()["state"], "ok");
        assert_eq!(v["detail"]["partial"], true);
        assert_eq!(v["detail"]["checks"]["partial"], true);
        req["files"] = json!(1);
        assert!(get(req.clone()).await.is_err());
        req["base"] = v["base"].clone();
        let page = get(req.clone()).await.unwrap();
        assert_eq!(page["files"][0]["partial"], true);
        assert_eq!(
            page["files"][0]["patch"].as_str().unwrap().chars().count(),
            4000
        );
        assert!(page["files"][1]["patch"].is_null());
        fs::write(f.bin.join("viewer"), "").unwrap();
        assert_eq!(get(req.clone()).await.unwrap()["state"], "refused");
        fs::remove_file(f.bin.join("viewer")).unwrap();
        fs::write(f.bin.join("push"), "").unwrap();
        let changed = get(req).await.unwrap();
        assert_eq!(changed["state"], "changed");
        assert!(changed.get("files").is_none());
    });
}

#[test]
fn requested_colleague_pull_reads_detail_files_and_filters_urls_with_no_extra_calls() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let mut pr = read(&f);
        pr["author"] = json!({"login": "colleague"});
        pr["baseRefName"] = json!("main");
        pr["changedFiles"] = json!(2);
        pr["body"] = json!("Colleague description");
        pr["reviewRequests"] = json!({
            "pageInfo": { "hasNextPage": false },
            "nodes": [
                { "requestedReviewer": { "__typename": "User", "login": "OWNER" } }
            ]
        });
        pr["comments"] = json!({
            "pageInfo": { "hasPreviousPage": false },
            "nodes": [
                {
                    "author": { "login": "colleague" },
                    "createdAt": "2026-12-15T10:00:00Z",
                    "body": "Good link",
                    "url": "https://github.com/acme/app/pull/7#issuecomment-1"
                },
                {
                    "author": { "login": "colleague" },
                    "createdAt": "2026-12-15T10:01:00Z",
                    "body": "Bad links",
                    "url": "javascript:alert(1)"
                }
            ]
        });
        pr["reviewThreads"] = json!({
            "pageInfo": { "hasNextPage": false },
            "nodes": [{
                "path": "src/lib.rs",
                "line": 12,
                "originalLine": 12,
                "isResolved": false,
                "isOutdated": false,
                "comments": {
                    "pageInfo": { "hasNextPage": false },
                    "nodes": [{
                        "author": { "login": "colleague" },
                        "createdAt": "2026-12-15T10:02:00Z",
                        "body": "Thread note",
                        "url": "http://insecure.example.org/thread"
                    }]
                }
            }]
        });
        pr["commits"] = json!({
            "nodes": [{
                "commit": {
                    "oid": pr["headRefOid"],
                    "statusCheckRollup": {
                        "state": "SUCCESS",
                        "contexts": {
                            "pageInfo": { "hasNextPage": false },
                            "nodes": [
                                {
                                    "name": "ci",
                                    "status": "COMPLETED",
                                    "conclusion": "SUCCESS",
                                    "detailsUrl": "https://ci.example.org/run/1"
                                },
                                {
                                    "context": "legacy",
                                    "state": "SUCCESS",
                                    "targetUrl": "http://insecure.example.org/run/2"
                                },
                                {
                                    "name": "xss",
                                    "status": "COMPLETED",
                                    "conclusion": "SUCCESS",
                                    "detailsUrl": "javascript:alert(2)"
                                }
                            ]
                        }
                    }
                }
            }]
        });
        write(&f, &pr);

        let mut req = json!({
            "epoch": f.storage.journal_epoch().unwrap(),
            "repo": "Acme/App",
            "number": 7,
            "head": pr["headRefOid"]
        });
        let get = |q| api.call("desktop-personal", None, Some(q));

        let v = get(req.clone()).await.unwrap();
        assert_eq!(v["state"], "ok", "{v}");
        assert_eq!(v["detail"]["author"], "colleague");
        assert_eq!(v["detail"]["body"], "Colleague description");
        assert_eq!(
            v["detail"]["comments"]["items"][0]["url"],
            "https://github.com/acme/app/pull/7#issuecomment-1"
        );
        assert!(v["detail"]["comments"]["items"][1]["url"].is_null());
        assert!(
            v["detail"]["threads"][0]["discussion"]["items"][0]["url"].is_null(),
            "non-https thread comment URL must be dropped"
        );
        assert_eq!(
            v["detail"]["checks"]["items"][0]["url"],
            "https://ci.example.org/run/1"
        );
        assert!(v["detail"]["checks"]["items"][1]["url"].is_null());
        assert!(v["detail"]["checks"]["items"][2]["url"].is_null());
        // Cost: exactly 1 GraphQL call for detail, same as own PR.
        assert_eq!(calls(&f, "api graphql"), 1);

        req["files"] = json!(1);
        req["base"] = v["base"].clone();
        let page = get(req).await.unwrap();
        assert_eq!(page["state"], "ok", "{page}");
        assert_eq!(page["files"].as_array().unwrap().len(), 2);
        assert_eq!(
            page["files"][0]["patch"].as_str().unwrap().chars().count(),
            4000
        );
        // Cost: 1 pre-check + 1 files + 1 post-check (total 3 GraphQL + 1 files).
        assert_eq!(calls(&f, "api graphql"), 3);
        assert_eq!(calls(&f, "pulls/7/files?per_page=20&page=1"), 1);
    });
}

#[test]
fn colleague_pull_without_direct_request_or_team_only_is_refused() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let mut pr = read(&f);
        pr["author"] = json!({"login": "colleague"});
        pr["baseRefName"] = json!("main");
        pr["changedFiles"] = json!(1);
        pr["reviewRequests"] = json!({ "pageInfo": { "hasNextPage": false }, "nodes": [] });
        write(&f, &pr);

        let req = json!({
            "epoch": f.storage.journal_epoch().unwrap(),
            "repo": "Acme/App",
            "number": 7,
            "head": pr["headRefOid"]
        });
        let files_req = json!({
            "epoch": f.storage.journal_epoch().unwrap(),
            "repo": "Acme/App",
            "number": 7,
            "head": pr["headRefOid"],
            "base": pr["baseRefOid"],
            "files": 1
        });
        let get = |q| api.call("desktop-personal", None, Some(q));

        // No review request at all.
        let v = get(req.clone()).await.unwrap();
        assert_eq!(v["state"], "refused", "{v}");
        assert!(v.get("detail").is_none());
        let p = get(files_req.clone()).await.unwrap();
        assert_eq!(p["state"], "refused", "{p}");
        assert!(p.get("files").is_none());
        assert_eq!(calls(&f, "pulls/7/files?per_page=20&page=1"), 0);

        // Team-only review request (even with a bogus login field) is refused.
        pr["reviewRequests"] = json!({
            "pageInfo": { "hasNextPage": false },
            "nodes": [
                { "requestedReviewer": { "__typename": "Team", "name": "core", "login": "owner" } },
                { "requestedReviewer": { "__typename": "User", "login": "someone-else" } }
            ]
        });
        write(&f, &pr);
        assert_eq!(get(req).await.unwrap()["state"], "refused");
        assert_eq!(get(files_req).await.unwrap()["state"], "refused");
        assert_eq!(calls(&f, "pulls/7/files?per_page=20&page=1"), 0);
    });
}

#[test]
fn withdrawn_review_request_refuses_next_reading_and_mid_file_read() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let mut pr = read(&f);
        pr["author"] = json!({"login": "colleague"});
        pr["baseRefName"] = json!("main");
        pr["changedFiles"] = json!(2);
        pr["reviewRequests"] = json!({
            "pageInfo": { "hasNextPage": false },
            "nodes": [{ "requestedReviewer": { "__typename": "User", "login": "owner" } }]
        });
        write(&f, &pr);

        let req = json!({
            "epoch": f.storage.journal_epoch().unwrap(),
            "repo": "Acme/App",
            "number": 7,
            "head": pr["headRefOid"]
        });
        let get = |q| api.call("desktop-personal", None, Some(q));

        // First read succeeds.
        let first = get(req.clone()).await.unwrap();
        assert_eq!(first["state"], "ok", "{first}");

        // Request withdrawn between readings -> refused, no payload.
        pr["reviewRequests"] = json!({ "pageInfo": { "hasNextPage": false }, "nodes": [] });
        write(&f, &pr);
        let second = get(req.clone()).await.unwrap();
        assert_eq!(second["state"], "refused", "{second}");
        assert!(second.get("detail").is_none());

        let mut files_req = req.clone();
        files_req["base"] = first["base"].clone();
        files_req["files"] = json!(1);
        let third = get(files_req.clone()).await.unwrap();
        assert_eq!(third["state"], "refused", "{third}");
        assert!(third.get("files").is_none());
        assert_eq!(calls(&f, "pulls/7/files?per_page=20&page=1"), 0);

        // Request restored, then withdrawn mid-read between pre-check and post-check -> refused, no files leaked.
        pr["reviewRequests"] = json!({
            "pageInfo": { "hasNextPage": false },
            "nodes": [{ "requestedReviewer": { "__typename": "User", "login": "owner" } }]
        });
        write(&f, &pr);
        fs::write(f.bin.join("withdraw_on_files"), "").unwrap();
        let mid = get(files_req).await.unwrap();
        assert_eq!(mid["state"], "refused", "{mid}");
        assert!(mid.get("files").is_none());
    });
}

#[test]
fn closed_merged_and_draft_colleague_pulls_are_refused_even_when_requested() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let get = |q| api.call("desktop-personal", None, Some(q));
        let base_pr = read(&f);
        let req = json!({
            "epoch": f.storage.journal_epoch().unwrap(),
            "repo": "Acme/App",
            "number": 7,
            "head": base_pr["headRefOid"]
        });
        let files_req = json!({
            "epoch": f.storage.journal_epoch().unwrap(),
            "repo": "Acme/App",
            "number": 7,
            "head": base_pr["headRefOid"],
            "base": base_pr["baseRefOid"],
            "files": 1
        });

        // Colleague PR with stale review request when CLOSED, MERGED, or DRAFT -> refused.
        for (state, draft) in [("CLOSED", false), ("MERGED", false), ("OPEN", true)] {
            let mut pr = base_pr.clone();
            pr["author"] = json!({"login": "colleague"});
            pr["state"] = json!(state);
            pr["isDraft"] = json!(draft);
            pr["reviewRequests"] = json!({
                "pageInfo": { "hasNextPage": false },
                "nodes": [{ "requestedReviewer": { "__typename": "User", "login": "owner" } }]
            });
            write(&f, &pr);
            assert_eq!(
                get(req.clone()).await.unwrap()["state"],
                "refused",
                "colleague detail state={state} draft={draft}"
            );
            assert_eq!(
                get(files_req.clone()).await.unwrap()["state"],
                "refused",
                "colleague files state={state} draft={draft}"
            );
        }

        // Owner's own PR remains readable when CLOSED, MERGED, or DRAFT.
        for (state, draft) in [("CLOSED", false), ("MERGED", false), ("OPEN", true)] {
            let mut pr = base_pr.clone();
            pr["state"] = json!(state);
            pr["isDraft"] = json!(draft);
            write(&f, &pr);
            assert_eq!(
                get(req.clone()).await.unwrap()["state"],
                "ok",
                "own detail state={state} draft={draft}"
            );
        }
    });
}

#[test]
fn requested_colleague_fork_reads_from_base_repo_without_fetching() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let get = |q| api.call("desktop-personal", None, Some(q));
        for head_repo in [json!({"nameWithOwner": "colleague/App"}), Value::Null] {
            let mut pr = read(&f);
            pr["author"] = json!({"login": "colleague"});
            pr["baseRefName"] = json!("main");
            pr["changedFiles"] = json!(2);
            pr["headRepository"] = head_repo;
            pr["reviewRequests"] = json!({
                "pageInfo": { "hasNextPage": false },
                "nodes": [{ "requestedReviewer": { "__typename": "User", "login": "owner" } }]
            });
            write(&f, &pr);

            let req = json!({
                "epoch": f.storage.journal_epoch().unwrap(),
                "repo": "Acme/App",
                "number": 7,
                "head": pr["headRefOid"]
            });
            let v = get(req.clone()).await.unwrap();
            assert_eq!(v["state"], "ok", "{v}");
            assert_eq!(v["detail"]["author"], "colleague");
            let files_req = json!({
                "epoch": f.storage.journal_epoch().unwrap(),
                "repo": "Acme/App",
                "number": 7,
                "head": pr["headRefOid"],
                "base": v["base"],
                "files": 1
            });
            let p = get(files_req).await.unwrap();
            assert_eq!(p["state"], "ok", "{p}");
            assert_eq!(p["files"].as_array().unwrap().len(), 2);
        }
        // Only api graphql and repos/acme/app/pulls/7/files were invoked; no fork repo or git calls.
        let log = fs::read_to_string(f.bin.join("calls")).unwrap();
        assert!(!log.contains("colleague"), "no fork repo access: {log}");
        assert!(!log.contains("git "), "no git fetch/clone: {log}");
    });
}

#[test]
fn requested_colleague_pull_is_still_refused_on_demo_proofs_and_publication() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        // Record a proof and get a valid view while owner owns the PR.
        assert_eq!(report_ui(&api, "linked").await["state"], "recorded");
        let v = detail(&f, &api).await;

        // Now make it a colleague's open PR with a direct review request for the owner.
        let mut pr = read(&f);
        pr["author"] = json!({"login": "colleague"});
        pr["reviewRequests"] = json!({
            "pageInfo": { "hasNextPage": false },
            "nodes": [{ "requestedReviewer": { "__typename": "User", "login": "owner" } }]
        });
        write(&f, &pr);

        // desktop-personal detail succeeds, proving the fixture really is a valid requested colleague PR.
        let personal_req = json!({
            "epoch": f.storage.journal_epoch().unwrap(),
            "repo": "Acme/App",
            "number": 7,
            "head": pr["headRefOid"]
        });
        assert_eq!(
            api.call("desktop-personal", None, Some(personal_req.clone()))
                .await
                .unwrap()["state"],
            "ok"
        );

        // demo stays owner-only (viewer_pull) -> unavailable.
        let mut demo_req = personal_req.clone();
        demo_req["demo"] = json!(true);
        assert_eq!(
            api.call("desktop-personal", None, Some(demo_req))
                .await
                .unwrap()["state"],
            "unavailable"
        );

        // Every owner desktop-proof path still refuses via remote()/read_pull()/viewer_pull().
        assert_eq!(
            owner_call(&f, &api, request("detail")).await["state"],
            "unavailable"
        );
        let mut rec = action(&v, "record", "op-rec");
        rec["check"] = json!({
            "scenario": "api", "title": "API", "kind": "api", "result": "passed",
            "base": pr["baseRefOid"], "data": "d", "input": "in", "output": "out", "steps": "s"
        });
        assert_eq!(owner_call(&f, &api, rec).await["state"], "unavailable");
        let mut corr = action(&v, "correct", "op-corr");
        corr["request"] = json!("Please fix");
        assert_eq!(owner_call(&f, &api, corr).await["state"], "unavailable");
        let mut prep = action(&v, "prepare", "op-prep");
        prep["proof"] = v["current"][0]["id"].clone();
        assert_eq!(owner_call(&f, &api, prep).await["state"], "unavailable");
        let mut share = action(&v, "share", "op-share");
        share["proof"] = v["current"][0]["id"].clone();
        share["preview"] = json!("tok");
        assert_eq!(owner_call(&f, &api, share).await["state"], "unavailable");
        assert_eq!(
            owner_call(&f, &api, action(&v, "preview", "op-prev")).await["state"],
            "unavailable"
        );
        let mut pub_req = action(&v, "publish", "op-pub");
        pub_req["preview"] = json!("tok");
        assert_eq!(owner_call(&f, &api, pub_req).await["state"], "unavailable");

        // Worker proof-report paths also refuse.
        assert_eq!(
            api.call("proof-report", Some("s3"), Some(request("detail")))
                .await
                .unwrap()["state"],
            "unavailable"
        );
        let mut worker_rec = action(&v, "record", "op-wrec");
        worker_rec["epoch"] = json!(f.storage.journal_epoch().unwrap());
        worker_rec["check"] = json!({
            "scenario": "api", "title": "API", "kind": "api", "result": "passed",
            "base": pr["baseRefOid"], "data": "d", "input": "in", "output": "out", "steps": "s"
        });
        assert_eq!(
            api.call("proof-report", Some("s3"), Some(worker_rec))
                .await
                .unwrap()["state"],
            "unavailable"
        );

        // Zero GitHub writes occurred.
        assert_eq!(calls(&f, "pulls/7"), 0);
        assert_eq!(calls(&f, "git/refs"), 0);
        assert_eq!(calls(&f, "issues/7/comments"), 0);
    });
}

#[test]
fn requested_colleague_pull_handles_errors_truncation_and_oversized_payloads() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let mut pr = read(&f);
        pr["author"] = json!({"login": "colleague"});
        pr["baseRefName"] = json!("main");
        pr["changedFiles"] = json!(2);
        pr["reviewRequests"] = json!({
            "pageInfo": { "hasNextPage": false },
            "nodes": [{ "requestedReviewer": { "__typename": "User", "login": "owner" } }]
        });
        write(&f, &pr);

        let req = json!({
            "epoch": f.storage.journal_epoch().unwrap(),
            "repo": "Acme/App",
            "number": 7,
            "head": pr["headRefOid"]
        });
        let get = |q| api.call("desktop-personal", None, Some(q));

        // GraphQL errors -> unavailable.
        fs::write(f.bin.join("graphql_error"), "").unwrap();
        assert_eq!(get(req.clone()).await.unwrap()["state"], "unavailable");
        fs::remove_file(f.bin.join("graphql_error")).unwrap();

        // Oversized gh output (> READ_COMMAND_BYTES) -> unavailable.
        fs::write(f.bin.join("oversized_reply"), "").unwrap();
        assert_eq!(get(req.clone()).await.unwrap()["state"], "unavailable");
        fs::remove_file(f.bin.join("oversized_reply")).unwrap();

        // Truncated reviewRequests without viewer -> fail closed (unavailable).
        pr["reviewRequests"] = json!({
            "pageInfo": { "hasNextPage": true },
            "nodes": [{ "requestedReviewer": { "__typename": "User", "login": "other" } }]
        });
        write(&f, &pr);
        assert_eq!(get(req.clone()).await.unwrap()["state"], "unavailable");

        // Truncated reviewRequests WITH viewer in first 50 -> allowed.
        pr["reviewRequests"] = json!({
            "pageInfo": { "hasNextPage": true },
            "nodes": [{ "requestedReviewer": { "__typename": "User", "login": "owner" } }]
        });
        write(&f, &pr);
        fs::write(f.bin.join("large"), "").unwrap();
        fs::write(f.bin.join("large_body"), "").unwrap();
        let bounded_view = get(req.clone()).await.unwrap();
        assert_eq!(bounded_view["state"], "ok", "{bounded_view}");
        assert_eq!(
            bounded_view["detail"]["body"]
                .as_str()
                .unwrap()
                .chars()
                .count(),
            65_536
        );
        assert_eq!(bounded_view["detail"]["partial"], true);
        assert_eq!(
            bounded_view["detail"]["comments"]["items"][0]["text"],
            "😀".repeat(750)
        );
        assert_eq!(bounded_view["detail"]["comments"]["partial"], true);
    });
}

#[test]
fn a_fork_cannot_back_a_linked_proof() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        assert_eq!(report_ui(&api, "linked").await["state"], "recorded");
        detail(&f, &api).await;
        let mut pr = read(&f);
        pr["headRepository"]["nameWithOwner"] = json!("Alice/App");
        write(&f, &pr);
        assert_eq!(
            owner_call(&f, &api, request("detail")).await["state"],
            "unavailable"
        );
    });
}

#[test]
fn own_pull_keeps_main_answers_without_colleague_bounds() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let mut pr = read(&f);
        let head = pr["headRefOid"].clone();
        let long_branch = "b".repeat(513);
        let long_body = "é".repeat(65_540);
        let long_check = "n".repeat(1025);
        let long_thread = "p".repeat(1025);
        let long_file = "d".repeat(1025);
        pr["baseRefName"] = json!("main");
        pr["changedFiles"] = json!(2);
        pr["headRefName"] = json!(long_branch);
        pr["body"] = json!(long_body);
        pr["commits"] = json!({"nodes":[{"commit":{"oid":head,"statusCheckRollup":{
            "state":"SUCCESS",
            "contexts":{"pageInfo":{"hasNextPage":false},"nodes":[
                {"name":long_check,"status":"COMPLETED","conclusion":"SUCCESS","detailsUrl":"http://ci.example.org/1"}
            ]}
        }}}]});
        pr["comments"] = json!({"pageInfo":{"hasPreviousPage":false},"nodes":[
            {"author":{"login":"owner"},"createdAt":"2026-12-15T10:00:00Z","body":"note","url":"http://comments.example.org/1"}
        ]});
        pr["reviewThreads"] = json!({"pageInfo":{"hasNextPage":false},"nodes":[
            {"path":long_thread,"line":1,"originalLine":1,"isResolved":false,"isOutdated":false,
             "comments":{"pageInfo":{"hasNextPage":false},"nodes":[
                {"author":{"login":"owner"},"createdAt":"2026-12-15T10:01:00Z","body":"reply","url":"http://comments.example.org/2"}
             ]}}
        ]});
        write(&f, &pr);
        fs::write(
            f.bin.join("files_json"),
            json!([
                {"filename":"keep.rs","status":"modified","patch":"ok"},
                {"filename":long_file,"status":"modified","patch":"ok"}
            ])
            .to_string(),
        )
        .unwrap();

        let req = json!({
            "epoch": f.storage.journal_epoch().unwrap(),
            "repo": "Acme/App",
            "number": 7,
            "head": pr["headRefOid"]
        });
        let view = api
            .call("desktop-personal", None, Some(req.clone()))
            .await
            .unwrap();
        assert_eq!(view["state"], "ok", "{view}");
        assert_eq!(view["detail"]["branch"], long_branch);
        assert_eq!(view["detail"]["body"], long_body);
        assert_eq!(view["detail"]["partial"], false);
        assert_eq!(view["detail"]["checks"]["summary"], "SUCCESS");
        assert_eq!(view["detail"]["checks"]["partial"], false);
        assert_eq!(view["detail"]["checks"]["items"][0]["name"], long_check);
        assert_eq!(
            view["detail"]["checks"]["items"][0]["url"],
            "http://ci.example.org/1"
        );
        assert_eq!(
            view["detail"]["comments"]["items"][0]["url"],
            "http://comments.example.org/1"
        );
        assert_eq!(view["detail"]["threads"][0]["path"], long_thread);
        assert_eq!(
            view["detail"]["threads"][0]["discussion"]["items"][0]["url"],
            "http://comments.example.org/2"
        );

        let mut files_req = req;
        files_req["files"] = json!(1);
        files_req["base"] = pr["baseRefOid"].clone();
        let page = api
            .call("desktop-personal", None, Some(files_req))
            .await
            .unwrap();
        assert_eq!(page["state"], "ok", "{page}");
        assert_eq!(page["files"].as_array().unwrap().len(), 2);
        assert_eq!(page["files"][0]["path"], "keep.rs");
        assert_eq!(page["files"][0]["partial"], false);
        assert_eq!(page["files"][1]["path"], long_file);
        assert_eq!(page["files"][1]["partial"], false);
    });
}

#[test]
fn colleague_bounds_preserve_siblings_and_reject_oversized_header() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let mut pr = read(&f);
        let head = pr["headRefOid"].clone();
        let raw_branch = "feat/\u{202e}keep\nraw";
        let raw_check = "ci\u{202e}raw\n\x1b[31m";
        let raw_path = "src/\u{202e}file.rs";
        pr["author"] = json!({"login": "colleague"});
        pr["baseRefName"] = json!("main");
        pr["changedFiles"] = json!(2);
        pr["headRefName"] = json!(raw_branch);
        pr["reviewRequests"] = json!({
            "pageInfo": { "hasNextPage": false },
            "nodes": [{ "requestedReviewer": { "__typename": "User", "login": "owner" } }]
        });
        pr["commits"] = json!({"nodes":[{"commit":{"oid":head,"statusCheckRollup":{
            "state":"SUCCESS",
            "contexts":{"pageInfo":{"hasNextPage":false},"nodes":[
                {"name":raw_check,"status":"COMPLETED","conclusion":"SUCCESS","detailsUrl":"https://github.com@evil.example/x"},
                {"name":"n".repeat(1025),"status":"COMPLETED","conclusion":"SUCCESS","detailsUrl":"https://ci.example.org/2"}
            ]}
        }}}]});
        pr["comments"] = json!({"pageInfo":{"hasPreviousPage":false},"nodes":[
            {"author":{"login":"colleague"},"createdAt":"2026-12-15T10:00:00Z","body":"hi","url":"https://ci.example.org/\u{202e}a\nb"}
        ]});
        pr["reviewThreads"] = json!({"pageInfo":{"hasNextPage":false},"nodes":[
            {"path":raw_path,"line":1,"originalLine":1,"isResolved":false,"isOutdated":false,
             "comments":{"pageInfo":{"hasNextPage":false},"nodes":[]}},
            {"path":"p".repeat(1025),"line":2,"originalLine":2,"isResolved":false,"isOutdated":false,
             "comments":{"pageInfo":{"hasNextPage":false},"nodes":[]}}
        ]});
        write(&f, &pr);
        fs::write(
            f.bin.join("files_json"),
            json!([
                {"filename":raw_path,"status":"modified","patch":"ok"},
                {"filename":"d".repeat(1025),"status":"modified","patch":"ok"}
            ])
            .to_string(),
        )
        .unwrap();

        let req = json!({
            "epoch": f.storage.journal_epoch().unwrap(),
            "repo": "Acme/App",
            "number": 7,
            "head": pr["headRefOid"]
        });
        let get = |q| api.call("desktop-personal", None, Some(q));

        // Detail: names/branches/paths passed verbatim; long check/thread dropped with partial; bad links nulled.
        let view = get(req.clone()).await.unwrap();
        assert_eq!(view["state"], "ok", "{view}");
        assert_eq!(view["detail"]["branch"], raw_branch);
        assert_eq!(
            view["detail"]["checks"]["items"].as_array().unwrap().len(),
            1
        );
        assert_eq!(view["detail"]["checks"]["items"][0]["name"], raw_check);
        assert!(view["detail"]["checks"]["items"][0]["url"].is_null());
        assert_eq!(view["detail"]["checks"]["partial"], true);
        assert!(view["detail"]["checks"]["summary"].is_null());
        assert!(view["detail"]["comments"]["items"][0]["url"].is_null());
        assert_eq!(view["detail"]["threads"].as_array().unwrap().len(), 1);
        assert_eq!(view["detail"]["threads"][0]["path"], raw_path);
        assert_eq!(view["detail"]["partial"], true);

        // Files: long path cut with partial: true, sibling kept intact and verbatim.
        let mut files_req = req.clone();
        files_req["files"] = json!(1);
        files_req["base"] = pr["baseRefOid"].clone();
        let page = get(files_req).await.unwrap();
        assert_eq!(page["state"], "ok", "{page}");
        assert_eq!(page["files"].as_array().unwrap().len(), 2);
        assert_eq!(page["files"][0]["path"], raw_path);
        assert_eq!(page["files"][0]["partial"], false);
        assert_eq!(page["files"][1]["path"].as_str().unwrap().len(), 1024);
        assert_eq!(page["files"][1]["partial"], true);

        // Colleague branch > 512 bytes -> unavailable.
        let mut bad_branch = pr.clone();
        bad_branch["headRefName"] = json!("b".repeat(513));
        write(&f, &bad_branch);
        assert_eq!(get(req.clone()).await.unwrap()["state"], "unavailable");

        // Colleague author > 256 bytes -> unavailable.
        let mut bad_author = pr;
        bad_author["author"] = json!({"login": "a".repeat(257)});
        write(&f, &bad_author);
        assert_eq!(get(req).await.unwrap()["state"], "unavailable");
    });
}

#[test]
fn requested_colleague_pull_guards_revisions_errors_identity_and_body_partial() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let mut pr = read(&f);
        pr["author"] = json!({"login": "colleague"});
        pr["baseRefName"] = json!("main");
        pr["changedFiles"] = json!(2);
        pr["reviewRequests"] = json!({
            "pageInfo": { "hasNextPage": false },
            "nodes": [{ "requestedReviewer": { "__typename": "User", "login": "owner" } }]
        });
        pr["comments"] = json!({"pageInfo":{"hasPreviousPage":false},"nodes":[]});
        pr["reviewThreads"] = json!({"pageInfo":{"hasNextPage":false},"nodes":[]});
        write(&f, &pr);

        let epoch = f.storage.journal_epoch().unwrap();
        let head = pr["headRefOid"].clone();
        let base = pr["baseRefOid"].clone();
        let other = json!("c".repeat(40));
        let get = |q| api.call("desktop-personal", None, Some(q));
        let base_req = json!({
            "epoch": epoch,
            "repo": "Acme/App",
            "number": 7,
            "head": head,
        });

        // Asked head mismatch -> changed without detail/files.
        let mut bad_head = base_req.clone();
        bad_head["head"] = other.clone();
        let v = get(bad_head.clone()).await.unwrap();
        assert_eq!(v["state"], "changed");
        assert!(v.get("detail").is_none());
        bad_head["files"] = json!(1);
        bad_head["base"] = base.clone();
        let v = get(bad_head).await.unwrap();
        assert_eq!(v["state"], "changed");
        assert!(v.get("files").is_none());

        // Asked base mismatch -> changed without detail/files.
        let mut bad_base = base_req.clone();
        bad_base["base"] = other;
        let v = get(bad_base.clone()).await.unwrap();
        assert_eq!(v["state"], "changed");
        assert!(v.get("detail").is_none());
        bad_base["files"] = json!(1);
        let v = get(bad_base).await.unwrap();
        assert_eq!(v["state"], "changed");
        assert!(v.get("files").is_none());

        // Base changed between pre-check and post-check during files -> changed without files.
        let mut files_req = base_req.clone();
        files_req["files"] = json!(1);
        files_req["base"] = base.clone();
        fs::write(f.bin.join("base_on_files"), "").unwrap();
        let v = get(files_req.clone()).await.unwrap();
        assert_eq!(v["state"], "changed", "{v}");
        assert!(v.get("files").is_none());
        fs::remove_file(f.bin.join("base_on_files")).unwrap();
        write(&f, &pr);

        // PR id changed between pre-check and post-check during files -> changed without files.
        fs::write(f.bin.join("id_on_files"), "").unwrap();
        let v = get(files_req).await.unwrap();
        assert_eq!(v["state"], "changed", "{v}");
        assert!(v.get("files").is_none());
        fs::remove_file(f.bin.join("id_on_files")).unwrap();
        write(&f, &pr);

        // GraphQL response carrying BOTH valid data AND errors -> unavailable.
        fs::write(f.bin.join("graphql_error_with_data"), "").unwrap();
        assert_eq!(get(base_req.clone()).await.unwrap()["state"], "unavailable");
        fs::remove_file(f.bin.join("graphql_error_with_data")).unwrap();

        // Wrong PR number in GraphQL response -> unavailable.
        let mut wrong_num = pr.clone();
        wrong_num["number"] = json!(8);
        write(&f, &wrong_num);
        assert_eq!(get(base_req.clone()).await.unwrap()["state"], "unavailable");
        write(&f, &pr);

        // Wrong repository nameWithOwner in GraphQL response -> unavailable.
        fs::write(f.bin.join("wrong_repo"), "").unwrap();
        assert_eq!(get(base_req.clone()).await.unwrap()["state"], "unavailable");
        fs::remove_file(f.bin.join("wrong_repo")).unwrap();

        // Cut colleague body ALONE sets detail.partial = true (threads and comments are clean).
        let mut cut = pr;
        cut["body"] = json!("😀".repeat(65_537));
        write(&f, &cut);
        let v = get(base_req).await.unwrap();
        assert_eq!(v["state"], "ok", "{v}");
        assert_eq!(
            v["detail"]["body"].as_str().unwrap().chars().count(),
            65_536
        );
        assert_eq!(v["detail"]["partial"], true);
    });
}

/// Attaches a status check rollup to `pr` for its current head commit.
fn set_checks(pr: &mut Value, nodes: Value, has_next: bool) {
    let head = pr["headRefOid"].clone();
    pr["commits"] = json!({"nodes": [{"commit": {
        "oid": head,
        "statusCheckRollup": {
            "state": "FAILURE",
            "contexts": {
                "pageInfo": { "hasNextPage": has_next, "endCursor": has_next.then_some("c1") },
                "nodes": nodes,
            }
        }
    }}]});
}

fn actions_check(id: i64, name: &str, conclusion: &str) -> Value {
    json!({
        "__typename": "CheckRun",
        "databaseId": id,
        "name": name,
        "status": "COMPLETED",
        "conclusion": conclusion,
        "detailsUrl": format!("https://github.com/acme/app/actions/runs/10/job/{id}"),
        "checkSuite": {
            "app": { "slug": "github-actions" },
            "workflowRun": { "databaseId": 10 }
        }
    })
}

fn check_log_req(f: &Fake, pr: &Value, name: &str) -> Value {
    json!({
        "epoch": f.storage.journal_epoch().unwrap(),
        "repo": "Acme/App",
        "number": 7,
        "head": pr["headRefOid"],
        "check": name,
    })
}

#[test]
fn check_log_refused_for_unauthorized_or_non_failed_check() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let get = |q| api.call("desktop-personal", None, Some(q));

        let mut pr = read(&f);
        set_checks(
            &mut pr,
            json!([
                actions_check(401, "tests", "FAILURE"),
                actions_check(402, "lint", "SUCCESS"),
            ]),
            false,
        );
        write(&f, &pr);

        let passing = get(check_log_req(&f, &pr, "lint")).await.unwrap();
        assert_eq!(passing["state"], "refused", "{passing}");
        assert!(passing.get("log").is_none());

        let missing = get(check_log_req(&f, &pr, "unknown")).await.unwrap();
        assert_eq!(missing["state"], "refused", "{missing}");

        pr["author"] = json!({"login": "colleague"});
        pr["reviewRequests"] = json!({ "pageInfo": { "hasNextPage": false }, "nodes": [] });
        write(&f, &pr);
        assert_eq!(
            get(check_log_req(&f, &pr, "tests")).await.unwrap()["state"],
            "refused"
        );

        pr["reviewRequests"] = json!({
            "pageInfo": { "hasNextPage": false },
            "nodes": [{ "requestedReviewer": { "__typename": "Team", "slug": "platform" } }]
        });
        write(&f, &pr);
        assert_eq!(
            get(check_log_req(&f, &pr, "tests")).await.unwrap()["state"],
            "refused"
        );

        pr["reviewRequests"] = json!({
            "pageInfo": { "hasNextPage": false },
            "nodes": [{ "requestedReviewer": { "__typename": "User", "login": "owner" } }]
        });
        pr["isDraft"] = json!(true);
        write(&f, &pr);
        assert_eq!(
            get(check_log_req(&f, &pr, "tests")).await.unwrap()["state"],
            "refused"
        );

        pr["isDraft"] = json!(false);
        write(&f, &pr);
        fs::write(f.bin.join("withdraw_on_log"), "").unwrap();
        let mid = get(check_log_req(&f, &pr, "tests")).await.unwrap();
        assert_eq!(mid["state"], "refused", "{mid}");
        assert!(mid.get("log").is_none());
    });
}

#[test]
fn check_log_changed_when_head_or_base_moves() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let get = |q| api.call("desktop-personal", None, Some(q));

        let mut pr = read(&f);
        set_checks(
            &mut pr,
            json!([actions_check(401, "tests", "FAILURE")]),
            false,
        );
        write(&f, &pr);

        let mut moved_head = check_log_req(&f, &pr, "tests");
        moved_head["head"] = json!("c".repeat(40));
        let v = get(moved_head).await.unwrap();
        assert_eq!(v["state"], "changed", "{v}");
        assert!(v.get("log").is_none());

        let mut moved_base = check_log_req(&f, &pr, "tests");
        moved_base["base"] = json!("c".repeat(40));
        let v = get(moved_base).await.unwrap();
        assert_eq!(v["state"], "changed", "{v}");

        fs::write(
            f.bin.join("job_401"),
            json!({
                "id": 401,
                "head_sha": "d".repeat(40),
                "status": "completed",
                "conclusion": "failure",
                "name": "tests",
                "steps": []
            })
            .to_string(),
        )
        .unwrap();
        let v = get(check_log_req(&f, &pr, "tests")).await.unwrap();
        assert_eq!(v["state"], "changed", "{v}");
        fs::remove_file(f.bin.join("job_401")).unwrap();

        fs::write(f.bin.join("push_on_log"), "").unwrap();
        let v = get(check_log_req(&f, &pr, "tests")).await.unwrap();
        assert_eq!(v["state"], "changed", "{v}");
        assert!(v.get("log").is_none());
    });
}

#[test]
fn check_log_unavailable_when_github_silent_or_log_expired() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let get = |q| api.call("desktop-personal", None, Some(q));

        let mut pr = read(&f);
        set_checks(
            &mut pr,
            json!([actions_check(401, "tests", "FAILURE")]),
            false,
        );
        write(&f, &pr);

        fs::write(f.bin.join("expired_log"), "").unwrap();
        assert_eq!(
            get(check_log_req(&f, &pr, "tests")).await.unwrap()["state"],
            "unavailable"
        );
        fs::remove_file(f.bin.join("expired_log")).unwrap();

        fs::write(f.bin.join("log_offline"), "").unwrap();
        assert_eq!(
            get(check_log_req(&f, &pr, "tests")).await.unwrap()["state"],
            "unavailable"
        );
        fs::remove_file(f.bin.join("log_offline")).unwrap();

        fs::write(f.bin.join("job_offline"), "").unwrap();
        assert_eq!(
            get(check_log_req(&f, &pr, "tests")).await.unwrap()["state"],
            "unavailable"
        );
        fs::remove_file(f.bin.join("job_offline")).unwrap();

        fs::write(f.bin.join("graphql_error"), "").unwrap();
        assert_eq!(
            get(check_log_req(&f, &pr, "tests")).await.unwrap()["state"],
            "unavailable"
        );
        fs::remove_file(f.bin.join("graphql_error")).unwrap();

        set_checks(&mut pr, json!([]), true);
        write(&f, &pr);
        assert_eq!(
            get(check_log_req(&f, &pr, "tests")).await.unwrap()["state"],
            "unavailable"
        );
    });
}

#[test]
fn check_log_non_actions_check_keeps_name_and_link_without_error() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let get = |q| api.call("desktop-personal", None, Some(q));

        let mut pr = read(&f);
        set_checks(
            &mut pr,
            json!([
                {
                    "__typename": "StatusContext",
                    "context": "ci/buildkite",
                    "state": "FAILURE",
                    "targetUrl": "https://buildkite.example.org/builds/42"
                },
                {
                    "__typename": "CheckRun",
                    "databaseId": 555,
                    "name": "Vercel",
                    "status": "COMPLETED",
                    "conclusion": "FAILURE",
                    "detailsUrl": "javascript:alert(1)",
                    "checkSuite": { "app": { "slug": "vercel" }, "workflowRun": null }
                }
            ]),
            false,
        );
        write(&f, &pr);

        let status_ctx = get(check_log_req(&f, &pr, "ci/buildkite")).await.unwrap();
        assert_eq!(status_ctx["state"], "ok", "{status_ctx}");
        assert_eq!(status_ctx["log"]["actions"], false);
        assert_eq!(status_ctx["log"]["name"], "ci/buildkite");
        assert_eq!(status_ctx["log"]["status"], "FAILURE");
        assert_eq!(
            status_ctx["log"]["url"],
            "https://buildkite.example.org/builds/42"
        );
        assert_eq!(status_ctx["log"]["lines"], json!([]));
        assert_eq!(status_ctx["log"]["truncated"], false);

        let third_party = get(check_log_req(&f, &pr, "Vercel")).await.unwrap();
        assert_eq!(third_party["state"], "ok", "{third_party}");
        assert_eq!(third_party["log"]["actions"], false);
        assert_eq!(third_party["log"]["name"], "Vercel");
        assert!(third_party["log"]["url"].is_null());

        let log = fs::read_to_string(f.bin.join("calls")).unwrap();
        assert!(!log.contains("actions/jobs/"), "unexpected job call: {log}");
    });
}

#[test]
fn check_log_late_spanning_and_over_32mib_downloads() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let get = |q| api.call("desktop-personal", None, Some(q));

        let mut pr = read(&f);
        set_checks(
            &mut pr,
            json!([actions_check(401, "tests", "FAILURE")]),
            false,
        );
        write(&f, &pr);

        fs::write(f.bin.join("log_late_step"), "").unwrap();
        let late = get(check_log_req(&f, &pr, "tests")).await.unwrap();
        assert_eq!(late["state"], "ok", "{late}");
        assert_eq!(
            late["log"]["lines"],
            json!(["late step context", "##[error]late failure"])
        );
        assert_eq!(late["log"]["truncated"], false);
        fs::remove_file(f.bin.join("log_late_step")).unwrap();

        fs::write(f.bin.join("log_spanning_2mib"), "").unwrap();
        let span = get(check_log_req(&f, &pr, "tests")).await.unwrap();
        assert_eq!(span["state"], "ok", "{span}");
        let lines = span["log"]["lines"].as_array().unwrap();
        assert!(lines.len() <= 120);
        assert_eq!(lines.last().unwrap(), "##[error]spanning failure");
        assert_eq!(span["log"]["truncated"], true);
        let joined = lines
            .iter()
            .map(|l| l.as_str().unwrap())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined.len() <= 16 * 1024);
        fs::remove_file(f.bin.join("log_spanning_2mib")).unwrap();

        fs::write(f.bin.join("log_over_32mib"), "").unwrap();
        let over = get(check_log_req(&f, &pr, "tests")).await.unwrap();
        assert_eq!(over["state"], "unavailable", "{over}");
        assert!(over.get("log").is_none());
    });
}

#[test]
fn check_log_same_second_next_step_keeps_truncated_false_and_excludes_next_error() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let get = |q| api.call("desktop-personal", None, Some(q));

        let mut pr = read(&f);
        set_checks(
            &mut pr,
            json!([actions_check(401, "tests", "FAILURE")]),
            false,
        );
        write(&f, &pr);

        fs::write(
            f.bin.join("job_401"),
            json!({
                "id": 401,
                "head_sha": pr["headRefOid"],
                "status": "completed",
                "conclusion": "failure",
                "name": "tests",
                "html_url": "https://github.com/acme/app/actions/runs/10/job/401",
                "steps": [
                    {
                        "name": "Pair, read, decide, revoke",
                        "status": "completed",
                        "conclusion": "failure",
                        "number": 1,
                        "started_at": "2026-12-15T10:00:10Z",
                        "completed_at": "2026-12-15T10:00:20Z"
                    },
                    {
                        "name": "Upload artifact",
                        "status": "completed",
                        "conclusion": "failure",
                        "number": 2,
                        "started_at": "2026-12-15T10:00:20Z",
                        "completed_at": "2026-12-15T10:00:21Z"
                    }
                ]
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            f.bin.join("log_401"),
            concat!(
                "2026-12-15T10:00:10.100Z ##[group]Run chmod +x test.sh\n",
                "2026-12-15T10:00:15.000Z assertion failed\n",
                "2026-12-15T10:00:20.100Z ##[error]Process completed with exit code 1.\n",
                "2026-12-15T10:00:20.200Z ##[group]Run actions/upload-artifact@v4\n",
                "2026-12-15T10:00:20.300Z ##[error]No files were found\n",
            ),
        )
        .unwrap();

        let v = get(check_log_req(&f, &pr, "tests")).await.unwrap();
        assert_eq!(v["state"], "ok", "{v}");
        assert_eq!(
            v["log"]["lines"],
            json!([
                "##[group]Run chmod +x test.sh",
                "assertion failed",
                "##[error]Process completed with exit code 1."
            ])
        );
        assert_eq!(v["log"]["truncated"], false);
    });
}

#[test]
fn check_log_consecutive_same_name_steps_keep_real_error_and_mark_ambiguous() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let get = |q| api.call("desktop-personal", None, Some(q));

        let mut pr = read(&f);
        set_checks(
            &mut pr,
            json!([actions_check(401, "tests", "FAILURE")]),
            false,
        );
        write(&f, &pr);

        fs::write(
            f.bin.join("job_401"),
            json!({
                "id": 401,
                "head_sha": pr["headRefOid"],
                "status": "completed",
                "conclusion": "failure",
                "name": "tests",
                "html_url": "https://github.com/acme/app/actions/runs/10/job/401",
                "steps": [
                    {
                        "name": "Checkout",
                        "status": "completed",
                        "conclusion": "success",
                        "number": 1,
                        "started_at": "2026-12-15T10:00:08Z",
                        "completed_at": "2026-12-15T10:00:10Z"
                    },
                    {
                        "name": "Run actions/cache@v4",
                        "status": "completed",
                        "conclusion": "failure",
                        "number": 2,
                        "started_at": "2026-12-15T10:00:10Z",
                        "completed_at": "2026-12-15T10:00:12Z"
                    },
                    {
                        "name": "Run actions/cache@v4",
                        "status": "completed",
                        "conclusion": "success",
                        "number": 3,
                        "started_at": "2026-12-15T10:00:12Z",
                        "completed_at": "2026-12-15T10:00:14Z"
                    }
                ]
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            f.bin.join("log_401"),
            concat!(
                "2026-12-15T10:00:10.050Z checkout tail\n",
                "2026-12-15T10:00:10.100Z ##[group]Run actions/cache@v4\n",
                "2026-12-15T10:00:11.000Z cache restore failed\n",
                "2026-12-15T10:00:12.100Z ##[error]Cache failed\n",
                "2026-12-15T10:00:12.200Z ##[group]Run actions/cache@v4\n",
                "2026-12-15T10:00:13.000Z second cache ok\n",
            ),
        )
        .unwrap();

        let v = get(check_log_req(&f, &pr, "tests")).await.unwrap();
        assert_eq!(v["state"], "ok", "{v}");
        let lines = v["log"]["lines"].as_array().unwrap();
        assert_eq!(lines.last().unwrap(), "##[error]Cache failed");
        assert_eq!(v["log"]["truncated"], true);

        fs::write(
            f.bin.join("job_401"),
            json!({
                "id": 401,
                "head_sha": pr["headRefOid"],
                "status": "completed",
                "conclusion": "failure",
                "name": "tests",
                "html_url": "https://github.com/acme/app/actions/runs/10/job/401",
                "steps": [
                    {
                        "name": "Run actions/cache@v4",
                        "status": "completed",
                        "conclusion": "failure",
                        "number": 2,
                        "started_at": "2026-12-15T10:00:10Z",
                        "completed_at": "2026-12-15T10:00:12Z"
                    },
                    {
                        "name": "Run actions/cache@v4",
                        "status": "completed",
                        "conclusion": "success",
                        "number": 3,
                        "started_at": "2026-12-15T10:00:15Z",
                        "completed_at": "2026-12-15T10:00:18Z"
                    }
                ]
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            f.bin.join("log_401"),
            concat!(
                "2026-12-15T10:00:10.100Z ##[group]Run actions/cache@v4\n",
                "2026-12-15T10:00:11.000Z cache restore failed\n",
                "2026-12-15T10:00:12.100Z ##[error]Cache failed\n",
                "2026-12-15T10:00:15.200Z ##[group]Run actions/cache@v4\n",
                "2026-12-15T10:00:16.000Z second cache ok\n",
            ),
        )
        .unwrap();

        let separated = get(check_log_req(&f, &pr, "tests")).await.unwrap();
        assert_eq!(separated["state"], "ok", "{separated}");
        assert_eq!(
            separated["log"]["lines"],
            json!([
                "##[group]Run actions/cache@v4",
                "cache restore failed",
                "##[error]Cache failed"
            ])
        );
        assert_eq!(separated["log"]["truncated"], false);
    });
}

#[test]
fn check_log_selects_from_last_error_or_tail_when_no_error() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let get = |q| api.call("desktop-personal", None, Some(q));

        let mut pr = read(&f);
        set_checks(
            &mut pr,
            json!([actions_check(401, "tests", "FAILURE")]),
            false,
        );
        write(&f, &pr);

        let with_errors = concat!(
            "2026-12-15T10:00:01.0000000Z setup line\n",
            "2026-12-15T10:00:11.0000000Z step start\n",
            "2026-12-15T10:00:12.0000000Z ##[error]first warning\n",
            "2026-12-15T10:00:13.0000000Z assertion failed at foo.rs:42\n",
            "2026-12-15T10:00:14.0000000Z ##[error]Process completed with exit code 101.\n",
            "2026-12-15T10:00:15.0000000Z trailing noise inside step\n",
            "2026-12-15T10:00:26.0000000Z post checkout cleanup\n",
        );
        fs::write(f.bin.join("log_401"), with_errors).unwrap();

        let v = get(check_log_req(&f, &pr, "tests")).await.unwrap();
        assert_eq!(v["state"], "ok", "{v}");
        assert_eq!(v["log"]["step"], "Run tests");
        assert_eq!(
            v["log"]["lines"],
            json!([
                "step start",
                "##[error]first warning",
                "assertion failed at foo.rs:42",
                "##[error]Process completed with exit code 101."
            ])
        );
        assert_eq!(v["log"]["truncated"], true);

        let mut without_error = String::new();
        for i in 1..=150 {
            without_error.push_str(&format!("2026-12-15T10:00:15.0000000Z output line {i}\n"));
        }
        without_error.push_str("2026-12-15T10:00:26.0000000Z post checkout cleanup\n");
        fs::write(f.bin.join("log_401"), without_error).unwrap();

        let tail = get(check_log_req(&f, &pr, "tests")).await.unwrap();
        assert_eq!(tail["state"], "ok", "{tail}");
        let lines = tail["log"]["lines"].as_array().unwrap();
        assert_eq!(lines.len(), 120);
        assert_eq!(lines[0], "output line 31");
        assert_eq!(lines[119], "output line 150");
        assert_eq!(tail["log"]["truncated"], true);
    });
}

#[test]
fn check_log_sanitizes_ansi_controls_timestamps_bidi_and_invalid_utf8() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let get = |q| api.call("desktop-personal", None, Some(q));

        let mut pr = read(&f);
        set_checks(
            &mut pr,
            json!([actions_check(401, "tests", "FAILURE")]),
            false,
        );
        write(&f, &pr);

        let mut raw = Vec::new();
        raw.extend_from_slice(b"\xef\xbb\xbf");
        raw.extend_from_slice(
            b"2026-12-15T10:00:12.1234567Z \x1b[31mred\x1b[0m \x1b]8;;https://ex.test\x07link\x1b]8;;\x07 \x00\x07\x08\x7f\tindented\r\n",
        );
        raw.extend_from_slice(
            "2026-12-15T10:00:13.0000000Z bidi \u{202e}spoof\u{2066}end\n".as_bytes(),
        );
        raw.extend_from_slice(b"2026-12-15T10:00:14.0000000Z invalid ");
        raw.extend_from_slice(&[0xff, 0xfe, b' ', b'o', b'k', b'\n']);
        raw.extend_from_slice(b"2026-12-15T10:00:15.0000000Z ");
        raw.extend_from_slice(&vec![b'x'; 700]);
        raw.push(b'\n');
        raw.extend_from_slice(
            b"2026-12-15T10:00:16.0000000Z ##[error]UNMASKED_SECRET_TOKEN_12345\n",
        );
        fs::write(f.bin.join("log_raw_401"), &raw).unwrap();

        let v = get(check_log_req(&f, &pr, "tests")).await.unwrap();
        assert_eq!(v["state"], "ok", "{v}");
        let lines = v["log"]["lines"].as_array().unwrap();
        assert_eq!(lines[0], "red link     indented");
        assert_eq!(lines[1], "bidi [U+202E]spoof[U+2066]end");
        assert_eq!(lines[2], "invalid \u{fffd}\u{fffd} ok");
        assert_eq!(lines[3].as_str().unwrap().len(), 512);
        assert_eq!(lines[4], "##[error]UNMASKED_SECRET_TOKEN_12345");
        assert_eq!(v["log"]["truncated"], true);
        for line in lines {
            let text = line.as_str().unwrap();
            assert!(
                !text.chars().any(char::is_control),
                "control char in {text:?}"
            );
        }

        let needle = b"UNMASKED_SECRET_TOKEN_12345";
        for entry in fs::read_dir(f._dir.path()).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() {
                let bytes = fs::read(&path).unwrap();
                assert!(
                    !bytes.windows(needle.len()).any(|w| w == needle),
                    "check log secret leaked into {}",
                    path.display()
                );
            }
        }
        assert!(
            !f.log
                .borrow()
                .iter()
                .any(|line| line.contains("UNMASKED_SECRET_TOKEN_12345")),
            "check log secret must never reach daemon log"
        );
    });
}

#[test]
fn check_log_picks_first_failed_step_when_several_steps_fail() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let get = |q| api.call("desktop-personal", None, Some(q));

        let mut pr = read(&f);
        set_checks(
            &mut pr,
            json!([actions_check(401, "tests", "FAILURE")]),
            false,
        );
        write(&f, &pr);

        fs::write(
            f.bin.join("job_401"),
            json!({
                "id": 401,
                "head_sha": pr["headRefOid"],
                "status": "completed",
                "conclusion": "failure",
                "name": "tests",
                "html_url": "https://github.com/acme/app/actions/runs/10/job/401",
                "steps": [
                    {
                        "name": "Checkout",
                        "status": "completed",
                        "conclusion": "success",
                        "number": 1,
                        "started_at": "2026-12-15T10:00:00Z",
                        "completed_at": "2026-12-15T10:00:05Z"
                    },
                    {
                        "name": "Run unit tests",
                        "status": "completed",
                        "conclusion": "failure",
                        "number": 2,
                        "started_at": "2026-12-15T10:00:10Z",
                        "completed_at": "2026-12-15T10:00:20Z"
                    },
                    {
                        "name": "Upload coverage",
                        "status": "completed",
                        "conclusion": "failure",
                        "number": 3,
                        "started_at": "2026-12-15T10:00:25Z",
                        "completed_at": "2026-12-15T10:00:30Z"
                    }
                ]
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            f.bin.join("log_401"),
            concat!(
                "2026-12-15T10:00:02.0000000Z checked out\n",
                "2026-12-15T10:00:15.0000000Z unit test failed\n",
                "2026-12-15T10:00:18.0000000Z ##[error]cargo test exited 101\n",
                "2026-12-15T10:00:27.0000000Z coverage file missing\n",
                "2026-12-15T10:00:28.0000000Z ##[error]upload failed\n",
            ),
        )
        .unwrap();

        let v = get(check_log_req(&f, &pr, "tests")).await.unwrap();
        assert_eq!(v["state"], "ok", "{v}");
        assert_eq!(v["log"]["step"], "Run unit tests");
        assert_eq!(
            v["log"]["failedSteps"],
            json!(["Run unit tests", "Upload coverage"])
        );
        assert_eq!(
            v["log"]["lines"],
            json!(["unit test failed", "##[error]cargo test exited 101"])
        );
        assert_eq!(v["log"]["truncated"], false);
    });
}

#[test]
fn check_log_allows_order_and_requested_colleague_private_prs() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let get = |q| api.call("desktop-personal", None, Some(q));

        let mut pr = read(&f);
        pr["author"] = json!({"login": "colleague"});
        pr["reviewRequests"] = json!({
            "pageInfo": { "hasNextPage": false },
            "nodes": [{ "requestedReviewer": { "__typename": "User", "login": "owner" } }]
        });
        set_checks(
            &mut pr,
            json!([actions_check(401, "tests", "FAILURE")]),
            false,
        );
        write(&f, &pr);

        let colleague = get(check_log_req(&f, &pr, "tests")).await.unwrap();
        assert_eq!(colleague["state"], "ok", "{colleague}");
        assert_eq!(colleague["log"]["actions"], true);

        pr["author"] = json!({"login": "fleet-bot"});
        pr["isDraft"] = json!(true);
        pr["reviewRequests"] = json!({ "pageInfo": { "hasNextPage": false }, "nodes": [] });
        write(&f, &pr);
        assert_eq!(
            get(check_log_req(&f, &pr, "tests")).await.unwrap()["state"],
            "refused"
        );

        let thread = NewThread {
            id: "t-order-check".into(),
            project: "app".into(),
            slug: "order-check".into(),
            repo: Some(f._dir.path().to_string_lossy().into()),
            dir: f._dir.path().to_string_lossy().into(),
            task: "order check".into(),
            created_by: "owner".into(),
            kind: None,
            parent: None,
            harness: None,
            profile: None,
            model: None,
            effort: None,
            done_when: None,
        };
        let order = NewOrder {
            id: "o-check-1".into(),
            request: "req-check-1".into(),
            tier: "standard".into(),
            recipe: "{}".into(),
            recipe_digest: "d".into(),
            expectations: serde_json::Map::new(),
        };
        f.storage.record_order_thread(&thread, &order).unwrap();
        let saved = f.storage.order("o-check-1").unwrap().unwrap();
        let seen = json!({
            "number": 7,
            "url": "https://github.com/Acme/App/pull/7",
            "head": pr["headRefOid"]
        })
        .to_string();
        f.storage
            .observe_order(&saved, OrderPhase::Checking, Some(&seen), &json!({}))
            .unwrap();

        let order_view = get(check_log_req(&f, &pr, "tests")).await.unwrap();
        assert_eq!(order_view["state"], "ok", "{order_view}");
        assert_eq!(order_view["log"]["actions"], true);
    });
}

#[test]
fn check_log_asks_rest_nothing_before_the_time_github_gave() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let get = |q| api.call("desktop-personal", None, Some(q));
        let mut pr = read(&f);
        set_checks(
            &mut pr,
            json!([
                actions_check(401, "tests", "FAILURE"),
                actions_check(402, "lint", "FAILURE"),
            ]),
            false,
        );
        write(&f, &pr);

        // The time comes while the job of the other log is read: its download waits too.
        fs::write(f.bin.join("job_held_401"), "").unwrap();
        fs::write(f.bin.join("job_out_402"), "").unwrap();
        let held = get(check_log_req(&f, &pr, "tests"));
        let out = async {
            let asked = async {
                while !f.bin.join("calls").exists() || calls(&f, "actions/jobs/401") == 0 {
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            };
            let limit = std::time::Duration::from_secs(20);
            let asked = tokio::time::timeout(limit, asked).await;
            let out = get(check_log_req(&f, &pr, "lint")).await;
            fs::write(f.bin.join("job_goes_on"), "").unwrap();
            asked.expect("the job was asked");
            out
        };
        let (held, out) = tokio::join!(held, out);
        assert_eq!(out.unwrap()["state"], "unavailable");
        assert_eq!(held.unwrap()["state"], "unavailable");
        assert_eq!(calls(&f, "actions/jobs/401/logs"), 0);

        // GitHub is back before that time: REST is not asked, GraphQL is.
        fs::remove_file(f.bin.join("job_out_402")).unwrap();
        let graph = calls(&f, "api graphql");
        let again = get(check_log_req(&f, &pr, "lint")).await.unwrap();
        assert_eq!(again["state"], "unavailable", "{again}");
        assert_eq!(calls(&f, "actions/jobs/402"), 1);
        assert!(calls(&f, "api graphql") > graph);
    });
}

#[test]
fn check_log_keeps_the_time_that_came_with_a_failed_download() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let get = |q| api.call("desktop-personal", None, Some(q));
        let mut pr = read(&f);
        let checks = json!([actions_check(401, "tests", "FAILURE")]);
        set_checks(&mut pr, checks, false);
        write(&f, &pr);

        fs::write(f.bin.join("log_out"), "").unwrap();
        let out = get(check_log_req(&f, &pr, "tests")).await.unwrap();
        assert_eq!(out["state"], "unavailable", "{out}");
        fs::remove_file(f.bin.join("log_out")).unwrap();
        let again = get(check_log_req(&f, &pr, "tests")).await.unwrap();
        assert_eq!(again["state"], "unavailable", "{again}");
        // The job and its log, once each: nothing since GitHub gave a time.
        assert_eq!(calls(&f, "actions/jobs/401"), 1);
        assert_eq!(calls(&f, "actions/jobs/401/logs"), 1);
    });
}

#[test]
fn check_log_retries_without_escape_flag_on_older_gh() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let recorder = fleet::health::Recorder::new(Rc::new(|_| {}), Rc::new(|| 0));
        f.storage.set_health_recorder(recorder).unwrap();
        let get = |q| api.call("desktop-personal", None, Some(q));

        let mut pr = read(&f);
        set_checks(
            &mut pr,
            json!([actions_check(401, "tests", "FAILURE")]),
            false,
        );
        write(&f, &pr);

        fs::write(f.bin.join("old_gh"), "").unwrap();
        let v = get(check_log_req(&f, &pr, "tests")).await.unwrap();
        assert_eq!(v["state"], "ok", "{v}");
        assert_eq!(
            v["log"]["lines"],
            json!([
                "test failed",
                "##[error]Process completed with exit code 1."
            ])
        );
        assert_eq!(calls(&f, "actions/jobs/401/logs"), 2);
        let (metrics, _) = f
            .storage
            .metrics("1970-01-01T00:00:00.000Z", "1970-01-01T00:00:00.001Z")
            .unwrap();
        assert_eq!(metrics["health"]["command"]["gh"]["failed"], 0, "{metrics}");

        fs::remove_file(f.bin.join("old_gh")).unwrap();
        fs::write(f.bin.join("expired_log"), "").unwrap();
        let expired = get(check_log_req(&f, &pr, "tests")).await.unwrap();
        assert_eq!(expired["state"], "unavailable", "{expired}");
        assert_eq!(calls(&f, "actions/jobs/401/logs"), 3);
    });
}

#[test]
fn check_log_github_actions_non_job_check_keeps_name_and_link() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let get = |q| api.call("desktop-personal", None, Some(q));

        let mut pr = read(&f);
        set_checks(
            &mut pr,
            json!([
                {
                    "__typename": "CheckRun",
                    "databaseId": 777,
                    "name": "junit-report",
                    "status": "COMPLETED",
                    "conclusion": "FAILURE",
                    "detailsUrl": "https://github.com/acme/app/runs/777",
                    "checkSuite": {
                        "app": { "slug": "github-actions" },
                        "workflowRun": { "databaseId": 10 }
                    }
                },
                {
                    "__typename": "CheckRun",
                    "databaseId": 778,
                    "name": "mismatched-job",
                    "status": "COMPLETED",
                    "conclusion": "FAILURE",
                    "detailsUrl": "https://github.com/acme/app/actions/runs/10/job/999",
                    "checkSuite": {
                        "app": { "slug": "github-actions" },
                        "workflowRun": { "databaseId": 10 }
                    }
                }
            ]),
            false,
        );
        write(&f, &pr);

        let report = get(check_log_req(&f, &pr, "junit-report")).await.unwrap();
        assert_eq!(report["state"], "ok", "{report}");
        assert_eq!(report["log"]["actions"], false);
        assert_eq!(report["log"]["name"], "junit-report");
        assert_eq!(report["log"]["url"], "https://github.com/acme/app/runs/777");
        assert_eq!(report["log"]["lines"], json!([]));

        let mismatched = get(check_log_req(&f, &pr, "mismatched-job")).await.unwrap();
        assert_eq!(mismatched["state"], "ok", "{mismatched}");
        assert_eq!(mismatched["log"]["actions"], false);
        assert_eq!(
            mismatched["log"]["url"],
            "https://github.com/acme/app/actions/runs/10/job/999"
        );

        let log = fs::read_to_string(f.bin.join("calls")).unwrap();
        assert!(!log.contains("actions/jobs/"), "unexpected job call: {log}");
    });
}

#[test]
fn check_log_guards_order_repo_job_id_rollup_oid_base_and_latest_check() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let get = |q| api.call("desktop-personal", None, Some(q));

        let mut pr = read(&f);
        let head = pr["headRefOid"].clone();
        set_checks(
            &mut pr,
            json!([actions_check(401, "tests", "FAILURE")]),
            false,
        );
        pr["author"] = json!({"login": "fleet-bot"});
        pr["isDraft"] = json!(true);
        pr["reviewRequests"] = json!({ "pageInfo": { "hasNextPage": false }, "nodes": [] });
        write(&f, &pr);

        let thread = NewThread {
            id: "t-other-repo".into(),
            project: "other".into(),
            slug: "other-repo".into(),
            repo: Some(f._dir.path().to_string_lossy().into()),
            dir: f._dir.path().to_string_lossy().into(),
            task: "other repo order".into(),
            created_by: "owner".into(),
            kind: None,
            parent: None,
            harness: None,
            profile: None,
            model: None,
            effort: None,
            done_when: None,
        };
        let order = NewOrder {
            id: "o-other-repo".into(),
            request: "req-other-repo".into(),
            tier: "standard".into(),
            recipe: "{}".into(),
            recipe_digest: "d".into(),
            expectations: serde_json::Map::new(),
        };
        f.storage.record_order_thread(&thread, &order).unwrap();
        let saved = f.storage.order("o-other-repo").unwrap().unwrap();
        let seen = json!({
            "number": 7,
            "url": "https://github.com/other/repo/pull/7",
            "head": head
        })
        .to_string();
        f.storage
            .observe_order(&saved, OrderPhase::Checking, Some(&seen), &json!({}))
            .unwrap();
        assert_eq!(
            get(check_log_req(&f, &pr, "tests")).await.unwrap()["state"],
            "refused"
        );

        pr["author"] = json!({"login": "owner"});
        pr["isDraft"] = json!(false);
        write(&f, &pr);

        fs::write(
            f.bin.join("job_401"),
            json!({
                "id": 999,
                "head_sha": head,
                "status": "completed",
                "conclusion": "failure",
                "name": "tests",
                "steps": []
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(
            get(check_log_req(&f, &pr, "tests")).await.unwrap()["state"],
            "unavailable"
        );
        fs::remove_file(f.bin.join("job_401")).unwrap();

        let mut bad_rollup = pr.clone();
        bad_rollup["commits"]["nodes"][0]["commit"]["oid"] = json!("f".repeat(40));
        write(&f, &bad_rollup);
        assert_eq!(
            get(check_log_req(&f, &pr, "tests")).await.unwrap()["state"],
            "unavailable"
        );
        write(&f, &pr);

        fs::write(f.bin.join("base_on_log"), "").unwrap();
        let moved_base = get(check_log_req(&f, &pr, "tests")).await.unwrap();
        assert_eq!(moved_base["state"], "changed", "{moved_base}");
        assert!(moved_base.get("log").is_none());
        fs::remove_file(f.bin.join("base_on_log")).unwrap();
        write(&f, &pr);

        fs::write(
            f.bin.join("log_401"),
            "2026-12-15T10:00:15.0000000Z ##[error]older run\n",
        )
        .unwrap();
        fs::write(
            f.bin.join("log_409"),
            "2026-12-15T10:00:15.0000000Z ##[error]latest run\n",
        )
        .unwrap();

        set_checks(
            &mut pr,
            json!([
                actions_check(410, "tests", "SUCCESS"),
                actions_check(401, "tests", "FAILURE"),
            ]),
            false,
        );
        write(&f, &pr);
        let failed_only = get(check_log_req(&f, &pr, "tests")).await.unwrap();
        assert_eq!(failed_only["state"], "ok", "{failed_only}");
        assert_eq!(failed_only["log"]["lines"], json!(["##[error]older run"]));

        for pair in [
            json!([
                actions_check(401, "tests", "FAILURE"),
                actions_check(409, "tests", "FAILURE"),
            ]),
            json!([
                actions_check(409, "tests", "FAILURE"),
                actions_check(401, "tests", "FAILURE"),
            ]),
        ] {
            set_checks(&mut pr, pair, false);
            write(&f, &pr);
            let latest = get(check_log_req(&f, &pr, "tests")).await.unwrap();
            assert_eq!(latest["state"], "ok", "{latest}");
            assert_eq!(
                latest["log"]["url"],
                "https://github.com/acme/app/actions/runs/10/job/409"
            );
            assert_eq!(latest["log"]["lines"], json!(["##[error]latest run"]));
        }
    });
}
