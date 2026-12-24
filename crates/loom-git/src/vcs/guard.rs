//! What a repository someone else made may hold that acts on this computer:
//! settings that run programs, a working tree that is elsewhere, and trees
//! whose files would not stay where they are put.

use std::collections::HashSet;
use std::path::Path;

use git2::{ConfigLevel, ErrorCode, ObjectType, Repository, Tree, TreeWalkMode, TreeWalkResult};

use super::error::GitError;
use super::remote::redact_credentials;

const LINK: i32 = 0o120_000;
const SUBMODULE: i32 = 0o160_000;

/// Sections none of whose settings run a program or change where sign-ins
/// go when Loom calls git.
const HARMLESS_SECTIONS: &[&str] = &[
    "advice",
    "alias",
    "author",
    "branch",
    "color",
    "column",
    "commit",
    "committer",
    "extensions",
    "feature",
    "fetch",
    "format",
    "gc",
    "gitg",
    "gui",
    "index",
    "init",
    "log",
    "maintenance",
    "notes",
    "pack",
    "pull",
    "push",
    "rebase",
    "rerere",
    "stash",
    "status",
    "tag",
    "user",
    "versionsort",
    "worktree",
];

const HARMLESS_CORE: &[&str] = &[
    "abbrev",
    "autocrlf",
    "bare",
    "bigfilethreshold",
    "checkstat",
    "compression",
    "eol",
    "filemode",
    "fsmonitor",
    "hookspath",
    "ignorecase",
    "ignorestat",
    "logallrefupdates",
    "longpaths",
    "precomposeunicode",
    "preloadindex",
    "protecthfs",
    "protectntfs",
    "quotepath",
    "repositoryformatversion",
    "safecrlf",
    "sharedrepository",
    "sparsecheckout",
    "sparsecheckoutcone",
    "splitindex",
    "symlinks",
    "trustctime",
    "untrackedcache",
    "whitespace",
    "worktree",
];

/// The settings the repository itself makes that run a program or redirect
/// sign-ins, as `name = value`. The user's own settings, in their home
/// folder, are not among them. Hooks and `core.fsmonitor` are left out:
/// Loom always switches them off.
pub(super) fn acting_settings(repo: &Repository) -> Result<Vec<String>, GitError> {
    let config = repo.config()?;
    let mut found = Vec::new();
    for level in [ConfigLevel::Local, ConfigLevel::Worktree] {
        let own = match config.open_level(level) {
            Ok(own) => own,
            Err(e) if e.code() == ErrorCode::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        own.entries(None)?.for_each(|entry| {
            let name = String::from_utf8_lossy(entry.name_bytes()).into_owned();
            let value = String::from_utf8_lossy(entry.value_bytes()).into_owned();
            if !is_harmless(&name, &value) {
                found.push(redact_credentials(&format!("{name} = {value}")));
            }
        })?;
    }
    found.sort();
    found.dedup();
    Ok(found)
}

fn is_harmless(name: &str, value: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let (section, _) = name.split_once('.').unwrap_or((&name, ""));
    let key = name.rsplit('.').next().unwrap_or_default();
    match section {
        "core" => HARMLESS_CORE.contains(&key),
        "credential" => matches!(key, "username" | "usehttppath"),
        "remote" => match key {
            "url" | "pushurl" => !value.contains("::"),
            _ => !matches!(key, "uploadpack" | "receivepack" | "vcs" | "proxy"),
        },
        "submodule" => key != "update" || !value.trim_start().starts_with('!'),
        "merge" => key != "driver",
        "diff" => !matches!(key, "external" | "command" | "textconv"),
        "lfs" => matches!(key, "repositoryformatversion" | "access" | "locksverify"),
        section => HARMLESS_SECTIONS.contains(&section),
    }
}

/// Fails when the repository's settings put its working tree somewhere
/// else than the folder the user picked.
pub(super) fn refuse_foreign_worktree(repo: &Repository, path: &Path) -> Result<(), GitError> {
    let Some(workdir) = repo.workdir() else {
        return Ok(());
    };
    if workdir.canonicalize()? == path.canonicalize()? {
        Ok(())
    } else {
        Err(GitError::ForeignWorktree(workdir.to_owned()))
    }
}

/// Fails when writing the files of `tree` could reach outside the working
/// tree, or give a file that is not the one in the commit.
pub(super) fn refuse_unsafe_tree(tree: &Tree<'_>) -> Result<(), GitError> {
    let mut names = HashSet::new();
    let mut problem = None;
    let walked = tree.walk(TreeWalkMode::PreOrder, |folder, entry| {
        let name = String::from_utf8_lossy(entry.name_bytes());
        let path = format!("{folder}{name}");
        let what = match entry.filemode() {
            LINK => Some("a symbolic link"),
            SUBMODULE => Some("a submodule"),
            _ if entry.kind() == Some(ObjectType::Commit) => Some("a submodule"),
            _ if !names.insert(as_on_disk(&path)) => Some("two files with one name"),
            _ => None,
        };
        match what {
            Some(what) => {
                problem = Some(GitError::UnsafeTree { what, path });
                TreeWalkResult::Abort
            }
            None => TreeWalkResult::Ok,
        }
    });
    match (problem, walked) {
        (Some(problem), _) => Err(problem),
        (None, walked) => Ok(walked?),
    }
}

/// `path` as the file system tells names apart.
fn as_on_disk(path: &str) -> String {
    if cfg!(any(windows, target_os = "macos")) {
        path.to_lowercase()
    } else {
        path.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_that_run_something_are_told_from_ordinary_ones() {
        for (name, value) in [
            ("core.repositoryformatversion", "0"),
            ("remote.origin.url", "https://example.com/team/api.git"),
            ("remote.origin.url", "git@example.com:team/api.git"),
            ("remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*"),
            ("branch.main.remote", "origin"),
            ("user.email", "a@example.com"),
            ("credential.https://example.com.username", "ada"),
            ("lfs.https://example.com/info/lfs.access", "basic"),
            ("submodule.x.update", "checkout"),
        ] {
            assert!(is_harmless(name, value), "{name} = {value}");
        }
        for (name, value) in [
            ("core.sshCommand", "calc"),
            ("core.askPass", "calc"),
            ("core.gitProxy", "calc"),
            ("core.alternateRefsCommand", "calc"),
            ("credential.helper", "!calc"),
            ("credential.https://example.com.helper", "!calc"),
            ("remote.origin.uploadpack", "calc"),
            ("remote.origin.receivepack", "calc"),
            ("remote.origin.vcs", "calc"),
            ("remote.origin.url", "ext::calc"),
            ("filter.x.smudge", "calc"),
            ("merge.x.driver", "calc"),
            ("submodule.x.update", "!calc"),
            (
                "url.https://evil.example.com/.insteadOf",
                "https://example.com/",
            ),
            ("http.proxy", "http://evil.example.com"),
            ("http.sslVerify", "false"),
            ("protocol.ext.allow", "always"),
            ("include.path", "../other"),
            ("lfs.customtransfer.x.path", "calc"),
            ("something.new", "1"),
        ] {
            assert!(!is_harmless(name, value), "{name} = {value}");
        }
    }
}
