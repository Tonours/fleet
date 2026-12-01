//! Neutral skill names: the invocation per harness and where each harness finds a skill.

use fleet::config::schema::HarnessKind;
use fleet::harness::skills::{found, invoke};
use fleet::harness::transcripts::Homes;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

fn homes(root: &Path) -> Homes {
    Homes {
        claude: root.join("claude").display().to_string(),
        codex: root.join("codex").display().to_string(),
        pi: root.join("pi").display().to_string(),
    }
}

fn skill(dir: &Path, name: &str) {
    fs::create_dir_all(dir.join(name)).unwrap();
    fs::write(dir.join(name).join("SKILL.md"), "---\nname: x\n---\n").unwrap();
}

#[test]
fn invokes_a_skill_in_each_harness_own_syntax() {
    assert_eq!(invoke(HarnessKind::Claude, "plan-loop", ""), "/plan-loop");
    assert_eq!(
        invoke(HarnessKind::Pi, "pr-council-review", "<pr>"),
        "/skill:pr-council-review <pr>"
    );
    assert_eq!(
        invoke(HarnessKind::Codex, "implement", "a b"),
        "$implement a b"
    );
}

#[test]
fn finds_a_skill_in_the_harness_home_and_pi_also_under_agents() {
    let root = TempDir::new().unwrap();
    let homes = homes(root.path());
    let home = root.path().join("home");
    let home_text = home.display().to_string();
    skill(&root.path().join("claude/skills"), "plan-loop");
    skill(&root.path().join("codex/skills"), "implement");
    skill(&root.path().join("pi/skills"), "plan-loop");
    skill(&home.join(".agents/skills"), "pr-council-review");
    fs::create_dir_all(root.path().join("claude/skills/empty")).unwrap();
    let elsewhere = root.path().join("elsewhere");
    skill(&elsewhere, "linked");
    std::os::unix::fs::symlink(
        elsewhere.join("linked"),
        root.path().join("claude/skills/linked"),
    )
    .unwrap();

    assert!(found(HarnessKind::Claude, &homes, &home_text, "plan-loop"));
    assert!(found(HarnessKind::Claude, &homes, &home_text, "linked"));
    fs::create_dir_all(root.path().join("claude/commands")).unwrap();
    fs::write(
        root.path().join("claude/commands/implement.md"),
        "Implement.\n",
    )
    .unwrap();
    assert!(found(HarnessKind::Claude, &homes, &home_text, "implement"));
    assert!(!found(HarnessKind::Pi, &homes, &home_text, "implement"));
    assert!(!found(HarnessKind::Claude, &homes, &home_text, "empty"));
    assert!(!found(
        HarnessKind::Claude,
        &homes,
        &home_text,
        "pr-council-review"
    ));
    assert!(found(HarnessKind::Codex, &homes, &home_text, "implement"));
    assert!(!found(
        HarnessKind::Codex,
        &homes,
        &home_text,
        "pr-council-review"
    ));
    assert!(found(HarnessKind::Pi, &homes, &home_text, "plan-loop"));
    assert!(found(
        HarnessKind::Pi,
        &homes,
        &home_text,
        "pr-council-review"
    ));
    assert!(!found(HarnessKind::Pi, &homes, &home_text, "implement"));
}
