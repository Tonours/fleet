//! The other live work of a repository that changes the files of an order. Its
//! agent and its owner are told of it, and nothing else reads it: it moves no order.

use super::look::Pull;
use super::page::title_of;
use super::{Orders, last, plan_digest, seen};
use crate::daemon::prs::clean_text;
use crate::daemon::threads::github_slug;
use crate::daemon::threads::relay::plan_text;
use crate::exec::join_all;
use crate::storage::db::{Order, OrderFact, PrState, StorageError, ThreadRecord, ThreadState};
use crate::time::now_ms;
use serde_json::{Value, json};
use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;
use tokio::sync::Semaphore;
use tokio::time::{Instant, timeout_at};

/// How much of it one answer shows, and one wake names. The next wake names the others.
const ENTRIES: usize = 10;
const FILES: usize = 20;
const NAMED_FILES: usize = 3;
const TITLE_CHARS: usize = 120;
const PATH_CHARS: usize = 200;
const THREADS: usize = 50;
const THREADS_AT_ONCE: usize = 8;
/// How long all of it may take: the CLI waits ten seconds for an answer. What is not
/// read by then is unknown, and the rest is told.
const WITHIN: Duration = Duration::from_secs(5);
/// How long a list of open PRs is good for. Each minute brings one.
const OLD_MS: i64 = 300_000;
const ADVICE: &str = "read the other change before you go on. When both solve the same problem, ask the owner with `fleet question` which one goes on";

/// An open PR of the repository, as GitHub lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Open {
    number: i64,
    url: String,
    title: String,
    branch: String,
    base: String,
    /// Whether its branch is of another repository, where the name says nothing.
    fork: bool,
    files: BTreeSet<String>,
    /// Whether these are all of its files.
    whole: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Pulls {
    open: Vec<Open>,
    /// How many more are open.
    more: u64,
}

/// The open PRs of a repository as last asked, none when they could not be read.
pub(super) struct Listed {
    at: i64,
    /// Whether the next look asks for them again.
    due: bool,
    /// Rises each time they change.
    turn: u64,
    pulls: Option<Rc<Pulls>>,
}

fn pulls(list: &Value) -> Option<Pulls> {
    let nodes = list["nodes"].as_array()?;
    let open = nodes.iter().map(|pr| {
        let said = |key: &str| pr[key].as_str().map(str::to_string);
        let nodes = pr["files"]["nodes"].as_array();
        let files: BTreeSet<String> = nodes
            .into_iter()
            .flatten()
            .filter_map(|file| file["path"].as_str().map(str::to_string))
            .collect();
        Some(Open {
            number: pr["number"].as_i64()?,
            url: said("url")?,
            title: said("title")?,
            branch: said("headRefName")?,
            base: said("baseRefName")?,
            fork: pr["isCrossRepository"] != false,
            whole: pr["files"]["totalCount"].as_u64() == Some(files.len() as u64),
            files,
        })
    });
    let open: Vec<Open> = open.collect::<Option<_>>()?;
    let all = list["totalCount"].as_u64()?;
    Some(Pulls {
        more: all.saturating_sub(open.len() as u64),
        open,
    })
}

/// A path without the line that follows it, as in `src/a.rs:12` and `src/a.rs#L3-L9`.
fn unlined(said: &str) -> &str {
    let numbered = |line: &str| {
        line.starts_with(|c: char| c.is_ascii_digit())
            && line
                .chars()
                .all(|c| c.is_ascii_digit() || "LC-".contains(c))
    };
    let path = match said.rsplit_once("#L") {
        Some((path, line)) if numbered(line) => path,
        _ => said,
    };
    match path.split_once(':') {
        Some((path, line)) if line.starts_with(|c: char| c.is_ascii_digit()) => path,
        _ => path,
    }
}

