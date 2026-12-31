//! A review that ends without a verdict starts again by itself.
use super::*;
use fleet::storage::db::{ThreadFields, ThreadState};

const CLOSED: &str = "La PR est fermée ou mergée";

/// PR 7 is open on the reviewed commit and GitHub holds no verdict.
async fn requested(rig: &Rig) {
    push(FIRST_HEAD);
    ask_in_thread(rig, "5.1", "review https://github.com/o/r/pull/7").await;
}

/// The run of `id` got a session, then died.
fn fail(rig: &Rig, id: &str) {
    let lost = ThreadFields {
        error: Some("its session was lost".to_string()),
        session_id: Some(opened(rig, id)),
    };
    rig.storage
        .set_thread_state(id, ThreadState::Failed, &lost)
        .unwrap();
}

/// The owner asks for PR 7 again with the message of the first request.
fn again() -> fleet::storage::db::SlackReview {
    fleet::storage::db::SlackReview {
        thread: String::new(),
        channel: "C9".into(),
        root_ts: "5.0".into(),
        request_ts: "5.1".into(),
        repo: "o/r".into(),
        number: 7,
        head: FIRST_HEAD.into(),
        reviewer: "me".into(),
        own: false,
        baseline_review: 5,
        executor: fleet::storage::db::SlackReviewExecutor::Thread,
        receipt: None,
        created_at: iso_string(T0),
        verify_started_at: None,
        result: None,
        reaction: "pending".into(),
        reacted_at: None,
    }
}

async fn sweep_at(rig: &Rig, minute: i64) {
    at_minute(minute);
    sweep_review(rig).await;
}

fn silent(rig: &Rig) {
    assert!(review_results(rig).is_empty());
    assert!(review_diagnostics(rig).is_empty());
    assert_eq!(shown_on(rig, "5.1"), ["eyes"]);
    assert_eq!(shown_on(rig, "5.0"), ["eyes"]);
}

// it: five attempts in all, 1, 5, 30 and 120 minutes apart, and nothing shown before the last one
#[test]
fn a_failed_review_starts_again_until_it_ends() {
    run(async {
        for passes in [true, false] {
            let rig = rig();
            requested(&rig).await;
            let mut minute = 0;
            for (n, delay) in [1, 5, 30, 120].into_iter().enumerate() {
                let id = &rig.storage.pending_slack_reviews().unwrap()[0].thread;
                match n {
                    0 => finish_thread_report(&rig, id, &review_report("inconclusive"), true),
                    1 => finish_thread_report(&rig, id, "no report line", true),
                    _ => fail(&rig, id),
                }
                sweep_at(&rig, minute).await;
                sweep_at(&rig, minute + delay - 1).await;
                assert_eq!(starts().len(), n + 1, "before {delay} min");
                minute += delay;
                sweep_at(&rig, minute).await;
                assert_eq!(starts().len(), n + 2, "after {delay} min");
                silent(&rig);
            }
            let pending = rig.storage.pending_slack_reviews().unwrap();
            assert_eq!(pending.len(), 1);
            assert_eq!(pending[0].thread, "th-2-5");
            if passes {
                approvals_answer(true);
                finish_thread_report(&rig, "th-2-5", &review_report("approved"), true);
            } else {
                fail(&rig, "th-2-5");
            }
            sweep_at(&rig, minute).await;
            sweep_at(&rig, minute + 600).await;
            assert_eq!(starts().len(), 5);
            assert_eq!(review_results(&rig).len(), usize::from(passes));
            assert_eq!(review_diagnostics(&rig).len(), usize::from(!passes));
            let shown = if passes { "white_check_mark" } else { "x" };
            assert_eq!(shown_on(&rig, "5.1"), [shown]);
            rig.slack.stop().await;
        }
    });
}

// it: the new attempt answers every message that asked for the review
#[test]
fn another_attempt_answers_every_message_that_asked() {
    run(async {
        let rig = rig();
        JOIN_REVIEWS.with(|join| join.set(true));
        requested(&rig).await;
        rig.send(mention(
            "U0OWNER",
            "9.1",
            "C9",
            "<@U0BOT> review https://github.com/o/r/pull/7",
            json!({"thread_ts":"9.0"}),
        ))
        .await;
        fail(&rig, "th-2");
        sweep_at(&rig, 0).await;
        sweep_at(&rig, 1).await;
        assert_eq!(starts().len(), 2);
        finish_thread_report(&rig, "th-2-2", &review_report("changes-requested"), true);
        sweep_at(&rig, 2).await;
        assert_eq!(review_results(&rig).len(), 1);
        for ts in ["5.0", "5.1", "9.0", "9.1"] {
            assert_eq!(shown_on(&rig, ts), ["table_tennis_paddle_and_ball"], "{ts}");
        }
        rig.slack.stop().await;
    });
}

// it: a verdict the lost run left on GitHub settles the request without another run; a verdict of
// another pull request does not
#[test]
fn a_verdict_the_lost_run_left_needs_no_other_run() {
    run(async {
        for number in [7, 8] {
            let rig = rig();
            requested(&rig).await;
            fail(&rig, "th-2");
            sweep_at(&rig, 0).await;
            POSTED_REVIEW.with(|answer| {
                *answer.borrow_mut() = Ok(held(number, PostedVerdict::ChangesRequested));
            });
            sweep_at(&rig, 1).await;
            if number == 7 {
                assert_eq!(starts().len(), 1);
                assert_eq!(review_results(&rig).len(), 1);
                assert_eq!(shown_on(&rig, "5.1"), ["table_tennis_paddle_and_ball"]);
            } else {
                assert_eq!(starts().len(), 2);
                silent(&rig);
            }
            rig.slack.stop().await;
        }
    });
}

// it: a pull request closed since then ends its review, and says so
#[test]
fn a_closed_pull_request_ends_its_review() {
    run(async {
        let rig = rig();
        requested(&rig).await;
        fail(&rig, "th-2");
        sweep_at(&rig, 0).await;
        PR_ACTIVITY.with(|answer| {
            let mut closed = pr_activity(FIRST_HEAD, None);
            closed.open = false;
            *answer.borrow_mut() = Ok(closed);
        });
        sweep_at(&rig, 1).await;
        sweep_at(&rig, 600).await;
        assert_eq!(starts().len(), 1);
        let told = review_diagnostics(&rig);
        assert_eq!(told.len(), 1);
        assert!(told[0].to_string().contains(CLOSED), "{}", told[0]);
        rig.slack.stop().await;
    });
}

// it: an outage or a refused start costs no attempt; one that lasts three days ends the review
#[test]
fn an_outage_costs_no_attempt() {
    run(async {
        for refused in [false, true] {
            for lasts in [false, true] {
                let rig = rig();
                requested(&rig).await;
                fail(&rig, "th-2");
                sweep_at(&rig, 0).await;
                let down = |down: bool| {
                    if refused {
                        REFUSE_REVIEW.with(|refuse| refuse.set(down.then_some(7)));
                    } else {
                        PR_ACTIVITY.with(|answer| {
                            *answer.borrow_mut() = if down {
                                Err(OUTAGE.to_string())
                            } else {
                                Ok(pr_activity(FIRST_HEAD, None))
                            };
                        });
                    }
                };
                down(true);
                for n in 0..8 {
                    sweep_at(&rig, 1 + n * 5).await;
                }
                assert_eq!(starts().len(), 1);
                silent(&rig);
                let retry = rig.storage.slack_review_retry("th-2").unwrap().unwrap();
                assert_eq!(retry.attempt, 1);
                if lasts {
                    sweep_at(&rig, 72 * 60 + 1).await;
                    let told = review_diagnostics(&rig);
                    assert_eq!(told.len(), 1);
                    let why = if refused {
                        "plus de trois jours"
                    } else {
                        OUTAGE
                    };
                    assert!(told[0].to_string().contains(why), "{}", told[0]);
                }
                down(false);
                sweep_at(&rig, if lasts { 72 * 60 + 10 } else { 60 }).await;
                assert_eq!(starts().len(), if lasts { 1 } else { 2 });
                rig.slack.stop().await;
            }
        }
    });
}

// it: a review the owner stopped stays stopped, running or waiting for its next attempt
#[test]
fn a_review_the_owner_stopped_does_not_start_again() {
    run(async {
        for waiting in [false, true] {
            let rig = rig();
            requested(&rig).await;
            if waiting {
                fail(&rig, "th-2");
                sweep_at(&rig, 0).await;
                silent(&rig);
            }
            finish_review_report(&rig, "", false);
            for minute in [0, 1, 200] {
                sweep_at(&rig, minute).await;
            }
            assert_eq!(starts().len(), 1);
            assert_eq!(review_diagnostics(&rig).len(), 1);
            rig.slack.stop().await;
        }
    });
}

