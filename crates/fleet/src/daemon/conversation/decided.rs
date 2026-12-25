//! What was decided for the owner, and what the owner answered, in the words
//! both sides read. Only the owner's terminal and app get these two lists.
use crate::board::json::clean_lines;
use crate::storage::db::{QuestionFrom, QuestionRecord, Storage, StorageError};
use crate::time::iso_string;
use serde::Serialize;
use serde_json::{Value, json};

/// The most characters a text keeps.
const TEXT_CHARS: usize = 2000;

/// The most answers of the owner a page holds, the newest ones. The app says when a
/// page is full. It draws them all, and more would slow down what the owner types.
const PAGE_ANSWERS: i64 = 200;

/// A question and its answer. `thread` and `asker` are null when no agent
/// asked, `asker` alone when Fleet deleted the agent since.
#[derive(Serialize)]
struct Answered {
    id: String,
    at: String,
    thread: Option<String>,
    asker: Option<String>,
    question: String,
    answer: String,
}

/// An answer of the owner. `decision` is what it was sent with, by the id in its
/// receipt, or its own id when it was answered alone. Its time does not say it: two
/// decisions can have the same one. `state` is what became of it, in the words of
/// its receipt, or null when no agent waits for it.
#[derive(Serialize)]
struct Given {
    #[serde(flatten)]
    answered: Answered,
    decision: String,
    state: Option<String>,
}

/// Who answered for the owner.
#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Author {
    Chief,
    Coordinator,
    Specialist,
}

#[derive(Serialize)]
struct Item {
    #[serde(flatten)]
    answered: Answered,
    by: Author,
    why: Option<String>,
}

/// A text the owner reads, clean and not longer than its limit.
fn cut(text: &str) -> String {
    let text = clean_lines(text);
    match text.char_indices().nth(TEXT_CHARS) {
        None => text,
        Some(_) => {
            let kept: String = text.chars().take(TEXT_CHARS - 1).collect();
            format!("{kept}…")
        }
    }
}

fn thread_of(question: &QuestionRecord) -> Option<&str> {
    match &question.from {
        QuestionFrom::Thread(id) => Some(id),
        QuestionFrom::Agent(_) => None,
    }
}

/// The title of a choice is its first line. The next ones explain it, and the
/// owner read them before they chose.
fn title(label: &str) -> &str {
    label.lines().next().unwrap_or_default()
}

/// Several choices are stored as text: one `[key] label` each, then the text
/// added. The owner chose by the titles, so the keys go.
fn without_keys(question: &QuestionRecord, text: &str) -> String {
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some((label, after)) = question.options.iter().find_map(|option| {
        let after = rest
            .strip_prefix(&format!("[{}] ", option.key))?
            .strip_prefix(&option.label)?;
        let after = after
            .strip_prefix('\n')
            .or(after.is_empty().then_some(after))?;
        Some((option.label.as_str(), after))
    }) {
        parts.push(title(label));
        rest = after;
    }
    if !rest.is_empty() {
        parts.push(rest);
    }
    parts.join("\n")
}

/// The questions with the agents that asked them, in one read. `told` gives
/// what the owner reads of an answer and of the text beside it.
fn read_back<T>(
    db: &Storage,
    questions: Vec<QuestionRecord>,
    told: impl Fn(&QuestionRecord, Answered, Option<String>) -> T,
) -> Result<Vec<T>, StorageError> {
    let ids: Vec<&str> = questions.iter().filter_map(thread_of).collect();
    let threads = db.threads_by_id(&ids)?;
    Ok(questions
        .iter()
        .filter_map(|question| {
            let (answer, beside) = question.answer_words()?;
            let asker = match &question.from {
                QuestionFrom::Thread(id) => threads.get(id).map(|thread| thread.slug.clone()),
                QuestionFrom::Agent(name) => Some(name.clone()).filter(|name| !name.is_empty()),
            };
            let answered = Answered {
                id: question.id.clone(),
                at: question.answer.as_ref()?.at.clone(),
                thread: thread_of(question).map(Into::into),
                asker,
                question: cut(question.escalation.as_ref().unwrap_or(&question.text)),
                answer,
            };
            Some(told(question, answered, beside))
        })
        .collect())
}

