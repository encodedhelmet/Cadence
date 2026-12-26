// SPDX-License-Identifier: GPL-3.0-only

//! The lyrics of the current track, shown in place of the page.

use super::follow::Follow;
use super::lyric_timing::{current_line, current_word, is_right_to_left};
use super::{format, icon_button, icons, page_padding, placeholder, row_class, scroll_gutter};
use crate::fl;
use crate::lyrics::{Line, Lyrics, Source};
use crate::message::Message;
use crate::model::{ContextPage, LyricsStatus, PlayStatus, State};
use cosmic::iced::core::text::Span;
use cosmic::iced::widget::{rich_text, stack, svg};
use cosmic::iced::{Alignment, Border, Color, Length};
use cosmic::{Element, font, theme, widget};
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

/// The text is no wider than this, to be easy to read.
const MAX_WIDTH: f32 = 720.0;
/// From this width the text is large.
const WIDE: f32 = 560.0;
/// Below this height the heading has no second line.
const SHORT: f32 = 280.0;
/// Many lyrics mark the end of a line with an empty one. Longer ones are announced as breaks.
const BREAK: Duration = Duration::from_secs(4);

pub fn view(state: &State) -> Element<'_, Message> {
    widget::responsive(|size| {
        let short = size.height < SHORT;
        let lyrics = match (&state.lyrics.status, &state.playback.current) {
            (LyricsStatus::Ready(lyrics), Some(_)) if !is_wordless(lyrics) => Some(lyrics),
            _ => None,
        };
        let body = match lyrics {
            Some(lyrics) => text(state, lyrics, size.width),
            None if short => widget::scrollable(placeholder(state, short)).into(),
            None => placeholder(state, short),
        };
        widget::column::with_capacity(2)
            .push(heading(state, short))
            .push(body)
            .spacing(theme::spacing().space_s)
            .padding(page_padding())
            .into()
    })
    .into()
}

/// What to show without any text.
fn placeholder(state: &State, short: bool) -> Element<'_, Message> {
    let graphic = |graphic: Element<'static, Message>| {
        if short {
            widget::space::vertical().height(0).into()
        } else {
            graphic
        }
    };
    let icon = || graphic(icons::lyrics().icon().size(64).into());
    let Some(track) = &state.playback.current else {
        let body = fl!("lyrics-idle-body");
        return placeholder::view(icon(), fl!("nothing-playing"), body, None);
    };
    let title = track.display_title();
    match &state.lyrics.status {
        LyricsStatus::Loading => placeholder::view(
            graphic(widget::indeterminate_circular().size(48.0).into()),
            fl!("lyrics-loading"),
            title,
            None,
        ),
        LyricsStatus::Missing if state.lyrics.online => placeholder::view(
            icon(),
            fl!("lyrics-missing-title"),
            fl!("lyrics-missing-body", title = title),
            None,
        ),
        LyricsStatus::Missing => placeholder::view(
            icon(),
            fl!("lyrics-missing-title"),
            fl!("lyrics-missing-offline", title = title),
            Some((
                fl!("settings"),
                Message::ToggleContext(ContextPage::Settings),
            )),
        ),
        LyricsStatus::Failed(why) => placeholder::view(
            graphic(placeholder::icon("dialog-error-symbolic")),
            fl!("lyrics-failed-title"),
            why.clone(),
            Some((fl!("lyrics-retry"), Message::RetryLyrics)),
        ),
        LyricsStatus::Ready(_) => placeholder::view(
            icon(),
            fl!("lyrics-break"),
            fl!("lyrics-instrumental-body", title = title),
            None,
        ),
    }
}

fn heading(state: &State, short: bool) -> Element<'_, Message> {
    let mut details = Vec::new();
    if let LyricsStatus::Ready(lyrics) = &state.lyrics.status
        && state.playback.current.is_some()
    {
        if let Source::Online(service) = &lyrics.source {
            details.push(fl!("lyrics-from", service = service.as_str()));
        }
        if !is_timed(lyrics) && !is_wordless(lyrics) {
            details.push(fl!("lyrics-untimed"));
        }
    }
    let title = widget::column::with_capacity(2)
        .push(if short {
            widget::text::title4(fl!("lyrics"))
        } else {
            widget::text::title3(fl!("lyrics"))
        })
        .push_maybe((!details.is_empty()).then(|| widget::text::caption(format::join(details))))
        .width(Length::Fill);
    widget::row::with_capacity(3)
        .push(icon_button(
            "go-previous-symbolic",
            fl!("lyrics-close"),
            Some(Message::ToggleLyrics),
        ))
        .push(title)
        .push(icon_button(
            icons::SETTINGS,
            fl!("settings"),
            Some(Message::ToggleContext(ContextPage::Settings)),
        ))
        .spacing(theme::spacing().space_xxs)
        .align_y(Alignment::Center)
        .into()
}

