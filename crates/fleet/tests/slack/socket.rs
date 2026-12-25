use super::common::database::open_storage;
use crate::common::support::{Setup, call, run};
use crate::common::{FleetFixture, write_fleet};
use crate::support::{Fake, fake, write_curl, write_script};
use fleet::config::schema::SlackConfig;
use fleet::daemon::daemon::{Daemon, start_daemon};
use fleet::daemon::slack::api::SlackApi;
use fleet::daemon::slack::{Request, Slack, SlackOptions, TopoFn, create_slack};
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use tempfile::TempDir;
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{WebSocketStream, accept_async};

const BOT_KEY: &str = "xoxb-socketbot0123456789";
const APP_KEY: &str = "xapp-1-A0SOCKET-0123456789-abcdef";

const CURL: &str = r#"
add('argv', join '', map { "$_\n" } @ARGV);
my $n = numbered();
my $url = text('wsurl');
my %answers = (
    'auth.test' => qq({"ok":true,"user_id":"UBOT","url":"https://team.slack.com/"}\n200 ),
    'apps.connections.open' => -f "$dir/ratelimited"
        ? qq({"ok":false,"error":"ratelimited"}\n429 600)
        : qq({"ok":true,"url":"$url"}\n200 ),
    'chat.postMessage' => -f "$dir/authfail"
        ? qq({"ok":false,"error":"invalid_auth"}\n200 )
        : qq({"ok":true,"ts":"1.000200"}\n200 ),
);
print $answers{$method} // qq({"ok":true}\n200 );
"#;

const SECURITY: &str = r#"#!/bin/sh
dir="${0%/*}"
# `lookup -- service <name>` on Linux, `find-generic-password -s <name>` on macOS.
[ "$1" != lookup ] || shift
echo "$3" >> "$dir/keys"
case "$3" in
  fleet-slack-bot) cat "$dir/bot" 2>/dev/null || exit 44 ;;
  fleet-slack-app) cat "$dir/app" 2>/dev/null || exit 44 ;;
  *) exit 44 ;;
esac
"#;

type Ws = WebSocketStream<TcpStream>;

struct Rig {
    fake: Fake,
    slack: Rc<Slack>,
    lines: Rc<RefCell<Vec<String>>>,
    sleeps: Rc<RefCell<Vec<Duration>>>,
    limit: Rc<Cell<usize>>,
    block: Rc<Cell<bool>>,
    started: Rc<Cell<usize>>,
    active: Rc<Cell<usize>>,
    _db: TempDir,
}

fn prepare(fake: &Fake, url: &str) {
    write_curl(&fake.path("curl"), CURL);
    write_script(&fake.path("security"), SECURITY);
    std::fs::write(fake.path("bot"), format!("{BOT_KEY}\n")).expect("bot");
    std::fs::write(fake.path("app"), format!("{APP_KEY}\n")).expect("app");
    std::fs::write(fake.path("wsurl"), url).expect("url");
}

