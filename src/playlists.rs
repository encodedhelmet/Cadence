// SPDX-License-Identifier: GPL-3.0-only

//! The user's playlists and the file they are kept in.

use crate::files;
use crate::model::{Playlist, PlaylistId, TrackId};
use crate::places::{Places, PortablePath};
use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

/// Version 1 had all paths as they were on this computer.
const VERSION: u32 = 2;

#[derive(Serialize, Deserialize)]
struct Document {
    version: u32,
    playlists: Vec<Record>,
}

#[derive(Serialize, Deserialize)]
struct Record {
    id: PlaylistId,
    name: String,
    tracks: Vec<PortablePath>,
}

/// Reads and writes the playlist file.
#[derive(Debug)]
pub struct Store {
    path: PathBuf,
    places: Places,
    /// Set when the existing file could be neither read nor moved aside.
    read_only: bool,
}

impl Store {
    pub fn new(path: PathBuf, places: Places) -> Self {
        Self {
            path,
            places,
            read_only: false,
        }
    }

    /// Reads the playlists. If the file is unusable it is moved aside, and the error says so.
    pub fn load(&mut self) -> Result<Vec<Playlist>, anyhow::Error> {
        let error = match fs::read(&self.path) {
            Ok(bytes) => match parse(&bytes, &self.places) {
                Ok((version, playlists)) => {
                    // At once, as the folders may change before the playlists do.
                    if version < VERSION
                        && let Err(why) = self.save(&playlists)
                    {
                        tracing::warn!(error = format!("{why:#}"), "converting the playlists");
                    }
                    return Ok(playlists);
                }
                Err(why) => why,
            },
            Err(why) if why.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(why) => why.into(),
        };
        let backup = self.backup_path();
        match fs::rename(&self.path, &backup) {
            Ok(()) => Err(error.context(format!("moved to {}", backup.display()))),
            Err(why) => {
                self.read_only = true;
                Err(error.context(format!("could not be backed up: {why}")))
            }
        }
    }

    pub fn save(&self, playlists: &[Playlist]) -> anyhow::Result<()> {
        if self.read_only {
            bail!("{} is unreadable", self.path.display());
        }
        let document = Document {
            version: VERSION,
            playlists: playlists
                .iter()
                .map(|p| Record {
                    id: p.id,
                    name: p.name.clone(),
                    tracks: p.tracks.iter().map(|t| self.places.store(t)).collect(),
                })
                .collect(),
        };
        let json = serde_json::to_vec_pretty(&document)?;
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        files::replace(&self.path, &json)
            .with_context(|| format!("writing {}", self.path.display()))
    }

    fn backup_path(&self) -> PathBuf {
        (1u32..)
            .map(|n| self.path.with_extension(format!("json.bak{n}")))
            .find(|path| fs::symlink_metadata(path).is_err())
            .unwrap_or_else(|| self.path.with_extension("json.bak"))
    }
}

/// Returns the version of the file as well.
fn parse(bytes: &[u8], places: &Places) -> anyhow::Result<(u32, Vec<Playlist>)> {
    let document: Document = serde_json::from_slice(bytes)?;
    if document.version > VERSION {
        bail!("written by a newer version");
    }
    let mut playlists: Vec<Playlist> = Vec::with_capacity(document.playlists.len());
    for record in document.playlists {
        let id = if playlists.iter().any(|p| p.id == record.id) {
            free_id(&playlists)
        } else {
            record.id
        };
        let tracks = record.tracks.into_iter();
        let tracks = tracks.map(|track| places.resolve(track).context("no home directory"));
        playlists.push(Playlist {
            id,
            name: record.name,
            tracks: tracks.collect::<Result<_, _>>()?,
        });
    }
    Ok((document.version, playlists))
}

fn free_id(playlists: &[Playlist]) -> PlaylistId {
    let highest = playlists.iter().map(|p| p.id).max().unwrap_or(0);
    highest.checked_add(1).unwrap_or_else(|| {
        (1..)
            .find(|id| playlists.iter().all(|p| p.id != *id))
            .unwrap_or_default()
    })
}

fn find(playlists: &mut [Playlist], id: PlaylistId) -> Option<&mut Playlist> {
    playlists.iter_mut().find(|p| p.id == id)
}

