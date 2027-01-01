//! On-demand diff of a pull request since the commit the owner last read.
//! Read-only, no database writes, no polling, and strictly scoped to the PR's repository.
use super::github::{ReadPull, classify_readable_pull};
use super::personal::{PERSONAL_READ, cut_bytes};
use super::*;
use crate::harness::run::READ_COMMAND_BYTES;
use std::collections::{HashMap, HashSet};
use tokio::time::Instant;

const PAGE_SIZE: usize = 20;
const MAX_COMPARE_FILES: usize = 300;
const MAX_COMPARE_BYTES: usize = 8 * 1024 * 1024;
const MAX_PATCH_CHARS: usize = 4000;
const MAX_PATH_BYTES: usize = 1024;
const MAX_STATUS_BYTES: usize = 64;
const MAX_FORCE_PUSH_EVENTS: usize = 20;
const MAX_ANCESTRY_COMPARES: usize = 5;

const SINCE_READ: &str =
    "query PersonalSince($owner:String!,$name:String!,$number:Int!,$since:GitObjectID!) {
  viewer { login }
  repository(owner:$owner,name:$name) {
    id nameWithOwner visibility
    sinceCommit: object(oid:$since) { ... on Commit { oid } }
    pullRequest(number:$number) {
      id isDraft number state headRefOid baseRefOid headRefName
      headRepository { nameWithOwner } author { login }
      commits { totalCount }
      timelineItems(last:20, itemTypes:[HEAD_REF_FORCE_PUSHED_EVENT]) {
        nodes { ... on HeadRefForcePushedEvent { beforeCommit { oid } } }
      }
      reviewRequests(first:50) {
        pageInfo { hasNextPage }
        nodes { requestedReviewer { __typename ... on User { login } } }
      }
    }
  }
}";

const BASE_COMPARE_FILTER: &str = "{ahead_by,merge_base_sha:(.merge_base_commit.sha // null),files_count:((.files // []) | length),files:((.files // [])[:300] | map({filename,previous_filename,status,sha,additions,deletions,patch:(if (.patch | type) == \"string\" then .patch[:4001] else null end)}))}";

const ANCESTRY_COMPARE_FILTER: &str =
    "{status,behind_by,merge_base_sha:(.merge_base_commit.sha // null)}";

enum CompareReply {
    Ok(Value),
    NotFound,
    Unavailable,
}

#[derive(Clone, Debug)]
struct CompareFile {
    filename: String,
    previous_filename: Option<String>,
    status: String,
    sha: Option<String>,
    additions: Option<u64>,
    deletions: Option<u64>,
    patch: Option<String>,
    patch_cut: bool,
}

impl CompareFile {
    fn from_value(row: &Value) -> Option<Self> {
        let filename = row["filename"].as_str()?.to_owned();
        let status = row["status"].as_str()?.to_owned();
        let previous_filename = row["previous_filename"].as_str().map(str::to_owned);
        let sha = row["sha"]
            .as_str()
            .filter(|s| strict_sha(s))
            .map(str::to_owned);
        let additions = row["additions"].as_u64();
        let deletions = row["deletions"].as_u64();
        let raw_patch = row["patch"].as_str();
        let patch = raw_patch.map(|p| p.chars().take(MAX_PATCH_CHARS).collect::<String>());
        let patch_cut = patch.as_deref() != raw_patch;
        Some(Self {
            filename,
            previous_filename,
            status,
            sha,
            additions,
            deletions,
            patch,
            patch_cut,
        })
    }

    fn to_json(&self, own: bool) -> Value {
        let (path, path_cut) = bound_field(&self.filename, MAX_PATH_BYTES, own);
        let (status, status_cut) = bound_field(&self.status, MAX_STATUS_BYTES, own);
        let (previous_path, prev_cut) = match self.previous_filename.as_deref() {
            Some(prev) => {
                let (cut, trimmed) = bound_field(prev, MAX_PATH_BYTES, own);
                (Some(cut), trimmed)
            }
            None => (None, false),
        };
        let partial = path_cut || prev_cut || status_cut || self.patch.is_none() || self.patch_cut;
        let mut obj = json!({
            "path": path,
            "status": status,
            "partial": partial,
            "patch": self.patch,
        });
        if let Some(prev) = previous_path {
            obj["previousPath"] = json!(prev);
        }
        obj
    }
}

