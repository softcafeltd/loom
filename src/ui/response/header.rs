//! The response's status, time and size at the end of the tab bar, and the
//! row of body actions under it.

use iced::widget::{Text, container, row, text};
use iced::{Alignment, Element};

use crate::domain::response::HttpResponse;
use crate::message::{CompareSource, Message, ResponseMsg};
use crate::state::response_view::ResponseView;
use crate::state::tabs::RequestTabState;
use crate::ui::components::icon_button::IconSize;
use crate::ui::components::tab_bar::{Tab, TabBar};
use crate::ui::components::tooltip::shortcut;
use crate::ui::components::{icon_button, status_dot, tooltip};
use crate::ui::icons;
use crate::ui::theme::{RADIUS_SM, SPACE_LG, SPACE_XS, TEXT_SM, Tokens};
use crate::ui::widgets::key_target::key_target;

const HEADER_ID: &str = "response-header";
const ACTIONS_ID: &str = "response-actions";

/// `None` until there is a response to describe.
pub(crate) fn trailing<'a>(
    tab: &'a RequestTabState,
    t: &'a Tokens,
) -> Option<Element<'a, Message>> {
    let resp = tab.response.as_ref().filter(|r| r.error.is_none())?;
    let view = tab.response_view.as_ref()?;
    Some(
        container(
            row![
                status_dot::status_text(t, view.status.as_str(), t.status_color(resp.status)),
                meta(view, t),
            ]
            .spacing(SPACE_LG)
            .align_y(Alignment::Center),
        )
        .id(HEADER_ID)
        .into(),
    )
}

pub(crate) fn toolbar<'a>(tab: &'a RequestTabState, t: &'a Tokens) -> Option<Element<'a, Message>> {
    let resp = tab.response.as_ref().filter(|r| r.error.is_none())?;
    let is_filterable = tab.filter_unavailable().is_none();
    let has_previous = tab.previous_response.is_some();
    let bar = TabBar::new(t)
        .tab(Tab::caption(body_kind(resp)))
        .trailing(container(actions(resp, is_filterable, has_previous, t)).id(ACTIONS_ID));
    Some(bar.into())
}

fn body_kind(resp: &HttpResponse) -> &str {
    let content_type = resp
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .map_or("", |(_, value)| {
            value.split(';').next().unwrap_or("").trim()
        });
    let is = |kind: &str| content_type.to_ascii_lowercase().contains(kind);
    if is("json") {
        "JSON"
    } else if is("html") {
        "HTML"
    } else if is("xml") {
        "XML"
    } else if is("javascript") {
        "JavaScript"
    } else if content_type.is_empty() {
        if resp.is_binary { "Binary" } else { "Text" }
    } else {
        content_type
    }
}

/// "2 ms  1.4 KB  2 redirects", muted. Only the size and the redirects
/// have more to say on hover.
fn meta<'a>(view: &'a ResponseView, t: &'a Tokens) -> Element<'a, Message> {
    fn muted<'a>(s: &'a str, t: &Tokens) -> Text<'a> {
        text(s).size(TEXT_SM).color(t.text_muted)
    }
    let with_tip = |item: Text<'a>, tip: Option<&'a str>| -> Element<'a, Message> {
        match tip {
            Some(tip) => tooltip(t, item, tip, None),
            None => item.into(),
        }
    };
    let mut line = row![with_tip(
        muted(&view.elapsed, t),
        view.elapsed_tip.as_deref()
    )]
    .spacing(SPACE_LG)
    .align_y(Alignment::Center);
    if let Some(size) = &view.size {
        line = line.push(with_tip(muted(size, t), view.size_tip.as_deref()));
    }
    if let Some(redirects) = &view.redirects {
        line = line.push(with_tip(muted(&redirects.label, t), Some(&redirects.hops)));
    }
    line.into()
}

fn actions<'a>(
    resp: &HttpResponse,
    filterable: bool,
    has_previous: bool,
    t: &'a Tokens,
) -> Element<'a, Message> {
    let action = |icon, msg: Option<ResponseMsg>, label: &'static str, keys: Option<String>| {
        let msg = msg.map(Message::Response);
        let button = icon_button(t, icon, IconSize::Small).on_press_maybe(msg.clone());
        tooltip(t, key_target(t, button, msg, RADIUS_SM), label, keys)
    };
    let savable = !resp.body_stored || resp.binary_data.is_some();
    let complete = !resp.is_binary && !resp.body_stored;
    row![
        action(
            icons::search(),
            Some(ResponseMsg::SearchOpen),
            "Search",
            Some(shortcut("F"))
        ),
        action(
            icons::braces(),
            filterable.then_some(ResponseMsg::FilterOpen),
            if filterable {
                "Filter with JSONPath"
            } else {
                "Only a complete JSON response can be filtered"
            },
            filterable.then(|| shortcut("J")),
        ),
        action(
            icons::file_plus(),
            complete.then_some(ResponseMsg::SaveExample),
            if complete {
                "Save as example"
            } else {
                "Only a complete text response can be saved as an example"
            },
            None,
        ),
        action(
            icons::columns(),
            (complete && has_previous)
                .then_some(ResponseMsg::CompareStart(CompareSource::Previous)),
            if has_previous {
                "Compare with the previous response"
            } else {
                "No earlier response to compare with"
            },
            None,
        ),
        action(
            icons::import(),
            savable.then_some(ResponseMsg::SaveBody),
            "Save to file",
            None
        ),
        action(
            icons::copy(),
            (!resp.is_binary).then_some(ResponseMsg::CopyBody),
            "Copy body",
            None
        ),
    ]
    .spacing(SPACE_XS)
    .into()
}

