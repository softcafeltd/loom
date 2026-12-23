//! GraphQL for Loom: schemas from introspection or SDL, and completion,
//! validation and ready-made queries for a request's text.

mod complete;
mod introspection;
mod lexer;
mod parser;
mod query;
mod schema;
mod sdl;
mod snippet;
mod validate;

use std::ops::Range;

pub use complete::{Completion, CompletionKind, Completions, complete};
pub use introspection::INTROSPECTION_QUERY;
pub use query::RootKind;
pub use schema::{
    EnumValue, Field, InputValue, MAX_SOURCE_BYTES, Schema, SchemaError, Type, TypeKind, TypeRef,
};
pub use snippet::{Operation, field_text, operation};
pub use validate::validate;

/// Something wrong at a place in a text, in bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub span: Range<usize>,
    pub message: String,
}

impl Problem {
    pub(crate) fn new(span: Range<usize>, message: impl Into<String>) -> Self {
        Self {
            span,
            message: message.into(),
        }
    }
}
