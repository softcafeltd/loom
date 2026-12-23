use std::ops::Range;

use crate::Problem;
use crate::lexer::Kind;
use crate::parser::{Parsed, Parser};
use crate::schema::TypeRef;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RootKind {
    Query,
    Mutation,
    Subscription,
}

impl RootKind {
    pub const ALL: [Self; 3] = [Self::Query, Self::Mutation, Self::Subscription];

    pub fn keyword(self) -> &'static str {
        match self {
            Self::Query => "query",
            Self::Mutation => "mutation",
            Self::Subscription => "subscription",
        }
    }

    pub(crate) fn from_keyword(keyword: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.keyword() == keyword)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Name {
    pub text: String,
    pub span: Range<usize>,
    pub is_placeholder: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Argument {
    pub name: Name,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Value {
    pub kind: ValueKind,
    pub span: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ValueKind {
    Variable(Name),
    Placeholder,
    Int,
    Float,
    Text,
    Boolean,
    Null,
    Enum(String),
    List(Vec<Value>),
    Object(Vec<Argument>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Directive {
    pub args: Vec<Argument>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Selection {
    Field(FieldSelection),
    Spread {
        name: Name,
        directives: Vec<Directive>,
    },
    Inline {
        on: Option<Name>,
        directives: Vec<Directive>,
        selections: Vec<Self>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FieldSelection {
    pub name: Name,
    pub args: Vec<Argument>,
    pub directives: Vec<Directive>,
    pub selections: Option<Vec<Selection>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VariableDefinition {
    pub name: Name,
    pub ty: TypeRef,
    pub ty_span: Range<usize>,
    pub has_default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OperationDefinition {
    pub kind: RootKind,
    pub span: Range<usize>,
    pub variables: Vec<VariableDefinition>,
    pub directives: Vec<Directive>,
    pub selections: Vec<Selection>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Fragment {
    pub name: Name,
    pub on: Name,
    pub directives: Vec<Directive>,
    pub selections: Vec<Selection>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Document {
    pub operations: Vec<OperationDefinition>,
    pub fragments: Vec<Fragment>,
}

pub(crate) fn parse(source: &str) -> (Document, Vec<Problem>) {
    let mut parser = Parser::new(source);
    let mut document = Document::default();
    while parser.peek().is_some() {
        if parser.definition(&mut document).is_err() {
            break;
        }
    }
    (document, parser.problems)
}

impl Parser<'_> {
    fn definition(&mut self, document: &mut Document) -> Parsed<()> {
        let start = self.peek().map_or(0..0, |token| token.span.clone());
        if self
            .peek()
            .is_some_and(|token| token.kind == Kind::Placeholder)
        {
            self.next();
            return Ok(());
        }
        if self.eat_name("fragment") {
            let name = self.name("a fragment name")?;
            if !self.eat_name("on") {
                return self.fail("\"on\" and a type");
            }
            let on = self.name("a type")?;
            document.fragments.push(Fragment {
                name,
                on,
                directives: self.directives()?,
                selections: self.selections()?,
            });
            return Ok(());
        }
        let keyword = self
            .peek()
            .and_then(|token| RootKind::from_keyword(token.text));
        if keyword.is_some() {
            self.next();
        } else if !self.is('{') {
            return self.fail("\"query\", \"mutation\", \"subscription\", \"fragment\" or \"{\"");
        }
        if keyword.is_some() && !self.is('(') && !self.is('@') && !self.is('{') {
            self.name("an operation name or \"{\"")?;
        }
        let variables = self.variables()?;
        let directives = self.directives()?;
        let selections = self.selections()?;
        document.operations.push(OperationDefinition {
            kind: keyword.unwrap_or(RootKind::Query),
            span: start,
            variables,
            directives,
            selections,
        });
        Ok(())
    }

    fn variables(&mut self) -> Parsed<Vec<VariableDefinition>> {
        let mut variables = Vec::new();
        if !self.eat('(') {
            return Ok(variables);
        }
        while !self.eat(')') {
            self.expect('$')?;
            let name = self.name("a variable name")?;
            self.expect(':')?;
            let start = self.peek().map_or(0, |token| token.span.start);
            let ty = self.type_ref()?;
            let ty_span = start..self.last_end();
            let has_default = self.eat('=');
            if has_default {
                self.value()?;
            }
            self.directives()?;
            variables.push(VariableDefinition {
                name,
                ty,
                ty_span,
                has_default,
            });
        }
        Ok(variables)
    }

    pub(crate) fn directives(&mut self) -> Parsed<Vec<Directive>> {
        let mut directives = Vec::new();
        while self.eat('@') {
            self.name("a directive name")?;
            directives.push(Directive {
                args: self.arguments()?,
            });
        }
        Ok(directives)
    }

    fn selections(&mut self) -> Parsed<Vec<Selection>> {
        self.nested(|parser| {
            let open = parser.expect('{')?;
            let mut selections = Vec::new();
            while !parser.eat('}') {
                selections.push(parser.selection()?);
            }
            if selections.is_empty() {
                let span = open.start..parser.last_end();
                parser
                    .problems
                    .push(Problem::new(span, "Choose at least one field here"));
            }
            Ok(selections)
        })
    }

    fn selection(&mut self) -> Parsed<Selection> {
        if self.peek().is_some_and(|token| token.kind == Kind::Spread) {
            self.next();
            return self.spread();
        }
        let mut name = self.name("a field name or \"}\"")?;
        if self.eat(':') {
            name = self.name("a field name")?;
        }
        let args = self.arguments()?;
        let directives = self.directives()?;
        let selections = if self.is('{') {
            Some(self.selections()?)
        } else {
            None
        };
        Ok(Selection::Field(FieldSelection {
            name,
            args,
            directives,
            selections,
        }))
    }

    fn spread(&mut self) -> Parsed<Selection> {
        if !self.is('{') && !self.is('@') && !self.is_name("on") {
            return Ok(Selection::Spread {
                name: self.name("a fragment name, \"on\" or \"{\"")?,
                directives: self.directives()?,
            });
        }
        let on = if self.eat_name("on") {
            Some(self.name("a type")?)
        } else {
            None
        };
        Ok(Selection::Inline {
            on,
            directives: self.directives()?,
            selections: self.selections()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first_problem(source: &str) -> Problem {
        let (_, problems) = parse(source);
        problems.into_iter().next().unwrap()
    }

    #[test]
    fn a_query_with_everything_reads_whole() {
        let source = "query Q($id: ID! = 1, $list: [Int!]) @live {
            me: user(id: $id, where: {tags: [A, \"b\"], n: null}) @include(if: true) {
                ...Parts ... on User { name } ... @skip(if: $x) { id }
            }
        }
        fragment Parts on User { id }
        { short }";
        let (document, problems) = parse(source);
        assert_eq!(problems, []);
        assert_eq!(document.operations.len(), 2);
        assert_eq!(document.fragments[0].on.text, "User");
        assert_eq!(document.operations[0].variables[1].ty.to_string(), "[Int!]");
    }

    #[test]
    fn app_variables_may_stand_where_a_name_or_value_goes() {
        let source =
            "query { {{root}}(id: {{id}}, {{more}}) { {{fields}} name } {{fragments}}(a: 1) }";
        assert_eq!(parse(source).1, []);
    }

    #[test]
    fn problems_say_what_was_expected_and_where() {
        let problem = first_problem("{ user(id 1) }");
        assert_eq!(problem.message, "Expected \":\", found \"1\"");
        assert_eq!(problem.span, 10..11);
        assert_eq!(
            first_problem("{ user { id }").message,
            "Expected a field name or \"}\", but the text ends here"
        );
        assert_eq!(
            first_problem("{ user { } }").message,
            "Choose at least one field here"
        );
    }

    #[test]
    fn endless_nesting_is_refused_and_not_followed() {
        for (open, inside) in [("{a", ""), ("[", "{a(b:"), ("[", "query($a:")] {
            let source = format!("{inside}{}", open.repeat(100_000));
            let problem = first_problem(&source);
            assert!(problem.message.contains("levels of nesting"), "{problem:?}");
        }
    }
}
