use serde_json::Value;

use loom_core::domain::{
    model::{AuthKind, AuthSettings},
    oauth2::{DEFAULT_HEADER_PREFIX, OAuth2Auth, OAuth2Grant},
    request::ApiKeyLocation,
};

use crate::import::fields::text;

/// Auth as Loom keeps it, with what the user should know about it.
pub(super) fn convert(auth: &Value, missing: AuthKind) -> (AuthSettings, Option<String>) {
    let mode = text(auth, "mode");
    let fields = auth.get(&mode).unwrap_or(&Value::Null);
    let field = |name: &str| text(fields, name);
    let mut settings = AuthSettings::default();
    settings.active = match mode.as_str() {
        "" => missing,
        "none" => AuthKind::None,
        "inherit" => AuthKind::Inherit,
        "basic" => {
            settings.basic.user = field("username");
            settings.basic.pass = field("password");
            AuthKind::Basic
        }
        "digest" => {
            settings.digest.user = field("username");
            settings.digest.pass = field("password");
            AuthKind::Digest
        }
        "bearer" => {
            settings.bearer.token = field("token");
            AuthKind::Bearer
        }
        "apikey" => {
            settings.api_key.name = field("key");
            settings.api_key.value = field("value");
            if field("placement") == "queryparams" {
                settings.api_key.location = ApiKeyLocation::Query;
            }
            AuthKind::ApiKey
        }
        "awsv4" => {
            settings.aws_sigv4.access_key = field("accessKeyId");
            settings.aws_sigv4.secret_key = field("secretAccessKey");
            settings.aws_sigv4.session_token = field("sessionToken");
            settings.aws_sigv4.region = field("region");
            settings.aws_sigv4.service = field("service");
            AuthKind::AwsSigV4
        }
        "oauth2" => {
            let note = oauth2(fields, &mut settings.oauth2);
            settings.active = AuthKind::OAuth2;
            return (settings, note);
        }
        other => {
            let note = format!("Loom can't send {other} auth, so there is no auth now");
            return (settings, Some(note));
        }
    };
    (settings, None)
}

fn oauth2(fields: &Value, oauth2: &mut OAuth2Auth) -> Option<String> {
    let field = |exported: &str, written: &str| match text(fields, exported) {
        value if value.is_empty() => text(fields, written),
        value => value,
    };
    let grant = field("grantType", "grant_type");
    let known = match grant.as_str() {
        "client_credentials" => Some(OAuth2Grant::ClientCredentials),
        "password" => Some(OAuth2Grant::Password),
        "authorization_code" => Some(OAuth2Grant::AuthorizationCode),
        _ => None,
    };
    *oauth2 = OAuth2Auth {
        grant: known.unwrap_or(OAuth2Grant::Manual),
        access_token: String::new(),
        header_prefix: match field("tokenHeaderPrefix", "token_header_prefix") {
            prefix if prefix.is_empty() => DEFAULT_HEADER_PREFIX.to_owned(),
            prefix => prefix,
        },
        token_url: field("accessTokenUrl", "access_token_url"),
        client_id: field("clientId", "client_id"),
        client_secret: field("clientSecret", "client_secret"),
        scope: field("scope", "scope"),
        username: field("username", "username"),
        password: field("password", "password"),
        auth_url: field("authorizationUrl", "authorization_url"),
        ..OAuth2Auth::default()
    };
    known
        .is_none()
        .then(|| format!("Loom can\'t run the {grant} OAuth 2.0 grant, so paste an access token"))
}
