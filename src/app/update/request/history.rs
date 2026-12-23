use super::rows::show_rows_in_bulk_editors;
use super::url::{paste_bypasses_url_bar, url_action_edits_content};
use crate::message::RequestMsg;
use crate::state::tabs::{EditKind, RequestTabState};
use iced::widget::text_editor::{Action as UrlAction, Edit as UrlEdit};

pub(super) fn undo(tab: &mut RequestTabState) {
    if let Some(previous) = tab.undo.pop() {
        let current = tab.restore_edit(previous);
        tab.redo.push(current);
        history_moved(tab);
    }
}

pub(super) fn redo(tab: &mut RequestTabState) {
    if let Some(next) = tab.redo.pop() {
        let current = tab.restore_edit(next);
        tab.undo.push(current);
        history_moved(tab);
    }
}

fn history_moved(tab: &mut RequestTabState) {
    tab.last_edit = None;
    tab.modified = true;
    show_rows_in_bulk_editors(tab);
}

/// What an incoming message means for the undo history.
enum EditClass {
    /// Not an undoable field edit (navigation, sending, undo/redo itself, …).
    Skip,
    /// A text edit; consecutive edits of the same kind collapse into one entry.
    Coalesce(EditKind),
    /// A structural edit (add/remove/toggle/import); always its own entry.
    Discrete,
}

/// Record an undo checkpoint of the request fields *before* a mutating message is
/// applied, coalescing runs of keystrokes in one field into a single entry.
pub(super) fn record_undo(tab: &mut RequestTabState, msg: &RequestMsg) {
    match edit_class(msg) {
        EditClass::Skip => {}
        EditClass::Coalesce(kind) => {
            if tab.last_edit.as_ref() != Some(&kind) {
                tab.push_undo();
                tab.last_edit = Some(kind);
            }
        }
        EditClass::Discrete => {
            tab.push_undo();
            tab.last_edit = None;
        }
    }
}

fn edit_class(msg: &RequestMsg) -> EditClass {
    use EditKind as K;
    use RequestMsg as M;
    match msg {
        M::UrlChanged(_) => EditClass::Coalesce(K::Url),
        // Routed to the importer, which checkpoints the tab itself.
        M::UrlEdited(UrlAction::Edit(UrlEdit::Paste(text))) if paste_bypasses_url_bar(text) => {
            EditClass::Skip
        }
        M::UrlEdited(action) if url_action_edits_content(action) => EditClass::Coalesce(K::Url),
        M::HeaderKeyChanged(id, _) => EditClass::Coalesce(K::HeaderKey(id.clone())),
        M::HeaderValueChanged(id, _) => EditClass::Coalesce(K::HeaderValue(id.clone())),
        M::ParamKeyChanged(id, _) => EditClass::Coalesce(K::ParamKey(id.clone())),
        M::ParamValueChanged(id, _) => EditClass::Coalesce(K::ParamValue(id.clone())),
        M::HeaderDescriptionChanged(id, _) => EditClass::Coalesce(K::HeaderDescription(id.clone())),
        M::ParamDescriptionChanged(id, _) => EditClass::Coalesce(K::ParamDescription(id.clone())),
        M::PathVariableValueChanged(id, _) => EditClass::Coalesce(K::PathVariableValue(id.clone())),
        M::PathVariableDescriptionChanged(id, _) => {
            EditClass::Coalesce(K::PathVariableDescription(id.clone()))
        }
        M::HeadersBulkEdited(_) => EditClass::Coalesce(K::HeadersBulk),
        M::ParamsBulkEdited(_) => EditClass::Coalesce(K::ParamsBulk),
        M::BearerTokenChanged(_) => EditClass::Coalesce(K::Bearer),
        M::BasicUserChanged(_) => EditClass::Coalesce(K::BasicUser),
        M::BasicPassChanged(_) => EditClass::Coalesce(K::BasicPass),
        M::ApiKeyNameChanged(_) => EditClass::Coalesce(K::ApiKeyName),
        M::ApiKeyValueChanged(_) => EditClass::Coalesce(K::ApiKeyValue),
        M::CookieStringChanged(_) => EditClass::Coalesce(K::Cookie),
        M::JwtSecretChanged(_) => EditClass::Coalesce(K::JwtSecret),
        M::JwtSubjectChanged(_) => EditClass::Coalesce(K::JwtSubject),
        M::JwtAlgoChanged(_) => EditClass::Coalesce(K::JwtAlgo),
        M::OAuth2Edited(field, _) => EditClass::Coalesce(K::OAuth2(*field)),
        M::AuthEdited(field, _) => EditClass::Coalesce(K::Auth(*field)),
        M::OAuth2GrantChanged(_) => EditClass::Discrete,
        M::HeaderAdded
        | M::HeaderRemoved(_)
        | M::HeaderToggled(_)
        | M::ParamAdded
        | M::ParamRemoved(_)
        | M::ParamToggled(_)
        | M::PathVariableToggled(_)
        | M::HeadersBulkToggle
        | M::ParamsBulkToggle
        | M::MethodChanged(_)
        | M::AuthTypeChanged(_)
        | M::ApiKeyLocationChanged(_) => EditClass::Discrete,
        // Imports checkpoint the tab they land in, body included (`import_into`):
        // a parse that finished off-thread may target a background tab.
        M::ImportCurl(_) | M::ImportHttpie(_) | M::ImportCommandParsed { .. } => EditClass::Skip,
        _ => EditClass::Skip,
    }
}

