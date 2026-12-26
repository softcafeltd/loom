use crate::app::update::runner::data::data_file;
use crate::app::update::runner::report::render_report;
use crate::domain::collection::SavedRequest;
use crate::message::ReportFormat;
use crate::state::runner::MAX_DATA_ROWS;
use crate::state::sidebar::AuthTarget;
use loom_core::batch::BaselineMode;
use loom_core::domain::collection::Collection;
use loom_core::domain::group::Group;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::domain::request::KeyValue;
use crate::message::RunnerMsg;
use crate::test_support::{TempDir, complete};

/// Answers one request per status, in order, returning their heads.
fn serve(statuses: &'static [u16]) -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        statuses
            .iter()
            .map(|status| {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(10)))
                    .unwrap();
                let mut raw = Vec::new();
                let mut buf = [0; 4096];
                while !raw.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = stream.read(&mut buf).unwrap();
                    assert!(n > 0);
                    raw.extend_from_slice(&buf[..n]);
                }
                let reply = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"
                );
                stream.write_all(reply.as_bytes()).unwrap();
                String::from_utf8_lossy(&raw).to_ascii_lowercase()
            })
            .collect()
    });
    (base, handle)
}

fn request(collection: &Collection, name: &str, path: &str, order: i64) -> SavedRequest {
    let mut request = SavedRequest::new_in(collection.id.clone(), name.into());
    request.url = format!("{{{{base}}}}{path}");
    request.sort_order = order;
    request
}

fn state_with(
    base: &str,
    requests: Vec<SavedRequest>,
    collection: Collection,
) -> (AppState, TempDir) {
    let dir = TempDir::new("runner");
    let mut state = crate::app::scratch_state(dir.path().to_path_buf());
    state.environments = vec![AppEnvironment {
        id: "env".into(),
        name: "Local".into(),
        variables: [("base".to_owned(), base.to_owned())].into(),
        is_active: true,
        ..Default::default()
    }];
    state.requests.insert(collection.id.clone(), requests);
    state.write(vec![Change::PutCollection(collection.clone())]);
    state.collections.push(collection);
    (state, dir)
}

fn send(state: &mut AppState, msg: RunnerMsg) {
    let task = crate::app::update::update(state, Message::Runner(msg));
    complete(state, task);
}

fn statuses(state: &AppState) -> Vec<Option<u16>> {
    let runner = state.runner.as_ref().unwrap();
    runner
        .items
        .iter()
        .map(|i| i.result.as_ref().map(|r| r.outcome.status))
        .collect()
}

#[test]
fn a_collection_runs_in_order_and_what_its_scripts_set_carries_over_and_is_kept() {
    let (base, server) = serve(&[200, 200]);
    let collection = Collection::new("Shop".into());
    let mut first = request(&collection, "First", "/one", 0);
    let mut second = request(&collection, "Second", "/two", 1);
    if cfg!(feature = "js-scripts") {
        first.test_script = "pm.environment.set(\"seen\", \"yes\");".into();
    }
    second.headers = vec![KeyValue {
        key: "X-Seen".into(),
        value: "{{seen}}".into(),
        ..KeyValue::new_empty()
    }];
    let id = collection.id.clone();
    let (mut state, _dir) = state_with(&base, vec![first, second], collection);

    send(&mut state, RunnerMsg::Opened(AuthTarget::Collection(id)));
    assert!(state.modal_open());
    std::hint::black_box(crate::ui::layout::view(&state));
    send(&mut state, RunnerMsg::Started);

    let heads = server.join().unwrap();
    assert!(heads[0].starts_with("get /one"), "{}", heads[0]);
    assert!(heads[1].starts_with("get /two"), "{}", heads[1]);
    assert_eq!(statuses(&state), [Some(200), Some(200)]);
    let runner = state.runner.as_ref().unwrap();
    assert_eq!(runner.phase, RunPhase::Finished);
    assert_eq!(runner.selected, Some(0));
    std::hint::black_box(crate::ui::layout::view(&state));
    if cfg!(feature = "js-scripts") {
        assert!(heads[1].contains("x-seen: yes"), "{}", heads[1]);
        assert_eq!(
            state.environments[0].variables["seen"], "yes",
            "kept after the run"
        );
    } else {
        let second = &state.runner.as_ref().unwrap().items[1];
        assert_eq!(second.result.as_ref().unwrap().outcome.unresolved, ["seen"]);
    }
}

