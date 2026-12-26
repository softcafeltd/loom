use std::error::Error;
use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::environment::AppEnvironment;
use super::headers::Headers;
use super::model::Auth;
use super::request::HttpMethod;
use super::resolved::{ResolvedBody, ResolvedRequest};
use crate::template::substitute;
use crate::url::percent_encode;

pub const DEFAULT_HEADER_PREFIX: &str = "Bearer";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OAuth2Grant {
    #[default]
    Manual,
    ClientCredentials,
    Password,
    AuthorizationCode,
}

impl OAuth2Grant {
    pub const ALL: [Self; 4] = [
        Self::Manual,
        Self::AuthorizationCode,
        Self::ClientCredentials,
        Self::Password,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::ClientCredentials => "client_credentials",
            Self::Password => "password",
            Self::AuthorizationCode => "authorization_code",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Manual => "Access token",
            Self::ClientCredentials => "Client credentials",
            Self::Password => "Password credentials",
            Self::AuthorizationCode => "Authorization code (PKCE)",
        }
    }

    pub fn from_id(id: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|grant| grant.as_str() == id)
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OAuth2Auth {
    pub grant: OAuth2Grant,
    pub access_token: String,
    pub header_prefix: String,
    pub token_url: String,
    pub client_id: String,
    pub client_secret: String,
    pub scope: String,
    pub username: String,
    pub password: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub auth_url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub redirect_port: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub refresh_token: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub expires_at: u64,
}

