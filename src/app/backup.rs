// SPDX-License-Identifier: GPL-3.0-only

//! Exporting everything to a backup, and importing one.

use super::App;
use crate::backup::{self, Contents, Exported, Restored};
use crate::message::Message;
use crate::{fl, playlists};
use cosmic::app::Task;

impl App {
    pub(super) fn export_backup(&mut self, include_music: bool) -> Task<Message> {
        if !self.state.can_export_backup() {
            return Task::none();
        }
        self.state.backup_running = true;
        let contents = Contents {
            config: self.config.clone(),
            playlists: self.state.playlists.clone(),
            library: self.state.library.clone(),
            music_dir: self.state.music_dir.clone(),
            include_music,
        };
        cosmic::task::future(async move {
            let result = backup::export(contents).await;
            Message::BackupExported(result.map_err(|why| {
                tracing::error!(error = format!("{why:#}"), "exporting a backup");
                why.to_string()
            }))
        })
    }

    pub(super) fn backup_exported(
        &mut self,
        result: Result<Option<Exported>, String>,
    ) -> Task<Message> {
        self.state.backup_running = false;
        self.toast(match result {
            Ok(None) => return Task::none(),
            Ok(Some(exported)) => fl!(
                "toast-backup-exported",
                file = exported.file,
                skipped = exported.skipped
            ),
            Err(why) => fl!("toast-backup-export-failed", reason = why),
        })
    }

    pub(super) fn import_backup(&mut self) -> Task<Message> {
        if self.state.backup_running {
            return Task::none();
        }
        self.state.backup_running = true;
        let music_dir = self.state.music_dir.clone();
        cosmic::task::future(async move {
            let result = backup::import(music_dir).await;
            Message::BackupImported(result.map_err(|why| {
                tracing::error!(error = format!("{why:#}"), "importing a backup");
                why.to_string()
            }))
        })
    }

    pub(super) fn backup_imported(
        &mut self,
        result: Result<Option<Restored>, String>,
    ) -> Task<Message> {
        self.state.backup_running = false;
        let restored = match result {
            Ok(None) => return Task::none(),
            Ok(Some(restored)) => restored,
            Err(why) => return self.toast(fl!("toast-backup-import-failed", reason = why)),
        };

        let mut added = 0;
        for (name, tracks) in restored.playlists {
            let all = &mut self.state.playlists;
            if all.iter().any(|p| p.name == name && p.tracks == tracks) {
                continue;
            }
            let name = playlists::unused_name(all, &name);
            added += usize::from(playlists::create(all, &name, tracks).is_some());
        }

        let volume = self.state.playback.volume;
        self.config = restored.config;
        // Something may be playing, and must not get louder all of a sudden.
        self.config.volume = self.config.volume.min(volume);
        self.apply_config();
        self.refresh();

        let mut tasks = vec![self.settings_changed()];
        if added > 0 {
            tasks.push(self.playlists_changed());
        }
        if restored.copied + restored.extras > 0 {
            // Even if a scan is under way, as that may have passed the new files already.
            tasks.push(self.scan(false));
        }
        tasks.push(self.toast(fl!(
            "toast-backup-imported",
            playlists = added,
            songs = restored.copied,
            failed = restored.failed
        )));
        Task::batch(tasks)
    }
}
