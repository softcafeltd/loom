//! The collection runner: sends a collection's or folder's requests in
//! order on a worker thread, streaming each result back as it lands.

mod data;
mod finish;
mod job;
mod open;
mod past;
mod report;

use crate::app::AppState;
use crate::message::{Message, RunnerMsg};
use crate::state::protection::{acknowledgement_needed, is_unacknowledged};
use crate::state::runner::{RunItem, RunOptions, RunPhase, RunResult, RunnerState};
use data::pick_data_file;
use finish::{accept_baseline, finish};
use iced::Task;
use job::start;
use loom_core::domain::environment::AppEnvironment;
use loom_core::store::Change;
use open::{open, open_selected};
use past::{load_past_runs, read_past_run, show_past_run};
use report::export;

pub(super) use finish::keep_changes;
pub(crate) use open::collection_of_group;
pub(super) use open::{find_group, requests_in};

#[expect(
    clippy::too_many_lines,
    reason = "one exhaustive match, a line or two for each message"
)]
pub(super) fn handle(state: &mut AppState, msg: RunnerMsg) -> Task<Message> {
    match msg {
        RunnerMsg::Opened(target) => {
            if let Some(collection_id) = open(state, target) {
                return load_past_runs(state, collection_id);
            }
        }
        RunnerMsg::OpenedSelected(ids) => {
            if let Some(collection_id) = open_selected(state, &ids) {
                return load_past_runs(state, collection_id);
            }
        }
        RunnerMsg::PastRunsLoaded {
            collection_id,
            runs,
        } => match runs {
            Ok(runs) => {
                if let Some(runner) = state
                    .runner
                    .as_mut()
                    .filter(|r| r.collection_id == collection_id)
                {
                    runner.past_runs = runs;
                }
            }
            Err(e) => state.status_message = Some(format!("Couldn't read the saved runs: {e}")),
        },
        RunnerMsg::PastRunOpened(id) => {
            if state.runner.as_ref().is_some_and(|r| !r.is_running()) {
                return read_past_run(state, id);
            }
        }
        RunnerMsg::PastRunLoaded(Ok(Some(run))) => show_past_run(state, *run),
        RunnerMsg::PastRunLoaded(Ok(None)) => {
            state.status_message = Some("That run is no longer saved".to_owned());
        }
        RunnerMsg::PastRunLoaded(Err(e)) => {
            state.status_message = Some(format!("Couldn't read that run: {e}"));
        }
        RunnerMsg::Closed => {
            if let Some(runner) = state.runner.take()
                && let Some(cancel) = runner.cancel
            {
                cancel.cancel();
            }
        }
        RunnerMsg::Started | RunnerMsg::FailedRerun if protected_env(state).is_some() => {
            state.status_message =
                protected_env(state).map(|env| acknowledgement_needed(&env.name));
        }
        RunnerMsg::Started => {
            edit_runner(state, RunnerState::relist);
            let indices = state
                .runner
                .as_ref()
                .map(RunnerState::shown)
                .unwrap_or_default();
            return start(state, &indices);
        }
        RunnerMsg::FailedRerun => {
            let indices = state
                .runner
                .as_ref()
                .map(failed_indices)
                .unwrap_or_default();
            return start(state, &indices);
        }
        RunnerMsg::Stopped => stop(state),
        RunnerMsg::Repeated { generation, index } => repeat(state, generation, index),
        RunnerMsg::StepStarted { generation, index } => {
            if let Some(item) = current(state, generation).and_then(|r| r.items.get_mut(index)) {
                item.running = true;
            }
        }
        RunnerMsg::StepDone {
            generation,
            index,
            result,
        } => step_done(state, generation, index, result),
        RunnerMsg::Finished {
            generation,
            changes,
        } => finish(state, generation, *changes),
        RunnerMsg::Selected(index) => {
            if let Some(runner) = state.runner.as_mut() {
                runner.selected = Some(index);
            }
        }
        RunnerMsg::DelayChanged(text) => edit_options(state, |o| {
            if text.chars().all(|c| c.is_ascii_digit()) {
                o.delay_text = text;
            }
        }),
        RunnerMsg::StopOnFailureToggled => {
            edit_options(state, |o| o.stop_on_failure = !o.stop_on_failure);
        }
        RunnerMsg::KeepChangesToggled => edit_options(state, |o| o.keep_changes = !o.keep_changes),
        RunnerMsg::FilterChanged(text) => edit_options(state, |o| o.filter = text),
        RunnerMsg::EnvironmentChosen(id) => edit_options(state, |o| {
            o.env_id = (!id.is_empty()).then_some(id);
            o.acknowledged_env = None;
        }),
        RunnerMsg::ProtectionAcknowledged => edit_options(state, |o| {
            o.acknowledged_env = match o.acknowledged_env {
                Some(_) => None,
                None => o.env_id.clone(),
            }
        }),
        RunnerMsg::ExportRequested(format) => return export(state, format),
        RunnerMsg::DataPick => {
            if state.runner.as_ref().is_some_and(|r| !r.is_running()) {
                return pick_data_file();
            }
        }
        RunnerMsg::DataLoaded(Ok(data)) => {
            edit_runner(state, |runner| {
                runner.options.data = Some(data);
                runner.relist();
            });
        }
        RunnerMsg::DataLoaded(Err(e)) => state.status_message = Some(e),
        RunnerMsg::DataCleared => edit_runner(state, |runner| {
            runner.options.data = None;
            runner.relist();
        }),
        RunnerMsg::BaselineChosen(mode) => edit_options(state, |o| o.baseline = mode),
        RunnerMsg::BaselineAccepted(index) => accept_baseline(state, index),
        RunnerMsg::IgnorePathsChanged(text) => {
            edit_runner(state, |runner| runner.ignore_paths_text.clone_from(&text));
            edit_rules(state, |rules| rules.ignore_paths = split_list(&text));
        }
        RunnerMsg::IgnoreHeadersChanged(text) => {
            edit_runner(state, |runner| runner.ignore_headers_text.clone_from(&text));
            edit_rules(state, |rules| rules.ignore_headers = split_list(&text));
        }
        RunnerMsg::CompareHeadersToggled => edit_rules(state, |rules| {
            rules.compare_headers = !rules.compare_headers;
        }),
        RunnerMsg::Exported(result) => {
            state.status_message = Some(match result {
                Ok(path) => format!("Saved the run's report to {path}"),
                Err(e) => format!("Couldn't save the run's report: {e}"),
            });
        }
    }
    Task::none()
}