// it: a paused fleet starts nothing, and starts the attempt once resumed
#[test]
fn a_paused_fleet_keeps_the_attempt_for_later() {
    run(async {
        let rig = rig();
        requested(&rig).await;
        fail(&rig, "th-2");
        sweep_at(&rig, 0).await;
        rig.storage.set_paused(true).unwrap();
        sweep_at(&rig, 90).await;
        assert_eq!(starts().len(), 1);
        let retry = rig.storage.slack_review_retry("th-2").unwrap().unwrap();
        assert_eq!(retry.due_at, Some(iso_string(T0 + 90 * 60_000)));
        rig.storage.set_paused(false).unwrap();
        sweep_at(&rig, 91).await;
        assert_eq!(starts().len(), 2);
        silent(&rig);
        rig.slack.stop().await;
    });
}

// it: with auto-verdict, comments a lost run left are no verdict; without it they settle the review
#[test]
fn comments_of_a_lost_run_are_a_verdict_only_without_auto_verdict() {
    run(async {
        for auto_verdict in [true, false] {
            AUTO_VERDICT.with(|auto| auto.set(auto_verdict));
            let rig = rig();
            requested(&rig).await;
            POSTED_REVIEW
                .with(|answer| *answer.borrow_mut() = Ok(held(7, PostedVerdict::Commented)));
            fail(&rig, "th-2");
            sweep_at(&rig, 0).await;
            sweep_at(&rig, 1).await;
            if auto_verdict {
                assert_eq!(starts().len(), 2);
                silent(&rig);
            } else {
                assert_eq!(starts().len(), 1);
                assert_eq!(review_results(&rig).len(), 1);
            }
            rig.slack.stop().await;
        }
    });
}

// it: a commit pushed during the review gets its own attempt
#[test]
fn a_commit_pushed_during_the_review_is_reviewed() {
    run(async {
        let rig = rig();
        requested(&rig).await;
        APPROVALS.with(|answers| answers.borrow_mut().push_back(Ok(Approval::Moved)));
        finish_review_report(&rig, &review_report("approved"), true);
        push(SECOND_HEAD);
        sweep_at(&rig, 0).await;
        silent(&rig);
        sweep_at(&rig, 1).await;
        let pending = rig.storage.pending_slack_reviews().unwrap();
        assert_eq!(
            (&*pending[0].thread, &*pending[0].head),
            ("th-2-2", SECOND_HEAD)
        );
        rig.slack.stop().await;
    });
}

// it: a follow-up run that fails starts again, reads the activity up to its new start and keeps
// following the pull request
#[test]
fn a_failed_followup_run_starts_again() {
    run(async {
        let rig = rig();
        reviewed_with_findings(&rig).await;
        push(SECOND_HEAD);
        sweep_at(&rig, 1).await;
        sweep_at(&rig, 6).await;
        assert_eq!(starts().len(), 2);
        fail(&rig, "th-2-2");
        sweep_at(&rig, 7).await;
        sweep_at(&rig, 8).await;
        assert_eq!(starts().len(), 3);
        assert!(review_diagnostics(&rig).is_empty());
        assert_eq!(followup_runs(&rig), Some(1));
        let read = rig.storage.open_review_followups().unwrap()[0].verified_at;
        assert_eq!(read, T0 + 8 * 60_000);
        confirm_approval();
        finish_thread_report(&rig, "th-2-3", &review_report("approved"), true);
        sweep_at(&rig, 9).await;
        assert_eq!(request_reaction(&rig), "white_check_mark");
        rig.slack.stop().await;
    });
}

// it: an attempt that never opens leaves the author's reply for a later follow-up run
#[test]
fn an_attempt_that_never_opened_keeps_the_author_reply() {
    run(async {
        let rig = rig();
        reviewed_with_findings(&rig).await;
        push(SECOND_HEAD);
        sweep_at(&rig, 1).await;
        sweep_at(&rig, 6).await;
        fail(&rig, "th-2-2");
        sweep_at(&rig, 7).await;
        PR_ACTIVITY.with(|answer| {
            *answer.borrow_mut() = Ok(pr_activity(SECOND_HEAD, Some(T0 + 7 * 60_000)));
        });
        LAUNCH_FAILS.with(|fails| fails.set(true));
        sweep_at(&rig, 8).await;
        assert_eq!(starts().len(), 3);
        for minute in [0, 1, 2] {
            sweep_at(&rig, 73 * 60 + minute).await;
        }
        assert_eq!(review_diagnostics(&rig).len(), 1);
        assert_eq!(starts().len(), 4);
        rig.slack.stop().await;
    });
}

// it: a pause or a GitHub hold longer than three days ends the review; a shorter one does not
#[test]
fn a_pause_longer_than_three_days_ends_the_review() {
    run(async {
        for (minute, told) in [(72 * 60 - 2, 0), (72 * 60, 1)] {
            let rig = rig();
            requested(&rig).await;
            fail(&rig, "th-2");
            sweep_at(&rig, 0).await;
            rig.storage.set_paused(true).unwrap();
            sweep_at(&rig, minute).await;
            assert_eq!(review_diagnostics(&rig).len(), told, "{minute}");
            rig.storage.set_paused(false).unwrap();
            sweep_at(&rig, minute + 1).await;
            assert_eq!(starts().len(), 2 - told, "{minute}");
            rig.slack.stop().await;
        }
    });
}

// it: asking again gives the waiting review three new days
#[test]
fn asking_again_gives_the_review_its_time_back() {
    run(async {
        let rig = rig();
        requested(&rig).await;
        fail(&rig, "th-2");
        sweep_at(&rig, 0).await;
        rig.storage.set_paused(true).unwrap();
        let asked = iso_string(T0 + 71 * 60 * 60_000);
        let waiting = rig.storage.hasten_slack_review_retry(&again(), &asked);
        assert_eq!(waiting.unwrap().as_deref(), Some("th-2"));
        sweep_at(&rig, 73 * 60).await;
        silent(&rig);
        sweep_at(&rig, 144 * 60).await;
        assert_eq!(review_diagnostics(&rig).len(), 1);
        rig.slack.stop().await;
    });
}

// it: a discussion that never opened costs no attempt and waits longer each time; one that opened
// costs one
#[test]
fn a_review_that_never_opened_costs_no_attempt() {
    run(async {
        let rig = rig();
        requested(&rig).await;
        fail(&rig, "th-2");
        sweep_at(&rig, 0).await;
        let mut minute = 1;
        for n in 2..=8 {
            LAUNCH_FAILS.with(|fails| fails.set(true));
            sweep_at(&rig, minute).await;
            assert_eq!(starts().len(), n);
            sweep_at(&rig, minute).await;
            let id = format!("th-2-{n}");
            let retry = rig.storage.slack_review_retry(&id).unwrap().unwrap();
            assert_eq!(retry.attempt, 1, "{id}");
            let wait = (minute * 30_000).clamp(60_000, 120 * 60_000);
            let due = iso_string(T0 + minute * 60_000 + wait);
            assert_eq!(retry.due_at, Some(due), "{id}");
            silent(&rig);
            minute += wait.div_euclid(60_000) + 1;
        }
        sweep_at(&rig, minute).await;
        fail(&rig, "th-2-9");
        sweep_at(&rig, minute).await;
        let retry = rig.storage.slack_review_retry("th-2-9").unwrap().unwrap();
        assert_eq!(retry.attempt, 2);
        rig.slack.stop().await;
    });
}

// it: a review that cannot open for three days ends
#[test]
fn a_review_that_never_opens_ends_after_three_days() {
    run(async {
        let rig = rig();
        requested(&rig).await;
        fail(&rig, "th-2");
        sweep_at(&rig, 0).await;
        LAUNCH_FAILS.with(|fails| fails.set(true));
        sweep_at(&rig, 72 * 60 - 1).await;
        assert!(review_diagnostics(&rig).is_empty());
        sweep_at(&rig, 72 * 60).await;
        sweep_at(&rig, 90 * 60).await;
        assert_eq!(review_diagnostics(&rig).len(), 1);
        assert_eq!(starts().len(), 2);
        rig.slack.stop().await;
    });
}

// it: the shortcut that asked still gets the verdict when an attempt was admitted but did not open
#[test]
fn a_shortcut_gets_the_verdict_after_an_attempt_that_never_opened() {
    run(async {
        let rig = rig();
        rig.send(source_shortcut()).await;
        fail(&rig, "th-2");
        sweep_at(&rig, 0).await;
        LAUNCH_FAILS.with(|fails| fails.set(true));
        sweep_at(&rig, 1).await;
        sweep_at(&rig, 1).await;
        sweep_at(&rig, 2).await;
        assert_eq!(starts().len(), 3);
        let before = rig.sent("SecretReturn123").len();
        POSTED_REVIEW
            .with(|answer| *answer.borrow_mut() = Ok(held(7, PostedVerdict::ChangesRequested)));
        finish_thread_report(&rig, "th-2-3", &review_report("changes-requested"), true);
        sweep_at(&rig, 3).await;
        assert_eq!(rig.sent("SecretReturn123").len(), before + 1);
        rig.slack.stop().await;
    });
}

