use loom_http::ReqwestTransport;
use loom_http::grpc::GrpcClient;
use std::cell::OnceCell;
use std::collections::HashMap;
use std::path::PathBuf;

use iced::{Element, Size};

use crate::{
    domain::{
        collection::{Collection, SavedRequest},
        environment::AppEnvironment,
        history::HistorySummary,
    },
    message::Message,
    state::{sidebar::SidebarState, tabs::TabManager},
};

mod boot;
mod request_ops;
mod scripting;
mod session;
pub(crate) mod specs;
mod store;
mod subscription;
use crate::ui::widgets::var_suggest::VarItem;
use loom_core::domain::environment::{Scope, layered_with_globals, lookup};
use loom_core::domain::variable::Variable;
pub(crate) mod tree;
pub(crate) mod update;

/// Transient state of the main window's chrome. Never persisted.
#[derive(Debug, Default)]
pub(crate) struct Chrome {
    pub open_menu: Option<crate::message::MenuId>,
    pub maximized: bool,
    /// The window's logical size, once known.
    pub window: Option<iced::Size>,
    /// The tab strip's horizontal scroll, for its edge fades.
    pub strip: StripScroll,
    /// Copy as cURL keeps `{{variables}}` instead of filling them in.
    pub curl_keep_variables: bool,
    /// The language the Generate code dialog opens in.
    pub code_lang: crate::services::codegen::Lang,
}

/// Where the tab strip is scrolled to, as last reported by the strip.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct StripScroll {
    pub offset: f32,
    pub viewport: f32,
    pub content: f32,
}

/// Window and layout preferences kept in the session.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct WindowPrefs {
    /// Native decorations instead of the custom title row.
    pub system_title_bar: bool,
    /// Request pane width side by side, in px.
    pub request_width: Option<f32>,
    /// Request pane height when stacked, in px.
    pub request_height: Option<f32>,
}

impl WindowPrefs {
    /// A fresh install: the default geometry, set explicitly so every saved
    /// session carries the sizes.
    pub(crate) fn fresh() -> Self {
        WindowPrefs {
            system_title_bar: false,
            request_width: Some(crate::ui::theme::REQUEST_PANE.width),
            request_height: Some(crate::ui::theme::REQUEST_PANE.height),
        }
    }
}

/// Request timeouts below this are taken as a mistake.
const MIN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(1);

