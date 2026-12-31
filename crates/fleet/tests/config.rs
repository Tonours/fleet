//! Port of `test/config.test.ts`.

mod common;

use common::{
    Fleet, FleetFixture, agent_file, agent_file_default, bin_dir, fake_binary, files,
    google_services, project_file, project_file_default, temp_dir, text, write_fleet,
};
use fleet::config::load::{LoadResult, Overlay, load_config_dir, load_config_in};
use fleet::config::schema::{
    AgentSpec, AutomationMode, AutomationOn, AutomationSpec, AutonomyLevel, Balancer, CatchUp,
    FirebaseConfig, FleetConfig, HarnessKind, HarnessProfile, LinearMode, Machine, ProjectRelay,
    ProjectSpec, RelayGo, Rules, Runtime, Trigger, WakeRule, autonomy_of, is_cron, is_time_zone,
    wake_rule_enabled,
};
use fleet::harness::skills::{COUNCIL, LINEAR_WORKER};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

fn shepherd() -> String {
    agent_file(
        &[
            "harness:",
            "  kind: claude",
            "  model: claude-opus-5-5",
            "  args: [--verbose]",
            "project: pr-ops",
            "triggers:",
            "  - id: morning",
            "    kind: schedule",
            "    cron: \"30 8 * * 1-5\"",
            "  - id: night",
            "    kind: schedule",
            "    cron: \"0 22 * * *\"",
            "    catchUp: skip",
            "  - id: prs",
            "    kind: poll",
            "    source: github-prs",
            "    everyMs: 60000",
            "canAsk: [calc]",
        ]
        .join("\n"),
        "You shepherd pull requests.",
    )
}

fn calc() -> String {
    agent_file("harness:\n  kind: claude", "You compute.")
}

fn pr_ops() -> String {
    project_file(
        &[
            "goal: Keep PRs moving",
            "dir: /work/pr-ops",
            "repos: [/work/repo]",
            "threadHarness:",
            "  kind: claude",
            "rules:",
            "  review-commented: false",
            "  checks-passed: false",
            "canAsk: [pr-shepherd]",
        ]
        .join("\n"),
        "Small commits.",
    )
}

fn errors_of(config_dir: &Path) -> Vec<String> {
    match load_config_dir(config_dir) {
        Ok(_) => panic!("expected the configuration to be refused"),
        Err(errors) => errors,
    }
}

fn expect_refused(config_dir: &Path, fragments: &[&str]) {
    let joined = errors_of(config_dir).join("\n");
    for fragment in fragments {
        assert!(
            joined.contains(fragment),
            "missing {fragment:?} in:\n{joined}"
        );
    }
}

fn loaded(result: LoadResult) -> FleetConfig {
    result.unwrap_or_else(|errors| panic!("{}", errors.join("\n")))
}

fn toml_fixture(toml: String) -> FleetFixture {
    FleetFixture {
        toml: Some(toml),
        ..FleetFixture::default()
    }
}

fn claude() -> HarnessProfile {
    HarnessProfile {
        kind: HarnessKind::Claude,
        model: None,
        args: None,
        context_limit: None,
    }
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| item.to_string()).collect()
}

// it: loads every field of the spec types with defaults applied
#[test]
fn loads_every_field_of_the_spec_types_with_defaults_applied() {
    let fleet = write_fleet(FleetFixture {
        agents: files(&[("pr-shepherd.md", &shepherd()), ("calc.md", &calc())]),
        projects: files(&[("pr-ops.md", &pr_ops())]),
        ..FleetFixture::default()
    });
    let config_dir = fleet.config_dir();
    let config = loaded(load_config_dir(&config_dir));
    assert_eq!(config.timezone, "Europe/Paris");
    assert_eq!(
        config.binaries.node.as_deref(),
        Some(text(&bin_dir(&config_dir).join("node")).as_str())
    );
    assert_eq!(config.binaries.git, "/usr/bin/git");
    let names: Vec<&str> = config
        .agents
        .iter()
        .map(|agent| agent.name.as_str())
        .collect();
    assert_eq!(names, ["calc", "pr-shepherd"]);
    let agent = &config.agents[1];
    assert_eq!(
        agent,
        &AgentSpec {
            harness_profile: None,
            pane_profile: None,
            specialist: None,
            slack: false,
            name: "pr-shepherd".to_string(),
            role: "You shepherd pull requests.".to_string(),
            harness: HarnessProfile {
                kind: HarnessKind::Claude,
                model: Some("claude-opus-5-5".to_string()),
                args: Some(strings(&["--verbose"])),
                context_limit: None,
            },
            project: Some("pr-ops".to_string()),
            triggers: vec![
                Trigger::Schedule {
                    id: "morning".to_string(),
                    cron: "30 8 * * 1-5".to_string(),
                    catch_up: CatchUp::Latest,
                    description: None,
                },
                Trigger::Schedule {
                    id: "night".to_string(),
                    cron: "0 22 * * *".to_string(),
                    catch_up: CatchUp::Skip,
                    description: None,
                },
                Trigger::Poll {
                    id: "prs".to_string(),
                    source: "github-prs".to_string(),
                    every_ms: 60000,
                },
            ],
            tools: vec![],
            autonomy: vec![],
            can_ask: strings(&["calc"]),
            allow: Vec::new(),
        }
    );
    let first = &config.agents[0];
    assert!(first.triggers.is_empty());
    assert!(first.tools.is_empty());
    assert!(first.autonomy.is_empty());
    assert!(first.can_ask.is_empty());
    assert_eq!(
        config.projects,
        vec![ProjectSpec {
            slug: "pr-ops".to_string(),
            goal: "Keep PRs moving".to_string(),
            dir: "/work/pr-ops".to_string(),
            repos: strings(&["/work/repo"]),
            instructions: "Small commits.".to_string(),
            thread_harness: claude(),
            follow_up_profile: None,
            relay: None,
            rules: Rules {
                review_commented: Some(false),
                checks_passed: Some(false),
                ..Rules::default()
            },
            can_ask: strings(&["pr-shepherd"]),
            linear: None,
            setup: None,
            worktree: Default::default(),
            queue: None,
            orders: false,
        }]
    );
    assert_eq!(autonomy_of(agent, "github.comment"), AutonomyLevel::Prepare);
    let project = &config.projects[0];
    assert!(wake_rule_enabled(project, WakeRule::ChecksFailed));
    assert!(!wake_rule_enabled(project, WakeRule::ReviewCommented));
    assert!(!wake_rule_enabled(project, WakeRule::ChecksPassed));
}

// it: accepts an empty fleet with no agents or projects directory
#[test]
fn accepts_an_empty_fleet_with_no_agents_or_projects_directory() {
    let fleet = write_fleet(FleetFixture::default());
    let config = loaded(load_config_dir(&fleet.config_dir()));
    assert!(config.agents.is_empty());
    assert!(config.projects.is_empty());
}

// it: accepts empty agents and projects directories and ignores dotfiles
#[test]
fn accepts_empty_agents_and_projects_directories_and_ignores_dotfiles() {
    let fleet = write_fleet(FleetFixture {
        agents: files(&[(".DS_Store", "x")]),
        projects: files(&[]),
        ..FleetFixture::default()
    });
    assert!(load_config_dir(&fleet.config_dir()).is_ok());
}

// it: tolerates a UTF-8 BOM and a matching frontmatter name
#[test]
fn tolerates_a_utf_8_bom_and_a_matching_frontmatter_name() {
    let content = format!(
        "\u{feff}{}",
        agent_file_default("name: calc\nharness:\n  kind: claude")
    );
    let fleet = write_fleet(FleetFixture {
        agents: files(&[("calc.md", &content)]),
        ..FleetFixture::default()
    });
    assert!(load_config_dir(&fleet.config_dir()).is_ok());
}

// it: ignores stray top-level files next to fleet.toml
#[test]
fn ignores_stray_top_level_files_next_to_fleet_toml() {
    let fleet = write_fleet(FleetFixture::default());
    let config_dir = fleet.config_dir();
    fs::write(config_dir.join("notes.txt"), "hello").unwrap();
    assert!(load_config_dir(&config_dir).is_ok());
}

// it: refuses a missing fleet.toml
#[test]
fn refuses_a_missing_fleet_toml() {
    let config_dir = temp_dir();
    expect_refused(config_dir.path(), &["fleet.toml: cannot read"]);
}

// it: refuses unparseable TOML
#[test]
fn refuses_unparseable_toml() {
    let fleet = write_fleet(toml_fixture("timezone = ".to_string()));
    expect_refused(&fleet.config_dir(), &["fleet.toml: invalid TOML"]);
}

// it: refuses an unknown key at the top level and in [binaries]
#[test]
fn refuses_an_unknown_key_at_the_top_level_and_in_binaries() {
    let bin = temp_dir();
    let node = text(&fake_binary(bin.path(), "node"));
    let toml = format!(
        "timezone = \"UTC\"\ncolor = \"blue\"\n[binaries]\nnode = \"{node}\"\nherdr = \"{node}\"\nbash = \"{node}\"\n"
    );
    let fleet = write_fleet(toml_fixture(toml));
    expect_refused(&fleet.config_dir(), &["color", "binaries", "bash"]);
}

// it: takes an optional executable gh in [binaries]
#[test]
fn takes_an_optional_executable_gh_in_binaries() {
    let bin = temp_dir();
    let node = text(&fake_binary(bin.path(), "node"));
    let gh = text(&fake_binary(bin.path(), "gh"));
    let base = format!("timezone = \"UTC\"\n[binaries]\nnode = \"{node}\"\nherdr = \"{node}\"\n");
    let plain = loaded(load_config_dir(
        &write_fleet(toml_fixture(base.clone())).config_dir(),
    ));
    assert_eq!(plain.binaries.gh, None);
    let set_toml = format!("{base}gh = \"{gh}\"\n");
    let set = loaded(load_config_dir(
        &write_fleet(toml_fixture(set_toml)).config_dir(),
    ));
    assert_eq!(set.binaries.gh, Some(gh));
    let relative = write_fleet(toml_fixture(format!("{base}gh = \"gh\"\n")));
    expect_refused(
        &relative.config_dir(),
        &["fleet.toml: binaries.gh: must be an absolute path"],
    );
    let bin_path = text(bin.path());
    let missing = write_fleet(toml_fixture(format!("{base}gh = \"{bin_path}/nope\"\n")));
    expect_refused(
        &missing.config_dir(),
        &[&format!(
            "binaries.gh: {bin_path}/nope is not an executable file"
        )],
    );
}

#[test]
fn picks_the_runtime_herdr_by_default_hc_with_its_binary() {
    let bin = temp_dir();
    let node = text(&fake_binary(bin.path(), "node"));
    let hc = text(&fake_binary(bin.path(), "hc"));
    let binaries = format!("[binaries]\nnode = \"{node}\"\nherdr = \"{node}\"\n");
    let plain = loaded(load_config_dir(
        &write_fleet(toml_fixture(format!("timezone = \"UTC\"\n{binaries}"))).config_dir(),
    ));
    assert_eq!(plain.runtime, Runtime::Herdr);
    assert_eq!(plain.binaries.hc, None);
    let set = loaded(load_config_dir(
        &write_fleet(toml_fixture(format!(
            "timezone = \"UTC\"\nruntime = \"hc\"\n{binaries}hc = \"{hc}\"\n"
        )))
        .config_dir(),
    ));
    assert_eq!(set.runtime, Runtime::Hc);
    assert_eq!(set.binaries.hc, Some(hc.clone()));
    let missing = write_fleet(toml_fixture(format!(
        "timezone = \"UTC\"\nruntime = \"hc\"\n{binaries}"
    )));
    expect_refused(
        &missing.config_dir(),
        &["fleet.toml: binaries: hc is required when runtime = \"hc\""],
    );
    let without_herdr = loaded(load_config_dir(
        &write_fleet(toml_fixture(format!(
            "timezone = \"UTC\"\nruntime = \"hc\"\n[binaries]\nnode = \"{node}\"\nhc = \"{hc}\"\n"
        )))
        .config_dir(),
    ));
    assert_eq!(without_herdr.binaries.herdr, None);
    let herdr_without_node = loaded(load_config_dir(
        &write_fleet(toml_fixture(format!(
            "timezone = \"UTC\"\n[binaries]\nherdr = \"{node}\"\n"
        )))
        .config_dir(),
    ));
    assert_eq!(herdr_without_node.runtime, Runtime::Herdr);
    assert_eq!(herdr_without_node.binaries.node, None);
    let hc_without_node_or_herdr = loaded(load_config_dir(
        &write_fleet(toml_fixture(format!(
            "timezone = \"UTC\"\nruntime = \"hc\"\n[binaries]\nhc = \"{hc}\"\n"
        )))
        .config_dir(),
    ));
    assert_eq!(hc_without_node_or_herdr.runtime, Runtime::Hc);
    assert_eq!(hc_without_node_or_herdr.binaries.node, None);
    assert_eq!(hc_without_node_or_herdr.binaries.herdr, None);
    assert_eq!(hc_without_node_or_herdr.binaries.hc, Some(hc.clone()));
    expect_refused(
        &write_fleet(toml_fixture("timezone = \"UTC\"\n[binaries]\n".to_string())).config_dir(),
        &["fleet.toml: binaries.herdr"],
    );
    expect_refused(
        &write_fleet(toml_fixture(
            "timezone = \"UTC\"\nruntime = \"hc\"\n[binaries]\n".to_string(),
        ))
        .config_dir(),
        &["fleet.toml: binaries: hc is required when runtime = \"hc\""],
    );
    expect_refused(
        &write_fleet(toml_fixture(format!(
            "timezone = \"UTC\"\n[binaries]\nnode = \"{node}\"\nhc = \"{hc}\"\n"
        )))
        .config_dir(),
        &["fleet.toml: binaries.herdr"],
    );
    let unknown = write_fleet(toml_fixture(format!(
        "timezone = \"UTC\"\nruntime = \"tmux\"\n{binaries}"
    )));
    expect_refused(
        &unknown.config_dir(),
        &["fleet.toml: runtime: must be \"herdr\" or \"hc\""],
    );
}

// it: takes a review agent and trusted requester IDs, and requires both the allowlist and gh
#[test]
fn takes_a_review_agent_and_trusted_requester_ids_and_requires_the_allowlist_and_gh() {
    let bin = temp_dir();
    let node = text(&fake_binary(bin.path(), "node"));
    let gh = text(&fake_binary(bin.path(), "gh"));
    let base = format!(
        "timezone = \"UTC\"\n[binaries]\nnode = \"{node}\"\nherdr = \"{node}\"\nclaude = \"{node}\"\n"
    );
    let fixture = |toml: String| FleetFixture {
        toml: Some(toml),
        agents: files(&[("calc.md", &calc())]),
        ..FleetFixture::default()
    };
    let plain = loaded(load_config_dir(
        &write_fleet(fixture(base.clone())).config_dir(),
    ));
    assert_eq!(plain.reviews.agent, None);
    assert!(plain.reviews.trusted_requester_ids.is_empty());
    let reviews = "[reviews]\nagent = \"calc\"\ntrusted-requester-ids = [\"U_owner\"]\n";
    let set = loaded(load_config_dir(
        &write_fleet(fixture(format!("{base}gh = \"{gh}\"\n{reviews}"))).config_dir(),
    ));
    assert_eq!(set.reviews.agent.as_deref(), Some("calc"));
    assert_eq!(set.reviews.trusted_requester_ids, ["U_owner"]);
    expect_refused(
        &write_fleet(fixture(format!("{base}{reviews}"))).config_dir(),
        &["fleet.toml: binaries.gh: required by reviews.agent"],
    );
    expect_refused(
        &write_fleet(fixture(format!(
            "{base}gh = \"{gh}\"\n[reviews]\nagent = \"calc\"\n"
        )))
        .config_dir(),
        &["fleet.toml: reviews.trusted-requester-ids: required by reviews.agent"],
    );
    expect_refused(
        &write_fleet(fixture(format!(
            "{base}gh = \"{gh}\"\n[reviews]\nagent = \"ghost\"\ntrusted-requester-ids = [\"U_owner\"]\n"
        )))
        .config_dir(),
        &["fleet.toml: reviews.agent: \"ghost\" is not an agent"],
    );
}

