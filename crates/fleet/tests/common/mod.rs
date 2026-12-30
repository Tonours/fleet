//! Port of the parts of `test/helpers.ts` the ported tests use. Later steps
//! extend this file; names mirror the TS helpers in snake_case.
#![allow(dead_code)]

pub mod again;
pub mod clock;
pub mod database;
pub mod gh;
pub mod orders;
pub mod stub;
pub mod support;

use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;

/// `tempDir()`: a `/tmp/fleet-*` directory removed when dropped (the TS
/// registers an `afterEach` cleanup; here ownership does it). Under `/tmp`
/// so unix socket paths stay short.
pub fn temp_dir() -> TempDir {
    tempfile::Builder::new()
        .prefix("fleet-")
        // FLEET_TEST_TMP points at a case-sensitive volume to run the case tests on macOS.
        .tempdir_in(std::env::var("FLEET_TEST_TMP").unwrap_or_else(|_| "/tmp".into()))
        .expect("create temp dir")
}

/// Writes a program that another process copies into place. Linux refuses to
/// start a file that any process holds open for writing, and a child that another
/// test starts during the write would hold it open until its own exec.
pub fn write_program(path: &Path, text: &str) {
    let folder = temp_dir();
    let draft = folder.path().join("program");
    fs::write(&draft, text).expect("write the program");
    fs::set_permissions(&draft, fs::Permissions::from_mode(0o755)).expect("chmod the program");
    let copied = Command::new("/bin/cp")
        .args([&draft, path])
        .status()
        .expect("copy the program");
    assert!(copied.success(), "{copied}");
}

/// The `google-services.json` of a project with two Android apps, the second one Fleet's.
pub fn google_services() -> Value {
    let client = |package: &str, app: &str, key: &str| {
        json!({
            "client_info": {
                "mobilesdk_app_id": app,
                "android_client_info": {"package_name": package},
            },
            "api_key": [{"current_key": key}],
        })
    };
    json!({
        "project_info": {"project_id": "owner-alerts", "project_number": "123456789012"},
        "client": [
            client("com.example.other", "1:123456789012:android:other", "another-key"),
            client("com.tonours.fleet.desktop", "1:123456789012:android:fleet", "a-key-of-fleet"),
        ],
    })
}

/// `fakeBinary(dir, name)`: an executable `#!/bin/sh` stub.
pub fn fake_binary(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, "#!/bin/sh\n").expect("write fake binary");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod fake binary");
    path
}

/// The git that the tests start. On macOS `/usr/bin/git` is a launcher that takes longer to start than
/// the git behind it.
pub fn git_path() -> &'static str {
    let tools = "/Library/Developer/CommandLineTools/usr/bin/git";
    if Path::new(tools).exists() {
        tools
    } else {
        "/usr/bin/git"
    }
}

pub fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// `FleetFixture`: files are `(file name, content)` pairs; `Some(vec![])`
/// creates the directory empty, `None` does not create it.
#[derive(Default)]
pub struct FleetFixture {
    pub toml: Option<String>,
    pub agents: Option<Vec<(String, String)>>,
    pub projects: Option<Vec<(String, String)>>,
}

/// Build a file list from literals: `files(&[("calc.md", "...")])`.
pub fn files(entries: &[(&str, &str)]) -> Option<Vec<(String, String)>> {
    Some(
        entries
            .iter()
            .map(|(file, content)| (file.to_string(), content.to_string()))
            .collect(),
    )
}

/// What `writeFleet` returns in TS is the config directory; the root must
/// outlive it, so the root travels along.
pub struct Fleet {
    root: TempDir,
}

impl Fleet {
    pub fn config_dir(&self) -> PathBuf {
        self.root.path().join("config")
    }
}

pub fn write_fleet(fixture: FleetFixture) -> Fleet {
    let root = temp_dir();
    let bin = root.path().join("bin");
    fs::create_dir(&bin).expect("create bin");
    let node = fake_binary(&bin, "node");
    let herdr = fake_binary(&bin, "herdr");
    let claude = fake_binary(&bin, "claude");
    let config = root.path().join("config");
    fs::create_dir(&config).expect("create config");
    let toml = fixture.toml.unwrap_or_else(|| {
        format!(
            "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"{}\"\nherdr = \"{}\"\nclaude = \"{}\"\n",
            node.display(),
            herdr.display(),
            claude.display()
        )
    });
    fs::write(config.join("fleet.toml"), toml).expect("write fleet.toml");
    for (kind, entries) in [("agents", fixture.agents), ("projects", fixture.projects)] {
        let Some(entries) = entries else { continue };
        fs::create_dir(config.join(kind)).expect("create kind dir");
        for (file, content) in entries {
            fs::write(config.join(kind).join(file), content).expect("write fixture file");
        }
    }
    Fleet { root }
}

/// `binDir(configDir)`; `join(configDir, "..", "bin")` normalizes the `..`.
pub fn bin_dir(config_dir: &Path) -> PathBuf {
    config_dir
        .parent()
        .map_or_else(|| PathBuf::from("bin"), |parent| parent.join("bin"))
}

pub fn agent_file(frontmatter: &str, role: &str) -> String {
    format!("---\n{frontmatter}\n---\n{role}\n")
}

/// `agentFile(frontmatter)` with the TS default role.
pub fn agent_file_default(frontmatter: &str) -> String {
    agent_file(frontmatter, "You watch PRs.")
}

pub fn project_file(frontmatter: &str, instructions: &str) -> String {
    format!("---\n{frontmatter}\n---\n{instructions}\n")
}

/// `projectFile(frontmatter)` with the TS default instructions.
pub fn project_file_default(frontmatter: &str) -> String {
    project_file(frontmatter, "Be careful.")
}

/// `inertEffect(name, reconciles = true)`: an effect tool that refuses to
/// check or apply and, when `reconciles`, reports every effect absent.
pub struct InertEffect {
    name: String,
    reconciles: bool,
}

pub fn inert_effect(name: &str, reconciles: bool) -> InertEffect {
    InertEffect {
        name: name.to_string(),
        reconciles,
    }
}

impl fleet::tools::registry::EffectTool for InertEffect {
    fn name(&self) -> &str {
        &self.name
    }

    fn check<'a>(
        &'a self,
        _args: &'a serde_json::Value,
        _preconditions: &'a [fleet::storage::db::Precondition],
    ) -> fleet::tools::registry::LocalFuture<
        'a,
        Result<fleet::tools::registry::CheckResult, fleet::tools::registry::ToolError>,
    > {
        Box::pin(async {
            Ok(fleet::tools::registry::CheckResult::Failed(
                "inert test tool".to_string(),
            ))
        })
    }

    fn apply<'a>(
        &'a self,
        _args: &'a serde_json::Value,
        _marker: &'a str,
    ) -> fleet::tools::registry::LocalFuture<
        'a,
        Result<fleet::tools::registry::ApplyResult, fleet::tools::registry::ToolError>,
    > {
        Box::pin(async {
            Err(fleet::tools::registry::ToolError(
                "inert test tool".to_string(),
            ))
        })
    }

    fn reconcile<'a>(
        &'a self,
        _args: &'a serde_json::Value,
        _marker: &'a str,
    ) -> Option<
        fleet::tools::registry::LocalFuture<
            'a,
            Result<fleet::tools::registry::ReconcileResult, fleet::tools::registry::ToolError>,
        >,
    > {
        self.reconciles
            .then(|| -> fleet::tools::registry::LocalFuture<'a, _> {
                Box::pin(async { Ok(fleet::tools::registry::ReconcileResult::Absent) })
            })
    }
}
