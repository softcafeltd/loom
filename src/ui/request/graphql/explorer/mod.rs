//! The types and fields of an endpoint, to read and to add to the query.

use iced::widget::{Space, button, column, container, row, text, text_input};
use iced::{Alignment, Element, Length};
use loom_graphql::{Field, InputValue, RootKind, Schema, Type, TypeRef};

use crate::message::{GraphqlMsg, Message};
use crate::state::graphql::{Found, GraphqlPanel, can_ask_for_fields};
use crate::ui::components::button::{Size, Variant, button as text_button};
use crate::ui::components::icon_button::{IconSize, icon_button};
use crate::ui::components::{field, scroll, tooltip};
use crate::ui::icons;
use crate::ui::theme::{
    CONTROL_SM, LINE_SM, MONO, SPACE_LG, SPACE_MD, SPACE_XS, TEXT_CAPTION, TEXT_SM, Tokens,
    UI_FONT_MEDIUM, line,
};

const MAX_ROWS: usize = 200;

pub(super) fn view<'a>(panel: &'a GraphqlPanel, t: &'a Tokens) -> Element<'a, Message> {
    let Some(schema) = panel.schema() else {
        return empty(t);
    };
    let search = text_input("Find a type or field", &panel.search.text)
        .on_input(|text| Message::Graphql(GraphqlMsg::SearchChanged(text)))
        .size(TEXT_SM)
        .padding([SPACE_XS, SPACE_MD])
        .style(move |_, status| field::field(t, status));
    let content = if !panel.search.text.trim().is_empty() {
        found(panel, schema, t)
    } else if let Some(ty) = panel.trail.last().and_then(|name| schema.get(name)) {
        type_page(ty, t)
    } else {
        roots(schema, t)
    };
    column![
        container(search).padding([SPACE_MD, SPACE_LG]),
        scroll::vertical(t, container(content).padding([0.0, SPACE_LG]))
            .width(Length::Fill)
            .height(Length::Fill),
    ]
    .into()
}

fn empty<'a>(t: &'a Tokens) -> Element<'a, Message> {
    container(note(
        "Fetch the schema, or open it from a file, to browse its types, \
         get names suggested and have the query checked.",
        t,
    ))
    .padding(SPACE_LG)
    .into()
}

fn note<'a>(words: impl text::IntoFragment<'a>, t: &'a Tokens) -> Element<'a, Message> {
    text(words)
        .size(TEXT_SM)
        .line_height(line(LINE_SM))
        .color(t.text_muted)
        .into()
}

fn heading<'a>(words: &'a str, t: &'a Tokens) -> Element<'a, Message> {
    text(words)
        .size(TEXT_SM)
        .font(UI_FONT_MEDIUM)
        .color(t.text)
        .into()
}

fn root_title(kind: RootKind) -> &'static str {
    match kind {
        RootKind::Query => "Queries",
        RootKind::Mutation => "Mutations",
        RootKind::Subscription => "Subscriptions",
    }
}

fn roots<'a>(schema: &'a Schema, t: &'a Tokens) -> Element<'a, Message> {
    let sections = RootKind::ALL.into_iter().filter_map(|kind| {
        let ty = schema.root(kind)?;
        Some(
            column![
                heading(root_title(kind), t),
                fields(&ty.name, &ty.fields, true, t)
            ]
            .spacing(SPACE_XS)
            .into(),
        )
    });
    column(sections).spacing(SPACE_LG).into()
}

fn found<'a>(panel: &'a GraphqlPanel, schema: &'a Schema, t: &'a Tokens) -> Element<'a, Message> {
    if panel.search.found.is_empty() {
        return note("No type or field has this in its name.", t);
    }
    let rows = panel.search.found.iter().map(|found| match found {
        Found::Type(name) => type_link(name, t),
        Found::Field { owner, name } => row![
            type_link(owner, t),
            text(name).font(MONO).size(TEXT_SM).color(t.text)
        ]
        .spacing(SPACE_XS)
        .align_y(Alignment::Center)
        .into(),
    });
    let more = panel
        .search
        .is_cut
        .then(|| note("There are more. Type more of the name.", t));
    let types = schema.types().count();
    column(rows)
        .push(more)
        .push(note(format!("{types} types in the schema"), t))
        .spacing(SPACE_XS)
        .into()
}

fn type_page<'a>(ty: &'a Type, t: &'a Tokens) -> Element<'a, Message> {
    let back = icon_button(t, icons::arrow_left(), IconSize::Small)
        .on_press(Message::Graphql(GraphqlMsg::WentBack));
    let title = row![
        tooltip::tooltip(t, back, "Back", None),
        text(&ty.name).font(MONO).size(TEXT_SM).color(t.text),
        text(ty.kind.label()).size(TEXT_CAPTION).color(t.text_muted),
    ]
    .spacing(SPACE_MD)
    .align_y(Alignment::Center);
    let mut page = column![title].spacing(SPACE_MD);
    if !ty.description.is_empty() {
        page = page.push(note(&ty.description, t));
    }
    if !ty.fields.is_empty() {
        page = page.push(fields(&ty.name, &ty.fields, can_ask_for_fields(ty.kind), t));
    }
    if !ty.inputs.is_empty() {
        page = page.push(column(ty.inputs.iter().map(|input| input_row(input, t))));
    }
    if !ty.values.is_empty() {
        page = page.push(
            column(ty.values.iter().map(|value| {
                let name = text(&value.name).font(MONO).size(TEXT_SM).color(t.text);
                described(
                    name.into(),
                    &value.description,
                    value.deprecated.as_deref(),
                    t,
                )
            }))
            .spacing(SPACE_MD),
        );
    }
    for (title, names) in [
        ("Can be any of", &ty.possible),
        ("Implements", &ty.interfaces),
    ] {
        if !names.is_empty() {
            let links = names.iter().map(|name| type_link(name, t));
            page = page.push(heading(title, t)).push(column(links));
        }
    }
    page.into()
}

