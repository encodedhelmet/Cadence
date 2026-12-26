// SPDX-License-Identifier: GPL-3.0-only

//! What the online service answered earlier, with one file for each track.

use super::online::Query;
use super::{Lyrics, Source, lrc, lyricsfile};
use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// When to ask again if there were no lyrics.
const RETRY_NONE: Duration = DAY.saturating_mul(7);
/// When to ask again if there were lyrics without times for words.
const RETRY_BETTER: Duration = DAY.saturating_mul(30);
const MAX_SIZE: u64 = 8 * 1024 * 1024;

/// Lyrics as the service has them, so that a better parser gets more out of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Content {
    /// The name of the service.
    pub service: String,
    pub format: Format,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    /// With times for words.
    Lyricsfile,
    /// Also plain text.
    Lrc,
}

impl Content {
    pub fn parse(&self, duration: Option<Duration>) -> Option<Lyrics> {
        let lines = match self.format {
            Format::Lyricsfile => lyricsfile::parse(&self.text, duration)?,
            Format::Lrc => lrc::parse(&self.text, duration),
        };
        (!lines.is_empty()).then(|| Lyrics {
            source: Source::Online(self.service.clone()),
            lines,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    query: Query,
    /// Seconds since 1970.
    checked: u64,
    /// `None` if the service had no lyrics.
    pub content: Option<Content>,
}

impl Saved {
    pub fn new(query: &Query, content: Option<Content>, now: SystemTime) -> Self {
        Self {
            query: query.clone(),
            checked: seconds(now),
            content,
        }
    }

    pub fn lyrics(&self, duration: Option<Duration>) -> Option<Lyrics> {
        self.content.as_ref()?.parse(duration)
    }

    /// Whether there is no point in asking again yet.
    pub fn is_fresh(&self, now: SystemTime) -> bool {
        let lifetime = match &self.content {
            Some(content) if content.format == Format::Lyricsfile => return true,
            Some(_) => RETRY_BETTER,
            None => RETRY_NONE,
        };
        // The clock may have been wrong, and ahead.
        let age = seconds(now).checked_sub(self.checked);
        age.is_some_and(|age| age < lifetime.as_secs())
    }

    /// Replaces the file as a whole, so that a crash leaves either the old or the new one.
    pub fn write(&self, dir: &Path) -> anyhow::Result<()> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let json = serde_json::to_vec(self)?;
        fs::create_dir_all(dir)?;
        let target = path(dir, &self.query);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let temporary = dir.join(format!(".{}-{count}.tmp", process::id()));
        let written = File::create(&temporary)
            .and_then(|mut file| {
                file.write_all(&json)?;
                file.sync_all()
            })
            .and_then(|()| fs::rename(&temporary, &target));
        if written.is_err() {
            _ = fs::remove_file(&temporary);
        }
        written.with_context(|| format!("writing {}", target.display()))
    }
}

pub fn read(dir: &Path, query: &Query) -> Option<Saved> {
    let path = path(dir, query);
    let mut bytes = Vec::new();
    match File::open(&path).and_then(|file| file.take(MAX_SIZE).read_to_end(&mut bytes)) {
        Ok(_) => (),
        Err(why) if why.kind() == ErrorKind::NotFound => return None,
        Err(why) => {
            tracing::warn!(?path, %why, "unreadable lyrics");
            return None;
        }
    }
    let saved: Saved = serde_json::from_slice(&bytes)
        .inspect_err(|why| tracing::warn!(?path, %why, "damaged lyrics"))
        .ok()?;
    // Two tracks may share a file name, if hardly ever.
    (saved.query == *query).then_some(saved)
}

fn path(dir: &Path, query: &Query) -> PathBuf {
    dir.join(format!("{:016x}.json", query.hash()))
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(title: &str) -> Query {
        Query {
            title: title.into(),
            artist: "Artist".into(),
            album: None,
            duration: Some(100),
        }
    }

    fn content(format: Format) -> Option<Content> {
        Some(Content {
            service: "Service".into(),
            format,
            text: "[00:01]a".into(),
        })
    }

    #[test]
    fn saves_and_reads() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().join("new/lyrics");
        let now = SystemTime::now();
        assert_eq!(read(&dir, &query("a")), None);
        let some = Saved::new(&query("a"), content(Format::Lrc), now);
        some.write(&dir).unwrap();
        let none = Saved::new(&query("b"), None, now);
        none.write(&dir).unwrap();
        assert_eq!(read(&dir, &query("a")).as_ref(), Some(&some));
        assert_eq!(read(&dir, &query("b")).as_ref(), Some(&none));
        assert_eq!(read(&dir, &query("c")), None);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2, "no other files");
        assert_eq!(
            some.lyrics(None).unwrap().source,
            Source::Online("Service".into())
        );

        // Files that are damaged, or of another track, do not count.
        fs::copy(path(&dir, &query("a")), path(&dir, &query("c"))).unwrap();
        assert_eq!(read(&dir, &query("c")), None);
        fs::write(path(&dir, &query("a")), "{").unwrap();
        assert_eq!(read(&dir, &query("a")), None);
        some.write(&dir).unwrap();
        assert_eq!(read(&dir, &query("a")), Some(some));
    }

    #[test]
    fn asks_again_after_a_while() {
        let now = UNIX_EPOCH + DAY * 1000;
        let fresh = |content, age: u32| {
            let saved = Saved::new(&query("a"), content, now - DAY * age);
            saved.is_fresh(now)
        };
        assert!(fresh(None, 0) && fresh(None, 6) && !fresh(None, 7));
        let lines = || content(Format::Lrc);
        assert!(fresh(lines(), 29) && !fresh(lines(), 30));
        assert!(fresh(content(Format::Lyricsfile), 900));
        assert!(!Saved::new(&query("a"), None, now + DAY).is_fresh(now));
    }
}
