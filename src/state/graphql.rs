//! What the GraphQL editor knows about the endpoint it queries.

use std::ops::Range;
use std::sync::Arc;

use iced_code_editor::Mark;
use loom_core::leaks::Leak;
use loom_graphql::{Completions, Problem, RootKind, Schema, TypeKind};

use crate::domain::request::BodyType;
use crate::state::tabs::RequestTabState;
use crate::ui::theme::Palette;

/// Queries longer than this are not checked while they are typed.
const MAX_CHECKED_BYTES: usize = 256 * 1024;
const MAX_FOUND: usize = 200;

/// The endpoint a schema belongs to, as it is typed: variables keep their
/// names, and the query and any sign-in in the address are left out.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct SchemaKey {
    pub collection_id: Option<String>,
    pub endpoint: String,
}

impl SchemaKey {
    fn of(tab: &RequestTabState) -> Self {
        Self {
            collection_id: tab.saved_as.as_ref().map(|(id, _)| id.clone()),
            endpoint: endpoint_of(&tab.url),
        }
    }
}

fn endpoint_of(url: &str) -> String {
    let url = url.trim();
    let end = url.find(['?', '#']).unwrap_or(url.len());
    let address = &url[..end];
    let Some((scheme, rest)) = address.split_once("://") else {
        return address.to_owned();
    };
    let host_end = rest.find('/').unwrap_or(rest.len());
    match rest[..host_end].rfind('@') {
        Some(at) => format!("{scheme}://{}", &rest[at + 1..]),
        None => address.to_owned(),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct LoadedSchema {
    pub schema: Schema,
    /// Seconds since 1970.
    pub fetched_at: i64,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) enum SchemaStatus {
    #[default]
    Idle,
    Loading,
    HeldBack(Vec<Leak>),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Found {
    Type(String),
    Field { owner: String, name: String },
}

#[derive(Debug, Default)]
pub(crate) struct Search {
    pub text: String,
    pub found: Vec<Found>,
    pub is_cut: bool,
}

#[derive(Debug)]
pub(crate) struct Suggestions {
    pub list: Completions,
    pub selected: usize,
}

#[derive(Default)]
pub(crate) struct GraphqlPanel {
    pub is_explorer_open: bool,
    pub key: Option<SchemaKey>,
    pub status: SchemaStatus,
    pub loaded: Option<Arc<LoadedSchema>>,
    /// Leaks answered with "Fetch anyway".
    pub accepted_leaks: Vec<Leak>,
    pub search: Search,
    /// The types opened one from another, the shown one last.
    pub trail: Vec<String>,
    pub problems: Vec<Problem>,
    pub suggestions: Option<Suggestions>,
}

impl GraphqlPanel {
    pub(crate) fn schema(&self) -> Option<&Schema> {
        self.loaded.as_ref().map(|loaded| &loaded.schema)
    }

    pub(crate) fn show_schema(&mut self, loaded: Option<Arc<LoadedSchema>>) {
        self.loaded = loaded;
        let schema = self.loaded.as_ref().map(|loaded| &loaded.schema);
        self.trail
            .retain(|name| schema.is_some_and(|schema| schema.get(name).is_some()));
        self.suggestions = None;
        self.search_for(self.search.text.clone());
    }

    pub(crate) fn search_for(&mut self, text: String) {
        let mut found = self
            .schema()
            .map(|schema| find(schema, text.trim()))
            .unwrap_or_default();
        let is_cut = found.len() > MAX_FOUND;
        found.truncate(MAX_FOUND);
        self.search = Search {
            text,
            found,
            is_cut,
        };
    }

    pub(crate) fn move_suggestion(&mut self, by: isize) {
        if let Some(suggestions) = &mut self.suggestions {
            let count = suggestions.list.items.len();
            let moved = suggestions.selected.cast_signed() + by;
            suggestions.selected = moved.rem_euclid(count.max(1).cast_signed()).cast_unsigned();
        }
    }
}

/// The types and fields with `text` in their name, whole names and types
/// first. One more than is shown, so the caller can tell there are others.
fn find(schema: &Schema, text: &str) -> Vec<Found> {
    if text.is_empty() {
        return Vec::new();
    }
    let wanted = text.to_lowercase();
    let mut matches: Vec<(bool, bool, Found)> = Vec::new();
    for ty in schema.types().filter(|ty| !ty.name.starts_with("__")) {
        let name = ty.name.to_lowercase();
        if name.contains(&wanted) {
            matches.push((name != wanted, false, Found::Type(ty.name.clone())));
        }
        for field in &ty.fields {
            let name = field.name.to_lowercase();
            if name.contains(&wanted) {
                let found = Found::Field {
                    owner: ty.name.clone(),
                    name: field.name.clone(),
                };
                matches.push((name != wanted, true, found));
            }
        }
    }
    matches.sort_by_key(|(is_partial, is_field, _)| (*is_partial, *is_field));
    matches
        .into_iter()
        .map(|(_, _, found)| found)
        .take(MAX_FOUND + 1)
        .collect()
}

/// The root a type is, when it is one.
pub(crate) fn root_kind(schema: &Schema, type_name: &str) -> Option<RootKind> {
    RootKind::ALL
        .into_iter()
        .find(|kind| schema.root(*kind).is_some_and(|ty| ty.name == type_name))
}

pub(crate) fn can_ask_for_fields(kind: TypeKind) -> bool {
    matches!(kind, TypeKind::Object | TypeKind::Interface)
}

/// The line and column, in characters, of byte `at` in `text`.
pub(crate) fn position_at(text: &str, at: usize) -> (usize, usize) {
    let before = text.get(..at).unwrap_or(text);
    let line_start = before.rfind('\n').map_or(0, |newline| newline + 1);
    (
        before.matches('\n').count(),
        before[line_start..].chars().count(),
    )
}

/// The byte in `text` at a line and column in characters.
pub(crate) fn offset_at(text: &str, (line, column): (usize, usize)) -> usize {
    let mut start = 0;
    for (index, content) in text.split('\n').enumerate() {
        if index == line {
            let within = content
                .char_indices()
                .nth(column)
                .map_or(content.len(), |(at, _)| at);
            return start + within;
        }
        start += content.len() + 1;
    }
    text.len()
}

fn marks(text: &str, problems: &[Problem]) -> Vec<Mark> {
    let color = Palette::error();
    problems
        .iter()
        .flat_map(|problem| lines_of(text, &problem.span))
        .map(|(line, start_col, end_col)| Mark {
            line,
            start_col,
            end_col,
            color,
        })
        .collect()
}

fn lines_of(text: &str, span: &Range<usize>) -> Vec<(usize, usize, usize)> {
    let (first, start_col) = position_at(text, span.start);
    let (last, end_col) = position_at(text, span.end);
    (first..=last)
        .map(|line| {
            let from = if line == first { start_col } else { 0 };
            let to = if line == last { end_col } else { usize::MAX };
            (line, from, to)
        })
        .collect()
}

impl RequestTabState {
    pub(crate) fn edits_graphql(&self) -> bool {
        self.body_type == BodyType::GraphQL && self.protocol.is_http()
    }

    /// The endpoint in use, when the tab moved to another one.
    pub(crate) fn new_schema_key(&self) -> Option<SchemaKey> {
        let key = SchemaKey::of(self);
        (self.graphql.key.as_ref() != Some(&key)).then_some(key)
    }

    pub(crate) fn check_query(&mut self) {
        let text = self.body_editor.content();
        let is_checked =
            self.edits_graphql() && !text.trim().is_empty() && text.len() <= MAX_CHECKED_BYTES;
        self.graphql.problems = if is_checked {
            loom_graphql::validate(&text, self.graphql.schema())
        } else {
            Vec::new()
        };
        self.body_editor
            .set_marks(marks(&text, &self.graphql.problems));
    }

    /// Offers what fits at the cursor. Without `is_asked_for` nothing is
    /// offered for a name that is already whole.
    pub(crate) fn suggest(&mut self, is_asked_for: bool) {
        self.graphql.suggestions = None;
        let Some(loaded) = self.graphql.loaded.clone() else {
            return;
        };
        let text = self.body_editor.content();
        if text.len() > MAX_CHECKED_BYTES {
            return;
        }
        let cursor = offset_at(&text, self.body_editor.cursor_position());
        let list = loom_graphql::complete(&text, cursor, &loaded.schema);
        let typed = text.get(list.replace.clone()).unwrap_or_default();
        let is_whole = matches!(list.items.as_slice(), [only] if only.label == typed);
        if list.items.is_empty() || (is_whole && !is_asked_for) {
            return;
        }
        self.graphql.suggestions = Some(Suggestions { list, selected: 0 });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOP: &str = "type Query { user(id: ID!): User users: [User] } \
                        type User { id: ID! name: String } type UserGroup { user: User }";

    #[test]
    fn an_endpoint_keeps_variables_and_drops_secrets_in_the_address() {
        for (url, endpoint) in [
            (" {{base}}/graphql ", "{{base}}/graphql"),
            (
                "https://api.test/graphql?key=s3cret#x",
                "https://api.test/graphql",
            ),
            (
                "https://ada:s3cret@api.test/graphql",
                "https://api.test/graphql",
            ),
            ("https://api.test/a@b", "https://api.test/a@b"),
            ("", ""),
        ] {
            assert_eq!(endpoint_of(url), endpoint, "{url}");
        }
    }

    #[test]
    fn positions_and_bytes_convert_both_ways() {
        let text = "query {\n  naïve\r\n}";
        for (at, position) in [(0, (0, 0)), (8, (1, 0)), (14, (1, 5)), (text.len(), (2, 1))] {
            assert_eq!(position_at(text, at), position);
            assert_eq!(offset_at(text, position), at);
        }
        assert_eq!(offset_at(text, (9, 0)), text.len(), "past the last line");
        assert_eq!(offset_at(text, (0, 99)), 7, "past the end of a line");
    }

    #[test]
    fn a_search_puts_whole_names_first_and_types_before_fields() {
        let schema = Schema::parse(SHOP).unwrap();
        let field = |owner: &str, name: &str| Found::Field {
            owner: owner.to_owned(),
            name: name.to_owned(),
        };
        assert_eq!(
            find(&schema, "user"),
            [
                Found::Type("User".to_owned()),
                field("Query", "user"),
                field("UserGroup", "user"),
                Found::Type("UserGroup".to_owned()),
                field("Query", "users"),
            ]
        );
        assert!(find(&schema, "").is_empty());
    }

    #[test]
    fn a_problem_over_two_lines_is_marked_on_both() {
        assert_eq!(lines_of("ab\ncd", &(1..4)), [(0, 1, usize::MAX), (1, 0, 1)]);
    }
}
