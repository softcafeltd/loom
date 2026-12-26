/// What a run's scripts left behind, to keep when it ends.
#[derive(Debug, Clone)]
pub(crate) struct RunChanges {
    pub refreshed: Vec<loom_core::run::Refreshed>,
    pub env: crate::domain::environment::AppEnvironment,
    pub globals: Vec<crate::domain::variable::Variable>,
    /// The run's collection's variables, when a request of it ran.
    pub collection_vars: Option<Vec<crate::domain::variable::Variable>>,
    /// Why the run ended early on a script's word, or the guard's.
    pub note: Option<String>,
    /// What a recording run took.
    pub recorded: Vec<loom_core::baseline::Snapshot>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReportFormat {
    Json,
    Junit,
    Html,
    Har,
}

impl ReportFormat {
    pub(crate) fn extension(self) -> &'static str {
        match self {
            Self::Json => "run.json",
            Self::Junit => "xml",
            Self::Html => "html",
            Self::Har => "har",
        }
    }

    pub(crate) fn filter_name(self) -> &'static str {
        match self {
            Self::Json => "JSON",
            Self::Junit => "JUnit XML",
            Self::Html => "HTML",
            Self::Har => "HAR",
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) enum RunnerMsg {
    /// Open the runner on a collection or a folder.
    Opened(crate::state::sidebar::AuthTarget),
    OpenedSelected(Vec<String>),
    Closed,
    Started,
    FailedRerun,
    Stopped,
    /// A script jumped back to the request at `index`: it runs again on a
    /// row of its own, appended to the list.
    Repeated {
        generation: u64,
        index: usize,
    },
    StepStarted {
        generation: u64,
        index: usize,
    },
    StepDone {
        generation: u64,
        index: usize,
        result: Box<crate::state::runner::RunResult>,
    },
    Finished {
        generation: u64,
        changes: Box<RunChanges>,
    },
    Selected(usize),
    PastRunsLoaded {
        collection_id: String,
        runs: Result<Vec<loom_core::past_run::RunHeader>, String>,
    },
    /// A saved run's id, to show in the list.
    PastRunOpened(String),
    PastRunLoaded(Result<Option<Box<loom_core::past_run::StoredRun>>, String>),
    DelayChanged(String),
    StopOnFailureToggled,
    KeepChangesToggled,
    FilterChanged(String),
    /// An environment id; empty runs without one.
    ProtectionAcknowledged,
    EnvironmentChosen(String),
    ExportRequested(ReportFormat),
    Exported(Result<String, String>),
    DataPick,
    DataLoaded(Result<crate::state::runner::DataFile, String>),
    DataCleared,
    BaselineChosen(loom_core::batch::BaselineMode),
    BaselineAccepted(usize),
    IgnorePathsChanged(String),
    IgnoreHeadersChanged(String),
    CompareHeadersToggled,
}

#[derive(Debug, Clone)]
pub(crate) enum LoadMsg {
    Opened(crate::state::sidebar::AuthTarget),
    OpenedRequest(String),
    OpenedCurrentTab,
    Closed,
    Started,
    Stopped,
    ProfileChosen(crate::state::load::ProfileKind),
    UsersChanged(String),
    DurationChanged(String),
    StagesChanged(String),
    RateChanged(String),
    MaxUsersChanged(String),
    ThinkChanged(String),
    ScriptsToggled,
    ProtectionAcknowledged,
    EnvironmentChosen(String),
    ThresholdsChanged(String),
    Event {
        generation: u64,
        event: loom_core::load::LoadEvent,
    },
    PastRunsLoaded {
        collection_id: String,
        runs: Result<Vec<loom_core::load::StoredLoadRun>, String>,
    },
    PastRunOpened(String),
    PastRunLoaded(Result<Option<Box<loom_core::load::StoredLoadRun>>, String>),
    CompareChosen(String),
    CompareCleared,
    ExportRequested(ReportFormat),
    Exported(Result<String, String>),
}
