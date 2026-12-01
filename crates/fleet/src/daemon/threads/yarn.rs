use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

#[derive(Default)]
pub(crate) struct Sharing {
    pub(crate) files: usize,
    pub(crate) bytes: u64,
    pub(crate) recovery: Option<PathBuf>,
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn share(_worktree: &Path, _cache: &Path, _canceled: &AtomicBool) -> Sharing {
    Sharing::default()
}

#[cfg(target_os = "macos")]
pub(crate) use native::share;

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use crate::ids::uuid_v4;
    use crate::peer::native::{fd_path, open_at, unlink_at};
    use serde_json::Value;
    use sha2::{Digest, Sha256};
    use std::collections::HashMap;
    use std::ffi::CString;
    use std::fs::{self, File, FileTimes, Metadata};
    use std::io::{self, Read, Seek};
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    const DEPTH: usize = 12;
    const VISITS: usize = 100_000;
    const MAX_FILE: u64 = 64 * 1024 * 1024;
    const MIN_FILE: u64 = 4096;
    const MANIFEST_BYTES: u64 = 256 * 1024;
    const BUDGET: Duration = Duration::from_secs(15);
    const STAGED: &str = "dependency";

    unsafe extern "C" {
        fn acl_get_fd_np(fd: libc::c_int, kind: libc::c_int) -> *mut libc::c_void;
        fn acl_free(acl: *mut libc::c_void) -> libc::c_int;
    }

