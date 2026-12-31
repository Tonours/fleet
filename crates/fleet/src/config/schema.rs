//! Hand-written validators over `serde_json::Value`. Each reports its issues
//! by path, shape keys first and unrecognized keys last.

use super::cron::parse_cron;
use super::superagent::SuperagentConfig;
use crate::harness::kinds::with_effort;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

pub const HARNESS_KINDS: [HarnessKind; 3] =
    [HarnessKind::Pi, HarnessKind::Claude, HarnessKind::Codex];
pub const AUTONOMY_LEVELS: [AutonomyLevel; 4] = [
    AutonomyLevel::Observe,
    AutonomyLevel::Prepare,
    AutonomyLevel::Propose,
    AutonomyLevel::Act,
];
pub const WAKE_RULES: [WakeRule; 6] = [
    WakeRule::ChecksFailed,
    WakeRule::ChecksPassed,
    WakeRule::ReviewCommented,
    WakeRule::QuestionAnswered,
    WakeRule::Worker,
    WakeRule::IdleLadder,
];

/// `NAME_PATTERN`: `^[a-z][a-z0-9-]*$`.
pub fn is_name(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|first| first.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HarnessKind {
    Pi,
    Claude,
    Codex,
}

impl HarnessKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pi => "pi",
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }
}

impl serde::Serialize for HarnessKind {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AutonomyLevel {
    Observe,
    Prepare,
    Propose,
    Act,
}

impl AutonomyLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Observe => "observe",
            Self::Prepare => "prepare",
            Self::Propose => "propose",
            Self::Act => "act",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeRule {
    ChecksFailed,
    ChecksPassed,
    ReviewCommented,
    QuestionAnswered,
    Worker,
    IdleLadder,
}

impl WakeRule {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ChecksFailed => "checks-failed",
            Self::ChecksPassed => "checks-passed",
            Self::ReviewCommented => "review-commented",
            Self::QuestionAnswered => "question-answered",
            Self::Worker => "worker",
            Self::IdleLadder => "idle-ladder",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessProfile {
    pub kind: HarnessKind,
    pub model: Option<String>,
    pub args: Option<Vec<String>>,
    pub context_limit: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatchUp {
    Latest,
    Skip,
}

impl CatchUp {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Latest => "latest",
            Self::Skip => "skip",
        }
    }
}

/// The TS union also has `inbound`, but the schema refuses it on every
/// input ("inbound triggers come after v1"), so no value can carry it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trigger {
    Schedule {
        id: String,
        cron: String,
        catch_up: CatchUp,
        description: Option<String>,
    },
    Poll {
        id: String,
        source: String,
        every_ms: u64,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Runtime {
    #[default]
    Herdr,
    Hc,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Binaries {
    pub node: Option<String>,
    pub herdr: Option<String>,
    pub hc: Option<String>,
    pub herdr_app: Option<String>,
    pub git: String,
    pub gh: Option<String>,
    pub claude: Option<String>,
    pub codex: Option<String>,
    pub pi: Option<String>,
    pub curl: Option<String>,
    pub security: Option<String>,
}

impl Binaries {
    /// Configured binaries in schema key order (`git` always present; legacy `node` ignored).
    pub fn entries<'a>(&'a self) -> Vec<(&'static str, &'a str)> {
        let optional =
            |key: &'static str, value: &'a Option<String>| value.as_deref().map(|path| (key, path));
        [
            optional("herdr", &self.herdr),
            optional("hc", &self.hc),
            optional("herdr-app", &self.herdr_app),
            Some(("git", self.git.as_str())),
            optional("gh", &self.gh),
            optional("claude", &self.claude),
            optional("codex", &self.codex),
            optional("pi", &self.pi),
            optional("curl", &self.curl),
            optional("security", &self.security),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// The `curl` the Linear intake runs: configured, else the system one.
    pub fn curl(&self) -> &str {
        self.curl.as_deref().unwrap_or("/usr/bin/curl")
    }

    /// The command that reads the secrets of `[linear]`, `[slack]` and `[firebase]`:
    /// configured, else the system one.
    pub fn security(&self) -> &str {
        self.security
            .as_deref()
            .unwrap_or(if cfg!(target_os = "linux") {
                "/usr/bin/secret-tool"
            } else {
                "/usr/bin/security"
            })
    }

    /// `binaries[kind]` for a harness kind.
    pub fn harness(&self, kind: HarnessKind) -> Option<&str> {
        match kind {
            HarnessKind::Pi => self.pi.as_deref(),
            HarnessKind::Claude => self.claude.as_deref(),
            HarnessKind::Codex => self.codex.as_deref(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfiguredHomes {
    pub claude: Option<String>,
    pub codex: Option<String>,
    pub pi: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sources {
    pub routines: Option<String>,
    pub review_watch: Option<String>,
}

/// `fleet.toml` `[council]`: the review skills the council task names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CouncilSkills {
    pub auto_verdict: bool,
    pub verify_fixes: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reviews {
    pub agent: Option<String>,
    pub trusted_requester_ids: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Github {
    pub orgs: Vec<String>,
}

/// `fleet.toml` `[relay]`: the plan adversaries of a relay thread, in order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Relay {
    pub adversaries: Vec<String>,
}

/// The tokens one thread may spend in a local day before the owner is told.
pub const THREAD_TOKENS_PER_DAY: u64 = 5_000_000;

/// `fleet.toml` `[alerts]`: when the owner is told of a spend; never a stop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alerts {
    /// Fresh tokens one thread spends in a local day before the alert; `0` is off.
    pub thread_tokens_per_day: u64,
}

impl Default for Alerts {
    fn default() -> Self {
        Self {
            thread_tokens_per_day: THREAD_TOKENS_PER_DAY,
        }
    }
}

/// `fleet.toml` `[linear]`: the intake of the owner's Linear tickets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinearConfig {
    /// The triage agent (harness kind `claude`).
    pub agent: String,
    /// The intake project: no repos, where the coordinators live.
    pub project: String,
    /// The Keychain service holding the API key.
    pub keychain: String,
}

/// `fleet.toml` `[slack]`: the owner's Slack bot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlackConfig {
    /// The owner's Slack user id.
    pub owner: String,
    pub channel: Option<String>,
    /// Channel whose human PR announcements Fleet reads; it posts there only the reply
    /// telling a reviewer their feedback is fixed.
    pub tech_pr_channel: Option<String>,
    /// Optional destination for owner-confirmed first review requests.
    pub review_request_channel: Option<String>,
    pub review_followup: bool,
    /// `[slack.users]`: GitHub login, lowercased, to Slack user id.
    pub users: BTreeMap<String, String>,
    /// Tell a reviewer on Slack once the fix of their feedback is pushed and resolved.
    pub fixed_notice: bool,
    /// The fixed notice's text, after the PR link when one leads it.
    pub fixed_notice_text: String,
    /// The Keychain service holding the bot token.
    pub bot_keychain: String,
    /// The Keychain service holding the app-level token.
    pub app_keychain: String,
    /// Minutes of the day, start and end, of the quiet window (it may wrap midnight).
    pub quiet: Option<(u16, u16)>,
    pub mute: Vec<String>,
    pub digest: Vec<String>,
    /// One or two local minutes of the day when the digest is posted.
    pub digest_at: Vec<u16>,
    /// Up to four local minutes of the day, sorted, when the PR recap is computed; empty is off.
    pub recap_at: Vec<u16>,
    pub progress: bool,
    /// Minutes of silence after which the dead-man warning fires.
    pub silent_after: Option<u32>,
    /// The app runs in Slack's agent container (`agent_view`).
    pub agent: bool,
    /// The project of a review asked from Slack whose repo no project lists.
    pub review_project: Option<String>,
    /// The project of an investigation asked from Slack that cites no listed repo or mapped ticket.
    pub investigate_project: Option<String>,
    /// Extra channels, besides `tech_pr_channel`, where the owner's :eyes: reaction starts a review.
    pub review_reaction_channels: Vec<String>,
    /// The Keychain service holding the optional user token that removes the owner's :eyes:.
    pub user_keychain: String,
}

pub const DIGEST_AT: u16 = 9 * 60;
pub const FIXED_NOTICE_TEXT: &str = "Fixed :white_check_mark:";

impl Default for SlackConfig {
    fn default() -> Self {
        Self {
            owner: String::new(),
            channel: None,
            tech_pr_channel: None,
            review_request_channel: None,
            review_followup: false,
            users: BTreeMap::new(),
            fixed_notice: true,
            fixed_notice_text: FIXED_NOTICE_TEXT.to_string(),
            bot_keychain: "fleet-slack-bot".to_string(),
            app_keychain: "fleet-slack-app".to_string(),
            quiet: None,
            mute: Vec::new(),
            digest: Vec::new(),
            digest_at: vec![DIGEST_AT],
            recap_at: Vec::new(),
            progress: false,
            silent_after: None,
            agent: false,
            review_project: None,
            investigate_project: None,
            review_reaction_channels: Vec::new(),
            user_keychain: "fleet-slack-user".to_string(),
        }
    }
}

/// `fleet.toml` `[firebase]`, as written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirebaseTable {
    /// The `google-services.json` of Fleet's Android app.
    pub google_services: String,
    pub keychain: String,
}

/// The owner's Firebase project, which carries the alerts to their phones (`docs/spec/phone-link.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirebaseConfig {
    pub project: String,
    /// The number of the project.
    pub sender: String,
    pub app: String,
    pub key: String,
    /// The Keychain service holding the key of the service account that sends.
    pub keychain: String,
}

pub const SLACK_IMMEDIATE_CLASSES: [&str; 6] = [
    "question",
    "proposal",
    "unknown",
    "blocked",
    "review-failed",
    "autofix-stopped",
];

const SLACK_CLASSES: [&str; 13] = [
    "pr-ready", "feedback", "red", "conflict", "ended", "idle", "thread", "ticket", "budget",
    "spend", "report", "progress", "approved",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinearMode {
    Shadow,
    Live,
}

impl LinearMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Shadow => "shadow",
            Self::Live => "live",
        }
    }
}

/// A project's `linear: { team, mode, ask }` mapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectLinear {
    pub team: String,
    pub mode: LinearMode,
    /// Kept for configuration compatibility; live starts always require the
    /// owner's approval and configuration rejects `false`.
    pub ask: bool,
    /// Whether a ticket an order can carry starts as one.
    pub orders: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Host {
    pub idle: Option<Vec<Vec<String>>>,
}

/// `fleet.toml` `[balancer]`: whether this daemon places thread starts on
/// other machines, and which ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Balancer {
    pub enabled: bool,
    pub min_memory_gb: u64,
    pub min_disk_gb: u64,
    /// This machine's own capacity; `None` derives it from its CPUs. With `0`
    /// it starts only what no other machine takes, and its load is not read.
    pub threads: Option<u64>,
    pub machines: Vec<Machine>,
}

impl Default for Balancer {
    fn default() -> Self {
        Self {
            enabled: false,
            min_memory_gb: BALANCER_MEMORY_GB,
            min_disk_gb: BALANCER_DISK_GB,
            threads: None,
            machines: Vec::new(),
        }
    }
}

const BALANCER_MEMORY_GB: u64 = 3;
const BALANCER_DISK_GB: u64 = 15;
const BALANCER_MACHINES: usize = 8;

/// One `[[balancer.machines]]`: a machine that runs its own Fleet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Machine {
    pub name: String,
    /// A host of `~/.ssh/config`.
    pub ssh: String,
    /// Its capacity; `None` derives it from its CPUs.
    pub threads: Option<u64>,
    /// Whether it takes threads with a repo; `None` derives it from its CPUs.
    pub code: Option<bool>,
    /// Minutes of the day, start and end, when it takes starts (it may wrap
    /// midnight); `None` for the whole day.
    pub hours: Option<(u16, u16)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rules {
    pub checks_failed: Option<bool>,
    pub checks_passed: Option<bool>,
    pub review_commented: Option<bool>,
    pub question_answered: Option<bool>,
    pub worker: Option<bool>,
    pub idle_ladder: Option<bool>,
}

impl Rules {
    pub fn get(&self, rule: WakeRule) -> Option<bool> {
        match rule {
            WakeRule::ChecksFailed => self.checks_failed,
            WakeRule::ChecksPassed => self.checks_passed,
            WakeRule::ReviewCommented => self.review_commented,
            WakeRule::QuestionAnswered => self.question_answered,
            WakeRule::Worker => self.worker,
            WakeRule::IdleLadder => self.idle_ladder,
        }
    }

