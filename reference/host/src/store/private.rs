//! Owner-only creation of a database file and the directories above it.
//!
//! A world's database holds every recorded body, including `sender_only` and `addressed`
//! messages, and the exact request bytes kept for retries. On Unix a missing directory is
//! created with mode `0700` and a missing database file with mode `0600` before SQLite opens
//! it; SQLite gives its `-wal` and `-shm` files the database file's mode. An existing file or
//! directory keeps the mode its operator chose. On other systems the file inherits the
//! directory's access control, so put it under the operator's own profile.

use std::io;
use std::path::Path;

/// Create `path`'s missing parent directories and, when absent, an empty `path`, owner-only.
pub(crate) fn prepare_database_path(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        create_private_dirs(parent)?;
    }
    create_private_file(path)
}

#[cfg(unix)]
fn create_private_dirs(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
}

#[cfg(not(unix))]
fn create_private_dirs(path: &Path) -> io::Result<()> {
    std::fs::create_dir_all(path)
}

#[cfg(unix)]
fn create_private_file(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
    {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(not(unix))]
fn create_private_file(_path: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::prepare_database_path;

    #[test]
    fn an_existing_file_is_kept_and_a_file_as_parent_is_an_error() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("world.sqlite");
        prepare_database_path(&path).expect("created");
        prepare_database_path(&path).expect("an existing file is kept");
        assert!(path.is_file());
        let blocked = dir.path().join("world.sqlite").join("nested.sqlite");
        assert!(prepare_database_path(&blocked).is_err());
    }
}
