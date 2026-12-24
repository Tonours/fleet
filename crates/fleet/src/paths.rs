//! Default paths: the config, data and threads directories and the socket.

use std::path::PathBuf;

pub const LABEL: &str = "com.tonours.fleet";

fn home() -> PathBuf {
    // Node throws without a home; an empty path keeps the failure visible
    // (relative paths that do not exist) instead of panicking.
    std::env::home_dir().unwrap_or_default()
}

pub fn default_config_dir() -> PathBuf {
    home().join(".config").join("fleet")
}

pub fn default_data_dir() -> PathBuf {
    if cfg!(target_os = "macos") {
        home()
            .join("Library")
            .join("Application Support")
            .join("fleet")
    } else {
        shared_dir()
    }
}

fn shared_dir() -> PathBuf {
    home().join(".local").join("share").join("fleet")
}

/// Where the worktrees of threads go when their project's folder has whitespace:
/// `<FLEET_DATA_DIR>/worktrees` when that variable moves the data, else the shared
/// root. The service always sets it, so the default value counts as unset.
pub fn default_threads_root() -> PathBuf {
    threads_root_of(std::env::var("FLEET_DATA_DIR").ok().as_deref())
}

/// `path` as this process reads it. git runs from a repository, and would read a
/// relative one from there.
pub(crate) fn absolute(path: PathBuf) -> PathBuf {
    std::path::absolute(&path).unwrap_or(path)
}

fn threads_root_of(data_dir: Option<&str>) -> PathBuf {
    // A root with whitespace defeats the purpose: the first candidate without any wins.
    data_dir
        .filter(|dir| !dir.is_empty())
        .map(|dir| absolute(PathBuf::from(dir)))
        .filter(|dir| *dir != default_data_dir())
        .map(|dir| dir.join("worktrees"))
        .filter(|root| !root.to_string_lossy().contains(char::is_whitespace))
        .unwrap_or_else(|| shared_dir().join("threads"))
}

/// `env` looks a variable up; an empty value counts as unset (JS `||`).
pub fn socket_path(env: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    let set = |key: &str| env(key).filter(|value| !value.is_empty());
    if let Some(socket) = set("FLEET_SOCKET") {
        return PathBuf::from(socket);
    }
    set("FLEET_DATA_DIR")
        .map_or_else(default_data_dir, PathBuf::from)
        .join("fleet.sock")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threads_root_follows_the_data_dir_when_set() {
        assert_eq!(
            threads_root_of(Some("/tmp/fleet-data")),
            PathBuf::from("/tmp/fleet-data/worktrees")
        );
        assert_eq!(threads_root_of(Some("")), threads_root_of(None));
        assert_eq!(threads_root_of(Some("/tmp/my data")), threads_root_of(None));
        let state = std::env::current_dir().unwrap().join("state");
        assert!(threads_root_of(Some("state")).is_absolute());
        assert_eq!(
            threads_root_of(Some("state")),
            threads_root_of(state.to_str())
        );
        let default = default_data_dir();
        assert_eq!(threads_root_of(default.to_str()), threads_root_of(None));
        assert!(threads_root_of(None).ends_with(".local/share/fleet/threads"));
    }
}
