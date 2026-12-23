use iced::{
    Background, Color, Element, Length,
    widget::{Text, column, container, row, text},
};

use crate::{
    message::Message,
    state::tabs::RequestTabState,
    ui::{
        theme::{MONO, Palette},
        widgets::kv_table,
    },
};

pub(crate) fn view(tab: &RequestTabState) -> Element<'_, Message> {
    let Some(resp) = &tab.response else {
        return kv_table::empty_state("No response yet. Send the request to see its cookies.");
    };

    let cookies = set_cookies(&resp.headers);

    if cookies.is_empty() {
        return kv_table::empty_state("This response set no cookies.");
    }

    let heading = |label: &'static str| text(label).size(10).color(Palette::text_subtle());
    let mut col = column![table_row(
        [heading("#"), heading("Name"), heading("Value")],
        3.0,
        0.0,
        Some(Palette::surface_high()),
    )];
    for (i, (name, value)) in cookies.iter().enumerate() {
        col = col.push(table_row(
            [
                text((i + 1).to_string())
                    .size(10)
                    .color(Palette::text_subtle()),
                text(name.to_string()).size(11).color(Palette::accent()),
                text(value.to_string()).size(11).color(Palette::text()),
            ],
            2.0,
            1.0,
            (i % 2 == 0).then(Palette::row_odd),
        ));
    }

    crate::ui::components::scroll::vertical(crate::ui::theme::Palette::tokens(), col)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn table_row(
    [number, name, value]: [Text<'static>; 3],
    cell_padding: f32,
    row_padding: f32,
    fill: Option<Color>,
) -> Element<'static, Message> {
    let cell = |content: Text<'static>, width: Length| {
        container(content.font(MONO))
            .width(width)
            .padding([cell_padding, 4.0])
    };
    container(
        row![
            cell(number, 32.into()),
            cell(name, 180.into()),
            cell(value, Length::Fill),
        ]
        .align_y(iced::Alignment::Center),
    )
    .style(move |_| iced::widget::container::Style {
        background: fill.map(Background::Color),
        ..Default::default()
    })
    .padding([row_padding, 4.0])
    .width(Length::Fill)
    .into()
}

/// Name and value of every cookie a response sets. Repeated `Set-Cookie`
/// headers arrive joined by newlines in one header entry.
fn set_cookies(headers: &std::collections::HashMap<String, String>) -> Vec<(&str, &str)> {
    headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
        .flat_map(|(_, v)| v.lines())
        .filter_map(|line| {
            // "name=value" comes first; `Path=…`, `HttpOnly` etc. follow `;`.
            let pair = line.split(';').next()?.trim();
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (!name.trim().is_empty()).then(|| (name.trim(), value.trim()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_set_cookie_header_is_listed() {
        let headers = std::collections::HashMap::from([(
            "set-cookie".to_owned(),
            "sid=abc; Path=/; HttpOnly\ntheme=dark\nempty=".to_owned(),
        )]);
        assert_eq!(
            set_cookies(&headers),
            [("sid", "abc"), ("theme", "dark"), ("empty", "")]
        );
    }
}
