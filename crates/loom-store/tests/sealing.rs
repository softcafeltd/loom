//! What a stolen copy of the database gives away, and moving a database of
//! an older version to today's form.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use chacha20poly1305::aead::{Aead, Generate, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use loom_core::baseline::{Snapshot, StoredBaseline};
use loom_core::batch::Outcome;
use loom_core::capture::{CallMatch, MessageSide, ProxyRule, RuleAction};
use loom_core::domain::collection::{Collection, SavedRequest};
use loom_core::domain::history::HistoryEntry;
use loom_core::example::{ExampleMock, SavedExample};
use loom_core::load::{LoadSetup, LoadSummary, Profile, StoredLoadRun};
use loom_core::past_run::{RunSummary, StoredItem, StoredRun};
use loom_core::store::{Change, WorkspaceStore as _};
use loom_store::vault::{self, BACKUP_FILE, KeyStore, MemoryKeyStore, VaultKey, VaultStatus};
use loom_store::{Connection, SqliteStore};
use loom_testkit::TempDir;
use serde_json::{Value, json};

/// Part of every value that must not be readable on disk.
const MARK: &str = "Zx9Mark";

fn marked(what: &str) -> String {
    format!("{MARK}-{what}")
}

fn request() -> SavedRequest {
    let mut request = SavedRequest::new_in("c".into(), "Pay".into());
    request.id = "r".into();
    request.url = "https://pay.example/orders".into();
    request.bearer_token = marked("token");
    request.body = marked("body");
    request.graphql_variables = marked("variables");
    request.examples = vec![SavedExample {
        id: "e".into(),
        name: "ok".into(),
        status: 200,
        status_text: "OK".into(),
        headers: vec![("X-Trace".into(), marked("example header"))],
        body: marked("example"),
        saved_at: 1,
        mock: ExampleMock::default(),
    }];
    request
}

fn history() -> HistoryEntry {
    let mut request = request();
    request.url = format!("https://pay.example/?iban={}", marked("query"));
    let mut entry = HistoryEntry::new(request, 200, 5);
    entry.id = "h".into();
    entry
}

fn run() -> StoredRun {
    let outcome = Outcome {
        name: "Pay".into(),
        method: "GET",
        url: format!("https://pay.example/{}", marked("run")),
        status: 500,
        duration_ms: 1,
        size: 0,
        error: Some(marked("error")),
        tests: Vec::new(),
        unresolved: Vec::new(),
        iteration: None,
        skipped: false,
        attempts: 1,
        passed: false,
    };
    let item = |request_id: &str| StoredItem {
        request_id: request_id.into(),
        iteration: None,
        outcome: outcome.clone(),
    };
    let summary = RunSummary {
        note: Some(marked("note")),
        ..RunSummary::default()
    };
    StoredRun::new(
        "c".into(),
        "e".into(),
        1,
        vec![item("r"), item("s")],
        summary,
    )
}

fn load_run() -> StoredLoadRun {
    let setup = LoadSetup {
        profile: Profile::Constant {
            vus: 1,
            duration_ms: 1,
        },
        think_time_ms: 0,
        scripts: false,
        env_id: String::new(),
        request_ids: Vec::new(),
        thresholds: vec![marked("threshold")],
    };
    StoredLoadRun::new("c".into(), 1, setup, LoadSummary::default())
}

fn baseline() -> StoredBaseline {
    StoredBaseline {
        env_id: "e".into(),
        recorded_at: 1,
        snapshot: Snapshot {
            request_id: "r".into(),
            status: 200,
            content_type: "text/plain".into(),
            headers: Vec::new(),
            body: marked("baseline"),
        },
    }
}

fn rule() -> ProxyRule {
    ProxyRule {
        id: "p".into(),
        enabled: true,
        calls: CallMatch::default(),
        action: RuleAction::SetHeader {
            side: MessageSide::Request,
            name: "Authorization".into(),
            value: marked("rule"),
        },
    }
}

fn session() -> Value {
    json!({
        "tabs": [{"bearer_token": marked("tab token"), "body": marked("tab body")}],
        "network": {"proxy_url": format!("http://me:{}@proxy", marked("proxy password"))},
    })
}

struct Written {
    run_id: String,
    load_run_id: String,
}

fn write_everything(conn: Connection) -> (SqliteStore, Written) {
    let mut collection = Collection::new("Shop".into());
    collection.id = "c".into();
    let (run, load_run) = (run(), load_run());
    let written = Written {
        run_id: run.header.id.clone(),
        load_run_id: load_run.id.clone(),
    };
    let mut store = SqliteStore::from_connection(conn);
    store
        .apply(&[
            Change::PutCollection(collection),
            Change::PutRequest(Box::new(request())),
            Change::PutBaselines(vec![baseline()]),
            Change::PutRun(Box::new(run)),
            Change::PutLoadRun(Box::new(load_run)),
            Change::SetProxyRules(vec![rule()]),
        ])
        .unwrap();
    loom_store::add_history(store.connection(), history()).unwrap();
    loom_store::save_session(store.connection(), &session()).unwrap();
    (store, written)
}

