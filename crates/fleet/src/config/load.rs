//! `fleet.toml`, `agents/*.md`, `projects/*.md` and `automations/*.md` into a
//! [`FleetConfig`], every refusal as one message.
//!
//! Intentional difference from the TS: TOML and YAML syntax errors carry the
//! Rust parsers' text after the same `invalid TOML: ` / `invalid YAML: `
//! prefix.

use super::schema::{
    AgentSpec, AutomationSpec, Binaries, FirebaseConfig, FleetConfig, FleetToml, HARNESS_KINDS,
    HarnessKind, HarnessProfile, Issue, LinearMode, ProjectSpec, harness_value, is_name, js_trim,
    parse_agent_frontmatter, parse_automation_frontmatter, parse_fleet_toml,
    parse_project_frontmatter,
};
use crate::errno;
use crate::harness::kinds::with_allow;
use crate::harness::skills::{COUNCIL, LINEAR_WORKER, found, skill_dirs};
use crate::harness::transcripts::{homedir, resolve_homes};
use crate::ids::is_opaque;
use crate::peer::native::access_x_ok;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::Path;
use std::sync::Mutex;

/// Staged file contents keyed by `agents/x.md`-style names; `None` deletes.
pub type Overlay = HashMap<String, Option<String>>;

pub type LoadResult = Result<FleetConfig, Vec<String>>;

/// The package of Fleet's Android app, `identifier` in `app/desktop/src-tauri/tauri.conf.json`.
const ANDROID_APP: &str = "com.tonours.fleet.desktop";

fn describe_issues(file: &str, issues: &[Issue]) -> Vec<String> {
    issues
        .iter()
        .map(|issue| {
            if issue.path.is_empty() {
                format!("{file}: {}", issue.message)
            } else {
                format!("{file}: {}: {}", issue.path, issue.message)
            }
        })
        .collect()
}

fn read_text(
    path: &Path,
    file: &str,
    errors: &mut Vec<String>,
    overlay: &Overlay,
) -> Option<String> {
    if let Some(Some(staged)) = overlay.get(file) {
        return Some(staged.clone());
    }
    match fs::read(path) {
        // `readFileSync(path, "utf8")` replaces invalid sequences.
        Ok(bytes) => Some(String::from_utf8_lossy(&bytes).into_owned()),
        Err(error) => {
            errors.push(format!(
                "{file}: cannot read: {}",
                errno::fs_message(&error, "open", &path.to_string_lossy())
            ));
            None
        }
    }
}

struct Parts {
    frontmatter: Value,
    body: String,
}

/// The exact source between the delimiters, including its original line endings.
pub(crate) fn markdown_parts(text: &str) -> Result<(&str, &str), String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.split_inclusive('\n');
    let first = lines.next().unwrap_or_default();
    let delimiter = |s: &str| matches!(s, "---" | "---\n" | "---\r\n" | "---\r");
    if !delimiter(first) {
        return Err("must start with a --- line".into());
    }
    let start = first.len();
    let mut end = start;
    for next in lines {
        if delimiter(next) {
            return Ok((&text[start..end], &text[end + next.len()..]));
        }
        end += next.len();
    }
    Err("frontmatter has no closing --- line".into())
}

fn split_frontmatter(text: &str) -> Result<Parts, String> {
    let (yaml, body) = markdown_parts(text)?;
    // The loader historically parses the joined frontmatter lines without the final newline.
    let yaml = yaml.strip_suffix('\n').unwrap_or(yaml);
    let yaml = yaml.strip_suffix('\r').unwrap_or(yaml);
    let frontmatter = if yaml.trim().is_empty() {
        Value::Null
    } else {
        serde_yaml_ng::from_str::<Value>(yaml).map_err(|error| format!("invalid YAML: {error}"))?
    };
    if !frontmatter.is_object() {
        return Err("frontmatter must be a YAML mapping".to_string());
    }
    Ok(Parts {
        frontmatter,
        body: js_trim(&body.replace("\r\n", "\n")).to_string(),
    })
}

struct MarkdownEntry {
    file: String,
    name: String,
    frontmatter: Value,
    body: String,
}

