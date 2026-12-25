use super::common::database::open_storage;
use crate::common::support::{Setup, run};
use crate::common::{FleetFixture, write_fleet};
use crate::support::{Fake, fake, write_script};
use fleet::config::schema::SlackConfig;
use fleet::daemon::daemon::start_daemon;
use fleet::daemon::slack::api::SlackApi;
use fleet::daemon::slack::{Request, Slack, SlackOptions, create_slack};
use fleet::storage::db::{
    NewProposal, NewQuestion, NewThread, PrState, ProposalDecision, ProposalStatus, QuestionAnswer,
    QuestionFrom, QuestionOption, SlackKind, SlackMode, SlackStart, Storage, ThreadFields,
    ThreadKind, ThreadPr, ThreadState,
};
use fleet::time::iso_string;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::fs;
use std::rc::Rc;
use std::time::Duration;
use tempfile::TempDir;

const TOKEN: &str = "xoxb-abcdefghij0123456789";
const T0: i64 = 1_792_000_000_000;

const CURL: &str = r#"#!/bin/sh
dir="$(dirname "$0")"
n=$(( $(cat "$dir/n" 2>/dev/null || echo 0) + 1 ))
echo $n > "$dir/n"
cat > "$dir/call.$n"
method=$(sed -n 's/^url = ".*\/api\/\(.*\)"$/\1/p' "$dir/call.$n")
queue="$dir/reply.$method"
tab=$(printf '\t')
if [ -s "$queue" ]; then
  IFS= read -r line < "$queue"
  sed '1d' "$queue" > "$queue.tmp"; mv "$queue.tmp" "$queue"
  printf '%s\n%s' "${line%%$tab*}" "${line#*$tab}"
elif [ -f "$dir/feed.$method" ]; then
  # Serves conversations.history (newest first) or .replies (oldest first, root first)
  # from the message list: ts<TAB>json per line. oldest and latest are exclusive,
  # limit and the pagesize file bound a page, the cursor is the last ts of the page before.
  call="$dir/call.$n"
  str() { sed -n 's/.*[ "&]'"$1"'=\([^&"]*\).*/\1/p' "$call"; }
  limit=$(str limit)
  [ -n "$limit" ] || limit=100
  size=$(cat "$dir/pagesize" 2>/dev/null)
  if [ -n "$size" ] && [ "$size" -lt "$limit" ]; then limit=$size; fi
  order=-r; replies=0
  if [ "$method" = "conversations.replies" ]; then order=; replies=1; fi
  sort -t "$tab" -n $order -k1,1 "$dir/feed.$method" | awk -F "$tab" \
    -v oldest="$(str oldest)" -v latest="$(str latest)" -v cur="$(str cursor)" \
    -v limit="$limit" -v replies="$replies" '
    {
      if (oldest != "" && !($1 + 0 > oldest + 0)) next
      if (latest != "" && !($1 + 0 < latest + 0)) next
      if (cur != "" && replies && !($1 + 0 > cur + 0)) next
      if (cur != "" && !replies && !($1 + 0 < cur + 0)) next
      if (n >= limit) { more = 1; exit }
      msg[n++] = $2; last = $1
    }
    END {
      printf "{\"ok\":true,\"messages\":["
      for (i = 0; i < n; i++) printf "%s%s", (i ? "," : ""), msg[i]
      printf "],\"has_more\":%s,\"response_metadata\":{\"next_cursor\":\"%s\"}}\n200 ", (more ? "true" : "false"), (more ? last : "")
    }'
elif [ "$method" = "chat.postMessage" ]; then
  p=$(( $(cat "$dir/p" 2>/dev/null || echo 0) + 1 ))
  echo $p > "$dir/p"
  printf '{"ok":true,"channel":"D0DMCHAN","ts":"%s.000100"}\n200 ' "$p"
elif [ "$method" = "conversations.open" ]; then
  printf '{"ok":true,"channel":{"id":"D0DMCHAN"}}\n200 '
elif [ "$method" = "auth.test" ]; then
  printf '{"ok":true,"user_id":"U0BOT","bot_id":"B0BOT","url":"https://team.slack.com/"}\n200 '
elif [ "$method" = "chat.scheduleMessage" ]; then
  printf '{"ok":true,"scheduled_message_id":"Q%s"}\n200 ' "$n"
else
  printf '{"ok":true}\n200 '
fi
"#;

async fn wait_for(mut condition: impl FnMut() -> bool) {
    for _ in 0..1000 {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("condition not met in time");
}

type SleepHook = Option<Rc<dyn Fn()>>;

struct Rig {
    fake: Fake,
    storage: Rc<Storage>,
    slack: Rc<Slack>,
    lines: Rc<RefCell<Vec<String>>>,
    clock: Rc<Cell<i64>>,
    /// The monotonic clock the writer waits on before checking an uncertain send.
    mono: Rc<Cell<i64>>,
    sleeps: Rc<RefCell<Vec<Duration>>>,
    hold: Rc<Cell<bool>>,
    /// Milliseconds the clock moves on each paced sleep.
    pace: Rc<Cell<i64>>,
    /// Runs at each sleep, in the middle of a send waiting to retry.
    on_sleep: Rc<RefCell<SleepHook>>,
    resolved: Rc<RefCell<Vec<String>>>,
    relaunched: Rc<RefCell<Vec<String>>>,
    logged: Rc<RefCell<Vec<String>>>,
    _db: TempDir,
}

fn rig() -> Rig {
    rig_to(None)
}

fn rig_to(channel: Option<&str>) -> Rig {
    rig_with(SlackConfig {
        channel: channel.map(str::to_string),
        ..base_config()
    })
}

fn base_config() -> SlackConfig {
    SlackConfig {
        owner: "U0OWNER".to_string(),
        bot_keychain: "fleet-slack-bot".to_string(),
        app_keychain: "fleet-slack-app".to_string(),
        ..SlackConfig::default()
    }
}

fn rig_with(config: SlackConfig) -> Rig {
    rig_over(crate::common::temp_dir(), config)
}

fn rig_over(db: TempDir, config: SlackConfig) -> Rig {
    let fake = fake();
    write_script(&fake.path("curl"), CURL);
    fake.key(&format!("{TOKEN}\n"));
    let fresh = !db.path().join("fleet.sqlite").exists();
    let storage = Rc::new(open_storage(db.path().join("fleet.sqlite")).expect("open"));
    if fresh {
        let (run, _) = storage.begin_run(1).expect("run");
        storage
            .begin_session("shot", run.id, "claude", None, Some("alpha"), None, None)
            .expect("session");
    }
    let lines = Rc::new(RefCell::new(Vec::<String>::new()));
    let clock = Rc::new(Cell::new(T0));
    let mono = Rc::new(Cell::new(0));
    let sleeps = Rc::new(RefCell::new(Vec::<Duration>::new()));
    let pace = Rc::new(Cell::new(0));
    let on_sleep = Rc::new(RefCell::new(None::<Rc<dyn Fn()>>));
    let hold = Rc::new(Cell::new(false));
    let resolved = Rc::new(RefCell::new(Vec::<String>::new()));
    let relaunched = Rc::new(RefCell::new(Vec::<String>::new()));
    let logged = Rc::new(RefCell::new(Vec::<String>::new()));
    let mut actions = crate::support::slack_actions(
        &storage,
        crate::support::idle_topo(),
        Rc::new(String::new),
        crate::support::idle_chief(),
        None,
    );
    actions.resolve = {
        let resolved = Rc::clone(&resolved);
        Rc::new(move |id| {
            resolved.borrow_mut().push(id);
            Box::pin(async { Ok(()) })
        })
    };
    actions.relaunch = {
        let relaunched = Rc::clone(&relaunched);
        Rc::new(move |id| {
            relaunched.borrow_mut().push(id);
            Box::pin(async { Ok(()) })
        })
    };
    actions.activity = {
        let logged = Rc::clone(&logged);
        Rc::new(move |id| {
            logged
                .borrow()
                .iter()
                .filter(|line| line.contains(id))
                .cloned()
                .collect()
        })
    };
    let slack = create_slack(SlackOptions {
        source_policy: None,
        storage: Rc::clone(&storage),
        api: SlackApi::new(
            fake.path("curl").to_str().expect("path"),
            fake.path("security").to_str().expect("path"),
        ),
        config,
        auto_verdict: false,
        timezone: "UTC".to_string(),
        log: {
            let lines = Rc::clone(&lines);
            Rc::new(move |line| lines.borrow_mut().push(line.to_string()))
        },
        on_fatal: Rc::new(|error| panic!("fatal: {}", error.message())),
        now: {
            let clock = Rc::clone(&clock);
            Some(Rc::new(move || clock.get()))
        },
        mono: {
            let mono = Rc::clone(&mono);
            Some(Rc::new(move || mono.get()))
        },
        sweep_ms: Some(3_600_000),
        sleep: {
            let sleeps = Rc::clone(&sleeps);
            let hold = Rc::clone(&hold);
            let clock = Rc::clone(&clock);
            let pace = Rc::clone(&pace);
            let on_sleep = Rc::clone(&on_sleep);
            Some(Rc::new(move |duration| {
                sleeps.borrow_mut().push(duration);
                if let Some(hook) = on_sleep.borrow_mut().take() {
                    hook();
                }
                clock.set(clock.get() + pace.get());
                let hold = Rc::clone(&hold);
                Box::pin(async move {
                    while hold.get() && duration >= Duration::from_secs(1) {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                })
            }))
        },
        actions,
    });
    slack.start();
    Rig {
        fake,
        storage,
        slack,
        lines,
        clock,
        mono,
        sleeps,
        hold,
        pace,
        on_sleep,
        resolved,
        relaunched,
        logged,
        _db: db,
    }
}

impl Rig {
    /// Lets two monotonic minutes pass, so the check of an uncertain send may begin.
    fn wait_check(&self) {
        self.mono.set(self.mono.get() + 120_000);
    }

    /// Makes `method` (`conversations.history` or `.replies`) serve `messages` (ts, json).
    fn feed(&self, method: &str, messages: &[(String, Value)]) {
        let text: String = messages
            .iter()
            .map(|(ts, message)| format!("{ts}\t{message}\n"))
            .collect();
        fs::write(self.fake.path(&format!("feed.{method}")), text).expect("feed");
    }

    /// A message arriving in the served list of `method`.
    fn arrive(&self, method: &str, ts: &str, message: &Value) {
        let path = self.fake.path(&format!("feed.{method}"));
        let mut text = fs::read_to_string(&path).unwrap_or_default();
        text.push_str(&format!("{ts}\t{message}\n"));
        fs::write(path, text).expect("arrive");
    }

    /// Messages a served page holds at most.
    fn page_size(&self, size: usize) {
        fs::write(self.fake.path("pagesize"), size.to_string()).expect("pagesize");
    }

    fn queue(&self, method: &str, body: &str, status: &str) {
        let path = self.fake.path(&format!("reply.{method}"));
        let mut text = fs::read_to_string(&path).unwrap_or_default();
        text.push_str(&format!("{body}\t{status}\n"));
        fs::write(path, text).expect("queue");
    }

    fn sent(&self, method: &str) -> Vec<Value> {
        let count: usize = fs::read_to_string(self.fake.path("n"))
            .map_or(0, |text| text.trim().parse().unwrap_or(0));
        (1..=count)
            .filter_map(|n| {
                let text = self.fake.read(&format!("call.{n}"));
                let url = crate::support::config_value(&text, "url");
                url[0].ends_with(&format!("/{method}")).then(|| {
                    let body = &crate::support::config_value(&text, "data-binary")[0];
                    serde_json::from_str(body).unwrap_or_else(|_| Value::String(body.clone()))
                })
            })
            .collect()
    }

    async fn sweep(&self) {
        self.slack.sweep().await;
        wait_for(|| !self.slack.busy()).await;
    }

    fn log(&self) -> String {
        self.lines.borrow().join("\n")
    }

    fn replies(&self) -> Vec<String> {
        self.sent("chat.postMessage")
            .iter()
            .filter(|body| body.get("thread_ts").is_some())
            .map(|body| body["text"].as_str().unwrap_or_default().to_string())
            .collect()
    }

    fn ask(&self, id: &str, at: i64) {
        self.ask_from(id, at, QuestionFrom::Agent("alpha".to_string()));
    }

    fn ask_from(&self, id: &str, at: i64, from: QuestionFrom) {
        self.storage
            .ask_question(
                &NewQuestion {
                    id: id.to_string(),
                    from,
                    project: None,
                    chain: id.to_string(),
                    digest: id.to_string(),
                    session_id: None,
                    text: format!("may I {id}?"),
                    options: vec![QuestionOption {
                        key: "a".to_string(),
                        label: "Yes".to_string(),
                    }],
                    created_at: iso_string(at),
                },
                false,
                false,
            )
            .expect("ask");
        self.escalate(id);
    }

    fn escalate(&self, id: &str) {
        self.storage
            .escalate_question(id, "needs you", None, &iso_string(T0))
            .expect("escalate");
    }

    fn answer(&self, id: &str) {
        let answer = QuestionAnswer {
            key: Some("a".to_string()),
            text: None,
            at: iso_string(T0),
        };
        assert!(
            self.storage
                .answer_question_by(id, &answer, "owner")
                .expect("answer")
        );
    }

    fn proposal(&self, id: &str, left: bool) {
        self.proposal_with(id, left, json!({}));
    }

    fn proposal_with(&self, id: &str, left: bool, args: Value) {
        self.storage
            .record_proposal(&NewProposal {
                id: id.to_string(),
                agent: "alpha".to_string(),
                project: None,
                chain: "c".to_string(),
                digest: id.to_string(),
                session_id: "shot".to_string(),
                tool: "fake.post".to_string(),
                args,
                summary: format!("post {id}"),
                preconditions: Vec::new(),
                status: ProposalStatus::Pending,
                created_at: iso_string(T0),
                expires_at: iso_string(T0 + 3_600_000),
                decision: None,
            })
            .expect("proposal");
        if left {
            self.storage
                .mark_decider(&[], &[id.to_string()], &[], &iso_string(T0))
                .expect("mark");
        }
    }
}

// it: posts to the configured channel instead of the owner's DM
#[test]
fn posts_to_the_configured_channel() {
    run(async {
        let rig = rig_to(Some("C0FLEET"));
        rig.ask("q1", T0);
        rig.sweep().await;
        let posts = rig.sent("chat.postMessage");
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0]["channel"], "C0FLEET");
    });
}

