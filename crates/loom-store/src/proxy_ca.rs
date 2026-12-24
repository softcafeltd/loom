//! The capture proxy's certificate authority. Its private key is only ever
//! stored sealed: a system may trust what it signs.

use std::path::Path;

use loom_core::capture::ProxyCa;
use rusqlite::{Connection, OptionalExtension, params};

use crate::error::DbError;
use crate::vault::{self, Place};

const KEY: Place<'static> = Place::new("proxy_ca", "1", "key_sealed");

/// Tells the authorities of several data directories apart.
pub fn proxy_ca_name(data_dir: &Path) -> String {
    let id = vault::account_for(data_dir);
    format!("Loom Local Proxy CA {}", id.get(..8).unwrap_or(&id))
}

pub fn load_proxy_ca(conn: &Connection) -> Result<Option<ProxyCa>, DbError> {
    let Some(mut ca) = read(conn)? else {
        return Ok(None);
    };
    let vault = vault::for_connection(conn).ok_or(DbError::NeedsVault)?;
    ca.key_pem = vault.unseal(KEY, &ca.key_pem)?;
    Ok(Some(ca))
}

/// Keeps `ca` instead of any earlier one.
pub fn save_proxy_ca(conn: &Connection, ca: &ProxyCa) -> Result<(), DbError> {
    let vault = vault::for_connection(conn).ok_or(DbError::NeedsVault)?;
    let key = vault.seal(KEY, &ca.key_pem)?;
    conn.execute(
        "INSERT OR REPLACE INTO proxy_ca (id, name, cert_pem, key_sealed, created_at) \
         VALUES (1, ?1, ?2, ?3, ?4)",
        params![ca.name, ca.cert_pem, key, ca.created_at],
    )?;
    Ok(())
}

fn read(conn: &Connection) -> Result<Option<ProxyCa>, DbError> {
    Ok(conn
        .query_row(
            "SELECT name, cert_pem, key_sealed, created_at FROM proxy_ca WHERE id = 1",
            [],
            |r| {
                Ok(ProxyCa {
                    name: r.get(0)?,
                    cert_pem: r.get(1)?,
                    key_pem: r.get(2)?,
                    created_at: r.get(3)?,
                })
            },
        )
        .optional()?)
}