/// The files that a plan can name: each word and each code span, as written and
/// without what a sentence or a line number adds.
fn named(plan: &str) -> HashSet<String> {
    let words = plan.split(|c: char| c.is_whitespace() || "`\"'<>|".contains(c));
    let spans = plan.lines().flat_map(|line| line.split('`'));
    let links = plan.split(|c: char| c.is_whitespace() || "()[]".contains(c));
    let mut named = HashSet::new();
    for said in words.chain(spans).chain(links) {
        let bare = said.trim_matches(|c: char| c.is_whitespace() || "()[]{},;:!?*".contains(c));
        for said in [said, bare] {
            let said = said.strip_prefix("./").unwrap_or(said);
            for path in [said, unlined(said)] {
                for path in [path, path.trim_end_matches('.')] {
                    if !path.is_empty() {
                        named.insert(path.to_string());
                    }
                }
            }
        }
    }
    named
}

/// The files of an order: what its branch changes and what its plan names.
struct Own {
    files: BTreeSet<String>,
    named: HashSet<String>,
    /// Whether it has a plan that cannot be read.
    unread: bool,
    /// The branches that it worked on.
    branches: Vec<String>,
    head: String,
    /// The commit of its base that it starts from.
    fork: String,
}

impl Own {
    fn shares(&self, files: &BTreeSet<String>) -> BTreeSet<String> {
        let ours = |file: &&String| self.files.contains(*file) || self.named.contains(*file);
        files.iter().filter(ours).cloned().collect()
    }

    /// The same for the work of a PR. One that goes into a branch of the order follows
    /// it: only what the order changes counts, not what its plan names.
    fn shares_with(&self, pull: Option<&Open>, files: &BTreeSet<String>) -> BTreeSet<String> {
        if pull.is_some_and(|pull| self.branches.contains(&pull.base)) {
            files.intersection(&self.files).cloned().collect()
        } else {
            self.shares(files)
        }
    }
}

/// One other work, and the files that it shares with the order.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Other {
    /// Its thread and its PR, by which the agent was told of it.
    keys: Vec<String>,
    /// The id of its thread, and its name.
    thread: Option<(String, String)>,
    pull: Option<Shared>,
    title: String,
    /// Those of its folder and of its PR.
    files: BTreeSet<String>,
}

/// A PR, and the files that it shares with the order itself.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Shared {
    number: i64,
    url: String,
    files: BTreeSet<String>,
}

/// Notes that the agent was told of a PR of a thread, so that another one is news.
fn with_pr(thread: &str) -> String {
    format!("{thread}+pr")
}

impl Other {
    /// The ids of its threads.
    fn threads(&self) -> impl Iterator<Item = &String> {
        self.keys.iter().filter(|key| !key.starts_with('#'))
    }

    /// Whether the agent was told of it. The first PR of a thread that it was told of is
    /// the same work, and each other one is news.
    fn is_told(&self, told: &HashSet<String>) -> bool {
        let same = |id: &String| {
            told.contains(id) && (self.pull.is_none() || !told.contains(&with_pr(id)))
        };
        let numbered = |pull: &Shared| told.contains(&format!("#{}", pull.number));
        self.pull.as_ref().is_some_and(numbered) || self.threads().any(same)
    }

    /// What to keep once the agent was told of it.
    fn marks(&self) -> Vec<String> {
        let mut marks = self.keys.clone();
        if self.pull.is_some() {
            marks.extend(self.threads().map(|id| with_pr(id)));
        }
        marks
    }

    /// The files of its PR, when its folder alone has others.
    fn apart(&self) -> Option<&BTreeSet<String>> {
        let pull = self.pull.as_ref()?;
        (pull.files != self.files).then_some(&pull.files)
    }

    fn shown(&self) -> Value {
        let mut shown = json!({
            "kind": if self.thread.is_some() { "thread" } else { "pr" },
            "title": self.title,
            "files": self.files.iter().take(FILES).collect::<Vec<_>>(),
        });
        if let Some((id, slug)) = &self.thread {
            shown["thread"] = json!(id);
            shown["slug"] = json!(slug);
        }
        if let Some(pull) = &self.pull {
            shown["number"] = json!(pull.number);
            shown["url"] = json!(pull.url);
        }
        if let Some(files) = self.apart() {
            shown["prFiles"] = json!(files.iter().take(FILES).collect::<Vec<_>>());
            if files.len() > FILES {
                shown["morePrFiles"] = json!(files.len() - FILES);
            }
        }
        if self.files.len() > FILES {
            shown["moreFiles"] = json!(self.files.len() - FILES);
        }
        shown
    }

