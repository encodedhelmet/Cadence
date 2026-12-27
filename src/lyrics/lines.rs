// SPDX-License-Identifier: GPL-3.0-only

//! Lines and words as the formats have them, and how they become those of `Lyrics`.

use super::{BREAK, Line, Word};
use std::ops::Range;
use std::time::Duration;

/// How long to show the last line if nothing tells, in milliseconds.
const LAST_LINE: u64 = 10_000;
/// The usual time for a line, and for each character of it, in milliseconds. For lyrics with fewer
/// lines than `ENOUGH`, as others tell by themselves.
const USUAL_LINE: f64 = 4_000.0;
const USUAL_CHAR: f64 = 120.0;
const ENOUGH: usize = 4;
/// No line is taken to be usually shorter.
const LEAST_LINE: f64 = 2_000.0;
/// A line may take this many times as long as is usual, before what follows is taken for a pause.
const PATIENCE: f64 = 1.5;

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
    let sung = sung_until(&drafts);
    // The first later time. Lines at the same time, such as translations, end together.
    let mut next: Option<(u64, Option<u64>)> = None;
    let mut lines: Vec<Line> = Vec::with_capacity(drafts.len());
    for ((start, draft), sung) in drafts.into_iter().zip(sung).rev() {
        let later = match next {
            Some((next_start, later)) if next_start == start => later,
            Some((next_start, _)) => Some(next_start),
            None => None,
        };
        next = Some((start, later));
        let end = draft
            .end
            .filter(|end| *end >= start)
            .or_else(|| {
                let end = later.or(duration.filter(|duration| *duration > start))?;
                let sung =
                    sung.filter(|sung| u128::from(end.saturating_sub(*sung)) >= BREAK.as_millis());
                Some(sung.unwrap_or(end))
            })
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

/// Most lyrics only tell when a line starts. This estimates until when each is sung, going by its
/// length and the pace of the others, so that a pause after it can be told from the line. Rather
/// too late than too early. There is none for a line that an empty one ends, as that is certain.
/// The lines have to be in order.
fn sung_until(drafts: &[(u64, Draft)]) -> Vec<Option<u64>> {
    let length = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).count().max(1) as f64;
    let together: Vec<_> = drafts.chunk_by(|(a, _), (b, _)| a == b).collect();
    let next: Vec<_> = together.iter().skip(1).map(|lines| lines[0].0).collect();
    let (mut lines, mut chars) = (Vec::new(), Vec::new());
    for (group, next) in together.iter().zip(&next) {
        for (start, draft) in group.iter().filter(|(_, draft)| !draft.text.is_empty()) {
            let time = draft.end.unwrap_or(*next).saturating_sub(*start) as f64;
            lines.push(time);
            chars.push(time / length(&draft.text));
        }
    }
    let line = median(lines).unwrap_or(USUAL_LINE).max(LEAST_LINE);
    let char = median(chars).unwrap_or(USUAL_CHAR);

    let mut ends = Vec::with_capacity(drafts.len());
    for (i, group) in together.iter().enumerate() {
        let marked = together
            .get(i + 1)
            .is_some_and(|after| after.iter().all(|(_, draft)| draft.text.is_empty()));
        // Lines at the same time, such as translations, end together.
        let end = group.iter().map(|(start, draft)| {
            // If the words have times, only the last one has no end.
            let (from, text) = match draft.words.last() {
                Some(word) => (word.start, &draft.text[word.text.clone()]),
                None => (*start, draft.text.as_str()),
            };
            from.saturating_add(((length(text) * char).max(line) * PATIENCE) as u64)
        });
        let end = end.max().filter(|_| !marked);
        ends.extend(std::iter::repeat_n(end, group.len()));
    }
    ends
}

/// Nothing if there are too few to tell.
fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_unstable_by(f64::total_cmp);
    (values.len() >= ENOUGH).then(|| values[values.len() / 2])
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::tests::{show, show_words};

    /// Lines of ten letters each, at these seconds.
    fn at(starts: &[u64]) -> Vec<Draft> {
        let draft = |start: &u64| Draft::new(Some(start * 1000), "abcde fghi");
        starts.iter().map(draft).collect()
    }

    fn ends(drafts: Vec<Draft>, duration: u64) -> Vec<u128> {
        let lines = finish(drafts, Some(Duration::from_secs(duration)));
        let ends = lines.iter().filter_map(|line| line.time.as_ref());
        ends.map(|time| time.end.as_millis()).collect()
    }

    #[test]
    fn a_line_ends_before_a_long_pause() {
        // Four seconds for a line, and half of that again to be sure.
        let ends = ends(at(&[0, 4, 8, 12, 16, 40, 44]), 60);
        assert_eq!(ends, [4000, 8000, 12000, 16000, 22000, 44000, 50000]);
    }

    #[test]
    fn a_slow_song_has_no_pauses() {
        let slow = ends(at(&[0, 12, 24, 36, 48]), 60);
        assert_eq!(slow, [12000, 24000, 36000, 48000, 60000]);
        // Nor is there one if too little is left of it.
        assert_eq!(ends(at(&[0, 4, 8, 12, 21]), 25)[3], 21000);
    }

    #[test]
    fn known_ends_stay() {
        let mut drafts = at(&[0, 4, 8, 12, 40]);
        drafts[3].end = Some(35_000);
        assert_eq!(ends(drafts, 44)[3], 35000);
        // An empty line marks the end of the one before.
        let mut drafts = at(&[0, 4, 8, 12, 40]);
        drafts.insert(4, Draft::new(Some(30_000), ""));
        assert_eq!(ends(drafts, 44)[3], 30000);
    }

    #[test]
    fn lines_together_end_together_before_a_pause() {
        let mut drafts = at(&[0, 4, 8, 12, 40]);
        drafts.insert(4, Draft::new(Some(12_000), "abcde fghi jklmn opqr"));
        let ends = ends(drafts, 44);
        assert_eq!(ends[3], ends[4]);
        assert!(ends[3] > 18000 && ends[3] < 36000);
    }

    #[test]
    fn the_last_word_ends_before_a_long_pause() {
        let mut drafts = at(&[0, 4, 8, 16, 50]);
        let mut words = Draft {
            start: Some(12_000),
            ..Draft::default()
        };
        words.push(Some(12_000), None, "abcde ");
        words.push(Some(13_000), None, "fghi");
        drafts[3] = words;
        let lines = finish(drafts, None);
        assert_eq!(show(&lines)[3], "12000-19000 abcde fghi");
        assert_eq!(
            show_words(&lines[3]),
            ["12000-13000 abcde", "13000-19000 fghi"]
        );
    }
}
