use super::RequestTabState;
use crate::domain::{
    collection::SavedRequest,
    request::{BodyType, HttpMethod},
};
use loom_core::domain::protocol::Protocol;

pub(crate) struct TabManager {
    pub tabs: Vec<RequestTabState>,
    pub active: usize,
    /// Counts the times a tab was asked for, the active one included.
    pub times_shown: u64,
}

impl Default for TabManager {
    fn default() -> Self {
        Self {
            tabs: vec![RequestTabState::new()],
            active: 0,
            times_shown: 0,
        }
    }
}

impl TabManager {
    pub(crate) fn active_tab(&self) -> &RequestTabState {
        &self.tabs[self.active]
    }

    pub(crate) fn active_tab_mut(&mut self) -> &mut RequestTabState {
        &mut self.tabs[self.active]
    }

    /// The open tab with `id`, for results that arrive after the user may
    /// have switched tabs or closed this one.
    pub(crate) fn get_mut(&mut self, id: &str) -> Option<&mut RequestTabState> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    /// A new tab the user asked for, so it is revealed at once.
    pub(crate) fn new_tab(&mut self) {
        self.new_tab_for(Protocol::Http);
    }

    pub(crate) fn new_tab_for(&mut self, protocol: Protocol) {
        let mut tab = RequestTabState::new();
        tab.protocol = protocol;
        if protocol == Protocol::Grpc {
            tab.method = HttpMethod::Post;
            tab.body_type = BodyType::Json;
        }
        tab.revealed = true;
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
    }

    /// The workspace is a single untouched tab: show the Start card in
    /// place of the tab chip, the URL row and the panes.
    pub(crate) fn shows_start(&self) -> bool {
        matches!(self.tabs.as_slice(), [tab] if tab.is_pristine() && !tab.revealed)
    }

    /// Mark the active tab as worked with.
    pub(crate) fn reveal_active(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.revealed = true;
        }
    }

    /// Closes the tab at `idx`, keeping the active tab active. Closing the
    /// last tab leaves a fresh one.
    pub(crate) fn close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        if self.tabs.len() == 1 {
            self.tabs[0] = RequestTabState::new();
            return;
        }
        self.tabs.remove(idx);
        if idx < self.active || self.active == self.tabs.len() {
            self.active -= 1;
        }
    }

    /// Closes the tab with `id`, if it is still open.
    pub(crate) fn close(&mut self, id: &str) {
        if let Some(idx) = self.tabs.iter().position(|t| t.id == id) {
            self.close_tab(idx);
        }
    }

    pub(crate) fn switch_to(&mut self, idx: usize) {
        if idx < self.tabs.len() {
            self.active = idx;
            self.times_shown += 1;
            // Belt-and-suspenders redraw: this tab's editors may not have
            // been drawn since a viewport change (window resize, panel
            // split drag) while it wasn't visible, so force a clean render
            // now rather than trusting whatever was last cached.
            let tab = &mut self.tabs[idx];
            tab.body_editor.invalidate_render_cache();
            tab.response_editor.invalidate_render_cache();
            tab.pre_request_editor.invalidate_render_cache();
            tab.test_editor.invalidate_render_cache();
            for viewer in tab.form_viewers.values_mut() {
                viewer.invalidate();
            }
        }
    }

    pub(crate) fn open_request(&mut self, req: &SavedRequest) {
        self.times_shown += 1;
        let req_id = &req.id;
        if let Some(idx) = self
            .tabs
            .iter()
            .position(|t| t.saved_as.as_ref().map(|(_, id)| id) == Some(req_id))
        {
            self.active = idx;
        } else {
            self.tabs.push(RequestTabState::from_saved(req));
            self.active = self.tabs.len() - 1;
        }
        self.reveal_active();
    }
}

#[cfg(test)]
mod start_tests {
    use super::*;
    use crate::state::tabs::text_view::make_code_editor;
    use crate::state::tabs::undo::{EditSnapshot, UNDO_BYTES, UNDO_ENTRIES};

    #[test]
    fn a_blank_unsaved_tab_is_pristine_until_it_holds_something() {
        let mut tab = RequestTabState::new();
        assert!(tab.is_pristine());
        tab.url = "https://a.io".to_owned();
        assert!(!tab.is_pristine());
        let mut edited = RequestTabState::new();
        edited.modified = true;
        assert!(!edited.is_pristine());
        let mut saved = RequestTabState::new();
        saved.saved_as = Some(("c".to_owned(), "r".to_owned()));
        assert!(!saved.is_pristine());
    }

    #[test]
    fn the_start_card_shows_for_one_untouched_tab_and_returns_after_closing_the_last() {
        let mut tabs = TabManager::default();
        assert!(tabs.shows_start(), "first run");
        tabs.reveal_active();
        assert!(!tabs.shows_start(), "Ctrl L or a paste reveals the tab");
        tabs.close_tab(0);
        assert!(tabs.shows_start(), "closing the last tab is a fresh start");
        tabs.new_tab();
        assert!(!tabs.shows_start(), "two tabs");
        tabs.close_tab(0);
        assert!(!tabs.shows_start(), "a requested new tab is revealed");
    }

    #[test]
    fn undo_history_stays_within_its_byte_budget() {
        let mut tab = RequestTabState::new();
        tab.body_editor = make_code_editor(&"x".repeat(UNDO_BYTES / 4), "txt");
        for _ in 0..8 {
            tab.push_body_undo();
        }
        let held: usize = tab.undo.iter().map(EditSnapshot::bytes).sum();
        assert!(held <= UNDO_BYTES, "{held} bytes held");
        assert_eq!(
            tab.undo.len(),
            UNDO_BYTES / tab.undo[0].bytes(),
            "as many as fit"
        );
        for _ in 0..UNDO_ENTRIES + 10 {
            tab.push_undo();
        }
        assert_eq!(tab.undo.len(), UNDO_ENTRIES);
    }

    #[test]
    fn closing_a_tab_keeps_the_active_tab_active() {
        let mut tabs = TabManager::default();
        tabs.new_tab();
        tabs.new_tab();
        let ids: Vec<String> = tabs.tabs.iter().map(|t| t.id.clone()).collect();
        tabs.switch_to(1);
        tabs.close_tab(0);
        assert_eq!(tabs.active_tab().id, ids[1], "closing to the left");
        tabs.close_tab(1);
        assert_eq!(tabs.active_tab().id, ids[1], "closing to the right");
        tabs.close_tab(7);
        assert_eq!(tabs.tabs.len(), 1, "an index past the end closes nothing");
        tabs.close(&ids[0]);
        assert_eq!(tabs.tabs.len(), 1, "an id no longer open closes nothing");
    }

    #[test]
    fn opening_a_request_reveals_its_tab() {
        let mut tabs = TabManager::default();
        let req: SavedRequest = RequestTabState::new().to_request().into();
        tabs.open_request(&req);
        assert!(!tabs.shows_start());
    }
}
