use super::RequestTabState;
use super::text_view::{editor_message_edits_content, make_code_editor, page_starts};
use iced_code_editor::CodeEditor;

/// What a new tab's editors open on.
pub(super) struct EditorText<'a> {
    pub(super) url: String,
    pub(super) body: &'a str,
    pub(super) body_syntax: &'a str,
    pub(super) graphql_variables: &'a str,
    pub(super) pre_request_script: &'a str,
    pub(super) test_script: &'a str,
}

impl EditorText<'static> {
    pub(super) const EMPTY: Self = Self {
        url: String::new(),
        body: "",
        body_syntax: "json",
        graphql_variables: "",
        pre_request_script: "",
        test_script: "",
    };
}

/// One expanded form-value editor: the current page into `starts`, plus the
/// code editor showing exactly that page.
///
/// The editor never holds the whole value — page turns rebuild it from the
/// current slice — so even a multi-megabyte value only ever costs one bounded
/// page. Edits write straight back into the field value (see
/// [`FormValueEditor::update_editor`]), so this is a real editor, not a
/// preview: what you type is what gets sent, saved and copied.
pub(crate) struct FormValueEditor {
    page: usize,
    starts: Vec<usize>,
    /// Byte length of the page the editor currently shows. Tracked instead
    /// of recomputed so the toolbar and write-back never scan the value.
    /// Refreshed on every page turn and every committed edit.
    current_len: usize,
    editor: CodeEditor,
}

impl FormValueEditor {
    /// Open `value` on its first page, computing page starts once.
    pub(crate) fn open(value: &str) -> Self {
        let starts = page_starts(value);
        let (start, end) = Self::span_for(&starts, 0, value);
        let page_text = value.get(start..end).unwrap_or("");
        // Plain text, not sniffed: this is an arbitrary payload, and syntax
        // highlighting would tokenize up to a page for no editing benefit.
        Self {
            page: 0,
            starts,
            current_len: page_text.len(),
            editor: make_code_editor(page_text, "txt"),
        }
    }

    /// Current page, zero-based.
    pub(crate) fn page(&self) -> usize {
        self.page
    }

    /// Number of pages (always at least one, even for an empty value).
    ///
    /// Derived from the last page turn, so it can lag the value by edits
    /// made since: cosmetic only, and the next turn recomputes it. Page
    /// turns (not a bigger limit) are what keep every byte reachable.
    pub(crate) fn page_count(&self) -> usize {
        self.starts.len().max(1)
    }

    /// Byte range of the current page within `value`, for display sizes.
    /// Clamped defensively; the UI never slices with it.
    pub(crate) fn page_span(&self, value: &str) -> (usize, usize) {
        let start = self
            .starts
            .get(self.page)
            .copied()
            .unwrap_or(0)
            .min(value.len());
        let end = start.saturating_add(self.current_len).min(value.len());
        (start, end)
    }

    fn span_for(starts: &[usize], page: usize, value: &str) -> (usize, usize) {
        let page = page.min(starts.len().max(1) - 1);
        let start = starts.get(page).copied().unwrap_or(0).min(value.len());
        let end = starts
            .get(page + 1)
            .copied()
            .unwrap_or(value.len())
            .clamp(start, value.len());
        (start, end)
    }

    /// Show page `page` (clamped), rebuilding the editor for that slice.
    ///
    /// Page starts are recomputed from the value first: edits change page
    /// lengths, so a table from before the edits would mis-slice. The value
    /// itself is always current (every committed edit splices it at once),
    /// so recomputing here — once per turn, never per frame or keystroke —
    /// is both cheap and exact.
    pub(crate) fn show_page(&mut self, value: &str, page: usize) {
        self.starts = page_starts(value);
        self.page = page.min(self.page_count() - 1);
        let (start, end) = Self::span_for(&self.starts, self.page, value);
        let page_text = value.get(start..end).unwrap_or("");
        self.current_len = page_text.len();
        self.editor = make_code_editor(page_text, "txt");
    }

    /// Step one page forward or back, clamped at the ends.
    pub(crate) fn turn(&mut self, value: &str, next: bool) {
        let last = self.page_count() - 1;
        let page = if next {
            (self.page + 1).min(last)
        } else {
            self.page.saturating_sub(1)
        };
        self.show_page(value, page);
    }

    /// The editor rendering the current page.
    pub(crate) fn editor(&self) -> &CodeEditor {
        &self.editor
    }

