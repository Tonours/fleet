//! Port of `test/checks.test.ts`.

mod common;

use common::inert_effect;
use fleet::config::checks::startup_checks;
use fleet::config::schema::{
    AgentSpec, AutonomyLevel, Binaries, ConfiguredHomes, FleetConfig, HarnessKind, HarnessProfile,
    Host, ProjectSpec, Reviews, Rules, Sources, Specialist, Trigger,
};
use fleet::tools::registry::{ToolEntry, ToolRegistry};
use std::rc::Rc;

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

/// `agent(name)`: the TS defaults; tests set the fields they exercise.
fn agent(name: &str) -> AgentSpec {
    AgentSpec {
        harness_profile: None,
        pane_profile: None,
        specialist: None,
        slack: false,
        name: name.to_string(),
        role: "role".to_string(),
        harness: claude(),
        project: None,
        triggers: Vec::new(),
        tools: Vec::new(),
        autonomy: Vec::new(),
        can_ask: Vec::new(),
        allow: Vec::new(),
    }
}

fn project(slug: &str, can_ask: &[&str]) -> ProjectSpec {
    ProjectSpec {
        slug: slug.to_string(),
        goal: "goal".to_string(),
        dir: "/w".to_string(),
        repos: Vec::new(),
        instructions: "instructions".to_string(),
        thread_harness: claude(),
        follow_up_profile: None,
        relay: None,
        rules: Rules::default(),
        can_ask: strings(can_ask),
        linear: None,
        setup: None,
        worktree: Default::default(),
        queue: None,
        orders: false,
    }
}

fn fleet(agents: Vec<AgentSpec>, projects: Vec<ProjectSpec>) -> FleetConfig {
    FleetConfig {
        timezone: "UTC".to_string(),
        runtime: Default::default(),
        agents,
        projects,
        binaries: Binaries {
            node: Some("/n".to_string()),
            herdr: Some("/h".to_string()),
            hc: None,
            herdr_app: None,
            git: "/g".to_string(),
            gh: None,
            claude: None,
            codex: None,
            pi: None,
            curl: None,
            security: None,
        },
        homes: ConfiguredHomes::default(),
        sources: Sources::default(),
        council: Default::default(),
        reviews: Reviews::default(),
        github: Default::default(),
        relay: Default::default(),
        alerts: Default::default(),
        superagent: Default::default(),
        automations: Vec::new(),
        profiles: std::collections::BTreeMap::new(),
        fallbacks: std::collections::BTreeMap::new(),
        modes: std::collections::BTreeMap::new(),
        mode: None,
        host: Host::default(),
        balancer: Default::default(),
        linear: None,
        slack: None,
        firebase: None,
    }
}

fn poll(id: &str) -> Trigger {
    Trigger::Poll {
        id: id.to_string(),
        source: "s".to_string(),
        every_ms: 1,
    }
}

fn registry() -> ToolRegistry {
    let mut registry = ToolRegistry::new();
    registry.insert(
        "github.read".to_string(),
        ToolEntry::Read {
            name: "github.read".to_string(),
        },
    );
    registry.insert(
        "github.comment".to_string(),
        ToolEntry::Effect(Rc::new(inert_effect("github.comment", true))),
    );
    registry.insert(
        "mail.send".to_string(),
        ToolEntry::Effect(Rc::new(inert_effect("mail.send", false))),
    );
    registry
}

// it: accepts an acyclic graph with known tools and allowed levels
#[test]
fn accepts_an_acyclic_graph_with_known_tools_and_allowed_levels() {
    let mut chief = agent("chief");
    chief.can_ask = strings(&["shepherd", "calc"]);
    let mut shepherd = agent("shepherd");
    shepherd.can_ask = strings(&["calc"]);
    shepherd.tools = strings(&["github.read", "github.comment", "mail.send"]);
    shepherd.autonomy = vec![
        ("github.comment".to_string(), AutonomyLevel::Act),
        ("mail.send".to_string(), AutonomyLevel::Prepare),
    ];
    shepherd.triggers = vec![poll("a"), poll("b")];
    let config = fleet(
        vec![chief, shepherd, agent("calc")],
        vec![project("ops", &["shepherd"])],
    );
    assert_eq!(startup_checks(&config, &registry()), Vec::<String>::new());
}

// it: names a canAsk cycle, including a self-ask
#[test]
fn names_a_can_ask_cycle_including_a_self_ask() {
    let asking = |name: &str, callee: &str| {
        let mut spec = agent(name);
        spec.can_ask = strings(&[callee]);
        spec
    };
    let errors = startup_checks(
        &fleet(
            vec![
                asking("a", "b"),
                asking("b", "c"),
                asking("c", "a"),
                asking("d", "d"),
            ],
            Vec::new(),
        ),
        &registry(),
    );
    assert_eq!(
        errors,
        vec![
            "canAsk graph has a cycle: a → b → c → a",
            "canAsk graph has a cycle: d → d",
        ]
    );
}

