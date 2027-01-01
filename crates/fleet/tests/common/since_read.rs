//! Integration tests for reading changes since the last read commit (`since`).
use super::*;

fn oid(ch: char) -> String {
    std::iter::repeat_n(ch, 40).collect()
}

fn set_compares(f: &Fake, map: &Value) {
    fs::write(f.bin.join("compare_map"), map.to_string()).unwrap();
}

fn since_req(f: &Fake, head: &str, since: &str) -> Value {
    json!({
        "epoch": f.storage.journal_epoch().unwrap(),
        "repo": "Acme/App",
        "number": 7,
        "head": head,
        "since": since,
    })
}

fn file_entry(name: &str, status: &str, patch: Option<&str>, sha: &str) -> Value {
    let mut obj = json!({
        "filename": name,
        "status": status,
        "sha": sha,
        "additions": 1,
        "deletions": 0,
    });
    if let Some(p) = patch {
        obj["patch"] = json!(p);
    }
    obj
}

#[test]
fn since_read_one_commit_added_uses_direct_compare() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let old = oid('1');
        let new = oid('2');
        let base = oid('0');
        let mut pr = read(&f);
        pr["headRefOid"] = json!(new);
        pr["baseRefOid"] = json!(base);
        write(&f, &pr);

        set_compares(
            &f,
            &json!({
                format!("{old}...{new}"): {
                    "status": "ahead",
                    "ahead_by": 1,
                    "behind_by": 0,
                    "total_commits": 1,
                    "merge_base_commit": { "sha": old },
                    "commits": [{ "sha": new, "parents": [{ "sha": old }] }],
                    "files": [
                        file_entry("src/app.rs", "modified", Some("@@ -1,2 +1,3 @@\n fn main() {}\n+let x = 1;"), &oid('a'))
                    ]
                }
            }),
        );

        let v = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(v["state"], "ok", "{v}");
        assert_eq!(v["rewritten"], false);
        assert_eq!(v["head"], new);
        assert_eq!(v["base"], base);
        assert_eq!(v["since"], old);
        assert_eq!(v["total"], 1);
        assert_eq!(v["more"], false);
        assert_eq!(v["truncated"], false);
        assert_eq!(v["files"].as_array().unwrap().len(), 1);
        assert_eq!(v["files"][0]["path"], "src/app.rs");
        assert_eq!(v["files"][0]["status"], "modified");
        assert_eq!(v["files"][0]["partial"], false);
        assert_eq!(
            v["files"][0]["patch"],
            "@@ -1,2 +1,3 @@\n fn main() {}\n+let x = 1;"
        );
        assert_eq!(calls(&f, "api graphql"), 2);
        assert_eq!(calls(&f, &format!("compare/{old}...{new}")), 1);
    });
}

#[test]
fn since_read_file_reverted_to_old_state_and_reverted_to_base() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let old = oid('1');
        let new = oid('2');
        let base = oid('0');
        let mut pr = read(&f);
        pr["headRefOid"] = json!(new);
        pr["baseRefOid"] = json!(base);
        pr["timelineItems"] = json!({ "nodes": [{ "beforeCommit": { "oid": old } }] });
        write(&f, &pr);

        set_compares(
            &f,
            &json!({
                format!("{old}...{new}"): {
                    "status": "ahead",
                    "ahead_by": 2,
                    "behind_by": 0,
                    "total_commits": 2,
                    "merge_base_commit": { "sha": old },
                    "commits": [
                        { "sha": oid('3'), "parents": [{ "sha": old }] },
                        { "sha": new, "parents": [{ "sha": oid('3') }] }
                    ],
                    "files": []
                }
            }),
        );
        let direct = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(direct["state"], "ok", "{direct}");
        assert_eq!(direct["rewritten"], false);
        assert_eq!(direct["total"], 0);
        assert_eq!(direct["files"], json!([]));

        set_compares(
            &f,
            &json!({
                format!("{old}...{new}"): {
                    "status": "diverged",
                    "ahead_by": 1,
                    "behind_by": 1,
                    "total_commits": 1,
                    "merge_base_commit": { "sha": base },
                    "commits": [{ "sha": new, "parents": [{ "sha": base }] }],
                    "files": []
                },
                format!("{base}...{old}"): {
                    "merge_base_commit": { "sha": base },
                    "files": [
                        file_entry("src/keep.rs", "modified", Some("@@ -1 +1 @@\n-a\n+b"), &oid('a')),
                        file_entry("src/dropped.rs", "modified", Some("@@ -1 +1 @@\n-x\n+y"), &oid('b'))
                    ]
                },
                format!("{base}...{new}"): {
                    "merge_base_commit": { "sha": base },
                    "files": [
                        file_entry("src/keep.rs", "modified", Some("@@ -1 +1 @@\n-a\n+b"), &oid('a'))
                    ]
                }
            }),
        );
        let rewritten = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(rewritten["state"], "ok", "{rewritten}");
        assert_eq!(rewritten["rewritten"], true);
        assert_eq!(rewritten["total"], 1);
        assert_eq!(rewritten["files"].as_array().unwrap().len(), 1);
        assert_eq!(rewritten["files"][0]["path"], "src/dropped.rs");
        assert_eq!(rewritten["files"][0]["status"], "absent");
        assert!(rewritten["files"][0]["patch"].is_null());
        assert_eq!(rewritten["files"][0]["partial"], false);
    });
}

#[test]
fn since_read_rename_in_direct_and_rewritten_modes() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let old = oid('1');
        let new = oid('2');
        let base = oid('0');
        let mut pr = read(&f);
        pr["headRefOid"] = json!(new);
        pr["baseRefOid"] = json!(base);
        pr["timelineItems"] = json!({ "nodes": [{ "beforeCommit": { "oid": old } }] });
        write(&f, &pr);

        set_compares(
            &f,
            &json!({
                format!("{old}...{new}"): {
                    "status": "ahead",
                    "ahead_by": 1,
                    "behind_by": 0,
                    "total_commits": 1,
                    "merge_base_commit": { "sha": old },
                    "commits": [{ "sha": new, "parents": [{ "sha": old }] }],
                    "files": [
                        {
                            "filename": "src/new_name.rs",
                            "previous_filename": "src/old_name.rs",
                            "status": "renamed",
                            "sha": oid('a'),
                            "additions": 0,
                            "deletions": 0
                        }
                    ]
                }
            }),
        );
        let direct = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(direct["state"], "ok", "{direct}");
        assert_eq!(direct["rewritten"], false);
        assert_eq!(direct["files"][0]["path"], "src/new_name.rs");
        assert_eq!(direct["files"][0]["previousPath"], "src/old_name.rs");
        assert_eq!(direct["files"][0]["status"], "renamed");
        assert!(direct["files"][0]["patch"].is_null());
        assert_eq!(direct["files"][0]["partial"], true);

        set_compares(
            &f,
            &json!({
                format!("{old}...{new}"): {
                    "status": "diverged",
                    "ahead_by": 1,
                    "behind_by": 1,
                    "total_commits": 1,
                    "merge_base_commit": { "sha": base },
                    "commits": [{ "sha": new, "parents": [{ "sha": base }] }],
                    "files": []
                },
                format!("{base}...{old}"): {
                    "merge_base_commit": { "sha": base },
                    "files": [
                        file_entry("src/old_name.rs", "modified", Some("@@ -1 +1 @@\n-a\n+b"), &oid('a')),
                        {
                            "filename": "src/same_renamed.rs",
                            "previous_filename": "src/orig.rs",
                            "status": "renamed",
                            "sha": oid('b'),
                            "additions": 0,
                            "deletions": 0
                        }
                    ]
                },
                format!("{base}...{new}"): {
                    "merge_base_commit": { "sha": base },
                    "files": [
                        {
                            "filename": "src/new_name.rs",
                            "previous_filename": "src/old_name.rs",
                            "status": "renamed",
                            "sha": oid('c'),
                            "additions": 1,
                            "deletions": 1,
                            "patch": "@@ -1 +1 @@\n-a\n+b"
                        },
                        {
                            "filename": "src/same_renamed.rs",
                            "previous_filename": "src/orig.rs",
                            "status": "renamed",
                            "sha": oid('b'),
                            "additions": 0,
                            "deletions": 0
                        }
                    ]
                }
            }),
        );
        let rewritten = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(rewritten["state"], "ok", "{rewritten}");
        assert_eq!(rewritten["rewritten"], true);
        assert_eq!(rewritten["total"], 1);
        assert_eq!(rewritten["files"].as_array().unwrap().len(), 1);
        assert_eq!(rewritten["files"][0]["path"], "src/new_name.rs");
        assert_eq!(rewritten["files"][0]["previousPath"], "src/old_name.rs");
        assert_eq!(rewritten["files"][0]["status"], "renamed");
    });
}