/// The questions of agents answered for the owner in the journal interval
/// `(from, through]`, and how many proposals the Chief sorted in it.
pub(super) fn decided(db: &Storage, from: i64, through: i64) -> Result<Value, StorageError> {
    let questions = db.decided_between(from, through)?;
    let items = read_back(db, questions, |question, mut answered, why| {
        answered.answer = cut(&answered.answer);
        Item {
            answered,
            by: match question.answered_by.as_deref() {
                Some("interlocutor") => Author::Chief,
                Some(by) if by.starts_with("thread:") => Author::Coordinator,
                _ => Author::Specialist,
            },
            why: why.as_deref().map(cut),
        }
    })?;
    Ok(json!({ "proposals": db.proposals_sorted(from, through)?, "items": items }))
}

/// What the owner answered to agents from `from` and before `until`, in
/// milliseconds, the newest ones. A page goes from its first turn to the first
/// one of the next page, so an answer is on one page only.
pub(super) fn answers(
    db: &Storage,
    from: Option<i64>,
    until: Option<i64>,
) -> Result<Value, StorageError> {
    let (from, until) = (from.map(iso_string), until.map(iso_string));
    let questions = db.owner_answers(from.as_deref(), until.as_deref(), PAGE_ANSWERS)?;
    let ids: Vec<&str> = questions.iter().map(|q| q.id.as_str()).collect();
    let states = db.deliveries(&ids)?;
    let decisions = db.answered_with(&ids)?;
    let answers = read_back(db, questions, |question, mut answered, added| {
        let given = &answered.answer;
        let chosen = question.options.iter().any(|option| option.label == *given);
        let mut words = if chosen {
            title(given).to_owned()
        } else {
            without_keys(question, given)
        };
        if let Some(added) = added {
            words = format!("{words}\n{added}");
        }
        answered.answer = cut(&words);
        Given {
            answered,
            decision: decisions.get(&question.id).unwrap_or(&question.id).clone(),
            state: states.get(&question.id).cloned(),
        }
    })?;
    Ok(json!(answers))
}

#[cfg(test)]
mod tests {
    use super::super::{page, resume};
    use crate::config::schema::FleetSpec;
    use crate::daemon::asks::{AsksOptions, create_asks};
    use crate::daemon::{decisions, exchange::INTERLOCUTOR, shows::question_seen};
    use crate::peer::caller::Caller;
    use crate::storage::db::{
        NewQuestion, NewTurn, QuestionAnswer, QuestionFrom, QuestionOption, ReadPoint, Storage,
    };
    use crate::time::{iso_string, parse_ms};
    use rusqlite::{Connection, params};
    use serde_json::{Value, json};
    use std::rc::Rc;

    /// This many minutes after eight.
    fn at(minute: i64) -> String {
        iso_string(parse_ms("2026-12-24T08:00:00.000Z").unwrap() + minute * 60_000)
    }

    fn open() -> (tempfile::TempDir, Storage, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let db = Storage::open(&path).unwrap();
        let raw = Connection::open(path).unwrap();
        for (id, slug) in [("t1", "export-csv"), ("t2", "keyboard")] {
            raw.execute(
                "INSERT INTO threads (id,project,slug,dir,task,state,created_by,created_at,updated_at)
                 VALUES (?1,'demo',?2,'/tmp','read','working','owner','2026','2026')",
                params![id, slug],
            )
            .unwrap();
        }
        (dir, db, raw)
    }

