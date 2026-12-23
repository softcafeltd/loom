//! Bruno collections: the JSON export, and the folder of `.bru` files a
//! collection is kept in.

mod auth;
mod checks;
mod folder;
mod lang;

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use loom_core::domain::{
    collection::{Collection, SavedRequest},
    model::{AuthKind, AuthSettings},
    protocol::Protocol,
    request::{BinaryFile, BodyType, HttpMethod, KeyValue},
};

use super::ImportOutcome;
use super::fields::{file_name, flag, form_field, list, row, scalar, text};
use super::notes::Notes;
use super::scopes::{Scope, split};
use super::tree::{Folder, MAX_DEPTH, Node, assemble};

const OWN_VARIABLES: &str = "variables of a folder or request can't be imported";
const PROCESS_VARIABLE: &str = "{{process.env.";

/// The collection of a file made with Bruno's JSON export.
pub fn import(json: &str) -> Result<ImportOutcome, String> {
    let file: Value =
        serde_json::from_str(json).map_err(|e| format!("it isn't valid JSON: {e}"))?;
    if !file.get("items").is_some_and(Value::is_array) {
        return Err("it has no list of items".to_owned());
    }
    let mut outcome = convert(&file, Notes::default());
    if json.contains(PROCESS_VARIABLE) {
        outcome.warnings.push(process_variables());
    }
    Ok(outcome)
}

/// The collection kept in `folder`, which holds its `bruno.json`.
pub fn import_folder(folder: &Path) -> Result<ImportOutcome, String> {
    folder::read(folder)
        .and_then(|files| import_files(&files))
        .map_err(|e| format!("{} isn't a Bruno collection: {e}", folder.display()))
}

/// The collection whose folder holds `files`, by their path in it with `/`
/// between its parts.
pub fn import_files(files: &BTreeMap<String, String>) -> Result<ImportOutcome, String> {
    let mut notes = Notes::default();
    let file = folder::exported(files, &mut notes)?;
    let mut outcome = convert(&file, notes);
    if files
        .values()
        .any(|source| source.contains(PROCESS_VARIABLE))
    {
        outcome.warnings.push(process_variables());
    }
    Ok(outcome)
}

fn process_variables() -> String {
    "It reads variables of the system ({{process.env.…}}), which Loom doesn't: \
     add them to an environment"
        .to_owned()
}

fn convert(file: &Value, notes: Notes) -> ImportOutcome {
    let mut reader = Reader { notes };
    let name = match text(file, "name") {
        name if name.is_empty() => "Imported from Bruno".to_owned(),
        name => name,
    };
    let root = file.get("root").unwrap_or(&Value::Null);
    let shared = root.get("request").unwrap_or(&Value::Null);
    let mut collection = Collection::new(name);
    collection.auth = reader.auth(shared, &collection.name, AuthKind::None);
    let base = scope(String::new(), variables(root));
    let environments = list(file, "environments")
        .iter()
        .map(|item| scope(text(item, "name"), list(item, "variables")))
        .collect();
    let (variables, environments) = split(&base, environments);
    collection.variables = variables;
    reader.note_scripts(shared, &collection.name);
    let nodes = reader.nodes(list(file, "items"), 0);
    ImportOutcome {
        collections: vec![assemble(collection, &rows(list(shared, "headers")), nodes)],
        environments,
        warnings: reader.notes.into_warnings(),
        spec: None,
    }
}

struct Reader {
    notes: Notes,
}

impl Reader {
    fn nodes(&mut self, items: &[Value], depth: usize) -> Vec<Node> {
        let mut items: Vec<&Value> = items.iter().collect();
        items.sort_by(|a, b| {
            let place = |item: &Value| (text(item, "type") != "folder", sequence(item));
            let ((a_kind, a_order), (b_kind, b_order)) = (place(a), place(b));
            a_kind.cmp(&b_kind).then(a_order.total_cmp(&b_order))
        });
        let mut nodes = Vec::new();
        for item in items {
            let name = text(item, "name");
            match text(item, "type").trim_end_matches("-request") {
                "folder" if depth == MAX_DEPTH => self.notes.add(
                    &name,
                    format!("left out, being more than {MAX_DEPTH} folders deep"),
                ),
                "folder" => nodes.push(self.folder(item, name, depth)),
                "" | "http" | "graphql" => nodes.push(self.request(item, &name, Protocol::Http)),
                "ws" => nodes.push(self.request(item, &name, Protocol::WebSocket)),
                "js" => {}
                other => self
                    .notes
                    .add(&name, format!("{other} items can't be imported")),
            }
        }
        nodes
    }

