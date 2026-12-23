use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use loom_core::domain::collection::SavedRequest;
use loom_core::domain::response::HttpResponse;
use loom_core::run::{Runner, SendOptions};
use loom_http::{BodyFile, ClientOptions, Progress, ReqwestTransport, try_build_client_with};
use loom_testkit::TempDir;
use tokio::sync::watch;

const LIMIT: usize = 1000;
const PIECE: usize = 64 * 1024;

fn serve(answer: impl Fn(TcpStream) -> std::io::Result<()> + Send + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            while lines
                .next()
                .is_some_and(|line| line.is_ok_and(|line| !line.is_empty()))
            {}
            let _ = answer(stream);
        }
    });
    url
}

fn head(stream: &mut TcpStream, length: usize, extra: &str) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n{extra}Connection: close\r\n\r\n"
    )
}

fn saving(path: &Path) -> (ReqwestTransport, watch::Receiver<Progress>) {
    let (file, progress) = BodyFile::new(path.to_owned());
    let client = try_build_client_with(&ClientOptions::default()).unwrap();
    (ReqwestTransport::new(client).with_body_file(file), progress)
}

async fn send(transport: ReqwestTransport, url: &str, timeout: Duration) -> HttpResponse {
    let options = SendOptions {
        timeout,
        body_limit: LIMIT,
        retry: None,
    };
    let mut request = SavedRequest::new_in(String::new(), "Download".to_owned());
    request.url = url.to_owned();
    Runner::new(transport, options)
        .execute(request.resolve(None))
        .await
        .into()
}

