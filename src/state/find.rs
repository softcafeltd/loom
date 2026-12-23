use loom_core::search::{Hit, Query, Slot};
use loom_core::store::Change;

pub(crate) const MAX_HITS: usize = 1_000;

#[derive(Debug, Clone, Default)]
pub(crate) struct FindState {
    pub query: Query,
    pub replacement: String,
    pub hits: Vec<Hit>,
    pub checked: Vec<bool>,
    pub truncated: bool,
    pub message: Option<String>,
    pub undo: Option<Vec<Change>>,
}

impl FindState {
    pub(crate) fn set_hits(&mut self, mut hits: Vec<Hit>) {
        self.truncated = hits.len() > MAX_HITS;
        hits.truncate(MAX_HITS);
        self.checked = vec![true; hits.len()];
        self.hits = hits;
    }

    pub(crate) fn selected_slots(&self) -> Vec<Slot> {
        self.hits
            .iter()
            .zip(&self.checked)
            .filter(|(_, checked)| **checked)
            .map(|(hit, _)| hit.slot.clone())
            .collect()
    }

    pub(crate) fn selected_count(&self) -> usize {
        self.checked.iter().filter(|checked| **checked).count()
    }
}
