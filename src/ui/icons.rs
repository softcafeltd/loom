use iced::{
    Border, Color, Element,
    widget::{Space, Text, container, text},
};

/// The embedded icon font. The family name `lucide` is the one baked into the TTF.
pub(crate) const ICON_FONT: iced::Font = iced::Font::with_name("lucide");

/// Default on-screen size for an icon glyph.
const DEFAULT_SIZE: f32 = crate::ui::theme::ICON_LG;

fn glyph<'a>(c: char) -> Text<'a> {
    text(c).font(ICON_FONT).size(DEFAULT_SIZE)
}

// ── Sidebar rail ────────────────────────────────────────────────────────────────
pub(crate) fn collections<'a>() -> Text<'a> {
    glyph('\u{e0d7}')
} // folder
pub(crate) fn history<'a>() -> Text<'a> {
    glyph('\u{e1f5}')
} // history
pub(crate) fn environments<'a>() -> Text<'a> {
    glyph('\u{e529}')
} // layers
pub(crate) fn server<'a>() -> Text<'a> {
    glyph('\u{e153}')
}
pub(crate) fn settings<'a>() -> Text<'a> {
    glyph('\u{e154}')
} // settings

// ── Actions ─────────────────────────────────────────────────────────────────────
pub(crate) fn close<'a>() -> Text<'a> {
    glyph('\u{e1b2}')
} // x
pub(crate) fn edit<'a>() -> Text<'a> {
    glyph('\u{e1f9}')
} // pencil
pub(crate) fn copy<'a>() -> Text<'a> {
    glyph('\u{e09e}')
} // copy
pub(crate) fn import<'a>() -> Text<'a> {
    glyph('\u{e0b2}')
} // download
pub(crate) fn export<'a>() -> Text<'a> {
    glyph('\u{e19e}')
} // upload
pub(crate) fn search<'a>() -> Text<'a> {
    glyph('\u{e151}')
} // search
pub(crate) fn plus<'a>() -> Text<'a> {
    glyph('\u{e13d}')
} // plus
pub(crate) fn folder<'a>() -> Text<'a> {
    glyph('\u{e0d7}')
} // folder
pub(crate) fn folder_plus<'a>() -> Text<'a> {
    glyph('\u{e0d9}')
} // folder-plus
pub(crate) fn send<'a>() -> Text<'a> {
    glyph('\u{e152}')
} // send
/// cURL export. Was `settings-2` (a sliders glyph), which read as a settings
/// toggle sitting next to Send; a terminal prompt says "command line".
pub(crate) fn curl<'a>() -> Text<'a> {
    glyph('\u{e20a}')
} // square-terminal
pub(crate) fn clipboard_paste<'a>() -> Text<'a> {
    glyph('\u{e3e8}')
} // clipboard-paste
pub(crate) fn eye<'a>() -> Text<'a> {
    glyph('\u{e0ba}')
}
pub(crate) fn eye_closed<'a>() -> Text<'a> {
    glyph('\u{e0bb}')
}

// ── Meta / status ───────────────────────────────────────────────────────────────
pub(crate) fn timer<'a>() -> Text<'a> {
    glyph('\u{e1e0}')
} // timer
pub(crate) fn globe<'a>() -> Text<'a> {
    glyph('\u{e0e8}')
} // globe
pub(crate) fn braces<'a>() -> Text<'a> {
    glyph('\u{e36a}')
} // braces
pub(crate) fn check<'a>() -> Text<'a> {
    glyph('\u{e06c}')
} // check
pub(crate) fn alert<'a>() -> Text<'a> {
    glyph('\u{e077}')
} // alert-circle
pub(crate) fn lock<'a>() -> Text<'a> {
    glyph('\u{e10b}')
} // lock
pub(crate) fn refresh<'a>() -> Text<'a> {
    glyph('\u{e145}')
} // refresh-cw