fn text<'a>(state: &'a State, lyrics: &'a Lyrics, width: f32) -> Element<'a, Message> {
    let spacing = theme::spacing();
    let timed = is_timed(lyrics);
    let playback = &state.playback;
    let stopped = playback.status == PlayStatus::Stopped;
    let current = if stopped {
        None
    } else {
        current_line(&lyrics.lines, playback.position)
    };
    let size = if width >= WIDE { 24.0 } else { 20.0 };
    // Named, as only the current one is looked for but all have to be of one kind.
    let id = |index: usize| widget::Id::new(format!("lyrics-line {index}"));

    let lines = lyrics.lines.iter().enumerate().map(|(index, line)| {
        let look = if !timed {
            Look::Plain
        } else if current == Some(index) {
            Look::Current(current_word(line, playback.position))
        } else {
            Look::Other
        };
        let padding = [spacing.space_xxs, spacing.space_xs];
        let content: Element<_> = match &line.time {
            Some(time) if is_blank(line) => {
                let length = time.end.saturating_sub(time.start);
                if length >= BREAK {
                    widget::container(instrumental(look, size))
                        .padding(padding)
                        .into()
                } else {
                    widget::space::vertical().height(0).into()
                }
            }
            // Between verses.
            None if is_blank(line) => widget::space::vertical().height(size).into(),
            Some(time) if !stopped => widget::button::custom(words(line, look, size))
                .class(row_class())
                .padding(padding)
                .width(Length::Fill)
                .on_press(Message::SeekTo(time.start))
                .into(),
            _ => widget::container(words(line, look, size))
                .padding(padding)
                .into(),
        };
        widget::container(content).id(id(index)).into()
    });
    let lines = widget::column::with_children(lines).max_width(MAX_WIDTH);
    let lines = widget::container(lines)
        .center_x(Length::Fill)
        .padding(scroll_gutter());
    let scrollable = widget::scrollable(lines)
        // A new id for each track, so that each starts at the top.
        .id(widget::Id::new(format!("lyrics {:?}", state.lyrics.track)))
        .height(Length::Fill);
    if !timed {
        return scrollable.into();
    }

    let following = state.lyrics.following;
    let follow = (!following).then(|| {
        widget::container(
            widget::button::suggested(fl!("lyrics-follow")).on_press(Message::FollowLyrics),
        )
        .padding(spacing.space_xs)
        .align_x(Alignment::Center)
        .align_y(Alignment::End)
        .width(Length::Fill)
        .height(Length::Fill)
    });
    let target = current.map(id);
    let lines = Follow::new(scrollable, target, following, Message::LyricsScrolled);
    stack![lines].extend(follow.map(Element::from)).into()
}

/// How a line stands out.
enum Look {
    /// Not timed.
    Plain,
    /// Timed, but not being sung.
    Other,
    /// Being sung, with this word marked.
    Current(Option<Range<usize>>),
}

impl Look {
    fn color(&self) -> Color {
        let theme = theme::active();
        let theme = theme.cosmic();
        let color = Color::from(theme.on_bg_color());
        match self {
            Self::Other if !theme.is_high_contrast => color.scale_alpha(0.6),
            _ => color,
        }
    }
}

fn words(line: &Line, look: Look, size: f32) -> Element<'_, Message> {
    let color = look.color();
    let span = |text| Span::<(), _>::new(text).color(color);
    let text = line.text.as_str();
    let marked = match look {
        Look::Current(word) => word.and_then(|word| {
            Some((
                text.get(..word.start)?,
                text.get(word.clone())?,
                text.get(word.end..)?,
            ))
        }),
        _ => None,
    };
    let spans = match marked {
        Some((before, word, after)) => {
            let theme = theme::active();
            let theme = theme.cosmic();
            let word = if is_right_to_left(word) {
                // The background would be drawn in the wrong place.
                span(word).color(Color::from(theme.accent_text_color()))
            } else {
                span(word)
                    .color(Color::from(theme.on_accent_color()))
                    .background(Color::from(theme.accent_color()))
                    .border(Border {
                        radius: theme.corner_radii.radius_xs.into(),
                        ..Border::default()
                    })
                    .padding([0, 3])
            };
            vec![span(before), word, span(after)]
        }
        None => vec![span(text)],
    };
    let spans: Vec<_> = spans.into_iter().filter(|s| !s.text.is_empty()).collect();
    let align = if is_right_to_left(text) {
        Alignment::End
    } else {
        Alignment::Start
    };
    widget::container(rich_text(spans).size(size).font(font::semibold()))
        .width(Length::Fill)
        .align_x(align)
        .into()
}

fn instrumental<'a>(look: Look, size: f32) -> Element<'a, Message> {
    let color = look.color();
    let icon = widget::icon::from_name(icons::TRACK).size(16).icon();
    widget::row::with_capacity(2)
        .push(icon.class(theme::Svg::Custom(Rc::new(move |_| svg::Style {
            color: Some(color),
        }))))
        .push(widget::text::body(fl!("lyrics-break")).class(color))
        .spacing(theme::spacing().space_xxs)
        .align_y(Alignment::Center)
        .height(Length::Fixed(size))
        .into()
}

fn is_timed(lyrics: &Lyrics) -> bool {
    lyrics.lines.iter().any(|line| line.time.is_some())
}

/// Whether the track is known to have no words at all.
fn is_wordless(lyrics: &Lyrics) -> bool {
    lyrics.lines.iter().all(is_blank)
}

fn is_blank(line: &Line) -> bool {
    line.text.trim().is_empty()
}
