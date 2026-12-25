//! Finds known secret values where they should not be: in logs, in an
//! exported file, in a URL's query, or on their way to an unexpected host.

use std::fmt;

use crate::domain::collection::SavedRequest;
use crate::domain::environment::AppEnvironment;
use crate::domain::group::{ImportedCollection, ImportedGroup};
use crate::domain::model::{Auth, AuthSettings};
use crate::domain::resolved::{FieldValue, ResolvedBody, ResolvedRequest};
use crate::domain::variable::{Variable, VariableKind};
use crate::secrets::{auth_credentials, is_secret_value, request_credentials};
use crate::url::percent_encode;

/// What a masked value reads as.
pub const MASK: &str = "••••••";

/// Shorter values are common text: masking `1` or `abc` everywhere would
/// make a log unreadable without hiding anything.
const SHORTEST_SECRET: usize = 4;

#[derive(Clone, PartialEq, Eq)]
struct KnownSecret {
    name: String,
    value: String,
}

/// Secret values in use, each with the name to show in its place.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct KnownSecrets(Vec<KnownSecret>);

impl fmt::Debug for KnownSecrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "KnownSecrets({})", self.0.len())
    }
}

impl KnownSecrets {
    pub fn add(&mut self, name: &str, value: &str) {
        let value = value.trim();
        let known = self.0.iter().any(|secret| secret.value == value);
        if known || value.chars().count() < SHORTEST_SECRET || !is_secret_value(value) {
            return;
        }
        let position = self
            .0
            .partition_point(|secret| secret.value.len() >= value.len());
        self.0.insert(
            position,
            KnownSecret {
                name: name.to_owned(),
                value: value.to_owned(),
            },
        );
    }

    /// The initial and current value of every secret variable in `variables`.
    pub fn add_variables(&mut self, variables: &[Variable]) {
        for variable in variables {
            if variable.kind == VariableKind::Secret {
                self.add(&variable.key, &variable.value);
                self.add(&variable.key, variable.effective_value());
            }
        }
    }

    pub fn add_environment(&mut self, environment: &AppEnvironment) {
        for name in &environment.secret {
            if let Some(value) = environment.value_of(name) {
                self.add(name, value);
                self.add(name, &crate::template::substitute(value, Some(environment)));
            }
        }
    }

    /// The credentials typed into `request` itself. A header's
    /// `Bearer abc` counts as `abc` too.
    pub fn add_request(&mut self, request: &SavedRequest) {
        let mut request = request.clone();
        let label = credential_label(&request.name);
        for value in request_credentials(&mut request) {
            self.add(&label, value);
            if let Some((_, token)) = value.trim().split_once(' ') {
                self.add(&label, token);
            }
        }
    }

    /// Every credential and secret variable of `tree`, folders included.
    pub fn add_collection(&mut self, tree: &ImportedCollection) {
        self.add_variables(&tree.collection.variables);
        self.add_auth(&tree.collection.name, &tree.collection.auth);
        for request in &tree.requests {
            self.add_request(request);
        }
        self.add_folders(&tree.groups);
    }

    fn add_folders(&mut self, folders: &[ImportedGroup]) {
        for folder in folders {
            self.add_auth(&folder.name, &folder.auth);
            for request in &folder.requests {
                self.add_request(request);
            }
            self.add_folders(&folder.groups);
        }
    }

    fn add_auth(&mut self, owner: &str, auth: &AuthSettings) {
        let label = credential_label(owner);
        for value in auth_credentials(&mut auth.clone()) {
            self.add(&label, value);
        }
    }

    /// `text` with every known value replaced by [`MASK`].
    pub fn mask(&self, text: &str) -> String {
        self.0.iter().fold(text.to_owned(), |text, secret| {
            [secret.value.clone(), json_escaped(&secret.value)]
                .iter()
                .fold(text, |text, form| text.replace(form.as_str(), MASK))
        })
    }

    /// The names of the values `text` holds, as they are, percent-encoded or
    /// escaped in JSON.
    pub fn names_in(&self, text: &str) -> Vec<String> {
        let mut names: Vec<String> = self
            .0
            .iter()
            .filter(|secret| {
                text.contains(&secret.value)
                    || text.contains(&json_escaped(&secret.value))
                    || text.contains(&percent_encode(&secret.value))
            })
            .map(|secret| secret.name.clone())
            .collect();
        names.sort();
        names.dedup();
        names
    }
}

fn credential_label(owner: &str) -> String {
    format!("a credential of “{owner}”")
}

fn json_escaped(value: &str) -> String {
    let quoted = serde_json::Value::from(value).to_string();
    quoted[1..quoted.len() - 1].to_owned()
}

