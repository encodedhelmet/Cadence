// SPDX-License-Identifier: GPL-3.0-only

//! Tests that send messages to a real `App` with a silent player.

mod backup;
mod browsing;
mod dragging;
mod instance;
mod lyrics;
mod playback;
mod playlists;
mod selection;
mod settings;
mod volume;

use super::*;
use crate::library;
use crate::model::{LyricsStatus, ScanStatus, SortKey, TrackId, percent};
use crate::player::tests::{next_event, silent_player, wait_for_position, wav};
use crate::player::{PlayerEvent, PlayerEventKind};
use cosmic::Renderer;
use cosmic::iced::advanced::{clipboard, renderer::Headless};
use cosmic::iced::runtime::user_interface::{Cache, UserInterface};
use cosmic::iced::{Font, Pixels, Point, Size, mouse};
use std::fs;
use std::path::Path;

/// An application without a window, playing to nowhere.
pub struct Fixture {
    pub app: App,
    pub dir: tempfile::TempDir,
}

impl Fixture {
    /// Tracks are named `a`, `b` and so on. Upper-case names are files that cannot be played.
    pub fn new(names: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        for name in names.chars() {
            let path = dir.path().join(format!("{name}.wav"));
            if name.is_uppercase() {
                fs::write(path, "garbage").unwrap();
            } else {
                fs::write(path, wav(20)).unwrap();
            }
        }
        let mut fixture = Self {
            app: Self::start(dir.path()),
            dir,
        };
        fixture.send(Message::Sort(SortKey::Title));
        fixture
    }

    pub fn start(dir: &Path) -> App {
        let flags = Flags {
            music_dir: dir.to_owned(),
            open: None,
        };
        let places = Places {
            music: dir.to_owned(),
            home: None,
        };
        let store = Store::new(dir.join("playlists.json"), places);
        let (mut app, _) = App::new(Core::default(), flags, Some(store), None);
        app.set_player(silent_player());
        _ = app.update(Message::LibraryLoaded(0, library::scan(dir)));
        app
    }

    pub fn send(&mut self, message: Message) {
        _ = self.app.update(message);
    }

    pub fn id(&self, name: &str) -> TrackId {
        self.dir.path().join(format!("{name}.wav")).into()
    }

    pub fn current(&self) -> String {
        let current = self.app.state.playback.current.as_ref();
        current.map(|t| t.display_title()).unwrap_or_default()
    }

    pub fn status(&self) -> PlayStatus {
        self.app.state.playback.status
    }

    pub fn rows(&self) -> String {
        let rows = self.app.state.rows.iter();
        rows.map(|row| row.track.display_title()).collect()
    }

    /// Delivers what the player reports until nothing has come for a while.
    pub fn settle(&mut self) {
        while let Some(event) = self.app.player.as_ref().and_then(next_event) {
            self.send(Message::Player(event));
        }
    }

    pub fn player(&self) -> &Player {
        self.app.player.as_ref().unwrap()
    }

    pub fn play_past(&self, position: Duration) {
        wait_for_position(self.player(), position);
    }

    /// Reports something about the loaded track.
    pub fn report(&mut self, kind: PlayerEventKind) {
        let generation = self.player().generation();
        self.send(Message::Player(PlayerEvent { generation, kind }));
    }

    pub fn end_track(&mut self) {
        self.play_past(Duration::from_millis(1));
        self.report(PlayerEventKind::EndOfTrack);
    }

    pub fn fail_track(&mut self) {
        self.report(PlayerEventKind::Error("gone".into()));
    }

    pub fn tick(&mut self, seconds: u64) {
        self.report(PlayerEventKind::Position(Duration::from_secs(seconds)));
    }

    /// Clicks the play button, and returns whether it was enabled.
    pub async fn click_play(&mut self) -> bool {
        let renderer = Renderer::new(Font::default(), Pixels(14.0), Some("tiny-skia")).await;
        let mut renderer = renderer.unwrap();
        let size = Size::new(1000.0, 200.0);
        let bar = ui::footer(&self.app.state);
        let mut bar = UserInterface::build(bar, size, Cache::new(), &mut renderer);
        let mut messages = Vec::new();
        // The button is in the middle, near the top.
        let position = Point::new(size.width / 2.0, 24.0);
        for event in [
            mouse::Event::CursorMoved { position },
            mouse::Event::ButtonPressed(mouse::Button::Left),
            mouse::Event::ButtonReleased(mouse::Button::Left),
        ] {
            _ = bar.update(
                &[Event::Mouse(event)],
                mouse::Cursor::Available(position),
                &mut renderer,
                &mut clipboard::Null,
                &mut messages,
            );
        }
        drop(bar);
        let enabled = !messages.is_empty();
        for message in messages {
            self.send(message);
        }
        enabled
    }
}
