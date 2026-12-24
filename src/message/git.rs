#[derive(Debug, Clone)]
pub(crate) enum GitMsg {
    Refresh,
    /// A background job ended with this message; the next one may start.
    JobFinished(Box<GitMsg>),
    Loaded(Box<GitView>),
    /// The checked-out branch of `repo`, read from HEAD alone.
    BranchLoaded {
        repo: String,
        branch: Option<String>,
    },
    /// The global git identity, read once at start.
    DefaultIdentityLoaded(Option<crate::services::vcs::GitIdentity>),
    SelectRepo(String),
    CloneUrlChanged(String),
    CloneRepo,
    OpenFolder,
    FolderPicked(Option<std::path::PathBuf>),
    /// What the picked folder holds, before anything is added or created.
    FolderProbed {
        path: std::path::PathBuf,
        folder: crate::services::vcs::Folder,
    },
    /// Initialise the folder the panel asked about, then add it.
    ConfirmInit,
    /// Close the panel's question without doing anything.
    DismissPrompt,
    RepoAdded(Box<RepoAddPayload>),
    /// Ask how to remove the repository with this id.
    RemoveRepo(String),
    /// Remove the repository, deleting its collections from the workspace or
    /// keeping them out of every repository.
    ConfirmRemoveRepo {
        id: String,
        keep_collections: bool,
    },
    CommitMessageChanged(String),
    Commit,
    RemoteUrlChanged(String),
    SetRemote,
    Fetch,
    Pull,
    Push,
    NewBranchNameChanged(String),
    CreateBranch,
    SwitchBranch(String),
    /// The switch was refused: these uncommitted files would be lost.
    SwitchBlocked {
        branch: String,
        changes: Vec<String>,
    },
    /// `job` was refused: the repository makes these settings, which can run
    /// programs, itself.
    AsksTrust {
        settings: Vec<String>,
        job: crate::state::git::GitJob,
    },
    /// Agree to the settings the panel asked about, and do the job.
    ConfirmTrust,
    /// Switch to the branch anyway, discarding uncommitted edits.
    DiscardAndSwitch(String),
    /// Show this tab's request as git changed it, dropping the tab's edits.
    ReloadTab(String),
    /// Keep this tab's edits over the version git brought in.
    KeepMine(String),
    AskRestore(String),
    CancelRestore,
    RestoreCommit(String),
    ToggleDiff,
    DiffLoaded {
        repo: String,
        generation: u64,
        diff: String,
    },
    Synced(Box<SyncPayload>),
    HistorySearchChanged(String),
    Done(String),
    Error(String),
}

#[derive(Debug, Clone)]
pub(crate) struct RepoSummary {
    pub id: String,
    pub health: RepoHealth,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RepoHealth {
    Ready {
        branch: String,
        changes: usize,
    },
    /// The folder is gone: moved, deleted or on an unmounted drive.
    Missing,
    /// The folder exists but is no longer a repository.
    NotARepository,
    Failed(String),
}

#[derive(Debug, Clone)]
pub(crate) struct GitView {
    /// The repository and repo-switch generation the view was read for.
    pub repo: String,
    pub generation: u64,
    pub summaries: Vec<RepoSummary>,
    pub status: Option<crate::services::vcs::RepoStatus>,
    pub branches: Vec<crate::services::vcs::BranchInfo>,
    pub log: Vec<crate::services::vcs::CommitInfo>,
    /// Names, from the last commit, of collections whose files were deleted.
    pub removed_names: std::collections::HashMap<String, String>,
    /// What the working tree write had to leave out, for the panel.
    pub warnings: Vec<String>,
    /// Who plain `git commit` would commit as in the repository.
    pub identity: Option<crate::services::vcs::GitIdentity>,
}

#[derive(Debug, Clone)]
pub(crate) struct RepoAddPayload {
    pub name: String,
    pub path: std::path::PathBuf,
    pub remote_url: Option<String>,
    pub loaded: crate::services::vcs::LoadedCollections,
    pub global_script: Option<(String, String)>,
}

#[derive(Debug, Clone)]
pub(crate) struct SyncPayload {
    pub repo_id: String,
    pub loaded: crate::services::vcs::LoadedCollections,
    pub label: String,
    pub global_script: Option<(String, String)>,
}
