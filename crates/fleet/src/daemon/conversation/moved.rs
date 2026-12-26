//! What moved since the owner's last reading: one row per agent, the PRs no
//! agent holds and the agents deleted since. What was decided for the owner
//! covers the same interval.
use super::resumption::{Category, category, recap};
use crate::storage::db::{
    JournalEvent, ReadPoint, Storage, StorageError, ThreadKind, ThreadRecord,
};
use crate::time::{iso_string, parse_ms};
use serde_json::{Value, json};
use std::cmp::Reverse;
use std::collections::BTreeMap;

/// The most agents and PRs of one interval.
const SUBJECTS: usize = 100;

/// The most answers given for the owner in one interval.
const ANSWERS: usize = 50;

/// What the owner reads without a reading point.
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// The journal interval `(from, through]`. A mark may end at `through`.
pub(super) struct Moved {
    pub from: i64,
    pub through: ReadPoint,
    pub summary: Option<String>,
    pub value: Value,
}

/// What a journal row names: an agent, else a PR by its lowercase address.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Subject {
    Thread(String),
    Pr(String),
}

/// The facts of the interval, the oldest first, up to its limits.
#[derive(Default)]
struct Tally {
    /// The last fact of each subject: its row, then its time.
    news: BTreeMap<Subject, (i64, String)>,
    answers: usize,
    failures: i64,
    first: Option<String>,
    last: i64,
    more: bool,
}

impl Tally {
    /// Takes a fact, or refuses the first one past a limit. Only the journal
    /// decides, so the limit stays where it is when Fleet deletes an agent.
    fn take(&mut self, fact: &JournalEvent) -> bool {
        let answer = usize::from(answered_for_owner(fact));
        let subject = subject(fact);
        let new = subject.as_ref().is_some_and(|s| !self.news.contains_key(s));
        if self.answers + answer > ANSWERS || (new && self.news.len() == SUBJECTS) {
            self.more = true;
            return false;
        }
        self.answers += answer;
        self.failures += i64::from(category(fact) == Category::Failure);
        self.last = fact.seq;
        self.first.get_or_insert_with(|| fact.at.clone());
        if let Some(subject) = subject {
            self.news.insert(subject, (fact.seq, fact.at.clone()));
        }
        true
    }
}

/// The event of a PR names it `owner/repo#number`.
fn pr_url(subject: &str) -> Option<String> {
    let (repo, number) = subject.split_once('#')?;
    let (owner, name) = repo.split_once('/')?;
    let valid_part = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    if !valid_part(owner)
        || !valid_part(name)
        || number.is_empty()
        || !number.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    Some(format!(
        "https://github.com/{}/{}/pull/{number}",
        owner.to_lowercase(),
        name.to_lowercase()
    ))
}

/// The event of a PR names it `owner/repo#number`.
fn subject(fact: &JournalEvent) -> Option<Subject> {
    match &fact.thread {
        Some(id) => Some(Subject::Thread(id.clone())),
        None if fact.kind == "event" => pr_url(&fact.subject).map(Subject::Pr),
        None => None,
    }
}

/// Whether someone else than the owner gave an answer: its row is `answered <key> by <author>`.
fn answered_for_owner(fact: &JournalEvent) -> bool {
    fact.kind == "question"
        && fact.text.starts_with("answered ")
        && !fact.text.ends_with(" by owner")
}

/// Whether an agent only reviews a PR for Fleet: a discussion of the owner, under
/// the name `prs::pr_slug` gives. A session may choose that name, never the author.
fn reviews(thread: &ThreadRecord) -> bool {
    thread.created_by == "owner"
        && thread.kind == ThreadKind::Discussion
        && thread
            .slug
            .strip_suffix("-council")
            .and_then(|name| name.rsplit_once('-'))
            .is_some_and(|(_, number)| number.parse::<u64>().is_ok())
}

