use serde::Deserialize;
use serde_json::Value;

use crate::schema::{EnumValue, Field, InputValue, Schema, SchemaError, Type, TypeKind, TypeRef};

/// Asks a server to describe its schema.
pub const INTROSPECTION_QUERY: &str = "query IntrospectionQuery {
  __schema {
    queryType { name }
    mutationType { name }
    subscriptionType { name }
    types {
      kind
      name
      description
      fields(includeDeprecated: true) {
        name
        description
        args { ...InputValue }
        type { ...TypeRef }
        isDeprecated
        deprecationReason
      }
      inputFields { ...InputValue }
      interfaces { ...TypeRef }
      enumValues(includeDeprecated: true) {
        name
        description
        isDeprecated
        deprecationReason
      }
      possibleTypes { ...TypeRef }
    }
  }
}

fragment InputValue on __InputValue {
  name
  description
  type { ...TypeRef }
  defaultValue
}

fragment TypeRef on __Type {
  kind
  name
  ofType {
    kind
    name
    ofType {
      kind
      name
      ofType {
        kind
        name
        ofType {
          kind
          name
          ofType {
            kind
            name
            ofType {
              kind
              name
              ofType { kind name }
            }
          }
        }
      }
    }
  }
}
";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSchema {
    query_type: Option<RawName>,
    mutation_type: Option<RawName>,
    subscription_type: Option<RawName>,
    types: Vec<RawType>,
}

