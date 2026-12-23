use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

use iced_code_editor::Message as EditorMessage;
use loom_core::leaks::Leak;

use crate::app::AppState;
use crate::domain::environment::AppEnvironment;
use crate::domain::request::{BodyType, KeyValue};
use crate::message::{AppMsg, GraphqlMsg, Message, ProtectionMsg, RequestMsg};
use crate::state::graphql::SchemaStatus;
use crate::state::tabs::RequestTabState;
use crate::test_support::{TempDir, complete};

const SHOP: &str = r#"{"data":{"__schema":{
  "queryType":{"name":"Query"},"mutationType":null,"subscriptionType":null,"directives":[],
  "types":[
    {"kind":"OBJECT","name":"Query","fields":[
      {"name":"yarn","args":[{"name":"id","type":{"kind":"NON_NULL","ofType":{"kind":"SCALAR","name":"ID"}}}],
       "type":{"kind":"OBJECT","name":"Yarn"}},
      {"name":"version","args":[],"type":{"kind":"SCALAR","name":"String"}}]},
    {"kind":"OBJECT","name":"Yarn","fields":[
      {"name":"id","args":[],"type":{"kind":"SCALAR","name":"ID"}},
      {"name":"name","args":[],"type":{"kind":"SCALAR","name":"String"}}]},
    {"kind":"SCALAR","name":"ID"},{"kind":"SCALAR","name":"String"}]}}}"#;

type Answer = (&'static str, &'static str);

/// Gives each request the next status and body, passing on what it got.
fn serve(answers: Vec<Answer>) -> (String, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/graphql", listener.local_addr().unwrap());
    let (sent, requests) = channel();
    thread::spawn(move || {
        for (status, body) in answers {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(30)))
                .unwrap();
            let mut raw = Vec::new();
            let mut chunk = [0; 4096];
            while !is_whole(&raw) {
                let read = stream.read(&mut chunk).unwrap();
                assert!(read > 0, "the client closed too early");
                raw.extend_from_slice(&chunk[..read]);
            }
            let _ = sent.send(String::from_utf8_lossy(&raw).into_owned());
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).unwrap();
        }
    });
    (url, requests)
}

fn is_whole(raw: &[u8]) -> bool {
    let text = String::from_utf8_lossy(raw).to_ascii_lowercase();
    let Some((head, body)) = text.split_once("\r\n\r\n") else {
        return false;
    };
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"))
        .map_or(0, |length| length.trim().parse().unwrap());
    body.len() >= length
}

fn act(state: &mut AppState, message: Message) {
    let task = crate::app::update::update(state, message);
    complete(state, task);
}

fn graphql(state: &mut AppState, msg: GraphqlMsg) {
    act(state, Message::Graphql(msg));
}

fn write_query(state: &mut AppState, query: &str) {
    for msg in [
        EditorMessage::SelectAll,
        EditorMessage::Delete,
        EditorMessage::Paste(query.to_owned()),
    ] {
        act(state, Message::Request(RequestMsg::BodyEdited(msg)));
    }
}

/// Types without the keyboard focus, which the tests of other editors share.
fn type_text(state: &mut AppState, text: &str) {
    for typed in text.chars() {
        let pasted = EditorMessage::Paste(typed.to_string());
        act(state, Message::Request(RequestMsg::BodyEdited(pasted)));
        let tab = state.tabs.active_tab_mut();
        super::follow_typing(tab, &EditorMessage::CharacterInput(typed), true);
    }
}

fn go_to(state: &mut AppState, line: usize, column: usize) {
    let msg = EditorMessage::GotoPosition(line, column);
    act(state, Message::Request(RequestMsg::BodyEdited(msg)));
}

fn at_endpoint(dir: &TempDir, url: &str) -> AppState {
    let mut state = crate::app::boot::load(dir.path().to_path_buf());
    let tab = state.tabs.active_tab_mut();
    tab.body_type = BodyType::GraphQL;
    act(
        &mut state,
        Message::Request(RequestMsg::UrlChanged(url.to_owned())),
    );
    state
}

fn with_schema(dir: &TempDir) -> AppState {
    let (url, _requests) = serve(vec![("200 OK", SHOP)]);
    let mut state = at_endpoint(dir, &url);
    graphql(&mut state, GraphqlMsg::FetchPressed);
    assert!(tab(&state).graphql.schema().is_some());
    state
}

fn tab(state: &AppState) -> &RequestTabState {
    state.tabs.active_tab()
}

fn failure(state: &AppState) -> &str {
    match &tab(state).graphql.status {
        SchemaStatus::Failed(problem) => problem,
        other => panic!("{other:?}"),
    }
}