// it: a review the owner stops while GitHub is read does not start again; one freed for its next
// attempt does
#[test]
fn a_review_stopped_during_the_github_reading_does_not_start_again() {
    run(async {
        for (ended, reason, expected) in [
            (false, None, 1),
            (false, Some("superseded"), 1),
            (false, Some("retried"), 2),
            (true, None, 2),
            (true, Some("abandoned"), 1),
            (true, Some("retried"), 2),
        ] {
            let rig = rig();
            requested(&rig).await;
            if ended {
                rig.storage
                    .set_thread_state("th-2", ThreadState::Working, &ThreadFields::default())
                    .unwrap();
                assert!(
                    rig.storage
                        .mark_thread_done("th-2", &iso_string(T0))
                        .unwrap()
                );
            }
            fail(&rig, "th-2");
            sweep_at(&rig, 0).await;
            let storage = Rc::clone(&rig.storage);
            ACTIVITY_HANDLER.with(|handler| {
                *handler.borrow_mut() = Some(Rc::new(move |_, _| {
                    storage
                        .resolve_thread(
                            "th-2",
                            &fleet::storage::db::Resolved {
                                resolution: fleet::storage::db::ThreadResolution::Owner,
                                head: None,
                                kept: None,
                            },
                        )
                        .unwrap();
                    storage.set_resolve_reason("th-2", reason).unwrap();
                    Box::pin(async { Ok(pr_activity(FIRST_HEAD, None)) })
                }));
            });
            sweep_at(&rig, 1).await;
            sweep_at(&rig, 10).await;
            let pending = rig.storage.pending_slack_reviews().unwrap();
            assert_eq!(pending.len(), expected - 1, "{ended} {reason:?}");
            assert_eq!(
                review_diagnostics(&rig).len(),
                2 - expected,
                "{ended} {reason:?}"
            );
            rig.slack.stop().await;
        }
    });
}

// it: a commit pushed between the reading and the start is read first
#[test]
fn an_attempt_starts_only_on_the_commit_it_read() {
    run(async {
        let rig = rig();
        requested(&rig).await;
        fail(&rig, "th-2");
        sweep_at(&rig, 0).await;
        REVIEW_HEAD.with(|head| *head.borrow_mut() = SECOND_HEAD.to_string());
        sweep_at(&rig, 1).await;
        assert_eq!(starts().len(), 1);
        silent(&rig);
        push(SECOND_HEAD);
        sweep_at(&rig, 6).await;
        assert_eq!(starts().len(), 2);
        assert_eq!(
            rig.storage.pending_slack_reviews().unwrap()[0].head,
            SECOND_HEAD
        );
        rig.slack.stop().await;
    });
}

// it: with auto-verdict, a review that used all its attempts ends without a verdict even when a lost
// run left comments; without it the comments settle it
#[test]
fn comments_of_the_last_lost_run_are_no_verdict_with_auto_verdict() {
    run(async {
        for auto_verdict in [true, false] {
            AUTO_VERDICT.with(|auto| auto.set(auto_verdict));
            let rig = rig();
            requested(&rig).await;
            last_attempt(&rig, "th-2");
            POSTED_REVIEW
                .with(|answer| *answer.borrow_mut() = Ok(held(7, PostedVerdict::Commented)));
            fail(&rig, "th-2");
            sweep_at(&rig, 0).await;
            sweep_at(&rig, 1).await;
            assert_eq!(starts().len(), 1);
            let shown = if auto_verdict {
                "x"
            } else {
                "table_tennis_paddle_and_ball"
            };
            assert_eq!(shown_on(&rig, "5.1"), [shown]);
            assert_eq!(review_diagnostics(&rig).len(), usize::from(auto_verdict));
            rig.slack.stop().await;
        }
    });
}

// it: an approval read on a later commit, then revoked, does not lend that commit the report of the
// earlier one
#[test]
fn a_report_never_speaks_for_a_later_commit() {
    run(async {
        let rig = rig();
        requested(&rig).await;
        let posted = |answer| POSTED_REVIEW.with(|slot| *slot.borrow_mut() = Ok(answer));
        posted(held(7, PostedVerdict::Approved));
        APPROVALS.with(|answers| answers.borrow_mut().push_back(Ok(Approval::Moved)));
        finish_review_report(&rig, &review_report("clean"), true);
        sweep_at(&rig, 0).await;
        silent(&rig);
        push(SECOND_HEAD);
        sweep_at(&rig, 1).await;
        silent(&rig);
        posted(None);
        sweep_at(&rig, 2).await;
        silent(&rig);
        sweep_at(&rig, 60).await;
        assert_eq!(starts().len(), 2);
        confirm_approval();
        finish_thread_report(&rig, "th-2-2", &review_report("approved"), true);
        sweep_at(&rig, 61).await;
        assert_eq!(shown_on(&rig, "5.1"), ["white_check_mark"]);
        rig.slack.stop().await;
    });
}

// it: a review asked again while an old attempt reads GitHub is not ended by that reading, whether
// it is too old by then or the PR was closed
#[test]
fn a_late_reading_does_not_end_a_review_asked_again() {
    run(async {
        for (late, open) in [(72 * 60 + 1, true), (1, false)] {
            let rig = rig();
            requested(&rig).await;
            fail(&rig, "th-2");
            sweep_at(&rig, 0).await;
            let asks = |open: bool| {
                let storage = Rc::clone(&rig.storage);
                ACTIVITY_HANDLER.with(|handler| {
                    *handler.borrow_mut() = Some(Rc::new(move |_, _| {
                        let asked = iso_string(T0 + late * 60_000 + 1);
                        storage.hasten_slack_review_retry(&again(), &asked).unwrap();
                        let read = fleet::daemon::prs::ReviewActivity {
                            open,
                            ..pr_activity(FIRST_HEAD, None)
                        };
                        Box::pin(async { Ok(read) })
                    }));
                });
            };
            asks(open);
            REFUSE_REVIEW.with(|refuse| refuse.set(Some(7)));
            sweep_at(&rig, late).await;
            silent(&rig);
            REFUSE_REVIEW.with(|refuse| refuse.set(None));
            asks(true);
            sweep_at(&rig, late + 1).await;
            assert_eq!(starts().len(), 2, "{open}");
            silent(&rig);
            rig.slack.stop().await;
        }
    });
}

// it: asking again after stopping a waiting review starts it, on the commit pushed meanwhile
#[test]
fn a_stopped_review_asked_again_starts() {
    run(async {
        let rig = rig();
        requested(&rig).await;
        fail(&rig, "th-2");
        sweep_at(&rig, 0).await;
        rig.storage
            .resolve_thread(
                "th-2",
                &fleet::storage::db::Resolved {
                    resolution: fleet::storage::db::ThreadResolution::Owner,
                    head: None,
                    kept: None,
                },
            )
            .unwrap();
        rig.storage
            .set_resolve_reason("th-2", Some("abandoned"))
            .unwrap();
        let waiting = rig
            .storage
            .hasten_slack_review_retry(&again(), &iso_string(T0))
            .unwrap();
        assert_eq!(waiting.as_deref(), Some("th-2"));
        push(SECOND_HEAD);
        sweep_at(&rig, 0).await;
        assert_eq!(starts().len(), 2);
        silent(&rig);
        assert_eq!(
            rig.storage.pending_slack_reviews().unwrap()[0].head,
            SECOND_HEAD
        );
        rig.slack.stop().await;
    });
}

// it: asking again for a review whose failure was decided and not told yet starts it: the new
// request does not get the end of the earlier one
#[test]
fn a_review_that_just_failed_asked_again_starts() {
    run(async {
        let rig = rig();
        requested(&rig).await;
        fail(&rig, "th-2");
        sweep_at(&rig, 0).await;
        let over = json!({"verdict": "inconclusive", "summary": CLOSED, "review_url": null});
        rig.storage
            .end_slack_review_retry("th-2", FIRST_HEAD, Some(&over.to_string()))
            .unwrap();
        let again = rig
            .storage
            .hasten_slack_review_retry(&again(), &iso_string(T0 + 60_000))
            .unwrap();
        assert_eq!(again.as_deref(), Some("th-2"));
        sweep_at(&rig, 1).await;
        assert_eq!(starts().len(), 2);
        silent(&rig);
        let before = rig.calls();
        sweep_at(&rig, 1).await;
        let on_request: Vec<(String, String)> = (before + 1..=rig.calls())
            .map(|n| rig.fake.read(&format!("call.{n}")))
            .filter_map(|call| {
                let url = crate::support::config_value(&call, "url").remove(0);
                let body = crate::support::config_value(&call, "data-binary").pop()?;
                let body: Value = serde_json::from_str(&body).ok()?;
                let name = body["name"].as_str()?.to_string();
                (body["timestamp"] == "5.1")
                    .then(|| (url.rsplit('.').next().unwrap().to_string(), name))
            })
            .collect();
        assert!(on_request.contains(&("remove".into(), "x".into())));
        assert_eq!(on_request.last().unwrap(), &("add".into(), "eyes".into()));
        approvals_answer(true);
        finish_thread_report(&rig, "th-2-2", &review_report("approved"), true);
        sweep_at(&rig, 2).await;
        assert_eq!(review_results(&rig).len(), 1);
        assert_eq!(shown_on(&rig, "5.1"), ["white_check_mark"]);
        rig.slack.stop().await;
    });
}

