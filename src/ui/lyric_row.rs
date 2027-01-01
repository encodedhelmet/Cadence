// SPDX-License-Identifier: GPL-3.0-only

//! A line of timed lyrics, or a break between lines.
//!
//! It is always laid out as large as it gets while it is sung, and only drawn smaller at other
//! times. So the text never wraps differently and nothing around it moves. Light passes over the
//! words within the same laid out text for the same reason. All of this takes place here for each
//! frame, rather than in the application, to be smooth and to need no messages.

use super::follow;
use super::lyric_timing::is_right_to_left;
use super::motion::{self, Clock, Playhead, Spring};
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
use std::f32::consts::TAU;
use std::ops::Range;
use std::time::{Duration, Instant};

/// The size of a row that is not being sung, as a part of its full size.
pub const SMALL: f32 = 0.84;
/// How visible words of the current line are before they are sung.
pub const COMING: f32 = 0.54;
/// A line that has been sung steps back more slowly than the next one, which moves with the view,
/// comes forward.
const LEAVING: f32 = 5.0;
/// Changes end when this close.
const CLOSE: f32 = 0.004;
/// The light over the words lags by this many seconds to be smooth, and so sets out as much
/// earlier.
const LAG: f32 = 0.06;
/// The width of the edge of the light, as a part of the text size, and of the steps it has.
const EDGE: f32 = 1.4;
const EDGE_STEP: f32 = 4.0;
const SHADES: f32 = 32.0;
/// Lines of text fade out over this distance to the edges of the view, but at most this part of it.
pub const FADE: f32 = 56.0;
pub const LARGEST_FADE: f32 = 0.2;
pub const LINE_HEIGHT: f32 = 1.25;
/// For the dots of a break, as parts of the text size.
const DOT: f32 = 0.34;
const DOT_GAP: f32 = 0.26;
/// They fill up during a break.
const DOTS: usize = 3;
/// They grow and shrink by this part of their size, once in this many seconds.
const PULSE: f32 = 0.12;
const PULSE_TIME: f32 = 2.4;
/// How many seconds before the end of the break they begin to vanish.
const VANISH: f32 = 0.5;

pub enum Content<'a> {
    /// The pieces of a line, and when each is sung. Those without a time light up with the line.
    Text(Vec<(&'a str, Option<Range<Duration>>)>),
    /// Dots for a break between these times.
    Dots(Range<Duration>),
}

pub struct LyricRow<'a, Message> {
    id: Id,
    content: Content<'a>,
    sung: bool,
    opacity: f32,
    playhead: Playhead,
    size: f32,
    padding: [f32; 2],
    /// Drawn below, in the size of the row. Takes the input.
    base: Element<'a, Message>,
}

#[derive(Default)]
struct State {
    pieces: Vec<String>,
    paragraph: Paragraph,
    clock: Clock,
    /// In seconds.
    position: f32,
    /// From 0 to 1, for how large and bright the row is. `None` before the first frame.
    sung: Option<Spring>,
    /// How visible it is while not sung.
    opacity: Spring,
    /// How many pieces the light has passed.
    lit: f32,
    last_frame: Option<Instant>,
}

impl<'a, Message> LyricRow<'a, Message> {
    pub fn new(
        id: Id,
        content: Content<'a>,
        size: f32,
        base: impl Into<Element<'a, Message>>,
    ) -> Self {
        Self {
            id,
            content,
            sung: false,
            opacity: 1.0,
            playhead: Playhead::default(),
            size,
            padding: [0.0; 2],
            base: base.into(),
        }
    }

    /// Whether to show it large and bright.
    pub fn sung(mut self, sung: bool) -> Self {
        self.sung = sung;
        self
    }

