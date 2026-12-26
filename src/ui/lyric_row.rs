// SPDX-License-Identifier: GPL-3.0-only

//! A line of timed lyrics, or a break between lines.
//!
//! It is always laid out as large as it gets while it is sung, and only drawn smaller at other
//! times. So the text never wraps differently and nothing around it moves. Words change their color
//! within the same laid out text for the same reason. All changes are gradual, and take place here
//! rather than in the application to need no messages.

use super::lyric_timing::is_right_to_left;
use cosmic::iced::advanced::graphics::text::Paragraph;
use cosmic::iced::advanced::layout::{Limits, Node};
use cosmic::iced::advanced::renderer::{Quad, Renderer as _};
use cosmic::iced::advanced::text::{
    self, Ellipsize, LineHeight, Paragraph as _, Renderer as _, Shaping, Span, Text, Wrapping,
};
use cosmic::iced::advanced::widget::{Operation, Tree, tree};
use cosmic::iced::advanced::{Clipboard, Layout, Shell, Widget, renderer};
use cosmic::iced::{
    Border, Color, Event, Length, Point, Rectangle, Size, Transformation, Vector, alignment, mouse,
    window,
};
use cosmic::widget::Id;
use cosmic::{Element, Renderer, Theme, font};
use std::time::{Duration, Instant};

/// The size of a row that is not being sung, as a part of its full size.
const SMALL: f32 = 0.84;
/// How long it takes to make about two thirds of a change.
const EASING: Duration = Duration::from_millis(80);
/// Without a frame for this long, a change starts anew.
const LONGEST_FRAME: Duration = Duration::from_millis(33);
/// Changes end when this close.
const CLOSE: f32 = 0.02;
/// Lines of text fade out over this distance to the edges of the view, but at most this part of it.
const FADE: f32 = 56.0;
const LARGEST_FADE: f32 = 0.2;
const LINE_HEIGHT: f32 = 1.25;
/// For the dots of a break, as parts of the text size.
const DOT: f32 = 0.34;
const DOT_GAP: f32 = 0.26;

/// How a part of a row is colored.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shade {
    pub opacity: f32,
    /// How much of the accent color to use instead of that of text.
    pub accent: f32,
}

pub enum Content<'a> {
    /// The pieces of a line, each with a shade of its own.
    Text(Vec<&'a str>),
    /// One dot for each shade.
    Dots,
}

pub struct LyricRow<'a, Message> {
    id: Id,
    content: Content<'a>,
    shades: Vec<Shade>,
    large: bool,
    size: f32,
    padding: [f32; 2],
    /// Drawn below, in the size of the row. Takes the input.
    base: Element<'a, Message>,
}

#[derive(Default)]
struct State {
    pieces: Vec<String>,
    paragraph: Paragraph,
    /// What is drawn, on the way to what was asked for. Empty before the first frame.
    shades: Vec<Shade>,
    /// From 0 to 1.
    largeness: f32,
    last_frame: Option<Instant>,
}

impl<'a, Message> LyricRow<'a, Message> {
    /// There has to be a shade for each piece of the content.
    pub fn new(
        id: Id,
        content: Content<'a>,
        shades: Vec<Shade>,
        size: f32,
        base: impl Into<Element<'a, Message>>,
    ) -> Self {
        Self {
            id,
            content,
            shades,
            large: false,
            size,
            padding: [0.0; 2],
            base: base.into(),
        }
    }

    /// Whether to show it in its full size.
    pub fn large(mut self, large: bool) -> Self {
        self.large = large;
        self
    }

    /// Vertical and horizontal.
    pub fn padding(mut self, padding: [u16; 2]) -> Self {
        self.padding = padding.map(f32::from);
        self
    }

    fn is_right_to_left(&self) -> bool {
        match &self.content {
            Content::Text(pieces) => pieces
                .iter()
                .find(|piece| piece.contains(char::is_alphabetic))
                .is_some_and(|piece| is_right_to_left(piece)),
            Content::Dots => false,
        }
    }

