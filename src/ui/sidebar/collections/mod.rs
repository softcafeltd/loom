//! The collections tree: a filter with the "New" menu, then one row per
//! visible collection, folder and request.

mod bulk;
mod cache;
mod drag_row;
mod menu;
pub(crate) mod model;
pub(super) mod row;

pub(crate) use cache::TreeCache;
pub(crate) use row::METHOD_COLUMN;

use iced::widget::{Space, column, container, row as hrow, text, text_input};
use iced::{Alignment, Element, Length, Padding};

use crate::app::AppState;
use crate::message::{AppMsg, ImportMsg, MenuId, Message, SidebarMsg};
use crate::ui::components::button::{self, Size, Variant, button_with_icon};
use crate::ui::components::icon_button::{IconSize, icon_button};
use crate::ui::components::{
    field,
    menu::{self as menus, Align},
    scroll, tooltip,
};
use crate::ui::icons;
use crate::ui::theme::{
    HAIRLINE, ICON_SM, LINE_MD, LINE_SM, RADIUS_SM, SPACE_LG, SPACE_MD, SPACE_XL, SPACE_XS,
    TEXT_MD, TEXT_SM, Tokens, UI_FONT_MEDIUM, line,
};
use crate::ui::widgets::key_target::key_target;

use row::{Context, Drag};

pub(crate) fn view(state: &AppState) -> Element<'_, Message> {
    let t = state.tokens();
    let body: Element<'_, Message> = if state.collections.is_empty() {
        empty_state(t)
    } else {
        column![toolbar(state, t), bulk::bar(state, t), tree(state, t)]
            .height(Length::Fill)
            .into()
    };
    super::undo::layer(state, body)
}

fn new_button<'a>(state: &AppState, t: &'static Tokens) -> Element<'a, Message> {
    let open = state.chrome.open_menu == Some(MenuId::SidebarNew);
    let label = hrow![
        text("New").size(TEXT_SM).font(UI_FONT_MEDIUM),
        icons::chevron_down().size(ICON_SM).color(t.text_muted),
    ]
    .spacing(SPACE_XS)
    .align_y(Alignment::Center);
    let toggle = Message::App(AppMsg::MenuToggled(MenuId::SidebarNew));
    let trigger = iced::widget::button(container(label).center_y(Length::Fill))
        .on_press(toggle.clone())
        .height(Size::Regular.height())
        .padding(Padding {
            left: SPACE_LG + HAIRLINE,
            right: SPACE_MD + HAIRLINE,
            ..Padding::ZERO
        })
        .style(move |_, status| {
            let status = if open {
                iced::widget::button::Status::Pressed
            } else {
                status
            };
            button::style(t, Variant::Secondary, status)
        });
    let panel = open.then(|| menu::new_menu(t));
    menus::popover(
        key_target(t, trigger, Some(toggle), RADIUS_SM),
        panel,
        Align::End,
        Message::App(AppMsg::MenuDismissed),
    )
}

fn toolbar<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    container(
        hrow![filter_field(state, t), new_button(state, t)]
            .spacing(SPACE_MD)
            .align_y(Alignment::Center),
    )
    .padding(SPACE_MD)
    .into()
}

fn filter_field<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    let filter = |text| Message::Sidebar(SidebarMsg::TreeFilterChanged(text));
    let input = text_input("Filter by name or URL", &state.sidebar.tree_filter)
        .on_input(filter)
        .size(TEXT_SM)
        .padding([SPACE_XS + 1.0, SPACE_MD])
        .style(move |_, s| field::on_frame(t, s));
    let mut line = hrow![input].spacing(SPACE_XS).align_y(Alignment::Center);
    if !state.sidebar.tree_filter.is_empty() {
        let clear = icon_button(t, icons::close(), IconSize::Small).on_press(filter(String::new()));
        line = line.push(tooltip::tooltip(
            t,
            clear,
            "Clear the filter",
            Some("Esc".to_owned()),
        ));
    }
    line.into()
}

fn tree<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    let mut cache = state.sidebar.tree_cache.borrow_mut();
    let lines = cache.sync(state);
    if lines.is_empty() {
        return container(
            text("No requests match the filter.")
                .size(TEXT_SM)
                .color(t.text_muted),
        )
        .padding([SPACE_MD, SPACE_LG])
        .into();
    }
    let cx = Context {
        t,
        selected: open_item(state),
        marked: &state.sidebar.selection,
        renaming: state.sidebar.renaming.as_ref(),
        menu: state.sidebar.context_menu.as_deref(),
        drag: state
            .sidebar
            .drag
            .as_ref()
            .and_then(|d| Drag::find(d, lines)),
    };
    let rows = lines
        .iter()
        .enumerate()
        .map(|(i, line)| row::view(&cx, i, line));
    scroll::vertical(
        t,
        column(rows).padding(Padding {
            bottom: SPACE_XS,
            left: row::GUTTER,
            right: row::GUTTER,
            ..Padding::ZERO
        }),
    )
    .height(Length::Fill)
    .into()
}

/// The flow or request open in the main area: the tree highlights where you
/// are.
fn open_item(state: &AppState) -> Option<&str> {
    if let Some(editor) = state.flow_editor.as_ref().filter(|editor| editor.is_open) {
        return Some(&editor.flow_id);
    }
    state
        .tabs
        .active_tab()
        .saved_as
        .as_ref()
        .map(|(_, id)| id.as_str())
}

fn empty_state(t: &'static Tokens) -> Element<'static, Message> {
    let create = button_with_icon(
        t,
        icons::folder_plus(),
        "New collection",
        Variant::Secondary,
        Size::Regular,
    )
    .on_press(Message::Sidebar(SidebarMsg::NewCollection));
    let import = button_with_icon(t, icons::import(), "Import", Variant::Ghost, Size::Regular)
        .on_press(Message::Import(ImportMsg::ImportCollectionFile));
    container(
        column![
            text("No collections yet")
                .size(TEXT_MD)
                .line_height(line(LINE_MD))
                .font(UI_FONT_MEDIUM)
                .color(t.text),
            text("Save a request and it appears here, grouped with related ones.")
                .size(TEXT_SM)
                .line_height(line(LINE_SM))
                .color(t.text_muted),
            Space::new().height(SPACE_XS),
            hrow![create, import].spacing(SPACE_MD),
        ]
        .spacing(SPACE_XS),
    )
    .padding([SPACE_XL, SPACE_LG])
    .into()
}