    /// Its name and its files in a message to an agent. Its title stays out: anybody
    /// can write the one of a PR.
    fn told(&self) -> String {
        let thread = self.thread.as_ref();
        let thread = thread.map(|(_, slug)| format!("thread {slug}"));
        let pull = self.pull.as_ref().map(|pull| format!("PR {}", pull.url));
        if let (Some(thread), Some(pull), Some(theirs)) = (&thread, &pull, self.apart()) {
            let all = few(&self.files);
            return format!("{thread} ({all}), of which its {pull} ({})", few(theirs));
        }
        let names: Vec<String> = thread.into_iter().chain(pull).collect();
        format!("{} ({})", names.join(", "), few(&self.files))
    }
}

/// The first of some files in a message, and how many more there are.
fn few(files: &BTreeSet<String>) -> String {
    let first = files.iter().take(NAMED_FILES);
    let mut said: Vec<String> = first.map(|file| clean_text(file, PATH_CHARS)).collect();
    if files.len() > NAMED_FILES {
        said.push(format!("{} more", files.len() - NAMED_FILES));
    }
    said.join(", ")
}

/// The other work that crosses an order, and what could not be read of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Overlaps {
    found: Vec<Other>,
    unknown: Vec<String>,
}

impl Overlaps {
    fn unread(what: &str) -> Self {
        Self {
            found: Vec::new(),
            unknown: vec![what.to_string()],
        }
    }

    /// Adds them to an answer. An empty list says that there is none, so it is given
    /// only when all was read.
    pub fn put(&self, shown: &mut Value) {
        shown["overlaps"] = if self.found.is_empty() && !self.unknown.is_empty() {
            Value::Null
        } else {
            self.found.iter().take(ENTRIES).map(Other::shown).collect()
        };
        if !self.found.is_empty() {
            shown["overlapsAdvice"] = json!(ADVICE);
        }
        if self.found.len() > ENTRIES {
            shown["overlapsOmitted"] = json!(self.found.len() - ENTRIES);
        }
        if !self.unknown.is_empty() {
            shown["overlapsUnknown"] = json!(self.unknown);
        }
    }

    /// What to keep once the agent was told of the work that `put` shows.
    pub fn marks(&self) -> Vec<String> {
        let shown = self.found.iter().take(ENTRIES);
        shown.flat_map(Other::marks).collect()
    }
}

/// A number of things, without which ones: a name is told only beside a shared file.
fn count(number: usize, what: &str) -> String {
    format!("{number} {what}{}", if number == 1 { "" } else { "s" })
}

/// The parts of what `git` prints with `-z`.
fn parts(raw: &str) -> impl Iterator<Item = &str> {
    raw.split('\0').filter(|part| !part.is_empty())
}

/// Which list of open PRs a reading used: its repository, and its turn there.
pub(super) type Source = (Option<String>, u64);

/// The other work that the agent of an order was not told of.
pub(super) struct News {
    pub order: String,
    new: Vec<Other>,
}

impl News {
    /// How many of them one wake names.
    pub fn most(&self) -> usize {
        self.new.len().min(ENTRIES)
    }

    /// What a wake says that names the first ones.
    pub fn said(&self, named: usize) -> String {
        let mut names: Vec<String> = self.new.iter().take(named).map(Other::told).collect();
        if self.new.len() > named {
            names.push(format!("and {} more", self.new.len() - named));
        }
        format!(
            "Other live work changes files of your order too: {}. It holds nothing back: {ADVICE}. `fleet order status` lists all of it.",
            names.join("; ")
        )
    }

    /// What to keep once it is typed.
    pub fn marks(&self, named: usize) -> Vec<String> {
        self.new.iter().take(named).flat_map(Other::marks).collect()
    }
}

