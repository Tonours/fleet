//! Fleet modes: the active mode file, the boot fallback, and the configs a
//! session's mode resolves to.
//!
//! The active mode lives in `<data dir>/mode`, read at boot (the config is
//! checked before the database opens). A mode that cannot load boots the
//! daemon on the base config under a launch hold (`Storage::set_mode_hold`).

use crate::config::checks::check_start_in;
use crate::config::load::{Overlay, load_config_in};
use crate::config::schema::{
    ConfiguredHomes, FleetConfig, HarnessKind, HarnessProfile, harness_value, is_name,
};
use crate::daemon::threads::{SessionThread, session_harness};
use crate::harness::transcripts::{Homes, TranscriptKind, homedir, resolve_homes};
use crate::storage::db::{SessionKind, SessionRecord, Storage, StorageError};
use crate::tools::registry::ToolRegistry;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub const MODE_FILE: &str = "mode";

fn mode_path(data_dir: &Path) -> PathBuf {
    data_dir.join(MODE_FILE)
}

/// The mode the file names: `Ok(None)` when there is no file or it is empty
/// (the base config), `Err` when it holds anything but one mode name.
pub fn read_mode(data_dir: &Path) -> Result<Option<String>, String> {
    let path = mode_path(data_dir);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    let name = text.strip_suffix('\n').unwrap_or(&text);
    if name.is_empty() {
        Ok(None)
    } else if is_name(name) {
        Ok(Some(name.to_string()))
    } else {
        Err(format!(
            "{}: must hold one mode name matching [a-z][a-z0-9-]*",
            path.display()
        ))
    }
}

/// Writes `name` as the active mode: a private temp file renamed over the
/// mode file, so a reader sees the old name or the new one.
pub fn write_mode(data_dir: &Path, name: &str) -> Result<(), String> {
    let path = mode_path(data_dir);
    let temp = data_dir.join(format!(".{MODE_FILE}.{}", std::process::id()));
    let written = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&temp)
        .and_then(|mut file| {
            file.write_all(format!("{name}\n").as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&temp, &path));
    written.map_err(|error| {
        let _ = fs::remove_file(&temp);
        format!("write {}: {error}", path.display())
    })
}

/// Removes the mode file: the base config at the next start.
pub fn clear_mode(data_dir: &Path) -> Result<(), String> {
    let path = mode_path(data_dir);
    match fs::remove_file(&path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("remove {}: {error}", path.display()))
        }
        _ => Ok(()),
    }
}

/// The config the daemon boots on.
pub struct Boot {
    pub config: FleetConfig,
    /// Why the mode named by the file could not load; the config is then the
    /// base one and launches are held.
    pub error: Option<String>,
}

/// Checks the config under the mode the file names, or the base config with
/// the reason when that mode cannot load. A base config that fails too
/// refuses the start, as it does without modes.
pub fn boot(config_dir: &Path, data_dir: &Path, registry: &ToolRegistry) -> Result<Boot, String> {
    let named = match read_mode(data_dir) {
        Ok(None) => {
            return check_start_in(config_dir, registry, None, None).map(|config| Boot {
                config,
                error: None,
            });
        }
        Ok(Some(name)) => check_start_in(config_dir, registry, None, Some(&name)),
        Err(error) => Err(error),
    };
    match named {
        Ok(config) => Ok(Boot {
            config,
            error: None,
        }),
        Err(error) => check_start_in(config_dir, registry, None, None).map(|config| Boot {
            config,
            error: Some(error),
        }),
    }
}

/// Checks the config a restart would boot on: the mode the file names now.
/// Unlike `boot`, a mode that cannot load refuses, so a restart never lands
/// on a held daemon.
pub fn check_next(
    config_dir: &Path,
    data_dir: &Path,
    registry: &ToolRegistry,
) -> Result<FleetConfig, String> {
    let mode = read_mode(data_dir)?;
    check_start_in(config_dir, registry, None, mode.as_deref())
}

pub(super) fn env_value<'a>(env: &'a [(String, String)], key: &str) -> Option<&'a str> {
    env.iter()
        .rev()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
}

