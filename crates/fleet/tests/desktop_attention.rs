//! The private owner queue over the real storage schema, with a fixed clock.
#[path = "common/database.rs"]
mod database;

use database::open_storage;
use fleet::daemon::decisions::{index, read, register};
use fleet::daemon::desktop_attention::Attention;
use fleet::peer::caller::Caller;
use fleet::storage::db::Storage;
use fleet::time::iso_string;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

const NOW: i64 = 1_790_000_000_000;
const PATH: &str = "/Users/owner/private/customer.pem";

struct Rig {
    _dir: tempfile::TempDir,
    db: Storage,
    raw: Connection,
    clock: Rc<Cell<i64>>,
    queue: Attention,
}

fn attention(clock: &Rc<Cell<i64>>) -> Attention {
    let clock = Rc::clone(clock);
    Attention::with_clock(Box::new(move || clock.get()))
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fleet.sqlite");
    let db = open_storage(&path).unwrap();
    let raw = Connection::open(path).unwrap();
    raw.execute_batch("PRAGMA foreign_keys=OFF").unwrap();
    let clock = Rc::new(Cell::new(NOW));
    let queue = attention(&clock);
    let t = Rig {
        _dir: dir,
        db,
        raw,
        clock,
        queue,
    };
    t.thread("work", "working", None);
    t
}

impl Rig {
    fn thread(&self, id: &str, state: &str, parent: Option<&str>) {
        self.raw.execute("INSERT INTO threads (id,project,slug,dir,task,state,created_by,created_at,updated_at,parent) VALUES (?1,'portal',?1,?2,'task',?3,'owner','2026','2026',?4)", params![id, PATH, state, parent]).unwrap();
    }

    fn question(&self, id: &str, thread: &str, order: i64) {
        self.raw.execute("INSERT INTO questions (id,from_thread,project,chain,digest,text,options,status,created_at,escalated_at,escalation) VALUES (?1,?2,'portal',?2,?1,?3,'[]','open',?4,?4,?3)",
            params![id, thread, format!("Read {PATH}?"), iso_string(NOW - 10_000_000 + order)]).unwrap();
    }

    fn proposal(&self, id: &str, status: &str, expires: i64) {
        self.raw.execute("INSERT INTO proposals (id,agent,project,chain,digest,session_id,tool,args,summary,preconditions,status,created_at,expires_at,decider_at) VALUES (?1,'publisher','portal',?1,?1,'s','shell',?2,?3,'[]',?4,?5,?6,?5)",
            params![id, json!({"path":PATH}).to_string(), format!("Publish {PATH}"), status, iso_string(NOW - 1000), iso_string(expires)]).unwrap();
    }

    fn group(&self, request: &str, ids: &[&str], replaces: Option<&str>) -> String {
        let members: Vec<_> = ids
            .iter()
            .map(|id| {
                let q = self.db.question(id).unwrap().unwrap();
                json!({"id":id,"seen":fleet::daemon::shows::question_seen(&q),"mode":"text"})
            })
            .collect();
        let input = json!({"request":request,"title":format!("Open {PATH}"),"members":members,"replaces":replaces});
        let reply = register(&self.db, &Caller::Owner, Some(input)).unwrap();
        reply["id"].as_str().unwrap().to_owned()
    }

    fn call(&self, params: Value) -> Value {
        let reply = self.queue.call(&self.db, Some(params)).unwrap();
        assert!(!reply.to_string().contains("customer"), "{reply}");
        assert!(!reply.to_string().contains("/Users"), "{reply}");
        reply
    }

    fn epoch(&self) -> String {
        self.db.journal_epoch().unwrap()
    }

    fn first(&self) -> Value {
        let page = self.call(json!({"epoch":self.epoch()}));
        assert_eq!(page["state"], "page", "{page}");
        page
    }

    fn next(&self, page: &Value) -> Value {
        self.call(next(page))
    }

    fn activate(&self, page: &Value, row: &Value) -> Value {
        self.call(activate(page, row))
    }
}

