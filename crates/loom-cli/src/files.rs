use std::io::Read as _;
use std::path::Path;

pub(crate) const MAX_SOURCE_BYTES: u64 = 100 * 1024 * 1024;

/// The text of the file at `path`, refused once it is past `limit` bytes
/// whatever size it claims to have: a pipe or a device claims none.
pub(crate) fn read_text(path: &Path, limit: u64) -> Result<String, String> {
    let failed = |e: std::io::Error| format!("cannot read {}: {e}", path.display());
    let mut text = String::new();
    let read = std::fs::File::open(path)
        .map_err(failed)?
        .take(limit + 1)
        .read_to_string(&mut text);
    if u64::try_from(text.len()).unwrap_or(u64::MAX) > limit {
        return Err(format!(
            "{} is larger than {}",
            path.display(),
            loom_core::text::human_size(usize::try_from(limit).unwrap_or(usize::MAX))
        ));
    }
    read.map_err(failed)?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_past_the_limit_is_refused_by_name() {
        let dir = loom_testkit::TempDir::new("cli-read-text");
        let path = dir.path().join("a.json");
        std::fs::write(&path, "12345").unwrap();
        assert_eq!(read_text(&path, 5).unwrap(), "12345");
        let refused = read_text(&path, 4).unwrap_err();
        assert!(refused.contains("a.json is larger than"), "{refused}");
        assert!(read_text(&dir.path().join("none"), 4).is_err());
    }
}
