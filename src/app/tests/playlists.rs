// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::import;
use cosmic::widget::segmented_button::{InsertPosition, ReorderEvent};

#[test]
fn playlists_are_edited_and_kept() {
    let mut f = Fixture::new("abc");
    f.send(Message::NewPlaylistDialog(Vec::new()));
    f.send(Message::DialogText("  ".into()));
    f.send(Message::DialogConfirm);
    assert!(f.app.state.dialog.is_some(), "blank names are refused");
    f.send(Message::DialogText(" Mix ".into()));
    f.send(Message::DialogConfirm);
    let id = f.app.state.playlists[0].id;
    assert_eq!(f.app.state.page, Page::Playlist(id));
    assert_eq!(f.app.nav.text(f.app.nav.active()), Some("Mix"));

    for name in ["a", "b", "a", "gone"] {
        f.send(Message::AddToPlaylist(id, f.id(name)));
    }
    f.send(Message::MoveInPlaylist(id, 1, -1));
    assert_eq!(f.rows(), "baagone");
    assert!(!f.app.state.rows[3].available);
    f.send(Message::PlayRow(2));
    assert_eq!((f.current(), f.app.queue.len()), ("a".into(), 3));
    assert_eq!(f.app.queue.position(), Some(2));

    let again = Fixture::start(f.dir.path());
    assert_eq!(again.state.playlists, f.app.state.playlists);

    f.send(Message::DeletePlaylistDialog(id));
    f.send(Message::DialogConfirm);
    assert_eq!(f.app.state.page, Page::Songs);
    assert!(f.app.state.playlists.is_empty());
}

#[test]
fn dragged_tracks_are_moved_and_stay_selected() {
    let mut f = Fixture::new("abcde");
    let tracks = ["a", "b", "gone", "c", "a", "d"].map(|name| f.id(name));
    f.send(Message::NewPlaylistDialog(tracks.to_vec()));
    f.send(Message::DialogText("Mix".into()));
    f.send(Message::DialogConfirm);
    let id = f.app.state.playlists[0].id;
    f.send(Message::Open(Page::Playlist(id)));
    let selected = |f: &Fixture| f.app.state.selection.iter().collect::<Vec<_>>();
    f.send(Message::PlayRow(1));
    let generation = f.player().generation();

    // One that is not selected. The rows change, so others are no longer selected.
    f.send(Message::SelectRow(0));
    f.send(Message::MoveTracks(id, vec![2], 6));
    assert_eq!(f.rows(), "abcadgone");
    assert!(f.app.state.selection.is_empty());

    // All that are selected, to either end and between others.
    for index in [0, 2, 5] {
        f.send(Message::SelectRow(index));
    }
    for (gap, rows, places) in [
        (4, "baacgoned", [2, 3, 4]),
        (0, "acgonebad", [0, 1, 2]),
        (6, "badacgone", [3, 4, 5]),
    ] {
        let positions = selected(&f);
        f.send(Message::MoveTracks(id, positions, gap));
        assert_eq!((f.rows(), selected(&f)), (rows.into(), places.into()));
        let again = Fixture::start(f.dir.path());
        assert_eq!(again.state.playlists, f.app.state.playlists);
    }
    // Ranges go on from there.
    f.send(Message::SelectTo(4, false));
    assert_eq!(selected(&f), [3, 4]);
    assert_eq!(f.current(), "b");
    assert_eq!(f.player().generation(), generation, "it plays on");
}

#[test]
fn dragging_tracks_to_where_they_are_saves_nothing() {
    let mut f = Fixture::new("abc");
    let tracks = ["a", "b", "c"].map(|name| f.id(name));
    f.send(Message::NewPlaylistDialog(tracks.to_vec()));
    f.send(Message::DialogText("Mix".into()));
    f.send(Message::DialogConfirm);
    let id = f.app.state.playlists[0].id;
    f.send(Message::Open(Page::Playlist(id)));
    f.send(Message::SelectRow(1));
    let file = f.dir.path().join("playlists.json");
    fs::remove_file(&file).unwrap();
    for (positions, gap) in [
        (vec![1], 1),
        (vec![1], 2),
        (vec![0], 1),
        // Out of date.
        (vec![3, 9], 0),
        (Vec::new(), 0),
    ] {
        f.send(Message::MoveTracks(id, positions, gap));
        f.send(Message::MoveTracks(id + 1, vec![0], 3));
        assert_eq!(f.rows(), "abc");
        assert!(f.app.state.selection.contains(1));
        assert!(!file.exists());
    }
}