/// What moved after the row `read`, or in the day before the cursor when nothing
/// says where the owner stopped: what is older counts as read. That day goes back
/// from the row of the cursor, since the clock would move the interval between a
/// reading and its mark.
pub(super) fn moved(
    db: &Storage,
    cursor: &ReadPoint,
    read: Option<i64>,
    reset: bool,
    now: i64,
) -> Result<Moved, StorageError> {
    let (from, since) = match read {
        Some(seq) => (seq, db.journal_time(seq)?),
        None => {
            let end = db.journal_time(cursor.seq)?.and_then(|at| parse_ms(&at));
            let day = iso_string(end.unwrap_or(now) - DAY_MS);
            (db.journal_start(&day, cursor.seq)?, Some(day))
        }
    };
    let mut tally = Tally::default();
    db.return_facts(from, cursor.seq, |fact| tally.take(&fact))?;
    let through = if tally.more {
        ReadPoint {
            epoch: cursor.epoch.clone(),
            seq: tally.last,
            witness: db.journal_witness(tally.last)?,
        }
    } else {
        cursor.clone()
    };

    let urls: Vec<&str> = tally
        .news
        .keys()
        .filter_map(|subject| match subject {
            Subject::Pr(url) => Some(url.as_str()),
            Subject::Thread(_) => None,
        })
        .collect();
    // `pr_holders` orders closed (0) before open (1) and oldest before newest, so
    // collecting into a BTreeMap keeps the newest open holder for each PR URL.
    let holders: BTreeMap<String, String> = db.pr_holders(&urls)?.into_iter().collect();
    let mut prs = 0;
    let mut pulls = Vec::<(i64, Value)>::new();
    let mut news = BTreeMap::<&str, &(i64, String)>::new();
    for (subject, fact) in &tally.news {
        let id = match subject {
            Subject::Thread(id) => id,
            Subject::Pr(url) => match holders.get(url) {
                Some(id) => id,
                None => {
                    prs += 1;
                    let label = url
                        .strip_prefix("https://github.com/")
                        .unwrap_or(url)
                        .replacen("/pull/", "#", 1);
                    pulls.push((
                        fact.0,
                        json!({ "url": url, "subject": label, "at": fact.1 }),
                    ));
                    continue;
                }
            },
        };
        let last = news.entry(id).or_insert(fact);
        *last = fact.max(*last);
    }
    pulls.sort_by_key(|(last, _)| Reverse(*last));
    let pulls: Vec<Value> = pulls.into_iter().map(|(_, value)| value).collect();

    let ids: Vec<&str> = news.keys().copied().collect();
    let threads = db.threads_by_id(&ids)?;
    let links = db.thread_links(threads.values())?;
    let titles = db.pull_titles(&ids)?;
    let gone: Vec<&str> = ids
        .iter()
        .copied()
        .filter(|id| !threads.contains_key(*id))
        .collect();
    let deleted = gone.len() as i64 - db.reviews_among(&gone)?;
    let mut news: Vec<_> = news.into_iter().collect();
    news.sort_by_key(|(_, (last, _))| Reverse(*last));
    let rows: Vec<Value> = news
        .iter()
        .filter_map(|(id, (last, at))| {
            let thread = threads.get(*id).filter(|thread| !reviews(thread))?;
            let waiting = thread.pr.as_ref().and_then(|pr| pr.waiting.as_deref());
            Some(json!({
                "thread": thread.id,
                "root": links.parent(thread).unwrap_or(&thread.id),
                "label": thread.slug,
                "state": thread.state,
                "resolution": thread.resolution,
                "failed": waiting == Some("checks failed"),
                "last": last,
                "at": at,
                "pr": thread.pr.as_ref().map(|pr| json!({
                    "number": pr.number,
                    "state": pr.state.as_str().to_lowercase(),
                    "url": pr.url,
                    "title": titles.get(&thread.id),
                })),
            }))
        })
        .collect();

    let (gap, summary) = recap(db, from, through.seq, reset, tally.failures)?;
    let since = since.or(tally.first).unwrap_or_else(|| iso_string(now));
    let value = json!({
        "since": since,
        "through": through,
        "more": tally.more,
        "gap": gap,
        "deleted": deleted,
        "prs": prs,
        "pulls": pulls,
        "threads": rows,
    });
    Ok(Moved {
        from,
        through,
        summary,
        value,
    })
}

