//! Herdr binary detection, mod installation and plugin updates.

use super::setup::{
    COMMAND_TIMEOUT_MS, Outcome, ServiceError, ServiceOptions, args, find, fs_fail, is_executable,
    managed, refuse, scratch_pid, search_dirs, setup_node, snapshot_root,
};
use crate::cli::v8_json;
use crate::harness::run::{ReadCommandOptions, read_command};
use crate::host::alive::alive;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const UPDATE_TIMEOUT_MS: u64 = 600_000;
const ACTIVATE_TIMEOUT_MS: u64 = 120_000;
pub(crate) const INSTALLED: &str = "/plugins/github-installations/";
const MOD_MANIFEST: &str = ".fleet.json";
const MOD_LAST: [&str; 2] = ["mod.json", "main.js"];
const OPTIONAL: [&str; 7] = ["hc", "herdr-app", "git", "gh", "claude", "codex", "pi"];

/// The binaries `[binaries]` gets, in order: node (when present), herdr, then
/// the optional ones that are installed. Without herdr, hc must be there.
pub fn detect(options: &ServiceOptions) -> Outcome<Vec<(String, String)>> {
    let dirs = search_dirs(options);
    let from_env = options
        .env("HERDR_BIN_PATH")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute() && is_executable(path));
    let herdr = from_env.or_else(|| find("herdr", &dirs));
    let optional: Vec<(String, String)> = OPTIONAL
        .iter()
        .filter_map(|name| {
            find(name, &dirs).map(|path| (name.to_string(), path.to_string_lossy().into_owned()))
        })
        .collect();
    if herdr.is_none() && !optional.iter().any(|(name, _)| name == "hc") {
        return refuse("fleet setup: cannot find herdr or hc; set [binaries] herdr or hc by hand");
    }
    let mut found = Vec::new();
    if let Some(node) = setup_node(options) {
        found.push(("node".to_string(), node.to_string_lossy().into_owned()));
    }
    found.extend(herdr.map(|path| ("herdr".to_string(), path.to_string_lossy().into_owned())));
    found.extend(optional);
    Ok(found)
}

pub(super) fn installed(options: &ServiceOptions) -> bool {
    options.root.to_string_lossy().contains(INSTALLED)
        || options
            .env
            .get("HERDR_PLUGIN_ROOT")
            .is_some_and(|root| root.contains(INSTALLED))
}

/// A stopped install's scratch file, or what the app writes into every mod
/// folder: neither makes a folder someone else's.
fn neutral(name: &str) -> bool {
    match scratch_pid(name) {
        Some(pid) => !alive(pid),
        None => {
            name.starts_with('.')
                || name.ends_with(".d.ts")
                || matches!(name, "jsconfig.json" | "node_modules")
        }
    }
}

fn listed_mod_files(text: &str) -> Option<Vec<String>> {
    let config: Value = serde_json::from_str(text).ok()?;
    let files = config.get("files")?.as_array()?;
    Some(
        files
            .iter()
            .filter_map(Value::as_str)
            .filter(|name| {
                !name.is_empty()
                    && !name.starts_with('.')
                    && !name.contains('/')
                    && !neutral(&name.to_ascii_lowercase())
            })
            .map(str::to_string)
            .collect(),
    )
}

fn put_mod_file(target: &Path, name: &str, bytes: &[u8]) -> Outcome<bool> {
    let path = target.join(name);
    if fs::read(&path).is_ok_and(|old| old == bytes) {
        return Ok(false);
    }
    let temp = target.join(format!(".tmp-{}-{name}", std::process::id()));
    fs::write(&temp, bytes).map_err(|error| fs_fail(&error, "open", &temp))?;
    fs::rename(&temp, &path).map_err(|error| fs_fail(&error, "rename", &path))?;
    Ok(true)
}