#[test]
fn sidebar_ends_with_a_button_for_new_playlists() {
    let mut f = Fixture::new("a");
    // The entries below the pages, and whether there is a line above them.
    let below_pages = |f: &Fixture| -> Vec<(String, bool)> {
        let nav = &f.app.nav;
        nav.iter()
            .skip(4)
            .map(|id| {
                let line = nav.divider_above(id).unwrap_or(false);
                (nav.text(id).unwrap().to_owned(), line)
            })
            .collect()
    };
    let button = fl!("new-playlist");
    assert_eq!(below_pages(&f), [(button.clone(), true)]);

    for name in ["One", "Two"] {
        let id = f.app.nav.iter().last().unwrap();
        let active = f.app.nav.active();
        let _ = f.app.on_nav_select(id);
        assert_eq!(
            f.app.state.dialog,
            Some(Dialog::NewPlaylist(String::new(), Vec::new()))
        );
        assert_eq!(f.app.nav.active(), active, "the button is not a page");
        f.send(Message::DialogText(name.into()));
        f.send(Message::DialogConfirm);
        let _ = f.app.on_nav_select(id);
        assert_eq!(f.app.state.dialog, None, "the button from before is gone");
    }
    assert_eq!(
        below_pages(&f),
        [("One".into(), true), ("Two".into(), false), (button, false)]
    );
}

#[test]
fn playlists_that_are_not_open_are_edited() {
    let mut f = Fixture::new("a");
    for name in ["Open", "Other"] {
        f.send(Message::NewPlaylistDialog(vec![f.id("a")]));
        f.send(Message::DialogText(name.into()));
        f.send(Message::DialogConfirm);
    }
    let ids: Vec<_> = f.app.state.playlists.iter().map(|p| p.id).collect();
    f.send(Message::Open(Page::Playlist(ids[0])));
    let names = |f: &Fixture| -> Vec<String> {
        let entries = f.app.nav.iter().skip(4);
        entries
            .filter(|entry| f.app.nav.data::<Page>(*entry).is_some())
            .map(|entry| f.app.nav.text(entry).unwrap().to_owned())
            .collect()
    };

    f.send(Message::RenamePlaylistDialog(ids[1]));
    f.send(Message::DialogText("Renamed".into()));
    f.send(Message::DialogConfirm);
    assert_eq!(names(&f), ["Open", "Renamed"]);

    f.send(Message::DeletePlaylistDialog(ids[1]));
    f.send(Message::DialogCancel);
    assert_eq!(names(&f), ["Open", "Renamed"]);

    f.send(Message::DeletePlaylistDialog(ids[1]));
    f.send(Message::DialogConfirm);
    assert_eq!(names(&f), ["Open"]);
    assert_eq!(f.app.state.page, Page::Playlist(ids[0]));
    assert_eq!(f.app.nav.text(f.app.nav.active()), Some("Open"));
}

#[test]
fn export_dialog_keeps_its_options() {
    let mut f = Fixture::new("a");
    f.send(Message::NewPlaylistDialog(vec![f.id("a")]));
    f.send(Message::DialogText("Mix".into()));
    f.send(Message::DialogConfirm);
    let id = f.app.state.playlists[0].id;
    f.send(Message::ExportPlaylistDialog(id));
    let options = export::Options {
        format: export::Format::Wpl,
        relative: false,
    };
    f.send(Message::DialogExport(options));
    let dialog = Some(Dialog::ExportPlaylist(id, options));
    assert_eq!(f.app.state.dialog, dialog);
    f.send(Message::DialogCancel);
    // Too late, the dialog is gone.
    f.send(Message::DialogExport(options));
    assert_eq!(f.app.state.dialog, None);
}

#[test]
fn imported_playlists_are_added() {
    let mut f = Fixture::new("a");
    let imported = import::Imported {
        name: "Mix".into(),
        tracks: vec![f.id("a").to_path_buf(), f.id("gone").to_path_buf()],
        found: 1,
        missing: 1,
        streams: 0,
    };
    let bad = ("b.pls".to_owned(), Err("broken".to_owned()));
    let good = ("a.pls".to_owned(), Ok(imported));
    f.send(Message::PlaylistsImported(Ok(vec![bad.clone()])));
    f.send(Message::PlaylistsImported(Ok(Vec::new())));
    f.send(Message::PlaylistsImported(Err("no portal".into())));
    assert!(f.app.state.playlists.is_empty());
    assert_eq!(f.app.state.page, Page::Songs);

    // The first one opens, and no other is replaced.
    f.send(Message::PlaylistsImported(Ok(vec![
        bad,
        good.clone(),
        good,
    ])));
    let names: Vec<_> = f.app.state.playlists.iter().map(|p| &p.name).collect();
    assert_eq!(names, ["Mix", "Mix (2)"]);
    assert_eq!(f.app.state.page, Page::Playlist(1));
    assert_eq!(f.rows(), "agone");
    let again = Fixture::start(f.dir.path());
    assert_eq!(again.state.playlists, f.app.state.playlists);
}

