// SPDX-License-Identifier: GPL-3.0-only

//! The library, the pages that show it, and searching and sorting them.

use super::App;
use crate::library::{self, Index, Query};
use crate::library_cache::Cache;
use crate::message::Message;
use crate::model::{Page, Row, ScanStatus, SortKey, TRACK_LIST, Track, TrackId};
use crate::{fl, ui};
use cosmic::app::Task;
use cosmic::iced::widget::{operation::scroll_by, scrollable};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The navigation bar with the space around it, and that around the content.
const NAV_WIDTH: f32 = 288.0;
const CONTENT_MARGIN: f32 = 14.0;

impl App {
    pub(super) fn cache_for(&self, dir: &Path) -> Option<Cache> {
        let (music_dir, cache) = self.library_cache.as_ref()?;
        (dir == music_dir).then(|| cache.clone())
    }

    /// Looks for music. Reads files again that seem unchanged only if `fresh` is set.
    pub(super) fn scan(&mut self, fresh: bool) -> Task<Message> {
        self.state.scan = ScanStatus::Scanning;
        // Results of earlier scans no longer count.
        self.scan_request += 1;
        let request = self.scan_request;
        let dir = self.state.music_dir.clone();
        let cache = self.cache_for(&dir);
        cosmic::task::future(async move {
            let scan = move || match cache {
                Some(cache) => library::scan_cached(&dir, &cache, fresh),
                None => library::scan(&dir),
            };
            let result = tokio::task::spawn_blocking(scan).await;
            let result = result.unwrap_or_else(|why| {
                tracing::error!(%why, "scanning");
                Err(fl!("scan-crashed"))
            });
            Message::LibraryLoaded(request, result)
        })
    }

    pub(super) fn rescan(&mut self, fresh: bool) -> Task<Message> {
        match self.state.scan {
            ScanStatus::Scanning => Task::none(),
            _ => self.scan(fresh),
        }
    }

    pub(super) fn open_folder(&mut self, dir: PathBuf) -> Task<Message> {
        if dir == self.state.music_dir {
            return self.rescan(false);
        }
        self.state.music_dir = dir;
        // If the new folder cannot be read, the old one must not seem to be it.
        self.state.library.clear();
        self.index = Index::default();
        let scan = self.scan(false);
        // The open page may be about an album or artist of the old folder.
        self.open(Page::Songs);
        scan
    }

    pub(super) fn library_loaded(
        &mut self,
        request: u64,
        result: Result<Vec<Arc<Track>>, String>,
    ) -> Task<Message> {
        if request != self.scan_request {
            return Task::none();
        }
        let mut failure = Task::none();
        match result {
            Ok(tracks) => {
                self.index = Index::new(&tracks);
                self.state.library = tracks.into_iter().map(|t| (t.id.clone(), t)).collect();
                self.state.scan = ScanStatus::Ready;
            }
            Err(why) => {
                // The page only shows this in place of a library.
                if !self.state.library.is_empty() {
                    failure = self.toast(why.clone());
                }
                self.state.scan = ScanStatus::Failed(why);
            }
        }
        self.refresh();
        self.refresh_up_next();
        self.state.covers.refresh();
        let art = Task::batch([failure, self.load_art()]);
        // The tags of the current track may have been edited.
        if let Some(current) = &self.state.playback.current
            && let Some(track) = self.state.library.get(&current.id)
        {
            self.state.playback.current = Some(track.clone());
            return Task::batch([art, self.update_title()]);
        }
        art
    }

    pub(super) fn open(&mut self, page: Page) {
        // Albums and artists open in album order, whatever order the songs are in.
        (self.state.sort, self.state.sort_descending) = match page {
            Page::Album(..) | Page::Artist(_) => (SortKey::Album, false),
            _ => (self.config.sort, self.config.sort_descending),
        };
        self.state.page = page;
        self.state.rows_changed();
        self.uncover_page();
        self.close_search();
        self.refresh();
        self.activate_nav();
    }