/// Strictly validates a 40-character lowercase hexadecimal Git SHA.
pub(super) fn strict_sha(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn bound_field(raw: &str, max: usize, own: bool) -> (&str, bool) {
    if own {
        (raw, false)
    } else {
        cut_bytes(raw, max)
    }
}

fn probe_compare_filter(start: usize, end: usize) -> String {
    format!(
        "{{status,ahead_by,behind_by,total_commits,merge_base_sha:(.merge_base_commit.sha // null),commits:((.commits // [])[:250] | map({{sha,parents:((.parents // []) | map(.sha))}})),files_count:((.files // []) | length),blobs:((.files // [])[:300] | map({{filename,previous_filename,status,sha}})),files:((.files // [])[:300][{start}:{end}] | map({{filename,previous_filename,status,sha,additions,deletions,patch:(if (.patch | type) == \"string\" then .patch[:4001] else null end)}}))}}"
    )
}

fn is_not_found(err: &str) -> bool {
    err.contains("HTTP 404") || err.contains("(404)")
}

fn merge_base_sha(cmp: &Value) -> Option<&str> {
    cmp["merge_base_sha"].as_str().filter(|s| strict_sha(s))
}

fn commit_parents_len(commit: &Value) -> Option<usize> {
    commit["parents"].as_array().map(Vec::len)
}

fn is_ancestor(cmp: &Value, since: &str) -> bool {
    match cmp["status"].as_str() {
        Some("identical") => true,
        Some("ahead") => cmp["behind_by"].as_u64() == Some(0) && merge_base_sha(cmp) == Some(since),
        _ => false,
    }
}

fn is_direct(cmp: &Value, since: &str, base: &str, pr_commit_count: u64) -> bool {
    match cmp["status"].as_str() {
        Some("identical") => true,
        Some("ahead") => {
            if cmp["behind_by"].as_u64() != Some(0) || merge_base_sha(cmp) != Some(since) {
                return false;
            }
            let Some(commits) = cmp["commits"].as_array() else {
                return false;
            };
            let total = commits.len() as u64;
            if cmp["total_commits"].as_u64() != Some(total) || total >= pr_commit_count {
                return false;
            }
            commits.iter().all(|c| {
                commit_parents_len(c).is_some_and(|n| n <= 1) && c["sha"].as_str() != Some(base)
            })
        }
        _ => false,
    }
}

fn force_pushed_before_commits(pr: &Value) -> Option<Vec<String>> {
    let nodes = pr["timelineItems"]["nodes"].as_array()?;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for node in nodes.iter().rev() {
        if let Some(oid) = node["beforeCommit"]["oid"]
            .as_str()
            .filter(|s| strict_sha(s))
            && seen.insert(oid)
        {
            out.push(oid.to_owned());
            if out.len() >= MAX_FORCE_PUSH_EVENTS {
                break;
            }
        }
    }
    Some(out)
}

fn remaining_ms(deadline: Instant) -> Option<u64> {
    let left = deadline.checked_duration_since(Instant::now())?;
    let ms = left.as_millis();
    (ms > 0).then_some(ms.min(u64::MAX as u128) as u64)
}

fn hunk_header_tail(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("@@ -")?;
    let (coords, tail) = rest.split_once(" @@")?;
    let (old_part, new_part) = coords.split_once(" +")?;
    let valid_range = |part: &str| {
        let mut pieces = part.split(',');
        let first = pieces
            .next()
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        let second = match pieces.next() {
            None => true,
            Some(n) => !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()),
        };
        first && second && pieces.next().is_none()
    };
    (valid_range(old_part) && valid_range(new_part)).then_some(tail)
}

/// Strips hunk line coordinates while keeping the heading after `@@`.
fn normalize_patch(patch: &str) -> String {
    let mut out = String::with_capacity(patch.len());
    for (idx, line) in patch.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        if let Some(tail) = hunk_header_tail(line) {
            out.push_str("@@");
            out.push_str(tail);
        } else {
            out.push_str(line);
        }
    }
    out
}

