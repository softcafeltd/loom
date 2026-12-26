use crate::app::AppState;
use crate::app::scripting::{self, Engine};
use crate::message::{Message, RunChanges, RunnerMsg};
use crate::services::http::ReqwestTransport;
use crate::state::runner::{BODY_KEPT, RunPhase, RunResult, RunnerState};
use iced::Task;
use iced::futures::SinkExt;
use loom_core::batch::{Batch, Plan};
use loom_core::domain::collection::{Collection, SavedRequest};
use loom_core::domain::group::Group;
use loom_core::domain::model::Scripts;
use loom_core::run::{Runner, SendOptions};
use std::collections::{HashMap, HashSet};
use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::Duration;
use tokio::runtime::Runtime;
use tokio::sync::mpsc::UnboundedSender;
use tokio_util::sync::CancellationToken;

/// A request to run, for its place in the list and its row of data.
pub(super) struct Listed {
    pub(super) index: usize,
    pub(super) row: Option<usize>,
    pub(super) request: Arc<SavedRequest>,
}

/// What a run needs, copied out of the app so the worker owns it.
pub(super) struct Job {
    pub(super) generation: u64,
    pub(super) cancel: CancellationToken,
    pub(super) collection: Collection,
    pub(super) groups: Vec<Group>,
    pub(super) requests: Vec<Listed>,
    pub(super) rows: Vec<loom_core::iteration::Row>,
    pub(super) batch: Batch,
    pub(super) engine: Engine,
    pub(super) runner: Runner<ReqwestTransport>,
    pub(super) delay: Duration,
    pub(super) stop_on_failure: bool,
    pub(super) note: Option<String>,
    /// How many rows the list had when the run began; rows for repeated
    /// requests are appended after them.
    pub(super) listed: usize,
}

pub(super) fn start(state: &mut AppState, indices: &[usize]) -> Task<Message> {
    let clients = state
        .http()
        .cloned()
        .and_then(|client| Ok((client, state.transport()?)));
    let (client, transport) = match clients {
        Ok(clients) => clients,
        Err(e) => {
            state.status_message = Some(format!("Couldn't set up the HTTP client: {e}"));
            return Task::none();
        }
    };
    let Some(collection) = state.runner.as_ref().and_then(|runner| {
        let collections = &mut state.collections.iter();
        collections.find(|c| c.id == runner.collection_id).cloned()
    }) else {
        return Task::none();
    };
    let requests = listed_requests(state, &collection.id, indices);
    if requests.len() < indices.len() {
        let missing = indices.len() - requests.len();
        state.status_message = Some(format!(
            "{missing} request{} no longer exist and were not run",
            if missing == 1 { "" } else { "s" }
        ));
    }
    if requests.is_empty() {
        return Task::none();
    }
    let mut batch = batch_for(state);
    batch.fetch = loom_http::TransportFetch::handle(client);
    let options = SendOptions {
        timeout: state.request_timeout(),
        ..SendOptions::default()
    };
    let groups = state.groups.clone();
    let Some(runner) = state.runner.as_mut() else {
        return Task::none();
    };
    let engine = scripting::engine(&state.policy);
    let cancel = begin(runner, &requests);
    stream_results(Job {
        generation: runner.generation,
        cancel,
        collection,
        groups,
        requests,
        rows: runner
            .options
            .data
            .as_ref()
            .map(|data| data.rows.clone())
            .unwrap_or_default(),
        batch,
        engine,
        runner: Runner::new(transport, options),
        delay: Duration::from_millis(runner.options.delay_ms()),
        stop_on_failure: runner.options.stop_on_failure,
        listed: runner.items.len(),
        note: None,
    })
}

fn listed_requests(state: &AppState, collection_id: &str, indices: &[usize]) -> Vec<Listed> {
    let Some(runner) = state.runner.as_ref() else {
        return Vec::new();
    };
    let wanted: HashSet<&str> = indices
        .iter()
        .filter_map(|&index| Some(runner.items.get(index)?.request_id.as_str()))
        .collect();
    let saved: HashMap<&str, Arc<SavedRequest>> = state
        .requests
        .get(collection_id)
        .into_iter()
        .flatten()
        .filter(|request| wanted.contains(request.id.as_str()))
        .map(|request| (request.id.as_str(), Arc::new(request.clone())))
        .collect();
    indices
        .iter()
        .filter_map(|&index| {
            let item = runner.items.get(index)?;
            Some(Listed {
                index,
                row: item.iteration,
                request: Arc::clone(saved.get(item.request_id.as_str())?),
            })
        })
        .collect()
}

fn batch_for(state: &AppState) -> Batch {
    let options = state.runner.as_ref().map(|runner| &runner.options);
    let env_id = options
        .and_then(|options| options.env_id.clone())
        .unwrap_or_default();
    let env = state.environments.iter().find(|env| env.id == env_id);
    let mut batch = Batch::new(env.cloned().unwrap_or_default());
    batch.contracts.clone_from(&state.contracts);
    batch.baseline = options.map(|options| options.baseline).unwrap_or_default();
    batch.baselines = state
        .baselines
        .values()
        .filter(|stored| stored.env_id == env_id)
        .map(|stored| (stored.snapshot.request_id.clone(), stored.snapshot.clone()))
        .collect();
    batch.globals.clone_from(&state.globals);
    batch.global_scripts = Scripts {
        pre_request: state.global_pre_request_editor.content(),
        test: state.global_test_editor.content(),
    };
    batch
}

