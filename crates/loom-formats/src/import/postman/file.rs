use super::reader::{description_text, key_value};
use loom_core::domain::{
    request::KeyValue,
    variable::{Variable, VariableKind},
};
use serde::Deserialize;
use serde_json::{Map, Value};

#[derive(Deserialize)]
pub(super) struct PostmanCollection {
    pub(super) info: PostmanInfo,
    pub(super) item: Vec<PostmanItem>,
    /// Inherited by every folder and request that doesn't set its own.
    pub(super) auth: Option<PostmanAuth>,
    #[serde(default)]
    pub(super) variable: Vec<PostmanVariable>,
    /// Everything else (`event`, `description`, ...), kept for export.
    #[serde(flatten)]
    pub(super) extra: Map<String, Value>,
}

#[derive(Deserialize)]
pub(super) struct PostmanInfo {
    pub(super) name: String,
    #[serde(flatten)]
    pub(super) extra: Map<String, Value>,
}

/// A collection variable.
#[derive(Deserialize)]
pub(super) struct PostmanVariable {
    #[serde(default)]
    pub(super) key: String,
    #[serde(default)]
    pub(super) value: Value,
    #[serde(default)]
    pub(super) disabled: bool,
    #[serde(rename = "type", default)]
    pub(super) kind: String,
    pub(super) description: Option<Value>,
}

impl PostmanVariable {
    pub(super) fn into_row(self) -> Variable {
        let value = match self.value {
            Value::Null => String::new(),
            Value::String(text) => text,
            other => other.to_string(),
        };
        Variable {
            key: self.key,
            value,
            enabled: !self.disabled,
            description: description_text(self.description.as_ref()),
            kind: VariableKind::from_postman(&self.kind),
            ..Variable::new_empty()
        }
    }
}

/// One entry of an `item` list. Postman tells a folder from a request only
/// by which field is present, so an entry is read loosely first and sorted
/// out in `TryFrom<RawItem>`. That way a broken entry is reported by name,
/// with the real reason, instead of as "did not match any variant".
///
/// Both payloads are boxed: each is hundreds of bytes, mostly unused `Option`s.
#[derive(Deserialize)]
#[serde(try_from = "RawItem")]
pub(super) enum PostmanItem {
    Folder(Box<PostmanFolder>),
    Request(Box<PostmanRequestItem>),
}

#[derive(Deserialize)]
#[serde(expecting = "a Postman item (a request or a folder)")]
pub(super) struct RawItem {
    #[serde(default)]
    pub(super) name: String,
    pub(super) item: Option<Vec<PostmanItem>>,
    /// Raw JSON, parsed in `try_from`, so its errors can name the item.
    pub(super) request: Option<Value>,
    /// A folder's auth. A request's auth lives inside `request`.
    pub(super) auth: Option<Value>,
    #[serde(flatten)]
    pub(super) extra: Map<String, Value>,
}

pub(super) struct PostmanFolder {
    pub(super) name: String,
    pub(super) item: Vec<PostmanItem>,
    pub(super) auth: Option<PostmanAuth>,
    pub(super) extra: Map<String, Value>,
}

pub(super) struct PostmanRequestItem {
    pub(super) name: String,
    pub(super) request: PostmanRequest,
    pub(super) extra: Map<String, Value>,
}

/// Why an entry of an `item` list can't be imported. `serde_json` appends the
/// line and column of the entry.
#[derive(Debug)]
pub(super) enum ItemError {
    /// No `request` and no `item`: neither a request nor a folder.
    Unrecognised { name: String },
    Request {
        name: String,
        reason: serde_json::Error,
    },
    FolderAuth {
        name: String,
        reason: serde_json::Error,
    },
}

impl std::fmt::Display for ItemError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unrecognised { name } => write!(
                f,
                "item \"{name}\" is neither a request nor a folder: it has no \"request\" or \"item\""
            ),
            Self::Request { name, reason } => write!(f, "request \"{name}\" is invalid: {reason}"),
            Self::FolderAuth { name, reason } => {
                write!(f, "folder \"{name}\" has invalid auth: {reason}")
            }
        }
    }
}

impl TryFrom<RawItem> for PostmanItem {
    type Error = ItemError;

