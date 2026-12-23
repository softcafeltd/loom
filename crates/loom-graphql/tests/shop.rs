use loom_graphql::{
    Completions, Problem, RootKind, Schema, complete, field_text, operation, validate,
};

const SHOP: &str = r#"
"""Everything the shop offers"""
type Query {
  "One yarn by its number"
  yarn(id: ID!): Yarn
  yarns(filter: YarnFilter, first: Int = 10, sort: Sort): [Yarn!]!
  search(text: String!): [Found!]!
  node(id: ID!): Node
  version: String!
}
type Mutation {
  addYarn(input: NewYarn!, note: Note): Yarn!
  recolour(id: ID!, colours: [Colour!]!): Yarn
}
interface Node { id: ID! }
type Yarn implements Node {
  id: ID!
  name: String!
  weight: Float
  maker: Maker
  old: Int @deprecated(reason: "Use weight")
}
type Maker implements Node { id: ID! name: String! yarns(first: Int): [Yarn!]! }
type Colourist { nickname: String }
union Found = Yarn | Maker
enum Sort { NAME PRICE }
enum Colour { RED INDIGO }
scalar Note
input YarnFilter { colour: Colour, name: String, tags: [String!], nested: YarnFilter }
input NewYarn { name: String!, weight: Float, colour: Colour! = RED }
"#;

fn shop() -> Schema {
    Schema::parse(SHOP).unwrap()
}

fn problems(source: &str) -> Vec<String> {
    validate(source, Some(&shop()))
        .into_iter()
        .map(|Problem { span, message }| format!("{}: {message}", &source[span]))
        .collect()
}

fn completed(marked: &str) -> Completions {
    let cursor = marked.find('|').unwrap();
    complete(&marked.replace('|', ""), cursor, &shop())
}

fn labels(marked: &str) -> Vec<String> {
    let items = completed(marked).items;
    items.into_iter().map(|item| item.label).collect()
}

#[test]
fn correct_queries_have_no_problems() {
    for source in [
        "{ version }",
        "query Q($id: ID!, $n: Int) { yarn(id: $id) { ...Y maker { yarns(first: $n) { id } } } } fragment Y on Yarn { __typename name }",
        "{ search(text: \"a\") { __typename ... on Yarn { name } ... on Maker { id } } }",
        "{ node(id: 1) { id ... on Yarn { weight } } }",
        "{ yarns(filter: {colour: RED, tags: \"one\", nested: {name: null}}, sort: PRICE) { id } }",
        "mutation($new: NewYarn!) { addYarn(input: $new, note: {any: [1, \"x\"]}) { id } }",
        "mutation($name: String!, $c: [Colour!]!) { addYarn(input: {name: $name}) { id } recolour(id: \"1\", colours: $c) { id } }",
        "query($first: Int = 3) { yarns(first: $first) { id @include(if: true) } }",
        "{ __schema { types { name } } }",
    ] {
        assert_eq!(problems(source), Vec::<String>::new(), "{source}");
    }
}

#[test]
fn app_variables_are_taken_to_fit() {
    for source in [
        "{ yarn(id: {{id}}) { {{fields}} } }",
        "{ {{root}} { name } yarn({{args}}) { id } }",
        "query($x: {{type}}) { yarns(filter: {{filter}}, sort: {{sort}}, first: $x) { id } }",
        "{ yarns(filter: {name: {{name}}, tags: [{{tag}}]}) { ... on {{kind}} { a } ...{{part}} } }",
        "mutation { addYarn(input: { {{rest}} }) { id } }",
    ] {
        assert_eq!(problems(source), Vec::<String>::new(), "{source}");
    }
}

#[test]
fn each_mistake_is_named_at_its_place() {
    for (source, expected) in [
        (
            "{ versoin }",
            "versoin: Query has no field versoin. Did you mean version?",
        ),
        ("{ yarn { id } }", "yarn: yarn needs id: ID!"),
        (
            "{ yarn(id: 1) }",
            "yarn: yarn returns Yarn: choose its fields in { }",
        ),
        (
            "{ version { a } }",
            "version: version returns String, which has no fields to choose",
        ),
        (
            "{ yarn(id: 1, size: 2) { id } }",
            "size: yarn takes no argument size",
        ),
        ("{ yarn(id: true) { id } }", "true: ID! is needed here"),
        ("{ yarn(id: null) { id } }", "null: ID! is needed here"),
        (
            "{ yarns(sort: COLOUR) { id } }",
            "COLOUR: Sort is needed here",
        ),
        (
            "{ yarns(filter: {color: RED}) { id } }",
            "color: YarnFilter has no field color. Did you mean colour?",
        ),
        (
            "{ yarns(filter: 3) { id } }",
            "3: YarnFilter is needed here",
        ),
        ("{ yarns(first: [1]) { id } }", "[1]: Int is needed here"),
        (
            "mutation { addYarn(input: {}) { id } }",
            "{: NewYarn needs name: String!",
        ),
        (
            "{ yarn(id: $id) { id } }",
            "$id is not declared by the operation",
        ),
        ("query($id: ID!) { version }", "id: $id is never used"),
        (
            "query($id: ID) { yarn(id: $id) { id } }",
            "id: $id is ID, but ID! is needed here",
        ),
        (
            "query($id: Yarn) { yarn(id: $id) { id } }",
            "Yarn: Yarn is an object type and can't be sent as a variable",
        ),
        (
            "query($id: Id!) { yarn(id: $id) { id } }",
            "Id!: There is no type Id. Did you mean ID?",
        ),
        (
            "{ yarn(id: 1) { ...Missing } }",
            "Missing: There is no fragment Missing",
        ),
        (
            "{ yarn(id: 1) { ... on Maker { id } } }",
            "Maker: Yarn is never a Maker",
        ),
        (
            "{ search(text: \"\") { ... on Colourist { nickname } } }",
            "Colourist: Found is never a Colourist",
        ),
        (
            "fragment A on Sort { id } { version }",
            "Sort: Sort is an enum and has no fields",
        ),
        (
            "subscription { a }",
            "subscription: This API has no subscription",
        ),
    ] {
        let found = problems(source);
        assert!(
            found.iter().any(|problem| problem.ends_with(expected)),
            "{source}\n  expected {expected}\n  found {found:?}"
        );
    }
}