fn same_file_change(old: &CompareFile, new: &CompareFile, same_base: bool) -> bool {
    if old.status != new.status || old.previous_filename != new.previous_filename {
        return false;
    }
    let patches_match = match (&old.patch, &new.patch) {
        (Some(a), Some(b)) if same_base => a == b,
        (Some(a), Some(b)) => normalize_patch(a) == normalize_patch(b),
        (None, None) => true,
        _ => false,
    };
    if !patches_match {
        return false;
    }
    let whole = old.patch.is_some() && !old.patch_cut && new.patch.is_some() && !new.patch_cut;
    if whole {
        return true;
    }
    old.sha.is_some()
        && old.sha == new.sha
        && old.additions == new.additions
        && old.deletions == new.deletions
}

fn parse_files(cmp: &Value) -> Option<(Vec<CompareFile>, usize)> {
    let rows = cmp["files"].as_array()?;
    let count = cmp["files_count"]
        .as_u64()
        .map_or(rows.len(), |n| n as usize);
    let parsed: Option<Vec<CompareFile>> = rows.iter().map(CompareFile::from_value).collect();
    Some((parsed?, count))
}

/// Blob summary extracted from `since...head` to tell unchanged files from truly absent ones.
struct ProbeBlobs<'a> {
    by_path: HashMap<&'a str, (bool, &'a str)>,
    renamed_from: HashSet<&'a str>,
    complete_from_since: bool,
    capped: bool,
}

impl<'a> ProbeBlobs<'a> {
    fn parse(cmp: &'a Value, since: &str) -> Self {
        let rows = cmp["blobs"].as_array();
        let by_path = rows
            .into_iter()
            .flatten()
            .filter_map(|row| {
                let name = row["filename"].as_str()?;
                let sha = row["sha"].as_str().filter(|s| strict_sha(s))?;
                let removed = row["status"].as_str() == Some("removed");
                Some((name, (removed, sha)))
            })
            .collect();
        let renamed_from = rows
            .into_iter()
            .flatten()
            .filter_map(|row| row["previous_filename"].as_str())
            .collect();
        let capped = cmp["files_count"]
            .as_u64()
            .is_none_or(|n| n as usize >= MAX_COMPARE_FILES);
        let complete_from_since = !capped && merge_base_sha(cmp) == Some(since);
        Self {
            by_path,
            renamed_from,
            complete_from_since,
            capped,
        }
    }

    /// Whether `file` from `base...since` is proved to keep the same blob at `head`.
    fn unchanged_at_head(&self, file: &CompareFile) -> bool {
        let path = file.filename.as_str();
        if let Some(&(head_removed, head_sha)) = self.by_path.get(path) {
            return head_removed == (file.status == "removed")
                && file.sha.as_deref() == Some(head_sha);
        }
        self.complete_from_since && !self.renamed_from.contains(path)
    }
}

fn diff_rewritten(
    old_files: &[CompareFile],
    new_files: &[CompareFile],
    head_blobs: &ProbeBlobs<'_>,
    same_base: bool,
    new_truncated: bool,
    own: bool,
) -> Vec<Value> {
    let old_by_path: HashMap<&str, &CompareFile> =
        old_files.iter().map(|f| (f.filename.as_str(), f)).collect();
    let mut consumed: HashSet<&str> = HashSet::new();
    let mut changed = Vec::new();
    for nf in new_files {
        if let Some(of) = old_by_path.get(nf.filename.as_str()) {
            consumed.insert(nf.filename.as_str());
            if !same_file_change(of, nf, same_base) {
                changed.push(nf.to_json(own));
            }
        } else {
            if let Some(prev) = nf.previous_filename.as_deref()
                && old_by_path.contains_key(prev)
            {
                consumed.insert(prev);
            }
            changed.push(nf.to_json(own));
        }
    }
    if !new_truncated {
        for of in old_files {
            if !consumed.contains(of.filename.as_str()) {
                if head_blobs.unchanged_at_head(of) {
                    continue;
                }
                let (path, path_cut) = bound_field(&of.filename, MAX_PATH_BYTES, own);
                changed.push(json!({
                    "path": path,
                    "status": "absent",
                    "partial": path_cut,
                    "patch": Value::Null,
                }));
            }
        }
    }
    changed
}

impl Proofs {
    async fn graphql_until(&self, body: Value, deadline: Instant) -> Option<Value> {
        let timeout_ms = remaining_ms(deadline)?;
        self.run_gh(
            "graphql",
            "POST",
            Some(body),
            None,
            timeout_ms,
            READ_COMMAND_BYTES,
        )
        .await
        .ok()
    }