/// The names of the playlists in the sidebar, which must be those of the state.
fn sidebar(f: &Fixture) -> String {
    let nav = &f.app.nav;
    let playlists = nav
        .iter()
        .filter(|entry| matches!(nav.data(*entry), Some(Page::Playlist(_))));
    let names: String = playlists.filter_map(|entry| nav.text(entry)).collect();
    let state = f.app.state.playlists.iter();
    assert_eq!(names, state.map(|p| p.name.as_str()).collect::<String>());
    names
}

fn with_playlists(names: &[&str]) -> Fixture {
    let mut f = Fixture::new("a");
    for name in names {
        f.send(Message::NewPlaylistDialog(Vec::new()));
        f.send(Message::DialogText((*name).into()));
        f.send(Message::DialogConfirm);
    }
    f
}

fn entry(f: &Fixture, name: &str) -> nav_bar::Id {
    let nav = &f.app.nav;
    nav.iter().find(|id| nav.text(*id) == Some(name)).unwrap()
}

#[test]
fn arranged_playlists_stay_open_and_are_kept() {
    let mut f = with_playlists(&["A", "B", "C"]);
    let id = f.app.state.playlists[1].id;
    f.send(Message::Open(Page::Playlist(id)));
    f.send(Message::ShiftPlaylist(id, -1));
    assert_eq!(sidebar(&f), "BAC");
    f.send(Message::ShiftPlaylist(id, -1));
    f.send(Message::ShiftPlaylist(99, 1));
    assert_eq!(sidebar(&f), "BAC");
    assert_eq!(f.app.state.page, Page::Playlist(id));
    assert_eq!(f.app.nav.text(f.app.nav.active()), Some("B"));

    f.send(Message::SidebarReordered(ReorderEvent {
        dragged: entry(&f, "B"),
        target: entry(&f, "C"),
        position: InsertPosition::After,
    }));
    assert_eq!(sidebar(&f), "ACB");
    assert_eq!(f.app.state.page, Page::Playlist(id));
    assert_eq!(f.app.nav.text(f.app.nav.active()), Some("B"));

    let again = Fixture::start(f.dir.path());
    assert_eq!(again.state.playlists, f.app.state.playlists);
}

#[test]
fn drops_in_the_sidebar() {
    let (songs, queue, button) = (fl!("songs"), fl!("queue"), fl!("new-playlist"));
    let dropped = |dragged: &str, target: &str, position| {
        let mut f = with_playlists(&["A", "B", "C"]);
        f.send(Message::SidebarReordered(ReorderEvent {
            dragged: entry(&f, dragged),
            target: entry(&f, target),
            position,
        }));
        sidebar(&f)
    };
    use InsertPosition::{After, Before};
    assert_eq!(dropped("C", "A", Before), "CAB");
    assert_eq!(dropped("C", "A", After), "ACB");
    assert_eq!(dropped("A", "B", Before), "ABC");
    assert_eq!(dropped("A", "B", After), "BAC");
    for position in [Before, After] {
        // Above and below the playlists there is only the start and the end.
        assert_eq!(dropped("B", &songs, position), "BAC");
        assert_eq!(dropped("B", &queue, position), "BAC");
        assert_eq!(dropped("B", &button, position), "ACB");
        // These stay where they are.
        assert_eq!(dropped(&songs, "C", position), "ABC");
        assert_eq!(dropped(&button, "A", position), "ABC");
    }
}

#[test]
fn drops_of_entries_that_are_gone_are_ignored() {
    let mut f = with_playlists(&["A", "B"]);
    let (a, b) = (entry(&f, "A"), entry(&f, "B"));
    f.send(Message::ShiftPlaylist(f.app.state.playlists[0].id, 1));
    assert_eq!(sidebar(&f), "BA");
    for (dragged, target) in [(a, b), (a, entry(&f, "B")), (entry(&f, "A"), b)] {
        for position in [InsertPosition::Before, InsertPosition::After] {
            f.send(Message::SidebarReordered(ReorderEvent {
                dragged,
                target,
                position,
            }));
            assert_eq!(sidebar(&f), "BA");
        }
    }
}
