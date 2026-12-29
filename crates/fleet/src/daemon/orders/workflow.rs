//! What a project adds to the line of its orders. It can ask for more than
//! Etabli's recipe, never for less (ADR 0056). An order keeps what it started with.

use super::{Evidence, Orders, WAKES, asked};
use crate::daemon::asks::{Params, record, text};
use crate::daemon::config_files::replace_file;
use crate::daemon::projects::{fs_error, only};
use crate::daemon::socket::{CallError, CallResult};
use crate::json::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::PathBuf;

pub const READ: &str = "order-workflow";
pub const WINDOW: &str = "desktop-line";
/// The key of a pinned recipe that holds what the project added.
const ADDED: &str = "fleet_project";
const STEP: &str = "step.";
const THREAT: &str = "review.threat";
const MAX_FILE_BYTES: usize = 65_536;
const MAX_KEEP: usize = 20;
const MAX_REVIEWERS: usize = 10;
const MAX_STEPS: usize = 5;
const MAX_GUIDANCE: usize = 10;
const MAX_NAME_CHARS: usize = 64;
const MAX_LINE_CHARS: usize = 300;

/// One thing the agent does and says at each version it hands over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub name: String,
    pub ask: String,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Workflow {
    /// A Threat review reads every change, whatever its agent says of it.
    pub threat_always: bool,
    /// Names of files and folders no order may change, beside Etabli's.
    pub keep: Vec<String>,
    /// The families to ask first, among those that did not write the change.
    pub reviewers: Vec<String>,
    /// Wakes that bring nothing before the owner is told, when fewer than Fleet's.
    pub wakes: Option<usize>,
    pub steps: Vec<Step>,
    /// Lines the agent reads with its task.
    pub guidance: Vec<String>,
}

fn is_name(text: &str) -> bool {
    let known = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    (1..=32).contains(&text.len()) && text.chars().all(known)
}

/// One line of text a person wrote.
fn is_line(text: &str, most: usize) -> bool {
    text.trim() == text
        && !text.is_empty()
        && text.chars().count() <= most
        && !text.chars().any(char::is_control)
}

fn at_most(what: &str, all: &[&str], most: usize) -> Result<(), String> {
    if all.len() > most {
        return Err(format!("{what} takes at most {most}"));
    }
    let mut seen = HashSet::new();
    match all.iter().find(|one| !seen.insert(one.to_lowercase())) {
        Some(twice) => Err(format!("{what} has {twice} twice")),
        None => Ok(()),
    }
}

impl Workflow {
    fn check(&self) -> Result<(), String> {
        fn all(list: &[String]) -> Vec<&str> {
            list.iter().map(String::as_str).collect()
        }
        at_most("keep", &all(&self.keep), MAX_KEEP)?;
        at_most("reviewers", &all(&self.reviewers), MAX_REVIEWERS)?;
        at_most("guidance", &all(&self.guidance), MAX_GUIDANCE)?;
        let steps: Vec<&str> = self.steps.iter().map(|step| step.name.as_str()).collect();
        at_most("steps", &steps, MAX_STEPS)?;
        let is_part = |part: &&String| {
            is_line(part, MAX_NAME_CHARS)
                && !part.contains('/')
                && ![".", ".."].contains(&part.as_str())
        };
        if let Some(part) = self.keep.iter().find(|part| !is_part(part)) {
            return Err(format!(
                "keep takes the name of one file or folder, without `/`: {part:?}"
            ));
        }
        if let Some(name) = self.reviewers.iter().find(|name| !is_name(name)) {
            return Err(format!("reviewers takes names of families: {name:?}"));
        }
        if self
            .wakes
            .is_some_and(|wakes| !(1..=WAKES).contains(&wakes))
        {
            return Err(format!("wakes goes from 1 to {WAKES}"));
        }
        for step in &self.steps {
            if !is_name(&step.name) {
                return Err(format!(
                    "a step is named with a-z, 0-9 and `-`, up to 32: {:?}",
                    step.name
                ));
            }
            if !is_line(&step.ask, MAX_LINE_CHARS) {
                return Err(format!(
                    "step {} asks one line of up to {MAX_LINE_CHARS} characters",
                    step.name
                ));
            }
        }
        if !self
            .guidance
            .iter()
            .all(|line| is_line(line, MAX_LINE_CHARS))
        {
            return Err(format!(
                "guidance takes lines of up to {MAX_LINE_CHARS} characters"
            ));
        }
        Ok(())
    }

    fn parse(text: &str) -> Result<Self, String> {
        let read: Self = serde_json::from_str(text).map_err(|error| error.to_string())?;
        read.check()?;
        Ok(read)
    }