impl Orders {
    /// Has the next look at a PR of each repository ask for its open PRs again.
    pub(super) fn ask_open_everywhere(&self) {
        for listed in self.opens.borrow_mut().values_mut() {
            listed.due = true;
        }
    }

    /// The same for one repository.
    pub(super) fn ask_open_of(&self, slug: &str) {
        if let Some(listed) = self.opens.borrow_mut().get_mut(&slug.to_lowercase()) {
            listed.due = true;
        }
    }

    /// Whether a look at a PR of the repository `slug` asks for its open PRs too.
    pub(super) fn asks_open(&self, slug: &str) -> bool {
        let opens = self.opens.borrow();
        let listed = opens.get(&slug.to_lowercase());
        listed.is_none_or(|listed| listed.due)
    }

    /// Keeps the open PRs that such a look gave, or that it gave none.
    pub(super) fn keep_open(&self, slug: &str, list: Option<&Value>) {
        let read = list.and_then(pulls).map(Rc::new);
        let mut opens = self.opens.borrow_mut();
        let known = opens.get(&slug.to_lowercase());
        let turn = known.map_or(1, |known| known.turn + u64::from(known.pulls != read));
        let listed = Listed {
            at: now_ms(),
            due: false,
            turn,
            pulls: read,
        };
        opens.insert(slug.to_lowercase(), listed);
    }

    /// The address that git uses for the origin of a folder, and the repository on
    /// GitHub that it names. Read each time: the look at a PR and the overlaps never
    /// speak of two repositories, nor of the one that the folder had before.
    pub(super) async fn read_origin(&self, repo: &str) -> Result<(String, Option<String>), String> {
        let url = self.git(repo, &["remote", "get-url", "origin"]).await;
        let slug = url.as_ref().ok().and_then(|url| github_slug(url));
        let mut origins = self.origins.borrow_mut();
        match &slug {
            Some(slug) => origins.insert(repo.into(), slug.clone()),
            None => origins.remove(repo),
        };
        Ok((url?, slug))
    }

    async fn origin_of(&self, repo: &str) -> Option<String> {
        self.read_origin(repo).await.ok()?.1
    }

    /// The files that the branch of a folder changes, and the commit that it starts
    /// from: the last one it has of the first of `bases` that the folder knows.
    async fn committed(
        &self,
        dir: &str,
        bases: &[Vec<String>],
    ) -> Option<(BTreeSet<String>, String)> {
        for base in bases {
            let args = ["merge-base", "HEAD"].into_iter();
            let args: Vec<&str> = args.chain(base.iter().map(String::as_str)).collect();
            if let Ok(fork) = self.git(dir, &args).await {
                let fork = fork.trim().to_string();
                return Some((self.changed_since(dir, &fork).await?, fork));
            }
        }
        None
    }

    /// The files that differ between a commit and the last one of a folder.
    async fn changed_since(&self, dir: &str, commit: &str) -> Option<BTreeSet<String>> {
        let args = ["diff-tree", "-r", "-z", "--name-only", "--no-renames"];
        let args = [&args[..], &[commit, "HEAD"]].concat();
        let raw = self.git(dir, &args).await.ok()?;
        Some(parts(&raw).map(str::to_string).collect())
    }

    /// The files of a folder that are not committed, but the plan at its root. An
    /// agent works there: the read takes no lock.
    async fn uncommitted(&self, dir: &str) -> Option<BTreeSet<String>> {
        let args = [
            "--no-optional-locks",
            "status",
            "--porcelain",
            "-z",
            "--no-renames",
            "--untracked-files=all",
        ];
        let raw = self.git(dir, &args).await.ok()?;
        let changed = parts(&raw).filter(|line| *line != "?? PLAN.md");
        let files = changed.filter_map(|line| line.get(3..));
        Some(files.map(str::to_string).collect())
    }

