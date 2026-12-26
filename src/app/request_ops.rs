use std::time::Duration;

use iced::Task;
use loom_core::leaks::{Leak, find_leaks};
use loom_core::run::{Runner, SendOptions};
use loom_core::script::{ScriptChain, ScriptsOutcome, prepare};
use loom_core::script_chain::{Listen, build_chain};
use loom_core::store::{Change, WorkspaceStore};
use tokio_util::sync::CancellationToken;

use crate::{
    domain::collection::SavedRequest,
    domain::environment::AppEnvironment,
    domain::group::inherited_auth,
    domain::model::{AuthKind, Request},
    domain::oauth2::{Authorization, OAuth2Auth, OAuth2Grant, TokenSet, parse_token_response},
    domain::resolved::ResolvedRequest,
    jobs::JobKind,
    message::{AppMsg, FormatTarget, Message},
    services::format,
    services::http::{HttpResult, ReqwestTransport},
    state::tabs::{RequestTabState, TokenFetch},
};
use loom_core::leaks::HostRule;
use loom_core::run::Refreshed;
use loom_http::{BodyFile, EventSink, StreamUpdate};
use loom_serve::Callback;

use super::AppState;
use super::scripting::{self, Engine};
use super::update::download;

pub(crate) fn format_body(
    tab: &mut RequestTabState,
    text: String,
    target: FormatTarget,
) -> Task<Message> {
    let use_tabs = tab.body_indent_tabs;
    let tab_id = tab.id.clone();
    let (generation, cancel) = tab.jobs.start(JobKind::Format);
    Task::perform(
        async move {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => AppMsg::Noop,
                out = tokio::task::spawn_blocking(move || format::pretty_json(&text, use_tabs)) => {
                    match out {
                        Ok(Some(text)) => AppMsg::Formatted { generation, tab_id, target, text },
                        _ => AppMsg::Noop,
                    }
                }
            }
        },
        Message::App,
    )
}

/// Ends `tab`'s send before anything went out, with `error` as its outcome.
/// A send still out from before is dropped: its late response would
/// otherwise land over this one.
fn fail_before_sending(tab: &mut RequestTabState, error: String, timeout_ms: u64) {
    tab.jobs.cancel(JobKind::Request);
    tab.is_loading = false;
    tab.set_response(
        crate::domain::response::HttpResponse {
            error: Some(error),
            ..Default::default()
        },
        timeout_ms,
    );
}

/// Sends the active tab the way [`Runner::run`] does, split where the app
/// has to touch its state: the pre-request scripts run as a task, the send
/// follows in [`finish_pre_request`], and the test scripts run as a task
/// when its result arrives.
pub(crate) fn send_request(state: &mut AppState) -> Task<Message> {
    let (model, chain, collection_id) = {
        let tab = state.tabs.active_tab();
        (
            state.with_inherited_auth(tab, tab.to_request()),
            state.script_chain(tab, Listen::PreRequest),
            tab.saved_as
                .as_ref()
                .map(|(collection_id, _)| collection_id.clone()),
        )
    };
    let env = state.active_env().cloned();
    let engine = scripting::engine(&state.policy);
    let tab = state.tabs.active_tab_mut();
    tab.is_loading = true;
    tab.forget_stream();
    tab.response = None;
    tab.script_error = None;
    tab.leak_warning.clear();
    tab.test_results.clear();
    let (generation, cancel) = tab.jobs.start(JobKind::Request);
    let tab_id = tab.id.clone();

    let refresher = model_runner(state);
    let tab_variables = state.effective_env();

    Task::perform(
        async move {
            let (mut model, env, mut scripts) =
                run_pre_request_scripts(cancel, engine, model, chain, env).await?;
            let mut refreshed = None;
            if let Some(refresher) =
                refresher.filter(|_| scripts.error.is_none() && !scripts.skipped)
            {
                match refresher
                    .refresh_token(&mut model.auth, tab_variables.as_ref())
                    .await
                {
                    Ok(fresh) => refreshed = fresh,
                    Err(error) => scripts.error = Some(error),
                }
            }
            Some((model, env, scripts, refreshed))
        },
        move |ran| {
            Message::App(match ran {
                Some((model, env, scripts, refreshed)) => AppMsg::PreRequestDone {
                    refreshed,
                    generation,
                    tab_id: tab_id.clone(),
                    collection_id: collection_id.clone(),
                    request: Box::new(model),
                    env,
                    scripts: Box::new(scripts),
                },
                None => AppMsg::Noop,
            })
        },
    )
}

fn model_runner(state: &mut AppState) -> Option<Runner<ReqwestTransport>> {
    let timeout = state.request_timeout();
    let client = state.http().ok()?.clone();
    Some(Runner::new(
        ReqwestTransport::new(client),
        send_options(timeout, None),
    ))
}

pub(crate) fn store_tokens(state: &mut AppState, fresh: &Refreshed) {
    let mut changes = Vec::new();
    let holds = |oauth2: &OAuth2Auth| oauth2.refresh_token == fresh.used;
    for tab in &mut state.tabs.tabs {
        if holds(&tab.oauth2) {
            tab.oauth2.take_tokens(&fresh.auth);
        }
    }
    for collection in &mut state.collections {
        if holds(&collection.auth.oauth2) {
            collection.auth.oauth2.take_tokens(&fresh.auth);
            changes.push(Change::PutCollection(collection.clone()));
        }
    }
    for group in &mut state.groups {
        if holds(&group.auth.oauth2) {
            group.auth.oauth2.take_tokens(&fresh.auth);
            changes.push(Change::SetGroupAuth {
                id: group.id.clone(),
                auth: group.auth.clone(),
            });
        }
    }
    for requests in state.requests.values_mut() {
        for request in requests {
            if holds(&request.oauth2) {
                request.oauth2.take_tokens(&fresh.auth);
                changes.push(Change::PutRequest(Box::new(request.clone())));
            }
        }
    }
    state.write(changes);
}