fn list_dir(dir: &Path, subdir: &str, errors: &mut Vec<String>) -> Vec<String> {
    let dir_text = dir.to_string_lossy();
    let metadata = match fs::metadata(dir) {
        Ok(metadata) => metadata,
        Err(error) if errno::is_not_found(&error) => return Vec::new(),
        Err(error) => {
            errors.push(format!(
                "{subdir}: cannot read: {}",
                errno::fs_message(&error, "stat", &dir_text)
            ));
            return Vec::new();
        }
    };
    if !metadata.is_dir() {
        errors.push(format!("{subdir}: must be a directory"));
        return Vec::new();
    }
    match fs::read_dir(dir) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect(),
        Err(error) => {
            errors.push(format!(
                "{subdir}: cannot read: {}",
                errno::fs_message(&error, "scandir", &dir_text)
            ));
            Vec::new()
        }
    }
}

/// Logs a stray entry (editor backup, `Thumbs.db`, a folder) once per process:
/// the watchdog reloads the configuration every interval. `kind` completes
/// "not a ..." in the log line.
fn skip_stray(path: &Path, file: &str, kind: &str) {
    static SEEN: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    let first = SEEN
        .lock()
        .map(|mut seen| seen.insert(path.to_string_lossy().into_owned()))
        .unwrap_or(false);
    if first {
        eprintln!("fleet: config: skipping {file}: not a {kind}");
    }
}

fn read_markdown_dir(
    config_dir: &Path,
    subdir: &str,
    errors: &mut Vec<String>,
    overlay: &Overlay,
) -> Vec<MarkdownEntry> {
    let dir = config_dir.join(subdir);
    let mut names: BTreeSet<String> = list_dir(&dir, subdir, errors).into_iter().collect();
    let prefix = format!("{subdir}/");
    for (file, text) in overlay {
        let Some(entry) = file.strip_prefix(&prefix) else {
            continue;
        };
        if text.is_none() {
            names.remove(entry);
        } else {
            names.insert(entry.to_string());
        }
    }
    let mut entries = Vec::new();
    for entry in names {
        if entry.starts_with('.') {
            continue;
        }
        let file = format!("{subdir}/{entry}");
        let path = dir.join(&entry);
        let staged = overlay.contains_key(&file);
        let refuse = |errors: &mut Vec<String>| {
            errors.push(format!(
                "{file}: only Markdown files (*.md) are allowed here"
            ));
        };
        // `.MD` is a mistake worth refusing; any other suffix is a stray.
        let markdown = entry.ends_with(".md");
        if !markdown && entry.to_ascii_lowercase().ends_with(".md") {
            refuse(errors);
            continue;
        }
        if !markdown && !staged {
            skip_stray(&path, &file, "Markdown file");
            continue;
        }
        let is_file = staged
            || match fs::metadata(&path) {
                Ok(metadata) => metadata.is_file(),
                Err(error) => {
                    errors.push(format!(
                        "{file}: cannot read: {}",
                        errno::fs_message(&error, "stat", &path.to_string_lossy())
                    ));
                    continue;
                }
            };
        let Some(name) = entry.strip_suffix(".md").filter(|_| is_file) else {
            if staged {
                refuse(errors);
            } else {
                skip_stray(&path, &file, "file");
            }
            continue;
        };
        if !is_name(name) {
            errors.push(format!("{file}: file name must match [a-z][a-z0-9-]*.md"));
            continue;
        }
        let Some(text) = read_text(&path, &file, errors, overlay) else {
            continue;
        };
        match split_frontmatter(&text) {
            Err(error) => errors.push(format!("{file}: {error}")),
            Ok(parts) => entries.push(MarkdownEntry {
                file,
                name: name.to_string(),
                frontmatter: parts.frontmatter,
                body: parts.body,
            }),
        }
    }
    entries
}

/// `entry`'s frontmatter with a `key` that names a `[profiles]` entry
/// replaced by that profile's inline form.
fn with_profile(
    entry: &MarkdownEntry,
    key: &str,
    profiles: &BTreeMap<String, HarnessProfile>,
    errors: &mut Vec<String>,
) -> Option<Value> {
    let mut frontmatter = entry.frontmatter.clone();
    if let Some(Value::String(name)) = frontmatter.get(key) {
        let Some(profile) = profiles.get(name) else {
            errors.push(format!(
                "{}: {key}: profile \"{name}\" is not in fleet.toml [profiles]",
                entry.file
            ));
            return None;
        };
        frontmatter[key] = harness_value(profile);
    }
    Some(frontmatter)
}

