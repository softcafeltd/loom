use std::collections::BTreeMap;
use std::fmt;

use crate::query::RootKind;
use crate::{introspection, sdl};

pub const MAX_SOURCE_BYTES: usize = 32 * 1024 * 1024;
const BUILT_IN_SCALARS: [&str; 5] = ["Boolean", "Float", "ID", "Int", "String"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemaError {
    TooLarge,
    Empty,
    Json(String),
    Refused(String),
    NotASchema,
    Sdl { line: usize, message: String },
    NoQuery,
}

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => f.write_str("The schema is larger than 32 MB"),
            Self::Empty => f.write_str("The schema is empty"),
            Self::Json(reason) => write!(f, "The schema isn't valid JSON: {reason}"),
            Self::Refused(reason) => write!(f, "The server refused to describe itself: {reason}"),
            Self::NotASchema => f.write_str("This JSON isn't a GraphQL introspection result"),
            Self::Sdl { line, message } => write!(f, "Line {line}: {message}"),
            Self::NoQuery => f.write_str("The schema has no query type"),
        }
    }
}

impl std::error::Error for SchemaError {}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TypeRef {
    Named(String),
    List(Box<Self>),
    NonNull(Box<Self>),
}

impl TypeRef {
    /// The type without its lists and exclamation marks.
    pub fn base(&self) -> &str {
        match self {
            Self::Named(name) => name,
            Self::List(inner) | Self::NonNull(inner) => inner.base(),
        }
    }

    pub fn is_required(&self) -> bool {
        matches!(self, Self::NonNull(_))
    }

    pub(crate) fn nullable(&self) -> &Self {
        match self {
            Self::NonNull(inner) => inner,
            other => other,
        }
    }

    pub(crate) fn item(&self) -> Option<&Self> {
        match self.nullable() {
            Self::List(inner) => Some(inner),
            _ => None,
        }
    }
}

impl fmt::Display for TypeRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Named(name) => f.write_str(name),
            Self::List(inner) => write!(f, "[{inner}]"),
            Self::NonNull(inner) => write!(f, "{inner}!"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeKind {
    Scalar,
    Object,
    Interface,
    Union,
    Enum,
    Input,
}

impl TypeKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Scalar => "scalar",
            Self::Object => "type",
            Self::Interface => "interface",
            Self::Union => "union",
            Self::Enum => "enum",
            Self::Input => "input",
        }
    }

    pub(crate) fn described(self) -> &'static str {
        match self {
            Self::Scalar => "a scalar",
            Self::Object => "an object type",
            Self::Interface => "an interface",
            Self::Union => "a union",
            Self::Enum => "an enum",
            Self::Input => "an input type",
        }
    }

    pub fn has_selections(self) -> bool {
        matches!(self, Self::Object | Self::Interface | Self::Union)
    }

    pub fn is_input(self) -> bool {
        matches!(self, Self::Scalar | Self::Enum | Self::Input)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputValue {
    pub name: String,
    pub description: String,
    pub ty: TypeRef,
    pub default: Option<String>,
}

impl InputValue {
    pub fn is_required(&self) -> bool {
        self.ty.is_required() && self.default.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub description: String,
    pub args: Vec<InputValue>,
    pub ty: TypeRef,
    pub deprecated: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumValue {
    pub name: String,
    pub description: String,
    pub deprecated: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Type {
    pub name: String,
    pub kind: TypeKind,
    pub description: String,
    pub fields: Vec<Field>,
    pub inputs: Vec<InputValue>,
    pub values: Vec<EnumValue>,
    /// The members of a union or the implementers of an interface.
    pub possible: Vec<String>,
    pub interfaces: Vec<String>,
}

impl Type {
    pub(crate) fn new(name: impl Into<String>, kind: TypeKind) -> Self {
        Self {
            name: name.into(),
            kind,
            description: String::new(),
            fields: Vec::new(),
            inputs: Vec::new(),
            values: Vec::new(),
            possible: Vec::new(),
            interfaces: Vec::new(),
        }
    }

    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|field| field.name == name)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Schema {
    pub(crate) types: BTreeMap<String, Type>,
    pub(crate) query: Option<String>,
    pub(crate) mutation: Option<String>,
    pub(crate) subscription: Option<String>,
}

impl Schema {
    /// Reads introspection JSON, with or without its `data` wrapper, or SDL.
    pub fn parse(source: &str) -> Result<Self, SchemaError> {
        if source.len() > MAX_SOURCE_BYTES {
            return Err(SchemaError::TooLarge);
        }
        let source = source.strip_prefix('\u{feff}').unwrap_or(source);
        if source.trim().is_empty() {
            return Err(SchemaError::Empty);
        }
        let mut schema = if source.trim_start().starts_with('{') {
            introspection::read(source)?
        } else {
            sdl::read(source)?
        };
        schema.finish();
        if schema.root(RootKind::Query).is_none() {
            return Err(SchemaError::NoQuery);
        }
        Ok(schema)
    }

    pub fn types(&self) -> impl Iterator<Item = &Type> {
        self.types.values()
    }

    pub fn get(&self, name: &str) -> Option<&Type> {
        self.types.get(name)
    }

    pub fn root(&self, kind: RootKind) -> Option<&Type> {
        let name = match kind {
            RootKind::Query => &self.query,
            RootKind::Mutation => &self.mutation,
            RootKind::Subscription => &self.subscription,
        };
        self.get(name.as_deref()?)
    }

    pub(crate) fn may_overlap(&self, a: &str, b: &str) -> bool {
        let concrete = |name: &str| -> Vec<String> {
            match self.get(name) {
                Some(ty) if matches!(ty.kind, TypeKind::Interface | TypeKind::Union) => {
                    ty.possible.clone()
                }
                _ => vec![name.to_owned()],
            }
        };
        let others = concrete(b);
        concrete(a).iter().any(|name| others.contains(name))
    }

    fn finish(&mut self) {
        for name in BUILT_IN_SCALARS {
            self.types
                .entry(name.to_owned())
                .or_insert_with(|| Type::new(name, TypeKind::Scalar));
        }
        let implementers: Vec<(String, String)> = self
            .types
            .values()
            .flat_map(|ty| {
                ty.interfaces
                    .iter()
                    .map(|interface| (interface.clone(), ty.name.clone()))
            })
            .collect();
        for (interface, name) in implementers {
            if let Some(ty) = self.types.get_mut(&interface)
                && ty.kind == TypeKind::Interface
                && !ty.possible.contains(&name)
            {
                ty.possible.push(name);
            }
        }
    }
}
