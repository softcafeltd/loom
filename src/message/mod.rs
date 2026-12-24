mod app;
mod capture;
mod dialogs;
mod flows;
mod git;
mod graphql;
mod import;
mod live;
mod mocks;
mod request;
mod response;
mod run;
mod settings;
mod sidebar;

pub(crate) use app::{AppMsg, FormatTarget, LayoutMsg, MenuId, WindowMsg};
pub(crate) use capture::{CaptureMsg, PausedMsg, RulesMsg};
pub(crate) use dialogs::{
    CookiesMsg, EnvMsg, FindMsg, PaletteMsg, ProtectionMsg, ReviewMsg, SaveDialogMsg, VarCardMsg,
};
pub(crate) use flows::{AssignmentEdit, FlowEdit, FlowMsg, FlowRunMsg, NodeEdit, ViewChange};
pub(crate) use git::{GitMsg, GitView, RepoAddPayload, RepoHealth, RepoSummary, SyncPayload};
pub(crate) use graphql::{GraphqlMsg, ReadSchema};
pub(crate) use import::{ClashChoice, ImportMsg};
pub(crate) use live::{
    GrpcMsg, LiveEvent, LiveMsg, LogMsg, MessageEdit, MqttEdit, SocketIoEdit, WsMsg,
};
pub(crate) use mocks::MocksMsg;
pub(crate) use request::{
    CheckEdit, ExtractEdit, KvField, PickedFile, RequestMsg, RequestTab, RetryEdit,
};
pub(crate) use response::{CompareSource, ResponseMsg, ResponseTab};
pub(crate) use run::{LoadMsg, ReportFormat, RunChanges, RunnerMsg};
pub(crate) use settings::{SettingsMsg, TlsOption};
pub(crate) use sidebar::{
    AuthDialogMsg, BulkMsg, ExampleMockField, FolderDialogMsg, HelpOrigin, ScriptHelpMsg,
    ScriptsDialogMsg, SidebarMsg, SidebarPanel, VariablesDialogMsg,
};

#[derive(Debug, Clone)]
pub(crate) enum Message {
    Sidebar(SidebarMsg),
    Request(RequestMsg),
    Response(ResponseMsg),
    WebSocket(WsMsg),
    Log(LogMsg),
    Live(LiveMsg),
    Grpc(GrpcMsg),
    Graphql(GraphqlMsg),
    Palette(PaletteMsg),
    SaveDialog(SaveDialogMsg),
    Git(GitMsg),
    Import(ImportMsg),
    App(AppMsg),
    Settings(SettingsMsg),
    Cookies(CookiesMsg),
    Runner(RunnerMsg),
    Load(LoadMsg),
    Mocks(MocksMsg),
    Capture(CaptureMsg),
    Flows(FlowMsg),
    Find(FindMsg),
    Env(EnvMsg),
    Protection(ProtectionMsg),
    Review(ReviewMsg),
    VarCard(VarCardMsg),
    Layout(LayoutMsg),
    Window(WindowMsg),
    /// Keyboard modifiers changed. Tracked so a Shift+click in a plain
    /// `text_editor` (URL bar, bulk editors, global scripts) can extend the
    /// selection — iced's editor reports clicks without modifiers.
    ModifiersChanged(iced::keyboard::Modifiers),
}
