use std::path::{Path, PathBuf};
use std::sync::Arc;

use iced::Task;
use loom_core::domain::graphql_schema::GraphqlSchema;
use loom_core::run::{Response, Runner, SendOptions};
use loom_core::script::ScriptsOutcome;
use loom_core::script_chain::Listen;
use loom_core::store::Change;
use loom_graphql::{INTROSPECTION_QUERY, MAX_SOURCE_BYTES, Schema};

use crate::app::request_ops::run_pre_request_scripts;
use crate::app::{AppState, scripting, specs};
use crate::domain::environment::AppEnvironment;
use crate::domain::model::{BodyKind, BodySettings, Request};
use crate::domain::request::HttpMethod;
use crate::jobs::JobKind;
use crate::message::{AppMsg, GraphqlMsg, Message, ReadSchema};
use crate::state::graphql::{LoadedSchema, SchemaKey, SchemaStatus};
use crate::state::protection::SendPurpose;

pub(super) fn pressed(state: &mut AppState) -> Task<Message> {
    let tab_id = state.tabs.active_tab().id.clone();
    state.protection.forget_confirmation(&tab_id);
    ask_or_fetch(state)
}

pub(super) fn accept_leaks(state: &mut AppState) -> Task<Message> {
    let panel = &mut state.tabs.active_tab_mut().graphql;
    if let SchemaStatus::HeldBack(leaks) = std::mem::take(&mut panel.status) {
        panel.accepted_leaks = leaks;
    }
    ask_or_fetch(state)
}

/// Fetches the active tab's schema the way its request is sent, after the
/// question a protected environment asks.
pub(in crate::app::update) fn ask_or_fetch(state: &mut AppState) -> Task<Message> {
    let tab = state.tabs.active_tab_mut();
    if !tab.edits_graphql() {
        return Task::none();
    }
    if tab.url.trim().is_empty() {
        tab.graphql.status = failed("Enter the server's address first.");
        return Task::none();
    }
    let tab_id = tab.id.clone();
    if let Some(question) = state.protection_question(&tab_id, &HttpMethod::Post) {
        state.protection.pending = Some(question.asking_for(SendPurpose::Schema));
        return Task::none();
    }
    let tab = state.tabs.active_tab();
    let request = introspection(state.with_inherited_auth(tab, tab.to_request()));
    let chain = state.script_chain(tab, Listen::PreRequest);
    let env = state.active_env().cloned();
    let engine = scripting::engine(&state.policy);
    let tab = state.tabs.active_tab_mut();
    tab.graphql.status = SchemaStatus::Loading;
    let (generation, cancel) = tab.jobs.start(JobKind::Schema);
    Task::perform(
        run_pre_request_scripts(cancel, engine, request, chain, env),
        move |ran| match ran {
            Some((request, env, scripts)) => Message::Graphql(GraphqlMsg::Prepared {
                tab_id: tab_id.clone(),
                generation,
                request: Box::new(request),
                env,
                scripts: Box::new(scripts),
            }),
            None => Message::App(AppMsg::Noop),
        },
    )
}

fn introspection(mut request: Request) -> Request {
    request.method = HttpMethod::Post;
    request.body = BodySettings {
        kind: BodyKind::GraphQl,
        text: INTROSPECTION_QUERY.to_owned(),
        ..BodySettings::default()
    };
    request
}

fn failed(problem: impl Into<String>) -> SchemaStatus {
    SchemaStatus::Failed(problem.into())
}

