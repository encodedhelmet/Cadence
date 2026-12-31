// SPDX-License-Identifier: GPL-3.0-only

//! Exporting everything to a backup, and importing one.

use super::App;
use crate::backup::{self, Restored};
use crate::message::Message;
use crate::{fl, playlists};
use cosmic::app::Task;

impl App {
    pub(super) fn export_backup(&mut self) -> Task<Message> {
        if self.state.backup_running {
            return Task::none();
        }
        self.state.backup_running = true;
        let config = self.config.clone();
        let playlists = self.state.playlists.clone();
        cosmic::task::future(async move {
            let result = backup::export(config, playlists).await;
            Message::BackupExported(result.map_err(|why| {
                tracing::error!(error = format!("{why:#}"), "exporting a backup");
                why.to_string()
            }))
        })
    }

    pub(super) fn backup_exported(
        &mut self,
        result: Result<Option<String>, String>,
    ) -> Task<Message> {
        self.state.backup_running = false;
        self.toast(match result {
            Ok(None) => return Task::none(),
            Ok(Some(file)) => fl!("toast-backup-exported", file = file),
            Err(why) => fl!("toast-backup-export-failed", reason = why),
        })
    }

    pub(super) fn import_backup(&mut self) -> Task<Message> {
        if self.state.backup_running {
            return Task::none();
        }
        self.state.backup_running = true;
        cosmic::task::future(async move {
            let result = backup::import().await;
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
        tasks.push(self.toast(fl!("toast-backup-imported", playlists = added)));
        Task::batch(tasks)
    }
}
