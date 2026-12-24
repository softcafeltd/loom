//! Scripts in worker processes: this program's side, which hands them out
//! and sends their requests, and the worker's side, which runs them.

use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use loom_core::leaks::HostRule;
use loom_core::script::{
    Effect, FetchHandle, FetchRequest, ScriptError, ScriptFetch, ScriptInput, ScriptResponse,
};
use loom_sandbox::{Ended, Job, MEMORY_LIMIT_MB, Worker, read_frame, write_frame};
use serde_json::{Value, json};

use crate::{DEADLINE, WORKER_STACK_BYTES, effects, evaluate, input_json, native, too_slow};

/// Runs scripts until this program closes the pipe or stops asking.
pub const SCRIPT_WORKER: Job = Job {
    flag: "--loom-script-worker",
    run: serve,
};

const IDLE: Duration = Duration::from_secs(60);
const MOST_WORKERS: usize = 16;
/// A worker holding more than this after a script makes way for a new one.
const KEPT_BYTES: usize = 64 * 1024 * 1024;

static POOL: Pool = Pool {
    state: Mutex::new(PoolState {
        idle: Vec::new(),
        busy: 0,
    }),
    freed: Condvar::new(),
};

struct Pool {
    state: Mutex<PoolState>,
    freed: Condvar,
}

struct PoolState {
    idle: Vec<Worker>,
    busy: usize,
}

/// The right to run one script, given back when dropped.
struct Turn;

impl Pool {
    fn lock(&self) -> MutexGuard<'_, PoolState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait_for_turn(&self) -> (Turn, Option<Worker>) {
        let mut state = self
            .freed
            .wait_while(self.lock(), |state| state.busy >= MOST_WORKERS)
            .unwrap_or_else(PoisonError::into_inner);
        state.busy += 1;
        (Turn, state.idle.pop())
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        POOL.lock().busy -= 1;
        POOL.freed.notify_one();
    }
}

pub(crate) fn run(
    program: &Path,
    source: &str,
    input: &ScriptInput,
) -> Result<Vec<Effect>, ScriptError> {
    let work = json!({ "source": source, "input": input_json(input).to_string() })
        .to_string()
        .into_bytes();
    let (_turn, mut kept) = POOL.wait_for_turn();
    loop {
        let was_kept = kept.is_some();
        let mut worker = match kept.take() {
            Some(worker) => worker,
            None => Worker::start(program, SCRIPT_WORKER.flag)
                .map_err(|e| ScriptError::new(format!("cannot start the script process: {e}")))?,
        };
        match converse(&mut worker, &work, input) {
            Ok(answer) => {
                POOL.lock().idle.push(worker);
                return answer;
            }
            Err(Ended::Finished) if was_kept => {}
            Err(ended) => return Err(stopped(ended)),
        }
    }
}

fn stopped(ended: Ended) -> ScriptError {
    match ended {
        Ended::Late => too_slow(),
        Ended::OutOfMemory => ScriptError::new(format!(
            "the script used more than {MEMORY_LIMIT_MB} MB of memory and was stopped"
        )),
        Ended::Finished | Ended::Crashed => {
            ScriptError::new("the script engine stopped unexpectedly")
        }
    }
}

fn converse(
    worker: &mut Worker,
    work: &[u8],
    input: &ScriptInput,
) -> Result<Result<Vec<Effect>, ScriptError>, Ended> {
    let until = Instant::now() + DEADLINE;
    worker.send(work)?;
    loop {
        let answer = worker.receive(until)?;
        let answer: Value = serde_json::from_slice(&answer).map_err(|_| Ended::Crashed)?;
        if let Some(asked) = answer.get("fetch") {
            let response = fetch(asked, input, until);
            worker.send(response.to_string().as_bytes())?;
        } else if let Some(text) = answer.get("effects").and_then(Value::as_str) {
            return Ok(effects(text));
        } else {
            return Ok(Err(ScriptError::new(text(&answer, "error"))));
        }
    }
}

