use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use loom_core::run::{BodySize, Response};
use tokio::fs::File;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::sync::watch;

use crate::error::SendError;
use crate::response::{Encoding, counted, unreadable, without_body};

const CHUNK: usize = 256 * 1024;

/// How much of a body has been written to its file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Progress {
    pub written: u64,
    /// The whole size, when the server names it and the body isn't encoded.
    pub expected: Option<u64>,
}

/// A file that receives a whole response body, of any size.
///
/// The body goes to a sibling file first. It takes the place of `path` once
/// it is complete, and is removed when the send fails or is dropped.
#[derive(Debug, Clone)]
pub struct BodyFile {
    path: PathBuf,
    progress: watch::Sender<Progress>,
}

impl BodyFile {
    pub fn new(path: PathBuf) -> (Self, watch::Receiver<Progress>) {
        let (progress, received) = watch::channel(Progress::default());
        (Self { path, progress }, received)
    }
}

struct Partial {
    file: Option<File>,
    path: PathBuf,
}

impl Partial {
    async fn beside(target: &Path) -> io::Result<Self> {
        let name = target
            .file_name()
            .ok_or_else(|| io::Error::other("it names no file"))?
            .to_string_lossy();
        let id = uuid::Uuid::new_v4().simple();
        let path = target.with_file_name(format!(".{name}.{id}.part"));
        let file = File::create_new(&path).await?;
        Ok(Self {
            file: Some(file),
            path,
        })
    }

    async fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        match &mut self.file {
            Some(file) => file.write_all(bytes).await,
            None => Err(io::ErrorKind::NotConnected.into()),
        }
    }

    async fn replace(mut self, target: &Path) -> io::Result<()> {
        if let Some(file) = &mut self.file {
            file.flush().await?;
            file.sync_all().await?;
        }
        drop(self.file.take());
        tokio::fs::rename(&self.path, target).await?;
        self.path = PathBuf::new();
        Ok(())
    }
}

impl Drop for Partial {
    fn drop(&mut self) {
        drop(self.file.take());
        if !self.path.as_os_str().is_empty()
            && let Err(e) = std::fs::remove_file(&self.path)
        {
            eprintln!("loom: cannot remove {}: {e}", self.path.display());
        }
    }
}

/// Writes the whole decoded body of `response` to `to` and keeps its first
/// `limit` bytes. The body may take any time, but no longer than `patience`
/// between two pieces.
pub(crate) async fn read(
    response: reqwest::Response,
    limit: usize,
    to: &BodyFile,
    patience: Duration,
) -> Result<Response, SendError> {
    let unwritable = |reason| SendError::SaveBody {
        path: to.path.clone(),
        reason,
    };
    let encoding = Encoding::of(response.headers());
    let expected = match encoding {
        None => response.content_length(),
        Some(_) => None,
    };
    let mut out = without_body(&response);
    let wire = AtomicUsize::new(0);
    let input = counted(response, &wire);
    let mut reader: Pin<Box<dyn AsyncRead + Send + '_>> = match encoding {
        None => Box::pin(input),
        Some(encoding) => encoding.decoder(input),
    };
    let mut partial = Partial::beside(&to.path).await.map_err(unwritable)?;
    let mut chunk = Vec::with_capacity(CHUNK);
    let mut written = 0_u64;
    loop {
        chunk.clear();
        let read = tokio::time::timeout(patience, reader.read_buf(&mut chunk))
            .await
            .map_err(|_| SendError::TimedOut)?;
        match read {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) if wire.load(Ordering::Relaxed) == 0 => break,
            Err(e) => return Err(unreadable(e)),
        }
        partial.write(&chunk).await.map_err(unwritable)?;
        let room = limit.saturating_sub(out.body.len()).min(chunk.len());
        out.body.extend(chunk.iter().take(room));
        written += chunk.len() as u64;
        to.progress.send_replace(Progress { written, expected });
    }
    partial.replace(&to.path).await.map_err(unwritable)?;
    drop(reader);
    let decoded = usize::try_from(written).unwrap_or(usize::MAX);
    out.truncated = decoded > out.body.len();
    out.size = BodySize {
        wire: wire.into_inner(),
        decoded,
    };
    Ok(out)
}