/// A secret about to leave in a way that exposes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Leak {
    /// Queries end up in server logs, proxies and browser history.
    InQuery { names: Vec<String> },
    /// An environment's secret goes to a host its list does not have.
    OutsideAllowedHosts {
        environment: String,
        host: String,
        names: Vec<String>,
    },
}

impl fmt::Display for Leak {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InQuery { names } => write!(
                f,
                "The URL's query holds the value of {}. Queries are kept in server and proxy logs.",
                names.join(", ")
            ),
            Self::OutsideAllowedHosts {
                environment,
                host,
                names,
            } => write!(
                f,
                "{host} is not in the allowed hosts of {environment}, and this request carries {}.",
                names.join(", ")
            ),
        }
    }
}

/// What `request` would expose: any of `secrets` in its query, and secrets of
/// `environment` going to a host that environment does not allow.
pub fn find_leaks(
    request: &ResolvedRequest<'_>,
    secrets: &KnownSecrets,
    environment: Option<&AppEnvironment>,
) -> Vec<Leak> {
    let mut leaks = Vec::new();
    let names = secrets.names_in(&query_text(request));
    if !names.is_empty() {
        leaks.push(Leak::InQuery { names });
    }
    if let Some(environment) = environment
        && let Err(HostRefused { host, .. }) = HostRule::of(Some(environment)).check(&request.url)
    {
        let mut own = KnownSecrets::default();
        own.add_environment(environment);
        let names = own.names_in(&sent_text(request));
        if !names.is_empty() {
            leaks.push(Leak::OutsideAllowedHosts {
                environment: environment.name.clone(),
                host,
                names,
            });
        }
    }
    leaks
}

fn query_text(request: &ResolvedRequest<'_>) -> String {
    let url = request.full_url();
    let without_fragment = url.split('#').next().unwrap_or_default();
    let mut text = without_fragment
        .split_once('?')
        .map_or_else(String::new, |(_, query)| query.to_owned());
    for (name, value) in &request.query {
        text.push('\n');
        text.push_str(name);
        text.push('\n');
        text.push_str(value);
    }
    text
}

fn sent_text(request: &ResolvedRequest<'_>) -> String {
    let mut parts = vec![request.full_url(), query_text(request)];
    parts.extend(request.headers.iter().map(|(_, value)| value.to_owned()));
    let _: Auth<()> = request.auth.clone().map(|value| parts.push(value));
    match &request.body {
        ResolvedBody::UrlEncoded(pairs) => parts.extend(pairs.iter().map(|(_, v)| v.clone())),
        ResolvedBody::Form(fields) => {
            parts.extend(fields.iter().filter_map(|field| match &field.value {
                FieldValue::Text(text) => Some(text.clone()),
                FieldValue::File { .. } => None,
            }));
        }
        body => parts.push(body.sent_text()),
    }
    parts.join("\n")
}

/// Which hosts a request may reach, as its environment allows. Unless the
/// user was asked about the request's own address, that one is checked too.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostRule {
    environment: String,
    allowed: String,
    is_address_accepted: bool,
}

/// A host an environment does not allow.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Not sent: {host} is not in the allowed hosts of {environment}.")]
pub struct HostRefused {
    pub environment: String,
    pub host: String,
}

impl HostRule {
    pub fn of(environment: Option<&AppEnvironment>) -> Self {
        environment.map_or_else(Self::default, |environment| Self {
            environment: environment.name.clone(),
            allowed: environment.allowed_hosts.clone(),
            is_address_accepted: false,
        })
    }

    /// The rule for a request whose own address the user was asked about.
    #[must_use]
    pub fn with_accepted_address(self) -> Self {
        Self {
            is_address_accepted: true,
            ..self
        }
    }

    pub fn check_address(&self, url: &str) -> Result<(), HostRefused> {
        if self.is_address_accepted {
            return Ok(());
        }
        self.check(url)
    }

    /// Whether a redirect to `url` may be followed. A request the user was
    /// asked about may be led on as long as its body stays behind.
    pub fn check_redirect(&self, url: &str, carries_body: bool) -> Result<(), HostRefused> {
        if self.is_address_accepted && !carries_body {
            return Ok(());
        }
        self.check(url)
    }

    fn check(&self, url: &str) -> Result<(), HostRefused> {
        if is_allowed_host(&self.allowed, "") {
            return Ok(());
        }
        let is_allowed =
            host_and_port(url).is_some_and(|host| is_allowed_host(&self.allowed, &host));
        if is_allowed {
            return Ok(());
        }
        Err(HostRefused {
            environment: self.environment.clone(),
            host: host_of(url).unwrap_or_else(|| "this address".to_owned()),
        })
    }
}

