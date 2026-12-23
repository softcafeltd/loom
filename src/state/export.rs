use std::sync::Arc;

use loom_core::capture::Capture;

/// An export held back because it contains the values of `names`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingExport {
    pub file_name: String,
    pub title: &'static str,
    pub json: String,
    pub names: Vec<String>,
}

/// The open "Export as HAR" dialog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct HarExport {
    pub include_secrets: bool,
    /// What the capture proxy recorded; `None` exports the history.
    pub captures: Option<Vec<Arc<Capture>>>,
}