pub(crate) struct AppState {
    pub tabs: TabManager,
    pub chrome: Chrome,
    pub window_prefs: WindowPrefs,
    pub sidebar: SidebarState,
    pub collections: Vec<Collection>,
    /// Folder nodes under collections — `Collection → Backend → Resource`.
    /// Flat list; tree shape comes from each group's parent.
    pub groups: Vec<crate::domain::group::Group>,
    pub requests: HashMap<String, Vec<SavedRequest>>,
    pub history: Vec<HistorySummary>,
    pub environments: Vec<AppEnvironment>,
    /// The workspace's global `{{variables}}`, under every collection's.
    pub globals: Vec<crate::domain::variable::Variable>,
    /// The API specs collections are checked against, one at most per collection.
    pub api_specs: Vec<crate::domain::api_spec::ApiSpec>,
    /// GraphQL schemas in use, by the endpoint they were fetched for.
    pub graphql_schemas: std::collections::HashMap<
        crate::state::graphql::SchemaKey,
        std::sync::Arc<crate::state::graphql::LoadedSchema>,
    >,
    pub flows: Vec<loom_core::flow::Flow>,
    pub mocks: Vec<loom_core::mock::Mock>,
    /// Each collection's spec, read and ready to check responses with.
    pub contracts: HashMap<String, loom_core::contract::ContractHandle>,
    /// The recorded responses runs compare with, by request and environment id.
    pub baselines: HashMap<(String, String), loom_core::baseline::StoredBaseline>,
    pub http_client: OnceCell<reqwest::Client>,
    pub grpc_client: OnceCell<GrpcClient>,
    /// The storage thread; `None` when the database couldn't be opened.
    pub store: Option<store::Store>,
    /// Keeps other Loom processes from writing `data_dir` while this one
    /// runs.
    pub _data_lock: Option<crate::services::storage::DataDirLock>,
    pub data_dir: PathBuf,
    /// What the administrator of this computer allows.
    pub policy: std::sync::Arc<loom_core::policy::Policy>,
    pub status_message: Option<String>,
    /// Why the database couldn't be opened. The app then runs on memory
    /// alone, and the status bar says so for as long as it runs.
    pub storage_error: Option<String>,
    /// The modified tab waiting on the discard confirmation, by id.
    pub close_confirm_tabs: Vec<String>,
    pub git_restore_confirm: Option<String>,
    pub splash: crate::ui::splash::Splash,
    pub palette_open: bool,
    pub palette_query: String,
    pub palette_selected: usize,
    pub palette_results: crate::ui::command_palette::Results,
    /// The open Settings page; `None` when Settings is closed.
    pub settings_page: Option<crate::ui::settings::Page>,
    pub about: crate::state::about::AboutPanel,
    /// The collection runner, while open.
    pub runner: Option<crate::state::runner::RunnerState>,
    pub load: Option<crate::state::load::LoadState>,
    pub mock_panel: crate::state::mocks::MocksState,
    pub find: Option<crate::state::find::FindState>,
    pub env_compare: Option<crate::state::env_tools::EnvCompare>,
    pub env_matrix: bool,
    pub protection: crate::state::protection::Protection,
    pub reviews: crate::state::review::Reviews,
    pub history_keeps_secrets: bool,
    pub history_off: bool,
    /// Days after which a history entry is deleted; 0 keeps it.
    pub history_days: u16,
    pub pending_export: Option<crate::state::export::PendingExport>,
    pub har_export: Option<crate::state::export::HarExport>,
    /// What an imported HAR file leaves out.
    pub har_options: loom_formats::har::HarOptions,
    /// Whether a collection made from an API spec is checked against it.
    pub keeps_imported_spec: bool,
    pub var_card: Option<crate::state::var_card::VarCard>,
    pub export_dialog_collection: Option<String>,
    pub save_dialog: Option<crate::state::sidebar::SaveDialog>,
    /// Cookies every client sends from and stores into, kept in memory
    /// across client rebuilds.
    pub cookie_jar: crate::services::http::CookieJar,
    pub cookies_dialog: Option<crate::state::cookies::CookiesDialog>,
    pub git_log: Vec<crate::services::vcs::CommitInfo>,
    pub git_status: Option<crate::services::vcs::RepoStatus>,
    /// The active repo's branch for the status bar. Read from HEAD at boot
    /// and on every repo switch, so it shows before the full status loads.
    pub git_branch: Option<String>,
    pub git_branches: Vec<crate::services::vcs::BranchInfo>,
    pub git_commit_message: String,
    pub git_remote_input: String,
    pub git_new_branch: String,
    pub git_diff: Option<String>,
    pub git: crate::state::git::GitPanel,
    pub git_repos: Vec<crate::services::repos::GitRepo>,
    pub git_active_repo: String,
    pub git_repo_summaries: Vec<crate::message::RepoSummary>,
    pub git_clone_url: String,
    pub curl_modal_open: bool,
    pub curl_modal_command: String,
    /// Read-only, syntax-highlighted view of `curl_modal_command` (capped preview).
    pub curl_modal_editor: iced_code_editor::CodeEditor,
    /// Import-command dialog: clipboard/file import that bypasses text
    /// widgets entirely (pasting megabytes into an input freezes iced's
    /// per-grapheme shaping for minutes — see `URL_GUARD_LEN`).
    pub import_dialog_open: bool,
    /// A background command parse is running (see `ImportCommandParsed`).
    pub importing: bool,
    pub git_user_name: String,
    pub git_user_email: String,
    pub git_history_search: String,
    pub theme_idx: usize,
    pub appearance_auto: bool,
    /// Sidebar content width in px (the sidebar used to be a fixed
    /// 264px and could not be adjusted). Excludes the 48px icon rail.
    pub sidebar_width: f32,
    pub reduce_motion: bool,
    /// Layout direction: false = top/bottom, true = left/right.
    pub horizontal_layout: bool,
    /// UI zoom level (0.7 – 2.0). Applied via iced `scale_factor`.
    pub ui_scale: f64,
    /// Default request timeout in ms, applied to every request (used to be
    /// configurable per-tab; moved to a single global setting).
    pub default_timeout_ms: u64,
    /// Raw text of the timeout input in the Settings panel.
    pub default_timeout_text: String,

