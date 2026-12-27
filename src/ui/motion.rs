// SPDX-License-Identifier: GPL-3.0-only

//! Movements that start and end gently, and the position in a song between two reports of it.

use std::time::{Duration, Instant};

/// After a longer time without a frame, a movement goes on from where it was. Slow computers need
/// some time for a frame, and must not fall behind the music.
const LONGEST_FRAME: Duration = Duration::from_millis(100);
/// The time for the first frame of a movement.
const FIRST_FRAME: Duration = Duration::from_millis(16);
/// The position is never guessed further than this from the last report.
const LONGEST_GUESS: Duration = Duration::from_millis(600);
/// A report this close to the guess corrects it little by little, so that nothing jumps.
const SMALL_ERROR: f32 = 0.15;
const CORRECTION: f32 = 0.3;

/// The time since the last frame, for a movement.
pub fn frame(last: Option<Instant>, now: Instant) -> f32 {
    last.map_or(FIRST_FRAME, |last| {
        now.saturating_duration_since(last).min(LONGEST_FRAME)
    })
    .as_secs_f32()
}

/// A spring that does not swing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spring {
    pub value: f32,
    /// Per second.
    pub speed: f32,
}

impl Spring {
    pub fn resting(value: f32) -> Self {
        Self { value, speed: 0.0 }
    }

    /// Moves for `time` seconds. It covers nine tenths of the way in four divided by `stiffness`,
    /// in seconds.
    pub fn step(&mut self, target: f32, stiffness: f32, time: f32) {
        let distance = self.value - target;
        let push = self.speed + stiffness * distance;
        let decay = (-stiffness * time).exp();
        self.value = target + (distance + push * time) * decay;
        self.speed = (self.speed - stiffness * push * time) * decay;
    }

    /// Comes to rest if it is this close and slow. Returns whether it still moves.
    pub fn settle(&mut self, target: f32, close: f32, slow: f32) -> bool {
        let moving = (self.value - target).abs() > close || self.speed.abs() > slow;
        if !moving {
            *self = Self::resting(target);
        }
        moving
    }
}

/// Where the song is, as last reported.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Playhead {
    pub position: Duration,
    pub playing: bool,
}

/// Goes on between the reports, which only come a few times a second.
#[derive(Debug, Default)]
pub struct Clock {
    reported: Playhead,
    /// The position at a moment, in seconds.
    since: Option<(Instant, f32)>,
}

impl Clock {
    /// The position now, in seconds.
    pub fn at(&mut self, playhead: Playhead, now: Instant) -> f32 {
        let guess = self.since.map(|(since, position)| {
            let passed = if self.reported.playing {
                now.saturating_duration_since(since).min(LONGEST_GUESS)
            } else {
                Duration::ZERO
            };
            position + passed.as_secs_f32()
        });
        if self.reported == playhead
            && let Some(guess) = guess
        {
            return guess;
        }
        let reported = playhead.position.as_secs_f32();
        let position = match guess {
            // Only started or stopped, so the report is an old one.
            Some(guess) if self.reported.position == playhead.position => guess,
            Some(guess) if (reported - guess).abs() < SMALL_ERROR => {
                guess + (reported - guess) * CORRECTION
            }
            _ => reported,
        };
        self.reported = playhead;
        self.since = Some((now, position));
        position
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn springs_start_and_end_gently() {
        let mut spring = Spring::default();
        let mut steps = Vec::new();
        for _ in 0..200 {
            let before = spring.value;
            spring.step(1.0, 11.0, 0.016);
            steps.push(spring.value - before);
            if !spring.settle(1.0, 0.001, 0.01) {
                break;
            }
        }
        assert_eq!(spring, Spring::resting(1.0));
        assert!(steps.iter().all(|step| *step >= 0.0), "no swinging");
        let largest = steps.iter().copied().fold(0.0, f32::max);
        assert!(steps[0] < largest / 2.0 && steps[steps.len() - 1] < largest / 10.0);
    }

    #[test]
    fn the_clock_goes_on_between_reports() {
        let start = Instant::now();
        let mut clock = Clock::default();
        let playing = |position| Playhead {
            position: ms(position),
            playing: true,
        };
        let close = |a: f32, b: f32| assert!((a - b).abs() < 0.001, "{a} instead of {b}");
        close(clock.at(playing(5000), start), 5.0);
        close(clock.at(playing(5000), start + ms(100)), 5.1);
        // A little off, which must not show.
        close(clock.at(playing(5200), start + ms(250)), 5.235);
        // Reports stopped coming.
        close(clock.at(playing(5200), start + ms(9000)), 5.835);
        // Elsewhere in the song.
        close(clock.at(playing(90_000), start + ms(9010)), 90.0);
        let paused = Playhead {
            playing: false,
            ..playing(90_000)
        };
        close(clock.at(paused, start + ms(9110)), 90.1);
        close(clock.at(paused, start + ms(20_000)), 90.1);
        close(clock.at(playing(90_000), start + ms(20_000)), 90.1);
        close(clock.at(playing(90_000), start + ms(20_100)), 90.2);
    }
}