fn load_agent(
    entry: &MarkdownEntry,
    profiles: &BTreeMap<String, HarnessProfile>,
    errors: &mut Vec<String>,
) -> Option<AgentSpec> {
    let frontmatter = with_profile(entry, "harness", profiles, errors)?;
    let parsed = match parse_agent_frontmatter(&frontmatter) {
        Ok(parsed) => parsed,
        Err(issues) => {
            errors.extend(describe_issues(&entry.file, &issues));
            return None;
        }
    };
    if let Some(name) = parsed.name.as_deref().filter(|name| *name != entry.name) {
        errors.push(format!(
            "{}: name: \"{name}\" differs from the file name",
            entry.file
        ));
        return None;
    }
    if entry.body.is_empty() {
        errors.push(format!("{}: body (the agent's role) is empty", entry.file));
        return None;
    }
    if parsed.harness.kind == HarnessKind::Codex && !parsed.allow.is_empty() {
        errors.push(format!(
            "{}: allow: nothing enforces it on the codex harness",
            entry.file
        ));
        return None;
    }
    if let Some(name) = &parsed.pane_profile {
        let Some(profile) = profiles.get(name) else {
            errors.push(format!(
                "{}: paneProfile: profile \"{name}\" is not in fleet.toml [profiles]",
                entry.file
            ));
            return None;
        };
        if profile.kind == HarnessKind::Codex && !parsed.allow.is_empty() {
            errors.push(format!(
                "{}: paneProfile: nothing enforces allow on the codex harness",
                entry.file
            ));
            return None;
        }
    }
    Some(AgentSpec {
        name: entry.name.clone(),
        role: entry.body.clone(),
        harness: with_allow(parsed.harness, &parsed.allow),
        harness_profile: entry
            .frontmatter
            .get("harness")
            .and_then(Value::as_str)
            .map(str::to_owned),
        pane_profile: parsed.pane_profile,
        project: parsed.project,
        triggers: parsed.triggers,
        tools: parsed.tools,
        autonomy: parsed.autonomy,
        can_ask: parsed.can_ask,
        slack: parsed.slack,
        allow: parsed.allow,
        specialist: parsed.specialist,
    })
}

fn load_project(
    entry: &MarkdownEntry,
    profiles: &BTreeMap<String, HarnessProfile>,
    errors: &mut Vec<String>,
) -> Option<ProjectSpec> {
    let frontmatter = with_profile(entry, "threadHarness", profiles, errors)?;
    let parsed = match parse_project_frontmatter(&frontmatter) {
        Ok(parsed) => parsed,
        Err(issues) => {
            errors.extend(describe_issues(&entry.file, &issues));
            return None;
        }
    };
    if let Some(slug) = parsed.slug.as_deref().filter(|slug| *slug != entry.name) {
        errors.push(format!(
            "{}: slug: \"{slug}\" differs from the file name",
            entry.file
        ));
        return None;
    }
    if entry.body.is_empty() {
        errors.push(format!(
            "{}: body (the project's instructions) is empty",
            entry.file
        ));
        return None;
    }
    if let Some(name) = parsed
        .follow_up_profile
        .as_deref()
        .filter(|name| !profiles.contains_key(*name))
    {
        errors.push(format!(
            "{}: followUpProfile: profile \"{name}\" is not in fleet.toml [profiles]",
            entry.file
        ));
        return None;
    }
    if let Some(relay) = &parsed.relay {
        let unknown: Vec<String> = [
            ("planProfile", &relay.plan_profile),
            ("implementProfile", &relay.implement_profile),
        ]
        .into_iter()
        .filter(|(_, name)| !profiles.contains_key(*name))
        .map(|(key, name)| {
            format!(
                "{}: relay.{key}: profile \"{name}\" is not in fleet.toml [profiles]",
                entry.file
            )
        })
        .collect();
        if !unknown.is_empty() {
            errors.extend(unknown);
            return None;
        }
    }
    Some(ProjectSpec {
        slug: entry.name.clone(),
        goal: parsed.goal,
        dir: parsed.dir,
        repos: parsed.repos,
        instructions: entry.body.clone(),
        thread_harness: parsed.thread_harness,
        follow_up_profile: parsed.follow_up_profile,
        relay: parsed.relay,
        rules: parsed.rules,
        can_ask: parsed.can_ask,
        linear: parsed.linear,
        setup: parsed.setup,
        worktree: parsed.worktree,
        queue: parsed.queue,
        orders: parsed.orders,
    })
}