/// Runs `chain` off the UI thread; `None` once cancelled.
pub(crate) async fn run_pre_request_scripts(
    cancel: CancellationToken,
    engine: Engine,
    mut model: Request,
    chain: ScriptChain,
    mut env: Option<AppEnvironment>,
) -> Option<(Request, Option<AppEnvironment>, ScriptsOutcome)> {
    let running = tokio::task::spawn_blocking(move || {
        let scripts = prepare(&engine, &chain, &mut model, env.as_mut());
        (model, env, scripts)
    });
    tokio::select! {
        biased;
        () = cancel.cancelled() => None,
        ran = running => ran.ok(),
    }
}

/// Applies what the pre-request scripts did, then sends `model` unless one
/// failed or the send was replaced while they ran.
pub(crate) fn finish_pre_request(
    state: &mut AppState,
    generation: u64,
    tab_id: &str,
    collection_id: Option<&str>,
    model: Request,
    env: Option<AppEnvironment>,
    mut scripts: ScriptsOutcome,
) -> Task<Message> {
    let env_id = env.as_ref().map(|e| e.id.clone());
    scripting::apply_env_changes(state, env, &scripts);
    scripting::save_collection_changes(state, collection_id, &scripts);
    scripting::save_global_changes(state, &scripts);
    let timeout = state.timeout_for(model.timeout_ms);
    let timeout_ms = u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX);
    let Some(tab) = state.tabs.get_mut(tab_id) else {
        return Task::none();
    };
    if !tab.jobs.is_current(JobKind::Request, generation) {
        return Task::none();
    }
    if let Some(error) = scripts.error.take() {
        tab.script_error = Some(error.clone());
        fail_before_sending(tab, error, timeout_ms);
        return Task::none();
    }
    if scripts.next.is_some() {
        scripts
            .logs
            .push("setNextRequest applies in the runner only and was ignored".to_owned());
    }
    if scripts.skipped {
        scripts
            .logs
            .push("Skipped by script: pm.execution.skipRequest()".to_owned());
        if let Some(tab) = state.tabs.get_mut(tab_id) {
            tab.set_script_logs(scripts.logs);
            fail_before_sending(
                tab,
                "Skipped by script: nothing was sent".to_owned(),
                timeout_ms,
            );
        }
        return Task::none();
    }
    if let Some(question) = state.protection_question(tab_id, &model.method) {
        if let Some(tab) = state.tabs.get_mut(tab_id) {
            tab.set_script_logs(scripts.logs);
            fail_before_sending(
                tab,
                format!(
                    "Not sent: {} is protected and this {} was not confirmed",
                    question.env_name, question.method
                ),
                timeout_ms,
            );
        }
        state.protection.pending.get_or_insert(question);
        return Task::none();
    }
    let leaks = state.leaks_in(tab_id, &model);
    if let Some(tab) = state.tabs.get_mut(tab_id)
        && !leaks.is_empty()
        && tab.accepted_leaks != leaks
    {
        tab.set_script_logs(scripts.logs);
        tab.is_loading = false;
        tab.leak_warning = leaks;
        return Task::none();
    }
    send_prepared(state, tab_id, env_id, model, timeout, scripts.logs)
}

fn send_prepared(
    state: &mut AppState,
    tab_id: &str,
    env_id: Option<String>,
    model: Request,
    timeout: Duration,
    script_logs: Vec<String>,
) -> Task<Message> {
    let transport = match state.transport() {
        Ok(transport) => transport,
        Err(e) => {
            if let Some(tab) = state.tabs.get_mut(tab_id) {
                fail_before_sending(
                    tab,
                    format!("Couldn't set up the HTTP client: {e}"),
                    u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX),
                );
            }
            return Task::none();
        }
    };
    let Some(tab) = state.tabs.tabs.iter().find(|t| t.id == tab_id) else {
        return Task::none();
    };
    let active_env = state.effective_env_for(tab);
    let Some(tab) = state.tabs.get_mut(tab_id) else {
        return Task::none();
    };
    tab.set_script_logs(script_logs);
    tab.sent_unresolved = model.unresolved(active_env.as_ref());
    let (generation, cancel) = tab.jobs.start(JobKind::Request);
    let tab_id = tab.id.clone();
    let (transport, arriving) = match &tab.download {
        Some(download) => {
            let (file, progress) = BodyFile::new(download.path.clone());
            (
                transport.with_body_file(file),
                download::follow(progress, generation, tab_id.clone()),
            )
        }
        None => {
            let (updates, received) = tokio::sync::mpsc::channel(STREAM_BACKLOG);
            let stop = CancellationToken::new();
            let sink = EventSink {
                updates,
                stop: stop.clone(),
            };
            (
                transport.with_events(sink),
                stream_updates(received, generation, tab_id.clone(), stop),
            )
        }
    };
    let runner = Runner::new(transport, send_options(timeout, model.retry));

    let answered = Task::perform(
        async move {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => None,
                execution = runner.execute(model.resolve(active_env.as_ref()).with_accepted_address()) => {
                    Some(HttpResult { tab_id, env_id, request: model, response: execution.into() })
                }
            }
        },
        move |outcome| match outcome {
            Some(result) => Message::App(AppMsg::HttpResponse {
                generation,
                result: Box::new(result),
            }),
            None => Message::App(AppMsg::Noop),
        },
    );
    Task::batch([answered, arriving])
}

/// Updates of an event stream waiting for the reducer; a full backlog slows
/// the stream down instead of growing.
const STREAM_BACKLOG: usize = 32;

fn stream_updates(
    received: tokio::sync::mpsc::Receiver<StreamUpdate>,
    generation: u64,
    tab_id: String,
    stop: CancellationToken,
) -> Task<Message> {
    let updates = futures_util::stream::unfold(received, |mut received| async move {
        received.recv().await.map(|update| (update, received))
    });
    Task::run(updates, move |update| {
        Message::App(AppMsg::StreamUpdate {
            generation,
            tab_id: tab_id.clone(),
            stop: stop.clone(),
            update,
        })
    })
}