#[test]
fn a_recorded_baseline_is_compared_on_the_next_run_and_can_be_accepted() {
    let (base, server) = serve(&[200, 201, 201]);
    let collection = Collection::new("Shop".into());
    let id = collection.id.clone();
    let (mut state, _dir) = state_with(
        &base,
        vec![request(&collection, "One", "/one", 0)],
        collection,
    );
    send(&mut state, RunnerMsg::Opened(AuthTarget::Collection(id)));

    send(&mut state, RunnerMsg::BaselineChosen(BaselineMode::Record));
    send(&mut state, RunnerMsg::Started);
    assert_eq!(state.baselines.len(), 1);
    let recorded = state.baselines.values().next().unwrap();
    assert_eq!(
        (recorded.env_id.as_str(), recorded.snapshot.status),
        ("env", 200)
    );

    send(&mut state, RunnerMsg::BaselineChosen(BaselineMode::Check));
    send(&mut state, RunnerMsg::Started);
    let item = &state.runner.as_ref().unwrap().items[0];
    let result = item.result.as_ref().unwrap();
    assert!(!result.outcome.passed);
    assert_eq!(
        result.outcome.tests[0].name,
        "baseline: status 200 became 201"
    );
    assert!(
        !result
            .baseline
            .as_ref()
            .unwrap()
            .result
            .as_ref()
            .unwrap()
            .is_match()
    );
    std::hint::black_box(crate::ui::layout::view(&state));

    send(&mut state, RunnerMsg::BaselineAccepted(0));
    let item = &state.runner.as_ref().unwrap().items[0];
    assert!(item.result.as_ref().unwrap().outcome.passed);
    assert_eq!(
        state.baselines.values().next().unwrap().snapshot.status,
        201
    );

    send(&mut state, RunnerMsg::Started);
    let item = &state.runner.as_ref().unwrap().items[0];
    assert!(item.result.as_ref().unwrap().outcome.passed);
    server.join().unwrap();
}

#[test]
fn a_finished_run_renders_as_junit_html_and_json() {
    let (base, server) = serve(&[200, 500]);
    let collection = Collection::new("Shop".into());
    let id = collection.id.clone();
    let requests = vec![
        request(&collection, "Fine", "/ok", 0),
        request(&collection, "Broken", "/fail", 1),
    ];
    let (mut state, _dir) = state_with(&base, requests, collection);
    send(&mut state, RunnerMsg::Opened(AuthTarget::Collection(id)));
    send(&mut state, RunnerMsg::Started);
    server.join().unwrap();

    let junit = render_report(&state, ReportFormat::Junit).unwrap();
    assert!(
        junit.contains("<testsuite name=\"Shop\" tests=\"2\" failures=\"1\" errors=\"0\""),
        "{junit}"
    );
    let html = render_report(&state, ReportFormat::Html).unwrap();
    assert!(html.contains("2 requests, 1 failed") && html.contains("Broken"));
    let har = render_report(&state, ReportFormat::Har).unwrap();
    assert!(har.contains("\"entries\""), "{har}");
    let json = render_report(&state, ReportFormat::Json).unwrap();
    assert!(json.contains("\"failed\": 1"));
    std::hint::black_box(crate::ui::layout::view(&state));
}

#[test]
fn ignore_rules_typed_in_the_runner_are_saved_on_the_collection() {
    let collection = Collection::new("Shop".into());
    let id = collection.id.clone();
    let (mut state, _dir) = state_with(
        "http://127.0.0.1:1",
        vec![request(&collection, "One", "/one", 0)],
        collection,
    );
    send(&mut state, RunnerMsg::Opened(AuthTarget::Collection(id)));

    send(
        &mut state,
        RunnerMsg::IgnorePathsChanged("$.id, $.at,".into()),
    );
    send(
        &mut state,
        RunnerMsg::IgnoreHeadersChanged("x-trace".into()),
    );
    send(&mut state, RunnerMsg::CompareHeadersToggled);

    let rules = &state.collections[0].baseline_rules;
    assert_eq!(rules.ignore_paths, ["$.id", "$.at"]);
    assert_eq!(rules.ignore_headers, ["x-trace"]);
    assert!(rules.compare_headers);
    assert_eq!(
        state.runner.as_ref().unwrap().ignore_paths_text,
        "$.id, $.at,"
    );
}

