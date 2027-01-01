//! On-demand reads for the owner's PRs and open colleague PRs where the owner is
//! directly requested as reviewer. No writes, no background polling, no model use.
use super::github::{ReadPull, ReadablePull};
use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    repo: String,
    number: i64,
    epoch: String,
    head: String,
    files: Option<usize>,
    demo: Option<bool>,
    base: Option<String>,
}

const MAX_BODY_CHARS: usize = 65_536;

const PERSONAL_READ: &str = "query PersonalHead($owner:String!,$name:String!,$number:Int!) {
  viewer { login }
  repository(owner:$owner,name:$name) {
    id nameWithOwner visibility pullRequest(number:$number) {
      id isDraft number state headRefOid baseRefOid headRefName
      headRepository { nameWithOwner } author { login }
      reviewRequests(first:50) {
        pageInfo { hasNextPage }
        nodes { requestedReviewer { __typename ... on User { login } } }
      }
    }
  }
}";

const DETAIL: &str = "query Personal($owner:String!,$name:String!,$number:Int!) {
  viewer { login }
  repository(owner:$owner,name:$name) {
    id nameWithOwner visibility pullRequest(number:$number) {
      id isDraft number state body headRefOid baseRefOid headRefName baseRefName changedFiles
      headRepository { nameWithOwner } author { login }
      reviewRequests(first:50) {
        pageInfo { hasNextPage }
        nodes { requestedReviewer { __typename ... on User { login } } }
      }
      comments(last:20) { pageInfo { hasPreviousPage } nodes { author { login } createdAt body url } }
      reviewThreads(first:20) {
        pageInfo { hasNextPage }
        nodes { path line originalLine isResolved isOutdated comments(first:5) {
          pageInfo { hasNextPage } nodes { author { login } createdAt body url }
        }}
      }
      commits(last:1) { nodes { commit {
        oid
        statusCheckRollup { state contexts(first:50) {
          pageInfo { hasNextPage }
          nodes {
            ... on CheckRun { name status conclusion detailsUrl }
            ... on StatusContext { context state targetUrl }
          }
        }}
      }}}
    }
  }
}";
const DEMO: &str = "query Preview($owner:String!,$name:String!,$number:Int!) {
  viewer { login }
  repository(owner:$owner,name:$name) {
    id nameWithOwner visibility pullRequest(number:$number) {
      id isDraft number state body headRefOid baseRefOid headRefName
      headRepository { nameWithOwner } author { login }
      commits(last:1) { nodes { commit {
        oid deployments(last:1,environments:[\"preview\",\"Preview\",\"demo\",\"Demo\"]) {
          nodes { commitOid state latestStatus { state environmentUrl } }
        }
      }}}
    }
  }
}";

fn https_url(v: &Value) -> Value {
    match v
        .as_str()
        .filter(|u| u.starts_with("https://") && bounded(u, 2048))
    {
        Some(url) => Value::String(url.to_owned()),
        None => Value::Null,
    }
}

fn preview<'a>(pr: &'a Value, head: &str) -> (Option<&'a str>, Option<&'static str>) {
    let commit = &pr["commits"]["nodes"][0]["commit"];
    let dep = &commit["deployments"]["nodes"][0];
    let last = &dep["latestStatus"];
    if commit["oid"] != head || dep["commitOid"] != head {
        return (None, None);
    }
    let status = match dep["state"].as_str() {
        Some("ACTIVE") if last["state"] == "SUCCESS" => {
            let url = last["environmentUrl"]
                .as_str()
                .filter(|u| u.starts_with("https://") && bounded(u, 2048));
            return (url, None);
        }
        Some("PENDING" | "QUEUED" | "WAITING" | "IN_PROGRESS") => Some("pending"),
        Some("FAILURE" | "ERROR") => Some("failed"),
        Some("INACTIVE" | "ABANDONED" | "DESTROYED") => Some("inactive"),
        _ => None,
    };
    (None, status)
}

