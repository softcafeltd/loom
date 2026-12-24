//! What holds for every protocol alike: which servers are trusted, what is
//! shown to them, and that a proxy is never gone around.
#![cfg(all(feature = "grpc", feature = "mqtt"))]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use loom_core::domain::collection::SavedRequest;
use loom_core::domain::mqtt::MqttOptions;
use loom_core::domain::protocol::Protocol;
use loom_core::policy::Policy;
use loom_core::run::{HttpTransport as _, SendOptions};
use loom_http::grpc::GrpcClient;
use loom_http::{
    ClientCert, ClientOptions, ProxyOptions, ReqwestTransport, TlsOptions, TlsPin, dial, mqtt,
    socketio, try_build_client_with, websocket,
};
use loom_testkit::TempDir;
use rcgen::{
    BasicConstraints, CertificateParams, CertifiedIssuer, DistinguishedName, DnType, IsCa, KeyPair,
    date_time_ymd,
};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::WebPkiClientVerifier;
use rustls::{RootCertStore, ServerConfig, SupportedProtocolVersion};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Mutex;
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;

const PATIENCE: Duration = Duration::from_secs(20);
const EVERY_PROTOCOL: [Protocol; 5] = [
    Protocol::Http,
    Protocol::WebSocket,
    Protocol::SocketIo,
    Protocol::Mqtt,
    Protocol::Grpc,
];

fn named(name: &str) -> DistinguishedName {
    let mut full = DistinguishedName::new();
    full.push(DnType::CommonName, name);
    full
}

struct Authority {
    dir: TempDir,
    issuer: CertifiedIssuer<'static, KeyPair>,
}

impl Authority {
    fn new() -> Self {
        let mut params = CertificateParams::default();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.distinguished_name = named(&format!("Test CA {}", uuid::Uuid::new_v4()));
        let issuer = CertifiedIssuer::self_signed(params, KeyPair::generate().unwrap()).unwrap();
        let dir = TempDir::new("connections");
        std::fs::write(dir.path().join("ca.pem"), issuer.pem()).unwrap();
        Self { dir, issuer }
    }

    fn sign(&self, name: &str, last_year: i32) -> (String, String) {
        let mut params = CertificateParams::new(vec![name.to_owned()]).unwrap();
        params.distinguished_name = named(name);
        params.not_before = date_time_ymd(2020, 1, 1);
        params.not_after = date_time_ymd(last_year, 1, 1);
        let key = KeyPair::generate().unwrap();
        let cert = params.signed_by(&key, &self.issuer).unwrap();
        (cert.pem(), key.serialize_pem())
    }

    fn server(&self, name: &str, last_year: i32) -> ServerSetup {
        ServerSetup {
            identity: self.sign(name, last_year),
            client_ca: None,
            versions: vec![&rustls::version::TLS12, &rustls::version::TLS13],
        }
    }

    fn options(&self) -> ClientOptions {
        ClientOptions {
            ca_pem: Some(self.dir.path().join("ca.pem")),
            connect_timeout: Some(Duration::from_secs(5)),
            ..ClientOptions::default()
        }
    }

    fn write(&self, name: &str, pem: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::write(&path, pem).unwrap();
        path
    }
}

struct ServerSetup {
    identity: (String, String),
    client_ca: Option<String>,
    versions: Vec<&'static SupportedProtocolVersion>,
}

/// Counts the connections on which the client said something after a
/// complete handshake, and then hangs up.
struct Server {
    port: u16,
    heard: Arc<AtomicUsize>,
}

impl Server {
    async fn start(setup: ServerSetup) -> Self {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let builder = ServerConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&setup.versions)
            .unwrap();
        let builder = match &setup.client_ca {
            Some(pem) => {
                let mut roots = RootCertStore::empty();
                roots
                    .add(CertificateDer::from_pem_slice(pem.as_bytes()).unwrap())
                    .unwrap();
                let verifier =
                    WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider)
                        .build()
                        .unwrap();
                builder.with_client_cert_verifier(verifier)
            }
            None => builder.with_no_client_auth(),
        };
        let (cert, key) = setup.identity;
        let mut config = builder
            .with_single_cert(
                vec![CertificateDer::from_pem_slice(cert.as_bytes()).unwrap()],
                PrivateKeyDer::from_pem_slice(key.as_bytes()).unwrap(),
            )
            .unwrap();
        config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let heard = Arc::<AtomicUsize>::default();
        let count = Arc::clone(&heard);
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                if let Ok(mut stream) = acceptor.accept(stream).await
                    && matches!(stream.read(&mut [0; 16]).await, Ok(1..))
                {
                    count.fetch_add(1, Ordering::SeqCst);
                }
            }
        });
        Self { port, heard }
    }

    fn heard(&self) -> usize {
        self.heard.swap(0, Ordering::SeqCst)
    }
}

