//! Port of `test/docs.test.ts`: every command of the usage is named in the docs.

mod common;

use fleet::cli::run::{Output, run};
use regex::Regex;
use std::collections::HashSet;
use std::fs;
use std::path::Path;

struct Capture(String);

impl Output for Capture {
    fn stdout(&mut self, _text: &str) {}
    fn stderr(&mut self, text: &str) {
        self.0.push_str(text);
    }
}

fn usage_commands() -> Vec<String> {
    let mut output = Capture(String::new());
    let status = run(&[], &|_| None, &mut output);
    assert_eq!(status, 2);
    let lines: Vec<&str> = output.0.split('\n').collect();
    let start = lines
        .iter()
        .position(|line| line.starts_with("usage: fleet"))
        .expect("usage line");
    let opener = Regex::new(r"^[<(\[-]").unwrap();
    lines[start + 1..]
        .iter()
        .filter(|line| line.starts_with("  "))
        .map(|line| {
            let words: Vec<&str> = line.trim().split(' ').collect();
            let end = words
                .iter()
                .position(|word| opener.is_match(word))
                .unwrap_or(words.len());
            words[..end].join(" ")
        })
        .collect()
}

fn missing_from(doc: &str) -> Vec<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = fs::read_to_string(root.join(doc)).expect("doc");
    usage_commands()
        .into_iter()
        .filter(|command| {
            let pattern = format!("fleet {}(?:[^\\w-]|$)", regex::escape(command));
            !Regex::new(&pattern).unwrap().is_match(&text)
        })
        .collect()
}

// it: reads every command of the usage
#[test]
fn reads_every_command_of_the_usage() {
    let commands = usage_commands();
    for name in ["status", "config put", "jump"] {
        assert!(commands.iter().any(|command| command == name), "{name}");
    }
    let unique: HashSet<&String> = commands.iter().collect();
    assert_eq!(commands.len(), unique.len());
}

// it: docs/cli.md names every command of the usage
#[test]
fn docs_cli_md_names_every_command_of_the_usage() {
    assert_eq!(missing_from("docs/cli.md"), Vec::<String>::new());
}

// it: skills/fleet/SKILL.md names every command of the usage
#[test]
fn skills_fleet_skill_md_names_every_command_of_the_usage() {
    assert_eq!(missing_from("skills/fleet/SKILL.md"), Vec::<String>::new());
}

/// An agent reads the rule in its handoff, in the skill or in the docs: a place left behind asks another question.
#[test]
fn the_three_places_give_the_same_rule_for_writing_a_question() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for place in [
        "crates/fleet/src/daemon/threads/handoff.rs",
        "skills/fleet/SKILL.md",
        "docs/threads.md",
    ] {
        let text = fs::read_to_string(root.join(place)).expect("place");
        for rule in [
            "rite the question alone on its first line, one sentence of at most 120 characters that ends with `?`",
            "hat it changes comes next, within the first 300 characters",
            "n option is a short title, and what it costs goes on a second line",
        ] {
            assert!(text.contains(rule), "{place}: {rule}");
        }
    }
}

fn protocol_methods() -> std::collections::BTreeMap<String, String> {
    let doc = include_str!("../../../docs/protocol.md");
    let (_, methods) = doc.split_once("## Methods\n").expect("method table");
    let mut documented = std::collections::BTreeMap::new();
    for line in methods.lines().filter(|line| line.starts_with("| `")) {
        let fields: Vec<_> = line.trim_matches('|').split('|').map(str::trim).collect();
        let [name, access, params, result, stability] = fields.as_slice() else {
            panic!("method row must have five columns: {line}");
        };
        let name = name.trim_matches('`');
        let access = access.trim_matches('`');
        assert!(
            matches!(
                access,
                "public" | "any" | "owner" | "owner-terminal" | "session"
            ),
            "invalid access for {name}: {access}",
        );
        assert!(
            !params.is_empty() && !result.is_empty(),
            "{name}: missing contract"
        );
        assert!(
            matches!(*stability, "`stable`" | "`internal`"),
            "{name}: invalid stability",
        );
        assert!(
            documented
                .insert(name.to_owned(), access.to_owned())
                .is_none(),
            "{name}: duplicate method",
        );
    }
    documented
}

#[test]
fn protocol_document_has_a_method_table() {
    let methods = protocol_methods();
    assert_eq!(methods.get("hello").map(String::as_str), Some("any"));
    assert_eq!(methods.get("status").map(String::as_str), Some("public"));
    for view in [
        "board",
        "series",
        "metrics",
        "timeline",
        "desktop-snapshot",
        "desktop-feed",
        "desktop-reviews",
        "day",
        "schedule-list",
    ] {
        assert_eq!(methods.get(view).map(String::as_str), Some("any"), "{view}");
    }
    assert_eq!(
        methods.get("config-show").map(String::as_str),
        Some("owner")
    );
    for private in [
        "desktop-agent-change",
        "desktop-agent-stream",
        "desktop-access",
        "desktop-attention",
        "desktop-blockages",
        "desktop-decision",
        "desktop-orders",
        "order-start",
        "order-abandon",
        "order-suspend",
        "order-resume",
    ] {
        assert_eq!(
            methods.get(private).map(String::as_str),
            Some("owner-terminal"),
            "{private}"
        );
    }
}

#[test]
fn protocol_document_matches_daemon_hello() {
    use common::support::{Setup, call, run};
    use fleet::daemon::daemon::start_daemon;
    use serde_json::json;
    use std::collections::BTreeMap;

    run(async {
        let setup = Setup::new();
        let daemon = start_daemon(setup.options()).await.expect("start daemon");
        let reply = call(&daemon.socket_path, json!({"method": "hello"})).await;
        daemon.stop().await.expect("stop daemon");
        assert_eq!(reply["ok"], true, "{reply}");
        let registered: BTreeMap<String, String> =
            serde_json::from_value(reply["result"]["methods"].clone()).expect("hello methods");
        assert_eq!(protocol_methods(), registered);
    });
}

#[test]
fn docs_list_the_conflict_kind() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for (doc, fragments) in [
        (
            "docs/automations.md",
            &[
                "`conflict` (GitHub reports",
                "### Conflicts",
                "Start them with `Fix conflicts`",
            ][..],
        ),
        (
            "docs/configuration.md",
            &["`red`, `conflict`, `ended`", "`red`, `conflict`, `thread`"][..],
        ),
        (
            "docs/slack.md",
            &[
                "`Merge conflict on PR #<n>`",
                "`Fix conflicts`",
                "`red`, `conflict`, `ended`",
            ][..],
        ),
        (
            "docs/agents.md",
            &["`feedback`, `red` or `conflict` PR event"][..],
        ),
    ] {
        let text = fs::read_to_string(root.join(doc)).expect("doc");
        for fragment in fragments {
            assert!(text.contains(fragment), "{doc} lacks {fragment:?}");
        }
    }
}