fn suggested(state: &AppState) -> Vec<&str> {
    let suggestions = tab(state).graphql.suggestions.iter();
    suggestions
        .flat_map(|suggestions| &suggestions.list.items)
        .map(|item| item.label.as_str())
        .collect()
}

#[test]
fn a_fetch_sends_the_request_s_headers_and_leaves_its_response_alone() {
    let dir = TempDir::new("graphql-fetch");
    let (url, requests) = serve(vec![("200 OK", SHOP)]);
    let mut state = at_endpoint(&dir, &url);
    state.tabs.active_tab_mut().headers = vec![KeyValue {
        key: "X-Shop".into(),
        value: "yarn".into(),
        ..KeyValue::new_empty()
    }];
    write_query(&mut state, "{ version }");
    graphql(&mut state, GraphqlMsg::FetchPressed);

    let sent = requests.try_recv().unwrap();
    assert!(sent.starts_with("POST /graphql "), "{sent}");
    assert!(sent.to_ascii_lowercase().contains("x-shop: yarn"), "{sent}");
    assert!(sent.contains("__schema"), "{sent}");
    let tab = tab(&state);
    assert_eq!(tab.graphql.status, SchemaStatus::Idle);
    assert!(tab.graphql.schema().unwrap().get("Yarn").is_some());
    assert!(tab.response.is_none() && !tab.is_loading);
    assert_eq!(tab.body_editor.content(), "{ version }");
}

#[test]
fn a_fetched_schema_is_there_after_a_restart_and_only_for_its_endpoint() {
    let dir = TempDir::new("graphql-restore");
    let state = with_schema(&dir);
    let url = tab(&state).url.clone();
    drop(state);

    let mut state = at_endpoint(&dir, &url);
    assert!(tab(&state).graphql.schema().is_some());
    let other = format!("{url}/v2");
    act(&mut state, Message::Request(RequestMsg::UrlChanged(other)));
    assert!(tab(&state).graphql.schema().is_none());
    let with_query = format!("{url}?trace=1");
    act(
        &mut state,
        Message::Request(RequestMsg::UrlChanged(with_query)),
    );
    assert!(tab(&state).graphql.schema().is_some());
}

#[test]
fn a_failed_fetch_says_why_and_keeps_the_schema_there_was() {
    let refusals = [
        ("404 Not Found", "nothing here", "404"),
        (
            "400 Bad Request",
            r#"{"errors":[{"message":"Introspection is off"}]}"#,
            "Introspection is off",
        ),
        ("200 OK", "<html></html>", ""),
    ];
    let mut answers = vec![("200 OK", SHOP)];
    answers.extend(refusals.map(|(status, body, _)| (status, body)));
    let (url, _requests) = serve(answers);
    let dir = TempDir::new("graphql-failed");
    let mut state = at_endpoint(&dir, &url);
    graphql(&mut state, GraphqlMsg::FetchPressed);
    for (_, _, reason) in refusals {
        graphql(&mut state, GraphqlMsg::FetchPressed);
        let problem = failure(&state);
        assert!(!problem.is_empty() && problem.contains(reason), "{problem}");
        assert!(tab(&state).graphql.schema().is_some());
        std::hint::black_box(crate::ui::layout::view(&state));
    }
}

#[test]
fn a_secret_on_its_way_out_waits_for_an_answer() {
    let dir = TempDir::new("graphql-leak");
    let (url, requests) = serve(vec![("200 OK", SHOP)]);
    let mut state = at_endpoint(&dir, &format!("{url}?key={{{{token}}}}"));
    state.environments = vec![AppEnvironment {
        id: "shop".into(),
        name: "Shop".into(),
        variables: [("token".to_owned(), "s3cret-value".to_owned())].into(),
        secret: ["token".to_owned()].into(),
        is_active: true,
        ..Default::default()
    }];
    graphql(&mut state, GraphqlMsg::FetchPressed);
    assert!(matches!(
        &tab(&state).graphql.status,
        SchemaStatus::HeldBack(leaks) if matches!(leaks.as_slice(), [Leak::InQuery { .. }])
    ));
    assert!(requests.try_recv().is_err());
    std::hint::black_box(crate::ui::layout::view(&state));

    graphql(&mut state, GraphqlMsg::LeaksAccepted);
    assert!(requests.try_recv().unwrap().contains("s3cret-value"));
    let panel = &tab(&state).graphql;
    assert!(panel.schema().is_some());
    assert!(!panel.key.as_ref().unwrap().endpoint.contains("token"));
}

