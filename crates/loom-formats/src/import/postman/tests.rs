use crate::import::ExportOptions;
use crate::import::ImportOutcome;
use crate::import::postman::body::raw_body_type;
use crate::import::postman::reader::{convert, import};
use crate::import::postman::writer::export;
use loom_core::domain::collection::SavedRequest;
use loom_core::domain::group::ImportedCollection;
use loom_core::domain::group::ImportedGroup;
use loom_core::domain::group::{Group, inherited_auth};
use loom_core::domain::model::AuthKind;
use loom_core::domain::model::AuthSettings as RequestAuth;
use loom_core::domain::oauth2::OAuth2Grant;
use loom_core::domain::request::ApiKeyLocation;
use loom_core::domain::request::AuthType;
use loom_core::domain::request::BodyType;
use loom_core::domain::request::FormFieldType;
use loom_core::domain::request::HttpMethod;
use loom_core::domain::request::KeyValue;
use loom_core::domain::request::reconcile_url_params;
use loom_core::domain::variable::VariableKind;
use loom_testkit::{blank_request, form_fields, request_variants, sample_collection};
use serde_json::Value;
use serde_json::json;

/// Round trips compare every field, credentials included.
const WITH_SECRETS: ExportOptions = ExportOptions {
    include_secrets: true,
};

fn fixture(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn import_one(text: &str) -> ImportedCollection {
    let mut collections = import(text).expect("imports").collections;
    assert_eq!(collections.len(), 1);
    collections.remove(0)
}

fn storefront() -> ImportedCollection {
    import_one(&fixture("postman-v2.1-storefront.json"))
}

fn group<'a>(groups: &'a [ImportedGroup], name: &str) -> &'a ImportedGroup {
    groups
        .iter()
        .find(|g| g.name == name)
        .unwrap_or_else(|| panic!("no folder {name}"))
}

fn request<'a>(ic: &'a ImportedCollection, name: &str) -> &'a SavedRequest {
    ic.all_requests()
        .into_iter()
        .find(|r| r.name == name)
        .unwrap_or_else(|| panic!("no request {name}"))
}

fn names(requests: &[SavedRequest]) -> Vec<(&str, i64)> {
    requests
        .iter()
        .map(|r| (r.name.as_str(), r.sort_order))
        .collect()
}

fn kvs(rows: &[KeyValue]) -> Vec<(&str, &str, bool)> {
    rows.iter()
        .map(|r| (r.key.as_str(), r.value.as_str(), r.enabled))
        .collect()
}

/// The URL and params a tab shows once it opens `r`. The import moves a
/// query into the params table, so this is how two requests compare.
fn as_opened(r: &SavedRequest) -> (String, Vec<(String, String, bool)>) {
    let (url, params) = reconcile_url_params(&r.url, &r.params);
    let params = params
        .into_iter()
        .map(|p| (p.key, p.value, p.enabled))
        .collect();
    (url, params)
}

fn form_rows(r: &SavedRequest) -> Vec<(String, String, FormFieldType, bool)> {
    r.form_data_fields
        .iter()
        .map(|f| {
            (
                f.key.clone(),
                f.value.clone(),
                f.field_type.clone(),
                f.enabled,
            )
        })
        .collect()
}

/// A collection holding only `req`.
fn collection_of(req: SavedRequest) -> ImportedCollection {
    ImportedCollection {
        collection: sample_collection().collection,
        requests: vec![req],
        groups: Vec::new(),
        flows: Vec::new(),
    }
}

/// `req` exported alone and imported back.
fn round_trip(req: SavedRequest) -> SavedRequest {
    import_one(&export(&collection_of(req), WITH_SECRETS))
        .requests
        .remove(0)
}

#[test]
fn follow_redirects_imports_into_the_request_and_exports_once() {
    let text = r#"{
            "info": {"name": "R", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
            "item": [{
                "name": "Login",
                "protocolProfileBehavior": {"followRedirects": false, "disableBodyPruning": true},
                "request": {"method": "POST", "url": "https://x.io/login"}
            }]
        }"#;
    let ic = import_one(text);
    let login = &ic.requests[0];
    assert_eq!(login.follow_redirects, Some(false));
    let kept = ic.collection.passthrough.item(&login.id).unwrap();
    assert_eq!(
        kept["protocolProfileBehavior"],
        json!({"disableBodyPruning": true})
    );

    let exported: Value = serde_json::from_str(&export(&ic, WITH_SECRETS)).unwrap();
    assert_eq!(
        exported["item"][0]["protocolProfileBehavior"],
        json!({"disableBodyPruning": true, "followRedirects": false})
    );

    let plain = round_trip(blank_request("req-plain", "Plain"));
    assert_eq!(plain.follow_redirects, None);
}

#[test]
fn checks_export_as_a_test_script_after_the_request_s_own() {
    use loom_core::checks::{Check, Extractor, Op, Subject, VariableScope};
    let mut req = SavedRequest::new_in("c".into(), "r".into());
    req.test_script = "pm.test(\"own\", () => {});".into();
    req.checks.rules = vec![Check::new(Subject::Status, Op::Equals, "200")];
    req.checks.extractors = vec![Extractor::new(
        Subject::Json("$.token".into()),
        VariableScope::Environment,
        "token",
    )];
    let back = round_trip(req);
    assert!(back.test_script.starts_with("pm.test(\"own\", () => {});"));
    assert!(back.test_script.contains("pm.test(\"status equals 200\""));
    assert!(back.test_script.contains("pm.environment.set(\"token\""));
    assert!(back.checks.is_empty());
}

#[test]
fn examples_round_trip_and_never_bring_cookies_or_credentials_back() {
    use loom_core::example::SavedExample;
    let mut req = SavedRequest::new_in("c".into(), "r".into());
    req.examples = vec![
        SavedExample::from_parts(
            "Created",
            201,
            "Created",
            &[("Content-Type".into(), "application/json".into())],
            "{\"id\":7}",
            0,
        )
        .unwrap(),
    ];
    let back = round_trip(req.clone());
    assert_eq!(back.examples.len(), 1);
    let (a, b) = (&req.examples[0], &back.examples[0]);
    assert_eq!(
        (&a.name, a.status, &a.status_text, &a.headers, &a.body),
        (&b.name, b.status, &b.status_text, &b.headers, &b.body)
    );

    let hostile = r#"{"info":{"name":"x","schema":"https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
            "item":[{"name":"r","request":{"method":"GET","url":"http://x"},
            "response":[{"name":"e","code":200,"status":"OK","header":[{"key":"Set-Cookie","value":"sid=topsecret"},{"key":"Authorization","value":"Bearer abc"}],"body":"Bearer abc.def"},{"name":"bad"}]}]}"#;
    let outcome = import(hostile).expect("imports");
    let imported = &outcome.collections[0].requests[0];
    let stored = serde_json::to_string(&imported.examples).unwrap();
    assert!(
        !stored.contains("topsecret") && !stored.contains("Bearer abc"),
        "{stored}"
    );
    assert_eq!(imported.examples.len(), 1);
    assert!(
        outcome
            .warnings
            .iter()
            .any(|w| w.contains("1 saved response(s) were skipped"))
    );
}

#[test]
fn a_request_without_checks_exports_its_script_untouched() {
    let mut req = SavedRequest::new_in("c".into(), "r".into());
    req.test_script = "pm.test(\"own\", () => {});".into();
    assert_eq!(round_trip(req).test_script, "pm.test(\"own\", () => {});");
}

