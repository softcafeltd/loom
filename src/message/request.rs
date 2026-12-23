use super::sidebar::ExampleMockField;
use loom_core::domain::protocol::Protocol;

/// A file read for a form upload.
#[derive(Debug, Clone)]
pub(crate) struct PickedFile {
    pub name: String,
    pub base64: String,
}

impl PickedFile {
    /// Size of the file itself, not of its base64 text.
    pub(crate) fn size(&self) -> usize {
        let padding = self.base64.bytes().rev().take_while(|&b| b == b'=').count();
        self.base64.len() / 4 * 3 - padding
    }
}

#[derive(Debug, Clone)]
pub(crate) enum RequestMsg {
    UrlChanged(String),
    /// Actions from the URL bar editor. The bar performs nothing itself —
    /// the handler decides per action (see `handle`), which is what lets
    /// huge pastes route to import without ever entering the widget.
    UrlEdited(iced::widget::text_editor::Action),
    MethodChanged(crate::domain::request::HttpMethod),
    TabSelected(RequestTab),
    // Headers
    // Header and param rows go by id: an index from the last frame points
    // at another row once one before it is removed.
    HeaderToggled(String),
    HeaderKeyChanged(String, String),
    HeaderValueChanged(String, String),
    HeaderDescriptionChanged(String, String),
    HeaderAdded,
    HeaderRemoved(String),
    /// Typing into the headers table's placeholder row adds a row.
    HeaderAppended(KvField, String),
    HeadersBulkToggle,
    HeadersBulkEdited(iced::widget::text_editor::Action),
    // Params
    ParamToggled(String),
    ParamKeyChanged(String, String),
    ParamValueChanged(String, String),
    ParamDescriptionChanged(String, String),
    ParamAdded,
    ParamRemoved(String),
    /// Typing into the params table's placeholder row adds a row.
    ParamAppended(KvField, String),
    ParamsBulkToggle,
    ParamsBulkEdited(iced::widget::text_editor::Action),
    // Path variables: rows follow the `:name` segments of the URL, so there
    // is no add or remove.
    PathVariableToggled(String),
    PathVariableValueChanged(String, String),
    PathVariableDescriptionChanged(String, String),
    /// A cell the user cannot edit.
    Noop,
    // Body
    BodyTypeChanged(crate::domain::request::BodyType),
    BodyEdited(iced_code_editor::Message),
    GraphQLVariablesEdited(iced_code_editor::Message),
    FormFieldAdded,
    FormFieldRemoved(usize),
    FormFieldKeyChanged(usize, String),
    FormFieldValueChanged(usize, String),
    /// Toggle the expanded (paged) editor for a big form value.
    FormValueExpandToggled(usize),
    FormValuePagePrev(usize),
    FormValuePageNext(usize),
    /// Editor events from an expanded form editor. Content edits write back
    /// into the field value at once (see `FormValueEditor::update_editor`).
    FormValueEdited(usize, iced_code_editor::Message),
    /// Copy a form field's full value to the clipboard.
    FormValueCopy(usize),
    /// URL-bar input too large to be a URL and not a recognized command.
    /// Dropped (the old URL is kept) so megabytes can never sit in the
    /// single-line input and freeze its per-grapheme layout every frame.
    /// Carries the rejected byte length for the status message.
    OversizedUrlRejected(usize),
    // Auth
    AuthTypeChanged(String),
    BearerTokenChanged(String),
    BasicUserChanged(String),
    BasicPassChanged(String),
    ApiKeyNameChanged(String),
    ApiKeyValueChanged(String),
    ApiKeyLocationChanged(String),
    CookieStringChanged(String),
    ToggleBasicPassVisibility,
    ExampleRename {
        id: String,
        name: String,
    },
    ExampleMockEdited {
        id: String,
        field: ExampleMockField,
        text: String,
    },
    ExampleDelete(String),
    ExampleOpen(String),
    // JWT auth
    JwtSecretChanged(String),
    JwtSubjectChanged(String),
    JwtAlgoChanged(String),
    // OAuth 2.0 auth
    OAuth2Edited(crate::domain::oauth2::OAuth2Field, String),
    AuthEdited(crate::domain::model::AuthField, String),
    OAuth2GrantChanged(String),
    FetchOAuth2Token,
    // Form file upload
    FormFieldTypeToggled(usize),
    FormFieldPickFile(usize), // open file dialog for row index
    BinaryPickFile,
    /// A file read for form field `field_id` of tab `tab_id`, or why it
    /// couldn't be.
    FormFieldFilePicked {
        tab_id: String,
        field_id: String,
        /// The path a pasted command named the file by; `None` when it was
        /// picked in the file dialog.
        pasted_path: Option<String>,
        file: Result<PickedFile, String>,
    },
    // Scripts
    PreRequestScriptEdited(iced_code_editor::Message),
    TestScriptEdited(iced_code_editor::Message),
    // WebSocket
    WsConnect,
    WsDisconnect,
    WsMessageChanged(String),
    WsSend,
    // Tabs
    NewTab,
    NewTabFor(Protocol),
    /// By tab id: an index would point at another tab once an earlier
    /// close lands.
    CloseTab(String),
    CloseCurrentTab,
    /// Close every tab but this one; `None` keeps the active tab.
    CloseOtherTabs(Option<String>),
    CloseTabsToRight(String),
    CloseAllTabs,
    /// Open an unsaved copy of this tab's draft next to it.
    DuplicateTab(String),
    ConfirmCloseTab,
    CancelCloseTab,
    SwitchTab(usize),
    // Actions
    Send,
    Abort,
    UnresolvedNoticeDismissed,
    LeakAccepted,
    LeakDismissed,
    /// The request's own timeout field, as typed.
    TimeoutChanged(String),
    FollowRedirectsToggled(bool),
    RetryEdited(RetryEdit),
    CheckAdd,
    CheckEdit(String, CheckEdit),
    ExtractAdd,
    ExtractEdit(String, ExtractEdit),
    /// A `{{name}}` completion was picked for the field being typed in.
    CompletionChosen(String),
    CompletionDismissed,
    Undo,
    Redo,
    SaveRequest,
    /// Save the tab as a new request, picked in the Save dialog.
    SaveRequestAs,
    ImportCurl(String),
    ImportHttpie(String),
    /// A command parsed off the UI thread (clipboard/file import, or a large
    /// URL-bar paste). Applied exactly like a synchronous import; carries the
    /// original byte length for the paste-guard check.
    ImportCommandParsed {
        /// The tab the command was pasted into; the user may have switched
        /// tabs while it parsed.
        tab_id: String,
        parsed: crate::services::curl::ParsedCurl,
        cmd_len: usize,
    },
    /// A background command parse died before producing a result.
    ImportCommandFailed(String),
    /// Import dialog (clipboard/file path that never puts megabytes through
    /// a text widget — see `URL_GUARD_LEN`).
    OpenImportDialog,
    CloseImportDialog,
    ImportFromClipboard,
    ImportClipboardText(Option<String>),
    ImportFromFile,
    /// The picked file's name and its bytes, or why they couldn't be read.
    ImportFileReady(Option<(String, Result<Vec<u8>, String>)>),
    ExportCurl,
    OpenCodeDialog,
    CodeLangChanged(crate::services::codegen::Lang),
    /// The cURL dialog's "keep {{variables}}" toggle.
    CurlKeepVariablesToggled,
    CloseCurlModal,
    CopyCurlToClipboard,
    /// Pointer, scroll and selection in the read-only generated-code viewer.
    CodeViewerEdited(iced_code_editor::Message),
    FormatBody,
    ToggleBodyIndentStyle,
    CommentToggle,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub(crate) enum RequestTab {
    #[default]
    Params,
    Headers,
    Body,
    Auth,
    Scripts,
    Checks,
    Examples,
    Settings,
    WebSocket,
    Grpc,
}

/// A change to the Retry section of a request's Settings.
#[derive(Debug, Clone)]
pub(crate) enum RetryEdit {
    Enabled(bool),
    /// The number of retries as typed.
    Count(String),
    /// The delay in milliseconds as typed.
    DelayMs(String),
    Exponential(bool),
    Network(bool),
    ServerErrors(bool),
    RateLimits(bool),
}

#[derive(Debug, Clone)]
pub(crate) enum CheckEdit {
    Toggle,
    Remove,
    Kind(String),
    Arg(String),
    Op(loom_core::checks::Op),
    Expected(String),
}

#[derive(Debug, Clone)]
pub(crate) enum ExtractEdit {
    Toggle,
    Remove,
    Kind(String),
    Arg(String),
    Scope(loom_core::checks::VariableScope),
    Name(String),
}

/// A cell of a key-value table's placeholder row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KvField {
    Key,
    Value,
}
