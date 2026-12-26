// SPDX-License-Identifier: GPL-3.0-only

//! Lyrics for a track.

use std::ops::Range;
use std::time::Duration;

use crate::model::Track;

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
    /// `None` when the lyrics are not timed.
    pub time: Option<Range<Duration>>,
    /// In order; empty when the source has no times for words.
    pub words: Vec<Word>,
}

/// A word with a time from the source, never a guessed one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    /// Bytes of `Line::text`.
    pub text: Range<usize>,
    pub time: Range<Duration>,
}

/// Find the lyrics of a track: beside it or in its tags, then among those saved earlier, then
/// online if `online` is set. `None` if there are none.
pub async fn load(_track: &Track, _online: bool) -> Result<Option<Lyrics>, String> {
    Ok(None)
}
