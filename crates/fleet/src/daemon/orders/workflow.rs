//! What a project adds to the line of its orders. It can ask for more than
//! Etabli's recipe, never for less (ADR 0056). An order keeps what it started with.

use super::{Evidence, Orders, WAKES, asked};
use crate::daemon::asks::{Params, optional_text, record, text};
use crate::daemon::config_files::replace_file;
use crate::daemon::projects::{fs_error, only};
use crate::daemon::socket::{CallError, CallResult};
use crate::json::sha256_hex_of;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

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
const MAX_DISMISSED: usize = 100;
const MAX_NAME_CHARS: usize = 64;
pub(super) const MAX_LINE_CHARS: usize = 300;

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
    /// What Fleet proposed and the owner does not want. No order keeps it.
    pub dismissed: Vec<String>,
}

/// What a project adds, and the file that says it.
struct Own {
    path: PathBuf,
    /// Of the bytes of the file, which one byte changes.
    revision: Option<String>,
    added: Result<Workflow, String>,
}

fn is_name(text: &str) -> bool {
    let known = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    (1..=32).contains(&text.len()) && text.chars().all(known)
}

/// Asks a Threat review of each version, whatever its agent says of it.
pub(super) fn ask_threat(evidence: &mut Vec<Evidence>) {
    match evidence.iter_mut().find(|one| one.name == THREAT) {
        Some(threat) => {
            threat.when = None;
            threat.each = true;
        }
        None => evidence.push(Evidence {
            name: THREAT.into(),
            from: "reviewer".into(),
            when: None,
            ask: None,
            each: true,
        }),
    }
}

