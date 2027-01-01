//! Shared fixtures and the optional process-boundary check with Etabli.
use super::*;

const CASE: &str = include_str!("../fixtures/factory/case.json");
const REPORT: &str = include_str!("../fixtures/factory/report.json");

async fn study(takes: bool, metric: &str) -> (Studied, Value) {
    let made = Studied::new(1, takes, Some(&[measured(metric)]));
    made.call(json!({"act":"run"})).await.unwrap();
    made.settled().await;
    let case = made
        .call(json!({"act":"experiment","id":"i1-1"}))
        .await
        .unwrap();
    (made, case)
}

fn reported(case: &Value) -> Value {
    let mut expected: Value = serde_json::from_str(CASE).unwrap();
    let mut data: Value = serde_json::from_str(REPORT).unwrap();
    assert_eq!(expected["binding"], data["change"]["report"]["binding"]);
    expected["binding"] = case["binding"].clone();
    assert_eq!(&expected, case);
    data["change"]["report"]["binding"] = case["binding"].clone();
    data["act"] = json!("learn");
    data
}

#[test]
fn factory_experiment_recomputes_paired_evidence_and_never_takes_an_unbound_report() {
    run(async {
        let (made, case) = study(true, "tests").await;
        let good = reported(&case);
        let before = made.orders.page(None).unwrap()["mark"].clone();
        for (path, bad) in [
            ("/binding", json!("1".repeat(64))),
            ("/metric", json!("tool")),
            ("/baseline", json!("HEAD")),
            ("/schema_version", json!(0)),
            ("/schema_version", json!(1)),
            ("/suite", json!("0".repeat(64))),
            ("/trials", json!(11)),
            ("/maxTrialCents", json!(0)),
            ("/budgetCents", json!(299)),
            ("/timeoutSeconds", json!(901)),
            ("/variants/1/pairs/1/control/status", json!("failed")),
            ("/variants/1/pairs/0/task/status", json!("not_finished")),
            ("/variants/1/pairs/0/task/costMicros", json!(null)),
            ("/variants/1/pairs/0/task/fresh", json!(-1)),
            ("/variants/1/pairs/0/task/effective", json!("claude-other")),
            ("/variants/1/pairs/0/task/elapsedMs", json!(1_000_000_000)),
            ("/variants/0/pairs", json!([])),
            ("/variants/1/pairs/1/trial", json!(0)),
            ("/variants/1/pairs/1/trial", json!(3)),
            ("/variants/0/rules", json!("0".repeat(40))),
            ("/variants/1/rules", json!("2".repeat(40))),
            ("/variants/1/id", json!("base")),
            ("/variants/1/model", json!("--flag")),
            ("/variants/1/prompt", json!("standard")),
            ("/variants/1/effort", json!("more")),
            ("/summary/scores/1/wins", json!(3)),
            ("/summary/suggestion", json!("other")),
            ("/summary/status", json!("regressed")),
            ("/runner", json!("offline")),
        ] {
            let mut input = good.clone();
            *input["change"]["report"].pointer_mut(path).unwrap() = bad;
            assert!(made.call(input).await.is_err(), "{path}");
        }
        let mut extra = good.clone();
        extra["change"]["report"]["variants"][0]["pairs"][0]["control"]["text"] = json!("foreign");
        assert!(made.call(extra).await.is_err());
        let reply = made.orders.act(Some(&good)).await.unwrap();
        assert!(reply["refused"].is_string());
        assert_eq!(made.orders.page(None).unwrap()["mark"], before);
        made.call(good.clone()).await.unwrap();
        assert_ne!(made.orders.page(None).unwrap()["mark"], before);
        assert!(made.call(good.clone()).await.is_err());
        let view = proposal(&made).await;
        let mut stale = good;
        stale["revision"] = json!(revision(&view));
        assert!(made.call(stale).await.is_err());
        let report = &view["learning"]["report"];
        assert_eq!(report["status"], "promising");
        assert_eq!(report["suggestion"], "proof");
        assert_eq!(report["scores"][1]["prompt"], "evidence");
        assert_eq!(report["scores"][1]["wins"], 2);
        assert_eq!(report["scores"][1]["fresh"], 30);
        assert!(report["at"].is_i64());
        assert!(report["scores"][1].get("pairs").is_none());
        assert_eq!(count(&made.env, "threads"), 0);
    });
}

