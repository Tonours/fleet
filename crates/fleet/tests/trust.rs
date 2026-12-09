//! Port of `test/trust.test.ts`.

mod common;

use common::{temp_dir, text};
use fleet::harness::trust::{TRUST_FIELD, create_trust_reader, shape_problem};
use serde_json::{Map, Value, json};
use std::fs::{self, File, FileTimes};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

fn real(path: &Path) -> PathBuf {
    fs::canonicalize(path).expect("realpath")
}

fn config(projects: Value, age_ms: u64) -> (PathBuf, tempfile::TempDir) {
    let dir = temp_dir();
    let file = dir.path().join(".claude.json");
    fs::write(
        &file,
        json!({"userID": "x", "projects": projects}).to_string(),
    )
    .expect("write");
    let mtime = SystemTime::now() - Duration::from_millis(age_ms);
    File::options()
        .write(true)
        .open(&file)
        .expect("open")
        .set_times(FileTimes::new().set_modified(mtime))
        .expect("utimes");
    (file, dir)
}

fn trusted(paths: &[&Path]) -> Value {
    let mut map = Map::new();
    for path in paths {
        map.insert(text(path), json!({"hasTrustDialogAccepted": true}));
    }
    Value::Object(map)
}

fn strings(paths: &[&Path]) -> Vec<String> {
    paths.iter().map(|path| text(path)).collect()
}

// it: lists the repositories Claude Code has not trusted, under their path or its real one
#[test]
fn lists_the_repositories_claude_code_has_not_trusted() {
    let tmp = temp_dir();
    let root = real(tmp.path());
    let (trusted_dir, refused, unknown, linked) = (
        root.join("trusted"),
        root.join("refused"),
        root.join("unknown"),
        root.join("linked"),
    );
    for dir in [&trusted_dir, &refused, &unknown] {
        fs::create_dir(dir).expect("mkdir");
    }
    symlink(&trusted_dir, &linked).expect("symlink");
    let mut projects = Map::new();
    projects.insert(text(&trusted_dir), json!({"hasTrustDialogAccepted": true}));
    projects.insert(text(&refused), json!({"hasTrustDialogAccepted": false}));
    projects.insert(
        "/elsewhere".to_string(),
        json!({"hasTrustDialogAccepted": true}),
    );
    let (file, _keep) = config(Value::Object(projects), 0);
    let gone = root.join("gone");
    let untrusted = create_trust_reader(&file).untrusted(&strings(&[
        &trusted_dir,
        &refused,
        &unknown,
        &linked,
        &gone,
    ]));
    assert_eq!(untrusted, strings(&[&refused, &unknown, &gone]));
}

// it: checks the folder Claude Code checks for a thread: the git root of a configured folder, or the main worktree of a linked one
#[test]
fn checks_the_folder_claude_code_checks_for_a_thread() {
    let tmp = temp_dir();
    let root = real(tmp.path());
    let (main, side, other, outer) = (
        root.join("main"),
        root.join("side"),
        root.join("other"),
        root.join("outer"),
    );
    fs::create_dir_all(main.join(".git/worktrees/side")).expect("mkdir");
    fs::create_dir(main.join("src")).expect("mkdir");
    fs::write(main.join(".git/worktrees/side/commondir"), "../..\n").expect("write");
    fs::create_dir_all(side.join("lib")).expect("mkdir");
    fs::write(
        side.join(".git"),
        format!("gitdir: {}\n", main.join(".git/worktrees/side").display()),
    )
    .expect("write");
    fs::create_dir_all(other.join(".git")).expect("mkdir");
    fs::create_dir(other.join("src")).expect("mkdir");
    fs::create_dir_all(outer.join(".git/modules/inner")).expect("mkdir");
    fs::create_dir(outer.join("inner")).expect("mkdir");
    fs::write(outer.join("inner/.git"), "gitdir: ../.git/modules/inner\n").expect("write");
    let (file, _keep) = config(
        trusted(&[&main, &other.join("src"), &outer.join(".git/modules/inner")]),
        0,
    );
    let untrusted = create_trust_reader(&file).untrusted(&strings(&[
        &main.join("src"),
        &side,
        &side.join("lib"),
        &other.join("src"),
        &other,
        &outer.join("inner"),
    ]));
    assert_eq!(untrusted, strings(&[&other.join("src"), &other]));
}

