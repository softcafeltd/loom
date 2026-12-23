use super::handle;
use super::url::sync_url_to_params;
use crate::app::AppState;
use crate::domain::request::KeyValue;
use crate::message::{KvField, Message, RequestMsg};
use crate::state::tabs::RequestTabState;
use iced::Task;
use iced::widget::text_editor::{Action as UrlAction, Content};

/// Moves the focus into `field` of the row an append just made, cursor at
/// the end, so typing carries on there: the placeholder the first key went
/// into is a row further down by the next frame.
pub(in crate::app::update) fn focus_cell(row_id: &str, field: KvField) -> Task<Message> {
    let id = crate::ui::components::kv_table::input_id(row_id, field);
    iced::widget::operation::focus(id.clone())
        .chain(iced::widget::operation::move_cursor_to_end(id))
}

/// Rewrites an open bulk editor from its rows after they were restored: the
/// editor's text is what becomes the rows once it closes.
pub(super) fn show_rows_in_bulk_editors(tab: &mut RequestTabState) {
    if tab.headers_bulk.is_some() {
        tab.headers_bulk = Some(Content::with_text(&serialize_bulk_kv(&tab.headers)));
    }
    if tab.params_bulk.is_some() {
        tab.params_bulk = Some(Content::with_text(&serialize_bulk_kv(&tab.params)));
    }
}

/// Changes the row with `id`, and says whether there was one: a row removed
/// since the message was made (a double click on ×) changes nothing.
pub(super) fn edit_row(rows: &mut [KeyValue], id: &str, edit: impl FnOnce(&mut KeyValue)) -> bool {
    let row = rows.iter_mut().find(|row| row.id == id);
    row.map(edit).is_some()
}

pub(super) fn remove_row(rows: &mut Vec<KeyValue>, id: &str) -> bool {
    let index = rows.iter().position(|row| row.id == id);
    index.map(|index| rows.remove(index)).is_some()
}

pub(super) fn toggle_row(row: &mut KeyValue) {
    row.enabled = !row.enabled;
}

pub(super) fn edit_param(tab: &mut RequestTabState, id: &str, edit: impl FnOnce(&mut KeyValue)) {
    if edit_row(&mut tab.params, id, edit) {
        sync_url_to_params(tab);
    }
}

pub(super) fn append_param(state: &mut AppState, field: KvField, text: String) -> Task<Message> {
    let _ = handle(state, RequestMsg::ParamAdded);
    let row = last_row_id(&state.tabs.active_tab().params);
    let focus = focus_cell(&row, field);
    let edited = match field {
        KvField::Key => RequestMsg::ParamKeyChanged(row, text),
        KvField::Value => RequestMsg::ParamValueChanged(row, text),
    };
    Task::batch([handle(state, edited), focus])
}

pub(super) fn append_header(state: &mut AppState, field: KvField, text: String) -> Task<Message> {
    let _ = handle(state, RequestMsg::HeaderAdded);
    let row = last_row_id(&state.tabs.active_tab().headers);
    let focus = focus_cell(&row, field);
    let edited = match field {
        KvField::Key => RequestMsg::HeaderKeyChanged(row, text),
        KvField::Value => RequestMsg::HeaderValueChanged(row, text),
    };
    Task::batch([handle(state, edited), focus])
}

fn last_row_id(rows: &[KeyValue]) -> String {
    rows.last().map(|row| row.id.clone()).unwrap_or_default()
}

pub(super) fn toggle_headers_bulk(tab: &mut RequestTabState) {
    if let Some(content) = tab.headers_bulk.take() {
        tab.headers = parse_bulk_kv(&content.text(), false);
    } else {
        tab.headers_bulk = Some(Content::with_text(&serialize_bulk_kv(&tab.headers)));
    }
    tab.modified = true;
}

pub(super) fn headers_bulk_edited(tab: &mut RequestTabState, action: UrlAction) {
    if let Some(content) = &mut tab.headers_bulk {
        content.perform(action);
        tab.headers = parse_bulk_kv(&content.text(), false);
        tab.modified = true;
    }
}

pub(super) fn toggle_params_bulk(tab: &mut RequestTabState) {
    if let Some(content) = tab.params_bulk.take() {
        tab.params = parse_bulk_kv(&content.text(), true);
        sync_url_to_params(tab);
    } else {
        tab.params_bulk = Some(Content::with_text(&serialize_bulk_kv(&tab.params)));
        tab.modified = true;
    }
}

pub(super) fn params_bulk_edited(tab: &mut RequestTabState, action: UrlAction) {
    if let Some(content) = &mut tab.params_bulk {
        content.perform(action);
        tab.params = parse_bulk_kv(&content.text(), true);
        sync_url_to_params(tab);
    }
}