fn remove_mod(options: &ServiceOptions, target: &Path) -> Outcome<()> {
    let manifest = target.join(MOD_MANIFEST);
    if !fs::symlink_metadata(target).is_ok_and(|meta| meta.is_dir())
        || !fs::symlink_metadata(&manifest).is_ok_and(|meta| meta.is_file())
    {
        return Ok(());
    }
    let text = fs::read_to_string(&manifest).map_err(|error| fs_fail(&error, "open", &manifest))?;
    let Some(files) = listed_mod_files(&text) else {
        return refuse(format!(
            "{} does not list Fleet's installed files",
            manifest.display()
        ));
    };
    for name in files {
        let path = target.join(name);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => {
                fs::remove_file(&path).map_err(|error| fs_fail(&error, "rm", &path))?;
            }
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(fs_fail(&error, "lstat", &path)),
        }
    }
    let only_manifest = fs::read_dir(target)
        .map_err(|error| fs_fail(&error, "scandir", target))?
        .all(|entry| entry.is_ok_and(|entry| entry.file_name() == MOD_MANIFEST));
    let keep_manifest = if only_manifest {
        fs::remove_file(&manifest).map_err(|error| fs_fail(&error, "rm", &manifest))?;
        match fs::remove_dir(target) {
            Ok(()) => false,
            Err(error) if error.kind() == ErrorKind::NotFound => false,
            Err(error) if error.kind() == ErrorKind::DirectoryNotEmpty => true,
            Err(error) => return Err(fs_fail(&error, "rmdir", target)),
        }
    } else {
        true
    };
    if keep_manifest {
        // Retain ownership of the folder so a later activation can reinstall the mod.
        put_mod_file(target, MOD_MANIFEST, b"{\"files\":[]}\n")?;
    }
    options.say(&format!(
        "removed the herdr app mod from {}",
        target.display()
    ));
    Ok(())
}

fn mod_home(options: &ServiceOptions) -> PathBuf {
    options.env("HERDR_APP_HOME").map_or_else(
        || options.home.join(".config").join("herdr-app"),
        PathBuf::from,
    )
}

fn mod_entries(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

fn mod_source_files(source: &Path) -> Outcome<Vec<String>> {
    Ok(fs::read_dir(source)
        .map_err(|error| fs_fail(&error, "scandir", source))?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| !neutral(name))
        .collect())
}

fn saved_mod_file(path: &Path) -> Outcome<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => fs::read(path)
            .map(Some)
            .map_err(|error| fs_fail(&error, "open", path)),
        Ok(_) => refuse(format!(
            "cannot back up {} because it is not a regular file",
            path.display()
        )),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(fs_fail(&error, "lstat", path)),
    }
}

fn restore_mod_file(target: &Path, name: &str, previous: Option<&[u8]>) -> Outcome<()> {
    if let Some(bytes) = previous {
        return put_mod_file(target, name, bytes).map(|_| ());
    }
    let path = target.join(name);
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => {
            fs::remove_file(&path).map_err(|error| fs_fail(&error, "unlink", &path))
        }
        Ok(_) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(fs_fail(&error, "lstat", &path)),
    }
}

#[derive(Deserialize, Serialize)]
struct SavedModFile {
    name: String,
    contents: Option<Vec<u8>>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct ModBackup {
    #[serde(with = "super::setup::journal_path")]
    target: PathBuf,
    target_existed: bool,
    manifest: Option<Vec<u8>>,
    files: Vec<SavedModFile>,
}

impl ModBackup {
    pub(super) fn capture(options: &ServiceOptions, replacement: &Path) -> Outcome<Option<Self>> {
        let home = mod_home(options);
        if !home.is_dir() {
            return Ok(None);
        }
        let target = home.join("mods/fleet");
        let target_existed = match fs::symlink_metadata(&target) {
            Ok(meta) if meta.is_dir() => true,
            Ok(_) => {
                return refuse(format!(
                    "cannot back up {} because it is not a directory",
                    target.display()
                ));
            }
            Err(error) if error.kind() == ErrorKind::NotFound => false,
            Err(error) => return Err(fs_fail(&error, "lstat", &target)),
        };
        let source = replacement.join("app/mods/fleet");
        let manifest_path = target.join(MOD_MANIFEST);
        let manifest = saved_mod_file(&manifest_path)?;
        let mut names = match &manifest {
            Some(bytes) => std::str::from_utf8(bytes)
                .ok()
                .and_then(listed_mod_files)
                .ok_or_else(|| {
                    ServiceError::Other(format!(
                        "{} does not list Fleet's installed files",
                        manifest_path.display()
                    ))
                })?,
            None if !source.is_dir() => return Ok(None),
            None if !mod_entries(&target).iter().all(|name| neutral(name)) => {
                options.say(&format!("left {}: not the fleet mod", target.display()));
                return Ok(None);
            }
            None => Vec::new(),
        };
        let replacement_files = if source.is_dir() {
            mod_source_files(&source)?
        } else {
            Vec::new()
        };
        names.extend(replacement_files.iter().cloned());
        names.sort_unstable();
        names.dedup();
        names.sort_by_key(|name| MOD_LAST.iter().position(|last| last == name));
        let mut files = Vec::new();
        for name in names {
            let path = target.join(&name);
            if !replacement_files.contains(&name)
                && fs::symlink_metadata(&path).is_ok_and(|meta| !meta.is_file())
            {
                continue;
            }
            let contents = saved_mod_file(&path)?;
            files.push(SavedModFile { name, contents });
        }
        Ok(Some(Self {
            target,
            target_existed,
            manifest,
            files,
        }))
    }

