// SPDX-License-Identifier: GPL-3.0-only

//! The volume, and asking before it gets loud.

use super::App;
use crate::message::Message;
use crate::model::{Dialog, percent};
use cosmic::app::Task;

impl App {
    /// The slider was moved. Stops at the limit of the warning until the user agrees to more.
    pub(super) fn move_volume(&mut self, volume: f64) -> Task<Message> {
        // More movements may have arrived together with the one that is asked about.
        let asking = matches!(self.state.dialog, Some(Dialog::LoudVolume(_)));
        if asking || !volume.is_finite() {
            return Task::none();
        }
        let warning = self.state.volume_warning;
        let wanted = percent(volume);
        let crosses = self.state.playback.percent() <= warning.limit && wanted > warning.limit;
        if warning.on && crosses {
            self.state.dialog = Some(Dialog::LoudVolume(wanted));
            self.set_volume(f64::from(warning.limit) / 100.0)
        } else {
            self.set_volume(volume)
        }
    }

    pub(super) fn set_volume(&mut self, volume: f64) -> Task<Message> {
        self.state.playback.volume = volume.clamp(0.0, 1.0);
        self.state.playback.muted = false;
        self.apply_volume();
        self.settings_changed()
    }
}
