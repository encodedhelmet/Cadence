// SPDX-License-Identifier: GPL-3.0-only

//! A `scrollable` that keeps one of the containers inside it at the same height, until the user
//! scrolls, and again once they are done.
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
use std::ops::RangeInclusive;
use std::time::{Duration, Instant};

/// Where the top of the target rests, as a part of the height in view.
pub const REST: f32 = 0.3;
/// How fast it moves there, as the frequency of a spring that does not swing. It covers nine
/// tenths of the way in four divided by this, in seconds, and starts and ends gently.
const STIFFNESS: f32 = 11.0;
/// Without a frame for this long, a movement starts anew.
const LONGEST_FRAME: Duration = Duration::from_millis(33);
/// How long after the user scrolled it may follow again.
const IDLE: Duration = Duration::from_secs(3);

pub struct Follow<'a, Message> {
    content: Element<'a, Message>,
    /// Tells one content from another.
    name: Id,
    /// The first and the last of the containers to keep in place.
    target: RangeInclusive<Id>,
    active: bool,
    on_scroll: Message,
    on_idle: Option<Message>,
}

#[derive(Default)]
struct State {
    /// What it was in place for. Anything else is not moved to, but shown in place at once.
    place: Option<Place>,
    /// More precise than the offset, which is rounded to whole pixels.
    offset: f32,
    /// In pixels per second.
    speed: f32,
    last_frame: Option<Instant>,
    /// Whether the user scrolled since the last frame.
    scrolled: bool,
    pressed: bool,
    /// When the user scrolled last, until it follows again or they have gone elsewhere.
    since: Option<Instant>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Place {
    name: Option<Id>,
    view: Size,
    content: Size,
}

impl<'a, Message> Follow<'a, Message> {
    /// `content` is or contains one `scrollable`. It is left alone unless `active`, and
    /// `on_scroll` is sent when the user scrolls it while it is. With another `name`, it is not
    /// moved from where it was before.
    pub fn new(
        content: impl Into<Element<'a, Message>>,
        name: Id,
        target: RangeInclusive<Id>,
        active: bool,
        on_scroll: Message,
    ) -> Self {
        Self {
            content: content.into(),
            name,
            target,
            active,
            on_scroll,
            on_idle: None,
        }
    }

    /// Sent while not active, when the target is in view and the user has not scrolled for a
    /// while. Someone who looks at another part is left alone.
    pub fn resume(mut self, on_idle: Option<Message>) -> Self {
        self.on_idle = on_idle;
        self
    }
}

/// Reads the scroll offset and where it should be.
#[derive(Default)]
struct Measure<'a> {
    target: Option<&'a RangeInclusive<Id>>,
    first: Option<Rectangle>,
    last: Option<Rectangle>,
    place: Place,
    offset: f32,
    wanted: f32,
    /// Whether all of the target can be seen, or as much as fits.
    in_view: bool,
}

impl Operation for Measure<'_> {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        let (Some(id), Some(target)) = (id, self.target) else {
            return;
        };
        if id == target.start() {
            self.first = Some(bounds);
        }
        if id == target.end() {
            self.last = Some(bounds);
        }
    }

    // Comes after everything inside of it.
    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        self.place = Place {
            name: None,
            view: bounds.size(),
            content: content.size(),
        };
        self.offset = translation.y;
        let (Some(first), Some(last)) = (self.first, self.last) else {
            self.wanted = 0.0;
            return;
        };
        let (top, bottom) = (first.y - content.y, last.y + last.height - content.y);
        // Higher up if the end would be out of view, but not so far that the start of the last
        // one is.
        let wanted = (top - bounds.height * REST)
            .max(bottom - bounds.height)
            .min(last.y - content.y);
        let end = (content.height - bounds.height).max(0.0);
        self.wanted = wanted.clamp(0.0, end).round();
        let seen = bottom.min(self.offset + bounds.height) - top.max(self.offset);
        self.in_view = seen >= (bottom - top).min(bounds.height) - 1.0;
    }
}

/// Scrolls to an offset.
struct Move(f32);

impl Operation for Move {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        _bounds: Rectangle,
        _content: Rectangle,
        _translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        state.scroll_to(AbsoluteOffset {
            x: None,
            y: Some(self.0),
        });
    }
}

