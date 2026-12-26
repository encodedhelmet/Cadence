// SPDX-License-Identifier: GPL-3.0-only

//! LRC, with or without times for words, and plain text.
//!
//! The content comes from anywhere, so nothing here may panic or take more than a little memory.

use super::Line;
use super::lines::{Draft, after_marker, background, finish};
use std::time::Duration;

/// Bytes of text to take, as a line with many times is repeated.
const MAX_TEXT: usize = 1024 * 1024;
const MAX_LINES: usize = 10_000;
/// In milliseconds.
const MAX_OFFSET: i64 = 10 * 60 * 1000;
/// What may be in brackets besides times. Anything else, such as `[Chorus: All]`, is text.
const TAGS: [&str; 14] = [
    "al", "ar", "au", "by", "encoding", "id", "la", "length", "lr", "offset", "re", "ti", "tool",
    "ve",
];

/// `duration` is that of the track.
pub fn parse(text: &str, duration: Option<Duration>) -> Vec<Line> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let text: String = text
        .chars()
        .filter_map(|c| match c {
            '\r' | '\n' => Some('\n'),
            '\t' => Some(' '),
            _ => (!c.is_control()).then_some(c),
        })
        .collect();

    let offset = text.lines().find_map(|line| {
        let (key, value) = tag(line)?;
        let offset = key.eq_ignore_ascii_case("offset").then_some(value)?;
        offset.parse::<i64>().ok()
    });
    let offset = offset.unwrap_or(0).clamp(-MAX_OFFSET, MAX_OFFSET);
    // A positive offset shows the lyrics sooner.
    let shift = |time: u64| time.saturating_add_signed(-offset);

    let mut drafts = Vec::new();
    let mut size = 0;
    for line in text.lines() {
        if tag(line).is_some() {
            continue;
        }
        for draft in parse_line(line, shift) {
            size += draft.len();
            if size > MAX_TEXT || drafts.len() == MAX_LINES {
                return finish(drafts, duration);
            }
            drafts.push(draft);
        }
    }
    finish(drafts, duration)
}

/// A line that says something about the lyrics, such as `[ar:Artist]`.
fn tag(line: &str) -> Option<(&str, &str)> {
    let inner = line.trim().strip_prefix('[')?.strip_suffix(']')?;
    let (key, value) = inner.split_once(':')?;
    let key = key.trim();
    TAGS.iter()
        .any(|tag| tag.eq_ignore_ascii_case(key))
        .then(|| (key, value.trim()))
}

/// The line once for each of its times.
fn parse_line(line: &str, shift: impl Fn(u64) -> u64) -> impl Iterator<Item = Draft> {
    let mut rest = line.trim();
    let mut starts = Vec::new();
    while let Some((start, after)) = stamp(rest, '[', ']') {
        starts.push(shift(start));
        rest = after.trim_start();
    }

    let mut pieces = split(background(rest).unwrap_or(rest));
    let (_, first) = pieces.next().unwrap_or_default();
    let mut pieces = pieces.peekable();
    let mut draft = if pieces.peek().is_some() {
        let mut draft = Draft::default();
        // `v1: <00:01>Hello`
        draft.marked = after_marker(first).is_some_and(str::is_empty);
        if !draft.marked {
            // A first word without a time starts with the line.
            draft.push(starts.first().copied(), None, first);
        }
        for (time, text) in pieces {
            draft.push(time.map(&shift), None, text);
        }
        draft
    } else {
        Draft::new(None, first)
    };
    if starts.is_empty() {
        starts.extend(draft.first_word());
    }
    // The times of the words belong to one of the times of the line.
    let own = draft.first_word().and_then(|word| {
        let starts = starts.iter().enumerate();
        starts.min_by_key(|(_, start)| start.abs_diff(word))
    });
    let own = own.map(|(i, _)| i);
    draft.start = starts.first().copied();
    let plain = starts.is_empty().then(|| draft.clone());
    let timed = starts.into_iter().enumerate().map(move |(i, start)| {
        let mut draft = if own.is_none_or(|own| own == i) {
            draft.clone()
        } else {
            let mut draft = draft.without_words();
            draft.end = None;
            draft
        };
        draft.start = Some(start);
        draft
    });
    plain.into_iter().chain(timed)
}

/// Splits text at the times within it. The first piece, which may be empty, has none.
fn split(text: &str) -> impl Iterator<Item = (Option<u64>, &str)> {
    let mut rest = Some((None, text));
    std::iter::from_fn(move || {
        let (time, text) = rest.take()?;
        let next = text.match_indices(['<', '[']).find_map(|(i, _)| {
            let after = &text[i..];
            let (time, after) = stamp(after, '<', '>').or_else(|| stamp(after, '[', ']'))?;
            Some((i, time, after))
        });
        Some(match next {
            Some((i, next, after)) => {
                rest = Some((Some(next), after));
                (time, &text[..i])
            }
            None => (time, text),
        })
    })
}

