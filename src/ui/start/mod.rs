use std::sync::LazyLock;

use iced::widget::{column, container, row, text};
use iced::{Alignment, Background, Border, Element, Length, Padding};

use crate::message::{ImportMsg, Message, RequestMsg};
use crate::ui::brand;
use crate::ui::components::kbd::{KeyCap, kbd};
use crate::ui::components::{Surface, scroll, tooltip::shortcut};
use crate::ui::icons;
use crate::ui::theme::{
    ICON_LG, LINE_MD, LINE_SM, RADIUS_LG, SPACE_2XL, SPACE_LG, SPACE_MD, SPACE_XL, SPACE_XS,
    TEXT_MD, TEXT_SM, Tokens, UI_FONT_MEDIUM, UI_FONT_SEMIBOLD, line,
};
use crate::ui::widgets::key_target::key_target;

mod warp;

const WIDTH: f32 = 640.0;
const LOGO: f32 = 56.0;
const TITLE: f32 = 26.0;
const TITLE_LINE: f32 = 32.0;
const ACTION: f32 = 60.0;
const OPTICAL_LIFT: f32 = 48.0;

static KEYS: LazyLock<[String; 2]> = LazyLock::new(|| [shortcut("I"), shortcut("K")]);

pub(crate) fn view<'a>(t: &'a Tokens, url_field: Element<'a, Message>) -> Element<'a, Message> {
    let head = column![
        brand::logo(LOGO),
        column![
            text("Send your first request")
                .size(TITLE)
                .line_height(line(TITLE_LINE))
                .font(UI_FONT_SEMIBOLD)
                .color(t.text),
            text("Everything stays on this machine. No account, no telemetry.")
                .size(TEXT_MD)
                .line_height(line(LINE_MD))
                .color(t.text_muted),
        ]
        .spacing(SPACE_XS),
    ]
    .spacing(SPACE_XL);
    let imports = row![
        action(
            t,
            icons::file_input(),
            "Import a collection",
            "From Postman, Insomnia, Bruno or OpenAPI",
            None,
            Message::Import(ImportMsg::ImportCollectionFile),
        ),
        action(
            t,
            icons::curl(),
            "Import cURL",
            "Paste a cURL or HTTPie command",
            Some(&KEYS[0]),
            Message::Request(RequestMsg::ImportFromClipboard),
        ),
    ]
    .spacing(SPACE_LG);
    let palette = row![
        kbd(t, KeyCap::Text(&KEYS[1]), Surface::Canvas),
        text("searches requests and runs any command")
            .size(TEXT_SM)
            .color(t.text_muted),
    ]
    .spacing(SPACE_MD)
    .align_y(Alignment::Center);
    let content = column![head, column![warp::warp(t), url_field], imports, palette]
        .spacing(SPACE_2XL)
        .max_width(WIDTH);
    let page = container(content).center_x(Length::Fill).padding(Padding {
        top: SPACE_2XL,
        right: SPACE_2XL,
        bottom: SPACE_2XL + OPTICAL_LIFT,
        left: SPACE_2XL,
    });
    container(scroll::vertical(t, page))
        .center_y(Length::Fill)
        .into()
}

fn action<'a>(
    t: &'a Tokens,
    icon: iced::widget::Text<'a>,
    title: &'static str,
    detail: &'static str,
    keys: Option<&'static str>,
    on_press: Message,
) -> Element<'a, Message> {
    let words = column![
        text(title)
            .size(TEXT_MD)
            .line_height(line(LINE_MD))
            .font(UI_FONT_MEDIUM)
            .color(t.text),
        text(detail)
            .size(TEXT_SM)
            .line_height(line(LINE_SM))
            .color(t.text_muted),
    ]
    .width(Length::Fill);
    let content = row![icon.size(ICON_LG).color(t.accent_text), words]
        .push(keys.map(|keys| kbd(t, KeyCap::Text(keys), Surface::Canvas)))
        .spacing(SPACE_LG)
        .align_y(Alignment::Center);
    let button = iced::widget::button(container(content).center_y(Length::Fill))
        .on_press(on_press.clone())
        .width(Length::Fill)
        .height(ACTION)
        .padding([0.0, SPACE_LG])
        .style(move |_, status| action_style(t, status));
    key_target(t, button, Some(on_press), RADIUS_LG)
}

fn action_style(t: &Tokens, status: iced::widget::button::Status) -> iced::widget::button::Style {
    use iced::widget::button::Status;
    let is_hovered = matches!(status, Status::Hovered | Status::Pressed);
    iced::widget::button::Style {
        background: is_hovered.then_some(Background::Color(t.hover)),
        text_color: t.text,
        border: Border {
            color: if is_hovered {
                t.border_strong
            } else {
                t.border
            },
            width: 1.0,
            radius: RADIUS_LG.into(),
        },
        ..Default::default()
    }
}