    fn try_from(raw: RawItem) -> Result<Self, ItemError> {
        let RawItem {
            name,
            item,
            request,
            auth,
            extra,
        } = raw;
        if let Some(item) = item {
            let auth = auth
                .map(serde_json::from_value)
                .transpose()
                .map_err(|reason| ItemError::FolderAuth {
                    name: name.clone(),
                    reason,
                })?;
            return Ok(Self::Folder(Box::new(PostmanFolder {
                name,
                item,
                auth,
                extra,
            })));
        }
        let request = match request {
            // Both schema versions allow the short form `"request": "<url>"`.
            Some(Value::String(url)) => PostmanRequest::from_url(url),
            Some(value) => serde_json::from_value(value).map_err(|reason| ItemError::Request {
                name: name.clone(),
                reason,
            })?,
            None => return Err(ItemError::Unrecognised { name }),
        };
        Ok(Self::Request(Box::new(PostmanRequestItem {
            name,
            request,
            extra,
        })))
    }
}

#[derive(Deserialize, Default)]
pub(super) struct PostmanRequest {
    pub(super) method: Option<String>,
    pub(super) url: Option<PostmanUrl>,
    pub(super) header: Option<Vec<PostmanHeader>>,
    pub(super) body: Option<PostmanBody>,
    pub(super) auth: Option<PostmanAuth>,
    /// Everything else (`description`, `proxy`, ...), kept for export.
    #[serde(flatten)]
    pub(super) extra: Map<String, Value>,
}

