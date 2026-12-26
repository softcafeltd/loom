//! Which saved values are credentials, so a shared file can leave them out.

use std::borrow::Cow;

use serde_json::Value;

use crate::domain::collection::SavedRequest;
use crate::domain::group::{ImportedCollection, ImportedGroup};
use crate::domain::model::AuthSettings;
use crate::domain::request::KeyValue;
use crate::domain::variable::{Variable, VariableKind};
use crate::template::is_only_placeholders;

/// Whether `value` is a credential to leave out of a shared file. A value
/// that is only `{{variable}}` placeholders names where the secret is kept
/// rather than holding it, so it isn't one, and neither is JSON whose values
/// all are.
pub fn is_secret_value(value: &str) -> bool {
    if value.trim().is_empty() || is_only_placeholders(value) {
        return false;
    }
    match serde_json::from_str(value) {
        Ok(json @ (Value::Object(_) | Value::Array(_))) => holds_secret(&json),
        _ => true,
    }
}

fn holds_secret(json: &Value) -> bool {
    match json {
        Value::Object(fields) => fields.values().any(holds_secret),
        Value::Array(items) => items.iter().any(holds_secret),
        Value::String(text) => !text.trim().is_empty() && !is_only_placeholders(text),
        Value::Number(_) => true,
        Value::Null | Value::Bool(_) => false,
    }
}

/// Header rows whose value is a credential, matched case-insensitively.
pub const CREDENTIAL_HEADERS: [&str; 6] = [
    "Authorization",
    "Proxy-Authorization",
    "Cookie",
    "X-Api-Key",
    "Api-Key",
    "X-Auth-Token",
];

/// A value inside a saved item. The name tells it from the item's other
/// values and is part of how it is encrypted, so names never change.
pub struct Field<'a> {
    pub name: Cow<'static, str>,
    pub value: &'a mut String,
}

impl<'a> Field<'a> {
    pub fn new(name: impl Into<Cow<'static, str>>, value: &'a mut String) -> Self {
        Self {
            name: name.into(),
            value,
        }
    }
}

fn row_values<'a>(
    list: &'static str,
    rows: &'a mut [KeyValue],
    is_chosen: fn(&KeyValue) -> bool,
) -> impl Iterator<Item = Field<'a>> {
    rows.iter_mut()
        .enumerate()
        .filter(move |(_, row)| is_chosen(row))
        .map(move |(index, row)| Field::new(format!("{list}/{index}"), &mut row.value))
}

pub fn is_credential_header(name: &str) -> bool {
    CREDENTIAL_HEADERS
        .iter()
        .any(|known| known.eq_ignore_ascii_case(name.trim()))
}

pub fn request_credentials(request: &mut SavedRequest) -> impl Iterator<Item = &mut String> {
    request_credential_fields(request).map(|field| field.value)
}

pub fn request_credential_fields(request: &mut SavedRequest) -> impl Iterator<Item = Field<'_>> {
    let options = &mut request.protocol_options;
    [
        Field::new("bearer_token", &mut request.bearer_token),
        Field::new("basic_pass", &mut request.basic_pass),
        Field::new("api_key_value", &mut request.api_key_value),
        Field::new("jwt_secret", &mut request.jwt_secret),
        Field::new("cookie_string", &mut request.cookie_string),
        Field::new("oauth2/access_token", &mut request.oauth2.access_token),
        Field::new("oauth2/client_secret", &mut request.oauth2.client_secret),
        Field::new("oauth2/password", &mut request.oauth2.password),
        Field::new("oauth2/refresh_token", &mut request.oauth2.refresh_token),
        Field::new("digest/pass", &mut request.digest.pass),
        Field::new("aws_sigv4/secret_key", &mut request.aws_sigv4.secret_key),
        Field::new(
            "aws_sigv4/session_token",
            &mut request.aws_sigv4.session_token,
        ),
        Field::new("socket_io/auth", &mut options.socket_io.auth),
        Field::new("mqtt/password", &mut options.mqtt.password),
    ]
    .into_iter()
    .chain(row_values("cookies", &mut request.cookies, |_| true))
    .chain(row_values("headers", &mut request.headers, |row| {
        is_credential_header(&row.key)
    }))
}

