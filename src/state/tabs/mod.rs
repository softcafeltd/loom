mod form_editor;
mod manager;
mod snapshot;
mod text_view;
mod undo;
mod viewer;
mod websocket;

use crate::domain::{
    collection::SavedRequest,
    model::{AuthField, AwsSigV4Auth, DigestAuth},
    oauth2::OAuth2Auth,
    request::{ApiKeyLocation, AuthType, BinaryFile, BodyType, FormField, HttpMethod, KeyValue},
    response::HttpResponse,
};
use crate::jobs::{JobKind, JobManager};
use crate::message::RequestTab;
use crate::state::graphql::GraphqlPanel;
use crate::state::grpc::GrpcPanel;
use crate::state::live::LivePanel;
use crate::state::message_log::{LiveStream, MessageLog};
use crate::state::response_view::{ResponseView, Sent};
use form_editor::EditorText;
use iced::widget::text_editor;
use iced_code_editor::CodeEditor;
use loom_core::domain::protocol::Protocol;
use loom_core::domain::protocol_options::ProtocolOptions;

pub(crate) use form_editor::FormValueEditor;
pub(crate) use manager::TabManager;
pub(crate) use snapshot::TabSnapshot;
pub(crate) use text_view::{
    body_syntax, body_syntax_for, editor_message_edits_content, make_code_editor, page_starts,
};
pub(crate) use undo::{EditKind, EditSnapshot};
#[cfg(test)]
pub(crate) use websocket::{FEED_MESSAGES, WsFeed};
pub(crate) use websocket::{WsFrame, WsMessage, WsState};

/// A rich preview for a binary response body, populated asynchronously once
/// the response arrives (see `AppMsg::SpreadsheetPreviewReady`). `None` means
/// either the response isn't binary, the binary type has no richer preview,
/// or the preview hasn't finished parsing yet.
#[derive(Default)]
pub(crate) enum ResponsePreview {
    #[default]
    None,
    Spreadsheet(Result<crate::services::spreadsheet::ParsedSheet, String>),
}

/// One `test(name, condition)` call's outcome from a test script run.
#[derive(Debug, Clone)]
pub(crate) struct TestResult {
    pub name: String,
    pub passed: bool,
}

/// The field a `{{name}}` completion would be typed into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CompletionField {
    Url,
    /// A param row's value, by row id.
    Param(String),
    /// A header row's value, by row id.
    Header(String),
}

/// An unclosed `{{` being typed: where, and the name typed so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Completion {
    pub field: CompletionField,
    pub typed: String,
}

impl Completion {
    /// The completion for `field` when `before_cursor` ends in an open
    /// placeholder.
    pub(crate) fn at(field: CompletionField, before_cursor: &str) -> Option<Self> {
        loom_core::template::open_placeholder(before_cursor).map(|typed| Self {
            field,
            typed: typed.to_owned(),
        })
    }
}

