use iced::widget::{Space, button, column, container, row, text};
use iced::{Alignment, Background, Border, Element, Length};

use crate::app::AppState;
use crate::message::{CaptureMsg, Message, SettingsMsg, SidebarMsg, SidebarPanel};
use crate::ui::components::tab_bar::{Tab, tab_view};
use crate::ui::components::{hairline, scroll, status_dot};
use crate::ui::icons;
use crate::ui::theme::{
    HAIRLINE, RADIUS_SM, SPACE_LG, SPACE_MD, SPACE_XL, SPACE_XS, TAB_STRIP_HEIGHT, TEXT_CAPTION,
    TEXT_MD, Tokens,
};
use crate::ui::widgets::key_target::key_target;

const TOOL_ROW: f32 = 30.0;
const TOOL_ICON: f32 = 15.0;

const PANELS: [(SidebarPanel, &str); 3] = [
    (SidebarPanel::Collections, "Collections"),
    (SidebarPanel::History, "History"),
    (SidebarPanel::Environments, "Environments"),
];

pub(crate) fn tabs<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    let tabs = PANELS
        .into_iter()
        .fold(row![].spacing(SPACE_XL), |tabs, (panel, label)| {
            let is_active = state.sidebar.panel == panel;
            tabs.push(tab_view(
                t,
                Tab::new(label, Message::Sidebar(SidebarMsg::PanelSelected(panel)))
                    .active(is_active)
                    .size(TEXT_MD),
                TAB_STRIP_HEIGHT - HAIRLINE,
            ))
        });
    column![
        scroll::horizontal(t, container(tabs).padding([0.0, SPACE_LG])),
        hairline(t)
    ]
    .into()
}

pub(crate) fn tools<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    let panel = |panel| Message::Sidebar(SidebarMsg::PanelSelected(panel));
    let is_shown = |panel| state.sidebar.panel == panel;
    let rows = column![
        tool(
            t,
            icons::server(),
            "Mocks",
            is_shown(SidebarPanel::Mocks),
            !state.mock_panel.running.is_empty(),
            panel(SidebarPanel::Mocks),
        ),
        tool(
            t,
            icons::network(),
            "Capture",
            state.capture.is_open,
            state.capture.running.is_some(),
            Message::Capture(CaptureMsg::Toggled),
        ),
        tool(
            t,
            icons::git_branch(),
            "Source Control",
            is_shown(SidebarPanel::Git),
            false,
            panel(SidebarPanel::Git),
        ),
        tool(
            t,
            icons::settings(),
            "Settings",
            state.settings_page.is_some(),
            false,
            Message::Settings(SettingsMsg::PageSelected(
                crate::ui::settings::Page::General
            )),
        ),
    ]
    .padding([SPACE_XS + 2.0, SPACE_MD]);
    column![hairline(t), rows].into()
}

fn tool<'a>(
    t: &'static Tokens,
    icon: iced::widget::Text<'a>,
    label: &'static str,
    is_active: bool,
    is_running: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let mut content = row![
        icon.size(TOOL_ICON).color(if is_active {
            t.accent_text
        } else {
            t.text_muted
        }),
        text(label).size(TEXT_MD),
    ]
    .spacing(SPACE_MD + 2.0)
    .align_y(Alignment::Center);
    if is_running {
        content = content
            .push(Space::new().width(Length::Fill))
            .push(status_dot::dot(t.status.success))
            .push(text("Running").size(TEXT_CAPTION).color(t.text_muted));
    }
    let row = button(container(content).center_y(Length::Fill))
        .on_press(on_press.clone())
        .width(Length::Fill)
        .height(TOOL_ROW)
        .padding([0.0, SPACE_MD])
        .style(move |_, status| tool_style(t, status, is_active));
    key_target(t, row, Some(on_press), RADIUS_SM)
}

fn tool_style(t: &Tokens, status: button::Status, is_active: bool) -> button::Style {
    let is_hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
    let fill = if is_active {
        Some(t.accent_soft)
    } else {
        is_hovered.then_some(t.hover)
    };
    button::Style {
        background: fill.map(Background::Color),
        text_color: if is_active || is_hovered {
            t.text
        } else {
            t.text_muted
        },
        border: Border {
            radius: RADIUS_SM.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}
