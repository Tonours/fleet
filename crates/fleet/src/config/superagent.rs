use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Off,
    #[default]
    Observe,
    Auto,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Observe => "observe",
            Self::Auto => "auto",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Admission {
    Explicit,
    #[default]
    Candidate,
    Ignore,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct SourcePolicy {
    pub mode: Mode,
    pub admission: Admission,
    pub allow: Vec<String>,
}

impl SourcePolicy {
    pub fn admit(&self, key: &str, explicit: bool) -> Mode {
        if self.admission == Admission::Ignore
            || (self.admission == Admission::Explicit && !explicit)
            || !self.allow.iter().any(|allowed| {
                key == allowed
                    || key
                        .strip_prefix(allowed)
                        .is_some_and(|rest| rest.starts_with([':', '#']))
            })
        {
            return Mode::Off;
        }
        self.mode
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct WatchdogConfig {
    pub enabled: bool,
    pub recover: bool,
    pub restart_daemon: bool,
    pub restart_stalled_daemon: bool,
    pub interval_seconds: u64,
    pub stale_seconds: u64,
    pub confirmations: u32,
    pub max_recoveries: u32,
}

impl Default for WatchdogConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            recover: false,
            restart_daemon: false,
            restart_stalled_daemon: false,
            interval_seconds: 60,
            stale_seconds: 600,
            confirmations: 2,
            max_recoveries: 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct SuperagentConfig {
    pub version: u32,
    pub router: bool,
    pub sources: BTreeMap<String, SourcePolicy>,
    pub watchdog: WatchdogConfig,
    pub ahead: AheadConfig,
}

impl Default for SuperagentConfig {
    fn default() -> Self {
        Self {
            version: 1,
            router: false,
            sources: BTreeMap::new(),
            watchdog: WatchdogConfig::default(),
            ahead: AheadConfig::default(),
        }
    }
}

impl SuperagentConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err("version must be 1".into());
        }
        for (source, policy) in &self.sources {
            if !["slack", "github", "linear"].contains(&source.as_str()) {
                return Err(format!(
                    "unknown proactive source {source}: expected slack, github or linear"
                ));
            }
            if policy.mode != Mode::Off && policy.allow.is_empty() {
                return Err(format!(
                    "sources.{source}.allow must explicitly name at least one source key"
                ));
            }
            if policy
                .allow
                .iter()
                .any(|key| key.is_empty() || key.len() > 1024 || key.chars().any(char::is_control))
            {
                return Err(format!("sources.{source}.allow contains an invalid key"));
            }
        }
        let wd = &self.watchdog;
        if !(10..=3600).contains(&wd.interval_seconds)
            || !(60..=86400).contains(&wd.stale_seconds)
            || !(2..=10).contains(&wd.confirmations)
            || !(1..=5).contains(&wd.max_recoveries)
        {
            return Err("watchdog requires interval_seconds 10..3600, stale_seconds 60..86400, confirmations 2..10 and max_recoveries 1..5".into());
        }
        if (wd.recover || wd.restart_daemon || wd.restart_stalled_daemon) && !wd.enabled {
            return Err("watchdog recovery requires enabled = true".into());
        }
        self.ahead.validate()?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct AheadConfig {
    pub enabled: bool,
    pub publish: bool,
    pub daily_limit: u32,
    pub rules: Vec<AheadRule>,
}

impl Default for AheadConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            publish: false,
            daily_limit: 1,
            rules: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AheadRule {
    pub repo: String,
    pub path: String,
    #[serde(default)]
    pub mode: Mode,
    #[serde(default)]
    pub ci: bool,
    pub issue_label: Option<String>,
    pub command: Vec<String>,
    pub failure_contains: String,
    pub files: Vec<String>,
    #[serde(default)]
    pub read_paths: Vec<String>,
    #[serde(default = "ahead_timeout")]
    pub timeout_seconds: u64,
}

fn ahead_timeout() -> u64 {
    600
}

pub fn source_file(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 1024
        && !path.chars().any(char::is_control)
        && !path.contains('\\')
        && !path.starts_with('/')
        && path.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && !part.to_ascii_lowercase().starts_with(".git")
        })
}

pub fn github_repo(repo: &str) -> bool {
    let parts: Vec<_> = repo.split('/').collect();
    parts.len() == 2
        && parts.iter().all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && part.len() <= 100
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        })
}

impl AheadConfig {
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=20).contains(&self.daily_limit) || (self.publish && !self.enabled) {
            return Err("ahead requires daily_limit 1..20; publish requires enabled=true".into());
        }
        let mut repos = std::collections::HashSet::new();
        for rule in &self.rules {
            if !github_repo(&rule.repo)
                || !repos.insert(&rule.repo)
                || !std::path::Path::new(&rule.path).is_absolute()
                || rule.path.chars().any(char::is_control)
                || rule.command.is_empty()
                || !std::path::Path::new(&rule.command[0]).is_absolute()
                || rule.command.iter().any(|arg| arg.contains('\0'))
                || rule.failure_contains.trim().is_empty()
                || rule.failure_contains.len() > 4096
                || rule.failure_contains.contains('\0')
                || !(1..=3600).contains(&rule.timeout_seconds)
                || rule.files.is_empty()
                || rule.files.len() > 64
                || rule.files.iter().any(|path| !source_file(path))
                || rule
                    .files
                    .iter()
                    .collect::<std::collections::HashSet<_>>()
                    .len()
                    != rule.files.len()
                || (!rule.ci
                    && rule
                        .issue_label
                        .as_ref()
                        .is_none_or(|label| label.trim().is_empty()))
                || rule
                    .issue_label
                    .as_ref()
                    .is_some_and(|label| label.len() > 100 || label.chars().any(char::is_control))
                || rule.read_paths.iter().any(|path| {
                    !std::path::Path::new(path).is_absolute()
                        || path.chars().any(char::is_control)
                        || path == "/"
                })
            {
                return Err(format!(
                    "ahead rule {}: invalid repo/path/source/command/marker/files/read_paths/timeout",
                    rule.repo
                ));
            }
        }
        if self.enabled && self.rules.is_empty() {
            return Err("ahead.enabled requires at least one explicit rule".into());
        }
        Ok(())
    }
}
