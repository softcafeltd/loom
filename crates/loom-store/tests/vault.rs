use std::collections::HashMap;

use loom_core::domain::collection::{Collection, SavedRequest};
use loom_core::domain::environment::AppEnvironment;
use loom_core::domain::group::Group;
use loom_core::domain::model::AuthSettings;
use loom_core::domain::request::KeyValue;
use loom_core::domain::variable::{Variable, VariableKind};
use loom_store::vault::{
    self, BACKUP_FILE, KeyStore, Locked, MemoryKeyStore, Place, Vault, VaultError, VaultKey,
    VaultStatus,
};
use loom_store::{
    Connection, SqliteStore, create_collection, create_group, create_request, delete_environment,
    get_collections, get_environments, get_groups, get_requests, save_environment,
};
use loom_testkit::TempDir;

const HERE: Place<'static> = Place::new("requests", "r", "body");
const TOKEN: &str = "tok-7f3a9c";
const FOLDER_PASS: &str = "folder-pass-41";
const ENV_SECRET: &str = "env-secret-99";
const ENV_PLAIN: &str = "https://plain.example";
const VARIABLE_SECRET: &str = "collection-secret-12";

fn header(key: &str, value: &str) -> KeyValue {
    KeyValue {
        id: key.into(),
        key: key.into(),
        value: value.into(),
        enabled: true,
        description: String::new(),
    }
}

fn seed(conn: &Connection) {
    let mut collection = Collection::new("Shop".into());
    collection.id = "c".into();
    collection.variables = vec![Variable {
        key: "api_secret".into(),
        value: VARIABLE_SECRET.into(),
        kind: VariableKind::Secret,
        ..Variable::new_empty()
    }];
    create_collection(conn, &collection).unwrap();

    let mut auth = AuthSettings::default();
    auth.basic.pass = FOLDER_PASS.into();
    create_group(
        conn,
        &Group {
            id: "g".into(),
            parent_id: "c".into(),
            parent_is_collection: true,
            name: "Admin".into(),
            sort_order: 0,
            auth,
        },
    )
    .unwrap();

    let mut request = SavedRequest::new_in("c".into(), "List".into());
    request.id = "r".into();
    request.bearer_token = TOKEN.into();
    request.basic_pass = "{{password}}".into();
    request.headers = vec![header("X-Api-Key", TOKEN), header("Accept", "text/plain")];
    create_request(conn, &request).unwrap();

    save_environment(
        conn,
        &AppEnvironment {
            id: "e".into(),
            name: "Prod".into(),
            variables: HashMap::from([
                ("token".to_owned(), ENV_SECRET.to_owned()),
                ("base_url".to_owned(), ENV_PLAIN.to_owned()),
            ]),
            secret: ["token".to_owned()].into(),
            ..Default::default()
        },
    )
    .unwrap();
}

