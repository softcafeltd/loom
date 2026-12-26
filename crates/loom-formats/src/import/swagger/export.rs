use std::collections::HashSet;

use serde_json::{Map, Value, json};

use loom_core::domain::{
    collection::SavedRequest,
    group::{ImportedCollection, ImportedGroup},
    model::{AuthKind, AuthSettings},
    oauth2::OAuth2Grant,
    protocol::Protocol,
    request::{ApiKeyLocation, BodyType, FormField, FormFieldType, KeyValue, reconcile_url_params},
    variable::{Variable, VariableKind},
};
use loom_core::secrets::{is_credential_header, strip_collection_secrets};
use loom_core::template::resolve_url;
use loom_core::url::path_of;

use crate::import::notes::Notes;

/// Headers a spec describes in other ways, so it may not list them.
const DESCRIBED_ELSEWHERE: [&str; 3] = ["accept", "content-type", "authorization"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Syntax {
    Json,
    Yaml,
}

/// An OpenAPI document, and what of the collection it can't hold, phrased
/// for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenApiFile {
    pub text: String,
    pub lost: Vec<String>,
}

/// `collection` as an OpenAPI 3.0 document. It never holds credentials.
pub fn export(collection: &ImportedCollection, syntax: Syntax) -> Result<OpenApiFile, String> {
    let mut shared = collection.clone();
    strip_collection_secrets(&mut shared);
    let mut writer = Writer::new(&shared);
    let top = Scope {
        auth: &shared.collection.auth,
        is_collection: true,
        folders: Vec::new(),
    };
    writer.items(&shared.requests, &shared.groups, &top);
    if !shared.flows.is_empty() {
        writer.notes.add("Flows", "OpenAPI has no place for them");
    }
    let (document, lost) = writer.finish();
    let text = match syntax {
        Syntax::Json => serde_json::to_string_pretty(&document).map_err(|e| e.to_string())?,
        Syntax::Yaml => serde_yaml::to_string(&document).map_err(|e| e.to_string())?,
    };
    Ok(OpenApiFile { text, lost })
}

struct Scope<'a> {
    auth: &'a AuthSettings,
    is_collection: bool,
    folders: Vec<&'a str>,
}

struct Writer<'a> {
    collection: &'a ImportedCollection,
    server: String,
    paths: Map<String, Value>,
    schemes: Map<String, Value>,
    notes: Notes,
}

impl<'a> Writer<'a> {
    fn new(collection: &'a ImportedCollection) -> Self {
        Self {
            collection,
            server: commonest_origin(collection),
            paths: Map::new(),
            schemes: Map::new(),
            notes: Notes::default(),
        }
    }

    fn finish(mut self) -> (Value, Vec<String>) {
        let collection = &self.collection.collection;
        let mut document = Map::new();
        document.insert("openapi".to_owned(), json!("3.0.3"));
        let info = json!({ "title": collection.name, "version": "1.0.0" });
        document.insert("info".to_owned(), info);
        if !self.server.is_empty() {
            let server = self.server_entry(&self.server);
            document.insert("servers".to_owned(), json!([server]));
        }
        let security = self.security(&collection.auth, &collection.name);
        if let Some(security) = security.filter(|_| collection.auth.active != AuthKind::None) {
            document.insert("security".to_owned(), security);
        }
        document.insert("paths".to_owned(), self.paths.into());
        if !self.schemes.is_empty() {
            let components = json!({ "securitySchemes": self.schemes });
            document.insert("components".to_owned(), components);
        }
        (document.into(), self.notes.into_warnings())
    }

    fn items(&mut self, requests: &[SavedRequest], groups: &[ImportedGroup], scope: &Scope<'_>) {
        for request in requests {
            self.request(request, scope);
        }
        for group in groups {
            let mut folders = scope.folders.clone();
            folders.push(&group.name);
            let inherits = group.auth.active == AuthKind::Inherit;
            let inside = Scope {
                auth: if inherits { scope.auth } else { &group.auth },
                is_collection: inherits && scope.is_collection,
                folders,
            };
            self.items(&group.requests, &group.groups, &inside);
        }
    }