impl PostmanRequest {
    /// The short form `"request": "<url>"`, which means a plain GET.
    fn from_url(url: String) -> Self {
        Self {
            url: Some(PostmanUrl::Raw(url)),
            ..Self::default()
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum PostmanUrl {
    Raw(String),
    Object(Box<PostmanUrlObject>),
}

#[derive(Deserialize)]
pub(super) struct PostmanUrlObject {
    pub(super) raw: Option<String>,
    pub(super) protocol: Option<String>,
    /// Labels (`["api", "example", "com"]`) or the whole host as one string.
    pub(super) host: Option<Value>,
    pub(super) port: Option<String>,
    /// Segments, each a string or a `{"value": …}` object, or one string.
    pub(super) path: Option<Value>,
    pub(super) query: Option<Vec<PostmanParam>>,
    /// Values for the `:name` segments of the path.
    pub(super) variable: Option<Vec<PostmanPathVariable>>,
}

#[derive(Deserialize)]
pub(super) struct PostmanPathVariable {
    #[serde(default)]
    pub(super) key: String,
    #[serde(default)]
    pub(super) value: Value,
    #[serde(default)]
    pub(super) disabled: bool,
    pub(super) description: Option<Value>,
}

impl PostmanPathVariable {
    pub(super) fn to_row(&self) -> KeyValue {
        let value = match &self.value {
            Value::Null => String::new(),
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        key_value(&self.key, &value, self.disabled, self.description.as_ref())
    }
}

impl PostmanUrlObject {
    /// `raw`, or the URL rebuilt from its parts when a file leaves `raw` out.
    pub(super) fn url(&self) -> String {
        if let Some(raw) = &self.raw {
            return raw.clone();
        }
        let mut url = String::new();
        if let Some(protocol) = &self.protocol {
            url.push_str(protocol);
            url.push_str("://");
        }
        url.push_str(&joined(self.host.as_ref(), "."));
        if let Some(port) = &self.port {
            url.push(':');
            url.push_str(port);
        }
        let path = joined(self.path.as_ref(), "/");
        if !path.is_empty() {
            url.push('/');
            url.push_str(path.trim_start_matches('/'));
        }
        url
    }
}

/// A host or path given either as one string or as a list of parts.
fn joined(parts: Option<&Value>, separator: &str) -> String {
    let part = |value: &Value| match value {
        Value::String(text) => text.clone(),
        other => other
            .get("value")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
    };
    match parts {
        Some(Value::Array(parts)) => parts.iter().map(part).collect::<Vec<_>>().join(separator),
        Some(Value::String(text)) => text.clone(),
        _ => String::new(),
    }
}

#[derive(Deserialize)]
pub(super) struct PostmanHeader {
    pub(super) key: String,
    pub(super) value: String,
    #[serde(default)]
    pub(super) disabled: bool,
    pub(super) description: Option<Value>,
}

/// A query param or an `urlencoded` body field.
#[derive(Deserialize)]
pub(super) struct PostmanParam {
    pub(super) key: String,
    pub(super) value: Option<String>,
    #[serde(default)]
    pub(super) disabled: bool,
    pub(super) description: Option<Value>,
}

#[derive(Deserialize)]
pub(super) struct PostmanBody {
    pub(super) mode: Option<String>,
    pub(super) raw: Option<String>,
    pub(super) options: Option<PostmanBodyOptions>,
    pub(super) formdata: Option<Vec<PostmanFormField>>,
    pub(super) urlencoded: Option<Vec<PostmanParam>>,
    pub(super) graphql: Option<PostmanGraphQl>,
    pub(super) file: Option<PostmanBodyFile>,
}

/// A `file` body: the path of the file Postman sends as the whole body.
#[derive(Deserialize)]
pub(super) struct PostmanBodyFile {
    pub(super) src: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct PostmanBodyOptions {
    pub(super) raw: Option<PostmanRawOptions>,
}

/// What a raw body's text is: `json`, `text`, `xml`, `html` or `javascript`.
#[derive(Deserialize)]
pub(super) struct PostmanRawOptions {
    pub(super) language: Option<String>,
}

/// Postman's GraphQL body: the query and its variables live side by side. Older
/// exports carry the variables as a JSON *string*, newer ones as an object, so
/// both shapes are accepted and normalised to text.
#[derive(Deserialize)]
pub(super) struct PostmanGraphQl {
    pub(super) query: Option<String>,
    pub(super) variables: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PostmanFormField {
    pub(super) key: String,
    pub(super) value: Option<String>,
    #[serde(rename = "type", default)]
    pub(super) field_type: String,
    #[serde(default)]
    pub(super) disabled: bool,
    /// A file field's path: one string, or a list when it holds several files.
    pub(super) src: Option<Value>,
    pub(super) content_type: Option<String>,
    pub(super) description: Option<Value>,
}

impl PostmanFormField {
    /// The first file a file field names.
    pub(super) fn file_name(&self) -> Option<String> {
        match self.src.as_ref()? {
            Value::String(path) => Some(path.clone()),
            Value::Array(paths) => paths.iter().find_map(Value::as_str).map(str::to_owned),
            _ => None,
        }
        .filter(|path| !path.is_empty())
    }
}

/// An `auth` block. Only the settings of schemes Loom can send are read;
/// any other scheme is known by its `type` alone.
#[derive(Deserialize)]
pub(super) struct PostmanAuth {
    #[serde(rename = "type")]
    pub(super) kind: String,
    pub(super) bearer: Option<AuthSettings>,
    pub(super) basic: Option<AuthSettings>,
    pub(super) apikey: Option<AuthSettings>,
    pub(super) jwt: Option<AuthSettings>,
    pub(super) oauth2: Option<AuthSettings>,
    pub(super) digest: Option<AuthSettings>,
    pub(super) awsv4: Option<AuthSettings>,
}

/// One scheme's settings: v2.1 writes a `[{"key", "value"}]` list, v2.0 a
/// plain object.
#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum AuthSettings {
    List(Vec<AuthSetting>),
    Map(serde_json::Map<String, Value>),
}

#[derive(Deserialize)]
pub(super) struct AuthSetting {
    pub(super) key: String,
    #[serde(default)]
    pub(super) value: Value,
}

impl AuthSettings {
    /// The setting `key` as text. Booleans and numbers (`isSecretBase64Encoded:
    /// false`) come back in their JSON spelling.
    pub(super) fn get(&self, key: &str) -> Option<String> {
        let value = match self {
            Self::List(list) => list.iter().find(|s| s.key == key).map(|s| &s.value),
            Self::Map(map) => map.get(key),
        };
        match value? {
            Value::Null => None,
            Value::String(text) => Some(text.clone()),
            other => Some(other.to_string()),
        }
    }
}