// it: refuses the review watcher together with a review agent, naming both keys
#[test]
fn refuses_the_review_watch_next_to_a_review_agent_and_accepts_each_alone() {
    let bin = temp_dir();
    let node = text(&fake_binary(bin.path(), "node"));
    let gh = text(&fake_binary(bin.path(), "gh"));
    let base = format!(
        "timezone = \"UTC\"\n[binaries]\nnode = \"{node}\"\nherdr = \"{node}\"\nclaude = \"{node}\"\ngh = \"{gh}\"\n"
    );
    let fixture = |toml: String| FleetFixture {
        toml: Some(toml),
        agents: files(&[("calc.md", &calc())]),
        ..FleetFixture::default()
    };
    let reviews = "[reviews]\nagent = \"calc\"\ntrusted-requester-ids = [\"U_owner\"]\n";
    loaded(load_config_dir(
        &write_fleet(fixture(format!("{base}{reviews}"))).config_dir(),
    ));
    let watcher = "[sources]\nreview-watch = \"/nowhere/acmeco\"\n";
    loaded(load_config_dir(
        &write_fleet(fixture(format!("{base}{watcher}"))).config_dir(),
    ));
    let errors = match load_config_dir(
        &write_fleet(fixture(format!("{base}{watcher}{reviews}"))).config_dir(),
    ) {
        Ok(_) => panic!("the native engine would review the same request"),
        Err(errors) => errors,
    };
    assert!(
        errors
            .iter()
            .any(|error| error.contains("sources.review-watch") && error.contains("reviews.agent")),
        "{errors:?}"
    );
}

// it: takes harness homes as absolute paths in [homes], none by default, and refuses relative paths and unknown keys
#[test]
fn takes_harness_homes_as_absolute_paths_in_homes_none_by_default_and_refuses_relative_paths_and_unknown_keys()
 {
    let bin = temp_dir();
    let node = text(&fake_binary(bin.path(), "node"));
    let base = format!("timezone = \"UTC\"\n[binaries]\nnode = \"{node}\"\nherdr = \"{node}\"\n");
    let plain = loaded(load_config_dir(
        &write_fleet(toml_fixture(base.clone())).config_dir(),
    ));
    assert_eq!(plain.homes, Default::default());
    let set = loaded(load_config_dir(
        &write_fleet(toml_fixture(format!(
            "{base}[homes]\nclaude = \"/Volumes/x/claude\"\npi = \"/nowhere/pi\"\n"
        )))
        .config_dir(),
    ));
    assert_eq!(set.homes.claude.as_deref(), Some("/Volumes/x/claude"));
    assert_eq!(set.homes.codex, None);
    assert_eq!(set.homes.pi.as_deref(), Some("/nowhere/pi"));
    expect_refused(
        &write_fleet(toml_fixture(format!(
            "{base}[homes]\ncodex = \"codex\"\ngemini = \"/g\"\n"
        )))
        .config_dir(),
        &[
            "fleet.toml: homes.codex: must be an absolute path",
            "gemini",
        ],
    );
}

// it: refuses retired pr-review-watch and unknown keys in [sources]
#[test]
fn refuses_retired_pr_review_watch_and_unknown_keys_in_sources() {
    let bin = temp_dir();
    let node = text(&fake_binary(bin.path(), "node"));
    let base = format!("timezone = \"UTC\"\n[binaries]\nnode = \"{node}\"\nherdr = \"{node}\"\n");
    let plain = loaded(load_config_dir(
        &write_fleet(toml_fixture(base.clone())).config_dir(),
    ));
    assert_eq!(plain.sources, Default::default());
    expect_refused(
        &write_fleet(toml_fixture(format!(
            "{base}[sources]\npr-review-watch = \"/nowhere/pr-review-watch\"\ngithub = \"/g\"\n"
        )))
        .config_dir(),
        &["pr-review-watch", "github"],
    );
}

// it: takes the routines state folder as an absolute path in [sources], none by default, and refuses a relative path
#[test]
fn takes_the_routines_state_folder_as_an_absolute_path_in_sources_none_by_default_and_refuses_a_relative_path()
 {
    let bin = temp_dir();
    let node = text(&fake_binary(bin.path(), "node"));
    let base = format!("timezone = \"UTC\"\n[binaries]\nnode = \"{node}\"\nherdr = \"{node}\"\n");
    let plain = loaded(load_config_dir(
        &write_fleet(toml_fixture(base.clone())).config_dir(),
    ));
    assert_eq!(plain.sources.routines, None);
    let set = loaded(load_config_dir(
        &write_fleet(toml_fixture(format!(
            "{base}[sources]\nroutines = \"/state/routines\"\n"
        )))
        .config_dir(),
    ));
    assert_eq!(set.sources.routines.as_deref(), Some("/state/routines"));
    assert_eq!(set.sources.review_watch, None);
    expect_refused(
        &write_fleet(toml_fixture(format!(
            "{base}[sources]\nroutines = \"state\"\n"
        )))
        .config_dir(),
        &["fleet.toml: sources.routines: must be an absolute path"],
    );
}

// it: refuses [sources] routines together with "report" in slack.mute or slack.digest, and accepts either alone
#[test]
fn refuses_sources_routines_together_with_report_in_slack_mute_or_digest_and_accepts_either_alone()
{
    let routines = "[sources]\nroutines = \"/state/routines\"\n";
    for key in ["mute", "digest"] {
        let slack = format!("[slack]\nowner = \"U01ABC\"\n{key} = [\"report\"]\n");
        slack_refused(
            &format!("{routines}{slack}"),
            &[&format!(
                "fleet.toml: sources.routines: cannot be set while \"report\" is listed in slack.{key}"
            )],
        );
        // Without the key, the same Slack table loads as before.
        slack_loaded(&slack);
    }
    let other = "[slack]\nowner = \"U01ABC\"\nmute = [\"idle\"]\ndigest = [\"ended\"]\n";
    let kept = slack_loaded(&format!("{routines}{other}"));
    assert_eq!(kept.sources.routines.as_deref(), Some("/state/routines"));
}

// it: takes the review watcher folder as an optional absolute path in [sources]
#[test]
fn takes_the_review_watch_folder_as_an_optional_absolute_path_in_sources() {
    let bin = temp_dir();
    let node = text(&fake_binary(bin.path(), "node"));
    let base = format!("timezone = \"UTC\"\n[binaries]\nnode = \"{node}\"\nherdr = \"{node}\"\n");
    let alone = loaded(load_config_dir(
        &write_fleet(toml_fixture(format!(
            "{base}[sources]\nroutines = \"/nowhere/routines\"\n"
        )))
        .config_dir(),
    ));
    assert_eq!(alone.sources.review_watch, None);
    let current = loaded(load_config_dir(
        &write_fleet(toml_fixture(format!(
            "{base}[sources]\nroutines = \"/nowhere/routines\"\nreview-watch = \"/nowhere/acmeco\"\n"
        )))
        .config_dir(),
    ));
    assert_eq!(
        current.sources.review_watch.as_deref(),
        Some("/nowhere/acmeco")
    );
    assert_eq!(
        current.sources.routines.as_deref(),
        Some("/nowhere/routines")
    );
    expect_refused(
        &write_fleet(toml_fixture(format!(
            "{base}[sources]\nreview-watch = \"acmeco\"\n"
        )))
        .config_dir(),
        &["fleet.toml: sources.review-watch: must be an absolute path"],
    );
}

// it: takes the verify-fixes skill as an optional string in [council], none by default, and ignores the retired marker
#[test]
fn takes_the_verify_fixes_skill_in_council_and_ignores_the_retired_marker() {
    let bin = temp_dir();
    let node = text(&fake_binary(bin.path(), "node"));
    let base = format!("timezone = \"UTC\"\n[binaries]\nnode = \"{node}\"\nherdr = \"{node}\"\n");
    for (council, verify_fixes) in [
        ("", None),
        ("[council]\nauto-verdict = true\n", None),
        ("[council]\nmarker = \"review:v1\"\n", None),
        (
            "[council]\nmarker = \"review:v1\"\nverify-fixes = \"/verify-fixes\"\n",
            Some("/verify-fixes"),
        ),
    ] {
        let config = loaded(load_config_dir(
            &write_fleet(toml_fixture(format!("{base}{council}"))).config_dir(),
        ));
        assert_eq!(config.council.verify_fixes.as_deref(), verify_fixes);
        assert_eq!(
            config.council.auto_verdict,
            council.contains("auto-verdict = true")
        );
    }
}

// it: refuses an empty verify-fixes skill and unknown keys in [council]
#[test]
fn refuses_an_empty_verify_fixes_skill_and_unknown_keys_in_council() {
    let bin = temp_dir();
    let node = text(&fake_binary(bin.path(), "node"));
    let base = format!("timezone = \"UTC\"\n[binaries]\nnode = \"{node}\"\nherdr = \"{node}\"\n");
    expect_refused(
        &write_fleet(toml_fixture(format!(
            "{base}[council]\nauto-verdict = true\nverify-fixes = \"/verify\"\n"
        )))
        .config_dir(),
        &[
            "fleet.toml: council: auto-verdict delegates verification to the council; remove verify-fixes",
        ],
    );
    expect_refused(
        &write_fleet(toml_fixture(format!(
            "{base}[council]\nverify-fixes = \"\"\n"
        )))
        .config_dir(),
        &["fleet.toml: council.verify-fixes: Too small: expected string to have >=1 characters"],
    );
    expect_refused(
        &write_fleet(toml_fixture(format!("{base}[council]\nskill = \"x\"\n"))).config_dir(),
        &["fleet.toml: council: Unrecognized key: \"skill\""],
    );
}

// it: leaves the balancer off by default, takes its machines in [balancer], and refuses bad ones with their path
#[test]
fn leaves_the_balancer_off_by_default_takes_its_machines_and_refuses_bad_ones_with_their_path() {
    let bin = temp_dir();
    let node = text(&fake_binary(bin.path(), "node"));
    let base = format!("timezone = \"UTC\"\n[binaries]\nnode = \"{node}\"\nherdr = \"{node}\"\n");
    let balancer = |body: &str| {
        loaded(load_config_dir(
            &write_fleet(toml_fixture(format!("{base}{body}"))).config_dir(),
        ))
        .balancer
    };
    let mini = "[[balancer.machines]]\nname = \"minimarchy\"\nssh = \"mini.lan\"\n";
    let machine = Machine {
        name: "minimarchy".to_string(),
        ssh: "mini.lan".to_string(),
        threads: None,
        code: None,
        hours: None,
    };
    let off = Balancer {
        enabled: false,
        min_memory_gb: 3,
        min_disk_gb: 15,
        threads: None,
        machines: Vec::new(),
    };
    assert_eq!(balancer(""), off);
    assert_eq!(balancer("[balancer]\nenabled = false\n"), off);
    assert_eq!(
        balancer(mini),
        Balancer {
            machines: vec![machine.clone()],
            ..off.clone()
        }
    );
    assert_eq!(
        balancer(&format!(
            "[balancer]\nenabled = true\nmin-memory-gb = 64\nmin-disk-gb = 1000\nthreads = 1\n{mini}threads = 2\ncode = false\n[[balancer.machines]]\nname = \"i7\"\nssh = \"i7\"\nhours = \"02:00-18:00\"\n"
        )),
        Balancer {
            enabled: true,
            min_memory_gb: 64,
            min_disk_gb: 1000,
            threads: Some(1),
            machines: vec![
                Machine {
                    threads: Some(2),
                    code: Some(false),
                    ..machine
                },
                Machine {
                    name: "i7".to_string(),
                    ssh: "i7".to_string(),
                    threads: None,
                    code: None,
                    hours: Some((120, 1080)),
                },
            ],
        }
    );
    let nine: String = (1..=9)
        .map(|n| format!("[[balancer.machines]]\nname = \"m{n}\"\nssh = \"m{n}\"\n"))
        .collect();
    for (body, refusal) in [
        (
            "[balancer]\nenabled = true\n".to_string(),
            "fleet.toml: balancer.enabled: needs at least one [[balancer.machines]]",
        ),
        (
            "[balancer]\nenabled = \"yes\"\n".to_string(),
            "fleet.toml: balancer.enabled: Invalid input: expected boolean, received string",
        ),
        (
            "[balancer]\nmin-memory-gb = 0\n".to_string(),
            "fleet.toml: balancer.min-memory-gb: must be a whole number from 1 to 64",
        ),
        (
            "[balancer]\nmin-disk-gb = 1001\n".to_string(),
            "fleet.toml: balancer.min-disk-gb: must be a whole number from 1 to 1000",
        ),
        (
            "[balancer]\nthreads = 1.5\n".to_string(),
            "fleet.toml: balancer.threads: must be a whole number from 1 to 64",
        ),
        (
            "[balancer]\nmachine = \"mini\"\n".to_string(),
            "fleet.toml: balancer: Unrecognized key: \"machine\"",
        ),
        (
            format!("{mini}{mini}"),
            "fleet.toml: balancer.machines.1.name: minimarchy is already a machine",
        ),
        (
            format!("{mini}hours = \"02:00-25:00\"\n"),
            "fleet.toml: balancer.machines.0.hours: must be HH:MM-HH:MM with two different valid times",
        ),
        (
            mini.replace("minimarchy", "local"),
            "fleet.toml: balancer.machines.0.name: is reserved for this machine",
        ),
        (
            mini.replace("mini.lan", "-oProxyCommand=x"),
            "fleet.toml: balancer.machines.0.ssh: must be a letter or digit",
        ),
        (
            format!("{mini}cpus = 4\n"),
            "fleet.toml: balancer.machines.0: Unrecognized key: \"cpus\"",
        ),
        (
            nine,
            "fleet.toml: balancer.machines: Too big: expected array to have <=8 items",
        ),
    ] {
        expect_refused(
            &write_fleet(toml_fixture(format!("{base}{body}"))).config_dir(),
            &[refusal],
        );
    }
}

// it: takes the idle commands as lists starting with an executable in [host], none by default, and refuses bad commands and unknown keys
#[test]
fn takes_the_idle_commands_as_lists_starting_with_an_executable_in_host_none_by_default_and_refuses_bad_commands_and_unknown_keys()
 {
    let bin = temp_dir();
    let node = text(&fake_binary(bin.path(), "node"));
    let ssh = text(&fake_binary(bin.path(), "ssh"));
    let base = format!("timezone = \"UTC\"\n[binaries]\nnode = \"{node}\"\nherdr = \"{node}\"\n");
    let plain = loaded(load_config_dir(
        &write_fleet(toml_fixture(base.clone())).config_dir(),
    ));
    assert_eq!(plain.host, Default::default());
    let set = loaded(load_config_dir(
        &write_fleet(toml_fixture(format!(
            "{base}[host]\nidle = [[\"{node}\"], [\"{ssh}\", \"-o\", \"BatchMode=yes\", \"laptop\", \"\"]]\n"
        )))
        .config_dir(),
    ));
    assert_eq!(
        set.host.idle,
        Some(vec![
            vec![node.clone()],
            strings(&[&ssh, "-o", "BatchMode=yes", "laptop", ""]),
        ])
    );
    expect_refused(
        &write_fleet(toml_fixture(format!(
            "{base}[host]\nidle = [[\"ssh\", \"laptop\"]]\npresence = \"herdr\"\n"
        )))
        .config_dir(),
        &[
            "fleet.toml: host.idle.0.0: must be an absolute path",
            "presence",
        ],
    );
    let bin_path = text(bin.path());
    expect_refused(
        &write_fleet(toml_fixture(format!(
            "{base}[host]\nidle = [[\"{node}\"], [\"{bin_path}/nope\"]]\n"
        )))
        .config_dir(),
        &[&format!(
            "fleet.toml: host.idle.1: {bin_path}/nope is not an executable file"
        )],
    );
    let nine = vec![format!("[\"{node}\"]"); 9].join(", ");
    for idle in ["[]", "[[]]", &format!("[{nine}]")] {
        let fleet = write_fleet(toml_fixture(format!("{base}[host]\nidle = {idle}\n")));
        let errors = errors_of(&fleet.config_dir());
        assert!(
            errors.join("\n").contains("fleet.toml: host.idle"),
            "{idle}"
        );
    }
}

// it: refuses a non-IANA timezone and an offset
#[test]
fn refuses_a_non_iana_timezone_and_an_offset() {
    assert!(is_time_zone("Europe/Paris"));
    assert!(!is_time_zone("Mars/Olympus"));
    assert!(!is_time_zone("+01:00"));
    let bin = temp_dir();
    let node = text(&fake_binary(bin.path(), "node"));
    let toml =
        format!("timezone = \"Mars/Olympus\"\n[binaries]\nnode = \"{node}\"\nherdr = \"{node}\"\n");
    expect_refused(
        &write_fleet(toml_fixture(toml)).config_dir(),
        &["fleet.toml: timezone: must be an IANA time zone"],
    );
}

