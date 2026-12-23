use std::sync::LazyLock;

use iced::advanced::widget::operation::Focusable;
use iced::advanced::widget::{Id, Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::keyboard::{self, Key, key::Named};
use iced::{Border, Color, Element, Event, Length, Rectangle, Shadow, Size, Vector};

use crate::ui::theme::{FOCUS_RING, Tokens};

static ID: LazyLock<Id> = LazyLock::new(|| Id::new("key-target"));

pub(crate) fn is_key_target(id: Option<&Id>) -> bool {
    id == Some(&*ID)
}

pub(crate) fn key_target<'a, M: Clone + 'a>(
    t: &Tokens,
    content: impl Into<Element<'a, M>>,
    on_press: Option<M>,
    radius: f32,
) -> Element<'a, M> {
    Element::new(KeyTarget {
        content: content.into(),
        on_press,
        ring: t.accent,
        radius,
    })
}

struct KeyTarget<'a, M> {
    content: Element<'a, M>,
    on_press: Option<M>,
    ring: Color,
    radius: f32,
}

#[derive(Default)]
struct State {
    is_focused: bool,
}

impl Focusable for State {
    fn is_focused(&self) -> bool {
        self.is_focused
    }

    fn focus(&mut self) {
        self.is_focused = true;
    }

    fn unfocus(&mut self) {
        self.is_focused = false;
    }
}

fn presses(event: &Event) -> bool {
    matches!(
        event,
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(Named::Enter | Named::Space),
            modifiers,
            ..
        }) if modifiers.is_empty()
    )
}

impl<M: Clone> Widget<M, iced::Theme, iced::Renderer> for KeyTarget<'_, M> {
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
        if self.on_press.is_some() {
            operation.focusable(
                Some(&ID),
                layout.bounds(),
                tree.state.downcast_mut::<State>(),
            );
        }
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
        let state = tree.state.downcast_mut::<State>();
        if state.is_focused {
            if let Event::Mouse(mouse::Event::ButtonPressed(_)) = event {
                state.is_focused = false;
                shell.request_redraw();
            }
            if presses(event)
                && !shell.is_event_captured()
                && let Some(message) = &self.on_press
            {
                shell.publish(message.clone());
                shell.capture_event();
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
        if !tree.state.downcast_ref::<State>().is_focused {
            return;
        }
        renderer::Renderer::with_layer(renderer, *viewport, |renderer| {
            renderer::Renderer::fill_quad(
                renderer,
                renderer::Quad {
                    bounds: layout.bounds(),
                    border: Border {
                        color: self.ring,
                        width: FOCUS_RING,
                        radius: self.radius.into(),
                    },
                    shadow: Shadow::default(),
                    snap: true,
                },
                Color::TRANSPARENT,
            );
        });
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
mod tests {
    use iced::Point;
    use iced::keyboard::{Location, Modifiers, key};

    use super::*;
    use crate::message::{Message, PaletteMsg, SidebarMsg, SidebarPanel};
    use crate::test_support::TempDir;
    use crate::test_window::TestWindow;
    use crate::ui::widgets::focus_nav::focus_next;

    const TAB_PRESSES: usize = 24;

    fn press(key: Key, modifiers: Modifiers) -> Event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        })
    }

    #[test]
    fn tab_reaches_every_sidebar_panel_and_enter_opens_it() {
        let dir = TempDir::new("key-target");
        let state = crate::app::scratch_state(dir.path().to_path_buf());
        let mut window = TestWindow::new();
        let enter = press(Key::Named(Named::Enter), Modifiers::empty());
        let mut opened = Vec::new();
        for _ in 0..TAB_PRESSES {
            window.run(&state, focus_next());
            let sent = window.input(&state, Point::ORIGIN, std::slice::from_ref(&enter));
            opened.extend(sent.into_iter().filter_map(|message| match message {
                Message::Sidebar(SidebarMsg::PanelSelected(panel)) => Some(panel),
                _ => None,
            }));
        }
        for panel in [
            SidebarPanel::Collections,
            SidebarPanel::History,
            SidebarPanel::Environments,
            SidebarPanel::Mocks,
            SidebarPanel::Git,
        ] {
            assert!(opened.contains(&panel), "{panel:?} is out of reach");
        }
    }

    #[test]
    fn a_focused_button_leaves_shortcuts_alone() {
        let dir = TempDir::new("key-target-shortcut");
        let state = crate::app::scratch_state(dir.path().to_path_buf());
        let mut window = TestWindow::new();
        window.run(&state, focus_next());
        let search = press(Key::Character("k".into()), Modifiers::COMMAND);
        let sent = window.input(&state, Point::ORIGIN, &[search]);
        assert!(
            sent.iter()
                .any(|message| matches!(message, Message::Palette(PaletteMsg::Open))),
            "{sent:?}"
        );
    }
}
