mod body;
mod code;
mod command;
mod history;
mod rows;
mod tabs;
mod uploads;
mod url;

use crate::app::AppState;
use crate::app::request_ops::{format_body, send_request};
use crate::domain::request::KeyValue;
use crate::jobs::JobKind;
use crate::message::{AppMsg, FormatTarget, Message, RequestMsg};
use crate::services::import::httpie;
use crate::services::{codegen, curl};
use crate::state::message_log::LogPhase;
use crate::state::tabs::{Completion, CompletionField, RequestTabState};
use body::{
    add_form_field, body_edited, body_type_changed, graphql_variables_edited,
    pre_request_script_edited, remove_form_field, test_script_edited, toggle_body_indent_style,
    toggle_comments, toggle_form_field_type,
};
use code::{code_viewer_edited, copy_code, open_code_dialog, refresh_code};
use command::{
    clipboard_read, command_file_read, command_parsed, import_command, pick_command_file,
    read_clipboard,
};
use history::{record_undo, redo, undo};
use iced::Task;
use loom_core::domain::protocol::Protocol;
use loom_core::leaks::HostRule;
use loom_core::text::human_size;
use rows::{
    append_header, append_param, edit_param, edit_row, headers_bulk_edited, params_bulk_edited,
    remove_row, toggle_headers_bulk, toggle_params_bulk, toggle_row,
};
use tabs::{close_other_tabs, close_tabs_to_right, duplicate_tab, request_close, tab_ids};
use uploads::{BINARY_BODY_FIELD, attach_upload, pick_upload};
use url::{complete, sync_url_to_params, url_changed, url_edited};

pub(crate) use code::code_lang;
pub(in crate::app::update) use rows::focus_cell;

fn send(state: &mut AppState) -> Task<Message> {
    let tab = state.tabs.active_tab();
    match tab.effective_protocol() {
        Protocol::Http | Protocol::Grpc => {}
        Protocol::WebSocket if tab.ws.connected || tab.ws.connecting => return Task::none(),
        Protocol::WebSocket => return handle(state, RequestMsg::WsConnect),
        Protocol::SocketIo | Protocol::Mqtt => return super::live::connect(state),
    }
    let tab_id = state.tabs.active_tab().id.clone();
    state.protection.forget_confirmation(&tab_id);
    state.tabs.active_tab_mut().download = None;
    ask_or_send(state)
}

pub(in crate::app::update) fn ask_or_send(state: &mut AppState) -> Task<Message> {
    let tab = state.tabs.active_tab();
    if tab.url.trim().is_empty() {
        return Task::none();
    }
    if let Some(question) = state.protection_question(&tab.id, &tab.method) {
        state.protection.pending = Some(question);
        return Task::none();
    }
    let task = send_request(state);
    let env = state.effective_env();
    let tab = state.tabs.active_tab_mut();
    let url = loom_core::template::resolve_url(&tab.url, env.as_ref());
    tab.sent = Some(crate::state::response_view::Sent::new(
        &tab.method,
        &url,
        std::time::Instant::now(),
    ));
    task
}

