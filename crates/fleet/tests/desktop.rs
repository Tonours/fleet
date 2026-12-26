//! Desktop reads over the real storage schema, with no external services.
mod common;
#[path = "common/fixtures.rs"]
mod fixtures;
#[path = "common/platform.rs"]
mod platform;

use common::temp_dir;
use fleet::daemon::desktop::{feed, reviews};
use fleet::storage::db::Storage;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

fn fixture() -> (tempfile::TempDir, Storage, Connection) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fleet.sqlite");
    let store = Storage::open(&path).unwrap();
    let raw = Connection::open(path).unwrap();
    (dir, store, raw)
}

#[test]
fn r02_pages_both_ways_and_detects_restores_and_retention() {
    let (_dir, store, raw) = fixture();
    let insert = |n| {
        raw.execute("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<?1) INSERT INTO journal (at,kind,thread,subject,text) SELECT '2026-01-01','wake','pruned',i,'Ready' FROM n", [n]).unwrap()
    };
    insert(1200);
    let read = |params: Value| feed(&store, Some(&params)).unwrap();
    let mut page = read(json!({}));
    let cursor = page["cursor"].clone();
    assert_eq!(cursor["seq"], 1200);
    let mut keys = vec![];
    while let Some(first) = page["events"][0]["seq"].as_i64() {
        assert_eq!(page["events"][0]["mission"], "thread:pruned");
        assert_eq!(page["events"][0]["incomplete"], true);
        let seqs = || {
            page["events"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e["seq"].as_i64().unwrap())
        };
        keys.extend(seqs().rev());
        if !page["older"].as_bool().unwrap() {
            break;
        }
        page = read(json!({"cursor":cursor,"before":first}));
    }
    assert_eq!(keys, (1..=1200).rev().collect::<Vec<_>>());
    insert(47);
    assert_eq!(
        read(json!({"cursor":cursor,"after":1200,"limit":10}))["last"],
        1210
    );
    assert_eq!(read(json!({"cursor":cursor,"after":1210}))["first"], 1211);
    raw.execute("DELETE FROM journal WHERE seq<=50", [])
        .unwrap();
    assert_eq!(
        read(json!({"cursor":cursor,"before":55}))["truncated"],
        true
    );
    raw.execute("UPDATE journal SET subject='restored' WHERE seq=1200", [])
        .unwrap();
    assert_eq!(read(json!({"cursor":cursor}))["reset"], true);
    let next = read(json!({}))["cursor"].clone();
    raw.execute("DELETE FROM journal", []).unwrap();
    let pruned = read(json!({"cursor":next}));
    assert_eq!(pruned["reset"], false);
    assert_eq!(pruned["truncated"], true);
    raw.execute("UPDATE journal_meta SET epoch='other'", [])
        .unwrap();
    assert_eq!(read(json!({"cursor":next}))["reset"], true);
    for bad in [
        json!({"limit":101}),
        json!({"limit":0}),
        json!({"after":2}),
        json!({"after":2,"before":4,"cursor":next}),
        json!({"space":"foo"}),
    ] {
        assert!(feed(&store, Some(&bad)).is_err());
    }
}

#[test]
fn r02_a_reset_does_not_read_the_threads_of_the_page_it_drops() {
    let (_dir, store, raw) = fixture();
    raw.execute_batch(
        "INSERT INTO threads (id,project,slug,dir,task,state,created_by,created_at,updated_at)
         VALUES ('bad','api','bad','/tmp',x'ff','working','owner','2026','2026');
         INSERT INTO journal (at,kind,thread,subject,text) VALUES
         ('2026','wake','bad','w','old'),('2026','wake','pruned','w','new');",
    )
    .unwrap();
    let mut cursor = feed(&store, Some(&json!({"limit":1}))).unwrap()["cursor"].clone();
    let old = |cursor: &Value| feed(&store, Some(&json!({"cursor":cursor,"before":2,"limit":1})));
    assert!(old(&cursor).is_err());
    cursor["epoch"] = json!("restored");
    let page = old(&cursor).unwrap();
    assert_eq!(page["reset"], true);
    assert_eq!(page["events"][0]["text"], "new");
}

