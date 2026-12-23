mod export;
mod security;
mod spec;

pub use export::{OpenApiFile, Syntax, export};

use serde_json::{Map, Value};

use loom_core::domain::{
    api_spec::SpecFormat,
    collection::{Collection, SavedRequest},
    group::ImportedCollection,
    model::AuthSettings,
    request::{BodyType, FormField, HttpMethod, KeyValue},
    variable::Variable,
};
use loom_core::text::pretty_value;

use super::fields::{flag, form_field, list, row, scalar, text};
use super::notes::Notes;
use super::{ImportOutcome, yaml};
use security::Schemes;
use spec::Spec;

const METHODS: [&str; 8] = [
    "get", "post", "put", "patch", "delete", "head", "options", "trace",
];

/// An OpenAPI 3.x or Swagger 2.0 spec (JSON or YAML) as one collection with
/// a request per operation.
pub fn import(input: &str) -> Result<ImportOutcome, String> {
    let root = parse_spec(input).map_err(|e| format!("Not a valid OpenAPI/Swagger file: {e}"))?;
    let fields = root.as_object().ok_or("spec must be a JSON object")?;
    let format = if fields.contains_key("openapi") {
        SpecFormat::OpenApi3
    } else if fields.contains_key("swagger") {
        SpecFormat::Swagger2
    } else {
        return Err("not an OpenAPI or Swagger spec (missing 'openapi' or 'swagger' key)".into());
    };
    let info = root.get("info").filter(|info| info.is_object());
    let title = info
        .ok_or("missing 'info'")?
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("Imported API");
    let paths = root
        .get("paths")
        .and_then(Value::as_object)
        .ok_or("missing 'paths'")?;

    let mut collection = Collection::new(title.to_owned());
    let spec = Spec::new(&root);
    let mut reader = Reader {
        format,
        spec: &spec,
        schemes: Schemes::new(&spec),
        variables: Vec::new(),
        notes: Notes::default(),
    };
    if let Some(security) = root.get("security") {
        let shared = reader.credentials(security, title);
        collection.auth = shared.auth;
    }
    let mut requests = Vec::new();
    for (path, item) in paths {
        requests.extend(reader.path(path, spec.follow(item)));
    }
    for request in &mut requests {
        request.collection_id.clone_from(&collection.id);
    }
    let mut warnings = reader.notes.into_warnings();
    warnings.extend(to_fill_in(&reader.schemes.variables));
    collection.variables = reader.variables;
    collection.variables.extend(reader.schemes.variables);
    Ok(ImportOutcome {
        collections: vec![ImportedCollection {
            collection,
            requests,
            groups: Vec::new(),
            flows: Vec::new(),
        }],
        environments: Vec::new(),
        warnings,
        spec: None,
    })
}

fn to_fill_in(variables: &[Variable]) -> Option<String> {
    let names: Vec<&str> = variables.iter().map(|v| v.key.as_str()).collect();
    (!names.is_empty()).then(|| {
        format!(
            "To sign in, give these collection variables a value: {}",
            names.join(", ")
        )
    })
}

const MAX_SPEC_BYTES: usize = 10 * 1024 * 1024;

/// A spec document ready to check responses against.
pub fn contract(input: &str) -> Result<loom_core::contract::Contract, String> {
    let (format, value) = read_spec(input)?;
    Ok(loom_core::contract::Contract::new(format, value))
}

/// A spec document read for contract checks: its format and its content.
pub fn read_spec(input: &str) -> Result<(SpecFormat, Value), String> {
    if input.len() > MAX_SPEC_BYTES {
        return Err("the spec is larger than 10 MB".to_owned());
    }
    let value = parse_spec(input).map_err(|e| format!("Not a valid OpenAPI/Swagger file: {e}"))?;
    let format = if value.get("openapi").is_some() {
        SpecFormat::OpenApi3
    } else if value.get("swagger").is_some() {
        SpecFormat::Swagger2
    } else {
        return Err(
            "not an OpenAPI or Swagger spec (missing 'openapi' or 'swagger' key)".to_owned(),
        );
    };
    if !value.get("paths").is_some_and(Value::is_object) {
        return Err("the spec has no 'paths'".to_owned());
    }
    Ok((format, value))
}

