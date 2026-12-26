// SPDX-License-Identifier: GPL-3.0-only

//! A `scrollable` that keeps one of the containers inside it in view, until the user scrolls.
//!
//! The position to scroll to depends on how the text wraps, so it is read from the layout. Doing
//! that here for every frame also moves smoothly without a message to the application each time.

use cosmic::iced::advanced::layout::{Limits, Node};
use cosmic::iced::advanced::widget::operation::{
    Operation, Scrollable, scrollable::AbsoluteOffset,
};
use cosmic::iced::advanced::widget::{Tree, tree};
use cosmic::iced::advanced::{Clipboard, Layout, Shell, Widget, overlay, renderer};
use cosmic::iced::{Event, Length, Rectangle, Size, Vector, mouse, window};
use cosmic::widget::Id;
use cosmic::{Element, Renderer, Theme};
use std::time::{Duration, Instant};

/// Where the target's middle rests, as a part of the height in view.
const REST: f32 = 0.4;
/// How long it takes to cover about two thirds of the way.
const EASING: Duration = Duration::from_millis(90);
/// Without a frame for this long, a movement starts anew.
const LONGEST_FRAME: Duration = Duration::from_millis(33);

pub struct Follow<'a, Message> {
    content: Element<'a, Message>,
    /// The container to keep in view. Without one, the top is.
    target: Option<Id>,
    active: bool,
    on_scroll: Message,
}

#[derive(Default)]
struct State {
    /// Whether it was scrolled to the target before. The first time is not animated.
    placed: bool,
    last_frame: Option<Instant>,
}

impl<'a, Message> Follow<'a, Message> {
    /// `content` is or contains one `scrollable`. It is left alone unless `active`, and
    /// `on_scroll` is sent when the user scrolls it while it is.
    pub fn new(
        content: impl Into<Element<'a, Message>>,
        target: Option<Id>,
        active: bool,
        on_scroll: Message,
    ) -> Self {
        Self {
            content: content.into(),
            target,
            active,
            on_scroll,
        }
    }
}

/// Reads the scroll offset and where it should be, and optionally moves there.
#[derive(Default)]
struct Scroll<'a> {
    target: Option<&'a Id>,
    target_bounds: Option<Rectangle>,
    /// The part of the way to cover.
    part: f32,
    offset: f32,
    distance: f32,
}

impl Operation for Scroll<'_> {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id.is_some() && id == self.target {
            self.target_bounds = Some(bounds);
        }
    }

    // Comes after everything inside of it.
    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        self.offset = translation.y;
        let wanted = self.target_bounds.map_or(0.0, |target| {
            // The start of a tall one matters more than its middle.
            (target.center_y() - bounds.height * REST).min(target.y) - content.y
        });
        let end = (content.height - bounds.height).max(0.0);
        self.distance = wanted.clamp(0.0, end) - self.offset;
        if self.part > 0.0 && self.distance != 0.0 {
            // At least a pixel, as the offset is rounded to whole ones.
            let least = self.distance.abs().min(1.0);
            let step = (self.distance.abs() * self.part).max(least) * self.distance.signum();
            self.distance -= step;
            state.scroll_to(AbsoluteOffset {
                x: None,
                y: Some(self.offset + step),
            });
        }
    }
}

impl<Message> Follow<'_, Message> {
    fn offset(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer) -> f32 {
        let mut scroll = Scroll::default();
        let content = self.content.as_widget_mut();
        content.operate(&mut tree.children[0], layout, renderer, &mut scroll);
        scroll.offset
    }

    /// Moves towards the target. Returns whether there is some way left.
    fn step(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        now: Instant,
    ) -> bool {
        let state = tree.state.downcast_mut::<State>();
        let part = if state.placed {
            let frame = state.last_frame.map_or(LONGEST_FRAME, |last| {
                now.saturating_duration_since(last).min(LONGEST_FRAME)
            });
            1.0 - (-frame.as_secs_f32() / EASING.as_secs_f32()).exp()
        } else {
            1.0
        };
        state.placed = true;
        let mut scroll = Scroll {
            target: self.target.as_ref(),
            part,
            ..Scroll::default()
        };
        let content = self.content.as_widget_mut();
        content.operate(&mut tree.children[0], layout, renderer, &mut scroll);
        let moving = scroll.distance != 0.0;
        tree.state.downcast_mut::<State>().last_frame = moving.then_some(now);
        moving
    }
}

