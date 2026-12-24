use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fmt::Write;

use crate::bitmask::BitMask;
use crate::string_pool::StringPool;
use crate::style::{CellStyle, NumberFormat};

/// Owned cell value for API boundaries, editing, and Undo logs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CellValue {
    Empty,
    Int(i64),
    Float(f64),
    Date(f64),
    Bool(bool),
    Text(String),
    Error(String),
}

impl CellValue {
    pub fn is_empty(&self) -> bool {
        matches!(self, CellValue::Empty)
    }

    /// Parses user input the way MS Excel does (numbers, booleans, dates, or text).
    pub fn parse_user_input(raw: &str) -> Self {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return CellValue::Empty;
        }
        if trimmed.eq_ignore_ascii_case("TRUE") || trimmed.eq_ignore_ascii_case("DOĞRU") {
            return CellValue::Bool(true);
        }
        if trimmed.eq_ignore_ascii_case("FALSE") || trimmed.eq_ignore_ascii_case("YANLIŞ") {
            return CellValue::Bool(false);
        }
        if let Ok(v) = trimmed.parse::<i64>() {
            return CellValue::Int(v);
        }
        if let Ok(v) = trimmed.parse::<f64>() {
            if v.is_finite() {
                return CellValue::Float(v);
            }
        }
        // Turkish decimal comma support (e.g. "123,45" without multiple commas)
        if trimmed.contains(',') && !trimmed.contains('.') {
            let normalized = trimmed.replace(',', ".");
            if let Ok(v) = normalized.parse::<f64>() {
                if v.is_finite() {
                    return CellValue::Float(v);
                }
            }
        }
        CellValue::Text(raw.to_string())
    }
}

/// Compact 16-byte tagged cell used only for heterogeneous (`Mixed`) columns.
#[derive(Clone, Copy, Debug)]
pub enum CompactValue {
    Empty,
    Int(i64),
    Float(f64),
    Date(f64),
    Bool(bool),
    Text(u32),
    Error(u32),
}

/// Typed columnar storage.
/// Homogeneous columns avoid per-cell enum tags entirely:
/// - 1M text cells = 4 MB (`Vec<u32>`) + 125 KB validity mask
/// - 1M float/int cells = 8 MB + 125 KB validity mask
#[derive(Clone, Debug)]
pub enum ColumnData {
    Empty { len: usize },
    Int { values: Vec<i64>, valid: BitMask },
    Float { values: Vec<f64>, valid: BitMask },
    Date { values: Vec<f64>, valid: BitMask },
    Bool { values: BitMask, valid: BitMask },
    Text { ids: Vec<u32>, valid: BitMask },
    Mixed { values: Vec<CompactValue> },
}

impl Default for ColumnData {
    fn default() -> Self {
        ColumnData::Empty { len: 0 }
    }
}

impl ColumnData {
    pub fn new_empty(len: usize) -> Self {
        ColumnData::Empty { len }
    }

