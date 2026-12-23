use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ops::Range;

use crate::Problem;
use crate::query::{
    Argument, Directive, Document, FieldSelection, Fragment, Name, OperationDefinition, Selection,
    Value, ValueKind, VariableDefinition, parse,
};
use crate::schema::{Field, InputValue, Schema, Type, TypeKind, TypeRef};

const TYPE_NAME_FIELD: &str = "__typename";
const MAX_PROBLEMS: usize = 100;

/// What is wrong with the query `source`, in the order of the text. Without a
/// schema only its syntax is checked. A `{{variable}}` is taken to fit
/// wherever it stands.
pub fn validate(source: &str, schema: Option<&Schema>) -> Vec<Problem> {
    let (document, mut problems) = parse(source);
    if let Some(schema) = schema
        && problems.is_empty()
    {
        problems = Validator::new(schema, &document).run();
    }
    problems.sort_by_key(|problem| (problem.span.start, problem.span.end));
    problems.dedup();
    problems.truncate(MAX_PROBLEMS);
    problems
}

struct Validator<'a> {
    schema: &'a Schema,
    document: &'a Document,
    fragments: BTreeMap<&'a str, &'a Fragment>,
    problems: Vec<Problem>,
}

#[derive(Default)]
struct Usage<'a> {
    variables: Vec<(&'a Name, Option<&'a InputValue>, Option<TypeRef>)>,
    spreads: Vec<&'a str>,
}

impl<'a> Validator<'a> {
    fn new(schema: &'a Schema, document: &'a Document) -> Self {
        Self {
            schema,
            document,
            fragments: document
                .fragments
                .iter()
                .map(|fragment| (fragment.name.text.as_str(), fragment))
                .collect(),
            problems: Vec::new(),
        }
    }

    fn run(mut self) -> Vec<Problem> {
        let document = self.document;
        let mut in_fragments = BTreeMap::new();
        for fragment in &document.fragments {
            let on = self.condition(&fragment.on);
            let mut usage = Usage::default();
            self.directives(&fragment.directives, &mut usage);
            self.selections(&fragment.selections, on, &mut usage);
            in_fragments.insert(fragment.name.text.as_str(), usage);
        }
        for operation in &document.operations {
            self.operation(operation, &in_fragments);
        }
        self.problems
    }

    fn report(&mut self, span: Range<usize>, message: String) {
        self.problems.push(Problem::new(span, message));
    }

    fn operation(
        &mut self,
        operation: &'a OperationDefinition,
        fragments: &BTreeMap<&str, Usage<'a>>,
    ) {
        let root = self.schema.root(operation.kind);
        if root.is_none() {
            let message = format!("This API has no {}", operation.kind.keyword());
            self.report(operation.span.clone(), message);
        }
        for variable in &operation.variables {
            self.variable_type(variable);
        }
        let mut usage = Usage::default();
        self.directives(&operation.directives, &mut usage);
        self.selections(&operation.selections, root, &mut usage);

        let mut seen = HashSet::new();
        let mut waiting = usage.spreads;
        let mut used = usage.variables;
        while let Some(name) = waiting.pop() {
            if let Some(inside) = fragments.get(name).filter(|_| seen.insert(name)) {
                waiting.extend(&inside.spreads);
                used.extend(inside.variables.iter().cloned());
            }
        }
        for (name, input, wanted) in &used {
            let defined = operation
                .variables
                .iter()
                .find(|v| v.name.text == name.text);
            match defined {
                None => self.report(
                    name.span.clone(),
                    format!("${} is not declared by the operation", name.text),
                ),
                Some(defined) => self.variable_fits(name, defined, *input, wanted.as_ref()),
            }
        }
        for variable in &operation.variables {
            let is_used = used
                .iter()
                .any(|(name, ..)| name.text == variable.name.text);
            if !is_used && !variable.name.is_placeholder {
                self.report(
                    variable.name.span.clone(),
                    format!("${} is never used", variable.name.text),
                );
            }
        }
    }

