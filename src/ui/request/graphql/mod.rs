//! A GraphQL request's body: the query with its schema, and the variables.

mod explorer;
mod suggestions;

use iced::widget::{Space, button, column, container, responsive, row, text};
use iced::{Alignment, Element, Length};
use loom_core::leaks::Leak;

use crate::message::{GraphqlMsg, Message, RequestMsg};
use crate::state::graphql::{SchemaStatus, position_at};
use crate::state::tabs::RequestTabState;
use crate::state::var_card::{graphql_query_field, graphql_variables_field};
use crate::ui::command_palette::search::ago;
use crate::ui::components::button::{Size, Variant, button as text_button};
use crate::ui::components::{hairline, icon_button, vhairline};
use crate::ui::icons;
use crate::ui::request::var_card::Vars;
use crate::ui::theme::{
    CONTROL_LG, LINE_SM, SPACE_LG, SPACE_MD, SPACE_XS, TEXT_CAPTION, TEXT_SM, Tokens, line,
};
use crate::ui::widgets::suggestion_host::SuggestionHost;

const EXPLORER_WIDTH: f32 = 320.0;
/// Narrower than this, the explorer goes under the query, in the variables' place.
const SIDE_BY_SIDE_WIDTH: f32 = 640.0;
const PROBLEMS_SHOWN: usize = 3;

pub(crate) fn view<'a>(tab: &'a RequestTabState, vars: &Vars<'a>) -> Element<'a, Message> {
    let vars = vars.clone();
    let t = vars.t;
    let content = responsive(move |size| {
        if !tab.graphql.is_explorer_open {
            return editors(tab, &vars);
        }
        let explorer = explorer::view(&tab.graphql, t);
        if size.width < SIDE_BY_SIDE_WIDTH {
            return column![container(query(tab, &vars)).height(Length::FillPortion(2))]
                .push(problems(tab, t))
                .push(hairline(t))
                .push(container(explorer).height(Length::FillPortion(3)))
                .into();
        }
        row![
            container(editors(tab, &vars)).width(Length::Fill),
            vhairline(t),
            container(explorer).width(EXPLORER_WIDTH),
        ]
        .into()
    });
    column![schema_bar(tab, t)]
        .push(notice(&tab.graphql.status, t))
        .push(hairline(t))
        .push(content)
        .height(Length::Fill)
        .into()
}

fn editors<'a>(tab: &'a RequestTabState, vars: &Vars<'a>) -> Element<'a, Message> {
    let t = vars.t;
    let variables = vars.wrap_editor(
        tab.graphql_variables_editor
            .view()
            .map(|msg| Message::Request(RequestMsg::GraphQLVariablesEdited(msg))),
        graphql_variables_field(),
        &tab.graphql_variables_editor,
    );
    column![container(query(tab, vars)).height(Length::FillPortion(3))]
        .push(problems(tab, t))
        .push(hairline(t))
        .push(
            container(text("Variables").size(TEXT_CAPTION).color(t.text_muted))
                .padding([SPACE_XS, SPACE_LG]),
        )
        .push(container(variables).height(Length::FillPortion(2)))
        .height(Length::Fill)
        .into()
}

fn query<'a>(tab: &'a RequestTabState, vars: &Vars<'a>) -> Element<'a, Message> {
    let editor = &tab.body_editor;
    let content = vars.wrap_editor(
        editor
            .view()
            .map(|msg| Message::Request(RequestMsg::BodyEdited(msg))),
        graphql_query_field(),
        editor,
    );
    let offered = tab.graphql.suggestions.as_ref();
    let anchor = offered.and_then(|offered| {
        let (line, column) = position_at(&editor.content(), offered.list.replace.start);
        editor.span_rect(line, column, column + 1)
    });
    SuggestionHost {
        content,
        list: offered
            .filter(|_| anchor.is_some())
            .map(|offered| suggestions::view(offered, vars.t)),
        anchor: anchor.unwrap_or_default(),
        is_typing: editor.has_keyboard_focus(),
        keys: suggestions::keys,
        on_dismiss: Message::Graphql(GraphqlMsg::SuggestionsDismissed),
    }
    .into()
}

