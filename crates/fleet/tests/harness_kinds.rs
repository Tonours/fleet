//! Port of `test/harness-kinds.test.ts`.

use fleet::config::schema::{HarnessKind, HarnessProfile};
use fleet::harness::kinds::{
    HarnessExit, HarnessResult, Usage, chief_pane_profile, harness_args, parse_harness_output,
    plan_adversary, review_observer, with_allow, with_pi_guard,
};
use std::fs;
use std::path::Path;

fn fixture(name: &str) -> String {
    fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/harness")
            .join(name),
    )
    .expect("fixture")
}

fn exit(lines: &str, exit_code: Option<i32>, stderr_tail: &str) -> HarnessExit {
    HarnessExit {
        lines: lines.split('\n').map(str::to_string).collect(),
        exit_code,
        signal: exit_code.is_none().then(|| "SIGKILL".to_string()),
        stderr_tail: stderr_tail.to_string(),
    }
}

fn parse(kind: HarnessKind, name: &str, code: i32) -> HarnessResult {
    parse_harness_output(kind, &exit(&fixture(name), Some(code), ""))
}

fn profile(kind: HarnessKind, model: Option<&str>, args: &[&str]) -> HarnessProfile {
    HarnessProfile {
        kind,
        model: model.map(str::to_string),
        args: (!args.is_empty()).then(|| args.iter().map(|arg| (*arg).to_string()).collect()),
        context_limit: None,
    }
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_string()).collect()
}

#[test]
fn chief_note_permission_rejects_pattern_and_unclean_paths() {
    for note in [
        "/tmp/{chief,victim}/.fleet-resume.md",
        "/tmp/a*/.fleet-resume.md",
        "/tmp/(rule)/.fleet-resume.md",
        "/tmp/a\nb/.fleet-resume.md",
        "/tmp/../victim/.fleet-resume.md",
        "relative/.fleet-resume.md",
    ] {
        let actual = chief_pane_profile(profile(HarnessKind::Claude, None, &[]), note);
        assert!(
            !actual
                .args
                .expect("args")
                .iter()
                .any(|arg| arg.starts_with("--allowedTools")),
            "{note:?}"
        );
    }
    let note = "/private/with spaces/exchange/.fleet-resume.md";
    let actual = chief_pane_profile(profile(HarnessKind::Claude, None, &[]), note);
    assert!(
        actual
            .args
            .expect("args")
            .contains(&format!("--allowedTools=Edit(/{note})"))
    );
}

