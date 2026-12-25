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

    /// Parses user input the way spreadsheets do (numbers, Turkish/international grouped numbers, booleans, or text).
    pub fn parse_user_input(raw: &str) -> Self {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return CellValue::Empty;
        }
        let low_tr = crate::lower_tr_str(trimmed);
        if low_tr == "true" || low_tr == "doğru" {
            return CellValue::Bool(true);
        }
        if low_tr == "false" || low_tr == "yanlış" {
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
        // Türkçe ondalık virgül desteği (ör. "123,45" — tek virgül, nokta yok)
        if trimmed.contains(',') && !trimmed.contains('.') {
            if trimmed.matches(',').count() == 1 {
                let normalized = trimmed.replace(',', ".");
                if let Ok(v) = normalized.parse::<f64>() {
                    if v.is_finite() {
                        return CellValue::Float(v);
                    }
                }
            } else if let Some(iv) = parse_strict_grouped_int(trimmed, ',') {
                return CellValue::Int(iv);
            }
        }
        // Çoklu noktalı binlik tamsayı (ör. "1.234.567" — tarih "12.05.2026" veya IP "1.2.3" hariç!)
        if trimmed.contains('.') && !trimmed.contains(',') && trimmed.matches('.').count() >= 2 {
            if let Some(iv) = parse_strict_grouped_int(trimmed, '.') {
                return CellValue::Int(iv);
            }
        }
        // Binlik + ondalık karma biçimler: Türkçe "1.234,56" ve Uluslararası "1,234.56"
        if trimmed.contains('.') && trimmed.contains(',') {
            if let Some(fv) = parse_strict_grouped_decimal(trimmed) {
                if fv.is_finite() {
                    return CellValue::Float(fv);
                }
            }
        }
        CellValue::Text(raw.to_string())
    }
}

fn validate_thousands_groups(int_part: &str, sep: char) -> bool {
    let mut parts = int_part.split(sep);
    let Some(first) = parts.next() else {
        return false;
    };
    if first.is_empty()
        || first.len() > 3
        || !first.bytes().all(|b| b.is_ascii_digit())
        || first.starts_with('0')
    {
        return false;
    }
    let mut group_count = 0usize;
    for g in parts {
        if g.len() != 3 || !g.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        group_count += 1;
    }
    group_count >= 1
}

fn parse_strict_grouped_int(s: &str, sep: char) -> Option<i64> {
    let (neg, body) = if let Some(rest) = s.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = s.strip_prefix('+') {
        (false, rest)
    } else {
        (false, s)
    };
    if !validate_thousands_groups(body, sep) {
        return None;
    }
    let compact: String = body.chars().filter(|&c| c != sep).collect();
    let mut v = compact.parse::<i64>().ok()?;
    if neg {
        v = v.checked_neg()?;
    }
    Some(v)
}