// ── v2.1 ──────────────────────────────────────────────────────────────

#[test]
fn v2_1_folders_become_nested_groups_in_file_order() {
    let ic = storefront();
    assert_eq!(ic.collection.name, "Storefront API");

    let top: Vec<(&str, i64)> = ic
        .groups
        .iter()
        .map(|g| (g.name.as_str(), g.sort_order))
        .collect();
    assert_eq!(top, [("Auth", 0), ("Catalog", 1)]);
    // Folders and requests share one ordering sequence per parent.
    assert_eq!(
        names(&ic.requests),
        [("Update cart note", 2), ("Delete cart", 3)]
    );

    let auth = group(&ic.groups, "Auth");
    assert_eq!(auth.parent_id, ic.collection.id);
    assert!(auth.parent_is_collection);
    assert_eq!(names(&auth.requests), [("Login", 0), ("Refresh token", 1)]);

    let catalog = group(&ic.groups, "Catalog");
    assert_eq!(names(&catalog.requests), [("Health", 1)]);
    let products = group(&catalog.groups, "Products");
    assert_eq!(products.parent_id, catalog.id);
    assert!(!products.parent_is_collection);
    assert_eq!(products.sort_order, 0);
    assert_eq!(
        names(&products.requests),
        [
            ("List products", 0),
            ("Upload product image", 1),
            ("Search (GraphQL)", 2)
        ]
    );

    assert_eq!(ic.all_requests().len(), 8);
    assert!(
        ic.all_requests()
            .iter()
            .all(|r| r.collection_id == ic.collection.id)
    );
    let mut ids: Vec<&str> = ic.all_groups().iter().map(|g| g.id.as_str()).collect();
    ids.push(&ic.collection.id);
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 4, "collection and group ids are distinct");
}

#[test]
fn v2_1_methods_urls_query_params_and_headers() {
    let ic = storefront();

    let list = request(&ic, "List products");
    assert_eq!(list.method, HttpMethod::Get);
    // The query moves into `params`, so it isn't sent twice.
    assert_eq!(list.url, "{{base_url}}/products");
    assert_eq!(
        kvs(&list.params),
        [
            ("page", "2", true),
            ("limit", "20", true),
            ("sort", "price", false)
        ]
    );
    assert_eq!(
        kvs(&list.headers),
        [
            ("Accept", "application/json", true),
            ("X-Debug", "1", false)
        ]
    );

    assert_eq!(
        request(&ic, "Health").url,
        "{{base_url}}/health",
        "string URL"
    );
    assert!(request(&ic, "Health").params.is_empty());
    assert_eq!(request(&ic, "Delete cart").method, HttpMethod::Delete);
    assert_eq!(request(&ic, "Update cart note").method, HttpMethod::Put);
    assert_eq!(
        request(&ic, "Upload product image").url,
        "{{base_url}}/products/:id/images",
        "path variables stay in the URL"
    );
}

#[test]
fn v2_1_body_modes() {
    let ic = storefront();

    let login = request(&ic, "Login");
    assert_eq!(login.body_type, BodyType::Json);
    assert_eq!(
        login.body,
        "{\n  \"email\": \"{{email}}\",\n  \"password\": \"{{password}}\"\n}"
    );

    let upload = request(&ic, "Upload product image");
    assert_eq!(upload.body_type, BodyType::Multipart);
    let fields: Vec<(&str, &str, &FormFieldType, bool)> = upload
        .form_data_fields
        .iter()
        .map(|f| (f.key.as_str(), f.value.as_str(), &f.field_type, f.enabled))
        .collect();
    assert_eq!(
        fields,
        [
            ("caption", "Front view", &FormFieldType::Text, true),
            ("image", "", &FormFieldType::File, true),
            ("draft", "true", &FormFieldType::Text, false),
        ]
    );
    assert!(
        upload
            .form_data_fields
            .iter()
            .all(|f| f.file_data.is_none())
    );

    let search = request(&ic, "Search (GraphQL)");
    assert_eq!(search.body_type, BodyType::GraphQL);
    assert_eq!(
        search.body,
        "query Search($q: String!) {\n  search(q: $q) { id name }\n}"
    );
    assert_eq!(search.graphql_variables, "{\n  \"q\": \"lamp\"\n}");

    let delete = request(&ic, "Delete cart");
    assert_eq!(
        (delete.body_type.clone(), delete.body.as_str()),
        (BodyType::None, "")
    );
}

#[test]
fn v2_1_variable_placeholders_survive_verbatim() {
    let ic = storefront();
    for r in ic.all_requests() {
        assert!(r.url.starts_with("{{base_url}}/"), "{}: {}", r.name, r.url);
    }
    assert!(request(&ic, "Login").body.contains("{{password}}"));
}

#[test]
fn graphql_variables_given_as_an_object_become_editor_text() {
    let text = r#"{
            "info": {"name": "G", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
            "item": [{
                "name": "Q",
                "request": {
                    "method": "POST",
                    "url": "https://example.invalid/graphql",
                    "body": {"mode": "graphql", "graphql": {"query": "{ me }", "variables": {"id": 7}}}
                }
            }]
        }"#;
    let ic = import_one(text);
    assert_eq!(ic.requests[0].graphql_variables, "{\n  \"id\": 7\n}");
}

// ── v2.0 ──────────────────────────────────────────────────────────────

#[test]
fn v2_0_collection_imports() {
    let ic = import_one(&fixture("postman-v2.0-users.json"));
    assert_eq!(ic.collection.name, "Legacy Users API");

    let users = group(&ic.groups, "Users");
    assert_eq!(users.sort_order, 0);
    assert_eq!(
        names(&users.requests),
        [("Get user", 0), ("Create user", 1)]
    );
    assert_eq!(
        names(&ic.requests),
        [("Search users", 1), ("Upload avatar", 2)]
    );

    let get = request(&ic, "Get user");
    assert_eq!(get.method, HttpMethod::Get);
    assert_eq!(get.url, "https://api.example.com/users/1");
    assert_eq!(kvs(&get.headers), [("Accept", "application/json", true)]);
    assert_eq!(
        get.body_type,
        BodyType::None,
        "an empty body object is no body"
    );

    let create = request(&ic, "Create user");
    assert_eq!(create.method, HttpMethod::Post);
    assert_eq!(
        (create.body_type.clone(), create.body.as_str()),
        (BodyType::Json, "{\"name\": \"Ada\"}")
    );

    let search = request(&ic, "Search users");
    assert_eq!(search.url, "https://api.example.com/users");
    assert_eq!(
        kvs(&search.params),
        [("q", "ada", true), ("active", "true", true)]
    );

    let upload = request(&ic, "Upload avatar");
    assert_eq!(upload.body_type, BodyType::Multipart);
    let types: Vec<(&str, &FormFieldType, bool)> = upload
        .form_data_fields
        .iter()
        .map(|f| (f.key.as_str(), &f.field_type, f.enabled))
        .collect();
    assert_eq!(
        types,
        [
            ("avatar", &FormFieldType::File, true),
            ("note", &FormFieldType::Text, true)
        ]
    );
}

// ── Export → import ───────────────────────────────────────────────────

