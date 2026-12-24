//! Custom certificate authorities, client certificates and an explicit
//! proxy, against local servers.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use loom_core::domain::collection::SavedRequest;
use loom_core::domain::response::HttpResponse;
use loom_core::run::{Runner, SendOptions};
use loom_http::{ClientCert, ClientOptions, ProxyOptions, ReqwestTransport, try_build_client_with};
use loom_testkit::tls::{Authority, Identity};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::WebPkiClientVerifier;
use rustls::{RootCertStore, ServerConfig, ServerConnection, StreamOwned};

const PATIENCE: Duration = Duration::from_secs(10);
const OK: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";

fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

fn server_config(authority: &Authority, require_client_cert: bool) -> Arc<ServerConfig> {
    let Identity { cert_pem, key_pem } = authority.sign("localhost");
    let certs = vec![CertificateDer::from_pem_slice(cert_pem.as_bytes()).unwrap()];
    let key = PrivateKeyDer::from_pem_slice(key_pem.as_bytes()).unwrap();
    let builder = ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .unwrap();
    let builder = if require_client_cert {
        let mut roots = RootCertStore::empty();
        roots
            .add(CertificateDer::from_pem_slice(authority.pem().as_bytes()).unwrap())
            .unwrap();
        let verifier = WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider())
            .build()
            .unwrap();
        builder.with_client_cert_verifier(verifier)
    } else {
        builder.with_no_client_auth()
    };
    Arc::new(builder.with_single_cert(certs, key).unwrap())
}

/// An HTTPS server on `localhost` that answers one request with `200 ok`
/// once the handshake succeeds, and reports whether a request arrived.
fn https_server(authority: &Authority, require_client_cert: bool) -> (String, JoinHandle<bool>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "https://localhost:{}/secure",
        listener.local_addr().unwrap().port()
    );
    let config = server_config(authority, require_client_cert);
    let handle = thread::spawn(move || {
        let (tcp, _) = listener.accept().unwrap();
        tcp.set_read_timeout(Some(PATIENCE)).unwrap();
        let mut tls = StreamOwned::new(ServerConnection::new(config).unwrap(), tcp);
        let mut raw = Vec::new();
        let mut buf = [0; 4096];
        loop {
            match tls.read(&mut buf) {
                Ok(0) | Err(_) => return false,
                Ok(n) => raw.extend_from_slice(&buf[..n]),
            }
            if raw.windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
        }
        let _ = tls.write_all(OK);
        let _ = tls.flush();
        true
    });
    (url, handle)
}

async fn get(url: &str, options: &ClientOptions) -> HttpResponse {
    let client = try_build_client_with(options).unwrap();
    let mut request = SavedRequest::new_in(String::new(), "tls".into());
    request.url = url.to_owned();
    let runner = Runner::new(
        ReqwestTransport::new(client),
        SendOptions {
            timeout: Duration::from_secs(5),
            ..SendOptions::default()
        },
    );
    HttpResponse::from(runner.execute(request.resolve(None)).await)
}

fn trusting(authority: &Authority) -> ClientOptions {
    ClientOptions {
        ca_pem: Some(authority.pem_file()),
        ..ClientOptions::default()
    }
}

#[tokio::test]
async fn a_server_signed_by_a_private_ca_is_trusted_only_with_that_ca() {
    let authority = Authority::default();
    let (url, server) = https_server(&authority, false);
    let untrusted = get(&url, &ClientOptions::default()).await;
    assert!(
        untrusted.error.is_some(),
        "the system roots don't know the test CA"
    );
    assert!(
        !server.join().unwrap(),
        "no request got through the failed handshake"
    );

    let (url, server) = https_server(&authority, false);
    let trusted = get(&url, &trusting(&authority)).await;
    assert_eq!(trusted.error, None);
    assert_eq!((trusted.status, trusted.body.as_str()), (200, "ok"));
    assert!(server.join().unwrap());
}

#[tokio::test]
async fn a_server_that_requires_a_client_certificate_gets_one_only_when_configured() {
    let authority = Authority::default();
    let (url, server) = https_server(&authority, true);
    let without = get(&url, &trusting(&authority)).await;
    assert!(
        without.error.is_some(),
        "the server refuses a client without a certificate"
    );
    assert!(!server.join().unwrap());

    let (url, server) = https_server(&authority, true);
    let client = authority.sign("client");
    let options = ClientOptions {
        client_cert: Some(ClientCert {
            cert_pem: authority.write("client.pem", &client.cert_pem),
            key_pem: authority.write("client.key", &client.key_pem),
        }),
        ..trusting(&authority)
    };
    let with = get(&url, &options).await;
    assert_eq!(with.error, None);
    assert_eq!(with.status, 200);
    assert!(server.join().unwrap());
}

/// A plain HTTP proxy that answers one request, returning its request line.
fn proxy_stub() -> (String, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        read_head(&mut stream)
    });
    (url, handle)
}

fn read_head(stream: &mut TcpStream) -> String {
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    let mut raw = Vec::new();
    let mut buf = [0; 4096];
    while !raw.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut buf).unwrap();
        assert!(n > 0);
        raw.extend_from_slice(&buf[..n]);
    }
    stream.write_all(OK).unwrap();
    String::from_utf8_lossy(&raw)
        .lines()
        .next()
        .unwrap_or_default()
        .to_owned()
}

#[tokio::test]
async fn an_explicit_proxy_carries_requests_but_loopback_goes_direct() {
    let (proxy_url, proxy) = proxy_stub();
    let options = ClientOptions {
        proxy: Some(ProxyOptions {
            url: proxy_url,
            bypass: String::new(),
        }),
        ..ClientOptions::default()
    };
    let through_proxy = get("http://api.example.invalid/items?a=1", &options).await;
    assert_eq!(through_proxy.error, None);
    assert_eq!(
        proxy.join().unwrap(),
        "GET http://api.example.invalid/items?a=1 HTTP/1.1"
    );

    let direct = TcpListener::bind("127.0.0.1:0").unwrap();
    let direct_url = format!(
        "http://127.0.0.1:{}/local",
        direct.local_addr().unwrap().port()
    );
    let server = thread::spawn(move || {
        let (mut stream, _) = direct.accept().unwrap();
        read_head(&mut stream)
    });
    let local = get(&direct_url, &options).await;
    assert_eq!(local.error, None);
    assert_eq!(
        server.join().unwrap(),
        "GET /local HTTP/1.1",
        "loopback skips the proxy"
    );
}

#[tokio::test]
async fn a_bypassed_host_skips_the_proxy() {
    let (proxy_url, _proxy) = proxy_stub();
    let options = ClientOptions {
        proxy: Some(ProxyOptions {
            url: proxy_url,
            bypass: "skip.example.invalid".into(),
        }),
        ..ClientOptions::default()
    };
    let response = get("http://skip.example.invalid/x", &options).await;
    assert!(
        response.error.is_some(),
        "sent directly, so the made-up host doesn't resolve"
    );
}
