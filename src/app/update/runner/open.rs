use crate::app::AppState;
use crate::state::runner::{RunItem, RunOptions, RunPhase, RunnerState};
use crate::state::sidebar::AuthTarget;
use loom_core::batch::BaselineMode;
use loom_core::domain::collection::SavedRequest;
use loom_core::domain::group::{Group, ImportedGroup};
use std::collections::HashSet;

/// The requests of `group`'s subtree, in the order the sidebar lists them.
pub(in crate::app::update) fn requests_in<'a>(
    group: &'a ImportedGroup,
    out: &mut Vec<&'a SavedRequest>,
) {
    out.extend(&group.requests);
    for child in &group.groups {
        requests_in(child, out);
    }
}

pub(in crate::app::update) fn find_group<'a>(
    groups: &'a [ImportedGroup],
    id: &str,
) -> Option<&'a ImportedGroup> {
    groups.iter().find_map(|g| {
        if g.id == id {
            Some(g)
        } else {
            find_group(&g.groups, id)
        }
    })
}

/// The collection a folder sits in, walking up its parents.
pub(in crate::app::update) fn collection_of_group(groups: &[Group], id: &str) -> Option<String> {
    let mut current = groups.iter().find(|g| g.id == id)?;
    for _ in 0..=groups.len() {
        if current.parent_is_collection {
            return Some(current.parent_id.clone());
        }
        current = groups.iter().find(|g| g.id == current.parent_id)?;
    }
    None
}

/// Opens the runner on `target`; the id of its collection, or `None` when
/// there is nothing to open.
pub(super) fn open(state: &mut AppState, target: AuthTarget) -> Option<String> {
    state.sidebar.context_menu = None;
    let (collection_id, group_id) = match target {
        AuthTarget::Collection(id) => (id, None),
        AuthTarget::Group(id) => {
            let collection_id = collection_of_group(&state.groups, &id)?;
            (collection_id, Some(id))
        }
    };
    if let Some(previous) = state.runner.take()
        && let Some(cancel) = previous.cancel
    {
        cancel.cancel();
    }
    let collection = state.collections.iter().find(|c| c.id == collection_id)?;
    let tree = crate::app::tree::collection_from_state(state, collection);
    let mut requests: Vec<&SavedRequest> = Vec::new();
    let title = match group_id.as_deref() {
        None => {
            requests = tree.all_requests();
            collection.name.clone()
        }
        Some(id) => {
            let group = find_group(&tree.groups, id)?;
            requests_in(group, &mut requests);
            format!("{} / {}", collection.name, group.name)
        }
    };
    let rules = collection.baseline_rules.clone();
    let templates: Vec<RunItem> = requests
        .into_iter()
        .map(|r| RunItem {
            request_id: r.id.clone(),
            name: r.name.clone(),
            method: r.method.as_str(),
            running: false,
            result: None,
            iteration: None,
            attempts_allowed: attempts_allowed(r),
        })
        .collect();
    state.runner = Some(RunnerState {
        collection_id: collection_id.clone(),
        title,
        items: templates.clone(),
        templates,
        selected: None,
        options: RunOptions {
            delay_text: String::new(),
            stop_on_failure: false,
            keep_changes: true,
            filter: String::new(),
            env_id: state.active_env().map(|e| e.id.clone()),
            acknowledged_env: None,
            data: None,
            baseline: BaselineMode::Off,
        },
        ignore_paths_text: rules.ignore_paths.join(", "),
        ignore_headers_text: rules.ignore_headers.join(", "),
        phase: RunPhase::Ready,
        generation: 0,
        cancel: None,
        note: None,
        started_at: 0,
        done_order: Vec::new(),
        past_runs: Vec::new(),
    });
    Some(collection_id)
}

pub(super) fn open_selected(state: &mut AppState, ids: &[String]) -> Option<String> {
    let collections: HashSet<&str> = state
        .requests
        .values()
        .flatten()
        .filter(|request| ids.contains(&request.id))
        .map(|request| request.collection_id.as_str())
        .collect();
    let [collection_id] = collections.into_iter().collect::<Vec<_>>()[..] else {
        state.status_message =
            Some("Select requests from one collection to run them together".to_owned());
        return None;
    };
    let collection_id = collection_id.to_owned();
    open(state, AuthTarget::Collection(collection_id.clone()))?;
    let runner = state.runner.as_mut()?;
    runner.items.retain(|item| ids.contains(&item.request_id));
    runner
        .templates
        .retain(|item| ids.contains(&item.request_id));
    runner.title = format!("{} ({} selected)", runner.title, runner.items.len());
    Some(collection_id)
}

pub(super) fn attempts_allowed(request: &SavedRequest) -> u32 {
    request
        .retry
        .map_or(1, |retry| u32::from(retry.limited().count) + 1)
}