// it: takes a bare repository as its own root, a linked .git by its real target, and the folder of a .git pointing nowhere
#[test]
fn takes_a_bare_repository_as_its_own_root() {
    let tmp = temp_dir();
    let root = real(tmp.path());
    let work = root.join("work");
    let cache = work.join("cache.git");
    let solo = root.join("solo.git");
    let store = root.join("store/shared.git");
    let linked = root.join("linked");
    let broken = root.join("broken");
    fs::create_dir_all(work.join(".git")).expect("mkdir");
    for bare in [&cache, &solo] {
        fs::create_dir_all(bare.join("objects")).expect("mkdir");
        fs::create_dir(bare.join("refs")).expect("mkdir");
        fs::write(bare.join("HEAD"), "ref: refs/heads/main\n").expect("write");
    }
    fs::create_dir_all(&store).expect("mkdir");
    fs::create_dir(&linked).expect("mkdir");
    symlink(&store, linked.join(".git")).expect("symlink");
    fs::create_dir(&broken).expect("mkdir");
    fs::write(
        broken.join(".git"),
        format!("gitdir: {}\n", root.join("gone").display()),
    )
    .expect("write");
    let main = root.join("deep/main");
    let alias = root.join("deep/alias");
    fs::create_dir_all(main.join(".git/worktrees/alias")).expect("mkdir");
    fs::write(main.join(".git/worktrees/alias/commondir"), "../..\n").expect("write");
    fs::create_dir(&alias).expect("mkdir");
    symlink(main.join(".git/worktrees/alias"), alias.join(".git")).expect("symlink");
    let (file, _keep) = config(trusted(&[&work, &solo, &store, &broken, &main]), 0);
    let untrusted =
        create_trust_reader(&file).untrusted(&strings(&[&cache, &solo, &linked, &broken, &alias]));
    assert_eq!(untrusted, strings(&[&cache]));
}

// it: reads the file again once it changes
#[test]
fn reads_the_file_again_once_it_changes() {
    let tmp = temp_dir();
    let repo = real(tmp.path());
    let (file, _keep) = config(json!({}), 60_000);
    let reader = create_trust_reader(&file);
    let repos = strings(&[&repo]);
    assert_eq!(reader.untrusted(&repos), repos);
    fs::write(&file, json!({"projects": trusted(&[&repo])}).to_string()).expect("write");
    assert_eq!(reader.untrusted(&repos), Vec::<String>::new());
}

// it: reports nothing from a file it cannot read as Claude Code's config
#[test]
fn reports_nothing_from_a_file_it_cannot_read() {
    let tmp = temp_dir();
    let repo = real(tmp.path());
    let dir = temp_dir();
    let (array_projects, _k1) = config(json!([]), 0);
    let (string_projects, _k2) = config(json!("projects"), 0);
    let broken = dir.path().join("broken.json");
    fs::write(&broken, "{ not json").expect("write");
    let array = dir.path().join("array.json");
    fs::write(&array, "[]").expect("write");
    for unreadable_shape in [&array_projects, &string_projects] {
        assert_eq!(
            create_trust_reader(unreadable_shape).untrusted(&strings(&[&repo])),
            strings(&[&repo]),
            "{}",
            unreadable_shape.display()
        );
    }
    let files = [
        dir.path().join("missing.json"),
        dir.path().to_path_buf(),
        broken,
        array,
    ];
    for file in files {
        assert_eq!(
            create_trust_reader(&file).untrusted(&strings(&[&repo])),
            Vec::<String>::new(),
            "{}",
            file.display()
        );
    }
}

// it: tells an unknown trust (missing or invalid config) from a refused one
#[test]
fn trust_is_none_when_the_config_is_missing_or_invalid() {
    let tmp = temp_dir();
    let root = real(tmp.path());
    let repos = strings(&[&root.join("repo")]);
    assert_eq!(
        create_trust_reader(root.join("missing.json")).trust(&repos),
        None
    );
    let broken = root.join("broken.json");
    fs::write(&broken, "{not json").expect("write");
    assert_eq!(create_trust_reader(&broken).trust(&repos), None);
}

