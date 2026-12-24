//! What an administrator allows on this computer. It wins over every
//! setting, and one that can't be read allows nothing to be sent.

use serde::Deserialize;

use crate::leaks::{host_and_port, is_allowed_host};
use crate::script::{Effect, ScriptError, ScriptHost, ScriptInput};

#[expect(
    clippy::struct_excessive_bools,
    reason = "each one is a separate line of the policy file"
)]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Policy {
    pub require_encryption: bool,
    pub require_valid_certificates: bool,
    pub allow_scripts: bool,
    pub allow_capture: bool,
    pub allow_history: bool,
    /// `api.example.com`, `api.example.com:8443` or `*.example.com`; `None`
    /// allows every host.
    pub allowed_hosts: Option<Vec<String>>,
    /// Why the policy can't be read.
    #[serde(skip)]
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PolicyError {
    #[error("Not sent: the policy of this computer can't be read ({0}). Ask your administrator.")]
    Unreadable(String),
    #[error("Not sent: the policy of this computer does not allow {0}.")]
    HostRefused(String),
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            require_encryption: false,
            require_valid_certificates: false,
            allow_scripts: true,
            allow_capture: true,
            allow_history: true,
            allowed_hosts: None,
            problem: None,
        }
    }
}

impl Policy {
    /// Reads the text of a policy file. Anything not understood is a problem,
    /// so that a misspelled rule isn't silently missing.
    pub fn parse(text: &str) -> Self {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        if !text.trim_start().starts_with('{') {
            return Self::unreadable("it is not a JSON object".to_owned());
        }
        let policy: Self = match serde_json::from_str(text) {
            Ok(policy) => policy,
            Err(e) => return Self::unreadable(e.to_string()),
        };
        let wrong = policy
            .allowed_hosts
            .iter()
            .flatten()
            .find(|entry| !is_host_entry(entry));
        match wrong {
            Some(entry) => Self::unreadable(format!(
                "\"{entry}\" in allowed_hosts is not a host such as api.example.com, api.example.com:8443 or *.example.com"
            )),
            None => policy,
        }
    }

    /// The strictest policy, for a file that is there but can't be used.
    pub fn unreadable(reason: String) -> Self {
        Self {
            require_encryption: true,
            require_valid_certificates: true,
            allow_scripts: false,
            allow_capture: false,
            allow_history: false,
            allowed_hosts: Some(Vec::new()),
            problem: Some(reason),
        }
    }

    /// Whether anything may be sent to the host of `url`.
    pub fn check_address(&self, url: &str) -> Result<(), PolicyError> {
        self.check(host_and_port(url).as_deref())
    }

    /// Whether anything may be sent to `host`, written with its port.
    pub fn check_host(&self, host: &str) -> Result<(), PolicyError> {
        self.check(Some(host))
    }

    /// Whether the policy could be read. Without one nothing is sent.
    pub fn check_readable(&self) -> Result<(), PolicyError> {
        match &self.problem {
            Some(reason) => Err(PolicyError::Unreadable(reason.clone())),
            None => Ok(()),
        }
    }

    fn check(&self, host: Option<&str>) -> Result<(), PolicyError> {
        self.check_readable()?;
        let Some(allowed) = &self.allowed_hosts else {
            return Ok(());
        };
        let host = host.map(str::to_ascii_lowercase);
        let is_allowed = host
            .as_deref()
            .is_some_and(|host| allowed.iter().any(|entry| is_allowed_host(entry, host)));
        if is_allowed {
            return Ok(());
        }
        Err(PolicyError::HostRefused(
            host.unwrap_or_else(|| "this address".to_owned()),
        ))
    }
}

/// Runs scripts with `engine` if the policy allows them. Otherwise a request
/// that has one fails, instead of passing without its tests.
#[derive(Debug, Clone, Copy)]
pub struct PolicedScripts<H> {
    engine: H,
    are_allowed: bool,
}

impl<H> PolicedScripts<H> {
    pub fn new(engine: H, policy: &Policy) -> Self {
        Self {
            engine,
            are_allowed: policy.allow_scripts,
        }
    }
}