#[cfg(test)]
mod tests {
    use super::super::resume;
    use crate::daemon::socket::CallResult;
    use crate::storage::db::{
        NewQuestion, NewWake, QuestionAnswer, QuestionFrom, ReadPoint, Storage, WakeRuleName,
    };
    use crate::time::{iso_string, now_ms, parse_ms};
    use rusqlite::{Connection, params};
    use serde_json::{Value, json};

    const HOUR: i64 = 3_600_000;

    struct Desk {
        _dir: tempfile::TempDir,
        db: Storage,
        raw: Connection,
    }

    impl Desk {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("db");
            let db = Storage::open(&path).unwrap();
            let raw = Connection::open(path).unwrap();
            Self { _dir: dir, db, raw }
        }

        /// An agent at work, newer than the ones before it.
        fn agent(&self, id: &str, slug: &str, parent: Option<&str>) {
            self.raw
                .execute(
                    "INSERT INTO threads (id,project,slug,dir,task,state,created_by,parent,created_at,updated_at)
                     VALUES (?1,'demo',?2,'/tmp','read','working','owner',?3,'2026','2026')",
                    params![id, slug, parent],
                )
                .unwrap();
        }

        fn set(&self, id: &str, column: &str, value: &str) {
            let sql = format!("UPDATE threads SET {column}=? WHERE id=?");
            self.raw.execute(&sql, [value, id]).unwrap();
        }

        fn holds(&self, id: &str, number: i64, state: &str, url: &str) {
            self.raw
                .execute(
                    "UPDATE threads SET pr_number=?,pr_state=?,pr_url=? WHERE id=?",
                    params![number, state, url, id],
                )
                .unwrap();
        }

        /// As `thread_prune` does: the wakes of an agent go before it.
        fn delete(&self, id: &str) {
            for (table, column) in [("wakes", "thread"), ("threads", "id")] {
                let sql = format!("DELETE FROM {table} WHERE {column}=?");
                self.raw.execute(&sql, [id]).unwrap();
            }
        }

        /// What Fleet read of the PR of an agent, which has this title.
        fn titled(&self, id: &str, number: i64, title: &str) {
            let body = json!({ "number": number, "title": title }).to_string();
            self.raw
                .execute(
                    "INSERT INTO owner_events(id,kind,subject,body,thread,created_at)
                     VALUES (?1,'ended',?1,?2,?1,'2026')",
                    params![id, body],
                )
                .unwrap();
        }

        fn at(&self, ago: i64, kind: &str, thread: Option<&str>, subject: &str, text: &str) {
            self.raw
                .execute(
                    "INSERT INTO journal(at,kind,thread,subject,text) VALUES (?,?,?,?,?)",
                    params![iso_string(now_ms() - ago), kind, thread, subject, text],
                )
                .unwrap();
        }

        fn time(&self, seq: i64) -> String {
            self.raw
                .query_row("SELECT at FROM journal WHERE seq=?", [seq], |r| r.get(0))
                .unwrap()
        }

        /// News of an agent, an hour ago.
        fn wake(&self, thread: &str, text: &str) {
            self.at(HOUR, "wake", Some(thread), "key", text);
        }

        /// The wake of a sleeping agent for an ask, as `type_ask` records it.
        fn ask(&self, thread: &str, ask: &str) {
            let wake = NewWake {
                key: format!("{thread}:asked:{ask}"),
                rule: WakeRuleName::Asked,
                event: "reference".into(),
                cause: None,
                question_id: None,
                session_id: None,
                head: None,
            };
            let recorded = self.db.record_wakes(thread, &[wake]).unwrap();
            assert_eq!(recorded.len(), 1);
        }

        /// News of a PR that names no agent, an hour ago.
        fn pull(&self, number: i64, text: &str) {
            self.at(HOUR, "event", None, &format!("demo/api#{number}"), text);
        }

