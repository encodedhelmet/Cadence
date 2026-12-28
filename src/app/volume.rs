// SPDX-License-Identifier: GPL-3.0-only

//! The volume, and asking before it gets loud.

use super::App;
use crate::message::Message;
use crate::model::{Dialog, percent};
use cosmic::app::Task;

impl App {
    /// The slider was dragged. Stops at the limit of the warning until the user agrees to more.
    pub(super) fn drag_volume(&mut self, volume: f64) -> Task<Message> {
        if !volume.is_finite() {
            return Task::none();
        }
        let warning = self.state.volume_warning;
        let wanted = percent(volume);
        let crosses = self.state.playback.percent() <= warning.limit && wanted > warning.limit;
        if warning.on && crosses {
            self.loud_volume = Some(wanted);
            self.set_volume(f64::from(warning.limit) / 100.0)
        } else {
            self.loud_volume = None;
            self.set_volume(volume)
        }
    }

    /// Asks about the volume that was held back. Not before the slider is released: a dialog takes
    /// the release from it, and it would go on following the pointer.
    pub(super) fn volume_released(&mut self) {
        if let Some(wanted) = self.loud_volume.take() {
            self.state.dialog = Some(Dialog::LoudVolume(wanted));
        }
    }

    pub(super) fn set_volume(&mut self, volume: f64) -> Task<Message> {
        self.state.playback.volume = volume.clamp(0.0, 1.0);
        self.state.playback.muted = false;
        self.apply_volume();
        self.settings_changed()
    }
}