fn load_automation(entry: &MarkdownEntry, errors: &mut Vec<String>) -> Option<AutomationSpec> {
    let parsed = match parse_automation_frontmatter(&entry.frontmatter) {
        Ok(parsed) => parsed,
        Err(issues) => {
            errors.extend(describe_issues(&entry.file, &issues));
            return None;
        }
    };
    if entry.body.is_empty() {
        errors.push(format!(
            "{}: body (what the automation is for) is empty",
            entry.file
        ));
        return None;
    }
    Some(AutomationSpec {
        name: entry.name.clone(),
        on: parsed.on,
        mode: parsed.mode,
        repos: parsed.repos,
        per_day: parsed.per_day,
        per_subject: parsed.per_subject,
        description: entry.body.clone(),
    })
}

pub fn check_project(
    slug: &str,
    text: &str,
    binaries: &Binaries,
) -> Result<ProjectSpec, Vec<String>> {
    let file = format!("projects/{slug}.md");
    if !is_name(slug) {
        return Err(vec![format!(
            "{file}: file name must match [a-z][a-z0-9-]*.md"
        )]);
    }
    let parts = split_frontmatter(text).map_err(|error| vec![format!("{file}: {error}")])?;
    let mut errors = Vec::new();
    let entry = MarkdownEntry {
        file,
        name: slug.to_string(),
        frontmatter: parts.frontmatter,
        body: parts.body,
    };
    let project = load_project(&entry, &BTreeMap::new(), &mut errors);
    if let Some(project) = &project {
        check_harness_binaries(
            binaries,
            &[],
            std::slice::from_ref(project),
            &BTreeMap::new(),
            &mut errors,
        );
    }
    match project {
        Some(project) if errors.is_empty() => Ok(project),
        _ => Err(errors),
    }
}

fn is_executable_file(path: &str) -> bool {
    fs::metadata(path).is_ok_and(|metadata| metadata.is_file()) && access_x_ok(path)
}

fn load_fleet_toml(
    config_dir: &Path,
    errors: &mut Vec<String>,
    overlay: &Overlay,
) -> Option<super::schema::FleetToml> {
    let text = read_text(
        &config_dir.join("fleet.toml"),
        "fleet.toml",
        errors,
        overlay,
    )?;
    let raw = match toml::from_str::<Value>(&text) {
        Ok(raw) => raw,
        Err(error) => {
            errors.push(format!("fleet.toml: invalid TOML: {error}"));
            return None;
        }
    };
    let parsed = match parse_fleet_toml(&raw) {
        Ok(parsed) => parsed,
        Err(issues) => {
            errors.extend(describe_issues("fleet.toml", &issues));
            return None;
        }
    };
    let idle = parsed.host.idle.iter().flatten().enumerate();
    let executables = parsed
        .binaries
        .entries()
        .into_iter()
        .map(|(key, path)| (format!("binaries.{key}"), path))
        .chain(idle.filter_map(|(index, command)| {
            command
                .first()
                .map(|path| (format!("host.idle.{index}"), path.as_str()))
        }));
    for (key, path) in executables {
        if !is_executable_file(path) {
            errors.push(format!(
                "fleet.toml: {key}: {path} is not an executable file"
            ));
        }
    }
    Some(parsed)
}