#[expect(
    clippy::too_many_lines,
    reason = "one exhaustive match, a line or two for each message"
)]
pub(super) fn handle(state: &mut AppState, msg: RequestMsg) -> Task<Message> {
    let tab = state.tabs.active_tab_mut();
    record_undo(tab, &msg);
    match msg {
        RequestMsg::Noop => {}
        RequestMsg::Undo => undo(tab),
        RequestMsg::Redo => redo(tab),
        RequestMsg::UrlChanged(url) => url_changed(tab, url),
        RequestMsg::UrlEdited(action) => return url_edited(state, action),
        RequestMsg::MethodChanged(method) => {
            tab.modified |= tab.method != method;
            tab.method = method;
        }
        RequestMsg::TabSelected(selected) => tab.active_request_tab = selected,
        RequestMsg::BodyEdited(msg) => return body_edited(tab, &msg),
        RequestMsg::GraphQLVariablesEdited(msg) => return graphql_variables_edited(tab, &msg),
        RequestMsg::PreRequestScriptEdited(msg) => return pre_request_script_edited(tab, &msg),
        RequestMsg::TestScriptEdited(msg) => return test_script_edited(tab, &msg),

        RequestMsg::NewTab => {
            state.tabs.new_tab();
            return super::app_msg::focus_url_bar(state);
        }
        RequestMsg::NewTabFor(protocol) => {
            state.tabs.new_tab_for(protocol);
            return super::app_msg::focus_url_bar(state);
        }
        RequestMsg::CloseTab(id) => request_close(state, vec![id]),
        RequestMsg::CloseCurrentTab => {
            let id = state.tabs.active_tab().id.clone();
            request_close(state, vec![id]);
        }
        RequestMsg::CloseOtherTabs(keep) => close_other_tabs(state, keep),
        RequestMsg::CloseTabsToRight(id) => close_tabs_to_right(state, &id),
        RequestMsg::CloseAllTabs => {
            let all = tab_ids(state);
            request_close(state, all);
        }
        RequestMsg::DuplicateTab(id) => duplicate_tab(state, &id),
        RequestMsg::ConfirmCloseTab => {
            for id in std::mem::take(&mut state.close_confirm_tabs) {
                state.tabs.close(&id);
            }
        }
        RequestMsg::CancelCloseTab => state.close_confirm_tabs.clear(),
        RequestMsg::SwitchTab(index) => state.tabs.switch_to(index),

        RequestMsg::Send => return send(state),
        RequestMsg::Abort => abort(tab),
        RequestMsg::UnresolvedNoticeDismissed => tab.sent_unresolved.clear(),
        RequestMsg::LeakAccepted => {
            tab.accepted_leaks = std::mem::take(&mut tab.leak_warning);
            return ask_or_send(state);
        }
        RequestMsg::LeakDismissed => tab.leak_warning.clear(),

        RequestMsg::HeaderAdded => {
            tab.headers.push(KeyValue::new_empty());
            tab.modified = true;
        }
        RequestMsg::HeaderAppended(field, text) => return append_header(state, field, text),
        RequestMsg::HeaderRemoved(id) => tab.modified |= remove_row(&mut tab.headers, &id),
        RequestMsg::HeaderToggled(id) => {
            tab.modified |= edit_row(&mut tab.headers, &id, toggle_row);
        }
        RequestMsg::HeaderKeyChanged(id, text) => {
            tab.modified |= edit_row(&mut tab.headers, &id, |row| row.key = text);
        }
        RequestMsg::HeaderValueChanged(id, text) => {
            tab.completion = Completion::at(CompletionField::Header(id.clone()), &text);
            tab.modified |= edit_row(&mut tab.headers, &id, |row| row.value = text);
        }
        RequestMsg::HeaderDescriptionChanged(id, text) => {
            tab.modified |= edit_row(&mut tab.headers, &id, |row| row.description = text);
        }
        RequestMsg::HeadersBulkToggle => toggle_headers_bulk(tab),
        RequestMsg::HeadersBulkEdited(action) => headers_bulk_edited(tab, action),

        RequestMsg::ParamAdded => {
            tab.params.push(KeyValue::new_empty());
            tab.modified = true;
        }
        RequestMsg::ParamAppended(field, text) => return append_param(state, field, text),
        RequestMsg::ParamRemoved(id) => {
            if remove_row(&mut tab.params, &id) {
                sync_url_to_params(tab);
            }
        }
        RequestMsg::ParamToggled(id) => edit_param(tab, &id, toggle_row),
        RequestMsg::ParamKeyChanged(id, text) => edit_param(tab, &id, |row| row.key = text),
        RequestMsg::ParamValueChanged(id, text) => {
            tab.completion = Completion::at(CompletionField::Param(id.clone()), &text);
            edit_param(tab, &id, |row| row.value = text);
        }
        RequestMsg::ParamDescriptionChanged(id, text) => {
            tab.modified |= edit_row(&mut tab.params, &id, |row| row.description = text);
        }
        RequestMsg::ParamsBulkToggle => toggle_params_bulk(tab),
        RequestMsg::ParamsBulkEdited(action) => params_bulk_edited(tab, action),

        RequestMsg::PathVariableToggled(id) => {
            tab.modified |= edit_row(&mut tab.path_variables, &id, toggle_row);
        }
        RequestMsg::PathVariableValueChanged(id, text) => {
            tab.modified |= edit_row(&mut tab.path_variables, &id, |row| row.value = text);
        }
        RequestMsg::PathVariableDescriptionChanged(id, text) => {
            tab.modified |= edit_row(&mut tab.path_variables, &id, |row| row.description = text);
        }

        RequestMsg::AuthTypeChanged(name) => {
            if let Ok(chosen) = name.parse() {
                tab.modified |= tab.auth_type != chosen;
                tab.auth_type = chosen;
            }
        }
        RequestMsg::BearerTokenChanged(text) => {
            set_field(&mut tab.bearer_token, text, &mut tab.modified);
        }
        RequestMsg::BasicUserChanged(text) => {
            set_field(&mut tab.basic_user, text, &mut tab.modified);
        }
        RequestMsg::BasicPassChanged(text) => {
            set_field(&mut tab.basic_pass, text, &mut tab.modified);
        }
        RequestMsg::ToggleBasicPassVisibility => tab.show_basic_pass = !tab.show_basic_pass,
        RequestMsg::ApiKeyNameChanged(text) => {
            set_field(&mut tab.api_key_name, text, &mut tab.modified);
        }
        RequestMsg::ApiKeyValueChanged(text) => {
            set_field(&mut tab.api_key_value, text, &mut tab.modified);
        }
        RequestMsg::ApiKeyLocationChanged(name) => {
            if let Ok(chosen) = name.parse() {
                tab.modified |= tab.api_key_location != chosen;
                tab.api_key_location = chosen;
            }
        }
        RequestMsg::CookieStringChanged(text) => {
            set_field(&mut tab.cookie_string, text, &mut tab.modified);
        }
        RequestMsg::JwtSecretChanged(text) => {
            set_field(&mut tab.jwt_secret, text, &mut tab.modified);
        }
        RequestMsg::JwtSubjectChanged(text) => {
            set_field(&mut tab.jwt_subject, text, &mut tab.modified);
        }
        RequestMsg::JwtAlgoChanged(text) => set_field(&mut tab.jwt_algo, text, &mut tab.modified),
        RequestMsg::AuthEdited(field, text) => {
            if let Some(slot) = tab.auth_slot(field) {
                *slot = text;
                tab.modified = true;
            }
        }
        RequestMsg::OAuth2Edited(field, text) => {
            *tab.oauth2.field_mut(field) = text;
            tab.modified = true;
        }
        RequestMsg::OAuth2GrantChanged(id) => {
            let grant = crate::domain::oauth2::OAuth2Grant::from_id(&id);
            tab.modified |= tab.oauth2.grant != grant;
            tab.oauth2.grant = grant;
        }
        RequestMsg::FetchOAuth2Token => return crate::app::request_ops::fetch_oauth2_token(state),

        RequestMsg::BodyTypeChanged(chosen) => body_type_changed(tab, chosen),
        RequestMsg::FormatBody => {
            let text = tab.body_editor.content();
            return format_body(tab, text, FormatTarget::RequestBody);
        }
        RequestMsg::ToggleBodyIndentStyle => toggle_body_indent_style(tab),
        RequestMsg::CommentToggle => return toggle_comments(tab),
        RequestMsg::BinaryPickFile => {
            return pick_upload(tab.id.clone(), BINARY_BODY_FIELD.to_owned());
        }
        RequestMsg::FormFieldAdded => add_form_field(tab),
        RequestMsg::FormFieldRemoved(index) => remove_form_field(tab, index),
        RequestMsg::FormFieldTypeToggled(index) => toggle_form_field_type(tab, index),
        RequestMsg::FormFieldKeyChanged(index, text) => {
            if let Some(field) = tab.form_fields.get_mut(index) {
                field.key = text;
                tab.modified = true;
            }
        }
        RequestMsg::FormFieldValueChanged(index, text) => {
            if let Some(field) = tab.form_fields.get_mut(index) {
                field.value = text;
                tab.modified = true;
            }
        }
        RequestMsg::FormFieldPickFile(index) => {
            if let Some(field) = tab.form_fields.get(index) {
                return pick_upload(tab.id.clone(), field.id.clone());
            }
        }
        RequestMsg::FormFieldFilePicked {
            tab_id,
            field_id,
            pasted_path,
            file,
        } => attach_upload(state, &tab_id, &field_id, pasted_path, file),
        RequestMsg::FormValueExpandToggled(index) => tab.toggle_form_expand(index),
        RequestMsg::FormValuePagePrev(index) => tab.turn_form_page(index, false),
        RequestMsg::FormValuePageNext(index) => tab.turn_form_page(index, true),
        RequestMsg::FormValueEdited(index, message) => {
            let (task, _changed) = tab.update_form_viewer(index, &message);
            return task
                .map(move |message| Message::Request(RequestMsg::FormValueEdited(index, message)));
        }
        RequestMsg::FormValueCopy(index) => {
            let field = tab.form_fields.get(index);
            let value = field.map(|field| field.value.clone()).unwrap_or_default();
            state.status_message = Some("Copied!".to_owned());
            return iced::clipboard::write::<Message>(value);
        }

        RequestMsg::WsMessageChanged(text) => tab.ws.draft = text,
        RequestMsg::WsConnect => connect_web_socket(state),
        RequestMsg::WsDisconnect => {
            tab.ws.outgoing_tx = None;
            tab.ws.connected = false;
            tab.ws.connecting = false;
        }
        RequestMsg::WsSend => return send_web_socket_draft(tab),

        RequestMsg::OpenImportDialog => state.import_dialog_open = true,
        RequestMsg::CloseImportDialog => state.import_dialog_open = false,
        RequestMsg::ImportCurl(command) => return import_command(state, command, curl::parse),
        RequestMsg::ImportHttpie(command) => return import_command(state, command, httpie::parse),
        RequestMsg::ImportCommandParsed {
            tab_id,
            parsed,
            cmd_len,
        } => return command_parsed(state, &tab_id, parsed, cmd_len),
        RequestMsg::ImportCommandFailed(reason) => {
            state.importing = false;
            state.status_message = Some(format!("Couldn't import the command: {reason}."));
        }
        RequestMsg::OversizedUrlRejected(len) => {
            state.status_message = Some(format!(
                "Dropped {} of text: not a curl/HTTPie command, and too large for the URL bar. Use Import for huge commands.",
                human_size(len),
            ));
        }
        RequestMsg::ImportFromClipboard => return read_clipboard(state),
        RequestMsg::ImportClipboardText(text) => return clipboard_read(state, text),
        RequestMsg::ImportFromFile => return pick_command_file(state),
        RequestMsg::ImportFileReady(picked) => return command_file_read(state, picked),

        RequestMsg::SaveRequest => return super::save_dialog::save(state),
        RequestMsg::SaveRequestAs => return super::save_dialog::save_as(state),

        RequestMsg::ExportCurl => {
            state.chrome.code_lang = codegen::Lang::Curl;
            open_code_dialog(state);
        }
        RequestMsg::OpenCodeDialog => open_code_dialog(state),
        RequestMsg::CodeLangChanged(lang) => {
            state.chrome.code_lang = lang;
            refresh_code(state);
        }
        RequestMsg::CurlKeepVariablesToggled => {
            state.chrome.curl_keep_variables = !state.chrome.curl_keep_variables;
            refresh_code(state);
        }
        RequestMsg::CloseCurlModal => {
            state.curl_modal_open = false;
            state.curl_modal_editor.lose_focus();
        }
        RequestMsg::CodeViewerEdited(msg) => return code_viewer_edited(state, &msg),
        RequestMsg::CopyCurlToClipboard => return copy_code(state),

        RequestMsg::FollowRedirectsToggled(follow) => {
            if tab.follow_redirects.unwrap_or(true) != follow {
                tab.follow_redirects = (!follow).then_some(false);
                tab.modified = true;
            }
        }
        RequestMsg::RetryEdited(edit) => tab.modified |= super::retry::edit(&mut tab.retry, edit),
        RequestMsg::TimeoutChanged(text) => {
            if text.chars().all(|c| c.is_ascii_digit()) && tab.timeout_text != text {
                tab.timeout_text = text;
                tab.modified = true;
            }
        }

        RequestMsg::CheckAdd => {
            super::checks::add_check(&mut tab.checks);
            tab.modified = true;
        }
        RequestMsg::CheckEdit(id, edit) => {
            tab.modified |= super::checks::edit_check(&mut tab.checks, &id, edit);
        }
        RequestMsg::ExtractAdd => {
            super::checks::add_extractor(&mut tab.checks);
            tab.modified = true;
        }
        RequestMsg::ExtractEdit(id, edit) => {
            tab.modified |= super::checks::edit_extractor(&mut tab.checks, &id, edit);
        }

        RequestMsg::CompletionDismissed => tab.completion = None,
        RequestMsg::CompletionChosen(name) => return complete(state, &name),

        RequestMsg::ExampleRename { id, name } => {
            if let Some(example) = tab.examples.iter_mut().find(|e| e.id == id) {
                example.name = name;
                tab.modified = true;
            }
        }
        RequestMsg::ExampleMockEdited { id, field, text } => {
            if let Some(example) = tab.examples.iter_mut().find(|e| e.id == id) {
                tab.modified |= super::examples::edit_mock(example, field, text);
            }
        }
        RequestMsg::ExampleDelete(id) => {
            let before = tab.examples.len();
            tab.examples.retain(|e| e.id != id);
            tab.modified |= tab.examples.len() != before;
        }
        RequestMsg::ExampleOpen(id) => return super::examples::open(state, &id),
    }
    Task::none()
}

