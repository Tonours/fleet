//! A migrated database for the tests that only need one. Replaying every
//! migration takes half a second of CPU in a debug build, a copy takes 1 ms.
//! The unit tests of the library load this file too.
#![allow(dead_code)]

use fleet::storage::db::{MIGRATIONS, Storage, StorageError};
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// `Storage::open`, except that a missing file starts as a copy of a migrated
/// one. The copies share what a new file draws: its journal epoch and the date
/// of its pause flag. A test about the migrations, a first start or those two
/// values calls `Storage::open`.
pub fn open_storage(path: impl AsRef<Path>) -> Result<Storage, StorageError> {
    place_database(path.as_ref());
    Storage::open(path)
}

/// Puts a migrated database at `path`, in an existing folder, unless a file is there.
pub fn place_database(path: &Path) {
    if !path.exists() {
        fs::copy(migrated(), path).expect("copy the migrated database");
    }
}

/// The migrated file, shared by every test process of a build.
fn migrated() -> &'static Path {
    static MIGRATED: OnceLock<PathBuf> = OnceLock::new();
    MIGRATED.get_or_init(|| {
        let program = option_env!("CARGO_BIN_EXE_fleet")
            .map_or_else(std::env::current_exe, |fleet| Ok(fleet.into()))
            .expect("the program under test");
        let folder = option_env!("CARGO_TARGET_TMPDIR")
            .map_or_else(|| program.with_file_name(""), PathBuf::from);
        let mut hash = DefaultHasher::new();
        MIGRATIONS.hash(&mut hash);
        let path = folder.join(format!("fleet-{:016x}.sqlite", hash.finish()));
        if !is_newer(&path, &program) {
            migrate(&path, &folder);
        }
        path
    })
}

/// Whether `file` was made after `program` was built. The name only tells the
/// migrations, and `Storage::open` creates indexes besides them.
fn is_newer(file: &Path, program: &Path) -> bool {
    let date = |path: &Path| fs::metadata(path).and_then(|data| data.modified());
    matches!((date(file), date(program)), (Ok(made), Ok(built)) if made > built)
}

/// Makes the file at `path`. Several processes may do it at once: each one
/// renames a complete file.
fn migrate(path: &Path, folder: &Path) {
    fs::create_dir_all(folder).expect("create the folder of the migrated database");
    let draft = tempfile::tempdir_in(folder).expect("create the draft folder");
    let file = draft.path().join("fleet.sqlite");
    let storage = Storage::open(&file).expect("migrate a database");
    storage.close().expect("close the migrated database");
    fs::rename(&file, path).expect("publish the migrated database");
}
