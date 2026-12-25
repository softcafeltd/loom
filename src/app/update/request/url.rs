use super::handle;
use crate::app::AppState;
use crate::consts::URL_GUARD_LEN;
use crate::domain::request::{sync_params_from_url, sync_url_from_params};
use crate::message::{Message, RequestMsg};
use crate::services::import::{PastedCommand, classify_pasted_command};
use crate::state::tabs::RequestTabState;
use iced::Task;
use iced::widget::text_editor::{Action as UrlAction, Edit as UrlEdit};
use std::sync::Arc;

/// Rewrites the URL's query from the params table after a table edit.
pub(super) fn sync_url_to_params(tab: &mut RequestTabState) {
    let url = sync_url_from_params(&tab.url, &tab.params);
    tab.set_url(url);
    tab.modified = true;
}

fn keep_url_focus(was_start: bool, changed: Task<Message>) -> Task<Message> {
    if was_start {
        changed.chain(iced::widget::operation::focus(
            crate::ui::request::url_bar::URL_EDITOR_ID,
        ))
    } else {
        changed
    }
}

/// The bar editor already holds this text; rebuilding it here would reset the
/// cursor on every keystroke.
pub(super) fn url_changed(tab: &mut RequestTabState, url: String) {
    tab.url = url;
    tab.params = sync_params_from_url(&tab.url, &tab.params);
    tab.path_variables = crate::domain::request::sync_path_variables(&tab.url, &tab.path_variables);
    tab.modified = true;
}

/// Pasted curl/HTTPie commands never enter the widget: they go straight to
/// import with their newlines intact (the bar would flatten them, corrupting
/// multi-line bodies). Huge non-command pastes are rejected with a status
/// note instead of freezing the input.
pub(super) fn url_edited(state: &mut AppState, action: UrlAction) -> Task<Message> {
    let action = match action {
        UrlAction::Edit(UrlEdit::Enter) => return Task::none(),
        UrlAction::Edit(UrlEdit::Paste(text)) if paste_bypasses_url_bar(&text) => {
            state.tabs.active_tab_mut().revealed = true;
            let msg = match classify_pasted_command(&text) {
                PastedCommand::Curl => RequestMsg::ImportCurl(text.to_string()),
                PastedCommand::Httpie => RequestMsg::ImportHttpie(text.to_string()),
                PastedCommand::Other => RequestMsg::OversizedUrlRejected(text.len()),
            };
            return handle(state, msg);
        }
        UrlAction::Edit(UrlEdit::Paste(text)) => {
            let single_line = text.replace("\r\n", "").replace(['\r', '\n'], "");
            UrlAction::Edit(UrlEdit::Paste(Arc::new(single_line)))
        }
        action => action,
    };
    let edits = url_action_edits_content(&action);
    let tab = state.tabs.active_tab_mut();
    let was_start = edits && !tab.revealed;
    tab.revealed |= edits;
    tab.url_editor.perform(action);
    if !edits {
        return Task::none();
    }
    let url = tab.url_editor.text();
    let changed = handle(state, RequestMsg::UrlChanged(url));
    keep_url_focus(was_start, changed)
}

/// Whether a URL-bar editor action mutates the text (for undo coalescing
/// and the `UrlChanged` follow-up). Navigation, selection and focus never
/// count — cursor moves must not mark the tab modified.
pub(super) fn url_action_edits_content(action: &UrlAction) -> bool {
    matches!(
        action,
        UrlAction::Edit(
            UrlEdit::Insert(_)
                | UrlEdit::Paste(_)
                | UrlEdit::Indent
                | UrlEdit::Unindent
                | UrlEdit::Backspace
                | UrlEdit::Delete
        )
    )
}

#[cfg(test)]
mod import_guard_tests {
    use super::*;
    use crate::app::update::request::command::apply_parsed_command;
    use crate::services::curl;

