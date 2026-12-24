//! A plain or encrypted byte stream to a server, for the protocols reqwest
//! doesn't speak.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::select_ok;
use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpStream, lookup_host};
use tokio::time::{sleep, timeout};
use tokio_rustls::TlsConnector;

use crate::client::ClientOptions;
use crate::error::ConnectError;
use crate::proxy::{self, EnvProxies};
use crate::tls;

pub(crate) trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Address {
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) is_encrypted: bool,
    pub(crate) env_proxies: EnvProxies,
}

/// The schemes of a protocol and the ports they stand for.
#[cfg(any(feature = "mqtt", feature = "grpc"))]
pub(crate) struct Schemes {
    pub(crate) name: &'static str,
    pub(crate) plain: &'static [&'static str],
    pub(crate) encrypted: &'static [&'static str],
    pub(crate) plain_port: u16,
    pub(crate) encrypted_port: u16,
    pub(crate) env_proxies: EnvProxies,
}

#[cfg(any(feature = "mqtt", feature = "grpc"))]
impl Schemes {
    /// Reads `typed`; an address without a scheme is a plain one.
    pub(crate) fn read(&self, typed: &str) -> Result<Address, ConnectError> {
        let typed = typed.trim();
        let whole = if typed.contains("://") {
            typed.to_owned()
        } else {
            format!("{}://{typed}", self.plain[0])
        };
        let invalid = |reason: String| ConnectError::InvalidAddress {
            address: typed.to_owned(),
            reason,
        };
        let (scheme, rest) = whole.split_once("://").unwrap_or_default();
        let is_encrypted = self
            .encrypted
            .iter()
            .any(|known| scheme.eq_ignore_ascii_case(known));
        if !is_encrypted
            && !self
                .plain
                .iter()
                .any(|known| scheme.eq_ignore_ascii_case(known))
        {
            return Err(ConnectError::UnknownScheme {
                protocol: self.name,
                scheme: scheme.to_owned(),
                plain: self.plain[0],
                encrypted: self.encrypted[0],
            });
        }
        // A scheme the parser doesn't know, so that no port is dropped for
        // being the usual one.
        let url =
            reqwest::Url::parse(&format!("server://{rest}")).map_err(|e| invalid(e.to_string()))?;
        let host = url
            .host_str()
            .filter(|host| !host.is_empty())
            .ok_or_else(|| invalid("it names no host".to_owned()))?;
        Ok(Address {
            host: host.trim_matches(['[', ']']).to_owned(),
            port: url.port().unwrap_or(if is_encrypted {
                self.encrypted_port
            } else {
                self.plain_port
            }),
            is_encrypted,
            env_proxies: self.env_proxies,
        })
    }
}

impl std::fmt::Display for Address {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.host.contains(':') {
            write!(f, "[{}]:{}", self.host, self.port)
        } else {
            write!(f, "{}:{}", self.host, self.port)
        }
    }
}

/// How long an address of a host is tried before the next one is tried too.
const HEAD_START: Duration = Duration::from_millis(200);

/// Connects to whichever address of the host answers first. `localhost` is
/// often an IPv6 address nobody listens on, which Windows takes two seconds
/// to find out.
pub(crate) async fn reach(address: &Address) -> io::Result<Box<dyn Stream>> {
    let found = lookup_host((address.host.as_str(), address.port)).await?;
    let attempts: Vec<_> = found
        .zip(0_u32..)
        .map(|(to, nth)| {
            Box::pin(async move {
                sleep(HEAD_START * nth).await;
                TcpStream::connect(to).await
            })
        })
        .collect();
    if attempts.is_empty() {
        return Err(io::Error::other("the host has no address"));
    }
    let (stream, _) = select_ok(attempts).await?;
    let _ = stream.set_nodelay(true);
    Ok(Box::new(stream))
}

/// A plain connection to `host`, through the proxy of `options` but none the
/// environment names. For passing on the bytes of another program.
pub async fn dial(
    host: &str,
    port: u16,
    options: &ClientOptions,
) -> Result<impl AsyncRead + AsyncWrite + Send + Unpin + 'static, ConnectError> {
    let address = Address {
        host: host.trim_matches(['[', ']']).to_owned(),
        port,
        is_encrypted: false,
        env_proxies: EnvProxies::Ignored,
    };
    open(&address, options, &[]).await
}

/// Connects to `address`, through the proxy that is set, offering
/// `protocols` when it is encrypted.
pub(crate) async fn open(
    address: &Address,
    client: &ClientOptions,
    protocols: &[&[u8]],
) -> Result<Box<dyn Stream>, ConnectError> {
    client.policy.check_host(&address.to_string())?;
    let after = client.connect_timeout();
    timeout(after, establish(address, client, protocols))
        .await
        .unwrap_or_else(|_| {
            Err(ConnectError::TimedOut {
                address: address.to_string(),
                after,
            })
        })
}

async fn establish(
    address: &Address,
    client: &ClientOptions,
    protocols: &[&[u8]],
) -> Result<Box<dyn Stream>, ConnectError> {
    let stream = match proxy::between(address, client)? {
        Some(proxy) => proxy::tunnel(&proxy, address, client).await?,
        None => reach(address)
            .await
            .map_err(|reason| ConnectError::Unreachable {
                address: address.to_string(),
                reason,
            })?,
    };
    if address.is_encrypted {
        encrypt(stream, &address.host, client, protocols).await
    } else {
        Ok(stream)
    }
}

pub(crate) async fn encrypt(
    stream: Box<dyn Stream>,
    host: &str,
    client: &ClientOptions,
    protocols: &[&[u8]],
) -> Result<Box<dyn Stream>, ConnectError> {
    let name = ServerName::try_from(host.to_owned()).map_err(|e| ConnectError::InvalidHost {
        host: host.to_owned(),
        reason: e.to_string(),
    })?;
    let mut config = tls::client_config(client)?;
    config.alpn_protocols = protocols.iter().map(|name| name.to_vec()).collect();
    let stream = TlsConnector::from(Arc::new(config))
        .connect(name, stream)
        .await
        .map_err(|reason| ConnectError::Handshake {
            host: host.to_owned(),
            reason,
        })?;
    Ok(Box::new(stream))
}

#[cfg(test)]
#[cfg(any(feature = "mqtt", feature = "grpc"))]
mod tests {
    use super::*;

    const SCHEMES: Schemes = Schemes {
        name: "Test",
        plain: &["plain", "http"],
        encrypted: &["secret"],
        plain_port: 80,
        encrypted_port: 443,
        env_proxies: EnvProxies::Web,
    };

    #[test]
    fn addresses_name_a_host_a_port_and_whether_it_is_encrypted() {
        let read = |typed: &str| {
            SCHEMES
                .read(typed)
                .map(|address| (address.to_string(), address.is_encrypted))
                .map_err(|e| e.to_string())
        };
        assert_eq!(read("localhost"), Ok(("localhost:80".into(), false)));
        assert_eq!(read("localhost:81"), Ok(("localhost:81".into(), false)));
        assert_eq!(read("Secret://h/x"), Ok(("h:443".into(), true)));
        assert_eq!(read("http://[::1]:99"), Ok(("[::1]:99".into(), false)));
        assert_eq!(read(" secret://h:1 "), Ok(("h:1".into(), true)));
        for bad in ["", "ws://h", "plain://", "plain://h:99999"] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }
}