#[test]
fn export_then_import_keeps_the_tree_and_each_request() {
    let original = sample_collection();
    let back = import_one(&export(&original, WITH_SECRETS));

    assert_eq!(back.collection.name, original.collection.name);
    let tree = |ic: &ImportedCollection| -> Vec<(String, Vec<String>)> {
        ic.all_groups()
            .iter()
            .map(|g| {
                let mut children: Vec<String> = g.groups.iter().map(|c| c.name.clone()).collect();
                children.extend(g.requests.iter().map(|r| r.name.clone()));
                (g.name.clone(), children)
            })
            .collect()
    };
    assert_eq!(tree(&back), tree(&original));
    assert_eq!(back.requests.len(), original.requests.len());

    for want in original.all_requests() {
        let got = request(&back, &want.name);
        assert_eq!(got.method, want.method, "{}", want.name);
        assert_eq!(as_opened(got), as_opened(want), "{}", want.name);
        assert_eq!(kvs(&got.headers), kvs(&want.headers), "{}", want.name);
        assert_eq!(got.body, want.body, "{}", want.name);
        assert_eq!(
            got.graphql_variables, want.graphql_variables,
            "{}",
            want.name
        );
        assert_eq!(got.body_type, want.body_type, "{}", want.name);
        // Only the active body is exported, so form fields only travel
        // with form-data requests.
        if matches!(want.body_type, BodyType::Multipart | BodyType::UrlEncoded) {
            assert_eq!(form_rows(got), form_rows(want), "{}", want.name);
        }
    }
}

// ── Malformed input ───────────────────────────────────────────────────

fn import_error(text: &str) -> String {
    match import(text) {
        Ok(_) => panic!("expected an error for {text:?}"),
        Err(e) => {
            assert!(e.starts_with("Invalid Postman JSON: "), "{e}");
            e
        }
    }
}

