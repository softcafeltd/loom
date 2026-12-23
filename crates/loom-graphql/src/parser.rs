use std::ops::Range;

use crate::Problem;
use crate::lexer::{Kind, Token, lex, text_value};
use crate::query::{Argument, Name, Value, ValueKind};
use crate::schema::TypeRef;

const MAX_DEPTH: usize = 100;

pub(crate) struct Parser<'a> {
    tokens: Vec<Token<'a>>,
    at: usize,
    end: usize,
    depth: usize,
    pub problems: Vec<Problem>,
}

pub(crate) struct Failed;

pub(crate) type Parsed<T> = Result<T, Failed>;

impl<'a> Parser<'a> {
    pub(crate) fn new(source: &'a str) -> Self {
        let (tokens, problems) = lex(source);
        Self {
            tokens,
            at: 0,
            end: source.trim_end().len(),
            depth: 0,
            problems,
        }
    }

    pub(crate) fn peek(&self) -> Option<&Token<'a>> {
        self.tokens.get(self.at)
    }

    pub(crate) fn peek_after(&self) -> Option<&Token<'a>> {
        self.tokens.get(self.at + 1)
    }

    pub(crate) fn next(&mut self) -> Option<Token<'a>> {
        let token = self.tokens.get(self.at).cloned();
        self.at += usize::from(token.is_some());
        token
    }

    pub(crate) fn is(&self, mark: char) -> bool {
        self.peek().is_some_and(|token| token.is(mark))
    }

    pub(crate) fn is_name(&self, name: &str) -> bool {
        self.peek().is_some_and(|token| token.is_name(name))
    }

    pub(crate) fn eat(&mut self, mark: char) -> bool {
        let found = self.is(mark);
        self.at += usize::from(found);
        found
    }

    pub(crate) fn eat_name(&mut self, name: &str) -> bool {
        let found = self.is_name(name);
        self.at += usize::from(found);
        found
    }

    pub(crate) fn last_end(&self) -> usize {
        self.at
            .checked_sub(1)
            .and_then(|index| self.tokens.get(index))
            .map_or(0, |token| token.span.end)
    }

    pub(crate) fn fail<T>(&mut self, expected: &str) -> Parsed<T> {
        let (span, message) = match self.peek() {
            Some(token) => (
                token.span.clone(),
                format!("Expected {expected}, found {}", shown(token)),
            ),
            None => (
                self.last_end().min(self.end)..self.end,
                format!("Expected {expected}, but the text ends here"),
            ),
        };
        self.problems.push(Problem::new(span, message));
        Err(Failed)
    }

    pub(crate) fn expect(&mut self, mark: char) -> Parsed<Range<usize>> {
        if !self.is(mark) {
            return self.fail(&format!("\"{mark}\""));
        }
        let span = self.peek().map_or(0..0, |token| token.span.clone());
        self.at += 1;
        Ok(span)
    }

    pub(crate) fn name(&mut self, expected: &str) -> Parsed<Name> {
        match self.peek() {
            Some(token) if matches!(token.kind, Kind::Name | Kind::Placeholder) => {
                let name = Name {
                    text: token.text.to_owned(),
                    span: token.span.clone(),
                    is_placeholder: token.kind == Kind::Placeholder,
                };
                self.at += 1;
                Ok(name)
            }
            _ => self.fail(expected),
        }
    }

    pub(crate) fn nested<T>(&mut self, read: impl FnOnce(&mut Self) -> Parsed<T>) -> Parsed<T> {
        if self.depth >= MAX_DEPTH {
            return self.fail(&format!("fewer than {MAX_DEPTH} levels of nesting"));
        }
        self.depth += 1;
        let result = read(self);
        self.depth -= 1;
        result
    }

    pub(crate) fn description(&mut self) -> String {
        match self.peek() {
            Some(token) if matches!(token.kind, Kind::Text | Kind::BlockText) => {
                let text = text_value(token);
                self.at += 1;
                text
            }
            _ => String::new(),
        }
    }

    pub(crate) fn type_ref(&mut self) -> Parsed<TypeRef> {
        self.nested(|parser| {
            let inner = if parser.eat('[') {
                let item = parser.type_ref()?;
                parser.expect(']')?;
                TypeRef::List(Box::new(item))
            } else {
                TypeRef::Named(parser.name("a type")?.text)
            };
            Ok(if parser.eat('!') {
                TypeRef::NonNull(Box::new(inner))
            } else {
                inner
            })
        })
    }

    pub(crate) fn arguments(&mut self) -> Parsed<Vec<Argument>> {
        let mut arguments = Vec::new();
        if !self.eat('(') {
            return Ok(arguments);
        }
        while !self.eat(')') {
            arguments.push(self.argument("an argument name or \")\"")?);
        }
        Ok(arguments)
    }

    fn argument(&mut self, expected: &str) -> Parsed<Argument> {
        let name = self.name(expected)?;
        if name.is_placeholder && !self.is(':') {
            let value = Value {
                kind: ValueKind::Placeholder,
                span: name.span.clone(),
            };
            return Ok(Argument { name, value });
        }
        self.expect(':')?;
        let value = self.value()?;
        Ok(Argument { name, value })
    }

    pub(crate) fn value(&mut self) -> Parsed<Value> {
        self.nested(Self::value_inside)
    }

    fn value_inside(&mut self) -> Parsed<Value> {
        let Some(token) = self.peek().cloned() else {
            return self.fail("a value");
        };
        let kind = match token.kind {
            Kind::Mark('$') => {
                self.at += 1;
                ValueKind::Variable(self.name("a variable name")?)
            }
            Kind::Mark('[') => {
                self.at += 1;
                let mut items = Vec::new();
                while !self.eat(']') {
                    items.push(self.value()?);
                }
                ValueKind::List(items)
            }
            Kind::Mark('{') => {
                self.at += 1;
                let mut fields = Vec::new();
                while !self.eat('}') {
                    fields.push(self.argument("a field name or \"}\"")?);
                }
                ValueKind::Object(fields)
            }
            Kind::Int => self.taken(ValueKind::Int),
            Kind::Float => self.taken(ValueKind::Float),
            Kind::Text | Kind::BlockText => self.taken(ValueKind::Text),
            Kind::Placeholder => self.taken(ValueKind::Placeholder),
            Kind::Name => self.taken(match token.text {
                "true" | "false" => ValueKind::Boolean,
                "null" => ValueKind::Null,
                name => ValueKind::Enum(name.to_owned()),
            }),
            Kind::Mark(_) | Kind::Spread => return self.fail("a value"),
        };
        Ok(Value {
            kind,
            span: token.span.start..self.last_end(),
        })
    }

    fn taken(&mut self, kind: ValueKind) -> ValueKind {
        self.at += 1;
        kind
    }
}

fn shown(token: &Token<'_>) -> String {
    let mut text: String = token.text.chars().take(24).collect();
    if text.len() < token.text.len() {
        text.push('…');
    }
    match token.kind {
        Kind::Text | Kind::BlockText => text,
        _ => format!("\"{text}\""),
    }
}