fn next(page: &Value) -> Value {
    assert!(page["next"].is_string(), "{page}");
    json!({"epoch":page["epoch"],"instance":page["instance"],"cursor":page["next"]})
}

fn activate(page: &Value, row: &Value) -> Value {
    json!({"epoch":page["epoch"],"instance":page["instance"],"row":{"kind":row["kind"],"reference":row["reference"],"revision":row["revision"]}})
}

fn rows(page: &Value) -> &Vec<Value> {
    page["rows"].as_array().unwrap()
}

fn stale(reply: &Value) {
    assert_eq!(*reply, json!({"version":1,"state":"stale"}));
}

#[test]
fn the_request_after_the_first_hundred_is_reached_once_groups_collapse() {
    let t = rig();
    t.proposal("effect", "unknown", NOW - 1);
    for n in 0..106 {
        t.question(&format!("q{n:03}"), "work", n);
    }
    t.group("pair", &["q000", "q001", "q002"], None);
    t.proposal("late", "pending", NOW + 9000);
    t.proposal("soon", "pending", NOW + 8000);

    let first = t.first();
    assert_eq!(rows(&first).len(), 100);
    assert_eq!(
        first["totals"],
        json!({
            "unknown":{"total":1,"observed":1,"complete":true},
            "question":{"total":104,"observed":99,"complete":false},
            "proposal":{"total":2,"observed":0,"complete":false},
        })
    );
    assert_eq!(
        (&first["observed"], &first["omitted"]),
        (&json!(100), &json!(7))
    );
    assert_eq!(rows(&first)[0]["kind"], "unknown");
    assert_eq!(rows(&first)[0]["state"], "unknown");
    assert!(rows(&first)[0]["expires"].is_null());
    assert_eq!(rows(&first)[1]["members"], 3);

    let last = t.next(&first);
    assert_eq!(rows(&last).len(), 7);
    assert!(last["next"].is_null());
    assert_eq!(
        (&last["observed"], &last["omitted"]),
        (&json!(107), &json!(0))
    );
    for class in ["unknown", "question", "proposal"] {
        assert_eq!(last["totals"][class]["complete"], true);
    }
    let all: Vec<_> = rows(&first).iter().chain(rows(&last)).collect();
    let references: HashSet<_> = all.iter().map(|r| r["reference"].to_string()).collect();
    assert_eq!(references.len(), 107, "identical labels stay distinct");

    // Row 101 opens its own question, not the first one with the same label.
    let target = &rows(&last)[0];
    assert_eq!(target["subject"], rows(&first)[1]["subject"]);
    let open = t.activate(&last, target);
    assert_eq!(open["state"], "selected");
    assert_eq!(open["row"]["route"], "decision");
    assert_eq!(open["ids"], json!(["q101"]));
    let ids: Vec<_> = rows(&last)[5..]
        .iter()
        .map(|row| t.activate(&last, row)["ids"][0].clone())
        .collect();
    assert_eq!(ids, ["soon", "late"]);
}

#[test]
fn a_change_between_pages_is_stale_and_never_the_first_page() {
    let cases: &[(&str, &str)] = &[
        (
            "removal",
            "UPDATE questions SET status='withdrawn' WHERE id='q050'",
        ),
        (
            "revision",
            "UPDATE questions SET escalation='Other?' WHERE id='q110'",
        ),
        (
            "insertion",
            "INSERT INTO questions (id,from_thread,project,chain,digest,text,options,status,created_at,escalated_at) VALUES ('new','work','portal','work','new','x','[]','open','2099','2099')",
        ),
        (
            "order",
            "UPDATE questions SET created_at='2000' WHERE id='q110'",
        ),
        ("route", "UPDATE questions SET plan=1 WHERE id='q110'"),
        (
            "proposal",
            "UPDATE proposals SET status='approved' WHERE id='pending'",
        ),
    ];
    for (name, change) in cases {
        let t = rig();
        for n in 0..120 {
            t.question(&format!("q{n:03}"), "work", n);
        }
        t.proposal("pending", "pending", NOW + 500_000);
        let first = t.first();
        assert_eq!(rows(&t.next(&first)).len(), 21, "{name}: unchanged");
        t.raw.execute(change, []).unwrap();
        stale(&t.next(&first));
    }
    let t = rig();
    for n in 0..120 {
        t.question(&format!("q{n:03}"), "work", n);
    }
    let first = t.first();
    t.group("late", &["q110", "q111"], None);
    stale(&t.next(&first));
}

