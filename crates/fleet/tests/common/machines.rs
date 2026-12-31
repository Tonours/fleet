//! A Fleet as another machine sees it, for the tests of `[balancer]`.

use crate::common::git_path;
#[cfg(target_os = "linux")]
use crate::common::{FleetFixture, files, project_file_default, support::Setup, write_fleet};
use crate::support::{Env, git, project_with, repos};
#[cfg(target_os = "linux")]
use crate::{fixtures, platform};
use fleet::config::schema::ProjectSpec;
use fleet::daemon::machine::Machine;
use fleet::daemon::panes::PaneStatus;
use fleet::harness::trust::create_trust_reader;
use fleet::runtime::AgentStatus;
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// A project whose one repo has the GitHub origin `acme/web`, and the stand-in
/// for ssh through which git reaches it.
pub fn web() -> (ProjectSpec, PathBuf) {
    let made = repos();
    let ssh = PathBuf::from(format!("{}.ssh", made.origin));
    let script = format!("#!/bin/sh\nexec git upload-pack '{}'\n", made.origin);
    fs::write(&ssh, script).unwrap();
    fs::set_permissions(&ssh, fs::Permissions::from_mode(0o755)).unwrap();
    let github = "git@github.com:Acme/web.git";
    git(&made.clone, &["remote", "set-url", "origin", github]);
    let ssh_command = ssh.display().to_string();
    git(&made.clone, &["config", "core.sshCommand", &ssh_command]);
    let clone = made.clone.clone();
    (project_with(|project| project.repos = vec![clone]), ssh)
}

/// The memory of a machine at rest, whatever this one is doing.
pub fn proc(dir: &Path) -> PathBuf {
    let proc = dir.join("proc");
    fs::create_dir_all(proc.join("pressure")).unwrap();
    fs::write(proc.join("meminfo"), "MemAvailable: 8388608 kB\n").unwrap();
    fs::write(proc.join("pressure/memory"), "some avg60=1.50 total=1\n").unwrap();
    proc
}

/// Claude Code trusts `repos`, unless a test wrote its configuration in `home`.
fn trusts(home: &Path, repos: &[String]) -> PathBuf {
    let file = home.join(".claude.json");
    if !file.exists() {
        let real = |repo: &String| fs::canonicalize(repo).map(|path| path.display().to_string());
        let entry = |repo: &String| {
            let key = real(repo).unwrap_or_else(|_| repo.clone());
            (key, json!({ "hasTrustDialogAccepted": true }))
        };
        let projects: serde_json::Map<String, Value> = repos.iter().map(entry).collect();
        fs::write(&file, json!({ "projects": projects }).to_string()).unwrap();
    }
    file
}

pub fn machine(env: &Env, projects: Vec<ProjectSpec>) -> Machine {
    let dir = Path::new(&env.dir);
    let repos: Vec<String> = projects.iter().flat_map(|one| one.repos.clone()).collect();
    Machine {
        threads: Rc::clone(&env.threads),
        storage: Rc::clone(&env.storage),
        projects: projects.into(),
        git: git_path().to_string(),
        proc: proc(dir),
        data: dir.to_path_buf(),
        trust: create_trust_reader(trusts(dir, &repos)),
        pane_state: Rc::new(|_| Box::pin(async { Ok(PaneStatus::Agent(AgentStatus::Working)) })),
        blocked_since: Rc::new(|_| None),
    }
}

/// A project `p1` and a real daemon's configuration, on its own fake herdr.
#[cfg(target_os = "linux")]
pub fn installed(root: &Path, herdr: &platform::FakeHerdr, more: &str, repo: &str) -> Setup {
    let project = root.join("p1");
    fs::create_dir_all(&project).unwrap();
    trusts(root, &[repo.to_string()]);
    Setup::with_fleet(write_fleet(FleetFixture {
        toml: Some(format!(
            "timezone = \"Europe/Paris\"\n[binaries]\nnode = {:?}\nherdr = {:?}\nclaude = {:?}\n[homes]\nclaude = {root:?}\n{more}",
            platform::node_path(),
            fixtures::bound_herdr(&herdr.binary, &herdr.dir),
            platform::install_fake_harness(root),
        )),
        agents: None,
        projects: files(&[(
            "p1.md",
            &project_file_default(&format!(
                "goal: First\ndir: {}\nrepos:\n  - {repo}\nthreadHarness:\n  kind: claude",
                project.display()
            )),
        )]),
    }))
}

/// The reply of the daemon on `socket`, an error included.
#[cfg(target_os = "linux")]
pub async fn request(socket: &Path, method: &str, params: Value) -> Value {
    let body = json!({ "method": method, "params": params });
    let socket = socket.to_path_buf();
    let reply = tokio::task::spawn_blocking(move || fleet::client::request(&socket, &body, 30_000));
    reply.await.unwrap().unwrap()
}
