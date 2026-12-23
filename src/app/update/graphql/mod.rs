//! The GraphQL editor: its schema, explorer and suggestions.

mod edit;
mod fetch;

use iced::Task;

pub(crate) use edit::asks_for_suggestions;
pub(super) use edit::follow_typing;
pub(super) use fetch::ask_or_fetch;

use crate::app::AppState;
use crate::jobs::JobKind;
use crate::message::{GraphqlMsg, Message};
use crate::state::graphql::SchemaStatus;

pub(super) fn handle(state: &mut AppState, msg: GraphqlMsg) -> Task<Message> {
    let tab = state.tabs.active_tab_mut();
    match msg {
        GraphqlMsg::FetchPressed => return fetch::pressed(state),
        GraphqlMsg::FetchCancelled => {
            tab.jobs.cancel(JobKind::Schema);
            tab.graphql.status = SchemaStatus::Idle;
        }
        GraphqlMsg::LeaksAccepted => return fetch::accept_leaks(state),
        GraphqlMsg::LeaksDismissed => tab.graphql.status = SchemaStatus::Idle,
        GraphqlMsg::Prepared {
            tab_id,
            generation,
            request,
            env,
            scripts,
        } => return fetch::prepared(state, &tab_id, generation, *request, env, &scripts),
        GraphqlMsg::FilePressed => return fetch::pick_file(tab.id.clone()),
        GraphqlMsg::FilePicked { tab_id, path } => return fetch::read_file(state, &tab_id, path),
        GraphqlMsg::Arrived {
            tab_id,
            generation,
            result,
        } => fetch::arrived(state, &tab_id, generation, result),
        GraphqlMsg::Restored {
            tab_id,
            generation,
            key,
            found,
        } => fetch::restored(state, &tab_id, generation, key, found),
        GraphqlMsg::ExplorerToggled => {
            tab.graphql.is_explorer_open = !tab.graphql.is_explorer_open;
        }
        GraphqlMsg::SearchChanged(text) => tab.graphql.search_for(text),
        GraphqlMsg::TypeOpened(name) => {
            if tab.graphql.trail.last() != Some(&name) {
                tab.graphql.trail.push(name);
            }
        }
        GraphqlMsg::WentBack => {
            tab.graphql.trail.pop();
        }
        GraphqlMsg::FieldInserted { owner, name } => {
            return edit::insert_field(state, &owner, &name);
        }
        GraphqlMsg::ProblemPressed(index) => return edit::go_to_problem(tab, index),
        GraphqlMsg::SuggestionsAsked => tab.suggest(true),
        GraphqlMsg::SuggestionMoved(by) => tab.graphql.move_suggestion(by),
        GraphqlMsg::SuggestionChosen(index) => return edit::choose(tab, index),
        GraphqlMsg::SuggestionsDismissed => tab.graphql.suggestions = None,
    }
    Task::none()
}

/// Keeps the active tab's schema and marked problems in step with its
/// address, its query and the schemas other tabs fetched.
pub(super) fn follow(state: &mut AppState, may_have_edited: bool) -> Task<Message> {
    let tab = state.tabs.active_tab_mut();
    if !tab.edits_graphql() {
        if !tab.graphql.problems.is_empty() {
            tab.check_query();
        }
        tab.graphql.suggestions = None;
        return Task::none();
    }
    let moved = tab.new_schema_key();
    let has_moved = moved.is_some();
    let looked_up = match moved {
        Some(key) => fetch::move_to(state, key),
        None => Task::none(),
    };
    let tab = state.tabs.active_tab_mut();
    let newest = tab
        .graphql
        .key
        .as_ref()
        .and_then(|key| state.graphql_schemas.get(key));
    let is_replaced = newest.is_some_and(|newest| {
        !tab.graphql
            .loaded
            .as_ref()
            .is_some_and(|loaded| std::sync::Arc::ptr_eq(loaded, newest))
    });
    if is_replaced {
        tab.graphql.show_schema(newest.cloned());
    }
    if may_have_edited || has_moved || is_replaced {
        tab.check_query();
    }
    looked_up
}

#[cfg(test)]
mod tests;