#[test]
fn a_protected_environment_is_asked_about_first() {
    let dir = TempDir::new("graphql-protected");
    let (url, requests) = serve(vec![("200 OK", SHOP)]);
    let mut state = at_endpoint(&dir, &url);
    state.environments = vec![AppEnvironment {
        id: "production".into(),
        name: "Production".into(),
        protected: true,
        is_active: true,
        ..Default::default()
    }];
    graphql(&mut state, GraphqlMsg::FetchPressed);
    assert!(state.protection.pending.is_some());
    assert!(requests.try_recv().is_err());
    std::hint::black_box(crate::ui::layout::view(&state));

    act(&mut state, Message::Protection(ProtectionMsg::Confirmed));
    assert!(requests.try_recv().unwrap().contains("__schema"));
    assert!(tab(&state).graphql.schema().is_some());
    assert!(tab(&state).response.is_none());
}

#[test]
fn typing_offers_fields_and_choosing_one_puts_it_in() {
    let dir = TempDir::new("graphql-complete");
    let mut state = with_schema(&dir);
    write_query(&mut state, "{ yarn(id: 1) {  } }");
    go_to(&mut state, 0, 16);
    type_text(&mut state, "na");
    assert_eq!(suggested(&state), ["name", "__typename"]);
    std::hint::black_box(crate::ui::layout::view(&state));
    graphql(&mut state, GraphqlMsg::SuggestionChosen(None));
    let query = tab(&state).body_editor.content();
    assert_eq!(query, "{ yarn(id: 1) { name } }");
    assert!(suggested(&state).is_empty());
    assert!(tab(&state).graphql.problems.is_empty());

    act(
        &mut state,
        Message::Request(RequestMsg::BodyEdited(EditorMessage::Undo)),
    );
    let query = tab(&state).body_editor.content();
    assert_eq!(query, "{ yarn(id: 1) { na } }", "one step back");

    graphql(&mut state, GraphqlMsg::SuggestionsAsked);
    assert_eq!(suggested(&state), ["name", "__typename"]);
    graphql(&mut state, GraphqlMsg::SuggestionsDismissed);
    assert!(suggested(&state).is_empty());
}

#[test]
fn a_wrong_field_is_marked_until_it_is_corrected() {
    let dir = TempDir::new("graphql-problems");
    let mut state = with_schema(&dir);
    write_query(&mut state, "{\n  colour\n}");
    let marks = tab(&state).body_editor.marks();
    assert_eq!(marks.len(), 1);
    assert_eq!(
        (marks[0].line, marks[0].start_col, marks[0].end_col),
        (1, 2, 8)
    );
    std::hint::black_box(crate::ui::layout::view(&state));
    graphql(&mut state, GraphqlMsg::ProblemPressed(0));
    assert_eq!(tab(&state).body_editor.cursor_position(), (1, 2));

    write_query(&mut state, "{ version }");
    assert!(tab(&state).graphql.problems.is_empty());
    assert!(tab(&state).body_editor.marks().is_empty());

    write_query(&mut state, "{ colour }");
    state.tabs.active_tab_mut().body_type = BodyType::Json;
    act(&mut state, Message::App(AppMsg::Noop));
    assert!(tab(&state).body_editor.marks().is_empty());
}

#[test]
fn the_explorer_finds_opens_and_inserts() {
    let dir = TempDir::new("graphql-explorer");
    let mut state = with_schema(&dir);
    graphql(&mut state, GraphqlMsg::ExplorerToggled);
    std::hint::black_box(crate::ui::layout::view(&state));
    graphql(&mut state, GraphqlMsg::SearchChanged("yarn".into()));
    assert_eq!(tab(&state).graphql.search.found.len(), 2);
    std::hint::black_box(crate::ui::layout::view(&state));
    graphql(&mut state, GraphqlMsg::SearchChanged(String::new()));
    graphql(&mut state, GraphqlMsg::TypeOpened("Yarn".into()));
    assert_eq!(tab(&state).graphql.trail, ["Yarn"]);
    std::hint::black_box(crate::ui::layout::view(&state));

    write_query(&mut state, "");
    let insert = |owner: &str, name: &str| GraphqlMsg::FieldInserted {
        owner: owner.to_owned(),
        name: name.to_owned(),
    };
    graphql(&mut state, insert("Yarn", "name"));
    assert_eq!(tab(&state).body_editor.content(), "");
    assert!(state.status_message.is_some());

    graphql(&mut state, insert("Query", "yarn"));
    let query = tab(&state).body_editor.content();
    assert!(query.contains("yarn(id: $id)"), "{query}");
    assert!(tab(&state).graphql.problems.is_empty());
    let variables = tab(&state).graphql_variables_editor.content();
    assert!(variables.contains("\"id\""), "{variables}");

    write_query(&mut state, "{\n  version\n}");
    go_to(&mut state, 1, 9);
    graphql(&mut state, insert("Query", "yarn"));
    let query = tab(&state).body_editor.content();
    assert!(query.starts_with("{\n  version\n  yarn(id: "), "{query}");
}
