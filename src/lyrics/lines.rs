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
    /// The line had a singer's marker for certain, which is not part of the text.
    pub marked: bool,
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
        if let Some(start) = start {
            self.words.push(DraftWord {
                text: from..self.text.len(),
                start,
                end,
            });
        }
        self.end = None;
        if text.ends_with(char::is_whitespace) {
            self.text.push(' ');
        }
    }

    fn has_word_times(&self) -> bool {
        // A single "word" with a space in it is a line whose end is known.
        let line = self.words.len() == 1 && self.text.trim_end().contains(' ');
        !line && self.is_complete() && self.words.is_sorted_by_key(|word| word.start)
    }

    /// Whether all of the text belongs to a word with a time.
    fn is_complete(&self) -> bool {
        let starts = self.words.iter().map(|word| word.text.start);
        let ends = self.words.iter().map(|word| word.text.end);
        let mut gaps = [0].into_iter().chain(ends);
        starts.chain([self.text.len()]).all(|start| {
            gaps.next()
                .is_some_and(|end| self.text[end..start].trim().is_empty())
        })
    }

    /// Takes a singer's marker away, and with it the word that it was.
    fn remove_marker(&mut self) {
        let Some(rest) = after_marker(&self.text) else {
            return;
        };
        let removed = self.text.len() - rest.len();
        self.text.drain(..removed);
        self.words.retain_mut(|word| {
            word.text.start = word.text.start.saturating_sub(removed);
            word.text.end = word.text.end.saturating_sub(removed);
            !word.text.is_empty()
        });
    }
}

/// What follows the marker of a singer, such as `v1:`, at the start of a line.
pub fn after_marker(text: &str) -> Option<&str> {
    let (number, rest) = text.trim_start().strip_prefix('v')?.split_once(':')?;
    let is_number = (1..=4).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_digit());
    is_number.then(|| rest.trim_start())
}

/// The voices in the background, which some formats write as `[bg: text]`.
pub fn background(text: &str) -> Option<&str> {
    text.trim().strip_prefix("[bg:")?.strip_suffix(']')
}

/// A line may really begin with `v1:`, so this takes such markers away only if one is certain or
/// at least half of the lines have them.
fn remove_markers(drafts: &mut [Draft]) {
    let timed = drafts.iter().any(|draft| draft.start.is_some());
    let shown = drafts
        .iter()
        .filter(|draft| !draft.text.is_empty() && (draft.start.is_some() || !timed));
    let (marked, others): (Vec<_>, Vec<_>) =
        shown.partition(|draft| after_marker(&draft.text).is_some());
    if marked.len() < others.len() && !drafts.iter().any(|draft| draft.marked) {
        return;
    }
    for draft in drafts.iter_mut().filter(|draft| !draft.marked) {
        draft.remove_marker();
    }
}

/// Sorts the lines, and fills in the ends that are missing. If any line is timed, only those are
/// kept. Returns nothing if there is no text at all.
pub fn finish(mut drafts: Vec<Draft>, duration: Option<Duration>) -> Vec<Line> {
    remove_markers(&mut drafts);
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