    struct Budget<'a> {
        canceled: &'a AtomicBool,
        deadline: Instant,
        visits: usize,
    }

    impl Budget<'_> {
        fn running(&self) -> bool {
            !self.canceled.load(Ordering::Relaxed) && Instant::now() < self.deadline
        }

        fn visit(&mut self) -> bool {
            if self.visits >= VISITS || !self.running() {
                return false;
            }
            self.visits += 1;
            true
        }
    }

    fn directory(path: &Path) -> Option<File> {
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
            .open(path)
            .ok()?;
        (fd_path(&file).ok()?.as_path() == path).then_some(file)
    }

    fn is_dir(path: &Path, device: u64) -> bool {
        fs::symlink_metadata(path).is_ok_and(|info| info.is_dir() && info.dev() == device)
    }

    fn manifest(path: &Path) -> Option<Value> {
        let dir = directory(path)?;
        let file = open_at(&dir, "package.json", libc::O_RDONLY | libc::O_NONBLOCK).ok()?;
        let metadata = file.metadata().ok()?;
        if !metadata.is_file() || metadata.len() > MANIFEST_BYTES {
            return None;
        }
        serde_json::from_reader(file.take(MANIFEST_BYTES + 1)).ok()
    }

    fn package_key(package: &Path) -> Option<(String, String)> {
        let manifest = manifest(package)?;
        Some((
            manifest.get("name")?.as_str()?.to_string(),
            manifest.get("version")?.as_str()?.to_string(),
        ))
    }

    fn packages(modules: &Path, device: u64, budget: &mut Budget<'_>) -> Vec<PathBuf> {
        if !is_dir(modules, device) {
            return Vec::new();
        }
        let Ok(entries) = fs::read_dir(modules) else {
            return Vec::new();
        };
        let mut paths = Vec::new();
        for entry in entries.flatten() {
            if !budget.visit() {
                break;
            }
            let path = entry.path();
            if !is_dir(&path, device) {
                continue;
            }
            let name = entry.file_name();
            if name.as_encoded_bytes().starts_with(b"@") {
                if let Ok(scoped) = fs::read_dir(path) {
                    for member in scoped.flatten() {
                        if !budget.visit() {
                            break;
                        }
                        let member = member.path();
                        if is_dir(&member, device) {
                            paths.push(member);
                        }
                    }
                }
            } else if !name.as_encoded_bytes().starts_with(b".") {
                paths.push(path);
            }
        }
        paths
    }

    fn cache_index(
        cache: &Path,
        device: u64,
        budget: &mut Budget<'_>,
    ) -> HashMap<(String, String), Vec<PathBuf>> {
        let mut index: HashMap<_, Vec<_>> = HashMap::new();
        let Ok(entries) = fs::read_dir(cache) else {
            return index;
        };
        for entry in entries.flatten() {
            if !budget.visit() {
                break;
            }
            if !entry.file_name().as_encoded_bytes().starts_with(b"npm-")
                || !is_dir(&entry.path(), device)
            {
                continue;
            }
            for package in packages(&entry.path().join("node_modules"), device, budget) {
                if !budget.running() {
                    return index;
                }
                if let Some(key) = package_key(&package) {
                    index.entry(key).or_default().push(package);
                }
            }
        }
        index
    }

    fn workspace_roots(
        at: &Path,
        segments: &[&str],
        device: u64,
        budget: &mut Budget<'_>,
        roots: &mut Vec<PathBuf>,
    ) {
        if !budget.visit() || !is_dir(at, device) {
            return;
        }
        let Some((segment, more)) = segments.split_first() else {
            if manifest(at).is_some() {
                roots.push(at.to_path_buf());
            }
            return;
        };
        if *segment == "*" {
            if let Ok(entries) = fs::read_dir(at) {
                for entry in entries.flatten() {
                    if !budget.running() {
                        break;
                    }
                    let name = entry.file_name();
                    if !name.as_encoded_bytes().starts_with(b".") && name != "node_modules" {
                        workspace_roots(&entry.path(), more, device, budget, roots);
                    }
                }
            }
        } else {
            workspace_roots(&at.join(segment), more, device, budget, roots);
        }
    }

    fn installed_roots(root: &Path, device: u64, budget: &mut Budget<'_>) -> Vec<PathBuf> {
        let mut roots = vec![root.to_path_buf()];
        if let Some(manifest) = manifest(root)
            && let Some(workspaces) = manifest.get("workspaces")
            && let Some(patterns) = workspaces
                .as_array()
                .or_else(|| workspaces.get("packages").and_then(Value::as_array))
        {
            for pattern in patterns.iter().take(64).filter_map(Value::as_str) {
                let segments: Vec<_> = pattern.split('/').collect();
                if segments.len() <= DEPTH
                    && segments.iter().all(|segment| {
                        *segment == "*"
                            || (!segment.starts_with('.')
                                && !segment.is_empty()
                                && *segment != "node_modules"
                                && segment
                                    .bytes()
                                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)))
                    })
                {
                    workspace_roots(root, &segments, device, budget, &mut roots);
                }
            }
        }
        roots.sort_unstable();
        roots.dedup();
        roots
    }

    fn flags(file: &File) -> Option<u32> {
        let mut stat = std::mem::MaybeUninit::<libc::stat>::uninit();
        if unsafe { libc::fstat(file.as_raw_fd(), stat.as_mut_ptr()) } != 0 {
            return None;
        }
        Some(unsafe { stat.assume_init() }.st_flags)
    }

    fn plain(file: &File) -> bool {
        let fd = file.as_raw_fd();
        if flags(file) != Some(0)
            || unsafe { libc::flistxattr(fd, std::ptr::null_mut(), 0, 0) } != 0
        {
            return false;
        }
        let acl = unsafe { acl_get_fd_np(fd, 0x100) };
        if acl.is_null() {
            return io::Error::last_os_error().raw_os_error() == Some(libc::ENOENT);
        }
        unsafe { acl_free(acl) };
        false
    }

    fn matching_metadata(a: &Metadata, b: &Metadata) -> bool {
        a.is_file()
            && b.is_file()
            && a.dev() == b.dev()
            && a.len() == b.len()
            && a.mode() == b.mode()
            && a.mode() & 0o7000 == 0
            && a.uid() == b.uid()
            && a.gid() == b.gid()
    }

    fn same_inode(a: &Metadata, b: &Metadata) -> bool {
        a.dev() == b.dev() && a.ino() == b.ino()
    }

    fn unchanged(a: &Metadata, b: &Metadata) -> bool {
        matching_metadata(a, b)
            && same_inode(a, b)
            && b.nlink() == 1
            && a.mtime() == b.mtime()
            && a.mtime_nsec() == b.mtime_nsec()
    }

    fn stamp(
        file: &File,
        other: Option<&File>,
        bytes: u64,
        budget: Option<&Budget<'_>>,
    ) -> Option<[u8; 32]> {
        let mut file = file;
        let mut other = other;
        file.rewind().ok()?;
        if let Some(other) = &mut other {
            other.rewind().ok()?;
        }
        let mut a_buf = [0; 32 * 1024];
        let mut b_buf = [0; 32 * 1024];
        let mut left = bytes;
        let mut hash = Sha256::new();
        while left > 0 {
            if budget.is_some_and(|budget| !budget.running()) {
                return None;
            }
            let n = left.min(a_buf.len() as u64) as usize;
            file.read_exact(&mut a_buf[..n]).ok()?;
            if let Some(other) = &mut other {
                other.read_exact(&mut b_buf[..n]).ok()?;
                if a_buf[..n] != b_buf[..n] {
                    return None;
                }
            }
            hash.update(&a_buf[..n]);
            left -= n as u64;
        }
        Some(hash.finalize().into())
    }

    fn same_stamp(a: &Metadata, b: &Metadata) -> bool {
        unchanged(a, b) && a.ctime() == b.ctime() && a.ctime_nsec() == b.ctime_nsec()
    }

    struct Staging {
        path: PathBuf,
        dir: File,
    }

    impl Staging {
        fn new(root: &Path) -> Option<Self> {
            let path = root.parent()?.join(format!(".fleet-yarn-{}", uuid_v4()));
            fs::DirBuilder::new().mode(0o700).create(&path).ok()?;
            let Some(dir) = directory(&path) else {
                let _ = fs::remove_dir(&path);
                return None;
            };
            Some(Self { path, dir })
        }

        fn swap(&self, installed: &File, name: &CString) -> bool {
            unsafe {
                libc::renameatx_np(
                    self.dir.as_raw_fd(),
                    c"dependency".as_ptr(),
                    installed.as_raw_fd(),
                    name.as_ptr(),
                    libc::RENAME_SWAP,
                ) == 0
            }
        }
    }

    impl Drop for Staging {
        fn drop(&mut self) {
            let _ = fs::remove_dir(&self.path);
        }
    }

    fn restore_if_unchanged(
        stage: &Staging,
        install: &File,
        name: &str,
        clone: &Metadata,
        expected: [u8; 32],
    ) -> Option<()> {
        let installed = open_at(install, name, libc::O_RDONLY | libc::O_NONBLOCK).ok()?;
        let observed = installed.metadata().ok()?;
        if !unchanged(clone, &observed)
            || !plain(&installed)
            || stamp(&installed, None, clone.len(), None) != Some(expected)
            || !installed
                .metadata()
                .is_ok_and(|latest| same_stamp(&observed, &latest))
        {
            return None;
        }
        let current = open_at(install, name, libc::O_RDONLY | libc::O_NONBLOCK).ok()?;
        if !current
            .metadata()
            .is_ok_and(|metadata| same_stamp(&observed, &metadata))
        {
            return None;
        }
        stage.swap(install, &CString::new(name).ok()?).then_some(())
    }

    enum Candidate {
        Shared(u64),
        Skip,
        Recover,
    }

    fn candidate(
        cache: &File,
        install: &File,
        name: &str,
        stage: &Staging,
        budget: &Budget<'_>,
    ) -> Option<Candidate> {
        let open = |folder, name| open_at(folder, name, libc::O_RDONLY | libc::O_NONBLOCK);
        let target = open(install, name).ok()?;
        let source = open(cache, name).ok()?;
        let original = target.metadata().ok()?;
        if !(MIN_FILE..=MAX_FILE).contains(&original.len())
            || original.nlink() != 1
            || !matching_metadata(&original, &source.metadata().ok()?)
            || !plain(&source)
            || !plain(&target)
            || !budget.running()
        {
            return Some(Candidate::Skip);
        }
        if unsafe {
            libc::fclonefileat(
                source.as_raw_fd(),
                stage.dir.as_raw_fd(),
                c"dependency".as_ptr(),
                0,
            )
        } != 0
        {
            return Some(Candidate::Skip);
        }
        let result = (|| {
            let copy = open(&stage.dir, STAGED).ok()?;
            let cloned = copy.metadata().ok()?;
            if !matching_metadata(&original, &cloned) || !plain(&copy) {
                return None;
            }
            let expected = stamp(&copy, Some(&target), original.len(), Some(budget))?;
            copy.set_times(
                FileTimes::new()
                    .set_accessed(original.accessed().ok()?)
                    .set_modified(original.modified().ok()?),
            )
            .ok()?;
            let clone = copy.metadata().ok()?;
            let current = open(install, name).ok()?.metadata().ok()?;
            if !same_stamp(&original, &current) || !budget.running() {
                return None;
            }
            let c_name = CString::new(name).ok()?;
            if !stage.swap(install, &c_name) {
                return None;
            }
            let verified = open(&stage.dir, STAGED).ok().is_some_and(|displaced| {
                let Ok(observed) = displaced.metadata() else {
                    return false;
                };
                if !unchanged(&original, &observed)
                    || !plain(&displaced)
                    || stamp(&displaced, Some(&copy), original.len(), None) != Some(expected)
                {
                    return false;
                }
                displaced
                    .metadata()
                    .is_ok_and(|metadata| same_stamp(&observed, &metadata))
            });
            if verified {
                return Some(Candidate::Shared(original.len()));
            }
            let _ = restore_if_unchanged(stage, install, name, &clone, expected);
            Some(Candidate::Recover)
        })();
        if !matches!(result, Some(Candidate::Recover))
            && unlink_at(&stage.dir, STAGED)
                .is_err_and(|error| error.kind() != io::ErrorKind::NotFound)
        {
            return Some(Candidate::Recover);
        }
        result
    }

    struct Walk<'a> {
        stage: Staging,
        cache: HashMap<(String, String), Vec<PathBuf>>,
        device: u64,
        budget: Budget<'a>,
        shared: Sharing,
    }

    impl Walk<'_> {
        fn modules(&mut self, path: &Path, depth: usize) {
            if depth > DEPTH || self.shared.recovery.is_some() {
                return;
            }
            for package in packages(path, self.device, &mut self.budget) {
                if !self.budget.running() || self.shared.recovery.is_some() {
                    return;
                }
                let Some(key) = package_key(&package) else {
                    continue;
                };
                let sources = self.cache.get(&key).cloned().unwrap_or_default();
                self.files(&package, &sources, depth + 1);
            }
        }

        fn files(&mut self, installed: &Path, candidates: &[PathBuf], depth: usize) {
            if depth > DEPTH || !self.budget.running() {
                return;
            }
            let Some(into) = directory(installed) else {
                return;
            };
            let Ok(entries) = fs::read_dir(installed) else {
                return;
            };
            let mut folders = Vec::new();
            for path in candidates {
                if !self.budget.running() {
                    return;
                }
                folders.extend(directory(path));
            }
            for entry in entries.flatten() {
                if !self.budget.visit() || self.shared.recovery.is_some() {
                    return;
                }
                let name = entry.file_name();
                let Some(name) = name.to_str() else { continue };
                let lower = name.to_ascii_lowercase();
                if lower == ".env" || lower.starts_with(".env.") || lower.starts_with(".yarn-") {
                    continue;
                }
                let path = entry.path();
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if kind.is_dir() && is_dir(&path, self.device) {
                    if name == "node_modules" {
                        self.modules(&path, depth + 1);
                    } else {
                        let candidates = candidates
                            .iter()
                            .take_while(|_| self.budget.running())
                            .map(|parent| parent.join(name))
                            .filter(|path| is_dir(path, self.device))
                            .collect::<Vec<_>>();
                        self.files(&path, &candidates, depth + 1);
                    }
                } else if kind.is_file() {
                    for source in &folders {
                        if !self.budget.running() {
                            return;
                        }
                        match candidate(source, &into, name, &self.stage, &self.budget) {
                            Some(Candidate::Shared(bytes)) => {
                                self.shared.files += 1;
                                self.shared.bytes += bytes;
                                break;
                            }
                            Some(Candidate::Recover) => {
                                self.shared.recovery = Some(self.stage.path.clone());
                                return;
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    pub(crate) fn share(worktree: &Path, cache: &Path, canceled: &AtomicBool) -> Sharing {
        let result = (|| {
            let device = fs::symlink_metadata(worktree).ok()?.dev();
            if !is_dir(worktree, device) || !is_dir(cache, device) || cache.file_name()? != "v6" {
                return None;
            }
            let worktree = fs::canonicalize(worktree).ok()?;
            let cache = fs::canonicalize(cache).ok()?;
            if cache.starts_with(&worktree)
                || worktree.starts_with(&cache)
                || super::super::worktree::contains_mount(&worktree)
                || super::super::worktree::contains_mount(&cache)
            {
                return None;
            }
            let mut budget = Budget {
                canceled,
                deadline: Instant::now() + BUDGET,
                visits: 0,
            };
            let cache = cache_index(&cache, device, &mut budget);
            if cache.is_empty() || !budget.running() {
                return None;
            }
            let roots = installed_roots(&worktree, device, &mut budget);
            let stage = Staging::new(&worktree)?;
            let mut walk = Walk {
                stage,
                cache,
                device,
                budget,
                shared: Sharing::default(),
            };
            for root in roots {
                walk.modules(&root.join("node_modules"), 0);
            }
            Some(walk.shared)
        })();
        result.unwrap_or_default()
    }

    #[cfg(test)]
    #[test]
    fn rollback_keeps_both_versions_when_the_published_clone_changed() {
        let top = tempfile::tempdir().unwrap();
        if !super::tests::supports_clone(top.path()) {
            return;
        }
        let parent = fs::canonicalize(top.path()).unwrap();
        let root = parent.join("worktree");
        fs::create_dir(&root).unwrap();
        let cwd = directory(&root).unwrap();
        let canceled = AtomicBool::new(false);
        let budget = Budget {
            canceled: &canceled,
            deadline: Instant::now() + BUDGET,
            visits: 0,
        };
        for edited in [false, true] {
            canceled.store(false, Ordering::Relaxed);
            let path = root.join("installed");
            let stage = Staging::new(&root).unwrap();
            let prepared = stage.path.join(STAGED);
            fs::write(&path, b"original").unwrap();
            fs::write(&prepared, b"prepared").unwrap();
            let source = File::open(&prepared).unwrap();
            let meta = source.metadata().unwrap();
            let expected = stamp(&source, None, meta.len(), Some(&budget)).unwrap();
            assert!(stage.swap(&cwd, &CString::new("installed").unwrap()));
            canceled.store(true, Ordering::Relaxed);
            assert!(!budget.running());
            if edited {
                let mtime = source.metadata().unwrap().modified().unwrap();
                fs::write(&path, b"modified").unwrap();
                source
                    .set_times(FileTimes::new().set_modified(mtime))
                    .unwrap();
            }
            assert_eq!(
                restore_if_unchanged(&stage, &cwd, "installed", &meta, expected).is_some(),
                !edited
            );
            assert_eq!(
                fs::read(&path).unwrap(),
                if edited { b"modified" } else { b"original" }
            );
            assert_eq!(
                fs::read(&prepared).unwrap(),
                if edited { b"original" } else { b"prepared" }
            );
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::fs;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::{MetadataExt, symlink};

    pub(super) fn supports_clone(root: &Path) -> bool {
        use std::ffi::CString;

        let probe = tempfile::tempdir_in(root).unwrap();
        let from = probe.path().join("from");
        let into = probe.path().join("into");
        fs::write(&from, b"probe").unwrap();
        let from = CString::new(from.as_os_str().as_encoded_bytes()).unwrap();
        let into = CString::new(into.as_os_str().as_encoded_bytes()).unwrap();
        if unsafe { libc::clonefile(from.as_ptr(), into.as_ptr(), 0) } == 0 {
            return true;
        }
        let error = std::io::Error::last_os_error();
        assert!(
            matches!(error.raw_os_error(), Some(libc::ENOTSUP | libc::EXDEV)),
            "{error}"
        );
        false
    }

    fn package(dir: &Path) {
        fs::create_dir_all(dir).unwrap();
        fs::write(
            dir.join("package.json"),
            r#"{"name":"@test/fixture","version":"1.0.0"}"#,
        )
        .unwrap();
    }

    #[test]
    fn shares_identical_ordinary_files_and_keeps_checkout_artifacts_separate() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        if !supports_clone(root) {
            return;
        }
        let cache = root.join("v6");
        let source = cache.join("npm-test-fixture-1.0.0-integrity/node_modules/@test/fixture");
        package(&source);
        let stock = vec![4u8; 8192];
        for name in [
            "stock.js",
            "generated.js",
            "linked.js",
            "hard.js",
            ".env",
            "attribute.js",
        ] {
            fs::write(source.join(name), &stock).unwrap();
        }
        for name in ["a", "b"] {
            let worktree = root.join(name);
            let local = worktree.join("packages/web/node_modules/@test/fixture");
            package(&local);
            fs::write(
                worktree.join("package.json"),
                r#"{"workspaces":["packages/*"]}"#,
            )
            .unwrap();
            fs::write(
                worktree.join("packages/web/package.json"),
                r#"{"name":"web"}"#,
            )
            .unwrap();
            fs::write(local.join("stock.js"), &stock).unwrap();
            fs::write(local.join(".env"), &stock).unwrap();
            let attribute = local.join("attribute.js");
            fs::write(&attribute, &stock).unwrap();
            let file = fs::File::open(&attribute).unwrap();
            assert_eq!(
                unsafe {
                    libc::fsetxattr(
                        file.as_raw_fd(),
                        c"org.example.fixture".as_ptr(),
                        c"value".as_ptr().cast(),
                        5,
                        0,
                        0,
                    )
                },
                0
            );
            fs::write(local.join("generated.js"), vec![8; 8192]).unwrap();
            fs::write(local.join("hard.js"), &stock).unwrap();
            fs::hard_link(local.join("hard.js"), local.join("hard-backup.js")).unwrap();
            symlink(source.join("linked.js"), local.join("linked.js")).unwrap();
            let inode = |name| fs::metadata(local.join(name)).unwrap().ino();
            let unchanged = (
                inode(".env"),
                inode("generated.js"),
                inode("hard.js"),
                inode("attribute.js"),
            );
            let prior = inode("stock.js");
            let result = share(&worktree, &cache, &AtomicBool::new(false));
            assert_eq!(result.files, 1);
            assert_eq!(result.bytes, stock.len() as u64);
            assert!(result.recovery.is_none());
            assert_ne!(inode("stock.js"), prior);
            assert_eq!(
                unchanged,
                (
                    inode(".env"),
                    inode("generated.js"),
                    inode("hard.js"),
                    inode("attribute.js")
                )
            );
            assert!(
                fs::symlink_metadata(local.join("linked.js"))
                    .unwrap()
                    .is_symlink()
            );
            assert_eq!(fs::read(local.join("generated.js")).unwrap(), vec![8; 8192]);
        }
        let target = |name: &str| {
            root.join(name)
                .join("packages/web/node_modules/@test/fixture/stock.js")
        };
        fs::write(target("a"), b"edited in A").unwrap();
        assert_eq!(fs::read(target("b")).unwrap(), stock);
        assert_eq!(fs::read(source.join("stock.js")).unwrap(), stock);
        assert_ne!(
            fs::metadata(target("b")).unwrap().ino(),
            fs::metadata(source.join("stock.js")).unwrap().ino()
        );
    }

    #[test]
    fn canceled_or_unsupported_sharing_leaves_install_in_place() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let cache = root.join("v6");
        let source = cache.join("npm-fixture-1.0.0-integrity/node_modules/fixture");
        package(&source);
        fs::write(source.join("file.js"), vec![3; 8192]).unwrap();
        let local = root.join("worktree/node_modules/fixture");
        package(&local);
        let dependency = local.join("file.js");
        fs::write(&dependency, vec![3; 8192]).unwrap();
        let before = fs::metadata(&dependency).unwrap().ino();
        for (directory, canceled) in [(&cache, true), (&root.join("unsupported"), false)] {
            let result = share(
                &root.join("worktree"),
                directory,
                &AtomicBool::new(canceled),
            );
            assert_eq!(result.files, 0);
            assert!(result.recovery.is_none());
        }
        assert_eq!(fs::metadata(&dependency).unwrap().ino(), before);
    }
}