#[test]
fn factory_experiment_pairs_reordered_outcomes_by_trial_id() {
    run(async {
        let (made, case) = study(true, "tests").await;
        let mut input = reported(&case);
        let report = &mut input["change"]["report"];
        report["variants"][1]["pairs"][2]["task"]["status"] = json!("failed");
        report["variants"][1]["pairs"]
            .as_array_mut()
            .unwrap()
            .rotate_left(1);
        report["summary"]["scores"][1]["passed"] = json!(2);
        report["summary"]["scores"][1]["wins"] = json!(1);
        report["summary"]["status"] = json!("no_gain");
        report["summary"]["reason"] = json!("insufficient_wins");
        report["summary"]["suggestion"] = Value::Null;
        assert!(made.call(input.clone()).await.is_err());
        let summary = &mut input["change"]["report"]["summary"];
        summary["scores"][1]["wins"] = json!(2);
        summary["scores"][1]["losses"] = json!(1);
        summary["status"] = json!("regressed");
        summary["reason"] = json!("loss");
        made.call(input).await.unwrap();
        assert_eq!(
            proposal(&made).await["learning"]["report"]["status"],
            "regressed"
        );
    });
}

#[test]
fn factory_experiment_enforces_the_timeout_on_each_scored_trial() {
    run(async {
        let (made, case) = study(true, "tests").await;
        // Keep the summary consistent so only the duration can invalidate it.
        let timed = |case: &Value, arm: usize, kind: &str, ms: u64| {
            let mut input = reported(case);
            let report = &mut input["change"]["report"];
            report["timeoutSeconds"] = json!(1);
            report["variants"][arm]["pairs"][0][kind]["elapsedMs"] = json!(ms);
            report["summary"]["scores"][arm]["elapsedMs"] = json!(ms + 5 * 200);
            input
        };
        for (arm, kind) in [(1, "task"), (0, "task"), (1, "control")] {
            assert!(
                why(made.call(timed(&case, arm, kind, 1001)).await)
                    .contains("exceeded its timeout"),
                "{arm} {kind}"
            );
        }
        made.call(timed(&case, 1, "task", 1000)).await.unwrap();

        // A killed client can take longer to exit. Its row is still useful
        // for explaining why the run was inconclusive.
        let (other, case) = study(true, "tests").await;
        let mut stopped = timed(&case, 1, "control", 1001);
        let report = &mut stopped["change"]["report"];
        report["variants"][1]["pairs"][0]["control"]["status"] = json!("not_finished");
        report["summary"]["scores"][1]["controls"] = json!(2);
        report["summary"]["status"] = json!("inconclusive");
        report["summary"]["reason"] = json!("incomplete");
        report["summary"]["suggestion"] = Value::Null;
        assert_etabli_summary(report);
        other.call(stopped).await.unwrap();
    });
}

fn assert_etabli_summary(report: &Value) {
    if let Some(dir) = lab() {
        let result = std::process::Command::new("node")
            .current_dir(dir)
            .args([
                "--input-type=module",
                "-e",
                "import {compare} from './agent-evals/factory/report.mjs';
                 console.log(JSON.stringify(compare(JSON.parse(process.argv[1]))))",
            ])
            .arg(report.to_string())
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&result.stdout).unwrap(),
            report["summary"]
        );
    }
}