fn parse_strict_grouped_decimal(s: &str) -> Option<f64> {
    let (neg, body) = if let Some(rest) = s.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = s.strip_prefix('+') {
        (false, rest)
    } else {
        (false, s)
    };
    let last_dot = body.rfind('.')?;
    let last_comma = body.rfind(',')?;
    let (thou_sep, dec_sep, dec_idx) = if last_comma > last_dot {
        ('.', ',', last_comma)
    } else {
        (',', '.', last_dot)
    };
    let int_part = &body[..dec_idx];
    let frac_part = &body[dec_idx + dec_sep.len_utf8()..];
    if frac_part.is_empty() || !frac_part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if !validate_thousands_groups(int_part, thou_sep) {
        return None;
    }
    let mut norm = String::with_capacity(body.len() + 1);
    if neg {
        norm.push('-');
    }
    for ch in int_part.chars() {
        if ch != thou_sep {
            norm.push(ch);
        }
    }
    norm.push('.');
    norm.push_str(frac_part);
    norm.parse::<f64>().ok()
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
        self.insert_empty_rows(at_row, 1);
    }

    /// Inserts `count` empty rows at `at_row` using a single resize + copy_within pass.
    pub fn insert_empty_rows(&mut self, at_row: usize, count: usize) {
        if count == 0 {
            return;
        }
        let n = self.len();
        if at_row >= n {
            self.resize_empty(at_row + count);
            return;
        }
        match self {
            ColumnData::Empty { len } => *len += count,
            ColumnData::Int { values, valid } => {
                values.resize(n + count, 0);
                values.copy_within(at_row..n, at_row + count);
                values[at_row..at_row + count].fill(0);
                valid.insert_zeros(at_row, count);
            }
            ColumnData::Float { values, valid } | ColumnData::Date { values, valid } => {
                values.resize(n + count, 0.0);
                values.copy_within(at_row..n, at_row + count);
                values[at_row..at_row + count].fill(0.0);
                valid.insert_zeros(at_row, count);
            }
            ColumnData::Bool { values, valid } => {
                values.insert_zeros(at_row, count);
                valid.insert_zeros(at_row, count);
            }
            ColumnData::Text { ids, valid } => {
                ids.resize(n + count, 0);
                ids.copy_within(at_row..n, at_row + count);
                ids[at_row..at_row + count].fill(0);
                valid.insert_zeros(at_row, count);
            }
            ColumnData::Mixed { values } => {
                values.resize(n + count, CompactValue::Empty);
                values.copy_within(at_row..n, at_row + count);
                values[at_row..at_row + count].fill(CompactValue::Empty);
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
                    crate::sheet::cmp_tr_collation(pool.get(ids[a]), pool.get(ids[b]))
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
                crate::sheet::cmp_tr_collation(pool.get(x), pool.get(y))
            }
        }
        (CompactValue::Bool(x), CompactValue::Bool(y)) => x.cmp(&y),
        _ => Ordering::Equal,
    }
}

fn format_number(val: f64, exact_int: Option<i64>, fmt: Option<&NumberFormat>, out: &mut String) {
    let val = if val == 0.0 { 0.0 } else { val };
    match fmt.unwrap_or(&NumberFormat::General) {
        NumberFormat::Integer => {
            format_grouped_number(round_decimal_f64(val, 0, 0), 0, '.', ',', out);
        }
        NumberFormat::Decimal2 => {
            format_grouped_number(round_decimal_f64(val, 2, 0), 2, '.', ',', out);
        }
        NumberFormat::Percent => {
            let pct = round_decimal_f64(val * 100.0, 1, 0);
            let _ = write!(out, "{:.1}%", if pct == 0.0 { 0.0 } else { pct });
        }
        NumberFormat::CurrencyTry => {
            format_grouped_number(round_decimal_f64(val, 2, 0), 2, '.', ',', out);
            out.push_str(" ₺");
        }
        NumberFormat::CurrencyUsd => {
            let r = round_decimal_f64(val, 2, 0);
            if r < 0.0 {
                out.push('-');
            }
            out.push('$');
            format_grouped_number(r.abs(), 2, ',', '.', out);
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
            } else {
                format_general_float(val, out);
            }
        }
    }
}

