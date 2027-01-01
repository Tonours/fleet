//! `fleet-service setup|activate|update|remove`.
//!
//! - The service runs `<root>/bin/fleet-daemon`: a launchd agent on macOS, a
//!   systemd user unit on Linux ([`Manager`]). Setup can add a stable Node
//!   installation to the service PATH for agents that use it.
//! - After it starts the service, `setup` waits (bounded by
//!   [`ServiceOptions::health_ms`]) until the socket answers `status` with a
//!   pid. Otherwise it stops the new service, puts the previous definition
//!   back, starts that one again and fails. A failed start restores the
//!   previous definition the same way.
//! - `FLEET_SERVICE_LABEL` replaces the name of the service. It exists for
//!   tests and rehearsals under a throwaway name. The service gets it in its
//!   environment, so that its own restart and its watchdog stay under it.
//! - `update` activates through `<root>/bin/fleet-service activate`.

use super::agent::{
    ActivationRollback, RollbackStatus, check, due, installed_plist, is_installed, setup_agent,
    sync_watchdog, uses_daemon,
};
pub use super::agent::{remove, setup};
use super::herdr_pack::{ModBackup, install_mod, installed};
pub use super::herdr_pack::{detect, update};
pub use super::launchd::render_plist;
pub use super::manager::{Definition, Manager};
pub use super::systemd::render_unit;
use crate::client::{ClientError, request};
use crate::config::load::load_config_dir;
use crate::config::schema::{ConfiguredHomes, FleetConfig};
use crate::daemon::shows::chief_rules;
use crate::errno;
use crate::harness::run::read_command;
use crate::harness::transcripts::resolve_homes;
use crate::host::alive::alive;
use crate::host::idle::local_idle;
use crate::json::js_stringify;
use crate::paths::{LABEL, default_config_dir, default_data_dir};
use crate::peer::native::{access_x_ok, current_uid};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

pub(super) const COMMAND_TIMEOUT_MS: u64 = 15_000;
pub(crate) const ORIGIN: &str = ".fleet-origin";
const LOCK_STALE_MS: u128 = 600_000;
const STATUS_TIMEOUT_MS: u64 = 3000;
pub(super) const PER_SHELL: &str = "fnm_multishells";
pub(super) const SYSTEM_PATH: [&str; 4] = ["/usr/bin", "/bin", "/usr/sbin", "/sbin"];
const HOMES: [(&str, &str); 3] = [
    ("claude", "CLAUDE_CONFIG_DIR"),
    ("codex", "CODEX_HOME"),
    ("pi", "PI_CODING_AGENT_DIR"),
];

fn agent_harness(tools: &[String]) -> String {
    let allow: Vec<String> = tools.iter().map(|tool| format!("\"{tool}\"")).collect();
    format!(
        "harness: {{ kind: claude, model: sonnet, args: [\"--effort\", \"medium\", \"--permission-mode\", \"default\"] }}\nallow: [{}]",
        allow.join(", ")
    )
}

pub(super) fn agent_files() -> [(&'static str, String); 2] {
    [
        (
            "chief-of-staff.md",
            format!(
                "---\n{}\ncanAsk: [pr-shepherd]\n---\nYou are chief-of-staff, the owner's interlocutor. Keep answers short.\n",
                agent_harness(&chief_rules())
            ),
        ),
        (
            "pr-shepherd.md",
            format!(
                "---\n{}\n---\nYou are pr-shepherd. Answer asks about PR review state from the `reviews` field of `fleet context`, with `fleet answer`.\n",
                agent_harness(&["Bash(fleet:*)".to_string()])
            ),
        ),
    ]
}

/// `SetupError` prints as is; anything else is an unexpected failure that
/// `run_service` prefixes with `fleet setup: `.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceError {
    Setup(String),
    Other(String),
}

impl ServiceError {
    pub fn message(&self) -> &str {
        match self {
            Self::Setup(message) | Self::Other(message) => message,
        }
    }
}

impl fmt::Display for ServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for ServiceError {}

pub(super) type Outcome<T> = Result<T, ServiceError>;

pub(super) fn refuse<T>(message: impl Into<String>) -> Outcome<T> {
    Err(ServiceError::Setup(message.into()))
}

pub(super) fn fs_fail(error: &io::Error, syscall: &str, path: &Path) -> ServiceError {
    ServiceError::Other(errno::fs_message(error, syscall, &path.to_string_lossy()))
}

