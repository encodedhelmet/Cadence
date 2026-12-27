// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::app::playback::MAX_FAILURES;

#[tokio::test]
async fn play_button_does_the_same_as_the_shortcut() {
    // The library, the page, the search, what waits in the queue, and what should play.
    for (names, page, search, queued, plays) in [
        ("ab", Page::Songs, "", "", "a"),
        ("ab", Page::Songs, "b", "", "b"),
        ("ab", Page::Songs, "x", "", ""),
        ("ab", Page::Albums, "", "", "a"),
        ("ab", Page::Albums, "x", "", "a"),
        ("ab", Page::Artists, "", "", "a"),
        ("ab", Page::Artists, "x", "", "a"),
        ("ab", Page::Queue, "", "", ""),
        ("ab", Page::Playlist(1), "", "", ""),
        // The queue goes first, even if the page does not show it.
        ("ab", Page::Queue, "", "b", "b"),
        ("ab", Page::Queue, "x", "b", "b"),
        ("ab", Page::Songs, "", "b", "b"),
        ("ab", Page::Songs, "x", "b", "b"),
        ("ab", Page::Albums, "", "b", "b"),
        ("", Page::Songs, "", "", ""),
        ("", Page::Albums, "", "", ""),
        ("", Page::Artists, "", "", ""),
        ("", Page::Queue, "", "", ""),
    ] {
        let case = format!("{names:?}, {page:?}, {search:?}, {queued:?}");
        for button in [true, false] {
            let mut f = Fixture::new(names);
            // A playlist of nothing but a missing file.
            f.app.state.playlists = vec![crate::model::Playlist {
                id: 1,
                name: String::new(),
                tracks: vec!["/gone.wav".into()],
            }];
            f.send(Message::Open(page.clone()));
            f.send(Message::Search(search.into()));
            if !queued.is_empty() {
                f.send(Message::Enqueue(f.id(queued)));
            }
            if button {
                assert_eq!(f.click_play().await, !plays.is_empty(), "{case}");
            } else {
                f.send(Message::PlayPause);
            }
            assert_eq!(f.current(), plays, "{case}");
            let playing = f.status() == PlayStatus::Playing;
            assert_eq!(playing, !plays.is_empty(), "{case}");
        }
    }
}

#[test]
fn plays_the_visible_rows() {
    let mut f = Fixture::new("abc");
    f.send(Message::PlayRow(1));
    assert_eq!((f.current(), f.status()), ("b".into(), PlayStatus::Playing));
    assert_eq!(f.app.state.playback.queue_index, Some(1));
    f.end_track();
    assert_eq!(f.current(), "c");
    f.end_track();
    assert_eq!((f.current(), f.status()), ("c".into(), PlayStatus::Stopped));
    // Playing again starts over.
    f.send(Message::PlayPause);
    assert_eq!((f.current(), f.status()), ("a".into(), PlayStatus::Playing));
    f.send(Message::PlayPause);
    assert_eq!(f.status(), PlayStatus::Paused);

    f.send(Message::Search("c".into()));
    f.send(Message::PlayAll);
    assert_eq!((f.current(), f.app.queue.len()), ("c".into(), 1));
}

#[test]
fn repeat_one_applies_to_the_end_only() {
    let mut f = Fixture::new("ab");
    f.send(Message::PlayRow(0));
    f.send(Message::CycleRepeat);
    f.send(Message::CycleRepeat);
    assert_eq!(f.app.state.playback.repeat, RepeatMode::One);
    f.end_track();
    assert_eq!(f.current(), "a");
    f.send(Message::Next);
    assert_eq!(f.current(), "b");
}

#[test]
fn previous_restarts_after_a_while() {
    let mut f = Fixture::new("ab");
    f.send(Message::PlayRow(1));
    f.play_past(Duration::from_millis(1));
    f.send(Message::SeekPreview(10.0));
    f.tick(1);
    assert_eq!(f.app.state.playback.position, Duration::from_secs(10));
    f.send(Message::SeekCommit);
    f.play_past(Duration::from_secs(9));
    f.send(Message::Previous);
    assert_eq!(f.current(), "b");
    assert_eq!(f.app.state.playback.position, Duration::ZERO);
    f.settle();
    f.send(Message::Previous);
    assert_eq!(f.current(), "a");
}

