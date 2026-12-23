use super::RequestTabState;
use super::make_code_editor;
use crate::domain::{
    model::{AuthField, AwsSigV4Auth, DigestAuth},
    oauth2::{OAuth2Auth, OAuth2Field},
    request::{ApiKeyLocation, AuthType, BinaryFile, BodyType, FormField, HttpMethod, KeyValue},
};
use crate::jobs::JobKind;
use iced::widget::text_editor;

/// Identifies the field an edit targets, so a run of keystrokes in one field
/// coalesces into a single undo entry instead of one per character.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EditKind {
    Url,
    /// A row's field, by the row's id.
    HeaderKey(String),
    HeaderValue(String),
    ParamKey(String),
    ParamValue(String),
    HeaderDescription(String),
    ParamDescription(String),
    PathVariableValue(String),
    PathVariableDescription(String),
    HeadersBulk,
    ParamsBulk,
    Bearer,
    BasicUser,
    BasicPass,
    ApiKeyName,
    ApiKeyValue,
    Cookie,
    JwtSecret,
    JwtSubject,
    JwtAlgo,
    OAuth2(OAuth2Field),
    Auth(AuthField),
}

/// A restorable checkpoint of the text-editable request fields. The body is
/// kept only by checkpoints of edits that replace it whole (imports): copying
/// it into every keystroke checkpoint would cost a full body each. Other body
/// and script edits go through the editors' own undo history.
#[derive(Clone)]
pub(crate) struct EditSnapshot {
    pub(super) url: String,
    pub(super) method: HttpMethod,
    pub(super) params: Vec<KeyValue>,
    pub(super) path_variables: Vec<KeyValue>,
    pub(super) headers: Vec<KeyValue>,
    pub(super) auth_type: AuthType,
    pub(super) bearer_token: String,
    pub(super) basic_user: String,
    pub(super) basic_pass: String,
    pub(super) api_key_name: String,
    pub(super) api_key_value: String,
    pub(super) api_key_location: ApiKeyLocation,
    pub(super) cookie_string: String,
    pub(super) jwt_secret: String,
    pub(super) jwt_subject: String,
    pub(super) jwt_algo: String,
    pub(super) oauth2: OAuth2Auth,
    pub(super) digest: DigestAuth,
    pub(super) aws_sigv4: AwsSigV4Auth,
    pub(super) body: Option<Box<BodySnapshot>>,
}

impl EditSnapshot {
    /// About how much text it holds.
    pub(super) fn bytes(&self) -> usize {
        let rows = |rows: &[KeyValue]| {
            rows.iter()
                .map(|r| r.key.len() + r.value.len())
                .sum::<usize>()
        };
        let fields = [
            &self.url,
            &self.bearer_token,
            &self.basic_user,
            &self.basic_pass,
            &self.api_key_name,
            &self.api_key_value,
            &self.cookie_string,
            &self.jwt_secret,
            &self.jwt_subject,
            &self.jwt_algo,
        ];
        let body = self.body.as_ref().map_or(0, |b| {
            let form: usize = b
                .form_fields
                .iter()
                .map(|f| f.key.len() + f.value.len() + f.file_data.as_ref().map_or(0, String::len))
                .sum();
            b.text.len()
                + b.graphql_variables.len()
                + form
                + b.binary_file.file_data.as_ref().map_or(0, String::len)
        });
        fields.iter().map(|f| f.len()).sum::<usize>()
            + self.oauth2.text_bytes()
            + self.digest.user.len()
            + self.digest.pass.len()
            + self.aws_sigv4.text_bytes()
            + rows(&self.params)
            + rows(&self.path_variables)
            + rows(&self.headers)
            + body
    }
}

/// Undo checkpoints a tab keeps, and the bytes they may hold together: one
/// taken before an import carries the whole body, files included.
pub(super) const UNDO_ENTRIES: usize = 200;

pub(super) const UNDO_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone)]
pub(super) struct BodySnapshot {
    pub(super) body_type: BodyType,
    pub(super) text: String,
    pub(super) graphql_variables: String,
    pub(super) form_fields: Vec<FormField>,
    pub(super) binary_file: BinaryFile,
}