impl State {
    /// Moves towards what is wanted. Returns the new offset, and whether there is some way left.
    fn step(&mut self, measure: &Measure, now: Instant) -> (f32, bool) {
        let wanted = measure.wanted;
        if self.place.as_ref() != Some(&measure.place) {
            self.place = Some(measure.place.clone());
            self.offset = wanted;
            self.speed = 0.0;
            self.last_frame = None;
            return (wanted, false);
        }
        if (self.offset - measure.offset).abs() > 1.0 {
            self.offset = measure.offset;
            self.speed = 0.0;
        }
        // After a jump within the song, only the last bit of the way is shown.
        let height = measure.place.view.height;
        self.offset = self.offset.clamp(wanted - height, wanted + height);

        let frame = self.last_frame.map_or(LONGEST_FRAME / 2, |last| {
            now.saturating_duration_since(last).min(LONGEST_FRAME)
        });
        let time = frame.as_secs_f32();
        let distance = self.offset - wanted;
        let push = self.speed + STIFFNESS * distance;
        let decay = (-STIFFNESS * time).exp();
        self.offset = wanted + (distance + push * time) * decay;
        self.speed = (self.speed - STIFFNESS * push * time) * decay;

        let moving = (self.offset - wanted).abs() > 0.5 || self.speed.abs() > 5.0;
        if !moving {
            self.offset = wanted;
            self.speed = 0.0;
        }
        self.last_frame = moving.then_some(now);
        (self.offset, moving)
    }
}