fn raw_text(conn: &Connection) -> String {
    let column = |sql: &str| -> Vec<String> {
        let mut stmt = conn.prepare(sql).unwrap();
        stmt.query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    [
        "SELECT data FROM requests",
        "SELECT variables_json || auth_json FROM collections",
        "SELECT auth_json FROM groups",
        "SELECT variables FROM environments",
    ]
    .iter()
    .flat_map(|sql| column(sql))
    .collect::<Vec<_>>()
    .join("\n")
}

fn assert_secrets_readable(conn: &Connection) {
    let request = &get_requests(conn, "c").unwrap()[0];
    assert_eq!(request.bearer_token, TOKEN);
    assert_eq!(request.basic_pass, "{{password}}");
    assert_eq!(request.headers[0].value, TOKEN);
    assert_eq!(get_groups(conn).unwrap()[0].auth.basic.pass, FOLDER_PASS);
    assert_eq!(
        get_collections(conn).unwrap()[0].variables[0].value,
        VARIABLE_SECRET
    );
    let environment = &get_environments(conn).unwrap()[0];
    assert_eq!(environment.variables["token"], ENV_SECRET);
    assert_eq!(environment.variables["base_url"], ENV_PLAIN);
}

#[test]
fn a_sealed_value_opens_with_its_key_only() {
    let key = VaultKey::generate();
    let vault = Vault::new(&key);
    let sealed = vault.seal(HERE, "hunter2").unwrap();
    assert!(vault::is_sealed(&sealed));
    assert!(!sealed.contains("hunter2"));
    assert_ne!(
        sealed,
        vault.seal(HERE, "hunter2").unwrap(),
        "fresh nonce each time"
    );
    assert_eq!(vault.unseal(HERE, &sealed).unwrap(), "hunter2");
    assert_eq!(vault.unseal(HERE, "plain").unwrap(), "plain");
    assert_eq!(
        Vault::new(&VaultKey::generate()).unseal(HERE, &sealed),
        Err(VaultError::WrongKey)
    );
    for elsewhere in [
        Place::new("requests", "r", "bearer_token"),
        Place::new("requests", "s", "body"),
        Place::new("history", "r", "body"),
        Place::new("requestsr", "", "body"),
    ] {
        assert_eq!(vault.unseal(elsewhere, &sealed), Err(VaultError::WrongKey));
    }
    assert_eq!(vault.unseal(HERE, "enc:v2:!!"), Err(VaultError::Malformed));
    assert_eq!(
        vault.unseal(HERE, "enc:v2:AAAA"),
        Err(VaultError::Malformed)
    );
}

#[test]
fn a_recovery_key_round_trips_and_bad_text_is_refused() {
    let key = VaultKey::generate();
    let text = key.to_recovery_text();
    let back = VaultKey::from_recovery_text(&format!(" {} \n", text.as_str())).unwrap();
    let sealed = Vault::new(&key).seal(HERE, "x").unwrap();
    assert_eq!(Vault::new(&back).unseal(HERE, &sealed).unwrap(), "x");
    assert_eq!(
        VaultKey::from_recovery_text("not base64!").unwrap_err(),
        VaultError::BadRecoveryKey
    );
    assert_eq!(
        VaultKey::from_recovery_text("AAAA").unwrap_err(),
        VaultError::BadRecoveryKey
    );
}

#[test]
fn the_first_unlock_seals_every_secret_and_keeps_a_backup() {
    let dir = TempDir::new("vault-migrate");
    let conn = loom_store::open(dir.path()).unwrap();
    seed(&conn);
    let keys = MemoryKeyStore::default();

    let status = vault::unlock(&conn, dir.path(), &keys, true).unwrap();

    assert_eq!(
        status,
        VaultStatus::Sealed {
            keyring: "memory".into(),
            newly_sealed: true
        }
    );
    let raw = raw_text(&conn);
    for secret in [TOKEN, FOLDER_PASS, ENV_SECRET, VARIABLE_SECRET] {
        assert!(!raw.contains(secret), "{secret} is still plaintext");
    }
    assert!(raw.contains("{{password}}"), "references stay readable");
    assert!(raw.contains(ENV_PLAIN), "non-secret values stay readable");
    assert!(dir.path().join(BACKUP_FILE).exists());
    assert_secrets_readable(&conn);
    for file in ["loom.db", "loom.db-wal"] {
        let bytes = std::fs::read(dir.path().join(file)).unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            !text.contains(TOKEN),
            "{file} keeps no stale plaintext pages"
        );
    }

    let second = loom_store::open(dir.path()).unwrap();
    assert_secrets_readable(&second);
}

#[test]
fn a_secret_written_after_unlock_is_ciphertext_in_the_file() {
    let dir = TempDir::new("vault-write");
    let conn = loom_store::open(dir.path()).unwrap();
    let keys = MemoryKeyStore::default();
    vault::unlock(&conn, dir.path(), &keys, true).unwrap();

    seed(&conn);

    let raw = raw_text(&conn);
    assert!(!raw.contains(TOKEN));
    assert!(raw.contains(vault::SEALED_PREFIX));
    assert_secrets_readable(&conn);
}

fn assert_not_on_disk(dir: &TempDir, value: &str) {
    for file in ["loom.db", "loom.db-wal"] {
        let bytes = std::fs::read(dir.path().join(file)).unwrap();
        assert!(
            !bytes
                .windows(value.len())
                .any(|part| part == value.as_bytes()),
            "{file} still holds the value"
        );
    }
}

fn environment_holding(value: &str) -> AppEnvironment {
    AppEnvironment {
        id: "local".into(),
        name: "Local".into(),
        variables: HashMap::from([("token".to_owned(), value.to_owned())]),
        ..Default::default()
    }
}

#[test]
fn a_value_marked_secret_later_leaves_no_readable_copy_behind() {
    let dir = TempDir::new("vault-marked-later");
    let conn = loom_store::open(dir.path()).unwrap();
    vault::unlock(&conn, dir.path(), &MemoryKeyStore::default(), true).unwrap();
    let mut env = environment_holding(ENV_SECRET);
    save_environment(&conn, &env).unwrap();
    env.secret.insert("token".into());
    save_environment(&conn, &env).unwrap();

    let store = SqliteStore::from_connection(conn);
    store.empty_journal().unwrap();

    assert_not_on_disk(&dir, ENV_SECRET);
    assert_eq!(
        get_environments(store.connection()).unwrap()[0].variables["token"],
        ENV_SECRET
    );
}

