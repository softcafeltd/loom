//! Moves the content of a database into the sealed form of today, one table
//! at a time. A conversion that is interrupted goes on at the next start.

use std::borrow::Cow;

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{DbError, atomically};
use crate::vault::{Place, Sealer};
use crate::{collections, environments, globals, groups, proxy_rules, requests};

/// A table whose `columns` are sealed as a whole.
struct SealedTable {
    name: &'static str,
    /// The SQL that names a row, as the table's own module does.
    row: &'static str,
    columns: &'static [&'static str],
}

const SEALED_TABLES: [SealedTable; 7] = [
    SealedTable {
        name: "history",
        row: "id",
        columns: &["url", "request_json"],
    },
    SealedTable {
        name: "runs",
        row: "id",
        columns: &["summary_json"],
    },
    SealedTable {
        name: "run_items",
        row: "run_id || '/' || seq",
        columns: &["outcome_json"],
    },
    SealedTable {
        name: "load_runs",
        row: "id",
        columns: &["plan_json", "summary_json", "series_json"],
    },
    SealedTable {
        name: "baselines",
        row: "request_id || '/' || env_id",
        columns: &["snapshot_json"],
    },
    SealedTable {
        name: "session",
        row: "'current'",
        columns: &["data"],
    },
    SealedTable {
        name: "proxy_ca",
        row: "'1'",
        columns: &["key_sealed"],
    },
];

type Seal = fn(&Connection) -> Result<(), DbError>;

const COMPACTED: &str = "compacted";

/// Whether everything in the database has today's sealed form, and no page
/// of the file keeps an older one.
pub(crate) fn is_done(conn: &Connection) -> Result<bool, DbError> {
    is_step_done(conn, COMPACTED)
}

fn is_step_done(conn: &Connection, step: &str) -> Result<bool, DbError> {
    let has_table: bool = conn.query_row(
        "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'sealed_content'",
        [],
        |r| r.get(0),
    )?;
    Ok(has_table
        && conn
            .query_row(
                "SELECT 1 FROM sealed_content WHERE step = ?1",
                [step],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
}

fn finish_step(conn: &Connection, step: &str) -> Result<(), DbError> {
    conn.execute("INSERT INTO sealed_content (step) VALUES (?1)", [step])?;
    Ok(())
}

/// Seals what isn't sealed yet, with the vault registered for `conn`.
pub(crate) fn run(conn: &Connection) -> Result<(), DbError> {
    let steps: [(&str, Seal); 6] = [
        ("collections", |conn| {
            collections::all(conn)?
                .iter()
                .try_for_each(|collection| collections::upsert(conn, collection))
        }),
        ("groups", |conn| {
            groups::all(conn)?
                .iter()
                .try_for_each(|group| groups::set_auth(conn, &group.id, &group.auth))
        }),
        ("requests", |conn| {
            requests::all(conn)?
                .iter()
                .try_for_each(|request| requests::upsert(conn, request))
        }),
        ("environments", |conn| {
            environments::all(conn)?
                .iter()
                .try_for_each(|environment| environments::save(conn, environment))
        }),
        ("globals", |conn| globals::save(conn, &globals::load(conn)?)),
        ("proxy_rules", |conn| {
            proxy_rules::replace(conn, &proxy_rules::all(conn)?)
        }),
    ];
    for (step, seal) in steps {
        once(conn, step, || seal(conn))?;
    }
    for table in &SEALED_TABLES {
        once(conn, table.name, || seal_table(conn, table))?;
    }
    if !is_done(conn)? {
        conn.execute_batch(
            "PRAGMA wal_checkpoint(TRUNCATE); VACUUM; PRAGMA wal_checkpoint(TRUNCATE);",
        )?;
        finish_step(conn, COMPACTED)?;
    }
    Ok(())
}

fn once(
    conn: &Connection,
    step: &str,
    work: impl FnOnce() -> Result<(), DbError>,
) -> Result<(), DbError> {
    if is_step_done(conn, step)? {
        return Ok(());
    }
    atomically(conn, || {
        work()?;
        finish_step(conn, step)
    })
}

fn seal_table(conn: &Connection, table: &SealedTable) -> Result<(), DbError> {
    let sealer = Sealer::for_connection(conn);
    let SealedTable { name, row, columns } = table;
    let ids = conn
        .prepare(&format!("SELECT rowid FROM {name}"))?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<i64>>>()?;
    for column in *columns {
        let mut read = conn.prepare(&format!(
            "SELECT {row}, {column} FROM {name} WHERE rowid = ?1"
        ))?;
        let mut write =
            conn.prepare(&format!("UPDATE {name} SET {column} = ?2 WHERE rowid = ?1"))?;
        for id in &ids {
            let (row, stored): (String, String) =
                read.query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            let place = Place::new(name, &row, column);
            let sealed = match sealer.open_text(place, &stored) {
                Ok(text) => sealer.text(place, &text).map(Cow::into_owned)?,
                Err(error) => {
                    eprintln!("loom: a row of {name} stays as it is: {error}");
                    continue;
                }
            };
            write.execute(params![id, sealed])?;
        }
    }
    Ok(())
}
