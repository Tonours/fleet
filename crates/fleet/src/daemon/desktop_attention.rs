//! The owner's whole queue of questions, unknown effects and pending
//! proposals, read on an explicit gesture. It writes nothing and gives no
//! authority: answering, settling and approving stay on their own methods.
//!
//! A list row never carries a question, a title, a summary or an argument.
//! It names its source and a reference bound to this daemon instance.
use super::decisions::{self, Entry, Facts};
use super::shows::question_seen;
use super::socket::{CallError, CallResult};
use crate::ids::random_bytes;
use crate::json::{js_stringify, sha256_hex};
use crate::storage::db::proposals::OwnerRow;
use crate::storage::db::{QuestionFrom, Storage, StorageError};
use crate::time::{Clock, iso_string, now_ms, parse_ms};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const METHOD: &str = "desktop-attention";
const PAGE: usize = 100;
/// A traversal lasts this long from its first page. Nothing renews it.
pub(super) const LIFETIME_MS: i64 = 120_000;
const LABEL_BYTES: usize = 96;

#[derive(Clone, Copy, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Kind {
    Unknown,
    Question,
    Proposal,
}

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Route {
    Decision,
    OwnerTerminal,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    epoch: String,
    instance: Option<String>,
    cursor: Option<String>,
    row: Option<Selection>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    kind: Kind,
    reference: String,
    revision: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    kind: Kind,
    reference: String,
    revision: String,
    project: Option<String>,
    subject: Option<String>,
    /// Questions in this entry, or 1.
    members: usize,
    actor: &'static str,
    state: &'static str,
    reason: &'static str,
    since: Option<i64>,
    deadline: Option<i64>,
    expires: Option<i64>,
    route: Route,
    /// Exact ids, returned only by an activation.
    #[serde(skip)]
    ids: Vec<String>,
}

/// Where a continuation starts and what the traversal froze.
pub(super) struct Cursor {
    pub at: i64,
    pub position: usize,
    pub fingerprint: String,
}

impl Cursor {
    pub fn expired(&self, now: i64) -> bool {
        self.at > now || now >= self.at.saturating_add(LIFETIME_MS)
    }
}

/// One per daemon run. The instance is random, so neither a reused pid nor the
/// same database lets a cursor or a reference outlive a restart.
pub(super) struct Keys {
    pub instance: String,
    secret: String,
}

pub struct Attention {
    keys: Keys,
    clock: Box<Clock>,
}

fn invalid() -> CallError {
    CallError::range("invalid attention request")
}

fn stale() -> Value {
    json!({"version":1,"state":"stale"})
}