#[derive(Clone)]
pub struct ServiceOptions {
    pub home: PathBuf,
    pub uid: u32,
    pub env: HashMap<String, String>,
    pub root: PathBuf,
    /// The `node` written to `[binaries] node` (see the module notes).
    pub exec_path: String,
    pub timezone: String,
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub manager: Manager,
    pub git: String,
    pub state_dir: PathBuf,
    pub system_dirs: Vec<String>,
    pub settle_ms: u64,
    /// The label of the service (`FLEET_SERVICE_LABEL`, test and rehearsal only).
    pub label: String,
    /// How long `setup` waits for the new daemon to answer `status`.
    pub health_ms: u64,
    pub out: Rc<dyn Fn(&str)>,
}

impl ServiceOptions {
    pub(super) fn say(&self, line: &str) {
        (self.out)(line);
    }

    pub(super) fn env(&self, name: &str) -> Option<&str> {
        self.env
            .get(name)
            .map(String::as_str)
            .filter(|value| !value.is_empty())
    }
}

pub(super) fn is_executable(path: &Path) -> bool {
    access_x_ok(path) && fs::metadata(path).is_ok_and(|meta| meta.is_file())
}

fn fnm_default_bins(home: &Path, options_env: &HashMap<String, String>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = options_env.get("FNM_DIR").filter(|dir| !dir.is_empty()) {
        dirs.push(PathBuf::from(dir));
    }
    dirs.push(home.join("Library").join("Application Support").join("fnm"));
    dirs.push(home.join(".local").join("share").join("fnm"));
    dirs.into_iter()
        .map(|dir| dir.join("aliases").join("default").join("bin"))
        .collect()
}

pub(super) fn search_dirs(options: &ServiceOptions) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = options
        .env
        .get("PATH")
        .map_or("", String::as_str)
        .split(':')
        .filter(|dir| Path::new(dir).is_absolute() && !dir.contains(PER_SHELL))
        .map(PathBuf::from)
        .collect();
    dirs.push(options.home.join(".local").join("bin"));
    dirs.push(options.home.join("bin"));
    dirs.extend(options.system_dirs.iter().map(PathBuf::from));
    dirs.extend(fnm_default_bins(&options.home, &options.env));
    dirs
}

pub(super) fn find(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    dirs.iter()
        .map(|dir| dir.join(name))
        .find(|path| is_executable(path))
}

pub(super) fn setup_node(options: &ServiceOptions) -> Option<PathBuf> {
    let path = Path::new(&options.exec_path);
    let resolved =
        if options.exec_path.contains(PER_SHELL) || options.exec_path.contains("node-versions") {
            find("node", &fnm_default_bins(&options.home, &options.env))
        } else {
            None
        };
    resolved.or_else(|| {
        (path.is_absolute() && !options.exec_path.contains(PER_SHELL)).then(|| path.to_path_buf())
    })
}

fn quote(value: &str) -> String {
    js_stringify(&Value::String(value.to_string()))
}

pub fn starter_toml(
    timezone: &str,
    binaries: &[(String, String)],
    env: &HashMap<String, String>,
) -> String {
    let homes: Vec<String> = HOMES
        .iter()
        .filter_map(|(name, variable)| {
            let value = env.get(*variable)?;
            (!value.is_empty() && Path::new(value).is_absolute())
                .then(|| format!("{name} = {}", quote(value)))
        })
        .collect();
    let mut lines = vec![format!("timezone = {}", quote(timezone))];
    if !binaries.iter().any(|(name, _)| name == "herdr") {
        lines.push("runtime = \"hc\"".to_string());
    }
    lines.extend([String::new(), "[binaries]".to_string()]);
    lines.extend(
        binaries
            .iter()
            .map(|(name, path)| format!("{name} = {}", quote(path))),
    );
    if !homes.is_empty() {
        lines.push(String::new());
        lines.push("[homes]".to_string());
        lines.extend(homes);
    }
    lines.push(String::new());
    let host = if cfg!(target_os = "macos") {
        "Mac"
    } else {
        "machine"
    };
    lines.push(format!("# On a {host} driven remotely, read the owner's idle time on the laptop too (see docs/configuration.md):"));
    lines.push("# [host]".to_string());
    let local = local_idle();
    let local: Vec<String> = local.iter().map(|part| quote(part)).collect();
    lines.push(format!("# idle = [[{}], [\"/usr/bin/ssh\", \"-o\", \"BatchMode=yes\", \"-o\", \"ConnectTimeout=3\", \"<laptop>\", \"/usr/sbin/ioreg -c IOHIDSystem -d 4\"]]", local.join(", ")));
    lines.push(String::new());
    lines.join("\n")
}