    /// How visible it is while not sung.
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }

    pub fn playhead(mut self, playhead: Playhead) -> Self {
        self.playhead = playhead;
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
                .find(|(piece, _)| piece.contains(char::is_alphabetic))
                .is_some_and(|(piece, _)| is_right_to_left(piece)),
            Content::Dots(_) => false,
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
            state.sung = None;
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

    /// Moves on to the time of a frame. Returns whether there has to be another one.
    fn step(&self, state: &mut State, now: Instant) -> bool {
        let position = state.clock.at(self.playhead, now);
        state.position = position;
        let sung = if self.sung { 1.0 } else { 0.0 };
        let lit = match &self.content {
            Content::Text(pieces) => light(pieces, position + LAG),
            Content::Dots(_) => 0.0,
        };
        let Some(spring) = &mut state.sung else {
            state.sung = Some(Spring::resting(sung));
            state.opacity = Spring::resting(self.opacity);
            state.lit = lit;
            state.last_frame = None;
            return self.is_live(position);
        };
        let time = motion::frame(state.last_frame, now);
        let stiffness = if self.sung {
            follow::STIFFNESS
        } else {
            LEAVING
        };
        spring.step(sung, stiffness, time);
        state.opacity.step(self.opacity, LEAVING, time);
        let mut moving = spring.settle(sung, CLOSE, CLOSE * 10.0);
        moving |= state.opacity.settle(self.opacity, CLOSE, CLOSE * 10.0);
        if (state.lit - lit).abs() <= CLOSE {
            state.lit = lit;
        } else {
            state.lit += (lit - state.lit) * (1.0 - (-time / LAG).exp());
            moving = true;
        }
        moving |= self.is_live(position);
        state.last_frame = moving.then_some(now);
        moving
    }

    /// Whether what it shows changes with the position now.
    fn is_live(&self, position: f32) -> bool {
        let is_in = |time: &Range<Duration>| {
            (time.start.as_secs_f32() - LAG..time.end.as_secs_f32()).contains(&position)
        };
        self.sung
            && self.playhead.playing
            && match &self.content {
                Content::Text(pieces) => pieces
                    .iter()
                    .filter_map(|(_, time)| time.as_ref())
                    .any(is_in),
                Content::Dots(time) => is_in(time),
            }
    }
}

/// How many pieces have been sung at a position in seconds, with the part of the one being sung.
fn light(pieces: &[(&str, Option<Range<Duration>>)], position: f32) -> f32 {
    let mut lit = 0.0;
    for (_, time) in pieces {
        let part = time.as_ref().map_or(1.0, |time| part(time, position));
        lit += part;
        if part < 1.0 {
            break;
        }
    }
    lit
}

/// How much of a time is over, from 0 to 1.
fn part(time: &Range<Duration>, position: f32) -> f32 {
    let (start, end) = (time.start.as_secs_f32(), time.end.as_secs_f32());
    if position >= end {
        1.0
    } else {
        ((position - start) / (end - start)).clamp(0.0, 1.0)
    }
}