#[test]
fn since_read_rebase_on_moved_base_without_and_with_real_change() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let base_old = oid('0');
        let base_new = oid('b');
        let old = oid('1');
        let new = oid('2');
        let mut pr = read(&f);
        pr["headRefOid"] = json!(new);
        pr["baseRefOid"] = json!(base_new);
        pr["timelineItems"] = json!({ "nodes": [{ "beforeCommit": { "oid": old } }] });
        write(&f, &pr);

        set_compares(
            &f,
            &json!({
                format!("{old}...{new}"): {
                    "status": "diverged",
                    "ahead_by": 2,
                    "behind_by": 1,
                    "total_commits": 2,
                    "merge_base_commit": { "sha": base_old },
                    "commits": [
                        { "sha": base_new, "parents": [{ "sha": base_old }] },
                        { "sha": new, "parents": [{ "sha": base_new }] }
                    ],
                    "files": [
                        file_entry("src/from_base.rs", "modified", Some("@@ -1 +1 @@\n-other\n+base_work"), &oid('9'))
                    ]
                },
                format!("{base_new}...{old}"): {
                    "merge_base_commit": { "sha": base_old },
                    "files": [
                        file_entry("src/app.rs", "modified", Some("@@ -10,3 +10,3 @@ fn run()\n ctx\n-a\n+b\n end"), &oid('a'))
                    ]
                },
                format!("{base_new}...{new}"): {
                    "merge_base_commit": { "sha": base_new },
                    "files": [
                        file_entry("src/app.rs", "modified", Some("@@ -25,3 +25,3 @@ fn run()\n ctx\n-a\n+b\n end"), &oid('c'))
                    ]
                }
            }),
        );

        let no_change = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(no_change["state"], "ok", "{no_change}");
        assert_eq!(no_change["rewritten"], true);
        assert_eq!(no_change["total"], 0);
        assert_eq!(no_change["files"], json!([]));

        set_compares(
            &f,
            &json!({
                format!("{old}...{new}"): {
                    "status": "diverged",
                    "ahead_by": 2,
                    "behind_by": 1,
                    "total_commits": 2,
                    "merge_base_commit": { "sha": base_old },
                    "commits": [
                        { "sha": base_new, "parents": [{ "sha": base_old }] },
                        { "sha": new, "parents": [{ "sha": base_new }] }
                    ],
                    "files": [
                        file_entry("src/from_base.rs", "modified", Some("@@ -1 +1 @@\n-other\n+base_work"), &oid('9')),
                        file_entry("src/author_new.rs", "added", Some("@@ -0,0 +1 @@\n+real"), &oid('8'))
                    ]
                },
                format!("{base_new}...{old}"): {
                    "merge_base_commit": { "sha": base_old },
                    "files": [
                        file_entry("src/app.rs", "modified", Some("@@ -10,3 +10,3 @@ fn run()\n ctx\n-a\n+b\n end"), &oid('a'))
                    ]
                },
                format!("{base_new}...{new}"): {
                    "merge_base_commit": { "sha": base_new },
                    "files": [
                        file_entry("src/app.rs", "modified", Some("@@ -25,3 +25,3 @@ fn run()\n ctx\n-a\n+b\n end"), &oid('c')),
                        file_entry("src/author_new.rs", "added", Some("@@ -0,0 +1 @@\n+real"), &oid('8'))
                    ]
                }
            }),
        );

        let with_change = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(with_change["state"], "ok", "{with_change}");
        assert_eq!(with_change["rewritten"], true);
        assert_eq!(with_change["total"], 1);
        assert_eq!(with_change["files"].as_array().unwrap().len(), 1);
        assert_eq!(with_change["files"][0]["path"], "src/author_new.rs");
        assert_eq!(with_change["files"][0]["status"], "added");
    });
}

#[test]
fn since_read_base_merged_in_excludes_base_changes() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let base_old = oid('0');
        let base_new = oid('b');
        let old = oid('1');
        let merge = oid('2');
        let mut pr = read(&f);
        pr["headRefOid"] = json!(merge);
        pr["baseRefOid"] = json!(base_new);
        write(&f, &pr);

        set_compares(
            &f,
            &json!({
                format!("{old}...{merge}"): {
                    "status": "ahead",
                    "ahead_by": 2,
                    "behind_by": 0,
                    "total_commits": 2,
                    "merge_base_commit": { "sha": old },
                    "commits": [
                        { "sha": base_new, "parents": [{ "sha": base_old }] },
                        { "sha": merge, "parents": [{ "sha": old }, { "sha": base_new }] }
                    ],
                    "files": [
                        file_entry("src/colleague_on_main.rs", "modified", Some("@@ -1 +1 @@\n-old\n+main"), &oid('9')),
                        file_entry("src/app.rs", "modified", Some("@@ -1 +1 @@\n-b\n+c"), &oid('d'))
                    ]
                },
                format!("{base_new}...{old}"): {
                    "merge_base_commit": { "sha": base_old },
                    "files": [
                        file_entry("src/app.rs", "modified", Some("@@ -1 +1 @@\n-a\n+b"), &oid('a'))
                    ]
                },
                format!("{base_new}...{merge}"): {
                    "merge_base_commit": { "sha": base_new },
                    "files": [
                        file_entry("src/app.rs", "modified", Some("@@ -1 +1 @@\n-a\n+c"), &oid('d'))
                    ]
                }
            }),
        );

        let v = api
            .call("desktop-personal", None, Some(since_req(&f, &merge, &old)))
            .await
            .unwrap();
        assert_eq!(v["state"], "ok", "{v}");
        assert_eq!(v["rewritten"], true);
        assert_eq!(v["total"], 1);
        assert_eq!(v["files"].as_array().unwrap().len(), 1);
        assert_eq!(v["files"][0]["path"], "src/app.rs");
        assert_eq!(v["files"][0]["patch"], "@@ -1 +1 @@\n-a\n+c");
    });
}

#[test]
fn since_read_old_commit_gone_reports_gone_without_other_repo_reads() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let old = oid('1');
        let new = oid('2');
        let base = oid('0');
        let mut pr = read(&f);
        pr["headRefOid"] = json!(new);
        pr["baseRefOid"] = json!(base);
        write(&f, &pr);

        fs::write(f.bin.join("since_gone"), "").unwrap();
        let v = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(v["state"], "gone", "{v}");
        assert_eq!(v["head"], new);
        assert_eq!(v["base"], base);
        assert_eq!(v["since"], old);
        assert!(v.get("files").is_none());
        assert_eq!(calls(&f, &format!("compare/{old}...{new}")), 0);
        fs::remove_file(f.bin.join("since_gone")).unwrap();

        fs::write(f.bin.join("since_non_commit"), "").unwrap();
        let non_commit = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(non_commit["state"], "gone", "{non_commit}");
        fs::remove_file(f.bin.join("since_non_commit")).unwrap();

        set_compares(&f, &json!({ format!("{old}...{new}"): "404" }));
        let gone_on_compare = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(gone_on_compare["state"], "gone", "{gone_on_compare}");
    });
}