fn checks(pr: &Value, head: &str) -> Value {
    let commit = &pr["commits"]["nodes"][0]["commit"];
    let roll = &commit["statusCheckRollup"];
    if commit["oid"] == head && commit.get("statusCheckRollup") == Some(&Value::Null) {
        return json!({"summary":null,"items":[],"partial":false});
    }
    let contexts = &roll["contexts"];
    let mut partial = contexts["pageInfo"]["hasNextPage"] != false;
    let mut items = Vec::new();
    if commit["oid"] == head
        && let Some(nodes) = contexts["nodes"].as_array()
    {
        for node in nodes {
            let (name, status, url) = if node["name"].is_string() {
                (
                    &node["name"],
                    if node["conclusion"].is_string() {
                        &node["conclusion"]
                    } else {
                        &node["status"]
                    },
                    &node["detailsUrl"],
                )
            } else {
                (&node["context"], &node["state"], &node["targetUrl"])
            };
            if !name.as_str().is_some_and(|s| bounded(s, 1024))
                || !status.as_str().is_some_and(|s| bounded(s, 128))
            {
                partial = true;
                continue;
            }
            items.push(json!({"name":name,"status":status,"url":https_url(url)}));
        }
    } else {
        partial = true;
    }
    let summary = (!partial && !items.is_empty()).then_some(&roll["state"]);
    json!({"summary":summary,"items":items,"partial":partial})
}

fn comments(connection: &Value, flag: &str) -> Value {
    let mut partial = connection["pageInfo"][flag] != false;
    let mut rows = Vec::new();
    for row in connection["nodes"].as_array().into_iter().flatten() {
        let Some(body) = row["body"].as_str() else {
            partial = true;
            continue;
        };
        let text: String = body.chars().take(750).collect();
        partial |= text != body;
        rows.push(json!({"author":row["author"]["login"],"at":row["createdAt"],"text":text,"url":https_url(&row["url"])}));
    }
    json!({"items":rows,"partial":partial || !connection["nodes"].is_array()})
}

fn detail(pr: &Value, remote: &ReadablePull) -> Option<Value> {
    let raw_body = remote.body.as_deref()?;
    let body: String = raw_body.chars().take(MAX_BODY_CHARS).collect();
    let reviews = &pr["reviewThreads"];
    let mut threads = Vec::new();
    let mut partial = body != raw_body
        || reviews["pageInfo"]["hasNextPage"] != false
        || !reviews["nodes"].is_array();
    for thread in reviews["nodes"].as_array().into_iter().flatten() {
        if !thread["path"].as_str().is_some_and(|s| bounded(s, 1024)) {
            partial = true;
            continue;
        }
        let discussion = comments(&thread["comments"], "hasNextPage");
        partial |= discussion["partial"] == true;
        threads.push(
            json!({"path":thread["path"],"line":thread["line"],"originalLine":thread["originalLine"],"resolved":thread["isResolved"],
            "outdated":thread["isOutdated"],"discussion":discussion}),
        );
    }
    Some(
        json!({"body":body,"author":remote.author,"branch":remote.branch,"baseBranch":pr["baseRefName"],
        "changed":pr["changedFiles"],"checks":checks(pr,&remote.head),"comments":comments(&pr["comments"],"hasPreviousPage"),
        "threads":threads,"partial":partial}),
    )
}

fn files(rows: &[Value]) -> Option<Vec<Value>> {
    rows.iter()
        .take(20)
        .map(|row| {
            let path = row["filename"].as_str().filter(|s| bounded(s, 1024))?;
            let status = row["status"].as_str().filter(|s| bounded(s, 64))?;
            let patch = row["patch"]
                .as_str()
                .map(|p| p.chars().take(4000).collect::<String>());
            Some(json!({"path":path,"status":status,
            "partial":patch.is_none() || patch.as_deref()!=row["patch"].as_str(),"patch":patch}))
        })
        .collect()
}

