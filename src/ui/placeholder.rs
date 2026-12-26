// SPDX-License-Identifier: GPL-3.0-only

//! What a page shows when it has nothing to list.

use super::icons;
use crate::fl;
use crate::message::Message;
use crate::model::{Page, ScanStatus, State};
use cosmic::iced::Alignment;
use cosmic::iced::Length;
use cosmic::{Element, theme, widget};

/// For pages that show the library.
pub fn library(state: &State) -> Element<'_, Message> {
    let folder = state.music_dir.display().to_string();
    match &state.scan {
        ScanStatus::Scanning if state.library.is_empty() => view(
            widget::indeterminate_circular().size(48.0).into(),
            fl!("scanning-title"),
            fl!("scanning-body", folder = folder),
            None,
        ),
        ScanStatus::Failed(why) if state.library.is_empty() => view(
            icon("dialog-error-symbolic"),
            fl!("scan-failed-title"),
            fl!("scan-failed-body", folder = folder, reason = why.as_str()),
            Some((fl!("rescan"), Message::Rescan)),
        ),
        _ if state.library.is_empty() => view(
            icon("folder-music-symbolic"),
            fl!("empty-library-title"),
            fl!("empty-library-body", folder = folder),
            Some((fl!("rescan"), Message::Rescan)),
        ),
        _ if searching(state) => no_results(state),
        _ => view(
            icon(icons::TRACK),
            fl!("nothing-here-title"),
            fl!("nothing-here-body"),
            None,
        ),
    }
}

/// For a page of tracks without rows.
pub fn tracks(state: &State) -> Element<'_, Message> {
    match state.page {
        Page::Queue if searching(state) => no_results(state),
        Page::Queue => view(
            icon(icons::QUEUE),
            fl!("empty-queue-title"),
            fl!("empty-queue-body"),
            None,
        ),
        Page::Playlist(id) => {
            let empty = state
                .playlists
                .iter()
                .find(|playlist| playlist.id == id)
                .is_none_or(|playlist| playlist.tracks.is_empty());
            if !empty && searching(state) {
                no_results(state)
            } else {
                view(
                    icon(icons::PLAYLIST),
                    fl!("empty-playlist-title"),
                    fl!("empty-playlist-body"),
                    None,
                )
            }
        }
        _ => library(state),
    }
}

fn searching(state: &State) -> bool {
    !state.search.trim().is_empty()
}

fn no_results(state: &State) -> Element<'_, Message> {
    view(
        icon(icons::SEARCH),
        fl!("no-results-title"),
        fl!("no-results-body", query = state.search.trim()),
        None,
    )
}

fn icon<'a>(name: &'static str) -> Element<'a, Message> {
    widget::icon::from_name(name).size(64).into()
}

fn view<'a>(
    graphic: Element<'a, Message>,
    title: String,
    body: String,
    action: Option<(String, Message)>,
) -> Element<'a, Message> {
    let spacing = theme::spacing();
    let text = widget::column::with_capacity(2)
        .push(widget::text::title4(title).align_x(Alignment::Center))
        .push(widget::text::body(body).align_x(Alignment::Center))
        .spacing(spacing.space_xxs)
        .align_x(Alignment::Center);
    let content = widget::column::with_capacity(3)
        .push(graphic)
        .push(text)
        .push_maybe(
            action.map(|(label, message)| widget::button::standard(label).on_press(message)),
        )
        .spacing(spacing.space_m)
        .align_x(Alignment::Center)
        .max_width(400.0);
    widget::container(content)
        .padding(spacing.space_s)
        .center(Length::Fill)
        .into()
}
