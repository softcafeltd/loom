use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use chacha20poly1305::aead::{Aead, Generate, Key, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
#[cfg(not(target_os = "linux"))]
use keyring::{Entry as KeyringEntry, Error as KeyringError};
#[cfg(target_os = "linux")]
use keyring_core::{Entry as KeyringEntry, Error as KeyringError};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
pub use zeroize::Zeroizing;

use loom_core::domain::collection::SavedRequest;
use loom_core::domain::model::AuthSettings;
use loom_core::domain::variable::Variable;
use loom_core::secrets::{
    Field, auth_credential_fields, request_content_fields, request_credential_fields,
    variable_credential_fields,
};
use serde::Serialize;
use serde_json::Value;

use crate::error::DbError;
use crate::sealing;

pub const SEALED_PREFIX: &str = "enc:v2:";
/// Values sealed by the first versions, which open wherever they are put.
pub(crate) const UNBOUND_PREFIX: &str = "enc:v1:";

pub const BACKUP_FILE: &str = "loom.db.pre-vault";

const REQUIRED: &str = "required";
const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 24;
const CHECK_TEXT: &str = "loom vault key check v1";
const CHECK_PLACE: Place<'static> = Place::new("vault_meta", "key_check", "value");

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VaultError {
    #[error("the sealed value is not valid base64 or is too short")]
    Malformed,
    #[error("the sealed value does not open with this key")]
    WrongKey,
    #[error("the sealed value is in an old form that this data no longer uses")]
    Outdated,
    #[error("the value is sealed and its key isn't loaded")]
    NoKey,
    #[error("the value could not be sealed")]
    SealFailed,
    #[error("a recovery key is 32 bytes as base64")]
    BadRecoveryKey,
}

pub struct VaultKey(Zeroizing<[u8; KEY_LEN]>);

impl VaultKey {
    pub fn generate() -> Self {
        let key = Key::<XChaCha20Poly1305>::generate();
        let mut bytes = Zeroizing::new([0_u8; KEY_LEN]);
        bytes.copy_from_slice(&key);
        Self(bytes)
    }

    fn from_slice(bytes: &[u8]) -> Result<Self, VaultError> {
        let bytes: [u8; KEY_LEN] = bytes.try_into().map_err(|_| VaultError::BadRecoveryKey)?;
        Ok(Self(Zeroizing::new(bytes)))
    }

    pub fn to_recovery_text(&self) -> Zeroizing<String> {
        Zeroizing::new(BASE64.encode(self.0.as_slice()))
    }

    pub fn from_recovery_text(text: &str) -> Result<Self, VaultError> {
        let bytes = Zeroizing::new(
            BASE64
                .decode(text.trim())
                .map_err(|_| VaultError::BadRecoveryKey)?,
        );
        Self::from_slice(&bytes)
    }

    fn same_as(&self, other: &Self) -> bool {
        self.0.as_slice() == other.0.as_slice()
    }
}

impl fmt::Debug for VaultKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("VaultKey(..)")
    }
}

/// Where a sealed value is kept. It opens there only, so a value copied to
/// another row or field, such as one sent to another server, is refused.
#[derive(Debug, Clone, Copy)]
pub struct Place<'a> {
    table: &'a str,
    row: &'a str,
    field: &'a str,
}

impl<'a> Place<'a> {
    pub const fn new(table: &'a str, row: &'a str, field: &'a str) -> Self {
        Self { table, row, field }
    }

    /// Each part with its length, so no two places read the same.
    fn to_bytes(self) -> Vec<u8> {
        [self.table, self.row, self.field]
            .iter()
            .flat_map(|part| {
                let length = part.len() as u64;
                length.to_le_bytes().into_iter().chain(part.bytes())
            })
            .collect()
    }
}

#[derive(Clone)]
pub struct Vault {
    cipher: Arc<XChaCha20Poly1305>,
    reads_unbound: bool,
}

impl fmt::Debug for Vault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Vault(..)")
    }
}