#[test]
fn malformed_files_are_rejected_with_a_useful_error() {
    let e = import_error("");
    assert!(e.contains("EOF"), "{e}");

    let e = import_error("hello");
    assert!(e.contains("expected value at line 1 column 1"), "{e}");

    let full = fixture("postman-v2.1-storefront.json");
    let e = import_error(&full[..full.len() / 2]);
    assert!(e.contains("EOF while parsing"), "{e}");

    let e = import_error(r#"{"item": []}"#);
    assert!(e.contains("missing field `info`"), "{e}");

    // A Postman v1 collection is a different format altogether.
    let e =
        import_error(r#"{"id": "x", "name": "Old", "order": [], "folders": [], "requests": []}"#);
    assert!(e.contains("missing field `info`"), "{e}");

    let e = import_error(r#"{"info": {"schema": "x"}, "item": []}"#);
    assert!(e.contains("missing field `name`"), "{e}");

    let e = import_error(r#"{"info": {"name": "x"}, "item": 5}"#);
    assert!(e.contains("invalid type: integer `5`"), "{e}");

    let e = import_error(
        r#"{"info": {"name": "x"}, "item": [{"name": "neither folder nor request"}]}"#,
    );
    assert!(
        e.contains(
            "item \"neither folder nor request\" is neither a request nor a folder: \
                 it has no \"request\" or \"item\""
        ),
        "{e}"
    );
    assert!(e.contains("line 1 column"), "points at the item: {e}");

    let e = import_error(
        r#"{"info": {"name": "x"}, "item": [{"name": "Bad headers", "request": {"header": 5}}]}"#,
    );
    assert!(
        e.contains(
            "request \"Bad headers\" is invalid: invalid type: integer `5`, expected a sequence"
        ),
        "{e}"
    );
    assert!(e.contains("line 1 column"), "points at the item: {e}");

    let e = import_error(
        r#"{"info": {"name": "x"}, "item": [{"name": "Admin", "item": [], "auth": {"basic": []}}]}"#,
    );
    assert!(
        e.contains("folder \"Admin\" has invalid auth: missing field `type`"),
        "{e}"
    );

    let e = import_error(r#"{"info": {"name": "x"}, "item": [5]}"#);
    assert!(
        e.contains("expected a Postman item (a request or a folder)"),
        "{e}"
    );

    // A Loom export is not mistaken for a Postman collection.
    let ic = sample_collection();
    let native = crate::import::native_export(&ic, ExportOptions::default()).unwrap();
    import_error(&native);
}

// ── Regression guards ─────────────────────────────────────────────────

#[test]
fn requests_inside_folders_carry_their_folder_group_id() {
    // The app rebuilds the tree from `group_id` and `parent_id` once the
    // import is saved, so those must match the nesting.
    let ic = storefront();
    assert!(ic.requests.iter().all(|r| r.group_id.is_none()));
    for g in &ic.groups {
        assert_eq!(
            (g.parent_id.as_str(), g.parent_is_collection),
            (ic.collection.id.as_str(), true),
            "{}",
            g.name
        );
    }
    for g in ic.all_groups() {
        for r in &g.requests {
            assert_eq!(
                r.group_id.as_deref(),
                Some(g.id.as_str()),
                "{} in {}",
                r.name,
                g.name
            );
        }
        for child in &g.groups {
            assert_eq!(
                (child.parent_id.as_str(), child.parent_is_collection),
                (g.id.as_str(), false),
                "{} in {}",
                child.name,
                g.name
            );
        }
    }
}

#[test]
fn request_auth_is_imported() {
    let ic = storefront();
    let bearer = request(&ic, "Update cart note");
    assert_eq!(
        (bearer.auth_type.clone(), bearer.bearer_token.as_str()),
        (AuthType::Bearer, "{{token}}")
    );
    let basic = request(&ic, "Refresh token");
    assert_eq!(basic.auth_type, AuthType::Basic);
    assert_eq!(
        (basic.basic_user.as_str(), basic.basic_pass.as_str()),
        ("storefront-web", "client-secret")
    );
    let api_key = request(&ic, "Upload product image");
    assert_eq!(api_key.auth_type, AuthType::ApiKey);
    assert_eq!(
        (
            api_key.api_key_name.as_str(),
            api_key.api_key_value.as_str()
        ),
        ("X-Api-Key", "{{api_key}}")
    );
    assert_eq!(api_key.api_key_location, ApiKeyLocation::Header);

    let original = sample_collection();
    let back = import_one(&export(&original, WITH_SECRETS));
    for want in original.all_requests() {
        assert_eq!(
            request(&back, &want.name).auth_type,
            want.auth_type,
            "{}",
            want.name
        );
    }
}

#[test]
fn raw_text_body_keeps_its_type() {
    assert_eq!(
        request(&storefront(), "Update cart note").body_type,
        BodyType::Text
    );

    let original = sample_collection();
    let text = original
        .requests
        .iter()
        .find(|r| r.body_type == BodyType::Text)
        .unwrap();
    let back = import_one(&export(&original, WITH_SECRETS));
    assert_eq!(request(&back, &text.name).body_type, BodyType::Text);
}

#[test]
fn export_keeps_disabled_params_and_form_fields() {
    let original = sample_collection();
    let by_id = |id: &str| -> SavedRequest {
        original
            .all_requests()
            .into_iter()
            .find(|r| r.id == id)
            .unwrap()
            .clone()
    };
    let back = import_one(&export(&original, WITH_SECRETS));

    let upload = by_id("req-patch");
    let enabled = |r: &SavedRequest| -> Vec<(String, bool)> {
        r.form_data_fields
            .iter()
            .map(|f| (f.key.clone(), f.enabled))
            .collect()
    };
    assert_eq!(
        enabled(request(&back, &upload.name)),
        enabled(&upload),
        "a disabled field must not be sent after a round trip"
    );

    let full = by_id("req-full");
    let got = request(&back, &full.name);
    assert!(
        got.params.iter().any(|p| p.key == "draft" && !p.enabled),
        "disabled param lost: {:?}",
        kvs(&got.params)
    );
}

#[test]
fn request_given_as_a_url_string_imports() {
    let text = r#"{
            "info": {"name": "Short form", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
            "item": [{"name": "Ping", "request": "https://example.invalid/ping"}]
        }"#;
    let ic = import_one(text);
    assert_eq!(ic.requests[0].method, HttpMethod::Get);
    assert_eq!(ic.requests[0].url, "https://example.invalid/ping");
}

// ── Auth ──────────────────────────────────────────────────────────────

/// A request's auth type and the settings that type sends.
fn active_auth(r: &SavedRequest) -> (AuthType, Vec<&str>) {
    let settings = match r.auth_type {
        AuthType::None => vec![],
        AuthType::Bearer => vec![r.bearer_token.as_str()],
        AuthType::Basic => vec![r.basic_user.as_str(), r.basic_pass.as_str()],
        AuthType::ApiKey => vec![
            r.api_key_name.as_str(),
            r.api_key_value.as_str(),
            r.api_key_location.as_str(),
        ],
        AuthType::JwtUser => vec![
            r.jwt_secret.as_str(),
            r.jwt_subject.as_str(),
            r.jwt_algo.as_str(),
        ],
        AuthType::Cookie => vec![r.cookie_string.as_str()],
        AuthType::OAuth2 => vec![
            r.oauth2.access_token.as_str(),
            r.oauth2.header_prefix.as_str(),
            r.oauth2.grant.as_str(),
            r.oauth2.token_url.as_str(),
            r.oauth2.client_id.as_str(),
            r.oauth2.client_secret.as_str(),
            r.oauth2.scope.as_str(),
            r.oauth2.username.as_str(),
            r.oauth2.password.as_str(),
        ],
        AuthType::Digest => vec![r.digest.user.as_str(), r.digest.pass.as_str()],
        AuthType::AwsSigV4 => vec![
            r.aws_sigv4.access_key.as_str(),
            r.aws_sigv4.secret_key.as_str(),
            r.aws_sigv4.session_token.as_str(),
            r.aws_sigv4.region.as_str(),
            r.aws_sigv4.service.as_str(),
        ],
        AuthType::Inherit => vec![],
    };
    (r.auth_type.clone(), settings)
}

fn strs(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| (*v).to_owned()).collect()
}

/// What `r` sends once its inheritance is resolved against the folders
/// above it and the collection.
fn sent_auth(ic: &ImportedCollection, r: &SavedRequest) -> (AuthKind, Vec<String>) {
    let groups: Vec<Group> = ic.all_groups().into_iter().map(Group::from).collect();
    let parent = inherited_auth(&ic.collection, &groups, r.group_id.as_deref());
    let auth = r.auth_settings().resolved_against(&parent);
    let values = match auth.active {
        AuthKind::None | AuthKind::Inherit => vec![],
        AuthKind::Bearer => strs(&[&auth.bearer.token]),
        AuthKind::Basic => strs(&[&auth.basic.user, &auth.basic.pass]),
        AuthKind::ApiKey => strs(&[&auth.api_key.name, &auth.api_key.value]),
        AuthKind::Jwt => strs(&[&auth.jwt.secret, &auth.jwt.subject]),
        AuthKind::Cookie => strs(&[&auth.cookie.cookies]),
        AuthKind::OAuth2 => strs(&[&auth.oauth2.access_token, &auth.oauth2.header_prefix]),
        AuthKind::Digest => strs(&[&auth.digest.user, &auth.digest.pass]),
        AuthKind::AwsSigV4 => strs(&[
            &auth.aws_sigv4.access_key,
            &auth.aws_sigv4.secret_key,
            &auth.aws_sigv4.session_token,
            &auth.aws_sigv4.region,
            &auth.aws_sigv4.service,
        ]),
    };
    (auth.active, values)
}

#[test]
fn every_auth_postman_can_hold_survives_export_and_import() {
    let mut covered = Vec::new();
    for want in request_variants() {
        if want.auth_type == AuthType::Cookie {
            continue; // Postman has no cookie auth: see the next test.
        }
        let got = round_trip(want.clone());
        assert_eq!(active_auth(&got), active_auth(&want), "{}", want.name);
        covered.push(active_auth(&want).0);
    }
    for auth in [
        AuthType::None,
        AuthType::Bearer,
        AuthType::Basic,
        AuthType::ApiKey,
        AuthType::JwtUser,
        AuthType::OAuth2,
        AuthType::Digest,
        AuthType::AwsSigV4,
        AuthType::Inherit,
    ] {
        assert!(covered.contains(&auth), "{auth:?} not exercised");
    }
    let locations: Vec<ApiKeyLocation> = request_variants()
        .into_iter()
        .filter(|r| r.auth_type == AuthType::ApiKey)
        .map(|r| r.api_key_location)
        .collect();
    assert!(locations.contains(&ApiKeyLocation::Header));
    assert!(locations.contains(&ApiKeyLocation::Query));
}

#[test]
fn cookie_auth_is_exported_as_the_cookie_header_it_sends() {
    let want = request_variants()
        .into_iter()
        .find(|r| r.auth_type == AuthType::Cookie)
        .unwrap();
    let got = round_trip(want.clone());
    assert_eq!(got.auth_type, AuthType::None);
    assert_eq!(kvs(&got.headers), [("Cookie", "sid=xyz", true)]);
}

#[test]
fn auth_is_inherited_from_the_collection_and_folders() {
    let ic = storefront();
    let delete = request(&ic, "Delete cart");
    assert_eq!(delete.auth_type, AuthType::Inherit);
    assert_eq!(
        sent_auth(&ic, delete),
        (AuthKind::Bearer, strs(&["{{token}}"])),
        "no auth of its own: the collection's applies"
    );
    assert_eq!(request(&ic, "Health").auth_type, AuthType::Inherit);
    assert_eq!(sent_auth(&ic, request(&ic, "Health")).0, AuthKind::Bearer);
    assert_eq!(
        request(&ic, "Login").auth_type,
        AuthType::None,
        "noauth overrides the collection"
    );

    let text = r#"{
            "info": {"name": "Inheritance"},
            "auth": {"type": "bearer", "bearer": [{"key": "token", "value": "root-token"}]},
            "item": [
                {
                    "name": "Admin",
                    "auth": {"type": "basic", "basic": [
                        {"key": "username", "value": "admin"},
                        {"key": "password", "value": "pw"}
                    ]},
                    "item": [
                        {"name": "Silent", "request": {"url": "https://example.invalid/a"}},
                        {"name": "Explicit", "request": {"url": "https://example.invalid/b", "auth": {"type": "inherit"}}},
                        {"name": "Public", "auth": {"type": "noauth"}, "item": [
                            {"name": "Open", "request": "https://example.invalid/c"}
                        ]}
                    ]
                },
                {"name": "Root", "request": {"url": "https://example.invalid/d", "auth": null}}
            ]
        }"#;
    let ic = import_one(text);
    assert_eq!(ic.collection.auth.active, AuthKind::Bearer);
    let admin = group(&ic.groups, "Admin");
    assert_eq!(admin.auth.active, AuthKind::Basic);
    assert_eq!(group(&admin.groups, "Public").auth.active, AuthKind::None);
    for name in ["Silent", "Explicit", "Root", "Open"] {
        assert_eq!(request(&ic, name).auth_type, AuthType::Inherit, "{name}");
    }
    for name in ["Silent", "Explicit"] {
        assert_eq!(
            sent_auth(&ic, request(&ic, name)),
            (AuthKind::Basic, strs(&["admin", "pw"])),
            "{name}"
        );
    }
    assert_eq!(sent_auth(&ic, request(&ic, "Open")).0, AuthKind::None);
    assert_eq!(
        sent_auth(&ic, request(&ic, "Root")),
        (AuthKind::Bearer, strs(&["root-token"]))
    );
}

#[test]
fn v2_0_auth_settings_given_as_an_object_import() {
    let ic = import_one(&fixture("postman-v2.0-users.json"));
    assert_eq!(
        sent_auth(&ic, request(&ic, "Create user")),
        (AuthKind::Basic, strs(&["admin", "hunter2"]))
    );
    assert_eq!(sent_auth(&ic, request(&ic, "Get user")).0, AuthKind::None);
}

#[test]
fn collection_and_folder_auth_survive_export_and_import() {
    let mut ic = sample_collection();
    ic.collection.auth.active = AuthKind::Bearer;
    ic.collection.auth.bearer.token = "root".into();
    ic.groups[0].auth.active = AuthKind::Basic;
    ic.groups[0].auth.basic.user = "ada".into();
    ic.groups[0].auth.basic.pass = "pw".into();
    ic.groups[0].groups[0].auth = RequestAuth::default();
    for r in &mut ic.requests {
        r.auth_type = AuthType::Inherit;
    }

    let text = export(&ic, WITH_SECRETS);
    let json: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["auth"]["type"], "bearer");
    let catalog = json["item"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "Catalog")
        .unwrap();
    assert_eq!(catalog["auth"]["type"], "basic");
    let empty = json["item"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "Empty folder")
        .unwrap();
    assert!(
        empty.get("auth").is_none(),
        "an inheriting folder has no block"
    );

    let back = import_one(&text);
    assert_eq!(back.collection.auth.bearer.token, "root");
    let catalog = group(&back.groups, "Catalog");
    assert_eq!(catalog.auth.basic.user, "ada");
    assert_eq!(
        group(&catalog.groups, "Products").auth.active,
        AuthKind::None
    );
    assert!(group(&back.groups, "Empty folder").auth.is_inheriting());
    assert!(
        back.requests
            .iter()
            .all(|r| r.auth_type == AuthType::Inherit)
    );
}

#[test]
fn a_request_that_inherits_is_exported_without_an_auth_block() {
    let mut req = blank_request("r", "Inherits");
    req.auth_type = AuthType::Inherit;
    let json: Value = serde_json::from_str(&export(&collection_of(req), WITH_SECRETS)).unwrap();
    assert!(json["item"][0]["request"].get("auth").is_none());
}

#[test]
fn oauth2_grants_loom_can_run_import_with_their_settings() {
    let text = r#"{
            "info": {"name": "OAuth"},
            "item": [
                {"name": "Machine", "request": {"url": "https://example.invalid/a", "auth": {
                    "type": "oauth2", "oauth2": [
                        {"key": "grant_type", "value": "client_credentials"},
                        {"key": "accessTokenUrl", "value": "https://auth.invalid/token"},
                        {"key": "clientId", "value": "id"},
                        {"key": "clientSecret", "value": "{{secret}}"},
                        {"key": "scope", "value": "read"},
                        {"key": "accessToken", "value": "cached"},
                        {"key": "headerPrefix", "value": "Token"},
                        {"key": "addTokenTo", "value": "header"}
                    ]
                }}},
                {"name": "User", "request": {"url": "https://example.invalid/b", "auth": {
                    "type": "oauth2", "oauth2": [
                        {"key": "grant_type", "value": "password_credentials"},
                        {"key": "username", "value": "ada"},
                        {"key": "password", "value": "pw"}
                    ]
                }}}
            ]
        }"#;
    let (ic, warnings) = convert(serde_json::from_str(text).unwrap());
    assert!(warnings.is_empty(), "{warnings:?}");
    let machine = &request(&ic, "Machine").oauth2;
    assert_eq!(machine.grant, OAuth2Grant::ClientCredentials);
    assert_eq!(
        (
            machine.token_url.as_str(),
            machine.client_id.as_str(),
            machine.client_secret.as_str(),
            machine.scope.as_str(),
            machine.access_token.as_str(),
            machine.header_prefix.as_str()
        ),
        (
            "https://auth.invalid/token",
            "id",
            "{{secret}}",
            "read",
            "cached",
            "Token"
        )
    );
    let user = request(&ic, "User");
    assert_eq!(user.auth_type, AuthType::OAuth2);
    assert_eq!(user.oauth2.grant, OAuth2Grant::Password);
    assert_eq!(user.oauth2.header_prefix, "Bearer");
    assert_eq!(
        (user.oauth2.username.as_str(), user.oauth2.password.as_str()),
        ("ada", "pw")
    );
}

#[test]
fn an_oauth2_grant_needing_a_browser_keeps_only_the_token_and_says_so() {
    let text = r#"{
            "info": {"name": "OAuth"},
            "item": [{"name": "Browser", "request": {"url": "https://example.invalid", "auth": {
                "type": "oauth2", "oauth2": [
                    {"key": "grant_type", "value": "authorization_code"},
                    {"key": "accessToken", "value": "kept"}
                ]
            }}}]
        }"#;
    let (ic, warnings) = convert(serde_json::from_str(text).unwrap());
    let got = request(&ic, "Browser");
    assert_eq!(got.auth_type, AuthType::OAuth2);
    assert_eq!(
        (got.oauth2.grant, got.oauth2.access_token.as_str()),
        (OAuth2Grant::Manual, "kept")
    );
    assert_eq!(
        warnings,
        [
            "\"Browser\" uses the authorization_code OAuth 2.0 grant, which Loom can't run, so only its access token was kept"
        ]
    );
}