#[test]
fn a_config_without_projects_or_with_the_wrong_type_reads_every_repository_as_untrusted() {
    let tmp = temp_dir();
    let root = real(tmp.path());
    let repos = strings(&[&root.join("repo")]);
    for (name, body) in [
        ("empty.json", "{}"),
        ("array.json", "[]"),
        ("string.json", r#"{"projects": "x"}"#),
        ("list.json", r#"{"projects": []}"#),
    ] {
        let file = root.join(name);
        fs::write(&file, body).expect("write");
        let reader = create_trust_reader(&file);
        assert_eq!(reader.trust(&repos), Some(repos.clone()), "{name}");
        assert_eq!(reader.untrusted(&repos), repos, "{name}");
    }
}

#[test]
fn shape_problem_names_the_missing_field_and_stays_silent_when_it_is_present() {
    let missing = json!({"userID": "x"});
    assert!(shape_problem(&missing).is_some_and(|text| text.contains("`projects`")));
    let wrong = json!({"projects": 3});
    assert!(shape_problem(&wrong).is_some_and(|text| text.contains("not an object")));
    let renamed = json!({"projects": {"/r": {"trustAccepted": true}}});
    assert!(shape_problem(&renamed).is_some_and(|text| text.contains(TRUST_FIELD)));
    let mistyped = json!({"projects": {"/r": {TRUST_FIELD: "yes"}}});
    assert!(shape_problem(&mistyped).is_some());
    let present = json!({"projects": {"/r": {TRUST_FIELD: false}, "/s": {}}});
    assert_eq!(shape_problem(&present), None);
    assert_eq!(shape_problem(&json!({"projects": {}})), None);
}

// it: trust lists the paths Claude Code has not trusted
#[test]
fn trust_lists_the_untrusted_paths() {
    let tmp = temp_dir();
    let root = real(tmp.path());
    let (yes, no) = (root.join("yes"), root.join("no"));
    for dir in [&yes, &no] {
        fs::create_dir(dir).expect("mkdir");
    }
    let (file, _keep) = config(trusted(&[&yes]), 0);
    let reader = create_trust_reader(&file);
    assert_eq!(reader.trust(&strings(&[&yes])), Some(Vec::new()));
    assert_eq!(reader.trust(&strings(&[&yes, &no])), Some(strings(&[&no])));
}

// Claude Code does not document `hasTrustDialogAccepted`. If a release drops
// it, every repository must read as untrusted (the board asks the owner)
// instead of trusted or silently absent.
#[test]
fn a_config_without_the_trust_field_reads_every_repository_as_untrusted() {
    let tmp = temp_dir();
    let root = real(tmp.path());
    let repo = root.join("repo");
    fs::create_dir_all(repo.join(".git")).expect("mkdir");
    let renamed = json!({ text(&repo): { "trustAccepted": true, "allowedTools": [] } });
    let (file, _keep) = config(renamed, 0);
    let reader = create_trust_reader(&file);
    assert_eq!(reader.trust(&strings(&[&repo])), Some(strings(&[&repo])));
    assert_eq!(reader.untrusted(&strings(&[&repo])), strings(&[&repo]));
}

// Canary against the installed Claude Code. Set `FLEET_CLAUDE_JSON_CANARY` to
// its `~/.claude.json`: the test fails when the file has projects and none
// carries the flag as a boolean, which means the reader is blind. Unset, it
// does nothing (CI machines have no Claude config).
#[test]
fn the_installed_claude_config_still_carries_the_trust_field() {
    let Some(path) = std::env::var_os("FLEET_CLAUDE_JSON_CANARY") else {
        return;
    };
    let info = fs::metadata(&path).expect("stat the canary config");
    assert!(
        info.is_file() && info.len() <= 16 * 1024 * 1024,
        "the canary config is not a regular file under the reader's 16 MiB limit"
    );
    let config: Value =
        serde_json::from_slice(&fs::read(&path).expect("read the canary config")).expect("json");
    assert_eq!(
        shape_problem(&config),
        None,
        "Claude Code changed its config and the trust reader is blind"
    );
    let projects = config["projects"].as_object().expect("`projects` object");
    assert!(!projects.is_empty(), "the canary config lists no project");
}
