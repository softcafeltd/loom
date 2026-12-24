use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use loom_core::domain::environment::AppEnvironment;
use loom_core::leaks::HostRule;
use loom_core::run::SendOptions;
use loom_core::script::{FetchRequest, ScriptFetch};
use loom_http::{ReqwestTransport, TlsOptions, TransportFetch, build_client_with};

fn serve_once(response: &'static str) -> (String, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut raw = Vec::new();
        let mut buf = [0; 4096];
        while !raw.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut buf).unwrap();
            raw.extend_from_slice(&buf[..n]);
        }
        let head_end = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        let head = String::from_utf8_lossy(&raw[..head_end]).to_lowercase();
        let wanted: usize = head
            .lines()
            .find_map(|l| l.strip_prefix("content-length:"))
            .map_or(0, |v| v.trim().parse().unwrap());
        while raw.len() < head_end + wanted {
            let n = stream.read(&mut buf).unwrap();
            raw.extend_from_slice(&buf[..n]);
        }
        stream.write_all(response.as_bytes()).unwrap();
        String::from_utf8_lossy(&raw).into_owned()
    });
    (url, handle)
}

fn fetcher() -> TransportFetch {
    let client = build_client_with(TlsOptions::default()).unwrap();
    TransportFetch::new(ReqwestTransport::new(client), SendOptions::default())
}

fn request(url: &str) -> FetchRequest {
    FetchRequest {
        method: "POST".into(),
        url: url.into(),
        headers: vec![("X-A".into(), "1".into())],
        body: Some("hello".into()),
        timeout: Duration::from_secs(5),
        hosts: HostRule::default(),
    }
}

#[test]
fn a_fetch_sends_the_request_and_reads_the_response() {
    let (url, server) = serve_once(
        "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: 15\r\nConnection: close\r\n\r\n{\"token\":\"abc\"}",
    );
    let response = fetcher().fetch(request(&url)).unwrap();
    assert_eq!(
        (response.status, response.reason.as_str()),
        (201, "Created")
    );
    assert_eq!(response.body, "{\"token\":\"abc\"}");
    let sent = server.join().unwrap();
    assert!(sent.starts_with("POST / HTTP/1.1"), "{sent}");
    assert!(sent.to_lowercase().contains("x-a: 1"));
    assert!(sent.ends_with("hello"));
}

#[test]
fn a_bad_url_or_method_is_an_error() {
    let mut bad_url = request("example.test/x");
    assert!(
        fetcher()
            .fetch(bad_url.clone())
            .unwrap_err()
            .contains("http://")
    );
    bad_url.url = "http://127.0.0.1:1".into();
    bad_url.method = "FETCH".into();
    assert!(
        fetcher()
            .fetch(bad_url)
            .unwrap_err()
            .contains("Unknown HTTP method")
    );
}

#[test]
fn a_fetch_that_outlives_its_timeout_is_cut_off() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let holder = thread::spawn(move || {
        let (_stream, _) = listener.accept().unwrap();
        thread::sleep(Duration::from_secs(3));
    });
    let mut slow = request(&url);
    slow.timeout = Duration::from_millis(300);
    assert!(fetcher().fetch(slow).is_err());
    holder.join().unwrap();
}

#[test]
fn a_script_reaches_only_the_hosts_its_environment_allows() {
    let environment = |allowed_hosts: &str| AppEnvironment {
        name: "production".into(),
        allowed_hosts: allowed_hosts.into(),
        ..AppEnvironment::default()
    };
    let (url, server) = serve_once("HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
    let mut asked = request(&url);
    asked.hosts = HostRule::of(Some(&environment("api.test")));
    let refused = fetcher().fetch(asked.clone()).unwrap_err();
    assert!(
        refused.ends_with("is not in the allowed hosts of production."),
        "{refused}"
    );
    asked.hosts = HostRule::of(Some(&environment("api.test, 127.0.0.1")));
    assert_eq!(fetcher().fetch(asked).unwrap().status, 204);
    server.join().unwrap();
}