#[derive(Deserialize)]
struct RawName {
    name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawType {
    kind: String,
    name: Option<String>,
    description: Option<String>,
    fields: Option<Vec<RawField>>,
    input_fields: Option<Vec<RawInput>>,
    interfaces: Option<Vec<RawName>>,
    enum_values: Option<Vec<RawEnumValue>>,
    possible_types: Option<Vec<RawName>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawField {
    name: String,
    description: Option<String>,
    args: Option<Vec<RawInput>>,
    #[serde(rename = "type")]
    ty: RawRef,
    #[serde(default)]
    is_deprecated: bool,
    deprecation_reason: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawInput {
    name: String,
    description: Option<String>,
    #[serde(rename = "type")]
    ty: RawRef,
    default_value: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEnumValue {
    name: String,
    description: Option<String>,
    #[serde(default)]
    is_deprecated: bool,
    deprecation_reason: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRef {
    kind: String,
    name: Option<String>,
    of_type: Option<Box<Self>>,
}

pub(crate) fn read(source: &str) -> Result<Schema, SchemaError> {
    let mut document: Value =
        serde_json::from_str(source).map_err(|e| SchemaError::Json(e.to_string()))?;
    let path = ["/data/__schema", "/__schema"]
        .into_iter()
        .find(|path| document.pointer(path).is_some_and(Value::is_object));
    let schema = path
        .and_then(|path| document.pointer_mut(path))
        .map(Value::take);
    let Some(schema) = schema else {
        return Err(first_error(&document).map_or(SchemaError::NotASchema, SchemaError::Refused));
    };
    let raw: RawSchema =
        serde_json::from_value(schema).map_err(|e| SchemaError::Json(e.to_string()))?;
    let name = |raw: Option<RawName>| raw.and_then(|raw| raw.name);
    Ok(Schema {
        types: raw
            .types
            .into_iter()
            .filter_map(type_of)
            .filter(|ty| !ty.name.starts_with("__"))
            .map(|ty| (ty.name.clone(), ty))
            .collect(),
        query: name(raw.query_type),
        mutation: name(raw.mutation_type),
        subscription: name(raw.subscription_type),
    })
}

fn first_error(document: &Value) -> Option<String> {
    let message = document.pointer("/errors/0/message")?.as_str()?;
    Some(message.to_owned())
}

fn type_of(raw: RawType) -> Option<Type> {
    let kind = match raw.kind.as_str() {
        "SCALAR" => TypeKind::Scalar,
        "OBJECT" => TypeKind::Object,
        "INTERFACE" => TypeKind::Interface,
        "UNION" => TypeKind::Union,
        "ENUM" => TypeKind::Enum,
        "INPUT_OBJECT" => TypeKind::Input,
        _ => return None,
    };
    let names = |raw: Option<Vec<RawName>>| -> Vec<String> {
        raw.into_iter()
            .flatten()
            .filter_map(|raw| raw.name)
            .collect()
    };
    Some(Type {
        name: raw.name?,
        kind,
        description: raw.description.unwrap_or_default(),
        fields: raw
            .fields
            .into_iter()
            .flatten()
            .filter_map(field_of)
            .collect(),
        inputs: inputs_of(raw.input_fields),
        values: raw
            .enum_values
            .into_iter()
            .flatten()
            .map(|value| EnumValue {
                name: value.name,
                description: value.description.unwrap_or_default(),
                deprecated: reason(value.is_deprecated, value.deprecation_reason),
            })
            .collect(),
        possible: names(raw.possible_types),
        interfaces: names(raw.interfaces),
    })
}

fn field_of(raw: RawField) -> Option<Field> {
    Some(Field {
        name: raw.name,
        description: raw.description.unwrap_or_default(),
        args: inputs_of(raw.args),
        ty: ref_of(raw.ty)?,
        deprecated: reason(raw.is_deprecated, raw.deprecation_reason),
    })
}

fn inputs_of(raw: Option<Vec<RawInput>>) -> Vec<InputValue> {
    raw.into_iter()
        .flatten()
        .filter_map(|raw| {
            Some(InputValue {
                name: raw.name,
                description: raw.description.unwrap_or_default(),
                ty: ref_of(raw.ty)?,
                default: raw.default_value,
            })
        })
        .collect()
}

fn ref_of(raw: RawRef) -> Option<TypeRef> {
    let inner = |raw: Option<Box<RawRef>>| raw.and_then(|raw| ref_of(*raw)).map(Box::new);
    match raw.kind.as_str() {
        "LIST" => inner(raw.of_type).map(TypeRef::List),
        "NON_NULL" => inner(raw.of_type).map(TypeRef::NonNull),
        _ => raw.name.map(TypeRef::Named),
    }
}

fn reason(is_deprecated: bool, reason: Option<String>) -> Option<String> {
    is_deprecated.then(|| reason.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RootKind;

    #[test]
    fn a_refusal_names_the_servers_reason() {
        let refused = r#"{"errors": [{"message": "introspection is off"}], "data": null}"#;
        assert_eq!(
            Schema::parse(refused),
            Err(SchemaError::Refused("introspection is off".to_owned()))
        );
        assert_eq!(Schema::parse("{\"a\": 1}"), Err(SchemaError::NotASchema));
        assert!(matches!(Schema::parse("{"), Err(SchemaError::Json(_))));
    }

    #[test]
    fn a_result_reads_with_and_without_its_wrapper() {
        let schema = r#"{"__schema": {"queryType": {"name": "Root"}, "types": [
            {"kind": "OBJECT", "name": "Root", "fields": [
                {"name": "pets", "args": [{"name": "first", "type": {"kind": "SCALAR", "name": "Int"}, "defaultValue": "10"}],
                 "type": {"kind": "NON_NULL", "ofType": {"kind": "LIST", "ofType": {"kind": "SCALAR", "name": "ID"}}},
                 "isDeprecated": true, "deprecationReason": "Use animals"}]},
            {"kind": "OBJECT", "name": "__Type", "fields": []}]}}"#;
        let bare = Schema::parse(schema).unwrap();
        let wrapped = Schema::parse(&format!("{{\"data\": {schema}}}")).unwrap();
        assert_eq!(bare, wrapped);
        let pets = bare.root(RootKind::Query).unwrap().field("pets").unwrap();
        assert_eq!(pets.ty.to_string(), "[ID]!");
        assert_eq!(pets.deprecated.as_deref(), Some("Use animals"));
        assert_eq!(pets.args[0].default.as_deref(), Some("10"));
        assert!(bare.get("__Type").is_none());
    }

    #[test]
    fn the_query_it_sends_is_one_it_can_read() {
        let (document, problems) = crate::query::parse(INTROSPECTION_QUERY);
        assert_eq!(problems, []);
        assert_eq!(document.fragments.len(), 2);
    }
}
