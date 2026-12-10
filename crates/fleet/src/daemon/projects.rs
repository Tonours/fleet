//! Adding a project file, directly for the owner or as a proposal for the
//! interlocutor.
//!
//! Difference: the frontmatter is written by `serde_yaml_ng`, so its layout
//! (indentation of lists, quoting) differs from the `yaml` package's while
//! reading back to the same values, which `content` checks.

use super::asks::{MAX_ASK_BYTES, Params, bytes_between, optional_text, record, text};
use super::exchange::{actor, actor_session};
use super::socket::{CallError, CallResult};
use crate::board::render::clean;
use crate::config::load::check_project;
use crate::config::schema::{
    Binaries, HARNESS_KINDS, HarnessKind, HarnessProfile, MAX_CONTEXT_LIMIT, MIN_CONTEXT_LIMIT,
    harness_value, is_name, js_trim,
};
use crate::peer::caller::Caller;
use crate::storage::db::Storage;
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

const MAX_SLUG: usize = 30;
const MAX_GOAL: usize = 200;
const MAX_REPOS: usize = 32;
const MAX_HARNESS_ARGS: usize = 64;
const MAX_MODEL: usize = 100;
const MAX_HARNESS_ARG: usize = 500;
const MAX_SUMMARY: usize = 200;
const KEYS: [&str; 6] = [
    "slug",
    "goal",
    "dir",
    "repos",
    "threadHarness",
    "instructions",
];
const HARNESS_KEYS: [&str; 4] = ["kind", "model", "args", "contextLimit"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectArgs {
    pub slug: String,
    pub goal: String,
    pub dir: String,
    pub repos: Vec<String>,
    pub thread_harness: HarnessProfile,
    pub instructions: String,
}

impl ProjectArgs {
    pub fn to_value(&self) -> Value {
        json!({
            "slug": self.slug,
            "goal": self.goal,
            "dir": self.dir,
            "repos": self.repos,
            "threadHarness": harness_value(&self.thread_harness),
            "instructions": self.instructions,
        })
    }
}

pub type ProposeProject = Rc<dyn Fn(&str, &ProjectArgs, &str) -> CallResult<Value>>;

pub struct ProjectsOptions {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub binaries: Binaries,
    pub storage: Rc<Storage>,
    pub propose: ProposeProject,
    pub restart: Rc<dyn Fn() -> String>,
}

pub struct Projects {
    options: ProjectsOptions,
}

/// `only`: the keys of `input` must be among `keys`.
pub fn only(input: &Params, keys: &[&str], what: &str) -> CallResult<()> {
    if input.keys().any(|key| !keys.contains(&key.as_str())) {
        let names = match keys.split_last() {
            Some((last, head)) if !head.is_empty() => format!("{} and {last}", head.join(", ")),
            _ => keys.join(""),
        };
        return Err(CallError::other(format!("{what} takes only {names}")));
    }
    Ok(())
}

fn strings(value: Option<&Value>, what: &str, max: usize) -> CallResult<Vec<String>> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let entries = match value {
        Value::Array(entries) if entries.iter().all(Value::is_string) => entries,
        _ => {
            return Err(CallError::other(format!(
                "{what} must be an array of strings"
            )));
        }
    };
    if entries.len() > max {
        return Err(CallError::range(format!(
            "{what} has at most {max} entries"
        )));
    }
    Ok(entries
        .iter()
        .filter_map(|entry| entry.as_str().map(str::to_string))
        .collect())
}

/// `resolve(value)` of an absolute path: `.`, `..` and repeated or trailing
/// slashes folded.
fn resolved(value: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in value.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    format!("/{}", parts.join("/"))
}

fn path(value: String, what: &str) -> CallResult<String> {
    if !value.starts_with('/') || resolved(&value) != value {
        return Err(CallError::range(format!(
            "{what} must be an absolute normalized path: {value}"
        )));
    }
    Ok(value)
}