fn check_harness_binaries(
    binaries: &Binaries,
    agents: &[AgentSpec],
    projects: &[ProjectSpec],
    profiles: &BTreeMap<String, HarnessProfile>,
    errors: &mut Vec<String>,
) {
    let mut used = HashMap::new();
    for (name, profile) in profiles {
        used.insert(profile.kind, format!("fleet.toml profiles.{name}"));
    }
    for agent in agents {
        used.insert(agent.harness.kind, format!("agents/{}.md", agent.name));
    }
    for project in projects {
        used.insert(
            project.thread_harness.kind,
            format!("projects/{}.md", project.slug),
        );
    }
    for kind in HARNESS_KINDS {
        if let Some(user) = used.get(&kind)
            && binaries.harness(kind).is_none()
        {
            errors.push(format!(
                "fleet.toml: binaries.{}: required, harness \"{}\" is used by {user}",
                kind.as_str(),
                kind.as_str()
            ));
        }
    }
}

/// The skills fleet's own tasks run, against the harness that runs them: live
/// Linear workers and Slack-requested reviews both run on Claude.
fn check_skills(toml: &FleetToml, projects: &[ProjectSpec], errors: &mut Vec<String>) {
    let live = projects.iter().any(|project| {
        project
            .linear
            .as_ref()
            .is_some_and(|linear| linear.mode == LinearMode::Live)
    });
    let council = toml.binaries.gh.is_some()
        && toml.sources.review_watch.is_none()
        && toml.slack.as_ref().is_some_and(|slack| {
            slack.review_project.is_some()
                || projects.iter().any(|project| !project.repos.is_empty())
        });
    let needs = [
        (
            live,
            "linear",
            "live Linear workers run",
            &LINEAR_WORKER[..],
        ),
        (
            council,
            "slack",
            "a Slack-requested review runs",
            &[COUNCIL][..],
        ),
    ];
    let homes = resolve_homes(&toml.homes, None);
    let home = homedir();
    let kind = HarnessKind::Claude;
    let mut named = BTreeSet::new();
    for (_, key, runner, skills) in needs.into_iter().filter(|(needed, ..)| *needed) {
        for skill in skills {
            if !found(kind, &homes, &home, skill) && named.insert(*skill) {
                let dir = skill_dirs(kind, &homes, &home)[0]
                    .join(skill)
                    .join("SKILL.md");
                errors.push(format!(
                    "fleet.toml: {key}: the {} harness has no skill \"{skill}\" ({}), which {runner}",
                    kind.as_str(),
                    dir.display()
                ));
            }
        }
    }
}

fn check_slack(toml: &FleetToml, projects: &[ProjectSpec], errors: &mut Vec<String>) {
    let Some(slack) = &toml.slack else {
        return;
    };
    // A routine alert is always its own message: neither a mute nor a digest
    // may swallow it, so the configuration says what happens.
    if toml.sources.routines.is_some() {
        for key in ["mute", "digest"] {
            let held = if key == "mute" {
                &slack.mute
            } else {
                &slack.digest
            };
            if held.iter().any(|class| class == "report") {
                errors.push(format!(
                    "fleet.toml: sources.routines: cannot be set while \"report\" is listed in slack.{key}"
                ));
            }
        }
    }
    for (key, name) in [
        ("review_project", &slack.review_project),
        ("investigate_project", &slack.investigate_project),
    ] {
        if let Some(name) = name
            && !projects.iter().any(|project| &project.slug == name)
        {
            errors.push(format!(
                "fleet.toml: slack.{key}: \"{name}\" names no project"
            ));
        }
    }
}

/// A specialist acts with owner rights on the repos it owns (ADR 0024):
/// its `allow` list bounds it, and no GitHub repo has two.
fn check_specialists(agents: &[AgentSpec], errors: &mut Vec<String>) {
    let mut owners: BTreeMap<&str, &str> = BTreeMap::new();
    for agent in agents {
        let Some(specialist) = &agent.specialist else {
            continue;
        };
        let file = format!("agents/{}.md", agent.name);
        if agent.name == "chief-of-staff" {
            errors.push(format!(
                "{file}: specialist: the interlocutor speaks for the owner and cannot be a specialist"
            ));
        }
        if agent.allow.is_empty() {
            errors.push(format!(
                "{file}: allow: a specialist acts with owner rights and needs an allow list"
            ));
        }
        // Its exchange pane is named after it, and a pane name has at most
        // 32 characters.
        if agent.name.len() > 32 {
            errors.push(format!(
                "{file}: a specialist's name names its exchange pane, so it has at most 32 characters"
            ));
        }
        for repo in &specialist.repos {
            match owners.insert(repo.as_str(), agent.name.as_str()) {
                Some(other) if other != agent.name => errors.push(format!(
                    "{file}: specialist.repos: \"{repo}\" is already owned by agents/{other}.md"
                )),
                _ => {}
            }
        }
    }
}