fn set_field(field: &mut String, text: String, modified: &mut bool) {
    *field = text;
    *modified = true;
}

fn abort(tab: &mut RequestTabState) {
    if let Some(stream) = tab.stream.as_mut().filter(|_| tab.is_loading) {
        stream.stop.cancel();
        stream.outbox = None;
        stream.log.phase = LogPhase::Stopped;
    } else {
        tab.jobs.cancel(JobKind::Request);
        tab.is_loading = false;
        tab.download = None;
    }
}

fn connect_web_socket(state: &mut AppState) {
    let env = state.effective_env();
    let tab = state.tabs.active_tab_mut();
    tab.ws.url = loom_core::domain::protocol::socket_url(&loom_core::template::resolve_url(
        &tab.url,
        env.as_ref(),
    ));
    tab.ws.messages.clear();
    if let Err(refused) = HostRule::of(env.as_ref()).check_address(&tab.ws.url) {
        tab.ws.messages.push(crate::state::tabs::WsMessage::text(
            &refused.to_string(),
            crate::state::tabs::WsFrame::Received,
        ));
        return;
    }
    tab.ws.connecting = true;
    tab.ws.connected = false;
}

fn send_web_socket_draft(tab: &mut RequestTabState) -> Task<Message> {
    let Some(outgoing) = tab.ws.outgoing_tx.clone() else {
        return Task::none();
    };
    let draft = std::mem::take(&mut tab.ws.draft);
    tab.ws.messages.push(crate::state::tabs::WsMessage::text(
        &draft,
        crate::state::tabs::WsFrame::Sent,
    ));
    Task::perform(
        async move {
            let _ = outgoing.send(draft).await;
        },
        |()| Message::App(AppMsg::Noop),
    )
}

