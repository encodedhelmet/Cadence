// SPDX-License-Identifier: GPL-3.0-only

//! Finding the user's music, and searching, sorting and grouping it.

use crate::library_cache::{Cache, Entries, Entry, Stamp};
use crate::model::{AlbumEntry, ArtistEntry, Page, SortKey, Track, TrackId};
use crate::{fl, metadata};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{self, AtomicUsize};
use std::thread;

/// Extensions of files taken for music, in lower case.
const EXTENSIONS: &[&str] = &[
    "3ga", "aac", "ac3", "aif", "aifc", "aiff", "alac", "amr", "ape", "au", "awb", "dff", "dsf",
    "dts", "eac3", "flac", "m4a", "m4b", "m4r", "mka", "mp+", "mp1", "mp2", "mp3", "mpc", "mpga",
    "mpp", "oga", "ogg", "opus", "snd", "spx", "tta", "wav", "wave", "weba", "wma", "wv",
];

/// The user's music directory, as an absolute path.
pub fn default_dir() -> PathBuf {
    let dir = dirs::audio_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join("Music")))
        .unwrap_or_else(|| PathBuf::from("Music"));
    std::path::absolute(&dir).unwrap_or(dir)
}

/// Reads all music below a directory. The error is a message for the user.
pub fn scan(dir: &Path) -> Result<Vec<Arc<Track>>, String> {
    let files = list(dir)?;
    let tracks = read_all(&files, &Entries::new());
    Ok(tracks.into_iter().map(|(track, _)| track).collect())
}

/// Like `scan`, but only reads files that are new or changed since the cache was written, or all of
/// them if `fresh` is set. Updates the cache.
pub fn scan_cached(dir: &Path, cache: &Cache, fresh: bool) -> Result<Vec<Arc<Track>>, String> {
    let files = list(dir)?;
    let old = cache.load();
    let none = Entries::new();
    let tracks = read_all(&files, if fresh { &none } else { &old });

    let new: Entries = tracks
        .iter()
        // Without a duration the file could not be read. That may be for want of a codec, so it
        // is tried again next time.
        .filter(|(track, _)| track.duration.is_some())
        .filter_map(|(track, stamp)| {
            let entry = Entry {
                stamp: (*stamp)?,
                track: track.clone(),
            };
            Some((track.id.clone(), entry))
        })
        .collect();
    if new != old
        && let Err(why) = cache.save(&new)
    {
        tracing::warn!(error = format!("{why:#}"), "the library cache is not kept");
    }
    Ok(tracks.into_iter().map(|(track, _)| track).collect())
}

/// Finds all music below a directory. The error is a message for the user.
fn list(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let shown = dir.display().to_string();
    if !dir.is_dir() {
        return Err(fl!("scan-missing", dir = shown));
    }
    if let Err(why) = std::fs::read_dir(dir) {
        tracing::error!(?dir, %why, "cannot read the music directory");
        return Err(fl!("scan-unreadable", dir = shown));
    }
    Ok(find_files(dir))
}

fn find_files(dir: &Path) -> Vec<PathBuf> {
    walkdir::WalkDir::new(dir)
        .follow_links(true) // Reports loops as errors.
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|entry| entry.depth() == 0 || !is_hidden(entry.path()))
        .filter_map(|entry| {
            entry
                .inspect_err(|why| tracing::warn!(%why, "skipped during the scan"))
                .ok()
        })
        .filter(|entry| entry.file_type().is_file() && is_music(entry.path()))
        .map(walkdir::DirEntry::into_path)
        .collect()
}

fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.as_encoded_bytes().starts_with(b"."))
}

pub fn is_music(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.contains(&e.to_lowercase().as_str()))
}

/// A track, and what its file was like just before it was read.
type Stamped = (Arc<Track>, Option<Stamp>);

