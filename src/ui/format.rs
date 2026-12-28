// SPDX-License-Identifier: GPL-3.0-only

//! Text for durations, sizes and counts.

use crate::fl;
use std::time::Duration;

/// A position or track length, as in `3:07` or `1:02:45`.
pub fn clock(duration: Duration) -> String {
    let seconds = duration.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// The length of a whole list, in words and without seconds unless it is very short.
pub fn total(duration: Duration) -> String {
    let seconds = duration.as_secs();
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    if hours > 0 {
        fl!(
            "length-hours",
            hours = hours.to_string(),
            minutes = minutes.to_string()
        )
    } else if minutes > 0 {
        fl!("length-minutes", minutes = minutes.to_string())
    } else {
        fl!("length-seconds", seconds = seconds.to_string())
    }
}

pub fn file_size(bytes: u64) -> String {
    let kilobytes = bytes as f64 / 1000.0;
    if kilobytes < 1000.0 {
        fl!("size-kilobytes", size = format!("{kilobytes:.0}"))
    } else if kilobytes < 1_000_000.0 {
        fl!(
            "size-megabytes",
            size = format!("{:.1}", kilobytes / 1000.0)
        )
    } else {
        fl!(
            "size-gigabytes",
            size = format!("{:.1}", kilobytes / 1_000_000.0)
        )
    }
}

/// Hertz as kilohertz without trailing zeros, as in `44.1` or `48`.
pub fn kilohertz(hertz: u32) -> String {
    (f64::from(hertz) / 1000.0).to_string()
}

/// The parts that are not empty, separated by a middle dot.
pub fn join(parts: impl IntoIterator<Item = String>) -> String {
    let parts: Vec<String> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    parts.join(" · ")
}

pub fn track_count(count: usize) -> String {
    fl!("track-count", count = count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_pads_and_adds_hours() {
        assert_eq!(clock(Duration::ZERO), "0:00");
        assert_eq!(clock(Duration::from_millis(187_900)), "3:07");
        assert_eq!(clock(Duration::from_secs(3765)), "1:02:45");
    }

    #[test]
    fn kilohertz_drops_trailing_zeros() {
        assert_eq!(kilohertz(44_100), "44.1");
        assert_eq!(kilohertz(48_000), "48");
        assert_eq!(kilohertz(22_050), "22.05");
    }

    #[test]
    fn join_skips_empty_parts() {
        assert_eq!(join(["a".into(), String::new(), "b".into()]), "a · b");
    }
}
