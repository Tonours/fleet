//! A review that ends without a verdict starts again by itself.
use super::*;
use fleet::storage::db::{ThreadFields, ThreadState};

const CLOSED: &str = "La PR est fermée ou mergée";

/// PR 7 is open on the reviewed commit and GitHub holds no verdict.
async fn requested(rig: &Rig) {
    push(FIRST_HEAD);
    ask_in_thread(rig, "5.1", "review https://github.com/o/r/pull/7").await;
}

fn fail(rig: &Rig, id: &str) {
    let lost = ThreadFields {
        error: Some("worker launch failed".to_string()),
        ..Default::default()
    };
    rig.storage
        .set_thread_state(id, ThreadState::Failed, &lost)
        .unwrap();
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
                    let why = if refused { "PR fermée" } else { OUTAGE };
                    assert!(told[0].to_string().contains(why), "{}", told[0]);
                }
                down(false);
                sweep_at(&rig, 72 * 60 + 10).await;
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

// it: a follow-up run that fails starts again and keeps following the pull request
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
        confirm_approval();
        finish_thread_report(&rig, "th-2-3", &review_report("approved"), true);
        sweep_at(&rig, 9).await;
        assert_eq!(request_reaction(&rig), "white_check_mark");
        rig.slack.stop().await;
    });
}
