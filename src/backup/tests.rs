// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

struct Fixture {
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for name in ["old", "new", "disk"] {
            fs::create_dir(dir.path().join(name)).unwrap();
        }
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn song(&self, name: &str, content: &str) -> PathBuf {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    /// The library has these files, and one playlist has all of `listed`.
    fn contents(&self, library: &[&PathBuf], listed: &[&PathBuf], include_music: bool) -> Contents {
        let track = |path: &&PathBuf| {
            let track = Track::untagged(path);
            (track.id.clone(), Arc::new(track))
        };
        Contents {
            config: Config {
                volume_limit: 45,
                ..Config::default()
            },
            playlists: vec![Playlist {
                id: 7,
                name: "Mix".into(),
                tracks: listed.iter().map(|path| path.to_path_buf()).collect(),
            }],
            library: library.iter().map(track).collect(),
            music_dir: self.path("old"),
            include_music,
        }
    }

    fn save(&self, contents: &Contents) -> usize {
        write::save(&self.path("b.zip"), contents).unwrap()
    }

    fn restore(&self) -> Restored {
        read::restore(&self.path("b.zip"), &self.path("new")).unwrap()
    }

    /// An archive with these files, after a valid beginning.
    fn craft(&self, files: &[(&str, &[u8])]) {
        let mut zip = ZipWriter::new(File::create(self.path("b.zip")).unwrap());
        let document = br#"{"version":1,"music_dir":"/gone","playlists":[],"renamed":[]}"#;
        let valid: [(&str, &[u8]); 2] = [(SETTINGS, b"{}"), (PLAYLISTS, document)];
        for (name, content) in valid.iter().chain(files) {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(content).unwrap();
        }
        zip.finish().unwrap();
    }

    fn names(&self) -> Vec<String> {
        let archive = ZipArchive::new(File::open(self.path("b.zip")).unwrap()).unwrap();
        let mut names: Vec<_> = archive
            .file_names()
            .map(|name| name.unwrap().into_owned())
            .collect();
        names.sort();
        names
    }

    fn text(&self, name: &str) -> String {
        let mut archive = ZipArchive::new(File::open(self.path("b.zip")).unwrap()).unwrap();
        let mut text = String::new();
        let mut file = archive.by_name(name).unwrap();
        file.read_to_string(&mut text).unwrap();
        text
    }
}

#[test]
fn everything_comes_back_on_another_computer() {
    let f = Fixture::new();
    let a = f.song("old/x/a.mp3", "a");
    let b = f.song("old/b.mp3", "b");
    // Not in the music folder, and named alike.
    let c = f.song("disk/1/a.mp3", "c");
    let d = f.song("disk/2/a.mp3", "dd");
    let e = f.path("old").join(OsStr::from_bytes(b"e\xff.mp3"));
    fs::write(&e, "eee").unwrap();
    let contents = f.contents(&[&a, &b, &e], &[&d, &a, &c, &e, &a], true);
    assert_eq!(f.save(&contents), 0);
    let playlist = f.text("Playlists/Mix.m3u8");
    assert!(playlist.contains("\n../Music/x/a.mp3\n"), "{playlist}");
    assert!(playlist.contains("\n../Music/Other folders/1/a.mp3\n"));

    for dir in ["old", "disk"] {
        fs::remove_dir_all(f.path(dir)).unwrap();
    }
    // Another song has the name that one of them would get.
    f.song("new/Other folders/1/a.mp3", "mine");
    let restored = f.restore();
    assert_eq!(restored.config, contents.config);
    assert_eq!((restored.copied, restored.failed), (5, 0));
    let (name, tracks) = &restored.playlists[0];
    assert_eq!(name, "Mix");
    let read: Vec<_> = tracks
        .iter()
        .map(|t| fs::read_to_string(t).unwrap())
        .collect();
    assert_eq!(read, ["dd", "a", "c", "eee", "a"]);
    assert_eq!(tracks[1], f.path("new/x/a.mp3"));
    assert_eq!(fs::read(f.path("new/b.mp3")).unwrap(), b"b");
    assert_eq!(
        fs::read(f.path("new/Other folders/1/a.mp3")).unwrap(),
        b"mine"
    );

    // A second time, everything is there.
    let again = f.restore();
    assert_eq!((again.copied, again.failed), (0, 0));
    assert_eq!(again.playlists, restored.playlists);
}

#[test]
fn nothing_is_copied_or_changed_on_the_same_computer() {
    let f = Fixture::new();
    let a = f.song("old/a.mp3", "a");
    let b = f.song("disk/b.mp3", "b");
    f.save(&f.contents(&[&a], &[&a, &b], true));
    let restored = f.restore();
    assert_eq!((restored.copied, restored.failed), (0, 0));
    assert_eq!(restored.playlists[0].1, [a, b]);
    assert_eq!(fs::read_dir(f.path("new")).unwrap().count(), 0);
}

#[test]
fn without_music_playlists_follow_the_folder() {
    let f = Fixture::new();
    let a = f.song("old/x/a.mp3", "a");
    let b = f.path("disk/b.mp3");
    assert_eq!(f.save(&f.contents(&[&a], &[&a, &b], false)), 0);
    assert_eq!(f.names(), ["Playlists/Mix.m3u8", PLAYLISTS, SETTINGS]);
    assert!(f.text("Playlists/Mix.m3u8").contains(a.to_str().unwrap()));
    assert_eq!(f.restore().playlists[0].1, [a.clone(), b.clone()]);
    fs::remove_file(&a).unwrap();
    assert_eq!(f.restore().playlists[0].1, [f.path("new/x/a.mp3"), b]);
}

#[test]
fn songs_in_the_way_stay_as_they_are() {
    let f = Fixture::new();
    let a = f.song("old/a.mp3", "from the backup");
    f.save(&f.contents(&[&a], &[&a], true));
    fs::remove_file(&a).unwrap();
    f.song("new/a.mp3", "mine");
    let restored = f.restore();
    assert_eq!((restored.copied, restored.failed), (0, 0));
    assert_eq!(restored.playlists[0].1, [f.path("new/a.mp3")]);
    assert_eq!(fs::read(f.path("new/a.mp3")).unwrap(), b"mine");
}

#[test]
fn unreadable_songs_are_left_out() {
    let f = Fixture::new();
    let a = f.song("old/a.mp3", "a");
    let gone = f.path("old/gone.mp3");
    fs::create_dir(f.path("old/z.mp3")).unwrap();
    let folder = f.path("old/z.mp3");
    let contents = f.contents(&[&a, &gone, &folder], &[&gone], true);
    assert_eq!(f.save(&contents), 2);
    assert_eq!(f.restore().playlists[0].1, [f.path("new/gone.mp3")]);
}

#[test]
fn playlist_files_have_different_names() {
    let f = Fixture::new();
    let mut contents = f.contents(&[], &[], false);
    let long = "x".repeat(300);
    contents.playlists = ["A/B", "a:b", &long, &long]
        .map(|name| Playlist {
            id: 0,
            name: name.into(),
            tracks: Vec::new(),
        })
        .into();
    f.save(&contents);
    assert_eq!(f.names().len(), 6);
    assert_eq!(f.restore().playlists.len(), 4);
}

#[test]
fn files_only_get_into_the_music_folder() {
    let f = Fixture::new();
    f.craft(&[
        ("Music/../out.mp3", b"x"),
        ("Music//tmp/cadence-out.mp3", b"x"),
        ("Music/x/../../out.mp3", b"x"),
        ("Music/run.sh", b"x"),
        ("out.mp3", b"x"),
        ("Music/ok.mp3", b"x"),
    ]);
    let restored = f.restore();
    assert_eq!((restored.copied, restored.failed), (1, 3));
    assert!(!f.path("out.mp3").exists());
    assert!(!Path::new("/tmp/cadence-out.mp3").exists());
    assert_eq!(fs::read_dir(f.path("new")).unwrap().count(), 1);
}

#[test]
fn other_files_are_refused() {
    let f = Fixture::new();
    let restore = || read::restore(&f.path("b.zip"), &f.path("new"));
    fs::write(f.path("b.zip"), "no archive").unwrap();
    assert!(restore().is_err());
    fs::write(f.path("b.zip"), "").unwrap();
    assert!(restore().is_err());
    let mut zip = ZipWriter::new(File::create(f.path("b.zip")).unwrap());
    zip.start_file("Music/a.mp3", SimpleFileOptions::default())
        .unwrap();
    zip.finish().unwrap();
    assert!(restore().is_err());
    // It would fill the disk.
    f.craft(&[("Music/a.mp3", &vec![0; 10_000_000])]);
    assert!(restore().is_err());
    assert_eq!(fs::read_dir(f.path("new")).unwrap().count(), 0);
}

#[test]
fn damaged_songs_are_not_kept() {
    let f = Fixture::new();
    let a = f.song("old/a.mp3", "something to find");
    f.save(&f.contents(&[&a], &[], true));
    fs::remove_file(&a).unwrap();
    let mut bytes = fs::read(f.path("b.zip")).unwrap();
    let at = bytes.windows(9).position(|w| w == b"something").unwrap();
    bytes[at] = b'S';
    fs::write(f.path("b.zip"), bytes).unwrap();
    let restored = f.restore();
    assert_eq!((restored.copied, restored.failed), (0, 1));
    assert_eq!(fs::read_dir(f.path("new")).unwrap().count(), 0);
}

#[test]
fn folders_may_be_read_only() {
    let f = Fixture::new();
    let a = f.song("old/a.mp3", "a");
    f.save(&f.contents(&[&a], &[&a], true));
    fs::remove_file(&a).unwrap();
    let new = f.path("new");
    fs::set_permissions(&new, fs::Permissions::from_mode(0o500)).unwrap();
    let restored = f.restore();
    assert_eq!((restored.copied, restored.failed), (0, 1));
    assert_eq!(restored.playlists[0].1, [f.path("new/a.mp3")]);
    // A sandbox may lend a file without the folder that it is in.
    let contents = f.contents(&[], &[], false);
    assert!(write::save(&new.join("b.zip"), &contents).is_err());
    fs::set_permissions(&new, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(new.join("b.zip"), "").unwrap();
    fs::set_permissions(&new, fs::Permissions::from_mode(0o500)).unwrap();
    write::save(&new.join("b.zip"), &contents).unwrap();
    fs::set_permissions(&new, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(read::restore(&new.join("b.zip"), &new).is_ok());
}

#[test]
fn covers_and_lyrics_come_with_the_songs() {
    let f = Fixture::new();
    let a = f.song("old/x/a.mp3", "a");
    let b = f.song("disk/1/b.mp3", "b");
    let c = f.song("disk/2/1/c.mp3", "c");
    f.song("old/x/Cover.JPG", "x");
    f.song("old/x/a.lrc", "words");
    f.song("old/x/other.lrc", "of no song");
    f.song("old/x/notes.txt", "private");
    f.song("old/y/cover.jpg", "no songs here");
    f.song("disk/1/cover.jpg", "one");
    f.song("disk/2/1/cover.jpg", "three");
    let contents = f.contents(&[&a], &[&a, &b, &c], true);
    assert_eq!(f.save(&contents), 0);
    let names = f.names();
    let music: Vec<_> = names.iter().filter(|n| n.starts_with(MUSIC)).collect();
    assert_eq!(music.len(), 7, "{music:?}");

    for dir in ["old", "disk"] {
        fs::remove_dir_all(f.path(dir)).unwrap();
    }
    // Another cover is in the way, so that folder gets another name.
    f.song("new/Other folders/1/cover.jpg", "mine!!");
    let restored = f.restore();
    assert_eq!(
        (restored.copied, restored.extras, restored.failed),
        (3, 4, 0)
    );
    let tracks = &restored.playlists[0].1;
    let cover =
        |track: &PathBuf, name: &str| fs::read_to_string(track.with_file_name(name)).unwrap();
    assert_eq!(cover(&tracks[0], "Cover.JPG"), "x");
    assert_eq!(cover(&tracks[0], "a.lrc"), "words");
    assert_eq!(cover(&tracks[1], "cover.jpg"), "one");
    assert_eq!(cover(&tracks[2], "cover.jpg"), "three");
    let mine = fs::read(f.path("new/Other folders/1/cover.jpg")).unwrap();
    assert_eq!(mine, b"mine!!");

    // A lost cover comes back, though the song is there.
    fs::remove_file(tracks[0].with_file_name("Cover.JPG")).unwrap();
    let again = f.restore();
    assert_eq!((again.copied, again.extras, again.failed), (0, 1, 0));
    assert_eq!(again.playlists, restored.playlists);
}

#[test]
fn covers_without_songs_are_not_copied() {
    let f = Fixture::new();
    f.craft(&[
        ("Music/x/cover.jpg", b"x"),
        ("Music/../cover.jpg", b"x"),
        ("Music/y/a.mp3", b"x"),
        ("Music/y/picture.jpg", b"x"),
    ]);
    let restored = f.restore();
    assert_eq!(
        (restored.copied, restored.extras, restored.failed),
        (1, 0, 1)
    );
    assert_eq!(fs::read_dir(f.path("new")).unwrap().count(), 1);
    assert_eq!(fs::read_dir(f.path("new/y")).unwrap().count(), 1);
    assert!(!f.path("cover.jpg").exists());
}