#[cfg(test)]
mod timeout_field_tests {
    use super::*;

    #[test]
    fn turning_redirects_off_and_on_again_writes_nothing_by_default() {
        let dir = crate::test_support::TempDir::new("follow-redirects");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state.tabs.active_tab_mut().modified = false;
        let _ = handle(&mut state, RequestMsg::FollowRedirectsToggled(true));
        assert!(!state.tabs.active_tab().modified);
        let _ = handle(&mut state, RequestMsg::FollowRedirectsToggled(false));
        assert_eq!(state.tabs.active_tab().follow_redirects, Some(false));
        assert!(state.tabs.active_tab().modified);
        let _ = handle(&mut state, RequestMsg::FollowRedirectsToggled(true));
        assert_eq!(state.tabs.active_tab().follow_redirects, None);
    }

    #[test]
    fn the_timeout_field_takes_digits_only_and_marks_the_tab_edited() {
        let dir = crate::test_support::TempDir::new("timeout-field");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state.tabs.active_tab_mut().modified = false;
        let _ = handle(&mut state, RequestMsg::TimeoutChanged("12a".into()));
        assert_eq!(state.tabs.active_tab().timeout_text, "");
        assert!(!state.tabs.active_tab().modified);
        let _ = handle(&mut state, RequestMsg::TimeoutChanged("1500".into()));
        assert_eq!(state.tabs.active_tab().timeout_text, "1500");
        assert!(state.tabs.active_tab().modified);
        state.tabs.active_tab_mut().active_request_tab = crate::message::RequestTab::Settings;
        std::hint::black_box(crate::ui::layout::view(&state));
    }
}