#[test]
fn a_deleted_value_leaves_no_readable_copy_behind() {
    let dir = TempDir::new("vault-deleted");
    let store = SqliteStore::from_connection(loom_store::open(dir.path()).unwrap());
    save_environment(store.connection(), &environment_holding(ENV_PLAIN)).unwrap();
    store.empty_journal().unwrap();

    delete_environment(store.connection(), "local").unwrap();
    store.empty_journal().unwrap();

    assert_not_on_disk(&dir, ENV_PLAIN);
}

#[test]
fn the_next_start_unlocks_with_the_stored_key_and_drops_the_backup() {
    let dir = TempDir::new("vault-restart");
    let keys = MemoryKeyStore::default();
    {
        let conn = loom_store::open(dir.path()).unwrap();
        seed(&conn);
        vault::unlock(&conn, dir.path(), &keys, true).unwrap();
    }
    let conn = loom_store::open(dir.path()).unwrap();

    let status = vault::unlock(&conn, dir.path(), &keys, true).unwrap();

    assert_eq!(
        status,
        VaultStatus::Sealed {
            keyring: "memory".into(),
            newly_sealed: false
        }
    );
    assert!(!dir.path().join(BACKUP_FILE).exists());
    assert_secrets_readable(&conn);
}

#[test]
fn a_wrong_or_missing_key_locks_and_the_recovery_key_restores() {
    let dir = TempDir::new("vault-wrong-key");
    let keys = MemoryKeyStore::default();
    let conn = loom_store::open(dir.path()).unwrap();
    seed(&conn);
    vault::unlock(&conn, dir.path(), &keys, true).unwrap();
    let recovery = vault::export_recovery_key(&keys).unwrap().unwrap();

    let empty = MemoryKeyStore::default();
    assert_eq!(
        vault::unlock(&conn, dir.path(), &empty, true).unwrap(),
        VaultStatus::Locked(Locked::KeyMissing)
    );
    assert_eq!(
        get_requests(&conn, "c").unwrap()[0].bearer_token,
        "",
        "ciphertext is never handed out as a credential"
    );

    let other = MemoryKeyStore::default();
    other.write(&VaultKey::generate()).unwrap();
    assert_eq!(
        vault::unlock(&conn, dir.path(), &other, true).unwrap(),
        VaultStatus::Locked(Locked::KeyMismatch)
    );
    assert!(vault::import_recovery_key(&conn, &other, "AAAA").is_err());
    let foreign = VaultKey::generate().to_recovery_text();
    assert!(matches!(
        vault::import_recovery_key(&conn, &other, &foreign),
        Err(loom_store::DbError::WrongRecoveryKey)
    ));

    vault::import_recovery_key(&conn, &other, &recovery).unwrap();
    assert!(matches!(
        vault::unlock(&conn, dir.path(), &other, true).unwrap(),
        VaultStatus::Sealed { .. }
    ));
    assert_secrets_readable(&conn);
}

#[test]
fn without_a_keyring_secrets_stay_plaintext_and_sealed_data_locks() {
    let dir = TempDir::new("vault-no-keyring");
    let conn = loom_store::open(dir.path()).unwrap();
    seed(&conn);
    let missing = MemoryKeyStore::unavailable("no Secret Service");

    let status = vault::unlock(&conn, dir.path(), &missing, true).unwrap();

    assert!(matches!(status, VaultStatus::Plaintext { .. }));
    assert!(raw_text(&conn).contains(TOKEN));
    assert!(!dir.path().join(BACKUP_FILE).exists());
    assert!(!vault::is_vault_sealed(&conn).unwrap());

    vault::unlock(&conn, dir.path(), &MemoryKeyStore::default(), true).unwrap();
    assert_eq!(
        vault::unlock(&conn, dir.path(), &missing, true).unwrap(),
        VaultStatus::Locked(Locked::KeyringUnavailable("no Secret Service".into()))
    );
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "needs a Secret Service, which CI starts"]
fn the_secret_service_keeps_the_key() {
    use keyring_core::api::CredentialStoreApi as _;

    let store = zbus_secret_service_keyring_store::Store::new().unwrap();
    let entry = store.build("loom-test", "round-trip", None).unwrap();
    let as_stored_by_0_1 = std::collections::HashMap::from([("target", "default")]);
    let older = store
        .build("loom-test", "round-trip", Some(&as_stored_by_0_1))
        .unwrap();
    older.set_secret(&[7; 32]).unwrap();
    assert_eq!(entry.get_secret().unwrap(), [7; 32]);
    entry.delete_credential().unwrap();
    assert!(matches!(
        entry.get_secret(),
        Err(keyring_core::Error::NoEntry)
    ));

    let dir = TempDir::new("vault-secret-service");
    let conn = loom_store::open(dir.path()).unwrap();
    seed(&conn);
    for newly in [true, false] {
        let keys = vault::OsKeyring::for_data_dir(dir.path()).unwrap();
        let status = vault::unlock(&conn, dir.path(), &keys, true).unwrap();
        assert!(
            matches!(status, VaultStatus::Sealed { newly_sealed, .. } if newly_sealed == newly),
            "{status:?}"
        );
        assert_secrets_readable(&conn);
    }
}

