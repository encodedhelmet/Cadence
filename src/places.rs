// SPDX-License-Identifier: GPL-3.0-only

//! Keeping paths so that they still lead somewhere when the home or music folder is elsewhere.

use crate::files::StoredPath;
use crate::library;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The folders that paths are kept relative to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    pub music: PathBuf,
    pub home: Option<PathBuf>,
}

/// A path in JSON: `{"music": "a.mp3"}`, `{"home": "Downloads/a.mp3"}`, or all of it.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub enum PortablePath {
    Music { music: StoredPath },
    Home { home: StoredPath },
    Absolute(StoredPath),
}

impl Places {
    /// Those of this user. The music folder is not one that was named on the command line, as
    /// that may be another the next time.
    pub fn of_user() -> Self {
        Self {
            music: library::default_dir(),
            home: dirs::home_dir(),
        }
    }

    pub fn store(&self, path: &Path) -> PortablePath {
        let home = self.home.as_deref();
        // Without a folder just for music, the home folder counts as that. Elsewhere there may be
        // one, so what is in it must not be taken for the content of this.
        if home != Some(&*self.music)
            && let Ok(way) = path.strip_prefix(&self.music)
        {
            return PortablePath::Music { music: way.into() };
        }
        match home.and_then(|home| path.strip_prefix(home).ok()) {
            Some(way) => PortablePath::Home { home: way.into() },
            None => PortablePath::Absolute(path.into()),
        }
    }

    /// Returns `None` if the path is in the home folder, and there is none.
    pub fn resolve(&self, path: PortablePath) -> Option<PathBuf> {
        Some(match path {
            PortablePath::Music { music } => self.music.join(PathBuf::from(music)),
            PortablePath::Home { home } => self.home.as_ref()?.join(PathBuf::from(home)),
            PortablePath::Absolute(path) => path.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    fn places(music: &str, home: &str) -> Places {
        Places {
            music: music.into(),
            home: Some(home.into()),
        }
    }

    /// The path in JSON, and where that leads with other folders.
    fn moved(from: &Places, to: &Places, path: &Path) -> (String, PathBuf) {
        let json = serde_json::to_string(&from.store(path)).unwrap();
        let same = from.resolve(serde_json::from_str(&json).unwrap());
        assert_eq!(same.as_deref(), Some(path), "unchanged here");
        let path = to.resolve(serde_json::from_str(&json).unwrap());
        (json, path.unwrap())
    }

    #[test]
    fn paths_follow_the_folders() {
        let old = places("/home/old/Music", "/home/old");
        let new = places("/data/Musik", "/home/new");
        for (path, json, expected) in [
            (
                "/home/old/Music/x/a.mp3",
                r#"{"music":"x/a.mp3"}"#,
                "/data/Musik/x/a.mp3",
            ),
            (
                "/home/old/Downloads/a.mp3",
                r#"{"home":"Downloads/a.mp3"}"#,
                "/home/new/Downloads/a.mp3",
            ),
            (
                "/home/old/Music 2/a.mp3",
                r#"{"home":"Music 2/a.mp3"}"#,
                "/home/new/Music 2/a.mp3",
            ),
            (
                "/run/media/old/a.mp3",
                r#""/run/media/old/a.mp3""#,
                "/run/media/old/a.mp3",
            ),
            (
                "/home/older/a.mp3",
                r#""/home/older/a.mp3""#,
                "/home/older/a.mp3",
            ),
        ] {
            let (stored, path) = moved(&old, &new, Path::new(path));
            assert_eq!(stored, json);
            assert_eq!(path, Path::new(expected));
        }
    }

    #[test]
    fn names_need_not_be_text() {
        let old = places("/home/old/Music", "/home/old");
        let new = places("/home/new/Music", "/home/new");
        let name = OsStr::from_bytes(b"m\xff.mp3");
        let (_, path) = moved(&old, &new, &old.music.join(name));
        assert_eq!(path, new.music.join(name));
    }

    #[test]
    fn the_home_folder_may_be_the_music_folder() {
        let old = places("/home/old", "/home/old");
        let new = places("/home/new/Music", "/home/new");
        let (_, path) = moved(&old, &new, Path::new("/home/old/Music/a.mp3"));
        assert_eq!(path, Path::new("/home/new/Music/a.mp3"));
    }

    #[test]
    fn there_may_be_no_home_folder() {
        let none = Places {
            home: None,
            ..places("/music", "")
        };
        assert!(matches!(
            none.store(Path::new("/home/a.mp3")),
            PortablePath::Absolute(_)
        ));
        let stored = places("/music", "/home").store(Path::new("/home/a.mp3"));
        assert_eq!(none.resolve(stored), None);
    }
}