pub(crate) fn unplug<'a>() -> Text<'a> {
    glyph('\u{e45d}')
}
pub(crate) fn wifi_off<'a>() -> Text<'a> {
    glyph('\u{e1af}')
}
pub(crate) fn shield_alert<'a>() -> Text<'a> {
    glyph('\u{e1fe}')
}
pub(crate) fn hourglass<'a>() -> Text<'a> {
    glyph('\u{e296}')
}
pub(crate) fn alert_triangle<'a>() -> Text<'a> {
    glyph('\u{e193}')
}
pub(crate) fn ellipsis<'a>() -> Text<'a> {
    glyph('\u{e0b6}')
}
pub(crate) fn minimize<'a>() -> Text<'a> {
    glyph('\u{e11c}')
}
pub(crate) fn maximize<'a>() -> Text<'a> {
    glyph('\u{e167}')
}
pub(crate) fn restore<'a>() -> Text<'a> {
    glyph('\u{e09e}')
}
pub(crate) fn panel_left<'a>() -> Text<'a> {
    glyph('\u{e12a}')
}
pub(crate) fn columns<'a>() -> Text<'a> {
    glyph('\u{e098}')
}
pub(crate) fn rows<'a>() -> Text<'a> {
    glyph('\u{e439}')
}
pub(crate) fn chevron_up<'a>() -> Text<'a> {
    glyph('\u{e070}')
}

// ── Tree / disclosure ─────────────────────────────────────────────────────────────
pub(crate) fn chevron_down<'a>() -> Text<'a> {
    glyph('\u{e06d}')
}
pub(crate) fn chevron_right<'a>() -> Text<'a> {
    glyph('\u{e06f}')
}

// ── Direction / VCS / keys ────────────────────────────────────────────────────────
pub(crate) fn arrow_right<'a>() -> Text<'a> {
    glyph('\u{e049}')
}
pub(crate) fn arrow_left<'a>() -> Text<'a> {
    glyph('\u{e048}')
}
pub(crate) fn git_branch<'a>() -> Text<'a> {
    glyph('\u{e0e2}')
} // git-branch
pub(crate) fn arrow_up<'a>() -> Text<'a> {
    glyph('\u{e04a}')
} // arrow-up
pub(crate) fn arrow_down<'a>() -> Text<'a> {
    glyph('\u{e042}')
} // arrow-down
/// The corner-down-left glyph, for the Enter keycap.
pub(crate) const ENTER_KEY: char = '\u{e0a1}';

pub(crate) fn more<'a>() -> Text<'a> {
    glyph('\u{e0b6}')
} // ellipsis
pub(crate) fn file_plus<'a>() -> Text<'a> {
    glyph('\u{e0c9}')
}
pub(crate) fn trash<'a>() -> Text<'a> {
    glyph('\u{e18e}')
} // trash-2
pub(crate) fn file_input<'a>() -> Text<'a> {
    glyph('\u{e0c5}')
}
pub(crate) fn folder_git<'a>() -> Text<'a> {
    glyph('\u{e409}')
}
pub(crate) fn rotate_ccw<'a>() -> Text<'a> {
    glyph('\u{e148}')
}
pub(crate) fn pull<'a>() -> Text<'a> {
    glyph('\u{e455}')
} // arrow-down-to-line
pub(crate) fn push<'a>() -> Text<'a> {
    glyph('\u{e45a}')
} // arrow-up-from-line

pub(crate) fn palette<'a>() -> Text<'a> {
    glyph('\u{e1dd}')
}
pub(crate) fn network<'a>() -> Text<'a> {
    glyph('\u{e125}')
}
pub(crate) fn keyboard<'a>() -> Text<'a> {
    glyph('\u{e284}')
}
pub(crate) fn info<'a>() -> Text<'a> {
    glyph('\u{e0f9}')
}

pub(crate) fn dot<'a, M: 'a>(color: Color) -> Element<'a, M> {
    container(Space::new())
        .width(8)
        .height(8)
        .style(move |_| container::Style {
            background: Some(color.into()),
            border: Border {
                radius: crate::ui::theme::RADIUS_XS.into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
}