/// Standart 15 anlamlı basamaklı ondalık yuvarlama (IEEE-754 ikili taşma artıklarını temizler).
/// `dir`: `0` = ROUND (yarımda sıfırdan uzağa), `1` = ROUNDUP (sıfırdan uzağa), `-1` = ROUNDDOWN (sıfıra doğru).
pub fn round_decimal_f64(n: f64, digits: i32, dir: i8) -> f64 {
    if !n.is_finite() || n == 0.0 {
        return if n == 0.0 { 0.0 } else { n };
    }
    if digits < -308 {
        return 0.0;
    }
    let neg = n.is_sign_negative();
    let abs = n.abs();

    // 15 anlamlı ondalık basamağa normalize et (Excel IEEE-754 ondalık snap kuralı)
    let sci = format!("{:.14e}", abs);
    let Some((mant_str, exp_str)) = sci.split_once('e') else {
        return n;
    };
    let Ok(mut exp) = exp_str.parse::<i32>() else {
        return n;
    };
    let mut digs: Vec<u8> = mant_str
        .bytes()
        .filter(|b| b.is_ascii_digit())
        .map(|b| b - b'0')
        .collect();
    if digs.is_empty() {
        return 0.0;
    }

    let keep_count = exp.saturating_add(digits).saturating_add(1);
    if keep_count >= digs.len() as i32 {
        // Tüm 15 anlamlı basamak hedef basamağın solunda/üstünde: 15 basamağa snap edilmiş değeri döndür
        let res = build_f64_from_digits(neg, &digs, exp);
        return if res == 0.0 { 0.0 } else { res };
    }

    if keep_count <= 0 {
        let round_up = match dir {
            0 => keep_count == 0 && digs[0] >= 5,
            1 => digs.iter().any(|&d| d != 0),
            _ => false,
        };
        if !round_up {
            return 0.0;
        }
        let target_exp = -digits;
        let s = if neg {
            format!("-1e{}", target_exp)
        } else {
            format!("1e{}", target_exp)
        };
        let res = s.parse::<f64>().unwrap_or(0.0);
        return if res == 0.0 { 0.0 } else { res };
    }

    let k = keep_count as usize;
    let round_up = match dir {
        0 => digs[k] >= 5,
        1 => digs[k..].iter().any(|&d| d != 0),
        _ => false,
    };

    digs.truncate(k);
    if round_up {
        let mut carry = true;
        for idx in (0..digs.len()).rev() {
            if digs[idx] < 9 {
                digs[idx] += 1;
                carry = false;
                break;
            } else {
                digs[idx] = 0;
            }
        }
        if carry {
            digs.insert(0, 1);
            exp += 1;
        }
    }

    let res = build_f64_from_digits(neg, &digs, exp);
    if res == 0.0 {
        0.0
    } else {
        res
    }
}

fn build_f64_from_digits(neg: bool, digs: &[u8], exp: i32) -> f64 {
    if digs.is_empty() || digs.iter().all(|&d| d == 0) {
        return 0.0;
    }
    let mut s = String::with_capacity(digs.len() + 12);
    if neg {
        s.push('-');
    }
    s.push((b'0' + digs[0]) as char);
    if digs.len() > 1 {
        s.push('.');
        for &d in &digs[1..] {
            s.push((b'0' + d) as char);
        }
    }
    let _ = write!(s, "e{}", exp);
    s.parse::<f64>().unwrap_or(0.0)
}

/// Herhangi bir `CellValue` değerini belirtilen `NumberFormat` ile gerçek tablo motoru biçimlendiricisinde metne çevirir.
pub fn format_cell_value_with_fmt(val: &CellValue, num_fmt: &NumberFormat) -> String {
    let mut out = String::with_capacity(32);
    match val {
        CellValue::Empty => {}
        CellValue::Int(i) => format_number(*i as f64, Some(*i), Some(num_fmt), &mut out),
        CellValue::Float(f) => format_number(*f, None, Some(num_fmt), &mut out),
        CellValue::Date(d) => format_excel_date(*d, Some(num_fmt), &mut out),
        CellValue::Bool(b) => out.push_str(if *b { "TRUE" } else { "FALSE" }),
        CellValue::Text(s) | CellValue::Error(s) => out.push_str(s),
    }
    out
}

