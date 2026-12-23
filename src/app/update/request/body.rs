use crate::app::update::graphql::follow_typing;
use crate::domain::request::{BodyType, FormField, FormFieldType};
use crate::jobs::JobKind;
use crate::message::{Message, RequestMsg, RequestTab};
use crate::state::tabs::{RequestTabState, body_syntax, editor_message_edits_content};
use iced::Task;

pub(super) fn body_edited(
    tab: &mut RequestTabState,
    msg: &iced_code_editor::Message,
) -> Task<Message> {
    let content_changed = editor_message_edits_content(msg);
    if content_changed {
        tab.modified = true;
        // A format still running would overwrite what was just typed.
        tab.jobs.cancel(JobKind::Format);
    }
    let task = tab.body_editor.update(msg);
    if content_changed {
        follow_body_syntax(tab);
    }
    follow_typing(tab, msg, content_changed);
    task.map(|m| Message::Request(RequestMsg::BodyEdited(m)))
}

/// Keeps the editor's language in step with what the buffer now holds: JSON
/// pasted into a body created as plain text is highlighted as JSON.
///
/// Only the first and last non-space characters decide this, so the editor is
/// asked for those rather than for `content()` (a full buffer copy) on every
/// keystroke. GraphQL is excluded: its queries are brace-delimited too, and
/// tokenizing them as JSON paints the whole buffer as malformed.
fn follow_body_syntax(tab: &mut RequestTabState) {
    let looks_json =
        tab.body_editor.looks_structural() && !matches!(tab.body_type, BodyType::GraphQL);
    let syntax = if body_syntax(&tab.body_type) == "json" || looks_json {
        "json"
    } else {
        "txt"
    };
    tab.body_editor.set_syntax(syntax);
}

pub(super) fn graphql_variables_edited(
    tab: &mut RequestTabState,
    msg: &iced_code_editor::Message,
) -> Task<Message> {
    tab.modified |= editor_message_edits_content(msg);
    // Always JSON, never sniffed: this pane only ever holds variables.
    tab.graphql_variables_editor.set_syntax("json");
    tab.graphql_variables_editor
        .update(msg)
        .map(|m| Message::Request(RequestMsg::GraphQLVariablesEdited(m)))
}

pub(super) fn pre_request_script_edited(
    tab: &mut RequestTabState,
    msg: &iced_code_editor::Message,
) -> Task<Message> {
    tab.modified |= editor_message_edits_content(msg);
    tab.pre_request_editor
        .update(msg)
        .map(|m| Message::Request(RequestMsg::PreRequestScriptEdited(m)))
}

pub(super) fn test_script_edited(
    tab: &mut RequestTabState,
    msg: &iced_code_editor::Message,
) -> Task<Message> {
    tab.modified |= editor_message_edits_content(msg);
    tab.test_editor
        .update(msg)
        .map(|m| Message::Request(RequestMsg::TestScriptEdited(m)))
}

/// The editor's syntax is fixed at construction, so switching the type
/// changes the language of an existing buffer here.
pub(super) fn body_type_changed(tab: &mut RequestTabState, chosen: BodyType) {
    if tab.body_type != chosen {
        tab.body_type = chosen;
        tab.body_editor.set_syntax(body_syntax(&tab.body_type));
        tab.modified = true;
    }
}

pub(super) fn toggle_body_indent_style(tab: &mut RequestTabState) {
    tab.body_indent_tabs = !tab.body_indent_tabs;
    let style = if tab.body_indent_tabs {
        iced_code_editor::IndentStyle::Tab
    } else {
        iced_code_editor::IndentStyle::Spaces(4)
    };
    tab.body_editor.set_indent_style(style);
}

pub(super) fn add_form_field(tab: &mut RequestTabState) {
    tab.form_fields.push(FormField {
        id: uuid::Uuid::new_v4().to_string(),
        key: String::new(),
        value: String::new(),
        field_type: FormFieldType::Text,
        enabled: true,
        file_name: None,
        file_data: None,
        mime_type: None,
        description: String::new(),
    });
    tab.modified = true;
}

pub(super) fn remove_form_field(tab: &mut RequestTabState, index: usize) {
    if index < tab.form_fields.len() {
        let id = tab.form_fields[index].id.clone();
        tab.drop_form_expand(&id);
        tab.form_fields.remove(index);
        tab.modified = true;
    }
}

pub(super) fn toggle_form_field_type(tab: &mut RequestTabState, index: usize) {
    if let Some(field) = tab.form_fields.get_mut(index) {
        field.field_type = match field.field_type {
            FormFieldType::Text => FormFieldType::File,
            FormFieldType::File => FormFieldType::Text,
        };
        tab.modified = true;
    }
}

