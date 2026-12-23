#[derive(Debug, Clone)]
pub(crate) enum ResponseMsg {
    TabSelected(ResponseTab),
    CopyBody,
    /// Save the raw bytes of the current binary response to a file.
    SaveBody,
    /// Result of `SaveBody`; `Ok` carries the written path.
    BodySaved(Result<String, String>),
    /// Choose a file for the whole of a response too large to keep, then
    /// send the request again into it.
    SaveWhole,
    SaveWholeTo {
        tab_id: String,
        path: std::path::PathBuf,
    },
    /// Render the current HTML response in the system browser.
    OpenBodyInBrowser,
    /// Result of `OpenBodyInBrowser`.
    BodyOpened(Result<(), String>),
    ViewerEdited(iced_code_editor::Message),
    ConsoleEdited(iced::widget::text_editor::Action),
    /// Step the response viewer one page (see `page_starts` in state/tabs).
    ViewerPagePrev,
    ViewerPageNext,
    /// Open (or re-focus) the body find bar — the toolbar button, or Ctrl+F
    /// in the viewer. Searches the whole body, not just the shown page.
    SearchOpen,
    SearchClose,
    SearchQueryChanged(String),
    SearchToggleCase,
    /// Enter / F3 and Shift+Enter / Shift+F3: step matches, wrapping.
    SearchNext,
    SearchPrev,
    /// Show or hide the raw error on the failure card.
    FailureDetailsToggled,
    /// Show or hide credential values on the Request tab.
    SentSecretsToggled,
    /// Copy the sent request as HTTP text, credentials as shown.
    CopySentRequest,
    FilterOpen,
    FilterClose,
    FilterChanged(String),
    FilterDone {
        tab_id: String,
        generation: u64,
        result: Result<loom_core::json_path::Filtered, loom_core::json_path::FilterError>,
    },
    FilterEdited(iced_code_editor::Message),
    CopyFilterPath,
    CheckFilterValue,
    SaveExample,
    CompareStart(CompareSource),
    CompareDone {
        tab_id: String,
        generation: u64,
        result: Result<loom_core::diff::Diff, String>,
    },
    CompareToggleNormalised,
    CompareClose,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CompareSource {
    Previous,
    Example(String),
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub(crate) enum ResponseTab {
    #[default]
    Body,
    Events,
    Headers,
    Cookies,
    Tests,
    Diff,
    Request,
}