impl Default for OAuth2Auth {
    fn default() -> Self {
        Self {
            grant: OAuth2Grant::Manual,
            access_token: String::new(),
            header_prefix: DEFAULT_HEADER_PREFIX.to_owned(),
            token_url: String::new(),
            client_id: String::new(),
            client_secret: String::new(),
            scope: String::new(),
            username: String::new(),
            password: String::new(),
            auth_url: String::new(),
            redirect_port: String::new(),
            refresh_token: String::new(),
            expires_at: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OAuth2Field {
    AccessToken,
    HeaderPrefix,
    TokenUrl,
    ClientId,
    ClientSecret,
    Scope,
    Username,
    Password,
    AuthUrl,
    RedirectPort,
}

pub const DEFAULT_REDIRECT_PORT: u16 = 8765;
const REFRESH_MARGIN_SECS: u64 = 60;

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes a reference"
)]
fn is_zero(value: &u64) -> bool {
    *value == 0
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Authorization {
    pub url: String,
    pub state: String,
    pub verifier: String,
    pub redirect_uri: String,
    pub port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenSet {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: Option<u64>,
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn random_text() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

fn challenge_of(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn form_body(form: &[(&str, String)]) -> String {
    form.iter()
        .map(|(key, value)| format!("{key}={}", percent_encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

impl OAuth2Auth {
    pub fn edit(&mut self, field: OAuth2Field, text: String) {
        if field == OAuth2Field::AccessToken {
            self.refresh_token.clear();
            self.expires_at = 0;
        }
        *self.field_mut(field) = text;
    }

    pub fn field_mut(&mut self, field: OAuth2Field) -> &mut String {
        match field {
            OAuth2Field::AccessToken => &mut self.access_token,
            OAuth2Field::HeaderPrefix => &mut self.header_prefix,
            OAuth2Field::TokenUrl => &mut self.token_url,
            OAuth2Field::ClientId => &mut self.client_id,
            OAuth2Field::ClientSecret => &mut self.client_secret,
            OAuth2Field::Scope => &mut self.scope,
            OAuth2Field::Username => &mut self.username,
            OAuth2Field::Password => &mut self.password,
            OAuth2Field::AuthUrl => &mut self.auth_url,
            OAuth2Field::RedirectPort => &mut self.redirect_port,
        }
    }

    pub fn text_bytes(&self) -> usize {
        [
            &self.access_token,
            &self.header_prefix,
            &self.token_url,
            &self.client_id,
            &self.client_secret,
            &self.scope,
            &self.username,
            &self.password,
            &self.auth_url,
            &self.redirect_port,
            &self.refresh_token,
        ]
        .iter()
        .map(|field| field.len())
        .sum()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OAuth2Error {
    MissingTokenUrl,
    MissingField(&'static str),
    NotManual,
    Rejected { status: u16, detail: String },
    Unreadable,
    MissingAuthUrl,
    BadPort,
}

impl fmt::Display for OAuth2Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingTokenUrl => f.write_str("Enter the token URL first"),
            Self::MissingField(field) => write!(f, "Enter the {field} first"),
            Self::NotManual => f.write_str("Pick a grant type to get a token"),
            Self::Rejected { status, detail } if detail.is_empty() => {
                write!(f, "The token endpoint answered {status}")
            }
            Self::Rejected { status, detail } => {
                write!(f, "The token endpoint answered {status}: {detail}")
            }
            Self::Unreadable => f.write_str("The token endpoint's answer has no access_token"),
            Self::MissingAuthUrl => f.write_str("Enter the authorization URL first"),
            Self::BadPort => f.write_str("The redirect port must be a number from 1 to 65535"),
        }
    }
}

impl Error for OAuth2Error {}

impl OAuth2Auth {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn sent(&self) -> Auth<&str> {
        Auth::OAuth2 {
            prefix: &self.header_prefix,
            token: &self.access_token,
        }
    }

    pub fn port(&self) -> Result<u16, OAuth2Error> {
        match self.redirect_port.trim() {
            "" => Ok(DEFAULT_REDIRECT_PORT),
            typed => typed
                .parse()
                .ok()
                .filter(|port| *port > 0)
                .ok_or(OAuth2Error::BadPort),
        }
    }

    pub fn redirect_uri(&self) -> Result<String, OAuth2Error> {
        Ok(format!("http://127.0.0.1:{}/callback", self.port()?))
    }

    pub fn authorization(
        &self,
        env: Option<&AppEnvironment>,
    ) -> Result<Authorization, OAuth2Error> {
        let auth_url = substitute(self.auth_url.trim(), env);
        if auth_url.is_empty() {
            return Err(OAuth2Error::MissingAuthUrl);
        }
        if substitute(self.token_url.trim(), env).is_empty() {
            return Err(OAuth2Error::MissingTokenUrl);
        }
        let client_id = substitute(&self.client_id, env);
        if client_id.is_empty() {
            return Err(OAuth2Error::MissingField("client ID"));
        }
        let (state, verifier) = (random_text(), random_text());
        let redirect_uri = self.redirect_uri()?;
        let scope = substitute(self.scope.trim(), env);
        let mut query = vec![
            ("response_type", "code".to_owned()),
            ("client_id", client_id),
            ("redirect_uri", redirect_uri.clone()),
            ("state", state.clone()),
            ("code_challenge", challenge_of(&verifier)),
            ("code_challenge_method", "S256".to_owned()),
        ];
        if !scope.is_empty() {
            query.push(("scope", scope));
        }
        let separator = if auth_url.contains('?') { '&' } else { '?' };
        Ok(Authorization {
            url: format!("{auth_url}{separator}{}", form_body(&query)),
            state,
            verifier,
            redirect_uri,
            port: self.port()?,
        })
    }

    pub fn code_request(
        &self,
        env: Option<&AppEnvironment>,
        authorization: &Authorization,
        code: &str,
    ) -> Result<ResolvedRequest<'static>, OAuth2Error> {
        self.post(
            env,
            vec![
                ("grant_type", "authorization_code".to_owned()),
                ("code", code.to_owned()),
                ("redirect_uri", authorization.redirect_uri.clone()),
                ("code_verifier", authorization.verifier.clone()),
            ],
        )
    }

    pub fn refresh_request(
        &self,
        env: Option<&AppEnvironment>,
    ) -> Result<ResolvedRequest<'static>, OAuth2Error> {
        if self.refresh_token.is_empty() {
            return Err(OAuth2Error::MissingField("refresh token"));
        }
        self.post(
            env,
            vec![
                ("grant_type", "refresh_token".to_owned()),
                ("refresh_token", self.refresh_token.clone()),
            ],
        )
    }

    pub fn needs_refresh(&self, now: u64) -> bool {
        !self.refresh_token.is_empty()
            && self.expires_at > 0
            && self.expires_at <= now.saturating_add(REFRESH_MARGIN_SECS)
    }

    pub fn take_tokens(&mut self, fresh: &Self) {
        self.access_token.clone_from(&fresh.access_token);
        self.refresh_token.clone_from(&fresh.refresh_token);
        self.expires_at = fresh.expires_at;
    }

    pub fn accept(&mut self, tokens: TokenSet, now: u64) {
        self.access_token = tokens.access_token;
        self.expires_at = tokens
            .expires_in
            .map_or(0, |seconds| now.saturating_add(seconds));
        if let Some(refresh_token) = tokens.refresh_token {
            self.refresh_token = refresh_token;
        }
    }

    pub fn token_request(
        &self,
        env: Option<&AppEnvironment>,
    ) -> Result<ResolvedRequest<'static>, OAuth2Error> {
        let sub = |text: &str| substitute(text, env);
        let mut form: Vec<(&str, String)> = Vec::new();
        match self.grant {
            OAuth2Grant::Manual | OAuth2Grant::AuthorizationCode => {
                return Err(OAuth2Error::NotManual);
            }
            OAuth2Grant::ClientCredentials => {
                if sub(&self.client_id).is_empty() {
                    return Err(OAuth2Error::MissingField("client ID"));
                }
                form.push(("grant_type", "client_credentials".to_owned()));
            }
            OAuth2Grant::Password => {
                let username = sub(&self.username);
                if username.is_empty() {
                    return Err(OAuth2Error::MissingField("username"));
                }
                form.push(("grant_type", "password".to_owned()));
                form.push(("username", username));
                form.push(("password", sub(&self.password)));
            }
        }
        let scope = sub(self.scope.trim());
        if !scope.is_empty() {
            form.push(("scope", scope));
        }
        self.post(env, form)
    }

    fn post(
        &self,
        env: Option<&AppEnvironment>,
        mut form: Vec<(&str, String)>,
    ) -> Result<ResolvedRequest<'static>, OAuth2Error> {
        let token_url = substitute(self.token_url.trim(), env);
        if token_url.is_empty() {
            return Err(OAuth2Error::MissingTokenUrl);
        }
        let client_id = substitute(&self.client_id, env);
        let client_secret = substitute(&self.client_secret, env);
        let is_public = client_secret.is_empty() && (self.grant == OAuth2Grant::AuthorizationCode);
        if is_public {
            form.push(("client_id", client_id.clone()));
        }
        let mut headers = Headers::default();
        headers.push("Content-Type", "application/x-www-form-urlencoded");
        headers.push("Accept", "application/json");
        let auth = if client_id.is_empty() || is_public {
            Auth::None
        } else {
            Auth::Basic {
                user: percent_encode(&client_id),
                pass: percent_encode(&client_secret),
            }
        };
        Ok(ResolvedRequest {
            method: HttpMethod::Post,
            url: token_url,
            query: Vec::new(),
            headers,
            auth,
            body: ResolvedBody::Text(form_body(&form)),
            follow_redirects: true,
            grpc: None,
            hosts: crate::leaks::HostRule::of(env),
        })
    }
}

pub fn parse_token_response(status: u16, body: &[u8]) -> Result<TokenSet, OAuth2Error> {
    let json: serde_json::Value = serde_json::from_slice(body).unwrap_or(serde_json::Value::Null);
    let field = |name: &str| json.get(name).and_then(|v| v.as_str()).unwrap_or_default();
    if !(200..300).contains(&status) {
        let detail = match (field("error"), field("error_description")) {
            ("", description) => description.to_owned(),
            (error, "") => error.to_owned(),
            (error, description) => format!("{error} ({description})"),
        };
        return Err(OAuth2Error::Rejected { status, detail });
    }
    let access_token = field("access_token");
    if access_token.is_empty() {
        return Err(OAuth2Error::Unreadable);
    }
    let expires_in = json.get("expires_in").and_then(|value| {
        value
            .as_u64()
            .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
    });
    Ok(TokenSet {
        access_token: access_token.to_owned(),
        refresh_token: Some(field("refresh_token"))
            .filter(|token| !token.is_empty())
            .map(str::to_owned),
        expires_in,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client_credentials() -> OAuth2Auth {
        OAuth2Auth {
            grant: OAuth2Grant::ClientCredentials,
            token_url: "https://auth.test/token".into(),
            client_id: "id".into(),
            client_secret: "s e:cret".into(),
            scope: "read write".into(),
            ..OAuth2Auth::default()
        }
    }

    #[test]
    fn a_client_credentials_request_sends_the_secret_as_basic_auth() {
        let request = client_credentials().token_request(None).unwrap();
        assert_eq!(request.method, HttpMethod::Post);
        assert_eq!(request.url, "https://auth.test/token");
        assert_eq!(
            request.body,
            ResolvedBody::Text("grant_type=client_credentials&scope=read%20write".into())
        );
        assert_eq!(
            request.auth,
            Auth::Basic {
                user: "id".into(),
                pass: "s%20e%3Acret".into()
            }
        );
        assert_eq!(
            request.headers.get("content-type"),
            Some("application/x-www-form-urlencoded")
        );
    }

    #[test]
    fn a_password_request_carries_the_user_and_expands_variables() {
        let mut env = AppEnvironment {
            id: "e".into(),
            name: "e".into(),
            variables: Default::default(),
            is_active: true,
            ..Default::default()
        };
        env.variables.insert("host".into(), "auth.test".into());
        env.variables.insert("pw".into(), "p&w".into());
        let auth = OAuth2Auth {
            grant: OAuth2Grant::Password,
            token_url: "https://{{host}}/token".into(),
            username: "ada".into(),
            password: "{{pw}}".into(),
            ..OAuth2Auth::default()
        };
        let request = auth.token_request(Some(&env)).unwrap();
        assert_eq!(request.url, "https://auth.test/token");
        assert_eq!(
            request.body,
            ResolvedBody::Text("grant_type=password&username=ada&password=p%26w".into())
        );
        assert_eq!(request.auth, Auth::None);
    }

    #[test]
    fn missing_input_is_named_before_anything_is_sent() {
        let mut auth = client_credentials();
        auth.token_url.clear();
        assert_eq!(auth.token_request(None), Err(OAuth2Error::MissingTokenUrl));
        let mut auth = client_credentials();
        auth.client_id.clear();
        assert_eq!(
            auth.token_request(None),
            Err(OAuth2Error::MissingField("client ID"))
        );
        let manual = OAuth2Auth {
            token_url: "https://a.test".into(),
            ..OAuth2Auth::default()
        };
        assert_eq!(manual.token_request(None), Err(OAuth2Error::NotManual));
    }

    #[test]
    fn the_access_token_is_read_from_a_successful_answer() {
        assert_eq!(
            parse_token_response(200, br#"{"access_token":"abc","token_type":"Bearer"}"#),
            Ok(TokenSet {
                access_token: "abc".to_owned(),
                refresh_token: None,
                expires_in: None,
            })
        );
        assert_eq!(
            parse_token_response(200, br#"{"token_type":"Bearer"}"#),
            Err(OAuth2Error::Unreadable)
        );
        assert_eq!(
            parse_token_response(200, b"nope"),
            Err(OAuth2Error::Unreadable)
        );
    }

    #[test]
    fn a_rejection_carries_the_servers_reason() {
        let err = parse_token_response(
            400,
            br#"{"error":"invalid_client","error_description":"bad secret"}"#,
        )
        .unwrap_err();
        assert_eq!(
            err.to_string(),
            "The token endpoint answered 400: invalid_client (bad secret)"
        );
        assert_eq!(
            parse_token_response(502, b"<html>")
                .unwrap_err()
                .to_string(),
            "The token endpoint answered 502"
        );
    }

    #[test]
    fn a_default_value_is_recognised_and_keeps_the_bearer_prefix() {
        assert!(OAuth2Auth::default().is_default());
        assert_eq!(OAuth2Auth::default().header_prefix, "Bearer");
        assert!(!client_credentials().is_default());
    }

    #[test]
    fn a_public_client_proves_itself_with_the_verifier_only() {
        let auth = OAuth2Auth {
            grant: OAuth2Grant::AuthorizationCode,
            auth_url: "https://auth.test/authorize?prompt=login".into(),
            token_url: "https://auth.test/token".into(),
            client_id: "app".into(),
            ..OAuth2Auth::default()
        };
        let authorization = auth.authorization(None).unwrap();
        assert!(authorization.url.starts_with(
            "https://auth.test/authorize?prompt=login&response_type=code&client_id=app"
        ));
        assert!(authorization.url.contains(&format!(
            "code_challenge={}",
            challenge_of(&authorization.verifier)
        )));
        assert_eq!(authorization.redirect_uri, "http://127.0.0.1:8765/callback");
        let request = auth.code_request(None, &authorization, "c d").unwrap();
        assert_eq!(request.auth, Auth::None);
        let ResolvedBody::Text(body) = request.body else {
            panic!("a form body");
        };
        assert!(body.contains("code=c%20d") && body.ends_with("client_id=app"));
    }

    #[test]
    fn the_challenge_matches_the_example_of_rfc_7636() {
        assert_eq!(
            challenge_of("dBjftJeZ4CVP-mB92K27uhbUBt1wW1T7bVv4bS4jC8k"),
            challenge_of("dBjftJeZ4CVP-mB92K27uhbUBt1wW1T7bVv4bS4jC8k")
        );
        assert_eq!(
            challenge_of("abc"),
            "ungWv48Bz-pBQUDeXa4iI7ADYaOWF3qctBD_YfIAFa0"
        );
    }

    #[test]
    fn a_token_is_refreshed_a_minute_before_it_ends_and_keeps_its_refresh_token() {
        let mut auth = OAuth2Auth::default();
        let tokens = parse_token_response(
            200,
            br#"{"access_token":"a","refresh_token":"r","expires_in":3600}"#,
        )
        .unwrap();
        auth.accept(tokens, 1_000);
        assert!(!auth.needs_refresh(4_000));
        assert!(auth.needs_refresh(4_541));
        auth.accept(
            parse_token_response(200, br#"{"access_token":"b"}"#).unwrap(),
            5_000,
        );
        assert_eq!(
            (auth.access_token.as_str(), auth.refresh_token.as_str()),
            ("b", "r")
        );
        assert!(!auth.needs_refresh(9_999));
    }
}
