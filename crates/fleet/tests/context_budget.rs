//! Cross-slice tests and quantitative context-budget measurements for Slices 1–6.

#[path = "common/database.rs"]
mod database;

use database::open_storage;
use fleet::cli::run::{Output, run as fleet_run};
use fleet::config::schema::{FleetSpec, HarnessKind, HarnessProfile, parse_fleet_toml};
use fleet::daemon::asks::{AsksOptions, create_asks};
use fleet::daemon::coordination_context::handoff_index as index;
use fleet::daemon::decider::{PROMPT_BUDGET, decider_prompt, decider_prompt_with_budget};
use fleet::daemon::exchange::{handoff, rotation_tail};
use fleet::daemon::routing::recall;
use fleet::daemon::slack::{HISTORY_BUDGET_CHARS, bounded_quoted, quoted};
use fleet::daemon::threads::{Placed, read_note, thread_handoff, truncate_git_output};
use fleet::harness::kinds::{
    DEFAULT_LIMIT_TOKENS, LOCAL_LIMIT_TOKENS, can_prepare_rotation, can_prepare_rotation_at,
    chief_pane_profile, effective_context_limit, format_token_limit_exceeded, pi_oneshot_hygiene,
    with_allow, with_effort, with_model, with_pi_guard,
};
use fleet::json::{js_stringify, js_stringify_pretty};
use fleet::peer::caller::Caller;
use fleet::storage::db::{
    EffectEnd, EffectFields, NewAsk, NewProposal, NewQuestion, ProposalDecision, ProposalStatus,
    QuestionAnswer, QuestionFrom, QuestionRecord, Storage,
};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::process::Command;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

fn pi(model: Option<&str>, args: Option<Vec<&str>>, context_limit: Option<u64>) -> HarnessProfile {
    HarnessProfile {
        kind: HarnessKind::Pi,
        model: model.map(str::to_string),
        args: args.map(|items| items.into_iter().map(str::to_string).collect()),
        context_limit,
    }
}

fn storage_in(dir: &TempDir) -> Storage {
    open_storage(dir.path().join("fleet.db")).expect("open storage")
}

// ============================================================================
// Slice 1: Pi Chief hygiene + Linear/MCP/llama.cpp/codemode rules
// ============================================================================

#[test]
fn pi_chief_hygiene_respects_builtin_extensions_and_mcp_escape_hatches() {
    let note = "/tmp/chief/.fleet-resume.md";

    // Plain cloud Pi with empty allow: gets --no-mcp, --no-extensions, two-arg --tools,
    // does NOT synthesize --fleet-allow.
    let plain = chief_pane_profile(pi(Some("anthropic/claude-sonnet"), None, None), note);
    let args = plain.args.unwrap_or_default();
    assert!(
        args.windows(2)
            .any(|w| w == ["--tools", "bash,read,edit,write"])
    );
    assert!(args.contains(&"--no-skills".to_string()));
    assert!(args.contains(&"--no-prompt-templates".to_string()));
    assert!(args.contains(&"--no-context-files".to_string()));
    assert!(args.contains(&"--no-themes".to_string()));
    assert!(args.contains(&"--no-mcp".to_string()));
    assert!(args.contains(&"--no-extensions".to_string()));
    assert!(!args.contains(&"--fleet-allow".to_string()));

    // Local llama.cpp model (without MCP/codemode/-e): keeps extensions enabled,
    // still trims skills/mcp/themes AND injects two-arg --tools.
    let llama = chief_pane_profile(pi(Some("llama.cpp/qwen3-32b"), None, None), note);
    let args = llama.args.unwrap_or_default();
    assert!(!args.contains(&"--no-extensions".to_string()));
    assert!(args.contains(&"--no-skills".to_string()));
    assert!(args.contains(&"--no-mcp".to_string()));
    assert!(
        args.windows(2)
            .any(|w| w == ["--tools", "bash,read,edit,write"])
    );

    // --mcp-config escape hatch: keeps MCP, extensions, AND native tool selection
    // (does NOT inject closed built-in --tools that would block direct MCP tools).
    let mcp_cfg = chief_pane_profile(
        pi(None, Some(vec!["--mcp-config", "/etc/mcp.json"]), None),
        note,
    );
    let args = mcp_cfg.args.unwrap_or_default();
    assert!(!args.contains(&"--no-mcp".to_string()));
    assert!(!args.contains(&"--no-extensions".to_string()));
    assert!(!args.contains(&"--tools".to_string()));
    assert!(args.contains(&"--no-skills".to_string()));

    // mcp__* in allow: keeps MCP, extensions, and native tools (no --tools override),
    // and normalizes single --fleet-allow with Edit(/{note}).
    let allow = vec![
        "Bash(fleet status:*)".to_string(),
        "mcp__linear__get_issue".to_string(),
    ];
    let with_mcp = chief_pane_profile(with_allow(pi(None, None, None), &allow), note);
    let args = with_mcp.args.unwrap_or_default();
    assert!(!args.contains(&"--no-mcp".to_string()));
    assert!(!args.contains(&"--no-extensions".to_string()));
    assert!(!args.contains(&"--tools".to_string()));
    assert_eq!(
        args.iter()
            .filter(|a| a.as_str() == "--fleet-allow")
            .count(),
        1
    );
    let idx = args.iter().position(|a| a == "--fleet-allow").unwrap();
    let entries: Vec<String> = serde_json::from_str(&args[idx + 1]).unwrap();
    assert!(entries.contains(&"mcp__linear__get_issue".to_string()));
    assert!(entries.contains(&format!("Edit(/{note})")));

    // codemode in allow: keeps extensions and native tools (no --tools override), still passes --no-mcp.
    let codemode = chief_pane_profile(
        with_allow(pi(None, None, None), &["codemode".to_string()]),
        note,
    );
    let args = codemode.args.unwrap_or_default();
    assert!(!args.contains(&"--no-extensions".to_string()));
    assert!(!args.contains(&"--tools".to_string()));
    assert!(args.contains(&"--no-mcp".to_string()));

    // --no-builtin-tools is respected: never overridden by injected --tools.
    let nbt = chief_pane_profile(pi(None, Some(vec!["--no-builtin-tools"]), None), note);
    let args = nbt.args.unwrap_or_default();
    assert!(!args.contains(&"--tools".to_string()));

    // Duplicate --fleet-allow flags (both two-arg and = form) get normalized to a single flag,
    // preserving `--` and everything after it verbatim.
    let dup = pi(
        None,
        Some(vec![
            "--fleet-allow",
            "[\"Bash(fleet status:*)\"]",
            "--fleet-allow=[\"Bash(fleet context:*)\"]",
            "--",
            "--literal-arg",
        ]),
        None,
    );
    let normalized = chief_pane_profile(dup, note);
    let args = normalized.args.unwrap_or_default();
    assert_eq!(
        args.iter()
            .filter(|a| a.as_str() == "--fleet-allow")
            .count(),
        1
    );
    let idx = args.iter().position(|a| a == "--fleet-allow").unwrap();
    let entries: Vec<String> = serde_json::from_str(&args[idx + 1]).unwrap();
    assert!(!entries.contains(&"Bash(fleet status:*)".to_string()));
    assert!(entries.contains(&"Bash(fleet context:*)".to_string()));
    assert!(entries.contains(&format!("Edit(/{note})")));
    assert_eq!(&args[args.len() - 2..], ["--", "--literal-arg"]);

    // Dangling or invalid --fleet-allow right before `--` must NOT swallow `--`
    // and must fail closed without rewriting into a valid allow list.
    for bad_args in [
        vec!["--fleet-allow", "--", "--literal"],
        vec!["--fleet-allow", "{not-json", "--", "--literal"],
    ] {
        let out = chief_pane_profile(pi(None, Some(bad_args), None), note)
            .args
            .unwrap_or_default();
        assert_eq!(
            &out[out.len() - 2..],
            ["--", "--literal"],
            "swallowed --: {out:?}"
        );
        assert!(
            !out.iter()
                .any(|arg| arg.contains(&format!("Edit(/{note})"))),
            "invalid --fleet-allow must not be rewritten with Edit grant: {out:?}"
        );
    }

    // `--tools +codemode` alone requires extensions enabled (not `--no-extensions`)
    // and must not override `--tools`, while still keeping `--no-mcp`.
    let tools_codemode =
        chief_pane_profile(pi(None, Some(vec!["--tools", "+codemode"]), None), note)
            .args
            .unwrap_or_default();
    assert!(!tools_codemode.contains(&"--no-extensions".to_string()));
    assert!(tools_codemode.contains(&"--no-mcp".to_string()));
    assert_eq!(
        tools_codemode
            .iter()
            .filter(|a| a.as_str() == "--tools")
            .count(),
        1
    );

    // `-e builtin:mcp` requires both MCP and extensions enabled (no `--no-mcp`,
    // no `--no-extensions`, no closed built-in `--tools`).
    let builtin_mcp = chief_pane_profile(pi(None, Some(vec!["-e", "builtin:mcp"]), None), note)
        .args
        .unwrap_or_default();
    assert!(!builtin_mcp.contains(&"--no-mcp".to_string()));
    assert!(!builtin_mcp.contains(&"--no-extensions".to_string()));
    assert!(!builtin_mcp.contains(&"--tools".to_string()));

    // Pi consumes `--` as the value of `--system-prompt`, so a following
    // `--fleet-allow` is still an active option and MUST be normalized to a
    // single leading `--fleet-allow` by both `with_allow` and `chief_pane_profile`.
    let sneaky = pi(
        None,
        Some(vec![
            "--system-prompt",
            "--",
            "--fleet-allow",
            "[\"Bash(fleet status:*)\"]",
        ]),
        None,
    );
    let via_with_allow = with_allow(sneaky.clone(), &["Bash(fleet context:*)".to_string()])
        .args
        .unwrap_or_default();
    assert_eq!(
        via_with_allow
            .iter()
            .filter(|a| a.as_str() == "--fleet-allow")
            .count(),
        1,
        "second --fleet-allow survived after --system-prompt --: {via_with_allow:?}"
    );
    assert!(
        via_with_allow
            .windows(2)
            .any(|w| w == ["--system-prompt", "--"])
    );

    let via_chief = chief_pane_profile(sneaky, note).args.unwrap_or_default();
    assert_eq!(
        via_chief
            .iter()
            .filter(|a| a.as_str() == "--fleet-allow")
            .count(),
        1,
        "chief_pane_profile left duplicate --fleet-allow after --system-prompt --: {via_chief:?}"
    );
    assert_eq!(via_chief.first().map(String::as_str), Some("--fleet-allow"));
    let entries: Vec<String> = serde_json::from_str(&via_chief[1]).unwrap();
    assert!(entries.contains(&"Bash(fleet status:*)".to_string()));
    assert!(entries.contains(&format!("Edit(/{note})")));
    assert!(via_chief.windows(2).any(|w| w == ["--system-prompt", "--"]));

    // Removing `--fleet-allow=[]` between a bare optional-value flag like
    // `--list-models` and a positional arg `opus` must NOT leave `opus`
    // directly after `--list-models` (where Pi would parse `opus` as a filter).
    let list_models = pi(
        None,
        Some(vec!["--list-models", "--fleet-allow=[]", "opus"]),
        None,
    );
    let lm_allow = with_allow(list_models.clone(), &["Bash(fleet status:*)".to_string()])
        .args
        .unwrap_or_default();
    assert!(
        !lm_allow.windows(2).any(|w| w == ["--list-models", "opus"]),
        "with_allow made opus adjacent to --list-models: {lm_allow:?}"
    );
    assert_eq!(lm_allow.last().map(String::as_str), Some("opus"));
    assert_eq!(
        lm_allow
            .iter()
            .filter(|a| a.as_str() == "--fleet-allow")
            .count(),
        1
    );

    let lm_chief = chief_pane_profile(list_models, note)
        .args
        .unwrap_or_default();
    assert!(
        !lm_chief.windows(2).any(|w| w == ["--list-models", "opus"]),
        "chief_pane_profile made opus adjacent to --list-models: {lm_chief:?}"
    );
    assert_eq!(lm_chief.last().map(String::as_str), Some("opus"));
    assert_eq!(
        lm_chief
            .iter()
            .filter(|a| a.as_str() == "--fleet-allow")
            .count(),
        1
    );
    let lm_idx = lm_chief.iter().position(|a| a == "--fleet-allow").unwrap();
    let lm_entries: Vec<String> = serde_json::from_str(&lm_chief[lm_idx + 1]).unwrap();
    assert!(lm_entries.contains(&format!("Edit(/{note})")));
}

