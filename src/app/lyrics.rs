// SPDX-License-Identifier: GPL-3.0-only

//! Looking for the lyrics of the current track.

use super::App;
use crate::message::Message;
use crate::model::LyricsStatus;
use crate::{lyrics, ui};
use cosmic::app::Task;
use std::sync::Arc;

impl App {
    pub(super) fn close_lyrics(&mut self) {
        self.state.lyrics.open = false;
        // Without the view, there is no need for an answer.
        if self.lyrics_search.take().is_some() {
            self.state.lyrics.track = None;
        }
    }

    /// Makes `load_lyrics` look again, unless there are some already.
    pub(super) fn forget_lyrics_unless_found(&mut self) {
        if !matches!(self.state.lyrics.status, LyricsStatus::Ready(_)) {
            self.state.lyrics.track = None;
        }
    }

    pub(super) fn set_lyrics_online(&mut self, online: bool) {
        if self.state.lyrics.online != online {
            self.state.lyrics.online = online;
            self.forget_lyrics_unless_found();
        }
    }

    /// Starts to look for the lyrics of the current track if they are to be shown.
    pub(super) fn load_lyrics(&mut self) -> Task<Message> {
        let lyrics = &mut self.state.lyrics;
        let current = self.state.playback.current.as_ref();
        if !lyrics.open || lyrics.track.as_ref() == current.map(|track| &track.id) {
            return Task::none();
        }
        lyrics.track = current.map(|track| track.id.clone());
        lyrics.status = LyricsStatus::Loading;
        lyrics.following = true;
        self.lyrics_cues = Arc::default();
        self.lyrics_search = None;
        // Answers to earlier requests no longer count.
        self.lyrics_request += 1;
        let Some(track) = current.cloned() else {
            return Task::none();
        };
        let (request, online) = (self.lyrics_request, lyrics.online);
        let (task, search) = cosmic::task::future(async move {
            Message::LyricsLoaded(request, lyrics::load(&track, online).await)
        })
        .abortable();
        self.lyrics_search = Some(search.abort_on_drop());
        task
    }

    pub(super) fn lyrics_loaded(
        &mut self,
        request: u64,
        result: Result<Option<lyrics::Lyrics>, String>,
    ) {
        // Without a search under way, the view was closed since.
        if request != self.lyrics_request || self.lyrics_search.take().is_none() {
            return;
        }
        self.state.lyrics.status = match result {
            Ok(Some(lyrics)) => {
                self.lyrics_cues = ui::lyrics_cues(&lyrics).into();
                LyricsStatus::Ready(lyrics)
            }
            Ok(None) => LyricsStatus::Missing,
            Err(why) => {
                tracing::warn!(%why, "looking for lyrics");
                LyricsStatus::Failed(why)
            }
        };
    }
}