    pub(super) fn restore(&self) -> Outcome<()> {
        match fs::symlink_metadata(&self.target) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                return refuse(format!(
                    "cannot restore {} because it is not a directory",
                    self.target.display()
                ));
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
                if !self.target_existed {
                    return Ok(());
                }
                fs::create_dir_all(&self.target)
                    .map_err(|error| fs_fail(&error, "mkdir", &self.target))?;
            }
            Err(error) => return Err(fs_fail(&error, "lstat", &self.target)),
        }
        restore_mod_file(&self.target, MOD_MANIFEST, self.manifest.as_deref())?;
        for file in &self.files {
            restore_mod_file(&self.target, &file.name, file.contents.as_deref())?;
        }
        if !self.target_existed
            && let Err(error) = fs::remove_dir(&self.target)
            && !matches!(
                error.kind(),
                ErrorKind::NotFound | ErrorKind::DirectoryNotEmpty
            )
        {
            return Err(fs_fail(&error, "rmdir", &self.target));
        }
        Ok(())
    }
}

/// Copies `app/mods/fleet` into the herdr app's home when the app has one.
/// `.fleet.json` first, then its icons, `mod.json`, and `main.js` last, each
/// renamed into place and only when it changed, since every save reloads the
/// mod; a `mods/fleet` without `.fleet.json` belongs to someone else. A root without the mod removes
/// fleet's copy. `.fleet.json` lists what it installed, so a file the source
/// dropped goes once the new files are in, and nothing the app wrote does;
/// what the app writes into a checked-out source is not copied either.
pub(super) fn install_mod(options: &ServiceOptions, root: &Path) -> Outcome<()> {
    let source = root.join("app").join("mods").join("fleet");
    let home = mod_home(options);
    let target = home.join("mods").join("fleet");
    if !source.is_dir() {
        return remove_mod(options, &target);
    }
    if !home.is_dir() {
        return Ok(());
    }
    let mut names = mod_source_files(&source)?;
    if let Some(missing) = MOD_LAST
        .iter()
        .find(|last| !names.iter().any(|name| name == *last))
    {
        return refuse(format!("{} has no {missing}", source.display()));
    }
    if !target.join(MOD_MANIFEST).exists() && !mod_entries(&target).iter().all(|name| neutral(name))
    {
        options.say(&format!("left {}: not the fleet mod", target.display()));
        return Ok(());
    }
    fs::create_dir_all(&target).map_err(|error| fs_fail(&error, "mkdir", &target))?;
    for name in mod_entries(&target) {
        if scratch_pid(&name).is_some_and(|pid| !alive(pid)) {
            let _ = fs::remove_file(target.join(name));
        }
    }
    let env: serde_json::Map<String, Value> = ["FLEET_CONFIG_DIR", "FLEET_DATA_DIR"]
        .into_iter()
        .filter_map(|name| Some((name.to_string(), Value::from(options.env(name)?))))
        .collect();
    names.sort_by_key(|name| (MOD_LAST.iter().position(|last| last == name), name.clone()));
    let config = |files: &[String]| {
        let bin = root.join("bin");
        format!(
            "{}\n",
            json!({ "bin": bin.to_string_lossy(), "env": env, "files": files })
        )
        .into_bytes()
    };
    let installed = fs::read_to_string(target.join(MOD_MANIFEST))
        .ok()
        .and_then(|text| listed_mod_files(&text))
        .unwrap_or_default();
    let gone: Vec<String> = installed
        .into_iter()
        .filter(|name| !names.contains(name))
        .collect();
    let mut files = vec![(
        MOD_MANIFEST.to_string(),
        config(&[names.clone(), gone.clone()].concat()),
    )];
    for name in &names {
        let path = source.join(name);
        let bytes = fs::read(&path).map_err(|error| fs_fail(&error, "open", &path))?;
        files.push((name.clone(), bytes));
    }
    let mut wrote = false;
    for (name, bytes) in files {
        wrote |= put_mod_file(&target, &name, &bytes)?;
    }
    if !gone.is_empty() {
        let installed: HashSet<(u64, u64)> = names
            .iter()
            .filter_map(|name| fs::metadata(target.join(name)).ok())
            .map(|meta| (meta.dev(), meta.ino()))
            .collect();
        for name in &gone {
            let path = target.join(name);
            if fs::symlink_metadata(&path)
                .is_ok_and(|meta| meta.is_file() && !installed.contains(&(meta.dev(), meta.ino())))
            {
                fs::remove_file(&path).map_err(|error| fs_fail(&error, "rm", &path))?;
                wrote = true;
            }
        }
        put_mod_file(&target, MOD_MANIFEST, &config(&names))?;
    }
    if wrote {
        options.say(&format!(
            "installed the herdr app mod in {}",
            target.display()
        ));
    }
    Ok(())
}