pub(crate) fn send_options(
    timeout: Duration,
    retry: Option<loom_core::retry::Retry>,
) -> SendOptions {
    SendOptions {
        timeout,
        retry,
        ..SendOptions::default()
    }
}

impl AppState {
    pub(crate) fn leaks_in(&self, tab_id: &str, model: &Request) -> Vec<Leak> {
        let Some(tab) = self.tabs.tabs.iter().find(|t| t.id == tab_id) else {
            return Vec::new();
        };
        let env = self.effective_env_for(tab);
        find_leaks(
            &model.resolve(env.as_ref()),
            &self.secrets_for(tab),
            self.active_env(),
        )
    }

    /// The scripts that run before `tab`'s own in `listen`'s phase: the
    /// global one, then those of the collection and folders it is saved in.
    pub(crate) fn script_chain(&self, tab: &RequestTabState, listen: Listen) -> ScriptChain {
        let global = match listen {
            Listen::PreRequest => self.global_pre_request_editor.content(),
            Listen::Test => self.global_test_editor.content(),
        };
        let saved = tab
            .saved_as
            .as_ref()
            .and_then(|(collection_id, request_id)| {
                let collection = self.collections.iter().find(|c| &c.id == collection_id)?;
                let group_id = self
                    .requests
                    .get(collection_id)
                    .and_then(|requests| requests.iter().find(|r| &r.id == request_id))
                    .and_then(|r| r.group_id.as_deref());
                Some(build_chain(
                    &global,
                    collection,
                    &self.groups,
                    group_id,
                    listen,
                ))
            });
        let mut chain = saved.unwrap_or_else(|| {
            let label = match listen {
                Listen::PreRequest => "Global pre-request script",
                Listen::Test => "Global test script",
            };
            ScriptChain::single(label, &global)
        });
        chain.globals = loom_core::script_chain::variable_pairs(&self.globals);
        chain.secrets.add_variables(&self.globals);
        if let Ok(client) = self.http() {
            chain.fetch = loom_http::TransportFetch::handle(client.clone());
        }
        if listen == Listen::Test
            && let Some((collection_id, _)) = &tab.saved_as
        {
            chain.contract = self
                .contracts
                .get(collection_id)
                .cloned()
                .unwrap_or_default();
        }
        chain
    }

    /// `request` with the auth it inherits filled in from its folders and
    /// collection. A tab that was never saved has no parent, so inheriting
    /// sends nothing.
    pub(crate) fn with_inherited_auth(
        &self,
        tab: &RequestTabState,
        mut request: Request,
    ) -> Request {
        if request.auth.active != AuthKind::Inherit {
            return request;
        }
        let parent = tab
            .saved_as
            .as_ref()
            .and_then(|(collection_id, request_id)| {
                let collection = self.collections.iter().find(|c| &c.id == collection_id)?;
                let group_id = self
                    .requests
                    .get(collection_id)
                    .and_then(|requests| requests.iter().find(|r| &r.id == request_id))
                    .and_then(|r| r.group_id.as_deref());
                Some(inherited_auth(collection, &self.groups, group_id))
            })
            .unwrap_or_default();
        request.auth = request.auth.resolved_against(&parent);
        request
    }
}

pub(crate) struct TokenCall {
    step: TokenStep,
    runner: Runner<ReqwestTransport>,
}

enum TokenStep {
    Post(Box<ResolvedRequest<'static>>),
    Login {
        authorization: Authorization,
        oauth2: Box<OAuth2Auth>,
        env: Option<Box<AppEnvironment>>,
    },
}

type Tokens = Result<TokenSet, String>;

async fn exchange(runner: &Runner<ReqwestTransport>, request: ResolvedRequest<'static>) -> Tokens {
    let response = runner
        .execute(request)
        .await
        .outcome
        .map_err(|error| error.to_string())?;
    parse_token_response(response.status, &response.body).map_err(|error| error.to_string())
}

fn open_browser(url: &str) -> Result<(), String> {
    if cfg!(test) {
        return Ok(());
    }
    open::that_detached(url)
        .map_err(|error| format!("Couldn't open the browser, so copy the link: {error}"))
}

async fn log_in(
    runner: &Runner<ReqwestTransport>,
    authorization: Authorization,
    oauth2: &OAuth2Auth,
    env: Option<&AppEnvironment>,
    cancel: CancellationToken,
) -> Tokens {
    let callback = Callback::bind(authorization.port).await?;
    let waiting = callback.code(authorization.state.clone(), cancel);
    let url = authorization.url.clone();
    tokio::task::spawn_blocking(move || {
        let _ = open_browser(&url);
    });
    let code = waiting.await?;
    let request = oauth2
        .code_request(env, &authorization, &code)
        .map_err(|error| error.to_string())?;
    exchange(runner, request).await
}

impl TokenCall {
    pub(crate) fn link(&self) -> Option<String> {
        match &self.step {
            TokenStep::Post(_) => None,
            TokenStep::Login { authorization, .. } => Some(authorization.url.clone()),
        }
    }

