// SPDX-License-Identifier: GPL-3.0-only

//! LRCLIB's own format, which has times for words.
//!
//! See <https://github.com/tranxuanthang/lrcget/blob/main/LYRICSFILE_CONCEPT.md>. LRCLIB passes on
//! what its users send, so nothing here may be trusted.

use super::Line;
use super::lines::{Draft, finish};
use serde::Deserialize;
use std::time::Duration;

const MAX_LINES: usize = 10_000;

#[derive(Deserialize)]
struct Document {
    #[serde(default)]
    lines: Option<Vec<DocumentLine>>,
}

#[derive(Deserialize)]
struct DocumentLine {
    #[serde(default)]
    text: Option<String>,
    start_ms: Option<u64>,
    end_ms: Option<u64>,
    #[serde(default)]
    words: Option<Vec<DocumentWord>>,
}

#[derive(Deserialize)]
struct DocumentWord {
    #[serde(default)]
    text: Option<String>,
    start_ms: Option<u64>,
    end_ms: Option<u64>,
}

/// The timed lines, or `None` if there are none or the content is malformed.
pub fn parse(text: &str, duration: Option<Duration>) -> Option<Vec<Line>> {
    let options = serde_saphyr::options! {
        budget: serde_saphyr::budget! {
            max_aliases: 0,
            max_documents: 1,
            max_depth: 16,
        },
    };
    let document: Document = serde_saphyr::from_str_with_options(text, options)
        .inspect_err(|why| tracing::debug!(%why, "malformed Lyricsfile"))
        .ok()?;
    let clean = |text: Option<String>| -> String {
        let text = text.unwrap_or_default();
        text.replace(|c: char| c.is_whitespace(), " ")
            .replace(char::is_control, "")
    };
    let lines = document.lines?.into_iter().take(MAX_LINES);
    let drafts = lines.filter_map(|line| {
        let start = Some(line.start_ms?);
        let words = line.words.unwrap_or_default();
        let mut draft = if words.is_empty() {
            Draft::new(start, &clean(line.text))
        } else {
            // The words with the spaces between them make up the line.
            let mut draft = Draft::new(start, "");
            for word in words {
                draft.push(word.start_ms, word.end_ms, &clean(word.text));
            }
            draft
        };
        draft.end = line.end_ms;
        Some(draft)
    });
    let lines = finish(drafts.collect(), duration);
    (!lines.is_empty()).then_some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::tests::{show, show_words};

    #[test]
    fn reads_words() {
        let text = "version: '1.0'
metadata:
  title: Title
  instrumental: false
lines:
- text: I've been
  start_ms: 1000
  end_ms: 2500
  words:
  - text: 'I''ve '
    start_ms: 1040
  - text: been
    start_ms: 1500
    end_ms: 2000
- text: No words
  start_ms: 3000
- text: ''
  start_ms: 4000
- text: 1999
  start_ms: 5000
  words: null
plain: |
  I've been
";
        let lines = parse(text, Some(Duration::from_secs(9))).unwrap();
        assert_eq!(
            show(&lines),
            [
                "1000-2500 I've been",
                "3000-4000 No words",
                "4000-5000 ",
                "5000-9000 1999",
            ]
        );
        assert_eq!(show_words(&lines[0]), ["1040-1500 I've", "1500-2000 been"]);
        assert!(lines[1..].iter().all(|line| line.words.is_empty()));
    }

    #[test]
    fn malformed_input_does_no_harm() {
        let aliases = "a: &a [x, x]\nb: &b [*a, *a]\nlines: [*b, *b]";
        let deep = "[".repeat(100_000);
        for text in [
            "",
            "lines:",
            "lines: []",
            "lines: 5",
            "lines: [{text: a, start_ms: -5}]",
            "lines: [{text: a}]",
            "- a",
            "{",
            "\0",
            aliases,
            &deep,
        ] {
            assert_eq!(parse(text, None), None, "{text:.40}");
        }
        // One word without a time spoils the others.
        let text = "lines: [{start_ms: 1, words: [{text: 'a ', start_ms: 1}, {text: b}]}]";
        let lines = parse(text, None).unwrap();
        assert_eq!(lines[0].text, "a b");
        assert!(lines[0].words.is_empty());
        let text = "lines: [{start_ms: 18446744073709551615, end_ms: 0, text: a}]";
        assert_eq!(parse(text, None).unwrap().len(), 1);
    }
}