#[test]
fn stop_at_first_failure_sends_nothing_after_it_and_failed_ones_run_again() {
    let (base, server) = serve(&[500]);
    let collection = Collection::new("Shop".into());
    let id = collection.id.clone();
    let requests = vec![
        request(&collection, "Broken", "/fail", 0),
        request(&collection, "Next", "/next", 1),
    ];
    let (mut state, _dir) = state_with(&base, requests, collection);
    send(&mut state, RunnerMsg::Opened(AuthTarget::Collection(id)));
    send(&mut state, RunnerMsg::StopOnFailureToggled);
    send(&mut state, RunnerMsg::Started);
    server.join().unwrap();
    assert_eq!(statuses(&state), [Some(500), None]);
    assert_eq!(state.runner.as_ref().unwrap().counts(), (1, 1));

    let (base, server) = serve(&[200]);
    state.environments[0].variables.insert("base".into(), base);
    send(&mut state, RunnerMsg::FailedRerun);
    server.join().unwrap();
    assert_eq!(
        statuses(&state),
        [Some(200), None],
        "only the failed request ran again"
    );
}

fn saved_runs(state: &AppState, collection_id: &str) -> Vec<loom_core::past_run::RunHeader> {
    loom_store::list_runs(&state.db(), collection_id).unwrap()
}

#[test]
fn a_finished_run_is_kept_and_listed_in_the_runner() {
    let (base, server) = serve(&[200, 500]);
    let collection = Collection::new("Shop".into());
    let id = collection.id.clone();
    let requests = vec![
        request(&collection, "Fine", "/ok", 0),
        request(&collection, "Broken", "/fail", 1),
    ];
    let (mut state, _dir) = state_with(&base, requests, collection);
    send(
        &mut state,
        RunnerMsg::Opened(AuthTarget::Collection(id.clone())),
    );
    assert!(state.runner.as_ref().unwrap().past_runs.is_empty());

    send(&mut state, RunnerMsg::Started);
    server.join().unwrap();

    let kept = saved_runs(&state, &id);
    assert_eq!(kept.len(), 1);
    assert_eq!((kept[0].summary.total, kept[0].summary.failed), (2, 1));
    assert_eq!(kept[0].env_id, "env");
    assert_eq!(state.runner.as_ref().unwrap().past_runs, kept);
    std::hint::black_box(crate::ui::layout::view(&state));
}

#[test]
fn a_request_that_retries_passes_on_a_later_attempt_and_the_row_says_how_many() {
    let (base, server) = serve(&[503, 503, 200]);
    let collection = Collection::new("Shop".into());
    let id = collection.id.clone();
    let mut flaky = request(&collection, "Flaky", "/flaky", 0);
    flaky.retry = Some(loom_core::retry::Retry {
        count: 3,
        delay_ms: 0,
        backoff: loom_core::retry::Backoff::Fixed,
        on: loom_core::retry::RetryOn::default(),
    });
    let (mut state, _dir) = state_with(&base, vec![flaky], collection);
    send(
        &mut state,
        RunnerMsg::Opened(AuthTarget::Collection(id.clone())),
    );

    send(&mut state, RunnerMsg::Started);

    assert_eq!(server.join().unwrap().len(), 3);
    let item = &state.runner.as_ref().unwrap().items[0];
    assert_eq!(item.attempts_allowed, 4);
    let outcome = &item.result.as_ref().unwrap().outcome;
    assert!(outcome.passed);
    assert_eq!((outcome.status, outcome.attempts), (200, 3));
    let stored = loom_store::get_run(&state.db(), &saved_runs(&state, &id)[0].id)
        .unwrap()
        .unwrap();
    assert_eq!(stored.items[0].outcome.attempts, 3);
    std::hint::black_box(crate::ui::layout::view(&state));
}

#[test]
fn a_protected_environment_blocks_a_run_until_it_is_acknowledged() {
    let (base, server) = serve(&[200]);
    let collection = Collection::new("Shop".into());
    let id = collection.id.clone();
    let one = request(&collection, "One", "/one", 0);
    let (mut state, _dir) = state_with(&base, vec![one], collection);
    state.environments[0].protected = true;
    send(&mut state, RunnerMsg::Opened(AuthTarget::Collection(id)));

    for blocked in [RunnerMsg::Started, RunnerMsg::FailedRerun] {
        state.status_message = None;
        send(&mut state, blocked);
        assert_eq!(statuses(&state), [None]);
        assert!(state.status_message.is_some());
    }
    std::hint::black_box(crate::ui::layout::view(&state));

    send(&mut state, RunnerMsg::ProtectionAcknowledged);
    send(&mut state, RunnerMsg::EnvironmentChosen("env".into()));
    send(&mut state, RunnerMsg::Started);
    assert_eq!(
        statuses(&state),
        [None],
        "choosing an environment asks again"
    );

    send(&mut state, RunnerMsg::ProtectionAcknowledged);
    send(&mut state, RunnerMsg::Started);
    assert_eq!(server.join().unwrap().len(), 1);
    assert_eq!(statuses(&state), [Some(200)]);
}

