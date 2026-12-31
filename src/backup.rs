// SPDX-License-Identifier: GPL-3.0-only

//! Saving the settings and playlists in a file, and bringing them back.

use crate::config::Config;
use crate::export::{file_name, is_cancelled, write_file};
use crate::fl;
use crate::import::one_line;
use crate::model::Playlist;
use crate::places::{Places, PortablePath};
use anyhow::{Context, anyhow, bail};
use cosmic::dialog::file_chooser::{self, FileFilter};
use gstreamer::glib;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};

const VERSION: u32 = 1;
/// Enough for hundreds of thousands of entries in playlists.
const MAX_SIZE: u64 = 64 * 1024 * 1024;

/// What was in a backup.
#[derive(Debug, Clone, PartialEq)]
pub struct Restored {
    pub config: Config,
    /// Names and tracks. The paths are those on this computer.
    pub playlists: Vec<(String, Vec<PathBuf>)>,
}

#[derive(Serialize, Deserialize)]
struct Document {
    version: u32,
    settings: Config,
    playlists: Vec<Record>,
}

/// Read first, as the rest may look different in another version.
#[derive(Deserialize)]
struct Header {
    version: u32,
}

#[derive(Serialize, Deserialize)]
struct Record {
    name: String,
    tracks: Vec<PortablePath>,
}

/// Asks where to save a backup, and saves it. Returns the name of the file, or `None` if the user
/// cancelled.
pub async fn export(config: Config, playlists: Vec<Playlist>) -> anyhow::Result<Option<String>> {
    let date = glib::DateTime::now_local().and_then(|now| now.format("%Y-%m-%d"));
    let date = date.map(String::from).unwrap_or_default();
    let name = fl!("backup-file", date = date);
    let dialog = file_chooser::save::Dialog::new()
        .title(fl!("backup-export"))
        .accept_label(fl!("save"))
        .file_name(format!("{}.json", name.trim()))
        .filter(filter());
    let response = match dialog.save_file().await {
        Ok(response) => response,
        Err(why) if is_cancelled(&why) => return Ok(None),
        Err(why) => return Err(why).context(fl!("no-file-dialog")),
    };
    let path = response
        .url()
        .and_then(|url| url.to_file_path().ok())
        .context("the portal returned no local file")?;
    let file = file_name(&path);
    tokio::task::spawn_blocking(move || save(&path, config, &playlists, &Places::of_user()))
        .await??;
    Ok(Some(file))
}

/// Asks for a backup, and reads it. Returns `None` if the user cancelled.
pub async fn import() -> anyhow::Result<Option<Restored>> {
    let dialog = file_chooser::open::Dialog::new()
        .title(fl!("backup-import"))
        .accept_label(fl!("import"))
        .filter(filter())
        .filter(FileFilter::new(&fl!("all-files")).glob("*"));
    let response = match dialog.open_file().await {
        Ok(response) => response,
        Err(why) if is_cancelled(&why) => return Ok(None),
        Err(why) => return Err(why).context(fl!("no-file-dialog")),
    };
    let path = response.url().to_file_path().ok();
    let path = path.context("the portal returned something that is no local file")?;
    let restored = tokio::task::spawn_blocking(move || read(&path, &Places::of_user())).await??;
    Ok(Some(restored))
}

fn filter() -> FileFilter {
    FileFilter::new(&fl!("backup-files"))
        .glob("*.json")
        .glob("*.JSON")
}

fn save(
    path: &Path,
    config: Config,
    playlists: &[Playlist],
    places: &Places,
) -> anyhow::Result<()> {
    let playlists = playlists.iter().map(|playlist| Record {
        name: playlist.name.clone(),
        tracks: playlist.tracks.iter().map(|t| places.store(t)).collect(),
    });
    let document = Document {
        version: VERSION,
        settings: config,
        playlists: playlists.collect(),
    };
    write_file(path, &serde_json::to_vec_pretty(&document)?)?;
    Ok(())
}

/// The file may come from anywhere, so nothing in it is trusted.
fn read(path: &Path, places: &Places) -> anyhow::Result<Restored> {
    // Opening a pipe would wait for someone to write to it.
    if !path.metadata()?.is_file() {
        return Err(io::Error::from(ErrorKind::InvalidInput).into());
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_SIZE + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_SIZE {
        bail!(fl!("import-too-large"));
    }
    let not_a_backup = |why| anyhow!("{why}").context(fl!("backup-unrecognised"));
    let Header { version } =
        serde_json::from_slice(&bytes).map_err(|why: serde_json::Error| not_a_backup(why))?;
    if version > VERSION {
        bail!(fl!("backup-newer"));
    }
    let document: Document = serde_json::from_slice(&bytes).map_err(not_a_backup)?;
    let playlists = document.playlists.into_iter().map(|record| {
        let tracks = record.tracks.into_iter();
        let tracks = tracks.filter_map(|track| places.resolve(track));
        let tracks = tracks.filter(|path| path.is_absolute());
        let name = one_line(&record.name).unwrap_or_else(|| fl!("playlist"));
        (name, tracks.collect())
    });
    Ok(Restored {
        config: document.settings,
        playlists: playlists.collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn places(home: &str) -> Places {
        Places {
            music: Path::new(home).join("Music"),
            home: Some(home.into()),
        }
    }

    #[test]
    fn everything_comes_back_on_another_computer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b.json");
        let config = Config {
            volume_limit: 45,
            ..Config::default()
        };
        let playlist = |name: &str, tracks: &[&str]| Playlist {
            id: 7,
            name: name.into(),
            tracks: tracks.iter().map(PathBuf::from).collect(),
        };
        let playlists = [
            playlist(
                "Mix",
                &["/home/a/Music/x/1.mp3", "/disk/2.mp3", "/home/a/3.mp3"],
            ),
            playlist("Empty", &[]),
        ];
        save(&path, config.clone(), &playlists, &places("/home/a")).unwrap();
        let restored = read(&path, &places("/home/b")).unwrap();
        assert_eq!(restored.config, config);
        let tracks = ["/home/b/Music/x/1.mp3", "/disk/2.mp3", "/home/b/3.mp3"];
        let expected = [
            ("Mix".to_owned(), tracks.map(PathBuf::from).to_vec()),
            ("Empty".to_owned(), Vec::new()),
        ];
        assert_eq!(restored.playlists, expected);
    }

    #[test]
    fn other_files_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b.json");
        for content in [
            "",
            "[]",
            "no JSON",
            // The file that Cadence keeps the playlists in.
            r#"{"version":1,"playlists":[]}"#,
            r#"{"version":99,"settings":{},"playlists":[]}"#,
        ] {
            fs::write(&path, content).unwrap();
            assert!(read(&path, &places("/home/a")).is_err(), "{content}");
        }
        assert!(read(dir.path(), &places("/home/a")).is_err());
        let large = File::create(&path).unwrap();
        large.set_len(MAX_SIZE + 1).unwrap();
        assert!(read(&path, &places("/home/a")).is_err());
    }

    #[test]
    fn odd_content_is_made_fit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b.json");
        let content = r#"{"version":1,"settings":{},"playlists":[
            {"name":"a\nb","tracks":["relative.mp3","/a.mp3"]},{"name":" ","tracks":[]}]}"#;
        fs::write(&path, content).unwrap();
        let restored = read(&path, &places("/home/a")).unwrap();
        assert_eq!(restored.config, Config::default());
        assert_eq!(restored.playlists[0].0, "a b");
        assert_eq!(restored.playlists[0].1, [PathBuf::from("/a.mp3")]);
        assert!(!restored.playlists[1].0.is_empty());
    }
}
