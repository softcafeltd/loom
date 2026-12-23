use iced::Task;
use iced_code_editor::Message as EditorMessage;
use loom_graphql::{CompletionKind, field_text, operation};

use crate::app::AppState;
use crate::message::{GraphqlMsg, Message, RequestMsg};
use crate::state::graphql::{offset_at, position_at, root_kind};
use crate::state::tabs::RequestTabState;

const INDENT: &str = "  ";

/// Opens, narrows or closes the suggestions after `msg` went to the editor.
pub(in crate::app::update) fn follow_typing(
    tab: &mut RequestTabState,
    msg: &EditorMessage,
    is_edit: bool,
) {
    if !tab.edits_graphql() {
        return;
    }
    match msg {
        EditorMessage::CharacterInput(typed) if starts_a_name(*typed) => tab.suggest(false),
        EditorMessage::ImeCommit(_) => tab.suggest(false),
        EditorMessage::Backspace if tab.graphql.suggestions.is_some() => tab.suggest(false),
        EditorMessage::MouseClick(_)
        | EditorMessage::ArrowKey(..)
        | EditorMessage::Home(_)
        | EditorMessage::End(_)
        | EditorMessage::CtrlHome
        | EditorMessage::CtrlEnd
        | EditorMessage::PageUp
        | EditorMessage::PageDown
        | EditorMessage::CanvasFocusLost
        | EditorMessage::Scrolled(_) => tab.graphql.suggestions = None,
        _ if is_edit => tab.graphql.suggestions = None,
        _ => {}
    }
}

fn starts_a_name(typed: char) -> bool {
    typed.is_ascii_alphanumeric() || matches!(typed, '_' | '$' | '@' | '(')
}

fn as_body_edit(msg: EditorMessage) -> Message {
    Message::Request(RequestMsg::BodyEdited(msg))
}

/// Puts suggestion `index`, or the selected one, in place of what was typed.
pub(super) fn choose(tab: &mut RequestTabState, index: Option<usize>) -> Task<Message> {
    let Some(suggestions) = tab.graphql.suggestions.take() else {
        return Task::none();
    };
    let index = index.unwrap_or(suggestions.selected);
    let Some(chosen) = suggestions.list.items.get(index) else {
        return Task::none();
    };
    let mut insert = chosen.label.clone();
    if chosen.kind == CompletionKind::Argument {
        insert.push_str(": ");
    }
    let text = tab.body_editor.content();
    let replace = suggestions.list.replace;
    tab.modified = true;
    tab.body_editor
        .replace_range(
            position_at(&text, replace.start),
            position_at(&text, replace.end),
            &insert,
        )
        .map(as_body_edit)
}

pub(super) fn go_to_problem(tab: &mut RequestTabState, index: usize) -> Task<Message> {
    let Some(problem) = tab.graphql.problems.get(index) else {
        return Task::none();
    };
    let (line, column) = position_at(&tab.body_editor.content(), problem.span.start);
    tab.body_editor.request_focus();
    tab.body_editor
        .update(&EditorMessage::GotoPosition(line, column))
        .map(as_body_edit)
}

/// Adds the field `name` of `owner` at the cursor, or as a whole operation
/// when nothing is written yet.
pub(super) fn insert_field(state: &mut AppState, owner: &str, name: &str) -> Task<Message> {
    let tab = state.tabs.active_tab_mut();
    let Some(loaded) = tab.graphql.loaded.clone() else {
        return Task::none();
    };
    let schema = &loaded.schema;
    let Some(field) = schema.get(owner).and_then(|ty| ty.field(name)) else {
        return Task::none();
    };
    let text = tab.body_editor.content();
    if text.trim().is_empty() {
        let Some(kind) = root_kind(schema, owner) else {
            state.status_message = Some(format!(
                "Start with a field of the query itself, then add {name} inside it."
            ));
            return Task::none();
        };
        let whole = operation(schema, kind, field);
        tab.modified = true;
        return Task::batch([
            fill_variables(tab, &whole.variables),
            replace_all(tab, whole.text),
        ]);
    }
    let cursor = tab.body_editor.cursor_position();
    let at = offset_at(&text, cursor);
    if !is_in_a_selection(&text[..at]) {
        state.status_message = Some(format!(
            "Put the cursor between the braces where {name} goes, or clear the query to start a new one."
        ));
        return Task::none();
    }
    let place = Place::at(&text, at);
    let insert = place.wrap(&field_text(schema, field, place.depth));
    tab.modified = true;
    tab.body_editor
        .replace_range(cursor, cursor, &insert)
        .map(as_body_edit)
}

fn replace_all(tab: &mut RequestTabState, text: String) -> Task<Message> {
    let _ = tab.body_editor.update(&EditorMessage::SelectAll);
    tab.body_editor
        .update(&EditorMessage::Paste(text))
        .map(as_body_edit)
}

fn fill_variables(tab: &mut RequestTabState, variables: &serde_json::Value) -> Task<Message> {
    let is_empty = |text: &str| matches!(text.trim(), "" | "{}");
    let text = serde_json::to_string_pretty(variables).unwrap_or_default();
    if is_empty(&text) || !is_empty(&tab.graphql_variables_editor.content()) {
        return Task::none();
    }
    let editor = &mut tab.graphql_variables_editor;
    let _ = editor.update(&EditorMessage::SelectAll);
    editor
        .update(&EditorMessage::Paste(text))
        .map(|msg| Message::Request(RequestMsg::GraphQLVariablesEdited(msg)))
}

fn is_in_a_selection(before: &str) -> bool {
    before.matches('{').count() > before.matches('}').count()
}

/// Where on its line a field is added.
struct Place {
    depth: usize,
    needs_line_before: bool,
    needs_line_after: bool,
}

impl Place {
    fn at(text: &str, at: usize) -> Self {
        let (before, after) = text.split_at(at);
        let line = before.rsplit('\n').next().unwrap_or_default();
        let spaces = line.len() - line.trim_start().len();
        let level = spaces / INDENT.len();
        let opens = line.trim_end().ends_with('{');
        Self {
            depth: if opens { level + 1 } else { level },
            needs_line_before: !line.trim().is_empty(),
            needs_line_after: !after
                .split('\n')
                .next()
                .unwrap_or_default()
                .trim()
                .is_empty(),
        }
    }

    fn wrap(&self, field: &str) -> String {
        let mut text = String::new();
        if self.needs_line_before {
            text.push('\n');
            text.push_str(&INDENT.repeat(self.depth));
        }
        text.push_str(field);
        if self.needs_line_after {
            text.push('\n');
            text.push_str(&INDENT.repeat(self.depth.saturating_sub(1)));
        }
        text
    }
}

/// The message a key stands for while the query is edited.
pub(crate) fn asks_for_suggestions(
    key: &iced::keyboard::Key,
    modifiers: iced::keyboard::Modifiers,
) -> Option<Message> {
    use iced::keyboard::{Key, key::Named};
    let is_space = matches!(key.as_ref(), Key::Named(Named::Space) | Key::Character(" "));
    (is_space && modifiers.control()).then_some(Message::Graphql(GraphqlMsg::SuggestionsAsked))
}