#[test]
fn a_saved_run_opens_and_runs_only_its_failures_again_with_its_environment_and_data_row() {
    let (base, server) = serve(&[200, 500]);
    let collection = Collection::new("Shop".into());
    let id = collection.id.clone();
    let mut one = request(&collection, "One", "/one", 0);
    one.headers = vec![KeyValue {
        key: "X-User".into(),
        value: "{{user}}".into(),
        ..KeyValue::new_empty()
    }];
    let (mut state, _dir) = state_with(&base, vec![one], collection);
    state.environments.push(AppEnvironment {
        id: "other".into(),
        name: "Other".into(),
        ..Default::default()
    });
    send(
        &mut state,
        RunnerMsg::Opened(AuthTarget::Collection(id.clone())),
    );
    send(
        &mut state,
        RunnerMsg::DataLoaded(Ok(data_file(
            "users.csv",
            "user
ann
bob
",
        )
        .unwrap())),
    );
    send(&mut state, RunnerMsg::Started);
    server.join().unwrap();
    assert_eq!(statuses(&state), [Some(200), Some(500)]);

    send(&mut state, RunnerMsg::Closed);
    send(&mut state, RunnerMsg::Opened(AuthTarget::Collection(id)));
    send(&mut state, RunnerMsg::EnvironmentChosen("other".into()));
    let run_id = state.runner.as_ref().unwrap().past_runs[0].id.clone();
    send(&mut state, RunnerMsg::PastRunOpened(run_id));

    let runner = state.runner.as_ref().unwrap();
    assert_eq!(runner.phase, RunPhase::Finished);
    assert_eq!(runner.options.env_id.as_deref(), Some("env"));
    assert_eq!(
        runner.options.data.as_ref().map(|d| d.name.as_str()),
        Some("users.csv")
    );
    assert_eq!(statuses(&state), [Some(200), Some(500)]);
    assert_eq!(
        runner.items.iter().map(|i| i.iteration).collect::<Vec<_>>(),
        [Some(0), Some(1)]
    );
    std::hint::black_box(crate::ui::layout::view(&state));

    let (again, server) = serve(&[200]);
    state.environments[0].variables.insert("base".into(), again);
    send(&mut state, RunnerMsg::FailedRerun);
    let heads = server.join().unwrap();

    assert_eq!(heads.len(), 1);
    assert!(heads[0].contains("x-user: bob"), "{}", heads[0]);
    assert_eq!(
        statuses(&state),
        [Some(200), Some(200)],
        "the passed row keeps its old result"
    );
}

#[test]
fn opening_a_run_that_is_gone_says_so() {
    let collection = Collection::new("Shop".into());
    let id = collection.id.clone();
    let (mut state, _dir) = state_with(
        "http://127.0.0.1:9",
        vec![request(&collection, "One", "/1", 0)],
        collection,
    );
    send(&mut state, RunnerMsg::Opened(AuthTarget::Collection(id)));

    send(&mut state, RunnerMsg::PastRunOpened("missing".into()));

    assert_eq!(
        state.status_message.as_deref(),
        Some("That run is no longer saved")
    );
}

#[test]
fn a_folder_runs_only_its_requests_and_the_filter_narrows_them() {
    let collection = Collection::new("Shop".into());
    let folder = Group::new(collection.id.clone(), true, "Admin".into(), 0);
    let mut inside = request(&collection, "List users", "/users", 0);
    inside.group_id = Some(folder.id.clone());
    let mut also_inside = request(&collection, "Delete user", "/users/1", 1);
    also_inside.group_id = Some(folder.id.clone());
    let outside = request(&collection, "Health", "/health", 0);
    let (mut state, _dir) = state_with(
        "http://127.0.0.1:9",
        vec![outside, inside, also_inside],
        collection,
    );
    state.groups.push(folder.clone());

    send(&mut state, RunnerMsg::Opened(AuthTarget::Group(folder.id)));
    let runner = state.runner.as_ref().unwrap();
    let names: Vec<&str> = runner.items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["List users", "Delete user"]);
    assert!(runner.title.ends_with("/ Admin"));

    send(&mut state, RunnerMsg::FilterChanged("DELETE".into()));
    assert_eq!(state.runner.as_ref().unwrap().shown(), [1]);
}