// it: refuses relative, missing and non-executable binaries, and a missing herdr
#[test]
fn refuses_relative_missing_and_non_executable_binaries_and_a_missing_herdr() {
    let bin = temp_dir();
    let plain = bin.path().join("plain");
    fs::write(&plain, "").unwrap();
    fs::set_permissions(&plain, fs::Permissions::from_mode(0o644)).unwrap();
    let toml = "timezone = \"UTC\"\n[binaries]\ngit = \"bin/git\"\n".to_string();
    expect_refused(
        &write_fleet(toml_fixture(toml)).config_dir(),
        &[
            "fleet.toml: binaries.git: must be an absolute path",
            "fleet.toml: binaries.herdr",
        ],
    );
    let bin_path = text(bin.path());
    let plain_path = text(&plain);
    let toml2 = format!(
        "timezone = \"UTC\"\n[binaries]\ngit = \"{bin_path}/nope\"\nherdr = \"{plain_path}\"\n"
    );
    expect_refused(
        &write_fleet(toml_fixture(toml2)).config_dir(),
        &[
            &format!("binaries.git: {bin_path}/nope is not an executable file"),
            &format!("binaries.herdr: {plain_path} is not an executable file"),
        ],
    );
    let hc = text(&fake_binary(bin.path(), "hc"));
    let stale_node_toml = format!(
        "timezone = \"UTC\"\nruntime = \"hc\"\n[binaries]\nnode = \"{bin_path}/deleted-node\"\nhc = \"{hc}\"\n"
    );
    let loaded = load_config_dir(&write_fleet(toml_fixture(stale_node_toml)).config_dir())
        .expect("stale legacy binaries.node must be ignored");
    assert_eq!(
        loaded.binaries.node.as_deref(),
        Some(format!("{bin_path}/deleted-node").as_str())
    );
    assert!(
        loaded
            .binaries
            .entries()
            .iter()
            .all(|(key, _)| *key != "node"),
        "ignored node must not appear in Binaries::entries()"
    );
}

// it: refuses a harness kind in use without its binary
#[test]
fn refuses_a_harness_kind_in_use_without_its_binary() {
    let fleet = write_fleet(FleetFixture {
        agents: files(&[("calc.md", &agent_file_default("harness:\n  kind: codex"))]),
        projects: files(&[(
            "ops.md",
            &project_file_default("goal: g\ndir: /w\nthreadHarness:\n  kind: pi"),
        )]),
        ..FleetFixture::default()
    });
    expect_refused(
        &fleet.config_dir(),
        &[
            "fleet.toml: binaries.codex: required, harness \"codex\" is used by agents/calc.md",
            "fleet.toml: binaries.pi: required, harness \"pi\" is used by projects/ops.md",
        ],
    );
}

// it: reports every error of one load together
#[test]
fn reports_every_error_of_one_load_together() {
    let fleet = write_fleet(FleetFixture {
        agents: files(&[
            (
                "a.md",
                &agent_file_default("harness:\n  kind: claude\ncolour: red"),
            ),
            ("b.md", &agent_file_default("harness:\n  kind: emacs")),
        ]),
        projects: files(&[(
            "p.md",
            &project_file_default("goal: g\ndir: rel\nthreadHarness:\n  kind: claude"),
        )]),
        ..FleetFixture::default()
    });
    let errors = errors_of(&fleet.config_dir());
    assert_eq!(errors.len(), 3);
    let joined = errors.join("\n");
    assert!(joined.contains("agents/a.md"));
    assert!(joined.contains("agents/b.md: harness.kind"));
    assert!(joined.contains("projects/p.md: dir: must be an absolute path"));
}

// it: refuses a bad file name, a differing name and a differing slug
#[test]
fn refuses_a_bad_file_name_a_differing_name_and_a_differing_slug() {
    let fleet = write_fleet(FleetFixture {
        agents: files(&[
            ("Calc.md", &agent_file_default("harness:\n  kind: claude")),
            (
                "pay.md",
                &agent_file_default("name: other\nharness:\n  kind: claude"),
            ),
        ]),
        projects: files(&[(
            "ops.md",
            &project_file_default("slug: dev\ngoal: g\ndir: /w\nthreadHarness:\n  kind: claude"),
        )]),
        ..FleetFixture::default()
    });
    expect_refused(
        &fleet.config_dir(),
        &[
            "agents/Calc.md: file name must match",
            "agents/pay.md: name: \"other\" differs from the file name",
            "projects/ops.md: slug: \"dev\" differs from the file name",
        ],
    );
}

// it: refuses an agent whose project does not exist
#[test]
fn refuses_an_agent_whose_project_does_not_exist() {
    let fleet = write_fleet(FleetFixture {
        agents: files(&[(
            "calc.md",
            &agent_file_default("harness:\n  kind: claude\nproject: ghost"),
        )]),
        ..FleetFixture::default()
    });
    expect_refused(
        &fleet.config_dir(),
        &["agents/calc.md: project: \"ghost\" names no project"],
    );
}

// it: refuses bad trigger shapes and ids, and inbound triggers
#[test]
fn refuses_bad_trigger_shapes_and_ids_and_inbound_triggers() {
    let trigger =
        |body: &str| agent_file_default(&format!("harness:\n  kind: claude\ntriggers:\n{body}"));
    let fleet = write_fleet(FleetFixture {
        agents: files(&[
            (
                "a.md",
                &trigger("  - id: t\n    kind: schedule\n    cron: \"30 8 * *\""),
            ),
            (
                "b.md",
                &trigger("  - id: t\n    kind: schedule\n    cron: \"99 * * * *\""),
            ),
            (
                "c.md",
                &trigger("  - id: t\n    kind: poll\n    source: s\n    everyMs: 0"),
            ),
            (
                "d.md",
                &trigger("  - id: t\n    kind: poll\n    source: s\n    everyMs: 1.5"),
            ),
            (
                "e.md",
                &trigger(
                    "  - id: t\n    kind: schedule\n    cron: \"* * * * *\"\n    catchUp: all",
                ),
            ),
            (
                "f.md",
                &trigger("  - id: Bad_Id\n    kind: poll\n    source: s\n    everyMs: 10"),
            ),
            (
                "g.md",
                &trigger("  - id: t\n    kind: inbound\n    channel: telegram"),
            ),
            (
                "h.md",
                &trigger("  - id: events\n    kind: schedule\n    cron: \"* * * * *\""),
            ),
        ]),
        ..FleetFixture::default()
    });
    expect_refused(
        &fleet.config_dir(),
        &[
            "agents/a.md: triggers.0.cron",
            "agents/b.md: triggers.0.cron",
            "agents/c.md: triggers.0.everyMs",
            "agents/d.md: triggers.0.everyMs",
            "agents/e.md: triggers.0.catchUp",
            "agents/f.md: triggers.0.id: must match",
            "agents/g.md: triggers.0.kind: inbound triggers come after v1",
            "agents/h.md: triggers.0.id: is reserved for event ticks",
        ],
    );
}

// it: validates cron ranges, lists and steps
#[test]
fn validates_cron_ranges_lists_and_steps() {
    assert!(is_cron("30 8 * * 1-5"));
    assert!(is_cron("*/15 0,12 1-31/2 * 7"));
    assert!(!is_cron("60 * * * *"));
    assert!(!is_cron("* 24 * * *"));
    assert!(!is_cron("* * 0 * *"));
    assert!(!is_cron("* * * 13 *"));
    assert!(!is_cron("* * * * 8"));
    assert!(!is_cron("5-1 * * * *"));
    assert!(!is_cron("*/0 * * * *"));
    assert!(!is_cron("* * * JAN *"));
}

// it: refuses relative repos, an empty goal and an unknown wake rule
#[test]
fn refuses_relative_repos_an_empty_goal_and_an_unknown_wake_rule() {
    let fleet = write_fleet(FleetFixture {
        projects: files(&[(
            "ops.md",
            &project_file_default(
                "goal: \"  \"\ndir: /w\nrepos: [repo]\nthreadHarness:\n  kind: claude\nrules:\n  ci-red: true",
            ),
        )]),
        ..FleetFixture::default()
    });
    expect_refused(
        &fleet.config_dir(),
        &[
            "projects/ops.md: goal: must not be empty",
            "projects/ops.md: repos.0: must be an absolute path",
            "projects/ops.md: rules",
        ],
    );
}

// it: takes a project's setup command, and refuses an empty one and unknown keys
#[test]
fn takes_a_projects_setup_command_and_refuses_an_empty_one_and_unknown_keys() {
    let project = |extra: &str| {
        write_fleet(FleetFixture {
            projects: files(&[(
                "ops.md",
                &project_file_default(&format!(
                    "goal: Ops\ndir: /w\nthreadHarness:\n  kind: claude\n{extra}"
                )),
            )]),
            ..FleetFixture::default()
        })
    };
    let config = loaded(load_config_dir(
        &project("setup: npm ci && npx husky").config_dir(),
    ));
    assert_eq!(
        config.projects[0].setup.as_deref(),
        Some("npm ci && npx husky")
    );
    let plain = loaded(load_config_dir(&project("").config_dir()));
    assert_eq!(plain.projects[0].setup, None);
    expect_refused(
        &project("setup: \"\"").config_dir(),
        &["projects/ops.md: setup: Too small"],
    );
    expect_refused(&project("setpu: npm ci").config_dir(), &["projects/ops.md"]);
}

#[test]
fn loads_a_project_queue_from_its_file() {
    let fixture = write_fleet(FleetFixture {
        projects: files(&[(
            "ops.md",
            &project_file_default(
                "goal: Ops\ndir: /w\nthreadHarness:\n  kind: claude\nqueue: boxes\n",
            ),
        )]),
        ..FleetFixture::default()
    });
    let config = loaded(load_config_dir(&fixture.config_dir()));
    assert_eq!(config.projects[0].queue.as_deref(), Some("boxes"));
    assert!(!config.projects[0].orders);
}

#[test]
fn a_project_takes_orders_only_when_its_file_says_so() {
    let file = |orders: &str| {
        write_fleet(FleetFixture {
            projects: files(&[(
                "ops.md",
                &project_file_default(&format!(
                    "goal: Ops\ndir: /w\nthreadHarness:\n  kind: claude\norders: {orders}\n"
                )),
            )]),
            ..FleetFixture::default()
        })
    };
    for (text, on) in [("true", true), ("false", false)] {
        let config = loaded(load_config_dir(&file(text).config_dir()));
        assert_eq!(config.projects[0].orders, on);
    }
    expect_refused(&file("1").config_dir(), &["projects/ops.md: orders"]);
}

// it: refuses the resume and rotation wakes as project rules
#[test]
fn refuses_the_resume_and_rotation_wakes_as_project_rules() {
    for rule in ["resumed", "rotated"] {
        let fleet = write_fleet(FleetFixture {
            projects: files(&[(
                "ops.md",
                &project_file_default(&format!(
                    "goal: Ops\ndir: /w\nthreadHarness:\n  kind: claude\nrules:\n  {rule}: false"
                )),
            )]),
            ..FleetFixture::default()
        });
        let errors = errors_of(&fleet.config_dir());
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains("projects/ops.md: rules"), "{errors:?}");
    }
}

// it: refuses malformed Markdown files
#[test]
fn refuses_malformed_markdown_files() {
    let fleet = write_fleet(FleetFixture {
        agents: files(&[
            ("a.md", "harness:\n  kind: claude\n"),
            ("b.md", "---\nharness:\n  kind: claude\n"),
            ("c.md", "---\nharness: [unclosed\n---\nrole\n"),
            ("d.md", "---\n- a list\n---\nrole\n"),
            ("e.md", &agent_file("harness:\n  kind: claude", "   ")),
        ]),
        projects: files(&[(
            "p.md",
            &project_file("goal: g\ndir: /w\nthreadHarness:\n  kind: claude", ""),
        )]),
        ..FleetFixture::default()
    });
    expect_refused(
        &fleet.config_dir(),
        &[
            "agents/a.md: must start with a --- line",
            "agents/b.md: frontmatter has no closing --- line",
            "agents/c.md: invalid YAML",
            "agents/d.md: frontmatter must be a YAML mapping",
            "agents/e.md: body (the agent's role) is empty",
            "projects/p.md: body (the project's instructions) is empty",
        ],
    );
}

// it: skips stray non-Markdown entries on disk and still refuses a malformed Markdown file
#[test]
fn skips_stray_non_markdown_entries_and_refuses_a_malformed_markdown_file() {
    let fleet = write_fleet(FleetFixture {
        agents: files(&[("calc.md", &calc()), ("calc.md~", "x"), ("calc.txt", "x")]),
        ..FleetFixture::default()
    });
    let config_dir = fleet.config_dir();
    fs::create_dir(config_dir.join("agents").join("nested")).unwrap();
    fs::create_dir(config_dir.join("agents").join("old.md")).unwrap();
    let config = loaded(load_config_dir(&config_dir));
    assert_eq!(config.agents.len(), 1);
    std::os::unix::fs::symlink("gone", config_dir.join("agents").join("dangling.txt")).unwrap();
    assert_eq!(loaded(load_config_dir(&config_dir)).agents.len(), 1);
    fs::write(config_dir.join("agents").join("review.MD"), "x").unwrap();
    expect_refused(&config_dir, &["agents/review.MD: only Markdown files"]);
    fs::remove_file(config_dir.join("agents").join("review.MD")).unwrap();
    fs::write(
        config_dir.join("agents").join("broken.md"),
        "no frontmatter",
    )
    .unwrap();
    expect_refused(
        &config_dir,
        &["agents/broken.md: must start with a --- line"],
    );
}

// it: refuses a staged non-Markdown file and projects/ as a file
#[test]
fn refuses_a_staged_non_markdown_file_and_projects_as_a_file() {
    let fleet = write_fleet(FleetFixture::default());
    let config_dir = fleet.config_dir();
    let mut overlay = Overlay::new();
    overlay.insert("agents/calc.txt".to_string(), Some("x".to_string()));
    let errors = load_config_in(&config_dir, &overlay, None).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.contains("agents/calc.txt: only Markdown files")),
        "{errors:?}"
    );
    fs::write(config_dir.join("projects"), "not a directory").unwrap();
    expect_refused(&config_dir, &["projects: must be a directory"]);
}

// it: reports an unreadable file by name
#[test]
fn reports_an_unreadable_file_by_name() {
    let fleet = write_fleet(FleetFixture {
        agents: files(&[("calc.md", &calc())]),
        ..FleetFixture::default()
    });
    let config_dir = fleet.config_dir();
    fs::set_permissions(
        config_dir.join("agents").join("calc.md"),
        fs::Permissions::from_mode(0o000),
    )
    .unwrap();
    expect_refused(&config_dir, &["agents/calc.md: cannot read"]);
}

fn project_with_linear(extra: &[&str], linear: &str) -> String {
    let mut lines = vec![
        "goal: A project",
        "dir: /work/p",
        "threadHarness:",
        "  kind: claude",
    ];
    lines.extend_from_slice(extra);
    lines.push(linear);
    project_file_default(&lines.join("\n"))
}

struct LinearSetup {
    base: String,
    curl: String,
    security: String,
    _bin: tempfile::TempDir,
}

/// A Claude home under `root` holding `skills`.
fn skill_home(root: &Path, skills: &[&str]) -> String {
    let home = root.join(format!("claude-{}", skills.len()));
    for skill in skills {
        fs::create_dir_all(home.join("skills").join(skill)).unwrap();
        fs::write(
            home.join("skills").join(skill).join("SKILL.md"),
            "---\nname: x\n---\n",
        )
        .unwrap();
    }
    fs::create_dir_all(&home).unwrap();
    text(&home)
}

fn linear_setup() -> LinearSetup {
    let bin = temp_dir();
    let node = text(&fake_binary(bin.path(), "node"));
    let curl = text(&fake_binary(bin.path(), "curl"));
    let security = text(&fake_binary(bin.path(), "security"));
    let gh = text(&fake_binary(bin.path(), "gh"));
    let pi = text(&fake_binary(bin.path(), "pi"));
    let codex = text(&fake_binary(bin.path(), "codex"));
    let mut skills = LINEAR_WORKER.to_vec();
    skills.push(COUNCIL);
    let claude_home = skill_home(bin.path(), &skills);
    LinearSetup {
        base: format!(
            "timezone = \"UTC\"\n[binaries]\nnode = \"{node}\"\nherdr = \"{node}\"\nclaude = \"{node}\"\ngh = \"{gh}\"\npi = \"{pi}\"\ncodex = \"{codex}\"\ncurl = \"{curl}\"\nsecurity = \"{security}\"\n[homes]\nclaude = \"{claude_home}\"\n"
        ),
        curl,
        security,
        _bin: bin,
    }
}

