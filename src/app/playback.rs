// SPDX-License-Identifier: GPL-3.0-only

//! Playing, and moving through the queue.

use super::App;
use crate::fl;
use crate::library::Query;
use crate::message::Message;
use crate::model::{Page, PlayStatus, RepeatMode, Row, Track, TrackId};
use crate::player::{Player, PlayerEvent, PlayerEventKind};
use crate::queue::{Queue, Removed};
use cosmic::app::Task;
use std::sync::Arc;
use std::time::Duration;

/// Past this point, going back restarts the track instead.
const RESTART_AFTER: Duration = Duration::from_secs(3);
/// Give up on a queue after this many tracks in a row could not be played.
pub(super) const MAX_FAILURES: usize = 100;
/// Steps of the seek slider take effect once none has followed for this long. Seeking is too slow to
/// do it for each while a key is held.
const STEP_DELAY: Duration = Duration::from_millis(200);

impl App {
    /// The library's record of a track, or a bare one if it is not in there.
    pub(super) fn track(&self, id: &TrackId) -> Arc<Track> {
        self.state
            .library
            .get(id)
            .cloned()
            .unwrap_or_else(|| Arc::new(Track::untagged(id)))
    }

    pub(super) fn play_row(&mut self, index: usize) -> Task<Message> {
        let Some(row) = self.state.rows.get(index) else {
            return Task::none();
        };
        if self.state.page == Page::Queue {
            self.queue.jump(row.position);
        } else {
            if !row.available {
                let title = row.track.display_title();
                return self.toast(fl!("toast-missing", title = title));
            }
            let start = available_ids(&self.state.rows[..index]).len();
            self.queue.set(available_ids(&self.state.rows), Some(start));
        }
        self.failures = 0;
        self.play_current()
    }

    pub(super) fn play_all(&mut self) -> Task<Message> {
        let tracks: Vec<TrackId> = match self.state.page {
            // Start over from the order the tracks were queued in.
            Page::Queue if self.state.search.is_empty() => {
                self.queue.original_tracks().cloned().collect()
            }
            // These pages list no tracks, so play everything.
            Page::Albums | Page::Artists => self
                .index
                .tracks(
                    &Page::Songs,
                    &Query::default(),
                    self.config.sort,
                    self.config.sort_descending,
                )
                .iter()
                .map(|track| track.id.clone())
                .collect(),
            _ => available_ids(&self.state.rows),
        };
        if tracks.is_empty() {
            return Task::none();
        }
        self.queue.set(tracks, None);
        self.failures = 0;
        self.play_current()
    }

    pub(super) fn play_pause(&mut self) -> Task<Message> {
        // The shortcut works exactly when the button does.
        if !self.state.can_play() {
            return Task::none();
        }
        match self.state.playback.status {
            PlayStatus::Playing => {
                if let Some(player) = &self.player {
                    player.pause();
                }
                self.state.playback.status = PlayStatus::Paused;
                Task::none()
            }
            PlayStatus::Paused => {
                if let Some(player) = &self.player {
                    player.resume();
                }
                self.state.playback.status = PlayStatus::Playing;
                Task::none()
            }
            PlayStatus::Stopped => {
                self.failures = 0;
                if self.queue.is_empty() {
                    return self.play_all();
                }
                if self.finished || self.queue.current().is_none() {
                    // On to what was queued since, or else back to the start.
                    self.queue.advance(RepeatMode::All, true);
                }
                self.play_current()
            }
        }
    }

    /// Moves on, or stops at the end of the queue.
    pub(super) fn next(&mut self, record: bool) -> Task<Message> {
        // Repeating one track is about its end. Asked to move on, treat the queue as repeating.
        let repeat = match self.state.playback.repeat {
            RepeatMode::Off => RepeatMode::Off,
            RepeatMode::All | RepeatMode::One => RepeatMode::All,
        };
        if self.queue.advance(repeat, record) {
            self.play_current()
        } else {
            self.finish();
            Task::none()
        }
    }

