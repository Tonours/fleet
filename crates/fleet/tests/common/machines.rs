//! A Fleet as another machine sees it, for the tests of `[balancer]`.

use crate::common::git_path;
use crate::support::{Env, git, project_with, repos};
use fleet::config::schema::ProjectSpec;
use fleet::daemon::machine::Machine;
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

pub fn machine(env: &Env, projects: Vec<ProjectSpec>) -> Machine {
    let proc = proc(Path::new(&env.dir));
    Machine::new(
        Rc::clone(&env.threads),
        Rc::clone(&env.storage),
        projects.into(),
        git_path(),
        &proc,
        Path::new(&env.dir),
    )
}