pub(crate) struct RequestTabState {
    pub id: String,
    pub title: String,
    pub method: HttpMethod,
    pub url: String,
    /// Live content of the URL bar. The bar is a multi-line editor
    /// constrained to one line (see `RequestMsg::UrlEdited`): unlike the old
    /// single-line input it never shapes megabytes on paste, because huge
    /// pastes are routed to import before they can land. `url` stays the
    /// canonical value — every writer goes through `set_url` so the two can
    /// never disagree.
    pub url_editor: text_editor::Content,
    pub headers: Vec<KeyValue>,
    pub params: Vec<KeyValue>,
    pub path_variables: Vec<KeyValue>,
    /// The request's own timeout as typed, in milliseconds; empty or not a
    /// number uses the global timeout.
    pub timeout_text: String,
    /// Whether a redirect response is followed; `None` follows.
    pub follow_redirects: Option<bool>,
    /// The protocol chosen when the request was made; what the tab shows is
    /// [`Self::effective_protocol`].
    pub protocol: Protocol,
    pub protocol_options: ProtocolOptions,
    /// How the request is sent again after a failure; `None` sends once.
    pub retry: Option<loom_core::retry::Retry>,
    pub body_type: BodyType,
    pub body_editor: CodeEditor,
    /// GraphQL variables pane. Holds JSON text; only sent when `body_type` is
    /// `GraphQL` (the query lives in `body_editor`).
    pub graphql_variables_editor: CodeEditor,
    pub form_fields: Vec<FormField>,
    pub binary_file: BinaryFile,
    /// Expanded editors for big form values, by field id. A value too big for
    /// an inline cell gets a preview row; expanding opens one bounded page in
    /// the same code-editor UI as the response viewer, fully editable with
    /// write-back into the field value. Not persisted: entries die with the
    /// tab, and stale ids are harmless (looked up per render).
    pub form_viewers: std::collections::HashMap<String, FormValueEditor>,
    pub auth_type: AuthType,
    pub bearer_token: String,
    pub basic_user: String,
    pub basic_pass: String,
    pub api_key_name: String,
    pub api_key_value: String,
    pub api_key_location: ApiKeyLocation,
    pub cookie_string: String,
    pub cookies: Vec<KeyValue>,
    pub jwt_secret: String,
    pub jwt_subject: String,
    pub jwt_algo: String,
    pub oauth2: OAuth2Auth,
    pub digest: DigestAuth,
    pub aws_sigv4: AwsSigV4Auth,
    pub token_fetch: TokenFetch,
    pub pre_request_editor: CodeEditor,
    pub test_editor: CodeEditor,
    pub checks: loom_core::checks::Checks,
    pub examples: Vec<loom_core::example::SavedExample>,
    pub comparison: Option<crate::state::comparison::Comparison>,
    pub previous_response: Option<HttpResponse>,
    pub active_request_tab: crate::message::RequestTab,
    pub active_response_tab: crate::message::ResponseTab,
    pub response: Option<HttpResponse>,
    /// Display strings for `response`, derived when it is set.
    pub response_view: Option<ResponseView>,
    /// The request last put on the wire, for the loading state and the
    /// failure card.
    pub sent: Option<Sent>,
    /// Whether the failure card shows the raw error.
    pub failure_details_open: bool,
    /// Whether the Request tab shows credential values.
    pub sent_secrets_shown: bool,
    /// What the tab strip shows, refreshed after every update.
    pub strip_label: StripLabel,
    /// The user has worked with this tab (opened it, focused or pasted into
    /// its URL). Until then a lone pristine tab shows the Start card.
    pub revealed: bool,
    pub is_loading: bool,
    pub modified: bool,
    pub body_indent_tabs: bool,
    pub response_editor: CodeEditor,
    pub response_viewer_lines: usize,
    /// `Some(full_len)` when the body shown in `response_editor` is only part
    /// of the real response body (see `set_viewer_content`), so the UI can
    /// say so instead of silently showing partial data.
    pub response_truncated_bytes: Option<usize>,
    /// The full display text (pretty JSON when applicable, else raw), paged
    /// into `response_editor` a page at a time — see `VIEWER_PAGE_BYTES`.
    /// Kept whole so any page is viewable; the editor only ever holds one.
    pub viewer_full: String,
    /// Byte offsets where each viewer page starts (first is always 0).
    /// More than one entry means the body is paged.
    pub viewer_page_starts: Vec<usize>,
    /// Readable-text rendering of an HTML body (`None` for non-HTML).
    /// Set alongside the viewer content; cleared on every new response.
    pub html_fallback_text: Option<String>,
    /// Currently shown page into `viewer_page_starts`.
    pub viewer_page: usize,
    /// Find bar over the whole of `viewer_full` (not just the shown page).
    /// Rescanned in `set_viewer_content`; driven by `ResponseMsg::Search*`.
    pub viewer_search: crate::services::format::BodySearch,
    pub viewer_full_is_json: bool,
    pub viewer_processing: bool,
    pub response_filter: Option<crate::state::response_filter::ResponseFilter>,
    pub response_preview: ResponsePreview,
    /// Results of the last test-script run against this tab's response.
    pub test_results: Vec<TestResult>,
    /// Set if the pre-request or test script itself failed to run (syntax
    /// error, unknown function, etc.) — distinct from a test *assertion*
    /// failing, which shows up as a normal failed `TestResult` instead.
    pub script_error: Option<String>,
    /// `{{names}}` the last send went out with as written, because nothing
    /// in scope defined them after the pre-request scripts ran.
    pub sent_unresolved: Vec<String>,
    /// What held the last send back, until answered.
    pub leak_warning: Vec<loom_core::leaks::Leak>,
    /// Leaks answered with "Send anyway", not asked about again while the
    /// tab keeps causing the same ones.
    pub accepted_leaks: Vec<loom_core::leaks::Leak>,
    /// The `{{name}}` being typed, offered completions under the URL bar.
    pub completion: Option<Completion>,
    /// `print(...)` calls from the last pre-request + test script run,
    /// in order, for debugging a script without needing an assertion.
    pub script_logs: Vec<String>,
    /// `script_logs` joined into one selectable/copyable `text_editor`'s
    /// content — kept in sync wherever `script_logs` is set. A plain `text`
    /// widget can't be selected/copied in this iced version, and there's no
    /// read-only mode, so this is edited-but-ignored: actions apply so the
    /// selection renders correctly, but nothing reads the result back out.
    pub console_editor: text_editor::Content,
    pub ws: WsState,
    pub live: LivePanel,
    pub grpc: GrpcPanel,
    pub graphql: GraphqlPanel,
    pub stream: Option<LiveStream>,
    pub download: Option<crate::state::download::Download>,
    pub saved_as: Option<(String, String)>,
    pub jobs: JobManager,
    pub undo: Vec<EditSnapshot>,
    pub redo: Vec<EditSnapshot>,
    pub last_edit: Option<EditKind>,
    pub headers_bulk: Option<text_editor::Content>,
    pub params_bulk: Option<text_editor::Content>,
    pub show_basic_pass: bool,
}

