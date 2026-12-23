use iced::widget::{Space, button, column, row, text};
use iced::{Alignment, Element, Length};

use crate::message::{Message, SettingsMsg};
use crate::state::about::{AboutPanel, CompanyLink};
use crate::ui::brand;
use crate::ui::components::Surface;
use crate::ui::components::button::{Size, Variant, button_on};
use crate::ui::theme::{
    LINE_SM, MONO, SPACE_2XL, SPACE_LG, SPACE_MD, SPACE_XL, SPACE_XS, TEXT_LG, TEXT_MD, TEXT_SM,
    Tokens, UI_FONT_MEDIUM, line,
};

const LOGO_SIZE: f32 = 48.0;
const THIRD_PARTY_NOTICES: &str = include_str!("../../../THIRD_PARTY_NOTICES.md");

pub(super) fn view<'a>(about: &AboutPanel, t: &'static Tokens) -> Element<'a, Message> {
    if about.licences_shown {
        licences(t)
    } else {
        overview(about, t)
    }
}

fn overview<'a>(about: &AboutPanel, t: &'static Tokens) -> Element<'a, Message> {
    let product = column![
        text(concat!("Loom ", env!("CARGO_PKG_VERSION")))
            .size(TEXT_LG)
            .font(UI_FONT_MEDIUM)
            .color(t.text),
        muted(
            t,
            "A native API client. Everything stays on this machine: no account, no telemetry, no update checks.",
        ),
    ]
    .spacing(SPACE_XS);
    let company = column![
        text("Made by SoftCafe IT Solution Ltd.")
            .size(TEXT_MD)
            .font(UI_FONT_MEDIUM)
            .color(t.text),
        row![link(t, CompanyLink::Website), link(t, CompanyLink::Email)].spacing(SPACE_XL),
    ]
    .spacing(SPACE_XS);
    let mut page = column![
        beside(brand::logo(LOGO_SIZE), product),
        beside(brand::softcafe_logo(LOGO_SIZE), company),
    ]
    .spacing(SPACE_2XL);
    if let Some(link) = about.unopened_link {
        page = page.push(unopened(t, link));
    }
    page.push(super::rule(t)).push(legal(t)).into()
}

fn beside<'a>(
    logo: iced::widget::Image,
    details: iced::widget::Column<'a, Message>,
) -> Element<'a, Message> {
    row![logo, details.width(Length::Fill)]
        .spacing(SPACE_LG)
        .align_y(Alignment::Center)
        .into()
}

fn legal<'a>(t: &'static Tokens) -> Element<'a, Message> {
    let notice = column![
        muted(t, "© 2026 SoftCafe IT Solution Ltd. and contributors"),
        muted(
            t,
            "Free software under the GNU General Public License, version 3 or later. It comes with no warranty.",
        ),
    ]
    .spacing(SPACE_XS)
    .width(Length::Fill);
    row![
        notice,
        panel_button(t, "Open-source licences", SettingsMsg::LicencesToggled),
    ]
    .spacing(SPACE_XL)
    .align_y(Alignment::Center)
    .into()
}

fn unopened<'a>(t: &'static Tokens, link: CompanyLink) -> Element<'a, Message> {
    row![
        text(format!(
            "No program on this computer could open {}.",
            link.address()
        ))
        .size(TEXT_SM)
        .color(t.status.error),
        panel_button(t, "Copy address", SettingsMsg::CompanyLinkCopied(link)),
    ]
    .spacing(SPACE_MD)
    .align_y(Alignment::Center)
    .into()
}

fn licences<'a>(t: &'static Tokens) -> Element<'a, Message> {
    column![
        panel_button(t, "Back to About", SettingsMsg::LicencesToggled),
        Space::new().height(SPACE_XS),
        text(THIRD_PARTY_NOTICES)
            .size(TEXT_SM)
            .line_height(line(LINE_SM))
            .font(MONO)
            .color(t.text),
    ]
    .spacing(SPACE_LG)
    .into()
}

fn panel_button<'a>(
    t: &'static Tokens,
    label: &'static str,
    message: SettingsMsg,
) -> Element<'a, Message> {
    button_on(t, Surface::Raised, label, Variant::Secondary, Size::Regular)
        .on_press(Message::Settings(message))
        .into()
}

fn link<'a>(t: &'static Tokens, link: CompanyLink) -> Element<'a, Message> {
    button(text(link.address()).size(TEXT_SM))
        .padding(0.0)
        .style(move |_, status| button::Style {
            text_color: match status {
                button::Status::Hovered | button::Status::Pressed => t.text,
                button::Status::Active | button::Status::Disabled => t.accent_text,
            },
            ..button::Style::default()
        })
        .on_press(Message::Settings(SettingsMsg::CompanyLinkPressed(link)))
        .into()
}

fn muted<'a>(t: &'static Tokens, content: &'static str) -> iced::widget::Text<'a> {
    text(content).size(TEXT_SM).color(t.on_raised.text_muted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_notices_keep_the_required_copyright_lines() {
        for owner in ["SoftCafe IT Solution Ltd", "LuDog71", "Lucide", "JetBrains"] {
            assert!(THIRD_PARTY_NOTICES.contains(owner), "{owner} is missing");
        }
        assert!(THIRD_PARTY_NOTICES.contains("The above copyright notice and this permission"));
    }
}
