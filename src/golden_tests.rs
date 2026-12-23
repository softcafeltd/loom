//! Golden fixtures for every format Loom writes to disk or exports: DB
//! rows and schema, the session, native collection exports, the git working
//! tree, the Postman export and the git repo registry.
//!
//! Each fixture has two tests:
//! - **reads back**: the golden file deserializes through the real entry point,
//!   the key fields have the expected values, and re-saving it loses nothing;
//! - **matches**: today's serializer, fed the builder in `test_support`,
//!   produces exactly the golden file (compared as JSON values).
//!
//! To accept an intentional format change: `LOOM_BLESS=1 cargo test`,
//! then `cargo test`, then review the diff (see `test_support::golden_path`).

use std::collections::BTreeMap;

use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde_json::Value;

use crate::domain::collection::SavedRequest;
use crate::domain::group::{Group, ImportedCollection};
use crate::domain::model::Request;
use crate::domain::request::{ApiKeyLocation, AuthType, BodyType, FormFieldType, HttpMethod};
use crate::message::{RequestTab, ResponseTab};
use crate::services::{import, repos, storage, vcs};
use crate::state::session::AppSession;
use crate::test_support::*;

// ── Helpers ───────────────────────────────────────────────────────────────────

fn read_json(name: &str) -> Value {
    golden_json(name)
}

fn decode<T: serde::de::DeserializeOwned>(name: &str) -> T {
    serde_json::from_str(&read_golden(name))
        .unwrap_or_else(|e| panic!("{name} no longer deserializes: {e}"))
}

/// Re-saving a decoded golden must reproduce it: nothing read is dropped.
fn assert_resaves_unchanged<T: serde::Serialize>(name: &str, decoded: &T) {
    assert_json_eq(
        &format!("{name} re-saved"),
        &read_json(name),
        &as_written(decoded),
    );
}

fn by_id(requests: &[&SavedRequest]) -> BTreeMap<String, Value> {
    requests
        .iter()
        .map(|r| (r.id.clone(), as_written(*r)))
        .collect()
}

fn flat_groups(ic: &ImportedCollection) -> Vec<Group> {
    ic.all_groups().into_iter().map(Group::from).collect()
}

/// Check an imported copy of `sample_collection()` kept its whole tree.
fn assert_is_sample_collection(ic: &ImportedCollection) {
    assert_matches_sample(ic, &sample_collection());
}

/// `sample_collection()` as git holds it, by the one rule for what's secret.
fn sample_collection_as_committed() -> ImportedCollection {
    let mut committed = sample_collection();
    loom_core::secrets::strip_collection_secrets(&mut committed);
    committed
}

fn assert_matches_sample(ic: &ImportedCollection, expected: &ImportedCollection) {
    assert_eq!(ic.collection.id, COLLECTION_ID);
    assert_eq!(ic.collection.name, "Storefront API");
    assert_eq!(ic.collection.created_at, 1_785_000_000_000);

    let root: Vec<&str> = ic.requests.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(root, ["req-get", "req-put"]);
    let top: Vec<&str> = ic.groups.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(top, ["Catalog", "Empty folder"]);
    let catalog = &ic.groups[0];
    assert!(catalog.parent_is_collection);
    assert_eq!(catalog.parent_id, COLLECTION_ID);
    assert_eq!(catalog.requests[0].group_id.as_deref(), Some("grp-catalog"));
    let products = &catalog.groups[0];
    assert_eq!(products.name, "Products");
    assert_eq!(products.parent_id, "grp-catalog");
    assert!(!products.parent_is_collection);
    assert_eq!(products.requests[0].id, "req-full");
    assert_eq!(
        products.requests[0].group_id.as_deref(),
        Some("grp-products")
    );

    assert_eq!(by_id(&ic.all_requests()), by_id(&expected.all_requests()));
}

// ── SQLite dumps ──────────────────────────────────────────────────────────────

/// Columns holding JSON text. Dumped as parsed JSON so `HashMap` key order
/// can't make the comparison flaky.
const JSON_COLUMNS: &[&str] = &["data", "variables", "request_json"];
/// Columns holding wall-clock time, left out of the dump.
const VOLATILE_COLUMNS: &[&str] = &["saved_at"];