#[test]
fn r04_history_keeps_old_retries_and_separates_proof_from_delivery() {
    let (_dir, store, raw) = fixture();
    for i in 1..=23 {
        raw.execute("INSERT INTO reviews (id,repo,number,head,url,title,state,seen_at,attempts,verdict) VALUES (?1,'A/repo',7,?1,'url','title','reviewed','2026-12-01',3,'approve')",[format!("head{i}")]).unwrap();
    }
    for (id, verdict, reaction) in [
        ("a", "approved", "unavailable"),
        ("b", "changes-requested", "done"),
        ("c", "approved", "pending"),
    ] {
        raw.execute("INSERT INTO slack_reviews (thread,channel,root_ts,request_ts,repo,number,head,reviewer,own,baseline_review,created_at,result,reaction) VALUES (?1,'ch','ts',?1,'a/repo',7,'old','user',0,0,'2026-01-01',?2,?3)",params![id,json!({"verdict":verdict,"summary":"private"}).to_string(),reaction]).unwrap();
    }
    let mut page = reviews(&store, Some(&json!({"limit":5}))).unwrap();
    let mut all = vec![];
    loop {
        assert_eq!(page["total"], 26);
        all.extend(page["items"].as_array().unwrap().iter().cloned());
        if page["next"].is_null() {
            break;
        }
        page = reviews(&store, Some(&json!({"limit":5,"before":page["next"]}))).unwrap();
    }
    assert_eq!(all.len(), 26);
    assert_eq!(all[0]["attempts"], 4);
    assert_eq!(all.iter().filter(|row| row["approved"] == true).count(), 1);
    assert_eq!(all[25]["delivery"], "unavailable");
    assert_eq!(all[25]["approved"], true);
    assert!(all[23]["verdict"].is_null());
    assert!(!json!(all).to_string().contains("private"));
}

#[test]
fn r02_links_outside_the_live_board_follow_tickets_and_orphans() {
    let (_dir, store, raw) = fixture();
    for (id, parent) in [("root", None), ("child", Some("root"))] {
        raw.execute("INSERT INTO threads (id,project,slug,dir,task,state,created_by,created_at,updated_at,parent) VALUES (?1,'api',?1,'/tmp','read','working','owner','2026','2026',?2)",params![id,parent]).unwrap();
    }
    raw.execute("INSERT INTO journal (at,kind,thread,subject,text) VALUES ('2026','wake','child','w','test')",[]).unwrap();
    let mission =
        || feed(&store, Some(&json!({"threads":["child"]}))).unwrap()["links"]["child"].clone();
    assert_eq!(mission()["id"], "thread:root");
    raw.execute("INSERT INTO tickets (id,identifier,team,team_id,project,title,url,state,seen_updated_at,thread,created_at,updated_at) VALUES ('T','T-42','ABC','abc','api','Read','url','started','2026','root','2026','2026')",[]).unwrap();
    assert_eq!(mission()["id"], "ticket:T");
    raw.execute("UPDATE threads SET state='resolved' WHERE id='child'", [])
        .unwrap();
    let event = &feed(&store, None).unwrap()["events"][0];
    assert_eq!(event["root"], "root");
    assert_eq!(mission()["root"], "root");
    assert_eq!(event["mission"], "ticket:T");
    raw.execute("UPDATE threads SET state='working' WHERE id='child'", [])
        .unwrap();
    raw.execute("UPDATE threads SET state='resolved' WHERE id='root'", [])
        .unwrap();
    assert_eq!(mission()["id"], "thread:child");
    raw.execute("UPDATE threads SET id='other' WHERE id='child'", [])
        .unwrap();
    assert_eq!(mission(), json!({"id":"thread:child","incomplete":true}));
}