#[test]
fn pi_oneshot_hygiene_keeps_fleet_allow_first() {
    let allow = vec!["Bash(fleet status:*)".to_string()];
    let profile = pi_oneshot_hygiene(with_allow(pi(None, None, None), &allow), &allow);
    let args = profile.args.unwrap_or_default();
    assert_eq!(args.first().map(String::as_str), Some("--fleet-allow"));
    assert!(args.contains(&"--no-skills".to_string()));
    assert!(args.contains(&"--no-mcp".to_string()));
    assert!(args.contains(&"--no-extensions".to_string()));
}

// ============================================================================
// Slice 2: contextLimit validation, propagation, local Pi defaults, write gates
// ============================================================================

#[test]
fn context_limit_validates_and_propagates_through_transforms() {
    let valid_doc = json!({
        "timezone": "UTC",
        "binaries": {"herdr": "/bin/herdr"},
        "profiles": {
            "local": {
                "kind": "pi",
                "model": "llama.cpp/qwen3-32b",
                "contextLimit": 48_000
            }
        }
    });
    let fleet = parse_fleet_toml(&valid_doc).expect("valid contextLimit");
    let local = fleet.profiles.get("local").expect("local profile");
    assert_eq!(local.context_limit, Some(48_000));
    assert_eq!(effective_context_limit(local), 48_000);

    // Propagation through all harness transforms.
    let transformed = with_pi_guard(
        chief_pane_profile(
            with_allow(
                with_effort(with_model(local.clone(), "ollama/qwen3"), "high"),
                &["Bash(fleet status:*)".to_string()],
            ),
            "/tmp/chief/.fleet-resume.md",
        ),
        "/tmp/fleet-guard.ts",
    );
    assert_eq!(transformed.context_limit, Some(48_000));

    // Boundary rejections.
    for bad in [json!(3999), json!(2_000_001), json!("40k"), json!(-1)] {
        let doc = json!({
            "timezone": "UTC",
            "binaries": {"herdr": "/bin/herdr"},
            "profiles": {
                "bad": {
                    "kind": "pi",
                    "contextLimit": bad
                }
            }
        });
        assert!(parse_fleet_toml(&doc).is_err(), "should reject {bad}");
    }
}

#[test]
fn effective_context_limit_and_can_prepare_rotation_cover_all_harnesses() {
    assert_eq!(
        effective_context_limit(&pi(Some("llama.cpp/qwen3-32b"), None, None)),
        LOCAL_LIMIT_TOKENS
    );
    assert_eq!(
        effective_context_limit(&pi(Some("OLLAMA/llama3"), None, None)),
        LOCAL_LIMIT_TOKENS
    );
    // Pi 1.6.0 accepts two-arg `--model <val>` and `--provider <val>` only;
    // `-m`, `--model=...`, and `--provider=...` are ignored / rejected by Pi.
    assert_eq!(
        effective_context_limit(&pi(None, Some(vec!["--model", "mlx/qwen3-32b"]), None)),
        LOCAL_LIMIT_TOKENS
    );
    assert_eq!(
        effective_context_limit(&pi(None, Some(vec!["-m", "mlx/qwen3-32b"]), None)),
        DEFAULT_LIMIT_TOKENS
    );
    assert_eq!(
        effective_context_limit(&pi(None, Some(vec!["--model=mlx/qwen3-32b"]), None)),
        DEFAULT_LIMIT_TOKENS
    );
    assert_eq!(
        effective_context_limit(&pi(None, Some(vec!["--provider=llama.cpp"]), None)),
        DEFAULT_LIMIT_TOKENS
    );
    // Later `--model` in args overrides `profile.model` (matching emitted argv order).
    assert_eq!(
        effective_context_limit(&pi(
            Some("anthropic/claude-sonnet"),
            Some(vec!["--model", "llama.cpp/qwen3-32b"]),
            None
        )),
        LOCAL_LIMIT_TOKENS
    );
    // `--provider llama.cpp` + bare `--model` also resolves as local and keeps extension.
    let provider_local = pi(
        Some("qwen3-32b"),
        Some(vec!["--provider", "llama.cpp"]),
        None,
    );
    assert_eq!(effective_context_limit(&provider_local), LOCAL_LIMIT_TOKENS);
    assert!(
        !chief_pane_profile(provider_local, "/tmp/.fleet-resume.md")
            .args
            .unwrap_or_default()
            .contains(&"--no-extensions".to_string())
    );
    // Later `--model ""` or `--provider ""` clears the previous value in Pi 1.6.0.
    assert_eq!(
        effective_context_limit(&pi(
            Some("llama.cpp/qwen3-32b"),
            Some(vec!["--model", ""]),
            None
        )),
        DEFAULT_LIMIT_TOKENS
    );
    assert_eq!(
        effective_context_limit(&pi(
            None,
            Some(vec!["--provider", "llama.cpp", "--provider", ""]),
            None
        )),
        DEFAULT_LIMIT_TOKENS
    );
    assert_eq!(
        effective_context_limit(&pi(Some("llama.cpp/qwen3-32b"), None, Some(64_000))),
        64_000
    );
    assert_eq!(
        effective_context_limit(&pi(Some("anthropic/claude-sonnet"), None, None)),
        DEFAULT_LIMIT_TOKENS
    );
    assert_eq!(
        effective_context_limit(&HarnessProfile {
            kind: HarnessKind::Claude,
            model: Some("ollama/test".into()),
            args: None,
            context_limit: None,
        }),
        DEFAULT_LIMIT_TOKENS
    );

    assert!(can_prepare_rotation(&pi(None, None, None)));
    assert!(can_prepare_rotation(&pi(
        None,
        Some(vec!["--tools", "bash,write"]),
        None
    )));
    assert!(!can_prepare_rotation(&pi(
        None,
        Some(vec!["--no-tools"]),
        None
    )));
    assert!(!can_prepare_rotation(&pi(
        None,
        Some(vec!["--no-builtin-tools"]),
        None
    )));
    assert!(can_prepare_rotation(&pi(
        None,
        Some(vec!["--no-builtin-tools", "--tools", "+write"]),
        None
    )));
    // Pi 1.6.0 tool names and modifiers are case-sensitive: `+WRITE` does NOT enable `write`.
    assert!(!can_prepare_rotation(&pi(
        None,
        Some(vec!["--no-tools", "--tools", "+WRITE"]),
        None
    )));
    assert!(!can_prepare_rotation(&pi(
        None,
        Some(vec!["--tools", "WRITE,EDIT"]),
        None
    )));
    assert!(can_prepare_rotation(&pi(
        None,
        Some(vec!["--exclude-tools", "WRITE,EDIT"]),
        None
    )));
    // Modifiers apply in order: `+write,-write,-edit` disables both write and edit.
    assert!(!can_prepare_rotation(&pi(
        None,
        Some(vec!["--tools", "+write,-write,-edit"]),
        None
    )));
    assert!(!can_prepare_rotation(&pi(
        None,
        Some(vec!["--tools", "bash,read"]),
        None
    )));
    // Pi's `edit` cannot create a non-existent `.fleet-resume.md`; require `write`.
    assert!(!can_prepare_rotation(&pi(
        None,
        Some(vec!["--tools", "edit"]),
        None
    )));
    assert!(can_prepare_rotation(&pi(
        None,
        Some(vec!["--tools", "write"]),
        None
    )));
    assert!(!can_prepare_rotation(&pi(
        None,
        Some(vec!["--exclude-tools", "write,edit"]),
        None
    )));
    assert!(!can_prepare_rotation(&pi(
        None,
        Some(vec!["--exclude-tools", "write"]),
        None
    )));
    assert!(!can_prepare_rotation(&pi(
        None,
        Some(vec!["--exclude-tools", "*"]),
        None
    )));
    // Pi 1.6.0 keeps only the last `--exclude-tools` / `-xt` flag, and ignores `=` form.
    assert!(can_prepare_rotation(&pi(
        None,
        Some(vec![
            "--exclude-tools",
            "write,edit",
            "--exclude-tools",
            "read",
        ]),
        None
    )));
    assert!(!can_prepare_rotation(&pi(
        None,
        Some(vec!["--exclude-tools", "read", "-xt", "write,edit"]),
        None
    )));
    assert!(can_prepare_rotation(&pi(
        None,
        Some(vec!["--exclude-tools=*"]),
        None
    )));
    assert!(can_prepare_rotation(&HarnessProfile {
        kind: HarnessKind::Codex,
        model: None,
        args: None,
        context_limit: None,
    }));
    assert!(!can_prepare_rotation(&HarnessProfile {
        kind: HarnessKind::Codex,
        model: None,
        args: Some(vec!["--sandbox".into(), "read-only".into()]),
        context_limit: None,
    }));
    assert!(!can_prepare_rotation(&HarnessProfile {
        kind: HarnessKind::Codex,
        model: None,
        args: Some(vec!["-s".into(), "read-only".into()]),
        context_limit: None,
    }));
}

// ============================================================================
// Slice 3: recent_*_from active-first ordering & coordination_context::index
// ============================================================================