fn dump_table(conn: &Connection, table: &str) -> Value {
    let mut stmt = conn
        .prepare(&format!("SELECT * FROM {table} ORDER BY rowid"))
        .unwrap();
    let columns: Vec<String> = stmt
        .column_names()
        .map(std::string::ToString::to_string)
        .collect();
    let mut rows = stmt.query([]).unwrap();
    let mut out = Vec::new();
    while let Some(row) = rows.next().unwrap() {
        let mut obj = serde_json::Map::new();
        for (i, col) in columns.iter().enumerate() {
            if VOLATILE_COLUMNS.contains(&col.as_str()) {
                continue;
            }
            let value = match row.get_ref(i).unwrap() {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(n) => Value::from(n),
                ValueRef::Real(f) => Value::from(f),
                ValueRef::Text(t) => {
                    let text = std::str::from_utf8(t).unwrap();
                    if JSON_COLUMNS.contains(&col.as_str()) {
                        json(text)
                    } else {
                        Value::from(text)
                    }
                }
                ValueRef::Blob(_) => panic!("{table}.{col}: unexpected blob"),
            };
            obj.insert(col.clone(), value);
        }
        out.push(Value::Object(obj));
    }
    Value::Array(out)
}

fn dump_tables(conn: &Connection, tables: &[&str]) -> Value {
    let mut obj = serde_json::Map::new();
    for table in tables {
        obj.insert((*table).to_owned(), dump_table(conn, table));
    }
    Value::Object(obj)
}

/// Insert dumped rows back, re-encoding JSON columns as text.
fn load_tables(conn: &Connection, dump: &Value) {
    for (table, rows) in dump.as_object().unwrap() {
        for row in rows.as_array().unwrap() {
            let row = row.as_object().unwrap();
            let columns: Vec<&str> = row.keys().map(String::as_str).collect();
            let placeholders: Vec<String> = (1..=columns.len()).map(|i| format!("?{i}")).collect();
            let values: Vec<rusqlite::types::Value> = row
                .values()
                .map(|v| match v {
                    Value::Null => rusqlite::types::Value::Null,
                    Value::Number(n) => rusqlite::types::Value::Integer(n.as_i64().unwrap()),
                    Value::String(s) => rusqlite::types::Value::Text(s.clone()),
                    other => rusqlite::types::Value::Text(other.to_string()),
                })
                .collect();
            conn.execute(
                &format!(
                    "INSERT INTO {table} ({}) VALUES ({})",
                    columns.join(", "),
                    placeholders.join(", ")
                ),
                rusqlite::params_from_iter(values),
            )
            .unwrap_or_else(|e| panic!("insert into {table}: {e}"));
        }
    }
}