    /// A big markdown doc as a form value: brackets, newlines, tabs, well
    /// past any sane input size.
    fn big_markdown() -> String {
        let para = "# Title\n\nSome **bold** text\twith tabs and [links](https://x.test/y).\n\n- item 1\n- item 2\n";
        para.repeat(20_000) // ~2 MB
    }

    #[test]
    fn huge_blob_without_url_is_dropped_from_url_bar() {
        // No URL anywhere: without the guard the multi-MB command would sit
        // in the single-line URL input and freeze layout every frame. The
        // parsed content still applies — only the bar is cleared.
        let cmd = format!(
            "curl -F \"doc={}\" --header \"X-Nothing: 1\"",
            big_markdown()
        );
        assert!(curl::parse(&cmd).url.is_none());

        let mut tab = RequestTabState::new();
        tab.url = cmd.clone();
        apply_parsed_command(&mut tab, curl::parse(&cmd), cmd.len());

        assert!(
            tab.url.is_empty(),
            "unparseable blob must not linger in the URL bar"
        );
        assert_eq!(tab.form_fields.len(), 1, "parsed fields still apply");
        assert!(tab.form_fields[0].value.len() > 1_000_000);
    }

    #[test]
    fn curl_prefix_match_is_case_insensitive() {
        let parsed = curl::parse("  CURL https://api.example.com/u -F \"a=b\"");
        assert_eq!(parsed.url.as_deref(), Some("https://api.example.com/u"));
        assert_eq!(parsed.form.len(), 1);
    }

    #[test]
    fn short_commands_behave_exactly_as_before() {
        // A normal typed command still imports, including mid-typing states
        // with no URL yet (guard only fires past 4 KB).
        let mut tab = RequestTabState::new();
        let cmd = "curl -X POST https://api.example.com/u -F \"a=b\"";
        apply_parsed_command(&mut tab, curl::parse(cmd), cmd.len());
        assert_eq!(tab.url, "https://api.example.com/u");
        assert_eq!(tab.form_fields.len(), 1);
        assert_eq!(tab.form_fields[0].value, "b");

        let mut typing = RequestTabState::new();
        typing.url = "curl -X POST".to_owned();
        apply_parsed_command(
            &mut typing,
            curl::parse("curl -X POST"),
            "curl -X POST".len(),
        );
        assert_eq!(
            typing.url, "curl -X POST",
            "mid-typing text must be left alone"
        );
    }

    #[test]
    fn multiple_fields_survive_a_huge_middle_value() {
        // Several -F fields, one of them enormous, with apostrophes,
        // expansions and escapes in the mix.
        let big = format!(
            "don't stop $(believin') ${{x}} `code` C:\\path\\ [a](b) {}",
            "z".repeat(500_000)
        );
        let cmd = format!(
            "curl https://api.example.com/multi -F \"first=1\" -F \"doc={big}\" -F \"third=3\""
        );
        let parsed = curl::parse(&cmd);
        let keys: Vec<&str> = parsed.form.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(
            keys,
            vec!["first", "doc", "third"],
            "all fields must survive"
        );
        assert_eq!(parsed.form[1].value, big);
        assert_eq!(parsed.form[2].value, "3");
    }

    #[test]
    fn nasty_mixed_content_round_trips_byte_identical() {
        // Prompt-template-shaped: markdown, brackets, tabs, CRLF, unicode,
        // emoji and multi-KB single-line runs — the exact shape that broke
        // single-line inputs.
        //
        // `raw` is the value curl must deliver; the shell text carries it
        // backslash-escaped (as devtools "copy as cURL" emits — bare quotes
        // would end quoting even in bash, so expecting them verbatim would
        // be testing invalid shell).
        let raw = "# Tïtle 🎉\n\nSystem: [ASSISTANT] {tools: [x]}.\n\n```json\n{\"k\": [1,\t2]}\r\n```\n\ncafé naïve 日本語 [l](https://x.test/?a[b]=c) &amp;\n\n";
        let shell_doc = raw.replace('"', "\\\"");
        let doc = shell_doc.repeat(2_000); // ~200 KB
        let cmd = format!("curl -X POST https://api.example.com/t -F \"prompt={doc}\"");
        let mut tab = RequestTabState::new();
        apply_parsed_command(&mut tab, curl::parse(&cmd), cmd.len());

        assert_eq!(tab.url, "https://api.example.com/t");
        assert_eq!(tab.form_fields.len(), 1);
        assert_eq!(tab.form_fields[0].value, raw.repeat(2_000));
        // And the preview classification agrees it must not go in an input.
        assert!(!crate::ui::request::cell::is_inline(&doc));
    }
}

