use std::io;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::Instant;

use crate::heap::OUT_OF_MEMORY;
use crate::{read_frame, write_frame};

/// What a worker still needs of the environment: Windows and the dynamic
/// loader cannot start it without these, and dates depend on the time zone.
const KEPT_VARIABLES: [&str; 3] = ["SystemRoot", "LD_LIBRARY_PATH", "TZ"];

/// Why a worker gave no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// It did not answer in time and has to be stopped.
    Late,
    OutOfMemory,
    /// It ended by itself, before it took up the work.
    Finished,
    Crashed,
}

/// A worker process. Dropping it kills the process.
#[derive(Debug)]
pub struct Worker {
    process: Child,
    input: ChildStdin,
    answers: Receiver<Vec<u8>>,
}

impl Worker {
    pub fn start(program: &Path, flag: &str) -> io::Result<Self> {
        let mut command = Command::new(program);
        command
            .arg(flag)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        for name in KEPT_VARIABLES {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut process = command.spawn()?;
        let (Some(input), Some(mut output)) = (process.stdin.take(), process.stdout.take()) else {
            return Err(io::Error::other("the worker has no pipes"));
        };
        let (sender, answers) = mpsc::channel();
        thread::Builder::new()
            .name("loom-worker-answers".to_owned())
            .spawn(move || {
                while let Ok(Some(answer)) = read_frame(&mut output) {
                    if sender.send(answer).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            process,
            input,
            answers,
        })
    }

    pub fn send(&mut self, frame: &[u8]) -> Result<(), Ended> {
        write_frame(&mut self.input, frame).map_err(|_| self.why_it_ended())
    }

    pub fn receive(&mut self, until: Instant) -> Result<Vec<u8>, Ended> {
        let left = until.saturating_duration_since(Instant::now());
        self.answers.recv_timeout(left).map_err(|e| match e {
            RecvTimeoutError::Timeout => Ended::Late,
            RecvTimeoutError::Disconnected => self.why_it_ended(),
        })
    }

    /// Called once a pipe is closed, so the process is about to end.
    fn why_it_ended(&mut self) -> Ended {
        match self.process.wait().map(|status| status.code()) {
            Ok(Some(0)) => Ended::Finished,
            Ok(Some(OUT_OF_MEMORY)) => Ended::OutOfMemory,
            _ => Ended::Crashed,
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}