// it: a question of a discussion started by a Slack command goes to the DM, not the channel
#[test]
fn a_slack_started_discussion_asks_in_the_dm() {
    run(async {
        let rig = rig_to(Some("C0FLEET"));
        rig.storage
            .record_thread_with_slack(
                &NewThread {
                    id: "t-slack".to_string(),
                    project: "p1".to_string(),
                    slug: "s-slack".to_string(),
                    repo: None,
                    dir: "/d/t-slack".to_string(),
                    task: "t".to_string(),
                    created_by: "owner".to_string(),
                    kind: Some(ThreadKind::Discussion),
                    parent: None,
                    model: None,
                    effort: None,
                    harness: None,
                    profile: None,
                    done_when: None,
                },
                Some(&SlackStart::Origin),
            )
            .expect("admit");
        // The discussion asks while it is still starting.
        rig.ask_from("q1", T0, QuestionFrom::Thread("t-slack".to_string()));
        rig.ask_from("q2", T0 + 1000, QuestionFrom::Thread("t-other".to_string()));
        rig.ask("q3", T0 + 2000);
        rig.sweep().await;
        rig.sweep().await;
        let channels_of = |id: &str| {
            rig.sent("chat.postMessage")
                .iter()
                .filter(|body| body["metadata"]["event_payload"]["item"] == id)
                .map(|body| body["channel"].clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(channels_of("q1"), vec![json!("D0DMCHAN")]);
        assert_eq!(channels_of("q2"), vec![json!("C0FLEET")]);
        assert_eq!(channels_of("q3"), vec![json!("C0FLEET")]);
        assert_eq!(rig.sent("conversations.open")[0]["users"], "U0OWNER");
    });
}

// it: redacts a token held by a proposal's args before the post leaves
#[test]
fn a_posted_proposal_hides_the_token_in_its_args() {
    run(async {
        let rig = rig();
        let token = "xoxb-123456789012-abcdefghij";
        rig.proposal_with("p1", true, json!({ "note": format!("use {token}") }));
        rig.sweep().await;
        let posts = rig.sent("chat.postMessage");
        assert_eq!(posts.len(), 1);
        let body = posts[0].to_string();
        assert!(body.contains("[redacted]"), "{body}");
        assert!(
            !body.contains(token) && !body.contains("abcdefghij"),
            "{body}"
        );
    });
}

// it: posts each item once across sweeps, to the owner, and stores the DM channel and ts
#[test]
fn posts_each_item_once_and_stores_the_dm_channel() {
    run(async {
        let rig = rig();
        rig.ask("q1", T0);
        rig.ask("q2", T0 + 1000);
        rig.sweep().await;
        rig.sweep().await;
        let posts = rig.sent("chat.postMessage");
        assert_eq!(posts.len(), 2);
        assert_eq!(posts[0]["channel"], "D0DMCHAN");
        assert_eq!(rig.sent("conversations.open").len(), 1);
        assert_eq!(rig.sent("conversations.open")[0]["users"], "U0OWNER");
        assert_eq!(posts[0]["unfurl_links"], false);
        assert_eq!(posts[0]["unfurl_media"], false);
        assert!(posts[0]["blocks"].is_array() && posts[0]["text"].is_string());
        let post = rig
            .storage
            .slack_post_of(SlackKind::Question, "q1", "0")
            .expect("read")
            .expect("post");
        assert_eq!(
            (post.channel.as_str(), post.ts.as_str()),
            ("D0DMCHAN", "1.000100")
        );
        assert!(post.closed_at.is_none());
    });
}

// it: re-renders a re-escalated question in place, and gives a reopened one a second post after closing the old
#[test]
fn re_escalation_rerenders_and_reopening_posts_again() {
    run(async {
        let rig = rig();
        rig.ask("q1", T0);
        rig.sweep().await;
        rig.escalate("q1");
        rig.sweep().await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        assert_eq!(rig.sent("chat.update").len(), 1);
        assert!(rig.storage.withdraw_question("q1").expect("withdraw"));
        rig.ask("q1", T0);
        rig.sweep().await;
        assert_eq!(rig.sent("chat.postMessage").len(), 2);
        let updates = rig.sent("chat.update");
        assert_eq!(updates.len(), 2);
        assert!(
            updates[1]["text"]
                .as_str()
                .unwrap()
                .starts_with("Withdrawn")
        );
        let old = rig
            .storage
            .slack_post("D0DMCHAN", "1.000100")
            .unwrap()
            .unwrap();
        assert!(old.closed_at.is_some());
        let new = rig
            .storage
            .slack_post_of(SlackKind::Question, "q1", "1")
            .unwrap()
            .unwrap();
        assert!(new.closed_at.is_none());
    });
}

fn silent_config() -> SlackConfig {
    SlackConfig {
        silent_after: Some(60),
        ..base_config()
    }
}

fn minutes(count: i64) -> i64 {
    count * 60_000
}

fn watch_id(rig: &Rig) -> Option<String> {
    rig.storage
        .slack_watch()
        .expect("watch")
        .map(|watch| watch.message_id)
}

// it: keeps one scheduled warning in the DM and does not replace it before half the delay is gone
#[test]
fn schedules_one_warning_and_keeps_it_until_half_is_gone() {
    run(async {
        let rig = rig_with(silent_config());
        sweep_at(&rig, T0).await;
        sweep_at(&rig, T0 + minutes(29)).await;
        let scheduled = rig.sent("chat.scheduleMessage");
        assert_eq!(scheduled.len(), 1);
        assert_eq!(scheduled[0]["channel"], "D0DMCHAN");
        assert_eq!(scheduled[0]["post_at"], (T0 + minutes(60)) / 1000);
        assert_eq!(
            scheduled[0]["text"],
            "fleet has not checked in for 60 min: the daemon may be down."
        );
        assert!(scheduled[0].get("metadata").is_none());
        assert_eq!(rig.sent("conversations.open").len(), 1);
        assert!(rig.sent("chat.deleteScheduledMessage").is_empty());
        let watch = rig.storage.slack_watch().unwrap().expect("watch");
        assert_eq!(watch.channel, "D0DMCHAN");
        assert_eq!(watch.post_at, iso_string((T0 + minutes(60)) / 1000 * 1000));
    });
}

// it: deletes the stored warning once less than half remains and only then schedules the next
#[test]
fn replaces_the_warning_after_half_the_delay() {
    run(async {
        let rig = rig_with(silent_config());
        sweep_at(&rig, T0).await;
        let first = watch_id(&rig).expect("first");
        sweep_at(&rig, T0 + minutes(31)).await;
        let deleted = rig.sent("chat.deleteScheduledMessage");
        assert_eq!(deleted.len(), 1);
        assert_eq!(deleted[0]["scheduled_message_id"], first.as_str());
        assert_eq!(deleted[0]["channel"], "D0DMCHAN");
        let scheduled = rig.sent("chat.scheduleMessage");
        assert_eq!(scheduled.len(), 2);
        assert_eq!(scheduled[1]["post_at"], (T0 + minutes(91)) / 1000);
        assert_ne!(watch_id(&rig).expect("second"), first);
    });
}

// it: deletes the stored warning on a clean stop
#[test]
fn deletes_the_warning_on_a_clean_stop() {
    run(async {
        let rig = rig_with(silent_config());
        sweep_at(&rig, T0).await;
        let id = watch_id(&rig).expect("id");
        rig.slack.stop().await;
        let deleted = rig.sent("chat.deleteScheduledMessage");
        assert_eq!(deleted.len(), 1);
        assert_eq!(deleted[0]["scheduled_message_id"], id.as_str());
        assert!(watch_id(&rig).is_none());
    });
}

// it: keeps the id and schedules nothing while a delete keeps failing, then replaces it
#[test]
fn a_failed_delete_blocks_the_replacement_until_it_succeeds() {
    run(async {
        let rig = rig_with(silent_config());
        sweep_at(&rig, T0).await;
        let first = watch_id(&rig).expect("first");
        for _ in 0..4 {
            rig.queue("chat.deleteScheduledMessage", "{}", "500 ");
        }
        sweep_at(&rig, T0 + minutes(31)).await;
        assert_eq!(rig.sent("chat.deleteScheduledMessage").len(), 4);
        assert_eq!(rig.sent("chat.scheduleMessage").len(), 1);
        assert_eq!(watch_id(&rig), Some(first));
        sweep_at(&rig, T0 + minutes(32)).await;
        assert_eq!(rig.sent("chat.deleteScheduledMessage").len(), 5);
        assert_eq!(rig.sent("chat.scheduleMessage").len(), 2);
    });
}

// it: drops an id Slack no longer knows and schedules the replacement
#[test]
fn an_invalid_scheduled_id_is_dropped() {
    run(async {
        let rig = rig_with(silent_config());
        sweep_at(&rig, T0).await;
        let first = watch_id(&rig).expect("first");
        rig.queue(
            "chat.deleteScheduledMessage",
            r#"{"ok":false,"error":"invalid_scheduled_message_id"}"#,
            "200 ",
        );
        sweep_at(&rig, T0 + minutes(31)).await;
        assert_eq!(rig.sent("chat.deleteScheduledMessage").len(), 1);
        assert_eq!(rig.sent("chat.scheduleMessage").len(), 2);
        assert_ne!(watch_id(&rig).expect("second"), first);
    });
}

// it: lets go of a warning in its last minute and schedules a fresh one without a delete
#[test]
fn a_warning_in_its_last_minute_is_let_go() {
    run(async {
        let rig = rig_with(silent_config());
        sweep_at(&rig, T0).await;
        sweep_at(&rig, T0 + minutes(60) - 30_000).await;
        assert!(rig.sent("chat.deleteScheduledMessage").is_empty());
        assert_eq!(rig.sent("chat.scheduleMessage").len(), 2);
    });
}

const WARNING: &str = "fleet has not checked in for 60 min: the daemon may be down.";

fn scheduled(entries: &[(&str, i64, &str)]) -> String {
    let messages: Vec<Value> = entries
        .iter()
        .map(|(id, at, text)| json!({ "id": id, "post_at": at / 1000, "text": text }))
        .collect();
    json!({ "ok": true, "scheduled_messages": messages }).to_string()
}

// it: adopts the latest leftover warning found by the list and deletes the other copies
#[test]
fn a_leftover_warning_is_adopted_and_its_duplicates_deleted() {
    run(async {
        let rig = rig_with(silent_config());
        rig.queue(
            "chat.scheduledMessages.list",
            &scheduled(&[
                ("Q1", T0 + minutes(40), WARNING),
                ("Q2", T0 + minutes(55), WARNING),
                ("Q3", T0 + minutes(50), "someone else"),
                ("Q4", T0 + minutes(45), WARNING),
            ]),
            "200 ",
        );
        sweep_at(&rig, T0).await;
        assert!(rig.sent("chat.scheduleMessage").is_empty());
        let deleted: Vec<Value> = rig
            .sent("chat.deleteScheduledMessage")
            .iter()
            .map(|body| body["scheduled_message_id"].clone())
            .collect();
        assert_eq!(deleted, vec![json!("Q1"), json!("Q4")]);
        assert_eq!(watch_id(&rig), Some("Q2".to_string()));
    });
}

// it: schedules nothing when the list fails and schedules once it answers empty
#[test]
fn a_list_error_schedules_nothing_this_round() {
    run(async {
        let rig = rig_with(silent_config());
        rig.queue(
            "chat.scheduledMessages.list",
            r#"{"ok":false,"error":"internal_error"}"#,
            "200 ",
        );
        sweep_at(&rig, T0).await;
        assert!(rig.sent("chat.scheduleMessage").is_empty());
        assert!(watch_id(&rig).is_none());
        sweep_at(&rig, T0 + minutes(1)).await;
        assert_eq!(rig.sent("chat.scheduleMessage").len(), 1);
    });
}

// it: follows the list cursor to a later page before scheduling anything
#[test]
fn a_warning_on_a_later_list_page_is_adopted() {
    run(async {
        let rig = rig_with(silent_config());
        rig.queue(
            "chat.scheduledMessages.list",
            &json!({
                "ok": true,
                "scheduled_messages": [],
                "response_metadata": { "next_cursor": "c2" },
            })
            .to_string(),
            "200 ",
        );
        rig.queue(
            "chat.scheduledMessages.list",
            &scheduled(&[("Q9", T0 + minutes(55), WARNING)]),
            "200 ",
        );
        sweep_at(&rig, T0).await;
        let lists = rig.sent("chat.scheduledMessages.list");
        assert_eq!(lists.len(), 2);
        assert!(
            lists[1]
                .as_str()
                .is_some_and(|body| body.contains("cursor=c2"))
        );
        assert!(rig.sent("chat.scheduleMessage").is_empty());
        assert_eq!(watch_id(&rig), Some("Q9".to_string()));
    });
}

// it: deletes a leftover warning it only knows from the list on a clean stop
#[test]
fn a_stop_deletes_an_unknown_leftover_warning() {
    run(async {
        let rig = rig_with(silent_config());
        sweep_at(&rig, T0).await;
        let id = watch_id(&rig).expect("id");
        rig.queue(
            "chat.scheduledMessages.list",
            &scheduled(&[("L1", T0 + minutes(50), WARNING)]),
            "200 ",
        );
        rig.slack.stop().await;
        let deleted: Vec<Value> = rig
            .sent("chat.deleteScheduledMessage")
            .iter()
            .map(|body| body["scheduled_message_id"].clone())
            .collect();
        assert_eq!(deleted, vec![json!(id), json!("L1")]);
    });
}

// it: retries a duplicate whose delete failed on the next round
#[test]
fn a_failed_duplicate_delete_is_retried_next_round() {
    run(async {
        let rig = rig_with(silent_config());
        let leftover = scheduled(&[("L1", T0 + minutes(50), WARNING)]);
        rig.queue("chat.scheduledMessages.list", &scheduled(&[]), "200 ");
        rig.queue("chat.scheduledMessages.list", &leftover, "200 ");
        for _ in 0..4 {
            rig.queue("chat.deleteScheduledMessage", "{}", "500 ");
        }
        sweep_at(&rig, T0).await;
        assert_eq!(rig.sent("chat.deleteScheduledMessage").len(), 4);
        rig.queue("chat.scheduledMessages.list", &leftover, "200 ");
        sweep_at(&rig, T0 + minutes(1)).await;
        let deleted = rig.sent("chat.deleteScheduledMessage");
        assert_eq!(deleted.len(), 5);
        assert_eq!(deleted[4]["scheduled_message_id"], "L1");
        assert_eq!(rig.sent("chat.scheduleMessage").len(), 1);
    });
}

// it: does not retry an ambiguous schedule in the same call
#[test]
fn a_transient_schedule_failure_is_not_retried_in_the_call() {
    run(async {
        let rig = rig_with(silent_config());
        rig.queue("chat.scheduleMessage", "{}", "500 ");
        sweep_at(&rig, T0).await;
        assert_eq!(rig.sent("chat.scheduleMessage").len(), 1);
        assert!(watch_id(&rig).is_none());
    });
}

// it: reuses the stored warning after a restart while more than half remains
#[test]
fn a_restart_keeps_the_stored_warning() {
    run(async {
        let rig = rig_with(silent_config());
        sweep_at(&rig, T0).await;
        let id = watch_id(&rig).expect("id");
        let Rig { _db: db, .. } = rig;
        let again = rig_over(db, silent_config());
        sweep_at(&again, T0 + minutes(10)).await;
        assert!(again.sent("chat.scheduleMessage").is_empty());
        assert!(again.sent("chat.deleteScheduledMessage").is_empty());
        assert_eq!(watch_id(&again), Some(id));
    });
}

// it: cleans a leftover duplicate on the first sweep after a restart
#[test]
fn a_restart_cleans_a_leftover_duplicate_warning() {
    run(async {
        let rig = rig_with(silent_config());
        sweep_at(&rig, T0).await;
        let id = watch_id(&rig).expect("id");
        let Rig { _db: db, .. } = rig;
        let again = rig_over(db, silent_config());
        again.queue(
            "chat.scheduledMessages.list",
            &scheduled(&[
                ("L1", T0 + minutes(20), WARNING),
                (&id, T0 + minutes(60), WARNING),
            ]),
            "200 ",
        );
        sweep_at(&again, T0 + minutes(10)).await;
        let deleted = again.sent("chat.deleteScheduledMessage");
        assert_eq!(deleted.len(), 1);
        assert_eq!(deleted[0]["scheduled_message_id"], "L1");
        assert!(again.sent("chat.scheduleMessage").is_empty());
        assert_eq!(watch_id(&again), Some(id));
    });
}

fn marked(kind: &str, item: &str, bot: &str, ts: &str) -> Value {
    json!({
        "ts": ts,
        "bot_id": bot,
        "metadata": {
            "event_type": "fleet_item",
            "event_payload": { "kind": kind, "item": item, "generation": "0" },
        },
    })
}

fn history(messages: &[Value], cursor: &str) -> String {
    json!({
        "ok": true,
        "messages": messages,
        "response_metadata": { "next_cursor": cursor },
    })
    .to_string()
}

fn leftover(rig: &Rig) {
    rig.storage
        .begin_slack_sending(
            SlackKind::Question,
            "q1",
            "0",
            "D0DMCHAN",
            &iso_string(T0 - 5000),
        )
        .expect("row");
}

fn sending(rig: &Rig) -> bool {
    rig.storage
        .slack_sending(SlackKind::Question, "q1", "0")
        .expect("read")
        .is_some()
}

fn history_calls(rig: &Rig) -> Vec<String> {
    let count: usize =
        fs::read_to_string(rig.fake.path("n")).map_or(0, |text| text.trim().parse().unwrap_or(0));
    (1..=count)
        .map(|n| rig.fake.read(&format!("call.{n}")))
        .filter(|text| {
            crate::support::config_value(text, "url")[0].ends_with("/conversations.history")
        })
        .map(|text| crate::support::config_value(&text, "data-binary")[0].clone())
        .collect()
}

fn calls_of(rig: &Rig, method: &str) -> Vec<String> {
    let count: usize =
        fs::read_to_string(rig.fake.path("n")).map_or(0, |text| text.trim().parse().unwrap_or(0));
    (1..=count)
        .map(|n| rig.fake.read(&format!("call.{n}")))
        .filter(|text| {
            crate::support::config_value(text, "url")[0].ends_with(&format!("/{method}"))
        })
        .map(|text| crate::support::config_value(&text, "data-binary")[0].clone())
        .collect()
}

/// An event whose send never got an answer, in the thread of `root` or in the channel.
fn uncertain_event(rig: &Rig, root: Option<&str>, at: i64) -> String {
    use fleet::storage::db::{EventKind, SlackNotificationRoute};
    let id = crate::support::owner_event(
        &rig.storage,
        EventKind::Red,
        "o/r#7",
        crate::support::pr_body(7, "Red"),
        &iso_string(T0),
    );
    rig.storage
        .begin_slack_notification_sending(
            &id,
            &SlackNotificationRoute {
                channel: "D0DMCHAN".into(),
                subject: "pr".into(),
                root_ts: root.map(str::to_string),
                created_at: iso_string(at),
            },
        )
        .unwrap();
    rig.clock.set(T0 + 61_000);
    id
}

fn method_of(root: Option<&str>) -> &'static str {
    if root.is_some() {
        "conversations.replies"
    } else {
        "conversations.history"
    }
}

fn event_message(id: &str, root: Option<&str>) -> Value {
    let mut message = marked("event", id, "B0BOT", "");
    message["metadata"]["event_payload"]["generation"] = json!("");
    if let Some(root) = root {
        message["thread_ts"] = json!(root);
    }
    message
}

fn with_ts(mut message: Value, ts: &str) -> Value {
    message["ts"] = json!(ts);
    message
}

/// Serves `messages` messages, one per page: history newest first from 2000.0 down,
/// or the thread of `root` oldest first (the root, then 101.0 up). The last one is the
/// event of `id` when `found`, a foreign one otherwise.
fn feed_pages(rig: &Rig, id: &str, root: Option<&str>, messages: usize, found: bool) {
    let mut list = Vec::new();
    for index in 0..messages {
        let ts = match root {
            Some(_) => format!("{}.0", 100 + index),
            None => format!("{}.0", 2000 - index),
        };
        let last = index + 1 == messages;
        let message = if let (Some(root), 0) = (root, index) {
            let mut message = marked("event", "root", "B0BOT", root);
            message["thread_ts"] = json!(root);
            message["ts"] = json!(root);
            message
        } else if found && last {
            with_ts(event_message(id, root), &ts)
        } else {
            let mut message = marked("event", "other", "B0BOT", &ts);
            if let Some(root) = root {
                message["thread_ts"] = json!(root);
            }
            message
        };
        let ts = if root.is_some() && index == 0 {
            root.unwrap_or_default().to_string()
        } else {
            ts
        };
        list.push((ts, message));
    }
    rig.feed(method_of(root), &list);
    rig.page_size(1);
}

// it: a check over more pages than one call reads goes on across sweeps, from the last message read
#[test]
fn a_long_check_resumes_from_the_last_message_read_and_ends() {
    for root in [None, Some("10.0")] {
        for (pages, found) in [(11, true), (11, false), (25, true), (25, false)] {
            run(async move {
                let rig = rig();
                let id = uncertain_event(&rig, root, T0);
                rig.wait_check();
                feed_pages(&rig, &id, root, pages, found);
                let method = if root.is_some() {
                    "conversations.replies"
                } else {
                    "conversations.history"
                };
                let sweeps = pages.div_ceil(10);
                for sweep in 0..sweeps {
                    rig.sweep().await;
                    let calls = calls_of(&rig, method);
                    let first = &calls[sweep * 10];
                    assert!(!first.contains("cursor="), "{first}");
                    if sweep == 0 {
                        assert!(!first.contains("latest="), "{first}");
                        assert!(!first.contains("oldest="), "{first}");
                    } else if root.is_some() {
                        let last = format!("oldest={}.0", 100 + sweep * 10 - 1);
                        assert!(first.contains(&last), "{first}");
                    } else {
                        let last = format!("latest={}.0", 2000 - sweep * 10 + 1);
                        assert!(first.contains(&last), "{first}");
                        assert!(!first.contains("oldest="), "{first}");
                    }
                    if sweep + 1 < sweeps {
                        assert!(rig.sent("chat.postMessage").is_empty());
                    }
                }
                assert_eq!(calls_of(&rig, method).len(), pages);
                if found {
                    assert!(rig.sent("chat.postMessage").is_empty());
                    assert!(
                        rig.storage
                            .slack_post_of(SlackKind::Event, &id, "")
                            .unwrap()
                            .is_some()
                    );
                } else {
                    rig.sweep().await;
                    assert_eq!(rig.sent("chat.postMessage").len(), 1);
                }
            });
        }
    }
}

// it: traffic arriving after the first call never refills the pages: the next call resumes below the last ts read
#[test]
fn traffic_after_the_first_call_does_not_reopen_the_window() {
    for found in [true, false] {
        run(async move {
            let rig = rig();
            rig.ask("q1", T0);
            leftover(&rig);
            rig.wait_check();
            let mut list: Vec<(String, Value)> = (0..10)
                .map(|page| {
                    let ts = format!("{}.0", 2000 - page);
                    (ts.clone(), marked("question", "other", "B0BOT", &ts))
                })
                .collect();
            list.push((
                "1500.0".into(),
                marked("question", "other", "B0BOT", "1500.0"),
            ));
            if found {
                list.push(("1400.0".into(), marked("question", "q1", "B0BOT", "1400.0")));
            }
            rig.feed("conversations.history", &list);
            rig.page_size(1);
            rig.sweep().await;
            assert_eq!(history_calls(&rig).len(), 10);
            assert!(rig.sent("chat.postMessage").is_empty());
            for n in 0..40 {
                let ts = format!("{}.0", 3000 + n);
                rig.arrive(
                    "conversations.history",
                    &ts,
                    &marked("question", "other", "B0BOT", &ts),
                );
            }
            rig.sweep().await;
            let calls = history_calls(&rig);
            assert_eq!(calls.len(), 10 + if found { 2 } else { 1 }, "{calls:?}");
            assert!(calls[10].contains("latest=1991.0"), "{}", calls[10]);
            assert!(!calls[10].contains("cursor="), "{}", calls[10]);
            if found {
                assert!(rig.sent("chat.postMessage").is_empty());
                assert!(!sending(&rig));
                assert_eq!(rig.slack.checks_pending(), 0);
            } else {
                rig.sweep().await;
                assert_eq!(rig.sent("chat.postMessage").len(), 1);
            }
        });
    }
}

// it: a send rate limited for twenty minutes, then taken with its answer lost, is adopted and not sent again
#[test]
fn a_rate_limited_send_taken_with_its_answer_lost_is_adopted() {
    run(async {
        let rig = rig();
        rig.ask("q1", T0);
        rig.pace.set(1000);
        rig.queue(
            "chat.postMessage",
            r#"{"ok":false,"error":"ratelimited"}"#,
            "429 1200",
        );
        rig.queue("chat.postMessage", "{}", "500 ");
        rig.sweep().await;
        assert_eq!(rig.sent("chat.postMessage").len(), 2, "limited, then taken");
        assert!(rig.clock.get() >= T0 + 1_200_000);
        assert!(sending(&rig));
        rig.wait_check();
        rig.feed(
            "conversations.history",
            &[
                ("90.0".into(), marked("question", "other", "B0BOT", "90.0")),
                ("88.1".into(), marked("question", "q1", "B0BOT", "88.1")),
                ("80.0".into(), marked("question", "other", "B0BOT", "80.0")),
            ],
        );
        rig.sweep().await;
        assert_eq!(rig.sent("chat.postMessage").len(), 2, "no third post");
        let post = rig
            .storage
            .slack_post_of(SlackKind::Question, "q1", "0")
            .unwrap()
            .expect("adopted");
        assert_eq!(post.ts, "88.1");
        assert!(!sending(&rig));
        assert_eq!(rig.slack.checks_pending(), 0);
    });
}

// it: a request given up at 12:00:30 and posted at 12:01:00 is adopted at 12:03, not found absent at 12:00:40
#[test]
fn a_request_given_up_before_slack_posts_it_is_adopted_after_the_wait() {
    run(async {
        let rig = rig();
        rig.ask("q1", T0);
        rig.clock.set(T0 + 30_000);
        rig.mono.set(30_000);
        rig.queue("chat.postMessage", "{}", "500 ");
        rig.sweep().await;
        assert!(sending(&rig));
        rig.queue(
            "conversations.history",
            &history(&[marked("question", "q1", "B0BOT", "88.1")], ""),
            "200 ",
        );
        rig.clock.set(T0 + 40_000);
        rig.mono.set(40_000);
        rig.sweep().await;
        assert!(history_calls(&rig).is_empty());
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        assert!(sending(&rig));
        rig.clock.set(T0 + 180_000);
        rig.mono.set(180_000);
        rig.sweep().await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        assert!(!sending(&rig));
        assert_eq!(
            rig.storage
                .slack_post_of(SlackKind::Question, "q1", "0")
                .unwrap()
                .unwrap()
                .ts,
            "88.1"
        );
    });
}

// it: a send made with the Mac five minutes ahead of Slack is adopted once the time is corrected, also after a restart
#[test]
fn a_send_made_with_the_mac_ahead_is_adopted_from_history_and_thread() {
    for root in [None, Some("10.0")] {
        for restart in [false, true] {
            run(async move {
                let rig = rig();
                let id = uncertain_event(&rig, root, T0 + 5 * 60_000);
                rig.clock.set(T0);
                let rig = if restart {
                    let Rig { _db: db, .. } = rig;
                    rig_over(db, base_config())
                } else {
                    rig
                };
                rig.clock.set(T0 + 61_000);
                rig.wait_check();
                // Slack's time of the message is before the Mac's start of the send.
                let ts = format!("{}.5", T0 / 1000 + 10);
                let mut list = vec![("9.0".to_string(), marked("event", "other", "B0BOT", "9.0"))];
                if let Some(root) = root {
                    list.push((root.to_string(), marked("event", "root", "B0BOT", root)));
                }
                list.push((ts.clone(), with_ts(event_message(&id, root), &ts)));
                rig.feed(method_of(root), &list);
                rig.sweep().await;
                let calls = calls_of(&rig, method_of(root));
                assert_eq!(calls.len(), 1);
                assert!(!calls[0].contains("oldest="), "{}", calls[0]);
                assert!(rig.sent("chat.postMessage").is_empty());
                let post = rig
                    .storage
                    .slack_post_of(SlackKind::Event, &id, "")
                    .unwrap()
                    .expect("adopted");
                assert_eq!(post.ts, ts);
            });
        }
    }
}

// it: a restart loses the place and the lower bound: the check reads from Slack's present to the beginning
#[test]
fn a_restart_after_the_first_call_of_a_long_check_starts_again_unbounded() {
    run(async {
        let rig = rig();
        let id = uncertain_event(&rig, None, T0);
        rig.wait_check();
        feed_pages(&rig, &id, None, 11, true);
        rig.sweep().await;
        assert_eq!(history_calls(&rig).len(), 10);
        let Rig { _db: db, .. } = rig;
        let again = rig_over(db, base_config());
        again.wait_check();
        feed_pages(&again, &id, None, 11, true);
        again.sweep().await;
        let first = &history_calls(&again)[0];
        assert!(!first.contains("latest="), "{first}");
        assert!(!first.contains("oldest="), "{first}");
    });
}

fn keep_post(rig: &Rig, ts: &str) {
    rig.storage
        .insert_slack_post(&fleet::storage::db::NewSlackPost {
            channel: "D0DMCHAN".into(),
            ts: ts.into(),
            kind: SlackKind::Question,
            item: format!("old{ts}"),
            thread: None,
            generation: "0".into(),
            posted_at: iso_string(T0),
        })
        .unwrap();
}

// it: the lower bound is the Slack time of the post recorded last in the channel, whatever the Mac's clock says
#[test]
fn the_check_reads_from_the_last_post_kept_in_the_channel() {
    run(async {
        let rig = rig();
        keep_post(&rig, "90.1");
        keep_post(&rig, "50.1");
        rig.clock.set(T0 + 5 * 60_000);
        rig.ask("q1", T0);
        rig.queue("chat.postMessage", "{}", "500 ");
        rig.sweep().await;
        assert!(sending(&rig));
        rig.wait_check();
        rig.feed(
            "conversations.history",
            &[
                ("70.0".into(), marked("question", "q1", "B0BOT", "70.0")),
                ("40.0".into(), marked("question", "other", "B0BOT", "40.0")),
            ],
        );
        rig.sweep().await;
        let calls = history_calls(&rig);
        assert_eq!(calls.len(), 1);
        assert!(calls[0].contains("oldest=50.1"), "{}", calls[0]);
        assert!(!calls[0].contains("latest="), "{}", calls[0]);
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        assert_eq!(
            rig.storage
                .slack_post_of(SlackKind::Question, "q1", "0")
                .unwrap()
                .unwrap()
                .ts,
            "70.0"
        );
    });
}

// it: the thread of an uncertain event is read from the last post kept in the channel
#[test]
fn the_thread_check_passes_the_floor_as_oldest() {
    use fleet::storage::db::EventKind;
    run(async {
        let rig = rig();
        let body = |title: &str| crate::support::pr_body(7, title);
        crate::support::owner_event(
            &rig.storage,
            EventKind::Red,
            "o/r#7",
            body("Red"),
            &iso_string(T0),
        );
        rig.sweep().await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        let root = "1.000100";
        keep_post(&rig, "90.1");
        let id = crate::support::owner_event(
            &rig.storage,
            EventKind::Red,
            "o/r#7",
            body("Red again"),
            &iso_string(T0 + 1000),
        );
        rig.queue("chat.postMessage", "{}", "500 ");
        rig.sweep().await;
        let posts = rig.sent("chat.postMessage");
        assert_eq!(posts.len(), 2);
        assert_eq!(posts[1]["thread_ts"], root, "a reply in the thread");
        rig.wait_check();
        rig.feed(
            "conversations.replies",
            &[
                (root.into(), marked("event", "root", "B0BOT", root)),
                (
                    "80.0".into(),
                    with_ts(event_message("other", Some(root)), "80.0"),
                ),
                (
                    "95.0".into(),
                    with_ts(event_message(&id, Some(root)), "95.0"),
                ),
            ],
        );
        rig.sweep().await;
        let calls = calls_of(&rig, "conversations.replies");
        assert_eq!(calls.len(), 1);
        assert!(calls[0].contains("oldest=90.1"), "{}", calls[0]);
        assert_eq!(rig.sent("chat.postMessage").len(), 2);
        assert!(
            rig.storage
                .slack_post_of(SlackKind::Event, &id, "")
                .unwrap()
                .is_some()
        );
    });
}

// it: a post recorded by another path while the send is in flight does not raise the floor above the uncertain message
#[test]
fn a_post_recorded_during_the_attempt_leaves_the_floor_before_the_send() {
    run(async {
        let rig = rig();
        keep_post(&rig, "50.1");
        rig.ask("q1", T0);
        rig.pace.set(1000);
        rig.queue(
            "chat.postMessage",
            r#"{"ok":false,"error":"ratelimited"}"#,
            "429 2",
        );
        rig.queue("chat.postMessage", "{}", "500 ");
        let storage = Rc::clone(&rig.storage);
        *rig.on_sleep.borrow_mut() = Some(Rc::new(move || {
            let _ = storage.insert_slack_post(&fleet::storage::db::NewSlackPost {
                channel: "D0DMCHAN".into(),
                ts: "999.0".into(),
                kind: SlackKind::Question,
                item: "other".into(),
                thread: None,
                generation: "0".into(),
                posted_at: iso_string(T0),
            });
        }));
        rig.sweep().await;
        assert_eq!(rig.sent("chat.postMessage").len(), 2);
        assert!(sending(&rig));
        rig.wait_check();
        rig.feed(
            "conversations.history",
            &[
                (
                    "999.0".into(),
                    marked("question", "other", "B0BOT", "999.0"),
                ),
                ("60.0".into(), marked("question", "q1", "B0BOT", "60.0")),
            ],
        );
        rig.sweep().await;
        let calls = history_calls(&rig);
        assert_eq!(calls.len(), 1);
        assert!(calls[0].contains("oldest=50.1"), "{}", calls[0]);
        assert_eq!(
            rig.sent("chat.postMessage").len(),
            2,
            "adopted, not sent again"
        );
    });
}

// it: no check outlives a send that ended
#[test]
fn no_check_is_kept_for_a_send_that_ended() {
    run(async {
        let rig = rig();
        for n in 0..3 {
            rig.ask(&format!("q{n}"), T0);
        }
        rig.sweep().await;
        assert_eq!(rig.sent("chat.postMessage").len(), 3);
        assert_eq!(rig.slack.checks_pending(), 0, "sent");
        rig.ask("refused", T0);
        rig.queue(
            "chat.postMessage",
            r#"{"ok":false,"error":"channel_not_found"}"#,
            "200 ",
        );
        rig.sweep().await;
        assert_eq!(rig.slack.checks_pending(), 0, "refused");
        rig.ask("lost", T0);
        rig.queue("chat.postMessage", "{}", "500 ");
        rig.sweep().await;
        assert_eq!(rig.slack.checks_pending(), 1, "uncertain");
        rig.wait_check();
        rig.feed(
            "conversations.history",
            &[("5.0".into(), marked("question", "lost", "B0BOT", "5.0"))],
        );
        rig.sweep().await;
        assert_eq!(rig.slack.checks_pending(), 0, "adopted");
    });
}

// it: no check begins before two monotonic minutes, whatever the Mac's clock does
#[test]
fn the_check_waits_two_monotonic_minutes_after_the_attempt() {
    run(async {
        let rig = rig();
        rig.ask("q1", T0);
        rig.queue("chat.postMessage", "{}", "500 ");
        rig.sweep().await;
        assert!(sending(&rig));
        rig.queue("conversations.history", &history(&[], ""), "200 ");
        rig.clock.set(T0 + 24 * 3_600_000);
        rig.mono.set(119_999);
        rig.sweep().await;
        rig.clock.set(T0 - 3_600_000);
        rig.sweep().await;
        assert!(history_calls(&rig).is_empty());
        assert!(sending(&rig));
        rig.mono.set(120_000);
        rig.sweep().await;
        assert_eq!(history_calls(&rig).len(), 1);
        assert!(!sending(&rig));
    });
}

// it: a send found at startup is not checked before two monotonic minutes of the process
#[test]
fn a_send_found_at_startup_waits_two_monotonic_minutes() {
    run(async {
        let rig = rig();
        rig.ask("q1", T0);
        leftover(&rig);
        rig.queue("conversations.history", &history(&[], ""), "200 ");
        rig.mono.set(119_999);
        rig.sweep().await;
        assert!(history_calls(&rig).is_empty());
        rig.mono.set(120_000);
        rig.sweep().await;
        assert_eq!(history_calls(&rig).len(), 1);
    });
}

// it: sends metadata to the DM channel from conversations.open and clears the sending row
#[test]
fn a_post_carries_metadata_and_goes_to_the_opened_dm() {
    run(async {
        let rig = rig();
        rig.ask("q1", T0);
        rig.sweep().await;
        let posts = rig.sent("chat.postMessage");
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0]["channel"], "D0DMCHAN");
        assert_eq!(
            posts[0]["metadata"],
            json!({
                "event_type": "fleet_item",
                "event_payload": { "kind": "question", "item": "q1", "generation": "0" },
            })
        );
        assert!(!sending(&rig));
        assert!(rig.sent("conversations.history").is_empty());
    });
}

