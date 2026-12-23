use super::auth::ParsedAuth;
use super::body::ImportedBody;
use super::file::{
    PostmanAuth, PostmanCollection, PostmanFolder, PostmanItem, PostmanPathVariable,
    PostmanRequestItem, PostmanUrl, PostmanVariable,
};
use crate::import::ImportOutcome;
use loom_core::domain::{
    collection::{Collection, SavedRequest},
    group::{ImportedCollection, ImportedGroup},
    model::AuthSettings as RequestAuth,
    passthrough::Passthrough,
    request::{AuthType, BodyType, HttpMethod, KeyValue},
};
use loom_core::example::{MAX_EXAMPLES_PER_REQUEST, SavedExample, push_example};
use loom_core::script_chain::{Listen, event_script};
use serde_json::{Map, Value};

/// A v2.0 or v2.1 collection file, with warnings for what it held that
/// Loom can't represent.
pub fn import(json: &str) -> Result<ImportOutcome, String> {
    let file: PostmanCollection =
        serde_json::from_str(json).map_err(|e| format!("Invalid Postman JSON: {e}"))?;
    let (collection, warnings) = convert(file);
    Ok(ImportOutcome {
        collections: vec![collection],
        environments: Vec::new(),
        warnings,
        spec: None,
    })
}

/// The collection a parsed file describes, plus warnings about what it
/// held that Loom can't represent.
pub(super) fn convert(file: PostmanCollection) -> (ImportedCollection, Vec<String>) {
    let mut collection = Collection::new(file.info.name);
    collection.variables = file
        .variable
        .into_iter()
        .map(PostmanVariable::into_row)
        .collect();
    let mut importer = Importer {
        collection_id: collection.id.clone(),
        warnings: Vec::new(),
        passthrough: Passthrough::default(),
    };
    collection.auth = importer
        .auth(file.auth.as_ref(), &collection.name)
        .unwrap_or_default();
    // Folders become groups, so the imported tree matches what the user sees
    // in Postman.
    let root = Parent { group_id: None };
    let (requests, groups) = importer.items(root, &file.item);
    let mut passthrough = importer.passthrough;
    passthrough.info = file.info.extra;
    passthrough.info.remove("_postman_id");
    passthrough.info.remove("schema");
    passthrough.root = file.extra;
    let mut warnings = importer.warnings;
    warnings.extend(kept_but_unused(&passthrough));
    collection.passthrough = passthrough;
    let converted = ImportedCollection {
        collection,
        requests,
        groups,
        flows: Vec::new(),
    };
    (converted, warnings)
}

/// Moves a request's pre-request and test scripts out of its kept fields
/// into the request's own script fields, where they are edited and run.
/// Events of other kinds, and disabled ones, stay kept.
fn take_request_scripts(kept: &mut Map<String, Value>, req: &mut SavedRequest) {
    let Some(events) = kept.get("event").cloned() else {
        return;
    };
    if let Some(source) = event_script(&events, Listen::PreRequest) {
        req.pre_request_script = source;
    }
    if let Some(source) = event_script(&events, Listen::Test) {
        req.test_script = source;
    }
    let left: Vec<Value> = events
        .as_array()
        .into_iter()
        .flatten()
        .filter(|event| !is_enabled_script_event(event))
        .cloned()
        .collect();
    if left.is_empty() {
        kept.remove("event");
    } else {
        kept.insert("event".to_owned(), Value::Array(left));
    }
}

fn example_from_postman(entry: &Value) -> Option<SavedExample> {
    let entry = entry.as_object()?;
    let text = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default();
    let status = entry
        .get("code")
        .and_then(Value::as_u64)
        .and_then(|code| u16::try_from(code).ok())?;
    let headers: Vec<(String, String)> = entry
        .get("header")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|header| {
            let key = header.get("key")?.as_str()?;
            let value = header
                .get("value")
                .and_then(Value::as_str)
                .unwrap_or_default();
            Some((key.to_owned(), value.to_owned()))
        })
        .collect();
    let name = match text("name") {
        "" => "Example",
        name => name,
    };
    SavedExample::from_parts(name, status, text("status"), &headers, text("body"), 0).ok()
}

