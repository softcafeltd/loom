use std::path::PathBuf;

use loom_core::text::human_size;
use loom_http::Progress;

/// A send whose whole response body goes to a file.
#[derive(Debug, Clone)]
pub(crate) struct Download {
    pub path: PathBuf,
    pub progress: Progress,
}

impl Download {
    pub(crate) fn to(path: PathBuf) -> Self {
        Self {
            path,
            progress: Progress::default(),
        }
    }

    pub(crate) fn title(&self) -> String {
        let name = self.path.file_name().unwrap_or(self.path.as_os_str());
        format!("Saving to {}", name.to_string_lossy())
    }

    pub(crate) fn amount(&self) -> String {
        let size = |bytes: u64| human_size(usize::try_from(bytes).unwrap_or(usize::MAX));
        match self.progress {
            Progress { written: 0, .. } => "Waiting for the first bytes".to_owned(),
            Progress {
                written,
                expected: Some(expected),
            } => format!("{} of {}", size(written), size(expected)),
            Progress { written, .. } => format!("{} so far", size(written)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_what_is_saved_and_how_much_of_it_has_arrived() {
        let mut download = Download::to(PathBuf::from("exports").join("users.json"));
        assert_eq!(download.title(), "Saving to users.json");
        assert_eq!(download.amount(), "Waiting for the first bytes");
        download.progress.written = 3 * 1024 * 1024;
        assert_eq!(download.amount(), "3.0 MB so far");
        download.progress.expected = Some(100 * 1024 * 1024);
        assert_eq!(download.amount(), "3.0 MB of 100.0 MB");
    }
}
