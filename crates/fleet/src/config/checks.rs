//! Port of `src/config/checks.ts`: startup checks that need the tool registry.

use crate::config::load::{Overlay, load_config_in};
use crate::config::schema::{AUTONOMY_LEVELS, AutonomyLevel, FleetConfig};
use crate::tools::registry::{ToolKind, ToolRegistry};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;

fn above_prepare(level: AutonomyLevel) -> bool {
    let rank = |wanted: AutonomyLevel| AUTONOMY_LEVELS.iter().position(|level| *level == wanted);
    rank(level) > rank(AutonomyLevel::Prepare)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Visit {
    Visiting,
    Done,
}

struct Cycles<'a> {
    graph: &'a [(&'a str, Vec<&'a str>)],
    index: HashMap<&'a str, usize>,
    state: HashMap<&'a str, Visit>,
    path: Vec<&'a str>,
    cycles: Vec<Vec<&'a str>>,
}

impl<'a> Cycles<'a> {
    fn visit(&mut self, node: &'a str) {
        self.state.insert(node, Visit::Visiting);
        self.path.push(node);
        let edges: &'a [&'a str] = self
            .index
            .get(node)
            .map_or(&[], |at| self.graph[*at].1.as_slice());
        for &next in edges {
            if self.state.get(next) == Some(&Visit::Visiting) {
                let from = self.path.iter().position(|seen| *seen == next).unwrap_or(0);
                let mut cycle: Vec<&'a str> = self.path[from..].to_vec();
                cycle.push(next);
                self.cycles.push(cycle);
            } else if !self.state.contains_key(next) && self.index.contains_key(next) {
                self.visit(next);
            }
        }
        self.path.pop();
        self.state.insert(node, Visit::Done);
    }
}

/// Every cycle found by a depth-first walk in graph order.
fn find_cycles<'a>(graph: &'a [(&'a str, Vec<&'a str>)]) -> Vec<Vec<&'a str>> {
    let mut walk = Cycles {
        graph,
        index: graph
            .iter()
            .enumerate()
            .map(|(at, (name, _))| (*name, at))
            .collect(),
        state: HashMap::new(),
        path: Vec::new(),
        cycles: Vec::new(),
    };
    for (node, _) in graph {
        if !walk.state.contains_key(node) {
            walk.visit(node);
        }
    }
    walk.cycles
}

/// Whether `from → to` is the second edge of two specialists that ask each
/// other: the cycle check counts the pair once, so a longer cycle through it
/// is still found (ADR 0007, amended).
fn paired(config: &FleetConfig, asks: &[(&str, &[String])], from: &str, to: &str) -> bool {
    let specialist = |name: &str| {
        config
            .agents
            .iter()
            .any(|agent| agent.name == name && agent.specialist.is_some())
    };
    from > to
        && specialist(from)
        && specialist(to)
        && asks
            .iter()
            .any(|(name, callees)| *name == to && callees.iter().any(|callee| callee == from))
}

/// `startupChecks`: every refusal, in the TS order.
pub fn startup_checks(config: &FleetConfig, registry: &ToolRegistry) -> Vec<String> {
    let mut errors = Vec::new();
    let agent_names: HashSet<&str> = config
        .agents
        .iter()
        .map(|agent| agent.name.as_str())
        .collect();

    let askers = config
        .agents
        .iter()
        .map(|agent| (format!("agents/{}.md", agent.name), &agent.can_ask))
        .chain(
            config
                .projects
                .iter()
                .map(|project| (format!("projects/{}.md", project.slug), &project.can_ask)),
        );
    for (file, can_ask) in askers {
        for callee in can_ask {
            if !agent_names.contains(callee.as_str()) {
                errors.push(format!("{file}: canAsk: \"{callee}\" is not an agent"));
            }
        }
    }

    // `new Map(...)` keeps the first position of a repeated name and the last value.
    let mut asks: Vec<(&str, &[String])> = Vec::new();
    for agent in &config.agents {
        match asks.iter_mut().find(|(name, _)| *name == agent.name) {
            Some(entry) => entry.1 = &agent.can_ask,
            None => asks.push((&agent.name, &agent.can_ask)),
        }
    }
    let graph: Vec<(&str, Vec<&str>)> = asks
        .iter()
        .map(|(name, callees)| {
            let callees = callees
                .iter()
                .map(String::as_str)
                .filter(|callee| !paired(config, &asks, name, callee))
                .collect();
            (*name, callees)
        })
        .collect();
    for cycle in find_cycles(&graph) {
        errors.push(format!("canAsk graph has a cycle: {}", cycle.join(" → ")));
    }

    for agent in &config.agents {
        let file = format!("agents/{}.md", agent.name);
        let mut seen = HashSet::new();
        for trigger in &agent.triggers {
            let id = match trigger {
                crate::config::schema::Trigger::Schedule { id, .. }
                | crate::config::schema::Trigger::Poll { id, .. } => id,
            };
            if !seen.insert(id.as_str()) {
                errors.push(format!("{file}: triggers: duplicate id \"{id}\""));
            }
        }
        for tool in &agent.tools {
            if !registry.contains_key(tool) {
                errors.push(format!(
                    "{file}: tools: \"{tool}\" is not in the tool registry"
                ));
            }
        }
        for (tool, level) in &agent.autonomy {
            let entry = registry.get(tool);
            let effect = entry.filter(|entry| entry.kind() == ToolKind::Effect);
            match effect {
                Some(entry) if agent.tools.contains(tool) => {
                    let reconciles = match entry {
                        crate::tools::registry::ToolEntry::Effect(tool) => {
                            tool.reconcile(&Value::Null, "").is_some()
                        }
                        crate::tools::registry::ToolEntry::Read { .. } => false,
                    };
                    if above_prepare(*level) && !reconciles {
                        errors.push(format!(
                            "{file}: autonomy: \"{tool}\" cannot be set to \"{}\": it does not implement reconcile",
                            level.as_str()
                        ));
                    }
                }
                _ => errors.push(format!(
                    "{file}: autonomy: \"{tool}\" is not an effect tool listed in tools"
                )),
            }
        }
    }
    errors
}

/// `checkStart`: the loaded config, or the text that refuses the start.
pub fn check_start(
    config_dir: &Path,
    registry: &ToolRegistry,
    overlay: Option<&Overlay>,
) -> Result<FleetConfig, String> {
    check_start_in(config_dir, registry, overlay, None)
}

/// `check_start` under a mode (`None` = the base config).
pub fn check_start_in(
    config_dir: &Path,
    registry: &ToolRegistry,
    overlay: Option<&Overlay>,
    mode: Option<&str>,
) -> Result<FleetConfig, String> {
    let empty = Overlay::new();
    let config_text = config_dir.display();
    let config = match load_config_in(config_dir, overlay.unwrap_or(&empty), mode) {
        Ok(config) => config,
        Err(errors) => {
            return Err(format!(
                "invalid configuration in {config_text}:\n{}",
                errors.join("\n")
            ));
        }
    };
    let errors = startup_checks(&config, registry);
    if errors.is_empty() {
        Ok(config)
    } else {
        Err(format!(
            "startup checks failed for {config_text}:\n{}",
            errors.join("\n")
        ))
    }
}