#[test]
fn r03_the_socket_and_herdr_read_the_same_decisions_and_work() {
    use common::support::{Setup, call, run};
    use fleet::board::json::feed_json;
    use fleet::daemon::daemon::start_daemon;
    use fleet::storage::db::{NewQuestion, QuestionFrom};
    run(async {
        let setup = Setup::new();
        std::fs::create_dir_all(setup.data_dir()).unwrap();
        let path = setup.data_dir().join("fleet.sqlite");
        let store = Storage::open(&path).unwrap();
        let raw = Connection::open(&path).unwrap();
        for i in 0..30 {
            let id = format!("t{i}");
            let project = format!("p{}", i % 5);
            raw.execute("INSERT INTO threads (id,project,slug,dir,task,state,created_by,created_at,updated_at) VALUES (?1,?2,?1,'/tmp','read','sleeping','owner','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z')",params![id,project]).unwrap();
            if i < 8 {
                store
                    .record_question(&NewQuestion {
                        id: format!("q{i}"),
                        from: QuestionFrom::Thread(id.clone()),
                        project: Some(project),
                        chain: id.clone(),
                        digest: id,
                        session_id: None,
                        text: format!("Question {i}"),
                        options: Vec::new(),
                        created_at: "2026-01-01T00:00:00Z".into(),
                    })
                    .unwrap();
            }
        }
        raw.execute("UPDATE threads SET parent='t10' WHERE id='t15'", [])
            .unwrap();
        raw.execute("UPDATE threads SET parent='t20' WHERE id='t25'", [])
            .unwrap();
        raw.execute_batch(
            "UPDATE threads SET parent='t20' WHERE id='t26';
            INSERT INTO work_results VALUES ('t26','check','tests','rev','Tests',1,1);",
        )
        .unwrap();
        raw.execute("UPDATE threads SET state='resolved' WHERE id='t20'", [])
            .unwrap();
        raw.execute("INSERT INTO tickets (id,identifier,team,team_id,project,title,url,state,seen_updated_at,thread,created_at,updated_at) VALUES ('T','T-42','ABC','abc','p0','Read','url','started','2026','t10','2026','2026')", []).unwrap();
        for id in ["t10", "t15", "t25"] {
            raw.execute("INSERT INTO journal (at,kind,thread,subject,text) VALUES ('2026-12-12','wake',?1,'w','test')",[id]).unwrap();
        }
        store
            .observe_ci_results(
                "t10",
                "one/app#7",
                "rev",
                fleet::storage::db::CiChecks::Running,
                "2026-01-02T00:00:00Z",
                &fleet::storage::db::CiResults {
                    terminal: false,
                    checks: vec![("Export".into(), None)],
                },
            )
            .unwrap();
        raw.execute("INSERT INTO desktop_agent_messages(wake,operation,mission,thread,generation,message,sent,received,reply,answered) VALUES ('private-ask','opaque','t10','t10','unit','Private body',1,2,'Private reply',3)",[]).unwrap();
        drop(raw);
        store.close().unwrap();
        let daemon = start_daemon(setup.options()).await.unwrap();
        let socket = &daemon.socket_path;
        let desktop = call(socket, json!({"method":"desktop-snapshot"})).await;
        assert_eq!(desktop["ok"], true, "{desktop}");
        let board = call(socket, json!({"method":"board"})).await;
        let cli = feed_json(Ok(board["result"].clone()), None);
        let topo = fleet::board::render::topo_text(board["result"].clone(), None, 120, None)
            .unwrap()
            .unwrap_or_default()
            .join("\n");
        for surface in [
            topo,
            cli.to_string(),
            desktop.to_string(),
            board.to_string(),
        ] {
            assert!(!surface.contains("Private body") && !surface.contains("Private reply"));
        }
        let d = &desktop["result"]["desktop"];
        assert_eq!(d["version"], 1);
        assert!(board["result"].get("desktop").is_none());
        assert_eq!(
            desktop["result"]["needsYou"]["questions"]["items"]
                .as_array()
                .unwrap()
                .len(),
            8
        );
        let topics = cli["stages"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|s| s["topics"].as_array().unwrap());
        let keys = topics
            .clone()
            .map(|t| t["workId"].clone())
            .collect::<Vec<_>>();
        assert_eq!(
            topics
                .clone()
                .map(|t| t["members"].as_array().unwrap().len())
                .sum::<usize>(),
            29
        );
        for id in ["t10", "t15", "t25"] {
            let topic = topics
                .clone()
                .find(|t| {
                    t["members"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|m| m["id"] == id)
                })
                .unwrap();
            assert_eq!(d["feed"]["links"][id]["id"], topic["workId"]);
            assert_eq!(
                topic["workId"],
                if id == "t25" {
                    "thread:t25"
                } else {
                    "ticket:T"
                }
            );
        }
        assert_eq!(
            keys,
            d["missions"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| m["id"].clone())
                .collect::<Vec<_>>()
        );
        let members = d["missions"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|m| m["members"].as_array().unwrap());
        for member in members {
            if member["id"] == "t10" {
                assert_eq!(member["success"]["label"], "Export");
                assert_eq!(member["success"]["revision"], "rev");
                assert!(member["success"]["completed"].is_null());
            } else if member["id"] != "t26" {
                assert!(member["success"].is_null());
            }
        }
        let missions = d["missions"].as_array().unwrap();
        let latest = |id: &str| &missions.iter().find(|m| m["id"] == id).unwrap()["success"];
        assert!(latest("thread:t25").is_null());
        assert_eq!(latest("thread:t26")["label"], "Tests");
        assert_eq!(d["missionActivity"], true);
        assert_eq!(d["moreLive"], cli["moreLive"]);
        assert_eq!(d["agents"], cli["agents"]);
        assert_eq!(d["requestsMore"], cli["reviewDetails"]["requestsMore"]);
        for name in ["desktop-feed", "desktop-reviews"] {
            let reply = call(socket, json!({"method":name})).await;
            assert_eq!(reply["result"]["version"], 1, "{reply}");
            assert_eq!(
                call(socket, json!({"method":name,"params":{"limit":0}})).await["ok"],
                false
            );
        }
        daemon.stop().await.unwrap();
    });
}

