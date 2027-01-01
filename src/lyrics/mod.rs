// SPDX-License-Identifier: GPL-3.0-only

//! Lyrics for a track.

mod lines;
mod lrc;
mod lyricsfile;
mod online;
mod saved;

use crate::app::APP_ID;
use crate::import::parse::{decode_utf16, text};
use crate::metadata;
use crate::model::Track;
use online::Query;
use saved::Saved;
use std::fs::{self, File};
use std::io::Read;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tokio::sync::Mutex;
use tokio::task::spawn_blocking;

/// Larger files are not lyrics.
const MAX_FILE_SIZE: u64 = 1024 * 1024;
/// A pause of this length that the lyrics tell of is shown as a break.
pub const BREAK: Duration = Duration::from_secs(4);

/// Where lyrics came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// The track's tags, or a file beside it.
    Local,
    /// The name of the online service, also when they were saved from it earlier.
    Online(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lyrics {
    pub source: Source,
    /// In order of time when they are timed.
    pub lines: Vec<Line>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    /// Empty in an instrumental break.
    pub text: String,
    /// `None` when the lyrics are not timed. Ends with the next line if the source has no end for
    /// it, and at `Duration::MAX` if there is none either.
    pub time: Option<Range<Duration>>,
    /// In order; empty when the source has no times for words.
    pub words: Vec<Word>,
}

/// A word with a time from the source. Only the end of the last one in a line may be a guess.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    /// Bytes of `Line::text`.
    pub text: Range<usize>,
    pub time: Range<Duration>,
}

/// Held while asking the online service, which wants one request at a time.
static ONLINE: Mutex<()> = Mutex::const_new(());

/// Find the lyrics of a track: beside it or in its tags, then among those saved earlier, then
/// online if `online` is set. `None` if there are none.
///
/// Lyrics without times only stand in until timed ones are found further on.
pub async fn load(track: &Track, online: bool) -> Result<Option<Lyrics>, String> {
    let dir = dirs::cache_dir().map(|dir| dir.join(APP_ID).join("lyrics"));
    load_with(track, online, dir, online::get).await
}

async fn load_with(
    track: &Track,
    online: bool,
    dir: Option<PathBuf>,
    get: impl Fn(online::Request) -> Result<Option<Vec<u8>>, String> + Send + 'static,
) -> Result<Option<Lyrics>, String> {
    let failed = |why| format!("reading lyrics: {why}");
    let duration = track.duration;
    let path = track.id.clone();
    let local = spawn_blocking(move || local(&path, duration))
        .await
        .map_err(failed)?;
    if local
        .as_ref()
        .is_some_and(|local| timing(local) > Timing::None)
    {
        return Ok(local);
    }
    let Some(query) = Query::new(track) else {
        return Ok(local);
    };

    let (saved, query, dir) = spawn_blocking(move || {
        let saved = dir.as_ref().and_then(|dir| saved::read(dir, &query));
        (saved, query, dir)
    })
    .await
    .map_err(failed)?;
    let now = SystemTime::now();
    if !online || saved.as_ref().is_some_and(|saved| saved.is_fresh(now)) {
        let saved = saved.and_then(|saved| saved.lyrics(duration));
        return Ok(better(local, saved));
    }

    let guard = ONLINE.lock().await;
    let found = spawn_blocking(move || {
        // Goes on even if nobody waits for the result any more, so it keeps the others waiting.
        let _guard = guard;
        look_up(&query, dir.as_deref(), get)
    })
    .await
    .map_err(failed)?;
    match found {
        Ok(found) => Ok(better(local, found.lyrics(duration))),
        Err(why) => {
            let saved = saved.and_then(|saved| saved.lyrics(duration));
            let lyrics = better(local, saved).ok_or_else(|| why.clone())?;
            tracing::warn!(%why, "looking up better lyrics");
            Ok(Some(lyrics))
        }
    }
}

/// Asks online and saves the answer.
fn look_up(
    query: &Query,
    dir: Option<&Path>,
    get: impl Fn(online::Request) -> Result<Option<Vec<u8>>, String>,
) -> Result<Saved, String> {
    let now = SystemTime::now();
    let old = dir.and_then(|dir| saved::read(dir, query));
    // Someone else may just have asked for the same.
    if let Some(old) = &old
        && old.is_fresh(now)
    {
        return Ok(old.clone());
    }
    let content = online::find(query, get)?;
    // Lyrics that are gone online are still good.
    let content = content.or(old.and_then(|old| old.content));
    let saved = Saved::new(query, content, now);
    if let Some(dir) = dir
        && let Err(why) = saved.write(dir)
    {
        tracing::warn!(?dir, %why, "saving lyrics");
    }
    Ok(saved)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Timing {
    None,
    Lines,
    Words,
}

fn timing(lyrics: &Lyrics) -> Timing {
    if lyrics.lines.iter().any(|line| !line.words.is_empty()) {
        Timing::Words
    } else if lyrics.lines.iter().any(|line| line.time.is_some()) {
        Timing::Lines
    } else {
        Timing::None
    }
}

/// The lyrics with finer times, or else the first.
fn better(first: Option<Lyrics>, second: Option<Lyrics>) -> Option<Lyrics> {
    match (first, second) {
        (Some(first), Some(second)) if timing(&second) > timing(&first) => Some(second),
        (first, second) => first.or(second),
    }
}

/// The lyrics beside a track or in its tags.
fn local(track: &Path, duration: Option<Duration>) -> Option<Lyrics> {
    let parse = |text: &str| {
        let lines = lrc::parse(text, duration);
        (!lines.is_empty()).then_some(Lyrics {
            source: Source::Local,
            lines,
        })
    };
    let beside = ["lrc", "LRC"]
        .into_iter()
        .find_map(|extension| parse(&read(&track.with_extension(extension))?));
    if beside
        .as_ref()
        .is_some_and(|lyrics| timing(lyrics) == Timing::Words)
    {
        return beside;
    }
    let tagged = metadata::lyrics(track);
    let tagged = tagged
        .iter()
        .filter(|text| text.len() as u64 <= MAX_FILE_SIZE);
    tagged.map(|text| parse(text)).fold(beside, better)
}

fn read(path: &Path) -> Option<String> {
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_FILE_SIZE {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MAX_FILE_SIZE).read_to_end(&mut bytes))
        .inspect_err(|why| tracing::warn!(?path, %why, "unreadable lyrics"))
        .ok()?;
    Some(decode_utf16(&bytes).unwrap_or_else(|| text(&bytes)))
}

#[cfg(test)]
pub use lrc::parse as parse_lrc;
#[cfg(test)]
mod tests;
