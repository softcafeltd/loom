use iced::Background;

use crate::ui::theme::Palette;

/// The page: the URL row and both panes.
pub(super) fn canvas_style(_theme: &iced::Theme) -> iced::widget::container::Style {
    iced::widget::container::Style {
        background: Some(Background::Color(Palette::tokens().canvas)),
        ..Default::default()
    }
}

/// The frame around the page: title bar, sidebar, tab strip and status bar.
pub(super) fn frame_style(_theme: &iced::Theme) -> iced::widget::container::Style {
    iced::widget::container::Style {
        background: Some(Background::Color(Palette::tokens().sidebar)),
        ..Default::default()
    }
}
