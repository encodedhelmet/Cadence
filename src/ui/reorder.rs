// SPDX-License-Identifier: GPL-3.0-only

//! Dragging the rows of a `VirtualList` into another order.
//!
//! The list keeps the drag, not the row that it began on: that one is gone once it has scrolled out
//! of view. All positions here are in window coordinates, which stay the same while scrolling.

use cosmic::iced::advanced::Renderer as _;
use cosmic::iced::advanced::renderer::Quad;
use cosmic::iced::{Background, Border, Color, Point, Rectangle, mouse};
use cosmic::{Renderer, Theme};
use std::time::{Duration, Instant};

/// How far the pointer moves before a press is no longer a click.
const THRESHOLD: f32 = 8.0;
/// As thick as the line of the sidebar.
const LINE: f32 = 4.0;
/// How much of the rows that move is hidden.
const DIMMING: f32 = 0.5;
/// Rows scrolled by in a second, with the pointer one row beyond where scrolling begins.
const SCROLL_SPEED: f32 = 10.0;
/// How many times faster than that it gets with the pointer further out.
const MAX_SPEEDUP: f32 = 4.0;
/// The longest time between two frames that is made up for.
const LONGEST_FRAME: Duration = Duration::from_millis(100);

/// What a list needs to know so that its rows can be dragged.
pub struct Reorder<'a, Message> {
    /// Another number for other rows. A drag ends when this changes.
    pub revision: u64,
    /// Whether a press now can become a drag.
    pub enabled: bool,
    /// The width at the end of each row that does not drag it.
    pub end: f32,
    /// Whether dragging the first of these rows moves the second.
    pub moves: Box<dyn Fn(usize, usize) -> bool + 'a>,
    /// The message for a row that was dragged to a space between rows, where 0 is above the first.
    pub on_drop: Box<dyn Fn(usize, usize) -> Message + 'a>,
    /// The message to scroll by this many pixels.
    pub on_edge: fn(f32) -> Message,
}

/// Where the list is in the window.
#[derive(Debug, Clone, Copy)]
pub struct Place {
    /// All of the list, most of which may be out of view.
    pub list: Rectangle,
    /// What the list is seen through.
    pub visible: Rectangle,
    pub row_height: f32,
    pub len: usize,
}

impl Place {
    fn row_at(&self, position: Point) -> Option<usize> {
        let row = ((position.y - self.list.y) / self.row_height).floor();
        (self.list.contains(position) && self.visible.contains(position))
            .then_some(row as usize)
            .filter(|row| *row < self.len)
    }

    /// The nearest space between rows that is in view. None if the pointer is beside the list, over
    /// something that has nothing to do with it.
    fn gap_at(&self, pointer: Point) -> Option<usize> {
        let beside = pointer.x < self.visible.x || pointer.x >= self.visible.x + self.visible.width;
        if beside {
            return None;
        }
        let rows = |y: f32| (y - self.list.y) / self.row_height;
        let first = rows(self.visible.y).ceil();
        let last = rows(self.visible.y + self.visible.height).floor();
        // In a view lower than a row, there may be none.
        let gap = rows(pointer.y).round().min(last).max(first).max(0.0);
        Some((gap as usize).min(self.len))
    }

    /// How fast to scroll while the pointer is here, in pixels per second.
    fn speed_at(&self, pointer: Point) -> f32 {
        let (top, bottom) = (self.visible.y, self.visible.y + self.visible.height);
        let edge = self.row_height.min(self.visible.height / 4.0);
        let above = top + edge - pointer.y;
        let below = pointer.y - (bottom - edge);
        // Far down, positions are rounded.
        let more_above = self.list.y < top - 0.5;
        let more_below = self.list.y + self.list.height > bottom + 0.5;
        let beyond = if above > 0.0 && more_above {
            -above
        } else if below > 0.0 && more_below {
            below
        } else {
            return 0.0;
        };
        let speedup = (beyond / edge).clamp(-MAX_SPEEDUP, MAX_SPEEDUP);
        speedup * SCROLL_SPEED * self.row_height
    }
}