    pub(crate) fn run(
        self,
        cancel: CancellationToken,
        done: impl FnOnce(Tokens) -> Message + Send + 'static,
    ) -> Task<Message> {
        let Self { step, runner } = self;
        Task::perform(
            async move {
                let stop = cancel.clone();
                let work = async {
                    match step {
                        TokenStep::Post(request) => exchange(&runner, *request).await,
                        TokenStep::Login {
                            authorization,
                            oauth2,
                            env,
                        } => log_in(&runner, authorization, &oauth2, env.as_deref(), stop).await,
                    }
                };
                tokio::select! {
                    biased;
                    () = cancel.cancelled() => None,
                    tokens = work => Some(tokens),
                }
            },
            move |outcome| match outcome {
                Some(result) => done(result),
                None => Message::App(AppMsg::Noop),
            },
        )
    }
}

pub(crate) fn token_call(
    state: &mut AppState,
    oauth2: &OAuth2Auth,
    env: Option<&AppEnvironment>,
    refresh: bool,
) -> Result<TokenCall, String> {
    let step = if refresh {
        TokenStep::Post(Box::new(
            oauth2
                .refresh_request(env)
                .map_err(|error| error.to_string())?,
        ))
    } else if oauth2.grant == OAuth2Grant::AuthorizationCode {
        let authorization = oauth2
            .authorization(env)
            .map_err(|error| error.to_string())?;
        HostRule::of(env)
            .check_address(&authorization.url)
            .map_err(|refused| refused.to_string())?;
        state
            .policy
            .check_address(&authorization.url)
            .map_err(|refused| refused.to_string())?;
        TokenStep::Login {
            authorization,
            oauth2: Box::new(oauth2.clone()),
            env: env.cloned().map(Box::new),
        }
    } else {
        TokenStep::Post(Box::new(
            oauth2
                .token_request(env)
                .map_err(|error| error.to_string())?,
        ))
    };
    let client = state
        .http()
        .map_err(|error| format!("Couldn't set up the HTTP client: {error}"))?
        .clone();
    let runner = Runner::new(
        ReqwestTransport::new(client),
        send_options(state.request_timeout(), None),
    );
    Ok(TokenCall { step, runner })
}

pub(crate) fn fetch_oauth2_token(state: &mut AppState, refresh: bool) -> Task<Message> {
    let env = state.effective_env();
    let oauth2 = state.tabs.active_tab().oauth2.clone();
    let call = match token_call(state, &oauth2, env.as_ref(), refresh) {
        Ok(call) => call,
        Err(error) => {
            state.tabs.active_tab_mut().token_fetch = TokenFetch::Failed(error);
            return Task::none();
        }
    };
    let link = call.link();
    let tab = state.tabs.active_tab_mut();
    tab.token_fetch = link.map_or(TokenFetch::Fetching, TokenFetch::AwaitingBrowser);
    let (generation, cancel) = tab.jobs.start(JobKind::Token);
    let tab_id = tab.id.clone();
    call.run(cancel, move |result| {
        Message::App(AppMsg::OAuth2TokenFetched {
            generation,
            tab_id,
            result,
        })
    })
}

/// Where a saved request lives.
pub(crate) struct Placement {
    pub collection_id: String,
    pub group_id: Option<String>,
    pub sort_order: i64,
}

impl Placement {
    /// After the last request directly in `group_id`, or in the collection's
    /// root without one.
    pub(crate) fn last_in(
        state: &AppState,
        collection_id: String,
        group_id: Option<String>,
    ) -> Self {
        let parent = group_id.as_deref().unwrap_or(&collection_id);
        let sort_order = state.requests.get(&collection_id).map_or(0, |reqs| {
            crate::app::tree::next_request_order(reqs, parent, group_id.is_none())
        });
        Self {
            collection_id,
            group_id,
            sort_order,
        }
    }
}

/// The request tab `tab_id` is saved as and where it lives, while that
/// place still exists. A request missing from a live collection goes back
/// to its root.
pub(crate) fn current_placement(state: &AppState, tab_id: &str) -> Option<(String, Placement)> {
    let (collection_id, request_id) = state
        .tabs
        .tabs
        .iter()
        .find(|t| t.id == tab_id)?
        .saved_as
        .clone()?;
    if !state.collections.iter().any(|c| c.id == collection_id) {
        return None;
    }
    let existing = state
        .requests
        .get(&collection_id)
        .and_then(|reqs| reqs.iter().find(|r| r.id == request_id));
    let placement = match existing {
        Some(r)
            if r.group_id
                .as_ref()
                .is_some_and(|g| !state.groups.iter().any(|x| &x.id == g)) =>
        {
            return None;
        }
        Some(r) => Placement {
            collection_id,
            group_id: r.group_id.clone(),
            sort_order: r.sort_order,
        },
        None => Placement::last_in(state, collection_id, None),
    };
    Some((request_id, placement))
}

/// Writes tab `tab_id` as request `request_id` at `placement`, binds the
/// tab to it and reveals it in the tree.
pub(crate) fn save_request(
    state: &mut AppState,
    tab_id: &str,
    request_id: &str,
    placement: &Placement,
) -> Task<Message> {
    let Some(tab) = state.tabs.get_mut(tab_id) else {
        return Task::none();
    };
    let mut model = tab.to_request();
    model.id = request_id.to_owned().into();
    model.collection_id = placement.collection_id.clone().into();
    model.group_id = placement.group_id.clone().map(Into::into);
    model.sort_order = placement.sort_order;
    let req = SavedRequest::from(model);
    tab.saved_as = Some((placement.collection_id.clone(), request_id.to_owned()));
    // Saved once the write is queued; one that fails marks the tab unsaved
    // again (`AppMsg::RequestSaveFailed`).
    match &state.store {
        Some(store) if store.writable() => {
            tab.modified = false;
            state.status_message = Some("Saved!".to_owned());
            let (tab_id, request) = (tab_id.to_owned(), Box::new(req.clone()));
            store.write_with(
                move |store| store.apply(&[Change::PutRequest(request)]),
                move |error| Message::App(AppMsg::RequestSaveFailed { tab_id, error }),
            );
        }
        Some(_) => {
            state.status_message =
                Some("Couldn't save the request: this window is read-only".to_owned());
        }
        None => {
            state.status_message =
                Some("Couldn't save the request: the database isn't open".to_owned());
        }
    }
    let bucket = state
        .requests
        .entry(placement.collection_id.clone())
        .or_default();
    match bucket.iter_mut().find(|r| r.id == request_id) {
        Some(existing) => *existing = req,
        None => bucket.push(req),
    }
    reveal(state, placement);
    Task::none()
}

fn reveal(state: &mut AppState, placement: &Placement) {
    let Some(mut current) = placement.group_id.clone() else {
        state
            .sidebar
            .expanded
            .insert(placement.collection_id.clone());
        return;
    };
    loop {
        state.sidebar.expanded.insert(current.clone());
        let Some(g) = state.groups.iter().find(|g| g.id == current) else {
            break;
        };
        if g.parent_is_collection {
            state.sidebar.expanded.insert(g.parent_id.clone());
            break;
        }
        current = g.parent_id.clone();
    }
}

#[cfg(test)]
mod inheritance_tests {
    use crate::domain::collection::{Collection, SavedRequest};
    use crate::domain::group::Group;
    use crate::domain::model::{Auth, AuthKind, AuthSettings};
    use crate::domain::request::AuthType;
    use crate::state::tabs::RequestTabState;

