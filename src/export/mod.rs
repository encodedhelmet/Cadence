// SPDX-License-Identifier: GPL-3.0-only

//! Saving a playlist as a file for other players.

mod formats;

pub use formats::{Entry, Format, entries, percent_encode, write};

use crate::fl;
use anyhow::Context;
use cosmic::dialog::ashpd;
use cosmic::dialog::ashpd::desktop::ResponseError;
use cosmic::dialog::ashpd::documents::{DocumentID, Documents};
use cosmic::dialog::file_chooser::{self, FileFilter};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Component, Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU32, Ordering};

/// File names have at most 255 bytes. This leaves room for the extension, and for what the
/// document portal adds to the names of temporary files.
const MAX_NAME: usize = 200;

/// What the user chooses before the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    pub format: Format,
    pub relative: bool,
}

impl Default for Options {
    /// Relative paths work wherever absolute ones do, and also after the folder was moved.
    fn default() -> Self {
        Self {
            format: Format::default(),
            relative: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exported {
    /// Name of the file, without its directory.
    pub file: String,
    /// Relative paths were asked for, but the file's directory is unknown.
    pub absolute_instead: bool,
}

/// Asks where to save the playlist, and saves it. Returns `None` if the user cancelled.
pub async fn export(
    name: String,
    entries: Vec<Entry>,
    options: Options,
    music_dir: PathBuf,
) -> anyhow::Result<Option<Exported>> {
    let Some((path, format)) = choose(&name, options.format, &music_dir).await? else {
        return Ok(None);
    };
    let dir = if options.relative {
        real_path(&path).await.and_then(|path| {
            let dir = path.parent()?;
            Some(dir.to_owned())
        })
    } else {
        None
    };
    let exported = Exported {
        file: file_name(&path),
        absolute_instead: options.relative && dir.is_none(),
    };
    tokio::task::spawn_blocking(move || {
        let mut entries = entries;
        if let Some(dir) = dir {
            make_relative(&mut entries, &dir);
        }
        write_file(&path, &write(format, &name, &entries))
    })
    .await??;
    Ok(Some(exported))
}

/// Runs the portal's save dialog.
///
/// The format is settled before that, because not every portal reports which filter was chosen,
/// and those that do leave the extension alone.
async fn choose(
    name: &str,
    format: Format,
    music_dir: &Path,
) -> anyhow::Result<Option<(PathBuf, Format)>> {
    let mut suggestion = suggested_name(name, format);
    loop {
        let filter = FileFilter::new(&fl!("format-files", format = format.name()))
            .glob(&format!("*.{}", format.extension()));
        let mut dialog = file_chooser::save::Dialog::new()
            .title(fl!("export-playlist"))
            .accept_label(fl!("save"))
            .file_name(suggestion)
            .filter(filter);
        if music_dir.is_dir() {
            dialog = dialog.directory(music_dir.to_owned());
        }
        let response = match dialog.save_file().await {
            Ok(response) => response,
            Err(why) if is_cancelled(&why) => return Ok(None),
            Err(why) => return Err(why).context(fl!("no-file-dialog")),
        };
        let path = response
            .url()
            .and_then(|url| url.to_file_path().ok())
            .context("the portal returned no local file")?;
        match settle(path, format) {
            Settled::Write(path, format) => return Ok(Some((path, format))),
            Settled::AskAgain(name) => suggestion = name,
        }
    }
}

pub fn is_cancelled(why: &file_chooser::Error) -> bool {
    use file_chooser::Error::{Cancelled, Open, Response, Save};
    match why {
        Cancelled => true,
        Open(why) | Response(why) | Save(why) => {
            matches!(why, ashpd::Error::Response(ResponseError::Cancelled))
        }
        _ => false,
    }
}

#[derive(Debug, PartialEq)]
enum Settled {
    Write(PathBuf, Format),
    /// Ask again, suggesting this name.
    AskAgain(String),
}

/// Makes the extension and the format agree.
fn settle(path: PathBuf, format: Format) -> Settled {
    // Typing the extension of another format is as good as choosing that.
    if let Some(format) = Format::of(&path) {
        return Settled::Write(path, format);
    }
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".");
    name.push(format.extension());
    let corrected = path.with_file_name(&name);
    // The document portal gives access to the chosen name only, and the user has not agreed to
    // replace any other file.
    if document(&path).is_some() || fs::symlink_metadata(&corrected).is_ok() {
        Settled::AskAgain(name.to_string_lossy().into_owned())
    } else {
        Settled::Write(corrected, format)
    }
}

/// A file name for a playlist, which any file system accepts.
fn suggested_name(playlist: &str, format: Format) -> String {
    let safe = |c: char| {
        if c.is_control() || r#"/\:*?"<>|"#.contains(c) {
            '_'
        } else {
            c
        }
    };
    let name: String = playlist.chars().map(safe).collect();
    // A dot at the start would hide the file.
    let name = name.trim().trim_start_matches('.').trim_start();
    let name = &name[..name.floor_char_boundary(MAX_NAME)];
    let extension = format.extension();
    if name.is_empty() {
        format!("{}.{extension}", fl!("playlist"))
    } else {
        format!("{name}.{extension}")
    }
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// The ID of a file in the document portal, which lends single files to sandboxed apps. They are
/// at `/run/user/1000/doc/ID/name`, whatever directory they are in.
fn document(path: &Path) -> Option<&str> {
    let parts: Vec<&str> = path
        .components()
        .map(|part| match part {
            Component::Normal(name) => name.to_str().unwrap_or_default(),
            _ => "/",
        })
        .collect();
    match parts[..] {
        ["/", "run", "user", _, "doc", id, _] | ["/", "run", "flatpak", "doc", id, _] => Some(id),
        _ => None,
    }
}

/// Where a chosen file is outside the sandbox. `None` if the document portal does not tell, which
/// versions before 1.19 cannot.
pub async fn real_path(path: &Path) -> Option<PathBuf> {
    let Some(id) = document(path) else {
        return Some(path.to_owned());
    };
    let id = DocumentID::from(id);
    let lookup = async { Documents::new().await?.host_paths(&[id]).await };
    match lookup.await {
        Ok(paths) => paths.into_values().next().map(|p| p.as_ref().to_owned()),
        Err(why) => {
            tracing::warn!(%why, "the directory of the chosen file is unknown");
            None
        }
    }
}

/// Points the entries to their files from `dir`.
pub fn make_relative(entries: &mut [Entry], dir: &Path) {
    let dir = resolve(dir);
    let mut resolved = HashMap::new();
    for entry in entries {
        entry.relative = relative(&entry.track.id, &dir, &mut resolved);
    }
}

/// The way from `dir`, which has no symbolic links in it, to a file.
///
/// `..` leads out of the directory that a link points to, not back to where the link is. So this
/// looks for the nearest directory above the file that really contains `dir`, and from there on
/// follows the path as it is known, which may lead through links.
fn relative(file: &Path, dir: &Path, resolved: &mut HashMap<PathBuf, PathBuf>) -> Option<PathBuf> {
    file.ancestors().skip(1).find_map(|ancestor| {
        let real = resolved
            .entry(ancestor.to_owned())
            .or_insert_with(|| resolve(ancestor));
        let depth = dir.strip_prefix(real).ok()?.components().count();
        let mut way: PathBuf = std::iter::repeat_n("..", depth).collect();
        way.push(file.strip_prefix(ancestor).ok()?);
        Some(way)
    })
}

/// Resolves symbolic links as far as the path exists. Not all of it does within a sandbox.
fn resolve(path: &Path) -> PathBuf {
    if let Ok(real) = fs::canonicalize(path) {
        return real;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => resolve(parent).join(name),
        _ => path.to_owned(),
    }
}

/// Replaces the file as a whole where that is possible, or else writes into it.
fn write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);

