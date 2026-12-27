// SPDX-License-Identifier: GPL-3.0-only

//! What the queue plays next, in the context drawer.

use super::virtual_list::VirtualList;
use super::{artwork, ellipsized, format, icon_button, icons, row_class};
use crate::fl;
use crate::message::Message;
use crate::model::{RepeatMode, State};
use cosmic::iced::{Alignment, Length};
use cosmic::{Element, theme, widget};
use std::time::Duration;

const ROW_HEIGHT: f32 = artwork::ROW_SIZE + 12.0;
/// Room for the button that removes a row, which lies on top of it.
const REMOVE_WIDTH: f32 = 32.0;

/// Summary and actions, which stay in place above the list.
pub fn header(state: &State) -> Element<'_, Message> {
    let spacing = theme::spacing();
    let rows = &state.up_next;
    let mut details = Vec::new();
    if !rows.is_empty() {
        details.push(format::track_count(rows.len()));
    }
    let length: Duration = rows.iter().filter_map(|row| row.track.duration).sum();
    if !length.is_zero() {
        details.push(format::total(length));
    }
    let repeats = state.playback.repeat == RepeatMode::One && state.playback.current.is_some();
    let text = widget::column::with_capacity(2)
        .push(ellipsized(widget::text::caption(format::join(details))))
        .push_maybe(
            (repeats && !rows.is_empty()).then(|| widget::text::caption(fl!("up-next-repeat-one"))),
        )
        .width(Length::Fill);
    widget::row::with_capacity(2)
        .push(text)
        .push(
            widget::button::standard(fl!("reshuffle"))
                .leading_icon(widget::icon::from_name(icons::SHUFFLE))
                .on_press_maybe((rows.len() > 1).then_some(Message::Reshuffle)),
        )
        .spacing(spacing.space_xs)
        .align_y(Alignment::Center)
        .into()
}

pub fn view(state: &State) -> Element<'_, Message> {
    if state.up_next.is_empty() {
        return empty(state);
    }
    VirtualList::new(state.up_next.len(), ROW_HEIGHT, |index| row(state, index))
        .on_scroll(Message::UpNextScrolled)
        .into()
}

fn empty(state: &State) -> Element<'_, Message> {
    let body = match state.playback.repeat {
        _ if state.playback.current.is_none() => fl!("empty-queue-body"),
        RepeatMode::Off => fl!("up-next-last"),
        RepeatMode::All => fl!("up-next-repeat-all"),
        RepeatMode::One => fl!("up-next-repeat-one"),
    };
    widget::column::with_capacity(2)
        .push(widget::text::heading(fl!("up-next-empty")))
        .push(widget::text::body(body))
        .spacing(theme::spacing().space_xxs)
        .into()
}

fn row(state: &State, index: usize) -> Element<'_, Message> {
    let spacing = theme::spacing();
    let entry = &state.up_next[index];
    let track = &entry.track;
    let subtitle = format::join([
        track.artist.clone().unwrap_or_default(),
        track.album.clone().unwrap_or_default(),
    ]);
    let text = widget::column::with_capacity(2)
        .push(ellipsized(widget::text::body(track.display_title())))
        .push_maybe((!subtitle.is_empty()).then(|| ellipsized(widget::text::caption(subtitle))))
        .width(Length::Fill);
    let content = widget::row::with_capacity(4)
        .push(artwork::cover(
            state.covers.get(&track.id),
            icons::TRACK,
            artwork::ROW_SIZE,
        ))
        .push(text)
        .push(widget::text::caption(
            track.duration.map(format::clock).unwrap_or_default(),
        ))
        .push(widget::space::horizontal().width(REMOVE_WIDTH))
        .spacing(spacing.space_xs)
        .align_y(Alignment::Center)
        .height(Length::Fill);
    let skip = widget::button::custom(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding([0, spacing.space_xxs])
        .class(row_class())
        .on_press_maybe(entry.available.then_some(Message::SkipTo(entry.position)));
    // On top of the row's button rather than in it, as a press would reach both.
    let remove = widget::container(
        icon_button(
            icons::REMOVE,
            fl!("remove-from-queue"),
            Some(Message::RemoveFromQueue(entry.position)),
        )
        .padding(8),
    )
    .padding([0, spacing.space_xxs])
    .align_x(Alignment::End)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .height(Length::Fill);
    cosmic::iced::widget::stack![skip, remove].into()
}