/// Where fetching an OAuth 2.0 access token for a tab stands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum TokenFetch {
    #[default]
    Idle,
    Fetching,
    Done,
    Failed(String),
}

/// The tab strip's label for one tab: the title fitted to the tab, and the
/// tab's width. `key` identifies the inputs it was derived from, so it is
/// only recomputed when the title, URL or method change.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct StripLabel {
    pub key: u64,
    pub text: String,
    pub width: f32,
    pub cut: bool,
}

impl RequestTabState {
    /// The text of a Digest or AWS Signature field.
    pub(crate) fn auth_slot(&mut self, field: AuthField) -> Option<&mut String> {
        Some(match field {
            AuthField::DigestUser => &mut self.digest.user,
            AuthField::DigestPass => &mut self.digest.pass,
            AuthField::AwsAccessKey => &mut self.aws_sigv4.access_key,
            AuthField::AwsSecretKey => &mut self.aws_sigv4.secret_key,
            AuthField::AwsSessionToken => &mut self.aws_sigv4.session_token,
            AuthField::AwsRegion => &mut self.aws_sigv4.region,
            AuthField::AwsService => &mut self.aws_sigv4.service,
            _ => return None,
        })
    }

    /// The tab as a request: the one conversion from editor state to the
    /// model. Identity is the tab's own; saving sets the collection.
    pub(crate) fn to_request(&self) -> loom_core::domain::model::Request {
        use loom_core::domain::model::{
            ApiKeyAuth, AuthSettings, BasicAuth, BearerAuth, BodySettings, CookieAuth, JwtAuth,
            Request, Scripts,
        };
        Request {
            id: self.id.clone().into(),
            collection_id: String::new().into(),
            group_id: None,
            sort_order: 0,
            name: self.title.clone(),
            method: self.method.clone(),
            url: self.url.clone(),
            params: self.params.clone(),
            headers: self.headers.clone(),
            body: BodySettings {
                kind: self.body_type.clone().into(),
                text: self.body_editor.content(),
                graphql_variables: self.graphql_variables_editor.content(),
                form: self.form_fields.clone(),
                binary: self.binary_file.clone(),
            },
            auth: AuthSettings {
                active: self.auth_type.clone().into(),
                basic: BasicAuth {
                    user: self.basic_user.clone(),
                    pass: self.basic_pass.clone(),
                },
                bearer: BearerAuth {
                    token: self.bearer_token.clone(),
                },
                api_key: ApiKeyAuth {
                    name: self.api_key_name.clone(),
                    value: self.api_key_value.clone(),
                    location: self.api_key_location,
                },
                cookie: CookieAuth {
                    cookies: self.cookie_string.clone(),
                },
                jwt: JwtAuth {
                    secret: self.jwt_secret.clone(),
                    subject: self.jwt_subject.clone(),
                },
                oauth2: self.oauth2.clone(),
                digest: self.digest.clone(),
                aws_sigv4: self.aws_sigv4.clone(),
            },
            script_cookies: self.cookies.clone(),
            scripts: Scripts {
                pre_request: self.pre_request_editor.content(),
                test: self.test_editor.content(),
            },
            path_variables: self.path_variables.clone(),
            timeout_ms: self.timeout_ms(),
            follow_redirects: self.follow_redirects,
            protocol: self.protocol,
            protocol_options: self.protocol_options.clone(),
            retry: self.retry,
            checks: self.checks.clone(),
            examples: self.examples.clone(),
        }
    }