fn linear_fleet(toml: String, projects: &[(&str, String)]) -> FleetFixture {
    let pi_agent = agent_file_default("harness:\n  kind: pi");
    let codex_agent = agent_file_default("harness:\n  kind: codex");
    FleetFixture {
        toml: Some(toml),
        agents: files(&[
            ("calc.md", &calc()),
            ("pi-agent.md", &pi_agent),
            ("codex-agent.md", &codex_agent),
        ]),
        projects: files(
            &projects
                .iter()
                .map(|(name, content)| (*name, content.as_str()))
                .collect::<Vec<_>>(),
        ),
    }
}

const LINEAR_TABLE: &str = "[linear]\nagent = \"calc\"\nproject = \"intake\"\n";

fn intake() -> (&'static str, String) {
    (
        "intake.md",
        project_file_default(
            "goal: Coordinators\ndir: /work/intake\nthreadHarness:\n  kind: claude",
        ),
    )
}

fn linear_refused(toml: String, projects: &[(&str, String)], fragments: &[&str]) {
    expect_refused(
        &write_fleet(linear_fleet(toml, projects)).config_dir(),
        fragments,
    );
}

// it: takes [linear] and a project's linear mapping, with defaults, and a Pi triage agent
#[test]
fn takes_linear_and_a_projects_linear_mapping_with_defaults() {
    let setup = linear_setup();
    let plain = loaded(load_config_dir(
        &write_fleet(linear_fleet(setup.base.clone(), &[])).config_dir(),
    ));
    assert_eq!(plain.linear, None);
    assert_eq!(plain.binaries.curl(), setup.curl);
    assert_eq!(plain.binaries.security(), setup.security);
    let config = loaded(load_config_dir(
        &write_fleet(linear_fleet(
            format!("{}{LINEAR_TABLE}{REVIEW_ROUTE}", setup.base),
            &[
                intake(),
                (
                    "shop.md",
                    project_with_linear(&[], "linear: { team: ENG, mode: live }"),
                ),
                (
                    "docs.md",
                    project_with_linear(&[], "linear:\n  team: A1\n  mode: shadow"),
                ),
            ],
        ))
        .config_dir(),
    ));
    let linear = config.linear.expect("linear");
    assert_eq!(
        (
            linear.agent.as_str(),
            linear.project.as_str(),
            linear.keychain.as_str()
        ),
        ("calc", "intake", "fleet-linear")
    );
    let mapped = |slug: &str| {
        config
            .projects
            .iter()
            .find(|project| project.slug == slug)
            .and_then(|project| project.linear.clone())
            .expect("mapping")
    };
    assert_eq!(
        (mapped("shop").team.as_str(), mapped("shop").mode),
        ("ENG", LinearMode::Live)
    );
    assert_eq!(mapped("docs").mode, LinearMode::Shadow);
    assert_eq!(
        config
            .projects
            .iter()
            .find(|p| p.slug == "intake")
            .expect("intake")
            .linear,
        None
    );
    let custom = loaded(load_config_dir(
        &write_fleet(linear_fleet(
            format!("{}{LINEAR_TABLE}keychain = \"my.key_1\"\n", setup.base),
            &[intake()],
        ))
        .config_dir(),
    ));
    assert_eq!(custom.linear.expect("linear").keychain, "my.key_1");
    let pi = loaded(load_config_dir(
        &write_fleet(linear_fleet(
            format!("{}{}", setup.base, LINEAR_TABLE.replace("calc", "pi-agent")),
            &[intake()],
        ))
        .config_dir(),
    ));
    assert_eq!(pi.linear.expect("linear").agent, "pi-agent");
}

// it: refuses a malformed [linear], team or mode
#[test]
fn refuses_a_malformed_linear_team_or_mode() {
    let setup = linear_setup();
    let table = |body: &str| format!("{}[linear]\n{body}", setup.base);
    linear_refused(
        table("project = \"intake\"\n"),
        &[intake()],
        &["fleet.toml: linear.agent: Invalid input: expected string, received undefined"],
    );
    linear_refused(
        table("agent = \"calc\"\n"),
        &[intake()],
        &["fleet.toml: linear.project: Invalid input: expected string, received undefined"],
    );
    for keychain in ["", "a b", "a/b", &"k".repeat(65)] {
        linear_refused(
            table(&format!(
                "agent = \"calc\"\nproject = \"intake\"\nkeychain = \"{keychain}\"\n"
            )),
            &[intake()],
            &["fleet.toml: linear.keychain: must match [A-Za-z0-9._-]{1,64}"],
        );
    }
    linear_refused(
        table("agent = \"calc\"\nproject = \"intake\"\nextra = 1\n"),
        &[intake()],
        &["fleet.toml: linear: Unrecognized key: \"extra\""],
    );
    let with = format!("{}{LINEAR_TABLE}", setup.base);
    for team in ["eng", "1ENG", "TOOLONGTEAM1", "P-D"] {
        linear_refused(
            with.clone(),
            &[
                intake(),
                (
                    "shop.md",
                    project_with_linear(
                        &[],
                        &format!("linear: {{ team: \"{team}\", mode: shadow }}"),
                    ),
                ),
            ],
            &["projects/shop.md: linear.team: must match [A-Z][A-Z0-9]{0,9}"],
        );
    }
    linear_refused(
        with.clone(),
        &[
            intake(),
            (
                "shop.md",
                project_with_linear(&[], "linear: { team: ENG, mode: auto }"),
            ),
        ],
        &["projects/shop.md: linear.mode: Invalid option: expected one of \"shadow\"|\"live\""],
    );
    linear_refused(
        with.clone(),
        &[
            intake(),
            ("shop.md", project_with_linear(&[], "linear: { team: ENG }")),
        ],
        &["projects/shop.md: linear.mode: Invalid input: expected string, received undefined"],
    );
    linear_refused(
        with.clone(),
        &[
            intake(),
            (
                "shop.md",
                project_with_linear(&[], "linear: { team: ENG, mode: live, ask: false }"),
            ),
        ],
        &[
            "projects/shop.md: linear.ask: must be true: every live Linear start requires owner approval",
        ],
    );
    linear_refused(
        with,
        &[
            intake(),
            (
                "shop.md",
                project_with_linear(&[], "linear: { team: ENG, mode: live, x: 1 }"),
            ),
        ],
        &["projects/shop.md: linear: Unrecognized key: \"x\""],
    );
}

// it: refuses linear cross-checks: agent, project, duplicated team, missing table and binaries
#[test]
fn refuses_linear_cross_checks() {
    let setup = linear_setup();
    let with = format!("{}{LINEAR_TABLE}", setup.base);
    let shop = |mode: &str| {
        (
            "shop.md",
            project_with_linear(&[], &format!("linear: {{ team: ENG, mode: {mode} }}")),
        )
    };
    linear_refused(
        setup.base.clone() + "[linear]\nagent = \"ghost\"\nproject = \"intake\"\n",
        &[intake()],
        &["fleet.toml: linear.agent: \"ghost\" is not an agent"],
    );
    linear_refused(
        setup.base.clone() + "[linear]\nagent = \"codex-agent\"\nproject = \"intake\"\n",
        &[intake()],
        &["fleet.toml: linear.agent: \"codex-agent\" must use the claude or pi harness"],
    );
    linear_refused(
        setup.base.clone() + "[linear]\nagent = \"calc\"\nproject = \"ghost\"\n",
        &[intake()],
        &["fleet.toml: linear.project: \"ghost\" names no project"],
    );
    linear_refused(
        with.clone(),
        &[(
            "intake.md",
            project_file_default(
                "goal: Coordinators\ndir: /work/intake\nrepos: [/work/repo]\nthreadHarness:\n  kind: claude",
            ),
        )],
        &["fleet.toml: linear.project: \"intake\" must have no repos"],
    );
    linear_refused(
        with.clone(),
        &[(
            "intake.md",
            project_with_linear(&[], "linear: { team: INT, mode: shadow }"),
        )],
        &["fleet.toml: linear.project: \"intake\" must not have a linear mapping itself"],
    );
    linear_refused(
        with.clone(),
        &[
            intake(),
            (
                "a.md",
                project_with_linear(&[], "linear: { team: ENG, mode: shadow }"),
            ),
            (
                "b.md",
                project_with_linear(&[], "linear: { team: ENG, mode: shadow }"),
            ),
        ],
        &["projects/b.md: linear: team ENG is already mapped by projects/a.md"],
    );
    linear_refused(
        setup.base.clone(),
        &[shop("shadow")],
        &["projects/shop.md: linear: requires a [linear] table in fleet.toml"],
    );
    // Live mode needs claude, pi and gh; one error per missing binary.
    let node = setup.base.lines().nth(2).expect("node line").to_string();
    let bare = format!(
        "timezone = \"UTC\"\n[binaries]\n{node}\n{}\ncurl = \"{}\"\nsecurity = \"{}\"\n{LINEAR_TABLE}",
        setup.base.lines().nth(3).expect("herdr line"),
        setup.curl,
        setup.security,
    );
    let errors =
        errors_of(&write_fleet(linear_fleet(bare.clone(), &[intake(), shop("live")])).config_dir())
            .join("\n");
    for binary in ["claude", "pi", "gh"] {
        assert!(
            errors.contains(&format!(
                "projects/shop.md: linear: mode live requires binaries.{binary} in fleet.toml"
            )),
            "{errors}"
        );
    }
    // Shadow mode needs none of them.
    let shadow = write_fleet(linear_fleet(bare, &[intake(), shop("shadow")]));
    let errors = errors_of(&shadow.config_dir()).join("\n");
    assert!(!errors.contains("mode live"), "{errors}");
}

// it: needs executable curl and security once [linear] is set, and accepts them unset otherwise
#[test]
fn needs_executable_curl_and_security_once_linear_is_set() {
    let setup = linear_setup();
    let ghost_curl = setup.base.replace(&setup.curl, "/nonexistent/curl");
    linear_refused(
        format!("{ghost_curl}{LINEAR_TABLE}"),
        &[intake()],
        &["binaries.curl: /nonexistent/curl is not an executable file"],
    );
    let ghost_security = setup.base.replace(&setup.security, "/nonexistent/security");
    linear_refused(
        format!("{ghost_security}{LINEAR_TABLE}"),
        &[intake()],
        &["binaries.security: /nonexistent/security is not an executable file"],
    );
    linear_refused(
        setup.base.replace(&setup.curl, "relative/curl"),
        &[],
        &["fleet.toml: binaries.curl: must be an absolute path"],
    );
    // Unset, the defaults stand; a fleet without [linear] never checks them.
    let node = setup.base.lines().nth(2).expect("node line").to_string();
    let plain = format!("timezone = \"UTC\"\n[binaries]\n{node}\nherdr = \"/bin/sh\"\n");
    let config = loaded(load_config_dir(
        &write_fleet(toml_fixture(plain)).config_dir(),
    ));
    assert_eq!(config.binaries.curl(), "/usr/bin/curl");
    assert_eq!(
        config.binaries.security(),
        if cfg!(target_os = "linux") {
            "/usr/bin/secret-tool"
        } else {
            "/usr/bin/security"
        }
    );
    assert!(
        config
            .binaries
            .entries()
            .iter()
            .all(|(key, _)| *key != "curl" && *key != "security")
    );
}

// it: an agent's allow list becomes --allowedTools on Claude and --fleet-allow on Pi, and a bad entry or a Codex agent with one is refused
#[test]
fn an_allow_list_takes_each_harness_form_and_refuses_bad_entries() {
    let fleet = write_fleet(FleetFixture {
        agents: files(&[
            (
                "watcher.md",
                &agent_file_default(
                    "harness: { kind: claude, args: [\"--effort\", \"low\"] }\nallow: [\"Bash(fleet status:*)\", Read, \"Edit(//work/a b/fleet/tasks/**)\"]",
                ),
            ),
            (
                "scout.md",
                &agent_file_default(
                    "harness: { kind: pi }\nallow: [\"Bash(fleet status:*)\", mcp__linear__get_issue]",
                ),
            ),
            ("plain.md", &agent_file_default("harness: { kind: pi }")),
        ]),
        ..Default::default()
    });
    let dir = fleet.config_dir();
    let pi = fake_binary(&bin_dir(&dir), "pi");
    let toml = fs::read_to_string(dir.join("fleet.toml")).expect("toml");
    fs::write(
        dir.join("fleet.toml"),
        format!("{toml}pi = \"{}\"\n", pi.display()),
    )
    .expect("pi");
    let config = load_config_dir(&dir).unwrap_or_else(|errors| panic!("{errors:?}"));
    let args = |name: &str| {
        let agent = config
            .agents
            .iter()
            .find(|agent| agent.name == name)
            .expect("agent");
        agent.harness.args.clone().unwrap_or_default()
    };
    assert_eq!(
        args("watcher"),
        [
            "--effort",
            "low",
            "--allowedTools",
            "Bash(fleet status:*)",
            "Read",
            "Edit(//work/a b/fleet/tasks/**)"
        ]
    );
    assert_eq!(
        args("scout"),
        [
            "--fleet-allow",
            "[\"Bash(fleet status:*)\",\"mcp__linear__get_issue\"]"
        ]
    );
    assert!(args("plain").is_empty());
    for (frontmatter, error) in [
        (
            "harness: { kind: claude }\nallow: [\"Bash()\"]",
            "must be Bash(<command>), Bash(<prefix>:*), Edit(//<absolute folder>/**) or a tool name",
        ),
        (
            "harness: { kind: claude }\nallow: [\"Bash(:*)\"]",
            "must be Bash(<command>), Bash(<prefix>:*), Edit(//<absolute folder>/**) or a tool name",
        ),
        (
            "harness: { kind: claude }\nallow: [Bash]",
            "must be Bash(<command>), Bash(<prefix>:*), Edit(//<absolute folder>/**) or a tool name",
        ),
        (
            "harness: { kind: claude }\nallow: [\"Edit(/x)\"]",
            "must be Bash(<command>), Bash(<prefix>:*), Edit(//<absolute folder>/**) or a tool name",
        ),
        (
            "harness: { kind: claude }\nallow: [\"Edit(//x)\"]",
            "must be Bash(<command>), Bash(<prefix>:*), Edit(//<absolute folder>/**) or a tool name",
        ),
        (
            "harness: { kind: claude }\nallow: [\"Edit(///**)\"]",
            "must be Bash(<command>), Bash(<prefix>:*), Edit(//<absolute folder>/**) or a tool name",
        ),
        (
            "harness: { kind: claude }\nallow: [\"Edit(//a/../b/**)\"]",
            "must be Bash(<command>), Bash(<prefix>:*), Edit(//<absolute folder>/**) or a tool name",
        ),
        (
            "harness: { kind: claude }\nallow: [\"Edit(//a/./b/**)\"]",
            "must be Bash(<command>), Bash(<prefix>:*), Edit(//<absolute folder>/**) or a tool name",
        ),
        (
            "harness: { kind: claude }\nallow: [\"Edit(//a//b/**)\"]",
            "must be Bash(<command>), Bash(<prefix>:*), Edit(//<absolute folder>/**) or a tool name",
        ),
        (
            "harness: { kind: claude }\nallow: [\"Edit(//a/*/b/**)\"]",
            "must be Bash(<command>), Bash(<prefix>:*), Edit(//<absolute folder>/**) or a tool name",
        ),
        (
            "harness: { kind: claude }\nallow: [\"Edit(//a[bc]/**)\"]",
            "must be Bash(<command>), Bash(<prefix>:*), Edit(//<absolute folder>/**) or a tool name",
        ),
        (
            "harness: { kind: claude }\nallow: [\"Edit(//a?/**)\"]",
            "must be Bash(<command>), Bash(<prefix>:*), Edit(//<absolute folder>/**) or a tool name",
        ),
        (
            "harness: { kind: claude }\nallow: [\"Edit(//a{b}/**)\"]",
            "must be Bash(<command>), Bash(<prefix>:*), Edit(//<absolute folder>/**) or a tool name",
        ),
        (
            "harness: { kind: claude }\nallow: [\"Edit(//a\\\\b/**)\"]",
            "must be Bash(<command>), Bash(<prefix>:*), Edit(//<absolute folder>/**) or a tool name",
        ),
        (
            "harness: { kind: claude }\nallow: [\"Edit(./a/**)\"]",
            "must be Bash(<command>), Bash(<prefix>:*), Edit(//<absolute folder>/**) or a tool name",
        ),
        (
            "harness: { kind: claude }\nallow: [\"Write(//a/**)\"]",
            "must be Bash(<command>), Bash(<prefix>:*), Edit(//<absolute folder>/**) or a tool name",
        ),
        (
            "harness: { kind: claude }\nallow: [\"Edit(//a,b/**)\"]",
            "must be Bash(<command>), Bash(<prefix>:*), Edit(//<absolute folder>/**) or a tool name",
        ),
        (
            "harness: { kind: claude }\nallow: [\"Edit(//a(b)/**)\"]",
            "must be Bash(<command>), Bash(<prefix>:*), Edit(//<absolute folder>/**) or a tool name",
        ),
        (
            "harness: { kind: claude }\nallow: [\"Edit(//a\\u00a0b/**)\"]",
            "must be Bash(<command>), Bash(<prefix>:*), Edit(//<absolute folder>/**) or a tool name",
        ),
        (
            "harness: { kind: codex }\nallow: [Read]",
            "allow: nothing enforces it on the codex harness",
        ),
    ] {
        fs::write(
            dir.join("agents/watcher.md"),
            agent_file_default(frontmatter),
        )
        .expect("bad");
        expect_refused(&dir, &[error]);
    }
}

