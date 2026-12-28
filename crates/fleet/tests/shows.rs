mod common;

use fleet::daemon::shows::{
    friction_tool, hook_refusal, hook_reply, hook_settings, option_shows, pi_guard, proposal_shows,
    question_shows, shown, with_settings,
};
use fleet::storage::db::{
    ProposalRecord, ProposalStatus, QuestionFrom, QuestionOption, QuestionRecord, QuestionStatus,
};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const BIN: &str = "/opt/o/Library/Application Support/fleet/bin/fleet";

fn proposal(tool: &str, args: Value) -> ProposalRecord {
    ProposalRecord {
        id: "p1".into(),
        agent: "alpha".into(),
        project: None,
        tool: tool.into(),
        args,
        summary: "short".into(),
        preconditions: Vec::new(),
        status: ProposalStatus::Pending,
        created_at: "2026-10-25T00:00:00.000Z".into(),
        expires_at: "2026-10-26T00:00:00.000Z".into(),
        decision: None,
        attempts: 0,
        external_ref: None,
        settled_at: None,
        failure: None,
        decider_at: None,
        settled_via: None,
    }
}

fn question(text: &str) -> QuestionRecord {
    QuestionRecord {
        id: "q1".into(),
        from: QuestionFrom::Agent("alpha".into()),
        project: None,
        text: text.into(),
        options: vec![QuestionOption {
            key: "ok".into(),
            label: "merge it".into(),
        }],
        status: QuestionStatus::Open,
        created_at: "2026-10-25T00:00:00.000Z".into(),
        answer: None,
        coordinator: false,
        escalated_at: None,
        escalation: None,
        recommended: None,
        recommended_text: None,
        answered_by: None,
        decider_at: None,
        opened: 0,
    }
}

fn memory(text: &str) -> ProposalRecord {
    proposal(
        "fleet.remember",
        json!({ "scope": "project", "owner": "p1", "text": text }),
    )
}

#[test]
fn renders_the_full_memory_text_and_refuses_lines_the_prompt_would_not_show_plainly() {
    let long = "x".repeat(200);
    assert_eq!(
        proposal_shows(&memory(&long)),
        Some(format!("remember for project p1: {long}"))
    );
    assert_eq!(
        proposal_shows(&memory("don't merge on fridays")),
        Some("remember for project p1: don't merge on fridays".into())
    );
    assert_eq!(proposal_shows(&memory(&"x".repeat(300))), None);
    for text in [
        "two\nlines",
        "say \"hi\"",
        "costs $5",
        "run `ls`",
        "a\\b",
        "rtl \u{202e}evil",
        "zero\u{200b}width",
        "tab\there",
    ] {
        assert_eq!(proposal_shows(&memory(text)), None, "{text:?}");
    }
    assert_eq!(proposal_shows(&proposal("gh.comment", json!({}))), None);
    assert_eq!(proposal_shows(&proposal("fleet.project", json!({}))), None);
    assert_eq!(proposal_shows(&proposal("fleet.remember", json!({}))), None);
}

#[test]
fn renders_a_question_and_each_option_with_its_label() {
    let asked = question("Merge PR 12?");
    assert_eq!(question_shows(&asked), Some("Merge PR 12?".into()));
    assert_eq!(
        option_shows(&asked, &asked.options[0]),
        Some("Merge PR 12? / ok: merge it".into())
    );
    let hidden = question("Merge \u{202e}now?");
    assert_eq!(question_shows(&hidden), None);
    assert_eq!(option_shows(&hidden, &hidden.options[0]), None);
    assert_eq!(shown("x".repeat(300)), Some("x".repeat(300)));
    assert_eq!(shown("x".repeat(301)), None);
}

#[test]
fn flattens_a_question_too_long_or_too_rich_for_one_line_and_cuts_it_past_300_characters() {
    let rich = question("Run the `bench`\n  on \"agent-101\"\tfor $HOME?\n\nWhy: it is down.");
    let flat = "Run the 'bench' on 'agent-101' for ·HOME? Why: it is down.";
    assert_eq!(question_shows(&rich), Some(flat.into()));
    assert_eq!(
        option_shows(&rich, &rich.options[0]),
        Some(format!("{flat} / ok: merge it"))
    );
    let long = question(&format!("Ship it?\n{}", "y".repeat(400)));
    let shows = question_shows(&long).expect("shows");
    assert_eq!(shows.chars().count(), 300);
    assert!(shows.starts_with("Ship it? yyy") && shows.ends_with("y…"));
    let option = option_shows(&long, &long.options[0]).expect("option");
    assert_eq!(option.chars().count(), 300);
    assert!(option.starts_with("Ship it? yyy") && option.ends_with("y… / ok: merge it"));
    let fits = question(&"z".repeat(290));
    assert_eq!(question_shows(&fits), Some("z".repeat(290)));
    assert_eq!(
        option_shows(&fits, &fits.options[0]),
        Some(format!("{}… / ok: merge it", "z".repeat(284)))
    );
    let hidden = question(&format!("Ship it?\n{}\u{202e}evil", "y".repeat(400)));
    assert_eq!(question_shows(&hidden), None);
    assert_eq!(option_shows(&hidden, &hidden.options[0]), None);
    let mut quoted = question("Merge PR 12?\nWhy: CI is green.");
    quoted.options[0].label = "say \"yes\"".into();
    assert_eq!(
        question_shows(&quoted),
        Some("Merge PR 12? Why: CI is green.".into())
    );
    assert_eq!(option_shows(&quoted, &quoted.options[0]), None);
}

#[test]
fn runs_the_fleet_hook_before_bash_monitor_and_cron_with_no_permission_rules() {
    let settings: Value = serde_json::from_str(&hook_settings(BIN)).expect("json");
    assert_eq!(
        settings,
        json!({
            "disableAllHooks": false,
            "hooks": {
                "PreToolUse": [{
                    "matcher": "Bash|Monitor|CronCreate",
                    "hooks": [{
                        "type": "command",
                        "command": format!("'{BIN}' hook"),
                        "onFailure": "block"
                    }]
                }]
            }
        })
    );
}

const HOOK: &str = r#"{"disableAllHooks":false,"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"fleet hook"}]}]}}"#;

