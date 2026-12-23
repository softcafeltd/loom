use std::sync::Arc;

use loom_core::script::ScriptsOutcome;

use crate::domain::environment::AppEnvironment;
use crate::domain::model::Request;
use crate::state::graphql::{LoadedSchema, SchemaKey};

/// A schema that was read, with the text it was read from.
#[derive(Debug, Clone)]
pub(crate) struct ReadSchema {
    pub loaded: Arc<LoadedSchema>,
    pub source: Arc<str>,
}

#[derive(Debug, Clone)]
pub(crate) enum GraphqlMsg {
    FetchPressed,
    FetchCancelled,
    LeaksAccepted,
    LeaksDismissed,
    /// The pre-request scripts of a schema fetch ran.
    Prepared {
        tab_id: String,
        generation: u64,
        request: Box<Request>,
        env: Option<AppEnvironment>,
        scripts: Box<ScriptsOutcome>,
    },
    FilePressed,
    FilePicked {
        tab_id: String,
        path: std::path::PathBuf,
    },
    /// A schema arrived from the server or a file.
    Arrived {
        tab_id: String,
        generation: u64,
        result: Result<ReadSchema, String>,
    },
    /// The schema kept from an earlier fetch was looked up.
    Restored {
        tab_id: String,
        generation: u64,
        key: SchemaKey,
        found: Option<Arc<LoadedSchema>>,
    },
    ExplorerToggled,
    SearchChanged(String),
    TypeOpened(String),
    WentBack,
    FieldInserted {
        owner: String,
        name: String,
    },
    ProblemPressed(usize),
    SuggestionsAsked,
    SuggestionMoved(isize),
    SuggestionChosen(Option<usize>),
    SuggestionsDismissed,
}