impl Vault {
    pub fn new(key: &VaultKey) -> Self {
        Self {
            cipher: Arc::new(XChaCha20Poly1305::new(&Key::<XChaCha20Poly1305>::from(
                *key.0,
            ))),
            reads_unbound: false,
        }
    }

    /// Opens values of the first versions too, for data that still has them.
    #[must_use]
    pub fn reading_unbound(self) -> Self {
        Self {
            reads_unbound: true,
            ..self
        }
    }

    pub fn seal(&self, place: Place<'_>, plain: &str) -> Result<String, VaultError> {
        let nonce = XNonce::generate();
        let payload = Payload {
            msg: plain.as_bytes(),
            aad: &place.to_bytes(),
        };
        let ciphertext = self
            .cipher
            .encrypt(&nonce, payload)
            .map_err(|_| VaultError::SealFailed)?;
        let mut packed = Vec::with_capacity(NONCE_LEN + ciphertext.len());
        packed.extend_from_slice(&nonce);
        packed.extend_from_slice(&ciphertext);
        Ok(format!("{SEALED_PREFIX}{}", BASE64.encode(packed)))
    }

    pub fn unseal(&self, place: Place<'_>, value: &str) -> Result<String, VaultError> {
        if let Some(encoded) = value.strip_prefix(SEALED_PREFIX) {
            return self.open(encoded, &place.to_bytes());
        }
        match value.strip_prefix(UNBOUND_PREFIX) {
            Some(encoded) if self.reads_unbound => self.open(encoded, &[]),
            Some(_) => Err(VaultError::Outdated),
            None => Ok(value.to_owned()),
        }
    }

    fn open(&self, encoded: &str, aad: &[u8]) -> Result<String, VaultError> {
        let packed = BASE64.decode(encoded).map_err(|_| VaultError::Malformed)?;
        if packed.len() < NONCE_LEN {
            return Err(VaultError::Malformed);
        }
        let (nonce, msg) = packed.split_at(NONCE_LEN);
        let nonce = XNonce::try_from(nonce).map_err(|_| VaultError::Malformed)?;
        let plain = self
            .cipher
            .decrypt(&nonce, Payload { msg, aad })
            .map_err(|_| VaultError::WrongKey)?;
        String::from_utf8(plain).map_err(|_| VaultError::Malformed)
    }

    /// `json` with every value of the first versions in it opened.
    fn open_inside(&self, json: &str) -> Option<String> {
        let mut json: Value = serde_json::from_str(json).ok()?;
        self.open_each(&mut json);
        serde_json::to_string(&json).ok()
    }