#[test]
fn a_read_only_window_does_not_seal() {
    let dir = TempDir::new("vault-read-only");
    let conn = loom_store::open(dir.path()).unwrap();
    seed(&conn);
    let keys = MemoryKeyStore::default();

    let status = vault::unlock(&conn, dir.path(), &keys, false).unwrap();

    assert!(matches!(status, VaultStatus::Plaintext { .. }));
    assert!(raw_text(&conn).contains(TOKEN));
    assert!(keys.read().unwrap().is_none(), "no key is made");
}

#[test]
fn a_database_from_before_the_vault_reads_as_never_sealed() {
    let dir = TempDir::new("vault-old-schema");
    let conn = loom_store::open(dir.path()).unwrap();
    conn.execute_batch("DROP TABLE vault_meta").unwrap();

    assert!(!vault::is_vault_sealed(&conn).unwrap());
    assert!(matches!(
        vault::unlock(&conn, dir.path(), &MemoryKeyStore::default(), false).unwrap(),
        VaultStatus::Plaintext { .. }
    ));
}

#[test]
fn a_data_folder_keeps_its_name_once_it_is_created() {
    let dir = TempDir::new("vault-new-folder");
    let folder = dir.path().join("not").join("created yet");
    let before = loom_store::proxy_ca_name(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    assert_eq!(loom_store::proxy_ca_name(&folder), before);
    assert_ne!(loom_store::proxy_ca_name(dir.path()), before);
}

#[test]
fn the_capture_authority_s_key_is_only_stored_sealed() {
    use loom_core::capture::ProxyCa;
    let dir = TempDir::new("vault-proxy-ca");
    let ca = ProxyCa {
        name: loom_store::proxy_ca_name(dir.path()),
        cert_pem: "certificate".into(),
        key_pem: "the-private-key".into(),
        created_at: 5,
    };
    let conn = loom_store::open(dir.path()).unwrap();
    assert!(
        loom_store::save_proxy_ca(&conn, &ca).is_err(),
        "no vault, no key on disk"
    );
    assert_eq!(loom_store::load_proxy_ca(&conn).unwrap(), None);

    vault::unlock(&conn, dir.path(), &MemoryKeyStore::default(), true).unwrap();
    loom_store::save_proxy_ca(&conn, &ca).unwrap();
    assert_eq!(loom_store::load_proxy_ca(&conn).unwrap(), Some(ca.clone()));
    let stored: String = conn
        .query_row("SELECT key_sealed FROM proxy_ca", [], |r| r.get(0))
        .unwrap();
    assert!(vault::is_sealed(&stored) && !stored.contains("private"));

    let next = ProxyCa {
        key_pem: "another-key".into(),
        ..ca
    };
    loom_store::save_proxy_ca(&conn, &next).unwrap();
    assert_eq!(loom_store::load_proxy_ca(&conn).unwrap(), Some(next));
}

#[test]
fn a_token_in_a_proxy_rule_is_sealed_at_rest() {
    use loom_core::capture::{CallMatch, MessageSide, ProxyRule, RuleAction};
    use loom_core::store::{Change, WorkspaceStore as _};
    let dir = TempDir::new("vault-proxy-rules");
    let rules = vec![ProxyRule {
        id: "r".into(),
        enabled: true,
        calls: CallMatch::default(),
        action: RuleAction::SetHeader {
            side: MessageSide::Request,
            name: "Authorization".into(),
            value: "Bearer rule-token".into(),
        },
    }];
    let stored = |conn: &Connection| -> String {
        conn.query_row("SELECT rule_json FROM proxy_rules", [], |r| r.get(0))
            .unwrap()
    };
    let mut store = loom_store::SqliteStore::open(dir.path()).unwrap();
    store
        .apply(&[Change::SetProxyRules(rules.clone())])
        .unwrap();
    assert!(stored(store.connection()).contains("rule-token"));

    let keys = MemoryKeyStore::default();
    vault::unlock(store.connection(), dir.path(), &keys, true).unwrap();
    assert!(
        !stored(store.connection()).contains("rule-token"),
        "the first unlock seals it"
    );
    assert_eq!(store.load_workspace().unwrap().proxy_rules, rules);
    store.apply(&[Change::SetProxyRules(rules)]).unwrap();
    assert!(!stored(store.connection()).contains("rule-token"));
}