// it: adopts its own marked message from a later history page instead of posting again
#[test]
fn adopts_a_message_found_in_the_history() {
    run(async {
        let rig = rig();
        rig.ask("q1", T0);
        leftover(&rig);
        rig.queue(
            "conversations.history",
            &history(&[marked("question", "q9", "B0BOT", "70.1")], "CUR"),
            "200 ",
        );
        rig.queue(
            "conversations.history",
            &history(&[marked("question", "q1", "B0BOT", "77.1")], ""),
            "200 ",
        );
        rig.wait_check();
        rig.sweep().await;
        assert!(rig.sent("chat.postMessage").is_empty());
        let post = rig
            .storage
            .slack_post_of(SlackKind::Question, "q1", "0")
            .unwrap()
            .expect("adopted");
        assert_eq!(
            (post.channel.as_str(), post.ts.as_str()),
            ("D0DMCHAN", "77.1")
        );
        assert!(!sending(&rig));
        let calls = history_calls(&rig);
        assert_eq!(calls.len(), 2);
        assert!(
            calls[0].contains("include_all_metadata=true"),
            "{}",
            calls[0]
        );
        assert!(calls[0].contains("channel=D0DMCHAN"), "{}", calls[0]);
        assert!(!calls[0].contains("oldest="), "{}", calls[0]);
        assert!(!calls[0].contains("latest="), "{}", calls[0]);
        assert!(calls[1].contains("cursor=CUR"), "{}", calls[1]);
    });
}

// it: ignores another app's message with the same metadata and posts
#[test]
fn ignores_another_apps_message_with_the_same_metadata() {
    run(async {
        let rig = rig();
        rig.ask("q1", T0);
        leftover(&rig);
        rig.queue(
            "conversations.history",
            &history(&[marked("question", "q1", "B0OTHER", "77.1")], ""),
            "200 ",
        );
        rig.wait_check();
        rig.sweep().await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        let post = rig
            .storage
            .slack_post_of(SlackKind::Question, "q1", "0")
            .unwrap()
            .expect("posted");
        assert_ne!(post.ts, "77.1");
        assert!(!sending(&rig));
    });
}

// it: posts when the history holds no marked message
#[test]
fn posts_when_the_history_has_nothing() {
    run(async {
        let rig = rig();
        rig.ask("q1", T0);
        leftover(&rig);
        rig.queue("conversations.history", &history(&[], ""), "200 ");
        rig.wait_check();
        rig.sweep().await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        assert!(!sending(&rig));
    });
}

// it: keeps the row and posts nothing while the history cannot be read
#[test]
fn a_history_error_posts_nothing_and_keeps_the_row() {
    run(async {
        let rig = rig();
        rig.ask("q1", T0);
        leftover(&rig);
        rig.queue(
            "conversations.history",
            r#"{"ok":false,"error":"internal_error"}"#,
            "200 ",
        );
        rig.wait_check();
        rig.sweep().await;
        assert!(rig.sent("chat.postMessage").is_empty());
        assert!(sending(&rig));
        rig.sweep().await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        assert!(!sending(&rig));
    });
}

// it: keeps the sending row after an HTTP 200 internal_error on a post
#[test]
fn an_internal_error_post_keeps_the_sending_row() {
    run(async {
        let rig = rig();
        rig.ask("q1", T0);
        rig.queue(
            "chat.postMessage",
            r#"{"ok":false,"error":"internal_error"}"#,
            "200 ",
        );
        rig.sweep().await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        assert!(sending(&rig));
    });
}

// it: never re-sends a post after a transient failure: the next sweep reconciles and adopts it
#[test]
fn a_transient_post_failure_is_reconciled_before_any_resend() {
    run(async {
        let rig = rig();
        rig.ask("q1", T0);
        rig.queue("chat.postMessage", "{}", "500 ");
        rig.sweep().await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        assert!(sending(&rig));
        rig.wait_check();
        rig.queue(
            "conversations.history",
            &history(&[marked("question", "q1", "B0BOT", "88.1")], ""),
            "200 ",
        );
        rig.sweep().await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        let post = rig
            .storage
            .slack_post_of(SlackKind::Question, "q1", "0")
            .unwrap()
            .expect("adopted");
        assert_eq!(post.ts, "88.1");
        assert!(!sending(&rig));
    });
}

// it: reconciles a sending row whose item is no longer selected: adopts or drops it, never posts
#[test]
fn an_orphan_sending_row_is_adopted_or_dropped_without_posting() {
    run(async {
        let rig = rig();
        leftover(&rig);
        rig.queue(
            "conversations.history",
            &history(&[marked("question", "q1", "B0BOT", "66.1")], ""),
            "200 ",
        );
        rig.wait_check();
        rig.sweep().await;
        assert!(rig.sent("chat.postMessage").is_empty());
        let post = rig
            .storage
            .slack_post_of(SlackKind::Question, "q1", "0")
            .unwrap()
            .expect("adopted");
        assert_eq!(post.ts, "66.1");
        assert!(!sending(&rig));

        let other = rig_with(base_config());
        leftover(&other);
        other.queue("conversations.history", &history(&[], ""), "200 ");
        other.wait_check();
        other.sweep().await;
        assert!(other.sent("chat.postMessage").is_empty());
        assert!(!sending(&other));
        assert!(
            other
                .storage
                .slack_post_of(SlackKind::Question, "q1", "0")
                .unwrap()
                .is_none()
        );
    });
}

// it: a missing scope on any method is logged once, fails that call and keeps the token
#[test]
fn a_missing_scope_on_a_post_is_logged_once_and_keeps_the_token() {
    run(async {
        let rig = rig();
        rig.ask("q1", T0);
        for _ in 0..2 {
            rig.queue(
                "chat.postMessage",
                r#"{"ok":false,"error":"missing_scope","needed":"chat:write"}"#,
                "200 ",
            );
        }
        rig.sweep().await;
        rig.sweep().await;
        let line = "slack: chat.postMessage needs a scope the app lacks; reinstall the app";
        assert_eq!(rig.log().matches(line).count(), 1, "{}", rig.log());
        assert!(!rig.log().contains("auth failed"));
        rig.sweep().await;
        assert_eq!(rig.sent("chat.postMessage").len(), 3);
        assert!(rig.sent("conversations.open").len() <= 1);
    });
}

// it: holds one post behind a 429 Retry-After across sweeps and waits the full delay
#[test]
fn a_rate_limited_post_waits_the_full_retry_after() {
    run(async {
        let rig = rig();
        rig.queue(
            "chat.postMessage",
            r#"{"ok":false,"error":"ratelimited"}"#,
            "429 600",
        );
        rig.ask("q1", T0);
        rig.hold.set(true);
        rig.slack.sweep().await;
        wait_for(|| rig.sleeps.borrow().contains(&Duration::from_secs(1))).await;
        for _ in 0..3 {
            rig.slack.sweep().await;
        }
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        rig.hold.set(false);
        wait_for(|| !rig.slack.busy()).await;
        assert_eq!(rig.sent("chat.postMessage").len(), 2);
        let total: u64 = rig.sleeps.borrow().iter().map(Duration::as_secs).sum();
        assert!(total >= 600, "{total}");
        let all = rig.storage.slack_posts_to_check().unwrap();
        assert_eq!(all.len(), 1);
    });
}

// it: updates a post once when its question is answered and sends nothing after
#[test]
fn an_answered_question_updates_its_post_once() {
    run(async {
        let rig = rig();
        rig.ask("q1", T0);
        rig.sweep().await;
        rig.answer("q1");
        rig.sweep().await;
        rig.sweep().await;
        let updates = rig.sent("chat.update");
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0]["channel"], "D0DMCHAN");
        assert_eq!(updates[0]["ts"], "1.000100");
        assert!(
            updates[0]["text"]
                .as_str()
                .unwrap()
                .contains("Answered: Yes")
        );
        let post = rig
            .storage
            .slack_post("D0DMCHAN", "1.000100")
            .unwrap()
            .unwrap();
        assert!(post.closed_at.is_some());
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
    });
}

// it: closes a post whose message is gone and goes on after an invalid update
#[test]
fn gone_closes_the_post_and_an_invalid_update_does_not_stop_the_next() {
    run(async {
        let rig = rig();
        rig.ask("q1", T0);
        rig.ask("q2", T0 + 1000);
        rig.ask("q3", T0 + 2000);
        rig.sweep().await;
        rig.answer("q1");
        rig.answer("q2");
        rig.answer("q3");
        rig.queue(
            "chat.update",
            r#"{"ok":false,"error":"invalid_blocks"}"#,
            "200 ",
        );
        rig.queue(
            "chat.update",
            r#"{"ok":false,"error":"message_not_found"}"#,
            "200 ",
        );
        rig.sweep().await;
        assert_eq!(rig.sent("chat.update").len(), 3);
        let closed = |ts: &str| {
            rig.storage
                .slack_post("D0DMCHAN", ts)
                .unwrap()
                .unwrap()
                .closed_at
                .is_some()
        };
        assert_eq!(
            (closed("1.000100"), closed("2.000100"), closed("3.000100")),
            (false, true, true)
        );
        assert_eq!(rig.log().matches("invalid_blocks").count(), 1);
        rig.sweep().await;
        assert_eq!(rig.sent("chat.update").len(), 4);
        rig.sweep().await;
        assert_eq!(rig.sent("chat.update").len(), 4);
    });
}

// it: keeps an update unsure when it only went through on a retry
#[test]
fn a_retried_update_stays_unsure() {
    run(async {
        let rig = rig();
        rig.proposal("p1", true);
        rig.sweep().await;
        let post = rig
            .storage
            .slack_post_of(SlackKind::Proposal, "p1", "")
            .unwrap()
            .unwrap();
        rig.storage
            .slack_set_mode(&post.channel, &post.ts, 0, SlackMode::Confirm)
            .unwrap();
        rig.queue("chat.update", "{}", "500 ");
        rig.sweep().await;
        assert_eq!(rig.sent("chat.update").len(), 2);
        let after = rig
            .storage
            .slack_post(&post.channel, &post.ts)
            .unwrap()
            .unwrap();
        assert_eq!(after.rendered_rev, 1);
        assert_eq!(after.unsure_at, Some(iso_string(T0)));
        rig.clock.set(T0 + 61_000);
        rig.sweep().await;
        assert_eq!(rig.sent("chat.update").len(), 3);
    });
}

// it: marks an update of unknown result unsure and re-renders it after 60 s
#[test]
fn an_unknown_update_is_rendered_again_after_sixty_seconds() {
    run(async {
        let rig = rig();
        rig.proposal("p1", true);
        rig.sweep().await;
        let post = rig
            .storage
            .slack_post_of(SlackKind::Proposal, "p1", "")
            .unwrap()
            .unwrap();
        let rev = rig
            .storage
            .slack_set_mode(&post.channel, &post.ts, 0, SlackMode::Confirm)
            .unwrap();
        assert_eq!(rev, Some(1));
        for _ in 0..4 {
            rig.queue("chat.update", "{}", "500 ");
        }
        rig.sweep().await;
        assert_eq!(rig.sent("chat.update").len(), 4);
        let seconds: Vec<u64> = rig
            .sleeps
            .borrow()
            .iter()
            .map(Duration::as_secs)
            .filter(|&s| s > 1)
            .collect();
        assert_eq!(seconds, [2, 4, 8]);
        let after = rig
            .storage
            .slack_post(&post.channel, &post.ts)
            .unwrap()
            .unwrap();
        assert_eq!(after.unsure_at, Some(iso_string(T0)));
        assert_eq!(after.rendered_rev, 0);
        rig.clock.set(T0 + 61_000);
        rig.sweep().await;
        assert_eq!(rig.sent("chat.update").len(), 5);
        let after = rig
            .storage
            .slack_post(&post.channel, &post.ts)
            .unwrap()
            .unwrap();
        assert_eq!((after.unsure_at, after.rendered_rev), (None, 1));
        rig.storage
            .slack_set_unsure(&post.channel, &post.ts, &iso_string(T0 + 61_000))
            .unwrap();
        rig.clock.set(T0 + 100_000);
        rig.sweep().await;
        assert_eq!(rig.sent("chat.update").len(), 5);
        rig.clock.set(T0 + 125_000);
        rig.sweep().await;
        assert_eq!(rig.sent("chat.update").len(), 6);
        let after = rig
            .storage
            .slack_post(&post.channel, &post.ts)
            .unwrap()
            .unwrap();
        assert_eq!(after.unsure_at, None);
    });
}

// it: posts a proposal the decider left to the owner and an unknown effect, not one the decider has not seen
#[test]
fn posts_only_proposals_the_decider_left() {
    run(async {
        let rig = rig();
        rig.proposal("p1", true);
        rig.proposal("p2", false);
        rig.proposal("p3", true);
        rig.storage
            .decide_proposal(
                "p3",
                ProposalStatus::Approved,
                &ProposalDecision {
                    at: iso_string(T0),
                    via: "cli".to_string(),
                    reason: None,
                    note: None,
                },
            )
            .unwrap();
        rig.storage.begin_effect("p3").unwrap();
        rig.storage
            .end_effect(
                "p3",
                fleet::storage::db::EffectEnd::Unknown,
                &fleet::storage::db::EffectFields::default(),
                &iso_string(T0),
            )
            .unwrap();
        rig.sweep().await;
        assert_eq!(rig.sent("chat.postMessage").len(), 2);
        let post = |kind, item: &str| rig.storage.slack_post_of(kind, item, "").unwrap();
        assert!(post(SlackKind::Proposal, "p1").is_some());
        assert!(post(SlackKind::Unknown, "p3").is_some());
        assert!(post(SlackKind::Proposal, "p2").is_none());
    });
}

fn reply(parts: &[&str]) -> Request {
    Request::Reply {
        channel: "D0DMCHAN".to_string(),
        thread_ts: "5.5".to_string(),
        parts: parts.iter().map(ToString::to_string).collect(),
        style: fleet::daemon::slack::ReplyStyle::Markdown,
        ack: None,
        private: false,
    }
}

// it: sends a private reply outside the DM to the owner's DM with a link to the request, and falls back to an ephemeral one
#[test]
fn a_private_reply_outside_the_dm_goes_to_the_owner_dm() {
    run(async {
        let private = |channel: &str| Request::Reply {
            channel: channel.to_string(),
            thread_ts: "5.5".to_string(),
            parts: vec!["Not started: no".to_string()],
            style: fleet::daemon::slack::ReplyStyle::Plain,
            ack: None,
            private: true,
        };
        let rig = rig();
        rig.slack.enqueue(private("C9"));
        rig.slack.enqueue(private("D0DMCHAN"));
        wait_for(|| !rig.slack.busy()).await;
        assert!(rig.sent("chat.postEphemeral").is_empty());
        let posted = rig.sent("chat.postMessage");
        assert_eq!(posted.len(), 2);
        assert_eq!(posted[0]["channel"], "D0DMCHAN");
        assert!(posted[0].get("thread_ts").is_none());
        assert_eq!(posted[0]["text"], "Not started: no");
        assert_eq!(
            posted[0]["blocks"][0]["elements"][0]["text"],
            "<https://team.slack.com/archives/C9/p55?thread_ts=5.5&cid=C9|Your request> in <#C9>"
        );
        assert_eq!(posted[1]["channel"], "D0DMCHAN");
        assert_eq!(posted[1]["thread_ts"], "5.5");
        assert_eq!(posted[1]["blocks"][0]["type"], "section");
        rig.slack.enqueue(Request::Reply {
            channel: "C9".to_string(),
            thread_ts: "5.5".to_string(),
            parts: vec!["Not started: no".to_string()],
            style: fleet::daemon::slack::ReplyStyle::Plain,
            ack: Some(fleet::daemon::slack::Ack {
                channel: "C9".to_string(),
                ts: "5.6".to_string(),
                ok: false,
                status: false,
            }),
            private: true,
        });
        wait_for(|| !rig.slack.busy()).await;
        assert_eq!(
            rig.sent("chat.postMessage")[2]["blocks"][0]["elements"][0]["text"],
            "<https://team.slack.com/archives/C9/p56?thread_ts=5.5&cid=C9|Your request> in <#C9>"
        );
        let reacted = rig.sent("reactions.add");
        assert_eq!(reacted.len(), 1);
        assert_eq!(reacted[0]["timestamp"], "5.6");
        assert_eq!(reacted[0]["name"], "x");
        let rig = rig_to(None);
        rig.queue(
            "conversations.open",
            r#"{"ok":false,"error":"cannot_dm_bot"}"#,
            "200 ",
        );
        rig.slack.enqueue(private("C9"));
        wait_for(|| !rig.slack.busy()).await;
        let ephemeral = rig.sent("chat.postEphemeral");
        assert_eq!(ephemeral.len(), 1);
        assert_eq!(ephemeral[0]["channel"], "C9");
        assert_eq!(ephemeral[0]["user"], "U0OWNER");
        assert_eq!(ephemeral[0]["thread_ts"], "5.5");
        assert!(rig.sent("chat.postMessage").is_empty());
    });
}