impl Proofs {
    pub(super) async fn personal(&self, input: Value) -> CallResult<Value> {
        let mut r: Read = serde_json::from_value(input).map_err(|_| invalid())?;
        r.repo.make_ascii_lowercase();
        let url = format!("https://github.com/{}/pull/{}", r.repo, r.number);
        if r.epoch != self.db.journal_epoch()?
            || !sha(&r.head)
            || pr_ref(&url) != Some((r.number, Some(r.repo.clone())))
            || r.repo.split('/').any(|p| matches!(p, "." | ".."))
            || r.files.is_some_and(|p| !(1..=150).contains(&p))
            || (r.demo.is_some() && r.files.is_some())
        {
            return Err(invalid());
        }
        let k = Pull {
            issue: String::new(),
            repo: r.repo,
            number: r.number,
        };
        if r.demo == Some(true) {
            // Demo lookup stays strictly owner-only through `viewer_pull`.
            let Some((remote, pr)) = self.viewer_pull(&k, DEMO, None).await else {
                return Ok(state("unavailable"));
            };
            if r.head != remote.head || r.base.as_ref().is_some_and(|b| b != &remote.base) {
                return Ok(state("changed"));
            }
            let (url, availability) = preview(&pr, &remote.head);
            let mut out = state("ok");
            out["demo"] = json!(url);
            out["availability"] = json!(availability);
            out["at"] = json!(iso_string(now_ms()));
            out["head"] = json!(remote.head);
            out["base"] = json!(remote.base);
            return Ok(out);
        }
        let read = if r.files.is_some() {
            self.readable_pull(&k, PERSONAL_READ, None).await
        } else {
            // Bound gh output before the command buffer. The extra character
            // lets comments() and detail() distinguish full text from excerpts.
            self.readable_pull(
                &k,
                DETAIL,
                Some(
                    "(.data.repository.pullRequest | (.comments.nodes[]?.body, .reviewThreads.nodes[]?.comments.nodes[]?.body) | strings) |= .[:751] | (.data.repository.pullRequest.body | strings) |= .[:65537]",
                ),
            )
            .await
        };
        let (remote, pr) = match read {
            ReadPull::Allowed(remote, pr) => (remote, pr),
            ReadPull::Refused => return Ok(state("refused")),
            ReadPull::Unavailable => return Ok(state("unavailable")),
        };
        if r.head != remote.head || r.base.as_ref().is_some_and(|b| b != &remote.base) {
            return Ok(state("changed"));
        }
        let mut out = state("ok");
        if let Some(page) = r.files {
            if r.base.is_none() {
                return Err(invalid());
            }
            let path = format!(
                "repos/{}/pulls/{}/files?per_page=20&page={page}",
                k.repo, k.number
            );
            let Some(data) = self
                .filtered_api(
                    &path,
                    "GET",
                    None,
                    Some("map({filename, status, patch: (.patch[:4001])})"),
                )
                .await
            else {
                return Ok(state("unavailable"));
            };
            let Some(list) = data.as_array().and_then(|rows| files(rows)) else {
                return Ok(state("unavailable"));
            };
            let after = match self.readable_pull(&k, PERSONAL_READ, None).await {
                ReadPull::Allowed(after, _) => after,
                ReadPull::Refused => return Ok(state("refused")),
                ReadPull::Unavailable => return Ok(state("unavailable")),
            };
            if remote.head != after.head || remote.base != after.base || remote.pull != after.pull {
                return Ok(state("changed"));
            }
            out["files"] = Value::Array(list);
        } else {
            let Some(body) = detail(&pr, &remote) else {
                return Ok(state("unavailable"));
            };
            out["detail"] = body;
        }
        out["at"] = json!(iso_string(now_ms()));
        out["head"] = json!(remote.head);
        out["base"] = json!(remote.base);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn incomplete_ci_never_implies_all_checks_passed() {
        let mut pr = json!({"commits":{"nodes":[{"commit":{"oid":"a","statusCheckRollup":{
            "state":"SUCCESS","contexts":{"nodes":[{"name":"tests","status":"COMPLETED","conclusion":"SUCCESS"}],"pageInfo":{"hasNextPage":true}}
        }}}]}});
        assert_eq!(checks(&pr, "a")["partial"], true);
        assert!(checks(&pr, "a")["summary"].is_null());
        pr["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]["pageInfo"]["hasNextPage"] =
            json!(false);
        assert_eq!(checks(&pr, "a")["summary"], "SUCCESS");
        assert!(checks(&pr, "b")["summary"].is_null());
    }

    #[test]
    fn null_rollup_is_complete_only_for_the_requested_commit() {
        let pr = json!({"commits":{"nodes":[{"commit":{"oid":"a","statusCheckRollup":null}}]}});
        assert_eq!(
            checks(&pr, "a"),
            json!({"summary":null,"partial":false,"items":[]})
        );
        assert_eq!(checks(&pr, "b")["partial"], true);
    }

    #[test]
    fn preview_requires_a_successful_deployment_of_the_same_commit() {
        let mut pr = json!({"commits":{"nodes":[{"commit":{"oid":"a","deployments":{"nodes":[{"commitOid":"a","state":"ACTIVE","latestStatus":{"state":"SUCCESS","environmentUrl":"https://demo.example.org"}}]}}}]}});
        assert_eq!(preview(&pr, "a"), (Some("https://demo.example.org"), None));
        assert_eq!(preview(&pr, "b"), (None, None));
        let deployment = |p: &mut Value, key: &str, value: &str| {
            p["commits"]["nodes"][0]["commit"]["deployments"]["nodes"][0][key] = json!(value);
        };
        deployment(&mut pr, "commitOid", "b");
        assert_eq!(preview(&pr, "a"), (None, None));
        deployment(&mut pr, "commitOid", "a");
        deployment(&mut pr, "state", "INACTIVE");
        assert_eq!(preview(&pr, "a"), (None, Some("inactive")));
        deployment(&mut pr, "state", "IN_PROGRESS");
        assert_eq!(preview(&pr, "a"), (None, Some("pending")));
    }

    #[test]
    fn comment_limits_mark_incomplete_pages_and_preserve_unicode() {
        let mut page = json!({
            "nodes": [{"body":"😀".repeat(751),"url":"https://github.com/o/r/pull/1#issuecomment-1"}],
            "pageInfo":{"hasPreviousPage":false}
        });
        let result = comments(&page, "hasPreviousPage");
        assert_eq!(result["partial"], true);
        assert_eq!(result["items"][0]["text"], "😀".repeat(750));
        assert_eq!(
            result["items"][0]["url"],
            "https://github.com/o/r/pull/1#issuecomment-1"
        );
        page["nodes"][0]["body"] = json!("Short");
        page["nodes"][0]["url"] = json!("javascript:alert(1)");
        let filtered = comments(&page, "hasPreviousPage");
        assert_eq!(filtered["partial"], false);
        assert!(filtered["items"][0]["url"].is_null());
        page["pageInfo"]["hasPreviousPage"] = json!(true);
        assert_eq!(comments(&page, "hasPreviousPage")["partial"], true);
    }

    #[test]
    fn check_urls_keep_only_bounded_https_addresses() {
        let pr = json!({"commits":{"nodes":[{"commit":{"oid":"a","statusCheckRollup":{
            "state":"SUCCESS","contexts":{"pageInfo":{"hasNextPage":false},"nodes":[
                {"name":"ok","status":"COMPLETED","conclusion":"SUCCESS","detailsUrl":"https://ci.example.org/1"},
                {"name":"http","status":"COMPLETED","conclusion":"SUCCESS","detailsUrl":"http://ci.example.org/2"},
                {"context":"js","state":"SUCCESS","targetUrl":"javascript:alert(1)"},
                {"name":"long","status":"COMPLETED","conclusion":"SUCCESS","detailsUrl":format!("https://ci.example.org/{}", "a".repeat(2048))}
            ]}
        }}}]}});
        let out = checks(&pr, "a");
        assert_eq!(out["items"][0]["url"], "https://ci.example.org/1");
        assert!(out["items"][1]["url"].is_null());
        assert!(out["items"][2]["url"].is_null());
        assert!(out["items"][3]["url"].is_null());
    }
}