    fn question(id: &str, from: QuestionFrom, chain: &str) -> NewQuestion {
        NewQuestion {
            id: id.into(),
            from,
            project: Some("demo".into()),
            chain: chain.into(),
            digest: id.into(),
            session_id: None,
            text: format!("Question {id} ?"),
            options: [("a", "Une virgule"), ("b", "Un point-virgule")]
                .map(|(key, label)| QuestionOption {
                    key: key.into(),
                    label: label.into(),
                })
                .into(),
            created_at: at(0),
        }
    }

    fn ask(db: &Storage, id: &str, from: QuestionFrom, chain: &str) {
        db.record_question(&question(id, from, chain)).unwrap();
    }

    /// Hands an open question to the owner, rephrased.
    fn escalate(db: &Storage, id: &str, text: &str) {
        assert!(db.escalate_question(id, text, None, &at(0)).unwrap());
    }

    /// The question of agent `t1`, asked then answered.
    fn answer(
        db: &Storage,
        id: &str,
        by: &str,
        minute: i64,
        key: Option<&str>,
        text: Option<&str>,
    ) {
        ask(db, id, QuestionFrom::Thread("t1".into()), "t1");
        given(db, id, by, minute, key, text);
    }

    fn given(db: &Storage, id: &str, by: &str, minute: i64, key: Option<&str>, text: Option<&str>) {
        let answer = QuestionAnswer {
            key: key.map(Into::into),
            text: text.map(Into::into),
            at: at(minute),
        };
        assert!(db.answer_question_by(id, &answer, by).unwrap());
    }

    fn point(db: &Storage) -> ReadPoint {
        let seq = db.journal_window(None, None, 1).unwrap().newest;
        ReadPoint {
            epoch: db.journal_epoch().unwrap(),
            seq,
            witness: db.journal_witness(seq).unwrap(),
        }
    }

    fn read(db: &Storage) -> Value {
        resume(db, point(db), "chief", false, None, None).unwrap()
    }

    fn ids(items: &Value) -> Vec<&str> {
        let items = items.as_array().unwrap();
        items.iter().map(|x| x["id"].as_str().unwrap()).collect()
    }

    fn states(items: &Value) -> Vec<Value> {
        let items = items.as_array().unwrap();
        items.iter().map(|x| x["state"].clone()).collect()
    }

    fn turn(db: &Storage, seq: i64, minute: i64) {
        db.start_turn(NewTurn {
            operation: &format!("op{seq}"),
            conversation: "global",
            previous: seq - 1,
            message: "Où en est l'export ?",
            recipient: "chief",
            at: parse_ms(&at(minute)).unwrap(),
            profile: None,
        })
        .unwrap();
        db.end_turn(&format!("op{seq}"), Some("Bientôt."), None)
            .unwrap();
    }

    /// One decision of these questions, in this order.
    fn grouped(db: &Storage, ids: &[&str], how: Value) -> Value {
        let member = |id: &&str| {
            let mut member = how.clone();
            member["id"] = json!(id);
            member["seen"] = json!(question_seen(&db.question(id).unwrap().unwrap()));
            member
        };
        let members: Vec<Value> = ids.iter().map(member).collect();
        let group = json!({ "request": ids.join(" "), "title": "Export", "members": members });
        decisions::register(db, &Caller::Owner, Some(group)).unwrap()["id"].take()
    }

    /// The owner's answers to a decision, sent from the app, and their receipt.
    fn sent(db: &Storage, decision: &Value, answers: Value) -> Value {
        let mut input = json!({ "epoch": db.journal_epoch().unwrap(), "id": decision });
        let shown = decisions::read(db, Some(input.clone())).unwrap();
        input["revision"] = shown["revision"].clone();
        input["operation"] = json!(format!("op-{}", decision.as_str().unwrap()));
        input["answers"] = answers;
        decisions::submit(db, Some(input), |_, _| Ok(())).unwrap()
    }

    fn answers(db: &Storage, before: Option<i64>) -> Value {
        page(db, &[], "global", before, 0, true).unwrap()["answers"].take()
    }

