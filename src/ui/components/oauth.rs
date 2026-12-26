use iced::widget::{row, text};
use iced::{Alignment, Element};

use crate::domain::oauth2::OAuth2Auth;
use crate::message::{AppMsg, Message};
use crate::ui::components::Surface;
use crate::ui::components::button::{Size, Variant, button_on};
use crate::ui::theme::{SPACE_MD, TEXT_SM, Tokens};
use loom_core::domain::oauth2::unix_now;

fn muted(t: &Tokens, surface: Surface) -> iced::Color {
    match surface {
        Surface::Raised => t.on_raised.text_muted,
        Surface::Canvas => t.text_muted,
    }
}

fn copy(value: String) -> Message {
    Message::App(AppMsg::CopyText(value))
}

pub(crate) fn redirect_address<'a>(
    t: &'a Tokens,
    oauth2: &OAuth2Auth,
    surface: Surface,
) -> Element<'a, Message> {
    let Ok(address) = oauth2.redirect_uri() else {
        return text("The redirect port must be a number from 1 to 65535")
            .size(TEXT_SM)
            .color(muted(t, surface))
            .into();
    };
    row![
        text(format!("Register this redirect address: {address}"))
            .size(TEXT_SM)
            .color(muted(t, surface)),
        button_on(t, surface, "Copy", Variant::Ghost, Size::Compact).on_press(copy(address)),
    ]
    .spacing(SPACE_MD)
    .align_y(Alignment::Center)
    .into()
}

pub(crate) fn waiting<'a>(
    t: &'a Tokens,
    link: &str,
    cancel: Message,
    surface: Surface,
) -> Element<'a, Message> {
    row![
        text("Waiting for the browser…")
            .size(TEXT_SM)
            .color(muted(t, surface)),
        button_on(t, surface, "Copy login link", Variant::Ghost, Size::Compact)
            .on_press(copy(link.to_owned())),
        button_on(t, surface, "Cancel", Variant::Ghost, Size::Compact).on_press(cancel),
    ]
    .spacing(SPACE_MD)
    .align_y(Alignment::Center)
    .into()
}

fn expiry(oauth2: &OAuth2Auth, now: u64) -> Option<String> {
    if oauth2.expires_at == 0 {
        return None;
    }
    Some(match oauth2.expires_at.saturating_sub(now) {
        0 => "The token has expired".to_owned(),
        1..120 => "The token expires in a minute".to_owned(),
        seconds @ 120..7200 => format!("The token expires in {} minutes", seconds / 60),
        seconds => format!("The token expires in {} hours", seconds / 3600),
    })
}

pub(crate) fn token_state<'a>(
    t: &'a Tokens,
    oauth2: &OAuth2Auth,
    surface: Surface,
    refresh: Option<Message>,
    clear: Message,
) -> Element<'a, Message> {
    let mut line = row![].spacing(SPACE_MD).align_y(Alignment::Center);
    if let Some(words) = expiry(oauth2, unix_now()) {
        line = line.push(text(words).size(TEXT_SM).color(muted(t, surface)));
    }
    if !oauth2.refresh_token.is_empty() {
        line = line.push(
            button_on(t, surface, "Refresh now", Variant::Ghost, Size::Compact)
                .on_press_maybe(refresh),
        );
    }
    if !oauth2.access_token.is_empty() {
        line = line.push(
            button_on(t, surface, "Clear token", Variant::Ghost, Size::Compact).on_press(clear),
        );
    }
    line.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expiry_is_told_in_the_largest_sensible_unit() {
        let at = |expires_at| OAuth2Auth {
            expires_at,
            ..OAuth2Auth::default()
        };
        assert_eq!(expiry(&at(0), 100), None);
        assert_eq!(
            expiry(&at(50), 100).as_deref(),
            Some("The token has expired")
        );
        assert_eq!(
            expiry(&at(3_700), 100).as_deref(),
            Some("The token expires in 60 minutes")
        );
    }
}
