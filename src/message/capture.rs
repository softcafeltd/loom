/// The capture view. Ids are the captures' unless named otherwise.
#[derive(Debug, Clone)]
pub(crate) enum CaptureMsg {
    Toggled,
    Closed,
    Started,
    Stopped,
    AuthorityLoaded {
        result: Result<Option<std::sync::Arc<loom_serve::CertificateAuthority>>, String>,
        then_start: bool,
    },
    Events {
        generation: u64,
        events: Vec<loom_serve::ProxyEvent>,
    },
    FieldEdited(crate::state::capture::CaptureField, String),
    HostsToggled,
    /// Adds a host to the ones to decrypt.
    HostDecrypted(String),
    /// Tries hosts again whose clients refused the certificate.
    RefusedRetried,
    SearchEdited(String),
    KindSelected(loom_core::capture::CaptureKind),
    Scrolled {
        offset: f32,
        is_at_end: bool,
    },
    RowPressed(u64),
    DetailClosed,
    DetailReady(Box<crate::state::capture::ReadableCapture>),
    SideSelected(crate::state::capture::Side),
    CredentialsToggled,
    BodyCopied,
    Used(u64, crate::state::capture::CaptureUse),
    /// A capture as recorded and with its bodies decoded.
    Decoded {
        raw: std::sync::Arc<loom_core::capture::Capture>,
        readable: std::sync::Arc<loom_core::capture::Capture>,
        purpose: crate::state::capture::CaptureUse,
    },
    ExamplesListed(u64),
    ProxySettingsListed,
    MenuClosed,
    /// The address with the login in it.
    AddressCopied,
    PasswordCopied,
    ClientCertToggled,
    ProxySettingsCopied(crate::state::capture::Shell),
    ExportAsked,
    Cleared,
    Rules(RulesMsg),
    Paused(PausedMsg),
}

/// What the capture proxy changes in calls.
#[derive(Debug, Clone)]
pub(crate) enum RulesMsg {
    Toggled,
    Added,
    /// Starts a rule for calls like a capture.
    AddedFor(u64),
    Edited(String),
    FormClosed,
    Saved,
    KindSelected(crate::state::capture::rules::ActionKind),
    FieldEdited(crate::state::capture::rules::RuleField, String),
    FilePicked,
    FileChosen(String),
    MockSelected(String),
    SideSelected(loom_core::capture::MessageSide),
    PauseToggled(loom_core::capture::MessageSide),
    EnabledToggled(String),
    MovedUp(String),
    Deleted(String),
}

/// The call that waits at a breakpoint.
#[derive(Debug, Clone)]
pub(crate) enum PausedMsg {
    MethodEdited(String),
    UrlEdited(String),
    StatusEdited(String),
    HeadersEdited(iced::widget::text_editor::Action),
    BodyEdited(iced::widget::text_editor::Action),
    Continued,
    Aborted,
}