fn rig(url: &str) -> Rig {
    let fake = fake();
    prepare(&fake, url);
    let db = crate::common::temp_dir();
    let storage = Rc::new(open_storage(db.path().join("fleet.sqlite")).expect("open"));
    let lines = Rc::new(RefCell::new(Vec::<String>::new()));
    let sleeps = Rc::new(RefCell::new(Vec::<Duration>::new()));
    let limit = Rc::new(Cell::new(usize::MAX));
    let block = Rc::new(Cell::new(false));
    let started = Rc::new(Cell::new(0));
    let active = Rc::new(Cell::new(0));
    let topo: TopoFn = {
        let block = Rc::clone(&block);
        let started = Rc::clone(&started);
        let active = Rc::clone(&active);
        Rc::new(move |_| {
            started.set(started.get() + 1);
            let block = Rc::clone(&block);
            let active = Rc::clone(&active);
            Box::pin(async move {
                struct Active(Rc<Cell<usize>>);
                impl Drop for Active {
                    fn drop(&mut self) {
                        self.0.set(self.0.get() - 1);
                    }
                }
                active.set(active.get() + 1);
                let _active = Active(active);
                while block.get() {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                Ok(None)
            })
        })
    };
    let slack = create_slack(SlackOptions {
        source_policy: None,
        storage: Rc::clone(&storage),
        api: SlackApi::new(
            fake.path("curl").to_str().expect("path"),
            fake.path("security").to_str().expect("path"),
        ),
        auto_verdict: false,
        config: SlackConfig {
            owner: "U0OWNER".to_string(),
            channel: None,
            bot_keychain: "fleet-slack-bot".to_string(),
            app_keychain: "fleet-slack-app".to_string(),
            ..SlackConfig::default()
        },
        timezone: "UTC".to_string(),
        log: {
            let lines = Rc::clone(&lines);
            Rc::new(move |line| lines.borrow_mut().push(line.to_string()))
        },
        on_fatal: Rc::new(|error| panic!("fatal: {}", error.message())),
        now: None,
        mono: None,
        sweep_ms: Some(3_600_000),
        sleep: {
            let sleeps = Rc::clone(&sleeps);
            let limit = Rc::clone(&limit);
            Some(Rc::new(move |duration| {
                sleeps.borrow_mut().push(duration);
                let sleeps = Rc::clone(&sleeps);
                let limit = Rc::clone(&limit);
                Box::pin(async move {
                    while sleeps.borrow().len() > limit.get() {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                })
            }))
        },
        actions: crate::support::slack_actions(
            &storage,
            topo,
            Rc::new(String::new),
            crate::support::idle_chief(),
            None,
        ),
    });
    Rig {
        fake,
        slack,
        lines,
        sleeps,
        limit,
        block,
        started,
        active,
        _db: db,
    }
}

impl Rig {
    fn count(&self, line: &str) -> usize {
        self.lines.borrow().iter().filter(|l| *l == line).count()
    }
}

async fn wait_for(mut condition: impl FnMut() -> bool) {
    for _ in 0..1000 {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("condition not met in time");
}

async fn bind() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let url = format!("ws://{}/", listener.local_addr().expect("addr"));
    (listener, url)
}

async fn accept(listener: &TcpListener) -> Ws {
    let (stream, _) = tokio::time::timeout(Duration::from_secs(10), listener.accept())
        .await
        .expect("a connection in time")
        .expect("accept");
    accept_async(stream).await.expect("handshake")
}

async fn text(ws: &mut Ws) -> String {
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(10), ws.next())
            .await
            .expect("a frame in time");
        if let Some(Ok(Message::Text(text))) = frame {
            return text.as_str().to_string();
        }
        assert!(frame.is_some(), "socket closed");
    }
}

async fn send(ws: &mut Ws, value: serde_json::Value) {
    ws.send(Message::text(value.to_string()))
        .await
        .expect("send");
}

/// Reads to the end, which answers the close of the daemon as Slack does.
async fn finish(mut ws: Ws) {
    while ws.next().await.is_some() {}
}

async fn stop(daemon: &Daemon, ws: Option<Ws>) {
    let closing = async {
        if let Some(ws) = ws {
            finish(ws).await;
        }
    };
    let (stopped, ()) = tokio::join!(daemon.stop(), closing);
    stopped.unwrap();
}

fn hello() -> serde_json::Value {
    json!({"type": "hello", "num_connections": 1})
}

fn event(id: &str) -> serde_json::Value {
    json!({"type": "events_api", "envelope_id": id, "payload": {"event": {"user": "U1"}}})
}

fn topo_request(id: &str) -> serde_json::Value {
    json!({"type": "events_api", "envelope_id": id, "payload": {"event": {
        "type": "message", "channel": "D0DMCHAN", "user": "U0OWNER", "text": "topo",
        "ts": format!("{id}.1"), "channel_type": "im",
    }}})
}

