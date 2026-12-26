// SPDX-License-Identifier: GPL-3.0-only

//! Which line and word of the lyrics is being sung, and where the breaks are.

use crate::lyrics::{Line, Lyrics, Word};
use std::ops::Range;
use std::time::Duration;

/// A word stays marked until the next one if there is no longer pause between them.
const SHORT_PAUSE: Duration = Duration::from_millis(500);
/// A pause of this length between lines is shown as a break.
const BREAK: Duration = Duration::from_secs(4);

/// What the view shows below each other for timed lyrics.
#[derive(Debug, PartialEq, Eq)]
pub enum Row<'a> {
    Line(&'a Line),
    /// No line is sung for a while.
    Break(Range<Duration>),
    /// Between verses of which nobody knows the time.
    Space,
}

impl Row<'_> {
    pub fn start(&self) -> Option<Duration> {
        match self {
            Self::Line(line) => line.time.as_ref().map(|time| time.start),
            Self::Break(time) => Some(time.start),
            Self::Space => None,
        }
    }

    fn end(&self) -> Option<Duration> {
        match self {
            Self::Line(line) => line.time.as_ref().map(|time| time.end),
            Self::Break(time) => Some(time.end),
            Self::Space => None,
        }
    }
}

/// The rows being sung. There can be several, such as a line and the voices in its background.
#[derive(Debug, PartialEq, Eq)]
pub struct Current {
    /// In order, and never empty.
    pub rows: Vec<usize>,
    /// The last one that has begun, even if it has ended since.
    pub latest: usize,
}

impl Current {
    /// All rows to keep in view. Neither end of it ever goes back while the song goes on, so the
    /// view does not either.
    pub fn span(&self) -> Range<usize> {
        self.rows[0]..self.latest + 1
    }
}

/// Where a word is in relation to the position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    Past,
    Now,
    Coming,
}

/// The lines, and the breaks before, between and after them. `duration` is that of the track.
pub fn rows(lines: &[Line], duration: Option<Duration>) -> Vec<Row<'_>> {
    let mut rows = Vec::with_capacity(lines.len() + 2);
    // Of all lines so far, as they may overlap.
    let mut end = Duration::ZERO;
    let pause = |from: Duration, to: Duration| {
        (to.saturating_sub(from) >= BREAK).then_some(Row::Break(from..to))
    };
    for line in lines {
        match &line.time {
            // Many lyrics mark the end of a line with an empty one.
            Some(_) if is_blank(line) => (),
            Some(time) => {
                rows.extend(pause(end, time.start));
                rows.push(Row::Line(line));
                end = end.max(time.end);
            }
            None if is_blank(line) => rows.push(Row::Space),
            None => rows.push(Row::Line(line)),
        }
    }
    rows.extend(duration.and_then(|duration| pause(end, duration)));
    rows
}

/// The rows being sung. In a short pause, those that ended last stay current until the next one.
pub fn current_rows(rows: &[Row], position: Duration) -> Option<Current> {
    let begun = || {
        rows.iter()
            .enumerate()
            .filter_map(|(index, row)| (row.start()? <= position).then_some((index, row.end()?)))
    };
    let latest = begun().next_back()?.0;
    let last_end = begun().map(|(_, end)| end).max()?;
    let sung = begun().filter(|(_, end)| *end > position || *end == last_end);
    let rows = sung.map(|(index, _)| index).collect();
    Some(Current { rows, latest })
}

/// The line in pieces of one word each, with the white space and punctuation around it. There is
/// only one piece, which is being sung, if the source has no times for words.
pub fn pieces(line: &Line, position: Duration) -> Vec<(&str, Moment)> {
    let words = words(line);
    let starts = words.iter().skip(1).map(|word| word.text.start);
    let ends = starts.clone().chain([line.text.len()]);
    let texts = std::iter::once(0)
        .chain(starts)
        .zip(ends)
        .map(|(start, end)| line.text.get(start..end));
    let pieces = texts.zip(&words).map(|(text, word)| {
        let moment = if position < word.time.start {
            Moment::Coming
        } else if position < word.time.end {
            Moment::Now
        } else {
            Moment::Past
        };
        Some((text?, moment))
    });
    pieces
        .collect::<Option<Vec<_>>>()
        .filter(|pieces| !pieces.is_empty())
        .unwrap_or_else(|| vec![(&line.text, Moment::Past)])
}

