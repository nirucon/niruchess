//! The transposition table: a fixed array of entries indexed by the low
//! bits of the zobrist key, depth-preferred with aging.
use cozy_chess::Move;

pub const EXACT: u8 = 0;
pub const LOWER: u8 = 1;
pub const UPPER: u8 = 2;

#[derive(Clone, Copy, Default)]
pub struct Entry {
    pub key: u64,
    pub mv: u16,
    pub score: i16,
    pub depth: i8,
    pub flag: u8,
    pub age: u8,
}

pub struct Table {
    entries: Vec<Entry>,
    mask: usize,
    pub age: u8,
}

impl Table {
    /// A table of about `mb` megabytes (rounded down to a power of two).
    pub fn new(mb: usize) -> Self {
        let want = (mb.max(1) * 1024 * 1024) / std::mem::size_of::<Entry>();
        let mut n = 1usize;
        while n * 2 <= want {
            n *= 2;
        }
        Table {
            entries: vec![Entry::default(); n],
            mask: n - 1,
            age: 0,
        }
    }

    pub fn clear(&mut self) {
        self.entries.iter_mut().for_each(|e| *e = Entry::default());
        self.age = 0;
    }

    pub fn probe(&self, key: u64) -> Option<Entry> {
        let e = self.entries[key as usize & self.mask];
        (e.key == key && e.key != 0).then_some(e)
    }

    pub fn store(&mut self, key: u64, mv: u16, score: i32, depth: i32, flag: u8) {
        let age = self.age;
        let slot = &mut self.entries[key as usize & self.mask];
        if slot.key != key && slot.age == age && i32::from(slot.depth) > depth + 2 {
            return;
        }
        let mv = if mv == 0 && slot.key == key {
            slot.mv
        } else {
            mv
        };
        *slot = Entry {
            key,
            mv,
            score: score.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
            depth: depth.clamp(-1, 127) as i8,
            flag,
            age,
        };
    }
}

/// A move packed in 16 bits: from (6), to (6), promotion (3, 0 = none).
pub fn pack(mv: Move) -> u16 {
    let p = match mv.promotion {
        None => 0,
        Some(p) => p as u16 + 1,
    };
    (mv.from as u16) | ((mv.to as u16) << 6) | (p << 12)
}