// it: connects, keeps the bot user id, reports connected, and acks an envelope after the accept hook ran
#[test]
fn connects_and_acks_each_envelope_after_the_accept_hook() {
    run(async {
        let (listener, url) = bind().await;
        let rig = rig(&url);
        assert_eq!(rig.slack.status(), "connecting");
        rig.slack.start();
        rig.slack.start_reader();
        let mut ws = accept(&listener).await;
        send(&mut ws, hello()).await;
        wait_for(|| rig.slack.status() == "connected").await;
        assert_eq!(rig.slack.bot_user().as_deref(), Some("UBOT"));
        assert_eq!(rig.count("slack: connected"), 1);
        send(&mut ws, event("E1")).await;
        assert_eq!(text(&mut ws).await, r#"{"envelope_id":"E1"}"#);
        assert_eq!(rig.count("slack: ignored events_api from U1"), 1);
        assert!(
            !rig.lines
                .borrow()
                .iter()
                .any(|l| l.contains("ignored hello"))
        );
        let everything = rig.lines.borrow().join("\n") + &rig.fake.read("argv");
        assert!(!everything.contains(BOT_KEY) && !everything.contains(APP_KEY));
        assert!(!everything.contains("ws://"));
        rig.slack.stop().await;
    });
}

// it: reconnects after a disconnect envelope, logging the reason once
#[test]
fn reconnects_after_a_disconnect_envelope() {
    run(async {
        let (listener, url) = bind().await;
        let rig = rig(&url);
        rig.limit.set(0);
        rig.slack.start();
        rig.slack.start_reader();
        let mut first = accept(&listener).await;
        send(&mut first, hello()).await;
        wait_for(|| rig.slack.status() == "connected").await;
        send(
            &mut first,
            json!({"type": "disconnect", "reason": "refresh_requested"}),
        )
        .await;
        wait_for(|| rig.slack.status() == "disconnected: slack asked").await;
        wait_for(|| rig.sleeps.borrow().len() == 1).await;
        assert_eq!(rig.sleeps.borrow()[0], Duration::from_secs(1));
        rig.limit.set(usize::MAX);
        let mut second = accept(&listener).await;
        send(&mut second, hello()).await;
        wait_for(|| rig.slack.status() == "connected").await;
        assert_eq!(rig.count("slack: disconnected: slack asked"), 1);
        assert_eq!(rig.count("slack: connected"), 2);
        rig.slack.stop().await;
    });
}

// it: backs off 1, 2, 4 up to 60 seconds on a refused connection and reports network
#[test]
fn backs_off_to_sixty_seconds_when_the_connection_is_refused() {
    run(async {
        let (listener, url) = bind().await;
        drop(listener);
        let rig = rig(&url);
        rig.limit.set(8);
        rig.slack.start();
        rig.slack.start_reader();
        wait_for(|| rig.sleeps.borrow().len() == 9).await;
        let seconds: Vec<u64> = rig.sleeps.borrow().iter().map(Duration::as_secs).collect();
        assert_eq!(seconds[..8], [1, 2, 4, 8, 16, 32, 60, 60]);
        assert_eq!(rig.slack.status(), "disconnected: network");
        assert_eq!(rig.count("slack: disconnected: network"), 1);
        rig.slack.stop().await;
    });
}

// it: waits the Retry-After of a rate-limited connection before the next try
#[test]
fn waits_the_retry_after_of_a_rate_limited_connection() {
    run(async {
        let (_listener, url) = bind().await;
        let rig = rig(&url);
        std::fs::write(rig.fake.path("ratelimited"), "").expect("write");
        rig.limit.set(2);
        rig.slack.start();
        rig.slack.start_reader();
        wait_for(|| rig.sleeps.borrow().len() == 3).await;
        let seconds: Vec<u64> = rig.sleeps.borrow().iter().map(Duration::as_secs).collect();
        assert_eq!(seconds, [600, 600, 600]);
        assert_eq!(rig.slack.status(), "disconnected: network");
        rig.slack.stop().await;
    });
}

// it: reports no token when the app token is missing, logs it once, and retries with the backoff
#[test]
fn reports_no_token_for_a_missing_app_token() {
    run(async {
        let (_listener, url) = bind().await;
        let rig = rig(&url);
        std::fs::remove_file(rig.fake.path("app")).expect("remove");
        rig.limit.set(2);
        rig.slack.start();
        rig.slack.start_reader();
        wait_for(|| rig.sleeps.borrow().len() == 3).await;
        assert_eq!(rig.slack.status(), "disconnected: no token");
        assert_eq!(rig.count("slack: disconnected: no token"), 1);
        assert_eq!(
            rig.count("slack: no valid app token in the Keychain (fleet-slack-app)"),
            1
        );
        let seconds: Vec<u64> = rig.sleeps.borrow().iter().map(Duration::as_secs).collect();
        assert_eq!(seconds, [1, 2, 4]);
        assert!(!rig.fake.path("calls").exists());
        rig.slack.stop().await;
    });
}

// it: acks the next envelope while the follow-up of the first is still blocked
#[test]
fn acks_while_a_follow_up_is_blocked() {
    run(async {
        let (listener, url) = bind().await;
        let rig = rig(&url);
        rig.block.set(true);
        rig.limit.set(0);
        rig.slack.start();
        rig.slack.start_reader();
        let mut ws = accept(&listener).await;
        send(&mut ws, hello()).await;
        send(&mut ws, topo_request("E1")).await;
        send(&mut ws, topo_request("E2")).await;
        assert_eq!(text(&mut ws).await, r#"{"envelope_id":"E1"}"#);
        assert_eq!(text(&mut ws).await, r#"{"envelope_id":"E2"}"#);
        wait_for(|| rig.started.get() == 2).await;
        send(&mut ws, json!({"type": "disconnect"})).await;
        finish(ws).await;
        wait_for(|| rig.slack.status() == "disconnected: slack asked").await;
        rig.block.set(false);
        rig.limit.set(usize::MAX);
        rig.slack.stop().await;
    });
}

#[test]
fn stop_joins_blocked_follow_ups_received_over_the_socket() {
    run(async {
        let (listener, url) = bind().await;
        let rig = rig(&url);
        rig.block.set(true);
        rig.slack.start();
        rig.slack.start_reader();
        let mut ws = accept(&listener).await;
        send(&mut ws, hello()).await;
        send(&mut ws, topo_request("E1")).await;
        send(&mut ws, topo_request("E2")).await;
        assert_eq!(text(&mut ws).await, r#"{"envelope_id":"E1"}"#);
        assert_eq!(text(&mut ws).await, r#"{"envelope_id":"E2"}"#);
        wait_for(|| rig.active.get() == 2).await;
        tokio::time::timeout(Duration::from_secs(10), rig.slack.stop())
            .await
            .expect("stop");
        assert_eq!(
            rig.active.get(),
            0,
            "stop must drop both admitted follow-up futures"
        );
    });
}

// it: closes the socket and ends the reader on stop
#[test]
fn stops_cleanly_during_a_connection() {
    run(async {
        let (listener, url) = bind().await;
        let rig = rig(&url);
        rig.slack.start();
        rig.slack.start_reader();
        let mut ws = accept(&listener).await;
        send(&mut ws, hello()).await;
        wait_for(|| rig.slack.status() == "connected").await;
        tokio::time::timeout(Duration::from_secs(5), rig.slack.stop())
            .await
            .expect("stop in time");
        let end = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("the socket ends");
        assert!(matches!(
            end,
            None | Some(Ok(Message::Close(_))) | Some(Err(_))
        ));
        assert!(rig.sleeps.borrow().is_empty());
    });
}

// it: drops the socket and reads the Keychain again when the writer gets an auth error
#[test]
fn reconnects_after_a_writer_auth_error() {
    run(async {
        let (listener, url) = bind().await;
        let rig = rig(&url);
        rig.limit.set(0);
        rig.slack.start();
        rig.slack.start_reader();
        let mut first = accept(&listener).await;
        send(&mut first, hello()).await;
        wait_for(|| rig.slack.status() == "connected").await;
        std::fs::write(rig.fake.path("authfail"), "").expect("authfail");
        rig.slack.enqueue(Request::Reply {
            channel: "D0DMCHAN".to_string(),
            thread_ts: "1.000100".to_string(),
            parts: vec!["hello".to_string()],
            style: fleet::daemon::slack::ReplyStyle::Markdown,
            ack: None,
            private: false,
        });
        wait_for(|| rig.slack.status() == "disconnected: auth").await;
        assert_eq!(rig.count("slack: disconnected: auth"), 1);
        let end = tokio::time::timeout(Duration::from_secs(5), first.next())
            .await
            .expect("the socket ends");
        assert!(matches!(
            end,
            None | Some(Ok(Message::Close(_))) | Some(Err(_))
        ));
        rig.limit.set(usize::MAX);
        let mut second = accept(&listener).await;
        send(&mut second, hello()).await;
        wait_for(|| rig.slack.status() == "connected").await;
        let keys = rig.fake.read("keys");
        assert!(keys.lines().filter(|l| *l == "fleet-slack-bot").count() >= 2);
        rig.slack.stop().await;
    });
}

#[test]
fn daemon_fleet_review_refuses_anything_but_one_pull_request_url() {
    assert_watcher_route("bad-url");
}

#[test]
fn daemon_fleet_review_refuses_a_paused_fleet() {
    assert_watcher_route("fleet-paused");
}

#[test]
fn daemon_watcher_routes_a_foreign_pr_to_a_review_request_through_the_shortcut() {
    assert_watcher_route("shortcut");
}

#[test]
fn daemon_watcher_routes_foreign_without_slack_and_refuses_worker_fallback_without_slack() {
    for entry in ["foreign-acmeco-no-slack", "worker-no-slack"] {
        assert_watcher_route(entry);
    }
}

#[test]
fn daemon_review_refuses_own_pr_before_dedup() {
    assert_watcher_route("own-refused");
}

#[test]
fn daemon_watcher_two_requests_at_once_write_once() {
    assert_watcher_route("two-at-once");
}

#[test]
fn daemon_watcher_request_is_not_sent_again_after_a_restart() {
    assert_watcher_route("restart");
}

#[test]
fn daemon_watcher_settles_a_foreign_watcher_row_left_by_the_previous_build() {
    assert_watcher_route("old-row");
}

fn assert_watcher_route(entry: &str) {
    run(async {
        let (listener, url) = bind().await;
        let fake = fake();
        prepare(&fake, &url);
        let curl = CURL
            .replace(
                "my %answers = (",
                r#"my %answers = (
    'conversations.open' => qq({"ok":true,"channel":{"id":"D0DMCHAN"}}\n200 ),"#,
            )
            .replace(
                r#"{"ok":true,"ts":"1.000200"}"#,
                r#"{"ok":true,"channel":"D0DMCHAN","ts":"$n.000200"}"#,
            );
        write_curl(&fake.path("curl"), &curl);
        let gh = crate::common::gh::fake_gh();
        let head = "a".repeat(40);
        let own = entry == "own-refused";
        let author = if own { "me" } else { "other" };
        let watcher_on = entry != "worker-no-slack";
        let slack_on = !matches!(entry, "foreign-acmeco-no-slack" | "worker-no-slack");
        let watcher = crate::common::temp_dir();
        std::fs::write(watcher.path().join("mode"), "auto\n").unwrap();
        std::fs::write(watcher.path().join("owners"), "o\n").unwrap();
        std::fs::write(
            watcher.path().join("state.json"),
            json!({"cursor": fleet::time::now_ms() / 1000 - 60, "runs": {}, "skips": {}, "needs_person": {}, "seen": {}}).to_string(),
        )
        .unwrap();
        let pull = |requested: bool| json!({"argv":["api","repos/o/r/pulls/7"],"stdout":json!({"draft":false,"head":{"sha":head},"requested_reviewers":if requested { json!([{"login":"me"}]) } else { json!([]) }}).to_string()});
        let base = |requested: bool| {
            vec![
                json!({"argv":["api","user","--jq",".login"],"stdout":"me\n"}),
                json!({"argv":["pr","view","7","--repo","o/r","--json","state,author,headRefName,headRefOid,url"],"stdout":json!({"state":"OPEN","author":{"login":author},"headRefName":"branch","headRefOid":head,"url":"https://github.com/o/r/pull/7"}).to_string()}),
                json!({"argv":["pr","view","7","--repo","o/r","--json","state,isDraft,headRefOid"],"stdout":json!({"state":"OPEN","isDraft":false,"headRefOid":head}).to_string()}),
                json!({"argv":["api","repos/o/r/pulls/7/reviews?per_page=100","--paginate","--slurp"],"stdout":"[[]]"}),
                pull(requested),
            ]
        };
        let mut routes = base(false);
        routes.push(json!({"argv":["api","-X","POST","repos/o/r/pulls/7/requested_reviewers","-f","reviewers[]=me"],"stdout":"{}","becomes":base(true)}));
        gh.set(&json!({ "routes": routes }));
        let claude_home = fake.path("claude-home");
        std::fs::create_dir_all(&claude_home).unwrap();
        let sources = if watcher_on {
            format!(
                "[sources]\nreview-watch = \"{}\"\n",
                watcher.path().display()
            )
        } else {
            String::new()
        };
        let slack = if slack_on {
            "[slack]\nowner = \"U0OWNER\"\n"
        } else {
            ""
        };
        let setup = Setup::with_fleet(write_fleet(FleetFixture {
            toml: Some(format!(
                "timezone = \"UTC\"\n[binaries]\nnode = \"/usr/bin/true\"\nherdr = \"/usr/bin/true\"\nclaude = \"/usr/bin/true\"\ngh = \"{}\"\ncurl = \"{}\"\nsecurity = \"{}\"\n[homes]\nclaude = \"{}\"\n{sources}{slack}",
                gh.binary.display(),
                fake.path("curl").display(),
                fake.path("security").display(),
                claude_home.display(),
            )),
            ..FleetFixture::default()
        }));
        if entry == "old-row" {
            std::fs::create_dir_all(setup.data_dir()).unwrap();
            let storage = open_storage(setup.data_dir().join("fleet.sqlite")).unwrap();
            storage
                .insert_slack_review(&fleet::storage::db::SlackReview {
                    thread: format!("w-{}", "1".repeat(32)),
                    channel: "D0DMCHAN".into(),
                    root_ts: "1.0".into(),
                    request_ts: "1.0".into(),
                    repo: "o/r".into(),
                    number: 7,
                    head: head.clone(),
                    reviewer: "me".into(),
                    own: false,
                    baseline_review: 0,
                    executor: fleet::storage::db::SlackReviewExecutor::Watcher,
                    receipt: None,
                    created_at: fleet::time::iso_string(fleet::time::now_ms()),
                    verify_started_at: None,
                    result: None,
                    reaction: "pending".into(),
                    reacted_at: None,
                })
                .unwrap();
            drop(storage);
        }
        if entry == "own-refused" {
            // Seed a pending thread review on the same own PR to prove own-PR refusal
            // runs BEFORE pending_slack_review_for deduplication.
            std::fs::create_dir_all(setup.data_dir()).unwrap();
            let storage = open_storage(setup.data_dir().join("fleet.sqlite")).unwrap();
            storage
                .record_thread_with_slack_review(
                    &fleet::storage::db::NewThread {
                        id: "t-own-pending".into(),
                        project: "p1".into(),
                        slug: "own-pending".into(),
                        repo: None,
                        dir: "/tmp/own-pending".into(),
                        task: "review".into(),
                        created_by: "owner".into(),
                        kind: Some(fleet::storage::db::ThreadKind::Discussion),
                        parent: None,
                        model: None,
                        effort: None,
                        harness: None,
                        profile: None,
                        done_when: None,
                    },
                    Some(&fleet::storage::db::SlackReview {
                        thread: "t-own-pending".into(),
                        channel: "D0DMCHAN".into(),
                        root_ts: "1.0".into(),
                        request_ts: "1.0".into(),
                        repo: "o/r".into(),
                        number: 7,
                        head: head.clone(),
                        reviewer: "me".into(),
                        own: true,
                        baseline_review: 0,
                        executor: fleet::storage::db::SlackReviewExecutor::Thread,
                        receipt: None,
                        created_at: fleet::time::iso_string(fleet::time::now_ms()),
                        verify_started_at: None,
                        result: None,
                        reaction: "pending".into(),
                        reacted_at: None,
                    }),
                )
                .unwrap();
            drop(storage);
        }
        let mut options = setup.options();
        options.log = Some(Rc::new(|_| {}));
        let mut daemon = start_daemon(options).await.unwrap();
        let connect = async || {
            let mut ws = accept(&listener).await;
            send(&mut ws, hello()).await;
            ws
        };
        let mut ws = if slack_on {
            Some(connect().await)
        } else {
            None
        };
        let pr = "https://github.com/o/r/pull/7";
        let review_url = |daemon: &Daemon, target: &str| {
            let socket = daemon.socket_path.clone();
            let target = target.to_string();
            async move { call(&socket, json!({"method":"review","params":{"url":target}})).await }
        };
        let review = |daemon: &Daemon| review_url(daemon, pr);
        let count = |table: &str| {
            let db = rusqlite::Connection::open_with_flags(
                setup.data_dir().join("fleet.sqlite"),
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .unwrap();
            db.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap()
        };
        let posts = || {
            gh.calls()
                .iter()
                .filter(|c| c["argv"].as_array().unwrap().iter().any(|a| a == "POST"))
                .count()
        };
        let slack_calls = || {
            let calls = std::fs::read_to_string(fake.path("n"))
                .unwrap_or_default()
                .trim()
                .parse::<usize>()
                .unwrap_or(0);
            (1..=calls)
                .map(|n| {
                    std::fs::read_to_string(fake.path(&format!("call.{n}"))).unwrap_or_default()
                })
                .collect::<Vec<_>>()
        };
        match entry {
            "bad-url" => {
                for bad in [
                    "",
                    "not a url",
                    "https://github.com/o/r",
                    "https://github.com/o/r/pull/7 https://github.com/o/r/pull/8",
                    "https://github.com/o/r/pull/7 and words",
                    "https://github.com/o/r/pull/7/../8",
                    "junkhttps://github.com/o/r/pull/7",
                    "<https://github.com/o/r/pull/7>",
                ] {
                    let answer = review_url(&daemon, bad).await;
                    assert_eq!(answer["ok"], json!(false), "{bad}");
                    assert!(
                        answer["error"].as_str().is_some_and(
                            |text| text.contains("exactly one GitHub pull request URL")
                        ),
                        "{answer}"
                    );
                }
                assert_eq!(
                    (posts(), count("slack_reviews"), count("threads")),
                    (0, 0, 0)
                );
            }
            "fleet-paused" => {
                assert_eq!(
                    call(&daemon.socket_path, json!({"method":"pause"})).await["ok"],
                    json!(true)
                );
                let answer = review(&daemon).await;
                assert_eq!(answer["ok"], json!(false));
                assert!(
                    answer["error"]
                        .as_str()
                        .is_some_and(|text| text.contains("fleet est en pause")),
                    "{answer}"
                );
                assert_eq!(
                    (posts(), count("slack_reviews"), count("threads")),
                    (0, 0, 0)
                );
            }
            "old-row" => {
                let db = rusqlite::Connection::open_with_flags(
                    setup.data_dir().join("fleet.sqlite"),
                    rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
                )
                .unwrap();
                wait_for(|| {
                    db.query_row(
                        "SELECT count(*) FROM slack_reviews WHERE reaction != 'pending'",
                        [],
                        |r| r.get::<_, i64>(0),
                    )
                    .unwrap()
                        == 1
                })
                .await;
                let result: String = db
                    .query_row("SELECT result FROM slack_reviews", [], |r| r.get(0))
                    .unwrap();
                assert!(result.contains("pr-review-watch retired"), "{result}");
            }
            "shortcut" => {
                let ws = ws.as_mut().expect("ws");
                let envelope = json!({"type":"interactive","envelope_id":"FIRST","payload":{
                    "type":"message_action","callback_id":"fleet_review","user":{"id":"U0OWNER"},
                    "team":{"id":"T123","domain":"team"},"channel":{"id":"C123ACCESS"},
                    "message_ts":"1794245000.000001","action_ts":"1794245100.000100","trigger_id":"1.2.shortcut","message":{"text":"https://github.com/o/r/pull/7"},
                    "response_url":"https://hooks.slack.com/app-actions/T123/123/PrivateReturn123"
                }});
                send(ws, envelope).await;
                let _ = tokio::time::timeout(Duration::from_secs(3), ws.next())
                    .await
                    .unwrap();
                wait_for(|| slack_calls().iter().any(|c| c.contains("next tick"))).await;
                let calls = slack_calls();
                assert!(
                    calls.iter().any(|c| c
                        .contains(r#"text\":\"Demande reçue. Le suivi est dans ton DM Fleet.\"}"#)),
                    "{calls:?}"
                );
                assert!(
                    calls.iter().all(|c| !c.contains("verdict confirmé")),
                    "{calls:?}"
                );
                assert_eq!(
                    (posts(), count("slack_reviews"), count("threads")),
                    (1, 0, 0)
                );
                let again = review(&daemon).await;
                assert_eq!(again["ok"], json!(false), "{again}");
                assert!(
                    again["error"]
                        .as_str()
                        .is_some_and(|t| t.contains("already requested")),
                    "{again}"
                );
                assert_eq!(posts(), 1);
            }
            "two-at-once" => {
                let (first, second) = tokio::join!(review(&daemon), review(&daemon));
                assert_eq!(first["ok"], json!(true), "{first}");
                assert_eq!(second["ok"], json!(true), "{second}");
                assert_eq!((posts(), count("slack_reviews")), (1, 0));
            }
            "restart" => {
                let first = review(&daemon).await;
                assert_eq!(first["ok"], json!(true), "{first}");
                assert!(
                    first["result"]["label"]
                        .as_str()
                        .is_some_and(|l| l.contains("review watcher")),
                    "{first}"
                );
                stop(&daemon, ws).await;
                let mut options = setup.options();
                options.log = Some(Rc::new(|_| {}));
                daemon = start_daemon(options).await.unwrap();
                ws = Some(connect().await);
                let again = review(&daemon).await;
                assert_eq!(again["ok"], json!(false), "{again}");
                assert!(
                    again["error"]
                        .as_str()
                        .is_some_and(|t| t.contains("already requested")),
                    "{again}"
                );
                assert_eq!((posts(), count("slack_reviews")), (1, 0));
            }
            "foreign-acmeco-no-slack" => {
                let answer = review(&daemon).await;
                assert_eq!(answer["ok"], json!(true), "{answer}");
                assert!(
                    answer["result"]["label"]
                        .as_str()
                        .is_some_and(|l| l.contains("review watcher")),
                    "{answer}"
                );
                assert_eq!((posts(), count("slack_reviews")), (1, 0));
            }
            "worker-no-slack" => {
                let answer = review(&daemon).await;
                assert_eq!(answer["ok"], json!(false), "{answer}");
                assert!(
                    answer["error"]
                        .as_str()
                        .is_some_and(|t| t.contains("[slack]")),
                    "{answer}"
                );
                assert_eq!(
                    (posts(), count("slack_reviews"), count("threads")),
                    (0, 0, 0)
                );
            }
            "own-refused" => {
                let answer = review(&daemon).await;
                assert_eq!(answer["ok"], json!(false), "{answer}");
                assert!(
                    answer["error"]
                        .as_str()
                        .is_some_and(|t| t.contains("pr-review-watch was retired")),
                    "{answer}"
                );
                assert_eq!(posts(), 0);
            }
            other => panic!("{other}"),
        }
        stop(&daemon, ws).await;
    });
}

// it: shows slack off without the table and connected with it in fleet status
#[test]
fn fleet_status_shows_the_slack_state() {
    run(async {
        for slack in [false, true] {
            let (listener, url) = bind().await;
            let fake = fake();
            prepare(&fake, &url);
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
            let daemon = start_daemon(options).await.expect("start");
            let status = call(&daemon.socket_path, json!({"method": "status"})).await;
            if slack {
                let mut ws = accept(&listener).await;
                send(&mut ws, hello()).await;
                for _ in 0..200 {
                    let now = call(&daemon.socket_path, json!({"method": "status"})).await;
                    if now["result"]["slack"] == json!("connected") {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                let now = call(&daemon.socket_path, json!({"method": "status"})).await;
                assert_eq!(now["result"]["slack"], json!("connected"));
            } else {
                assert_eq!(status["result"]["slack"], json!("off"));
            }
            daemon.stop().await.expect("stop");
        }
    });
}