    /// Lays out the text if anything about it changed.
    fn shape(&self, state: &mut State, pieces: &[&str], width: f32) {
        let text = Text {
            content: (),
            bounds: Size::new(width, f32::INFINITY),
            size: self.size.into(),
            line_height: LineHeight::Relative(LINE_HEIGHT),
            font: font::bold(),
            align_x: if self.is_right_to_left() {
                text::Alignment::Right
            } else {
                text::Alignment::Left
            },
            align_y: alignment::Vertical::Top,
            shaping: Shaping::Advanced,
            wrapping: Wrapping::WordOrGlyph,
            ellipsize: Ellipsize::None,
        };
        if state.pieces != pieces {
            // Another line, so there is nothing to change gradually.
            state.shades.clear();
            state.pieces = pieces.iter().map(ToString::to_string).collect();
        } else {
            match state.paragraph.compare(text.with_content(())) {
                text::Difference::None => return,
                text::Difference::Bounds => {
                    state.paragraph.resize(text.bounds);
                    return;
                }
                text::Difference::Shape => (),
            }
        }
        let spans: Vec<_> = pieces.iter().map(|piece| Span::<()>::new(*piece)).collect();
        state.paragraph = Paragraph::with_spans(text.with_content(spans.as_slice()));
    }

    /// Comes closer to what was asked for. Returns whether there is something left to change.
    fn step(&self, state: &mut State, now: Instant) -> bool {
        let large = if self.large { 1.0 } else { 0.0 };
        if state.shades.len() != self.shades.len() {
            state.shades.clone_from(&self.shades);
            state.largeness = large;
        }
        let frame = state.last_frame.map_or(LONGEST_FRAME / 2, |last| {
            now.saturating_duration_since(last).min(LONGEST_FRAME)
        });
        let part = 1.0 - (-frame.as_secs_f32() / EASING.as_secs_f32()).exp();
        let mut changing = false;
        let mut approach = |value: &mut f32, target: f32| {
            let distance = target - *value;
            if distance.abs() <= CLOSE {
                *value = target;
            } else {
                *value += distance * part;
                changing = true;
            }
        };
        approach(&mut state.largeness, large);
        for (shade, target) in state.shades.iter_mut().zip(&self.shades) {
            approach(&mut shade.opacity, target.opacity);
            approach(&mut shade.accent, target.accent);
        }
        state.last_frame = changing.then_some(now);
        changing
    }
}

/// How visible a line of text is, going by how far it is from leaving the view.
fn fade(bounds: Rectangle, viewport: &Rectangle) -> f32 {
    let distance = FADE.min(viewport.height * LARGEST_FADE).max(1.0);
    let above = bounds.y + bounds.height - viewport.y;
    let below = viewport.y + viewport.height - bounds.y;
    let part = (above.min(below) / distance).clamp(0.0, 1.0);
    part * part
}

/// Where the glyphs of a piece are, with those of the pieces after it for as long as `same`.
fn piece_bounds(paragraph: &Paragraph, same: impl Fn(usize) -> bool) -> Vec<Rectangle> {
    let mut bounds: Vec<Rectangle> = Vec::new();
    for run in paragraph.buffer().layout_runs() {
        let mut open = false;
        for glyph in run.glyphs {
            if !same(glyph.metadata) {
                open = false;
                continue;
            }
            let glyph = Rectangle {
                x: glyph.x,
                y: run.line_top,
                width: glyph.w,
                height: run.line_height,
            };
            match bounds.last_mut().filter(|_| open) {
                Some(last) => *last = last.union(&glyph),
                None => bounds.push(glyph),
            }
            open = true;
        }
    }
    bounds
}

