use crate::app::AppState;
use crate::state::tabs::RequestTabState;

/// Closes the tab with `id`, or asks first when it has unsaved edits. While
/// that question is open, every other close waits for its answer.
/// Closes the tabs in `ids` that have no unsaved edits at once, and asks
/// one question for the rest.
pub(super) fn request_close(state: &mut AppState, ids: Vec<String>) {
    if !state.close_confirm_tabs.is_empty() {
        return;
    }
    let (unsaved, clean): (Vec<String>, Vec<String>) = ids
        .into_iter()
        .partition(|id| state.tabs.tabs.iter().any(|t| &t.id == id && t.modified));
    for id in &clean {
        state.tabs.close(id);
    }
    state.close_confirm_tabs = unsaved;
}

pub(super) fn tab_ids(state: &AppState) -> Vec<String> {
    state.tabs.tabs.iter().map(|t| t.id.clone()).collect()
}

pub(super) fn duplicate_tab(state: &mut AppState, id: &str) {
    let Some(index) = state.tabs.tabs.iter().position(|t| t.id == id) else {
        return;
    };
    let mut snapshot = crate::state::tabs::TabSnapshot::from(&state.tabs.tabs[index]);
    snapshot.id = uuid::Uuid::new_v4().to_string();
    snapshot.saved_as = None;
    snapshot.title = format!("{} copy", snapshot.title);
    let mut copy = RequestTabState::from_snapshot(snapshot);
    copy.modified = true;
    copy.revealed = true;
    state.tabs.tabs.insert(index + 1, copy);
    state.tabs.switch_to(index + 1);
}

pub(super) fn close_other_tabs(state: &mut AppState, keep: Option<String>) {
    let keep = keep.unwrap_or_else(|| state.tabs.active_tab().id.clone());
    if let Some(index) = state.tabs.tabs.iter().position(|t| t.id == keep) {
        state.tabs.switch_to(index);
        let others = tab_ids(state)
            .into_iter()
            .filter(|id| *id != keep)
            .collect();
        request_close(state, others);
    }
}

pub(super) fn close_tabs_to_right(state: &mut AppState, id: &str) {
    if let Some(index) = state.tabs.tabs.iter().position(|t| t.id == id) {
        let right = tab_ids(state).split_off(index + 1);
        request_close(state, right);
    }
}

#[cfg(test)]
mod close_tab_tests {
    use super::*;
    use crate::app::update::request::handle;
    use crate::message::RequestMsg;
    use crate::test_support::TempDir;

    /// Tabs A, B and a modified C.
    fn three_tabs(dir: &TempDir) -> (AppState, Vec<String>) {
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state.tabs.new_tab();
        state.tabs.new_tab();
        state.tabs.tabs[2].modified = true;
        let ids = ids(&state);
        (state, ids)
    }

    fn ids(state: &AppState) -> Vec<String> {
        state.tabs.tabs.iter().map(|t| t.id.clone()).collect()
    }

    #[test]
    fn closes_wait_for_the_discard_answer_and_then_close_the_asked_tab() {
        let dir = TempDir::new("close-confirm");
        let (mut state, before) = three_tabs(&dir);
        let _ = handle(&mut state, RequestMsg::CloseTab(before[2].clone()));
        assert_eq!(state.close_confirm_tabs, [before[2].clone()]);
        assert!(state.modal_open(), "the question is a modal: app keys stop");
        state.tabs.switch_to(0);
        let _ = handle(&mut state, RequestMsg::CloseCurrentTab);
        let _ = handle(&mut state, RequestMsg::CloseTab(before[1].clone()));
        assert_eq!(ids(&state), before, "nothing closes under the question");
        let _ = handle(&mut state, RequestMsg::ConfirmCloseTab);
        assert_eq!(ids(&state), before[..2]);
        assert_eq!(state.tabs.active_tab().id, before[0]);
        let _ = handle(&mut state, RequestMsg::ConfirmCloseTab);
        assert_eq!(
            ids(&state),
            before[..2],
            "a second confirm has nothing to close"
        );
    }

    #[test]
    fn ctrl_slash_outside_a_code_editor_comments_nothing() {
        let dir = TempDir::new("comment-unfocused");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        let tab = state.tabs.active_tab_mut();
        tab.active_request_tab = crate::message::RequestTab::Body;
        tab.body_editor = crate::state::tabs::make_code_editor("{\"a\": 1}", "json");
        let _ = handle(&mut state, RequestMsg::CommentToggle);
        let tab = state.tabs.active_tab();
        assert_eq!(
            tab.body_editor.content(),
            "{\"a\": 1}",
            "focus is in the URL bar, not the body"
        );
        assert!(!tab.modified);
    }