#[test]
fn lets_two_specialists_ask_each_other_and_still_names_any_other_cycle() {
    let asking = |name: &str, callees: &[&str], specialist: bool| {
        let mut spec = agent(name);
        spec.can_ask = strings(callees);
        spec.specialist = specialist.then(|| Specialist {
            repos: Vec::new(),
            routing: "r".into(),
            exchange: false,
        });
        spec
    };
    let pair = fleet(
        vec![
            asking("front", &["back"], true),
            asking("back", &["front"], true),
            asking("toolkit", &["back", "front"], true),
        ],
        Vec::new(),
    );
    assert_eq!(startup_checks(&pair, &registry()), Vec::<String>::new());
    let errors = startup_checks(
        &fleet(
            vec![
                asking("x", &["y"], true),
                asking("y", &["x", "z"], true),
                asking("z", &["x"], true),
                asking("p", &["q"], false),
                asking("q", &["p"], false),
                asking("m", &["n"], true),
                asking("n", &["m"], false),
                asking("r", &["s"], false),
                asking("s", &["r"], true),
            ],
            Vec::new(),
        ),
        &registry(),
    );
    assert_eq!(
        errors,
        vec![
            "canAsk graph has a cycle: x → y → z → x",
            "canAsk graph has a cycle: p → q → p",
            "canAsk graph has a cycle: m → n → m",
            "canAsk graph has a cycle: r → s → r",
        ]
    );
}

// it: refuses canAsk entries naming unknown agents, from agents and projects
#[test]
fn refuses_can_ask_entries_naming_unknown_agents_from_agents_and_projects() {
    let mut a = agent("a");
    a.can_ask = strings(&["ghost"]);
    let errors = startup_checks(
        &fleet(vec![a], vec![project("ops", &["phantom"])]),
        &registry(),
    );
    assert_eq!(
        errors,
        vec![
            "agents/a.md: canAsk: \"ghost\" is not an agent",
            "projects/ops.md: canAsk: \"phantom\" is not an agent",
        ]
    );
}

// it: refuses duplicate trigger ids within one agent only
#[test]
fn refuses_duplicate_trigger_ids_within_one_agent_only() {
    let mut a = agent("a");
    a.triggers = vec![poll("x"), poll("x")];
    let mut b = agent("b");
    b.triggers = vec![poll("x")];
    let errors = startup_checks(&fleet(vec![a, b], Vec::new()), &registry());
    assert_eq!(errors, vec!["agents/a.md: triggers: duplicate id \"x\""]);
}

// it: refuses unknown tools and misplaced autonomy entries
#[test]
fn refuses_unknown_tools_and_misplaced_autonomy_entries() {
    let mut a = agent("a");
    a.tools = strings(&["github.read", "slack.post"]);
    a.autonomy = vec![
        ("github.read".to_string(), AutonomyLevel::Propose),
        ("github.comment".to_string(), AutonomyLevel::Prepare),
    ];
    let errors = startup_checks(&fleet(vec![a], Vec::new()), &registry());
    assert_eq!(
        errors,
        vec![
            "agents/a.md: tools: \"slack.post\" is not in the tool registry",
            "agents/a.md: autonomy: \"github.read\" is not an effect tool listed in tools",
            "agents/a.md: autonomy: \"github.comment\" is not an effect tool listed in tools",
        ]
    );
}

// it: refuses a level above prepare for an effect tool without reconcile
#[test]
fn refuses_a_level_above_prepare_for_an_effect_tool_without_reconcile() {
    for level in [AutonomyLevel::Propose, AutonomyLevel::Act] {
        let mut a = agent("a");
        a.tools = strings(&["mail.send"]);
        a.autonomy = vec![("mail.send".to_string(), level)];
        let errors = startup_checks(&fleet(vec![a], Vec::new()), &registry());
        assert_eq!(
            errors,
            vec![format!(
                "agents/a.md: autonomy: \"mail.send\" cannot be set to \"{}\": it does not implement reconcile",
                level.as_str()
            )]
        );
    }
}

// it: refuses every tool with the empty built-in registry
#[test]
fn refuses_every_tool_with_the_empty_built_in_registry() {
    let mut a = agent("a");
    a.tools = strings(&["github.read"]);
    let errors = startup_checks(&fleet(vec![a], Vec::new()), &ToolRegistry::new());
    assert_eq!(
        errors,
        vec!["agents/a.md: tools: \"github.read\" is not in the tool registry"]
    );
}