// it: sends reply parts in order and drops the rest after a lost one, without retrying it
#[test]
fn replies_part_by_part_and_stops_at_a_lost_part() {
    run(async {
        let rig = rig();
        rig.queue(
            "chat.postMessage",
            r#"{"ok":true,"channel":"D0DMCHAN","ts":"9.1"}"#,
            "200 ",
        );
        rig.queue("chat.postMessage", "{}", "500 ");
        rig.slack.enqueue(reply(&["one", "two"]));
        wait_for(|| !rig.slack.busy()).await;
        let sent = rig.sent("chat.postMessage");
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0]["text"], "one");
        assert_eq!(sent[1]["text"], "two");
        assert_eq!(sent[0]["thread_ts"], "5.5");
        assert_eq!(sent[0]["mrkdwn"], false);
        assert_eq!(
            sent[0]["blocks"],
            json!([{"type": "markdown", "text": "one"}])
        );
        assert!(rig.log().contains("slack: reply lost for 5.5"));
        rig.queue(
            "chat.postMessage",
            r#"{"ok":true,"channel":"D0DMCHAN","ts":"9.2"}"#,
            "200 ",
        );
        rig.queue(
            "chat.postMessage",
            r#"{"ok":false,"error":"invalid_blocks"}"#,
            "200 ",
        );
        rig.slack.enqueue(reply(&["a", "b", "c"]));
        wait_for(|| !rig.slack.busy()).await;
        assert_eq!(rig.sent("chat.postMessage").len(), 4);
        assert!(rig.log().contains("slack: reply lost for 5.5"));
    });
}

fn notice_marker(item: &str, ts: &str, root: Option<&str>) -> Value {
    let mut message = marked("notice", item, "B0BOT", ts);
    message["metadata"]["event_payload"]["generation"] = json!("");
    if let Some(root) = root {
        message["thread_ts"] = json!(root);
    }
    message
}

fn pending_notice(rig: &Rig) -> String {
    let keys = rig.storage.slack_sending_keys().expect("keys");
    assert_eq!(keys.len(), 1, "{keys:?}");
    assert_eq!(keys[0].0, SlackKind::Notice);
    keys[0].1.clone()
}

// it: checks an ambiguous reply in its thread and adopts it instead of posting it again
#[test]
fn an_ambiguous_reply_is_adopted_from_its_thread_and_not_reposted() {
    run(async {
        let rig = rig();
        rig.queue("chat.postMessage", "{}", "500 ");
        rig.slack.enqueue(reply(&["one"]));
        wait_for(|| !rig.slack.busy()).await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        let item = pending_notice(&rig);
        assert!(item.starts_with("5.5/reply:"), "{item}");
        rig.queue(
            "conversations.replies",
            &history(&[notice_marker(&item, "6.1", Some("5.5"))], ""),
            "200 ",
        );
        rig.wait_check();
        rig.sweep().await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        assert!(rig.storage.slack_sending_keys().unwrap().is_empty());
        assert!(rig.log().contains("reply lost for 5.5"));
    });
}

// it: an ambiguous reply the thread does not show is dropped, never reposted
#[test]
fn an_ambiguous_reply_the_thread_lacks_is_dropped_without_a_repost() {
    run(async {
        let rig = rig();
        rig.queue("chat.postMessage", "{}", "500 ");
        rig.slack.enqueue(reply(&["one"]));
        wait_for(|| !rig.slack.busy()).await;
        rig.sweep().await;
        assert_eq!(rig.slack.checks_pending(), 1);
        rig.queue("conversations.replies", &history(&[], ""), "200 ");
        rig.wait_check();
        rig.sweep().await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        assert!(rig.storage.slack_sending_keys().unwrap().is_empty());
    });
}

// it: never re-sends a reply part after an ambiguous internal_error
#[test]
fn an_ambiguous_reply_error_is_not_resent() {
    run(async {
        let rig = rig();
        rig.queue(
            "chat.postMessage",
            r#"{"ok":false,"error":"internal_error"}"#,
            "200 ",
        );
        rig.slack.enqueue(reply(&["one"]));
        wait_for(|| !rig.slack.busy()).await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        assert!(rig.log().contains("slack: reply lost for 5.5"));
    });
}

// it: reads the token once, keeps it out of logs and rows, and does nothing without one
#[test]
fn keeps_the_token_out_of_logs_and_rows_and_idles_without_one() {
    run(async {
        let rig = rig();
        rig.ask("q1", T0);
        rig.sweep().await;
        rig.answer("q1");
        rig.sweep().await;
        assert!(!rig.log().contains(TOKEN));
        let rows = fs::read(rig._db.path().join("fleet.sqlite")).unwrap();
        assert!(!String::from_utf8_lossy(&rows).contains(TOKEN));
        assert!(rig.fake.read("security.args").contains("fleet-slack-bot"));
        rig.slack.stop().await;
    });
    run(async {
        let rig = rig();
        fs::remove_file(rig.fake.path("key")).unwrap();
        rig.ask("q1", T0);
        rig.sweep().await;
        rig.sweep().await;
        assert!(rig.sent("chat.postMessage").is_empty());
        let log = rig.log();
        assert_eq!(log.matches("no valid bot token").count(), 1);
    });
}

// it: creates no Slack service, and runs no curl or security, without a [slack] table
#[test]
fn the_daemon_creates_nothing_without_a_slack_table() {
    run(async {
        for (slack, expected) in [(false, false), (true, true)] {
            let fake = fake();
            write_script(&fake.path("curl"), CURL);
            fake.key(&format!("{TOKEN}\n"));
            let toml = format!(
                "timezone = \"Europe/Paris\"\n[binaries]\nnode = \"/usr/bin/true\"\nherdr = \"/usr/bin/true\"\nclaude = \"/usr/bin/true\"\ncurl = \"{}\"\nsecurity = \"{}\"\n{}",
                fake.path("curl").display(),
                fake.path("security").display(),
                if slack {
                    "[slack]\nowner = \"U0OWNER\"\n"
                } else {
                    ""
                },
            );
            let setup = Setup::with_fleet(write_fleet(FleetFixture {
                toml: Some(toml),
                ..FleetFixture::default()
            }));
            let mut options = setup.options();
            options.log = Some(Rc::new(|_| {}));
            options.interrupt_sweep_ms = Some(50);
            let daemon = start_daemon(options).await.expect("start");
            tokio::time::sleep(Duration::from_millis(400)).await;
            daemon.stop().await.expect("stop");
            assert_eq!(
                fake.path("security.args").exists(),
                expected,
                "slack table: {slack}"
            );
            assert!(!fake.path("n").exists());
        }
    });
}

// it: posts no thread-ready PR any more
#[test]
fn posts_no_thread_ready_pr() {
    run(async {
        let rig = rig();
        let storage = &rig.storage;
        storage
            .record_thread(&NewThread {
                id: "t1".to_string(),
                project: "p1".to_string(),
                slug: "s-t1".to_string(),
                repo: Some("/r".to_string()),
                dir: "/d/t1".to_string(),
                task: "t".to_string(),
                created_by: "owner".to_string(),
                kind: None,
                parent: None,
                model: None,
                effort: None,
                harness: None,
                profile: None,
                done_when: None,
            })
            .expect("thread");
        storage
            .prepare_thread("t1", Some(("fleet/t1", "origin/main")))
            .expect("prepare");
        storage
            .set_thread_state("t1", ThreadState::Sleeping, &ThreadFields::default())
            .expect("state");
        storage
            .set_thread_pr(
                "t1",
                Some(&ThreadPr {
                    number: 7,
                    url: "https://example.test/t1/pull/7".to_string(),
                    state: PrState::Open,
                    waiting: Some("awaiting review".to_string()),
                }),
            )
            .expect("pr");
        storage
            .set_thread_ready("t1", Some(&"a".repeat(40)))
            .expect("ready");
        rig.sweep().await;
        assert!(rig.sent("chat.postMessage").is_empty());
    });
}

// it: posts each owner event once, closes it in place with its outcome, and posts a PR ending closed
#[test]
fn posts_each_owner_event_once_closes_it_in_place_and_posts_an_ending_closed() {
    run(async {
        use fleet::storage::db::EventKind;
        let rig = rig();
        let storage = &rig.storage;
        let at = iso_string(T0);
        let mut body = crate::support::pr_body(7, "<!channel> *Fix* <https://evil|it>");
        body["items"] = json!([{
            "who": "alice", "what": "inline", "text": "<!here> rename `x`",
            "url": "https://github.com/o/r/pull/7#r1",
        }]);
        body["more"] = json!(0);
        let feedback =
            crate::support::owner_event(storage, EventKind::Feedback, "o/r#7", body, &at);
        rig.sweep().await;
        rig.sweep().await;
        let posts = rig.sent("chat.postMessage");
        assert_eq!(posts.len(), 1);
        let text = posts[0].to_string();
        assert!(text.contains("Review feedback on PR #7"), "{text}");
        assert!(text.contains("Handle feedback"), "{text}");
        assert!(text.contains("start:0"), "{text}");
        assert!(!text.contains("\"mrkdwn\""), "{text}");
        assert!(!text.contains("\"markdown\""), "{text}");
        let post = storage
            .slack_post_of(SlackKind::Event, &feedback, "")
            .unwrap()
            .unwrap();
        assert!(post.closed_at.is_none());
        storage
            .close_event(&feedback, "Thread pushed abc1234", &at)
            .expect("close");
        rig.sweep().await;
        let updates = rig.sent("chat.update");
        assert_eq!(updates.len(), 1);
        let text = updates[0].to_string();
        assert!(text.contains("Thread pushed abc1234"), "{text}");
        assert!(!text.contains("Handle feedback"), "{text}");
        assert!(
            storage
                .slack_post_of(SlackKind::Event, &feedback, "")
                .unwrap()
                .unwrap()
                .closed_at
                .is_some()
        );
        let mut ended = crate::support::pr_body(7, "Fix it");
        ended["merged"] = json!(true);
        let ending = crate::support::owner_event(storage, EventKind::Ended, "o/r#7", ended, &at);
        rig.sweep().await;
        rig.sweep().await;
        let posts = rig.sent("chat.postMessage");
        assert_eq!(posts.len(), 2);
        assert!(posts[1].to_string().contains("PR #7 merged"));
        assert!(
            storage
                .slack_post_of(SlackKind::Event, &ending, "")
                .unwrap()
                .unwrap()
                .closed_at
                .is_some()
        );
        assert_eq!(rig.sent("chat.update").len(), 1);
    });
}

#[test]
fn notification_events_share_a_confirmed_root_but_questions_keep_their_own_root() {
    use fleet::storage::db::EventKind;
    run(async {
        let rig = rig();
        let at = iso_string(T0);
        let first = crate::support::owner_event(
            &rig.storage,
            EventKind::Ready,
            "o/r#7",
            crate::support::pr_body(7, "Ready"),
            &at,
        );
        rig.sweep().await;
        let root = rig
            .storage
            .slack_post_of(SlackKind::Event, &first, "")
            .unwrap()
            .unwrap()
            .ts;
        let mut ended = crate::support::pr_body(7, "Finished");
        ended["merged"] = json!(true);
        crate::support::owner_event(&rig.storage, EventKind::Ended, "o/r#7", ended, &at);
        rig.ask("independent", T0);
        rig.sweep().await;
        let posts = rig.sent("chat.postMessage");
        let end = posts
            .iter()
            .find(|p| p["metadata"]["event_payload"]["kind"] == "event" && p["thread_ts"] == root)
            .unwrap();
        assert!(end["reply_broadcast"].is_null());
        let question = posts
            .iter()
            .find(|p| p["metadata"]["event_payload"]["kind"] == "question")
            .unwrap();
        assert!(question["thread_ts"].is_null());
    });
}

#[test]
fn grouped_actionable_events_broadcast_in_channels_and_keep_individual_metadata() {
    use fleet::storage::db::EventKind;
    run(async {
        let rig = rig_to(Some("C0CHAN"));
        let at = iso_string(T0);
        rig.queue(
            "chat.postMessage",
            r#"{"ok":true,"channel":"C0CHAN","ts":"10.0"}"#,
            "200 ",
        );
        crate::support::owner_event(
            &rig.storage,
            EventKind::Ready,
            "o/r#7",
            crate::support::pr_body(7, "Ready"),
            &at,
        );
        rig.sweep().await;
        rig.queue(
            "chat.postMessage",
            r#"{"ok":true,"channel":"C0CHAN","ts":"11.0"}"#,
            "200 ",
        );
        let red = crate::support::owner_event(
            &rig.storage,
            EventKind::Red,
            "o/r#7",
            crate::support::pr_body(7, "CI failed"),
            &at,
        );
        rig.sweep().await;
        let posts = rig.sent("chat.postMessage");
        let reply = posts.last().unwrap();
        assert_eq!(reply["thread_ts"], "10.0");
        assert_eq!(reply["reply_broadcast"], true);
        assert_eq!(reply["metadata"]["event_payload"]["item"], red);
        assert!(
            reply["blocks"]
                .as_array()
                .unwrap()
                .iter()
                .any(|b| b["type"] == "actions")
        );
        rig.storage.close_event(&red, "Fixed", &at).unwrap();
        rig.sweep().await;
        assert_eq!(rig.sent("chat.update").last().unwrap()["ts"], "11.0");
    });
}

#[test]
fn a_deleted_group_root_is_retired_and_the_event_posts_as_a_new_root() {
    use fleet::storage::db::EventKind;
    run(async {
        let rig = rig_to(Some("C0CHAN"));
        let at = iso_string(T0);
        rig.queue(
            "chat.postMessage",
            r#"{"ok":true,"channel":"C0CHAN","ts":"10.0"}"#,
            "200 ",
        );
        let first = crate::support::owner_event(
            &rig.storage,
            EventKind::Ready,
            "o/r#7",
            crate::support::pr_body(7, "Ready"),
            &at,
        );
        rig.sweep().await;
        let red = crate::support::owner_event(
            &rig.storage,
            EventKind::Red,
            "o/r#7",
            crate::support::pr_body(7, "Red"),
            &at,
        );
        rig.queue(
            "chat.postMessage",
            r#"{"ok":false,"error":"thread_not_found"}"#,
            "200 ",
        );
        rig.sweep().await;
        assert_eq!(
            rig.sent("chat.postMessage").last().unwrap()["thread_ts"],
            "10.0"
        );
        assert!(
            rig.storage
                .slack_sending(SlackKind::Event, &red, "")
                .unwrap()
                .is_none()
        );
        rig.queue(
            "chat.postMessage",
            r#"{"ok":true,"channel":"C0CHAN","ts":"12.0"}"#,
            "200 ",
        );
        rig.sweep().await;
        assert!(rig.sent("chat.postMessage").last().unwrap()["thread_ts"].is_null());
        assert_eq!(
            rig.storage
                .slack_post_of(SlackKind::Event, &red, "")
                .unwrap()
                .unwrap()
                .ts,
            "12.0"
        );
        assert!(
            rig.storage
                .slack_post_of(SlackKind::Event, &first, "")
                .unwrap()
                .is_some()
        );
    });
}

#[test]
fn a_group_root_in_another_channel_is_never_reused() {
    use fleet::daemon::notification_groups::event_subject;
    use fleet::storage::db::{EventKind, NewSlackPost, SlackNotificationRoute};
    run(async {
        let rig = rig_to(Some("C0CHAN"));
        let at = iso_string(T0);
        let first = crate::support::owner_event(
            &rig.storage,
            EventKind::Ready,
            "o/r#7",
            crate::support::pr_body(7, "Ready"),
            &at,
        );
        let event = rig.storage.event(&first).unwrap().unwrap();
        rig.storage
            .begin_slack_notification_sending(
                &first,
                &SlackNotificationRoute {
                    channel: "COTHER".into(),
                    subject: event_subject(&rig.storage, &event).unwrap(),
                    root_ts: None,
                    created_at: at.clone(),
                },
            )
            .unwrap();
        rig.storage
            .insert_slack_post(&NewSlackPost {
                channel: "COTHER".into(),
                ts: "10.0".into(),
                kind: SlackKind::Event,
                item: first,
                thread: None,
                generation: "".into(),
                posted_at: at.clone(),
            })
            .unwrap();
        crate::support::owner_event(
            &rig.storage,
            EventKind::Red,
            "o/r#7",
            crate::support::pr_body(7, "Red"),
            &at,
        );
        rig.sweep().await;
        let posts = rig.sent("chat.postMessage");
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0]["channel"], "C0CHAN");
        assert!(posts[0]["thread_ts"].is_null());
    });
}

#[test]
fn definitive_reply_failure_can_rebind_after_root_expiry_and_distinct_prs_stay_separate() {
    use fleet::storage::db::EventKind;
    run(async {
        let rig = rig();
        let at = iso_string(T0);
        crate::support::owner_event(
            &rig.storage,
            EventKind::Ready,
            "o/r#7",
            crate::support::pr_body(7, "Ready"),
            &at,
        );
        rig.sweep().await;
        let red = crate::support::owner_event(
            &rig.storage,
            EventKind::Red,
            "o/r#7",
            crate::support::pr_body(7, "Red"),
            &at,
        );
        rig.queue(
            "chat.postMessage",
            r#"{"ok":false,"error":"invalid_blocks"}"#,
            "200 ",
        );
        rig.sweep().await;
        assert!(
            rig.storage
                .slack_sending(SlackKind::Event, &red, "")
                .unwrap()
                .is_none()
        );
        assert!(
            rig.storage
                .slack_notification_route(&red)
                .unwrap()
                .unwrap()
                .root_ts
                .is_some()
        );
        rig.clock.set(T0 + 25 * 60 * 60 * 1000);
        rig.sweep().await;
        let sent = rig.sent("chat.postMessage");
        assert!(sent.last().unwrap()["thread_ts"].is_null());
        assert!(
            rig.storage
                .slack_notification_route(&red)
                .unwrap()
                .unwrap()
                .root_ts
                .is_none()
        );
        let mut other = crate::support::pr_body(7, "Other repository");
        other["repo"] = json!("other/r");
        let other_id = crate::support::owner_event(
            &rig.storage,
            EventKind::Ready,
            "other/r#7",
            other,
            &iso_string(rig.clock.get()),
        );
        rig.sweep().await;
        let sent = rig.sent("chat.postMessage");
        assert!(sent.last().unwrap()["thread_ts"].is_null());
        assert!(
            rig.storage
                .slack_notification_route(&other_id)
                .unwrap()
                .unwrap()
                .root_ts
                .is_none()
        );
    });
}

#[test]
fn ambiguous_event_reply_is_adopted_from_its_persisted_root_after_the_group_window() {
    use fleet::storage::db::{EventKind, SlackNotificationRoute};
    run(async {
        let rig = rig();
        let at = iso_string(T0);
        let id = crate::support::owner_event(
            &rig.storage,
            EventKind::Red,
            "o/r#7",
            crate::support::pr_body(7, "Red"),
            &at,
        );
        rig.storage
            .begin_slack_notification_sending(
                &id,
                &SlackNotificationRoute {
                    channel: "D0DMCHAN".into(),
                    subject: "pr".into(),
                    root_ts: Some("10.0".into()),
                    created_at: at,
                },
            )
            .unwrap();
        rig.clock.set(T0 + 25 * 60 * 60 * 1000);
        let mut message = marked("event", &id, "B0BOT", "11.0");
        message["metadata"]["event_payload"]["generation"] = json!("");
        message["thread_ts"] = json!("10.0");
        rig.queue("conversations.replies", &history(&[message], ""), "200 ");
        rig.wait_check();
        rig.sweep().await;
        assert!(rig.sent("chat.postMessage").is_empty());
        assert_eq!(
            rig.storage
                .slack_post_of(SlackKind::Event, &id, "")
                .unwrap()
                .unwrap()
                .ts,
            "11.0"
        );
        assert!(
            rig.storage
                .slack_sending(SlackKind::Event, &id, "")
                .unwrap()
                .is_none()
        );
        assert!(rig.sent("conversations.history").is_empty());
        assert!(
            rig.sent("conversations.replies")[0]
                .to_string()
                .contains("ts=10.0")
        );
    });
}

#[test]
fn ambiguous_event_reply_recovers_when_reconciliation_finds_the_root_deleted() {
    use fleet::daemon::notification_groups::event_subject;
    use fleet::storage::db::{EventKind, SlackNotificationRoute};
    run(async {
        let rig = rig_to(Some("C0CHAN"));
        let at = iso_string(T0);
        rig.queue(
            "chat.postMessage",
            r#"{"ok":true,"channel":"C0CHAN","ts":"10.0"}"#,
            "200 ",
        );
        crate::support::owner_event(
            &rig.storage,
            EventKind::Ready,
            "o/r#7",
            crate::support::pr_body(7, "Ready"),
            &at,
        );
        rig.sweep().await;
        let id = crate::support::owner_event(
            &rig.storage,
            EventKind::Red,
            "o/r#7",
            crate::support::pr_body(7, "Red"),
            &at,
        );
        let event = rig.storage.event(&id).unwrap().unwrap();
        rig.storage
            .begin_slack_notification_sending(
                &id,
                &SlackNotificationRoute {
                    channel: "C0CHAN".into(),
                    subject: event_subject(&rig.storage, &event).unwrap(),
                    root_ts: Some("10.0".into()),
                    created_at: at,
                },
            )
            .unwrap();
        rig.queue(
            "conversations.replies",
            r#"{"ok":false,"error":"thread_not_found"}"#,
            "200 ",
        );
        rig.wait_check();
        rig.sweep().await;
        rig.sweep().await;
        let posts = rig.sent("chat.postMessage");
        assert_eq!(posts.len(), 2);
        assert!(posts[1]["thread_ts"].is_null());
        assert!(
            rig.storage
                .slack_sending(SlackKind::Event, &id, "")
                .unwrap()
                .is_none()
        );
        assert_eq!(rig.sent("conversations.replies").len(), 1);
    });
}

fn check_ambiguous_event_pages(root: Option<&str>) {
    use fleet::storage::db::{EventKind, SlackNotificationRoute};
    run(async {
        let rig = rig();
        let id = crate::support::owner_event(
            &rig.storage,
            EventKind::Red,
            "o/r#7",
            crate::support::pr_body(7, "Red"),
            &iso_string(T0),
        );
        rig.storage
            .begin_slack_notification_sending(
                &id,
                &SlackNotificationRoute {
                    channel: "D0DMCHAN".into(),
                    subject: "pr".into(),
                    root_ts: root.map(str::to_string),
                    created_at: iso_string(T0),
                },
            )
            .unwrap();
        rig.clock.set(T0 + 61_000);
        rig.wait_check();
        let method = if root.is_some() {
            "conversations.replies"
        } else {
            "conversations.history"
        };
        for response in [
            r#"{"ok":true,"messages":[],"has_more":true}"#,
            r#"{"ok":true}"#,
        ] {
            rig.queue(method, response, "200 ");
            rig.sweep().await;
            assert!(rig.sent("chat.postMessage").is_empty());
            assert!(
                rig.storage
                    .slack_sending(SlackKind::Event, &id, "")
                    .unwrap()
                    .is_some()
            );
        }
        let mut message = marked("event", &id, "B0BOT", "11.0");
        message["metadata"]["event_payload"]["generation"] = json!("");
        if let Some(root) = root {
            message["thread_ts"] = json!(root);
        }
        rig.queue(method, &history(&[message], ""), "200 ");
        rig.sweep().await;
        assert!(rig.sent("chat.postMessage").is_empty());
        assert_eq!(
            rig.storage
                .slack_post_of(SlackKind::Event, &id, "")
                .unwrap()
                .unwrap()
                .ts,
            "11.0"
        );
    });
}

#[test]
fn ambiguous_event_reply_never_resends_from_an_incomplete_or_malformed_page() {
    check_ambiguous_event_pages(Some("10.0"));
}

#[test]
fn ambiguous_event_root_never_resends_from_an_incomplete_or_malformed_page() {
    check_ambiguous_event_pages(None);
}

