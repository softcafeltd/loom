//! OpenAPI in and out: security schemes, references, and the round trip.

use loom_core::domain::collection::{Collection, SavedRequest};
use loom_core::domain::group::{ImportedCollection, ImportedGroup};
use loom_core::domain::model::{AuthKind, AuthSettings};
use loom_core::domain::oauth2::OAuth2Grant;
use loom_core::domain::request::{ApiKeyLocation, AuthType, BodyType, HttpMethod, KeyValue};
use loom_core::domain::variable::{Variable, VariableKind};
use loom_formats::import::swagger::{self, OpenApiFile, Syntax};
use loom_formats::import::{ImportOutcome, import_collection};
use serde_json::{Value, json};

fn row(key: &str, value: &str, enabled: bool) -> KeyValue {
    KeyValue {
        key: key.to_owned(),
        value: value.to_owned(),
        enabled,
        ..KeyValue::new_empty()
    }
}

fn request(name: &str, method: &str, url: &str) -> SavedRequest {
    let mut request = SavedRequest::new_in("c".to_owned(), name.to_owned());
    request.method = method.parse().unwrap();
    request.url = url.into();
    request.auth_type = AuthType::Inherit;
    request
}

fn find<'a>(outcome: &'a ImportOutcome, name: &str) -> &'a SavedRequest {
    let requests = outcome.collections[0].requests.iter();
    let mut found = requests.filter(|r| r.name == name);
    found.next().unwrap_or_else(|| panic!("no request {name}"))
}

const SECURED: &str = "
openapi: 3.0.2
info: {title: Bank, version: '1'}
servers: [{url: 'https://{region}.bank.test/v1', variables: {region: {default: eu}}}]
security: [{Bearer: []}]
components:
  securitySchemes:
    Bearer: {type: http, scheme: bearer}
    Basic: {type: http, scheme: Basic}
    Key Header: {type: apiKey, name: x-api-key, in: header}
    AppId: {type: apiKey, name: app, in: query}
    Session: {type: apiKey, name: sid, in: cookie}
    Machine:
      type: oauth2
      flows: {clientCredentials: {tokenUrl: 'https://bank.test/token', scopes: {read: r, write: w}}}
    Browser:
      type: oauth2
      flows: {authorizationCode: {authorizationUrl: 'https://bank.test/a', tokenUrl: 'https://bank.test/t', scopes: {}}}
    Certificate: {type: mutualTLS}
paths:
  /shared: {get: {summary: shared}}
  /open: {get: {summary: open, security: []}}
  /optional: {get: {summary: optional, security: [{Basic: []}, {}]}}
  /basic: {get: {summary: basic, security: [{Certificate: []}, {Basic: []}]}}
  /keys: {get: {summary: keys, security: [{Key Header: [], AppId: []}]}}
  /cookie: {get: {summary: cookie, security: [{Session: []}]}}
  /machine: {get: {summary: machine, security: [{Machine: [read, write]}]}}
  /browser: {get: {summary: browser, security: [{Browser: []}]}}
  /certificate: {get: {summary: certificate, security: [{Certificate: []}]}}
";

#[test]
fn security_schemes_become_auth_that_reads_collection_variables() {
    let bank = import_collection(SECURED).unwrap();
    let collection = &bank.collections[0].collection;
    assert_eq!(collection.auth.active, AuthKind::Bearer);
    assert_eq!(collection.auth.bearer.token, "{{Bearer_token}}");

    let shared = find(&bank, "shared");
    assert_eq!(shared.url, "https://{{region}}.bank.test/v1/shared");
    assert_eq!(shared.auth_type, AuthType::Inherit);
    for open in ["open", "optional", "certificate"] {
        assert_eq!(find(&bank, open).auth_type, AuthType::None, "{open}");
    }
    let basic = find(&bank, "basic");
    assert_eq!(basic.auth_type, AuthType::Basic);
    assert_eq!(basic.basic_user, "{{Basic_username}}");
    assert_eq!(basic.basic_pass, "{{Basic_password}}");
    let keys = find(&bank, "keys");
    let in_auth = (keys.api_key_name.as_str(), keys.api_key_value.as_str());
    let beside = keys.headers.iter().chain(&keys.params);
    let mut sent: Vec<_> = beside.map(|r| (r.key.as_str(), r.value.as_str())).collect();
    sent.push(in_auth);
    sent.sort_unstable();
    assert_eq!(
        sent,
        [
            ("app", "{{AppId_key}}"),
            ("x-api-key", "{{Key_Header_key}}")
        ]
    );
    assert_eq!(find(&bank, "cookie").cookie_string, "sid={{Session_key}}");
    let machine = &find(&bank, "machine").oauth2;
    assert_eq!(machine.grant, OAuth2Grant::ClientCredentials);
    assert_eq!(machine.token_url, "https://bank.test/token");
    assert_eq!(machine.scope, "read write");
    assert_eq!(machine.client_secret, "{{Machine_client_secret}}");
    let browser = find(&bank, "browser");
    assert_eq!(browser.auth_type, AuthType::OAuth2);
    assert_eq!(browser.oauth2.access_token, "{{Browser_access_token}}");

    let variable = |key: &str| collection.variables.iter().find(|v| v.key == key).unwrap();
    assert_eq!(variable("region").value, "eu");
    assert_eq!(variable("Basic_password").kind, VariableKind::Secret);
    assert_eq!(variable("Basic_username").kind, VariableKind::Default);
    assert!(
        bank.warnings
            .iter()
            .any(|w| w.contains("Certificate") && w.contains("GET /certificate"))
    );
    assert!(bank.warnings.iter().any(|w| w.starts_with("To sign in")));
}

