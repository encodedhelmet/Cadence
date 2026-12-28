// SPDX-License-Identifier: GPL-3.0-only

//! The entries of the navigation bar.

use super::App;
use crate::fl;
use crate::model::{Page, PlaylistId};
use crate::ui::icons;
use cosmic::widget::icon;
use cosmic::widget::segmented_button::{InsertPosition, ReorderEvent};

/// Marks the entry of the navigation bar that creates a playlist.
pub(super) struct NewPlaylistButton;

impl App {
    pub(super) fn rebuild_nav(&mut self) {
        self.nav.clear();
        for (name, icon_name, page) in [
            (fl!("songs"), icons::TRACK, Page::Songs),
            (fl!("albums"), icons::ALBUM, Page::Albums),
            (fl!("artists"), icons::ARTIST, Page::Artists),
            (fl!("queue"), icons::QUEUE, Page::Queue),
        ] {
            self.nav
                .insert()
                .text(name)
                .icon(icon::from_name(icon_name))
                .data(page);
        }
        for (i, playlist) in self.state.playlists.iter().enumerate() {
            self.nav
                .insert()
                .text(playlist.name.clone())
                .icon(icon::from_name(icons::PLAYLIST))
                .data(Page::Playlist(playlist.id))
                .divider_above(i == 0);
        }
        self.nav
            .insert()
            .text(fl!("new-playlist"))
            .icon(icon::from_name(icons::ADD))
            .data(NewPlaylistButton)
            .divider_above(self.state.playlists.is_empty());
        self.activate_nav();
    }

    /// Which playlist was dragged, and to which of the spaces between playlists, where 0 is above
    /// the first. `None` if it was another entry, or if an entry is gone, as each rebuild
    /// replaces them all.
    pub(super) fn dropped_playlist(&self, event: ReorderEvent) -> Option<(PlaylistId, usize)> {
        let playlist = |entry| match self.nav.data(entry) {
            Some(Page::Playlist(id)) => Some(*id),
            _ => None,
        };
        let dragged = playlist(event.dragged)?;
        let target = self.nav.position(event.target)?;
        let above = self.nav.iter().take(usize::from(target));
        let gap = above.filter(|entry| playlist(*entry).is_some()).count();
        let after = playlist(event.target).is_some() && event.position == InsertPosition::After;
        Some((dragged, gap + usize::from(after)))
    }

    /// Highlights the current page, or the list it was opened from.
    pub(super) fn activate_nav(&mut self) {
        let page = match &self.state.page {
            Page::Album(..) => &Page::Albums,
            Page::Artist(_) => &Page::Artists,
            page => page,
        };
        let entry = self
            .nav
            .iter()
            .find(|id| self.nav.data::<Page>(*id) == Some(page));
        if let Some(entry) = entry {
            self.nav.activate(entry);
        }
    }
}
