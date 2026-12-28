//! The owner's return recap. Journal rows become typed, dated facts by closed
//! kind and transition. The page carries no journal text, raw subject or thread
//! id: a subject is a validated slug or a pseudonym local to the journal epoch.
//! The rows of `moved`, beside it, name their agents by id.
//! No current transition proves an outcome, so none is called verified.
use crate::json::sha256_hex;
use crate::storage::db::{JournalEvent, ReadPoint, ReturnCounts, Storage, StorageError};
use serde::Serialize;
use serde_json::{Value, json};

/// Facts per page. One more is read to tell a truncated page.
pub(super) const PAGE_FACTS: usize = 20;

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Category {
    /// A relaunch accepted. Its result is unknown.
    Relaunch,
    Approved,
    Rejected,
    /// A proposal settled by the Chief. The external effect is not verified.
    Settled,
    Answered,
    /// A thread marked resolved. The technical result is not verified.
    Resolved,
    Decision,
    /// Independently recorded progress, such as passing checks.
    Progress,
    /// An independently recorded failure, such as failing checks.
    Failure,
    Update,
    Unclassified,
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "kebab-case")]
enum SubjectKind {
    Thread,
    Proposal,
    Question,
    Mission,
}

#[derive(Serialize)]
struct Fact {
    seq: i64,
    at: String,
    category: Category,
}

#[derive(Serialize)]
struct Group {
    key: String,
    kind: SubjectKind,
    label: String,
    /// Who acts next and the check that brings the owner back, when proven.
    /// No journal row proves either yet.
    actor: Option<String>,
    check: Option<String>,
    facts: Vec<Fact>,
}

/// One bounded page of the interval `(from, through]`.
pub(super) struct Page {
    pub through: ReadPoint,
    pub summary: Option<String>,
    pub value: Value,
}

const RELAUNCH_KEYED: [&str; 3] = ["handover:wake:", "handover:deferred:", "watchdog-recovery:"];

/// Must agree with `RETURN_RELAUNCH` in storage.
fn relaunch(transition: &str) -> bool {
    transition == "handover"
        || RELAUNCH_KEYED
            .iter()
            .any(|p| transition.strip_prefix(p).is_some_and(|k| !k.is_empty()))
}

/// The transition of a `thread:{id}:{transition}` subject, by the thread column.
fn thread_transition(event: &JournalEvent) -> Option<&str> {
    let thread = event.thread.as_deref()?;
    event
        .subject
        .strip_prefix("thread:")?
        .strip_prefix(thread)?
        .strip_prefix(':')
}

/// The leading closed token of a wake label (`checks-failed: lint`, `review by a`).
fn rule(text: &str) -> &str {
    text.split([' ', ':']).next().unwrap_or_default()
}

pub(super) fn category(event: &JournalEvent) -> Category {
    match event.kind.as_str() {
        "autonomous" => {
            if let Some(transition) = thread_transition(event) {
                return if relaunch(transition) {
                    Category::Relaunch
                } else if transition == "resolved" {
                    Category::Resolved
                } else {
                    Category::Unclassified
                };
            }
            let subject = event.subject.as_str();
            if subject.starts_with("proposal:") {
                for (suffix, category) in [
                    (":approved", Category::Approved),
                    (":rejected", Category::Rejected),
                    (":settled", Category::Settled),
                ] {
                    if subject.ends_with(suffix) {
                        return category;
                    }
                }
            }
            if subject.starts_with("question:") && subject.ends_with(":answered") {
                return Category::Answered;
            }
            Category::Unclassified
        }
        "question" => Category::Decision,
        "event" => match event.text.as_str() {
            "red" | "conflict" => Category::Failure,
            "approved" | "ready" => Category::Progress,
            _ => Category::Update,
        },
        _ => match rule(&event.text) {
            "checks-failed" | "turn-failed" => Category::Failure,
            "checks-passed" => Category::Progress,
            _ => Category::Update,
        },
    }
}