#[cfg(test)]
mod undo_tests {
    use super::*;
    use crate::app::update::request::handle;
    use std::sync::Arc;

    /// Bulk edit shows its own text, which becomes the rows again when it
    /// closes; undo and redo must change that text too.
    #[test]
    fn undo_in_bulk_edit_shows_and_keeps_the_undone_rows() {
        use iced::widget::text_editor::{Action, Edit};
        let dir = crate::test_support::TempDir::new("bulk-undo");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        let typed = |text: &str| Action::Edit(Edit::Paste(Arc::new(text.to_owned())));
        let _ = handle(&mut state, RequestMsg::HeadersBulkToggle);
        let _ = handle(&mut state, RequestMsg::HeadersBulkEdited(typed("X-A: 1")));
        let _ = handle(&mut state, RequestMsg::Undo);
        let _ = handle(&mut state, RequestMsg::ParamsBulkToggle);
        let _ = handle(&mut state, RequestMsg::ParamsBulkEdited(typed("q=1")));
        let _ = handle(&mut state, RequestMsg::Undo);
        let tab = state.tabs.active_tab();
        let shown = |bulk: &Option<iced::widget::text_editor::Content>| {
            bulk.as_ref().map(|c| c.text().trim().to_owned())
        };
        assert_eq!(shown(&tab.headers_bulk).as_deref(), Some(""));
        assert_eq!(shown(&tab.params_bulk).as_deref(), Some(""));
        let _ = handle(&mut state, RequestMsg::HeadersBulkToggle);
        let _ = handle(&mut state, RequestMsg::ParamsBulkToggle);
        let tab = state.tabs.active_tab();
        assert!(
            tab.headers.is_empty() && tab.params.is_empty(),
            "{:?} {:?}",
            tab.headers,
            tab.params
        );

        let _ = handle(&mut state, RequestMsg::HeadersBulkToggle);
        let _ = handle(&mut state, RequestMsg::HeadersBulkEdited(typed("X-B: 2")));
        let _ = handle(&mut state, RequestMsg::Undo);
        let _ = handle(&mut state, RequestMsg::Redo);
        let tab = state.tabs.active_tab();
        assert_eq!(shown(&tab.headers_bulk).as_deref(), Some("X-B: 2"));
    }

    #[test]
    fn coalesces_a_run_in_one_field() {
        let mut tab = RequestTabState::new();
        record_undo(
            &mut tab,
            &RequestMsg::HeaderValueChanged("h".into(), "a".into()),
        );
        record_undo(
            &mut tab,
            &RequestMsg::HeaderValueChanged("h".into(), "ab".into()),
        );
        assert_eq!(tab.undo.len(), 1, "same field keystrokes collapse");

        record_undo(&mut tab, &RequestMsg::UrlChanged("x".into()));
        assert_eq!(tab.undo.len(), 2, "a different field starts a new entry");
    }

    #[test]
    fn structural_edits_each_get_an_entry() {
        let mut tab = RequestTabState::new();
        record_undo(&mut tab, &RequestMsg::HeaderAdded);
        record_undo(&mut tab, &RequestMsg::HeaderAdded);
        record_undo(&mut tab, &RequestMsg::ParamRemoved("p".into()));
        assert_eq!(tab.undo.len(), 3);
    }

    #[test]
    fn non_edits_record_nothing() {
        let mut tab = RequestTabState::new();
        record_undo(&mut tab, &RequestMsg::Send);
        record_undo(&mut tab, &RequestMsg::Undo);
        record_undo(
            &mut tab,
            &RequestMsg::TabSelected(crate::message::RequestTab::Headers),
        );
        assert!(tab.undo.is_empty());
    }

    #[test]
    fn snapshot_restores_all_fields() {
        let mut tab = RequestTabState::new();
        tab.url = "first".into();
        tab.bearer_token = "tok1".into();
        record_undo(&mut tab, &RequestMsg::UrlChanged("ignored".into()));
        tab.url = "second".into();
        tab.bearer_token = "tok2".into();
        let prev = tab.undo.pop().unwrap();
        tab.restore_edit(prev);
        assert_eq!(tab.url, "first");
        assert_eq!(tab.bearer_token, "tok1");
    }
}
