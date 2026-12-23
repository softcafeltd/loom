use iced::Element;
use iced::widget::{Space, column};

use super::{Dialog, NARROW, cancel, danger, paragraph, title};
use crate::app::AppState;
use crate::message::{Message, ProtectionMsg};
use crate::state::protection::{SNOOZE_MINUTES, SendPurpose};
use crate::ui::components::protection::confirmation_checkbox;
use crate::ui::theme::SPACE_XL;

pub(in crate::ui::layout) fn protected_send_dialog(state: &AppState) -> Element<'_, Message> {
    let t = state.tokens();
    let Some(pending) = &state.protection.pending else {
        return Space::new().into();
    };
    let msg = Message::Protection;
    let (asked, reason, confirm) = match pending.purpose {
        SendPurpose::Request => (
            format!("Send {} to {}?", pending.method, pending.env_name),
            "This environment is protected, and the request can change its data.",
            "Send",
        ),
        SendPurpose::Schema => (
            format!("Fetch the schema from {}?", pending.env_name),
            "This environment is protected. The schema is asked for with a POST that only reads, \
             after the request's pre-request scripts.",
            "Fetch",
        ),
    };
    Dialog {
        width: NARROW,
        title: title(t, asked),
        subtitle: None,
        body: column![
            paragraph(t, reason),
            confirmation_checkbox(
                t,
                format!("Don't ask for {SNOOZE_MINUTES} minutes"),
                pending.snooze,
                msg(ProtectionMsg::SnoozeToggled),
            ),
        ]
        .spacing(SPACE_XL)
        .into(),
        footer: vec![
            cancel(t, "Cancel", msg(ProtectionMsg::Cancelled)),
            danger(t, confirm, msg(ProtectionMsg::Confirmed)),
        ],
        dismiss: msg(ProtectionMsg::Cancelled),
    }
    .view(t)
}