// it: a failure read while the owner asks again neither delays the new start nor costs it an attempt
#[test]
fn a_late_failure_does_not_delay_a_review_asked_again() {
    run(async {
        let rig = rig();
        requested(&rig).await;
        fail(&rig, "th-2");
        let storage = Rc::clone(&rig.storage);
        let asked = iso_string(T0 + 1);
        let at = asked.clone();
        POSTED_HANDLER.with(|handler| {
            *handler.borrow_mut() = Some(Rc::new(move |_| {
                storage.hasten_slack_review_retry(&again(), &at).unwrap();
                Box::pin(async { Ok(None) })
            }));
        });
        sweep_at(&rig, 0).await;
        POSTED_HANDLER.with(|handler| *handler.borrow_mut() = None);
        let planned = rig.storage.slack_review_retry("th-2").unwrap().unwrap();
        assert_eq!((planned.attempt, planned.due_at), (0, Some(asked)));
        silent(&rig);
        rig.slack.stop().await;
    });
}

// it: comments a lost run left on a PR that is a draft again are not posted twice: the attempt
// waits until the PR is ready
#[test]
fn a_comment_on_a_draft_delays_the_new_start() {
    run(async {
        let rig = rig();
        requested(&rig).await;
        fail(&rig, "th-2");
        let on = |verdict| POSTED_REVIEW.with(|answer| *answer.borrow_mut() = Ok(held(7, verdict)));
        on(PostedVerdict::CommentedOnDraft);
        for minute in [0, 1, 6, 11] {
            sweep_at(&rig, minute).await;
            assert_eq!(starts().len(), 1);
            silent(&rig);
        }
        on(PostedVerdict::Commented);
        sweep_at(&rig, 16).await;
        assert_eq!(starts().len(), 1);
        assert_eq!(review_results(&rig).len(), 1);
        rig.slack.stop().await;
    });
}

// it: the owner who asks again gets a run at once, whatever the lost run posted before: a verdict,
// or comments on a draft that is ready since
#[test]
fn asking_again_does_not_settle_for_what_the_lost_run_posted() {
    run(async {
        for posted in [
            PostedVerdict::CommentedOnDraft,
            PostedVerdict::Commented,
            PostedVerdict::ChangesRequested,
        ] {
            let rig = rig();
            requested(&rig).await;
            fail(&rig, "th-2");
            sweep_at(&rig, 0).await;
            POSTED_HANDLER.with(|handler| {
                *handler.borrow_mut() = Some(Rc::new(move |run| {
                    let new = run.baseline_review < 7;
                    Box::pin(async move { Ok(new.then(|| held(7, posted)).flatten()) })
                }));
            });
            let asked = fleet::storage::db::SlackReview {
                baseline_review: 7,
                ..again()
            };
            let waiting = rig
                .storage
                .hasten_slack_review_retry(&asked, &iso_string(T0 + 30_000));
            assert_eq!(waiting.unwrap().as_deref(), Some("th-2"));
            sweep_at(&rig, 1).await;
            assert_eq!(starts().len(), 2, "{posted:?}");
            silent(&rig);
            rig.slack.stop().await;
        }
    });
}

// it: a review started outside Slack that waits answers in the thread of the owner who asks for it
#[test]
fn a_waiting_local_review_asked_in_slack_answers_there() {
    run(async {
        let rig = rig();
        requested(&rig).await;
        rusqlite::Connection::open(rig._db.path().join("fleet.sqlite"))
            .unwrap()
            .execute(
                "UPDATE slack_reviews SET channel = '', root_ts = 'local-1', request_ts = 'local-1'",
                [],
            )
            .unwrap();
        fail(&rig, "th-2");
        sweep_at(&rig, 0).await;
        let waiting = rig
            .storage
            .hasten_slack_review_retry(&again(), &iso_string(T0))
            .unwrap();
        assert_eq!(waiting.as_deref(), Some("th-2"));
        sweep_at(&rig, 0).await;
        assert_eq!(starts().len(), 2);
        silent(&rig);
        finish_thread_report(&rig, "th-2-2", &review_report("changes-requested"), true);
        sweep_at(&rig, 1).await;
        assert_eq!(review_results(&rig).len(), 1);
        for ts in ["5.0", "5.1"] {
            assert_eq!(shown_on(&rig, ts), ["table_tennis_paddle_and_ball"], "{ts}");
        }
        rig.slack.stop().await;
    });
}

// it: a review asked again while GitHub confirms the approval of a lost run still gets it
#[test]
fn an_approval_confirmed_while_the_review_is_asked_again_is_told() {
    run(async {
        let rig = rig();
        requested(&rig).await;
        fail(&rig, "th-2");
        sweep_at(&rig, 0).await;
        POSTED_REVIEW.with(|answer| {
            *answer.borrow_mut() = Ok(held(7, PostedVerdict::Approved));
        });
        let storage = Rc::clone(&rig.storage);
        APPROVAL_HANDLER.with(|handler| {
            *handler.borrow_mut() = Some(Rc::new(move |run| {
                if run.created_at < iso_string(T0 + 60_000) {
                    let again = storage
                        .hasten_slack_review_retry(&again(), &iso_string(T0 + 60_000))
                        .unwrap();
                    assert_eq!(again.as_deref(), Some("th-2"));
                }
                let url = held(7, PostedVerdict::Approved).unwrap().url;
                Box::pin(async { Ok(Approval::Confirmed(url)) })
            }));
        });
        sweep_at(&rig, 1).await;
        silent(&rig);
        sweep_at(&rig, 2).await;
        assert_eq!(starts().len(), 1);
        assert_eq!(review_results(&rig).len(), 1);
        assert_eq!(shown_on(&rig, "5.1"), ["white_check_mark"]);
        assert!(rig.storage.pending_slack_reviews().unwrap().is_empty());
        rig.slack.stop().await;
    });
}

// it: a request waiting for its next attempt lets the later review of the PR run, and takes its
// clean result when it read the current commit
#[test]
fn a_later_clean_review_answers_the_request_that_waits() {
    run(async {
        for moved in [false, true] {
            let rig = rig();
            JOIN_REVIEWS.with(|join| join.set(true));
            requested(&rig).await;
            finish_thread_report(&rig, "th-2", "no report line", true);
            push(SECOND_HEAD);
            at_minute(1);
            rig.send(mention(
                "U0OWNER",
                "9.1",
                "C9",
                "<@U0BOT> review https://github.com/o/r/pull/7",
                json!({"thread_ts":"9.0"}),
            ))
            .await;
            assert_eq!(starts().len(), 2);
            sweep_at(&rig, 1).await;
            sweep_at(&rig, 2).await;
            assert_eq!(starts().len(), 2, "the later review runs");
            // Only the first commit has a review on GitHub, which no longer counts.
            POSTED_HANDLER.with(|handler| {
                *handler.borrow_mut() = Some(Rc::new(|run| {
                    let old = run.head == FIRST_HEAD;
                    Box::pin(async move {
                        Ok(old
                            .then(|| held(7, PostedVerdict::ChangesRequested))
                            .flatten())
                    })
                }));
            });
            finish_thread_report(&rig, "th-2-2", CLEAN_REPORT, true);
            if moved {
                push(THIRD_HEAD);
            }
            sweep_at(&rig, 3).await;
            sweep_at(&rig, 10).await;
            assert_eq!(shown_on(&rig, "9.1"), ["ok_hand"]);
            if moved {
                assert_eq!(starts().len(), 3);
                assert_eq!(shown_on(&rig, "5.1"), ["eyes"]);
                assert!(review_diagnostics(&rig).is_empty());
            } else {
                assert_eq!(starts().len(), 2);
                assert_eq!(shown_on(&rig, "5.1"), ["ok_hand"]);
                assert!(rig.storage.pending_slack_reviews().unwrap().is_empty());
                let answered = rig.storage.slack_review("th-2").unwrap().unwrap();
                assert_eq!(answered.head, SECOND_HEAD);
            }
            rig.slack.stop().await;
        }
    });
}