    fn set(&mut self, rule: WakeRule, value: bool) {
        let slot = match rule {
            WakeRule::ChecksFailed => &mut self.checks_failed,
            WakeRule::ChecksPassed => &mut self.checks_passed,
            WakeRule::ReviewCommented => &mut self.review_commented,
            WakeRule::QuestionAnswered => &mut self.question_answered,
            WakeRule::Worker => &mut self.worker,
            WakeRule::IdleLadder => &mut self.idle_ladder,
        };
        *slot = Some(value);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSpec {
    pub name: String,
    pub role: String,
    pub harness: HarnessProfile,
    /// Name used by the agent's `harness` reference, if it is a named profile.
    pub harness_profile: Option<String>,
    pub pane_profile: Option<String>,
    pub project: Option<String>,
    pub triggers: Vec<Trigger>,
    pub tools: Vec<String>,
    /// Tool name to level, in file order (the TS record).
    pub autonomy: Vec<(String, AutonomyLevel)>,
    pub can_ask: Vec<String>,
    /// Post each `ok` tick's text to Slack as a report.
    pub slack: bool,
    /// The tools and commands its one-shots may run, in Claude permission
    /// syntax: `--allowedTools` on Claude, `fleet hook` on Pi.
    pub allow: Vec<String>,
    /// The domain it owns when it is a specialist (ADR 0024).
    pub specialist: Option<Specialist>,
}

/// A specialist's domain: the repos it owns and its routing line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Specialist {
    /// `owner/name`, lowercased; none for a generalist.
    pub repos: Vec<String>,
    /// The one line the interlocutor reads to route unmatched work.
    pub routing: String,
    /// Whether the daemon keeps an exchange pane open for it (ADR 0024,
    /// amended 2026-11-23): off unless set, so only the chief has a pane.
    pub exchange: bool,
}

/// Characters of a specialist's routing line.
pub const ROUTING_CHARS: usize = 200;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorktreePolicy {
    pub sleep_caches: Vec<String>,
    pub env_files: Vec<String>,
    pub yarn_classic_cache: Option<String>,
}

/// A project's `relay`: the profiles a code thread plans and implements on,
/// and who gives the go once the plan adversary approves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRelay {
    pub plan_profile: String,
    pub implement_profile: String,
    pub go: RelayGo,
}

/// `owner` asks the owner's go on an approved plan; `auto` hands it over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayGo {
    Owner,
    Auto,
}

impl RelayGo {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Auto => "auto",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Owner, Self::Auto]
            .into_iter()
            .find(|go| go.as_str() == text)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectSpec {
    pub slug: String,
    pub goal: String,
    pub dir: String,
    pub repos: Vec<String>,
    pub instructions: String,
    pub thread_harness: HarnessProfile,
    /// The `[profiles]` entry a thread's PR follow-up sessions run on.
    pub follow_up_profile: Option<String>,
    /// The relay a code thread starts on when its start names no harness.
    pub relay: Option<ProjectRelay>,
    pub rules: Rules,
    pub can_ask: Vec<String>,
    pub linear: Option<ProjectLinear>,
    pub setup: Option<String>,
    pub worktree: WorktreePolicy,
    pub queue: Option<String>,
    /// Whether the owner may start orders in this project.
    pub orders: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutomationOn {
    Feedback,
    Red,
    Conflict,
    Thread,
    Ticket,
}

impl AutomationOn {
    pub const ALL: [AutomationOn; 5] = [
        AutomationOn::Feedback,
        AutomationOn::Red,
        AutomationOn::Conflict,
        AutomationOn::Thread,
        AutomationOn::Ticket,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            AutomationOn::Feedback => "feedback",
            AutomationOn::Red => "red",
            AutomationOn::Conflict => "conflict",
            AutomationOn::Thread => "thread",
            AutomationOn::Ticket => "ticket",
        }
    }

    pub fn action(self) -> &'static str {
        match self {
            AutomationOn::Feedback | AutomationOn::Red | AutomationOn::Conflict => "start",
            AutomationOn::Thread | AutomationOn::Ticket => "retry",
        }
    }

    fn on_pr(self) -> bool {
        matches!(
            self,
            AutomationOn::Feedback | AutomationOn::Red | AutomationOn::Conflict
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutomationMode {
    Off,
    Shadow,
    Live,
}

impl AutomationMode {
    pub fn as_str(self) -> &'static str {
        match self {
            AutomationMode::Off => "off",
            AutomationMode::Shadow => "shadow",
            AutomationMode::Live => "live",
        }
    }
}

pub const AUTOMATION_PER_DAY: u32 = 10;
pub const AUTOMATION_PER_SUBJECT: u32 = 2;
const AUTOMATION_LIMIT_MAX: u32 = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationSpec {
    pub name: String,
    pub on: AutomationOn,
    pub mode: AutomationMode,
    pub repos: Vec<String>,
    pub per_day: u32,
    pub per_subject: u32,
    pub description: String,
}

/// Project edits replace the catalog in one step. An admitted operation can
/// retain its snapshot without locking across an await or a worker boundary.
#[derive(Debug, Clone, Default)]
pub struct ProjectCatalog(Arc<RwLock<Arc<[ProjectSpec]>>>);

impl From<Vec<ProjectSpec>> for ProjectCatalog {
    fn from(projects: Vec<ProjectSpec>) -> Self {
        Self(Arc::new(RwLock::new(projects.into())))
    }
}

impl ProjectCatalog {
    pub fn snapshot(&self) -> Arc<[ProjectSpec]> {
        self.0
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub(crate) fn same_snapshot(
        previous: &Option<Arc<[ProjectSpec]>>,
        current: &Option<Arc<[ProjectSpec]>>,
    ) -> bool {
        match (previous, current) {
            (None, None) => true,
            (Some(previous), Some(current)) => Arc::ptr_eq(previous, current),
            _ => false,
        }
    }

    pub(crate) fn replace(&self, projects: Vec<ProjectSpec>) {
        *self.0.write().unwrap_or_else(|error| error.into_inner()) = projects.into();
    }

    pub fn get(&self, slug: &str) -> Option<ProjectSpec> {
        self.snapshot()
            .iter()
            .find(|project| project.slug == slug)
            .cloned()
    }

    pub fn contains(&self, slug: &str) -> bool {
        self.snapshot().iter().any(|project| project.slug == slug)
    }
}

impl PartialEq for ProjectCatalog {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.snapshot() == other.snapshot()
    }
}

impl Eq for ProjectCatalog {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FleetSpec {
    pub timezone: String,
    pub agents: Vec<AgentSpec>,
    pub projects: ProjectCatalog,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FleetConfig {
    pub timezone: String,
    pub runtime: Runtime,
    pub agents: Vec<AgentSpec>,
    pub projects: Vec<ProjectSpec>,
    pub binaries: Binaries,
    pub homes: ConfiguredHomes,
    pub sources: Sources,
    pub council: CouncilSkills,
    pub reviews: Reviews,
    pub github: Github,
    pub relay: Relay,
    pub alerts: Alerts,
    pub linear: Option<LinearConfig>,
    pub slack: Option<SlackConfig>,
    pub firebase: Option<FirebaseConfig>,
    pub host: Host,
    pub balancer: Balancer,
    pub superagent: SuperagentConfig,
    pub automations: Vec<AutomationSpec>,
    pub profiles: BTreeMap<String, HarnessProfile>,
    pub fallbacks: Fallbacks,
    /// `[modes]`, by name, as written (not merged).
    pub modes: Modes,
    /// The mode this config was loaded under; `None` is the base config.
    pub mode: Option<String>,
}

pub fn autonomy_of(agent: &AgentSpec, tool: &str) -> AutonomyLevel {
    agent
        .autonomy
        .iter()
        .find(|(name, _)| name == tool)
        .map_or(AutonomyLevel::Prepare, |(_, level)| *level)
}

pub fn wake_rule_enabled(project: &ProjectSpec, rule: WakeRule) -> bool {
    project.rules.get(rule).unwrap_or(true)
}

pub fn is_cron(expression: &str) -> bool {
    parse_cron(expression).is_some()
}

pub fn is_time_zone(zone: &str) -> bool {
    if zone.starts_with(['+', '-']) {
        return false;
    }
    jiff::tz::TimeZone::get(zone).is_ok()
}

/// One validation failure: a dotted path (possibly empty) and the message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub path: String,
    pub message: String,
}

/// Validation context: the current path and the issues found so far.
#[derive(Default)]
struct Ctx {
    path: Vec<String>,
    issues: Vec<Issue>,
}

impl Ctx {
    fn issue(&mut self, message: impl Into<String>) {
        self.issues.push(Issue {
            path: self.path.join("."),
            message: message.into(),
        });
    }

    fn at<T>(&mut self, key: impl ToString, body: impl FnOnce(&mut Self) -> T) -> T {
        self.path.push(key.to_string());
        let result = body(self);
        self.path.pop();
        result
    }

    fn count(&self) -> usize {
        self.issues.len()
    }
}

fn received(value: Option<&Value>) -> &'static str {
    match value {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    }
}

fn mismatch(ctx: &mut Ctx, expected: &str, value: Option<&Value>) {
    ctx.issue(format!(
        "Invalid input: expected {expected}, received {}",
        received(value)
    ));
}

fn string<'a>(ctx: &mut Ctx, value: Option<&'a Value>) -> Option<&'a str> {
    match value {
        Some(Value::String(text)) => Some(text),
        other => {
            mismatch(ctx, "string", other);
            None
        }
    }
}

