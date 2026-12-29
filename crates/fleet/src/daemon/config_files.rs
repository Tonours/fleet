//! Reading, replacing and removing configuration files, directly for the owner
//! or as a proposal.

mod schedule;

use super::asks::{MAX_ASK_BYTES, Params, bytes_between, record, text};
use super::exchange::{INTERLOCUTOR, actor, actor_session, owner_or_pane};
use super::projects::{fs_error, only};
use super::proposals::CONFIG_TOOL;
use super::socket::{CallError, CallResult};
use crate::config::checks::{check_start, check_start_in};
use crate::config::load::Overlay;
use crate::config::schema::FleetConfig;
use crate::json::sha256_hex;
use crate::peer::caller::Caller;
use crate::storage::db::Storage;
use crate::time::{iso_string, now_ms};
use crate::tools::registry::ToolRegistry;
use regex::Regex;
use serde_json::{Value, json};
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::LazyLock;

static FILE: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant, valid by construction.
    Regex::new(r"^(?:fleet\.toml|(agents|projects|automations)/([a-z][a-z0-9-]{0,63})\.md)$")
        .expect("valid pattern")
});

pub struct ConfigChange {
    pub file: String,
    pub content: Option<String>,
    pub base: Option<String>,
    pub diff: String,
    /// A specialist's definition: only the owner decides it (ADR 0024).
    pub owner: bool,
}

impl ConfigChange {
    pub fn to_value(&self) -> Value {
        let mut value = json!({
            "file": self.file,
            "content": self.content,
            "base": self.base,
            "diff": self.diff,
        });
        if self.owner {
            value["owner"] = json!(true);
        }
        value
    }
}

pub type ProposeConfig = Rc<dyn Fn(&str, &ConfigChange, &str) -> CallResult<Value>>;

pub struct ConfigFilesOptions {
    pub config_dir: PathBuf,
    pub registry: Rc<ToolRegistry>,
    pub storage: Rc<Storage>,
    pub propose: ProposeConfig,
    pub restart: Rc<dyn Fn() -> String>,
    pub log: Rc<dyn Fn(&str)>,
}

pub struct ConfigFiles {
    options: ConfigFilesOptions,
}

struct Target {
    file: String,
    folder: Option<String>,
    name: Option<String>,
}

fn target_of(input: &Params) -> CallResult<Target> {
    parse_target(text(input, "file")?)
}

fn parse_target(file: String) -> CallResult<Target> {
    let Some(found) = FILE.captures(&file) else {
        return Err(CallError::range(
            "file must be fleet.toml, agents/<name>.md, projects/<slug>.md or automations/<name>.md",
        ));
    };
    let folder = found.get(1).map(|part| part.as_str().to_string());
    let name = found.get(2).map(|part| part.as_str().to_string());
    Ok(Target { file, folder, name })
}

fn content_of(input: &Params) -> CallResult<String> {
    let content = text(input, "content")?;
    validate_content(&content)?;
    Ok(content)
}

fn validate_content(content: &str) -> CallResult<()> {
    bytes_between(content, MAX_ASK_BYTES, "content")?;
    if content.contains('\0') {
        return Err(CallError::range("content has a NUL byte"));
    }
    Ok(())
}

pub struct Diff {
    pub diff: String,
    pub removed: usize,
    pub added: usize,
}

pub fn diff_of(before: Option<&str>, after: Option<&str>) -> Diff {
    let old: Vec<&str> = before.map_or_else(Vec::new, |text| text.split('\n').collect());
    let next: Vec<&str> = after.map_or_else(Vec::new, |text| text.split('\n').collect());
    let mut start = 0;
    while start < old.len() && start < next.len() && old[start] == next[start] {
        start += 1;
    }
    let mut end = 0;
    while end < old.len() - start
        && end < next.len() - start
        && old[old.len() - 1 - end] == next[next.len() - 1 - end]
    {
        end += 1;
    }
    let removed = &old[start..old.len() - end];
    let added = &next[start..next.len() - end];
    let lines: Vec<String> = removed
        .iter()
        .map(|line| format!("-{line}"))
        .chain(added.iter().map(|line| format!("+{line}")))
        .collect();
    Diff {
        diff: lines.join("\n"),
        removed: removed.len(),
        added: added.len(),
    }
}

