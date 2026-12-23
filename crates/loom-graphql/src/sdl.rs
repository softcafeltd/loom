use crate::parser::{Parsed, Parser};
use crate::query::{Directive, Value, ValueKind};
use crate::schema::{EnumValue, Field, InputValue, Schema, SchemaError, Type, TypeKind};

pub(crate) fn read(source: &str) -> Result<Schema, SchemaError> {
    let mut parser = Parser::new(source);
    let mut schema = Schema {
        query: Some("Query".to_owned()),
        mutation: Some("Mutation".to_owned()),
        subscription: Some("Subscription".to_owned()),
        ..Schema::default()
    };
    while parser.peek().is_some() && parser.problems.is_empty() {
        if parser.type_definition(source, &mut schema).is_err() {
            break;
        }
    }
    match parser.problems.into_iter().min_by_key(|p| p.span.start) {
        None => Ok(schema),
        Some(problem) => {
            let before = source.get(..problem.span.start).unwrap_or(source);
            Err(SchemaError::Sdl {
                line: before.matches('\n').count() + 1,
                message: problem.message,
            })
        }
    }
}

impl Parser<'_> {
    fn type_definition(&mut self, source: &str, schema: &mut Schema) -> Parsed<()> {
        let description = self.description();
        let extends = self.eat_name("extend");
        let keyword = self.name("a type definition")?;
        let kind = match keyword.text.as_str() {
            "schema" => return self.roots(schema),
            "directive" => return self.directive_definition(),
            "scalar" => TypeKind::Scalar,
            "type" => TypeKind::Object,
            "interface" => TypeKind::Interface,
            "union" => TypeKind::Union,
            "enum" => TypeKind::Enum,
            "input" => TypeKind::Input,
            _ => {
                self.problems.push(crate::Problem::new(
                    keyword.span,
                    format!("\"{}\" doesn't start a type definition", keyword.text),
                ));
                return Err(crate::parser::Failed);
            }
        };
        let name = self.name("a type name")?.text;
        let mut ty = Type::new(name, kind);
        ty.description = description;
        if self.eat_name("implements") {
            self.eat('&');
            ty.interfaces.push(self.name("an interface")?.text);
            while self.eat('&') || self.names_an_interface() {
                ty.interfaces.push(self.name("an interface")?.text);
            }
        }
        self.directives()?;
        match kind {
            TypeKind::Scalar => {}
            TypeKind::Object | TypeKind::Interface => ty.fields = self.fields(source)?,
            TypeKind::Input => {
                if self.eat('{') {
                    ty.inputs = self.inputs('}', source)?;
                }
            }
            TypeKind::Union => {
                if self.eat('=') {
                    self.eat('|');
                    ty.possible.push(self.name("a type")?.text);
                    while self.eat('|') {
                        ty.possible.push(self.name("a type")?.text);
                    }
                }
            }
            TypeKind::Enum => ty.values = self.enum_values(source)?,
        }
        merge(schema, ty, extends);
        Ok(())
    }

    fn names_an_interface(&self) -> bool {
        self.peek()
            .is_some_and(|token| token.kind == crate::lexer::Kind::Name)
            && self.peek_after().is_some_and(|next| {
                next.is('{') || next.is('@') || next.kind == crate::lexer::Kind::Name
            })
    }

    fn roots(&mut self, schema: &mut Schema) -> Parsed<()> {
        self.directives()?;
        if !self.eat('{') {
            return Ok(());
        }
        (schema.query, schema.mutation, schema.subscription) = (None, None, None);
        while !self.eat('}') {
            let kind = self.name("\"query\", \"mutation\" or \"subscription\"")?;
            self.expect(':')?;
            let name = Some(self.name("a type")?.text);
            match kind.text.as_str() {
                "query" => schema.query = name,
                "mutation" => schema.mutation = name,
                _ => schema.subscription = name,
            }
        }
        Ok(())
    }

    fn directive_definition(&mut self) -> Parsed<()> {
        self.expect('@')?;
        self.name("a directive name")?;
        if self.eat('(') {
            self.inputs(')', "")?;
        }
        self.eat_name("repeatable");
        if !self.eat_name("on") {
            return self.fail("\"on\"");
        }
        self.eat('|');
        self.name("a place for the directive")?;
        while self.eat('|') {
            self.name("a place for the directive")?;
        }
        Ok(())
    }

    fn fields(&mut self, source: &str) -> Parsed<Vec<Field>> {
        let mut fields = Vec::new();
        if !self.eat('{') {
            return Ok(fields);
        }
        while !self.eat('}') {
            let description = self.description();
            let name = self.name("a field name or \"}\"")?.text;
            let args = if self.eat('(') {
                self.inputs(')', source)?
            } else {
                Vec::new()
            };
            self.expect(':')?;
            let ty = self.type_ref()?;
            fields.push(Field {
                name,
                description,
                args,
                ty,
                deprecated: self.deprecation(source)?,
            });
        }
        Ok(fields)
    }

    fn inputs(&mut self, close: char, source: &str) -> Parsed<Vec<InputValue>> {
        let mut inputs = Vec::new();
        while !self.eat(close) {
            let description = self.description();
            let name = self.name(&format!("a name or \"{close}\""))?.text;
            self.expect(':')?;
            let ty = self.type_ref()?;
            let default = if self.eat('=') {
                let value = self.value()?;
                Some(source.get(value.span).unwrap_or_default().to_owned())
            } else {
                None
            };
            self.directives()?;
            inputs.push(InputValue {
                name,
                description,
                ty,
                default,
            });
        }
        Ok(inputs)
    }

    fn enum_values(&mut self, source: &str) -> Parsed<Vec<EnumValue>> {
        let mut values = Vec::new();
        if !self.eat('{') {
            return Ok(values);
        }
        while !self.eat('}') {
            let description = self.description();
            let name = self.name("a value or \"}\"")?.text;
            values.push(EnumValue {
                name,
                description,
                deprecated: self.deprecation(source)?,
            });
        }
        Ok(values)
    }

    fn deprecation(&mut self, source: &str) -> Parsed<Option<String>> {
        let is_deprecated = self.is('@')
            && self
                .peek_after()
                .is_some_and(|token| token.is_name("deprecated"));
        let directives = self.directives()?;
        Ok(is_deprecated.then(|| reason_in(&directives, source)))
    }
}

