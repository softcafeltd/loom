//! The worker processes of the built program: a hostile script or
//! spreadsheet ends its worker, not the program.

use std::io::{Cursor, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use loom_sandbox::{Ended, Worker};

const PROGRAM: &str = env!("CARGO_BIN_EXE_loom");

fn worker(flag: &str) -> Worker {
    Worker::start(Path::new(PROGRAM), flag).unwrap()
}

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(30)
}

fn sheet(shared_strings: usize) -> Vec<u8> {
    let mut book = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(1));
    let package = "http://schemas.openxmlformats.org/package/2006";
    let office = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let strings = format!("<si><t>{}</t></si>", "a".repeat(10_000)).repeat(shared_strings);
    for (name, text) in [
        (
            "[Content_Types].xml",
            format!(r#"<Types xmlns="{package}/content-types"/>"#),
        ),
        (
            "_rels/.rels",
            format!(
                r#"<Relationships xmlns="{package}/relationships"><Relationship Id="r1" Type="{office}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
            ),
        ),
        (
            "xl/workbook.xml",
            format!(
                r#"<workbook xmlns="{main}" xmlns:r="{office}"><sheets><sheet name="S" sheetId="1" r:id="r1"/></sheets></workbook>"#
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            format!(
                r#"<Relationships xmlns="{package}/relationships"><Relationship Id="r1" Type="{office}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="r2" Type="{office}/sharedStrings" Target="sharedStrings.xml"/></Relationships>"#
            ),
        ),
        (
            "xl/worksheets/sheet1.xml",
            format!(
                r#"<worksheet xmlns="{main}"><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c></row></sheetData></worksheet>"#
            ),
        ),
        (
            "xl/sharedStrings.xml",
            format!(r#"<sst xmlns="{main}">{strings}</sst>"#),
        ),
    ] {
        book.start_file(name, options).unwrap();
        book.write_all(text.as_bytes()).unwrap();
    }
    book.finish().unwrap().into_inner()
}

#[test]
fn a_spreadsheet_that_unpacks_to_gigabytes_ends_its_worker_only() {
    let flag = "--loom-sheet-worker";
    let mut small = worker(flag);
    small.send(&sheet(1)).unwrap();
    let answer = small.receive(soon()).unwrap();
    assert!(String::from_utf8_lossy(&answer).contains("S: 1 row"));

    let hostile = sheet(30_000);
    assert!(hostile.len() < 3_000_000, "{} bytes", hostile.len());
    let mut worker = worker(flag);
    let answer = worker.send(&hostile).and_then(|()| worker.receive(soon()));
    assert_eq!(answer, Err(Ended::OutOfMemory));
}

#[cfg(feature = "js-scripts")]
#[test]
fn a_script_worker_answers_and_ends_when_a_script_takes_too_much_memory() {
    let script = |source: &str| {
        serde_json::json!({ "source": source, "input": r#"{"phase":"prerequest","env":[],"collectionVariables":[],"globals":[],"cookies":[],"iteration":null,"request":{"method":"GET","url":"","body":"","headers":[]},"response":null}"# })
            .to_string()
    };
    let mut worker = worker("--loom-script-worker");
    worker
        .send(script("console.log('hello')").as_bytes())
        .unwrap();
    let answer = String::from_utf8(worker.receive(soon()).unwrap()).unwrap();
    assert!(answer.contains("hello"), "{answer}");

    let hungry =
        "let a = [], s = 'x'.repeat(1000000); for (let i = 0; i < 600; i++) a.push(s + i);";
    worker.send(script(hungry).as_bytes()).unwrap();
    assert_eq!(worker.receive(soon()), Err(Ended::OutOfMemory));
}

#[cfg(feature = "js-scripts")]
#[test]
fn a_worker_ends_when_the_program_closes_its_pipe_and_when_it_is_late() {
    let mut worker = worker("--loom-script-worker");
    let nothing_asked = worker.receive(Instant::now() + Duration::from_millis(200));
    assert_eq!(nothing_asked, Err(Ended::Late));
    let started = Instant::now();
    drop(worker);
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn unsafe_code_stays_in_the_allocator() {
    fn visit(folder: &Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs")
                && !path.ends_with("tests/sandbox.rs")
                && std::fs::read_to_string(&path)
                    .unwrap()
                    .contains("unsafe_code")
            {
                found.push(path.file_name().unwrap().to_string_lossy().into_owned());
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = Vec::new();
    for folder in ["src", "crates", "tests"] {
        visit(&root.join(folder), &mut found);
    }
    assert_eq!(found, ["heap.rs"]);
}
