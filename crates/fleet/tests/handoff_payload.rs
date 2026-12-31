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
            "c5c4b989e2c59716bc1e8150dc408f35e5de3443e19b734cd98ecb6517866565",
        ),
        (
            "coordinator",
            None,
            ThreadKind::Thread,
            "ac305c5f15319b4c970fe4af0532b3d1dbef39e511fbf70bb1b7ad9edb42a5c4",
        ),
        (
            "discussion",
            None,
            ThreadKind::Discussion,
            "7bf4ce31386010cbee46065a767b903a4fec0043e417add07fac8baba41034e9",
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
            order: None,
            line: Vec::new(),
            alone: false,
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