#[test]
fn a_postman_jwt_loom_can_sign_imports_as_jwt_auth() {
    let text = r#"{
            "info": {"name": "JWT"},
            "item": [{"name": "Me", "request": {"url": "https://example.invalid/me", "auth": {
                "type": "jwt",
                "jwt": [
                    {"key": "secret", "value": "{{jwt_secret}}"},
                    {"key": "payload", "value": "{\"sub\": \"ada\", \"iat\": 1}"},
                    {"key": "algorithm", "value": "HS256"},
                    {"key": "isSecretBase64Encoded", "value": false},
                    {"key": "addTokenTo", "value": "header"},
                    {"key": "headerPrefix", "value": "Bearer"},
                    {"key": "queryParamKey", "value": "token"},
                    {"key": "header", "value": "{}"}
                ]
            }}}]
        }"#;
    assert_eq!(
        active_auth(&import_one(text).requests[0]),
        (AuthType::JwtUser, vec!["{{jwt_secret}}", "ada", "HS256"])
    );
}

#[test]
fn auth_loom_cannot_send_imports_as_none_with_a_warning() {
    let text = r#"{
            "info": {"name": "Odd auth"},
            "item": [
                {"name": "OAuth", "request": {"url": "https://example.invalid", "auth": {
                    "type": "oauth2", "oauth2": [
                        {"key": "accessToken", "value": "t"},
                        {"key": "addTokenTo", "value": "queryParams"}
                    ]
                }}},
                {"name": "Signed", "auth": {"type": "hawk"}, "item": [
                    {"name": "Inside", "request": "https://example.invalid/s3"}
                ]},
                {"name": "RS256", "request": {"url": "https://example.invalid", "auth": {
                    "type": "jwt", "jwt": [{"key": "algorithm", "value": "RS256"}]
                }}},
                {"name": "Claims", "request": {"url": "https://example.invalid", "auth": {
                    "type": "jwt", "jwt": [{"key": "payload", "value": "{\"sub\": \"a\", \"role\": \"admin\"}"}]
                }}}
            ]
        }"#;
    let (ic, warnings) = convert(serde_json::from_str(text).unwrap());
    assert_eq!(ic.all_requests().len(), 4);
    for name in ["OAuth", "RS256", "Claims"] {
        assert_eq!(request(&ic, name).auth_type, AuthType::None, "{name}");
    }
    assert_eq!(group(&ic.groups, "Signed").auth.active, AuthKind::None);
    assert_eq!(request(&ic, "Inside").auth_type, AuthType::Inherit);
    let dropped = |item: &str, kind: &str| {
        format!(
            "\"{item}\" uses {kind} auth, which Loom can't send, so it was imported without auth"
        )
    };
    assert_eq!(
        warnings,
        [
            dropped("OAuth", "oauth2"),
            dropped("Signed", "hawk"),
            dropped("RS256", "jwt"),
            dropped("Claims", "jwt"),
        ]
    );
}

