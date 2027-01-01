//! Owner assessments outlive the thread. A correction adds a new event and
//! leaves the version on which an earlier decision was based intact.

use super::*;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::time::{SystemTime, UNIX_EPOCH};

/// The work and the decision to launch it share one admission transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FactoryWork {
    pub order: Option<NewOrder>,
    pub launch: Option<Launch>,
    pub provenance: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Launch {
    pub id: String,
    pub revision: i64,
    pub route: String,
    pub binding: String,
    /// Only compared during this admission. A remount can change it.
    pub device: u64,
    pub confirmed_legacy: bool,
    pub edited: bool,
    pub report: Option<ReplayBinding>,
}

/// Preparing a worktree can yield after the report was checked. The
/// improvement revision alone does not cover changes to the orders it read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReplayBinding {
    pub digest: String,
    pub observations: Observations,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(crate) struct Observations {
    outcome: i64,
    fact: i64,
    coverage: i64,
}

fn observations(conn: &Connection, id: &str) -> Res<Observations> {
    // All three sources append in sequence. Only the orders of this
    // study contribute to its signals, including the ones it did not cite.
    Ok(conn.query_row(
        "WITH inputs AS (
            SELECT o.value FROM factory_improvements i JOIN factory_studies s ON i.study = s.seq,
                 json_each(s.orders) o WHERE i.id = ?1
         )
         SELECT
            COALESCE((SELECT MAX(seq) FROM factory_learning WHERE order_id IN inputs), 0),
            COALESCE((SELECT MAX(seq) FROM factory_facts WHERE order_id IN inputs), 0),
            COALESCE((SELECT MAX(s.seq) FROM factory_studies s, json_each(s.body,'$.coverage') c
                      WHERE s.status = 'complete' AND c.key IN inputs), 0)",
        [id],
        |row| {
            Ok(Observations {
                outcome: row.get(0)?,
                fact: row.get(1)?,
                coverage: row.get(2)?,
            })
        },
    )?)
}

impl Launch {
    /// A checkout can move or be replaced while admission prepares its base.
    pub fn checkout(project: &str, repo: &str, route: &str) -> Option<(String, u64)> {
        let checkout = Checkout::read(project, repo, route)?;
        Some((checkout.key, checkout.device))
    }

    /// Creation times may rule out a candidate. Only the owner can establish
    /// that an older directory was also the one used by the original work.
    pub(crate) fn legacy_checkout(launch: &Value, repo: &str) -> Option<String> {
        let candidate = std::fs::canonicalize(repo).ok()?;
        match std::fs::canonicalize(launch["legacyRepo"].as_str()?) {
            Ok(original) if original == candidate => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            _ => return None,
        }
        let checkout = Checkout::read(launch["project"].as_str()?, candidate.to_str()?, "project")?;
        let at = u128::try_from(crate::time::parse_ms(launch["createdAt"].as_str()?)?).ok()?;
        matches_admission(at, checkout.created).then_some(checkout.key)
    }
}

struct Checkout {
    key: String,
    device: u64,
    created: [Option<SystemTime>; 3],
}