fn harness_of(value: Option<&Value>) -> CallResult<HarnessProfile> {
    let input = record(value)?;
    only(&input, &HARNESS_KEYS, "threadHarness")?;
    let kind = text(&input, "kind")?;
    let Some(kind) = HARNESS_KINDS
        .iter()
        .copied()
        .find(|known: &HarnessKind| known.as_str() == kind)
    else {
        let names: Vec<&str> = HARNESS_KINDS.iter().map(|kind| kind.as_str()).collect();
        return Err(CallError::range(format!(
            "threadHarness.kind must be one of {}",
            names.join(", ")
        )));
    };
    let model = optional_text(&input, "model")?;
    if let Some(model) = &model
        && (model.is_empty() || model.chars().count() > MAX_MODEL)
    {
        return Err(CallError::range(format!(
            "threadHarness.model must be 1 to {MAX_MODEL} characters"
        )));
    }
    let args = match input.get("args") {
        None => None,
        Some(args) => Some(strings(Some(args), "threadHarness.args", MAX_HARNESS_ARGS)?),
    };
    if args
        .as_ref()
        .is_some_and(|args| args.iter().any(|arg| arg.chars().count() > MAX_HARNESS_ARG))
    {
        return Err(CallError::range(format!(
            "threadHarness.args must each be at most {MAX_HARNESS_ARG} characters"
        )));
    }
    let context_limit = match input.get("contextLimit") {
        None => None,
        Some(value) => {
            let parsed = value.as_u64().or_else(|| {
                value
                    .as_f64()
                    .filter(|f| {
                        f.is_finite()
                            && f.fract() == 0.0
                            && *f >= 0.0
                            && *f <= MAX_CONTEXT_LIMIT as f64
                    })
                    .map(|f| f as u64)
            });
            let Some(n) = parsed else {
                return Err(CallError::range(format!(
                    "threadHarness.contextLimit must be an integer from {MIN_CONTEXT_LIMIT} to {MAX_CONTEXT_LIMIT}"
                )));
            };
            if !(MIN_CONTEXT_LIMIT..=MAX_CONTEXT_LIMIT).contains(&n) {
                return Err(CallError::range(format!(
                    "threadHarness.contextLimit must be an integer from {MIN_CONTEXT_LIMIT} to {MAX_CONTEXT_LIMIT}"
                )));
            }
            Some(n)
        }
    };
    Ok(HarnessProfile {
        kind,
        model,
        args,
        context_limit,
    })
}

fn parse(params: Option<&Value>, data_dir: &Path) -> CallResult<ProjectArgs> {
    let input = record(params)?;
    only(&input, &KEYS, "project-add")?;
    let slug = text(&input, "slug")?;
    if !is_name(&slug) || slug.len() > MAX_SLUG {
        return Err(CallError::range(format!(
            "slug must match [a-z][a-z0-9-]* in {MAX_SLUG} characters"
        )));
    }
    let goal = js_trim(&text(&input, "goal")?).to_string();
    let goal_length = goal.chars().count();
    if !(1..=MAX_GOAL).contains(&goal_length) || goal.chars().any(char::is_control) {
        return Err(CallError::range(format!(
            "goal must be one line of 1 to {MAX_GOAL} characters without control characters"
        )));
    }
    let instructions = js_trim(&text(&input, "instructions")?).to_string();
    bytes_between(&instructions, MAX_ASK_BYTES, "instructions")?;
    let dir = path(
        match optional_text(&input, "dir")? {
            Some(dir) => dir,
            None => data_dir
                .join("projects")
                .join(&slug)
                .to_string_lossy()
                .into_owned(),
        },
        "dir",
    )?;
    let repos = strings(input.get("repos"), "repos", MAX_REPOS)?
        .into_iter()
        .map(|repo| path(repo, "repos"))
        .collect::<CallResult<Vec<String>>>()?;
    let mut unique = repos.clone();
    unique.sort();
    unique.dedup();
    if unique.len() != repos.len() {
        return Err(CallError::range("repos must not repeat a path"));
    }
    Ok(ProjectArgs {
        slug,
        goal,
        dir,
        repos,
        thread_harness: harness_of(input.get("threadHarness"))?,
        instructions,
    })
}