// ── Bodies ────────────────────────────────────────────────────────────

#[test]
fn raw_body_type_follows_the_language_then_the_text() {
    assert_eq!(raw_body_type(Some("json"), "{{payload}}"), BodyType::Json);
    for (language, expected) in [
        ("text", BodyType::Text),
        ("xml", BodyType::Xml),
        ("html", BodyType::Html),
        ("javascript", BodyType::JavaScript),
        ("graphql", BodyType::Text),
    ] {
        assert_eq!(
            raw_body_type(Some(language), "{\"a\": 1}"),
            expected,
            "{language}"
        );
    }
    assert_eq!(raw_body_type(None, "{\"a\": 1}"), BodyType::Json);
    assert_eq!(raw_body_type(None, "[1, 2]"), BodyType::Json);
    assert_eq!(raw_body_type(None, "<note>hi</note>"), BodyType::Text);
    assert_eq!(raw_body_type(None, ""), BodyType::Text);
}

#[test]
fn urlencoded_bodies_import_as_text_form_fields() {
    let ic = storefront();
    let refresh = request(&ic, "Refresh token");
    assert_eq!(refresh.body_type, BodyType::UrlEncoded);
    assert_eq!(
        form_rows(refresh),
        [
            (
                "grant_type".to_owned(),
                "refresh_token".to_owned(),
                FormFieldType::Text,
                true
            ),
            (
                "refresh_token".to_owned(),
                "{{refresh_token}}".to_owned(),
                FormFieldType::Text,
                true
            ),
        ]
    );
}

#[test]
fn url_encoded_forms_round_trip_as_urlencoded() {
    let mut login = blank_request("req-login", "Log in");
    login.method = HttpMethod::Post;
    login.body_type = BodyType::UrlEncoded;
    let text_field = form_fields().remove(0);
    let mut off = text_field.clone();
    off.key = "remember".into();
    off.enabled = false;
    login.form_data_fields = vec![text_field, off];

    let exported: Value =
        serde_json::from_str(&export(&collection_of(login.clone()), WITH_SECRETS)).unwrap();
    assert_eq!(exported["item"][0]["request"]["body"]["mode"], "urlencoded");

    let got = round_trip(login.clone());
    assert_eq!(got.body_type, BodyType::UrlEncoded);
    assert_eq!(form_rows(&got), form_rows(&login));
}

#[test]
fn a_text_only_multipart_form_round_trips_as_formdata() {
    let mut upload = blank_request("req-upload", "Upload");
    upload.method = HttpMethod::Post;
    upload.body_type = BodyType::Multipart;
    upload.form_data_fields = vec![form_fields().remove(0)];

    let exported: Value =
        serde_json::from_str(&export(&collection_of(upload.clone()), WITH_SECRETS)).unwrap();
    assert_eq!(exported["item"][0]["request"]["body"]["mode"], "formdata");
    assert_eq!(round_trip(upload).body_type, BodyType::Multipart);
}

#[test]
fn a_binary_body_round_trips_by_file_name_and_xml_keeps_its_language() {
    let mut blob = blank_request("req-blob", "Blob");
    blob.method = HttpMethod::Post;
    blob.body_type = BodyType::Binary;
    blob.binary_file.file_name = Some("photo.png".into());
    let exported: Value =
        serde_json::from_str(&export(&collection_of(blob.clone()), WITH_SECRETS)).unwrap();
    assert_eq!(exported["item"][0]["request"]["body"]["mode"], "file");
    assert_eq!(
        exported["item"][0]["request"]["body"]["file"]["src"],
        "photo.png"
    );
    let got = round_trip(blob);
    assert_eq!(got.body_type, BodyType::Binary);
    assert_eq!(got.binary_file.file_name.as_deref(), Some("photo.png"));
    assert_eq!(got.binary_file.file_data, None);

    let mut xml = blank_request("req-xml", "Xml");
    xml.method = HttpMethod::Post;
    xml.body_type = BodyType::Xml;
    xml.body = "<a/>".into();
    let exported: Value =
        serde_json::from_str(&export(&collection_of(xml.clone()), WITH_SECRETS)).unwrap();
    assert_eq!(
        exported["item"][0]["request"]["body"]["options"]["raw"]["language"],
        "xml"
    );
    assert_eq!(round_trip(xml).body_type, BodyType::Xml);
}

#[test]
fn a_disabled_file_field_keeps_a_form_as_formdata() {
    let upload = request_variants()
        .into_iter()
        .find(|r| r.id == "req-patch")
        .unwrap();
    assert!(
        upload
            .form_data_fields
            .iter()
            .any(|f| f.field_type == FormFieldType::File && !f.enabled)
    );
    let exported: Value =
        serde_json::from_str(&export(&collection_of(upload), WITH_SECRETS)).unwrap();
    assert_eq!(exported["item"][0]["request"]["body"]["mode"], "formdata");
}

#[test]
fn file_fields_import_their_path_and_type() {
    let ic = import_one(
        r#"{"info": {"name": "c"}, "item": [{"name": "up", "request": {"method": "POST",
                "body": {"mode": "formdata", "formdata": [
                    {"key": "caption", "type": "text", "value": "hi"},
                    {"key": "img", "type": "file", "src": "front.png", "contentType": "image/png"}]}}}]}"#,
    );
    let fields = &ic.requests[0].form_data_fields;
    assert_eq!(
        (
            fields[0].file_name.as_deref(),
            fields[0].mime_type.as_deref()
        ),
        (None, None)
    );
    assert_eq!(fields[1].field_type, FormFieldType::File);
    assert_eq!(fields[1].file_name.as_deref(), Some("front.png"));
    assert_eq!(fields[1].mime_type.as_deref(), Some("image/png"));
    assert_eq!(fields[1].file_data, None, "the content is not in the file");
}

#[test]
fn file_fields_keep_their_file_name_and_type_both_ways() {
    let upload = request_variants()
        .into_iter()
        .find(|r| r.id == "req-patch")
        .unwrap();
    let exported: Value =
        serde_json::from_str(&export(&collection_of(upload.clone()), WITH_SECRETS)).unwrap();
    let rows = &exported["item"][0]["request"]["body"]["formdata"];
    assert_eq!(rows[1]["src"], "front.png");
    assert_eq!(rows[1]["contentType"], "image/png");
    assert!(rows[0].get("src").is_none(), "text fields carry no file");

    let back = round_trip(upload);
    let file = &back.form_data_fields[1];
    assert_eq!(file.file_name.as_deref(), Some("front.png"));
    assert_eq!(file.mime_type.as_deref(), Some("image/png"));
}

