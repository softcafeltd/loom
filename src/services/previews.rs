//! Responses shown in the system browser. A page is wrapped so that it runs
//! no scripts and loads nothing, kept in the private data folder under a
//! name nobody can guess, and deleted at the next start or exit.

use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};

const FOLDER: &str = "previews";

/// Writes `html` as a page that is safe to open and answers where it is.
pub(crate) fn write(data_dir: &Path, html: &str) -> std::io::Result<PathBuf> {
    let folder = data_dir.join(FOLDER);
    std::fs::create_dir_all(&folder)?;
    let path = folder.join(format!("{}.html", uuid::Uuid::new_v4()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&path)?.write_all(page(html).as_bytes())?;
    Ok(path)
}

/// Deletes every preview.
pub(crate) fn clear(data_dir: &Path) {
    let folder = data_dir.join(FOLDER);
    if let Err(e) = std::fs::remove_dir_all(&folder)
        && e.kind() != ErrorKind::NotFound
    {
        eprintln!("loom: cannot delete {}: {e}", folder.display());
    }
}

/// `html` inside a frame without scripts, forms or navigation, in a page
/// whose policy lets it load only what the response itself carries.
fn page(html: &str) -> String {
    let source = html.replace('&', "&amp;").replace('"', "&quot;");
    format!(
        r#"<!DOCTYPE html>
<html>
<head>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:">
<meta name="referrer" content="no-referrer">
<title>Loom response preview</title>
<style>html, body {{ margin: 0; height: 100% }} iframe {{ display: block; width: 100%; height: 100%; border: 0 }}</style>
</head>
<body><iframe sandbox srcdoc="{source}"></iframe></body>
</html>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn a_response_cannot_leave_its_frame() {
        let page = page(r#"<p title="a&amp;b">x</p>"></iframe><script>alert(1)</script>"#);
        assert!(page.contains(
            r#"<iframe sandbox srcdoc="<p title=&quot;a&amp;amp;b&quot;>x</p>&quot;></iframe><script>alert(1)</script>"></iframe>"#
        ));
        assert!(page.contains("default-src 'none'"));
    }

    #[test]
    fn previews_have_unguessable_names_and_are_all_deleted() {
        let dir = TempDir::new("previews");
        clear(dir.path());
        let first = write(dir.path(), "<p>1</p>").unwrap();
        let second = write(dir.path(), "<p>1</p>").unwrap();
        assert_ne!(first, second);
        for path in [&first, &second] {
            assert_eq!(path.parent().unwrap(), dir.path().join(FOLDER));
            assert_eq!(path.file_stem().unwrap().len(), 36);
        }
        clear(dir.path());
        assert!(!dir.path().join(FOLDER).exists());
    }

    #[test]
    fn no_preview_outlives_a_start_or_an_exit() {
        let dir = TempDir::new("previews-life");
        write(dir.path(), "left by a crash").unwrap();
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        assert!(!dir.path().join(FOLDER).exists());
        write(dir.path(), "opened").unwrap();
        let _ = crate::app::update::update(
            &mut state,
            crate::message::Message::App(crate::message::AppMsg::WindowCloseRequested(
                iced::window::Id::unique(),
            )),
        );
        assert!(!dir.path().join(FOLDER).exists());
    }
}
