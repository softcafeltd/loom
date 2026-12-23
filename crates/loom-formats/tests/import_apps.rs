//! Exports of Insomnia and Bruno, from those projects' own test data.

use std::path::{Path, PathBuf};

use loom_core::checks::{Op, Subject, VariableScope};
use loom_core::domain::collection::SavedRequest;
use loom_core::domain::environment::AppEnvironment;
use loom_core::domain::group::{ImportedCollection, ImportedGroup};
use loom_core::domain::protocol::Protocol;
use loom_core::domain::request::{AuthType, BodyType, FormFieldType, HttpMethod, KeyValue};
use loom_formats::import::{ImportOutcome, bruno, bruno_folder, import_collection};

fn path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn imported(name: &str) -> ImportOutcome {
    import_collection(&std::fs::read_to_string(path(name)).unwrap()).unwrap()
}

fn request<'a>(collection: &'a ImportedCollection, name: &str) -> &'a SavedRequest {
    collection
        .all_requests()
        .into_iter()
        .find(|request| request.name == name)
        .unwrap_or_else(|| panic!("no request {name}"))
}

fn environment<'a>(outcome: &'a ImportOutcome, name: &str) -> &'a AppEnvironment {
    let found = outcome.environments.iter().find(|e| e.name == name);
    found.unwrap_or_else(|| panic!("no environment {name}"))
}

fn names(requests: &[SavedRequest]) -> Vec<&str> {
    requests.iter().map(|r| r.name.as_str()).collect()
}

fn folder_names(groups: &[ImportedGroup]) -> Vec<&str> {
    groups.iter().map(|g| g.name.as_str()).collect()
}

fn on(rows: &[KeyValue]) -> Vec<(&str, &str)> {
    let enabled = rows.iter().filter(|row| row.enabled);
    enabled
        .map(|row| (row.key.as_str(), row.value.as_str()))
        .collect()
}

#[test]
fn an_insomnia_4_export_keeps_its_tree_order_bodies_and_environments() {
    let outcome = imported("insomnia/v4-petstore.json");
    let [petstore] = outcome.collections.as_slice() else {
        panic!("one collection");
    };
    assert_eq!(petstore.collection.name, "Swagger Petstore 1.0.0");
    assert_eq!(folder_names(&petstore.groups), ["Example Folder"]);
    assert_eq!(names(&petstore.groups[0].requests), ["Example 2"]);
    assert_eq!(
        names(&petstore.requests),
        [
            "Example 1",
            "Add a new pet to the store",
            "Update an existing pet",
            "Returns pet inventories by status",
            "Place an order for a pet",
            "Find purchase order by ID",
        ]
    );
    let add = request(petstore, "Add a new pet to the store");
    assert_eq!(add.method, HttpMethod::Post);
    assert_eq!(add.url, "{{base_url}}/pet");
    assert_eq!(add.body_type, BodyType::Json);
    assert!(add.body.contains("\"doggie\""));
    assert_eq!(add.auth_type, AuthType::Inherit);
    let inventory = request(petstore, "Returns pet inventories by status");
    assert_eq!(on(&inventory.headers), [("api_key", "{{apiKey}}")]);

    let base = &petstore.collection.variables[0];
    assert_eq!(
        (base.key.as_str(), base.value.as_str()),
        ("base_url", "{{scheme}}://{{host}}{{base_path}}")
    );
    let env = environment(&outcome, "OpenAPI env");
    assert_eq!(env.variables["base_url"], "http://petstore.swagger.io/v2");
    assert_eq!(env.variables["apiKey"], "apiKey");
    assert!(outcome.warnings.is_empty(), "{:?}", outcome.warnings);
}

#[test]
fn an_insomnia_5_export_keeps_folders_scripts_protocols_and_sub_environments() {
    let outcome = imported("insomnia/v5-simple.yaml");
    let [simple] = outcome.collections.as_slice() else {
        panic!("one collection");
    };
    assert_eq!(folder_names(&simple.groups), ["test folder"]);
    let inside = &simple.groups[0].requests[0];
    assert_eq!(inside.url, "insomnia.rest");
    assert_eq!(
        inside.pre_request_script,
        "console.log('executing pre-request script');"
    );
    let graphql = request(simple, "example graphql");
    assert_eq!(graphql.body_type, BodyType::GraphQL);
    assert_eq!(graphql.body, "query {\n\thello,\n\tbearer\n}");
    assert_eq!(
        request(simple, "example websocket").protocol,
        Protocol::WebSocket
    );
    let form = simple.requests.iter().find(|r| r.name == "New Request");
    let form = form.unwrap();
    assert_eq!(form.body_type, BodyType::Multipart);
    assert_eq!(form.form_data_fields[0].key, "test");
    assert_eq!(
        on(&form.headers),
        [("User-Agent", "insomnia/11.1.0-beta.1")]
    );
    assert_eq!(form.params.len(), 1);

    let variables = on_variables(simple);
    assert_eq!(variables, [("foo", "bar"), ("current-env", "base")]);
    for name in ["production", "staging"] {
        assert_eq!(environment(&outcome, name).variables["current-env"], name);
    }
    assert_eq!(
        outcome.warnings,
        ["\"example grpc\": gRPC requests can't be imported"]
    );
}