    fn request(&mut self, request: &SavedRequest, scope: &Scope<'_>) {
        if request.effective_protocol() != Protocol::Http {
            self.notes
                .add(&request.name, "left out, not being an HTTP request");
            return;
        }
        let method = request.method.as_str().to_ascii_lowercase();
        let path = templated(path_of(&request.url));
        let path = if path.is_empty() {
            "/".to_owned()
        } else {
            path
        };
        let is_taken = self
            .paths
            .get(&path)
            .is_some_and(|item| item.get(&method).is_some());
        if is_taken {
            self.notes.add(
                &request.name,
                "left out, having the method and path of another request",
            );
            return;
        }
        let operation = self.operation(request, scope, &path);
        let item = self.paths.entry(path).or_insert_with(|| json!({}));
        if let Some(item) = item.as_object_mut() {
            item.insert(method, operation);
        }
    }

    fn operation(&mut self, request: &SavedRequest, scope: &Scope<'_>, path: &str) -> Value {
        let mut operation = Map::new();
        operation.insert("summary".to_owned(), json!(request.name));
        if !scope.folders.is_empty() {
            operation.insert("tags".to_owned(), json!([scope.folders.join(" / ")]));
        }
        let origin = origin_of(&request.url);
        if origin != self.server {
            let server = self.server_entry(&origin);
            operation.insert("servers".to_owned(), json!([server]));
        }
        let parameters = self.parameters(request, path);
        if !parameters.is_empty() {
            operation.insert("parameters".to_owned(), parameters.into());
        }
        if let Some(body) = self.body(request) {
            operation.insert("requestBody".to_owned(), body);
        }
        let own = request.auth_settings();
        let security = match own.active {
            AuthKind::Inherit if scope.is_collection => None,
            AuthKind::Inherit => self.security(scope.auth, &request.name),
            _ => self.security(&own, &request.name),
        };
        if let Some(security) = security {
            operation.insert("security".to_owned(), security);
        }
        operation.insert("responses".to_owned(), responses(request));
        self.note_lost(request);
        operation.into()
    }

    fn note_lost(&mut self, request: &SavedRequest) {
        let has_scripts =
            !request.pre_request_script.trim().is_empty() || !request.test_script.trim().is_empty();
        let has_sending_options = request.timeout_ms.is_some()
            || request.follow_redirects.is_some()
            || request.retry.is_some();
        for (is_lost, what) in [
            (has_scripts, "scripts have no place in OpenAPI"),
            (
                !request.checks.is_empty(),
                "checks have no place in OpenAPI",
            ),
            (
                has_sending_options,
                "timeout, redirect and retry settings have no place in OpenAPI",
            ),
            (
                !request.examples.is_empty(),
                "only the status of saved examples is written",
            ),
            (
                request.body_type == BodyType::GraphQL,
                "the GraphQL query is written as plain JSON",
            ),
        ] {
            if is_lost {
                self.notes.add(&request.name, what);
            }
        }
    }

    fn parameters(&mut self, request: &SavedRequest, path: &str) -> Vec<Value> {
        let mut parameters: Vec<Value> = names_in(path)
            .into_iter()
            .map(|name| {
                let given = request.path_variables.iter().find(|row| row.key == name);
                let is_segment = path_of(&request.url)
                    .split('/')
                    .any(|segment| segment.strip_prefix(':') == Some(name));
                let value = match given.filter(|_| is_segment) {
                    Some(row) => row.value.clone(),
                    None if is_segment => String::new(),
                    None => format!("{{{{{name}}}}}"),
                };
                let description = given.map_or("", |row| row.description.as_str());
                parameter("path", name, &value, true, description)
            })
            .collect();
        let (_, params) = reconcile_url_params(&request.url, &request.params);
        let mut rows = |place: &str, rows: &[KeyValue]| {
            let mut seen = HashSet::new();
            for row in rows.iter().filter(|row| !row.key.is_empty()) {
                let name = row.key.to_ascii_lowercase();
                let is_header = place == "header";
                if is_header && DESCRIBED_ELSEWHERE.contains(&name.as_str()) {
                    if name != "content-type" && !row.value.is_empty() {
                        self.notes.add(
                            &request.name,
                            format!("the {} header has no place in OpenAPI", row.key),
                        );
                    }
                    continue;
                }
                if !seen.insert(if is_header { name } else { row.key.clone() }) {
                    self.notes.add(
                        &request.name,
                        format!(
                            "OpenAPI holds \"{}\" once, so only the first is written",
                            row.key
                        ),
                    );
                    continue;
                }
                parameters.push(parameter(
                    place,
                    &row.key,
                    &row.value,
                    row.enabled,
                    &row.description,
                ));
            }
        };
        rows("query", &params);
        rows("header", &request.headers);
        rows("cookie", &request.cookies);
        parameters
    }

