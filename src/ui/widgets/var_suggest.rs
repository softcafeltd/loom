use std::borrow::Cow;
use std::rc::Rc;

use iced::advanced::text::{self, Renderer as _};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{
    Clipboard, Layout, Renderer as _, Shell, Widget, clipboard, layout, mouse, overlay, renderer,
};
use iced::keyboard::{self, Key, Modifiers, key::Named};
use iced::widget::text_input;
use iced::{Border, Color, Element, Event, Length, Pixels, Point, Rectangle, Size, Vector, window};
use iced_code_editor::CodeEditor;

use crate::ui::components::menu::{Align, place};
use crate::ui::theme::{MONO, Tokens};

type Paragraph = <iced::Renderer as text::Renderer>::Paragraph;

const SHOWN: usize = 8;
const ROW: f32 = 28.0;
const WIDTH: f32 = 340.0;
const PAD: f32 = 4.0;
const NAME_SIZE: f32 = 12.0;
const DETAIL_SIZE: f32 = 11.0;
const DETAIL_CHARS: usize = 34;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VarItem {
    pub name: String,
    pub detail: String,
    pub value: Option<String>,
}

pub(crate) enum Source<'a> {
    Input(Cow<'a, str>),
    Text(&'a iced::widget::text_editor::Content),
    Code(&'a CodeEditor),
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ListStyle {
    pub background: Color,
    pub border: Color,
    pub highlight: Color,
    pub name: Color,
    pub detail: Color,
}

impl ListStyle {
    pub(crate) fn of(t: &Tokens) -> Self {
        Self {
            background: t.surface,
            border: Color {
                a: 0.35,
                ..t.text_muted
            },
            highlight: Color {
                a: 0.16,
                ..t.accent
            },
            name: t.text,
            detail: t.text_muted,
        }
    }
}

pub(crate) fn var_suggest<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    source: Source<'a>,
    items: Rc<[VarItem]>,
    style: ListStyle,
) -> Element<'a, M> {
    Element::new(VarSuggest {
        content: content.into(),
        source,
        items,
        style,
    })
}

pub(crate) struct Suggest {
    pub items: Rc<[VarItem]>,
    pub style: ListStyle,
}

impl Suggest {
    pub(crate) fn input<'a, M: 'a>(
        &self,
        value: impl Into<Cow<'a, str>>,
        content: impl Into<Element<'a, M>>,
    ) -> Element<'a, M> {
        self.wrap(Source::Input(value.into()), content)
    }

    pub(crate) fn wrap<'a, M: 'a>(
        &self,
        source: Source<'a>,
        content: impl Into<Element<'a, M>>,
    ) -> Element<'a, M> {
        var_suggest(content, source, Rc::clone(&self.items), self.style)
    }
}

impl Suggest {
    /// Leaves out `name`, which a variable's own value cannot refer to.
    pub(crate) fn without(&self, name: &str) -> Self {
        Self {
            items: self
                .items
                .iter()
                .filter(|item| item.name != name)
                .cloned()
                .collect(),
            style: self.style,
        }
    }
}

struct VarSuggest<'a, M> {
    content: Element<'a, M>,
    source: Source<'a>,
    items: Rc<[VarItem]>,
    style: ListStyle,
}

#[derive(Debug, Default)]
struct State {
    selected: usize,
    typed: String,
    dismissed: Option<String>,
    picked: Option<usize>,
}

struct Caret {
    before: String,
    after: String,
    anchor: Option<Rectangle>,
}

struct Open {
    before: String,
    typed: String,
    after: String,
    matches: Vec<usize>,
    anchor: Option<Rectangle>,
}

fn matching(typed: &str, items: &[VarItem]) -> Vec<usize> {
    let names = items.iter().map(|item| item.name.as_str());
    let exact = names.clone().find(|name| name.eq_ignore_ascii_case(typed));
    exact
        .into_iter()
        .chain(loom_core::template::completions(typed, names, SHOWN))
        .take(SHOWN)
        .filter_map(|name| items.iter().position(|item| item.name == name))
        .collect()
}

fn completion(typed: &str, name: &str, after: &str) -> (usize, String) {
    let closing = after.chars().take_while(|c| *c == '}').count().min(2);
    let kept = name.starts_with(typed);
    let rest = if kept { &name[typed.len()..] } else { name };
    let replaced = if kept { 0 } else { typed.chars().count() };
    (replaced, format!("{rest}{}", &"}}"[closing..]))
}

