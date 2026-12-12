use fleet::daemon::threads::{Placed, thread_handoff};
use fleet::json::sha256_hex;
use fleet::storage::db::ThreadKind;
use serde_json::json;
use sha2::{Digest, Sha256};

#[test]
fn populated_handoff_bytes() {
    let mut threads = vec![
        json!({"id":"own","parent":"parent","state":"working"}),
        json!({"id":"parent","project":"elsewhere","state":"working"}),
        json!({"id":"child","parent":"own","project":"elsewhere","state":"blocked"}),
    ];
    threads.extend((0..50).map(|i| json!({"id":format!("other-{i}"),"parent":null,"state":"failed","error":"unrelated diagnostic ".repeat(28)})));
    let state = json!({
        "paused":false,"project":{"slug":"p1"},"agents":[],
        "threads":threads,"tickets":[],"reviews":null,"prReviews":[],
        "questions":[{"id":"q","text":"DECISION","shows":"EXACT","options":[{"key":"go","label":"Go"}]}],
        "proposals":[{"args":{"sentinel":"ARG"},"preconditions":["PRECONDITION"]}],
        "asks":[{"request":"ASK","typedAt":"TYPED"}],"self":null
    });
    let bytes = serde_json::to_vec(&state).unwrap();
    assert!((20 * 1024..50 * 1024).contains(&bytes.len()));
    let input_sha = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let mut failures = Vec::new();
    for (role, parent, kind, expected_sha) in [
        (
            "worker",
            Some("parent"),
            ThreadKind::Thread,
            "c1ceb9ceba348202ad2d174c33cb3be89462ddcf786257fbcd6e310b9f3495a1",
        ),
        (
            "coordinator",
            None,
            ThreadKind::Thread,
            "708d308b571f8e7b4e456be1030d7a37ec3ae30d5f3baade1410bdec7b2b6889",
        ),
        (
            "discussion",
            None,
            ThreadKind::Discussion,
            "ff614630b2a1f7b00a85bc9b96412da570838d21b7a3531d3e53f61943a4d6dc",
        ),
    ] {
        let placed = Placed {
            id: "own".into(),
            project: "p1".into(),
            slug: "task".into(),
            dir: "/fixture/own".into(),
            branch: None,
            base: None,
            task: "TASK".into(),
            kind,
            parent: parent.map(str::to_string),
            harness: None,
            step: Some("STEP".into()),
            plan: false,
            relay: None,
            done_when: None,
        };
        let text = thread_handoff(
            &placed,
            "INSTRUCTIONS",
            &state,
            &json!(["MEMORY"]),
            if parent.is_some() { "p1/parent" } else { "" },
        );
        for fact in [
            "DECISION",
            "EXACT",
            "ARG",
            "PRECONDITION",
            "ASK",
            "TYPED",
            "TASK",
            "STEP",
            "INSTRUCTIONS",
            "MEMORY",
        ] {
            if !text.contains(fact) {
                failures.push(format!("{role} lost {fact}"));
            }
        }
        if kind == ThreadKind::Thread {
            assert!(text.contains("verify active assignment before pushing"));
            assert!(text.contains("never reply, resolve or request review yourself"));
        }
        let sha = sha256_hex(&text);
        if sha != expected_sha {
            failures.push(format!(
                "{role} handoff bytes: {sha}, expected {expected_sha}"
            ));
        }
        println!(
            "PAYLOAD role={role} input_sha256={input_sha} state_bytes={} injected_bytes={} mandatory_reread_bytes=0",
            bytes.len(),
            text.len()
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
