//! Skills by neutral name: how each harness invokes one and where it finds it.

use crate::config::schema::HarnessKind;
use crate::harness::transcripts::Homes;
use std::path::{Path, PathBuf};

/// The skills a live Linear worker runs (`daemon::linear::worker_task`).
pub const LINEAR_WORKER: [&str; 3] = ["plan-loop", "plan-implement", "implement"];
/// The skill a Slack-requested review runs (`daemon::prs::council_task`).
pub const COUNCIL: &str = "pr-council-review";

/// The command that runs `skill` with `args` in a session of `kind`.
pub fn invoke(kind: HarnessKind, skill: &str, args: &str) -> String {
    let command = match kind {
        HarnessKind::Claude => format!("/{skill}"),
        HarnessKind::Pi => format!("/skill:{skill}"),
        HarnessKind::Codex => format!("${skill}"),
    };
    if args.is_empty() {
        command
    } else {
        format!("{command} {args}")
    }
}

/// The folders a harness of `kind` loads user skills from, first one first;
/// `home` is the user's home.
pub fn skill_dirs(kind: HarnessKind, homes: &Homes, home: &str) -> Vec<PathBuf> {
    match kind {
        HarnessKind::Claude => vec![Path::new(&homes.claude).join("skills")],
        HarnessKind::Codex => vec![Path::new(&homes.codex).join("skills")],
        HarnessKind::Pi => vec![
            Path::new(&homes.pi).join("skills"),
            Path::new(home).join(".agents").join("skills"),
        ],
    }
}

/// Whether a harness of `kind` finds `skill`: a `SKILL.md` file in its
/// folder, through a symbolic link or not, or for Claude a legacy command
/// file `commands/<skill>.md`.
pub fn found(kind: HarnessKind, homes: &Homes, home: &str, skill: &str) -> bool {
    let command = kind == HarnessKind::Claude
        && Path::new(&homes.claude)
            .join("commands")
            .join(format!("{skill}.md"))
            .is_file();
    command
        || skill_dirs(kind, homes, home)
            .iter()
            .any(|dir| dir.join(skill).join("SKILL.md").is_file())
}