    fn folder(&mut self, item: &Value, name: String, depth: usize) -> Node {
        let root = item.get("root").unwrap_or(&Value::Null);
        let shared = root.get("request").unwrap_or(&Value::Null);
        if !variables(root).is_empty() {
            self.notes.add(&name, OWN_VARIABLES);
        }
        self.note_scripts(shared, &name);
        Node::Folder(Box::new(Folder {
            auth: self.auth(shared, &name, AuthKind::Inherit),
            headers: rows(list(shared, "headers")),
            nodes: self.nodes(list(item, "items"), depth + 1),
            name,
        }))
    }

    fn note_scripts(&mut self, request: &Value, name: &str) {
        let script = request.get("script").unwrap_or(&Value::Null);
        let has_script = [
            text(script, "req"),
            text(script, "res"),
            text(request, "tests"),
        ]
        .iter()
        .any(|source| !source.trim().is_empty());
        if has_script {
            self.notes
                .add(name, "scripts written for Bruno can't be imported");
        }
    }

    fn auth(&mut self, request: &Value, name: &str, missing: AuthKind) -> AuthSettings {
        let auth = request.get("auth").unwrap_or(&Value::Null);
        let (settings, note) = auth::convert(auth, missing);
        if let Some(note) = note {
            self.notes.add(name, note);
        }
        settings
    }

    fn request(&mut self, item: &Value, name: &str, protocol: Protocol) -> Node {
        let source = item.get("request").unwrap_or(&Value::Null);
        let mut request = SavedRequest::new_in(String::new(), name.to_owned());
        request.set_protocol(protocol);
        let method = text(source, "method");
        request.method = method.parse().unwrap_or_else(|_| {
            if !method.is_empty() {
                self.notes
                    .add(name, format!("Loom can't send {method}, so it is GET now"));
            }
            HttpMethod::Get
        });
        let (paths, queries): (Vec<&Value>, Vec<&Value>) = list(source, "params")
            .iter()
            .partition(|param| text(param, "type") == "path");
        request.params = queries.into_iter().map(entry).collect();
        request.path_variables = paths.into_iter().map(entry).collect();
        let url = text(source, "url");
        request.url = match url.split_once('?') {
            Some((before, _)) if !request.params.is_empty() => before.to_owned(),
            _ => url,
        };
        request.headers = rows(list(source, "headers"));
        self.body(source.get("body").unwrap_or(&Value::Null), &mut request);
        request.apply_auth(self.auth(source, name, AuthKind::None));
        settings(item.get("settings").unwrap_or(&Value::Null), &mut request);
        self.note_scripts(source, name);
        self.checks(item, source, &mut request);
        if !variables(item).is_empty() {
            self.notes.add(name, OWN_VARIABLES);
        }
        if !list(item, "examples").is_empty() {
            self.notes.add(name, "saved examples can't be imported");
        }
        Node::Request(Box::new(request))
    }

    fn checks(&mut self, item: &Value, source: &Value, request: &mut SavedRequest) {
        let mut is_lost = false;
        for line in list(source, "assertions") {
            let is_on = flag(line, "enabled") != Some(false);
            match checks::check(&text(line, "name"), &text(line, "value"), is_on) {
                Some(check) => request.checks.rules.push(check),
                None => is_lost = true,
            }
        }
        let exported = source.get("vars").map_or(&[][..], |vars| list(vars, "res"));
        for line in list(item, "extracted").iter().chain(exported) {
            let is_on = flag(line, "enabled") != Some(false);
            match checks::extractor(&text(line, "name"), &text(line, "value"), is_on) {
                Some(extractor) => request.checks.extractors.push(extractor),
                None => is_lost = true,
            }
        }
        if is_lost {
            self.notes.add(
                &request.name,
                "some assertions or response variables have no match in Loom",
            );
        }
    }

