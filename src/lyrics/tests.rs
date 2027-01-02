// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::player::tests::wav;
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Lines with their times in milliseconds. There is no end for one that lasts as long as the track.
pub fn show(lines: &[Line]) -> Vec<String> {
    let show = |line: &Line| match &line.time {
        Some(time) => format!("{} {}", range(time), line.text),
        None => line.text.clone(),
    };
    lines.iter().map(show).collect()
}

pub fn show_words(line: &Line) -> Vec<String> {
    let show = |word: &Word| format!("{} {}", range(&word.time), &line.text[word.text.clone()]);
    line.words.iter().map(show).collect()
}

fn range(time: &Range<Duration>) -> String {
    let end = (time.end != Duration::MAX).then(|| time.end.as_millis().to_string());
    format!("{}-{}", time.start.as_millis(), end.unwrap_or_default())
}

struct Fixture {
    dir: tempfile::TempDir,
    track: Track,
    requests: Arc<AtomicUsize>,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("music")).unwrap();
        let path = dir.path().join("music/song.wav");
        fs::write(&path, wav(1)).unwrap();
        let mut track = Track::untagged(&path);
        track.title = Some("Song".into());
        track.artist = Some("Band".into());
        track.duration = Some(Duration::from_secs(200));
        Self {
            dir,
            track,
            requests: Arc::default(),
        }
    }

    fn write(&self, name: &str, content: impl AsRef<[u8]>) {
        fs::write(self.dir.path().join("music").join(name), content).unwrap();
    }

    /// Loads with a service that has these lyrics, or `None` if it cannot be reached.
    async fn load(&self, online: bool, service: Option<&str>) -> Result<Vec<String>, String> {
        let requests = self.requests.clone();
        let record = service.map(|lyrics| {
            json!({
                "trackName": "Song", "artistName": "Band", "duration": 200, "syncedLyrics": lyrics,
            })
        });
        let get = move |request: online::Request| {
            requests.fetch_add(1, Ordering::Relaxed);
            let record = record.clone().ok_or("offline")?;
            Ok((request.path == "get").then(|| record.to_string().into_bytes()))
        };
        let dir = self.dir.path().join("cache");
        let lyrics = load_with(&self.track, online, Some(dir), get).await?;
        Ok(lyrics.map_or(Vec::new(), |lyrics| {
            let source = match lyrics.source {
                Source::Local => "local".to_owned(),
                Source::Online(name) => name,
            };
            let mut shown = show(&lyrics.lines);
            shown.insert(0, source);
            shown
        }))
    }

    /// How many requests were sent since the last time.
    fn requests(&self) -> usize {
        self.requests.swap(0, Ordering::Relaxed)
    }
}