#[test]
fn a_file_field_listing_several_files_keeps_the_first() {
    let ic = import_one(
        r#"{"info": {"name": "c"}, "item": [{"name": "up", "request": {"method": "POST",
                "body": {"mode": "formdata", "formdata": [
                    {"key": "f", "type": "file", "src": ["/tmp/a.png", "/tmp/b.png"]}]}}}]}"#,
    );
    let field = &ic.requests[0].form_data_fields[0];
    assert_eq!(field.file_name.as_deref(), Some("/tmp/a.png"));
}

#[test]
fn a_url_without_raw_is_rebuilt_from_its_parts() {
    let ic = import_one(
        r#"{"info": {"name": "c"}, "item": [{"name": "r", "request": {"method": "GET",
                "url": {"protocol": "https", "host": ["api", "example", "com"], "port": "8443",
                        "path": ["v1", {"type": "string", "value": "users"}],
                        "query": [{"key": "page", "value": "2"}]}}}]}"#,
    );
    let req = &ic.requests[0];
    assert_eq!(req.url, "https://api.example.com:8443/v1/users");
    assert_eq!(kvs(&req.params), [("page", "2", true)]);
}

#[test]
fn methods_loom_cannot_send_import_as_get_with_a_warning() {
    let outcome = import(
            r#"{"info": {"name": "c"}, "item": [{"name": "Find", "request": {"method": "PROPFIND", "url": "https://x.io"}}]}"#,
        )
        .unwrap();
    assert_eq!(outcome.collections[0].requests[0].method, HttpMethod::Get);
    assert_eq!(
        outcome.warnings,
        ["\"Find\" uses PROPFIND, which Loom can't send, so it was imported as GET"]
    );
}

fn find_item<'a>(items: &'a Value, name: &str) -> Option<&'a Value> {
    items.as_array()?.iter().find_map(|item| {
        if item["name"] == name {
            return Some(item);
        }
        find_item(&item["item"], name)
    })
}

fn scripted() -> (String, ImportOutcome) {
    let text = fixture("postman-v2.1-scripted.json");
    let outcome = import(&text).expect("imports");
    (text, outcome)
}

#[test]
fn collection_variables_import_with_their_enabled_state() {
    let (_, outcome) = scripted();
    let variables = &outcome.collections[0].collection.variables;
    let rows: Vec<(&str, &str, bool)> = variables
        .iter()
        .map(|v| (v.key.as_str(), v.value.as_str(), v.enabled))
        .collect();
    assert_eq!(
        rows,
        [
            ("base_url", "https://orders.example.com", true),
            ("page_size", "25", true),
            ("legacy_flag", "on", false),
        ]
    );
}

#[test]
fn scripts_and_unmodelled_fields_are_kept_and_the_user_is_told() {
    let (_, outcome) = scripted();
    let ic = &outcome.collections[0];
    let kept = &ic.collection.passthrough;
    assert!(kept.root.contains_key("event"));
    assert_eq!(
        kept.info["description"],
        "Orders service, staging and production."
    );
    assert!(!kept.info.contains_key("schema") && !kept.info.contains_key("_postman_id"));

    let folder = &ic.groups[0];
    let folder_kept = kept.item(&folder.id).expect("the folder keeps its fields");
    assert!(folder_kept.contains_key("event") && folder_kept.contains_key("variable"));

    let get = folder
        .requests
        .iter()
        .find(|r| r.name == "Get order")
        .unwrap();
    let get_kept = kept.item(&get.id).expect("the request keeps its fields");
    for key in ["protocolProfileBehavior", "id"] {
        assert!(get_kept.contains_key(key), "{key}");
    }
    assert!(
        !get_kept.contains_key("response"),
        "saved responses became examples"
    );
    assert_eq!(get.examples.len(), 1);
    assert_eq!(get.examples[0].name, "Found");
    assert_eq!(get.examples[0].status, 200);
    assert_eq!(get.examples[0].body, "{\"id\": 42}");
    assert!(
        !get_kept.contains_key("event"),
        "the request's script moved to its own field"
    );
    assert_eq!(
        get.test_script,
        "const body = pm.response.json();
pm.environment.set('last_order', body.id);"
    );
    assert_eq!(get_kept["request"]["description"], "Fetch one order");

    let create = folder
        .requests
        .iter()
        .find(|r| r.name == "Create order")
        .unwrap();
    assert!(
        kept.item(&create.id).is_none(),
        "a request with nothing extra keeps nothing"
    );

    assert_eq!(
        outcome.warnings,
        ["Kept for export: variables on 1 folder(s) or request(s), which are not applied"]
    );
}

#[test]
fn exporting_an_import_writes_back_what_was_kept() {
    let (text, outcome) = scripted();
    let original: Value = serde_json::from_str(&text).unwrap();
    let exported: Value =
        serde_json::from_str(&export(&outcome.collections[0], WITH_SECRETS)).unwrap();

    assert_eq!(exported["info"]["name"], "Orders API");
    assert_eq!(
        exported["info"]["description"],
        original["info"]["description"]
    );
    assert_eq!(exported["info"]["version"], original["info"]["version"]);
    assert_eq!(exported["event"], original["event"]);
    assert_eq!(
        exported["variable"],
        json!([
            {"key": "base_url", "value": "https://orders.example.com"},
            {"key": "page_size", "value": "25"},
            {"key": "legacy_flag", "value": "on", "disabled": true},
        ])
    );

    let (before, after) = (&original["item"], &exported["item"]);
    let (orders_before, orders_after) = (
        find_item(before, "Orders").unwrap(),
        find_item(after, "Orders").unwrap(),
    );
    for key in ["description", "event", "variable"] {
        assert_eq!(orders_after[key], orders_before[key], "folder {key}");
    }
    let (get_before, get_after) = (
        find_item(before, "Get order").unwrap(),
        find_item(after, "Get order").unwrap(),
    );
    for key in ["id", "event", "protocolProfileBehavior"] {
        assert_eq!(get_after[key], get_before[key], "request {key}");
    }
    for key in ["name", "status", "code", "header", "body"] {
        assert_eq!(
            get_after["response"][0][key], get_before["response"][0][key],
            "response {key}"
        );
    }
    assert_eq!(get_after["request"]["description"], "Fetch one order");
    assert_eq!(get_after["request"]["method"], "GET");
    assert!(find_item(after, "Health").is_some());
}

#[test]
fn a_second_round_trip_changes_nothing() {
    let (_, outcome) = scripted();
    let once = export(&outcome.collections[0], WITH_SECRETS);
    let again = import(&once).expect("the export imports");
    let twice = export(&again.collections[0], WITH_SECRETS);
    let (once, twice): (Value, Value) = (
        serde_json::from_str(&once).unwrap(),
        serde_json::from_str(&twice).unwrap(),
    );
    assert_eq!(strip_ids(once), strip_ids(twice));
}