/// The Linear intake: `[linear]` against the agents, projects and binaries,
/// and each project's team mapping against the others.
fn check_linear(
    toml: &FleetToml,
    agents: &[AgentSpec],
    projects: &[ProjectSpec],
    errors: &mut Vec<String>,
) {
    let mut teams: Vec<(&str, &str)> = Vec::new();
    for project in projects {
        let Some(linear) = &project.linear else {
            continue;
        };
        let file = format!("projects/{}.md", project.slug);
        if toml.linear.is_none() {
            errors.push(format!(
                "{file}: linear: requires a [linear] table in fleet.toml"
            ));
        }
        if let Some((_, other)) = teams.iter().find(|(team, _)| *team == linear.team) {
            errors.push(format!(
                "{file}: linear: team {} is already mapped by projects/{other}.md",
                linear.team
            ));
        } else {
            teams.push((&linear.team, &project.slug));
        }
        if linear.mode == LinearMode::Live {
            let required = [
                ("claude", &toml.binaries.claude),
                ("pi", &toml.binaries.pi),
                ("gh", &toml.binaries.gh),
            ];
            for (key, path) in required {
                if path.is_none() {
                    errors.push(format!(
                        "{file}: linear: mode live requires binaries.{key} in fleet.toml"
                    ));
                }
            }
        }
    }
    let Some(linear) = &toml.linear else {
        return;
    };
    match agents.iter().find(|agent| agent.name == linear.agent) {
        None => errors.push(format!(
            "fleet.toml: linear.agent: \"{}\" is not an agent",
            linear.agent
        )),
        Some(agent) if agent.harness.kind == HarnessKind::Codex => errors.push(format!(
            "fleet.toml: linear.agent: \"{}\" must use the claude or pi harness",
            linear.agent
        )),
        Some(_) => {}
    }
    match projects
        .iter()
        .find(|project| project.slug == linear.project)
    {
        None => errors.push(format!(
            "fleet.toml: linear.project: \"{}\" names no project",
            linear.project
        )),
        Some(project) => {
            if !project.repos.is_empty() {
                errors.push(format!(
                    "fleet.toml: linear.project: \"{}\" must have no repos",
                    linear.project
                ));
            }
            if project.linear.is_some() {
                errors.push(format!(
                    "fleet.toml: linear.project: \"{}\" must not have a linear mapping itself",
                    linear.project
                ));
            }
        }
    }
    for (key, path) in [
        ("curl", toml.binaries.curl()),
        ("security", toml.binaries.security()),
    ] {
        if !is_executable_file(path) {
            errors.push(format!(
                "fleet.toml: binaries.{key}: {path} is not an executable file"
            ));
        }
    }
}

fn load_firebase(toml: &FleetToml, errors: &mut Vec<String>) -> Option<FirebaseConfig> {
    let table = toml.firebase.as_ref()?;
    let read = read_google_services(&table.google_services);
    let [project, sender, app, key] = read
        .map_err(|why| errors.push(format!("fleet.toml: firebase.google_services: {why}")))
        .ok()?;
    Some(FirebaseConfig {
        project,
        sender,
        app,
        key,
        keychain: table.keychain.clone(),
    })
}

