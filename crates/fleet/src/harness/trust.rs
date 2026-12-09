//! Which repositories Claude Code has not trusted, read from its
//! `~/.claude.json`.
//!
//! Intentional difference from the TS: synchronous `std::fs` (see
//! `harness::transcripts`).

use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

const MAX_BYTES: u64 = 16 * 1024 * 1024;

/// The per-project flag in `~/.claude.json` this reader depends on. Claude
/// Code does not document it; `tests/trust.rs` pins its shape.
pub const TRUST_FIELD: &str = "hasTrustDialogAccepted";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Dir,
    File,
}

fn kind(path: &Path) -> Option<Kind> {
    let info = fs::metadata(path).ok()?;
    if info.is_dir() {
        Some(Kind::Dir)
    } else if info.is_file() {
        Some(Kind::File)
    } else {
        None
    }
}

fn real(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The text of a file, trimmed; `None` when unreadable.
fn first_line(path: &Path) -> Option<String> {
    fs::read(path)
        .ok()
        .map(|bytes| crate::config::schema::js_trim(&String::from_utf8_lossy(&bytes)).to_string())
}

/// `path.resolve(base, relative)`: lexical, no filesystem access.
fn resolve(base: &Path, relative: &Path) -> PathBuf {
    let joined = if relative.is_absolute() {
        relative.to_path_buf()
    } else {
        let base = std::path::absolute(base).unwrap_or_else(|_| base.to_path_buf());
        base.join(relative)
    };
    let mut resolved = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::ParentDir => {
                resolved.pop();
            }
            Component::CurDir => {}
            other => resolved.push(other),
        }
    }
    resolved
}

fn is_bare(dir: &Path) -> bool {
    kind(&dir.join("HEAD")) == Some(Kind::File)
        && kind(&dir.join("objects")) == Some(Kind::Dir)
        && kind(&dir.join("refs")) == Some(Kind::Dir)
}

fn shared(git: &Path) -> PathBuf {
    let base = real(git);
    let common = first_line(&base.join("commondir")).filter(|common| !common.is_empty());
    let dir = match common {
        Some(common) => real(&resolve(&base, Path::new(&common))),
        None => base,
    };
    if dir.file_name().is_some_and(|name| name == ".git") {
        dir.parent().map_or(dir.clone(), Path::to_path_buf)
    } else {
        dir
    }
}

fn claude_root(repo: &str) -> String {
    let Ok(start) = fs::canonicalize(resolve(Path::new("."), Path::new(repo))) else {
        return repo.to_string();
    };
    let text = |path: PathBuf| path.to_string_lossy().into_owned();
    let mut dir = start.clone();
    loop {
        let dot_git = dir.join(".git");
        match kind(&dot_git) {
            Some(Kind::Dir) => return text(shared(&dot_git)),
            Some(Kind::File) => {
                let Some(link) = first_line(&dot_git).filter(|link| link.starts_with("gitdir:"))
                else {
                    return text(dir);
                };
                let git = resolve(&dir, Path::new(crate::config::schema::js_trim(&link[7..])));
                return if kind(&git) == Some(Kind::Dir) {
                    text(shared(&git))
                } else {
                    text(dir)
                };
            }
            None => {}
        }
        if is_bare(&dir) {
            return text(shared(&dir));
        }
        match dir.parent() {
            Some(parent) => dir = parent.to_path_buf(),
            None => return text(start),
        }
    }
}

/// What is missing from a parsed Claude config for the trust flag to be
/// readable: `None` when `projects` is an object and, if it lists projects,
/// at least one carries [`TRUST_FIELD`] as a boolean.
pub fn shape_problem(config: &Value) -> Option<String> {
    let Some(projects) = config.get("projects") else {
        return Some("has no `projects` field".to_string());
    };
    let Some(projects) = projects.as_object() else {
        return Some("has a `projects` field that is not an object".to_string());
    };
    let flagged = projects
        .values()
        .any(|project| project.get(TRUST_FIELD).is_some_and(Value::is_boolean));
    if !projects.is_empty() && !flagged {
        return Some(format!(
            "lists projects but none has a boolean `{TRUST_FIELD}` field"
        ));
    }
    None
}

struct Read {
    version: String,
    trusted: HashSet<String>,
}

/// Lists the repositories not trusted by Claude Code; keeps the parsed
/// file until its mtime or size changes.
pub struct TrustReader {
    file: PathBuf,
    read: RefCell<Option<Read>>,
}

pub fn create_trust_reader(file: impl Into<PathBuf>) -> TrustReader {
    TrustReader {
        file: file.into(),
        read: RefCell::new(None),
    }
}

impl TrustReader {
    fn trusted(&self) -> Option<HashSet<String>> {
        let info = fs::metadata(&self.file).ok()?;
        if !info.is_file() || info.len() > MAX_BYTES {
            return None;
        }
        let mtime_ms = info.modified().ok().map_or(0.0, |time| {
            time.duration_since(UNIX_EPOCH).map_or(0.0, |elapsed| {
                elapsed.as_secs() as f64 * 1000.0 + f64::from(elapsed.subsec_nanos()) / 1e6
            })
        });
        let version = format!("{mtime_ms}:{}", info.len());
        if let Some(read) = &*self.read.borrow()
            && read.version == version
        {
            return Some(read.trusted.clone());
        }
        let config: Value = serde_json::from_slice(&fs::read(&self.file).ok()?).ok()?;
        let problem = shape_problem(&config);
        if let Some(problem) = &problem {
            eprintln!(
                "fleet: trust: {} {problem}; reading every repository as untrusted",
                self.file.display()
            );
        }
        let trusted: HashSet<String> = config
            .get("projects")
            .and_then(Value::as_object)
            .map(|projects| {
                projects
                    .iter()
                    .filter(|(_, project)| project.get(TRUST_FIELD) == Some(&Value::Bool(true)))
                    .map(|(path, _)| path.clone())
                    .collect()
            })
            .unwrap_or_default();
        *self.read.borrow_mut() = Some(Read {
            version,
            trusted: trusted.clone(),
        });
        Some(trusted)
    }

    /// The `repos` Claude Code has not trusted; `None` when its config is
    /// missing, unreadable or not JSON (trust is unknown). A config whose
    /// trust flag cannot be found reads every repository as untrusted.
    pub fn trust(&self, repos: &[String]) -> Option<Vec<String>> {
        let known = self.trusted()?;
        Some(
            repos
                .iter()
                .filter(|repo| !known.contains(&claude_root(repo)))
                .cloned()
                .collect(),
        )
    }

    /// The `repos` Claude Code has not trusted; none when its config cannot
    /// be read.
    pub fn untrusted(&self, repos: &[String]) -> Vec<String> {
        self.trust(repos).unwrap_or_default()
    }
}