// it: a verdict posted between the reading and the start is read, not reviewed again; a comment
// review is one only without auto-verdict
#[test]
fn an_attempt_does_not_start_over_a_verdict_just_posted() {
    run(async {
        for (auto, verdict, waits) in [
            (false, PostedVerdict::ChangesRequested, true),
            (true, PostedVerdict::ChangesRequested, true),
            (false, PostedVerdict::Commented, true),
            (true, PostedVerdict::Commented, false),
            (false, PostedVerdict::CommentedBefore, true),
            (true, PostedVerdict::CommentedBefore, false),
            (false, PostedVerdict::CommentedOnDraft, true),
            (true, PostedVerdict::CommentedOnDraft, false),
        ] {
            AUTO_VERDICT.with(|on| on.set(auto));
            let rig = rig();
            requested(&rig).await;
            fail(&rig, "th-2");
            sweep_at(&rig, 0).await;
            LATE_REVIEW.with(|late| *late.borrow_mut() = held(7, verdict));
            sweep_at(&rig, 1).await;
            silent(&rig);
            POSTED_REVIEW.with(|answer| *answer.borrow_mut() = Ok(held(7, verdict)));
            sweep_at(&rig, 6).await;
            assert_eq!(starts().len(), 2 - usize::from(waits), "{auto} {verdict:?}");
            let told = waits && verdict != PostedVerdict::CommentedOnDraft;
            let results = review_results(&rig);
            assert_eq!(results.len(), usize::from(told));
            for result in results {
                assert_eq!(
                    result.to_string().contains("#pullrequestreview-9"),
                    verdict != PostedVerdict::CommentedBefore,
                    "{verdict:?}"
                );
            }
            rig.slack.stop().await;
        }
    });
}

// it: an attempt planned close to the third day neither puts off the end of the review nor starts
// after it
#[test]
fn a_planned_attempt_does_not_outlive_the_three_days() {
    run(async {
        for paused in [true, false] {
            let rig = rig();
            requested(&rig).await;
            fail(&rig, "th-2");
            sweep_at(&rig, 0).await;
            rusqlite::Connection::open(rig._db.path().join("fleet.sqlite"))
                .unwrap()
                .execute(
                    "UPDATE slack_review_retries SET attempt = 3, due_at = NULL",
                    [],
                )
                .unwrap();
            sweep_at(&rig, 72 * 60 - 1).await;
            silent(&rig);
            rig.storage.set_paused(paused).unwrap();
            sweep_at(&rig, 72 * 60).await;
            assert_eq!(review_diagnostics(&rig).len(), 1);
            assert_eq!(starts().len(), 1);
            rig.slack.stop().await;
        }
    });
}

// it: with auto-verdict, a review the owner stops while it waits ends without a verdict, whatever
// comments the lost run left
#[test]
fn comments_of_a_stopped_review_are_no_verdict_with_auto_verdict() {
    run(async {
        AUTO_VERDICT.with(|auto| auto.set(true));
        let rig = rig();
        requested(&rig).await;
        POSTED_REVIEW.with(|answer| *answer.borrow_mut() = Ok(held(7, PostedVerdict::Commented)));
        fail(&rig, "th-2");
        sweep_at(&rig, 0).await;
        silent(&rig);
        finish_review_report(&rig, "", false);
        sweep_at(&rig, 1).await;
        assert_eq!(starts().len(), 1);
        assert_eq!(shown_on(&rig, "5.1"), ["x"]);
        assert_eq!(review_diagnostics(&rig).len(), 1);
        rig.slack.stop().await;
    });
}

// it: a follow-up waits while another request's review of the pull request waits for its next
// attempt, and starts its own run once the owner stopped that review
#[test]
fn a_followup_waits_for_another_reviews_next_attempt() {
    run(async {
        let rig = rig();
        push(FIRST_HEAD);
        reviewed_with_findings(&rig).await;
        rig.send(mention(
            "U0OWNER",
            "9.1",
            "C9",
            "<@U0BOT> review https://github.com/o/r/pull/7",
            json!({"thread_ts":"9.0"}),
        ))
        .await;
        assert_eq!(starts().len(), 2);
        fail(&rig, "th-2-2");
        sweep_at(&rig, 0).await;
        let later = iso_string(T0 + 600 * 60_000);
        rig.storage
            .postpone_slack_review_retry("th-2-2", &later)
            .unwrap();
        let replied = pr_activity(FIRST_HEAD, Some(T0 + 60_000));
        PR_ACTIVITY.with(|answer| *answer.borrow_mut() = Ok(replied));
        for minute in [2, 8, 60] {
            sweep_at(&rig, minute).await;
        }
        assert_eq!(starts().len(), 2);
        let held = rig.storage.open_review_followups().unwrap();
        assert_eq!((held.len(), held[0].runs), (1, 0));
        assert!(held[0].replied_at > held[0].verified_at);

        finish_thread_report(&rig, "th-2-2", "", false);
        sweep_at(&rig, 61).await;
        sweep_at(&rig, 62).await;
        assert_eq!(starts().len(), 3);
        assert_eq!(followup_runs(&rig), Some(1));
        rig.slack.stop().await;
    });
}

/// The review of `FIRST_HEAD`, asked in Slack or in the terminal, runs when the owner asks again
/// from `asker` after a push.
async fn asked_after_a_push(rig: &Rig, slack: bool, asker: (&str, &str)) {
    requested(rig).await;
    if !slack {
        rusqlite::Connection::open(rig._db.path().join("fleet.sqlite"))
            .unwrap()
            .execute(
                "UPDATE slack_reviews SET channel = '', root_ts = 'local-1', request_ts = 'local-1'",
                [],
            )
            .unwrap();
    }
    push(SECOND_HEAD);
    let asked = fleet::storage::db::SlackReview {
        channel: asker.0.into(),
        root_ts: asker.1.into(),
        request_ts: asker.1.into(),
        head: SECOND_HEAD.into(),
        ..again()
    };
    let running = rig
        .storage
        .hasten_slack_review_retry(&asked, &iso_string(T0));
    assert_eq!(running.unwrap().as_deref(), Some("th-2"));
}

// it: the owner who asks again after a push gets the new commit reviewed without asking a third
// time, wherever each request came from and whatever the running review finds; its verdict goes to
// the Slack thread of the running review when it has one, and a terminal request is followed too
#[test]
fn a_push_during_a_review_asked_again_is_reviewed_too() {
    run(async {
        let terminal = ("", "local-2");
        for (slack, asker, verdict, channel) in [
            (false, ("C7", "3.0"), "changes-requested", "C7"),
            (false, terminal, "changes-requested", ""),
            (false, terminal, "clean", ""),
            (false, terminal, "approved", ""),
            (true, ("C7", "3.0"), "changes-requested", "C9"),
            (true, ("C7", "3.0"), "clean", "C9"),
            (true, ("C7", "3.0"), "approved", "C9"),
            (true, terminal, "changes-requested", "C9"),
            (true, terminal, "clean", "C9"),
        ] {
            let case = format!("{slack} {asker:?} {verdict}");
            let rig = rig();
            APPROVAL_HANDLER.with(|handler| {
                *handler.borrow_mut() = Some(Rc::new(|_| Box::pin(async { Ok(Approval::Moved) })));
            });
            JOIN_REVIEWS.with(|join| join.set(true));
            asked_after_a_push(&rig, slack, asker).await;
            for minute in [1, 7] {
                sweep_at(&rig, minute).await;
            }
            assert_eq!(starts().len(), 1, "{case}: the review still runs");
            finish_thread_report(&rig, "th-2", &review_report(verdict), true);
            for minute in [8, 9, 14, 15] {
                sweep_at(&rig, minute).await;
            }
            assert_eq!(starts().len(), 2, "{case}");
            let next = rig.storage.slack_review("th-2-2").unwrap().unwrap();
            assert_eq!(
                (next.head.as_str(), next.channel.as_str()),
                (SECOND_HEAD, channel),
                "{case}"
            );
            for minute in [20, 40] {
                sweep_at(&rig, minute).await;
            }
            assert_eq!(starts().len(), 2, "{case}: one run per push");
            let before = review_results(&rig).len();
            finish_thread_report(&rig, "th-2-2", &review_report("changes-requested"), true);
            sweep_at(&rig, 41).await;
            let told = usize::from(!channel.is_empty());
            let posted = review_results(&rig);
            assert_eq!(posted.len() - before, told, "{case}: its verdict");
            if told == 1 {
                assert_eq!(posted[before]["channel"], channel, "{case}");
            }
            push(FIRST_HEAD);
            for minute in [42, 48] {
                sweep_at(&rig, minute).await;
            }
            assert_eq!(starts().len(), 3, "{case}: a later push");
            rig.slack.stop().await;
        }
    });
}