#[test]
fn factory_experiment_one_pair_distinguishes_offline_from_a_small_sample() {
    run(async {
        for (runner, reason) in [("offline", "offline"), ("claude", "small_sample")] {
            let (made, case) = study(true, "tests").await;
            let mut input = reported(&case);
            let report = &mut input["change"]["report"];
            report["runner"] = json!(runner);
            report["trials"] = json!(1);
            // The first task fails on base and passes on proof. Both controls pass.
            for arm in 0..2 {
                report["variants"][arm]["pairs"]
                    .as_array_mut()
                    .unwrap()
                    .truncate(1);
                let score = &mut report["summary"]["scores"][arm];
                score["passed"] = json!(arm);
                score["wins"] = json!(arm);
                score["controls"] = json!(1);
                score["costMicros"] = json!(62_500);
                score["fresh"] = json!(10);
                score["elapsedMs"] = json!(400);
            }
            report["summary"]["status"] = json!("inconclusive");
            report["summary"]["reason"] = json!(reason);
            report["summary"]["suggestion"] = Value::Null;
            assert_etabli_summary(report);
            made.call(input).await.unwrap();
            let view = proposal(&made).await;
            assert_eq!(view["learning"]["report"]["reason"], reason);
        }
    });
}

#[test]
fn factory_experiment_cost_needs_both_recovered_failures_and_savings() {
    run(async {
        for (wins, fresh) in [(0, 3), (2, 5), (2, 3)] {
            let (made, case) = study(true, "cost").await;
            let mut input: Value = serde_json::from_str(REPORT).unwrap();
            input["act"] = json!("learn");
            let report = &mut input["change"]["report"];
            report["metric"] = json!("cost");
            report["binding"] = case["binding"].clone();
            if wins == 0 {
                report["variants"][1]["pairs"] = report["variants"][0]["pairs"].clone();
            }
            for pair in report["variants"][1]["pairs"].as_array_mut().unwrap() {
                pair["task"]["fresh"] = json!(fresh);
            }
            let score = &mut report["summary"]["scores"][1];
            score["wins"] = json!(wins);
            score["passed"] = json!(1 + wins);
            score["fresh"] = json!(3 * (fresh + 5));
            if wins == 0 || fresh == 5 {
                report["summary"]["status"] = json!("no_gain");
                report["summary"]["reason"] = json!("insufficient_wins");
                report["summary"]["suggestion"] = Value::Null;
            }
            assert_etabli_summary(report);
            made.call(input).await.unwrap();
        }
    });
}

#[test]
fn factory_experiment_the_owner_decides_whether_to_put_a_replay_in_the_brief() {
    run(async {
        for include in [false, true] {
            let (made, case) = study(false, "tests").await;
            let act = |rev| {
                record(
                    "i1-1",
                    rev,
                    json!({"kind":"launch","includeReport":include}),
                )
            };
            if include {
                assert!(made.call(act(0)).await.is_err());
            }
            made.call(reported(&case)).await.unwrap();
            let done = made
                .call(act(revision(&proposal(&made).await)))
                .await
                .unwrap();
            let thread = made
                .env
                .storage
                .thread(done["id"].as_str().unwrap())
                .unwrap()
                .unwrap();
            assert!(thread.task.contains("The test fails before."));
            assert_eq!(thread.task.contains("Synthetic replay"), include);
            assert_eq!(thread.task.contains("2 wins"), include);
            assert_eq!(thread.task.contains("claude-sonnet-5-5"), include);
            assert!(thread.task.ends_with("the owner merges it."));
            let one = proposal(&made).await;
            assert_eq!(one["learning"]["reportIncluded"], include);
        }
    });
}