fn home_setting<'a>(
    kind: TranscriptKind,
    configured: &'a Option<String>,
    env: &'a [(String, String)],
) -> Option<&'a str> {
    configured
        .as_deref()
        .or_else(|| env_value(env, kind.home_env()))
}

/// A mode setting takes precedence over the daemon's base environment.
pub fn homes_env(homes: &ConfiguredHomes, env: &[(String, String)]) -> Vec<(String, String)> {
    [
        (TranscriptKind::Claude, &homes.claude),
        (TranscriptKind::Codex, &homes.codex),
        (TranscriptKind::Pi, &homes.pi),
    ]
    .into_iter()
    .filter_map(|(kind, home)| {
        let key = kind.home_env();
        let value = home_setting(kind, home, env)?;
        Some((key.to_string(), value.to_string()))
    })
    .collect()
}

/// Every home folder of the active config, the base one and each mode's
/// overrides: what a sandbox must protect whichever mode runs.
pub fn all_homes(active: &FleetConfig, base: Option<&FleetConfig>) -> Vec<String> {
    let mut homes: Vec<String> = std::iter::once(&active.homes)
        .chain(base.map(|base| &base.homes))
        .chain(active.modes.values().map(|mode| &mode.homes))
        .flat_map(|homes| [&homes.claude, &homes.codex, &homes.pi])
        .flatten()
        .cloned()
        .collect();
    homes.sort();
    homes.dedup();
    homes
}

/// The configs sessions resolve under, by mode name (`None` = base), loaded
/// from today's `fleet.toml` once each for the daemon's life.
pub struct ModeConfigs {
    config_dir: PathBuf,
    loaded: RefCell<BTreeMap<Option<String>, Option<Rc<FleetConfig>>>>,
}

impl ModeConfigs {
    pub fn new(config_dir: &Path, active: &FleetConfig) -> Self {
        let configs = Self {
            config_dir: config_dir.to_path_buf(),
            loaded: RefCell::default(),
        };
        configs
            .loaded
            .borrow_mut()
            .insert(active.mode.clone(), Some(Rc::new(active.clone())));
        configs
    }

    /// Nothing pinned: every mode loads from `fleet.toml` as it is now, as a
    /// daemon restarted on it would.
    pub fn unpinned(config_dir: &Path) -> Self {
        Self {
            config_dir: config_dir.to_path_buf(),
            loaded: RefCell::default(),
        }
    }

    /// The config under `mode`, or `None` when it no longer loads (a mode
    /// removed from `fleet.toml` since the session started).
    pub fn get(&self, mode: Option<&str>) -> Option<Rc<FleetConfig>> {
        let key = mode.map(str::to_string);
        if let Some(config) = self.loaded.borrow().get(&key) {
            return config.clone();
        }
        let config = load_config_in(&self.config_dir, &Overlay::new(), mode)
            .ok()
            .map(Rc::new);
        self.loaded.borrow_mut().insert(key, config.clone());
        config
    }

    pub fn has_failures(&self) -> bool {
        self.loaded.borrow().values().any(Option::is_none)
    }
}

/// What a session launches with under one config: the profile and the home
/// folder of its harness kind (the account it signs in with).
type Launch = (HarnessProfile, Option<String>);

fn home_of(homes: &ConfiguredHomes, kind: HarnessKind) -> Option<String> {
    match kind {
        HarnessKind::Claude => homes.claude.clone(),
        HarnessKind::Codex => homes.codex.clone(),
        HarnessKind::Pi => homes.pi.clone(),
    }
}

fn launch(config: &FleetConfig, harness: HarnessProfile) -> Launch {
    let home = home_of(&config.homes, harness.kind);
    (harness, home)
}

/// The launch configuration that mode changes compare.
fn launch_value((harness, home): &Launch) -> serde_json::Value {
    serde_json::json!({ "harness": harness_value(harness), "home": home })
}