/// Applies what the scripts did and sends the request, unless a script, the
/// protected environment or a secret on its way out holds it back.
pub(super) fn prepared(
    state: &mut AppState,
    tab_id: &str,
    generation: u64,
    request: Request,
    env: Option<AppEnvironment>,
    scripts: &ScriptsOutcome,
) -> Task<Message> {
    let collection_id = state
        .tabs
        .get_mut(tab_id)
        .and_then(|tab| tab.saved_as.as_ref().map(|(id, _)| id.clone()));
    scripting::apply_env_changes(state, env, scripts);
    scripting::save_collection_changes(state, collection_id.as_deref(), scripts);
    scripting::save_global_changes(state, scripts);
    let is_current = state
        .tabs
        .get_mut(tab_id)
        .is_some_and(|tab| tab.jobs.is_current(JobKind::Schema, generation));
    if !is_current {
        return Task::none();
    }
    let sent = match held_back(state, tab_id, &request, scripts) {
        Some(status) => Err(status),
        None => state
            .transport()
            .map_err(|problem| failed(format!("Couldn't set up the HTTP client: {problem}"))),
    };
    let timeout = state.timeout_for(request.timeout_ms);
    let active_env = state
        .tabs
        .tabs
        .iter()
        .find(|tab| tab.id == tab_id)
        .and_then(|tab| state.effective_env_for(tab));
    let Some(tab) = state.tabs.get_mut(tab_id) else {
        return Task::none();
    };
    let transport = match sent {
        Ok(transport) => transport,
        Err(status) => {
            tab.jobs.cancel(JobKind::Schema);
            tab.graphql.status = status;
            return Task::none();
        }
    };
    let runner = Runner::new(
        transport,
        SendOptions {
            timeout,
            body_limit: MAX_SOURCE_BYTES,
            retry: request.retry,
        },
    );
    let (generation, cancel) = tab.jobs.start(JobKind::Schema);
    let tab_id = tab.id.clone();
    Task::perform(
        async move {
            let answered = async {
                let request = request.resolve(active_env.as_ref()).with_accepted_address();
                let execution = runner.execute(request).await;
                let source = body_text(&execution.outcome.map_err(|e| e.to_string())?)?;
                read_off_thread(source).await
            };
            tokio::select! {
                biased;
                () = cancel.cancelled() => None,
                result = answered => Some(result),
            }
        },
        move |result| arrival(&tab_id, generation, result),
    )
}

/// Why the schema can't be asked for as things are, if so.
fn held_back(
    state: &mut AppState,
    tab_id: &str,
    request: &Request,
    scripts: &ScriptsOutcome,
) -> Option<SchemaStatus> {
    if let Some(problem) = &scripts.error {
        return Some(failed(problem));
    }
    if scripts.skipped {
        return Some(failed("Skipped by script: pm.execution.skipRequest()"));
    }
    if let Some(question) = state.protection_question(tab_id, &request.method) {
        state
            .protection
            .pending
            .get_or_insert(question.asking_for(SendPurpose::Schema));
        return Some(SchemaStatus::Idle);
    }
    let leaks = state.leaks_in(tab_id, request);
    let accepted = state
        .tabs
        .get_mut(tab_id)
        .map(|tab| tab.graphql.accepted_leaks.as_slice())
        .unwrap_or_default();
    (!leaks.is_empty() && accepted != leaks).then_some(SchemaStatus::HeldBack(leaks))
}

fn body_text(response: &Response) -> Result<String, String> {
    if response.truncated {
        return Err(format!(
            "The schema is longer than {}.",
            loom_core::text::human_size(MAX_SOURCE_BYTES)
        ));
    }
    let text = String::from_utf8_lossy(&response.body).into_owned();
    if (200..300).contains(&response.status) || looks_like_graphql(&text) {
        return Ok(text);
    }
    Err(format!(
        "The server answered {} {}.",
        response.status, response.reason
    ))
}

/// Servers may answer a refused query with an error status and still say why.
fn looks_like_graphql(text: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(text).is_ok_and(|answer| {
        answer
            .get("errors")
            .is_some_and(serde_json::Value::is_array)
    })
}

fn arrival(tab_id: &str, generation: u64, result: Option<Result<ReadSchema, String>>) -> Message {
    match result {
        Some(result) => Message::Graphql(GraphqlMsg::Arrived {
            tab_id: tab_id.to_owned(),
            generation,
            result,
        }),
        None => Message::App(AppMsg::Noop),
    }
}

async fn read_off_thread(source: String) -> Result<ReadSchema, String> {
    tokio::task::spawn_blocking(move || read(source))
        .await
        .map_err(|e| e.to_string())?
}

fn read(source: String) -> Result<ReadSchema, String> {
    let schema = Schema::parse(&source).map_err(|problem| problem.to_string())?;
    Ok(ReadSchema {
        loaded: Arc::new(LoadedSchema {
            schema,
            fetched_at: specs::now_secs(),
        }),
        source: source.into(),
    })
}

pub(super) fn pick_file(tab_id: String) -> Task<Message> {
    Task::perform(
        rfd::AsyncFileDialog::new()
            .set_title("Open a GraphQL schema")
            .add_filter(
                "GraphQL schema",
                &["graphql", "graphqls", "gql", "sdl", "json"],
            )
            .pick_file(),
        move |picked| match picked {
            Some(file) => Message::Graphql(GraphqlMsg::FilePicked {
                tab_id: tab_id.clone(),
                path: file.path().to_path_buf(),
            }),
            None => Message::App(AppMsg::Noop),
        },
    )
}