#[test]
fn recent_self_lists_keep_open_and_active_items_ahead_of_25_newer_closed_items() {
    let dir = TempDir::new().unwrap();
    let db = storage_in(&dir);
    let (run, _) = db.begin_run(1).unwrap();
    db.begin_session("s0", run.id, "pi", None, Some("chief-of-staff"), None, None)
        .unwrap();
    db.begin_session("s1", run.id, "pi", None, Some("spec"), None, None)
        .unwrap();
    let cutoff = "2026-11-21T00:00:00.000Z";

    // 1 old open ask + 25 newer answered asks + 1 old (>24h) answered ask.
    db.record_ask(&NewAsk {
        id: "ask-old-open".into(),
        from: "chief-of-staff".into(),
        to: "spec".into(),
        chain: "c0".into(),
        stack: vec!["spec".into()],
        request: "still open".into(),
        session_id: "s0".into(),
        created_at: "2026-11-10T00:00:00.000Z".into(),
        deadline_at: "2026-11-25T00:00:00.000Z".into(),
    })
    .unwrap();
    db.record_ask(&NewAsk {
        id: "ask-ancient-closed".into(),
        from: "chief-of-staff".into(),
        to: "spec".into(),
        chain: "c-old".into(),
        stack: vec!["spec".into()],
        request: "ancient".into(),
        session_id: "s0".into(),
        created_at: "2026-11-10T00:00:00.000Z".into(),
        deadline_at: "2026-11-11T00:00:00.000Z".into(),
    })
    .unwrap();
    db.answer_ask(
        "ask-ancient-closed",
        "done",
        "s1",
        "2026-11-10T01:00:00.000Z",
    )
    .unwrap();
    for i in 0..25 {
        let id = format!("ask-closed-{i:02}");
        db.record_ask(&NewAsk {
            id: id.clone(),
            from: "chief-of-staff".into(),
            to: "spec".into(),
            chain: format!("c{i}"),
            stack: vec!["spec".into()],
            request: format!("req {i}"),
            session_id: "s0".into(),
            created_at: format!("2026-11-21T10:{i:02}:00.000Z"),
            deadline_at: "2026-11-25T00:00:00.000Z".into(),
        })
        .unwrap();
        db.answer_ask(&id, "ok", "s1", &format!("2026-11-21T11:{i:02}:00.000Z"))
            .unwrap();
    }
    let asks = db.recent_asks_from("chief-of-staff", cutoff, 20).unwrap();
    assert_eq!(asks.len(), 20);
    assert_eq!(asks[0].id, "ask-old-open");
    assert!(!asks.iter().any(|a| a.id == "ask-ancient-closed"));

    // An old expired ask that just received a late answer (12:00) must rank
    // ahead of newer-created asks answered earlier (11:00..11:24) at limit=20.
    db.record_ask(&NewAsk {
        id: "ask-late-expired".into(),
        from: "chief-of-staff".into(),
        to: "spec".into(),
        chain: "c-late-agent".into(),
        stack: vec!["spec".into()],
        request: "old expired ask answered late".into(),
        session_id: "s0".into(),
        created_at: "2026-11-10T00:00:00.000Z".into(),
        deadline_at: "2026-11-11T00:00:00.000Z".into(),
    })
    .unwrap();
    db.expire_asks("2026-11-12T00:00:00.000Z").unwrap();
    assert!(
        db.answer_ask(
            "ask-late-expired",
            "late agent answer",
            "s1",
            "2026-11-21T12:00:00.000Z",
        )
        .unwrap()
    );
    let asks = db.recent_asks_from("chief-of-staff", cutoff, 20).unwrap();
    assert_eq!(asks.len(), 20);
    assert_eq!(asks[0].id, "ask-old-open");
    assert_eq!(asks[1].id, "ask-late-expired");
    assert_eq!(asks[1].answer.as_deref(), Some("late agent answer"));

    // 1 old open question + 25 newer answered questions + 1 ancient answered question.
    let (_, created) = db
        .record_question(&NewQuestion {
            id: "q-old-open".into(),
            from: QuestionFrom::Agent("chief-of-staff".into()),
            project: Some("p1".into()),
            chain: "c-open".into(),
            digest: "d-open".into(),
            session_id: Some("s0".into()),
            text: "old open question".into(),
            options: vec![],
            created_at: "2026-11-10T00:00:00.000Z".into(),
        })
        .unwrap();
    assert!(created);
    let (_, created) = db
        .record_question(&NewQuestion {
            id: "q-ancient-closed".into(),
            from: QuestionFrom::Agent("chief-of-staff".into()),
            project: Some("p1".into()),
            chain: "c-old".into(),
            digest: "d-old".into(),
            session_id: Some("s0".into()),
            text: "ancient".into(),
            options: vec![],
            created_at: "2026-11-10T00:00:00.000Z".into(),
        })
        .unwrap();
    assert!(created);
    db.answer_question(
        "q-ancient-closed",
        &QuestionAnswer {
            key: None,
            text: Some("done".into()),
            at: "2026-11-10T02:00:00.000Z".into(),
        },
    )
    .unwrap();
    for i in 0..25 {
        let id = format!("q-closed-{i:02}");
        let (_, created) = db
            .record_question(&NewQuestion {
                id: id.clone(),
                from: QuestionFrom::Agent("chief-of-staff".into()),
                project: Some("p1".into()),
                chain: format!("c-closed-{i}"),
                digest: format!("d-closed-{i}"),
                session_id: Some("s0".into()),
                text: format!("q {i}"),
                options: vec![],
                created_at: format!("2026-11-21T10:{i:02}:00.000Z"),
            })
            .unwrap();
        assert!(created, "expected fresh question row for {id}");
        db.answer_question(
            &id,
            &QuestionAnswer {
                key: None,
                text: Some("yes".into()),
                at: format!("2026-11-21T11:{i:02}:00.000Z"),
            },
        )
        .unwrap();
    }
    let questions = db
        .recent_questions_from("chief-of-staff", cutoff, 20)
        .unwrap();
    assert_eq!(questions.len(), 20);
    assert_eq!(questions[0].id, "q-old-open");
    assert!(!questions.iter().any(|q| q.id == "q-ancient-closed"));

    // Active proposals (pending, approved, executing, unknown) > 24h all stay ahead of 25 newer closed ones.
    for (id, status) in [
        ("p-old-pending", ProposalStatus::Pending),
        ("p-old-approved", ProposalStatus::Approved),
        ("p-old-executing", ProposalStatus::Approved),
        ("p-old-unknown", ProposalStatus::Approved),
    ] {
        db.record_proposal(&NewProposal {
            id: id.into(),
            agent: "chief-of-staff".into(),
            project: Some("p1".into()),
            chain: id.into(),
            digest: id.into(),
            session_id: "s0".into(),
            tool: "github.comment".into(),
            args: json!({"body": "hi"}),
            summary: id.into(),
            preconditions: vec![],
            status,
            created_at: "2026-11-10T00:00:00.000Z".into(),
            expires_at: "2026-11-30T00:00:00.000Z".into(),
            decision: None,
        })
        .unwrap();
    }
    db.begin_effect("p-old-executing").unwrap();
    db.begin_effect("p-old-unknown").unwrap();
    db.end_effect(
        "p-old-unknown",
        EffectEnd::Unknown,
        &EffectFields::default(),
        "2026-11-10T01:00:00.000Z",
    )
    .unwrap();
    for i in 0..25 {
        let id = format!("p-recent-done-{i:02}");
        db.record_proposal(&NewProposal {
            id: id.clone(),
            agent: "chief-of-staff".into(),
            project: Some("p1".into()),
            chain: id.clone(),
            digest: id.clone(),
            session_id: "s0".into(),
            tool: "github.comment".into(),
            args: json!({"body": i}),
            summary: id.clone(),
            preconditions: vec![],
            status: ProposalStatus::Approved,
            created_at: format!("2026-11-21T10:{i:02}:00.000Z"),
            expires_at: "2026-11-30T00:00:00.000Z".into(),
            decision: Some(ProposalDecision {
                at: format!("2026-11-21T10:{i:02}:00.000Z"),
                via: "owner".into(),
                reason: None,
                note: None,
            }),
        })
        .unwrap();
        db.begin_effect(&id).unwrap();
        db.end_effect(
            &id,
            EffectEnd::Done,
            &EffectFields::default(),
            &format!("2026-11-21T11:{i:02}:00.000Z"),
        )
        .unwrap();
    }
    let proposals = db
        .recent_proposals_from("chief-of-staff", cutoff, 20)
        .unwrap();
    assert_eq!(proposals.len(), 20);
    let top_four: Vec<&str> = proposals[..4].iter().map(|p| p.id.as_str()).collect();
    for expected in [
        "p-old-pending",
        "p-old-approved",
        "p-old-executing",
        "p-old-unknown",
    ] {
        assert!(
            top_four.contains(&expected),
            "missing {expected} in {top_four:?}"
        );
    }
}

#[test]
fn coordination_index_compacts_reviews_consultants_and_terminal_proposals_idempotently() {
    let state = json!({
        "consultants": [{"agent": "spec", "repos": ["a/b"], "routing": "backend", "advice": "optional"}],
        "agents": [{"name": "spec", "specialist": {"repos": ["a/b"], "routing": "backend"}}],
        "reviews": {
            "dir": "/w",
            "off": false,
            "watched": 1,
            "more": 0,
            "prs": [{
                "repo": "a/b",
                "number": 42,
                "state": "reviewed",
                "sha": "deadbeef1234",
                "mode": "council",
                "attempt": 2,
                "exitCode": 0,
                "updatedAt": "2026-11-22T00:00:00Z",
                "approvalPending": false,
                "clean": false,
                "tooBig": null,
                "report": null,
                "seenSha": "deadbeef1234",
                "seenAt": "2026-11-21T23:55:00Z",
                "source": "github",
                "reason": null
            }, {
                "repo": "a/b",
                "number": 43,
                "state": "needs_approval",
                "sha": "cafebabe5678",
                "approvalPending": true,
                "clean": true,
                "tooBig": "diff > 1MB",
                "report": "/tmp/r.md",
                "seenSha": "cafebabe5678",
                "seenAt": "2026-11-21T23:55:00Z",
                "source": "github",
                "reason": "manual"
            }]
        },
        "proposals": [{
            "id": "p-open",
            "status": "pending",
            "args": {"body": "x".repeat(600)}
        }],
        "self": {
            "asks": [{
                "id": "a-300",
                "status": "answered",
                "request": "r".repeat(300),
                "answer": "a".repeat(300)
            }],
            "proposals": [{
                "id": "p-done",
                "status": "done",
                "args": {"body": "y".repeat(600)}
            }, {
                "id": "p-pending",
                "status": "pending",
                "args": {"body": "z".repeat(600)}
            }]
        }
    });

    let compact = index(&state);
    assert!(compact.get("consultants").is_none());
    assert_eq!(compact["agents"], state["agents"]);

    let pr0 = &compact["reviews"]["prs"][0];
    assert_eq!(pr0["sha"], "deadbeef1234");
    assert_eq!(pr0["repo"], "a/b");
    assert_eq!(pr0["number"], 42);
    for stripped in [
        "seenSha",
        "seenAt",
        "attempt",
        "exitCode",
        "mode",
        "source",
        "approvalPending",
        "clean",
        "tooBig",
        "report",
        "reason",
    ] {
        assert!(pr0.get(stripped).is_none(), "expected {stripped} stripped");
    }

    let pr1 = &compact["reviews"]["prs"][1];
    assert_eq!(pr1["sha"], "cafebabe5678");
    assert_eq!(pr1["approvalPending"], true);
    assert_eq!(pr1["clean"], true);
    assert_eq!(pr1["tooBig"], "diff > 1MB");
    assert_eq!(pr1["report"], "/tmp/r.md");
    assert_eq!(pr1["reason"], "manual");

    // 256 B threshold applies to 300 B ask bodies.
    assert!(compact["self"]["asks"][0].get("request").is_none());
    assert!(compact["self"]["asks"][0].get("answer").is_none());

    // Terminal self.proposal omits args, active self.proposal & top-level proposals keep args.
    assert!(compact["self"]["proposals"][0].get("args").is_none());
    assert_eq!(
        compact["self"]["proposals"][0]["contextOmitted"]["read"],
        json!({"method": "context", "params": {"proposal": "p-done"}})
    );
    assert!(compact["self"]["proposals"][1].get("args").is_some());
    assert_eq!(compact["proposals"], state["proposals"]);

    // Strict idempotence.
    assert_eq!(index(&compact), compact);
}

// ============================================================================
// Slice 4: CLI --compact / --pretty / FLEET_SESSION_ID / non-TTY / real binary
// ============================================================================

struct TestOut {
    stdout: String,
    stderr: String,
    tty: bool,
}

impl Output for TestOut {
    fn stdout(&mut self, text: &str) {
        self.stdout.push_str(text);
    }
    fn stderr(&mut self, text: &str) {
        self.stderr.push_str(text);
    }
    fn is_tty(&self) -> bool {
        self.tty
    }
}

struct EchoServer {
    socket: std::path::PathBuf,
    seen: Arc<Mutex<Vec<Value>>>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
    _dir: TempDir,
}

impl Drop for EchoServer {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = std::os::unix::net::UnixStream::connect(&self.socket);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn spawn_echo_server(reply: Value) -> EchoServer {
    let dir = TempDir::new().unwrap();
    let socket = dir.path().join("fleet.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_bg = Arc::clone(&seen);
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    let handle = std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            if stop_bg.load(std::sync::atomic::Ordering::SeqCst) {
                break;
            }
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            if reader.read_line(&mut line).is_ok() && !line.is_empty() {
                if let Ok(req) = serde_json::from_str::<Value>(&line) {
                    seen_bg.lock().unwrap().push(req);
                }
                let mut stream = stream;
                let _ = writeln!(stream, "{}", json!({"ok": true, "result": reply}));
            }
        }
    });
    EchoServer {
        socket,
        seen,
        stop,
        handle: Some(handle),
        _dir: dir,
    }
}

