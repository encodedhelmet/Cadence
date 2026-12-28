// SPDX-License-Identifier: GPL-3.0-only

//! Audio output through GStreamer.

use anyhow::Context;
use cosmic::iced::Subscription;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures::stream::{self, BoxStream, StreamExt};
use gstreamer as gst;
use gstreamer::glib;
use gstreamer::prelude::*;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TICK_INTERVAL: Duration = Duration::from_millis(250);
/// How often to check the position for a cue, which a seek may have brought closer.
const CUE_INTERVAL: Duration = Duration::from_millis(50);
/// The shortest time to wait for a cue, as the position may stand still just before it.
const CUE_PRECISION: Duration = Duration::from_millis(4);

/// Something that happened to a loaded track.
#[derive(Debug, Clone)]
pub struct PlayerEvent {
    /// The load this belongs to. See `Player::generation`.
    pub generation: u64,
    pub kind: PlayerEventKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayerEventKind {
    EndOfTrack,
    /// The track cannot be played, or not any further.
    Error(String),
    /// Where playback is, which `Player::ticks` reports.
    Position(Duration),
    /// `Player::duration` may have a new answer.
    DurationChanged,
    /// The audio device went away. Playback needs `Player::reclock` to go on.
    ClockLost,
}

/// Shared with the thread that GStreamer reports from.
#[derive(Debug)]
struct Shared {
    /// Counts loads.
    generation: AtomicU64,
    /// The latest generation whose end or failure was reported. Each reports only one.
    finished: AtomicU64,
    /// Until a seek is complete the position is that of before.
    seeking: AtomicBool,
    events: UnboundedSender<PlayerEvent>,
}

impl Shared {
    fn send(&self, kind: PlayerEventKind) {
        let generation = self.generation.load(Ordering::SeqCst);
        if matches!(
            kind,
            PlayerEventKind::EndOfTrack | PlayerEventKind::Error(_)
        ) && self.finished.swap(generation, Ordering::SeqCst) == generation
        {
            return;
        }
        // Fails only while the application is shutting down.
        _ = self.events.unbounded_send(PlayerEvent { generation, kind });
    }

    fn handle(&self, message: &gst::MessageRef) {
        use gst::MessageView;
        match message.view() {
            MessageView::Eos(_) => self.send(PlayerEventKind::EndOfTrack),
            MessageView::Error(error) => {
                tracing::warn!(error = %error.error(), debug = ?error.debug(), "playback");
                self.send(PlayerEventKind::Error(error.error().to_string()));
            }
            MessageView::Warning(warning) => {
                tracing::warn!(warning = %warning.error(), debug = ?warning.debug(), "playback");
            }
            MessageView::DurationChanged(_) => self.send(PlayerEventKind::DurationChanged),
            MessageView::AsyncDone(_) => {
                self.seeking.store(false, Ordering::SeqCst);
                self.send(PlayerEventKind::DurationChanged);
            }
            MessageView::ClockLost(_) => self.send(PlayerEventKind::ClockLost),
            _ => (),
        }
    }
}

type Events = Arc<Mutex<Option<UnboundedReceiver<PlayerEvent>>>>;

#[derive(Debug)]
pub struct Player {
    playbin: gst::Element,
    shared: Arc<Shared>,
    events: Events,
}

impl Player {
    /// Plays to the default audio device, or to `sink`.
    pub fn new(sink: Option<gst::Element>) -> anyhow::Result<Self> {
        gst::init().context("starting GStreamer")?;
        // Not playbin3: as of GStreamer 1.28 it sometimes never starts a track on a busy system.
        let playbin = gst::ElementFactory::make("playbin")
            .build()
            .context("creating the player")?;
        // Neither video nor subtitles nor visualizations.
        playbin.set_property_from_str("flags", "audio+soft-volume");
        if let Some(sink) = sink {
            playbin.set_property("audio-sink", sink);
        }
        let (sender, receiver) = unbounded();
        let shared = Arc::new(Shared {
            generation: AtomicU64::new(0),
            finished: AtomicU64::new(0),
            seeking: AtomicBool::new(false),
            events: sender,
        });
        let bus = playbin.bus().context("the player has no bus")?;
        bus.set_sync_handler({
            let shared = shared.clone();
            move |_, message| {
                shared.handle(message);
                gst::BusSyncReply::Drop
            }
        });
        Ok(Self {
            playbin,
            shared,
            events: Arc::new(Mutex::new(Some(receiver))),
        })
    }

    /// Identifies the loaded track. Events of another generation are out of date.
    pub fn generation(&self) -> u64 {
        self.shared.generation.load(Ordering::SeqCst)
    }

    /// Starts playing a file from the beginning. Failure is reported as an event.
    pub fn load(&self, path: &Path) {
        // Returns once the old track's threads are gone, so what they reported still carries the
        // old generation.
        self.stop();
        let result = glib::filename_to_uri(path, None)
            .map_err(|why| why.to_string())
            .and_then(|uri| {
                self.playbin.set_property("uri", uri.as_str());
                self.playbin
                    .set_state(gst::State::Playing)
                    .map_err(|why| why.to_string())
            });
        if let Err(why) = result {
            self.shared.send(PlayerEventKind::Error(why));
        }
    }

