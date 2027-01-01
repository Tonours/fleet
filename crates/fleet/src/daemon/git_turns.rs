//! The order of the git commands that fail beside each other in one
//! repository. All its checkouts share one registry, whoever runs git.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use tokio::sync::OwnedMutexGuard;

type Shared<K, V> = LazyLock<Mutex<HashMap<K, Arc<V>>>>;

static WORKTREES: Shared<PathBuf, tokio::sync::Mutex<()>> = LazyLock::new(Mutex::default);
static FETCHES: Shared<(PathBuf, String), Fetches> = LazyLock::new(Mutex::default);

/// The fetches of one branch, numbered from 1 as they begin.
#[derive(Default)]
struct Fetches {
    begun: AtomicU64,
    last: tokio::sync::Mutex<Option<(u64, Result<String, String>)>>,
}

fn locked<T>(all: &Mutex<T>) -> MutexGuard<'_, T> {
    all.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The git folder that all the checkouts of a repository share, whatever path
/// names one of them.
pub fn shared(repo: &str) -> PathBuf {
    let mut git = Path::new(repo).join(".git");
    if git.is_file()
        && let Ok(link) = fs::read_to_string(&git)
        && let Some(own) = link.trim_end().strip_prefix("gitdir: ")
    {
        git = Path::new(repo).join(own);
        if let Some(worktrees) = git.parent().filter(|parent| parent.ends_with("worktrees"))
            && let Some(common) = worktrees.parent()
        {
            git = common.to_path_buf();
        }
    }
    fs::canonicalize(&git).unwrap_or(git)
}

/// Waits until no other command changes the worktrees of `repo`: git fails on
/// the entry that another command is still writing. Take it before the last
/// checks of what is removed, so that nothing waits after them, and never hold
/// it for a call to origin: every start of the repository would wait too.
pub async fn worktrees(repo: &str) -> OwnedMutexGuard<()> {
    let turn = Arc::clone(locked(&WORKTREES).entry(shared(repo)).or_default());
    turn.lock_owned().await
}

/// How many starts are in [`fetch`] for `branch` of `repo`: the one that runs it and
/// those that wait for it. Each has then asked, so a fetch that begins later is theirs.
#[doc(hidden)]
pub fn wanting(repo: &str, branch: &str) -> usize {
    let all = locked(&FETCHES);
    let fetches = all.get(&(shared(repo), branch.to_string()));
    fetches.map_or(0, |fetches| Arc::strong_count(fetches) - 1)
}

/// Fetches `branch` of `repo` with `run`, never beside another start that
/// does: git refuses one of the two. It locks each ref and not `FETCH_HEAD`,
/// so two branches need no turn. Those who asked before a fetch began
/// share what it answers, so many need two at most, and none gets a branch
/// older than its request. Once `hurried`, they take the answer they waited for
/// instead, of a fetch that ended after they asked.
pub async fn fetch(
    repo: &str,
    branch: &str,
    hurried: impl Fn() -> bool,
    run: impl AsyncFnOnce() -> Result<String, String>,
) -> Result<String, String> {
    let key = (shared(repo), branch.to_string());
    let fetches = Arc::clone(locked(&FETCHES).entry(key.clone()).or_default());
    let next = fetches.begun.load(Ordering::SeqCst) + 1;
    let mut last = fetches.last.lock().await;
    let done = last.take_if(|(number, _)| *number >= next || hurried());
    let (number, fetched) = match done {
        Some(done) => done,
        None => {
            let number = fetches.begun.fetch_add(1, Ordering::SeqCst) + 1;
            (number, run().await)
        }
    };
    *last = Some((number, fetched.clone()));
    let mut all = locked(&FETCHES);
    if Arc::strong_count(&fetches) == 2 {
        all.remove(&key);
    }
    fetched
}