/// The id and the number of the project, the id of Fleet's app in it and its API key. An error quotes none of them.
fn read_google_services(path: &str) -> Result<[String; 4], String> {
    let bytes = fs::read(path).map_err(|error| errno::fs_message(&error, "open", path))?;
    let file: Value = serde_json::from_slice(&bytes).map_err(|_| format!("{path} is not JSON"))?;
    let package = |client: &&Value| {
        client["client_info"]["android_client_info"]["package_name"] == ANDROID_APP
    };
    let clients = file["client"].as_array();
    let client = clients
        .and_then(|clients| clients.iter().find(package))
        .ok_or_else(|| format!("{path} has no Android app {ANDROID_APP}"))?;
    let text = |from: &Value, pointer: &str| {
        from.pointer(pointer)
            .and_then(Value::as_str)
            .filter(|text| is_opaque(text, 256))
            .map(String::from)
            .ok_or_else(|| format!("{path} has no valid {pointer}"))
    };
    Ok([
        text(&file, "/project_info/project_id")?,
        text(&file, "/project_info/project_number")?,
        text(client, "/client_info/mobilesdk_app_id")?,
        text(client, "/api_key/0/current_key")?,
    ])
}

pub fn load_config(config_dir: &Path, overlay: &Overlay) -> LoadResult {
    load_config_in(config_dir, overlay, None)
}

/// The `[modes]` names of `fleet.toml` as it is now, read without checking
/// the launch config; `None` when the file does not parse.
pub fn mode_names(config_dir: &Path) -> Option<Vec<String>> {
    let toml = load_fleet_toml(config_dir, &mut Vec::new(), &Overlay::new())?;
    Some(toml.modes.into_keys().collect())
}

/// `[firebase]` as `fleet.toml` has it now, read without checking the launch config.
pub fn firebase(config_dir: &Path) -> Result<Option<FirebaseConfig>, Vec<String>> {
    let mut errors = Vec::new();
    let toml = load_fleet_toml(config_dir, &mut errors, &Overlay::new());
    let firebase = toml.and_then(|toml| load_firebase(&toml, &mut errors));
    if errors.is_empty() {
        Ok(firebase)
    } else {
        Err(errors)
    }
}

/// Merges `[modes.<name>]` over the base: its profiles replace the base ones
/// of the same name (with their fallback lists), its homes replace the base
/// homes key by key. An unknown mode or a missing home folder is an error.
fn apply_mode(toml: &mut FleetToml, name: &str, errors: &mut Vec<String>) {
    let Some(mode) = toml.modes.get(name).cloned() else {
        errors.push(format!("fleet.toml: modes: \"{name}\" is not a mode"));
        return;
    };
    for (profile, harness) in mode.profiles {
        toml.fallbacks.remove(&profile);
        if let Some(fallback) = mode.fallbacks.get(&profile) {
            toml.fallbacks.insert(profile.clone(), fallback.clone());
        }
        toml.profiles.insert(profile, harness);
    }
    for (key, home, base) in [
        ("claude", mode.homes.claude, &mut toml.homes.claude),
        ("codex", mode.homes.codex, &mut toml.homes.codex),
        ("pi", mode.homes.pi, &mut toml.homes.pi),
    ] {
        let Some(home) = home else { continue };
        if !Path::new(&home).is_dir() {
            errors.push(format!(
                "fleet.toml: modes.{name}.homes.{key}: {home} is not a directory"
            ));
        }
        *base = Some(home);
    }
}

