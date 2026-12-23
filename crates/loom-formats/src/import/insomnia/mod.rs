//! Insomnia exports: version 4 (JSON or YAML) and version 5 (YAML).

mod auth;
mod template;

use std::collections::HashMap;

use serde_json::Value;

use loom_core::domain::{
    collection::{Collection, SavedRequest},
    protocol::Protocol,
    request::{BinaryFile, BodyType, HttpMethod, KeyValue},
};

use super::fields::{file_name, flag, form_field, list, row, scalar, text};
use super::notes::Notes;
use super::scopes::{Scope, split};
use super::tree::{Folder, MAX_DEPTH, Node, assemble};
use super::{ImportOutcome, yaml};

const COLLECTION: &str = "collection.insomnia.rest/5";
const DESIGN: &str = "spec.insomnia.rest/5";
const TAGS: &str = "an Insomnia template tag or filter that Loom can't work out";
const FILES: &str = "sends a file, so pick it again before sending";
const SCRIPT_KEYS: [&str; 3] = ["scripts", "preRequestScript", "afterResponseScript"];

/// The collections of an export, with its environments. An export of version
/// 4 may hold several workspaces, and each becomes a collection.
pub fn import(input: &str) -> Result<ImportOutcome, String> {
    let file = read(input)?;
    let kind = text(&file, "type");
    if kind.starts_with(COLLECTION) || kind.starts_with(DESIGN) {
        return Ok(fifth(&file));
    }
    if kind.contains("insomnia.rest/") {
        return Err(format!("\"{kind}\" isn't a collection of requests"));
    }
    if text(&file, "_type") != "export" {
        return Err("it has no Insomnia export header".to_owned());
    }
    match file.get("__export_format").and_then(Value::as_i64) {
        Some(4) => fourth(&file),
        Some(other) => Err(format!(
            "it uses export format {other}. Open it in a current Insomnia and export it again"
        )),
        None => Err("it doesn't say which export format it uses".to_owned()),
    }
}

fn read(input: &str) -> Result<Value, String> {
    serde_json::from_str(input).or_else(|json| {
        yaml::to_json(input).map_err(|yaml| {
            if input.trim_start().starts_with("{\"") {
                format!("it isn't valid JSON: {json}")
            } else {
                format!("it isn't valid YAML: {yaml}")
            }
        })
    })
}

fn fifth(file: &Value) -> ImportOutcome {
    let items = file.get("collection").and_then(Value::as_array);
    let items = items.into_iter().flatten().collect();
    let mut reader = Reader::default();
    let nodes = reader.nodes(
        items,
        &mut |item| list(item, "children").iter().collect(),
        0,
    );
    let environments = file.get("environments").unwrap_or(&Value::Null);
    let subs = list(environments, "subEnvironments");
    reader.finish(&text(file, "name"), nodes, environments, subs.iter())
}

fn fourth(file: &Value) -> Result<ImportOutcome, String> {
    let mut by_parent: HashMap<String, Vec<&Value>> = HashMap::new();
    let mut workspaces = Vec::new();
    for resource in list(file, "resources") {
        if text(resource, "_type") == "workspace" {
            workspaces.push(resource);
        } else {
            by_parent
                .entry(text(resource, "parentId"))
                .or_default()
                .push(resource);
        }
    }
    if workspaces.is_empty() {
        return Err("it holds no workspace".to_owned());
    }
    let mut outcome = ImportOutcome::default();
    for workspace in workspaces {
        let resources = by_parent
            .remove(&text(workspace, "_id"))
            .unwrap_or_default();
        let (environments, items): (Vec<&Value>, Vec<&Value>) = resources
            .into_iter()
            .partition(|resource| text(resource, "_type") == "environment");
        let mut reader = Reader::default();
        let nodes = reader.nodes(
            items,
            &mut |item| by_parent.remove(&text(item, "_id")).unwrap_or_default(),
            0,
        );
        let base = environments.first().copied().unwrap_or(&Value::Null);
        let subs = by_parent.remove(&text(base, "_id")).unwrap_or_default();
        let one = reader.finish(&text(workspace, "name"), nodes, base, subs.into_iter());
        outcome.collections.extend(one.collections);
        outcome.environments.extend(one.environments);
        outcome.warnings.extend(one.warnings);
    }
    Ok(outcome)
}

