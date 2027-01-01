// SPDX-License-Identifier: GPL-3.0-only

//! Lyrics without times: what to show for each line, and how a line appears and leaves the view.
//!
//! Nothing here depends on the position in the song, as it would only be a guess.

use super::lyric_row::fade;
use super::lyric_timing::{is_blank, is_right_to_left};
use super::motion;
use crate::lyrics::Line;
use crate::model::TrackId;
use cosmic::iced::advanced::layout::{Limits, Node};
use cosmic::iced::advanced::widget::{Operation, Tree, tree};
use cosmic::iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, renderer};
use cosmic::iced::{Color, Event, Length, Rectangle, Size, Vector, mouse, window};
use cosmic::{Element, Renderer, Theme};
use std::time::Instant;

/// Longer text in brackets is not a label.
const LONGEST_LABEL: usize = 40;
/// These make a label of text in brackets that is not at the start of a stanza.
const SECTIONS: [&str; 13] = [
    "bridge",
    "chorus",
    "coda",
    "hook",
    "instrumental",
    "interlude",
    "intro",
    "outro",
    "postchorus",
    "prechorus",
    "refrain",
    "solo",
    "verse",
];

/// How long a line takes to appear, in seconds, and how much later the lowest one in view starts.
const APPEAR: f32 = 0.3;
const STAGGER: f32 = 0.15;
/// How far below its place a line starts.
const RISE: f32 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part<'a> {
    /// Between stanzas.
    Gap,
    /// The name of a section, without its brackets.
    Label {
        text: &'a str,
        right_to_left: bool,
    },
    Line(&'a str),
}

/// The parts of lyrics, without gaps at the start, at the end, or next to each other.
pub fn parts(lines: &[Line]) -> Vec<Part<'_>> {
    let mut parts = Vec::with_capacity(lines.len());
    let mut blank = false;
    for line in lines {
        if is_blank(line) {
            blank = true;
            continue;
        }
        let text = line.text.trim();
        let after_label = matches!(parts.last(), Some(Part::Label { .. }));
        let label = label(text, blank || parts.is_empty());
        // A label belongs to what comes after it, even if there is a blank line in between.
        if !parts.is_empty() && (label.is_some() || blank && !after_label) {
            parts.push(Part::Gap);
        }
        parts.push(label.map_or(Part::Line(text), |text| Part::Label {
            text,
            right_to_left: is_right_to_left(text),
        }));
        blank = false;
    }
    // On the side of the text that it belongs to, which can be in another script.
    let mut side = None;
    for part in parts.iter_mut().rev() {
        match part {
            Part::Line(text) => side = Some(is_right_to_left(text)),
            Part::Label { right_to_left, .. } => *right_to_left = side.unwrap_or(*right_to_left),
            Part::Gap => (),
        }
    }
    parts
}

/// The name of a section such as `[Chorus]`. Within a stanza, only well-known ones are taken for
/// that, as someone may also just laugh there.
fn label(text: &str, starts_stanza: bool) -> Option<&str> {
    let name = text.strip_prefix('[')?.strip_suffix(']')?.trim();
    let is_name = name.chars().any(char::is_alphabetic)
        && !name.contains(['[', ']'])
        && name.chars().count() <= LONGEST_LABEL;
    let is_section = || {
        name.replace('-', "")
            .split(|c: char| !c.is_alphabetic())
            .any(|word| SECTIONS.iter().any(|name| name.eq_ignore_ascii_case(word)))
    };
    (is_name && (starts_stanza || is_section())).then_some(name)
}

/// Shows a line of text that appears once for each track, and fades where it leaves the view.
pub struct SheetLine<'a, Message> {
    text: Element<'a, Message>,
    track: Option<TrackId>,
    /// The height of each line that the text wraps to.
    line_height: f32,
    opacity: f32,
}

