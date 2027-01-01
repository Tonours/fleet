#[cfg(any(target_os = "macos", target_os = "linux"))]
use crate::harness::run::AHEAD_SANDBOX;
use std::ffi::CString;
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

pub struct Sandbox {
    pub work: PathBuf,
    pub runtime: PathBuf,
    pub archive: Option<PathBuf>,
    pub read_paths: Vec<PathBuf>,
    pub protected_roots: Vec<PathBuf>,
    pub sensitive: Vec<PathBuf>,
}

/// A command held to a sandbox, and what its start needed on the host: drop it
/// once the command is over.
pub(super) struct Launch {
    pub binary: &'static str,
    pub args: Vec<String>,
    pub fence: Option<fn(&mut std::process::Command)>,
    /// The empty `.git` that covers the place of an absent one.
    covered_git: Option<PathBuf>,
}

impl Drop for Launch {
    fn drop(&mut self) {
        if let Some(path) = &self.covered_git {
            let _ = std::fs::remove_dir(path);
        }
    }
}

#[cfg(target_os = "macos")]
fn quoted(path: &Path) -> Result<String, String> {
    let path = path.to_str().ok_or("sandbox path is not UTF-8")?;
    if path.chars().any(char::is_control) {
        return Err("sandbox path contains a control character".into());
    }
    serde_json::to_string(path).map_err(|error| error.to_string())
}

impl Sandbox {
    #[cfg(target_os = "macos")]
    pub(super) fn launch(&self, command: &[String]) -> Result<Launch, String> {
        let mut args = vec!["-p".into(), self.profile()?];
        args.extend(command.iter().cloned());
        Ok(Launch {
            binary: AHEAD_SANDBOX,
            args,
            fence: None,
            covered_git: None,
        })
    }

