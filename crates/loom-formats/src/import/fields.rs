use serde_json::Value;

use loom_core::domain::request::{FormField, FormFieldType, KeyValue};

pub(super) fn scalar(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

pub(super) fn text(object: &Value, key: &str) -> String {
    object.get(key).map(scalar).unwrap_or_default()
}

pub(super) fn list<'a>(object: &'a Value, key: &str) -> &'a [Value] {
    object
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

pub(super) fn flag(object: &Value, key: &str) -> Option<bool> {
    object.get(key).and_then(Value::as_bool)
}

pub(super) fn row(key: String, value: String, enabled: bool, description: String) -> KeyValue {
    KeyValue {
        key,
        value,
        enabled,
        description,
        ..KeyValue::new_empty()
    }
}

pub(super) fn form_field(row: KeyValue, file: Option<String>) -> FormField {
    FormField {
        id: row.id,
        key: row.key,
        value: if file.is_some() {
            String::new()
        } else {
            row.value
        },
        field_type: if file.is_some() {
            FormFieldType::File
        } else {
            FormFieldType::Text
        },
        enabled: row.enabled,
        file_name: file,
        file_data: None,
        mime_type: None,
        description: row.description,
    }
}

pub(super) fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned()
}
