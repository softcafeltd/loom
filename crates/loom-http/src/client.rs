use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use loom_core::policy::{Policy, PolicyError};
use reqwest::redirect;
use reqwest::tls::Version;
use reqwest::{Certificate, Client, ClientBuilder, Identity, NoProxy, Proxy};

/// How long a connection may take, encryption included. The timeout of a
/// request can be much longer, and an unreachable host shouldn't use it up.
pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

const USER_AGENT: &str = concat!("loom/", env!("CARGO_PKG_VERSION"));

/// Hosts never sent through a proxy, whatever the environment says: a
/// proxy can't reach the user's own machine, and browsers bypass it too.
pub(crate) const LOOPBACK: &str = "localhost,127.0.0.0/8,::1";

/// Connection-level TLS behaviour, for endpoints a browser or curl reaches but
/// a default rustls client does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TlsOptions {
    /// Accept self-signed, untrusted or mismatched certificates, like `curl -k`.
    pub accept_invalid_certs: bool,
    /// Offer only HTTP/1.1 in ALPN. Some servers and middleboxes reset the
    /// connection when offered `h2`, and unlike a browser a plain client
    /// doesn't retry without it.
    pub http1_only: bool,
    pub pin: TlsPin,
}

/// Everything that shapes the HTTP client: TLS behaviour, extra trusted
/// certificate authorities, a client certificate, and a proxy.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ClientOptions {
    pub tls: TlsOptions,
    /// A PEM file of certificate authorities trusted on top of the system's.
    pub ca_pem: Option<PathBuf>,
    /// A certificate the client presents when a server asks for one.
    pub client_cert: Option<ClientCert>,
    /// A proxy for every request, instead of the ones the environment names.
    pub proxy: Option<ProxyOptions>,
    /// The jar cookies are kept in and sent from; `None` gives the client a
    /// private one.
    pub cookies: Option<crate::CookieJar>,
    pub pool_max_idle_per_host: Option<usize>,
    /// How long a connection may take; `None` for the usual 15 seconds.
    pub connect_timeout: Option<Duration>,
    /// What the administrator of this computer allows.
    pub policy: Arc<Policy>,
}

impl ClientOptions {
    pub(crate) fn accepts_invalid_certs(&self) -> bool {
        self.tls.accept_invalid_certs && !self.policy.require_valid_certificates
    }

    pub(crate) fn connect_timeout(&self) -> Duration {
        self.connect_timeout.unwrap_or(CONNECT_TIMEOUT)
    }
}

/// A client certificate and its private key, each a PEM file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientCert {
    pub cert_pem: PathBuf,
    pub key_pem: PathBuf,
}

/// A proxy URL, with `user:pass@` before the host when it needs a login,
/// and the hosts that skip it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyOptions {
    pub url: String,
    /// Comma-separated hosts, domains or CIDR ranges sent directly, as in
    /// `NO_PROXY`. Loopback hosts always are.
    pub bypass: String,
}

/// The TLS version the handshake is restricted to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TlsPin {
    #[default]
    Any,
    /// For servers that break on 1.3.
    Tls12,
    /// For servers that require it.
    Tls13,
}

type Reason = Box<dyn std::error::Error + Send + Sync>;

/// Why a client can't be built from its options. Names the file at fault.
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("Can't read the {what} file {}: {reason}", .path.display())]
    Unreadable {
        what: &'static str,
        path: PathBuf,
        reason: std::io::Error,
    },
    #[error("The {what} file {} is larger than 1 MB", .path.display())]
    TooLarge { what: &'static str, path: PathBuf },
    #[error("The certificate authority file {} is not valid PEM: {reason}", .path.display())]
    InvalidAuthority { path: PathBuf, reason: Reason },
    #[error("The certificate authority file {} holds no certificate", .0.display())]
    EmptyAuthority(PathBuf),
    #[error(
        "The client certificate {} and key {} can't be used: {reason}",
        .cert.cert_pem.display(),
        .cert.key_pem.display()
    )]
    UnusableIdentity { cert: ClientCert, reason: Reason },
    #[error("The proxy URL {url:?} is not valid: {reason}")]
    InvalidProxy { url: String, reason: Reason },
    #[error("The proxy can't be used. {0}")]
    ProxyRefused(#[from] PolicyError),
    #[error("{0}")]
    Rejected(Reason),
}

impl ClientError {
    pub(crate) fn unusable_proxy(url: &str) -> Self {
        Self::InvalidProxy {
            url: url.to_owned(),
            reason: "it isn't the address of a proxy".into(),
        }
    }

    pub(crate) fn invalid_authority(path: &Path, reason: impl Into<Reason>) -> Self {
        Self::InvalidAuthority {
            path: path.to_owned(),
            reason: reason.into(),
        }
    }

    pub(crate) fn unusable_identity(cert: &ClientCert, reason: impl Into<Reason>) -> Self {
        Self::UnusableIdentity {
            cert: cert.clone(),
            reason: reason.into(),
        }
    }
}

