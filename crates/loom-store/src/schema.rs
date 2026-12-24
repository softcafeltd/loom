use std::path::Path;

use rusqlite::Connection;

use crate::data_dir::{create_private_dir, fs_error, restrict};

pub(crate) const DB_FILE: &str = "loom.db";

const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/1__baseline.sql"),
    include_str!("../migrations/2__graphql_schemas.sql"),
    include_str!("../migrations/3__collection_reviews.sql"),
    include_str!("../migrations/4__sealed_content.sql"),
];

const APPLICATION_ID: i32 = 0x4C4F_4F4D;
const UNMARKED: i32 = 0;
const LAST_PRE_BASELINE_VERSION: i64 = 19;

/// Opens (creating if needed) `loom.db` in `data_dir` and brings its
/// schema up to date. The database holds credentials, so it and its
/// journal are readable by their owner only.
pub fn open(data_dir: &Path) -> rusqlite::Result<Connection> {
    create_private_dir(data_dir).map_err(|e| fs_error("create", data_dir, &e))?;
    let path = data_dir.join(DB_FILE);
    let mut conn = Connection::open(&path)?;
    // Before the journal exists: SQLite gives it the database's mode.
    restrict(&path, 0o600).map_err(|e| fs_error("protect", &path, &e))?;
    // In WAL mode NORMAL keeps the database consistent through a crash and
    // skips the fsync on every commit; only the last commits can be lost.
    conn.execute_batch(
        "PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA secure_delete = ON;",
    )?;
    for journal in ["-wal", "-shm"] {
        let journal = data_dir.join(format!("{DB_FILE}{journal}"));
        if journal.exists() {
            restrict(&journal, 0o600).map_err(|e| fs_error("protect", &journal, &e))?;
        }
    }
    migrate(&mut conn)?;
    Ok(conn)
}

/// Whether the database was written by a build with migrations this one
/// lacks.
pub(crate) fn is_newer(conn: &Connection) -> rusqlite::Result<bool> {
    let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    Ok(usize::try_from(version).is_ok_and(|v| v > MIGRATIONS.len()))
}

/// A new in-memory database with today's schema.
pub(crate) fn open_in_memory() -> rusqlite::Result<Connection> {
    let mut conn = Connection::open_in_memory()?;
    conn.execute_batch("PRAGMA foreign_keys = ON;")?;
    migrate(&mut conn)?;
    Ok(conn)
}

pub(crate) fn migrate(conn: &mut Connection) -> rusqlite::Result<()> {
    adopt_pre_baseline_database(conn)?;
    apply(conn, MIGRATIONS)
}

fn adopt_pre_baseline_database(conn: &mut Connection) -> rusqlite::Result<()> {
    let application_id: i32 = conn.pragma_query_value(None, "application_id", |r| r.get(0))?;
    let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if application_id != UNMARKED || version != LAST_PRE_BASELINE_VERSION {
        return Ok(());
    }
    let tx = conn.transaction()?;
    tx.pragma_update(None, "application_id", APPLICATION_ID)?;
    tx.pragma_update(None, "user_version", 1)?;
    tx.commit()
}

fn apply(conn: &mut Connection, migrations: &[&str]) -> rusqlite::Result<()> {
    let applied: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    for (version, sql) in (1_i64..)
        .zip(migrations)
        .skip_while(|(version, _)| *version <= applied)
    {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn latest() -> i64 {
        i64::try_from(MIGRATIONS.len()).unwrap()
    }

    fn user_version(conn: &Connection) -> i64 {
        conn.pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn full_text_search_is_not_compiled_in() {
        let conn = Connection::open_in_memory().unwrap();
        for module in ["fts3", "fts4", "fts5"] {
            let created =
                conn.execute_batch(&format!("CREATE VIRTUAL TABLE t USING {module}(body)"));
            assert!(created.is_err(), "{module} is available");
        }
    }

    #[test]
    fn a_fresh_database_gets_every_migration() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        assert_eq!(user_version(&conn), latest());
    }

    #[test]
    fn migrating_twice_changes_nothing() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        migrate(&mut conn).unwrap();
        assert_eq!(user_version(&conn), latest());
    }

    #[test]
    fn a_database_from_before_the_baseline_is_adopted_with_its_rows() {
        let mut conn = Connection::open_in_memory().unwrap();
        apply(&mut conn, &MIGRATIONS[..1]).unwrap();
        conn.execute_batch(
            "INSERT INTO collections (id, name, created_at) VALUES ('kept', 'Kept', 1);
             PRAGMA application_id = 0;
             PRAGMA user_version = 19;",
        )
        .unwrap();

        migrate(&mut conn).unwrap();

        assert_eq!(user_version(&conn), latest());
        assert!(!is_newer(&conn).unwrap());
        let name: String = conn
            .query_row("SELECT name FROM collections", [], |r| r.get(0))
            .unwrap();
        assert_eq!(name, "Kept");
    }

    #[test]
    fn a_marked_database_at_the_same_version_number_is_not_adopted() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        conn.pragma_update(None, "user_version", LAST_PRE_BASELINE_VERSION)
            .unwrap();

        migrate(&mut conn).unwrap();

        assert_eq!(user_version(&conn), LAST_PRE_BASELINE_VERSION);
        assert!(is_newer(&conn).unwrap());
    }

    #[test]
    fn a_newer_database_is_left_alone() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        let newer = latest() + 5;
        conn.pragma_update(None, "user_version", newer).unwrap();
        migrate(&mut conn).unwrap();
        assert_eq!(user_version(&conn), newer);
    }

    #[test]
    fn a_failed_step_rolls_back_and_keeps_the_version() {
        let mut conn = Connection::open_in_memory().unwrap();
        let steps = [
            "CREATE TABLE first (id TEXT)",
            "CREATE TABLE second (id TEXT); CREATE TABLE first (id TEXT)",
        ];

        assert!(apply(&mut conn, &steps).is_err());

        assert_eq!(user_version(&conn), 1);
        let second: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name = 'second'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(second, 0);
    }
}