enum Kind {
    Folder,
    Http,
    WebSocket,
    Other(&'static str),
    NotARequest,
}

impl Kind {
    fn of(item: &Value) -> Self {
        let id = item.get("meta").map(|meta| text(meta, "id"));
        let id = id.unwrap_or_default();
        match text(item, "_type").as_str() {
            "request_group" => Self::Folder,
            "request" => Self::Http,
            "websocket_request" => Self::WebSocket,
            "grpc_request" => Self::Other("gRPC"),
            "socketio_request" => Self::Other("Socket.IO"),
            "mcp_request" => Self::Other("MCP"),
            "" if item.get("children").is_some() => Self::Folder,
            "" if id.starts_with("ws-req") => Self::WebSocket,
            "" if id.starts_with("greq") => Self::Other("gRPC"),
            "" if id.starts_with("socketio-req") => Self::Other("Socket.IO"),
            "" if id.starts_with("mcp") => Self::Other("MCP"),
            "" if item.get("url").is_some() => Self::Http,
            _ => Self::NotARequest,
        }
    }
}

#[derive(Default)]
struct Reader {
    notes: Notes,
}

impl Reader {
    fn nodes<'a>(
        &mut self,
        mut items: Vec<&'a Value>,
        inside: &mut impl FnMut(&'a Value) -> Vec<&'a Value>,
        depth: usize,
    ) -> Vec<Node> {
        items.sort_by(|a, b| sort_key(a).total_cmp(&sort_key(b)));
        let mut nodes = Vec::new();
        for item in items {
            let name = text(item, "name");
            match Kind::of(item) {
                Kind::Folder if depth == MAX_DEPTH => self.notes.add(
                    &name,
                    format!("left out, being more than {MAX_DEPTH} folders deep"),
                ),
                Kind::Folder => {
                    self.note_folder(item, &name);
                    let folder = without_templates(item, &mut false);
                    let auth = self.auth(&folder, &name);
                    let children = inside(item);
                    nodes.push(Node::Folder(Box::new(Folder {
                        name,
                        auth,
                        headers: rows(list(&folder, "headers")),
                        nodes: self.nodes(children, inside, depth + 1),
                    })));
                }
                Kind::Http => nodes.push(self.request(item, &name, Protocol::Http)),
                Kind::WebSocket => nodes.push(self.request(item, &name, Protocol::WebSocket)),
                Kind::Other(protocol) => self
                    .notes
                    .add(&name, format!("{protocol} requests can't be imported")),
                Kind::NotARequest => {}
            }
        }
        nodes
    }

    fn note_folder(&mut self, folder: &Value, name: &str) {
        let has = |key: &str| match folder.get(key) {
            Some(Value::Object(fields)) => !fields.is_empty(),
            Some(Value::Array(items)) => !items.is_empty(),
            Some(Value::String(text)) => !text.trim().is_empty(),
            _ => false,
        };
        let lost: Vec<&str> = [
            ("variables", has("environment")),
            ("scripts", SCRIPT_KEYS.iter().any(|key| has(key))),
        ]
        .into_iter()
        .filter_map(|(what, is_there)| is_there.then_some(what))
        .collect();
        if !lost.is_empty() {
            let lost = lost.join(" and ");
            self.notes
                .add(name, format!("{lost} of a folder can't be imported"));
        }
    }

    fn request(&mut self, item: &Value, name: &str, protocol: Protocol) -> Node {
        let mut has_tags = false;
        let item = &without_templates(item, &mut has_tags);
        if has_tags {
            self.notes.add(name, TAGS);
        }
        let mut request = SavedRequest::new_in(String::new(), name.to_owned());
        if protocol == Protocol::WebSocket {
            request.set_protocol(protocol);
        }
        let method = text(item, "method");
        request.method = method.parse().unwrap_or_else(|_| {
            if !method.is_empty() {
                self.notes
                    .add(name, format!("Loom can't send {method}, so it is GET now"));
            }
            HttpMethod::Get
        });
        request.url = text(item, "url");
        request.params = rows(list(item, "parameters"));
        request.path_variables = rows(list(item, "pathParameters"));
        request.headers = rows(list(item, "headers"));
        self.body(item.get("body").unwrap_or(&Value::Null), &mut request);
        request.apply_auth(self.auth(item, name));
        request.pre_request_script = script(item, "preRequest", "preRequestScript");
        request.test_script = script(item, "afterResponse", "afterResponseScript");
        let redirects = item.get("settings").map_or_else(
            || text(item, "settingFollowRedirects"),
            |settings| text(settings, "followRedirects"),
        );
        request.follow_redirects = match redirects.as_str() {
            "on" | "true" => Some(true),
            "off" | "false" => Some(false),
            _ => None,
        };
        Node::Request(Box::new(request))
    }

    fn auth(&mut self, item: &Value, name: &str) -> loom_core::domain::model::AuthSettings {
        let (settings, note) = auth::convert(item.get("authentication").unwrap_or(&Value::Null));
        if let Some(note) = note {
            self.notes.add(name, note);
        }
        settings
    }