/// A client with cookie storage and the given TLS behaviour, or why reqwest
/// rejected the combination.
///
/// TLS settings live on the client because it owns the connection pool, so
/// changing them means building a new one.
pub fn try_build_client(options: TlsOptions) -> Result<Client, ClientError> {
    try_build_client_with(&ClientOptions {
        tls: options,
        ..ClientOptions::default()
    })
}

/// A client for `options`, or why it can't be built: an unreadable or
/// malformed certificate file, a bad proxy URL, or TLS settings reqwest
/// rejects. Errors name the file at fault.
pub fn try_build_client_with(options: &ClientOptions) -> Result<Client, ClientError> {
    let builder = match &options.cookies {
        Some(jar) => Client::builder().cookie_provider(Arc::new(jar.clone())),
        None => Client::builder().cookie_store(true),
    };
    build(
        builder.user_agent(USER_AGENT),
        options,
        env_proxies(&options.policy)?,
    )
}

/// A client that passes other programs' requests on: it adds no cookies and
/// no `User-Agent`, and ignores the proxies the environment names, which may
/// be the very proxy using it.
pub fn try_build_forwarding_client(options: &ClientOptions) -> Result<Client, ClientError> {
    build(Client::builder().no_proxy(), options, Vec::new())
}

fn build(
    builder: ClientBuilder,
    options: &ClientOptions,
    other_proxies: Vec<Proxy>,
) -> Result<Client, ClientError> {
    let tls = options.tls;
    // Bodies are decoded in `response::read`, behind the size cap.
    // Redirects are followed in `transport`, which strips what they mustn't
    // carry to another host.
    let mut builder = builder
        .redirect(redirect::Policy::none())
        .connect_timeout(options.connect_timeout())
        .dns_resolver(Arc::new(crate::timing::TimedResolver))
        .connector_layer(crate::timing::TimedConnect)
        .connector_layer(crate::guard::PolicyGuard(options.policy.clone()))
        .no_gzip()
        .no_brotli()
        .no_deflate()
        .no_zstd();
    if let Some(idle) = options.pool_max_idle_per_host {
        builder = builder.pool_max_idle_per_host(idle);
    }
    if options.accepts_invalid_certs() {
        builder = builder
            .danger_accept_invalid_certs(true)
            .danger_accept_invalid_hostnames(true);
    }
    if tls.http1_only {
        builder = builder.http1_only();
    }
    let pinned = match tls.pin {
        TlsPin::Any => None,
        TlsPin::Tls12 => Some(Version::TLS_1_2),
        TlsPin::Tls13 => Some(Version::TLS_1_3),
    };
    if let Some(version) = pinned {
        builder = builder.min_tls_version(version).max_tls_version(version);
    }
    if let Some(path) = &options.ca_pem {
        let certificates = Certificate::from_pem_bundle(&read_pem(path, "certificate authority")?)
            .map_err(|e| ClientError::invalid_authority(path, e))?;
        if certificates.is_empty() {
            return Err(ClientError::EmptyAuthority(path.clone()));
        }
        builder = builder.tls_certs_merge(certificates);
    }
    if let Some(cert) = &options.client_cert {
        let mut pem = read_pem(&cert.cert_pem, "client certificate")?;
        pem.push(b'\n');
        pem.extend(read_pem(&cert.key_pem, "client key")?);
        let identity =
            Identity::from_pem(&pem).map_err(|e| ClientError::unusable_identity(cert, e))?;
        builder = builder.identity(identity);
    }
    match &options.proxy {
        Some(proxy) => {
            options.policy.check_address(&proxy.url)?;
            builder = builder.proxy(explicit_proxy(proxy)?);
        }
        None => {
            for proxy in other_proxies {
                builder = builder.proxy(proxy);
            }
        }
    }
    builder.build().map_err(|e| ClientError::Rejected(e.into()))
}

/// The bytes of the PEM file at `path`, or an error naming it as `what`.
pub(crate) fn read_pem(path: &Path, what: &'static str) -> Result<Vec<u8>, ClientError> {
    const LIMIT: u64 = 1024 * 1024;
    let unreadable = |reason| ClientError::Unreadable {
        what,
        path: path.to_owned(),
        reason,
    };
    if std::fs::metadata(path).map_err(unreadable)?.len() > LIMIT {
        return Err(ClientError::TooLarge {
            what,
            path: path.to_owned(),
        });
    }
    std::fs::read(path).map_err(unreadable)
}

/// The proxy `options` describe, never used for loopback hosts or the
/// listed bypass hosts.
fn explicit_proxy(options: &ProxyOptions) -> Result<Proxy, ClientError> {
    let proxy = check_proxy(options)?;
    Ok(proxy.no_proxy(NoProxy::from_string(&bypassed(&options.bypass))))
}

pub(crate) fn check_proxy(options: &ProxyOptions) -> Result<Proxy, ClientError> {
    let url = options.url.trim();
    Proxy::all(url).map_err(|reason| ClientError::InvalidProxy {
        url: url.to_owned(),
        reason: reason.into(),
    })
}