    async fn compare_until(
        &self,
        path: &str,
        filter: &str,
        max_bytes: usize,
        deadline: Instant,
    ) -> CompareReply {
        let Some(timeout_ms) = remaining_ms(deadline) else {
            return CompareReply::Unavailable;
        };
        match self
            .run_gh(path, "GET", None, Some(filter), timeout_ms, max_bytes)
            .await
        {
            Ok(val) => CompareReply::Ok(val),
            Err(Some(err)) if is_not_found(&err) => CompareReply::NotFound,
            Err(_) => CompareReply::Unavailable,
        }
    }

    async fn belongs_to_former_head(
        &self,
        repo: &str,
        since: &str,
        former_heads: &[String],
        deadline: Instant,
    ) -> Result<bool, ()> {
        if former_heads.iter().any(|h| h == since) {
            return Ok(true);
        }
        for before in former_heads.iter().take(MAX_ANCESTRY_COMPARES) {
            let path = format!("repos/{repo}/compare/{since}...{before}");
            match self
                .compare_until(&path, ANCESTRY_COMPARE_FILTER, READ_COMMAND_BYTES, deadline)
                .await
            {
                CompareReply::Ok(val) if is_ancestor(&val, since) => return Ok(true),
                CompareReply::Ok(_) | CompareReply::NotFound => continue,
                CompareReply::Unavailable => return Err(()),
            }
        }
        Ok(false)
    }

    /// Reads the files changed between `since` and `head` on a readable pull request
    /// within one shared 30-second deadline.
    pub(super) async fn since_read(
        &self,
        k: &Pull,
        head: &str,
        base: Option<&str>,
        since: &str,
        page: usize,
    ) -> CallResult<Value> {
        if !strict_sha(head) || !strict_sha(since) || base.is_some_and(|b| !strict_sha(b)) {
            return Err(invalid());
        }
        let budget = self.since_deadline;
        let deadline = Instant::now() + budget;
        match tokio::time::timeout(
            budget,
            self.since_read_inner(k, head, base, since, page, deadline),
        )
        .await
        {
            Ok(result) => result,
            Err(_) => Ok(state("unavailable")),
        }
    }

