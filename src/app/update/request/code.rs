use crate::app::AppState;
use crate::message::{Message, RequestMsg};
use crate::services::codegen;
use crate::state::tabs::editor_message_edits_content;
use iced::Task;
use loom_core::domain::protocol::Protocol;

/// The active tab as code in the chosen language. `{{variables}}` are filled
/// from the active environment, so the code runs as copied, unless the user
/// asked to keep them.
fn export_code(state: &AppState) -> Result<String, String> {
    let keep_variables = state.chrome.curl_keep_variables;
    let env = if keep_variables {
        None
    } else {
        state.effective_env()
    };
    let tab = state.tabs.active_tab();
    let request = state.with_inherited_auth(tab, tab.to_request());
    codegen::generate(
        code_lang(state),
        &request.resolve(env.as_ref()),
        codegen::Options { keep_variables },
    )
}

/// A gRPC request can only be written as `grpcurl`.
pub(crate) fn code_lang(state: &AppState) -> codegen::Lang {
    if state.tabs.active_tab().protocol == Protocol::Grpc {
        codegen::Lang::Grpcurl
    } else {
        state.chrome.code_lang
    }
}

pub(super) fn open_code_dialog(state: &mut AppState) {
    match export_code(state) {
        Ok(code) => {
            set_code(state, code);
            state.curl_modal_open = true;
        }
        Err(err) => state.status_message = Some(err),
    }
}

pub(super) fn refresh_code(state: &mut AppState) {
    match export_code(state) {
        Ok(code) => set_code(state, code),
        Err(err) => state.status_message = Some(err),
    }
}

/// The viewer holds a capped preview so a huge export stays cheap; Copy
/// still takes the full `curl_modal_command`.
fn set_code(state: &mut AppState, code: String) {
    let head = crate::services::format::head_capped(&code, crate::consts::EXPORT_PREVIEW_BYTES);
    state.curl_modal_editor = crate::state::tabs::make_code_editor(head, code_lang(state).syntax());
    state.curl_modal_command = code;
}

pub(super) fn code_viewer_edited(
    state: &mut AppState,
    msg: &iced_code_editor::Message,
) -> Task<Message> {
    if editor_message_edits_content(msg) || matches!(msg, iced_code_editor::Message::VimKey(_)) {
        return Task::none();
    }
    state
        .curl_modal_editor
        .update(msg)
        .map(|m| Message::Request(RequestMsg::CodeViewerEdited(m)))
}

pub(super) fn copy_code(state: &mut AppState) -> Task<Message> {
    let lang = code_lang(state);
    state.status_message = Some(if lang == codegen::Lang::Curl {
        "cURL command copied!".to_owned()
    } else {
        format!("{} code copied!", lang.label())
    });
    iced::clipboard::write::<Message>(state.curl_modal_command.clone())
}

#[cfg(test)]
mod curl_export_tests {
    use crate::app::update::request::command::apply_parsed_command;
    use crate::domain::environment::AppEnvironment;
    use crate::domain::request::BodyType;
    use crate::domain::request::{ApiKeyLocation, AuthType, HttpMethod, KeyValue};
    use crate::services::curl;
    use crate::state::tabs::RequestTabState;

    fn export(tab: &RequestTabState) -> String {
        curl::export(&tab.to_request().resolve(None)).unwrap()
    }

    #[test]
    fn header_api_keys_are_exported() {
        let mut tab = RequestTabState::new();
        tab.set_url("https://x.io".into());
        tab.auth_type = AuthType::ApiKey;
        tab.api_key_location = ApiKeyLocation::Header;
        tab.api_key_name = "X-Api-Key".into();
        tab.api_key_value = "k1".into();
        assert!(
            export(&tab).contains("--header 'X-Api-Key: k1'"),
            "{}",
            export(&tab)
        );
    }