    fn body(&mut self, body: &Value, request: &mut SavedRequest) {
        let mode = text(body, "mode");
        request.body_type = match mode.as_str() {
            "" | "none" => BodyType::None,
            "json" => BodyType::Json,
            "xml" => BodyType::Xml,
            "graphql" => {
                let graphql = body.get("graphql").unwrap_or(&Value::Null);
                request.body = text(graphql, "query");
                request.graphql_variables = text(graphql, "variables");
                request.body_type = BodyType::GraphQL;
                return;
            }
            "formUrlEncoded" => {
                request.form_data_fields = list(body, "formUrlEncoded")
                    .iter()
                    .map(|field| form_field(entry(field), None))
                    .collect();
                BodyType::UrlEncoded
            }
            "multipartForm" => {
                request.form_data_fields = list(body, "multipartForm")
                    .iter()
                    .map(|field| form_field(entry(field), attached(field)))
                    .collect();
                request
                    .headers
                    .retain(|header| !header.key.eq_ignore_ascii_case("content-type"));
                BodyType::Multipart
            }
            "file" => {
                let files = list(body, "file");
                let is_chosen =
                    |file: &&Value| flag(file, "selected").or(flag(file, "enabled")) == Some(true);
                let chosen = files.iter().find(is_chosen).or(files.first());
                request.binary_file = BinaryFile {
                    file_name: chosen.and_then(attached),
                    ..BinaryFile::default()
                };
                BodyType::Binary
            }
            _ => BodyType::Text,
        };
        request.body = text(body, &mode);
        let needs_a_file = request.body_type == BodyType::Binary
            || request
                .form_data_fields
                .iter()
                .any(|field| field.file_name.is_some());
        if needs_a_file {
            self.notes.add(
                &request.name,
                "sends a file, so pick it again before sending",
            );
        }
        if matches!(
            request.body_type,
            BodyType::Binary | BodyType::Multipart | BodyType::UrlEncoded
        ) {
            request.body.clear();
        }
    }
}

/// The name of the file a form or body row sends: `@file(a/b.png)` in a
/// `.bru` file, a list of paths or a `filePath` in an export.
fn attached(field: &Value) -> Option<String> {
    let value = field.get("value").unwrap_or(&Value::Null);
    let written = value
        .as_str()
        .and_then(|value| value.strip_prefix("@file("))
        .and_then(|rest| rest.split_once(')'))
        .map(|(paths, _)| paths.split('|').next().unwrap_or(paths).to_owned());
    let exported = || {
        let is_file = text(field, "type") == "file";
        let first = value.as_array().and_then(|paths| paths.first()).map(scalar);
        is_file.then(|| first.unwrap_or_else(|| scalar(value)))
    };
    let path = field
        .get("filePath")
        .map(scalar)
        .or(written)
        .or_else(exported);
    path.map(|path| file_name(&path))
}

fn settings(settings: &Value, request: &mut SavedRequest) {
    request.follow_redirects = match text(settings, "followRedirects").as_str() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    };
    request.timeout_ms = text(settings, "timeout")
        .parse()
        .ok()
        .filter(|&timeout| timeout > 0);
}

fn variables(root: &Value) -> &[Value] {
    let written = list(root, "variables");
    if !written.is_empty() {
        return written;
    }
    let request = root.get("request").unwrap_or(&Value::Null);
    request.get("vars").map_or(&[], |vars| list(vars, "req"))
}

fn scope(name: String, variables: &[Value]) -> Scope {
    let mut scope = Scope {
        name,
        ..Scope::default()
    };
    for variable in variables {
        let (key, value) = (text(variable, "name"), text(variable, "value"));
        if key.is_empty() {
            continue;
        }
        if flag(variable, "secret") == Some(true) {
            scope.secret.insert(key.clone());
        }
        if flag(variable, "enabled") == Some(false) {
            scope.disabled.push((key, value));
        } else {
            scope.values.push((key, value));
        }
    }
    scope
}

fn sequence(item: &Value) -> f64 {
    text(item, "seq").parse().unwrap_or(f64::MAX)
}

fn entry(item: &Value) -> KeyValue {
    row(
        text(item, "name"),
        text(item, "value"),
        flag(item, "enabled") != Some(false),
        text(item, "description"),
    )
}

fn rows(items: &[Value]) -> Vec<KeyValue> {
    items.iter().map(entry).collect()
}