        fn answered(&self, id: &str, by: &str) {
            let question = NewQuestion {
                id: id.into(),
                from: QuestionFrom::Agent("tests".into()),
                project: None,
                chain: format!("chain-{id}"),
                digest: id.into(),
                session_id: None,
                text: "Une virgule ?".into(),
                options: Vec::new(),
                created_at: iso_string(now_ms()),
            };
            self.db.record_question(&question).unwrap();
            let answer = QuestionAnswer {
                key: None,
                text: Some("Oui.".into()),
                at: iso_string(now_ms()),
            };
            assert!(self.db.answer_question_by(id, &answer, by).unwrap());
        }

        fn point(&self, seq: i64) -> ReadPoint {
            ReadPoint {
                epoch: self.db.journal_epoch().unwrap(),
                seq,
                witness: self.db.journal_witness(seq).unwrap(),
            }
        }

        fn newest(&self) -> ReadPoint {
            self.point(self.db.journal_window(None, None, 1).unwrap().newest)
        }

        fn read(&self) -> Value {
            resume(&self.db, self.newest(), "chief", false, None, None).unwrap()
        }

        /// « Lu » at one point, on what the cursor showed.
        fn mark(&self, cursor: &ReadPoint, from: i64, through: &ReadPoint) -> CallResult<Value> {
            let through = Some(through.clone());
            resume(&self.db, cursor.clone(), "chief", true, Some(from), through)
        }

