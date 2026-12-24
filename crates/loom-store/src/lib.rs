//! Loom's SQLite persistence: collections, groups, requests,
//! environments, history and the session blob.
//!
//! [`SqliteStore`] implements the storage ports of `loom_core::store`,
//! and [`StoreThread`] runs one off the caller's thread. The free functions
//! over a [`Connection`] are for callers that hold one.
//!
//! Every multi-statement write runs in one savepoint, so it either lands
//! whole or not at all.

mod api_specs;
mod baselines;
mod collections;
mod data_dir;
mod environments;
mod error;
mod flows;
#[cfg(windows)]
mod folder_access;
mod globals;
mod graphql_schemas;
mod groups;
mod history;
mod load_runs;
mod mocks;
mod policy;
mod proxy_ca;
mod proxy_rules;
mod requests;
mod reviews;
mod rows;
mod runs;
mod schema;
mod sealing;
mod session;
mod sqlite;
mod thread;
pub mod vault;

use std::borrow::Cow;

use loom_core::domain::collection::{Collection, SavedRequest};
use loom_core::domain::environment::AppEnvironment;
use loom_core::domain::graphql_schema::GraphqlSchema;
use loom_core::domain::group::Group;
use loom_core::domain::history::{HISTORY_BODY_LIMIT, HistoryEntry, HistorySummary};
use loom_core::store::StoreError;
use serde::Serialize;
use serde::de::DeserializeOwned;

pub use data_dir::{APP_ID, AppData, DataDirLock, ReadOnly, open_app_data};
pub use error::DbError;
pub use policy::{policy_file, policy_of_this_computer};
pub use proxy_ca::{load_proxy_ca, proxy_ca_name, save_proxy_ca};
pub use rusqlite::Connection;
pub use schema::open;
pub use sqlite::SqliteStore;
pub use thread::StoreThread;

impl From<DbError> for StoreError {
    fn from(e: DbError) -> Self {
        Self::new(e.to_string())
    }
}

/// The schema kept for `endpoint` in a collection, or outside of any.
pub fn graphql_schema(
    conn: &Connection,
    collection_id: Option<&str>,
    endpoint: &str,
) -> Result<Option<GraphqlSchema>, DbError> {
    graphql_schemas::of(conn, collection_id, endpoint)
}

/// Every collection, oldest first.
pub fn get_collections(conn: &Connection) -> Result<Vec<Collection>, DbError> {
    collections::all(conn)
}

/// Adds a collection; its id must be new.
pub fn create_collection(conn: &Connection, c: &Collection) -> Result<(), DbError> {
    collections::insert(conn, c)
}

/// Deletes a collection with every group and request inside it.
pub fn delete_collection(conn: &Connection, id: &str) -> Result<(), DbError> {
    collections::delete(conn, id)
}

/// Every group, by manual order then insertion order.
pub fn get_groups(conn: &Connection) -> Result<Vec<Group>, DbError> {
    groups::all(conn)
}

/// Adds a group; its id must be new.
pub fn create_group(conn: &Connection, g: &Group) -> Result<(), DbError> {
    groups::insert(conn, g)
}

/// Deletes a group with every group and request under it.
pub fn delete_group(conn: &Connection, id: &str) -> Result<(), DbError> {
    groups::delete(conn, id)
}

/// Every environment, by name.
pub fn get_environments(conn: &Connection) -> Result<Vec<AppEnvironment>, DbError> {
    environments::all(conn)
}

/// Inserts or replaces an environment. Saving an active one deactivates the rest.
pub fn save_environment(conn: &Connection, env: &AppEnvironment) -> Result<(), DbError> {
    environments::save(conn, env)
}

/// Deletes an environment.
pub fn delete_environment(conn: &Connection, id: &str) -> Result<(), DbError> {
    environments::delete(conn, id)
}

