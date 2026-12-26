// SPDX-License-Identifier: GPL-3.0-only

//! Finding the files that an imported playlist names.

use super::parse::{Entry, Location};
use crate::model::TrackId;
use std::cell::OnceCell;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// The library, arranged for looking up files.
pub struct Files {
    ids: Vec<TrackId>,
    by_path: HashMap<PathBuf, usize>,
    /// By the path without symbolic links. Only read from the disk if it is needed.
    by_real_path: OnceCell<HashMap<PathBuf, usize>>,
    /// By the name of the file, in lower case.
    by_name: HashMap<String, Vec<usize>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Resolved {
    /// In the library.
    Found(PathBuf),
    /// Not in the library, but this is where it belongs.
    Missing(PathBuf),
    /// Not in the library, and there can be no such path on this computer.
    Lost,
    /// Not a file.
    Stream,
}

impl Files {
    pub fn new(mut ids: Vec<TrackId>) -> Self {
        ids.sort_unstable();
        let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, id) in ids.iter().enumerate() {
            by_name.entry(lower(id.file_name())).or_default().push(i);
        }
        Self {
            by_path: (0..)
                .zip(&ids)
                .map(|(i, id)| (id.to_path_buf(), i))
                .collect(),
            by_real_path: OnceCell::new(),
            by_name,
            ids,
        }
    }

    /// `dir` is the directory of the playlist, if that is known.
    pub fn resolve(&self, entry: &Entry, dir: Option<&Path>) -> Resolved {
        let Entry::File { meanings, doubtful } = entry else {
            return Resolved::Stream;
        };
        let found = |i: usize| Resolved::Found(self.ids[i].to_path_buf());
        let here: Vec<PathBuf> = meanings
            .iter()
            .filter_map(|location| absolute(location, dir))
            .collect();

        if let Some(i) = here.iter().find_map(|path| self.by_path.get(&clean(path))) {
            return found(*i);
        }
        let real: Vec<PathBuf> = here
            .iter()
            .filter_map(|path| fs::canonicalize(path).ok())
            .filter(|path| path.is_file())
            .collect();
        if let Some(i) = real.iter().find_map(|path| self.by_real_path().get(path)) {
            return found(*i);
        }
        // The file is here, but is not in the music folder. Nothing else is meant by it.
        if let Some(path) = real.into_iter().next() {
            return Resolved::Missing(path);
        }
        if let Some(i) = meanings.iter().find_map(|m| self.similar(m, dir)) {
            return found(i);
        }
        if *doubtful {
            return Resolved::Stream;
        }
        match here.first() {
            Some(path) => Resolved::Missing(clean(path)),
            None => Resolved::Lost,
        }
    }

    fn by_real_path(&self) -> &HashMap<PathBuf, usize> {
        self.by_real_path.get_or_init(|| {
            let real = |id: &TrackId| fs::canonicalize(id).ok();
            (0..)
                .zip(&self.ids)
                .filter_map(|(i, id)| Some((real(id)?, i)))
                .collect()
        })
    }

    /// The track whose path has the most in common with this one, counted from the end.
    ///
    /// A file name says little by itself: many albums have a `01.mp3`. So the directory has to
    /// be the same as well, unless the playlist gave none. Two equally good matches are none.
    fn similar(&self, location: &Location, dir: Option<&Path>) -> Option<usize> {
        let given = names(&clean(&location.path)).len();
        let required = if location.path.is_absolute() || location.foreign {
            2
        } else {
            given.min(2)
        };
        let path = absolute(location, dir).unwrap_or_else(|| location.path.clone());
        let wanted = names(&clean(&path));
        let candidates = self.by_name.get(wanted.last()?)?;
        let mut best = (0, None);
        for &i in candidates {
            let have = names(&self.ids[i]);
            let pairs = wanted.iter().rev().zip(have.iter().rev());
            let common = pairs.take_while(|(a, b)| a == b).count();
            if common > best.0 {
                best = (common, Some(i));
            } else if common == best.0 {
                best.1 = None;
            }
        }
        if best.0 >= required { best.1 } else { None }
    }
}

/// The names in a path, in lower case, because Windows does not tell the cases apart.
fn names(path: &Path) -> Vec<String> {
    path.components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(lower(Some(name))),
            _ => None,
        })
        .collect()
}

fn lower(name: Option<&OsStr>) -> String {
    name.unwrap_or_default().to_string_lossy().to_lowercase()
}

/// Where the file would be on this computer.
fn absolute(location: &Location, dir: Option<&Path>) -> Option<PathBuf> {
    if location.foreign {
        None
    } else if location.path.is_absolute() {
        Some(location.path.clone())
    } else {
        Some(dir?.join(&location.path))
    }
}

/// Removes `.` and `..` without looking at the disk.
fn clean(path: &Path) -> PathBuf {
    let mut clean = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => (),
            Component::ParentDir => _ = clean.pop(),
            part => clean.push(part),
        }
    }
    clean
}
