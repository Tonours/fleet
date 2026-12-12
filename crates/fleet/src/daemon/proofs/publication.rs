use super::*;
use futures_util::future::join_all;
use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

const START: &str = "<!-- fleet:proofs:start -->";
const END: &str = "<!-- fleet:proofs:end -->";
const PREFIX: &str = "<!-- fleet:proofs:";

pub(super) fn canonical(s: &str) -> String {
    s.replace("\r\n", "\n")
}

pub(super) fn region(s: &str) -> Option<&str> {
    if s.matches(PREFIX).count() != 2 {
        return None;
    }
    let start = s.find(START)?;
    let end = s.find(END)?;
    (start < end).then(|| &s[start..end + END.len()])
}

pub(super) fn replace(body: &str, prior: Option<&str>, block: &str) -> Option<String> {
    match prior {
        None if !body.contains(PREFIX) => {
            let gap = if body.is_empty() { "" } else { "\n\n" };
            Some(format!("{body}{gap}{block}"))
        }
        Some(previous) => {
            let found = region(body)?;
            if canonical(found) != previous {
                return None;
            }
            if previous == block {
                return Some(body.into());
            }
            Some(body.replacen(found, block, 1))
        }
        _ => None,
    }
}

// Free text stays local if it looks like a path, address or credential.
// The owner also sees the exact section and each image before sharing.
pub(super) fn shareable(s: &str) -> bool {
    static PRIVATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)(?:[a-z]+://|[a-z]:\\|(?:^|[\s\p{P}])(?:~|\.\.?)?/(?:[^ /]+/|users/|home/|tmp/|var/)|@|password|passwd|authorization|cookie|secret|bearer\s|api[_-]?key|token\s*[=:]|gh[pousr]_|github_pat_|lin_api_|-----BEGIN|[A-Za-z0-9_=-]{64,})"
    ).unwrap()
    });
    !PRIVATE.is_match(s)
}
pub(super) fn public_text(s: &str) -> Option<String> {
    if !shareable(s) {
        return None;
    }
    let mut out = String::new();
    for c in s.split_whitespace().collect::<Vec<_>>().join(" ").chars() {
        if c.is_ascii_punctuation() {
            out.push('\\')
        }
        out.push(c)
    }
    Some(out)
}

pub(super) fn markdown(v: &View, shared: &HashSet<i64>, repeat: &[Scenario]) -> Option<String> {
    let mut block = format!(
        "{START}\n## Vérifications\n\nRévision \x60{}\x60\n",
        v.remote.head
    );
    for p in &v.current {
        let o = &p.observation;
        let c = &o.check;
        let result = match c.result.as_str() {
            "passed" => "Réussi",
            "failed" => "Échec",
            "blocked" => "Bloqué",
            _ => "À vérifier",
        };
        let author = match o.role.as_str() {
            "owner" => "Vérification manuelle du propriétaire",
            "verification" => "Agent de vérification",
            _ => "Agent de réalisation",
        };
        block.push_str(&format!(
            "\n### {} · {result}\n\n{author} · {}\n\n",
            public_text(&c.title)?,
            o.at
        ));
        for (label, value) in [
            ("Données", &c.data),
            ("Avant", &c.before),
            ("Après", &c.after),
            ("Entrée", &c.input),
            ("Sortie observée", &c.output),
            ("Limite", &c.reason),
        ] {
            if let Some(s) = value {
                block.push_str(&format!("- **{label}** {}\n", public_text(s)?));
            }
        }
        block.push_str(&format!("- **Étapes** {}\n", public_text(&c.steps)?));
        if let Some(base) = &c.base {
            block.push_str(&format!("- **Référence testée** \x60{base}\x60\n"))
        } else {
            block.push_str("- Référence de comparaison non renseignée.\n")
        }
        if c.kind == "ui" {
            if let Some(commit) = p.shared.as_ref().filter(|_| shared.contains(&p.id)) {
                let path = format!("https://github.com/{}/blob/{commit}", v.pull.repo);
                block.push_str(&format!(
                    "- [Capture avant]({path}/before.png) · [Capture après]({path}/after.png)\n"
                ))
            } else {
                block.push_str("- Captures indisponibles pour les lecteurs de la PR.\n");
            }
        }
    }
    if !repeat.is_empty() {
        block.push_str("\n### À vérifier sur cette révision\n\n");
        for name in repeat.iter().take(12) {
            block.push_str(&format!(
                "- {}\n",
                public_text(&name.title)
                    .as_deref()
                    .unwrap_or("Scénario non publié")
            ))
        }
        if repeat.len() > 12 {
            block.push_str("- Autres scénarios non rejoués.\n")
        }
    }
    Some(format!("{block}\n{END}"))
}