/// What the pointer is doing with the rows.
#[derive(Debug, Default)]
pub enum Drag {
    #[default]
    None,
    /// The button went down on a row, which may still become a click.
    Pressed {
        row: usize,
        at: Point,
        revision: u64,
    },
    Dragging {
        row: usize,
        pointer: Point,
        /// Where a release puts the row. The line is drawn here.
        gap: Option<usize>,
        /// When the list was last scrolled.
        scrolled: Option<Instant>,
        revision: u64,
    },
    /// Escape ended the drag, but the button is still down.
    Cancelled,
}

/// What the list does with an event after the drag has seen it.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome<Message> {
    /// The rows get it.
    Pass,
    /// The drag begins, so the rows must forget that they were pressed.
    Begin,
    /// It was about the drag. Nothing else may use it.
    Take(Option<Message>),
}

impl Drag {
    pub fn is_dragging(&self) -> bool {
        matches!(self, Self::Dragging { .. })
    }

    /// Ends the drag if it was about other rows, or if the rows can no longer be dragged.
    pub fn check<Message>(&mut self, reorder: Option<&Reorder<'_, Message>>) {
        let ended = match (reorder, &*self) {
            (None, _) => true,
            (Some(now), Self::Pressed { revision, .. } | Self::Dragging { revision, .. }) => {
                now.revision != *revision
            }
            _ => false,
        };
        if ended {
            *self = Self::None;
        }
    }

    /// `pressed` is where a button was pressed, or none if that was on something else.
    pub fn mouse<Message>(
        &mut self,
        event: &mouse::Event,
        pressed: Option<Point>,
        place: &Place,
        reorder: &Reorder<'_, Message>,
    ) -> Outcome<Message> {
        use mouse::Button::Left;
        use mouse::Event::{ButtonPressed, ButtonReleased, CursorLeft, CursorMoved};
        match (event, &mut *self) {
            (ButtonPressed(Left), _) => {
                let start = pressed
                    .filter(|at| {
                        reorder.enabled && at.x < place.list.x + place.list.width - reorder.end
                    })
                    .and_then(|at| Some((at, place.row_at(at)?)));
                *self = start.map_or(Self::None, |(at, row)| Self::Pressed {
                    row,
                    at,
                    revision: reorder.revision,
                });
                Outcome::Pass
            }
            (CursorMoved { position }, Self::Pressed { row, at, revision })
                if at.distance(*position) >= THRESHOLD =>
            {
                *self = Self::Dragging {
                    row: *row,
                    pointer: *position,
                    gap: place.gap_at(*position),
                    scrolled: None,
                    revision: *revision,
                };
                Outcome::Begin
            }
            (CursorMoved { position }, Self::Dragging { pointer, gap, .. }) => {
                *pointer = *position;
                *gap = place.gap_at(*position);
                Outcome::Take(None)
            }
            (ButtonReleased(Left), Self::Dragging { row, gap, .. }) => {
                let message = gap.map(|gap| (reorder.on_drop)(*row, gap));
                *self = Self::None;
                Outcome::Take(message)
            }
            // Such as the one that opens a menu.
            (ButtonPressed(_) | ButtonReleased(_), Self::Dragging { .. }) => Outcome::Take(None),
            // With another button, it is neither a click nor a drag.
            (ButtonPressed(_), Self::Pressed { .. }) | (ButtonReleased(Left) | CursorLeft, _) => {
                *self = Self::None;
                Outcome::Pass
            }
            _ => Outcome::Pass,
        }
    }

    /// Returns whether Escape was about a drag. The rest of the interface must not see it then.
    pub fn escape(&mut self) -> bool {
        if self.is_dragging() {
            *self = Self::Cancelled;
        }
        matches!(self, Self::Cancelled)
    }

    /// Follows the list as it scrolls under the pointer. Near an edge, returns how far to scroll
    /// for this frame, after which there has to be another.
    pub fn frame(&mut self, now: Instant, place: &Place) -> Option<f32> {
        let Self::Dragging {
            pointer,
            gap,
            scrolled,
            ..
        } = self
        else {
            return None;
        };
        *gap = place.gap_at(*pointer);
        let speed = gap.map_or(0.0, |_| place.speed_at(*pointer));
        if speed == 0.0 {
            *scrolled = None;
            return None;
        }
        let since = scrolled.replace(now).unwrap_or(now);
        let time = now.saturating_duration_since(since).min(LONGEST_FRAME);
        Some(speed * time.as_secs_f32())
    }