fn input_state(tree: &Tree) -> Option<&text_input::State<Paragraph>> {
    if tree.tag == tree::Tag::of::<text_input::State<Paragraph>>() {
        return Some(tree.state.downcast_ref());
    }
    tree.children.iter().find_map(input_state)
}

fn split_at_column(line: &str, column: usize) -> (String, String) {
    (
        line.chars().take(column).collect(),
        line.chars().skip(column).collect(),
    )
}

impl<M> VarSuggest<'_, M> {
    fn caret(&self, content: &Tree) -> Option<Caret> {
        match &self.source {
            Source::Input(value) => {
                let state = input_state(content).filter(|state| state.is_focused())?;
                let value = text_input::Value::new(value);
                let text_input::cursor::State::Index(index) = state.cursor().state(&value) else {
                    return None;
                };
                let before = value.until(index).to_string();
                let after = value.to_string()[before.len()..].to_owned();
                Some(Caret {
                    before,
                    after,
                    anchor: None,
                })
            }
            Source::Text(editor) => {
                let cursor = editor.cursor().position;
                let line = editor.line(cursor.line)?;
                let column = line
                    .text
                    .get(..cursor.column)
                    .map_or(cursor.column, |before| before.chars().count());
                let (before, after) = split_at_column(&line.text, column);
                Some(Caret {
                    before,
                    after,
                    anchor: None,
                })
            }
            Source::Code(editor) => {
                if !editor.is_focused() {
                    return None;
                }
                let (line, column) = editor.cursor_position();
                let (before, after) = split_at_column(editor.line_text(line)?, column);
                let anchor = editor.span_rect(line, column.saturating_sub(1), column);
                Some(Caret {
                    before,
                    after,
                    anchor,
                })
            }
        }
    }

    fn open(&self, tree: &Tree) -> Option<Open> {
        let state = tree.state.downcast_ref::<State>();
        let caret = self.caret(tree.children.first()?)?;
        let typed = loom_core::template::open_placeholder(&caret.before)?.to_owned();
        if state.dismissed.as_ref() == Some(&caret.before) {
            return None;
        }
        Some(Open {
            matches: matching(&typed, &self.items),
            typed,
            before: caret.before,
            after: caret.after,
            anchor: caret.anchor,
        })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "they are what Widget::update is given"
    )]
    fn accept(
        &mut self,
        tree: &mut Tree,
        open: &Open,
        item: usize,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let Some(name) = self.items.get(item).map(|item| item.name.clone()) else {
            return;
        };
        let (replaced, insert) = completion(&open.typed, &name, &open.after);
        if open.after.starts_with('}') {
            let kept = open.before.strip_suffix(open.typed.as_str()).unwrap_or("");
            tree.state.downcast_mut::<State>().dismissed = Some(format!("{kept}{name}"));
        }
        let mut events = Vec::new();
        for _ in 0..replaced {
            events.push(pressed(
                Key::Named(Named::Backspace),
                None,
                Modifiers::empty(),
            ));
        }
        if matches!(self.source, Source::Input(_)) && replaced == 0 {
            events.push(Event::Keyboard(keyboard::Event::ModifiersChanged(
                Modifiers::COMMAND,
            )));
            events.push(pressed(
                Key::Character("v".into()),
                None,
                Modifiers::COMMAND,
            ));
            events.push(released(Key::Character("v".into())));
            events.push(Event::Keyboard(keyboard::Event::ModifiersChanged(
                Modifiers::empty(),
            )));
        } else {
            for c in insert.chars() {
                let text = c.to_string();
                events.push(pressed(
                    Key::Character(text.as_str().into()),
                    Some(text.as_str()),
                    Modifiers::empty(),
                ));
            }
        }
        let mut pasted = Pasted(insert);
        let cursor = mouse::Cursor::Unavailable;
        for event in &events {
            self.content.as_widget_mut().update(
                &mut tree.children[0],
                event,
                layout,
                cursor,
                renderer,
                &mut pasted,
                shell,
                viewport,
            );
        }
        shell.capture_event();
        shell.request_redraw();
    }
}

struct Pasted(String);

impl Clipboard for Pasted {
    fn read(&self, _kind: clipboard::Kind) -> Option<String> {
        Some(self.0.clone())
    }

    fn write(&mut self, _kind: clipboard::Kind, _contents: String) {}
}