#[derive(Debug, Default)]
struct State {
    track: Option<TrackId>,
    entrance: Entrance,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Entrance {
    /// Before the first frame.
    #[default]
    Waiting,
    /// Seconds until it starts, or since then.
    Running {
        time: f32,
        last_frame: Instant,
    },
    Done,
}

impl Entrance {
    /// Moves on to the time of a frame. `place` is where it is in the view, from 0 at the top to 1
    /// at the bottom, or `None` if it is not in view. Returns whether there has to be another one.
    fn step(&mut self, place: Option<f32>, now: Instant) -> bool {
        *self = match (*self, place) {
            // Someone who scrolls there does not have to wait for it.
            (Self::Done, _) | (_, None) => Self::Done,
            (Self::Waiting, Some(place)) => Self::Running {
                time: -STAGGER * place.clamp(0.0, 1.0),
                last_frame: now,
            },
            (Self::Running { time, last_frame }, Some(_)) => {
                let time = time + motion::frame(Some(last_frame), now);
                if time < APPEAR {
                    Self::Running {
                        time,
                        last_frame: now,
                    }
                } else {
                    Self::Done
                }
            }
        };
        *self != Self::Done
    }

    /// How much of it is over, from 0 to 1. Ends gently.
    fn progress(self) -> f32 {
        match self {
            Self::Waiting => 0.0,
            Self::Running { time, .. } => 1.0 - (1.0 - (time / APPEAR).clamp(0.0, 1.0)).powi(3),
            Self::Done => 1.0,
        }
    }
}

impl<'a, Message> SheetLine<'a, Message> {
    /// `text` has no color of its own.
    pub fn new(
        text: impl Into<Element<'a, Message>>,
        track: Option<TrackId>,
        line_height: f32,
        opacity: f32,
    ) -> Self {
        Self {
            text: text.into(),
            track,
            line_height,
            opacity,
        }
    }
}

impl<Message> Widget<Message, Theme, Renderer> for SheetLine<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            track: self.track.clone(),
            entrance: Entrance::default(),
        })
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.text)]
    }

    fn diff(&mut self, tree: &mut Tree) {
        let state = tree.state.downcast_mut::<State>();
        if state.track != self.track {
            state.track.clone_from(&self.track);
            state.entrance = Entrance::default();
        }
        tree.diff_children(std::slice::from_mut(&mut self.text));
    }

    fn size(&self) -> Size<Length> {
        self.text.as_widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) -> Node {
        let text = self.text.as_widget_mut();
        let text = text.layout(&mut tree.children[0], renderer, limits);
        Node::with_children(text.size(), vec![text])
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let bounds = layout.bounds();
            let place = bounds
                .intersects(viewport)
                .then(|| (bounds.y - viewport.y) / viewport.height.max(1.0));
            let state = tree.state.downcast_mut::<State>();
            if state.entrance.step(place, *now) {
                shell.request_redraw();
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
        let bounds = layout.bounds();
        let Some(text) = layout.children().next() else {
            return;
        };
        if !bounds.intersects(viewport) {
            return;
        }
        let text = text.with_virtual_offset(layout.virtual_offset());
        let cosmic = theme.cosmic();
        let (opacity, high_contrast) = if cosmic.is_high_contrast {
            (1.0, true)
        } else {
            (self.opacity, false)
        };
        let color = Color::from(cosmic.on_bg_color());
        let progress = tree.state.downcast_ref::<State>().entrance.progress();
        let rise = Vector::new(0.0, RISE * (1.0 - progress));
        let visible = |bounds: Rectangle| {
            if high_contrast {
                1.0
            } else {
                fade(bounds, viewport)
            }
        };
        renderer.with_translation(rise, |renderer| {
            let mut draw = |visible: f32, clip: Rectangle| {
                let text_color = color.scale_alpha(opacity * progress * visible);
                let style = renderer::Style {
                    text_color,
                    ..*style
                };
                let (tree, widget) = (&tree.children[0], self.text.as_widget());
                widget.draw(tree, renderer, theme, &style, text, cursor, &clip);
            };
            let lines = bands(bounds, self.line_height);
            if lines.clone().all(|line| visible(line) >= 1.0) {
                draw(1.0, *viewport - rise);
                return;
            }
            let last = lines.clone().count() - 1;
            for (i, line) in lines.enumerate() {
                // With room for what sticks out of the text.
                let above = if i == 0 { self.line_height } else { 0.0 };
                let below = if i == last { self.line_height } else { 0.0 };
                let clip = Rectangle {
                    y: line.y - above,
                    height: line.height + above + below,
                    x: viewport.x,
                    width: viewport.width,
                };
                let visible = visible(line);
                if visible > 0.0 && clip.intersects(viewport) {
                    draw(visible, clip);
                }
            }
        });
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some(text) = layout.children().next() {
            self.text.as_widget_mut().operate(
                &mut tree.children[0],
                text.with_virtual_offset(layout.virtual_offset()),
                renderer,
                operation,
            );
        }
    }
}

