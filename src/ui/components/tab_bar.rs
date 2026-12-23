//! The tab bar used by each pane: tabs on the left as plain text with an
//! accent line under the open one, an optional trailing area (status, actions, a body-type menu)
//! on the right, a hairline along the bottom. The trailing area gets a line
//! of its own when it doesn't fit beside the tabs. A bar of captions only
//! ("Response") keeps the plain label.

use iced::widget::{Space, button, container, row, stack, text};
use iced::{Alignment, Color, Element, Length};

use crate::ui::components::{scroll, status_dot};
use crate::ui::theme::{
    HAIRLINE, RADIUS_XS, SPACE_LG, SPACE_MD, SPACE_XL, TAB_BAR_HEIGHT, TAB_INDICATOR, TEXT_CAPTION,
    TEXT_SM, Tokens, UI_FONT, UI_FONT_MEDIUM,
};
use crate::ui::widgets::key_target::key_target;
use crate::ui::widgets::wrapping_bar::{Frame, wrapping_bar};

/// Tight enough for a request's eight tabs in a pane of the default width.
const TAB_GAP: f32 = SPACE_XL - 2.0;

pub struct Tab<'a, M> {
    label: &'a str,
    size: f32,
    count: Option<usize>,
    dot: Option<Color>,
    active: bool,
    on_press: Option<M>,
}

impl<'a, M> Tab<'a, M> {
    pub fn new(label: &'a str, on_press: M) -> Self {
        Tab {
            label,
            size: TEXT_SM,
            count: None,
            dot: None,
            active: false,
            on_press: Some(on_press),
        }
    }

    /// A caption in tab position that can't be selected ("Response").
    pub fn caption(label: &'a str) -> Self {
        Tab {
            label,
            size: TEXT_SM,
            count: None,
            dot: None,
            active: false,
            on_press: None,
        }
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    /// A muted count after the label; zero shows nothing.
    pub fn count(mut self, n: usize) -> Self {
        self.count = (n > 0).then_some(n);
        self
    }

    /// A status dot before the label (passed / failed tests).
    pub fn dot(mut self, color: Option<Color>) -> Self {
        self.dot = color;
        self
    }
}

pub struct TabBar<'a, M> {
    tokens: &'a Tokens,
    tabs: Vec<Tab<'a, M>>,
    trailing: Option<Element<'a, M>>,
}

impl<'a, M: Clone + 'a> TabBar<'a, M> {
    pub fn new(tokens: &'a Tokens) -> Self {
        TabBar {
            tokens,
            tabs: Vec::new(),
            trailing: None,
        }
    }

    pub fn tab(mut self, tab: Tab<'a, M>) -> Self {
        self.tabs.push(tab);
        self
    }

    pub fn trailing(mut self, content: impl Into<Element<'a, M>>) -> Self {
        self.trailing = Some(content.into());
        self
    }

    fn view(self) -> Element<'a, M> {
        let t = self.tokens;
        let tabs = self
            .tabs
            .into_iter()
            .fold(row![].spacing(TAB_GAP), |tabs, tab| {
                tabs.push(tab_view(t, tab, TAB_BAR_HEIGHT))
            });
        let line = |content: Element<'a, M>| {
            scroll::horizontal(t, container(content).center_y(TAB_BAR_HEIGHT))
        };
        wrapping_bar(
            line(tabs.into()),
            self.trailing.map(line),
            Frame {
                line_height: TAB_BAR_HEIGHT,
                left: SPACE_LG,
                right: SPACE_MD,
                gap: SPACE_XL,
                rule: HAIRLINE,
                rule_color: t.border,
            },
        )
    }
}

impl<'a, M: Clone + 'a> From<TabBar<'a, M>> for Element<'a, M> {
    fn from(bar: TabBar<'a, M>) -> Self {
        bar.view()
    }
}

fn tab_label<'a, M: 'a>(t: &'a Tokens, tab: &Tab<'a, M>) -> iced::widget::Row<'a, M> {
    let mut label = row![].spacing(SPACE_MD - 2.0).align_y(Alignment::Center);
    if let Some(color) = tab.dot {
        label = label.push(status_dot::dot(color));
    }
    label = label.push(text(tab.label).size(tab.size).font(if tab.active {
        UI_FONT_MEDIUM
    } else {
        UI_FONT
    }));
    if let Some(n) = tab.count {
        label = label.push(
            text(crate::ui::format::count(n))
                .size(TEXT_CAPTION)
                .color(t.text_muted),
        );
    }
    label
}

pub(crate) fn tab_view<'a, M: Clone + 'a>(
    t: &'a Tokens,
    tab: Tab<'a, M>,
    height: f32,
) -> Element<'a, M> {
    let label = container(tab_label(t, &tab)).center_y(height);
    let Some(on_press) = tab.on_press else {
        return label
            .style(move |_| container::Style {
                text_color: Some(t.text_muted),
                ..Default::default()
            })
            .into();
    };
    let is_active = tab.active;
    let trigger = button(label)
        .padding(0)
        .on_press(on_press.clone())
        .style(move |_, status| style(t, status, is_active));
    let line = container(Space::new().width(Length::Fill).height(TAB_INDICATOR)).style(move |_| {
        container::Style {
            background: is_active.then_some(iced::Background::Color(t.accent)),
            ..Default::default()
        }
    });
    let marked = stack![
        trigger,
        container(line).height(Length::Fill).align_y(Alignment::End)
    ];
    key_target(t, marked, Some(on_press), RADIUS_XS)
}

fn style(
    t: &Tokens,
    status: iced::widget::button::Status,
    active: bool,
) -> iced::widget::button::Style {
    use iced::widget::button::Status;
    iced::widget::button::Style {
        background: None,
        text_color: match status {
            _ if active => t.text,
            Status::Hovered | Status::Pressed => t.text,
            _ => t.text_muted,
        },
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::button::Status;

    #[test]
    fn active_and_hovered_tabs_read_as_text_others_muted() {
        let t = Tokens::for_theme(0);
        assert_eq!(style(t, Status::Active, true).text_color, t.text);
        assert_eq!(style(t, Status::Hovered, false).text_color, t.text);
        assert_eq!(style(t, Status::Active, false).text_color, t.text_muted);
        assert_eq!(
            style(t, Status::Disabled, false).text_color,
            t.text_muted,
            "captions stay muted"
        );
    }

    #[test]
    fn zero_counts_are_hidden() {
        let tab: Tab<()> = Tab::new("Headers", ()).count(0);
        assert!(tab.count.is_none());
        assert_eq!(Tab::new("Headers", ()).count(6).count, Some(6));
    }
}
