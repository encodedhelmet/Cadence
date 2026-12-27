// SPDX-License-Identifier: GPL-3.0-only

//! Loading the covers in view, and that of the current track.

use super::App;
use crate::covers::{self, Art, Job};
use crate::message::Message;
use crate::model::{AlbumRow, Page, Row, TrackId};
use crate::ui;
use cosmic::app::Task;
use std::ops::Range;

impl App {
    /// Loads the cover of the current track.
    pub(super) fn load_art(&mut self) -> Task<Message> {
        // Answers to earlier requests no longer count.
        self.art_request += 1;
        let request = self.art_request;
        let Some(track) = &self.state.playback.current else {
            self.state.playback.art = None;
            return Task::none();
        };
        // The old cover stays up until then, which avoids flicker within an album.
        let id = track.id.clone();
        let scale = self.scale;
        cosmic::task::future(async move {
            let load = move || covers::load(id, ui::LARGEST_COVER, scale).map(Art::new);
            let art = tokio::task::spawn_blocking(load).await;
            Message::ArtLoaded(request, art.ok().flatten())
        })
    }

    /// Starts to load the covers in view that are missing.
    pub(super) fn load_covers(&mut self) -> Task<Message> {
        Task::batch(self.cover_jobs().into_iter().map(|job| {
            cosmic::task::future(async move {
                let nothing = job.nothing();
                let loaded = tokio::task::spawn_blocking(move || job.run()).await;
                Message::CoversLoaded(loaded.unwrap_or(nothing))
            })
        }))
    }

    pub(super) fn cover_jobs(&mut self) -> Vec<Job> {
        let state = &mut self.state;
        // The lists may have become shorter since they were drawn.
        let within = |range: &Range<usize>, len: usize| {
            let end = range.end.min(len);
            range.start.min(end)..end
        };
        let of_rows = |rows: &'_ [Row]| -> Vec<(TrackId, Option<String>)> {
            let wanted = rows.iter().filter(|row| row.available);
            wanted
                .map(|row| (row.track.id.clone(), row.track.album.clone()))
                .collect()
        };
        let mut wanted = match state.page {
            Page::Artists => Vec::new(),
            Page::Albums => {
                let rows = state.album_rows();
                within(&self.in_view, rows.len())
                    .filter_map(|row| match rows.get(row) {
                        AlbumRow::Entry(index) => Some(&state.albums[index]),
                        _ => None,
                    })
                    .map(|album| (album.first.clone(), Some(album.album.clone())))
                    .collect()
            }
            _ => of_rows(&state.rows[within(&self.in_view, state.rows.len())]),
        };
        if state.up_next_open {
            let range = within(&self.up_next_in_view, state.up_next.len());
            wanted.extend(of_rows(&state.up_next[range]));
        }
        let wanted = wanted.iter().map(|(id, album)| (id, album.as_deref()));
        state.covers.request(wanted)
    }
}
