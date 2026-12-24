use loom_core::store::WorkspaceStore;

use super::*;
use crate::app::tree::insert_collection;
use crate::domain::group::ImportedCollection;
use crate::message::{GitMsg, SyncPayload};
use crate::services::vcs::LoadedCollections;
use crate::test_support::{TempDir, complete};

const CLOSED_PORT: &str = "http://127.0.0.1:1";

fn shop(host: &str, script: &str) -> ImportedCollection {
    let mut collection = Collection::new("Shop".into());
    "shop".clone_into(&mut collection.id);
    let mut request = SavedRequest::new_in("shop".into(), "Orders".into());
    "orders".clone_into(&mut request.id);
    request.url = format!("{host}/orders");
    script.clone_into(&mut request.pre_request_script);
    ImportedCollection {
        collection,
        requests: vec![request],
        groups: Vec::new(),
        flows: Vec::new(),
    }
}

fn app_with_shop() -> (AppState, TempDir) {
    let dir = TempDir::new("review");
    let mut state = crate::app::scratch_state(dir.path().to_path_buf());
    insert_collection(&mut state, &shop(CLOSED_PORT, ""));
    let saved = state.requests["shop"][0].clone();
    state.tabs.active_tab_mut().reload_saved(&saved);
    state.tabs.active_tab_mut().saved_as = Some(("shop".into(), "orders".into()));
    (state, dir)
}

fn act(state: &mut AppState, message: Message) {
    let task = crate::app::update::update(state, message);
    complete(state, task);
}

fn pull(state: &mut AppState, theirs: ImportedCollection, global: Option<(&str, &str)>) {
    let _ = crate::app::update::update(
        state,
        Message::Git(GitMsg::Synced(Box::new(SyncPayload {
            repo_id: "repo".into(),
            loaded: LoadedCollections {
                collections: vec![theirs],
                ..LoadedCollections::default()
            },
            label: "Pull: done".into(),
            global_script: global.map(|(pre, test)| (pre.to_owned(), test.to_owned())),
        }))),
    );
}

fn press_send(state: &mut AppState) -> bool {
    state.tabs.active_tab_mut().response = None;
    act(state, Message::Request(RequestMsg::Send));
    state.tabs.active_tab().response.is_some()
}

#[test]
fn a_pull_that_moves_a_request_to_another_host_holds_the_send_until_trusted() {
    let (mut state, _dir) = app_with_shop();
    assert!(press_send(&mut state), "nothing to look at yet");
    pull(&mut state, shop("http://127.0.0.2:1", ""), None);

    assert!(!press_send(&mut state));
    assert!(state.modal_open());
    state
        .reviews
        .waiting
        .get_mut("shop")
        .unwrap()
        .has_new_scripts = true;
    std::hint::black_box(crate::ui::layout::view(&state));
    crate::test_window::TestWindow::new().save(&state, "review_dialog");
    act(&mut state, Message::Review(ReviewMsg::Cancelled));
    assert!(!state.modal_open());
    assert!(!press_send(&mut state), "a cancel keeps asking");

    let saved = |state: &AppState| {
        loom_store::SqliteStore::from_connection(state.db())
            .load_workspace()
            .unwrap()
            .reviews
    };
    assert_eq!(saved(&state).len(), 1);

    act(&mut state, Message::Review(ReviewMsg::Trusted));
    assert!(
        state.tabs.active_tab().response.is_some(),
        "the held send goes out"
    );
    assert!(saved(&state).is_empty());
    assert!(press_send(&mut state), "asked once");
}

#[test]
fn a_pull_that_changes_no_host_and_no_script_asks_nothing() {
    let (mut state, _dir) = app_with_shop();
    pull(&mut state, shop(&format!("{CLOSED_PORT}/v2"), ""), None);
    assert!(state.reviews.waiting.is_empty());
    assert!(press_send(&mut state));
}

#[test]
fn a_pulled_script_and_pulled_global_scripts_wait_too() {
    let (mut state, _dir) = app_with_shop();
    pull(&mut state, shop(CLOSED_PORT, "console.log(1)"), None);
    assert!(!press_send(&mut state));
    act(&mut state, Message::Review(ReviewMsg::Trusted));
    assert!(press_send(&mut state));

    let theirs = shop(CLOSED_PORT, "console.log(1)");
    pull(&mut state, theirs.clone(), Some(("console.log(2)", "")));
    assert!(!press_send(&mut state));
    act(&mut state, Message::Review(ReviewMsg::Trusted));
    pull(&mut state, theirs, Some(("console.log(2)", "")));
    assert!(press_send(&mut state), "the same scripts again are not new");
}

#[test]
fn every_way_to_send_waits() {
    let (mut state, _dir) = app_with_shop();
    act(
        &mut state,
        Message::Runner(RunnerMsg::Opened(AuthTarget::Collection("shop".into()))),
    );
    act(&mut state, Message::Load(LoadMsg::OpenedCurrentTab));
    act(
        &mut state,
        Message::Sidebar(SidebarMsg::AuthDialog(AuthDialogMsg::Opened(
            AuthTarget::Collection("shop".into()),
        ))),
    );
    let tab_id = state.tabs.active_tab().id.clone();
    pull(&mut state, shop("http://127.0.0.2:1", ""), None);
    for message in [
        Message::Request(RequestMsg::Send),
        Message::Request(RequestMsg::LeakAccepted),
        Message::Request(RequestMsg::WsConnect),
        Message::Request(RequestMsg::FetchOAuth2Token),
        Message::Request(RequestMsg::DuplicateTab(tab_id.clone())),
        Message::Live(LiveMsg::Connected),
        Message::Grpc(GrpcMsg::Load),
        Message::Graphql(GraphqlMsg::FetchPressed),
        Message::Graphql(GraphqlMsg::LeaksAccepted),
        Message::Env(EnvMsg::CompareRun),
        Message::Response(ResponseMsg::SaveWholeTo {
            tab_id,
            path: "x".into(),
        }),
        Message::Runner(RunnerMsg::Started),
        Message::Runner(RunnerMsg::FailedRerun),
        Message::Load(LoadMsg::Started),
        Message::Sidebar(SidebarMsg::AuthDialog(AuthDialogMsg::FetchToken)),
    ] {
        let sent = format!("{message:?}");
        assert!(hold(&mut state, message).is_none(), "{sent}");
        assert!(state.reviews.held.take().is_some(), "{sent}");
    }
    assert!(hold(&mut state, Message::Request(RequestMsg::Noop)).is_some());
}

#[test]
fn a_flow_and_a_copy_of_the_collection_wait_too() {
    let (mut state, _dir) = app_with_shop();
    act(
        &mut state,
        Message::Sidebar(SidebarMsg::NewFlowIn("shop".into())),
    );
    assert!(state.flow_editor.is_some());
    pull(&mut state, shop("http://127.0.0.2:1", ""), None);
    let start = Message::Flows(FlowMsg::Run(FlowRunMsg::Started));
    assert!(hold(&mut state, start).is_none());

    note_copy(&mut state, "shop", "copy");
    assert_eq!(state.reviews.waiting["copy"].new_hosts.len(), 1);
}