/// Keep the resolved default for later trace discovery. The configured
/// value is separate so older launches still compare across modes.
fn launch_text(launch: &Launch, defaults: &Homes) -> String {
    let mut value = launch_value(launch);
    if launch.1.is_none() {
        let kind = match launch.0.kind {
            HarnessKind::Claude => TranscriptKind::Claude,
            HarnessKind::Codex => TranscriptKind::Codex,
            HarnessKind::Pi => TranscriptKind::Pi,
        };
        value["traceHome"] = serde_json::json!(defaults.of(kind));
    }
    value.to_string()
}

pub(super) fn transcript_homes(homes: &ConfiguredHomes, env: &[(String, String)]) -> Homes {
    let home = |kind, configured| home_setting(kind, configured, env).map(str::to_string);
    resolve_homes(
        &ConfiguredHomes {
            claude: home(TranscriptKind::Claude, &homes.claude),
            codex: home(TranscriptKind::Codex, &homes.codex),
            pi: home(TranscriptKind::Pi, &homes.pi),
        },
        env_value(env, "HOME"),
    )
}

pub(super) fn claude_trust_file(homes: &ConfiguredHomes, env: &[(String, String)]) -> PathBuf {
    // Claude stores its trust file at HOME unless it has a config directory.
    let home = home_setting(TranscriptKind::Claude, &homes.claude, env)
        .or_else(|| env_value(env, "HOME"))
        .map_or_else(homedir, str::to_string);
    Path::new(&home).join(".claude.json")
}

/// The thread's launch under `config` for a session on `profile`: that
/// profile (a follow-up drops the thread's model and effort), else
/// the thread's, else the project default, then `session_harness`. A named
/// profile gives the kind under `config`: boot reconciles the thread's stored
/// kind to the active config, so it no longer tells the kind it started on.
fn thread_launch(
    config: &FleetConfig,
    project: &str,
    profile: Option<&str>,
    follow_up: bool,
    thread: &SessionThread,
) -> Option<Launch> {
    let project = config.projects.iter().find(|spec| spec.slug == project)?;
    let profile = profile
        .map(str::to_string)
        .or_else(|| thread.profile.clone());
    let named = profile.as_ref().and_then(|name| config.profiles.get(name));
    let thread = SessionThread {
        harness: named.map_or(thread.harness, |named| Some(named.kind)),
        profile,
        model: thread.model.clone().filter(|_| !follow_up),
        effort: thread.effort.clone().filter(|_| !follow_up),
        ..thread.clone()
    };
    let base = named.unwrap_or(&project.thread_harness);
    Some(launch(config, session_harness(base, &thread)))
}

/// The pane an exchange runs, as the exchange resolves it (its `paneProfile`
/// when it names one, else its harness).
fn agent_launch(config: &FleetConfig, agent: &str) -> Option<Launch> {
    let agent = config.agents.iter().find(|spec| spec.name == agent)?;
    let (harness, _) =
        super::daemon::exchange_agent_profile(agent, &config.profiles, Path::new(""));
    Some(launch(config, harness))
}

/// The move rule: a session is affected when it started under another mode
/// than the active one and its launch differs from the one under the active
/// config. The started side is the launch the session recorded at start; a
/// session without one (begun before migration 70) takes its mode's config,
/// and is affected when that mode no longer loads.
pub struct Moves {
    configs: Rc<ModeConfigs>,
    active: Option<String>,
    trace_homes: Homes,
}

impl Moves {
    pub fn new(configs: Rc<ModeConfigs>, active: Option<String>, env: &[(String, String)]) -> Self {
        Self {
            configs,
            active,
            trace_homes: transcript_homes(&ConfiguredHomes::default(), env),
        }
    }

    fn differs(
        &self,
        session: &SessionRecord,
        of: impl Fn(&FleetConfig) -> Option<Launch>,
    ) -> bool {
        if session.mode == self.active {
            return false;
        }
        let Some(active) = self.configs.get(self.active.as_deref()) else {
            return false;
        };
        let now = of(&active);
        if let Some(recorded) = &session.launch {
            let Ok(mut recorded) = serde_json::from_str::<serde_json::Value>(recorded) else {
                return true;
            };
            if let Some(fields) = recorded.as_object_mut() {
                fields.remove("traceHome");
            }
            return now.as_ref().map(launch_value).as_ref() != Some(&recorded);
        }
        match self.configs.get(session.mode.as_deref()) {
            None => true,
            Some(started) => of(&started) != now,
        }
    }