    async fn since_read_inner(
        &self,
        k: &Pull,
        head: &str,
        base: Option<&str>,
        since: &str,
        page: usize,
        deadline: Instant,
    ) -> CallResult<Value> {
        let Some((owner, name)) = k.repo.split_once('/') else {
            return Ok(state("unavailable"));
        };
        let Some(reply) = self
            .graphql_until(
                json!({
                    "query": SINCE_READ,
                    "variables": {
                        "owner": owner,
                        "name": name,
                        "number": k.number,
                        "since": since,
                    }
                }),
                deadline,
            )
            .await
        else {
            return Ok(state("unavailable"));
        };
        let (remote, pr) = match classify_readable_pull(&reply, k, false) {
            ReadPull::Allowed(remote, pr) => (remote, pr),
            ReadPull::Refused => return Ok(state("refused")),
            ReadPull::Unavailable => return Ok(state("unavailable")),
        };
        if head != remote.head || base.is_some_and(|b| b != remote.base) {
            return Ok(state("changed"));
        }
        if since == remote.head {
            let mut out = state("ok");
            out["at"] = json!(iso_string(now_ms()));
            out["head"] = json!(remote.head);
            out["base"] = json!(remote.base);
            out["since"] = json!(since);
            out["rewritten"] = json!(false);
            out["total"] = json!(0);
            out["more"] = json!(false);
            out["truncated"] = json!(false);
            out["files"] = json!([]);
            return Ok(out);
        }
        let Some(pr_commit_count) = pr["commits"]["totalCount"].as_u64() else {
            return Ok(state("unavailable"));
        };
        let Some(former_heads) = force_pushed_before_commits(&pr) else {
            return Ok(state("unavailable"));
        };
        let since_present = reply["data"]["repository"]["sinceCommit"]["oid"]
            .as_str()
            .is_some_and(|oid| oid == since);
        if !since_present {
            return Ok(gone_reply(&remote.head, &remote.base, since));
        }

        let start = (page - 1) * PAGE_SIZE;
        let end = start + PAGE_SIZE;
        let probe_path = format!("repos/{}/compare/{since}...{}", k.repo, remote.head);
        let probe_filter = probe_compare_filter(start, end);
        let probe = match self
            .compare_until(&probe_path, &probe_filter, READ_COMMAND_BYTES, deadline)
            .await
        {
            CompareReply::Ok(val) => val,
            CompareReply::NotFound => return Ok(gone_reply(&remote.head, &remote.base, since)),
            CompareReply::Unavailable => return Ok(state("unavailable")),
        };

        let (rewritten, page_files, total, more, truncated) =
            if is_direct(&probe, since, &remote.base, pr_commit_count) {
                let Some((parsed, files_count)) = parse_files(&probe) else {
                    return Ok(state("unavailable"));
                };
                let list: Vec<Value> = parsed
                    .into_iter()
                    .take(PAGE_SIZE)
                    .map(|f| f.to_json(remote.own))
                    .collect();
                let truncated = files_count >= MAX_COMPARE_FILES;
                let total = files_count.min(MAX_COMPARE_FILES);
                let more = start + list.len() < total;
                (false, list, total, more, truncated)
            } else {
                if !is_ancestor(&probe, since) {
                    match self
                        .belongs_to_former_head(&k.repo, since, &former_heads, deadline)
                        .await
                    {
                        Ok(true) => {}
                        Ok(false) => return Ok(gone_reply(&remote.head, &remote.base, since)),
                        Err(()) => return Ok(state("unavailable")),
                    }
                }
                let old_path = format!("repos/{}/compare/{}...{since}", k.repo, remote.base);
                let old_cmp = match self
                    .compare_until(&old_path, BASE_COMPARE_FILTER, MAX_COMPARE_BYTES, deadline)
                    .await
                {
                    CompareReply::Ok(val) => val,
                    CompareReply::NotFound => {
                        return Ok(gone_reply(&remote.head, &remote.base, since));
                    }
                    CompareReply::Unavailable => return Ok(state("unavailable")),
                };
                match old_cmp["ahead_by"].as_u64() {
                    Some(0) => return Ok(gone_reply(&remote.head, &remote.base, since)),
                    Some(_) => {}
                    None => return Ok(state("unavailable")),
                }
                let new_path =
                    format!("repos/{}/compare/{}...{}", k.repo, remote.base, remote.head);
                let CompareReply::Ok(new_cmp) = self
                    .compare_until(&new_path, BASE_COMPARE_FILTER, MAX_COMPARE_BYTES, deadline)
                    .await
                else {
                    return Ok(state("unavailable"));
                };
                let (Some((old_files, old_count)), Some((new_files, new_count))) =
                    (parse_files(&old_cmp), parse_files(&new_cmp))
                else {
                    return Ok(state("unavailable"));
                };
                let old_truncated = old_count >= MAX_COMPARE_FILES;
                let new_truncated = new_count >= MAX_COMPARE_FILES;
                let same_base = merge_base_sha(&old_cmp)
                    .zip(merge_base_sha(&new_cmp))
                    .is_some_and(|(a, b)| a == b);
                let head_blobs = ProbeBlobs::parse(&probe, since);
                let all_changed = diff_rewritten(
                    &old_files,
                    &new_files,
                    &head_blobs,
                    same_base,
                    new_truncated,
                    remote.own,
                );
                let total = all_changed.len();
                let has_absent = all_changed.iter().any(|f| f["status"] == "absent");
                let list: Vec<Value> = all_changed
                    .into_iter()
                    .skip(start)
                    .take(PAGE_SIZE)
                    .collect();
                let more = start + list.len() < total;
                let truncated = old_truncated || new_truncated || (head_blobs.capped && has_absent);
                (true, list, total, more, truncated)
            };

        let Some(after_reply) = self
            .graphql_until(
                json!({
                    "query": PERSONAL_READ,
                    "variables": {
                        "owner": owner,
                        "name": name,
                        "number": k.number,
                    }
                }),
                deadline,
            )
            .await
        else {
            return Ok(state("unavailable"));
        };
        let after = match classify_readable_pull(&after_reply, k, false) {
            ReadPull::Allowed(after, _) => after,
            ReadPull::Refused => return Ok(state("refused")),
            ReadPull::Unavailable => return Ok(state("unavailable")),
        };
        if remote.head != after.head || remote.base != after.base || remote.pull != after.pull {
            return Ok(state("changed"));
        }

        let mut out = state("ok");
        out["at"] = json!(iso_string(now_ms()));
        out["head"] = json!(remote.head);
        out["base"] = json!(remote.base);
        out["since"] = json!(since);
        out["rewritten"] = json!(rewritten);
        out["total"] = json!(total);
        out["more"] = json!(more);
        out["truncated"] = json!(truncated);
        out["files"] = Value::Array(page_files);
        Ok(out)
    }
}

