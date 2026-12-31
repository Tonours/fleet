use super::common::database::open_storage;
use crate::common::support::run;
use crate::support::{Fake, fake, write_curl};
use fleet::config::schema::SlackConfig;
use fleet::daemon::slack::say::{SayTarget, parse_target};
use fleet::daemon::slack::{Slack, SlackOptions, create_slack};
use fleet::storage::db::Storage;
use serde_json::{Value, json};
use std::cell::Cell;
use std::fs;
use std::rc::Rc;
use std::time::Duration;
use tempfile::TempDir;

const BOT_TOKEN: &str = "xoxb-abcdefghij0123456789";
const T0: i64 = 1_792_000_000_000;

const SAY_CURL: &str = r#"
my $n = numbered();
my $queued = queued();
if (defined $queued) {
    exit 1 if $queued eq 'EXIT1';
    print $queued;
} elsif ($method eq 'chat.postMessage') {
    my $p = count('post');
    print qq({"ok":true,"channel":"C0123ABCD","ts":"179200000$p.000100"}\n200 );
} elsif ($method eq 'chat.getPermalink') {
    my ($ch) = ($call =~ /channel=([^&"\s]+)/);
    my ($ts) = ($call =~ /message_ts=([^&"\s]+)/);
    $ts =~ s/\.//g if defined $ts;
    $ch //= 'C0123ABCD';
    $ts //= '1792000001000100';
    print qq({"ok":true,"permalink":"https://acme.slack.com/archives/$ch/p$ts"}\n200 );
} elsif ($method eq 'auth.test') {
    print qq({"ok":true,"user_id":"U0BOT","bot_id":"B0BOT","url":"https://acme.slack.com/"}\n200 );
} else {
    print qq({"ok":true,"messages":[],"has_more":false}\n200 );
}
"#;

fn make_slack(
    fake: &Fake,
    storage: Rc<Storage>,
    now: Rc<Cell<i64>>,
    mono: Rc<Cell<i64>>,
    on_sleep: Option<Rc<dyn Fn()>>,
) -> Rc<Slack> {
    let mut config = SlackConfig {
        owner: "U0OWNER".to_string(),
        bot_keychain: "fleet-slack-bot".to_string(),
        app_keychain: "fleet-slack-app".to_string(),
        ..SlackConfig::default()
    };
    config.user_keychain = "fleet-slack-user".to_string();
    let sleep_cb = on_sleep.clone();
    let actions = crate::support::slack_actions(
        &storage,
        crate::support::idle_topo(),
        Rc::new(String::new),
        crate::support::idle_chief(),
        None,
    );
    create_slack(SlackOptions {
        storage,
        api: fake.api.clone(),
        config,
        auto_verdict: false,
        source_policy: None,
        timezone: "UTC".to_string(),
        log: Rc::new(|_| {}),
        on_fatal: Rc::new(|_| {}),
        now: Some(Rc::new(move || now.get())),
        mono: Some(Rc::new(move || mono.get())),
        sweep_ms: Some(60_000),
        sleep: Some(Rc::new(move |_: Duration| {
            if let Some(cb) = &sleep_cb {
                cb();
            }
            Box::pin(async {})
        })),
        actions,
    })
}

fn recorded_calls(fake: &Fake) -> Vec<(String, String)> {
    let n: usize = fs::read_to_string(fake.path("n"))
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    (1..=n)
        .filter_map(|i| fs::read_to_string(fake.path(&format!("call.{i}"))).ok())
        .map(|raw| {
            let method = raw
                .lines()
                .find_map(|line| {
                    line.strip_prefix("url = \"")
                        .and_then(|rest| rest.strip_suffix('"'))
                        .and_then(|url| url.rsplit_once("/api/"))
                        .map(|(_, m)| m.to_string())
                })
                .unwrap_or_default();
            (method, raw)
        })
        .collect()
}

fn posted_bodies(fake: &Fake) -> Vec<Value> {
    recorded_calls(fake)
        .into_iter()
        .filter(|(m, _)| m == "chat.postMessage")
        .filter_map(|(_, raw)| {
            let body = crate::support::config_value(&raw, "data-binary")
                .into_iter()
                .next()?;
            serde_json::from_str(&body).ok()
        })
        .collect()
}

fn queue_reply(fake: &Fake, method: &str, replies: &[(&str, Option<&str>)]) {
    let mut text = replies
        .iter()
        .map(|(body, status)| match status {
            Some(status) => format!("{body}\t{status}"),
            None => (*body).to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n");
    text.push('\n');
    fs::write(fake.path(&format!("reply.{method}")), text).expect("queue reply");
}

#[test]
fn say_posts_verbatim_to_channel_and_thread_with_bot_token_and_neutralizes_mentions() {
    run(async {
        let dir = TempDir::new().unwrap();
        let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).unwrap());
        let fake = fake();
        write_curl(&fake.path("curl"), SAY_CURL);
        fake.key(&format!("{BOT_TOKEN}\n"));
        let slack = make_slack(
            &fake,
            storage,
            Rc::new(Cell::new(T0)),
            Rc::new(Cell::new(0)),
            None,
        );
        let allow = || Ok(());

        let channel_target = parse_target("C0123ABCD").unwrap();
        let body = "Recap @channel @here <!subteam^S123|@devs>\n  kept indent  \n";
        let res = slack
            .post_verbatim(&channel_target, body, None, &allow)
            .await
            .expect("channel post");
        assert_eq!(res.channel, "C0123ABCD");
        assert_eq!(res.thread_ts, None);
        assert!(
            res.permalink
                .starts_with("https://acme.slack.com/archives/C0123ABCD/p")
        );

        let thread_target = parse_target(
            "https://acme.slack.com/archives/C0123ABCD/p1796749589800259?thread_ts=1796749000.000100&cid=C0123ABCD",
        )
        .unwrap();
        let reply = slack
            .post_verbatim(&thread_target, "Thread update", None, &allow)
            .await
            .expect("thread reply");
        assert_eq!(reply.thread_ts.as_deref(), Some("1796749000.000100"));

        let bodies = posted_bodies(&fake);
        assert_eq!(bodies.len(), 2);
        assert_eq!(bodies[0]["channel"], "C0123ABCD");
        assert!(bodies[0].get("thread_ts").is_none());
        assert_eq!(bodies[0]["mrkdwn"], json!(false));
        assert_eq!(bodies[0]["link_names"], json!(false));
        assert_eq!(
            bodies[0]["text"],
            "Recap @\u{200B}channel @\u{200B}here @\u{200B}devs\n  kept indent  \n"
        );
        assert_eq!(bodies[1]["thread_ts"], "1796749000.000100");
        assert_eq!(bodies[1]["text"], "Thread update");

        let secret_err = slack
            .post_verbatim(&channel_target, "Password: hunter2 ok", None, &allow)
            .await
            .expect_err("secret refused");
        assert!(secret_err.contains("secret or token"), "{secret_err}");
        assert_eq!(posted_bodies(&fake).len(), 2);
    });
}

#[test]
fn say_fails_without_bot_token_and_never_falls_back_to_user_token() {
    run(async {
        let dir = TempDir::new().unwrap();
        let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).unwrap());
        let fake = fake();
        write_curl(&fake.path("curl"), SAY_CURL);
        // No bot key written: `security` exits 44. `user_keychain` is set on config.
        let slack = make_slack(
            &fake,
            storage,
            Rc::new(Cell::new(T0)),
            Rc::new(Cell::new(0)),
            None,
        );
        let target = SayTarget {
            channel: "C0123ABCD".into(),
            thread_ts: None,
        };
        let err = slack
            .post_verbatim(&target, "hello", None, &|| Ok(()))
            .await
            .expect_err("missing bot token fails");
        assert!(err.contains("no_token"), "{err}");
        assert!(posted_bodies(&fake).is_empty());
        let security_args = fake.read("security.args");
        assert!(security_args.contains("fleet-slack-bot"), "{security_args}");
        assert!(
            !security_args.contains("fleet-slack-user"),
            "must never query user token: {security_args}"
        );
    });
}

#[test]
fn say_deduplicates_lost_cli_reply_permalink_failure_restart_and_explicit_keys() {
    run(async {
        let dir = TempDir::new().unwrap();
        let db_path = dir.path().join("fleet.sqlite");
        let storage = Rc::new(open_storage(&db_path).unwrap());
        let fake = fake();
        write_curl(&fake.path("curl"), SAY_CURL);
        fake.key(&format!("{BOT_TOKEN}\n"));
        let now = Rc::new(Cell::new(T0));
        let mono = Rc::new(Cell::new(0));
        let slack = make_slack(
            &fake,
            Rc::clone(&storage),
            Rc::clone(&now),
            Rc::clone(&mono),
            None,
        );
        let target = parse_target("C0123ABCD:1796749000.000100").unwrap();
        let allow = || Ok(());

        // 1. Both getPermalink and auth.test fail after chat.postMessage succeeds -> ts persisted.
        queue_reply(
            &fake,
            "chat.getPermalink",
            &[(r#"{"ok":false,"error":"internal_error"}"#, Some("200 "))],
        );
        queue_reply(
            &fake,
            "auth.test",
            &[(r#"{"ok":false,"error":"internal_error"}"#, Some("200 "))],
        );
        let first_err = slack
            .post_verbatim(&target, "same recap", None, &allow)
            .await
            .expect_err("permalink failure surfaces");
        assert!(
            first_err.contains("permalink could not be resolved"),
            "{first_err}"
        );
        assert_eq!(posted_bodies(&fake).len(), 1);

        // Retry resolves permalink with zero extra chat.postMessage calls.
        let recovered = slack
            .post_verbatim(&target, "same recap", None, &allow)
            .await
            .expect("recovered permalink");
        assert_eq!(posted_bodies(&fake).len(), 1);
        assert!(
            recovered
                .permalink
                .starts_with("https://acme.slack.com/archives/")
        );

        // Simulated daemon restart on same DB still returns the original permalink.
        let storage2 = Rc::new(open_storage(&db_path).unwrap());
        let slack2 = make_slack(&fake, storage2, Rc::clone(&now), Rc::clone(&mono), None);
        let after_restart = slack2
            .post_verbatim(&target, "same recap", None, &allow)
            .await
            .expect("dedup after restart");
        assert_eq!(after_restart, recovered);
        assert_eq!(posted_bodies(&fake).len(), 1);

        // Explicit keys allow intentional identical sends and reject mismatched reuse.
        let k1 = slack2
            .post_verbatim(&target, "ping", Some("k1"), &allow)
            .await
            .expect("k1");
        let k1_again = slack2
            .post_verbatim(&target, "ping", Some("k1"), &allow)
            .await
            .expect("k1 replay");
        assert_eq!(k1, k1_again);
        assert_eq!(posted_bodies(&fake).len(), 2);

        let mismatch = slack2
            .post_verbatim(&target, "different", Some("k1"), &allow)
            .await
            .expect_err("mismatched key refused");
        assert!(
            mismatch.contains("already used for a different message"),
            "{mismatch}"
        );

        let k2 = slack2
            .post_verbatim(&target, "ping", Some("k2"), &allow)
            .await
            .expect("k2");
        assert_ne!(k1.ts, k2.ts);
        assert_eq!(posted_bodies(&fake).len(), 3);
    });
}

#[test]
fn say_reconciles_ambiguous_lost_response_without_duplicating() {
    run(async {
        let dir = TempDir::new().unwrap();
        let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).unwrap());
        let fake = fake();
        write_curl(&fake.path("curl"), SAY_CURL);
        fake.key(&format!("{BOT_TOKEN}\n"));
        let now = Rc::new(Cell::new(T0));
        let mono = Rc::new(Cell::new(10_000));
        let slack = make_slack(
            &fake,
            Rc::clone(&storage),
            Rc::clone(&now),
            Rc::clone(&mono),
            None,
        );
        let target = parse_target("C0123ABCD:1796749000.000100").unwrap();
        let allow = || Ok(());

        // Case A: chat.postMessage fails ambiguously (lost HTTP response) after Slack accepted it.
        queue_reply(&fake, "chat.postMessage", &[("EXIT1", None)]);
        let lost = slack
            .post_verbatim(&target, "lost reply text", None, &allow)
            .await
            .expect_err("transient failure");
        assert!(lost.contains("request failed"), "{lost}");
        assert_eq!(posted_bodies(&fake).len(), 1);
        let attempt = posted_bodies(&fake)[0]["metadata"]["event_payload"]["attempt"]
            .as_str()
            .unwrap()
            .to_string();

        // Retry finds the message in conversations.replies and adopts it without reposting.
        let found_reply = json!({
            "ok": true,
            "messages": [{
                "ts": "1792000099.000100",
                "thread_ts": "1796749000.000100",
                "bot_id": "B0BOT",
                "metadata": {
                    "event_type": "fleet_say",
                    "event_payload": { "attempt": attempt }
                }
            }],
            "has_more": false
        });
        queue_reply(
            &fake,
            "conversations.replies",
            &[(&found_reply.to_string(), Some("200 "))],
        );
        let adopted = slack
            .post_verbatim(&target, "lost reply text", None, &allow)
            .await
            .expect("adopted without duplicate");
        assert_eq!(adopted.ts, "1792000099.000100");
        assert_eq!(posted_bodies(&fake).len(), 1);

        // Case B: ambiguous failure when Slack actually dropped it -> immediate empty history holds
        // until CHECK_WAIT_MS (120 s), then confirmed absence allows clean resend.
        let ch_target = parse_target("C0123ABCD").unwrap();
        queue_reply(&fake, "chat.postMessage", &[("EXIT1", None)]);
        assert!(
            slack
                .post_verbatim(&ch_target, "dropped text", None, &allow)
                .await
                .is_err()
        );
        assert_eq!(posted_bodies(&fake).len(), 2);

        let too_soon = slack
            .post_verbatim(&ch_target, "dropped text", None, &allow)
            .await
            .expect_err("must wait before assuming absent");
        assert!(too_soon.contains("still uncertain"), "{too_soon}");
        assert_eq!(posted_bodies(&fake).len(), 2);

        // Missing history scope also refuses rather than duplicating.
        mono.set(10_000 + 130_000);
        queue_reply(
            &fake,
            "conversations.history",
            &[(r#"{"ok":false,"error":"missing_scope"}"#, Some("200 "))],
        );
        let no_scope = slack
            .post_verbatim(&ch_target, "dropped text", None, &allow)
            .await
            .expect_err("missing scope refuses");
        assert!(no_scope.contains("could not be checked"), "{no_scope}");
        assert_eq!(posted_bodies(&fake).len(), 2);

        // Once history confirms absence after CHECK_WAIT_MS, resend succeeds cleanly.
        let sent = slack
            .post_verbatim(&ch_target, "dropped text", None, &allow)
            .await
            .expect("resend after confirmed absence");
        assert!(
            sent.permalink
                .starts_with("https://acme.slack.com/archives/")
        );
        assert_eq!(posted_bodies(&fake).len(), 3);

        // Case C: definite Slack refusal clears sending row so immediate retry works.
        queue_reply(
            &fake,
            "chat.postMessage",
            &[(r#"{"ok":false,"error":"not_in_channel"}"#, Some("200 "))],
        );
        let refused = slack
            .post_verbatim(&ch_target, "definite fail", None, &allow)
            .await
            .expect_err("definite failure");
        assert!(refused.contains("not_in_channel"), "{refused}");
        let ok = slack
            .post_verbatim(&ch_target, "definite fail", None, &allow)
            .await
            .expect("retry after definite failure");
        assert!(ok.permalink.starts_with("https://acme.slack.com/archives/"));

        // Case D: unclassified Slack error (`unknown_error`) preserves sending row for reconciliation.
        queue_reply(
            &fake,
            "chat.postMessage",
            &[(r#"{"ok":false,"error":"unknown_error"}"#, Some("200 "))],
        );
        let before_unknown = posted_bodies(&fake).len();
        let unknown_err = slack
            .post_verbatim(&ch_target, "unknown err text", Some("unk-1"), &allow)
            .await
            .expect_err("unknown error fails");
        assert!(unknown_err.contains("unknown_error"), "{unknown_err}");
        let retry_unknown = slack
            .post_verbatim(&ch_target, "unknown err text", Some("unk-1"), &allow)
            .await
            .expect_err("unclassified failure stays sending until reconciled");
        assert!(retry_unknown.contains("uncertain"), "{retry_unknown}");
        assert_eq!(posted_bodies(&fake).len(), before_unknown + 1);
    });
}

#[test]
fn say_refuses_when_fleet_is_paused_upfront_or_mid_wait() {
    run(async {
        let dir = TempDir::new().unwrap();
        let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).unwrap());
        let fake = fake();
        write_curl(&fake.path("curl"), SAY_CURL);
        fake.key(&format!("{BOT_TOKEN}\n"));
        let target = parse_target("C0123ABCD").unwrap();
        let allow = || Ok(());

        // 1. Upfront paused.
        storage.set_paused(true).unwrap();
        let slack = make_slack(
            &fake,
            Rc::clone(&storage),
            Rc::new(Cell::new(T0)),
            Rc::new(Cell::new(0)),
            None,
        );
        let err = slack
            .post_verbatim(&target, "paused upfront", None, &allow)
            .await
            .expect_err("paused refused");
        assert!(err.contains("fleet is paused"), "{err}");
        assert!(posted_bodies(&fake).is_empty());

        // 2. Paused mid-wait (during pacing wait before second post leaves).
        storage.set_paused(false).unwrap();
        let storage_for_sleep = Rc::clone(&storage);
        let arm_pause = Rc::new(Cell::new(false));
        let arm_for_sleep = Rc::clone(&arm_pause);
        let slack_wait = make_slack(
            &fake,
            Rc::clone(&storage),
            Rc::new(Cell::new(T0)),
            Rc::new(Cell::new(0)),
            Some(Rc::new(move || {
                if arm_for_sleep.get() {
                    storage_for_sleep.set_paused(true).unwrap();
                }
            })),
        );
        slack_wait
            .post_verbatim(&target, "first post", None, &allow)
            .await
            .expect("first post warms pacing");
        assert_eq!(posted_bodies(&fake).len(), 1);

        arm_pause.set(true);
        let mid_err = slack_wait
            .post_verbatim(&target, "paused during pace", None, &allow)
            .await
            .expect_err("paused mid-wait refused");
        assert!(mid_err.contains("fleet is paused"), "{mid_err}");
        assert_eq!(posted_bodies(&fake).len(), 1);

        // 3. Paused during an HTTP 429 retry wait: retry never leaves.
        storage.set_paused(false).unwrap();
        arm_pause.set(false);
        let slack_429 = make_slack(
            &fake,
            Rc::clone(&storage),
            Rc::new(Cell::new(T0)),
            Rc::new(Cell::new(0)),
            Some(Rc::new(move || {
                storage.set_paused(true).unwrap();
            })),
        );
        queue_reply(
            &fake,
            "chat.postMessage",
            &[(r#"{"ok":false,"error":"ratelimited"}"#, Some("429 1"))],
        );
        let before = posted_bodies(&fake).len();
        let rl_err = slack_429
            .post_verbatim(&target, "paused during 429", None, &allow)
            .await
            .expect_err("paused during 429 refused");
        assert!(rl_err.contains("fleet is paused"), "{rl_err}");
        assert_eq!(posted_bodies(&fake).len(), before + 1);
    });
}

#[test]
fn say_reconciliation_bounds_history_by_time_waits_on_thread_not_found_and_blocks_concurrent() {
    run(async {
        let dir = TempDir::new().unwrap();
        let storage = Rc::new(open_storage(dir.path().join("fleet.sqlite")).unwrap());
        let fake = fake();
        write_curl(&fake.path("curl"), SAY_CURL);
        fake.key(&format!("{BOT_TOKEN}\n"));
        let now = Rc::new(Cell::new(T0));
        let mono = Rc::new(Cell::new(0_i64));
        let slack = make_slack(
            &fake,
            Rc::clone(&storage),
            Rc::clone(&now),
            Rc::clone(&mono),
            None,
        );
        let allow = || Ok(());

        // 1. Even with empty `slack_posts`, `conversations.history` receives `oldest`
        // derived from `started_at` minus the clock-skew margin (never NULL).
        let ch_target = parse_target("C0123ABCD").unwrap();
        queue_reply(&fake, "chat.postMessage", &[("EXIT1", None)]);
        let _ = slack
            .post_verbatim(&ch_target, "bounded history", None, &allow)
            .await
            .expect_err("ambiguous");
        mono.set(130_000);
        slack
            .post_verbatim(&ch_target, "bounded history", None, &allow)
            .await
            .expect("clears and posts");
        let history_calls: Vec<String> = recorded_calls(&fake)
            .into_iter()
            .filter(|(m, _)| m == "conversations.history")
            .map(|(_, raw)| raw)
            .collect();
        assert!(!history_calls.is_empty());
        assert!(
            history_calls[0].contains("oldest=1791996400.000000"),
            "expected time-derived floor_ts oldest in history call: {}",
            history_calls[0]
        );

        // 2. `thread_not_found` waits CHECK_WAIT_MS before clearing `sending`.
        let thread_target = parse_target("C0123ABCD:1792000000.000001").unwrap();
        queue_reply(&fake, "chat.postMessage", &[("EXIT1", None)]);
        let _ = slack
            .post_verbatim(&thread_target, "thread missing wait", None, &allow)
            .await
            .expect_err("ambiguous thread post");
        queue_reply(
            &fake,
            "conversations.replies",
            &[(r#"{"ok":false,"error":"thread_not_found"}"#, Some("200 "))],
        );
        let early = slack
            .post_verbatim(&thread_target, "thread missing wait", None, &allow)
            .await
            .expect_err("must wait CHECK_WAIT_MS before treating thread_not_found as absent");
        assert!(early.contains("uncertain"), "{early}");
        mono.set(260_000);
        queue_reply(
            &fake,
            "conversations.replies",
            &[(r#"{"ok":false,"error":"thread_not_found"}"#, Some("200 "))],
        );
        slack
            .post_verbatim(&thread_target, "thread missing wait", None, &allow)
            .await
            .expect("after CHECK_WAIT_MS thread_not_found clears and posts");

        // 3. Expired auto-key adopted row sends a new intentional message instead of swallowing it.
        queue_reply(&fake, "chat.postMessage", &[("EXIT1", None)]);
        let _ = slack
            .post_verbatim(&ch_target, "old auto repeat", None, &allow)
            .await
            .expect_err("ambiguous");
        let attempt = posted_bodies(&fake).last().unwrap()["metadata"]["event_payload"]["attempt"]
            .as_str()
            .unwrap()
            .to_string();
        let before_expire = posted_bodies(&fake).len();
        // Advance wall clock past SAY_DEDUP_MS (10 min).
        now.set(T0 + 15 * 60_000);
        let history_reply = format!(
            r#"{{"ok":true,"messages":[{{"ts":"1792000099.000100","bot_id":"B0BOT","metadata":{{"event_type":"fleet_say","event_payload":{{"attempt":"{attempt}"}}}}}}],"has_more":false}}"#
        );
        queue_reply(
            &fake,
            "conversations.history",
            &[(&history_reply, Some("200 "))],
        );
        let fresh = slack
            .post_verbatim(&ch_target, "old auto repeat", None, &allow)
            .await
            .expect("expired auto-key adopted send posts a new message");
        assert_ne!(fresh.ts, "1792000099.000100");
        assert_eq!(posted_bodies(&fake).len(), before_expire + 1);

        // 4. Root mismatch on thread reconciliation stays Pending even past CHECK_WAIT_MS.
        let child_target = parse_target("C0123ABCD:1792000005.000001").unwrap();
        queue_reply(&fake, "chat.postMessage", &[("EXIT1", None)]);
        let _ = slack
            .post_verbatim(&child_target, "child ts post", Some("child-key"), &allow)
            .await
            .expect_err("ambiguous child post");
        let before_mismatch = posted_bodies(&fake).len();
        mono.set(400_000);
        queue_reply(
            &fake,
            "conversations.replies",
            &[(
                r#"{"ok":true,"messages":[{"ts":"1792000005.000001","thread_ts":"1792000000.000001"}],"has_more":false}"#,
                Some("200 "),
            )],
        );
        let mismatch_err = slack
            .post_verbatim(&child_target, "child ts post", Some("child-key"), &allow)
            .await
            .expect_err("root mismatch must stay Pending");
        assert!(
            mismatch_err.contains("not the thread root"),
            "{mismatch_err}"
        );
        assert_eq!(posted_bodies(&fake).len(), before_mismatch);

        // 5. Concurrent identical sends: second call is refused while first is in flight.
        let before_conc = posted_bodies(&fake).len();
        let (a, b) = tokio::join!(
            slack.post_verbatim(&ch_target, "concurrent post", Some("conc-1"), &allow),
            slack.post_verbatim(&ch_target, "concurrent post", Some("conc-1"), &allow),
        );
        assert!(a.is_ok() ^ b.is_ok(), "a={a:?} b={b:?}");
        let err = a.err().or_else(|| b.err()).unwrap();
        assert!(err.contains("already being sent"), "{err}");
        assert_eq!(posted_bodies(&fake).len(), before_conc + 1);
    });
}