    /// The files of an order, none when its folder cannot be read.
    async fn own_files(&self, order: &Order, facts: &[OrderFact]) -> Option<Own> {
        let thread = self.storage.thread(&order.thread).ok()??;
        let mut bases = Vec::new();
        if let Some(Pull { base, fork, .. }) = seen(order).filter(|pull| !pull.fork.is_empty()) {
            bases.push(vec![format!("origin/{base}"), fork.clone()]);
            bases.push(vec![fork]);
        }
        bases.extend(thread.base.iter().map(|base| vec![base.clone()]));
        let head = self.git(&thread.dir, &["rev-parse", "HEAD"]).await.ok()?;
        let (files, fork) = self.committed(&thread.dir, &bases).await?;
        let archived = || {
            let archive = last(facts, "archive")?;
            archive.body["text"].as_str().map(str::to_string)
        };
        let read = plan_text(&thread.dir).ok();
        let there = Path::new(&thread.dir).join("PLAN.md");
        let there = read.is_none() && there.symlink_metadata().is_ok();
        let plan = read.or_else(archived);
        Some(Own {
            files,
            unread: there || (plan.is_none() && plan_digest(facts).is_some()),
            named: plan.map(|plan| named(&plan)).unwrap_or_default(),
            branches: order.branches.clone(),
            head: head.trim().to_string(),
            fork,
        })
    }

    /// The files that a live thread changes and the order too, and whether all of its
    /// own were read `by` then: a read that takes longer leaves what the other one found.
    /// `pull` is its open PR. Once its PR is merged or closed, only what is
    /// not committed counts: a squash leaves the rest different from the base.
    async fn thread_shares(
        &self,
        own: &Own,
        thread: &ThreadRecord,
        pull: Option<&Open>,
        by: Instant,
    ) -> (BTreeSet<String>, bool) {
        let dir = &thread.dir;
        if thread.state == ThreadState::Starting && !Path::new(dir).exists() {
            return (BTreeSet::new(), true);
        }
        let loose = timeout_at(by, self.uncommitted(dir)).await.ok().flatten();
        let landed = thread.pr.as_ref();
        let landed = pull.is_none() && landed.is_some_and(|pr| pr.state != PrState::Open);
        let kept = if landed {
            Some(BTreeSet::new())
        } else {
            let kept = timeout_at(by, self.kept_shares(own, thread, pull)).await;
            kept.ok().flatten()
        };
        let whole = loose.is_some() && kept.is_some();
        let mut shared = own.shares_with(pull, &loose.unwrap_or_default());
        shared.extend(kept.unwrap_or_default());
        (shared, whole)
    }

    /// The same for what a live thread committed, none when that cannot be read.
    async fn kept_shares(
        &self,
        own: &Own,
        thread: &ThreadRecord,
        pull: Option<&Open>,
    ) -> Option<BTreeSet<String>> {
        let dir = &thread.dir;
        let bases = pull.map(|pull| format!("origin/{}", pull.base));
        let bases = bases.into_iter().chain(thread.base.clone());
        let bases: Vec<Vec<String>> = bases.map(|base| vec![base]).collect();
        let (files, fork) = self.committed(dir, &bases).await?;
        // Asked first: work on top that undoes the order leaves no difference with the base.
        let files = match self.stacked(own, dir, &fork).await {
            Some(onto) => self.changed_since(dir, &onto).await?,
            None => files,
        };
        Some(own.shares_with(pull, &files))
    }

    /// The last commit of the order that the branch of a folder holds, when it starts
    /// from the order's work: what follows alone is its own.
    async fn stacked(&self, own: &Own, dir: &str, fork: &str) -> Option<String> {
        let args = ["merge-base", "HEAD", &own.head];
        let onto = self.git(dir, &args).await.ok()?.trim().to_string();
        if onto == own.fork {
            return None;
        }
        for before in [own.fork.as_str(), fork] {
            let args = ["merge-base", "--is-ancestor", before, &onto];
            self.git(dir, &args).await.ok()?;
        }
        Some(onto)
    }