/// Reads the files on all cores, keeping their order. Those that have not changed are taken from
/// `known` instead.
fn read_all(files: &[PathBuf], known: &Entries) -> Vec<Stamped> {
    let workers = thread::available_parallelism()
        .map_or(4, usize::from)
        .min(files.len());
    let next = AtomicUsize::new(0);
    let read = AtomicUsize::new(0);
    let mut tracks: Vec<(usize, Stamped)> = thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut tracks = Vec::new();
                    loop {
                        let i = next.fetch_add(1, atomic::Ordering::Relaxed);
                        let Some(path) = files.get(i) else {
                            return tracks;
                        };
                        // Taken first, so that a change while the file is read is noticed next time.
                        let stamp = Stamp::of(path);
                        let track = known
                            .get(path.as_path())
                            .filter(|entry| Some(entry.stamp) == stamp)
                            .map_or_else(
                                || {
                                    read.fetch_add(1, atomic::Ordering::Relaxed);
                                    Arc::new(metadata::read(path))
                                },
                                |entry| entry.track.clone(),
                            );
                        tracks.push((i, (track, stamp)));
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().unwrap_or_default())
            .collect()
    });
    tracks.sort_unstable_by_key(|(i, _)| *i);
    let read = read.into_inner();
    tracing::info!(count = tracks.len(), read, "read the library");
    tracks.into_iter().map(|(_, track)| track).collect()
}

/// An album is told apart from others of the same name by its artist.
type AlbumKey = (String, Option<String>);

/// A track with everything that searching and sorting need, worked out in advance.
#[derive(Debug)]
struct Item {
    track: Arc<Track>,
    haystack: String,
    title: String,
    artist: Option<String>,
    album: Option<String>,
    album_artist: Option<String>,
    group: Option<AlbumKey>,
}

/// The library, prepared for browsing.
#[derive(Debug, Default)]
pub struct Index {
    items: Vec<Item>,
    by_id: HashMap<TrackId, usize>,
    albums: Vec<AlbumEntry>,
    artists: Vec<ArtistEntry>,
}

/// A search text split into lower-case words, all of which have to be found.
#[derive(Debug, Default)]
pub struct Query(Vec<String>);

impl Query {
    pub fn new(text: &str) -> Self {
        Self(
            text.to_lowercase()
                .split_whitespace()
                .map(Into::into)
                .collect(),
        )
    }

    fn matches(&self, haystack: &str) -> bool {
        self.0.iter().all(|word| haystack.contains(word))
    }

    /// Whether a track that is not in the library matches.
    pub fn matches_track(&self, track: &Track) -> bool {
        self.0.is_empty() || self.matches(&haystack(track))
    }
}

fn haystack(track: &Track) -> String {
    let mut text = track.display_title();
    for field in [
        &track.artist,
        &track.album,
        &track.album_artist,
        &track.genre,
    ]
    .into_iter()
    .flatten()
    {
        text.push('\n');
        text.push_str(field);
    }
    text.to_lowercase()
}

impl Index {
    pub fn new(tracks: &[Arc<Track>]) -> Self {
        let groups = album_groups(tracks);
        let lower = |text: &Option<String>| text.as_ref().map(|t| t.to_lowercase());
        let items: Vec<Item> = tracks
            .iter()
            .zip(groups)
            .map(|(track, group)| Item {
                haystack: haystack(track),
                title: track.display_title().to_lowercase(),
                artist: lower(&track.artist).or_else(|| lower(&track.album_artist)),
                album: lower(&track.album),
                album_artist: group.as_ref().and_then(|(_, artist)| lower(artist)),
                group,
                track: track.clone(),
            })
            .collect();
        let albums = albums(&items);
        Self {
            by_id: items
                .iter()
                .enumerate()
                .map(|(i, item)| (item.track.id.clone(), i))
                .collect(),
            artists: artists(&items, &albums),
            albums,
            items,
        }
    }

    /// Whether a track is in the library and matches.
    pub fn matches(&self, id: &TrackId, query: &Query) -> bool {
        self.by_id
            .get(id)
            .is_some_and(|i| query.matches(&self.items[*i].haystack))
    }

