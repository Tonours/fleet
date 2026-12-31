//! Background writes that commit without waiting for the disk.
use super::*;

impl Storage {
    /// [`Storage::with`] for a write that nobody waits for. The commit reaches
    /// the log but not yet the disk: a crash of the daemon loses nothing, a power
    /// cut or a kernel crash can lose the write until the next synced commit.
    /// Never for a write that answers somebody or that must not be lost.
    ///
    /// Every other write needs `synchronous = FULL`, so it is back before this
    /// returns or unwinds, or the connection is closed.
    pub(super) fn with_unsynced<T>(
        &self,
        what: &str,
        body: impl FnOnce(&Connection) -> Res<T>,
    ) -> Result<T, StorageError> {
        self.with(what, |conn| {
            Ok(conn.execute_batch("PRAGMA synchronous = NORMAL")?)
        })?;
        let unwinding = FullAgain(self);
        let result = self.with(what, body);
        std::mem::forget(unwinding);
        self.full_again()?;
        result
    }

    /// SQLite refuses to change the level inside a transaction, which a panic in
    /// the body leaves open: roll it back first.
    fn full_again(&self) -> Result<(), StorageError> {
        let full = self.with("sync every commit again", |conn| {
            if !conn.is_autocommit() {
                conn.execute_batch("ROLLBACK")?;
            }
            Ok(conn.execute_batch("PRAGMA synchronous = FULL")?)
        });
        if full.is_err() {
            drop(self.conn.borrow_mut().take());
        }
        full
    }
}

/// Restores `FULL` when the body panics.
struct FullAgain<'a>(&'a Storage);

impl Drop for FullAgain<'_> {
    fn drop(&mut self) {
        let _ = self.0.full_again();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::open_storage;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    const FULL: i64 = 2;
    const NORMAL: i64 = 1;

    fn level(conn: &Connection) -> i64 {
        conn.query_row("PRAGMA synchronous", [], |row| row.get(0))
            .unwrap()
    }

    fn note(conn: &Connection, text: &str) -> Res<()> {
        assert_eq!(level(conn), NORMAL);
        execute(
            conn,
            "INSERT INTO journal(at,kind,subject,text) VALUES ('2000','test','s',?)",
            params![text],
        )?;
        Ok(())
    }

    #[test]
    fn every_way_out_of_an_unsynced_write_syncs_the_next_commit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fleet.sqlite");
        let store = open_storage(&path).unwrap();
        let raw = Connection::open(&path).unwrap();
        raw.execute_batch(
            "CREATE TABLE parent(id INTEGER PRIMARY KEY);
             CREATE TABLE child(parent INTEGER REFERENCES parent(id) DEFERRABLE INITIALLY DEFERRED);",
        )
        .unwrap();
        let kept = || -> Vec<String> {
            let mut rows = raw
                .prepare("SELECT text FROM journal WHERE kind = 'test' ORDER BY rowid")
                .unwrap();
            let rows = rows.query_map([], |row| row.get(0)).unwrap();
            rows.collect::<Result<_, _>>().unwrap()
        };
        let full = |after: &str| {
            assert_eq!(store.settings().unwrap().synchronous, FULL, "after {after}");
        };

        store
            .with_unsynced("commit", |conn| {
                transaction(conn, true, || note(conn, "committed"))
            })
            .unwrap();
        full("a commit");

        let error = store.with_unsynced("sql error", |conn| {
            transaction(conn, true, || {
                note(conn, "sql error")?;
                Ok(conn.execute_batch("INSERT INTO missing VALUES (1)")?)
            })
        });
        assert!(error.is_err());
        full("an SQL error");

        let error = store.with_unsynced("failed commit", |conn| {
            transaction(conn, true, || {
                note(conn, "failed commit")?;
                Ok(conn.execute_batch("INSERT INTO child VALUES (7)")?)
            })
        });
        assert!(error.unwrap_err().to_string().contains("FOREIGN KEY"));
        full("a failed COMMIT");

        let panicked = catch_unwind(AssertUnwindSafe(|| {
            store.with_unsynced("panic", |conn| {
                transaction(conn, true, || -> Res<()> {
                    note(conn, "panic")?;
                    panic!("in the middle of the write")
                })
            })
        }));
        assert!(panicked.is_err());
        full("a panic");

        let inside = store.snapshot(true, || store.with_unsynced("nested", |_| Ok(())));
        assert!(inside.is_err());
        full("a refusal inside a transaction");

        assert_eq!(kept(), ["committed"]);
    }

    #[test]
    fn a_connection_that_cannot_sync_again_is_closed() {
        let dir = tempfile::tempdir().unwrap();
        let store = open_storage(dir.path().join("fleet.sqlite")).unwrap();
        let refused = store.with_unsynced("refuse the next pragma", |conn| {
            // SAFETY: the handle is open for the whole call.
            unsafe {
                rusqlite::ffi::sqlite3_limit(
                    conn.handle(),
                    rusqlite::ffi::SQLITE_LIMIT_SQL_LENGTH,
                    10,
                );
            }
            Ok(())
        });
        assert!(
            refused
                .unwrap_err()
                .to_string()
                .contains("sync every commit again")
        );
        let later = store.set_subscription(&Subscription {
            thread: "t".into(),
            source: "linear".into(),
            key: "k".into(),
            following: true,
        });
        assert!(later.unwrap_err().to_string().contains("not open"));
    }

    #[test]
    fn only_the_health_counts_and_the_last_input_skip_the_sync() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fleet.sqlite");
        let store = open_storage(&path).unwrap();
        let raw = Connection::open(&path).unwrap();
        raw.execute_batch(
            "CREATE TABLE levels(name TEXT, level INTEGER);
             CREATE TRIGGER t1 AFTER INSERT ON health_buckets BEGIN INSERT INTO levels SELECT 'health', synchronous FROM pragma_synchronous; END;
             CREATE TRIGGER t2 AFTER UPDATE ON fleet_state BEGIN INSERT INTO levels SELECT 'seen', synchronous FROM pragma_synchronous; END;
             CREATE TRIGGER t3 AFTER INSERT ON briefs BEGIN INSERT INTO levels SELECT 'brief', synchronous FROM pragma_synchronous; END;",
        )
        .unwrap();
        let recorder = crate::health::Recorder::default();
        store.set_health_recorder(recorder.clone()).unwrap();
        recorder.loop_delay(Duration::from_millis(5));
        store.flush_health().unwrap();
        store.set_owner_seen_at("2026-12-31T00:00:00.000Z").unwrap();
        store
            .record_brief(&NewBrief {
                id: "b".into(),
                since: "2026-12-31T00:00:00.000Z".into(),
                until: "2026-12-31T08:00:00.000Z".into(),
                created_at: "2026-12-31T08:00:00.000Z".into(),
                changes: Vec::new(),
                status: BriefStatus::Done,
                note: String::new(),
                seen_at: "2026-12-31T08:00:00.000Z".into(),
            })
            .unwrap();
        let mut rows = raw
            .prepare("SELECT name, level FROM levels ORDER BY rowid")
            .unwrap();
        let rows: Vec<(String, i64)> = rows
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let expected = [
            ("health", NORMAL),
            ("seen", NORMAL),
            ("brief", FULL),
            ("seen", FULL),
        ];
        assert_eq!(
            rows,
            expected.map(|(name, level)| (name.to_string(), level))
        );
    }
}