    pub(super) fn scroll_tracks(&self, pixels: f32) -> Task<Message> {
        let offset = scrollable::AbsoluteOffset { x: 0.0, y: pixels };
        scroll_by(TRACK_LIST, offset)
    }

    /// Closes whatever is shown in place of the page.
    pub(super) fn uncover_page(&mut self) {
        self.close_lyrics();
        if self.up_next_covers() {
            self.state.up_next_open = false;
        }
    }

    /// Whether something is shown in place of the page, or a dialog above it.
    pub(super) fn page_covered(&self) -> bool {
        self.state.dialog.is_some()
            || self.state.lyrics.open
            || (self.state.up_next_open && self.up_next_covers())
    }

    /// Whether the window is too narrow for what is up next to be beside the page.
    pub(super) fn up_next_covers(&self) -> bool {
        // The navigation bar is beside the page, too, unless there is little room.
        let nav = if self.core.nav_bar_active() && !self.core.is_condensed() {
            NAV_WIDTH
        } else {
            0.0
        };
        self.window_width / self.core.scale_factor() - nav < ui::SPLIT_WIDTH + CONTENT_MARGIN
    }

    pub(super) fn refresh_up_next(&mut self) {
        let mut rows = self.rows(self.queue.tracks().cloned(), &Query::default());
        self.state.up_next = rows.split_off(self.queue.upcoming().min(rows.len()));
    }

    /// Recomputes what the current page lists.
    pub(super) fn refresh(&mut self) {
        let query = Query::new(&self.state.search);
        self.state.albums = self.index.albums(&query);
        self.state.artists = self.index.artists(&query);
        let rows = match &self.state.page {
            Page::Albums | Page::Artists => Vec::new(),
            Page::Queue => self.rows(self.queue.tracks().cloned(), &query),
            Page::Playlist(id) => match self.state.playlist(*id) {
                Some(playlist) => self.rows(
                    playlist.tracks.iter().map(|path| path.as_path().into()),
                    &query,
                ),
                None => Vec::new(),
            },
            page => self
                .index
                .tracks(page, &query, self.state.sort, self.state.sort_descending)
                .into_iter()
                .enumerate()
                .map(|(position, track)| Row {
                    track,
                    position,
                    available: true,
                })
                .collect(),
        };
        let same = |(a, b): (&Row, &Row)| a.position == b.position && a.track.id == b.track.id;
        let old = &self.state.rows;
        if rows.len() != old.len() || !rows.iter().zip(old).all(same) {
            self.state.rows_changed();
        }
        self.state.rows = rows;
    }

    pub(super) fn rows(&self, ids: impl Iterator<Item = TrackId>, query: &Query) -> Vec<Row> {
        // Do not declare everything missing before the first scan is through.
        let unknown = self.state.library.is_empty() && self.state.scan == ScanStatus::Scanning;
        ids.enumerate()
            .filter_map(|(position, id)| match self.state.library.get(&id) {
                Some(track) => self.index.matches(&id, query).then(|| Row {
                    track: track.clone(),
                    position,
                    available: true,
                }),
                None => {
                    let track = Track::untagged(&id);
                    query.matches_track(&track).then(|| Row {
                        track: Arc::new(track),
                        position,
                        available: unknown,
                    })
                }
            })
            .collect()
    }

    pub(super) fn sort(&mut self, key: SortKey) -> Task<Message> {
        // The queue and playlists have an order of their own.
        if matches!(self.state.page, Page::Queue | Page::Playlist(_)) {
            return Task::none();
        }
        self.state.sort_descending = self.state.sort == key && !self.state.sort_descending;
        self.state.sort = key;
        self.refresh();
        // Sorting one album or artist is not meant for the song list.
        if matches!(self.state.page, Page::Album(..) | Page::Artist(_)) {
            return Task::none();
        }
        self.settings_changed()
    }

    pub(super) fn close_search(&mut self) {
        if !self.state.search.is_empty() {
            self.state.rows_changed();
        }
        self.state.search.clear();
        self.state.search_active = false;
    }
}
