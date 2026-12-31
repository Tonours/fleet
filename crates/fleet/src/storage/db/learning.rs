//! Owner assessments outlive the thread. A correction adds a new event and
//! leaves the version on which an earlier decision was based intact.

use super::*;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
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
    pub report: Option<String>,
}

impl Launch {
    /// A checkout can move or be replaced while admission prepares its base.
    pub fn checkout(project: &str, repo: &str, route: &str) -> Option<(String, u64)> {
        Self::fingerprint(project, repo, route, None)
    }

    fn fingerprint(
        project: &str,
        repo: &str,
        route: &str,
        legacy_admission: Option<u128>,
    ) -> Option<(String, u64)> {
        use std::os::unix::fs::MetadataExt;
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
        let stamp = |m: &std::fs::Metadata| (m.ino(), m.created().ok());
        let directory = stamp(&meta);
        let git = match root.join(".git").metadata() {
            Ok(m) => Some(stamp(&m)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return None,
        };
        if let Some(at) = legacy_admission
            && !matches_admission(at, [directory.1, git.and_then(|stamp| stamp.1)])
        {
            return None;
        }
        // A configured UTF-8 link may resolve to an unrepresentable path.
        // Refuse the binding without losing bytes in the checkout identity.
        let binding = json!([project, root.to_str()?, role, directory, git]);
        Some((crate::json::sha256_hex(&binding.to_string()), meta.dev()))
    }

    fn legacy_binding(launch: &Value) -> Option<String> {
        let at = crate::time::parse_ms(launch["createdAt"].as_str()?)?;
        let (binding, _) = Self::fingerprint(
            launch["project"].as_str()?,
            launch["legacyRepo"].as_str()?,
            "project",
            Some(u128::try_from(at).ok()?),
        )?;
        Some(binding)
    }
}

/// Reject a known replacement. Some filesystems provide only the canonical
/// path and inodes, which we can still check after the upgrade.
fn matches_admission(at: u128, created: [Option<SystemTime>; 2]) -> bool {
    created.into_iter().flatten().all(|time| {
        time.duration_since(UNIX_EPOCH)
            .is_ok_and(|since| since.as_millis() <= at)
    })
}

/// Migration 107 recovers only unambiguous launches. Capture their checkout
/// once, inside the migration, even if a different repository appears later.
pub(super) fn bind_legacy_launches(conn: &Connection) -> Res<()> {
    let rows = query_all(
        conn,
        "SELECT improvement, body FROM factory_learning WHERE kind = 'launch'",
        [],
        |row| Ok((row.get::<_, String>(0)?, json_column::<Value>(row, "body")?)),
    )?;
    for (id, launch) in rows {
        execute(
            conn,
            "UPDATE factory_improvements SET body = json_set(body, '$.binding', ?)
             WHERE id = ? AND state = 'started'",
            params![Launch::legacy_binding(&launch), id],
        )?;
    }
    Ok(())
}

impl FactoryWork {
    pub(super) fn admit_on(&self, conn: &Connection, thread: &NewThread, at: &str) -> Res<()> {
        if let Some(order) = &self.order {
            orders::admit_order_on(conn, order, thread, at, self.provenance.as_ref())?;
        }
        let Some(launch) = &self.launch else {
            return Ok(());
        };
        let binding = thread
            .repo
            .as_deref()
            .and_then(|repo| Launch::checkout(&thread.project, repo, &launch.route));
        if !binding.is_some_and(|(key, dev)| key == launch.binding && dev == launch.device) {
            return Err(Failure::Refused(
                "the target changed during admission".into(),
            ));
        }
        // A pre-107 proposal gains its first binding only with the explicit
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
            "project": thread.project, "binding": launch.binding, "report": launch.report,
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
// accounting. Compare their global sequence on a timestamp tie to exclude
// work already in flight. Without both facts, require a later admission.
const FOLLOW_UPS: &str = "
    FROM factory_orders original
    JOIN factory_orders later ON later.project = original.project AND later.repo = original.repo
    WHERE original.id = ?1 AND later.rowid > original.rowid
      AND later.created_at >= original.closed_at
      AND (later.created_at > original.closed_at OR COALESCE(
          (SELECT MIN(seq) FROM factory_facts WHERE order_id = later.id AND kind <> 'cost') >
          (SELECT MAX(seq) FROM factory_facts WHERE order_id = original.id AND kind <> 'cost'), 1))";

impl Storage {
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
                     ORDER BY later.created_at, later.rowid LIMIT 1"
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
                    "SELECT DISTINCT json_extract(later.seen,'$.number') AS pr {FOLLOW_UPS}
                     AND json_type(later.seen,'$.number') = 'integer'
                     AND pr BETWEEN 1 AND 2147483647 ORDER BY later.created_at, later.rowid LIMIT 3"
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
    use std::time::Duration;

    #[test]
    fn legacy_checkout_checks_every_available_creation_time() {
        let at = Some(UNIX_EPOCH + Duration::from_millis(100));
        let later = Some(UNIX_EPOCH + Duration::from_millis(101));
        assert!(matches_admission(100, [None, None]));
        assert!(matches_admission(100, [at, None]));
        assert!(matches_admission(100, [None, at]));
        assert!(!matches_admission(100, [later, None]));
        assert!(!matches_admission(100, [at, later]));
    }
}