    /// The matching tracks that belong on a page, sorted.
    pub fn tracks(
        &self,
        page: &Page,
        query: &Query,
        key: SortKey,
        descending: bool,
    ) -> Vec<Arc<Track>> {
        let mut items: Vec<&Item> = self
            .items
            .iter()
            .filter(|item| match page {
                Page::Album(album, artist) => item
                    .group
                    .as_ref()
                    .is_some_and(|group| group.0 == *album && group.1 == *artist),
                Page::Artist(artist) => {
                    item.track.artist.as_ref() == Some(artist)
                        || item.track.album_artist.as_ref() == Some(artist)
                }
                _ => true,
            })
            .filter(|item| query.matches(&item.haystack))
            .collect();
        items.sort_by(|a, b| compare(a, b, key, descending));
        items.into_iter().map(|item| item.track.clone()).collect()
    }

    pub fn albums(&self, query: &Query) -> Vec<AlbumEntry> {
        self.albums
            .iter()
            .filter(|entry| {
                let artist = entry.artist.as_deref().unwrap_or_default();
                query.matches(&format!("{}\n{artist}", entry.album).to_lowercase())
            })
            .cloned()
            .collect()
    }

    pub fn artists(&self, query: &Query) -> Vec<ArtistEntry> {
        self.artists
            .iter()
            .filter(|entry| query.matches(&entry.artist.to_lowercase()))
            .cloned()
            .collect()
    }
}