#[test]
fn an_owner_message_is_typed_and_answered_at_once_and_no_shared_read_shows_it() {
    use common::support::{Setup, run, tables_with};
    use common::{FleetFixture, files, project_file_default, write_fleet};
    use fleet::client::request;
    use fleet::daemon::{daemon::start_daemon, shows::hook_refusal, threads::thread_marker};
    use fleet::storage::db::ThreadKind;
    use fleet::time::{iso_string, now_ms};
    use std::{cell::RefCell, fs, rc::Rc};
    run(async {
        let fake = platform::fake_herdr();
        let root = temp_dir();
        let root = fs::canonicalize(root.path()).unwrap();
        let (home, project) = (root.join("claude"), root.join("p1"));
        fs::create_dir_all(&project).unwrap();
        let setup = Setup::with_fleet(write_fleet(FleetFixture {
            toml: Some(format!(
                "timezone = \"Europe/Paris\"\n[binaries]\nnode = {:?}\nherdr = {:?}\nclaude = {:?}\n[homes]\nclaude = {home:?}\n",
                platform::node_path(),
                fixtures::bound_herdr(&fake.binary, &fake.dir),
                platform::install_fake_harness(&root),
            )),
            agents: None,
            projects: files(&[(
                "p1.md",
                &project_file_default(&format!(
                    "goal: First\ndir: {}\nthreadHarness:\n  kind: claude",
                    project.display()
                )),
            )]),
        }));
        let log: Rc<RefCell<Vec<String>>> = Rc::default();
        let mut options = setup.options();
        options.log = Some(setup.log_sink({
            let log = Rc::clone(&log);
            move |line| log.borrow_mut().push(line.into())
        }));
        // No pass comes to help the immediate call.
        options.thread_sweep_ms = Some(3_600_000);
        let daemon = start_daemon(options).await.unwrap();
        let read = async |method: &str, params: Value| {
            let socket = daemon.socket_path.clone();
            let body = json!({"method": method, "params": params});
            let reply = tokio::task::spawn_blocking(move || request(&socket, &body, 30_000))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(reply["ok"], true, "{method}: {reply}");
            reply["result"].clone()
        };
        let started = read(
            "thread-start",
            json!({"project": "p1", "slug": "login", "task": "Ask first."}),
        )
        .await;
        let id = started["thread"].as_str().unwrap();
        let session = started["session"].as_str().unwrap();

        let shown = read("desktop-snapshot", json!({})).await["desktop"].clone();
        let member = &shown["missions"][0]["members"][0];
        assert_eq!(member["id"], id);
        let target = json!({"thread": id, "root": id, "generation": member["generation"]});
        let epoch = shown["feed"]["cursor"]["epoch"].clone();
        let sent = json!({"epoch": epoch, "target": target, "operation": "12345678-90",
            "message": "SECRETBODY\n\nWhat does `gh pr checks --watch` say?"});
        read("desktop-agent-message", sent).await;
        let given = || {
            fake.calls()
                .into_iter()
                .filter(|call| call.starts_with(&["agent".into(), "prompt".into()]))
                .filter_map(|call| call.into_iter().nth(3))
                .find(|text| text.starts_with("fleet: private message 12345678-90 "))
        };
        platform::wait_for(|| given().is_some(), 10_000).await;
        let text = given().unwrap();
        assert!(text.contains("\n\nSECRETBODY\n\nWhat does `gh pr checks --watch` say?\n\n"));

        // The agent runs the one command the text shows, as it stands.
        let (_, command) = text.split_once("it would end there:\n").unwrap();
        let (command, _) = command.split_once("\nDo not copy").unwrap();
        let reply = "SECRETREPLY: `gh pr checks --watch`\n$HOME 'quoted'\n";
        let command = command.replace("<your answer>\n", reply);
        // The hook knows this command, whose reply names what it refuses.
        let refused = |command: String| {
            let call = json!({"tool_name": "Bash", "tool_input": {"command": command}});
            hook_refusal(&call.to_string(), None).map(|refusal| refusal.rule)
        };
        assert_eq!(refused(command.clone()), None);
        assert_eq!(refused(format!("{command}\ngit status")), Some("reply"));
        let shell = format!(
            "PATH='{}':\"$PATH\"\n{command}",
            setup.data_dir().join("bin").display()
        );
        daemon
            .prompt_pane_session(
                session,
                &format!("exec 0 {}", json!(["bash", "-c", shell])),
                60_000,
                true,
            )
            .await
            .unwrap();
        let ran = daemon
            .read_pane_session(session, "recent", 1)
            .await
            .unwrap();
        let ran: Value = serde_json::from_str(&ran).unwrap();
        assert_eq!(ran["status"], 0, "{ran}");
        let page = json!({"epoch": epoch, "target": target});
        let kept = read("desktop-agent-history", page.clone()).await["messages"][0].clone();
        assert_eq!(kept["reply"], reply);
        assert!(
            kept["received"].is_i64() && kept["answered"].is_i64(),
            "{kept}"
        );

        // What the harness writes of the exchange in its session file.
        let dir = project.join("threads").join(id).display().to_string();
        let marker = thread_marker(id, "p1", "login", ThreadKind::Thread);
        let sessions = home
            .join("projects")
            .join(dir.replace(|c: char| !c.is_ascii_alphanumeric(), "-"));
        fs::create_dir_all(&sessions).unwrap();
        let row = |kind: &str, content: Value| {
            json!({"type": kind, "cwd": dir, "timestamp": iso_string(now_ms()),
                "message": {"role": kind, "content": content}})
            .to_string()
        };
        let rows = [
            row("user", json!(format!("{marker}, working in {dir}."))),
            row(
                "user",
                json!(format!(
                    "<pasted_content id=\"1\">\n{text}\n</pasted_content id=\"1\">"
                )),
            ),
            row(
                "assistant",
                json!([{"type": "tool_use", "id": "t", "name": "Bash", "input": {"command": command}}]),
            ),
        ];
        fs::write(sessions.join("s.jsonl"), rows.join("\n") + "\n").unwrap();
        let stream = read("desktop-agent-stream", page).await;
        assert_eq!(stream["matched"], true);
        let context = read("context", json!({})).await;
        // Generation-wide redaction keeps shared tool activity to the tool name alone once
        // a private message has been received in this generation.
        assert_eq!(context["threads"][0]["activity"]["tool"], "Bash");
        let mut reads = vec![stream, context];
        for (method, params) in [
            ("context", json!({"project": "p1"})),
            ("watchdog-snapshot", json!({"id": id})),
            ("board", json!({})),
            ("desktop-snapshot", json!({})),
            ("desktop-feed", json!({})),
            ("desktop-reviews", json!({})),
            ("status", json!({})),
        ] {
            reads.push(read(method, params).await);
        }
        // The fake pane has no screen: the watchdog is read for the last tool only.
        for shown in reads {
            assert!(!shown.to_string().contains("SECRET"), "{shown}");
        }
        let raw = Connection::open(setup.data_dir().join("fleet.sqlite")).unwrap();
        assert_eq!(tables_with(&raw, "SECRET"), ["desktop_agent_messages"]);
        let log = log.borrow().join("\n");
        assert!(log.contains(" typed") && !log.contains("SECRET"), "{log}");
        daemon.stop().await.unwrap();
    });
}

