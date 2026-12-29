//! Skills by neutral name: how each harness invokes one and where it finds it.

use crate::config::schema::HarnessKind;
use crate::harness::transcripts::Homes;
use serde::Serialize;
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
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

/// A skill as its harness calls it, with what it says of itself.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub description: String,
}

const MOST_SKILLS: usize = 300;
const MOST_READ: u64 = 64 * 1024;
const MOST_TOLD: usize = 240;

/// The skills that a person can call in a session of `kind`, by name.
pub fn listed(kind: HarnessKind, homes: &Homes, home: &str) -> Vec<Skill> {
    let mut found = BTreeMap::new();
    for dir in skill_dirs(kind, homes, home) {
        for (name, path) in entries(&dir) {
            read(&mut found, name, &path.join("SKILL.md"));
        }
    }
    if kind == HarnessKind::Claude {
        for (name, path) in entries(&Path::new(&homes.claude).join("commands")) {
            if let Some(name) = name.strip_suffix(".md") {
                read(&mut found, name.to_string(), &path);
            }
        }
    }
    found.into_values().flatten().take(MOST_SKILLS).collect()
}

fn entries(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| Some((entry.file_name().into_string().ok()?, entry.path())))
        .collect()
}

/// The first folder that has a name keeps it, as the harness does, even when a person cannot call it.
fn read(found: &mut BTreeMap<String, Option<Skill>>, name: String, file: &Path) {
    let plain = name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
    if !plain || name.is_empty() || name.len() > 64 || found.contains_key(&name) || !file.is_file()
    {
        return;
    }
    found.insert(name.clone(), None);
    let mut text = String::new();
    let whole = fs::File::open(file)
        .and_then(|file| file.take(MOST_READ).read_to_string(&mut text))
        .is_ok();
    if !whole {
        return;
    }
    let head = head(&text);
    let field = |key: &str| {
        // Many descriptions hold a colon without quotes: a harness reads them, a strict parser does not.
        head.lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))
            .map(|value| value.trim().trim_matches(['"', '\'']).to_string())
    };
    let parsed = serde_yaml_ng::from_str::<serde_json::Value>(head).unwrap_or_default();
    if parsed["user-invocable"] == false || field("user-invocable").as_deref() == Some("false") {
        return;
    }
    let description = parsed["description"]
        .as_str()
        .map(str::to_string)
        .or_else(|| field("description"))
        .unwrap_or_default();
    let mut description = description.split_whitespace().collect::<Vec<_>>().join(" ");
    if description.len() > MOST_TOLD {
        description.truncate(description.floor_char_boundary(MOST_TOLD));
        description.push('…');
    }
    found.insert(name.clone(), Some(Skill { name, description }));
}

/// The lines between the two marks at the top of the file, or nothing.
fn head(text: &str) -> &str {
    let Some(rest) = text
        .strip_prefix("---")
        .map(|rest| rest.trim_start_matches('\r'))
    else {
        return "";
    };
    rest.split_once("\n---").map_or("", |(head, _)| head)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_what_a_person_can_call_with_what_it_says_of_itself() {
        let root = tempfile::tempdir().unwrap();
        let home = |name: &str| root.path().join(name).to_string_lossy().into_owned();
        let homes = Homes {
            claude: home("claude"),
            codex: home("codex"),
            pi: home("pi"),
        };
        let write = |path: &str, text: &str| {
            let path = root.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write(
            "claude/skills/plan/SKILL.md",
            "---\nname: plan\ndescription: >\n  Drafts a plan.\n  Then challenges it.\n---\nBody\n---\n",
        );
        write(
            "claude/skills/pr/SKILL.md",
            "---\r\ndescription: Opens a PR. Use: publication\r\n---\r\n",
        );
        write(
            "claude/skills/inner/SKILL.md",
            "---\ndescription: Not for people\nuser-invocable: false\n---\n",
        );
        write("claude/skills/two words/SKILL.md", "---\n---\n");
        write("claude/skills/empty/notes.md", "");
        write("claude/commands/fix.md", "Fix it.");
        write("claude/commands/fix.md.bak", "Old.");
        write("claude/commands/plan.md", "Hidden by the skill.");
        write("pi/skills/plan/SKILL.md", "---\ndescription: Of Pi\n---\n");
        write(
            "me/.agents/skills/plan/SKILL.md",
            "---\ndescription: Shared\n---\n",
        );
        write(
            "pi/skills/kept/SKILL.md",
            "---\nuser-invocable: false\n---\n",
        );
        write(
            "me/.agents/skills/kept/SKILL.md",
            "---\ndescription: Not the one that Pi runs\n---\n",
        );
        write(
            "me/.agents/skills/long/SKILL.md",
            &format!("---\ndescription: {}\n---\n", "é".repeat(400)),
        );
        let told = |kind| {
            listed(kind, &homes, &home("me"))
                .into_iter()
                .map(|skill| (skill.name, skill.description))
                .collect::<Vec<_>>()
        };
        let pair = |name: &str, says: &str| (name.to_string(), says.to_string());
        assert_eq!(
            told(HarnessKind::Claude),
            [
                pair("fix", ""),
                pair("plan", "Drafts a plan. Then challenges it."),
                pair("pr", "Opens a PR. Use: publication"),
            ]
        );
        assert_eq!(
            told(HarnessKind::Pi),
            [
                pair("long", &format!("{}…", "é".repeat(120))),
                pair("plan", "Of Pi")
            ]
        );
        assert_eq!(told(HarnessKind::Codex), []);
    }
}