    pub(super) fn previous(&mut self) -> Task<Message> {
        self.failures = 0;
        let position = self.player.as_ref().and_then(Player::position);
        let restart = position.unwrap_or(self.state.playback.position) > RESTART_AFTER;
        let from = self.going_back.or(self.queue.current_key());
        if !restart && self.queue.previous(self.state.playback.repeat) {
            return self.play_back(from);
        }
        if self.state.playback.status == PlayStatus::Stopped {
            if self.queue.current().is_some() {
                return self.play_current();
            }
        } else {
            self.seek(Duration::ZERO);
        }
        Task::none()
    }

    /// Plays the queue's current entry, having gone back to it `from` another.
    fn play_back(&mut self, from: Option<u64>) -> Task<Message> {
        let task = self.play_current();
        // There is no other if the entry that was current has been removed.
        self.going_back = from.or(self.queue.current_key());
        task
    }

    /// Plays the queue's current entry from the beginning.
    pub(super) fn play_current(&mut self) -> Task<Message> {
        let Some(id) = self.queue.current().cloned() else {
            self.stop();
            return self.show_current();
        };
        self.finished = false;
        self.going_back = None;
        if let Some(player) = &self.player {
            player.load(&id);
            self.state.playback.status = PlayStatus::Playing;
            // The audio server may have restored another volume for a new stream.
            self.apply_volume();
        }
        self.show_current()
    }

    /// Makes the queue's current entry the shown track, at the beginning.
    pub(super) fn show_current(&mut self) -> Task<Message> {
        let track = self.queue.current().map(|id| self.track(id));
        self.seek_target = None;
        let playback = &mut self.state.playback;
        playback.position = Duration::ZERO;
        playback.duration = track.as_ref().and_then(|track| track.duration);
        playback.current = track;
        self.queue_changed();
        Task::batch([self.load_art(), self.update_title()])
    }

    /// Stops at the end of the queue.
    pub(super) fn finish(&mut self) {
        self.stop();
        self.finished = true;
    }

    pub(super) fn stop(&mut self) {
        if let Some(player) = &self.player {
            player.stop();
        }
        self.finished = false;
        self.going_back = None;
        self.seek_target = None;
        self.state.playback.status = PlayStatus::Stopped;
        self.state.playback.position = Duration::ZERO;
    }

    /// Shows where the seek slider was moved to, without seeking yet.
    pub(super) fn preview_seek(&mut self, position: Duration) {
        self.seek_target = Some(position);
        self.seek_revision += 1;
        self.state.playback.position = position;
    }

    /// Moves on from the shown position, which includes earlier steps, and seeks a little later.
    pub(super) fn step_seek(&mut self, seconds: f64) -> Task<Message> {
        let playback = &self.state.playback;
        let target = (playback.position.as_secs_f64() + seconds).max(0.0);
        let Ok(mut position) = Duration::try_from_secs_f64(target) else {
            return Task::none();
        };
        if playback.status == PlayStatus::Stopped {
            return Task::none();
        }
        if let Some(duration) = playback.duration {
            position = position.min(duration);
        }
        self.preview_seek(position);
        let revision = self.seek_revision;
        cosmic::task::future(async move {
            tokio::time::sleep(STEP_DELAY).await;
            Message::SeekStepped(revision)
        })
    }

    pub(super) fn seek(&mut self, position: Duration) {
        self.seek_target = None;
        let Some(player) = &self.player else { return };
        if self.state.playback.status == PlayStatus::Stopped {
            return;
        }
        let position = match self.state.playback.duration {
            Some(duration) => position.min(duration),
            None => position,
        };
        if player.seek(position) {
            self.state.playback.position = position;
        } else if let Some(position) = player.position() {
            self.state.playback.position = position;
        }
    }

