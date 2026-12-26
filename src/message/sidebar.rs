use super::request::KvField;
use loom_core::domain::protocol::Protocol;

/// The header's "New folder" dialog.
#[derive(Debug, Clone)]
pub(crate) enum FolderDialogMsg {
    Opened,
    NameChanged(String),
    /// A collection or folder id.
    ParentSelected(String),
    NewCollectionToggled,
    NewCollectionNameChanged(String),
    Confirmed,
    Closed,
}

#[derive(Debug, Clone)]
pub(crate) enum VariablesDialogMsg {
    Opened(String),
    GlobalsOpened,
    Toggled(String),
    KeyChanged(String, String),
    ValueChanged(String, String),
    /// This machine's own value; empty means use the initial one.
    CurrentChanged(String, String),
    KindToggled(String),
    Removed(String),
    Appended(KvField, String),
    Saved,
    Closed,
}

#[derive(Debug, Clone)]
pub(crate) enum ScriptsDialogMsg {
    Opened(crate::state::sidebar::AuthTarget),
    PreRequestEdited(iced_code_editor::Message),
    TestEdited(iced_code_editor::Message),
    Saved,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HelpOrigin {
    RequestTab,
    ScriptsDialog,
    GlobalScripts,
    Flow,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum ScriptHelpMsg {
    Opened(HelpOrigin),
    Insert { snippet: usize, post_response: bool },
    Closed,
}

#[derive(Debug, Clone)]
pub(crate) enum AuthDialogMsg {
    Opened(crate::state::sidebar::AuthTarget),
    TypeChanged(String),
    Edited(crate::domain::model::AuthField, String),
    ApiKeyLocationChanged(String),
    GrantChanged(String),
    FetchToken,
    RefreshToken,
    CancelToken,
    TokenFetched {
        generation: u64,
        result: Result<loom_core::domain::oauth2::TokenSet, String>,
    },
    Saved,
    Closed,
}

#[derive(Debug, Clone)]
pub(crate) enum SidebarMsg {
    PanelSelected(SidebarPanel),
    /// Open the saved request with this id in a tab.
    RequestOpened(String),
    NewCollection,
    NewRequestIn {
        parent_id: String,
        parent_is_collection: bool,
        protocol: Protocol,
    },
    NewGroupIn {
        parent_id: String,
        parent_is_collection: bool,
    },
    /// Ask before deleting a collection or folder and everything in it.
    DeleteAsked(crate::state::sidebar::DeleteTarget),
    DeleteConfirmed,
    DeleteCancelled,
    /// Deleted at once; the toast offers an undo.
    DeleteRequest {
        id: String,
        collection_id: String,
    },
    UndoDelete,
    /// The undo toast of deletion number `.0` timed out.
    UndoExpired(u64),
    CloneRequest {
        id: String,
        collection_id: String,
    },
    DuplicateCollection(String),
    DuplicateFolder(String),
    /// Adds a flow to the collection with this id and opens it.
    NewFlowIn(String),
    DuplicateFlow(String),
    /// Deleted at once; the toast offers an undo.
    DeleteFlow(String),
    RenameStarted(crate::state::sidebar::RenameTarget),
    /// The open rename field's text changed; applied immediately.
    RenameEdited(String),
    RenameFinished,
    /// Escape: restore the name an open rename started from, and close an
    /// open row menu.
    CancelRename,
    /// Left button went down on a row. A release with no real movement is a
    /// click; travel past the threshold makes it a drag.
    ItemPressed(String),
    ItemDragStarted(String),
    /// During an active drag, the pointer is over `id` in drop slot `position`.
    ItemDragHover {
        id: String,
        position: crate::state::sidebar::DropPosition,
    },
    ItemDragLeave(String),
    /// The pressed row saw the left button go up, wherever the pointer was.
    ItemDragEnd,
    /// Backstop from a global listener for a release (`pressed: false`) or a
    /// new press the pressed row never saw. Only touches an active drag.
    ItemDragStray {
        pressed: bool,
    },
    /// Escape or window focus loss mid-gesture: abandon it, no click.
    ItemDragCancel,
    /// Toggle the action menu of the tree row with this id.
    ContextMenuOpened(String),
    ContextMenuClosed,
    /// Open the history entry with this id in a tab.
    HistoryEntryOpened(String),
    /// The entry `HistoryEntryOpened` asked for; `None` when it was deleted meanwhile.
    HistoryRequestLoaded(Result<Option<Box<crate::domain::history::HistoryEntry>>, String>),
    ClearHistory,
    HistoryFilterChanged(String),
    /// The Collections panel's filter, as typed; empty clears it.
    TreeFilterChanged(String),
    HistoryEntryDeleted(String),
    /// Open the entry as a tab, then ask where to save it.
    HistoryEntrySaveAsked(String),
    FolderDialog(FolderDialogMsg),
    VariablesDialog(VariablesDialogMsg),
    AuthDialog(AuthDialogMsg),
    ScriptsDialog(ScriptsDialogMsg),
    ScriptHelp(ScriptHelpMsg),
    EnvironmentSelected(String),
    EnvironmentCreated,
    EnvironmentDeleted(String),
    EnvironmentToggleEdit(String),
    EnvironmentVarAdded(String),
    EnvironmentVarKeyChanged(String, usize, String),
    EnvironmentVarValueChanged(String, usize, String),
    EnvironmentVarRemoved(String, usize),
    EnvironmentVarEnabledToggled(String, usize),
    EnvironmentVarSecretToggled(String, usize),
    EnvironmentVarRevealToggled(String, usize),
    EnvironmentDuplicated(String),
    EnvironmentProtectedToggled(String),
    EnvironmentColorChosen(String, Option<String>),
    EnvironmentAllowedHostsChanged(String, String),
    ToggleCollapsed,
    Bulk(BulkMsg),
}

#[derive(Debug, Clone)]
pub(crate) enum BulkMsg {
    Cleared,
    Delete,
    Duplicate,
    MoveTo {
        parent_id: String,
        parent_is_collection: bool,
    },
    HeaderNameChanged(String),
    HeaderValueChanged(String),
    SetHeader,
    RemoveHeader,
    InheritAuth,
    Run,
    Export,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SidebarPanel {
    Collections,
    History,
    Environments,
    Mocks,
    Git,
}

/// What a mock reads from an example, as typed in the Examples tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExampleMockField {
    BodyPath,
    BodyValue,
    Status,
}
