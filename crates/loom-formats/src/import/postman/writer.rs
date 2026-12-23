use super::auth::export_auth;
use super::body::export_body;
use crate::import::ExportOptions;
use loom_core::domain::{
    collection::SavedRequest,
    group::{ImportedCollection, ImportedGroup},
    model::AuthKind,
    passthrough::Passthrough,
    request::{AuthType, KeyValue, reconcile_url_params},
    variable::{Variable, VariableKind},
};
use loom_core::example::SavedExample;
use loom_core::script_chain::events_json;
use serde_json::{Map, Value, json};

fn examples_json(examples: &[SavedExample]) -> Value {
    Value::Array(
        examples
            .iter()
            .map(|example| {
                json!({
                    "name": example.name,
                    "status": example.status_text,
                    "code": example.status,
                    "header": example
                        .headers
                        .iter()
                        .map(|(key, value)| json!({ "key": key, "value": value }))
                        .collect::<Vec<_>>(),
                    "body": example.body,
                })
            })
            .collect(),
    )
}

/// The collection as a Postman v2.1 file.
pub fn export(imported: &ImportedCollection, options: ExportOptions) -> String {
    let imported = options.apply(imported);
    let collection = &imported.collection;
    let passthrough = &collection.passthrough;

    let mut info = Map::new();
    info.insert("_postman_id".to_owned(), json!(collection.id));
    info.insert("name".to_owned(), json!(collection.name));
    info.insert(
        "schema".to_owned(),
        json!("https://schema.getpostman.com/json/collection/v2.1.0/collection.json"),
    );
    add_missing(&mut info, &passthrough.info);

    let mut root = Map::new();
    root.insert("info".to_owned(), Value::Object(info));
    root.insert(
        "item".to_owned(),
        Value::Array(export_items(
            &imported.groups,
            &imported.requests,
            passthrough,
        )),
    );
    if !matches!(collection.auth.active, AuthKind::None | AuthKind::Inherit) {
        root.insert("auth".to_owned(), export_auth(&collection.auth));
    }
    if !collection.variables.is_empty() {
        root.insert(
            "variable".to_owned(),
            Value::Array(export_variables(&collection.variables)),
        );
    }
    add_missing(&mut root, &passthrough.root);

    loom_core::text::pretty_value(&Value::Object(root), false)
}

/// Copies the entries of `extra` that `target` doesn't have, so what
/// Loom writes itself is never overridden by what was kept.
fn add_missing(target: &mut Map<String, Value>, extra: &Map<String, Value>) {
    for (key, value) in extra {
        if !target.contains_key(key) {
            target.insert(key.clone(), value.clone());
        }
    }
}

pub(super) fn add_description(row: &mut Map<String, Value>, description: &str) {
    if !description.is_empty() {
        row.insert("description".to_owned(), json!(description));
    }
}

fn key_value_json(row: &KeyValue) -> Map<String, Value> {
    let mut object = Map::new();
    object.insert("key".to_owned(), json!(row.key));
    object.insert("value".to_owned(), json!(row.value));
    object.insert("disabled".to_owned(), json!(!row.enabled));
    add_description(&mut object, &row.description);
    object
}

fn export_variables(variables: &[Variable]) -> Vec<Value> {
    variables
        .iter()
        .map(|row| {
            let mut variable = Map::new();
            variable.insert("key".to_owned(), json!(row.key));
            variable.insert("value".to_owned(), json!(row.value));
            if row.kind != VariableKind::Default {
                variable.insert("type".to_owned(), json!(row.kind.postman_type()));
            }
            if !row.enabled {
                variable.insert("disabled".to_owned(), json!(true));
            }
            add_description(&mut variable, &row.description);
            Value::Object(variable)
        })
        .collect()
}

/// One parent's children as a Postman `item` list: folders first, then
/// requests, in the order the sidebar shows them.
fn export_items(
    groups: &[ImportedGroup],
    requests: &[SavedRequest],
    passthrough: &Passthrough,
) -> Vec<Value> {
    groups
        .iter()
        .map(|group| export_group(group, passthrough))
        .chain(requests.iter().map(|req| export_request(req, passthrough)))
        .collect()
}

