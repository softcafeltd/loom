#[derive(Debug, Clone)]
pub(crate) enum SettingsMsg {
    /// Open Settings on this page, or switch to it.
    PageSelected(crate::ui::settings::Page),
    Closed,
    ThemeChanged(usize),
    AppearanceAutomatic,
    SystemThemeChanged(iced::theme::Mode),
    LayoutDirectionToggled,
    ReduceMotionToggled,
    ZoomSelected(f64),
    DefaultTimeoutChanged(String),
    GitNameChanged(String),
    GitEmailChanged(String),
    GlobalPreRequestScriptEdited(iced_code_editor::Message),
    GlobalTestScriptEdited(iced_code_editor::Message),
    /// Toggle one of the TLS/connection workarounds.
    TlsOptionToggled(TlsOption),
    NetworkEdited(crate::state::network::NetworkField, String),
    /// Pick a file for a certificate or key field.
    NetworkBrowse(crate::state::network::NetworkField),
    NetworkApplied,
    NetworkReverted,
    VaultRecoveryShown,
    VaultRecoveryLoaded(Result<Option<crate::state::vault::RecoveryText>, String>),
    VaultRecoveryHidden,
    VaultRecoveryCopied,
    VaultImportEdited(String),
    VaultImported,
    VaultImportDone(Result<(), String>),
    VaultRequireToggled,
    HistoryMaskToggled,
    HistoryToggled,
    HistoryDaysEdited(String),
    ProxyCaExportAsked,
    ProxyCaReadyToExport(Result<crate::state::capture::CaInfo, String>),
    ProxyCaReplaceAsked,
    ProxyCaReplaced(Result<crate::state::capture::CaInfo, String>),
    CompanyLinkPressed(crate::state::about::CompanyLink),
    CompanyLinkOpened(crate::state::about::CompanyLink, bool),
    CompanyLinkCopied(crate::state::about::CompanyLink),
    LicencesToggled,
    LicenceOpened(usize),
    LicenceClosed,
}

/// The individual TLS/connection settings, for `SettingsMsg::TlsOptionToggled`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TlsOption {
    AcceptInvalidCerts,
    Http1Only,
    ForceTls12,
    ForceTls13,
}
