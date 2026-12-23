use iced::widget::{Space, column, container};
use iced::{Element, Length};

use super::{Dialog, MEDIUM, cancel, confirm, danger, paragraph, title};
use crate::app::AppState;
use crate::message::{ImportMsg, Message};
use crate::ui::components::scroll;
use crate::ui::theme::{SPACE_MD, SPACE_XL};

const MAX_LIST_HEIGHT: f32 = 320.0;

pub(in crate::ui::layout) fn held_export_dialog(state: &AppState) -> Element<'_, Message> {
    let t = state.tokens();
    let Some(held) = &state.pending_export else {
        return Space::new().into();
    };
    let cancelled = Message::Import(ImportMsg::HeldExportCancelled);
    let heading = if held.secrets.is_empty() {
        "This file can't hold everything"
    } else {
        "This export still contains secrets"
    };
    let secrets = (!held.secrets.is_empty()).then(|| {
        paragraph(
            t,
            format!(
                "{} holds the value of {}, for example in a URL, a param or a body. Replace it there with a {{{{variable}}}} to keep it out of the file.",
                held.file_name,
                held.secrets.join(", ")
            ),
        )
    });
    let lost = (!held.lost.is_empty()).then(|| {
        let lines = held.lost.iter().map(|lost| paragraph(t, lost));
        scroll::vertical(
            t,
            column![paragraph(t, "Left out or changed:")]
                .extend(lines)
                .spacing(SPACE_MD)
                .width(Length::Fill),
        )
    });
    Dialog {
        width: MEDIUM,
        title: title(t, heading),
        subtitle: None,
        body: container(column![].push(secrets).push(lost).spacing(SPACE_XL))
            .max_height(MAX_LIST_HEIGHT)
            .into(),
        footer: vec![
            cancel(t, "Cancel", cancelled.clone()),
            if held.secrets.is_empty() {
                confirm(t, "Export", Message::Import(ImportMsg::HeldExportConfirmed))
            } else {
                danger(
                    t,
                    "Export anyway",
                    Message::Import(ImportMsg::HeldExportConfirmed),
                )
            },
        ],
        dismiss: cancelled,
    }
    .view(t)
}