#[test]
fn since_read_head_moved_again_before_and_during_read() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let old = oid('1');
        let asked_head = oid('2');
        let live_head = oid('3');
        let base = oid('0');
        let mut pr = read(&f);
        pr["headRefOid"] = json!(live_head);
        pr["baseRefOid"] = json!(base);
        write(&f, &pr);

        let before = api
            .call(
                "desktop-personal",
                None,
                Some(since_req(&f, &asked_head, &old)),
            )
            .await
            .unwrap();
        assert_eq!(before["state"], "changed", "{before}");
        assert!(before.get("files").is_none());
        assert_eq!(calls(&f, &format!("compare/{old}...{asked_head}")), 0);

        pr["headRefOid"] = json!(asked_head);
        write(&f, &pr);
        set_compares(
            &f,
            &json!({
                format!("{old}...{asked_head}"): {
                    "status": "ahead",
                    "ahead_by": 1,
                    "behind_by": 0,
                    "total_commits": 1,
                    "merge_base_commit": { "sha": old },
                    "commits": [{ "sha": asked_head, "parents": [{ "sha": old }] }],
                    "files": [file_entry("src/app.rs", "modified", Some("@@ -1 +1 @@\n-a\n+b"), &oid('a'))]
                }
            }),
        );
        fs::write(f.bin.join("push"), "").unwrap();
        let during = api
            .call(
                "desktop-personal",
                None,
                Some(since_req(&f, &asked_head, &old)),
            )
            .await
            .unwrap();
        assert_eq!(during["state"], "changed", "{during}");
        assert!(during.get("files").is_none());
    });
}

#[test]
fn since_read_refused_for_unrequested_or_withdrawn_colleague_and_allowed_when_requested() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let old = oid('1');
        let new = oid('2');
        let base = oid('0');
        let mut pr = read(&f);
        pr["author"] = json!({ "login": "colleague" });
        pr["headRefOid"] = json!(new);
        pr["baseRefOid"] = json!(base);
        pr["headRepository"] = json!({ "nameWithOwner": "colleague/App" });
        pr["reviewRequests"] = json!({ "pageInfo": { "hasNextPage": false }, "nodes": [] });
        write(&f, &pr);

        fs::write(f.bin.join("since_gone"), "").unwrap();
        let unrequested = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(unrequested["state"], "refused", "{unrequested}");
        assert!(unrequested.get("files").is_none());
        assert_eq!(calls(&f, &format!("compare/{old}...{new}")), 0);
        fs::remove_file(f.bin.join("since_gone")).unwrap();

        pr["reviewRequests"] = json!({
            "pageInfo": { "hasNextPage": false },
            "nodes": [{ "requestedReviewer": { "__typename": "User", "login": "owner" } }]
        });
        write(&f, &pr);
        set_compares(
            &f,
            &json!({
                format!("{old}...{new}"): {
                    "status": "ahead",
                    "ahead_by": 1,
                    "behind_by": 0,
                    "total_commits": 1,
                    "merge_base_commit": { "sha": old },
                    "commits": [{ "sha": new, "parents": [{ "sha": old }] }],
                    "files": [
                        file_entry(&"d".repeat(1025), "modified", Some("@@ -1 +1 @@\n-a\n+b"), &oid('a'))
                    ]
                }
            }),
        );

        let allowed = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(allowed["state"], "ok", "{allowed}");
        assert_eq!(allowed["files"][0]["path"].as_str().unwrap().len(), 1024);
        assert_eq!(allowed["files"][0]["partial"], true);
        let log = fs::read_to_string(f.bin.join("calls")).unwrap();
        assert!(!log.contains("colleague"), "{log}");

        fs::write(f.bin.join("withdraw_on_files"), "").unwrap();
        let mid_withdrawn = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(mid_withdrawn["state"], "refused", "{mid_withdrawn}");
        assert!(mid_withdrawn.get("files").is_none());
    });
}

#[test]
fn since_read_too_many_files_pages_and_reports_truncation() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let old = oid('1');
        let new = oid('2');
        let base = oid('0');
        let mut pr = read(&f);
        pr["headRefOid"] = json!(new);
        pr["baseRefOid"] = json!(base);
        write(&f, &pr);

        let many: Vec<Value> = (0..300)
            .map(|i| {
                file_entry(
                    &format!("src/file_{i:03}.rs"),
                    "modified",
                    Some("@@ -1 +1 @@\n-a\n+b"),
                    &format!("{i:040x}"),
                )
            })
            .collect();
        set_compares(
            &f,
            &json!({
                format!("{old}...{new}"): {
                    "status": "ahead",
                    "ahead_by": 1,
                    "behind_by": 0,
                    "total_commits": 1,
                    "merge_base_commit": { "sha": old },
                    "commits": [{ "sha": new, "parents": [{ "sha": old }] }],
                    "files": many
                }
            }),
        );

        let p1 = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(p1["state"], "ok", "{p1}");
        assert_eq!(p1["truncated"], true);
        assert_eq!(p1["total"], 300);
        assert_eq!(p1["more"], true);
        assert_eq!(p1["files"].as_array().unwrap().len(), 20);
        assert_eq!(p1["files"][0]["path"], "src/file_000.rs");
        assert_eq!(p1["files"][19]["path"], "src/file_019.rs");

        let mut req_p15 = since_req(&f, &new, &old);
        req_p15["files"] = json!(15);
        let p15 = api
            .call("desktop-personal", None, Some(req_p15))
            .await
            .unwrap();
        assert_eq!(p15["state"], "ok", "{p15}");
        assert_eq!(p15["truncated"], true);
        assert_eq!(p15["total"], 300);
        assert_eq!(p15["more"], false);
        assert_eq!(p15["files"].as_array().unwrap().len(), 20);
        assert_eq!(p15["files"][0]["path"], "src/file_280.rs");
        assert_eq!(p15["files"][19]["path"], "src/file_299.rs");
    });
}

#[test]
fn since_read_binary_and_large_patch_handling() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let old = oid('1');
        let new = oid('2');
        let base = oid('0');
        let mut pr = read(&f);
        pr["headRefOid"] = json!(new);
        pr["baseRefOid"] = json!(base);
        pr["timelineItems"] = json!({ "nodes": [{ "beforeCommit": { "oid": old } }] });
        write(&f, &pr);

        let huge_patch = "é".repeat(5_000);
        set_compares(
            &f,
            &json!({
                format!("{old}...{new}"): {
                    "status": "ahead",
                    "ahead_by": 1,
                    "behind_by": 0,
                    "total_commits": 1,
                    "merge_base_commit": { "sha": old },
                    "commits": [{ "sha": new, "parents": [{ "sha": old }] }],
                    "files": [
                        file_entry("assets/logo.png", "modified", None, &oid('a')),
                        file_entry("src/huge.rs", "modified", Some(&huge_patch), &oid('b')),
                        file_entry("src/empty.txt", "added", Some(""), &oid('c'))
                    ]
                }
            }),
        );

        let direct = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(direct["state"], "ok", "{direct}");
        assert_eq!(direct["files"][0]["path"], "assets/logo.png");
        assert!(direct["files"][0]["patch"].is_null());
        assert_eq!(direct["files"][0]["partial"], true);
        assert_eq!(direct["files"][1]["path"], "src/huge.rs");
        assert_eq!(
            direct["files"][1]["patch"]
                .as_str()
                .unwrap()
                .chars()
                .count(),
            4000
        );
        assert_eq!(direct["files"][1]["partial"], true);
        assert_eq!(direct["files"][2]["path"], "src/empty.txt");
        assert_eq!(direct["files"][2]["patch"], "");
        assert_eq!(direct["files"][2]["partial"], false);

        set_compares(
            &f,
            &json!({
                format!("{old}...{new}"): {
                    "status": "diverged",
                    "ahead_by": 1,
                    "behind_by": 1,
                    "total_commits": 1,
                    "merge_base_commit": { "sha": base },
                    "commits": [{ "sha": new, "parents": [{ "sha": base }] }],
                    "files": []
                },
                format!("{base}...{old}"): {
                    "merge_base_commit": { "sha": base },
                    "files": [
                        file_entry("assets/same.png", "added", None, &oid('a')),
                        file_entry("assets/changed.png", "added", None, &oid('b'))
                    ]
                },
                format!("{base}...{new}"): {
                    "merge_base_commit": { "sha": base },
                    "files": [
                        file_entry("assets/same.png", "added", None, &oid('a')),
                        file_entry("assets/changed.png", "added", None, &oid('c'))
                    ]
                }
            }),
        );

        let rewritten = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(rewritten["state"], "ok", "{rewritten}");
        assert_eq!(rewritten["rewritten"], true);
        assert_eq!(rewritten["total"], 1);
        assert_eq!(rewritten["files"][0]["path"], "assets/changed.png");
        assert!(rewritten["files"][0]["patch"].is_null());
        assert_eq!(rewritten["files"][0]["partial"], true);
    });
}