/// [`host_of`] with the port the scheme stands for when it names none.
pub(crate) fn host_and_port(url: &str) -> Option<String> {
    host_of(url).map(|host| with_default_port(url, host))
}

fn with_default_port(url: &str, host: String) -> String {
    if without_port(&host) != host {
        return host;
    }
    let scheme = url.trim().split_once(':').map_or("", |(scheme, _)| scheme);
    let port = match scheme.to_ascii_lowercase().as_str() {
        "http" | "ws" => 80,
        "https" | "wss" => 443,
        "mqtt" => 1883,
        "mqtts" => 8883,
        _ => return host,
    };
    format!("{host}:{port}")
}

/// The lowercase host of `url`, with its port when it names one. Reads the
/// address as the URL parser that sends it does: line breaks and tabs are
/// not part of it, and any number of slashes may follow the scheme.
pub(crate) fn host_of(url: &str) -> Option<String> {
    let url: String = url
        .trim()
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let rest = url
        .split_once("://")
        .map_or(url.as_str(), |(_, rest)| rest)
        .trim_start_matches(['/', '\\']);
    let authority = rest.split(['/', '?', '#', '\\']).next()?;
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// Whether `host` matches `allowed`, a list separated by commas or spaces of
/// `api.example.com`, `api.example.com:8443` or `*.example.com`. An empty
/// list allows every host, and an entry without a port allows every port.
pub fn is_allowed_host(allowed: &str, host: &str) -> bool {
    let mut entries = allowed
        .split([',', ' ', '\n', '\t', ';'])
        .filter(|entry| !entry.is_empty())
        .peekable();
    if entries.peek().is_none() {
        return true;
    }
    let name = without_port(host);
    entries.any(|entry| {
        let entry = entry.to_ascii_lowercase();
        let host = if without_port(&entry) == entry {
            name
        } else {
            host
        };
        match entry.strip_prefix("*.") {
            Some(domain) => host
                .strip_suffix(domain)
                .is_some_and(|sub| sub.len() > 1 && sub.ends_with('.')),
            None => host == entry,
        }
    })
}

fn without_port(host: &str) -> &str {
    match host.rsplit_once(':') {
        Some((name, port))
            if !port.is_empty()
                && port.bytes().all(|b| b.is_ascii_digit())
                && (!name.contains(':') || name.ends_with(']')) =>
        {
            name
        }
        _ => host,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::request::KeyValue;

    fn environment(allowed_hosts: &str) -> AppEnvironment {
        AppEnvironment {
            id: "prod".into(),
            name: "production".into(),
            variables: [
                ("token".to_owned(), "s3cr&t-value".to_owned()),
                ("base".to_owned(), "https://api.example.com".to_owned()),
            ]
            .into(),
            secret: ["token".to_owned()].into(),
            allowed_hosts: allowed_hosts.into(),
            ..AppEnvironment::default()
        }
    }

    fn row(key: &str, value: &str) -> KeyValue {
        KeyValue {
            id: key.into(),
            key: key.into(),
            value: value.into(),
            enabled: true,
            description: String::new(),
        }
    }

    fn leaks(edit: impl FnOnce(&mut SavedRequest), env: &AppEnvironment) -> Vec<Leak> {
        let mut request = SavedRequest::new_in("c".into(), "r".into());
        request.url = "{{base}}/orders".into();
        edit(&mut request);
        let mut secrets = KnownSecrets::default();
        secrets.add_environment(env);
        find_leaks(&request.resolve(Some(env)), &secrets, Some(env))
    }

    #[test]
    fn a_secret_in_the_query_is_found_typed_in_the_url_or_as_a_param() {
        let env = environment("");
        let expected = [Leak::InQuery {
            names: vec!["token".into()],
        }];
        assert_eq!(
            leaks(|r| r.url = "{{base}}/orders?key={{token}}".into(), &env),
            expected
        );
        assert_eq!(
            leaks(|r| r.params = vec![row("key", "{{token}}")], &env),
            expected
        );
        assert_eq!(
            leaks(
                |r| r.headers = vec![row("Authorization", "Bearer {{token}}")],
                &env
            ),
            []
        );
    }

    #[test]
    fn an_environment_secret_is_stopped_only_outside_its_allowed_hosts() {
        let with_token = |r: &mut SavedRequest| {
            r.headers = vec![row("Authorization", "Bearer {{token}}")];
        };
        assert!(leaks(with_token, &environment("api.example.com")).is_empty());
        assert!(leaks(with_token, &environment("other.test, *.example.com")).is_empty());
        assert!(leaks(|_| {}, &environment("other.test")).is_empty());
        assert_eq!(
            leaks(with_token, &environment("other.test")),
            [Leak::OutsideAllowedHosts {
                environment: "production".into(),
                host: "api.example.com".into(),
                names: vec!["token".into()],
            }]
        );
    }

    #[test]
    fn a_secret_in_the_body_counts_for_the_allowed_hosts() {
        let env = environment("other.test");
        let found = leaks(
            |r| {
                r.body_type = crate::domain::request::BodyType::Json;
                r.body = r#"{"token":"{{token}}"}"#.into();
            },
            &env,
        );
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn allowed_hosts_match_whole_names_wildcards_and_ports() {
        for (allowed, host, expected) in [
            ("", "any.test", true),
            ("api.test", "api.test:8443", true),
            ("api.test:8443", "api.test:8443", true),
            ("api.test:8443", "api.test", false),
            ("API.test", "api.test", true),
            ("api.test", "api.test.evil.test", false),
            ("*.api.test", "v1.api.test", true),
            ("*.api.test", "api.test", false),
            ("*.api.test", "evilapi.test", false),
            ("a.test b.test;c.test", "c.test", true),
            ("[::1]", "[::1]:3000", true),
        ] {
            assert_eq!(
                is_allowed_host(allowed, host),
                expected,
                "{allowed} / {host}"
            );
        }
    }

    #[test]
    fn the_host_is_read_past_user_info_and_a_backslash() {
        assert_eq!(
            host_of("https://api.test@evil.test/x").as_deref(),
            Some("evil.test")
        );
        assert_eq!(
            host_of("http://Evil.test\\@api.test").as_deref(),
            Some("evil.test")
        );
        assert_eq!(host_of("http://"), None);
    }

    #[test]
    fn a_rule_refuses_every_host_the_environment_does_not_list() {
        let rule = HostRule::of(Some(&environment("api.test, web.test:443")));
        for allowed in [
            "https://api.test/x",
            "http://api.test:81",
            "https://web.test/",
        ] {
            assert_eq!(rule.check_address(allowed), Ok(()), "{allowed}");
        }
        for refused in ["https://evil.test/", "http://web.test/", "https://", ""] {
            assert!(rule.check_address(refused).is_err(), "{refused}");
        }
        assert_eq!(
            rule.check_address("https://evil.test/")
                .unwrap_err()
                .to_string(),
            "Not sent: evil.test is not in the allowed hosts of production."
        );
        for open in [HostRule::default(), HostRule::of(Some(&environment(" ")))] {
            assert_eq!(open.check_address("https://any.test/"), Ok(()));
        }
    }

    #[test]
    fn an_accepted_address_can_be_led_on_only_without_its_body() {
        let rule = HostRule::of(Some(&environment("api.test"))).with_accepted_address();
        assert_eq!(rule.check_address("https://asked.test/"), Ok(()));
        assert_eq!(rule.check_redirect("https://login.test/", false), Ok(()));
        assert!(rule.check_redirect("https://login.test/", true).is_err());
        assert_eq!(rule.check_redirect("https://api.test/", true), Ok(()));
    }

    #[test]
    fn extra_slashes_and_line_breaks_do_not_hide_the_host() {
        for url in [
            "https:///evil.test/x",
            "https:////evil.test/x",
            "https://\\evil.test/x",
            " https:///evil.test/x",
            "https://ev\til.test/x",
        ] {
            assert_eq!(host_of(url).as_deref(), Some("evil.test"), "{url:?}");
        }
        let env = environment("api.example.com");
        let found = leaks(|r| r.url = "https:///evil.test/{{token}}".into(), &env);
        assert!(matches!(
            found.as_slice(),
            [Leak::OutsideAllowedHosts { host, .. }] if host == "evil.test"
        ));
    }

    #[test]
    fn masking_replaces_longer_values_first_and_leaves_short_ones() {
        let mut secrets = KnownSecrets::default();
        for (name, value) in [
            ("a", "token"),
            ("b", "token-long"),
            ("c", "abc"),
            ("d", "{{reference}}"),
            ("e", "with \"quotes\""),
        ] {
            secrets.add(name, value);
        }
        assert_eq!(
            secrets.mask(r#"token-long token abc {{reference}} {"v":"with \"quotes\""}"#),
            format!(r#"{MASK} {MASK} abc {{{{reference}}}} {{"v":"{MASK}"}}"#)
        );
        assert_eq!(
            format!("{secrets:?}"),
            "KnownSecrets(3)",
            "values stay out of debug output"
        );
    }

    #[test]
    fn a_header_credential_is_known_with_and_without_its_scheme() {
        let mut request = SavedRequest::new_in("c".into(), "r".into());
        request.headers = vec![row("Authorization", "Bearer abc123")];
        let mut secrets = KnownSecrets::default();
        secrets.add_request(&request);
        assert_eq!(secrets.mask("got abc123"), format!("got {MASK}"));
    }
}
