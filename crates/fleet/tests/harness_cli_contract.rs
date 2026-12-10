//! Every flag and subcommand fleet passes to a harness CLI is in the checked
//! list the daily cli-contract workflow verifies against the latest release.

use fleet::config::schema::{HarnessKind, HarnessProfile};
use fleet::daemon::event_router::inspection_profile;
use fleet::daemon::panes::pane_args;
use fleet::daemon::threads::{SessionThread, session_harness};
use fleet::harness::kinds::{
    chief_pane_profile, harness_args, pi_oneshot_hygiene, plan_adversary, read_only,
    review_observer, with_allow, with_effort, with_model, with_pi_guard,
};
use fleet::storage::db::ThreadKind;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

const FLEET_EXTENSION_FLAGS: [&str; 1] = ["--fleet-allow"];

fn cli(kind: HarnessKind) -> &'static str {
    match kind {
        HarnessKind::Claude => "claude",
        HarnessKind::Codex => "codex",
        HarnessKind::Pi => "pi",
    }
}

fn listed() -> BTreeSet<(String, String)> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/harness-cli-flags.txt");
    fs::read_to_string(path)
        .expect("flag list")
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            let (cli, token) = line.split_once(' ').expect("`<cli> <token>` line");
            (cli.to_string(), token.trim().to_string())
        })
        .collect()
}

fn profile(kind: HarnessKind, args: &[&str]) -> HarnessProfile {
    HarnessProfile {
        kind,
        model: Some("m".to_string()),
        args: (!args.is_empty()).then(|| args.iter().map(|arg| (*arg).to_string()).collect()),
        context_limit: None,
    }
}

fn passed(kind: HarnessKind) -> BTreeSet<String> {
    let base = profile(kind, &[]);
    let mut profiles = vec![
        base.clone(),
        with_effort(base.clone(), "high"),
        with_model(base.clone(), "other"),
        with_pi_guard(base.clone(), "/guard"),
        with_allow(base.clone(), &["Bash(x:*)".to_string()]),
        chief_pane_profile(base.clone(), "note"),
        pi_oneshot_hygiene(base.clone(), &[]),
        read_only(&base),
        plan_adversary(&base),
    ];
    let thread = SessionThread {
        id: "t0123456789".into(),
        slug: "fix-login".into(),
        dir: "/p/threads/t0123456789".into(),
        kind: ThreadKind::Discussion,
        harness: None,
        profile: None,
        model: None,
        effort: None,
    };
    profiles.push(session_harness(&base, &thread));
    profiles.extend(inspection_profile(&base).ok());
    for checkout in [true, false] {
        let observers = [
            review_observer(&base, checkout),
            review_observer(&profile(kind, &["--provider", "p"]), checkout),
        ];
        profiles.extend(observers.into_iter().flatten());
    }
    let mut tokens = BTreeSet::new();
    for profile in &profiles {
        let argv = [harness_args(profile), pane_args(profile, "title")];
        for args in argv {
            if kind == HarnessKind::Codex {
                tokens.extend(args.first().filter(|arg| !arg.starts_with('-')).cloned());
            }
            for arg in args
                .iter()
                .filter(|arg| arg.starts_with('-') && arg.len() > 1)
            {
                let flag = arg.split('=').next().expect("flag");
                if !FLEET_EXTENSION_FLAGS.contains(&flag) {
                    tokens.insert(flag.to_string());
                }
            }
        }
    }
    tokens
}

#[test]
fn every_flag_fleet_passes_is_in_the_checked_list() {
    let listed = listed();
    let mut missing = Vec::new();
    for kind in [HarnessKind::Claude, HarnessKind::Codex, HarnessKind::Pi] {
        let tokens = passed(kind);
        assert!(tokens.len() > 5, "{} argv builders ran", cli(kind));
        for token in tokens {
            if !listed.contains(&(cli(kind).to_string(), token.clone())) {
                missing.push(format!("{} {token}", cli(kind)));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "add to tests/fixtures/harness-cli-flags.txt: {missing:?}"
    );
}

#[test]
fn the_checked_list_names_known_clis_and_plain_tokens() {
    for (cli, token) in listed() {
        assert!(["claude", "codex", "pi"].contains(&cli.as_str()), "{cli}");
        assert!(
            !token.is_empty() && !token.contains(char::is_whitespace) && !token.contains('='),
            "{token}"
        );
    }
}
