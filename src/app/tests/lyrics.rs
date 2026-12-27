// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::lyrics;

#[test]
fn lyrics_load_only_while_open() {
    let mut f = Fixture::new("abc");
    let found = |text: &str| {
        let line = lyrics::Line {
            text: text.into(),
            time: Some(Duration::from_secs(1)..Duration::from_secs(2)),
            words: Vec::new(),
        };
        let source = lyrics::Source::Local;
        let lines = vec![line];
        LyricsStatus::Ready(lyrics::Lyrics { source, lines })
    };
    let answer = |f: &mut Fixture, request, text| {
        let LyricsStatus::Ready(lyrics) = found(text) else {
            unreachable!()
        };
        f.send(Message::LyricsLoaded(request, Ok(Some(lyrics))));
    };
    f.send(Message::PlayRow(0));
    assert_eq!(f.app.lyrics_request, 0);
    f.send(Message::ToggleLyrics);
    assert_eq!(f.app.lyrics_request, 1);
    assert_eq!(f.app.state.lyrics.track, Some(f.id("a")));

    // Too late, another track is playing.
    f.send(Message::Next);
    assert_eq!(f.app.lyrics_request, 2);
    answer(&mut f, 1, "a");
    assert_eq!(f.app.state.lyrics.status, LyricsStatus::Loading);
    answer(&mut f, 2, "b");
    assert_eq!(f.app.state.lyrics.status, found("b"));
    assert_eq!(f.app.lyrics_cues.first(), Some(&Duration::from_secs(1)));

    // Known lyrics are kept while closed, but none are looked up.
    f.send(Message::ToggleLyrics);
    f.send(Message::ToggleLyrics);
    assert_eq!(f.app.lyrics_request, 2);
    f.send(Message::ToggleLyrics);
    f.send(Message::Next);
    assert_eq!(f.app.lyrics_request, 2);
    f.send(Message::ToggleLyrics);
    assert_eq!(f.app.lyrics_request, 3);
    assert!(f.app.lyrics_cues.is_empty());

    // Closing ends the search.
    f.send(Message::Open(Page::Songs));
    assert!(!f.app.state.lyrics.open && f.app.lyrics_search.is_none());
    answer(&mut f, 3, "c");
    assert_eq!(f.app.state.lyrics.status, LyricsStatus::Loading);
    f.send(Message::ToggleLyrics);
    assert_eq!(f.app.lyrics_request, 4);

    f.send(Message::LyricsLoaded(4, Err("offline".into())));
    f.send(Message::RetryLyrics);
    assert_eq!(f.app.lyrics_request, 5);
    f.send(Message::LyricsLoaded(5, Ok(None)));
    assert_eq!(f.app.state.lyrics.status, LyricsStatus::Missing);
    f.send(Message::SetLyricsOnline(false));
    assert_eq!(f.app.lyrics_request, 6);
    f.send(Message::ClearQueue);
    assert_eq!(f.app.state.lyrics.track, None);
    answer(&mut f, 6, "c");
    assert_eq!(f.app.state.lyrics.status, LyricsStatus::Loading);
}

#[test]
fn scrolling_lyrics_stops_following() {
    let mut f = Fixture::new("ab");
    f.send(Message::PlayRow(0));
    f.send(Message::ToggleLyrics);
    assert!(f.app.state.lyrics.following);
    for resume in [
        Message::FollowLyrics,
        Message::SeekTo(Duration::from_secs(1)),
        Message::SeekCommit,
        Message::Next,
    ] {
        f.send(Message::SeekPreview(1.0));
        f.send(Message::LyricsScrolled);
        assert!(!f.app.state.lyrics.following);
        f.send(resume);
        assert!(f.app.state.lyrics.following);
    }
    _ = f.app.on_search();
    assert!(f.app.state.search_active && !f.app.state.lyrics.open);
}