// it: once the review of the push gave a verdict, stopping a later run keeps the follow-up
#[test]
fn a_verdict_keeps_the_follow_up_of_a_request_that_a_stop_would_end() {
    run(async {
        for (slack, first, second) in [
            (false, "clean", "changes-requested"),
            (false, "clean", "commented"),
            (false, "clean", "clean"),
            (true, "clean", "changes-requested"),
            (true, "clean", "clean"),
            (true, "changes-requested", "clean"),
        ] {
            let case = format!("{slack} {first} {second}");
            let rig = rig();
            JOIN_REVIEWS.with(|join| join.set(true));
            asked_after_a_push(&rig, slack, ("C7", "3.0")).await;
            sweep_at(&rig, 1).await;
            finish_thread_report(&rig, "th-2", &review_report(first), true);
            for minute in [2, 7, 8] {
                sweep_at(&rig, minute).await;
            }
            assert_eq!(starts().len(), 2, "{case}");
            finish_thread_report(&rig, "th-2-2", &review_report(second), true);
            push(FIRST_HEAD);
            sweep_at(&rig, 9).await;
            rig.storage.stop_asked_followup("th-2-2").unwrap();
            let followups = rig.storage.open_review_followups().unwrap();
            assert_eq!(followups.len(), 1, "{case}");
            rig.slack.stop().await;
        }
    });
}

// it: a running review that read the push a terminal request found leaves nothing to review again
#[test]
fn a_push_that_the_running_review_read_is_not_reviewed_twice() {
    run(async {
        for (head, runs) in [(SECOND_HEAD, 1), (FIRST_HEAD, 2)] {
            let rig = rig();
            asked_after_a_push(&rig, false, ("", "local-2")).await;
            rusqlite::Connection::open(rig._db.path().join("fleet.sqlite"))
                .unwrap()
                .execute("UPDATE slack_reviews SET head = ?", [head])
                .unwrap();
            sweep_at(&rig, 1).await;
            finish_thread_report(&rig, "th-2", &review_report("changes-requested"), true);
            for minute in [2, 8, 14] {
                sweep_at(&rig, minute).await;
            }
            assert_eq!(starts().len(), runs, "{head}");
            rig.slack.stop().await;
        }
    });
}

// it: a review asked from Desktop or a terminal follows its PR past its approval, and a Slack thread
// that follows the same PR takes over
#[test]
fn a_request_made_outside_slack_follows_its_pr_too() {
    run(async {
        let rig = rig();
        requested(&rig).await;
        rusqlite::Connection::open(rig._db.path().join("fleet.sqlite"))
            .unwrap()
            .execute(
                "UPDATE slack_reviews SET channel = '', root_ts = 'local-1', request_ts = 'local-1'",
                [],
            )
            .unwrap();
        confirm_approval();
        finish_thread_report(&rig, "th-2", &review_report("approved"), true);
        sweep_at(&rig, 1).await;
        push(SECOND_HEAD);
        for minute in [2, 7] {
            sweep_at(&rig, minute).await;
        }
        assert_eq!(starts().len(), 2, "the push after the approval");
        let next = rig.storage.slack_review("th-2-2").unwrap().unwrap();
        assert_eq!(
            (next.head.as_str(), next.channel.as_str()),
            (SECOND_HEAD, "")
        );

        let places = || -> Vec<String> {
            let open = rig.storage.open_review_followups().unwrap();
            open.into_iter().map(|one| one.root_ts).collect()
        };
        assert_eq!(places(), ["local-1"]);
        let asked = |channel: &str, root: &str| fleet::storage::db::SlackReview {
            channel: channel.into(),
            root_ts: root.into(),
            request_ts: root.into(),
            thread: "th-2".into(),
            ..next.clone()
        };
        for (channel, root, open) in [
            ("", "local-2", "local-2"),
            ("C7", "3.0", "3.0"),
            ("", "local-3", "3.0"),
        ] {
            rig.storage
                .open_review_followup(&asked(channel, root), T0, T0)
                .unwrap();
            assert_eq!(places(), [open], "{root}");
        }
        rig.slack.stop().await;
    });
}

// it: two Slack threads that follow a PR share one review per push, even when the owner asked from
// the second one just before the first was due
#[test]
fn two_slack_threads_on_a_pr_share_the_review_of_each_push() {
    run(async {
        let rig = rig();
        JOIN_REVIEWS.with(|join| join.set(true));
        requested(&rig).await;
        finish_thread_report(&rig, "th-2", &review_report("changes-requested"), true);
        sweep_at(&rig, 1).await;
        push(SECOND_HEAD);
        sweep_at(&rig, 2).await;
        rig.send(mention(
            "U0OWNER",
            "9.1",
            "C9",
            "<@U0BOT> review https://github.com/o/r/pull/7",
            json!({"thread_ts":"9.0"}),
        ))
        .await;
        sweep_at(&rig, 7).await;
        assert_eq!(starts().len(), 2, "the first thread joins the review asked");
        finish_thread_report(&rig, "th-2-2", &review_report("changes-requested"), true);
        sweep_at(&rig, 8).await;
        for (minute, head, runs) in [(10, "c", 3), (20, "d", 4)] {
            push(&head.repeat(40));
            for later in [0, 5, 6] {
                sweep_at(&rig, minute + later).await;
            }
            assert_eq!(starts().len(), runs, "{head}");
            let open = rig.storage.open_review_followups().unwrap();
            assert_eq!(open.len(), 2);
            assert_eq!(open[0].thread, open[1].thread, "{head}");
            let thread = format!("th-2-{runs}");
            finish_thread_report(&rig, &thread, &review_report("changes-requested"), true);
            for later in [7, 8, 9] {
                sweep_at(&rig, minute + later).await;
            }
            assert_eq!(starts().len(), runs, "{head}");
        }
        rig.slack.stop().await;
    });
}

// it: a stopped review asked again after a push starts nothing for that push
#[test]
fn a_stop_after_a_push_starts_no_other_review() {
    run(async {
        for (slack, asker) in [
            (false, ("", "local-2")),
            (false, ("C7", "3.0")),
            (true, ("C7", "3.0")),
        ] {
            let rig = rig();
            asked_after_a_push(&rig, slack, asker).await;
            sweep_at(&rig, 1).await;
            finish_review_report(&rig, "", false);
            rig.storage.stop_asked_followup("th-2").unwrap();
            for minute in [2, 7, 8, 30] {
                sweep_at(&rig, minute).await;
            }
            assert_eq!(starts().len(), 1, "{slack} {asker:?}");
            rig.slack.stop().await;
        }
    });
}

// it: a Slack message keeps the reaction of the verdict it got when only the terminal asks for the
// review of the push
#[test]
fn a_terminal_request_leaves_the_status_of_a_slack_message() {
    run(async {
        let rig = rig();
        JOIN_REVIEWS.with(|join| join.set(true));
        asked_after_a_push(&rig, false, ("", "local-2")).await;
        rig.send(mention(
            "U0OWNER",
            "9.1",
            "C9",
            "<@U0BOT> review https://github.com/o/r/pull/7",
            json!({"thread_ts":"9.0"}),
        ))
        .await;
        sweep_at(&rig, 1).await;
        finish_thread_report(&rig, "th-2", &review_report("clean"), true);
        for minute in [2, 7, 8] {
            sweep_at(&rig, minute).await;
        }
        assert_eq!(starts().len(), 2);
        finish_thread_report(&rig, "th-2-2", &review_report("changes-requested"), true);
        sweep_at(&rig, 9).await;
        for ts in ["9.0", "9.1"] {
            assert_eq!(shown_on(&rig, ts), ["ok_hand"], "{ts}");
        }
        rig.slack.stop().await;
    });
}

// it: a review of the pushed commit that ended before the quiet minutes answers a terminal request
// too, even when the author replied since, unless a reply came while it ran and it did not pass; a
// Slack thread still gets its own answer
#[test]
fn a_finished_review_of_the_pushed_commit_answers_a_terminal_request() {
    run(async {
        for (asker, verdict, replied, runs) in [
            (("", "5.0"), "changes-requested", None, 2),
            (("", "5.0"), "changes-requested", Some(3), 3),
            (("", "5.0"), "clean", Some(3), 2),
            (("", "5.0"), "clean", Some(5), 2),
            (("C7", "3.0"), "clean", None, 3),
            (("C7", "3.0"), "changes-requested", Some(5), 3),
        ] {
            let case = format!("{asker:?} {verdict} {replied:?}");
            let rig = rig();
            JOIN_REVIEWS.with(|join| join.set(true));
            asked_after_a_push(&rig, false, asker).await;
            sweep_at(&rig, 1).await;
            finish_thread_report(&rig, "th-2", &review_report("changes-requested"), true);
            sweep_at(&rig, 2).await;
            ask_in_thread(&rig, "5.3", "review https://github.com/o/r/pull/7").await;
            assert_eq!(starts().len(), 2, "{case}");
            finish_thread_report(&rig, "th-2-2", &review_report(verdict), true);
            sweep_at(&rig, 4).await;
            if let Some(minute) = replied {
                PR_ACTIVITY.with(|answer| {
                    *answer.borrow_mut() = Ok(pr_activity(SECOND_HEAD, Some(T0 + minute * 60_000)));
                });
            }
            for minute in [5, 7, 11, 12, 20] {
                sweep_at(&rig, minute).await;
            }
            assert_eq!(starts().len(), runs, "{case}");
            rig.slack.stop().await;
        }
    });
}