pub(super) fn hex(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn random_hex() -> String {
    random_bytes().iter().map(|b| format!("{b:02x}")).collect()
}

/// A configured name, or nothing. A path, a sentence or a URL has no safe form.
pub(super) fn label(text: Option<&str>) -> Option<String> {
    text.filter(|s| {
        s.len() <= LABEL_BYTES
            && s.chars().any(char::is_alphanumeric)
            && s.chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
    })
    .map(str::to_owned)
}

fn digest(value: &Value) -> String {
    sha256_hex(&js_stringify(value))
}

impl Default for Keys {
    fn default() -> Self {
        Self {
            instance: random_hex(),
            secret: random_hex() + &random_hex(),
        }
    }
}

impl Keys {
    /// Keyed digest. The outer pass prevents extending a known value.
    pub fn seal(&self, purpose: &str, value: &Value) -> String {
        let inner = digest(&json!([self.secret, self.instance, purpose, value]));
        digest(&json!([self.secret, inner]))
    }

    pub fn issue(&self, epoch: &str, cursor: &Cursor) -> String {
        let body = format!("{}.{}.{}", cursor.at, cursor.position, cursor.fingerprint);
        let mac = self.seal("cursor", &json!([epoch, body]));
        format!("{body}.{mac}")
    }

    pub fn open(&self, epoch: &str, text: &str) -> Option<Cursor> {
        if text.len() > 200 {
            return None;
        }
        let (body, mac) = text.rsplit_once('.')?;
        if self.seal("cursor", &json!([epoch, body])) != mac {
            return None;
        }
        let mut parts = body.split('.');
        Some(Cursor {
            at: parts.next()?.parse().ok()?,
            position: parts.next()?.parse().ok()?,
            fingerprint: parts.next()?.to_owned(),
        })
    }
}

impl Default for Attention {
    fn default() -> Self {
        Self::with_clock(Box::new(now_ms))
    }
}

impl Attention {
    pub fn with_clock(clock: Box<Clock>) -> Self {
        Self {
            keys: Keys::default(),
            clock,
        }
    }

    fn reference(&self, kind: Kind, id: &str) -> String {
        self.keys.seal("row", &json!([kind, id]))
    }

    fn question(
        &self,
        db: &Storage,
        facts: &Facts,
        entry: &Entry<'_>,
    ) -> Result<Row, StorageError> {
        let q = entry.question;
        let route = if facts.editable(db, entry)? {
            Route::Decision
        } else {
            Route::OwnerTerminal
        };
        let (project, subject) = match &q.from {
            QuestionFrom::Agent(name) => (q.project.as_deref(), Some(name.as_str())),
            QuestionFrom::Thread(_) => entry
                .info
                .and_then(|info| info.label.as_deref())
                .and_then(|label| label.split_once('/'))
                .map_or((q.project.as_deref(), None), |(p, s)| (Some(p), Some(s))),
        };
        let members: Vec<_> = entry
            .members
            .iter()
            .map(|id| (*id, facts.seen(id)))
            .collect();
        // The urgency band is left out: only the clock moves it.
        let revision = self.keys.seal(
            "question",
            &json!([
                entry.id(),
                route,
                entry.group.map(|g| (&g.digest, &g.root)),
                members,
                question_seen(q),
                q.created_at,
                q.escalated_at,
                entry.waiting,
                entry.deadline,
                project,
                subject
            ]),
        );
        Ok(Row {
            kind: Kind::Question,
            reference: self.reference(Kind::Question, entry.id()),
            revision,
            project: label(project),
            subject: label(subject),
            members: members.len(),
            actor: "owner",
            state: "open",
            reason: entry.reason,
            since: parse_ms(&q.created_at),
            deadline: entry.deadline,
            expires: None,
            route,
            ids: match route {
                Route::Decision => vec![entry.id().to_owned()],
                Route::OwnerTerminal => entry.members.iter().map(|id| (*id).to_owned()).collect(),
            },
        })
    }

    fn proposal(&self, row: OwnerRow) -> Row {
        let (kind, state, reason) = if row.unknown {
            (Kind::Unknown, "unknown", "effectUnknown")
        } else {
            (Kind::Proposal, "pending", "approval")
        };
        Row {
            kind,
            reference: self.reference(kind, &row.id),
            revision: self.keys.seal(
                "proposal",
                &json!([row.id, row.agent, row.project, row.facts]),
            ),
            project: label(row.project.as_deref()),
            subject: label(Some(&row.agent)),
            members: 1,
            actor: "owner",
            state,
            reason,
            since: parse_ms(&row.created_at),
            deadline: None,
            // An effect that already started no longer expires.
            expires: (!row.unknown).then(|| parse_ms(&row.expires_at)).flatten(),
            route: Route::OwnerTerminal,
            ids: vec![row.id],
        }
    }

    /// The whole queue: priorities at `at`, membership and expiry at `now`.
    fn rows(&self, db: &Storage, at: i64, now: i64) -> Result<Vec<Row>, StorageError> {
        let (mut rows, pending): (Vec<_>, Vec<_>) = db
            .owner_rows(&iso_string(now))?
            .into_iter()
            .map(|row| self.proposal(row))
            .partition(|row| row.kind == Kind::Unknown);
        let facts = Facts::load(db)?;
        for entry in facts.ranked(at) {
            rows.push(self.question(db, &facts, &entry)?);
        }
        rows.extend(pending);
        Ok(rows)
    }

    fn page(&self, epoch: &str, rows: &[Row], at: i64, from: Option<&Cursor>) -> Value {
        let identities: Vec<_> = rows
            .iter()
            .map(|r| (&r.reference, &r.revision, r.route))
            .collect();
        let fingerprint = self.keys.seal("queue", &json!(identities));
        if from.is_some_and(|c| c.fingerprint != fingerprint || c.position >= rows.len()) {
            return stale();
        }
        let start = from.map_or(0, |c| c.position);
        let end = rows.len().min(start + PAGE);
        let totals = |kind: Kind| {
            let count = |rows: &[Row]| rows.iter().filter(|r| r.kind == kind).count();
            let (total, observed) = (count(rows), count(&rows[..end]));
            json!({"total":total,"observed":observed,"complete":total == observed})
        };
        let next = (end < rows.len()).then(|| {
            self.keys.issue(
                epoch,
                &Cursor {
                    at,
                    position: end,
                    fingerprint,
                },
            )
        });
        json!({
            "version":1, "state":"page", "instance":self.keys.instance, "epoch":epoch, "at":at,
            "totals":{
                "unknown":totals(Kind::Unknown),
                "question":totals(Kind::Question),
                "proposal":totals(Kind::Proposal),
            },
            "observed":end, "omitted":rows.len() - end, "rows":rows[start..end], "next":next,
        })
    }

    fn select(&self, db: &Storage, epoch: &str, wanted: &Selection, now: i64) -> CallResult<Value> {
        let rows = self.rows(db, now, now)?;
        let Some(row) = rows.iter().find(|r| {
            r.kind == wanted.kind
                && r.reference == wanted.reference
                && r.revision == wanted.revision
        }) else {
            return Ok(stale());
        };
        let editor = match row.route {
            Route::Decision => {
                let Some(revision) = decisions::open_revision(db, &row.ids[0])? else {
                    return Ok(stale());
                };
                Some(revision)
            }
            Route::OwnerTerminal => None,
        };
        Ok(json!({
            "version":1, "state":"selected", "instance":self.keys.instance, "epoch":epoch, "at":now,
            "row":row, "ids":row.ids, "editor":editor,
        }))
    }

    pub fn call(&self, db: &Storage, input: Option<Value>) -> CallResult<Value> {
        let req: Request =
            serde_json::from_value(input.unwrap_or_default()).map_err(|_| invalid())?;
        let shaped = req.epoch.len() <= 128
            && req.instance.as_ref().is_none_or(|id| hex(id, 32))
            && req
                .row
                .as_ref()
                .is_none_or(|r| hex(&r.reference, 64) && hex(&r.revision, 64))
            && match (&req.instance, &req.cursor, &req.row) {
                (None, None, None) => true,
                (Some(_), cursor, row) => cursor.is_some() != row.is_some(),
                _ => false,
            };
        if !shaped {
            return Err(invalid());
        }
        let now = (self.clock)();
        db.read_snapshot(|| {
            if req
                .instance
                .as_ref()
                .is_some_and(|id| *id != self.keys.instance)
                || db.journal_epoch()? != req.epoch
            {
                return Ok(stale());
            }
            if let Some(wanted) = &req.row {
                return self.select(db, &req.epoch, wanted, now);
            }
            let cursor = match &req.cursor {
                Some(text) => Some(self.keys.open(&req.epoch, text).ok_or_else(invalid)?),
                None => None,
            };
            if cursor.as_ref().is_some_and(|c| c.expired(now)) {
                return Ok(stale());
            }
            let at = cursor.as_ref().map_or(now, |c| c.at);
            let rows = self.rows(db, at, now)?;
            Ok(self.page(&req.epoch, &rows, at, cursor.as_ref()))
        })
    }
}