fn dump_schema(conn: &Connection) -> Value {
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .unwrap();
    let tables: Vec<String> = stmt
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let mut obj = serde_json::Map::new();
    for table in tables {
        let mut info = conn
            .prepare(
                "SELECT name, type, \"notnull\", dflt_value, pk FROM pragma_table_info(?1) ORDER BY cid",
            )
            .unwrap();
        let columns: Vec<Value> = info
            .query_map([&table], |r| {
                Ok(serde_json::json!({
                    "name": r.get::<_, String>(0)?,
                    "type": r.get::<_, String>(1)?,
                    "not_null": r.get::<_, i64>(2)? != 0,
                    "default": r.get::<_, Option<String>>(3)?,
                    "primary_key": r.get::<_, i64>(4)? != 0,
                }))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        obj.insert(table, Value::Array(columns));
    }
    Value::Object(obj)
}

/// Every table `storage::open` creates, except environments (own golden).
const DB_ROW_TABLES: &[&str] = &["collections", "groups", "requests", "history", "session"];

/// The tables as written through the storage API from the builders.
fn write_sample_db(conn: &Connection) {
    let sample = sample_collection();
    storage::create_collection(conn, &sample.collection).unwrap();
    for g in flat_groups(&sample) {
        storage::create_group(conn, &g).unwrap();
    }
    for r in sample.all_requests() {
        storage::create_request(conn, r).unwrap();
    }
    storage::add_history(conn, history_entry()).unwrap();
    storage::save_session(conn, &full_session()).unwrap();
}

// ── SavedRequest ──────────────────────────────────────────────────────────────

#[test]
fn saved_request_full_golden_reads_back() {
    let name = "saved_request_full.json";
    let r: SavedRequest = decode(name);
    assert_eq!(r.id, "req-full");
    assert_eq!(r.group_id.as_deref(), Some("grp-products"));
    assert_eq!(r.sort_order, 7);
    assert_eq!(r.method, HttpMethod::Patch);
    assert_eq!(r.url, "{{base_url}}/products/42?expand=variants&trace=on");
    assert_eq!(r.headers.len(), 2);
    assert!(!r.headers[1].enabled);
    assert_eq!(r.params.len(), 3);
    assert_eq!(r.body_type, BodyType::GraphQL);
    assert!(r.body.starts_with("query Product"));
    assert_eq!(r.graphql_variables, "{\n  \"id\": \"42\"\n}");
    assert_eq!(r.auth_type, AuthType::JwtUser);
    assert_eq!(r.bearer_token, "bearer-token-123");
    assert_eq!(
        (r.basic_user.as_str(), r.basic_pass.as_str()),
        ("alice", "s3cret: with spaces")
    );
    assert_eq!(r.api_key_location, ApiKeyLocation::Query);
    assert_eq!(r.form_data_fields[0].field_type, FormFieldType::Text);
    let file = &r.form_data_fields[1];
    assert_eq!(file.field_type, FormFieldType::File);
    assert!(!file.enabled);
    assert_eq!(file.file_name.as_deref(), Some("front.png"));
    assert_eq!(file.file_data.as_deref(), Some("aGVsbG8gd29ybGQ="));
    assert_eq!(file.mime_type.as_deref(), Some("image/png"));
    assert_eq!(r.cookie_string, "session=abc; theme=dark");
    assert_eq!(r.cookies.len(), 2);
    assert_eq!(
        (r.jwt_secret.as_str(), r.jwt_subject.as_str()),
        ("jwt-signing-secret", "user-42")
    );
    assert_eq!(r.jwt_algo, "HS256");
    assert!(r.pre_request_script.contains("pm.environment.set"));
    assert!(r.test_script.contains("have.status(200)"));
    assert_resaves_unchanged(name, &r);
}

#[test]
fn saved_request_full_golden_matches_serializer() {
    assert_golden(
        "saved_request_full.json",
        &as_written(&full_saved_request()),
    );
}

#[test]
fn saved_request_variants_golden_reads_back() {
    let name = "saved_request_variants.json";
    let reqs: Vec<SavedRequest> = decode(name);
    let methods: Vec<&HttpMethod> = reqs.iter().map(|r| &r.method).collect();
    for method in HttpMethod::all() {
        assert!(methods.contains(&method), "{method:?} missing");
    }
    for auth in every_auth_type() {
        assert!(reqs.iter().any(|r| r.auth_type == auth), "{auth:?} missing");
    }
    for body in every_body_type() {
        assert!(reqs.iter().any(|r| r.body_type == body), "{body:?} missing");
    }
    for loc in [ApiKeyLocation::Header, ApiKeyLocation::Query] {
        assert!(
            reqs.iter()
                .any(|r| r.auth_type == AuthType::ApiKey && r.api_key_location == loc),
            "API key in {loc:?} missing"
        );
    }
    let basic = reqs
        .iter()
        .find(|r| r.auth_type == AuthType::Basic)
        .unwrap();
    assert_eq!(
        (basic.basic_user.as_str(), basic.basic_pass.as_str()),
        ("admin", "hunter2")
    );
    let bearer = reqs
        .iter()
        .find(|r| r.auth_type == AuthType::Bearer)
        .unwrap();
    assert_eq!(bearer.bearer_token, "{{token}}");
    assert_eq!(bearer.body_type, BodyType::Text);
    let cookie = reqs
        .iter()
        .find(|r| r.auth_type == AuthType::Cookie)
        .unwrap();
    assert_eq!(cookie.cookie_string, "sid=xyz");
    let jwt = reqs
        .iter()
        .find(|r| r.auth_type == AuthType::JwtUser)
        .unwrap();
    assert_eq!(jwt.graphql_variables, "{\"dryRun\": true}");
    let retry = reqs
        .iter()
        .find(|r| r.id == "req-retry")
        .unwrap()
        .retry
        .unwrap();
    assert_eq!((retry.count, retry.delay_ms), (3, 250));
    assert_eq!(retry.backoff, loom_core::retry::Backoff::Exponential);
    assert!(retry.on.network && retry.on.status_5xx && !retry.on.status_429);
    assert!(
        reqs.iter()
            .filter(|r| r.retry.is_none())
            .all(|r| as_written(r).get("retry").is_none()),
        "a request that never retries writes no retry field"
    );
    assert_resaves_unchanged(name, &reqs);
}

#[test]
fn every_protocol_reads_back_and_http_writes_none() {
    let name = "saved_request_protocols.json";
    let requests = loom_testkit::protocol_requests();
    assert_golden(name, &as_written(&requests));
    let read: Vec<SavedRequest> = decode(name);
    for (read, written) in read.iter().zip(&requests) {
        assert_eq!(read.protocol, written.protocol);
        assert_eq!(read.effective_protocol(), written.protocol);
    }
    assert_resaves_unchanged(name, &read);
    assert!(as_written(&full_saved_request()).get("protocol").is_none());
}

#[test]
fn saved_request_variants_golden_matches_serializer() {
    assert_golden(
        "saved_request_variants.json",
        &as_written(&request_variants()),
    );
}

// ── Request model ─────────────────────────────────────────────────────────────

/// Every request the goldens hold.
fn every_saved_request() -> Vec<SavedRequest> {
    let mut all = vec![
        full_saved_request(),
        blank_request("req-blank", "Blank"),
        history_entry().request,
    ];
    all.extend(request_variants());
    all.extend(sample_collection().all_requests().into_iter().cloned());
    all.extend(second_collection().all_requests().into_iter().cloned());
    all
}

#[test]
fn the_request_model_converts_losslessly() {
    for mut saved in every_saved_request() {
        saved.body_type = saved.body_type.resolve_form(&saved.form_data_fields);
        let model = Request::from(saved.clone());
        assert_json_eq(&saved.id, &as_written(&saved), &as_written(&model));
        assert_json_eq(
            &saved.id,
            &as_written(&saved),
            &as_written(&SavedRequest::from(model)),
        );
    }
}

#[test]
fn the_request_model_reads_and_writes_the_golden_requests() {
    let full: Request = decode("saved_request_full.json");
    assert_resaves_unchanged("saved_request_full.json", &full);
    let variants: Vec<Request> = decode("saved_request_variants.json");
    assert_resaves_unchanged("saved_request_variants.json", &variants);
}

// ── Session ───────────────────────────────────────────────────────────────────

#[test]
fn session_full_golden_reads_back() {
    let name = "session_full.json";
    let s: AppSession = decode(name);
    assert_eq!(s.tabs.len(), 2);
    assert_eq!(s.active_tab, 1);
    assert_eq!(s.active_env_id.as_deref(), Some("env-prod"));
    assert_eq!(s.sidebar_panel, "History");
    assert_eq!(s.sidebar_width, 312.5);
    assert!(s.sidebar_collapsed);
    assert_eq!(s.theme_idx, 3);
    assert!(s.horizontal_layout);
    assert_eq!(s.ui_scale, 1.25);
    assert_eq!(s.default_timeout_ms, 45_000);
    assert_eq!(s.global_pre_request_script, GLOBAL_PRE_REQUEST_SCRIPT);
    assert_eq!(s.global_test_script, GLOBAL_TEST_SCRIPT);
    assert_eq!(s.git_user_name.as_deref(), Some("Ada Lovelace"));
    assert_eq!(s.git_user_email.as_deref(), Some("ada@example.invalid"));
    assert!(s.tls_accept_invalid_certs && s.tls_http1_only);
    assert!(s.tls_force_tls12 && s.tls_force_tls13);

    let tab = &s.tabs[0];
    assert_eq!(tab.title, "Update product*");
    assert_eq!(tab.method, HttpMethod::Patch);
    assert_eq!(tab.body_type, BodyType::GraphQL);
    assert_eq!(tab.graphql_variables, "{\n  \"id\": \"42\"\n}");
    assert_eq!(tab.auth_type, AuthType::JwtUser);
    assert_eq!(tab.form_fields[1].file_name.as_deref(), Some("front.png"));
    assert_eq!(
        tab.saved_as,
        Some((COLLECTION_ID.into(), "req-full".into()))
    );
    assert_eq!(tab.active_request_tab, RequestTab::Scripts);
    assert_eq!(tab.active_response_tab, ResponseTab::Tests);
    assert_eq!(s.tabs[1].saved_as, None);
    assert_resaves_unchanged(name, &s);
}

#[test]
fn session_full_golden_matches_serializer() {
    assert_golden("session_full.json", &as_written(&full_session()));
}

// ── Native collection export ──────────────────────────────────────────────────

/// The export goldens pin every field, credentials included; the default,
/// which leaves them out, is pinned by loom-formats' tests.
const WITH_SECRETS: import::ExportOptions = import::ExportOptions {
    include_secrets: true,
};

#[test]
fn native_export_golden_imports() {
    let name = "native_export.json";
    let imported = import::native_import(&read_golden(name)).unwrap();
    assert_eq!(imported.len(), 1);
    assert_is_sample_collection(&imported[0]);
    let ic = &imported[0];
    let again = import::native_export(ic, WITH_SECRETS).unwrap();
    assert_json_eq("native export re-exported", &read_json(name), &json(&again));
}

#[test]
fn native_export_golden_matches_exporter() {
    let ic = sample_collection();
    let exported = import::native_export(&ic, WITH_SECRETS).unwrap();
    assert_golden("native_export.json", &json(&exported));
}

#[test]
fn native_export_all_golden_imports() {
    let name = "native_export_all.json";
    let imported = import::native_import(&read_golden(name)).unwrap();
    assert_eq!(imported.len(), 2);
    assert_is_sample_collection(&imported[0]);
    assert_eq!(imported[1].collection.name, "Auth service");
    assert_eq!(imported[1].requests[0].auth_type, AuthType::Cookie);
    assert_eq!(imported[1].requests[0].collection_id, "col-auth");
    let again = import::native_export_all(&imported, WITH_SECRETS).unwrap();
    assert_json_eq("export-all re-exported", &read_json(name), &json(&again));
}

#[test]
fn native_export_all_golden_matches_exporter() {
    let exported =
        import::native_export_all(&[sample_collection(), second_collection()], WITH_SECRETS)
            .unwrap();
    assert_golden("native_export_all.json", &json(&exported));
}

// ── Postman export ────────────────────────────────────────────────────────────

#[test]
fn postman_export_golden_imports() {
    let imported = import::postman::import(&read_golden("postman_export.json"))
        .unwrap()
        .collections;
    assert_eq!(imported.len(), 1);
    let ic = &imported[0];
    assert_eq!(ic.collection.name, "Storefront API");
    let top: Vec<&str> = ic.groups.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(top, ["Catalog", "Empty folder"]);
    let products = &ic.groups[0].groups[0];
    assert_eq!(products.name, "Products");
    let full = &products.requests[0];
    assert_eq!(full.name, "Update product (every field)");
    assert_eq!(full.method, HttpMethod::Patch);
    assert_eq!(full.body_type, BodyType::GraphQL);
    assert_eq!(full.graphql_variables, "{\n  \"id\": \"42\"\n}");
    let upload = &products.requests[1];
    assert_eq!(upload.body_type, BodyType::Multipart);
    let fields: Vec<(&str, &FormFieldType)> = upload
        .form_data_fields
        .iter()
        .map(|f| (f.key.as_str(), &f.field_type))
        .collect();
    assert_eq!(
        fields,
        [
            ("caption", &FormFieldType::Text),
            ("image", &FormFieldType::File)
        ]
    );
    let root: Vec<&str> = ic.requests.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(root, ["List products", "Replace description"]);
    assert_eq!(ic.all_requests().len(), 5);
}

#[test]
fn postman_export_golden_matches_exporter() {
    let exported = import::postman::export(&sample_collection(), WITH_SECRETS);
    assert_golden("postman_export.json", &json(&exported));
}

// ── Git working tree ──────────────────────────────────────────────────────────

const GIT_COLLECTION_FILE: &str = "git_working_tree/col-storefront.json";
const GIT_GLOBAL_FILE: &str = "git_working_tree/global.json";

#[test]
fn git_working_tree_golden_loads() {
    let repo = TempDir::new("git-golden-read");
    for name in [GIT_COLLECTION_FILE, GIT_GLOBAL_FILE] {
        let file = std::path::Path::new(name).file_name().unwrap();
        std::fs::write(repo.path().join(file), read_golden(name)).unwrap();
    }
    let loaded = vcs::load_collections_from(repo.path()).unwrap().collections;
    assert_eq!(loaded.len(), 1, "global.json is not a collection");
    assert_matches_sample(&loaded[0], &sample_collection_as_committed());
    assert_eq!(
        vcs::read_global_script(repo.path()),
        Some((GLOBAL_PRE_REQUEST_SCRIPT.into(), GLOBAL_TEST_SCRIPT.into()))
    );
}

#[test]
fn git_working_tree_golden_matches_writer() {
    let repo = TempDir::new("git-golden-write");
    vcs::init(repo.path()).unwrap();
    vcs::write_working_tree(
        repo.path(),
        &[sample_collection()],
        GLOBAL_PRE_REQUEST_SCRIPT,
        GLOBAL_TEST_SCRIPT,
    )
    .unwrap();
    let mut files: Vec<String> = std::fs::read_dir(repo.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    assert_eq!(files, [".git", "col-storefront.json", "global.json"]);
    for name in [GIT_COLLECTION_FILE, GIT_GLOBAL_FILE] {
        let file = std::path::Path::new(name).file_name().unwrap();
        let written = std::fs::read_to_string(repo.path().join(file)).unwrap();
        assert_golden(name, &json(&written));
    }
}

// ── Environments (DB rows) ────────────────────────────────────────────────────

#[test]
fn environments_golden_rows_load() {
    let dir = TempDir::new("env-golden-read");
    let conn = storage::open(dir.path()).unwrap();
    load_tables(&conn, &read_json("environments.json"));
    let envs = storage::get_environments(&conn).unwrap();
    let names: Vec<&str> = envs.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["Development", "Production"]);
    assert!(!envs[0].is_active);
    assert!(envs[1].is_active);
    for (got, want) in envs.iter().zip(environments()) {
        assert_eq!(got.id, want.id);
        assert_eq!(got.variables, want.variables);
        assert_eq!(got.disabled, want.disabled);
        assert_eq!(got.secret, want.secret);
    }
    assert_eq!(envs[1].variables["token"], "{{vault_token}}");
    assert_eq!(envs[1].variables["empty"], "");
}

#[test]
fn environments_golden_matches_storage() {
    let dir = TempDir::new("env-golden-write");
    let conn = storage::open(dir.path()).unwrap();
    for env in environments() {
        storage::save_environment(&conn, &env).unwrap();
    }
    assert_golden("environments.json", &dump_tables(&conn, &["environments"]));
}

// ── DB rows: collections, groups, requests, history, session ──────────────────

#[test]
fn db_rows_golden_load() {
    let dir = TempDir::new("db-golden-read");
    let conn = storage::open(dir.path()).unwrap();
    load_tables(&conn, &read_json("db_rows.json"));
    let sample = sample_collection();

    let collections = storage::get_collections(&conn).unwrap();
    assert_eq!(collections.len(), 1);
    assert_json_eq(
        "collection",
        &as_written(&sample.collection),
        &as_written(&collections[0]),
    );

    let groups = storage::get_groups(&conn).unwrap();
    let mut got: Vec<Value> = groups.iter().map(as_written).collect();
    let mut want: Vec<Value> = flat_groups(&sample).iter().map(as_written).collect();
    got.sort_by_key(|v| v["id"].to_string());
    want.sort_by_key(|v| v["id"].to_string());
    assert_eq!(got, want);

    let requests = storage::get_requests(&conn, COLLECTION_ID).unwrap();
    let refs: Vec<&SavedRequest> = requests.iter().collect();
    assert_eq!(by_id(&refs), by_id(&sample.all_requests()));
    let full = requests.iter().find(|r| r.id == "req-full").unwrap();
    assert_eq!(full.group_id.as_deref(), Some("grp-products"));

    let history = storage::get_history(&conn).unwrap();
    assert_eq!(history.len(), 1);
    assert_json_eq(
        "history entry",
        &as_written(&history_entry()),
        &as_written(&history[0]),
    );

    let session = storage::load_session(&conn)
        .unwrap()
        .expect("a saved session");
    assert_json_eq(
        "session",
        &as_written(&full_session()),
        &as_written(&session),
    );
}

#[test]
fn db_rows_golden_matches_storage() {
    let dir = TempDir::new("db-golden-write");
    let conn = storage::open(dir.path()).unwrap();
    write_sample_db(&conn);
    assert_golden("db_rows.json", &dump_tables(&conn, DB_ROW_TABLES));
}

// ── DB schema ─────────────────────────────────────────────────────────────────

#[test]
fn db_schema_golden_matches_fresh_database() {
    let dir = TempDir::new("db-schema");
    let conn = storage::open(dir.path()).unwrap();
    assert_golden("db_schema.json", &dump_schema(&conn));
}

// ── Git repo registry (git_repos.json) ────────────────────────────────────────

#[test]
fn git_repos_golden_loads() {
    let dir = TempDir::new("repos-golden-read");
    std::fs::write(
        dir.path().join("git_repos.json"),
        read_golden("git_repos.json"),
    )
    .unwrap();
    let repos = repos::load(dir.path());
    let ids: Vec<&str> = repos.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(
        ids,
        [repos::LOCAL_ID, "team-api"],
        "no second Local repo is added"
    );
    assert_eq!(
        repos[1].path,
        std::path::PathBuf::from("/data/loom/repos/team-api")
    );
    assert_eq!(
        repos[1].remote_url.as_deref(),
        Some("https://example.invalid/team/api.git")
    );
    assert_eq!(repos[1].collection_ids, ["col-auth", "col-billing"]);
    assert_eq!(repos[0].collection_ids, [COLLECTION_ID]);
}

#[test]
fn git_repos_golden_matches_writer() {
    let dir = TempDir::new("repos-golden-write");
    repos::save(dir.path(), &git_repos());
    let written = std::fs::read_to_string(dir.path().join("git_repos.json")).unwrap();
    assert_golden("git_repos.json", &json(&written));
}

// ── Flows ─────────────────────────────────────────────────────────────────────

fn sample_flow() -> loom_core::flow::Flow {
    use loom_core::checks::{Check, Op, Subject, VariableScope};
    use loom_core::flow::{Assignment, Edge, Flow, Node, NodeKind, Port};
    let node = |id: &str, kind: NodeKind, x: f64, y: f64| Node {
        id: id.into(),
        name: id.into(),
        kind,
        x,
        y,
    };
    let edge = |from: &str, port: Port, to: &str| Edge {
        from: from.into(),
        port,
        to: to.into(),
    };
    Flow {
        id: "flow-login".into(),
        collection_id: COLLECTION_ID.into(),
        name: "Login and list".into(),
        nodes: vec![
            node(
                "login",
                NodeKind::Request {
                    request_id: "req-full".into(),
                },
                0.0,
                0.0,
            ),
            node(
                "ok",
                NodeKind::Condition {
                    check: Check {
                        id: "check-ok".into(),
                        ..Check::new(Subject::Status, Op::Equals, "200")
                    },
                },
                200.0,
                0.0,
            ),
            node("pause", NodeKind::Delay { ms: 250 }, 400.0, 0.0),
            node(
                "vars",
                NodeKind::SetVariables {
                    assignments: vec![Assignment {
                        scope: VariableScope::Environment,
                        name: "ids".into(),
                        template: "[1,2,3]".into(),
                    }],
                },
                400.0,
                120.0,
            ),
            node(
                "each",
                NodeKind::ForEach {
                    variable: "ids".into(),
                    path: "$".into(),
                    item_var: "id".into(),
                },
                600.0,
                120.0,
            ),
            node(
                "script",
                NodeKind::Script {
                    source: "pm.environment.set('a', '1')".into(),
                },
                800.0,
                120.0,
            ),
            node("end", NodeKind::Stop, 1000.0, 0.0),
        ],
        edges: vec![
            edge("login", Port::Ok, "ok"),
            edge("ok", Port::True, "pause"),
            edge("ok", Port::False, "end"),
            edge("pause", Port::Next, "vars"),
            edge("vars", Port::Next, "each"),
            edge("each", Port::Each, "script"),
            edge("script", Port::Next, "each"),
            edge("each", Port::Done, "end"),
        ],
        entry: "login".into(),
    }
}

#[test]
fn flow_golden_reads_back() {
    let flow: loom_core::flow::Flow =
        serde_json::from_value(read_json("flow.json")).expect("the golden flow reads");
    assert_eq!(flow, sample_flow());
}

#[test]
fn flow_golden_matches_serializer() {
    assert_golden("flow.json", &serde_json::to_value(sample_flow()).unwrap());
}
