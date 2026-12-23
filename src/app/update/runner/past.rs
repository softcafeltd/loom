use super::open::attempts_allowed;
use crate::app::AppState;
use crate::message::{Message, RunnerMsg};
use crate::state::runner::{DataFile, RunItem, RunPhase, RunResult, RunnerState};
use iced::Task;
use loom_core::past_run::{RunSummary, StoredItem, StoredRun};
use loom_core::store::StoreError;

pub(super) fn load_past_runs(state: &AppState, collection_id: String) -> Task<Message> {
    let Some(store) = state.store.as_ref() else {
        return Task::none();
    };
    let wanted = collection_id.clone();
    let read = store.read(move |store| {
        loom_store::list_runs(store.connection(), &wanted).map_err(StoreError::from)
    });
    Task::perform(read, move |runs| {
        Message::Runner(RunnerMsg::PastRunsLoaded {
            collection_id,
            runs,
        })
    })
}

pub(super) fn read_past_run(state: &AppState, id: String) -> Task<Message> {
    let Some(store) = state.store.as_ref() else {
        return Task::none();
    };
    let read = store.read(move |store| {
        loom_store::get_run(store.connection(), &id)
            .map(|run| run.map(Box::new))
            .map_err(StoreError::from)
    });
    Task::perform(read, |run| Message::Runner(RunnerMsg::PastRunLoaded(run)))
}

/// Lists a saved run's requests with how they went, under the environment and
/// data rows it used, so "Run failed again" repeats exactly its failures.
pub(super) fn show_past_run(state: &mut AppState, run: StoredRun) {
    let requests = state
        .requests
        .get(&run.header.collection_id)
        .map_or(&[][..], Vec::as_slice);
    let allowed = |request_id: &str| {
        requests
            .iter()
            .find(|r| r.id == request_id)
            .map_or(1, attempts_allowed)
    };
    let items: Vec<RunItem> = run
        .items
        .iter()
        .map(|item| RunItem {
            request_id: item.request_id.clone(),
            name: item.outcome.name.clone(),
            method: item.outcome.method,
            running: false,
            result: Some(Box::new(RunResult {
                outcome: item.outcome.clone(),
                body: String::new(),
                body_cut: false,
                logs: Vec::new(),
                baseline: None,
            })),
            iteration: item.iteration,
            attempts_allowed: allowed(&item.request_id),
        })
        .collect();
    let env_id = state
        .environments
        .iter()
        .any(|e| e.id == run.header.env_id)
        .then(|| run.header.env_id.clone());
    let summary = run.header.summary;
    let Some(runner) = state
        .runner
        .as_mut()
        .filter(|r| !r.is_running() && r.collection_id == run.header.collection_id)
    else {
        return;
    };
    runner.options.env_id = env_id;
    runner.options.acknowledged_env = None;
    runner.options.data = summary.data_row_count.map(|count| DataFile {
        name: summary.data_name.clone().unwrap_or_default(),
        rows: (0..count)
            .map(|row| summary.data_rows.get(&row).cloned().unwrap_or_default())
            .collect(),
    });
    runner.items = items;
    runner.selected = None;
    runner.note = summary.note;
    runner.phase = RunPhase::Finished;
    runner.done_order.clear();
}

/// The current run as it is kept, or `None` when nothing was sent.
pub(super) fn stored_run(runner: &RunnerState, env_id: &str) -> Option<StoredRun> {
    let items: Vec<StoredItem> = runner
        .done_order
        .iter()
        .filter_map(|&index| runner.items.get(index))
        .filter_map(|item| {
            let result = item.result.as_ref()?;
            Some(StoredItem {
                request_id: item.request_id.clone(),
                iteration: item.iteration,
                outcome: result.outcome.clone(),
            })
        })
        .collect();
    if items.is_empty() {
        return None;
    }
    let note = runner.note.clone().or_else(|| {
        (runner.phase == RunPhase::Stopped).then(|| "Stopped before the end".to_owned())
    });
    let mut summary = RunSummary {
        note,
        ..RunSummary::default()
    };
    if let Some(data) = &runner.options.data {
        summary.data_name = Some(data.name.clone());
        summary.data_row_count = Some(data.rows.len());
        for row in items.iter().filter_map(|item| item.iteration) {
            if let Some(values) = data.rows.get(row) {
                summary.data_rows.insert(row, values.clone());
            }
        }
    }
    Some(StoredRun::new(
        runner.collection_id.clone(),
        env_id.to_owned(),
        runner.started_at,
        items,
        summary,
    ))
}
