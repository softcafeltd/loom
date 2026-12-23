use iced::Element;

use crate::message::{
    AuthDialogMsg, FolderDialogMsg, ImportMsg, LoadMsg, Message, RequestMsg, RunnerMsg,
    ScriptsDialogMsg, SidebarMsg, VariablesDialogMsg,
};
use crate::state::sidebar::{AuthTarget, DeleteTarget, RenameTarget};
use crate::ui::components::menu::{self, Entry, Item};
use crate::ui::components::tooltip::shortcut;
use crate::ui::icons;
use crate::ui::theme::{Tokens, UI_FONT};

use super::model::{Row, RowKind};
use loom_core::domain::protocol::Protocol;

/// The protocols besides HTTP that a new request can be made for.
const OTHER_PROTOCOLS: [Protocol; 4] = [
    Protocol::WebSocket,
    Protocol::SocketIo,
    Protocol::Mqtt,
    Protocol::Grpc,
];

const ROW_MENU_WIDTH: f32 = 220.0;
const NEW_MENU_WIDTH: f32 = 320.0;

/// The actions of one tree row, shown under its "…" button.
pub(super) fn row_menu(t: &'static Tokens, row: &Row) -> Element<'static, Message> {
    let id = row.id.clone();
    let mut entries = match &row.kind {
        RowKind::Collection { has_spec, .. } => collection_entries(&id, *has_spec),
        RowKind::Folder { .. } => folder_entries(&id),
        RowKind::Request { collection_id, .. } => request_entries(&id, collection_id),
        RowKind::Flow => vec![
            action(
                "Duplicate",
                icons::copy(),
                Message::Sidebar(SidebarMsg::DuplicateFlow(id.clone())),
            ),
            rename(RenameTarget::Flow { id: id.clone() }),
        ],
        RowKind::Empty { .. } => Vec::new(),
    };
    let delete = match &row.kind {
        RowKind::Collection { .. } => Some(SidebarMsg::DeleteAsked(DeleteTarget::Collection(id))),
        RowKind::Folder { .. } => Some(SidebarMsg::DeleteAsked(DeleteTarget::Folder(id))),
        RowKind::Request { collection_id, .. } => Some(SidebarMsg::DeleteRequest {
            id,
            collection_id: collection_id.clone(),
        }),
        RowKind::Flow => Some(SidebarMsg::DeleteFlow(id)),
        RowKind::Empty { .. } => None,
    };
    if let Some(delete) = delete {
        entries.push(Entry::Separator);
        entries.push(
            Item::new("Delete", Message::Sidebar(delete))
                .icon(icons::trash())
                .styled(t.on_raised.status.error, UI_FONT)
                .into(),
        );
    }
    menu::panel(t, entries, ROW_MENU_WIDTH)
}

fn action(
    label: &'static str,
    icon: iced::widget::Text<'static>,
    message: Message,
) -> Entry<'static, Message> {
    Item::new(label, message).icon(icon).into()
}

fn create_entries(id: &str, parent_is_collection: bool) -> Vec<Entry<'static, Message>> {
    std::iter::once(Protocol::Http)
        .chain(OTHER_PROTOCOLS)
        .map(|protocol| new_request(id, parent_is_collection, protocol))
        .chain([new_folder(id.to_owned(), parent_is_collection)])
        .collect()
}

/// What a collection and a folder can both do.
fn container_entries(target: AuthTarget) -> [Entry<'static, Message>; 4] {
    let side = Message::Sidebar;
    [
        action(
            "Run…",
            icons::send(),
            Message::Runner(RunnerMsg::Opened(target.clone())),
        ),
        action(
            "Load test…",
            icons::send(),
            Message::Load(LoadMsg::Opened(target.clone())),
        ),
        action(
            "Scripts…",
            icons::braces(),
            side(SidebarMsg::ScriptsDialog(ScriptsDialogMsg::Opened(
                target.clone(),
            ))),
        ),
        action(
            "Auth…",
            icons::lock(),
            side(SidebarMsg::AuthDialog(AuthDialogMsg::Opened(target))),
        ),
    ]
}

fn folder_entries(id: &str) -> Vec<Entry<'static, Message>> {
    let id = id.to_owned();
    let mut entries = create_entries(&id, false);
    entries.push(Entry::Separator);
    entries.push(rename(RenameTarget::Group { id: id.clone() }));
    entries.push(action(
        "Duplicate",
        icons::copy(),
        Message::Sidebar(SidebarMsg::DuplicateFolder(id.clone())),
    ));
    entries.extend(container_entries(AuthTarget::Group(id)));
    entries
}