/// The newest history entries, newest first. Unreadable rows are skipped.
pub fn get_history(conn: &Connection) -> Result<Vec<HistoryEntry>, DbError> {
    history::recent(conn, history::KEEP)
}

/// The newest history entries without their requests, newest first, at
/// most `limit`. Requests are never read, so this stays fast however large
/// they are.
pub fn history_summaries(conn: &Connection, limit: usize) -> Result<Vec<HistorySummary>, DbError> {
    history::summaries(conn, i64::try_from(limit).unwrap_or(i64::MAX))
}

/// The history entry with `id`, or `None` when there is none or its request
/// doesn't decode.
pub fn history_entry(conn: &Connection, id: &str) -> Result<Option<HistoryEntry>, DbError> {
    history::entry(conn, id)
}

/// Records a history entry, dropping the oldest beyond the retention limit.
/// Request bodies and form files over [`HISTORY_BODY_LIMIT`] are left out,
/// and listed in the stored entry's `omitted`.
/// Pass the entry by value where it isn't needed afterwards: a borrowed one
/// is copied when it has parts to leave out.
pub fn add_history<'a>(
    conn: &Connection,
    entry: impl Into<Cow<'a, HistoryEntry>>,
) -> Result<(), DbError> {
    history::add(conn, entry.into(), HISTORY_BODY_LIMIT)
}

/// Deletes all history.
pub fn clear_history(conn: &Connection) -> Result<(), DbError> {
    history::clear(conn)
}

/// Saves the session blob, replacing the previous one.
pub fn save_session<T: Serialize + ?Sized>(conn: &Connection, session: &T) -> Result<(), DbError> {
    session::save(conn, session)
}

/// The saved session blob, or `None` if none was saved yet.
pub fn load_session<T: DeserializeOwned>(conn: &Connection) -> Result<Option<T>, DbError> {
    session::load(conn)
}

/// Keeps a copy of the saved session blob under a new key, which it returns,
/// so a session this version can't read survives the next save.
pub fn back_up_session(conn: &Connection) -> Result<Option<String>, DbError> {
    session::back_up(conn)
}

/// How many items the saved session holds in its JSON array at `path`
/// (e.g. `$.tabs`), read without decoding it, so a caller can tell when
/// lenient decoding dropped some.
pub fn session_array_len(conn: &Connection, path: &str) -> Result<Option<usize>, DbError> {
    session::array_len(conn, path)
}

/// A collection's finished runs without their items, newest first.
pub fn list_runs(
    conn: &Connection,
    collection_id: &str,
) -> Result<Vec<loom_core::past_run::RunHeader>, DbError> {
    runs::list(conn, collection_id)
}

/// The finished run with `id`, items included, or `None` when there is none.
pub fn get_run(
    conn: &Connection,
    id: &str,
) -> Result<Option<loom_core::past_run::StoredRun>, DbError> {
    runs::get(conn, id)
}

/// A collection's load runs without their per-second series, newest first.
pub fn list_load_runs(
    conn: &Connection,
    collection_id: &str,
) -> Result<Vec<loom_core::load::StoredLoadRun>, DbError> {
    load_runs::list(conn, collection_id)
}

/// The load run with `id`, series included, or `None` when there is none.
pub fn get_load_run(
    conn: &Connection,
    id: &str,
) -> Result<Option<loom_core::load::StoredLoadRun>, DbError> {
    load_runs::get(conn, id)
}

/// A collection's requests, by manual order then insertion order.
/// Unreadable rows are skipped.
pub fn get_requests(conn: &Connection, collection_id: &str) -> Result<Vec<SavedRequest>, DbError> {
    requests::in_collection(conn, collection_id)
}

/// Inserts a request, or replaces the one with its id.
pub fn create_request(conn: &Connection, req: &SavedRequest) -> Result<(), DbError> {
    requests::upsert(conn, req)
}

/// Deletes a request.
pub fn delete_request(conn: &Connection, id: &str) -> Result<(), DbError> {
    requests::delete(conn, id)
}