/// A resource name: a letter or digit, then up to 63 of `[A-Za-z0-9._-]`.
pub fn valid_resource(name: &str) -> bool {
    name.len() <= 64
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn resource_name(ctx: &mut Ctx, value: Option<&Value>) -> Option<String> {
    let text = string(ctx, value)?;
    if valid_resource(text) {
        Some(text.to_string())
    } else {
        ctx.issue("must be a letter or digit, then up to 63 of [A-Za-z0-9._-]");
        None
    }
}

fn name(ctx: &mut Ctx, value: Option<&Value>) -> Option<String> {
    let text = string(ctx, value)?;
    if is_name(text) {
        Some(text.to_string())
    } else {
        ctx.issue("must match [a-z][a-z0-9-]*");
        None
    }
}

/// The trigger of a specialist's event ticks; no configured trigger takes it.
pub const EVENT_TRIGGER: &str = "events";

fn trigger_id(ctx: &mut Ctx, value: Option<&Value>) -> Option<String> {
    let id = name(ctx, value)?;
    if id == EVENT_TRIGGER {
        ctx.issue("is reserved for event ticks");
        return None;
    }
    Some(id)
}

fn absolute_path(ctx: &mut Ctx, value: Option<&Value>) -> Option<String> {
    let text = string(ctx, value)?;
    if text.starts_with('/') {
        Some(text.to_string())
    } else {
        ctx.issue("must be an absolute path");
        None
    }
}

fn non_empty(ctx: &mut Ctx, value: Option<&Value>) -> Option<String> {
    let text = string(ctx, value)?;
    if text.is_empty() {
        ctx.issue("Too small: expected string to have >=1 characters");
        None
    } else {
        Some(text.to_string())
    }
}

/// `.optional()`: only a missing key passes without validation.
fn optional<T>(
    ctx: &mut Ctx,
    map: &Map<String, Value>,
    key: &str,
    parse: impl FnOnce(&mut Ctx, Option<&Value>) -> Option<T>,
) -> Option<T> {
    let value = map.get(key)?;
    ctx.at(key, |ctx| parse(ctx, Some(value)))
}

/// A required field; `Some` only when present and valid.
fn required<T>(
    ctx: &mut Ctx,
    map: &Map<String, Value>,
    key: &str,
    parse: impl FnOnce(&mut Ctx, Option<&Value>) -> Option<T>,
) -> Option<T> {
    ctx.at(key, |ctx| parse(ctx, map.get(key)))
}

fn list<T>(
    ctx: &mut Ctx,
    value: Option<&Value>,
    mut item: impl FnMut(&mut Ctx, Option<&Value>) -> Option<T>,
) -> Option<Vec<T>> {
    let Some(Value::Array(values)) = value else {
        mismatch(ctx, "array", value);
        return None;
    };
    let mut out = Vec::with_capacity(values.len());
    let before = ctx.count();
    for (index, element) in values.iter().enumerate() {
        if let Some(parsed) = ctx.at(index, |ctx| item(ctx, Some(element))) {
            out.push(parsed);
        }
    }
    (ctx.count() == before).then_some(out)
}

/// A `.default([])` array of strings.
fn string_list(
    ctx: &mut Ctx,
    map: &Map<String, Value>,
    key: &str,
    item: fn(&mut Ctx, Option<&Value>) -> Option<String>,
) -> Option<Vec<String>> {
    match map.get(key) {
        None => Some(Vec::new()),
        Some(value) => ctx.at(key, |ctx| list(ctx, Some(value), item)),
    }
}

fn object<'a>(ctx: &mut Ctx, value: Option<&'a Value>) -> Option<&'a Map<String, Value>> {
    match value {
        Some(Value::Object(map)) => Some(map),
        other => {
            mismatch(ctx, "object", other);
            None
        }
    }
}

/// `z.strictObject` tail: one issue naming every key outside `allowed`.
fn unrecognized(ctx: &mut Ctx, map: &Map<String, Value>, allowed: &[&str]) {
    let extra: Vec<String> = map
        .keys()
        .filter(|key| !allowed.contains(&key.as_str()))
        .map(|key| format!("\"{key}\""))
        .collect();
    match extra.len() {
        0 => {}
        1 => ctx.issue(format!("Unrecognized key: {}", extra[0])),
        _ => ctx.issue(format!("Unrecognized keys: {}", extra.join(", "))),
    }
}

/// A profile's inline frontmatter form.
pub fn harness_value(profile: &HarnessProfile) -> Value {
    let mut map = Map::new();
    map.insert("kind".into(), Value::from(profile.kind.as_str()));
    if let Some(model) = &profile.model {
        map.insert("model".into(), Value::from(model.as_str()));
    }
    if let Some(args) = &profile.args {
        map.insert("args".into(), Value::from(args.clone()));
    }
    if let Some(limit) = profile.context_limit {
        map.insert("contextLimit".into(), Value::from(limit));
    }
    Value::Object(map)
}

/// The inverse of [`harness_value`]; `None` when `value` is not a valid harness.
pub fn parse_harness(value: &Value) -> Option<HarnessProfile> {
    let mut ctx = Ctx::default();
    harness_profile(&mut ctx, Some(value)).filter(|_| ctx.issues.is_empty())
}

fn harness_profile(ctx: &mut Ctx, value: Option<&Value>) -> Option<HarnessProfile> {
    let map = object(ctx, value)?;
    let kind = required(ctx, map, "kind", |ctx, value| match value {
        Some(Value::String(text)) => {
            let kind = HARNESS_KINDS.into_iter().find(|kind| kind.as_str() == text);
            if kind.is_none() {
                ctx.issue("Invalid option: expected one of \"pi\"|\"claude\"|\"codex\"");
            }
            kind
        }
        other => {
            mismatch(ctx, "string", other);
            None
        }
    });
    let model = optional(ctx, map, "model", non_empty);
    let args = optional(ctx, map, "args", |ctx, value| {
        list(ctx, value, |ctx, value| {
            string(ctx, value).map(str::to_string)
        })
    });
    let limit = optional(ctx, map, "contextLimit", context_limit);
    unrecognized(ctx, map, &["kind", "model", "args", "contextLimit"]);
    let has_model = map.contains_key("model");
    let has_args = map.contains_key("args");
    let has_limit = map.contains_key("contextLimit");
    Some(HarnessProfile {
        kind: kind?,
        model: if has_model { Some(model?) } else { None },
        args: if has_args { Some(args?) } else { None },
        context_limit: if has_limit { Some(limit?) } else { None },
    })
}

/// `[profiles.<name>]`: a harness profile with an optional `effort`, folded
/// into the args in the harness kind's own flag, and an optional `fallback`
/// list of other profiles.
fn profiles(
    ctx: &mut Ctx,
    value: Option<&Value>,
    known: &dyn Fn(&str) -> bool,
) -> Option<(Profiles, Fallbacks)> {
    let map = object(ctx, value)?;
    let before = ctx.count();
    let mut profiles = BTreeMap::new();
    let mut fallbacks = BTreeMap::new();
    for (key, value) in map {
        let profile = ctx.at(key, |ctx| {
            if !is_name(key) {
                ctx.issue("profile name must match [a-z][a-z0-9-]*");
                return None;
            }
            let mut fields = object(ctx, Some(value))?.clone();
            let effort = fields.remove("effort");
            if let Some(fallback) = fields.remove("fallback") {
                let names = ctx.at("fallback", |ctx| {
                    let names = list(ctx, Some(&fallback), name)?;
                    for (index, other) in names.iter().enumerate() {
                        let why = if other == key {
                            "is the profile itself"
                        } else if !map.contains_key(other) && !known(other) {
                            "is not in [profiles]"
                        } else if names[..index].contains(other) {
                            "is listed twice"
                        } else {
                            continue;
                        };
                        ctx.at(index, |ctx| ctx.issue(format!("{other} {why}")));
                    }
                    Some(names)
                })?;
                fallbacks.insert(key.clone(), names);
            }
            let profile = harness_profile(ctx, Some(&Value::Object(fields)))?;
            if let Some(model) = profile.model.as_deref()
                && profile.kind == HarnessKind::Pi
                && !model.contains('/')
            {
                ctx.at("model", |ctx| {
                    ctx.issue(format!(
                        "a pi model must name its provider: <provider>/{model}"
                    ));
                });
                return None;
            }
            match effort {
                None => Some(profile),
                Some(effort) => ctx.at("effort", |ctx| {
                    let text = string(ctx, Some(&effort))?;
                    if is_effort(text) {
                        Some(with_effort(profile, text))
                    } else {
                        ctx.issue("must match ^[a-z]{1,16}$");
                        None
                    }
                }),
            }
        });
        if let Some(profile) = profile {
            profiles.insert(key.clone(), profile);
        }
    }
    (ctx.count() == before).then_some((profiles, fallbacks))
}

/// `fleet.toml` `[profiles]`, by name.
pub type Profiles = BTreeMap<String, HarnessProfile>;

/// `[modes.<name>]`: overrides applied over the base config under that mode.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModeSpec {
    /// `[modes.<name>.homes]`: each key set replaces that base home.
    pub homes: ConfiguredHomes,
    /// `[modes.<name>.profiles]`: each replaces the base profile of that name.
    pub profiles: Profiles,
    /// The `fallback` lists of the overrides; an override without one has none.
    pub fallbacks: Fallbacks,
}

/// `fleet.toml` `[modes]`, by name.
pub type Modes = BTreeMap<String, ModeSpec>;

/// `[modes]`: each mode's homes and profile overrides. An override names a
/// base profile; its fallbacks name base profiles.
fn modes(ctx: &mut Ctx, value: Option<&Value>, base: Option<&Map<String, Value>>) -> Option<Modes> {
    let map = object(ctx, value)?;
    let before = ctx.count();
    let known = |name: &str| base.is_some_and(|base| base.contains_key(name));
    let mut modes = BTreeMap::new();
    for (key, value) in map {
        let mode = ctx.at(key, |ctx| {
            if !is_name(key) {
                ctx.issue("mode name must match [a-z][a-z0-9-]*");
                return None;
            }
            let inner = object(ctx, Some(value))?;
            let before = ctx.count();
            let homes = defaulted_object(
                ctx,
                inner,
                "homes",
                |ctx, inner| {
                    let [claude, codex, pi] = path_fields(ctx, inner, ["claude", "codex", "pi"])?;
                    Some(ConfiguredHomes { claude, codex, pi })
                },
                ConfiguredHomes::default(),
            );
            let profiles = match inner.get("profiles") {
                None => Some((BTreeMap::new(), BTreeMap::new())),
                Some(value) => ctx.at("profiles", |ctx| {
                    if let Some(overrides) = value.as_object() {
                        for name in overrides.keys().filter(|name| !known(name)) {
                            ctx.at(name.as_str(), |ctx| {
                                ctx.issue(format!("{name} is not in [profiles]"))
                            });
                        }
                    }
                    profiles(ctx, Some(value), &known)
                }),
            };
            unrecognized(ctx, inner, &["homes", "profiles"]);
            let (homes, (profiles, fallbacks)) = (homes?, profiles?);
            (ctx.count() == before).then_some(ModeSpec {
                homes,
                profiles,
                fallbacks,
            })
        });
        if let Some(mode) = mode {
            modes.insert(key.clone(), mode);
        }
    }
    (ctx.count() == before).then_some(modes)
}

