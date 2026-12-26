use super::current;
use super::past::stored_run;
use crate::app::AppState;
use crate::message::RunChanges;
use crate::state::runner::RunPhase;
use loom_core::past_run::KEPT_PER_COLLECTION;
use loom_core::store::Change;

/// Ends the run `generation` and, when asked, keeps what its scripts set:
/// in the chosen environment, the globals and the collection's variables.
pub(super) fn finish(state: &mut AppState, generation: u64, changes: RunChanges) {
    for fresh in &changes.refreshed {
        crate::app::request_ops::store_tokens(state, fresh);
    }
    let Some(runner) = current(state, generation) else {
        return;
    };
    runner.cancel = None;
    runner.note.clone_from(&changes.note);
    for item in &mut runner.items {
        item.running = false;
    }
    if runner.phase == RunPhase::Running {
        runner.phase = RunPhase::Finished;
    }
    let env_id = runner.options.env_id.clone().unwrap_or_default();
    let collection_id = runner.collection_id.clone();
    let mut writes = Vec::new();
    if let Some(run) = stored_run(runner, &env_id) {
        runner.past_runs.insert(0, run.header.clone());
        runner.past_runs.truncate(KEPT_PER_COLLECTION);
        writes.push(Change::PutRun(Box::new(run)));
    }
    let keeps_changes = runner.options.keep_changes;
    if !changes.recorded.is_empty() {
        writes.push(Change::PutBaselines(store_baselines(
            state,
            &env_id,
            changes.recorded.clone(),
        )));
    }
    if !keeps_changes {
        if !writes.is_empty() {
            state.write(writes);
        }
        return;
    }
    writes.extend(keep_changes(state, &collection_id, changes));
    if !writes.is_empty() {
        state.sidebar.sync_env_rows(&state.environments);
        state.write(writes);
    }
}

/// Takes the variables a run left into the environment, the globals and the
/// collection it ran with, and returns what is to be saved.
pub(in crate::app::update) fn keep_changes(
    state: &mut AppState,
    collection_id: &str,
    changes: RunChanges,
) -> Vec<Change> {
    let mut writes = Vec::new();
    if let Some(env) = state
        .environments
        .iter_mut()
        .find(|e| !changes.env.id.is_empty() && e.id == changes.env.id)
        && env.variables != changes.env.variables
    {
        env.variables = changes.env.variables;
        writes.push(Change::PutEnvironment(env.clone()));
    }
    if state.globals != changes.globals {
        state.globals = changes.globals;
        writes.push(Change::PutGlobals(state.globals.clone()));
    }
    if let Some(vars) = changes.collection_vars
        && let Some(collection) = state.collections.iter_mut().find(|c| c.id == collection_id)
        && collection.variables != vars
    {
        collection.variables = vars;
        writes.push(Change::PutCollection(collection.clone()));
    }
    writes
}

fn store_baselines(
    state: &mut AppState,
    env_id: &str,
    snapshots: Vec<loom_core::baseline::Snapshot>,
) -> Vec<loom_core::baseline::StoredBaseline> {
    let recorded_at = loom_core::time::now_millis();
    snapshots
        .into_iter()
        .map(|snapshot| {
            let stored = loom_core::baseline::StoredBaseline {
                env_id: env_id.to_owned(),
                recorded_at,
                snapshot,
            };
            state.baselines.insert(
                (stored.snapshot.request_id.clone(), env_id.to_owned()),
                stored.clone(),
            );
            stored
        })
        .collect()
}

pub(super) fn accept_baseline(state: &mut AppState, index: usize) {
    let Some(runner) = state.runner.as_mut() else {
        return;
    };
    let env_id = runner.options.env_id.clone().unwrap_or_default();
    let Some(result) = runner
        .items
        .get_mut(index)
        .and_then(|item| item.result.as_mut())
    else {
        return;
    };
    let Some(step) = result.baseline.as_mut() else {
        return;
    };
    let current = step.current.clone();
    step.result = Some(loom_core::baseline::BaselineResult::default());
    if let Some(test) = result
        .outcome
        .tests
        .iter_mut()
        .find(|t| t.name.starts_with("baseline:"))
    {
        test.name = loom_core::baseline::BaselineResult::default().summary();
        test.passed = true;
    }
    result.outcome.passed = result.outcome.error.is_none()
        && result.outcome.status < 400
        && result.outcome.tests.iter().all(|t| t.passed);
    let stored = store_baselines(state, &env_id, vec![current]);
    state.status_message = Some("Baseline updated to this response".to_owned());
    state.write(vec![Change::PutBaselines(stored)]);
}