/// The lines that text wraps to, of which there is at least one.
fn bands(bounds: Rectangle, line_height: f32) -> impl Iterator<Item = Rectangle> + Clone {
    let count = (bounds.height / line_height).round().max(1.0) as usize;
    let height = bounds.height / count as f32;
    (0..count).map(move |i| Rectangle {
        y: bounds.y + i as f32 * height,
        height,
        ..bounds
    })
}

impl<'a, Message: 'a> From<SheetLine<'a, Message>> for Element<'a, Message> {
    fn from(line: SheetLine<'a, Message>) -> Self {
        Element::new(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Gaps are empty, and labels have a `#` before or, from right to left, after them.
    fn show(text: &str) -> Vec<String> {
        let lines: Vec<_> = text
            .lines()
            .map(|text| Line {
                text: text.into(),
                ..Line::default()
            })
            .collect();
        let show = |part: &Part| match part {
            Part::Gap => String::new(),
            Part::Label {
                text,
                right_to_left: false,
            } => format!("#{text}"),
            Part::Label { text, .. } => format!("{text}#"),
            Part::Line(text) => (*text).to_string(),
        };
        parts(&lines).iter().map(show).collect()
    }

    #[test]
    fn stanzas_have_one_gap_between_them() {
        assert_eq!(show("\n\na\nb\n\n \n\nc\n\n"), ["a", "b", "", "c"]);
        assert!(show("\n \n").is_empty());
    }

    #[test]
    fn labels_stay_with_what_they_name() {
        assert_eq!(
            show("[Verse 1]\na\n[Pre-Chorus: All]\n\nb\n\n[ Solo ]\n\n[Chorus]\nc"),
            [
                "#Verse 1",
                "a",
                "",
                "#Pre-Chorus: All",
                "b",
                "",
                "#Solo",
                "",
                "#Chorus",
                "c"
            ]
        );
        assert_eq!(show("[Chorus]\nשלום"), ["Chorus#", "שלום"]);
        assert_eq!(show("[Chorus]"), ["#Chorus"]);
    }

    #[test]
    fn only_names_of_sections_are_labels() {
        assert_eq!(show("[Strophe]\na"), ["#Strophe", "a"]);
        assert_eq!(show("a\n[laughs]\nb"), ["a", "[laughs]", "b"]);
        let long = format!("[{}]", "a".repeat(LONGEST_LABEL + 1));
        for text in [
            "[]",
            "[",
            "]",
            "[x2] go",
            "[a] b [c]",
            "[2]",
            "Chorus:",
            &long,
        ] {
            assert_eq!(show(text), [text]);
        }
    }

    #[test]
    fn lines_appear_once_and_come_to_rest() {
        let frames = |place| {
            let (mut entrance, mut now) = (Entrance::default(), Instant::now());
            let (mut frames, mut before) = (0, 0.0);
            while entrance.step(Some(place), now) {
                assert!(entrance.progress() >= before);
                before = entrance.progress();
                now += Duration::from_millis(16);
                frames += 1;
                assert!(frames < 100, "never comes to rest");
            }
            assert_eq!(entrance.progress(), 1.0);
            assert!(!entrance.step(Some(place), now), "only once");
            frames
        };
        assert!(frames(0.0) > 5 && frames(0.0) < frames(1.0) && frames(1.0) < 32);
    }

    #[test]
    fn lines_out_of_view_are_just_there() {
        let mut entrance = Entrance::default();
        assert!(!entrance.step(None, Instant::now()));
        assert_eq!(entrance.progress(), 1.0);
    }

    #[test]
    fn wrapped_text_is_split_into_its_lines() {
        let bounds = Rectangle::new((0.0, 10.0).into(), Size::new(50.0, 75.0));
        let tops: Vec<_> = bands(bounds, 25.0).map(|line| line.y).collect();
        assert_eq!(tops, [10.0, 35.0, 60.0]);
        let empty = Rectangle::new((0.0, 0.0).into(), Size::ZERO);
        assert_eq!(bands(empty, 25.0).count(), 1);
    }
}
