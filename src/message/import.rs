#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClashChoice {
    Replace,
    Copy,
    Skip,
}

#[derive(Debug, Clone)]
pub(crate) enum ImportMsg {
    /// Pick a collection file of any app Loom reads.
    ImportCollectionFile,
    OpenExportDialog(String),
    CloseExportDialog,
    /// The Export dialog's "Include secrets" switch.
    ExportIncludeSecretsToggled,
    ExportCollection(String),
    ExportCollectionJson(String),
    ExportOpenApi(String, loom_formats::import::swagger::Syntax),
    ExportAllCollections,
    /// Pick an OpenAPI or Swagger file to check a collection's responses against.
    AttachSpec(String),
    SpecPicked {
        collection_id: String,
        name: String,
        source: String,
    },
    DetachSpec(String),
    CollectionsImported(crate::services::import::ImportOutcome),
    /// A Postman environment file was picked.
    EnvironmentImported(crate::services::import::postman_environment::ImportedEnvironment),
    GlobalsImported(crate::services::import::postman_environment::ImportedGlobals),
    /// Save the environment with this id as a Postman environment file.
    /// An environment as a Postman file; `true` keeps secret values.
    ExportEnvironment(String, bool),
    HarRepeatsToggled,
    HarStaticFilesToggled,
    KeepSpecToggled,
    HarExportOpened,
    HarExportSecretsToggled,
    HarExportClosed,
    HarExportConfirmed,
    /// The entries to export, read off the UI thread.
    CapturesExported {
        text: String,
        include_secrets: bool,
    },
    HistoryExportRead {
        entries: Result<Vec<crate::domain::history::HistoryEntry>, String>,
        include_secrets: bool,
    },
    HeldExportConfirmed,
    HeldExportCancelled,
    /// The answer to an imported collection whose ids are taken.
    ClashResolved(ClashChoice),
    ExportDone(String),
    ExportFailed(String),
    Error(String),
}