fn pressed(key: Key, text: Option<&str>, modifiers: Modifiers) -> Event {
    Event::Keyboard(keyboard::Event::KeyPressed {
        modified_key: key.clone(),
        key,
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers,
        text: text.map(Into::into),
        repeat: false,
    })
}

fn released(key: Key) -> Event {
    Event::Keyboard(keyboard::Event::KeyReleased {
        modified_key: key.clone(),
        key,
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers: Modifiers::COMMAND,
    })
}

impl<M> Widget<M, iced::Theme, iced::Renderer> for VarSuggest<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if let Some(open) = self.open(tree) {
            let state = tree.state.downcast_mut::<State>();
            if state.typed != open.typed {
                state.typed.clone_from(&open.typed);
                state.selected = 0;
            }
            let is_frame = matches!(event, Event::Window(window::Event::RedrawRequested(_)));
            if !is_frame && let Some(item) = state.picked.take() {
                self.accept(tree, &open, item, layout, renderer, shell, viewport);
            } else if let Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(key),
                modifiers,
                ..
            }) = event
                && modifiers.is_empty()
                && !shell.is_event_captured()
            {
                let count = open.matches.len();
                let selected = state.selected.min(count.saturating_sub(1));
                match key {
                    Named::Escape => state.dismissed = Some(open.before.clone()),
                    Named::ArrowDown if count > 0 => state.selected = (selected + 1) % count,
                    Named::ArrowUp if count > 0 => {
                        state.selected = (selected + count - 1) % count;
                    }
                    Named::Enter | Named::Tab if count > 0 => {
                        let item = open.matches[selected];
                        self.accept(tree, &open, item, layout, renderer, shell, viewport);
                        return;
                    }
                    _ => {
                        return self.content.as_widget_mut().update(
                            &mut tree.children[0],
                            event,
                            layout,
                            cursor,
                            renderer,
                            clipboard,
                            shell,
                            viewport,
                        );
                    }
                }
                shell.capture_event();
                shell.request_redraw();
                return;
            }
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, iced::Theme, iced::Renderer>> {
        let open = self.open(tree);
        let bounds = layout.bounds() + translation;
        let style = self.style;
        let items = Rc::clone(&self.items);
        let state = tree.state.downcast_mut::<State>();
        let inner = self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        );
        let list = open.map(|open| {
            let anchor = open.anchor.map_or(bounds, |line| Rectangle {
                x: bounds.x + line.x,
                y: bounds.y + line.y,
                ..line
            });
            overlay::Element::new(Box::new(List {
                items,
                matches: open.matches,
                anchor,
                style,
                state,
            }))
        });
        let shown: Vec<_> = inner.into_iter().chain(list).collect();
        (!shown.is_empty()).then(|| overlay::Group::with_children(shown).overlay())
    }
}

struct List<'b> {
    items: Rc<[VarItem]>,
    matches: Vec<usize>,
    anchor: Rectangle,
    style: ListStyle,
    state: &'b mut State,
}

impl List<'_> {
    fn row_at(&self, bounds: Rectangle, at: Point) -> Option<usize> {
        if !bounds.contains(at) {
            return None;
        }
        (0..self.matches.len()).find(|row| {
            let top = bounds.y + PAD + *row as f32 * ROW;
            (top..top + ROW).contains(&at.y)
        })
    }
}