    pub fn stop(&self) {
        self.set_state(gst::State::Null);
        self.shared.generation.fetch_add(1, Ordering::SeqCst);
        self.shared.seeking.store(false, Ordering::SeqCst);
    }

    pub fn pause(&self) {
        self.set_state(gst::State::Paused);
    }

    pub fn resume(&self) {
        self.set_state(gst::State::Playing);
    }

    /// Picks a new clock after the old one was lost.
    pub fn reclock(&self) {
        self.pause();
        self.resume();
    }

    /// Returns whether the track can seek at the moment.
    pub fn seek(&self, position: Duration) -> bool {
        let Ok(position) = gst::ClockTime::try_from(position) else {
            return false;
        };
        self.shared.seeking.store(true, Ordering::SeqCst);
        let result = self
            .playbin
            // Not to the nearest key unit, which can be most of a second too early for the lyrics.
            .seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE, position);
        if let Err(why) = &result {
            tracing::warn!(%why, "seeking");
            self.shared.seeking.store(false, Ordering::SeqCst);
        }
        result.is_ok()
    }

    pub fn position(&self) -> Option<Duration> {
        position(&self.playbin, &self.shared)
    }

    pub fn duration(&self) -> Option<Duration> {
        self.playbin
            .query_duration::<gst::ClockTime>()
            .map(Duration::from)
            .filter(|duration| !duration.is_zero())
    }

    /// Takes the position of a volume slider, from 0 to 1. Loudness is perceived roughly as the
    /// cube root of the amplitude.
    pub fn set_volume(&self, volume: f64) {
        self.playbin
            .set_property("volume", volume.clamp(0.0, 1.0).powi(3));
    }

    pub fn set_muted(&self, muted: bool) {
        self.playbin.set_property("mute", muted);
    }

    fn set_state(&self, state: gst::State) {
        if let Err(why) = self.playbin.set_state(state) {
            tracing::warn!(%why, ?state, "changing the playback state");
        }
    }

    /// Reports events for as long as the application runs.
    pub fn events(&self) -> Subscription<PlayerEvent> {
        Subscription::run_with(EventSource(self.events.clone()), |source| {
            source
                .0
                .lock()
                .ok()
                .and_then(|mut receiver| receiver.take())
                .map_or_else(|| stream::pending().boxed(), StreamExt::boxed)
        })
    }

    /// Reports the position of the loaded track regularly, and whenever it passes one of `cues`,
    /// which are in order.
    pub fn ticks(&self, cues: Arc<[Duration]>) -> Subscription<PlayerEvent> {
        let source = TickSource {
            playbin: self.playbin.clone(),
            shared: self.shared.clone(),
            generation: self.generation(),
            cues,
        };
        Subscription::run_with(source, |source| ticks(source.clone()))
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // GStreamer objects to being freed while playing.
        self.stop();
        if let Some(bus) = self.playbin.bus() {
            bus.unset_sync_handler();
        }
    }
}

fn position(playbin: &gst::Element, shared: &Shared) -> Option<Duration> {
    if shared.seeking.load(Ordering::SeqCst) {
        return None;
    }
    playbin
        .query_position::<gst::ClockTime>()
        .map(Duration::from)
}

struct EventSource(Events);

impl Hash for EventSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "player-events".hash(state);
    }
}

#[derive(Clone)]
struct TickSource {
    playbin: gst::Element,
    shared: Arc<Shared>,
    generation: u64,
    cues: Arc<[Duration]>,
}

impl Hash for TickSource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.generation.hash(state);
        self.cues.hash(state);
    }
}