fn schema_bar<'a>(tab: &'a RequestTabState, t: &'a Tokens) -> Element<'a, Message> {
    let panel = &tab.graphql;
    let action = |label, variant, msg| {
        text_button(t, label, variant, Size::Compact).on_press(Message::Graphql(msg))
    };
    let state = match (&panel.status, &panel.loaded) {
        (SchemaStatus::Loading, _) => "Getting the schema…".to_owned(),
        (_, None) => "No schema yet".to_owned(),
        (_, Some(loaded)) => format!(
            "Schema from {}",
            ago(loom_core::time::now_millis() - loaded.fetched_at * 1000)
        ),
    };
    let mut bar = row![
        text(state).size(TEXT_SM).color(t.text_muted),
        Space::new().width(Length::Fill),
    ]
    .spacing(SPACE_XS)
    .align_y(Alignment::Center);
    bar = if panel.status == SchemaStatus::Loading {
        bar.push(action("Cancel", Variant::Ghost, GraphqlMsg::FetchCancelled))
    } else {
        let (fetch, variant) = if panel.loaded.is_some() {
            ("Fetch again", Variant::Ghost)
        } else {
            ("Fetch schema", Variant::Secondary)
        };
        bar.push(action(fetch, variant, GraphqlMsg::FetchPressed))
            .push(action(
                "Open file…",
                Variant::Ghost,
                GraphqlMsg::FilePressed,
            ))
    };
    container(bar.push(explorer::toggle(panel.is_explorer_open, t)))
        .padding([0.0, SPACE_LG])
        .center_y(CONTROL_LG)
        .into()
}

/// Why there is no newer schema, under the bar.
fn notice<'a>(status: &'a SchemaStatus, t: &'a Tokens) -> Option<Element<'a, Message>> {
    let content = match status {
        SchemaStatus::Idle | SchemaStatus::Loading => return None,
        SchemaStatus::Failed(problem) => column![words(problem.as_str(), t.status.error)],
        SchemaStatus::HeldBack(leaks) => held_back(leaks, t),
    };
    Some(
        container(content)
            .padding([SPACE_XS, SPACE_LG])
            .width(Length::Fill)
            .into(),
    )
}

fn words<'a>(words: impl text::IntoFragment<'a>, color: iced::Color) -> Element<'a, Message> {
    text(words)
        .size(TEXT_SM)
        .line_height(line(LINE_SM))
        .color(color)
        .into()
}

fn held_back<'a>(leaks: &'a [Leak], t: &'a Tokens) -> iced::widget::Column<'a, Message> {
    let lines = leaks.iter().map(|leak| {
        row![
            icons::shield_alert().size(TEXT_SM).color(t.status.warning),
            words(leak.to_string(), t.text_muted),
        ]
        .spacing(SPACE_MD)
        .into()
    });
    column![words("Not fetched: this would expose a secret", t.text)]
        .extend(lines)
        .push(
            row![
                text_button(t, "Fetch anyway", Variant::Secondary, Size::Compact)
                    .on_press(Message::Graphql(GraphqlMsg::LeaksAccepted)),
                text_button(t, "Don't fetch", Variant::Ghost, Size::Compact)
                    .on_press(Message::Graphql(GraphqlMsg::LeaksDismissed)),
            ]
            .spacing(SPACE_MD),
        )
        .spacing(SPACE_XS)
}

/// What is wrong with the query; pressing one goes to it.
fn problems<'a>(tab: &'a RequestTabState, t: &'a Tokens) -> Option<Element<'a, Message>> {
    let problems = &tab.graphql.problems;
    if problems.is_empty() {
        return None;
    }
    let query = tab.body_editor.content();
    let rows = problems
        .iter()
        .take(PROBLEMS_SHOWN)
        .enumerate()
        .map(|(index, problem)| {
            let (line, _) = position_at(&query, problem.span.start);
            let content = row![
                text(format!("Line {}", line + 1))
                    .size(TEXT_CAPTION)
                    .color(t.text_muted),
                text(&problem.message).size(TEXT_SM).color(t.status.error),
            ]
            .spacing(SPACE_MD)
            .align_y(Alignment::Center);
            button(content)
                .padding([SPACE_XS, SPACE_MD])
                .width(Length::Fill)
                .style(move |_, status| icon_button::style(t, status, false))
                .on_press(Message::Graphql(GraphqlMsg::ProblemPressed(index)))
                .into()
        });
    let hidden = problems.len().saturating_sub(PROBLEMS_SHOWN);
    let more = (hidden > 0).then(|| {
        container(words(format!("and {hidden} more"), t.text_muted)).padding([0.0, SPACE_MD])
    });
    Some(
        container(column(rows).push(more))
            .padding([SPACE_XS, SPACE_XS])
            .width(Length::Fill)
            .into(),
    )
}