    #[test]
    fn a_decision_has_its_question_its_answer_its_reason_and_its_author() {
        let (_dir, db, _raw) = open();
        answer(
            &db,
            "q1",
            "interlocutor",
            1,
            Some("b"),
            Some("Les tableurs français l'ouvrent."),
        );
        answer(&db, "q2", "thread:t9", 2, Some("a"), None);
        answer(&db, "q3", "specialist:ops", 3, None, Some("Les deux."));
        ask(&db, "q4", QuestionFrom::Thread("t2".into()), "t2");
        escalate(&db, "q4", "Échap ferme ?");
        given(&db, "q4", "interlocutor", 4, None, Some("Oui."));
        ask(&db, "q5", QuestionFrom::Agent("triage".into()), "triage");
        given(&db, "q5", "interlocutor", 5, Some("a"), None);
        let mut value = read(&db);
        assert_eq!(value["decided"]["proposals"], 0);
        assert_eq!(
            value["decided"]["items"].take(),
            json!([
                { "id": "q1", "at": at(1), "by": "chief", "thread": "t1", "asker": "export-csv",
                  "question": "Question q1 ?", "answer": "Un point-virgule", "why": "Les tableurs français l'ouvrent." },
                { "id": "q2", "at": at(2), "by": "coordinator", "thread": "t1", "asker": "export-csv",
                  "question": "Question q2 ?", "answer": "Une virgule", "why": null },
                { "id": "q3", "at": at(3), "by": "specialist", "thread": "t1", "asker": "export-csv",
                  "question": "Question q3 ?", "answer": "Les deux.", "why": null },
                { "id": "q4", "at": at(4), "by": "chief", "thread": "t2", "asker": "keyboard",
                  "question": "Échap ferme ?", "answer": "Oui.", "why": null },
                { "id": "q5", "at": at(5), "by": "chief", "thread": null, "asker": "triage",
                  "question": "Question q5 ?", "answer": "Une virgule", "why": null },
            ])
        );
    }

    #[test]
    fn the_reason_that_the_chief_sends_with_an_option_reaches_the_owner() {
        let (_dir, db, _raw) = open();
        let db = Rc::new(db);
        ask(&db, "q1", QuestionFrom::Thread("t1".into()), "t1");
        let (run, _) = db.begin_run(1).unwrap();
        db.begin_session(
            "chief",
            run.id,
            "claude",
            None,
            Some(INTERLOCUTOR),
            None,
            None,
        )
        .unwrap();
        let fleet = FleetSpec {
            timezone: "Europe/Paris".into(),
            agents: vec![],
            projects: vec![].into(),
        };
        create_asks(AsksOptions::new(Rc::clone(&db), fleet))
            .answer_by(
                &Caller::Session {
                    session_id: "chief".into(),
                },
                Some(
                    &json!({ "id": "q1", "key": "b", "text": "Les tableurs français l'ouvrent." }),
                ),
            )
            .unwrap();
        let item = &read(&db)["decided"]["items"][0];
        assert_eq!(item["by"], "chief");
        assert_eq!(item["answer"], "Un point-virgule");
        assert_eq!(item["why"], "Les tableurs français l'ouvrent.");
    }

    /// What Fleet asks itself, by the chains of these questions.
    const OWN: [&str; 7] = [
        "ladder",
        "report",
        "done",
        "followup",
        "watchdog",
        "failed-group",
        "breaker:rotated",
    ];

    /// One question of each chain of Fleet, all answered by `by`.
    fn own_checks(db: &Storage, by: &str) {
        for (n, chain) in OWN.iter().enumerate() {
            let id = format!("{by}{n}");
            ask(db, &id, QuestionFrom::Thread("t1".into()), chain);
            given(db, &id, by, 1, Some("a"), None);
        }
    }