fn gone_reply(head: &str, base: &str, since: &str) -> Value {
    let mut out = state("gone");
    out["at"] = json!(iso_string(now_ms()));
    out["head"] = json!(head);
    out["base"] = json!(base);
    out["since"] = json!(since);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sha_of(ch: char) -> String {
        std::iter::repeat_n(ch, 40).collect()
    }

    fn make_file(name: &str, status: &str, patch: Option<&str>, blob: Option<&str>) -> CompareFile {
        CompareFile {
            filename: name.into(),
            previous_filename: None,
            status: status.into(),
            sha: blob.map(str::to_owned),
            additions: Some(1),
            deletions: Some(0),
            patch: patch.map(str::to_owned),
            patch_cut: false,
        }
    }

    #[test]
    fn strict_sha_accepts_only_lowercase_40_hex() {
        assert!(strict_sha(&sha_of('a')));
        assert!(strict_sha("0123456789abcdef0123456789abcdef01234567"));
        assert!(!strict_sha(&sha_of('A')));
        assert!(!strict_sha("abc123"));
        assert!(!strict_sha(&format!("other:{}", sha_of('a'))));
        assert!(!strict_sha(&format!("{}..{}", sha_of('a'), sha_of('b'))));
    }

    #[test]
    fn normalize_patch_ignores_hunk_coordinates_and_keeps_heading() {
        let a = "@@ -10,4 +10,5 @@ fn same()\n ctx\n-a\n+b\n+@@ -1,2 +1,2 @@";
        let b = "@@ -42,4 +47,5 @@ fn same()\n ctx\n-a\n+b\n+@@ -1,2 +1,2 @@";
        assert_eq!(normalize_patch(a), normalize_patch(b));
        let other_fn = "@@ -42,4 +47,5 @@ fn other()\n ctx\n-a\n+b\n+@@ -1,2 +1,2 @@";
        assert_ne!(normalize_patch(a), normalize_patch(other_fn));
        let c = "@@ -42,4 +47,5 @@ fn same()\n ctx\n-a\n+c\n+@@ -1,2 +1,2 @@";
        assert_ne!(normalize_patch(a), normalize_patch(c));
    }

    #[test]
    fn direct_detection_rejects_merges_truncation_divergence_and_base_ancestors() {
        let old = sha_of('1');
        let new = sha_of('2');
        let base = sha_of('0');
        let linear = json!({
            "status": "ahead",
            "behind_by": 0,
            "total_commits": 1,
            "merge_base_sha": old,
            "commits": [{ "sha": new, "parents": [old] }]
        });
        assert!(is_direct(&linear, &old, &base, 2));
        assert!(!is_direct(&linear, &old, &base, 1));

        let with_merge = json!({
            "status": "ahead",
            "behind_by": 0,
            "total_commits": 1,
            "merge_base_sha": old,
            "commits": [{ "sha": new, "parents": [old, base] }]
        });
        assert!(!is_direct(&with_merge, &old, &base, 2));

        let truncated_commits = json!({
            "status": "ahead",
            "behind_by": 0,
            "total_commits": 300,
            "merge_base_sha": old,
            "commits": [{ "sha": new, "parents": [old] }]
        });
        assert!(!is_direct(&truncated_commits, &old, &base, 400));

        let diverged = json!({
            "status": "diverged",
            "behind_by": 1,
            "total_commits": 1,
            "merge_base_sha": base,
            "commits": [{ "sha": new, "parents": [base] }]
        });
        assert!(!is_direct(&diverged, &old, &base, 2));

        let fast_forward_base = json!({
            "status": "ahead",
            "behind_by": 0,
            "total_commits": 1,
            "merge_base_sha": old,
            "commits": [{ "sha": base, "parents": [old] }]
        });
        assert!(!is_direct(&fast_forward_base, &old, &base, 2));
    }

    #[test]
    fn binary_without_sha_or_cut_patch_fails_safe_as_changed() {
        let a = make_file("img.png", "added", None, None);
        let b = make_file("img.png", "added", None, None);
        assert!(!same_file_change(&a, &b, true));

        let blob = sha_of('a');
        let c = make_file("img.png", "added", None, Some(&blob));
        let d = make_file("img.png", "added", None, Some(&blob));
        assert!(same_file_change(&c, &d, false));

        let mut cut_a = make_file(
            "big.rs",
            "modified",
            Some("same prefix"),
            Some(&sha_of('a')),
        );
        cut_a.patch_cut = true;
        let mut cut_b = make_file(
            "big.rs",
            "modified",
            Some("same prefix"),
            Some(&sha_of('b')),
        );
        cut_b.patch_cut = true;
        assert!(!same_file_change(&cut_a, &cut_b, false));
    }

    #[test]
    fn rewritten_diff_reports_absent_drops_same_blob_and_suppresses_when_truncated() {
        let blob = sha_of('a');
        let since = sha_of('1');
        let other_mb = sha_of('0');
        let old = vec![make_file(
            "gone.rs",
            "modified",
            Some("@@ -1 +1 @@\n-a\n+b"),
            Some(&blob),
        )];
        let new = Vec::new();
        let diverged_empty = json!({"merge_base_sha": other_mb, "files_count": 0, "blobs": []});
        let empty = ProbeBlobs::parse(&diverged_empty, &since);
        let complete = diff_rewritten(&old, &new, &empty, true, false, true);
        assert_eq!(complete.len(), 1);
        assert_eq!(complete[0]["status"], "absent");

        let with_same_blob = json!({
            "merge_base_sha": other_mb,
            "files_count": 1,
            "blobs": [{"filename": "gone.rs", "previous_filename": null, "status": "modified", "sha": blob}]
        });
        let same_blob = ProbeBlobs::parse(&with_same_blob, &since);
        assert!(diff_rewritten(&old, &new, &same_blob, true, false, true).is_empty());

        let from_since_unchanged = json!({"merge_base_sha": since, "files_count": 0, "blobs": []});
        let unchanged = ProbeBlobs::parse(&from_since_unchanged, &since);
        assert!(diff_rewritten(&old, &new, &unchanged, true, false, true).is_empty());

        let from_since_renamed = json!({
            "merge_base_sha": since,
            "files_count": 1,
            "blobs": [{"filename": "moved.rs", "previous_filename": "gone.rs", "status": "renamed", "sha": blob}]
        });
        let renamed = ProbeBlobs::parse(&from_since_renamed, &since);
        assert_eq!(
            diff_rewritten(&old, &new, &renamed, true, false, true).len(),
            1
        );

        let removed_old = vec![make_file("gone.rs", "removed", None, Some(&blob))];
        let readded_at_head = json!({
            "merge_base_sha": since,
            "files_count": 1,
            "blobs": [{"filename": "gone.rs", "previous_filename": null, "status": "added", "sha": blob}]
        });
        let restored = ProbeBlobs::parse(&readded_at_head, &since);
        assert_eq!(
            diff_rewritten(&removed_old, &new, &restored, true, false, true).len(),
            1
        );

        let truncated = diff_rewritten(&old, &new, &empty, true, true, true);
        assert!(truncated.is_empty());
    }

    #[test]
    fn force_pushed_before_commits_are_newest_first_unique_and_bounded_to_20() {
        let nodes: Vec<Value> = (0..25)
            .map(|i| json!({ "beforeCommit": { "oid": format!("{i:040x}") } }))
            .collect();
        let pr = json!({ "timelineItems": { "nodes": nodes } });
        let heads = force_pushed_before_commits(&pr).unwrap();
        assert_eq!(heads.len(), MAX_FORCE_PUSH_EVENTS);
        assert_eq!(heads[0], format!("{:040x}", 24));
        assert_eq!(heads[19], format!("{:040x}", 5));
    }

    #[test]
    fn remaining_ms_returns_none_at_or_past_deadline() {
        let now = Instant::now();
        assert!(remaining_ms(now).is_none());
        assert!(remaining_ms(now + Duration::from_secs(5)).is_some_and(|ms| ms > 0));
    }
}