#[derive(PartialEq, Eq)]
enum Kind {
    Link,
    File,
    Other,
    Absent,
}

pub fn create_config_files(options: ConfigFilesOptions) -> ConfigFiles {
    ConfigFiles { options }
}

/// Writes a whole file at once: a reader sees the old text or the new one.
pub(super) fn replace_file(path: &std::path::Path, content: &str) -> CallResult<()> {
    let folder = path.parent().map_or_else(PathBuf::new, PathBuf::from);
    fs::create_dir_all(&folder).map_err(|error| fs_error(&error, "mkdir", &folder))?;
    let mode = fs::metadata(path).map_or(0o644, |stat| stat.mode() & 0o777);
    let base = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temp = folder.join(format!(".{base}.{}.tmp", std::process::id()));
    let _ = fs::remove_file(&temp);
    let written = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&temp)
            .map_err(|error| fs_error(&error, "open", &temp))?;
        file.write_all(content.as_bytes())
            .map_err(|error| fs_error(&error, "write", &temp))?;
        fs::rename(&temp, path).map_err(|error| fs_error(&error, "rename", path))
    })();
    let _ = fs::remove_file(&temp);
    written
}

impl ConfigFiles {
    fn path_of(&self, file: &str) -> PathBuf {
        self.options.config_dir.join(file)
    }

    fn current(&self, file: &str) -> CallResult<Option<String>> {
        let path = self.path_of(file);
        match fs::read(&path) {
            Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(fs_error(&error, "open", &path)),
        }
    }

    fn kind_of(&self, path: &std::path::Path) -> CallResult<Kind> {
        match fs::symlink_metadata(path) {
            Ok(stat) => Ok(if stat.file_type().is_symlink() {
                Kind::Link
            } else if stat.is_file() {
                Kind::File
            } else {
                Kind::Other
            }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Kind::Absent),
            Err(error) if error.raw_os_error() == Some(libc::ENOTDIR) => Ok(Kind::Other),
            Err(error) => Err(fs_error(&error, "lstat", path)),
        }
    }

    fn writable(&self, target: &Target) -> CallResult<()> {
        if let Some(folder) = &target.folder
            && self.kind_of(&self.path_of(folder))? == Kind::Link
        {
            return Err(CallError::range(format!(
                "{folder} is a symbolic link; change {} where it points",
                target.file
            )));
        }
        match self.kind_of(&self.path_of(&target.file))? {
            Kind::Link => Err(CallError::range(format!(
                "{} is a symbolic link; change it where it points",
                target.file
            ))),
            Kind::Other => Err(CallError::range(format!("{} is not a file", target.file))),
            Kind::File | Kind::Absent => Ok(()),
        }
    }

