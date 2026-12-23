//! The list of names that fit where the query is being typed.

use iced::widget::{Space, button, column, container, row, text};
use iced::{Alignment, Background, Border, Element, Length, keyboard};

use crate::app::update::graphql::asks_for_suggestions;
use crate::message::{GraphqlMsg, Message};
use crate::state::graphql::Suggestions;
use crate::ui::components::menu;
use crate::ui::theme::{
    LINE_SM, MONO, RADIUS_SM, ROW_HEIGHT, SPACE_MD, SPACE_XS, TEXT_CAPTION, TEXT_SM, Tokens, line,
};

const WIDTH: f32 = 360.0;
const SHOWN: usize = 8;
const MAX_DESCRIPTION: usize = 160;

pub(super) fn view<'a>(suggestions: &'a Suggestions, t: &'a Tokens) -> Element<'a, Message> {
    let items = &suggestions.list.items;
    let selected = suggestions.selected.min(items.len().saturating_sub(1));
    let first = (selected + 1).saturating_sub(SHOWN);
    let rows = items
        .iter()
        .enumerate()
        .skip(first)
        .take(SHOWN)
        .map(|(index, item)| {
            let name_color = if item.is_deprecated {
                t.on_raised.text_muted
            } else {
                t.text
            };
            let content = row![
                text(&item.label)
                    .font(MONO)
                    .size(TEXT_SM)
                    .color(name_color)
                    .wrapping(text::Wrapping::None),
                Space::new().width(Length::Fill),
                text(&item.detail)
                    .font(MONO)
                    .size(TEXT_CAPTION)
                    .color(t.on_raised.text_muted)
                    .wrapping(text::Wrapping::None),
            ]
            .spacing(SPACE_MD)
            .align_y(Alignment::Center);
            button(container(content).center_y(Length::Fill).clip(true))
                .on_press(Message::Graphql(GraphqlMsg::SuggestionChosen(Some(index))))
                .width(Length::Fill)
                .height(ROW_HEIGHT)
                .padding([0.0, SPACE_MD])
                .style(move |_, status| row_style(t, status, index == selected))
                .into()
        });
    let about = items.get(selected).and_then(about);
    let about = about.map(|words| {
        container(
            text(words)
                .size(TEXT_CAPTION)
                .line_height(line(LINE_SM))
                .color(t.on_raised.text_muted),
        )
        .padding([SPACE_XS, SPACE_MD])
    });
    let count = (items.len() > SHOWN).then(|| {
        container(
            text(format!("{} of {}", selected + 1, items.len()))
                .size(TEXT_CAPTION)
                .color(t.on_raised.text_muted),
        )
        .padding([0.0, SPACE_MD])
        .align_right(Length::Fill)
    });
    container(column(rows).push(about).push(count))
        .padding(SPACE_XS)
        .width(WIDTH)
        .style(move |_| menu::panel_style(t))
        .into()
}

fn about(item: &loom_graphql::Completion) -> Option<String> {
    let first = item
        .description
        .lines()
        .find(|line| !line.trim().is_empty());
    let deprecated = item.is_deprecated.then_some("Deprecated.");
    let words = [deprecated, first].into_iter().flatten();
    let words = words.collect::<Vec<_>>().join(" ");
    (!words.is_empty()).then(|| words.chars().take(MAX_DESCRIPTION).collect())
}

fn row_style(t: &Tokens, status: button::Status, is_selected: bool) -> button::Style {
    let is_hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: (is_selected || is_hovered).then_some(Background::Color(if is_selected {
            t.accent_soft
        } else {
            t.on_raised.hover
        })),
        text_color: t.text,
        border: Border {
            radius: RADIUS_SM.into(),
            ..Border::default()
        },
        ..button::Style::default()
    }
}

pub(super) fn keys(
    key: &keyboard::Key,
    modifiers: keyboard::Modifiers,
    is_open: bool,
) -> Option<Message> {
    use iced::keyboard::{Key, key::Named};
    if let Some(asked) = asks_for_suggestions(key, modifiers) {
        return Some(asked);
    }
    if !is_open || !modifiers.is_empty() {
        return None;
    }
    let msg = match key {
        Key::Named(Named::ArrowDown) => GraphqlMsg::SuggestionMoved(1),
        Key::Named(Named::ArrowUp) => GraphqlMsg::SuggestionMoved(-1),
        Key::Named(Named::Enter | Named::Tab) => GraphqlMsg::SuggestionChosen(None),
        Key::Named(Named::Escape) => GraphqlMsg::SuggestionsDismissed,
        _ => return None,
    };
    Some(Message::Graphql(msg))
}