impl Checkout {
    fn read(project: &str, repo: &str, route: &str) -> Option<Self> {
        use std::os::unix::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt},
        };
        let root = std::fs::canonicalize(repo).ok()?;
        let meta = root.metadata().ok()?;
        if !meta.is_dir() {
            return None;
        }
        // A project may switch between a thread and an order after delivery.
        // Its role and checkout must survive that change, even across a reboot.
        let role = match route {
            "thread" | "order" => "project",
            other => other,
        };
        let stamp = |m: &std::fs::Metadata| {
            let created = m.created().ok();
            serializable_creation(created).then_some((m.ino(), created))
        };
        let directory = stamp(&meta)?;
        let git_path = root.join(".git");
        let (git, pointer, gitdir) = match git_path.metadata() {
            Ok(m) if m.is_dir() => (Some(stamp(&m)?), None, None),
            Ok(m) if m.is_file() => {
                // A linked worktree may lose either the pointer or the
                // directory it names. Bind both, reading the pointer once.
                const LIMIT: u64 = 8192;
                let file = std::fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_NONBLOCK)
                    .open(&git_path)
                    .ok()?;
                let actual = file.metadata().ok()?;
                if !actual.is_file() || actual.ino() != m.ino() || actual.dev() != m.dev() {
                    return None;
                }
                let mut bytes = Vec::new();
                file.take(LIMIT + 1).read_to_end(&mut bytes).ok()?;
                if bytes.len() as u64 > LIMIT {
                    return None;
                }
                let path = bytes.strip_prefix(b"gitdir: ")?;
                let end = path.iter().rposition(|b| !matches!(b, b'\r' | b'\n'))?;
                let target = root.join(std::ffi::OsStr::from_bytes(&path[..=end]));
                let target = std::fs::canonicalize(target).ok()?;
                let target_meta = target.metadata().ok()?;
                if !target_meta.is_dir() {
                    return None;
                }
                (
                    Some(stamp(&actual)?),
                    Some(crate::json::sha256_hex_of(&bytes)),
                    // A remount can change the device number. Bind the real
                    // path and its directory stamp, including non-UTF-8 paths.
                    Some((
                        crate::json::sha256_hex_of(target.as_os_str().as_bytes()),
                        stamp(&target_meta)?,
                    )),
                )
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (None, None, None),
            _ => return None,
        };
        // A configured UTF-8 link may resolve to an unrepresentable path.
        // Refuse the binding without losing bytes in the checkout identity.
        let mut binding = vec![
            json!(project),
            json!(root.to_str()?),
            json!(role),
            json!(directory),
            json!(git),
        ];
        if let Some(pointer) = pointer {
            binding.push(json!(pointer));
            binding.push(json!(gitdir));
        }
        Some(Self {
            key: crate::json::sha256_hex(&json!(binding).to_string()),
            device: meta.dev(),
            created: [
                directory.1,
                git.and_then(|stamp| stamp.1),
                gitdir.and_then(|(_, stamp)| stamp.1),
            ],
        })
    }
}

fn serializable_creation(created: Option<SystemTime>) -> bool {
    created.is_none_or(|at| at >= UNIX_EPOCH)
}

/// Reject a known replacement. Some filesystems provide only the canonical
/// path and inodes, which we can still check after the upgrade.
fn matches_admission(at: u128, created: [Option<SystemTime>; 3]) -> bool {
    created.into_iter().flatten().all(|time| {
        time.duration_since(UNIX_EPOCH)
            .is_ok_and(|since| since.as_millis() <= at)
    })
}

