//! Finds the policy an administrator set for this computer. The file is in
//! a folder only administrators can write to, and no setting, argument or
//! environment variable leads elsewhere.

use std::io::{ErrorKind, Read as _};
use std::path::{Path, PathBuf};

use loom_core::policy::Policy;

const LONGEST: u64 = 1024 * 1024;

pub fn policy_of_this_computer() -> Policy {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("LOOM_TEST_POLICY") {
        return read(Path::new(&path));
    }
    match policy_file() {
        Some(path) => read(&path),
        None => Policy::unreadable("the folder it belongs in can't be found".to_owned()),
    }
}

/// Where the policy of this computer belongs.
#[cfg(windows)]
pub fn policy_file() -> Option<PathBuf> {
    let programs = dirs_sys::known_folder(windows_sys::Win32::UI::Shell::FOLDERID_ProgramFiles)?;
    Some(programs.join("Loom").join("policy.json"))
}

#[cfg(target_os = "macos")]
pub fn policy_file() -> Option<PathBuf> {
    Some(PathBuf::from(
        "/Library/Application Support/Loom/policy.json",
    ))
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn policy_file() -> Option<PathBuf> {
    Some(PathBuf::from("/etc/loom/policy.json"))
}

/// No file means no policy; one that is there but can't be read allows
/// nothing.
fn read(path: &Path) -> Policy {
    let unreadable = |reason: String| Policy::unreadable(format!("{}: {reason}", path.display()));
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Policy::default(),
        Err(e) => return unreadable(e.to_string()),
    };
    let mut text = String::new();
    if let Err(e) = file.take(LONGEST + 1).read_to_string(&mut text) {
        return unreadable(e.to_string());
    }
    if text.len() as u64 > LONGEST {
        return unreadable("it is larger than 1 MB".to_owned());
    }
    let policy = Policy::parse(&text);
    match policy.problem {
        Some(reason) => unreadable(reason),
        None => policy,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_is_no_policy_and_an_unusable_one_allows_nothing() {
        let dir = loom_testkit::TempDir::new("policy");
        let path = dir.path().join("policy.json");
        assert_eq!(read(&path), Policy::default());
        assert_eq!(read(&dir.path().join("no/policy.json")), Policy::default());

        std::fs::write(&path, r#"{"allow_capture": false}"#).unwrap();
        assert!(!read(&path).allow_capture);
        assert_eq!(read(&path).problem, None);

        let too_long = " ".repeat(1024 * 1024) + "{}";
        for unusable in [&b"{"[..], &[0xff, 0xfe, b'{', 0], too_long.as_bytes()] {
            std::fs::write(&path, unusable).unwrap();
            let policy = read(&path);
            let problem = policy.problem.clone().unwrap();
            assert!(problem.contains("policy.json"), "{problem}");
            assert_eq!(policy, Policy::unreadable(problem));
        }
        assert!(read(dir.path()).problem.is_some(), "a folder in its place");
    }

    #[test]
    fn the_policy_is_where_only_administrators_write() {
        let path = policy_file().unwrap();
        assert!(path.is_absolute());
        assert!(path.ends_with("policy.json"), "{}", path.display());
        #[cfg(windows)]
        assert!(
            std::fs::write(path.with_file_name("loom-test-probe"), "").is_err(),
            "{}",
            path.display()
        );
    }
}