/// The hosts that go around a proxy: the `listed` ones and this computer.
pub(crate) fn bypassed(listed: &str) -> String {
    match listed.trim() {
        "" => LOOPBACK.to_owned(),
        listed => format!("{LOOPBACK},{listed}"),
    }
}

/// The proxies `HTTP_PROXY`, `HTTPS_PROXY` and `ALL_PROXY` (or their
/// lower-case forms) name, read as reqwest reads them, but never used for
/// [`LOOPBACK`] hosts or those `NO_PROXY` lists. The first that applies to
/// a URL wins, so a scheme's own proxy goes before `ALL_PROXY`.
fn env_proxies(policy: &Policy) -> Result<Vec<Proxy>, PolicyError> {
    let bypass = match first_env(&["NO_PROXY", "no_proxy"]) {
        Some(listed) => bypassed(&listed),
        None => LOOPBACK.to_owned(),
    };
    let [http, https, all] = [
        ["HTTP_PROXY", "http_proxy"],
        ["HTTPS_PROXY", "https_proxy"],
        ["ALL_PROXY", "all_proxy"],
    ]
    .map(|names| first_env(&names).filter(|url| !url.trim().is_empty()));
    for url in [&http, &https, &all].into_iter().flatten() {
        policy.check_address(url)?;
    }
    let proxies = [
        http.and_then(|url| Proxy::http(url).ok()),
        https.and_then(|url| Proxy::https(url).ok()),
        all.and_then(|url| Proxy::all(url).ok()),
    ];
    Ok(proxies
        .into_iter()
        .flatten()
        .map(|proxy| proxy.no_proxy(NoProxy::from_string(&bypass)))
        .collect())
}

pub(crate) fn first_env(names: &[&str]) -> Option<String> {
    names.iter().find_map(|name| std::env::var(name).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_option_combination_builds_without_falling_back() {
        for accept_invalid_certs in [false, true] {
            for http1_only in [false, true] {
                for pin in [TlsPin::Any, TlsPin::Tls12, TlsPin::Tls13] {
                    let options = TlsOptions {
                        accept_invalid_certs,
                        http1_only,
                        pin,
                    };
                    assert!(try_build_client(options).is_ok(), "{options:?}");
                }
            }
        }
    }

    #[test]
    fn a_pool_size_builds_including_none_idle() {
        for idle in [0, 1, 2_000] {
            let options = ClientOptions {
                pool_max_idle_per_host: Some(idle),
                ..ClientOptions::default()
            };
            assert!(try_build_client_with(&options).is_ok(), "{idle}");
        }
    }

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/tls")
            .join(name)
    }

    #[test]
    fn a_ca_file_a_client_certificate_and_a_proxy_build() {
        let options = ClientOptions {
            ca_pem: Some(fixture("ca.pem")),
            client_cert: Some(ClientCert {
                cert_pem: fixture("client.pem"),
                key_pem: fixture("client.key"),
            }),
            proxy: Some(ProxyOptions {
                url: "http://user:pw@127.0.0.1:3128".into(),
                bypass: "internal.test, 10.0.0.0/8".into(),
            }),
            ..ClientOptions::default()
        };
        assert!(try_build_client_with(&options).is_ok());
    }

    #[test]
    fn bad_files_and_urls_say_what_is_wrong() {
        let missing = ClientOptions {
            ca_pem: Some(fixture("missing.pem")),
            ..ClientOptions::default()
        };
        let error = try_build_client_with(&missing).unwrap_err().to_string();
        assert!(
            error.starts_with("Can't read the certificate authority file")
                && error.contains("missing.pem"),
            "{error}"
        );

        let key_as_ca = ClientOptions {
            ca_pem: Some(fixture("client.key")),
            ..ClientOptions::default()
        };
        let error = try_build_client_with(&key_as_ca).unwrap_err().to_string();
        assert!(
            error.contains("holds no certificate") || error.contains("not valid PEM"),
            "{error}"
        );

        let swapped = ClientOptions {
            client_cert: Some(ClientCert {
                cert_pem: fixture("client.key"),
                key_pem: fixture("client.key"),
            }),
            ..ClientOptions::default()
        };
        let error = try_build_client_with(&swapped).unwrap_err().to_string();
        assert!(error.starts_with("The client certificate"), "{error}");

        let proxy = ClientOptions {
            proxy: Some(ProxyOptions {
                url: "not a url".into(),
                bypass: String::new(),
            }),
            ..ClientOptions::default()
        };
        let error = try_build_client_with(&proxy).unwrap_err().to_string();
        assert!(error.starts_with("The proxy URL"), "{error}");
    }

    #[test]
    fn default_options_are_all_off() {
        assert_eq!(
            TlsOptions::default(),
            TlsOptions {
                accept_invalid_certs: false,
                http1_only: false,
                pin: TlsPin::Any,
            }
        );
    }
}