fn export_group(group: &ImportedGroup, passthrough: &Passthrough) -> Value {
    let mut item = Map::new();
    item.insert("name".to_owned(), json!(group.name));
    item.insert(
        "item".to_owned(),
        Value::Array(export_items(&group.groups, &group.requests, passthrough)),
    );
    if group.auth.active != AuthKind::Inherit {
        item.insert("auth".to_owned(), export_auth(&group.auth));
    }
    if let Some(kept) = passthrough.item(&group.id) {
        add_missing(&mut item, kept);
    }
    Value::Object(item)
}

fn export_request(req: &SavedRequest, passthrough: &Passthrough) -> Value {
    let kept = passthrough.item(&req.id);
    let mut item = Map::new();
    item.insert("name".to_owned(), json!(req.name));
    let mut request = match request_object(req) {
        Value::Object(request) => request,
        _ => Map::new(),
    };
    if let Some(Value::Object(kept_request)) = kept.and_then(|k| k.get("request")) {
        add_missing(&mut request, kept_request);
    }
    item.insert("request".to_owned(), Value::Object(request));
    let test_script = if req.checks.is_empty() {
        req.test_script.clone()
    } else {
        let generated = loom_core::checks::script_export(&req.checks);
        if req.test_script.trim().is_empty() {
            generated
        } else {
            format!(
                "{}
{generated}",
                req.test_script
            )
        }
    };
    let mut events = events_json(&req.pre_request_script, &test_script);
    if let Some(Value::Array(left)) = kept.and_then(|k| k.get("event")) {
        events.extend(left.iter().cloned());
    }
    if !events.is_empty() {
        item.insert("event".to_owned(), Value::Array(events));
    }
    if !req.examples.is_empty() {
        item.insert("response".to_owned(), examples_json(&req.examples));
    }
    if let Some(follow) = req.follow_redirects {
        let mut behavior = match kept.and_then(|k| k.get("protocolProfileBehavior")) {
            Some(Value::Object(kept_behavior)) => kept_behavior.clone(),
            _ => Map::new(),
        };
        behavior.insert("followRedirects".to_owned(), json!(follow));
        item.insert(
            "protocolProfileBehavior".to_owned(),
            Value::Object(behavior),
        );
    }
    if let Some(kept) = kept {
        for (key, value) in kept.iter().filter(|(key, _)| key.as_str() != "request") {
            if !item.contains_key(key) {
                item.insert(key.clone(), value.clone());
            }
        }
    }
    Value::Object(item)
}

pub(super) fn request_object(req: &SavedRequest) -> Value {
    let mut headers: Vec<Value> = req
        .headers
        .iter()
        .map(|h| Value::Object(key_value_json(h)))
        .collect();
    if req.auth_type == AuthType::Cookie && !req.cookie_string.is_empty() {
        // Postman has no cookie auth. The header is what Loom sends for
        // it, so the exported request still carries the session.
        headers.push(json!({ "key": "Cookie", "value": req.cookie_string, "disabled": false }));
    }

    let mut request = Map::new();
    if req.auth_type != AuthType::Inherit {
        request.insert("auth".to_owned(), export_auth(&req.auth_settings()));
    }
    request.insert("method".to_owned(), json!(req.method.as_str()));
    request.insert("header".to_owned(), Value::Array(headers));
    request.insert("url".to_owned(), export_url(req));
    request.insert("body".to_owned(), export_body(req));
    Value::Object(request)
}

/// `url.raw` holds only the enabled params, so the `query` list is where a
/// disabled one survives the trip.
fn export_url(req: &SavedRequest) -> Value {
    let (raw, params) = reconcile_url_params(&req.url, &req.params);
    let query: Vec<Value> = params
        .iter()
        .map(|p| Value::Object(key_value_json(p)))
        .collect();
    let mut url = Map::new();
    url.insert("raw".to_owned(), json!(raw));
    if !query.is_empty() {
        url.insert("query".to_owned(), Value::Array(query));
    }
    if !req.path_variables.is_empty() {
        let variables = req
            .path_variables
            .iter()
            .map(|v| {
                let mut row = Map::new();
                row.insert("key".to_owned(), json!(v.key));
                row.insert("value".to_owned(), json!(v.value));
                if !v.enabled {
                    row.insert("disabled".to_owned(), json!(true));
                }
                add_description(&mut row, &v.description);
                Value::Object(row)
            })
            .collect();
        url.insert("variable".to_owned(), Value::Array(variables));
    }
    Value::Object(url)
}