#[test]
fn swagger_2_security_definitions_are_read_too() {
    let outcome = import_collection(
        r#"{"swagger": "2.0", "info": {"title": "T"}, "host": "x.io",
        "securityDefinitions": {
            "b": {"type": "basic"},
            "o": {"type": "oauth2", "flow": "application", "tokenUrl": "https://x.io/t"}},
        "security": [{"b": []}],
        "paths": {"/a": {"get": {"summary": "a", "security": [{"o": ["s"]}]}}}}"#,
    )
    .unwrap();
    let auth = &outcome.collections[0].collection.auth;
    assert_eq!(auth.active, AuthKind::Basic);
    assert_eq!(find(&outcome, "a").oauth2.token_url, "https://x.io/t");
}

#[test]
fn references_and_shared_parameters_reach_every_operation() {
    let outcome = import_collection(
        "
openapi: 3.0.0
info: {title: Shop}
paths:
  /orders/{id}/files/{name}.pdf:
    parameters:
      - {$ref: '#/components/parameters/Id'}
      - {name: name, in: path, required: true, schema: {type: string, default: bill}}
      - {name: page, in: query, required: true, example: 1}
    post:
      summary: order
      parameters: [{name: page, in: query, example: 2}, {name: lang, in: cookie, example: en}]
      requestBody: {$ref: '#/components/requestBodies/Order'}
components:
  parameters:
    Id: {name: id, in: path, required: true, example: 7}
  requestBodies:
    Order: {content: {application/json: {schema: {$ref: '#/components/schemas/Order'}}}}
  schemas:
    Order:
      type: object
      properties:
        state: {type: string, enum: [open, paid]}
        parent: {$ref: '#/components/schemas/Order'}
        lines: {type: array, items: {allOf: [{$ref: '#/components/schemas/Line'}, {type: object, properties: {n: {type: integer}}}]}}
    Line: {type: object, properties: {sku: {type: string, example: A1}}}
",
    )
    .unwrap();
    let order = find(&outcome, "order");
    assert_eq!(order.url, "/orders/:id/files/{{name}}.pdf");
    let rows = |rows: &[KeyValue]| -> Vec<(String, String, bool)> {
        let row = |r: &KeyValue| (r.key.clone(), r.value.clone(), r.enabled);
        rows.iter().map(row).collect()
    };
    let given = |key: &str, value: &str, on| (key.to_owned(), value.to_owned(), on);
    assert_eq!(rows(&order.path_variables), [given("id", "7", true)]);
    assert_eq!(rows(&order.params), [given("page", "2", false)]);
    assert_eq!(rows(&order.cookies), [given("lang", "en", false)]);
    assert_eq!(outcome.collections[0].collection.variables[0].value, "bill");
    let body: Value = serde_json::from_str(&order.body).unwrap();
    assert_eq!(body["state"], "open");
    assert_eq!(body["lines"], json!([{ "sku": "A1", "n": 0 }]));
    assert_eq!(body["parent"]["state"], "open");
}