#[cfg(test)]
mod path_variable_tests {
    use super::*;
    use crate::services::curl;

    fn keys(tab: &RequestTabState) -> Vec<&str> {
        tab.path_variables.iter().map(|v| v.key.as_str()).collect()
    }

    fn row_id(tab: &RequestTabState, key: &str) -> String {
        tab.path_variables
            .iter()
            .find(|v| v.key == key)
            .unwrap()
            .id
            .clone()
    }

    #[test]
    fn typing_a_path_segment_adds_a_row_and_removing_it_drops_the_row() {
        let dir = crate::test_support::TempDir::new("path-variables");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        let _ = handle(
            &mut state,
            RequestMsg::UrlChanged("https://x.io/users/:id".into()),
        );
        assert_eq!(keys(state.tabs.active_tab()), ["id"]);
        let _ = handle(
            &mut state,
            RequestMsg::UrlChanged("https://x.io/users".into()),
        );
        assert!(keys(state.tabs.active_tab()).is_empty());
    }

    #[test]
    fn a_value_survives_edits_to_the_rest_of_the_url() {
        let dir = crate::test_support::TempDir::new("path-variables");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        let _ = handle(
            &mut state,
            RequestMsg::UrlChanged("https://x.io/:id".into()),
        );
        let id = row_id(state.tabs.active_tab(), "id");
        let _ = handle(
            &mut state,
            RequestMsg::PathVariableValueChanged(id, "42".into()),
        );
        let _ = handle(
            &mut state,
            RequestMsg::UrlChanged("https://x.io/:id/items/:item".into()),
        );
        let tab = state.tabs.active_tab();
        assert_eq!(keys(tab), ["id", "item"]);
        assert_eq!(tab.path_variables[0].value, "42");
        assert!(tab.modified);
    }

    #[test]
    fn the_value_goes_into_the_request_that_is_sent_and_exported() {
        let dir = crate::test_support::TempDir::new("path-variables");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        let _ = handle(
            &mut state,
            RequestMsg::UrlChanged("https://x.io/users/:id".into()),
        );
        let id = row_id(state.tabs.active_tab(), "id");
        let _ = handle(
            &mut state,
            RequestMsg::PathVariableValueChanged(id, "42".into()),
        );
        let resolved = state.tabs.active_tab().to_request();
        assert_eq!(resolved.resolve(None).url, "https://x.io/users/42");
        assert!(
            curl::export(&resolved.resolve(None))
                .unwrap()
                .contains("https://x.io/users/42")
        );
    }

    #[test]
    fn undo_restores_the_rows_with_the_url() {
        let dir = crate::test_support::TempDir::new("path-variables");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        let _ = handle(
            &mut state,
            RequestMsg::UrlChanged("https://x.io/:id".into()),
        );
        let _ = handle(
            &mut state,
            RequestMsg::MethodChanged(crate::domain::request::HttpMethod::Post),
        );
        let _ = handle(&mut state, RequestMsg::UrlChanged("https://x.io".into()));
        assert!(keys(state.tabs.active_tab()).is_empty());
        let _ = handle(&mut state, RequestMsg::Undo);
        assert_eq!(keys(state.tabs.active_tab()), ["id"]);
    }
}

/// Whether a paste skips the URL bar: commands go to the importer with their
/// newlines intact, and anything huge is too big for a single-line input.
pub(super) fn paste_bypasses_url_bar(text: &str) -> bool {
    text.len() > URL_GUARD_LEN || classify_pasted_command(text) != PastedCommand::Other
}