    /// The request's own timeout, when `timeout_text` holds a positive
    /// number of milliseconds.
    pub(crate) fn timeout_ms(&self) -> Option<u64> {
        self.timeout_text
            .trim()
            .parse::<u64>()
            .ok()
            .filter(|ms| *ms > 0)
    }

    /// Never saved, no URL, no edits, no response.
    pub(crate) fn is_pristine(&self) -> bool {
        self.saved_as.is_none()
            && self.url.trim().is_empty()
            && !self.modified
            && self.response.is_none()
    }

    /// Show `resp` and derive what the header and failure card say.
    pub(crate) fn set_response(&mut self, resp: HttpResponse, timeout_ms: u64) {
        let elapsed = self
            .sent
            .as_ref()
            .map_or_else(Default::default, |s| s.started.elapsed());
        self.response_view = Some(ResponseView::of(
            &resp,
            self.sent.as_ref(),
            elapsed,
            timeout_ms,
        ));
        self.previous_response = self
            .response
            .take()
            .filter(|old| old.error.is_none() && !old.is_binary && !old.body_stored);
        self.failure_details_open = false;
        self.sent_secrets_shown = false;
        self.response = Some(resp);
    }

    pub(crate) fn new() -> Self {
        Self::from_parts(EditorText::EMPTY)
    }