    fn body(&mut self, request: &SavedRequest) -> Option<Value> {
        let media_type = match request
            .body_type
            .clone()
            .resolve_form(&request.form_data_fields)
        {
            BodyType::None => return None,
            BodyType::Json | BodyType::GraphQL => "application/json",
            BodyType::Text | BodyType::FormData => "text/plain",
            BodyType::Xml => "application/xml",
            BodyType::Html => "text/html",
            BodyType::JavaScript => "application/javascript",
            BodyType::UrlEncoded => "application/x-www-form-urlencoded",
            BodyType::Multipart => "multipart/form-data",
            BodyType::Binary => "application/octet-stream",
        };
        let media = match media_type {
            "application/json" => json_media(request),
            "application/octet-stream" => json!({ "schema": binary() }),
            "multipart/form-data" | "application/x-www-form-urlencoded" => {
                self.form(&request.form_data_fields, &request.name)
            }
            _ => json!({ "schema": { "type": "string" }, "example": request.body }),
        };
        let mut content = Map::new();
        content.insert(media_type.to_owned(), media);
        Some(json!({ "content": content }))
    }

    fn form(&mut self, fields: &[FormField], name: &str) -> Value {
        let mut properties = Map::new();
        let mut required = Vec::new();
        for field in fields.iter().filter(|field| !field.key.is_empty()) {
            if properties.contains_key(&field.key) {
                self.notes.add(
                    name,
                    format!(
                        "OpenAPI holds \"{}\" once, so only the first is written",
                        field.key
                    ),
                );
                continue;
            }
            let mut schema = if field.field_type == FormFieldType::File {
                binary()
            } else {
                json!({ "type": "string", "example": field.value })
            };
            if !field.description.is_empty() {
                schema["description"] = json!(field.description);
            }
            if field.enabled {
                required.push(field.key.clone());
            }
            properties.insert(field.key.clone(), schema);
        }
        let mut schema = json!({ "type": "object", "properties": properties });
        if !required.is_empty() {
            schema["required"] = json!(required);
        }
        json!({ "schema": schema })
    }

