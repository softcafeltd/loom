use serde_json::{Map, Value};

use loom_core::domain::{
    model::{AuthKind, AuthSettings},
    oauth2::OAuth2Grant,
    request::{ApiKeyLocation, KeyValue},
    variable::{Variable, VariableKind},
};

use super::spec::Spec;
use crate::import::fields::{row, text};
use crate::import::notes::Notes;

/// The credentials of a request as its spec asks for them.
pub(super) struct Credentials {
    pub auth: AuthSettings,
    /// Further keys, when the spec asks for more than one at a time.
    pub headers: Vec<KeyValue>,
    pub params: Vec<KeyValue>,
}

/// The security schemes of a spec. Whatever a scheme needs to be told is a
/// collection variable, so no request holds a credential.
pub(super) struct Schemes<'a> {
    spec: &'a Spec<'a>,
    named: Option<&'a Map<String, Value>>,
    pub variables: Vec<Variable>,
}

impl<'a> Schemes<'a> {
    pub(super) fn new(spec: &'a Spec<'a>) -> Self {
        let named = spec
            .root
            .pointer("/components/securitySchemes")
            .or_else(|| spec.root.get("securityDefinitions"));
        Self {
            spec,
            named: named.and_then(Value::as_object),
            variables: Vec::new(),
        }
    }

    /// The credentials for `security`, a list of alternatives that each may
    /// need several schemes. The first alternative Loom can send is used.
    pub(super) fn credentials(
        &mut self,
        security: &Value,
        label: &str,
        notes: &mut Notes,
    ) -> Credentials {
        let mut credentials = Credentials {
            auth: AuthSettings::default(),
            headers: Vec::new(),
            params: Vec::new(),
        };
        let alternatives = security.as_array().map_or(&[][..], Vec::as_slice);
        let alternatives = || alternatives.iter().filter_map(Value::as_object);
        if alternatives().any(Map::is_empty) {
            return credentials;
        }
        let is_whole = |names: &&Map<String, Value>| {
            names
                .keys()
                .all(|name| self.scheme(name).is_some_and(can_send))
        };
        let Some(chosen) = alternatives()
            .find(is_whole)
            .or_else(|| alternatives().next())
        else {
            return credentials;
        };
        for (name, scopes) in chosen {
            let Some(scheme) = self.scheme(name).filter(|scheme| can_send(scheme)) else {
                notes.add(
                    label,
                    format!("Loom can't send the \"{name}\" security scheme"),
                );
                continue;
            };
            let auth = self.auth(name, scheme, scopes);
            if credentials.auth.active == AuthKind::None {
                credentials.auth = auth;
            } else if auth.active == AuthKind::ApiKey {
                let key = row(auth.api_key.name, auth.api_key.value, true, String::new());
                match auth.api_key.location {
                    ApiKeyLocation::Header => credentials.headers.push(key),
                    ApiKeyLocation::Query => credentials.params.push(key),
                }
            } else {
                notes.add(
                    label,
                    format!("it also needs the \"{name}\" security scheme, but Loom sends one"),
                );
            }
        }
        credentials
    }

    fn scheme(&self, name: &str) -> Option<&'a Value> {
        self.named?.get(name).map(|scheme| self.spec.follow(scheme))
    }

    fn auth(&mut self, name: &str, scheme: &Value, scopes: &Value) -> AuthSettings {
        let mut auth = AuthSettings::default();
        let http = text(scheme, "scheme").to_ascii_lowercase();
        auth.active = match (text(scheme, "type").as_str(), http.as_str()) {
            ("basic", _) | ("http", "basic") => {
                auth.basic.user = self.variable(name, "username", VariableKind::Default);
                auth.basic.pass = self.variable(name, "password", VariableKind::Secret);
                AuthKind::Basic
            }
            ("http", "digest") => {
                auth.digest.user = self.variable(name, "username", VariableKind::Default);
                auth.digest.pass = self.variable(name, "password", VariableKind::Secret);
                AuthKind::Digest
            }
            ("http", _) => {
                auth.bearer.token = self.variable(name, "token", VariableKind::Secret);
                AuthKind::Bearer
            }
            ("apiKey", _) => {
                let key = text(scheme, "name");
                let value = self.variable(name, "key", VariableKind::Secret);
                match text(scheme, "in").as_str() {
                    "cookie" => {
                        auth.cookie.cookies = format!("{key}={value}");
                        auth.active = AuthKind::Cookie;
                        return auth;
                    }
                    "query" => auth.api_key.location = ApiKeyLocation::Query,
                    _ => {}
                }
                auth.api_key.name = key;
                auth.api_key.value = value;
                AuthKind::ApiKey
            }
            _ => {
                self.oauth2(name, scheme, scopes, &mut auth);
                AuthKind::OAuth2
            }
        };
        auth
    }

    fn oauth2(&mut self, name: &str, scheme: &Value, scopes: &Value, auth: &mut AuthSettings) {
        let (grant, flow) = flow(scheme);
        let oauth2 = &mut auth.oauth2;
        oauth2.grant = grant;
        let named = scopes.as_array().into_iter().flatten();
        let named: Vec<&str> = named.filter_map(Value::as_str).collect();
        oauth2.scope = named.join(" ");
        if grant == OAuth2Grant::Manual {
            oauth2.access_token = self.variable(name, "access_token", VariableKind::Secret);
            return;
        }
        oauth2.token_url = text(flow, "tokenUrl");
        oauth2.client_id = self.variable(name, "client_id", VariableKind::Default);
        oauth2.client_secret = self.variable(name, "client_secret", VariableKind::Secret);
        if grant == OAuth2Grant::Password {
            oauth2.username = self.variable(name, "username", VariableKind::Default);
            oauth2.password = self.variable(name, "password", VariableKind::Secret);
        }
    }

    /// The placeholder of the variable that holds `what` of the scheme.
    fn variable(&mut self, scheme: &str, what: &str, kind: VariableKind) -> String {
        let scheme = scheme.replace(|c: char| !c.is_alphanumeric() && !"-_.".contains(c), "_");
        let key = format!("{scheme}_{what}");
        let placeholder = format!("{{{{{key}}}}}");
        if !self.variables.iter().any(|variable| variable.key == key) {
            self.variables.push(Variable {
                key,
                kind,
                ..Variable::new_empty()
            });
        }
        placeholder
    }
}

fn can_send(scheme: &Value) -> bool {
    match text(scheme, "type").as_str() {
        "basic" | "apiKey" | "oauth2" | "openIdConnect" => true,
        "http" => ["basic", "bearer", "digest"]
            .contains(&text(scheme, "scheme").to_ascii_lowercase().as_str()),
        _ => false,
    }
}

/// The flow Loom can run itself, or else a token the user pastes.
fn flow(scheme: &Value) -> (OAuth2Grant, &Value) {
    if let Some(flows) = scheme.get("flows") {
        return [
            ("clientCredentials", OAuth2Grant::ClientCredentials),
            ("password", OAuth2Grant::Password),
        ]
        .into_iter()
        .find_map(|(name, grant)| Some((grant, flows.get(name)?)))
        .unwrap_or((OAuth2Grant::Manual, scheme));
    }
    match text(scheme, "flow").as_str() {
        "application" => (OAuth2Grant::ClientCredentials, scheme),
        "password" => (OAuth2Grant::Password, scheme),
        _ => (OAuth2Grant::Manual, scheme),
    }
}
