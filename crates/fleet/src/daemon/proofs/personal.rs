//! On-demand reads for the owner's PRs, including work with no mission binding.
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

const DETAIL: &str = "query Personal($owner:String!,$name:String!,$number:Int!) {
  viewer { login }
  repository(owner:$owner,name:$name) {
    id nameWithOwner visibility pullRequest(number:$number) {
      id isDraft number state body headRefOid baseRefOid headRefName baseRefName changedFiles
      headRepository { nameWithOwner } author { login }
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
            if !name.is_string() || !status.is_string() {
                partial = true;
                continue;
            }
            items.push(json!({"name":name,"status":status,"url":url}));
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
        rows.push(json!({"author":row["author"]["login"],"at":row["createdAt"],"text":text,"url":row["url"]}));
    }
    json!({"items":rows,"partial":partial || !connection["nodes"].is_array()})
}

fn detail(pr: &Value, remote: &Remote) -> Value {
    let reviews = &pr["reviewThreads"];
    let mut threads = Vec::new();
    let mut partial = reviews["pageInfo"]["hasNextPage"] != false || !reviews["nodes"].is_array();
    for thread in reviews["nodes"].as_array().into_iter().flatten() {
        if !thread["path"].is_string() {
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
    json!({"body":remote.body,"author":remote.viewer,"branch":remote.branch,"baseBranch":pr["baseRefName"],
        "changed":pr["changedFiles"],"checks":checks(pr,&remote.head),"comments":comments(&pr["comments"],"hasPreviousPage"),
        "threads":threads,"partial":partial})
}

fn files(rows: &[Value]) -> Option<Vec<Value>> {
    rows.iter()
        .take(20)
        .map(|row| {
            let patch = row["patch"]
                .as_str()
                .map(|p| p.chars().take(4000).collect::<String>());
            Some(
                json!({"path":row["filename"].as_str()?,"status":row["status"].as_str()?,
            "partial":patch.is_none() || patch.as_deref()!=row["patch"].as_str(),"patch":patch}),
            )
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
        let read = if r.files.is_some() {
            self.viewer_pull(&k, github::READ, None).await
        } else if r.demo == Some(true) {
            self.viewer_pull(&k, DEMO, None).await
        } else {
            // Bound gh output before the command buffer. The extra character
            // lets comments() distinguish a full body from an excerpt.
            self.viewer_pull(&k, DETAIL, Some(
                "(.data.repository.pullRequest | (.comments.nodes[]?.body, .reviewThreads.nodes[]?.comments.nodes[]?.body)) |= .[:751]"
            )).await
        };
        let Some((remote, pr)) = read else {
            return Ok(state("unavailable"));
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
            let Some((after, _)) = self.viewer_pull(&k, github::READ, None).await else {
                return Ok(state("unavailable"));
            };
            if remote.head != after.head || remote.base != after.base || remote.pull != after.pull {
                return Ok(state("changed"));
            }
            out["files"] = Value::Array(list);
        } else if r.demo == Some(true) {
            let (url, availability) = preview(&pr, &remote.head);
            out["demo"] = json!(url);
            out["availability"] = json!(availability);
        } else {
            out["detail"] = detail(&pr, &remote);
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
            "nodes": [{"body":"😀".repeat(751)}],
            "pageInfo":{"hasPreviousPage":false}
        });
        let result = comments(&page, "hasPreviousPage");
        assert_eq!(result["partial"], true);
        assert_eq!(result["items"][0]["text"], "😀".repeat(750));
        page["nodes"][0]["body"] = json!("Short");
        assert_eq!(comments(&page, "hasPreviousPage")["partial"], false);
        page["pageInfo"]["hasPreviousPage"] = json!(true);
        assert_eq!(comments(&page, "hasPreviousPage")["partial"], true);
    }
}
