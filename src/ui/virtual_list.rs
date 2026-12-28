// SPDX-License-Identifier: GPL-3.0-only

//! A vertical list that only builds the rows in view.
//!
//! libcosmic's own lists build a widget for every item, which is too slow for a library of ten
//! thousand tracks. All rows here share one height, so the rows in view follow from the scroll
//! offset alone. Place it inside a vertical `scrollable`.
//!
//! libcosmic's menus only work in a scrolled `scrollable` if they do not know that they are in
//! one: they mix up window and content coordinates, and so do not open, or open in the wrong
//! place. Rows therefore get their events and overlays in window coordinates.

use super::reorder::{Drag, Outcome, Place, Reorder};
use cosmic::iced::advanced::layout::{Limits, Node};
use cosmic::iced::advanced::widget::{Operation, Tree, tree};
use cosmic::iced::advanced::{Clipboard, Layout, Shell, Widget, overlay, renderer};
use cosmic::iced::keyboard::{self, Key, key::Named};
use cosmic::iced::{Event, Length, Point, Rectangle, Size, Vector, mouse, touch, window};
use cosmic::{Element, Renderer, Theme};
use std::cell::Cell;
use std::ops::Range;

/// Rows built beyond each edge of the viewport.
const OVERSCAN: usize = 4;

/// Menus of the same kind have the same entries, apart from what these say and do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuKind {
    /// Whether it is about all selected rows.
    pub selection: bool,
    /// Whether any of the files exists.
    pub playable: bool,
    /// How many playlists there are to choose from.
    pub playlists: usize,
}

pub struct VirtualList<'a, Message> {
    len: usize,
    row_height: f32,
    build: Box<dyn Fn(usize) -> Element<'a, Message> + 'a>,
    menu_kind: Option<Box<dyn Fn(usize) -> MenuKind + 'a>>,
    on_scroll: Option<fn(Range<usize>) -> Message>,
    reorder: Option<Reorder<'a, Message>>,
    /// The built rows, for the range held in `State`.
    rows: Vec<Element<'a, Message>>,
}

#[derive(Default)]
struct State {
    range: Range<usize>,
    /// The layouts of the built rows, relative to the list. Kept here rather than in the list's
    /// own node, as a `Layout` can only be moved by making it anew from its node.
    nodes: Vec<Node>,
    /// What the menus of the built rows are like.
    menu_kinds: Vec<MenuKind>,
    /// Whether the menu of a row was open when the overlays last had their turn.
    menu_open: Cell<bool>,
    /// Where the pointer last moved to in the window, unless something above the list took it.
    pointer: Option<Point>,
    drag: Drag,
}

impl State {
    /// The layouts of the built rows, for a list at `position`.
    fn layouts(&self, position: Point) -> impl Iterator<Item = Layout<'_>> {
        let offset = position - Point::ORIGIN;
        self.nodes
            .iter()
            .map(move |node| Layout::with_offset(offset, node))
    }
}

/// Undo the scroll offset that a `scrollable` added to the cursor.
fn cursor_in_window(cursor: mouse::Cursor, scrolled: Vector) -> mouse::Cursor {
    let convert = |position: Point| {
        // Far down, adding the offset has rounded the position. A menu opens only if the pointer
        // is not above or left of where it was clicked, so make sure to never round up.
        let error = position.y.abs() * f32::EPSILON;
        position - scrolled - Vector::new(0.0, error)
    };
    match cursor {
        // Without an offset, the position is still exact.
        _ if scrolled == Vector::ZERO => cursor,
        mouse::Cursor::Available(position) => mouse::Cursor::Available(convert(position)),
        mouse::Cursor::Levitating(position) => mouse::Cursor::Levitating(convert(position)),
        mouse::Cursor::Unavailable => cursor,
    }
}