fn is_enabled_script_event(event: &Value) -> bool {
    matches!(
        event.get("listen").and_then(Value::as_str),
        Some("prerequest" | "test")
    ) && event.get("disabled").and_then(Value::as_bool) != Some(true)
}

/// A warning for what the file holds that is kept for export but that
/// Loom does not act on: variables set on a folder or request.
fn kept_but_unused(passthrough: &Passthrough) -> Option<String> {
    let scoped_variables = passthrough
        .items
        .values()
        .filter(|entry| entry.contains_key("variable"))
        .count();
    let mut parts = Vec::new();
    if scoped_variables > 0 {
        parts.push(format!(
            "variables on {scoped_variables} folder(s) or request(s), which are not applied"
        ));
    }
    (!parts.is_empty()).then(|| format!("Kept for export: {}", parts.join("; ")))
}

/// One import run: the collection every request belongs to, at any depth,
/// and the warnings collected on the way.
struct Importer {
    collection_id: String,
    warnings: Vec<String>,
    passthrough: Passthrough,
}

/// Where converted items attach.
#[derive(Clone, Copy)]
struct Parent<'a> {
    /// The enclosing folder's group id; `None` at the collection root.
    group_id: Option<&'a str>,
}

impl Importer {
    /// One `item` list as (requests, folders). Both share one ordering
    /// sequence, as they do in Postman.
    fn items(
        &mut self,
        parent: Parent<'_>,
        items: &[PostmanItem],
    ) -> (Vec<SavedRequest>, Vec<ImportedGroup>) {
        let mut requests = Vec::new();
        let mut groups = Vec::new();
        for (order, item) in (0_i64..).zip(items) {
            match item {
                PostmanItem::Request(item) => requests.push(self.request(parent, item, order)),
                PostmanItem::Folder(folder) => groups.push(self.folder(parent, folder, order)),
            }
        }
        (requests, groups)
    }

    fn folder(
        &mut self,
        parent: Parent<'_>,
        folder: &PostmanFolder,
        sort_order: i64,
    ) -> ImportedGroup {
        let id = uuid::Uuid::new_v4().to_string();
        if !folder.extra.is_empty() {
            self.passthrough
                .items
                .insert(id.clone(), folder.extra.clone());
        }
        let auth = self
            .auth(folder.auth.as_ref(), &folder.name)
            .unwrap_or_else(RequestAuth::inheriting);
        let inside = Parent {
            group_id: Some(&id),
        };
        let (requests, groups) = self.items(inside, &folder.item);
        ImportedGroup {
            parent_id: parent.group_id.unwrap_or(&self.collection_id).to_owned(),
            parent_is_collection: parent.group_id.is_none(),
            name: folder.name.clone(),
            sort_order,
            auth,
            requests,
            groups,
            id,
        }
    }

    fn request(
        &mut self,
        parent: Parent<'_>,
        item: &PostmanRequestItem,
        sort_order: i64,
    ) -> SavedRequest {
        let r = &item.request;
        // The group id is what places the request inside its folder: the
        // tree is rebuilt from it after the import is saved.
        let mut req = SavedRequest::new_in_group(
            self.collection_id.clone(),
            parent.group_id.map(str::to_owned),
            item.name.clone(),
            sort_order,
        );
        req.method = match r.method.as_deref().map(str::parse) {
            None => HttpMethod::Get,
            Some(Ok(method)) => method,
            Some(Err(_)) => {
                self.warnings.push(format!(
                    "\"{}\" uses {}, which Loom can't send, so it was imported as GET",
                    item.name,
                    r.method.as_deref().unwrap_or_default()
                ));
                HttpMethod::Get
            }
        };
        (req.url, req.params, req.path_variables) = url_and_params(r.url.as_ref());
        req.headers = r
            .header
            .iter()
            .flatten()
            .map(|h| key_value(&h.key, &h.value, h.disabled, h.description.as_ref()))
            .collect();
        ImportedBody::from_postman(r.body.as_ref()).apply_to(&mut req);
        if req.body_type == BodyType::Binary {
            self.warnings.push(format!(
                "\"{}\" sends a file as its body; pick the file again before sending",
                item.name
            ));
        }
        match self.auth(r.auth.as_ref(), &item.name) {
            Some(auth) => req.apply_auth(auth),
            None => req.auth_type = AuthType::Inherit,
        }
        let mut kept = item.extra.clone();
        take_follow_redirects(&mut kept, &mut req);
        take_request_scripts(&mut kept, &mut req);
        self.take_examples(&mut kept, &mut req);
        if !r.extra.is_empty() {
            kept.insert("request".to_owned(), Value::Object(r.extra.clone()));
        }
        if !kept.is_empty() {
            self.passthrough.items.insert(req.id.clone(), kept);
        }
        req
    }