/// Each profile's `fallback` list, by profile name; a profile without one
/// is absent.
pub type Fallbacks = BTreeMap<String, Vec<String>>;

/// `^[a-z]{1,16}$`: a reasoning effort, in every harness kind's flag.
pub fn is_effort(text: &str) -> bool {
    (1..=16).contains(&text.len()) && text.chars().all(|c| c.is_ascii_lowercase())
}

fn trigger(ctx: &mut Ctx, value: Option<&Value>) -> Option<Trigger> {
    let map = object(ctx, value)?;
    let kind = map.get("kind").and_then(Value::as_str);
    match kind {
        Some("schedule") => {
            let id = required(ctx, map, "id", trigger_id);
            let cron = required(ctx, map, "cron", |ctx, value| {
                let text = string(ctx, value)?;
                if is_cron(text) {
                    Some(text.to_string())
                } else {
                    ctx.issue("must be a 5-field cron expression with valid ranges");
                    None
                }
            });
            let catch_up = match map.get("catchUp") {
                None => Some(CatchUp::Latest),
                Some(value) => ctx.at("catchUp", |ctx| match value {
                    Value::String(text) if text == "latest" => Some(CatchUp::Latest),
                    Value::String(text) if text == "skip" => Some(CatchUp::Skip),
                    other => {
                        if matches!(other, Value::String(_)) {
                            ctx.issue("Invalid option: expected one of \"latest\"|\"skip\"");
                        } else {
                            mismatch(ctx, "string", Some(other));
                        }
                        None
                    }
                }),
            };
            let description = optional(ctx, map, "description", |ctx, value| {
                let s = string(ctx, value)?;
                if s.trim().is_empty() || s.chars().count() > 200 || s.chars().any(char::is_control)
                {
                    ctx.issue("must be 1 to 200 characters of single-line text");
                    return None;
                }
                Some(s.to_owned())
            });
            unrecognized(ctx, map, &["id", "kind", "cron", "catchUp", "description"]);
            id.zip(cron)
                .zip(catch_up)
                .map(|((id, cron), catch_up)| Trigger::Schedule {
                    id,
                    cron,
                    catch_up,
                    description,
                })
        }
        Some("poll") => {
            let id = required(ctx, map, "id", trigger_id);
            let source = required(ctx, map, "source", non_empty);
            let every_ms = required(ctx, map, "everyMs", every_ms);
            unrecognized(ctx, map, &["id", "kind", "source", "everyMs"]);
            id.zip(source)
                .zip(every_ms)
                .map(|((id, source), every_ms)| Trigger::Poll {
                    id,
                    source,
                    every_ms,
                })
        }
        Some("inbound") => {
            let before = ctx.count();
            required(ctx, map, "id", name);
            required(ctx, map, "channel", non_empty);
            unrecognized(ctx, map, &["id", "kind", "channel"]);
            if ctx.count() == before {
                ctx.at("kind", |ctx| {
                    ctx.issue("inbound triggers come after v1: no channel exists");
                });
            }
            None
        }
        _ => {
            ctx.at("kind", |ctx| {
                ctx.issue("Invalid discriminator value. Expected 'schedule' | 'poll' | 'inbound'");
            });
            None
        }
    }
}

/// `z.number().int().positive()`.
fn every_ms(ctx: &mut Ctx, value: Option<&Value>) -> Option<u64> {
    let Some(Value::Number(number)) = value else {
        mismatch(ctx, "number", value);
        return None;
    };
    // JS has one number type: 60000.0 is an integer there.
    let float = number.as_f64()?;
    if float.fract() != 0.0 {
        ctx.issue("Invalid input: expected int, received number");
        return None;
    }
    if float <= 0.0 {
        ctx.issue("Too small: expected number to be >0");
        return None;
    }
    // Positive, integral and finite here; saturating cast is exact to 2^64.
    Some(float as u64)
}

pub const MIN_CONTEXT_LIMIT: u64 = 4_000;
pub const MAX_CONTEXT_LIMIT: u64 = 2_000_000;

fn context_limit(ctx: &mut Ctx, value: Option<&Value>) -> Option<u64> {
    let Some(Value::Number(number)) = value else {
        mismatch(ctx, "number", value);
        return None;
    };
    let float = number.as_f64()?;
    if float.fract() != 0.0 {
        ctx.issue("Invalid input: expected int, received number");
        return None;
    }
    if float < MIN_CONTEXT_LIMIT as f64 {
        ctx.issue(format!(
            "Too small: expected number to be >={MIN_CONTEXT_LIMIT}"
        ));
        return None;
    }
    if float > MAX_CONTEXT_LIMIT as f64 {
        ctx.issue(format!(
            "Too big: expected number to be <={MAX_CONTEXT_LIMIT}"
        ));
        return None;
    }
    Some(float as u64)
}

fn autonomy(ctx: &mut Ctx, value: Option<&Value>) -> Option<Vec<(String, AutonomyLevel)>> {
    let Some(Value::Object(map)) = value else {
        mismatch(ctx, "record", value);
        return None;
    };
    let before = ctx.count();
    let mut out = Vec::new();
    for (tool, level) in map {
        let parsed = ctx.at(tool, |ctx| match level {
            Value::String(text) => {
                let found = AUTONOMY_LEVELS.into_iter().find(|l| l.as_str() == text);
                if found.is_none() {
                    ctx.issue(
                        "Invalid option: expected one of \"observe\"|\"prepare\"|\"propose\"|\"act\"",
                    );
                }
                found
            }
            other => {
                mismatch(ctx, "string", Some(other));
                None
            }
        });
        if let Some(level) = parsed {
            out.push((tool.clone(), level));
        }
    }
    (ctx.count() == before).then_some(out)
}

fn rules(ctx: &mut Ctx, value: Option<&Value>) -> Option<Rules> {
    let Some(Value::Object(map)) = value else {
        mismatch(ctx, "record", value);
        return None;
    };
    let before = ctx.count();
    let mut out = Rules::default();
    for rule in WAKE_RULES {
        let Some(value) = map.get(rule.as_str()) else {
            continue;
        };
        ctx.at(rule.as_str(), |ctx| match value {
            Value::Bool(flag) => out.set(rule, *flag),
            other => mismatch(ctx, "boolean", Some(other)),
        });
    }
    let allowed: Vec<&str> = WAKE_RULES.iter().map(|rule| rule.as_str()).collect();
    unrecognized(ctx, map, &allowed);
    (ctx.count() == before).then_some(out)
}

/// Validated agent frontmatter (`agentFrontmatterSchema`), `name` kept so
/// the loader can compare it with the file name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentFrontmatter {
    pub name: Option<String>,
    pub harness: HarnessProfile,
    pub pane_profile: Option<String>,
    pub project: Option<String>,
    pub triggers: Vec<Trigger>,
    pub tools: Vec<String>,
    pub autonomy: Vec<(String, AutonomyLevel)>,
    pub can_ask: Vec<String>,
    pub slack: bool,
    pub allow: Vec<String>,
    pub specialist: Option<Specialist>,
}

pub fn parse_agent_frontmatter(value: &Value) -> Result<AgentFrontmatter, Vec<Issue>> {
    let mut ctx = Ctx::default();
    let parsed = agent_frontmatter(&mut ctx, value);
    match parsed {
        Some(parsed) if ctx.issues.is_empty() => Ok(parsed),
        _ => Err(ctx.issues),
    }
}

fn agent_frontmatter(ctx: &mut Ctx, value: &Value) -> Option<AgentFrontmatter> {
    let map = object(ctx, Some(value))?;
    let name_value = optional(ctx, map, "name", name);
    let harness = required(ctx, map, "harness", harness_profile);
    let pane_profile = optional(ctx, map, "paneProfile", name);
    let project = optional(ctx, map, "project", name);
    let triggers = match map.get("triggers") {
        None => Some(Vec::new()),
        Some(value) => ctx.at("triggers", |ctx| list(ctx, Some(value), trigger)),
    };
    let tools = string_list(ctx, map, "tools", non_empty_item);
    let autonomy = match map.get("autonomy") {
        None => Some(Vec::new()),
        Some(value) => ctx.at("autonomy", |ctx| autonomy(ctx, Some(value))),
    };
    let can_ask = string_list(ctx, map, "canAsk", name_item);
    let slack = optional(ctx, map, "slack", boolean);
    let allow = string_list(ctx, map, "allow", allow_item);
    let specialist = optional(ctx, map, "specialist", specialist);
    unrecognized(
        ctx,
        map,
        &[
            "name",
            "harness",
            "paneProfile",
            "project",
            "triggers",
            "tools",
            "autonomy",
            "canAsk",
            "slack",
            "allow",
            "specialist",
        ],
    );
    Some(AgentFrontmatter {
        name: if map.contains_key("name") {
            Some(name_value?)
        } else {
            None
        },
        harness: harness?,
        pane_profile: if map.contains_key("paneProfile") {
            Some(pane_profile?)
        } else {
            None
        },
        project: if map.contains_key("project") {
            Some(project?)
        } else {
            None
        },
        triggers: triggers?,
        tools: tools?,
        autonomy: autonomy?,
        can_ask: can_ask?,
        slack: slack.unwrap_or(false),
        allow: allow?,
        specialist: if map.contains_key("specialist") {
            Some(specialist?)
        } else {
            None
        },
    })
}

fn specialist(ctx: &mut Ctx, value: Option<&Value>) -> Option<Specialist> {
    let map = object(ctx, value)?;
    let repos = string_list(ctx, map, "repos", repo_name);
    let routing = required(ctx, map, "routing", routing_line);
    let exchange = optional(ctx, map, "exchange", boolean);
    unrecognized(ctx, map, &["repos", "routing", "exchange"]);
    Some(Specialist {
        repos: repos?,
        routing: routing?,
        exchange: exchange.unwrap_or(false),
    })
}

fn routing_line(ctx: &mut Ctx, value: Option<&Value>) -> Option<String> {
    let text = non_empty(ctx, value)?;
    if text.contains('\n') || text.chars().count() > ROUTING_CHARS {
        ctx.issue(format!(
            "must be one line of at most {ROUTING_CHARS} characters"
        ));
        return None;
    }
    Some(text)
}

fn boolean(ctx: &mut Ctx, value: Option<&Value>) -> Option<bool> {
    match value {
        Some(Value::Bool(flag)) => Some(*flag),
        other => {
            mismatch(ctx, "boolean", other);
            None
        }
    }
}

fn non_empty_item(ctx: &mut Ctx, value: Option<&Value>) -> Option<String> {
    non_empty(ctx, value)
}

fn allow_item(ctx: &mut Ctx, value: Option<&Value>) -> Option<String> {
    let entry = non_empty(ctx, value)?;
    if !crate::harness::allow::valid_entry(&entry) {
        ctx.issue("must be Bash(<command>), Bash(<prefix>:*), Edit(//<absolute folder>/**) or a tool name");
        return None;
    }
    Some(entry)
}

fn name_item(ctx: &mut Ctx, value: Option<&Value>) -> Option<String> {
    name(ctx, value)
}