fn fields<'a>(
    owner: &'a str,
    fields: &'a [Field],
    can_insert: bool,
    t: &'a Tokens,
) -> Element<'a, Message> {
    let rows = fields
        .iter()
        .take(MAX_ROWS)
        .map(|field| field_row(owner, field, can_insert, t));
    let hidden = fields.len().saturating_sub(MAX_ROWS);
    let more =
        (hidden > 0).then(|| note(format!("{hidden} more. Search to find them by name."), t));
    column(rows).push(more).spacing(SPACE_MD).into()
}

fn field_row<'a>(
    owner: &'a str,
    field: &'a Field,
    can_insert: bool,
    t: &'a Tokens,
) -> Element<'a, Message> {
    let color = if field.deprecated.is_some() {
        t.text_muted
    } else {
        t.text
    };
    let mut head = row![
        text(&field.name)
            .font(MONO)
            .size(TEXT_SM)
            .color(color)
            .width(Length::Shrink),
        type_of(&field.ty, t),
        Space::new().width(Length::Fill),
    ]
    .spacing(SPACE_XS)
    .align_y(Alignment::Center);
    if can_insert {
        let insert = icon_button(t, icons::plus(), IconSize::Small).on_press(Message::Graphql(
            GraphqlMsg::FieldInserted {
                owner: owner.to_owned(),
                name: field.name.clone(),
            },
        ));
        head = head.push(tooltip::tooltip(t, insert, "Add to the query", None));
    }
    let args = (!field.args.is_empty()).then(|| {
        container(column(field.args.iter().map(|arg| input_row(arg, t)))).padding([0.0, SPACE_LG])
    });
    let about = described(
        head.into(),
        &field.description,
        field.deprecated.as_deref(),
        t,
    );
    column![about].push(args).into()
}

fn input_row<'a>(input: &'a InputValue, t: &'a Tokens) -> Element<'a, Message> {
    let default = input.default.as_ref().map(|default| {
        text(format!("= {default}"))
            .font(MONO)
            .size(TEXT_CAPTION)
            .color(t.text_muted)
    });
    let head = row![
        text(&input.name)
            .font(MONO)
            .size(TEXT_SM)
            .color(t.text_muted),
        type_of(&input.ty, t),
    ]
    .push(default)
    .spacing(SPACE_XS)
    .align_y(Alignment::Center);
    described(head.into(), &input.description, None, t)
}

fn described<'a>(
    head: Element<'a, Message>,
    description: &'a str,
    deprecated: Option<&'a str>,
    t: &'a Tokens,
) -> Element<'a, Message> {
    let description = (!description.is_empty()).then(|| {
        text(description)
            .size(TEXT_CAPTION)
            .line_height(line(LINE_SM))
            .color(t.text_muted)
    });
    let deprecated = deprecated.map(|reason| {
        let words = if reason.is_empty() {
            "Deprecated".to_owned()
        } else {
            format!("Deprecated: {reason}")
        };
        text(words)
            .size(TEXT_CAPTION)
            .line_height(line(LINE_SM))
            .color(t.status.warning)
    });
    column![head].push(description).push(deprecated).into()
}

fn type_of<'a>(ty: &'a TypeRef, t: &'a Tokens) -> Element<'a, Message> {
    link(ty.to_string(), ty.base(), t)
}

fn type_link<'a>(name: &'a str, t: &'a Tokens) -> Element<'a, Message> {
    link(name.to_owned(), name, t)
}

fn link<'a>(label: String, opens: &str, t: &'a Tokens) -> Element<'a, Message> {
    button(
        container(
            text(label)
                .font(MONO)
                .size(TEXT_SM)
                .wrapping(text::Wrapping::None),
        )
        .center_y(Length::Fill),
    )
    .height(CONTROL_SM)
    .padding([0.0, SPACE_XS])
    .style(move |_, status| button::Style {
        text_color: t.accent_text,
        ..crate::ui::components::icon_button::style(t, status, false)
    })
    .on_press(Message::Graphql(GraphqlMsg::TypeOpened(opens.to_owned())))
    .into()
}

pub(super) fn toggle(is_open: bool, t: &Tokens) -> Element<'_, Message> {
    let variant = if is_open {
        Variant::Secondary
    } else {
        Variant::Ghost
    };
    text_button(t, "Explorer", variant, Size::Compact)
        .on_press(Message::Graphql(GraphqlMsg::ExplorerToggled))
        .into()
}
