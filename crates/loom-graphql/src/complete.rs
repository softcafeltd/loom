use std::collections::BTreeSet;
use std::ops::Range;

use crate::lexer::{Kind, Token, lex};
use crate::query::RootKind;
use crate::schema::{Field, InputValue, Schema, Type, TypeKind, TypeRef};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionKind {
    Field,
    Argument,
    Value,
    Variable,
    Type,
    Fragment,
    Keyword,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    pub label: String,
    pub detail: String,
    pub description: String,
    pub kind: CompletionKind,
    pub is_deprecated: bool,
}

/// What fits at a cursor, and the part of the text a choice replaces.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Completions {
    pub replace: Range<usize>,
    pub items: Vec<Completion>,
}

#[derive(Clone, Copy)]
enum Scope<'a> {
    Selection(Option<&'a Type>),
    Inputs { of: &'a [InputValue], opened: usize },
    List(Option<&'a TypeRef>),
    Declarations,
}

#[derive(Default)]
struct Walk<'a> {
    scopes: Vec<Scope<'a>>,
    next_selection: Option<&'a Type>,
    next_inputs: &'a [InputValue],
    value_type: Option<&'a TypeRef>,
}

/// What fits at byte `cursor` of `source`. The text may be unfinished.
pub fn complete(source: &str, cursor: usize, schema: &Schema) -> Completions {
    let cursor = floor_boundary(source, cursor);
    let before = source.get(..cursor).unwrap_or_default();
    let (mut tokens, problems) = lex(before);
    let is_inside_text = problems.iter().any(|problem| {
        problem.span.end == before.len() && before[problem.span.clone()].starts_with('"')
    });
    if is_inside_text || is_inside_comment(before) || is_inside_placeholder(before) {
        return Completions::default();
    }
    let typed = tokens
        .pop_if(|token| token.span.end == cursor && token.kind == Kind::Name)
        .map(|token| token.span);
    let start = typed.map_or(cursor, |span| span.start);
    if tokens
        .last()
        .is_some_and(|token| token.span.end == start && token.kind == Kind::Placeholder)
    {
        return Completions::default();
    }
    let end = cursor
        + source
            .get(cursor..)
            .unwrap_or_default()
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .unwrap_or(source.len() - cursor);
    let mut walk = Walk::default();
    for index in 0..tokens.len() {
        walk.step(&tokens, index, schema);
    }
    let mut items = walk.offers(&tokens, source, schema);
    let prefix = source.get(start..cursor).unwrap_or_default().to_lowercase();
    items.retain(|item| item.label.to_lowercase().contains(&prefix));
    items.sort_by_key(|item| {
        (
            !item.label.to_lowercase().starts_with(&prefix),
            item.is_deprecated,
        )
    });
    Completions {
        replace: start..end,
        items,
    }
}

impl<'a> Walk<'a> {
    fn step(&mut self, tokens: &[Token<'_>], index: usize, schema: &'a Schema) {
        let token = &tokens[index];
        let previous = index.checked_sub(1).and_then(|at| tokens.get(at));
        let scope = self.scopes.last().copied();
        match token.kind {
            Kind::Mark('{') => self.open_brace(tokens, index, schema),
            Kind::Mark('(') => {
                self.scopes.push(match scope {
                    None => Scope::Declarations,
                    Some(_) => Scope::Inputs {
                        of: std::mem::take(&mut self.next_inputs),
                        opened: index,
                    },
                });
            }
            Kind::Mark('[') => {
                self.scopes
                    .push(Scope::List(self.value_type.and_then(TypeRef::item)));
                self.value_type = self.value_type.and_then(TypeRef::item);
            }
            Kind::Mark('}' | ')' | ']') => {
                self.scopes.pop();
                self.value_type = match self.scopes.last() {
                    Some(Scope::List(item)) => *item,
                    _ => None,
                };
                if token.is('}') {
                    self.next_selection = None;
                }
            }
            Kind::Name => match scope {
                None => self.top_level_name(tokens, index, schema),
                Some(Scope::Selection(parent)) => {
                    self.selection_name(token, previous, parent, schema);
                }
                Some(Scope::Inputs { of, .. }) if !previous.is_some_and(is_value_start) => {
                    self.value_type = of
                        .iter()
                        .find(|input| input.name == token.text)
                        .map(|input| &input.ty);
                }
                Some(Scope::Inputs { .. } | Scope::List(_) | Scope::Declarations) => {}
            },
            _ => {}
        }
    }

    fn open_brace(&mut self, tokens: &[Token<'_>], index: usize, schema: &'a Schema) {
        let scope = match self.scopes.last() {
            None | Some(Scope::Selection(_)) => {
                let is_bare_query = self.scopes.is_empty()
                    && index
                        .checked_sub(1)
                        .and_then(|at| tokens.get(at))
                        .is_none_or(|token| token.is('}'));
                let shown = if is_bare_query {
                    schema.root(RootKind::Query)
                } else {
                    self.next_selection
                };
                Scope::Selection(shown)
            }
            Some(_) => Scope::Inputs {
                of: self
                    .value_type
                    .and_then(|ty| schema.get(ty.base()))
                    .map_or(&[][..], |ty| ty.inputs.as_slice()),
                opened: index,
            },
        };
        self.scopes.push(scope);
    }

    fn top_level_name(&mut self, tokens: &[Token<'_>], index: usize, schema: &'a Schema) {
        let token = &tokens[index];
        let is_after = |back: usize, name: &str| {
            index
                .checked_sub(back)
                .and_then(|at| tokens.get(at))
                .is_some_and(|token| token.is_name(name))
        };
        let starts = index
            .checked_sub(1)
            .and_then(|at| tokens.get(at))
            .is_none_or(|token| token.is('}'));
        if is_after(1, "on") && is_after(3, "fragment") {
            self.next_selection = schema.get(token.text);
        } else if starts && let Some(kind) = RootKind::from_keyword(token.text) {
            self.next_selection = schema.root(kind);
        }
    }

    fn selection_name(
        &mut self,
        token: &Token<'_>,
        previous: Option<&Token<'_>>,
        parent: Option<&'a Type>,
        schema: &'a Schema,
    ) {
        if previous.is_some_and(|token| token.is('@')) {
            return;
        }
        if previous.is_some_and(|token| token.kind == Kind::Spread) {
            self.next_selection = parent;
            return;
        }
        if previous.is_some_and(|token| token.is_name("on"))
            && let Some(ty) = schema.get(token.text)
        {
            self.next_selection = Some(ty);
            return;
        }
        let field = parent.and_then(|parent| parent.field(token.text));
        self.next_selection = field.and_then(|field| schema.get(field.ty.base()));
        self.next_inputs = field.map_or(&[][..], |field| field.args.as_slice());
    }

    fn offers(&self, tokens: &[Token<'_>], source: &str, schema: &'a Schema) -> Vec<Completion> {
        let last = tokens.last();
        let after = |mark: char| last.is_some_and(|token| token.is(mark));
        if after('@') {
            return ["include", "skip"]
                .map(|name| offer(name, CompletionKind::Keyword, "(if: Boolean!)"))
                .into();
        }
        match self.scopes.last() {
            None => top_level(tokens, schema),
            Some(Scope::Selection(parent)) => {
                if last.is_some_and(|token| token.kind == Kind::Spread) {
                    return fragments(source, schema)
                        .into_iter()
                        .chain([offer("on", CompletionKind::Keyword, "a type")])
                        .collect();
                }
                let is_condition = last.is_some_and(|token| token.is_name("on"))
                    && tokens
                        .len()
                        .checked_sub(2)
                        .and_then(|at| tokens.get(at))
                        .is_some_and(|token| token.kind == Kind::Spread);
                if is_condition {
                    return types(schema, |ty| {
                        ty.kind.has_selections()
                            && parent.is_none_or(|p| schema.may_overlap(&ty.name, &p.name))
                    });
                }
                parent.map(fields).unwrap_or_default()
            }
            Some(Scope::Declarations) => {
                if after(':') || after('[') {
                    types(schema, |ty| ty.kind.is_input())
                } else {
                    Vec::new()
                }
            }
            Some(Scope::List(item)) => values(*item, after('$'), tokens, schema),
            Some(Scope::Inputs { of, opened }) => {
                if after(':') || after('$') {
                    return values(self.value_type, after('$'), tokens, schema);
                }
                let given: BTreeSet<&str> = tokens
                    .iter()
                    .skip(*opened)
                    .zip(tokens.iter().skip(opened + 1))
                    .filter(|(_, next)| next.is(':'))
                    .map(|(name, _)| name.text)
                    .collect();
                of.iter()
                    .filter(|input| !given.contains(input.name.as_str()))
                    .map(|input| Completion {
                        description: input.description.clone(),
                        ..offer(&input.name, CompletionKind::Argument, &input.ty.to_string())
                    })
                    .collect()
            }
        }
    }
}

fn is_value_start(token: &Token<'_>) -> bool {
    token.is(':') || token.is('$')
}

fn offer(label: &str, kind: CompletionKind, detail: &str) -> Completion {
    Completion {
        label: label.to_owned(),
        detail: detail.to_owned(),
        description: String::new(),
        kind,
        is_deprecated: false,
    }
}

fn top_level(tokens: &[Token<'_>], schema: &Schema) -> Vec<Completion> {
    let back = |count: usize| {
        tokens
            .len()
            .checked_sub(count)
            .and_then(|at| tokens.get(at))
    };
    if back(1).is_some_and(|token| token.is_name("on"))
        && back(3).is_some_and(|token| token.is_name("fragment"))
    {
        return types(schema, |ty| ty.kind.has_selections());
    }
    if back(2).is_some_and(|token| token.is_name("fragment")) {
        return vec![offer("on", CompletionKind::Keyword, "a type")];
    }
    if back(1).is_some_and(|token| !token.is('}')) {
        return Vec::new();
    }
    RootKind::ALL
        .into_iter()
        .filter(|kind| schema.root(*kind).is_some())
        .map(RootKind::keyword)
        .chain(["fragment"])
        .map(|keyword| offer(keyword, CompletionKind::Keyword, ""))
        .collect()
}

fn fields(parent: &Type) -> Vec<Completion> {
    let named = |field: &Field| Completion {
        description: field.description.clone(),
        is_deprecated: field.deprecated.is_some(),
        ..offer(&field.name, CompletionKind::Field, &field.ty.to_string())
    };
    parent
        .fields
        .iter()
        .map(named)
        .chain([offer("__typename", CompletionKind::Field, "String!")])
        .collect()
}

fn types(schema: &Schema, wanted: impl Fn(&Type) -> bool) -> Vec<Completion> {
    schema
        .types()
        .filter(|ty| wanted(ty))
        .map(|ty| Completion {
            description: ty.description.clone(),
            ..offer(&ty.name, CompletionKind::Type, ty.kind.label())
        })
        .collect()
}

fn fragments(source: &str, schema: &Schema) -> Vec<Completion> {
    let (tokens, _) = lex(source);
    tokens
        .windows(4)
        .filter(|four| four[0].is_name("fragment") && four[2].is_name("on"))
        .filter(|four| schema.get(four[3].text).is_some())
        .map(|four| offer(four[1].text, CompletionKind::Fragment, four[3].text))
        .collect()
}

fn values(
    wanted: Option<&TypeRef>,
    is_variable: bool,
    tokens: &[Token<'_>],
    schema: &Schema,
) -> Vec<Completion> {
    let variables = declared_variables(tokens).into_iter().map(|name| {
        let label = if is_variable {
            name.to_owned()
        } else {
            format!("${name}")
        };
        offer(&label, CompletionKind::Variable, "variable")
    });
    if is_variable {
        return variables.collect();
    }
    let ty = wanted.and_then(|wanted| schema.get(wanted.base()));
    let literals: Vec<Completion> = match ty {
        Some(ty) if ty.kind == TypeKind::Enum => ty
            .values
            .iter()
            .map(|value| Completion {
                description: value.description.clone(),
                is_deprecated: value.deprecated.is_some(),
                ..offer(&value.name, CompletionKind::Value, &ty.name)
            })
            .collect(),
        Some(ty) if ty.name == "Boolean" => ["true", "false"]
            .map(|label| offer(label, CompletionKind::Value, "Boolean"))
            .into(),
        _ => Vec::new(),
    };
    literals.into_iter().chain(variables).collect()
}

fn declared_variables<'a>(tokens: &[Token<'a>]) -> BTreeSet<&'a str> {
    let start = tokens
        .iter()
        .rposition(|token| RootKind::from_keyword(token.text).is_some())
        .unwrap_or(0);
    tokens
        .get(start..)
        .unwrap_or_default()
        .windows(3)
        .filter(|three| three[0].is('$') && three[1].kind == Kind::Name && three[2].is(':'))
        .map(|three| three[1].text)
        .collect()
}

fn is_inside_comment(before: &str) -> bool {
    let line = before.rsplit('\n').next().unwrap_or_default();
    lex(line).0.last().map_or(0, |token| token.span.end) <= line.rfind('#').unwrap_or(0)
        && line.contains('#')
}

fn is_inside_placeholder(before: &str) -> bool {
    before.rfind("{{").is_some_and(|open| {
        let inside = &before[open + 2..];
        !inside.contains(['}', '\n', '{'])
    })
}

fn floor_boundary(source: &str, at: usize) -> usize {
    let mut at = at.min(source.len());
    while !source.is_char_boundary(at) {
        at -= 1;
    }
    at
}