// it: refuses live Linear and a Slack review whose Claude home lacks a skill they run
#[test]
fn refuses_live_linear_and_slack_reviews_without_their_skills() {
    let setup = linear_setup();
    let home = temp_dir();
    let partial = skill_home(home.path(), &["plan-loop", "implement"]);
    let homes = &setup.base[setup.base.find("[homes]").unwrap()..];
    let base = setup
        .base
        .replace(homes, &format!("[homes]\nclaude = \"{partial}\"\n"));
    let live = |mode: &str| {
        (
            "shop.md",
            project_with_linear(&[], &format!("linear: {{ team: ENG, mode: {mode} }}")),
        )
    };
    let missing = |toml: String, projects: &[(&str, String)]| -> Vec<String> {
        errors_of(&write_fleet(linear_fleet(toml, projects)).config_dir())
            .into_iter()
            .filter(|error| error.contains("has no skill"))
            .collect()
    };
    let line = |key: &str, skill: &str, runner: &str| {
        format!(
            "fleet.toml: {key}: the claude harness has no skill \"{skill}\" ({partial}/skills/{skill}/SKILL.md), which {runner}"
        )
    };
    let review = "[slack]\nowner = \"U01ABC\"\nreview_project = \"intake\"\n";
    // Each missing skill is named once, by the first step that runs it.
    assert_eq!(
        missing(
            format!("{base}{LINEAR_TABLE}{review}"),
            &[intake(), live("live")]
        ),
        [
            line("linear", "plan-implement", "live Linear workers run"),
            line(
                "slack",
                "pr-council-review",
                "a Slack-requested review runs"
            ),
        ]
    );
    // A shadow mapping starts no worker; the Slack review still needs the council.
    let errors = errors_of(
        &write_fleet(linear_fleet(
            format!("{base}{LINEAR_TABLE}{review}"),
            &[intake(), live("shadow")],
        ))
        .config_dir(),
    );
    assert_eq!(
        errors,
        [line(
            "slack",
            "pr-council-review",
            "a Slack-requested review runs"
        )]
    );
    // A project with a repo is enough for a council to start.
    let repo = (
        "app.md",
        project_file_default(
            "goal: App\ndir: /work/app\nrepos: [/work/app]\nthreadHarness:\n  kind: claude",
        ),
    );
    assert_eq!(
        errors_of(
            &write_fleet(linear_fleet(
                format!("{base}[slack]\nowner = \"U01ABC\"\n"),
                std::slice::from_ref(&repo),
            ))
            .config_dir(),
        ),
        [line(
            "slack",
            "pr-council-review",
            "a Slack-requested review runs"
        )]
    );
    // With review-watch configured, foreign PRs route to the watcher and own PRs
    // are refused, so no council worker can start and pr-council-review is not required.
    loaded(load_config_dir(
        &write_fleet(linear_fleet(
            format!(
                "{base}[sources]\nreview-watch = \"/var/tmp/acmeco\"\n[slack]\nowner = \"U01ABC\"\n"
            ),
            &[repo],
        ))
        .config_dir(),
    ));
    // With no review_project and no project repo, no council can start.
    loaded(load_config_dir(
        &write_fleet(linear_fleet(
            format!("{base}[slack]\nowner = \"U01ABC\"\n"),
            &[],
        ))
        .config_dir(),
    ));
}

fn slack_loaded(table: &str) -> FleetConfig {
    let setup = linear_setup();
    loaded(load_config_dir(
        &write_fleet(linear_fleet(format!("{}{table}", setup.base), &[])).config_dir(),
    ))
}

fn slack_refused(table: &str, fragments: &[&str]) {
    let setup = linear_setup();
    linear_refused(format!("{}{table}", setup.base), &[], fragments);
}

// it: takes [slack] with the keychain defaults
#[test]
fn takes_slack_with_the_keychain_defaults() {
    assert_eq!(slack_loaded("").slack, None);
    let slack = slack_loaded("[slack]\nowner = \"U01ABC\"\n")
        .slack
        .expect("slack");
    assert_eq!(
        (
            slack.owner.as_str(),
            slack.bot_keychain.as_str(),
            slack.app_keychain.as_str()
        ),
        ("U01ABC", "fleet-slack-bot", "fleet-slack-app")
    );
    let custom = slack_loaded(
        "[slack]\nowner = \"W0123456789\"\nbot_keychain = \"my.bot\"\napp_keychain = \"my_app\"\n",
    )
    .slack
    .expect("slack");
    assert_eq!(
        (
            custom.owner.as_str(),
            custom.bot_keychain.as_str(),
            custom.app_keychain.as_str()
        ),
        ("W0123456789", "my.bot", "my_app")
    );
    assert_eq!(custom.channel, None);
    let channel = slack_loaded("[slack]\nowner = \"U01ABC\"\nchannel = \"C0TESTCHAN1\"\n")
        .slack
        .expect("slack");
    assert_eq!(channel.channel.as_deref(), Some("C0TESTCHAN1"));
}

// it: refuses a malformed [slack] owner, keychain or key
#[test]
fn refuses_a_malformed_slack_owner_keychain_or_key() {
    for owner in [
        "u01abc",
        "C01ABC",
        "U1",
        "U",
        "",
        "U01 ABC",
        &format!("U{}", "A".repeat(21)),
    ] {
        slack_refused(
            &format!("[slack]\nowner = \"{owner}\"\n"),
            &["fleet.toml: slack.owner: must match [UW][A-Z0-9]{2,20}"],
        );
    }
    slack_refused(
        "[slack]\nbot_keychain = \"fleet-slack-bot\"\n",
        &["fleet.toml: slack.owner: Invalid input: expected string, received undefined"],
    );
    slack_refused(
        "[slack]\nowner = \"U01ABC\"\nbot_keychain = \"a b\"\n",
        &["fleet.toml: slack.bot_keychain: must match [A-Za-z0-9._-]{1,64}"],
    );
    slack_refused(
        "[slack]\nowner = \"U01ABC\"\napp_keychain = \"\"\n",
        &["fleet.toml: slack.app_keychain: must match [A-Za-z0-9._-]{1,64}"],
    );
    for channel in ["c0abc", "U01ABC", "C1", "C0 ABC"] {
        slack_refused(
            &format!("[slack]\nowner = \"U01ABC\"\nchannel = \"{channel}\"\n"),
            &["fleet.toml: slack.channel: must match [CG][A-Z0-9]{2,20}"],
        );
    }
    slack_refused(
        "[slack]\nowner = \"U01ABC\"\nextra = 1\n",
        &["fleet.toml: slack: Unrecognized key: \"extra\""],
    );
}

// it: takes [slack] quiet, mute, digest, digest_at, progress, silent_after and agent
#[test]
fn takes_the_slack_quiet_mute_digest_and_watch_keys() {
    let defaults = slack_loaded("[slack]\nowner = \"U01ABC\"\n")
        .slack
        .expect("slack");
    assert_eq!(
        (
            defaults.quiet,
            defaults.mute.len(),
            defaults.digest.len(),
            defaults.digest_at,
            defaults.progress,
            defaults.silent_after,
            defaults.agent
        ),
        (None, 0, 0, vec![540], false, None, false)
    );
    let slack = slack_loaded(
        "[slack]\nowner = \"U01ABC\"\nquiet = \"22:30-07:05\"\nmute = [\"idle\", \"progress\"]\ndigest = [\"ended\", \"report\", \"pr-ready\"]\ndigest_at = \"08:15\"\nprogress = true\nsilent_after = 30\nagent = true\n",
    )
    .slack
    .expect("slack");
    assert_eq!(slack.quiet, Some((22 * 60 + 30, 7 * 60 + 5)));
    assert_eq!(slack.mute, ["idle", "progress"]);
    assert_eq!(slack.digest, ["ended", "report", "pr-ready"]);
    assert_eq!((slack.digest_at, slack.progress), (vec![8 * 60 + 15], true));
    assert_eq!(slack.silent_after, Some(30));
    assert!(slack.agent);
    let edge =
        slack_loaded("[slack]\nowner = \"U01ABC\"\nquiet = \"00:00-23:59\"\nsilent_after = 1440\n")
            .slack
            .expect("slack");
    assert_eq!(
        (edge.quiet, edge.silent_after),
        (Some((0, 23 * 60 + 59)), Some(1440))
    );
}

// it: accepts a two-slot digest schedule as well as the legacy single time
#[test]
fn takes_two_slack_digest_times() {
    let slack = slack_loaded("[slack]\nowner = \"U01ABC\"\ndigest_at = [\"17:00\", \"09:00\"]\n")
        .slack
        .expect("slack");
    assert_eq!(slack.digest_at, vec![540, 1020]);
    let single = slack_loaded("[slack]\nowner = \"U01ABC\"\ndigest_at = [\"08:15\"]\n")
        .slack
        .expect("slack");
    assert_eq!(single.digest_at, vec![495]);
}

// it: rejects empty, oversized, repeated or malformed digest schedules
#[test]
fn refuses_invalid_slack_digest_schedules() {
    for times in [
        "[]",
        "[\"09:00\", \"12:00\", \"17:00\"]",
        "[\"09:00\", \"09:00\"]",
    ] {
        slack_refused(
            &format!("[slack]\nowner = \"U01ABC\"\ndigest_at = {times}\n"),
            &["fleet.toml: slack.digest_at: must contain one or two different times"],
        );
    }
    for time in ["\"9:00\"", "\"24:00\"", "\"09:60\"", "12"] {
        slack_refused(
            &format!("[slack]\nowner = \"U01ABC\"\ndigest_at = [\"09:00\", {time}]\n"),
            &["fleet.toml: slack.digest_at.1:"],
        );
    }
}

// it: refuses each invalid neighbor of the new [slack] keys
#[test]
fn refuses_malformed_slack_quiet_mute_digest_and_watch_keys() {
    let head = "[slack]\nowner = \"U01ABC\"\n";
    for quiet in [
        "22:00-22:00",
        "24:00-07:00",
        "22:60-07:00",
        "2200-0700",
        "22:00",
        "9:00-10:00",
        "22:00-",
    ] {
        slack_refused(
            &format!("{head}quiet = \"{quiet}\"\n"),
            &["fleet.toml: slack.quiet: must be HH:MM-HH:MM with two different valid times"],
        );
    }
    slack_refused(
        &format!("{head}quiet = 5\n"),
        &["fleet.toml: slack.quiet: Invalid input: expected string, received number"],
    );
    for class in [
        "question",
        "proposal",
        "unknown",
        "blocked",
        "review-failed",
        "autofix-stopped",
    ] {
        for key in ["mute", "digest"] {
            slack_refused(
                &format!("{head}{key} = [\"{class}\"]\n"),
                &[&format!(
                    "fleet.toml: slack.{key}.0: \"{class}\" is never held: it needs the owner"
                )],
            );
        }
    }
    slack_refused(
        &format!("{head}digest = [\"progress\"]\n"),
        &["fleet.toml: slack.digest.0: \"progress\" cannot be digested: mute it instead"],
    );
    slack_refused(
        &format!("{head}mute = [\"nope\"]\n"),
        &["fleet.toml: slack.mute.0: unknown class \"nope\""],
    );
    slack_refused(
        &format!("{head}digest = \"ended\"\n"),
        &["fleet.toml: slack.digest: Invalid input: expected array, received string"],
    );
    for at in ["9:00", "24:00", "09:60", "nine"] {
        slack_refused(
            &format!("{head}digest_at = \"{at}\"\n"),
            &["fleet.toml: slack.digest_at: must be a time of day as HH:MM"],
        );
    }
    slack_refused(
        &format!("{head}progress = \"yes\"\n"),
        &["fleet.toml: slack.progress: Invalid input: expected boolean, received string"],
    );
    for minutes in ["29", "1441", "0", "-5", "60.5"] {
        slack_refused(
            &format!("{head}silent_after = {minutes}\n"),
            &["fleet.toml: slack.silent_after: must be a whole number of minutes from 30 to 1440"],
        );
    }
    slack_refused(
        &format!("{head}silent_after = \"60\"\n"),
        &["fleet.toml: slack.silent_after: Invalid input: expected number, received string"],
    );
}

// it: reads the agent slack flag, false by default, and refuses a non-boolean
#[test]
fn reads_the_agent_slack_flag() {
    let fleet = write_fleet(FleetFixture {
        agents: files(&[
            (
                "calc.md",
                &agent_file("harness:\n  kind: claude", "You compute."),
            ),
            (
                "reporter.md",
                &agent_file("harness:\n  kind: claude\nslack: true", "You report."),
            ),
        ]),
        ..FleetFixture::default()
    });
    let config = loaded(load_config_dir(&fleet.config_dir()));
    let flags: Vec<(&str, bool)> = config
        .agents
        .iter()
        .map(|agent| (agent.name.as_str(), agent.slack))
        .collect();
    assert_eq!(flags, [("calc", false), ("reporter", true)]);
    let bad = write_fleet(FleetFixture {
        agents: files(&[(
            "calc.md",
            &agent_file("harness:\n  kind: claude\nslack: 1", "You compute."),
        )]),
        ..FleetFixture::default()
    });
    expect_refused(
        &bad.config_dir(),
        &["agents/calc.md: slack: Invalid input: expected boolean, received number"],
    );
}

// it: takes [slack] review_project and investigate_project only when they name a project
#[test]
fn takes_slack_review_and_investigate_projects() {
    let defaults = slack_loaded("[slack]\nowner = \"U01ABC\"\n")
        .slack
        .expect("slack");
    assert_eq!(
        (defaults.review_project, defaults.investigate_project),
        (None, None)
    );
    let setup = linear_setup();
    let slack = loaded(load_config_dir(
        &write_fleet(linear_fleet(
            format!(
                "{}[slack]\nowner = \"U01ABC\"\nreview_project = \"intake\"\ninvestigate_project = \"intake\"\n",
                setup.base
            ),
            &[intake()],
        ))
        .config_dir(),
    ))
    .slack
    .expect("slack");
    assert_eq!(slack.review_project.as_deref(), Some("intake"));
    assert_eq!(slack.investigate_project.as_deref(), Some("intake"));
    slack_refused(
        "[slack]\nowner = \"U01ABC\"\nreview_project = \"ghost\"\ninvestigate_project = \"nope\"\n",
        &[
            "fleet.toml: slack.review_project: \"ghost\" names no project",
            "fleet.toml: slack.investigate_project: \"nope\" names no project",
        ],
    );
    slack_refused(
        "[slack]\nowner = \"U01ABC\"\nreview_project = 3\n",
        &["fleet.toml: slack.review_project"],
    );
}