#[test]
fn an_unknown_root_only_holds_later_events_for_fifteen_minutes() {
    use fleet::daemon::notification_groups::event_subject;
    use fleet::storage::db::{EventKind, SlackNotificationRoute};
    run(async {
        let rig = rig();
        let at = iso_string(T0);
        let id = crate::support::owner_event(
            &rig.storage,
            EventKind::Ready,
            "o/r#7",
            crate::support::pr_body(7, "First"),
            &at,
        );
        let ev = rig.storage.event(&id).unwrap().unwrap();
        rig.storage
            .begin_slack_notification_sending(
                &id,
                &SlackNotificationRoute {
                    channel: "D0DMCHAN".into(),
                    subject: event_subject(&rig.storage, &ev).unwrap(),
                    root_ts: None,
                    created_at: at.clone(),
                },
            )
            .unwrap();
        crate::support::owner_event(
            &rig.storage,
            EventKind::Feedback,
            "o/r#7",
            crate::support::pr_body(7, "Second"),
            &at,
        );
        rig.queue(
            "conversations.history",
            r#"{"ok":false,"error":"missing_scope"}"#,
            "200 ",
        );
        rig.sweep().await;
        assert!(rig.sent("chat.postMessage").is_empty());
        rig.clock.set(T0 + 10 * 60 * 1000);
        rig.queue(
            "conversations.history",
            r#"{"ok":false,"error":"missing_scope"}"#,
            "200 ",
        );
        rig.sweep().await;
        assert!(rig.sent("chat.postMessage").is_empty());
        rig.clock.set(T0 + 15 * 60 * 1000);
        rig.queue(
            "conversations.history",
            r#"{"ok":false,"error":"missing_scope"}"#,
            "200 ",
        );
        crate::support::owner_event(
            &rig.storage,
            EventKind::Red,
            "o/r#7",
            crate::support::pr_body(7, "Later"),
            &iso_string(rig.clock.get()),
        );
        rig.sweep().await;
        assert!(!rig.sent("chat.postMessage").is_empty());
        assert!(
            rig.storage
                .slack_sending(SlackKind::Event, &id, "")
                .unwrap()
                .is_some()
        );
    });
}

// it: posts a report once with its agent, trigger and text, and no buttons
#[test]
fn posts_a_report_once_without_buttons() {
    run(async {
        let rig = rig();
        let body = json!({"agent": "scout", "trigger": "daily", "text": "All quiet."});
        let at = iso_string(T0);
        assert!(
            rig.storage
                .record_report("r1", "tick:scout:daily:1", &body, &at)
                .expect("report")
        );
        rig.sweep().await;
        rig.sweep().await;
        let posts = rig.sent("chat.postMessage");
        assert_eq!(posts.len(), 1);
        let text = posts[0].to_string();
        assert!(
            text.contains("Report · scout · daily · All quiet."),
            "{text}"
        );
        assert!(!text.contains("scout daily"), "{text}");
        assert!(!text.contains("\"actions\""), "{text}");
    });
}

// it: posts an approval born closed once, with its reviewed head and no action
#[test]
fn posts_an_approval_once_without_buttons() {
    run(async {
        use fleet::storage::db::EventKind;
        let rig = rig();
        let mut body = crate::support::pr_body(7, "Fix it");
        body["reviewer"] = json!("colleague");
        body["head"] = json!("a".repeat(40));
        let id = crate::support::owner_event(
            &rig.storage,
            EventKind::Approved,
            "o/r#7",
            body,
            &iso_string(T0),
        );
        assert!(rig.storage.event(&id).unwrap().unwrap().closed_at.is_some());
        rig.sweep().await;
        rig.sweep().await;
        let posts = rig.sent("chat.postMessage");
        assert_eq!(posts.len(), 1);
        let text = posts[0].to_string();
        assert!(text.contains("approved by colleague"));
        assert!(text.contains(&"a".repeat(40)));
        assert!(!text.contains("\"actions\""));
        assert!(
            rig.storage
                .slack_post_of(SlackKind::Event, &id, "")
                .unwrap()
                .unwrap()
                .closed_at
                .is_some()
        );
    });
}

// it: posts a question unanswered for 15 min like an escalated one, then re-renders it on escalation
#[test]
fn posts_a_question_waiting_15_min_and_rerenders_it_on_escalation() {
    run(async {
        let rig = rig();
        rig.storage
            .ask_question(
                &NewQuestion {
                    id: "q1".to_string(),
                    from: QuestionFrom::Agent("alpha".to_string()),
                    project: None,
                    chain: "q1".to_string(),
                    digest: "q1".to_string(),
                    session_id: None,
                    text: "may I q1?".to_string(),
                    options: vec![QuestionOption {
                        key: "a".to_string(),
                        label: "Yes".to_string(),
                    }],
                    created_at: iso_string(T0 - 14 * 60_000),
                },
                false,
                false,
            )
            .expect("ask");
        rig.sweep().await;
        assert!(rig.sent("chat.postMessage").is_empty());
        rig.clock.set(T0 + 60_000);
        rig.sweep().await;
        let posts = rig.sent("chat.postMessage");
        assert_eq!(posts.len(), 1);
        assert!(posts[0].to_string().contains("answer:0:1"));
        rig.escalate("q1");
        rig.sweep().await;
        let updates = rig.sent("chat.update");
        assert_eq!(updates.len(), 1);
        assert!(updates[0].to_string().contains("needs you"));
    });
}

fn day_at(hour: i64, minute: i64) -> i64 {
    T0 - (17 * 3600 + 46 * 60 + 40) * 1000 + (hour * 60 + minute) * 60_000
}

fn quiet_rig(window: (u16, u16)) -> Rig {
    rig_with(SlackConfig {
        quiet: Some(window),
        ..base_config()
    })
}

fn digest_rig() -> Rig {
    rig_with(SlackConfig {
        digest: vec!["red".to_string()],
        ..base_config()
    })
}

fn red_at(rig: &Rig, number: i64) -> String {
    crate::support::owner_event(
        &rig.storage,
        fleet::storage::db::EventKind::Red,
        &format!("o/r#{number}"),
        crate::support::pr_body(number, &format!("Fix {number}")),
        &iso_string(T0),
    )
}

async fn sweep_at(rig: &Rig, at: i64) {
    rig.clock.set(at);
    rig.sweep().await;
}

// it: holds an event inside the quiet window, start minute included and end minute excluded, and posts it after
#[test]
fn quiet_window_holds_an_event_until_it_ends() {
    run(async {
        let rig = quiet_rig((60, 120));
        red_at(&rig, 7);
        sweep_at(&rig, day_at(1, 0)).await;
        sweep_at(&rig, day_at(1, 59)).await;
        assert!(rig.sent("chat.postMessage").is_empty());
        sweep_at(&rig, day_at(2, 0)).await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);

        let before = quiet_rig((60, 120));
        red_at(&before, 7);
        sweep_at(&before, day_at(0, 59)).await;
        assert_eq!(before.sent("chat.postMessage").len(), 1);
    });
}

// it: drops an event whose retry lands inside the quiet window and posts it once the window ends
#[test]
fn a_rate_limited_event_retry_inside_the_window_is_not_posted() {
    run(async {
        let rig = quiet_rig((60, 120));
        red_at(&rig, 7);
        rig.queue(
            "chat.postMessage",
            r#"{"ok":false,"error":"ratelimited"}"#,
            "429 5",
        );
        rig.clock.set(day_at(0, 59));
        rig.hold.set(true);
        rig.slack.sweep().await;
        wait_for(|| rig.sleeps.borrow().contains(&Duration::from_secs(1))).await;
        rig.clock.set(day_at(1, 0));
        rig.hold.set(false);
        wait_for(|| !rig.slack.busy()).await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        sweep_at(&rig, day_at(1, 30)).await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        rig.queue("conversations.history", &history(&[], ""), "200 ");
        sweep_at(&rig, day_at(2, 0)).await;
        assert_eq!(rig.sent("chat.postMessage").len(), 2);
    });
}

// it: drops a progress retry that lands inside the quiet window
#[test]
fn a_rate_limited_progress_retry_inside_the_window_is_not_posted() {
    run(async {
        let rig = rig_with(SlackConfig {
            progress: true,
            quiet: Some((60, 120)),
            ..base_config()
        });
        start_thread(&rig, "th-1", "fix-1", None, None);
        rig.queue(
            "chat.postMessage",
            r#"{"ok":false,"error":"ratelimited"}"#,
            "429 5",
        );
        let midnight = fleet::time::now_ms() - fleet::time::now_ms().rem_euclid(86_400_000);
        rig.clock.set(midnight + 59 * 60_000);
        rig.hold.set(true);
        rig.slack.sweep().await;
        wait_for(|| rig.sleeps.borrow().contains(&Duration::from_secs(1))).await;
        rig.clock.set(midnight + 60 * 60_000);
        rig.hold.set(false);
        wait_for(|| !rig.slack.busy()).await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
    });
}

// it: wraps the quiet window over midnight
#[test]
fn quiet_window_wraps_over_midnight() {
    run(async {
        let rig = quiet_rig((22 * 60, 7 * 60));
        red_at(&rig, 7);
        sweep_at(&rig, day_at(23, 30)).await;
        sweep_at(&rig, day_at(6, 59)).await;
        assert!(rig.sent("chat.postMessage").is_empty());
        sweep_at(&rig, day_at(7, 0)).await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
    });
}

// it: posts a question during the quiet window
#[test]
fn a_question_is_posted_during_quiet() {
    run(async {
        let rig = quiet_rig((17 * 60, 18 * 60));
        rig.ask("q1", T0);
        red_at(&rig, 7);
        sweep_at(&rig, T0).await;
        let posts = rig.sent("chat.postMessage");
        assert_eq!(posts.len(), 1);
        assert!(posts[0].to_string().contains("may I q1?"));
    });
}

// it: never posts an event that closed during the quiet window
#[test]
fn an_event_closed_during_quiet_is_never_posted() {
    run(async {
        let rig = quiet_rig((60, 120));
        let id = red_at(&rig, 7);
        sweep_at(&rig, day_at(1, 30)).await;
        rig.storage
            .close_event(&id, "Fixed", &iso_string(day_at(1, 40)))
            .expect("close");
        sweep_at(&rig, day_at(2, 0)).await;
        sweep_at(&rig, day_at(3, 0)).await;
        assert!(rig.sent("chat.postMessage").is_empty());
    });
}

// it: never posts a muted class
#[test]
fn a_muted_class_is_never_posted() {
    run(async {
        let rig = rig_with(SlackConfig {
            mute: vec!["red".to_string()],
            digest: vec!["red".to_string()],
            ..base_config()
        });
        red_at(&rig, 7);
        sweep_at(&rig, day_at(10, 0)).await;
        assert!(rig.sent("chat.postMessage").is_empty());
        assert!(rig.storage.digest_pending().expect("pending").is_empty());
    });
}

fn digest_lines(post: &Value) -> Vec<String> {
    post["blocks"][1]["elements"][0]["elements"]
        .as_array()
        .expect("list")
        .iter()
        .map(|item| {
            item["elements"][0]["text"]
                .as_str()
                .expect("text")
                .to_string()
        })
        .collect()
}

// it: never retries the digest post in the call, and posts the pending lines next sweep
#[test]
fn a_transient_digest_failure_is_not_retried_in_the_call() {
    run(async {
        let rig = digest_rig();
        red_at(&rig, 7);
        sweep_at(&rig, day_at(8, 59)).await;
        rig.queue("chat.postMessage", "{}", "500 ");
        sweep_at(&rig, day_at(9, 0)).await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        assert_eq!(rig.storage.digest_pending().expect("pending").len(), 1);
        sweep_at(&rig, day_at(9, 1)).await;
        assert_eq!(rig.sent("chat.postMessage").len(), 2);
        assert!(rig.storage.digest_pending().expect("pending").is_empty());
    });
}

// it: posts digest events as one message at digest_at and not before
#[test]
fn digest_events_post_as_one_message_at_digest_at() {
    run(async {
        let rig = digest_rig();
        red_at(&rig, 7);
        red_at(&rig, 8);
        sweep_at(&rig, day_at(8, 59)).await;
        assert!(rig.sent("chat.postMessage").is_empty());
        assert_eq!(rig.storage.digest_pending().expect("pending").len(), 2);
        sweep_at(&rig, day_at(9, 0)).await;
        let posts = rig.sent("chat.postMessage");
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0]["blocks"][0]["text"]["text"], "Digest");
        assert_eq!(
            digest_lines(&posts[0]),
            ["CI failed on PR #7 · Fix 7", "CI failed on PR #8 · Fix 8"]
        );
        assert_eq!(posts[0]["text"], "fleet digest · 2 items");
        assert!(rig.storage.digest_pending().expect("pending").is_empty());
    });
}

fn twice_daily_config() -> SlackConfig {
    fleet::config::schema::parse_fleet_toml(&json!({
        "timezone": "UTC",
        "binaries": {"node": "/bin/node", "herdr": "/bin/herdr"},
        "slack": {
            "owner": "U0OWNER",
            "digest": ["approved", "pr-ready", "feedback", "red", "ended", "idle", "thread", "ticket", "budget", "report"],
            "digest_at": ["17:00", "09:00"]
        }
    }))
    .expect("two digest times")
    .slack
    .expect("slack")
}

#[test]
fn pr_ready_is_captured_and_the_digest_posts_at_both_times() {
    run(async {
        let rig = rig_with(twice_daily_config());
        let id = crate::support::owner_event(
            &rig.storage,
            fleet::storage::db::EventKind::Ready,
            "o/r#7",
            crate::support::pr_body(7, "Ready change"),
            &iso_string(day_at(8, 0)),
        );
        sweep_at(&rig, day_at(8, 59)).await;
        assert!(rig.sent("chat.postMessage").is_empty());
        assert_eq!(rig.storage.digest_pending().unwrap().len(), 1);
        assert!(
            rig.storage
                .slack_post_of(SlackKind::Event, &id, "")
                .unwrap()
                .is_none()
        );
        sweep_at(&rig, day_at(9, 0)).await;
        sweep_at(&rig, day_at(9, 1)).await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        red_at(&rig, 8);
        sweep_at(&rig, day_at(9, 2)).await;
        sweep_at(&rig, day_at(16, 59)).await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        sweep_at(&rig, day_at(17, 0)).await;
        sweep_at(&rig, day_at(17, 1)).await;
        let posts = rig.sent("chat.postMessage");
        assert_eq!(posts.len(), 2);
        assert_eq!(posts[0]["text"], "fleet digest · 1 items");
        assert_eq!(digest_lines(&posts[1]), ["CI failed on PR #8 · Fix 8"]);
        assert!(rig.storage.digest_pending().unwrap().is_empty());
    });
}

// it: posts the second slot's lines even when the first digest's send is paced past that slot
#[test]
fn a_digest_paced_past_the_next_slot_leaves_that_slot_unserved() {
    run(async {
        let mut config = twice_daily_config();
        config.digest_at = vec![9 * 60, 9 * 60 + 1];
        let rig = rig_with(config);
        let event = |number: i64, at: i64| {
            crate::support::owner_event(
                &rig.storage,
                fleet::storage::db::EventKind::Red,
                &format!("o/r#{number}"),
                crate::support::pr_body(number, &format!("Fix {number}")),
                &iso_string(at),
            )
        };
        event(1, day_at(8, 0));
        sweep_at(&rig, day_at(8, 59)).await;
        event(2, day_at(9, 0));
        rig.pace.set(5 * 60_000);
        sweep_at(&rig, day_at(9, 0) + 10_000).await;
        sweep_at(&rig, day_at(9, 0) + 20_000).await;
        rig.pace.set(0);
        let first = rig.sent("chat.postMessage");
        assert_eq!(first.len(), 1);
        assert_eq!(digest_lines(&first[0]), ["CI failed on PR #1 · Fix 1"]);
        sweep_at(&rig, day_at(9, 30)).await;
        sweep_at(&rig, day_at(9, 31)).await;
        let posts = rig.sent("chat.postMessage");
        assert_eq!(posts.len(), 2);
        assert_eq!(digest_lines(&posts[1]), ["CI failed on PR #2 · Fix 2"]);
        assert!(rig.storage.digest_pending().unwrap().is_empty());
    });
}

#[test]
fn an_escalated_question_and_owner_proposal_post_immediately_with_a_digest() {
    run(async {
        let rig = rig_with(SlackConfig {
            digest: vec!["pr-ready".into(), "red".into()],
            quiet: Some((0, 23 * 60 + 59)),
            ..base_config()
        });
        rig.ask("q1", T0);
        rig.proposal("p1", true);
        red_at(&rig, 7);
        rig.sweep().await;
        rig.sweep().await;
        let posts = rig.sent("chat.postMessage");
        assert_eq!(posts.len(), 2);
        assert!(
            posts
                .iter()
                .any(|post| post.to_string().contains("needs you"))
        );
        assert!(
            posts
                .iter()
                .any(|post| post.to_string().contains("post p1"))
        );
        let pending = rig.storage.digest_pending().unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].0, "event");
    });
}

#[test]
fn review_failed_and_autofix_stopped_questions_post_immediately() {
    run(async {
        for quiet in [false, true] {
            for class in ["review-failed", "autofix-stopped"] {
                let rig = rig_with(SlackConfig {
                    quiet: Some((0, 23 * 60 + 59)),
                    digest: vec!["approved".into(), "feedback".into(), "red".into()],
                    ..base_config()
                });
                rig.storage.set_desktop_quiet(quiet).unwrap();
                rig.storage
                    .ask_question(
                        &NewQuestion {
                            id: "q1".into(),
                            from: QuestionFrom::Agent("autofix".into()),
                            project: None,
                            chain: format!("{class}:o/r#7"),
                            digest: "head:left".into(),
                            session_id: None,
                            text: format!("{class}: needs your decision"),
                            options: vec![],
                            created_at: iso_string(T0),
                        },
                        false,
                        false,
                    )
                    .unwrap();
                rig.escalate("q1");
                let chain = rig.storage.question_chain("q1").unwrap().unwrap();
                assert_eq!(
                    fleet::daemon::slack::quiet::class_of_question(&chain),
                    class
                );
                rig.sweep().await;
                rig.sweep().await;
                assert_eq!(rig.sent("chat.postMessage").len(), 1, "{class}");
                assert!(rig.storage.digest_pending().unwrap().is_empty(), "{class}");
            }
        }
    });
}

#[test]
fn two_digest_times_catch_up_after_sleep_and_survive_a_restart() {
    run(async {
        let rig = rig_with(twice_daily_config());
        red_at(&rig, 7);
        sweep_at(&rig, day_at(8, 0)).await;
        sweep_at(&rig, day_at(10, 0)).await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        red_at(&rig, 8);
        sweep_at(&rig, day_at(10, 1)).await;
        rig.slack.stop().await;
        let super::service::Rig { _db: db, .. } = rig;
        let again = rig_over(db, twice_daily_config());
        sweep_at(&again, day_at(10, 2)).await;
        assert!(again.sent("chat.postMessage").is_empty());
        sweep_at(&again, day_at(24 + 8, 0)).await;
        sweep_at(&again, day_at(24 + 8, 1)).await;
        assert_eq!(again.sent("chat.postMessage").len(), 1);
        assert_eq!(
            digest_lines(&again.sent("chat.postMessage")[0]),
            ["CI failed on PR #8 · Fix 8"]
        );
    });
}

#[test]
fn blocked_posts_immediately_during_quiet() {
    run(async {
        let rig = quiet_rig((0, 23 * 60 + 59));
        crate::support::owner_event(
            &rig.storage,
            fleet::storage::db::EventKind::Pane,
            "session",
            json!({"name": "worker"}),
            &iso_string(T0),
        );
        rig.sweep().await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        assert!(rig.storage.digest_pending().unwrap().is_empty());
    });
}

// it: captures a report in the digest when the report class is digested
#[test]
fn a_digested_report_waits_for_the_digest() {
    run(async {
        let rig = rig_with(SlackConfig {
            digest: vec!["report".to_string()],
            ..base_config()
        });
        let body = json!({"agent": "scout", "trigger": "daily", "text": "All quiet."});
        rig.storage
            .record_report("r1", "tick:scout:daily:1", &body, &iso_string(T0))
            .expect("report");
        sweep_at(&rig, day_at(8, 59)).await;
        assert!(rig.sent("chat.postMessage").is_empty());
        assert_eq!(rig.storage.digest_pending().expect("pending").len(), 1);
        sweep_at(&rig, day_at(9, 0)).await;
        let posts = rig.sent("chat.postMessage");
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0]["text"], "fleet digest · 1 items");
    });
}

// it: gives a digested report line a redacted excerpt of its first 150 chars
#[test]
fn a_digested_report_line_carries_a_redacted_excerpt() {
    run(async {
        let rig = rig_with(SlackConfig {
            digest: vec!["report".to_string()],
            ..base_config()
        });
        let text = format!("Found ghp_{} and {}", "a".repeat(30), "z".repeat(400));
        let body = json!({"agent": "scout", "trigger": "daily", "text": text});
        rig.storage
            .record_report("r1", "tick:scout:daily:1", &body, &iso_string(T0))
            .expect("report");
        sweep_at(&rig, day_at(8, 59)).await;
        let line = rig.storage.digest_pending().expect("pending")[0].3.clone();
        assert!(line.contains("Found [redacted] and zzz"), "{line}");
        assert!(!line.contains("ghp_"), "{line}");
        assert!(line.matches('z').count() < 150, "{line}");
        assert!(line.ends_with('…'), "{line}");
    });
}

// it: posts the digest at the first sweep after digest_at, once a day
#[test]
fn digest_catches_up_after_digest_at_once_a_day() {
    run(async {
        let rig = digest_rig();
        red_at(&rig, 7);
        sweep_at(&rig, day_at(8, 0)).await;
        sweep_at(&rig, day_at(13, 0)).await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        red_at(&rig, 8);
        sweep_at(&rig, day_at(14, 0)).await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        sweep_at(&rig, day_at(24 + 8, 0)).await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
        sweep_at(&rig, day_at(24 + 9, 0)).await;
        let posts = rig.sent("chat.postMessage");
        assert_eq!(posts.len(), 2);
        assert_eq!(digest_lines(&posts[1]), ["CI failed on PR #8 · Fix 8"]);
    });
}

// it: posts yesterday's lines at the first sweep after a sleep, before today's digest_at
#[test]
fn digest_posts_lines_captured_before_the_last_due_after_a_sleep() {
    run(async {
        let rig = digest_rig();
        red_at(&rig, 7);
        sweep_at(&rig, day_at(8, 0)).await;
        assert!(rig.sent("chat.postMessage").is_empty());
        sweep_at(&rig, day_at(24 + 8, 30)).await;
        let posts = rig.sent("chat.postMessage");
        assert_eq!(posts.len(), 1);
        assert_eq!(digest_lines(&posts[0]), ["CI failed on PR #7 · Fix 7"]);
        sweep_at(&rig, day_at(24 + 8, 45)).await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
    });
}