#[test]
fn chief_pane_defaults_preserve_invocation_choices_and_other_harnesses() {
    let note = "/private/fleet/exchange/.fleet-resume.md";
    // Codex stays unchanged.
    let codex = profile(
        HarnessKind::Codex,
        Some("owner-model"),
        &["--", "owner prompt"],
    );
    assert_eq!(chief_pane_profile(codex.clone(), note), codex);

    // Pi gets hygiene defaults + two-arg `--tools` while preserving `--` tail
    // and NOT synthesizing `--fleet-allow` when `allow` is empty.
    let pi = profile(
        HarnessKind::Pi,
        Some("owner-model"),
        &["--", "owner prompt"],
    );
    let pi_actual = chief_pane_profile(pi.clone(), note);
    assert_eq!(pi_actual.model, pi.model);
    let pi_args = pi_actual.args.expect("pi args");
    for flag in [
        "--no-extensions",
        "--no-mcp",
        "--no-skills",
        "--no-prompt-templates",
        "--no-context-files",
        "--no-themes",
    ] {
        assert!(
            pi_args.contains(&flag.to_string()),
            "missing {flag}: {pi_args:?}"
        );
    }
    assert!(
        pi_args
            .windows(2)
            .any(|w| w == ["--tools", "bash,read,edit,write"]),
        "expected two-arg --tools: {pi_args:?}"
    );
    assert!(
        !pi_args.iter().any(|arg| arg.starts_with("--fleet-allow")),
        "empty allow must stay unrestricted: {pi_args:?}"
    );
    assert_eq!(&pi_args[pi_args.len() - 2..], ["--", "owner prompt"]);

    // Pi with `--fleet-allow` normalizes to a single `--fleet-allow` containing
    // the resume note grant; `llama.cpp/*` and `mcp__*` keep required extensions.
    let pi_llama = profile(
        HarnessKind::Pi,
        Some("llama.cpp/qwen3-coder"),
        &[
            "--fleet-allow",
            r#"["Bash(fleet status:*)"]"#,
            "--fleet-allow",
            r#"["Bash(fleet context:*)","mcp__linear__get_issue"]"#,
        ],
    );
    let llama_args = chief_pane_profile(pi_llama, note).args.expect("llama args");
    assert!(!llama_args.contains(&"--no-extensions".to_string()));
    assert!(!llama_args.contains(&"--no-mcp".to_string()));
    assert!(llama_args.contains(&"--no-skills".to_string()));
    assert_eq!(
        llama_args
            .iter()
            .filter(|arg| arg.as_str() == "--fleet-allow")
            .count(),
        1
    );
    let allow_idx = llama_args
        .iter()
        .position(|arg| arg == "--fleet-allow")
        .unwrap();
    let allow_val: serde_json::Value = serde_json::from_str(&llama_args[allow_idx + 1]).unwrap();
    assert_eq!(
        allow_val,
        serde_json::json!([
            "Bash(fleet context:*)",
            "mcp__linear__get_issue",
            format!("Edit(/{note})")
        ])
    );

    // Pi with `--mcp-config` keeps MCP and built-in extensions even with empty allow.
    let pi_mcp = profile(
        HarnessKind::Pi,
        Some("anthropic/claude"),
        &["--mcp-config", "/tmp/mcp.json", "--tools", "bash,read"],
    );
    let mcp_args = chief_pane_profile(pi_mcp, note).args.expect("mcp args");
    assert!(!mcp_args.contains(&"--no-mcp".to_string()));
    assert!(!mcp_args.contains(&"--no-extensions".to_string()));
    assert!(
        !mcp_args
            .windows(2)
            .any(|w| w == ["--tools", "bash,read,edit,write"]),
        "explicit --tools must win: {mcp_args:?}"
    );

    // Pi one-shot hygiene helper keeps non-Pi unchanged and strips Pi host bloat.
    let oneshot = fleet::harness::kinds::pi_oneshot_hygiene(
        profile(HarnessKind::Pi, Some("anthropic/claude"), &[]),
        &["Bash(fleet status:*)".into()],
    );
    let oneshot_args = oneshot.args.expect("oneshot args");
    assert!(oneshot_args.contains(&"--no-extensions".to_string()));
    assert!(oneshot_args.contains(&"--no-mcp".to_string()));
    assert!(oneshot_args.contains(&"--no-skills".to_string()));
    assert!(!oneshot_args.contains(&"--tools".to_string()));
    let oneshot_codemode = fleet::harness::kinds::pi_oneshot_hygiene(
        profile(HarnessKind::Pi, Some("anthropic/claude"), &[]),
        &["codemode".into(), "mcp__linear__get_issue".into()],
    );
    let cm_args = oneshot_codemode.args.expect("codemode args");
    assert!(!cm_args.contains(&"--no-extensions".to_string()));
    assert!(!cm_args.contains(&"--no-mcp".to_string()));
    assert!(cm_args.contains(&"--no-skills".to_string()));

    for tool_flag in ["--tools", "--tools=default"] {
        let original = profile(
            HarnessKind::Claude,
            Some("sonnet"),
            &[
                tool_flag,
                "Read",
                "--effort",
                "medium",
                "--settings",
                r#"{"skillListingBudgetFraction":0.01}"#,
                "--",
                "literal",
            ],
        );
        let actual = chief_pane_profile(original.clone(), note);
        assert_eq!(actual.model, original.model);
        let args = actual.args.expect("args");
        assert!(!args.iter().any(|s| s.starts_with("--tools=Bash")));
        assert_eq!(
            &args[..2],
            ["--settings", r#"{"skillListingBudgetFraction":0.002}"#]
        );
        assert!(args.windows(2).any(|s| s == ["--effort", "medium"]));
        assert!(args.contains(&format!("--allowedTools=Edit(/{note})")));
        assert_eq!(&args[args.len() - 2..], ["--", "literal"]);
    }
    let actual = chief_pane_profile(
        profile(
            HarnessKind::Claude,
            None,
            &["--", "--tools=untrusted-prompt"],
        ),
        note,
    );
    let args = actual.args.expect("args");
    assert!(
        args.iter()
            .any(|s| s.starts_with("--tools=Bash,Read,Write,Edit,"))
    );
    assert_eq!(
        args.last().map(String::as_str),
        Some("--tools=untrusted-prompt")
    );
}

fn ok(text: &str, usage: Option<(u64, u64, u64)>) -> HarnessResult {
    HarnessResult::Ok {
        text: text.to_string(),
        usage: usage.map(|(input, cached, output)| Usage {
            input_tokens: input,
            cached_input_tokens: cached,
            output_tokens: output,
        }),
    }
}

fn failed_containing(result: HarnessResult, needle: &str) {
    match result {
        HarnessResult::Failed { error } => assert!(error.contains(needle), "{error}"),
        other => panic!("expected failure, got {other:?}"),
    }
}

fn failed(error: &str) -> HarnessResult {
    HarnessResult::Failed {
        error: error.to_string(),
    }
}

// it: builds each kind's exact argv, never with the prompt
#[test]
fn builds_each_kinds_exact_argv() {
    let base = [
        "-p",
        "--output-format",
        "stream-json",
        "--verbose",
        "--no-session-persistence",
    ];
    assert_eq!(
        harness_args(&profile(HarnessKind::Claude, None, &[])),
        strings(&base)
    );
    let mut expected = strings(&base);
    expected.extend(strings(&["--model", "opus", "--tools", ""]));
    assert_eq!(
        harness_args(&profile(
            HarnessKind::Claude,
            Some("opus"),
            &["--tools", ""]
        )),
        expected
    );
    assert_eq!(
        harness_args(&profile(
            HarnessKind::Codex,
            Some("gpt"),
            &["-s", "read-only"]
        )),
        strings(&[
            "exec",
            "--json",
            "--skip-git-repo-check",
            "--ephemeral",
            "-m",
            "gpt",
            "-s",
            "read-only",
            "-"
        ])
    );
    assert_eq!(
        harness_args(&profile(HarnessKind::Pi, Some("zai/glm"), &["--offline"])),
        strings(&[
            "-p",
            "--mode",
            "json",
            "--no-session",
            "--model",
            "zai/glm",
            "--offline"
        ])
    );
}

// it: parses claude success and its is_error result
#[test]
fn parses_claude_success_and_its_is_error_result() {
    assert_eq!(
        parse(HarnessKind::Claude, "claude-ok.jsonl", 0),
        ok("pong", Some((10048, 0, 4)))
    );
    failed_containing(
        parse(HarnessKind::Claude, "claude-error.jsonl", 1),
        "no-such-model-xyz",
    );
}

// it: parses codex success and turn.failed
#[test]
fn parses_codex_success_and_turn_failed() {
    assert_eq!(
        parse(HarnessKind::Codex, "codex-ok.jsonl", 0),
        ok("pong", Some((23840, 12288, 5)))
    );
    failed_containing(
        parse(HarnessKind::Codex, "codex-error.jsonl", 1),
        "not supported",
    );
}

// it: parses pi success, a non-stop stopReason and a stderr-only failure
#[test]
fn parses_pi_success_a_non_stop_stop_reason_and_a_stderr_only_failure() {
    assert_eq!(
        parse(HarnessKind::Pi, "pi-ok.jsonl", 0),
        ok("pong", Some((1167, 0, 3)))
    );
    assert_eq!(
        parse(HarnessKind::Pi, "pi-stop-error.jsonl", 0),
        failed("429 Too Many Requests: rate limit reached")
    );
    let tool_round = r#"{"type":"message_end","message":{"role":"assistant","content":[{"type":"toolCall","name":"read"}],"usage":{"input":900,"output":40,"cacheRead":100,"cacheWrite":7,"totalTokens":1047},"stopReason":"toolUse"}}"#;
    let two_rounds = fixture("pi-ok.jsonl").replacen(
        "{\"type\":\"message_end\",\"message\":{\"role\":\"assistant\"",
        &format!("{tool_round}\n{{\"type\":\"message_end\",\"message\":{{\"role\":\"assistant\""),
        1,
    );
    assert_eq!(
        parse_harness_output(HarnessKind::Pi, &exit(&two_rounds, Some(0), "")),
        ok("pong", Some((1167 + 1007, 100, 3 + 40)))
    );
    let truncated =
        fixture("pi-ok.jsonl").replace("\"stopReason\":\"stop\"", "\"stopReason\":\"length\"");
    assert_eq!(
        parse_harness_output(HarnessKind::Pi, &exit(&truncated, Some(0), "")),
        failed("pi stopped: length")
    );
    match parse_harness_output(
        HarnessKind::Pi,
        &exit("", Some(1), &fixture("pi-error.stderr")),
    ) {
        HarnessResult::Failed { error } => assert!(
            error.starts_with(
                "pi exited with code 1: Error: Model \"no-such-provider/no-such-model\" not found"
            ),
            "{error}"
        ),
        other => panic!("{other:?}"),
    }
}

// it: treats a missing final event as an error and ignores non-JSON noise
#[test]
fn treats_a_missing_final_event_as_an_error_and_ignores_noise() {
    for kind in [HarnessKind::Claude, HarnessKind::Codex, HarnessKind::Pi] {
        assert_eq!(
            parse_harness_output(kind, &exit("not json\n[1]\n{}", Some(0), "")),
            failed("no result in harness output")
        );
    }
    let noisy = format!("warning: something\n{}\n}}{{", fixture("claude-ok.jsonl"));
    match parse_harness_output(HarnessKind::Claude, &exit(&noisy, Some(0), "")) {
        HarnessResult::Ok { text, .. } => assert_eq!(text, "pong"),
        other => panic!("{other:?}"),
    }
}

// it: never reports success for a non-zero exit, even with a success stream
#[test]
fn never_reports_success_for_a_non_zero_exit() {
    assert_eq!(
        parse(HarnessKind::Claude, "claude-ok.jsonl", 2),
        failed("claude exited with code 2")
    );
    assert_eq!(
        parse_harness_output(
            HarnessKind::Codex,
            &exit(&fixture("codex-ok.jsonl"), Some(1), "boom\n")
        ),
        failed("codex exited with code 1: boom")
    );
    assert_eq!(
        parse_harness_output(HarnessKind::Pi, &exit("", None, "")),
        failed("pi killed by SIGKILL")
    );
}

// it: omits usage when the harness does not report all counts
#[test]
fn omits_usage_when_the_harness_does_not_report_all_counts() {
    let stream = r#"{"type":"result","is_error":false,"result":"hi","usage":{"input_tokens":1}}"#;
    assert_eq!(
        parse_harness_output(HarnessKind::Claude, &exit(stream, Some(0), "")),
        ok("hi", None)
    );
}

// it: puts an allow list where the harness reads it: first on Pi, before any `--` on Claude, nowhere on Codex or when empty
#[test]
fn puts_the_allow_list_where_each_harness_reads_it() {
    let allow = vec!["Bash(fleet status:*)".to_string(), "Read".to_string()];
    let profile = |kind, args: &[&str]| HarnessProfile {
        kind,
        model: None,
        args: Some(args.iter().map(|arg| arg.to_string()).collect()),
        context_limit: None,
    };
    let args = |p: HarnessProfile| p.args.unwrap_or_default();
    assert_eq!(
        args(with_allow(
            profile(HarnessKind::Pi, &["--name", "--", "rest"]),
            &allow
        )),
        [
            "--fleet-allow",
            "[\"Bash(fleet status:*)\",\"Read\"]",
            "--name",
            "--",
            "rest"
        ]
    );
    assert_eq!(
        args(with_allow(
            profile(HarnessKind::Claude, &["--effort", "low", "--", "rest"]),
            &allow
        )),
        [
            "--effort",
            "low",
            "--allowedTools",
            "Bash(fleet status:*)",
            "Read",
            "--",
            "rest"
        ]
    );
    assert_eq!(
        args(with_allow(
            profile(HarnessKind::Codex, &["-c", "x"]),
            &allow
        )),
        ["-c", "x"]
    );
    assert_eq!(
        args(with_allow(profile(HarnessKind::Pi, &["--name"]), &[])),
        ["--name"]
    );
}

// it: loads the guard extension first in a Pi profile's args, where no option takes it as a value, and leaves other kinds alone
#[test]
fn loads_the_guard_into_a_pi_profile_only() {
    let pi = with_pi_guard(
        profile(HarnessKind::Pi, None, &["--name", "--", "rest"]),
        "/g.ts",
    );
    assert_eq!(
        pi.args,
        Some(strings(&["-e", "/g.ts", "--name", "--", "rest"]))
    );
    let bare = with_pi_guard(profile(HarnessKind::Pi, None, &[]), "/g.ts");
    assert_eq!(bare.args, Some(strings(&["-e", "/g.ts"])));
    let claude = profile(HarnessKind::Claude, None, &["--x"]);
    assert_eq!(with_pi_guard(claude.clone(), "/g.ts"), claude);
}

// it: rebuilds a plan adversary's argv read-only for safe kinds, keeping only the model and the effort
#[test]
fn builds_safe_read_only_adversaries_and_refuses_codex() {
    let claude = profile(
        HarnessKind::Claude,
        Some("claude-opus-5-5"),
        &[
            "--dangerously-skip-permissions",
            "--tools",
            "Bash",
            "--effort",
            "high",
        ],
    );
    assert_eq!(
        plan_adversary(&claude),
        profile(
            HarnessKind::Claude,
            Some("claude-opus-5-5"),
            &[
                "--tools",
                "Read,Glob,Grep",
                "--strict-mcp-config",
                "--mcp-config",
                "{\"mcpServers\":{}}",
                "--setting-sources",
                "",
                "--effort",
                "high",
            ],
        )
    );
    let codex = profile(
        HarnessKind::Codex,
        Some("gpt-6.1-sol"),
        &[
            "--sandbox",
            "danger-full-access",
            "-c",
            "model_reasoning_effort=\"xhigh\"",
            "--dangerously-bypass-approvals-and-sandbox",
        ],
    );
    assert_eq!(
        plan_adversary(&codex),
        profile(
            HarnessKind::Codex,
            Some("gpt-6.1-sol"),
            &[
                "--dangerously-bypass-approvals-and-sandbox",
                "-c",
                "model_reasoning_effort=\"xhigh\"",
            ],
        )
    );
    let pi = profile(
        HarnessKind::Pi,
        Some("zai/glm-5.3"),
        &["--thinking=xhigh", "-e", "/x/guard.ts", "--tools", "bash"],
    );
    assert_eq!(
        plan_adversary(&pi),
        profile(
            HarnessKind::Pi,
            Some("zai/glm-5.3"),
            &[
                "--tools",
                "read,grep,find,ls",
                "--no-extensions",
                "--no-mcp",
                "--no-skills",
                "--no-approve",
                "--thinking",
                "xhigh",
            ],
        )
    );
    let bare = profile(HarnessKind::Pi, None, &["--tools", "bash"]);
    assert_eq!(
        plan_adversary(&bare).args,
        Some(strings(&[
            "--tools",
            "read,grep,find,ls",
            "--no-extensions",
            "--no-mcp",
            "--no-skills",
            "--no-approve",
        ]))
    );
}

#[test]
fn observer_requires_an_explicit_value_before_the_option_terminator() {
    for (kind, flag) in [
        (HarnessKind::Claude, "--model"),
        (HarnessKind::Claude, "--effort"),
        (HarnessKind::Pi, "--provider"),
        (HarnessKind::Pi, "--thinking"),
    ] {
        let invalid = profile(
            kind,
            Some("default"),
            &[flag, "medium", flag, "--", "ignored"],
        );
        assert!(review_observer(&invalid, false).unwrap_err().contains(flag));
        let positional = profile(kind, Some("default"), &["--", flag]);
        assert!(review_observer(&positional, false).is_ok());
    }
}
