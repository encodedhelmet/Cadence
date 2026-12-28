// SPDX-License-Identifier: GPL-3.0-only

//! Making playlists from the files of other players.

pub mod parse;
mod resolve;

use crate::export::{Format, is_cancelled, real_path};
use crate::fl;
use crate::model::TrackId;
use anyhow::Context;
use cosmic::dialog::file_chooser::{self, FileFilter};
use resolve::{Files, Resolved};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// Far larger than any playlist, and small enough to read and parse at once.
const MAX_SIZE: u64 = 16 * 1024 * 1024;
const MAX_TITLE: usize = 200;

/// A playlist file that was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    pub name: String,
    /// Includes files that are not in the library, as long as their path makes sense here.
    pub tracks: Vec<PathBuf>,
    /// How many of them are in the library.
    pub found: usize,
    /// How many files are not in the library, whether or not they are among the tracks.
    pub missing: usize,
    /// How many entries are not files.
    pub streams: usize,
}

/// The name of a chosen file, and what became of it. The error is a message for the user.
pub type Outcome = (String, Result<Imported, String>);

/// Asks for playlist files and reads them. Returns nothing if the user cancelled.
pub async fn import(library: Vec<TrackId>) -> anyhow::Result<Vec<Outcome>> {
    let mut chosen = Vec::new();
    for path in choose().await? {
        // The document portal lends the playlist alone, without the files beside it. Knowing
        // where it is still helps, as the library has the paths of those.
        let dir = real_path(&path).await;
        let dir = dir.and_then(|path| path.parent().map(Path::to_owned));
        chosen.push((path, dir));
    }
    if chosen.is_empty() {
        return Ok(Vec::new());
    }
    let read_all = move || {
        let files = Files::new(library);
        let read = |(path, dir): (PathBuf, Option<PathBuf>)| {
            let name = path.file_name().unwrap_or_default();
            let name = name.to_string_lossy().into_owned();
            (name, read(&path, dir.as_deref(), &files))
        };
        chosen.into_iter().map(read).collect()
    };
    Ok(tokio::task::spawn_blocking(read_all).await?)
}

/// Runs the portal's open dialog.
async fn choose() -> anyhow::Result<Vec<PathBuf>> {
    let mut playlists = FileFilter::new(&fl!("playlists"));
    for format in Format::ALL {
        // Portals differ in whether these mind the case.
        let extension = format.extension();
        playlists = playlists
            .glob(&format!("*.{extension}"))
            .glob(&format!("*.{}", extension.to_uppercase()));
    }
    let dialog = file_chooser::open::Dialog::new()
        .title(fl!("import-playlists"))
        .accept_label(fl!("import"))
        .filter(playlists)
        .filter(FileFilter::new(&fl!("all-files")).glob("*"));
    match dialog.open_files().await {
        Ok(response) => {
            let urls = response.urls().iter();
            urls.map(|url| url.to_file_path().ok())
                .collect::<Option<_>>()
                .context("the portal returned something that is no local file")
        }
        Err(why) if is_cancelled(&why) => Ok(Vec::new()),
        Err(why) => Err(why).context(fl!("no-file-dialog")),
    }
}

fn read(path: &Path, dir: Option<&Path>, files: &Files) -> Result<Imported, String> {
    let bytes = match read_file(path) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Err(fl!("import-too-large")),
        Err(why) => {
            tracing::error!(?path, %why, "reading a playlist");
            return Err(why.to_string());
        }
    };
    let Some(parsed) = parse::parse(path, &bytes) else {
        return Err(fl!("import-unrecognised"));
    };

    let mut imported = Imported {
        name: name(parsed.title.as_deref(), path),
        tracks: Vec::new(),
        found: 0,
        missing: 0,
        streams: 0,
    };
    for entry in &parsed.entries {
        match files.resolve(entry, dir) {
            Resolved::Found(path) => {
                imported.found += 1;
                imported.tracks.push(path);
            }
            // Shown as unavailable until the file turns up.
            Resolved::Missing(path) => {
                imported.missing += 1;
                imported.tracks.push(path);
            }
            Resolved::Lost => imported.missing += 1,
            Resolved::Stream => imported.streams += 1,
        }
    }
    if imported.tracks.is_empty() {
        return Err(if imported.missing > 0 {
            fl!("import-nothing-found")
        } else {
            fl!("import-no-tracks")
        });
    }
    Ok(imported)
}

/// Returns `None` if the file is too large.
fn read_file(path: &Path) -> io::Result<Option<Vec<u8>>> {
    // Opening a pipe would wait for someone to write to it.
    if !path.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_SIZE + 1)
        .read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 <= MAX_SIZE).then_some(bytes))
}

/// A name fit for display, or `None` if nothing is left of it.
pub fn one_line(text: &str) -> Option<String> {
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_TITLE)
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The title of the playlist, or else the name of its file.
fn name(title: Option<&str>, path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    title
        .and_then(one_line)
        .or_else(|| one_line(&stem))
        .unwrap_or_else(|| fl!("playlist"))
}

#[cfg(test)]
mod tests;