    #[test]
    fn cookie_auth_is_exported() {
        let mut tab = RequestTabState::new();
        tab.set_url("https://x.io".into());
        tab.auth_type = AuthType::Cookie;
        tab.cookie_string = "sid=abc; theme=dark".into();
        assert!(
            export(&tab).contains("--cookie 'sid=abc; theme=dark'"),
            "{}",
            export(&tab)
        );
    }

    #[test]
    fn jwt_auth_is_exported_as_a_signed_bearer_token() {
        let mut tab = RequestTabState::new();
        tab.set_url("https://x.io".into());
        tab.auth_type = AuthType::JwtUser;
        tab.jwt_subject = "user-1".into();
        tab.jwt_secret = "s3cret".into();
        let cmd = export(&tab);
        assert!(cmd.contains("Authorization: Bearer ey"), "{cmd}");
    }

    #[test]
    fn jwt_is_signed_with_environment_values() {
        use crate::services::http::make_jwt_at;
        use base64::Engine as _;

        let mut tab = RequestTabState::new();
        tab.set_url("https://x.io".into());
        tab.auth_type = AuthType::JwtUser;
        tab.jwt_subject = "{{user}}".into();
        tab.jwt_secret = "{{jwt_key}}".into();
        let env = AppEnvironment {
            id: "env".into(),
            name: "env".into(),
            variables: [("user", "user-1"), ("jwt_key", "s3cret")]
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
            is_active: true,
            ..Default::default()
        };

        let cmd = curl::export(&tab.to_request().resolve(Some(&env))).unwrap();
        let token = cmd
            .split("Bearer ")
            .nth(1)
            .and_then(|rest| rest.split('\'').next())
            .unwrap_or_else(|| panic!("no bearer token in {cmd}"));
        // The token carries the second it was issued: read that back rather
        // than race the clock.
        let payload = token.split('.').nth(1).expect("a JWT has three parts");
        let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(payload)
            .unwrap();
        let claims: serde_json::Value = serde_json::from_slice(&payload).unwrap();
        let issued_at = claims["iat"].as_u64().expect("an iat claim");
        assert_eq!(token, make_jwt_at("user-1", "s3cret", issued_at), "{cmd}");
    }

    #[test]
    fn json_bodies_export_their_content_type() {
        let mut tab = RequestTabState::new();
        tab.method = HttpMethod::Post;
        tab.set_url("https://x.io".into());
        tab.body_type = BodyType::Json;
        tab.reset_body_editor("{\"a\":1}");
        let cmd = export(&tab);
        assert!(
            cmd.contains("--header 'Content-Type: application/json'"),
            "{cmd}"
        );

        tab.headers.push(KeyValue {
            id: "ct".into(),
            key: "content-type".into(),
            value: "application/vnd.api+json".into(),
            enabled: true,
            description: String::new(),
        });
        let cmd = export(&tab);
        assert_eq!(
            cmd.to_ascii_lowercase().matches("content-type").count(),
            1,
            "{cmd}"
        );
        assert!(cmd.contains("application/vnd.api+json"), "{cmd}");
    }

    #[test]
    fn exported_commands_import_back_to_the_same_request() {
        let mut tab = RequestTabState::new();
        tab.method = "POST".parse().unwrap();
        tab.set_url("https://x.io/a".into());
        tab.auth_type = AuthType::Bearer;
        tab.bearer_token = "tok".into();
        tab.body_type = BodyType::Json;
        tab.body_editor = crate::state::tabs::make_code_editor("{\"a\":1}", "json");

        let mut back = RequestTabState::new();
        apply_parsed_command(&mut back, curl::parse(&export(&tab)), 0);
        assert_eq!(back.url, "https://x.io/a");
        assert_eq!(back.method.as_str(), "POST");
        assert_eq!(back.auth_type, AuthType::Bearer);
        assert_eq!(back.bearer_token, "tok");
        assert_eq!(back.body_editor.content(), "{\"a\":1}");
    }
}
