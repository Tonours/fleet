//! Reads kept while the database stays as it was.
use super::*;
use std::any::Any;
use std::collections::HashMap;
use std::rc::Rc;

/// A quiet database would otherwise keep one result per key ever asked.
const MOST: usize = 256;

#[derive(Default)]
pub(crate) struct Reuse {
    version: i64,
    results: HashMap<(&'static str, String), Rc<dyn Any>>,
}

impl Storage {
    /// The result of `read` for `name` and `key`, read again only after another
    /// connection committed. `key` holds every input of `read` that is not in
    /// the database: a read that compares with the clock never comes here.
    ///
    /// Only a read-only connection reuses: SQLite's `data_version` does not move
    /// for the writes of the connection that asks.
    pub(crate) fn reuse<T: 'static, E: From<StorageError>>(
        &self,
        name: &'static str,
        key: impl Into<String>,
        read: impl FnOnce() -> Result<T, E>,
    ) -> Result<Rc<T>, E> {
        if self.reuse.is_none() {
            return Ok(Rc::new(read()?));
        }
        // Read before the result: a commit in between leaves the result under
        // the older version, so the next read drops it.
        let version = self.board_version()?;
        let key = (name, key.into());
        if let Some(kept) = self.reuse_at(version)
            && let Some(result) = kept.results.get(&key)
            && let Ok(result) = Rc::clone(result).downcast::<T>()
        {
            return Ok(result);
        }
        let result = Rc::new(read()?);
        if let Some(mut kept) = self.reuse_at(version) {
            if kept.results.len() >= MOST {
                kept.results.clear();
            }
            kept.results.insert(key, Rc::clone(&result) as Rc<dyn Any>);
        }
        Ok(result)
    }

    /// `reuse` for a `read` that compares stored moments with `at`. `next` is the
    /// first stored moment past `at`: until then, no row enters or leaves the result.
    /// Without it the result still serves, and is read again the next time.
    pub(crate) fn reuse_until<A, T, E>(
        &self,
        name: &'static str,
        key: impl Into<String>,
        at: &A,
        next: impl Fn() -> Result<Option<A>, E>,
        read: impl Fn() -> Result<T, E>,
    ) -> Result<Rc<T>, E>
    where
        A: Clone + PartialOrd + 'static,
        T: 'static,
        E: From<StorageError>,
    {
        if self.reuse.is_none() {
            return Ok(Rc::new(read()?));
        }
        let key = key.into();
        let fresh = std::cell::Cell::new(false);
        let known = || {
            self.reuse(name, key.clone(), || {
                fresh.set(true);
                Ok::<_, E>((at.clone(), next().ok(), Rc::new(read()?)))
            })
        };
        let kept = known()?;
        let (from, until, _) = &*kept;
        let holds = |until: &Option<A>| until.as_ref().is_none_or(|until| at < until);
        if fresh.get() || (from <= at && until.as_ref().is_some_and(holds)) {
            return Ok(Rc::clone(&kept.2));
        }
        if let Some(kept) = &self.reuse {
            kept.borrow_mut().results.remove(&(name, key.clone()));
        }
        Ok(Rc::clone(&known()?.2))
    }