#[test]
fn steps_of_the_slider_seek() {
    let mut f = Fixture::new("ab");
    f.send(Message::PlayRow(0));
    f.play_past(Duration::from_millis(1));
    let shown = |f: &Fixture| f.app.state.playback.position;
    // Each step builds on the one before, and only the last one seeks.
    f.send(Message::SeekStep(5.0));
    let first = f.app.seek_revision;
    f.send(Message::SeekStep(5.0));
    f.send(Message::SeekStepped(first));
    assert_eq!(f.app.seek_target, Some(Duration::from_secs(10)));
    f.send(Message::SeekStepped(f.app.seek_revision));
    assert_eq!(f.app.seek_target, None);
    f.play_past(Duration::from_secs(10));
    // The position goes on.
    f.tick(11);
    assert_eq!(shown(&f), Duration::from_secs(11));

    // Dragging right after a step seeks on release only.
    f.send(Message::SeekStep(-20.0));
    assert_eq!(shown(&f), Duration::ZERO);
    let step = f.app.seek_revision;
    f.send(Message::SeekPreview(5.0));
    f.send(Message::SeekStepped(step));
    assert_eq!(f.app.seek_target, Some(Duration::from_secs(5)));
    f.send(Message::SeekCommit);
    assert_eq!(f.app.seek_target, None);

    // A step does not carry over to the next track.
    f.send(Message::SeekStep(60.0));
    assert_eq!(shown(&f), Duration::from_secs(20));
    f.send(Message::Next);
    f.send(Message::SeekStepped(f.app.seek_revision));
    assert_eq!((f.current(), shown(&f)), ("b".into(), Duration::ZERO));
}

#[test]
fn skips_unplayable_tracks() {
    let mut f = Fixture::new("aBCd");
    f.send(Message::PlayRow(1));
    f.settle();
    assert_eq!((f.current(), f.status()), ("d".into(), PlayStatus::Playing));
}

#[test]
fn failing_while_paused_stays_on_the_track() {
    let mut f = Fixture::new("ab");
    f.send(Message::PlayRow(0));
    f.send(Message::PlayPause);
    f.send(Message::SeekPreview(10.0));
    f.fail_track();
    assert_eq!((f.current(), f.status()), ("a".into(), PlayStatus::Stopped));
    assert_eq!(f.app.state.playback.position, Duration::ZERO);
    assert_eq!(f.app.state.playback.queue_index, Some(0));
    f.settle();
    assert_eq!((f.current(), f.status()), ("a".into(), PlayStatus::Stopped));
    // The file is fine by now.
    f.send(Message::PlayPause);
    f.settle();
    assert_eq!((f.current(), f.status()), ("a".into(), PlayStatus::Playing));
    // While playing, it is skipped.
    f.fail_track();
    assert_eq!((f.current(), f.status()), ("b".into(), PlayStatus::Playing));
}

#[test]
fn broken_tracks_are_skipped_once_unpaused() {
    let mut f = Fixture::new("aBc");
    f.send(Message::PlayRow(1));
    f.send(Message::PlayPause);
    f.settle();
    assert_eq!((f.current(), f.status()), ("B".into(), PlayStatus::Stopped));
    f.send(Message::PlayPause);
    assert_eq!((f.current(), f.status()), ("B".into(), PlayStatus::Playing));
    f.settle();
    assert_eq!((f.current(), f.status()), ("c".into(), PlayStatus::Playing));

    // Some just end instead.
    f.send(Message::PlayRow(1));
    f.send(Message::PlayPause);
    f.report(PlayerEventKind::EndOfTrack);
    assert_eq!((f.current(), f.status()), ("B".into(), PlayStatus::Stopped));

    let mut f = Fixture::new("A");
    f.send(Message::PlayRow(0));
    f.send(Message::PlayPause);
    f.settle();
    f.send(Message::PlayPause);
    f.settle();
    assert_eq!((f.current(), f.status()), ("A".into(), PlayStatus::Stopped));
}

#[test]
fn previous_skips_unplayable_tracks() {
    for (names, start) in [("aBc", 2), ("aBCDe", 4)] {
        let mut f = Fixture::new(names);
        f.send(Message::PlayRow(start));
        f.send(Message::Previous);
        f.settle();
        assert_eq!((f.current(), f.status()), ("a".into(), PlayStatus::Playing));
    }

    // Nothing before the first track, so repeating leads on to the end.
    let mut f = Fixture::new("Abc");
    f.send(Message::CycleRepeat);
    f.send(Message::PlayRow(1));
    f.send(Message::Previous);
    f.settle();
    assert_eq!((f.current(), f.status()), ("c".into(), PlayStatus::Playing));
}