    fn open_each(&self, json: &mut Value) {
        match json {
            Value::String(text) => {
                if let Some(plain) = text
                    .strip_prefix(UNBOUND_PREFIX)
                    .and_then(|encoded| self.open(encoded, &[]).ok())
                {
                    *text = plain;
                }
            }
            Value::Array(items) => items.iter_mut().for_each(|item| self.open_each(item)),
            Value::Object(fields) => fields.values_mut().for_each(|value| self.open_each(value)),
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }
}

pub fn is_sealed(value: &str) -> bool {
    value.starts_with(SEALED_PREFIX) || value.starts_with(UNBOUND_PREFIX)
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct KeyStoreError(pub String);

pub trait KeyStore: Send + Sync {
    fn describe(&self) -> String;
    fn read(&self) -> Result<Option<VaultKey>, KeyStoreError>;
    fn write(&self, key: &VaultKey) -> Result<(), KeyStoreError>;
}

/// The key of one data directory in the OS keyring.
///
/// The first versions named the entry after the folder as it was written when
/// that folder did not exist yet, and after its resolved path from the second
/// start on. `first_start` is the entry under the former name.
pub struct OsKeyring {
    entry: KeyringEntry,
    first_start: KeyringEntry,
}

impl OsKeyring {
    pub fn for_data_dir(data_dir: &Path) -> Result<Self, KeyStoreError> {
        let accounts = [account_for(data_dir), account_of_path(data_dir)];
        let [entry, first_start] =
            keyring_entries(&accounts).map_err(|e| KeyStoreError(e.to_string()))?;
        Ok(Self { entry, first_start })
    }
}

#[cfg(not(target_os = "linux"))]
fn keyring_entries(accounts: &[String; 2]) -> Result<[KeyringEntry; 2], KeyringError> {
    let [current, former] = accounts;
    Ok([
        KeyringEntry::new(crate::APP_ID, current)?,
        KeyringEntry::new(crate::APP_ID, former)?,
    ])
}

#[cfg(target_os = "linux")]
fn keyring_entries(accounts: &[String; 2]) -> Result<[KeyringEntry; 2], KeyringError> {
    use keyring_core::api::CredentialStoreApi as _;

    let store = zbus_secret_service_keyring_store::Store::new()?;
    let [current, former] = accounts;
    Ok([
        store.build(crate::APP_ID, current, None)?,
        store.build(crate::APP_ID, former, None)?,
    ])
}

fn read_entry(entry: &KeyringEntry) -> Result<Option<VaultKey>, KeyStoreError> {
    match entry.get_secret() {
        Ok(bytes) => VaultKey::from_slice(&Zeroizing::new(bytes))
            .map(Some)
            .map_err(|_| KeyStoreError("the keyring entry is not a vault key".to_owned())),
        Err(KeyringError::NoEntry) => Ok(None),
        Err(e) => Err(KeyStoreError(e.to_string())),
    }
}

/// Names the entry of `data_dir`, the same before and after it is created.
pub(crate) fn account_for(data_dir: &Path) -> String {
    account_of_path(&resolved(data_dir))
}

/// `path` with links resolved, as far as it exists.
fn resolved(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    path.ancestors()
        .find_map(|existing| {
            let start = std::fs::canonicalize(existing).ok()?;
            let rest = path.strip_prefix(existing).ok()?;
            Some(rest.components().fold(start, |path, part| path.join(part)))
        })
        .unwrap_or(path)
}

fn account_of_path(path: &Path) -> String {
    let digest = Sha256::digest(path.to_string_lossy().as_bytes());
    digest[..16].iter().map(|b| format!("{b:02x}")).collect()
}

impl KeyStore for OsKeyring {
    fn describe(&self) -> String {
        if cfg!(target_os = "windows") {
            "Windows Credential Manager".to_owned()
        } else if cfg!(target_os = "macos") {
            "macOS Keychain".to_owned()
        } else {
            "Secret Service".to_owned()
        }
    }

    fn read(&self) -> Result<Option<VaultKey>, KeyStoreError> {
        if let Some(key) = read_entry(&self.entry)? {
            return Ok(Some(key));
        }
        let key = read_entry(&self.first_start)?;
        if let Some(key) = &key {
            let _ = self.write(key);
        }
        Ok(key)
    }

    fn write(&self, key: &VaultKey) -> Result<(), KeyStoreError> {
        self.entry
            .set_secret(key.0.as_slice())
            .map_err(|e| KeyStoreError(e.to_string()))
    }
}

#[derive(Default)]
pub struct MemoryKeyStore {
    key: Mutex<Option<[u8; KEY_LEN]>>,
    unavailable: Option<String>,
}

impl MemoryKeyStore {
    pub fn unavailable(reason: &str) -> Self {
        Self {
            key: Mutex::new(None),
            unavailable: Some(reason.to_owned()),
        }
    }

    fn check(&self) -> Result<(), KeyStoreError> {
        self.unavailable
            .as_ref()
            .map_or(Ok(()), |reason| Err(KeyStoreError(reason.clone())))
    }
}

impl KeyStore for MemoryKeyStore {
    fn describe(&self) -> String {
        "memory".to_owned()
    }

    fn read(&self) -> Result<Option<VaultKey>, KeyStoreError> {
        self.check()?;
        let key = self.key.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(key.map(|bytes| VaultKey(Zeroizing::new(bytes))))
    }

    fn write(&self, key: &VaultKey) -> Result<(), KeyStoreError> {
        self.check()?;
        *self.key.lock().unwrap_or_else(PoisonError::into_inner) = Some(*key.0);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VaultStatus {
    Sealed { keyring: String, newly_sealed: bool },
    Plaintext { reason: String },
    Locked(Locked),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Locked {
    KeyMissing,
    KeyMismatch,
    KeyringUnavailable(String),
}

impl fmt::Display for Locked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KeyMissing | Self::KeyMismatch => {
                f.write_str("Vault key does not match this data; import the recovery key.")
            }
            Self::KeyringUnavailable(reason) => write!(
                f,
                "The data is encrypted but the OS keyring can't be reached ({reason})."
            ),
        }
    }
}

impl fmt::Display for VaultStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sealed { keyring, .. } => {
                write!(f, "Secrets are encrypted; the key is in {keyring}.")
            }
            Self::Plaintext { reason } => write!(f, "Secrets are stored unencrypted: {reason}"),
            Self::Locked(locked) => write!(f, "{locked} Changes made here aren't saved."),
        }
    }
}