impl<Message: Clone> Widget<Message, Theme, Renderer> for Follow<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) -> Node {
        let content = self.content.as_widget_mut();
        content.layout(&mut tree.children[0], renderer, limits)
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
        let before = self.active.then(|| self.offset(tree, layout, renderer));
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
        let Some(before) = before else { return };
        if self.offset(tree, layout, renderer) != before {
            shell.publish(self.on_scroll.clone());
        } else if let Event::Window(window::Event::RedrawRequested(now)) = event
            && self.step(tree, layout, renderer, *now)
        {
            shell.request_redraw();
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

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let content = self.content.as_widget_mut();
        content.operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message: Clone + 'a> From<Follow<'a, Message>> for Element<'a, Message> {
    fn from(follow: Follow<'a, Message>) -> Self {
        Element::new(follow)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cosmic::iced::advanced::{clipboard, renderer::Headless};
    use cosmic::iced::runtime::user_interface::{Cache, State as Status, UserInterface};
    use cosmic::iced::{Font, Pixels, Point};
    use cosmic::widget;

    const SIZE: Size = Size::new(200.0, 400.0);

    struct Window {
        cache: Option<Cache>,
        renderer: Renderer,
        now: Instant,
        target: Option<usize>,
        active: bool,
    }

    impl Window {
        async fn new(target: Option<usize>) -> Self {
            let renderer = Renderer::new(Font::default(), Pixels(14.0), Some("tiny-skia")).await;
            Self {
                cache: Some(Cache::new()),
                renderer: renderer.unwrap(),
                now: Instant::now(),
                target,
                active: true,
            }
        }

        /// Twenty rows, each 101 pixels high.
        fn view(&self) -> Element<'static, ()> {
            let id = |row| Id::new(format!("row {row}"));
            let rows = (0..20).map(|row| {
                let space = widget::space::vertical().height(101);
                widget::container(space).id(id(row)).into()
            });
            let rows = widget::scrollable(widget::column::with_children(rows)).width(Length::Fill);
            Follow::new(rows, self.target.map(id), self.active, ()).into()
        }

        /// Returns the offset, whether another frame is wanted, and how often the user scrolled.
        fn send(&mut self, event: Event) -> (f32, bool, usize) {
            let cache = self.cache.take().unwrap();
            let mut messages = Vec::new();
            let mut ui = UserInterface::build(self.view(), SIZE, cache, &mut self.renderer);
            let (status, _) = ui.update(
                &[event],
                mouse::Cursor::Available(Point::new(50.0, 50.0)),
                &mut self.renderer,
                &mut clipboard::Null,
                &mut messages,
            );
            let mut scroll = Scroll::default();
            ui.operate(&self.renderer, &mut scroll);
            self.cache = Some(ui.into_cache());
            let more = match status {
                Status::Updated { redraw_request, .. } => {
                    redraw_request == window::RedrawRequest::NextFrame
                }
                Status::Outdated => true,
            };
            (scroll.offset, more, messages.len())
        }

        fn frame(&mut self) -> (f32, bool, usize) {
            self.now += Duration::from_millis(16);
            self.send(Event::Window(window::Event::RedrawRequested(self.now)))
        }

        /// Draws frames until no more are wanted, and returns the offset and their number.
        fn settle(&mut self) -> (f32, usize) {
            for count in 1..200 {
                let (offset, more, scrolled) = self.frame();
                assert_eq!(scrolled, 0);
                if !more {
                    return (offset, count);
                }
            }
            panic!("never came to rest");
        }
    }

    /// Where a row in the middle ends up.
    fn rest(row: usize) -> f32 {
        (row as f32 * 101.0 + 50.5 - 400.0 * REST).round()
    }

    #[tokio::test]
    async fn moves_to_the_target_and_rests() {
        let mut window = Window::new(Some(5)).await;
        assert!((window.frame().0 - rest(5)).abs() <= 1.0, "at once");
        window.settle();
        window.target = Some(6);
        let (offset, more, _) = window.frame();
        assert!(offset > rest(5) && offset < rest(6) - 10.0 && more);
        let (offset, frames) = window.settle();
        assert!((offset - rest(6)).abs() <= 1.0);
        assert!((5..60).contains(&frames), "{frames}");

        // No further than the ends.
        window.target = Some(19);
        assert_eq!(window.settle().0, 20.0 * 101.0 - 400.0);
        window.target = None;
        assert_eq!(window.settle().0, 0.0);
    }

    #[tokio::test]
    async fn the_user_takes_over() {
        let mut window = Window::new(Some(5)).await;
        window.settle();
        let delta = mouse::ScrollDelta::Pixels { x: 0.0, y: -30.0 };
        let wheel = || Event::Mouse(mouse::Event::WheelScrolled { delta });
        let (offset, _, scrolled) = window.send(wheel());
        assert_eq!((offset, scrolled), (rest(5) + 30.0, 1));
        window.active = false;
        window.target = Some(9);
        assert_eq!(window.settle().0, offset);
        assert_eq!(window.send(wheel()).2, 0);
        window.active = true;
        assert!((window.settle().0 - rest(9)).abs() <= 1.0);
    }
}