    /// The launch an exchange pane of `agent` records, under the active
    /// config.
    pub fn agent_record(&self, agent: &str) -> Option<String> {
        let active = self.configs.get(self.active.as_deref())?;
        agent_launch(&active, agent)
            .as_ref()
            .map(|one| launch_text(one, &self.trace_homes))
    }

    /// The launch a session of `thread` on `profile` records, under the
    /// active config.
    pub fn thread_record(
        &self,
        project: &str,
        profile: Option<&str>,
        follow_up: bool,
        thread: &SessionThread,
    ) -> Option<String> {
        let active = self.configs.get(self.active.as_deref())?;
        thread_launch(&active, project, profile, follow_up, thread)
            .as_ref()
            .map(|one| launch_text(one, &self.trace_homes))
    }

    /// An exchange session of agent `session.agent`.
    pub fn agent(&self, session: &SessionRecord) -> bool {
        let Some(agent) = session.agent.as_deref() else {
            return false;
        };
        self.differs(session, |config| agent_launch(config, agent))
    }

    /// A session of `thread`, in project `project`.
    pub fn thread(&self, session: &SessionRecord, project: &str, thread: &SessionThread) -> bool {
        self.differs(session, |config| {
            thread_launch(
                config,
                project,
                session.profile.as_deref(),
                session.follow_up,
                thread,
            )
        })
    }