    #[inline]
    pub fn len(&self) -> usize {
        match self {
            ColumnData::Empty { len } => *len,
            ColumnData::Int { values, .. } => values.len(),
            ColumnData::Float { values, .. } => values.len(),
            ColumnData::Date { values, .. } => values.len(),
            ColumnData::Bool { valid, .. } => valid.len(),
            ColumnData::Text { ids, .. } => ids.len(),
            ColumnData::Mixed { values } => values.len(),
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn resize_empty(&mut self, new_len: usize) {
        let cur = self.len();
        if new_len <= cur {
            return;
        }
        match self {
            ColumnData::Empty { len } => *len = new_len,
            ColumnData::Int { values, valid } => {
                values.resize(new_len, 0);
                valid.resize(new_len, false);
            }
            ColumnData::Float { values, valid } | ColumnData::Date { values, valid } => {
                values.resize(new_len, 0.0);
                valid.resize(new_len, false);
            }
            ColumnData::Bool { values, valid } => {
                values.resize(new_len, false);
                valid.resize(new_len, false);
            }
            ColumnData::Text { ids, valid } => {
                ids.resize(new_len, 0);
                valid.resize(new_len, false);
            }
            ColumnData::Mixed { values } => {
                values.resize(new_len, CompactValue::Empty);
            }
        }
    }

    #[inline]
    pub fn is_cell_empty(&self, row: usize) -> bool {
        if row >= self.len() {
            return true;
        }
        match self {
            ColumnData::Empty { .. } => true,
            ColumnData::Int { valid, .. }
            | ColumnData::Float { valid, .. }
            | ColumnData::Date { valid, .. }
            | ColumnData::Bool { valid, .. }
            | ColumnData::Text { valid, .. } => !valid.get(row),
            ColumnData::Mixed { values } => matches!(values[row], CompactValue::Empty),
        }
    }

    #[inline]
    pub fn get_numeric(&self, row: usize) -> Option<f64> {
        if row >= self.len() {
            return None;
        }
        match self {
            ColumnData::Int { values, valid } if valid.get(row) => Some(values[row] as f64),
            ColumnData::Float { values, valid } | ColumnData::Date { values, valid }
                if valid.get(row) =>
            {
                Some(values[row])
            }
            ColumnData::Mixed { values } => match values[row] {
                CompactValue::Int(v) => Some(v as f64),
                CompactValue::Float(v) | CompactValue::Date(v) => Some(v),
                _ => None,
            },
            _ => None,
        }
    }

    #[inline]
    pub fn get_text_id(&self, row: usize) -> Option<u32> {
        if row >= self.len() {
            return None;
        }
        match self {
            ColumnData::Text { ids, valid } if valid.get(row) => Some(ids[row]),
            ColumnData::Mixed { values } => match values[row] {
                CompactValue::Text(id) | CompactValue::Error(id) => Some(id),
                _ => None,
            },
            _ => None,
        }
    }

    /// Sıfır bellek tahsisli (`String` klonlamasız) kompakt hücre okuması — hızlı Undo için.
    #[inline]
    pub fn get_compact(&self, row: usize) -> CompactValue {
        if row >= self.len() {
            return CompactValue::Empty;
        }
        match self {
            ColumnData::Empty { .. } => CompactValue::Empty,
            ColumnData::Int { values, valid } => {
                if valid.get(row) {
                    CompactValue::Int(values[row])
                } else {
                    CompactValue::Empty
                }
            }
            ColumnData::Float { values, valid } => {
                if valid.get(row) {
                    CompactValue::Float(values[row])
                } else {
                    CompactValue::Empty
                }
            }
            ColumnData::Date { values, valid } => {
                if valid.get(row) {
                    CompactValue::Date(values[row])
                } else {
                    CompactValue::Empty
                }
            }
            ColumnData::Bool { values, valid } => {
                if valid.get(row) {
                    CompactValue::Bool(values.get(row))
                } else {
                    CompactValue::Empty
                }
            }
            ColumnData::Text { ids, valid } => {
                if valid.get(row) {
                    CompactValue::Text(ids[row])
                } else {
                    CompactValue::Empty
                }
            }
            ColumnData::Mixed { values } => values[row],
        }
    }

    /// Kompakt değeri `StringPool` araması yapmadan doğrudan yazar (hızlı Undo geri yükleme).
    pub fn set_compact(&mut self, row: usize, val: CompactValue) {
        if row >= self.len() {
            self.resize_empty(row + 1);
        }
        match val {
            CompactValue::Empty => match self {
                ColumnData::Empty { .. } => {}
                ColumnData::Int { valid, .. }
                | ColumnData::Float { valid, .. }
                | ColumnData::Date { valid, .. }
                | ColumnData::Bool { valid, .. }
                | ColumnData::Text { valid, .. } => valid.set(row, false),
                ColumnData::Mixed { values } => values[row] = CompactValue::Empty,
            },
            CompactValue::Text(id) => self.set_text_id(row, id),
            CompactValue::Error(id) => {
                self.promote_to_mixed();
                if let ColumnData::Mixed { values } = self {
                    values[row] = CompactValue::Error(id);
                }
            }
            CompactValue::Int(v) => {
                let mut dummy = StringPool::with_capacity(1, 0);
                self.set_cell(row, CellValue::Int(v), &mut dummy);
            }
            CompactValue::Float(v) => {
                let mut dummy = StringPool::with_capacity(1, 0);
                self.set_cell(row, CellValue::Float(v), &mut dummy);
            }
            CompactValue::Date(v) => {
                let mut dummy = StringPool::with_capacity(1, 0);
                self.set_cell(row, CellValue::Date(v), &mut dummy);
            }
            CompactValue::Bool(v) => {
                let mut dummy = StringPool::with_capacity(1, 0);
                self.set_cell(row, CellValue::Bool(v), &mut dummy);
            }
        }
    }

    pub fn get_owned(&self, row: usize, pool: &StringPool) -> CellValue {
        if row >= self.len() {
            return CellValue::Empty;
        }
        match self {
            ColumnData::Empty { .. } => CellValue::Empty,
            ColumnData::Int { values, valid } => {
                if valid.get(row) {
                    CellValue::Int(values[row])
                } else {
                    CellValue::Empty
                }
            }
            ColumnData::Float { values, valid } => {
                if valid.get(row) {
                    CellValue::Float(values[row])
                } else {
                    CellValue::Empty
                }
            }
            ColumnData::Date { values, valid } => {
                if valid.get(row) {
                    CellValue::Date(values[row])
                } else {
                    CellValue::Empty
                }
            }
            ColumnData::Bool { values, valid } => {
                if valid.get(row) {
                    CellValue::Bool(values.get(row))
                } else {
                    CellValue::Empty
                }
            }
            ColumnData::Text { ids, valid } => {
                if valid.get(row) {
                    CellValue::Text(pool.get(ids[row]).to_string())
                } else {
                    CellValue::Empty
                }
            }
            ColumnData::Mixed { values } => match values[row] {
                CompactValue::Empty => CellValue::Empty,
                CompactValue::Int(v) => CellValue::Int(v),
                CompactValue::Float(v) => CellValue::Float(v),
                CompactValue::Date(v) => CellValue::Date(v),
                CompactValue::Bool(v) => CellValue::Bool(v),
                CompactValue::Text(id) => CellValue::Text(pool.get(id).to_string()),
                CompactValue::Error(id) => CellValue::Error(pool.get(id).to_string()),
            },
        }
    }

    /// Formats a cell into `out` without allocating a new `String` (hot path for 60 FPS UI grid).
    pub fn format_into(
        &self,
        row: usize,
        pool: &StringPool,
        style: Option<&CellStyle>,
        out: &mut String,
    ) {
        out.clear();
        if row >= self.len() {
            return;
        }
        let num_fmt = style.map(|s| &s.num_fmt);
        match self {
            ColumnData::Empty { .. } => {}
            ColumnData::Int { values, valid } => {
                if valid.get(row) {
                    format_number(values[row] as f64, Some(values[row]), num_fmt, out);
                }
            }
            ColumnData::Float { values, valid } => {
                if valid.get(row) {
                    format_number(values[row], None, num_fmt, out);
                }
            }
            ColumnData::Date { values, valid } => {
                if valid.get(row) {
                    format_excel_date(values[row], num_fmt, out);
                }
            }
            ColumnData::Bool { values, valid } => {
                if valid.get(row) {
                    out.push_str(if values.get(row) { "TRUE" } else { "FALSE" });
                }
            }
            ColumnData::Text { ids, valid } => {
                if valid.get(row) {
                    out.push_str(pool.get(ids[row]));
                }
            }
            ColumnData::Mixed { values } => match values[row] {
                CompactValue::Empty => {}
                CompactValue::Int(v) => format_number(v as f64, Some(v), num_fmt, out),
                CompactValue::Float(v) => format_number(v, None, num_fmt, out),
                CompactValue::Date(v) => format_excel_date(v, num_fmt, out),
                CompactValue::Bool(v) => out.push_str(if v { "TRUE" } else { "FALSE" }),
                CompactValue::Text(id) | CompactValue::Error(id) => out.push_str(pool.get(id)),
            },
        }
    }

    pub fn set_cell(&mut self, row: usize, val: CellValue, pool: &mut StringPool) {
        if row >= self.len() {
            self.resize_empty(row + 1);
        }
        match val {
            CellValue::Empty => match self {
                ColumnData::Empty { .. } => {}
                ColumnData::Int { valid, .. }
                | ColumnData::Float { valid, .. }
                | ColumnData::Date { valid, .. }
                | ColumnData::Bool { valid, .. }
                | ColumnData::Text { valid, .. } => valid.set(row, false),
                ColumnData::Mixed { values } => values[row] = CompactValue::Empty,
            },
            CellValue::Int(v) => match self {
                ColumnData::Empty { len } => {
                    let n = *len;
                    let mut values = vec![0i64; n];
                    let mut valid = BitMask::new_all_false(n);
                    values[row] = v;
                    valid.set(row, true);
                    *self = ColumnData::Int { values, valid };
                }
                ColumnData::Int { values, valid } => {
                    values[row] = v;
                    valid.set(row, true);
                }
                ColumnData::Float { values, valid } => {
                    values[row] = v as f64;
                    valid.set(row, true);
                }
                ColumnData::Mixed { values } => {
                    values[row] = CompactValue::Int(v);
                }
                _ => {
                    self.promote_to_mixed();
                    if let ColumnData::Mixed { values } = self {
                        values[row] = CompactValue::Int(v);
                    }
                }
            },
            CellValue::Float(v) => match self {
                ColumnData::Empty { len } => {
                    let n = *len;
                    let mut values = vec![0.0f64; n];
                    let mut valid = BitMask::new_all_false(n);
                    values[row] = v;
                    valid.set(row, true);
                    *self = ColumnData::Float { values, valid };
                }
                ColumnData::Int { .. } => {
                    self.promote_int_to_float();
                    if let ColumnData::Float { values, valid } = self {
                        values[row] = v;
                        valid.set(row, true);
                    }
                }
                ColumnData::Float { values, valid } => {
                    values[row] = v;
                    valid.set(row, true);
                }
                ColumnData::Mixed { values } => {
                    values[row] = CompactValue::Float(v);
                }
                _ => {
                    self.promote_to_mixed();
                    if let ColumnData::Mixed { values } = self {
                        values[row] = CompactValue::Float(v);
                    }
                }
            },
            CellValue::Date(v) => match self {
                ColumnData::Empty { len } => {
                    let n = *len;
                    let mut values = vec![0.0f64; n];
                    let mut valid = BitMask::new_all_false(n);
                    values[row] = v;
                    valid.set(row, true);
                    *self = ColumnData::Date { values, valid };
                }
                ColumnData::Date { values, valid } => {
                    values[row] = v;
                    valid.set(row, true);
                }
                ColumnData::Mixed { values } => {
                    values[row] = CompactValue::Date(v);
                }
                _ => {
                    self.promote_to_mixed();
                    if let ColumnData::Mixed { values } = self {
                        values[row] = CompactValue::Date(v);
                    }
                }
            },
            CellValue::Bool(v) => match self {
                ColumnData::Empty { len } => {
                    let n = *len;
                    let mut values = BitMask::new_all_false(n);
                    let mut valid = BitMask::new_all_false(n);
                    values.set(row, v);
                    valid.set(row, true);
                    *self = ColumnData::Bool { values, valid };
                }
                ColumnData::Bool { values, valid } => {
                    values.set(row, v);
                    valid.set(row, true);
                }
                ColumnData::Mixed { values } => {
                    values[row] = CompactValue::Bool(v);
                }
                _ => {
                    self.promote_to_mixed();
                    if let ColumnData::Mixed { values } = self {
                        values[row] = CompactValue::Bool(v);
                    }
                }
            },
            CellValue::Text(s) => {
                let id = pool.intern(&s);
                self.set_text_id(row, id);
            }
            CellValue::Error(s) => {
                let id = pool.intern(&s);
                self.promote_to_mixed();
                if let ColumnData::Mixed { values } = self {
                    values[row] = CompactValue::Error(id);
                }
            }
        }
    }

    /// Ultra-fast path for streaming XLSX/CSV readers when string is already interned.
    pub fn set_text_id(&mut self, row: usize, id: u32) {
        if row >= self.len() {
            self.resize_empty(row + 1);
        }
        match self {
            ColumnData::Empty { len } => {
                let n = *len;
                let mut ids = vec![0u32; n];
                let mut valid = BitMask::new_all_false(n);
                ids[row] = id;
                valid.set(row, true);
                *self = ColumnData::Text { ids, valid };
            }
            ColumnData::Text { ids, valid } => {
                ids[row] = id;
                valid.set(row, true);
            }
            ColumnData::Mixed { values } => {
                values[row] = CompactValue::Text(id);
            }
            _ => {
                self.promote_to_mixed();
                if let ColumnData::Mixed { values } = self {
                    values[row] = CompactValue::Text(id);
                }
            }
        }
    }

    fn promote_int_to_float(&mut self) {
        if let ColumnData::Int { values, valid } = std::mem::take(self) {
            let fvals: Vec<f64> = values.into_iter().map(|v| v as f64).collect();
            *self = ColumnData::Float {
                values: fvals,
                valid,
            };
        }
    }

    fn promote_to_mixed(&mut self) {
        if matches!(self, ColumnData::Mixed { .. }) {
            return;
        }
        let old = std::mem::take(self);
        let n = old.len();
        let mut out = Vec::with_capacity(n);
        match old {
            ColumnData::Empty { len } => out.resize(len, CompactValue::Empty),
            ColumnData::Int { values, valid } => {
                for (i, v) in values.into_iter().enumerate() {
                    out.push(if valid.get(i) {
                        CompactValue::Int(v)
                    } else {
                        CompactValue::Empty
                    });
                }
            }
            ColumnData::Float { values, valid } => {
                for (i, v) in values.into_iter().enumerate() {
                    out.push(if valid.get(i) {
                        CompactValue::Float(v)
                    } else {
                        CompactValue::Empty
                    });
                }
            }
            ColumnData::Date { values, valid } => {
                for (i, v) in values.into_iter().enumerate() {
                    out.push(if valid.get(i) {
                        CompactValue::Date(v)
                    } else {
                        CompactValue::Empty
                    });
                }
            }
            ColumnData::Bool { values, valid } => {
                for i in 0..valid.len() {
                    out.push(if valid.get(i) {
                        CompactValue::Bool(values.get(i))
                    } else {
                        CompactValue::Empty
                    });
                }
            }
            ColumnData::Text { ids, valid } => {
                for (i, id) in ids.into_iter().enumerate() {
                    out.push(if valid.get(i) {
                        CompactValue::Text(id)
                    } else {
                        CompactValue::Empty
                    });
                }
            }
            ColumnData::Mixed { values } => out = values,
        }
        *self = ColumnData::Mixed { values: out };
    }

    /// **THE 12 GB RAM KILLER**:
    /// Compacts this column **in-place** keeping only rows where `keep.get(row) == true`.
    /// Allocates 0 extra bytes and releases unused capacity back to the OS!
    pub fn compact_keep(&mut self, keep: &BitMask) {
        match self {
            ColumnData::Empty { len } => {
                let mut kept = 0usize;
                let n = (*len).min(keep.len());
                for i in 0..n {
                    if keep.get(i) {
                        kept += 1;
                    }
                }
                *len = kept;
            }
            ColumnData::Int { values, valid } => {
                compact_vec_in_place(values, keep);
                valid.compact_keep(keep);
            }
            ColumnData::Float { values, valid } | ColumnData::Date { values, valid } => {
                compact_vec_in_place(values, keep);
                valid.compact_keep(keep);
            }
            ColumnData::Bool { values, valid } => {
                values.compact_keep(keep);
                valid.compact_keep(keep);
            }
            ColumnData::Text { ids, valid } => {
                compact_vec_in_place(ids, keep);
                valid.compact_keep(keep);
            }
            ColumnData::Mixed { values } => {
                compact_vec_in_place(values, keep);
            }
        }
    }

    /// Reorders rows according to `perm` (`new[i] = old[perm[i]]`).
    /// Only one column is reordered at a time so peak RAM overhead is 1 column (~8 MB for 1M rows).
    pub fn reorder(&mut self, perm: &[u32]) {
        match self {
            ColumnData::Empty { len } => *len = perm.len(),
            ColumnData::Int { values, valid } => {
                let mut next = Vec::with_capacity(perm.len());
                for &idx in perm {
                    next.push(values[idx as usize]);
                }
                *values = next;
                valid.reorder(perm);
            }
            ColumnData::Float { values, valid } | ColumnData::Date { values, valid } => {
                let mut next = Vec::with_capacity(perm.len());
                for &idx in perm {
                    next.push(values[idx as usize]);
                }
                *values = next;
                valid.reorder(perm);
            }
            ColumnData::Bool { values, valid } => {
                values.reorder(perm);
                valid.reorder(perm);
            }
            ColumnData::Text { ids, valid } => {
                let mut next = Vec::with_capacity(perm.len());
                for &idx in perm {
                    next.push(ids[idx as usize]);
                }
                *ids = next;
                valid.reorder(perm);
            }
            ColumnData::Mixed { values } => {
                let mut next = Vec::with_capacity(perm.len());
                for &idx in perm {
                    next.push(values[idx as usize]);
                }
                *values = next;
            }
        }
    }

    pub fn insert_empty_row(&mut self, at_row: usize) {
        let n = self.len();
        if at_row >= n {
            self.resize_empty(at_row + 1);
            return;
        }
        match self {
            ColumnData::Empty { len } => *len += 1,
            ColumnData::Int { values, valid } => {
                values.insert(at_row, 0);
                valid.insert(at_row, false);
            }
            ColumnData::Float { values, valid } | ColumnData::Date { values, valid } => {
                values.insert(at_row, 0.0);
                valid.insert(at_row, false);
            }
            ColumnData::Bool { values, valid } => {
                values.insert(at_row, false);
                valid.insert(at_row, false);
            }
            ColumnData::Text { ids, valid } => {
                ids.insert(at_row, 0);
                valid.insert(at_row, false);
            }
            ColumnData::Mixed { values } => {
                values.insert(at_row, CompactValue::Empty);
            }
        }
    }

    /// Excel-compatible ordering: Numbers < Text < Booleans < Errors < Empty (blanks always last).
    pub fn compare_rows(&self, a: usize, b: usize, pool: &StringPool, ascending: bool) -> Ordering {
        let a_empty = self.is_cell_empty(a);
        let b_empty = self.is_cell_empty(b);
        if a_empty && b_empty {
            return Ordering::Equal;
        }
        if a_empty {
            return Ordering::Greater; // Blanks always sink to bottom in Excel sort
        }
        if b_empty {
            return Ordering::Less;
        }

        let ord = match self {
            ColumnData::Empty { .. } => Ordering::Equal,
            ColumnData::Int { values, .. } => values[a].cmp(&values[b]),
            ColumnData::Float { values, .. } | ColumnData::Date { values, .. } => {
                values[a].total_cmp(&values[b])
            }
            ColumnData::Bool { values, .. } => values.get(a).cmp(&values.get(b)),
            ColumnData::Text { ids, .. } => {
                if ids[a] == ids[b] {
                    Ordering::Equal
                } else {
                    pool.get(ids[a])
                        .to_lowercase()
                        .cmp(&pool.get(ids[b]).to_lowercase())
                }
            }
            ColumnData::Mixed { values } => compare_compact(values[a], values[b], pool),
        };
        if ascending {
            ord
        } else {
            ord.reverse()
        }
    }

    pub fn heap_bytes(&self) -> usize {
        match self {
            ColumnData::Empty { .. } => 0,
            ColumnData::Int { values, valid } => {
                values.capacity() * std::mem::size_of::<i64>() + valid.heap_bytes()
            }
            ColumnData::Float { values, valid } | ColumnData::Date { values, valid } => {
                values.capacity() * std::mem::size_of::<f64>() + valid.heap_bytes()
            }
            ColumnData::Bool { values, valid } => values.heap_bytes() + valid.heap_bytes(),
            ColumnData::Text { ids, valid } => {
                ids.capacity() * std::mem::size_of::<u32>() + valid.heap_bytes()
            }
            ColumnData::Mixed { values } => {
                values.capacity() * std::mem::size_of::<CompactValue>()
            }
        }
    }
}

fn compact_vec_in_place<T: Copy>(v: &mut Vec<T>, keep: &BitMask) {
    let mut write_idx = 0usize;
    let n = v.len().min(keep.len());
    for read_idx in 0..n {
        if keep.get(read_idx) {
            if write_idx != read_idx {
                v[write_idx] = v[read_idx];
            }
            write_idx += 1;
        }
    }
    v.truncate(write_idx);
    // Toplu silme sonrası %6+ fazla kapasiteyi hemen işletim sistemine geri iade et
    if v.capacity() > v.len() + (v.len() / 16) + 4096 {
        v.shrink_to_fit();
    }
}

fn compare_compact(a: CompactValue, b: CompactValue, pool: &StringPool) -> Ordering {
    let rank = |v: CompactValue| -> u8 {
        match v {
            CompactValue::Int(_) | CompactValue::Float(_) | CompactValue::Date(_) => 0,
            CompactValue::Text(_) => 1,
            CompactValue::Bool(_) => 2,
            CompactValue::Error(_) => 3,
            CompactValue::Empty => 4,
        }
    };
    let ra = rank(a);
    let rb = rank(b);
    if ra != rb {
        return ra.cmp(&rb);
    }
    match (a, b) {
        (CompactValue::Int(x), CompactValue::Int(y)) => x.cmp(&y),
        (CompactValue::Int(x), CompactValue::Float(y) | CompactValue::Date(y)) => {
            (x as f64).total_cmp(&y)
        }
        (CompactValue::Float(x) | CompactValue::Date(x), CompactValue::Int(y)) => {
            x.total_cmp(&(y as f64))
        }
        (
            CompactValue::Float(x) | CompactValue::Date(x),
            CompactValue::Float(y) | CompactValue::Date(y),
        ) => x.total_cmp(&y),
        (CompactValue::Text(x), CompactValue::Text(y))
        | (CompactValue::Error(x), CompactValue::Error(y)) => {
            if x == y {
                Ordering::Equal
            } else {
                pool.get(x).to_lowercase().cmp(&pool.get(y).to_lowercase())
            }
        }
        (CompactValue::Bool(x), CompactValue::Bool(y)) => x.cmp(&y),
        _ => Ordering::Equal,
    }
}

fn format_number(val: f64, exact_int: Option<i64>, fmt: Option<&NumberFormat>, out: &mut String) {
    match fmt.unwrap_or(&NumberFormat::General) {
        NumberFormat::Integer => {
            format_grouped_number(val.round(), 0, '.', ',', out);
        }
        NumberFormat::Decimal2 => {
            format_grouped_number(val, 2, '.', ',', out);
        }
        NumberFormat::Percent => {
            let _ = write!(out, "{:.1}%", val * 100.0);
        }
        NumberFormat::CurrencyTry => {
            format_grouped_number(val, 2, '.', ',', out);
            out.push_str(" ₺");
        }
        NumberFormat::CurrencyUsd => {
            if val < 0.0 {
                out.push('-');
            }
            out.push('$');
            format_grouped_number(val.abs(), 2, ',', '.', out);
        }
        NumberFormat::DateIso | NumberFormat::DateTr => {
            format_excel_date(val, fmt, out);
        }
        NumberFormat::Custom(pattern) => {
            let s = format_with_excel_pattern(val, pattern);
            out.push_str(&s);
        }
        NumberFormat::General => {
            if let Some(i) = exact_int {
                let _ = write!(out, "{}", i);
            } else if val.fract() == 0.0 && val.abs() < 1e15 {
                let _ = write!(out, "{}", val as i64);
            } else {
                let _ = write!(out, "{}", val);
            }
        }
    }
}

/// Sayıyı binlik ayırıcı ve ondalık basamaklarla yazar (ör. `12.345,67` veya `12,345.67`).
fn format_grouped_number(
    val: f64,
    decimals: usize,
    thousands_sep: char,
    decimal_sep: char,
    out: &mut String,
) {
    if !val.is_finite() {
        let _ = write!(out, "{}", val);
        return;
    }
    let neg = val < 0.0;
    let abs = val.abs();
    let raw = format!("{:.*}", decimals, abs);
    let (int_part, frac_part) = match raw.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (raw.as_str(), None),
    };
    if neg {
        out.push('-');
    }
    let len = int_part.len();
    for (idx, ch) in int_part.chars().enumerate() {
        if idx > 0 && (len - idx) % 3 == 0 {
            out.push(thousands_sep);
        }
        out.push(ch);
    }
    if let Some(f) = frac_part {
        if decimals > 0 {
            out.push(decimal_sep);
            out.push_str(f);
        }
    }
}

/// Özel sayı biçim kodlarını (`"$"#,##0.00`, `#,##0.00 "₺"`, `0.0%`, `dd.mm.yyyy`, `yyyy-mm-dd`, `#,##0;(#,##0);"-"`)
/// gerçekçi biçimde biçimlendirir; hem hücre çizimi hem `TEXT()`/`METNEÇEVİR()` formülü tarafından kullanılır.
pub fn format_with_excel_pattern(val: f64, pattern: &str) -> String {
    let sections: Vec<&str> = pattern.split(';').map(|s| s.trim()).collect();
    let (section, eff_val, wrap_parens) = if val == 0.0 && sections.len() >= 3 {
        let z = sections[2];
        if !z.contains('#') && !z.contains('0') {
            return z.replace('"', "").replace('\\', "");
        }
        (z, 0.0, false)
    } else if val < 0.0 && sections.len() >= 2 {
        let neg_sec = sections[1];
        let parens = neg_sec.starts_with('(') && neg_sec.ends_with(')');
        let inner = if parens {
            &neg_sec[1..neg_sec.len() - 1]
        } else {
            neg_sec
        };
        (inner, val.abs(), parens)
    } else {
        (sections.first().copied().unwrap_or(pattern), val, false)
    };
    if section.is_empty() || section.eq_ignore_ascii_case("General") {
        let base = if eff_val.fract() == 0.0 && eff_val.abs() < 1e15 {
            format!("{}", eff_val as i64)
        } else {
            format!("{}", eff_val)
        };
        return if wrap_parens { format!("({})", base) } else { base };
    }

    let lower = section.to_lowercase();
    // Tarih/saat deseni mi?
    let has_date_tokens = (lower.contains("yy") || lower.contains("dd") || lower.contains("mm"))
        && !lower.contains('#')
        && !lower.contains('0');
    if has_date_tokens {
        let days = val.floor() as i64;
        if days >= 1 {
            let adjusted = if days >= 60 { days - 1 } else { days };
            if let Some(base) = chrono::NaiveDate::from_ymd_opt(1899, 12, 31) {
                if let Some(date) = base.checked_add_signed(chrono::Duration::days(adjusted)) {
                    let frac_secs = ((val - val.floor()).max(0.0) * 86_400.0).round() as u32;
                    let hh = (frac_secs / 3600) % 24;
                    let mm = (frac_secs % 3600) / 60;
                    let ss = frac_secs % 60;
                    if lower.contains("yyyy-mm-dd") {
                        return date.format("%Y-%m-%d").to_string();
                    } else if lower.contains("mm/dd/yyyy") {
                        return date.format("%m/%d/%Y").to_string();
                    } else if lower.contains("dd/mm/yyyy") {
                        return date.format("%d/%m/%Y").to_string();
                    } else if lower.contains("hh:mm") {
                        return format!("{} {:02}:{:02}:{:02}", date.format("%d.%m.%Y"), hh, mm, ss);
                    }
                    return date.format("%d.%m.%Y").to_string();
                }
            }
        }
    }

    // Yüzde deseni
    if section.contains('%') {
        let dec = section
            .split('.')
            .nth(1)
            .map(|p| p.chars().take_while(|c| *c == '0' || *c == '#').count())
            .unwrap_or(0);
        let pct = format!("{:.*}%", dec, eff_val * 100.0);
        return if wrap_parens { format!("({})", pct) } else { pct };
    }

    // Para birimi ve sayısal desen
    let clean = section.replace('"', "").replace('\\', "");
    let prefix_sym = if clean.contains('$') {
        "$"
    } else if clean.contains('€') && !clean.trim_end().ends_with('€') {
        "€"
    } else if clean.contains('£') {
        "£"
    } else {
        ""
    };
    let suffix_sym = if clean.contains('₺') || clean.contains("TL") {
        " ₺"
    } else if clean.trim_end().ends_with('€') {
        " €"
    } else {
        ""
    };
    let use_thousands = clean.contains(',');
    let dec = clean
        .split('.')
        .nth(1)
        .map(|p| p.chars().take_while(|c| *c == '0' || *c == '#').count())
        .unwrap_or(0);

    let mut out = String::with_capacity(24);
    if !prefix_sym.is_empty() {
        if eff_val < 0.0 {
            out.push('-');
        }
        out.push_str(prefix_sym);
        if use_thousands {
            format_grouped_number(eff_val.abs(), dec, ',', '.', &mut out);
        } else {
            let _ = write!(out, "{:.*}", dec, eff_val.abs());
        }
    } else {
        if use_thousands {
            let (tsep, dsep) = if suffix_sym.contains('₺') { ('.', ',') } else { (',', '.') };
            format_grouped_number(eff_val, dec, tsep, dsep, &mut out);
        } else {
            let _ = write!(out, "{:.*}", dec, eff_val);
        }
        out.push_str(suffix_sym);
    }
    if wrap_parens {
        format!("({})", out)
    } else {
        out
    }
}

/// Converts Excel 1900 serial date (including Excel's 1900-02-29 bug) to `dd.MM.yyyy` or `yyyy-MM-dd`.
pub fn format_excel_date(serial: f64, fmt: Option<&NumberFormat>, out: &mut String) {
    let days = serial.floor() as i64;
    if days < 1 {
        let _ = write!(out, "{}", serial);
        return;
    }
    // Excel epoch: 1899-12-30 (accounts for 1900 leap-year bug for serial >= 61)
    let adjusted = if days >= 60 { days - 1 } else { days };
    if let Some(base) = chrono::NaiveDate::from_ymd_opt(1899, 12, 31) {
        if let Some(date) = base.checked_add_signed(chrono::Duration::days(adjusted)) {
            match fmt {
                Some(NumberFormat::DateIso) => {
                    let _ = write!(out, "{}", date.format("%Y-%m-%d"));
                }
                _ => {
                    let _ = write!(out, "{}", date.format("%d.%m.%Y"));
                }
            }
            return;
        }
    }
    let _ = write!(out, "{}", serial);
}

/// Converts 0-based column index to Excel column letters (`0 -> "A"`, `25 -> "Z"`, `26 -> "AA"`).
pub fn col_index_to_letters(mut col: usize) -> String {
    let mut buf = Vec::with_capacity(4);
    loop {
        buf.push((b'A' + (col % 26) as u8) as char);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    buf.into_iter().rev().collect()
}

/// Parses Excel column letters (`"A" -> 0`, `"AA" -> 26`).
pub fn letters_to_col_index(s: &str) -> Option<usize> {
    let mut acc: usize = 0;
    let mut has_any = false;
    for b in s.bytes() {
        let upper = b.to_ascii_uppercase();
        if !upper.is_ascii_uppercase() {
            return None;
        }
        has_any = true;
        acc = acc.checked_mul(26)?.checked_add((upper - b'A') as usize + 1)?;
    }
    if has_any {
        Some(acc - 1)
    } else {
        None
    }
}

/// Parses an Excel A1 reference (e.g. `"B12"`, `"AA1048576"`) into `(row_0based, col_0based)`.
pub fn parse_a1_ref(s: &str) -> Option<(usize, usize)> {
    let s = s.trim();
    let split_idx = s.bytes().position(|b| b.is_ascii_digit())?;
    let col = letters_to_col_index(&s[..split_idx])?;
    let row_1based: usize = s[split_idx..].parse().ok()?;
    if row_1based == 0 {
        return None;
    }
    Some((row_1based - 1, col))
}