#[test]
fn previous_returns_when_nothing_before_is_playable() {
    for repeat in 0..3 {
        let mut f = Fixture::new("ABc");
        for _ in 0..repeat {
            f.send(Message::CycleRepeat);
        }
        f.send(Message::PlayRow(2));
        for _ in 0..2 {
            f.send(Message::Previous);
            f.settle();
            assert_eq!((f.current(), f.status()), ("c".into(), PlayStatus::Playing));
        }
    }

    // Back to the very song, not to one that comes after the broken ones.
    let mut f = Fixture::new("Abcd");
    f.send(Message::PlayRow(0));
    f.send(Message::Open(Page::Queue));
    f.send(Message::PlayRow(3));
    f.send(Message::Previous);
    assert_eq!(f.current(), "A");
    f.settle();
    assert_eq!((f.current(), f.status()), ("d".into(), PlayStatus::Playing));
}

#[test]
fn previous_skips_unplayable_tracks_while_shuffled() {
    let mut f = Fixture::new("abcd");
    f.send(Message::ToggleShuffle);
    f.send(Message::PlayRow(0));
    f.end_track();
    let broken = f.app.queue.current().unwrap().clone();
    f.end_track();
    let last = f.current();
    fs::write(&broken, "garbage").unwrap();
    f.send(Message::Previous);
    f.settle();
    assert_eq!((f.current(), f.status()), ("a".into(), PlayStatus::Playing));

    // Going forward again skips it too. With both broken, there is nothing to go back to.
    f.send(Message::Next);
    f.settle();
    assert_eq!(f.current(), last);
    fs::write(f.id("a"), "garbage").unwrap();
    f.send(Message::Previous);
    f.settle();
    assert_eq!((f.current(), f.status()), (last, PlayStatus::Playing));
}

#[test]
fn previous_stops_when_nothing_is_playable() {
    for repeat in 0..3 {
        let mut f = Fixture::new("ABC");
        for _ in 0..repeat {
            f.send(Message::CycleRepeat);
        }
        f.send(Message::PlayRow(2));
        f.send(Message::Previous);
        f.settle();
        assert_eq!(f.status(), PlayStatus::Stopped);
    }
}

#[test]
fn previous_gives_up_after_many_failures() {
    let mut f = Fixture::new("Ab");
    let mut tracks = vec![f.id("b")];
    tracks.extend(vec![f.id("A"); MAX_FAILURES]);
    tracks.push(f.id("b"));
    let last = tracks.len() - 1;
    f.app.queue.set(tracks, Some(last));
    _ = f.app.play_current();
    f.send(Message::Previous);
    f.settle();
    assert_eq!(f.app.queue.position(), Some(last));
    assert_eq!(f.status(), PlayStatus::Playing);
}

#[test]
fn failures_after_going_back_and_playing_skip_forwards() {
    let mut f = Fixture::new("abCd");
    f.send(Message::PlayRow(3));
    f.send(Message::Previous);
    f.settle();
    assert_eq!(f.current(), "b");
    // It has played, but the rest of it is broken.
    f.tick(1);
    _ = f.app.track_failed();
    f.settle();
    assert_eq!(f.current(), "d");

    // At the end of a track, and after choosing another.
    f.send(Message::Previous);
    f.settle();
    f.end_track();
    f.settle();
    assert_eq!(f.current(), "d");
    f.send(Message::Previous);
    f.send(Message::PlayRow(2));
    f.settle();
    assert_eq!((f.current(), f.status()), ("d".into(), PlayStatus::Playing));
}

#[test]
fn stops_when_nothing_is_playable() {
    for repeat in 0..3 {
        for shuffle in [false, true] {
            let mut f = Fixture::new("ABC");
            for _ in 0..repeat {
                f.send(Message::CycleRepeat);
            }
            if shuffle {
                f.send(Message::ToggleShuffle);
            }
            f.send(Message::PlayAll);
            f.settle();
            assert_eq!(f.status(), PlayStatus::Stopped);
        }
    }
}

