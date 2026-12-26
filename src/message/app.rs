use crate::services::http::HttpResult;

/// The dropdown menus of the main panes. At most one is open at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuId {
    BodyType,
    Method,
    UrlActions,
    Environment,
    OpenTabs,
    /// The collections sidebar's "New" menu.
    SidebarNew,
    /// Value suggestions for the header in this row.
    HeaderSuggestions(usize),
    /// Settings → Appearance → Interface zoom.
    SettingsZoom,
    /// The right-click menu of the tab at this index in the strip.
    Tab(usize),
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum LayoutMsg {
    ZoomIn,
    ZoomOut,
    ZoomReset,
    /// Drag on the sidebar/main-area splitter: new sidebar width.
    SidebarWidthChanged(f32),
    /// Drag on the request/response splitter: the request pane's new width
    /// (side by side) or height (stacked), in px.
    RequestPaneResized(f32),
}

/// The custom title row and window frame.
#[derive(Debug, Clone, Copy)]
pub(crate) enum WindowMsg {
    /// A press on empty title-row space: move the window.
    Drag,
    /// A press on the resize border.
    DragResize(iced::window::Direction),
    ToggleMaximize,
    Minimize,
    /// The close button: goes through the same path as a close request.
    Close,
    Resized(iced::Size),
    MaximizedChanged(bool),
    /// Settings → General → "Use system title bar".
    SystemTitleBarToggled,
}

#[derive(Debug, Clone)]
pub(crate) enum AppMsg {
    HttpResponse {
        generation: u64,
        result: Box<HttpResult>,
    },

    /// Something happened on the event stream a send opened.
    StreamUpdate {
        generation: u64,
        tab_id: String,
        stop: tokio_util::sync::CancellationToken,
        update: loom_http::StreamUpdate,
    },

    /// More of a response body reached its file.
    DownloadProgress {
        generation: u64,
        tab_id: String,
        progress: loom_http::Progress,
    },

    /// The pre-request scripts of a send finished, off the UI thread.
    PreRequestDone {
        refreshed: Option<Box<loom_core::run::Refreshed>>,
        generation: u64,
        tab_id: String,
        collection_id: Option<String>,
        request: Box<crate::domain::model::Request>,
        env: Option<crate::domain::environment::AppEnvironment>,
        scripts: Box<loom_core::script::ScriptsOutcome>,
    },

    /// The test scripts for a response finished, off the UI thread.
    TestsDone {
        generation: u64,
        tab_id: String,
        collection_id: Option<String>,
        env: Option<crate::domain::environment::AppEnvironment>,
        scripts: Box<loom_core::script::ScriptsOutcome>,
    },

    OAuth2TokenFetched {
        generation: u64,
        tab_id: String,
        result: Result<loom_core::domain::oauth2::TokenSet, String>,
    },

    ViewerReady {
        generation: u64,
        tab_id: String,
        content_text: String,
        is_json: bool,
    },

    Formatted {
        generation: u64,
        tab_id: String,
        target: FormatTarget,
        text: String,
    },

    SpreadsheetPreviewReady {
        generation: u64,
        tab_id: String,
        result: Result<crate::services::spreadsheet::ParsedSheet, String>,
    },

    FocusNextField,
    FocusPreviousField,
    /// Open `MenuId`, or close it if it is the open one.
    MenuToggled(MenuId),
    /// Close whichever menu is open.
    MenuDismissed,
    /// The tab strip scrolled: offset, visible width and content width.
    TabStripScrolled {
        offset: f32,
        viewport: f32,
        content: f32,
    },
    /// Window is closing — persist session before the process exits.
    WindowCloseRequested(iced::window::Id),
    AutoSaveSession,
    CopyText(String),
    Frame(iced::time::Instant),
    SplashSkipped,
    /// A status-bar toast timed out. Carries the text it was shown for, so a
    /// newer message that replaced it in the meantime is left alone.
    DismissStatus(String),
    /// Ctrl+L: move keyboard focus to the URL bar.
    FocusUrlBar,
    /// Ctrl+Tab / Ctrl+Shift+Tab (and Ctrl+PageDown/PageUp): step to the
    /// next (+1) or previous (-1) open tab, wrapping around.
    CycleTab(i8),
    /// A queued storage write failed once it reached the database.
    StoreFailed(String),
    /// Saving tab `tab_id` as a request failed once it reached the database.
    RequestSaveFailed {
        tab_id: String,
        error: String,
    },
    Noop,
}

/// Which buffer a background [`AppMsg::Formatted`] result should be written to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FormatTarget {
    RequestBody,
}
