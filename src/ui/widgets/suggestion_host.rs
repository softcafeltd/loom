//! Floats a list over the text it completes and gives the list the keys
//! that move through it, while typing goes on in the editor.

use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Element, Event, Length, Rectangle, Size, Vector, keyboard};

use crate::ui::components::menu::{Align, place};

/// The message a key stands for, given whether the list is open.
pub(crate) type SuggestionKeys<M> = fn(&keyboard::Key, keyboard::Modifiers, bool) -> Option<M>;

pub(crate) struct SuggestionHost<'a, M> {
    pub content: Element<'a, M>,
    pub list: Option<Element<'a, M>>,
    /// The completed text, from the top left of the content.
    pub anchor: Rectangle,
    pub is_typing: bool,
    pub keys: SuggestionKeys<M>,
    pub on_dismiss: M,
}

impl<M> SuggestionHost<'_, M> {
    fn widgets(&self) -> Vec<&dyn Widget<M, iced::Theme, iced::Renderer>> {
        std::iter::once(&self.content)
            .chain(self.list.as_ref())
            .map(Element::as_widget)
            .collect()
    }
}

impl<M: Clone> Widget<M, iced::Theme, iced::Renderer> for SuggestionHost<'_, M> {
    fn children(&self) -> Vec<Tree> {
        self.widgets().into_iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.widgets());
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
        if self.is_typing
            && !shell.is_event_captured()
            && let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event
            && let Some(message) = (self.keys)(key, *modifiers, self.list.is_some())
        {
            shell.publish(message);
            shell.capture_event();
            return;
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
        let (content_tree, rest) = tree.children.split_first_mut()?;
        let inner = self.content.as_widget_mut().overlay(
            content_tree,
            layout,
            renderer,
            viewport,
            translation,
        );
        let bounds = layout.bounds() + translation;
        let list = self
            .list
            .as_mut()
            .zip(rest.first_mut())
            .map(|(list, tree)| {
                overlay::Element::new(Box::new(ListOverlay {
                    list,
                    tree,
                    anchor: Rectangle {
                        x: bounds.x + self.anchor.x,
                        y: bounds.y + self.anchor.y,
                        ..self.anchor
                    },
                    on_dismiss: self.on_dismiss.clone(),
                }))
            });
        let shown: Vec<_> = inner.into_iter().chain(list).collect();
        (!shown.is_empty()).then(|| overlay::Group::with_children(shown).overlay())
    }
}

impl<'a, M: Clone + 'a> From<SuggestionHost<'a, M>> for Element<'a, M> {
    fn from(host: SuggestionHost<'a, M>) -> Self {
        Element::new(host)
    }
}

struct ListOverlay<'a, 'b, M> {
    list: &'b mut Element<'a, M>,
    tree: &'b mut Tree,
    anchor: Rectangle,
    on_dismiss: M,
}

impl<M: Clone> overlay::Overlay<M, iced::Theme, iced::Renderer> for ListOverlay<'_, '_, M> {
    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        let limits = layout::Limits::new(Size::ZERO, bounds);
        let node = self
            .list
            .as_widget_mut()
            .layout(self.tree, renderer, &limits);
        let at = place(self.anchor, node.size(), Align::Start, bounds);
        node.move_to(at)
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        let bounds = layout.bounds();
        self.list
            .as_widget()
            .draw(self.tree, renderer, theme, style, layout, cursor, &bounds);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
    ) {
        let bounds = layout.bounds();
        self.list.as_widget_mut().update(
            self.tree, event, layout, cursor, renderer, clipboard, shell, &bounds,
        );
        let is_press = matches!(event, Event::Mouse(mouse::Event::ButtonPressed(_)));
        if is_press && !cursor.is_over(bounds) {
            shell.publish(self.on_dismiss.clone());
        }
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let bounds = layout.bounds();
        self.list
            .as_widget()
            .mouse_interaction(self.tree, layout, cursor, &bounds, renderer)
    }
}