impl RequestTabState {
    /// Capture the text-editable fields for the undo history.
    pub(crate) fn edit_snapshot(&self) -> EditSnapshot {
        EditSnapshot {
            url: self.url.clone(),
            method: self.method.clone(),
            params: self.params.clone(),
            path_variables: self.path_variables.clone(),
            headers: self.headers.clone(),
            auth_type: self.auth_type.clone(),
            bearer_token: self.bearer_token.clone(),
            basic_user: self.basic_user.clone(),
            basic_pass: self.basic_pass.clone(),
            api_key_name: self.api_key_name.clone(),
            api_key_value: self.api_key_value.clone(),
            api_key_location: self.api_key_location,
            cookie_string: self.cookie_string.clone(),
            jwt_secret: self.jwt_secret.clone(),
            jwt_subject: self.jwt_subject.clone(),
            jwt_algo: self.jwt_algo.clone(),
            oauth2: self.oauth2.clone(),
            digest: self.digest.clone(),
            aws_sigv4: self.aws_sigv4.clone(),
            body: None,
        }
    }

    /// Restore a checkpoint and return one of the state it replaced, for the
    /// opposite stack. The body is swapped only if the checkpoint kept it.
    pub(crate) fn restore_edit(&mut self, s: EditSnapshot) -> EditSnapshot {
        use std::mem::replace;
        let body = s.body.map(|body| Box::new(self.swap_body(*body)));
        let replaced = EditSnapshot {
            url: replace(&mut self.url, s.url),
            method: replace(&mut self.method, s.method),
            params: replace(&mut self.params, s.params),
            path_variables: replace(&mut self.path_variables, s.path_variables),
            headers: replace(&mut self.headers, s.headers),
            auth_type: replace(&mut self.auth_type, s.auth_type),
            bearer_token: replace(&mut self.bearer_token, s.bearer_token),
            basic_user: replace(&mut self.basic_user, s.basic_user),
            basic_pass: replace(&mut self.basic_pass, s.basic_pass),
            api_key_name: replace(&mut self.api_key_name, s.api_key_name),
            api_key_value: replace(&mut self.api_key_value, s.api_key_value),
            api_key_location: replace(&mut self.api_key_location, s.api_key_location),
            cookie_string: replace(&mut self.cookie_string, s.cookie_string),
            jwt_secret: replace(&mut self.jwt_secret, s.jwt_secret),
            jwt_subject: replace(&mut self.jwt_subject, s.jwt_subject),
            jwt_algo: replace(&mut self.jwt_algo, s.jwt_algo),
            oauth2: replace(&mut self.oauth2, s.oauth2),
            digest: replace(&mut self.digest, s.digest),
            aws_sigv4: replace(&mut self.aws_sigv4, s.aws_sigv4),
            body,
        };
        self.url_editor = text_editor::Content::with_text(&self.url);
        replaced
    }

    fn swap_body(&mut self, body: BodySnapshot) -> BodySnapshot {
        // A format of the body being swapped out must not land on this one.
        self.jobs.cancel(JobKind::Format);
        let replaced = BodySnapshot {
            body_type: std::mem::replace(&mut self.body_type, body.body_type),
            text: self.body_editor.content(),
            graphql_variables: self.graphql_variables_editor.content(),
            form_fields: std::mem::replace(&mut self.form_fields, body.form_fields),
            binary_file: std::mem::replace(&mut self.binary_file, body.binary_file),
        };
        self.reset_body_editor(&body.text);
        self.graphql_variables_editor = make_code_editor(&body.graphql_variables, "json");
        self.form_viewers.clear();
        replaced
    }

    /// Push the current state onto the undo stack (capped) and clear the redo stack.
    pub(crate) fn push_undo(&mut self) {
        self.push_checkpoint(self.edit_snapshot());
    }

    /// [`Self::push_undo`] for an edit that replaces the whole body, so
    /// undoing it brings the old body back too.
    pub(crate) fn push_body_undo(&mut self) {
        let mut checkpoint = self.edit_snapshot();
        checkpoint.body = Some(Box::new(BodySnapshot {
            body_type: self.body_type.clone(),
            text: self.body_editor.content(),
            graphql_variables: self.graphql_variables_editor.content(),
            form_fields: self.form_fields.clone(),
            binary_file: self.binary_file.clone(),
        }));
        self.push_checkpoint(checkpoint);
    }

    /// Pushes `checkpoint`, dropping the oldest ones past the entry and byte
    /// budgets. The newest is always kept, however large.
    fn push_checkpoint(&mut self, checkpoint: EditSnapshot) {
        self.undo.push(checkpoint);
        let mut held: usize = self.undo.iter().map(EditSnapshot::bytes).sum();
        let mut dropped = 0;
        while self.undo.len() - dropped > 1
            && (self.undo.len() - dropped > UNDO_ENTRIES || held > UNDO_BYTES)
        {
            held -= self.undo[dropped].bytes();
            dropped += 1;
        }
        self.undo.drain(..dropped);
        self.redo.clear();
    }
}
