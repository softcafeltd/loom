use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use super::{Frames, in_fresh_process, is_child, load_fonts, ms, note, outputs, send};
use crate::app::AppState;
use crate::message::{Message, RequestMsg, ResponseMsg};
use crate::test_support::TempDir;

const MEGABYTE: usize = 1024 * 1024;
const ROW: &str =
    "{\"id\":1234567,\"name\":\"user\",\"email\":\"user@example.com\",\"active\":true},";

#[test]
#[ignore = "bench: 1, 10 and 100 MB responses from a local server"]
fn bench_responses() {
    if is_child() {
        return;
    }
    for megabytes in ["1", "10", "100"] {
        in_fresh_process("responses::one_response", &[("LOOM_BENCH_MB", megabytes)]);
    }
    in_fresh_process(
        "responses::one_response",
        &[("LOOM_BENCH_MB", "100"), ("LOOM_BENCH_TO_FILE", "1")],
    );
}

#[test]
#[ignore = "bench: child process of bench_responses, not run directly"]
fn one_response() {
    let (true, Ok(megabytes)) = (is_child(), std::env::var("LOOM_BENCH_MB")) else {
        return;
    };
    let to_file = std::env::var_os("LOOM_BENCH_TO_FILE").is_some();
    let ending = if to_file { " to a file" } else { "" };
    let scenario = format!("response/{megabytes} MB{ending}");
    let rows = megabytes.parse::<usize>().unwrap() * MEGABYTE / ROW.len();
    load_fonts();
    iced_code_editor::preload_highlighting("json", ROW);
    let folder = TempDir::new("bench-response");
    let mut state = crate::app::boot::load(folder.path().to_path_buf());
    let mut frames = Frames::new();
    frames.frame(&scenario, "warm-up", &mut state);
    state.tabs.active_tab_mut().set_url(serve_rows(rows));
    let idle = memory();
    let started = Instant::now();
    let message = if to_file {
        Message::Response(ResponseMsg::SaveWholeTo {
            tab_id: state.tabs.active_tab().id.clone(),
            path: folder.path().join("rows.json"),
        })
    } else {
        Message::Request(RequestMsg::Send)
    };
    let task = send(&mut state, message);
    let longest = settle_measured(&scenario, &mut state, &mut frames, task);
    let response = state.tabs.active_tab().response.as_ref().unwrap();
    assert_eq!(response.status, 200, "{:?}", response.body);
    note(
        &scenario,
        &format!(
            "shown after {} ms, longest update {} ms, longest frame {} ms",
            ms(started.elapsed()),
            ms(longest.update),
            ms(longest.frame)
        ),
    );
    if let (Some(idle), Some(after)) = (idle, memory()) {
        note(
            &scenario,
            &format!(
                "memory: {} MB before, {} MB after, {} MB at most",
                idle.now, after.now, after.peak
            ),
        );
    }
}

#[derive(Default)]
struct Longest {
    update: Duration,
    frame: Duration,
}

fn settle_measured(
    scenario: &str,
    state: &mut AppState,
    frames: &mut Frames,
    task: iced::Task<Message>,
) -> Longest {
    let mut longest = Longest::default();
    let mut tasks = vec![task];
    while let Some(task) = tasks.pop() {
        for message in outputs(task) {
            let started = Instant::now();
            tasks.push(send(state, message));
            longest.update = longest.update.max(started.elapsed());
            let frame = frames.frame(scenario, "frame", state);
            longest.frame = longest.frame.max(frame.layout + frame.draw);
        }
    }
    longest
}

fn serve_rows(rows: usize) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = write_rows(stream, rows);
        }
    });
    format!("http://{address}/rows")
}

fn write_rows(mut stream: TcpStream, rows: usize) -> std::io::Result<()> {
    const BLOCK: usize = 1000;
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    while lines
        .next()
        .transpose()?
        .is_some_and(|line| !line.is_empty())
    {}
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n[",
        rows * ROW.len() + "[{}]".len()
    )?;
    let block = ROW.repeat(BLOCK);
    for _ in 0..rows / BLOCK {
        stream.write_all(block.as_bytes())?;
    }
    stream.write_all(ROW.repeat(rows % BLOCK).as_bytes())?;
    stream.write_all(b"{}]")
}

struct Memory {
    now: u64,
    peak: u64,
}

#[cfg(windows)]
fn memory() -> Option<Memory> {
    let script = format!(
        "$p = Get-Process -Id {}; \"$($p.WorkingSet64) $($p.PeakWorkingSet64)\"",
        std::process::id()
    );
    let output = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let mut bytes = text.split_whitespace().map(str::parse::<u64>);
    let megabytes = |bytes: u64| bytes / (1024 * 1024);
    Some(Memory {
        now: megabytes(bytes.next()?.ok()?),
        peak: megabytes(bytes.next()?.ok()?),
    })
}

#[cfg(not(windows))]
fn memory() -> Option<Memory> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let megabytes = |field: &str| {
        let line = status.lines().find(|line| line.starts_with(field))?;
        let kilobytes: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
        Some(kilobytes / 1024)
    };
    Some(Memory {
        now: megabytes("VmRSS:")?,
        peak: megabytes("VmHWM:")?,
    })
}
