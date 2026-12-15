//! The strict reader behind the owner's access checks. Every folder and every
//! Claude config here is synthetic; the installed one is never read.
use fleet::harness::trust_check::{Checked, MAX_SOURCE, check};
use serde_json::{Value, json};
use std::cell::Cell;
use std::ffi::{CString, OsStr};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

struct Rig {
    _dir: tempfile::TempDir,
    root: PathBuf,
    file: PathBuf,
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    let file = root.join("claude.json");
    Rig {
        _dir: dir,
        root,
        file,
    }
}

fn store(dir: &Path) {
    fs::create_dir_all(dir.join("objects")).unwrap();
    fs::create_dir_all(dir.join("refs")).unwrap();
    fs::write(dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
}

fn text(path: &Path) -> String {
    path.to_str().unwrap().to_owned()
}

fn fifo(path: &Path) {
    let name = CString::new(path.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
}

impl Rig {
    /// A main checkout with a real layout.
    fn repo(&self, name: &str) -> PathBuf {
        let dir = self.root.join(name);
        store(&dir.join(".git"));
        dir
    }

    fn worktree(&self, main: &Path, name: &str) -> PathBuf {
        let admin = main.join(".git/worktrees").join(name);
        fs::create_dir_all(&admin).unwrap();
        fs::write(admin.join("HEAD"), "ref: refs/heads/side\n").unwrap();
        fs::write(admin.join("commondir"), "../..\n").unwrap();
        let dir = self.root.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
        fs::write(
            admin.join("gitdir"),
            format!("{}\n", dir.join(".git").display()),
        )
        .unwrap();
        dir
    }

    fn trust(&self, entries: &[(&Path, Value)]) {
        let projects: serde_json::Map<_, _> = entries
            .iter()
            .map(|(path, entry)| (text(path), entry.clone()))
            .collect();
        fs::write(&self.file, json!({"projects":projects}).to_string()).unwrap();
    }

    fn check(&self, repos: &[&Path]) -> Checked {
        let repos: Vec<_> = repos.iter().map(|path| text(path)).collect();
        let started = Instant::now();
        let checked = check(&self.file, &repos, &|| false).expect("not cancelled");
        assert!(started.elapsed() < Duration::from_secs(5), "a read blocked");
        assert_eq!(checked.repos.len(), repos.len());
        checked
    }

    /// `Some(trusted)` for a verified repository, else `None`.
    fn states(&self, repos: &[&Path]) -> Vec<Option<bool>> {
        let checked = self.check(repos);
        assert!(checked.recognized);
        checked
            .repos
            .iter()
            .map(|seen| seen.as_ref().map(|seen| seen.trusted))
            .collect()
    }

    fn roots(&self, repos: &[&Path]) -> Vec<Option<String>> {
        let seen = self.check(repos).repos;
        seen.into_iter().map(|s| s.map(|s| s.root)).collect()
    }
}

fn yes() -> Value {
    json!({"hasTrustDialogAccepted":true})
}

#[test]
fn each_flag_has_one_reading() {
    let t = rig();
    let names = [
        "accepted", "refused", "absent", "bare", "text", "null", "number", "list", "scalar",
    ];
    let repos: Vec<_> = names.iter().map(|name| t.repo(name)).collect();
    t.trust(&[
        (&repos[0], yes()),
        (&repos[1], json!({"hasTrustDialogAccepted":false})),
        (&repos[3], json!({"allowedTools":[]})),
        (&repos[4], json!({"hasTrustDialogAccepted":"true"})),
        (&repos[5], json!({"hasTrustDialogAccepted":null})),
        (&repos[6], json!({"hasTrustDialogAccepted":1})),
        (&repos[7], json!([true])),
        (&repos[8], json!(true)),
    ]);
    let paths: Vec<_> = repos.iter().map(PathBuf::as_path).collect();
    let mut expected = vec![Some(true), Some(false), Some(false)];
    expected.extend([None; 6]);
    assert_eq!(t.states(&paths), expected);
}

#[test]
fn an_empty_map_is_recognized_and_trusts_nothing() {
    let t = rig();
    let repo = t.repo("app");
    t.trust(&[]);
    assert_eq!(t.states(&[&repo]), [Some(false)]);
}

#[test]
fn the_last_duplicate_key_wins() {
    let t = rig();
    let repo = t.repo("app");
    let key = json!(text(&repo));
    let (on, off) = (
        r#"{"hasTrustDialogAccepted":true}"#,
        r#"{"hasTrustDialogAccepted":false}"#,
    );
    for (first, last, expected) in [(on, off, false), (off, on, true)] {
        let body = format!(r#"{{"projects":{{{key}:{first},{key}:{last}}}}}"#);
        fs::write(&t.file, body).unwrap();
        assert_eq!(t.states(&[&repo]), [Some(expected)]);
    }
    let flags = r#"{"hasTrustDialogAccepted":true,"hasTrustDialogAccepted":false}"#;
    fs::write(&t.file, format!(r#"{{"projects":{{{key}:{flags}}}}}"#)).unwrap();
    assert_eq!(t.states(&[&repo]), [Some(false)]);
}

#[test]
fn an_unrecognized_source_verifies_nothing() {
    let t = rig();
    let repo = t.repo("app");
    let unresolved = |why: &str| {
        let seen = t.check(&[&repo]);
        assert!(!seen.recognized, "{why}");
        assert_eq!(seen.repos, [None], "{why}");
    };
    unresolved("missing");
    let key = text(&repo);
    for (why, body) in [
        ("empty file", String::new()),
        ("not JSON", "{".into()),
        ("not an object", "[]".into()),
        ("no projects", "{}".into()),
        ("projects is a list", json!({"projects":[]}).to_string()),
        ("projects is null", json!({"projects":null}).to_string()),
        (
            "no boolean flag at all",
            json!({"projects":{key:{"hasTrustDialogAccepted":"true"}}}).to_string(),
        ),
        (
            "entries without flags",
            json!({"projects":{"/x":{}}}).to_string(),
        ),
    ] {
        fs::write(&t.file, body).unwrap();
        unresolved(why);
    }
    fs::write(&t.file, b"{\"projects\":{\"\xff\":{}}}").unwrap();
    unresolved("not UTF-8");
    fs::remove_file(&t.file).unwrap();
    fs::create_dir(&t.file).unwrap();
    unresolved("a folder");
    fs::remove_dir(&t.file).unwrap();
    fifo(&t.file);
    unresolved("a FIFO without a writer");
    fs::remove_file(&t.file).unwrap();
    symlink(t.root.join("gone"), &t.file).unwrap();
    unresolved("a dangling link");
    fs::remove_file(&t.file).unwrap();
    if unsafe { libc::geteuid() } != 0 {
        t.trust(&[(&repo, yes())]);
        fs::set_permissions(&t.file, fs::Permissions::from_mode(0o000)).unwrap();
        unresolved("unreadable");
    }
}

#[test]
fn the_source_limit_is_exact() {
    let t = rig();
    let repo = t.repo("app");
    t.trust(&[(&repo, yes())]);
    let mut body = fs::read(&t.file).unwrap();
    body.resize(MAX_SOURCE as usize, b' ');
    fs::write(&t.file, &body).unwrap();
    assert_eq!(t.states(&[&repo]), [Some(true)]);
    body.push(b' ');
    fs::write(&t.file, &body).unwrap();
    assert!(!t.check(&[&repo]).recognized);
}

#[test]
fn a_change_with_the_same_size_and_time_is_read() {
    let t = rig();
    let repo = t.repo("app");
    let key = text(&repo);
    let body =
        |flag: &str| format!(r#"{{"projects":{{"{key}":{{"hasTrustDialogAccepted":{flag}}}}}}}"#);
    fs::write(&t.file, body(" true")).unwrap();
    let before = fs::metadata(&t.file).unwrap();
    assert_eq!(t.states(&[&repo]), [Some(true)]);
    fs::write(&t.file, body("false")).unwrap();
    let file = fs::File::options().write(true).open(&t.file).unwrap();
    file.set_modified(before.modified().unwrap()).unwrap();
    let after = fs::metadata(&t.file).unwrap();
    assert_eq!(
        (after.len(), after.modified().unwrap()),
        (before.len(), before.modified().unwrap())
    );
    assert_eq!(t.states(&[&repo]), [Some(false)]);
}

#[test]
fn roots_are_the_main_checkout() {
    let t = rig();
    let main = t.repo("main");
    fs::create_dir_all(main.join("src/deep")).unwrap();
    let side = t.worktree(&main, "side");
    fs::create_dir(side.join("lib")).unwrap();
    let alias = t.root.join("alias");
    symlink(&main, &alias).unwrap();
    let bare = t.root.join("solo.git");
    store(&bare);
    let shared = t.root.join("store/shared.git");
    store(&shared);
    let linked = t.root.join("linked");
    fs::create_dir(&linked).unwrap();
    symlink(&shared, linked.join(".git")).unwrap();
    let outer = t.repo("outer");
    store(&outer.join(".git/modules/inner"));
    fs::create_dir(outer.join("inner")).unwrap();
    fs::write(outer.join("inner/.git"), "gitdir: ../.git/modules/inner\n").unwrap();
    t.trust(&[]);
    let expected = [
        (main.clone(), &main),
        (main.join("src/deep"), &main),
        (side.clone(), &main),
        (side.join("lib"), &main),
        (alias, &main),
        (bare.clone(), &bare),
        (linked, &shared),
        (outer.join("inner"), &outer.join(".git/modules/inner")),
    ];
    for (repo, root) in &expected {
        assert_eq!(t.roots(&[repo]), [Some(text(root))], "{}", repo.display());
    }
}

#[test]
fn a_linked_worktree_must_belong_to_the_verified_store_and_checkout() {
    let t = rig();
    let main = t.repo("main");
    let other = t.repo("other");
    let side = t.worktree(&main, "side");
    let admin = main.join(".git/worktrees/side");
    let back = admin.join("gitdir");
    let copied = t.root.join("copied");
    fs::create_dir(&copied).unwrap();
    fs::copy(side.join(".git"), copied.join(".git")).unwrap();
    t.trust(&[(&main, yes()), (&other, yes())]);
    assert_eq!(t.states(&[&side, &copied]), [Some(true), None]);
    fs::write(&back, "../../../../side/.git\n").unwrap();
    assert_eq!(t.states(&[&side]), [Some(true)]);
    fs::write(admin.join("commondir"), text(&other.join(".git"))).unwrap();
    assert_eq!(t.states(&[&side]), [None]);
    fs::write(admin.join("commondir"), "../..\n").unwrap();
    fs::remove_file(&back).unwrap();
    assert_eq!(t.states(&[&side]), [None]);
    fifo(&back);
    assert_eq!(t.states(&[&side]), [None]);
}

#[test]
fn metadata_keeps_the_exact_name_of_the_store() {
    let t = rig();
    let store_path = t.root.join("store");
    let similar = t.root.join("store ");
    store(&store_path);
    store(&similar);
    t.trust(&[(&store_path, yes())]);
    let dir = t.root.join("app");
    fs::create_dir(&dir).unwrap();
    let pointer = dir.join(".git");
    fs::write(&pointer, "gitdir: ../store \n").unwrap();
    assert_eq!(t.states(&[&dir]), [Some(false)]);
    fs::write(&pointer, "gitdir: ../store\r\n").unwrap();
    assert_eq!(t.states(&[&dir]), [Some(true)]);
    fs::write(&pointer, "gitdir:../store\n").unwrap();
    assert_eq!(t.states(&[&dir]), [None]);
}

#[test]
fn a_redirected_link_is_followed_again() {
    let t = rig();
    let (one, two) = (t.repo("one"), t.repo("two"));
    let alias = t.root.join("alias");
    symlink(&one, &alias).unwrap();
    t.trust(&[(&one, yes())]);
    assert_eq!(t.states(&[&alias]), [Some(true)]);
    fs::remove_file(&alias).unwrap();
    symlink(&two, &alias).unwrap();
    assert_eq!(t.states(&[&alias]), [Some(false)]);
    assert_eq!(t.roots(&[&alias]), [Some(text(&two))]);
}

#[test]
fn an_unverified_root_is_never_guessed() {
    let t = rig();
    let good = t.repo("good");
    let folder = |name: &str| {
        let dir = t.root.join(name);
        fs::create_dir(&dir).unwrap();
        dir
    };
    let pointer = |name: &str, body: &[u8]| {
        let dir = folder(name);
        fs::write(dir.join(".git"), body).unwrap();
        dir
    };
    let admin = |name: &str| {
        let side = t.worktree(&good, name);
        let admin = good.join(".git/worktrees").join(name);
        (side, admin.join("commondir"))
    };
    let mut bad = vec![
        ("missing folder", t.root.join("gone")),
        ("outside any repository", folder("plain")),
        ("empty pointer", pointer("p-empty", b"")),
        ("no gitdir", pointer("p-text", b"hello\n")),
        ("blank gitdir", pointer("p-blank", b"gitdir:  \n")),
        (
            "gitdir pointing nowhere",
            pointer(
                "p-gone",
                format!("gitdir: {}\n", t.root.join("no").display()).as_bytes(),
            ),
        ),
        (
            "gitdir is not a Git directory",
            pointer(
                "p-dir",
                format!("gitdir: {}\n", t.root.display()).as_bytes(),
            ),
        ),
        ("gitdir not UTF-8", pointer("p-utf8", b"gitdir: \xff\n")),
    ];
    let mut long = format!("gitdir: {}", good.join(".git").display()).into_bytes();
    long.resize(64 * 1024, b'\n');
    bad.push(("oversized pointer", pointer("p-long", &long)));
    let hollow = folder("hollow");
    fs::create_dir(hollow.join(".git")).unwrap();
    bad.push((".git without a repository", hollow));
    let dangling = folder("dangling");
    symlink(t.root.join("no"), dangling.join(".git")).unwrap();
    bad.push(("dangling .git", dangling));
    let piped = folder("piped");
    fifo(&piped.join(".git"));
    bad.push((".git is a FIFO", piped));
    let file = t.root.join("file");
    fs::write(&file, "").unwrap();
    bad.push(("not a folder", file));
    for (why, body) in [
        ("c-empty", &b"\n"[..]),
        ("c-gone", b"../nowhere\n"),
        ("c-utf8", b"\xff\n"),
        ("c-wrong", b"../../..\n"),
    ] {
        let (side, common) = admin(why);
        fs::write(common, body).unwrap();
        bad.push((why, side));
    }
    let (side, common) = admin("c-long");
    let mut long = b"../..".to_vec();
    long.resize(64 * 1024, b'\n');
    fs::write(common, long).unwrap();
    bad.push(("oversized commondir", side));
    let (side, common) = admin("c-fifo");
    fs::remove_file(&common).unwrap();
    fifo(&common);
    bad.push(("commondir is a FIFO", side));
    let (side, common) = admin("c-dir");
    fs::remove_file(&common).unwrap();
    fs::create_dir(&common).unwrap();
    bad.push(("commondir is a folder", side));
    let odd = t.root.join(OsStr::from_bytes(b"o\xff"));
    match fs::create_dir(&odd) {
        Ok(()) => {
            store(&odd.join(".git"));
            let alias = t.root.join("odd-alias");
            symlink(&odd, &alias).unwrap();
            bad.push(("root not UTF-8", alias));
        }
        // APFS rejects this name before the reader can encounter it.
        Err(error) => assert_eq!(error.raw_os_error(), Some(libc::EILSEQ), "{error}"),
    }
    if unsafe { libc::geteuid() } != 0 {
        let closed = t.repo("closed");
        fs::set_permissions(closed.join(".git"), fs::Permissions::from_mode(0o000)).unwrap();
        bad.push(("unreadable .git", closed));
    }
    t.trust(&[(&good, yes())]);
    for (why, repo) in &bad {
        // A neighbour that reads well neither hides nor repairs the bad one.
        assert_eq!(t.states(&[repo, &good]), [None, Some(true)], "{why}");
    }
    let closed = t.root.join("closed/.git");
    if closed.exists() {
        fs::set_permissions(closed, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let seen = check(&t.file, &["good".into(), String::new()], &|| false).unwrap();
    assert_eq!(seen.repos, [None, None], "a relative folder has no base");
}

#[test]
fn a_broken_checkout_never_inherits_the_trust_around_it() {
    let t = rig();
    let outer = t.repo("outer");
    let inside = |name: &str| {
        let dir = outer.join(name);
        fs::create_dir(&dir).unwrap();
        dir
    };
    let plain = inside("plain");
    let dangling = inside("dangling");
    symlink(outer.join("no"), dangling.join(".git")).unwrap();
    let hollow = inside("hollow");
    fs::create_dir(hollow.join(".git")).unwrap();
    let piped = inside("piped");
    fifo(&piped.join(".git"));
    let lost = inside("lost");
    fs::write(lost.join(".git"), "gitdir: ../no\n").unwrap();
    t.trust(&[(&outer, yes())]);
    assert_eq!(t.states(&[&plain]), [Some(true)], "a plain folder belongs");
    for repo in [&dangling, &hollow, &piped, &lost] {
        assert_eq!(t.states(&[repo]), [None], "{}", repo.display());
    }
}

#[test]
fn cancellation_stops_between_two_repositories() {
    let t = rig();
    let repos: Vec<_> = ["a", "b", "c"].iter().map(|n| text(&t.repo(n))).collect();
    t.trust(&[]);
    for stop_at in 0..=repos.len() {
        let asked = Cell::new(0);
        let seen = check(&t.file, &repos, &|| {
            asked.set(asked.get() + 1);
            asked.get() > stop_at
        });
        assert_eq!(seen, None);
        assert_eq!(asked.get(), stop_at + 1);
    }
}

#[test]
fn reading_writes_nothing() {
    let t = rig();
    let repo = t.repo("app");
    t.trust(&[(&repo, json!({"hasTrustDialogAccepted":false}))]);
    let list = |dir: &Path| {
        let mut names: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        names.sort();
        names
            .into_iter()
            .map(|p| (fs::metadata(&p).unwrap().modified().unwrap(), p))
            .collect::<Vec<_>>()
    };
    let before = (
        fs::read(&t.file).unwrap(),
        list(&t.root),
        list(&repo.join(".git")),
    );
    t.check(&[&repo]);
    assert_eq!(
        before,
        (
            fs::read(&t.file).unwrap(),
            list(&t.root),
            list(&repo.join(".git"))
        )
    );
}