pub(super) fn args(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| (*part).to_string()).collect()
}

/// The pid `status` answers on `socket`: `None` when nothing listens.
pub(super) fn serving_pid(socket: &Path) -> Outcome<Option<Value>> {
    let reply = match request(socket, &json!({ "method": "status" }), STATUS_TIMEOUT_MS) {
        Ok(reply) => reply,
        Err(ClientError::Unreachable(_)) => return Ok(None),
        Err(error) => {
            return refuse(format!(
                "fleet setup: cannot tell whether a daemon serves {}: {error}",
                socket.display()
            ));
        }
    };
    match reply.get("result").and_then(|result| result.get("pid")) {
        Some(pid) if pid.is_number() => Ok(Some(pid.clone())),
        _ => refuse(format!(
            "fleet setup: {} answered status without a pid",
            socket.display()
        )),
    }
}

pub(super) fn write_absent(path: &Path, text: &str, options: &ServiceOptions) -> Outcome<()> {
    if path.exists() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| fs_fail(&error, "mkdir", parent))?;
    }
    {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|error| fs_fail(&error, "open", path))?;
        file.write_all(text.as_bytes())
            .map_err(|error| fs_fail(&error, "write", path))?;
    }
    options.say(&format!("wrote {}", path.display()));
    Ok(())
}

pub(super) fn load(config_dir: &Path) -> Outcome<FleetConfig> {
    load_config_dir(config_dir).map_err(|errors| {
        ServiceError::Setup(format!(
            "fleet setup: the configuration does not load: {}",
            errors.join("; ")
        ))
    })
}

pub(super) fn has_agents(config_dir: &Path) -> bool {
    fs::read_dir(config_dir.join("agents")).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.ends_with(".md")
                && !name.starts_with('.')
                && fs::metadata(entry.path()).is_ok_and(|metadata| metadata.is_file())
        })
    })
}

pub(super) fn write_text(path: &Path, text: &str) -> Outcome<()> {
    fs::write(path, text).map_err(|error| fs_fail(&error, "open", path))
}

fn code_of(error: &io::Error) -> Option<&'static str> {
    errno::code_name(error)
}

fn is_snapshot(name: &str) -> bool {
    name.len() == 40
        && name
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

pub(super) fn snapshot_root(options: &ServiceOptions) -> bool {
    let apps = options.data_dir.join("app");
    let (Some(parent), Some(name)) = (options.root.parent(), options.root.file_name()) else {
        return false;
    };
    apps.exists()
        && fs::canonicalize(&apps).is_ok_and(|real| real == parent)
        && is_snapshot(&name.to_string_lossy())
}

fn replace_link(path: &Path, target: &Path) -> Outcome<()> {
    let parent = path.parent().unwrap_or(Path::new("."));
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let temp = parent.join(format!(".tmp-{}-{name}", std::process::id()));
    let _ = fs::remove_file(&temp);
    symlink(target, &temp).map_err(|error| fs_fail(&error, "symlink", &temp))?;
    fs::rename(&temp, path).map_err(|error| fs_fail(&error, "rename", path))
}

fn holder_of(path: &Path) -> Outcome<Option<i64>> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(fs_fail(&error, "open", path)),
    };
    let holder = text.trim().parse::<i64>().ok();
    let fresh = fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .is_none_or(|age| age.as_millis() < LOCK_STALE_MS);
    Ok(holder.filter(|holder| fresh && alive(*holder)))
}

/// The activation lock; dropping it releases it.
pub(super) struct Lock {
    path: PathBuf,
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub(super) fn lock(data_dir: &Path) -> Outcome<Lock> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(data_dir)
        .map_err(|error| fs_fail(&error, "mkdir", data_dir))?;
    let path = data_dir.join(".activate.lock");
    let pid = std::process::id();
    let mine = data_dir.join(format!(".activate.lock.{pid}"));
    let taken = data_dir.join(format!(".activate.lock.stale-{pid}"));
    write_text(&mine, &format!("{pid}\n"))?;
    let attempt = || -> Outcome<Option<Lock>> {
        for _ in 0..3 {
            match fs::hard_link(&mine, &path) {
                Ok(()) => return Ok(Some(Lock { path: path.clone() })),
                Err(error) if code_of(&error) == Some("EEXIST") => {}
                Err(error) => return Err(fs_fail(&error, "link", &path)),
            }
            match fs::rename(&path, &taken) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(fs_fail(&error, "rename", &path)),
            }
            if let Some(holder) = holder_of(&taken)? {
                let _ = fs::hard_link(&taken, &path);
                let _ = fs::remove_file(&taken);
                return refuse(format!(
                    "fleet activate: another activation runs (pid {holder})"
                ));
            }
            let _ = fs::remove_file(&taken);
        }
        Ok(None)
    };
    let result = attempt();
    let _ = fs::remove_file(&mine);
    match result? {
        Some(lock) => Ok(lock),
        None => refuse(format!("fleet activate: cannot take {}", path.display())),
    }
}