// it: leaves a line captured after the last due for the next due
#[test]
fn digest_holds_a_line_captured_after_the_last_due() {
    run(async {
        let rig = digest_rig();
        red_at(&rig, 7);
        sweep_at(&rig, day_at(15, 0)).await;
        sweep_at(&rig, day_at(24 + 8, 30)).await;
        assert!(rig.sent("chat.postMessage").is_empty());
        sweep_at(&rig, day_at(24 + 9, 0)).await;
        assert_eq!(rig.sent("chat.postMessage").len(), 1);
    });
}

// it: keeps captured digest lines across a restart
#[test]
fn digest_lines_survive_a_restart() {
    run(async {
        let rig = digest_rig();
        red_at(&rig, 7);
        sweep_at(&rig, day_at(8, 0)).await;
        rig.slack.stop().await;
        let super::service::Rig { _db: db, .. } = rig;
        let again = rig_over(
            db,
            SlackConfig {
                digest: vec!["red".to_string()],
                ..base_config()
            },
        );
        sweep_at(&again, day_at(9, 0)).await;
        let posts = again.sent("chat.postMessage");
        assert_eq!(posts.len(), 1);
        assert_eq!(digest_lines(&posts[0]), ["CI failed on PR #7 · Fix 7"]);
    });
}

// it: caps the digest at 40 lines and counts the rest
#[test]
fn digest_is_capped_at_forty_lines() {
    run(async {
        let rig = digest_rig();
        for number in 1..=41 {
            red_at(&rig, number);
        }
        sweep_at(&rig, day_at(8, 0)).await;
        sweep_at(&rig, day_at(9, 0)).await;
        let posts = rig.sent("chat.postMessage");
        assert_eq!(posts.len(), 1);
        assert_eq!(digest_lines(&posts[0]).len(), 40);
        assert_eq!(posts[0]["blocks"][2]["elements"][0]["text"], "1 more.");
        assert_eq!(posts[0]["text"], "fleet digest · 41 items");
        assert!(rig.storage.digest_pending().expect("pending").is_empty());
    });
}

// it: keeps the capture marker of an event still open, so it is not captured again
#[test]
fn a_prune_keeps_the_digest_marker_of_an_open_event() {
    run(async {
        let rig = digest_rig();
        let id = red_at(&rig, 7);
        let now = fleet::time::now_ms();
        let day = 24 * 3_600_000;
        rig.storage
            .capture_digest("event", &id, "", "line", &iso_string(now - 9 * day))
            .expect("capture");
        rig.storage
            .mark_digest_posted(&iso_string(now), &iso_string(now - 8 * day))
            .expect("posted");
        let marked = || {
            rig.storage
                .digest_posted_since(&iso_string(now - 9 * day))
                .expect("read")
        };
        rig.storage
            .prune("2000-01-01T00:00:00.000Z")
            .expect("prune");
        assert!(marked());
        rig.storage
            .close_event(&id, "done", &iso_string(now))
            .expect("close");
        rig.storage
            .prune("2000-01-01T00:00:00.000Z")
            .expect("prune");
        assert!(!marked());
    });
}

fn progress_rig() -> Rig {
    rig_with(SlackConfig {
        progress: true,
        ..base_config()
    })
}

fn start_thread(
    rig: &Rig,
    id: &str,
    slug: &str,
    kind: Option<fleet::storage::db::ThreadKind>,
    parent: Option<&str>,
) {
    rig.storage
        .record_thread(&NewThread {
            id: id.to_string(),
            project: "alpha".to_string(),
            slug: slug.to_string(),
            repo: None,
            dir: "/tmp/work".to_string(),
            task: "task".to_string(),
            created_by: "owner".to_string(),
            kind,
            parent: parent.map(str::to_string),
            model: None,
            effort: None,
            harness: None,
            profile: None,
            done_when: None,
        })
        .expect("thread");
}

fn set_state(rig: &Rig, id: &str, state: ThreadState) {
    rig.storage
        .set_thread_state(id, state, &ThreadFields::default())
        .expect("state");
}

fn progress_posts(rig: &Rig) -> Vec<Value> {
    rig.sent("chat.postMessage")
        .into_iter()
        .filter(|body| body.get("thread_ts").is_none())
        .collect()
}

fn progress_ts(rig: &Rig, id: &str) -> String {
    rig.storage
        .slack_post_of(SlackKind::Progress, id, "")
        .expect("read")
        .expect("post")
        .ts
}

fn tap(ts: &str, value: &str) -> Value {
    json!({"envelope_id": "E", "type": "interactive", "payload": {
        "type": "block_actions", "user": {"id": "U0OWNER"},
        "container": {"channel_id": "D0DMCHAN", "message_ts": ts},
        "actions": [{"action_id": "x", "value": value}],
    }})
}

impl Rig {
    async fn click(&self, ts: &str, value: &str) {
        let accepted = self.slack.accept(&tap(ts, value));
        self.slack.follow(accepted).await;
        for _ in 0..20 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        wait_for(|| !self.slack.busy()).await;
    }
}

// it: edits a progress post once when its PR link holds credentials, then leaves it
#[test]
fn a_redacted_progress_post_is_edited_once() {
    run(async {
        let rig = progress_rig();
        rig.clock.set(fleet::time::now_ms());
        start_thread(&rig, "th-1", "fix-1", None, None);
        rig.sweep().await;
        rig.storage
            .set_thread_pr(
                "th-1",
                Some(&ThreadPr {
                    number: 7,
                    url: "https://bot:hunter2@github.com/o/r/pull/7".to_string(),
                    state: PrState::Open,
                    waiting: Some("checks running".to_string()),
                }),
            )
            .expect("pr");
        for _ in 0..3 {
            rig.sweep().await;
        }
        let updates = rig.sent("chat.update");
        assert_eq!(updates.len(), 1);
        let text = updates[0].to_string();
        assert!(
            text.contains("PR #7") && !text.contains("hunter2"),
            "{text}"
        );
    });
}

// it: posts nothing for progress when the key is off
#[test]
fn progress_off_posts_nothing() {
    run(async {
        let rig = rig();
        start_thread(&rig, "th-1", "fix-1", None, None);
        rig.sweep().await;
        assert!(rig.sent("chat.postMessage").is_empty());
    });
}

// it: posts one message for a new top-level thread, none for a discussion, a worker, an old thread or a muted class
#[test]
fn progress_posts_one_message_for_a_top_level_thread() {
    use fleet::storage::db::ThreadKind;
    run(async {
        let rig = progress_rig();
        rig.clock.set(fleet::time::now_ms());
        start_thread(&rig, "th-1", "fix-1", None, None);
        start_thread(&rig, "th-2", "talk-2", Some(ThreadKind::Discussion), None);
        start_thread(&rig, "th-3", "work-3", None, Some("th-1"));
        rig.sweep().await;
        rig.sweep().await;
        let posts = progress_posts(&rig);
        assert_eq!(posts.len(), 1);
        let text = posts[0].to_string();
        assert!(
            text.contains("Thread fix-1") && text.contains("State: starting"),
            "{text}"
        );
        assert!(
            text.contains("activity:0") && text.contains("resolve:0"),
            "{text}"
        );
        assert!(!text.contains("retry:"), "{text}");
        let post = rig
            .storage
            .slack_post_of(SlackKind::Progress, "th-1", "")
            .unwrap()
            .unwrap();
        assert_eq!(post.thread.as_deref(), Some("th-1"));
        assert!(rig.sent("chat.update").is_empty());
    });
}

// it: leaves a thread older than 24 h alone, and mute or digest silences the class
#[test]
fn progress_skips_old_threads_and_muted_classes() {
    run(async {
        let rig = progress_rig();
        start_thread(&rig, "th-1", "fix-1", None, None);
        rig.clock.set(fleet::time::now_ms() + 25 * 3_600_000);
        rig.sweep().await;
        assert!(rig.sent("chat.postMessage").is_empty());
        for (mute, digest) in [(vec!["progress"], vec![]), (vec![], vec!["progress"])] {
            let rig = rig_with(SlackConfig {
                progress: true,
                mute: mute.iter().map(|class| class.to_string()).collect(),
                digest: digest
                    .iter()
                    .map(|class: &&str| class.to_string())
                    .collect(),
                ..base_config()
            });
            start_thread(&rig, "th-1", "fix-1", None, None);
            rig.sweep().await;
            assert!(rig.sent("chat.postMessage").is_empty());
        }
    });
}

// it: edits in place only on a content change, follows failed, relaunch and resolve, then closes
#[test]
fn progress_follows_a_thread_to_its_resolution() {
    run(async {
        let rig = progress_rig();
        rig.clock.set(fleet::time::now_ms());
        start_thread(&rig, "th-1", "fix-1", None, None);
        rig.sweep().await;
        rig.sweep().await;
        assert!(rig.sent("chat.update").is_empty());
        rig.storage
            .set_thread_pr(
                "th-1",
                Some(&ThreadPr {
                    number: 7,
                    url: "https://github.com/o/r/pull/7".to_string(),
                    state: PrState::Open,
                    waiting: Some("checks running".to_string()),
                }),
            )
            .expect("pr");
        rig.sweep().await;
        rig.sweep().await;
        let updates = rig.sent("chat.update");
        assert_eq!(updates.len(), 1);
        let text = updates[0].to_string();
        assert!(
            text.contains("PR #7") && text.contains("checks running"),
            "{text}"
        );
        set_state(&rig, "th-1", ThreadState::Failed);
        rig.sweep().await;
        let updates = rig.sent("chat.update");
        assert_eq!(updates.len(), 2);
        let text = updates[1].to_string();
        assert!(
            text.contains("State: failed") && text.contains("Relaunch"),
            "{text}"
        );
        let ts = progress_ts(&rig, "th-1");
        assert!(
            rig.storage
                .slack_post("D0DMCHAN", &ts)
                .unwrap()
                .unwrap()
                .closed_at
                .is_none()
        );
        set_state(&rig, "th-1", ThreadState::Working);
        rig.sweep().await;
        let updates = rig.sent("chat.update");
        assert_eq!(updates.len(), 3);
        let text = updates[2].to_string();
        assert!(
            text.contains("State: working") && !text.contains("Relaunch"),
            "{text}"
        );
        rig.sweep().await;
        assert_eq!(rig.sent("chat.update").len(), 3);
        rig.storage
            .resolve_thread(
                "th-1",
                &fleet::storage::db::Resolved {
                    resolution: fleet::storage::db::ThreadResolution::Owner,
                    head: None,
                    kept: None,
                },
            )
            .expect("resolve");
        rig.sweep().await;
        let updates = rig.sent("chat.update");
        assert_eq!(updates.len(), 4);
        let text = updates[3].to_string();
        assert!(
            text.contains("Resolved") && !text.contains("activity:"),
            "{text}"
        );
        assert!(
            rig.storage
                .slack_post("D0DMCHAN", &ts)
                .unwrap()
                .unwrap()
                .closed_at
                .is_some()
        );
        rig.sweep().await;
        assert_eq!(rig.sent("chat.update").len(), 4);
        assert_eq!(progress_posts(&rig).len(), 1);
    });
}

// it: the Activity button replies with the thread's lines, or says there are none
#[test]
fn progress_activity_replies_with_the_logged_lines() {
    run(async {
        let rig = progress_rig();
        start_thread(&rig, "th-1", "fix-1", None, None);
        rig.sweep().await;
        let ts = progress_ts(&rig, "th-1");
        rig.click(&ts, "activity:0").await;
        assert_eq!(
            rig.replies(),
            ["No activity logged for fix-1 since the daemon started."]
        );
        rig.logged.borrow_mut().extend([
            "thread th-1 woke".to_string(),
            "thread th-2 woke".to_string(),
            "th-1 token xoxb-123456789012-abcdefghij".to_string(),
        ]);
        rig.click(&ts, "activity:0").await;
        let replies = rig.sent("chat.postMessage");
        let last = replies.last().expect("reply");
        assert_eq!(last["thread_ts"], ts.as_str());
        let text = last.to_string();
        assert!(
            text.contains("thread th-1 woke") && !text.contains("th-2"),
            "{text}"
        );
        assert!(
            text.contains("[redacted]") && !text.contains("abcdefghij"),
            "{text}"
        );
    });
}

// it: Resolve asks to confirm first, Confirm runs the resolve action once, Relaunch runs only for a failed thread
#[test]
fn progress_resolve_confirms_and_relaunch_needs_a_failed_thread() {
    run(async {
        let rig = progress_rig();
        start_thread(&rig, "th-1", "fix-1", None, None);
        rig.sweep().await;
        let ts = progress_ts(&rig, "th-1");
        rig.click(&ts, "retry:0").await;
        rig.click(&ts, "confirm:0").await;
        assert!(rig.resolved.borrow().is_empty() && rig.relaunched.borrow().is_empty());
        rig.click(&ts, "resolve:0").await;
        let post = rig.storage.slack_post("D0DMCHAN", &ts).unwrap().unwrap();
        assert_eq!((post.mode, post.rev), (SlackMode::Confirm, 1));
        assert!(
            rig.sent("chat.update")
                .last()
                .unwrap()
                .to_string()
                .contains("confirm:1")
        );
        rig.click(&ts, "cancel:1").await;
        assert!(rig.resolved.borrow().is_empty());
        rig.click(&ts, "resolve:2").await;
        rig.click(&ts, "confirm:3").await;
        rig.click(&ts, "confirm:3").await;
        assert_eq!(*rig.resolved.borrow(), ["th-1"]);
        set_state(&rig, "th-1", ThreadState::Failed);
        rig.sweep().await;
        let rev = rig
            .storage
            .slack_post("D0DMCHAN", &ts)
            .unwrap()
            .unwrap()
            .rev;
        use fleet::storage::db::{AutomationRun, EventChanges, EventKind, NewEvent};
        let at = iso_string(T0);
        let event = rig
            .storage
            .apply_events(
                &EventChanges {
                    events: vec![NewEvent {
                        kind: EventKind::Thread,
                        subject: "th-1".into(),
                        thread: Some("th-1".into()),
                        body: json!({}),
                    }],
                    ..Default::default()
                },
                &at,
            )
            .unwrap()
            .remove(0);
        let run = AutomationRun {
            automation: "rule".into(),
            event: event.clone(),
            subject: "th-1".into(),
            outcome: "reserved".into(),
            detail: None,
            created_at: at.clone(),
            action: Some("retry-thread".into()),
            settled_at: None,
        };
        assert!(rig.storage.reserve_automation(&run, "", "", 1, 1).unwrap());
        rig.storage.recover_automation_runs(&at).unwrap();
        rig.click(&ts, &format!("retry:{rev}")).await;
        assert!(rig.relaunched.borrow().is_empty());
        rig.sweep().await;
        let card = rig
            .sent("chat.update")
            .into_iter()
            .rfind(|msg| msg["ts"] == ts)
            .unwrap()
            .to_string();
        assert!(card.contains("Verify automation event"), "{card}");
        assert!(!card.contains("progress_retry"));
        rig.storage.acknowledge_automation(&event, &at).unwrap();
        rig.sweep().await;
        let rev = rig
            .storage
            .slack_post("D0DMCHAN", &ts)
            .unwrap()
            .unwrap()
            .rev;
        rig.click(&ts, &format!("retry:{rev}")).await;
        assert_eq!(*rig.relaunched.borrow(), ["th-1"]);
    });
}

