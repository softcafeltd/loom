/// The Mocks panel. Ids are collection ids unless named otherwise.
#[derive(Debug, Clone)]
pub(crate) enum MocksMsg {
    SettingsToggled(String),
    Started(String),
    Stopped(String),
    AutoStartToggled(String),
    CorsToggled(String),
    SpecToggled(String),
    ValidationToggled(String),
    FieldEdited(crate::state::mocks::MockField, String),
    MatcherToggled {
        collection_id: String,
        request_id: String,
        kind: crate::state::mocks::MatcherKind,
        name: String,
    },
    BaseUrlCopied(String),
    BaseUrlSaved {
        collection_id: String,
        env_id: String,
    },
    /// Opens the request with this id.
    HitOpened(String),
    /// Makes a request from the call with this number.
    RequestFromHit(u64),
    HitsCleared,
    Event {
        collection_id: String,
        generation: u64,
        event: loom_serve::ServeEvent,
    },
}