#[cfg(test)]
mod tests {
    use iced::{Event, Point, mouse};

    use super::*;
    use crate::app::AppState;
    use crate::message::{RequestMsg, RequestTab};
    use crate::test_support::TempDir;
    use crate::test_window::TestWindow;
    use crate::ui::theme::{HAIRLINE, REQUEST_PANE, TAB_BAR_HEIGHT};

    fn answered(name: &str, request_width: f32) -> (AppState, TempDir) {
        let dir = TempDir::new(name);
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state.horizontal_layout = true;
        state.window_prefs.request_width = Some(request_width);
        let tab = state.tabs.active_tab_mut();
        tab.revealed = true;
        tab.set_response(
            HttpResponse {
                status: 200,
                status_text: "OK".into(),
                body: "{}".into(),
                body_size: 2,
                duration_ms: 1234,
                ..HttpResponse::default()
            },
            30_000,
        );
        (state, dir)
    }

    fn click(state: &AppState, at: Point) -> Vec<Message> {
        let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        TestWindow::new().input(state, at, &[press, release])
    }

    fn right_end(window: &mut TestWindow, state: &AppState, id: &'static str) -> Point {
        let bounds = window.bounds_of(state, id).unwrap();
        Point::new(bounds.x + bounds.width - 10.0, bounds.center_y())
    }

    #[test]
    fn the_status_and_the_actions_show_whole_beside_or_below_the_tabs() {
        for width in [300.0, 520.0, 740.0] {
            let (state, _dir) = answered("response-bar", width);
            let mut window = TestWindow::new();
            window.save(&state, &format!("bars_{width}"));
            let header = window.bounds_of(&state, HEADER_ID).unwrap();
            let actions = window.bounds_of(&state, ACTIONS_ID).unwrap();
            assert!(header.x + header.width <= 1280.0, "{width}: {header:?}");
            assert!(header.height <= TAB_BAR_HEIGHT, "{width}: {header:?}");
            assert!(actions.x + actions.width <= 1280.0, "{width}: {actions:?}");
            assert!(actions.y >= header.y + header.height, "{width}");
            let copy = right_end(&mut window, &state, ACTIONS_ID);
            assert!(
                click(&state, copy)
                    .iter()
                    .any(|m| matches!(m, Message::Response(ResponseMsg::CopyBody))),
                "{width}"
            );
        }
    }

    #[test]
    fn a_default_pane_shows_the_last_request_tab_and_bulk_edit() {
        let (state, _dir) = answered("request-bar", REQUEST_PANE.width);
        let pane_end = state.sidebar_width + HAIRLINE + REQUEST_PANE.width;
        let bar_middle = 145.0;
        let last_tab = (1..12u8)
            .flat_map(|step| {
                click(
                    &state,
                    Point::new(pane_end - 10.0 * f32::from(step), bar_middle),
                )
            })
            .find_map(|m| match m {
                Message::Request(RequestMsg::TabSelected(tab)) => Some(tab),
                _ => None,
            });
        assert_eq!(last_tab, Some(RequestTab::Settings));
        let below = bar_middle + TAB_BAR_HEIGHT;
        let bulk = click(&state, Point::new(pane_end - 30.0, below));
        assert!(
            bulk.iter()
                .any(|m| matches!(m, Message::Request(RequestMsg::ParamsBulkToggle))),
            "{bulk:?}"
        );
    }

    #[test]
    fn the_body_kind_is_named_from_the_content_type() {
        let of = |content_type: &str| {
            let mut resp = HttpResponse::default();
            resp.headers
                .insert("Content-Type".into(), content_type.into());
            body_kind(&resp).to_owned()
        };
        assert_eq!(of("application/problem+json; charset=utf-8"), "JSON");
        assert_eq!(of("text/html"), "HTML");
        assert_eq!(of("image/png"), "image/png");
        assert_eq!(body_kind(&HttpResponse::default()), "Text");
    }
}
