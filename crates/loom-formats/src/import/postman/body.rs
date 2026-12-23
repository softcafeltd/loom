use super::file::{PostmanBody, PostmanFormField, PostmanGraphQl};
use super::reader::description_text;
use super::writer::add_description;
use loom_core::domain::{
    collection::SavedRequest,
    request::{BinaryFile, BodyType, FormField, FormFieldType},
};
use loom_core::text::is_json_document;
use loom_core::text::pretty_value;
use serde_json::{Map, Value, json};

fn form_field(
    key: &str,
    value: Option<&str>,
    disabled: bool,
    description: Option<&Value>,
) -> FormField {
    FormField {
        id: uuid::Uuid::new_v4().to_string(),
        key: key.to_owned(),
        value: value.unwrap_or_default().to_owned(),
        field_type: FormFieldType::Text,
        enabled: !disabled,
        file_name: None,
        file_data: None,
        mime_type: None,
        description: description_text(description),
    }
}

/// A `formdata` row. A file field keeps the path it named as its file name;
/// its content isn't read, so it has to be picked again before sending.
fn formdata_field(f: &PostmanFormField) -> FormField {
    let file = f.field_type == "file";
    FormField {
        field_type: if file {
            FormFieldType::File
        } else {
            FormFieldType::Text
        },
        file_name: if file { f.file_name() } else { None },
        mime_type: f.content_type.clone(),
        ..form_field(
            &f.key,
            f.value.as_deref(),
            f.disabled,
            f.description.as_ref(),
        )
    }
}

/// The body fields of a `SavedRequest`, as one Postman body fills them.
pub(super) struct ImportedBody {
    pub(super) body_type: BodyType,
    pub(super) text: String,
    pub(super) graphql_variables: String,
    pub(super) form_fields: Vec<FormField>,
    pub(super) binary_file: BinaryFile,
}

impl ImportedBody {
    fn new(body_type: BodyType, text: String) -> Self {
        Self {
            body_type,
            text,
            graphql_variables: String::new(),
            form_fields: Vec::new(),
            binary_file: BinaryFile::default(),
        }
    }

    fn form(body_type: BodyType, form_fields: Vec<FormField>) -> Self {
        Self {
            form_fields,
            ..Self::new(body_type, String::new())
        }
    }

    pub(super) fn from_postman(body: Option<&PostmanBody>) -> Self {
        let Some(body) = body else {
            return Self::new(BodyType::None, String::new());
        };
        match body.mode.as_deref() {
            Some("raw") => {
                let text = body.raw.clone().unwrap_or_default();
                let language = body
                    .options
                    .as_ref()
                    .and_then(|o| o.raw.as_ref())
                    .and_then(|r| r.language.as_deref());
                Self::new(raw_body_type(language, &text), text)
            }
            Some("graphql") => Self::graphql(body.graphql.as_ref()),
            Some("formdata") => Self::form(
                BodyType::Multipart,
                body.formdata.iter().flatten().map(formdata_field).collect(),
            ),
            Some("file") => Self {
                binary_file: BinaryFile {
                    file_name: body
                        .file
                        .as_ref()
                        .and_then(|f| f.src.clone())
                        .filter(|src| !src.is_empty()),
                    ..BinaryFile::default()
                },
                ..Self::new(BodyType::Binary, String::new())
            },
            Some("urlencoded") => Self::form(
                BodyType::UrlEncoded,
                body.urlencoded
                    .iter()
                    .flatten()
                    .map(|p| {
                        form_field(
                            &p.key,
                            p.value.as_deref(),
                            p.disabled,
                            p.description.as_ref(),
                        )
                    })
                    .collect(),
            ),
            _ => Self::new(BodyType::None, String::new()),
        }
    }