fn as_json(value: &(impl serde::Serialize + ?Sized)) -> Value {
    serde_json::to_value(value).unwrap()
}

fn assert_all_readable(store: &SqliteStore, written: &Written) {
    let conn = store.connection();
    let workspace = store.load_workspace().unwrap();
    assert_eq!(as_json(&workspace.requests), as_json(&[request()]));
    assert_eq!(workspace.baselines, [baseline()]);
    assert_eq!(workspace.proxy_rules, [rule()]);
    let listed = loom_store::history_summaries(conn, 10).unwrap();
    assert_eq!(listed[0].url, history().url);
    let entry = loom_store::history_entry(conn, "h").unwrap().unwrap();
    assert_eq!(as_json(&entry.request), as_json(&history().request));
    let run = loom_store::get_run(conn, &written.run_id).unwrap().unwrap();
    assert_eq!(run.items.len(), 2);
    assert_eq!(run.items[1].outcome.error, Some(marked("error")));
    assert_eq!(loom_store::list_runs(conn, "c").unwrap(), [run.header]);
    let load_run = loom_store::get_load_run(conn, &written.load_run_id)
        .unwrap()
        .unwrap();
    assert_eq!(load_run.setup.thresholds, [marked("threshold")]);
    assert_eq!(loom_store::list_load_runs(conn, "c").unwrap().len(), 1);
    assert_eq!(
        loom_store::load_session::<Value>(conn).unwrap(),
        Some(session())
    );
    assert_eq!(
        loom_store::session_array_len(conn, "$.tabs").unwrap(),
        Some(1)
    );
}

/// The files of `dir` in which [`MARK`] can be read.
fn leaking_files(dir: &TempDir) -> Vec<String> {
    std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            std::fs::read(path).is_ok_and(|bytes| {
                bytes
                    .windows(MARK.len())
                    .any(|part| part == MARK.as_bytes())
            })
        })
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

fn sealed_before(value: &str, key: &VaultKey) -> String {
    let bytes = BASE64.decode(key.to_recovery_text().as_bytes()).unwrap();
    let cipher = XChaCha20Poly1305::new_from_slice(&bytes).unwrap();
    let nonce = XNonce::generate();
    let mut packed = nonce.to_vec();
    packed.extend(cipher.encrypt(&nonce, value.as_bytes()).unwrap());
    format!("enc:v1:{}", BASE64.encode(packed))
}

/// A database as the version before this one left it: secrets sealed one by
/// one without a place, everything else readable.
fn write_old_database(dir: &TempDir, keys: &MemoryKeyStore) -> Written {
    let key = VaultKey::generate();
    keys.write(&key).unwrap();
    let (store, written) = write_everything(loom_store::open(dir.path()).unwrap());
    let conn = store.connection();
    for (table, column, value) in [
        ("requests", "data", marked("token")),
        ("history", "request_json", marked("token")),
        ("proxy_rules", "rule_json", marked("rule")),
        ("session", "data", marked("tab token")),
    ] {
        let changed = conn
            .execute(
                &format!("UPDATE {table} SET {column} = replace({column}, ?1, ?2)"),
                [&value, &sealed_before(&value, &key)],
            )
            .unwrap();
        assert_eq!(changed, 1);
    }
    conn.execute(
        "INSERT INTO vault_meta VALUES ('key_check', ?1)",
        [sealed_before("loom vault key check v1", &key)],
    )
    .unwrap();
    written
}

fn unlock(dir: &TempDir, keys: &MemoryKeyStore, writable: bool) -> SqliteStore {
    let conn = loom_store::open(dir.path()).unwrap();
    let status = vault::unlock(&conn, dir.path(), keys, writable).unwrap();
    assert!(matches!(status, VaultStatus::Sealed { .. }), "{status:?}");
    SqliteStore::from_connection(conn)
}

#[test]
fn the_files_show_no_secret_body_or_response() {
    let dir = TempDir::new("sealing-new");
    let keys = MemoryKeyStore::default();
    let conn = unlock(&dir, &keys, true);
    drop(conn);
    let conn = loom_store::open(dir.path()).unwrap();
    vault::unlock(&conn, dir.path(), &keys, true).unwrap();
    let (store, written) = write_everything(conn);

    assert_eq!(leaking_files(&dir), [""; 0]);
    assert_all_readable(&store, &written);
    let (name, url): (String, String) = store
        .connection()
        .query_row(
            "SELECT json_extract(data, '$.name'), json_extract(data, '$.url') FROM requests",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        (name.as_str(), url.as_str()),
        ("Pay", "https://pay.example/orders")
    );
}