    /// A fresh tab whose editors open on `text`. Every editor is built here
    /// and only here: each one costs font measurement, so building one only
    /// to replace it doubles the cost of opening a tab.
    fn from_parts(text: EditorText<'_>) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            title: "New Request".to_owned(),
            method: HttpMethod::Get,
            url_editor: text_editor::Content::with_text(&text.url),
            url: text.url,
            headers: Vec::new(),
            params: Vec::new(),
            path_variables: Vec::new(),
            timeout_text: String::new(),
            follow_redirects: None,
            protocol: Protocol::Http,
            protocol_options: ProtocolOptions::default(),
            retry: None,
            body_type: BodyType::None,
            body_editor: make_code_editor(text.body, text.body_syntax),
            graphql_variables_editor: make_code_editor(text.graphql_variables, "json"),
            form_fields: Vec::new(),
            binary_file: BinaryFile::default(),
            form_viewers: std::collections::HashMap::new(),
            auth_type: AuthType::None,
            bearer_token: String::new(),
            basic_user: String::new(),
            basic_pass: String::new(),
            api_key_name: String::new(),
            api_key_value: String::new(),
            api_key_location: ApiKeyLocation::Header,
            cookie_string: String::new(),
            cookies: Vec::new(),
            jwt_secret: String::new(),
            jwt_subject: String::new(),
            jwt_algo: "HS256".to_owned(),
            oauth2: OAuth2Auth::default(),
            digest: DigestAuth::default(),
            aws_sigv4: AwsSigV4Auth::default(),
            token_fetch: TokenFetch::Idle,
            pre_request_editor: make_code_editor(text.pre_request_script, "js"),
            test_editor: make_code_editor(text.test_script, "js"),
            checks: loom_core::checks::Checks::default(),
            examples: Vec::new(),
            comparison: None,
            previous_response: None,
            active_request_tab: crate::message::RequestTab::Params,
            active_response_tab: crate::message::ResponseTab::Body,
            ws: WsState::default(),
            live: LivePanel::default(),
            grpc: GrpcPanel::default(),
            graphql: GraphqlPanel::default(),
            stream: None,
            download: None,
            response: None,
            response_view: None,
            sent: None,
            failure_details_open: false,
            sent_secrets_shown: false,
            strip_label: StripLabel::default(),
            revealed: false,
            is_loading: false,
            modified: false,
            body_indent_tabs: false,
            response_editor: make_code_editor("", "txt"),
            response_viewer_lines: 0,
            response_truncated_bytes: None,
            viewer_full: String::new(),
            viewer_page_starts: Vec::new(),
            html_fallback_text: None,
            viewer_page: 0,
            viewer_search: crate::services::format::BodySearch::default(),
            viewer_full_is_json: false,
            viewer_processing: false,
            response_filter: None,
            response_preview: ResponsePreview::default(),
            test_results: Vec::new(),
            script_error: None,
            sent_unresolved: Vec::new(),
            leak_warning: Vec::new(),
            accepted_leaks: Vec::new(),
            completion: None,
            script_logs: Vec::new(),
            console_editor: text_editor::Content::new(),
            saved_as: None,
            jobs: JobManager::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: None,
            headers_bulk: None,
            params_bulk: None,
            show_basic_pass: false,
        }
    }

    /// Set the URL and rebuild the bar content to match. Use for every
    /// programmatic replacement (import, param sync, restore) — cursor reset
    /// is correct there. Per-keystroke typing must NOT go through here: it
    /// performs into the existing editor so the cursor survives.
    pub(crate) fn set_url(&mut self, url: String) {
        self.url = url;
        self.url_editor = text_editor::Content::with_text(&self.url);
        self.path_variables =
            crate::domain::request::sync_path_variables(&self.url, &self.path_variables);
    }

    /// Replaces `script_logs` wholesale and rebuilds `console_editor` to match.
    pub(crate) fn set_script_logs(&mut self, logs: Vec<String>) {
        self.console_editor = text_editor::Content::with_text(&logs.join("\n"));
        self.script_logs = logs;
    }

    /// Appends to `script_logs` (e.g. a test script's logs on top of a
    /// pre-request script's) and rebuilds `console_editor` to match.
    pub(crate) fn extend_script_logs(&mut self, logs: Vec<String>) {
        self.script_logs.extend(logs);
        self.console_editor = text_editor::Content::with_text(&self.script_logs.join("\n"));
    }

    pub(crate) fn reset_body_editor(&mut self, text: &str) {
        let syntax = body_syntax_for(&self.body_type, text);
        let indent = if self.body_indent_tabs {
            iced_code_editor::IndentStyle::Tab
        } else {
            iced_code_editor::IndentStyle::Spaces(4)
        };
        let mut ed = make_code_editor(text, syntax);
        ed.set_indent_style(indent);
        self.body_editor = ed;
    }

    /// Replace the whole body through the editor's edit history (select-all +
    /// paste) so the change stays undoable, instead of rebuilding the editor.
    pub(crate) fn replace_body_text(
        &mut self,
        text: String,
    ) -> iced::Task<iced_code_editor::Message> {
        if text.is_empty() {
            self.reset_body_editor(&text);
            return iced::Task::none();
        }
        // This path deliberately keeps the existing editor so the change stays
        // undoable — which also means it keeps the editor's *construction-time*
        // syntax. Re-evaluate it against the incoming text, or replacing a text
        // body with JSON (Format, curl import, a script setting the body) would
        // leave it tokenized as plain text.
        self.body_editor
            .set_syntax(body_syntax_for(&self.body_type, &text));
        let _ = self
            .body_editor
            .update(&iced_code_editor::Message::SelectAll);
        self.body_editor
            .update(&iced_code_editor::Message::Paste(text))
    }

    /// Re-applies the current palette to **every** code editor this tab owns.
    ///
    /// All of them must be included. This used to re-theme only `body_editor` and
    /// `response_editor`, so after a theme change the two Scripts-tab editors
    /// kept rendering with the previous palette — wrong background, gutter and
    /// selection colours — until the app was restarted and they were rebuilt
    /// from the persisted theme.
    pub(crate) fn sync_editor_themes(&mut self) {
        let style = crate::ui::theme::Palette::code_editor_style();
        for editor in [
            &mut self.body_editor,
            &mut self.graphql_variables_editor,
            &mut self.response_editor,
            &mut self.pre_request_editor,
            &mut self.test_editor,
        ] {
            editor.set_theme(style);
        }
        for viewer in self.form_viewers.values_mut() {
            viewer.apply_theme(style);
        }
        self.check_query();
    }

    /// The log the tab shows.
    pub(crate) fn log_mut(&mut self) -> Option<&mut MessageLog> {
        if self.protocol.is_live() {
            self.live.session.as_mut().map(|session| &mut session.log)
        } else {
            self.stream.as_mut().map(|stream| &mut stream.log)
        }
    }

    pub(crate) fn log(&self) -> Option<&MessageLog> {
        if self.protocol.is_live() {
            self.live.session.as_ref().map(|session| &session.log)
        } else {
            self.stream.as_ref().map(|stream| &stream.log)
        }
    }

    /// Before a send: the last stream is gone, and so is its tab.
    pub(crate) fn forget_stream(&mut self) {
        self.stream = None;
        if self.active_response_tab == crate::message::ResponseTab::Events {
            self.active_response_tab = crate::message::ResponseTab::Body;
        }
    }

    pub(crate) fn effective_protocol(&self) -> Protocol {
        self.protocol.or_from_url(&self.url)
    }

    /// The part of the request that is shown. A gRPC call has no params; the
    /// method it calls is in their place.
    pub(crate) fn shown_request_tab(&self) -> &RequestTab {
        match self.active_request_tab {
            RequestTab::Params if self.protocol == Protocol::Grpc => &RequestTab::Grpc,
            _ => &self.active_request_tab,
        }
    }

    /// The method, or the protocol's badge when it has no methods.
    pub(crate) fn method_label(&self) -> &'static str {
        self.effective_protocol()
            .badge()
            .unwrap_or_else(|| self.method.as_str())
    }

    pub(crate) fn from_saved(req: &SavedRequest) -> Self {
        let (url, params) = crate::domain::request::reconcile_url_params(&req.url, &req.params);
        Self {
            title: req.name.clone(),
            method: req.method.clone(),
            headers: req.headers.clone(),
            params,
            path_variables: crate::domain::request::with_declared_path_variables(
                &req.url,
                &req.path_variables,
            ),
            timeout_text: req.timeout_ms.map(|ms| ms.to_string()).unwrap_or_default(),
            follow_redirects: req.follow_redirects,
            protocol: req.protocol,
            protocol_options: req.protocol_options.clone(),
            live: LivePanel::of(&req.protocol_options),
            retry: req.retry,
            body_type: req.body_type.clone().resolve_form(&req.form_data_fields),
            form_fields: req.form_data_fields.clone(),
            binary_file: req.binary_file.clone(),
            auth_type: req.auth_type.clone(),
            bearer_token: req.bearer_token.clone(),
            basic_user: req.basic_user.clone(),
            basic_pass: req.basic_pass.clone(),
            api_key_name: req.api_key_name.clone(),
            api_key_value: req.api_key_value.clone(),
            api_key_location: req.api_key_location,
            cookie_string: req.cookie_string.clone(),
            cookies: req.cookies.clone(),
            jwt_secret: req.jwt_secret.clone(),
            jwt_subject: req.jwt_subject.clone(),
            jwt_algo: req.jwt_algo.clone(),
            oauth2: req.oauth2.clone(),
            digest: req.digest.clone(),
            aws_sigv4: req.aws_sigv4.clone(),
            checks: req.checks.clone(),
            examples: req.examples.clone(),
            saved_as: Some((req.collection_id.clone(), req.id.clone())),
            ..Self::from_parts(EditorText {
                url,
                body: &req.body,
                body_syntax: body_syntax_for(&req.body_type, &req.body),
                graphql_variables: &req.graphql_variables,
                pre_request_script: &req.pre_request_script,
                test_script: &req.test_script,
            })
        }
    }

    /// Shows `req` as saved in place of the request this tab edits. The tab
    /// itself stays: its id (which in-flight responses are routed by), the
    /// open panels, the response and its viewer, a live socket and running
    /// jobs.
    pub(crate) fn reload_saved(&mut self, req: &SavedRequest) {
        let old = std::mem::replace(self, Self::from_saved(req));
        self.id = old.id;
        self.active_request_tab = old.active_request_tab;
        self.active_response_tab = old.active_response_tab;
        self.response = old.response;
        self.response_view = old.response_view;
        self.sent = old.sent;
        self.failure_details_open = old.failure_details_open;
        self.sent_secrets_shown = old.sent_secrets_shown;
        self.revealed = old.revealed;
        self.is_loading = old.is_loading;
        self.body_indent_tabs = old.body_indent_tabs;
        self.response_editor = old.response_editor;
        self.response_viewer_lines = old.response_viewer_lines;
        self.response_truncated_bytes = old.response_truncated_bytes;
        self.viewer_full = old.viewer_full;
        self.viewer_page_starts = old.viewer_page_starts;
        self.html_fallback_text = old.html_fallback_text;
        self.viewer_page = old.viewer_page;
        self.viewer_search = old.viewer_search;
        self.viewer_full_is_json = old.viewer_full_is_json;
        self.viewer_processing = old.viewer_processing;
        self.response_filter = old.response_filter;
        self.comparison = old.comparison;
        self.previous_response = old.previous_response;
        self.response_preview = old.response_preview;
        self.test_results = old.test_results;
        self.script_error = old.script_error;
        self.sent_unresolved = old.sent_unresolved;
        self.leak_warning = old.leak_warning;
        self.accepted_leaks = old.accepted_leaks;
        self.script_logs = old.script_logs;
        self.console_editor = old.console_editor;
        self.ws = old.ws;
        self.live.wants_ack = old.live.wants_ack;
        self.live.session = old.live.session;
        self.grpc = old.grpc;
        self.graphql = old.graphql;
        self.stream = old.stream;
        self.jobs = old.jobs;
        self.jobs.cancel(JobKind::Format);
        self.show_basic_pass = old.show_basic_pass;
        self.token_fetch = old.token_fetch;
    }
}

