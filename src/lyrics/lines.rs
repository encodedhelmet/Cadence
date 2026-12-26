// SPDX-License-Identifier: GPL-3.0-only

//! Lines and words as the formats have them, and how they become those of `Lyrics`.

use super::{Line, Word};
use std::ops::Range;
use std::time::Duration;

/// How long to show the last line if nothing tells, in milliseconds.
const LAST_LINE: u64 = 10_000;

/// A line with times in milliseconds, of which any may be missing.
#[derive(Clone, Debug, Default)]
pub struct Draft {
    pub start: Option<u64>,
    pub end: Option<u64>,
    text: String,
    words: Vec<DraftWord>,
    /// Some of the text has no time of its own.
    incomplete: bool,
}

#[derive(Clone, Debug)]
struct DraftWord {
    text: Range<usize>,
    start: u64,
    end: Option<u64>,
}

impl Draft {
    pub fn new(start: Option<u64>, text: &str) -> Self {
        let mut draft = Self {
            start,
            ..Self::default()
        };
        draft.push(None, None, text);
        draft
    }

    pub fn len(&self) -> usize {
        self.text.len()
    }

    pub fn first_word(&self) -> Option<u64> {
        self.words.first().map(|word| word.start)
    }

    pub fn without_words(&self) -> Self {
        Self {
            words: Vec::new(),
            ..self.clone()
        }
    }

    /// Appends a word with the white space around it. An empty one only ends the one before.
    pub fn push(&mut self, start: Option<u64>, end: Option<u64>, text: &str) {
        let word = text.trim();
        let gap = self.text.is_empty() || self.text.ends_with(' ');
        if !gap && text.starts_with(char::is_whitespace) {
            self.text.push(' ');
        }
        if word.is_empty() {
            if let Some(last) = self.words.last_mut() {
                last.end = last.end.or(start);
                self.end = start;
            }
            return;
        }
        let from = self.text.len();
        self.text.push_str(word);
        match start {
            Some(start) => self.words.push(DraftWord {
                text: from..self.text.len(),
                start,
                end,
            }),
            None => self.incomplete = true,
        }
        self.end = None;
        if text.ends_with(char::is_whitespace) {
            self.text.push(' ');
        }
    }

    fn has_word_times(&self) -> bool {
        // A single "word" with a space in it is a line whose end is known.
        let line = self.words.len() == 1 && self.text.trim_end().contains(' ');
        !self.incomplete && !line && self.words.is_sorted_by_key(|word| word.start)
    }
}

/// Sorts the lines, and fills in the ends that are missing. If any line is timed, only those are
/// kept. Returns nothing if there is no text at all.
pub fn finish(mut drafts: Vec<Draft>, duration: Option<Duration>) -> Vec<Line> {
    for draft in &mut drafts {
        if !draft.has_word_times() {
            draft.words.clear();
        }
        draft.text.truncate(draft.text.trim_end().len());
    }
    if drafts.iter().all(|draft| draft.text.is_empty()) {
        return Vec::new();
    }
    if drafts.iter().all(|draft| draft.start.is_none()) {
        let is_text = |draft: &Draft| !draft.text.is_empty();
        let first = drafts.iter().position(is_text).unwrap_or(0);
        let last = drafts.iter().rposition(is_text).unwrap_or(0);
        let lines = drafts.drain(first..=last).map(|draft| Line {
            text: draft.text,
            ..Line::default()
        });
        return lines.collect();
    }

    let mut drafts: Vec<(u64, Draft)> = drafts
        .into_iter()
        .filter_map(|draft| {
            let start = draft.start?;
            Some((start.min(draft.first_word().unwrap_or(start)), draft))
        })
        .collect();
    drafts.sort_by_key(|(start, _)| *start);
    if drafts.iter().all(|(_, draft)| draft.text.is_empty()) {
        return Vec::new();
    }

    let duration = duration.and_then(|duration| u64::try_from(duration.as_millis()).ok());
    // The first later time. Lines at the same time, such as translations, end together.
    let mut next: Option<(u64, Option<u64>)> = None;
    let mut lines: Vec<Line> = Vec::with_capacity(drafts.len());
    for (start, draft) in drafts.into_iter().rev() {
        let later = match next {
            Some((next_start, later)) if next_start == start => later,
            Some((next_start, _)) => Some(next_start),
            None => None,
        };
        next = Some((start, later));
        let end = draft
            .end
            .filter(|end| *end >= start)
            .or(later)
            .or(duration.filter(|duration| *duration > start))
            .unwrap_or(start.saturating_add(LAST_LINE));
        // Two singers may overlap.
        let last_word = draft.words.last();
        let end = end.max(last_word.map_or(0, |word| word.end.unwrap_or(word.start)));
        lines.push(Line {
            words: words(&draft.words, end),
            text: draft.text,
            time: Some(time(start, end)),
        });
    }
    lines.reverse();
    lines
}

/// A word without an end lasts until the next one.
fn words(drafts: &[DraftWord], line_end: u64) -> Vec<Word> {
    let nexts = drafts.iter().skip(1).map(|word| word.start);
    drafts
        .iter()
        .zip(nexts.chain([line_end]))
        .map(|(word, next)| Word {
            text: word.text.clone(),
            time: time(
                word.start,
                word.end
                    .unwrap_or(next)
                    .clamp(word.start, next.max(word.start)),
            ),
        })
        .collect()
}

fn time(start: u64, end: u64) -> Range<Duration> {
    Duration::from_millis(start)..Duration::from_millis(end)
}