    /// The other live work that changes the files of an order, read now. The open PRs
    /// are those of the last look at a PR of its repository.
    pub(super) async fn overlaps(&self, order: &Order) -> Overlaps {
        let by = Instant::now() + WITHIN;
        let slug = timeout_at(by, self.origin_of(&order.repo)).await;
        let from = self.source(slug.ok().flatten());
        let found = match self.crossing(order, from.0.as_ref(), by).await {
            Ok(found) => found,
            Err(_) => Overlaps::unread("the record of Fleet"),
        };
        let mut crossed = self.crossed.borrow_mut();
        let known = crossed.insert(order.id.clone(), (from, found.clone()));
        if known.is_none_or(|(_, known)| known != found) {
            self.turns.set(self.turns.get() + 1);
        }
        found
    }

    fn source(&self, slug: Option<String>) -> Source {
        let opens = self.opens.borrow();
        let listed = slug.as_ref().and_then(|slug| opens.get(slug));
        let turn = listed.map_or(0, |listed| listed.turn);
        (slug, turn)
    }

    /// Reads them again once a look at a PR brought other open ones or found another
    /// origin, for whoever reads the record alone.
    pub(super) async fn follow_overlaps(&self, order: &Order) {
        let slug = self.origins.borrow().get(&order.repo).cloned();
        let from = self.source(slug);
        let known = self
            .crossed
            .borrow()
            .get(&order.id)
            .map(|(from, _)| from.clone());
        if order.closed_at.is_none() && known != Some(from) {
            self.overlaps(order).await;
        }
    }

    /// Adds the ones last read to an answer.
    pub(super) fn put_overlaps(&self, order: &Order, shown: &mut Value) {
        if order.closed_at.is_none() {
            match self.crossed.borrow().get(&order.id) {
                Some((_, known)) => known.put(shown),
                None => Overlaps::unread("the other work, since Fleet started").put(shown),
            }
        }
    }

    /// The live threads that work in the repository `slug` of an order, but on its own
    /// branches, and of how many others the repository was not read in time.
    async fn threads_beside(
        &self,
        order: &Order,
        slug: Option<&String>,
        by: Instant,
    ) -> Result<(Vec<ThreadRecord>, usize), StorageError> {
        let mut beside = Vec::new();
        let mut unread = 0;
        let mut origins = HashMap::new();
        for thread in self.storage.live_repo_threads()? {
            let branch = thread.branch.as_ref();
            if thread.id == order.thread || branch.is_some_and(|on| order.branches.contains(on)) {
                continue;
            }
            let repo = thread.repo.as_deref().unwrap_or_default();
            if repo == order.repo {
                beside.push(thread);
            } else if slug.is_some() {
                if !origins.contains_key(repo) {
                    let read = timeout_at(by, self.origin_of(repo)).await;
                    origins.insert(repo.to_string(), read);
                }
                match &origins[repo] {
                    Ok(other) if other.as_ref() == slug => beside.push(thread),
                    Ok(_) => {}
                    Err(_) => unread += 1,
                }
            }
        }
        Ok((beside, unread))
    }