    fn variable_type(&mut self, variable: &VariableDefinition) {
        let name = variable.ty.base();
        if name.contains("{{") {
            return;
        }
        let problem = match self.schema.get(name) {
            None => format!("There is no type {name}{}", self.near_type(name)),
            Some(ty) if !ty.kind.is_input() => {
                format!(
                    "{name} is {} and can't be sent as a variable",
                    ty.kind.described()
                )
            }
            Some(_) => return,
        };
        self.report(variable.ty_span.clone(), problem);
    }

    fn variable_fits(
        &mut self,
        name: &Name,
        defined: &VariableDefinition,
        input: Option<&InputValue>,
        wanted: Option<&TypeRef>,
    ) {
        let Some(wanted) = wanted else { return };
        let has_default = defined.has_default || input.is_some_and(|input| input.default.is_some());
        let target = if has_default {
            wanted.nullable()
        } else {
            wanted
        };
        if self.schema.get(defined.ty.base()).is_some() && !fits(&defined.ty, target) {
            self.report(
                name.span.clone(),
                format!(
                    "${} is {}, but {wanted} is needed here",
                    name.text, defined.ty
                ),
            );
        }
    }

    fn condition(&mut self, on: &Name) -> Option<&'a Type> {
        if on.is_placeholder {
            return None;
        }
        let ty = self.schema.get(&on.text);
        let problem = match ty {
            None => format!("There is no type {}{}", on.text, self.near_type(&on.text)),
            Some(ty) if !ty.kind.has_selections() => {
                format!("{} is {} and has no fields", on.text, ty.kind.described())
            }
            Some(ty) => return Some(ty),
        };
        self.report(on.span.clone(), problem);
        None
    }

    fn selections(
        &mut self,
        selections: &'a [Selection],
        parent: Option<&'a Type>,
        usage: &mut Usage<'a>,
    ) {
        for selection in selections {
            match selection {
                Selection::Field(field) => self.field(field, parent, usage),
                Selection::Spread { name, directives } => {
                    self.directives(directives, usage);
                    if name.is_placeholder {
                        continue;
                    }
                    usage.spreads.push(&name.text);
                    match self.fragments.get(name.text.as_str()) {
                        None => self.report(
                            name.span.clone(),
                            format!("There is no fragment {}", name.text),
                        ),
                        Some(fragment) => self.overlaps(&name.span, &fragment.on.text, parent),
                    }
                }
                Selection::Inline {
                    on,
                    directives,
                    selections,
                } => {
                    self.directives(directives, usage);
                    let narrowed = match on {
                        None => parent,
                        Some(on) => {
                            let ty = self.condition(on);
                            if ty.is_some() {
                                self.overlaps(&on.span, &on.text, parent);
                            }
                            ty
                        }
                    };
                    self.selections(selections, narrowed, usage);
                }
            }
        }
    }

    fn overlaps(&mut self, span: &Range<usize>, on: &str, parent: Option<&Type>) {
        if let Some(parent) = parent
            && self.schema.get(on).is_some()
            && !self.schema.may_overlap(on, &parent.name)
        {
            let message = format!("{} is never a {on}", parent.name);
            self.report(span.clone(), message);
        }
    }

    fn field(
        &mut self,
        field: &'a FieldSelection,
        parent: Option<&'a Type>,
        usage: &mut Usage<'a>,
    ) {
        self.directives(&field.directives, usage);
        let name = &field.name;
        let known = parent.and_then(|parent| parent.field(&name.text));
        let is_opaque = parent.is_none() || name.is_placeholder || name.text.starts_with("__");
        if let (false, None, Some(parent)) = (is_opaque, known, parent) {
            let near = nearest(&name.text, parent.fields.iter().map(|f| f.name.as_str()));
            self.report(
                name.span.clone(),
                format!("{} has no field {}{near}", parent.name, name.text),
            );
        }
        match known {
            Some(definition) => self.known_field(field, definition, usage),
            None => {
                for arg in &field.args {
                    self.value(&arg.value, None, None, usage);
                }
            }
        }
        if name.text == TYPE_NAME_FIELD && field.selections.is_some() {
            self.report(
                name.span.clone(),
                format!("{TYPE_NAME_FIELD} has no fields"),
            );
        }
        let ty = known.and_then(|definition| self.schema.get(definition.ty.base()));
        if let Some(selections) = &field.selections {
            self.selections(selections, ty.filter(|ty| ty.kind.has_selections()), usage);
        }
    }

    fn known_field(
        &mut self,
        field: &'a FieldSelection,
        definition: &'a Field,
        usage: &mut Usage<'a>,
    ) {
        let name = &field.name;
        self.arguments(name, &field.args, &definition.args, usage);
        let Some(ty) = self.schema.get(definition.ty.base()) else {
            return;
        };
        match (ty.kind.has_selections(), &field.selections) {
            (true, None) => self.report(
                name.span.clone(),
                format!(
                    "{} returns {}: choose its fields in {{ }}",
                    name.text, ty.name
                ),
            ),
            (false, Some(_)) => self.report(
                name.span.clone(),
                format!(
                    "{} returns {}, which has no fields to choose",
                    name.text, ty.name
                ),
            ),
            _ => {}
        }
    }

    fn arguments(
        &mut self,
        owner: &Name,
        given: &'a [Argument],
        wanted: &'a [InputValue],
        usage: &mut Usage<'a>,
    ) {
        for arg in given {
            let input = wanted.iter().find(|input| input.name == arg.name.text);
            if input.is_none() && !arg.name.is_placeholder {
                let near = nearest(&arg.name.text, wanted.iter().map(|i| i.name.as_str()));
                self.report(
                    arg.name.span.clone(),
                    format!("{} takes no argument {}{near}", owner.text, arg.name.text),
                );
            }
            self.value(&arg.value, input, input.map(|input| &input.ty), usage);
        }
        self.missing(&owner.text, &owner.span, given, wanted);
    }

    fn missing(
        &mut self,
        owner: &str,
        span: &Range<usize>,
        given: &[Argument],
        wanted: &[InputValue],
    ) {
        if given.iter().any(|arg| arg.name.is_placeholder) {
            return;
        }
        for input in wanted.iter().filter(|input| input.is_required()) {
            if !given.iter().any(|arg| arg.name.text == input.name) {
                let message = format!("{owner} needs {}: {}", input.name, input.ty);
                self.report(span.clone(), message);
            }
        }
    }

    fn directives(&mut self, directives: &'a [Directive], usage: &mut Usage<'a>) {
        for arg in directives.iter().flat_map(|directive| &directive.args) {
            self.value(&arg.value, None, None, usage);
        }
    }

    fn value(
        &mut self,
        value: &'a Value,
        input: Option<&'a InputValue>,
        wanted: Option<&TypeRef>,
        usage: &mut Usage<'a>,
    ) {
        match &value.kind {
            ValueKind::Placeholder => return,
            ValueKind::Variable(name) => {
                if !name.is_placeholder {
                    usage.variables.push((name, input, wanted.cloned()));
                }
                return;
            }
            ValueKind::List(items) => {
                let item = wanted.map(|wanted| wanted.item().unwrap_or(wanted));
                let is_list = wanted.is_none_or(|wanted| {
                    wanted.item().is_some() || self.is_custom_scalar(wanted.base())
                });
                if is_list {
                    for value in items {
                        self.value(value, None, item, usage);
                    }
                    return;
                }
            }
            ValueKind::Object(fields) => {
                let ty = wanted.and_then(|wanted| self.schema.get(wanted.base()));
                let Some(ty) = ty.filter(|ty| ty.kind == TypeKind::Input) else {
                    for field in fields {
                        self.value(&field.value, None, None, usage);
                    }
                    if ty.is_some_and(|ty| !self.is_custom_scalar(&ty.name)) {
                        self.mismatch(value, wanted);
                    }
                    return;
                };
                self.object(value, fields, ty, usage);
                return;
            }
            ValueKind::Null => {
                if wanted.is_some_and(TypeRef::is_required) {
                    self.mismatch(value, wanted);
                }
                return;
            }
            _ => {}
        }
        if let Some(wanted) = wanted
            && !self.literal_fits(&value.kind, wanted)
        {
            self.mismatch(value, Some(wanted));
        }
    }

    fn object(
        &mut self,
        value: &Value,
        fields: &'a [Argument],
        ty: &'a Type,
        usage: &mut Usage<'a>,
    ) {
        for field in fields {
            let input = ty.inputs.iter().find(|input| input.name == field.name.text);
            if input.is_none() && !field.name.is_placeholder {
                let near = nearest(&field.name.text, ty.inputs.iter().map(|i| i.name.as_str()));
                self.report(
                    field.name.span.clone(),
                    format!("{} has no field {}{near}", ty.name, field.name.text),
                );
            }
            self.value(&field.value, input, input.map(|input| &input.ty), usage);
        }
        let opening = value.span.start..value.span.start + 1;
        self.missing(&ty.name, &opening, fields, &ty.inputs);
    }

    fn mismatch(&mut self, value: &Value, wanted: Option<&TypeRef>) {
        if let Some(wanted) = wanted {
            self.report(value.span.clone(), format!("{wanted} is needed here"));
        }
    }

    fn is_custom_scalar(&self, name: &str) -> bool {
        let is_built_in = matches!(name, "Boolean" | "Float" | "ID" | "Int" | "String");
        !is_built_in
            && self
                .schema
                .get(name)
                .is_none_or(|ty| ty.kind == TypeKind::Scalar)
    }

    fn literal_fits(&self, kind: &ValueKind, wanted: &TypeRef) -> bool {
        let base = wanted.base();
        if self.is_custom_scalar(base) {
            return true;
        }
        let Some(ty) = self.schema.get(base) else {
            return true;
        };
        match (ty.kind, kind) {
            (TypeKind::Enum, ValueKind::Enum(given)) => {
                ty.values.iter().any(|value| value.name == *given)
            }
            (TypeKind::Scalar, kind) => matches!(
                (base, kind),
                ("Boolean", ValueKind::Boolean)
                    | ("Float", ValueKind::Int | ValueKind::Float)
                    | ("ID", ValueKind::Int | ValueKind::Text)
                    | ("Int", ValueKind::Int)
                    | ("String", ValueKind::Text)
            ),
            _ => false,
        }
    }

    fn near_type(&self, name: &str) -> String {
        nearest(name, self.schema.types().map(|ty| ty.name.as_str()))
    }
}

