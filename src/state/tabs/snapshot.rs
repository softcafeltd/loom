use super::RequestTabState;
use super::body_syntax_for;
use super::form_editor::EditorText;
use crate::domain::{
    model::{AwsSigV4Auth, DigestAuth},
    oauth2::OAuth2Auth,
    request::{ApiKeyLocation, AuthType, BinaryFile, BodyType, FormField, HttpMethod, KeyValue},
};
use crate::message::ResponseTab;
use crate::state::live::LivePanel;
use loom_core::domain::protocol::Protocol;
use loom_core::domain::protocol_options::ProtocolOptions;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct TabSnapshot {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Protocol::is_http")]
    pub protocol: Protocol,
    #[serde(default, skip_serializing_if = "ProtocolOptions::is_default")]
    pub protocol_options: ProtocolOptions,
    pub method: HttpMethod,
    pub url: String,
    pub headers: Vec<KeyValue>,
    pub params: Vec<KeyValue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path_variables: Vec<KeyValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_redirects: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry: Option<loom_core::retry::Retry>,
    pub body_type: BodyType,
    pub body: String,
    #[serde(default)]
    pub graphql_variables: String,
    pub form_fields: Vec<FormField>,
    #[serde(default, skip_serializing_if = "BinaryFile::is_empty")]
    pub binary_file: BinaryFile,
    pub auth_type: AuthType,
    pub bearer_token: String,
    pub basic_user: String,
    pub basic_pass: String,
    pub api_key_name: String,
    pub api_key_value: String,
    pub api_key_location: ApiKeyLocation,
    pub cookie_string: String,
    #[serde(default)]
    pub cookies: Vec<KeyValue>,
    #[serde(default)]
    pub jwt_secret: String,
    #[serde(default)]
    pub jwt_subject: String,
    #[serde(default = "default_jwt_algo")]
    pub jwt_algo: String,
    #[serde(default, skip_serializing_if = "OAuth2Auth::is_default")]
    pub oauth2: OAuth2Auth,
    #[serde(default, skip_serializing_if = "DigestAuth::is_default")]
    pub digest: DigestAuth,
    #[serde(default, skip_serializing_if = "AwsSigV4Auth::is_default")]
    pub aws_sigv4: AwsSigV4Auth,
    pub pre_request_script: String,
    pub test_script: String,
    #[serde(default, skip_serializing_if = "loom_core::checks::Checks::is_empty")]
    pub checks: loom_core::checks::Checks,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<loom_core::example::SavedExample>,
    pub saved_as: Option<(String, String)>,
    #[serde(default)]
    pub active_request_tab: crate::message::RequestTab,
    #[serde(default)]
    pub active_response_tab: crate::message::ResponseTab,
}

fn default_jwt_algo() -> String {
    "HS256".to_owned()
}

impl TabSnapshot {
    pub(crate) fn credentials(&mut self) -> impl Iterator<Item = &mut String> {
        loom_core::secrets::credential_values(
            [
                &mut self.bearer_token,
                &mut self.basic_pass,
                &mut self.api_key_value,
                &mut self.jwt_secret,
                &mut self.cookie_string,
                &mut self.oauth2.access_token,
                &mut self.oauth2.client_secret,
                &mut self.oauth2.password,
                &mut self.digest.pass,
                &mut self.aws_sigv4.secret_key,
                &mut self.aws_sigv4.session_token,
            ],
            &mut self.cookies,
            &mut self.headers,
        )
        .chain(self.protocol_options.credentials())
    }
}

impl From<&RequestTabState> for TabSnapshot {
    fn from(t: &RequestTabState) -> Self {
        Self {
            id: t.id.clone(),
            title: t.title.clone(),
            method: t.method.clone(),
            url: t.url.clone(),
            headers: t.headers.clone(),
            params: t.params.clone(),
            path_variables: t.path_variables.clone(),
            timeout_ms: t.timeout_ms(),
            follow_redirects: t.follow_redirects,
            protocol: t.protocol,
            protocol_options: t.protocol_options.clone(),
            retry: t.retry,
            body_type: t.body_type.clone(),
            body: t.body_editor.content(),
            graphql_variables: t.graphql_variables_editor.content(),
            form_fields: t.form_fields.clone(),
            binary_file: t.binary_file.clone(),
            auth_type: t.auth_type.clone(),
            bearer_token: t.bearer_token.clone(),
            basic_user: t.basic_user.clone(),
            basic_pass: t.basic_pass.clone(),
            api_key_name: t.api_key_name.clone(),
            api_key_value: t.api_key_value.clone(),
            api_key_location: t.api_key_location,
            cookie_string: t.cookie_string.clone(),
            cookies: t.cookies.clone(),
            jwt_secret: t.jwt_secret.clone(),
            jwt_subject: t.jwt_subject.clone(),
            jwt_algo: t.jwt_algo.clone(),
            oauth2: t.oauth2.clone(),
            digest: t.digest.clone(),
            aws_sigv4: t.aws_sigv4.clone(),
            pre_request_script: t.pre_request_editor.content(),
            test_script: t.test_editor.content(),
            checks: t.checks.clone(),
            examples: t.examples.clone(),
            saved_as: t.saved_as.clone(),
            active_request_tab: t.active_request_tab.clone(),
            active_response_tab: match &t.active_response_tab {
                ResponseTab::Events => ResponseTab::Body,
                shown => shown.clone(),
            },
        }
    }
}