fn shop() -> ImportedCollection {
    let mut collection = Collection::new("Shop".to_owned());
    collection.id = "c".into();
    collection.auth.active = AuthKind::Bearer;
    collection.auth.bearer.token = "live-token-1".into();
    collection.variables = vec![Variable {
        key: "base".to_owned(),
        value: "https://shop.test/v1".to_owned(),
        ..Variable::new_empty()
    }];

    let mut list = request("List orders", "GET", "{{base}}/orders?page=1&q=a%20b");
    list.params = vec![row("page", "1", true), row("size", "007", false)];
    list.headers = vec![
        row("X-Tenant", "{{tenant}}", true),
        row("X-Api-Key", "live-key-2", true),
    ];
    let mut read = request("Read order", "GET", "{{base}}/orders/:id/lines-{{line}}");
    read.path_variables = vec![row("id", "42", true)];
    read.auth_type = AuthType::None;
    let mut create = request("Create order", "POST", "{{base}}/orders");
    create.body_type = BodyType::Json;
    create.body = "{\n  \"id\": 1,\n  \"tags\": [\n    \"new\"\n  ]\n}".into();
    create.auth_type = AuthType::Basic;
    create.basic_user = "ann".into();
    create.basic_pass = "live-pass-3".into();
    let mut twice = request("Create again", "POST", "{{base}}/orders");
    twice.pre_request_script = "1".into();
    let mut login = request("Log in", "POST", "https://me:live-pass-4@login.test/token");
    login.body_type = BodyType::Text;
    login.body = "hello".into();
    login.auth_type = AuthType::OAuth2;
    login.oauth2.grant = OAuth2Grant::ClientCredentials;
    login.oauth2.token_url = "https://login.test/oauth".into();
    login.oauth2.client_secret = "live-secret-5".into();
    login.oauth2.scope = "read write".into();

    let mut key = AuthSettings {
        active: AuthKind::ApiKey,
        ..AuthSettings::default()
    };
    key.api_key.name = "k".into();
    key.api_key.value = "live-key-6".into();
    key.api_key.location = ApiKeyLocation::Query;
    let mut inside = request("Report", "GET", "{{base}}/admin/report");
    inside.group_id = Some("g".to_owned());
    inside.test_script = "pm.test('x', () => {})".into();
    ImportedCollection {
        collection,
        requests: vec![list, read, create, twice, login],
        groups: vec![ImportedGroup {
            id: "g".to_owned(),
            parent_id: "c".to_owned(),
            parent_is_collection: true,
            name: "Admin".to_owned(),
            sort_order: 0,
            auth: key,
            requests: vec![inside],
            groups: Vec::new(),
        }],
        flows: Vec::new(),
    }
}

fn sorted(rows: &[KeyValue]) -> Vec<(String, String, bool)> {
    let row = |r: &KeyValue| (r.key.clone(), r.value.clone(), r.enabled);
    let mut rows: Vec<_> = rows.iter().map(row).collect();
    rows.sort();
    rows
}

#[test]
fn an_export_imports_back_with_the_same_requests() {
    let shop = shop();
    for syntax in [Syntax::Json, Syntax::Yaml] {
        let OpenApiFile { text, lost } = swagger::export(&shop, syntax).unwrap();
        assert!(!text.contains("live-"), "{text}");
        let back = import_collection(&text).unwrap();
        let collection = &back.collections[0].collection;
        assert_eq!(collection.name, "Shop");
        assert_eq!(collection.auth.active, AuthKind::Bearer);
        assert_eq!(collection.variables[0].key, "base");
        assert_eq!(collection.variables[0].value, "https://shop.test/v1");
        assert_eq!(back.collections[0].requests.len(), 5);

        let list = find(&back, "List orders");
        assert_eq!(
            (&list.method, list.url.as_str()),
            (&HttpMethod::Get, "{{base}}/orders")
        );
        assert_eq!(
            sorted(&list.params),
            [
                ("page".to_owned(), "1".to_owned(), true),
                ("q".to_owned(), "a b".to_owned(), true),
                ("size".to_owned(), "007".to_owned(), false),
            ]
        );
        assert_eq!(
            sorted(&list.headers),
            [
                ("X-Api-Key".to_owned(), String::new(), true),
                ("X-Tenant".to_owned(), "{{tenant}}".to_owned(), true),
            ]
        );
        assert_eq!(list.auth_type, AuthType::Inherit);
        let read = find(&back, "Read order");
        assert_eq!(read.url, "{{base}}/orders/:id/lines-{{line}}");
        assert_eq!(read.path_variables[0].value, "42");
        assert_eq!(read.auth_type, AuthType::None);
        let create = find(&back, "Create order");
        assert_eq!(create.method, HttpMethod::Post);
        assert_eq!(create.body, shop.requests[2].body);
        assert_eq!(create.auth_type, AuthType::Basic);
        let login = find(&back, "Log in");
        assert_eq!(login.url, "https://login.test/token");
        assert_eq!(
            (login.body.as_str(), &login.body_type),
            ("hello", &BodyType::Text)
        );
        assert_eq!(login.auth_type, AuthType::OAuth2);
        assert_eq!(login.oauth2.scope, "read write");
        assert_eq!(login.oauth2.token_url, "https://login.test/oauth");
        let report = find(&back, "Report");
        assert_eq!(report.auth_type, AuthType::ApiKey);
        assert_eq!(report.api_key_location, ApiKeyLocation::Query);
        assert_eq!(report.api_key_name, "k");
        assert_eq!(
            lost,
            [
                "\"Create again\": left out, having the method and path of another request",
                "\"Report\": scripts have no place in OpenAPI",
            ]
        );
    }
}