fn fits(given: &TypeRef, wanted: &TypeRef) -> bool {
    match (given, wanted) {
        (TypeRef::NonNull(given), TypeRef::NonNull(wanted)) => fits(given, wanted),
        (_, TypeRef::NonNull(_)) => false,
        (TypeRef::NonNull(given), wanted) => fits(given, wanted),
        (TypeRef::List(given), TypeRef::List(wanted)) => fits(given, wanted),
        (TypeRef::Named(given), TypeRef::Named(wanted)) => given == wanted,
        _ => false,
    }
}

fn nearest<'a>(name: &str, known: impl Iterator<Item = &'a str>) -> String {
    let allowed = name.chars().count() / 3 + 1;
    let candidates: BTreeSet<(usize, &str)> = known
        .filter(|candidate| candidate.len().abs_diff(name.len()) <= allowed)
        .map(|candidate| (distance(name, candidate), candidate))
        .filter(|(distance, _)| *distance <= allowed)
        .collect();
    candidates
        .first()
        .map(|(_, name)| format!(". Did you mean {name}?"))
        .unwrap_or_default()
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.to_lowercase().chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (index, from) in a.to_lowercase().chars().enumerate() {
        let mut diagonal = std::mem::replace(&mut row[0], index + 1);
        for (at, to) in b.iter().enumerate() {
            let replaced = diagonal + usize::from(from != *to);
            diagonal = row[at + 1];
            row[at + 1] = replaced.min(diagonal + 1).min(row[at] + 1);
        }
    }
    row[b.len()]
}