/// Genel (`General`) sayı biçiminde `f64` değerini ikili kuyruk artıkları (`184959.49999999997`, `-1021.9000000000001`, `-0.0`)
/// olmadan temiz 15 anlamlı basamaklı ondalık olarak yazar.
pub fn format_general_float(val: f64, out: &mut String) {
    if !val.is_finite() {
        let _ = write!(out, "{}", val);
        return;
    }
    if val == 0.0 {
        out.push('0');
        return;
    }
    let neg = val.is_sign_negative();
    let abs = val.abs();
    let sci = format!("{:.14e}", abs);
    let Some((mant_str, exp_str)) = sci.split_once('e') else {
        let _ = write!(out, "{}", val);
        return;
    };
    let Ok(exp) = exp_str.parse::<i32>() else {
        let _ = write!(out, "{}", val);
        return;
    };
    let mut digs: Vec<u8> = mant_str
        .bytes()
        .filter(|b| b.is_ascii_digit())
        .map(|b| b - b'0')
        .collect();
    while digs.len() > 1 && *digs.last().unwrap() == 0 {
        digs.pop();
    }
    if digs.iter().all(|&d| d == 0) {
        out.push('0');
        return;
    }
    if neg {
        out.push('-');
    }
    // Çok büyük (>= 1e15) veya çok küçük (< 1e-5) sayılarda bilimsel gösterim kullan
    if exp >= 15 || exp < -5 {
        out.push((b'0' + digs[0]) as char);
        if digs.len() > 1 {
            out.push('.');
            for &d in &digs[1..] {
                out.push((b'0' + d) as char);
            }
        }
        let _ = write!(out, "E{:+03}", exp);
        return;
    }
    if exp >= 0 {
        let int_len = (exp as usize) + 1;
        if int_len >= digs.len() {
            for &d in &digs {
                out.push((b'0' + d) as char);
            }
            for _ in 0..(int_len - digs.len()) {
                out.push('0');
            }
        } else {
            for &d in &digs[..int_len] {
                out.push((b'0' + d) as char);
            }
            out.push('.');
            for &d in &digs[int_len..] {
                out.push((b'0' + d) as char);
            }
        }
    } else {
        out.push_str("0.");
        let leading_zeros = (-exp - 1) as usize;
        for _ in 0..leading_zeros {
            out.push('0');
        }
        for &d in &digs {
            out.push((b'0' + d) as char);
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
    format_grouped_number_padded(val, decimals, 1, thousands_sep, decimal_sep, true, out);
}

fn format_grouped_number_padded(
    val: f64,
    decimals: usize,
    min_int_digits: usize,
    thousands_sep: char,
    decimal_sep: char,
    use_thousands: bool,
    out: &mut String,
) {
    if !val.is_finite() {
        let _ = write!(out, "{}", val);
        return;
    }
    let rounded = round_decimal_f64(val, decimals as i32, 0);
    let neg = rounded.is_sign_negative() && rounded != 0.0;
    let abs = rounded.abs();
    let raw = format!("{:.*}", decimals, abs);
    let (raw_int, frac_part) = match raw.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (raw.as_str(), None),
    };
    let int_part = if raw_int.len() < min_int_digits {
        let mut padded = String::with_capacity(min_int_digits);
        for _ in 0..(min_int_digits - raw_int.len()) {
            padded.push('0');
        }
        padded.push_str(raw_int);
        padded
    } else {
        raw_int.to_string()
    };
    if neg {
        out.push('-');
    }
    let len = int_part.len();
    for (idx, ch) in int_part.chars().enumerate() {
        if use_thousands && idx > 0 && (len - idx) % 3 == 0 {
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

/// Özel sayı biçim kodlarını (`"$"#,##0.00`, `#,##0.00 "₺"`, `0.0%`, `dd.mm.yyyy`, `yyyy-mm-dd`,
/// `h:mm`, `mm:ss`, `dd.mm.yyyy hh:mm`, `[h]:mm:ss`, `#,##0;(#,##0);"-"`)
/// gerçekçi biçimde biçimlendirir; hem hücre çizimi hem `TEXT()`/`METNEÇEVİR()` formülü tarafından kullanılır.
pub fn format_with_excel_pattern(val: f64, pattern: &str) -> String {
    if !val.is_finite() {
        return format!("{}", val);
    }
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
        let mut base = String::new();
        format_general_float(eff_val, &mut base);
        return if wrap_parens { format!("({})", base) } else { base };
    }

    // Tarih / saat / tarih-saat / geçen süre deseni mi?
    if is_excel_datetime_pattern(section) {
        if let Some(formatted) = format_excel_datetime_pattern(val, section) {
            return formatted;
        }
        return format!("{}", val);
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
    let (int_pat, frac_pat) = match clean.split_once('.') {
        Some((ip, fp)) => (ip, Some(fp)),
        None => (clean.as_str(), None),
    };
    let min_int_zeros = int_pat.chars().filter(|&c| c == '0').count().max(1);
    let dec = frac_pat
        .map(|p| p.chars().take_while(|c| *c == '0' || *c == '#').count())
        .unwrap_or(0);

    let mut out = String::with_capacity(24);
    if !prefix_sym.is_empty() {
        let r = round_decimal_f64(eff_val, dec as i32, 0);
        if r < 0.0 {
            out.push('-');
        }
        out.push_str(prefix_sym);
        format_grouped_number_padded(
            r.abs(),
            dec,
            min_int_zeros,
            ',',
            '.',
            use_thousands,
            &mut out,
        );
    } else {
        let (tsep, dsep) = if suffix_sym.contains('₺') {
            ('.', ',')
        } else {
            (',', '.')
        };
        format_grouped_number_padded(
            eff_val,
            dec,
            min_int_zeros,
            tsep,
            dsep,
            use_thousands,
            &mut out,
        );
        out.push_str(suffix_sym);
    }
    if wrap_parens {
        format!("({})", out)
    } else {
        out
    }
}

/// Excel maksimum satır sınırı (`1_048_576`, satır `1..=1048576`).
pub const EXCEL_MAX_ROWS: usize = 1_048_576;
/// Excel maksimum sütun sınırı (`16_384`, sütun `A..=XFD`).
pub const EXCEL_MAX_COLS: usize = 16_384;

/// Verilen Excel sayı biçimi bölümünün tarih, saat veya tarih-saat deseni olup olmadığını belirler.
fn is_excel_datetime_pattern(section: &str) -> bool {
    let mut stripped = String::with_capacity(section.len());
    let mut has_elapsed_br = false;
    let chars: Vec<char> = section.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '"' {
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                i += 1;
            }
            i += 1;
            continue;
        }
        if ch == '\\' || ch == '_' || ch == '*' {
            i += 2;
            continue;
        }
        if ch == '[' {
            let start = i + 1;
            i += 1;
            while i < chars.len() && chars[i] != ']' {
                i += 1;
            }
            let br: String = chars[start..i.min(chars.len())]
                .iter()
                .collect::<String>()
                .to_ascii_lowercase();
            if matches!(br.as_str(), "h" | "hh" | "m" | "mm" | "s" | "ss") {
                has_elapsed_br = true;
            }
            i += 1;
            continue;
        }
        stripped.push(ch);
        i += 1;
    }
    if stripped.contains('#') || stripped.contains('%') {
        return false;
    }
    let low = stripped.to_ascii_lowercase();
    // Sayısal sıfır yalnızca saniye kesri (`s.0`, `ss.00`) olarak kabul edilir.
    if low.contains('0') {
        let mut ok_zeros = true;
        let bytes = low.as_bytes();
        for (idx, &b) in bytes.iter().enumerate() {
            if b == b'0' {
                // Geriye doğru `.` ve öncesinde `s` olmalı
                let mut j = idx;
                while j > 0 && bytes[j - 1] == b'0' {
                    j -= 1;
                }
                if !(j >= 2 && bytes[j - 1] == b'.' && bytes[j - 2] == b's') {
                    ok_zeros = false;
                    break;
                }
            }
        }
        if !ok_zeros {
            return false;
        }
    }
    has_elapsed_br
        || low.contains("yy")
        || low.contains("dd")
        || low.contains('h')
        || low.contains("ss")
        || low.contains(":m")
        || low.contains("m:")
        || low.contains(":s")
        || (low.contains('d') && low.contains('m'))
}

#[derive(Clone, Debug)]
enum DtTok {
    Year4,
    Year2,
    MonthOrMin(usize), // 1 = m, 2 = mm
    Day(usize),        // 1 = d, 2 = dd
    Hour(usize),       // 1 = h, 2 = hh
    Second(usize),     // 1 = s, 2 = ss
    Subsec(usize),     // .0, .00, .000 -> basamak sayısı
    ElapsedHour(usize),
    ElapsedMin(usize),
    ElapsedSec(usize),
    AmPm(bool),        // true = AM/PM, false = A/P
    Literal(String),
}

fn format_excel_datetime_pattern(val: f64, section: &str) -> Option<String> {
    if !val.is_finite() || val < 0.0 {
        return None;
    }
    let chars: Vec<char> = section.chars().collect();
    let n = chars.len();
    let mut tokens: Vec<DtTok> = Vec::new();
    let mut i = 0usize;
    let mut has_ampm = false;
    let mut has_date_part = false;
    let mut max_subsec_digits = 0usize;

    while i < n {
        let ch = chars[i];
        if ch == '"' {
            i += 1;
            let mut lit = String::new();
            while i < n && chars[i] != '"' {
                lit.push(chars[i]);
                i += 1;
            }
            if i < n {
                i += 1;
            }
            if !lit.is_empty() {
                tokens.push(DtTok::Literal(lit));
            }
            continue;
        }
        if ch == '\\' {
            if i + 1 < n {
                tokens.push(DtTok::Literal(chars[i + 1].to_string()));
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if ch == '_' || ch == '*' {
            i += 2;
            continue;
        }
        if ch == '[' {
            let start = i + 1;
            i += 1;
            while i < n && chars[i] != ']' {
                i += 1;
            }
            let br: String = chars[start..i.min(n)]
                .iter()
                .collect::<String>()
                .to_ascii_lowercase();
            if i < n {
                i += 1;
            }
            match br.as_str() {
                "h" => tokens.push(DtTok::ElapsedHour(1)),
                "hh" => tokens.push(DtTok::ElapsedHour(2)),
                "m" => tokens.push(DtTok::ElapsedMin(1)),
                "mm" => tokens.push(DtTok::ElapsedMin(2)),
                "s" => tokens.push(DtTok::ElapsedSec(1)),
                "ss" => tokens.push(DtTok::ElapsedSec(2)),
                _ => {} // [Red], [$-41F] vb. yoksay
            }
            continue;
        }

        // AM/PM veya A/P kontrolü
        if i + 5 <= n {
            let slice5: String = chars[i..i + 5].iter().collect();
            if slice5.eq_ignore_ascii_case("AM/PM") {
                has_ampm = true;
                tokens.push(DtTok::AmPm(true));
                i += 5;
                continue;
            }
        }
        if i + 3 <= n {
            let slice3: String = chars[i..i + 3].iter().collect();
            if slice3.eq_ignore_ascii_case("A/P") {
                has_ampm = true;
                tokens.push(DtTok::AmPm(false));
                i += 3;
                continue;
            }
        }

        let lc = ch.to_ascii_lowercase();
        if matches!(lc, 'y' | 'm' | 'd' | 'h' | 's') {
            let mut cnt = 1usize;
            while i + cnt < n && chars[i + cnt].to_ascii_lowercase() == lc {
                cnt += 1;
            }
            i += cnt;
            match lc {
                'y' => {
                    has_date_part = true;
                    if cnt >= 4 {
                        tokens.push(DtTok::Year4);
                    } else {
                        tokens.push(DtTok::Year2);
                    }
                }
                'd' => {
                    has_date_part = true;
                    tokens.push(DtTok::Day(cnt.min(2)));
                }
                'm' => {
                    tokens.push(DtTok::MonthOrMin(cnt.min(2)));
                }
                'h' => {
                    tokens.push(DtTok::Hour(cnt.min(2)));
                }
                's' => {
                    tokens.push(DtTok::Second(cnt.min(2)));
                    // Hemen ardından `.0` / `.00` / `.000` varsa saniye kesri olarak işle
                    if i + 1 < n && chars[i] == '.' && chars[i + 1] == '0' {
                        let mut zc = 0usize;
                        while i + 1 + zc < n && chars[i + 1 + zc] == '0' {
                            zc += 1;
                        }
                        let digits = zc.min(3);
                        max_subsec_digits = max_subsec_digits.max(digits);
                        tokens.push(DtTok::Subsec(digits));
                        i += 1 + zc;
                    }
                }
                _ => {}
            }
            continue;
        }

        tokens.push(DtTok::Literal(ch.to_string()));
        i += 1;
    }

    // `m`/`mm` tokenlerinin ay mı yoksa dakika mı olduğunu Excel kuralıyla çöz:
    // Hemen önceki tarih/saat tokeni Hour/ElapsedHour ise veya hemen sonraki Second/ElapsedSec ise DAKİKA, yoksa AY!
    let mut is_minute_tok = vec![false; tokens.len()];
    for idx in 0..tokens.len() {
        if matches!(tokens[idx], DtTok::MonthOrMin(_)) {
            let prev_is_hour = tokens[..idx]
                .iter()
                .rev()
                .find(|t| !matches!(t, DtTok::Literal(_)))
                .map(|t| matches!(t, DtTok::Hour(_) | DtTok::ElapsedHour(_)))
                .unwrap_or(false);
            let next_is_sec = tokens[idx + 1..]
                .iter()
                .find(|t| !matches!(t, DtTok::Literal(_)))
                .map(|t| matches!(t, DtTok::Second(_) | DtTok::ElapsedSec(_)))
                .unwrap_or(false);
            if prev_is_hour || next_is_sec {
                is_minute_tok[idx] = true;
            } else {
                has_date_part = true;
            }
        }
    }

    // Yuvarlama + gece yarısı taşması (örn. 45365.999999 -> ertesi gün 00:00:00)
    let scale: u64 = match max_subsec_digits {
        0 => 1,
        1 => 10,
        2 => 100,
        _ => 1000,
    };
    let ticks_per_day = 86_400u64 * scale;
    let raw_ticks = val * (ticks_per_day as f64);
    if !raw_ticks.is_finite() || raw_ticks < 0.0 || raw_ticks > (i64::MAX as f64) {
        return None;
    }
    let total_ticks = raw_ticks.round() as u64;
    let days_u64 = total_ticks / ticks_per_day;
    let rem_ticks = total_ticks % ticks_per_day;
    let rem_secs = (rem_ticks / scale) as u32;
    let subsec_val = (rem_ticks % scale) as u32;
    let hh = rem_secs / 3600;
    let mm = (rem_secs % 3600) / 60;
    let ss = rem_secs % 60;

    let date_opt = if has_date_part {
        let days = i64::try_from(days_u64).ok()?;
        if days < 1 {
            return None;
        }
        let adjusted = if days >= 60 { days - 1 } else { days };
        let base = chrono::NaiveDate::from_ymd_opt(1899, 12, 31)?;
        let dur = chrono::Duration::try_days(adjusted)?;
        Some(base.checked_add_signed(dur)?)
    } else {
        None
    };

    let mut out = String::with_capacity(24);
    for (idx, tok) in tokens.iter().enumerate() {
        match *tok {
            DtTok::Year4 => {
                if let Some(d) = date_opt {
                    let _ = write!(out, "{:04}", d.format("%Y"));
                }
            }
            DtTok::Year2 => {
                if let Some(d) = date_opt {
                    let _ = write!(out, "{}", d.format("%y"));
                }
            }
            DtTok::Day(w) => {
                if let Some(d) = date_opt {
                    if w >= 2 {
                        let _ = write!(out, "{}", d.format("%d"));
                    } else {
                        let _ = write!(out, "{}", d.format("%-d"));
                    }
                }
            }
            DtTok::MonthOrMin(w) => {
                if is_minute_tok[idx] {
                    if w >= 2 {
                        let _ = write!(out, "{:02}", mm);
                    } else {
                        let _ = write!(out, "{}", mm);
                    }
                } else if let Some(d) = date_opt {
                    if w >= 2 {
                        let _ = write!(out, "{}", d.format("%m"));
                    } else {
                        let _ = write!(out, "{}", d.format("%-m"));
                    }
                }
            }
            DtTok::Hour(w) => {
                let h_disp = if has_ampm {
                    match hh % 12 {
                        0 => 12,
                        x => x,
                    }
                } else {
                    hh
                };
                if w >= 2 {
                    let _ = write!(out, "{:02}", h_disp);
                } else {
                    let _ = write!(out, "{}", h_disp);
                }
            }
            DtTok::Second(w) => {
                if w >= 2 {
                    let _ = write!(out, "{:02}", ss);
                } else {
                    let _ = write!(out, "{}", ss);
                }
            }
            DtTok::Subsec(d) => {
                let div = match max_subsec_digits.saturating_sub(d) {
                    0 => 1,
                    1 => 10,
                    2 => 100,
                    _ => 1000,
                };
                let v = subsec_val / div;
                let _ = write!(out, ".{:0width$}", v, width = d);
            }
            DtTok::ElapsedHour(w) => {
                let eh = days_u64.saturating_mul(24).saturating_add(hh as u64);
                if w >= 2 {
                    let _ = write!(out, "{:02}", eh);
                } else {
                    let _ = write!(out, "{}", eh);
                }
            }
            DtTok::ElapsedMin(w) => {
                let em = days_u64
                    .saturating_mul(1440)
                    .saturating_add((hh as u64) * 60)
                    .saturating_add(mm as u64);
                if w >= 2 {
                    let _ = write!(out, "{:02}", em);
                } else {
                    let _ = write!(out, "{}", em);
                }
            }
            DtTok::ElapsedSec(w) => {
                let es = days_u64
                    .saturating_mul(86_400)
                    .saturating_add(rem_secs as u64);
                if w >= 2 {
                    let _ = write!(out, "{:02}", es);
                } else {
                    let _ = write!(out, "{}", es);
                }
            }
            DtTok::AmPm(full) => {
                if full {
                    out.push_str(if hh < 12 { "AM" } else { "PM" });
                } else {
                    out.push_str(if hh < 12 { "A" } else { "P" });
                }
            }
            DtTok::Literal(ref s) => out.push_str(s),
        }
    }
    Some(out)
}

/// Converts Excel 1900 serial date/time (including Excel's 1900-02-29 bug) to `dd.MM.yyyy`, `yyyy-MM-dd`,
/// or a custom Excel date/time pattern (`h:mm`, `mm:ss`, `dd.mm.yyyy hh:mm`, etc.).
pub fn format_excel_date(serial: f64, fmt: Option<&NumberFormat>, out: &mut String) {
    if !serial.is_finite() {
        let _ = write!(out, "{}", serial);
        return;
    }
    if let Some(NumberFormat::Custom(pat)) = fmt {
        out.push_str(&format_with_excel_pattern(serial, pat));
        return;
    }
    let floored = serial.floor();
    if floored < 1.0 {
        if serial >= 0.0 && serial < 1.0 {
            // Saf saat serisi (özel biçim yoksa varsayılan hh:mm)
            if let Some(t) = format_excel_datetime_pattern(serial, "hh:mm") {
                out.push_str(&t);
                return;
            }
        }
        let _ = write!(out, "{}", serial);
        return;
    }
    if floored > (i64::MAX as f64) {
        let _ = write!(out, "{}", serial);
        return;
    }
    let days = floored as i64;
    // Excel epoch: 1899-12-30 (accounts for 1900 leap-year bug for serial >= 61)
    let adjusted = if days >= 60 { days - 1 } else { days };
    if let (Some(base), Some(dur)) = (
        chrono::NaiveDate::from_ymd_opt(1899, 12, 31),
        chrono::Duration::try_days(adjusted),
    ) {
        if let Some(date) = base.checked_add_signed(dur) {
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

/// Parses an Excel A1 reference (e.g. `"B12"`, `"XFD1048576"`) into `(row_0based, col_0based)`.
/// Enforces strict Excel bounds (`row < 1_048_576 && col < 16_384`).
pub fn parse_a1_ref(s: &str) -> Option<(usize, usize)> {
    let s = s.trim();
    let split_idx = s.bytes().position(|b| b.is_ascii_digit())?;
    let col = letters_to_col_index(&s[..split_idx])?;
    let row_1based: usize = s[split_idx..].parse().ok()?;
    if row_1based == 0 || row_1based > EXCEL_MAX_ROWS || col >= EXCEL_MAX_COLS {
        return None;
    }
    Some((row_1based - 1, col))
}