/// The time at the start of the text in milliseconds, and what follows it.
fn stamp(text: &str, open: char, close: char) -> Option<(u64, &str)> {
    let text = text.strip_prefix(open)?;
    let end = text.bytes().take(20).position(|b| b == close as u8)?;
    Some((time(text[..end].trim())?, &text[end + 1..]))
}

/// Reads `mm:ss`, `mm:ss.xx` and `mm:ss:xx`, with any number of decimals.
fn time(text: &str) -> Option<u64> {
    let (minutes, rest) = text.split_once(':')?;
    let (seconds, fraction) = rest.split_once(['.', ':']).unwrap_or((rest, ""));
    let digits = |text: &str| text.bytes().all(|b| b.is_ascii_digit());
    if ![minutes, seconds, fraction].into_iter().all(digits) || minutes.len() > 4 {
        return None;
    }
    let seconds: u64 = seconds.parse().ok().filter(|seconds| *seconds < 60)?;
    let minutes: u64 = minutes.parse().ok()?;
    let thousandths = fraction.bytes().chain(*b"000").take(3);
    let thousandths = thousandths.fold(0, |sum, b| sum * 10 + u64::from(b - b'0'));
    Some((minutes * 60 + seconds) * 1000 + thousandths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::tests::{show, show_words};

    fn lines(text: &str) -> Vec<String> {
        show(&parse(text, Some(Duration::from_secs(100))))
    }

    #[test]
    fn reads_timed_lines() {
        let text = "\u{feff}[ti:Title]\r\n[length: 1:40]\r\n[00:01.50] One \r\n\r\n[00:03:25]Two\r\nstray\r\n\
            [00:05]\r\n[1:00.1234][00:07.5] Again\r\n";
        assert_eq!(
            lines(text),
            [
                "1500-3250 One",
                "3250-5000 Two",
                "5000-7500 ",
                "7500-60123 Again",
                "60123-100000 Again",
            ]
        );
        // Old Mac line ends too.
        assert_eq!(
            lines("[00:01]a\r[00:02]b"),
            ["1000-2000 a", "2000-100000 b"]
        );
        let unknown = parse("[00:01]a", None);
        assert_eq!(show(&unknown), ["1000-11000 a"]);
    }

    #[test]
    fn lines_at_the_same_time_end_together() {
        let text = "[00:01]Hallo\n[00:01]Hello\n[00:04]Welt\n[00:04]World";
        assert_eq!(
            lines(text),
            [
                "1000-4000 Hallo",
                "1000-4000 Hello",
                "4000-100000 Welt",
                "4000-100000 World",
            ]
        );
    }

    #[test]
    fn applies_the_offset_to_everything() {
        let text = "[00:01]a\n[00:05]<00:05>b <00:06>c\n[offset: +1500]";
        assert_eq!(lines(text), ["0-3500 a", "3500-100000 b c"]);
        let words = show_words(&parse(text, None)[1]);
        assert_eq!(words, ["3500-4500 b", "4500-13500 c"]);
        assert_eq!(lines("[offset:-500]\n[00:01]a"), ["1500-100000 a"], "later");
        assert_eq!(lines("[offset:soon]\n[00:01]a"), ["1000-100000 a"]);
    }

    #[test]
    fn reads_timed_words() {
        let text = "[00:10.00] <00:10.00> It’s <00:10.50> só <00:11.00>ea<00:11.20>sy <00:12.00>\n\
            [00:20]First <00:21>second\n<00:30>No <00:31>line";
        let parsed = parse(text, Some(Duration::from_secs(40)));
        assert_eq!(
            show(&parsed),
            [
                "10000-12000 It’s só easy",
                "20000-30000 First second",
                "30000-40000 No line",
            ]
        );
        assert_eq!(
            show_words(&parsed[0]),
            [
                "10000-10500 It’s",
                "10500-11000 só",
                "11000-11200 ea",
                "11200-12000 sy",
            ]
        );
        assert_eq!(
            show_words(&parsed[1]),
            ["20000-21000 First", "21000-30000 second"]
        );
        // The same with the other brackets.
        let square = parse("[00:01]Hello [00:02]world[00:03]", None);
        assert_eq!(show(&square), ["1000-3000 Hello world"]);
        assert_eq!(
            show_words(&square[0]),
            ["1000-2000 Hello", "2000-3000 world"]
        );
    }

    #[test]
    fn hides_markers_of_singers() {
        let text = "[00:01.00]v1: <00:01.20>Red <00:01.50>kite<00:02.00>\n\
            [bg: <00:01.60>(so <00:01.80>high)<00:02.50>]\n\
            [00:03]v2:<00:03>Blue <00:04>boat\n[00:05]v1000: Both\n[00:06]v1:\n\
            [00:07][00:20]v1: <00:20>Green <00:21>hill";
        let parsed = parse(text, Some(Duration::from_secs(30)));
        assert_eq!(
            show(&parsed),
            [
                "1000-2000 Red kite",
                "1600-2500 (so high)",
                "3000-5000 Blue boat",
                "5000-6000 Both",
                "6000-7000 ",
                "7000-20000 Green hill",
                "20000-30000 Green hill",
            ]
        );
        assert_eq!(show_words(&parsed[0]), ["1200-1500 Red", "1500-2000 kite"]);
        assert_eq!(show_words(&parsed[1]), ["1600-1800 (so", "1800-2500 high)"]);
        assert_eq!(show_words(&parsed[2]), ["3000-4000 Blue", "4000-5000 boat"]);
        assert!(parsed[5].words.is_empty());
        assert_eq!(
            show_words(&parsed[6]),
            ["20000-21000 Green", "21000-30000 hill"]
        );
        // A marker that has a time like a word.
        let parsed = parse("[00:01]<00:01>v1: <00:02>Red <00:03>kite", None);
        assert_eq!(show_words(&parsed[0]), ["2000-3000 Red", "3000-11000 kite"]);
        // Without times for words, or without any.
        assert_eq!(
            lines("Title\n[00:01]v1:Red kite\n[00:02]\n[00:03]v2: Blue boat"),
            ["1000-2000 Red kite", "2000-3000 ", "3000-100000 Blue boat"]
        );
        assert_eq!(
            lines("v1: Red kite\n\nv2: Blue boat\n[bg: so high]"),
            ["Red kite", "", "Blue boat", "so high"]
        );
        assert!(lines("[00:01]v1:\n[00:02]v1: ").is_empty());
    }

    #[test]
    fn keeps_text_that_looks_like_a_marker() {
        for text in [
            "V1: the rocket",
            "V1: the rocket\nV2: the other",
            "v1: the rocket\nflew\naway",
            "v: a",
            "v12345: a",
            "v1 : a",
            "vol1: a",
            "Say v1: a",
            "[bg: a",
        ] {
            assert_eq!(lines(text).join("\n"), text);
        }
        assert_eq!(
            lines("[00:01]v1: the rocket\n[00:02]flew\n[00:03]away")[0],
            "1000-2000 v1: the rocket"
        );
        // Only the first one is a marker.
        assert_eq!(
            lines("[00:01]v1: <00:01>v2: <00:02>the <00:03>rocket"),
            ["1000-100000 v2: the rocket"]
        );
    }

    #[test]
    fn does_not_make_up_times_for_words() {
        // Only the end of the line is known.
        let parsed = parse("[00:01]Hello world[00:03]\n[00:09]b", None);
        assert_eq!(show(&parsed)[0], "1000-3000 Hello world");
        assert!(parsed[0].words.is_empty());
        // Out of order.
        let parsed = parse("[00:01]<00:01>a <00:05>b <00:03>c", None);
        assert_eq!(parsed[0].text, "a b c");
        assert!(parsed[0].words.is_empty());
        // Words are only timed for one of the repeats.
        let parsed = parse("[00:01][00:50]<00:50>a <00:51>b", None);
        assert_eq!(parsed.len(), 2);
        assert!(parsed[0].words.is_empty());
        assert_eq!(show_words(&parsed[1])[0], "50000-51000 a");
    }

    #[test]
    fn reads_plain_text() {
        let parsed = parse("\n[ar:Artist]\n[Chorus: All]\nOne <3\n\nTwo\n\n", None);
        let texts: Vec<_> = parsed.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(texts, ["[Chorus: All]", "One <3", "", "Two"]);
        assert!(parsed.iter().all(|line| line.time.is_none()));
        for nothing in ["", " \r\n\t", "[ti:Title]", "[00:01]\n[00:02] "] {
            assert_eq!(parse(nothing, None), [], "{nothing:?}");
        }
    }

    #[test]
    fn malformed_input_does_no_harm() {
        for text in [
            "[",
            "[]",
            "[:]",
            "[00:]a",
            "[:01]a",
            "[00:99]a",
            "[-1:00]a",
            "[99999999999:00]a",
            "[00:01",
            "<00:01",
            "[00:0１]a",
            "[offset:]",
            "[offset:99999999999999999999]a",
            "é[é:é]",
        ] {
            let parsed = parse(text, None);
            assert!(parsed.iter().all(|line| line.time.is_none()), "{text}");
        }
        let extreme = parse("[offset:-9223372036854775808]\n[9999:59.999]a", None);
        assert_eq!(extreme.len(), 1);
        // Many times and a long line must not multiply.
        let bomb = "[00:01]".repeat(50_000) + &"a".repeat(500_000);
        let size: usize = parse(&bomb, None).iter().map(|line| line.text.len()).sum();
        assert!(size <= MAX_TEXT);
        // Every way to cut or damage a line.
        let good = "[00:10.00][00:20] <00:10.00>Hé <00:10.50>[00:11]wörld<00:12>";
        for i in 0..good.len() {
            for byte in *b"[]<>:0 \n" {
                let mut bad = good.as_bytes().to_vec();
                bad[i] = byte;
                let bad = String::from_utf8_lossy(&bad);
                for line in parse(&bad, None).iter().chain(&parse(&bad[..], None)) {
                    show_words(line);
                    assert!(
                        line.words
                            .iter()
                            .all(|word| word.time.start <= word.time.end)
                    );
                }
            }
        }
    }
}
