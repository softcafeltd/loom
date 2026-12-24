//! Runs work on untrusted input in a second process of the same program. It
//! has a memory limit, gets none of the environment, and can really be
//! stopped. The program's `main` calls [`run_worker`] first and installs
//! [`Heap`] as its global allocator.

mod heap;
mod worker;

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub use heap::{Heap, used_memory};
pub use worker::{Ended, Worker};

/// The most memory one worker may hold.
pub const MEMORY_LIMIT_MB: usize = 256;

static PROGRAM: OnceLock<PathBuf> = OnceLock::new();

/// Work that a process started with `flag` as its only argument does.
#[derive(Debug, Clone, Copy)]
pub struct Job {
    pub flag: &'static str,
    pub run: fn(),
}

/// Does the job this process was started for, and says whether there was
/// one. Otherwise the program may start workers of its own from now on.
pub fn run_worker(jobs: &[Job]) -> bool {
    let mut arguments = std::env::args_os().skip(1);
    if let (Some(flag), None) = (arguments.next(), arguments.next())
        && let Some(job) = jobs.iter().find(|job| flag == job.flag)
    {
        heap::limit_memory(MEMORY_LIMIT_MB * 1024 * 1024);
        (job.run)();
        return true;
    }
    if let Some(program) = own_program() {
        let _ = PROGRAM.set(program);
    }
    false
}

/// On Linux the link to the running program, which stays right when an
/// update replaces the file.
fn own_program() -> Option<PathBuf> {
    if cfg!(target_os = "linux") {
        Some(PathBuf::from("/proc/self/exe"))
    } else {
        std::env::current_exe().ok()
    }
}

/// The program to start workers with. `None` where [`run_worker`] was not
/// called, as in tests, so the work has to be done in this process.
pub fn program() -> Option<&'static Path> {
    PROGRAM.get().map(PathBuf::as_path)
}

pub fn write_frame(out: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    let length = u64::try_from(bytes.len()).map_err(io::Error::other)?;
    out.write_all(&length.to_le_bytes())?;
    out.write_all(bytes)?;
    out.flush()
}

/// The next frame, or `None` once the other side has closed the stream.
pub fn read_frame(input: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
    let mut length = [0; 8];
    match input.read_exact(&mut length) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let length = u64::from_le_bytes(length);
    let mut bytes = Vec::new();
    let read = input.take(length).read_to_end(&mut bytes)?;
    if u64::try_from(read).ok() == Some(length) {
        Ok(Some(bytes))
    } else {
        Err(io::ErrorKind::UnexpectedEof.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_come_back_in_order_and_a_cut_one_is_an_error() {
        let mut stream = Vec::new();
        write_frame(&mut stream, b"one").unwrap();
        write_frame(&mut stream, b"").unwrap();
        let mut input = stream.as_slice();
        assert_eq!(read_frame(&mut input).unwrap().unwrap(), b"one");
        assert_eq!(read_frame(&mut input).unwrap().unwrap(), b"");
        assert!(read_frame(&mut input).unwrap().is_none());
        assert!(read_frame(&mut &stream[..9]).is_err());
    }

    #[test]
    fn a_program_that_never_asked_starts_no_worker() {
        assert!(program().is_none());
    }
}
