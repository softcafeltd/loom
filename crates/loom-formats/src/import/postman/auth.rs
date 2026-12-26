use super::file::{AuthSettings, PostmanAuth};
use loom_core::domain::{
    model::{AuthKind, AuthSettings as RequestAuth},
    oauth2::{DEFAULT_HEADER_PREFIX, OAuth2Auth, OAuth2Grant},
    request::ApiKeyLocation,
};
use serde_json::{Value, json};

/// An auth block read as Loom's settings, with a note for what Loom
/// could not keep of it.
pub(super) struct ParsedAuth {
    pub(super) auth: RequestAuth,
    pub(super) note: Option<String>,
}

impl ParsedAuth {
    fn new(auth: RequestAuth) -> Self {
        Self { auth, note: None }
    }

    /// `auth` as Loom sends it, or `None` for a scheme it can't send
    /// (hawk, ntlm, …).
    pub(super) fn from_postman(auth: &PostmanAuth) -> Option<Self> {
        let setting = |settings: &Option<AuthSettings>, key: &str| {
            settings
                .as_ref()
                .and_then(|s| s.get(key))
                .unwrap_or_default()
        };
        let mut settings = RequestAuth::default();
        match auth.kind.as_str() {
            "noauth" => {}
            "bearer" => {
                settings.active = AuthKind::Bearer;
                settings.bearer.token = setting(&auth.bearer, "token");
            }
            "basic" => {
                settings.active = AuthKind::Basic;
                settings.basic.user = setting(&auth.basic, "username");
                settings.basic.pass = setting(&auth.basic, "password");
            }
            "apikey" => {
                settings.active = AuthKind::ApiKey;
                settings.api_key.name = setting(&auth.apikey, "key");
                settings.api_key.value = setting(&auth.apikey, "value");
                settings.api_key.location = if setting(&auth.apikey, "in") == "query" {
                    ApiKeyLocation::Query
                } else {
                    ApiKeyLocation::Header
                };
            }
            "digest" => {
                settings.active = AuthKind::Digest;
                settings.digest.user = setting(&auth.digest, "username");
                settings.digest.pass = setting(&auth.digest, "password");
            }
            "awsv4" => {
                settings.active = AuthKind::AwsSigV4;
                settings.aws_sigv4.access_key = setting(&auth.awsv4, "accessKey");
                settings.aws_sigv4.secret_key = setting(&auth.awsv4, "secretKey");
                settings.aws_sigv4.session_token = setting(&auth.awsv4, "sessionToken");
                settings.aws_sigv4.region = setting(&auth.awsv4, "region");
                settings.aws_sigv4.service = setting(&auth.awsv4, "service");
            }
            "jwt" => return jwt_from_postman(auth.jwt.as_ref()).map(Self::new),
            "oauth2" => return oauth2_from_postman(auth.oauth2.as_ref()),
            _ => return None,
        }
        Some(Self::new(settings))
    }
}

/// Postman's OAuth 2.0 scheme. Loom sends the access token in a header
/// and can fetch one with the client credentials or password grant; a token
/// sent in the query, or a grant needing a browser, is not representable.
fn oauth2_from_postman(settings: Option<&AuthSettings>) -> Option<ParsedAuth> {
    let setting = |key: &str| settings.and_then(|s| s.get(key)).unwrap_or_default();
    if setting("addTokenTo") == "queryParams" {
        return None;
    }
    let grant_type = setting("grant_type");
    let (grant, note) = match grant_type.as_str() {
        "client_credentials" => (OAuth2Grant::ClientCredentials, None),
        "password_credentials" | "password" => (OAuth2Grant::Password, None),
        "authorization_code" | "authorization_code_with_pkce" => {
            (OAuth2Grant::AuthorizationCode, None)
        }
        "" => (OAuth2Grant::Manual, None),
        other => (
            OAuth2Grant::Manual,
            Some(format!(
                "uses the {other} OAuth 2.0 grant, which Loom can't run, so only its access token was kept"
            )),
        ),
    };
    let header_prefix = match settings.and_then(|s| s.get("headerPrefix")) {
        Some(prefix) => prefix,
        None => DEFAULT_HEADER_PREFIX.to_owned(),
    };
    let mut auth = RequestAuth {
        active: AuthKind::OAuth2,
        ..RequestAuth::default()
    };
    auth.oauth2 = OAuth2Auth {
        grant,
        access_token: setting("accessToken"),
        header_prefix,
        token_url: setting("accessTokenUrl"),
        client_id: setting("clientId"),
        client_secret: setting("clientSecret"),
        scope: setting("scope"),
        username: setting("username"),
        password: setting("password"),
        auth_url: setting("authUrl"),
        ..OAuth2Auth::default()
    };
    Some(ParsedAuth { auth, note })
}