    /// The `security` entry for `auth`, with its schemes added to the
    /// document. `None` when OpenAPI can't describe it.
    fn security(&mut self, auth: &AuthSettings, name: &str) -> Option<Value> {
        let mut requirement = Map::new();
        let mut scopes = Vec::new();
        let schemes: Vec<(String, Value)> = match auth.active {
            AuthKind::None | AuthKind::Inherit => return Some(json!([])),
            AuthKind::Basic => vec![("basicAuth".to_owned(), http("basic"))],
            AuthKind::Digest => vec![("digestAuth".to_owned(), http("digest"))],
            AuthKind::Bearer => vec![("bearerAuth".to_owned(), http("bearer"))],
            AuthKind::Jwt => {
                self.notes
                    .add(name, "JWT auth is written as a bearer token");
                vec![("bearerAuth".to_owned(), http("bearer"))]
            }
            AuthKind::ApiKey => {
                let place = match auth.api_key.location {
                    ApiKeyLocation::Header => "header",
                    ApiKeyLocation::Query => "query",
                };
                vec![api_key(place, &auth.api_key.name)]
            }
            AuthKind::Cookie => {
                let cookies = auth.cookie.cookies.split(';');
                let names = cookies.filter_map(|cookie| Some(cookie.split_once('=')?.0.trim()));
                let names: Vec<_> = names.map(|cookie| api_key("cookie", cookie)).collect();
                if names.is_empty() {
                    self.notes
                        .add(name, "the names of its cookies are not known");
                    return None;
                }
                names
            }
            AuthKind::OAuth2 => {
                let flow = match auth.oauth2.grant {
                    OAuth2Grant::ClientCredentials => "clientCredentials",
                    OAuth2Grant::Password => "password",
                    OAuth2Grant::AuthorizationCode => "authorizationCode",
                    OAuth2Grant::Manual => {
                        self.notes.add(
                            name,
                            "a pasted OAuth 2.0 token is written as a bearer token",
                        );
                        self.add_scheme("bearerAuth", http("bearer"));
                        return Some(json!([{ "bearerAuth": [] }]));
                    }
                };
                scopes = auth
                    .oauth2
                    .scope
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect();
                let described: Map<String, Value> =
                    scopes.iter().map(|s| (s.clone(), json!(""))).collect();
                let mut flow_entry =
                    json!({ "tokenUrl": auth.oauth2.token_url, "scopes": described });
                if auth.oauth2.grant == OAuth2Grant::AuthorizationCode {
                    flow_entry["authorizationUrl"] = json!(auth.oauth2.auth_url);
                }
                let mut flows = Map::new();
                flows.insert(flow.to_owned(), flow_entry);
                vec![(
                    format!("oauth2_{flow}"),
                    json!({ "type": "oauth2", "flows": flows }),
                )]
            }
            AuthKind::AwsSigV4 => {
                self.notes
                    .add(name, "AWS Signature auth has no place in OpenAPI");
                return None;
            }
        };
        for (scheme, details) in schemes {
            let added = self.add_scheme(&scheme, details);
            requirement.insert(added, json!(scopes));
        }
        Some(json!([requirement]))
    }

    /// Adds a scheme under `name`, or a numbered one when that name stands
    /// for another scheme.
    fn add_scheme(&mut self, name: &str, details: Value) -> String {
        let mut wanted = name.to_owned();
        let mut number = 2;
        while let Some(known) = self.schemes.get(&wanted) {
            if *known == details {
                return wanted;
            }
            wanted = format!("{name}_{number}");
            number += 1;
        }
        self.schemes.insert(wanted.clone(), details);
        wanted
    }

    fn server_entry(&self, origin: &str) -> Value {
        let url = templated(origin);
        let variables: Map<String, Value> = names_in(&url)
            .into_iter()
            .map(|name| (name.to_owned(), json!({ "default": self.default_of(name) })))
            .collect();
        if variables.is_empty() {
            return json!({ "url": if url.is_empty() { "/" } else { &url } });
        }
        json!({ "url": url, "variables": variables })
    }

    fn default_of(&self, name: &str) -> &str {
        let is_shared = |v: &&Variable| v.key == name && v.kind != VariableKind::Secret;
        let variables = &self.collection.collection.variables;
        let found = variables.iter().find(is_shared);
        found.map_or("", |variable| variable.value.as_str())
    }
}

fn http(scheme: &str) -> Value {
    json!({ "type": "http", "scheme": scheme })
}

fn api_key(place: &str, name: &str) -> (String, Value) {
    let plain = name.replace(|c: char| !c.is_ascii_alphanumeric() && c != '-', "_");
    (
        format!("{plain}_{place}"),
        json!({ "type": "apiKey", "in": place, "name": name }),
    )
}

fn binary() -> Value {
    json!({ "type": "string", "format": "binary" })
}

fn responses(request: &SavedRequest) -> Value {
    let mut responses = Map::new();
    for example in &request.examples {
        responses
            .entry(example.status.to_string())
            .or_insert_with(|| json!({ "description": example.name }));
    }
    if responses.is_empty() {
        responses.insert(
            "default".to_owned(),
            json!({ "description": "Any response" }),
        );
    }
    responses.into()
}

fn parameter(place: &str, name: &str, value: &str, required: bool, description: &str) -> Value {
    let (kind, example) = typed(value);
    let mut parameter = json!({ "name": name, "in": place, "required": required });
    if !description.is_empty() {
        parameter["description"] = json!(description);
    }
    parameter["schema"] = json!({ "type": kind });
    let is_credential = place == "header" && is_credential_header(name);
    if !value.is_empty() && (!is_credential || value.contains("{{")) {
        parameter["example"] = example;
    }
    parameter
}