#[test]
fn a_history_cursor_separates_equal_dates_across_both_sources() {
    let (_dir, store, raw) = fixture();
    for id in ["a", "b", "c"] {
        raw.execute("INSERT INTO reviews(id,repo,number,head,url,title,state,seen_at) VALUES(?1,'o/r',7,?1,'url','title','waiting','2026')",[id]).unwrap();
        raw.execute("INSERT INTO slack_reviews(thread,channel,root_ts,request_ts,repo,number,head,reviewer,own,baseline_review,created_at,reaction) VALUES(?1,'ch','ts',?1,'o/r',7,'sha','user',0,0,'2026','pending')",[id]).unwrap();
    }
    let mut before = Value::Null;
    for expected in [
        "request:c",
        "request:b",
        "request:a",
        "native:c",
        "native:b",
        "native:a",
    ] {
        let page = reviews(&store, Some(&json!({"limit":1,"before":before}))).unwrap();
        assert_eq!(page["items"][0]["id"], expected);
        before = page["next"].clone();
    }
    assert!(before.is_null());
}

#[test]
fn configured_orgs_scope_totals_and_cursors_before_both_limits() {
    let (_dir, store, raw) = fixture();
    for (id, repo) in [
        ("a", "ForestAdmin/api"),
        ("b", "forestadmin/Docs"),
        ("c", "ForestAdmin-labs/api"),
        ("d", "personal/ForestAdmin"),
    ] {
        raw.execute("INSERT INTO reviews(id,repo,number,head,url,title,state,seen_at) VALUES(?1,?2,7,?1,'url','title','waiting','2026')",[id,repo]).unwrap();
        raw.execute("INSERT INTO slack_reviews(thread,channel,root_ts,request_ts,repo,number,head,reviewer,own,baseline_review,created_at,reaction) VALUES(?1,'ch','ts',?1,?2,7,'sha','user',0,0,'2026','pending')",[id,repo]).unwrap();
    }
    let mut before = Value::Null;
    for expected in ["request:b", "request:a", "native:b", "native:a"] {
        let page = fleet::daemon::desktop::reviews_in_orgs(
            &store,
            Some(&json!({"limit":1,"before":before})),
            &["ForestAdmin".into()],
        )
        .unwrap();
        assert_eq!(page["total"], 4);
        assert_eq!(page["items"][0]["id"], expected);
        before = page["next"].clone();
    }
    assert!(before.is_null());
    assert_eq!(reviews(&store, None).unwrap()["total"], 8);
}