    async fn crossing(
        &self,
        order: &Order,
        slug: Option<&String>,
        by: Instant,
    ) -> Result<Overlaps, StorageError> {
        let facts = self.storage.order_facts(&order.id)?;
        let own = timeout_at(by, self.own_files(order, &facts)).await;
        let Some(own) = own.ok().flatten() else {
            return Ok(Overlaps::unread("the folder of this order"));
        };
        let mut unknown = Vec::new();
        if own.unread {
            unknown.push("the plan of this order".into());
        }
        let (mut threads, mut unread) = self.threads_beside(order, slug, by).await?;
        if threads.len() > THREADS {
            unknown.push(count(threads.len() - THREADS, "more live thread"));
            threads.truncate(THREADS);
        }
        let listed = slug.and_then(|slug| {
            let opens = self.opens.borrow();
            let listed = opens.get(slug)?;
            let fresh = now_ms() - listed.at < OLD_MS;
            listed.pulls.clone().filter(|_| fresh)
        });
        if listed.is_none() {
            unknown.push("the open PRs of the repository".into());
        }
        let pulls = listed.unwrap_or_default();
        if pulls.more > 0 {
            let more = usize::try_from(pulls.more).unwrap_or(usize::MAX);
            unknown.push(count(more, "more open PR"));
        }
        let ours = |pull: &&Open| !pull.fork && order.branches.contains(&pull.branch);
        let others: Vec<&Open> = pulls.open.iter().filter(|pull| !ours(pull)).collect();
        let short = others.iter().filter(|pull| !pull.whole).count();
        if short > 0 {
            unknown.push(format!("some files of {}", count(short, "open PR")));
        }

        let mut found: Vec<Other> = Vec::new();
        let mut of_threads = HashSet::new();
        let turns = Semaphore::new(THREADS_AT_ONCE);
        let read = threads.iter().map(async |thread| {
            let on = |pull: &&&Open| !pull.fork && Some(&pull.branch) == thread.branch.as_ref();
            let crosses = |pull: &&&Open| !own.shares_with(Some(pull), &pull.files).is_empty();
            let mut on = others.iter().filter(on);
            let pull = on.clone().find(crosses).or_else(|| on.next()).copied();
            let read = async {
                let _turn = turns.acquire().await;
                self.thread_shares(&own, thread, pull, by).await
            };
            (thread, pull, read.await)
        });
        for (thread, pull, (mut files, whole)) in join_all(read.collect()).await {
            unread += usize::from(!whole);
            let mut keys = vec![thread.id.clone()];
            // Its PR is named for a file of that PR, not for one that is in the folder alone.
            let pull = pull.and_then(|pull| {
                let theirs = own.shares_with(Some(pull), &pull.files);
                (!theirs.is_empty()).then_some((pull, theirs))
            });
            if let Some((pull, theirs)) = &pull {
                of_threads.insert(pull.number);
                files.extend(theirs.iter().cloned());
                keys.push(format!("#{}", pull.number));
            }
            if !files.is_empty() {
                found.push(Other {
                    keys,
                    title: clean_text(&title_of(&thread.task).unwrap_or_default(), TITLE_CHARS),
                    thread: Some((
                        thread.id.clone(),
                        format!("{}/{}", thread.project, thread.slug),
                    )),
                    pull: pull.map(|(pull, files)| Shared {
                        number: pull.number,
                        url: pull.url.clone(),
                        files,
                    }),
                    files,
                });
            }
        }
        if unread > 0 {
            unknown.push(format!("the files of {}", count(unread, "live thread")));
        }
        for pull in others {
            let files = own.shares_with(Some(pull), &pull.files);
            if of_threads.contains(&pull.number) || files.is_empty() {
                continue;
            }
            found.push(Other {
                keys: self.keys_of(order, pull)?,
                thread: None,
                pull: Some(Shared {
                    number: pull.number,
                    url: pull.url.clone(),
                    files: files.clone(),
                }),
                title: clean_text(&pull.title, TITLE_CHARS),
                files,
            });
        }
        found.sort_by_key(|other| (Reverse(other.files.len()), other.keys.clone()));
        Ok(Overlaps { found, unknown })
    }

    /// The names of a PR and of the threads that opened it, resolved ones included: the
    /// agent can have been told of the same work while one was live.
    fn keys_of(&self, order: &Order, pull: &Open) -> Result<Vec<String>, StorageError> {
        let mut keys = vec![format!("#{}", pull.number)];
        if !pull.fork {
            let on = self.storage.threads_on_branch(&pull.branch)?.into_iter();
            let on = on.filter(|thread| thread.repo.as_ref() == Some(&order.repo));
            keys.extend(on.map(|thread| thread.id));
        }
        Ok(keys)
    }

    /// Keeps that the agent of an order was told of the work that `marks` name. It is no
    /// fact of the order: the agent reads these, and each voids a read of its PR.
    pub(super) fn note_told(&self, id: &str, marks: &[String]) {
        if let Err(error) = self.storage.tell_order(id, marks) {
            (self.log)(&format!("orders: {id}: {error}"));
        }
    }