    /// `reuse_until` for the rows that `oldest` dates at `since` or later.
    pub(crate) fn reuse_since<T: 'static>(
        &self,
        name: &'static str,
        key: impl Into<String>,
        since: &str,
        oldest: &'static str,
        read: impl Fn() -> Result<T, StorageError>,
    ) -> Result<Rc<T>, StorageError> {
        let next = || {
            self.with("read the oldest row shown", |conn| {
                Ok(query_value(conn, oldest, [since])?.flatten())
            })
        };
        self.reuse_until(name, key, &since.to_string(), next, read)
    }

    fn reuse_at(&self, version: i64) -> Option<std::cell::RefMut<'_, Reuse>> {
        let mut kept = self.reuse.as_ref()?.borrow_mut();
        if kept.version != version {
            *kept = Reuse {
                version,
                results: HashMap::new(),
            };
        }
        Some(kept)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::open_storage;
    use std::cell::Cell;

    fn shared() -> (tempfile::TempDir, Storage, Storage) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fleet.sqlite");
        let writer = open_storage(&path).unwrap();
        let reader = Storage::open_read_only(&path).unwrap();
        (dir, writer, reader)
    }

    fn paused(storage: &Storage, reads: &Cell<u32>) -> bool {
        *storage
            .reuse("paused", "", || {
                reads.set(reads.get() + 1);
                storage.paused()
            })
            .unwrap()
    }

    #[test]
    fn a_read_only_connection_reads_again_after_each_commit() {
        let (_dir, writer, reader) = shared();
        let reads = Cell::new(0);
        assert!(!paused(&reader, &reads));
        assert!(!paused(&reader, &reads));
        assert_eq!(reads.get(), 1);
        writer.set_paused(true).unwrap();
        assert!(paused(&reader, &reads));
        assert_eq!(reads.get(), 2);
    }

    #[test]
    fn a_connection_that_writes_keeps_nothing() {
        let (_dir, writer, _reader) = shared();
        let reads = Cell::new(0);
        assert!(!paused(&writer, &reads));
        writer.set_paused(true).unwrap();
        assert!(paused(&writer, &reads));
        assert_eq!(reads.get(), 2);
    }

    #[test]
    fn a_dated_result_lasts_until_the_next_stored_moment() {
        let (_dir, _writer, reader) = shared();
        let stored = [10, 20];
        let reads = Cell::new(0);
        let passed = |at: i64| {
            *reader
                .reuse_until::<_, _, StorageError>(
                    "passed",
                    "",
                    &at,
                    || Ok(stored.into_iter().find(|moment| *moment > at)),
                    || {
                        reads.set(reads.get() + 1);
                        Ok(stored.iter().filter(|moment| **moment <= at).count())
                    },
                )
                .unwrap()
        };
        assert_eq!([passed(12), passed(19)], [1, 1]);
        assert_eq!(reads.get(), 1);
        assert_eq!([passed(20), passed(500)], [2, 2]);
        assert_eq!(reads.get(), 2);
        // The clock went back.
        assert_eq!(passed(5), 0);
    }

    #[test]
    fn a_moment_that_cannot_be_read_costs_one_read_each_time() {
        let (_dir, _writer, reader) = shared();
        let reads = Cell::new(0);
        let count = || {
            *reader
                .reuse_until(
                    "undated",
                    "",
                    &1,
                    || Err(StorageError::new("undated")),
                    || {
                        reads.set(reads.get() + 1);
                        Ok::<_, StorageError>(reads.get())
                    },
                )
                .unwrap()
        };
        assert_eq!([count(), count()], [1, 2]);
    }

    #[test]
    fn lists_that_read_alike_once_joined_keep_their_own_result() {
        let (dir, _writer, reader) = shared();
        rusqlite::Connection::open(dir.path().join("fleet.sqlite"))
            .unwrap()
            .execute_batch(
                "INSERT INTO threads (id,project,slug,dir,task,state,created_by,created_at,updated_at)
                 VALUES ('a','api','a','/tmp','read','working','owner','2026','2026');
                 INSERT INTO work_results VALUES ('a','check','tests','rev','Tests',1,1);",
            )
            .unwrap();
        let known = |ids: &[&str]| reader.known_results(ids, 2, false).unwrap().len();
        assert_eq!(known(&["a b", "c"]), 0);
        assert_eq!(known(&["a", "b c"]), 1);
    }

    #[test]
    fn a_moment_that_cannot_be_read_does_not_hide_the_result() {
        let (dir, _writer, reader) = shared();
        rusqlite::Connection::open(dir.path().join("fleet.sqlite"))
            .unwrap()
            .execute_batch(
                "INSERT INTO threads (id,project,slug,dir,task,state,created_by,created_at,updated_at)
                 VALUES ('a','api','a','/tmp','read','working','owner','2026','2026');
                 INSERT INTO work_results VALUES ('a','check','tests','rev','Tests',1,1);
                 INSERT INTO work_results VALUES ('a','check','other','rev','Other',NULL,'bad');
                 INSERT INTO work_results VALUES ('a','ci','later','rev','Later',NULL,5);",
            )
            .unwrap();
        let shown = |now| {
            reader.known_results(&["a"], now, false).unwrap()["a"]
                .label
                .clone()
        };
        assert_eq!([shown(2), shown(5), shown(6)], ["Tests", "Later", "Later"]);
    }
}