/// Opens a connection as `protocol` does. The servers here never answer, so
/// it always ends in an error.
async fn attempt(
    protocol: Protocol,
    encrypted: bool,
    host: &str,
    options: &ClientOptions,
) -> String {
    let scheme = match (protocol, encrypted) {
        (Protocol::Http, true) => "https",
        (Protocol::Http, false) => "http",
        (Protocol::Mqtt, true) => "mqtts",
        (Protocol::Mqtt, false) => "mqtt",
        (Protocol::Grpc, true) => "grpcs",
        (Protocol::Grpc, false) => "grpc",
        (_, true) => "wss",
        (_, false) => "ws",
    };
    let url = format!("{scheme}://{host}");
    let trying = async {
        match protocol {
            Protocol::WebSocket => websocket::connect(&url, options)
                .await
                .map(drop)
                .map_err(|e| e.to_string()),
            Protocol::SocketIo => socketio::connect(&url, "/", None, options)
                .await
                .map(drop)
                .map_err(|e| e.to_string()),
            Protocol::Mqtt => mqtt::connect(&url, MqttOptions::default(), options)
                .await
                .map(drop)
                .map_err(|e| e.to_string()),
            Protocol::Http | Protocol::Grpc => {
                let mut request = SavedRequest::new_in(String::new(), "call".into());
                request.protocol = protocol;
                request.url = url;
                request.protocol_options.grpc.method = "shop.v1.Shop/GetItem".into();
                ReqwestTransport::new(try_build_client_with(options).unwrap())
                    .with_grpc(GrpcClient::new(options.clone()))
                    .send(
                        request.resolve(None),
                        &SendOptions {
                            timeout: Duration::from_secs(5),
                            ..SendOptions::default()
                        },
                    )
                    .await
                    .map(drop)
                    .map_err(|e| e.to_string())
            }
        }
    };
    timeout(PATIENCE, trying).await.unwrap().unwrap_err()
}

#[tokio::test]
async fn only_a_valid_certificate_of_a_trusted_authority_for_the_host_is_accepted() {
    let (ours, other) = (Authority::new(), Authority::new());
    let good = Server::start(ours.server("localhost", 2090)).await;
    let untrusted = Server::start(other.server("localhost", 2090)).await;
    let expired = Server::start(ours.server("localhost", 2021)).await;
    let wrong_host = Server::start(ours.server("other.test", 2090)).await;
    let options = ours.options();
    for protocol in EVERY_PROTOCOL {
        let host = format!("localhost:{}", good.port);
        let ended = attempt(protocol, true, &host, &options).await;
        assert!(good.heard() > 0, "{protocol:?}: {ended}");
        for (what, server) in [
            ("untrusted", &untrusted),
            ("expired", &expired),
            ("wrong host", &wrong_host),
        ] {
            let error = attempt(
                protocol,
                true,
                &format!("localhost:{}", server.port),
                &options,
            )
            .await;
            assert_eq!(server.heard(), 0, "{protocol:?} accepts one that is {what}");
            assert!(
                error.to_lowercase().contains("certificate"),
                "{protocol:?}, {what}: {error}"
            );
        }
    }
}

#[tokio::test]
async fn the_client_certificate_and_the_tls_version_apply_to_every_protocol() {
    let authority = Authority::new();
    let (cert, key) = authority.sign("client", 2090);
    let asking = Server::start(ServerSetup {
        client_ca: Some(authority.issuer.pem()),
        ..authority.server("localhost", 2090)
    })
    .await;
    let old = Server::start(ServerSetup {
        versions: vec![&rustls::version::TLS12],
        ..authority.server("localhost", 2090)
    })
    .await;
    let plain = authority.options();
    let with_cert = ClientOptions {
        client_cert: Some(ClientCert {
            cert_pem: authority.write("client.pem", &cert),
            key_pem: authority.write("client.key", &key),
        }),
        ..plain.clone()
    };
    let newest_only = ClientOptions {
        tls: TlsOptions {
            pin: TlsPin::Tls13,
            ..TlsOptions::default()
        },
        ..plain.clone()
    };
    for protocol in EVERY_PROTOCOL {
        let host = format!("localhost:{}", asking.port);
        attempt(protocol, true, &host, &plain).await;
        assert_eq!(asking.heard(), 0, "{protocol:?} without a certificate");
        attempt(protocol, true, &host, &with_cert).await;
        assert!(asking.heard() > 0, "{protocol:?} shows the certificate");
        let host = format!("localhost:{}", old.port);
        attempt(protocol, true, &host, &plain).await;
        assert!(old.heard() > 0, "{protocol:?} speaks TLS 1.2");
        attempt(protocol, true, &host, &newest_only).await;
        assert_eq!(old.heard(), 0, "{protocol:?} keeps to TLS 1.3");
    }
}