    /// What the next wake of a thread says of the other work that crosses its order and
    /// that its agent was not told of, once its plan was taken.
    pub(super) async fn news(&self, thread: &str) -> Option<News> {
        let order = self.storage.open_order_of(thread).ok()??;
        plan_digest(&self.storage.order_facts(&order.id).ok()?)?;
        let overlaps = self.overlaps(&order).await;
        let mut told = self.storage.order_told(&order.id).ok()?;
        let mut new = Vec::new();
        for other in overlaps.found {
            if other.is_told(&told) {
                // The PR that a known thread opened is known from now on.
                let marks = other.marks();
                if !marks.iter().all(|mark| told.contains(mark)) {
                    self.note_told(&order.id, &marks);
                    told.extend(marks);
                }
            } else {
                new.push(other);
            }
        }
        (!new.is_empty()).then_some(News {
            order: order.id,
            new,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{ENTRIES, FILES, Other, Overlaps, Own, Shared, named, pulls};
    use serde_json::{Value, json};
    use std::collections::BTreeSet;

    fn files(of: &[&str]) -> BTreeSet<String> {
        of.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn a_plan_names_the_files_that_it_writes_however_it_does() {
        let plan = "1. Change `src/a.rs:12`, ./src/b.rs and (src/c.rs).\n- [d](src/d.rs) `my notes/e.md` crates/x/: src/f.rs#L3-L9, \"src/g.rs\" `src/rule#Legacy.ts` src/h.rs#L4:";
        let own = Own {
            files: files(&["src/own.rs"]),
            named: named(plan),
            unread: false,
            branches: Vec::new(),
            head: String::new(),
            fork: String::new(),
        };
        let shared = [
            "my notes/e.md",
            "src/a.rs",
            "src/b.rs",
            "src/c.rs",
            "src/d.rs",
            "src/f.rs",
            "src/g.rs",
            "src/h.rs",
            "src/own.rs",
            "src/rule#Legacy.ts",
        ];
        let other = [
            "crates/x/lib.rs",
            "other/src/a.rs",
            "a.rs",
            "src/rule",
            "src/z.rs",
        ];
        let all = [&shared[..], &other].concat();
        assert_eq!(own.shares(&files(&all)), files(&shared));
    }

    #[test]
    fn an_answer_is_bounded_and_empty_only_when_all_was_read() {
        let shown = |found, unknown: &[&str]| {
            let mut shown = json!({});
            let unknown = unknown.iter().map(ToString::to_string).collect();
            Overlaps { found, unknown }.put(&mut shown);
            shown
        };
        assert_eq!(shown(vec![], &[]), json!({"overlaps": []}));
        assert_eq!(
            shown(vec![], &["x"]),
            json!({"overlaps": null, "overlapsUnknown": ["x"]})
        );
        let other = |number: i64| Other {
            keys: vec![format!("#{number}")],
            thread: None,
            pull: Some(Shared {
                number,
                url: format!("u/{number}"),
                files: (0..FILES + 5).map(|file| format!("{file:02}")).collect(),
            }),
            title: "T".into(),
            files: (0..FILES + 5).map(|file| format!("{file:02}")).collect(),
        };
        let long = shown((0..12).map(other).collect(), &["x"]);
        assert_eq!(long["overlaps"].as_array().map(Vec::len), Some(ENTRIES));
        assert_eq!(long["overlapsOmitted"], 2);
        assert_eq!(long["overlapsUnknown"], json!(["x"]));
        let first = &long["overlaps"][0];
        assert_eq!(first["files"].as_array().map(Vec::len), Some(FILES));
        assert_eq!(first["moreFiles"], 5);
    }

    #[test]
    fn a_list_of_open_prs_says_what_it_leaves_out() {
        let pr = |files: Value| {
            json!({"number": 3, "url": "u", "title": "t", "headRefName": "b",
                "baseRefName": "main", "isCrossRepository": false, "files": files})
        };
        let holds = |total: u64| json!({"totalCount": total, "nodes": [{"path": "a"}]});
        let prs = [pr(holds(1)), pr(holds(2)), pr(Value::Null)];
        let read = pulls(&json!({"totalCount": 5, "nodes": prs})).expect("a list");
        let whole: Vec<bool> = read.open.iter().map(|pull| pull.whole).collect();
        assert_eq!((whole, read.more), (vec![true, false, false], 2));
        assert_eq!(pulls(&Value::Null), None);
    }
}