// it: fleet react removes then adds, reporting what was already so
#[test]
fn react_removes_then_adds_and_reports_each_emoji() {
    run(async {
        let rig = rig();
        rig.queue(
            "reactions.remove",
            r#"{"ok":false,"error":"no_reaction"}"#,
            "200",
        );
        rig.queue("reactions.add", r#"{"ok":true}"#, "200");
        rig.queue(
            "reactions.add",
            r#"{"ok":false,"error":"already_reacted"}"#,
            "200",
        );
        let results = rig
            .slack
            .change_reactions(
                "C01",
                "1796749589.800259",
                &["ping".to_string()],
                &["ok".to_string(), "eyes".to_string()],
            )
            .await
            .expect("react");
        assert_eq!(
            Value::Array(results),
            json!([
                {"name": "ping", "result": "absent"},
                {"name": "ok", "result": "added"},
                {"name": "eyes", "result": "present"},
            ])
        );
        assert_eq!(
            rig.sent("reactions.remove"),
            vec![json!({"channel": "C01", "timestamp": "1796749589.800259", "name": "ping"})]
        );
        let added: Vec<Value> = rig
            .sent("reactions.add")
            .iter()
            .map(|body| body["name"].clone())
            .collect();
        assert_eq!(added, vec![json!("ok"), json!("eyes")]);
        let count: usize = fs::read_to_string(rig.fake.path("n"))
            .expect("n")
            .trim()
            .parse()
            .expect("count");
        let reactions: Vec<String> = (1..=count)
            .map(|n| rig.fake.read(&format!("call.{n}")))
            .filter(|call| call.contains("/reactions."))
            .collect();
        assert!(reactions[0].contains("/reactions.remove"), "remove first");
        assert!(!rig.log().contains(TOKEN));
        rig.slack.stop().await;
    });
}

// it: fleet react stops at the first Slack error and names it
#[test]
fn react_stops_at_the_first_slack_error() {
    run(async {
        let rig = rig();
        rig.queue(
            "reactions.remove",
            r#"{"ok":false,"error":"channel_not_found"}"#,
            "200",
        );
        let error = rig
            .slack
            .change_reactions(
                "C01",
                "1796749589.800259",
                &["ping".to_string()],
                &["ok".to_string()],
            )
            .await
            .expect_err("gone");
        assert_eq!(error, "react ping: slack: channel_not_found");
        assert!(!error.contains(TOKEN));
        assert!(rig.sent("reactions.add").is_empty());
        rig.slack.stop().await;
    });
}

mod routines {
    use super::*;

    const DAY: i64 = 86_400_000;

    fn report(rig: &Rig, name: &str, kind: &str, run: &str, text: &str, at: i64) -> String {
        let id = format!("{name}-{kind}-{run}");
        let body = json!({
            "agent": "routines",
            "trigger": format!("{name} {kind}"),
            "text": text,
            "routine": name,
            "label": format!("com.x.{name}"),
            "kind": kind,
            "seen": format!("{run}:x"),
        });
        assert!(
            rig.storage
                .record_report(
                    &id,
                    &format!("routine:{name}:com.x.{name}:{kind}:{run}"),
                    &body,
                    &iso_string(at)
                )
                .expect("report")
        );
        id
    }

    fn refuse(rig: &Rig, times: usize) {
        for _ in 0..times {
            rig.queue(
                "chat.postMessage",
                r#"{"ok":false,"error":"channel_not_found"}"#,
                "200 ",
            );
        }
    }

    fn texts(rig: &Rig) -> Vec<String> {
        rig.sent("chat.postMessage")
            .iter()
            .map(Value::to_string)
            .collect()
    }

    fn is_posted(rig: &Rig, id: &str) -> bool {
        rig.storage.slack_post_keys().expect("keys").contains(&(
            SlackKind::Event,
            id.to_string(),
            String::new(),
        ))
    }

    #[test]
    fn one_recorded_report_makes_exactly_one_post_naming_the_routine() {
        run(async {
            let rig = rig();
            report(
                &rig,
                "nightly",
                "failed",
                "r1",
                "Routine nightly (com.x.nightly) failed with exit code 3.",
                T0,
            );
            rig.sweep().await;
            rig.sweep().await;
            let posts = texts(&rig);
            assert_eq!(posts.len(), 1, "{posts:?}");
            assert!(posts[0].contains("nightly failed"), "{}", posts[0]);
            assert!(posts[0].contains("exit code 3"), "{}", posts[0]);
            assert!(!posts[0].contains("\"actions\""));
        });
    }

    #[test]
    fn late_and_recovered_posts_include_the_scheduled_and_actual_run_times() {
        run(async {
            let rig = rig();
            let missed = ["2026-11-16T08:00:00Z", "2026-11-17T08:00:00Z"];
            let recovered = "2026-11-18T08:02:00Z";
            report(
                &rig,
                "nightly",
                "late",
                "late1",
                &format!(
                    "Routine nightly (com.x.nightly) is late: missed {} and {}; no run yet.",
                    missed[0], missed[1]
                ),
                T0,
            );
            report(
                &rig,
                "nightly",
                "recovered",
                "r1",
                &format!(
                    "Routine nightly (com.x.nightly) recovered: the run started {recovered} ended ok."
                ),
                T0 + 1,
            );
            rig.sweep().await;
            rig.sweep().await;
            rig.sweep().await;
            let posts = rig.sent("chat.postMessage");
            assert_eq!(posts.len(), 2, "{posts:?}");
            let late_blocks = posts[0]["blocks"].to_string();
            let recovered_blocks = posts[1]["blocks"].to_string();
            assert!(late_blocks.contains("nightly late"), "{late_blocks}");
            assert!(
                missed.iter().all(|time| late_blocks.contains(time)),
                "{late_blocks}"
            );
            assert!(
                recovered_blocks.contains("nightly recovered"),
                "{recovered_blocks}"
            );
            assert!(recovered_blocks.contains(recovered), "{recovered_blocks}");
        });
    }

    #[test]
    fn a_report_older_than_a_day_is_sent_when_slack_is_back_after_a_restart() {
        run(async {
            let rig = rig();
            let id = report(&rig, "nightly", "failed", "r1", "nightly failed", T0);
            refuse(&rig, 3);
            sweep_at(&rig, T0 + 2 * 3_600_000).await;
            assert!(!is_posted(&rig, &id));
            sweep_at(&rig, T0 + 25 * 3_600_000).await;
            assert!(!is_posted(&rig, &id));
            rig.slack.stop().await;
            let Rig { _db: db, .. } = rig;
            let again = rig_over(db, base_config());
            assert!(
                again
                    .storage
                    .events_to_show(&iso_string(T0 + 25 * 3_600_000 - DAY))
                    .unwrap()
                    .is_empty()
            );
            sweep_at(&again, T0 + 26 * 3_600_000).await;
            sweep_at(&again, T0 + 27 * 3_600_000).await;
            assert_eq!(texts(&again).len(), 1, "{:?}", texts(&again));
            assert!(is_posted(&again, &id));
        });
    }

    #[test]
    fn a_refused_failure_holds_back_its_recovery_then_both_arrive_in_order() {
        run(async {
            let rig = rig();
            let failed = report(&rig, "nightly", "failed", "r1", "nightly failed", T0);
            let back = report(
                &rig,
                "nightly",
                "recovered",
                "r2",
                "nightly recovered",
                T0 + 1000,
            );
            refuse(&rig, 1);
            rig.sweep().await;
            assert_eq!(texts(&rig).len(), 1, "only the failure is attempted");
            assert!(!is_posted(&rig, &failed) && !is_posted(&rig, &back));
            rig.slack.stop().await;
            let Rig { _db: db, .. } = rig;
            let again = rig_over(db, base_config());
            again.sweep().await;
            let posts = texts(&again);
            assert_eq!(posts.len(), 1, "{posts:?}");
            assert!(posts[0].contains("nightly failed"));
            again.sweep().await;
            let posts = texts(&again);
            assert_eq!(posts.len(), 2, "{posts:?}");
            assert!(posts[1].contains("nightly recovered"));
            assert!(is_posted(&again, &back));
        });
    }

    /// A failure whose send got no answer, with its recovery recorded behind it.
    fn uncertain_failure(rig: &Rig) -> (String, String) {
        let failed = report(rig, "nightly", "failed", "r1", "nightly failed", T0);
        let back = report(
            rig,
            "nightly",
            "recovered",
            "r2",
            "nightly recovered",
            T0 + 1000,
        );
        rig.queue("chat.postMessage", "{}", "500 ");
        (failed, back)
    }

    fn recoveries(rig: &Rig) -> usize {
        texts(rig)
            .iter()
            .filter(|post| post.contains("nightly recovered"))
            .count()
    }

    #[test]
    fn an_uncertain_report_holds_its_recovery_until_the_check_adopts_it() {
        run(async {
            let rig = rig();
            let (failed, back) = uncertain_failure(&rig);
            rig.sweep().await;
            assert_eq!(texts(&rig).len(), 1, "only the failure is attempted");
            rig.sweep().await;
            assert_eq!(texts(&rig).len(), 1, "the recovery waits behind the check");
            rig.wait_check();
            rig.feed(
                "conversations.history",
                &[("77.0".into(), with_ts(event_message(&failed, None), "77.0"))],
            );
            rig.sweep().await;
            assert!(is_posted(&rig, &failed));
            for _ in 0..2 {
                rig.sweep().await;
            }
            assert_eq!(texts(&rig).len(), 2, "{:?}", texts(&rig));
            assert_eq!(recoveries(&rig), 1);
            assert!(is_posted(&rig, &back));
        });
    }

    #[test]
    fn an_uncertain_report_found_absent_is_sent_once_then_its_recovery() {
        run(async {
            let rig = rig();
            let (failed, back) = uncertain_failure(&rig);
            rig.sweep().await;
            rig.wait_check();
            rig.feed("conversations.history", &[]);
            for _ in 0..4 {
                rig.sweep().await;
            }
            let posts = texts(&rig);
            assert_eq!(posts.len(), 3, "{posts:?}");
            assert_eq!(
                posts
                    .iter()
                    .filter(|post| post.contains("nightly failed"))
                    .count(),
                2,
                "the failure is sent once after the lost attempt"
            );
            assert_eq!(recoveries(&rig), 1);
            assert!(is_posted(&rig, &failed) && is_posted(&rig, &back));
        });
    }

    #[test]
    fn a_report_recorded_in_quiet_hours_is_held_and_posted_after_the_window() {
        run(async {
            let rig = quiet_rig((60, 120));
            let id = report(
                &rig,
                "nightly",
                "failed",
                "r1",
                "nightly failed",
                day_at(1, 10),
            );
            sweep_at(&rig, day_at(1, 30)).await;
            assert!(texts(&rig).is_empty(), "{:?}", texts(&rig));
            sweep_at(&rig, day_at(1, 59)).await;
            assert!(texts(&rig).is_empty());
            sweep_at(&rig, day_at(2, 0)).await;
            assert_eq!(texts(&rig).len(), 1, "{:?}", texts(&rig));
            assert!(is_posted(&rig, &id));
            sweep_at(&rig, day_at(2, 30)).await;
            assert_eq!(texts(&rig).len(), 1);
        });
    }

    #[test]
    fn routines_are_queued_in_insertion_order_whatever_their_dates() {
        run(async {
            let rig = rig();
            report(&rig, "beta", "failed", "b1", "beta failed", T0);
            report(
                &rig,
                "alpha",
                "failed",
                "a1",
                "alpha failed",
                T0 - 3_600_000,
            );
            rig.sweep().await;
            let posts = texts(&rig);
            assert_eq!(posts.len(), 2);
            assert!(posts[0].contains("beta failed"));
            assert!(posts[1].contains("alpha failed"));
        });
    }

    #[test]
    fn a_routine_report_is_its_own_message_when_reports_are_digested() {
        run(async {
            let rig = rig_with(SlackConfig {
                digest: vec!["report".to_string()],
                ..base_config()
            });
            report(&rig, "nightly", "failed", "r1", "nightly failed", T0);
            rig.sweep().await;
            assert_eq!(texts(&rig).len(), 1);
            assert!(rig.storage.digest_pending().expect("pending").is_empty());
        });
    }

    #[test]
    fn forty_one_routine_reports_make_forty_one_posts() {
        run(async {
            let rig = rig_with(SlackConfig {
                digest: vec!["report".to_string()],
                ..base_config()
            });
            for n in 0..41 {
                report(
                    &rig,
                    &format!("job{n}"),
                    "failed",
                    "r",
                    &format!("job{n} failed"),
                    T0,
                );
            }
            rig.sweep().await;
            assert_eq!(texts(&rig).len(), 41);
            assert!(rig.storage.digest_pending().expect("pending").is_empty());
        });
    }

    #[test]
    fn a_long_outage_posts_the_recovery_alone_once() {
        run(async {
            let rig = rig();
            let failed = report(&rig, "nightly", "failed", "r1", "nightly failed", T0);
            let back = report(
                &rig,
                "nightly",
                "recovered",
                "r2",
                "nightly recovered",
                T0 + DAY,
            );
            rig.storage
                .prune(&iso_string(T0 + 33 * DAY - 30 * DAY))
                .expect("prune");
            rig.slack.stop().await;
            let Rig { _db: db, .. } = rig;
            let again = rig_over(db, base_config());
            assert!(again.storage.event(&failed).unwrap().is_none());
            sweep_at(&again, T0 + 33 * DAY).await;
            sweep_at(&again, T0 + 33 * DAY + 60_000).await;
            let posts = texts(&again);
            assert_eq!(posts.len(), 1, "{posts:?}");
            assert!(posts[0].contains("nightly recovered"));
            assert!(is_posted(&again, &back));
        });
    }

    #[test]
    fn a_delivered_report_is_not_sent_again_after_a_real_pruning_and_a_restart() {
        run(async {
            let rig = rig();
            let id = report(&rig, "nightly", "failed", "r1", "nightly failed", T0);
            rig.sweep().await;
            assert_eq!(texts(&rig).len(), 1);
            rig.slack.stop().await;
            rig.storage
                .prune(&iso_string(T0 + 31 * DAY - 30 * DAY + 1000))
                .expect("prune");
            let Rig { _db: db, .. } = rig;
            let again = rig_over(db, base_config());
            assert!(again.storage.event(&id).unwrap().is_some());
            sweep_at(&again, T0 + 31 * DAY).await;
            sweep_at(&again, T0 + 31 * DAY + 60_000).await;
            assert!(texts(&again).is_empty(), "{:?}", texts(&again));
        });
    }
}

mod recap {
    use super::*;

    const CHANNEL: &str = "CTECHPR";

    fn config() -> SlackConfig {
        SlackConfig {
            tech_pr_channel: Some(CHANNEL.into()),
            recap_at: vec![9 * 60, 14 * 60],
            ..base_config()
        }
    }

    fn body(expires: i64) -> Value {
        json!({
            "agent": "fleet",
            "trigger": "PR recap 09:00",
            "text": "o/r#7 Fix 7 https://github.com/o/r/pull/7",
            "items": [{
                "section": "ready",
                "url": "https://github.com/o/r/pull/7",
                "label": "o/r#7 Fix 7",
                "note": "dry-run clean",
            }],
            "expires": expires,
            "avoid": CHANNEL,
        })
    }

    fn record(rig: &Rig) {
        rig.storage
            .record_report(
                "RECAP1",
                "pr-recap:2026-11-18T09:00",
                &body(day_at(14, 0)),
                &iso_string(day_at(9, 5)),
            )
            .expect("record");
    }

    fn sending_left(rig: &Rig) -> bool {
        !rig.storage.slack_sending_keys().expect("keys").is_empty()
    }

    // it: posts a recap as links in one rich-text block until its limit, and never from the limit on
    #[test]
    fn a_recap_is_posted_before_its_limit_and_never_after() {
        run(async {
            let rig = rig_with(config());
            record(&rig);
            sweep_at(&rig, day_at(13, 59)).await;
            let posts = rig.sent("chat.postMessage");
            assert_eq!(posts.len(), 1);
            assert_eq!(posts[0]["channel"], "D0DMCHAN");
            let blocks = posts[0]["blocks"].as_array().unwrap();
            assert_eq!(
                blocks.iter().filter(|b| b["type"] == "rich_text").count(),
                1
            );
            assert!(posts[0]["blocks"].to_string().contains("\"type\":\"link\""));

            let late = rig_with(config());
            record(&late);
            sweep_at(&late, day_at(14, 0)).await;
            assert!(late.sent("chat.postMessage").is_empty());
            assert!(!sending_left(&late));
            sweep_at(&late, day_at(14, 30)).await;
            assert!(late.sent("chat.postMessage").is_empty());
        });
    }

    // it: a recap recorded at the end of its window and sent after an outage is one post, titled with its slot
    #[test]
    fn a_recap_recorded_at_13_29_and_sent_at_13_45_is_one_post_titled_09_00() {
        run(async {
            let rig = rig_with(config());
            rig.storage
                .record_report(
                    "RECAP1",
                    "pr-recap:2026-11-18T09:00",
                    &body(day_at(14, 0)),
                    &iso_string(day_at(13, 29)),
                )
                .expect("record");
            sweep_at(&rig, day_at(13, 45)).await;
            sweep_at(&rig, day_at(13, 50)).await;
            let posts = rig.sent("chat.postMessage");
            assert_eq!(posts.len(), 1);
            assert!(posts[0].to_string().contains("PR recap 09:00"), "{posts:?}");
            assert!(!sending_left(&rig));
        });
    }

    // it: a recap keeps the list it computed, so a PR announced before a late delivery stays in it
    #[test]
    fn a_late_recap_keeps_its_list_and_reads_nothing_again() {
        run(async {
            let rig = rig_with(config());
            // Computed at 09:01.
            rig.storage
                .record_report(
                    "RECAP1",
                    "pr-recap:2026-11-18T09:00",
                    &body(day_at(14, 0)),
                    &iso_string(day_at(9, 1)),
                )
                .expect("record");
            // Announced at 09:05 in the channel Fleet has stored.
            let ts = format!("{}.000001", day_at(9, 5) / 1000);
            let stamp = fleet::storage::db::TechPrScan {
                channel: CHANNEL.into(),
                oldest: ts.clone(),
                latest: ts.clone(),
                cursor: String::new(),
                next_at: 0,
            };
            let message = fleet::storage::db::TechPrMessage {
                channel: CHANNEL.into(),
                ts,
                prs: vec![("o/r".to_string(), 7)],
            };
            rig.storage
                .save_tech_pr_page(&stamp, &[message])
                .expect("announcement");
            // Delivered at 09:20, after an outage.
            sweep_at(&rig, day_at(9, 20)).await;
            let posts = rig.sent("chat.postMessage");
            assert_eq!(posts.len(), 1);
            let text = posts[0].to_string();
            assert!(text.contains("pull/7"), "still listed: {text}");
            assert!(text.contains("PR recap 09:00"), "{text}");
        });
    }

    const DAY_PREFIX: &str = "pr-recap:2026-11-18T";

    // it: the morning point counts a post, or a send in progress before the limit, and nothing else
    #[test]
    fn the_morning_point_counts_a_post_or_a_live_send_and_nothing_else() {
        run(async {
            // Recorded, never sent.
            let rig = rig_with(config());
            record(&rig);
            assert!(
                !rig.storage
                    .report_delivered(DAY_PREFIX, day_at(9, 6))
                    .unwrap()
            );
            // Posted.
            sweep_at(&rig, day_at(9, 30)).await;
            assert_eq!(rig.sent("chat.postMessage").len(), 1);
            assert!(
                rig.storage
                    .report_delivered(DAY_PREFIX, day_at(14, 5))
                    .unwrap()
            );
            assert!(
                !rig.storage
                    .report_delivered("pr-recap:2026-11-19T", day_at(14, 5))
                    .unwrap()
            );

            // A request that left without an answer: the mark counts while the limit is ahead.
            let rig = rig_with(config());
            record(&rig);
            rig.queue("chat.postMessage", "{}", "500 ");
            sweep_at(&rig, day_at(13, 0)).await;
            assert!(sending_left(&rig));
            assert!(
                rig.storage
                    .report_delivered(DAY_PREFIX, day_at(13, 1))
                    .unwrap()
            );
            assert!(
                !rig.storage
                    .report_delivered(DAY_PREFIX, day_at(14, 0))
                    .unwrap()
            );
        });
    }

    // it: a 429 across the limit leaves the part for the 14:00 message
    #[test]
    fn a_rate_limited_morning_recap_leaves_the_point_to_the_next_message() {
        run(async {
            let rig = rig_with(config());
            record(&rig);
            rig.queue(
                "chat.postMessage",
                r#"{"ok":false,"error":"ratelimited"}"#,
                "429 600",
            );
            rig.pace.set(1000);
            sweep_at(&rig, day_at(13, 59)).await;
            assert_eq!(rig.sent("chat.postMessage").len(), 1);
            assert!(!sending_left(&rig));
            assert!(
                !rig.storage
                    .report_delivered(DAY_PREFIX, day_at(14, 0))
                    .unwrap()
            );
        });
    }

    // it: a request that left without an answer is reconciled, not repeated, after the limit
    #[test]
    fn an_ambiguous_recap_send_is_not_repeated_after_the_limit() {
        run(async {
            let rig = rig_with(config());
            record(&rig);
            rig.queue("chat.postMessage", "{}", "500 ");
            sweep_at(&rig, day_at(13, 0)).await;
            assert_eq!(rig.sent("chat.postMessage").len(), 1);
            assert!(sending_left(&rig));
            rig.queue("conversations.history", &history(&[], ""), "200 ");
            rig.wait_check();
            sweep_at(&rig, day_at(14, 30)).await;
            assert_eq!(rig.sent("chat.postMessage").len(), 1, "no duplicate");
            assert!(!sending_left(&rig), "reconciled as absent");
        });
    }

    // it: a 429 whose wait crosses the limit gives up and ends the send mark
    #[test]
    fn a_rate_limited_recap_is_not_retried_past_its_limit() {
        run(async {
            let rig = rig_with(config());
            record(&rig);
            rig.queue(
                "chat.postMessage",
                r#"{"ok":false,"error":"ratelimited"}"#,
                "429 600",
            );
            rig.pace.set(1000);
            sweep_at(&rig, day_at(13, 59)).await;
            assert_eq!(rig.sent("chat.postMessage").len(), 1, "one attempt");
            assert!(!sending_left(&rig));
            assert!(rig.clock.get() >= day_at(14, 0));
        });
    }

    // it: a pacing wait that crosses the limit sends no request and ends the mark
    #[test]
    fn a_pacing_wait_across_the_limit_sends_nothing() {
        run(async {
            let rig = rig_with(config());
            // An earlier post in the same sweep makes the recap wait for its pacing.
            super::red_at(&rig, 7);
            record(&rig);
            rig.pace.set(5000);
            sweep_at(&rig, day_at(13, 59) + 59_000).await;
            let posts = rig.sent("chat.postMessage");
            assert_eq!(posts.len(), 1, "only the red event: {posts:?}");
            assert!(!posts[0].to_string().contains("PR recap"));
            assert!(!sending_left(&rig));
        });
    }

    // it: a recap held by quiet hours and a configuration that later digests reports is neither digested nor posted
    #[test]
    fn a_held_recap_is_never_captured_into_a_digest_after_recap_at_is_removed() {
        run(async {
            let rig = rig_with(SlackConfig {
                quiet: Some((9 * 60, 10 * 60)),
                ..config()
            });
            record(&rig);
            sweep_at(&rig, day_at(9, 30)).await;
            assert!(rig.sent("chat.postMessage").is_empty());
            let db = {
                let Rig { _db, slack, .. } = rig;
                slack.stop().await;
                _db
            };
            let rig = rig_over(
                db,
                SlackConfig {
                    digest: vec!["report".to_string()],
                    ..base_config()
                },
            );
            // Before its limit it is posted as itself, never as a digest line.
            sweep_at(&rig, day_at(10, 30)).await;
            assert!(rig.storage.digest_pending().expect("pending").is_empty());
            let posts = rig.sent("chat.postMessage");
            assert_eq!(posts.len(), 1);
            assert!(posts[0]["blocks"].to_string().contains("pull/7"));
        });
        run(async {
            // Past its limit it is neither digested nor posted.
            let rig = rig_with(SlackConfig {
                quiet: Some((9 * 60, 10 * 60)),
                ..config()
            });
            record(&rig);
            sweep_at(&rig, day_at(9, 30)).await;
            let db = {
                let Rig { _db, slack, .. } = rig;
                slack.stop().await;
                _db
            };
            let rig = rig_over(
                db,
                SlackConfig {
                    digest: vec!["report".to_string()],
                    ..base_config()
                },
            );
            sweep_at(&rig, day_at(14, 30)).await;
            assert!(rig.storage.digest_pending().expect("pending").is_empty());
            assert!(rig.sent("chat.postMessage").is_empty());
        });
    }

    // it: a waiting recap never reaches the announcement channel, whatever the configuration becomes
    #[test]
    fn a_waiting_recap_never_goes_to_the_announcement_channel() {
        run(async {
            for later in [
                // slack.channel moved to the announcement channel, quiet hours cleared.
                SlackConfig {
                    channel: Some(CHANNEL.into()),
                    tech_pr_channel: Some(CHANNEL.into()),
                    ..base_config()
                },
                // tech_pr_channel removed: only the recorded `avoid` still names it.
                SlackConfig {
                    channel: Some(CHANNEL.into()),
                    ..base_config()
                },
                // replaced by another channel.
                SlackConfig {
                    channel: Some(CHANNEL.into()),
                    tech_pr_channel: Some("COTHER".into()),
                    ..base_config()
                },
            ] {
                let rig = rig_with(SlackConfig {
                    quiet: Some((9 * 60, 10 * 60)),
                    ..config()
                });
                record(&rig);
                sweep_at(&rig, day_at(9, 30)).await;
                assert!(rig.sent("chat.postMessage").is_empty());
                let db = {
                    let Rig { _db, slack, .. } = rig;
                    slack.stop().await;
                    _db
                };
                let rig = rig_over(db, later);
                sweep_at(&rig, day_at(10, 30)).await;
                assert!(rig.sent("chat.postMessage").is_empty());
                assert!(!sending_left(&rig));
            }
        });
    }

    // it: an agent report without items renders as before and is not touched by expiry
    #[test]
    fn an_agent_report_still_posts_as_plain_text() {
        run(async {
            let rig = rig_with(base_config());
            rig.storage
                .record_report(
                    "R1",
                    "tick:scout:daily:1",
                    &json!({"agent": "scout", "trigger": "daily", "text": "All quiet."}),
                    &iso_string(T0),
                )
                .expect("report");
            rig.sweep().await;
            let posts = rig.sent("chat.postMessage");
            assert_eq!(posts.len(), 1);
            assert!(posts[0]["blocks"].to_string().contains("All quiet."));
            assert!(!posts[0]["blocks"].to_string().contains("rich_text_list"));
        });
    }
}

mod tech_pr {
    use super::*;
    use fleet::storage::db::{EventChanges, OwnerPr, OwnerPrReview, OwnerReviewState};

    const CHANNEL: &str = "CTECHPR";
    fn config() -> SlackConfig {
        SlackConfig {
            tech_pr_channel: Some(CHANNEL.into()),
            ..base_config()
        }
    }
    fn announce(rig: &Rig, text: &str, cursor: &str) -> String {
        let ts = format!("{}.000001", T0 / 1000 - 10);
        rig.queue(
            "conversations.history",
            &history(&[json!({"ts":ts,"user":"UCOLLEAGUE","text":text})], cursor),
            "200",
        );
        ts
    }
    fn observe(rig: &Rig, state: OwnerReviewState, head: char) {
        rig.storage.note_read("github", rig.clock.get());
        rig.storage
            .apply_events(
                &EventChanges {
                    prs: vec![OwnerPr {
                        conflict: None,
                        repo: "o/r".into(),
                        number: 7,
                        url: "https://github.com/o/r/pull/7".into(),
                        title: "owner PR".into(),
                        draft: false,
                        ready: false,
                        red: None,
                        seen: vec![],
                        review: Some(OwnerPrReview {
                            head: head.to_string().repeat(40),
                            state,
                            approvals: vec![],
                            feedback: false,
                            feedback_at: None,
                            observed_at: rig.clock.get(),
                        }),
                    }],
                    ..EventChanges::default()
                },
                &iso_string(rig.clock.get()),
            )
            .unwrap();
    }
    #[test]
    fn an_announcement_of_an_owner_pr_gets_no_reaction_whatever_its_review() {
        run(async {
            let rig = rig_with(config());
            observe(&rig, OwnerReviewState::Approved, 'a');
            announce(&rig, "<https://github.com/O/R/pull/7|Fix (o/r#7)>", "");
            rig.sweep().await;
            observe(&rig, OwnerReviewState::Feedback, 'b');
            rig.sweep().await;
            assert_eq!(rig.storage.tech_pr_messages(CHANNEL).unwrap().len(), 1);
            assert!(rig.sent("reactions.add").is_empty());
            assert!(rig.sent("reactions.remove").is_empty());
            assert!(rig.sent("chat.postMessage").is_empty());
            rig.slack.stop().await;
        });
    }
    #[test]
    fn a_later_scan_reads_new_announcements() {
        run(async {
            let rig = rig_with(config());
            announce(&rig, "https://github.com/o/r/pull/7", "");
            rig.sweep().await;
            rig.clock.set(T0 + 10 * 60_000);
            let ts = format!("{}.000009", T0 / 1000 + 300);
            rig.queue(
                "conversations.history",
                &history(
                    &[json!({"ts":ts,"user":"UCOLLEAGUE","text":"https://github.com/o/r/pull/9"})],
                    "",
                ),
                "200",
            );
            rig.sweep().await;
            let links = rig.storage.tech_pr_links(CHANNEL).unwrap();
            assert!(links.contains(&("o/r".to_string(), 7)), "{links:?}");
            assert!(links.contains(&("o/r".to_string(), 9)), "{links:?}");
            rig.slack.stop().await;
        });
    }
    #[test]
    fn paginated_discovery_resumes_after_restart() {
        run(async {
            let rig = rig_with(config());
            let first = announce(&rig, "https://github.com/o/r/pull/7", "next");
            rig.sweep().await;
            let scan = rig.storage.tech_pr_scan(CHANNEL).unwrap().unwrap();
            assert_eq!(scan.cursor, "next");
            assert_ne!(scan.oldest, scan.latest);
            rig.slack.stop().await;
            let next = rig_over(rig._db, config());
            next.clock.set(T0 + 60_000);
            let second = format!("{}.000002", T0 / 1000 - 20);
            next.queue("conversations.history",&history(&[
                json!({"ts":first,"user":"UOWNER","text":"https://github.com/o/r/pull/7"}),
                json!({"ts":second,"user":"UCOLLEAGUE","text":"https://github.com/o/r/pull/7"})
            ],""),"200");
            next.sweep().await;
            let done = next.storage.tech_pr_scan(CHANNEL).unwrap().unwrap();
            assert_eq!(done.oldest, scan.latest);
            assert!(history_calls(&next)[0].contains("cursor=next"));
            assert!(history_calls(&next)[0].contains("inclusive=true"));
            assert_eq!(next.storage.tech_pr_messages(CHANNEL).unwrap().len(), 2);
            next.slack.stop().await;
        });
    }
    #[test]
    fn history_missing_scope_and_rate_limit_do_not_advance_or_block_the_writer() {
        run(async {
            for (error, status) in [("missing_scope", "200"), ("ratelimited", "429")] {
                let rig = rig_with(config());
                rig.queue(
                    "conversations.history",
                    &json!({"ok":false,"error":error}).to_string(),
                    status,
                );
                rig.sweep().await;
                let scan = rig.storage.tech_pr_scan(CHANNEL).unwrap().unwrap();
                assert_ne!(scan.oldest, scan.latest);
                assert!(
                    rig.sleeps.borrow().len() <= 1,
                    "history must not sleep through retry-after"
                );
                rig.sweep().await;
                assert_eq!(history_calls(&rig).len(), 1);
                rig.slack.stop().await;
            }
        });
    }
    #[test]
    fn invalid_history_cursor_replays_the_same_window_without_duplicates() {
        run(async {
            let rig = rig_with(config());
            announce(&rig, "https://github.com/o/r/pull/7", "expired");
            rig.sweep().await;
            let initial = rig.storage.tech_pr_scan(CHANNEL).unwrap().unwrap();
            rig.clock.set(T0 + 60_000);
            rig.queue(
                "conversations.history",
                r#"{"ok":false,"error":"invalid_cursor"}"#,
                "200",
            );
            rig.sweep().await;
            rig.clock.set(T0 + 180_000);
            announce(&rig, "https://github.com/o/r/pull/7", "");
            rig.sweep().await;
            let done = rig.storage.tech_pr_scan(CHANNEL).unwrap().unwrap();
            assert_eq!(done.oldest, initial.latest);
            assert_eq!(rig.storage.tech_pr_messages(CHANNEL).unwrap().len(), 1);
            rig.slack.stop().await;
        });
    }
    #[test]
    fn only_human_messages_are_discovered() {
        run(async {
            let rig = rig_with(config());
            let ts = format!("{}.000001", T0 / 1000 - 10);
            rig.queue("conversations.history",&history(&[
                json!({"ts":ts,"user":"UBOT","bot_id":"BBOT","text":"https://github.com/o/r/pull/7"}),
                json!({"ts":format!("{}.000002",T0/1000-10),"user":"UCOLLEAGUE","subtype":"file_share","text":"https://github.com/o/r/pull/7 https://github.com/other/r/pull/2"}),
            ],""),"200");
            rig.sweep().await;
            assert_eq!(
                rig.storage.tech_pr_messages(CHANNEL).unwrap().len(),
                1,
                "file-share human message is discovered, bot is ignored"
            );
            rig.slack.stop().await;
        });
    }
}

mod fixed_notice {
    use super::*;
    use fleet::storage::db::FixedNotice;
    use std::collections::BTreeMap;

    const CHANNEL: &str = "CTECHPR";
    const URL: &str = "https://github.com/o/r/pull/7";

    fn users(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(login, id)| (login.to_string(), id.to_string()))
            .collect()
    }

    fn due(rig: &Rig, email: Option<&str>) {
        due_for(rig, "alice", email);
    }

    fn due_for(rig: &Rig, reviewer: &str, email: Option<&str>) {
        let notice = FixedNotice {
            repo: "o/r".into(),
            number: 7,
            reviewer: reviewer.into(),
            event: "E1".into(),
            url: URL.into(),
            branch: "fix-7".into(),
            thread: Some("T1".into()),
            pushed_at: T0,
            state: "waiting".into(),
            email: None,
            detail: None,
        };
        let at = iso_string(T0);
        rig.storage
            .record_fixed_notices(std::slice::from_ref(&notice), &at)
            .expect("record");
        rig.storage
            .set_fixed_notice(&notice, "due", email, None, &at)
            .expect("due");
    }

    fn state(rig: &Rig) -> (String, Option<String>) {
        let row = rig
            .storage
            .fixed_notice("o/r", 7, "alice", "E1")
            .expect("read")
            .expect("row");
        (row.state, row.detail)
    }

    fn dms(rig: &Rig) -> Vec<String> {
        rig.sent("chat.postMessage")
            .iter()
            .filter(|body| body.get("thread_ts").is_none())
            .map(|body| body["text"].as_str().unwrap_or_default().to_string())
            .collect()
    }

    fn announced(rig: &Rig) -> String {
        let ts = format!("{}.000001", T0 / 1000 - 10);
        let stamp = fleet::storage::db::TechPrScan {
            channel: CHANNEL.into(),
            oldest: ts.clone(),
            latest: ts.clone(),
            cursor: String::new(),
            next_at: i64::MAX,
        };
        let message = fleet::storage::db::TechPrMessage {
            channel: CHANNEL.into(),
            ts: ts.clone(),
            prs: vec![("o/r".to_string(), 7)],
        };
        rig.storage
            .save_tech_pr_page(&stamp, &[message])
            .expect("announcement");
        ts
    }

    fn thread_replies(rig: &Rig) -> usize {
        rig.sent("chat.postMessage")
            .iter()
            .filter(|body| body.get("thread_ts").is_some())
            .count()
    }

    // it: the reviewers of one round share one #tech-pr reply
    #[test]
    fn one_reply_per_round_under_the_announcement() {
        run(async {
            let rig = rig_with(SlackConfig {
                tech_pr_channel: Some(CHANNEL.into()),
                ..base_config()
            });
            announced(&rig);
            due_for(&rig, "alice", None);
            due_for(&rig, "bob", None);
            rig.sweep().await;
            rig.sweep().await;
            assert_eq!(thread_replies(&rig), 1);
            let sent = rig.storage.fixed_notices(&["sent"]).expect("sent");
            assert_eq!(sent.len(), 2, "{sent:?}");
            assert!(rig.sent("conversations.open").is_empty());
            rig.slack.stop().await;
        });
    }

    // it: under a message announcing several PRs, each fixed PR gets its own named reply, in fixed_notice_text
    #[test]
    fn names_the_pr_under_a_multi_pr_announcement() {
        run(async {
            let rig = rig_with(SlackConfig {
                tech_pr_channel: Some(CHANNEL.into()),
                fixed_notice_text: "C'est fixé :white_check_mark:".into(),
                ..base_config()
            });
            let ts = format!("{}.000001", T0 / 1000 - 10);
            let stamp = fleet::storage::db::TechPrScan {
                channel: CHANNEL.into(),
                oldest: ts.clone(),
                latest: ts.clone(),
                cursor: String::new(),
                next_at: i64::MAX,
            };
            let message = fleet::storage::db::TechPrMessage {
                channel: CHANNEL.into(),
                ts: ts.clone(),
                prs: vec![("o/r".to_string(), 7), ("o/s".to_string(), 9)],
            };
            rig.storage
                .save_tech_pr_page(&stamp, &[message])
                .expect("announcement");
            due_for(&rig, "alice", None);
            due_for(&rig, "bob", None);
            let other = FixedNotice {
                repo: "o/s".into(),
                number: 9,
                reviewer: "alice".into(),
                event: "E1".into(),
                url: "https://github.com/o/s/pull/9".into(),
                branch: "fix-9".into(),
                thread: Some("T2".into()),
                pushed_at: T0,
                state: "waiting".into(),
                email: None,
                detail: None,
            };
            let at = iso_string(T0);
            rig.storage
                .record_fixed_notices(std::slice::from_ref(&other), &at)
                .expect("record");
            rig.storage
                .set_fixed_notice(&other, "due", None, None, &at)
                .expect("due");
            rig.sweep().await;
            rig.sweep().await;
            let mut texts: Vec<String> = rig
                .sent("chat.postMessage")
                .iter()
                .filter(|body| body["thread_ts"] == ts.as_str())
                .map(|body| body["text"].as_str().unwrap_or_default().to_string())
                .collect();
            texts.sort();
            assert_eq!(
                texts,
                [
                    format!("<{URL}|github.com/o/r/pull/7> C'est fixé :white_check_mark:"),
                    "<https://github.com/o/s/pull/9|github.com/o/s/pull/9> C'est fixé :white_check_mark:"
                        .to_string(),
                ]
            );
            rig.slack.stop().await;
        });
    }

    // it: a #tech-pr thread Slack refuses falls back to the DM
    #[test]
    fn a_refused_tech_pr_reply_falls_back_to_the_dm() {
        run(async {
            let rig = rig_with(SlackConfig {
                tech_pr_channel: Some(CHANNEL.into()),
                users: users(&[("alice", "U0ALICE")]),
                ..base_config()
            });
            announced(&rig);
            rig.queue(
                "chat.postMessage",
                r#"{"ok":false,"error":"thread_not_found"}"#,
                "200",
            );
            due(&rig, None);
            rig.sweep().await;
            assert_eq!(dms(&rig), [format!("<{URL}|r#7> Fixed :white_check_mark:")]);
            assert_eq!(state(&rig), ("sent".to_string(), Some("dm".to_string())));
            rig.slack.stop().await;
        });
    }

    // it: replies "Fixed" once in the thread of the PR's tech_pr_channel announcement
    #[test]
    fn replies_once_in_the_tech_pr_thread() {
        run(async {
            let rig = rig_with(SlackConfig {
                tech_pr_channel: Some(CHANNEL.into()),
                users: users(&[("alice", "U0ALICE")]),
                ..base_config()
            });
            let ts = format!("{}.000001", T0 / 1000 - 10);
            let stamp = fleet::storage::db::TechPrScan {
                channel: CHANNEL.into(),
                oldest: ts.clone(),
                latest: ts.clone(),
                cursor: String::new(),
                next_at: i64::MAX,
            };
            let message = fleet::storage::db::TechPrMessage {
                channel: CHANNEL.into(),
                ts: ts.clone(),
                prs: vec![("o/r".to_string(), 7)],
            };
            rig.storage
                .save_tech_pr_page(&stamp, &[message])
                .expect("announcement");
            due(&rig, None);
            rig.sweep().await;
            rig.sweep().await;
            let replies: Vec<Value> = rig
                .sent("chat.postMessage")
                .into_iter()
                .filter(|body| body.get("thread_ts").is_some())
                .collect();
            assert_eq!(replies.len(), 1, "{replies:?}");
            assert_eq!(replies[0]["channel"], CHANNEL);
            assert_eq!(replies[0]["thread_ts"], ts.as_str());
            assert_eq!(replies[0]["text"], "Fixed :white_check_mark:");
            assert!(rig.sent("conversations.open").is_empty());
            assert_eq!(state(&rig).0, "sent");
            assert!(
                rig.log()
                    .contains("slack: fixed notice for o/r#7 to alice: replied in tech-pr"),
                "{}",
                rig.log()
            );
            rig.slack.stop().await;
        });
    }

    // it: DMs the reviewer the [slack.users] override names when the PR was not announced
    #[test]
    fn dms_the_reviewer_named_by_the_override_map() {
        run(async {
            let rig = rig_with(SlackConfig {
                users: users(&[("alice", "U0ALICE")]),
                ..base_config()
            });
            due(&rig, Some("alice@o.com"));
            rig.sweep().await;
            let opened = rig.sent("conversations.open");
            assert_eq!(opened.len(), 1);
            assert_eq!(opened[0]["users"], "U0ALICE");
            assert_eq!(dms(&rig), [format!("<{URL}|r#7> Fixed :white_check_mark:")]);
            assert!(rig.sent("users.lookupByEmail").is_empty());
            assert!(
                rig.log()
                    .contains("slack: fixed notice for o/r#7 to alice: dm"),
                "{}",
                rig.log()
            );
            rig.slack.stop().await;
        });
    }

    // it: finds an unmapped reviewer by their verified email and caches the Slack id
    #[test]
    fn finds_the_reviewer_by_email() {
        run(async {
            let rig = rig_with(base_config());
            rig.queue(
                "users.lookupByEmail",
                r#"{"ok":true,"user":{"id":"U0ALICE"}}"#,
                "200",
            );
            due(&rig, Some("alice@o.com"));
            rig.sweep().await;
            assert_eq!(rig.sent("conversations.open")[0]["users"], "U0ALICE");
            assert_eq!(dms(&rig).len(), 1);
            let cached = rig
                .storage
                .reviewer_slack("alice", "")
                .expect("read")
                .expect("row");
            assert_eq!(cached.slack.as_deref(), Some("U0ALICE"));
            rig.slack.stop().await;
        });
    }

    // it: skips the DM, logged, when the app lacks users:read.email
    #[test]
    fn skips_the_dm_without_the_email_scope() {
        run(async {
            let rig = rig_with(base_config());
            rig.queue(
                "users.lookupByEmail",
                r#"{"ok":false,"error":"missing_scope","needed":"users:read.email","provided":"chat:write"}"#,
                "200",
            );
            due(&rig, Some("alice@o.com"));
            rig.sweep().await;
            rig.sweep().await;
            assert!(dms(&rig).is_empty());
            assert_eq!(
                state(&rig),
                ("skipped".to_string(), Some("missing_scope".to_string()))
            );
            assert_eq!(
                rig.log()
                    .matches("slack: fixed notice for o/r#7 to alice: skipped (missing_scope)")
                    .count(),
                1,
                "{}",
                rig.log()
            );
            rig.slack.stop().await;
        });
    }

    // it: holds a due notice through the quiet window and sends it after
    #[test]
    fn holds_the_notice_in_quiet_hours() {
        run(async {
            let rig = rig_with(SlackConfig {
                quiet: Some((60, 120)),
                users: users(&[("alice", "U0ALICE")]),
                ..base_config()
            });
            due(&rig, None);
            sweep_at(&rig, day_at(1, 30)).await;
            assert!(dms(&rig).is_empty());
            assert_eq!(state(&rig).0, "due");
            sweep_at(&rig, day_at(2, 0)).await;
            assert_eq!(dms(&rig).len(), 1);
            rig.slack.stop().await;
        });
    }

    fn pending_dm(rig: &Rig) -> String {
        let keys = rig.storage.slack_sending_keys().expect("keys");
        assert_eq!(keys.len(), 1, "{keys:?}");
        assert_eq!(keys[0].0, SlackKind::Notice);
        keys[0].1.clone()
    }

    fn ambiguous_dm(rig: &Rig) {
        due(rig, None);
        rig.queue("chat.postMessage", "{}", "500 ");
    }

    fn overridden() -> SlackConfig {
        SlackConfig {
            users: users(&[("alice", "U0ALICE")]),
            ..base_config()
        }
    }

    // it: an ambiguous DM is held until the check, then adopted without a second message
    #[test]
    fn an_ambiguous_dm_is_adopted_by_the_check_and_not_sent_again() {
        run(async {
            let rig = rig_with(overridden());
            ambiguous_dm(&rig);
            rig.sweep().await;
            assert_eq!(dms(&rig).len(), 1);
            assert_eq!(state(&rig).0, "due");
            let item = pending_dm(&rig);
            rig.sweep().await;
            assert_eq!(dms(&rig).len(), 1);
            rig.queue(
                "conversations.history",
                &history(&[notice_marker(&item, "9.9", None)], ""),
                "200 ",
            );
            rig.wait_check();
            rig.sweep().await;
            assert_eq!(dms(&rig).len(), 1);
            assert_eq!(state(&rig).0, "sent");
            assert!(rig.storage.slack_sending_keys().unwrap().is_empty());
            rig.slack.stop().await;
        });
    }

    // it: an ambiguous DM the history lacks is sent again, once
    #[test]
    fn an_ambiguous_dm_absent_from_the_history_is_sent_again() {
        run(async {
            let rig = rig_with(overridden());
            ambiguous_dm(&rig);
            rig.sweep().await;
            assert_eq!(dms(&rig).len(), 1);
            rig.queue("conversations.history", &history(&[], ""), "200 ");
            rig.wait_check();
            rig.sweep().await;
            assert_eq!(dms(&rig).len(), 2);
            assert_eq!(state(&rig).0, "sent");
            rig.slack.stop().await;
        });
    }

    // it: an ambiguous reply under the announcement is adopted from the thread, not repeated
    #[test]
    fn an_ambiguous_thread_reply_is_adopted_by_the_check_and_not_repeated() {
        run(async {
            let rig = rig_with(SlackConfig {
                tech_pr_channel: Some(CHANNEL.into()),
                ..base_config()
            });
            let ts = announced(&rig);
            ambiguous_dm(&rig);
            rig.sweep().await;
            assert_eq!(thread_replies(&rig), 1);
            assert_eq!(state(&rig).0, "due");
            let item = pending_dm(&rig);
            rig.queue(
                "conversations.replies",
                &history(&[notice_marker(&item, "9.9", Some(&ts))], ""),
                "200 ",
            );
            rig.wait_check();
            rig.sweep().await;
            assert_eq!(thread_replies(&rig), 1);
            assert_eq!(state(&rig).0, "sent");
            rig.slack.stop().await;
        });
    }

    // it: an ambiguous refusal in the announcement thread is held, never turned into a DM
    #[test]
    fn an_ambiguous_thread_error_does_not_fall_back_to_the_dm() {
        run(async {
            let rig = rig_with(SlackConfig {
                tech_pr_channel: Some(CHANNEL.into()),
                users: users(&[("alice", "U0ALICE")]),
                ..base_config()
            });
            announced(&rig);
            due(&rig, None);
            rig.queue(
                "chat.postMessage",
                r#"{"ok":false,"error":"internal_error"}"#,
                "200 ",
            );
            rig.sweep().await;
            assert_eq!(thread_replies(&rig), 1);
            assert!(dms(&rig).is_empty());
            assert!(rig.sent("conversations.open").is_empty());
            assert_eq!(state(&rig).0, "due");
            pending_dm(&rig);
            rig.slack.stop().await;
        });
    }

    // it: a thread reply held by the check is not sent as a DM once the announcement is gone
    #[test]
    fn a_route_change_waits_for_the_held_thread_reply() {
        run(async {
            let rig = rig_with(SlackConfig {
                tech_pr_channel: Some(CHANNEL.into()),
                ..overridden()
            });
            announced(&rig);
            due(&rig, None);
            rig.queue("chat.postMessage", "{}", "500 ");
            rig.sweep().await;
            assert_eq!(thread_replies(&rig), 1);
            pending_dm(&rig);
            rig.storage
                .prune_tech_pr_messages(i64::MAX)
                .expect("announcement gone");
            rig.sweep().await;
            assert!(dms(&rig).is_empty());
            assert_eq!(state(&rig).0, "due");
            rig.slack.stop().await;
        });
    }

    // it: after a route change, the check adopts the held thread reply and no DM follows
    #[test]
    fn a_route_change_adopts_the_held_thread_reply_without_a_dm() {
        run(async {
            let rig = rig_with(SlackConfig {
                tech_pr_channel: Some(CHANNEL.into()),
                ..overridden()
            });
            let ts = announced(&rig);
            due(&rig, None);
            rig.queue("chat.postMessage", "{}", "500 ");
            rig.sweep().await;
            let item = pending_dm(&rig);
            rig.storage
                .prune_tech_pr_messages(i64::MAX)
                .expect("announcement gone");
            rig.queue(
                "conversations.replies",
                &history(&[notice_marker(&item, "9.9", Some(&ts))], ""),
                "200 ",
            );
            rig.wait_check();
            rig.sweep().await;
            assert!(dms(&rig).is_empty());
            assert_eq!(state(&rig).0, "sent");
            assert!(rig.storage.slack_sending_keys().unwrap().is_empty());
            rig.slack.stop().await;
        });
    }

    // it: after a route change, a thread reply the check does not find lets the DM go, once
    #[test]
    fn a_route_change_sends_the_dm_once_the_thread_reply_is_absent() {
        run(async {
            let rig = rig_with(SlackConfig {
                tech_pr_channel: Some(CHANNEL.into()),
                ..overridden()
            });
            announced(&rig);
            due(&rig, None);
            rig.queue("chat.postMessage", "{}", "500 ");
            rig.sweep().await;
            rig.storage
                .prune_tech_pr_messages(i64::MAX)
                .expect("announcement gone");
            rig.queue("conversations.replies", &history(&[], ""), "200 ");
            rig.wait_check();
            rig.sweep().await;
            assert_eq!(dms(&rig).len(), 1);
            assert_eq!(state(&rig).0, "sent");
            rig.slack.stop().await;
        });
    }

    // it: the round's other reviewer is not sent a DM once the shared reply is adopted after a route change
    #[test]
    fn a_route_change_leaves_every_reviewer_of_the_round_without_a_dm() {
        run(async {
            let rig = rig_with(SlackConfig {
                tech_pr_channel: Some(CHANNEL.into()),
                users: users(&[("alice", "U0ALICE"), ("bob", "U0BOB")]),
                ..base_config()
            });
            let ts = announced(&rig);
            due_for(&rig, "alice", None);
            due_for(&rig, "bob", None);
            rig.queue("chat.postMessage", "{}", "500 ");
            rig.sweep().await;
            let item = pending_dm(&rig);
            rig.storage
                .prune_tech_pr_messages(i64::MAX)
                .expect("announcement gone");
            rig.queue(
                "conversations.replies",
                &history(&[notice_marker(&item, "9.9", Some(&ts))], ""),
                "200 ",
            );
            rig.wait_check();
            rig.sweep().await;
            rig.sweep().await;
            assert!(dms(&rig).is_empty());
            let sent = rig.storage.fixed_notices(&["sent"]).expect("sent");
            assert_eq!(sent.len(), 2, "{sent:?}");
            rig.slack.stop().await;
        });
    }

    // it: sends nothing when fixed_notice is off
    #[test]
    fn sends_nothing_when_off() {
        run(async {
            let rig = rig_with(SlackConfig {
                fixed_notice: false,
                users: users(&[("alice", "U0ALICE")]),
                ..base_config()
            });
            due(&rig, None);
            rig.sweep().await;
            assert!(dms(&rig).is_empty());
            assert_eq!(state(&rig).0, "due");
            rig.slack.stop().await;
        });
    }
}