async fn commit_of(options: &ServiceOptions) -> Outcome<String> {
    let root = options.root.to_string_lossy().into_owned();
    let sha = read_command(
        &options.git,
        &args(&["-C", &root, "rev-parse", "HEAD"]),
        COMMAND_TIMEOUT_MS,
        None,
    )
    .await
    .map_err(|error| {
        ServiceError::Setup(format!(
            "fleet activate: cannot read the commit of {root}: {error}"
        ))
    })?
    .trim()
    .to_string();
    if !is_snapshot(&sha) {
        return refuse(format!(
            "fleet activate: cannot read the commit of {root}: {sha}"
        ));
    }
    Ok(sha)
}

/// `cpSync(source, target, { recursive, verbatimSymlinks })` minus `skip`.
fn copy_tree(source: &Path, target: &Path, skip: &Path) -> Outcome<()> {
    let meta = fs::symlink_metadata(source).map_err(|error| fs_fail(&error, "lstat", source))?;
    if meta.file_type().is_symlink() {
        let link = fs::read_link(source).map_err(|error| fs_fail(&error, "readlink", source))?;
        return symlink(&link, target).map_err(|error| fs_fail(&error, "symlink", target));
    }
    if meta.is_dir() {
        fs::create_dir(target).map_err(|error| fs_fail(&error, "mkdir", target))?;
        for entry in fs::read_dir(source).map_err(|error| fs_fail(&error, "scandir", source))? {
            let entry = entry.map_err(|error| fs_fail(&error, "scandir", source))?;
            let path = entry.path();
            if path != skip {
                copy_tree(&path, &target.join(entry.file_name()), skip)?;
            }
        }
        return fs::set_permissions(target, meta.permissions())
            .map_err(|error| fs_fail(&error, "chmod", target));
    }
    fs::copy(source, target)
        .map(|_| ())
        .map_err(|error| fs_fail(&error, "copyfile", source))
}