/// Postman's "JWT Bearer" scheme, when it is in the one shape Loom signs:
/// HS256 with a plain-text secret, sent as `Authorization: Bearer`, with no
/// extra JWT headers and no claim besides `sub`. (`iat` and `exp` may be
/// there too: Loom sets those itself when it sends.)
fn jwt_from_postman(settings: Option<&AuthSettings>) -> Option<RequestAuth> {
    let setting = |key: &str, default: &str| {
        settings
            .and_then(|s| s.get(key))
            .unwrap_or_else(|| default.to_owned())
    };
    let signs_like_loom = setting("algorithm", "HS256") == "HS256"
        && setting("isSecretBase64Encoded", "false") == "false"
        && setting("addTokenTo", "header") == "header"
        && setting("headerPrefix", "Bearer") == "Bearer"
        && json_object(&setting("header", ""))?.is_empty();
    if !signs_like_loom {
        return None;
    }
    let claims = json_object(&setting("payload", ""))?;
    if claims
        .keys()
        .any(|claim| !matches!(claim.as_str(), "sub" | "iat" | "exp"))
    {
        return None;
    }
    let subject = match claims.get("sub") {
        None => String::new(),
        Some(Value::String(subject)) => subject.clone(),
        Some(_) => return None,
    };
    let mut auth = RequestAuth {
        active: AuthKind::Jwt,
        ..RequestAuth::default()
    };
    auth.jwt.secret = setting("secret", "");
    auth.jwt.subject = subject;
    Some(auth)
}

/// `text` as a JSON object; blank text is an empty one.
fn json_object(text: &str) -> Option<serde_json::Map<String, Value>> {
    if text.trim().is_empty() {
        return Some(serde_json::Map::new());
    }
    serde_json::from_str(text).ok()
}

/// `auth` as a Postman `auth` block. An item that inherits has no block at
/// all, so callers write one only for settings that don't inherit.
pub(super) fn export_auth(auth: &RequestAuth) -> Value {
    let setting = |key: &str, value: &str| json!({ "key": key, "value": value, "type": "string" });
    match auth.active {
        // Cookie auth travels as a header; see `request_object`.
        AuthKind::None | AuthKind::Cookie | AuthKind::Inherit => json!({ "type": "noauth" }),
        AuthKind::Bearer => json!({
            "type": "bearer",
            "bearer": [setting("token", &auth.bearer.token)],
        }),
        AuthKind::Basic => json!({
            "type": "basic",
            "basic": [
                setting("username", &auth.basic.user),
                setting("password", &auth.basic.pass),
            ],
        }),
        AuthKind::ApiKey => json!({
            "type": "apikey",
            "apikey": [
                setting("key", &auth.api_key.name),
                setting("value", &auth.api_key.value),
                setting("in", auth.api_key.location.as_str()),
            ],
        }),
        AuthKind::Digest => json!({
            "type": "digest",
            "digest": [
                setting("username", &auth.digest.user),
                setting("password", &auth.digest.pass),
            ],
        }),
        AuthKind::AwsSigV4 => json!({
            "type": "awsv4",
            "awsv4": [
                setting("accessKey", &auth.aws_sigv4.access_key),
                setting("secretKey", &auth.aws_sigv4.secret_key),
                setting("sessionToken", &auth.aws_sigv4.session_token),
                setting("region", &auth.aws_sigv4.region),
                setting("service", &auth.aws_sigv4.service),
            ],
        }),
        AuthKind::Jwt => json!({
            "type": "jwt",
            "jwt": [
                setting("algorithm", "HS256"),
                setting("secret", &auth.jwt.secret),
                { "key": "isSecretBase64Encoded", "value": false, "type": "boolean" },
                setting("payload", &json!({ "sub": auth.jwt.subject }).to_string()),
                setting("addTokenTo", "header"),
                setting("headerPrefix", "Bearer"),
            ],
        }),
        AuthKind::OAuth2 => {
            let oauth2 = &auth.oauth2;
            let mut settings = vec![
                setting("accessToken", &oauth2.access_token),
                setting("headerPrefix", &oauth2.header_prefix),
                setting("addTokenTo", "header"),
            ];
            let grant = match oauth2.grant {
                OAuth2Grant::Manual => None,
                OAuth2Grant::ClientCredentials => Some("client_credentials"),
                OAuth2Grant::Password => Some("password_credentials"),
                OAuth2Grant::AuthorizationCode => Some("authorization_code_with_pkce"),
            };
            if let Some(grant) = grant {
                settings.push(setting("grant_type", grant));
                settings.push(setting("accessTokenUrl", &oauth2.token_url));
                settings.push(setting("clientId", &oauth2.client_id));
                settings.push(setting("clientSecret", &oauth2.client_secret));
                settings.push(setting("scope", &oauth2.scope));
            }
            if oauth2.grant == OAuth2Grant::AuthorizationCode {
                settings.push(setting("authUrl", &oauth2.auth_url));
            }
            if oauth2.grant == OAuth2Grant::Password {
                settings.push(setting("username", &oauth2.username));
                settings.push(setting("password", &oauth2.password));
            }
            json!({ "type": "oauth2", "oauth2": settings })
        }
    }
}
