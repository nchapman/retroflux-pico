//! Sparse, deterministic guest handle allocation. Reservations are monotonic
//! between collections, but only materialized objects need to be swept.
use super::{Id, Object};
use serde::{Deserialize, Serialize};

#[derive(Default, Deserialize)]
#[serde(from = "Vec<Id>")]
pub(super) struct Handles {
    words: Vec<u64>,
    cursor: usize,
    end: usize,
}

// Keep the original descending free-list wire format. Never trust the saved
// free list: validation reconstructs occupancy from the actual heap instead.
impl From<Vec<Id>> for Handles {
    fn from(_: Vec<Id>) -> Self {
        Self::default()
    }
}
impl Serialize for Handles {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(
            (0..self.end)
                .rev()
                .filter(|&i| self.words[i / 64] & (1 << (i % 64)) == 0),
        )
    }
}
impl Handles {
    pub fn rebuild(objects: &[Object]) -> Self {
        let mut slots = Self::default();
        for (i, o) in objects.iter().enumerate() {
            if !matches!(o, Object::Free) {
                slots.mark(i);
            }
        }
        slots.rewind();
        slots
    }
    #[inline]
    pub fn contains(&self, id: Id) -> bool {
        id < self.end && self.words[id / 64] & (1 << (id % 64)) != 0
    }
    #[inline]
    pub fn mark(&mut self, id: Id) -> bool {
        let index = id / 64;
        if index >= self.words.len() {
            self.words.resize(index + 1, 0);
        }
        let bit = 1 << (id % 64);
        let fresh = self.words[index] & bit == 0;
        self.words[index] |= bit;
        self.end = self.end.max(id + 1);
        fresh
    }
    #[inline]
    fn skip_live(&mut self) {
        while self.cursor < self.end {
            let bits = self.words[self.cursor / 64] | ((1u64 << (self.cursor % 64)) - 1);
            self.cursor = (self.cursor & !63) + bits.trailing_ones() as usize;
            if bits != u64::MAX {
                break;
            }
        }
    }
    #[inline(always)]
    pub fn reserve(&mut self) -> Id {
        let id = self.cursor;
        self.cursor += 1;
        self.skip_live();
        id
    }
    fn rewind(&mut self) {
        self.cursor = 0;
        self.skip_live();
    }
    // Even if every remaining slot below end is occupied, these reservations
    // cannot trigger collection in the middle of a fused guest call.
    pub fn room_for(&self, count: usize) -> bool {
        self.end.max(self.cursor) + count < 100_000
    }
    pub fn full(&self) -> bool {
        self.cursor >= 100_000 && self.cursor >= self.end
    }
    pub fn low_space(&self) -> bool {
        self.end >= 100_000
            && self.end
                - self
                    .words
                    .iter()
                    .map(|w| w.count_ones() as usize)
                    .sum::<usize>()
                < 4096
    }
    pub fn sweep(&mut self, mut live: Self, objects: &mut Vec<Object>) {
        for (i, word) in self.words.iter().enumerate() {
            let mut dead = *word & !live.words.get(i).copied().unwrap_or_default();
            while dead != 0 {
                let id = i * 64 + dead.trailing_zeros() as usize;
                objects[id] = Object::Free;
                dead &= dead - 1;
            }
        }
        objects.truncate(live.end);
        live.rewind();
        *self = live;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sweep_reuses_holes_across_full_words_in_guest_order() {
        let mut objects: Vec<_> = (0..200).map(|_| Object::empty_table()).collect();
        let mut slots = Handles::rebuild(&objects);
        let mut live = Handles::default();
        for id in 0..193 {
            if !matches!(id, 1 | 63 | 64 | 191) {
                assert!(live.mark(id));
                assert!(!live.mark(id));
            }
        }
        slots.sweep(live, &mut objects);
        assert_eq!(objects.len(), 193);
        assert_eq!(serde_json::to_string(&slots).unwrap(), "[191,64,63,1]");
        let mut rebuilt = Handles::rebuild(&objects);
        for expected in [1, 63, 64, 191, 193, 194] {
            assert_eq!(slots.reserve(), expected);
            assert_eq!(rebuilt.reserve(), expected);
        }
    }
}