#[test]
fn superagent_cross_checks_and_rule_validation_run_through_the_real_config_loader() {
    let repo = temp_dir();
    let unbound = temp_dir();
    let fleet = write_fleet(FleetFixture {
        agents: files(&[(
            "chief-of-staff.md",
            &agent_file_default("harness: { kind: claude }"),
        )]),
        projects: files(&[(
            "p1.md",
            &project_file_default(&format!(
                "goal: Fixture\ndir: {}\nrepos: [{}]\nthreadHarness: {{ kind: claude }}",
                repo.path().display(),
                repo.path().display()
            )),
        )]),
        ..Default::default()
    });
    let dir = fleet.config_dir();
    let base = fs::read_to_string(dir.join("fleet.toml")).expect("base");
    let gh = fake_binary(&bin_dir(&dir), "gh");
    let gh_line = format!("gh = \"{}\"\n", gh.display());
    let valid = format!(
        "{base}{gh_line}[superagent]\nrouter = true\n[superagent.sources.github]\nmode = \"auto\"\nadmission = \"candidate\"\nallow = [\"o/r\"]\n[superagent.ahead]\nenabled = true\npublish = false\n[[superagent.ahead.rules]]\nrepo = \"o/r\"\npath = \"{}\"\nmode = \"observe\"\nci = true\ncommand = [\"/bin/sh\", \"test.sh\"]\nfailure_contains = \"expected 2\"\nfiles = [\"value.txt\"]\nread_paths = []\n",
        repo.path().display()
    );
    let invalids = [
        (
            valid.replace("sources.github", "sources.jira"),
            "unknown proactive source jira",
        ),
        (
            valid.replace(&gh_line, ""),
            "binaries.gh: required by ahead",
        ),
        (
            valid.replace(
                &format!("path = \"{}\"", repo.path().display()),
                &format!("path = \"{}\"", unbound.path().display()),
            ),
            "existing configured project repo",
        ),
        (
            valid.replace(
                "enabled = true\npublish = false",
                "enabled = false\npublish = true",
            ),
            "publish requires enabled=true",
        ),
        (
            valid.replace("\"/bin/sh\"", "\"sh\""),
            "invalid repo/path/source/command",
        ),
        (
            valid.replace(
                "files = [\"value.txt\"]",
                "files = [\"value.txt\", \"value.txt\"]",
            ),
            "invalid repo/path/source/command",
        ),
        (
            valid.replace("files = [\"value.txt\"]", "files = [\".gitignore\"]"),
            "invalid repo/path/source/command",
        ),
        (
            valid.replace("read_paths = []", "read_paths = [\"/\"]"),
            "invalid repo/path/source/command",
        ),
        (
            valid.replace("ci = true", "ci = false\nissue_label = \"\""),
            "invalid repo/path/source/command",
        ),
    ];
    for (text, error) in invalids {
        fs::write(dir.join("fleet.toml"), &valid).expect("valid config");
        assert!(load_config_dir(&dir).is_ok(), "paired valid control");
        fs::write(dir.join("fleet.toml"), text).expect("invalid config");
        expect_refused(&dir, &[error]);
    }
    fs::write(dir.join("fleet.toml"), &valid).expect("valid");
    let chief = dir.join("agents/chief-of-staff.md");
    let original = fs::read_to_string(&chief).expect("chief");
    fs::write(&chief, original.replace("kind: claude", "kind: codex")).expect("unsupported chief");
    expect_refused(&dir, &["require a Claude chief-of-staff"]);
    fs::write(&chief, original.replace("kind: claude", "kind: pi")).expect("pi chief");
    let pi = fake_binary(&bin_dir(&dir), "pi");
    let with_pi = valid.replace(&gh_line, &format!("{gh_line}pi = \"{}\"\n", pi.display()));
    fs::write(dir.join("fleet.toml"), &with_pi).expect("pi binary");
    expect_refused(&dir, &["or a Pi one with an allow list"]);
    let allowed = original.replace("kind: claude", "kind: pi").replacen(
        "\n---",
        "\nallow: [\"Bash(fleet status:*)\"]\n---",
        1,
    );
    fs::write(&chief, &allowed).expect("pi chief with allow");
    assert!(
        load_config_dir(&dir).is_ok(),
        "a pi chief with an allow list is guarded"
    );
    fs::write(dir.join("fleet.toml"), &valid).expect("valid");
    fs::write(&chief, &original).expect("restore chief");
    assert!(load_config_dir(&dir).is_ok());
    fs::remove_file(&chief).expect("missing chief");
    expect_refused(&dir, &["require a Claude chief-of-staff"]);
    fs::write(&chief, original).expect("restore chief");
    assert!(load_config_dir(&dir).is_ok());
}

fn with_automations(entries: &[(&str, &str)]) -> Fleet {
    let fleet = write_fleet(FleetFixture::default());
    let dir = fleet.config_dir().join("automations");
    fs::create_dir(&dir).expect("create automations");
    for (file, text) in entries {
        fs::write(dir.join(file), text).expect("write automation");
    }
    fleet
}

#[test]
fn loads_an_automation_with_its_defaults() {
    let fleet = with_automations(&[
        (
            "pr-feedback.md",
            "---\non: feedback\ndo: start\nrepos: [AcmeCompany/Api-Node-SDK]\n---\nFix review feedback.\n",
        ),
        (
            "relaunch.md",
            "---\non: thread\ndo: retry\nmode: live\nlimits: { perDay: 3, perSubject: 1 }\n---\nRelaunch failed threads.\n",
        ),
        (
            "pr-conflict.md",
            "---\non: conflict\ndo: start\nrepos: [AcmeCompany/Api-Node-Sdk]\nmode: live\n---\nFix merge conflicts.\n",
        ),
    ]);
    let config = loaded(load_config_dir(&fleet.config_dir()));
    assert_eq!(
        config.automations,
        vec![
            AutomationSpec {
                name: "pr-conflict".into(),
                on: AutomationOn::Conflict,
                mode: AutomationMode::Live,
                repos: strings(&["acmecompany/api-node-sdk"]),
                per_day: 10,
                per_subject: 2,
                description: "Fix merge conflicts.".into(),
            },
            AutomationSpec {
                name: "pr-feedback".into(),
                on: AutomationOn::Feedback,
                mode: AutomationMode::Shadow,
                repos: strings(&["acmecompany/api-node-sdk"]),
                per_day: 10,
                per_subject: 2,
                description: "Fix review feedback.".into(),
            },
            AutomationSpec {
                name: "relaunch".into(),
                on: AutomationOn::Thread,
                mode: AutomationMode::Live,
                repos: Vec::new(),
                per_day: 3,
                per_subject: 1,
                description: "Relaunch failed threads.".into(),
            },
        ]
    );
}

#[test]
fn refuses_an_invalid_automation() {
    for (text, fragment) in [
        (
            "on: ended\ndo: start",
            "automations/a.md: on: Invalid option: expected one of \"feedback\"|\"red\"|\"conflict\"|\"thread\"|\"ticket\"",
        ),
        (
            "on: red\ndo: retry",
            "automations/a.md: do: \"retry\" does not apply to red events; use \"start\"",
        ),
        (
            "on: conflict\ndo: retry",
            "automations/a.md: do: \"retry\" does not apply to conflict events; use \"start\"",
        ),
        (
            "on: ticket\ndo: start",
            "automations/a.md: do: \"start\" does not apply to ticket events; use \"retry\"",
        ),
        ("on: red\ndo: ready", "automations/a.md: do: Invalid option"),
        ("do: start", "automations/a.md: on:"),
        (
            "on: red\ndo: start\nmode: auto",
            "automations/a.md: mode: Invalid option: expected one of \"off\"|\"shadow\"|\"live\"",
        ),
        (
            "on: thread\ndo: retry\nrepos: [a/b]",
            "automations/a.md: repos: thread events have no repo",
        ),
        (
            "on: red\ndo: start\nrepos: [nope]",
            "automations/a.md: repos.0: must be owner/name",
        ),
        (
            "on: red\ndo: start\nlimits: { perDay: 0 }",
            "automations/a.md: limits.perDay: must be an integer from 1 to 100",
        ),
        (
            "on: red\ndo: start\nlimits: { perSubject: 101 }",
            "automations/a.md: limits.perSubject: must be an integer from 1 to 100",
        ),
        (
            "on: red\ndo: start\nlimits: { perWeek: 1 }",
            "automations/a.md: limits: Unrecognized key: \"perWeek\"",
        ),
        (
            "on: red\ndo: start\nwhen: always",
            "automations/a.md: Unrecognized key: \"when\"",
        ),
    ] {
        let fleet = with_automations(&[("a.md", &format!("---\n{text}\n---\nWhy.\n"))]);
        expect_refused(&fleet.config_dir(), &[fragment]);
    }
    let fleet = with_automations(&[("a.md", "---\non: red\ndo: start\n---\n")]);
    expect_refused(
        &fleet.config_dir(),
        &["automations/a.md: body (what the automation is for) is empty"],
    );
    let fleet = with_automations(&[("Bad.md", "---\non: red\ndo: start\n---\nWhy.\n")]);
    expect_refused(
        &fleet.config_dir(),
        &["automations/Bad.md: file name must match [a-z][a-z0-9-]*.md"],
    );
}

/// A default fleet with `tail` appended to its `fleet.toml`.
fn with_profiles(fixture: FleetFixture, tail: &str) -> Fleet {
    let fleet = write_fleet(fixture);
    let path = fleet.config_dir().join("fleet.toml");
    let toml = fs::read_to_string(&path).expect("read fleet.toml");
    fs::write(&path, format!("{toml}{tail}")).expect("write fleet.toml");
    fleet
}

const PROFILES: &str = "[profiles.claude-deep]\nkind = \"claude\"\nmodel = \"claude-opus-5-5\"\neffort = \"high\"\nargs = [\"--verbose\"]\n[profiles.claude-plain]\nkind = \"claude\"\n";

// it: takes [profiles.<name>] with the effort folded into the kind's own flag, and resolves a project's and an agent's profile name
#[test]
fn takes_named_profiles_and_resolves_them_by_name() {
    let fleet = with_profiles(
        FleetFixture {
            agents: files(&[(
                "calc.md",
                &agent_file("harness: claude-deep", "You compute."),
            )]),
            projects: files(&[(
                "ops.md",
                &project_file_default("goal: g\ndir: /w\nthreadHarness: claude-plain"),
            )]),
            ..FleetFixture::default()
        },
        PROFILES,
    );
    let config = loaded(load_config_dir(&fleet.config_dir()));
    let deep = HarnessProfile {
        kind: HarnessKind::Claude,
        model: Some("claude-opus-5-5".to_string()),
        args: Some(strings(&["--verbose", "--effort", "high"])),
        context_limit: None,
    };
    assert_eq!(config.profiles.get("claude-deep"), Some(&deep));
    assert_eq!(config.profiles.get("claude-plain"), Some(&claude()));
    assert_eq!(config.agents[0].harness, deep);
    assert_eq!(
        config.agents[0].harness_profile.as_deref(),
        Some("claude-deep")
    );
    assert_eq!(config.projects[0].thread_harness, claude());
}

// it: refuses a bad profile name, a pi model without its provider, a bad effort, an unknown key, an unknown profile name and a profile kind without its binary
#[test]
fn refuses_bad_profiles_and_unknown_profile_names() {
    let fleet = with_profiles(
        FleetFixture {
            agents: files(&[("calc.md", &agent_file("harness: nope", "You compute."))]),
            projects: files(&[(
                "ops.md",
                &project_file_default("goal: g\ndir: /w\nthreadHarness: gone"),
            )]),
            ..FleetFixture::default()
        },
        "[profiles.Bad]\nkind = \"claude\"\n[profiles.pi-bare]\nkind = \"pi\"\nmodel = \"glm-5.3\"\n[profiles.loud]\nkind = \"claude\"\neffort = \"VERY\"\n[profiles.extra]\nkind = \"claude\"\ncolor = \"red\"\n[profiles.codex-fast]\nkind = \"codex\"\n",
    );
    expect_refused(
        &fleet.config_dir(),
        &[
            "fleet.toml: profiles.Bad: profile name must match [a-z][a-z0-9-]*",
            "fleet.toml: profiles.pi-bare.model: a pi model must name its provider: <provider>/glm-5.3",
            "fleet.toml: profiles.loud.effort: must match ^[a-z]{1,16}$",
            "fleet.toml: profiles.extra: Unrecognized key: \"color\"",
            "agents/calc.md: harness: profile \"nope\" is not in fleet.toml [profiles]",
            "projects/ops.md: threadHarness: profile \"gone\" is not in fleet.toml [profiles]",
        ],
    );
    let binaryless = with_profiles(
        FleetFixture::default(),
        "[profiles.codex-fast]\nkind = \"codex\"\n",
    );
    expect_refused(
        &binaryless.config_dir(),
        &[
            "fleet.toml: binaries.codex: required, harness \"codex\" is used by fleet.toml profiles.codex-fast",
        ],
    );
}

#[test]
fn accepts_named_pane_profiles_and_refuses_invalid_ones() {
    let fixture = |frontmatter: &str| {
        with_profiles(
            FleetFixture {
                agents: files(&[("calc.md", &agent_file(frontmatter, "You compute."))]),
                ..FleetFixture::default()
            },
            if frontmatter.contains("paneProfile: other") {
                "[profiles.other]\nkind = \"codex\"\n"
            } else {
                "[profiles.local]\nkind = \"claude\"\ncontextLimit = 40000\n"
            },
        )
    };
    let fleet = fixture("harness: { kind: claude }\npaneProfile: local");
    let config = loaded(load_config_dir(&fleet.config_dir()));
    assert_eq!(config.agents[0].pane_profile.as_deref(), Some("local"));
    assert_eq!(config.agents[0].harness.context_limit, None);

    for (frontmatter, error) in [
        (
            "paneProfile: missing",
            "paneProfile: profile \"missing\" is not in fleet.toml [profiles]",
        ),
        (
            "paneProfile: Other",
            "paneProfile: must match [a-z][a-z0-9-]*",
        ),
        (
            "paneProfile: other\nallow: [Read]",
            "paneProfile: nothing enforces allow on the codex harness",
        ),
    ] {
        let fleet = fixture(&format!("harness: {{ kind: claude }}\n{frontmatter}"));
        expect_refused(&fleet.config_dir(), &[error]);
    }
}

// it: takes a project's followUpProfile when [profiles] names it, and refuses an unknown or malformed one
#[test]
fn takes_a_follow_up_profile_and_refuses_an_unknown_one() {
    let fleet = with_profiles(
        FleetFixture {
            projects: files(&[(
                "ops.md",
                &project_file_default(
                    "goal: g\ndir: /w\nthreadHarness: claude-plain\nfollowUpProfile: claude-deep",
                ),
            )]),
            ..FleetFixture::default()
        },
        PROFILES,
    );
    let config = loaded(load_config_dir(&fleet.config_dir()));
    assert_eq!(
        config.projects[0].follow_up_profile.as_deref(),
        Some("claude-deep")
    );
    let plain = with_profiles(
        FleetFixture {
            projects: files(&[(
                "ops.md",
                &project_file_default("goal: g\ndir: /w\nthreadHarness: claude-plain"),
            )]),
            ..FleetFixture::default()
        },
        PROFILES,
    );
    let config = loaded(load_config_dir(&plain.config_dir()));
    assert_eq!(config.projects[0].follow_up_profile, None);
    let unknown = with_profiles(
        FleetFixture {
            projects: files(&[
                (
                    "ops.md",
                    &project_file_default(
                        "goal: g\ndir: /w\nthreadHarness: claude-plain\nfollowUpProfile: gone",
                    ),
                ),
                (
                    "web.md",
                    &project_file_default(
                        "goal: g\ndir: /x\nthreadHarness: claude-plain\nfollowUpProfile: Bad",
                    ),
                ),
            ]),
            ..FleetFixture::default()
        },
        PROFILES,
    );
    expect_refused(
        &unknown.config_dir(),
        &[
            "projects/ops.md: followUpProfile: profile \"gone\" is not in fleet.toml [profiles]",
            "projects/web.md: followUpProfile: must match [a-z][a-z0-9-]*",
        ],
    );
}

#[test]
fn takes_a_project_relay_and_refuses_a_bad_one() {
    let project = |relay: &str| {
        project_file_default(&format!(
            "goal: g\ndir: /w\nthreadHarness: claude-plain\nrelay: {relay}"
        ))
    };
    let fleet = with_profiles(
        FleetFixture {
            projects: files(&[
                (
                    "ops.md",
                    &project(
                        "{ planProfile: claude-deep, implementProfile: claude-plain, go: auto }",
                    ),
                ),
                (
                    "web.md",
                    &project("{ planProfile: claude-deep, implementProfile: claude-plain }"),
                ),
            ]),
            ..FleetFixture::default()
        },
        PROFILES,
    );
    let config = loaded(load_config_dir(&fleet.config_dir()));
    let relay = |slug: &str| {
        config
            .projects
            .iter()
            .find(|project| project.slug == slug)
            .and_then(|project| project.relay.clone())
    };
    assert_eq!(
        relay("ops"),
        Some(ProjectRelay {
            plan_profile: "claude-deep".into(),
            implement_profile: "claude-plain".into(),
            go: RelayGo::Auto,
        })
    );
    assert_eq!(relay("web").map(|relay| relay.go), Some(RelayGo::Owner));
    let bad = |file: &str, relay: &str| (file.to_string(), project(relay));
    let cases = [
        bad(
            "a.md",
            "{ planProfile: gone, implementProfile: claude-plain }",
        ),
        bad(
            "b.md",
            "{ planProfile: claude-deep, implementProfile: gone }",
        ),
        bad(
            "c.md",
            "{ planProfile: claude-deep, implementProfile: claude-deep }",
        ),
        bad("d.md", "{ planProfile: claude-deep }"),
        bad(
            "e.md",
            "{ planProfile: claude-deep, implementProfile: claude-plain, go: maybe }",
        ),
        bad(
            "f.md",
            "{ planProfile: claude-deep, implementProfile: claude-plain, model: x }",
        ),
    ];
    let unknown = with_profiles(
        FleetFixture {
            projects: files(
                &cases
                    .iter()
                    .map(|(file, text)| (file.as_str(), text.as_str()))
                    .collect::<Vec<_>>(),
            ),
            ..FleetFixture::default()
        },
        PROFILES,
    );
    expect_refused(
        &unknown.config_dir(),
        &[
            "projects/a.md: relay.planProfile: profile \"gone\" is not in fleet.toml [profiles]",
            "projects/b.md: relay.implementProfile: profile \"gone\" is not in fleet.toml [profiles]",
            "projects/c.md: relay: implementProfile must differ from planProfile",
            "projects/d.md: relay.implementProfile: Invalid input: expected string, received undefined",
            "projects/e.md: relay.go: Invalid option: expected one of \"auto\"|\"owner\"",
            "projects/f.md: relay: Unrecognized key: \"model\"",
        ],
    );
}