#[test]
fn since_read_rejects_bad_shas_and_handles_unavailable() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let old = oid('1');
        let new = oid('2');
        let mut pr = read(&f);
        pr["headRefOid"] = json!(new);
        write(&f, &pr);

        for bad_since in [
            "abc1234".to_string(),
            "A".repeat(40),
            format!("other:{old}"),
            format!("{old}..{new}"),
            format!("{old}?foo=1"),
            "".to_string(),
        ] {
            let err = api
                .call(
                    "desktop-personal",
                    None,
                    Some(since_req(&f, &new, &bad_since)),
                )
                .await;
            assert!(err.is_err(), "expected invalid for since={bad_since:?}");
        }

        let mut with_demo = since_req(&f, &new, &old);
        with_demo["demo"] = json!(true);
        assert!(
            api.call("desktop-personal", None, Some(with_demo))
                .await
                .is_err()
        );

        let mut with_check = since_req(&f, &new, &old);
        with_check["check"] = json!("tests");
        assert!(
            api.call("desktop-personal", None, Some(with_check))
                .await
                .is_err()
        );

        let mut bad_page = since_req(&f, &new, &old);
        bad_page["files"] = json!(0);
        assert!(
            api.call("desktop-personal", None, Some(bad_page))
                .await
                .is_err()
        );

        set_compares(&f, &json!({ format!("{old}...{new}"): "500" }));
        let unavail = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(unavail["state"], "unavailable", "{unavail}");

        fs::write(f.bin.join("offline"), "").unwrap();
        let offline = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(offline["state"], "unavailable", "{offline}");
    });
}

#[test]
fn since_read_same_head_rewritten_paging_mid_base_change_and_no_db_writes() {
    run(async {
        let (f, _l, e, api) = setup().await;
        let old = oid('1');
        let new = oid('2');
        let base = oid('0');
        let mut pr = read(&f);
        pr["headRefOid"] = json!(new);
        pr["baseRefOid"] = json!(base);
        pr["timelineItems"] = json!({ "nodes": [{ "beforeCommit": { "oid": old } }] });
        write(&f, &pr);

        let before_journal =
            fleet::daemon::desktop::feed(&e.storage, None).unwrap()["cursor"]["seq"]
                .as_i64()
                .unwrap();
        let same = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &new)))
            .await
            .unwrap();
        assert_eq!(same["state"], "ok", "{same}");
        assert_eq!(same["rewritten"], false);
        assert_eq!(same["total"], 0);
        assert_eq!(same["files"], json!([]));
        assert_eq!(calls(&f, &format!("compare/{new}...{new}")), 0);

        let rewritten_files: Vec<Value> = (0..25)
            .map(|i| {
                file_entry(
                    &format!("src/r_{i:02}.rs"),
                    "added",
                    Some("@@ -0,0 +1 @@\n+line"),
                    &format!("{i:040x}"),
                )
            })
            .collect();
        set_compares(
            &f,
            &json!({
                format!("{old}...{new}"): {
                    "status": "diverged",
                    "ahead_by": 1,
                    "behind_by": 1,
                    "total_commits": 1,
                    "merge_base_commit": { "sha": base },
                    "commits": [{ "sha": new, "parents": [{ "sha": base }] }],
                    "files": []
                },
                format!("{base}...{old}"): {
                    "merge_base_commit": { "sha": base },
                    "files": []
                },
                format!("{base}...{new}"): {
                    "merge_base_commit": { "sha": base },
                    "files": rewritten_files
                }
            }),
        );
        let p1 = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(p1["state"], "ok", "{p1}");
        assert_eq!(p1["rewritten"], true);
        assert_eq!(p1["total"], 25);
        assert_eq!(p1["more"], true);
        assert_eq!(p1["truncated"], false);
        assert_eq!(p1["files"].as_array().unwrap().len(), 20);

        let mut req_p2 = since_req(&f, &new, &old);
        req_p2["files"] = json!(2);
        let p2 = api
            .call("desktop-personal", None, Some(req_p2))
            .await
            .unwrap();
        assert_eq!(p2["state"], "ok", "{p2}");
        assert_eq!(p2["rewritten"], true);
        assert_eq!(p2["total"], 25);
        assert_eq!(p2["more"], false);
        assert_eq!(p2["files"].as_array().unwrap().len(), 5);
        assert_eq!(p2["files"][0]["path"], "src/r_20.rs");

        fs::write(f.bin.join("base_on_files"), "").unwrap();
        let moved_base = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(moved_base["state"], "changed", "{moved_base}");
        assert!(moved_base.get("files").is_none());
        fs::remove_file(f.bin.join("base_on_files")).unwrap();

        let after_journal =
            fleet::daemon::desktop::feed(&e.storage, None).unwrap()["cursor"]["seq"]
                .as_i64()
                .unwrap();
        assert_eq!(before_journal, after_journal);

        let scoped = Rc::new(Proofs::new(
            e.storage.clone(),
            e.threads.clone(),
            create_asks(AsksOptions::new(
                e.storage.clone(),
                FleetSpec {
                    timezone: "UTC".into(),
                    agents: vec![],
                    projects: vec![].into(),
                },
            )),
            Some(f.bin.join("gh").to_string_lossy().into()),
            vec!["other-org".into()],
        ));
        assert!(
            scoped
                .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
                .await
                .is_err()
        );
    });
}

/// Real temporary git repository whose commits produce GitHub-shaped three-dot compare JSON.
struct GitRepo {
    dir: tempfile::TempDir,
}

impl GitRepo {
    fn new() -> Self {
        let repo = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        repo.git(&["init", "-q", "-b", "main"]);
        repo
    }

    fn git(&self, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(self.dir.path())
            .env("GIT_AUTHOR_NAME", "a")
            .env("GIT_AUTHOR_EMAIL", "a@example.org")
            .env("GIT_COMMITTER_NAME", "a")
            .env("GIT_COMMITTER_EMAIL", "a@example.org")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_EDITOR", "true")
            .output()
            .expect("run git");
        assert!(
            out.status.success(),
            "git {args:?} failed: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout)
            .unwrap()
            .trim_end_matches('\n')
            .to_owned()
    }

    fn put(&self, rel: &str, content: &str) {
        let path = self.dir.path().join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    fn commit(&self, msg: &str) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", msg]);
        self.head()
    }

    fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"])
    }

    fn compare(&self, a: &str, b: &str) -> Value {
        let mb = self.git(&["merge-base", a, b]);
        let ahead: u64 = self
            .git(&["rev-list", "--count", &format!("{a}..{b}")])
            .parse()
            .unwrap();
        let behind: u64 = self
            .git(&["rev-list", "--count", &format!("{b}..{a}")])
            .parse()
            .unwrap();
        let status = match (ahead, behind) {
            (0, 0) => "identical",
            (a, b) if a > 0 && b > 0 => "diverged",
            (a, 0) if a > 0 => "ahead",
            _ => "behind",
        };
        let commits: Vec<Value> = self
            .git(&[
                "rev-list",
                "--reverse",
                "--topo-order",
                "--parents",
                &format!("{a}..{b}"),
            ])
            .lines()
            .filter(|l| !l.is_empty())
            .map(|line| {
                let mut parts = line.split(' ');
                let sha = parts.next().unwrap();
                let parents: Vec<Value> = parts.map(|p| json!({ "sha": p })).collect();
                json!({ "sha": sha, "parents": parents })
            })
            .collect();
        let mut files = Vec::new();
        for line in self
            .git(&["diff", "--raw", "--no-abbrev", "-M", &mb, b])
            .lines()
            .filter(|l| !l.is_empty())
        {
            let mut tab = line.split('\t');
            let meta = tab.next().unwrap();
            let paths: Vec<&str> = tab.collect();
            let fields: Vec<&str> = meta[1..].split(' ').collect();
            let kind = fields[4].chars().next().unwrap();
            let status = match kind {
                'M' => "modified",
                'A' => "added",
                'D' => "removed",
                'R' => "renamed",
                _ => "changed",
            };
            let sha = if kind == 'D' { fields[2] } else { fields[3] };
            let mut num_args = vec!["diff", "--numstat", "-M", &mb, b, "--"];
            num_args.extend(&paths);
            let num_line = self.git(&num_args);
            let num_parts: Vec<&str> = num_line.split('\t').collect();
            let additions: u64 = num_parts[0].parse().unwrap_or(0);
            let deletions: u64 = num_parts[1].parse().unwrap_or(0);
            let mut diff_args = vec!["diff", "-M", &mb, b, "--"];
            diff_args.extend(&paths);
            let diff = self.git(&diff_args);
            let patch = diff.find("\n@@ ").map(|i| diff[i + 1..].to_owned());
            let mut entry = json!({
                "filename": paths.last().unwrap(),
                "status": status,
                "sha": sha,
                "additions": additions,
                "deletions": deletions,
            });
            if kind == 'R' {
                entry["previous_filename"] = json!(paths[0]);
            }
            if let Some(p) = patch {
                entry["patch"] = json!(p);
            }
            files.push(entry);
        }
        json!({
            "status": status,
            "ahead_by": ahead,
            "behind_by": behind,
            "total_commits": ahead,
            "merge_base_commit": { "sha": mb },
            "commits": commits,
            "files": files,
        })
    }