    fn graphql(graphql: Option<&PostmanGraphQl>) -> Self {
        let query = graphql.and_then(|g| g.query.clone()).unwrap_or_default();
        let graphql_variables = match graphql.and_then(|g| g.variables.as_ref()) {
            // Postman stores variables as a string in its own exports
            // and as an object in newer ones; both become editor text.
            Some(Value::String(text)) => text.clone(),
            Some(object @ Value::Object(_)) => pretty_value(object, false),
            _ => String::new(),
        };
        Self {
            graphql_variables,
            ..Self::new(BodyType::GraphQL, query)
        }
    }

    pub(super) fn apply_to(self, req: &mut SavedRequest) {
        req.body_type = self.body_type;
        req.body = self.text;
        req.graphql_variables = self.graphql_variables;
        req.form_data_fields = self.form_fields;
        req.binary_file = self.binary_file;
    }
}

/// A raw body's type from Postman's `language`. Older exports have no
/// language, so then the text itself decides between JSON and text.
pub(super) fn raw_body_type(language: Option<&str>, text: &str) -> BodyType {
    match language {
        Some("json") => BodyType::Json,
        Some("xml") => BodyType::Xml,
        Some("html") => BodyType::Html,
        Some("javascript") => BodyType::JavaScript,
        Some(_) => BodyType::Text,
        None if is_json_document(text) => BodyType::Json,
        None => BodyType::Text,
    }
}

fn form_field_json(field: &FormField) -> Map<String, Value> {
    let mut object = Map::new();
    object.insert("key".to_owned(), json!(field.key));
    object.insert("value".to_owned(), json!(field.value));
    object.insert("disabled".to_owned(), json!(!field.enabled));
    add_description(&mut object, &field.description);
    object
}

pub(super) fn export_body(req: &SavedRequest) -> Value {
    match req.body_type {
        BodyType::Json => raw_body(&req.body, "json"),
        BodyType::Text => raw_body(&req.body, "text"),
        BodyType::Xml => raw_body(&req.body, "xml"),
        BodyType::Html => raw_body(&req.body, "html"),
        BodyType::JavaScript => raw_body(&req.body, "javascript"),
        BodyType::UrlEncoded => export_urlencoded(&req.form_data_fields),
        BodyType::Multipart => export_form(&req.form_data_fields),
        BodyType::FormData => match req.body_type.clone().resolve_form(&req.form_data_fields) {
            BodyType::UrlEncoded => export_urlencoded(&req.form_data_fields),
            _ => export_form(&req.form_data_fields),
        },
        BodyType::Binary => {
            let mut file = Map::new();
            if let Some(name) = &req.binary_file.file_name {
                file.insert("src".to_owned(), json!(name));
            }
            json!({ "mode": "file", "file": file })
        }
        BodyType::GraphQL => json!({
            "mode": "graphql",
            "graphql": {
                "query": req.body,
                "variables": req.graphql_variables,
            },
        }),
        BodyType::None => json!({ "mode": "none" }),
    }
}

fn raw_body(text: &str, language: &str) -> Value {
    json!({
        "mode": "raw",
        "raw": text,
        "options": { "raw": { "language": language } },
    })
}

/// URL-encoded rows. File fields have no place in `urlencoded` and are
/// never sent with it, so they are left out.
fn export_urlencoded(fields: &[FormField]) -> Value {
    let rows: Vec<Value> = fields
        .iter()
        .filter(|f| f.field_type == FormFieldType::Text)
        .map(|f| Value::Object(form_field_json(f)))
        .collect();
    json!({ "mode": "urlencoded", "urlencoded": rows })
}

fn export_form(fields: &[FormField]) -> Value {
    let rows: Vec<Value> = fields
        .iter()
        .map(|f| {
            let field_type = match f.field_type {
                FormFieldType::File => "file",
                FormFieldType::Text => "text",
            };
            let mut row = form_field_json(f);
            row.insert("type".to_owned(), json!(field_type));
            if f.field_type == FormFieldType::File
                && let Some(name) = &f.file_name
            {
                row.insert("src".to_owned(), json!(name));
            }
            if let Some(mime) = &f.mime_type {
                row.insert("contentType".to_owned(), json!(mime));
            }
            Value::Object(row)
        })
        .collect();
    json!({ "mode": "formdata", "formdata": rows })
}