    #[test]
    fn a_check_of_fleet_an_open_question_and_an_answer_of_the_owner_are_not_decisions() {
        let (_dir, db, _raw) = open();
        own_checks(&db, "interlocutor");
        ask(&db, "open", QuestionFrom::Thread("t1".into()), "t1");
        answer(&db, "mine", "owner", 2, Some("a"), None);
        db.record_autonomous(
            "question",
            "interlocutor1",
            "answered",
            None,
            "Question réglée par Fleet",
        )
        .unwrap();
        let value = read(&db);
        assert_eq!(value["page"]["hasMore"], false);
        assert_eq!(value["decided"], json!({ "proposals": 0, "items": [] }));
    }

    #[test]
    fn a_check_of_fleet_the_owner_answered_is_not_an_exchange_but_a_go_is() {
        let (_dir, db, _raw) = open();
        own_checks(&db, "owner");
        answer(&db, "mine", "owner", 2, Some("a"), None);
        for (minute, chain, from) in [
            (3, "relay:go:1", QuestionFrom::Thread("t1".into())),
            (4, "ticket:X-1", QuestionFrom::Agent("triage".into())),
        ] {
            ask(&db, chain, from, chain);
            given(&db, chain, "owner", minute, Some("a"), None);
        }
        let list = answers(&db, None);
        assert_eq!(ids(&list), ["mine", "relay:go:1", "ticket:X-1"]);
        assert_eq!(
            states(&list),
            [json!("pending"), Value::Null, Value::Null],
            "Fleet acts on a go, no agent waits for its words"
        );
    }

    #[test]
    fn what_became_of_an_answer_is_told_in_the_words_of_its_receipt() {
        let (_dir, db, raw) = open();
        raw.execute("UPDATE threads SET parent = 't1' WHERE id = 't2'", [])
            .unwrap();
        answer(&db, "terminal", "owner", 1, Some("a"), None);
        for (id, thread) in [("q1", "t2"), ("q2", "t1"), ("q3", "t2")] {
            ask(&db, id, QuestionFrom::Thread(thread.into()), thread);
            escalate(&db, id, "Quel séparateur ?");
        }
        let group = grouped(&db, &["q1", "q2", "q3"], json!({ "mode": "single" }));
        let keys = ["q1", "q2", "q3"].map(|id| json!({ "id": id, "keys": ["a"] }));
        let operation = sent(&db, &group, json!(keys))["operation"].take();
        let told = |t1: &str, t2: &str, why: &str| {
            let input = json!({ "epoch": db.journal_epoch().unwrap(), "operation": operation });
            let receipt = decisions::read(&db, Some(input)).unwrap();
            assert_eq!(states(&receipt["recipients"]), [t1, t2], "{why}");
            let list = answers(&db, None);
            assert_eq!(ids(&list), ["terminal", "q1", "q2", "q3"]);
            assert_eq!(states(&list), [t1, t2, t1, t2], "{why}");
        };
        told("pending", "pending", "both agents have still to read them");
        db.mark_delivered("q1").unwrap();
        told(
            "pending",
            "delivered",
            "one delivery takes the answers of an agent",
        );
        raw.execute("UPDATE threads SET state = 'resolved'", [])
            .unwrap();
        told("unreachable", "delivered", "the subject is over");
        raw.execute("DELETE FROM threads", []).unwrap();
        told("unreachable", "delivered", "Fleet deleted the agents since");
    }

    #[test]
    fn answers_sent_at_once_keep_the_order_the_owner_read_the_questions_in() {
        let (_dir, db, _raw) = open();
        for id in ["q1", "q2", "q3", "q4"] {
            ask(&db, id, QuestionFrom::Thread("t1".into()), "t1");
            escalate(&db, id, "Quel séparateur ?");
        }
        let order = ["q3", "q1", "q4", "q2"];
        let group = grouped(&db, &order, json!({ "mode": "single" }));
        let input = json!({ "epoch": db.journal_epoch().unwrap(), "id": group });
        let shown = decisions::read(&db, Some(input)).unwrap();
        assert_eq!(ids(&shown["questions"]), order);
        let keys = order.map(|id| json!({ "id": id, "keys": ["a"] }));
        sent(&db, &group, json!(keys));
        assert_eq!(ids(&answers(&db, None)), order);
    }