#[test]
fn an_old_database_is_sealed_and_keeps_everything() {
    let dir = TempDir::new("sealing-old");
    let keys = MemoryKeyStore::default();
    let written = write_old_database(&dir, &keys);
    assert!(!leaking_files(&dir).is_empty());

    let looking = unlock(&dir, &keys, false);
    assert_all_readable(&looking, &written);
    assert!(!leaking_files(&dir).is_empty(), "looking changes nothing");
    drop(looking);

    let store = unlock(&dir, &keys, true);
    assert_all_readable(&store, &written);
    assert_eq!(leaking_files(&dir), [BACKUP_FILE]);
    drop(store);

    let store = unlock(&dir, &keys, true);
    assert_all_readable(&store, &written);
    assert_eq!(leaking_files(&dir), [""; 0], "the backup is gone");
}

#[test]
fn an_interrupted_conversion_goes_on_at_the_next_start() {
    let dir = TempDir::new("sealing-interrupted");
    let keys = MemoryKeyStore::default();
    let written = write_old_database(&dir, &keys);
    let conn = loom_store::open(dir.path()).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER breaks BEFORE UPDATE ON run_items WHEN OLD.seq = 1
         BEGIN SELECT RAISE(ABORT, 'power cut'); END",
    )
    .unwrap();

    let error = vault::unlock(&conn, dir.path(), &keys, true).unwrap_err();
    assert!(error.to_string().contains("power cut"), "{error}");
    let store = SqliteStore::from_connection(conn);
    assert_all_readable(&store, &written);
    let steps = |store: &SqliteStore| -> i64 {
        store
            .connection()
            .query_row("SELECT COUNT(*) FROM sealed_content", [], |r| r.get(0))
            .unwrap()
    };
    let before = steps(&store);
    assert!(before > 0, "what was done stays done");
    store
        .connection()
        .execute_batch("DROP TRIGGER breaks")
        .unwrap();
    drop(store);

    let store = unlock(&dir, &keys, true);
    assert!(steps(&store) > before);
    assert_all_readable(&store, &written);
    drop(store);
    assert_all_readable(&unlock(&dir, &keys, true), &written);
    assert_eq!(leaking_files(&dir), [""; 0]);
}

#[test]
fn a_value_moved_to_another_place_or_from_an_old_copy_is_not_opened() {
    let dir = TempDir::new("sealing-moved");
    let keys = MemoryKeyStore::default();
    let mut store = unlock(&dir, &keys, true);
    let mut other = request();
    other.id = "s".into();
    other.bearer_token = "other".into();
    let mut collection = Collection::new("Shop".into());
    collection.id = "c".into();
    store
        .apply(&[
            Change::PutCollection(collection),
            Change::PutRequest(Box::new(request())),
            Change::PutRequest(Box::new(other)),
        ])
        .unwrap();
    let conn = store.connection();
    let token_of = |id: &str| {
        let requests = loom_store::get_requests(conn, "c").unwrap();
        let found = requests.into_iter().find(|r| r.id == id).unwrap();
        found.bearer_token
    };
    assert_eq!(token_of("s"), "other");

    conn.execute(
        "UPDATE requests SET data = json_set(data, '$.bearer_token',
             (SELECT json_extract(data, '$.bearer_token') FROM requests WHERE id = 'r'))
         WHERE id = 's'",
        [],
    )
    .unwrap();
    assert_eq!(token_of("r"), marked("token"));
    assert_eq!(token_of("s"), "", "it belongs to another request");

    let key = keys.read().unwrap().unwrap();
    conn.execute(
        "UPDATE requests SET data = json_set(data, '$.bearer_token', ?1) WHERE id = 's'",
        [sealed_before("from a backup", &key)],
    )
    .unwrap();
    assert_eq!(token_of("s"), "", "nothing here uses the old form any more");
}

#[test]
fn old_history_is_deleted_by_age() {
    use loom_core::store::HistoryStore as _;
    let mut store = SqliteStore::open_in_memory().unwrap();
    for (id, timestamp) in [("old", 10), ("limit", 20), ("new", 30)] {
        let mut entry = history();
        entry.id = id.into();
        entry.timestamp = timestamp;
        store.append_history(entry).unwrap();
    }
    store.delete_history_before(20).unwrap();
    let left: Vec<_> = store
        .recent_history(10)
        .unwrap()
        .into_iter()
        .map(|entry| entry.id)
        .collect();
    assert_eq!(left, ["new", "limit"]);
}

#[test]
fn a_new_folder_requires_encryption_and_an_existing_one_keeps_its_choice() {
    let dir = TempDir::new("sealing-required");
    let folder = dir.path().join("new");
    let data = loom_store::open_app_data(&folder).unwrap();
    assert_eq!(vault::is_required(&data.conn).unwrap(), Some(true));
    vault::set_required(&data.conn, false).unwrap();
    drop(data);
    let data = loom_store::open_app_data(&folder).unwrap();
    assert_eq!(vault::is_required(&data.conn).unwrap(), Some(false));

    drop(loom_store::open(dir.path()).unwrap());
    let data = loom_store::open_app_data(dir.path()).unwrap();
    assert_eq!(vault::is_required(&data.conn).unwrap(), None);
}
