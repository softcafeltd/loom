use std::sync::Arc;

use loom_core::capture::Capture;

/// An export that waits for an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingExport {
    pub file_name: String,
    pub title: &'static str,
    pub text: String,
    /// Names of the secrets whose values are in `text`.
    pub secrets: Vec<String>,
    /// What the format can't hold.
    pub lost: Vec<String>,
}

/// The open "Export as HAR" dialog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct HarExport {
    pub include_secrets: bool,
    /// What the capture proxy recorded; `None` exports the history.
    pub captures: Option<Vec<Arc<Capture>>>,
}