/// What `request` sends and what its saved examples hold: often personal or
/// business data, though not a credential.
pub fn request_content_fields(request: &mut SavedRequest) -> impl Iterator<Item = Field<'_>> {
    let options = &mut request.protocol_options;
    let mut fields = vec![
        Field::new("body", &mut request.body),
        Field::new("graphql_variables", &mut request.graphql_variables),
        Field::new("socket_io/emit_args", &mut options.socket_io.emit_args),
        Field::new("mqtt/publish", &mut options.mqtt.publish.payload),
    ];
    if let Some(will) = &mut options.mqtt.will {
        fields.push(Field::new("mqtt/will", &mut will.payload));
    }
    if let Some(data) = &mut request.binary_file.file_data {
        fields.push(Field::new("binary_file", data));
    }
    for (index, field) in request.form_data_fields.iter_mut().enumerate() {
        fields.push(Field::new(format!("form/{index}"), &mut field.value));
        if let Some(data) = &mut field.file_data {
            fields.push(Field::new(format!("form/{index}/file"), data));
        }
    }
    for (index, example) in request.examples.iter_mut().enumerate() {
        fields.push(Field::new(
            format!("examples/{index}/body"),
            &mut example.body,
        ));
        for (header, (_, value)) in example.headers.iter_mut().enumerate() {
            fields.push(Field::new(
                format!("examples/{index}/headers/{header}"),
                value,
            ));
        }
    }
    fields.into_iter()
}

pub fn auth_credentials(auth: &mut AuthSettings) -> impl Iterator<Item = &mut String> {
    auth_credential_fields(auth).map(|field| field.value)
}

pub fn auth_credential_fields(auth: &mut AuthSettings) -> impl Iterator<Item = Field<'_>> {
    [
        Field::new("bearer/token", &mut auth.bearer.token),
        Field::new("basic/pass", &mut auth.basic.pass),
        Field::new("api_key/value", &mut auth.api_key.value),
        Field::new("jwt/secret", &mut auth.jwt.secret),
        Field::new("cookie/cookies", &mut auth.cookie.cookies),
        Field::new("oauth2/access_token", &mut auth.oauth2.access_token),
        Field::new("oauth2/client_secret", &mut auth.oauth2.client_secret),
        Field::new("oauth2/password", &mut auth.oauth2.password),
        Field::new("oauth2/refresh_token", &mut auth.oauth2.refresh_token),
        Field::new("digest/pass", &mut auth.digest.pass),
        Field::new("aws_sigv4/secret_key", &mut auth.aws_sigv4.secret_key),
        Field::new("aws_sigv4/session_token", &mut auth.aws_sigv4.session_token),
    ]
    .into_iter()
}

pub fn variable_credentials(variables: &mut [Variable]) -> impl Iterator<Item = &mut String> {
    variable_credential_fields(variables).map(|field| field.value)
}

pub fn variable_credential_fields(variables: &mut [Variable]) -> impl Iterator<Item = Field<'_>> {
    variables
        .iter_mut()
        .enumerate()
        .filter(|(_, variable)| variable.kind == VariableKind::Secret)
        .flat_map(|(index, variable)| {
            let current = variable.current.as_mut();
            [Field::new(format!("{index}/value"), &mut variable.value)]
                .into_iter()
                .chain(current.map(|value| Field::new(format!("{index}/current"), value)))
        })
}

/// Blanks every credential [`is_secret_value`] flags in `request`: the
/// bearer token, Basic password, API key value, JWT secret and Cookie auth
/// string whichever auth is active, every cookie row's value, and the value
/// of each [`CREDENTIAL_HEADERS`] row. Names, enabled flags and row order
/// stay. Params are left alone: a credential can't be told from their names.
pub fn strip_secrets(request: &mut SavedRequest) {
    blank_secrets(request_credentials(request));
}

