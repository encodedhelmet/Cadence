// SPDX-License-Identifier: GPL-3.0-only

//! A vertical list that only builds the rows in view.
//!
//! libcosmic's own lists build a widget for every item, which is too slow for a library of ten
//! thousand tracks. All rows here share one height, so the rows in view follow from the scroll
//! offset alone. Place it inside a vertical `scrollable`.

use cosmic::iced::advanced::layout::{Limits, Node};
use cosmic::iced::advanced::widget::{Operation, Tree, tree};
use cosmic::iced::advanced::{Clipboard, Layout, Shell, Widget, overlay, renderer};
use cosmic::iced::{Event, Length, Rectangle, Size, Vector, mouse, touch, window};
use cosmic::{Element, Renderer, Theme};
use std::ops::Range;

/// Rows built beyond each edge of the viewport.
const OVERSCAN: usize = 4;

pub struct VirtualList<'a, Message> {
    len: usize,
    row_height: f32,
    build: Box<dyn Fn(usize) -> Element<'a, Message> + 'a>,
    on_scroll: Option<fn(Range<usize>) -> Message>,
    /// The built rows, for the range held in `State`.
    rows: Vec<Element<'a, Message>>,
}

#[derive(Default)]
struct State {
    range: Range<usize>,
}

impl<'a, Message> VirtualList<'a, Message> {
    pub fn new(
        len: usize,
        row_height: f32,
        build: impl Fn(usize) -> Element<'a, Message> + 'a,
    ) -> Self {
        Self {
            len,
            row_height,
            build: Box::new(build),
            on_scroll: None,
            rows: Vec::new(),
        }
    }

    /// The message to send when other rows come into view, or close to it.
    pub fn on_scroll(mut self, on_scroll: fn(Range<usize>) -> Message) -> Self {
        self.on_scroll = Some(on_scroll);
        self
    }

    /// The rows to build so that `viewport` is covered, given the top of the list.
    fn range_in(&self, top: f32, viewport: &Rectangle) -> Range<usize> {
        let first = ((viewport.y - top) / self.row_height).floor().max(0.0) as usize;
        let last = ((viewport.y + viewport.height - top) / self.row_height)
            .ceil()
            .max(0.0) as usize;
        let start = first.saturating_sub(OVERSCAN).min(self.len);
        start..(last + OVERSCAN).clamp(start, self.len)
    }

    /// Build the rows of `range`, keeping the widget state of those already built.
    fn rebuild(&mut self, tree: &mut Tree, range: Range<usize>) {
        let state = tree.state.downcast_mut::<State>();
        let old = std::mem::replace(&mut state.range, range.clone());
        let mut old_trees: Vec<Option<Tree>> = std::mem::take(&mut tree.children)
            .into_iter()
            .map(Some)
            .collect();

        self.rows = range.clone().map(|index| (self.build)(index)).collect();
        tree.children = range
            .zip(&mut self.rows)
            .map(|(index, row)| {
                let kept = index
                    .checked_sub(old.start)
                    .and_then(|i| old_trees.get_mut(i))
                    .and_then(Option::take);
                let mut child = kept.unwrap_or_else(|| Tree::new(&*row));
                child.diff(row);
                child
            })
            .collect();
    }
}

impl<Message> Widget<Message, Theme, Renderer> for VirtualList<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn diff(&mut self, tree: &mut Tree) {
        let Range { start, end } = tree.state.downcast_ref::<State>().range;
        let start = start.min(self.len);
        self.rebuild(tree, start..end.clamp(start, self.len));
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) -> Node {
        let start = tree.state.downcast_ref::<State>().range.start;
        let row_size = Size::new(limits.max().width, self.row_height);
        let row_limits = Limits::new(row_size, row_size);
        let nodes = self
            .rows
            .iter_mut()
            .zip(&mut tree.children)
            .enumerate()
            .map(|(i, (row, tree))| {
                row.as_widget_mut()
                    .layout(tree, renderer, &row_limits)
                    .move_to((0.0, (start + i) as f32 * self.row_height))
            })
            .collect();
        Node::with_children(
            Size::new(row_size.width, self.len as f32 * self.row_height),
            nodes,
        )
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if let Event::Window(window::Event::RedrawRequested(_)) = event {
            let range = self.range_in(layout.bounds().y, viewport);
            if range != tree.state.downcast_ref::<State>().range {
                if let Some(on_scroll) = self.on_scroll {
                    shell.publish(on_scroll(range.clone()));
                }
                self.rebuild(tree, range);
                // The nodes in `layout` belong to the previous rows.
                shell.invalidate_layout();
                shell.request_redraw();
                return;
            }
        }
        for ((row, tree), layout) in self
            .rows
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            row.as_widget_mut().update(
                tree, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        for ((row, tree), layout) in self.rows.iter().zip(&tree.children).zip(layout.children()) {
            if layout.bounds().intersects(viewport) {
                row.as_widget()
                    .draw(tree, renderer, theme, style, layout, cursor, viewport);
            }
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.rows
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((row, tree), layout)| {
                row.as_widget()
                    .mouse_interaction(tree, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        for ((row, tree), layout) in self
            .rows
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            row.as_widget_mut()
                .operate(tree, layout, renderer, operation);
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let children: Vec<_> = self
            .rows
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
            .filter_map(|((row, tree), layout)| {
                row.as_widget_mut()
                    .overlay(tree, layout, renderer, viewport, translation)
            })
            .collect();
        (!children.is_empty()).then(|| {
            overlay::Element::new(Box::new(RowOverlays(overlay::Group::with_children(
                children,
            ))))
        })
    }
}

/// The overlays of the rows, which keep presses on a menu from the rows below.
///
/// libcosmic's context menu closes as soon as it sees a press while it is open. Its overlay is then
/// gone before the button is released, still takes the button to be held when it opens again, and
/// ignores the pointer. Without the press, the overlay closes the menu on release instead.
struct RowOverlays<'a, Message>(overlay::Group<'a, Message, Theme, Renderer>);

impl<Message> overlay::Overlay<Message, Theme, Renderer> for RowOverlays<'_, Message> {
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> Node {
        self.0.layout(renderer, bounds)
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        self.0
            .update(event, layout, cursor, renderer, clipboard, shell);
        // Menus claim the pointer everywhere in the window, tooltips nowhere.
        if self.mouse_interaction(layout, cursor, renderer) == mouse::Interaction::None {
            return;
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. }) => shell.capture_event(),
            // Menus do not ask for this when they close.
            Event::Mouse(mouse::Event::ButtonReleased(_))
            | Event::Touch(touch::Event::FingerLifted { .. }) => shell.request_redraw(),
            _ => (),
        }
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        self.0.draw(renderer, theme, style, layout, cursor);
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.0.mouse_interaction(layout, cursor, renderer)
    }

    fn operate(&mut self, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.0.operate(layout, renderer, operation);
    }

    fn overlay<'a>(
        &'a mut self,
        layout: Layout<'a>,
        renderer: &Renderer,
    ) -> Option<overlay::Element<'a, Message, Theme, Renderer>> {
        overlay::Overlay::overlay(&mut self.0, layout, renderer)
    }

    fn index(&self) -> f32 {
        self.0.index()
    }
}