/// All moments at which another row or word becomes current, in order.
pub fn cues(lyrics: &Lyrics) -> Vec<Duration> {
    let mut cues = Vec::new();
    // Whenever the track ends, there may be a break before.
    for row in rows(&lyrics.lines, Some(Duration::MAX)) {
        cues.extend(row.start());
        if let Row::Line(line) = row {
            cues.extend(
                words(line)
                    .iter()
                    .flat_map(|word| [word.time.start, word.time.end]),
            );
        }
    }
    cues.sort_unstable();
    cues.dedup();
    cues
}

/// The words with the times to mark them for.
fn words(line: &Line) -> Vec<Word> {
    let mut words = line.words.clone();
    for i in 1..words.len() {
        let next = words[i].time.start;
        let end = &mut words[i - 1].time.end;
        if next > *end && next - *end <= SHORT_PAUSE {
            *end = next;
        }
    }
    words
}

pub fn is_blank(line: &Line) -> bool {
    line.text.trim().is_empty()
}

/// Whether text runs from right to left, going by its first Hebrew, Arabic or other letter.
pub fn is_right_to_left(text: &str) -> bool {
    text.chars()
        .find(|char| char.is_alphabetic())
        .is_some_and(|char| {
            matches!(char,
                '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}')
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::Source;

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn line(text: &str, time: Range<u64>) -> Line {
        Line {
            text: text.into(),
            time: Some(ms(time.start)..ms(time.end)),
            words: Vec::new(),
        }
    }

    /// The rows as text, with a break as its times in milliseconds.
    fn show(rows: &[Row]) -> Vec<String> {
        let show = |row: &Row| match row {
            Row::Line(line) => line.text.clone(),
            Row::Break(time) => format!("{}-{}", time.start.as_millis(), time.end.as_millis()),
            Row::Space => String::new(),
        };
        rows.iter().map(show).collect()
    }

    /// The current rows at a time in milliseconds, and what to keep in view.
    fn current_at(rows: &[Row], at: u64) -> Option<(Vec<usize>, Range<usize>)> {
        current_rows(rows, ms(at)).map(|current| (current.rows.clone(), current.span()))
    }

    #[test]
    fn rows_stay_current_until_the_next() {
        let lines = [line("a", 1000..2000), line("b", 5000..6000)];
        let rows = rows(&lines, None);
        let at = |at| current_at(&rows, at);
        assert_eq!([at(0), at(999)], [None, None]);
        assert_eq!(
            [at(1000), at(2000), at(4999)],
            [0; 3].map(|_| Some((vec![0], 0..1)))
        );
        assert_eq!([at(5000), at(9000)], [0; 2].map(|_| Some((vec![1], 1..2))));
        assert_eq!(current_at(&[Row::Line(&Line::default())], 5), None);
    }

    #[test]
    fn lines_at_the_same_time_are_current_together() {
        let lines = [
            line("a", 0..1000),
            line("Hallo", 1000..2000),
            line("Hello", 1000..2000),
            line("b", 3000..4000),
        ];
        let rows = rows(&lines, None);
        let at = |at| current_at(&rows, at).unwrap();
        assert_eq!(at(500), (vec![0], 0..1));
        assert_eq!([at(1500), at(2500)], [0; 2].map(|_| (vec![1, 2], 1..3)));
        assert_eq!(at(3500), (vec![3], 3..4));
    }

    #[test]
    fn overlapping_lines_are_current_together() {
        let lines = [
            line("Red kite", 1000..5000),
            // Ends before the line it is behind.
            line("(so high)", 2000..3000),
            line("Blue boat", 5000..8000),
            // Goes on in the next line.
            line("(so low)", 7000..9500),
            line("Green hill", 9000..12000),
        ];
        let rows = rows(&lines, None);
        let at = |at| current_at(&rows, at).unwrap();
        assert_eq!(at(1500), (vec![0], 0..1));
        assert_eq!(at(2500), (vec![0, 1], 0..2));
        assert_eq!(at(4000), (vec![0], 0..2));
        assert_eq!(at(5000), (vec![2], 2..3));
        assert_eq!(at(6000), (vec![2], 2..3));
        assert_eq!(at(7500), (vec![2, 3], 2..4));
        assert_eq!(at(8500), (vec![3], 3..4));
        assert_eq!(at(9200), (vec![3, 4], 3..5));
        assert_eq!(at(10000), (vec![4], 4..5));
    }

    #[test]
    fn what_is_in_view_never_goes_back() {
        let lines = [
            line("a", 500..6000),
            line("b", 1000..2000),
            line("c", 3000..3500),
            // All have ended for a moment, and the last one not last.
            line("d", 6500..9000),
            line("e", 7000..8000),
            line("f", 9500..10000),
            line("g", 9500..11000),
            line("h", 10500..10600),
        ];
        let rows = rows(&lines, Some(ms(20000)));
        let spans: Vec<_> = (0..200)
            .filter_map(|i| current_at(&rows, i * 100))
            .map(|(_, span)| span)
            .collect();
        assert!(spans.is_sorted_by_key(|span| span.start));
        assert!(spans.is_sorted_by_key(|span| span.end));
        assert_eq!(spans.last(), Some(&(8..9)), "the break at the end");
    }

    #[test]
    fn long_pauses_become_breaks() {
        let lines = [
            line("a", 5000..6000),
            line("", 6000..7000),
            line("b", 7000..9000),
            line("", 9000..14000),
            line("c", 14000..30000),
            // Sung over the one before.
            line("d", 15000..16000),
            line("e", 40000..41000),
        ];
        let until = |end| show(&rows(&lines, end));
        let shown = [
            "0-5000",
            "a",
            "b",
            "9000-14000",
            "c",
            "d",
            "30000-40000",
            "e",
        ];
        assert_eq!(until(None), shown);
        assert_eq!(until(Some(ms(44000))), shown);
        assert_eq!(until(Some(ms(45000))).last().unwrap(), "41000-45000");

        let lines = ["a", "", "b"].map(|text| Line {
            text: text.into(),
            ..Line::default()
        });
        assert_eq!(show(&rows(&lines, None)), ["a", "", "b"]);
    }

    #[test]
    fn pieces_follow_the_words() {
        use Moment::{Coming, Now, Past};
        let word = |text, time: Range<u64>| Word {
            text,
            time: ms(time.start)..ms(time.end),
        };
        // The quotation marks take three bytes each.
        let line = Line {
            words: vec![
                word(3..4, 100..200),
                word(6..7, 400..500),
                word(8..9, 2000..2100),
            ],
            ..line("“a, b c”", 0..4000)
        };
        let at = |at| pieces(&line, ms(at)).into_iter().map(|(_, moment)| moment);
        let texts: Vec<_> = pieces(&line, ms(0)).iter().map(|(text, _)| *text).collect();
        assert_eq!(texts, ["“a, ", "b ", "c”"]);
        assert!(at(50).eq([Coming; 3]));
        assert!(at(150).eq([Now, Coming, Coming]));
        // A short pause does not end a word, but a long one does.
        assert!(at(300).eq([Now, Coming, Coming]));
        assert!(at(400).eq([Past, Now, Coming]));
        assert!(at(1000).eq([Past, Past, Coming]));
        assert!(at(3000).eq([Past; 3]));
    }

    #[test]
    fn only_lines_with_word_times_are_in_pieces() {
        let mut lyrics = Lyrics {
            source: Source::Local,
            lines: vec![line("a b", 0..600), line("c d", 600..900)],
        };
        assert_eq!(cues(&lyrics), [0, 600, 900].map(ms));
        lyrics.lines[1].words = vec![Word {
            text: 2..3,
            time: ms(700)..ms(800),
        }];
        assert_eq!(cues(&lyrics), [0, 600, 700, 800, 900].map(ms));
        let whole = [("a b", Moment::Past)];
        assert_eq!(pieces(&lyrics.lines[0], ms(100)), whole);
        assert_eq!(pieces(&lyrics.lines[1], ms(750)), [("c d", Moment::Now)]);
    }

    #[test]
    fn direction_follows_the_first_letter() {
        assert!(is_right_to_left("… שיר abc"));
        assert!(is_right_to_left("أغنية"));
        assert!(!is_right_to_left("1 abc שיר"));
        assert!(!is_right_to_left(""));
    }
}