    /// Adds what the project asks to the evidence of its recipe.
    pub fn extend(&self, evidence: &mut Vec<Evidence>) {
        let reviewed = evidence.iter().position(|one| one.from == "reviewer");
        let at = reviewed.unwrap_or(evidence.len());
        let steps = self.steps.iter().map(|step| Evidence {
            name: format!("{STEP}{}", step.name),
            from: "author".into(),
            when: None,
            ask: Some(step.ask.clone()),
        });
        evidence.splice(at..at, steps);
        if !self.threat_always {
            return;
        }
        match evidence.iter_mut().find(|one| one.name == THREAT) {
            Some(threat) => threat.when = None,
            None => evidence.push(Evidence {
                name: THREAT.into(),
                from: "reviewer".into(),
                when: None,
                ask: None,
            }),
        }
    }

    /// What the agent says of each step, all of them and no other.
    pub fn answered(&self, said: Option<&Value>) -> Result<Value, String> {
        let empty = serde_json::Map::new();
        let said = match said {
            None => &empty,
            Some(said) => said.as_object().ok_or("steps must be an object")?,
        };
        if let Some(other) = said
            .keys()
            .find(|name| self.steps.iter().all(|step| step.name != **name))
        {
            return Err(format!("this order has no step {other}"));
        }
        for step in &self.steps {
            let text = said.get(&step.name).and_then(Value::as_str);
            let text = text.map(str::trim).unwrap_or_default();
            if text.is_empty() {
                return Err(format!(
                    "say what came of step {0} with `--step {0}=<text>`: {1}",
                    step.name, step.ask
                ));
            }
            if text.len() > super::MAX_SAID_BYTES {
                return Err(format!(
                    "step {} takes at most {} bytes",
                    step.name,
                    super::MAX_SAID_BYTES
                ));
            }
        }
        Ok(json!(said))
    }

    /// What the agent of an order is told of it.
    pub fn told(&self) -> Vec<String> {
        let mut told = Vec::new();
        if !self.keep.is_empty() {
            told.push(format!(
                "This project keeps some files and folders out of orders. Change nothing at or under one of these names, at any depth: {}.",
                self.keep.join(", ")
            ));
        }
        if self.threat_always {
            told.push(
                "Every change of this project gets a Threat review: `--no-threat` is refused."
                    .into(),
            );
        }
        if !self.steps.is_empty() {
            let steps = self.steps.iter();
            let steps: Vec<String> = steps
                .map(|step| format!("\n  - `--step {}=<text>`: {}", step.name, step.ask))
                .collect();
            told.push(format!(
                "This project asks more of each version you hand over. Do it, then say what came of it with `fleet order submit`:{}",
                steps.concat()
            ));
        }
        if !self.guidance.is_empty() {
            told.push(format!(
                "The owner's guidance for this project:\n  - {}",
                self.guidance.join("\n  - ")
            ));
        }
        told
    }
}

/// The name of the project's own step an evidence stands for.
pub fn step_of(evidence: &str) -> Option<&str> {
    evidence.strip_prefix(STEP)
}

/// What the project had added to a pinned recipe.
pub fn added(recipe: &mut Value) -> Result<Workflow, String> {
    match recipe.as_object_mut().and_then(|all| all.remove(ADDED)) {
        None => Ok(Workflow::default()),
        Some(added) => serde_json::from_value(added).map_err(|error| error.to_string()),
    }
}

/// The recipe an order keeps: Etabli's, with what its project adds.
fn pinned(recipe: String, workflow: &Workflow) -> Result<String, String> {
    if *workflow == Workflow::default() {
        return Ok(recipe);
    }
    let mut all: Value = serde_json::from_str(&recipe).map_err(|error| error.to_string())?;
    all[ADDED] = json!(workflow);
    Ok(all.to_string())
}

impl Orders {
    fn workflow_path(&self, project: &str) -> CallResult<PathBuf> {
        if self.projects.get(project).is_none() {
            return Err(CallError::Range(format!("unknown project {project}")));
        }
        Ok(self.lines.join(format!("{project}.json")))
    }

    fn workflow_text(&self, project: &str) -> CallResult<Option<String>> {
        let path = self.workflow_path(project)?;
        match std::fs::read(&path) {
            Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(fs_error(&error, "open", &path)),
        }
    }