    fn bearer(token: &str) -> AuthSettings {
        let mut auth = AuthSettings {
            active: AuthKind::Bearer,
            ..AuthSettings::default()
        };
        auth.bearer.token = token.into();
        auth
    }

    fn state_with_saved_request(
        auth_type: AuthType,
    ) -> (
        crate::app::AppState,
        crate::test_support::TempDir,
        RequestTabState,
    ) {
        let dir = crate::test_support::TempDir::new("inherit-send");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        let mut collection = Collection::new("API".into());
        collection.auth = bearer("collection");
        let folder = {
            let mut group = Group::new(collection.id.clone(), true, "Admin".into(), 0);
            group.auth = bearer("folder");
            group
        };
        let mut request = SavedRequest::new_in_group(
            collection.id.clone(),
            Some(folder.id.clone()),
            "r".into(),
            0,
        );
        request.auth_type = auth_type;
        state
            .requests
            .insert(collection.id.clone(), vec![request.clone()]);
        state.collections.push(collection);
        state.groups.push(folder);
        (state, dir, RequestTabState::from_saved(&request))
    }

    fn sent_auth(state: &crate::app::AppState, tab: &RequestTabState) -> Auth<String> {
        state
            .with_inherited_auth(tab, tab.to_request())
            .resolve(None)
            .auth
    }

    #[test]
    fn a_saved_request_that_inherits_sends_its_folders_auth() {
        let (state, _dir, tab) = state_with_saved_request(AuthType::Inherit);
        assert_eq!(
            sent_auth(&state, &tab),
            Auth::Bearer {
                token: "folder".into()
            }
        );
    }

    #[test]
    fn a_request_with_its_own_auth_ignores_the_parents() {
        let (state, _dir, tab) = state_with_saved_request(AuthType::None);
        assert_eq!(sent_auth(&state, &tab), Auth::None);
    }