/// `load_config` under a mode (`None` = the base config).
pub fn load_config_in(config_dir: &Path, overlay: &Overlay, mode: Option<&str>) -> LoadResult {
    let mut errors = Vec::new();
    let mut toml = load_fleet_toml(config_dir, &mut errors, overlay);
    if let (Some(toml), Some(name)) = (toml.as_mut(), mode) {
        apply_mode(toml, name, &mut errors);
    }
    let no_profiles = BTreeMap::new();
    let profiles = toml.as_ref().map_or(&no_profiles, |toml| &toml.profiles);
    let agents: Vec<AgentSpec> = read_markdown_dir(config_dir, "agents", &mut errors, overlay)
        .iter()
        .filter_map(|entry| load_agent(entry, profiles, &mut errors))
        .collect();
    let projects: Vec<ProjectSpec> =
        read_markdown_dir(config_dir, "projects", &mut errors, overlay)
            .iter()
            .filter_map(|entry| load_project(entry, profiles, &mut errors))
            .collect();
    let automations: Vec<AutomationSpec> =
        read_markdown_dir(config_dir, "automations", &mut errors, overlay)
            .iter()
            .filter_map(|entry| load_automation(entry, &mut errors))
            .collect();

    let slugs: BTreeSet<&str> = projects
        .iter()
        .map(|project| project.slug.as_str())
        .collect();
    for agent in &agents {
        if let Some(project) = agent
            .project
            .as_deref()
            .filter(|project| !slugs.contains(project))
        {
            errors.push(format!(
                "agents/{}.md: project: \"{project}\" names no project",
                agent.name
            ));
        }
    }
    check_specialists(&agents, &mut errors);
    if let Some(toml) = &toml {
        check_harness_binaries(
            &toml.binaries,
            &agents,
            &projects,
            &toml.profiles,
            &mut errors,
        );
        if let Some(reviewer) = toml.reviews.agent.as_deref() {
            if !agents.iter().any(|agent| agent.name == reviewer) {
                errors.push(format!(
                    "fleet.toml: reviews.agent: \"{reviewer}\" is not an agent"
                ));
            }
            if toml.reviews.trusted_requester_ids.is_empty() {
                errors.push(
                    "fleet.toml: reviews.trusted-requester-ids: required by reviews.agent"
                        .to_string(),
                );
            }
            if toml.binaries.gh.is_none() {
                errors.push("fleet.toml: binaries.gh: required by reviews.agent".to_string());
            }
            if toml.sources.review_watch.is_some() {
                errors.push("fleet.toml: sources.review-watch: cannot be set together with reviews.agent, the native review engine would review the same request".to_string());
            }
        }
        check_linear(toml, &agents, &projects, &mut errors);
        check_skills(toml, &projects, &mut errors);
        check_slack(toml, &projects, &mut errors);
        if toml.superagent.router
            || toml.superagent.watchdog.enabled
            || toml.superagent.ahead.enabled
        {
            match agents.iter().find(|agent|agent.name=="chief-of-staff") {
                Some(agent) if agent.harness.kind == HarnessKind::Claude || (agent.harness.kind == HarnessKind::Pi && !agent.allow.is_empty()) => {},
                _ => errors.push("fleet.toml: superagent: router, watchdog and ahead require a Claude chief-of-staff, or a Pi one with an allow list".into()),
            }
        }
        if toml.superagent.ahead.enabled {
            if !crate::harness::run::ahead_sandbox_available() {
                errors.push(format!(
                    "fleet.toml: {}",
                    crate::harness::run::AHEAD_SANDBOX_REQUIRED
                ));
            }
            if toml.binaries.gh.is_none() {
                errors.push("fleet.toml: binaries.gh: required by ahead".into());
            }
            for rule in &toml.superagent.ahead.rules {
                let path = std::fs::canonicalize(&rule.path).ok();
                if path.is_none()
                    || !projects
                        .iter()
                        .flat_map(|project| &project.repos)
                        .any(|repo| std::fs::canonicalize(repo).ok() == path)
                {
                    errors.push(format!(
                        "fleet.toml: ahead {} path must name an existing configured project repo",
                        rule.repo
                    ));
                }
            }
        }
    }

    let firebase = toml
        .as_ref()
        .and_then(|toml| load_firebase(toml, &mut errors));
    match toml {
        Some(toml) if errors.is_empty() => Ok(FleetConfig {
            timezone: toml.timezone,
            runtime: toml.runtime,
            binaries: toml.binaries,
            homes: toml.homes,
            sources: toml.sources,
            council: toml.council,
            reviews: toml.reviews,
            github: toml.github,
            relay: toml.relay,
            alerts: toml.alerts,
            linear: toml.linear,
            slack: toml.slack,
            firebase,
            host: toml.host,
            balancer: toml.balancer,
            superagent: toml.superagent,
            profiles: toml.profiles,
            fallbacks: toml.fallbacks,
            modes: toml.modes,
            mode: mode.map(str::to_string),
            agents,
            projects,
            automations,
        }),
        _ => Err(errors),
    }
}

/// Convenience for callers that stage nothing (`loadConfig(dir)` in TS).
pub fn load_config_dir(config_dir: &Path) -> LoadResult {
    load_config(config_dir, &Overlay::new())
}