/// Parse a bulk-edit text block into key/value rows. One entry per line,
/// `Key: Value` (params also accept `key=value`); a leading `#` disables the row.
fn parse_bulk_kv(text: &str, allow_eq: bool) -> Vec<KeyValue> {
    text.lines()
        .filter_map(|raw| {
            let line = raw.trim();
            if line.is_empty() {
                return None;
            }
            let (enabled, line) = match line.strip_prefix('#') {
                Some(rest) => (false, rest.trim()),
                None => (true, line),
            };
            let sep = if allow_eq {
                line.find([':', '='])
            } else {
                line.find(':')
            };
            let (key, value) = match sep {
                Some(i) => (line[..i].trim().to_owned(), line[i + 1..].trim().to_owned()),
                None => (line.to_owned(), String::new()),
            };
            if key.is_empty() {
                return None;
            }
            Some(KeyValue {
                id: uuid::Uuid::new_v4().to_string(),
                key,
                value,
                enabled,
                description: String::new(),
            })
        })
        .collect()
}

fn serialize_bulk_kv(items: &[KeyValue]) -> String {
    items
        .iter()
        .filter(|kv| !kv.key.is_empty() || !kv.value.is_empty())
        .map(|kv| {
            let prefix = if kv.enabled { "" } else { "# " };
            format!("{prefix}{}: {}", kv.key, kv.value)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod stale_row_tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn a_message_for_a_removed_row_never_lands_on_another() {
        let dir = TempDir::new("stale-rows");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        for _ in 0..2 {
            let _ = handle(&mut state, RequestMsg::HeaderAdded);
            let _ = handle(&mut state, RequestMsg::ParamAdded);
        }
        let tab = state.tabs.active_tab();
        let (header, param) = (tab.headers[0].id.clone(), tab.params[0].id.clone());
        for _ in 0..2 {
            let _ = handle(&mut state, RequestMsg::HeaderRemoved(header.clone()));
            let _ = handle(&mut state, RequestMsg::ParamRemoved(param.clone()));
        }
        for msg in [
            RequestMsg::HeaderToggled(header.clone()),
            RequestMsg::HeaderKeyChanged(header.clone(), "k".into()),
            RequestMsg::HeaderValueChanged(header, "v".into()),
            RequestMsg::ParamToggled(param.clone()),
            RequestMsg::ParamKeyChanged(param.clone(), "k".into()),
            RequestMsg::ParamValueChanged(param, "v".into()),
        ] {
            let _ = handle(&mut state, msg);
        }
        let tab = state.tabs.active_tab();
        assert_eq!(
            (tab.headers.len(), tab.params.len()),
            (1, 1),
            "the double remove took one row each"
        );
        let untouched = |r: &crate::domain::request::KeyValue| {
            r.enabled && r.key.is_empty() && r.value.is_empty()
        };
        assert!(
            untouched(&tab.headers[0]) && untouched(&tab.params[0]),
            "the next row was left alone"
        );
    }
}

#[cfg(test)]
mod append_tests {
    use super::*;
    use crate::message::KvField;
    use crate::test_support::TempDir;

    /// Types `text` into a table's placeholder `field` the way the cells
    /// see it: the first key appends a row, the rest edit that row.
    fn type_into_placeholder(
        state: &mut AppState,
        text: &str,
        append: fn(KvField, String) -> RequestMsg,
        edit: fn(String, String) -> RequestMsg,
        rows: fn(&RequestTabState) -> &[crate::domain::request::KeyValue],
        field: KvField,
    ) {
        let mut typed = String::new();
        for (i, c) in text.chars().enumerate() {
            typed.push(c);
            if i == 0 {
                let focus = handle(state, append(field, typed.clone()));
                assert!(focus.units() > 0, "the append moves the focus");
            } else {
                let id = rows(state.tabs.active_tab()).last().unwrap().id.clone();
                let _ = handle(state, edit(id, typed.clone()));
            }
        }
    }

    #[test]
    fn typing_into_the_placeholder_builds_one_row_and_follows_it() {
        let dir = TempDir::new("kv-append");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        type_into_placeholder(
            &mut state,
            "abc",
            RequestMsg::ParamAppended,
            RequestMsg::ParamKeyChanged,
            |t| &t.params,
            KvField::Key,
        );
        type_into_placeholder(
            &mut state,
            "xyz",
            RequestMsg::HeaderAppended,
            RequestMsg::HeaderValueChanged,
            |t| &t.headers,
            KvField::Value,
        );
        let tab = state.tabs.active_tab();
        assert_eq!(tab.params.len(), 1);
        assert_eq!(tab.params[0].key, "abc");
        assert_eq!(tab.headers.len(), 1);
        assert_eq!(tab.headers[0].value, "xyz");
        assert!(tab.url.ends_with("?abc"), "the URL follows: {}", tab.url);
    }
}