    fn compare_map(&self, base: &str, since: &str, head: &str) -> Value {
        json!({
            format!("{since}...{head}"): self.compare(since, head),
            format!("{base}...{since}"): self.compare(base, since),
            format!("{base}...{head}"): self.compare(base, head),
        })
    }
}

fn lines(count: usize, prefix: &str) -> String {
    (0..count).map(|i| format!("{prefix}{i}\n")).collect()
}

fn replace_line(text: &str, idx: usize, next: &str) -> String {
    let mut rows: Vec<&str> = text.lines().collect();
    rows[idx] = next;
    rows.join("\n") + "\n"
}

fn set_pr_revs(f: &Fake, base: &str, head: &str, total_commits: u64, force_pushed: &[&str]) {
    let mut pr = read(f);
    pr["baseRefOid"] = json!(base);
    pr["headRefOid"] = json!(head);
    pr["commits"] = json!({ "totalCount": total_commits });
    let events: Vec<Value> = force_pushed
        .iter()
        .map(|oid| json!({ "beforeCommit": { "oid": oid } }))
        .collect();
    pr["timelineItems"] = json!({ "nodes": events });
    write(f, &pr);
}

#[test]
fn since_read_stack_squash_drops_absorbed_parent_files() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let repo = GitRepo::new();
        repo.put("p.rs", &lines(30, "l"));
        repo.put("q.rs", &lines(30, "l"));
        repo.commit("init");
        repo.git(&["checkout", "-qb", "parent"]);
        repo.put("p.rs", &replace_line(&lines(30, "l"), 10, "PARENT"));
        repo.put("pnew.rs", "x\n");
        repo.commit("parent");
        repo.git(&["checkout", "-qb", "child"]);
        repo.put("q.rs", &replace_line(&lines(30, "l"), 10, "CHILD"));
        let since = repo.commit("child");
        repo.git(&["checkout", "-q", "main"]);
        repo.git(&["merge", "-q", "--squash", "parent"]);
        let base = repo.commit("squash");
        repo.git(&["checkout", "-q", "child"]);
        repo.git(&["rebase", "-q", "--onto", "main", "parent"]);
        let head = repo.head();

        set_pr_revs(&f, &base, &head, 1, &[&since]);
        set_compares(&f, &repo.compare_map(&base, &since, &head));

        let v = api
            .call("desktop-personal", None, Some(since_req(&f, &head, &since)))
            .await
            .unwrap();
        assert_eq!(v["state"], "ok", "{v}");
        assert_eq!(v["rewritten"], true);
        assert_eq!(v["total"], 0, "{v}");
        assert_eq!(v["files"], json!([]));
    });
}

#[test]
fn since_read_stack_amended_and_base_rename_report_absent_never_reverted() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let repo = GitRepo::new();
        repo.put("p.rs", &lines(30, "l"));
        repo.put("q.rs", &lines(30, "l"));
        repo.put("o.rs", &lines(30, "l"));
        repo.commit("init");
        repo.git(&["checkout", "-qb", "parent"]);
        repo.put("p.rs", &replace_line(&lines(30, "l"), 10, "PARENT"));
        repo.put("o.rs", &replace_line(&lines(30, "l"), 3, "O"));
        let old_parent = repo.commit("parent");
        repo.git(&["checkout", "-qb", "child"]);
        repo.put("q.rs", &replace_line(&lines(30, "l"), 10, "CHILD"));
        let since = repo.commit("child");
        repo.git(&["checkout", "-q", "parent"]);
        repo.put("o.rs", &lines(30, "l"));
        repo.put("p.rs", &replace_line(&lines(30, "l"), 10, "PARENT2"));
        repo.git(&["add", "-A"]);
        repo.git(&["commit", "-q", "--amend", "-m", "parent2"]);
        let base = repo.head();
        repo.git(&["checkout", "-q", "child"]);
        repo.git(&["rebase", "-q", "--onto", "parent", &old_parent]);
        let head = repo.head();

        set_pr_revs(&f, &base, &head, 1, &[&since]);
        set_compares(&f, &repo.compare_map(&base, &since, &head));
        let amended = api
            .call("desktop-personal", None, Some(since_req(&f, &head, &since)))
            .await
            .unwrap();
        assert_eq!(amended["state"], "ok", "{amended}");
        assert_eq!(amended["rewritten"], true);
        let statuses: Vec<(&str, &str)> = amended["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| (r["path"].as_str().unwrap(), r["status"].as_str().unwrap()))
            .collect();
        assert_eq!(statuses, vec![("o.rs", "absent"), ("p.rs", "absent")]);

        let repo2 = GitRepo::new();
        repo2.put("old.rs", &lines(30, "l"));
        repo2.commit("init");
        repo2.git(&["checkout", "-qb", "pr"]);
        repo2.put("old.rs", &replace_line(&lines(30, "l"), 10, "PR"));
        let since2 = repo2.commit("pr");
        repo2.git(&["checkout", "-q", "main"]);
        repo2.git(&["mv", "old.rs", "new.rs"]);
        let base2 = repo2.commit("rename");
        repo2.git(&["checkout", "-q", "pr"]);
        repo2.git(&["rebase", "-q", "main"]);
        let head2 = repo2.head();

        set_pr_revs(&f, &base2, &head2, 1, &[&since2]);
        set_compares(&f, &repo2.compare_map(&base2, &since2, &head2));
        let renamed = api
            .call(
                "desktop-personal",
                None,
                Some(since_req(&f, &head2, &since2)),
            )
            .await
            .unwrap();
        assert_eq!(renamed["state"], "ok", "{renamed}");
        assert_eq!(renamed["rewritten"], true);
        let statuses2: Vec<(&str, &str)> = renamed["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| (r["path"].as_str().unwrap(), r["status"].as_str().unwrap()))
            .collect();
        assert_eq!(
            statuses2,
            vec![("new.rs", "modified"), ("old.rs", "absent")]
        );
    });
}

#[test]
fn since_read_twin_hunk_moved_across_functions_after_rebase_is_detected() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let block = |name: &str| {
            format!(
                "fn {name}() {{\n    p();\n    q();\n    a();\n    b();\n    let x = 1;\n    c();\n    d();\n    e();\n    f();\n}}\n"
            )
        };
        let body = format!("{}{}{}", block("one"), block("two"), block("three"));
        let repo = GitRepo::new();
        repo.put("f.rs", &body);
        repo.commit("init");
        repo.git(&["checkout", "-qb", "pr"]);
        repo.put("f.rs", &body.replacen("let x = 1", "let x = 2", 1));
        let since = repo.commit("pr");
        repo.git(&["checkout", "-q", "main"]);
        repo.put("z.rs", "z\n");
        let base = repo.commit("base");
        repo.git(&["checkout", "-qB", "pr", "main"]);
        let split = body.find("fn two").unwrap();
        let moved = format!(
            "{}{}",
            &body[..split],
            body[split..].replacen("let x = 1", "let x = 2", 1)
        );
        repo.put("f.rs", &moved);
        let head = repo.commit("pr2");

        set_pr_revs(&f, &base, &head, 1, &[&since]);
        set_compares(&f, &repo.compare_map(&base, &since, &head));
        let v = api
            .call("desktop-personal", None, Some(since_req(&f, &head, &since)))
            .await
            .unwrap();
        assert_eq!(v["state"], "ok", "{v}");
        assert_eq!(v["rewritten"], true);
        assert_eq!(v["total"], 1, "{v}");
        assert_eq!(v["files"][0]["path"], "f.rs");
    });
}