/// Sorts tracks without a value last in either direction.
fn unknown_last<T: Ord>(a: Option<T>, b: Option<T>, descending: bool) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) if descending => b.cmp(&a),
        (Some(a), Some(b)) => a.cmp(&b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// Only the key itself is reversed when descending; albums still play from their first track.
fn compare(a: &Item, b: &Item, key: SortKey, descending: bool) -> Ordering {
    let title = |descending| unknown_last(Some(&a.title), Some(&b.title), descending);
    let artist = |descending| unknown_last(a.artist.as_ref(), b.artist.as_ref(), descending);
    let album = |descending| {
        unknown_last(a.album.as_ref(), b.album.as_ref(), descending)
            .then_with(|| unknown_last(a.album_artist.as_ref(), b.album_artist.as_ref(), false))
    };
    let number = || {
        let disc = |item: &Item| item.track.disc_number.unwrap_or(1);
        disc(a)
            .cmp(&disc(b))
            .then_with(|| unknown_last(a.track.track_number, b.track.track_number, false))
            .then_with(|| title(false))
    };
    match key {
        SortKey::Title => title(descending).then_with(|| artist(false)),
        SortKey::Artist => artist(descending)
            .then_with(|| album(false))
            .then_with(number),
        SortKey::Album => album(descending).then_with(number),
        SortKey::Duration => {
            unknown_last(a.track.duration, b.track.duration, descending).then_with(|| title(false))
        }
    }
}

/// Assigns each track to an album. Where the album artist is not tagged, the artist stands in if
/// all of the album's tracks in the directory agree on it. Otherwise the album has no artist.
fn album_groups(tracks: &[Arc<Track>]) -> Vec<Option<AlbumKey>> {
    let mut unanimous: HashMap<(&str, Option<&Path>), Option<&str>> = HashMap::new();
    for track in tracks.iter().filter(|t| t.album_artist.is_none()) {
        let Some(album) = &track.album else { continue };
        unanimous
            .entry((album, track.id.parent()))
            .and_modify(|artist| {
                if *artist != track.artist.as_deref() {
                    *artist = None;
                }
            })
            .or_insert(track.artist.as_deref());
    }
    tracks
        .iter()
        .map(|track| {
            let album = track.album.as_ref()?;
            let artist = track.album_artist.clone().or_else(|| {
                unanimous
                    .get(&(album.as_str(), track.id.parent()))
                    .copied()
                    .flatten()
                    .map(str::to_owned)
            });
            Some((album.clone(), artist))
        })
        .collect()
}

fn albums(items: &[Item]) -> Vec<AlbumEntry> {
    let mut found: HashMap<&AlbumKey, (&Track, Option<u32>, usize)> = HashMap::new();
    for item in items {
        if let Some(group) = &item.group {
            let (_, year, count) = found.entry(group).or_insert((&item.track, None, 0));
            *year = [*year, item.track.year].into_iter().flatten().min();
            *count += 1;
        }
    }
    let mut entries: Vec<AlbumEntry> = found
        .into_iter()
        .map(|((album, artist), (first, year, track_count))| AlbumEntry {
            first: first.id.clone(),
            album: album.clone(),
            artist: artist.clone(),
            year,
            track_count,
            single: track_count == 1 && is_alone(first),
        })
        .collect();
    entries.sort_by_cached_key(|entry| {
        (
            entry.single,
            entry.album.to_lowercase(),
            entry.artist.as_ref().map(|artist| artist.to_lowercase()),
            entry.album.clone(),
            entry.artist.clone(),
        )
    });
    entries
}

/// Whether a track's tags leave room for others on the same release.
fn is_alone(track: &Track) -> bool {
    let numbers = [
        track.track_number,
        track.track_total,
        track.disc_number,
        track.disc_total,
    ];
    numbers.into_iter().flatten().all(|number| number <= 1)
}

fn artists(items: &[Item], albums: &[AlbumEntry]) -> Vec<ArtistEntry> {
    let singles: HashSet<(&str, Option<&str>)> = albums
        .iter()
        .filter(|entry| entry.single)
        .map(|entry| (entry.album.as_str(), entry.artist.as_deref()))
        .collect();
    let is_single = |(album, artist): &AlbumKey| singles.contains(&(album, artist.as_deref()));
    let mut found: HashMap<&str, (HashSet<&AlbumKey>, usize)> = HashMap::new();
    for item in items {
        let artist = item.track.artist.as_deref();
        let album_artist = item.track.album_artist.as_deref();
        for name in [artist, album_artist.filter(|name| artist != Some(*name))]
            .into_iter()
            .flatten()
        {
            let (albums, count) = found.entry(name).or_default();
            albums.extend(&item.group);
            *count += 1;
        }
    }
    let mut entries: Vec<ArtistEntry> = found
        .into_iter()
        .map(|(artist, (albums, track_count))| {
            let single_count = albums.iter().filter(|key| is_single(key)).count();
            ArtistEntry {
                artist: artist.to_owned(),
                album_count: albums.len() - single_count,
                single_count,
                track_count,
            }
        })
        .collect();
    entries.sort_by_cached_key(|entry| (entry.artist.to_lowercase(), entry.artist.clone()));
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::tests::wav;
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::time::{Duration, Instant};

    fn track(path: &str, title: &str, artist: &str, album: &str, disc: u32, n: u32) -> Track {
        let some = |s: &str| (!s.is_empty()).then(|| s.to_owned());
        Track {
            title: some(title),
            artist: some(artist),
            album: some(album),
            disc_number: (disc > 0).then_some(disc),
            track_number: (n > 0).then_some(n),
            ..Track::untagged(Path::new(path))
        }
    }

    fn index(tracks: Vec<Track>) -> Index {
        Index::new(&tracks.into_iter().map(Arc::new).collect::<Vec<_>>())
    }

    fn titles(index: &Index, page: &Page, query: &str, key: SortKey, desc: bool) -> Vec<String> {
        index
            .tracks(page, &Query::new(query), key, desc)
            .iter()
            .map(|t| t.display_title())
            .collect()
    }

    #[test]
    fn scans_recursively_and_survives_bad_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("a b/100% #é")).unwrap();
        fs::create_dir(root.join(".hidden")).unwrap();
        fs::write(root.join("a b/100% #é/one.WAV"), wav(1)).unwrap();
        fs::write(root.join(".hidden/two.wav"), wav(1)).unwrap();
        fs::write(root.join("broken.mp3"), "garbage").unwrap();
        fs::write(root.join("empty.flac"), "").unwrap();
        fs::write(root.join("notes.txt"), "text").unwrap();
        fs::create_dir(root.join("folder.mp3")).unwrap();
        symlink(root, root.join("a b/loop")).unwrap();
        symlink(root.join("missing"), root.join("dangling.mp3")).unwrap();

        let tracks = scan(root).unwrap();
        let names: Vec<_> = tracks.iter().map(|t| t.display_title()).collect();
        assert_eq!(names, ["one", "broken", "empty"]);
        let one = &tracks[0];
        assert_eq!(one.duration, Some(Duration::from_secs(1)));
        assert_eq!(one.sample_rate, Some(8_000));
        assert_eq!(one.channels, Some(1));
        assert_eq!(one.bit_depth, Some(16));
        assert_eq!(one.codec.as_deref(), Some("WAV"));
        assert_eq!(one.file_size, 16_044);
        assert_eq!(tracks[1].duration, None);
    }

    #[test]
    fn follows_links_to_other_directories() {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        fs::write(other.path().join("x.wav"), wav(1)).unwrap();
        symlink(other.path(), dir.path().join("linked")).unwrap();
        assert_eq!(scan(dir.path()).unwrap().len(), 1);
    }

    #[test]
    fn missing_directory_fails() {
        let dir = tempfile::tempdir().unwrap();
        assert!(scan(&dir.path().join("nope")).is_err());
        assert_eq!(scan(dir.path()), Ok(Vec::new()));
    }

    #[test]
    fn search_covers_the_fields_and_ignores_case() {
        let mut tagged = track("/1", "Über Song", "Björk", "Homogenic", 0, 0);
        tagged.album_artist = Some("Somebody".into());
        tagged.genre = Some("Trip Hop".into());
        tagged.composer = Some("Hidden".into());
        let index = index(vec![tagged, track("/dir/File Name.mp3", "", "", "", 0, 0)]);
        let found = |q| titles(&index, &Page::Songs, q, SortKey::Title, false).len();
        for query in [
            "ÜBER",
            "björk",
            "genic",
            "SOMEBODY",
            "trip hop",
            "song homo",
        ] {
            assert_eq!(found(query), 1, "{query}");
        }
        assert_eq!(found("file name"), 1);
        assert_eq!(found("hidden"), 0);
        assert_eq!(found("über nothing"), 0);
        assert_eq!(found("  "), 2);
    }

    #[test]
    fn albums_sort_by_disc_and_track() {
        let index = index(vec![
            track("/1", "d2t1", "A", "X", 2, 1),
            track("/2", "d1t10", "A", "X", 1, 10),
            track("/3", "d1t2", "A", "X", 0, 2),
            track("/4", "untracked", "A", "X", 1, 0),
            track("/5", "none", "A", "", 0, 1),
            track("/6", "other", "B", "Y", 0, 1),
        ]);
        let list = |key, desc| titles(&index, &Page::Songs, "", key, desc);
        let x = ["d1t2", "d1t10", "untracked", "d2t1"];
        assert_eq!(
            list(SortKey::Album, false),
            [&x[..], &["other", "none"]].concat()
        );
        // Descending turns the albums around, not the tracks in them.
        assert_eq!(
            list(SortKey::Album, true),
            [&["other"], &x[..], &["none"]].concat()
        );
        assert_eq!(
            list(SortKey::Artist, true),
            [&["other"], &x[..], &["none"]].concat()
        );
        let page = Page::Album("X".into(), Some("A".into()));
        assert_eq!(titles(&index, &page, "", SortKey::Album, false), x);
    }

    #[test]
    fn unknown_durations_come_last() {
        let mut tracks = vec![
            track("/1", "none", "", "", 0, 0),
            track("/2", "long", "", "", 0, 0),
            track("/3", "short", "", "", 0, 0),
        ];
        tracks[1].duration = Some(Duration::from_secs(9));
        tracks[2].duration = Some(Duration::from_secs(1));
        let index = index(tracks);
        let list = |desc| titles(&index, &Page::Songs, "", SortKey::Duration, desc);
        assert_eq!(list(false), ["short", "long", "none"]);
        assert_eq!(list(true), ["long", "short", "none"]);
    }

    #[test]
    fn groups_albums_and_artists() {
        let mut tracks = vec![
            track("/hits a/1", "1", "A", "Hits", 0, 1),
            track("/hits b/1", "2", "B", "Hits", 0, 1),
            track("/mix/1", "3", "A", "Mix", 0, 1),
            track("/mix/2", "4", "B", "Mix", 0, 2),
            track("/feat/1", "5", "A feat. C", "Solo", 0, 1),
            track("/feat/2", "6", "A", "Solo", 0, 2),
            track("/loose", "7", "A", "", 0, 0),
        ];
        tracks[4].album_artist = Some("A".into());
        tracks[5].album_artist = Some("A".into());
        tracks[5].year = Some(2001);
        let index = index(tracks);
        let albums = index.albums(&Query::default());
        let names: Vec<_> = albums
            .iter()
            .map(|a| (a.album.as_str(), a.artist.as_deref(), a.track_count))
            .collect();
        let expected = [
            ("Mix", None, 2),
            ("Solo", Some("A"), 2),
            // Singles come last.
            ("Hits", Some("A"), 1),
            ("Hits", Some("B"), 1),
        ];
        assert_eq!(names, expected);
        assert_eq!(albums[1].year, Some(2001));
        for album in &albums {
            let page = Page::Album(album.album.clone(), album.artist.clone());
            let tracks = titles(&index, &page, "", SortKey::Album, false);
            assert_eq!(tracks.len(), album.track_count);
        }
        let artists = index.artists(&Query::default());
        assert_eq!(artists[0].artist, "A");
        assert_eq!((artists[0].album_count, artists[0].single_count), (2, 1));
        assert_eq!(artists[0].track_count, 5);
        let page = Page::Artist("A".into());
        assert_eq!(titles(&index, &page, "", SortKey::Album, false).len(), 5);
        assert_eq!(index.albums(&Query::new("hits b")).len(), 1);
        assert_eq!(index.artists(&Query::new("FEAT")).len(), 1);
    }

    #[test]
    fn singles_are_told_from_incomplete_albums() {
        let single = |change: fn(&mut Track)| {
            let mut track = track("/1", "1", "A", "X", 0, 0);
            change(&mut track);
            index(vec![track]).albums(&Query::default())[0].single
        };
        assert!(single(|_| ()));
        assert!(single(
            |t| (t.track_number, t.track_total) = (Some(1), Some(1))
        ));
        assert!(!single(|t| t.track_number = Some(4)));
        assert!(!single(
            |t| (t.track_number, t.track_total) = (Some(1), Some(12))
        ));
        assert!(!single(|t| t.disc_total = Some(2)));
    }

    #[test]
    fn ten_thousand_tracks_are_quick() {
        let index = index(
            (0..10_000)
                .map(|i| {
                    let n = i * 7919 % 10_000;
                    let artist = format!("Artist {}", n % 300);
                    let album = format!("Album {}", n % 1_000);
                    track(
                        &format!("/{i}"),
                        &format!("Song {n}"),
                        &artist,
                        &album,
                        0,
                        1,
                    )
                })
                .collect(),
        );
        let start = Instant::now();
        assert_eq!(
            titles(&index, &Page::Songs, "s", SortKey::Artist, false).len(),
            10_000
        );
        // Generous, since this also runs unoptimized and on busy machines.
        assert!(start.elapsed() < Duration::from_secs(1));
    }
}
