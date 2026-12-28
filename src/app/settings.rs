// SPDX-License-Identifier: GPL-3.0-only

//! Taking over and saving the settings.

use super::App;
use crate::config::Config;
use crate::message::Message;
use crate::model::{Page, VolumeWarning};
use cosmic::app::Task;
use cosmic::cosmic_config::CosmicConfigEntry;
use std::time::{Duration, Instant};

/// Settings are written once they have not changed for this long.
const SAVE_DELAY: Duration = Duration::from_millis(500);
/// How long changes reported by the configuration may be echoes of our own.
const ECHO_PERIOD: Duration = Duration::from_secs(1);

impl App {
    pub(super) fn apply_config(&mut self) {
        let limit = self.config.volume_limit;
        let warning = VolumeWarning {
            on: self.config.volume_warning,
            limit: limit.clamp(VolumeWarning::MIN, VolumeWarning::MAX),
        };
        self.state.volume_warning = warning;
        let volume = self.config.volume;
        let volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            Config::default().volume
        };
        // Nobody agreed to a louder one since Cadence was started.
        self.state.playback.volume = if warning.on {
            volume.min(f64::from(warning.limit) / 100.0)
        } else {
            volume
        };
        self.state.playback.repeat = self.config.repeat;
        if !matches!(self.state.page, Page::Album(..) | Page::Artist(_)) {
            self.state.sort = self.config.sort;
            self.state.sort_descending = self.config.sort_descending;
        }
        self.apply_volume();
        self.set_lyrics_online(self.config.lyrics_online);
        self.set_shuffle(self.config.shuffle);
    }

    /// Takes over the settings from the state, and writes them once they have settled.
    pub(super) fn settings_changed(&mut self) -> Task<Message> {
        self.config.volume = self.state.playback.volume;
        self.config.volume_warning = self.state.volume_warning.on;
        self.config.volume_limit = self.state.volume_warning.limit;
        self.config.shuffle = self.state.playback.shuffle;
        self.config.repeat = self.state.playback.repeat;
        self.config.lyrics_online = self.state.lyrics.online;
        if !matches!(self.state.page, Page::Album(..) | Page::Artist(_)) {
            self.config.sort = self.state.sort;
            self.config.sort_descending = self.state.sort_descending;
        }
        self.config_unsaved = true;
        self.config_revision += 1;
        let revision = self.config_revision;
        cosmic::task::future(async move {
            tokio::time::sleep(SAVE_DELAY).await;
            Message::SaveSettings(revision)
        })
    }

    /// The settings may have been changed elsewhere.
    pub(super) fn config_changed(&mut self, config: Config) {
        let saved = self.config_saved_at;
        let echo = self.config_unsaved || saved.is_some_and(|at| at.elapsed() < ECHO_PERIOD);
        if !echo && config != self.config {
            self.config = config;
            self.apply_config();
            self.refresh();
        }
    }

    pub(super) fn save_config(&mut self) {
        if self.config_unsaved {
            self.write_config();
            self.config_unsaved = false;
            self.config_saved_at = Some(Instant::now());
        }
    }

    pub(super) fn write_config(&self) {
        if let Some(file) = &self.config_file
            && let Err(why) = self.config.write_entry(file)
        {
            tracing::error!(%why, "saving the settings");
        }
    }
}