#[test]
fn since_read_pages_past_300_rows_without_duplicates() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let repo = GitRepo::new();
        repo.put("seed", "s\n");
        let base = repo.commit("init");
        repo.git(&["checkout", "-qb", "pr"]);
        for i in 0..200 {
            repo.put(
                &format!("old/{i:03}.rs"),
                &format!("o{i} unique {}\n", i * 7919),
            );
        }
        let since = repo.commit("old");
        repo.git(&["checkout", "-qB", "pr", "main"]);
        for i in 0..200 {
            repo.put(
                &format!("new/{i:03}.ts"),
                &format!("completely {} other text {i}\n", i * 104729),
            );
        }
        let head = repo.commit("new");

        set_pr_revs(&f, &base, &head, 1, &[&since]);
        set_compares(&f, &repo.compare_map(&base, &since, &head));

        let mut seen = std::collections::HashSet::new();
        for page in 1..=20 {
            let mut req = since_req(&f, &head, &since);
            req["files"] = json!(page);
            let v = api.call("desktop-personal", None, Some(req)).await.unwrap();
            assert_eq!(v["state"], "ok", "page {page}: {v}");
            assert_eq!(v["rewritten"], true);
            assert_eq!(v["total"], 400);
            assert_eq!(v["more"], page < 20, "page {page}");
            let rows = v["files"].as_array().unwrap();
            assert_eq!(rows.len(), 20, "page {page}");
            for row in rows {
                let path = row["path"].as_str().unwrap().to_owned();
                assert!(seen.insert(path.clone()), "duplicate {path} on page {page}");
            }
        }
        assert_eq!(seen.len(), 400);

        let mut req_21 = since_req(&f, &head, &since);
        req_21["files"] = json!(21);
        let p21 = api
            .call("desktop-personal", None, Some(req_21))
            .await
            .unwrap();
        assert_eq!(p21["state"], "ok", "{p21}");
        assert_eq!(p21["more"], false);
        assert_eq!(p21["files"], json!([]));
    });
}

#[test]
fn since_read_foreign_branch_commit_returns_gone_without_leaking_paths() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let repo = GitRepo::new();
        repo.put("a.rs", &lines(5, "l"));
        let base = repo.commit("init");
        repo.git(&["checkout", "-qb", "other"]);
        repo.put("private/acquisition-plan.md", "secret\n");
        let foreign_since = repo.commit("other");
        repo.git(&["checkout", "-qb", "pr", "main"]);
        repo.put("mine.rs", "m\n");
        let head = repo.commit("pr");

        set_pr_revs(&f, &base, &head, 1, &[]);
        set_compares(&f, &repo.compare_map(&base, &foreign_since, &head));

        let v = api
            .call(
                "desktop-personal",
                None,
                Some(since_req(&f, &head, &foreign_since)),
            )
            .await
            .unwrap();
        assert_eq!(v["state"], "gone", "{v}");
        assert!(v.get("files").is_none());
        assert!(!v.to_string().contains("acquisition-plan"));
        assert_eq!(calls(&f, &format!("compare/{base}...{foreign_since}")), 0);
    });
}

#[test]
fn since_read_old_base_commit_returns_gone_even_with_force_push_history() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let repo = GitRepo::new();
        repo.put("a.rs", &lines(5, "l"));
        let base_since = repo.commit("old_base");
        repo.put("secret_base.rs", "base work\n");
        repo.commit("secret_base");
        repo.git(&["checkout", "-qb", "pr"]);
        repo.put("mine.rs", "m\n");
        let head = repo.commit("pr");
        repo.git(&["checkout", "-q", "main"]);
        repo.put("later.rs", "l\n");
        let base = repo.commit("later");

        set_pr_revs(&f, &base, &head, 1, &[]);
        set_compares(&f, &repo.compare_map(&base, &base_since, &head));
        let linear = api
            .call(
                "desktop-personal",
                None,
                Some(since_req(&f, &head, &base_since)),
            )
            .await
            .unwrap();
        assert_eq!(linear["state"], "gone", "{linear}");
        assert!(linear.get("files").is_none());
        assert!(!linear.to_string().contains("secret_base"));

        repo.git(&["checkout", "-q", "pr"]);
        repo.put("mine.rs", "m2\n");
        let prev_head = repo.commit("pr_prev");
        repo.git(&["checkout", "-qB", "pr", "main"]);
        repo.put("mine.rs", "m2\n");
        let rebased_head = repo.commit("pr_rebased");
        let mut map = repo.compare_map(&base, &base_since, &rebased_head);
        map[format!("{base_since}...{prev_head}")] = repo.compare(&base_since, &prev_head);
        set_pr_revs(&f, &base, &rebased_head, 1, &[&prev_head]);
        set_compares(&f, &map);

        let after_force_push = api
            .call(
                "desktop-personal",
                None,
                Some(since_req(&f, &rebased_head, &base_since)),
            )
            .await
            .unwrap();
        assert_eq!(after_force_push["state"], "gone", "{after_force_push}");
        assert!(after_force_push.get("files").is_none());
    });
}

#[test]
fn since_read_force_pushed_ancestor_is_allowed_and_ancestry_compares_are_bounded() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let repo = GitRepo::new();
        repo.put("a.rs", "v0\n");
        let base = repo.commit("init");
        repo.git(&["checkout", "-qb", "pr"]);
        repo.put("a.rs", "v1\n");
        let c1 = repo.commit("c1");
        repo.put("b.rs", "b1\n");
        let c2 = repo.commit("c2");
        repo.git(&["checkout", "-qB", "pr", "main"]);
        repo.put("a.rs", "v1\n");
        repo.put("b.rs", "b2\n");
        let head = repo.commit("c3");

        let mut map = repo.compare_map(&base, &c1, &head);
        map[format!("{c1}...{c2}")] = repo.compare(&c1, &c2);
        set_pr_revs(&f, &base, &head, 1, &[&c2]);
        set_compares(&f, &map);

        let allowed = api
            .call("desktop-personal", None, Some(since_req(&f, &head, &c1)))
            .await
            .unwrap();
        assert_eq!(allowed["state"], "ok", "{allowed}");
        assert_eq!(allowed["rewritten"], true);
        assert_eq!(allowed["total"], 1);
        assert_eq!(allowed["files"][0]["path"], "b.rs");

        let unrelated: Vec<String> = (1..=6)
            .map(|i| {
                repo.git(&["checkout", "-qb", &format!("u{i}"), "main"]);
                repo.put(&format!("u{i}.rs"), "u\n");
                repo.commit(&format!("u{i}"))
            })
            .collect();
        for u in &unrelated {
            map[format!("{c1}...{u}")] = repo.compare(&c1, u);
        }
        let mut events: Vec<&str> = vec![&c2];
        events.extend(unrelated.iter().map(String::as_str));
        set_pr_revs(&f, &base, &head, 1, &events);
        set_compares(&f, &map);
        let calls_before = fs::read_to_string(f.bin.join("calls"))
            .unwrap()
            .lines()
            .count();
        let bounded = api
            .call("desktop-personal", None, Some(since_req(&f, &head, &c1)))
            .await
            .unwrap();
        assert_eq!(bounded["state"], "gone", "{bounded}");
        let log = fs::read_to_string(f.bin.join("calls")).unwrap();
        let new_calls: Vec<&str> = log.lines().skip(calls_before).collect();
        let ancestry_calls = new_calls
            .iter()
            .filter(|l| l.contains(&format!("compare/{c1}...")) && !l.ends_with(&head))
            .count();
        assert_eq!(ancestry_calls, 5, "{new_calls:?}");
    });
}