impl FactoryWork {
    pub(super) fn admit_on(&self, conn: &Connection, thread: &NewThread, at: &str) -> Res<()> {
        let route = self.launch.as_ref().map_or("order", |l| l.route.as_str());
        // An ordinary order can still run without an identifiable checkout.
        // Leave its key NULL so it cannot be matched to any other order.
        let checkout = thread
            .repo
            .as_deref()
            .and_then(|repo| Checkout::read(&thread.project, repo, route));
        if let Some(order) = &self.order {
            orders::admit_order_on(
                conn,
                order,
                thread,
                at,
                self.provenance.as_ref(),
                checkout.as_ref().map(|one| one.key.as_str()),
            )?;
        }
        let Some(launch) = &self.launch else {
            return Ok(());
        };
        if let Some(report) = &launch.report
            && observations(conn, &launch.id)? != report.observations
        {
            return Err(Failure::Refused(
                "the observations changed during admission, check the experiment again".into(),
            ));
        }
        if !checkout.is_some_and(|one| one.key == launch.binding && one.device == launch.device) {
            return Err(Failure::Refused(
                "the target changed during admission".into(),
            ));
        }
        // A pre-109 proposal gains its first binding only with the explicit
        // owner decision. Roll it back together with a failed admission.
        if launch.confirmed_legacy
            && execute(
                conn,
                "UPDATE factory_improvements SET body = json_set(body, '$.binding', ?)
             WHERE id = ? AND state = 'open' AND json_type(body,'$.binding') IS NULL
               AND json_type(body,'$.proposedRoute') IS NULL",
                params![launch.binding, launch.id],
            )? != 1
        {
            return Err(Failure::Refused(
                "the legacy target changed during admission".into(),
            ));
        }
        let (kind, id) = match &self.order {
            Some(order) => ("order", &order.id),
            None => ("thread", &thread.id),
        };
        let body = json!({
            "kind": kind, "id": id, "createdAt": at, "route": launch.route,
            "edited": launch.edited, "brief": crate::json::sha256_hex(&thread.task),
            "project": thread.project, "binding": launch.binding,
            "report": launch.report.as_ref().map(|report| &report.digest),
            "confirmedLegacy": launch.confirmed_legacy,
        });
        if !decide_on(conn, &launch.id, launch.revision, Some(id), &body, at)? {
            return Err(Failure::Refused(
                "the improvement changed during admission".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub enum Subject<'a> {
    Order(&'a str),
    Improvement(&'a str),
}

impl<'a> Subject<'a> {
    fn key(self) -> (&'static str, &'a str) {
        match self {
            Self::Order(id) => ("order_id", id),
            Self::Improvement(id) => ("improvement", id),
        }
    }
}

#[derive(Default)]
pub struct Learning {
    pub revision: i64,
    entries: BTreeMap<String, (Value, String)>,
}

impl Learning {
    pub fn get(&self, kind: &str) -> &Value {
        self.entries.get(kind).map_or(&Value::Null, |v| &v.0)
    }

    pub fn at(&self, kind: &str) -> Option<&str> {
        self.entries.get(kind).map(|v| v.1.as_str())
    }
}

fn append(
    conn: &Connection,
    subject: Subject<'_>,
    revision: i64,
    kind: &str,
    body: &Value,
    at: &str,
) -> Res<bool> {
    let (column, id) = subject.key();
    // Capture the last admission in the activation write itself. Keep its
    // stable id so the order of admissions survives a database rebuild.
    let sql = format!(
        "INSERT INTO factory_learning({column}, kind, body, recorded_at)
         SELECT ?1, ?2, CASE WHEN ?2 = 'activate' THEN json_set(?3, '$.lastOrder',
             (SELECT id FROM factory_orders ORDER BY rowid DESC LIMIT 1)) ELSE ?3 END, ?4
         WHERE (SELECT COALESCE(MAX(seq), 0) FROM factory_learning WHERE {column} = ?1) = ?5"
    );
    Ok(execute(
        conn,
        &sql,
        params![id, kind, js_stringify(body), at, revision],
    )? == 1)
}

/// Called in the same transaction that records the new work or dismissal.
pub(super) fn decide_on(
    conn: &Connection,
    id: &str,
    revision: i64,
    work: Option<&str>,
    body: &Value,
    at: &str,
) -> Res<bool> {
    let (state, kind) = match work {
        Some(_) => (ImprovementState::Started, "launch"),
        None => (ImprovementState::Dismissed, "dismiss"),
    };
    if !append(conn, Subject::Improvement(id), revision, kind, body, at)? {
        return Ok(false);
    }
    let changed = execute(
        conn,
        "UPDATE factory_improvements SET state = ?, work = ?, decided_at = ? WHERE id = ? AND state = 'open'",
        params![state, work, at, id],
    )?;
    if changed != 1 {
        return Err(Failure::Refused(
            "the improvement was already decided".into(),
        ));
    }
    Ok(true)
}

// Admission writes the first fact and closure the last one before cost
// accounting. Their global sequence excludes work already in flight even
// if the clock jumps. Only legacy records without facts need the dates.
// For a migrated order we can also use its owner's explicit confirmation.
const FOLLOW_UPS: &str = "
    FROM factory_orders original
    JOIN factory_orders later ON later.project = original.project
        AND later.checkout = COALESCE(original.checkout, (
            SELECT MIN(json_extract(c.body, '$.binding'))
            FROM factory_improvements i
            JOIN factory_learning l ON l.improvement = i.id AND l.kind = 'launch'
            JOIN factory_learning c ON c.improvement = i.id AND c.kind = 'confirm'
            WHERE i.work = original.id AND i.state = 'started'
              AND json_extract(l.body, '$.kind') = 'order'
              AND json_extract(l.body, '$.id') = original.id
              AND json_extract(l.body, '$.project') = original.project
              AND json_extract(l.body, '$.createdAt') = original.created_at
              AND json_extract(l.body, '$.legacyRepo') = original.repo
              AND json_extract(c.body, '$.id') = original.id
              AND json_extract(c.body, '$.binding') = json_extract(i.body, '$.binding')
            HAVING COUNT(DISTINCT json_extract(c.body, '$.binding')) = 1
        ))
    WHERE original.id = ?1 AND later.rowid > original.rowid
      AND original.closed_at IS NOT NULL
      AND COALESCE(
          (SELECT MIN(seq) FROM factory_facts WHERE order_id = later.id AND kind <> 'cost') >
          (SELECT MAX(seq) FROM factory_facts WHERE order_id = original.id AND kind <> 'cost'),
          later.created_at >= original.closed_at)";

impl Storage {
    /// Confirm existing work without admitting a second order or thread.
    /// Its launch remains immutable and activation is a separate decision.
    pub(crate) fn confirm_legacy_work(
        &self,
        one: &Improvement,
        record: &Learning,
        repo: &str,
        binding: &str,
    ) -> Result<bool, StorageError> {
        self.with("confirm the checkout of a legacy launch", |conn| {
            transaction(conn, true, || {
                let launch = record.get("launch");
                let current = Launch::legacy_checkout(launch, repo);
                if current.as_deref() != Some(binding) || !record.get("confirm").is_null() {
                    return Ok(false);
                }
                if !append(
                    conn,
                    Subject::Improvement(&one.id),
                    record.revision,
                    "confirm",
                    &json!({"id": one.work, "binding": binding}),
                    &now(),
                )? {
                    return Ok(false);
                }
                if execute(
                    conn,
                    "UPDATE factory_improvements SET body = json_set(body, '$.binding', ?)
                     WHERE id = ? AND state = 'started' AND work = ?
                        AND json_type(body,'$.binding') IS NULL",
                    params![binding, one.id, one.work],
                )? != 1
                {
                    return Err(Failure::Refused(
                        "the legacy work changed during confirmation".into(),
                    ));
                }
                Ok(true)
            })
        })
    }

    pub(crate) fn replay_observations(&self, id: &str) -> Result<Observations, StorageError> {
        self.with("read the observations for a replay", |conn| {
            observations(conn, id)
        })
    }

    pub(crate) fn record_replay(
        &self,
        id: &str,
        revision: i64,
        binding: &ReplayBinding,
        body: &Value,
    ) -> Result<bool, StorageError> {
        self.with("record a replay", |conn| {
            transaction(conn, true, || {
                if observations(conn, id)? != binding.observations {
                    return Ok(false);
                }
                append(
                    conn,
                    Subject::Improvement(id),
                    revision,
                    "report",
                    body,
                    &now(),
                )
            })
        })
    }

    /// Only names for the comparison window and the owner's citations.
    pub fn order_labels(&self, ids: &BTreeSet<&str>) -> Result<Value, StorageError> {
        self.with("read order names", |conn| {
            let names = query_all(conn,
                "SELECT id, project, slug FROM factory_orders WHERE id IN (SELECT value FROM json_each(?))",
                [json_text(ids)?],
                |row| Ok((row.get::<_, String>(0)?, json!({
                    "project": row.get::<_, String>(1)?, "slug": row.get::<_, String>(2)?
                }))),
            )?;
            Ok(Value::Object(names.into_iter().collect()))
        })
    }

    pub(crate) fn follows_order(&self, order: &Order, later: &Order) -> Result<bool, StorageError> {
        self.with("check follow-up order", |conn| {
            exists(
                conn,
                &format!("SELECT 1 {FOLLOW_UPS} AND later.id = ?2"),
                [&order.id, &later.id],
            )
        })
    }

    /// Only an exact repeat can identify a restart without an owner judgement.
    pub fn resumed_as(&self, order: &Order) -> Result<Option<String>, StorageError> {
        self.with("find a repeated order", |conn| {
            query_one(
                conn,
                &format!(
                    "SELECT later.id {FOLLOW_UPS}
                     AND later.request = original.request
                     AND (SELECT json_extract(body, '$.expected', '$.mustNotChange')
                          FROM factory_facts WHERE order_id = original.id ORDER BY seq LIMIT 1)
                      IS (SELECT json_extract(body, '$.expected', '$.mustNotChange')
                          FROM factory_facts WHERE order_id = later.id ORDER BY seq LIMIT 1)
                     ORDER BY later.rowid LIMIT 1"
                ),
                [&order.id],
                |row| row.get(0),
            )
        })
    }

    /// Suggestions only. A PR in the same repository need not be a correction.
    pub fn later_pulls(&self, order: &Order) -> Result<Vec<u32>, StorageError> {
        self.with("suggest later pull requests", |conn| {
            query_all(
                conn,
                &format!(
                    "SELECT json_extract(later.seen,'$.number') AS pr {FOLLOW_UPS}
                     AND json_type(later.seen,'$.number') = 'integer'
                     AND pr BETWEEN 1 AND 2147483647 GROUP BY pr ORDER BY MIN(later.rowid) LIMIT 3"
                ),
                [&order.id],
                |row| row.get(0),
            )
        })
    }

    pub fn learning(&self, subject: Subject<'_>) -> Result<Learning, StorageError> {
        self.with("read factory learning", |conn| {
            let (column, id) = subject.key();
            let mut query = conn.prepare_cached(&format!(
                "SELECT seq,kind,body,recorded_at FROM factory_learning WHERE seq IN (
                 SELECT MAX(seq) FROM factory_learning WHERE {column} = ? GROUP BY kind)"
            ))?;
            let mut rows = query.query([id])?;
            let mut latest = Learning::default();
            while let Some(row) = rows.next()? {
                latest.revision = latest.revision.max(row.get(0)?);
                latest
                    .entries
                    .insert(row.get(1)?, (json_column(row, "body")?, row.get(3)?));
            }
            Ok(latest)
        })
    }

    pub fn record_learning(
        &self,
        subject: Subject<'_>,
        revision: i64,
        kind: &str,
        body: &Value,
    ) -> Result<bool, StorageError> {
        self.with("record factory learning", |conn| {
            append(conn, subject, revision, kind, body, &now())
        })
    }

    pub fn dismiss_improvement(
        &self,
        id: &str,
        revision: i64,
        body: &Value,
    ) -> Result<bool, StorageError> {
        self.with("dismiss improvement", |conn| {
            transaction(conn, true, || {
                decide_on(conn, id, revision, None, body, &now())
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};
    use std::path::Path;
    use std::time::Duration;

    #[test]
    fn a_rewritten_git_pointer_changes_the_checkout_binding() {
        let parent = tempfile::tempdir().unwrap();
        let repo = parent.path().join("repo");
        for dir in [
            &repo,
            &parent.path().join("one"),
            &parent.path().join("two"),
        ] {
            std::fs::create_dir(dir).unwrap();
        }
        let pointer = repo.join(".git");
        let read = || Launch::checkout("project", repo.to_str().unwrap(), "order").unwrap();
        std::fs::write(&pointer, b"gitdir: ../one\n").unwrap();
        let first = read();
        let stamp = |path: &Path| {
            let meta = path.metadata().unwrap();
            (meta.ino(), meta.created().ok())
        };
        let target = parent.path().join("one").canonicalize().unwrap();
        let binding = json!([
            "project",
            repo.canonicalize().unwrap(),
            "project",
            stamp(&repo),
            stamp(&pointer),
            crate::json::sha256_hex_of(b"gitdir: ../one\n"),
            [
                crate::json::sha256_hex_of(target.as_os_str().as_bytes()),
                json!(stamp(&target))
            ],
        ]);
        assert_eq!(first.0, crate::json::sha256_hex(&binding.to_string()));
        std::fs::write(&pointer, b"gitdir: ../two\n").unwrap();
        assert_ne!(first, read());
        std::fs::write(&pointer, b"gitdir: ../one\n").unwrap();
        assert_eq!(
            first,
            read(),
            "other timestamps do not identify the checkout"
        );
        std::fs::rename(parent.path().join("one"), parent.path().join("old")).unwrap();
        assert!(Launch::checkout("project", repo.to_str().unwrap(), "order").is_none());
        std::fs::create_dir(parent.path().join("one")).unwrap();
        assert_ne!(
            first,
            read(),
            "the pointer survives a replacement of its gitdir"
        );
    }

    #[test]
    fn legacy_checkout_checks_every_available_creation_time() {
        assert!(serializable_creation(None));
        assert!(serializable_creation(Some(UNIX_EPOCH)));
        assert!(!serializable_creation(Some(
            UNIX_EPOCH - Duration::from_secs(1)
        )));
        let at = Some(UNIX_EPOCH + Duration::from_millis(100));
        let later = Some(UNIX_EPOCH + Duration::from_millis(101));
        assert!(matches_admission(100, [None, None, None]));
        assert!(matches_admission(100, [at, at, at]));
        assert!(!matches_admission(100, [later, None, None]));
        assert!(!matches_admission(100, [None, later, None]));
        assert!(!matches_admission(100, [None, None, later]));
    }
}