static VAULTS: LazyLock<Mutex<HashMap<String, Vault>>> = LazyLock::new(Mutex::default);

fn registry() -> std::sync::MutexGuard<'static, HashMap<String, Vault>> {
    VAULTS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn database_path(conn: &Connection) -> Option<String> {
    conn.path()
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
}

pub(crate) fn for_connection(conn: &Connection) -> Option<Vault> {
    database_path(conn).and_then(|path| registry().get(&path).cloned())
}

fn register(conn: &Connection, vault: Vault) {
    if let Some(path) = database_path(conn) {
        registry().insert(path, vault);
    }
}

fn unregister(conn: &Connection) {
    if let Some(path) = database_path(conn) {
        registry().remove(&path);
    }
}

pub(crate) struct Sealer(Option<Vault>);

impl Sealer {
    pub(crate) fn for_connection(conn: &Connection) -> Self {
        Self(for_connection(conn))
    }

    /// `text` sealed as a whole, or as it is when nothing is sealed here.
    pub(crate) fn text<'a>(
        &self,
        place: Place<'_>,
        text: &'a str,
    ) -> Result<Cow<'a, str>, VaultError> {
        match &self.0 {
            Some(vault) => vault.seal(place, text).map(Cow::Owned),
            None => Ok(Cow::Borrowed(text)),
        }
    }

    pub(crate) fn json<T: Serialize + ?Sized>(
        &self,
        place: Place<'_>,
        value: &T,
    ) -> Result<String, DbError> {
        let json = serde_json::to_string(value)?;
        if self.0.is_none() {
            return Ok(json);
        }
        Ok(self.text(place, &json)?.into_owned())
    }

    pub(crate) fn open_text<'a>(
        &self,
        place: Place<'_>,
        stored: &'a str,
    ) -> Result<Cow<'a, str>, VaultError> {
        let Some(vault) = &self.0 else {
            return if is_sealed(stored) {
                Err(VaultError::NoKey)
            } else {
                Ok(Cow::Borrowed(stored))
            };
        };
        let text = if is_sealed(stored) {
            Cow::Owned(vault.unseal(place, stored)?)
        } else {
            Cow::Borrowed(stored)
        };
        if vault.reads_unbound && text.contains(UNBOUND_PREFIX) {
            return Ok(vault.open_inside(&text).map_or(text, Cow::Owned));
        }
        Ok(text)
    }

    pub(crate) fn request_json(&self, request: &SavedRequest) -> Result<String, DbError> {
        if self.0.is_none() {
            return Ok(serde_json::to_string(request)?);
        }
        let id = request.id.clone();
        let mut request = request.clone();
        self.seal_all("requests", &id, request_credential_fields(&mut request))?;
        self.seal_where(
            "requests",
            &id,
            request_content_fields(&mut request),
            |text| !text.is_empty(),
        )?;
        Ok(serde_json::to_string(&request)?)
    }

    pub(crate) fn auth_json(
        &self,
        table: &str,
        row: &str,
        auth: &AuthSettings,
    ) -> Result<String, DbError> {
        let mut auth = auth.clone();
        self.seal_all(table, row, auth_credential_fields(&mut auth))?;
        Ok(serde_json::to_string(&auth)?)
    }

    pub(crate) fn variables_json(
        &self,
        table: &str,
        row: &str,
        variables: &[Variable],
    ) -> Result<String, DbError> {
        let mut variables = variables.to_vec();
        self.seal_all(table, row, variable_credential_fields(&mut variables))?;
        Ok(serde_json::to_string(&variables)?)
    }

    pub(crate) fn open_request(&self, id: &str, request: &mut SavedRequest) {
        self.unseal_all("requests", id, request_credential_fields(request));
        self.unseal_all("requests", id, request_content_fields(request));
    }

    pub(crate) fn open_auth(&self, table: &str, row: &str, auth: &mut AuthSettings) {
        self.unseal_all(table, row, auth_credential_fields(auth));
    }

    pub(crate) fn open_variables(&self, table: &str, row: &str, variables: &mut [Variable]) {
        self.unseal_all(table, row, variable_credential_fields(variables));
    }

    /// Seals the values that are secrets rather than references to one.
    pub(crate) fn seal_all<'a>(
        &self,
        table: &str,
        row: &str,
        fields: impl Iterator<Item = Field<'a>>,
    ) -> Result<(), VaultError> {
        self.seal_where(table, row, fields, loom_core::secrets::is_secret_value)
    }

    fn seal_where<'a>(
        &self,
        table: &str,
        row: &str,
        fields: impl Iterator<Item = Field<'a>>,
        is_sealed: fn(&str) -> bool,
    ) -> Result<(), VaultError> {
        let Some(vault) = &self.0 else {
            return Ok(());
        };
        for Field { name, value } in fields {
            if is_sealed(value) {
                *value = vault.seal(Place::new(table, row, &name), value)?;
            }
        }
        Ok(())
    }

    pub(crate) fn unseal_all<'a>(
        &self,
        table: &str,
        row: &str,
        fields: impl Iterator<Item = Field<'a>>,
    ) {
        for Field { name, value } in fields {
            if !is_sealed(value) {
                continue;
            }
            let opened = self.0.as_ref().map_or(Err(VaultError::NoKey), |vault| {
                vault.unseal(Place::new(table, row, &name), value)
            });
            *value = opened.unwrap_or_else(|e| {
                if e != VaultError::NoKey {
                    eprintln!("loom: {name} of {table} {row} can't be opened: {e}");
                }
                String::new()
            });
        }
    }
}

