use std::sync::LazyLock;

use iced::widget::Image;
use iced::widget::image::Handle;

const TITLE_BAR_SIZE: f32 = 20.0;

static LOGO: LazyLock<Handle> =
    LazyLock::new(|| Handle::from_bytes(include_bytes!("../../public/logo.png").as_slice()));
static LOGO_SMALL: LazyLock<Handle> =
    LazyLock::new(|| Handle::from_bytes(include_bytes!("../../public/logo-small.png").as_slice()));
static SOFTCAFE: LazyLock<Handle> =
    LazyLock::new(|| Handle::from_bytes(include_bytes!("../../public/softcafe.png").as_slice()));

pub(crate) fn logo(size: f32) -> Image<Handle> {
    square(&LOGO, size)
}

pub(crate) fn title_bar_logo() -> Image<Handle> {
    square(&LOGO_SMALL, TITLE_BAR_SIZE)
}

pub(crate) fn softcafe_logo(size: f32) -> Image<Handle> {
    square(&SOFTCAFE, size)
}

fn square(handle: &LazyLock<Handle>, size: f32) -> Image<Handle> {
    Image::new(Handle::clone(handle)).width(size).height(size)
}
