// SPDX-License-Identifier: GPL-3.0-only

//! Playlists, their dialogs, and importing and exporting them.

use super::App;
use crate::export::{self, Exported};
use crate::message::Message;
use crate::model::{Dialog, Page, Playlist, PlaylistId, TrackId};
use crate::{fl, import, playlists};
use cosmic::app::Task;

impl App {
    pub(super) fn add_to_playlist(&mut self, id: PlaylistId, tracks: &[TrackId]) -> Task<Message> {
        if !playlists::add(&mut self.state.playlists, id, tracks) {
            return Task::none();
        }
        let playlist = self.state.playlist(id);
        let name = playlist.map(|playlist| playlist.name.as_str());
        let name = name.unwrap_or_default();
        let text = match tracks {
            [track] => {
                let title = self.track(track).display_title();
                fl!("toast-added", title = title, playlist = name)
            }
            _ => fl!("toast-added-count", count = tracks.len(), playlist = name),
        };
        Task::batch([self.playlists_changed(), self.toast(text)])
    }

    /// `edit` returns whether it changed anything.
    pub(super) fn edit_playlists(
        &mut self,
        edit: impl FnOnce(&mut [Playlist]) -> bool,
    ) -> Task<Message> {
        if edit(&mut self.state.playlists) {
            self.playlists_changed()
        } else {
            Task::none()
        }
    }

    /// Moves tracks that were dragged. If they were the selected ones, they stay selected.
    pub(super) fn move_tracks(
        &mut self,
        id: PlaylistId,
        positions: &[usize],
        gap: usize,
    ) -> Task<Message> {
        let selected = self.state.page == Page::Playlist(id)
            && self
                .state
                .selected_rows()
                .map(|row| row.position)
                .eq(positions.iter().copied());
        let mut moved = false;
        let saved = self.edit_playlists(|all| {
            moved = playlists::move_tracks(all, id, positions, gap);
            moved
        });
        if moved && selected {
            let len = self.state.playlist(id).map_or(0, |p| p.tracks.len());
            let gap = gap.min(len);
            let start = gap - positions.iter().filter(|p| **p < gap).count();
            let places = start..start + positions.len();
            let rows = self.state.rows.iter().enumerate();
            let rows = rows.filter(|(_, row)| places.contains(&row.position));
            let rows = rows.map(|(index, _)| index).collect();
            self.state.selection.set(rows);
        }
        saved
    }

    pub(super) fn confirm_dialog(&mut self) -> Task<Message> {
        match self.state.dialog.take() {
            Some(Dialog::NewPlaylist(name, tracks)) => {
                let paths = tracks.iter().map(|id| id.to_path_buf()).collect();
                match playlists::create(&mut self.state.playlists, &name, paths) {
                    Some(id) => {
                        // Stay with the track that was added, but show an empty new playlist.
                        if tracks.is_empty() {
                            self.open(Page::Playlist(id));
                        }
                        return self.playlists_changed();
                    }
                    None => self.state.dialog = Some(Dialog::NewPlaylist(name, tracks)),
                }
            }
            Some(Dialog::RenamePlaylist(id, name)) => {
                if playlists::rename(&mut self.state.playlists, id, &name) {
                    return self.playlists_changed();
                }
                self.state.dialog = Some(Dialog::RenamePlaylist(id, name));
            }
            Some(Dialog::DeletePlaylist(id)) => {
                if playlists::delete(&mut self.state.playlists, id) {
                    if self.state.page == Page::Playlist(id) {
                        self.open(Page::Songs);
                    }
                    return self.playlists_changed();
                }
            }
            Some(Dialog::ExportPlaylist(id, options)) => return self.export_playlist(id, options),
            Some(Dialog::LoudVolume(percent)) => {
                return self.set_volume(f64::from(percent) / 100.0);
            }
            Some(Dialog::ExportBackup(include_music)) => return self.export_backup(include_music),
            Some(Dialog::ImportBackup) => return self.import_backup(),
            None => (),
        }
        Task::none()
    }

    fn export_playlist(&self, id: PlaylistId, options: export::Options) -> Task<Message> {
        let Some(playlist) = self.state.playlist(id) else {
            return Task::none();
        };
        let name = playlist.name.clone();
        let entries = export::entries(playlist, &self.state.library);
        let music_dir = self.state.music_dir.clone();
        cosmic::task::future(async move {
            let result = export::export(name.clone(), entries, options, music_dir).await;
            let result = result.map_err(|why| {
                tracing::error!(error = format!("{why:#}"), "exporting a playlist");
                why.to_string()
            });
            Message::PlaylistExported(name, result)
        })
    }

    pub(super) fn playlist_exported(
        &mut self,
        name: String,
        result: Result<Option<Exported>, String>,
    ) -> Task<Message> {
        let text = match result {
            Ok(None) => return Task::none(),
            Ok(Some(exported)) if exported.absolute_instead => {
                fl!("toast-exported-absolute", name = name, file = exported.file)
            }
            Ok(Some(exported)) => fl!("toast-exported", name = name, file = exported.file),
            Err(why) => fl!("toast-export-failed", name = name, reason = why),
        };
        self.toast(text)
    }

    pub(super) fn import_playlists(&self) -> Task<Message> {
        let library = self.state.library.keys().cloned().collect();
        cosmic::task::future(async move {
            let result = import::import(library).await.map_err(|why| {
                tracing::error!(error = format!("{why:#}"), "importing playlists");
                why.to_string()
            });
            Message::PlaylistsImported(result)
        })
    }

    pub(super) fn playlists_imported(
        &mut self,
        result: Result<Vec<import::Outcome>, String>,
    ) -> Task<Message> {
        let outcomes = match result {
            Ok(outcomes) => outcomes,
            Err(why) => return self.toast(fl!("toast-import-unavailable", reason = why)),
        };
        let mut tasks = Vec::new();
        let mut first = None;
        for (file, outcome) in outcomes {
            let text = match outcome {
                Ok(imported) => {
                    let name = playlists::unused_name(&self.state.playlists, &imported.name);
                    let id = playlists::create(&mut self.state.playlists, &name, imported.tracks);
                    first = first.or(id);
                    fl!(
                        "toast-imported",
                        name = name,
                        found = imported.found,
                        missing = imported.missing,
                        streams = imported.streams
                    )
                }
                Err(why) => fl!("toast-import-failed", file = file, reason = why),
            };
            tasks.push(self.toast(text));
        }
        if let Some(id) = first {
            self.open(Page::Playlist(id));
            tasks.push(self.playlists_changed());
        }
        Task::batch(tasks)
    }

    pub(super) fn playlists_changed(&mut self) -> Task<Message> {
        self.rebuild_nav();
        if matches!(self.state.page, Page::Playlist(_)) {
            self.refresh();
        }
        let Some(store) = &self.store else {
            return Task::none();
        };
        if let Err(why) = store.save(&self.state.playlists) {
            tracing::error!(error = format!("{why:#}"), "saving the playlists");
            return self.toast(fl!("toast-playlists-unsaved"));
        }
        Task::none()
    }
}