impl<Message> Widget<Message, Theme, Renderer> for LyricRow<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.base)]
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.base));
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) -> Node {
        let [vertical, horizontal] = self.padding;
        let width = limits.max().width;
        let height = match &self.content {
            Content::Text(pieces) => {
                let state = tree.state.downcast_mut::<State>();
                self.shape(state, pieces, (width - 2.0 * horizontal).max(1.0));
                state.paragraph.min_bounds().height
            }
            Content::Dots => self.size * LINE_HEIGHT,
        };
        let size = Size::new(width, height + 2.0 * vertical);
        let base = self.base.as_widget_mut();
        let base = base.layout(&mut tree.children[0], renderer, &Limits::new(size, size));
        Node::with_children(size, vec![base])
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
        if let Event::Window(window::Event::RedrawRequested(now)) = event
            && self.step(tree.state.downcast_mut::<State>(), *now)
        {
            shell.request_redraw();
        }
        if let Some(base) = layout.children().next() {
            self.base.as_widget_mut().update(
                &mut tree.children[0],
                event,
                base.with_virtual_offset(layout.virtual_offset()),
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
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
        let bounds = layout.bounds();
        if !bounds.intersects(viewport) {
            return;
        }
        if let Some(base) = layout.children().next() {
            self.base.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                base.with_virtual_offset(layout.virtual_offset()),
                cursor,
                viewport,
            );
        }

        let state = tree.state.downcast_ref::<State>();
        let cosmic = theme.cosmic();
        let (plain, accent) = (
            Color::from(cosmic.on_bg_color()),
            Color::from(cosmic.accent_text_color()),
        );
        let color = |shade: Shade, visible: f32| {
            let mix = |plain, accent| plain + (accent - plain) * shade.accent;
            Color {
                r: mix(plain.r, accent.r),
                g: mix(plain.g, accent.g),
                b: mix(plain.b, accent.b),
                a: plain.a * shade.opacity * visible,
            }
        };
        let shades = if state.shades.len() == self.shades.len() {
            &state.shades
        } else {
            &self.shades
        };

        let [vertical, horizontal] = self.padding;
        let scale = SMALL + (1.0 - SMALL) * state.largeness;
        // Keeps the start of the text and the middle of the row where they are.
        let right = self.is_right_to_left();
        let fixed = Point::new(
            if right {
                bounds.x + bounds.width - horizontal
            } else {
                bounds.x + horizontal
            },
            bounds.center_y(),
        );
        let transformation =
            Transformation::translate(fixed.x * (1.0 - scale), fixed.y * (1.0 - scale))
                * Transformation::scale(scale);
        let visible = |bounds: Rectangle| {
            if cosmic.is_high_contrast {
                1.0
            } else {
                fade(bounds * transformation, viewport)
            }
        };
        renderer.with_transformation(transformation, |renderer| match &self.content {
            Content::Text(_) => {
                let paragraph = &state.paragraph;
                let Size { width, height } = paragraph.min_bounds();
                let left = if right { fixed.x - width } else { fixed.x };
                let origin = Point::new(left, bounds.y + vertical);
                let lines = (height / (self.size * LINE_HEIGHT)).round() as usize;
                let text = Rectangle::new(origin, Size::new(width, height));
                // Most rows look the same all over.
                let is_inside = visible(text) >= 1.0
                    && (visible(Rectangle {
                        height: 0.0,
                        ..text
                    }) >= 1.0)
                    && (visible(Rectangle {
                        y: text.y + height,
                        height: 0.0,
                        ..text
                    }) >= 1.0);
                let is_even = shades.iter().all(|shade| *shade == shades[0]);
                if is_even && (lines <= 1 || is_inside) {
                    if let Some(shade) = shades.first() {
                        // With room for what sticks out of the lines.
                        let clip = text.expand(self.size);
                        let color = color(*shade, visible(text));
                        renderer.fill_paragraph(paragraph, origin, color, clip);
                    }
                    return;
                }
                let mut from = 0;
                for pieces in shades.chunk_by(|a, b| a == b) {
                    let range = from..from + pieces.len();
                    from = range.end;
                    for part in piece_bounds(paragraph, |piece| range.contains(&piece)) {
                        let part = part + Vector::new(origin.x, origin.y);
                        let color = color(pieces[0], visible(part));
                        renderer.fill_paragraph(paragraph, origin, color, part);
                    }
                }
            }
            Content::Dots => {
                let size = self.size * DOT;
                for (i, shade) in shades.iter().enumerate() {
                    let dot = Rectangle {
                        x: fixed.x + i as f32 * self.size * (DOT + DOT_GAP),
                        y: fixed.y - size / 2.0,
                        width: size,
                        height: size,
                    };
                    let quad = Quad {
                        bounds: dot,
                        border: Border {
                            radius: (size / 2.0).into(),
                            ..Border::default()
                        },
                        snap: false,
                        ..Quad::default()
                    };
                    renderer.fill_quad(quad, color(*shade, visible(dot)));
                }
            }
        });
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        layout
            .children()
            .next()
            .map_or_else(Default::default, |base| {
                self.base.as_widget().mouse_interaction(
                    &tree.children[0],
                    base.with_virtual_offset(layout.virtual_offset()),
                    cursor,
                    viewport,
                    renderer,
                )
            })
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(Some(&self.id), layout.bounds());
        operation.traverse(&mut |operation| {
            if let Some(base) = layout.children().next() {
                self.base.as_widget_mut().operate(
                    &mut tree.children[0],
                    base.with_virtual_offset(layout.virtual_offset()),
                    renderer,
                    operation,
                );
            }
        });
    }
}