/// One line of text a person wrote.
pub(super) fn is_line(text: &str, most: usize) -> bool {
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
    pub(super) fn capacity(&self) -> Value {
        let room = |used: usize, max: usize| json!({"used":used,"max":max});
        json!({
            "guidance":room(self.guidance.len(),MAX_GUIDANCE),
            "steps":room(self.steps.len(),MAX_STEPS),
            "reviewers":room(self.reviewers.len(),MAX_REVIEWERS),
            "keep":room(self.keep.len(),MAX_KEEP),
            "dismissed":room(self.dismissed.len(),MAX_DISMISSED),
        })
    }

    pub(super) fn check(&self) -> Result<(), String> {
        fn all(list: &[String]) -> Vec<&str> {
            list.iter().map(String::as_str).collect()
        }
        at_most("keep", &all(&self.keep), MAX_KEEP)?;
        at_most("reviewers", &all(&self.reviewers), MAX_REVIEWERS)?;
        at_most("guidance", &all(&self.guidance), MAX_GUIDANCE)?;
        at_most("dismissed", &all(&self.dismissed), MAX_DISMISSED)?;
        if !self.dismissed.iter().all(|id| is_line(id, MAX_LINE_CHARS)) {
            return Err("dismissed takes the names of proposals".into());
        }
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
            each: true,
        });
        evidence.splice(at..at, steps);
        if self.threat_always {
            ask_threat(evidence);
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
        let mut kept = Map::new();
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
            kept.insert(step.name.clone(), json!(text));
        }
        Ok(Value::Object(kept))
    }

    /// What the agent of an order is told of it.
    pub fn told(&self) -> Vec<String> {
        let mut told = Vec::new();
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
    let workflow = Workflow {
        dismissed: Vec::new(),
        ..workflow.clone()
    };
    if workflow == Workflow::default() {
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

    /// What a project adds, as its file says it. Only an absent file asks nothing.
    fn own(&self, project: &str) -> CallResult<Own> {
        let path = self.workflow_path(project)?;
        let broken = |path: &Path| path.is_symlink() && !path.exists();
        let read = match std::fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                let gone = self.lines.parent().is_some_and(|config| !config.is_dir());
                if gone || broken(&path) || broken(&self.lines) {
                    let why = if gone {
                        "the configuration folder is missing"
                    } else {
                        "it is a link to nothing"
                    };
                    let added = Err(why.into());
                    return Ok(Own {
                        path,
                        revision: None,
                        added,
                    });
                }
                None
            }
            Err(error) => return Err(fs_error(&error, "open", &path)),
        };
        let revision = read.as_deref().map(sha256_hex_of);
        let added = match read {
            None => Ok(Workflow::default()),
            Some(bytes) if bytes.len() > MAX_FILE_BYTES => {
                Err(format!("it is over {MAX_FILE_BYTES} bytes"))
            }
            Some(bytes) => String::from_utf8(bytes)
                .map_err(|_| "it is not UTF-8".to_string())
                .and_then(|text| Workflow::parse(&text)),
        };
        Ok(Own {
            path,
            revision,
            added,
        })
    }

    /// Etabli's recipe of now with what the project adds to it, as an order that
    /// starts keeps it.
    pub(super) fn recipe_of(&self, project: &str) -> CallResult<String> {
        let recipe = self.installed_recipe("order start")?;
        let own = self.own(project)?;
        let pinned = own.added.and_then(|added| {
            self.reviewers_exist(&added)?;
            pinned(recipe, &added)
        });
        pinned.map_err(|why| {
            CallError::Refused(format!(
                "order start refused: {} cannot be used: {why}",
                own.path.display()
            ))
        })
    }

    /// How many changes of its line Fleet proposes to the owner of a project.
    pub(super) fn proposed(&self, project: &str) -> CallResult<(usize, usize)> {
        // A file that cannot be read says so on the line of its project.
        let Ok(Own {
            added: Ok(line), ..
        }) = self.own(project)
        else {
            return Ok((0, 0));
        };
        let (lessons, _, health) = self.lessons(project, &line)?;
        Ok((
            lessons.as_array().map_or(0, Vec::len),
            health["blockedCount"].as_u64().unwrap_or(0) as usize,
        ))
    }

    /// The families that can review.
    fn families(&self) -> Result<Vec<String>, String> {
        let policy = self.installed("adversary-model-policy.json")?;
        let pool = policy["frontier_pool"].as_array().into_iter().flatten();
        let named = pool.filter_map(|one| one["family"].as_str());
        Ok(named.map(str::to_string).collect())
    }

    /// Refuses a reviewer Etabli does not have.
    fn reviewers_exist(&self, asked: &Workflow) -> Result<(), String> {
        if asked.reviewers.is_empty() {
            return Ok(());
        }
        let known = self.families()?;
        match asked.reviewers.iter().find(|name| !known.contains(name)) {
            Some(other) => Err(format!(
                "Etabli has no reviewer of family {other}: {}",
                known.join(", ")
            )),
            None => Ok(()),
        }
    }

    /// The line of a project: Etabli's part, which stays, and its own.
    pub fn workflow(&self, params: Option<&Value>) -> CallResult<Value> {
        let fields = record(params)?;
        only(&fields, &["project"], READ)?;
        self.line_of(&text(&fields, "project")?, None)
    }

    /// With the reserved names that `task` writes as a path, when a request is given.
    fn line_of(&self, project: &str, task: Option<&str>) -> CallResult<Value> {
        let own = self.own(project)?;
        let recipe = self.installed_recipe("order workflow")?;
        let base = asked(&recipe).map_err(CallError::other)?;
        let (lessons, effects, health) = match &own.added {
            Ok(line) => self.lessons(project, line)?,
            Err(_) => (json!([]), json!([]), Value::Null),
        };
        let families = self.families();
        let unknown = own.added.as_ref().ok();
        let unknown = unknown.and_then(|added| self.reviewers_exist(added).err());
        let problem = own.added.as_ref().err().cloned().or(unknown);
        let mut added = own.added.unwrap_or_default();
        // Saving what is shown mends the file, unless Etabli could not be read.
        if let Ok(families) = &families {
            added.reviewers.retain(|name| families.contains(name));
        }
        let mut line = json!({
            "version": 1,
            "project": project,
            "lessons": lessons,
            "effects": effects,
            "health":health,
            "file": own.path.display().to_string(),
            "revision": own.revision,
            "problem": problem,
            "workflow": added,
            "recipe": { "evidence": base.evidence, "keep": base.floors.reserved, "open": base.floors.open, "wakes": WAKES },
            "families": families.unwrap_or_default(),
        });
        if let Some(task) = task {
            line["named"] = json!(base.floors.keeping(&added.keep).named(task));
        }
        Ok(line)
    }

    /// The line of a project for a window, which may send it back changed. A refusal
    /// comes with the line as it is.
    pub fn window_line(&self, params: Option<&Value>) -> CallResult<Value> {
        let fields = record(params)?;
        only(
            &fields,
            &["project", "revision", "task", "workflow"],
            WINDOW,
        )?;
        let project = text(&fields, "project")?;
        let task = optional_text(&fields, "task")?;
        // A window takes an error `refused` for a lost right.
        let shown = || {
            let line = self.line_of(&project, task.as_deref());
            line.map_err(|error| match error {
                CallError::Refused(why) => CallError::Other(why),
                other => other,
            })
        };
        // What cannot be shown is not written either.
        shown()?;
        let refused = if fields.contains_key("workflow") {
            match self.set_workflow(&project, &fields) {
                Ok(()) => None,
                Err(CallError::Storage(error)) => return Err(error.into()),
                Err(error) => Some(error.message().to_string()),
            }
        } else {
            None
        };
        let mut shown = shown()?;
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
        // A part left out would be taken for a part to erase.
        let whole = json!(Workflow::default());
        let left_out = whole.as_object().into_iter().flatten();
        if let Some((part, _)) = left_out
            .into_iter()
            .find(|(part, _)| asked.get(part).is_none())
        {
            return Err(refused(format!("send the whole line: it has no {part}")));
        }
        let asked: Workflow =
            serde_json::from_value(asked).map_err(|error| refused(error.to_string()))?;
        asked.check().map_err(refused)?;
        self.reviewers_exist(&asked).map_err(refused)?;
        if self.own(project)?.revision != revision {
            return Err(refused(format!(
                "the line of {project} changed since it was read: read it again"
            )));
        }
        if let Some(link) = [self.lines.as_path(), &path]
            .into_iter()
            .find(|path| path.is_symlink())
        {
            return Err(refused(format!(
                "{} is a symbolic link; change it where it points",
                link.display()
            )));
        }
        let text =
            serde_json::to_string_pretty(&asked).map_err(|error| refused(error.to_string()))?;
        if text.len() >= MAX_FILE_BYTES {
            return Err(refused(format!("it is over {MAX_FILE_BYTES} bytes")));
        }
        replace_file(&path, &format!("{text}\n"))?;
        (self.log)(&format!("orders: the owner changed the line of {project}"));
        Ok(())
    }
}
