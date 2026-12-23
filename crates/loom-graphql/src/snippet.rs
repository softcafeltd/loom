use std::fmt::Write as _;

use serde_json::{Map, Value};

use crate::query::RootKind;
use crate::schema::{Field, InputValue, Schema, TypeKind, TypeRef};

const INDENT: &str = "  ";
const MAX_LEAVES: usize = 12;

/// A ready query and values for its variables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operation {
    pub text: String,
    pub variables: Value,
}

/// `field` as it goes into a selection, with its required arguments and the
/// plain fields of what it returns.
pub fn field_text(schema: &Schema, field: &Field, indent: usize) -> String {
    let args: Vec<String> = required(field)
        .map(|input| format!("{}: {}", input.name, example(schema, &input.ty)))
        .collect();
    let mut text = with_args(&field.name, &args);
    text.push_str(&selection(schema, field, indent));
    text
}

/// A whole operation that asks for `field` of the root type `kind`.
pub fn operation(schema: &Schema, kind: RootKind, field: &Field) -> Operation {
    let inputs: Vec<&InputValue> = required(field).collect();
    let declared: Vec<String> = inputs
        .iter()
        .map(|input| format!("${}: {}", input.name, input.ty))
        .collect();
    let args: Vec<String> = inputs
        .iter()
        .map(|input| format!("{0}: ${0}", input.name))
        .collect();
    let head = with_args(
        &format!("{} {}", kind.keyword(), title(&field.name)),
        &declared,
    );
    let call = with_args(&field.name, &args);
    let variables: Map<String, Value> = inputs
        .iter()
        .map(|input| (input.name.clone(), example(schema, &input.ty)))
        .collect();
    Operation {
        text: format!(
            "{head} {{\n{INDENT}{call}{}\n}}",
            selection(schema, field, 1)
        ),
        variables: Value::Object(variables),
    }
}

fn required(field: &Field) -> impl Iterator<Item = &InputValue> {
    field.args.iter().filter(|input| input.is_required())
}

fn with_args(head: &str, args: &[String]) -> String {
    if args.is_empty() {
        head.to_owned()
    } else {
        format!("{head}({})", args.join(", "))
    }
}

fn title(name: &str) -> String {
    let mut chars = name.chars();
    chars
        .next()
        .map(|first| first.to_ascii_uppercase().to_string() + chars.as_str())
        .unwrap_or_default()
}

fn selection(schema: &Schema, field: &Field, indent: usize) -> String {
    let Some(ty) = schema
        .get(field.ty.base())
        .filter(|ty| ty.kind.has_selections())
    else {
        return String::new();
    };
    let is_leaf = |field: &&Field| {
        schema
            .get(field.ty.base())
            .is_some_and(|ty| !ty.kind.has_selections())
    };
    let mut leaves: Vec<&str> = ty
        .fields
        .iter()
        .filter(is_leaf)
        .filter(|field| field.deprecated.is_none() && required(field).next().is_none())
        .map(|field| field.name.as_str())
        .take(MAX_LEAVES)
        .collect();
    if leaves.is_empty() {
        leaves.push("__typename");
    }
    let mut text = " {\n".to_owned();
    for leaf in leaves {
        let _ = writeln!(text, "{}{leaf}", INDENT.repeat(indent + 1));
    }
    text + &INDENT.repeat(indent) + "}"
}

fn example(schema: &Schema, ty: &TypeRef) -> Value {
    if ty.item().is_some() {
        return Value::Array(Vec::new());
    }
    let Some(known) = schema.get(ty.base()) else {
        return Value::String(String::new());
    };
    match (known.kind, ty.base()) {
        (TypeKind::Input, _) => Value::Object(Map::new()),
        (TypeKind::Enum, _) => known
            .values
            .first()
            .map_or(Value::Null, |value| Value::String(value.name.clone())),
        (_, "Boolean") => Value::Bool(false),
        (_, "Int" | "Float") => Value::from(0),
        _ => Value::String(String::new()),
    }
}