    #[cfg(target_os = "linux")]
    pub(super) fn launch(&self, command: &[String]) -> Result<Launch, String> {
        let git = self.work.join(".git");
        let covered_git = match std::fs::create_dir(&git) {
            Ok(()) => Some(git),
            Err(_) if git.is_dir() && !git.is_symlink() => None,
            Err(error) => return Err(format!("cannot cover {}: {error}", git.display())),
        };
        let mut launch = Launch {
            binary: AHEAD_SANDBOX,
            args: Vec::new(),
            fence: Some(crate::platform::fence::fence),
            covered_git,
        };
        launch.args = super::ahead_bwrap::arguments(self, &std::env::temp_dir(), command)?;
        Ok(launch)
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    pub(super) fn launch(&self, _command: &[String]) -> Result<Launch, String> {
        Err(crate::harness::run::AHEAD_SANDBOX_REQUIRED.into())
    }

    #[cfg(target_os = "macos")]
    fn profile(&self) -> Result<String, String> {
        for secret in &self.sensitive {
            if self.work.starts_with(secret) || self.runtime.starts_with(secret) {
                return Err(format!(
                    "execution directory overlaps protected path {}",
                    secret.display()
                ));
            }
        }
        let os = [
            "/usr/bin",
            "/usr/lib",
            "/usr/share",
            "/bin",
            "/System/Library",
            "/Library/Developer",
            "/Library/Apple",
        ];
        let mut rules = vec!["(version 1)".to_string(),"(deny default)".into(),
            "(allow process-exec process-fork)".into(),"(allow sysctl-read)".into(),
            "(allow file-read-metadata (subpath \"/private/var/select\"))".into(),
            "(allow file-read-data file-read-metadata (literal \"/\") (literal \"/dev/null\") (literal \"/dev/urandom\") (literal \"/dev/random\"))".into(),
            "(allow file-write* (literal \"/dev/null\"))".into()];
        for path in os
            .iter()
            .map(PathBuf::from)
            .chain(self.read_paths.iter().cloned())
        {
            rules.push(format!(
                "(allow file-read-data file-read-metadata file-map-executable (subpath {}))",
                quoted(&path)?
            ));
        }
        for path in self.protected_roots.iter().chain(
            [
                Path::new("/tmp"),
                Path::new("/private/tmp"),
                Path::new("/private/var/folders"),
            ]
            .iter()
            .copied()
            .map(PathBuf::from)
            .collect::<Vec<_>>()
            .iter(),
        ) {
            rules.push(format!(
                "(deny file-read-data file-read-metadata file-map-executable (subpath {}))",
                quoted(path)?
            ));
        }
        // getcwd needs ancestor metadata; directory contents stay private.
        for path in [&self.work, &self.runtime] {
            for parent in path.ancestors().skip(1) {
                rules.push(format!(
                    "(allow file-read-metadata (literal {}))",
                    quoted(parent)?
                ));
            }
        }
        for path in [&self.work, &self.runtime] {
            rules.push(format!("(allow file-read-data file-read-metadata file-write* file-map-executable (subpath {}))",quoted(path)?));
        }
        if let Some(archive) = &self.archive {
            rules.push(format!(
                "(allow file-read-data file-read-metadata (literal {}))",
                quoted(archive)?
            ));
        }
        rules.push(format!(
            "(deny file-write* (subpath {}))",
            quoted(&self.work.join(".git"))?
        ));
        for path in &self.sensitive {
            rules.push(format!("(deny file-read-data file-read-metadata file-write* file-map-executable (subpath {}))",quoted(path)?));
        }
        Ok(rules.join("\n"))
    }

    pub fn env(&self) -> Vec<(String, String)> {
        vec![
            ("PATH".into(), "/usr/bin:/bin".into()),
            (
                "HOME".into(),
                self.runtime.join("home").to_string_lossy().into_owned(),
            ),
            (
                "TMPDIR".into(),
                self.runtime.join("tmp").to_string_lossy().into_owned(),
            ),
            ("LANG".into(), "C.UTF-8".into()),
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
            ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
            ("GIT_TERMINAL_PROMPT".into(), "0".into()),
        ]
    }
}

/// Reads a tracked export entry without following any component or opening a special file.
pub fn entry_bytes(root: &Path, path: &str, mode: &str, expected: u64) -> Result<Vec<u8>, String> {
    if expected > 64 * 1024 * 1024 {
        return Err("tracked file exceeds the 64 MiB verification limit".into());
    }
    let mut parent = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(root)
        .map_err(|error| error.to_string())?;
    let parts: Vec<_> = path.split('/').collect();
    if parts
        .iter()
        .any(|part| part.is_empty() || *part == "." || *part == "..")
    {
        return Err("invalid tracked path".into());
    }
    for part in &parts[..parts.len() - 1] {
        let part = CString::new(*part).map_err(|error| error.to_string())?;
        let fd = unsafe {
            libc::openat(
                parent.as_raw_fd(),
                part.as_ptr(),
                libc::O_RDONLY
                    | libc::O_DIRECTORY
                    | libc::O_NOFOLLOW
                    | libc::O_NONBLOCK
                    | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err("tracked parent changed or is a symlink".into());
        }
        parent = unsafe { File::from_raw_fd(fd) };
    }
    let leaf = CString::new(*parts.last().ok_or("empty tracked path")?)
        .map_err(|error| error.to_string())?;
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe {
        libc::fstatat(
            parent.as_raw_fd(),
            leaf.as_ptr(),
            &mut stat,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } != 0
    {
        return Err("tracked file is missing".into());
    }
    if stat.st_size < 0 || stat.st_size as u64 != expected {
        return Err("tracked file size changed".into());
    }
    let kind = stat.st_mode & libc::S_IFMT;
    if mode == "120000" {
        if kind != libc::S_IFLNK {
            return Err("tracked symlink type changed".into());
        }
        let mut bytes = vec![0u8; expected as usize + 1];
        let count = unsafe {
            libc::readlinkat(
                parent.as_raw_fd(),
                leaf.as_ptr(),
                bytes.as_mut_ptr().cast(),
                bytes.len(),
            )
        };
        if count < 0 || count as u64 != expected {
            return Err("tracked symlink changed".into());
        }
        bytes.truncate(count as usize);
        return Ok(bytes);
    }
    if !["100644", "100755"].contains(&mode) || kind != libc::S_IFREG {
        return Err("tracked file type changed".into());
    }
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            leaf.as_ptr(),
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err("tracked file cannot be opened safely".into());
    }
    let file = unsafe { File::from_raw_fd(fd) };
    let metadata = file.metadata().map_err(|error| error.to_string())?;
    use std::os::unix::fs::PermissionsExt;
    if !metadata.is_file()
        || metadata.len() != expected
        || (metadata.permissions().mode() & 0o111 != 0) != (mode == "100755")
    {
        return Err("tracked file type, size or executable bit changed".into());
    }
    let mut bytes = Vec::with_capacity(expected as usize);
    file.take(expected + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 != expected {
        return Err("tracked file changed during verification".into());
    }
    Ok(bytes)
}

pub(crate) const CREDENTIAL_NAMES: &[&str] = &[
    ".ssh",
    ".aws",
    ".azure",
    ".gnupg",
    ".config/gh",
    ".config/gcloud",
    ".cargo/credentials",
    ".cargo/credentials.toml",
    ".cargo/config",
    ".cargo/config.toml",
    ".netrc",
    ".git-credentials",
    ".gitconfig",
    ".config/git",
    ".docker",
    ".kube",
    ".config/op",
    "Library/Logs/fleet",
    ".npmrc",
    ".pypirc",
    "Library/Keychains",
    ".local/share/keyrings",
    ".claude",
    ".claude.json",
    ".codex",
    ".pi",
];

pub fn credential_paths(homes: &[PathBuf]) -> Vec<PathBuf> {
    let state: &[&str] = if cfg!(target_os = "linux") {
        &[".local/state/fleet"]
    } else {
        &[]
    };
    homes
        .iter()
        .flat_map(|home| {
            CREDENTIAL_NAMES
                .iter()
                .chain(state)
                .map(move |name| home.join(name))
        })
        .collect()
}
