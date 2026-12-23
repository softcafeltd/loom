use std::time::Duration;

use iced::widget::canvas::{self, Canvas, Frame, Geometry, Path};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, mouse};

use crate::ui::animation::{self, lerp};
use crate::ui::theme::{BRAND_THREAD, TAB_INDICATOR, Tokens};

const CROSSING: Duration = Duration::from_millis(1800);
const LENGTH: f32 = 44.0;
pub(crate) const HEIGHT: f32 = 10.0;
const RESTING_PLACE: f32 = 0.5;

pub(crate) fn place(elapsed: Duration) -> f32 {
    let crossings = elapsed.as_secs_f32() / CROSSING.as_secs_f32();
    let step = crossings.rem_euclid(2.0);
    let along = if step > 1.0 { 2.0 - step } else { step };
    along * along * (3.0 - 2.0 * along)
}

pub(crate) fn shuttle<'a, M: 'a>(t: &Tokens, elapsed: Duration) -> Element<'a, M> {
    let place = if animation::is_reduced() {
        RESTING_PLACE
    } else {
        place(elapsed)
    };
    Canvas::new(Shuttle {
        place,
        thread: t.border,
        weft: t.accent,
    })
    .width(Length::Fill)
    .height(HEIGHT)
    .into()
}

struct Shuttle {
    place: f32,
    thread: Color,
    weft: Color,
}

impl<M> canvas::Program<M> for Shuttle {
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
        let left = lerp(0.0, (bounds.width - LENGTH).max(0.0), self.place);
        let middle = bounds.height / 2.0;
        let line = |width: f32| {
            (
                Point::new(0.0, middle - 1.0),
                Size::new(width, TAB_INDICATOR),
            )
        };
        let (at, size) = line(bounds.width);
        frame.fill_rectangle(at, size, self.thread);
        let (at, size) = line(left + LENGTH / 2.0);
        frame.fill_rectangle(at, size, self.weft);
        frame.fill(&hull(Point::new(left, middle)), BRAND_THREAD);
        vec![frame.into_geometry()]
    }
}

fn hull(tip: Point) -> Path {
    let at = |x: f32, y: f32| Point::new(tip.x + x, tip.y + y);
    Path::new(|path| {
        path.move_to(tip);
        path.bezier_curve_to(at(9.0, -4.4), at(15.0, -5.0), at(22.0, -5.0));
        path.bezier_curve_to(at(29.0, -5.0), at(35.0, -4.4), at(LENGTH, 0.0));
        path.bezier_curve_to(at(35.0, 4.4), at(29.0, 5.0), at(22.0, 5.0));
        path.bezier_curve_to(at(15.0, 5.0), at(9.0, 4.4), tip);
        path.close();
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_crosses_and_comes_back() {
        assert_eq!(place(Duration::ZERO), 0.0);
        assert!((place(CROSSING / 2) - 0.5).abs() < 1e-3);
        assert!((place(CROSSING) - 1.0).abs() < 1e-3);
        assert!((place(CROSSING * 3 / 2) - 0.5).abs() < 1e-3);
        assert!(place(CROSSING * 2) < 1e-3);
    }

    #[test]
    fn it_stays_on_the_thread() {
        for step in 0..400u32 {
            let place = place(Duration::from_millis(u64::from(step) * 17));
            assert!((0.0..=1.0).contains(&place), "{place}");
        }
    }
}