impl<M> overlay::Overlay<M, iced::Theme, iced::Renderer> for List<'_> {
    fn layout(&mut self, _renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        let rows = self.matches.len().max(1);
        let size = Size::new(WIDTH, rows as f32 * ROW + 2.0 * PAD);
        let at = place(self.anchor, size, Align::Start, bounds);
        layout::Node::new(size).move_to(at)
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
    ) {
        let Some(row) = cursor
            .position()
            .and_then(|at| self.row_at(layout.bounds(), at))
        else {
            return;
        };
        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. }) if self.state.selected != row => {
                self.state.selected = row;
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                self.state.picked = Some(self.matches[row]);
                shell.capture_event();
                shell.request_redraw();
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
    ) {
        let bounds = layout.bounds();
        renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: Border {
                    color: self.style.border,
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..renderer::Quad::default()
            },
            self.style.background,
        );
        let line = |content: String, size: f32, font, align_x| text::Text {
            content,
            bounds: Size::new(WIDTH, ROW),
            size: Pixels(size),
            line_height: text::LineHeight::default(),
            font,
            align_x,
            align_y: iced::alignment::Vertical::Center,
            shaping: text::Shaping::Advanced,
            wrapping: text::Wrapping::None,
        };
        if self.matches.is_empty() {
            renderer.fill_text(
                line(
                    "No variables".to_owned(),
                    NAME_SIZE,
                    iced::Font::default(),
                    text::Alignment::Left,
                ),
                Point::new(bounds.x + 10.0, bounds.y + PAD + ROW / 2.0),
                self.style.detail,
                bounds,
            );
        }
        for (row, item) in self.matches.iter().enumerate() {
            let top = bounds.y + PAD + row as f32 * ROW;
            let area = Rectangle {
                x: bounds.x + PAD,
                y: top,
                width: bounds.width - 2.0 * PAD,
                height: ROW,
            };
            if row == self.state.selected.min(self.matches.len() - 1) {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: area,
                        border: Border {
                            radius: 5.0.into(),
                            ..Border::default()
                        },
                        ..renderer::Quad::default()
                    },
                    self.style.highlight,
                );
            }
            let item = &self.items[*item];
            let middle = top + ROW / 2.0;
            let name_area = Rectangle {
                width: area.width * 0.5,
                ..area
            };
            renderer.fill_text(
                line(item.name.clone(), NAME_SIZE, MONO, text::Alignment::Left),
                Point::new(area.x + 6.0, middle),
                self.style.name,
                name_area,
            );
            let detail = item.detail.chars().take(DETAIL_CHARS).collect();
            renderer.fill_text(
                line(
                    detail,
                    DETAIL_SIZE,
                    iced::Font::default(),
                    text::Alignment::Right,
                ),
                Point::new(area.x + area.width - 6.0, middle),
                self.style.detail,
                area,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(names: &[&str]) -> Vec<VarItem> {
        names
            .iter()
            .map(|name| VarItem {
                value: None,
                name: (*name).to_owned(),
                detail: String::new(),
            })
            .collect()
    }

    #[test]
    fn a_pick_finishes_the_placeholder_without_doubling_braces() {
        assert_eq!(completion("ba", "base_url", ""), (0, "se_url}}".to_owned()));
        assert_eq!(completion("", "token", "}}"), (0, "token".to_owned()));
        assert_eq!(completion("", "token", "}/x"), (0, "token}".to_owned()));
        assert_eq!(
            completion("url", "base_url", ""),
            (3, "base_url}}".to_owned())
        );
    }

    #[test]
    fn names_that_start_with_the_typed_text_come_first() {
        let items = items(&["my_url", "url", "urlencoded", "other"]);
        assert_eq!(matching("url", &items), vec![1, 2, 0]);
        assert_eq!(matching("zzz", &items), Vec::<usize>::new());
    }
}

#[cfg(test)]
mod window_tests {
    use iced::advanced::widget::operation::focusable;
    use iced::time::Instant;
    use iced::{
        Event, Point, keyboard::Key, keyboard::Modifiers, keyboard::key::Named, mouse, widget::Id,
        window,
    };

    use super::{pressed, released};
    use crate::app::AppState;
    use crate::domain::environment::AppEnvironment;
    use crate::domain::request::BodyType;
    use crate::message::SidebarMsg;
    use crate::message::SidebarPanel;
    use crate::message::{Message, RequestMsg, RequestTab};
    use crate::test_support::TempDir;
    use crate::test_window::TestWindow;
    use crate::ui::request::url_bar::URL_EDITOR_ID;

    fn app() -> (TempDir, AppState) {
        let dir = TempDir::new("variable-suggestions");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state.environments = vec![AppEnvironment {
            id: "env".into(),
            name: "env".into(),
            variables: [("base_url", "https://a.test"), ("token", "t")]
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
            is_active: true,
            ..Default::default()
        }];
        (dir, state)
    }

    fn feed(window: &mut TestWindow, state: &mut AppState, events: &[Event]) {
        for message in window.input(state, Point::new(2.0, 2.0), events) {
            let task = crate::app::update::update(state, message);
            for follow_up in window.run(state, task) {
                let _ = crate::app::update::update(state, follow_up);
            }
        }
    }

    fn typed(window: &mut TestWindow, state: &mut AppState, text: &str) {
        for c in text.chars() {
            let text = c.to_string();
            let key = Key::Character(text.as_str().into());
            feed(
                window,
                state,
                &[
                    pressed(key.clone(), Some(&text), Modifiers::empty()),
                    released(key),
                ],
            );
        }
    }