#[test]
fn desktop_silence_keeps_nonoperational_digest_lines_pending() {
    run(async {
        let rig = digest_rig();
        let red = red_at(&rig, 7);
        sweep_at(&rig, day_at(8, 58)).await;
        rig.storage.set_desktop_quiet(true).unwrap();
        rig.ask("waiting", T0);
        let budget = crate::support::owner_event(
            &rig.storage,
            fleet::storage::db::EventKind::Budget,
            "t",
            json!({"slug":"t"}),
            &iso_string(T0),
        );
        rig.storage
            .capture_digest(
                "event",
                &budget,
                "",
                "Cost limit",
                &iso_string(day_at(8, 59)),
            )
            .unwrap();
        sweep_at(&rig, day_at(9, 0)).await;
        let posts = rig.sent("chat.postMessage");
        let digest = posts
            .iter()
            .find(|p| p["blocks"][0]["text"]["text"] == "Digest")
            .unwrap();
        assert_eq!(digest_lines(digest), ["Cost limit"]);
        let lines = rig.storage.digest_pending().unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].1, red);
        assert!(!posts.iter().any(|p| p.to_string().contains("waiting")));
        rig.storage.set_desktop_quiet(false).unwrap();
        sweep_at(&rig, day_at(9, 1)).await;
        assert!(
            rig.sent("chat.postMessage")
                .iter()
                .any(|p| p.to_string().contains("waiting"))
        );
    });
}
