//! The app's data directory: one writer at a time, readable only by its
//! owner, and never written by a build that doesn't know its schema.

use std::fmt;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::Path;

use rusqlite::{Connection, OpenFlags, ffi};

use crate::error::DbError;
use crate::{schema, vault};

pub const APP_ID: &str = "com.softcafesolution.loom";
const LOCK_FILE: &str = "loom.lock";

/// Why this process may read the app's data but not write it. Its text is
/// for a banner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadOnly {
    /// Another Loom holds the data directory.
    InUse,
    /// The database was last written by a newer Loom, whose data this
    /// build could damage.
    NewerSchema,
}

impl fmt::Display for ReadOnly {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InUse => {
                "Loom is already open in another window, so changes made here aren't saved."
            }
            Self::NewerSchema => {
                "This data was saved by a newer Loom, so changes made here aren't saved. Update Loom to edit it."
            }
        })
    }
}

/// The app's database for this process, and the lock that makes it the only
/// writer. Keep `lock` for as long as the connection is in use.
#[derive(Debug)]
pub struct AppData {
    pub conn: Connection,
    /// `None` when this process may write.
    pub read_only: Option<ReadOnly>,
    /// Why other users of this computer may be able to read the folder.
    pub exposed: Option<String>,
    pub lock: DataDirLock,
}

/// This process's claim on the data directory, released when dropped.
#[derive(Debug)]
pub struct DataDirLock {
    _file: Option<File>,
}

/// Opens the app's data in `data_dir`, creating it if needed: read-write
/// when no other Loom holds the directory and the schema is one this
/// build knows, read-only otherwise.
pub fn open_app_data(data_dir: &Path) -> rusqlite::Result<AppData> {
    create_private_dir(data_dir).map_err(|e| fs_error("create", data_dir, &e))?;
    let Some(lock) = lock(data_dir).map_err(|e| fs_error("lock", data_dir, &e))? else {
        return Ok(AppData {
            conn: open_read_only(data_dir)?,
            read_only: Some(ReadOnly::InUse),
            exposed: None,
            lock: DataDirLock { _file: None },
        });
    };
    let is_new = !data_dir.join(schema::DB_FILE).exists();
    let conn = schema::open(data_dir)?;
    if schema::is_newer(&conn)? {
        drop(conn);
        return Ok(AppData {
            conn: open_read_only(data_dir)?,
            read_only: Some(ReadOnly::NewerSchema),
            exposed: None,
            lock,
        });
    }
    if is_new {
        vault::set_required(&conn, true).map_err(into_sql)?;
    }
    let exposed = keep_others_out(&conn, data_dir).map_err(into_sql)?;
    Ok(AppData {
        conn,
        read_only: None,
        exposed,
        lock,
    })
}

fn into_sql(error: DbError) -> rusqlite::Error {
    match error {
        DbError::Sql(error) => error,
        other => rusqlite::Error::ToSqlConversionFailure(Box::new(other)),
    }
}

/// Limits a folder outside the user's profile to the user, once for each
/// place. Says why when it can't.
#[cfg(windows)]
fn keep_others_out(conn: &Connection, data_dir: &Path) -> Result<Option<String>, DbError> {
    use crate::folder_access::{FolderAccess, is_in_profile, limit_to_user};
    const LIMITED: &str = "folder_limited";
    if is_in_profile(data_dir) {
        return Ok(None);
    }
    let place = fs::canonicalize(data_dir)
        .unwrap_or_else(|_| data_dir.to_path_buf())
        .to_string_lossy()
        .into_owned();
    if vault::meta(conn, LIMITED)?.as_deref() == Some(place.as_str()) {
        return Ok(None);
    }
    Ok(match limit_to_user(data_dir) {
        Ok(FolderAccess::Limited) => {
            vault::set_meta(conn, LIMITED, &place)?;
            None
        }
        Ok(FolderAccess::SharedWithOtherFiles) => {
            Some("it holds other files too, so its permissions were left as they are".to_owned())
        }
        Err(e) => Some(format!("its permissions couldn't be limited ({e})")),
    })
}

/// Loom's files are created readable by their owner only.
#[cfg(not(windows))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "limiting a folder can fail on Windows"
)]
fn keep_others_out(_: &Connection, _: &Path) -> Result<Option<String>, DbError> {
    Ok(None)
}

/// The directory's lock, or `None` when another process holds it. A file
/// system without locks can't tell, and is treated as unshared.
fn lock(data_dir: &Path) -> io::Result<Option<DataDirLock>> {
    let file = private_file(&data_dir.join(LOCK_FILE))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(DataDirLock { _file: Some(file) })),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => {
            eprintln!("loom: cannot lock {}: {e}", data_dir.display());
            Ok(Some(DataDirLock { _file: None }))
        }
    }
}

fn open_read_only(data_dir: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(
        data_dir.join(schema::DB_FILE),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
}

/// Creates `dir` readable by its owner only, when it doesn't exist yet.
pub(crate) fn create_private_dir(dir: &Path) -> io::Result<()> {
    if dir.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(dir)?;
    restrict(dir, 0o700)
}

/// Opens `path` for writing, creating it readable by its owner only.
fn private_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.create(true).truncate(false).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// Limits `path` to its owner.
#[cfg(unix)]
pub(crate) fn restrict(path: &Path, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

/// Windows files take the rights of their folder: see [`keep_others_out`].
#[cfg(not(unix))]
pub(crate) fn restrict(_: &Path, _: u32) -> io::Result<()> {
    Ok(())
}

/// A file system failure on `path` as the error opening the database
/// reports, e.g. "cannot create /x: Permission denied".
pub(crate) fn fs_error(action: &str, path: &Path, error: &io::Error) -> rusqlite::Error {
    rusqlite::Error::SqliteFailure(
        ffi::Error::new(ffi::SQLITE_CANTOPEN),
        Some(format!("cannot {action} {}: {error}", path.display())),
    )
}