impl<Message: Clone> Follow<'_, Message> {
    fn measure(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer) -> Measure<'_> {
        let mut measure = Measure {
            target: Some(&self.target),
            ..Measure::default()
        };
        let content = self.content.as_widget_mut();
        content.operate(&mut tree.children[0], layout, renderer, &mut measure);
        measure.place.name = Some(self.name.clone());
        measure
    }

    fn frame(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        now: Instant,
    ) {
        let active = self.active;
        let on_idle = self.on_idle.clone();
        let measure = self.measure(tree, layout, renderer);
        let state = tree.state.downcast_mut::<State>();
        if std::mem::take(&mut state.scrolled) {
            state.since = Some(now);
        }
        if active {
            state.since = None;
            let (offset, moving) = state.step(&measure, now);
            if offset.round() != measure.offset {
                let content = self.content.as_widget_mut();
                let mut to = Move(offset);
                content.operate(&mut tree.children[0], layout, renderer, &mut to);
            }
            if moving {
                shell.request_redraw();
            }
            return;
        }
        state.last_frame = None;
        state.speed = 0.0;
        // So that it moves there when it becomes active, instead of jumping.
        state.place = Some(measure.place.clone());
        if let (Some(since), Some(on_idle)) = (state.since, on_idle)
            && !state.pressed
        {
            if now < since + IDLE {
                shell.request_redraw_at(since + IDLE);
            } else if measure.in_view {
                state.since = None;
                shell.publish(on_idle);
            }
        }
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
        let before = self.measure(tree, layout, renderer).offset;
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
        let scrolled = self.measure(tree, layout, renderer).offset != before;
        let state = tree.state.downcast_mut::<State>();
        state.scrolled |= scrolled;
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(_)) => state.pressed = true,
            Event::Mouse(mouse::Event::ButtonReleased(_)) if state.pressed => {
                state.pressed = false;
                // They may have held the scrollbar for long.
                state.scrolled |= state.since.is_some();
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                self.frame(tree, layout, renderer, shell, *now);
            }
            _ => (),
        }
        if scrolled {
            shell.request_redraw();
            if self.active {
                shell.publish(self.on_scroll.clone());
            }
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

    const SECOND: Duration = Duration::from_secs(1);

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Sent {
        Scrolled,
        Idle,
    }

    struct Window {
        cache: Option<Cache>,
        renderer: Renderer,
        now: Instant,
        size: Size,
        track: &'static str,
        target: RangeInclusive<usize>,
        active: bool,
        playing: bool,
    }

    /// What came of an event.
    struct Outcome {
        offset: f32,
        redraw: window::RedrawRequest,
        sent: Vec<Sent>,
    }

    impl Window {
        async fn new(target: usize) -> Self {
            let target = target..=target;
            let renderer = Renderer::new(Font::default(), Pixels(14.0), Some("tiny-skia")).await;
            Self {
                cache: Some(Cache::new()),
                renderer: renderer.unwrap(),
                now: Instant::now(),
                size: Size::new(200.0, 400.0),
                track: "a",
                target,
                active: true,
                playing: true,
            }
        }

        /// Twenty rows, each 101 pixels high, but the last one 600.
        fn view(&self) -> Element<'static, Sent> {
            let id = |row| Id::new(format!("row {row}"));
            let rows = (0..20).map(|row| {
                let height = if row == 19 { 600 } else { 101 };
                let space = widget::space::vertical().height(height);
                widget::container(space).id(id(row)).into()
            });
            let rows = widget::scrollable(widget::column::with_children(rows))
                .id(Id::new(self.track))
                .width(Length::Fill);
            let target = id(*self.target.start())..=id(*self.target.end());
            let name = Id::new(self.track);
            Follow::new(rows, name, target, self.active, Sent::Scrolled)
                .resume(self.playing.then_some(Sent::Idle))
                .into()
        }

        fn send(&mut self, event: Event) -> Outcome {
            let cache = self.cache.take().unwrap();
            let mut sent = Vec::new();
            let mut ui = UserInterface::build(self.view(), self.size, cache, &mut self.renderer);
            let (status, _) = ui.update(
                &[event],
                mouse::Cursor::Available(Point::new(50.0, 50.0)),
                &mut self.renderer,
                &mut clipboard::Null,
                &mut sent,
            );
            let mut measure = Measure::default();
            ui.operate(&self.renderer, &mut measure);
            self.cache = Some(ui.into_cache());
            Outcome {
                offset: measure.offset,
                redraw: match status {
                    Status::Updated { redraw_request, .. } => redraw_request,
                    Status::Outdated => window::RedrawRequest::NextFrame,
                },
                sent,
            }
        }

        fn frame(&mut self) -> Outcome {
            self.now += Duration::from_millis(16);
            self.send(Event::Window(window::Event::RedrawRequested(self.now)))
        }

        /// Draws frames until no more are wanted at once, and returns the offset for each.
        fn settle(&mut self) -> Vec<f32> {
            let mut offsets = Vec::new();
            for _ in 0..200 {
                let outcome = self.frame();
                assert_eq!(outcome.sent, []);
                offsets.push(outcome.offset);
                if outcome.redraw != window::RedrawRequest::NextFrame {
                    return offsets;
                }
            }
            panic!("never came to rest");
        }

        /// The offset once nothing moves.
        fn rest(&mut self) -> f32 {
            *self.settle().last().unwrap()
        }

        fn wheel(&mut self, y: f32) -> Outcome {
            let delta = mouse::ScrollDelta::Pixels { x: 0.0, y: -y };
            self.send(Event::Mouse(mouse::Event::WheelScrolled { delta }))
        }

        /// The user scrolls, and the application is told.
        fn take_over(&mut self, y: f32) -> f32 {
            let outcome = self.wheel(y);
            assert_eq!(outcome.sent, [Sent::Scrolled]);
            self.active = false;
            outcome.offset
        }
    }

    /// Where a row in the middle ends up.
    fn resting(row: usize) -> f32 {
        (row as f32 * 101.0 - 400.0 * REST).round()
    }

    #[tokio::test]
    async fn moves_to_the_target_and_rests() {
        let mut window = Window::new(5).await;
        assert_eq!(window.settle(), [resting(5)], "at once");
        window.target = 6..=6;
        let way = window.settle();
        assert_eq!(way.last(), Some(&resting(6)));
        assert!((10..60).contains(&way.len()), "{}", way.len());
        // Always onwards, and slower at both ends.
        assert!(way.is_sorted());
        let steps: Vec<_> = way.windows(2).map(|pair| pair[1] - pair[0]).collect();
        let fastest = steps.iter().copied().fold(0.0, f32::max);
        assert!(way[0] - resting(5) < fastest / 2.0 && steps[steps.len() - 1] < fastest / 2.0);

        // No further than the top.
        window.target = 0..=0;
        assert_eq!(window.rest(), 0.0);
    }

    #[tokio::test]
    async fn a_tall_target_is_shown_from_its_start() {
        let mut window = Window::new(19).await;
        assert_eq!(window.rest(), 19.0 * 101.0);
        // Moved up only as far as it has to be.
        window.target = 5..=5;
        window.size.height = 120.0;
        assert_eq!(window.rest(), 5.0 * 101.0 - 19.0);
    }

    #[tokio::test]
    async fn rows_sung_together_stay_in_place() {
        let mut window = Window::new(5).await;
        window.settle();
        // Another one begins, and ends, and then the first one does.
        for target in [5..=6, 5..=6, 5..=5] {
            window.target = target;
            assert_eq!(window.settle(), [resting(5)]);
        }
        window.target = 6..=6;
        assert_eq!(window.rest(), resting(6));
        // Without room for all, the last one is in view.
        window.target = 6..=12;
        assert_eq!(window.rest(), 13.0 * 101.0 - 400.0);
        window.target = 6..=19;
        assert_eq!(window.rest(), 19.0 * 101.0);
    }

    #[tokio::test]
    async fn far_jumps_are_short() {
        let mut window = Window::new(0).await;
        window.settle();
        window.target = 15..=15;
        let first = window.frame().offset;
        assert!(first >= resting(15) - 400.0, "{first}");
        assert_eq!(window.rest(), resting(15));
    }

    #[tokio::test]
    async fn other_lyrics_and_sizes_are_in_place_at_once() {
        let mut window = Window::new(5).await;
        window.settle();
        (window.track, window.target) = ("b", 9..=9);
        assert_eq!(window.frame().offset, resting(9));
        window.size.height = 500.0;
        assert_eq!(window.frame().offset, 9.0 * 101.0 - 500.0 * REST);
    }

    #[tokio::test]
    async fn the_user_takes_over() {
        let mut window = Window::new(5).await;
        window.settle();
        let offset = window.take_over(30.0);
        assert_eq!(offset, resting(5) + 30.0);
        window.target = 9..=9;
        assert_eq!(window.rest(), offset);
        assert_eq!(window.wheel(30.0).sent, []);
        window.active = true;
        let way = window.settle();
        assert!(way.len() > 10, "smoothly");
        assert_eq!(way.last(), Some(&resting(9)));
    }

    #[tokio::test]
    async fn follows_again_after_a_while() {
        let mut window = Window::new(5).await;
        window.settle();
        window.take_over(30.0);
        let redraw = window.frame().redraw;
        assert_eq!(redraw, window::RedrawRequest::At(window.now + IDLE));
        window.now += IDLE - SECOND;
        assert_eq!(window.frame().sent, []);
        // Scrolling once more starts the time anew.
        window.wheel(-10.0);
        window.frame();
        window.now += IDLE - SECOND;
        assert_eq!(window.frame().sent, []);
        window.now += SECOND;
        assert_eq!(window.frame().sent, [Sent::Idle]);
    }

    #[tokio::test]
    async fn does_not_interrupt() {
        // Someone who reads another part, until the song gets there.
        let mut window = Window::new(5).await;
        window.settle();
        window.take_over(500.0);
        window.frame();
        window.now += IDLE * 10;
        let outcome = window.frame();
        assert_eq!(outcome.sent, []);
        assert_eq!(outcome.redraw, window::RedrawRequest::Wait);
        window.target = 10..=10;
        assert_eq!(window.frame().sent, [Sent::Idle]);

        // Someone who holds the scrollbar.
        window.active = true;
        window.settle();
        window.take_over(20.0);
        let button = mouse::Button::Left;
        window.send(Event::Mouse(mouse::Event::ButtonPressed(button)));
        window.frame();
        window.now += IDLE * 2;
        assert_eq!(window.frame().sent, []);
        window.send(Event::Mouse(mouse::Event::ButtonReleased(button)));
        assert_eq!(window.frame().sent, []);
        window.now += IDLE;
        assert_eq!(window.frame().sent, [Sent::Idle]);

        // Nothing moves on while paused.
        window.active = true;
        window.settle();
        window.take_over(20.0);
        window.playing = false;
        window.frame();
        window.now += IDLE * 2;
        let outcome = window.frame();
        assert_eq!(outcome.sent, []);
        assert_eq!(outcome.redraw, window::RedrawRequest::Wait);
    }
}