/// A proxy that notes what it is asked and passes everything to one port.
struct Proxy {
    port: u16,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Proxy {
    async fn start(answer: &'static str, to: u16) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = Arc::<Mutex<Vec<String>>>::default();
        let heads = Arc::clone(&asked);
        tokio::spawn(async move {
            while let Ok((mut client, _)) = listener.accept().await {
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    let Ok(byte) = client.read_u8().await else {
                        break;
                    };
                    head.push(byte);
                }
                heads
                    .lock()
                    .await
                    .push(String::from_utf8_lossy(&head).into_owned());
                client.write_all(answer.as_bytes()).await.unwrap();
                if answer.contains(" 200 ") {
                    tokio::spawn(async move {
                        let mut server = tokio::net::TcpStream::connect(("127.0.0.1", to))
                            .await
                            .unwrap();
                        let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
                    });
                }
            }
        });
        Self { port, asked }
    }

    fn options(&self, base: ClientOptions, login: &str, bypass: &str) -> ClientOptions {
        ClientOptions {
            proxy: Some(ProxyOptions {
                url: format!("http://{login}127.0.0.1:{}", self.port),
                bypass: bypass.to_owned(),
            }),
            ..base
        }
    }
}

const OPEN: &str = "HTTP/1.1 200 OK\r\nVia: test\r\n\r\n";

#[tokio::test]
async fn every_protocol_goes_through_the_proxy_with_its_login() {
    let authority = Authority::new();
    let server = Server::start(authority.server("service.test", 2090)).await;
    let proxy = Proxy::start(OPEN, server.port).await;
    let options = proxy.options(authority.options(), "ada:p%40ss@", "");
    for protocol in EVERY_PROTOCOL {
        attempt(protocol, true, "service.test:9443", &options).await;
        assert!(server.heard() > 0, "{protocol:?} reaches the server");
        for asked in std::mem::take(&mut *proxy.asked.lock().await) {
            assert!(
                asked.starts_with("CONNECT service.test:9443 HTTP/1.1\r\n"),
                "{protocol:?}: {asked}"
            );
            assert!(
                asked
                    .to_lowercase()
                    .contains("proxy-authorization: basic ywrhonbac3m="),
                "{protocol:?}: {asked}"
            );
        }
        attempt(protocol, false, "service.test:9080", &options).await;
        let asked = std::mem::take(&mut *proxy.asked.lock().await);
        assert!(
            asked.iter().any(|head| head.contains("service.test:9080")),
            "{protocol:?} without encryption: {asked:?}"
        );
    }
}

#[tokio::test]
async fn a_proxy_that_refuses_ends_the_connection_and_says_why() {
    let refusing = Proxy::start("HTTP/1.1 403 Forbidden\r\n\r\n", 0).await;
    let asking = Proxy::start("HTTP/1.1 407 Login\r\n\r\n", 0).await;
    let babbling = Proxy::start("SSH-2.0-x\r\n\r\n", 0).await;
    let direct = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = format!("localhost.:{}", direct.local_addr().unwrap().port());
    for protocol in EVERY_PROTOCOL {
        for (proxy, problem) in [
            (&refusing, "403"),
            (&asking, "asks for a login"),
            (&babbling, "isn't HTTP"),
        ] {
            let options = proxy.options(ClientOptions::default(), "", "");
            let error = attempt(protocol, true, &target, &options).await;
            if protocol != Protocol::Http {
                assert!(error.contains(problem), "{protocol:?}: {error}");
            }
        }
    }
    let gone_around = timeout(Duration::from_millis(50), direct.accept()).await;
    assert!(gone_around.is_err(), "something went around the proxy");
}