/// JSON, or else YAML. A file that opens like JSON is held to JSON, so its
/// error says what is wrong with it as JSON.
fn parse_spec(input: &str) -> Result<Value, String> {
    match serde_json::from_str(input) {
        Ok(v) => Ok(v),
        Err(e) if input.trim_start().starts_with(['{', '[']) => Err(format!("Not valid JSON: {e}")),
        Err(_) => yaml::to_json(input).map_err(|e| format!("Not JSON or YAML: {e}")),
    }
}

struct Reader<'a> {
    format: SpecFormat,
    spec: &'a Spec<'a>,
    schemes: Schemes<'a>,
    variables: Vec<Variable>,
    notes: Notes,
}

impl<'a> Reader<'a> {
    fn credentials(&mut self, security: &Value, label: &str) -> security::Credentials {
        self.schemes.credentials(security, label, &mut self.notes)
    }

    fn path(&mut self, path: &str, item: &'a Value) -> Vec<SavedRequest> {
        METHODS
            .into_iter()
            .filter_map(|method| Some((method, item.get(method)?)))
            .map(|(method, operation)| self.request(path, item, method, operation))
            .collect()
    }

    fn request(
        &mut self,
        path: &str,
        item: &'a Value,
        method: &str,
        operation: &'a Value,
    ) -> SavedRequest {
        let label = format!("{} {path}", method.to_uppercase());
        let name = operation
            .get("summary")
            .or_else(|| operation.get("operationId"))
            .and_then(Value::as_str)
            .unwrap_or(&label);
        let mut request = SavedRequest::new_in(String::new(), name.to_owned());
        request.method = method.parse().unwrap_or_else(|_| {
            self.notes
                .add(&label, "Loom can't send this method, so it is GET now");
            HttpMethod::Get
        });
        let parameters = self.parameters(item, operation);
        for parameter in &parameters {
            let row = self.row(parameter);
            match text(parameter, "in").as_str() {
                "query" => request.params.push(row),
                "header" => request.headers.push(row),
                "cookie" => request.cookies.push(row),
                "path" => request.path_variables.push(KeyValue {
                    enabled: true,
                    ..row
                }),
                _ => {}
            }
        }
        let base = self.base_url(item, operation);
        request.url = format!("{base}{}", self.path_with_variables(path, &mut request));
        match self.format {
            SpecFormat::OpenApi3 => self.body(operation, &mut request),
            SpecFormat::Swagger2 => self.swagger_body(operation, &parameters, &mut request),
        }
        match operation.get("security") {
            None => request.apply_auth(AuthSettings::inheriting()),
            Some(security) => {
                let own = self.credentials(security, &label);
                request.apply_auth(own.auth);
                request.headers.extend(own.headers);
                request.params.extend(own.params);
            }
        }
        request
    }