impl Proofs {
    pub(super) async fn verified_images(&self, v: &View) -> Option<HashSet<i64>> {
        let mut files = Vec::new();
        let mut verified = HashSet::new();
        for p in &v.current {
            if let (Some(commit), Some(images)) = (&p.shared, &p.observation.images) {
                verified.insert(p.id);
                for (side, image) in ["before", "after"].into_iter().zip(images) {
                    files.push((p.id, commit, side, image));
                }
            }
        }
        for group in files.chunks(4) {
            let results =
                join_all(group.iter().map(|(_, commit, side, image)| {
                    self.verify_file(&v.pull, commit, side, image)
                }))
                .await;
            for ((id, ..), valid) in group.iter().zip(results) {
                if !valid? {
                    verified.remove(id);
                }
            }
        }
        Some(verified)
    }

    pub(super) async fn publish(
        &self,
        v: &View,
        r: &Request,
        op: &mut ProofOperation,
    ) -> CallResult<Value> {
        if v.current.is_empty() {
            return Ok(state("empty"));
        }
        let shared = if r.text_only == Some(true) {
            HashSet::new()
        } else {
            let Some(shared) = self.verified_images(v).await else {
                return Ok(state("mediaUnavailable"));
            };
            shared
        };
        let missing = self.db.outstanding_checks(&v.pull, &v.remote.head)?;
        let Some(block) = markdown(v, &shared, &missing) else {
            return Ok(state("private"));
        };
        let previous = self.db.last_proof_action(&v.pull, "publish")?;
        if let Some(prior) = &previous
            && prior.outcome == "unknown"
        {
            return self.outcome(prior);
        }
        let prior = self.db.verified_section(&v.pull)?;
        let Some(body) = replace(&v.remote.body, prior.as_deref(), &block) else {
            return Ok(state("conflict"));
        };
        if body.len() > 60000 {
            return Ok(state("tooLong"));
        }
        let token = sha256_hex(
            &json!([
                v.seen,
                sha256_hex(&v.remote.body),
                block,
                previous.as_ref().map(|op| &op.operation)
            ])
            .to_string(),
        );
        if r.action == "preview" {
            return Ok(
                json!({"version":1,"state":"prepared","markdown":block,"preview":token,"visibility":v.remote.visibility}),
            );
        }
        if r.preview.as_ref() != Some(&token) {
            return Ok(state("changed"));
        }
        let Some(latest) = self.remote(&v.pull).await else {
            return Ok(state("unavailable"));
        };
        if !v.remote.same_target(&latest) || v.remote.body != latest.body {
            return Ok(state("changed"));
        }
        if let Some(reason) = self.held(v)? {
            return Ok(state(reason));
        }
        // A second caller may have committed while this one verified files.
        // No await separates the final checks and reservation.
        if let Some(old) = self.db.proof_receipt("owner", &op.operation)? {
            if old.digest != op.digest {
                return Err(invalid());
            }
            return self.outcome(&old);
        }
        let last = self.db.last_proof_action(&v.pull, "publish")?;
        if last.as_ref().map(|r| &r.operation) != previous.as_ref().map(|r| &r.operation) {
            return Ok(state("changed"));
        }
        self.commit_publication(op, block, body, &latest, None)
            .await
    }

    pub(super) async fn commit_publication(
        &self,
        op: &mut ProofOperation,
        block: String,
        body: String,
        latest: &Remote,
        request: Option<&str>,
    ) -> CallResult<Value> {
        op.expected = Some(block);
        op.outcome = if body == latest.body {
            "verified"
        } else {
            "unknown"
        }
        .into();
        self.db.snapshot(true, || -> CallResult<()> {
            if let Some(key) = request
                && !self.db.log_review(
                    key,
                    &op.operation,
                    "publication",
                    &op.head,
                    now_ms(),
                    &op.outcome,
                )?
            {
                return Err(invalid());
            }
            self.db.reserve_proof(op)?;
            Ok(())
        })?;
        if op.outcome == "unknown" {
            let path = format!("repos/{}/pulls/{}", op.pull.repo, op.pull.number);
            self.publishing.borrow_mut().insert(op.operation.clone());
            let _guard = Posting(self, &op.operation);
            self.api(&path, "PATCH", Some(json!({"body":body}))).await;
        }
        self.status(op).await
    }