    // Write through a symbolic link instead of replacing it.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let temporary = target.with_file_name(format!(".cadence-{}-{n}.tmp", process::id()));
    let mut file = match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
    {
        Ok(file) => file,
        // Opening the target would empty it, to no avail.
        Err(why)
            if matches!(
                why.kind(),
                ErrorKind::StorageFull | ErrorKind::QuotaExceeded
            ) =>
        {
            return Err(why);
        }
        // The directory may be off limits even though the file is not.
        Err(_) => return fs::write(&target, bytes),
    };
    if let Err(why) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        _ = fs::remove_file(&temporary);
        return Err(why);
    }
    if let Ok(old) = fs::metadata(&target) {
        _ = file.set_permissions(old.permissions());
    }
    fs::rename(&temporary, &target).or_else(|_| {
        _ = fs::remove_file(&temporary);
        fs::write(&target, bytes)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn suggested_names_are_safe() {
        let name = |playlist: &str| suggested_name(playlist, Format::Pls);
        assert_eq!(name("Mix"), "Mix.pls");
        assert_eq!(name("Été, vol. 2"), "Été, vol. 2.pls");
        assert_eq!(name("AC/DC: \"Live\"\n"), "AC_DC_ _Live__.pls");
        assert_eq!(name(".. /x"), "_x.pls");
        let long = name(&"é".repeat(300));
        assert_eq!(long, format!("{}.pls", "é".repeat(100)));
        assert!(name("...").ends_with(".pls") && !name("...").starts_with('.'));
    }

    #[test]
    fn extension_and_format_agree() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        let settle = |name: &str| settle(path(name), Format::M3u8);
        let write = |name: &str, format| Settled::Write(path(name), format);
        assert_eq!(settle("a.m3u8"), write("a.m3u8", Format::M3u8));
        assert_eq!(settle("a.M3U8"), write("a.M3U8", Format::M3u8));
        assert_eq!(settle("a.xspf"), write("a.xspf", Format::Xspf));
        assert_eq!(settle("Vol. 2"), write("Vol. 2.m3u8", Format::M3u8));
        // Never replace a file that the user was not asked about.
        fs::write(path("b.m3u8"), "").unwrap();
        assert_eq!(settle("b"), Settled::AskAgain("b.m3u8".into()));
        // No other name is accessible through the document portal.
        let lent = PathBuf::from("/run/user/1000/doc/1f2e/a.txt");
        assert_eq!(
            super::settle(lent, Format::Wpl),
            Settled::AskAgain("a.txt.wpl".into())
        );
    }

    #[test]
    fn documents_are_recognised() {
        let id = |path| document(Path::new(path)).map(str::to_owned);
        assert_eq!(id("/run/user/1000/doc/1f2e/a.pls"), Some("1f2e".into()));
        assert_eq!(id("/run/flatpak/doc/1f2e/a.pls"), Some("1f2e".into()));
        assert_eq!(id("/home/me/doc/1f2e/a.pls"), None);
        assert_eq!(id("/run/user/1000/gvfs/share/a.pls"), None);
    }

    #[test]
    fn relative_paths_lead_to_the_file() {
        let root = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(root.path()).unwrap();
        for dir in ["music/a", "lists", "disk/b/deep"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        for file in ["music/a/1", "disk/b/2"] {
            fs::write(root.join(file), "").unwrap();
        }
        symlink(root.join("disk/b"), root.join("music/b")).unwrap();
        symlink(&root, root.join("home")).unwrap();
        let way = |file: &str, dir: &str| {
            let (file, dir) = (root.join(file), root.join(dir));
            let way = relative(&file, &resolve(&dir), &mut HashMap::new()).unwrap();
            if file.exists() && dir.exists() {
                let found = fs::canonicalize(dir.join(&way)).unwrap();
                assert_eq!(found, fs::canonicalize(&file).unwrap());
            }
            way.to_string_lossy().into_owned()
        };
        assert_eq!(way("music/a/1", "music"), "a/1");
        assert_eq!(way("music/a/1", "music/a"), "1");
        assert_eq!(way("music/a/1", "lists"), "../music/a/1");
        // A link below the playlist is followed by its name.
        assert_eq!(way("music/b/2", "music"), "b/2");
        // A link above it is not in the way.
        assert_eq!(way("music/a/1", "home/music"), "a/1");
        assert_eq!(way("home/music/a/1", "lists"), "../music/a/1");
        // From inside a linked directory, `..` is not where the link is.
        assert_eq!(way("music/a/1", "music/b/deep"), "../../../music/a/1");
        // Neither has to exist.
        assert_eq!(way("music/gone/3", "music"), "gone/3");
        assert_eq!(way("music/a/1", "gone"), "../music/a/1");
    }

    #[test]
    fn files_are_replaced_as_a_whole() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.pls");
        write_file(&path, b"one").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        let link = dir.path().join("link.pls");
        symlink(&path, &link).unwrap();
        write_file(&link, b"two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o640
        );
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
        assert!(write_file(&dir.path().join("gone/a.pls"), b"").is_err());
    }

    #[test]
    fn cancelling_is_told_from_failing() {
        use file_chooser::Error;
        let response = |why| Error::Save(ashpd::Error::Response(why));
        assert!(is_cancelled(&response(ResponseError::Cancelled)));
        assert!(!is_cancelled(&response(ResponseError::Other)));
        assert!(!is_cancelled(&Error::Save(ashpd::Error::NoResponse)));
    }
}