    fn body(&mut self, body: &Value, request: &mut SavedRequest) {
        let content = text(body, "text");
        let mime = text(body, "mimeType");
        let mime = mime.split(';').next().unwrap_or_default().trim();
        let fields = || {
            list(body, "params")
                .iter()
                .map(|param| {
                    let is_file = text(param, "type") == "file";
                    let file = is_file.then(|| file_name(&text(param, "fileName")));
                    form_field(entry(param), file)
                })
                .collect::<Vec<_>>()
        };
        request.body_type = match mime {
            "application/graphql" => return graphql(&content, request),
            "application/x-www-form-urlencoded" => {
                request.form_data_fields = fields();
                BodyType::UrlEncoded
            }
            "multipart/form-data" => {
                request.form_data_fields = fields();
                request
                    .headers
                    .retain(|header| !header.key.eq_ignore_ascii_case("content-type"));
                BodyType::Multipart
            }
            "application/octet-stream" => {
                request.binary_file = BinaryFile {
                    file_name: Some(file_name(&text(body, "fileName"))),
                    ..BinaryFile::default()
                };
                BodyType::Binary
            }
            "application/xml" | "text/xml" => BodyType::Xml,
            "text/html" => BodyType::Html,
            mime if mime == "application/json" || mime.ends_with("+json") => BodyType::Json,
            _ if content.is_empty() => BodyType::None,
            _ => BodyType::Text,
        };
        request.body = content;
        let needs_a_file = request.body_type == BodyType::Binary
            || request
                .form_data_fields
                .iter()
                .any(|field| field.file_name.is_some());
        if needs_a_file {
            self.notes.add(&request.name, FILES);
        }
    }

    fn finish<'a>(
        mut self,
        name: &str,
        nodes: Vec<Node>,
        base: &Value,
        subs: impl Iterator<Item = &'a Value>,
    ) -> ImportOutcome {
        let mut has_tags = false;
        let scopes = subs
            .map(|sub| scope(sub, &mut has_tags))
            .filter(|scope| !scope.values.is_empty())
            .collect();
        let (variables, environments) = split(&scope(base, &mut has_tags), scopes);
        if has_tags {
            self.notes.add("Variables", TAGS);
        }
        let name = if name.is_empty() {
            "Imported from Insomnia"
        } else {
            name
        };
        let mut collection = Collection::new(name.to_owned());
        collection.variables = variables;
        ImportOutcome {
            collections: vec![assemble(collection, &[], nodes)],
            environments,
            warnings: self.notes.into_warnings(),
            spec: None,
        }
    }
}

fn sort_key(item: &Value) -> f64 {
    let key = item
        .get("metaSortKey")
        .or_else(|| item.get("meta").and_then(|meta| meta.get("sortKey")));
    key.and_then(Value::as_f64).unwrap_or(0.0)
}

fn entry(item: &Value) -> KeyValue {
    row(
        text(item, "name"),
        text(item, "value"),
        flag(item, "disabled") != Some(true),
        text(item, "description"),
    )
}

fn rows(items: &[Value]) -> Vec<KeyValue> {
    items
        .iter()
        .map(entry)
        .filter(|row| !row.key.is_empty() || !row.value.is_empty())
        .collect()
}

fn script(item: &Value, fifth: &str, fourth: &str) -> String {
    let source = match item.get("scripts") {
        Some(scripts) => text(scripts, fifth),
        None => text(item, fourth),
    };
    source.replace("insomnia.", "pm.")
}

fn graphql(content: &str, request: &mut SavedRequest) {
    let Ok(body) = serde_json::from_str::<Value>(content) else {
        request.body_type = BodyType::Json;
        content.clone_into(&mut request.body);
        return;
    };
    request.body_type = BodyType::GraphQL;
    request.body = text(&body, "query");
    request.graphql_variables = match body.get("variables") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(variables)) => variables.clone(),
        Some(variables) => loom_core::text::pretty_value(variables, false),
    };
}

fn scope(environment: &Value, has_tags: &mut bool) -> Scope {
    let mut values = Vec::new();
    if let Some(data) = environment.get("data") {
        flatten(&without_templates(data, has_tags), "", &mut values);
    }
    Scope {
        name: text(environment, "name"),
        values,
        ..Scope::default()
    }
}

fn flatten(data: &Value, prefix: &str, out: &mut Vec<(String, String)>) {
    for (key, value) in data.as_object().into_iter().flatten() {
        let name = format!("{prefix}{key}");
        if value.is_object() {
            flatten(value, &format!("{name}."), out);
        } else {
            out.push((name, scalar(value)));
        }
    }
}

fn without_templates(value: &Value, has_tags: &mut bool) -> Value {
    match value {
        Value::String(text) => {
            let (converted, is_unsupported) = template::convert(text);
            *has_tags |= is_unsupported;
            Value::String(converted)
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| without_templates(item, has_tags))
                .collect(),
        ),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| {
                    let kept = match key.as_str() {
                        "children" => Value::Null,
                        key if SCRIPT_KEYS.contains(&key) => value.clone(),
                        _ => without_templates(value, has_tags),
                    };
                    (key.clone(), kept)
                })
                .collect(),
        ),
        other => other.clone(),
    }
}