#[cfg(test)]
mod timeout_tests {
    use super::*;

    #[test]
    fn the_own_timeout_survives_save_open_and_a_session_restart() {
        let mut tab = RequestTabState::new();
        assert_eq!(tab.timeout_ms(), None);
        tab.timeout_text = "2500".into();
        let saved: SavedRequest = tab.to_request().into();
        assert_eq!(saved.timeout_ms, Some(2500));
        let json = serde_json::to_value(&saved).unwrap();
        assert_eq!(json["timeout_ms"], 2500);
        let reopened = RequestTabState::from_saved(&serde_json::from_value(json).unwrap());
        assert_eq!(reopened.timeout_text, "2500");

        let restored = RequestTabState::from_snapshot(TabSnapshot::from(&tab));
        assert_eq!(restored.timeout_ms(), Some(2500));

        tab.timeout_text = String::new();
        let saved: SavedRequest = tab.to_request().into();
        assert!(
            serde_json::to_value(&saved)
                .unwrap()
                .get("timeout_ms")
                .is_none(),
            "no timeout writes nothing"
        );
        tab.timeout_text = "0".into();
        assert_eq!(tab.timeout_ms(), None);
    }

    #[test]
    fn not_following_redirects_survives_save_open_and_a_session_restart() {
        let mut tab = RequestTabState::new();
        let saved: SavedRequest = tab.to_request().into();
        assert!(
            serde_json::to_value(&saved)
                .unwrap()
                .get("follow_redirects")
                .is_none()
        );
        tab.follow_redirects = Some(false);
        let saved: SavedRequest = tab.to_request().into();
        assert!(!saved.resolve(None).follow_redirects);
        let reopened = RequestTabState::from_saved(
            &serde_json::from_value(serde_json::to_value(&saved).unwrap()).unwrap(),
        );
        assert_eq!(reopened.follow_redirects, Some(false));
        let restored = RequestTabState::from_snapshot(TabSnapshot::from(&tab));
        assert_eq!(restored.follow_redirects, Some(false));
    }
}