/// The JSON type a typed value has, only where it reads back as typed.
fn typed(value: &str) -> (&'static str, Value) {
    match value.parse::<i64>() {
        Ok(number) if number.to_string() == value => return ("integer", json!(number)),
        _ => {}
    }
    match value {
        "true" => ("boolean", json!(true)),
        "false" => ("boolean", json!(false)),
        _ => ("string", json!(value)),
    }
}

fn json_media(request: &SavedRequest) -> Value {
    if request.body_type == BodyType::GraphQL {
        let mut body = json!({ "query": request.body });
        if let Ok(variables) = serde_json::from_str::<Value>(&request.graphql_variables) {
            body["variables"] = variables;
        }
        return json!({ "schema": schema_of(&body), "example": body });
    }
    match serde_json::from_str::<Value>(&request.body) {
        Ok(body) => json!({ "schema": schema_of(&body), "example": body }),
        Err(_) if request.body.trim().is_empty() => json!({ "schema": {} }),
        Err(_) => json!({ "schema": {}, "example": request.body }),
    }
}

fn schema_of(value: &Value) -> Value {
    match value {
        Value::Null => json!({ "nullable": true }),
        Value::Bool(_) => json!({ "type": "boolean" }),
        Value::Number(number) if number.is_f64() => json!({ "type": "number" }),
        Value::Number(_) => json!({ "type": "integer" }),
        Value::String(_) => json!({ "type": "string" }),
        Value::Array(items) => {
            json!({ "type": "array", "items": items.first().map_or(json!({}), schema_of) })
        }
        Value::Object(fields) => {
            let properties: Map<String, Value> = fields
                .iter()
                .map(|(name, value)| (name.clone(), schema_of(value)))
                .collect();
            json!({ "type": "object", "properties": properties })
        }
    }
}

/// `text` with Loom's `:name` segments and `{{name}}` variables as OpenAPI's
/// `{name}`.
fn templated(text: &str) -> String {
    let segments: Vec<String> = text
        .split('/')
        .map(|segment| match segment.strip_prefix(':') {
            Some(name) if is_plain_name(name) => format!("{{{name}}}"),
            _ => single_braces(segment),
        })
        .collect();
    segments.join("/")
}

fn is_plain_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

fn single_braces(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (span, name) in loom_core::template::variable_spans(text) {
        out.push_str(&text[at..span.start]);
        out.push('{');
        out.push_str(&name);
        out.push('}');
        at = span.end;
    }
    out.push_str(&text[at..]);
    out
}

/// The `{name}` placeholders of a templated path or server, each once.
fn names_in(templated: &str) -> Vec<&str> {
    let mut names = Vec::new();
    let mut rest = templated;
    while let Some((_, after)) = rest.split_once('{') {
        let Some((name, after)) = after.split_once('}') else {
            break;
        };
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
        rest = after;
    }
    names
}

/// What comes before the path of `url`, as a server entry can hold it: with
/// a scheme, and without a user name and password.
fn origin_of(url: &str) -> String {
    let before = url.split(['?', '#']).next().unwrap_or(url);
    let origin = before.strip_suffix(path_of(url)).unwrap_or(before);
    if origin.is_empty() || origin.starts_with("{{") {
        return origin.to_owned();
    }
    let origin = resolve_url(origin, None);
    match origin.split_once("://") {
        Some((scheme, authority)) => {
            let host = authority
                .rsplit_once('@')
                .map_or(authority, |(_, host)| host);
            format!("{scheme}://{host}")
        }
        None => origin,
    }
}

fn commonest_origin(collection: &ImportedCollection) -> String {
    let mut counted: Vec<(String, usize)> = Vec::new();
    let requests = collection.all_requests().into_iter();
    for request in requests.filter(|r| r.effective_protocol() == Protocol::Http) {
        let origin = origin_of(&request.url);
        match counted.iter_mut().find(|(known, _)| *known == origin) {
            Some((_, count)) => *count += 1,
            None => counted.push((origin, 1)),
        }
    }
    let most = counted.iter().map(|(_, count)| *count).max();
    counted
        .into_iter()
        .find(|(_, count)| Some(*count) == most)
        .map(|(origin, _)| origin)
        .unwrap_or_default()
}