fn collection_entries(id: &str, has_spec: bool) -> Vec<Entry<'static, Message>> {
    let side = Message::Sidebar;
    let id = id.to_owned();
    let mut entries = create_entries(&id, true);
    entries.extend([
        action(
            "New flow",
            icons::network(),
            side(SidebarMsg::NewFlowIn(id.clone())),
        ),
        Entry::Separator,
        rename(RenameTarget::Collection { id: id.clone() }),
        action(
            "Duplicate",
            icons::copy(),
            side(SidebarMsg::DuplicateCollection(id.clone())),
        ),
    ]);
    entries.extend(container_entries(AuthTarget::Collection(id.clone())));
    entries.push(action(
        "Variables…",
        icons::braces(),
        side(SidebarMsg::VariablesDialog(VariablesDialogMsg::Opened(
            id.clone(),
        ))),
    ));
    entries.push(action(
        if has_spec {
            "Replace API spec…"
        } else {
            "Attach API spec…"
        },
        icons::file_plus(),
        Message::Import(ImportMsg::AttachSpec(id.clone())),
    ));
    if has_spec {
        entries.push(action(
            "Detach API spec",
            icons::trash(),
            Message::Import(ImportMsg::DetachSpec(id.clone())),
        ));
    }
    entries.push(action(
        "Export…",
        icons::export(),
        Message::Import(ImportMsg::OpenExportDialog(id)),
    ));
    entries
}

fn request_entries(id: &str, collection_id: &str) -> Vec<Entry<'static, Message>> {
    let id = id.to_owned();
    let collection_id = collection_id.to_owned();
    vec![
        action(
            "Duplicate",
            icons::copy(),
            Message::Sidebar(SidebarMsg::CloneRequest {
                id: id.clone(),
                collection_id: collection_id.clone(),
            }),
        ),
        action(
            "Load test…",
            icons::send(),
            Message::Load(LoadMsg::OpenedRequest(id.clone())),
        ),
        action(
            "Send in two environments…",
            icons::send(),
            Message::Env(crate::message::EnvMsg::CompareOpenedFor(id.clone())),
        ),
        rename(RenameTarget::Request { id, collection_id }),
    ]
}

/// The sidebar header's "New" menu. "New folder" asks where the folder goes.
pub(super) fn new_menu(t: &'static Tokens) -> Element<'static, Message> {
    let mut entries: Vec<Entry<'static, Message>> = vec![
        Item::new("New request", Message::Request(RequestMsg::NewTab))
            .icon(icons::file_plus())
            .shortcut(shortcut("T"))
            .into(),
    ];
    entries.extend(OTHER_PROTOCOLS.map(|protocol| {
        Item::new(
            new_request_label(protocol),
            Message::Request(RequestMsg::NewTabFor(protocol)),
        )
        .icon(new_request_icon(protocol))
        .into()
    }));
    entries.extend([
        Item::new(
            "New collection",
            Message::Sidebar(SidebarMsg::NewCollection),
        )
        .icon(icons::folder_plus())
        .into(),
        Item::new(
            "New folder",
            Message::Sidebar(SidebarMsg::FolderDialog(FolderDialogMsg::Opened)),
        )
        .icon(icons::folder())
        .into(),
        Entry::Separator,
        Item::new(
            "Import cURL / Postman / OpenAPI…",
            Message::Request(RequestMsg::OpenImportDialog),
        )
        .icon(icons::import())
        .into(),
        Item::new("Export…", Message::Import(ImportMsg::ExportAllCollections))
            .icon(icons::export())
            .into(),
    ]);
    menu::panel(t, entries, NEW_MENU_WIDTH)
}

fn new_request(
    parent_id: &str,
    parent_is_collection: bool,
    protocol: Protocol,
) -> Entry<'static, Message> {
    Item::new(
        new_request_label(protocol),
        Message::Sidebar(SidebarMsg::NewRequestIn {
            parent_id: parent_id.to_owned(),
            parent_is_collection,
            protocol,
        }),
    )
    .icon(new_request_icon(protocol))
    .into()
}

fn new_request_label(protocol: Protocol) -> String {
    if protocol.is_http() {
        "New request".to_owned()
    } else {
        format!("New {} request", protocol.name())
    }
}

fn new_request_icon(protocol: Protocol) -> iced::widget::Text<'static> {
    if protocol.is_http() {
        icons::file_plus()
    } else {
        icons::network()
    }
}

fn new_folder(parent_id: String, parent_is_collection: bool) -> Entry<'static, Message> {
    Item::new(
        "New folder",
        Message::Sidebar(SidebarMsg::NewGroupIn {
            parent_id,
            parent_is_collection,
        }),
    )
    .icon(icons::folder())
    .into()
}

fn rename(target: RenameTarget) -> Entry<'static, Message> {
    Item::new(
        "Rename",
        Message::Sidebar(SidebarMsg::RenameStarted(target)),
    )
    .icon(icons::edit())
    .into()
}
