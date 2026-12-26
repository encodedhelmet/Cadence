// SPDX-License-Identifier: GPL-3.0-only

//! The lyrics of the current track, shown in place of the page.

use super::follow::{self, Follow};
use super::lyric_row::{Content, LyricRow, Shade};
use super::lyric_timing::{
    Current, Moment, Row, current_rows, is_blank, is_right_to_left, pieces, rows,
};
use super::{format, icon_button, icons, page_padding, placeholder, row_class, scroll_gutter};
use crate::fl;
use crate::lyrics::{Line, Lyrics, Source};
use crate::message::Message;
use crate::model::{ContextPage, LyricsStatus, PlayStatus, State};
use cosmic::iced::core::text::{LineHeight, Wrapping};
use cosmic::iced::widget::{Scrollable, stack};
use cosmic::iced::{Alignment, Length, Padding, Size};
use cosmic::{Element, Renderer, Theme, theme, widget};
use std::borrow::Cow;
use std::ops::Range;
use std::time::Duration;

/// The text is no wider than this, to be easy to read.
const MAX_WIDTH: f32 = 760.0;
/// From this width timed text is largest, and below the other it is smallest.
const WIDE: f32 = 800.0;
const NARROW: f32 = 520.0;
/// Below this height the heading has no second line.
const SHORT: f32 = 280.0;
const PLAIN_SIZE: f32 = 18.0;
/// How visible words of the current line are before they are sung.
const COMING: f32 = 0.5;
/// They fill up during a break.
const DOTS: usize = 3;

pub fn view(state: &State) -> Element<'_, Message> {
    widget::responsive(|size| {
        let short = size.height < SHORT;
        let lyrics = match (&state.lyrics.status, &state.playback.current) {
            (LyricsStatus::Ready(lyrics), Some(_)) if !is_wordless(lyrics) => Some(lyrics),
            _ => None,
        };
        let body = match lyrics {
            Some(lyrics) if is_timed(lyrics) => {
                widget::responsive(|size| timed(state, lyrics, size)).into()
            }
            Some(lyrics) => plain(state, lyrics),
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

/// Lyrics without times, as text to read and scroll.
fn plain<'a>(state: &State, lyrics: &'a Lyrics) -> Element<'a, Message> {
    let lines = lyrics.lines.iter().map(|line| {
        if is_blank(line) {
            return widget::space::vertical().height(PLAIN_SIZE).into();
        }
        widget::text(line.text.as_str())
            .size(PLAIN_SIZE)
            .line_height(LineHeight::Relative(1.6))
            .wrapping(Wrapping::WordOrGlyph)
            .align_x(if is_right_to_left(&line.text) {
                Alignment::End
            } else {
                Alignment::Start
            })
            .width(Length::Fill)
            .into()
    });
    let spacing = theme::spacing();
    let lines = widget::column::with_children(lines)
        .padding([0, spacing.space_xs, spacing.space_l, spacing.space_xs])
        .max_width(MAX_WIDTH);
    scrollable(state, lines.into()).into()
}

/// A new one for each track, so that each starts at the top.
fn scrollable<'a>(
    state: &State,
    lines: Element<'a, Message>,
) -> Scrollable<'a, Message, Theme, Renderer> {
    let lines = widget::container(lines)
        .center_x(Length::Fill)
        .padding(scroll_gutter());
    widget::scrollable(lines)
        .id(list_id(state))
        .height(Length::Fill)
}

fn list_id(state: &State) -> widget::Id {
    widget::Id::new(format!("lyrics {:?}", state.lyrics.track))
}