    pub global_pre_request_editor: iced_code_editor::CodeEditor,
    /// Runs before every request's own test script.
    pub global_test_editor: iced_code_editor::CodeEditor,
    /// TLS/connection overrides for endpoints a default client can't reach
    /// (self-signed certs, HTTP/2-hostile servers, TLS-version pinning).
    /// See `services::http::TlsOptions`.
    pub tls_options: crate::services::http::TlsOptions,
    /// The certificate authority, client certificate and proxy in use.
    pub network: crate::state::network::NetworkSettings,
    /// The same, as being edited in Settings, until Apply.
    pub network_draft: crate::state::network::NetworkSettings,
    /// Why the last Apply was refused.
    pub network_error: Option<String>,

    /// The session has changes not yet handed to the store.
    pub session_dirty: bool,
    /// When the session last changed; autosave waits for a pause.
    pub session_changed_at: std::time::Instant,
    /// Current keyboard modifiers (see `Message::ModifiersChanged`).
    pub keyboard_modifiers: iced::keyboard::Modifiers,
    pub vault: crate::state::vault::VaultPanel,
    pub capture: crate::state::capture::CapturePanel,
    pub flow_editor: Option<crate::state::flows::FlowEditor>,
}

/// A state booted from an empty data dir, for tests that render views.
#[cfg(test)]
pub(crate) fn scratch_state(data_dir: PathBuf) -> AppState {
    boot::load(data_dir)
}

/// Whether `change` can alter what a collection's mock answers.
fn changes_a_mock(change: &loom_core::store::Change) -> bool {
    use loom_core::store::Change;
    matches!(
        change,
        Change::PutCollection(_)
            | Change::DeleteCollection { .. }
            | Change::AddGroup(_)
            | Change::PlaceGroup { .. }
            | Change::DeleteGroup { .. }
            | Change::PutRequest(_)
            | Change::RenameRequest { .. }
            | Change::DeleteRequest { .. }
            | Change::DeleteRequestsIn { .. }
            | Change::PutMock(_)
            | Change::DeleteMock { .. }
            | Change::PutApiSpec(_)
            | Change::DeleteApiSpec { .. }
    )
}