    #[test]
    fn an_answer_names_the_decision_it_was_sent_with_even_when_two_have_one_time() {
        let (_dir, db, _raw) = open();
        for id in ["q1", "q2", "q3", "q4", "q5"] {
            ask(&db, id, QuestionFrom::Thread("t1".into()), "t1");
            escalate(&db, id, "Quel séparateur ?");
        }
        let single = json!({ "mode": "single" });
        let linked = grouped(&db, &["q2", "q3"], single.clone());
        grouped(&db, &["q4", "q5"], single);
        let key = |id: &str| json!({ "id": id, "keys": ["a"] });
        sent(&db, &json!("q1"), json!([key("q1")]));
        let receipt = sent(&db, &linked, json!([key("q2"), key("q3")]));
        let in_a_terminal = QuestionAnswer {
            key: Some("a".into()),
            text: None,
            at: receipt["committed"].as_str().unwrap().into(),
        };
        assert!(
            db.answer_question_by("q4", &in_a_terminal, "owner")
                .unwrap()
        );
        let list = answers(&db, None);
        assert_eq!(ids(&list), ["q1", "q2", "q3", "q4"]);
        assert_eq!(list[2]["at"], list[3]["at"]);
        let decisions = [0, 1, 2, 3].map(|i| list[i]["decision"].clone());
        assert_eq!(
            decisions,
            [json!("q1"), linked.clone(), linked, json!("q4")],
            "a terminal answers one question of a decision alone"
        );
    }

    #[test]
    fn a_decision_is_told_with_what_moved_until_a_mark_covers_it() {
        let (_dir, db, _raw) = open();
        for n in 10..23 {
            answer(&db, &format!("q{n}"), "interlocutor", n, Some("a"), None);
        }
        let first = read(&db);
        assert_eq!(first["page"]["hasMore"], true);
        assert_eq!(
            ids(&first["decided"]["items"]),
            (10..23).map(|n| format!("q{n}")).collect::<Vec<_>>()
        );
        let end: ReadPoint = serde_json::from_value(first["page"]["through"].clone()).unwrap();
        let cursor = point(&db);
        let marked = resume(&db, cursor, "chief", true, Some(0), Some(end)).unwrap();
        assert_eq!(marked["decided"], first["decided"]);
        assert_eq!(
            ids(&read(&db)["decided"]["items"]),
            ["q20", "q21", "q22"],
            "an older app marked the end of its page, twenty facts, two for each"
        );
        resume(
            &db,
            point(&db),
            "chief",
            true,
            read(&db)["from"].as_i64(),
            None,
        )
        .unwrap();
        assert_eq!(read(&db)["decided"], json!({ "proposals": 0, "items": [] }));
    }

    #[test]
    fn a_later_answer_waits_for_the_next_reading() {
        let (_dir, db, _raw) = open();
        answer(&db, "q1", "interlocutor", 1, Some("a"), None);
        let cursor = point(&db);
        answer(&db, "q2", "interlocutor", 2, Some("a"), None);
        let value = resume(&db, cursor, "chief", false, None, None).unwrap();
        assert_eq!(ids(&value["decided"]["items"]), ["q1"]);
    }

    #[test]
    fn only_the_space_of_the_chief_has_the_decisions() {
        let (_dir, db, _raw) = open();
        answer(&db, "q1", "interlocutor", 1, Some("a"), None);
        for space in ["talk", "fleet", "reviews", "personal"] {
            let value = resume(&db, point(&db), space, false, None, None).unwrap();
            assert!(value.get("decided").is_none(), "{space}: {value}");
        }
    }