/// Lyrics that follow the music.
fn timed<'a>(state: &'a State, lyrics: &'a Lyrics, view: Size) -> Element<'a, Message> {
    let spacing = theme::spacing();
    let playback = &state.playback;
    let following = state.lyrics.following;
    let stopped = playback.status == PlayStatus::Stopped;
    let duration = playback.duration;
    let rows = rows(&lyrics.lines, duration);
    let current = if stopped {
        None
    } else {
        current_rows(&rows, playback.position)
    };
    let size = if view.width >= WIDE {
        32.0
    } else if view.width >= NARROW {
        28.0
    } else {
        24.0
    };
    let contrast = theme::active().cosmic().is_high_contrast;
    // Named, as only the current one is looked for but all have to be of one kind.
    let id = |index: usize| widget::Id::new(format!("lyrics-row {index}"));
    let span = current.as_ref().map_or(0..1, Current::span);
    let target = id(span.start)..=id(span.end - 1);

    let padding = [spacing.space_xxs, spacing.space_xs];
    let elements = rows.into_iter().enumerate().map(|(index, row)| {
        let sung = current.as_ref().is_some_and(|c| c.rows.contains(&index));
        let opacity = opacity(index, (current.is_some() && following).then_some(&span));
        let start = row.start().filter(|_| !stopped);
        let (content, shades, name) = match row {
            Row::Space => return widget::space::vertical().height(size).into(),
            Row::Line(line) if sung => {
                let pieces = pieces(line, playback.position);
                let shades = pieces.iter().map(|(_, moment)| word_shade(*moment, line));
                let shades = shades.collect();
                let pieces = pieces.into_iter().map(|(text, _)| text).collect();
                (Content::Text(pieces), shades, line.text.as_str().into())
            }
            Row::Line(line) => {
                let pieces = pieces(line, playback.position);
                let pieces: Vec<_> = pieces.into_iter().map(|(text, _)| text).collect();
                let shades = vec![shade(opacity, false); pieces.len()];
                (Content::Text(pieces), shades, line.text.as_str().into())
            }
            Row::Break(time) => {
                let shades = (0..DOTS)
                    .map(|dot| {
                        if sung {
                            let part = dot_part(dot, &time, playback.position);
                            Shade {
                                // With a high contrast, only the color can tell.
                                accent: if contrast { part } else { 0.0 },
                                ..shade(COMING + (1.0 - COMING) * part, false)
                            }
                        } else {
                            shade(opacity, false)
                        }
                    })
                    .collect();
                (Content::Dots, shades, Cow::Owned(fl!("lyrics-break")))
            }
        };
        let empty = widget::space::vertical().height(Length::Fill);
        let button = widget::button::custom(empty)
            .name(name)
            .class(row_class())
            .width(Length::Fill)
            .height(Length::Fill)
            .on_press_maybe(start.map(Message::SeekTo));
        LyricRow::new(id(index), content, shades, size, button)
            .large(sung)
            .padding(padding)
            .into()
    });
    // With room for the first and the last one to rest where all others do.
    let lines = widget::column::with_children(elements)
        .padding(
            Padding::ZERO
                .top(view.height * follow::REST)
                .bottom(view.height * (1.0 - follow::REST)),
        )
        .max_width(MAX_WIDTH);
    let lines = scrollable(state, lines.into()).class(theme::iced::Scrollable::Minimal);
    let lines = Follow::new(
        lines,
        list_id(state),
        target,
        following,
        Message::LyricsScrolled,
    )
    .resume((playback.status == PlayStatus::Playing).then_some(Message::FollowLyrics));

    let follow = (!following).then(|| {
        widget::container(
            widget::button::suggested(fl!("lyrics-follow")).on_press(Message::FollowLyrics),
        )
        .padding(spacing.space_s)
        .align_x(Alignment::Center)
        .align_y(Alignment::End)
        .width(Length::Fill)
        .height(Length::Fill)
    });
    stack![lines].extend(follow.map(Element::from)).into()
}

/// How visible a row is that is not being sung, going by those in view while following them.
fn opacity(index: usize, current: Option<&Range<usize>>) -> f32 {
    let Some(current) = current else {
        // To read all of them equally well.
        return 0.7;
    };
    // What comes next matters more than what has been.
    match (index + 1).checked_sub(current.end) {
        Some(1) => 0.62,
        Some(2) => 0.54,
        _ => 0.46,
    }
}

fn shade(opacity: f32, accent: bool) -> Shade {
    let contrast = theme::active().cosmic().is_high_contrast;
    Shade {
        opacity: if contrast { 1.0 } else { opacity },
        accent: if accent { 1.0 } else { 0.0 },
    }
}

/// For a word of a line that is being sung.
fn word_shade(moment: Moment, line: &Line) -> Shade {
    match moment {
        Moment::Now => shade(1.0, true),
        Moment::Coming => shade(COMING, false),
        // With a high contrast, all is equally visible. So the color has to tell.
        Moment::Past => shade(
            1.0,
            line.words.is_empty() && theme::active().cosmic().is_high_contrast,
        ),
    }
}

/// How much of the part of a break that a dot stands for is over.
fn dot_part(dot: usize, time: &Range<Duration>, position: Duration) -> f32 {
    let length = time.end.saturating_sub(time.start).as_secs_f32().max(0.001);
    let part = position.saturating_sub(time.start).as_secs_f32() / length;
    (part * DOTS as f32 - dot as f32).clamp(0.0, 1.0)
}

fn is_timed(lyrics: &Lyrics) -> bool {
    lyrics.lines.iter().any(|line| line.time.is_some())
}

/// Whether the track is known to have no words at all.
fn is_wordless(lyrics: &Lyrics) -> bool {
    lyrics.lines.iter().all(is_blank)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_less_visible_further_away() {
        let at = |index| opacity(index, Some(&(3..5)));
        assert!(at(5) > at(6) && at(6) > at(7) && at(7) == at(20));
        assert_eq!([at(0), at(2)], [at(20); 2]);
        assert!(opacity(20, None) > at(5));
    }

    #[test]
    fn dots_fill_one_after_the_other() {
        let time = Duration::from_secs(10)..Duration::from_secs(16);
        let at = |at| [0, 1, 2].map(|dot| dot_part(dot, &time, Duration::from_secs(at)));
        assert_eq!(at(9), [0.0; 3]);
        assert_eq!(at(13), [1.0, 0.5, 0.0]);
        assert_eq!(at(20), [1.0; 3]);
    }
}