#[test]
fn a_pending_proposal_expires_without_a_write_and_an_unknown_effect_stays() {
    let t = rig();
    for n in 0..100 {
        t.question(&format!("q{n:03}"), "work", n);
    }
    t.proposal("effect", "unknown", NOW - 5000);
    t.proposal("gone", "pending", NOW);
    t.proposal("live", "pending", NOW + 1000);
    let first = t.first();
    assert_eq!(first["totals"]["proposal"]["total"], 1);
    assert_eq!(first["totals"]["unknown"]["total"], 1);
    let last = t.next(&first);
    let live = activate(&last, &rows(&last)[1]);
    assert_eq!(rows(&last)[1]["expires"], NOW + 1000);
    t.clock.set(NOW + 999);
    assert_eq!(t.call(live.clone())["ids"], json!(["live"]));
    t.clock.set(NOW + 1000);
    stale(&t.next(&first));
    stale(&t.call(live));
    let unchanged: i64 = t
        .raw
        .query_row(
            "SELECT count(*) FROM proposals WHERE status='pending'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(unchanged, 2, "reading never settles or expires");
}

#[test]
fn crossing_the_deadline_threshold_does_not_move_a_row_during_a_traversal() {
    let t = rig();
    t.thread("blocked", "blocked", None);
    for n in 0..110 {
        t.question(&format!("q{n:03}"), "work", n);
    }
    t.question("z-plain", "blocked", 500);
    t.thread("urgent", "blocked", None);
    t.question("z-due", "urgent", 600);
    t.raw.execute("INSERT INTO desktop_watches (conversation,thread,label,deadline,source,action,checked,success,state) VALUES ('global','urgent','l',?1,'s','a',1,0,'active')", [NOW + 3_660_000]).unwrap();
    let first = t.first();
    let reasons = |page: &Value| {
        rows(page)
            .iter()
            .take(3)
            .map(|r| r["reason"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(reasons(&first), ["blocked", "blocked", "escalated"]);
    assert_eq!(
        t.activate(&first, &rows(&first)[1])["ids"],
        json!(["z-due"])
    );
    let due = activate(&first, &rows(&first)[1]);
    t.clock.set(NOW + 60_000);
    assert_eq!(rows(&t.next(&first)).len(), 12);
    let open = t.call(due);
    assert_eq!(open["row"]["reason"], "deadline");
    assert_eq!(open["ids"], json!(["z-due"]));
    assert_eq!(reasons(&t.first()), ["deadline", "blocked", "escalated"]);
}

#[test]
fn a_traversal_lasts_two_minutes_from_its_first_page() {
    let t = rig();
    for n in 0..250 {
        t.question(&format!("q{n:03}"), "work", n);
    }
    let first = t.first();
    t.clock.set(NOW + 119_999);
    let second = t.next(&first);
    assert_eq!(second["at"], NOW);
    assert_eq!(rows(&t.next(&second)).len(), 50);
    t.clock.set(NOW + 120_000);
    stale(&t.next(&first));
    stale(&t.next(&second));
    t.clock.set(NOW - 1);
    stale(&t.next(&first));
    t.clock.set(NOW + 120_000);
    assert_eq!(t.first()["at"], NOW + 120_000);
}

#[test]
fn another_instance_or_epoch_never_accepts_a_cursor_or_reference() {
    let t = rig();
    for n in 0..120 {
        t.question(&format!("q{n:03}"), "work", n);
    }
    let first = t.first();
    let select = activate(&first, &rows(&first)[0]);
    let restarted = attention(&t.clock);
    let call = |params: Value| restarted.call(&t.db, Some(params)).unwrap();
    stale(&call(next(&first)));
    stale(&call(select.clone()));
    let fresh = call(json!({"epoch":t.epoch()}));
    assert_ne!(fresh["instance"], first["instance"]);
    assert_ne!(rows(&fresh)[0]["reference"], rows(&first)[0]["reference"]);
    let mut forged = next(&first);
    forged["instance"] = fresh["instance"].clone();
    assert!(restarted.call(&t.db, Some(forged)).is_err());
    let mut forged = select.clone();
    forged["instance"] = fresh["instance"].clone();
    stale(&call(forged));

    t.raw
        .execute("UPDATE journal_meta SET epoch='restored'", [])
        .unwrap();
    stale(&t.next(&first));
    stale(&t.call(select));
    stale(&t.call(json!({"epoch":first["epoch"]})));
}

#[test]
fn malformed_requests_are_refused_without_echoing_them() {
    let t = rig();
    for n in 0..120 {
        t.question(&format!("q{n:03}"), "work", n);
    }
    let first = t.first();
    let valid = next(&first);
    let cursor = first["next"].as_str().unwrap();
    let with = |base: &Value, key: &str, value: Value| {
        let mut v = base.clone();
        v[key] = value;
        v
    };
    let select = activate(&first, &rows(&first)[0]);
    let moved = cursor.replacen(".100.", ".105.", 1);
    assert_ne!(moved, cursor, "the position is authenticated, not hidden");
    for bad in [
        Value::Null,
        json!({}),
        json!({"epoch":1}),
        json!({"epoch":"x".repeat(200)}),
        json!({"epoch":t.epoch(),"instance":first["instance"]}),
        json!({"epoch":t.epoch(),"cursor":cursor}),
        with(&valid, "offset", json!(100)),
        with(&valid, "row", select["row"].clone()),
        with(&valid, "cursor", json!("100")),
        with(&valid, "cursor", json!(moved)),
        with(&valid, "cursor", json!(format!("{cursor}0"))),
        with(&valid, "cursor", json!("x".repeat(10_000))),
        with(&valid, "cursor", json!(PATH)),
        with(&valid, "instance", json!(PATH)),
        with(&select, "row", json!({"kind":"question"})),
        with(
            &select,
            "row",
            json!({"kind":"all","reference":select["row"]["reference"],"revision":select["row"]["revision"]}),
        ),
        with(
            &select,
            "row",
            json!({"kind":"question","reference":PATH,"revision":select["row"]["revision"]}),
        ),
    ] {
        let error = t
            .queue
            .call(&t.db, Some(bad.clone()))
            .expect_err(&bad.to_string());
        assert_eq!(error.message(), "invalid attention request");
    }
}

#[test]
fn activation_returns_the_exact_editor_revision_and_never_a_successor() {
    let t = rig();
    for n in 0..4 {
        t.question(&format!("q{n}"), "work", n);
    }
    let group = t.group("one", &["q0", "q1"], None);
    let first = t.first();
    let row = rows(&first)[0].clone();
    let open = t.activate(&first, &row);
    let detail = read(&t.db, Some(json!({"epoch":t.epoch(),"id":group}))).unwrap();
    assert_eq!(open["ids"], json!([group]));
    assert_eq!(open["editor"], detail["revision"]);
    assert_eq!(open["row"]["revision"], row["revision"]);
    let mut wrong = activate(&first, &row);
    wrong["row"]["kind"] = json!("proposal");
    stale(&t.call(wrong));
    let mut wrong = activate(&first, &row);
    wrong["row"]["revision"] = rows(&first)[1]["revision"].clone();
    stale(&t.call(wrong));

    t.raw
        .execute("UPDATE questions SET escalation='Other?' WHERE id='q1'", [])
        .unwrap();
    stale(&t.activate(&first, &row));
    t.group("two", &["q0", "q1"], Some(&group));
    stale(&t.activate(&first, &row));
}

/// The trigger that closes a changed group is removed, so only the read of
/// every member can notice. The public index still calls the group actionable.
#[test]
fn a_group_whose_second_member_changed_has_no_desktop_editor() {
    let t = rig();
    for n in 0..2 {
        t.question(&format!("q{n}"), "work", n);
    }
    let group = t.group("one", &["q0", "q1"], None);
    t.raw
        .execute_batch(
            "DROP TRIGGER decision_changed;UPDATE questions SET escalation='Other?' WHERE id='q1'",
        )
        .unwrap();
    assert_eq!(index(&t.db, NOW).unwrap()["items"][0]["actionable"], true);
    let detail = read(&t.db, Some(json!({"epoch":t.epoch(),"id":group}))).unwrap();
    assert_eq!(detail["state"], "conflict");
    let first = t.first();
    assert_eq!(rows(&first).len(), 1);
    let row = &rows(&first)[0];
    assert_eq!(row["route"], "ownerTerminal");
    let open = t.activate(&first, row);
    assert_eq!(open["ids"], json!(["q0", "q1"]));
    assert!(open["editor"].is_null());
}

#[test]
fn unsupported_questions_and_unsafe_labels_keep_only_the_terminal_route() {
    let t = rig();
    t.question("plan", "work", 0);
    t.raw
        .execute("UPDATE questions SET plan=1 WHERE id='plan'", [])
        .unwrap();
    t.question("agent", "work", 1);
    t.raw
        .execute("UPDATE questions SET from_thread=NULL,from_agent='/Users/owner/customer' WHERE id='agent'", [])
        .unwrap();
    t.question("moved", "work", 2);
    t.raw
        .execute("UPDATE questions SET chain='other' WHERE id='moved'", [])
        .unwrap();
    let first = t.first();
    assert_eq!(rows(&first).len(), 3);
    for row in rows(&first) {
        assert_eq!(row["route"], "ownerTerminal");
        assert!(t.activate(&first, row)["editor"].is_null());
    }
    assert_eq!(rows(&first)[0]["subject"], "work");
    assert!(rows(&first)[1]["subject"].is_null());
    assert_eq!(rows(&first)[1]["project"], "portal");

    t.raw
        .execute("UPDATE questions SET project=?1 WHERE id='agent'", [PATH])
        .unwrap();
    t.proposal("path", "unknown", NOW - 1);
    t.raw
        .execute("UPDATE proposals SET project=?1,agent=?1", [PATH])
        .unwrap();
    let first = t.first();
    for row in [&rows(&first)[0], &rows(&first)[2]] {
        assert!(row["project"].is_null() && row["subject"].is_null());
    }
}

#[test]
fn a_proposal_still_waiting_for_its_decider_is_not_the_owners() {
    let t = rig();
    for (id, status) in [("early", "pending"), ("started", "unknown")] {
        t.proposal(id, status, NOW + 1000);
    }
    assert_eq!(t.first()["observed"], 2);
    t.raw
        .execute("UPDATE proposals SET decider_at=NULL", [])
        .unwrap();
    assert_eq!(t.first()["observed"], 0);
}

#[test]
fn reading_the_queue_changes_nothing_in_storage() {
    let t = rig();
    for n in 0..120 {
        t.question(&format!("q{n:03}"), "work", n);
    }
    t.proposal("expired", "pending", NOW - 1);
    t.proposal("effect", "unknown", NOW - 1);
    let version = || {
        t.raw
            .query_row("PRAGMA data_version", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    let before = version();
    let first = t.first();
    t.next(&first);
    t.activate(&first, &rows(&first)[0]);
    t.activate(&first, &rows(&first)[1]);
    stale(&t.call(json!({"epoch":"other"})));
    assert_eq!(version(), before);
}
