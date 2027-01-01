// SPDX-License-Identifier: GPL-3.0-only

//! The lyrics of the current track, shown in place of the page.

use super::follow::{self, Follow};
use super::lyric_row::{COMING, Content, FADE, LARGEST_FADE, LINE_HEIGHT, LyricRow, SMALL};
use super::lyric_sheet::{Part, SheetLine, parts};
use super::lyric_timing::{Current, Row, current_rows, is_blank, is_right_to_left, pieces, rows};
use super::motion::Playhead;
use super::{format, icon_button, icons, page_padding, placeholder, row_class, scroll_gutter};
use crate::fl;
use crate::lyrics::{Lyrics, Source};
use crate::message::Message;
use crate::model::{ContextPage, LyricsStatus, PlayStatus, State};
use cosmic::iced::core::text::{LineHeight, Wrapping};
use cosmic::iced::widget::{Scrollable, stack};
use cosmic::iced::{Alignment, Length, Padding, Size};
use cosmic::{Element, Renderer, Theme, font, theme, widget};
use std::borrow::Cow;
use std::ops::Range;

/// The text is no wider than this, to be easy to read.
const MAX_WIDTH: f32 = 760.0;
/// From this width text is largest, and below the other it is smallest.
const WIDE: f32 = 800.0;
const NARROW: f32 = 520.0;
/// Below this height the heading has no second line.
const SHORT: f32 = 280.0;
/// How visible text without times is, all of it equally.
const PLAIN_OPACITY: f32 = 0.9;
/// For the names of sections.
const LABEL_SIZE: f32 = 14.0;
const LABEL_OPACITY: f32 = 0.7;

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
            Some(lyrics) => widget::responsive(|size| plain(state, lyrics, size)).into(),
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

/// Lyrics without times, to read and scroll. They look like timed ones that nobody sings.
fn plain<'a>(state: &State, lyrics: &'a Lyrics, view: Size) -> Element<'a, Message> {
    let spacing = theme::spacing();
    let size = text_size(view.width) * SMALL;
    let between_lines = spacing.space_xxs;
    let between_stanzas = if view.width < NARROW || view.height < SHORT {
        spacing.space_m
    } else {
        spacing.space_l
    };
    // The column has its own spacing on both sides of the gap.
    let gap = between_stanzas.saturating_sub(2 * between_lines);

    let elements = parts(&lyrics.lines).into_iter().map(|part| {
        let (text, size, opacity, right_to_left) = match part {
            Part::Gap => return widget::space::vertical().height(gap).into(),
            Part::Label {
                text,
                right_to_left,
            } => (text, LABEL_SIZE, LABEL_OPACITY, right_to_left),
            Part::Line(text) => (text, size, PLAIN_OPACITY, is_right_to_left(text)),
        };
        let text = widget::text(text)
            .size(size)
            .font(font::semibold())
            .line_height(LineHeight::Relative(LINE_HEIGHT))
            .wrapping(Wrapping::WordOrGlyph)
            .align_x(if right_to_left {
                Alignment::End
            } else {
                Alignment::Start
            })
            .width(Length::Fill);
        let track = state.lyrics.track.clone();
        SheetLine::new(text, track, size * LINE_HEIGHT, opacity).into()
    });
    // The first and the last line are clear of where they fade.
    let fade = FADE.min(view.height * LARGEST_FADE);
    let lines = widget::column::with_children(elements)
        .spacing(between_lines)
        .padding(
            Padding::from([0, spacing.space_xs])
                .top((fade - LABEL_SIZE * LINE_HEIGHT).max(0.0))
                .bottom(fade),
        )
        .max_width(MAX_WIDTH);
    scrollable(state, lines.into())
        .class(theme::iced::Scrollable::Minimal)
        .into()
}

/// The size of a line while it is sung.
fn text_size(width: f32) -> f32 {
    if width >= WIDE {
        32.0
    } else if width >= NARROW {
        28.0
    } else {
        24.0
    }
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
    let size = text_size(view.width);
    let playhead = Playhead {
        position: playback.position,
        playing: playback.status == PlayStatus::Playing,
    };
    // Named, as only the current one is looked for but all have to be of one kind.
    let id = |index: usize| widget::Id::new(format!("lyrics-row {index}"));
    let span = current.as_ref().map_or(0..1, Current::span);
    let target = id(span.start)..=id(span.end - 1);

    let padding = [spacing.space_xxs, spacing.space_xs];
    let elements = rows.into_iter().enumerate().map(|(index, row)| {
        let sung = current.as_ref().is_some_and(|c| c.rows.contains(&index));
        let opacity = opacity(index, (current.is_some() && following).then_some(&span));
        let start = row.start().filter(|_| !stopped);
        let (content, name) = match row {
            Row::Space => return widget::space::vertical().height(size).into(),
            Row::Line(line) => (Content::Text(pieces(line)), line.text.as_str().into()),
            Row::Break(time) => (Content::Dots(time), Cow::Owned(fl!("lyrics-break"))),
        };
        let empty = widget::space::vertical().height(Length::Fill);
        let button = widget::button::custom(empty)
            .name(name)
            .class(row_class())
            .width(Length::Fill)
            .height(Length::Fill)
            .on_press_maybe(start.map(Message::SeekTo));
        LyricRow::new(id(index), content, size, button)
            .sung(sung)
            .opacity(opacity)
            .playhead(playhead)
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
        // As its words are until they are sung, so that it only gets brighter.
        Some(1) => COMING,
        Some(2) => 0.48,
        _ => 0.42,
    }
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
}