impl AppState {
    /// Design tokens of the selected theme.
    pub(crate) fn tokens(&self) -> &'static crate::ui::theme::Tokens {
        crate::ui::theme::Tokens::for_theme(self.theme_idx)
    }

    /// A dialog, the palette or Settings covers the window and owns the
    /// keyboard.
    pub(crate) fn is_animating(&self) -> bool {
        self.splash.active()
            || self
                .tabs
                .tabs
                .iter()
                .any(|t| t.is_loading && t.stream.is_none())
    }

    /// Keys go to the flow editor's canvas.
    pub(crate) fn flow_canvas_has_keys(&self) -> bool {
        !self.modal_open()
            && self.sidebar.renaming.is_none()
            && self
                .flow_editor
                .as_ref()
                .is_some_and(|editor| editor.is_open && editor.canvas_focused)
    }

    pub(crate) fn modal_open(&self) -> bool {
        self.palette_open
            || self.protection.pending.is_some()
            || self.reviews.held.is_some()
            || self.pending_export.is_some()
            || self.har_export.is_some()
            || !self.close_confirm_tabs.is_empty()
            || self.git_restore_confirm.is_some()
            || self.export_dialog_collection.is_some()
            || self.save_dialog.is_some()
            || self.cookies_dialog.is_some()
            || self.sidebar.folder_dialog.is_some()
            || self.sidebar.variables_dialog.is_some()
            || self.sidebar.auth_dialog.is_some()
            || self.sidebar.scripts_dialog.is_some()
            || self.sidebar.script_help.is_some()
            || self.sidebar.confirm_delete.is_some()
            || self.sidebar.import_clash.is_some()
            || self.curl_modal_open
            || self.import_dialog_open
            || self.settings_page.is_some()
            || self.runner.is_some()
            || self.load.is_some()
            || self.find.is_some()
            || self.env_compare.is_some()
            || self.env_matrix
    }

    /// The timeout requests are sent with: the typed one, or the stock one
    /// when it is under [`MIN_TIMEOUT`] (a stale or mistyped setting, `0`
    /// and text included).
    pub(crate) fn request_timeout(&self) -> std::time::Duration {
        let typed = std::time::Duration::from_millis(self.default_timeout_ms);
        if typed >= MIN_TIMEOUT {
            typed
        } else {
            loom_core::run::SendOptions::default().timeout
        }
    }

    /// The timeout a request is sent with: its own when it has one of at
    /// least a second, else the global one.
    pub(crate) fn timeout_for(&self, own_ms: Option<u64>) -> std::time::Duration {
        own_ms
            .map(std::time::Duration::from_millis)
            .filter(|own| *own >= MIN_TIMEOUT)
            .unwrap_or_else(|| self.request_timeout())
    }

    /// Whether the typed timeout is being replaced by the stock one.
    pub(crate) fn timeout_overridden(&self) -> bool {
        self.request_timeout() != std::time::Duration::from_millis(self.default_timeout_ms)
    }

    pub(crate) fn active_env(&self) -> Option<&AppEnvironment> {
        self.environments.iter().find(|e| e.is_active)
    }

    pub(crate) fn protection_question(
        &self,
        tab_id: &str,
        method: &crate::domain::request::HttpMethod,
    ) -> Option<crate::state::protection::PendingSend> {
        self.protection.question_for(
            self.active_env(),
            tab_id,
            method,
            loom_core::time::now_millis(),
        )
    }

    /// What `{{variables}}` resolve against for the active tab: its
    /// collection's variables under the active environment's.
    pub(crate) fn effective_env(&self) -> Option<AppEnvironment> {
        self.effective_env_for(self.tabs.active_tab())
    }

    /// [`Self::effective_env`] for `tab`, which a task may outlive being the
    /// active one.
    pub(crate) fn effective_env_for(
        &self,
        tab: &crate::state::tabs::RequestTabState,
    ) -> Option<AppEnvironment> {
        let collection_variables = tab
            .saved_as
            .as_ref()
            .and_then(|(collection_id, _)| self.collections.iter().find(|c| &c.id == collection_id))
            .map_or(&[][..], |c| c.variables.as_slice());
        crate::domain::environment::layered_with_globals(
            &self.globals,
            collection_variables,
            self.active_env(),
        )
    }

    /// The secret variables in scope for `tab`.
    pub(crate) fn secrets_for(
        &self,
        tab: &crate::state::tabs::RequestTabState,
    ) -> loom_core::leaks::KnownSecrets {
        let mut secrets = loom_core::leaks::KnownSecrets::default();
        if let Some(env) = self.active_env() {
            secrets.add_environment(env);
        }
        let collection = tab
            .saved_as
            .as_ref()
            .and_then(|(id, _)| self.collections.iter().find(|c| &c.id == id));
        if let Some(collection) = collection {
            secrets.add_variables(&collection.variables);
        }
        secrets.add_variables(&self.globals);
        secrets
    }

    pub(crate) fn defined_names(&self) -> std::collections::HashSet<String> {
        self.effective_env()
            .map(|env| env.variables.into_keys().collect())
            .unwrap_or_default()
    }

    pub(crate) fn variable_items(&self) -> Vec<VarItem> {
        let saved_as = self.tabs.active_tab().saved_as.as_ref();
        self.variable_items_in(saved_as.map(|(id, _)| id.as_str()))
    }

    pub(crate) fn variable_items_in(&self, collection_id: Option<&str>) -> Vec<VarItem> {
        let collection_variables = collection_id
            .and_then(|id| self.collections.iter().find(|c| c.id == id))
            .map_or(&[][..], |c| c.variables.as_slice());
        items_of(&self.globals, collection_variables, self.active_env())
    }

    /// Queues `changes` on the storage thread, as one transaction.
    pub(crate) fn write(&self, changes: Vec<loom_core::store::Change>) {
        if changes.iter().any(changes_a_mock) {
            self.mock_panel.note_collections_changed();
        }
        if let Some(store) = &self.store {
            store.write(changes);
        }
    }

    /// A connection of its own to the database, once every write queued so
    /// far has landed.
    #[cfg(test)]
    pub(crate) fn db(&self) -> rusqlite::Connection {
        if let Some(store) = &self.store {
            store.flush().expect("queued writes land");
        }
        crate::services::storage::open(&self.data_dir).expect("the database opens")
    }

    /// Lazily build the HTTP client on first use so that TLS cert loading does
    /// not block the initial render.
    ///
    /// The client is cached because it owns the connection pool. It is built
    /// from `tls_options`, so any change there must call
    /// `invalidate_http_client` — otherwise a new setting would silently have
    /// no effect until restart. Fails when TLS can't be set up at all, as
    /// with a broken system certificate store.
    pub(crate) fn http(&self) -> Result<&reqwest::Client, String> {
        if let Some(client) = self.http_client.get() {
            return Ok(client);
        }
        let client = self.build_http_client(&self.network)?;
        Ok(self.http_client.get_or_init(|| client))
    }

    /// A client for `network` with the current TLS switches. Any problem is
    /// an error, so a request never goes out without the TLS version,
    /// certificate or proxy it was meant to use.
    pub(crate) fn build_http_client(
        &self,
        network: &crate::state::network::NetworkSettings,
    ) -> Result<reqwest::Client, String> {
        use crate::services::http::try_build_client_with;
        let mut options = network.client_options(self.tls_options, &self.policy)?;
        options.cookies = Some(self.cookie_jar.clone());
        try_build_client_with(&options).map_err(|e| e.to_string())
    }

    /// Drops the cached HTTP client so the next request picks up new
    /// `tls_options`. Also clears the pool, which is intended: connections
    /// negotiated under the old TLS settings must not be reused.
    pub(crate) fn invalidate_http_client(&mut self) {
        self.http_client = OnceCell::new();
        self.grpc_client = OnceCell::new();
    }

    /// What gRPC calls go through, built from the same settings as
    /// [`Self::http`] and kept as long.
    pub(crate) fn grpc(&self) -> Result<GrpcClient, String> {
        if let Some(client) = self.grpc_client.get() {
            return Ok(client.clone());
        }
        let client = GrpcClient::new(
            self.network
                .client_options(self.tls_options, &self.policy)?,
        );
        Ok(self.grpc_client.get_or_init(|| client).clone())
    }

    /// Sends a request of any protocol that answers once.
    pub(crate) fn transport(&self) -> Result<ReqwestTransport, String> {
        Ok(ReqwestTransport::new(self.http()?.clone()).with_grpc(self.grpc()?))
    }

    /// Whether a code editor that's *currently on screen* has keyboard
    /// focus — used to decide whether Ctrl+Z/Tab should stay scoped to that
    /// editor instead of the app-level undo stack / field-navigation.
    ///
    /// Deliberately does NOT just OR together every editor's
    /// `has_keyboard_focus()` regardless of which UI tab is showing: the
    /// `CodeEditor` widget tracks focus via a single process-wide "last
    /// focused editor" id plus a per-instance flag that's only ever updated
    /// while that instance is actually being rendered. An editor that isn't
    /// currently visible (its widgets aren't in the tree, so nothing can
    /// ever tell it "you lost focus") keeps reporting whatever it last had —
    /// which, in practice, is "focused" forever once you've typed in it even
    /// once. Gating on which tab is actually showing is what makes this
    /// resilient to that staleness.
    pub(crate) fn any_visible_code_editor_focused(&self) -> bool {
        use crate::message::{RequestTab, ResponseTab};

        // Settings covers the window; with its script editors on screen,
        // Ctrl+Z and Tab must not reach the request tab underneath.
        if self.settings_page == Some(crate::ui::settings::Page::General) {
            return true;
        }
        if self.capture.is_open
            || self
                .flow_editor
                .as_ref()
                .is_some_and(|editor| editor.is_open)
        {
            return false;
        }

        let tab = self.tabs.active_tab();
        let request_panel_focused = match tab.active_request_tab {
            RequestTab::Body => {
                tab.body_editor.has_keyboard_focus()
                    || tab.graphql_variables_editor.has_keyboard_focus()
            }
            RequestTab::Scripts => {
                tab.pre_request_editor.has_keyboard_focus() || tab.test_editor.has_keyboard_focus()
            }
            _ => false,
        };
        let response_panel_focused = matches!(tab.active_response_tab, ResponseTab::Body)
            && tab.response_editor.has_keyboard_focus();

        request_panel_focused || response_panel_focused
    }
}