impl<H: ScriptHost> ScriptHost for PolicedScripts<H> {
    fn run(&self, source: &str, input: ScriptInput) -> Result<Vec<Effect>, ScriptError> {
        if self.are_allowed {
            return self.engine.run(source, input);
        }
        Err(ScriptError::new(
            "the policy of this computer does not allow scripts",
        ))
    }
}

fn is_host_entry(entry: &str) -> bool {
    let name = entry.strip_prefix("*.").unwrap_or(entry);
    !name.is_empty()
        && !name.contains(|c: char| {
            c.is_whitespace() || c.is_control() || matches!(c, '/' | '\\' | ',' | ';' | '*' | '@')
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(host: &str) -> Result<(), PolicyError> {
        Err(PolicyError::HostRefused(host.to_owned()))
    }

    #[test]
    fn a_policy_without_a_rule_leaves_things_as_they_are() {
        assert_eq!(Policy::parse("{}"), Policy::default());
        assert_eq!(Policy::default().check_address("https://any.test"), Ok(()));
        assert_eq!(
            Policy::parse("\u{feff}{\"allow_scripts\": false}"),
            Policy {
                allow_scripts: false,
                ..Policy::default()
            }
        );
    }

    #[test]
    fn only_listed_hosts_are_allowed() {
        let policy = Policy::parse(
            r#"{"allowed_hosts": ["api.bank.test", "*.Inner.test", "10.0.0.5:8443", "[::1]:80"]}"#,
        );
        assert_eq!(policy.problem, None);
        for allowed in [
            "https://api.bank.test/a?b",
            "http://API.bank.test:81",
            "wss://x.y.inner.test",
            "https://10.0.0.5:8443/",
            "http://[::1]/",
        ] {
            assert_eq!(policy.check_address(allowed), Ok(()), "{allowed}");
        }
        for (address, host) in [
            ("https://evil.test", "evil.test:443"),
            ("https://api.bank.test@evil.test/", "evil.test:443"),
            (
                "https://api.bank.test.evil.test",
                "api.bank.test.evil.test:443",
            ),
            ("https://inner.test", "inner.test:443"),
            ("https://notinner.test", "notinner.test:443"),
            ("https://10.0.0.5", "10.0.0.5:443"),
            ("", "this address"),
        ] {
            assert_eq!(policy.check_address(address), refused(host), "{address}");
        }
        assert_eq!(policy.check_host("api.bank.test:1883"), Ok(()));
        assert_eq!(policy.check_host("evil.test:1"), refused("evil.test:1"));
        let none = Policy::parse(r#"{"allowed_hosts": []}"#);
        assert_eq!(none.check_host("localhost:80"), refused("localhost:80"));
    }

    #[test]
    fn a_policy_that_is_not_understood_allows_nothing() {
        for text in [
            "",
            "{",
            "[]",
            r#"{"alow_scripts": false}"#,
            r#"{"allow_scripts": "no"}"#,
            r#"{"problem": null}"#,
            r#"{"allow_scripts": false, "allow_scripts": true}"#,
            r#"{"allowed_hosts": "api.test"}"#,
            r#"{"allowed_hosts": [""]}"#,
            r#"{"allowed_hosts": ["https://api.test"]}"#,
            r#"{"allowed_hosts": ["10.0.0.0/8"]}"#,
            r#"{"allowed_hosts": ["*"]}"#,
            r#"{"allowed_hosts": ["a.test, b.test"]}"#,
        ] {
            let policy = Policy::parse(text);
            let reason = policy.problem.clone().expect(text);
            assert_eq!(policy, Policy::unreadable(reason.clone()));
            assert!(
                policy.require_encryption
                    && policy.require_valid_certificates
                    && !policy.allow_scripts
                    && !policy.allow_capture
                    && !policy.allow_history
            );
            assert_eq!(
                policy.check_address("https://api.test"),
                Err(PolicyError::Unreadable(reason))
            );
        }
    }
}