    pub(super) async fn recheck_publication(
        &self,
        op: &ProofOperation,
        r: &Request,
    ) -> CallResult<Value> {
        if op.action != "publish" {
            return Err(invalid());
        }
        if op.outcome != "unknown" || self.publishing.borrow().contains(&op.operation) {
            return self.outcome(op);
        }
        let Some(remote) = self.remote(&op.pull).await else {
            return self.outcome(op);
        };
        let current = self
            .db
            .proof_receipt("owner", &op.operation)?
            .ok_or_else(invalid)?;
        if current.outcome != "unknown" {
            return self.outcome(&current);
        }
        let expected = op.expected.as_deref().ok_or_else(invalid)?;
        if region(&remote.body).is_some_and(|s| canonical(s) == expected) {
            return self.finish_publication(current, "verified");
        }
        // One missing read never authorizes a retry. The owner can retire
        // this intent only against a second observation of the same PR.
        let prior = self.db.verified_section(&op.pull)?;
        if replace(&remote.body, prior.as_deref(), expected).is_none() {
            return Ok(state("conflict"));
        }
        let view = self.view(op.pull.clone(), remote)?;
        let token = sha256_hex(
            &json!([op.operation, view.seen, sha256_hex(&view.remote.body)]).to_string(),
        );
        if r.action == "operation" {
            let mut answer = self.outcome(op)?;
            answer["state"] = json!("notObserved");
            answer["preview"] = json!(token);
            return Ok(answer);
        }
        if let Some(reason) = self.held(&view)? {
            return Ok(state(reason));
        }
        if r.preview.as_ref() != Some(&token)
            || r.head.as_ref() != Some(&view.remote.head)
            || r.seen.as_ref() != Some(&view.seen)
        {
            return Ok(state("changed"));
        }
        self.finish_publication(current, "released")
    }

    fn finish_publication(&self, mut op: ProofOperation, state: &str) -> CallResult<Value> {
        self.db.advance_proof(&op.operation, None, state)?;
        op.outcome = state.into();
        self.outcome(&op)
    }

    pub(super) async fn status(&self, r: &ProofOperation) -> CallResult<Value> {
        if r.outcome != "unknown" {
            return self.outcome(r);
        }
        let Some(expected) = &r.expected else {
            // The target commit is always stored before creating the ref.
            if r.action == "share" && !self.publishing.borrow().contains(&r.operation) {
                self.db.advance_proof(&r.operation, None, "interrupted")?;
                let saved = self
                    .db
                    .proof_receipt("owner", &r.operation)?
                    .ok_or_else(invalid)?;
                return self.outcome(&saved);
            }
            return self.outcome(r);
        };
        let verified = match r.action.as_str() {
            "publish" => self
                .remote(&r.pull)
                .await
                .is_some_and(|pr| region(&pr.body).is_some_and(|s| canonical(s) == *expected)),
            "share" => self.verify_share(r, expected).await?,
            _ => false,
        };
        if verified {
            self.db.advance_proof(&r.operation, None, "verified")?;
            let saved = self
                .db
                .proof_receipt("owner", &r.operation)?
                .ok_or_else(invalid)?;
            return self.outcome(&saved);
        }
        self.outcome(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_known_region_can_be_replaced() {
        let old = format!("{START}\nold\n{END}");
        let raw = format!("my title\r\n{}\r\nmy own notes", old.replace('\n', "\r\n"));
        assert_eq!(
            replace(&raw, Some(&old), "NEW").unwrap(),
            "my title\r\nNEW\r\nmy own notes"
        );
        for bad in [
            old.repeat(2),
            old.replace("old", "edited"),
            String::new(),
            old.replace(END, START),
            old.replace("old", START),
        ] {
            assert!(replace(&bad, Some(&old), "NEW").is_none());
        }
        assert!(replace(&old, None, "NEW").is_none());
    }
    #[test]
    fn local_data_stays_out_of_markdown() {
        for value in [
            "/Users/example/demo.png",
            "~/Desktop/demo.png",
            "file:///tmp/foo",
            "user@example.org",
            "Authorization: hidden",
        ] {
            assert!(public_text(value).is_none());
        }
        assert_eq!(public_text("[A] <B>").unwrap(), "\\[A\\] \\<B\\>");
    }
}
