use iced::widget::{Space, column, row};
use iced::{Alignment, Length};

use super::{Form, editor, heading, hint, input, labelled, problem, tick};
use crate::message::{LiveMsg, Message, SocketIoEdit};
use crate::state::tabs::RequestTabState;
use crate::ui::components::button::{Size, Variant, button};
use crate::ui::theme::{SPACE_MD, Tokens};
use crate::ui::widgets::var_suggest::Suggest;

fn send(edit: SocketIoEdit) -> Message {
    Message::Live(LiveMsg::SocketIo(edit))
}

pub(super) fn form<'a>(tab: &'a RequestTabState, suggest: &Suggest, t: &'a Tokens) -> Form<'a> {
    let options = &tab.protocol_options.socket_io;
    let can_emit = tab
        .live
        .session
        .as_ref()
        .is_some_and(|session| session.handle.is_some());
    let emit = button(t, "Emit", Variant::Primary, Size::Compact)
        .on_press_maybe(can_emit.then(|| send(SocketIoEdit::Emitted)));
    let connection = column![
        heading("Connection", t),
        labelled(
            "Namespace",
            suggest.input(
                &options.namespace,
                input(
                    "/",
                    &options.namespace,
                    |typed| send(SocketIoEdit::Namespace(typed)),
                    t
                )
            ),
            t,
        ),
        labelled(
            "Listen to",
            suggest.input(
                &options.listen,
                input(
                    "Every event",
                    &options.listen,
                    |typed| send(SocketIoEdit::Listen(typed)),
                    t,
                )
            ),
            t,
        ),
        hint(
            "Event names, separated by commas. Others are left out of the log.",
            t
        ),
        editor(
            "Auth",
            "{\"token\": \"{{token}}\"}",
            &tab.live.auth,
            |action| send(SocketIoEdit::Auth(action)),
            suggest,
            t,
        ),
    ]
    .spacing(SPACE_MD);
    let compose = column![
        heading("Emit", t),
        labelled(
            "Event",
            suggest.input(
                &options.emit_event,
                input(
                    "message",
                    &options.emit_event,
                    |typed| send(SocketIoEdit::EventName(typed)),
                    t
                )
                .on_submit(send(SocketIoEdit::Emitted))
            ),
            t,
        ),
        editor(
            "Arguments",
            "{\"text\": \"hello\"}",
            &tab.live.args,
            |action| send(SocketIoEdit::Args(action)),
            suggest,
            t,
        ),
        hint(
            "JSON. The items of an array are sent as separate arguments.",
            t
        ),
        row![
            tick(
                "Ask for an acknowledgement",
                tab.live.wants_ack,
                |wants| send(SocketIoEdit::WantsAck(wants)),
                t,
            ),
            Space::new().width(Length::Fill),
            emit,
        ]
        .align_y(Alignment::Center),
    ]
    .push(problem(&tab.live, t))
    .spacing(SPACE_MD);
    Form {
        connection: connection.into(),
        compose: compose.into(),
    }
}