#[test]
fn cli_compact_pretty_tty_session_and_piped_binary() {
    let payload = json!({"paused": false, "agents": [{"name": "chief", "count": 3}]});
    let server = spawn_echo_server(payload.clone());
    let seen = Arc::clone(&server.seen);
    let sock_str = server.socket.to_string_lossy().to_string();

    let run_cli = |args: &[&str], session: Option<&str>, tty: bool| {
        let argv: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let mut out = TestOut {
            stdout: String::new(),
            stderr: String::new(),
            tty,
        };
        let status = fleet_run(
            &argv,
            &|key| match key {
                "FLEET_SOCKET" => Some(sock_str.clone()),
                "FLEET_SESSION_ID" => session.map(str::to_string),
                _ => None,
            },
            &mut out,
        );
        (status, out.stdout, out.stderr)
    };

    // Interactive human TTY without FLEET_SESSION_ID -> pretty multi-line JSON.
    let (code, stdout, _) = run_cli(&["status"], None, true);
    assert_eq!(code, 0);
    assert_eq!(stdout, format!("{}\n", js_stringify_pretty(&payload)));

    // Agent session on TTY -> compact single-line JSON.
    let (code, stdout, _) = run_cli(&["status"], Some("sess-1"), true);
    assert_eq!(code, 0);
    assert_eq!(stdout, format!("{}\n", js_stringify(&payload)));

    // Non-TTY without session -> compact single-line JSON.
    let (code, stdout, _) = run_cli(&["status"], None, false);
    assert_eq!(code, 0);
    assert_eq!(stdout, format!("{}\n", js_stringify(&payload)));

    // Explicit overrides (before and after command).
    let (code, stdout, _) = run_cli(&["--compact", "status"], None, true);
    assert_eq!(code, 0);
    assert_eq!(stdout, format!("{}\n", js_stringify(&payload)));
    let (code, stdout, _) = run_cli(&["status", "--pretty"], Some("sess-1"), false);
    assert_eq!(code, 0);
    assert_eq!(stdout, format!("{}\n", js_stringify_pretty(&payload)));

    // Refusals (exit 2).
    for bad in [
        vec!["status", "--compact", "--pretty"],
        vec!["--compact", "status", "--pretty"],
        vec!["status", "--compact=1"],
        vec!["--pretty=true", "status"],
    ] {
        let (code, _, _) = run_cli(&bad, None, true);
        assert_eq!(code, 2, "expected exit 2 for {bad:?}");
    }

    // --request=--compact is preserved as the option value, NOT consumed as a global flag!
    let (code, stdout, _) = run_cli(&["ask", "spec", "--request=--compact"], None, true);
    assert_eq!(code, 0);
    assert_eq!(stdout, format!("{}\n", js_stringify_pretty(&payload)));
    assert_eq!(
        seen.lock().unwrap().last().unwrap()["params"]["request"],
        json!("--compact")
    );

    // Post-`--` arguments of `fleet run --thread t1 -- echo --compact` stay untouched.
    let (code, _, _) = run_cli(
        &["run", "--thread", "t1", "--", "echo", "--compact"],
        None,
        true,
    );
    assert_eq!(code, 0);
    assert_eq!(
        seen.lock().unwrap().last().unwrap()["params"]["command"],
        json!(["echo", "--compact"])
    );

    // Real binary with piped stdout (non-TTY, no FLEET_SESSION_ID) -> compact single-line JSON!
    let output = Command::new(env!("CARGO_BIN_EXE_fleet"))
        .arg("status")
        .env("FLEET_SOCKET", &sock_str)
        .env_remove("FLEET_SESSION_ID")
        .output()
        .expect("run fleet bin");
    assert!(output.status.success());
    let bin_stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(bin_stdout, format!("{}\n", js_stringify(&payload)));
}

// ============================================================================
// Slice 5: Concise handoff prompt + 4 KiB UTF-8-safe git truncation
// ============================================================================

#[test]
fn handoff_prompt_is_concise_and_git_truncation_stays_within_4kib_utf8() {
    let placed = Placed {
        id: "t1".into(),
        project: "p1".into(),
        slug: "task".into(),
        dir: "/tmp/t1".into(),
        branch: Some("feat/x".into()),
        base: Some("origin/main".into()),
        task: "Do work".into(),
        kind: fleet::storage::db::ThreadKind::Thread,
        parent: None,
        harness: None,
        step: None,
        plan: false,
        relay: None,
        order: None,
        line: Vec::new(),
        alone: false,
        done_when: None,
    };
    let text = thread_handoff(&placed, "INST", &json!({}), &json!([]), "");
    assert!(text.contains("under 300 words"));
    assert!(text.contains("Done, Checks, Blockers, Next, Links"));

    assert_eq!(truncate_git_output("clean\n"), "clean");
    let big_utf8 = "界🚀é".repeat(1_000); // > 9 KiB multi-byte UTF-8
    let cut = truncate_git_output(&big_utf8);
    assert!(cut.len() <= 4 * 1024, "got {} bytes", cut.len());
    assert!(cut.ends_with("\n...(truncated)"));
}

// ============================================================================
// Slice 6: Decider 24 KiB total budget across 10 items
// ============================================================================

#[test]
fn decider_prompt_stays_within_24kib_with_10_items_near_threshold() {
    assert_eq!(PROMPT_BUDGET, 24 * 1024);
    let questions: Vec<QuestionRecord> = (0..10)
        .map(|i| QuestionRecord {
            id: format!("q{i}"),
            from: QuestionFrom::Agent("chief".into()),
            project: Some("p1".into()),
            text: format!("Question {i}: {}", "a".repeat(2_000)),
            options: vec![],
            status: fleet::storage::db::QuestionStatus::Open,
            created_at: "2026-11-22T00:00:00Z".into(),
            answer: None,
            coordinator: false,
            escalated_at: None,
            escalation: None,
            recommended: None,
            recommended_text: None,
            answered_by: None,
            decider_at: None,
            opened: 0,
        })
        .collect();
    let rendered = decider_prompt("chief-of-staff", &questions, &[]);
    assert!(
        rendered.len() <= PROMPT_BUDGET,
        "decider prompt exceeded 24 KiB: {} bytes",
        rendered.len()
    );
}

#[test]
fn recent_thread_self_lists_keep_open_items_ahead_of_25_newer_closed_items() {
    let dir = TempDir::new().unwrap();
    let db = storage_in(&dir);
    let (run, _) = db.begin_run(1).unwrap();
    db.begin_session("s0", run.id, "pi", None, None, None, None)
        .unwrap();
    db.begin_session("s1", run.id, "pi", None, Some("spec"), None, None)
        .unwrap();
    let cutoff = "2026-11-21T00:00:00.000Z";

    // Older open ask from thread t1 + 25 newer answered asks from thread t1.
    db.record_ask(&NewAsk {
        id: "ta-old-open".into(),
        from: "thread:t1".into(),
        to: "spec".into(),
        chain: "c0".into(),
        stack: vec!["spec".into()],
        session_id: "s0".into(),
        request: "old open thread ask".into(),
        created_at: "2026-11-10T00:00:00.000Z".into(),
        deadline_at: "2026-11-25T00:00:00.000Z".into(),
    })
    .unwrap();
    for i in 0..25 {
        let id = format!("ta-closed-{i:02}");
        db.record_ask(&NewAsk {
            id: id.clone(),
            from: "thread:t1".into(),
            to: "spec".into(),
            chain: format!("c{i}"),
            stack: vec!["spec".into()],
            session_id: "s0".into(),
            request: format!("req {i}"),
            created_at: format!("2026-11-21T10:{i:02}:00.000Z"),
            deadline_at: "2026-11-25T00:00:00.000Z".into(),
        })
        .unwrap();
        db.answer_ask(&id, "done", "s1", &format!("2026-11-21T11:{i:02}:00.000Z"))
            .unwrap();
    }
    let asks = db.recent_asks_from_thread("t1", cutoff, 20).unwrap();
    assert_eq!(asks.len(), 20);
    assert_eq!(asks[0].id, "ta-old-open");

    // Late answer arriving within 24h on an already-expired thread ask keeps
    // status == "expired" in SQLite and MUST remain visible in recent_asks_from_thread,
    // while an old unanswered expired ask (> 24h) is omitted.
    db.record_ask(&NewAsk {
        id: "ta-late-expired".into(),
        from: "thread:t1".into(),
        to: "spec".into(),
        chain: "c-late".into(),
        stack: vec!["spec".into()],
        session_id: "s0".into(),
        request: "expired then answered late".into(),
        created_at: "2026-11-10T00:00:00.000Z".into(),
        deadline_at: "2026-11-11T00:00:00.000Z".into(),
    })
    .unwrap();
    db.record_ask(&NewAsk {
        id: "ta-ancient-expired".into(),
        from: "thread:t1".into(),
        to: "spec".into(),
        chain: "c-ancient-exp".into(),
        stack: vec!["spec".into()],
        session_id: "s0".into(),
        request: "ancient unanswered expired".into(),
        created_at: "2026-11-10T00:00:00.000Z".into(),
        deadline_at: "2026-11-11T00:00:00.000Z".into(),
    })
    .unwrap();
    db.expire_asks("2026-11-12T00:00:00.000Z").unwrap();
    assert!(
        db.answer_ask(
            "ta-late-expired",
            "late answer arrived",
            "s1",
            "2026-11-21T12:00:00.000Z",
        )
        .unwrap()
    );
    let asks_20 = db.recent_asks_from_thread("t1", cutoff, 20).unwrap();
    assert_eq!(asks_20.len(), 20);
    assert_eq!(asks_20[0].id, "ta-old-open");
    assert_eq!(asks_20[1].id, "ta-late-expired");
    assert_eq!(asks_20[1].status.to_string(), "expired");
    assert_eq!(asks_20[1].answer.as_deref(), Some("late answer arrived"));
    assert!(
        !asks_20.iter().any(|a| a.id == "ta-ancient-expired"),
        "ancient unanswered expired ask should be omitted"
    );

    // Older open question from thread t1 + 25 newer answered questions from thread t1.
    let (_, created) = db
        .record_question(&NewQuestion {
            id: "tq-old-open".into(),
            from: QuestionFrom::Thread("t1".into()),
            project: Some("p1".into()),
            chain: "thread:t1".into(),
            digest: "td-open".into(),
            session_id: Some("s0".into()),
            text: "old open thread question".into(),
            options: vec![],
            created_at: "2026-11-10T00:00:00.000Z".into(),
        })
        .unwrap();
    assert!(created);
    for i in 0..25 {
        let id = format!("tq-closed-{i:02}");
        let (_, created) = db
            .record_question(&NewQuestion {
                id: id.clone(),
                from: QuestionFrom::Thread("t1".into()),
                project: Some("p1".into()),
                chain: "thread:t1".into(),
                digest: format!("td-closed-{i}"),
                session_id: Some("s0".into()),
                text: format!("q {i}"),
                options: vec![],
                created_at: format!("2026-11-21T10:{i:02}:00.000Z"),
            })
            .unwrap();
        assert!(created, "expected fresh thread question row for {id}");
        db.answer_question(
            &id,
            &QuestionAnswer {
                key: None,
                text: Some("ok".into()),
                at: format!("2026-11-21T11:{i:02}:00.000Z"),
            },
        )
        .unwrap();
    }
    let questions = db.recent_questions_from_thread("t1", cutoff, 20).unwrap();
    assert_eq!(questions.len(), 20);
    assert_eq!(questions[0].id, "tq-old-open");
}

#[test]
fn oversized_agent_memory_entry_replaces_only_agent_scope_not_project_scope() {
    let ctx = json!({
        "paused": false,
        "agents": [],
        "self": {
            "session": "s1",
            "agent": "chief-of-staff",
            "memory": {
                "agent": [{"id": "m0", "text": "x".repeat(70_000)}],
                "project": [{"id": "p0", "text": "KEEP-PROJECT-FACT"}],
            }
        }
    });
    let (rendered, _) = handoff("ROLE", "s1", &ctx, None);
    assert!(
        rendered.contains("KEEP-PROJECT-FACT"),
        "project memory must survive an oversized agent memory entry"
    );
    assert!(
        rendered.contains("(larger than 64 KiB: read it with fleet context)"),
        "oversized agent scope must be replaced by pointer"
    );
}

// ============================================================================
// AC-8: Quantitative before/after context budget benchmark (real DB + real paths)
// ============================================================================