impl<'a, Message: 'a> From<VirtualList<'a, Message>> for Element<'a, Message> {
    fn from(list: VirtualList<'a, Message>) -> Self {
        Element::new(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cosmic::iced::advanced::{clipboard, renderer::Headless};
    use cosmic::iced::runtime::user_interface::{Cache, UserInterface};
    use cosmic::iced::{Font, Pixels, Point};
    use cosmic::widget::{self, menu};
    use mouse::Button::{Left, Right};
    use mouse::Event::{ButtonPressed, ButtonReleased, CursorMoved};

    const WIDTH: u16 = 100;
    const SIZE: Size = Size::new(400.0, 400.0);

    fn list() -> Element<'static, &'static str> {
        VirtualList::new(3, 100.0, |_| {
            let button = |label, message| {
                menu::menu_button(vec![widget::text::body(label).into()]).on_press_maybe(message)
            };
            let entry = Element::from(button("Entry", Some("entry")));
            let folder = widget::RcElementWrapper::new(button("Folder", None).into());
            let items = vec![menu::Tree::with_children(folder, vec![entry])];
            let row = widget::space::horizontal().height(Length::Fill);
            widget::context_menu(row, Some(items))
                .item_width(menu::ItemWidth::Uniform(WIDTH))
                .into()
        })
        .into()
    }

    /// Runs the list the way the application does: each event is handled before the next arrives.
    struct Window {
        cache: Option<Cache>,
        renderer: Renderer,
        cursor: Point,
        messages: Vec<&'static str>,
    }

    impl Window {
        fn send(&mut self, event: Event) {
            let redraw = window::Event::RedrawRequested(std::time::Instant::now());
            for event in [event, Event::Window(redraw)] {
                let cache = self.cache.take().unwrap();
                let mut ui = UserInterface::build(list(), SIZE, cache, &mut self.renderer);
                let _ = ui.update(
                    &[event],
                    mouse::Cursor::Available(self.cursor),
                    &mut self.renderer,
                    &mut clipboard::Null,
                    &mut self.messages,
                );
                self.cache = Some(ui.into_cache());
            }
        }

        fn click(&mut self, button: mouse::Button, x: f32, y: f32) {
            self.hover(x, y);
            self.send(Event::Mouse(ButtonPressed(button)));
            self.send(Event::Mouse(ButtonReleased(button)));
        }

        fn hover(&mut self, x: f32, y: f32) {
            self.cursor = Point::new(x, y);
            let position = self.cursor;
            self.send(Event::Mouse(CursorMoved { position }));
        }
    }

    #[tokio::test]
    async fn submenus_open_again_after_a_click_outside() {
        let renderer = Renderer::new(Font::default(), Pixels(14.0), Some("tiny-skia")).await;
        let mut window = Window {
            cache: Some(Cache::new()),
            renderer: renderer.unwrap(),
            cursor: Point::ORIGIN,
            messages: Vec::new(),
        };
        window.hover(20.0, 50.0);
        for opened in 1..=3 {
            window.click(Right, 20.0, 50.0);
            window.hover(40.0, 60.0);
            window.click(Left, 40.0 + f32::from(WIDTH), 60.0);
            assert_eq!(window.messages.len(), opened);

            window.click(Right, 20.0, 50.0);
            window.click(Left, 350.0, 350.0);
        }
    }
}