#[test]
fn chief_context_default_is_lower_priority_than_owner_settings_and_keeps_hooks() {
    use fleet::config::schema::{HarnessKind, HarnessProfile};
    use fleet::harness::kinds::chief_pane_profile;
    let dir = tempfile::tempdir().expect("dir");
    let out = dir.path().join("settings.json");
    let owner = r#"{"skillListingBudgetFraction":0.007,"hooks":{"Stop":[]},"permissions":{"deny":["Write"]},"model":"opus"}"#;
    let profile = HarnessProfile {
        kind: HarnessKind::Claude,
        model: Some("sonnet".into()),
        args: Some(args(&["--settings", owner])),
        context_limit: None,
    };
    let mut profile = chief_pane_profile(profile, "/private/note");
    let list = profile.args.as_mut().expect("args");
    with_settings(list, HOOK, dir.path(), &out).expect("fold");
    let value = merged(list, &out);
    assert_eq!(value["skillListingBudgetFraction"], 0.007);
    assert_eq!(value["permissions"]["deny"], json!(["Write"]));
    assert_eq!(value["model"], "opus");
    assert_eq!(value["hooks"]["Stop"], json!([]));
    assert_eq!(
        value["hooks"]["PreToolUse"],
        serde_json::from_str::<Value>(HOOK).expect("hook")["hooks"]["PreToolUse"]
    );
    let broken = dir.path().join("missing/child.json");
    let profile = HarnessProfile {
        kind: HarnessKind::Claude,
        model: None,
        args: Some(args(&["--settings", owner])),
        context_limit: None,
    };
    let mut profile = chief_pane_profile(profile, "/private/note");
    let list = profile.args.as_mut().expect("args");
    assert!(with_settings(list, HOOK, dir.path(), &broken).is_err());
    assert!(list.contains(&r#"{"skillListingBudgetFraction":0.002}"#.to_string()));
    assert!(list.contains(&owner.to_string()));
    assert!(
        list.iter().position(|arg| arg == owner).expect("owner")
            > list
                .iter()
                .position(|arg| arg.contains("0.002"))
                .expect("default")
    );
    assert_eq!(list.last().map(String::as_str), Some(HOOK));
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|arg| arg.to_string()).collect()
}

fn merged(args: &[String], out: &Path) -> Value {
    assert_eq!(
        args.iter()
            .filter(|arg| arg.starts_with("--settings"))
            .count(),
        1,
        "{args:?}"
    );
    let at = args
        .iter()
        .position(|arg| arg == "--settings")
        .expect("--settings");
    assert_eq!(args[at + 1], out.to_string_lossy(), "{args:?}");
    assert_eq!(
        std::fs::metadata(out).expect("out").permissions().mode() & 0o777,
        0o600
    );
    serde_json::from_str(&std::fs::read_to_string(out).expect("read")).expect("json")
}

// it: folds every --settings, file or JSON, and the hook into one private file named where the first was, objects merged, arrays appended, the hook last
#[test]
fn folds_every_settings_flag_and_the_hook_into_one() {
    let dir = tempfile::tempdir().expect("dir");
    let out = dir.path().join("out.json");
    std::fs::write(
        dir.path().join("owner.json"),
        r#"{"permissions":{"deny":["mcp__datadog"]},"model":"sonnet","disableAllHooks":true}"#,
    )
    .expect("write");
    let mut list = args(&[
        "--model",
        "opus",
        "--settings",
        "owner.json",
        "--settings=  {\"permissions\":{\"deny\":[\"WebFetch\"],\"allow\":[\"Read\"]}}",
        "--",
        "go",
    ]);
    with_settings(&mut list, HOOK, dir.path(), &out).expect("merge");
    assert_eq!(
        list,
        args(&[
            "--model",
            "opus",
            "--settings",
            &out.to_string_lossy(),
            "--",
            "go"
        ])
    );
    let hook: Value = serde_json::from_str(HOOK).expect("hook");
    assert_eq!(
        merged(&list, &out),
        json!({
            "permissions": { "deny": ["mcp__datadog", "WebFetch"], "allow": ["Read"] },
            "model": "sonnet",
            "disableAllHooks": false,
            "hooks": hook["hooks"],
        })
    );
}

// it: keeps the owner's own hooks beside fleet's, and drops them when the owner disables all hooks
#[test]
fn keeps_the_owners_hooks_unless_the_owner_disables_all_hooks() {
    let dir = tempfile::tempdir().expect("dir");
    let out = dir.path().join("out.json");
    let owner = r#"{"hooks":{"PreToolUse":[{"matcher":"Edit","hooks":[]}],"Stop":[]}}"#;
    let mut list = args(&["--settings", owner]);
    with_settings(&mut list, HOOK, dir.path(), &out).expect("merge");
    let settings = merged(&list, &out);
    assert_eq!(
        settings["hooks"]["PreToolUse"].as_array().map(Vec::len),
        Some(2)
    );
    assert_eq!(settings["hooks"]["PreToolUse"][0]["matcher"], "Edit");
    assert_eq!(settings["hooks"]["Stop"], json!([]));
    let off = r#"{"disableAllHooks":true,"hooks":{"Stop":[{"hooks":[]}]}}"#;
    let mut list = args(&["--settings", off]);
    with_settings(&mut list, HOOK, dir.path(), &out).expect("merge");
    assert_eq!(
        merged(&list, &out),
        serde_json::from_str::<Value>(HOOK).expect("hook")
    );
}

// it: adds the hook alone without --settings, and keeps the args with the hook last on an unreadable, special, invalid or non-object value
#[test]
fn adds_the_hook_alone_and_falls_back_on_an_unreadable_or_invalid_value() {
    let dir = tempfile::tempdir().expect("dir");
    let out = dir.path().join("out.json");
    let mut list = args(&["--model", "opus"]);
    with_settings(&mut list, HOOK, dir.path(), &out).expect("merge");
    assert_eq!(list, args(&["--model", "opus", "--settings", HOOK]));
    std::fs::write(dir.path().join("list.json"), "[1]").expect("write");
    let fifo = dir.path().join("fifo");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("mkfifo");
    assert!(made.success());
    for (bad, says) in [
        ("/nowhere/settings.json", "No such file"),
        ("{not json", "--settings JSON: "),
        ("list.json", "not a JSON object"),
        ("fifo", "not a regular file"),
    ] {
        let mut list = args(&["--settings", bad, "-p"]);
        let error = with_settings(&mut list, HOOK, dir.path(), &out).expect_err(bad);
        assert!(error.contains(says), "{error}");
        assert_eq!(list, args(&["--settings", bad, "-p", "--settings", HOOK]));
    }
    assert!(!out.exists());
}

// it: makes a /path rule absolute at its source's folder, a file's or the working folder for JSON, and leaves every other rule
#[test]
fn anchors_each_slash_path_rule_at_its_settings_source() {
    let base = tempfile::tempdir().expect("dir");
    let dir = base.path().join("p[1]*");
    std::fs::create_dir(&dir).expect("mkdir");
    let dir = tempfile::TempDir::new_in(&dir).expect("dir");
    let out = dir.path().join("out.json");
    std::fs::create_dir(dir.path().join("sub")).expect("mkdir");
    std::fs::write(
        dir.path().join("sub/policy.json"),
        r#"{"permissions":{"deny":["Read(/.env)","Read(//abs/x)","Bash(/usr/bin/x:*)","Edit(./y)","Read(~/z)","NotebookEdit(/n)"]}}"#,
    )
    .expect("write");
    let mut list = args(&[
        "--settings",
        "sub/policy.json",
        "--settings",
        r#"{"permissions":{"ask":["Grep(/src/**)"]}}"#,
    ]);
    with_settings(&mut list, HOOK, dir.path(), &out).expect("merge");
    let root = dir
        .path()
        .display()
        .to_string()
        .replace('[', "\\[")
        .replace(']', "\\]")
        .replace('*', "\\*");
    let settings = merged(&list, &out);
    assert_eq!(
        settings["permissions"],
        json!({
            "deny": [
                format!("Read(/{root}/sub/.env)"),
                "Read(//abs/x)",
                "Bash(/usr/bin/x:*)",
                "Edit(./y)",
                "Read(~/z)",
                format!("NotebookEdit(/{root}/sub/n)"),
            ],
            "ask": [format!("Grep(/{root}/src/**)")],
        })
    );
}

// it: puts the hook before a `--`, reads no --settings after it, and names no inline value in an error
#[test]
fn puts_the_hook_before_a_separator_and_names_no_inline_value() {
    let dir = tempfile::tempdir().expect("dir");
    let out = dir.path().join("out.json");
    let mut list = args(&["-p", "--", "--settings=x.json"]);
    with_settings(&mut list, HOOK, dir.path(), &out).expect("merge");
    assert_eq!(
        list,
        args(&["-p", "--settings", HOOK, "--", "--settings=x.json"])
    );
    let inline = r#"[{"TOKEN":"secret"}]"#;
    let mut list = args(&["--settings", inline, "--", "go"]);
    let error = with_settings(&mut list, HOOK, dir.path(), &out).expect_err("inline");
    assert!(error.starts_with("--settings JSON: "), "{error}");
    assert!(!error.contains("secret"), "{error}");
    assert_eq!(
        list,
        args(&["--settings", inline, "--settings", HOOK, "--", "go"])
    );
}

fn tool(name: &str, command: &str) -> String {
    json!({ "tool_name": name, "tool_input": { "command": command } }).to_string()
}

// it: the guard hands fleet hook the allow list of its flag, and never one inherited from its own environment
#[test]
fn the_pi_guard_passes_only_its_flag_allow_list_to_fleet_hook() {
    let dir = tempfile::TempDir::new().expect("dir");
    let fleet = dir.path().join("fleet");
    common::write_program(
        &fleet,
        "#!/bin/sh\ncat >/dev/null\n[ -n \"${FLEET_ALLOW+x}\" ] && printf '{\"hookSpecificOutput\":{\"permissionDecision\":\"deny\",\"permissionDecisionReason\":\"%s\"}}' \"$FLEET_ALLOW\"\nexit 0\n",
    );
    let guard = dir.path().join("fleet-guard.ts");
    std::fs::write(&guard, pi_guard(&fleet.display().to_string())).expect("write");
    let script = format!(
        "const m = await import({}); console.log(JSON.stringify([m.decide('Bash', {{ command: 'ls' }}) ?? null, m.decide('Bash', {{ command: 'ls' }}, 'flag') ?? null]));",
        json!(guard.display().to_string())
    );
    let output = std::process::Command::new("node")
        .args(["--input-type=module", "-e", &script])
        .env("FLEET_ALLOW", "inherited")
        .output()
        .expect("node");
    let replies: Value = serde_json::from_slice(&output.stdout).expect("json");
    assert_eq!(replies[0], Value::Null, "{replies}");
    assert_eq!(replies[1]["reason"], "flag", "{replies}");
}

// it: under an allow list, fleet hook lets the read-only tools, a listed tool and a plain matching command run, and denies the rest
#[test]
fn an_allow_list_admits_read_only_tools_listed_tools_and_plain_matching_commands_only() {
    let allow: Vec<String> = [
        "Bash(fleet status:*)",
        "Bash(gh pr view:*)",
        "Bash(fleet context)",
        "mcp__linear__get_issue",
    ]
    .map(String::from)
    .to_vec();
    let reply = |name: &str, command: &str| hook_reply(&tool(name, command), Some(&allow));
    for (name, command) in [
        ("Read", ""),
        ("Grep", ""),
        ("Glob", ""),
        ("LS", ""),
        ("mcp__linear__get_issue", ""),
        ("Bash", "fleet status"),
        ("Bash", "  fleet status --json  "),
        ("Bash", "gh pr view 12 --json state"),
        ("Bash", "fleet context"),
        ("Bash", "fleet status 'a; b && (c) | $d'"),
        ("Bash", "fleet status \"done; merged (after CI) & shipped\""),
        ("Bash", "fleet status a\\;b"),
    ] {
        assert_eq!(reply(name, command), None, "{name}: {command}");
    }
    for (name, command) in [
        ("Edit", ""),
        ("Write", ""),
        ("subagent", ""),
        ("mcp__linear__save_issue", ""),
        // pi-mcp-adapter's proxy and scripts, and Pi's codemode, reach every server.
        ("mcp", ""),
        ("mcp_script", ""),
        ("codemode", ""),
        ("Bash", "echo hi"),
        ("Bash", "fleet statusx"),
        ("Bash", "fleet context --json"),
        ("Bash", "fleet status && rm -rf x"),
        ("Bash", "fleet status; echo x"),
        ("Bash", "fleet status | sh"),
        ("Bash", "fleet status > /tmp/x"),
        ("Bash", "fleet status $(rm x)"),
        ("Bash", "fleet status `rm x`"),
        ("Bash", "fleet status \"$HOME\""),
        ("Bash", "fleet status\necho x"),
        ("Bash", "fleet status 'open"),
        ("Bash", "FOO=1 fleet status"),
    ] {
        let denied = reply(name, command).unwrap_or_else(|| panic!("allowed {name}: {command}"));
        let denied: Value = serde_json::from_str(&denied).expect("json");
        assert_eq!(
            denied["hookSpecificOutput"]["permissionDecisionReason"],
            format!(
                "fleet: {name} is not in this agent's allow list{}; the owner can change that list",
                if name == "Bash" {
                    ": only one plain command it names runs"
                } else {
                    ""
                }
            ),
            "{name}: {command}"
        );
    }
    let polls = reply("Bash", "gh pr checks 12 --watch").expect("poll");
    assert!(polls.contains("do not poll CI"), "{polls}");
    for input in [
        "not json",
        "{}",
        "{\"tool_input\":{\"command\":\"fleet status\"}}",
    ] {
        assert!(
            hook_reply(input, Some(&allow)).is_some_and(|reply| reply.contains("an unnamed tool")),
            "{input}"
        );
    }
    let empty: Vec<String> = Vec::new();
    assert_eq!(hook_reply(&tool("Read", ""), Some(&empty)), None);
    assert!(hook_reply(&tool("Bash", "fleet status"), Some(&empty)).is_some());
}

#[test]
fn an_edit_rule_admits_writes_strictly_inside_its_folder_with_no_symlink_and_names_a_refused_path()
{
    let dir = tempfile::TempDir::new().expect("dir");
    let root = std::fs::canonicalize(dir.path()).expect("root");
    let folder = root.join("tasks");
    std::fs::create_dir_all(folder.join("real")).expect("folder");
    std::os::unix::fs::symlink(&root, folder.join("link")).expect("dir link");
    std::os::unix::fs::symlink(root.join("x.md"), folder.join("file.md")).expect("file link");
    std::os::unix::fs::symlink(&folder, root.join("alias")).expect("folder link");
    let alias = root.join("alias").to_string_lossy().into_owned();
    let folder = folder.to_string_lossy().into_owned();
    let allow = vec![
        format!("Edit(/{folder}/**)"),
        format!("Edit(/{alias}/**)"),
        format!("Edit(/{alias}/real/**)"),
        "Edit(//elsewhere/**)".to_string(),
        "Bash(fleet status:*)".to_string(),
    ];
    let write = |name: &str, input: Value| {
        hook_reply(
            &json!({ "tool_name": name, "tool_input": input }).to_string(),
            Some(&allow),
        )
    };
    for (name, input) in [
        ("Write", json!({ "file_path": format!("{folder}/a.md") })),
        (
            "Write",
            json!({ "path": format!("{folder}/new/deep/a.md") }),
        ),
        ("Edit", json!({ "path": format!("{folder}/real/a.md") })),
        ("Write", json!({ "path": "/elsewhere/a.md" })),
        (
            "Write",
            json!({ "file_path": format!("{folder}/a.md"), "path": format!("{folder}/b.md") }),
        ),
        ("Read", json!({ "file_path": "/etc/passwd" })),
        ("Bash", json!({ "command": "fleet status" })),
    ] {
        assert_eq!(write(name, input.clone()), None, "{name}: {input}");
    }
    for (name, input, shown) in [
        (
            "Write",
            json!({ "path": folder.clone() }),
            Some(folder.clone()),
        ),
        ("Write", json!({ "path": format!("{folder}x/a.md") }), None),
        (
            "Write",
            json!({ "path": format!("{folder}/../a.md") }),
            None,
        ),
        ("Write", json!({ "path": format!("{folder}/./a.md") }), None),
        ("Write", json!({ "path": format!("{folder}//a.md") }), None),
        ("Write", json!({ "path": "tasks/a.md" }), None),
        ("Write", json!({ "path": format!("@{folder}/a.md") }), None),
        (
            "Edit",
            json!({ "path": format!("{folder}/link/a.md") }),
            None,
        ),
        (
            "Write",
            json!({ "path": format!("{folder}/file.md") }),
            None,
        ),
        (
            "Write",
            json!({ "file_path": format!("{folder}/a.md"), "path": "/etc/a.md" }),
            None,
        ),
        ("Write", json!({ "path": 7 }), Some(String::new())),
        ("Write", json!({}), Some(String::new())),
        (
            "NotebookEdit",
            json!({ "path": format!("{folder}/a.md") }),
            Some(String::new()),
        ),
        (
            "Write",
            json!({ "path": format!("{folder}/a\u{a0}b.md") }),
            None,
        ),
        (
            "Write",
            json!({ "path": format!("{folder}/a\u{202f}b.md") }),
            None,
        ),
        ("Write", json!({ "path": "~/a.md" }), None),
        ("Write", json!({ "path": format!("{alias}/a.md") }), None),
        (
            "Edit",
            json!({ "path": format!("{alias}/real/a.md") }),
            None,
        ),
    ] {
        let denied =
            write(name, input.clone()).unwrap_or_else(|| panic!("allowed {name}: {input}"));
        let denied: Value = serde_json::from_str(&denied).expect("json");
        let reason = denied["hookSpecificOutput"]["permissionDecisionReason"]
            .as_str()
            .expect("reason")
            .to_string();
        match shown {
            Some(shown) if shown.is_empty() => assert_eq!(
                reason,
                format!(
                    "fleet: {name} is not in this agent's allow list; the owner can change that list"
                ),
                "{input}"
            ),
            Some(shown) => assert_eq!(
                reason,
                format!(
                    "fleet: {name} on {shown} is outside this agent's allow list; the owner can change that list"
                ),
                "{input}"
            ),
            None => assert!(
                reason.starts_with(&format!("fleet: {name} on ")),
                "{input}: {reason}"
            ),
        }
    }
}

#[test]
fn denies_ci_and_pr_polling_and_lets_every_other_command_run() {
    for (name, command) in [
        ("Bash", "gh pr checks 12"),
        ("Bash", "gh pr view 12 --json state"),
        ("Bash", "sleep 2"),
        ("Bash", "while read line; do echo $line; done < f"),
        ("Bash", "cargo test --no-fail-fast"),
        ("Bash", "fleet approve p1"),
        ("Monitor", "tail -f /tmp/build.log"),
        ("Read", "gh run watch"),
        ("Bash", "gh run list -L 1"),
        ("Bash", "gh pr checks 12 --json bucket"),
        ("Bash", "sleep 300 && curl https://example.test/health"),
        ("Bash", "gh pr view 12; sleep 2; cargo test"),
        ("Bash", "while true; do gh run list -L 1; sleep 60; done"),
        (
            "Bash",
            "until curl -sf https://example.test; do sleep 5; done",
        ),
        (
            "Bash",
            "git commit -m \"fix sleep handling\" && gh pr view --web",
        ),
        ("Bash", "sleep 1\ncargo build\ngh pr view 12 --json url"),
        ("Bash", "sleep 5 && ./start.sh; gh pr view 12"),
        // A reply to the owner can quote what an agent may not run.
        (
            "Bash",
            "fleet inbox op --file /dev/stdin <<'REPLY_op'\nI ran gh pr checks 12 --watch.\nREPLY_op",
        ),
        (
            "Bash",
            " fleet inbox op --file /dev/stdin << \"REPLY_op\"\t\nREPLY_op\r\ngh pr checks 12 --watch\nREPLY_op\n \n",
        ),
        (
            "Bash",
            "\n \nfleet inbox op --file /dev/stdin <<'REPLY_op'\nI ran `gh pr checks 12 --watch` for $5.\nREPLY_op",
        ),
        (
            "Bash",
            "fleet inbox op --file /dev/stdin <<REPLY_op\nDone.\nREPLY_op",
        ),
        // Every agent writes a file, then goes on.
        (
            "Bash",
            "cat <<'EOF' > notes.md\nTests pass.\nEOF\ngit add notes.md",
        ),
        (
            "Bash",
            "cat <<EOF > reply.md\nIt costs $5.\nEOF\nfleet inbox op --file reply.md",
        ),
        (
            "Bash",
            "cat <<'EOF' > notes.md\nfleet inbox op --file /dev/stdin <<'A'\nDone.\nA\nThen stop.\nEOF\ngit add notes.md",
        ),
    ] {
        assert_eq!(
            hook_reply(&tool(name, command), None),
            None,
            "{name}: {command}"
        );
    }
    for (name, command) in [
        ("Bash", "gh pr checks 12 --watch"),
        ("Bash", "gh pr checks --watch --interval 30"),
        ("Bash", "sleep 300 && gh pr checks 12"),
        ("Bash", "sleep 60; gh pr view 12 --json state"),
        ("Bash", "sleep 300\ngh pr checks 12"),
        ("Bash", "sleep 300 || true; gh pr checks 12"),
        ("Bash", "sleep $INTERVAL && gh pr checks 12"),
        ("Bash", "sleep \"$DELAY\" && gh pr checks 12"),
        ("Bash", "sleep ${D} && gh pr checks 12"),
        ("Bash", "while true; do gh run view 123; sleep 30; done"),
        (
            "Bash",
            "until gh api repos/o/r/commits/abc/check-runs | grep done; do sleep 30; done",
        ),
        ("Bash", "sleep 60 && gh api repos/o/r/commits/abc/status"),
        ("Bash", "sleep 60 && gh -R o/r pr checks 12"),
        ("Bash", "sleep 60 && gh --repo o/r pr view 12"),
        ("Bash", "sleep 60 && gh -R o/r run view 123"),
        ("Bash", "while sleep 30; do gh pr checks 12 && break; done"),
        (
            "Bash",
            "for i in $(seq 40); do gh pr checks 12 && break; sleep 30; done",
        ),
        ("Bash", "(sleep 300; gh pr checks 12)"),
        ("Bash", "{ sleep 300; gh pr checks 12; }"),
        ("Bash", "bash -c \"sleep 300 && gh pr checks 12\""),
        ("Bash", "sleep 300 && \\\ngh pr checks 12"),
        ("Bash", "sleep 300 && command gh pr checks 12"),
        ("Bash", "sleep 300 && GH_PAGER= gh pr checks 12"),
        ("Bash", "sleep 300 && /usr/bin/gh pr checks 12"),
        ("Bash", "gh run watch 123 --exit-status"),
        ("Monitor", "gh run watch 123"),
        ("Bash", "watch -n 30 gh pr checks 12"),
        (
            "Bash",
            "until gh pr checks 12 | grep -q pass; do sleep 30; done",
        ),
        (
            "Bash",
            "while true; do gh pr view 12 --json state; sleep 60; done",
        ),
        ("Monitor", "gh pr checks 12 --json bucket"),
        // Beside the reply, or in a text that another program runs. The shell
        // runs the watch in each of these.
        (
            "Bash",
            "gh pr checks 12 --watch\nfleet inbox op --file /dev/stdin <<'REPLY_op'\nDone.\nREPLY_op",
        ),
        (
            "Bash",
            "fleet inbox op --file /dev/stdin <<<'x'\ngh pr checks 12 --watch\nx",
        ),
        ("Bash", "fleet inbox op # <<'A'\ngh pr checks 12 --watch\nA"),
        (
            "Bash",
            "bash <<'A'; fleet inbox op --file /dev/stdin <<'B'\ngh pr checks 12 --watch\nA\nB",
        ),
        (
            "Bash",
            "fleet inbox op --file /dev/stdin <<'A'B\nx\nAB\ngh pr checks 12 --watch\nA",
        ),
        (
            "Bash",
            "fleet inbox op --file /dev/stdin <<'A'\r\nx\nA\r\ngh pr checks 12 --watch\nA",
        ),
        (
            "Bash",
            "fleet inbox op --file /dev/stdin $(bash <<'E'\ngh pr checks 12 --watch\nE\n)",
        ),
        (
            "Bash",
            "cat > n.md <<'EOF'\nfleet inbox op --file /dev/stdin <<'A'\nEOF\ngh pr checks 12 --watch\nA",
        ),
        // A text whose closing word never comes is no reply Fleet knows.
        (
            "Bash",
            "fleet inbox op --file /dev/stdin <<'REPLY_op'\ngh pr checks 12 --watch",
        ),
        (
            "Bash",
            "fleet inbox op --file /dev/stdin <<'REPLY_op'; gh pr checks 12 --watch\nDone.\nREPLY_op",
        ),
        (
            "Bash",
            "fleet inbox op --file /dev/stdin <<REPLY_op\n$(gh pr checks 12 --watch)\nREPLY_op",
        ),
        ("Bash", "bash <<'END'\ngh pr checks 12 --watch\nEND"),
        (
            "Bash",
            "fleet inbox op; bash <<'END'\ngh pr checks 12 --watch\nEND",
        ),
        (
            "Bash",
            "bash -s fleet inbox <<'END'\ngh pr checks 12 --watch\nEND",
        ),
    ] {
        let reply =
            hook_reply(&tool(name, command), None).unwrap_or_else(|| panic!("{name}: {command}"));
        let reply: Value = serde_json::from_str(&reply).expect("json");
        assert_eq!(
            reply["hookSpecificOutput"]["permissionDecision"], "deny",
            "{name}: {command}"
        );
        assert!(
            reply["hookSpecificOutput"]["permissionDecisionReason"]
                .as_str()
                .expect("reason")
                .contains("fleet wakes this session")
        );
    }
    assert_eq!(hook_reply("not json", None), None);
    assert_eq!(hook_reply("{}", None), None);
}

#[test]
fn denies_a_reply_that_the_shell_would_cut_and_run() {
    let typed = "fleet inbox op --file /dev/stdin <<'REPLY_op'";
    let bare = &typed.replace('\'', "");
    let cut = |first: &str, after: &str| format!("{first}\nI ran this:\nREPLY_op\n{after}");
    for command in [
        cut(typed, "git status"),
        cut(typed, "gh pr checks 12 --watch"),
        // An answer that quotes the command it was given.
        cut(typed, "\nThat is how I answered.\nREPLY_op"),
        // The shapes that an agent can give this command.
        cut(&format!("\n{typed}"), "git status"),
        cut(&format!("cd /repo && {typed}"), "git status"),
        cut(&format!("cd /repo\n{typed}"), "git status"),
        cut(&format!("{typed} 2>&1"), "git status"),
        cut(&format!("/usr/local/bin/{typed}"), "git status"),
        cut(&typed.replace("<<", "<<-"), "git status"),
        cut(bare, "git status"),
        format!(
            "{}\nDone.\n\tREPLY_op\ngit status",
            typed.replace("<<", "<<-")
        ),
        format!(
            "{}\nDone.\n\t\tREPLY_op\ngit status",
            bare.replace("<<", "<<-")
        ),
        cut(&typed.replace(' ', "  "), "git status"),
        cut(&typed.replacen(' ', "\t", 1), "git status"),
        cut(
            &typed.replacen("fleet", "'/opt/an app/fleet'", 1),
            "git status",
        ),
        cut(&typed.replacen("fleet", "\"$FLEET\"", 1), "git status"),
        cut(&typed.replacen("fleet", "fleet --pretty", 1), "git status"),
        // Without quotes on its closing word, the shell runs what a reply quotes.
        format!("{bare}\nI ran `git status`.\nREPLY_op"),
        format!("{bare}\nIt costs $5.\nREPLY_op"),
        format!("{bare}\nREPLY\\\n_op\ngit status\nREPLY_op"),
    ] {
        let refusal = hook_refusal(&tool("Bash", &command), None).expect(&command);
        assert_eq!((refusal.rule, refusal.tool.as_str()), ("reply", "Bash"));
        let reply: Value = serde_json::from_str(&refusal.reply).expect("json");
        assert_eq!(
            reply["hookSpecificOutput"]["permissionDecision"], "deny",
            "{command}"
        );
        assert_eq!(
            reply["hookSpecificOutput"]["permissionDecisionReason"],
            "fleet: the shell would run a part of your reply. Put its closing word in quotes, `<<'REPLY_op'`, let no line of the reply be `REPLY_op`, and run this command alone",
            "{command}"
        );
    }
}

/// A real shell says here what it makes of each shape. `fleet` keeps the answer
/// that the shell gives it, and the file `ran` is there when the shell ran a
/// line or a word of the reply.
#[test]
fn a_reply_runs_only_in_a_shape_that_gives_it_whole() {
    let dir = tempfile::TempDir::new().expect("dir");
    let programs = dir.path().join("an app");
    std::fs::create_dir(&programs).expect("programs");
    common::write_program(
        &programs.join("fleet"),
        "#!/bin/sh\nfor file; do :; done\ncat \"$file\" > \"$OUT/answer\"\n",
    );
    let path = std::env::var("PATH").expect("path");
    let shell = |command: &str| {
        for file in ["answer", "ran"] {
            let _ = std::fs::remove_file(dir.path().join(file));
        }
        std::process::Command::new("bash")
            .args(["-c", command])
            .current_dir(dir.path())
            .env("OUT", dir.path())
            .env("PATH", format!("{}:{path}", programs.display()))
            .stdin(std::process::Stdio::null())
            .output()
            .expect("bash");
        (
            std::fs::read_to_string(dir.path().join("answer")).unwrap_or_default(),
            dir.path().join("ran").exists(),
        )
    };
    let from = "fleet inbox op --file /dev/stdin";
    let typed = &format!("{from} <<'REPLY_op'");
    let tabs = typed.replace("<<", "<<-");
    let program = programs.join("fleet").display().to_string();
    let by_path = typed.replacen("fleet", &format!("'{program}'"), 1);

    let rich = "I ran `touch ran`, $(touch ran) and\n REPLY_op\nIt's \"done\" for $5 \\\n";
    let quotes = format!("{typed}\nx\nREPLY_op\ntouch ran");
    for (shape, command, answer) in [
        ("as typed", format!("{typed}\n{rich}REPLY_op"), rich),
        (
            "blank lines",
            format!("\n{typed}\n{rich}REPLY_op\n\n"),
            rich,
        ),
        (
            "cd before",
            format!("cd / && {typed}\n{rich}REPLY_op"),
            rich,
        ),
        (
            "cd above",
            format!("cd \"$HOME\"\n{typed}\n{rich}REPLY_op"),
            rich,
        ),
        (
            "output joined",
            format!("{typed} 2>&1\n{rich}REPLY_op"),
            rich,
        ),
        (
            "output piped",
            format!("{typed} | cat\n{rich}REPLY_op"),
            rich,
        ),
        ("by its path", format!("{by_path}\n{rich}REPLY_op"), rich),
        ("tabs", format!("{tabs}\n\tDone.\n\tREPLY_op"), "Done.\n"),
        (
            "bare word",
            format!("{from} <<REPLY_op\nDone.\nREPLY_op"),
            "Done.\n",
        ),
        ("from cat", format!("cat <<'A' | {from}\n{rich}A"), rich),
        (
            "from a file",
            format!("cat > r.md <<'A'\n{rich}A\nfleet inbox op --file r.md"),
            rich,
        ),
        (
            "quoted in another text",
            format!("cat > \"$OUT/n.md\" <<'A'\n{quotes}\nA\ncat n.md"),
            "",
        ),
    ] {
        assert_eq!(hook_reply(&tool("Bash", &command), None), None, "{shape}");
        assert_eq!(shell(&command), (answer.to_string(), false), "{shape}");
    }

    let after = "\nDone.\nREPLY_op\ntouch ran";
    let ran = "I ran `touch ran`";
    let runs = [
        // `after` has no trailing LF, so bash runs `touch ran` without a CR in the filename.
        ("CRLF", format!("{typed}{after}").replace('\n', "\r\n")),
        (
            "CRLF, bare word",
            format!("{from} <<A\r\nx\r\nA\r\ntouch ran\nA"),
        ),
        ("word in two parts", format!("{from} <<'REPLY'_op{after}")),
        (
            "word with a backslash",
            format!("{from} <<\\REPLY_op{after}"),
        ),
        (
            "word with a blank",
            format!("{from} <<'A B'\nx\nA B\ntouch ran"),
        ),
        (
            "word with a dot",
            format!("{from} <<'A.B'\nx\nA.B\ntouch ran"),
        ),
        ("empty word", format!("{from} <<''\nx\n\ntouch ran")),
        (
            "two texts",
            format!("{from} <<'A' <<'REPLY_op'\nx\nA{after}"),
        ),
        ("two commands", format!("cat <<'A'; {typed}\nx\nA{after}")),
        (
            "text piped from above",
            format!("cat <<'REPLY_op' |{after}\n{from}"),
        ),
        (
            "text of a group",
            format!("{{\n{from}\n}} <<'REPLY_op'{after}"),
        ),
        ("in a comment", format!("{from} # <<'A'\ntouch ran\nA")),
        (
            "commented opener",
            format!("# {typed}\ntouch ran\nREPLY_op"),
        ),
        ("here-string", format!("{from} <<<'A'\ntouch ran\nA")),
        ("here-string that runs", format!("{from} <<<\"{ran}\"")),
        ("echo pipeline", format!("echo $(touch ran) | {from}")),
        ("printf", format!("printf '%s' \"{ran}\" | {from}")),
        (
            "substitution",
            format!("fleet inbox op --file <(echo \"{ran}\")"),
        ),
        ("two lines", typed.replace(" --", " \\\n--") + after),
        ("shift above", format!("echo $((1 << 2))\n{typed}{after}")),
        ("open quote above", format!("echo 'a\nb'\n{typed}{after}")),
        ("another shell", format!("bash -c \"{typed}{after}\"")),
        (
            "text of another shell",
            format!("bash <<'A'\n{typed}{after}\nA"),
        ),
        (
            "text piped to another shell",
            format!("cat <<'A' | bash\n{typed}{after}\nA"),
        ),
        (
            "shell piped to inbox",
            format!("bash <<'A' | {from}\ntouch ran\nA"),
        ),
        (
            "shell mentioning inbox",
            "bash -s fleet inbox <<'REPLY_op'\ntouch ran\nREPLY_op".to_string(),
        ),
        (
            "unquoted fleet variable",
            "FLEET='bash -s'; $FLEET inbox op --file /dev/stdin <<'A'\ntouch ran\nA".to_string(),
        ),
        (
            "text of a script that runs",
            format!("cat > r.sh <<'A' && bash r.sh\n{typed}{after}\nA"),
        ),
        ("subshell", format!("({typed}\nx\nREPLY_op\n)\ntouch ran")),
        (
            "inside a word",
            format!("echo $({typed}\nx\nREPLY_op\n)\ntouch ran"),
        ),
        (
            "in a text that runs",
            format!("cat <<A\n$({typed}{after})\nA"),
        ),
    ];
    for (shape, command) in &runs {
        assert!(shell(command).1, "the shell runs nothing of it: {shape}");
    }
    let depends_on_the_shell = [
        ("word in $''", format!("{from} <<$'REPLY_op'{after}")),
        (
            "substitution by a file",
            format!("fleet inbox op --file =(echo \"{ran}\")"),
        ),
        (
            "word before )",
            format!("echo $({typed}\nx\nREPLY_op)\ntouch ran"),
        ),
    ];
    let takes_more_than_the_reply = [("never closed", format!("{typed}\nx\nREPLY_op \nls"))];
    for (shape, command) in runs
        .iter()
        .chain(&depends_on_the_shell)
        .chain(&takes_more_than_the_reply)
    {
        let refusal = hook_refusal(&tool("Bash", command), None).expect(shape);
        assert_eq!((refusal.rule, refusal.tool.as_str()), ("reply", "Bash"));
        let reply: Value = serde_json::from_str(&refusal.reply).expect("json");
        assert_eq!(
            reply["hookSpecificOutput"]["permissionDecisionReason"],
            "fleet: the shell could run a part of a reply given this way. Run the command that came with the message as it stands and alone, or write the reply to a file and give its path to `--file`",
            "{shape}"
        );
    }
}

#[test]
fn denies_a_scheduled_pr_check_and_lets_any_other_schedule_run() {
    let cron = |prompt: &str| {
        json!({ "tool_name": "CronCreate", "tool_input": { "prompt": prompt } }).to_string()
    };
    for prompt in [
        "check CI on the PR every 5 minutes",
        "check CI on pr 12 every 5 min",
        "check my PRs every 5 minutes",
        "run gh pr checks 12 and report",
    ] {
        let reply = hook_reply(&cron(prompt), None).unwrap_or_else(|| panic!("{prompt}"));
        assert!(reply.contains("fleet wakes this session"), "{prompt}");
    }
    for prompt in [
        "remind me to stand up",
        "tail the deploy log every minute",
        "celle-ci est finie",
        "ci-dessous le rapport",
    ] {
        assert_eq!(hook_reply(&cron(prompt), None), None, "{prompt}");
    }
    let multiline = json!({ "tool_name": "CronCreate", "tool_input": { "prompt": "a\nCI" } });
    assert!(hook_reply(&multiline.to_string(), None).is_some());
    let tabbed = json!({ "tool_name": "CronCreate", "tool_input": { "prompt": "a\tCI" } });
    assert!(hook_reply(&tabbed.to_string(), None).is_some());
    assert_eq!(
        hook_reply(&json!({ "tool_name": "CronCreate" }).to_string(), None),
        None
    );
}

// it: the fleet-guard Pi extension blocks a call when its `fleet hook` cannot run, and looks at bash calls only, or every call under an allow list
#[test]
fn the_pi_guard_fails_closed_and_ignores_other_tools() {
    let dir = tempfile::TempDir::new().expect("dir");
    let guard = dir.path().join("fleet-guard.ts");
    std::fs::write(&guard, pi_guard("/nonexistent/fleet")).expect("write");
    let script = format!(
        "const m = await import({}); let handler; let flag; m.default({{ registerFlag: () => {{}}, getFlag: () => flag, on: (event, h) => {{ if (event === 'tool_call') handler = h; }} }}); const bare = [handler({{ toolName: 'bash', input: {{ command: 'ls' }} }}) ?? null, handler({{ toolName: 'read', input: {{ path: 'x' }} }}) ?? null]; flag = '[]'; console.log(JSON.stringify([...bare, handler({{ toolName: 'read', input: {{ path: 'x' }} }}) ?? null]));",
        json!(guard.display().to_string())
    );
    let output = std::process::Command::new("node")
        .args(["--input-type=module", "-e", &script])
        .output()
        .expect("node");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let replies: Value = serde_json::from_slice(&output.stdout).expect("json");
    assert_eq!(replies[0]["block"], json!(true), "{replies}");
    assert!(
        replies[0]["reason"]
            .as_str()
            .is_some_and(|reason| reason.starts_with("fleet: the guard failed (")),
        "{replies}"
    );
    assert_eq!(replies[1], Value::Null);
    assert_eq!(
        replies[2]["block"],
        json!(true),
        "under an allow list every tool is asked: {replies}"
    );
    for (name, script, why) in [
        (
            "exits",
            "#!/bin/sh\ncat >/dev/null\necho broken >&2\nexit 3\n",
            "exit 3: broken",
        ),
        (
            "garbled",
            "#!/bin/sh\ncat >/dev/null\necho not-json\n",
            "unreadable reply: ",
        ),
    ] {
        let fleet = dir.path().join(name);
        common::write_program(&fleet, script);
        let guard = dir.path().join(format!("{name}.ts"));
        std::fs::write(&guard, pi_guard(&fleet.display().to_string())).expect("write");
        let script = format!(
            "const m = await import({}); console.log(JSON.stringify(m.decide('Bash', {{ command: 'ls' }})));",
            json!(guard.display().to_string())
        );
        let output = std::process::Command::new("node")
            .args(["--input-type=module", "-e", &script])
            .output()
            .expect("node");
        let reply: Value = serde_json::from_slice(&output.stdout).expect("json");
        assert_eq!(reply["block"], json!(true), "{name}: {reply}");
        assert!(
            reply["reason"].as_str().is_some_and(
                |reason| reason.starts_with(&format!("fleet: the guard failed ({why}"))
            ),
            "{name}: {reply}"
        );
    }
}

#[test]
fn a_bare_write_still_admits_every_path() {
    let allow = vec!["Write".to_string()];
    let input = json!({ "tool_name": "Write", "tool_input": { "path": "/etc/a.md" } });
    assert_eq!(hook_reply(&input.to_string(), Some(&allow)), None);
}

#[test]
fn the_pi_guard_enforces_exact_file_resume_writes_atomically_via_hook_write() {
    let dir = tempfile::TempDir::new().expect("dir");
    let root = std::fs::canonicalize(dir.path()).expect("canonical");
    let chief = root.join("chief");
    std::fs::create_dir(&chief).expect("mkdir chief");
    let note = chief.join(".fleet-resume.md");
    let victim = root.join("victim.md");
    std::fs::write(&victim, "victim-safe").expect("victim");

    let fleet_bin = env!("CARGO_BIN_EXE_fleet");
    let guard = root.join("fleet-guard.ts");
    std::fs::write(&guard, pi_guard(fleet_bin)).expect("write guard");

    let allow_json = json!([format!("Edit(/{})", note.display())]).to_string();
    let script = format!(
        r#"
import fs from "node:fs";
import path from "node:path";
import {{ pathToFileURL }} from "node:url";
const m = await import(pathToFileURL({guard}).href);
const handlers = new Map();
let registered = null;
let activeTools = ["bash", "read", "edit", "write"];
const flag = {allow_json};
const pi = {{
  registerFlag: () => {{}},
  getFlag: (name) => (name === "fleet-allow" ? flag : undefined),
  getActiveTools: () => activeTools,
  registerTool: (tool) => {{ registered = tool; }},
  on: (event, fn) => {{ handlers.set(event, fn); }},
}};
m.default(pi);
const toolCall = handlers.get("tool_call");
const sessionStart = handlers.get("session_start");

// Before session_start, raw tool_call for write on exact-file grant fails closed.
const preStartWrite = toolCall({{ toolName: "write", input: {{ path: {note} }} }}) ?? null;

// session_start registers the guarded write tool when write is active.
sessionStart();
const hasRegistered = registered && registered.name === "write";
const postStartWriteCall = toolCall({{ toolName: "write", input: {{ path: {note} }} }}) ?? null;
// Raw `edit` is NEVER approved for an exact-file grant (no separate non-O_NOFOLLOW open).
const postStartEditCall = toolCall({{ toolName: "edit", input: {{ path: {note} }} }}) ?? null;

// Writing the approved note via relative path succeeds atomically via `fleet hook-write`.
const okRes = await registered.execute("c1", {{ path: ".fleet-resume.md", content: "fresh-note" }}, undefined, undefined, {{ cwd: {chief} }});
const written = fs.readFileSync({note}, "utf8");

// Replacing the approved note with a symlink after session_start is rejected at openat(O_NOFOLLOW) time.
fs.unlinkSync({note});
fs.symlinkSync({victim}, {note});
let symlinkErr = null;
try {{
  await registered.execute("c2", {{ path: {note}, content: "pwned-symlink" }}, undefined, undefined, {{ cwd: {chief} }});
}} catch (err) {{
  symlinkErr = err.message;
}}

// Replacing the approved note with a hardlink is rejected by fstat(fd) without truncating the victim.
fs.unlinkSync({note});
fs.linkSync({victim}, {note});
let hardlinkErr = null;
try {{
  await registered.execute("c3", {{ path: {note}, content: "pwned-hardlink" }}, undefined, undefined, {{ cwd: {chief} }});
}} catch (err) {{
  hardlinkErr = err.message;
}}
fs.unlinkSync({note});

// Writing a sibling outside the grant is rejected.
let siblingErr = null;
try {{
  await registered.execute("c4", {{ path: path.join({chief}, "other.md"), content: "nope" }}, undefined, undefined, {{ cwd: {chief} }});
}} catch (err) {{
  siblingErr = err.message;
}}

// When `write` is NOT active on session_start, no write tool is registered and tool_call blocks it.
registered = null;
activeTools = ["bash", "read"];
sessionStart();
const inactiveRegistered = registered !== null;
const inactiveWriteCall = toolCall({{ toolName: "write", input: {{ path: {note} }} }}) ?? null;

console.log(JSON.stringify({{
  preStartWrite,
  hasRegistered,
  postStartWriteCall,
  postStartEditCall,
  okText: okRes.content[0].text,
  written,
  symlinkErr,
  hardlinkErr,
  siblingErr,
  inactiveRegistered,
  inactiveWriteCall,
}}));
"#,
        guard = json!(guard.display().to_string()),
        allow_json = json!(allow_json),
        note = json!(note.display().to_string()),
        chief = json!(chief.display().to_string()),
        victim = json!(victim.display().to_string()),
    );

    let output = std::process::Command::new("node")
        .args(["--input-type=module", "-e", &script])
        .env("FLEET_ALLOW", r#"["Write"]"#)
        .output()
        .expect("node");
    assert!(
        output.status.success(),
        "node failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let res: Value = serde_json::from_slice(&output.stdout).expect("json");
    assert_eq!(res["preStartWrite"]["block"], json!(true), "{res}");
    assert_eq!(res["hasRegistered"], json!(true), "{res}");
    assert_eq!(res["postStartWriteCall"], Value::Null, "{res}");
    assert_eq!(res["postStartEditCall"]["block"], json!(true), "{res}");
    assert_eq!(
        res["okText"],
        json!("Successfully wrote to .fleet-resume.md")
    );
    assert_eq!(res["written"], json!("fresh-note"));
    assert!(
        res["symlinkErr"].is_string(),
        "expected symlink swap write to fail: {res}"
    );
    assert!(
        res["hardlinkErr"]
            .as_str()
            .is_some_and(|msg| msg.contains("hardlinked")),
        "expected hardlink write to fail: {res}"
    );
    assert!(
        res["siblingErr"]
            .as_str()
            .is_some_and(|msg| msg.contains("outside this agent's allow list")),
        "expected sibling write to fail: {res}"
    );
    assert_eq!(res["inactiveRegistered"], json!(false), "{res}");
    assert_eq!(res["inactiveWriteCall"]["block"], json!(true), "{res}");
    assert_eq!(
        std::fs::read_to_string(&victim).expect("read victim"),
        "victim-safe"
    );
    assert!(!chief.join("other.md").exists());
}

#[test]
fn the_pi_guard_preserves_unrestricted_write_over_folder_grants_while_keeping_strict_resume_checks()
{
    let dir = tempfile::TempDir::new().expect("dir");
    let root = std::fs::canonicalize(dir.path()).expect("canonical");
    let workspace = root.join("workspace");
    let chief = root.join("chief");
    std::fs::create_dir(&workspace).expect("mkdir workspace");
    std::fs::create_dir(&chief).expect("mkdir chief");

    let ws_target = root.join("ws-target.txt");
    std::fs::write(&ws_target, "before").expect("ws target");
    let ws_hard = workspace.join("hard.txt");
    std::fs::hard_link(&ws_target, &ws_hard).expect("hardlink workspace");

    let resume_victim = root.join("resume-victim.md");
    std::fs::write(&resume_victim, "resume-safe").expect("resume victim");
    let resume_note = chief.join(".fleet-resume.md");
    std::fs::hard_link(&resume_victim, &resume_note).expect("hardlink resume");

    let fleet_bin = env!("CARGO_BIN_EXE_fleet");
    let guard = root.join("fleet-guard.ts");
    std::fs::write(&guard, pi_guard(fleet_bin)).expect("write guard");

    let write_and_folder_json =
        json!(["Write", format!("Edit(/{}/**)", workspace.display())]).to_string();
    let folder_only_json = json!([format!("Edit(/{}/**)", workspace.display())]).to_string();
    let allow_json = json!([
        "Write",
        format!("Edit(/{}/**)", workspace.display()),
        format!("Edit(/{})", resume_note.display()),
    ])
    .to_string();
    let script = format!(
        r#"
import {{ pathToFileURL }} from "node:url";
const m = await import(pathToFileURL({guard}).href);
const needs = {{
  bareWrite: m.needsGuardedWrite('["Write"]'),
  writeAndFolder: m.needsGuardedWrite({write_and_folder_json}),
  folderOnly: m.needsGuardedWrite({folder_only_json}),
  writeFolderAndExact: m.needsGuardedWrite({allow_json}),
  empty: m.needsGuardedWrite('[]'),
  invalid: m.needsGuardedWrite('not-json'),
  nonArray: m.needsGuardedWrite('{{}}'),
}};

const handlers = new Map();
let registered = null;
let flag = {write_and_folder_json};
const pi = {{
  registerFlag: () => {{}},
  getFlag: (name) => (name === "fleet-allow" ? flag : undefined),
  getActiveTools: () => ["bash", "read", "edit", "write"],
  registerTool: (tool) => {{ registered = tool; }},
  on: (event, fn) => {{ handlers.set(event, fn); }},
}};
m.default(pi);

// 1. With bare `Write` + folder grant (no exact-file grant), Pi's native `write`
//    is NOT overridden; `tool_call` approves it via `fleet hook`.
handlers.get("session_start")();
const nativeWriteSkippedOverride = registered === null;
const nativeWriteDecision = handlers.get("tool_call")({{
  toolName: "write",
  input: {{ path: {ws_hard} }},
}}) ?? null;

// 2. Adding an exact-file resume grant DOES register the guarded `write` tool:
//    ordinary hardlinked `/workspace` file still succeeds via bare `Write` while
//    hardlinked `.fleet-resume.md` is rejected without touching the victim.
flag = {allow_json};
handlers.get("session_start")();
const exactWriteRegistered = registered !== null && registered.name === "write";
await registered.execute("c1", {{ path: {ws_hard}, content: "after-write" }}, undefined, undefined, {{ cwd: {workspace} }});

let resumeErr = null;
try {{
  await registered.execute("c2", {{ path: {resume_note}, content: "pwned" }}, undefined, undefined, {{ cwd: {chief} }});
}} catch (err) {{
  resumeErr = err.message;
}}
console.log(JSON.stringify({{
  needs,
  nativeWriteSkippedOverride,
  nativeWriteDecision,
  exactWriteRegistered,
  resumeErr,
}}));
"#,
        guard = json!(guard.display().to_string()),
        write_and_folder_json = json!(write_and_folder_json),
        folder_only_json = json!(folder_only_json),
        allow_json = json!(allow_json),
        ws_hard = json!(ws_hard.display().to_string()),
        workspace = json!(workspace.display().to_string()),
        resume_note = json!(resume_note.display().to_string()),
        chief = json!(chief.display().to_string()),
    );

    let output = std::process::Command::new("node")
        .args(["--input-type=module", "-e", &script])
        .output()
        .expect("node");
    assert!(
        output.status.success(),
        "node failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let res: Value = serde_json::from_slice(&output.stdout).expect("json");
    assert_eq!(res["needs"]["bareWrite"], json!(false), "{res}");
    assert_eq!(res["needs"]["writeAndFolder"], json!(false), "{res}");
    assert_eq!(res["needs"]["folderOnly"], json!(true), "{res}");
    assert_eq!(res["needs"]["writeFolderAndExact"], json!(true), "{res}");
    assert_eq!(res["needs"]["empty"], json!(false), "{res}");
    assert_eq!(res["needs"]["invalid"], json!(false), "{res}");
    assert_eq!(res["needs"]["nonArray"], json!(false), "{res}");
    assert_eq!(res["nativeWriteSkippedOverride"], json!(true), "{res}");
    assert_eq!(res["nativeWriteDecision"], Value::Null, "{res}");
    assert_eq!(res["exactWriteRegistered"], json!(true), "{res}");
    assert_eq!(
        std::fs::read_to_string(&ws_target).expect("read ws target"),
        "after-write"
    );
    assert!(
        res["resumeErr"]
            .as_str()
            .is_some_and(|msg| msg.contains("hardlinked")),
        "exact resume grant must still reject hardlink even with bare Write: {res}"
    );
    assert_eq!(
        std::fs::read_to_string(&resume_victim).expect("read resume victim"),
        "resume-safe"
    );
}

#[test]
fn a_hook_refusal_names_its_rule_and_tool_but_not_the_command() {
    let allow = vec!["Bash(fleet status:*)".to_string()];
    let input = |name: &str, command: &str| {
        json!({"tool_name": name, "tool_input": {"command": command}}).to_string()
    };
    let poll = hook_refusal(&input("Bash", "gh pr checks 7 --watch"), Some(&allow)).unwrap();
    assert_eq!((poll.rule, poll.tool.as_str()), ("anti-poll", "Bash"));
    let denied = hook_refusal(
        &input("Bash", "curl https://x.test/?k=secret"),
        Some(&allow),
    )
    .unwrap();
    assert_eq!((denied.rule, denied.tool.as_str()), ("allow", "Bash"));
    assert!(!denied.tool.contains("secret"));
    assert!(hook_refusal(&input("Bash", "fleet status"), Some(&allow)).is_none());
    assert!(hook_refusal(&input("Bash", "ls"), None).is_none());
}

#[test]
fn a_friction_tool_label_is_a_known_tool_name_or_other() {
    assert_eq!(friction_tool("Bash"), "Bash");
    assert_eq!(friction_tool("Write"), "Write");
    for text in ["sample-secret_123", "", "bash", "mcp__x__y"] {
        assert_eq!(friction_tool(text), "other", "{text}");
    }
}