    #[test]
    fn a_tab_that_was_never_saved_has_nothing_to_inherit() {
        let (state, _dir, _) = state_with_saved_request(AuthType::Inherit);
        let mut tab = RequestTabState::new();
        tab.auth_type = AuthType::Inherit;
        assert_eq!(sent_auth(&state, &tab), Auth::None);
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread::{self, JoinHandle};

    use super::*;
    use crate::domain::environment::AppEnvironment;
    use crate::domain::request::KeyValue;
    #[cfg(feature = "js-scripts")]
    use crate::domain::request::{BodyType, HttpMethod};
    #[cfg(feature = "js-scripts")]
    use crate::state::tabs::make_code_editor;
    use crate::test_support::{TempDir, complete};

    /// Serves one request with `200 ok`, yielding the raw request it got.
    /// Join it only once a response arrived, so it can't wait forever.
    fn serve_once() -> (String, JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(30)))
                .unwrap();
            let mut raw = Vec::new();
            let mut buf = [0; 4096];
            let complete = |raw: &[u8]| {
                let text = String::from_utf8_lossy(raw);
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    return false;
                };
                let length = head
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse().unwrap())
                    })
                    .unwrap_or(0);
                body.len() >= length
            };
            while !complete(&raw) {
                let n = stream.read(&mut buf).unwrap();
                assert!(n > 0, "the client closed before sending the whole request");
                raw.extend_from_slice(&buf[..n]);
            }
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .unwrap();
            String::from_utf8_lossy(&raw).into_owned()
        });
        (url, server)
    }

    #[test]
    fn a_request_s_own_timeout_is_used_instead_of_the_global_one() {
        let dir = TempDir::new("send-own-timeout");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state.default_timeout_ms = 60_000;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/slow", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            thread::sleep(Duration::from_secs(5));
            drop(stream);
        });
        let tab = state.tabs.active_tab_mut();
        tab.url = url;
        tab.timeout_text = "1000".into();

        let started = std::time::Instant::now();
        let task = send_request(&mut state);
        complete(&mut state, task);

        assert!(
            started.elapsed() < Duration::from_secs(4),
            "{:?}",
            started.elapsed()
        );
        let error = state
            .tabs
            .active_tab()
            .response
            .as_ref()
            .and_then(|r| r.error.clone());
        assert!(error.is_some(), "the request timed out");
        server.join().unwrap();
    }

    #[test]
    fn a_short_or_missing_own_timeout_falls_back_to_the_global_one() {
        let dir = TempDir::new("own-timeout-fallback");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state.default_timeout_ms = 45_000;
        assert_eq!(state.timeout_for(None), Duration::from_secs(45));
        assert_eq!(state.timeout_for(Some(500)), Duration::from_secs(45));
        assert_eq!(state.timeout_for(Some(2000)), Duration::from_secs(2));
    }

    #[test]
    fn names_nothing_defines_are_reported_after_the_send_and_a_script_can_define_them() {
        let dir = TempDir::new("send-unresolved");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state.environments = vec![AppEnvironment {
            id: "env".into(),
            name: "env".into(),
            variables: std::collections::HashMap::new(),
            is_active: true,
            ..Default::default()
        }];
        let (url, server) = serve_once();
        let tab = state.tabs.active_tab_mut();
        tab.url = format!("{url}?q={{{{query}}}}");
        tab.headers = vec![KeyValue {
            id: "h".into(),
            key: "X-Token".into(),
            value: "{{token}}".into(),
            enabled: true,
            description: String::new(),
        }];
        if cfg!(feature = "js-scripts") {
            tab.pre_request_editor = crate::state::tabs::make_code_editor(
                "pm.environment.set(\"token\", \"from-script\");",
                "js",
            );
        }

        let task = send_request(&mut state);
        complete(&mut state, task);
        server.join().unwrap();

        let expected: &[&str] = if cfg!(feature = "js-scripts") {
            &["query"]
        } else {
            &["query", "token"]
        };
        assert_eq!(state.tabs.active_tab().sent_unresolved, expected);
        std::hint::black_box(crate::ui::layout::view(&state));
        let _ = crate::app::update::update(
            &mut state,
            Message::Request(crate::message::RequestMsg::UnresolvedNoticeDismissed),
        );
        assert!(state.tabs.active_tab().sent_unresolved.is_empty());
    }

    #[test]
    #[cfg(feature = "js-scripts")]
    fn a_runaway_pre_request_script_does_not_hold_the_reducer() {
        let dir = TempDir::new("send-runaway-script");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        let tab = state.tabs.active_tab_mut();
        tab.url = "http://127.0.0.1:9/".to_owned();
        tab.pre_request_editor = make_code_editor("while (true) {}", "txt");

        let started = std::time::Instant::now();
        let task = send_request(&mut state);

        assert!(
            started.elapsed() < Duration::from_millis(500),
            "send_request ran the script itself"
        );
        assert!(state.tabs.active_tab().is_loading);
        complete(&mut state, task);
        let tab = state.tabs.active_tab();
        assert!(!tab.is_loading);
        assert!(
            tab.script_error
                .as_deref()
                .is_some_and(|e| e.starts_with("Pre-request script error")),
            "{:?}",
            tab.script_error
        );
    }

    #[test]
    #[cfg(feature = "js-scripts")]
    fn scripts_shape_the_request_that_is_sent_and_test_what_was_sent() {
        let dir = TempDir::new("send-with-scripts");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state.environments = vec![AppEnvironment {
            id: "env".into(),
            name: "env".into(),
            variables: [("token".to_owned(), "old".to_owned())].into(),
            is_active: true,
            ..Default::default()
        }];
        let (url, server) = serve_once();
        let tab = state.tabs.active_tab_mut();
        tab.url = url;
        tab.method = HttpMethod::Post;
        tab.body_type = BodyType::Text;
        tab.reset_body_editor("typed");
        tab.headers = vec![KeyValue {
            id: "h".into(),
            key: "X-Token".into(),
            value: "{{token}}".into(),
            enabled: true,
            description: String::new(),
        }];
        tab.pre_request_editor = make_code_editor(
            "pm.environment.set(\"token\", \"new\");\npm.request.body.raw = \"sent\";",
            "txt",
        );
        tab.test_editor = make_code_editor(
            "pm.test(\"saw the sent body\", () => pm.expect(pm.request.body.raw).to.equal(\"sent\"));",
            "txt",
        );

        let task = send_request(&mut state);
        complete(&mut state, task);

        let tab = state.tabs.active_tab();
        assert_eq!(tab.response.as_ref().and_then(|r| r.error.clone()), None);
        let wire = server.join().unwrap();
        assert!(
            wire.to_ascii_lowercase().contains("x-token: new"),
            "set_env then {{{{token}}}}: {wire}"
        );
        assert!(
            wire.ends_with("\r\n\r\nsent"),
            "set_body is what goes out: {wire}"
        );
        assert_eq!(tab.script_error, None);
        let results: Vec<_> = tab
            .test_results
            .iter()
            .map(|t| (t.name.as_str(), t.passed))
            .collect();
        assert_eq!(
            results,
            [("saw the sent body", true)],
            "body() in a test is the body sent"
        );
    }

    #[test]
    fn collection_variables_reach_the_wire_and_the_environment_wins_a_clash() {
        let dir = TempDir::new("send-with-collection-variables");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        let mut collection = crate::domain::collection::Collection::new("API".into());
        collection.variables = ["from_collection", "shared"]
            .map(|key| crate::domain::variable::Variable {
                id: key.into(),
                key: key.into(),
                value: format!("collection-{key}"),
                ..crate::domain::variable::Variable::new_empty()
            })
            .to_vec();
        let collection_id = collection.id.clone();
        state.collections.push(collection);
        state.environments = vec![AppEnvironment {
            id: "env".into(),
            name: "env".into(),
            variables: [("shared".to_owned(), "environment".to_owned())].into(),
            is_active: true,
            ..Default::default()
        }];
        let (url, server) = serve_once();
        let tab = state.tabs.active_tab_mut();
        tab.saved_as = Some((collection_id, "request".into()));
        tab.url = url;
        tab.headers = ["from_collection", "shared"]
            .map(|key| KeyValue {
                id: key.into(),
                key: format!("X-{key}"),
                value: format!("{{{{{key}}}}}"),
                enabled: true,
                description: String::new(),
            })
            .to_vec();

        let task = send_request(&mut state);
        complete(&mut state, task);

        let wire = server.join().unwrap().to_ascii_lowercase();
        assert!(
            wire.contains("x-from_collection: collection-from_collection"),
            "{wire}"
        );
        assert!(wire.contains("x-shared: environment"), "{wire}");
    }

    fn secret_env(allowed_hosts: &str) -> crate::domain::environment::AppEnvironment {
        crate::domain::environment::AppEnvironment {
            id: "prod".into(),
            name: "production".into(),
            variables: [("token".to_owned(), "s3cret-value".to_owned())].into(),
            secret: ["token".to_owned()].into(),
            is_active: true,
            allowed_hosts: allowed_hosts.into(),
            ..Default::default()
        }
    }

    pub(super) fn act(state: &mut crate::app::AppState, msg: crate::message::RequestMsg) {
        let task = crate::app::update::update(state, crate::message::Message::Request(msg));
        complete(state, task);
    }

    #[test]
    fn a_secret_in_the_query_waits_for_an_answer_and_is_asked_about_once() {
        use crate::message::RequestMsg;
        let dir = TempDir::new("leak-query");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state.environments = vec![secret_env("")];
        state.tabs.active_tab_mut().url = "http://127.0.0.1:1/x?key={{token}}".into();
        act(&mut state, RequestMsg::Send);
        let tab = state.tabs.active_tab();
        assert!(tab.response.is_none() && !tab.is_loading);
        assert_eq!(tab.leak_warning.len(), 1);
        std::hint::black_box(crate::ui::layout::view(&state));

        act(&mut state, RequestMsg::LeakDismissed);
        assert!(state.tabs.active_tab().leak_warning.is_empty());
        assert!(state.tabs.active_tab().response.is_none());

        act(&mut state, RequestMsg::Send);
        act(&mut state, RequestMsg::LeakAccepted);
        assert!(state.tabs.active_tab().response.is_some());

        state.tabs.active_tab_mut().response = None;
        act(&mut state, RequestMsg::Send);
        assert!(state.tabs.active_tab().response.is_some());
    }

    #[test]
    fn a_secret_goes_to_another_host_only_after_send_anyway() {
        use crate::message::RequestMsg;
        let dir = TempDir::new("leak-host");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state.environments = vec![secret_env("api.example.com")];
        let (url, server) = serve_once();
        let tab = state.tabs.active_tab_mut();
        tab.url = url;
        tab.headers = vec![crate::domain::request::KeyValue {
            key: "X-Token".into(),
            value: "{{token}}".into(),
            ..crate::domain::request::KeyValue::new_empty()
        }];
        act(&mut state, RequestMsg::Send);
        assert!(matches!(
            state.tabs.active_tab().leak_warning.as_slice(),
            [loom_core::leaks::Leak::OutsideAllowedHosts { .. }]
        ));
        act(&mut state, RequestMsg::LeakAccepted);
        assert!(server.join().unwrap().contains("s3cret-value"));

        state.environments[0].allowed_hosts = "127.0.0.1".into();
        let (url, server) = serve_once();
        let tab = state.tabs.active_tab_mut();
        tab.url = url;
        tab.accepted_leaks.clear();
        act(&mut state, RequestMsg::Send);
        assert!(server.join().unwrap().contains("s3cret-value"));
    }

    #[test]
    fn a_masked_history_entry_sends_with_the_saved_request_s_credentials() {
        use crate::message::{Message, RequestMsg, SettingsMsg, SidebarMsg};
        let dir = TempDir::new("history-mask");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        let collection = crate::domain::collection::Collection::new("Shop".into());
        let mut saved =
            crate::domain::collection::SavedRequest::new_in(collection.id.clone(), "Orders".into());
        let (url, server) = serve_once();
        saved.url = url;
        saved.headers = vec![crate::domain::request::KeyValue {
            key: "Authorization".into(),
            value: "Bearer s3cret-value".into(),
            ..crate::domain::request::KeyValue::new_empty()
        }];
        let source = saved.id.clone();
        state.collections = vec![collection.clone()];
        state
            .requests
            .insert(collection.id.clone(), vec![saved.clone()]);
        let mut tab = RequestTabState::from_saved(&saved);
        tab.saved_as = Some((collection.id, source.clone()));
        state.tabs.tabs.push(tab);
        state.tabs.active = state.tabs.tabs.len() - 1;
        act(&mut state, RequestMsg::Send);
        assert!(server.join().unwrap().contains("Bearer s3cret-value"));

        let id = state.history[0].id.clone();
        let stored = crate::services::storage::history_entry(&state.db(), &id)
            .unwrap()
            .unwrap();
        assert_eq!(stored.source.as_deref(), Some(source.as_str()));
        assert!(!serde_json::to_string(&stored).unwrap().contains("s3cret"));

        let task = crate::app::update::update(
            &mut state,
            Message::Sidebar(SidebarMsg::HistoryEntryOpened(id.clone())),
        );
        complete(&mut state, task);
        assert_eq!(state.status_message, None);
        let (url, server) = serve_once();
        state.tabs.active_tab_mut().url = url;
        act(&mut state, RequestMsg::Send);
        assert!(server.join().unwrap().contains("Bearer s3cret-value"));

        state.requests.clear();
        let task = crate::app::update::update(
            &mut state,
            Message::Sidebar(SidebarMsg::HistoryEntryOpened(id)),
        );
        complete(&mut state, task);
        assert_eq!(state.tabs.active_tab().headers[0].value, "");
        assert!(state.status_message.is_some());

        let _ = crate::app::update::update(
            &mut state,
            Message::Settings(SettingsMsg::HistoryMaskToggled),
        );
        assert!(crate::app::session::session_from_state(&state).history_keeps_secrets);

        let listed = state.history.len();
        let _ =
            crate::app::update::update(&mut state, Message::Settings(SettingsMsg::HistoryToggled));
        let (url, server) = serve_once();
        state.tabs.active_tab_mut().url = url;
        act(&mut state, RequestMsg::Send);
        server.join().unwrap();
        assert_eq!(state.history.len(), listed, "nothing is recorded");
        assert_eq!(
            crate::services::storage::history_summaries(&state.db(), 10)
                .unwrap()
                .len(),
            listed
        );
    }

    #[test]
    fn the_policy_of_the_computer_wins_over_every_setting() {
        use crate::message::{RequestMsg, SettingsMsg};
        use crate::ui::settings::Page;
        let dir = TempDir::new("policy");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        state.tls_options.accept_invalid_certs = true;
        state.policy = std::sync::Arc::new(loom_core::policy::Policy::parse(
            r#"{"require_encryption": true, "require_valid_certificates": true,
                "allow_scripts": false, "allow_capture": false, "allow_history": false,
                "allowed_hosts": ["127.0.0.1", "*.bank.test"]}"#,
        ));
        assert_eq!(state.policy.problem, None);

        let (url, server) = serve_once();
        state.tabs.active_tab_mut().url = url;
        act(&mut state, RequestMsg::Send);
        server.join().unwrap();
        assert!(state.history.is_empty(), "history is off");

        state.tabs.active_tab_mut().url = "http://localhost:9/".into();
        act(&mut state, RequestMsg::Send);
        let error = |state: &AppState| {
            let response = state.tabs.active_tab().response.clone();
            response.and_then(|r| r.error).unwrap_or_default()
        };
        assert!(
            error(&state).contains("does not allow localhost:9"),
            "{}",
            error(&state)
        );

        state.tabs.active_tab_mut().pre_request_editor =
            crate::state::tabs::make_code_editor("1;", "js");
        act(&mut state, RequestMsg::Send);
        let refused = state
            .tabs
            .active_tab()
            .script_error
            .clone()
            .unwrap_or_default();
        assert!(refused.contains("does not allow scripts"), "{refused}");

        let require = state.vault.require;
        for message in [
            Message::Settings(SettingsMsg::VaultRequireToggled),
            Message::Capture(crate::message::CaptureMsg::Started),
        ] {
            let _ = crate::app::update::update(&mut state, message);
        }
        assert_eq!(state.vault.require, require);
        assert!(state.capture.running.is_none());
        assert!(state.capture.problem.is_some());

        let mut window = crate::test_window::TestWindow::new();
        for (page, name) in [
            (Page::Security, "policy_security"),
            (Page::Network, "policy_network"),
        ] {
            state.settings_page = Some(page);
            window.save(&state, name);
        }
    }

    #[test]
    fn nothing_is_sent_or_saved_openly_under_a_policy_that_cant_be_read() {
        use crate::message::RequestMsg;
        let dir = TempDir::new("policy-broken");
        drop(crate::app::boot::load(dir.path().to_path_buf()));
        let mut state = crate::app::boot::load_with(
            dir.path().to_path_buf(),
            std::sync::Arc::new(loom_store::vault::MemoryKeyStore::unavailable("no keyring")),
            std::sync::Arc::new(loom_core::policy::Policy::parse("{")),
        );
        assert!(state.store.as_ref().is_some_and(|store| !store.writable()));
        let why = state.storage_error.clone().unwrap_or_default();
        assert!(
            why.contains("policy of this computer requires encryption"),
            "{why}"
        );

        assert_eq!(
            state.vault.warning, None,
            "nothing is saved, so nothing is unencrypted"
        );

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        state.tabs.active_tab_mut().url = format!("http://{}", listener.local_addr().unwrap());
        act(&mut state, RequestMsg::Send);
        let response = state.tabs.active_tab().response.clone().unwrap();
        let error = response.error.unwrap_or_default();
        assert!(error.contains("can't be read"), "{error}");
        assert!(listener.accept().is_err(), "a connection was opened");
        crate::test_window::TestWindow::new().save(&state, "policy_unreadable");
        state.settings_page = Some(crate::ui::settings::Page::Security);
        crate::test_window::TestWindow::new().save(&state, "policy_nothing_saved");
    }
}

