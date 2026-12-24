use iced::widget::{Space, column, container, text};
use iced::{Element, Length};
use loom_core::review::GLOBAL_SCRIPTS;

use super::{Dialog, MEDIUM, cancel, danger, label, panel, paragraph, title};
use crate::app::AppState;
use crate::message::{Message, ReviewMsg};
use crate::ui::components::scroll;
use crate::ui::theme::{MONO, SPACE_MD, SPACE_XL, SPACE_XS, TEXT_MD};

const MAX_HOSTS_HEIGHT: f32 = 160.0;

/// Asks before the first send from a collection that changed outside Loom.
pub(in crate::ui::layout) fn review_dialog(state: &AppState) -> Element<'_, Message> {
    let t = state.tokens();
    let mut names = Vec::new();
    let mut hosts = Vec::new();
    let mut has_new_scripts = false;
    for review in state.reviews.held_reviews() {
        names.push(if review.owner_id == GLOBAL_SCRIPTS {
            "The global scripts"
        } else {
            state
                .collections
                .iter()
                .find(|c| c.id == review.owner_id)
                .map_or("This collection", |c| c.name.as_str())
        });
        hosts.extend(review.new_hosts.iter().map(String::as_str));
        has_new_scripts |= review.has_new_scripts;
    }
    if names.is_empty() {
        return Space::new().into();
    }
    let scripts = has_new_scripts.then(|| {
        paragraph(
            t,
            "It has new or changed scripts. They run when you send, and can read your variables and send requests of their own. Cancel to read them first.",
        )
    });
    let new_hosts = (!hosts.is_empty()).then(|| {
        let lines = hosts
            .into_iter()
            .map(|host| text(host).size(TEXT_MD).font(MONO).color(t.text).into());
        column![
            label(t, "New hosts your credentials would go to"),
            panel(
                t,
                container(scroll::vertical(
                    t,
                    column(lines).spacing(SPACE_XS).width(Length::Fill),
                ))
                .padding(SPACE_MD)
                .max_height(MAX_HOSTS_HEIGHT),
            )
        ]
    });
    Dialog {
        width: MEDIUM,
        title: title(t, "Trust these changes?"),
        subtitle: Some(paragraph(
            t,
            format!(
                "{} came from an import or a repository.",
                names.join(" and ")
            ),
        )),
        body: column![]
            .push(scripts)
            .push(new_hosts)
            .spacing(SPACE_XL)
            .into(),
        footer: vec![
            cancel(t, "Cancel", Message::Review(ReviewMsg::Cancelled)),
            danger(t, "Trust and continue", Message::Review(ReviewMsg::Trusted)),
        ],
        dismiss: Message::Review(ReviewMsg::Cancelled),
    }
    .view(t)
}
