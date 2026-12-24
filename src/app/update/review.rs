//! Holds back a send from a collection that changed outside Loom until the
//! user has looked at its new scripts and hosts. Every message that can send
//! something passes [`hold`] before it is handled.

use std::collections::HashSet;

use iced::Task;
use loom_core::flow::Flow;
use loom_core::review::{GLOBAL_SCRIPTS, Review, Tree};
use loom_core::store::Change;

use crate::app::AppState;
use crate::app::tree::root_collection_of;
use crate::domain::collection::{Collection, SavedRequest};
use crate::domain::group::Group;
use crate::message::{
    AuthDialogMsg, EnvMsg, FlowMsg, FlowRunMsg, GraphqlMsg, GrpcMsg, LiveMsg, LoadMsg, Message,
    ProtectionMsg, RequestMsg, ResponseMsg, ReviewMsg, RunnerMsg, SidebarMsg,
};
use crate::state::review::HeldSend;
use crate::state::sidebar::AuthTarget;

/// Keeps `message` for later when it would send from a collection that
/// waits to be looked at, and gives it back otherwise.
pub(super) fn hold(state: &mut AppState, message: Message) -> Option<Message> {
    if state.reviews.waiting.is_empty() {
        return Some(message);
    }
    let Some(sender) = sender(state, &message) else {
        return Some(message);
    };
    let owners: Vec<String> = sender
        .collection_id
        .into_iter()
        .chain([GLOBAL_SCRIPTS.to_owned()])
        .filter(|owner| state.reviews.waiting.contains_key(owner))
        .collect();
    if owners.is_empty() {
        return Some(message);
    }
    state.reviews.held = Some(HeldSend {
        owners,
        message: Box::new(message),
    });
    None
}

pub(super) fn handle(state: &mut AppState, msg: ReviewMsg) -> Task<Message> {
    let Some(held) = state.reviews.held.take() else {
        return Task::none();
    };
    match msg {
        ReviewMsg::Cancelled => Task::none(),
        ReviewMsg::Trusted => {
            let mut changes = Vec::with_capacity(held.owners.len());
            for owner_id in held.owners {
                state.reviews.waiting.remove(&owner_id);
                changes.push(Change::DeleteReview { owner_id });
            }
            state.write(changes);
            super::update(state, *held.message)
        }
    }
}

struct Sender {
    /// `None` for a tab that is not saved in a collection.
    collection_id: Option<String>,
}

/// Where `message` would send from, or `None` when it sends nothing.
fn sender(state: &AppState, message: &Message) -> Option<Sender> {
    let of_tab = |tab_id: &str| {
        let tab = state.tabs.tabs.iter().find(|tab| tab.id == tab_id);
        tab.and_then(|tab| Some(tab.saved_as.as_ref()?.0.clone()))
    };
    let collection_id = match message {
        Message::Request(
            RequestMsg::Send
            | RequestMsg::LeakAccepted
            | RequestMsg::WsConnect
            | RequestMsg::FetchOAuth2Token,
        )
        | Message::Live(LiveMsg::Connected)
        | Message::Grpc(GrpcMsg::Load)
        | Message::Graphql(GraphqlMsg::FetchPressed | GraphqlMsg::LeaksAccepted)
        | Message::Env(EnvMsg::CompareRun) => of_tab(&state.tabs.active_tab().id),
        Message::Request(RequestMsg::DuplicateTab(tab_id))
        | Message::Response(ResponseMsg::SaveWholeTo { tab_id, .. }) => of_tab(tab_id),
        Message::Protection(ProtectionMsg::Confirmed) => {
            of_tab(&state.protection.pending.as_ref()?.tab_id)
        }
        Message::Runner(RunnerMsg::Started | RunnerMsg::FailedRerun) => {
            Some(state.runner.as_ref()?.collection_id.clone())
        }
        Message::Load(LoadMsg::Started) => Some(state.load.as_ref()?.collection_id.clone()),
        Message::Flows(FlowMsg::Run(FlowRunMsg::Started)) => {
            let flow_id = &state.flow_editor.as_ref()?.flow_id;
            let flow = state.flows.iter().find(|flow| &flow.id == flow_id)?;
            Some(flow.collection_id.clone())
        }
        Message::Sidebar(SidebarMsg::AuthDialog(AuthDialogMsg::FetchToken)) => {
            match &state.sidebar.auth_dialog.as_ref()?.target {
                AuthTarget::Collection(id) => Some(id.clone()),
                AuthTarget::Group(id) => root_collection_of(&state.groups, id),
            }
        }
        _ => return None,
    };
    Some(Sender { collection_id })
}

