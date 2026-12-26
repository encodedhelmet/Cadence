// SPDX-License-Identifier: GPL-3.0-only

//! The Albums and Artists pages.

use super::virtual_list::VirtualList;
use super::{artwork, ellipsized, format, icons, page_padding, placeholder, scroll_gutter};
use crate::fl;
use crate::message::Message;
use crate::model::{AlbumEntry, AlbumRow, ArtistEntry, Page, State};
use cosmic::iced::{Alignment, Length};
use cosmic::{Element, theme, widget};

pub fn albums(state: &State) -> Element<'_, Message> {
    if state.albums.is_empty() {
        return placeholder::library(state);
    }
    let rows = state.album_rows();
    page(
        fl!("albums"),
        release_count(rows.albums, rows.singles()),
        format!("albums {}", state.search),
        VirtualList::new(rows.len(), row_height(), move |row| match rows.get(row) {
            AlbumRow::AlbumsHeading => heading(fl!("albums")),
            AlbumRow::SinglesHeading => heading(fl!("singles")),
            AlbumRow::Entry(index) => album(state, &state.albums[index]),
        })
        .on_scroll(Message::Scrolled),
    )
}

pub fn artists(state: &State) -> Element<'_, Message> {
    if state.artists.is_empty() {
        return placeholder::library(state);
    }
    page(
        fl!("artists"),
        fl!("artist-count", count = state.artists.len()),
        format!("artists {}", state.search),
        VirtualList::new(state.artists.len(), row_height(), |index| {
            artist(&state.artists[index])
        }),
    )
}

fn page<'a>(
    title: String,
    summary: String,
    id: String,
    list: VirtualList<'a, Message>,
) -> Element<'a, Message> {
    let spacing = theme::spacing();
    let list = widget::container(list).padding(scroll_gutter());
    widget::column::with_capacity(2)
        .push(
            widget::column::with_capacity(2)
                .push(widget::text::title3(title))
                .push(widget::text::caption(summary))
                .padding([0, spacing.space_xxs]),
        )
        .push(
            widget::scrollable(list)
                .id(widget::Id::new(id))
                .height(Length::Fill),
        )
        .spacing(spacing.space_s)
        .padding(page_padding())
        .into()
}

fn row_height() -> f32 {
    artwork::ROW_SIZE + 2.0 * f32::from(theme::spacing().space_xxs)
}

/// Leaves out the kind that there is none of.
fn release_count(albums: usize, singles: usize) -> String {
    let mut parts = [String::new(), String::new()];
    if albums > 0 || singles == 0 {
        parts[0] = fl!("album-count", count = albums);
    }
    if singles > 0 {
        parts[1] = fl!("single-count", count = singles);
    }
    format::join(parts)
}

/// The start of a section, as high as the other rows.
fn heading<'a>(text: String) -> Element<'a, Message> {
    let spacing = theme::spacing();
    widget::container(widget::text::heading(text))
        .padding([spacing.space_xxs, spacing.space_xs])
        .height(Length::Fill)
        .align_y(Alignment::End)
        .into()
}

fn album<'a>(state: &'a State, entry: &'a AlbumEntry) -> Element<'a, Message> {
    let title = if entry.album.is_empty() {
        fl!("unknown-album")
    } else {
        entry.album.clone()
    };
    row(
        artwork::cover(
            state.covers.get(&entry.first),
            icons::ALBUM,
            artwork::ROW_SIZE,
        ),
        title,
        format::join([
            entry.artist.clone().unwrap_or_default(),
            entry.year.map(|year| year.to_string()).unwrap_or_default(),
            format::track_count(entry.track_count),
        ]),
        Page::Album(entry.album.clone(), entry.artist.clone()),
    )
}

fn artist(entry: &ArtistEntry) -> Element<'_, Message> {
    let title = if entry.artist.is_empty() {
        fl!("unknown-artist")
    } else {
        entry.artist.clone()
    };
    row(
        artwork::fallback(icons::ARTIST, artwork::ROW_SIZE),
        title,
        format::join([
            release_count(entry.album_count, entry.single_count),
            format::track_count(entry.track_count),
        ]),
        Page::Artist(entry.artist.clone()),
    )
}

fn row<'a>(
    cover: Element<'a, Message>,
    title: String,
    subtitle: String,
    page: Page,
) -> Element<'a, Message> {
    let spacing = theme::spacing();
    let text = widget::column::with_capacity(2)
        .push(ellipsized(widget::text::body(title)))
        .push(ellipsized(widget::text::caption(subtitle)))
        .width(Length::Fill);
    let content = widget::row::with_capacity(3)
        .push(cover)
        .push(text)
        .push(widget::icon::from_name("go-next-symbolic").size(16))
        .spacing(spacing.space_xs)
        .align_y(Alignment::Center);
    widget::button::custom(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding([spacing.space_xxs, spacing.space_xs])
        .class(super::row_class())
        .on_press(Message::Open(page))
        .into()
}