    /// Forward an editor event, writing content edits back into the field
    /// value. Returns the editor's task and whether the value changed.
    ///
    /// Write-back splices only the current page slice, so a keystroke costs
    /// one page, not the whole value. The span comes from the tracked page
    /// start/length (both refreshed on every turn and commit), and the
    /// splice range is re-validated as a char boundary first — with
    /// `panic = "abort"` a mid-character slice would kill the app, so a
    /// stale table resyncs instead of slicing.
    pub(crate) fn update_editor(
        &mut self,
        value: &mut String,
        message: &iced_code_editor::Message,
    ) -> (iced::Task<iced_code_editor::Message>, bool) {
        let task = self.editor.update(message);
        if !editor_message_edits_content(message) {
            return (task, false);
        }
        let Some((start, end)) = self.write_span(value) else {
            // The table disagrees with the value (only possible if the value
            // changed behind the viewer's back): rebuild from the value
            // rather than risk a bad splice. Nothing is lost — the value
            // itself is untouched.
            self.show_page(value, self.page);
            return (iced::Task::none(), false);
        };
        let new_page = self.editor.content();
        if value.get(start..end) == Some(new_page.as_str()) {
            return (task, false);
        }
        value.replace_range(start..end, &new_page);
        self.current_len = new_page.len();
        (task, true)
    }

    /// The splice range for the current page, or `None` when the cached
    /// table no longer lines up with the value.
    fn write_span(&self, value: &str) -> Option<(usize, usize)> {
        let start = *self.starts.get(self.page)?;
        let end = start.checked_add(self.current_len)?;
        if end > value.len() || !value.is_char_boundary(start) || !value.is_char_boundary(end) {
            return None;
        }
        Some((start, end))
    }

    pub(super) fn apply_theme(&mut self, style: iced_code_editor::Style) {
        self.editor.set_theme(style);
    }

    pub(super) fn invalidate(&mut self) {
        self.editor.invalidate_render_cache();
    }
}

impl RequestTabState {
    /// Takes the keyboard from every code editor of the tab.
    pub(crate) fn blur_editors(&mut self) {
        self.body_editor.lose_focus();
        self.graphql_variables_editor.lose_focus();
        self.pre_request_editor.lose_focus();
        self.test_editor.lose_focus();
        self.response_editor.lose_focus();
        if let Some(filter) = &mut self.response_filter {
            filter.editor.lose_focus();
        }
        for viewer in self.form_viewers.values_mut() {
            viewer.editor.lose_focus();
        }
    }

    /// Toggle the expanded editor for form field `index`. Expanding computes
    /// page starts once from the current value; preview-mode values have no
    /// inline input, so nothing outside the editor can mutate the value and
    /// stale those starts while it is open.
    pub(crate) fn toggle_form_expand(&mut self, index: usize) {
        let Some(field) = self.form_fields.get(index) else {
            return;
        };
        let id = field.id.clone();
        if self.form_viewers.remove(&id).is_none() {
            self.form_viewers
                .insert(id, FormValueEditor::open(&field.value));
        }
    }

    /// Step the expanded viewer for field `index` one page, clamped. The page
    /// editor is rebuilt once per turn — never per frame — so interaction
    /// stays bounded no matter how large the value is.
    pub(crate) fn turn_form_page(&mut self, index: usize, next: bool) {
        let Some(field) = self.form_fields.get(index) else {
            return;
        };
        if let Some(viewer) = self.form_viewers.get_mut(&field.id) {
            viewer.turn(&field.value, next);
        }
    }

    /// Forward an editor event to an expanded editor, writing content edits
    /// back into the field value. Returns the editor's task and whether the
    /// value changed (which marks the tab modified).
    pub(crate) fn update_form_viewer(
        &mut self,
        index: usize,
        message: &iced_code_editor::Message,
    ) -> (iced::Task<iced_code_editor::Message>, bool) {
        let Some(field) = self.form_fields.get_mut(index) else {
            return (iced::Task::none(), false);
        };
        let id = field.id.clone();
        let Some(viewer) = self.form_viewers.get_mut(&id) else {
            return (iced::Task::none(), false);
        };
        let (task, changed) = viewer.update_editor(&mut field.value, message);
        if changed {
            self.modified = true;
        }
        (task, changed)
    }

    /// Drop an expanded viewer (called when its row is deleted).
    pub(crate) fn drop_form_expand(&mut self, id: &str) {
        self.form_viewers.remove(id);
    }
}