    /// The open pane sessions affected now, threads and exchanges.
    pub fn stale(&self, storage: &Storage) -> Result<usize, StorageError> {
        let mut count = 0;
        for session in storage.open_sessions()? {
            if session.kind != SessionKind::Pane || session.mode == self.active {
                continue;
            }
            let moved = match session.thread.as_deref() {
                Some(id) => match storage.thread(id)? {
                    Some(thread) => {
                        self.thread(&session, &thread.project, &SessionThread::from(&thread))
                    }
                    None => false,
                },
                None => self.agent(&session),
            };
            count += usize::from(moved);
        }
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A config dir whose base Claude home is `work` and whose modes are
    /// `perso` (Claude home `perso`) and `away` (Codex home `away`).
    fn config_dir(root: &Path) -> PathBuf {
        for home in ["work", "perso", "away"] {
            fs::create_dir_all(root.join(home)).unwrap();
        }
        let config = root.join("config");
        fs::create_dir_all(&config).unwrap();
        let home = |name: &str| root.join(name).display().to_string();
        fs::write(
            config.join("fleet.toml"),
            format!(
                "timezone = \"UTC\"\n[binaries]\nherdr = \"/bin/sh\"\n[homes]\nclaude = \"{}\"\n[modes.perso]\nhomes.claude = \"{}\"\n[modes.away]\nhomes.codex = \"{}\"\n",
                home("work"),
                home("perso"),
                home("away")
            ),
        )
        .unwrap();
        config
    }

    #[test]
    fn lists_every_home_of_base_and_modes_and_the_env_of_one() {
        let root = tempfile::tempdir().unwrap();
        let config = config_dir(root.path());
        let configs = ModeConfigs::new(
            &config,
            &load_config_in(&config, &Overlay::new(), Some("perso")).unwrap(),
        );
        let active = configs.get(Some("perso")).unwrap();
        let base = configs.get(None).unwrap();
        let home = |name: &str| root.path().join(name).display().to_string();
        assert_eq!(
            all_homes(&active, Some(&base)),
            [home("away"), home("perso"), home("work")]
        );
        let env = [
            ("CLAUDE_CONFIG_DIR".into(), home("away")),
            ("CODEX_HOME".into(), home("codex")),
        ];
        assert_eq!(
            homes_env(&active.homes, &env),
            [
                ("CLAUDE_CONFIG_DIR".into(), home("perso")),
                ("CODEX_HOME".into(), home("codex")),
            ]
        );
        assert_eq!(
            homes_env(&active.homes, &[]),
            [("CLAUDE_CONFIG_DIR".into(), home("perso"))]
        );
        assert!(configs.get(Some("ghost")).is_none());
    }

    #[test]
    fn a_pinned_mode_keeps_its_boot_config_and_an_unpinned_one_reads_the_file() {
        let root = tempfile::tempdir().unwrap();
        let config = config_dir(root.path());
        let booted = load_config_in(&config, &Overlay::new(), Some("perso")).unwrap();
        let toml = config.join("fleet.toml");
        let edited = fs::read_to_string(&toml).unwrap().replace(
            &root.path().join("perso").display().to_string(),
            &root.path().join("away").display().to_string(),
        );
        fs::write(&toml, edited).unwrap();
        let claude =
            |configs: &ModeConfigs| configs.get(Some("perso")).unwrap().homes.claude.clone();
        let home = |name: &str| Some(root.path().join(name).display().to_string());
        assert_eq!(claude(&ModeConfigs::new(&config, &booted)), home("perso"));
        assert_eq!(claude(&ModeConfigs::unpinned(&config)), home("away"));
    }

    #[test]
    fn reads_and_writes_the_mode_file() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_mode(dir.path()), Ok(None));
        fs::write(dir.path().join(MODE_FILE), "").unwrap();
        assert_eq!(read_mode(dir.path()), Ok(None));
        write_mode(dir.path(), "perso").unwrap();
        assert_eq!(read_mode(dir.path()), Ok(Some("perso".to_string())));
        let mode = fs::metadata(dir.path().join(MODE_FILE)).unwrap();
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(&mode.permissions()) & 0o777,
            0o600
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        for bad in ["Perso\n", "a b", "perso\n\n", "../x"] {
            fs::write(dir.path().join(MODE_FILE), bad).unwrap();
            assert!(read_mode(dir.path()).is_err(), "{bad:?}");
        }
    }

    /// Base: Claude home `work`, profiles `main` (claude), `lean` (pi) and
    /// `review`; agents `chief` (main) and `local` (lean); project `ops` on
    /// `main` with follow-up `review`. Mode `perso` moves the Claude home
    /// only; mode `cheap` changes profile `main` only.
    fn moves_dir(root: &Path) -> PathBuf {
        for home in ["work", "perso"] {
            fs::create_dir_all(root.join(home)).unwrap();
        }
        let config = root.join("config");
        for dir in ["agents", "projects"] {
            fs::create_dir_all(config.join(dir)).unwrap();
        }
        let home = |name: &str| root.join(name).display().to_string();
        fs::write(
            config.join("fleet.toml"),
            format!(
                "timezone = \"UTC\"\n[binaries]\nherdr = \"/bin/sh\"\nclaude = \"/bin/sh\"\npi = \"/bin/sh\"\n[homes]\nclaude = \"{}\"\n[profiles.main]\nkind = \"claude\"\n[profiles.lean]\nkind = \"pi\"\nmodel = \"zai/glm-5.4\"\n[profiles.review]\nkind = \"claude\"\nmodel = \"claude-opus-5-5\"\n[modes.perso]\nhomes.claude = \"{}\"\n[modes.cheap.profiles.main]\nkind = \"claude\"\nmodel = \"claude-sonnet-5-5\"\n",
                home("work"),
                home("perso")
            ),
        )
        .unwrap();
        for (name, profile) in [("chief", "main"), ("local", "lean")] {
            fs::write(
                config.join("agents").join(format!("{name}.md")),
                format!("---\nharness: {profile}\n---\nYou help.\n"),
            )
            .unwrap();
        }
        fs::write(
            config.join("agents/paned.md"),
            "---\nharness: lean\npaneProfile: main\n---\nYou help.\n",
        )
        .unwrap();
        fs::write(
            config.join("projects/ops.md"),
            "---\ngoal: g\ndir: /w\nthreadHarness: main\nfollowUpProfile: review\n---\nBe careful.\n",
        )
        .unwrap();
        config
    }

    fn session(mode: Option<&str>, agent: Option<&str>, profile: Option<&str>) -> SessionRecord {
        SessionRecord {
            id: "s1".into(),
            run_id: 1,
            kind: SessionKind::Pane,
            harness: "claude".into(),
            agent: agent.map(str::to_string),
            chain: None,
            stack: Vec::new(),
            agent_name: None,
            cwd: None,
            thread: agent.is_none().then(|| "t1".to_string()),
            workspace_id: None,
            pane_id: None,
            pid: None,
            pid_started_at_ms: None,
            started_at: "2026-11-26T00:00:00Z".into(),
            ended_at: None,
            outcome: None,
            exit_code: None,
            tokens: None,
            profile: profile.map(str::to_string),
            stage: None,
            runtime: None,
            mode: mode.map(str::to_string),
            follow_up: false,
            launch: None,
        }
    }

    fn thread(profile: Option<&str>, model: Option<&str>) -> SessionThread {
        SessionThread {
            id: "t1".into(),
            slug: "fix".into(),
            dir: "/w/fix".into(),
            kind: crate::storage::db::ThreadKind::Thread,
            harness: None,
            profile: profile.map(str::to_string),
            model: model.map(str::to_string),
            effort: None,
        }
    }

    fn moves_under(config: &Path, active: Option<&str>) -> Moves {
        let loaded = load_config_in(config, &Overlay::new(), active).unwrap();
        Moves::new(
            Rc::new(ModeConfigs::new(config, &loaded)),
            active.map(str::to_string),
            &[],
        )
    }

    #[test]
    fn moves_an_account_change_and_keeps_a_pi_agent() {
        let root = tempfile::tempdir().unwrap();
        let config = moves_dir(root.path());
        let perso = moves_under(&config, Some("perso"));
        assert!(perso.agent(&session(None, Some("chief"), None)));
        assert!(!perso.agent(&session(None, Some("local"), None)));
        assert!(!perso.agent(&session(Some("perso"), Some("chief"), None)));
        let main = thread(Some("main"), None);
        assert!(perso.thread(&session(None, None, Some("main")), "ops", &main));
    }

    #[test]
    fn moves_a_profile_change_and_a_legacy_row() {
        let root = tempfile::tempdir().unwrap();
        let config = moves_dir(root.path());
        let cheap = moves_under(&config, Some("cheap"));
        assert!(cheap.agent(&session(None, Some("chief"), None)));
        assert!(!cheap.agent(&session(None, Some("local"), None)));
        // Its pane runs `main`, which `cheap` changes; its pi harness does not.
        assert!(cheap.agent(&session(None, Some("paned"), None)));
        // A legacy row: no recorded profile, the project default.
        let default = thread(None, None);
        assert!(cheap.thread(&session(None, None, None), "ops", &default));
        // A thread model set by the owner wins on both sides.
        let pinned = thread(None, Some("claude-haiku-5-5"));
        assert!(!cheap.thread(&session(None, None, None), "ops", &pinned));
        // A follow-up session on `review`, which `cheap` leaves alone.
        let follow_up = |profile| SessionRecord {
            follow_up: true,
            ..session(None, None, Some(profile))
        };
        assert!(!cheap.thread(&follow_up("review"), "ops", &default));
        // A follow-up on the thread's own profile drops its pinned model, so
        // the profile change in `cheap` reaches it.
        let own = thread(Some("main"), Some("claude-haiku-5-5"));
        assert!(!cheap.thread(&session(None, None, Some("main")), "ops", &own));
        assert!(cheap.thread(&follow_up("main"), "ops", &own));
    }

    #[test]
    fn moves_back_and_forth_and_a_mode_that_no_longer_loads() {
        let root = tempfile::tempdir().unwrap();
        let config = moves_dir(root.path());
        let base = moves_under(&config, None);
        let chief = |mode| session(mode, Some("chief"), None);
        assert!(base.agent(&chief(Some("perso"))));
        assert!(!base.agent(&chief(None)));
        let perso = moves_under(&config, Some("perso"));
        assert!(!perso.agent(&chief(Some("perso"))));
        assert!(perso.agent(&chief(Some("cheap"))));
        assert!(perso.agent(&chief(Some("ghost"))));
    }

    #[test]
    fn a_launch_records_its_default_trace_home() {
        let launch = (
            HarnessProfile {
                kind: HarnessKind::Codex,
                model: None,
                args: None,
                context_limit: None,
            },
            None,
        );
        let env = [
            ("HOME".into(), "/owner".into()),
            ("CODEX_HOME".into(), "/isolated".into()),
        ];
        let defaults = ConfiguredHomes::default();
        let record: serde_json::Value =
            serde_json::from_str(&launch_text(&launch, &transcript_homes(&defaults, &env)))
                .unwrap();
        assert_eq!(record["traceHome"], "/isolated");
        assert_eq!(
            transcript_homes(&defaults, &env[..1]).codex,
            "/owner/.codex"
        );
        assert_eq!(
            transcript_homes(&defaults, &[]),
            resolve_homes(&defaults, None)
        );
        assert!(record["home"].is_null());
        assert!(launch_value(&launch).get("traceHome").is_none());
    }

    #[test]
    fn claude_trust_uses_the_configuration_directory_before_the_account_home() {
        let env = [
            ("HOME".into(), "/owner".into()),
            ("CLAUDE_CONFIG_DIR".into(), "/isolated".into()),
        ];
        let mut homes = ConfiguredHomes::default();
        assert_eq!(
            claude_trust_file(&homes, &env[..1]),
            Path::new("/owner/.claude.json")
        );
        assert_eq!(
            claude_trust_file(&homes, &env),
            Path::new("/isolated/.claude.json")
        );
        homes.claude = Some("/configured".into());
        assert_eq!(
            claude_trust_file(&homes, &env),
            Path::new("/configured/.claude.json")
        );
    }

    #[test]
    fn moves_by_the_recorded_launch_when_its_mode_was_edited_since() {
        let root = tempfile::tempdir().unwrap();
        let config = moves_dir(root.path());
        let perso = moves_under(&config, Some("perso"));
        let cheap = moves_under(&config, Some("cheap"));
        let chief = perso.agent_record("chief").unwrap();
        let sonnet = cheap.agent_record("chief").unwrap();
        let ops = thread(Some("main"), None);
        let threaded = perso
            .thread_record("ops", Some("main"), false, &ops)
            .unwrap();
        let home = |name: &str| root.path().join(name).display().to_string();
        let toml = config.join("fleet.toml");
        let text = fs::read_to_string(&toml).unwrap();
        fs::write(
            &toml,
            text.replace(&home("perso"), &home("work")).replace(
                "[modes.cheap.profiles.main]\nkind = \"claude\"\nmodel = \"claude-sonnet-5-5\"\n",
                "[modes.cheap]\n",
            ),
        )
        .unwrap();
        let base = moves_under(&config, None);
        let recorded = |mode, launch: Option<String>, agent: Option<&str>| SessionRecord {
            launch,
            ..session(Some(mode), agent, Some("main"))
        };
        // The home perso launched with, though perso now shares base's.
        assert!(!base.agent(&recorded("perso", None, Some("chief"))));
        assert!(base.agent(&recorded("perso", Some(chief), Some("chief"))));
        assert!(base.thread(&recorded("perso", Some(threaded), None), "ops", &ops));
        // The model cheap launched with, though cheap no longer changes it.
        assert!(!base.agent(&recorded("cheap", None, Some("chief"))));
        assert!(base.agent(&recorded("cheap", Some(sonnet), Some("chief"))));
        // A recorded launch the active config gives again does not move.
        let same = base.agent_record("chief").unwrap();
        assert!(!base.agent(&recorded("perso", Some(same), Some("chief"))));
    }
}