#[test]
fn since_read_shared_deadline_expires_across_multiple_gh_calls() {
    run(async {
        let (f, _l, e, _api) = setup().await;
        let old = oid('1');
        let new = oid('2');
        let base = oid('0');
        set_pr_revs(&f, &base, &new, 1, &[&old]);
        set_compares(
            &f,
            &json!({
                format!("{old}...{new}"): {
                    "status": "diverged",
                    "ahead_by": 1,
                    "behind_by": 1,
                    "total_commits": 1,
                    "merge_base_commit": { "sha": base },
                    "commits": [{ "sha": new, "parents": [{ "sha": base }] }],
                    "files": []
                },
                format!("{base}...{old}"): {
                    "ahead_by": 1,
                    "merge_base_commit": { "sha": base },
                    "files": []
                },
                format!("{base}...{new}"): {
                    "ahead_by": 1,
                    "merge_base_commit": { "sha": base },
                    "files": []
                }
            }),
        );
        fs::write(f.bin.join("slow_ms"), "180").unwrap();
        let asks = create_asks(AsksOptions::new(
            e.storage.clone(),
            FleetSpec {
                timezone: "UTC".into(),
                agents: vec![],
                projects: vec![].into(),
            },
        ));
        let tight = Rc::new(
            Proofs::new(
                e.storage.clone(),
                e.threads.clone(),
                asks,
                Some(f.bin.join("gh").to_string_lossy().into()),
                vec![],
            )
            .with_since_deadline(std::time::Duration::from_millis(300)),
        );
        let reply = tight
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(reply["state"], "unavailable", "{reply}");
    });
}

#[test]
fn since_read_mid_read_pr_identity_change_returns_changed() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let old = oid('1');
        let new = oid('2');
        let base = oid('0');
        set_pr_revs(&f, &base, &new, 2, &[]);
        set_compares(
            &f,
            &json!({
                format!("{old}...{new}"): {
                    "status": "ahead",
                    "ahead_by": 1,
                    "behind_by": 0,
                    "total_commits": 1,
                    "merge_base_commit": { "sha": old },
                    "commits": [{ "sha": new, "parents": [{ "sha": old }] }],
                    "files": [file_entry("src/app.rs", "modified", Some("@@ -1 +1 @@\n-a\n+b"), &oid('a'))]
                }
            }),
        );
        fs::write(f.bin.join("id_on_files"), "").unwrap();
        let v = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(v["state"], "changed", "{v}");
        assert!(v.get("files").is_none());
    });
}

#[test]
fn since_read_same_base_twin_inside_one_function_is_detected() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let chunk = "    p();\n    q();\n    a();\n    b();\n    let x = 1;\n    c();\n    d();\n    e();\n    f();\n";
        let body = format!("fn same() {{\n{chunk}{chunk}}}\n");
        let repo = GitRepo::new();
        repo.put("f.rs", &body);
        let base = repo.commit("init");
        repo.git(&["checkout", "-qb", "pr"]);
        repo.put("f.rs", &body.replacen("let x = 1", "let x = 2", 1));
        let since = repo.commit("v1");
        repo.git(&["checkout", "-qB", "pr", "main"]);
        let mid = body.find("let x = 1").unwrap() + 10;
        let moved = format!(
            "{}{}",
            &body[..mid],
            body[mid..].replacen("let x = 1", "let x = 2", 1)
        );
        repo.put("f.rs", &moved);
        let head = repo.commit("v2");

        set_pr_revs(&f, &base, &head, 1, &[&since]);
        set_compares(&f, &repo.compare_map(&base, &since, &head));
        let v = api
            .call("desktop-personal", None, Some(since_req(&f, &head, &since)))
            .await
            .unwrap();
        assert_eq!(v["state"], "ok", "{v}");
        assert_eq!(v["rewritten"], true);
        assert_eq!(v["total"], 1, "{v}");
        assert_eq!(v["files"][0]["path"], "f.rs");
    });
}

#[test]
fn since_read_rewritten_reports_truncated_when_either_side_hits_cap() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let old = oid('1');
        let new = oid('2');
        let base = oid('0');
        set_pr_revs(&f, &base, &new, 1, &[&old]);
        let many: Vec<Value> = (0..300)
            .map(|i| {
                file_entry(
                    &format!("src/f_{i:03}.rs"),
                    "added",
                    Some("@@ -0,0 +1 @@\n+x"),
                    &format!("{i:040x}"),
                )
            })
            .collect();
        let probe = json!({
            "status": "diverged",
            "ahead_by": 1,
            "behind_by": 1,
            "total_commits": 1,
            "merge_base_commit": { "sha": base },
            "commits": [{ "sha": new, "parents": [{ "sha": base }] }],
            "files": []
        });

        set_compares(
            &f,
            &json!({
                format!("{old}...{new}"): probe,
                format!("{base}...{old}"): { "ahead_by": 1, "merge_base_commit": { "sha": base }, "files": many },
                format!("{base}...{new}"): { "ahead_by": 1, "merge_base_commit": { "sha": base }, "files": [] }
            }),
        );
        let old_cap = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(old_cap["state"], "ok", "{old_cap}");
        assert_eq!(old_cap["rewritten"], true);
        assert_eq!(old_cap["truncated"], true);

        set_compares(
            &f,
            &json!({
                format!("{old}...{new}"): probe,
                format!("{base}...{old}"): { "ahead_by": 1, "merge_base_commit": { "sha": base }, "files": [] },
                format!("{base}...{new}"): { "ahead_by": 1, "merge_base_commit": { "sha": base }, "files": many }
            }),
        );
        let new_cap = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(new_cap["state"], "ok", "{new_cap}");
        assert_eq!(new_cap["rewritten"], true);
        assert_eq!(new_cap["truncated"], true);
    });
}

#[test]
fn since_read_base_to_since_404_returns_gone() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let old = oid('1');
        let new = oid('2');
        let base = oid('0');
        set_pr_revs(&f, &base, &new, 1, &[&old]);
        set_compares(
            &f,
            &json!({
                format!("{old}...{new}"): {
                    "status": "diverged",
                    "ahead_by": 1,
                    "behind_by": 1,
                    "total_commits": 1,
                    "merge_base_commit": { "sha": base },
                    "commits": [{ "sha": new, "parents": [{ "sha": base }] }],
                    "files": []
                },
                format!("{base}...{old}"): "404"
            }),
        );
        let v = api
            .call("desktop-personal", None, Some(since_req(&f, &new, &old)))
            .await
            .unwrap();
        assert_eq!(v["state"], "gone", "{v}");
        assert!(v.get("files").is_none());
    });
}

#[test]
fn since_read_stack_merge_and_cherry_merge_drop_unchanged_blobs() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let repo = GitRepo::new();
        repo.put("p.rs", &lines(30, "l"));
        repo.put("q.rs", &lines(30, "l"));
        repo.commit("init");
        repo.git(&["checkout", "-qb", "parent"]);
        repo.put("p.rs", &replace_line(&lines(30, "l"), 10, "PARENT"));
        repo.put("pnew.rs", "x\n");
        repo.commit("parent");
        repo.git(&["checkout", "-qb", "child"]);
        repo.put("q.rs", &replace_line(&lines(30, "l"), 10, "CHILD"));
        let since = repo.commit("child");
        repo.git(&["checkout", "-q", "main"]);
        repo.git(&["merge", "-q", "--squash", "parent"]);
        let base = repo.commit("squash");
        repo.git(&["checkout", "-q", "child"]);
        repo.git(&["merge", "-q", "-m", "update", "main"]);
        let head = repo.head();

        set_pr_revs(&f, &base, &head, 3, &[]);
        set_compares(&f, &repo.compare_map(&base, &since, &head));
        let stack_merge = api
            .call("desktop-personal", None, Some(since_req(&f, &head, &since)))
            .await
            .unwrap();
        assert_eq!(stack_merge["state"], "ok", "{stack_merge}");
        assert_eq!(stack_merge["rewritten"], true);
        assert_eq!(stack_merge["truncated"], false);
        assert_eq!(stack_merge["total"], 0, "{stack_merge}");
        assert_eq!(stack_merge["files"], json!([]));

        let repo2 = GitRepo::new();
        repo2.put("fix.rs", &lines(20, "f"));
        repo2.put("feat.rs", &lines(20, "g"));
        repo2.commit("init");
        repo2.git(&["checkout", "-qb", "pr"]);
        repo2.put("fix.rs", &replace_line(&lines(20, "f"), 5, "FIXED"));
        let fix_commit = repo2.commit("fix");
        repo2.put("feat.rs", &replace_line(&lines(20, "g"), 5, "FEAT"));
        let since2 = repo2.commit("feat");
        repo2.git(&["checkout", "-q", "main"]);
        repo2.put("main_other.rs", "m\n");
        repo2.commit("main-move");
        repo2.git(&["cherry-pick", &fix_commit]);
        let base2 = repo2.head();
        repo2.git(&["checkout", "-q", "pr"]);
        repo2.git(&["merge", "-q", "-m", "sync", "main"]);
        let head2 = repo2.head();

        set_pr_revs(&f, &base2, &head2, 3, &[]);
        set_compares(&f, &repo2.compare_map(&base2, &since2, &head2));
        let cherry_merge = api
            .call(
                "desktop-personal",
                None,
                Some(since_req(&f, &head2, &since2)),
            )
            .await
            .unwrap();
        assert_eq!(cherry_merge["state"], "ok", "{cherry_merge}");
        assert_eq!(cherry_merge["rewritten"], true);
        assert_eq!(cherry_merge["truncated"], false);
        assert_eq!(cherry_merge["total"], 0, "{cherry_merge}");
        assert_eq!(cherry_merge["files"], json!([]));
    });
}

