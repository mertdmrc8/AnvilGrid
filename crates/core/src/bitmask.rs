/// Compact 1-bit-per-row mask backed by `Vec<u64>`.
/// 1,000,000 rows takes only ~125 KB of RAM.
#[derive(Clone, Debug, Default)]
pub struct BitMask {
    words: Vec<u64>,
    len: usize,
}

impl BitMask {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn new_all_false(len: usize) -> Self {
        let num_words = (len + 63) / 64;
        Self {
            words: vec![0u64; num_words],
            len,
        }
    }

    pub fn new_all_true(len: usize) -> Self {
        let num_words = (len + 63) / 64;
        let mut words = vec![u64::MAX; num_words];
        let rem = len % 64;
        if rem != 0 && !words.is_empty() {
            let last = words.len() - 1;
            words[last] = (1u64 << rem) - 1;
        }
        Self { words, len }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn get(&self, idx: usize) -> bool {
        if idx >= self.len {
            return false;
        }
        let word = idx >> 6;
        let bit = idx & 63;
        ((self.words[word] >> bit) & 1) != 0
    }

    #[inline]
    pub fn set(&mut self, idx: usize, val: bool) {
        if idx >= self.len {
            self.resize(idx + 1, false);
        }
        let word = idx >> 6;
        let bit = idx & 63;
        if val {
            self.words[word] |= 1u64 << bit;
        } else {
            self.words[word] &= !(1u64 << bit);
        }
    }

    #[inline]
    pub fn push(&mut self, val: bool) {
        let idx = self.len;
        let word = idx >> 6;
        if word >= self.words.len() {
            self.words.push(0);
        }
        self.len += 1;
        if val {
            self.words[word] |= 1u64 << (idx & 63);
        }
    }

    pub fn resize(&mut self, new_len: usize, fill: bool) {
        if new_len == self.len {
            return;
        }
        if new_len < self.len {
            let num_words = (new_len + 63) / 64;
            self.words.truncate(num_words);
            let rem = new_len % 64;
            if rem != 0 && !self.words.is_empty() {
                let last = self.words.len() - 1;
                self.words[last] &= (1u64 << rem) - 1;
            }
            self.len = new_len;
            return;
        }
        let old_len = self.len;
        let num_words = (new_len + 63) / 64;
        if fill {
            // Fill remaining bits in the previous last partial word
            let old_rem = old_len % 64;
            if old_rem != 0 && !self.words.is_empty() {
                let last = self.words.len() - 1;
                self.words[last] |= !((1u64 << old_rem) - 1);
            }
            self.words.resize(num_words, u64::MAX);
            let new_rem = new_len % 64;
            if new_rem != 0 && !self.words.is_empty() {
                let last = self.words.len() - 1;
                self.words[last] &= (1u64 << new_rem) - 1;
            }
        } else {
            self.words.resize(num_words, 0);
        }
        self.len = new_len;
    }

    pub fn count_ones(&self) -> usize {
        self.words.iter().map(|w| w.count_ones() as usize).sum()
    }

    pub fn and_in_place(&mut self, other: &BitMask) {
        let min_words = self.words.len().min(other.words.len());
        for i in 0..min_words {
            self.words[i] &= other.words[i];
        }
        for w in self.words.iter_mut().skip(min_words) {
            *w = 0;
        }
    }

    /// Compacts bits in-place keeping only indices where `keep.get(i)` is true.
    /// Zero extra heap allocation!
    pub fn compact_keep(&mut self, keep: &BitMask) {
        let mut write_idx = 0usize;
        let n = self.len.min(keep.len);
        for read_idx in 0..n {
            if keep.get(read_idx) {
                let v = self.get(read_idx);
                let word = write_idx >> 6;
                let bit = write_idx & 63;
                if v {
                    self.words[word] |= 1u64 << bit;
                } else {
                    self.words[word] &= !(1u64 << bit);
                }
                write_idx += 1;
            }
        }
        self.resize(write_idx, false);
        if self.words.capacity() > self.words.len() + (self.words.len() / 4) + 1024 {
            self.words.shrink_to_fit();
        }
    }

    /// Reorders bits according to permutation `perm` (`new[i] = old[perm[i]]`).
    pub fn reorder(&mut self, perm: &[u32]) {
        let mut out = BitMask::new_all_false(perm.len());
        for (new_i, &old_i) in perm.iter().enumerate() {
            if self.get(old_i as usize) {
                out.set(new_i, true);
            }
        }
        *self = out;
    }

    /// Inserts a bit at `pos`, shifting subsequent bits right by 1.
    pub fn insert(&mut self, pos: usize, val: bool) {
        let old_len = self.len;
        if pos >= old_len {
            self.resize(pos, false);
            self.push(val);
            return;
        }
        self.push(false);
        for i in (pos..old_len).rev() {
            let v = self.get(i);
            self.set(i + 1, v);
        }
        self.set(pos, val);
    }

    /// Inserts `count` zero bits at `pos` in a single pass, shifting subsequent bits right by `count`.
    pub fn insert_zeros(&mut self, pos: usize, count: usize) {
        if count == 0 {
            return;
        }
        let old_len = self.len;
        if pos >= old_len {
            self.resize(pos + count, false);
            return;
        }
        self.resize(old_len + count, false);
        for i in (pos..old_len).rev() {
            let v = self.get(i);
            self.set(i + count, v);
        }
        for i in pos..(pos + count) {
            self.set(i, false);
        }
    }

    pub fn heap_bytes(&self) -> usize {
        self.words.capacity() * std::mem::size_of::<u64>()
    }
}