fn is_escape(event: &Event) -> bool {
    matches!(
        event,
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(Named::Escape),
            ..
        })
    )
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
            menu_kind: None,
            on_scroll: None,
            reorder: None,
            rows: Vec::new(),
        }
    }

    /// Which entries the menu of a row has. If that changes while the menu is open, it closes:
    /// libcosmic measures the entries when it opens, and panics if their number is another later.
    pub fn menu_kind(mut self, menu_kind: impl Fn(usize) -> MenuKind + 'a) -> Self {
        self.menu_kind = Some(Box::new(menu_kind));
        self
    }

    /// The message to send when other rows come into view, or close to it.
    pub fn on_scroll(mut self, on_scroll: fn(Range<usize>) -> Message) -> Self {
        self.on_scroll = Some(on_scroll);
        self
    }

    /// Lets the user drag rows into another order.
    pub fn reorder(mut self, reorder: Reorder<'a, Message>) -> Self {
        self.reorder = Some(reorder);
        self
    }

    fn place(&self, list: Rectangle, visible: Rectangle) -> Place {
        Place {
            list,
            visible,
            row_height: self.row_height,
            len: self.len,
        }
    }

    /// Shows an event to the drag before the rows get it. `cursor` is in window coordinates.
    fn drag(
        &self,
        state: &mut State,
        event: &Event,
        place: &Place,
        cursor: mouse::Cursor,
        shell: &mut Shell<'_, Message>,
    ) -> Outcome<Message> {
        let Some(reorder) = &self.reorder else {
            return Outcome::Pass;
        };
        if let Event::Mouse(mouse::Event::CursorMoved { position }) = event {
            state.pointer = Some(*position);
        }
        if state.menu_open.get() || matches!(cursor, mouse::Cursor::Unavailable) {
            state.pointer = None;
        }
        match event {
            Event::Mouse(event) => {
                // Its menu opened while the row was pressed.
                if state.menu_open.get() {
                    state.drag = Drag::None;
                }
                // Several events may arrive at once. The cursor is where the last of them left it,
                // which is not where a button was pressed before that.
                let pressed = match cursor {
                    mouse::Cursor::Available(position) => Some(position),
                    // Something is above the list, unless this is just outside of it.
                    mouse::Cursor::Levitating(position) => {
                        (!place.visible.contains(position)).then_some(position)
                    }
                    mouse::Cursor::Unavailable => None,
                };
                let pressed = pressed.map(|cursor| state.pointer.unwrap_or(cursor));
                state.drag.mouse(event, pressed, place, reorder)
            }
            // Nothing tells when the button is released after this.
            Event::Window(window::Event::Unfocused) => {
                if state.drag.is_dragging() {
                    shell.request_redraw();
                }
                state.drag = Drag::None;
                Outcome::Pass
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                if let Some(pixels) = state.drag.frame(*now, place) {
                    if pixels != 0.0 {
                        shell.publish((reorder.on_edge)(pixels));
                    }
                    shell.request_redraw();
                }
                Outcome::Pass
            }
            _ if is_escape(event) && state.drag.escape() => Outcome::Take(None),
            _ => Outcome::Pass,
        }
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

        let kinds = self.menu_kind.as_ref();
        let kinds = kinds.map_or_else(Vec::new, |kind| range.clone().map(kind).collect());
        let old_kinds = std::mem::replace(&mut state.menu_kinds, kinds.clone());
        let menu_open = state.menu_open.get();
        // With new state, the menu is closed.
        let keeps = |old: usize, new: usize| !menu_open || old_kinds.get(old) == kinds.get(new);

        self.rows = range.clone().map(|index| (self.build)(index)).collect();
        let start = range.start;
        tree.children = range
            .zip(&mut self.rows)
            .map(|(index, row)| {
                let kept = index
                    .checked_sub(old.start)
                    .filter(|i| keeps(*i, index - start))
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
        let state = tree.state.downcast_mut::<State>();
        state.drag.check(self.reorder.as_ref());
        let Range { start, end } = state.range;
        let start = start.min(self.len);
        self.rebuild(tree, start..end.clamp(start, self.len));
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) -> Node {
        let state = tree.state.downcast_mut::<State>();
        let start = state.range.start;
        let row_size = Size::new(limits.max().width, self.row_height);
        let row_limits = Limits::new(row_size, row_size);
        state.nodes = self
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
        Node::new(Size::new(row_size.width, self.len as f32 * self.row_height))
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
        let scrolled = layout.virtual_offset();
        let window_cursor = cursor_in_window(cursor, scrolled);
        let place = self.place(layout.bounds() - scrolled, *viewport - scrolled);
        let state = tree.state.downcast_mut::<State>();
        let mut event = event;
        match self.drag(state, event, &place, window_cursor, shell) {
            Outcome::Pass => (),
            Outcome::Begin => {
                // With this, a button no longer waits for its release.
                event = &Event::Mouse(mouse::Event::CursorLeft);
                shell.request_redraw();
            }
            Outcome::Take(message) => {
                if let Some(message) = message {
                    shell.publish(message);
                }
                shell.capture_event();
                shell.request_redraw();
                return;
            }
        }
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
        let cursor = window_cursor;
        let viewport = *viewport - scrolled;
        let state = tree.state.downcast_ref::<State>();
        for ((row, tree), layout) in self
            .rows
            .iter_mut()
            .zip(&mut tree.children)
            .zip(state.layouts(layout.position() - scrolled))
        {
            row.as_widget_mut().update(
                tree, event, layout, cursor, renderer, clipboard, shell, &viewport,
            );
        }
        // libcosmic's context menu closes, but lets the key through.
        if is_escape(event) && state.menu_open.take() {
            shell.capture_event();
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
        let state = tree.state.downcast_ref::<State>();
        for ((row, tree), layout) in self
            .rows
            .iter()
            .zip(&tree.children)
            .zip(state.layouts(layout.position()))
        {
            if layout.bounds().intersects(viewport) {
                row.as_widget()
                    .draw(tree, renderer, theme, style, layout, cursor, viewport);
            }
        }
        if let Some(reorder) = &self.reorder {
            let place = self.place(layout.bounds(), *viewport);
            let rows = state.range.clone();
            state.drag.draw(renderer, theme, &place, rows, reorder);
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
        let state = tree.state.downcast_ref::<State>();
        if state.drag.is_dragging() {
            return mouse::Interaction::Grabbing;
        }
        self.rows
            .iter()
            .zip(&tree.children)
            .zip(state.layouts(layout.position()))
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
        let state = tree.state.downcast_ref::<State>();
        for ((row, tree), layout) in self
            .rows
            .iter_mut()
            .zip(&mut tree.children)
            .zip(state.layouts(layout.position()))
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
        let state = tree.state.downcast_ref::<State>();
        let children: Vec<_> = self
            .rows
            .iter_mut()
            .zip(&mut tree.children)
            .zip(state.layouts(layout.position() + translation))
            .filter_map(|((row, tree), layout)| {
                row.as_widget_mut()
                    .overlay(tree, layout, renderer, viewport, Vector::ZERO)
            })
            .collect();
        if children.is_empty() {
            state.menu_open.set(false);
        }
        (!children.is_empty()).then(|| {
            overlay::Element::new(Box::new(RowOverlays {
                group: overlay::Group::with_children(children),
                menu_open: &state.menu_open,
            }))
        })
    }
}

/// The overlays of the rows, which keep presses on a menu from the rows below.
///
/// libcosmic's context menu closes as soon as it sees a press while it is open. Its overlay is then
/// gone before the button is released, still takes the button to be held when it opens again, and
/// ignores the pointer. Without the press, the overlay closes the menu on release instead.
struct RowOverlays<'a, Message> {
    group: overlay::Group<'a, Message, Theme, Renderer>,
    menu_open: &'a Cell<bool>,
}

impl<Message> overlay::Overlay<Message, Theme, Renderer> for RowOverlays<'_, Message> {
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> Node {
        self.group.layout(renderer, bounds)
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
        self.group
            .update(event, layout, cursor, renderer, clipboard, shell);
        // Menus claim the pointer everywhere in the window, tooltips nowhere.
        let interaction = self.mouse_interaction(layout, cursor, renderer);
        self.menu_open.set(interaction != mouse::Interaction::None);
        if !self.menu_open.get() {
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
        self.group.draw(renderer, theme, style, layout, cursor);
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.group.mouse_interaction(layout, cursor, renderer)
    }

    fn operate(&mut self, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.group.operate(layout, renderer, operation);
    }

    fn overlay<'a>(
        &'a mut self,
        layout: Layout<'a>,
        renderer: &Renderer,
    ) -> Option<overlay::Element<'a, Message, Theme, Renderer>> {
        overlay::Overlay::overlay(&mut self.group, layout, renderer)
    }

    fn index(&self) -> f32 {
        self.group.index()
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
    use cosmic::iced::keyboard::{Location, Modifiers, key::Physical};
    use cosmic::iced::runtime::user_interface::{Cache, UserInterface};
    use cosmic::iced::{Color, Font, Pixels, event};
    use cosmic::widget::{self, menu};
    use mouse::Button::{Left, Right};
    use mouse::Event::{ButtonPressed, ButtonReleased, CursorMoved, WheelScrolled};

    const WIDTH: u16 = 100;
    const ROW_HEIGHT: f32 = 100.0;
    const SIZE: Size = Size::new(400.0, 400.0);

    /// Rows with a menu that opens with a right click and from a button at their start. The
    /// entry in its submenu sends the index of the row.
    fn list(len: usize, entries: usize) -> Element<'static, usize> {
        let list = VirtualList::new(len, ROW_HEIGHT, move |index| {
            let button = |label, message| {
                menu::menu_button(vec![widget::text::body(label).into()]).on_press_maybe(message)
            };
            let folder = |label, children| {
                let button = widget::RcElementWrapper::new(button(label, None).into());
                menu::Tree::with_children(button, children)
            };
            let entry = Element::from(button("Entry", Some(index)));
            let mut items = vec![folder("Folder", vec![entry.into()])];
            items.extend((1..entries).map(|_| Element::from(button("More", None)).into()));
            let bar = menu::bar(vec![folder("Menu", items.clone())])
                .item_width(menu::ItemWidth::Uniform(WIDTH));
            let row = widget::row::with_capacity(2)
                .push(bar)
                .push(widget::space::horizontal().height(Length::Fill))
                .align_y(cosmic::iced::Alignment::Center);
            widget::context_menu(row, Some(items))
                .item_width(menu::ItemWidth::Uniform(WIDTH))
                .into()
        })
        .menu_kind(move |_| MenuKind {
            selection: false,
            playable: true,
            playlists: entries,
        });
        widget::scrollable(list).into()
    }

    /// Runs the list the way the application does: each event is handled before the next arrives.
    struct Window {
        len: usize,
        /// How many entries the menus have.
        entries: usize,
        cache: Option<Cache>,
        renderer: Renderer,
        cursor: Point,
        messages: Vec<usize>,
    }

    impl Window {
        async fn new(len: usize) -> Self {
            let renderer = Renderer::new(Font::default(), Pixels(14.0), Some("tiny-skia")).await;
            Self {
                len,
                entries: 1,
                cache: Some(Cache::new()),
                renderer: renderer.unwrap(),
                cursor: Point::ORIGIN,
                messages: Vec::new(),
            }
        }

        /// Returns whether a widget made use of the event.
        fn send(&mut self, event: Event) -> bool {
            let mut captured = false;
            let redraw = window::Event::RedrawRequested(std::time::Instant::now());
            for event in [event, Event::Window(redraw)] {
                let cache = self.cache.take().unwrap();
                let mut ui = UserInterface::build(
                    list(self.len, self.entries),
                    SIZE,
                    cache,
                    &mut self.renderer,
                );
                let (_, statuses) = ui.update(
                    &[event],
                    mouse::Cursor::Available(self.cursor),
                    &mut self.renderer,
                    &mut clipboard::Null,
                    &mut self.messages,
                );
                captured |= statuses.contains(&event::Status::Captured);
                let style = renderer::Style {
                    icon_color: Color::WHITE,
                    text_color: Color::WHITE,
                    scale_factor: 1.0,
                };
                let cursor = mouse::Cursor::Available(self.cursor);
                ui.draw(&mut self.renderer, &Theme::dark(), &style, cursor);
                self.cache = Some(ui.into_cache());
            }
            captured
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

        fn scroll(&mut self, pixels: f32) {
            let delta = mouse::ScrollDelta::Pixels { x: 0.0, y: -pixels };
            self.send(Event::Mouse(WheelScrolled { delta }));
        }

        /// Whether anything is drawn in the middle of a menu item at this position.
        fn shows_item(&mut self, x: f32, y: f32) -> bool {
            let size = Size::new(SIZE.width as u32, SIZE.height as u32);
            let image = self.renderer.screenshot(size, 1.0, Color::BLACK);
            let pixel = (y as usize * size.width as usize + x as usize) * 4;
            image[pixel..pixel + 3] != [0; 3]
        }
    }

    #[tokio::test]
    async fn submenus_open_again_after_a_click_outside() {
        let mut window = Window::new(3).await;
        window.hover(100.0, 50.0);
        for opened in 1..=3 {
            window.click(Right, 100.0, 50.0);
            window.hover(120.0, 60.0);
            window.click(Left, 120.0 + f32::from(WIDTH), 60.0);
            assert_eq!(window.messages.len(), opened);

            window.click(Right, 100.0, 50.0);
            window.click(Left, 350.0, 350.0);
        }
    }

    #[tokio::test]
    async fn escape_only_closes_a_menu_that_is_open() {
        let key = Key::Named(Named::Escape);
        let escape = Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Code(keyboard::key::Code::Escape),
            location: Location::Standard,
            modifiers: Modifiers::empty(),
            text: None,
            repeat: false,
        });
        let mut window = Window::new(3).await;
        for (button, x, item_y) in [(Right, 100.0, 65.0), (Left, 20.0, 85.0)] {
            assert!(!window.send(escape.clone()), "{button:?}: nothing to close");
            window.click(button, x, 50.0);
            assert!(window.shows_item(x + 5.0, item_y), "{button:?}");
            assert!(window.send(escape.clone()), "{button:?}");
            assert!(!window.shows_item(x + 5.0, item_y), "{button:?}");
        }
        assert!(!window.send(escape));
    }

    #[tokio::test]
    async fn menus_close_when_they_get_other_entries() {
        let mut window = Window::new(3).await;
        for (button, x, item_y) in [(Right, 100.0, 65.0), (Left, 20.0, 85.0)] {
            for entries in [4, 1] {
                window.click(button, x, 50.0);
                assert!(window.shows_item(x + 5.0, item_y), "{button:?}");
                window.entries = entries;
                window.hover(x + 1.0, 50.0);
                assert!(!window.shows_item(x + 5.0, item_y), "{button:?}");
            }
            window.click(button, x, 50.0);
            assert!(window.shows_item(x + 5.0, item_y), "it opens again");
            window.click(Left, 390.0, 390.0);
        }
    }

    #[tokio::test]
    async fn menus_open_in_place_when_scrolled() {
        for len in [5, 10_000] {
            // Up to a few pixels, a row, far down and at the very end.
            for scrolled in [0.0, 1.0, 7.0, 100.0, 500_000.0, 2_000_000.0] {
                let mut window = Window::new(len).await;
                window.hover(100.0, 50.0);
                window.scroll(scrolled);
                let scrolled = scrolled.min(len as f32 * ROW_HEIGHT - SIZE.height);
                // Far down, positions between pixels are rounded.
                for y in [150.0, 150.3, 150.99] {
                    let row = ((scrolled + y) / ROW_HEIGHT) as usize;
                    // At the pointer after a right click, and below the button.
                    let top = ((row as f32 + 0.5) * ROW_HEIGHT - scrolled).floor();
                    for (button, x, y, item_y) in
                        [(Right, 100.3, y, y + 15.0), (Left, 20.0, top, top + 35.0)]
                    {
                        let case = format!("{button:?} at {y}, {scrolled} of {len} rows");
                        assert!(!window.shows_item(x + 5.0, item_y), "{case}");
                        for _ in 0..2 {
                            window.click(button, x, y);
                            assert!(window.shows_item(x + 5.0, item_y), "{case}");
                            window.click(Left, 390.0, 390.0);
                            assert!(!window.shows_item(x + 5.0, item_y), "{case}");
                        }
                        window.click(button, x, y);
                        window.hover(x + 10.0, item_y);
                        window.click(Left, x + 10.0 + f32::from(WIDTH), item_y);
                        assert_eq!(window.messages, [row], "{case}");
                        window.messages.clear();
                    }
                }
            }
        }
    }
}
