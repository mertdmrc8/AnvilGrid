use ahash::RandomState;
use std::hash::{BuildHasher, Hash, Hasher};

/// Zero-duplication UTF-8 string interning pool.
/// All unique strings are packed contiguously into a single `Vec<u8>`.
/// An open-addressed hash table maps string slices -> `u32` IDs without duplicating strings.
#[derive(Clone, Debug)]
pub struct StringPool {
    data: Vec<u8>,
    /// Byte offsets into `data`. Length is `count + 1`, with `offsets[0] == 0`.
    offsets: Vec<u64>,
    /// Open-addressed hash table storing `id + 1` (0 = empty slot).
    table: Vec<u32>,
    hasher: RandomState,
}

impl Default for StringPool {
    fn default() -> Self {
        Self::with_capacity(1024, 16 * 1024)
    }
}

impl StringPool {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(unique_strings: usize, bytes: usize) -> Self {
        let cap = (unique_strings.next_power_of_two() * 2).max(2048);
        let mut offsets = Vec::with_capacity(unique_strings + 1);
        offsets.push(0);
        Self {
            data: Vec::with_capacity(bytes),
            offsets,
            table: vec![0u32; cap],
            hasher: RandomState::new(),
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.offsets.len().saturating_sub(1)
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub fn get(&self, id: u32) -> &str {
        let idx = id as usize;
        if idx + 1 >= self.offsets.len() {
            return "";
        }
        let start = self.offsets[idx] as usize;
        let end = self.offsets[idx + 1] as usize;
        // Safety: we only push valid UTF-8 `&str` bytes into `self.data`.
        unsafe { std::str::from_utf8_unchecked(&self.data[start..end]) }
    }

    #[inline]
    fn hash_str(&self, s: &str) -> u64 {
        let mut h = self.hasher.build_hasher();
        s.hash(&mut h);
        h.finish()
    }

    pub fn lookup(&self, s: &str) -> Option<u32> {
        let mask = self.table.len() - 1;
        let mut slot = (self.hash_str(s) as usize) & mask;
        loop {
            let entry = self.table[slot];
            if entry == 0 {
                return None;
            }
            let id = entry - 1;
            if self.get(id) == s {
                return Some(id);
            }
            slot = (slot + 1) & mask;
        }
    }

    pub fn intern(&mut self, s: &str) -> u32 {
        // Grow table if load factor > 0.65
        if (self.len() + 1) * 10 >= self.table.len() * 6 {
            self.rehash();
        }
        let mask = self.table.len() - 1;
        let mut slot = (self.hash_str(s) as usize) & mask;
        loop {
            let entry = self.table[slot];
            if entry == 0 {
                let id = self.len() as u32;
                self.data.extend_from_slice(s.as_bytes());
                self.offsets.push(self.data.len() as u64);
                self.table[slot] = id + 1;
                return id;
            }
            let id = entry - 1;
            if self.get(id) == s {
                return id;
            }
            slot = (slot + 1) & mask;
        }
    }

    fn rehash(&mut self) {
        let new_cap = (self.table.len() * 2).max(2048);
        let mut new_table = vec![0u32; new_cap];
        let mask = new_cap - 1;
        let count = self.len();
        for id in 0..count {
            let start = self.offsets[id] as usize;
            let end = self.offsets[id + 1] as usize;
            let s = unsafe { std::str::from_utf8_unchecked(&self.data[start..end]) };
            let mut slot = (self.hash_str(s) as usize) & mask;
            while new_table[slot] != 0 {
                slot = (slot + 1) & mask;
            }
            new_table[slot] = (id as u32) + 1;
        }
        self.table = new_table;
    }

    pub fn heap_bytes(&self) -> usize {
        self.data.capacity()
            + self.offsets.capacity() * std::mem::size_of::<u64>()
            + self.table.capacity() * std::mem::size_of::<u32>()
    }
}