    #[test]
    fn a_new_tab_opens_with_the_focus_in_its_url_bar() {
        let dir = TempDir::new("new-tab-focus");
        let (mut state, before) = three_tabs(&dir);
        let focus = handle(&mut state, RequestMsg::NewTab);
        assert!(focus.units() > 0, "the URL bar is focused");
        let tab = state.tabs.active_tab();
        assert!(!before.contains(&tab.id), "the new tab is the active one");
        assert!(tab.revealed && !tab.body_editor.has_keyboard_focus());
    }

    #[test]
    fn close_others_closes_clean_tabs_at_once_and_asks_once_for_unsaved_ones() {
        let dir = TempDir::new("close-others");
        let (mut state, before) = three_tabs(&dir);
        state.tabs.tabs[1].modified = true;
        let _ = handle(
            &mut state,
            RequestMsg::CloseOtherTabs(Some(before[0].clone())),
        );
        assert_eq!(ids(&state), before, "unsaved tabs wait for the answer");
        assert_eq!(state.close_confirm_tabs, before[1..]);
        let _ = handle(&mut state, RequestMsg::CancelCloseTab);
        assert_eq!(ids(&state), before);

        state.tabs.tabs[1].modified = false;
        let _ = handle(
            &mut state,
            RequestMsg::CloseOtherTabs(Some(before[0].clone())),
        );
        assert_eq!(
            ids(&state),
            [before[0].clone(), before[2].clone()],
            "the clean tab closed at once"
        );
        let _ = handle(&mut state, RequestMsg::ConfirmCloseTab);
        assert_eq!(ids(&state), before[..1]);
        assert_eq!(state.tabs.active_tab().id, before[0]);
    }

    #[test]
    fn close_to_the_right_keeps_the_left_and_the_active_tab_moves_in() {
        let dir = TempDir::new("close-right");
        let (mut state, before) = three_tabs(&dir);
        state.tabs.tabs[2].modified = false;
        state.tabs.switch_to(2);
        let _ = handle(&mut state, RequestMsg::CloseTabsToRight(before[0].clone()));
        assert_eq!(ids(&state), before[..1]);
        assert_eq!(state.tabs.active_tab().id, before[0]);
    }

    #[test]
    fn close_all_leaves_one_fresh_tab_after_the_unsaved_question() {
        let dir = TempDir::new("close-all");
        let (mut state, before) = three_tabs(&dir);
        let _ = handle(&mut state, RequestMsg::CloseAllTabs);
        assert_eq!(ids(&state), before[2..]);
        let _ = handle(&mut state, RequestMsg::ConfirmCloseTab);
        assert_eq!(state.tabs.tabs.len(), 1);
        assert!(!before.contains(&state.tabs.active_tab().id));
        assert!(!state.tabs.active_tab().modified);
    }

    #[test]
    fn duplicate_opens_an_unsaved_copy_of_the_draft_next_to_the_tab() {
        let dir = TempDir::new("duplicate-tab");
        let (mut state, before) = three_tabs(&dir);
        state.tabs.tabs[0].set_url("https://x.io/a".into());
        state.tabs.tabs[0].saved_as = Some(("c".into(), "r".into()));
        let _ = handle(&mut state, RequestMsg::DuplicateTab(before[0].clone()));
        assert_eq!(state.tabs.tabs.len(), 4);
        assert_eq!(state.tabs.active, 1);
        let copy = state.tabs.active_tab();
        assert!(!before.contains(&copy.id));
        assert_eq!(copy.url, "https://x.io/a");
        assert_eq!(copy.saved_as, None);
        assert!(copy.modified);
        state.chrome.open_menu = Some(crate::message::MenuId::Tab(1));
        std::hint::black_box(crate::ui::layout::view(&state));
        state.close_confirm_tabs = before.clone();
        std::hint::black_box(crate::ui::layout::view(&state));
    }

    #[test]
    fn a_double_click_on_close_closes_one_tab() {
        let dir = TempDir::new("close-twice");
        let (mut state, before) = three_tabs(&dir);
        for _ in 0..2 {
            let _ = handle(&mut state, RequestMsg::CloseTab(before[1].clone()));
        }
        assert_eq!(ids(&state), [before[0].clone(), before[2].clone()]);
    }
}