fn absolute_item(ctx: &mut Ctx, value: Option<&Value>) -> Option<String> {
    absolute_path(ctx, value)
}

/// JS `String.prototype.trim`: Unicode whitespace plus the BOM.
pub fn js_trim(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

/// Validated project frontmatter (`projectFrontmatterSchema`); `goal` is
/// trimmed like the zod transform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectFrontmatter {
    pub slug: Option<String>,
    pub goal: String,
    pub dir: String,
    pub repos: Vec<String>,
    pub thread_harness: HarnessProfile,
    pub follow_up_profile: Option<String>,
    pub relay: Option<ProjectRelay>,
    pub rules: Rules,
    pub can_ask: Vec<String>,
    pub linear: Option<ProjectLinear>,
    pub setup: Option<String>,
    pub worktree: WorktreePolicy,
    pub queue: Option<String>,
    pub orders: bool,
}

pub fn parse_project_frontmatter(value: &Value) -> Result<ProjectFrontmatter, Vec<Issue>> {
    let mut ctx = Ctx::default();
    let parsed = project_frontmatter(&mut ctx, value);
    match parsed {
        Some(parsed) if ctx.issues.is_empty() => Ok(parsed),
        _ => Err(ctx.issues),
    }
}

pub(crate) fn env_name(name: &str) -> bool {
    name == ".env"
        || name.strip_prefix(".env.").is_some_and(|suffix| {
            !suffix.is_empty()
                && suffix.split('.').all(|part| {
                    !part.is_empty()
                        && part
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
                })
        })
}

fn worktree_policy(ctx: &mut Ctx, value: Option<&Value>) -> Option<WorktreePolicy> {
    let map = object(ctx, value)?;
    let sleep_caches = string_list(ctx, map, "sleepCaches", |ctx, value| {
        let path = non_empty(ctx, value)?;
        let valid = path.len() <= 240
            && path.split('/').count() <= 8
            && path.rsplit('/').next() != Some("*")
            && path.split('/').all(|part| {
                !part.is_empty()
                    && ![".", "..", ".git"]
                        .iter()
                        .any(|name| part.eq_ignore_ascii_case(name))
                    && !env_name(&part.to_ascii_lowercase())
                    && part.bytes().filter(|&b| b == b'*').count() <= 1
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-*".contains(&b))
            });
        if !valid {
            ctx.issue("must be a relative cache path with at most one wildcard in each segment");
        }
        valid.then_some(path)
    });
    let env_files = string_list(ctx, map, "envFiles", |ctx, value| {
        let name = non_empty(ctx, value)?;
        if name.len() > 128 || !env_name(&name) {
            ctx.issue("must be a root .env name with optional dot-separated suffixes");
            return None;
        }
        Some(name)
    });
    let yarn_classic_cache = if map.contains_key("yarnClassicCache") {
        Some(optional(ctx, map, "yarnClassicCache", absolute_path)?)
    } else {
        None
    };
    unrecognized(ctx, map, &["sleepCaches", "envFiles", "yarnClassicCache"]);
    let (sleep_caches, env_files) = (sleep_caches?, env_files?);
    if sleep_caches.len() > 32 || env_files.len() > 32 {
        ctx.issue("supports up to 32 cache paths and 32 env files");
        return None;
    }
    Some(WorktreePolicy {
        sleep_caches,
        env_files,
        yarn_classic_cache,
    })
}

