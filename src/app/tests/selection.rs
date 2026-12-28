// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use cosmic::iced::keyboard::key::{Code, Physical};

/// The indexes of the selected rows.
fn selected(f: &Fixture) -> Vec<usize> {
    f.app.state.selection.iter().collect()
}

fn select(f: &mut Fixture, indexes: &[usize]) {
    f.send(Message::ClearSelection);
    for index in indexes {
        f.send(Message::SelectRow(*index));
    }
}

/// The names of these tracks, one letter each.
fn names<'a>(tracks: impl IntoIterator<Item = &'a TrackId>) -> String {
    let stems = tracks.into_iter().filter_map(|id| id.file_stem());
    stems.map(|stem| stem.to_string_lossy()).collect()
}

fn queued(f: &Fixture) -> String {
    names(f.app.queue.tracks())
}

/// Creates a playlist of these tracks, one letter each, and opens it.
fn open_playlist(f: &mut Fixture, tracks: &str) -> crate::model::PlaylistId {
    let tracks = tracks.chars().map(|name| f.id(&name.to_string()));
    let tracks = tracks.collect();
    f.send(Message::NewPlaylistDialog(tracks));
    f.send(Message::DialogText("Mix".into()));
    f.send(Message::DialogConfirm);
    let id = f.app.state.playlists.last().unwrap().id;
    f.send(Message::Open(Page::Playlist(id)));
    id
}

#[test]
fn rows_are_selected_one_by_one_and_in_ranges() {
    let mut f = Fixture::new("abcdef");
    select(&mut f, &[4, 1, 3, 1]);
    assert_eq!(selected(&f), [3, 4]);
    // The range starts at the row that was clicked last, even though that click deselected it.
    f.send(Message::SelectTo(2, true));
    assert_eq!(selected(&f), [1, 2, 3, 4]);
    f.send(Message::SelectTo(0, false));
    assert_eq!(selected(&f), [0, 1]);
    f.send(Message::SelectTo(2, false));
    assert_eq!(selected(&f), [1, 2]);
    f.send(Message::SelectAll);
    assert_eq!(selected(&f), [0, 1, 2, 3, 4, 5]);
    f.send(Message::ClearSelection);
    assert!(f.app.state.selection.is_empty());
}

#[test]
fn plain_clicks_play_and_keep_the_selection() {
    let mut f = Fixture::new("abcde");
    select(&mut f, &[0, 1]);
    f.send(Message::PlayRow(2));
    assert_eq!((f.current(), queued(&f)), ("c".into(), "abcde".into()));
    assert_eq!(selected(&f), [0, 1]);
    // This was the last row clicked, so a range starts here.
    f.send(Message::SelectTo(4, false));
    assert_eq!(selected(&f), [2, 3, 4]);
}

#[test]
fn stale_rows_are_ignored() {
    let mut f = Fixture::new("ab");
    f.send(Message::SelectRow(2));
    f.send(Message::SelectTo(9, true));
    assert!(f.app.state.selection.is_empty());
    for message in [
        Message::PlaySelectedNext,
        Message::EnqueueSelected,
        Message::AddSelectedToPlaylist(7),
        Message::NewPlaylistFromSelected,
        Message::RemoveSelected,
    ] {
        f.send(message);
    }
    assert!(f.app.queue.is_empty() && f.app.state.dialog.is_none());
    select(&mut f, &[0, 1]);
    // Gone, although nothing said so.
    f.app.state.rows.clear();
    f.send(Message::EnqueueSelected);
    f.send(Message::RemoveSelected);
    f.send(Message::AddSelectedToPlaylist(7));
    assert!(f.app.queue.is_empty());
    // There is nothing to remove tracks from here.
    let mut f = Fixture::new("ab");
    select(&mut f, &[0]);
    f.send(Message::RemoveSelected);
    assert_eq!((f.rows(), selected(&f)), ("ab".into(), vec![0]));
}

#[test]
fn selected_tracks_are_queued_in_the_order_of_the_rows() {
    let mut f = Fixture::new("abcde");
    f.send(Message::PlayRow(0));
    select(&mut f, &[3, 1, 2]);
    f.send(Message::PlaySelectedNext);
    assert_eq!(queued(&f), "abcdbcde");
    assert_eq!(selected(&f), [1, 2, 3], "still there for more");
    f.send(Message::EnqueueSelected);
    assert_eq!(queued(&f), "abcdbcdebcd");
    assert_eq!(f.current(), "a");
}