/// Collections as they were before something from outside changes them.
pub(super) struct Before {
    trees: Vec<OwnedTree>,
}

struct OwnedTree {
    collection: Collection,
    groups: Vec<Group>,
    requests: Vec<SavedRequest>,
    flows: Vec<Flow>,
}

impl OwnedTree {
    fn of(state: &AppState, id: &str) -> Option<Self> {
        Some(Self {
            collection: state.collections.iter().find(|c| c.id == id)?.clone(),
            groups: state
                .groups
                .iter()
                .filter(|g| root_collection_of(&state.groups, &g.id).as_deref() == Some(id))
                .cloned()
                .collect(),
            requests: state.requests.get(id).cloned().unwrap_or_default(),
            flows: state
                .flows
                .iter()
                .filter(|flow| flow.collection_id == id)
                .cloned()
                .collect(),
        })
    }

    fn tree(&self) -> Tree<'_> {
        Tree {
            collection: &self.collection,
            groups: &self.groups,
            requests: &self.requests,
            flows: &self.flows,
        }
    }
}

impl Before {
    pub(super) fn of<'a>(state: &AppState, ids: impl IntoIterator<Item = &'a str>) -> Self {
        Self {
            trees: ids
                .into_iter()
                .filter_map(|id| OwnedTree::of(state, id))
                .collect(),
        }
    }

    /// Notes what `ids` have now that they had not before.
    pub(super) fn note_changes(self, state: &mut AppState, ids: &[String]) {
        let mut seen = HashSet::new();
        let found: Vec<Review> = ids
            .iter()
            .filter(|id| seen.insert(id.as_str()))
            .filter_map(|id| {
                let now = OwnedTree::of(state, id)?;
                match self.trees.iter().find(|tree| &tree.collection.id == id) {
                    Some(before) => Review::of_update(now.tree(), before.tree()),
                    None => Review::of_import(now.tree()),
                }
            })
            .collect();
        note(state, found);
    }
}

/// Notes global scripts from a repository that differ from the ones here.
pub(super) fn note_global_scripts(state: &mut AppState, theirs: [&str; 2]) {
    let mine = [
        state.global_pre_request_editor.content(),
        state.global_test_editor.content(),
    ];
    let found = Review::of_global_scripts(theirs, [&mine[0], &mine[1]]);
    note(state, found.into_iter().collect());
}

/// Copies what waits for `original` to `copy`, made from it.
pub(super) fn note_copy(state: &mut AppState, original: &str, copy: &str) {
    let found = state.reviews.waiting.get(original).map(|review| Review {
        owner_id: copy.to_owned(),
        ..review.clone()
    });
    note(state, found.into_iter().collect());
}

fn note(state: &mut AppState, found: Vec<Review>) {
    if found.is_empty() {
        return;
    }
    let mut changes = Vec::with_capacity(found.len());
    for review in found {
        let review = {
            let earlier = state.reviews.waiting.get(&review.owner_id);
            review.and(earlier)
        };
        state
            .reviews
            .waiting
            .insert(review.owner_id.clone(), review.clone());
        changes.push(Change::PutReview(review));
    }
    state.write(changes);
}

#[cfg(test)]
mod tests;