    fn open_work(&self, agent: &str) -> CallResult<Vec<&'static str>> {
        let storage = &self.options.storage;
        let mut open = Vec::new();
        if storage
            .open_sessions()?
            .iter()
            .any(|record| record.agent.as_deref() == Some(agent))
        {
            open.push("sessions");
        }
        if storage
            .open_ticks()?
            .iter()
            .any(|record| record.tick.agent == agent)
        {
            open.push("ticks");
        }
        if !storage.open_asks(Some(&[agent.to_string()]), 1)?.is_empty() {
            open.push("asks");
        }
        let queued = storage.decision_queue(None, 9_007_199_254_740_991)?;
        let executable = storage.executable_proposals()?;
        if queued
            .iter()
            .chain(executable.iter())
            .any(|record| record.agent == agent)
        {
            open.push("proposals");
        }
        Ok(open)
    }

    fn removable(&self, target: &Target, before: Option<&str>) -> CallResult<()> {
        let (Some(folder), Some(name)) = (&target.folder, &target.name) else {
            return Err(CallError::range(
                "only a project, agent or automation file can be removed",
            ));
        };
        if before.is_none() {
            return Err(CallError::range(format!("{} does not exist", target.file)));
        }
        if folder == "automations" {
            return Ok(());
        }
        let storage = &self.options.storage;
        let now = iso_string(now_ms());
        storage.expire_proposals(&now)?;
        storage.expire_asks(&now)?;
        if folder == "agents" {
            let open = self.open_work(name)?;
            if !open.is_empty() {
                return Err(CallError::range(format!(
                    "agent {name} has open {}; finish them first",
                    open.join(", ")
                )));
            }
            return Ok(());
        }
        if storage.live_threads(Some(name), 1)?.total > 0 {
            return Err(CallError::range(format!(
                "project {name} has live threads; resolve them first"
            )));
        }
        if storage
            .decision_queue(Some(name), 9_007_199_254_740_991)?
            .iter()
            .any(|proposal| proposal.tool != CONFIG_TOOL)
        {
            return Err(CallError::range(format!(
                "project {name} has open proposals; decide them first"
            )));
        }
        Ok(())
    }

    /// The agent `target` defines, when it is an agent file.
    fn agent(target: &Target) -> Option<&str> {
        match (target.folder.as_deref(), target.name.as_deref()) {
            (Some("agents"), Some(name)) => Some(name),
            _ => None,
        }
    }

    /// Whether `target` is the agent file of a specialist in the roster.
    fn roster(&self, target: &Target) -> bool {
        Self::agent(target).is_some_and(|name| self.options.storage.is_specialist(name))
    }

    /// Whether `target` is a specialist's agent file, before or after the change.
    /// A removal reads the files as they are, since the roster may predate them.
    fn definition(&self, target: &Target, after: &FleetConfig) -> bool {
        let Some(name) = Self::agent(target) else {
            return false;
        };
        let declares = |config: &FleetConfig| {
            config
                .agents
                .iter()
                .any(|agent| agent.name == name && agent.specialist.is_some())
        };
        self.options.storage.is_specialist(name)
            || declares(after)
            || (!after.agents.iter().any(|agent| agent.name == name)
                && check_start(&self.options.config_dir, &self.options.registry, None)
                    .map_or(true, |current| declares(&current)))
    }

    /// Whether the files as they are declare `target` a specialist: the roster
    /// may predate them. An unreadable configuration counts as one.
    fn declared_on_disk(&self, target: &Target) -> bool {
        Self::agent(target).is_some_and(|name| {
            check_start(&self.options.config_dir, &self.options.registry, None).map_or(
                true,
                |current| {
                    current
                        .agents
                        .iter()
                        .any(|agent| agent.name == name && agent.specialist.is_some())
                },
            )
        })
    }

    fn allowed(
        &self,
        target: &Target,
        before: Option<&str>,
        content: Option<&str>,
        definition: bool,
    ) -> CallResult<()> {
        let Some(folder) = &target.folder else {
            return Err(CallError::refused(format!(
                "only the owner changes {}",
                target.file
            )));
        };
        if folder == "automations"
            || (folder == "agents" && target.name.as_deref() == Some(INTERLOCUTOR))
        {
            return Err(CallError::refused(format!(
                "only the owner changes {}",
                target.file
            )));
        }
        if folder == "agents" && before.is_some() && content.is_some() && !definition {
            return Err(CallError::refused("only the owner replaces an agent file"));
        }
        Ok(())
    }

    fn checked(
        &self,
        target: &Target,
        before: Option<&str>,
        content: Option<&str>,
    ) -> CallResult<FleetConfig> {
        match content {
            None => self.removable(target, before)?,
            Some(content) if Some(content) == before => {
                return Err(CallError::range(format!(
                    "{} already has this content",
                    target.file
                )));
            }
            Some(_) => {}
        }
        let mut overlay = Overlay::new();
        overlay.insert(target.file.clone(), content.map(str::to_string));
        let config = check_start(
            &self.options.config_dir,
            &self.options.registry,
            Some(&overlay),
        )
        .map_err(CallError::range)?;
        for mode in config.modes.keys() {
            check_start_in(
                &self.options.config_dir,
                &self.options.registry,
                Some(&overlay),
                Some(mode),
            )
            .map_err(|error| CallError::range(format!("under mode {mode}: {error}")))?;
        }
        Ok(config)
    }

    fn write(&self, file: &str, content: Option<&str>) -> CallResult<String> {
        let path = self.path_of(file);
        let Some(content) = content else {
            fs::remove_file(&path).map_err(|error| fs_error(&error, "rm", &path))?;
            return Ok(path.to_string_lossy().into_owned());
        };
        replace_file(&path, content)?;
        Ok(path.to_string_lossy().into_owned())
    }

    fn change(&self, caller: &Caller, target: &Target, content: Option<&str>) -> CallResult<Value> {
        let verb = if content.is_none() { "remove" } else { "put" };
        let by = actor_session(&actor(
            &self.options.storage,
            caller,
            &format!("config {verb}"),
            "changes the configuration",
        )?);
        self.writable(target)?;
        let before = self.current(&target.file)?;
        let mut direct = by == "owner";
        if !direct
            && let Err(refusal) =
                self.allowed(target, before.as_deref(), content, self.roster(target))
        {
            // The chief pane holds the owner's plain files. fleet.toml, its own file and
            // any specialist's definition, before or after the change, carry permissions
            // (`allow`, merge authority) and stay the owner's.
            if target.folder.is_none()
                || target.file == format!("agents/{INTERLOCUTOR}.md")
                || !owner_or_pane(&self.options.storage, caller, "config")?
            {
                return Err(refusal);
            }
            let after = self.checked(target, before.as_deref(), content)?;
            if self.definition(target, &after) || self.declared_on_disk(target) {
                return Err(refusal);
            }
            direct = true;
        }
        let after = self.checked(target, before.as_deref(), content)?;
        let definition = self.definition(target, &after);
        if direct {
            self.write(&target.file, content)?;
            if by != "owner" {
                let short = |text: Option<&str>| {
                    text.map_or_else(|| "removed".to_string(), |t| sha256_hex(t)[..8].to_string())
                };
                (self.options.log)(&format!(
                    "config: {} written by {INTERLOCUTOR} ({by}): sha256 {}..{}",
                    target.file,
                    short(before.as_deref()),
                    short(content)
                ));
            }
            return Ok(json!({
                "file": target.file,
                "restart": (self.options.restart)(),
            }));
        }
        let Diff {
            diff,
            removed,
            added,
        } = diff_of(before.as_deref(), content);
        let action = match (content, &before) {
            (None, _) => "remove",
            (Some(_), None) => "add",
            (Some(_), Some(_)) => "replace",
        };
        let change = ConfigChange {
            file: target.file.clone(),
            content: content.map(str::to_string),
            base: before.as_deref().map(sha256_hex),
            diff,
            owner: definition,
        };
        (self.options.propose)(
            &by,
            &change,
            &format!("{action} {} · -{removed} +{added} lines", target.file),
        )
    }

    fn schedule_source(&self, source: &schedule::Source<'_>) -> CallResult<(Target, String)> {
        let target = match source {
            schedule::Source::Agent { name, .. } => Target {
                file: source.file(),
                folder: Some("agents".into()),
                name: Some((*name).into()),
            },
            schedule::Source::Recap => parse_target(source.file())?,
        };
        self.writable(&target)?;
        let path = self.path_of(&target.file);
        // Lossy UTF-8 decoding would change untouched bytes and the revision.
        let file = fs::File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path)
            .map_err(|error| fs_error(&error, "open", &path))?;
        let meta = file
            .metadata()
            .map_err(|error| fs_error(&error, "stat", &path))?;
        if !meta.is_file() || meta.len() > MAX_ASK_BYTES as u64 {
            return Err(CallError::range(
                "Schedule source must be a regular file of at most 128 KiB.",
            ));
        }
        let mut content = String::new();
        file.take(MAX_ASK_BYTES as u64 + 1)
            .read_to_string(&mut content)
            .map_err(|error| fs_error(&error, "read", &path))?;
        validate_content(&content)?;
        Ok((target, content))
    }

    /// Both revision and fields come from the same read, including while restart is pending.
    pub fn schedule_editor(&self, id: &str) -> CallResult<Value> {
        let source = schedule::Source::resolve(id)?;
        let (_, content) = self.schedule_source(&source)?;
        Ok(json!({"revision":sha256_hex(&content), "fields":source.fields(&content)?}))
    }

    pub fn edit_schedule(&self, caller: &Caller, params: Option<&Value>) -> CallResult<Value> {
        if !matches!(caller, Caller::Owner) {
            return Err(CallError::refused("only the owner edits schedules"));
        }
        let input = record(params)?;
        only(&input, &["id", "revision", "changes"], "schedule-edit")?;
        let id = text(&input, "id")?;
        let source = schedule::Source::resolve(&id)?;
        let revision = text(&input, "revision")?;
        let changes = input
            .get("changes")
            .and_then(Value::as_object)
            .ok_or_else(|| CallError::range("changes must be an object"))?;
        // Synchronous daemon handlers serialize read, compare, validation and replacement.
        let (target, before) = self.schedule_source(&source)?;
        if sha256_hex(&before) != revision {
            return Err(CallError::ScheduleConflict);
        }
        let content = source.patch(&before, changes)?;
        if content == before {
            return Ok(json!({"status":"unchanged", "revision":revision}));
        }
        validate_content(&content)?;
        self.checked(&target, Some(&before), Some(&content))?;
        if self.schedule_source(&source)?.1 != before {
            return Err(CallError::ScheduleConflict);
        }
        self.write(&target.file, Some(&content))?;
        let restart = (self.options.restart)();
        let status = if restart == "restarting" {
            "restarting"
        } else {
            "restart-pending"
        };
        Ok(json!({"status":status, "restart":restart, "revision":sha256_hex(&content)}))
    }

    pub fn show(&self, params: Option<&Value>) -> CallResult<Value> {
        let input = record(params)?;
        only(&input, &["file"], "config-show")?;
        let Target { file, .. } = target_of(&input)?;
        let content = self.current(&file)?;
        Ok(json!({ "file": file, "content": content }))
    }

    pub fn put(&self, caller: &Caller, params: Option<&Value>) -> CallResult<Value> {
        let input = record(params)?;
        only(&input, &["file", "content"], "config-put")?;
        let target = target_of(&input)?;
        let content = content_of(&input)?;
        self.change(caller, &target, Some(&content))
    }

    pub fn remove(&self, caller: &Caller, params: Option<&Value>) -> CallResult<Value> {
        let input = record(params)?;
        only(&input, &["file"], "config-remove")?;
        self.change(caller, &target_of(&input)?, None)
    }

    pub fn apply(&self, args: &Value) -> CallResult<String> {
        let input = record(Some(args))?;
        only(
            &input,
            &["file", "content", "base", "diff", "owner"],
            CONFIG_TOOL,
        )?;
        let owner = input.get("owner") == Some(&Value::Bool(true));
        let target = target_of(&input)?;
        let content = if input.get("content") == Some(&Value::Null) {
            None
        } else {
            Some(content_of(&input)?)
        };
        self.writable(&target)?;
        let before = self.current(&target.file)?;
        if before == content {
            return Ok(self.path_of(&target.file).to_string_lossy().into_owned());
        }
        let base = before.as_deref().map(sha256_hex);
        let given = match input.get("base") {
            Some(Value::String(text)) => Some(Some(text.clone())),
            Some(Value::Null) => Some(None),
            _ => None,
        };
        if given != Some(base) {
            return Err(CallError::range(format!(
                "{} changed since the proposal; propose it again",
                target.file
            )));
        }
        let expected = diff_of(before.as_deref(), content.as_deref()).diff;
        if input.get("diff") != Some(&Value::String(expected)) {
            return Err(CallError::range(
                "the proposal's diff does not match its content",
            ));
        }
        self.allowed(&target, before.as_deref(), content.as_deref(), owner)?;
        let after = self.checked(&target, before.as_deref(), content.as_deref())?;
        if self.definition(&target, &after) && !owner {
            return Err(CallError::range(format!(
                "{} is a specialist's definition now; propose it again",
                target.file
            )));
        }
        self.write(&target.file, content.as_deref())
    }
}