    /// Dims the rows that move and draws the line where they go. `place` is where the list is
    /// drawn, and `rows` are those in view.
    pub fn draw<Message>(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        place: &Place,
        rows: impl Iterator<Item = usize>,
        reorder: &Reorder<'_, Message>,
    ) {
        let Self::Dragging { row, gap, .. } = self else {
            return;
        };
        let Some(seen) = place.list.intersection(&place.visible) else {
            return;
        };
        // The rows are covered by a layer above theirs, as text is drawn last in its own.
        renderer.with_layer(seen, |renderer| {
            let background = Color::from(theme.current_container().base);
            let dimmed = Background::Color(background.scale_alpha(DIMMING));
            for row in rows.filter(|other| (reorder.moves)(*row, *other)) {
                let quad = Quad {
                    bounds: Rectangle {
                        y: place.list.y + row as f32 * place.row_height,
                        height: place.row_height,
                        ..place.list
                    },
                    ..Quad::default()
                };
                renderer.fill_quad(quad, dimmed);
            }
            let Some(gap) = *gap else {
                return;
            };
            let y = place.list.y + gap as f32 * place.row_height - LINE / 2.0;
            let quad = Quad {
                bounds: Rectangle {
                    // Above the first row and below the last, it would be cut off.
                    y: y.min(seen.y + seen.height - LINE).max(seen.y),
                    height: LINE,
                    ..place.list
                },
                border: Border {
                    radius: (LINE / 2.0).into(),
                    ..Border::default()
                },
                ..Quad::default()
            };
            renderer.fill_quad(quad, Color::from(theme.cosmic().accent_color()));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ten rows, seen through a view as high as four, scrolled by this much.
    fn place(scrolled: f32) -> Place {
        Place {
            list: Rectangle::new(Point::new(100.0, 50.0 - scrolled), [280.0, 500.0].into()),
            visible: Rectangle::new(Point::new(100.0, 50.0), [300.0, 200.0].into()),
            row_height: 50.0,
            len: 10,
        }
    }

    #[test]
    fn the_nearest_gap_in_view_is_found() {
        let gap = |scrolled, x, y| place(scrolled).gap_at(Point::new(x, y));
        for (scrolled, y, expected) in [
            (0.0, 50.0, 0),
            (0.0, 74.0, 0),
            (0.0, 76.0, 1),
            (0.0, -300.0, 0),
            (0.0, 900.0, 4),
            (30.0, 50.0, 1),
            (30.0, 0.0, 1),
            (30.0, 249.0, 4),
            (300.0, 50.0, 6),
            (300.0, 249.0, 10),
            (300.0, 900.0, 10),
        ] {
            assert_eq!(gap(scrolled, 150.0, y), Some(expected), "{scrolled}, {y}");
        }
        assert_eq!(gap(0.0, 99.0, 100.0), None);
        assert_eq!(gap(0.0, 400.0, 100.0), None);
        // Beside the rows, but still in what scrolls.
        assert_eq!(gap(0.0, 390.0, 100.0), Some(1));

        let mut low = place(30.0);
        low.visible.height = 10.0;
        assert_eq!(low.gap_at(Point::new(150.0, 55.0)), Some(1));
        low.len = 0;
        assert_eq!(low.gap_at(Point::new(150.0, 55.0)), Some(0));
    }

    #[test]
    fn the_list_scrolls_near_its_edges_until_its_end() {
        let speed = |scrolled, y| place(scrolled).speed_at(Point::new(150.0, y));
        assert_eq!(speed(100.0, 150.0), 0.0);
        assert_eq!(speed(0.0, 50.0), 0.0, "at the top");
        assert_eq!(speed(300.0, 249.0), 0.0, "at the end");
        assert!(speed(100.0, 60.0) < 0.0 && speed(100.0, 240.0) > 0.0);
        assert!(speed(0.0, 249.0) > speed(0.0, 215.0));
        assert!(speed(0.0, 400.0) > speed(0.0, 249.0), "faster outside");
        assert_eq!(
            speed(0.0, 9_999.0),
            speed(0.0, 99_999.0),
            "but not endlessly"
        );
    }
}
