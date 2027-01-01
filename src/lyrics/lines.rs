// SPDX-License-Identifier: GPL-3.0-only

//! Lines and words as the formats have them, and how they become those of `Lyrics`.

use super::{Line, Word};
use std::ops::Range;
use std::time::Duration;

/// The usual time for each character of a word, in milliseconds. For lyrics with fewer words than
/// `ENOUGH`, as others tell by themselves.
const USUAL_CHAR: f64 = 120.0;
const ENOUGH: usize = 4;
/// No word is sung in less time, in milliseconds. Programs that find the times of words often tell
/// when its sound begins and take that for its end too, above all if the last note is held.
const SHORTEST_WORD: u64 = 100;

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

/// The lines that start at the same time, such as translations. They end together.
#[derive(Clone, Copy)]
struct Group {
    start: u64,
    /// No line has text, which marks the end of those before.
    empty: bool,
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
///
/// Most lyrics only tell when a line starts. Nobody knows then whether its last note is held or a
/// pause follows, so the line lasts until the next one. An empty line ends the one before.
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
    let pace = pace(&drafts);
    // The group of the line last seen, and the one after it.
    let mut next: Option<(Group, Option<Group>)> = None;
    let mut lines: Vec<Line> = Vec::with_capacity(drafts.len());
    for (start, draft) in drafts.into_iter().rev() {
        let mut empty = draft.text.is_empty();
        let later = match next {
            Some((group, later)) if group.start == start => {
                empty &= group.empty;
                later
            }
            Some((group, _)) => Some(group),
            None => None,
        };
        next = Some((Group { start, empty }, later));
        let known = draft
            .end
            .filter(|end| *end >= start)
            .or(later.filter(|group| group.empty).map(|group| group.start));
        let later = later.map(|group| group.start);

        let last_word_end = draft.words.last().map_or(0, |word| {
            let told = word.end.or(known);
            told.filter(|end| end.saturating_sub(word.start) >= SHORTEST_WORD)
                .unwrap_or_else(|| {
                    let sung = pace * length(&draft.text[word.text.clone()]);
                    let sung = word.start.saturating_add(sung as u64);
                    later.or(duration).map_or(sung, |until| sung.min(until))
                })
                .max(word.start)
        });
        // Two singers may overlap.
        let end = known.or(later).map_or(Duration::MAX, |end| {
            Duration::from_millis(end.max(last_word_end))
        });
        lines.push(Line {
            words: words(&draft.words, last_word_end),
            text: draft.text,
            time: Some(Duration::from_millis(start)..end),
        });
    }
    lines.reverse();
    lines
}

/// How long a character of a word is usually sung, in milliseconds. This estimates when the last
/// word of a line has been sung if nothing tells, as its light would creep through a long pause.
/// It must not decide when the line ends: a held note takes far longer.
fn pace(drafts: &[(u64, Draft)]) -> f64 {
    let mut chars = Vec::new();
    for (_, draft) in drafts {
        let nexts = draft.words.iter().skip(1).map(|word| Some(word.start));
        for (word, next) in draft.words.iter().zip(nexts.chain([None])) {
            let time = word.end.or(next).map(|end| end.saturating_sub(word.start));
            if let Some(time) = time.filter(|time| *time >= SHORTEST_WORD) {
                chars.push(time as f64 / length(&draft.text[word.text.clone()]));
            }
        }
    }
    median(chars).unwrap_or(USUAL_CHAR)
}

fn length(text: &str) -> f64 {
    text.chars().filter(|c| c.is_alphanumeric()).count().max(1) as f64
}

/// Nothing if there are too few to tell.
fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_unstable_by(f64::total_cmp);
    (values.len() >= ENOUGH).then(|| values[values.len() / 2])
}