#[test]
fn queue_page_follows_the_play_order() {
    let mut f = Fixture::new("abcdef");
    f.send(Message::PlayRow(3));
    f.send(Message::Open(Page::Queue));
    f.send(Message::ToggleShuffle);
    assert_eq!(f.app.state.playback.queue_index, Some(0));
    assert!(f.rows().starts_with('d'));
    f.send(Message::PlayNext(f.id("a")));
    assert_eq!(&f.rows()[..2], "da");
    f.send(Message::RemoveFromQueue(0));
    assert_eq!((f.current(), f.status()), ("a".into(), PlayStatus::Playing));
    f.send(Message::PlayPause);
    f.send(Message::RemoveFromQueue(0));
    assert_eq!(f.status(), PlayStatus::Stopped);
    assert_eq!(f.current(), f.rows()[..1]);
    f.send(Message::ToggleShuffle);
    assert_eq!(f.rows(), "abcef");
    f.send(Message::ClearQueue);
    assert_eq!((f.current(), f.rows()), (String::new(), String::new()));
    // With an empty queue, play what the library has.
    f.send(Message::Open(Page::Albums));
    f.send(Message::PlayPause);
    assert_eq!((f.current(), f.status()), ("a".into(), PlayStatus::Playing));
}

#[test]
fn stale_events_are_ignored() {
    let mut f = Fixture::new("ab");
    f.send(Message::PlayRow(0));
    let generation = f.player().generation();
    f.send(Message::PlayRow(1));
    f.send(Message::Previous);
    assert_eq!(f.current(), "a");
    let going_back = f.app.going_back;
    assert!(going_back.is_some());
    for kind in [
        PlayerEventKind::Position(Duration::from_secs(15)),
        PlayerEventKind::EndOfTrack,
    ] {
        f.send(Message::Player(PlayerEvent { generation, kind }));
        assert_eq!(f.current(), "a");
        assert_eq!(f.app.state.playback.position, Duration::ZERO);
        assert_eq!(f.app.going_back, going_back);
    }
}

#[test]
fn up_next_follows_the_queue() {
    let up_next = |f: &Fixture| -> String {
        let rows = f.app.state.up_next.iter();
        rows.map(|row| row.track.display_title()).collect()
    };
    let position = |f: &Fixture, title: &str| {
        let mut rows = f.app.state.up_next.iter();
        let row = rows.find(|row| row.track.display_title() == title);
        row.unwrap().position
    };
    let mut f = Fixture::new("abcdefg");
    assert_eq!(up_next(&f), "");
    f.send(Message::PlayRow(1));
    assert_eq!(up_next(&f), "cdefg");
    // Neither the page nor a search has a say in it.
    f.send(Message::Open(Page::Queue));
    f.send(Message::Search("a".into()));
    assert_eq!(up_next(&f), "cdefg");

    f.send(Message::RemoveFromQueue(position(&f, "d")));
    assert_eq!((up_next(&f).as_str(), f.current().as_str()), ("cefg", "b"));
    f.send(Message::SkipTo(position(&f, "e")));
    assert_eq!((up_next(&f).as_str(), f.current().as_str()), ("fg", "e"));
    assert_eq!(f.status(), PlayStatus::Playing);

    // It goes on playing, and the button for shuffling shows what happened.
    f.send(Message::Reshuffle);
    assert_eq!((up_next(&f).as_str(), f.current().as_str()), ("gf", "e"));
    assert!(f.app.state.playback.shuffle && f.app.config.shuffle);
    f.send(Message::ToggleShuffle);
    assert_eq!((up_next(&f).as_str(), f.current().as_str()), ("fg", "e"));

    f.send(Message::Next);
    f.send(Message::Next);
    assert_eq!((up_next(&f).as_str(), f.current().as_str()), ("", "g"));
    f.send(Message::SkipTo(99));
    assert_eq!(f.current(), "g");
    f.send(Message::ClearQueue);
    assert_eq!(up_next(&f), "");
}

#[test]
fn shortcuts_leave_typing_alone() {
    let press = |key: Key, modifiers, status| {
        let event = Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: keyboard::key::Physical::Unidentified(
                keyboard::key::NativeCode::Unidentified,
            ),
            location: keyboard::Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        });
        shortcut(event, status, window::Id::unique())
    };
    let space = || Key::Character(" ".into());
    let none = keyboard::Modifiers::empty();
    assert!(matches!(
        press(space(), none, event::Status::Ignored),
        Some(Message::PlayPause)
    ));
    assert!(press(space(), none, event::Status::Captured).is_none());
    let ctrl = keyboard::Modifiers::CTRL;
    assert!(matches!(
        press(Key::Named(Named::ArrowRight), ctrl, event::Status::Ignored),
        Some(Message::Next)
    ));
}