impl<'a, Message: 'a> From<LyricRow<'a, Message>> for Element<'a, Message> {
    fn from(row: LyricRow<'a, Message>) -> Self {
        Element::new(row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cosmic::widget;

    const FAINT: Shade = Shade {
        opacity: 0.5,
        accent: 0.0,
    };
    const CLEAR: Shade = Shade {
        opacity: 1.0,
        accent: 0.0,
    };

    fn row<'a>(pieces: &[&'a str], shades: &[Shade]) -> LyricRow<'a, ()> {
        let content = Content::Text(pieces.to_vec());
        let base = widget::space::vertical();
        LyricRow::new(Id::new("row"), content, shades.to_vec(), 30.0, base)
    }

    fn shape(state: &mut State, pieces: &[&str], width: f32) -> Size {
        row(pieces, &[]).shape(state, pieces, width);
        state.paragraph.min_bounds()
    }

    #[test]
    fn changes_are_gradual_and_end() {
        let (mut state, mut now) = (State::default(), Instant::now());
        assert!(
            !row(&["a", "b"], &[FAINT; 2]).step(&mut state, now),
            "at once"
        );
        assert_eq!(
            (state.shades.as_slice(), state.largeness),
            (&[FAINT; 2][..], 0.0)
        );

        let sung = row(&["a", "b"], &[CLEAR, FAINT]).large(true);
        let mut frames = 0;
        while sung.step(&mut state, now) {
            now += Duration::from_millis(16);
            frames += 1;
            assert!(frames < 100, "never comes to rest");
            assert!(state.shades[0].opacity > 0.5 && state.shades[1] == FAINT);
        }
        assert!(frames > 5);
        assert_eq!(
            (state.shades.as_slice(), state.largeness),
            (&[CLEAR, FAINT][..], 1.0)
        );
        assert_eq!(state.last_frame, None);
    }

    #[test]
    fn another_text_starts_anew() {
        let mut state = State::default();
        shape(&mut state, &["a ", "b"], 200.0);
        row(&["a ", "b"], &[CLEAR; 2]).step(&mut state, Instant::now());
        shape(&mut state, &["a ", "b"], 100.0);
        assert_eq!(state.shades.len(), 2);
        shape(&mut state, &["c ", "d"], 100.0);
        assert!(state.shades.is_empty());
    }

    #[test]
    fn pieces_do_not_change_how_text_wraps() {
        let whole = shape(&mut State::default(), &["one two three four five"], 150.0);
        let pieces = ["one ", "two ", "three ", "four ", "five"];
        let mut state = State::default();
        assert_eq!(shape(&mut state, &pieces, 150.0), whole);
        assert!(whole.height > 30.0 * LINE_HEIGHT * 1.5, "wraps");

        // Together, they are where the text is, and not twice.
        let area = |bounds: &[Rectangle]| bounds.iter().map(|b| b.width).sum::<f32>();
        let all = area(&piece_bounds(&state.paragraph, |_| true));
        let each = (0..5).map(|i| area(&piece_bounds(&state.paragraph, |piece| piece == i)));
        assert!((each.sum::<f32>() - all).abs() < 0.1);
    }

    #[test]
    fn a_word_too_long_for_a_line_is_broken() {
        let size = shape(&mut State::default(), &[&"m".repeat(60)], 150.0);
        assert!(size.width <= 150.0 && size.height > 30.0 * LINE_HEIGHT * 2.0);
    }

    #[test]
    fn rows_fade_at_the_edges() {
        let viewport = Rectangle::new(Point::new(0.0, 100.0), Size::new(100.0, 400.0));
        let at = |y| {
            fade(
                Rectangle::new(Point::new(0.0, y), Size::new(100.0, 40.0)),
                &viewport,
            )
        };
        assert_eq!([at(60.0), at(300.0), at(500.0)], [0.0, 1.0, 0.0]);
        assert!(at(80.0) > 0.0 && at(80.0) < at(100.0) && at(100.0) < 1.0);
    }
}