// it: a request made in the terminal needs no Slack token to have the pushed commit reviewed
#[test]
fn a_push_is_reviewed_without_the_slack_token() {
    run(async {
        for channel in ["", "C9"] {
            let rig = rig();
            asked_after_a_push(&rig, false, (channel, "5.0")).await;
            // Slack refuses the token, and the keychain has none left.
            fs::remove_file(rig.fake.path("key")).unwrap();
            rig.queue(
                "chat.postMessage",
                r#"{"ok":false,"error":"invalid_auth"}"#,
                "200",
            );
            rig.send(mention("U0OWNER", "6.1", "C9", "<@U0BOT> help", json!({})))
                .await;
            sweep_at(&rig, 1).await;
            finish_thread_report(&rig, "th-2", &review_report("changes-requested"), true);
            for minute in [7, 8] {
                sweep_at(&rig, minute).await;
            }
            let expected = if channel.is_empty() { 2 } else { 1 };
            assert_eq!(starts().len(), expected, "{channel:?}");
            rig.slack.stop().await;
        }
    });
}

async fn requested_locally(rig: &Rig) {
    requested(rig).await;
    rusqlite::Connection::open(rig._db.path().join("fleet.sqlite"))
        .unwrap()
        .execute(
            "UPDATE slack_reviews SET channel = '', root_ts = 'local-1', request_ts = 'local-1'",
            [],
        )
        .unwrap();
}

// it: a local `fleet review` with findings follows its PR with the same triggers, stops and limits
// as Slack reviews, while posting nothing to any Slack channel
#[test]
fn local_review_followup_matches_slack_rules_without_channel_posts() {
    run(async {
        let rig = rig();
        requested_locally(&rig).await;
        let posts_before = rig.sent("chat.postMessage").len();
        finish_thread_report(&rig, "th-2", &review_report("changes-requested"), true);
        sweep_at(&rig, 0).await;
        assert_eq!(followup_runs(&rig), Some(0));
        assert_eq!(rig.sent("chat.postMessage").len(), posts_before);

        // New push + 5-minute quiet window, one run per PR while pending.
        push(SECOND_HEAD);
        sweep_at(&rig, 1).await;
        sweep_at(&rig, 5).await;
        assert_eq!(starts().len(), 1, "before 5 quiet minutes");
        sweep_at(&rig, 6).await;
        assert_eq!(starts().len(), 2);
        let second = rig.storage.slack_review("th-2-2").unwrap().unwrap();
        assert_eq!(second.channel, "");
        assert!(second.request_ts.starts_with("followup-"));
        sweep_at(&rig, 7).await;
        assert_eq!(starts().len(), 2, "one run per PR while pending");
        finish_thread_report(&rig, "th-2-2", &review_report("changes-requested"), true);
        sweep_at(&rig, 8).await;
        assert_eq!(followup_runs(&rig), Some(1));
        assert_eq!(rig.sent("chat.postMessage").len(), posts_before);

        // Author comment/review on current head triggers after 5 quiet minutes.
        PR_ACTIVITY.with(|answer| {
            *answer.borrow_mut() = Ok(pr_activity(SECOND_HEAD, Some(T0 + 10 * 60_000)));
        });
        sweep_at(&rig, 10).await;
        sweep_at(&rig, 14).await;
        assert_eq!(starts().len(), 2);
        sweep_at(&rig, 15).await;
        assert_eq!(starts().len(), 3);
        finish_thread_report(&rig, "th-2-3", &review_report("clean"), true);
        sweep_at(&rig, 16).await;
        assert_eq!(followup_runs(&rig), Some(0), "clean resets run counter");
        // Thank-you reply on clean head starts nothing.
        PR_ACTIVITY.with(|answer| {
            *answer.borrow_mut() = Ok(pr_activity(SECOND_HEAD, Some(T0 + 17 * 60_000)));
        });
        sweep_at(&rig, 17).await;
        sweep_at(&rig, 25).await;
        assert_eq!(starts().len(), 3, "clean head skips author reply");

        // Owner approval on pushed head skips automatic run.
        PR_ACTIVITY.with(|answer| {
            *answer.borrow_mut() = Ok(fleet::daemon::prs::ReviewActivity {
                approved_by: vec!["Me".into()],
                ..pr_activity(THIRD_HEAD, None)
            });
        });
        sweep_at(&rig, 30).await;
        sweep_at(&rig, 40).await;
        assert_eq!(starts().len(), 3, "owner approval skips head");

        // Paused fleet / refused start retries without counting a run.
        push(FOURTH_HEAD);
        sweep_at(&rig, 41).await;
        REFUSE_REVIEW.with(|refuse| refuse.set(Some(7)));
        sweep_at(&rig, 46).await;
        assert_eq!(starts().len(), 3);
        assert_eq!(followup_runs(&rig), Some(0), "refused start costs no run");
        REFUSE_REVIEW.with(|refuse| refuse.set(None));
        sweep_at(&rig, 47).await;
        assert_eq!(starts().len(), 4);
        assert_eq!(followup_runs(&rig), Some(1));
        finish_thread_report(&rig, "th-2-4", &review_report("changes-requested"), true);
        sweep_at(&rig, 48).await;
        assert_eq!(rig.sent("chat.postMessage").len(), posts_before);
        rig.slack.stop().await;

        // 7-day quiet slowdown, 5-run cap, merge stop, and own PR never followed.
        let rig = super::rig();
        requested_locally(&rig).await;
        finish_thread_report(&rig, "th-2", &review_report("changes-requested"), true);
        sweep_at(&rig, 0).await;
        let reads = Rc::new(Cell::new(0));
        ACTIVITY_HANDLER.with(|handler| {
            let reads = reads.clone();
            *handler.borrow_mut() = Some(Rc::new(move |_, _| {
                reads.set(reads.get() + 1);
                Box::pin(async { Ok(pr_activity(FIRST_HEAD, None)) })
            }));
        });
        let week = 7 * 24 * 60;
        for (minute, expected) in [(week - 1, 1), (week, 2), (week + 1, 2), (week + 15, 3)] {
            sweep_at(&rig, minute).await;
            assert_eq!(reads.get(), expected, "7d slowdown at {minute}");
        }
        ACTIVITY_HANDLER.with(|handler| *handler.borrow_mut() = None);
        let mut f = rig.storage.open_review_followups().unwrap().remove(0);
        f.runs = 5;
        rig.storage.save_review_followup(&f).unwrap();
        push(SECOND_HEAD);
        // Past 7 quiet days the PR is polled every 15 minutes (last read was at week + 15).
        sweep_at(&rig, week + 30).await;
        sweep_at(&rig, week + 35).await;
        assert_eq!(followup_runs(&rig), None, "stopped at 5 runs");
        rig.slack.stop().await;

        let rig = super::rig();
        requested_locally(&rig).await;
        finish_thread_report(&rig, "th-2", &review_report("changes-requested"), true);
        sweep_at(&rig, 0).await;
        PR_ACTIVITY.with(|answer| {
            *answer.borrow_mut() = Ok(fleet::daemon::prs::ReviewActivity {
                open: false,
                ..pr_activity(FIRST_HEAD, None)
            });
        });
        sweep_at(&rig, 1).await;
        assert_eq!(
            followup_runs(&rig),
            None,
            "closed/merged PR stops follow-up"
        );
        rig.slack.stop().await;

        let rig = super::rig();
        REVIEW_OWN.with(|own| own.set(true));
        requested_locally(&rig).await;
        finish_thread_report(&rig, "th-2", &review_report("changes-requested"), true);
        sweep_at(&rig, 0).await;
        assert_eq!(followup_runs(&rig), None, "own PR is never followed");
        rig.slack.stop().await;
    });
}

