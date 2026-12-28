//! Check the same native transport without printing project or question text.
use fleet_desktop::{Target, feed, snapshot};
use std::process::ExitCode;

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let code = probe().await;
    fleet_desktop::close_idle_sessions();
    code
}

async fn probe() -> ExitCode {
    let target = match std::env::args().nth(1).as_deref() {
        Some("local") => Target::Local,
        Some("macbook-work") => Target::MacbookWork,
        _ => {
            eprintln!("Usage: probe local|macbook-work");
            return ExitCode::FAILURE;
        }
    };
    match snapshot(target).await {
        Ok(s) => {
            if std::env::args().nth(2).as_deref() == Some("--check-demo") {
                let d = s.desktop.expect("desktop demo");
                let older = feed(target, d.feed.cursor, d.feed.first, None)
                    .await
                    .expect("older page");
                assert_eq!((older.first, older.last), (Some(1101), Some(1150)));
                use fleet_desktop::conversation::{Reply, Request, exchange};
                assert!(d.proofs);
                let proof = |name: &str, mut fields: serde_json::Value| {
                    fields["epoch"] = serde_json::json!(older.cursor.epoch);
                    fields["repo"] = serde_json::json!("atelier/portail");
                    fields["number"] = serde_json::json!(42);
                    serde_json::from_value::<Request>(serde_json::json!({(name):fields})).unwrap()
                };
                let Reply::Proof(result) = exchange(
                    target,
                    proof("proof", serde_json::json!({"action":"detail"})),
                )
                .await
                .expect("result") else {
                    panic!("missing result")
                };
                let view = serde_json::to_value(result).unwrap();
                assert_eq!(view["current"].as_array().unwrap().len(), 3);
                assert!(d.review_request);
                let Reply::Review(choices) = exchange(
                    target,
                    proof("review", serde_json::json!({"action":"detail"})),
                )
                .await
                .expect("audience") else {
                    panic!("missing review")
                };
                assert_eq!(
                    serde_json::to_value(choices).unwrap()["routes"][0]["key"],
                    "dm:lea"
                );
                let Reply::Review(preview)=exchange(target,proof("review",serde_json::json!({"action":"preview","route":"dm:lea","text":"Peux-tu relire ?","head":view["head"],"seen":view["seen"]}))).await.expect("preview") else {panic!("missing preview")};
                assert_eq!(
                    serde_json::to_value(preview).unwrap()["proposal"]["audience"]["id"],
                    "ULEA"
                );
                let digest = &view["current"][0]["images"][0]["digest"];
                let Reply::ProofFile(chunk)=exchange(target,proof("proof-file",serde_json::json!({"action":"file","proof":1,"side":"before","offset":0,"digest":digest}))).await.expect("chunk") else {panic!("missing file")};
                let file = serde_json::to_value(chunk).unwrap();
                assert_eq!(file["digest"], *digest);
                assert!(file["chunk"].as_str().is_some_and(|s| !s.is_empty()));
                assert!(d.planning);
                let request: Request = serde_json::from_value(
                    serde_json::json!({"ticket":{"epoch":older.cursor.epoch,"action":"teams"}}),
                )
                .unwrap();
                let Reply::Mission(list) = exchange(target, request).await.expect("teams") else {
                    panic!("missing planning response")
                };
                assert_eq!(
                    serde_json::to_value(list).unwrap()["teams"][0]["key"],
                    "ENG"
                );
                let request: Request = serde_json::from_value(
                    serde_json::json!({"ticket":{"epoch":older.cursor.epoch,"action":"import","id":"ENG-42","operation":"demo-import"}}),
                ).unwrap();
                let Reply::Mission(detail) = exchange(target, request).await.expect("mission")
                else {
                    panic!("missing approval")
                };
                assert_eq!(serde_json::to_value(detail).unwrap()["go"]["seen"], "go-1");
                assert!(d.decisions);
                let request = Request::Decision {
                    epoch: older.cursor.epoch.clone(),
                    id: Some("group".into()),
                    operation: None,
                };
                let Reply::Decision(decision) = exchange(target, request).await.expect("decision")
                else {
                    panic!("missing decision")
                };
                let detail = serde_json::to_value(decision).unwrap();
                assert_eq!(detail["questions"].as_array().unwrap().len(), 3);
                assert_eq!(detail["questions"][2]["mode"], "multiple");
                println!("Decision ready with three questions");
                assert!(d.jump);
                let request: Request =
                    serde_json::from_value(serde_json::json!({"jump":{"session":"session-1"}}))
                        .unwrap();
                let Reply::Jump(_) = exchange(target, request).await.expect("terminal") else {
                    panic!("missing terminal")
                };
                let Reply::Page(page) = exchange(
                    target,
                    Request::Conversation {
                        epoch: older.cursor.epoch,
                        conversation: None,
                        before: None,
                        offset: None,
                        open: None,
                    },
                )
                .await
                .expect("conversation") else {
                    panic!("missing conversation")
                };
                assert_eq!(page.id, "global");
                println!("Older page 1101..1150 and global dialogue");
                return ExitCode::SUCCESS;
            }
            if let Some(d) = &s.desktop {
                println!(
                    "desktop={} events={} missions={} history={}",
                    d.version,
                    d.feed.events.len(),
                    d.missions.len(),
                    d.history.total
                );
            }
            println!(
                "at={} paused={} threads={} questions={} sources={} own_prs={:?} review_requests={:?}",
                s.at,
                s.paused,
                s.threads.items.len(),
                s.needs_you.questions.items.len(),
                s.sources.len(),
                s.prs.as_ref().map(|p| p.total),
                s.prs.and_then(|p| p.requests.map(|r| r.len()))
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e:?}");
            ExitCode::FAILURE
        }
    }
}