    fn take_examples(&mut self, kept: &mut Map<String, Value>, req: &mut SavedRequest) {
        let Some(Value::Array(entries)) = kept.remove("response") else {
            return;
        };
        let mut skipped = 0;
        for entry in &entries {
            let kept_example = example_from_postman(entry)
                .is_some_and(|example| push_example(&mut req.examples, example).is_ok());
            if !kept_example {
                skipped += 1;
            }
        }
        if skipped > 0 {
            self.warnings.push(format!(
                "\"{}\": {skipped} saved response(s) were skipped (too large, malformed or over the limit of {MAX_EXAMPLES_PER_REQUEST})",
                req.name
            ));
        }
    }

    /// The auth `item` sets itself, or `None` when it inherits its parent's:
    /// both a missing block and `inherit` mean that in Postman.
    fn auth(&mut self, own: Option<&PostmanAuth>, item: &str) -> Option<RequestAuth> {
        let own = own.filter(|a| a.kind != "inherit")?;
        let Some(parsed) = ParsedAuth::from_postman(own) else {
            self.warnings.push(format!(
                "\"{item}\" uses {} auth, which Loom can't send, so it was imported without auth",
                own.kind
            ));
            return Some(RequestAuth::default());
        };
        if let Some(note) = parsed.note {
            self.warnings.push(format!("\"{item}\" {note}"));
        }
        Some(parsed.auth)
    }
}

/// The URL, its params table and its path variables. A query given as
/// `url.query` moves into the table and out of the URL, so it isn't sent twice.
fn url_and_params(url: Option<&PostmanUrl>) -> (String, Vec<KeyValue>, Vec<KeyValue>) {
    let object = match url {
        None => return (String::new(), Vec::new(), Vec::new()),
        Some(PostmanUrl::Raw(raw)) => return (raw.clone(), Vec::new(), Vec::new()),
        Some(PostmanUrl::Object(object)) => object,
    };
    let raw = object.url();
    let params: Vec<KeyValue> = object
        .query
        .iter()
        .flatten()
        .map(|p| {
            key_value(
                &p.key,
                p.value.as_deref().unwrap_or_default(),
                p.disabled,
                p.description.as_ref(),
            )
        })
        .collect();
    let url = match raw.find('?') {
        Some(i) if !params.is_empty() => raw[..i].to_owned(),
        _ => raw,
    };
    let path_variables = object
        .variable
        .iter()
        .flatten()
        .filter(|v| !v.key.is_empty())
        .map(PostmanPathVariable::to_row)
        .collect();
    (url, params, path_variables)
}

/// A row's description: Postman writes it as text or as `{"content": …, "type": …}`.
pub(super) fn description_text(description: Option<&Value>) -> String {
    match description {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Object(object)) => object
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        _ => String::new(),
    }
}

pub(super) fn key_value(
    key: &str,
    value: &str,
    disabled: bool,
    description: Option<&Value>,
) -> KeyValue {
    KeyValue {
        id: uuid::Uuid::new_v4().to_string(),
        key: key.to_owned(),
        value: value.to_owned(),
        enabled: !disabled,
        description: description_text(description),
    }
}

/// Moves `protocolProfileBehavior.followRedirects` into the request; the
/// rest of the behaviour object stays kept for export.
fn take_follow_redirects(kept: &mut Map<String, Value>, req: &mut SavedRequest) {
    let Some(Value::Object(behavior)) = kept.get_mut("protocolProfileBehavior") else {
        return;
    };
    let Some(follow) = behavior.get("followRedirects").and_then(Value::as_bool) else {
        return;
    };
    behavior.remove("followRedirects");
    req.follow_redirects = Some(follow);
    if behavior.is_empty() {
        kept.remove("protocolProfileBehavior");
    }
}
