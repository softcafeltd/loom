//! The app's services. Most now live in workspace crates; the re-exports keep
//! the `crate::services::*` paths stable.

pub(crate) mod files;
pub(crate) mod format;
pub(crate) mod previews;
pub(crate) mod spreadsheet;

pub(crate) use loom_formats::{codegen, curl, import};
pub(crate) use loom_git::{repos, vcs};
pub(crate) use loom_http::websocket;

pub(crate) mod http {
    pub(crate) use loom_http::*;

    use crate::domain::model::Request;
    use crate::domain::response::HttpResponse;

    /// A response, tagged with the tab that sent the request.
    #[derive(Debug, Clone)]
    pub(crate) struct HttpResult {
        pub tab_id: String,
        /// The environment active at the send. Its test scripts write there,
        /// whichever is active by the time the response lands.
        pub env_id: Option<String>,
        /// The request as sent, after the pre-request scripts' changes.
        pub request: Request,
        pub response: HttpResponse,
    }
}

pub(crate) mod storage {
    pub(crate) use loom_store::*;

    use crate::state::session::AppSession;

    pub(crate) fn load_session(conn: &Connection) -> Result<Option<AppSession>, DbError> {
        let mut session: Option<AppSession> = loom_store::load_session(conn)?;
        if let Some(session) = session.as_mut() {
            loom_store::vault::unseal_values(
                conn,
                session
                    .tabs
                    .iter_mut()
                    .flat_map(crate::state::tabs::TabSnapshot::credentials),
            );
        }
        Ok(session)
    }

    pub(crate) fn save_sealed_session(
        conn: &Connection,
        session: &mut AppSession,
    ) -> Result<(), DbError> {
        loom_store::vault::seal_values(
            conn,
            session
                .tabs
                .iter_mut()
                .flat_map(crate::state::tabs::TabSnapshot::credentials),
        )?;
        loom_store::save_session(conn, session)
    }
}