#[tokio::test]
async fn a_proxy_that_cant_be_used_is_an_error_and_bypassed_hosts_go_direct() {
    let authority = Authority::new();
    let server = Server::start(authority.server("localhost", 2090)).await;
    let proxy = Proxy::start(OPEN, server.port).await;
    let host = format!("localhost:{}", server.port);
    let options = proxy.options(authority.options(), "", "other.example, .test");
    for protocol in EVERY_PROTOCOL {
        attempt(protocol, true, &host, &options).await;
        assert!(server.heard() > 0, "{protocol:?} reaches this computer");
        attempt(protocol, true, "none.test", &options).await;
        assert!(proxy.asked.lock().await.is_empty(), "{protocol:?}");
    }
    for (url, problem) in [
        ("socks5://127.0.0.1:1", "socks5 proxy"),
        ("ftp://127.0.0.1:1", "proxy URL"),
        ("not a proxy", "proxy URL"),
    ] {
        let options = ClientOptions {
            proxy: Some(ProxyOptions {
                url: url.into(),
                bypass: String::new(),
            }),
            ..ClientOptions::default()
        };
        for protocol in [
            Protocol::WebSocket,
            Protocol::SocketIo,
            Protocol::Mqtt,
            Protocol::Grpc,
        ] {
            let error = match protocol {
                Protocol::Grpc => dial("service.test", 443, &options)
                    .await
                    .map(drop)
                    .unwrap_err()
                    .to_string(),
                _ => attempt(protocol, true, "service.test", &options).await,
            };
            assert!(error.contains(problem), "{protocol:?}, {url}: {error}");
        }
    }
}

fn policy(text: &str) -> Arc<Policy> {
    Arc::new(Policy::parse(text))
}

#[tokio::test]
async fn no_protocol_reaches_a_host_the_policy_does_not_allow() {
    let authority = Authority::new();
    let server = Server::start(authority.server("localhost", 2090)).await;
    let plain = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let plain_host = format!("localhost:{}", plain.local_addr().unwrap().port());
    let host = format!("localhost:{}", server.port);
    let with = |policy: Arc<Policy>| ClientOptions {
        policy,
        ..authority.options()
    };
    let elsewhere = with(policy(r#"{"allowed_hosts": ["api.test", "localhost:1"]}"#));
    let here = with(policy(r#"{"allowed_hosts": ["localhost"]}"#));
    let broken = with(policy("{"));
    for protocol in EVERY_PROTOCOL {
        attempt(protocol, true, &host, &here).await;
        assert!(server.heard() > 0, "{protocol:?} reaches an allowed host");
        for (options, problem) in [(&elsewhere, "does not allow"), (&broken, "can't be read")] {
            let error = attempt(protocol, true, &host, options).await;
            assert_eq!(server.heard(), 0, "{protocol:?}");
            assert!(error.contains(problem), "{protocol:?}: {error}");
            attempt(protocol, false, &plain_host, options).await;
        }
    }
    let reached = timeout(Duration::from_millis(50), plain.accept()).await;
    assert!(reached.is_err(), "a connection was opened all the same");
}

#[tokio::test]
async fn a_proxy_the_policy_does_not_allow_is_never_asked() {
    let proxy = Proxy::start(OPEN, 0).await;
    let options = proxy.options(
        ClientOptions {
            policy: policy(r#"{"allowed_hosts": ["service.test"]}"#),
            ..ClientOptions::default()
        },
        "ada:secret@",
        "",
    );
    let error = try_build_client_with(&options).unwrap_err().to_string();
    assert!(
        error.contains("127.0.0.1") && !error.contains("secret"),
        "{error}"
    );
    for protocol in [Protocol::WebSocket, Protocol::SocketIo, Protocol::Mqtt] {
        let error = attempt(protocol, true, "service.test:9443", &options).await;
        assert!(error.contains("The proxy can't be used"), "{error}");
    }
    assert!(proxy.asked.lock().await.is_empty());
}

#[tokio::test]
async fn certificates_stay_checked_when_the_policy_says_so() {
    let (ours, other) = (Authority::new(), Authority::new());
    let untrusted = Server::start(other.server("localhost", 2090)).await;
    let host = format!("localhost:{}", untrusted.port);
    let careless = ClientOptions {
        tls: TlsOptions {
            accept_invalid_certs: true,
            ..TlsOptions::default()
        },
        ..ours.options()
    };
    let held = ClientOptions {
        policy: policy(r#"{"require_valid_certificates": true}"#),
        ..careless.clone()
    };
    for protocol in EVERY_PROTOCOL {
        attempt(protocol, true, &host, &careless).await;
        assert!(untrusted.heard() > 0, "{protocol:?}");
        attempt(protocol, true, &host, &held).await;
        assert_eq!(untrusted.heard(), 0, "{protocol:?}");
    }
}