    #[test]
    fn a_proposal_the_chief_sorted_is_counted_once() {
        let (_dir, db, raw) = open();
        let sorted = |id: &str, transition: &str| {
            db.record_autonomous("proposal", id, transition, None, "Proposition")
                .unwrap();
        };
        sorted("read", "approved");
        resume(&db, point(&db), "chief", true, Some(0), None).unwrap();
        for (id, transition) in [("p1", "approved"), ("p1", "settled"), ("p2", "rejected")] {
            sorted(id, transition);
        }
        db.record_autonomous(
            "thread",
            "t1",
            "resolved",
            Some("t1"),
            "Thread résolu par Fleet",
        )
        .unwrap();
        raw.execute(
            "INSERT INTO journal(at,kind,subject,text) VALUES ('2026','proposal','proposal:p3:approved','approved')",
            [],
        )
        .unwrap();
        let cursor = point(&db);
        sorted("later", "approved");
        let value = resume(&db, cursor, "chief", false, None, None).unwrap();
        assert_eq!(value["decided"], json!({ "proposals": 2, "items": [] }));
    }

    #[test]
    fn a_text_is_clean_and_stops_at_its_limit() {
        let (_dir, db, _raw) = open();
        let mut whole = question("q1", QuestionFrom::Thread("t1".into()), "t1");
        whole.text = "é".repeat(2000);
        db.record_question(&whole).unwrap();
        let long = "é".repeat(2001);
        given(&db, "q1", "interlocutor", 1, Some("a"), Some(&long));
        answer(
            &db,
            "q2",
            "owner",
            2,
            None,
            Some("Un\tseul \u{202E}champ.\r\n\u{7}Deux lignes."),
        );
        let value = read(&db);
        let item = &value["decided"]["items"][0];
        assert_eq!(item["question"], whole.text);
        assert_eq!(item["why"], format!("{}…", "é".repeat(1999)));
        assert_eq!(
            answers(&db, None)[0]["answer"],
            "Un seul champ.\nDeux lignes."
        );
    }

    #[test]
    fn an_answer_from_the_app_reads_like_one_from_a_terminal() {
        let (_dir, db, _raw) = open();
        for id in ["app", "terminal"] {
            ask(&db, id, QuestionFrom::Thread("t1".into()), "t1");
            escalate(&db, id, "Quel séparateur ?");
        }
        let text = Some("Avec un en-tête.");
        let receipt = sent(
            &db,
            &json!("app"),
            json!([{ "id": "app", "keys": ["b"], "text": text }]),
        );
        given(&db, "terminal", "owner", 1, Some("b"), text);
        let mut list = answers(&db, None);
        assert_eq!(ids(&list), ["terminal", "app"]);
        assert_eq!(list[1]["answer"], "Un point-virgule\nAvec un en-tête.");
        assert_eq!(list[1]["at"], receipt["committed"]);
        for field in ["id", "at", "decision"] {
            list[0][field].take();
            list[1][field].take();
        }
        assert_eq!(list[0], list[1]);
    }

    #[test]
    fn an_answer_of_the_owner_is_on_one_page_at_its_time() {
        let (_dir, db, _raw) = open();
        for seq in 1..=22 {
            turn(&db, seq, 9 + seq);
        }
        answer(&db, "before", "owner", 5, Some("a"), None);
        answer(&db, "older", "owner", 11, Some("a"), None);
        answer(&db, "edge", "owner", 12, Some("a"), None);
        answer(&db, "between", "owner", 20, Some("a"), None);
        answer(&db, "last", "owner", 50, Some("a"), None);
        answer(&db, "chief", "interlocutor", 21, Some("a"), None);
        let newest = page(&db, &[], "global", None, 0, true).unwrap();
        let first = &newest["turns"][0];
        assert_eq!((&first["seq"], &newest["more"]), (&json!(3), &json!(true)));
        assert_eq!(iso_string(first["sent"].as_i64().unwrap()), at(12));
        assert_eq!(ids(&newest["answers"]), ["edge", "between", "last"]);
        assert_eq!(ids(&answers(&db, Some(3))), ["before", "older"]);
        assert_eq!(
            newest["answers"][0],
            json!({ "id": "edge", "at": at(12), "decision": "edge", "thread": "t1", "asker": "export-csv",
                    "question": "Question edge ?", "answer": "Une virgule", "state": "pending" })
        );
    }