#[test]
fn takes_a_profiles_fallback_list_and_refuses_a_bad_one() {
    let fleet = with_profiles(
        FleetFixture::default(),
        &format!(
            "{PROFILES}[profiles.sonnet]\nkind = \"claude\"\nmodel = \"claude-sonnet-5-5\"\nfallback = [\"claude-plain\"]\n[profiles.main]\nkind = \"claude\"\nfallback = [\"sonnet\", \"claude-deep\"]\n"
        ),
    );
    let config = loaded(load_config_dir(&fleet.config_dir()));
    assert_eq!(
        config.fallbacks.get("main"),
        Some(&strings(&["sonnet", "claude-deep"]))
    );
    assert_eq!(
        config.fallbacks.get("sonnet"),
        Some(&strings(&["claude-plain"]))
    );
    assert_eq!(config.fallbacks.get("claude-deep"), None);
    assert_eq!(config.profiles.get("main"), Some(&claude()));
    let bad = with_profiles(
        FleetFixture::default(),
        "[profiles.main]\nkind = \"claude\"\nfallback = [\"main\", \"gone\", \"other\", \"other\"]\n[profiles.other]\nkind = \"claude\"\n[profiles.typed]\nkind = \"claude\"\nfallback = \"other\"\n",
    );
    expect_refused(
        &bad.config_dir(),
        &[
            "fleet.toml: profiles.main.fallback.0: main is the profile itself",
            "fleet.toml: profiles.main.fallback.1: gone is not in [profiles]",
            "fleet.toml: profiles.main.fallback.3: other is listed twice",
            "fleet.toml: profiles.typed.fallback: Invalid input: expected array, received string",
        ],
    );
}

#[test]
fn takes_relay_adversaries_and_refuses_a_bad_one() {
    let fleet = with_profiles(
        FleetFixture::default(),
        &format!("{PROFILES}[relay]\nadversaries = [\"claude-plain\", \"claude-deep\"]\n"),
    );
    let config = loaded(load_config_dir(&fleet.config_dir()));
    assert_eq!(
        config.relay.adversaries,
        strings(&["claude-plain", "claude-deep"])
    );
    let none = with_profiles(FleetFixture::default(), PROFILES);
    assert!(
        loaded(load_config_dir(&none.config_dir()))
            .relay
            .adversaries
            .is_empty()
    );
    let bad = with_profiles(
        FleetFixture::default(),
        &format!(
            "{PROFILES}[relay]\nadversaries = [\"gone\", \"claude-plain\", \"claude-plain\"]\nother = 1\n"
        ),
    );
    expect_refused(
        &bad.config_dir(),
        &[
            "fleet.toml: relay.adversaries.0: gone is not in [profiles]",
            "fleet.toml: relay.adversaries.2: claude-plain is listed twice",
            "fleet.toml: relay: Unrecognized key: \"other\"",
        ],
    );
}

#[test]
fn takes_github_orgs_and_refuses_a_bad_one() {
    let fleet = with_profiles(
        FleetFixture::default(),
        &format!("{PROFILES}[github]\norgs = [\"AcmeCompany\", \"acme-2\"]\n"),
    );
    let config = loaded(load_config_dir(&fleet.config_dir()));
    assert_eq!(config.github.orgs, strings(&["AcmeCompany", "acme-2"]));
    let none = with_profiles(FleetFixture::default(), PROFILES);
    assert!(
        loaded(load_config_dir(&none.config_dir()))
            .github
            .orgs
            .is_empty()
    );
    let bad = with_profiles(
        FleetFixture::default(),
        &format!(
            "{PROFILES}[github]\norgs = [\"AcmeCompany\", \"acmecompany\", \"-x\", \"a/b\", \"\"]\nother = 1\n"
        ),
    );
    expect_refused(
        &bad.config_dir(),
        &[
            "fleet.toml: github.orgs.2: must be a GitHub owner name",
            "fleet.toml: github.orgs.3: must be a GitHub owner name",
            "fleet.toml: github.orgs.4: must be a GitHub owner name",
            "fleet.toml: github: Unrecognized key: \"other\"",
        ],
    );
    let twice = with_profiles(
        FleetFixture::default(),
        &format!("{PROFILES}[github]\norgs = [\"AcmeCompany\", \"acmecompany\"]\n"),
    );
    expect_refused(
        &twice.config_dir(),
        &["fleet.toml: github.orgs.1: acmecompany is listed twice"],
    );
}

// it: reads a specialist's repos and routing line, and refuses a bad one, the chief as one, one without an allow list and a repo owned twice
#[test]
fn reads_a_specialist_and_refuses_a_bad_one() {
    let specialist = |extra: &str| {
        agent_file_default(&format!(
            "harness: {{ kind: claude }}\nallow: [\"Bash(fleet status:*)\"]\n{extra}"
        ))
    };
    let fleet = write_fleet(FleetFixture {
        agents: files(&[
            (
                "acmeco-backend.md",
                &specialist(
                    "specialist:\n  repos: [Acme/Gateway, acme/server]\n  routing: Backend and gateway work on the Acmeco server",
                ),
            ),
            (
                "generalist.md",
                &specialist(
                    "specialist: { routing: Anything no other specialist owns, exchange: true }",
                ),
            ),
            ("plain.md", &agent_file_default("harness: { kind: claude }")),
        ]),
        ..Default::default()
    });
    let dir = fleet.config_dir();
    let config = load_config_dir(&dir).unwrap_or_else(|errors| panic!("{errors:?}"));
    let of = |name: &str| {
        config
            .agents
            .iter()
            .find(|agent| agent.name == name)
            .expect("agent")
            .specialist
            .clone()
    };
    assert_eq!(
        of("acmeco-backend"),
        Some(fleet::config::schema::Specialist {
            repos: vec!["acme/gateway".into(), "acme/server".into()],
            routing: "Backend and gateway work on the Acmeco server".into(),
            exchange: false,
        })
    );
    assert_eq!(
        of("generalist").map(|specialist| (specialist.repos, specialist.exchange)),
        Some((Vec::new(), true))
    );
    assert_eq!(of("plain"), None);
    let long = "x".repeat(201);
    for (extra, error) in [
        ("specialist: { repos: [acme/server] }", "routing"),
        ("specialist: { routing: \"\" }", "Too small"),
        (
            &format!("specialist: {{ routing: {long} }}") as &str,
            "must be one line of at most 200 characters",
        ),
        (
            "specialist: { routing: \"two\\nlines\" }",
            "must be one line of at most 200 characters",
        ),
        (
            "specialist: { repos: [server], routing: r }",
            "must be owner/name",
        ),
        ("specialist: { routing: r, owns: [x] }", "owns"),
        ("specialist: { routing: r, exchange: 1 }", "boolean"),
        (
            "specialist: { repos: [acme/server], routing: r }",
            "agents/generalist.md: specialist.repos: \"acme/server\" is already owned by agents/acmeco-backend.md",
        ),
    ] {
        fs::write(dir.join("agents/generalist.md"), specialist(extra)).expect("bad");
        expect_refused(&dir, &[error]);
    }
    fs::write(
        dir.join("agents/generalist.md"),
        specialist("specialist: { routing: r }"),
    )
    .expect("good");
    fs::write(
        dir.join("agents/plain.md"),
        agent_file_default("harness: { kind: claude }\nspecialist: { routing: r }"),
    )
    .expect("no allow");
    expect_refused(
        &dir,
        &["agents/plain.md: allow: a specialist acts with owner rights and needs an allow list"],
    );
    fs::remove_file(dir.join("agents/plain.md")).expect("rm");
    let long = format!("a{}", "b".repeat(32));
    fs::write(
        dir.join(format!("agents/{long}.md")),
        specialist("specialist: { routing: r }"),
    )
    .expect("long name");
    expect_refused(
        &dir,
        &[&format!(
            "agents/{long}.md: a specialist's name names its exchange pane, so it has at most 32 characters"
        )],
    );
    fs::remove_file(dir.join(format!("agents/{long}.md"))).expect("rm");
    fs::write(
        dir.join("agents/chief-of-staff.md"),
        specialist("specialist: { routing: r }"),
    )
    .expect("chief");
    expect_refused(
        &dir,
        &[
            "agents/chief-of-staff.md: specialist: the interlocutor speaks for the owner and cannot be a specialist",
        ],
    );
}

const REVIEW_ROUTE: &str = "[slack]\nowner = \"U01ABC\"\n";

// it: allows live Linear without [slack] or pr-review-watch
#[test]
fn allows_live_linear_without_slack_or_pr_review_watch() {
    let setup = linear_setup();
    let live = (
        "shop.md",
        project_with_linear(&[], "linear: { team: ENG, mode: live }"),
    );
    let shadow = (
        "shop.md",
        project_with_linear(&[], "linear: { team: ENG, mode: shadow }"),
    );
    let base = format!("{}{LINEAR_TABLE}", setup.base);
    loaded(load_config_dir(
        &write_fleet(linear_fleet(base.clone(), &[intake(), live.clone()])).config_dir(),
    ));
    loaded(load_config_dir(
        &write_fleet(linear_fleet(
            format!("{base}{REVIEW_ROUTE}"),
            &[intake(), live],
        ))
        .config_dir(),
    ));
    loaded(load_config_dir(
        &write_fleet(linear_fleet(base, &[intake(), shadow])).config_dir(),
    ));
}

#[test]
fn tech_pr_reaction_channel_is_optional_and_validated_separately() {
    assert!(
        slack_loaded("[slack]\nowner=\"U01ABC\"\n")
            .slack
            .unwrap()
            .tech_pr_channel
            .is_none()
    );
    let config = slack_loaded(
        "[slack]\nowner=\"U01ABC\"\nchannel=\"CNOTIFY\"\ntech_pr_channel=\"GTECHPR\"\n",
    )
    .slack
    .unwrap();
    assert_eq!(config.channel.as_deref(), Some("CNOTIFY"));
    assert_eq!(config.tech_pr_channel.as_deref(), Some("GTECHPR"));
    assert!(config.review_request_channel.is_none());
    assert!(!config.review_followup);
    let mut opted = config.clone();
    opted.review_followup = true;
    assert!(opted != config);
    // Config refresh compares the full candidate before requesting a restart.
    let mut next = config.clone();
    next.review_request_channel = Some("GTECHPR".into());
    assert!(next != config);
    let configured = slack_loaded(
        "[slack]\nowner=\"U01ABC\"\ntech_pr_channel=\"GTECHPR\"\nreview_request_channel=\"GTECHPR\"\nreview_followup=true\n",
    ).slack.unwrap();
    assert!(configured.review_followup);
    assert_eq!(
        configured.review_request_channel.as_deref(),
        Some("GTECHPR")
    );
    slack_refused(
        "[slack]\nowner=\"U01ABC\"\nreview_request_channel=\"U01ABC\"\n",
        &["review_request_channel"],
    );
    for value in ["U01ABC", "invalid", ""] {
        slack_refused(
            &format!("[slack]\nowner=\"U01ABC\"\ntech_pr_channel=\"{value}\"\n"),
            &["tech_pr_channel"],
        );
    }
}

// it: takes [slack.users] logins lowercased and fixed_notice, on by default, in English by default
#[test]
fn takes_the_slack_users_and_the_fixed_notice_switch() {
    let config = slack_loaded("[slack]\nowner=\"U01ABC\"\n").slack.unwrap();
    assert!(config.fixed_notice);
    assert_eq!(config.fixed_notice_text, "Fixed :white_check_mark:");
    assert!(config.users.is_empty());
    let config = slack_loaded(
        "[slack]\nowner=\"U01ABC\"\nfixed_notice=false\n[slack.users]\nAlice-B=\"U0ALICE\"\n",
    )
    .slack
    .unwrap();
    assert!(!config.fixed_notice);
    assert_eq!(
        config.users.get("alice-b").map(String::as_str),
        Some("U0ALICE")
    );
    for users in ["\"a_b\"=\"U0ALICE\"", "alice=\"C0CHAN\""] {
        slack_refused(
            &format!("[slack]\nowner=\"U01ABC\"\n[slack.users]\n{users}\n"),
            &["users"],
        );
    }
}

const RECAP_HEAD: &str =
    "[slack]\nowner = \"U01ABC\"\ntech_pr_channel = \"CTECHPR\"\nchannel = \"CFLEET\"\n";

// it: takes [slack] recap_at sorted, and is off without it
#[test]
fn takes_the_slack_recap_times() {
    let off = slack_loaded(RECAP_HEAD).slack.expect("slack");
    assert!(off.recap_at.is_empty());
    let slack = slack_loaded(&format!(
        "{RECAP_HEAD}recap_at = [\"17:00\", \"09:00\", \"14:00\", \"20:59\"]\n"
    ))
    .slack
    .expect("slack");
    assert_eq!(slack.recap_at, vec![540, 840, 1020, 1259]);
    let edge = slack_loaded(&format!("{RECAP_HEAD}recap_at = [\"03:00\", \"04:00\"]\n"))
        .slack
        .expect("slack");
    assert_eq!(edge.recap_at, vec![180, 240]);
}

// it: refuses each invalid neighbor of recap_at, naming the keys
#[test]
fn refuses_invalid_slack_recap_times() {
    let refused = |extra: &str, fragment: &str| {
        slack_refused(&format!("{RECAP_HEAD}{extra}\n"), &[fragment]);
    };
    refused(
        "recap_at = []",
        "slack.recap_at: must contain one to four times",
    );
    refused(
        "recap_at = [\"09:00\", \"10:00\", \"11:00\", \"12:00\", \"13:00\"]",
        "slack.recap_at: must contain one to four times",
    );
    refused("recap_at = [\"9:00\"]", "slack.recap_at.0:");
    refused("recap_at = [\"09:60\"]", "slack.recap_at.0:");
    refused("recap_at = \"09:00\"", "slack.recap_at:");
    for time in ["02:59", "21:00"] {
        refused(
            &format!("recap_at = [\"{time}\"]"),
            "slack.recap_at: times must be between 03:00 and 20:59",
        );
    }
    for times in [
        "[\"09:00\", \"09:59\"]",
        "[\"09:00\", \"09:00\"]",
        "[\"14:00\", \"13:01\"]",
    ] {
        refused(
            &format!("recap_at = {times}"),
            "slack.recap_at: times must be at least 60 minutes apart",
        );
    }
    refused(
        "mute = [\"report\"]\nrecap_at = [\"09:00\"]",
        "slack.recap_at: cannot be set while \"report\"",
    );
    refused(
        "digest = [\"report\"]\nrecap_at = [\"09:00\"]",
        "slack.recap_at: cannot be set while \"report\"",
    );
    slack_refused(
        "[slack]\nowner = \"U01ABC\"\nchannel = \"CFLEET\"\nrecap_at = [\"09:00\"]\n",
        &["slack.recap_at: needs slack.tech_pr_channel"],
    );
    slack_refused(
        "[slack]\nowner = \"U01ABC\"\nchannel = \"CTECHPR\"\ntech_pr_channel = \"CTECHPR\"\nrecap_at = [\"09:00\"]\n",
        &["slack.recap_at: needs slack.channel to differ from slack.tech_pr_channel"],
    );
    // Other muted classes and a 60 minute gap stay valid.
    let ok = slack_loaded(&format!(
        "{RECAP_HEAD}mute = [\"idle\"]\ndigest = [\"ended\"]\nrecap_at = [\"09:00\", \"10:00\"]\n"
    ));
    assert_eq!(ok.slack.expect("slack").recap_at, vec![540, 600]);
}