/// Blanks the credentials of every scheme `auth` holds, as [`strip_secrets`]
/// does for a request.
pub fn strip_auth_secrets(auth: &mut AuthSettings) {
    blank_secrets(auth_credentials(auth));
}

fn blank_secrets<'a>(values: impl Iterator<Item = &'a mut String>) {
    for value in values {
        if is_secret_value(value) {
            value.clear();
        }
    }
}

/// Leaves out of `variables` what a shared file must not carry: every
/// current value, which belongs to this machine, and the initial value of a
/// secret variable.
pub fn strip_variable_secrets(variables: &mut [Variable]) {
    for variable in variables {
        variable.current = None;
        if variable.kind == VariableKind::Secret && is_secret_value(&variable.value) {
            variable.value.clear();
        }
    }
}

/// [`strip_secrets`] for every request in `collection`, folders included, and
/// [`strip_variable_secrets`] for its variables.
pub fn strip_collection_secrets(collection: &mut ImportedCollection) {
    strip_variable_secrets(&mut collection.collection.variables);
    strip_auth_secrets(&mut collection.collection.auth);
    collection.requests.iter_mut().for_each(strip_secrets);
    collection.groups.iter_mut().for_each(strip_group_secrets);
}

fn strip_group_secrets(group: &mut ImportedGroup) {
    strip_auth_secrets(&mut group.auth);
    group.requests.iter_mut().for_each(strip_secrets);
    group.groups.iter_mut().for_each(strip_group_secrets);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_of_encrypted_fields_stay_as_they_were_saved() {
        use crate::example::{ExampleMock, SavedExample};
        let mut request = SavedRequest::new_in("c".into(), "r".into());
        request.cookies = vec![row("sid", "1", true)];
        request.headers = vec![row("Accept", "a", true), row("Cookie", "b", true)];
        request.examples = vec![SavedExample {
            id: "e".into(),
            name: "e".into(),
            status: 200,
            status_text: String::new(),
            headers: vec![("a".into(), "b".into())],
            body: String::new(),
            saved_at: 0,
            mock: ExampleMock::default(),
        }];
        let mut names: Vec<_> = request_credential_fields(&mut request)
            .map(|field| field.name.into_owned())
            .collect();
        names.extend(request_content_fields(&mut request).map(|field| field.name.into_owned()));
        assert_eq!(
            names.join(" "),
            "bearer_token basic_pass api_key_value jwt_secret cookie_string oauth2/access_token \
             oauth2/client_secret oauth2/password oauth2/refresh_token digest/pass aws_sigv4/secret_key \
             aws_sigv4/session_token socket_io/auth mqtt/password cookies/0 headers/1 \
             body graphql_variables socket_io/emit_args mqtt/publish \
             examples/0/body examples/0/headers/0"
        );
        let names: Vec<_> = auth_credential_fields(&mut AuthSettings::default())
            .map(|field| field.name.into_owned())
            .collect();
        assert_eq!(
            names.join(" "),
            "bearer/token basic/pass api_key/value jwt/secret cookie/cookies oauth2/access_token \
             oauth2/client_secret oauth2/password oauth2/refresh_token digest/pass aws_sigv4/secret_key \
             aws_sigv4/session_token"
        );
    }

    fn row(key: &str, value: &str, enabled: bool) -> KeyValue {
        KeyValue {
            id: key.into(),
            key: key.into(),
            value: value.into(),
            enabled,
            description: String::new(),
        }
    }

    fn rows(rows: &[KeyValue]) -> Vec<(&str, &str, bool)> {
        rows.iter()
            .map(|r| (r.key.as_str(), r.value.as_str(), r.enabled))
            .collect()
    }

    fn variable(key: &str, value: &str, kind: VariableKind, current: Option<&str>) -> Variable {
        Variable {
            key: key.into(),
            value: value.into(),
            kind,
            current: current.map(str::to_owned),
            ..Variable::new_empty()
        }
    }

    #[test]
    fn json_is_a_secret_when_one_of_its_values_is() {
        assert!(!is_secret_value(
            r#"{"token": "{{token}}", "v": [true, null, ""]}"#
        ));
        assert!(is_secret_value(r#"{"token": "{{token}}", "user": "bob"}"#));
        assert!(is_secret_value(r#"{"pin": 1234}"#));
        assert!(is_secret_value(r#"{"token": abc"#));
    }

    #[test]
    fn a_socket_io_auth_payload_is_stripped_like_any_credential() {
        let mut request = SavedRequest::new_in("c".into(), "r".into());
        request.protocol_options.socket_io.namespace = "/chat".into();
        request.protocol_options.socket_io.auth = r#"{"token":"abc"}"#.into();
        strip_secrets(&mut request);
        assert_eq!(request.protocol_options.socket_io.auth, "");
        assert_eq!(request.protocol_options.socket_io.namespace, "/chat");
    }

    #[test]
    fn a_shared_file_loses_current_values_and_secret_initial_values() {
        let mut variables = vec![
            variable(
                "plain",
                "https://a.test",
                VariableKind::Default,
                Some("http://localhost"),
            ),
            variable("token", "s3cret", VariableKind::Secret, Some("mine")),
            variable("ref", "{{vault_token}}", VariableKind::Secret, None),
        ];
        strip_variable_secrets(&mut variables);
        let seen: Vec<(&str, &str, Option<&str>)> = variables
            .iter()
            .map(|v| (v.key.as_str(), v.value.as_str(), v.current.as_deref()))
            .collect();
        assert_eq!(
            seen,
            [
                ("plain", "https://a.test", None),
                ("token", "", None),
                ("ref", "{{vault_token}}", None),
            ]
        );
    }

    #[test]
    fn placeholders_are_references_not_secrets() {
        assert!(is_secret_value("hunter2"));
        assert!(is_secret_value("Bearer {{token}}"));
        assert!(is_secret_value("{{user}}:{{pass}}"));
        assert!(!is_secret_value("{{token}}"));
        assert!(!is_secret_value(" {{a}}{{b}} "));
        assert!(!is_secret_value(""));
    }

    #[test]
    fn every_credential_is_blanked_and_references_are_kept() {
        let mut request = SavedRequest::new_in("c".into(), "r".into());
        request.bearer_token = "t0k".into();
        request.basic_user = "admin".into();
        request.basic_pass = "{{password}}".into();
        request.api_key_name = "X-Key".into();
        request.api_key_value = "k3y".into();
        request.jwt_secret = "signing".into();
        request.jwt_subject = "user-1".into();
        request.cookie_string = "sid=abc".into();
        request.oauth2.refresh_token = "refresh-me".into();

        strip_secrets(&mut request);

        assert_eq!(request.oauth2.refresh_token, "");

        assert_eq!(request.bearer_token, "");
        assert_eq!(request.basic_pass, "{{password}}");
        assert_eq!(request.api_key_value, "");
        assert_eq!(request.jwt_secret, "");
        assert_eq!(request.cookie_string, "");
        assert_eq!(
            (
                request.basic_user.as_str(),
                request.api_key_name.as_str(),
                request.jwt_subject.as_str()
            ),
            ("admin", "X-Key", "user-1")
        );
    }

    #[test]
    fn oauth2_credentials_are_blanked_but_the_endpoint_and_client_id_stay() {
        let mut request = SavedRequest::new_in("c".into(), "r".into());
        request.oauth2.access_token = "tok".into();
        request.oauth2.client_secret = "shh".into();
        request.oauth2.password = "{{pw}}".into();
        request.oauth2.client_id = "id".into();
        request.oauth2.token_url = "https://auth.test/token".into();

        strip_secrets(&mut request);

        assert_eq!(request.oauth2.access_token, "");
        assert_eq!(request.oauth2.client_secret, "");
        assert_eq!(request.oauth2.password, "{{pw}}");
        assert_eq!(request.oauth2.client_id, "id");
        assert_eq!(request.oauth2.token_url, "https://auth.test/token");
    }

    #[test]
    fn digest_and_aws_secrets_are_blanked_but_names_and_scope_stay() {
        let mut request = SavedRequest::new_in("c".into(), "r".into());
        request.digest.user = "bob".into();
        request.digest.pass = "pw".into();
        request.aws_sigv4.access_key = "AKID".into();
        request.aws_sigv4.secret_key = "sk".into();
        request.aws_sigv4.session_token = "{{token}}".into();
        request.aws_sigv4.region = "us-east-1".into();
        request.aws_sigv4.service = "s3".into();

        strip_secrets(&mut request);

        assert_eq!(request.digest.pass, "");
        assert_eq!(request.digest.user, "bob");
        assert_eq!(request.aws_sigv4.secret_key, "");
        assert_eq!(request.aws_sigv4.session_token, "{{token}}");
        assert_eq!(request.aws_sigv4.access_key, "AKID");
        assert_eq!(request.aws_sigv4.region, "us-east-1");
        assert_eq!(request.aws_sigv4.service, "s3");

        let mut auth = AuthSettings::default();
        auth.digest.pass = "pw".into();
        auth.aws_sigv4.secret_key = "sk".into();
        strip_auth_secrets(&mut auth);
        assert_eq!(
            (
                auth.digest.pass.as_str(),
                auth.aws_sigv4.secret_key.as_str()
            ),
            ("", "")
        );
    }

    #[test]
    fn collection_and_folder_auth_is_stripped_in_a_shared_file() {
        let mut tree = crate::domain::group::ImportedCollection {
            collection: crate::domain::collection::Collection::new("c".into()),
            requests: Vec::new(),
            groups: vec![ImportedGroup {
                id: "g".into(),
                parent_id: "c".into(),
                parent_is_collection: true,
                name: "g".into(),
                sort_order: 0,
                auth: AuthSettings::default(),
                requests: Vec::new(),
                groups: Vec::new(),
            }],
            flows: Vec::new(),
        };
        tree.collection.auth.bearer.token = "root".into();
        tree.groups[0].auth.basic.pass = "folder".into();
        tree.groups[0].auth.basic.user = "ada".into();

        strip_collection_secrets(&mut tree);

        assert_eq!(tree.collection.auth.bearer.token, "");
        assert_eq!(tree.groups[0].auth.basic.pass, "");
        assert_eq!(tree.groups[0].auth.basic.user, "ada");
    }

    #[test]
    fn credential_headers_and_cookie_rows_lose_their_values_in_place() {
        let mut request = SavedRequest::new_in("c".into(), "r".into());
        request.headers = vec![
            row("authorization", "Bearer t0k", true),
            row("X-Tag", "keep-me", true),
            row("Proxy-Authorization", "Basic eHk=", false),
            row("COOKIE", "sid=1", true),
            row("x-api-key", "k3y", true),
            row("Api-Key", "{{api_key}}", true),
            row("X-Auth-Token", "tok", true),
            row("X-Api-Key-Id", "not-a-secret-name", true),
        ];
        request.cookies = vec![row("session", "abc", true), row("csrf", "{{csrf}}", false)];
        request.params = vec![row("token", "in-a-param", true)];

        strip_secrets(&mut request);

        assert_eq!(
            rows(&request.headers),
            [
                ("authorization", "", true),
                ("X-Tag", "keep-me", true),
                ("Proxy-Authorization", "", false),
                ("COOKIE", "", true),
                ("x-api-key", "", true),
                ("Api-Key", "{{api_key}}", true),
                ("X-Auth-Token", "", true),
                ("X-Api-Key-Id", "not-a-secret-name", true),
            ]
        );
        assert_eq!(
            rows(&request.cookies),
            [("session", "", true), ("csrf", "{{csrf}}", false)]
        );
        assert_eq!(rows(&request.params), [("token", "in-a-param", true)]);
    }
}