fn ticks(source: TickSource) -> BoxStream<'static, PlayerEvent> {
    // With the time of the last report, and how many cues had passed by then.
    stream::unfold((source, None), |(source, last)| async move {
        loop {
            if source.shared.generation.load(Ordering::SeqCst) != source.generation {
                return None;
            }
            let mut wait = match last {
                Some((at, _)) => TICK_INTERVAL.saturating_sub(Instant::elapsed(&at)),
                None => Duration::ZERO,
            };
            if let Some(position) = position(&source.playbin, &source.shared) {
                let passed = source.cues.partition_point(|cue| *cue <= position);
                if wait.is_zero() || last.is_some_and(|(_, before)| before != passed) {
                    let event = PlayerEvent {
                        generation: source.generation,
                        kind: PlayerEventKind::Position(position),
                    };
                    return Some((event, (source, Some((Instant::now(), passed)))));
                }
                if let Some(next) = source.cues.get(passed) {
                    wait = wait.min(next.saturating_sub(position));
                }
            } else if wait.is_zero() {
                wait = TICK_INTERVAL;
            }
            if !source.cues.is_empty() {
                wait = wait.min(CUE_INTERVAL);
            }
            tokio::time::sleep(wait.max(CUE_PRECISION)).await;
        }
    })
    .boxed()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Silence.
    pub fn wav(seconds: u32) -> Vec<u8> {
        let size = 16_000 * seconds;
        let mut bytes = Vec::new();
        bytes.extend(b"RIFF");
        bytes.extend((36 + size).to_le_bytes());
        bytes.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        bytes.extend(8_000u32.to_le_bytes());
        bytes.extend(16_000u32.to_le_bytes());
        bytes.extend(b"\x02\0\x10\0data");
        bytes.extend(size.to_le_bytes());
        bytes.resize(bytes.len() + size as usize, 0);
        bytes
    }

    pub fn silent_player() -> Player {
        gst::init().unwrap();
        let sink = gst::ElementFactory::make("fakesink")
            .property("sync", true)
            .build()
            .unwrap();
        Player::new(Some(sink)).unwrap()
    }

    /// The next event, unless none comes for a while.
    pub fn next_event(player: &Player) -> Option<PlayerEvent> {
        for _ in 0..100 {
            let event = player.events.lock().unwrap().as_mut().unwrap().try_recv();
            if let Ok(event) = event {
                return Some(event);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    /// Waits for the end or failure of the loaded track.
    pub fn outcome(player: &Player, limit: Duration) -> Option<PlayerEventKind> {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            let event = player.events.lock().unwrap().as_mut().unwrap().try_recv();
            match event {
                Ok(event) if event.generation == player.generation() => match event.kind {
                    PlayerEventKind::EndOfTrack | PlayerEventKind::Error(_) => {
                        return Some(event.kind);
                    }
                    _ => (),
                },
                Ok(_) => (),
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        None
    }

    pub fn wait_for_position(player: &Player, at_least: Duration) -> Duration {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if let Some(position) = player.position().filter(|p| *p >= at_least) {
                return position;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("never got to {at_least:?}");
    }

    #[test]
    fn plays_seeks_and_ends() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("50% of #1 – é?.wav");
        std::fs::write(&path, wav(20)).unwrap();
        let player = silent_player();
        player.load(&path);
        wait_for_position(&player, Duration::from_millis(50));
        assert_eq!(player.duration(), Some(Duration::from_secs(20)));

        player.pause();
        assert!(player.seek(Duration::from_secs(10)));
        let position = wait_for_position(&player, Duration::from_secs(9));
        assert!(position < Duration::from_secs(11), "{position:?}");

        assert!(player.seek(Duration::from_millis(19_700)));
        player.resume();
        assert_eq!(
            outcome(&player, Duration::from_secs(10)),
            Some(PlayerEventKind::EndOfTrack)
        );
    }

    #[test]
    fn failures_are_reported_once() {
        let dir = tempfile::tempdir().unwrap();
        let garbage = dir.path().join("garbage.mp3");
        std::fs::write(&garbage, "not music at all").unwrap();
        let player = silent_player();
        for path in [garbage, dir.path().join("missing.ogg")] {
            player.load(&path);
            assert!(matches!(
                outcome(&player, Duration::from_secs(10)),
                Some(PlayerEventKind::Error(_))
            ));
            assert_eq!(outcome(&player, Duration::from_millis(200)), None);
        }
    }

    #[test]
    fn loading_makes_earlier_events_stale() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        std::fs::write(&path, wav(20)).unwrap();
        let player = silent_player();
        player.load(&dir.path().join("missing.wav"));
        std::thread::sleep(Duration::from_millis(200));
        // The failure is waiting to be received, but no longer applies.
        player.load(&path);
        assert_eq!(outcome(&player, Duration::from_millis(300)), None);
    }

    #[test]
    fn ticks_come_at_cues() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        std::fs::write(&path, wav(20)).unwrap();
        let player = silent_player();
        player.load(&path);
        wait_for_position(&player, Duration::from_millis(1));
        let cues = [600, 640, 5000, 5100].map(Duration::from_millis);
        let source = TickSource {
            playbin: player.playbin.clone(),
            shared: player.shared.clone(),
            generation: player.generation(),
            cues: cues.into(),
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            let mut ticks = ticks(source);
            let mut first_past = async |cue: Duration| loop {
                let PlayerEventKind::Position(position) = ticks.next().await.unwrap().kind else {
                    unreachable!()
                };
                if position >= cue {
                    return position - cue;
                }
            };
            // Generous, for a busy system.
            let limit = Duration::from_millis(35);
            assert!(first_past(cues[0]).await < limit);
            assert!(first_past(cues[1]).await < limit);
            assert!(player.seek(Duration::from_millis(4900)));
            assert!(first_past(cues[2]).await < limit);
            assert!(first_past(cues[3]).await < limit);
        });
    }

    #[test]
    fn volume_is_cubic() {
        let player = silent_player();
        player.set_volume(0.5);
        let volume: f64 = player.playbin.property("volume");
        assert!((volume - 0.125).abs() < 1e-6);
        player.set_volume(7.0);
        assert!((player.playbin.property::<f64>("volume") - 1.0).abs() < 1e-6);
    }
}