const DESCRIBED: &str = r#"{
        "info": {"name": "Described", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
        "variable": [{"key": "host", "value": "h", "description": "Where to send"}],
        "item": [{
            "name": "Search",
            "request": {
                "method": "POST",
                "header": [{"key": "X-Trace", "value": "1", "description": {"content": "Trace id", "type": "text/plain"}}],
                "url": {
                    "raw": "https://api.test/search?q=rust",
                    "query": [{"key": "q", "value": "rust", "description": "Search text"}]
                },
                "body": {"mode": "urlencoded", "urlencoded": [{"key": "a", "value": "1", "description": "Field a"}]}
            }
        }, {
            "name": "Upload",
            "request": {
                "method": "POST",
                "url": "https://api.test/upload",
                "body": {"mode": "formdata", "formdata": [
                    {"key": "note", "value": "x", "type": "text", "description": "Free text"},
                    {"key": "file", "type": "file", "src": "a.png", "description": "The image"}
                ]}
            }
        }]
    }"#;

#[test]
fn row_descriptions_import_into_every_table() {
    let ic = import_one(DESCRIBED);
    assert_eq!(ic.collection.variables[0].description, "Where to send");
    let search = request(&ic, "Search");
    assert_eq!(search.headers[0].description, "Trace id");
    assert_eq!(search.params[0].description, "Search text");
    assert_eq!(search.form_data_fields[0].description, "Field a");
    let upload = request(&ic, "Upload");
    assert_eq!(upload.form_data_fields[0].description, "Free text");
    assert_eq!(upload.form_data_fields[1].description, "The image");
}

const PATHED: &str = r#"{
        "info": {"name": "Pathed", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
        "item": [{
            "name": "Get image",
            "request": {
                "method": "GET",
                "url": {
                    "raw": "{{base_url}}/products/:id/images/:image?size=big",
                    "host": ["{{base_url}}"],
                    "path": ["products", ":id", "images", ":image"],
                    "query": [{"key": "size", "value": "big"}],
                    "variable": [
                        {"key": "id", "value": "17", "description": "Product id"},
                        {"key": "image", "value": 3}
                    ]
                }
            }
        }]
    }"#;

#[test]
fn url_path_variables_import_with_their_values_and_descriptions() {
    let ic = import_one(PATHED);
    let get = request(&ic, "Get image");
    assert_eq!(
        kvs(&get.path_variables),
        [("id", "17", true), ("image", "3", true)]
    );
    assert_eq!(get.path_variables[0].description, "Product id");
    assert_eq!(get.url, "{{base_url}}/products/:id/images/:image");
}

#[test]
fn url_path_variables_survive_an_export_and_a_second_import() {
    let once = export(&import_one(PATHED), WITH_SECRETS);
    let exported: Value = serde_json::from_str(&once).unwrap();
    let url = &find_item(&exported["item"], "Get image").unwrap()["request"]["url"];
    assert_eq!(
        url["variable"],
        json!([
            {"key": "id", "value": "17", "description": "Product id"},
            {"key": "image", "value": "3"},
        ])
    );
    let again = import_one(&once);
    assert_eq!(request(&again, "Get image").path_variables.len(), 2);
}

#[test]
fn a_request_without_path_variables_exports_no_variable_list() {
    let exported: Value = serde_json::from_str(&export(&storefront(), WITH_SECRETS)).unwrap();
    assert!(!exported.to_string().contains("\"variable\":[]"));
}

#[test]
fn variable_types_import_and_export() {
    let text = r#"{
            "info": {"name": "Typed", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
            "variable": [
                {"key": "plain", "value": "a", "type": "default"},
                {"key": "token", "value": "s3cret", "type": "secret", "description": "API token"},
                {"key": "loose", "value": "x", "type": "any"}
            ],
            "item": []
        }"#;
    let ic = import_one(text);
    let kinds: Vec<_> = ic.collection.variables.iter().map(|v| v.kind).collect();
    assert_eq!(
        kinds,
        [
            VariableKind::Default,
            VariableKind::Secret,
            VariableKind::Default
        ]
    );

    let exported: Value = serde_json::from_str(&export(&ic, WITH_SECRETS)).unwrap();
    assert_eq!(
        exported["variable"],
        json!([
            {"key": "plain", "value": "a"},
            {"key": "token", "value": "s3cret", "type": "secret", "description": "API token"},
            {"key": "loose", "value": "x"},
        ])
    );
}

#[test]
fn an_export_made_to_share_leaves_a_secret_variable_empty_and_drops_current_values() {
    let mut ic = import_one(
        r#"{"info": {"name": "T"}, "variable": [{"key": "token", "value": "s3cret", "type": "secret"}], "item": []}"#,
    );
    ic.collection.variables[0].current = Some("mine".into());
    let exported: Value = serde_json::from_str(&export(&ic, ExportOptions::default())).unwrap();
    assert_eq!(
        exported["variable"],
        json!([{"key": "token", "value": "", "type": "secret"}])
    );
    assert!(!exported.to_string().contains("mine"));
    let with_secrets: Value = serde_json::from_str(&export(&ic, WITH_SECRETS)).unwrap();
    assert!(
        !with_secrets.to_string().contains("mine"),
        "Postman has no current value to write"
    );
}

#[test]
fn row_descriptions_survive_an_export_and_a_second_import() {
    let once = export(&import_one(DESCRIBED), WITH_SECRETS);
    let exported: Value = serde_json::from_str(&once).unwrap();
    assert_eq!(exported["variable"][0]["description"], "Where to send");
    let search = &find_item(&exported["item"], "Search").unwrap()["request"];
    assert_eq!(search["header"][0]["description"], "Trace id");
    assert_eq!(search["url"]["query"][0]["description"], "Search text");
    assert_eq!(search["body"]["urlencoded"][0]["description"], "Field a");
    let upload = &find_item(&exported["item"], "Upload").unwrap()["request"];
    assert_eq!(upload["body"]["formdata"][1]["description"], "The image");

    let again = import_one(&once);
    assert_eq!(
        request(&again, "Search").params[0].description,
        "Search text"
    );
    assert_eq!(
        request(&again, "Upload").form_data_fields[0].description,
        "Free text"
    );
}

#[test]
fn rows_without_a_description_export_without_the_key() {
    let exported: Value = serde_json::from_str(&export(&storefront(), WITH_SECRETS)).unwrap();
    let text = exported.to_string();
    assert!(!text.contains("\"description\":\"\""));
}

fn strip_ids(mut value: Value) -> Value {
    match &mut value {
        Value::Object(map) => {
            map.remove("_postman_id");
            map.values_mut().for_each(|v| *v = strip_ids(v.take()));
        }
        Value::Array(items) => items.iter_mut().for_each(|v| *v = strip_ids(v.take())),
        _ => {}
    }
    value
}

#[test]
fn what_was_kept_for_a_deleted_request_is_not_written_back() {
    let (_, outcome) = scripted();
    let mut ic = outcome.collections.into_iter().next().unwrap();
    ic.groups[0].requests.retain(|r| r.name != "Get order");
    let exported: Value = serde_json::from_str(&export(&ic, WITH_SECRETS)).unwrap();
    assert!(find_item(&exported["item"], "Get order").is_none());
    assert!(
        !exported.to_string().contains("Found"),
        "its saved example went with it"
    );
}

#[test]
fn a_collection_with_nothing_extra_exports_as_before() {
    let ic = import_one(r#"{"info": {"name": "c"}, "item": []}"#);
    assert!(ic.collection.passthrough.is_empty());
    let exported: Value = serde_json::from_str(&export(&ic, WITH_SECRETS)).unwrap();
    assert!(exported.get("variable").is_none() && exported.get("event").is_none());
}
