use crate::app::AppState;
use crate::consts::IMPORT_FILE_LIMIT;
use crate::message::{AppMsg, Message, PickedFile, RequestMsg};
use base64::Engine as _;
use iced::Task;
use loom_core::text::human_size;
use std::path::{Path, PathBuf};

/// Asks for a file. Rows and tabs may change before the user picks, so the
/// result is addressed by ids, not by position.
pub(super) fn pick_upload(tab_id: String, field_id: String) -> Task<Message> {
    Task::perform(
        async move {
            let file = rfd::AsyncFileDialog::new()
                .set_title("Select file")
                .pick_file()
                .await?;
            Some(read_upload(file.path()).await)
        },
        move |picked| match picked {
            Some(file) => Message::Request(RequestMsg::FormFieldFilePicked {
                tab_id,
                field_id,
                pasted_path: None,
                file,
            }),
            None => Message::App(AppMsg::Noop),
        },
    )
}

/// Read a file for upload. Uploads live in the request itself (and so in
/// autosave and history), so oversized files are refused before being read.
pub(super) async fn read_upload(path: &Path) -> Result<PickedFile, String> {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let bytes = crate::services::files::read_capped(path, IMPORT_FILE_LIMIT)
        .await
        .map_err(|e| e.describe(&name, IMPORT_FILE_LIMIT))?;
    Ok(PickedFile {
        name,
        base64: base64::engine::general_purpose::STANDARD.encode(bytes),
    })
}

/// One read per file a command attaches, each landing through
/// `FormFieldFilePicked`.
pub(super) fn read_uploads(tab_id: &str, uploads: Vec<PendingUpload>) -> Task<Message> {
    Task::batch(uploads.into_iter().map(
        |PendingUpload {
             field_id,
             written,
             path,
         }| {
            let tab_id = tab_id.to_owned();
            Task::perform(async move { read_upload(&path).await }, move |file| {
                Message::Request(RequestMsg::FormFieldFilePicked {
                    tab_id,
                    field_id,
                    pasted_path: Some(written),
                    file,
                })
            })
        },
    ))
}

/// Land a file read for form field `field_id`. A file a pasted command named
/// is announced with its size, so a snippet can't attach one unnoticed.
pub(super) fn attach_upload(
    state: &mut AppState,
    tab_id: &str,
    field_id: &str,
    pasted_path: Option<String>,
    file: Result<PickedFile, String>,
) {
    let Some(tab) = state.tabs.get_mut(tab_id) else {
        return;
    };
    let (owner, file_name, file_data, mime_type) = if field_id == BINARY_BODY_FIELD {
        let body = &mut tab.binary_file;
        (
            "Body".to_owned(),
            &mut body.file_name,
            &mut body.file_data,
            &mut body.mime_type,
        )
    } else {
        let Some(field) = tab.form_fields.iter_mut().find(|f| f.id == field_id) else {
            return;
        };
        (
            format!("Field {}", field.key),
            &mut field.file_name,
            &mut field.file_data,
            &mut field.mime_type,
        )
    };
    let note = match (file, pasted_path) {
        (Ok(file), None) => {
            *mime_type = loom_core::mime::guess_mime(&file.name);
            *file_name = Some(file.name);
            *file_data = Some(file.base64);
            tab.modified = true;
            return;
        }
        (Err(reason), None) => {
            state.status_message = Some(reason);
            return;
        }
        (Ok(file), Some(path)) => {
            let note = format!("Attached {path} ({}).", human_size(file.size()));
            *file_data = Some(file.base64);
            tab.modified = true;
            note
        }
        (Err(reason), Some(_)) => format!("{owner}: {reason}. Pick the file again."),
    };
    // A command's files land one by one after its import status: add to it.
    state.status_message = Some(match state.status_message.take() {
        Some(status) => format!("{status} {note}"),
        None => note,
    });
}

/// Upload target id for the binary body; form field ids are UUIDs, so it
/// never names a form row.
pub(super) const BINARY_BODY_FIELD: &str = "binary-body";

/// A file a `-F field=@path` attaches, read after the command is applied.
pub(super) struct PendingUpload {
    pub(super) field_id: String,
    /// The path as the command wrote it.
    pub(super) written: String,
    pub(super) path: PathBuf,
}