#[test]
fn factory_experiment_round_trip_through_the_offline_etabli_client() {
    use std::{fs, process::Command};
    let Some(lab) = lab() else { return };
    for (name, data) in [("case", CASE), ("report", REPORT)] {
        assert_eq!(
            fs::read_to_string(lab.join(format!("tests/fixtures/factory/{name}.json"))).unwrap(),
            data
        );
    }
    run(async {
        let (made, case) = study(true, "tests").await;
        let rules = Command::new("git")
            .arg("-C")
            .arg(&lab)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        assert!(rules.status.success());
        let rev = String::from_utf8(rules.stdout).unwrap();
        let rev = rev.trim();
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.json");
        let stub = dir.path().join("--client");
        let input = dir.path().join("case.json");
        fs::write(&input, case.to_string()).unwrap();
        fs::write(&config,json!({
            "schema_version":1,"baseline":rev,"trials":1,"maxTrialCents":25,"budgetCents":100,"timeoutSeconds":15,
            "variants":[
                {"id":"base","model":"claude-sonnet-5-5","effort":"medium","prompt":"standard","rules":rev},
                {"id":"proof","model":"claude-sonnet-5-5","effort":"medium","prompt":"evidence","rules":rev}
            ]
        }).to_string()).unwrap();
        fs::write(&stub,r#"#!/usr/bin/env node
const fs=require("node:fs");
const task=fs.readFileSync(0,"utf8");
fs.writeFileSync("result.json",task.includes("labels.json")?'["iris","elm"]':'[[3,3],[null,8],[0,0]]');
console.log(JSON.stringify({type:"assistant",message:{model:"claude-sonnet-5-5",content:[]}}));
console.log(JSON.stringify({type:"result",subtype:"success",total_cost_usd:0.03,modelUsage:{"claude-sonnet-5-5":{inputTokens:3,cacheCreationInputTokens:0}}}));
"#).unwrap();
        fs::set_permissions(&stub, fs::Permissions::from_mode(0o700)).unwrap();
        let run = |cmd: &mut Command| {
            let out = cmd.stdin(fs::File::open(&input).unwrap()).output().unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            serde_json::from_slice::<Value>(&out.stdout).unwrap()
        };
        let mut cmd = Command::new("node");
        cmd.arg(lab.join("agent-evals/factory.mjs"));
        assert_eq!(run(&mut cmd)["prepared"], true);
        // Etabli's --claude FILE supplies an offline client. Omitting that
        // option with --config would start paid trials.
        let mut reply = run(cmd.arg("--config").arg(config).arg("--claude").arg(stub));
        let report = &reply["change"]["report"];
        assert_eq!(report["runner"], "offline");
        assert_eq!(report["summary"]["status"], "inconclusive");
        assert_eq!(report["summary"]["reason"], "offline");
        let scores = report["summary"]["scores"].as_array().unwrap();
        assert_eq!(scores.len(), 2);
        for score in scores {
            assert_eq!(score["passed"], 1, "{reply}");
            assert_eq!(score["controls"], 1, "{reply}");
            assert_eq!(score["effective"], "claude-sonnet-5-5");
            assert_eq!(score["fresh"], 6);
        }
        reply["act"] = json!("learn");
        made.call(reply).await.unwrap();
        let view = proposal(&made).await;
        assert_eq!(view["learning"]["report"]["runner"], "offline");
        assert_eq!(view["learning"]["report"]["reason"], "offline");
        assert!(view["learning"]["report"]["suggestion"].is_null());
        assert_eq!(count(&made.env, "threads"), 0);
    });
}

#[test]
fn factory_experiment_rechecks_observations_in_the_admission_transaction() {
    run(async {
        for takes in [true, false] {
            let (made, case) = study(takes, "rework").await;
            let mut input: Value = serde_json::from_str(REPORT).unwrap();
            input["act"] = json!("learn");
            input["change"]["report"]["metric"] = json!("rework");
            input["change"]["report"]["binding"] = case["binding"].clone();
            made.call(input).await.unwrap();
            let before = proposal(&made).await;
            let launch = record(
                "i1-1",
                revision(&before),
                json!({"kind":"launch","includeReport":true}),
            );
            // Put a correction exactly between preparing the brief and
            // recording its launch, without depending on worktree timing.
            let conn = db(&made.env);
            conn.execute_batch(
                "CREATE TRIGGER late_correction AFTER INSERT ON threads BEGIN
                     INSERT INTO factory_learning(order_id,kind,body,recorded_at)
                     VALUES ('o-n0','outcome',json_object('outcome','clear'),NEW.created_at);
                 END;",
            )
            .unwrap();
            assert!(why(made.call(launch.clone()).await).contains("observations changed"));
            assert_eq!(count(&made.env, "threads"), 0);
            assert_eq!(count(&made.env, "factory_orders"), 1);
            assert_eq!(count(&made.env, "factory_learning"), 1);
            assert_eq!(revision(&proposal(&made).await), revision(&before));
            conn.execute_batch("DROP TRIGGER late_correction").unwrap();
            made.call(launch).await.unwrap();
            assert_eq!(count(&made.env, "threads"), 1);
        }
    });
}

#[test]
fn factory_experiment_invalidates_a_report_even_if_the_signal_counts_are_unchanged() {
    run(async {
        let (made, original) = study(true, "tests").await;
        let export = || made.call(json!({"act":"experiment","id":"i1-1"}));
        // Changes to an order outside this study cannot invalidate the case.
        closed(&made.env, &made.repo, "unrelated", None, &[]);
        let clear = json!({"kind":"outcome","outcome":"clear","cause":"unknown"});
        made.call(record("o-unrelated", 0, clear.clone()))
            .await
            .unwrap();
        assert_eq!(export().await.unwrap(), original);

        made.call(record("o-n0", 0, clear)).await.unwrap();
        let corrected = export().await.unwrap();
        assert_eq!(corrected["signals"], original["signals"]);
        assert_ne!(corrected["binding"], original["binding"]);
        assert!(made.call(reported(&original)).await.is_err());
        made.call(reported(&corrected)).await.unwrap();

        let revision_before = revision(&proposal(&made).await);
        let current = assessment(&made.orders, "o-n0")["revision"]
            .as_i64()
            .unwrap();
        made.call(record(
            "o-n0",
            current,
            json!({"kind":"outcome","outcome":"reverted","cause":"plan"}),
        ))
        .await
        .unwrap();
        assert_eq!(revision(&proposal(&made).await), revision_before);
        assert_eq!(export().await.unwrap()["signals"], original["signals"]);
        let launch = record(
            "i1-1",
            revision_before,
            json!({"kind":"launch","includeReport":true}),
        );
        assert!(why(made.call(launch).await).contains("observations changed"));
        assert_eq!(count(&made.env, "threads"), 0);
    });
}

#[test]
fn factory_experiment_observations_can_change_before_import_and_again_before_launch() {
    run(async {
        let made = Studied::new(1, true, Some(&[measured("rework")]));
        made.call(json!({"act":"run"})).await.unwrap();
        made.settled().await;
        let export = || made.call(json!({"act":"experiment","id":"i1-1"}));
        let report = |case: &Value| {
            let mut input: Value = serde_json::from_str(REPORT).unwrap();
            input["act"] = json!("learn");
            input["change"]["report"]["metric"] = json!("rework");
            input["change"]["report"]["binding"] = case["binding"].clone();
            input
        };
        let was = export().await.unwrap();
        made.call(record(
            "o-n0",
            0,
            json!({"kind":"outcome","outcome":"clear","cause":"unknown"}),
        ))
        .await
        .unwrap();
        let now = export().await.unwrap();
        assert_ne!(was["binding"], now["binding"]);
        assert!(made.call(report(&was)).await.is_err());
        made.call(report(&now)).await.unwrap();
        let current = assessment(&made.orders, "o-n0")["revision"]
            .as_i64()
            .unwrap();
        made.call(record(
            "o-n0",
            current,
            json!({"kind":"outcome","outcome":"reverted","cause":"plan"}),
        ))
        .await
        .unwrap();
        let launch = record(
            "i1-1",
            revision(&proposal(&made).await),
            json!({"kind":"launch","includeReport":true}),
        );
        assert!(why(made.call(launch).await).contains("observations changed"));
        assert_eq!(count(&made.env, "threads"), 0);
    });
}
