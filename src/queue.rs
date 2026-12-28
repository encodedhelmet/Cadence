// SPDX-License-Identifier: GPL-3.0-only

//! The play queue: what plays next, in which order, and what played before.

use crate::model::{RepeatMode, TrackId};
use rand::rngs::StdRng;
use rand::seq::SliceRandom;
use std::collections::HashSet;

/// How many played entries `previous` can retrace.
const HISTORY_LIMIT: usize = 10_000;

/// A queued track. The key tells apart two entries for the same track.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    key: u64,
    track: TrackId,
}

/// What `Queue::remove` took out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removed {
    Nothing,
    Other,
    /// The current entry, and maybe others. The next one that is left is current now, if there is
    /// one.
    Current,
}

#[derive(Debug)]
pub struct Queue {
    /// Entries as they were queued.
    original: Vec<Entry>,
    /// The same entries in play order. Equal to `original` unless shuffled.
    order: Vec<Entry>,
    /// Index of the current entry in `order`.
    position: Option<usize>,
    /// Keys of the entries played before the current one, latest last.
    history: Vec<u64>,
    shuffle: bool,
    next_key: u64,
    rng: StdRng,
}

impl Default for Queue {
    fn default() -> Self {
        Self::with_rng(rand::make_rng())
    }
}

impl Queue {
    fn with_rng(rng: StdRng) -> Self {
        Self {
            original: Vec::new(),
            order: Vec::new(),
            position: None,
            history: Vec::new(),
            shuffle: false,
            next_key: 0,
            rng,
        }
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// Index of the current entry in play order.
    pub fn position(&self) -> Option<usize> {
        self.position
    }

    pub fn current(&self) -> Option<&TrackId> {
        self.position
            .and_then(|i| self.order.get(i))
            .map(|entry| &entry.track)
    }

    /// Key of the current entry, to `return_to` it later.
    pub fn current_key(&self) -> Option<u64> {
        self.position.map(|i| self.order[i].key)
    }

    /// Tracks in play order.
    pub fn tracks(&self) -> impl Iterator<Item = &TrackId> {
        self.order.iter().map(|entry| &entry.track)
    }

    /// Tracks in the order they were queued.
    pub fn original_tracks(&self) -> impl Iterator<Item = &TrackId> {
        self.original.iter().map(|entry| &entry.track)
    }

    /// Replaces the queue and makes `start` current. Without a `start`, that is the first entry,
    /// or a random one when shuffling.
    pub fn set(&mut self, tracks: impl IntoIterator<Item = TrackId>, start: Option<usize>) {
        self.clear();
        self.original = self.entries(tracks);
        self.order = self.original.clone();
        if self.order.is_empty() {
            return;
        }
        if self.shuffle {
            match start.filter(|i| *i < self.order.len()) {
                Some(start) => {
                    self.order.swap(0, start);
                    self.order[1..].shuffle(&mut self.rng);
                }
                None => self.order.shuffle(&mut self.rng),
            }
            self.position = Some(0);
        } else {
            self.position = Some(start.unwrap_or(0).min(self.order.len() - 1));
        }
    }

    pub fn clear(&mut self) {
        self.original.clear();
        self.order.clear();
        self.history.clear();
        self.position = None;
    }

    /// Turning shuffle on puts the current entry first and the others after it in random order.
    /// Turning it off returns to the order the tracks were queued in, at the current entry.
    pub fn set_shuffle(&mut self, shuffle: bool) {
        if self.shuffle == shuffle {
            return;
        }
        self.shuffle = shuffle;
        let current = self.position.map(|i| self.order[i].key);
        self.order.clone_from(&self.original);
        self.position = current.and_then(|key| self.index_of(key));
        if shuffle {
            match self.position {
                Some(i) => {
                    self.order.swap(0, i);
                    self.order[1..].shuffle(&mut self.rng);
                    self.position = Some(0);
                }
                None => self.order.shuffle(&mut self.rng),
            }
        }
    }

    /// Moves to the next entry, wrapping around unless `repeat` is off. Returns false, leaving the
    /// queue as it was, when there is none.
    ///
    /// An entry that could not be played should not be `record`ed, or `previous` would run into it.
    pub fn advance(&mut self, repeat: RepeatMode, record: bool) -> bool {
        if self.order.is_empty() {
            return false;
        }
        let Some(position) = self.position else {
            self.position = Some(0);
            return true;
        };
        let last = position + 1 >= self.order.len();
        if last && repeat == RepeatMode::Off {
            return false;
        }
        if record {
            self.record(position);
        }
        if last {
            self.start_cycle(&self.order[position].track.clone());
        } else {
            self.position = Some(position + 1);
        }
        true
    }

    /// Moves back to the entry that played before this one. Returns false when there is none.
    pub fn previous(&mut self, repeat: RepeatMode) -> bool {
        while let Some(key) = self.history.pop() {
            let Some(index) = self.index_of(key) else {
                continue; // Removed since.
            };
            match self.position {
                Some(position) if self.shuffle && index != position => {
                    // Keep it right before the current entry, so that going forward again leads
                    // back here and the entries not played yet all stay ahead.
                    let entry = self.order.remove(index);
                    let target = if index < position {
                        position - 1
                    } else {
                        position
                    };
                    self.order.insert(target, entry);
                    self.position = Some(target);
                }
                _ => self.position = Some(index),
            }
            return true;
        }
        match self.position {
            Some(0) if repeat == RepeatMode::All && !self.shuffle && self.order.len() > 1 => {
                self.position = Some(self.order.len() - 1);
                true
            }
            Some(position) if position > 0 => {
                self.position = Some(position - 1);
                true
            }
            _ => false,
        }
    }

    /// Undoes going back from the entry with this key. Returns false if it was removed since.
    pub fn return_to(&mut self, key: u64) -> bool {
        let index = self.index_of(key);
        if index.is_some() {
            self.position = index;
        }
        index.is_some()
    }

    /// Makes the entry at `index` in play order current. When shuffling, it is brought forward to
    /// follow the current entry, so that no unplayed entry is skipped.
    pub fn jump(&mut self, index: usize) -> bool {
        if index >= self.order.len() {
            return false;
        }
        let Some(position) = self.position else {
            if self.shuffle {
                let entry = self.order.remove(index);
                self.order.insert(0, entry);
                self.position = Some(0);
            } else {
                self.position = Some(index);
            }
            return true;
        };
        if index == position {
            return true;
        }
        self.record(position);
        if self.shuffle {
            let entry = self.order.remove(index);
            let target = if index < position {
                position
            } else {
                position + 1
            };
            self.order.insert(target, entry);
            self.position = Some(target);
        } else {
            self.position = Some(index);
        }
        true
    }

    /// Makes the entry at `index` in play order current, passing over those before it.
    pub fn skip_to(&mut self, index: usize) -> bool {
        if index >= self.order.len() {
            return false;
        }
        if let Some(position) = self.position.filter(|position| *position != index) {
            self.record(position);
        }
        self.position = Some(index);
        true
    }

    /// Index in play order of the first entry that is still to come.
    pub fn upcoming(&self) -> usize {
        self.position.map_or(0, |position| position + 1)
    }

    /// Puts the entries still to come in another random order. This turns shuffle on, so that
    /// turning it off returns to the order the tracks were queued in.
    pub fn reshuffle(&mut self) {
        self.shuffle = true;
        let start = self.upcoming();
        let before = self.order[start..].to_vec();
        self.order[start..].shuffle(&mut self.rng);
        // With few entries, chance often leaves them as they were.
        if self.order[start..] == before && !before.is_empty() {
            self.order[start..].rotate_left(1);
        }
    }

    /// Inserts tracks right after the current one, in this order.
    pub fn play_next(&mut self, tracks: impl IntoIterator<Item = TrackId>) {
        let entries = self.entries(tracks);
        let (in_order, in_original) = match self.position {
            Some(i) => {
                let key = self.order[i].key;
                let original = self.original.iter().position(|e| e.key == key);
                (i + 1, original.map_or(self.original.len(), |i| i + 1))
            }
            None => (0, 0),
        };
        self.order.splice(in_order..in_order, entries.clone());
        self.original.splice(in_original..in_original, entries);
    }

    /// Adds tracks at the end.
    pub fn enqueue(&mut self, tracks: impl IntoIterator<Item = TrackId>) {
        let entries = self.entries(tracks);
        self.order.extend(entries.iter().cloned());
        self.original.extend(entries);
    }

    /// Removes the entries at these indexes in play order.
    pub fn remove(&mut self, indexes: &[usize], repeat: RepeatMode) -> Removed {
        let indexes: HashSet<usize> = indexes
            .iter()
            .copied()
            .filter(|index| *index < self.order.len())
            .collect();
        if indexes.is_empty() {
            return Removed::Nothing;
        }
        let current = self.position.filter(|position| indexes.contains(position));
        let last = current.map(|position| self.order[position].track.clone());
        // If the current entry goes, this is where the next one that is left moves to.
        self.position = self
            .position
            .map(|position| position - indexes.iter().filter(|index| **index < position).count());
        let keys: HashSet<u64> = indexes.iter().map(|index| self.order[*index].key).collect();
        self.order.retain(|entry| !keys.contains(&entry.key));
        self.original.retain(|entry| !keys.contains(&entry.key));
        let Some(last) = last else {
            return Removed::Other;
        };
        if self.position == Some(self.order.len()) {
            if self.order.is_empty() || repeat == RepeatMode::Off {
                self.position = None;
            } else {
                self.start_cycle(&last);
            }
        }
        Removed::Current
    }

    /// Goes back to the start, in a new random order when shuffling. `last` has just played, so
    /// it does not come first if anything else can.
    fn start_cycle(&mut self, last: &TrackId) {
        if self.shuffle {
            self.order.shuffle(&mut self.rng);
            if self.order[0].track == *last {
                let others: Vec<usize> = (1..self.order.len())
                    .filter(|i| self.order[*i].track != *last)
                    .collect();
                if !others.is_empty() {
                    let other = others[rand::RngExt::random_range(&mut self.rng, 0..others.len())];
                    self.order.swap(0, other);
                }
            }
        }
        self.position = Some(0);
    }

    fn record(&mut self, position: usize) {
        if self.history.len() >= HISTORY_LIMIT {
            self.history.drain(..HISTORY_LIMIT / 2);
        }
        self.history.push(self.order[position].key);
    }

    fn index_of(&self, key: u64) -> Option<usize> {
        self.order.iter().position(|entry| entry.key == key)
    }

    fn entries(&mut self, tracks: impl IntoIterator<Item = TrackId>) -> Vec<Entry> {
        tracks.into_iter().map(|track| self.entry(track)).collect()
    }

    fn entry(&mut self, track: TrackId) -> Entry {
        self.next_key += 1;
        Entry {
            key: self.next_key,
            track,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use std::path::Path;

    fn id(n: usize) -> TrackId {
        Path::new(&format!("/{n}")).into()
    }

    fn queue(n: usize, shuffle: bool, start: Option<usize>, seed: u64) -> Queue {
        let mut queue = Queue::with_rng(StdRng::seed_from_u64(seed));
        queue.set_shuffle(shuffle);
        queue.set((0..n).map(id), start);
        queue
    }

    fn current(queue: &Queue) -> TrackId {
        queue.current().expect("a current track").clone()
    }

    fn listing(queue: &Queue) -> Vec<TrackId> {
        queue.tracks().cloned().collect()
    }

    fn ids(ns: &[usize]) -> Vec<TrackId> {
        ns.iter().copied().map(id).collect()
    }

    #[test]
    fn plays_in_order_and_stops() {
        let mut q = queue(3, false, Some(1), 0);
        assert_eq!(current(&q), id(1));
        assert!(q.advance(RepeatMode::Off, true));
        assert_eq!(current(&q), id(2));
        assert!(!q.advance(RepeatMode::Off, true));
        assert_eq!(current(&q), id(2));
        // The refused step left no trace in the history.
        assert!(q.previous(RepeatMode::Off));
        assert_eq!(current(&q), id(1));
        // Before the starting point there is no history, only the list.
        assert!(q.previous(RepeatMode::Off));
        assert_eq!(current(&q), id(0));
        assert!(!q.previous(RepeatMode::Off));
    }

    #[test]
    fn empty_queue_goes_nowhere() {
        let mut q = queue(0, true, None, 0);
        assert!(!q.advance(RepeatMode::All, true));
        assert!(!q.previous(RepeatMode::All));
        assert!(!q.jump(0));
        assert_eq!(q.remove(&[0], RepeatMode::All), Removed::Nothing);
        q.set_shuffle(false);
        assert_eq!(q.current(), None);
    }

    #[test]
    fn repeat_all_wraps_both_ways() {
        let mut q = queue(3, false, None, 0);
        assert!(q.previous(RepeatMode::All));
        assert_eq!(current(&q), id(2));
        assert!(q.advance(RepeatMode::All, true));
        assert_eq!(current(&q), id(0));
        assert!(q.previous(RepeatMode::All));
        assert_eq!(current(&q), id(2));
    }

    #[test]
    fn shuffle_is_a_permutation() {
        for seed in 0..50 {
            let mut q = queue(20, true, Some(7), seed);
            assert_eq!(current(&q), id(7));
            let mut played = HashSet::from([current(&q)]);
            while q.advance(RepeatMode::Off, true) {
                assert!(played.insert(current(&q)), "repeated a track");
            }
            assert_eq!(played.len(), 20);
        }
    }

    #[test]
    fn shuffle_start_varies() {
        let starts: HashSet<_> = (0..50)
            .map(|s| current(&queue(20, true, None, s)))
            .collect();
        assert!(starts.len() > 5);
    }

    #[test]
    fn repeat_all_reshuffles_without_back_to_back() {
        for seed in 0..100 {
            let mut q = queue(4, true, None, seed);
            let mut last = current(&q);
            let mut orders = HashSet::new();
            for _ in 0..10 {
                let mut played = HashSet::from([current(&q)]);
                orders.insert(listing(&q));
                for _ in 1..4 {
                    assert!(q.advance(RepeatMode::All, true));
                    assert_ne!(current(&q), last);
                    last = current(&q);
                    played.insert(last.clone());
                }
                assert_eq!(played.len(), 4);
                assert!(q.advance(RepeatMode::All, true));
                assert_ne!(current(&q), last, "same track across the cycle boundary");
                last = current(&q);
            }
            assert!(orders.len() > 1);
        }
    }

    #[test]
    fn cycle_boundary_considers_duplicates() {
        for seed in 0..100 {
            let mut q = Queue::with_rng(StdRng::seed_from_u64(seed));
            q.set_shuffle(true);
            q.set([id(1), id(1), id(1), id(2)], None);
            while q.position() != Some(3) {
                q.advance(RepeatMode::All, true);
            }
            let last = current(&q);
            q.advance(RepeatMode::All, true);
            assert_ne!(current(&q), last);
        }
    }

    #[test]
    fn single_track_repeats() {
        let mut q = queue(1, true, None, 0);
        assert!(q.advance(RepeatMode::All, true));
        assert_eq!(current(&q), id(0));
    }

    #[test]
    fn toggling_shuffle_keeps_the_current_track() {
        for seed in 0..20 {
            let mut q = queue(10, false, Some(4), seed);
            q.set_shuffle(true);
            assert_eq!((q.position(), current(&q)), (Some(0), id(4)));
            assert_eq!(listing(&q).into_iter().collect::<HashSet<_>>().len(), 10);
            q.advance(RepeatMode::Off, true);
            q.advance(RepeatMode::Off, true);
            let playing = current(&q);
            q.set_shuffle(false);
            assert_eq!(current(&q), playing);
            assert_eq!(listing(&q), (0..10).map(id).collect::<Vec<_>>());
        }
    }

    #[test]
    fn previous_retraces_what_played() {
        for shuffle in [false, true] {
            for seed in 0..50 {
                let mut q = queue(8, shuffle, Some(2), seed);
                let mut played = vec![current(&q)];
                for step in 0..30 {
                    if step % 5 == 3 {
                        let target = (step * 7 + seed as usize) % 8;
                        if Some(target) == q.position() {
                            continue;
                        }
                        q.jump(target);
                    } else {
                        q.advance(RepeatMode::All, true);
                    }
                    played.push(current(&q));
                }
                played.pop();
                while let Some(expected) = played.pop() {
                    assert!(q.previous(RepeatMode::All));
                    assert_eq!(current(&q), expected);
                }
            }
        }
    }

    #[test]
    fn retracing_across_a_cycle_loses_no_track() {
        for seed in 0..50 {
            let mut q = queue(6, true, None, seed);
            for _ in 0..6 {
                q.advance(RepeatMode::All, true);
            }
            let first = current(&q);
            q.previous(RepeatMode::All);
            q.advance(RepeatMode::All, true);
            assert_eq!(current(&q), first);
            // Only the track that was retraced to counts as played besides this one.
            let mut played = HashSet::from([current(&q)]);
            while q.advance(RepeatMode::Off, true) {
                assert!(played.insert(current(&q)));
            }
            assert_eq!(played.len(), 5);
        }
    }

    #[test]
    fn jumping_while_shuffled_skips_nothing() {
        let mut q = queue(10, true, None, 3);
        let mut played = HashSet::from([current(&q)]);
        q.jump(6);
        played.insert(current(&q));
        while q.advance(RepeatMode::Off, true) {
            assert!(played.insert(current(&q)));
        }
        assert_eq!(played.len(), 10);
    }

    #[test]
    fn skipping_passes_over_entries() {
        for shuffle in [false, true] {
            let mut q = queue(6, shuffle, Some(0), 3);
            let order = listing(&q);
            assert!(!q.skip_to(6));
            assert!(q.skip_to(3));
            assert_eq!((current(&q), q.upcoming()), (order[3].clone(), 4));
            assert_eq!(listing(&q), order);
            // Back to where the user skipped from, and forward again.
            assert!(q.previous(RepeatMode::Off));
            assert_eq!(current(&q), order[0]);
            if shuffle {
                assert!(q.advance(RepeatMode::Off, true));
                assert_eq!(current(&q), order[3]);
            }
        }
    }

    #[test]
    fn reshuffling_only_moves_what_is_to_come() {
        for shuffle in [false, true] {
            for seed in 0..50 {
                let mut q = queue(5, shuffle, Some(0), seed);
                q.advance(RepeatMode::Off, true);
                q.advance(RepeatMode::Off, true);
                let before = listing(&q);
                q.reshuffle();
                let after = listing(&q);
                assert_eq!(after[..3], before[..3]);
                assert_eq!(current(&q), before[2]);
                // Only two are left, so the other order is the only change there can be.
                assert_eq!(after[3..], [before[4].clone(), before[3].clone()]);
                q.set_shuffle(false);
                assert_eq!(listing(&q), ids(&[0, 1, 2, 3, 4]));
                assert_eq!(current(&q), before[2]);
            }
        }
        let mut q = queue(1, false, None, 0);
        q.reshuffle();
        assert_eq!(listing(&q), ids(&[0]));
        Queue::default().reshuffle();
    }

    #[test]
    fn unrecorded_entries_are_not_retraced() {
        let mut q = queue(3, false, None, 0);
        q.advance(RepeatMode::Off, true);
        q.advance(RepeatMode::Off, false);
        assert_eq!(current(&q), id(2));
        q.previous(RepeatMode::Off);
        assert_eq!(current(&q), id(0));
    }

    #[test]
    fn several_tracks_are_added_in_order() {
        let mut q = queue(3, false, Some(1), 0);
        q.play_next(ids(&[7, 8, 9]));
        q.enqueue(ids(&[5, 6]));
        assert_eq!(listing(&q), ids(&[0, 1, 7, 8, 9, 2, 5, 6]));
        let mut q = queue(0, false, None, 0);
        q.play_next(ids(&[1, 2]));
        assert_eq!(listing(&q), ids(&[1, 2]));
    }

    #[test]
    fn several_entries_are_removed_at_once() {
        let mut q = queue(6, false, Some(3), 0);
        assert_eq!(q.remove(&[4, 0, 0, 99], RepeatMode::Off), Removed::Other);
        assert_eq!((listing(&q), current(&q)), (ids(&[1, 2, 3, 5]), id(3)));
        // On with the next one that is left.
        let mut q = queue(6, false, Some(2), 0);
        assert_eq!(q.remove(&[3, 0, 2], RepeatMode::Off), Removed::Current);
        assert_eq!((listing(&q), current(&q)), (ids(&[1, 4, 5]), id(4)));
        // None is left after it.
        assert_eq!(q.remove(&[1, 2], RepeatMode::All), Removed::Current);
        assert_eq!(current(&q), id(1));
        assert_eq!(q.remove(&[0], RepeatMode::All), Removed::Current);
        assert!(q.is_empty() && q.current().is_none());
        assert_eq!(q.remove(&[], RepeatMode::All), Removed::Nothing);
        let mut q = queue(3, false, Some(1), 0);
        assert_eq!(q.remove(&[1, 2], RepeatMode::Off), Removed::Current);
        assert_eq!((listing(&q), q.current()), (ids(&[0]), None));
        // Shuffled, they also leave the order they were queued in.
        let mut q = queue(6, true, Some(2), 0);
        let left: Vec<_> = listing(&q).drain(3..).collect();
        assert_eq!(q.remove(&[1, 0, 2], RepeatMode::Off), Removed::Current);
        assert_eq!((listing(&q), current(&q)), (left.clone(), left[0].clone()));
        q.set_shuffle(false);
        assert_eq!(q.len(), 3);
        assert!(listing(&q).is_sorted());
    }

    #[test]
    fn play_next_and_enqueue() {
        let mut q = queue(3, false, Some(1), 0);
        q.play_next([id(9)]);
        q.enqueue([id(0)]);
        assert_eq!(listing(&q), ids(&[0, 1, 9, 2, 0]));
        assert_eq!(current(&q), id(1));

        for seed in 0..20 {
            let mut q = queue(5, true, Some(3), seed);
            q.play_next([id(9)]);
            q.enqueue([id(8)]);
            assert_eq!(listing(&q)[1], id(9));
            assert_eq!(listing(&q)[6], id(8));
            q.set_shuffle(false);
            assert_eq!(listing(&q), ids(&[0, 1, 2, 3, 9, 4, 8]));
            assert_eq!(current(&q), id(3));
        }

        let mut q = Queue::default();
        q.play_next([id(1)]);
        q.enqueue([id(2)]);
        assert_eq!(q.current(), None);
        assert!(q.advance(RepeatMode::Off, true));
        assert_eq!(current(&q), id(1));
    }

    #[test]
    fn removing_entries() {
        let mut q = queue(4, false, Some(2), 0);
        assert_eq!(q.remove(&[0], RepeatMode::Off), Removed::Other);
        assert_eq!((q.position(), current(&q)), (Some(1), id(2)));
        assert_eq!(q.remove(&[1], RepeatMode::Off), Removed::Current);
        assert_eq!(current(&q), id(3));
        assert_eq!(q.remove(&[9], RepeatMode::Off), Removed::Nothing);
        assert_eq!(q.remove(&[1], RepeatMode::Off), Removed::Current);
        assert_eq!((q.current(), q.len()), (None, 1));

        let mut q = queue(3, false, Some(2), 0);
        assert_eq!(q.remove(&[2], RepeatMode::All), Removed::Current);
        assert_eq!(current(&q), id(0));
    }

    #[test]
    fn removing_while_shuffled_survives_unshuffling() {
        for seed in 0..20 {
            let mut q = queue(6, true, None, seed);
            q.advance(RepeatMode::Off, true);
            let removed = current(&q);
            let next = listing(&q)[2].clone();
            assert_eq!(q.remove(&[1], RepeatMode::Off), Removed::Current);
            assert_eq!(current(&q), next);
            q.set_shuffle(false);
            assert_eq!(current(&q), next);
            let expected: Vec<_> = (0..6).map(id).filter(|t| *t != removed).collect();
            assert_eq!(listing(&q), expected);
            // The removed entry is gone from the history too.
            while q.previous(RepeatMode::Off) {
                assert_ne!(current(&q), removed);
            }
        }
    }
}
