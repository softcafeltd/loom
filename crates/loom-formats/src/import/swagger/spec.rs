use std::cell::Cell;

use serde_json::{Map, Value};

const MAX_LINKS: usize = 8;
const MAX_SCHEMA_DEPTH: usize = 64;
const MAX_REFERENCES_DEEP: usize = 6;
const VALUES_PER_EXAMPLE: usize = 2_000;
const VALUES_PER_SPEC: usize = 500_000;

/// A spec document with its `$ref` links followed. Examples made from its
/// schemas are capped, since schemas can refer to themselves.
pub(super) struct Spec<'a> {
    pub root: &'a Value,
    values_left: Cell<usize>,
}

impl<'a> Spec<'a> {
    pub(super) fn new(root: &'a Value) -> Self {
        Self {
            root,
            values_left: Cell::new(VALUES_PER_SPEC),
        }
    }

    /// `value`, or what its `$ref` points at in this document.
    pub(super) fn follow(&self, mut value: &'a Value) -> &'a Value {
        for _ in 0..MAX_LINKS {
            let target = value
                .get("$ref")
                .and_then(Value::as_str)
                .and_then(|link| link.strip_prefix('#'))
                .and_then(|pointer| self.root.pointer(pointer));
            match target {
                Some(target) => value = target,
                None => break,
            }
        }
        value
    }

    /// A value `schema` describes, preferring the examples it gives.
    pub(super) fn example(&self, schema: &'a Value) -> Value {
        let left = Cell::new(VALUES_PER_EXAMPLE.min(self.values_left.get()));
        let before = left.get();
        let example = self.build(schema, 0, 0, &left);
        let spent = before - left.get();
        self.values_left
            .set(self.values_left.get().saturating_sub(spent));
        example
    }

    fn build(
        &self,
        schema: &'a Value,
        depth: usize,
        references: usize,
        left: &Cell<usize>,
    ) -> Value {
        let references = references + usize::from(schema.get("$ref").is_some());
        let schema = self.follow(schema);
        let is_spent = left.get() == 0;
        if is_spent || depth > MAX_SCHEMA_DEPTH || references > MAX_REFERENCES_DEEP {
            return Value::Null;
        }
        left.set(left.get() - 1);
        if let Some(given) = given_example(schema) {
            return given.clone();
        }
        let inside = |schema: &'a Value| self.build(schema, depth + 1, references, left);
        if let Some(parts) = schema.get("allOf").and_then(Value::as_array) {
            return merged(parts.iter().map(inside), self.object(schema, inside));
        }
        let choices = ["oneOf", "anyOf"];
        let choice = choices.iter().find_map(|key| schema.get(key)?.get(0));
        if let Some(choice) = choice {
            return inside(choice);
        }
        match type_of(schema) {
            Some("object") => self.object(schema, inside).into(),
            Some("array") => {
                let item = schema.get("items").map(inside);
                Value::Array(item.into_iter().filter(|item| !item.is_null()).collect())
            }
            Some("string") => "string".into(),
            Some("number" | "integer") => 0.into(),
            Some("boolean") => false.into(),
            _ if schema.get("properties").is_some() => self.object(schema, inside).into(),
            _ => Value::Null,
        }
    }

    fn object(&self, schema: &'a Value, inside: impl Fn(&'a Value) -> Value) -> Map<String, Value> {
        let properties = schema.get("properties").and_then(Value::as_object);
        properties
            .into_iter()
            .flatten()
            .filter(|(_, property)| {
                self.follow(property)
                    .get("readOnly")
                    .and_then(Value::as_bool)
                    != Some(true)
            })
            .map(|(name, property)| (name.clone(), inside(property)))
            .collect()
    }
}

fn given_example(schema: &Value) -> Option<&Value> {
    schema
        .get("example")
        .or_else(|| schema.get("examples")?.get(0))
        .or_else(|| schema.get("const"))
        .or_else(|| schema.get("default"))
        .or_else(|| schema.get("enum")?.get(0))
}

fn type_of(schema: &Value) -> Option<&str> {
    match schema.get("type")? {
        Value::Array(types) => types
            .iter()
            .filter_map(Value::as_str)
            .find(|name| *name != "null"),
        name => name.as_str(),
    }
}

fn merged(parts: impl Iterator<Item = Value>, own: Map<String, Value>) -> Value {
    let mut all = Map::new();
    let mut last = Value::Null;
    for part in parts {
        match part {
            Value::Object(fields) => all.extend(fields),
            Value::Null => {}
            other => last = other,
        }
    }
    all.extend(own);
    if all.is_empty() { last } else { all.into() }
}