/// A word without an end lasts until the next one, and the last one until `last_end`. One that is
/// too short takes some time from the next, or the light would jump over it.
fn words(drafts: &[DraftWord], last_end: u64) -> Vec<Word> {
    let nexts = drafts.iter().skip(1).map(|word| word.start);
    let mut times: Vec<_> = drafts
        .iter()
        .zip(nexts.chain([last_end]))
        .map(|(word, next)| {
            let next = next.max(word.start);
            let end = word.end.unwrap_or(next);
            (word.start, end.clamp(word.start, next))
        })
        .collect();
    if let Some((start, end)) = times.last_mut() {
        *end = last_end.max(*start);
    }
    for i in 1..times.len() {
        let (start, end) = times[i - 1];
        let (next_start, next_end) = times[i];
        let half = start + next_end.saturating_sub(start) / 2;
        let least = start
            .saturating_add(SHORTEST_WORD)
            .min(half.max(next_start));
        times[i - 1].1 = end.max(least);
        times[i].0 = next_start.max(times[i - 1].1);
    }
    let words = drafts.iter().zip(times);
    words
        .map(|(word, (start, end))| Word {
            text: word.text.clone(),
            time: time(start, end),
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

    /// Lines at these seconds.
    fn at(starts: &[u64]) -> Vec<Draft> {
        let draft = |start: &u64| Draft::new(Some(start * 1000), "abcde fghi");
        starts.iter().map(draft).collect()
    }

    /// In a track of a minute.
    fn finished(drafts: Vec<Draft>) -> Vec<Line> {
        finish(drafts, Some(Duration::from_secs(60)))
    }

    #[test]
    fn a_line_lasts_until_the_next_unless_told() {
        let shown = |drafts| show(&finished(drafts));
        let expected = [
            "0-4000 abcde fghi",
            "4000-40000 abcde fghi",
            "40000- abcde fghi",
        ];
        assert_eq!(shown(at(&[0, 4, 40])), expected);

        let mut drafts = at(&[0, 4, 40]);
        drafts[1].end = Some(35_000);
        drafts[2].end = Some(45_000);
        let expected = [
            "0-4000 abcde fghi",
            "4000-35000 abcde fghi",
            "40000-45000 abcde fghi",
        ];
        assert_eq!(shown(drafts), expected);
        // An end before the start tells nothing.
        let mut drafts = at(&[4, 40]);
        drafts[0].end = Some(1000);
        assert_eq!(shown(drafts)[0], "4000-40000 abcde fghi");
        // An empty line marks the end of the one before.
        let mut drafts = at(&[0, 4, 40]);
        drafts.insert(2, Draft::new(Some(30_000), ""));
        assert_eq!(shown(drafts)[1], "4000-30000 abcde fghi");
    }

    #[test]
    fn the_last_word_is_sung_at_the_usual_pace() {
        // "fghi" starts at 13 seconds.
        let words_until = |after: Draft| {
            let mut words = Draft {
                start: Some(12_000),
                ..Draft::default()
            };
            words.push(Some(12_000), None, "abcde ");
            words.push(Some(13_000), None, "fghi");
            let lines = finished(vec![words, after]);
            (show(&lines)[0].clone(), show_words(&lines[0])[1].clone())
        };
        let until = |line: &str, word: &str| (line.to_owned(), word.to_owned());
        assert_eq!(
            words_until(Draft::new(Some(50_000), "a")),
            until("12000-50000 abcde fghi", "13000-13480 fghi")
        );
        // But not beyond the next line.
        assert_eq!(
            words_until(Draft::new(Some(13_300), "a")),
            until("12000-13300 abcde fghi", "13000-13300 fghi")
        );
        // An empty line tells how long the note is held.
        assert_eq!(
            words_until(Draft::new(Some(30_000), "")),
            until("12000-30000 abcde fghi", "13000-30000 fghi")
        );
    }

    #[test]
    fn the_pace_is_that_of_the_song() {
        let mut slow = Draft {
            start: Some(0),
            ..Draft::default()
        };
        for (start, text) in [(0, "ab "), (1000, "cd "), (2000, "ef "), (3000, "gh ")] {
            slow.push(Some(start), None, text);
        }
        slow.push(Some(4000), None, "ijkl");
        let words = show_words(&finished(vec![slow])[0]);
        assert_eq!(words[4], "4000-6000 ijkl");
    }

    /// Words of four letters with these starts and, for the last one, an end.
    fn sung(starts: &[u64], end: u64) -> Vec<String> {
        let mut line = Draft {
            start: Some(starts[0]),
            ..Draft::default()
        };
        for start in starts {
            line.push(Some(*start), None, "abcd ");
        }
        line.push(Some(end), None, "");
        let words = show_words(&finished(vec![line, Draft::new(Some(30_000), "a")])[0]);
        words.iter().map(|word| word.replace(" abcd", "")).collect()
    }

    #[test]
    fn a_last_word_that_ends_at_once_is_sung_at_the_usual_pace() {
        let words = sung(&[1000, 1400, 1800, 2200, 2600], 2620);
        assert_eq!(words[4], "2600-3000");
        // Others end when the lyrics say so.
        let words = sung(&[1000, 1400, 1800, 2200, 2600], 2800);
        assert_eq!(words[4], "2600-2800");
    }

    #[test]
    fn no_word_flashes_by() {
        let words = sung(&[1000, 1020, 1400], 1800);
        assert_eq!(words, ["1000-1100", "1100-1400", "1400-1800"]);
        // Two that share a short time get half of it each.
        let words = sung(&[1000, 1020, 1120], 1800);
        assert_eq!(words, ["1000-1060", "1060-1160", "1160-1800"]);
        let words = sung(&[1000, 1000, 1000], 1000);
        assert!(words[0].starts_with("1000-"));
    }
}