    /// The operation's parameters and those of its path that it doesn't
    /// replace.
    fn parameters(&self, item: &'a Value, operation: &'a Value) -> Vec<&'a Value> {
        let follow = |parameter| self.spec.follow(parameter);
        let mut parameters: Vec<&Value> =
            list(operation, "parameters").iter().map(follow).collect();
        let key = |parameter: &Value| (text(parameter, "in"), text(parameter, "name"));
        let own: Vec<_> = parameters.iter().map(|parameter| key(parameter)).collect();
        let shared = list(item, "parameters").iter().map(follow);
        parameters.extend(shared.filter(|parameter| !own.contains(&key(parameter))));
        parameters
    }

    fn row(&self, parameter: &'a Value) -> KeyValue {
        let schema = parameter.get("schema").unwrap_or(&Value::Null);
        let schema = self.spec.follow(schema);
        let given = given(parameter)
            .or_else(|| parameter.get("default"))
            .or_else(|| schema.get("default"))
            .or_else(|| schema.get("example"));
        row(
            text(parameter, "name"),
            given.map(scalar).unwrap_or_default(),
            flag(parameter, "required").unwrap_or(false),
            text(parameter, "description"),
        )
    }

    fn base_url(&mut self, item: &Value, operation: &Value) -> String {
        if self.format == SpecFormat::Swagger2 {
            return swagger_base_url(self.spec.root);
        }
        let server = [operation, item, self.spec.root]
            .into_iter()
            .find_map(|holder| list(holder, "servers").first());
        let Some(server) = server else {
            return String::new();
        };
        let named = server.get("variables").and_then(Value::as_object);
        for (name, variable) in named.into_iter().flatten() {
            self.add_variable(name, text(variable, "default"));
        }
        braces_doubled(text(server, "url").trim_end_matches('/'))
    }

    fn add_variable(&mut self, key: &str, value: String) {
        if !self.variables.iter().any(|variable| variable.key == key) {
            self.variables.push(Variable {
                key: key.to_owned(),
                value,
                ..Variable::new_empty()
            });
        }
    }

    /// `path` with `{id}` as Loom writes it: `:id` when it is a whole
    /// segment, and the variable `{{id}}` when it is a part of one.
    fn path_with_variables(&mut self, path: &str, request: &mut SavedRequest) -> String {
        let segments: Vec<String> = path
            .split('/')
            .map(|segment| match whole_variable(segment) {
                Some(name) => format!(":{name}"),
                None => braces_doubled(segment),
            })
            .collect();
        let written = segments.join("/");
        let rows = std::mem::take(&mut request.path_variables);
        for row in rows {
            if written.contains(&format!("{{{{{}}}}}", row.key)) {
                self.add_variable(&row.key, row.value);
            } else {
                request.path_variables.push(row);
            }
        }
        written
    }

    fn body(&self, operation: &'a Value, request: &mut SavedRequest) {
        let body = operation.get("requestBody").unwrap_or(&Value::Null);
        let content = self.spec.follow(body).get("content");
        let Some(content) = content.and_then(Value::as_object) else {
            return;
        };
        let Some((media_type, media)) = preferred(content) else {
            return;
        };
        let schema = media.get("schema");
        let essence = media_type.split(';').next().unwrap_or(media_type).trim();
        request.body_type = match essence {
            "application/x-www-form-urlencoded" => {
                request.form_data_fields = self.form(media, false);
                BodyType::UrlEncoded
            }
            "multipart/form-data" => {
                request.form_data_fields = self.form(media, true);
                BodyType::Multipart
            }
            "application/xml" | "text/xml" => BodyType::Xml,
            "text/html" => BodyType::Html,
            "application/javascript" | "text/javascript" => BodyType::JavaScript,
            "application/octet-stream" => BodyType::Binary,
            other if other.starts_with("text/") => BodyType::Text,
            _ => BodyType::Json,
        };
        request.body = match (&request.body_type, given(media)) {
            (BodyType::UrlEncoded | BodyType::Multipart | BodyType::Binary, _) => String::new(),
            (BodyType::Json, Some(Value::String(text))) if text.contains("{{") => text.clone(),
            (BodyType::Json, Some(example)) => pretty_value(example, false),
            (_, Some(example)) => scalar(example),
            (BodyType::Json, None) => schema
                .map(|schema| pretty_value(&self.spec.example(schema), false))
                .unwrap_or_default(),
            (BodyType::Text, None) => schema
                .map(|schema| scalar(&self.spec.example(schema)))
                .unwrap_or_default(),
            (_, None) => String::new(),
        };
    }

    /// One row per property of the form's schema. A `format: binary` property
    /// of a multipart form is a file.
    fn form(&self, media: &'a Value, is_multipart: bool) -> Vec<FormField> {
        let examples = given(media).unwrap_or(&Value::Null);
        let schema = media.get("schema").unwrap_or(&Value::Null);
        let properties = self.spec.follow(schema).get("properties");
        let properties = properties.and_then(Value::as_object);
        properties
            .into_iter()
            .flatten()
            .map(|(name, property)| {
                let details = self.spec.follow(property);
                let is_file = is_multipart && text(details, "format") == "binary";
                let value = examples.get(name).cloned();
                let value = value.unwrap_or_else(|| self.spec.example(property));
                let mut field = form_field(
                    row(
                        name.clone(),
                        scalar(&value),
                        true,
                        text(details, "description"),
                    ),
                    is_file.then(String::new),
                );
                field.file_name = None;
                field
            })
            .collect()
    }

    fn swagger_body(
        &self,
        operation: &Value,
        parameters: &[&'a Value],
        request: &mut SavedRequest,
    ) {
        let body = parameters.iter().find(|p| text(p, "in") == "body");
        if let Some(schema) = body.and_then(|body| body.get("schema")) {
            request.body = pretty_value(&self.spec.example(schema), false);
            request.body_type = BodyType::Json;
            return;
        }
        let form = || parameters.iter().filter(|p| text(p, "in") == "formData");
        let is_file = |parameter: &Value| text(parameter, "type") == "file";
        if form().next().is_none() {
            return;
        }
        let consumes = operation
            .get("consumes")
            .or_else(|| self.spec.root.get("consumes"));
        let is_multipart = consumes.and_then(Value::as_array).is_some_and(|types| {
            types
                .iter()
                .any(|media| media.as_str() == Some("multipart/form-data"))
        });
        request.body_type = if is_multipart || form().any(|p| is_file(p)) {
            BodyType::Multipart
        } else {
            BodyType::UrlEncoded
        };
        request.form_data_fields = form()
            .map(|parameter| {
                let row = KeyValue {
                    enabled: true,
                    ..self.row(parameter)
                };
                let mut field = form_field(row, is_file(parameter).then(String::new));
                field.file_name = None;
                field
            })
            .collect();
    }
}

