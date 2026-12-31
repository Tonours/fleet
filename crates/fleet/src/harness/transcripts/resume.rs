//! Where a reader of an append-only transcript stopped, and whether the file
//! still goes on from there.

use std::fs::{File, Metadata};
use std::os::unix::fs::{FileExt, MetadataExt};

/// The bytes kept before the point of return. Claude Code closes every line
/// with the same session fields, a few hundred bytes long: a shorter tail
/// would take a file cut and grown again for the one that was read.
const TAIL_BYTES: usize = 4096;

/// One version of a file: device, inode, both times, length.
pub(super) type Stamp = (u64, u64, i64, i64, i64, i64, u64);

pub(super) fn stamp(m: &Metadata) -> Stamp {
    (
        m.dev(),
        m.ino(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
        m.len(),
    )
}

/// A point of return in a transcript and the bytes that stood before it.
#[derive(Clone, Default)]
pub(super) struct Mark {
    pub offset: u64,
    tail: Vec<u8>,
}

impl Mark {
    /// A point no byte vouches for yet: it only holds once `advance` moved it.
    pub fn at(offset: u64) -> Self {
        Self {
            offset,
            tail: Vec::new(),
        }
    }

    /// Moves past `bytes`, which were read at `offset`.
    pub fn advance(&mut self, bytes: &[u8]) {
        self.offset += bytes.len() as u64;
        let bytes = &bytes[bytes.len().saturating_sub(TAIL_BYTES)..];
        let excess = (self.tail.len() + bytes.len()).saturating_sub(TAIL_BYTES);
        self.tail.drain(..excess);
        self.tail.extend_from_slice(bytes);
    }

    /// Whether `file`, read at version `old`, only grew up to version `now`.
    /// The harnesses append, so a line changed far before the mark by the same
    /// writes that made the file longer goes unseen.
    pub fn continues(&self, file: &File, old: Stamp, now: Stamp) -> bool {
        if old.0 != now.0 || old.1 != now.1 || old.6 >= now.6 || (old.2, old.3) > (now.2, now.3) {
            return false;
        }
        let mut found = vec![0; self.tail.len()];
        !self.tail.is_empty()
            && file
                .read_exact_at(&mut found, self.offset - self.tail.len() as u64)
                .is_ok()
            && found == self.tail
    }
}

#[test]
fn a_file_cut_and_grown_again_does_not_continue() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    let closing = "c".repeat(600);
    let line = |said: &str| format!("{{\"said\":\"{said}\",\"session\":\"{closing}\"}}\n");
    let read = |text: &str| {
        std::fs::write(&path, text).unwrap();
        let file = File::open(&path).unwrap();
        let version = stamp(&file.metadata().unwrap());
        (file, version)
    };
    let first = line("one") + &line("two");
    let mut mark = Mark::default();
    mark.advance(first.as_bytes());
    let (_, old) = read(&first);
    let (file, now) = read(&(line("one") + &line("six") + &line("three")));
    assert!(!mark.continues(&file, old, now));
    let (file, now) = read(&(first.clone() + &line("three")));
    assert!(mark.continues(&file, old, now));
    assert!(!mark.continues(&file, now, now), "nothing was added");
    assert!(
        !Mark::at(4).continues(&file, old, now),
        "no byte to compare"
    );
}
