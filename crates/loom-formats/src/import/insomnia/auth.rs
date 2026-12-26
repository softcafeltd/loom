use serde_json::Value;

use loom_core::domain::{
    model::{AuthKind, AuthSettings},
    oauth2::{DEFAULT_HEADER_PREFIX, OAuth2Auth, OAuth2Grant},
    request::ApiKeyLocation,
};

use crate::import::fields::{flag, text};

/// Auth as Loom keeps it, with what the user should know about it.
pub(super) type Converted = (AuthSettings, Option<String>);

pub(super) fn convert(auth: &Value) -> Converted {
    let kind = text(auth, "type");
    if kind.is_empty() {
        return (AuthSettings::inheriting(), None);
    }
    let mut settings = AuthSettings::default();
    if flag(auth, "disabled") == Some(true) {
        return (settings, None);
    }
    settings.active = match kind.as_str() {
        "none" => AuthKind::None,
        "basic" => {
            settings.basic.user = text(auth, "username");
            settings.basic.pass = text(auth, "password");
            AuthKind::Basic
        }
        "digest" => {
            settings.digest.user = text(auth, "username");
            settings.digest.pass = text(auth, "password");
            AuthKind::Digest
        }
        "bearer" => return bearer(auth, settings),
        "apikey" => {
            settings.api_key.name = text(auth, "key");
            settings.api_key.value = text(auth, "value");
            match text(auth, "addTo").as_str() {
                "queryParams" => settings.api_key.location = ApiKeyLocation::Query,
                "cookie" => {
                    settings.cookie.cookies =
                        format!("{}={}", settings.api_key.name, settings.api_key.value);
                    settings.active = AuthKind::Cookie;
                    return (settings, None);
                }
                _ => {}
            }
            AuthKind::ApiKey
        }
        "iam" => {
            settings.aws_sigv4.access_key = text(auth, "accessKeyId");
            settings.aws_sigv4.secret_key = text(auth, "secretAccessKey");
            settings.aws_sigv4.session_token = text(auth, "sessionToken");
            settings.aws_sigv4.region = text(auth, "region");
            settings.aws_sigv4.service = text(auth, "service");
            AuthKind::AwsSigV4
        }
        "oauth2" => return oauth2(auth, settings),
        other => {
            let note = format!("Loom can't send {other} auth, so there is no auth now");
            return (settings, Some(note));
        }
    };
    (settings, None)
}

fn bearer(auth: &Value, mut settings: AuthSettings) -> Converted {
    let token = text(auth, "token");
    match text(auth, "prefix").trim() {
        "" | "Bearer" => {
            settings.active = AuthKind::Bearer;
            settings.bearer.token = token;
        }
        prefix => {
            settings.active = AuthKind::OAuth2;
            settings.oauth2.access_token = token;
            prefix.clone_into(&mut settings.oauth2.header_prefix);
        }
    }
    (settings, None)
}

fn oauth2(auth: &Value, mut settings: AuthSettings) -> Converted {
    let (grant, note) = match text(auth, "grantType").as_str() {
        "client_credentials" => (OAuth2Grant::ClientCredentials, None),
        "password" => (OAuth2Grant::Password, None),
        "authorization_code" => (OAuth2Grant::AuthorizationCode, None),
        other => (
            OAuth2Grant::Manual,
            Some(format!(
                "Loom can\'t run the {other} OAuth 2.0 grant, so paste an access token"
            )),
        ),
    };
    settings.active = AuthKind::OAuth2;
    settings.oauth2 = OAuth2Auth {
        grant,
        access_token: text(auth, "accessToken"),
        header_prefix: match text(auth, "tokenPrefix") {
            prefix if prefix.is_empty() => DEFAULT_HEADER_PREFIX.to_owned(),
            prefix => prefix,
        },
        token_url: text(auth, "accessTokenUrl"),
        client_id: text(auth, "clientId"),
        client_secret: text(auth, "clientSecret"),
        scope: text(auth, "scope"),
        username: text(auth, "username"),
        password: text(auth, "password"),
        auth_url: text(auth, "authorizationUrl"),
        ..OAuth2Auth::default()
    };
    (settings, note)
}
