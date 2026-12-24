#[derive(Debug, Clone)]
pub(crate) enum VarCardMsg {
    Opened { field: String, name: String },
    Closed,
    DraftChanged(String),
    TargetChosen(crate::state::var_card::VarTarget),
    SecretToggled,
    RevealToggled,
    Saved,
    EditAll,
}

#[derive(Debug, Clone)]
pub(crate) enum ProtectionMsg {
    Confirmed,
    Cancelled,
    SnoozeToggled,
    AskAgain(String),
}

/// The answer to a question about changes that came from outside.
#[derive(Debug, Clone, Copy)]
pub(crate) enum ReviewMsg {
    Trusted,
    Cancelled,
}

#[derive(Debug, Clone)]
pub(crate) enum EnvMsg {
    CompareOpened,
    CompareOpenedFor(String),
    CompareClosed,
    LeftChosen(String),
    RightChosen(String),
    CompareAcknowledged,
    CompareRun,
    CompareDone {
        tab_id: String,
        left: (String, String),
        right: (String, String),
    },
    MatrixOpened,
    MatrixClosed,
    CellEdited {
        env_id: String,
        name: String,
        value: String,
    },
}

#[derive(Debug, Clone)]
pub(crate) enum FindMsg {
    Opened,
    Closed,
    PatternChanged(String),
    ReplacementChanged(String),
    RegexToggled,
    CaseToggled,
    WordToggled,
    ScopeChosen(Option<String>),
    HitToggled(usize),
    AllToggled(bool),
    ReplaceSelected,
    UndoReplace,
}

#[derive(Debug, Clone)]
pub(crate) enum SaveDialogMsg {
    Close,
    NameChanged(String),
    ParentSelected(String),
    ToggleNewCollection,
    NewCollectionNameChanged(String),
    Confirm,
}

#[derive(Debug, Clone)]
pub(crate) enum PaletteMsg {
    Open,
    Close,
    QueryChanged(String),
    MoveDown,
    MoveUp,
    Confirm,
    ConfirmAt(usize),
    /// The result list scrolled to this vertical offset.
    Scrolled(f32),
}

/// The Cookies dialog. Indexes point into its list as last read.
#[derive(Debug, Clone)]
pub(crate) enum CookiesMsg {
    Opened,
    Closed,
    /// A new cookie, for this domain when given.
    Added(Option<String>),
    Edited(usize),
    FieldChanged(crate::state::cookies::CookieField, String),
    FlagToggled(crate::state::cookies::CookieFlag),
    DraftSaved,
    DraftCancelled,
    Deleted(usize),
    DomainDeleted(String),
    AllCleared,
}