#[tokio::test]
async fn timed_local_lyrics_are_enough() {
    let fixture = Fixture::new();
    fixture.write("song.lrc", "[00:01]Local");
    let found = fixture.load(true, Some("[00:01]Online")).await.unwrap();
    assert_eq!(found, ["local", "1000- Local"]);
    assert_eq!(fixture.requests(), 0);
    let mut files: Vec<_> = fs::read_dir(fixture.dir.path().join("music"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    files.sort();
    assert_eq!(files, ["song.lrc", "song.wav"], "left alone");
}

#[tokio::test]
async fn untimed_local_lyrics_are_a_fallback() {
    let fixture = Fixture::new();
    // UTF-16, as Windows writes it.
    let text = "\u{feff}Löcal".encode_utf16();
    let bytes: Vec<u8> = text.flat_map(u16::to_le_bytes).collect();
    fixture.write("song.LRC", bytes);
    let local = ["local", "Löcal"];
    assert_eq!(fixture.load(false, Some("[00:01]a")).await.unwrap(), local);
    assert_eq!(fixture.load(true, None).await.unwrap(), local);
    assert_eq!(fixture.load(true, Some("Untimed")).await.unwrap(), local);
    // The untimed ones are saved, but no better.
    fixture.requests();
    assert_eq!(fixture.load(true, Some("[00:01]a")).await.unwrap(), local);
    assert_eq!(fixture.requests(), 0);

    let fixture = Fixture::new();
    fixture.write("song.lrc", "Local");
    let online = ["LRCLIB", "1000- a"];
    assert_eq!(fixture.load(true, Some("[00:01]a")).await.unwrap(), online);
}

#[tokio::test]
async fn answers_are_saved_but_failures_are_not() {
    let fixture = Fixture::new();
    assert!(fixture.load(false, None).await.unwrap().is_empty());
    assert_eq!(fixture.requests(), 0, "not allowed");
    assert!(fixture.load(true, None).await.is_err());
    assert_eq!(fixture.requests(), 1);
    let found = ["LRCLIB", "1000- a"];
    assert_eq!(fixture.load(true, Some("[00:01]a")).await.unwrap(), found);
    assert_eq!(fixture.requests(), 2);
    // From now on without the network.
    assert_eq!(fixture.load(true, None).await.unwrap(), found);
    assert_eq!(fixture.load(false, None).await.unwrap(), found);
    assert_eq!(fixture.requests(), 0);

    let fixture = Fixture::new();
    assert!(fixture.load(true, Some("")).await.unwrap().is_empty());
    fixture.requests();
    assert!(
        fixture
            .load(true, Some("[00:01]a"))
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(fixture.requests(), 0, "a miss is remembered");
}

#[tokio::test]
async fn markers_of_singers_are_hidden_in_every_source() {
    let text = "[00:01]v1: Red kite\n[00:02]v2: Blue boat";
    let shown = |source| [source, "1000-2000 Red kite", "2000- Blue boat"];
    let fixture = Fixture::new();
    fixture.write("song.lrc", text);
    assert_eq!(fixture.load(false, None).await.unwrap(), shown("local"));

    let fixture = Fixture::new();
    let online = fixture.load(true, Some(text)).await.unwrap();
    assert_eq!(online, shown("LRCLIB"));
    // What was saved still has the markers.
    let saved = fs::read_dir(fixture.dir.path().join("cache")).unwrap();
    let saved = saved.map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap());
    assert!(saved.collect::<String>().contains("v1: Red kite"));
    assert_eq!(fixture.load(false, None).await.unwrap(), shown("LRCLIB"));
}

#[test]
fn old_lyrics_outlive_a_miss() {
    let query = Query {
        title: "Song".into(),
        artist: "Band".into(),
        album: None,
        duration: Some(200),
    };
    let content = saved::Content {
        service: "LRCLIB".into(),
        format: saved::Format::Lrc,
        text: "[00:01]a".into(),
    };
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let old = Saved::new(&query, Some(content), SystemTime::UNIX_EPOCH);
    old.write(dir).unwrap();
    assert!(!old.is_fresh(SystemTime::now()));
    let failed = look_up(&query, Some(dir), |_| Err("offline".into()));
    assert_eq!(failed, Err("offline".into()));
    assert_eq!(saved::read(dir, &query).as_ref(), Some(&old));
    let new = look_up(&query, Some(dir), |_| Ok(None)).unwrap();
    assert_eq!(new.content, old.content);
    assert!(new.is_fresh(SystemTime::now()));
    // Whoever waited for that does not ask again.
    let again = look_up(&query, Some(dir), |_| Err("unused".into()));
    assert_eq!(again, Ok(new));
}

#[test]
fn finer_times_win_among_local_lyrics() {
    // A FLAC file with nothing but a Vorbis comment.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.flac");
    let tag = |comment: &str| {
        let mut block = vec![0; 4];
        block.extend(1u32.to_le_bytes());
        block.extend((comment.len() as u32).to_le_bytes());
        block.extend(comment.as_bytes());
        let mut bytes = b"fLaC\x00\x00\x00\x22".to_vec();
        bytes.extend([0x10, 0, 0x10, 0, 0, 0, 0, 0, 0, 0, 0x0A, 0xC4, 0x42, 0xF0]);
        bytes.extend([0; 20]);
        bytes.push(0x84);
        bytes.extend(&(block.len() as u32).to_be_bytes()[1..]);
        bytes.extend(block);
        fs::write(&path, bytes).unwrap();
    };
    let text = || local(&path, None).map(|lyrics| lyrics.lines[0].text.clone());
    tag("LYRICS=Tag");
    assert_eq!(text().as_deref(), Some("Tag"));
    fs::write(path.with_extension("lrc"), "Beside").unwrap();
    assert_eq!(text().as_deref(), Some("Beside"));
    tag("SYNCEDLYRICS=[00:01]Tag");
    assert_eq!(text().as_deref(), Some("Tag"));
    fs::write(path.with_extension("lrc"), "[00:01]Beside").unwrap();
    assert_eq!(text().as_deref(), Some("Beside"));
    tag("lyrics=[00:01]<00:01>Tag <00:02>words");
    assert_eq!(text().as_deref(), Some("Tag words"));
    tag("LYRICS=[00:01]v1: <00:01>Red <00:02>kite");
    assert_eq!(text().as_deref(), Some("Red kite"));
}

/// Asks the real service: `cargo test live -- --ignored --nocapture`
#[tokio::test]
#[ignore = "needs the network"]
async fn live() {
    let dir = tempfile::tempdir().unwrap();
    for (title, artist, album, seconds) in [
        ("Blinding Lights", "The Weeknd", "After Hours", 200),
        ("Bohemian Rhapsody", "Queen", "A Night at the Opera", 355),
    ] {
        let mut track = Track::untagged("/none.flac".as_ref());
        track.title = Some(title.into());
        track.artist = Some(artist.into());
        track.album = Some(album.into());
        track.duration = Some(Duration::from_secs(seconds));
        let cache = Some(dir.path().to_owned());
        let found = load_with(&track, true, cache.clone(), online::get).await;
        let lyrics = found.unwrap().unwrap();
        println!(
            "{title}: {:?}, {} lines",
            timing(&lyrics),
            lyrics.lines.len()
        );
        for line in lyrics.lines.iter().take(3) {
            println!("  {:?} {}", line.time, line.text);
            println!("  {:?}", show_words(line));
        }
        let saved = load_with(&track, true, cache, |_| Err("not saved".into())).await;
        assert_eq!(saved.unwrap(), Some(lyrics));
    }
}
