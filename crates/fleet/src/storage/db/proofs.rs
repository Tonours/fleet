//! A revision belongs to a mission and a PR. An observation never changes.
//! Operations are reserved before remote writes. Only their acknowledgement
//! and the expected commit of a pending share can advance.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Pull {
    pub issue: String,
    pub repo: String,
    pub number: i64,
}

#[derive(Serialize)]
pub(crate) struct Scenario {
    pub scenario: String,
    pub title: String,
    pub steps: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Check {
    pub scenario: String,
    pub title: String,
    pub kind: String,
    pub result: String,
    pub base: Option<String>,
    pub data: Option<String>,
    pub before: Option<String>,
    pub after: Option<String>,
    pub input: Option<String>,
    pub output: Option<String>,
    pub reason: Option<String>,
    pub steps: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct ImageInfo {
    pub digest: String,
    pub bytes: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct Observation {
    pub check: Check,
    pub author: String,
    pub role: String,
    pub at: String,
    pub images: Option<[ImageInfo; 2]>,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Proof {
    pub id: i64,
    pub head: String,
    #[serde(flatten)]
    pub observation: Observation,
    pub shared: Option<String>,
    pub upload: Option<String>,
    pub interrupted: bool,
}

pub(crate) struct ProofOperation {
    pub actor: String,
    pub operation: String,
    pub digest: String,
    pub pull: Pull,
    pub head: String,
    pub action: String,
    pub recorded: String,
    pub subject: Option<String>,
    pub expected: Option<String>,
    pub outcome: String,
}

fn receipt(r: &Row<'_>) -> rusqlite::Result<ProofOperation> {
    Ok(ProofOperation {
        actor: r.get("actor")?,
        operation: r.get("operation")?,
        digest: r.get("digest")?,
        pull: Pull {
            issue: r.get("issue")?,
            repo: r.get("repo")?,
            number: r.get("number")?,
        },
        head: r.get("head")?,
        action: r.get("action")?,
        recorded: r.get("recorded")?,
        subject: r.get("subject")?,
        expected: r.get("expected")?,
        outcome: r.get("outcome")?,
    })
}

fn proof(r: &Row<'_>) -> rusqlite::Result<Proof> {
    Ok(Proof {
        id: r.get("id")?,
        head: r.get("head")?,
        observation: json_column(r, "observation")?,
        shared: r.get("shared")?,
        upload: r.get("upload")?,
        interrupted: r.get("interrupted")?,
    })
}

const SELECT: &str = "SELECT p.id,p.head,p.observation,
    CASE WHEN o.outcome='verified' THEN o.expected END AS shared, o.operation AS upload,
    o.outcome IS 'interrupted' AS interrupted
    FROM pr_proofs p LEFT JOIN proof_operations o ON o.action='share' AND o.subject=CAST(p.id AS TEXT)
    WHERE p.issue=?1 AND p.repo=?2 AND p.number=?3";

impl Storage {
    pub(crate) fn proof_links(
        &self,
        number: i64,
    ) -> Result<Vec<(String, String, String)>, StorageError> {
        self.with("read linked PRs", |c| {
            query_all(
                c,
                "SELECT issue,thread,url FROM mission_prs WHERE number=?",
                [number],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
        })
    }

    pub(crate) fn proof_set(&self, k: &Pull, head: &str) -> Result<Vec<Proof>, StorageError> {
        self.with("read current proofs", |c| {
            query_all(
                c,
                &format!(
                    "{SELECT} AND p.id IN (SELECT MAX(id) FROM pr_proofs
                WHERE issue=?1 AND repo=?2 AND number=?3 AND head=?4 GROUP BY scenario)
                ORDER BY p.scenario"
                ),
                params![k.issue, k.repo, k.number, head],
                proof,
            )
        })
    }

    pub(crate) fn outstanding_checks(
        &self,
        k: &Pull,
        head: &str,
    ) -> Result<Vec<Scenario>, StorageError> {
        self.with("read scenarios to repeat", |c| {
            query_all(c,
                "SELECT scenario,json_extract(observation,'$.check.title'),json_extract(observation,'$.check.steps')
                 FROM pr_proofs WHERE id IN (SELECT MAX(id) FROM pr_proofs
                 WHERE issue=?1 AND repo=?2 AND number=?3 GROUP BY scenario
                 HAVING sum(head=?4)=0) ORDER BY id DESC LIMIT 13",
                params![k.issue,k.repo,k.number,head],
                |r| Ok(Scenario { scenario:r.get(0)?,title:r.get(1)?,steps:r.get(2)? }))
        })
    }

    pub(crate) fn proof_history(
        &self,
        k: &Pull,
        head: &str,
        before: i64,
    ) -> Result<Vec<Proof>, StorageError> {
        self.with("read previous proofs", |c| {
            query_all(
                c,
                &format!(
                    "{SELECT} AND p.id < ?5 AND p.id NOT IN (SELECT MAX(id) FROM pr_proofs
                WHERE issue=?1 AND repo=?2 AND number=?3 AND head=?4 GROUP BY scenario)
                ORDER BY p.id DESC LIMIT 13"
                ),
                params![k.issue, k.repo, k.number, head, before],
                proof,
            )
        })
    }

    pub(crate) fn proof(&self, k: &Pull, id: i64) -> Result<Option<Proof>, StorageError> {
        self.with("read proof", |c| {
            query_one(
                c,
                &format!("{SELECT} AND p.id=?4"),
                params![k.issue, k.repo, k.number, id],
                proof,
            )
        })
    }

    pub(crate) fn save_proof(
        &self,
        k: &Pull,
        head: &str,
        observation: &Observation,
        files: Option<&[Vec<u8>; 2]>,
    ) -> Result<i64, StorageError> {
        self.with("record proof",|c|{
            c.execute("INSERT INTO pr_proofs(issue,repo,number,head,scenario,observation) VALUES(?,?,?,?,?,?)",
                params![k.issue,k.repo,k.number,head,observation.check.scenario,json_text(observation)?])?;
            let id=c.last_insert_rowid();
            if observation.role != "owner" && observation.check.result == "passed"
                && let Some(observed) = crate::time::parse_ms(&observation.at)
            {
                work_results::record(c, &observation.author, &work_results::WorkResult {
                    source: "check".into(), reference: format!("proof:{id}"),
                    revision: head.into(), label: observation.check.title.clone(), completed: None, observed,
                })?;
            }
            if let (Some(files),Some(info))=(files,&observation.images) {
                for (i,side) in ["before","after"].iter().enumerate(){
                    c.execute("INSERT INTO proof_files VALUES(?,?,?,?)",params![id,side,info[i].digest,files[i]])?;
                }
            }
            Ok(id)
        })
    }

    // data_version changes on commits from other connections, total_changes
    // covers writes on this one. Neither requires reading the PNG payload.
    pub(crate) fn proof_generation(&self) -> Result<(i64, u64), StorageError> {
        self.with("read proof generation", |c| {
            Ok((
                c.query_row("PRAGMA data_version", [], |row| row.get(0))?,
                c.total_changes(),
            ))
        })
    }

    pub(crate) fn proof_file(
        &self,
        id: i64,
        side: &str,
        digest: &str,
    ) -> Result<Option<Vec<u8>>, StorageError> {
        self.with("read proof file", |c| {
            query_value(
                c,
                "SELECT png FROM proof_files WHERE proof=? AND side=? AND digest=?",
                params![id, side, digest],
            )
        })
    }

    pub(crate) fn proof_receipt(
        &self,
        actor: &str,
        op: &str,
    ) -> Result<Option<ProofOperation>, StorageError> {
        self.with("read proof operation", |c| {
            query_one(
                c,
                "SELECT * FROM proof_operations WHERE actor=? AND operation=?",
                [actor, op],
                receipt,
            )
        })
    }

    pub(crate) fn last_proof_action(
        &self,
        k: &Pull,
        action: &str,
    ) -> Result<Option<ProofOperation>, StorageError> {
        self.with("read latest PR action", |c| {
            query_one(
                c,
                "SELECT * FROM proof_operations WHERE issue=? AND repo=? AND number=? AND action=?
             ORDER BY rowid DESC LIMIT 1",
                params![k.issue, k.repo, k.number, action],
                receipt,
            )
        })
    }

    pub(crate) fn verified_section(&self, k: &Pull) -> Result<Option<String>, StorageError> {
        self.with("read last verified section", |c| {
            query_value(
                c,
                "SELECT expected FROM proof_operations WHERE issue=? AND repo=? AND number=?
                 AND action='publish' AND outcome='verified' ORDER BY rowid DESC LIMIT 1",
                params![k.issue, k.repo, k.number],
            )
        })
    }

    pub(crate) fn reserve_proof(&self, r: &ProofOperation) -> Result<(), StorageError> {
        self.with("record proof operation", |c| {
            c.execute(
                "INSERT INTO proof_operations VALUES(?,?,?,?,?,?,?,?,?,?,?,?)",
                params![
                    r.actor,
                    r.operation,
                    r.digest,
                    r.pull.issue,
                    r.pull.repo,
                    r.pull.number,
                    r.head,
                    r.action,
                    r.recorded,
                    r.subject,
                    r.expected,
                    r.outcome
                ],
            )?;
            Ok(())
        })
    }

    pub(crate) fn advance_proof(
        &self,
        op: &str,
        expected: Option<&str>,
        outcome: &str,
    ) -> Result<(), StorageError> {
        self.with("update proof intent", |c| {
            c.execute(
                "UPDATE proof_operations SET expected=COALESCE(expected,?),outcome=?
                WHERE actor='owner' AND operation=? AND outcome='unknown'",
                params![expected, outcome, op],
            )?;
            Ok(())
        })
    }
}