/// The body to send when a spec allows several.
fn preferred(content: &Map<String, Value>) -> Option<(&String, &Value)> {
    const ORDER: [&str; 6] = [
        "application/json",
        "*/*",
        "text/plain",
        "application/x-www-form-urlencoded",
        "multipart/form-data",
        "application/xml",
    ];
    ORDER
        .iter()
        .find_map(|media_type| content.get_key_value(*media_type))
        .or_else(|| content.iter().next())
}

/// The example an entry of a spec gives, on its own or in a named list.
fn given(entry: &Value) -> Option<&Value> {
    entry.get("example").or_else(|| {
        let examples = entry.get("examples")?.as_object()?;
        examples.values().next()?.get("value")
    })
}

fn swagger_base_url(root: &Value) -> String {
    let host = text(root, "host");
    if host.is_empty() {
        return String::new();
    }
    let scheme = list(root, "schemes").first().map(scalar);
    let scheme = scheme.unwrap_or_else(|| "https".to_owned());
    let base = format!("{scheme}://{host}{}", text(root, "basePath"));
    base.trim_end_matches('/').to_owned()
}

fn whole_variable(segment: &str) -> Option<&str> {
    let name = segment.strip_prefix('{')?.strip_suffix('}')?;
    let is_plain = name
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'));
    (is_plain && !name.is_empty()).then_some(name)
}

fn braces_doubled(text: &str) -> String {
    text.replace('{', "{{").replace('}', "}}")
}

#[cfg(test)]
mod tests {
    use loom_core::domain::request::FormFieldType;

    use super::*;

    fn import(input: &str) -> Result<Vec<ImportedCollection>, String> {
        super::import(input).map(|outcome| outcome.collections)
    }

