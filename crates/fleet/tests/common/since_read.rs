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
        assert_eq!(rewritten["files"][0]["status"], "reverted");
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