#[test]
fn validates_project_worktree_cache_and_environment_paths() {
    use fleet::config::schema::parse_project_frontmatter;
    use serde_json::json;

    let mut valid = json!({
        "goal": "Build", "dir": "/projects/alpha", "threadHarness": {"kind":"claude"},
        "setup": "yarn install",
        "worktree": {"sleepCaches":["packages/*/node_modules", "target"], "envFiles":[".env.local"], "yarnClassicCache":"/cache/yarn/v6"}
    });
    let policy = parse_project_frontmatter(&valid).unwrap().worktree;
    assert_eq!(policy.sleep_caches, ["packages/*/node_modules", "target"]);
    assert_eq!(policy.env_files, [".env.local"]);
    assert_eq!(policy.yarn_classic_cache.as_deref(), Some("/cache/yarn/v6"));
    let mut relative = valid.clone();
    relative["worktree"]["yarnClassicCache"] = json!("cache/v6");
    assert!(parse_project_frontmatter(&relative).is_err());
    let mut cache_without_setup = valid.clone();
    cache_without_setup["worktree"] = json!({"yarnClassicCache":"/cache/v6"});
    cache_without_setup.as_object_mut().unwrap().remove("setup");
    assert!(parse_project_frontmatter(&cache_without_setup).is_err());
    let mut missing_setup = valid.clone();
    missing_setup.as_object_mut().unwrap().remove("setup");
    assert!(parse_project_frontmatter(&missing_setup).is_err());
    for path in [
        "../target",
        "/target",
        "packages/**/node_modules",
        "node_modules/*",
        ".env",
    ] {
        valid["worktree"]["sleepCaches"] = json!([path]);
        assert!(parse_project_frontmatter(&valid).is_err(), "{path}");
    }
    valid["worktree"] = json!({"envFiles":["sub/.env"]});
    assert!(parse_project_frontmatter(&valid).is_err());
}

#[test]
fn reads_a_project_queue_named_like_a_queue() {
    use fleet::config::schema::parse_project_frontmatter;
    use serde_json::json;

    let mut project = json!({
        "goal": "Build", "dir": "/projects/alpha", "threadHarness": {"kind":"claude"},
        "queue": "boxes"
    });
    let parsed = parse_project_frontmatter(&project).unwrap();
    assert_eq!(parsed.queue.as_deref(), Some("boxes"));
    project.as_object_mut().unwrap().remove("queue");
    assert_eq!(parse_project_frontmatter(&project).unwrap().queue, None);
    for bad in [
        json!(""),
        json!("-boxes"),
        json!("a b"),
        json!("x".repeat(65)),
        json!(4),
    ] {
        project["queue"] = bad.clone();
        assert!(parse_project_frontmatter(&project).is_err(), "{bad}");
    }
}

#[test]
fn runtime_create_selects_configured_adapter() {
    use fleet::runtime::{RuntimeOptions, create};

    let dir = common::temp_dir();
    let bin = dir.path().join("bin");
    fs::create_dir(&bin).expect("bin dir");
    let herdr_bin = common::fake_binary(&bin, "herdr");
    let hc_bin = common::fake_binary(&bin, "hc");
    let herdr_app = common::fake_binary(&bin, "herdr-app");

    let herdr_cfg = write_fleet(FleetFixture {
        toml: Some(format!(
            "timezone = \"UTC\"\n[binaries]\nherdr = \"{}\"\n",
            herdr_bin.display()
        )),
        ..FleetFixture::default()
    });
    let herdr_config = load_config_dir(&herdr_cfg.config_dir()).expect("load herdr config");
    let herdr_runtime = create(&herdr_config, &RuntimeOptions::default(), None, None);
    assert_eq!(herdr_runtime.name(), "herdr");
    assert!(herdr_runtime.capabilities().focus);

    let hc_cfg = write_fleet(FleetFixture {
        toml: Some(format!(
            "timezone = \"UTC\"\nruntime = \"hc\"\n[binaries]\nhc = \"{}\"\n",
            hc_bin.display()
        )),
        ..FleetFixture::default()
    });
    let hc_config = load_config_dir(&hc_cfg.config_dir()).expect("load hc config");
    let hc_runtime = create(&hc_config, &RuntimeOptions::default(), None, None);
    assert_eq!(hc_runtime.name(), "hc");
    assert!(!hc_runtime.capabilities().focus);

    let hc_app_cfg = write_fleet(FleetFixture {
        toml: Some(format!(
            "timezone = \"UTC\"\nruntime = \"hc\"\n[binaries]\nhc = \"{}\"\nherdr-app = \"{}\"\n",
            hc_bin.display(),
            herdr_app.display()
        )),
        ..FleetFixture::default()
    });
    let hc_app_config = load_config_dir(&hc_app_cfg.config_dir()).expect("load hc app config");
    let hc_app_runtime = create(&hc_app_config, &RuntimeOptions::default(), None, None);
    assert_eq!(hc_app_runtime.name(), "hc");
    assert!(hc_app_runtime.capabilities().focus);
}

#[test]
fn takes_conflict_as_a_slack_notice_class() {
    let config = slack_loaded(
        "[slack]\nowner = \"U01ABC\"\nmute = [\"conflict\", \"red\"]\ndigest = [\"conflict\"]\n",
    );
    let slack = config.slack.expect("slack");
    assert_eq!(slack.mute, strings(&["conflict", "red"]));
    assert_eq!(slack.digest, strings(&["conflict"]));
    slack_refused(
        "[slack]\nowner = \"U01ABC\"\nmute = [\"merging\"]\n",
        &["slack.mute", "red, conflict, ended"],
    );
}

const MODES: &str = "[modes.work]\n[modes.home.homes]\nclaude = \"HOME_DIR\"\n[modes.home.profiles.claude-plain]\nkind = \"claude\"\nmodel = \"claude-sonnet-5-5\"\neffort = \"medium\"\nfallback = [\"claude-deep\"]\n";

fn with_modes(home: &Path) -> Fleet {
    with_profiles(
        FleetFixture {
            agents: files(&[(
                "calc.md",
                &agent_file("harness: claude-plain", "You compute."),
            )]),
            projects: files(&[(
                "ops.md",
                &project_file_default("goal: g\ndir: /w\nthreadHarness: claude-plain"),
            )]),
            ..FleetFixture::default()
        },
        &format!(
            "[homes]\ncodex = \"/base/codex\"\n{PROFILES}{}",
            MODES.replace("HOME_DIR", &home.display().to_string())
        ),
    )
}

// it: resolves agents, projects and homes under each mode, the base unchanged
#[test]
fn resolves_profiles_and_homes_under_each_mode() {
    let home = temp_dir();
    let fleet = with_modes(home.path());
    let dir = fleet.config_dir();
    let base = loaded(load_config_dir(&dir));
    assert_eq!(base.mode, None);
    assert_eq!(base.agents[0].harness, claude());
    assert_eq!(base.homes.claude, None);
    assert_eq!(base.modes.keys().collect::<Vec<_>>(), vec!["home", "work"]);
    let work = loaded(load_config_in(&dir, &Overlay::new(), Some("work")));
    assert_eq!(work.mode.as_deref(), Some("work"));
    assert_eq!(work.profiles, base.profiles);
    assert_eq!(work.homes, base.homes);
    let sonnet = HarnessProfile {
        kind: HarnessKind::Claude,
        model: Some("claude-sonnet-5-5".to_string()),
        args: Some(strings(&["--effort", "medium"])),
        context_limit: None,
    };
    let at_home = loaded(load_config_in(&dir, &Overlay::new(), Some("home")));
    assert_eq!(at_home.agents[0].harness, sonnet);
    assert_eq!(at_home.projects[0].thread_harness, sonnet);
    assert_eq!(
        at_home.profiles.get("claude-deep"),
        base.profiles.get("claude-deep")
    );
    assert_eq!(
        at_home.fallbacks.get("claude-plain"),
        Some(&strings(&["claude-deep"]))
    );
    assert_eq!(
        at_home.homes.claude.as_deref(),
        Some(home.path().display().to_string().as_str())
    );
    assert_eq!(at_home.homes.codex.as_deref(), Some("/base/codex"));
}

// it: an override without a fallback drops the base profile's list
#[test]
fn an_override_replaces_the_fallback_list() {
    let fleet = with_profiles(
        FleetFixture::default(),
        &format!(
            "{PROFILES}[profiles.main]\nkind = \"claude\"\nfallback = [\"claude-plain\"]\n[modes.lean.profiles.main]\nkind = \"claude\"\n"
        ),
    );
    let dir = fleet.config_dir();
    assert_eq!(
        loaded(load_config_dir(&dir)).fallbacks.get("main"),
        Some(&strings(&["claude-plain"]))
    );
    assert_eq!(
        loaded(load_config_in(&dir, &Overlay::new(), Some("lean")))
            .fallbacks
            .get("main"),
        None
    );
}

// it: refuses an unknown mode, a missing home folder, and bad mode tables
#[test]
fn refuses_unknown_modes_missing_homes_and_bad_mode_tables() {
    let home = temp_dir();
    let fleet = with_modes(home.path());
    let dir = fleet.config_dir();
    let unknown = load_config_in(&dir, &Overlay::new(), Some("gone")).unwrap_err();
    assert!(
        unknown.contains(&"fleet.toml: modes: \"gone\" is not a mode".to_string()),
        "{unknown:?}"
    );
    let gone = home.path().join("gone");
    let missing = with_profiles(
        FleetFixture::default(),
        &format!("[modes.away.homes]\nclaude = \"{}\"\n", gone.display()),
    );
    let errors = load_config_in(&missing.config_dir(), &Overlay::new(), Some("away")).unwrap_err();
    assert!(
        errors.contains(&format!(
            "fleet.toml: modes.away.homes.claude: {} is not a directory",
            gone.display()
        )),
        "{errors:?}"
    );
    assert!(load_config_dir(&missing.config_dir()).is_ok());
    let agents = missing.config_dir().join("agents");
    fs::create_dir_all(&agents).unwrap();
    fs::write(agents.join("broken.md"), "---\nharness: gone\n---\nHi.\n").unwrap();
    assert!(load_config_dir(&missing.config_dir()).is_err());
    assert_eq!(
        fleet::config::load::mode_names(&missing.config_dir()),
        Some(vec!["away".to_string()])
    );
    let bad = with_profiles(
        FleetFixture::default(),
        &format!(
            "{PROFILES}[modes.Bad]\n[modes.extra]\ncolor = \"red\"\n[modes.new.profiles.fresh]\nkind = \"claude\"\n[modes.loop.profiles.claude-plain]\nkind = \"claude\"\nfallback = [\"gone\"]\n[modes.rel.homes]\nclaude = \"relative\"\n"
        ),
    );
    expect_refused(
        &bad.config_dir(),
        &[
            "fleet.toml: modes.Bad: mode name must match [a-z][a-z0-9-]*",
            "fleet.toml: modes.extra: Unrecognized key: \"color\"",
            "fleet.toml: modes.new.profiles.fresh: fresh is not in [profiles]",
            "fleet.toml: modes.loop.profiles.claude-plain.fallback.0: gone is not in [profiles]",
            "fleet.toml: modes.rel.homes.claude:",
        ],
    );
}

// it: takes fixed_notice_text as one line of 1 to 200 characters
#[test]
fn takes_the_fixed_notice_text() {
    let config =
        slack_loaded("[slack]\nowner=\"U01ABC\"\nfixed_notice_text=\"C'est fixé :ok_hand:\"\n")
            .slack
            .unwrap();
    assert_eq!(config.fixed_notice_text, "C'est fixé :ok_hand:");
    for bad in [
        "\"\"",
        "\" \"",
        "\"a\\nb\"",
        &format!("\"{}\"", "x".repeat(201)),
    ] {
        slack_refused(
            &format!("[slack]\nowner=\"U01ABC\"\nfixed_notice_text={bad}\n"),
            &["fleet.toml: slack.fixed_notice_text: must be one line of 1 to 200 characters"],
        );
    }
}

// it: reads [alerts] thread_tokens_per_day, defaulting to 5_000_000, 0 off, and refuses bad values
#[test]
fn takes_the_daily_thread_token_alert() {
    assert_eq!(slack_loaded("").alerts.thread_tokens_per_day, 5_000_000);
    for (text, tokens) in [("123", 123), ("0", 0), ("18446744073709551615", u64::MAX)] {
        let table = format!("[alerts]\nthread_tokens_per_day = {text}\n");
        assert_eq!(slack_loaded(&table).alerts.thread_tokens_per_day, tokens);
    }
    for bad in ["-1", "1.5", "1e3"] {
        slack_refused(
            &format!("[alerts]\nthread_tokens_per_day = {bad}\n"),
            &[
                "fleet.toml: alerts.thread_tokens_per_day: must be a whole number of tokens, 0 or more",
            ],
        );
    }
    slack_refused(
        "[alerts]\nthread_tokens_per_day = \"9\"\n",
        &[
            "fleet.toml: alerts.thread_tokens_per_day: Invalid input: expected number, received string",
        ],
    );
    slack_refused(
        "[alerts]\nextra = 1\n",
        &["fleet.toml: alerts: Unrecognized key: \"extra\""],
    );
    let muted = slack_loaded("[slack]\nowner = \"U01ABC\"\nmute = [\"spend\"]\n")
        .slack
        .expect("slack");
    assert_eq!(muted.mute, ["spend"]);
}

/// Loads a fleet whose `[firebase]` names a file that holds `services`.
fn firebase_with(services: &str, more: &str) -> LoadResult {
    let setup = linear_setup();
    let file = setup._bin.path().join("google-services.json");
    fs::write(&file, services).unwrap();
    let table = format!("[firebase]\ngoogle_services = \"{}\"\n", text(&file));
    let toml = format!("{}{table}{more}", setup.base);
    load_config_dir(&write_fleet(linear_fleet(toml, &[])).config_dir())
}

#[test]
fn takes_the_firebase_project_of_the_owner() {
    assert_eq!(slack_loaded("").firebase, None);
    let services = google_services().to_string();
    assert_eq!(
        loaded(firebase_with(&services, "")).firebase,
        Some(FirebaseConfig {
            project: "owner-alerts".into(),
            sender: "123456789012".into(),
            app: "1:123456789012:android:fleet".into(),
            key: "a-key-of-fleet".into(),
            keychain: "fleet-firebase".into(),
        })
    );
    let custom = loaded(firebase_with(&services, "keychain = \"my.key\"\n"));
    assert_eq!(custom.firebase.expect("firebase").keychain, "my.key");
}

#[test]
fn refuses_a_firebase_file_that_lacks_a_value_and_quotes_none() {
    let refused = |services: &str, why: &str| {
        let errors = firebase_with(services, "").expect_err("refused");
        let [error] = &errors[..] else {
            panic!("{errors:?}");
        };
        assert!(
            error.starts_with("fleet.toml: firebase.google_services: /") && error.ends_with(why),
            "{error}"
        );
        assert!(!error.contains("private"), "{error}");
    };
    for (place, named) in [
        ("/project_info/project_id", "/project_info/project_id"),
        (
            "/project_info/project_number",
            "/project_info/project_number",
        ),
        (
            "/client/1/client_info/mobilesdk_app_id",
            "/client_info/mobilesdk_app_id",
        ),
        ("/client/1/api_key/0/current_key", "/api_key/0/current_key"),
    ] {
        for value in [json!(null), json!(""), json!("private value"), json!(7)] {
            let mut services = google_services();
            *services.pointer_mut(place).expect("value") = value;
            refused(&services.to_string(), &format!("has no valid {named}"));
        }
    }
    let mut services = google_services();
    services["client"].as_array_mut().expect("clients").pop();
    let missing = "has no Android app com.tonours.fleet.desktop";
    refused(&services.to_string(), missing);
    refused(&json!({"private": Value::Null}).to_string(), missing);
    refused("{\"private\": ", "is not JSON");
}

#[test]
fn refuses_a_malformed_firebase_table() {
    for (table, why) in [
        (
            "",
            "firebase.google_services: Invalid input: expected string, received undefined",
        ),
        (
            "google_services = \"services.json\"\n",
            "firebase.google_services: must be an absolute path",
        ),
        (
            "google_services = \"/nonexistent/services.json\"\n",
            "firebase.google_services: ENOENT: no such file or directory, open '/nonexistent/services.json'",
        ),
        (
            "google_services = \"/a\"\nkeychain = \"a b\"\n",
            "firebase.keychain: must match [A-Za-z0-9._-]{1,64}",
        ),
        (
            "google_services = \"/a\"\nkey = \"a\"\n",
            "firebase: Unrecognized key: \"key\"",
        ),
    ] {
        slack_refused(
            &format!("[firebase]\n{table}"),
            &[&format!("fleet.toml: {why}")],
        );
    }
}