fn reason_in(directives: &[Directive], source: &str) -> String {
    directives
        .iter()
        .flat_map(|directive| &directive.args)
        .find(|arg| arg.name.text == "reason")
        .and_then(|arg| match &arg.value {
            Value {
                kind: ValueKind::Text,
                span,
            } => source.get(span.clone()),
            _ => None,
        })
        .map(|text| {
            serde_json::from_str(text).unwrap_or_else(|_| text.trim_matches('"').to_owned())
        })
        .unwrap_or_default()
}

fn merge(schema: &mut Schema, ty: Type, extends: bool) {
    match schema.types.get_mut(&ty.name) {
        Some(existing) if extends || existing.kind == ty.kind => {
            existing.fields.extend(ty.fields);
            existing.inputs.extend(ty.inputs);
            existing.values.extend(ty.values);
            existing.possible.extend(ty.possible);
            existing.interfaces.extend(ty.interfaces);
            if existing.description.is_empty() {
                existing.description = ty.description;
            }
        }
        _ => {
            schema.types.insert(ty.name.clone(), ty);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RootKind;

    #[test]
    fn a_schema_file_reads_with_its_descriptions_defaults_and_extensions() {
        let schema = Schema::parse(
            r#"
            "The start" schema @link(url: "x") { query: Root }
            directive @link(url: String = "a") repeatable on SCHEMA | OBJECT
            """
            A pet
            """
            interface Pet & Node { name: String! }
            "#,
        );
        assert!(
            matches!(schema, Err(SchemaError::Sdl { line: 7, .. })),
            "{schema:?}"
        );
        let schema = Schema::parse(
            r#"
            schema { query: Root }
            """
            A pet
            """
            interface Pet { name: String! }
            type Dog implements Pet { name: String! old: Int @deprecated(reason: "Use \"age\"") }
            type Cat implements Pet { name: String! }
            union Any = | Dog | Cat
            enum Size { SMALL "Large" LARGE @deprecated }
            input Where { size: Size = SMALL, tags: [String!]! = ["a"] }
            scalar Date
            type Root { pets(where: Where = {tags: []}, "How many" first: Int!): [Pet!]! }
            extend type Root { any: Any }
            "#,
        )
        .unwrap();
        let root = schema.root(RootKind::Query).unwrap();
        let pets = root.field("pets").unwrap();
        assert_eq!(pets.ty.to_string(), "[Pet!]!");
        assert_eq!(pets.args[0].default.as_deref(), Some("{tags: []}"));
        assert_eq!(pets.args[1].description, "How many");
        assert!(root.field("any").is_some());
        assert_eq!(schema.get("Pet").unwrap().description, "A pet");
        assert_eq!(schema.get("Pet").unwrap().possible, ["Cat", "Dog"]);
        assert_eq!(schema.get("Any").unwrap().possible, ["Dog", "Cat"]);
        let dog = schema.get("Dog").unwrap();
        assert_eq!(
            dog.field("old").unwrap().deprecated.as_deref(),
            Some("Use \"age\"")
        );
        assert_eq!(
            schema.get("Size").unwrap().values[1].deprecated.as_deref(),
            Some("")
        );
    }

    #[test]
    fn a_mistake_is_reported_with_its_line() {
        let error = Schema::parse("type Query {\n  a: \n}").unwrap_err();
        assert_eq!(error.to_string(), "Line 3: Expected a type, found \"}\"");
        assert_eq!(
            Schema::parse("type A { a: Int }"),
            Err(SchemaError::NoQuery)
        );
        assert_eq!(Schema::parse("  "), Err(SchemaError::Empty));
    }
}
