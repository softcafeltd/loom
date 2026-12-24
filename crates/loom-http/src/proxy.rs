//! Which proxy a connection goes through, and the way through it, for the
//! connections reqwest doesn't make.

use hyper_util::client::proxy::matcher::{Intercept, Matcher};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use crate::client::{ClientError, ClientOptions, LOOPBACK, bypassed, check_proxy, first_env};
use crate::connect::{Address, Stream, encrypt, reach};
use crate::error::ConnectError;

/// The proxies of the environment a connection takes when none is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EnvProxies {
    /// `HTTP_PROXY`, `HTTPS_PROXY` and `ALL_PROXY`, as HTTP requests do.
    Web,
    /// Only `ALL_PROXY`: the others are for the web.
    #[cfg(feature = "mqtt")]
    All,
    Ignored,
}

const LONGEST_ANSWER: usize = 16 * 1024;

/// The proxy between here and `address`, or `None` when it is reached
/// directly. A proxy that is set but can't be understood is an error, so
/// nothing goes around it.
pub(crate) fn between(
    address: &Address,
    options: &ClientOptions,
) -> Result<Option<Intercept>, ConnectError> {
    let matcher = match &options.proxy {
        Some(proxy) => {
            check_proxy(proxy)?;
            let url = proxy.url.trim();
            let probe = Matcher::builder().all(url).build();
            if probe
                .intercept(&http::Uri::from_static("http://localhost/"))
                .is_none()
            {
                return Err(ClientError::unusable_proxy(url).into());
            }
            Matcher::builder()
                .all(url)
                .no(bypassed(&proxy.bypass))
                .build()
        }
        None => from_environment(address.env_proxies),
    };
    let scheme = if address.is_encrypted {
        "https"
    } else {
        "http"
    };
    let target = format!("{scheme}://{address}/")
        .parse::<http::Uri>()
        .map_err(|e| ConnectError::InvalidHost {
            host: address.host.clone(),
            reason: e.to_string(),
        })?;
    Ok(matcher.intercept(&target))
}

fn from_environment(which: EnvProxies) -> Matcher {
    let named = |names: &[&str]| first_env(names).unwrap_or_default();
    let all = named(&["ALL_PROXY", "all_proxy"]);
    let no = match first_env(&["NO_PROXY", "no_proxy"]) {
        Some(listed) => bypassed(&listed),
        None => LOOPBACK.to_owned(),
    };
    let builder = Matcher::builder().no(no);
    match which {
        EnvProxies::Web => builder
            .all(all)
            .http(named(&["HTTP_PROXY", "http_proxy"]))
            .https(named(&["HTTPS_PROXY", "https_proxy"])),
        #[cfg(feature = "mqtt")]
        EnvProxies::All => builder.all(all),
        EnvProxies::Ignored => builder,
    }
    .build()
}

/// Asks `proxy` for a connection to `address` and returns it.
pub(crate) async fn tunnel(
    proxy: &Intercept,
    address: &Address,
    options: &ClientOptions,
) -> Result<Box<dyn Stream>, ConnectError> {
    let uri = proxy.uri();
    let is_encrypted = match uri.scheme_str() {
        Some("http") => false,
        Some("https") => true,
        other => {
            return Err(ConnectError::ProxyKind(
                other.unwrap_or_default().to_owned(),
            ));
        }
    };
    let gate = Address {
        host: uri
            .host()
            .unwrap_or_default()
            .trim_matches(['[', ']'])
            .to_owned(),
        port: uri
            .port_u16()
            .unwrap_or(if is_encrypted { 443 } else { 80 }),
        is_encrypted,
        env_proxies: EnvProxies::Ignored,
    };
    options
        .policy
        .check_host(&gate.to_string())
        .map_err(ClientError::ProxyRefused)?;
    let mut stream = reach(&gate)
        .await
        .map_err(|reason| ConnectError::Unreachable {
            address: format!("the proxy {gate}"),
            reason,
        })?;
    if is_encrypted {
        stream = encrypt(stream, &gate.host, options, &[]).await?;
    }
    let login = proxy
        .basic_auth()
        .and_then(|login| login.to_str().ok())
        .map(|login| format!("Proxy-Authorization: {login}\r\n"))
        .unwrap_or_default();
    let ask = format!("CONNECT {address} HTTP/1.1\r\nHost: {address}\r\n{login}\r\n");
    let status =
        ask_for(&mut stream, &ask)
            .await
            .map_err(|reason| ConnectError::NoProxyAnswer {
                proxy: gate.to_string(),
                reason,
            })?;
    match status {
        200..=299 => Ok(stream),
        407 => Err(ConnectError::ProxyLogin(gate.to_string())),
        status => Err(ConnectError::ProxyRefused {
            proxy: gate.to_string(),
            address: address.to_string(),
            status,
        }),
    }
}

/// Sends `ask` and reads the status that answers it, and not one byte past
/// its head: what follows belongs to the tunnel.
async fn ask_for(stream: &mut Box<dyn Stream>, ask: &str) -> std::io::Result<u16> {
    stream.write_all(ask.as_bytes()).await?;
    stream.flush().await?;
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() == LONGEST_ANSWER {
            return Err(std::io::Error::other("its answer is too long"));
        }
        head.push(stream.read_u8().await?);
    }
    let head = String::from_utf8_lossy(&head);
    let mut words = head.split_ascii_whitespace();
    let is_http = words.next().is_some_and(|word| word.starts_with("HTTP/"));
    words
        .next()
        .filter(|_| is_http)
        .and_then(|status| status.parse().ok())
        .ok_or_else(|| std::io::Error::other("its answer isn't HTTP"))
}