pub(crate) fn meta(conn: &Connection, key: &str) -> Result<Option<String>, DbError> {
    let has_table: bool = conn.query_row(
        "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'vault_meta'",
        [],
        |r| r.get(0),
    )?;
    if !has_table {
        return Ok(None);
    }
    Ok(conn
        .query_row(
            "SELECT value FROM vault_meta WHERE key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()?)
}

fn key_opens(conn: &Connection, key: &VaultKey) -> Result<Option<bool>, DbError> {
    Ok(meta(conn, "key_check")?.map(|check| {
        Vault::new(key)
            .reading_unbound()
            .unseal(CHECK_PLACE, &check)
            .is_ok_and(|plain| plain == CHECK_TEXT)
    }))
}

pub fn unlock(
    conn: &Connection,
    data_dir: &Path,
    keys: &dyn KeyStore,
    writable: bool,
) -> Result<VaultStatus, DbError> {
    unregister(conn);
    let sealed_before = meta(conn, "key_check")?.is_some();
    let stored = match keys.read() {
        Ok(stored) => stored,
        Err(e) if sealed_before => return Ok(VaultStatus::Locked(Locked::KeyringUnavailable(e.0))),
        Err(e) => {
            return Ok(VaultStatus::Plaintext {
                reason: format!("no OS keyring is available ({e})."),
            });
        }
    };
    if sealed_before {
        let Some(key) = stored else {
            return Ok(VaultStatus::Locked(Locked::KeyMissing));
        };
        if key_opens(conn, &key)? != Some(true) {
            return Ok(VaultStatus::Locked(Locked::KeyMismatch));
        }
        let vault = Vault::new(&key);
        if sealing::is_done(conn)? {
            register(conn, vault);
            if writable {
                remove_backup(data_dir);
            }
        } else {
            register(conn, vault.clone().reading_unbound());
            if writable {
                back_up(conn, data_dir)?;
                sealing::run(conn)?;
                register(conn, vault);
            }
        }
        return Ok(VaultStatus::Sealed {
            keyring: keys.describe(),
            newly_sealed: false,
        });
    }
    if !writable {
        return Ok(VaultStatus::Plaintext {
            reason: "this window can't write the data, so it was not encrypted.".to_owned(),
        });
    }
    let key = match stored {
        Some(key) => key,
        None => match store_new_key(keys) {
            Ok(key) => key,
            Err(e) => {
                return Ok(VaultStatus::Plaintext {
                    reason: format!("the OS keyring refused the key ({e})."),
                });
            }
        },
    };
    back_up(conn, data_dir)?;
    seal_database(conn, &key)?;
    Ok(VaultStatus::Sealed {
        keyring: keys.describe(),
        newly_sealed: true,
    })
}

fn store_new_key(keys: &dyn KeyStore) -> Result<VaultKey, KeyStoreError> {
    let key = VaultKey::generate();
    keys.write(&key)?;
    match keys.read()? {
        Some(read) if read.same_as(&key) => Ok(key),
        _ => Err(KeyStoreError(
            "the stored key could not be read back".to_owned(),
        )),
    }
}

fn back_up(conn: &Connection, data_dir: &Path) -> Result<(), DbError> {
    let backup = data_dir.join(BACKUP_FILE);
    if backup.exists() {
        std::fs::remove_file(&backup)
            .map_err(|e| crate::data_dir::fs_error("replace", &backup, &e))?;
    }
    conn.execute("VACUUM INTO ?1", params![backup.to_string_lossy()])?;
    crate::data_dir::restrict(&backup, 0o600)
        .map_err(|e| crate::data_dir::fs_error("protect", &backup, &e))?;
    Ok(())
}

fn remove_backup(data_dir: &Path) {
    let backup = data_dir.join(BACKUP_FILE);
    if backup.exists()
        && let Err(e) = std::fs::remove_file(&backup)
    {
        eprintln!("loom: cannot remove {}: {e}", backup.display());
    }
}

fn seal_database(conn: &Connection, key: &VaultKey) -> Result<(), DbError> {
    let vault = Vault::new(key);
    conn.execute(
        "INSERT OR REPLACE INTO vault_meta (key, value) VALUES ('key_check', ?1), ('sealed_at', ?2)",
        params![
            vault.seal(CHECK_PLACE, CHECK_TEXT)?,
            loom_core::time::now_millis().to_string()
        ],
    )?;
    register(conn, vault);
    sealing::run(conn)
}

/// Whether the user wants nothing saved when it can't be encrypted. `None`
/// for data from before this was kept here.
pub fn is_required(conn: &Connection) -> Result<Option<bool>, DbError> {
    Ok(meta(conn, REQUIRED)?.map(|value| value == "1"))
}

pub fn set_required(conn: &Connection, is_required: bool) -> Result<(), DbError> {
    set_meta(conn, REQUIRED, if is_required { "1" } else { "0" })
}

pub(crate) fn set_meta(conn: &Connection, key: &str, value: &str) -> Result<(), DbError> {
    conn.execute(
        "INSERT OR REPLACE INTO vault_meta (key, value) VALUES (?1, ?2)",
        params![key, value],
    )?;
    Ok(())
}

pub fn import_recovery_key(
    conn: &Connection,
    keys: &dyn KeyStore,
    recovery: &str,
) -> Result<(), DbError> {
    let key = VaultKey::from_recovery_text(recovery)?;
    if key_opens(conn, &key)? == Some(false) {
        return Err(DbError::WrongRecoveryKey);
    }
    Ok(keys.write(&key)?)
}

pub fn export_recovery_key(
    keys: &dyn KeyStore,
) -> Result<Option<Zeroizing<String>>, KeyStoreError> {
    Ok(keys.read()?.map(|key| key.to_recovery_text()))
}

pub fn is_vault_sealed(conn: &Connection) -> Result<bool, DbError> {
    Ok(meta(conn, "key_check")?.is_some())
}
