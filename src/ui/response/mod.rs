//! The response pane.

use iced::widget::{Space, column, container, row, text};
use iced::{Alignment, Element, Length};

use crate::message::{Message, RequestMsg, ResponseMsg, ResponseTab};
use crate::state::tabs::RequestTabState;
use crate::ui::components::button::{Size, Variant, button};
use crate::ui::components::icon_button::{IconSize, icon_button};
use crate::ui::icons;
use crate::ui::theme::{RADIUS_SM, SPACE_LG, SPACE_XS, TEXT_CAPTION, Tokens};
use crate::ui::widgets::key_target::key_target;

pub(crate) mod body;
pub(crate) mod cookies;
pub(crate) mod diff;
pub(crate) mod events;
pub(crate) mod header;
pub(crate) mod headers;
pub(in crate::ui) mod sent;
pub(crate) mod states;
pub(crate) mod tabs;
pub(crate) mod tests;

/// The whole pane: response tabs only once there is a response to show.
pub(crate) fn pane<'a>(tab: &'a RequestTabState, t: &'a Tokens) -> Element<'a, Message> {
    if tab.is_loading {
        if let Some(stream) = &tab.stream {
            return events::live(stream, t);
        }
        return states::loading(tab, t);
    }
    if !tab.leak_warning.is_empty() {
        return states::held_back(tab, t);
    }
    if tab.response.is_none() {
        return states::empty(t);
    }
    if let Some(view) = &tab.response_view
        && let Some(failure) = &view.failure
    {
        return states::failed(tab, failure, &view.status, t);
    }
    let bar = tabs::bar(tab, t);
    let bar = match header::trailing(tab, t) {
        Some(header) => bar.trailing(header),
        None => bar,
    };
    let content = match tab.active_response_tab {
        ResponseTab::Body => body::view(tab),
        ResponseTab::Events => match &tab.stream {
            Some(stream) => events::view(stream, t),
            None => body::view(tab),
        },
        ResponseTab::Headers => headers::view(tab),
        ResponseTab::Cookies => column![manage_cookies(t), cookies::view(tab)].into(),
        ResponseTab::Tests => tests::view(tab),
        ResponseTab::Diff => diff::view(tab),
        ResponseTab::Request => sent::view(tab, t),
    };
    let content = crate::ui::widgets::motion::motion(
        content,
        crate::ui::widgets::motion::Entrance::reveal(t.canvas),
        reveal_key(tab),
    );
    let toolbar = (tab.active_response_tab == ResponseTab::Body)
        .then(|| header::toolbar(tab, t))
        .flatten();
    column![bar]
        .push(toolbar)
        .push(unresolved_notice(tab, t))
        .push(cut_notice(tab, t))
        .push(content)
        .into()
}

fn reveal_key(tab: &RequestTabState) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::mem::discriminant(&tab.active_response_tab).hash(&mut hasher);
    if let Some(resp) = &tab.response {
        (resp.status, resp.duration_ms, resp.body_size).hash(&mut hasher);
    }
    hasher.finish()
}

/// The way from one response's cookies to every cookie the app keeps.
fn manage_cookies<'a>(t: &'a Tokens) -> Element<'a, Message> {
    let open = crate::ui::components::button::button(
        t,
        "Manage cookies…",
        crate::ui::components::button::Variant::Ghost,
        crate::ui::components::button::Size::Compact,
    )
    .on_press(Message::Cookies(crate::message::CookiesMsg::Opened));
    iced::widget::container(open)
        .padding([crate::ui::theme::SPACE_XS, crate::ui::theme::SPACE_MD])
        .into()
}

/// Shown for a response past the size Loom keeps: how to get all of it.
fn cut_notice<'a>(tab: &'a RequestTabState, t: &'a Tokens) -> Option<Element<'a, Message>> {
    let response = tab.response.as_ref().filter(|r| r.body_stored)?;
    if tab.active_response_tab != ResponseTab::Body || !tab.effective_protocol().is_http() {
        return None;
    }
    let kept = if response.is_binary {
        "Loom doesn't keep a binary response this large.".to_owned()
    } else {
        format!(
            "This is the first {} of the response.",
            loom_core::text::human_size(response.body.len())
        )
    };
    let message = Message::Response(ResponseMsg::SaveWhole);
    let save = button(t, "Send again and save…", Variant::Secondary, Size::Compact)
        .on_press(message.clone());
    Some(
        container(
            row![
                text(kept).size(TEXT_CAPTION).color(t.text_muted),
                Space::new().width(Length::Fill),
                key_target(t, save, Some(message), RADIUS_SM),
            ]
            .align_y(Alignment::Center),
        )
        .padding([SPACE_XS, SPACE_LG])
        .width(Length::Fill)
        .into(),
    )
}

fn unresolved_notice<'a>(tab: &'a RequestTabState, t: &'a Tokens) -> Option<Element<'a, Message>> {
    if tab.sent_unresolved.is_empty() {
        return None;
    }
    let listed = tab
        .sent_unresolved
        .iter()
        .map(|name| format!("{{{{{name}}}}}"))
        .collect::<Vec<_>>()
        .join(", ");
    let dismiss = icon_button(t, icons::close(), IconSize::Small)
        .on_press(Message::Request(RequestMsg::UnresolvedNoticeDismissed));
    Some(
        container(
            row![
                text(format!("Sent as written, not defined: {listed}"))
                    .size(TEXT_CAPTION)
                    .color(t.status.warning),
                Space::new().width(Length::Fill),
                dismiss,
            ]
            .align_y(Alignment::Center),
        )
        .padding([SPACE_XS, SPACE_LG])
        .width(Length::Fill)
        .into(),
    )
}