#[test]
fn context_budget_quantitative_benchmark() {
    let dir = TempDir::new().unwrap();
    let db = storage_in(&dir);
    let (run, _) = db.begin_run(1).unwrap();
    db.begin_session("s1", run.id, "pi", None, Some("chief-of-staff"), None, None)
        .unwrap();
    db.begin_session("s2", run.id, "pi", None, Some("spec"), None, None)
        .unwrap();
    let cutoff = "2026-11-21T00:00:00.000Z";

    // Populate real SQLite with 35 historical closed asks/proposals (> 24h old)
    // plus 4 recent closed asks/proposals (< 24h old) + 1 active open ask/proposal.
    for i in 0..40 {
        let old = i < 35;
        let created = if old {
            format!("2026-11-18T10:{i:02}:00.000Z")
        } else {
            format!("2026-11-21T10:{i:02}:00.000Z")
        };
        let done_at = if old {
            format!("2026-11-18T11:{i:02}:00.000Z")
        } else {
            format!("2026-11-21T11:{i:02}:00.000Z")
        };
        let ask_id = format!("a{i:02}");
        db.record_ask(&NewAsk {
            id: ask_id.clone(),
            from: "chief-of-staff".into(),
            to: "spec".into(),
            chain: format!("c{i}"),
            stack: vec!["spec".into()],
            session_id: "s1".into(),
            request: format!("Historical ask {i}: {}", "r".repeat(600)),
            created_at: created.clone(),
            deadline_at: "2026-11-25T00:00:00.000Z".into(),
        })
        .unwrap();
        if i != 39 {
            db.answer_ask(
                &ask_id,
                &format!("Historical answer {i}: {}", "a".repeat(600)),
                "s2",
                &done_at,
            )
            .unwrap();
        }

        let prop_id = format!("p{i:02}");
        db.record_proposal(&NewProposal {
            id: prop_id.clone(),
            agent: "chief-of-staff".into(),
            project: Some("p1".into()),
            chain: format!("pc{i}"),
            digest: format!("pd{i}"),
            session_id: "s1".into(),
            tool: "github.comment".into(),
            args: json!({"url": format!("https://github.com/org/repo/pull/{i}"), "body": "b".repeat(500)}),
            summary: format!("Comment on PR #{i}"),
            preconditions: vec![],
            status: if i == 39 {
                ProposalStatus::Pending
            } else {
                ProposalStatus::Approved
            },
            created_at: created.clone(),
            expires_at: "2026-11-30T00:00:00.000Z".into(),
            decision: if i == 39 {
                None
            } else {
                Some(ProposalDecision {
                    at: created.clone(),
                    via: "owner".into(),
                    reason: None,
                    note: None,
                })
            },
        })
        .unwrap();
        if i != 39 {
            db.begin_effect(&prop_id).unwrap();
            db.end_effect(
                &prop_id,
                EffectEnd::Done,
                &EffectFields::default(),
                &done_at,
            )
            .unwrap();
        }
    }

    // Real DB reads: BEFORE (legacy 100-row full history) vs AFTER (24h active-first capped at 20).
    let legacy_asks = serde_json::to_value(db.asks_from("chief-of-staff", 100).unwrap()).unwrap();
    let recent_asks =
        serde_json::to_value(db.recent_asks_from("chief-of-staff", cutoff, 20).unwrap()).unwrap();
    let legacy_props =
        serde_json::to_value(db.proposals_from("chief-of-staff", 100).unwrap()).unwrap();
    let recent_props = serde_json::to_value(
        db.recent_proposals_from("chief-of-staff", cutoff, 20)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(legacy_asks.as_array().unwrap().len(), 40);
    assert_eq!(recent_asks.as_array().unwrap().len(), 5);
    assert_eq!(recent_asks[0]["id"], "a39");
    assert_eq!(legacy_props.as_array().unwrap().len(), 40);
    assert_eq!(recent_props.as_array().unwrap().len(), 5);
    assert_eq!(recent_props[0]["id"], "p39");

    let prs: Vec<Value> = (0..20)
        .map(|i| {
            json!({
                "repo": "org/repo",
                "number": 100 + i,
                "state": "reviewed",
                "sha": format!("abc1234567890{i:02}"),
                "mode": "council",
                "attempt": 1,
                "exitCode": 0,
                "updatedAt": "2026-11-22T00:00:00Z",
                "approvalPending": false,
                "clean": false,
                "tooBig": null,
                "report": null,
                "seenSha": format!("abc1234567890{i:02}"),
                "seenAt": "2026-11-21T23:59:00Z",
                "source": "github",
                "reason": null,
            })
        })
        .collect();
    let base_context = |asks: Value, proposals: Value| {
        json!({
            "paused": false,
            "projects": [{"slug": "p1", "goal": "Ship", "repos": ["/repo"]}],
            "agents": [{"name": "spec", "project": "p1", "specialist": {"repos": ["org/repo"], "routing": "backend"}}],
            "consultants": [{"agent": "spec", "repos": ["org/repo"], "routing": "backend", "advice": "optional: ask fleet ask spec"}],
            "reviews": {"dir": "/w", "off": false, "watched": 20, "more": 0, "prs": prs},
            "asks": [],
            "questions": [],
            "proposals": [],
            "threads": [],
            "self": {
                "session": "s1",
                "agent": "chief-of-staff",
                "asks": asks,
                "proposals": proposals,
                "memory": {
                    "agent": (0..40).map(|i| json!({"id": format!("m{i}"), "text": "m".repeat(500), "createdAt": "2026-11-21T00:00:00Z"})).collect::<Vec<_>>(),
                    "project": null,
                    "shared": (0..40).map(|i| json!({"id": format!("s{i}"), "text": "s".repeat(500), "createdAt": "2026-11-21T00:00:00Z"})).collect::<Vec<_>>(),
                }
            }
        })
    };

    // --- Track 1: Pi Chief hygiene ---
    let plain_pi = pi(Some("anthropic/claude-sonnet"), None, None);
    let hardened_pi = chief_pane_profile(plain_pi.clone(), "/tmp/chief/.fleet-resume.md");
    let t1_flags_before = plain_pi.args.as_deref().map_or(0, <[String]>::len);
    let t1_flags_after = hardened_pi.args.as_deref().map_or(0, <[String]>::len);
    assert_eq!(t1_flags_before, 0);
    assert!(t1_flags_after >= 8);

    // --- Track 2: Rotation threshold + resume tail ---
    let local_pi = pi(Some("llama.cpp/qwen3-32b"), None, None);
    let t2_limit_before = DEFAULT_LIMIT_TOKENS;
    let t2_limit_after = effective_context_limit(&local_pi);
    let tail_fixture = "t".repeat(20_000);
    let t2_tail_before_bytes = rotation_tail(&tail_fixture, false).len();
    let t2_tail_after_bytes = rotation_tail(&tail_fixture, true).len();
    assert_eq!(t2_limit_before, 150_000);
    assert_eq!(t2_limit_after, 40_000);
    assert_eq!(t2_tail_before_bytes, 16_000);
    assert_eq!(t2_tail_after_bytes, 3_000);

    // --- Track 3 & 4: Real SQLite DB recency, coordination index, compact CLI JSON, ask omission ---
    let before_context = base_context(legacy_asks, legacy_props);
    let after_db_recency = base_context(recent_asks, recent_props);
    let after_index = index(&after_db_recency);

    let step0_before_pretty = js_stringify_pretty(&before_context).len();
    let step1_db_recency_pretty = js_stringify_pretty(&after_db_recency).len();
    let step2_index_pretty = js_stringify_pretty(&after_index).len();
    let step3_cli_compact = js_stringify(&after_index).len();

    // Track 4 ask/answer echo: real `Asks::answer` response for a 2,000 B request
    // and 1,500 B answer vs the uncompacted pretty-printed full record.
    let ask_db = Rc::new(open_storage(dir.path().join("ask-bench.db")).unwrap());
    let (ask_run, _) = ask_db.begin_run(2).unwrap();
    ask_db
        .begin_session(
            "as1",
            ask_run.id,
            "pi",
            None,
            Some("chief-of-staff"),
            None,
            None,
        )
        .unwrap();
    ask_db
        .begin_session("as2", ask_run.id, "pi", None, Some("spec"), None, None)
        .unwrap();
    let (_, created) = ask_db
        .record_ask(&NewAsk {
            id: "ask-bench-1".into(),
            from: "chief-of-staff".into(),
            to: "spec".into(),
            chain: "bench-chain".into(),
            stack: vec!["spec".into()],
            session_id: "as1".into(),
            request: "r".repeat(2_000),
            created_at: "2026-11-21T10:00:00.000Z".into(),
            deadline_at: "2099-01-01T00:00:00.000Z".into(),
        })
        .unwrap();
    assert!(created);
    let mut ask_opts = AsksOptions::new(
        Rc::clone(&ask_db),
        FleetSpec {
            timezone: "UTC".into(),
            agents: vec![],
            projects: vec![].into(),
        },
    );
    ask_opts.now = Some(Rc::new(|| 1_795_172_400_000));
    let asks_api = create_asks(ask_opts);
    let ask_omitted = asks_api
        .answer(
            "as2",
            Some(&json!({
                "id": "ask-bench-1",
                "answer": "a".repeat(1_500),
            })),
        )
        .unwrap();
    assert_eq!(ask_omitted["recorded"], json!(true));
    assert!(ask_omitted["ask"].get("request").is_none());
    assert!(ask_omitted["ask"].get("answer").is_none());
    assert_eq!(
        ask_omitted["ask"]["contextOmitted"]["read"],
        json!({"method": "ask-result", "params": {"id": "ask-bench-1"}})
    );
    let full_ask = asks_api
        .ask_result(Some(&json!({"id": "ask-bench-1"})))
        .unwrap();
    let ask_full = json!({
        "recorded": true,
        "ask": full_ask,
    });
    let t4_ask_before = js_stringify_pretty(&ask_full).len();
    let t4_ask_after = js_stringify(&ask_omitted).len();

    // --- Track 5: Handoff note (64 KiB -> 16 KiB) + git outputs (3x16 KiB -> 3x4 KiB) ---
    let note_40k = "n".repeat(40 * 1024);
    let git_16k = "g".repeat(16 * 1024);
    let placed = Placed {
        id: "t1".into(),
        project: "p1".into(),
        slug: "task".into(),
        dir: "/tmp/t1".into(),
        branch: Some("feat/x".into()),
        base: Some("origin/main".into()),
        task: "Ship feature".into(),
        kind: fleet::storage::db::ThreadKind::Thread,
        parent: None,
        harness: None,
        step: None,
        plan: false,
        relay: None,
        order: None,
        line: Vec::new(),
        alone: false,
        done_when: None,
    };
    let handoff_prompt = thread_handoff(&placed, "INST", &json!({}), &json!([]), "");
    assert!(handoff_prompt.contains("under 300 words"));
    // Before Track 5, NOTE_BYTES was 64 KiB so a 40 KiB note was inlined verbatim;
    // after Track 5 (NOTE_BYTES = 16 KiB), `read_note` (called by `wake_handoff`)
    // emits a short pointer line instead of the 40 KiB body.
    let note_file = dir.path().join("t1.handoff.md");
    std::fs::write(&note_file, &note_40k).unwrap();
    let note_path = note_file.to_string_lossy().into_owned();
    let note_actual = read_note(&note_path);
    assert!(
        note_actual.contains("larger than 16 KiB") && note_actual.contains(&note_path),
        "unexpected read_note output: {note_actual}"
    );
    let t5_note_before: usize = note_40k.len();
    let t5_note_after: usize = note_actual.len();
    let t5_git_before: usize = 3 * git_16k.len();
    let t5_git_after: usize = 3 * truncate_git_output(&git_16k).len();
    assert!(t5_note_after < 512);
    assert!(t5_note_after < t5_note_before);
    assert!(t5_git_after <= 3 * 4096);

    // --- Track 6: Bootstrap memory, Slack Chief, Decider ---
    let (bootstrap_after, _) = handoff("ROLE", "s1", &after_db_recency, None);
    // Byte-for-byte faithful pre-change `exchange.rs::compose` renderer:
    // unindexed state with the exact 64 KiB split/drop loop, uncapped memory &
    // shared arrays (each under 64 KiB), and unindexed PR reviews.
    let prefix_end = bootstrap_after
        .find("\nProjects and their repositories, as JSON: ")
        .expect("projects header");
    let header_and_contract = &bootstrap_after[..prefix_end];
    let legacy_compose_bytes = |ctx: &Value| -> usize {
        let mut s = ctx.as_object().unwrap().clone();
        let projects = s.remove("projects").unwrap_or_else(|| json!([]));
        let reviews = s.remove("reviews");
        let mut own = s
            .get("self")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut mem = own.remove("memory").unwrap_or(Value::Null);
        let shared = mem.as_object_mut().and_then(|m| m.remove("shared"));
        s.insert("self".into(), Value::Object(own));
        let section = |v: &Value| -> String {
            let text = js_stringify(v);
            if text.len() > 64 * 1024 {
                "(larger than 64 KiB: read it with fleet context)".to_string()
            } else {
                text
            }
        };
        let mut lines = vec![
            header_and_contract.to_string(),
            format!(
                "Projects and their repositories, as JSON: {}",
                section(&projects)
            ),
        ];
        let state_start = lines.len();
        if js_stringify(&Value::Object(s.clone())).len() > 64 * 1024 {
            let mut obligations = serde_json::Map::new();
            for k in [
                "agents",
                "threads",
                "tickets",
                "asks",
                "questions",
                "proposals",
            ] {
                if let Some(v) = s.remove(k) {
                    obligations.insert(k.into(), v);
                }
            }
            let own_val = s.remove("self").unwrap_or(Value::Null);
            for (name, val) in [
                ("Fleet state", Value::Object(s)),
                ("Fleet self", own_val),
                ("Fleet obligations", Value::Object(obligations)),
            ] {
                lines.push(format!("{name}, as JSON: {}", section(&val)));
            }
            let replacements = [
                "Fleet state, as JSON: (read remaining observations with fleet context)",
                "Fleet self, as JSON: (read self with fleet context)",
                "Fleet obligations, as JSON: (read agents/threads/tickets/asks/questions/proposals with fleet context)",
            ];
            for offset in 0..3 {
                if lines[state_start..].iter().map(String::len).sum::<usize>() <= 64 * 1024 {
                    break;
                }
                lines[state_start + offset] = replacements[offset].to_string();
            }
        } else {
            lines.push(format!(
                "Fleet state, as JSON: {}",
                section(&Value::Object(s))
            ));
        }
        if let Some(reviews) = reviews.filter(|v| !v.is_null()) {
            lines.push(format!(
                "PR reviews (pr-review-watch), as JSON: {}",
                section(&reviews)
            ));
        }
        lines.push(format!("Your memory documents, as JSON: {}", section(&mem)));
        if let Some(shared) = shared {
            lines.push(format!("The shared memory, as JSON: {}", section(&shared)));
        }
        lines.push("Reply with one line: ready.".into());
        lines.join("\n").len()
    };
    // Exact legacy bootstrap on the 40-row fixture (where legacy `Fleet self`
    // exceeded 64 KiB and fell back to a pointer, so savings are memory + reviews)
    // AND on a 20-row fixture (where legacy `Fleet self` fits under 64 KiB and
    // was injected verbatim alongside uncapped memory + unindexed reviews).
    let bootstrap_before_40 = legacy_compose_bytes(&before_context);
    let legacy_asks_20 = serde_json::to_value(db.asks_from("chief-of-staff", 20).unwrap()).unwrap();
    let legacy_props_20 =
        serde_json::to_value(db.proposals_from("chief-of-staff", 20).unwrap()).unwrap();
    let before_context_20 = base_context(legacy_asks_20, legacy_props_20);
    let legacy_self_20_bytes = {
        let mut own = before_context_20["self"].as_object().unwrap().clone();
        own.remove("memory");
        js_stringify(&Value::Object(own)).len()
    };
    assert!(
        legacy_self_20_bytes < 64 * 1024,
        "20-row self should fit below 64 KiB to test verbatim legacy injection: {legacy_self_20_bytes}"
    );
    let bootstrap_before_20 = legacy_compose_bytes(&before_context_20);

    // Slack Chief BEFORE (unbounded 30x1800-char quoted history) vs AFTER (16k budget).
    let mut slack_msgs = VecDeque::new();
    slack_msgs.push_back(json!({"from": "member", "ts": "100.0", "text": "r".repeat(1800)}));
    for i in 1..30 {
        slack_msgs.push_back(json!({
            "from": "member",
            "ts": format!("{}.0", 100 + i),
            "text": "m".repeat(1800),
        }));
    }
    let t6_slack_before = quoted(&slack_msgs).len();
    let t6_slack_after = bounded_quoted(&slack_msgs, HISTORY_BUDGET_CHARS, Some("100.0")).len();

    // Decider BEFORE (10x5000 B items under legacy 64 KiB budget) vs AFTER (24 KiB budget).
    let decider_items: Vec<QuestionRecord> = (0..10)
        .map(|i| QuestionRecord {
            id: format!("q-{i}"),
            from: QuestionFrom::Agent("spec".into()),
            project: Some("p1".into()),
            text: format!("Question {i}: {}", "x".repeat(5_000)),
            options: vec![],
            status: fleet::storage::db::QuestionStatus::Open,
            created_at: "2026-11-22T00:00:00.000Z".into(),
            answer: None,
            coordinator: false,
            escalated_at: None,
            escalation: None,
            recommended: None,
            recommended_text: None,
            answered_by: None,
            decider_at: None,
            opened: 0,
        })
        .collect();
    let t6_decider_before =
        decider_prompt_with_budget("chief-of-staff", &decider_items, &[], 64 * 1024).len();
    let t6_decider_after = decider_prompt("chief-of-staff", &decider_items, &[]).len();

    println!(
        "CONTEXT_BUDGET_BENCHMARK \
         T1_pi_flags={t1_flags_before}->{t1_flags_after}(6_discovery_channels_disabled,4_builtin_tools) \
         T2_limit={t2_limit_before}->{t2_limit_after} T2_tail={t2_tail_before_bytes}B(~{}tok)->{t2_tail_after_bytes}B(~{}tok) \
         T3_ctx_before={step0_before_pretty}B(~{}tok) T3_db_recency={step1_db_recency_pretty}B(~{}tok) T3_index={step2_index_pretty}B(~{}tok) \
         T4_cli_compact={step3_cli_compact}B(~{}tok) T4_ask_echo={t4_ask_before}B(~{}tok)->{t4_ask_after}B(~{}tok) \
         T5_note={t5_note_before}B(~{}tok)->{t5_note_after}B(~{}tok) T5_git={t5_git_before}B(~{}tok)->{t5_git_after}B(~{}tok) \
         T6_bootstrap_40={bootstrap_before_40}B(~{}tok)->{}B(~{}tok) \
         T6_bootstrap_20={bootstrap_before_20}B(~{}tok)->{}B(~{}tok) \
         T6_slack={t6_slack_before}B(~{}tok)->{t6_slack_after}B(~{}tok) \
         T6_decider={t6_decider_before}B(~{}tok)->{t6_decider_after}B(~{}tok)",
        t2_tail_before_bytes.div_ceil(4),
        t2_tail_after_bytes.div_ceil(4),
        step0_before_pretty.div_ceil(4),
        step1_db_recency_pretty.div_ceil(4),
        step2_index_pretty.div_ceil(4),
        step3_cli_compact.div_ceil(4),
        t4_ask_before.div_ceil(4),
        t4_ask_after.div_ceil(4),
        t5_note_before.div_ceil(4),
        t5_note_after.div_ceil(4),
        t5_git_before.div_ceil(4),
        t5_git_after.div_ceil(4),
        bootstrap_before_40.div_ceil(4),
        bootstrap_after.len(),
        bootstrap_after.len().div_ceil(4),
        bootstrap_before_20.div_ceil(4),
        bootstrap_after.len(),
        bootstrap_after.len().div_ceil(4),
        t6_slack_before.div_ceil(4),
        t6_slack_after.div_ceil(4),
        t6_decider_before.div_ceil(4),
        t6_decider_after.div_ceil(4),
    );
    assert!(step1_db_recency_pretty < step0_before_pretty);
    assert!(step2_index_pretty < step1_db_recency_pretty);
    assert!(step3_cli_compact < step2_index_pretty);
    assert!(t4_ask_after < t4_ask_before);
    assert!(bootstrap_after.len() < 32 * 1024);
    assert!(bootstrap_after.len() < bootstrap_before_40);
    assert!(bootstrap_after.len() < bootstrap_before_20);
    assert!(t6_slack_after <= HISTORY_BUDGET_CHARS);
    assert!(t6_slack_after < t6_slack_before);
    assert!(t6_decider_after <= PROMPT_BUDGET);
    assert!(t6_decider_after < t6_decider_before);
}

#[test]
fn omitted_proposal_read_pointer_recovers_full_args_past_list_cap() {
    let dir = TempDir::new().unwrap();
    let db = storage_in(&dir);
    let (run, _) = db.begin_run(1).unwrap();
    db.begin_session("s1", run.id, "pi", None, Some("chief-of-staff"), None, None)
        .unwrap();
    let big_body = "full-argument-payload-".repeat(30);
    let (_, created) = db
        .record_proposal(&NewProposal {
            id: "p-target".into(),
            agent: "chief-of-staff".into(),
            project: Some("p1".into()),
            chain: "c-target".into(),
            digest: "d-target".into(),
            session_id: "s1".into(),
            tool: "github.comment".into(),
            args: json!({"body": big_body}),
            summary: "old done proposal".into(),
            preconditions: vec![],
            status: ProposalStatus::Done,
            created_at: "2026-11-18T10:00:00.000Z".into(),
            expires_at: "2026-11-30T00:00:00.000Z".into(),
            decision: Some(ProposalDecision {
                at: "2026-11-18T10:05:00.000Z".into(),
                via: "owner".into(),
                reason: None,
                note: None,
            }),
        })
        .unwrap();
    assert!(created);
    for i in 0..25 {
        let id = format!("p-newer-{i:02}");
        let (_, created) = db
            .record_proposal(&NewProposal {
                id: id.clone(),
                agent: "chief-of-staff".into(),
                project: Some("p1".into()),
                chain: id.clone(),
                digest: id.clone(),
                session_id: "s1".into(),
                tool: "github.comment".into(),
                args: json!({"body": format!("newer-{i}")}),
                summary: id.clone(),
                preconditions: vec![],
                status: ProposalStatus::Done,
                created_at: format!("2026-11-21T10:{i:02}:00.000Z"),
                expires_at: "2026-11-30T00:00:00.000Z".into(),
                decision: Some(ProposalDecision {
                    at: format!("2026-11-21T10:{i:02}:30.000Z"),
                    via: "owner".into(),
                    reason: None,
                    note: None,
                }),
            })
            .unwrap();
        assert!(created);
    }

    let state = json!({
        "self": {
            "proposals": [{
                "id": "p-target",
                "status": "done",
                "args": {"body": big_body},
            }]
        }
    });
    let compact = index(&state);
    let read = &compact["self"]["proposals"][0]["contextOmitted"]["read"];
    assert_eq!(
        read,
        &json!({"method": "context", "params": {"proposal": "p-target"}})
    );
    let caller = Caller::Session {
        session_id: "s1".into(),
    };
    let recovered = recall(&db, &caller, Some(&read["params"]))
        .unwrap()
        .expect("recalled proposal");
    assert_eq!(recovered["proposal"]["id"], "p-target");
    assert_eq!(recovered["proposal"]["args"]["body"], big_body);
}

#[test]
fn pi_model_and_effort_overrides_strip_double_dash_values_without_terminating_options() {
    // `--model -- --no-skills`: `--` is the value of `--model`, not an option terminator.
    let overridden = with_model(
        pi(None, Some(vec!["--model", "--", "--no-skills"]), None),
        "anthropic/claude-sonnet",
    );
    assert_eq!(overridden.model.as_deref(), Some("anthropic/claude-sonnet"));
    assert_eq!(overridden.args, Some(vec!["--no-skills".to_string()]));

    // `--provider -- --model old --no-skills`: `--` is `--provider`'s value, so
    // `--model old` is still recognized and stripped while `--provider --` stays intact.
    let with_provider = with_model(
        pi(
            None,
            Some(vec!["--provider", "--", "--model", "old", "--no-skills"]),
            None,
        ),
        "anthropic/claude-sonnet",
    );
    assert_eq!(
        with_provider.args,
        Some(vec![
            "--provider".to_string(),
            "--".to_string(),
            "--no-skills".to_string(),
        ])
    );

    // `--model` appearing as the value of `--system-prompt` or after a real `--` is preserved.
    let preserved = with_model(
        pi(
            None,
            Some(vec![
                "--system-prompt",
                "--model",
                "--model",
                "old",
                "--",
                "--model",
                "literal",
            ]),
            None,
        ),
        "anthropic/claude-sonnet",
    );
    assert_eq!(
        preserved.args,
        Some(vec![
            "--system-prompt".to_string(),
            "--model".to_string(),
            "--".to_string(),
            "--model".to_string(),
            "literal".to_string(),
        ])
    );

    // Same parser-aware handling for Pi `--thinking` in `with_effort`.
    let effort = with_effort(
        pi(
            None,
            Some(vec![
                "--thinking",
                "--",
                "--system-prompt",
                "--",
                "--no-skills",
            ]),
            None,
        ),
        "high",
    );
    assert_eq!(
        effort.args,
        Some(vec![
            "--system-prompt".to_string(),
            "--".to_string(),
            "--no-skills".to_string(),
            "--thinking".to_string(),
            "high".to_string(),
        ])
    );
}

#[test]
fn pi_fleet_allow_normalization_preserves_bare_print_boundaries() {
    let note = "/tmp/chief/.fleet-resume.md";

    // `--print --fleet-allow=[] first second`: moving `--fleet-allow` ahead of `--print`
    // would make `--print` consume `first` as its value; keep the separator in place.
    for print_flag in ["--print", "-p"] {
        for next_tok in ["first", "---literal"] {
            let profile = pi(
                Some("anthropic/claude-sonnet"),
                Some(vec![print_flag, "--fleet-allow=[]", next_tok, "second"]),
                None,
            );
            let allowed = with_allow(profile.clone(), &["Bash(fleet status:*)".into()])
                .args
                .unwrap();
            let print_pos = allowed.iter().position(|a| a == print_flag).unwrap();
            assert_eq!(
                allowed.get(print_pos + 1).map(String::as_str),
                Some("--fleet-allow"),
                "with_allow must keep --fleet-allow separator after {print_flag} before {next_tok}: {allowed:?}"
            );
            assert_eq!(
                allowed.get(print_pos + 3).map(String::as_str),
                Some(next_tok),
                "positional {next_tok} must remain separated from {print_flag}: {allowed:?}"
            );

            let pane = chief_pane_profile(profile, note).args.unwrap();
            let pane_print_pos = pane.iter().position(|a| a == print_flag).unwrap();
            assert_eq!(
                pane.get(pane_print_pos + 1).map(String::as_str),
                Some("--fleet-allow"),
                "chief_pane_profile must keep --fleet-allow separator after {print_flag} before {next_tok}: {pane:?}"
            );
            assert_eq!(
                pane.get(pane_print_pos + 3).map(String::as_str),
                Some(next_tok),
                "positional {next_tok} must remain separated in pane profile: {pane:?}"
            );
        }

        // When the next token does NOT match Pi's print-value rule (`@file.txt` or `--no-skills`),
        // `--print`/`-p` will not consume it, so `--fleet-allow` hoists cleanly to the front.
        for safe_next in ["@file.txt", "--no-skills"] {
            let profile = pi(
                Some("anthropic/claude-sonnet"),
                Some(vec![print_flag, "--fleet-allow=[]", safe_next]),
                None,
            );
            let allowed = with_allow(profile, &["Bash(fleet status:*)".into()])
                .args
                .unwrap();
            assert_eq!(
                allowed.first().map(String::as_str),
                Some("--fleet-allow"),
                "safe next token {safe_next} after {print_flag} should hoist --fleet-allow: {allowed:?}"
            );
        }
    }
}

#[test]
fn recall_rejects_multiple_selectors_even_with_null_or_non_string_values() {
    let dir = TempDir::new().unwrap();
    let db = storage_in(&dir);
    let (run, _) = db.begin_run(1).unwrap();
    db.begin_session("s1", run.id, "pi", None, Some("chief-of-staff"), None, None)
        .unwrap();
    let caller = Caller::Session {
        session_id: "s1".into(),
    };

    for invalid in [
        json!({"proposal": "p1", "question": null}),
        json!({"proposal": "p1", "thread": 123}),
        json!({"event": null, "question": "q1"}),
        json!({"proposal": null}),
        json!({"question": 42}),
    ] {
        let err = recall(&db, &caller, Some(&invalid))
            .expect_err(&format!("expected range error for {invalid}"));
        assert!(
            err.message()
                .contains("context takes one of project, thread, event, proposal or question"),
            "unexpected error for {invalid}: {}",
            err.message()
        );
    }
}

#[test]
fn pi_model_and_effort_overrides_preserve_optional_value_boundaries() {
    // `--print --model old first second` and `-p --model old ---literal second`:
    // removing `--model old` without a separator would make `--print`/`-p` consume the next token.
    for (print_flag, next_tok) in [("--print", "first"), ("-p", "---literal")] {
        let overridden = with_model(
            pi(
                None,
                Some(vec![print_flag, "--model", "old", next_tok, "second"]),
                None,
            ),
            "anthropic/claude-sonnet",
        );
        assert_eq!(overridden.model.as_deref(), Some("anthropic/claude-sonnet"));
        assert_eq!(
            overridden.args,
            Some(vec![
                print_flag.to_string(),
                "--model".to_string(),
                "anthropic/claude-sonnet".to_string(),
                next_tok.to_string(),
                "second".to_string(),
            ])
        );

        // Idempotent second override replaces the preserved in-place separator cleanly.
        let again = with_model(overridden, "openai/gpt-5");
        assert_eq!(again.model.as_deref(), Some("openai/gpt-5"));
        assert_eq!(
            again.args,
            Some(vec![
                print_flag.to_string(),
                "--model".to_string(),
                "openai/gpt-5".to_string(),
                next_tok.to_string(),
                "second".to_string(),
            ])
        );
    }

    // Multiple `--model` flags: keep only the boundary-bearing separator, strip non-boundary ones.
    let multi = with_model(
        pi(
            None,
            Some(vec![
                "--print", "--model", "old1", "first", "--model", "old2",
            ]),
            None,
        ),
        "anthropic/claude-sonnet",
    );
    assert_eq!(
        multi.args,
        Some(vec![
            "--print".to_string(),
            "--model".to_string(),
            "anthropic/claude-sonnet".to_string(),
            "first".to_string(),
        ])
    );

    // Consecutive `--model` spans after `--print` collapse into one boundary separator.
    let consecutive = with_model(
        pi(
            None,
            Some(vec![
                "--print", "--model", "old1", "--model", "old2", "first",
            ]),
            None,
        ),
        "anthropic/claude-sonnet",
    );
    assert_eq!(
        consecutive.args,
        Some(vec![
            "--print".to_string(),
            "--model".to_string(),
            "anthropic/claude-sonnet".to_string(),
            "first".to_string(),
        ])
    );

    // `--list-models --model old opus` preserves `opus` as positional.
    let list_models = with_model(
        pi(
            None,
            Some(vec!["--list-models", "--model", "old", "opus"]),
            None,
        ),
        "anthropic/claude-sonnet",
    );
    assert_eq!(
        list_models.args,
        Some(vec![
            "--list-models".to_string(),
            "--model".to_string(),
            "anthropic/claude-sonnet".to_string(),
            "opus".to_string(),
        ])
    );

    // Safe next tokens (`@file.txt`, `--no-skills`) do not need an in-place separator.
    for safe_next in ["@file.txt", "--no-skills"] {
        let stripped = with_model(
            pi(
                None,
                Some(vec!["--print", "--model", "old", safe_next]),
                None,
            ),
            "anthropic/claude-sonnet",
        );
        assert_eq!(
            stripped.args,
            Some(vec!["--print".to_string(), safe_next.to_string()])
        );
    }

    // `with_effort` preserves `--print`/`-p`/`--list-models` boundaries too.
    for (flag, next_tok) in [
        ("--print", "first"),
        ("-p", "---literal"),
        ("--list-models", "opus"),
    ] {
        let effort = with_effort(
            pi(
                None,
                Some(vec![
                    flag,
                    "--thinking",
                    "low",
                    next_tok,
                    "--thinking",
                    "medium",
                ]),
                None,
            ),
            "high",
        );
        assert_eq!(
            effort.args,
            Some(vec![
                flag.to_string(),
                "--thinking".to_string(),
                "high".to_string(),
                next_tok.to_string(),
            ])
        );
    }

    // Multiple boundary-bearing `--thinking` spans all receive the overridden effort.
    let dual_effort = with_effort(
        pi(
            None,
            Some(vec![
                "--print",
                "--thinking",
                "low",
                "first",
                "--list-models",
                "--thinking",
                "medium",
                "opus",
            ]),
            None,
        ),
        "high",
    );
    assert_eq!(
        dual_effort.args,
        Some(vec![
            "--print".to_string(),
            "--thinking".to_string(),
            "high".to_string(),
            "first".to_string(),
            "--list-models".to_string(),
            "--thinking".to_string(),
            "high".to_string(),
            "opus".to_string(),
        ])
    );

    // Trailing value-taking Pi options (`--provider`, `-e`, `--model`, etc.) must not
    // swallow `--thinking` as their value: prepend `--thinking <effort>` ahead of them.
    for trailing in [
        vec!["--provider"],
        vec!["--thinking", "low", "--provider"],
        vec!["-e"],
        vec!["--model"],
        vec!["--tools"],
        vec!["--system-prompt"],
    ] {
        let trailing_flag = *trailing.last().unwrap();
        let effort = with_effort(pi(None, Some(trailing), None), "high");
        assert_eq!(
            effort.args,
            Some(vec![
                "--thinking".to_string(),
                "high".to_string(),
                trailing_flag.to_string(),
            ]),
            "trailing {trailing_flag} must not consume --thinking"
        );
    }
}

#[test]
fn can_prepare_rotation_checks_claude_tool_restrictions_and_codex_sandbox() {
    let claude = |args: Option<Vec<&str>>| HarnessProfile {
        kind: HarnessKind::Claude,
        model: None,
        args: args.map(|items| items.into_iter().map(str::to_string).collect()),
        context_limit: None,
    };

    assert!(can_prepare_rotation(&claude(None)));
    assert!(can_prepare_rotation(&claude(Some(vec![
        "--tools", "default"
    ]))));
    assert!(can_prepare_rotation(&claude(Some(vec!["--tools=default"]))));
    assert!(can_prepare_rotation(&claude(Some(vec![
        "--tools",
        "Read,Write",
    ]))));
    assert!(can_prepare_rotation(&claude(Some(vec![
        "--tools", "Read", "Write",
    ]))));
    assert!(can_prepare_rotation(&claude(Some(vec![
        "--disallowedTools",
        "mcp__herdr__agent_start",
    ]))));
    assert!(can_prepare_rotation(&claude(Some(vec![
        "--disallowedTools",
        "Edit(//other/dir/**)",
    ]))));
    assert!(can_prepare_rotation(&claude(Some(vec![
        "--permission-mode",
        "default",
    ]))));
    // Value of `--system-prompt` and args after `--` are not parsed as tool flags.
    assert!(can_prepare_rotation(&claude(Some(vec![
        "--system-prompt",
        "--tools",
        "Read",
    ]))));
    assert!(can_prepare_rotation(&claude(Some(vec![
        "--", "--tools", "Read",
    ]))));

    // Read-only `--tools` lists or empty values disable rotation preparation,
    // even after `chief_pane_profile` appends `--allowedTools=Edit(/...)`.
    for restricted in [
        vec!["--tools", "Read"],
        vec!["--tools=Read,Grep,Glob"],
        vec!["--tools", "Read,Edit"],
        vec!["--tools", ""],
        vec!["--tools="],
        vec!["--tools"],
        vec!["--tools", "Write", "--tools", "Read"],
        vec!["--disallowedTools", "Write"],
        vec!["--disallowedTools=Write"],
        vec!["--disallowed-tools", "Write"],
        vec!["--disallowed-tools=Read,Write"],
        vec!["--disallowedTools", "Read", "Write"],
        vec!["--disallowedTools", "Edit"],
        vec!["--disallowedTools", "Write(*)"],
        vec!["--disallowedTools", "Edit(/**)"],
        vec!["--permission-mode", "plan"],
        vec!["--permission-mode=plan"],
    ] {
        let raw = claude(Some(restricted.clone()));
        assert!(
            !can_prepare_rotation(&raw),
            "expected Claude {restricted:?} to disallow preparation"
        );
        let pane = chief_pane_profile(raw, "/tmp/chief/.fleet-resume.md");
        assert!(
            !can_prepare_rotation_at(&pane, "/tmp/chief/.fleet-resume.md"),
            "chief_pane_profile must not re-enable preparation for Claude {restricted:?}"
        );
    }

    // Scoped `--disallowedTools` blocking the resume note path itself disables preparation,
    // including working-directory-relative, home-relative, and glob patterns.
    let denied_note = claude(Some(vec![
        "--disallowedTools",
        "Write(//tmp/chief/.fleet-resume.md)",
    ]));
    assert!(can_prepare_rotation(&denied_note));
    assert!(!can_prepare_rotation_at(
        &denied_note,
        "/tmp/chief/.fleet-resume.md"
    ));
    assert!(can_prepare_rotation_at(
        &denied_note,
        "/tmp/other/.fleet-resume.md"
    ));

    for relative_deny in [
        "Edit(./.fleet-resume.md)",
        "Write(./.fleet-resume.md)",
        "Write(.fleet-resume.md)",
        "Edit(./*)",
        "Write(./*.md)",
        "Write(*.md)",
        "Edit(**/.fleet-resume.md)",
        "Edit(/.fleet-resume.md)",
        "Write(//tmp/chief/**)",
        "Edit(./sub/../.fleet-resume.md)",
    ] {
        let profile = claude(Some(vec!["--disallowedTools", relative_deny]));
        assert!(
            !can_prepare_rotation_at(&profile, "/tmp/chief/.fleet-resume.md"),
            "expected {relative_deny} to block preparation for /tmp/chief/.fleet-resume.md"
        );
    }

    // Home-relative pattern `Write(~/...)` resolves against `$HOME`.
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
    {
        let home_trim = home.trim_end_matches('/');
        let home_note = format!("{home_trim}/fleet-chief/.fleet-resume.md");
        let home_other = format!("{home_trim}/other-chief/.fleet-resume.md");
        let home_deny = claude(Some(vec![
            "--disallowedTools",
            "Write(~/fleet-chief/.fleet-resume.md)",
        ]));
        assert!(!can_prepare_rotation_at(&home_deny, &home_note));
        assert!(can_prepare_rotation_at(&home_deny, &home_other));

        let home_glob_deny = claude(Some(vec!["--disallowedTools", "Edit(~/fleet-chief/*.md)"]));
        assert!(!can_prepare_rotation_at(&home_glob_deny, &home_note));
        assert!(can_prepare_rotation_at(&home_glob_deny, &home_other));
    }

    // Relative patterns targeting other files must NOT block `.fleet-resume.md`.
    // Single-slash `/...` is strictly relative to the working/settings directory
    // (only `//...` is filesystem-absolute), so `/tmp/chief/.fleet-resume.md`
    // resolves to `/tmp/chief/tmp/chief/.fleet-resume.md` and does NOT match.
    for unrelated_deny in [
        "Write(./other.md)",
        "Edit(other.md)",
        "Write(./*.txt)",
        "Edit(./sub/**)",
        "Write(/other.md)",
        "Write(/tmp/chief/.fleet-resume.md)",
        "Edit(/tmp/chief/.fleet-resume.md)",
    ] {
        let profile = claude(Some(vec!["--disallowedTools", unrelated_deny]));
        assert!(
            can_prepare_rotation_at(&profile, "/tmp/chief/.fleet-resume.md"),
            "expected {unrelated_deny} not to block preparation for /tmp/chief/.fleet-resume.md"
        );
    }

    // Codex `-s=read-only` is also treated as read-only.
    assert!(!can_prepare_rotation(&HarnessProfile {
        kind: HarnessKind::Codex,
        model: None,
        args: Some(vec!["-s=read-only".into()]),
        context_limit: None,
    }));
}

#[test]
fn can_prepare_rotation_checks_claude_settings_permissions_deny() {
    use fleet::daemon::shows::{hook_settings, with_settings};

    let claude = |args: Vec<String>| HarnessProfile {
        kind: HarnessKind::Claude,
        model: None,
        args: Some(args),
        context_limit: None,
    };

    let dir = TempDir::new().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let cwd = root.join("chief");
    let sub = cwd.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    let note = cwd.join(".fleet-resume.md").to_string_lossy().into_owned();

    // 1. Inline JSON `--settings` denying Write/Edit (apart and joined forms).
    for inline in [
        vec![
            "--settings".to_string(),
            r#"{"permissions":{"deny":["Write","Edit"]}}"#.to_string(),
        ],
        vec![r#"--settings={"permissions":{"deny":["Write"]}}"#.to_string()],
        vec![
            "--settings".to_string(),
            r#"{"permissions":{"deny":["Edit(*)"]}}"#.to_string(),
        ],
        vec![
            "--settings".to_string(),
            r#"{"permissions":{"defaultMode":"plan"}}"#.to_string(),
        ],
    ] {
        let raw = claude(inline.clone());
        assert!(
            !can_prepare_rotation(&raw),
            "inline {inline:?} should block preparation"
        );
        let pane = chief_pane_profile(raw, &note);
        assert!(
            !can_prepare_rotation_at(&pane, &note),
            "pane with inline {inline:?} should block preparation"
        );
    }

    // CLI `--permission-mode default` overrides settings `defaultMode: "plan"`.
    let override_plan = claude(vec![
        "--settings".to_string(),
        r#"{"permissions":{"defaultMode":"plan"}}"#.to_string(),
        "--permission-mode".to_string(),
        "default".to_string(),
    ]);
    assert!(can_prepare_rotation_at(&override_plan, &note));

    // Inline JSON with relative and absolute path denies.
    let inline_rel = claude(vec![
        "--settings".to_string(),
        r#"{"permissions":{"deny":["Edit(./.fleet-resume.md)"]}}"#.to_string(),
    ]);
    assert!(!can_prepare_rotation_at(&inline_rel, &note));
    assert!(can_prepare_rotation_at(
        &inline_rel,
        &cwd.join("other.md").to_string_lossy()
    ));
    let inline_abs = claude(vec![
        "--settings".to_string(),
        format!(r#"{{"permissions":{{"deny":["Write(/{note})"]}}}}"#),
    ]);
    assert!(!can_prepare_rotation_at(&inline_abs, &note));
    assert!(can_prepare_rotation_at(
        &inline_abs,
        &root.join("other/.fleet-resume.md").to_string_lossy()
    ));

    // 2. Settings files (absolute, relative to cwd, and folded through `with_settings`).
    let deny_all = cwd.join("deny-all.json");
    std::fs::write(&deny_all, r#"{"permissions":{"deny":["Write","Edit"]}}"#).unwrap();
    let deny_slash = cwd.join("deny-slash.json");
    std::fs::write(
        &deny_slash,
        r#"{"permissions":{"deny":["Write(/.fleet-resume.md)"]}}"#,
    )
    .unwrap();
    let sub_slash = sub.join("policy.json");
    std::fs::write(
        &sub_slash,
        r#"{"permissions":{"deny":["Write(/.fleet-resume.md)"]}}"#,
    )
    .unwrap();
    let sub_cwd_rel = sub.join("cwd-rel.json");
    std::fs::write(
        &sub_cwd_rel,
        r#"{"permissions":{"deny":["Edit(./.fleet-resume.md)"]}}"#,
    )
    .unwrap();
    let unrelated_file = cwd.join("unrelated.json");
    std::fs::write(
        &unrelated_file,
        r#"{"permissions":{"deny":["Read(/.env)","Write(./other.md)"]}}"#,
    )
    .unwrap();

    // Relative and absolute settings file denying Write/Edit or `/.fleet-resume.md` in cwd.
    for args in [
        vec!["--settings".to_string(), "deny-all.json".to_string()],
        vec![format!("--settings={}", deny_all.display())],
        vec!["--settings".to_string(), "deny-slash.json".to_string()],
        vec!["--settings".to_string(), "sub/cwd-rel.json".to_string()],
    ] {
        let mut pane = chief_pane_profile(claude(args.clone()), &note);
        assert!(
            !can_prepare_rotation_at(&pane, &note),
            "unfolded settings {args:?} must block preparation"
        );
        // Fold through `with_settings` just like `daemon.rs` does before starting Claude.
        let folded_out = root.join("folded.json");
        with_settings(
            pane.args.get_or_insert_with(Vec::new),
            &hook_settings("/usr/local/bin/fleet"),
            &cwd,
            &folded_out,
        )
        .expect("fold settings");
        assert!(
            !can_prepare_rotation_at(&pane, &note),
            "folded settings for {args:?} must still block preparation"
        );
    }

    // Single-slash `Write(/.fleet-resume.md)` inside `sub/policy.json` is anchored at `sub/`,
    // so it targets `<cwd>/sub/.fleet-resume.md`, NOT `<cwd>/.fleet-resume.md`!
    let mut sub_pane = chief_pane_profile(
        claude(vec![
            "--settings".to_string(),
            "sub/policy.json".to_string(),
        ]),
        &note,
    );
    assert!(can_prepare_rotation_at(&sub_pane, &note));
    let sub_folded = root.join("sub-folded.json");
    with_settings(
        sub_pane.args.get_or_insert_with(Vec::new),
        &hook_settings("/usr/local/bin/fleet"),
        &cwd,
        &sub_folded,
    )
    .expect("fold sub settings");
    assert!(can_prepare_rotation_at(&sub_pane, &note));

    // Unrelated deny rules in settings do not block preparation.
    let ok_pane = chief_pane_profile(
        claude(vec!["--settings".to_string(), "unrelated.json".to_string()]),
        &note,
    );
    assert!(can_prepare_rotation_at(&ok_pane, &note));

    // `--settings` after `--` or consumed as a value of `--system-prompt` is ignored.
    assert!(can_prepare_rotation_at(
        &claude(vec![
            "--".to_string(),
            "--settings".to_string(),
            r#"{"permissions":{"deny":["Write"]}}"#.to_string(),
        ]),
        &note
    ));
    assert!(can_prepare_rotation_at(
        &claude(vec![
            "--system-prompt".to_string(),
            "--settings".to_string(),
            r#"{"permissions":{"deny":["Write"]}}"#.to_string(),
        ]),
        &note
    ));
}

#[test]
fn can_prepare_rotation_at_checks_pi_guard_reachability_and_symlink_ancestors() {
    let dir = TempDir::new().unwrap();
    let real_root = std::fs::canonicalize(dir.path()).unwrap();
    let real_chief = real_root.join("chief");
    std::fs::create_dir_all(&real_chief).unwrap();
    let real_note = real_chief
        .join(".fleet-resume.md")
        .to_string_lossy()
        .into_owned();

    // Symlinked ancestor pointing to the real chief directory.
    let link_parent = real_root.join("link");
    std::os::unix::fs::symlink(&real_chief, &link_parent).unwrap();
    let symlink_note = link_parent
        .join(".fleet-resume.md")
        .to_string_lossy()
        .into_owned();

    // 1. Unrestricted Pi (no `--fleet-allow`): guard does not gate `write`.
    assert!(can_prepare_rotation_at(
        &pi(None, None, None),
        &symlink_note
    ));

    // 2. Empty `--fleet-allow []` + `chief_pane_profile`:
    //    - On a canonical directory without symlinks, exact-file grant permits the write.
    let canonical_pane = chief_pane_profile(
        pi(None, Some(vec!["--fleet-allow", "[]"]), None),
        &real_note,
    );
    assert!(can_prepare_rotation_at(&canonical_pane, &real_note));

    //    - Through a symlinked ancestor, `allow::exact_file` rejects the grant, so
    //      `can_prepare_rotation_at` returns false instead of waiting 120 s.
    let symlink_pane = chief_pane_profile(
        pi(None, Some(vec!["--fleet-allow", "[]"]), None),
        &symlink_note,
    );
    assert!(can_prepare_rotation(&symlink_pane));
    assert!(!can_prepare_rotation_at(&symlink_pane, &symlink_note));

    // 3. Empty `--fleet-allow []` without any resume grant cannot write even on a real path.
    assert!(!can_prepare_rotation_at(
        &pi(None, Some(vec!["--fleet-allow", "[]"]), None),
        &real_note,
    ));

    // 4. Invalid `--fleet-allow` fails closed.
    assert!(!can_prepare_rotation_at(
        &pi(None, Some(vec!["--fleet-allow", "not-json"]), None),
        &real_note,
    ));

    // 5. Hardlinked `.fleet-resume.md` is rejected by `allow::exact_file` and by
    //    folder-scoped grants (with or without `chief_pane_profile`'s exact grant)
    //    so rotation skips preparation instead of preparing an unwritable note.
    let target = real_chief.join(".fleet-resume.md");
    std::fs::write(&target, "existing").unwrap();
    assert!(can_prepare_rotation_at(&canonical_pane, &real_note));
    let folder_grant = json!([format!("Edit(/{}/**)", real_chief.display())]).to_string();
    let folder_only_profile = pi(None, Some(vec!["--fleet-allow", &folder_grant]), None);
    let folder_pane = chief_pane_profile(folder_only_profile.clone(), &real_note);
    assert!(can_prepare_rotation_at(&folder_only_profile, &real_note));
    assert!(can_prepare_rotation_at(&folder_pane, &real_note));

    let alias = real_chief.join("hardlink.md");
    std::fs::hard_link(&target, &alias).unwrap();
    assert!(!can_prepare_rotation_at(&canonical_pane, &real_note));
    assert!(!can_prepare_rotation_at(&folder_only_profile, &real_note));
    assert!(!can_prepare_rotation_at(&folder_pane, &real_note));
}

#[test]
fn format_token_limit_exceeded_preserves_custom_non_thousand_limits() {
    assert_eq!(format_token_limit_exceeded(160_000, 150_000), "160k > 150k");
    assert_eq!(format_token_limit_exceeded(160_400, 150_000), "161k > 150k");
    assert_eq!(format_token_limit_exceeded(45_000, 40_000), "45k > 40k");
    assert_eq!(format_token_limit_exceeded(5_000, 4_999), "5000 > 4999");
    assert_eq!(format_token_limit_exceeded(4_501, 4_500), "4501 > 4500");
}