    fn key(window: &mut TestWindow, state: &mut AppState, named: Named) {
        feed(
            window,
            state,
            &[pressed(Key::Named(named), None, Modifiers::empty())],
        );
    }

    fn focus(window: &mut TestWindow, state: &AppState, id: Id) {
        let _ = window.run(state, iced::advanced::widget::operate(focusable::focus(id)));
    }

    #[test]
    fn enter_types_the_chosen_name_into_the_url_bar() {
        let (_dir, mut state) = app();
        let mut window = TestWindow::new();
        focus(&mut window, &state, Id::new(URL_EDITOR_ID));
        typed(&mut window, &mut state, "{{ba");
        window.save(&state, "variables-url");
        key(&mut window, &mut state, Named::Enter);
        assert_eq!(state.tabs.active_tab().url, "{{base_url}}");
    }

    #[test]
    fn a_pick_goes_into_a_single_line_input() {
        let reached = (1..20).any(|steps| {
            let (_dir, mut state) = app();
            let _ = crate::app::update::update(
                &mut state,
                Message::Request(RequestMsg::UrlChanged("https://a.test/?q=x".into())),
            );
            let mut window = TestWindow::new();
            focus(&mut window, &state, Id::new(URL_EDITOR_ID));
            for _ in 0..steps {
                let _ = window.run(&state, iced::widget::operation::focus_next());
            }
            typed(&mut window, &mut state, "{{to");
            window.save(&state, "variables-input");
            key(&mut window, &mut state, Named::Enter);
            state.tabs.active_tab().params[0].value == "x{{token}}"
        });
        assert!(reached, "no focus step reached the parameter value");
    }

    fn click(window: &mut TestWindow, state: &mut AppState, at: Point) {
        for event in [
            mouse::Event::CursorMoved { position: at },
            mouse::Event::ButtonPressed(mouse::Button::Left),
            mouse::Event::ButtonReleased(mouse::Button::Left),
        ] {
            for message in window.input(state, at, &[Event::Mouse(event)]) {
                let task = crate::app::update::update(state, message);
                for follow_up in window.run(state, task) {
                    let _ = crate::app::update::update(state, follow_up);
                }
            }
        }
        feed(
            window,
            state,
            &[Event::Window(
                window::Event::RedrawRequested(Instant::now()),
            )],
        );
    }

    #[test]
    fn a_click_picks_a_name() {
        let (_dir, mut state) = app();
        let mut window = TestWindow::new();
        focus(&mut window, &state, Id::new(URL_EDITOR_ID));
        typed(&mut window, &mut state, "{{to");
        click(&mut window, &mut state, Point::new(450.0, 128.0));
        assert_eq!(state.tabs.active_tab().url, "{{token}}");
    }

    #[test]
    fn a_pick_goes_into_the_body_editor() {
        let (_dir, mut state) = app();
        let tab = state.tabs.active_tab_mut();
        tab.active_request_tab = RequestTab::Body;
        tab.revealed = true;
        tab.body_type = BodyType::Text;
        let mut window = TestWindow::new();
        click(&mut window, &mut state, Point::new(450.0, 320.0));
        typed(&mut window, &mut state, "{{to");
        window.save(&state, "variables-body");
        key(&mut window, &mut state, Named::Enter);
        assert_eq!(state.tabs.active_tab().body_editor.content(), "{{token}}");
    }

    #[test]
    fn a_variable_value_can_name_another_variable() {
        let reached = (1..40).any(|steps| {
            let (_dir, mut state) = app();
            state.environments[0]
                .variables
                .insert("api".into(), String::new());
            state.sidebar.panel = SidebarPanel::Environments;
            let _ = crate::app::update::update(
                &mut state,
                Message::Sidebar(SidebarMsg::EnvironmentToggleEdit("env".into())),
            );
            let mut window = TestWindow::new();
            for _ in 0..steps {
                let _ = window.run(&state, iced::widget::operation::focus_next());
            }
            typed(&mut window, &mut state, "{{ba");
            window.save(&state, "variables-environment");
            key(&mut window, &mut state, Named::Enter);
            state
                .sidebar
                .env_edit_rows
                .iter()
                .any(|(name, value)| name == "api" && value == "{{base_url}}")
        });
        assert!(reached, "no focus step reached the value of the variable");
    }
}