// it: a local `fleet review` that fails definitively sends the usual owner diagnostic alert and
// posts nothing to any public channel, both on initial runs and on follow-up runs
#[test]
fn local_review_definitive_failure_sends_owner_diagnostic_alert() {
    run(async {
        for (owner_channel, target) in [(Some("C0FLEET"), "C0FLEET"), (None, "D0DMCHAN")] {
            let rig = rig_in(
                crate::common::temp_dir(),
                |_| crate::support::idle_chief(),
                owner_channel,
            );
            rig.slack.start();
            requested_locally(&rig).await;
            last_attempt(&rig, "th-2");
            fail(&rig, "th-2");
            rig.queue(
                "chat.postMessage",
                &json!({"ok":true,"channel":target,"ts":"7.1"}).to_string(),
                "200 ",
            );
            sweep_at(&rig, 0).await;
            assert!(review_results(&rig).is_empty(), "no channel verdict post");
            let alerts = review_diagnostics(&rig);
            assert_eq!(alerts.len(), 1, "owner alert for {owner_channel:?}");
            assert_eq!(alerts[0]["channel"], target);
            assert!(alerts[0]["text"].as_str().unwrap().contains("o/r#7"));
            assert_eq!(
                rig.storage.slack_review("th-2").unwrap().unwrap().reaction,
                "done"
            );
            assert_eq!(followup_runs(&rig), None);
            rig.slack.stop().await;
        }

        // Follow-up run fails -> retries automatically -> on definitive failure sends owner alert
        // and keeps the follow-up open for the next push.
        let rig = super::rig();
        requested_locally(&rig).await;
        finish_thread_report(&rig, "th-2", &review_report("changes-requested"), true);
        sweep_at(&rig, 0).await;
        push(SECOND_HEAD);
        sweep_at(&rig, 1).await;
        sweep_at(&rig, 6).await;
        assert_eq!(starts().len(), 2);
        fail(&rig, "th-2-2");
        sweep_at(&rig, 7).await;
        assert!(
            review_diagnostics(&rig).is_empty(),
            "retries before alerting"
        );
        sweep_at(&rig, 8).await;
        assert_eq!(
            starts().len(),
            3,
            "failed local follow-up retries after 1 min"
        );
        rusqlite::Connection::open(rig._db.path().join("fleet.sqlite"))
            .unwrap()
            .execute(
                "UPDATE slack_review_retries SET attempt = 4, due_at = NULL WHERE thread = 'th-2-3'",
                [],
            )
            .unwrap();
        fail(&rig, "th-2-3");
        rig.queue(
            "chat.postMessage",
            r#"{"ok":true,"channel":"D0DMCHAN","ts":"8.1"}"#,
            "200 ",
        );
        sweep_at(&rig, 9).await;
        assert!(review_results(&rig).is_empty());
        assert_eq!(review_diagnostics(&rig).len(), 1);
        assert_eq!(followup_runs(&rig), Some(1), "follow-up stays open");
        push(THIRD_HEAD);
        sweep_at(&rig, 10).await;
        sweep_at(&rig, 15).await;
        assert_eq!(starts().len(), 4, "next push starts a new run");
        rig.slack.stop().await;
    });
}

// it: a local `fleet review` follow-up persists across a daemon restart and keeps following the PR
#[test]
fn local_review_followup_survives_daemon_restart() {
    run(async {
        let rig = rig();
        requested_locally(&rig).await;
        finish_thread_report(&rig, "th-2", &review_report("changes-requested"), true);
        sweep_at(&rig, 0).await;
        assert_eq!(rig.storage.open_review_followups().unwrap().len(), 1);
        rig.slack.stop().await;
        rig.storage.close().unwrap();

        let replay = rig_in(rig._db, |_| crate::support::idle_chief(), None);
        // Reserve the pre-restart thread id so the restarted mock allocates `th-2-2`.
        STARTS.with(|starts| starts.borrow_mut().push(("review", json!({}))));
        replay.slack.start();
        assert_eq!(replay.storage.open_review_followups().unwrap().len(), 1);
        push(SECOND_HEAD);
        sweep_at(&replay, 1).await;
        sweep_at(&replay, 6).await;
        assert_eq!(starts().len(), 2, "follow-up resumed after restart");
        let next = replay.storage.slack_review("th-2-2").unwrap().unwrap();
        assert_eq!(
            (next.channel.as_str(), next.head.as_str()),
            ("", SECOND_HEAD)
        );
        finish_thread_report(&replay, "th-2-2", &review_report("changes-requested"), true);
        sweep_at(&replay, 7).await;
        assert!(review_results(&replay).is_empty());
        assert_eq!(replay.storage.open_review_followups().unwrap().len(), 1);
        replay.slack.stop().await;
    });
}

// it: Slack joining a running local review (initial or follow-up) merges into a single follow-up
// anchored on the Slack thread and posts its verdicts there
#[test]
fn slack_joining_a_running_local_review_keeps_a_single_slack_followup() {
    run(async {
        // Case 1: initial local review is running on FIRST_HEAD; Slack asks on FIRST_HEAD.
        let rig = rig();
        requested_locally(&rig).await;
        let found = rig
            .storage
            .hasten_slack_review_retry(&again(), &iso_string(T0 + 60_000))
            .unwrap();
        assert_eq!(found.as_deref(), Some("th-2"));
        finish_thread_report(&rig, "th-2", &review_report("changes-requested"), true);
        sweep_at(&rig, 1).await;
        assert_eq!(review_results(&rig).len(), 1);
        assert_eq!(review_results(&rig)[0]["channel"], "C9");
        assert_eq!(review_results(&rig)[0]["thread_ts"], "5.0");
        let open = rig.storage.open_review_followups().unwrap();
        assert_eq!(open.len(), 1);
        assert_eq!(
            (open[0].channel.as_str(), open[0].root_ts.as_str()),
            ("C9", "5.0")
        );
        rig.slack.stop().await;

        // Case 2: active local follow-up run on SECOND_HEAD; Slack asks on SECOND_HEAD.
        let rig = super::rig();
        requested_locally(&rig).await;
        finish_thread_report(&rig, "th-2", &review_report("changes-requested"), true);
        sweep_at(&rig, 0).await;
        push(SECOND_HEAD);
        sweep_at(&rig, 1).await;
        sweep_at(&rig, 6).await;
        assert_eq!(starts().len(), 2);
        let slack_ask = fleet::storage::db::SlackReview {
            head: SECOND_HEAD.into(),
            ..again()
        };
        let found = rig
            .storage
            .hasten_slack_review_retry(&slack_ask, &iso_string(T0 + 7 * 60_000))
            .unwrap();
        assert_eq!(found.as_deref(), Some("th-2-2"));
        let open = rig.storage.open_review_followups().unwrap();
        assert_eq!(open.len(), 1, "local follow-up replaced immediately");
        assert_eq!(
            (
                open[0].channel.as_str(),
                open[0].root_ts.as_str(),
                open[0].runs
            ),
            ("C9", "5.0", 0)
        );
        finish_thread_report(&rig, "th-2-2", &review_report("changes-requested"), true);
        sweep_at(&rig, 8).await;
        assert_eq!(review_results(&rig).len(), 1);
        assert_eq!(review_results(&rig)[0]["channel"], "C9");
        assert_eq!(review_results(&rig)[0]["thread_ts"], "5.0");
        push(THIRD_HEAD);
        sweep_at(&rig, 9).await;
        sweep_at(&rig, 14).await;
        assert_eq!(starts().len(), 3);
        let third = rig.storage.slack_review("th-2-3").unwrap().unwrap();
        assert_eq!(
            (third.channel.as_str(), third.root_ts.as_str()),
            ("C9", "5.0")
        );
        rig.slack.stop().await;
    });
}

// it: a local follow-up that fails definitively while Slack has no token settles without blocking
// the next push, and delivers the owner diagnostic alert once Slack is reachable again
#[test]
fn local_followup_definitive_failure_without_token_does_not_block_next_push() {
    run(async {
        let rig = super::rig();
        requested_locally(&rig).await;
        finish_thread_report(&rig, "th-2", &review_report("changes-requested"), true);
        sweep_at(&rig, 0).await;
        push(SECOND_HEAD);
        sweep_at(&rig, 1).await;
        sweep_at(&rig, 6).await;
        assert_eq!(starts().len(), 2);

        // Slack token disappears before the follow-up run exhausts its attempts.
        let saved_key = fs::read(rig.fake.path("key")).unwrap();
        fs::remove_file(rig.fake.path("key")).unwrap();
        rig.queue(
            "chat.postMessage",
            r#"{"ok":false,"error":"invalid_auth"}"#,
            "200",
        );
        rig.send(mention("U0OWNER", "6.1", "C9", "<@U0BOT> help", json!({})))
            .await;

        // Attach a Slack source to verify tokenless settlement does not hang on source reactions.
        rig.storage
            .attach_slack_review_source("th-2-2", "C9", "8.1")
            .unwrap();

        last_attempt(&rig, "th-2-2");
        fail(&rig, "th-2-2");
        sweep_at(&rig, 7).await;
        assert_eq!(
            rig.storage
                .slack_review("th-2-2")
                .unwrap()
                .unwrap()
                .reaction,
            "unavailable"
        );
        assert!(review_diagnostics(&rig).is_empty());

        // A new push still starts a review even while Slack has no token.
        push(THIRD_HEAD);
        sweep_at(&rig, 8).await;
        sweep_at(&rig, 13).await;
        assert_eq!(
            starts().len(),
            3,
            "next push is not blocked by Slack outage"
        );

        // Once the token is back, the undelivered diagnostic is posted once.
        fs::write(rig.fake.path("key"), saved_key).unwrap();
        rig.queue(
            "chat.postMessage",
            r#"{"ok":true,"channel":"D0DMCHAN","ts":"9.1"}"#,
            "200 ",
        );
        sweep_at(&rig, 14).await;
        assert_eq!(review_diagnostics(&rig).len(), 1);
        sweep_at(&rig, 15).await;
        assert_eq!(review_diagnostics(&rig).len(), 1, "delivered once");
        rig.slack.stop().await;
    });
}