#[test]
fn results_of_a_replaced_run_are_dropped_and_stopping_and_closing_cancel() {
    let collection = Collection::new("Shop".into());
    let id = collection.id.clone();
    let (mut state, _dir) = state_with(
        "http://127.0.0.1:9",
        vec![request(&collection, "One", "/1", 0)],
        collection,
    );
    send(&mut state, RunnerMsg::Opened(AuthTarget::Collection(id)));
    let token = CancellationToken::new();
    {
        let runner = state.runner.as_mut().unwrap();
        runner.generation = 2;
        runner.phase = RunPhase::Running;
        runner.cancel = Some(token.clone());
    }
    let run = loom_core::run::Run {
        request: SavedRequest::new_in(String::new(), "One".into()).into(),
        pre_request: loom_core::script::ScriptsOutcome::default(),
        response: None,
        tests: loom_core::script::ScriptsOutcome::default(),
        refreshed: None,
    };
    let stale = RunResult {
        outcome: loom_core::batch::Outcome::new("One", String::new(), &run),
        body: String::new(),
        body_cut: false,
        logs: Vec::new(),
        baseline: None,
    };
    send(
        &mut state,
        RunnerMsg::StepDone {
            generation: 1,
            index: 0,
            result: Box::new(stale),
        },
    );
    assert_eq!(statuses(&state), [None]);

    send(&mut state, RunnerMsg::Stopped);
    assert!(token.is_cancelled());
    assert_eq!(state.runner.as_ref().unwrap().phase, RunPhase::Stopped);
    send(&mut state, RunnerMsg::Closed);
    assert!(state.runner.is_none());
    assert!(!state.modal_open());
}

#[test]
fn a_data_file_lists_each_request_per_row_and_sends_each_row_s_values() {
    let (base, server) = serve(&[200, 200]);
    let collection = Collection::new("Shop".into());
    let id = collection.id.clone();
    let mut one = request(&collection, "One", "/one", 0);
    one.headers = vec![KeyValue {
        key: "X-User".into(),
        value: "{{user}}".into(),
        ..KeyValue::new_empty()
    }];
    let (mut state, _dir) = state_with(&base, vec![one], collection);
    send(&mut state, RunnerMsg::Opened(AuthTarget::Collection(id)));

    let data = data_file(
        "users.csv",
        "user
ann
bob
",
    )
    .unwrap();
    send(&mut state, RunnerMsg::DataLoaded(Ok(data)));
    let runner = state.runner.as_ref().unwrap();
    assert_eq!(
        runner.items.iter().map(|i| i.iteration).collect::<Vec<_>>(),
        [Some(0), Some(1)]
    );
    std::hint::black_box(crate::ui::layout::view(&state));

    send(&mut state, RunnerMsg::Started);
    let heads = server.join().unwrap();
    assert!(heads[0].contains("x-user: ann"), "{}", heads[0]);
    assert!(heads[1].contains("x-user: bob"), "{}", heads[1]);
    let runner = state.runner.as_ref().unwrap();
    let passes: Vec<_> = runner
        .items
        .iter()
        .map(|i| i.result.as_ref().unwrap().outcome.iteration)
        .collect();
    assert_eq!(passes, [Some(1), Some(2)]);
    assert!(
        !state.environments[0].variables.contains_key("user"),
        "data never leaks into the environment"
    );
    std::hint::black_box(crate::ui::layout::view(&state));

    send(&mut state, RunnerMsg::DataCleared);
    let runner = state.runner.as_ref().unwrap();
    assert_eq!(runner.items.len(), 1);
    assert_eq!(runner.items[0].iteration, None);
}

#[test]
fn a_bad_or_huge_data_file_is_refused_with_a_reason() {
    assert!(
        data_file(
            "a.csv",
            "a,b
1,2,3
"
        )
        .unwrap_err()
        .contains("row 1")
    );
    assert!(data_file("a.json", "{}").unwrap_err().contains("array"));
    let mut text = String::from(
        "a
",
    );
    text.push_str(
        &"1
"
        .repeat(MAX_DATA_ROWS + 1),
    );
    assert!(
        data_file("big.csv", &text)
            .unwrap_err()
            .contains("loom-cli")
    );
    let collection = Collection::new("Shop".into());
    let id = collection.id.clone();
    let (mut state, _dir) = state_with(
        "http://127.0.0.1:9",
        vec![request(&collection, "One", "/1", 0)],
        collection,
    );
    send(&mut state, RunnerMsg::Opened(AuthTarget::Collection(id)));
    send(&mut state, RunnerMsg::DataLoaded(Err("boom".into())));
    assert_eq!(state.status_message.as_deref(), Some("boom"));
    assert!(state.runner.as_ref().unwrap().options.data.is_none());
}