/// Copies from `source` what `target` no longer has: a cleaner or a security tool can take a file away from a copy
/// whose commit stays the same. What is still there is left as it is. `scratch` is always a folder, as `prune` expects.
fn mend(options: &ServiceOptions, source: &Path, target: &Path, scratch: &Path) -> Outcome<()> {
    let git = options.root.join(".git");
    let folder = |path: &Path| fs::symlink_metadata(path).map(|meta| meta.is_dir());
    match folder(target) {
        Ok(kept) => {
            if !kept || !folder(source).map_err(|error| fs_fail(&error, "lstat", source))? {
                return Ok(());
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            fs::create_dir(scratch).map_err(|error| fs_fail(&error, "mkdir", scratch))?;
            let staged = scratch.join("lost");
            let put = copy_tree(source, &staged, &git).and_then(|()| {
                fs::rename(&staged, target).map_err(|error| fs_fail(&error, "rename", target))
            });
            let _ = fs::remove_dir_all(scratch);
            put?;
            options.say(&format!("put back {}", target.display()));
            return Ok(());
        }
        Err(error) => return Err(fs_fail(&error, "lstat", target)),
    }
    for entry in fs::read_dir(source).map_err(|error| fs_fail(&error, "scandir", source))? {
        let entry = entry.map_err(|error| fs_fail(&error, "scandir", source))?;
        let path = entry.path();
        if path != git {
            mend(options, &path, &target.join(entry.file_name()), scratch)?;
        }
    }
    Ok(())
}

async fn snapshot(options: &ServiceOptions, apps: &Path) -> Outcome<String> {
    let sha = commit_of(options).await?;
    let real = apps.join(&sha);
    let temp = apps.join(format!(".tmp-{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp);
    if real.exists() {
        mend(options, &options.root, &real, &temp)?;
    } else {
        let git = options.root.join(".git");
        copy_tree(&options.root, &temp, &git)?;
        match fs::rename(&temp, &real) {
            Ok(()) => options.say(&format!(
                "copied {} to {}",
                options.root.display(),
                real.display()
            )),
            Err(error) if matches!(code_of(&error), Some("ENOTEMPTY" | "EEXIST")) => {
                let _ = fs::remove_dir_all(&temp);
            }
            Err(error) => return Err(fs_fail(&error, "rename", &real)),
        }
    }
    let origin = fs::canonicalize(&options.root).unwrap_or_else(|_| options.root.clone());
    let origin = format!("{}\n", origin.display());
    let marker = real.join(ORIGIN);
    if fs::read_to_string(&marker).ok().as_deref() != Some(origin.as_str()) {
        write_text(&marker, &origin)?;
    }
    Ok(sha)
}

fn current_snapshot(apps: &Path) -> Outcome<Option<PathBuf>> {
    let current = apps.join("current");
    match fs::read_link(&current) {
        Ok(target) => Ok(Some(target)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(fs_fail(&error, "readlink", &current)),
    }
}

pub(super) mod journal_path {
    use serde::{Deserialize, Deserializer, Serializer};
    use std::ffi::OsString;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};

    fn as_bytes(path: &Path) -> &[u8] {
        path.as_os_str().as_bytes()
    }

    fn from_bytes(bytes: Vec<u8>) -> PathBuf {
        PathBuf::from(OsString::from_vec(bytes))
    }

    pub fn serialize<S: Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(as_bytes(path))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<PathBuf, D::Error> {
        Vec::<u8>::deserialize(deserializer).map(from_bytes)
    }

    pub mod optional {
        use super::{as_bytes, from_bytes};
        use serde::{Deserialize, Deserializer, Serialize, Serializer};
        use std::path::PathBuf;

        pub fn serialize<S: Serializer>(
            path: &Option<PathBuf>,
            serializer: S,
        ) -> Result<S::Ok, S::Error> {
            path.as_deref().map(as_bytes).serialize(serializer)
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(
            deserializer: D,
        ) -> Result<Option<PathBuf>, D::Error> {
            Option::<Vec<u8>>::deserialize(deserializer).map(|path| path.map(from_bytes))
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
struct ActivationLink {
    #[serde(with = "journal_path")]
    path: PathBuf,
    #[serde(with = "journal_path::optional")]
    previous: Option<PathBuf>,
    #[serde(with = "journal_path")]
    target: PathBuf,
}

impl ActivationLink {
    fn apply(&self) -> Outcome<()> {
        let parent = self.path.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(parent).map_err(|error| fs_fail(&error, "mkdir", parent))?;
        replace_link(&self.path, &self.target)
    }

    fn restore(&self) -> Outcome<()> {
        if self.previous.as_ref() == Some(&self.target) {
            return Ok(());
        }
        match fs::read_link(&self.path) {
            Ok(current) if current == self.target => match &self.previous {
                Some(previous) => replace_link(&self.path, previous),
                None => fs::remove_file(&self.path)
                    .map_err(|error| fs_fail(&error, "unlink", &self.path)),
            },
            Ok(_) => Ok(()),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::InvalidInput
                ) =>
            {
                Ok(())
            }
            Err(error) => Err(fs_fail(&error, "readlink", &self.path)),
        }
    }
}

fn skill_links(options: &ServiceOptions, target: &Path) -> Vec<ActivationLink> {
    let homes = resolve_homes(
        &load_config_dir(&options.config_dir)
            .map_or_else(|_| ConfiguredHomes::default(), |config| config.homes),
        Some(&options.home.to_string_lossy()),
    );
    let mut links = Vec::new();
    for home in [&homes.claude, &homes.pi] {
        let home = Path::new(home);
        if !home.exists() {
            continue;
        }
        let path = home.join("skills").join("fleet");
        let found = match fs::read_link(&path) {
            Ok(found) => Some(found),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(_) => {
                options.say(&format!("left {}: not a fleet skill link", path.display()));
                continue;
            }
        };
        if let Some(found) = &found {
            if !found.to_string_lossy().ends_with("/skills/fleet") {
                options.say(&format!("left {}: not a fleet skill link", path.display()));
                continue;
            }
            if found == target {
                continue;
            }
        }
        links.push(ActivationLink {
            path,
            previous: found,
            target: target.to_path_buf(),
        });
    }
    links
}

/// The pid of a `.tmp-<pid>[-name]` scratch folder.
pub(super) fn scratch_pid(name: &str) -> Option<i64> {
    let rest = name.strip_prefix(".tmp-")?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    let after = &rest[digits.len()..];
    let valid_tail = after.is_empty() || (after.starts_with('-') && after.len() > 1);
    (!digits.is_empty() && valid_tail).then(|| digits.parse().unwrap_or(i64::MAX))
}

fn prune(options: &ServiceOptions, apps: &Path, keep: &HashSet<String>) -> Outcome<()> {
    let plist = installed_plist(options);
    for entry in fs::read_dir(apps).map_err(|error| fs_fail(&error, "scandir", apps))? {
        let entry = entry.map_err(|error| fs_fail(&error, "scandir", apps))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let stale = match scratch_pid(&name) {
            None => {
                is_snapshot(&name)
                    && !keep.contains(&name)
                    && !uses_daemon(options, &plist, &apps.join(&name))
            }
            Some(pid) => !alive(pid),
        };
        if !stale {
            continue;
        }
        let path = apps.join(&name);
        let _ = fs::remove_dir_all(&path);
        options.say(&format!("removed {}", path.display()));
    }
    Ok(())
}

#[derive(Deserialize, Serialize)]
enum SnapshotRollback {
    Unchanged,
    Managed(#[serde(with = "journal_path::optional")] Option<PathBuf>),
    Regular {
        #[serde(with = "journal_path")]
        replacement: PathBuf,
        contents: Vec<u8>,
        mode: u32,
    },
}

impl SnapshotRollback {
    fn capture(apps: &Path, replacement: &Path) -> Outcome<Self> {
        let current = apps.join("current");
        match fs::read_link(&current) {
            Ok(target) => Ok(Self::Managed(Some(target))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::Managed(None)),
            Err(error) if error.kind() == io::ErrorKind::InvalidInput => {
                let meta = fs::symlink_metadata(&current)
                    .map_err(|err| fs_fail(&err, "lstat", &current))?;
                if !meta.is_file() {
                    return Err(fs_fail(&error, "readlink", &current));
                }
                let contents = fs::read(&current).map_err(|err| fs_fail(&err, "open", &current))?;
                Ok(Self::Regular {
                    replacement: replacement.to_path_buf(),
                    contents,
                    mode: meta.permissions().mode() & 0o777,
                })
            }
            Err(error) => Err(fs_fail(&error, "readlink", &current)),
        }
    }

    fn restore(&self, apps: &Path) -> Outcome<()> {
        let current = apps.join("current");
        match self {
            Self::Unchanged => Ok(()),
            Self::Managed(previous) => {
                if current_snapshot(apps)? == *previous {
                    return Ok(());
                }
                if let Some(snapshot) = previous {
                    replace_link(&current, snapshot)
                } else {
                    fs::remove_file(&current).map_err(|error| fs_fail(&error, "unlink", &current))
                }
            }
            Self::Regular {
                replacement,
                contents,
                mode,
            } => {
                match fs::read_link(&current) {
                    Ok(target) if target == *replacement => {}
                    Ok(_) => return Ok(()),
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::InvalidInput | io::ErrorKind::NotFound
                        ) =>
                    {
                        return Ok(());
                    }
                    Err(error) => return Err(fs_fail(&error, "readlink", &current)),
                }
                let temp = apps.join(format!(".tmp-{}-current-restore", std::process::id()));
                let mut file = fs::OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .mode(0o600)
                    .open(&temp)
                    .map_err(|error| fs_fail(&error, "open", &temp))?;
                let result = file
                    .write_all(contents)
                    .and_then(|()| file.set_permissions(fs::Permissions::from_mode(*mode)))
                    .map_err(|error| fs_fail(&error, "write", &temp))
                    .and_then(|()| {
                        fs::rename(&temp, &current)
                            .map_err(|error| fs_fail(&error, "rename", &current))
                    });
                if result.is_err() {
                    let _ = fs::remove_file(&temp);
                }
                result
            }
        }
    }
}

#[derive(Deserialize, Serialize)]
pub(super) struct ActivationFiles {
    snapshot: SnapshotRollback,
    plugin: ActivationLink,
    skills: Vec<ActivationLink>,
    mod_backup: Option<ModBackup>,
    #[serde(default = "legacy_mod_started")]
    pub(super) mod_started: bool,
}

fn legacy_mod_started() -> bool {
    true
}

impl ActivationFiles {
    pub(super) fn restore_snapshot(&self, options: &ServiceOptions) -> Outcome<()> {
        self.snapshot.restore(&options.data_dir.join("app"))
    }

    fn restore_links(&self, options: &ServiceOptions) -> Outcome<()> {
        self.restore_snapshot(options)?;
        self.plugin.restore()?;
        for skill in &self.skills {
            skill.restore()?;
        }
        Ok(())
    }

    fn restore_mod(&self) -> Outcome<()> {
        if self.mod_started
            && let Some(backup) = &self.mod_backup
        {
            backup.restore()?;
        }
        Ok(())
    }

    pub(super) fn restore(&self, options: &ServiceOptions) -> Outcome<()> {
        self.restore_links(options)?;
        self.restore_mod()
    }
}

fn launcher_target(path: &Path) -> Outcome<Option<PathBuf>> {
    match fs::read_link(path) {
        Ok(previous) => Ok(Some(previous)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::InvalidInput => {
            if fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir()) {
                return Ok(None);
            }
            refuse(format!(
                "fleet activate: refusing to replace {} because it is a regular file or another non-symlink entry",
                path.display()
            ))
        }
        Err(error) => Err(fs_fail(&error, "readlink", path)),
    }
}

fn rollback_activation_files(
    options: &ServiceOptions,
    rollback: &ActivationRollback,
    agent_restored: bool,
) {
    let result = rollback.files.restore(options).and_then(|()| {
        if agent_restored {
            ActivationRollback::clear(options)?;
        }
        Ok(())
    });
    if let Err(error) = result {
        options.say(&format!(
            "fleet setup: could not complete rollback: {error}"
        ));
    }
}

pub async fn activate(options: &ServiceOptions, force: bool) -> Outcome<()> {
    let _unlock = lock(&options.data_dir)?;
    let apps = options.data_dir.join("app");
    let retry_setup = ActivationRollback::finish_pending(options).await?;
    let mut real = options.root.clone();
    let mut link = options.root.clone();
    let mut keep = HashSet::new();
    let mut snapshot_rollback = SnapshotRollback::Unchanged;
    let mut selected_snapshot = None;
    let own = snapshot_root(options);
    if own || installed(options) || managed_source(options) {
        fs::create_dir_all(&apps).map_err(|error| fs_fail(&error, "mkdir", &apps))?;
        let sha = if own {
            options
                .root
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        } else {
            snapshot(options, &apps).await?
        };
        snapshot_rollback = SnapshotRollback::capture(&apps, Path::new(&sha))?;
        real = apps.join(&sha);
        link = apps.join("current");
        keep.insert(sha.clone());
        if let SnapshotRollback::Managed(Some(previous)) = &snapshot_rollback {
            keep.insert(previous.to_string_lossy().into_owned());
        }
        selected_snapshot = Some(sha);
    }
    let setup_due = force || retry_setup || due(options, &real).await?;
    let plugin_path = options.state_dir.join("fleet.sh");
    let plugin_target = link.join("plugin/fleet.sh");
    let previous_plugin = launcher_target(&plugin_path)?;
    let skills = skill_links(options, &link.join("skills/fleet"));
    let plugin = ActivationLink {
        previous: previous_plugin,
        path: plugin_path.clone(),
        target: plugin_target.clone(),
    };
    let mod_backup = match ModBackup::capture(options, &real) {
        Ok(backup) => backup,
        Err(error) => {
            options.say(&format!("fleet setup: herdr app mod skipped: {error}"));
            None
        }
    };
    let files = ActivationFiles {
        snapshot: snapshot_rollback,
        plugin,
        skills: skills.clone(),
        mod_backup,
        mod_started: false,
    };
    let mut rollback = ActivationRollback::record(options, files, setup_due).await?;
    let apply_links = || -> Outcome<()> {
        if let Some(sha) = &selected_snapshot {
            replace_link(&link, Path::new(sha))?;
        }
        fs::create_dir_all(&options.state_dir)
            .map_err(|error| fs_fail(&error, "mkdir", &options.state_dir))?;
        replace_link(&plugin_path, &plugin_target)?;
        for skill in skills {
            skill.apply()?;
            options.say(&format!("linked {}", skill.path.display()));
        }
        Ok(())
    };
    if let Err(error) = apply_links() {
        rollback_activation_files(options, &rollback, true);
        return Err(error);
    }
    if rollback.files.mod_backup.is_some() {
        if let Err(error) = rollback.begin_mod_update(options) {
            rollback_activation_files(options, &rollback, true);
            return Err(error);
        }
        if let Err(error) = install_mod(options, &link) {
            options.say(&format!("fleet setup: herdr app mod skipped: {error}"));
            if let Err(restore_error) = rollback.files.restore_mod() {
                if let Err(error) = rollback.files.restore_links(options) {
                    options.say(&format!(
                        "fleet setup: could not complete rollback: {error}"
                    ));
                }
                return refuse(format!(
                    "fleet setup: could not restore the Herdr app mod: {restore_error}"
                ));
            }
        }
    }
    if setup_due {
        let mut next = options.clone();
        next.root = real.clone();
        if let Err(failure) = setup_agent(&next, Some(&mut rollback)).await {
            if failure.rollback != RollbackStatus::StopPending {
                rollback_activation_files(
                    options,
                    &rollback,
                    failure.rollback == RollbackStatus::Complete,
                );
            }
            return Err(failure.error);
        }
    }
    ActivationRollback::clear(options)?;
    if apps.exists() {
        prune(options, &apps, &keep)?;
    }
    sync_watchdog(options, &real, force).await
}

/// Whether this root is the clone `scripts/install` manages: `<data dir>/source`.
fn managed_source(options: &ServiceOptions) -> bool {
    let source = fs::canonicalize(options.data_dir.join("source"));
    source.is_ok_and(|source| fs::canonicalize(&options.root).is_ok_and(|root| root == source))
}

/// The managed clone, or a snapshot whose origin file names it.
pub(super) fn managed(options: &ServiceOptions) -> bool {
    managed_source(options)
        || (snapshot_root(options)
            && fs::read_to_string(options.root.join(ORIGIN)).is_ok_and(|origin| {
                fs::canonicalize(options.data_dir.join("source"))
                    .is_ok_and(|source| Path::new(origin.trim()) == source)
            }))
}

/// The root a `fleet-service` binary belongs to: `<root>/bin/fleet-service`.
fn binary_root() -> PathBuf {
    std::env::current_exe()
        .and_then(fs::canonicalize)
        .ok()
        .and_then(|exe| exe.parent().and_then(Path::parent).map(Path::to_path_buf))
        .unwrap_or_default()
}

pub fn service_options(env: HashMap<String, String>, out: Rc<dyn Fn(&str)>) -> ServiceOptions {
    let home = std::env::home_dir().unwrap_or_default();
    let set = |name: &str| env.get(name).filter(|value| !value.is_empty()).cloned();
    let mut options = ServiceOptions {
        home: home.clone(),
        uid: current_uid(),
        root: binary_root(),
        exec_path: String::new(),
        timezone: jiff::tz::TimeZone::system()
            .iana_name()
            .unwrap_or("UTC")
            .to_string(),
        config_dir: super::agent::resolved(
            &set("FLEET_CONFIG_DIR").map_or_else(default_config_dir, PathBuf::from),
        ),
        data_dir: super::agent::resolved(
            &set("FLEET_DATA_DIR").map_or_else(default_data_dir, PathBuf::from),
        ),
        manager: Manager::host(),
        git: "/usr/bin/git".to_string(),
        state_dir: set("HERDR_PLUGIN_STATE_DIR").map_or_else(
            || {
                set("XDG_STATE_HOME")
                    .map_or_else(|| home.join(".local").join("state"), PathBuf::from)
                    .join("herdr")
                    .join("plugins")
                    .join("fleet")
            },
            PathBuf::from,
        ),
        system_dirs: if cfg!(target_os = "macos") {
            vec!["/opt/homebrew/bin".into(), "/usr/local/bin".into()]
        } else {
            vec!["/usr/local/bin".into(), "/usr/bin".into()]
        },
        settle_ms: 30_000,
        label: set("FLEET_SERVICE_LABEL").unwrap_or_else(|| LABEL.to_string()),
        health_ms: 15_000,
        env,
        out,
    };
    options.exec_path = find("node", &search_dirs(&options))
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    options
}

pub async fn run_service(verb: Option<&str>, options: &ServiceOptions, err: &dyn Fn(&str)) -> i32 {
    if !matches!(verb, Some("setup" | "activate" | "update" | "remove")) {
        err("usage: fleet-service setup|activate|update|remove");
        return 2;
    }
    let links_only = verb == Some("activate") && !is_installed(options);
    let checked = if links_only {
        options.manager.check_label(&options.label)
    } else {
        check(options).await
    };
    if let Err(error) = checked {
        err(&format!("fleet setup: {error}"));
        return 1;
    }
    let result = match verb {
        Some("setup") => activate(options, true).await,
        Some("activate") => activate(options, false).await,
        Some("update") => update(options).await,
        _ => remove(options).await,
    };
    match result {
        Ok(()) => 0,
        Err(ServiceError::Setup(message)) => {
            err(&message);
            1
        }
        Err(ServiceError::Other(message)) => {
            err(&format!("fleet setup: {message}"));
            1
        }
    }
}