/// The name as it would be stored, or `None` if it is blank.
fn clean_name(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// The name, with a number added if another playlist has it already.
pub fn unused_name(playlists: &[Playlist], name: &str) -> String {
    let name = name.trim();
    let is_unused = |name: &String| playlists.iter().all(|p| p.name != *name);
    std::iter::once(name.to_owned())
        .chain((2u32..).map(|n| format!("{name} ({n})")))
        .find(is_unused)
        .unwrap_or_else(|| name.to_owned())
}

/// Adds a playlist at the end. Returns `None` if the name is blank.
pub fn create(
    playlists: &mut Vec<Playlist>,
    name: &str,
    tracks: Vec<PathBuf>,
) -> Option<PlaylistId> {
    let name = clean_name(name)?;
    let id = free_id(playlists);
    playlists.push(Playlist { id, name, tracks });
    Some(id)
}

// The functions below return whether they changed anything.

pub fn rename(playlists: &mut [Playlist], id: PlaylistId, name: &str) -> bool {
    match (clean_name(name), find(playlists, id)) {
        (Some(name), Some(playlist)) => {
            playlist.name = name;
            true
        }
        _ => false,
    }
}

pub fn delete(playlists: &mut Vec<Playlist>, id: PlaylistId) -> bool {
    let before = playlists.len();
    playlists.retain(|p| p.id != id);
    playlists.len() != before
}

pub fn add(playlists: &mut [Playlist], id: PlaylistId, tracks: &[TrackId]) -> bool {
    match find(playlists, id) {
        Some(playlist) if !tracks.is_empty() => {
            let tracks = tracks.iter().map(|track| track.to_path_buf());
            playlist.tracks.extend(tracks);
            true
        }
        _ => false,
    }
}

/// Removes the tracks at these positions.
pub fn remove(playlists: &mut [Playlist], id: PlaylistId, positions: &[usize]) -> bool {
    let Some(playlist) = find(playlists, id) else {
        return false;
    };
    let positions: HashSet<usize> = positions.iter().copied().collect();
    let before = playlist.tracks.len();
    let mut position = 0..;
    playlist
        .tracks
        .retain(|_| position.next().is_none_or(|i| !positions.contains(&i)));
    playlist.tracks.len() != before
}

/// Moves a track by `offset` places, stopping at either end.
pub fn shift(playlists: &mut [Playlist], id: PlaylistId, position: usize, offset: i32) -> bool {
    let Some(playlist) = find(playlists, id) else {
        return false;
    };
    if position >= playlist.tracks.len() {
        return false;
    }
    let target = position
        .saturating_add_signed(offset as isize)
        .min(playlist.tracks.len() - 1);
    if target == position {
        return false;
    }
    let track = playlist.tracks.remove(position);
    playlist.tracks.insert(target, track);
    true
}

/// Moves the tracks at these positions, kept in their order, to one of the spaces between tracks,
/// where 0 is above the first.
pub fn move_tracks(
    playlists: &mut [Playlist],
    id: PlaylistId,
    positions: &[usize],
    gap: usize,
) -> bool {
    let Some(playlist) = find(playlists, id) else {
        return false;
    };
    let len = playlist.tracks.len();
    let gap = gap.min(len);
    let positions: BTreeSet<usize> = positions.iter().copied().filter(|p| *p < len).collect();
    let (Some(first), Some(last)) = (positions.first(), positions.last()) else {
        return false;
    };
    let together = last - first + 1 == positions.len();
    if together && (*first..=last + 1).contains(&gap) {
        return false;
    }
    let mut moved = Vec::with_capacity(positions.len());
    let mut others = Vec::with_capacity(len);
    for (position, track) in playlist.tracks.drain(..).enumerate() {
        if positions.contains(&position) {
            moved.push(track);
        } else {
            others.push(track);
        }
    }
    let target = gap - positions.range(..gap).count();
    others.splice(target..target, moved);
    playlist.tracks = others;
    true
}

/// Moves a playlist to one of the spaces between playlists, where 0 is above the first.
pub fn move_to(playlists: &mut [Playlist], id: PlaylistId, gap: usize) -> bool {
    let Some(from) = playlists.iter().position(|p| p.id == id) else {
        return false;
    };
    let gap = gap.min(playlists.len());
    if gap > from + 1 {
        playlists[from..gap].rotate_left(1);
    } else if gap < from {
        playlists[gap..=from].rotate_right(1);
    } else {
        return false;
    }
    true
}

/// Moves a playlist by `offset` places, stopping at either end.
pub fn shift_playlist(playlists: &mut [Playlist], id: PlaylistId, offset: i32) -> bool {
    let Some(from) = playlists.iter().position(|p| p.id == id) else {
        return false;
    };
    let target = from.saturating_add_signed(offset as isize);
    move_to(
        playlists,
        id,
        target.saturating_add(usize::from(target > from)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    fn sample() -> Vec<Playlist> {
        let mut playlists = Vec::new();
        let tracks = ["/a", "/b", "/a", "/c"].map(PathBuf::from).to_vec();
        create(&mut playlists, "  Mix ", tracks);
        playlists
    }

    fn places(home: &str) -> Places {
        Places {
            music: Path::new(home).join("Music"),
            home: Some(home.into()),
        }
    }

    #[test]
    fn playlists_follow_the_home_folder() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("playlists.json");
        // From an earlier version. Reading it is enough to convert it.
        let json = r#"{"version":1,"playlists":[{"id":1,"name":"Mix","tracks":
            ["/home/a/Music/1.mp3","/home/a/2.mp3","/disk/3.mp3"]}]}"#;
        fs::write(&path, json).unwrap();
        let load = |home| {
            let mut store = Store::new(path.clone(), places(home));
            store.load().unwrap().remove(0).tracks
        };
        let paths = |paths: [&str; 3]| paths.map(PathBuf::from).to_vec();
        let old = paths(["/home/a/Music/1.mp3", "/home/a/2.mp3", "/disk/3.mp3"]);
        let new = paths(["/home/b/Music/1.mp3", "/home/b/2.mp3", "/disk/3.mp3"]);
        assert_eq!(load("/home/a"), old);
        assert_eq!(load("/home/b"), new);
    }

    #[test]
    fn tracks_are_moved_together() {
        // The positions, the gap, and what "abcdef" becomes if it changes.
        for (positions, gap, expected) in [
            (&[1][..], 0, Some("bacdef")),
            (&[1], 1, None),
            (&[1], 2, None),
            (&[1], 3, Some("acbdef")),
            (&[0], 6, Some("bcdefa")),
            (&[5], 0, Some("fabcde")),
            (&[5], 6, None),
            // Next to each other, with the gap at either end or inside.
            (&[1, 2], 1, None),
            (&[1, 2], 2, None),
            (&[1, 2], 3, None),
            (&[1, 2], 5, Some("adebcf")),
            // Apart, with the gap before, between and after them. They stay in order.
            (&[1, 3, 5], 0, Some("bdface")),
            (&[1, 3], 1, Some("abdcef")),
            (&[1, 3], 2, Some("abdcef")),
            (&[1, 3], 3, Some("acbdef")),
            (&[5, 1, 3, 1], 4, Some("acbdfe")),
            (&[0, 5], 6, Some("bcdeaf")),
            (&[0, 1, 2, 3, 4, 5], 3, None),
            // Out of date.
            (&[], 3, None),
            (&[6, 99, usize::MAX], 0, None),
            (&[2, 99], 0, Some("cabdef")),
            (&[0], usize::MAX, Some("bcdefa")),
        ] {
            let mut playlists = Vec::new();
            let tracks = "abcdef".chars().map(|c| PathBuf::from(c.to_string()));
            let id = create(&mut playlists, "Mix", tracks.collect()).unwrap();
            let changed = move_tracks(&mut playlists, id, positions, gap);
            let tracks = playlists[0].tracks.iter().map(|t| t.to_str().unwrap());
            let case = format!("{positions:?} to {gap}");
            assert_eq!(
                tracks.collect::<String>(),
                expected.unwrap_or("abcdef"),
                "{case}"
            );
            assert_eq!(changed, expected.is_some(), "{case}");
            assert!(!move_tracks(&mut playlists, id + 1, &[0], 6), "unknown");
        }
        // The same file twice.
        let mut playlists = sample();
        let id = playlists[0].id;
        assert!(move_tracks(&mut playlists, id, &[2], 0));
        assert_eq!(
            playlists[0].tracks,
            ["/a", "/a", "/b", "/c"].map(PathBuf::from)
        );
    }

    #[test]
    fn round_trip_with_odd_names() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::new(dir.path().join("sub/playlists.json"), places("/home"));
        assert_eq!(store.load().unwrap(), []);
        let mut playlists = sample();
        let odd = PathBuf::from(OsString::from_vec(b"/m\xff/100% #1 \xc3\xa9.mp3".to_vec()));
        add(&mut playlists, 1, &[odd.into()]);
        store.save(&playlists).unwrap();
        assert_eq!(store.load().unwrap(), playlists);
        // Overwriting works, and no temporary file stays behind.
        store.save(&playlists).unwrap();
        assert_eq!(fs::read_dir(dir.path().join("sub")).unwrap().count(), 1);
    }

    #[test]
    fn saving_keeps_the_file_private() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("playlists.json");
        let store = Store::new(path.clone(), places("/home"));
        store.save(&sample()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        store.save(&sample()).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn corrupt_file_is_backed_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("playlists.json");
        for n in 1..=2 {
            let content = format!("{{ broken {n}");
            fs::write(&path, &content).unwrap();
            let mut store = Store::new(path.clone(), places("/home"));
            assert!(store.load().is_err());
            let backup = dir.path().join(format!("playlists.json.bak{n}"));
            assert_eq!(fs::read_to_string(backup).unwrap(), content);
            store.save(&sample()).unwrap();
            assert_eq!(store.load().unwrap(), sample());
        }
    }

    #[test]
    fn newer_and_wrongly_typed_files_are_backed_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("playlists.json");
        for content in [r#"{"version":99,"playlists":[]}"#, "[]", ""] {
            fs::write(&path, content).unwrap();
            assert!(Store::new(path.clone(), places("/home")).load().is_err());
            assert!(!path.exists());
        }
    }

    #[test]
    fn duplicate_ids_are_repaired() {
        let json = br#"{"version":1,"playlists":[
            {"id":1,"name":"a","tracks":[]},{"id":1,"name":"b","tracks":[]}]}"#;
        let (_, playlists) = parse(json, &places("/home")).unwrap();
        assert_ne!(playlists[0].id, playlists[1].id);
    }

    #[test]
    fn names_are_trimmed_and_never_blank() {
        let mut playlists = sample();
        assert_eq!(playlists[0].name, "Mix");
        assert_eq!(create(&mut playlists, " \t", Vec::new()), None);
        assert!(!rename(&mut playlists, 1, "  "));
        assert!(rename(&mut playlists, 1, " New "));
        assert_eq!(playlists[0].name, "New");
        assert!(!rename(&mut playlists, 7, "x"));
    }

    #[test]
    fn unused_names() {
        let mut playlists = sample();
        assert_eq!(unused_name(&playlists, " Jazz "), "Jazz");
        assert_eq!(unused_name(&playlists, "Mix"), "Mix (2)");
        create(&mut playlists, "Mix (2)", Vec::new());
        assert_eq!(unused_name(&playlists, "Mix"), "Mix (3)");
    }

    #[test]
    fn arranging_playlists() {
        let arranged = |edit: &dyn Fn(&mut [Playlist]) -> bool| -> (bool, String) {
            let mut playlists = Vec::new();
            for name in ["a", "b", "c", "d"] {
                create(&mut playlists, name, Vec::new());
            }
            let changed = edit(&mut playlists);
            (changed, playlists.iter().map(|p| p.name.as_str()).collect())
        };
        let changed = |order: &str| (true, order.to_owned());
        let same = (false, "abcd".to_owned());

        let to = |id, gap| arranged(&|all| move_to(all, id, gap));
        assert_eq!(to(3, 0), changed("cabd"));
        assert_eq!(to(3, 1), changed("acbd"));
        assert_eq!(to(3, 2), same, "above itself");
        assert_eq!(to(3, 3), same, "below itself");
        assert_eq!(to(3, 4), changed("abdc"));
        assert_eq!(to(1, 4), changed("bcda"));
        assert_eq!(to(1, usize::MAX), changed("bcda"));
        assert_eq!(to(1, 0), same);
        assert_eq!(to(4, 4), same);
        assert_eq!(to(9, 0), same, "unknown");

        let by = |id, offset| arranged(&|all| shift_playlist(all, id, offset));
        assert_eq!(by(2, 1), changed("acbd"));
        assert_eq!(by(2, -1), changed("bacd"));
        assert_eq!(by(2, 0), same);
        assert_eq!(by(2, i32::MAX), changed("acdb"));
        assert_eq!(by(3, i32::MIN), changed("cabd"));
        assert_eq!(by(1, -1), same);
        assert_eq!(by(4, 1), same);
        assert_eq!(by(9, 1), same, "unknown");
        assert!(!move_to(&mut [], 1, 0));
        assert!(!shift_playlist(&mut [], 1, 1));
    }

    #[test]
    fn editing_tracks() {
        let track = |path: &str| TrackId::from(Path::new(path));
        let mut playlists = sample();
        let tracks = |p: &[Playlist]| -> String {
            p[0].tracks
                .iter()
                .map(|t| t.to_string_lossy()[1..].to_owned())
                .collect()
        };
        assert!(remove(&mut playlists, 1, &[0]));
        assert!(!remove(&mut playlists, 1, &[3]));
        assert_eq!(tracks(&playlists), "bac");
        assert!(shift(&mut playlists, 1, 0, 1));
        assert_eq!(tracks(&playlists), "abc");
        assert!(shift(&mut playlists, 1, 2, -9));
        assert_eq!(tracks(&playlists), "cab");
        assert!(!shift(&mut playlists, 1, 2, 1));
        assert!(!shift(&mut playlists, 1, 5, -1));
        assert!(add(&mut playlists, 1, &["/b", "/d"].map(track)));
        assert!(!add(&mut playlists, 1, &[]) && !add(&mut playlists, 7, &[track("/b")]));
        assert_eq!(tracks(&playlists), "cabbd");
        assert!(remove(&mut playlists, 1, &[4, 0, 2, 0, 9]));
        assert!(!remove(&mut playlists, 1, &[]) && !remove(&mut playlists, 7, &[0]));
        assert_eq!(tracks(&playlists), "ab");
        assert!(delete(&mut playlists, 1));
        assert!(!delete(&mut playlists, 1));
    }
}