/// A thread slug when it is plainly one: no path, space or free text.
fn slug(slug: Option<&str>) -> Option<String> {
    let slug = slug?;
    let mut chars = slug.chars();
    (chars.next()?.is_ascii_alphanumeric()
        && slug.len() <= 80
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
    .then(|| slug.to_owned())
}

fn subject(epoch: &str, event: &JournalEvent) -> (SubjectKind, String, String) {
    let pseudonym =
        |kind: &str, id: &str| sha256_hex(&format!("{epoch}\n{kind}\n{id}"))[..12].to_owned();
    if let Some(thread) = event.thread.as_deref() {
        let key = pseudonym("thread", thread);
        let label = slug(event.slug.as_deref()).unwrap_or_else(|| format!("Fil {}", &key[..6]));
        return (SubjectKind::Thread, key, label);
    }
    let subject = event.subject.as_str();
    let entity = |prefix: &str, suffixes: &[&str]| {
        let rest = subject.strip_prefix(prefix)?;
        suffixes.iter().find_map(|s| rest.strip_suffix(s))
    };
    let autonomous = event.kind == "autonomous";
    let (kind, id, word) = if let Some(id) =
        entity("proposal:", &[":approved", ":rejected", ":settled"]).filter(|_| autonomous)
    {
        (SubjectKind::Proposal, id, "Proposition")
    } else if let Some(id) = entity("question:", &[":answered"]).filter(|_| autonomous) {
        (SubjectKind::Question, id, "Question")
    } else if event.kind == "question" {
        (SubjectKind::Question, subject, "Question")
    } else {
        (SubjectKind::Mission, subject, "Mission")
    };
    let key = pseudonym(word, id);
    let label = format!("{word} {}", &key[..6]);
    (kind, key, label)
}

fn count(n: i64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The recap of one interval. Never claims a repair: nothing recorded proves one.
pub(super) fn summary(gap: bool, c: &ReturnCounts) -> Option<String> {
    summarize(gap, c, 0)
}

fn summarize(gap: bool, c: &ReturnCounts, failures: i64) -> Option<String> {
    let others = c.autonomous - c.relaunches;
    let mut parts = Vec::new();
    if gap {
        parts.push("historique incomplet".to_owned());
    }
    if failures > 0 {
        parts.push(count(failures, "échec enregistré", "échecs enregistrés"));
    }
    if c.relaunches > 0 {
        parts.push(format!(
            "{}, résultat non vérifié",
            count(c.relaunches, "relance acceptée", "relances acceptées")
        ));
    }
    // Keep failures visible in a collapsed page without double-counting them as news.
    if failures > 0 {
        let rest = c.eligible() - c.relaunches - failures;
        if rest > 0 {
            parts.push(count(rest, "autre fait", "autres faits"));
        }
        return Some(format!(
            "Depuis ta dernière lecture, {}.",
            parts.join(" · ")
        ));
    }
    if others > 0 {
        parts.push(count(
            others,
            "action de Fleet enregistrée",
            "actions de Fleet enregistrées",
        ));
    }
    if c.questions > 0 {
        parts.push(format!(
            "{} sur les décisions",
            count(c.questions, "changement", "changements")
        ));
    }
    if c.updates > 0 {
        parts.push(format!(
            "{} de mission",
            count(c.updates, "nouvelle", "nouvelles")
        ));
    }
    (!parts.is_empty()).then(|| format!("Depuis ta dernière lecture, {}.", parts.join(" · ")))
}

/// The counted recap of the journal interval `(from, through]`, and whether its
/// history is incomplete.
pub(super) fn recap(
    db: &Storage,
    from: i64,
    through: i64,
    reset: bool,
    failures: i64,
) -> Result<(bool, Option<String>), StorageError> {
    let counts = db.changes_since(from, through)?;
    let gap = reset || counts.total < through - from;
    Ok((gap, summarize(gap, &counts, failures)))
}

/// Archived recaps from older daemons claimed repairs. Read them as unverified.
pub(super) fn archive(rows: Vec<Value>) -> Vec<Value> {
    rows.into_iter()
        .map(|mut row| {
            if let Some(text) = row["text"].as_str() {
                row["text"] = conservative(text).into();
            }
            row
        })
        .collect()
}

fn conservative(text: &str) -> String {
    const UNKNOWN: &str = "Activité passée, résultat non vérifié.";
    let Some(body) = text
        .strip_prefix("Depuis ta dernière lecture, ")
        .and_then(|s| s.strip_suffix('.'))
    else {
        return UNKNOWN.to_owned();
    };
    if text.len() > 600 {
        return UNKNOWN.to_owned();
    }
    let mut parts = Vec::new();
    for part in body.split(" · ").flat_map(|part| part.split(" et ")) {
        if part == "historique incomplet" {
            parts.push(part.to_owned());
            continue;
        }
        let Some((n, label)) = part.split_once(' ') else {
            return UNKNOWN.to_owned();
        };
        let Ok(n) = n.parse::<u64>() else {
            return UNKNOWN.to_owned();
        };
        match label {
            "souci réglé par Fleet" | "soucis réglés par Fleet" => parts.push(format!(
                "{n} {} de Fleet, résultat non vérifié",
                if n == 1 { "action" } else { "actions" }
            )),
            "échec enregistré"
            | "échecs enregistrés"
            | "autre fait"
            | "autres faits"
            | "relance acceptée, résultat non vérifié"
            | "relances acceptées, résultat non vérifié"
            | "action de Fleet enregistrée"
            | "actions de Fleet enregistrées"
            | "changement sur les décisions"
            | "changements sur les décisions"
            | "nouvelle de mission"
            | "nouvelles de mission" => parts.push(part.to_owned()),
            _ => return UNKNOWN.to_owned(),
        }
    }
    format!("Depuis ta dernière lecture, {}.", parts.join(" · "))
}

/// The first `PAGE_FACTS` facts after `from`. `through` is the last one shown
/// when more remain, else the requested cursor, so `Lu` covers only this page.
pub(super) fn page(
    db: &Storage,
    cursor: &ReadPoint,
    from: i64,
    reset: bool,
    full: &ReturnCounts,
) -> Result<Page, StorageError> {
    let mut events = Vec::new();
    db.return_facts(from, cursor.seq, |event| {
        events.push(event);
        events.len() <= PAGE_FACTS
    })?;
    let more = events.len() > PAGE_FACTS;
    events.truncate(PAGE_FACTS);
    let through = match events.last() {
        Some(last) if more => ReadPoint {
            epoch: cursor.epoch.clone(),
            seq: last.seq,
            witness: db.journal_witness(last.seq)?,
        },
        _ => cursor.clone(),
    };
    let mut failures = 0;
    let mut groups: Vec<Group> = Vec::new();
    for event in &events {
        let (kind, key, label) = subject(&cursor.epoch, event);
        let fact = Fact {
            seq: event.seq,
            at: event.at.clone(),
            category: category(event),
        };
        if fact.category == Category::Failure {
            failures += 1;
        }
        match groups.iter_mut().find(|g| g.key == key) {
            Some(group) => group.facts.push(fact),
            None => groups.push(Group {
                key,
                kind,
                label,
                actor: None,
                check: None,
                facts: vec![fact],
            }),
        }
    }
    let (gap, summary) = recap(db, from, through.seq, reset, failures)?;
    let value = json!({
        "version": 1,
        "from": from,
        "through": through,
        "hasMore": more,
        "gap": gap,
        "summary": summary,
        "shown": events.len(),
        "total": full.eligible(),
        "groups": groups,
    });
    Ok(Page {
        through,
        summary,
        value,
    })
}

#[cfg(test)]
mod tests {
    use super::super::resume;
    use super::*;
    use crate::database::open_storage;
    use rusqlite::{Connection, params};

    fn point(db: &Storage) -> ReadPoint {
        let seq = db.journal_window(None, None, 1).unwrap().newest;
        ReadPoint {
            epoch: db.journal_epoch().unwrap(),
            seq,
            witness: db.journal_witness(seq).unwrap(),
        }
    }

    fn through(value: &Value) -> ReadPoint {
        serde_json::from_value(value["page"]["through"].clone()).unwrap()
    }

    fn facts(value: &Value) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for group in value["page"]["groups"].as_array().unwrap() {
            for fact in group["facts"].as_array().unwrap() {
                out.push((
                    group["label"].as_str().unwrap().to_owned(),
                    fact["category"].as_str().unwrap().to_owned(),
                ));
            }
        }
        out
    }

    fn open() -> (tempfile::TempDir, Storage, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let db = open_storage(&path).unwrap();
        let raw = Connection::open(path).unwrap();
        (dir, db, raw)
    }

    fn thread(raw: &Connection, id: &str, slug: &str) {
        raw.execute(
            "INSERT INTO threads (id,project,slug,dir,task,state,created_by,created_at,updated_at)
             VALUES (?1,'api',?2,'/tmp','read','working','owner','2026','2026')",
            params![id, slug],
        )
        .unwrap();
    }

    fn row(raw: &Connection, kind: &str, thread: Option<&str>, subject: &str, text: &str) {
        raw.execute(
            "INSERT INTO journal(at,kind,thread,subject,text) VALUES ('2026-12-15T09:30:00Z',?1,?2,?3,?4)",
            params![kind, thread, subject, text],
        )
        .unwrap();
    }

    fn questions(raw: &Connection, n: i64) {
        raw.execute(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<?1)
             INSERT INTO journal(at,kind,subject,text)
             SELECT '2026-12-15T09:00:00Z','question','q'||i,'secret prose' FROM n",
            [n],
        )
        .unwrap();
    }

    #[test]
    fn relaunches_and_chief_decisions_are_never_called_repairs() {
        let (_dir, db, raw) = open();
        thread(&raw, "team:t1", "portail-ci");
        db.record_autonomous(
            "thread",
            "team:t1",
            "handover:wake:team:t1:handover:01A",
            Some("team:t1"),
            "Relance autonome du thread team:t1",
        )
        .unwrap();
        db.record_autonomous(
            "thread",
            "team:t1",
            "watchdog-recovery:k1",
            Some("team:t1"),
            "x",
        )
        .unwrap();
        db.record_autonomous("thread", "gone", "handover", Some("gone"), "legacy")
            .unwrap();
        db.record_autonomous(
            "proposal",
            "p:1",
            "approved",
            None,
            "Proposition p:1 approuvée",
        )
        .unwrap();
        db.record_autonomous("proposal", "p:1", "settled", None, "free outcome")
            .unwrap();
        db.record_autonomous("thread", "team:t1", "resolved", Some("team:t1"), "x")
            .unwrap();
        db.record_autonomous("ticket", "x", "moved", None, "unknown")
            .unwrap();
        row(
            &raw,
            "wake",
            Some("team:t1"),
            "team:t1:checks:01",
            "checks-failed: lint",
        );
        let read = resume(&db, point(&db), "chief", false, None, None).unwrap();
        assert_eq!(
            read["summary"],
            "Depuis ta dernière lecture, 3 relances acceptées, résultat non vérifié · 4 actions de Fleet enregistrées · 1 nouvelle de mission."
        );
        assert_eq!(
            read["page"]["summary"],
            "Depuis ta dernière lecture, 1 échec enregistré · 3 relances acceptées, résultat non vérifié · 4 autres faits."
        );
        assert_eq!(read["autonomous"], 7);
        let mut without_the_rows = read.clone();
        without_the_rows["moved"]["threads"].take();
        assert!(
            !without_the_rows.to_string().contains("team:t1"),
            "{without_the_rows}"
        );
        let text = read.to_string();
        for leaked in [
            "réglé",
            "verified",
            "Relance autonome",
            "p:1",
            "free outcome",
            "lint",
            "unknown",
        ] {
            assert!(!text.contains(leaked), "{leaked} leaked in {text}");
        }
        let labels: Vec<(String, String)> = facts(&read)
            .into_iter()
            .map(|(label, category)| (label.split(' ').next().unwrap().to_owned(), category))
            .collect();
        let expected = [
            ("portail-ci", "relaunch"),
            ("portail-ci", "relaunch"),
            ("portail-ci", "resolved"),
            ("portail-ci", "failure"),
            ("Fil", "relaunch"),
            ("Proposition", "approved"),
            ("Proposition", "settled"),
            ("Mission", "unclassified"),
        ];
        assert_eq!(
            labels,
            expected.map(|(l, c)| (l.to_owned(), c.to_owned())).to_vec()
        );
        let groups = read["page"]["groups"].as_array().unwrap();
        assert_eq!(groups.len(), 4, "one group per subject: {groups:?}");
        assert!(
            groups
                .iter()
                .all(|g| g["actor"].is_null() && g["check"].is_null())
        );
        assert_eq!(groups[1]["kind"], "thread");
        assert_eq!(groups[2]["kind"], "proposal");
        assert_eq!(groups[3]["kind"], "mission");
    }

    #[test]
    fn a_relaunch_is_classified_by_the_thread_column_not_a_colon_split() {
        let (_dir, db, raw) = open();
        thread(&raw, "a:b", "deux-points");
        db.record_autonomous(
            "thread",
            "a:b",
            "handover:wake:a:b:handover:1",
            Some("a:b"),
            "x",
        )
        .unwrap();
        db.record_autonomous("thread", "a:b", "handover:wake:", Some("a:b"), "x")
            .unwrap();
        db.record_autonomous("thread", "a", "b-other", Some("a:b"), "x")
            .unwrap();
        let read = resume(&db, point(&db), "feed", false, None, None).unwrap();
        let categories: Vec<String> = facts(&read).into_iter().map(|(_, c)| c).collect();
        assert_eq!(categories, ["relaunch", "unclassified", "unclassified"]);
        assert_eq!(
            read["summary"],
            "Depuis ta dernière lecture, 1 relance acceptée, résultat non vérifié · 2 actions de Fleet enregistrées."
        );
    }

    #[test]
    fn a_full_page_stops_at_the_twentieth_fact_and_lu_covers_only_that_prefix() {
        let (_dir, db, raw) = open();
        questions(&raw, 21);
        row(&raw, "session", None, "", "running");
        let cursor = point(&db);
        let read = resume(&db, cursor.clone(), "feed", false, None, None).unwrap();
        assert_eq!(
            read["summary"],
            "Depuis ta dernière lecture, 21 changements sur les décisions."
        );
        let page = &read["page"];
        assert_eq!(page["hasMore"], true);
        assert_eq!(page["shown"], 20);
        assert_eq!(page["total"], 21);
        assert_eq!(
            page["summary"],
            "Depuis ta dernière lecture, 20 changements sur les décisions."
        );
        let prefix = through(&read);
        assert_eq!(prefix.seq, 20);
        assert_eq!(prefix.witness, db.journal_witness(20).unwrap());
        assert!(!read.to_string().contains("secret prose"));

        for bad in [
            ReadPoint {
                witness: Some("x".into()),
                ..prefix.clone()
            },
            ReadPoint {
                seq: 19,
                witness: db.journal_witness(19).unwrap(),
                ..prefix.clone()
            },
            ReadPoint {
                epoch: "other".into(),
                ..prefix.clone()
            },
        ] {
            assert!(resume(&db, cursor.clone(), "feed", true, Some(0), Some(bad)).is_err());
        }
        assert!(
            resume(
                &db,
                cursor.clone(),
                "talk",
                true,
                Some(0),
                Some(prefix.clone())
            )
            .is_err()
        );
        assert!(db.read_point("feed").unwrap().is_none());
        assert!(db.read_point("talk").unwrap().is_none());

        let marked = resume(
            &db,
            cursor.clone(),
            "feed",
            true,
            Some(0),
            Some(prefix.clone()),
        )
        .unwrap();
        assert_eq!(db.read_point("feed").unwrap(), Some(prefix.clone()));
        assert_eq!(marked["archive"][0]["text"], page["summary"]);
        assert!(
            resume(
                &db,
                cursor.clone(),
                "feed",
                true,
                Some(0),
                Some(prefix.clone())
            )
            .is_err()
        );
        assert_eq!(db.read_point("feed").unwrap(), Some(prefix.clone()));

        questions(&raw, 1);
        let rest = resume(&db, cursor.clone(), "feed", false, None, None).unwrap();
        assert_eq!(rest["from"], 20);
        assert_eq!(rest["page"]["hasMore"], false);
        assert_eq!(rest["page"]["shown"], 1);
        assert_eq!(through(&rest), cursor);
        resume(
            &db,
            cursor.clone(),
            "feed",
            true,
            Some(20),
            Some(cursor.clone()),
        )
        .unwrap();
        assert_eq!(db.read_point("feed").unwrap(), Some(cursor.clone()));
        let late = resume(&db, point(&db), "feed", false, None, None).unwrap();
        assert_eq!(
            late["summary"],
            "Depuis ta dernière lecture, 1 changement sur les décisions."
        );
    }

    #[test]
    fn a_legacy_mark_still_acknowledges_the_whole_aggregate_beyond_twenty() {
        let (_dir, db, raw) = open();
        questions(&raw, 23);
        let cursor = point(&db);
        let read = resume(&db, cursor.clone(), "feed", false, None, None).unwrap();
        assert_eq!(
            read["summary"],
            "Depuis ta dernière lecture, 23 changements sur les décisions."
        );
        let marked = resume(&db, cursor.clone(), "feed", true, Some(0), None).unwrap();
        assert_eq!(marked["archive"][0]["text"], read["summary"]);
        assert_eq!(db.read_point("feed").unwrap(), Some(cursor.clone()));
        let after = resume(&db, cursor, "feed", false, None, None).unwrap();
        assert!(after["summary"].is_null());
        assert_eq!(after["page"]["shown"], 0);
    }

    #[test]
    fn a_pruned_history_is_named_and_a_reset_restarts_from_zero() {
        let (_dir, db, raw) = open();
        questions(&raw, 3);
        resume(&db, point(&db), "feed", true, Some(0), None).unwrap();
        questions(&raw, 2);
        raw.execute_batch("DELETE FROM journal WHERE seq=4")
            .unwrap();
        let read = resume(&db, point(&db), "feed", false, None, None).unwrap();
        assert_eq!(read["page"]["gap"], true);
        assert_eq!(
            read["page"]["summary"],
            "Depuis ta dernière lecture, historique incomplet · 1 changement sur les décisions."
        );
        raw.execute_batch("UPDATE journal_meta SET epoch='fresh'")
            .unwrap();
        let reset = resume(&db, point(&db), "feed", false, None, None).unwrap();
        assert_eq!(reset["from"], 0);
        assert_eq!(reset["page"]["gap"], true);
    }

    #[test]
    fn job_completion_does_not_attest_progress() {
        let (_dir, db, raw) = open();
        // An exit code of 1 produces the same journal label as an exit code of 0.
        row(&raw, "wake", None, "t:job:1", "job-done");
        row(&raw, "wake", None, "t:job:2", "job-done: exit 1");
        let read = resume(&db, point(&db), "feed", false, None, None).unwrap();
        let categories: Vec<String> = facts(&read).into_iter().map(|(_, c)| c).collect();
        assert_eq!(categories, ["update", "update"]);
    }

    #[test]
    fn independent_progress_and_failure_are_distinct_from_news() {
        let (_dir, db, raw) = open();
        for text in ["approved", "red", "thread"] {
            row(&raw, "event", None, "https://example.test/pr/1", text);
        }
        row(&raw, "wake", None, "k", "checks-passed");
        let read = resume(&db, point(&db), "feed", false, None, None).unwrap();
        let categories: Vec<String> = facts(&read).into_iter().map(|(_, c)| c).collect();
        assert_eq!(categories, ["progress", "failure", "update", "progress"]);
        assert_eq!(read["page"]["groups"].as_array().unwrap().len(), 2);
        assert!(!read.to_string().contains("example.test"));
    }

    #[test]
    fn the_read_request_accepts_an_optional_through_and_nothing_else() {
        use super::super::Request;
        let cursor = json!({"epoch":"e","seq":3,"witness":"w"});
        let read = |extra: Value| {
            let mut params = json!({"cursor":cursor,"space":"feed","mark":true,"from":0});
            params
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            serde_json::from_value::<Request>(json!({"method":"read","params":params}))
        };
        assert!(matches!(
            read(json!({})),
            Ok(Request::Read { through: None, .. })
        ));
        assert!(matches!(
            read(json!({"through":{"epoch":"e","seq":2,"witness":null}})),
            Ok(Request::Read {
                through: Some(ReadPoint { seq: 2, .. }),
                ..
            })
        ));
        assert!(read(json!({"page":2})).is_err());
    }

    #[test]
    fn archived_repair_wording_is_read_as_unverified() {
        assert_eq!(
            conservative(
                "Depuis ta dernière lecture, historique incomplet · 2 soucis réglés par Fleet · 1 nouvelle de mission."
            ),
            "Depuis ta dernière lecture, historique incomplet · 2 actions de Fleet, résultat non vérifié · 1 nouvelle de mission."
        );
        assert_eq!(
            conservative("Depuis ta dernière lecture, 1 souci réglé par Fleet."),
            "Depuis ta dernière lecture, 1 action de Fleet, résultat non vérifié."
        );
        let plain = "Depuis ta dernière lecture, 1 changement sur les décisions.";
        assert_eq!(
            conservative(
                "Depuis ta dernière lecture, historique incomplet et 1 changement sur les décisions et 2 nouvelles de mission."
            ),
            "Depuis ta dernière lecture, historique incomplet · 1 changement sur les décisions · 2 nouvelles de mission."
        );
        assert_eq!(
            conservative("Depuis ta dernière lecture, historique incomplet et texte libre."),
            "Activité passée, résultat non vérifié."
        );
        assert_eq!(conservative(plain), plain);
        assert_eq!(
            conservative("Tout est réglé"),
            "Activité passée, résultat non vérifié."
        );
    }

    #[test]
    fn slugs_with_paths_or_prose_fall_back_to_pseudonyms() {
        assert_eq!(slug(Some("portail-ci")).as_deref(), Some("portail-ci"));
        for bad in ["../etc", "/home/u", "deux mots", "", "-x"] {
            assert!(slug(Some(bad)).is_none(), "{bad}");
        }
    }
}