/// Reverse-DNS application id, and the basename of the installed
/// `.desktop` file (`packaging/linux/com.softcafesolution.loom.desktop`).
///
/// On Wayland this is the *only* way a window gets an icon: the compositor
/// ignores the pixel buffer set via `window::Settings::icon` (that is an X11 /
/// Windows mechanism) and instead looks up an installed icon by matching the
/// app id against a `.desktop` file. With this unset — it defaults to an empty
/// string — Loom showed the generic placeholder icon in the dock, task
/// switcher and window list on every Wayland desktop (GNOME, KDE, Sway).
#[cfg(target_os = "linux")]
const APP_ID: &str = loom_store::APP_ID;

/// The window's size on first open.
pub(crate) const WINDOW_SIZE: Size = Size::new(1280.0, 800.0);

pub(crate) fn run() -> iced::Result {
    // The app draws its own title row. macOS keeps native decorations so
    // the traffic lights stay, with the title bar hidden behind the content.
    let window = iced::window::Settings {
        size: WINDOW_SIZE,
        icon: app_icon(),
        decorations: cfg!(target_os = "macos"),
        #[cfg(target_os = "linux")]
        platform_specific: iced::window::settings::PlatformSpecific {
            application_id: APP_ID.to_owned(),
            ..Default::default()
        },
        #[cfg(target_os = "macos")]
        platform_specific: iced::window::settings::PlatformSpecific {
            title_hidden: true,
            titlebar_transparent: true,
            fullsize_content_view: true,
        },
        ..iced::window::Settings::default()
    };
    let application = iced::application(boot::init, update::update, view).title("Loom");
    crate::ui::fonts::ALL
        .into_iter()
        .fold(application, iced::Application::font)
        .default_font(crate::ui::theme::UI_FONT)
        .window(window)
        .subscription(subscription::subscription)
        .theme(app_theme)
        .scale_factor(scale_factor)
        .exit_on_close_request(false)
        .run()
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the zoom is between 0.5 and 2"
)]
fn scale_factor(state: &AppState) -> f32 {
    state.ui_scale as f32
}