fn names_in(folder: &TempDir) -> Vec<String> {
    let entries = std::fs::read_dir(folder.path()).unwrap();
    entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

#[tokio::test]
async fn a_body_past_the_limit_is_saved_whole_and_its_start_is_kept() {
    let body: Vec<u8> = (0..1_000_000_u32)
        .map(|n| b'a' + u8::try_from(n % 26).unwrap())
        .collect();
    let sent = body.clone();
    let url = serve(move |mut stream| {
        head(&mut stream, sent.len(), "")?;
        stream.write_all(&sent)
    });
    let folder = TempDir::new("download-whole");
    let path = folder.path().join("users.json");
    let (transport, progress) = saving(&path);
    let response = send(transport, &url, Duration::from_secs(10)).await;
    assert_eq!(response.status, 200, "{:?}", response.error);
    assert!(std::fs::read(&path).unwrap() == body);
    assert_eq!(response.body.as_bytes(), &body[..LIMIT]);
    assert!(response.body_stored);
    assert_eq!(response.body_size, body.len());
    assert_eq!(
        *progress.borrow(),
        Progress {
            written: 1_000_000,
            expected: Some(1_000_000)
        }
    );
    assert_eq!(names_in(&folder), ["users.json"]);
}

#[tokio::test]
async fn an_encoded_body_is_saved_decoded() {
    const GZIPPED_HELLO: [u8; 25] = [
        31, 139, 8, 0, 0, 0, 0, 0, 0, 3, 203, 72, 205, 201, 201, 7, 0, 134, 166, 16, 54, 5, 0, 0, 0,
    ];
    let url = serve(|mut stream| {
        head(
            &mut stream,
            GZIPPED_HELLO.len(),
            "Content-Encoding: gzip\r\n",
        )?;
        stream.write_all(&GZIPPED_HELLO)
    });
    let folder = TempDir::new("download-gzip");
    let path = folder.path().join("hello.txt");
    let (transport, progress) = saving(&path);
    let response = send(transport, &url, Duration::from_secs(10)).await;
    assert_eq!(response.body, "hello", "{:?}", response.error);
    assert_eq!(std::fs::read(&path).unwrap(), b"hello");
    assert_eq!(progress.borrow().expected, None);
}

#[tokio::test]
async fn cancelling_removes_the_partial_file_and_leaves_the_old_one() {
    let url = serve(|mut stream| {
        head(&mut stream, 10 * PIECE, "")?;
        stream.write_all(&[b'x'; PIECE])?;
        thread::sleep(Duration::from_secs(5));
        Ok(())
    });
    let folder = TempDir::new("download-cancel");
    let path = folder.path().join("report.csv");
    std::fs::write(&path, "old").unwrap();
    let (transport, mut progress) = saving(&path);
    tokio::select! {
        response = send(transport, &url, Duration::from_secs(10)) => {
            panic!("the server never finishes: {response:?}")
        }
        seen = progress.wait_for(|seen| seen.written > 0) => assert!(seen.is_ok()),
    }
    assert_eq!(names_in(&folder), ["report.csv"]);
    assert_eq!(std::fs::read(&path).unwrap(), b"old");
}

#[tokio::test]
async fn a_dropped_connection_fails_the_send_and_leaves_the_old_file() {
    let url = serve(|mut stream| {
        head(&mut stream, 10 * PIECE, "")?;
        stream.write_all(&[b'x'; PIECE])
    });
    let folder = TempDir::new("download-dropped");
    let path = folder.path().join("report.csv");
    std::fs::write(&path, "old").unwrap();
    let (transport, _) = saving(&path);
    let response = send(transport, &url, Duration::from_secs(10)).await;
    let error = response.error.unwrap();
    assert!(error.starts_with("Read body"), "{error}");
    assert_eq!(names_in(&folder), ["report.csv"]);
    assert_eq!(std::fs::read(&path).unwrap(), b"old");
}

#[tokio::test]
async fn a_file_that_cannot_be_written_is_named_in_the_error() {
    let url = serve(|mut stream| {
        head(&mut stream, 2, "")?;
        stream.write_all(b"ok")
    });
    let folder = TempDir::new("download-unwritable");
    let (transport, _) = saving(&folder.path().join("missing").join("report.csv"));
    let response = send(transport, &url, Duration::from_secs(10)).await;
    let error = response.error.unwrap();
    assert!(
        error.starts_with("Can't save the response to") && error.contains("report.csv"),
        "{error}"
    );
}

#[tokio::test]
async fn the_timeout_limits_each_wait_and_not_the_whole_download() {
    const PIECES: usize = 6;
    let url = serve(|mut stream| {
        head(&mut stream, PIECES, "")?;
        for _ in 0..PIECES {
            thread::sleep(Duration::from_millis(250));
            stream.write_all(b"x")?;
        }
        Ok(())
    });
    let folder = TempDir::new("download-slow");
    let path = folder.path().join("slow.txt");
    let (transport, _) = saving(&path);
    let response = send(transport, &url, Duration::from_secs(1)).await;
    assert_eq!(response.error, None);
    assert_eq!(std::fs::read(&path).unwrap(), b"xxxxxx");

    let stalled = serve(|mut stream| {
        head(&mut stream, 2, "")?;
        stream.write_all(b"x")?;
        thread::sleep(Duration::from_secs(5));
        Ok(())
    });
    let (transport, _) = saving(&path);
    let response = send(transport, &stalled, Duration::from_millis(300)).await;
    let error = response.error.unwrap();
    assert!(error.starts_with("Request timed out"), "{error}");
    assert_eq!(names_in(&folder), ["slow.txt"]);
}

#[tokio::test]
async fn a_host_that_never_finishes_connecting_does_not_use_up_the_timeout() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("https://{}", listener.local_addr().unwrap());
    let client = try_build_client_with(&ClientOptions {
        connect_timeout: Some(Duration::from_millis(300)),
        ..ClientOptions::default()
    })
    .unwrap();
    let started = Instant::now();
    let response = send(ReqwestTransport::new(client), &url, Duration::from_secs(20)).await;
    let error = response.error.unwrap();
    assert!(error.starts_with("Connection timed out"), "{error}");
    assert!(started.elapsed() < Duration::from_secs(5));
}
