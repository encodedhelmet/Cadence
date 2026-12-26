// SPDX-License-Identifier: GPL-3.0-only

//! Which line and word of the lyrics is being sung.

use crate::lyrics::{Line, Lyrics, Word};
use std::ops::Range;
use std::time::Duration;

/// A word stays marked until the next one if there is no longer pause between them.
const SHORT_PAUSE: Duration = Duration::from_millis(500);

/// The latest line that has begun. It stays current until the next one, also in a pause.
pub fn current_line(lines: &[Line], position: Duration) -> Option<usize> {
    lines
        .iter()
        .rposition(|line| line.time.as_ref().is_some_and(|t| t.start <= position))
}

/// The word being sung, as bytes of the line's text. `None` if the source has no times for words.
pub fn current_word(line: &Line, position: Duration) -> Option<Range<usize>> {
    words(line)
        .into_iter()
        .rfind(|word| word.time.contains(&position))
        .map(|word| word.text)
}

/// All moments at which another line or word becomes current, in order.
pub fn cues(lyrics: &Lyrics) -> Vec<Duration> {
    let mut cues = Vec::new();
    for line in &lyrics.lines {
        cues.extend(line.time.as_ref().map(|time| time.start));
        cues.extend(
            words(line)
                .iter()
                .flat_map(|word| [word.time.start, word.time.end]),
        );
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

    fn word_at(line: &Line, at: u64) -> Option<&str> {
        current_word(line, ms(at)).map(|word| &line.text[word])
    }

    #[test]
    fn lines_stay_current_until_the_next() {
        let lines = [line("a", 1000..2000), line("b", 5000..6000)];
        let at = |at| current_line(&lines, ms(at));
        assert_eq!([at(0), at(999), at(1000)], [None, None, Some(0)]);
        assert_eq!([at(3000), at(5000), at(9000)], [Some(0), Some(1), Some(1)]);
        assert_eq!(current_line(&[Line::default()], ms(5)), None);
    }

    #[test]
    fn words_stay_marked_in_a_short_pause() {
        let word = |text, time: Range<u64>| Word {
            text,
            time: ms(time.start)..ms(time.end),
        };
        let line = Line {
            words: vec![
                word(0..1, 0..100),
                word(2..3, 300..400),
                word(4..5, 2000..2100),
            ],
            ..line("a b c", 0..4000)
        };
        let at = |at| word_at(&line, at);
        assert_eq!(
            [at(50), at(200), at(300)],
            [Some("a"), Some("a"), Some("b")]
        );
        assert_eq!([at(1000), at(2050), at(3000)], [None, Some("c"), None]);
    }

    #[test]
    fn only_lines_with_word_times_mark_words() {
        let mut lyrics = Lyrics {
            source: Source::Local,
            lines: vec![line("a b", 0..600), line("c d", 600..900)],
        };
        assert_eq!(cues(&lyrics), [0, 600].map(ms));
        lyrics.lines[1].words = vec![Word {
            text: 2..3,
            time: ms(700)..ms(800),
        }];
        assert_eq!(cues(&lyrics), [0, 600, 700, 800].map(ms));
        assert_eq!(word_at(&lyrics.lines[0], 100), None);
        assert_eq!(word_at(&lyrics.lines[1], 650), None);
        assert_eq!(word_at(&lyrics.lines[1], 750), Some("d"));
    }

    #[test]
    fn direction_follows_the_first_letter() {
        assert!(is_right_to_left("… שיר abc"));
        assert!(is_right_to_left("أغنية"));
        assert!(!is_right_to_left("1 abc שיר"));
        assert!(!is_right_to_left(""));
    }
}