    #[test]
    fn unsupported_methods_import_as_get_with_a_warning() {
        let spec = r#"{"openapi": "3.0.0", "info": {"title": "T"},
            "paths": {"/debug": {"trace": {"summary": "Trace it"}}}}"#;
        let outcome = super::import(spec).unwrap();
        assert_eq!(outcome.collections[0].requests[0].method, HttpMethod::Get);
        assert_eq!(
            outcome.warnings,
            ["\"TRACE /debug\": Loom can't send this method, so it is GET now"]
        );
    }

    #[test]
    fn real_petstore_oas3() {
        let spec = include_str!("../../../tests/fixtures/petstore-oas3.json");
        let result = import(spec);
        assert!(result.is_ok(), "OAS3 Petstore failed: {:?}", result.err());
        let data = result.unwrap();
        assert_eq!(data[0].collection.name, "Swagger Petstore");
        assert!(
            data[0].requests.len() >= 2,
            "expected >= 2 requests, got {}",
            data[0].requests.len()
        );
        let get_pets = &data[0].requests[0];
        assert_eq!(get_pets.method.as_str(), "GET");
        assert!(get_pets.url.contains("petstore.swagger.io"));
        assert!(get_pets.url.contains("/pets"));
    }

    #[test]
    fn real_openapi_generator_sample() {
        let spec = include_str!("../../../tests/fixtures/storefront-oas3.json");
        let result = import(spec);
        assert!(result.is_ok(), "Storefront OAS3 failed: {:?}", result.err());
        let data = result.unwrap();
        assert_eq!(data[0].collection.name, "E-commerce API");
        assert!(
            data[0].requests.len() >= 3,
            "expected >= 3 endpoints, got {}",
            data[0].requests.len()
        );
    }

    #[test]
    fn real_petstore_swagger2() {
        let spec = include_str!("../../../tests/fixtures/petstore-swagger2.json");
        let result = import(spec);
        assert!(
            result.is_ok(),
            "Swagger 2 Petstore failed: {:?}",
            result.err()
        );
        let data = result.unwrap();
        assert_eq!(data[0].collection.name, "Swagger Petstore");
        assert!(
            data[0].requests.len() > 10,
            "expected many endpoints, got {}",
            data[0].requests.len()
        );
        let has_full_url = data[0]
            .requests
            .iter()
            .any(|r| r.url.contains("petstore.swagger.io"));
        assert!(has_full_url, "expected full URL with host");
    }

    #[test]
    fn openapi_v3_simple() {
        let yaml = r#"
openapi: "3.0.0"
info:
  title: Pet Store
  version: "1.0"
paths:
  /pets:
    get:
      summary: List all pets
      parameters:
        - name: limit
          in: query
          schema:
            type: integer
      responses:
        "200":
          description: OK
    post:
      summary: Create a pet
      requestBody:
        content:
          application/json:
            schema:
              type: object
              properties:
                name:
                  type: string
                species:
                  type: string
      responses:
        "201":
          description: Created
  /pets/{id}:
    get:
      summary: Get pet by ID
      parameters:
        - name: id
          in: path
          required: true
          schema:
            type: string
      responses:
        "200":
          description: OK
"#;
        let result = import(yaml);
        assert!(result.is_ok(), "import failed: {:?}", result.err());
        let data = result.unwrap();
        assert_eq!(data.len(), 1);
        let ic = &data[0];
        let col = &ic.collection;
        let reqs = &ic.requests;
        assert_eq!(col.name, "Pet Store");
        assert_eq!(reqs.len(), 3);
        // GET /pets
        assert_eq!(reqs[0].method.as_str(), "GET");
        assert!(reqs[0].url.contains("/pets"));
        // POST /pets has JSON body
        assert_eq!(reqs[1].method.as_str(), "POST");
        assert_eq!(reqs[1].body_type, BodyType::Json);
        assert!(reqs[1].body.contains("name"));
        // GET /pets/{id}
        assert_eq!(reqs[2].method.as_str(), "GET");
        assert_eq!(reqs[2].url, "/pets/:id");
        assert_eq!(reqs[2].path_variables[0].key, "id");
    }

    #[test]
    fn swagger_v2_simple() {
        let json = r#"{
  "swagger": "2.0",
  "info": { "title": "User API", "version": "1.0" },
  "host": "api.example.com",
  "basePath": "/v1",
  "paths": {
    "/users": {
      "get": {
        "summary": "List users",
        "parameters": [
          { "name": "page", "in": "query", "type": "integer", "required": false }
        ],
        "responses": { "200": { "description": "OK" } }
      }
    }
  }
}"#;
        let result = import(json);
        assert!(result.is_ok(), "import failed: {:?}", result.err());
        let data = result.unwrap();
        assert_eq!(data.len(), 1);
        let ic = &data[0];
        let col = &ic.collection;
        let reqs = &ic.requests;
        assert_eq!(col.name, "User API");
        assert_eq!(reqs.len(), 1);
        assert!(reqs[0].url.starts_with("https://api.example.com/v1/users"));
    }

    #[test]
    fn form_xml_and_binary_request_bodies_keep_their_type() {
        let json = r#"{
  "openapi": "3.0.0",
  "info": { "title": "Forms", "version": "1" },
  "paths": {
    "/login": { "post": { "requestBody": { "content": { "application/x-www-form-urlencoded": {
      "schema": { "type": "object", "properties": { "user": { "type": "string" } } } } } } } },
    "/upload": { "put": { "requestBody": { "content": { "multipart/form-data": {
      "schema": { "type": "object", "properties": {
        "note": { "type": "string" }, "file": { "type": "string", "format": "binary" } } } } } } } },
    "/feed": { "patch": { "requestBody": { "content": { "application/xml": {} } } } },
    "/blob": { "delete": { "requestBody": { "content": { "application/octet-stream": {} } } } }
  }
}"#;
        let reqs = &import(json).unwrap()[0].requests;
        let by = |method: &str| reqs.iter().find(|r| r.method.as_str() == method).unwrap();
        let login = by("POST");
        assert_eq!(login.body_type, BodyType::UrlEncoded);
        assert_eq!(login.form_data_fields[0].key, "user");
        let upload = by("PUT");
        assert_eq!(upload.body_type, BodyType::Multipart);
        let file = upload
            .form_data_fields
            .iter()
            .find(|f| f.key == "file")
            .unwrap();
        assert_eq!(file.field_type, FormFieldType::File);
        assert_eq!(by("PATCH").body_type, BodyType::Xml);
        assert_eq!(by("DELETE").body_type, BodyType::Binary);
    }

    #[test]
    fn swagger_form_data_parameters_become_a_form() {
        let json = r#"{
  "swagger": "2.0",
  "info": { "title": "F", "version": "1" },
  "host": "x.io",
  "paths": { "/a": { "post": { "parameters": [
    { "name": "q", "in": "formData", "type": "string" },
    { "name": "doc", "in": "formData", "type": "file" } ] } } }
}"#;
        let req = &import(json).unwrap()[0].requests[0];
        assert_eq!(req.body_type, BodyType::Multipart);
        assert_eq!(req.form_data_fields.len(), 2);
        assert_eq!(req.form_data_fields[1].field_type, FormFieldType::File);
    }

    #[test]
    fn rejects_invalid_json() {
        let err = import("not json").unwrap_err();
        assert!(err.contains("JSON") || err.contains("YAML"));
    }

    #[test]
    fn read_spec_tells_the_format_and_rejects_the_rest() {
        let (format, value) = read_spec("openapi: 3.0.0\npaths: {}\n").unwrap();
        assert_eq!(format, SpecFormat::OpenApi3);
        assert!(value["paths"].is_object());
        assert_eq!(
            read_spec(r#"{"swagger":"2.0","paths":{}}"#).unwrap().0,
            SpecFormat::Swagger2
        );
        assert!(
            read_spec(r#"{"paths":{}}"#)
                .unwrap_err()
                .contains("missing 'openapi'")
        );
        assert!(
            read_spec("openapi: 3.0.0\n")
                .unwrap_err()
                .contains("no 'paths'")
        );
        assert!(read_spec("{").is_err());
        assert!(
            read_spec(&" ".repeat(MAX_SPEC_BYTES + 1))
                .unwrap_err()
                .contains("10 MB")
        );
    }
}