        /// Reads everything up to here, so that only what follows is news.
        fn all_read(&self) -> i64 {
            self.at(2 * HOUR, "session", None, "s", "running");
            let point = self.newest();
            let start = self.db.read_point("feed").unwrap().map_or(0, |p| p.seq);
            resume(&self.db, point.clone(), "chief", true, Some(start), None).unwrap();
            point.seq
        }
    }

    fn end(list: &Value) -> ReadPoint {
        serde_json::from_value(list["through"].clone()).unwrap()
    }

    fn names(read: &Value) -> Vec<&str> {
        let threads = read["moved"]["threads"].as_array().unwrap();
        threads
            .iter()
            .map(|t| t["thread"].as_str().unwrap())
            .collect()
    }

    fn items(read: &Value) -> usize {
        read["decided"]["items"].as_array().unwrap().len()
    }

    #[test]
    fn an_agent_that_moved_has_one_row_with_its_coordinator_and_its_pr() {
        let desk = Desk::new();
        desk.agent("open", "tests", None);
        desk.agent("ended", "old", None);
        desk.set("ended", "state", "resolved");
        desk.agent("a", "tests-unit", Some("open"));
        desk.agent("b", "export-csv", Some("ended"));
        desk.set("b", "state", "sleeping");
        desk.agent("c", "old-part", Some("ended"));
        desk.set("c", "state", "resolved");
        desk.set("c", "resolution", "closed");
        desk.holds("b", 12, "MERGED", "https://github.com/demo/api/pull/12");
        desk.titled("b", 12, "feat: export the invoices");
        desk.holds("c", 9, "CLOSED", "https://github.com/demo/api/pull/9");
        let start = desk.all_read();
        desk.at(2 * HOUR, "wake", Some("a"), "key", "worker: done");
        desk.at(HOUR, "question", Some("b"), "q1", "asked b");
        desk.wake("a", "asked");
        desk.wake("open", "rotated");
        desk.at(HOUR, "session", Some("ended"), "s1", "running");
        desk.wake("c", "asked");
        let moved = &desk.read()["moved"];
        assert_eq!(
            moved["threads"],
            json!([
                { "thread": "c", "root": "ended", "label": "old-part", "state": "resolved",
                  "resolution": "closed", "failed": false,
                  "last": start + 6, "at": desk.time(start + 6),
                  "pr": { "number": 9, "state": "closed", "url": "https://github.com/demo/api/pull/9",
                          "title": null } },
                { "thread": "a", "root": "open", "label": "tests-unit", "state": "working",
                  "resolution": null, "failed": false,
                  "last": start + 3, "at": desk.time(start + 3), "pr": null },
                { "thread": "b", "root": "b", "label": "export-csv", "state": "sleeping",
                  "resolution": null, "failed": false,
                  "last": start + 2, "at": desk.time(start + 2),
                  "pr": { "number": 12, "state": "merged", "url": "https://github.com/demo/api/pull/12",
                          "title": "feat: export the invoices" } },
            ]),
            "a rotation and the state of a session are no news"
        );
        assert_eq!(moved["through"], json!(desk.newest()));
        for (field, value) in [
            ("more", json!(false)),
            ("gap", json!(false)),
            ("deleted", json!(0)),
            ("prs", json!(0)),
        ] {
            assert_eq!(moved[field], value, "{field}");
        }
    }

    #[test]
    fn failed_says_that_the_checks_of_the_pr_are_red_now() {
        let desk = Desk::new();
        let cases = [
            ("red", "checks-failed: lint", "checks failed", true),
            ("late", "checks-passed", "checks failed", true),
            ("clash", "checks-failed: lint", "awaiting review", false),
            ("again", "checks-failed: lint", "checks running", false),
        ];
        for (number, (id, news, waiting, _)) in cases.into_iter().enumerate() {
            desk.agent(id, id, None);
            let url = format!("https://github.com/demo/api/pull/{number}");
            desk.holds(id, number as i64, "OPEN", &url);
            desk.set(id, "pr_waiting", waiting);
            desk.wake(id, news);
        }
        desk.agent("none", "none", None);
        desk.wake("none", "turn-failed: quota");
        desk.pull(2, "conflict");
        let read = desk.read();
        let failed = |id: &str| {
            let rows = read["moved"]["threads"].as_array().unwrap();
            rows.iter().find(|t| t["thread"] == id).unwrap()["failed"].clone()
        };
        for (id, _, _, red) in cases {
            assert_eq!(failed(id), red, "{id}");
        }
        assert_eq!(failed("none"), false);
    }

    #[test]
    fn news_of_a_pr_goes_to_the_newest_agent_that_holds_it_else_it_is_counted() {
        let desk = Desk::new();
        for (id, created) in [("next", "2027"), ("first", "2025"), ("other", "2028")] {
            desk.agent(id, id, None);
            desk.set(id, "created_at", created);
        }
        for id in ["first", "next"] {
            desk.holds(id, 7, "OPEN", "https://github.com/Demo/API/pull/7");
        }
        desk.pull(7, "conflict");
        desk.pull(8, "ready");
        desk.pull(9, "ready");
        desk.at(HOUR, "event", None, "Demo/API#9", "ended");
        let read = desk.read();
        assert_eq!(names(&read), ["next"]);
        assert_eq!(read["moved"]["threads"][0]["last"], 1);
        assert_eq!(read["moved"]["prs"], 2);
        let one_row_dated_by = |seq| {
            let read = desk.read();
            assert_eq!(names(&read), ["next"]);
            assert_eq!(read["moved"]["threads"][0]["last"], seq);
            assert_eq!(read["moved"]["threads"][0]["at"], desk.time(seq));
        };
        desk.wake("next", "asked");
        one_row_dated_by(5);
        desk.pull(7, "ready");
        one_row_dated_by(6);
    }

    #[test]
    fn an_open_agent_takes_the_news_of_its_pr_before_a_newer_closed_one() {
        let desk = Desk::new();
        for id in ["first", "second"] {
            desk.agent(id, id, None);
            desk.holds(id, 7, "OPEN", "https://github.com/demo/api/pull/7");
        }
        desk.pull(7, "conflict");
        for (first, second, holder) in [
            ("failed", "resolved", "second"),
            ("working", "resolved", "first"),
            ("working", "failed", "first"),
            ("working", "sleeping", "second"),
        ] {
            desk.set("first", "state", first);
            desk.set("second", "state", second);
            assert_eq!(names(&desk.read()), [holder], "{first}, {second}");
        }
    }

    #[test]
    fn a_deleted_agent_is_counted_and_a_review_fleet_runs_is_left_out() {
        let desk = Desk::new();
        for (id, slug, kind, by) in [
            ("gone", "export-csv", "thread", "owner"),
            ("work", "phase-2-council", "thread", "owner"),
            ("asked", "api-1-council", "discussion", "s1"),
            ("town", "new-city-council", "discussion", "owner"),
            ("review", "api-12-council", "discussion", "owner"),
            ("old-review", "api-13-council", "discussion", "owner"),
        ] {
            desk.agent(id, slug, None);
            desk.set(id, "kind", kind);
            desk.set(id, "created_by", by);
            desk.wake(id, "asked");
        }
        desk.raw
            .execute(
                "INSERT INTO slack_reviews (thread,channel,root_ts,request_ts,repo,number,head,reviewer,own,baseline_review,created_at)
                 VALUES ('old-review','','1','1','demo/api',13,'abc','owner',0,0,'2026')",
                [],
            )
            .unwrap();
        desk.delete("gone");
        desk.delete("old-review");
        let read = desk.read();
        assert_eq!(names(&read), ["town", "asked", "work"]);
        assert_eq!(read["moved"]["deleted"], 1);
        assert_eq!(read["moved"]["prs"], 0);
    }

    #[test]
    fn an_owner_message_that_wakes_an_agent_is_no_news_of_it() {
        let desk = Desk::new();
        for id in ["written", "asked", "both"] {
            desk.agent(id, id, None);
            desk.set(id, "state", "sleeping");
        }
        for (thread, ask) in [("written", "a1"), ("both", "a2")] {
            desk.db
                .start_agent_message((ask, ask), thread, thread, "v", "Et le serveur ?", 1)
                .unwrap();
            desk.ask(thread, ask);
        }
        desk.ask("asked", "a3");
        desk.ask("both", "a4");
        for deleted in [false, true] {
            if deleted {
                desk.delete("written");
            }
            let read = desk.read();
            assert_eq!(names(&read), ["both", "asked"], "deleted: {deleted}");
            assert_eq!(read["moved"]["deleted"], 0);
            assert_eq!(read["page"]["total"], 2);
            assert_eq!(
                read["page"]["summary"],
                "Depuis ta dernière lecture, 2 nouvelles de mission."
            );
        }
    }

    #[test]
    fn the_interval_stops_before_the_hundred_and_first_agent_or_pr() {
        let desk = Desk::new();
        for n in 1..=60 {
            let id = format!("t{n}");
            desk.agent(&id, &id, None);
            desk.wake(&id, "asked");
        }
        for n in 1..=40 {
            desk.pull(n, "ready");
        }
        desk.wake("t1", "checks-failed: lint");
        assert_eq!(desk.read()["moved"]["more"], false, "t1 counts once");
        for n in 41..=45 {
            desk.pull(n, "ready");
        }
        let cursor = desk.newest();
        let read = desk.read();
        assert_eq!(end(&read["moved"]), desk.point(101));
        assert_eq!(read["moved"]["more"], true);
        assert_eq!(read["moved"]["prs"], 40);
        assert_eq!(names(&read).len(), 60);
        assert_eq!(names(&read)[..2], ["t1", "t60"]);

        for id in ["t1", "t2"] {
            desk.delete(id);
        }
        assert_eq!(desk.read()["moved"]["deleted"], 2);
        desk.mark(&cursor, 0, &end(&read["moved"])).unwrap();
        assert_eq!(
            desk.db.read_point("feed").unwrap(),
            Some(desk.point(101)),
            "an agent deleted since the reading moves nothing"
        );
        let next = desk.read();
        assert_eq!(next["from"], 101);
        assert_eq!(next["moved"]["prs"], 5);
        assert_eq!(next["moved"]["more"], false);
    }

    #[test]
    fn the_interval_stops_before_the_fifty_first_answer_of_someone_else() {
        let desk = Desk::new();
        for n in 1..=50 {
            desk.answered(&format!("q{n}"), "interlocutor");
            desk.answered(&format!("o{n}"), "owner");
        }
        let read = desk.read();
        assert_eq!(read["moved"]["more"], false);
        assert_eq!(items(&read), 50);
        desk.answered("q51", "thread:t1");
        let read = desk.read();
        assert_eq!(read["moved"]["more"], true);
        assert_eq!(
            end(&read["moved"]),
            desk.point(201),
            "q51 is asked, its answer comes with the next interval"
        );
        assert_eq!(items(&read), 50);
        let cursor = desk.newest();
        desk.mark(&cursor, 0, &end(&read["moved"])).unwrap();
        let next = desk.read();
        assert_eq!(next["decided"]["items"][0]["id"], "q51");
        assert_eq!(items(&next), 1);
    }

    #[test]
    fn without_a_reading_point_the_last_day_is_told_and_what_is_older_counts_as_read() {
        let desk = Desk::new();
        let page = 20;
        for n in 1..=page {
            desk.pull(n, "ready");
        }
        desk.answered("old answer", "interlocutor");
        let yesterday = iso_string(now_ms() - 26 * HOUR);
        desk.raw
            .execute("UPDATE journal SET at=?", [yesterday])
            .unwrap();
        for (id, hours) in [("old", 26), ("recent", 24)] {
            desk.agent(id, id, None);
            desk.at(hours * HOUR, "wake", Some(id), "key", "asked");
        }
        desk.at(HOUR, "session", None, "s", "running");
        let last = parse_ms(&desk.time(desk.newest().seq)).unwrap();
        let day = |read: &Value| {
            assert_eq!(read["moved"]["since"], iso_string(last - 24 * HOUR));
            names(read).join(" ")
        };
        desk.raw
            .execute("DELETE FROM journal WHERE seq=1", [])
            .unwrap();
        let read = desk.read();
        assert_eq!(day(&read), "recent");
        assert_eq!(items(&read), 0);
        assert_eq!(read["moved"]["prs"], 0);
        assert_eq!(
            read["moved"]["gap"], false,
            "the row lost is older than that day"
        );
        let whole = end(&read["moved"]);
        let start = read["from"].as_i64().unwrap();
        assert!(start > 0, "effective start skips rows older than a day");
        let told = desk.mark(&whole, start, &whole).unwrap();
        assert_eq!(names(&told), ["recent"]);
        assert_eq!(
            told["archive"][0]["text"],
            "Depuis ta dernière lecture, 1 nouvelle de mission."
        );
        let again = desk.mark(&whole, start, &whole).unwrap();
        assert!(names(&again).is_empty());
        assert_eq!(again["archive"].as_array().unwrap().len(), 1);

        desk.raw
            .execute("UPDATE journal_meta SET epoch='fresh'", [])
            .unwrap();
        let read = desk.read();
        assert_eq!(day(&read), "recent");
        assert_eq!(
            read["moved"]["gap"], true,
            "the reading point is of another history"
        );
        let whole = end(&read["moved"]);
        let start = read["from"].as_i64().unwrap();
        let told = desk.mark(&whole, start, &whole).unwrap();
        assert_eq!(
            told["archive"][0]["text"],
            "Depuis ta dernière lecture, historique incomplet · 1 nouvelle de mission."
        );
        assert!(names(&desk.read()).is_empty());
    }

    #[test]
    fn the_day_before_starts_from_the_request_and_not_from_the_clock() {
        let desk = Desk::new();
        desk.at(23 * HOUR, "event", None, "demo/api#1", "ready");
        for n in 2..=105 {
            desk.pull(n, "ready");
        }
        let read = desk.read();
        assert_eq!(read["moved"]["more"], true);
        let (cursor, through) = (desk.newest().seq, end(&read["moved"]).seq);
        desk.raw
            .execute(
                "UPDATE journal SET at=strftime('%Y-%m-%dT%H:%M:%fZ',at,'-2 hours')",
                [],
            )
            .unwrap();
        let (cursor, through) = (desk.point(cursor), desk.point(through));
        desk.mark(&cursor, 0, &through).unwrap();
        assert_eq!(
            desk.db.read_point("feed").unwrap(),
            Some(through),
            "the first fact is 23 hours old at the reading, 25 at the mark"
        );

        let without_a_row = Desk::new().read();
        let since = parse_ms(without_a_row["moved"]["since"].as_str().unwrap()).unwrap();
        assert!((now_ms() - 24 * HOUR - since).abs() < HOUR / 60, "{since}");
    }

    #[test]
    fn a_mark_where_both_lists_end_archives_what_moved() {
        let desk = Desk::new();
        for n in 1..=5 {
            desk.at(30 * HOUR, "event", None, &format!("demo/api#{n}"), "ready");
        }
        desk.pull(6, "ready");
        let read = desk.read();
        let through = end(&read["moved"]);
        assert_eq!(end(&read["page"]), through);
        assert_eq!(read["page"]["shown"], 1);
        let marked = desk
            .mark(&through, read["from"].as_i64().unwrap(), &through)
            .unwrap();
        assert_eq!(
            marked["archive"][0]["text"],
            "Depuis ta dernière lecture, 1 nouvelle de mission."
        );
    }

    #[test]
    fn gap_says_that_a_part_of_the_interval_is_missing() {
        let desk = Desk::new();
        let start = desk.all_read();
        for n in 1..=3 {
            desk.pull(n, "ready");
        }
        assert_eq!(desk.read()["moved"]["gap"], false);
        desk.raw
            .execute("DELETE FROM journal WHERE seq=?", [start + 2])
            .unwrap();
        assert_eq!(desk.read()["moved"]["gap"], true);
    }

    #[test]
    fn since_is_the_time_of_the_reading_point() {
        let desk = Desk::new();
        desk.agent("a", "export-csv", None);
        let start = desk.all_read();
        assert_eq!(desk.read()["moved"]["since"], desk.time(start));
        desk.wake("a", "asked");
        assert_eq!(desk.read()["moved"]["since"], desk.time(start));
        desk.raw
            .execute("DELETE FROM journal WHERE seq=?", [start])
            .unwrap();
        assert_eq!(
            desk.read()["moved"]["since"],
            desk.time(start + 1),
            "the first fact that remains"
        );
    }

    #[test]
    fn a_mark_stops_at_the_end_of_the_page_or_of_what_moved_and_nowhere_else() {
        for (list, seq, told) in [("page", 20, 20), ("moved", 100, 100)] {
            let desk = Desk::new();
            for n in 1..=105 {
                desk.pull(n, "ready");
            }
            let cursor = desk.newest();
            let read = desk.read();
            let through = end(&read[list]);
            assert_eq!(through, desk.point(seq));
            for bad in [
                desk.point(19),
                desk.point(21),
                desk.point(101),
                cursor.clone(),
                ReadPoint {
                    witness: None,
                    ..through.clone()
                },
                ReadPoint {
                    epoch: "other".into(),
                    ..through.clone()
                },
            ] {
                assert!(desk.mark(&cursor, 0, &bad).is_err(), "{list}: {bad:?}");
            }
            assert_eq!(desk.db.read_point("feed").unwrap(), None);
            let marked = desk.mark(&cursor, 0, &through).unwrap();
            assert_eq!(desk.db.read_point("feed").unwrap(), Some(through.clone()));
            assert_eq!(
                marked["archive"][0]["text"],
                format!("Depuis ta dernière lecture, {told} nouvelles de mission.")
            );
            let again = desk.mark(&cursor, 0, &through);
            assert!(again.is_err(), "{list}: the interval is another one");
            assert_eq!(desk.db.read_point("feed").unwrap(), Some(through));
            assert_eq!(desk.read()["archive"].as_array().unwrap().len(), 1);
            assert_eq!(desk.read()["moved"]["prs"], 105 - seq);
        }
    }
}