#[test]
fn selected_tracks_are_added_to_playlists() {
    let mut f = Fixture::new("abc");
    let id = open_playlist(&mut f, "ca");
    let tracks = |f: &Fixture, id| {
        let playlist = f.app.state.playlist(id).unwrap();
        let ids: Vec<TrackId> = playlist.tracks.iter().map(|t| t.as_path().into()).collect();
        names(&ids)
    };
    f.send(Message::Open(Page::Songs));
    select(&mut f, &[2, 1]);
    f.send(Message::AddSelectedToPlaylist(id));
    assert_eq!(tracks(&f, id), "cabc");
    f.send(Message::NewPlaylistFromSelected);
    f.send(Message::DialogText("New".into()));
    f.send(Message::DialogConfirm);
    assert_eq!(tracks(&f, f.app.state.playlists[1].id), "bc");
    assert_eq!(f.app.state.page, Page::Songs);
}

#[test]
fn missing_files_are_only_removed() {
    let mut f = Fixture::new("ab");
    let id = open_playlist(&mut f, "axby");
    f.send(Message::SelectAll);
    f.send(Message::EnqueueSelected);
    assert_eq!(queued(&f), "ab");
    select(&mut f, &[1, 3]);
    f.send(Message::PlaySelectedNext);
    f.send(Message::AddSelectedToPlaylist(id));
    f.send(Message::NewPlaylistFromSelected);
    assert_eq!((queued(&f), f.rows()), ("ab".into(), "axby".into()));
    assert!(f.app.state.dialog.is_none());
    f.send(Message::RemoveSelected);
    assert_eq!(f.rows(), "ab");
    assert!(f.app.state.selection.is_empty());
}

#[test]
fn duplicates_are_removed_from_playlists_by_position() {
    let mut f = Fixture::new("abc");
    open_playlist(&mut f, "abacab");
    select(&mut f, &[5, 2]);
    f.send(Message::RemoveSelected);
    assert_eq!(f.rows(), "abca");
    let again = Fixture::start(f.dir.path());
    assert_eq!(again.state.playlists, f.app.state.playlists);
    // A search hides rows, but does not change where the others are.
    f.send(Message::Search("a".into()));
    select(&mut f, &[1]);
    f.send(Message::RemoveSelected);
    f.send(Message::Search(String::new()));
    assert_eq!(f.rows(), "abc");
}

#[test]
fn removing_from_the_queue_goes_on_with_what_is_left() {
    let mut f = Fixture::new("abcdef");
    f.send(Message::PlayRow(2));
    f.send(Message::Open(Page::Queue));
    let generation = f.player().generation();
    select(&mut f, &[0, 4]);
    f.send(Message::RemoveSelected);
    assert_eq!((f.rows(), f.current()), ("bcdf".into(), "c".into()));
    assert_eq!(f.player().generation(), generation, "it plays on");
    assert!(f.app.state.selection.is_empty());

    select(&mut f, &[1, 2]);
    f.send(Message::RemoveSelected);
    assert_eq!((f.rows(), f.current()), ("bf".into(), "f".into()));
    assert_eq!(f.status(), PlayStatus::Playing);
    assert_eq!(f.player().generation(), generation + 1, "loaded only once");

    f.send(Message::SelectAll);
    f.send(Message::RemoveSelected);
    assert_eq!((f.rows(), f.current()), (String::new(), String::new()));
    assert_eq!(f.status(), PlayStatus::Stopped);
}

#[test]
fn other_rows_clear_the_selection() {
    let mut f = Fixture::new("abc");
    let id = open_playlist(&mut f, "abc");
    let changes = [
        Message::Search("a".into()),
        // The same rows, but it is another search.
        Message::Search("A".into()),
        Message::ToggleSearch,
        Message::MoveInPlaylist(id, 0, 1),
        Message::AddToPlaylist(id, f.id("a")),
        Message::RemoveFromPlaylist(id, 1),
        Message::Open(Page::Playlist(id)),
        Message::Open(Page::Songs),
        Message::Sort(SortKey::Title),
    ];
    f.send(Message::ToggleSearch);
    for message in changes {
        select(&mut f, &[0]);
        assert_eq!(selected(&f), [0]);
        let case = format!("{message:?}");
        f.send(message);
        assert!(f.app.state.selection.is_empty(), "{case}");
        // Nor does a range start at a row that was there before.
        f.send(Message::SelectTo(0, false));
        assert_eq!(selected(&f), [0], "{case}");
    }
}