/// Starts and ends gently, from 0 to 1.
fn smooth(part: f32) -> f32 {
    let part = part.clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

/// How bright a dot is at a position in seconds, and its size as a part of the usual one.
fn dot(index: usize, time: &Range<Duration>, position: f32) -> (f32, f32) {
    let left = time.end.as_secs_f32() - position;
    // All are full when they begin to vanish.
    let full = time.end.saturating_sub(Duration::from_secs_f32(VANISH));
    let filled = part(&(time.start..full.max(time.start)), position) * DOTS as f32;
    let bright = smooth(filled - index as f32);
    // Begins at the usual size.
    let passed = (position - time.start.as_secs_f32()).max(0.0);
    let pulse = 1.0 + PULSE * (passed / PULSE_TIME * TAU).sin();
    (bright, pulse * smooth(left / VANISH))
}

/// How visible a line of text is, going by how far it is from leaving the view.
pub fn fade(bounds: Rectangle, viewport: &Rectangle) -> f32 {
    let distance = FADE.min(viewport.height * LARGEST_FADE).max(1.0);
    let above = bounds.y + bounds.height - viewport.y;
    let below = viewport.y + viewport.height - bounds.y;
    let part = (above.min(below) / distance).clamp(0.0, 1.0);
    part * part
}

/// Glyphs of one piece next to each other.
struct Segment {
    piece: usize,
    bounds: Rectangle,
    right_to_left: bool,
}

/// In the order in which they are read.
fn segments(paragraph: &Paragraph) -> Vec<Segment> {
    let mut segments: Vec<Segment> = Vec::new();
    for run in paragraph.buffer().layout_runs() {
        let mut open = false;
        for glyph in run.glyphs {
            let (piece, right_to_left) = (glyph.metadata, glyph.level.is_rtl());
            let bounds = Rectangle {
                x: glyph.x,
                y: run.line_top,
                width: glyph.w,
                height: run.line_height,
            };
            match segments
                .last_mut()
                .filter(|last| open && last.piece == piece && last.right_to_left == right_to_left)
            {
                Some(last) => last.bounds = last.bounds.union(&bounds),
                None => segments.push(Segment {
                    piece,
                    bounds,
                    right_to_left,
                }),
            }
            open = true;
        }
    }
    segments.sort_by_key(|segment| segment.piece);
    segments
}

/// The parts of the text with how bright each is, from 0 to 1, when the light has passed `lit`
/// pieces. Its edge is soft and `edge` wide, and goes on from one line of the text to the next.
fn lit_parts(segments: &[Segment], lit: f32, edge: f32) -> Vec<(Rectangle, f32)> {
    let width = |segments: &[Segment]| segments.iter().map(|s| s.bounds.width).sum::<f32>();
    let total = width(segments);
    // How far the light has come, if all lines of the text were one.
    let passed = segments
        .chunk_by(|a, b| a.piece == b.piece)
        .map(|piece| width(piece) * (lit - piece[0].piece as f32).clamp(0.0, 1.0))
        .sum::<f32>();
    // Nothing is lit at the start, and everything at the end.
    let front = passed * (total + edge) / total.max(1.0);

    let mut parts: Vec<(Rectangle, f32)> = Vec::new();
    let mut start = 0.0;
    for segment in segments {
        let bounds = segment.bounds;
        let mut from = 0.0;
        while from < bounds.width {
            // All at once where there is no edge.
            let to = if start + bounds.width <= front - edge || start + from >= front {
                bounds.width
            } else {
                (from + EDGE_STEP).min(bounds.width)
            };
            let light = smooth((front - start - (from + to) / 2.0) / edge);
            let light = (light * SHADES).round() / SHADES;
            let part = Rectangle {
                x: if segment.right_to_left {
                    bounds.x + bounds.width - to
                } else {
                    bounds.x + from
                },
                width: to - from,
                ..bounds
            };
            match parts.last_mut().filter(|(last, last_light)| {
                let touches = (last.x + last.width - part.x).abs() < 0.01
                    || (part.x + part.width - last.x).abs() < 0.01;
                *last_light == light && last.y == part.y && touches
            }) {
                Some((last, _)) => *last = last.union(&part),
                None => parts.push((part, light)),
            }
            from = to;
        }
        start += bounds.width;
    }
    parts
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
                let pieces: Vec<_> = pieces.iter().map(|(piece, _)| *piece).collect();
                self.shape(state, &pieces, (width - 2.0 * horizontal).max(1.0));
                state.paragraph.min_bounds().height
            }
            Content::Dots(_) => self.size * LINE_HEIGHT,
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
            // It moves on when it is back in view.
            && layout.bounds().intersects(viewport)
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
        let sung = state
            .sung
            .map_or(if self.sung { 1.0 } else { 0.0 }, |sung| {
                sung.value.clamp(0.0, 1.0)
            });
        let resting = state.sung.map_or(self.opacity, |_| state.opacity.value);
        // For something that is lit from 0 to 1 while the row is sung.
        let color = |light: f32, visible: f32| {
            let mix = |from: f32, to: f32, part: f32| from + (to - from) * part;
            // With a high contrast, all is equally visible. So the color has to tell.
            let (opacity, accented) = if cosmic.is_high_contrast {
                (1.0, light * sung)
            } else {
                (mix(resting, mix(COMING, 1.0, light), sung), 0.0)
            };
            Color {
                r: mix(plain.r, accent.r, accented),
                g: mix(plain.g, accent.g, accented),
                b: mix(plain.b, accent.b, accented),
                a: plain.a * opacity * visible,
            }
        };

        let [vertical, horizontal] = self.padding;
        let scale = SMALL + (1.0 - SMALL) * sung;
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
            Content::Text(pieces) => {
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
                let is_even = sung == 0.0 || state.lit <= 0.0 || state.lit >= pieces.len() as f32;
                let light = if state.lit > 0.0 { 1.0 } else { 0.0 };
                if is_even && (lines <= 1 || is_inside) {
                    // With room for what sticks out of the lines.
                    let clip = text.expand(self.size);
                    let color = color(light, visible(text));
                    renderer.fill_paragraph(paragraph, origin, color, clip);
                    return;
                }
                let lit = if is_even {
                    light * pieces.len() as f32
                } else {
                    state.lit
                };
                for (part, light) in lit_parts(&segments(paragraph), lit, self.size * EDGE) {
                    let part = part + Vector::new(origin.x, origin.y);
                    renderer.fill_paragraph(paragraph, origin, color(light, visible(part)), part);
                }
            }
            Content::Dots(time) => {
                let usual = self.size * DOT;
                for i in 0..DOTS {
                    let (light, part) = dot(i, time, state.position);
                    let size = usual * part;
                    if size <= 0.0 {
                        continue;
                    }
                    let dot = Rectangle {
                        x: fixed.x + i as f32 * self.size * (DOT + DOT_GAP) + (usual - size) / 2.0,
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
                    renderer.fill_quad(quad, color(light, visible(dot)));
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

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn row<'a>(pieces: &[&'a str]) -> LyricRow<'a, ()> {
        // Each takes a second.
        let times = (0..).map(|i| Some(ms(i * 1000)..ms((i + 1) * 1000)));
        let content = Content::Text(pieces.iter().copied().zip(times).collect());
        let base = widget::space::vertical();
        LyricRow::new(Id::new("row"), content, 30.0, base).opacity(0.5)
    }

    fn shape(state: &mut State, pieces: &[&str], width: f32) -> Size {
        row(pieces).shape(state, pieces, width);
        state.paragraph.min_bounds()
    }

    fn at(position: u64, playing: bool) -> Playhead {
        Playhead {
            position: ms(position),
            playing,
        }
    }

    #[test]
    fn changes_are_gradual_and_end() {
        let (mut state, mut now) = (State::default(), Instant::now());
        assert!(!row(&["a", "b"]).step(&mut state, now), "at once");
        assert_eq!(state.sung, Some(Spring::resting(0.0)));

        let sung = row(&["a", "b"]).sung(true).playhead(at(1000, false));
        let mut frames = 0;
        while sung.step(&mut state, now) {
            let before = state.sung.unwrap().value;
            now += ms(16);
            frames += 1;
            assert!(frames < 200, "never comes to rest");
            assert!((0.0..=1.0).contains(&before));
        }
        assert!(frames > 5);
        assert_eq!(state.sung, Some(Spring::resting(1.0)));
        assert!((state.lit - 1.0 - LAG).abs() < 0.001);
        assert_eq!(state.last_frame, None);
    }

    #[test]
    fn light_moves_on_between_reports() {
        let (mut state, start) = (State::default(), Instant::now());
        // The last report was at the start.
        let sung = row(&["a", "b"]).sung(true).playhead(at(0, true));
        let mut before = 0.0;
        for frame in 0..30 {
            assert!(sung.step(&mut state, start + ms(frame * 16)));
            assert!(state.lit > before && state.lit - before < 0.1);
            before = state.lit;
        }
        let ended = row(&["a", "b"]).sung(true).playhead(at(9000, true));
        let frames = (30..200).map(|frame| start + ms(frame * 16));
        let last = frames.map(|now| ended.step(&mut state, now)).last();
        assert_eq!(
            (last, state.lit),
            (Some(false), 2.0),
            "rests until the next"
        );
    }

    #[test]
    fn light_waits_between_words() {
        let time = |start, end| Some(ms(start)..ms(end));
        let pieces = [
            ("a", time(0, 1000)),
            ("b", time(3000, 3000)),
            ("c", time(3000, 4000)),
        ];
        let at = [-1.0, 0.0, 0.5, 2.0, 3.5, 9.0].map(|at| light(&pieces, at));
        assert_eq!(at, [0.0, 0.0, 0.5, 1.0, 2.5, 3.0]);
        assert_eq!(light(&[("a", None)], 0.0), 1.0, "with the line");
    }

    #[test]
    fn the_edge_of_the_light_is_soft() {
        let mut state = State::default();
        shape(&mut state, &["one two ", "three four"], 100.0);
        let segments = segments(&state.paragraph);
        let total: f32 = segments.iter().map(|s| s.bounds.width).sum();
        for lit in [0.0, 0.3, 1.0, 1.7, 2.0] {
            let parts = lit_parts(&segments, lit, 40.0);
            let width: f32 = parts.iter().map(|(part, _)| part.width).sum();
            assert!((width - total).abs() < 0.1, "all of it, and once");
            let lights: Vec<_> = parts.iter().map(|(_, light)| *light).collect();
            assert!(lights.is_sorted_by(|a, b| a >= b), "{lights:?}");
            assert!(lights.windows(2).all(|pair| pair[0] - pair[1] < 0.2));
            match lit {
                0.0 => assert!(lights.iter().all(|light| *light == 0.0)),
                2.0 => assert!(lights.iter().all(|light| *light == 1.0)),
                _ => assert!(lights.len() > 5),
            }
        }
    }

    #[test]
    fn light_follows_the_direction_of_the_text() {
        let mut state = State::default();
        shape(&mut state, &["שלום עולם"], 400.0);
        let parts = lit_parts(&segments(&state.paragraph), 0.5, 20.0);
        let (first, last) = (parts[0], parts[parts.len() - 1]);
        assert!(first.0.x > last.0.x && first.1 > last.1);
    }

    #[test]
    fn dots_fill_and_then_vanish() {
        let time = ms(10_000)..ms(16_500);
        let at = |at| [0, 1, 2].map(|i| dot(i, &time, at));
        let bright = |at: [(f32, f32); 3]| at.map(|(bright, _)| bright);
        assert_eq!(bright(at(9.0)), [0.0; 3]);
        assert_eq!(bright(at(13.0)), [1.0, 0.5, 0.0]);
        assert_eq!(bright(at(16.0)), [1.0; 3]);
        assert!(at(15.0)[0].1 > 0.8);
        assert!(at(16.3)[0].1 < 0.5);
        assert_eq!(at(16.5)[0].1, 0.0);
        assert_eq!(at(60.0)[0].1, 0.0, "gone once it is over");
    }

    #[test]
    fn another_text_starts_anew() {
        let mut state = State::default();
        shape(&mut state, &["a ", "b"], 200.0);
        row(&["a ", "b"]).step(&mut state, Instant::now());
        shape(&mut state, &["a ", "b"], 100.0);
        assert!(state.sung.is_some());
        shape(&mut state, &["c ", "d"], 100.0);
        assert!(state.sung.is_none());
    }

    #[test]
    fn pieces_do_not_change_how_text_wraps() {
        let whole = shape(&mut State::default(), &["one two three four five"], 150.0);
        let pieces = ["one ", "two ", "three ", "four ", "five"];
        let mut state = State::default();
        assert_eq!(shape(&mut state, &pieces, 150.0), whole);
        assert!(whole.height > 30.0 * LINE_HEIGHT * 1.5, "wraps");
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
