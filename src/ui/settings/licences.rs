use std::sync::LazyLock;

use iced::widget::{Space, button, column, container, row, text};
use iced::{Alignment, Element, Length};

use crate::message::{Message, SettingsMsg};
use crate::state::about::AboutPanel;
use crate::ui::components::button::{Size, Variant, button_on};
use crate::ui::components::{Surface, icon_button};
use crate::ui::theme::{
    LINE_SM, MONO, ROW_HEIGHT, SPACE_LG, SPACE_MD, SPACE_XL, SPACE_XS, TEXT_CAPTION, TEXT_MD,
    TEXT_SM, Tokens, UI_FONT_MEDIUM, line,
};

const THIRD_PARTY_NOTICES: &str = include_str!("../../../THIRD_PARTY_NOTICES.md");
const RUST_LICENCES: &str = include_str!("../../../RUST_LICENCES.md");

/// One licence text and the libraries that came under it.
struct Licence {
    libraries: &'static str,
    count: usize,
    text: &'static str,
}

static LICENCES: LazyLock<Vec<Licence>> = LazyLock::new(|| {
    std::iter::successors(next_licence(RUST_LICENCES), |(_, rest)| next_licence(rest))
        .map(|(licence, _)| licence)
        .collect()
});

/// The first licence in `file` and what follows it. A text may hold headings
/// and fences of its own, so it ends only at the fence it began with.
fn next_licence(file: &'static str) -> Option<(Licence, &'static str)> {
    let (_, section) = file.split_once("\n## ")?;
    let (libraries, fenced) = section.split_once("\n\n")?;
    let (opening, fenced) = fenced.split_once("text\n")?;
    let (text, rest) = fenced.split_once(&format!("\n{opening}\n"))?;
    let licence = Licence {
        libraries,
        count: libraries.split(", ").count(),
        text,
    };
    Some((licence, rest))
}

pub(super) fn view<'a>(about: &AboutPanel, t: &'static Tokens) -> Element<'a, Message> {
    let opened = about.open_licence.and_then(|index| LICENCES.get(index));
    match opened {
        Some(licence) => one_licence(licence, t),
        None => all_licences(t),
    }
}

fn all_licences<'a>(t: &'static Tokens) -> Element<'a, Message> {
    let rows = LICENCES
        .iter()
        .enumerate()
        .map(|(index, licence)| library_row(index, licence, t));
    column![
        back(t, "Back to About", SettingsMsg::LicencesToggled),
        plain(THIRD_PARTY_NOTICES, t),
        column![
            text("Rust libraries")
                .size(TEXT_MD)
                .font(UI_FONT_MEDIUM)
                .color(t.text),
            text("Each row is one licence text. Open it to read it.")
                .size(TEXT_SM)
                .color(t.on_raised.text_muted),
        ]
        .spacing(SPACE_XS),
        column(rows),
    ]
    .spacing(SPACE_LG)
    .into()
}

fn library_row<'a>(
    index: usize,
    licence: &'static Licence,
    t: &'static Tokens,
) -> Element<'a, Message> {
    let count = match licence.count {
        1 => "1 library".to_owned(),
        count => format!("{count} libraries"),
    };
    let names = container(
        text(licence.libraries)
            .size(TEXT_SM)
            .color(t.text)
            .wrapping(text::Wrapping::None),
    )
    .width(Length::Fill)
    .clip(true);
    let content = row![
        names,
        text(count)
            .size(TEXT_CAPTION)
            .color(t.on_raised.text_muted)
            .wrapping(text::Wrapping::None),
    ]
    .spacing(SPACE_XL)
    .align_y(Alignment::Center);
    button(container(content).center_y(Length::Fill))
        .width(Length::Fill)
        .height(ROW_HEIGHT)
        .padding([0.0, SPACE_MD])
        .style(move |_, status| icon_button::style(t, status, false))
        .on_press(Message::Settings(SettingsMsg::LicenceOpened(index)))
        .into()
}

fn one_licence<'a>(licence: &'static Licence, t: &'static Tokens) -> Element<'a, Message> {
    column![
        back(t, "Back to all licences", SettingsMsg::LicenceClosed),
        text(licence.libraries)
            .size(TEXT_SM)
            .line_height(line(LINE_SM))
            .color(t.text),
        plain(licence.text, t),
        Space::new(),
    ]
    .spacing(SPACE_LG)
    .into()
}

fn plain<'a>(content: &'static str, t: &'static Tokens) -> Element<'a, Message> {
    text(content)
        .size(TEXT_SM)
        .line_height(line(LINE_SM))
        .font(MONO)
        .color(t.text)
        .into()
}

fn back<'a>(t: &'static Tokens, label: &'static str, message: SettingsMsg) -> Element<'a, Message> {
    button_on(t, Surface::Raised, label, Variant::Secondary, Size::Regular)
        .on_press(Message::Settings(message))
        .into()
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

    #[test]
    fn every_rust_library_has_a_licence_text() {
        assert!(LICENCES.len() > 100);
        for licence in LICENCES.iter() {
            assert!(!licence.text.is_empty(), "{}", licence.libraries);
            for library in licence.libraries.split(", ") {
                let (name, version) = library.split_once(' ').unwrap();
                assert!(!name.is_empty(), "{library}");
                assert!(
                    version.starts_with(|c: char| c.is_ascii_digit()),
                    "{library}"
                );
            }
        }
        for library in ["iced 0", "reqwest 0", "rusqlite 0", "libgit2-sys 0"] {
            let is_listed = |licence: &Licence| licence.libraries.contains(library);
            assert!(LICENCES.iter().any(is_listed), "{library} is missing");
        }
    }
}
