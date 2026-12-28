// SPDX-License-Identifier: GPL-3.0-only

//! Selecting rows, and what is done with all of them at once.

use super::App;
use crate::fl;
use crate::message::Message;
use crate::model::{Page, TrackId};
use cosmic::app::Task;

impl App {
    pub(super) fn select_row(&mut self, index: usize) {
        if index < self.state.rows.len() {
            self.state.selection.toggle(index);
        }
    }

    pub(super) fn select_to(&mut self, index: usize, keep: bool) {
        if index < self.state.rows.len() {
            self.state.selection.extend(index, keep);
        }
    }

    pub(super) fn select_all(&mut self) {
        // What the user cannot see should not change.
        if !self.page_covered() {
            self.state.selection.all(self.state.rows.len());
        }
    }

    /// The selected tracks whose files exist, in the order they are listed.
    pub(super) fn selected_tracks(&self) -> Vec<TrackId> {
        self.state
            .selected_rows()
            .filter(|row| row.available)
            .map(|row| row.track.id.clone())
            .collect()
    }

    pub(super) fn new_playlist_from_selected(&mut self) -> Task<Message> {
        let tracks = self.selected_tracks();
        if tracks.is_empty() {
            return Task::none();
        }
        self.handle(Message::NewPlaylistDialog(tracks))
    }

    pub(super) fn remove_selected(&mut self) -> Task<Message> {
        let positions: Vec<usize> = self.state.selected_rows().map(|row| row.position).collect();
        if positions.is_empty() {
            return Task::none();
        }
        let removal = match self.state.page {
            Page::Queue => self.remove_from_queue(&positions),
            Page::Playlist(id) => {
                self.edit_playlists(|all| crate::playlists::remove(all, id, &positions))
            }
            _ => return Task::none(),
        };
        let toast = self.toast(fl!("toast-removed-count", count = positions.len()));
        Task::batch([removal, toast])
    }
}