    pub(super) fn player_event(&mut self, event: PlayerEvent) -> Task<Message> {
        let Some(player) = &self.player else {
            return Task::none();
        };
        if event.generation != player.generation() {
            return Task::none();
        }
        // Moving on would start to play. Stopped, playing again tries the same track.
        let paused = self.state.playback.status == PlayStatus::Paused;
        match event.kind {
            PlayerEventKind::EndOfTrack => {
                // Some broken files just end at once. They must not repeat forever.
                if player.position().is_none_or(|position| position.is_zero()) {
                    if paused {
                        self.stop();
                        return Task::none();
                    }
                    return self.track_failed();
                }
                self.failures = 0;
                if self.state.playback.repeat == RepeatMode::One {
                    self.play_current()
                } else {
                    self.next(true)
                }
            }
            PlayerEventKind::Error(why) => {
                tracing::warn!(track = ?self.queue.current(), %why, "unplayable");
                let title = match &self.state.playback.current {
                    Some(track) => track.display_title(),
                    None => String::new(),
                };
                let toast = self.toast(fl!("toast-unplayable", title = title));
                if paused {
                    self.stop();
                    return toast;
                }
                Task::batch([toast, self.track_failed()])
            }
            PlayerEventKind::Position(position) => {
                if !position.is_zero() {
                    self.failures = 0;
                    self.going_back = None;
                }
                if self.seek_target.is_none() && self.state.playback.status == PlayStatus::Playing {
                    self.state.playback.position = position;
                }
                Task::none()
            }
            PlayerEventKind::DurationChanged => {
                if let Some(duration) = player.duration() {
                    self.state.playback.duration = Some(duration);
                }
                Task::none()
            }
            PlayerEventKind::ClockLost => {
                if self.state.playback.status == PlayStatus::Playing {
                    player.reclock();
                }
                Task::none()
            }
        }
    }

    /// Moves on from a track that could not be played, unless that is true of all of them.
    pub(super) fn track_failed(&mut self) -> Task<Message> {
        self.failures += 1;
        let limit = self.queue.len().min(MAX_FAILURES);
        if let Some(from) = self.going_back {
            if self.failures < limit && self.queue.previous(self.state.playback.repeat) {
                return self.play_back(Some(from));
            }
            // Nothing further back plays, so return to where the user came from.
            self.failures = 0;
            if self.queue.return_to(from) {
                return self.play_current();
            }
        }
        if self.failures >= limit {
            self.failures = 0;
            self.finish();
            return self.toast(fl!("toast-nothing-playable"));
        }
        self.next(false)
    }

    pub(super) fn remove_from_queue(&mut self, indexes: &[usize]) -> Task<Message> {
        match self.queue.remove(indexes, self.state.playback.repeat) {
            Removed::Nothing => Task::none(),
            Removed::Other => {
                self.queue_changed();
                Task::none()
            }
            Removed::Current if self.state.playback.status == PlayStatus::Playing => {
                self.play_current()
            }
            Removed::Current => {
                self.stop();
                self.show_current()
            }
        }
    }

    pub(super) fn add_to_queue(
        &mut self,
        tracks: Vec<TrackId>,
        add: fn(&mut Queue, Vec<TrackId>),
    ) -> Task<Message> {
        let text = match tracks.as_slice() {
            [] => return Task::none(),
            [track] => fl!("toast-queued", title = self.track(track).display_title()),
            _ => fl!("toast-queued-count", count = tracks.len()),
        };
        add(&mut self.queue, tracks);
        self.queue_changed();
        self.toast(text)
    }

    pub(super) fn set_shuffle(&mut self, shuffle: bool) {
        self.state.playback.shuffle = shuffle;
        self.queue.set_shuffle(shuffle);
        self.queue_changed();
    }

    pub(super) fn queue_changed(&mut self) {
        self.state.playback.queue_index = self.queue.position();
        self.state.playback.queued = !self.queue.is_empty();
        self.refresh_up_next();
        if self.state.page == Page::Queue {
            self.refresh();
        }
    }

    pub(super) fn apply_volume(&self) {
        if let Some(player) = &self.player {
            player.set_volume(self.state.playback.volume);
            player.set_muted(self.state.playback.muted);
        }
    }
}

fn available_ids(rows: &[Row]) -> Vec<TrackId> {
    rows.iter()
        .filter(|row| row.available)
        .map(|row| row.track.id.clone())
        .collect()
}