fn project_frontmatter(ctx: &mut Ctx, value: &Value) -> Option<ProjectFrontmatter> {
    let map = object(ctx, Some(value))?;
    let slug = optional(ctx, map, "slug", name);
    let goal = required(ctx, map, "goal", |ctx, value| {
        let text = js_trim(string(ctx, value)?);
        if text.is_empty() {
            ctx.issue("must not be empty");
            None
        } else {
            Some(text.to_string())
        }
    });
    let dir = required(ctx, map, "dir", absolute_path);
    let repos = string_list(ctx, map, "repos", absolute_item);
    let thread_harness = required(ctx, map, "threadHarness", harness_profile);
    let follow_up_profile = optional(ctx, map, "followUpProfile", name);
    let relay = optional(ctx, map, "relay", project_relay);
    let parsed_rules = match map.get("rules") {
        None => Some(Rules::default()),
        Some(value) => ctx.at("rules", |ctx| rules(ctx, Some(value))),
    };
    let can_ask = string_list(ctx, map, "canAsk", name_item);
    let linear = optional(ctx, map, "linear", project_linear);
    let setup = optional(ctx, map, "setup", non_empty);
    let queue = optional(ctx, map, "queue", resource_name);
    let orders = optional(ctx, map, "orders", boolean);
    let worktree = match map.get("worktree") {
        Some(value) => ctx.at("worktree", |ctx| worktree_policy(ctx, Some(value)))?,
        None => WorktreePolicy::default(),
    };
    if !worktree.sleep_caches.is_empty() && setup.is_none() {
        ctx.at("worktree", |ctx| {
            ctx.issue("sleepCaches requires a project setup")
        });
    }
    if worktree.yarn_classic_cache.is_some() && setup.is_none() {
        ctx.at("worktree", |ctx| {
            ctx.issue("yarnClassicCache requires a project setup")
        });
    }
    unrecognized(
        ctx,
        map,
        &[
            "slug",
            "goal",
            "dir",
            "repos",
            "threadHarness",
            "followUpProfile",
            "relay",
            "rules",
            "canAsk",
            "linear",
            "setup",
            "worktree",
            "queue",
            "orders",
        ],
    );
    Some(ProjectFrontmatter {
        slug: if map.contains_key("slug") {
            Some(slug?)
        } else {
            None
        },
        goal: goal?,
        dir: dir?,
        repos: repos?,
        thread_harness: thread_harness?,
        follow_up_profile: if map.contains_key("followUpProfile") {
            Some(follow_up_profile?)
        } else {
            None
        },
        relay: if map.contains_key("relay") {
            Some(relay?)
        } else {
            None
        },
        rules: parsed_rules?,
        can_ask: can_ask?,
        linear: if map.contains_key("linear") {
            Some(linear?)
        } else {
            None
        },
        setup: if map.contains_key("setup") {
            Some(setup?)
        } else {
            None
        },
        worktree,
        queue: if map.contains_key("queue") {
            Some(queue?)
        } else {
            None
        },
        orders: orders.unwrap_or(false),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationFrontmatter {
    pub on: AutomationOn,
    pub mode: AutomationMode,
    pub repos: Vec<String>,
    pub per_day: u32,
    pub per_subject: u32,
}

pub fn parse_automation_frontmatter(value: &Value) -> Result<AutomationFrontmatter, Vec<Issue>> {
    let mut ctx = Ctx::default();
    let parsed = automation_frontmatter(&mut ctx, value);
    match parsed {
        Some(parsed) if ctx.issues.is_empty() => Ok(parsed),
        _ => Err(ctx.issues),
    }
}

fn one_of<T: Copy>(ctx: &mut Ctx, value: Option<&Value>, options: &[(&str, T)]) -> Option<T> {
    let text = string(ctx, value)?;
    let found = options.iter().find(|(name, _)| *name == text);
    if found.is_none() {
        let names: Vec<String> = options
            .iter()
            .map(|(name, _)| format!("\"{name}\""))
            .collect();
        ctx.issue(format!(
            "Invalid option: expected one of {}",
            names.join("|")
        ));
    }
    found.map(|(_, value)| *value)
}

fn repo_name(ctx: &mut Ctx, value: Option<&Value>) -> Option<String> {
    let text = string(ctx, value)?;
    let valid = text.split_once('/').is_some_and(|(owner, name)| {
        let part = |part: &str| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        };
        part(owner) && part(name)
    });
    if valid {
        Some(text.to_lowercase())
    } else {
        ctx.issue("must be owner/name");
        None
    }
}

fn limit(ctx: &mut Ctx, value: Option<&Value>) -> Option<u32> {
    let Some(Value::Number(number)) = value else {
        mismatch(ctx, "number", value);
        return None;
    };
    match number.as_u64().and_then(|n| u32::try_from(n).ok()) {
        Some(n) if (1..=AUTOMATION_LIMIT_MAX).contains(&n) => Some(n),
        _ => {
            ctx.issue(format!(
                "must be an integer from 1 to {AUTOMATION_LIMIT_MAX}"
            ));
            None
        }
    }
}

fn automation_frontmatter(ctx: &mut Ctx, value: &Value) -> Option<AutomationFrontmatter> {
    let map = object(ctx, Some(value))?;
    let ons: Vec<(&str, AutomationOn)> = AutomationOn::ALL
        .iter()
        .map(|on| (on.as_str(), *on))
        .collect();
    let on = required(ctx, map, "on", |ctx, value| one_of(ctx, value, &ons));
    let action = required(ctx, map, "do", |ctx, value| {
        one_of(ctx, value, &[("start", "start"), ("retry", "retry")])
    });
    if let (Some(on), Some(action)) = (on, action)
        && on.action() != action
    {
        ctx.at("do", |ctx| {
            ctx.issue(format!(
                "\"{action}\" does not apply to {} events; use \"{}\"",
                on.as_str(),
                on.action()
            ))
        });
    }
    let mode = match map.get("mode") {
        None => Some(AutomationMode::Shadow),
        Some(_) => required(ctx, map, "mode", |ctx, value| {
            one_of(
                ctx,
                value,
                &[
                    ("off", AutomationMode::Off),
                    ("shadow", AutomationMode::Shadow),
                    ("live", AutomationMode::Live),
                ],
            )
        }),
    };
    let repos = string_list(ctx, map, "repos", repo_name);
    if let (Some(on), Some(list)) = (on, &repos)
        && !on.on_pr()
        && !list.is_empty()
    {
        ctx.at("repos", |ctx| {
            ctx.issue(format!("{} events have no repo", on.as_str()))
        });
    }
    let limits = defaulted_object(
        ctx,
        map,
        "limits",
        |ctx, inner| {
            let before = ctx.count();
            let per_day = optional(ctx, inner, "perDay", limit);
            let per_subject = optional(ctx, inner, "perSubject", limit);
            unrecognized(ctx, inner, &["perDay", "perSubject"]);
            (ctx.count() == before).then_some((
                per_day.unwrap_or(AUTOMATION_PER_DAY),
                per_subject.unwrap_or(AUTOMATION_PER_SUBJECT),
            ))
        },
        (AUTOMATION_PER_DAY, AUTOMATION_PER_SUBJECT),
    );
    unrecognized(ctx, map, &["on", "do", "mode", "repos", "limits"]);
    let (per_day, per_subject) = limits?;
    action?;
    Some(AutomationFrontmatter {
        on: on?,
        mode: mode?,
        repos: repos?,
        per_day,
        per_subject,
    })
}

/// `^[A-Z][A-Z0-9]{0,9}$`.
pub fn is_linear_team(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|first| first.is_ascii_uppercase())
        && text.len() <= 10
        && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// `^[A-Za-z0-9._-]{1,64}$`.
pub fn is_keychain_service(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn project_relay(ctx: &mut Ctx, value: Option<&Value>) -> Option<ProjectRelay> {
    let map = object(ctx, value)?;
    let plan_profile = required(ctx, map, "planProfile", name);
    let implement_profile = required(ctx, map, "implementProfile", name);
    let go = optional(ctx, map, "go", |ctx, value| match value {
        Some(Value::String(text)) => {
            let go = RelayGo::parse(text);
            if go.is_none() {
                ctx.issue("Invalid option: expected one of \"auto\"|\"owner\"");
            }
            go
        }
        other => {
            mismatch(ctx, "string", other);
            None
        }
    });
    unrecognized(ctx, map, &["planProfile", "implementProfile", "go"]);
    let (plan_profile, implement_profile) = (plan_profile?, implement_profile?);
    if plan_profile == implement_profile {
        ctx.issue("implementProfile must differ from planProfile");
        return None;
    }
    Some(ProjectRelay {
        plan_profile,
        implement_profile,
        go: if map.contains_key("go") {
            go?
        } else {
            RelayGo::Owner
        },
    })
}

fn project_linear(ctx: &mut Ctx, value: Option<&Value>) -> Option<ProjectLinear> {
    let map = object(ctx, value)?;
    let team = required(ctx, map, "team", |ctx, value| {
        let text = string(ctx, value)?;
        if is_linear_team(text) {
            Some(text.to_string())
        } else {
            ctx.issue("must match [A-Z][A-Z0-9]{0,9}");
            None
        }
    });
    let mode = required(ctx, map, "mode", |ctx, value| match value {
        Some(Value::String(text)) if text == "shadow" => Some(LinearMode::Shadow),
        Some(Value::String(text)) if text == "live" => Some(LinearMode::Live),
        Some(Value::String(_)) => {
            ctx.issue("Invalid option: expected one of \"shadow\"|\"live\"");
            None
        }
        other => {
            mismatch(ctx, "string", other);
            None
        }
    });
    let ask = optional(ctx, map, "ask", |ctx, value| match value {
        Some(Value::Bool(true)) => Some(true),
        Some(Value::Bool(false)) => {
            ctx.issue("must be true: every live Linear start requires owner approval");
            None
        }
        other => {
            mismatch(ctx, "boolean", other);
            None
        }
    });
    let orders = optional(ctx, map, "orders", boolean);
    unrecognized(ctx, map, &["team", "mode", "ask", "orders"]);
    Some(ProjectLinear {
        team: team?,
        mode: mode?,
        ask: ask.unwrap_or(true),
        orders: orders.unwrap_or(false),
    })
}

/// Validated `fleet.toml` (`fleetTomlSchema`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FleetToml {
    pub timezone: String,
    pub runtime: Runtime,
    pub binaries: Binaries,
    pub homes: ConfiguredHomes,
    pub sources: Sources,
    pub council: CouncilSkills,
    pub reviews: Reviews,
    pub github: Github,
    pub relay: Relay,
    pub alerts: Alerts,
    pub linear: Option<LinearConfig>,
    pub slack: Option<SlackConfig>,
    pub firebase: Option<FirebaseTable>,
    pub host: Host,
    pub balancer: Balancer,
    pub superagent: SuperagentConfig,
    pub profiles: BTreeMap<String, HarnessProfile>,
    pub fallbacks: Fallbacks,
    pub modes: Modes,
}

pub fn parse_fleet_toml(value: &Value) -> Result<FleetToml, Vec<Issue>> {
    let mut ctx = Ctx::default();
    let parsed = fleet_toml(&mut ctx, value);
    match parsed {
        Some(parsed) if ctx.issues.is_empty() => Ok(parsed),
        _ => Err(ctx.issues),
    }
}

/// A `.default({})` strict object of optional strings; `None` on failure.
fn defaulted_object<T>(
    ctx: &mut Ctx,
    map: &Map<String, Value>,
    key: &str,
    body: impl FnOnce(&mut Ctx, &Map<String, Value>) -> Option<T>,
    default: T,
) -> Option<T> {
    match map.get(key) {
        None => Some(default),
        Some(value) => ctx.at(key, |ctx| {
            let inner = object(ctx, Some(value))?;
            body(ctx, inner)
        }),
    }
}

fn path_fields<const N: usize>(
    ctx: &mut Ctx,
    map: &Map<String, Value>,
    keys: [&str; N],
) -> Option<[Option<String>; N]> {
    let before = ctx.count();
    let values = keys.map(|key| optional(ctx, map, key, absolute_path));
    unrecognized(ctx, map, &keys);
    (ctx.count() == before).then_some(values)
}

fn fleet_toml(ctx: &mut Ctx, value: &Value) -> Option<FleetToml> {
    let map = object(ctx, Some(value))?;
    let timezone = required(ctx, map, "timezone", |ctx, value| {
        let text = string(ctx, value)?;
        if is_time_zone(text) {
            Some(text.to_string())
        } else {
            ctx.issue("must be an IANA time zone");
            None
        }
    });
    let runtime = match map.get("runtime") {
        None => Some(Runtime::Herdr),
        Some(value) => ctx.at("runtime", |ctx| match string(ctx, Some(value))? {
            "herdr" => Some(Runtime::Herdr),
            "hc" => Some(Runtime::Hc),
            _ => {
                ctx.issue("must be \"herdr\" or \"hc\"");
                None
            }
        }),
    };
    let binaries = required(ctx, map, "binaries", |ctx, value| {
        binaries(ctx, value, runtime.unwrap_or(Runtime::Herdr))
    });
    if runtime == Some(Runtime::Hc)
        && binaries
            .as_ref()
            .is_some_and(|binaries| binaries.hc.is_none())
    {
        ctx.at("binaries", |ctx| {
            ctx.issue("hc is required when runtime = \"hc\"");
            Some(())
        });
    }
    let homes = defaulted_object(
        ctx,
        map,
        "homes",
        |ctx, inner| {
            let [claude, codex, pi] = path_fields(ctx, inner, ["claude", "codex", "pi"])?;
            Some(ConfiguredHomes { claude, codex, pi })
        },
        ConfiguredHomes::default(),
    );
    let sources = defaulted_object(
        ctx,
        map,
        "sources",
        |ctx, inner| {
            let [review_watch, routines] = path_fields(ctx, inner, ["review-watch", "routines"])?;
            Some(Sources {
                review_watch,
                routines,
            })
        },
        Sources::default(),
    );
    let council = defaulted_object(
        ctx,
        map,
        "council",
        |ctx, inner| {
            let before = ctx.count();
            let verify_fixes = optional(ctx, inner, "verify-fixes", non_empty);
            let auto_verdict = optional(ctx, inner, "auto-verdict", boolean).unwrap_or(false);
            if auto_verdict && verify_fixes.is_some() {
                ctx.issue(
                    "auto-verdict delegates verification to the council; remove verify-fixes",
                );
            }
            // `marker` no longer does anything: a host that still sets it must keep starting.
            unrecognized(ctx, inner, &["marker", "verify-fixes", "auto-verdict"]);
            (ctx.count() == before).then_some(CouncilSkills {
                verify_fixes,
                auto_verdict,
            })
        },
        CouncilSkills::default(),
    );
    let reviews = defaulted_object(
        ctx,
        map,
        "reviews",
        |ctx, inner| {
            let before = ctx.count();
            let agent = optional(ctx, inner, "agent", name);
            let trusted_requester_ids =
                string_list(ctx, inner, "trusted-requester-ids", non_empty_item);
            if let Some(ids) = &trusted_requester_ids {
                for (index, id) in ids.iter().enumerate() {
                    if ids[..index].contains(id) {
                        ctx.at("trusted-requester-ids", |ctx| {
                            ctx.at(index, |ctx| ctx.issue(format!("{id} is listed twice")))
                        });
                    }
                }
            }
            unrecognized(ctx, inner, &["agent", "trusted-requester-ids"]);
            (ctx.count() == before).then(|| Reviews {
                agent,
                trusted_requester_ids: trusted_requester_ids.unwrap_or_default(),
            })
        },
        Reviews::default(),
    );
    let github = defaulted_object(ctx, map, "github", github_config, Github::default());
    let linear = optional(ctx, map, "linear", linear_config);
    let slack = optional(ctx, map, "slack", slack_config);
    let firebase = optional(ctx, map, "firebase", firebase_table);
    let host = defaulted_object(ctx, map, "host", host, Host::default());
    let balancer = defaulted_object(ctx, map, "balancer", balancer, Balancer::default());
    let profiles = match map.get("profiles") {
        None => Some((BTreeMap::new(), BTreeMap::new())),
        Some(value) => ctx.at("profiles", |ctx| profiles(ctx, Some(value), &|_| false)),
    };
    let (profiles, fallbacks) = profiles.unzip();
    let modes = match map.get("modes") {
        None => Some(BTreeMap::new()),
        Some(value) => ctx.at("modes", |ctx| {
            modes(
                ctx,
                Some(value),
                map.get("profiles").and_then(Value::as_object),
            )
        }),
    };
    let relay = defaulted_object(
        ctx,
        map,
        "relay",
        |ctx, inner| {
            let before = ctx.count();
            let adversaries = optional(ctx, inner, "adversaries", |ctx, value| {
                let names = list(ctx, value, name)?;
                for (index, other) in names.iter().enumerate() {
                    let why = if !map
                        .get("profiles")
                        .and_then(Value::as_object)
                        .is_some_and(|profiles| profiles.contains_key(other))
                    {
                        "is not in [profiles]"
                    } else if names[..index].contains(other) {
                        "is listed twice"
                    } else {
                        continue;
                    };
                    ctx.at(index, |ctx| ctx.issue(format!("{other} {why}")));
                }
                Some(names)
            });
            unrecognized(ctx, inner, &["adversaries"]);
            (ctx.count() == before).then(|| Relay {
                adversaries: adversaries.unwrap_or_default(),
            })
        },
        Relay::default(),
    );
    let alerts = defaulted_object(
        ctx,
        map,
        "alerts",
        |ctx, inner| {
            let before = ctx.count();
            let thread_tokens_per_day = optional(
                ctx,
                inner,
                "thread_tokens_per_day",
                |ctx, value| match value {
                    Some(Value::Number(number)) => {
                        let tokens = number.as_u64();
                        if tokens.is_none() {
                            ctx.issue("must be a whole number of tokens, 0 or more");
                        }
                        tokens
                    }
                    other => {
                        mismatch(ctx, "number", other);
                        None
                    }
                },
            );
            unrecognized(ctx, inner, &["thread_tokens_per_day"]);
            (ctx.count() == before).then(|| Alerts {
                thread_tokens_per_day: thread_tokens_per_day.unwrap_or(THREAD_TOKENS_PER_DAY),
            })
        },
        Alerts::default(),
    );
    let superagent = match map.get("superagent") {
        None => Some(SuperagentConfig::default()),
        Some(value) => ctx.at("superagent", |ctx| {
            match serde_json::from_value::<SuperagentConfig>(value.clone()) {
                Ok(config) => match config.validate() {
                    Ok(()) => Some(config),
                    Err(error) => {
                        ctx.issue(error);
                        None
                    }
                },
                Err(error) => {
                    ctx.issue(error.to_string());
                    None
                }
            }
        }),
    };
    unrecognized(
        ctx,
        map,
        &[
            "timezone",
            "runtime",
            "binaries",
            "homes",
            "sources",
            "council",
            "reviews",
            "github",
            "relay",
            "alerts",
            "linear",
            "slack",
            "firebase",
            "host",
            "balancer",
            "superagent",
            "profiles",
            "modes",
        ],
    );
    Some(FleetToml {
        timezone: timezone?,
        runtime: runtime?,
        binaries: binaries?,
        homes: homes?,
        sources: sources?,
        council: council?,
        reviews: reviews?,
        github: github?,
        relay: relay?,
        alerts: alerts?,
        linear: if map.contains_key("linear") {
            Some(linear?)
        } else {
            None
        },
        slack: if map.contains_key("slack") {
            Some(slack?)
        } else {
            None
        },
        firebase,
        host: host?,
        balancer: balancer?,
        superagent: superagent?,
        profiles: profiles?,
        fallbacks: fallbacks?,
        modes: modes?,
    })
}

fn github_org(ctx: &mut Ctx, value: Option<&Value>) -> Option<String> {
    let text = string(ctx, value)?;
    let valid = (1..=39).contains(&text.len())
        && !text.starts_with('-')
        && text.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-');
    if valid {
        Some(text.to_string())
    } else {
        ctx.issue("must be a GitHub owner name");
        None
    }
}

fn github_config(ctx: &mut Ctx, map: &Map<String, Value>) -> Option<Github> {
    let before = ctx.count();
    let orgs = string_list(ctx, map, "orgs", github_org);
    if let Some(orgs) = &orgs {
        for (index, org) in orgs.iter().enumerate() {
            if orgs[..index]
                .iter()
                .any(|other| other.eq_ignore_ascii_case(org))
            {
                ctx.at("orgs", |ctx| {
                    ctx.at(index, |ctx| ctx.issue(format!("{org} is listed twice")))
                });
            }
        }
    }
    unrecognized(ctx, map, &["orgs"]);
    (ctx.count() == before).then(|| Github {
        orgs: orgs.unwrap_or_default(),
    })
}

fn linear_config(ctx: &mut Ctx, value: Option<&Value>) -> Option<LinearConfig> {
    let map = object(ctx, value)?;
    let agent = required(ctx, map, "agent", name);
    let project = required(ctx, map, "project", name);
    let keychain = keychain_service(ctx, map, "keychain", "fleet-linear");
    unrecognized(ctx, map, &["agent", "project", "keychain"]);
    Some(LinearConfig {
        agent: agent?,
        project: project?,
        keychain: keychain?,
    })
}

fn firebase_table(ctx: &mut Ctx, value: Option<&Value>) -> Option<FirebaseTable> {
    let map = object(ctx, value)?;
    let google_services = required(ctx, map, "google_services", absolute_path);
    let keychain = keychain_service(ctx, map, "keychain", "fleet-firebase");
    unrecognized(ctx, map, &["google_services", "keychain"]);
    Some(FirebaseTable {
        google_services: google_services?,
        keychain: keychain?,
    })
}

/// `^[UW][A-Z0-9]{2,20}$`.
pub fn is_slack_user(text: &str) -> bool {
    is_slack_id(text, &['U', 'W'])
}

pub fn is_slack_conversation(text: &str) -> bool {
    is_slack_id(text, &['C', 'G', 'D'])
}

pub fn is_slack_channel(text: &str) -> bool {
    is_slack_id(text, &['C', 'G'])
}

fn is_slack_id(text: &str, prefixes: &[char]) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|first| prefixes.contains(&first))
        && (2..=20).contains(&chars.clone().count())
        && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

fn keychain_service(
    ctx: &mut Ctx,
    map: &Map<String, Value>,
    key: &str,
    default: &str,
) -> Option<String> {
    match map.get(key) {
        None => Some(default.to_string()),
        Some(value) => ctx.at(key, |ctx| {
            let text = string(ctx, Some(value))?;
            if is_keychain_service(text) {
                Some(text.to_string())
            } else {
                ctx.issue("must match [A-Za-z0-9._-]{1,64}");
                None
            }
        }),
    }
}

/// `[slack.users]`: `github-login = "U…"`.
fn slack_users(ctx: &mut Ctx, value: Option<&Value>) -> Option<BTreeMap<String, String>> {
    let map = object(ctx, value)?;
    let before = ctx.count();
    let mut users = BTreeMap::new();
    for (login, id) in map {
        ctx.at(login.as_str(), |ctx| {
            let valid_login = !login.is_empty()
                && login.len() <= 39
                && login
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-');
            if !valid_login {
                ctx.issue("is not a GitHub login");
                return;
            }
            let Some(id) = string(ctx, Some(id)) else {
                return;
            };
            if is_slack_user(id) {
                users.insert(login.to_lowercase(), id.to_string());
            } else {
                ctx.issue("must match [UW][A-Z0-9]{2,20}");
            }
        });
    }
    (ctx.count() == before).then_some(users)
}

fn slack_config(ctx: &mut Ctx, value: Option<&Value>) -> Option<SlackConfig> {
    let map = object(ctx, value)?;
    let owner = required(ctx, map, "owner", |ctx, value| {
        let text = string(ctx, value)?;
        if is_slack_user(text) {
            Some(text.to_string())
        } else {
            ctx.issue("must match [UW][A-Z0-9]{2,20}");
            None
        }
    });
    let channel = match map.get("channel") {
        None => Some(None),
        Some(value) => ctx.at("channel", |ctx| {
            let text = string(ctx, Some(value))?;
            if is_slack_channel(text) {
                Some(Some(text.to_string()))
            } else {
                ctx.issue("must match [CG][A-Z0-9]{2,20}");
                None
            }
        }),
    };
    let read_channel = |ctx: &mut Ctx, value: Option<&Value>| {
        let text = string(ctx, value)?;
        if is_slack_channel(text) {
            Some(text.to_string())
        } else {
            ctx.issue("must match [CG][A-Z0-9]{2,20}");
            None
        }
    };
    let tech_pr_channel = optional(ctx, map, "tech_pr_channel", read_channel);
    let review_request_channel = optional(ctx, map, "review_request_channel", read_channel);
    let review_followup = optional(ctx, map, "review_followup", boolean);
    let users = optional(ctx, map, "users", slack_users);
    let fixed_notice = optional(ctx, map, "fixed_notice", boolean);
    let fixed_notice_text = match map.get("fixed_notice_text") {
        None => Some(FIXED_NOTICE_TEXT.to_string()),
        Some(value) => ctx.at("fixed_notice_text", |ctx| {
            let text = string(ctx, Some(value))?;
            if text.trim().is_empty() || text.chars().count() > 200 || text.contains('\n') {
                ctx.issue("must be one line of 1 to 200 characters");
                None
            } else {
                Some(text.to_string())
            }
        }),
    };
    let bot_keychain = keychain_service(ctx, map, "bot_keychain", "fleet-slack-bot");
    let app_keychain = keychain_service(ctx, map, "app_keychain", "fleet-slack-app");
    let user_keychain = keychain_service(ctx, map, "user_keychain", "fleet-slack-user");
    let review_reaction_channels =
        string_list(ctx, map, "review_reaction_channels", |ctx, value| {
            let text = string(ctx, value)?;
            if is_slack_channel(text) {
                Some(text.to_string())
            } else {
                ctx.issue("must match [CG][A-Z0-9]{2,20}");
                None
            }
        });
    let quiet = optional(ctx, map, "quiet", quiet_window);
    let mute = slack_classes(ctx, map, "mute");
    let digest = string_list(ctx, map, "digest", digest_class);
    let digest_at = match map.get("digest_at") {
        None => Some(vec![DIGEST_AT]),
        Some(value) => ctx.at("digest_at", |ctx| digest_times(ctx, value)),
    };
    let recap_at = match map.get("recap_at") {
        None => Some(Vec::new()),
        Some(value) => ctx.at("recap_at", |ctx| {
            let times = recap_times(ctx, value)?;
            let held = |key: &str| {
                map.get(key)
                    .and_then(Value::as_array)
                    .is_some_and(|items| items.iter().any(|item| item.as_str() == Some("report")))
            };
            let channels = (
                map.get("channel").and_then(Value::as_str),
                map.get("tech_pr_channel").and_then(Value::as_str),
            );
            if channels.1.is_none() {
                ctx.issue("needs slack.tech_pr_channel");
            } else if channels.0 == channels.1 {
                ctx.issue("needs slack.channel to differ from slack.tech_pr_channel");
            } else if held("mute") || held("digest") {
                ctx.issue("cannot be set while \"report\" is listed in slack.mute or slack.digest");
            } else {
                return Some(times);
            }
            None
        }),
    };
    let progress = optional(ctx, map, "progress", boolean);
    let agent = optional(ctx, map, "agent", boolean);
    let review_project = optional(ctx, map, "review_project", |ctx, value| {
        string(ctx, value).map(str::to_string)
    });
    let investigate_project = optional(ctx, map, "investigate_project", |ctx, value| {
        string(ctx, value).map(str::to_string)
    });
    let silent_after = optional(ctx, map, "silent_after", |ctx, value| match value {
        Some(Value::Number(number)) => match number.as_u64() {
            Some(minutes @ 30..=1440) => Some(minutes as u32),
            _ => {
                ctx.issue("must be a whole number of minutes from 30 to 1440");
                None
            }
        },
        other => {
            mismatch(ctx, "number", other);
            None
        }
    });
    unrecognized(
        ctx,
        map,
        &[
            "owner",
            "channel",
            "tech_pr_channel",
            "review_request_channel",
            "users",
            "review_followup",
            "fixed_notice",
            "fixed_notice_text",
            "bot_keychain",
            "app_keychain",
            "quiet",
            "mute",
            "digest",
            "digest_at",
            "recap_at",
            "progress",
            "silent_after",
            "agent",
            "review_project",
            "investigate_project",
            "review_reaction_channels",
            "user_keychain",
        ],
    );
    Some(SlackConfig {
        owner: owner?,
        channel: channel?,
        tech_pr_channel: if map.contains_key("tech_pr_channel") {
            Some(tech_pr_channel?)
        } else {
            None
        },
        review_followup: review_followup.unwrap_or(false),
        review_request_channel: if map.contains_key("review_request_channel") {
            Some(review_request_channel?)
        } else {
            None
        },
        users: if map.contains_key("users") {
            users?
        } else {
            BTreeMap::new()
        },
        fixed_notice: fixed_notice.unwrap_or(true),
        fixed_notice_text: fixed_notice_text?,
        bot_keychain: bot_keychain?,
        app_keychain: app_keychain?,
        user_keychain: user_keychain?,
        review_reaction_channels: review_reaction_channels?,
        quiet: if map.contains_key("quiet") {
            Some(quiet?)
        } else {
            None
        },
        mute: mute?,
        digest: digest?,
        digest_at: digest_at?,
        recap_at: recap_at?,
        progress: progress.unwrap_or(false),
        agent: agent.unwrap_or(false),
        review_project: if map.contains_key("review_project") {
            Some(review_project?)
        } else {
            None
        },
        investigate_project: if map.contains_key("investigate_project") {
            Some(investigate_project?)
        } else {
            None
        },
        silent_after: if map.contains_key("silent_after") {
            Some(silent_after?)
        } else {
            None
        },
    })
}

fn parse_clock(text: &str) -> Option<u16> {
    let (hours, minutes) = text.split_once(':')?;
    let digits = |part: &str| part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_digit());
    if !digits(hours) || !digits(minutes) {
        return None;
    }
    let (hours, minutes) = (hours.parse::<u16>().ok()?, minutes.parse::<u16>().ok()?);
    (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
}

fn clock(ctx: &mut Ctx, value: Option<&Value>) -> Option<u16> {
    let parsed = parse_clock(string(ctx, value)?);
    if parsed.is_none() {
        ctx.issue("must be a time of day as HH:MM");
    }
    parsed
}

fn digest_times(ctx: &mut Ctx, value: &Value) -> Option<Vec<u16>> {
    let Value::Array(values) = value else {
        return clock(ctx, Some(value)).map(|minute| vec![minute]);
    };
    let mut times = values
        .iter()
        .enumerate()
        .map(|(index, value)| ctx.at(index.to_string(), |ctx| clock(ctx, Some(value))))
        .collect::<Option<Vec<_>>>()?;
    times.sort_unstable();
    if !(1..=2).contains(&times.len()) || times.windows(2).any(|pair| pair[0] == pair[1]) {
        ctx.issue("must contain one or two different times");
        return None;
    }
    Some(times)
}

/// First and last minute of the day a recap may be scheduled at: 03:00 to 20:59.
const RECAP_EARLIEST: u16 = 3 * 60;
const RECAP_LATEST: u16 = 21 * 60 - 1;
const RECAP_GAP: u16 = 60;

fn recap_times(ctx: &mut Ctx, value: &Value) -> Option<Vec<u16>> {
    let Value::Array(values) = value else {
        mismatch(ctx, "array", Some(value));
        return None;
    };
    if !(1..=4).contains(&values.len()) {
        ctx.issue("must contain one to four times");
        return None;
    }
    let mut times = values
        .iter()
        .enumerate()
        .map(|(index, value)| ctx.at(index.to_string(), |ctx| clock(ctx, Some(value))))
        .collect::<Option<Vec<_>>>()?;
    if times
        .iter()
        .any(|t| !(RECAP_EARLIEST..=RECAP_LATEST).contains(t))
    {
        ctx.issue("times must be between 03:00 and 20:59");
        return None;
    }
    times.sort_unstable();
    if times.windows(2).any(|pair| pair[1] - pair[0] < RECAP_GAP) {
        ctx.issue("times must be at least 60 minutes apart");
        return None;
    }
    Some(times)
}

fn quiet_window(ctx: &mut Ctx, value: Option<&Value>) -> Option<(u16, u16)> {
    let text = string(ctx, value)?;
    let window = text.split_once('-').and_then(|(start, end)| {
        Some((parse_clock(start)?, parse_clock(end)?)).filter(|(start, end)| start != end)
    });
    if window.is_none() {
        ctx.issue("must be HH:MM-HH:MM with two different valid times");
    }
    window
}

fn slack_class(ctx: &mut Ctx, value: Option<&Value>) -> Option<String> {
    let text = string(ctx, value)?;
    if SLACK_CLASSES.contains(&text) {
        Some(text.to_string())
    } else if SLACK_IMMEDIATE_CLASSES.contains(&text) {
        ctx.issue(format!("\"{text}\" is never held: it needs the owner"));
        None
    } else {
        ctx.issue(format!(
            "unknown class \"{text}\": expected one of {}",
            SLACK_CLASSES.join(", ")
        ));
        None
    }
}

fn digest_class(ctx: &mut Ctx, value: Option<&Value>) -> Option<String> {
    if value.and_then(Value::as_str) == Some("progress") {
        ctx.issue("\"progress\" cannot be digested: mute it instead");
        return None;
    }
    slack_class(ctx, value)
}

fn slack_classes(ctx: &mut Ctx, map: &Map<String, Value>, key: &str) -> Option<Vec<String>> {
    string_list(ctx, map, key, slack_class)
}

fn binaries(ctx: &mut Ctx, value: Option<&Value>, runtime: Runtime) -> Option<Binaries> {
    let map = object(ctx, value)?;
    let node = optional(ctx, map, "node", |ctx, value| {
        string(ctx, value).map(str::to_string)
    });
    let herdr = if runtime == Runtime::Herdr {
        required(ctx, map, "herdr", absolute_path)
    } else {
        optional(ctx, map, "herdr", absolute_path)
    };
    let hc = optional(ctx, map, "hc", absolute_path);
    let herdr_app = optional(ctx, map, "herdr-app", absolute_path);
    let git = match map.get("git") {
        None => Some("/usr/bin/git".to_string()),
        Some(value) => ctx.at("git", |ctx| absolute_path(ctx, Some(value))),
    };
    let gh = optional(ctx, map, "gh", absolute_path);
    let claude = optional(ctx, map, "claude", absolute_path);
    let codex = optional(ctx, map, "codex", absolute_path);
    let pi = optional(ctx, map, "pi", absolute_path);
    let curl = optional(ctx, map, "curl", absolute_path);
    let security = optional(ctx, map, "security", absolute_path);
    unrecognized(
        ctx,
        map,
        &[
            "node",
            "herdr",
            "hc",
            "herdr-app",
            "git",
            "gh",
            "claude",
            "codex",
            "pi",
            "curl",
            "security",
        ],
    );
    let keep = |key: &str, parsed: Option<String>| -> Option<Option<String>> {
        if map.contains_key(key) {
            parsed.map(Some)
        } else {
            Some(None)
        }
    };
    Some(Binaries {
        node: keep("node", node)?,
        herdr: keep("herdr", herdr)?,
        hc: keep("hc", hc)?,
        herdr_app: keep("herdr-app", herdr_app)?,
        git: git?,
        gh: keep("gh", gh)?,
        claude: keep("claude", claude)?,
        codex: keep("codex", codex)?,
        pi: keep("pi", pi)?,
        curl: keep("curl", curl)?,
        security: keep("security", security)?,
    })
}

fn host(ctx: &mut Ctx, map: &Map<String, Value>) -> Option<Host> {
    let before = ctx.count();
    let idle = optional(ctx, map, "idle", |ctx, value| {
        let Some(Value::Array(items)) = value else {
            mismatch(ctx, "array", value);
            return None;
        };
        if items.is_empty() {
            ctx.issue("Too small: expected array to have >=1 items");
        }
        if items.len() > 8 {
            ctx.issue("Too big: expected array to have <=8 items");
        }
        list(ctx, value, idle_command)
    });
    unrecognized(ctx, map, &["idle"]);
    if ctx.count() != before {
        return None;
    }
    Some(Host { idle })
}

fn balancer(ctx: &mut Ctx, map: &Map<String, Value>) -> Option<Balancer> {
    let before = ctx.count();
    let enabled = optional(ctx, map, "enabled", boolean).unwrap_or(false);
    let min_memory_gb = optional(ctx, map, "min-memory-gb", |ctx, value| {
        whole_from_one(ctx, value, 64)
    });
    let min_disk_gb = optional(ctx, map, "min-disk-gb", |ctx, value| {
        whole_from_one(ctx, value, 1000)
    });
    let threads = optional(ctx, map, "threads", |ctx, value| whole(ctx, value, 0, 64));
    let machines = optional(ctx, map, "machines", |ctx, value| {
        let machines = list(ctx, value, machine)?;
        if machines.len() > BALANCER_MACHINES {
            ctx.issue(format!(
                "Too big: expected array to have <={BALANCER_MACHINES} items"
            ));
        }
        for (index, machine) in machines.iter().enumerate() {
            if machines[..index].iter().any(|m| m.name == machine.name) {
                ctx.at(index, |ctx| {
                    ctx.at("name", |ctx| {
                        ctx.issue(format!("{} is already a machine", machine.name));
                    });
                });
            }
        }
        Some(machines)
    })
    .unwrap_or_default();
    unrecognized(
        ctx,
        map,
        &[
            "enabled",
            "min-memory-gb",
            "min-disk-gb",
            "threads",
            "machines",
        ],
    );
    if ctx.count() == before && enabled && machines.is_empty() {
        ctx.at("enabled", |ctx| {
            ctx.issue("needs at least one [[balancer.machines]]");
        });
    }
    (ctx.count() == before).then(|| Balancer {
        enabled,
        min_memory_gb: min_memory_gb.unwrap_or(BALANCER_MEMORY_GB),
        min_disk_gb: min_disk_gb.unwrap_or(BALANCER_DISK_GB),
        threads,
        machines,
    })
}

fn machine(ctx: &mut Ctx, value: Option<&Value>) -> Option<Machine> {
    let map = object(ctx, value)?;
    let before = ctx.count();
    let name = required(ctx, map, "name", |ctx, value| {
        let name = name(ctx, value)?;
        if name == "local" {
            ctx.issue("is reserved for this machine");
            return None;
        }
        Some(name)
    });
    let ssh = required(ctx, map, "ssh", resource_name);
    let threads = optional(ctx, map, "threads", |ctx, value| {
        whole_from_one(ctx, value, 64)
    });
    let code = optional(ctx, map, "code", boolean);
    let hours = optional(ctx, map, "hours", quiet_window);
    unrecognized(ctx, map, &["name", "ssh", "threads", "code", "hours"]);
    if ctx.count() != before {
        return None;
    }
    Some(Machine {
        name: name?,
        ssh: ssh?,
        threads,
        code,
        hours,
    })
}

fn whole_from_one(ctx: &mut Ctx, value: Option<&Value>, max: u64) -> Option<u64> {
    whole(ctx, value, 1, max)
}

fn whole(ctx: &mut Ctx, value: Option<&Value>, min: u64, max: u64) -> Option<u64> {
    let Some(Value::Number(number)) = value else {
        mismatch(ctx, "number", value);
        return None;
    };
    let whole = number.as_u64().filter(|n| (min..=max).contains(n));
    if whole.is_none() {
        ctx.issue(format!("must be a whole number from {min} to {max}"));
    }
    whole
}

/// `z.tuple([absolutePath], z.string())`: an absolute path, then strings.
fn idle_command(ctx: &mut Ctx, value: Option<&Value>) -> Option<Vec<String>> {
    let Some(Value::Array(parts)) = value else {
        mismatch(ctx, "tuple", value);
        return None;
    };
    let before = ctx.count();
    let mut out = Vec::with_capacity(parts.len());
    for index in 0..parts.len().max(1) {
        let part = parts.get(index);
        let parsed = ctx.at(index, |ctx| {
            if index == 0 {
                absolute_path(ctx, part)
            } else {
                string(ctx, part).map(str::to_string)
            }
        });
        out.extend(parsed);
    }
    (ctx.count() == before).then_some(out)
}