    #[test]
    fn answers_belong_to_the_chief_conversation_even_without_a_turn() {
        let (_dir, db, _raw) = open();
        answer(&db, "q1", "owner", 1, Some("a"), None);
        assert_eq!(ids(&answers(&db, None)), ["q1"]);
        db.bind_conversation("other", Some("t1"), "thread:t1", "export-csv", 1)
            .unwrap();
        let other = page(&db, &[], "other", None, 0, true).unwrap();
        assert!(other.get("answers").is_none(), "{other}");
    }

    #[test]
    fn a_page_keeps_the_two_hundred_newest_answers() {
        let (_dir, db, _raw) = open();
        for n in 0..202 {
            answer(&db, &format!("q{n}"), "owner", n, Some("a"), None);
        }
        let given = answers(&db, None);
        assert_eq!(ids(&given).len(), 200);
        assert_eq!((ids(&given)[0], ids(&given)[199]), ("q2", "q201"));
    }

    #[test]
    fn the_owner_reads_the_title_of_each_choice_then_the_text_added() {
        let (_dir, db, _raw) = open();
        let label = "Un point-virgule\nCoûte une option de plus";
        let explained = |id: &str| {
            let mut asked = question(id, QuestionFrom::Thread("t1".into()), "t1");
            asked.options[1].label = label.into();
            db.record_question(&asked).unwrap();
            escalate(&db, id, "Quels séparateurs ?");
        };
        let several = ["several", "one of several"];
        for id in several {
            explained(id);
        }
        let how = json!({ "mode": "multiple", "min": 1, "max": 2 });
        sent(
            &db,
            &grouped(&db, &several, how),
            json!([
                { "id": "several", "keys": ["b", "a"], "text": "[c] n'est pas un choix." },
                { "id": "one of several", "keys": ["b"] },
            ]),
        );
        for (id, by, key, text) in [
            (
                "one",
                "owner",
                Some("b"),
                Some("Avec un en-tête.\nSans total."),
            ),
            (
                "text",
                "owner",
                None,
                Some("[a] Une virgule, puis rien.\nSans total."),
            ),
            ("chief", "interlocutor", Some("b"), None),
        ] {
            explained(id);
            given(&db, id, by, 1, key, text);
        }
        let list = answers(&db, None);
        let told = |id: &str| {
            let item = list.as_array().unwrap().iter().find(|a| a["id"] == id);
            item.unwrap()["answer"].as_str().unwrap()
        };
        assert_eq!(
            told("several"),
            "Un point-virgule\nUne virgule\n[c] n'est pas un choix."
        );
        assert_eq!(told("one of several"), "Un point-virgule");
        assert_eq!(
            told("one"),
            "Un point-virgule\nAvec un en-tête.\nSans total."
        );
        assert_eq!(told("text"), "[a] Une virgule, puis rien.\nSans total.");
        assert_eq!(
            read(&db)["decided"]["items"][0]["answer"],
            label,
            "the owner did not see these choices"
        );
    }

    #[test]
    fn an_agent_deleted_since_keeps_its_exchange_without_its_name() {
        let (_dir, db, raw) = open();
        answer(&db, "q1", "owner", 1, Some("a"), None);
        answer(&db, "q2", "interlocutor", 2, Some("a"), None);
        raw.execute("DELETE FROM threads WHERE id='t1'", [])
            .unwrap();
        let list = answers(&db, None);
        assert_eq!(
            (&list[0]["thread"], &list[0]["asker"]),
            (&json!("t1"), &Value::Null)
        );
        let value = read(&db);
        assert_eq!(value["decided"]["items"][0]["asker"], Value::Null);
        assert_eq!(value["decided"]["items"][0]["question"], "Question q2 ?");
    }
}