pub fn project_summary(args: &ProjectArgs) -> String {
    let profile = &args.thread_harness;
    let kind = profile.kind.as_str();
    let args_text = match &profile.args {
        Some(list) if !list.is_empty() => list.join(" "),
        _ => "none".to_string(),
    };
    let mut parts = vec![
        format!("add project {}", args.slug),
        profile
            .model
            .as_ref()
            .map_or_else(|| kind.to_string(), |model| format!("{kind} {model}")),
        format!(
            "{} {}",
            args.repos.len(),
            if args.repos.len() == 1 {
                "repo"
            } else {
                "repos"
            }
        ),
    ];
    if let Some(limit) = profile.context_limit {
        parts.push(format!("contextLimit {limit}"));
    }
    parts.push(format!("args {args_text}"));
    parts.push(format!("dir {}", args.dir));
    let line = clean(&parts.join(" · "));
    let chars: Vec<char> = line.chars().collect();
    if chars.len() > MAX_SUMMARY {
        format!("{}…", chars[..MAX_SUMMARY - 1].iter().collect::<String>())
    } else {
        line
    }
}

fn file_of(slug: &str) -> String {
    format!("projects/{slug}.md")
}

impl Projects {
    fn folder(&self) -> PathBuf {
        self.options.config_dir.join("projects")
    }

    fn rendered(&self, args: &ProjectArgs) -> CallResult<String> {
        let slug = &args.slug;
        if self.folder().join(format!("{slug}.md")).exists() {
            return Err(CallError::range(format!(
                "{} already exists",
                file_of(slug)
            )));
        }
        self.content(args)
    }

    fn content(&self, args: &ProjectArgs) -> CallResult<String> {
        let slug = &args.slug;
        let frontmatter = json!({
            "goal": args.goal,
            "dir": args.dir,
            "repos": args.repos,
            "threadHarness": harness_value(&args.thread_harness),
        });
        let yaml = serde_yaml_ng::to_string(&frontmatter)
            .map_err(|error| CallError::other(error.to_string()))?;
        let content = format!("---\n{yaml}---\n{}\n", args.instructions);
        let project = check_project(slug, &content, &self.options.binaries)
            .map_err(|errors| CallError::range(errors.join("\n")))?;
        let same = project.goal == args.goal
            && project.dir == args.dir
            && project.repos == args.repos
            && project.thread_harness == args.thread_harness
            && project.instructions == args.instructions;
        if !same {
            return Err(CallError::range(format!(
                "{} would not read back as given",
                file_of(slug)
            )));
        }
        Ok(content)
    }

    fn write(&self, args: &ProjectArgs) -> CallResult<String> {
        let content = self.rendered(args)?;
        let folder = self.folder();
        fs::create_dir_all(&folder).map_err(|error| fs_error(&error, "mkdir", &folder))?;
        let target = folder.join(format!("{}.md", args.slug));
        let temp = folder.join(format!(".{}.{}.tmp", args.slug, std::process::id()));
        let written = (|| {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o666)
                .open(&temp)
                .map_err(|error| fs_error(&error, "open", &temp))?;
            file.write_all(content.as_bytes())
                .map_err(|error| fs_error(&error, "write", &temp))?;
            fs::hard_link(&temp, &target).map_err(|error| {
                if error.raw_os_error() == Some(libc::EEXIST) {
                    CallError::range(format!("{} already exists", file_of(&args.slug)))
                } else {
                    fs_error(&error, "link", &target)
                }
            })
        })();
        let _ = fs::remove_file(&temp);
        written?;
        Ok(target.to_string_lossy().into_owned())
    }

    pub fn add(&self, caller: &Caller, params: Option<&Value>) -> CallResult<Value> {
        let by = actor_session(&actor(
            &self.options.storage,
            caller,
            "project add",
            "adds a project",
        )?);
        let args = parse(params, &self.options.data_dir)?;
        if by != "owner" {
            self.rendered(&args)?;
            return (self.options.propose)(&by, &args, &project_summary(&args));
        }
        let file = self.write(&args)?;
        Ok(json!({
            "project": args.slug,
            "file": file,
            "restart": (self.options.restart)(),
        }))
    }

    pub fn apply(&self, args: &Value) -> CallResult<String> {
        let args = parse(Some(args), &self.options.data_dir)?;
        let target = self.folder().join(format!("{}.md", args.slug));
        if fs::read_to_string(&target).ok() == Some(self.content(&args)?) {
            return Ok(target.to_string_lossy().into_owned());
        }
        self.write(&args)
    }
}

pub fn fs_error(error: &std::io::Error, syscall: &str, path: &Path) -> CallError {
    CallError::Other(crate::errno::fs_message(
        error,
        syscall,
        &path.to_string_lossy(),
    ))
}

pub fn create_projects(options: ProjectsOptions) -> Projects {
    Projects { options }
}