#[test]
fn unchanged_rows_keep_the_selection() {
    let mut f = Fixture::new("abc");
    select(&mut f, &[0, 2]);
    f.send(Message::LibraryLoaded(0, library::scan(f.dir.path())));
    f.send(Message::ToggleSearch);
    f.send(Message::ToggleSearch);
    assert_eq!(selected(&f), [0, 2]);
    fs::write(f.dir.path().join("aa.wav"), wav(20)).unwrap();
    f.send(Message::LibraryLoaded(0, library::scan(f.dir.path())));
    assert_eq!(f.rows(), "aaabc");
    assert!(f.app.state.selection.is_empty());
}

#[test]
fn escape_clears_the_selection_before_the_search() {
    let mut f = Fixture::new("ab");
    f.app.window_width = 400.0;
    f.send(Message::ToggleSearch);
    f.send(Message::Search("a".into()));
    f.send(Message::SelectRow(0));
    f.send(Message::ToggleLyrics);
    f.send(Message::ToggleUpNext);
    f.send(Message::NewPlaylistFromSelected);
    let state = |f: &Fixture| {
        let state = &f.app.state;
        (
            state.dialog.is_some(),
            state.up_next_open,
            state.lyrics.open,
            !state.selection.is_empty(),
            state.search_active,
        )
    };
    assert_eq!(state(&f), (true, true, true, true, true));
    for expected in [
        (false, true, true, true, true),
        (false, false, true, true, true),
        (false, false, false, true, true),
        (false, false, false, false, true),
        (false, false, false, false, false),
    ] {
        _ = f.app.on_escape();
        assert_eq!(state(&f), expected);
    }
}

#[test]
fn all_rows_are_only_selected_when_they_are_shown() {
    let mut f = Fixture::new("ab");
    for (width, cover, covered) in [
        (400.0, Message::NewPlaylistDialog(Vec::new()), true),
        (400.0, Message::ToggleLyrics, true),
        (400.0, Message::ToggleUpNext, true),
        (1200.0, Message::ToggleUpNext, false),
    ] {
        f.app.window_width = width;
        let case = format!("{cover:?} at {width}");
        f.send(cover);
        f.send(Message::SelectAll);
        assert_eq!(f.app.state.selection.is_empty(), covered, "{case}");
        f.send(Message::ClearSelection);
        _ = f.app.on_escape();
    }
}

#[test]
fn the_shortcut_selects_all_in_any_layout_but_not_in_text_fields() {
    let press = |key: &str, modifiers, status| {
        let key = Key::Character(key.into());
        let event = Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Code(Code::KeyA),
            location: keyboard::Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        });
        shortcut(event, status, window::Id::unique())
    };
    let (ignored, captured) = (event::Status::Ignored, event::Status::Captured);
    for key in ["a", "A", "ф"] {
        let message = press(key, Modifiers::CTRL, ignored);
        assert!(matches!(message, Some(Message::SelectAll)), "{key}");
    }
    assert!(press("a", Modifiers::CTRL, captured).is_none());
    assert!(press("a", Modifiers::empty(), ignored).is_none());
    assert!(press("a", Modifiers::CTRL | Modifiers::SHIFT, ignored).is_none());
}

#[test]
fn a_click_counts_with_the_keys_held_when_it_began() {
    let mut f = Fixture::new("a");
    let (ctrl, none) = (Modifiers::CTRL, Modifiers::empty());
    f.send(Message::ModifiersChanged(ctrl));
    assert_eq!(f.app.state.modifiers, ctrl);
    f.send(Message::ButtonHeld(true));
    f.send(Message::ModifiersChanged(none));
    assert_eq!(f.app.state.modifiers, ctrl);
    f.send(Message::ButtonHeld(false));
    assert_eq!(f.app.state.modifiers, none);
    // The release may have gone to another window.
    f.send(Message::ModifiersChanged(ctrl));
    f.send(Message::ButtonHeld(true));
    f.send(Message::ModifiersChanged(none));
    f.send(Message::ButtonHeld(true));
    assert_eq!(f.app.state.modifiers, none);
}
