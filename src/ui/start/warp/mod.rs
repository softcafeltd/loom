use iced::widget::canvas::{self, Canvas, Frame, Geometry};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, mouse};

use crate::ui::theme::{BRAND_THREAD, HAIRLINE, Tokens};

pub(super) const HEIGHT: f32 = 56.0;
const PITCH: f32 = 8.0;
const TEAL: Color = Color::from_rgb8(0x3F, 0xA9, 0xBE);

pub(super) fn warp<'a, M: 'a>(t: &Tokens) -> Element<'a, M> {
    Canvas::new(Warp {
        plain: t.border_strong,
        indigo: t.accent,
    })
    .width(Length::Fill)
    .height(HEIGHT)
    .into()
}

struct Warp {
    plain: Color,
    indigo: Color,
}

impl Warp {
    fn thread(&self, from_edge: usize) -> Color {
        match from_edge {
            3..=5 => BRAND_THREAD,
            11..=16 => self.indigo,
            22 | 23 => TEAL,
            _ => self.plain,
        }
    }
}

impl<M> canvas::Program<M> for Warp {
    type State = ();

    fn draw(
        &self,
        (): &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let mut offsets = Vec::new();
        let mut x = PITCH / 2.0;
        while x < bounds.width {
            offsets.push(x);
            x += PITCH;
        }
        let count = offsets.len();
        for (index, x) in offsets.into_iter().enumerate() {
            let from_edge = index.min(count - 1 - index);
            let on_pixel = (bounds.x + x).round() - bounds.x;
            frame.fill_rectangle(
                Point::new(on_pixel, 0.0),
                Size::new(HAIRLINE, bounds.height),
                self.thread(from_edge),
            );
        }
        vec![frame.into_geometry()]
    }
}
