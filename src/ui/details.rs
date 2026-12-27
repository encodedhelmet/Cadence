// SPDX-License-Identifier: GPL-3.0-only

//! The track details in the context drawer.

use super::{artwork, format, icons};
use crate::fl;
use crate::message::Message;
use crate::model::{State, Track, TrackId};
use cosmic::iced::{Alignment, Length};
use cosmic::{Element, theme, widget};
use std::sync::Arc;

pub const COVER_SIZE: f32 = 160.0;

/// Details of the given track, or of the one now playing.
pub fn view<'a>(state: &'a State, id: Option<&TrackId>) -> Element<'a, Message> {
    let current = state.playback.current.as_ref();
    let Some(track) = id.map_or(current, |id| find(state, id)) else {
        return widget::text::body(fl!("track-missing")).into();
    };
    let playing = current.is_some_and(|current| current.id == track.id);
    let cover = state
        .playback
        .art
        .as_ref()
        .map(|art| &art.cover)
        .filter(|_| playing);

    let tags = section(
        fl!("tags"),
        [
            (fl!("title"), track.title.clone()),
            (fl!("artist"), track.artist.clone()),
            (fl!("album"), track.album.clone()),
            (fl!("album-artist"), track.album_artist.clone()),
            (fl!("composer"), track.composer.clone()),
            (fl!("genre"), track.genre.clone()),
            (fl!("year"), track.year.map(|year| year.to_string())),
            (
                fl!("track-number"),
                position(track.track_number, track.track_total),
            ),
            (
                fl!("disc-number"),
                position(track.disc_number, track.disc_total),
            ),
        ],
    );
    let audio = section(
        fl!("audio"),
        [
            (fl!("length"), track.duration.map(format::clock)),
            (fl!("codec"), track.codec.clone()),
            (
                fl!("bitrate"),
                track
                    .bitrate
                    .map(|rate| fl!("kilobits-per-second", rate = rate.to_string())),
            ),
            (
                fl!("sample-rate"),
                track
                    .sample_rate
                    .map(|rate| fl!("kilohertz", rate = format::kilohertz(rate))),
            ),
            (
                fl!("bit-depth"),
                track
                    .bit_depth
                    .map(|bits| fl!("bits", bits = bits.to_string())),
            ),
            (fl!("channels"), track.channels.map(channels)),
        ],
    );

    widget::column::with_capacity(5)
        .push_maybe(cover.map(|art| {
            widget::container(artwork::cover(Some(art), icons::TRACK, COVER_SIZE))
                .center_x(Length::Fill)
        }))
        .push_maybe(tags)
        .push_maybe(
            track
                .comment
                .clone()
                .map(|comment| block(fl!("comment"), comment)),
        )
        .push_maybe(audio)
        .push_maybe(section(fl!("file"), file(track)))
        .push(block(
            fl!("file-path"),
            track.id.to_string_lossy().into_owned(),
        ))
        .spacing(theme::spacing().space_m)
        .width(Length::Fill)
        .into()
}

fn find<'a>(state: &'a State, id: &TrackId) -> Option<&'a Arc<Track>> {
    state
        .library
        .get(id)
        .or_else(|| state.playback.current.as_ref().filter(|t| t.id == *id))
}

fn file(track: &Track) -> [(String, Option<String>); 1] {
    [(
        fl!("file-size"),
        (track.file_size > 0).then(|| format::file_size(track.file_size)),
    )]
}

/// `None` when no value is present.
fn section<'a, const N: usize>(
    title: String,
    entries: [(String, Option<String>); N],
) -> Option<Element<'a, Message>> {
    let entries: Vec<_> = entries
        .into_iter()
        .filter_map(|(label, value)| Some((label, value?)))
        .collect();
    if entries.is_empty() {
        return None;
    }
    let section = entries.into_iter().fold(
        widget::settings::section().title(title),
        |section, (label, value)| {
            section.add(
                widget::row::with_capacity(2)
                    .push(widget::text::body(label).width(Length::FillPortion(2)))
                    .push(
                        widget::selectable_text::body(value)
                            .width(Length::FillPortion(3))
                            .align_x(Alignment::End),
                    )
                    .spacing(theme::spacing().space_xs)
                    .align_y(Alignment::Center),
            )
        },
    );
    Some(section.into())
}

/// A section for a text too long to stand beside its label.
fn block<'a>(title: String, text: String) -> Element<'a, Message> {
    widget::settings::section()
        .title(title)
        .add(widget::selectable_text::body(text).width(Length::Fill))
        .into()
}

/// "3 of 12", or either number alone.
fn position(number: Option<u32>, total: Option<u32>) -> Option<String> {
    match (number, total) {
        (Some(number), Some(total)) => Some(fl!(
            "number-of-total",
            number = number.to_string(),
            total = total.to_string()
        )),
        (Some(number), None) => Some(number.to_string()),
        (None, _) => None,
    }
}

fn channels(count: u8) -> String {
    match count {
        1 => fl!("mono"),
        2 => fl!("stereo"),
        count => count.to_string(),
    }
}