#[cfg(test)]
mod login_tests {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    use super::*;

    #[tokio::test]
    async fn a_browser_answer_is_exchanged_for_tokens() {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let token_url = format!("http://{}/token", server.local_addr().unwrap());
        let endpoint = tokio::spawn(async move {
            let (mut stream, _) = server.accept().await.unwrap();
            let mut received = Vec::new();
            let mut chunk = [0; 1024];
            while !String::from_utf8_lossy(&received).contains("code_verifier=") {
                let read = stream.read(&mut chunk).await.unwrap();
                assert!(read > 0, "the request ended early");
                received.extend_from_slice(&chunk[..read]);
            }
            let body = r#"{"access_token":"at","refresh_token":"rt","expires_in":60}"#;
            let answer = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(answer.as_bytes()).await.unwrap();
            String::from_utf8_lossy(&received).into_owned()
        });

        let port = Callback::bind(0).await.unwrap().port();
        let oauth2 = OAuth2Auth {
            grant: OAuth2Grant::AuthorizationCode,
            auth_url: "http://127.0.0.1:1/authorize".into(),
            token_url,
            client_id: "app".into(),
            redirect_port: port.to_string(),
            ..OAuth2Auth::default()
        };
        let authorization = oauth2.authorization(None).unwrap();
        let back = format!(
            "{}?state={}&code=the-code",
            authorization.redirect_uri, authorization.state
        );
        let browser = tokio::spawn(async move {
            let client = reqwest::Client::builder().no_proxy().build().unwrap();
            for _ in 0..100 {
                if client.get(&back).send().await.is_ok() {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        });
        let runner = Runner::new(
            ReqwestTransport::new(reqwest::Client::builder().no_proxy().build().unwrap()),
            send_options(std::time::Duration::from_secs(10), None),
        );

        let tokens = log_in(
            &runner,
            authorization,
            &oauth2,
            None,
            CancellationToken::new(),
        )
        .await
        .unwrap();

        browser.await.unwrap();
        assert_eq!(tokens.access_token, "at");
        assert_eq!(tokens.refresh_token.as_deref(), Some("rt"));
        assert!(
            endpoint
                .await
                .unwrap()
                .contains("grant_type=authorization_code&code=the-code")
        );
    }
}
