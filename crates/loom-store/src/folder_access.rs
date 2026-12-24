//! Keeps the other users of a Windows computer out of a data folder that is
//! not in the user's own profile, which already keeps them out.

use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const LOCAL_SYSTEM: &str = "S-1-5-18";
const ADMINISTRATORS: &str = "S-1-5-32-544";

/// What Loom itself keeps in a data folder, next to
/// `loom.*` and `git_*.json`.
const OWN_ENTRIES: [&str; 3] = ["collections", "repos", "previews"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FolderAccess {
    /// Only the user, the system and administrators get in.
    Limited,
    /// The folder holds other files too, so its rights were left alone.
    SharedWithOtherFiles,
}

pub(crate) fn is_in_profile(dir: &Path) -> bool {
    std::env::var_os("USERPROFILE")
        .and_then(|profile| std::fs::canonicalize(profile).ok())
        .is_some_and(|profile| std::fs::canonicalize(dir).is_ok_and(|dir| dir.starts_with(profile)))
}

pub(crate) fn limit_to_user(dir: &Path) -> io::Result<FolderAccess> {
    for entry in std::fs::read_dir(dir)? {
        let name = entry?.file_name();
        let name = name.to_string_lossy();
        let is_own_file = name.starts_with("loom.") || name.starts_with("git_");
        if !is_own_file && !OWN_ENTRIES.contains(&&*name) {
            return Ok(FolderAccess::SharedWithOtherFiles);
        }
    }
    let user = user_sid()?;
    run(system_program("icacls.exe").arg(dir).args(["/reset", "/q"]))?;
    run(system_program("icacls.exe")
        .arg(dir)
        .args(["/inheritance:r", "/q", "/grant:r"])
        .args(
            [user.as_str(), LOCAL_SYSTEM, ADMINISTRATORS].map(|sid| format!("*{sid}:(OI)(CI)F")),
        ))?;
    Ok(FolderAccess::Limited)
}

/// By its full path, so a program of the same name elsewhere is never run.
fn system_program(name: &str) -> Command {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let windows =
        std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from);
    let mut command = Command::new(windows.join("System32").join(name));
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

fn run(command: &mut Command) -> io::Result<String> {
    let output = command.output()?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let reason = String::from_utf8_lossy(&output.stderr);
    Err(io::Error::other(reason.trim().to_owned()))
}

fn user_sid() -> io::Result<String> {
    let answer = run(system_program("whoami.exe").args(["/user", "/fo", "csv", "/nh"]))?;
    answer
        .trim()
        .rsplit(',')
        .next()
        .map(|field| field.trim_matches('"').to_owned())
        .filter(|sid| {
            sid.strip_prefix("S-1-")
                .is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_digit() || b == b'-'))
        })
        .ok_or_else(|| io::Error::other("the user's identifier can't be read"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rights(path: &Path) -> Vec<String> {
        let shown = run(system_program("icacls.exe").arg(path)).unwrap();
        let name = path.to_string_lossy().into_owned();
        shown
            .replace(&name, "")
            .lines()
            .map(str::trim)
            .filter(|line| line.contains(":("))
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn only_the_user_the_system_and_administrators_get_in() {
        let dir = loom_testkit::TempDir::new("folder-access");
        run(system_program("icacls.exe")
            .arg(dir.path())
            .args(["/grant", "*S-1-1-0:(OI)(CI)R"]))
        .unwrap();
        std::fs::write(dir.path().join("loom.db"), "old").unwrap();
        assert!(rights(dir.path()).len() > 3, "everyone may read it");

        assert_eq!(limit_to_user(dir.path()).unwrap(), FolderAccess::Limited);

        std::fs::write(dir.path().join("loom.db-wal"), "new").unwrap();
        assert_eq!(rights(dir.path()).len(), 3, "{:?}", rights(dir.path()));
        for file in ["loom.db", "loom.db-wal"] {
            let rights = rights(&dir.path().join(file));
            assert_eq!(rights.len(), 3, "{file}: {rights:?}");
            std::fs::read(dir.path().join(file)).unwrap();
        }
    }

    #[test]
    fn a_folder_with_other_files_keeps_its_rights() {
        let dir = loom_testkit::TempDir::new("folder-shared");
        std::fs::write(dir.path().join("report.docx"), "x").unwrap();
        let before = rights(dir.path());
        assert_eq!(
            limit_to_user(dir.path()).unwrap(),
            FolderAccess::SharedWithOtherFiles
        );
        assert_eq!(rights(dir.path()), before);
        assert!(is_in_profile(dir.path()));
        assert!(!is_in_profile(Path::new("C:\\Windows")));
    }
}