    /// Etabli's recipe of now with what the project adds to it, as an order that
    /// starts keeps it.
    pub(super) fn recipe_of(&self, project: &str) -> CallResult<String> {
        let recipe = self.installed_recipe("order start")?;
        let Some(text) = self.workflow_text(project)? else {
            return Ok(recipe);
        };
        let added = Workflow::parse(&text).and_then(|added| pinned(recipe, &added));
        added.map_err(|why| {
            CallError::Refused(format!(
                "order start refused: {} cannot be used: {why}",
                self.lines.join(format!("{project}.json")).display()
            ))
        })
    }

    /// The families that can review.
    fn families(&self) -> Result<Vec<String>, String> {
        let policy = self.installed("adversary-model-policy.json")?;
        let pool = policy["frontier_pool"].as_array().into_iter().flatten();
        let named = pool.filter_map(|one| one["family"].as_str());
        Ok(named.map(str::to_string).collect())
    }

    /// The line of a project: Etabli's part, which stays, and its own.
    pub fn workflow(&self, params: Option<&Value>) -> CallResult<Value> {
        let fields = record(params)?;
        only(&fields, &["project"], READ)?;
        self.line_of(&text(&fields, "project")?)
    }

    fn line_of(&self, project: &str) -> CallResult<Value> {
        let path = self.workflow_path(project)?;
        let text = self.workflow_text(project)?;
        let read = text.as_deref().map_or_else(
            || Ok(Workflow::default()),
            |text| {
                if text.len() > MAX_FILE_BYTES {
                    return Err(format!("it is over {MAX_FILE_BYTES} bytes"));
                }
                Workflow::parse(text)
            },
        );
        let recipe = self.installed_recipe("order workflow")?;
        let base = asked(&recipe).map_err(CallError::other)?;
        Ok(json!({
            "version": 1,
            "project": project,
            "file": path.display().to_string(),
            "revision": text.as_deref().map(sha256_hex),
            "problem": read.as_ref().err(),
            "workflow": read.unwrap_or_default(),
            "recipe": { "evidence": base.evidence, "keep": base.floors, "wakes": WAKES },
            "families": self.families().unwrap_or_default(),
        }))
    }

    /// The line of a project for a window, which may send it back changed. A refusal
    /// comes with the line as it is.
    pub fn window_line(&self, params: Option<&Value>) -> CallResult<Value> {
        let fields = record(params)?;
        only(&fields, &["project", "revision", "workflow"], WINDOW)?;
        let project = text(&fields, "project")?;
        let refused = if fields.contains_key("workflow") {
            match self.set_workflow(&project, &fields) {
                Ok(()) => None,
                Err(CallError::Storage(error)) => return Err(error.into()),
                Err(error) => Some(error.message().to_string()),
            }
        } else {
            None
        };
        let mut shown = self.line_of(&project)?;
        shown["refused"] = json!(refused);
        Ok(shown)
    }

    /// Replaces what a project adds, if it is still what the owner read. The orders
    /// that go on keep the line they started with.
    fn set_workflow(&self, project: &str, fields: &Params) -> CallResult<()> {
        let refused = |why: String| CallError::refused(format!("order workflow refused: {why}"));
        let path = self.workflow_path(project)?;
        let revision = match fields.get("revision") {
            None | Some(Value::Null) => None,
            Some(Value::String(revision)) => Some(revision.clone()),
            _ => return Err(CallError::other("revision must be a string or null")),
        };
        let asked = fields.get("workflow").cloned().unwrap_or(Value::Null);
        let asked: Workflow =
            serde_json::from_value(asked).map_err(|error| refused(error.to_string()))?;
        asked.check().map_err(refused)?;
        if !asked.reviewers.is_empty() {
            let known = self.families().map_err(refused)?;
            if let Some(other) = asked.reviewers.iter().find(|name| !known.contains(name)) {
                return Err(refused(format!(
                    "Etabli has no reviewer of family {other}: {}",
                    known.join(", ")
                )));
            }
        }
        let before = self.workflow_text(project)?;
        if before.as_deref().map(sha256_hex) != revision {
            return Err(refused(format!(
                "the line of {project} changed since it was read: read it again"
            )));
        }
        let links = |path: &std::path::Path| {
            std::fs::symlink_metadata(path).is_ok_and(|stat| stat.file_type().is_symlink())
        };
        if let Some(link) = [self.lines.as_path(), &path]
            .into_iter()
            .find(|path| links(path))
        {
            return Err(refused(format!(
                "{} is a symbolic link; change it where it points",
                link.display()
            )));
        }
        let text =
            serde_json::to_string_pretty(&asked).map_err(|error| refused(error.to_string()))?;
        replace_file(&path, &format!("{text}\n"))?;
        (self.log)(&format!("orders: the owner changed the line of {project}"));
        Ok(())
    }
}
