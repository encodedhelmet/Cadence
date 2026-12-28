// SPDX-License-Identifier: GPL-3.0-only

//! Tells steps of a slider with the keyboard or the wheel from dragging it.
//!
//! The slider sends the same message for both, but reports a release only after dragging. The
//! steps of the seek slider are also as fine as dragging needs, which is too little to notice in a
//! song.

use cosmic::iced::advanced::layout::{Limits, Node};
use cosmic::iced::advanced::widget::{Operation, Tree};
use cosmic::iced::advanced::{Clipboard, Layout, Shell, Widget, renderer};
use cosmic::iced::keyboard::{self, Key, key::Named};
use cosmic::iced::{Event, Length, Rectangle, Size, mouse};
use cosmic::{Element, Renderer, Theme};

/// Seconds for a key press or a notch of the wheel.
const STEP: f64 = 5.0;
/// Seconds for each pixel that a touchpad scrolls.
const PER_PIXEL: f64 = 0.1;

pub struct SliderSteps<'a, Message> {
    slider: Element<'a, Message>,
    on_step: fn(f64, Message) -> Message,
}

impl<'a, Message> SliderSteps<'a, Message> {
    /// `on_step` takes the seconds to move by and what the slider would have sent, and returns what
    /// to send in its place.
    pub fn new(
        slider: impl Into<Element<'a, Message>>,
        on_step: fn(f64, Message) -> Message,
    ) -> Self {
        Self {
            slider: slider.into(),
            on_step,
        }
    }
}

/// How far an event moves the slider if it accepts it, in seconds.
fn step(event: &Event) -> Option<f64> {
    match event {
        Event::Keyboard(keyboard::Event::KeyPressed { key, .. }) => match key {
            Key::Named(Named::ArrowUp) => Some(STEP),
            Key::Named(Named::ArrowDown) => Some(-STEP),
            _ => None,
        },
        Event::Mouse(mouse::Event::WheelScrolled { delta }) => Some(match delta {
            mouse::ScrollDelta::Lines { y, .. } => f64::from(*y) * STEP,
            mouse::ScrollDelta::Pixels { y, .. } => f64::from(*y) * PER_PIXEL,
        }),
        _ => None,
    }
}

impl<Message> Widget<Message, Theme, Renderer> for SliderSteps<'_, Message> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.slider)]
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.slider));
    }

    fn size(&self) -> Size<Length> {
        self.slider.as_widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) -> Node {
        let slider = self.slider.as_widget_mut();
        slider.layout(&mut tree.children[0], renderer, limits)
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
        let step = step(event);
        // The slider takes scrolling sideways for a step forward.
        if step == Some(0.0) {
            return;
        }
        let mut messages = Vec::new();
        let mut inner = Shell::new(&mut messages);
        self.slider.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            &mut inner,
            viewport,
        );
        shell.merge(inner, |message| match step {
            Some(step) => (self.on_step)(step, message),
            None => message,
        });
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
        self.slider.as_widget().draw(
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
        self.slider.as_widget().mouse_interaction(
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
        let slider = self.slider.as_widget_mut();
        slider.operate(&mut tree.children[0], layout, renderer, operation);
    }
}

impl<'a, Message: 'a> From<SliderSteps<'a, Message>> for Element<'a, Message> {
    fn from(steps: SliderSteps<'a, Message>) -> Self {
        Element::new(steps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cosmic::iced::advanced::{clipboard, renderer::Headless};
    use cosmic::iced::runtime::user_interface::{Cache, UserInterface};
    use cosmic::iced::{Font, Pixels, Point};
    use cosmic::widget;
    use mouse::Button::Left;
    use mouse::Event::{ButtonPressed, ButtonReleased, CursorMoved, WheelScrolled};

    #[derive(Clone, Debug, PartialEq)]
    enum Sent {
        Preview(f64),
        Commit,
        Step(f64),
    }

    #[tokio::test]
    async fn tells_steps_from_dragging() {
        let renderer = Renderer::new(Font::default(), Pixels(14.0), Some("tiny-skia")).await;
        let mut renderer = renderer.unwrap();
        let mut cache = Some(Cache::new());
        let mut send = |event, x| {
            let slider = widget::slider(0.0..=100.0, 50.0, Sent::Preview)
                .step(0.1)
                .on_release(Sent::Commit);
            let view = Element::from(SliderSteps::new(slider, |step, _| Sent::Step(step)));
            let size = Size::new(200.0, 40.0);
            let mut ui = UserInterface::build(view, size, cache.take().unwrap(), &mut renderer);
            let mut sent = Vec::new();
            let _ = ui.update(
                &[event],
                mouse::Cursor::Available(Point::new(x, 10.0)),
                &mut renderer,
                &mut clipboard::Null,
                &mut sent,
            );
            cache = Some(ui.into_cache());
            sent
        };
        let press = |key| {
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(key),
                modified_key: Key::Named(key),
                physical_key: keyboard::key::Physical::Unidentified(
                    keyboard::key::NativeCode::Unidentified,
                ),
                location: keyboard::Location::Standard,
                modifiers: keyboard::Modifiers::empty(),
                text: None,
                repeat: false,
            })
        };
        let scroll = |delta| Event::Mouse(WheelScrolled { delta });
        let lines = |x, y| scroll(mouse::ScrollDelta::Lines { x, y });

        assert_eq!(send(press(Named::ArrowUp), 60.0), [Sent::Step(STEP)]);
        assert_eq!(send(press(Named::ArrowDown), 60.0), [Sent::Step(-STEP)]);
        assert_eq!(send(press(Named::ArrowUp), 300.0), []);
        assert_eq!(send(lines(0.0, 1.0), 60.0), []);

        let ctrl = keyboard::Event::ModifiersChanged(keyboard::Modifiers::CTRL);
        send(Event::Keyboard(ctrl), 60.0);
        assert_eq!(send(lines(0.0, -2.0), 60.0), [Sent::Step(-2.0 * STEP)]);
        assert_eq!(send(lines(1.0, 0.0), 60.0), []);
        let pixels = mouse::ScrollDelta::Pixels { x: 0.0, y: 10.0 };
        assert_eq!(send(scroll(pixels), 60.0), [Sent::Step(1.0)]);
        let none = keyboard::Event::ModifiersChanged(keyboard::Modifiers::empty());
        send(Event::Keyboard(none), 60.0);

        let dragged = |sent: Vec<Sent>| matches!(sent[..], [Sent::Preview(_)]);
        assert!(dragged(send(Event::Mouse(ButtonPressed(Left)), 60.0)));
        let position = Point::new(160.0, 10.0);
        let moved = Event::Mouse(CursorMoved { position });
        assert!(dragged(send(moved, 160.0)));
        let released = Event::Mouse(ButtonReleased(Left));
        assert_eq!(send(released, 160.0), [Sent::Commit]);
    }
}