/// Marks a new run as started, in place of the one before it.
fn begin(runner: &mut RunnerState, requests: &[Listed]) -> CancellationToken {
    if let Some(previous) = runner.cancel.take() {
        previous.cancel();
    }
    runner.generation += 1;
    runner.started_at = loom_core::time::now_millis();
    runner.done_order.clear();
    runner.phase = RunPhase::Running;
    runner.note = None;
    for listed in requests {
        if let Some(item) = runner.items.get_mut(listed.index) {
            item.result = None;
        }
    }
    let cancel = CancellationToken::new();
    runner.cancel = Some(cancel.clone());
    cancel
}

fn stream_results(job: Job) -> Task<Message> {
    let stream = iced::stream::channel(
        16,
        async move |mut out: iced::futures::channel::mpsc::Sender<RunnerMsg>| {
            let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
            let worker = tokio::task::spawn_blocking(move || work(job, &sender));
            while let Some(msg) = receiver.recv().await {
                if out.send(msg).await.is_err() {
                    break;
                }
            }
            let _ = worker.await;
        },
    );
    Task::run(stream, Message::Runner)
}

/// Sends the job's requests one after another until they are done, the run
/// is stopped, or one fails under "stop on failure".
fn work(mut job: Job, out: &UnboundedSender<RunnerMsg>) {
    match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => run_passes(&mut job, &runtime, out),
        Err(e) => eprintln!("loom: the collection runner couldn't start: {e}"),
    }
    let _ = out.send(RunnerMsg::Finished {
        generation: job.generation,
        changes: Box::new(changes(job)),
    });
}

/// One pass over the requests for each row of data.
fn run_passes(job: &mut Job, runtime: &Runtime, out: &UnboundedSender<RunnerMsg>) {
    let requests = std::mem::take(&mut job.requests);
    let mut appended = 0;
    for pass in requests.chunk_by(|a, b| a.row == b.row) {
        job.batch.iteration = pass[0].row.and_then(|row| {
            Some(loom_core::iteration::Iteration {
                index: row,
                count: job.rows.len(),
                data: job.rows.get(row)?.clone(),
            })
        });
        if run_pass(job, runtime, out, pass, &mut appended).is_break() {
            return;
        }
    }
}

fn run_pass(
    job: &mut Job,
    runtime: &Runtime,
    out: &UnboundedSender<RunnerMsg>,
    pass: &[Listed],
    appended: &mut usize,
) -> ControlFlow<()> {
    let generation = job.generation;
    let mut plan = Plan::new(
        pass.iter()
            .map(|listed| (listed.request.id.clone(), listed.request.name.clone()))
            .collect(),
    );
    let mut ran = vec![false; pass.len()];
    loop {
        if job.cancel.is_cancelled() {
            return ControlFlow::Break(());
        }
        let position = match plan.advance() {
            Ok(Some(position)) => position,
            Ok(None) => break,
            Err(e) => {
                job.note = Some(e);
                return ControlFlow::Break(());
            }
        };
        let listed = &pass[position];
        let index = if std::mem::replace(&mut ran[position], true) {
            let index = job.listed + *appended;
            *appended += 1;
            let _ = out.send(RunnerMsg::Repeated {
                generation,
                index: listed.index,
            });
            index
        } else {
            listed.index
        };
        let _ = out.send(RunnerMsg::StepStarted { generation, index });
        let Some(step) = run_step(job, runtime, &listed.request) else {
            return ControlFlow::Break(());
        };
        let passed = step.outcome.passed;
        let next = step.run.next().cloned();
        let _ = out.send(RunnerMsg::StepDone {
            generation,
            index,
            result: Box::new(result_of(step)),
        });
        if job.stop_on_failure && !passed {
            return ControlFlow::Break(());
        }
        if let Err(e) = plan.follow(next.as_ref()) {
            job.note = Some(e);
            return ControlFlow::Break(());
        }
        pause(job, runtime);
    }
    if plan.stopped_by_script() {
        job.note = Some("Stopped by script".to_owned());
    }
    ControlFlow::Continue(())
}

/// Runs one request, or returns `None` when the run was stopped meanwhile.
fn run_step(
    job: &mut Job,
    runtime: &Runtime,
    request: &SavedRequest,
) -> Option<loom_core::batch::Step> {
    let Job {
        cancel,
        batch,
        engine,
        runner,
        collection,
        groups,
        ..
    } = job;
    runtime.block_on(async {
        tokio::select! {
            biased;
            () = cancel.cancelled() => None,
            step = batch.run_step(runner, engine, collection, groups, request) => Some(step),
        }
    })
}

fn pause(job: &Job, runtime: &Runtime) {
    if job.delay.is_zero() {
        return;
    }
    runtime.block_on(async {
        tokio::select! {
            () = job.cancel.cancelled() => {}
            () = tokio::time::sleep(job.delay) => {}
        }
    });
}

pub(super) fn changes(mut job: Job) -> RunChanges {
    RunChanges {
        refreshed: job.batch.refreshed,
        env: job.batch.env,
        globals: job.batch.globals,
        collection_vars: job.batch.collection_vars.remove(&job.collection.id),
        note: job.note,
        recorded: job.batch.recorded,
    }
}

fn result_of(step: loom_core::batch::Step) -> RunResult {
    let response = step.run.response.unwrap_or_default();
    let (body, body_cut) = if response.is_binary {
        (format!("Binary body, {} bytes", response.body_size), false)
    } else {
        let kept = loom_core::text::head_capped(&response.body, BODY_KEPT);
        (kept.to_owned(), kept.len() < response.body.len())
    };
    let logs = step
        .run
        .pre_request
        .logs
        .into_iter()
        .chain(step.run.tests.logs)
        .collect();
    RunResult {
        outcome: step.outcome,
        body,
        body_cut,
        logs,
        baseline: step.baseline,
    }
}