#[test]
fn fragments_that_use_each_other_end() {
    let source = "query($id: ID!) { yarn(id: 1) { ...A } } fragment A on Yarn { ...B } fragment B on Yarn { ...A maker { yarns(first: $id) { id } } }";
    assert_eq!(problems(source), ["id: $id is ID!, but Int is needed here"]);
}

#[test]
fn without_a_schema_only_syntax_is_checked() {
    assert_eq!(validate("{ anything(at: all) }", None), []);
    assert_eq!(validate("{ a", None).len(), 1);
}

#[test]
fn fields_are_offered_for_the_type_around_the_cursor() {
    assert_eq!(labels("{ | }")[..3], ["yarn", "yarns", "search"]);
    assert_eq!(labels("{ ver| }"), ["version"]);
    assert_eq!(labels("query { yarn(id: 1) { maker { n| } } }")[0], "name");
    assert_eq!(labels("{ me: yarn(id: 1) { we|"), ["weight"]);
    assert_eq!(labels("{ yarn(id: 1) { id } ve|"), ["version"]);
    assert_eq!(labels("mutation { |")[..2], ["addYarn", "recolour"]);
    assert_eq!(labels("{ node(id: 1) { ... on Yarn { wei|"), ["weight"]);
    assert_eq!(labels("fragment F on Maker { ya|"), ["yarns"]);
    assert!(completed("{ yarn(id: 1) { ol| } }").items[0].is_deprecated);
}

#[test]
fn a_choice_replaces_the_whole_word_under_the_cursor() {
    assert_eq!(completed("{ ver|si }").replace, 2..7);
    assert_eq!(completed("{ | }").replace, 2..2);
}

#[test]
fn arguments_values_variables_and_types_are_offered_in_their_places() {
    assert_eq!(labels("{ yarns(|"), ["filter", "first", "sort"]);
    assert_eq!(labels("{ yarns(first: 1, |)"), ["filter", "sort"]);
    assert_eq!(labels("{ yarns(sort: |"), ["NAME", "PRICE"]);
    assert_eq!(labels("query($n: Int) { yarns(first: |"), ["$n"]);
    assert_eq!(labels("query($n: Int) { yarns(first: $|"), ["n"]);
    assert_eq!(labels("{ yarns(filter: {co|"), ["colour"]);
    assert_eq!(
        labels("{ yarns(filter: {nested: {colour: |"),
        ["RED", "INDIGO"]
    );
    assert_eq!(
        labels("mutation { recolour(id: 1, colours: [RED, |"),
        ["RED", "INDIGO"]
    );
    assert_eq!(labels("query($f: YarnF|"), ["YarnFilter"]);
    assert_eq!(
        labels("{ search(text: 1) { ... on |"),
        ["Maker", "Node", "Yarn", "Found"]
            .map(String::from)
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>()
    );
    assert_eq!(
        labels("{ yarn(id: 1) { ...| } } fragment Y on Yarn { id }"),
        ["Y", "on"]
    );
    assert_eq!(labels("|"), ["query", "mutation", "fragment"]);
    assert_eq!(labels("{ yarn(id: 1) @|"), ["include", "skip"]);
}

#[test]
fn nothing_is_offered_inside_text_comments_and_app_variables() {
    for marked in [
        "{ search(text: \"ya|",
        "{ # ve|",
        "{ {{ve|",
        "{ yarn(id: {{x}}|",
    ] {
        assert_eq!(labels(marked), Vec::<String>::new(), "{marked}");
    }
}

#[test]
fn an_offered_operation_is_correct_and_has_its_variables() {
    let schema = shop();
    for kind in [RootKind::Query, RootKind::Mutation] {
        for field in &schema.root(kind).unwrap().fields {
            let ready = operation(&schema, kind, field);
            assert_eq!(validate(&ready.text, Some(&schema)), [], "{}", ready.text);
        }
    }
    let yarn = schema.root(RootKind::Query).unwrap().field("yarn").unwrap();
    let ready = operation(&schema, RootKind::Query, yarn);
    assert_eq!(
        ready.text,
        "query Yarn($id: ID!) {\n  yarn(id: $id) {\n    id\n    name\n    weight\n  }\n}"
    );
    assert_eq!(ready.variables.to_string(), "{\"id\":\"\"}");
    assert_eq!(
        field_text(&schema, yarn, 1),
        "yarn(id: \"\") {\n    id\n    name\n    weight\n  }"
    );
}