fn on_variables(collection: &ImportedCollection) -> Vec<(&str, &str)> {
    let variables = collection.collection.variables.iter();
    variables
        .map(|v| (v.key.as_str(), v.value.as_str()))
        .collect()
}

#[test]
fn insomnia_auth_tags_and_folder_headers_reach_the_requests() {
    let outcome = import_collection(
        r#"
type: collection.insomnia.rest/5.0
name: Shop
collection:
  - name: Orders
    meta: {id: fld_1}
    headers:
      - {name: X-Tenant, value: "{{ _.tenant }}"}
      - {name: Accept, value: text/plain}
    environment: {tenant: b}
    authentication: {type: bearer, token: "{{ _.token }}"}
    children:
      - name: List
        meta: {id: req_1}
        url: "{{ _.base }}/orders/:id"
        method: PURGE
        pathParameters: [{name: id, value: "7"}]
        parameters: [{name: page, value: "2", disabled: true}]
        headers: [{name: accept, value: application/json}]
        settings: {followRedirects: "off"}
        body: {mimeType: application/octet-stream, fileName: /tmp/a.bin}
  - name: Token
    meta: {id: req_2}
    url: https://api.example/{% uuid 'v4' %}/{% response 'body', 'req_1' %}
    method: POST
    authentication: {type: apikey, key: k, value: v, addTo: queryParams}
"#,
    )
    .unwrap();
    let shop = &outcome.collections[0];
    let list = request(shop, "List");
    assert_eq!(shop.groups[0].auth.bearer.token, "{{token}}");
    assert_eq!(list.auth_type, AuthType::Inherit);
    assert_eq!(
        on(&list.headers),
        [("accept", "application/json"), ("X-Tenant", "{{tenant}}")]
    );
    assert_eq!(on(&list.path_variables), [("id", "7")]);
    assert_eq!((list.params.len(), on(&list.params).len()), (1, 0));
    assert_eq!(list.follow_redirects, Some(false));
    assert_eq!(list.binary_file.file_name.as_deref(), Some("a.bin"));
    let token = request(shop, "Token");
    assert_eq!(
        token.url,
        "https://api.example/{{$guid}}/{% response 'body', 'req_1' %}"
    );
    assert_eq!(token.auth_type, AuthType::ApiKey);
    assert_eq!(
        outcome.warnings,
        [
            "\"Orders\": variables of a folder can't be imported",
            "\"List\": Loom can't send PURGE, so it is GET now",
            "\"List\": sends a file, so pick it again before sending",
            "\"Token\": an Insomnia template tag or filter that Loom can't work out",
        ]
    );
}