#[test]
fn since_read_merge_real_revert_rename_and_restored_deletion_stay_absent() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let repo = GitRepo::new();
        repo.put("a.rs", &lines(20, "a"));
        repo.put("b.rs", &lines(20, "b"));
        repo.commit("init");
        repo.git(&["checkout", "-qb", "pr"]);
        repo.put("a.rs", &replace_line(&lines(20, "a"), 5, "PR_A"));
        repo.put("b.rs", &replace_line(&lines(20, "b"), 5, "PR_B"));
        let since = repo.commit("pr");
        repo.git(&["checkout", "-q", "main"]);
        repo.put("m.rs", "main\n");
        let base = repo.commit("main");
        repo.git(&["checkout", "-q", "pr"]);
        repo.git(&["merge", "-q", "--no-commit", "main"]);
        repo.put("b.rs", &lines(20, "b"));
        let head = repo.commit("merge-revert-b");

        set_pr_revs(&f, &base, &head, 2, &[]);
        set_compares(&f, &repo.compare_map(&base, &since, &head));
        let reverted = api
            .call("desktop-personal", None, Some(since_req(&f, &head, &since)))
            .await
            .unwrap();
        assert_eq!(reverted["state"], "ok", "{reverted}");
        assert_eq!(reverted["rewritten"], true);
        assert_eq!(reverted["total"], 1, "{reverted}");
        assert_eq!(reverted["files"][0]["path"], "b.rs");
        assert_eq!(reverted["files"][0]["status"], "absent");

        let repo2 = GitRepo::new();
        repo2.put("old.rs", &lines(30, "l"));
        repo2.commit("init");
        repo2.git(&["checkout", "-qb", "pr"]);
        repo2.put("old.rs", &replace_line(&lines(30, "l"), 10, "PR"));
        let since2 = repo2.commit("pr");
        repo2.git(&["checkout", "-q", "main"]);
        repo2.git(&["mv", "old.rs", "new.rs"]);
        let base2 = repo2.commit("rename");
        repo2.git(&["checkout", "-q", "pr"]);
        repo2.git(&["merge", "-q", "-m", "merge-rename", "main"]);
        let head2 = repo2.head();

        set_pr_revs(&f, &base2, &head2, 2, &[]);
        set_compares(&f, &repo2.compare_map(&base2, &since2, &head2));
        let renamed = api
            .call(
                "desktop-personal",
                None,
                Some(since_req(&f, &head2, &since2)),
            )
            .await
            .unwrap();
        assert_eq!(renamed["state"], "ok", "{renamed}");
        assert_eq!(renamed["rewritten"], true);
        let statuses: Vec<(&str, &str)> = renamed["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| (r["path"].as_str().unwrap(), r["status"].as_str().unwrap()))
            .collect();
        assert_eq!(statuses, vec![("new.rs", "modified"), ("old.rs", "absent")]);

        let repo3 = GitRepo::new();
        repo3.put("a.rs", &lines(10, "a"));
        repo3.put("d.rs", &lines(10, "d"));
        repo3.commit("init");
        repo3.git(&["checkout", "-qb", "pr"]);
        repo3.put("a.rs", &replace_line(&lines(10, "a"), 2, "PR"));
        repo3.git(&["rm", "-q", "d.rs"]);
        let since3 = repo3.commit("delete-d");
        repo3.git(&["checkout", "-q", "main"]);
        repo3.put("m.rs", "main\n");
        let base3 = repo3.commit("main");
        repo3.git(&["checkout", "-q", "pr"]);
        repo3.git(&["merge", "-q", "--no-commit", "main"]);
        repo3.put("d.rs", &lines(10, "d"));
        let head3 = repo3.commit("restore-d");

        set_pr_revs(&f, &base3, &head3, 2, &[]);
        set_compares(&f, &repo3.compare_map(&base3, &since3, &head3));
        let restored = api
            .call(
                "desktop-personal",
                None,
                Some(since_req(&f, &head3, &since3)),
            )
            .await
            .unwrap();
        assert_eq!(restored["state"], "ok", "{restored}");
        assert_eq!(restored["rewritten"], true);
        assert_eq!(restored["total"], 1, "{restored}");
        assert_eq!(restored["files"][0]["path"], "d.rs");
        assert_eq!(restored["files"][0]["status"], "absent");
    });
}

#[test]
fn since_read_capped_probe_marks_truncated_on_every_page_when_absent_remains() {
    run(async {
        let (f, _l, _e, api) = setup().await;
        let repo = GitRepo::new();
        repo.put("p.rs", &lines(20, "p"));
        repo.put("q.rs", &lines(20, "q"));
        repo.commit("init");
        repo.git(&["checkout", "-qb", "parent"]);
        repo.put("p.rs", &replace_line(&lines(20, "p"), 5, "PARENT"));
        repo.put("pnew.rs", "x\n");
        repo.commit("parent");
        repo.git(&["checkout", "-qb", "child"]);
        repo.put("q.rs", &replace_line(&lines(20, "q"), 5, "CHILD"));
        for i in 0..21 {
            repo.put(&format!("c/{i:02}.rs"), &format!("c{i}\n"));
        }
        let since = repo.commit("child");
        repo.git(&["checkout", "-q", "main"]);
        repo.git(&["merge", "-q", "--squash", "parent"]);
        for i in 0..310 {
            repo.put(&format!("a/{i:03}.rs"), &format!("base{i}\n"));
        }
        let base = repo.commit("busy-main");
        repo.git(&["checkout", "-q", "child"]);
        repo.git(&["rebase", "-q", "--onto", "main", "parent"]);
        for i in 0..21 {
            repo.put(&format!("c/{i:02}.rs"), &format!("c{i}-next\n"));
        }
        let head = repo.commit("child-edit");

        set_pr_revs(&f, &base, &head, 2, &[&since]);
        set_compares(&f, &repo.compare_map(&base, &since, &head));

        let p1 = api
            .call("desktop-personal", None, Some(since_req(&f, &head, &since)))
            .await
            .unwrap();
        assert_eq!(p1["state"], "ok", "{p1}");
        assert_eq!(p1["rewritten"], true);
        assert_eq!(p1["total"], 23, "{p1}");
        assert_eq!(p1["more"], true);
        assert_eq!(p1["truncated"], true, "{p1}");

        let mut req_p2 = since_req(&f, &head, &since);
        req_p2["files"] = json!(2);
        let p2 = api
            .call("desktop-personal", None, Some(req_p2))
            .await
            .unwrap();
        assert_eq!(p2["state"], "ok", "{p2}");
        assert_eq!(p2["more"], false);
        assert_eq!(p2["truncated"], true, "{p2}");
    });
}