fn plugin_root(listed: &str) -> Result<Option<String>, String> {
    let parsed = v8_json::parse(listed)?;
    let plugins = parsed
        .get("result")
        .and_then(|result| result.get("plugins"))
        .and_then(Value::as_array)
        .ok_or_else(|| "result.plugins: expected an array".to_string())?;
    let mut found = None;
    for plugin in plugins {
        let id = plugin.get("plugin_id").and_then(Value::as_str);
        let root = plugin.get("plugin_root").and_then(Value::as_str);
        let (Some(id), Some(root)) = (id, root) else {
            return Err("plugin_id and plugin_root: expected strings".to_string());
        };
        if id == "fleet" && found.is_none() {
            found = Some(root.to_string());
        }
    }
    Ok(found)
}

fn say_lines(options: &ServiceOptions, text: &str) {
    for line in text.trim().split('\n') {
        if !line.is_empty() {
            options.say(line);
        }
    }
}

async fn reinstall(options: &ServiceOptions) -> Outcome<()> {
    let source = options.data_dir.join("source");
    let script = source.join("scripts").join("install");
    let mut env: Vec<(String, String)> = options
        .env
        .iter()
        .filter(|(name, _)| *name != "FLEET_SOURCE")
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    env.push((
        "FLEET_SOURCE".to_string(),
        source.to_string_lossy().into_owned(),
    ));
    let settings = ReadCommandOptions {
        health: None,
        cwd: None,
        env: Some(env),
        stdin: None,
    };
    let output = read_command(
        "/bin/sh",
        &[script.to_string_lossy().into_owned()],
        UPDATE_TIMEOUT_MS,
        Some(&settings),
    )
    .await
    .map_err(|error| ServiceError::Setup(format!("fleet update: {error}")))?;
    say_lines(options, &output);
    Ok(())
}

pub async fn update(options: &ServiceOptions) -> Outcome<()> {
    if managed(options) {
        return reinstall(options).await;
    }
    if !installed(options) && !snapshot_root(options) {
        return refuse(format!(
            "fleet update: the plugin is linked from {}; pull that checkout, build it with sh plugin/fleet.sh build, then run fleet: restart",
            options.root.display()
        ));
    }
    let herdr = options.env("HERDR_BIN_PATH").unwrap_or("herdr").to_string();
    let run = |call: Vec<String>, timeout_ms: u64, env: Vec<(String, String)>| {
        let herdr = herdr.clone();
        async move {
            let settings = ReadCommandOptions {
                health: None,
                cwd: None,
                env: Some(env),
                stdin: None,
            };
            read_command(&herdr, &call, timeout_ms, Some(&settings))
                .await
                .map_err(|error| {
                    ServiceError::Setup(format!(
                        "fleet update: herdr {}: {error}",
                        call.iter().take(2).cloned().collect::<Vec<_>>().join(" ")
                    ))
                })
        }
    };
    let say = |text: &str| say_lines(options, text);
    let env: Vec<(String, String)> = options
        .env
        .iter()
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    say(&run(
        args(&["plugin", "update", "fleet", "--yes"]),
        UPDATE_TIMEOUT_MS,
        env.clone(),
    )
    .await?);
    let listed = run(
        args(&["plugin", "list", "--plugin", "fleet", "--json"]),
        COMMAND_TIMEOUT_MS,
        env.clone(),
    )
    .await?;
    let root = plugin_root(&listed).map_err(|error| {
        ServiceError::Setup(format!(
            "fleet update: cannot read herdr plugin list: {error}"
        ))
    })?;
    let Some(root) = root else {
        return refuse("fleet update: herdr lists no fleet plugin");
    };
    let mut activate_env: Vec<(String, String)> = env
        .into_iter()
        .filter(|(name, _)| name != "HERDR_PLUGIN_ROOT")
        .collect();
    activate_env.push(("HERDR_PLUGIN_ROOT".to_string(), root.clone()));
    let service = Path::new(&root).join("bin").join("fleet-service");
    let settings = ReadCommandOptions {
        health: None,
        cwd: None,
        env: Some(activate_env),
        stdin: None,
    };
    let output = read_command(
        &service.to_string_lossy(),
        &args(&["activate"]),
        ACTIVATE_TIMEOUT_MS,
        Some(&settings),
    )
    .await
    .map_err(|error| {
        ServiceError::Setup(format!("fleet update: cannot activate {root}: {error}"))
    })?;
    say(&output);
    options.say(&format!("fleet update: {root} is active"));
    Ok(())
}