fn stop(state: &mut AppState) {
    if let Some(runner) = state.runner.as_mut()
        && runner.is_running()
    {
        if let Some(cancel) = &runner.cancel {
            cancel.cancel();
        }
        runner.phase = RunPhase::Stopped;
        for item in &mut runner.items {
            item.running = false;
        }
    }
}

fn repeat(state: &mut AppState, generation: u64, index: usize) {
    if let Some(runner) = current(state, generation)
        && let Some(item) = runner.items.get(index)
    {
        let again = RunItem {
            running: false,
            result: None,
            ..item.clone()
        };
        runner.items.push(again);
    }
}

fn step_done(state: &mut AppState, generation: u64, index: usize, result: Box<RunResult>) {
    if let Some(runner) = current(state, generation) {
        if let Some(item) = runner.items.get_mut(index) {
            item.running = false;
            item.result = Some(result);
            runner.done_order.push(index);
        }
        runner.selected.get_or_insert(index);
    }
}

fn protected_env(state: &AppState) -> Option<&AppEnvironment> {
    let options = &state.runner.as_ref()?.options;
    let env_id = options.env_id.as_ref()?;
    let env = state.environments.iter().find(|e| &e.id == env_id)?;
    is_unacknowledged(env, options.acknowledged_env.as_deref()).then_some(env)
}

/// The runner, when its current run is `generation`.
fn current(state: &mut AppState, generation: u64) -> Option<&mut RunnerState> {
    state.runner.as_mut().filter(|r| r.generation == generation)
}

fn edit_options(state: &mut AppState, edit: impl FnOnce(&mut RunOptions)) {
    if let Some(runner) = state.runner.as_mut()
        && !runner.is_running()
    {
        edit(&mut runner.options);
    }
}

fn edit_runner(state: &mut AppState, edit: impl FnOnce(&mut RunnerState)) {
    if let Some(runner) = state.runner.as_mut()
        && !runner.is_running()
    {
        edit(runner);
    }
}

fn failed_indices(runner: &RunnerState) -> Vec<usize> {
    runner
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.result.as_ref().is_some_and(|r| !r.outcome.passed))
        .map(|(index, _)| index)
        .collect()
}

fn split_list(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

fn edit_rules(state: &mut AppState, edit: impl FnOnce(&mut loom_core::baseline::BaselineRules)) {
    let Some(runner) = state.runner.as_ref().filter(|r| !r.is_running()) else {
        return;
    };
    let collection_id = runner.collection_id.clone();
    let Some(collection) = state.collections.iter_mut().find(|c| c.id == collection_id) else {
        return;
    };
    edit(&mut collection.baseline_rules);
    let saved = collection.clone();
    state.write(vec![Change::PutCollection(saved)]);
}

#[cfg(test)]
mod tests;
