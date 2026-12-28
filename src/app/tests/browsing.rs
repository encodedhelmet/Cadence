// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::covers::Art;
use crate::library_cache::Cache;

/// Pretends to carry out the jobs that are due, and returns how many there were.
fn covers_requested(f: &mut Fixture) -> usize {
    let jobs = f.app.cover_jobs();
    let count = jobs.len();
    for job in jobs {
        f.send(Message::CoversLoaded(job.nothing()));
    }
    count
}

#[test]
fn covers_load_for_the_rows_in_view() {
    let mut f = Fixture::new("abcdef");
    assert_eq!(covers_requested(&mut f), 0);
    // Set directly, as `send` would start the jobs itself.
    f.app.in_view = 1..2;
    assert_eq!(covers_requested(&mut f), 1);
    assert_eq!(covers_requested(&mut f), 0, "known to have none");
    // More than the list has since a search.
    f.app.in_view = 4..100;
    f.app.state.rows.truncate(5);
    assert_eq!(covers_requested(&mut f), 1);
    f.app.state.rows.clear();
    assert_eq!(covers_requested(&mut f), 0);
    // Files may have changed after a scan.
    f.app.in_view = 0..0;
    f.send(Message::LibraryLoaded(0, library::scan(f.dir.path())));
    f.app.in_view = 1..2;
    assert_eq!(covers_requested(&mut f), 1);
    // Missing files have none to look for.
    f.app.state.rows[2].available = false;
    f.app.in_view = 2..3;
    assert_eq!(covers_requested(&mut f), 0);
}

#[test]
fn only_the_latest_cover_counts() {
    let mut f = Fixture::new("ab");
    let art = |shade: u8| {
        let handle = widget::image::Handle::from_rgba(1, 1, vec![shade; 4]);
        Some(Art::new(handle))
    };
    let shown = |f: &Fixture| f.app.state.playback.art.as_ref().map(|art| art.cover.id());
    f.send(Message::PlayRow(0));
    let early = f.app.art_request;
    // The same track, but larger.
    f.send(Message::Rescaled(2.0));
    let (small, large) = (art(1), art(2));
    let expected = large.as_ref().map(|art| art.cover.id());
    f.send(Message::ArtLoaded(f.app.art_request, large));
    f.send(Message::ArtLoaded(early, small));
    assert_eq!(shown(&f), expected);
    let late = f.app.art_request;
    f.send(Message::ClearQueue);
    f.send(Message::ArtLoaded(late, art(3)));
    assert_eq!(shown(&f), None);
}

#[test]
fn pages_reset_search_and_sorting() {
    let mut f = Fixture::new("abc");
    f.send(Message::Sort(SortKey::Title));
    assert_eq!(f.rows(), "cba");
    f.send(Message::ToggleSearch);
    f.send(Message::Search("B".into()));
    assert_eq!(f.rows(), "b");
    f.send(Message::Open(Page::Artist("x".into())));
    assert_eq!(f.app.state.sort, SortKey::Album);
    assert!(f.app.state.search.is_empty() && !f.app.state.search_active);
    assert_eq!(f.app.nav.text(f.app.nav.active()), Some("Artists"));
    f.send(Message::Sort(SortKey::Duration));
    f.send(Message::Open(Page::Songs));
    assert_eq!(f.rows(), "cba");
}

#[test]
fn up_next_stays_open_only_beside_the_page() {
    for (width, stays) in [(1200.0, true), (400.0, false)] {
        let mut f = Fixture::new("ab");
        f.app.window_width = width;
        f.send(Message::ToggleUpNext);
        assert!(f.app.state.up_next_open);
        f.send(Message::Open(Page::Albums));
        assert_eq!(f.app.state.up_next_open, stays, "{width}");
        f.app.state.up_next_open = true;
        f.send(Message::ToggleLyrics);
        assert!(f.app.state.lyrics.open);
        assert_eq!(f.app.state.up_next_open, stays, "{width}");
        _ = f.app.on_escape();
        _ = f.app.on_escape();
        assert!(!f.app.state.up_next_open && !f.app.state.lyrics.open);
    }
}

#[test]
fn only_the_music_folder_is_cached() {
    let mut f = Fixture::new("a");
    let other = tempfile::tempdir().unwrap();
    assert!(f.app.cache_for(f.dir.path()).is_none());
    let cache = Cache::new(other.path().join("library.json"));
    f.app.library_cache = Some((f.dir.path().to_owned(), cache));
    assert!(f.app.cache_for(f.dir.path()).is_some());
    assert!(f.app.cache_for(other.path()).is_none());
}