/// Ctrl+/ comments the lines of the code editor being typed in, and only
/// that one: with the focus anywhere else, the URL bar included, it does
/// nothing.
pub(super) fn toggle_comments(tab: &mut RequestTabState) -> Task<Message> {
    fn toggle(editor: &mut iced_code_editor::CodeEditor) -> Task<iced_code_editor::Message> {
        let toggled = toggle_js_comments(&editor.content());
        let _ = editor.update(&iced_code_editor::Message::SelectAll);
        editor.update(&iced_code_editor::Message::Paste(toggled))
    }
    match tab.active_request_tab {
        RequestTab::Body if tab.body_editor.has_keyboard_focus() => {
            tab.modified = true;
            let toggled = toggle_js_comments(&tab.body_editor.content());
            tab.replace_body_text(toggled)
                .map(|m| Message::Request(RequestMsg::BodyEdited(m)))
        }
        RequestTab::Scripts if tab.test_editor.has_keyboard_focus() => {
            tab.modified = true;
            toggle(&mut tab.test_editor).map(|m| Message::Request(RequestMsg::TestScriptEdited(m)))
        }
        RequestTab::Scripts if tab.pre_request_editor.has_keyboard_focus() => {
            tab.modified = true;
            toggle(&mut tab.pre_request_editor)
                .map(|m| Message::Request(RequestMsg::PreRequestScriptEdited(m)))
        }
        _ => Task::none(),
    }
}

/// Toggle `// ` comments on every non-empty line. If ALL non-empty lines already
/// start with `//` they are removed; otherwise `// ` is prepended to each.
fn toggle_js_comments(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let all_commented = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .all(|l| l.trim_start().starts_with("//"));
    lines
        .iter()
        .map(|l| {
            if l.trim().is_empty() {
                l.to_string()
            } else if all_commented {
                let trimmed = l.trim_start();
                let without = trimmed
                    .strip_prefix("// ")
                    .or_else(|| trimmed.strip_prefix("//"))
                    .unwrap_or(trimmed);
                let leading = &l[..l.len() - trimmed.len()];
                format!("{leading}{without}")
            } else {
                format!("// {l}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod format_race_tests {
    use super::*;
    use crate::app::update::request::handle;

    use crate::message::{AppMsg, FormatTarget};
    use crate::test_support::TempDir;

    #[test]
    fn typing_after_format_drops_the_formatted_body() {
        let dir = TempDir::new("format-race");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state.tabs.active_tab_mut().body_editor =
            crate::state::tabs::make_code_editor("{\"a\":1}", "json");
        let tab_id = state.tabs.active_tab().id.clone();
        let _ = handle(&mut state, RequestMsg::FormatBody);
        let _ = handle(
            &mut state,
            RequestMsg::BodyEdited(iced_code_editor::Message::Paste("x".to_owned())),
        );
        let typed = state.tabs.active_tab().body_editor.content();
        let formatted = AppMsg::Formatted {
            generation: 1,
            tab_id,
            target: FormatTarget::RequestBody,
            text: "{\n  \"a\": 1\n}".to_owned(),
        };
        let _ = crate::app::update::update(&mut state, Message::App(formatted));
        assert_eq!(
            state.tabs.active_tab().body_editor.content(),
            typed,
            "the edit wins"
        );
    }

    /// A command pasted, or an import undone, while Format runs replaces the
    /// body the format started from: the late result must not land on the
    /// new one.
    #[test]
    fn a_body_replaced_while_formatting_keeps_its_new_text() {
        let dir = TempDir::new("format-race-import");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        let tab_id = state.tabs.active_tab().id.clone();
        let formatted = |generation| {
            Message::App(AppMsg::Formatted {
                generation,
                tab_id: tab_id.clone(),
                target: FormatTarget::RequestBody,
                text: "{\n  \"old\": 1\n}".to_owned(),
            })
        };
        state.tabs.active_tab_mut().body_editor =
            crate::state::tabs::make_code_editor("{\"old\":1}", "json");

        let _ = handle(&mut state, RequestMsg::FormatBody);
        let _ = handle(
            &mut state,
            RequestMsg::ImportCurl("curl https://x.io -d '{\"new\":2}'".into()),
        );
        let _ = crate::app::update::update(&mut state, formatted(1));
        assert_eq!(
            state.tabs.active_tab().body_editor.content(),
            "{\"new\":2}",
            "an import"
        );

        let _ = handle(&mut state, RequestMsg::FormatBody);
        let _ = handle(&mut state, RequestMsg::Undo);
        let _ = crate::app::update::update(&mut state, formatted(3));
        assert_eq!(
            state.tabs.active_tab().body_editor.content(),
            "{\"old\":1}",
            "an undo"
        );
    }
}
