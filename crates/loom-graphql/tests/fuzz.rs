#[path = "../../loom-formats/tests/fuzz_support/mod.rs"]
mod fuzz_support;

use fuzz_support::{Rng, assert_linear, cases, fuzz, size};
use loom_graphql::{Schema, complete, field_text, validate};

const SDL: &str = r#"
"""About""" schema { query: Q } directive @d(a: Int = 1) repeatable on FIELD | OBJECT
interface N { id: ID! } type A implements N & N @d { id: ID! b(x: I = {k: [1]}, y: E!): [A!]! @deprecated(reason: "no") }
union U = | A enum E { X "y" Y } input I { k: [Int], i: I } scalar S type Q { a: A u: U n(id: ID!): N s: S } extend type Q { e: E }
"#;
const QUERY: &str = "query Q($id: ID! = 1, $e: [E!]) @include(if: true) { a { ...F b(y: X, x: {k: [1, 2.5e3], i: {{i}}}) { id } } n(id: $id) { ... on A { id } ... { id } } u { __typename } } fragment F on A { id } # end";
const INTROSPECTION: &str = r#"{"data": {"__schema": {"queryType": {"name": "Q"}, "types": [{"kind": "OBJECT", "name": "Q", "fields": [{"name": "a", "args": [], "type": {"kind": "NON_NULL", "ofType": {"kind": "LIST", "ofType": {"kind": "OBJECT", "name": "Q"}}}}]}]}}}"#;
const MARKS: &[char] = &[
    '{', '}', '(', ')', '[', ']', ':', '$', '@', '!', '|', '=', '&', '"', '.', '#', '\n', ' ', 'a',
    'q', '1', '-', '\\', 'é',
];

fn noise(rng: &mut Rng, base: &str) -> String {
    match rng.below(4) {
        0 => rng.text(200),
        1 => rng.text_from(MARKS, 200),
        _ => rng.mutate(base),
    }
}

fn use_everything(schema: &Schema) {
    for ty in schema.types() {
        for field in &ty.fields {
            field_text(schema, field, 1);
        }
    }
}

#[test]
fn schemas_never_panic() {
    fuzz(
        0x1,
        cases(6_000),
        |rng| {
            let base = *rng.pick(&[SDL, INTROSPECTION]);
            noise(rng, base)
        },
        |text| {
            if let Ok(schema) = Schema::parse(text) {
                use_everything(&schema);
                validate(QUERY, Some(&schema));
                complete(QUERY, QUERY.len() / 2, &schema);
            }
        },
    );
}

#[test]
fn queries_never_panic_and_problems_lie_inside_the_text() {
    let schema = Schema::parse(SDL).unwrap();
    let known = validate(QUERY, Some(&schema));
    assert_eq!(known.len(), 2, "{known:?}");
    fuzz(
        0x2,
        cases(6_000),
        |rng| noise(rng, QUERY),
        |text| {
            for problem in validate(text, Some(&schema)) {
                assert!(text.get(problem.span.clone()).is_some(), "{problem:?}");
            }
        },
    );
}

#[test]
fn completion_never_panics_at_any_place() {
    let schema = Schema::parse(SDL).unwrap();
    fuzz(
        0x3,
        cases(400),
        |rng| noise(rng, QUERY).chars().take(120).collect(),
        |text| {
            for cursor in 0..=text.len() + 1 {
                let offered = complete(text, cursor, &schema);
                assert!(text.get(offered.replace).is_some());
            }
        },
    );
}

#[test]
fn long_texts_take_time_in_proportion() {
    let schema = Schema::parse(SDL).unwrap();
    let n = size(5_000, 50_000);
    let fields = |n: usize| format!("{{ {} }}", "a { id } ".repeat(n));
    let unclosed = |n: usize| "{{ \"\"\" ".repeat(n);
    for (label, make) in [
        ("fields", &fields as &dyn Fn(usize) -> String),
        ("unclosed", &unclosed),
    ] {
        assert_linear(label, n, make, None, |text| {
            validate(text, Some(&schema));
            complete(text, text.len(), &schema);
        });
    }
}