#[test]
fn insomnia_files_without_requests_say_so() {
    let refused = |text: &str| import_collection(text).unwrap_err();
    assert_eq!(
        refused("type: environment.insomnia.rest/5.0\nname: E\n"),
        "This looks like a Insomnia export, but \"environment.insomnia.rest/5.0\" isn't a collection of requests"
    );
    assert!(
        refused(r#"{"_type":"export","__export_format":3,"resources":[]}"#)
            .contains("export format 3")
    );
}

#[test]
fn a_bruno_export_keeps_its_tree_auth_checks_and_environments() {
    let outcome = imported("bruno/export-testbench.json");
    let testbench = &outcome.collections[0];
    assert_eq!(testbench.collection.name, "bruno-testbench");
    assert_eq!(
        testbench.collection.auth.bearer.token,
        "{{bearer_auth_token}}"
    );
    assert_eq!(folder_names(&testbench.groups), ["auth", "graphql"]);
    let basic = request(testbench, "Basic Auth 200");
    assert_eq!(basic.auth_type, AuthType::Basic);
    assert_eq!(basic.basic_pass, "{{basic_auth_password}}");
    assert_eq!(basic.checks.rules[0].subject, Subject::Status);
    assert_eq!(
        basic.checks.rules[1].subject,
        Subject::Json("$.message".to_owned())
    );
    assert_eq!(on(&basic.headers)[0], ("check", "again"));
    assert_eq!(
        request(testbench, "inherit Bearer Auth 200").auth_type,
        AuthType::Inherit
    );
    let spacex = request(testbench, "spacex");
    assert_eq!(spacex.body_type, BodyType::GraphQL);
    assert!(spacex.body.contains("company"));
    assert!(outcome.environments.len() >= 2);
    assert_eq!(
        outcome.environments[0].variables["host"],
        "http://localhost:8080"
    );
}

#[test]
fn a_bruno_folder_keeps_its_tree_auth_checks_and_environments() {
    let root = path("bruno/folder");
    assert_eq!(bruno_folder(&root), Some(root.as_path()));
    assert_eq!(bruno_folder(&root.join("bruno.json")), Some(root.as_path()));
    assert_eq!(bruno_folder(&path("insomnia")), None);
    let outcome = bruno::import_folder(&root).unwrap();
    let testbench = &outcome.collections[0];
    assert_eq!(testbench.collection.name, "bruno-testbench");
    assert_eq!(
        testbench.collection.auth.bearer.token,
        "{{bearer_auth_token}}"
    );
    assert_eq!(
        folder_names(&testbench.groups),
        ["auth", "graphql", "multipart"]
    );
    let auth = &testbench.groups[0];
    assert_eq!(
        folder_names(&auth.groups),
        ["bearer", "digest", "inherit auth"]
    );
    let variables = on_variables(testbench);
    assert!(variables.contains(&("coll_num", "100")), "{variables:?}");
    assert!(variables.contains(&("coll_obj", "{\"scope\":\"collection\"}")));

    let ping = request(testbench, "ping");
    assert_eq!(
        on(&ping.headers),
        [
            ("check", "again"),
            ("token", "{{collection_pre_var_token}}"),
            ("collection-header", "collection-header-value"),
        ]
    );
    let digest = request(testbench, "Digest Auth 200");
    assert_eq!(digest.auth_type, AuthType::Digest);

    let local = environment(&outcome, "Local");
    assert_eq!(local.variables["host"], "http://localhost:8080");
    assert!(local.secret.contains("github_client_secret"));
    assert_eq!(local.variables["github_client_secret"], "");
}

#[test]
fn every_block_of_a_bru_file_is_read() {
    let outcome = bruno::import_folder(&path("bruno/folder")).unwrap();
    let sms = request(&outcome.collections[0], "Send Bulk SMS");
    assert_eq!(sms.url, "https://api.textlocal.in/send/:id");
    assert_eq!(on(&sms.path_variables), [("id", "123")]);
    assert_eq!(
        on(&sms.params)[..4],
        [
            ("apiKey", "secret"),
            ("numbers", "998877665"),
            ("key with spaces", "is allowed"),
            ("colon:parameter", "is allowed"),
        ]
    );
    assert_eq!(
        sms.params.iter().filter(|p| !p.enabled).count(),
        2,
        "~ switches a row off"
    );
    assert_eq!(sms.bearer_token, "123");
    assert_eq!(sms.body, "{\n  \"hello\": \"world\"\n}");
    let rules: Vec<_> = sms.checks.rules.iter().map(|r| (r.op, r.enabled)).collect();
    assert_eq!(rules, [(Op::Equals, true), (Op::Equals, false)]);
    let first = &sms.checks.extractors[0];
    assert_eq!(first.from, Subject::Json("$.token".to_owned()));
    assert_eq!(
        (first.scope, first.name.as_str()),
        (VariableScope::Collection, "token")
    );
    let mixed = outcome.collections[0].groups[2].requests[0].clone();
    assert_eq!(mixed.body_type, BodyType::Multipart);
    let files = mixed.form_data_fields.iter();
    assert!(
        files
            .clone()
            .any(|f| f.field_type == FormFieldType::File && f.file_name.is_some())
    );
    let unread = outcome.warnings.iter().find(|w| w.contains("left out"));
    assert_eq!(unread, None);
}

#[test]
fn a_broken_bru_file_is_named_and_the_rest_still_imports() {
    let dir = std::env::temp_dir().join(format!("loom-bruno-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(dir.join("node_modules")).unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    write("bruno.json", r#"{"name": "Shop"}"#);
    write("good.bru", "get {\n  url: https://x.io\n}\n");
    write("bad.bru", "get {\n  url: https://x.io\n");
    write("node_modules/other.bru", "get {\n}\n");
    let outcome = bruno::import_folder(&dir);
    std::fs::remove_dir_all(&dir).unwrap();
    let outcome = outcome.unwrap();
    assert_eq!(names(&outcome.collections[0].requests), ["good"]);
    assert_eq!(
        outcome.warnings,
        ["\"bad.bru\": left out, because the block \"get\" on line 1 has no closing \"}\""]
    );
}