/// Sends what the script asked for, on a thread of its own as
/// [`ScriptFetch`] wants it. The allowed hosts are applied on this side,
/// where the script cannot reach them.
fn fetch(asked: &Value, input: &ScriptInput, until: Instant) -> Value {
    let Some(port) = input.fetch.get() else {
        return json!({ "error": native::NO_FETCH });
    };
    let request = FetchRequest {
        method: text(asked, "method"),
        url: text(asked, "url"),
        headers: rows(asked, "headers"),
        body: asked.get("body").and_then(Value::as_str).map(str::to_owned),
        timeout: until.saturating_duration_since(Instant::now()),
        hosts: input.hosts.clone(),
    };
    let answer = thread::scope(|scope| scope.spawn(|| port.fetch(request)).join())
        .unwrap_or_else(|_| Err("the request could not be sent".to_owned()));
    match answer {
        Ok(response) => json!({
            "status": response.status,
            "reason": response.reason,
            "timeMs": response.time_ms,
            "body": response.body,
            "headers": response.headers,
        }),
        Err(error) => json!({ "error": error }),
    }
}

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn rows(value: &Value, key: &str) -> Vec<(String, String)> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|row| {
                    let name = row.get(0)?.as_str()?;
                    Some((name.to_owned(), row.get(1)?.as_str()?.to_owned()))
                })
                .collect()
        })
        .unwrap_or_default()
}

enum Event {
    Received(Vec<u8>),
    Closed,
    Fetch(FetchRequest, Sender<Vec<u8>>),
    Finished(Result<String, ScriptError>),
}

fn serve() {
    let (sender, events) = mpsc::channel();
    let from_program = sender.clone();
    thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        while let Ok(Some(frame)) = read_frame(&mut input) {
            if from_program.send(Event::Received(frame)).is_err() {
                return;
            }
        }
        let _ = from_program.send(Event::Closed);
    });
    while let Ok(Event::Received(work)) = events.recv_timeout(IDLE) {
        if start(&work, &sender).is_err() {
            return;
        }
        drop(work);
        let mut asking: Option<Sender<Vec<u8>>> = None;
        loop {
            let answer = match events.recv_timeout(2 * DEADLINE) {
                Ok(Event::Received(response)) => {
                    if let Some(script) = asking.take() {
                        let _ = script.send(response);
                    }
                    continue;
                }
                Ok(Event::Fetch(request, script)) => {
                    asking = Some(script);
                    json!({ "fetch": {
                        "method": request.method,
                        "url": request.url,
                        "headers": request.headers,
                        "body": request.body,
                    }})
                }
                Ok(Event::Finished(Ok(effects))) => json!({ "effects": effects }),
                Ok(Event::Finished(Err(error))) => json!({ "error": error.to_string() }),
                Ok(Event::Closed)
                | Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                    return;
                }
            };
            let is_last = answer.get("fetch").is_none();
            if write_frame(&mut std::io::stdout().lock(), answer.to_string().as_bytes()).is_err() {
                return;
            }
            if is_last {
                break;
            }
        }
        if loom_sandbox::used_memory() > KEPT_BYTES {
            return;
        }
    }
}

fn start(work: &[u8], events: &Sender<Event>) -> std::io::Result<()> {
    let work: Value = serde_json::from_slice(work).map_err(std::io::Error::other)?;
    let (source, input) = (text(&work, "source"), text(&work, "input"));
    let events = events.clone();
    thread::Builder::new()
        .stack_size(WORKER_STACK_BYTES)
        .spawn(move || {
            let fetch = FetchHandle::new(Arc::new(ThroughProgram(events.clone())));
            native::install_fetch(fetch, HostRule::default(), Instant::now(), DEADLINE);
            let _ = events.send(Event::Finished(evaluate(&source, &input)));
        })
        .map(drop)
}

/// Has the program that started this worker send the request.
struct ThroughProgram(Sender<Event>);

impl ScriptFetch for ThroughProgram {
    fn fetch(&self, request: FetchRequest) -> Result<ScriptResponse, String> {
        let lost = || "the request could not be sent".to_owned();
        let (sender, response) = mpsc::channel();
        self.0
            .send(Event::Fetch(request, sender))
            .map_err(|_| lost())?;
        let response = response.recv().map_err(|_| lost())?;
        let response: Value = serde_json::from_slice(&response).map_err(|_| lost())?;
        if response.get("error").is_some() {
            return Err(text(&response, "error"));
        }
        Ok(ScriptResponse {
            status: response
                .get("status")
                .and_then(Value::as_u64)
                .and_then(|status| u16::try_from(status).ok())
                .unwrap_or_default(),
            reason: text(&response, "reason"),
            time_ms: response
                .get("timeMs")
                .and_then(Value::as_u64)
                .unwrap_or_default(),
            body: text(&response, "body"),
            headers: rows(&response, "headers"),
            ..ScriptResponse::default()
        })
    }
}