impl RequestTabState {
    /// The tab a session snapshot describes, as it was when the app closed.
    pub(crate) fn from_snapshot(snap: TabSnapshot) -> Self {
        let (url, params) = crate::domain::request::reconcile_url_params(&snap.url, &snap.params);
        let body_type = snap.body_type.clone().resolve_form(&snap.form_fields);
        let body_syntax = body_syntax_for(&body_type, &snap.body);
        Self {
            id: snap.id,
            title: snap.title,
            method: snap.method,
            path_variables: crate::domain::request::with_declared_path_variables(
                &snap.url,
                &snap.path_variables,
            ),
            timeout_text: snap.timeout_ms.map(|ms| ms.to_string()).unwrap_or_default(),
            follow_redirects: snap.follow_redirects,
            protocol: snap.protocol,
            live: LivePanel::of(&snap.protocol_options),
            protocol_options: snap.protocol_options,
            retry: snap.retry,
            headers: snap.headers,
            params,
            body_type,
            form_fields: snap.form_fields,
            binary_file: snap.binary_file,
            auth_type: snap.auth_type,
            bearer_token: snap.bearer_token,
            basic_user: snap.basic_user,
            basic_pass: snap.basic_pass,
            api_key_name: snap.api_key_name,
            api_key_value: snap.api_key_value,
            api_key_location: snap.api_key_location,
            cookie_string: snap.cookie_string,
            cookies: snap.cookies,
            jwt_secret: snap.jwt_secret,
            jwt_subject: snap.jwt_subject,
            jwt_algo: snap.jwt_algo,
            oauth2: snap.oauth2,
            digest: snap.digest,
            aws_sigv4: snap.aws_sigv4,
            checks: snap.checks,
            examples: snap.examples,
            saved_as: snap.saved_as,
            active_request_tab: snap.active_request_tab,
            active_response_tab: snap.active_response_tab,
            ..Self::from_parts(EditorText {
                url,
                body: &snap.body,
                body_syntax,
                graphql_variables: &snap.graphql_variables,
                pre_request_script: &snap.pre_request_script,
                test_script: &snap.test_script,
            })
        }
    }
}

#[cfg(test)]
mod session_round_trip_tests {
    use super::*;
    use crate::state::tabs::text_view::make_code_editor;

    fn restore(raw_body: &str) -> String {
        let mut tab = RequestTabState::new();
        tab.body_editor = make_code_editor(raw_body, "json");
        let snap: TabSnapshot = (&tab).into();
        let encoded = serde_json::to_string(&snap).unwrap();
        let decoded: TabSnapshot = serde_json::from_str(&encoded).unwrap();
        let restored = make_code_editor(&decoded.body, "json");
        restored.content()
    }

    #[test]
    fn pretty_json_survives_session_round_trip() {
        let raw = "{\n  \"name\": \"anime\",\n  \"tags\": [\"a\", \"b\"],\n  \"n\": 42\n}";
        assert_eq!(restore(raw), raw);
    }

    #[test]
    fn minified_json_survives_session_round_trip() {
        let raw = "{\"name\":\"anime\",\"tags\":[\"a\",\"b\"],\"n\":42}";
        assert_eq!(restore(raw), raw);
    }

    #[test]
    fn json_with_escapes_survives_session_round_trip() {
        let raw = "{\n  \"body\": \"line1\\nline2\",\n  \"q\": \"say \\\"hi\\\"\"\n}";
        assert_eq!(restore(raw), raw);
    }

    #[test]
    fn crlf_body_survives_session_round_trip() {
        let raw = "{\r\n  \"a\": 1\r\n}";
        assert_eq!(restore(raw), raw);
    }
}