fn app_theme(_state: &AppState) -> iced::Theme {
    crate::ui::theme::Palette::iced_theme()
}

fn view(state: &AppState) -> Element<'_, Message> {
    let workspace = crate::ui::layout::view(state);
    if state.splash.active() {
        iced::widget::stack![
            workspace,
            crate::ui::splash::view(state.splash, state.tokens())
        ]
        .into()
    } else {
        workspace
    }
}

fn app_icon() -> Option<iced::window::Icon> {
    const ICON_BYTES: &[u8] = include_bytes!("../../public/icon.png");

    match iced::window::icon::from_file_data(ICON_BYTES, Some(image::ImageFormat::Png)) {
        Ok(icon) => Some(icon),
        Err(err) => {
            eprintln!("app icon: could not build an icon from public/icon.png: {err}");
            None
        }
    }
}

/// Runs `task` to the end, feeding each message it produces, and those of
/// storage writes that failed meanwhile, back through `update` as the
/// runtime would, until nothing is left to run.
#[cfg(test)]
pub(crate) fn settle(state: &mut AppState, task: iced::Task<crate::message::Message>) {
    use futures_util::StreamExt;

    let mut messages: Vec<crate::message::Message> = match iced_runtime::task::into_stream(task) {
        Some(stream) => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a test runtime")
            .block_on(
                stream
                    .filter_map(|action| async move {
                        match action {
                            iced_runtime::Action::Output(message) => Some(message),
                            _ => None,
                        }
                    })
                    .collect(),
            ),
        None => Vec::new(),
    };
    messages.extend(
        state
            .store
            .as_ref()
            .map(store::Store::failed_so_far)
            .unwrap_or_default(),
    );
    for message in messages {
        let next = crate::app::update::update(state, message);
        settle(state, next);
    }
}

pub(crate) fn items_of(
    globals: &[Variable],
    collection_variables: &[Variable],
    environment: Option<&AppEnvironment>,
) -> Vec<VarItem> {
    let mut names: Vec<String> = layered_with_globals(globals, collection_variables, environment)
        .map(|layered| layered.variables.into_keys().collect())
        .unwrap_or_default();
    names.sort_unstable();
    let defined = names.into_iter().map(|name| {
        let found = lookup(globals, collection_variables, environment, &name);
        let scope = match found.scope {
            Scope::Collection => "collection",
            Scope::Globals => "global",
            _ => "environment",
        };
        let value = if found.secret {
            "\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}".to_owned()
        } else {
            found.value.unwrap_or_default().replace(['\r', '\n'], " ")
        };
        VarItem {
            detail: format!("{scope}  {}", value.chars().take(20).collect::<String>()),
            name,
            value: Some(value),
        }
    });
    let generated = loom_core::dynamic::DYNAMIC_NAMES
        .iter()
        .map(|name| VarItem {
            name: (*name).to_owned(),
            detail: "generated".to_owned(),
            value: None,
        });
    defined.chain(generated).collect()
}