pub(super) fn read_file(state: &mut AppState, tab_id: &str, path: PathBuf) -> Task<Message> {
    let Some(tab) = state.tabs.get_mut(tab_id) else {
        return Task::none();
    };
    tab.graphql.status = SchemaStatus::Loading;
    let (generation, cancel) = tab.jobs.start(JobKind::Schema);
    let tab_id = tab.id.clone();
    Task::perform(
        async move {
            let reading = tokio::task::spawn_blocking(move || read(file_text(&path)?));
            tokio::select! {
                biased;
                () = cancel.cancelled() => None,
                result = reading => Some(result.unwrap_or_else(|e| Err(e.to_string()))),
            }
        },
        move |result| arrival(&tab_id, generation, result),
    )
}

fn file_text(path: &Path) -> Result<String, String> {
    let unreadable = |e: std::io::Error| format!("Couldn't read {}: {e}", path.display());
    let size = std::fs::metadata(path).map_err(unreadable)?.len();
    if size > u64::try_from(MAX_SOURCE_BYTES).unwrap_or(u64::MAX) {
        return Err(format!(
            "{} is longer than {}.",
            path.display(),
            loom_core::text::human_size(MAX_SOURCE_BYTES)
        ));
    }
    std::fs::read_to_string(path).map_err(unreadable)
}

pub(super) fn arrived(
    state: &mut AppState,
    tab_id: &str,
    generation: u64,
    result: Result<ReadSchema, String>,
) {
    let Some(tab) = state.tabs.get_mut(tab_id) else {
        return;
    };
    if !tab.jobs.is_current(JobKind::Schema, generation) {
        return;
    }
    let ReadSchema { loaded, source } = match result {
        Ok(read) => read,
        Err(problem) => {
            tab.graphql.status = SchemaStatus::Failed(problem);
            return;
        }
    };
    tab.graphql.status = SchemaStatus::Idle;
    let Some(key) = tab.graphql.key.clone() else {
        return;
    };
    state.write(vec![Change::PutGraphqlSchema(Box::new(
        GraphqlSchema::new(
            key.collection_id.clone(),
            key.endpoint.clone(),
            &*source,
            loaded.fetched_at,
        ),
    ))]);
    state.graphql_schemas.insert(key, loaded);
}

/// Points the active tab at `key`, showing the schema kept for it if any. A
/// request just saved to a collection takes its schema along.
pub(super) fn move_to(state: &mut AppState, key: SchemaKey) -> Task<Message> {
    let tab = state.tabs.active_tab_mut();
    let previous = tab.graphql.key.replace(key.clone());
    let unsaved = previous.filter(|previous| {
        previous.collection_id.is_none()
            && previous.endpoint == key.endpoint
            && tab.graphql.loaded.is_some()
    });
    tab.graphql.status = SchemaStatus::Idle;
    tab.graphql.show_schema(None);
    let (generation, cancel) = tab.jobs.start(JobKind::Schema);
    if key.endpoint.is_empty() || state.graphql_schemas.contains_key(&key) {
        return Task::none();
    }
    let tab_id = tab.id.clone();
    let Some(store) = &state.store else {
        return Task::none();
    };
    let wanted = key.clone();
    let kept = store.read(move |store| {
        let conn = store.connection();
        let own =
            loom_store::graphql_schema(conn, wanted.collection_id.as_deref(), &wanted.endpoint)?;
        match (own, unsaved) {
            (None, Some(unsaved)) => Ok(loom_store::graphql_schema(conn, None, &unsaved.endpoint)?),
            (own, _) => Ok(own),
        }
    });
    Task::perform(
        async move {
            let kept = tokio::select! {
                biased;
                () = cancel.cancelled() => None,
                kept = kept => kept.ok().flatten(),
            }?;
            tokio::task::spawn_blocking(move || {
                Some(Arc::new(LoadedSchema {
                    schema: Schema::parse(&kept.source).ok()?,
                    fetched_at: kept.fetched_at,
                }))
            })
            .await
            .ok()?
        },
        move |found| {
            Message::Graphql(GraphqlMsg::Restored {
                tab_id: tab_id.clone(),
                generation,
                key: key.clone(),
                found,
            })
        },
    )
}

pub(super) fn restored(
    state: &mut AppState,
    tab_id: &str,
    generation: u64,
    key: SchemaKey,
    found: Option<Arc<LoadedSchema>>,
) {
    let is_current = state
        .tabs
        .get_mut(tab_id)
        .is_some_and(|tab| tab.jobs.is_current(JobKind::Schema, generation));
    if let Some(found) = found.filter(|_| is_current) {
        state.graphql_schemas.entry(key).or_insert(found);
    }
}
