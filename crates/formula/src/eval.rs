//! Excel formül AST değerlendiricisi (Evaluator).
//! 70+ yerleşik Excel fonksiyonu (Matematik, İstatistik, Koşullu, Mantıksal, Arama, Metin, Tarih, Bilgi),
//! sayfalar arası başvurular, filtre uyumlu `SUBTOTAL` (101-111) ve Excel hata yayılımı.

use chrono::{Datelike, Local, NaiveDate, Timelike};
use anvilgrid_core::column::CompactValue;
use anvilgrid_core::{
    CellValue, ColumnData, StringPool, Workbook, EXCEL_MAX_COLS, EXCEL_MAX_ROWS,
};

use crate::parser::{BinaryOp, CellRef, Expr, RangeRef, UnaryOp};

/// Değerlendirme bağlamı (aktif sayfa, hücre konumu ve özyineleme derinliği).
pub struct EvalCtx<'a> {
    pub wb: &'a Workbook,
    pub sheet_idx: usize,
    pub cur_row: usize,
    pub cur_col: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Empty,
    Num(f64),
    Bool(bool),
    Text(String),
    Error(String),
    /// Dinamik dizi (Spill) sonucu: `rows × cols` matris.
    Array(Vec<Vec<Val>>),
}

impl Val {
    pub fn scalar_top_left(&self) -> &Val {
        match self {
            Val::Array(rows) => rows
                .first()
                .and_then(|r| r.first())
                .map(|v| v.scalar_top_left())
                .unwrap_or(&Val::Empty),
            other => other,
        }
    }

    pub fn into_matrix(self) -> Vec<Vec<CellValue>> {
        match self {
            Val::Array(rows) => {
                if rows.is_empty() || rows[0].is_empty() {
                    vec![vec![CellValue::Error("#CALC!".to_string())]]
                } else {
                    rows.into_iter()
                        .map(|row| {
                            row.into_iter()
                                .map(|v| match v {
                                    Val::Empty => CellValue::Empty,
                                    other => other.into_cell_value(),
                                })
                                .collect()
                        })
                        .collect()
                }
            }
            scalar => vec![vec![scalar.into_cell_value()]],
        }
    }

    pub fn into_cell_value(self) -> CellValue {
        match self {
            Val::Empty => CellValue::Int(0), // Boş hücreye başvuran `=A1` 0 gösterir
            Val::Num(raw_n) => {
                let n = if raw_n == 0.0 { 0.0 } else { raw_n };
                if !n.is_finite() {
                    CellValue::Error("#NUM!".to_string())
                } else if n.fract() == 0.0 && n >= i64::MIN as f64 && n <= i64::MAX as f64 && n.abs() < 1e15 {
                    CellValue::Int(n as i64)
                } else {
                    CellValue::Float(n)
                }
            }
            Val::Bool(b) => CellValue::Bool(b),
            Val::Text(s) => CellValue::Text(s),
            Val::Error(e) => CellValue::Error(e),
            Val::Array(rows) => rows
                .into_iter()
                .next()
                .and_then(|r| r.into_iter().next())
                .map(|v| v.into_cell_value())
                .unwrap_or(CellValue::Error("#CALC!".to_string())),
        }
    }

    pub fn from_cell_value(cv: CellValue) -> Self {
        match cv {
            CellValue::Empty => Val::Empty,
            CellValue::Int(i) => Val::Num(i as f64),
            CellValue::Float(f) | CellValue::Date(f) => Val::Num(f),
            CellValue::Bool(b) => Val::Bool(b),
            CellValue::Text(s) => Val::Text(s),
            CellValue::Error(e) => Val::Error(e),
        }
    }

    pub fn as_num(&self) -> Result<f64, String> {
        match self {
            Val::Empty => Ok(0.0),
            Val::Num(n) => Ok(*n),
            Val::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
            Val::Text(s) => {
                let t = s.trim();
                if t.is_empty() {
                    Ok(0.0)
                } else if let Ok(v) = t.parse::<f64>() {
                    Ok(v)
                } else if let Ok(v) = t.replace(',', ".").parse::<f64>() {
                    Ok(v)
                } else {
                    Err("#VALUE!".to_string())
                }
            }
            Val::Error(e) => Err(e.clone()),
            Val::Array(_) => self.scalar_top_left().as_num(),
        }
    }

    pub fn as_bool(&self) -> Result<bool, String> {
        match self {
            Val::Empty => Ok(false),
            Val::Bool(b) => Ok(*b),
            Val::Num(n) => Ok(*n != 0.0),
            Val::Text(s) => match lower_tr_str(s.trim()).as_str() {
                "true" | "doğru" => Ok(true),
                "false" | "yanlış" => Ok(false),
                _ => Err("#VALUE!".to_string()),
            },
            Val::Error(e) => Err(e.clone()),
            Val::Array(_) => self.scalar_top_left().as_bool(),
        }
    }

    pub fn as_text(&self) -> Result<String, String> {
        match self {
            Val::Empty => Ok(String::new()),
            Val::Text(s) => Ok(s.clone()),
            Val::Bool(b) => Ok(if *b { "TRUE" } else { "FALSE" }.to_string()),
            Val::Num(n) => {
                if n.fract() == 0.0 && n.abs() < 1e15 {
                    Ok(format!("{}", *n as i64))
                } else {
                    Ok(format!("{}", n))
                }
            }
            Val::Error(e) => Err(e.clone()),
            Val::Array(_) => self.scalar_top_left().as_text(),
        }
    }

    pub fn is_error(&self) -> bool {
        matches!(self, Val::Error(_))
    }
}

pub fn eval_expr(expr: &Expr, ctx: &EvalCtx<'_>) -> Val {
    match expr {
        Expr::Number(n) => Val::Num(*n),
        Expr::String(s) => Val::Text(s.clone()),
        Expr::Bool(b) => Val::Bool(*b),
        Expr::Error(e) => Val::Error(e.clone()),
        Expr::Cell(cr) => read_cell_ref(cr, ctx),
        Expr::Range(rr) => {
            // Skaler bağlamda aralık -> sol üst hücresi
            let cr = CellRef {
                sheet: rr.sheet.clone(),
                row: rr.r0,
                col: rr.c0,
            };
            read_cell_ref(&cr, ctx)
        }
        Expr::Name(name) => eval_defined_name_guarded(name, ctx),
        Expr::Unary(op, inner) => {
            let v = eval_expr(inner, ctx);
            if v.is_error() {
                return v;
            }
            match v.as_num() {
                Ok(n) => match op {
                    UnaryOp::Neg => Val::Num(-n),
                    UnaryOp::Pos => Val::Num(n),
                    UnaryOp::Percent => Val::Num(n / 100.0),
                },
                Err(e) => Val::Error(e),
            }
        }
        Expr::Binary(op, lhs, rhs) => eval_binary(*op, lhs, rhs, ctx),
        Expr::Call { name, args } => eval_function(name, args, ctx),
    }
}

fn resolve_sheet_idx(sheet_name: Option<&str>, ctx: &EvalCtx<'_>) -> Option<usize> {
    match sheet_name {
        None => Some(ctx.sheet_idx),
        Some(name) => ctx.wb.sheets.iter().position(|s| {
            s.name.eq_ignore_ascii_case(name) || lower_tr_str(&s.name) == lower_tr_str(name)
        }),
    }
}

fn read_cell_ref(cr: &CellRef, ctx: &EvalCtx<'_>) -> Val {
    let Some(s_idx) = resolve_sheet_idx(cr.sheet.as_deref(), ctx) else {
        return Val::Error("#REF!".to_string());
    };
    let sheet = &ctx.wb.sheets[s_idx];
    if cr.row >= sheet.row_count || cr.col >= sheet.col_count() {
        return Val::Empty;
    }
    Val::from_cell_value(sheet.get_cell(cr.row, cr.col, &ctx.wb.string_pool))
}

fn resolve_sheet_indices(rr: &RangeRef, ctx: &EvalCtx<'_>) -> Result<Vec<usize>, String> {
    let Some(s0) = resolve_sheet_idx(rr.sheet.as_deref(), ctx) else {
        return Err("#REF!".to_string());
    };
    if let Some(end_name) = rr.sheet_end.as_deref() {
        let Some(s1) = resolve_sheet_idx(Some(end_name), ctx) else {
            return Err("#REF!".to_string());
        };
        let (lo, hi) = (s0.min(s1), s0.max(s1));
        Ok((lo..=hi).collect())
    } else {
        Ok(vec![s0])
    }
}

fn is_subtotal_formula_cell(sheet: &anvilgrid_core::Sheet, row: usize, col: usize) -> bool {
    sheet
        .formulas
        .get(&(row as u32, col as u32))
        .map(|f| {
            let up = f.to_ascii_uppercase();
            up.contains("SUBTOTAL(") || up.contains("ALTTOPLAM(")
        })
        .unwrap_or(false)
}

fn read_range_bounds_for_sheet(rr: &RangeRef, s_idx: usize, ctx: &EvalCtx<'_>) -> (usize, usize, usize, usize) {
    let sheet = &ctx.wb.sheets[s_idx];
    if sheet.row_count == 0 || sheet.col_count() == 0 {
        return (1, 0, 1, 0); // empty
    }
    let max_r = sheet.row_count.saturating_sub(1);
    let max_c = sheet.col_count().saturating_sub(1);
    let r1 = rr.r1.min(max_r);
    let c1 = rr.c1.min(max_c);
    (rr.r0, r1, rr.c0, c1)
}

fn read_range_bounds(rr: &RangeRef, ctx: &EvalCtx<'_>) -> Result<(usize, usize, usize, usize, usize), String> {
    let Some(s_idx) = resolve_sheet_idx(rr.sheet.as_deref(), ctx) else {
        return Err("#REF!".to_string());
    };
    let (r0, r1, c0, c1) = read_range_bounds_for_sheet(rr, s_idx, ctx);
    Ok((s_idx, r0, r1, c0, c1))
}

fn is_row_visible(wb: &Workbook, s_idx: usize, phys_row: usize, skip_manual_hidden: bool) -> bool {
    let sheet = &wb.sheets[s_idx];
    if skip_manual_hidden && sheet.hidden_rows.contains(&(phys_row as u32)) {
        return false;
    }
    let f = &sheet.filter;
    if !f.has_active_rules() {
        return true;
    }
    if phys_row < f.visible_mask.len() {
        f.visible_mask.get(phys_row)
    } else if f.visible_mask.len() == 0 && !f.visible_rows.is_empty() {
        f.visible_rows.binary_search(&(phys_row as u32)).is_ok()
    } else {
        true
    }
}

std::thread_local! {
    static ACTIVE_DEFINED_NAMES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    static ACTIVE_REF_EVAL_CELLS: std::cell::RefCell<Vec<(usize, usize, usize)>> = const { std::cell::RefCell::new(Vec::new()) };
    static LOOKUP_INDEX_CACHE: std::cell::RefCell<LookupIndexCache> = std::cell::RefCell::new(LookupIndexCache::default());
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct LookupIndexKey {
    wb_id: u64,
    sheet_idx: usize,
    col: usize,
    r0: usize,
    r1: usize,
}

struct ColLookupIndex {
    data_revision: u64,
    /// Tam sayı anahtarları (`!has_non_int_floats` durumunda O(1) arama).
    ints: ahash::AHashMap<i64, (usize, usize)>,
    /// Ondalıklı sayı varsa `|x - y| < 1e-12` toleranslı O(log N) ilk/son eşleşme araması için sıralı liste.
    sorted_nums: Vec<(f64, usize)>,
    /// Türkçe küçük harfe indirgenmiş metin anahtarları -> `(ilk_satır, son_satır)`.
    texts: ahash::AHashMap<String, (usize, usize)>,
    bool_true: Option<(usize, usize)>,
    bool_false: Option<(usize, usize)>,
}

impl ColLookupIndex {
    fn build(
        col_data: &ColumnData,
        pool: &StringPool,
        r0: usize,
        r1: usize,
        data_revision: u64,
    ) -> Self {
        let mut idx = Self {
            data_revision,
            ints: ahash::AHashMap::new(),
            sorted_nums: Vec::new(),
            texts: ahash::AHashMap::new(),
            bool_true: None,
            bool_false: None,
        };
        if r0 > r1 {
            return idx;
        }
        let end = r1.min(col_data.len().saturating_sub(1));
        if r0 > end {
            return idx;
        }
        match col_data {
            ColumnData::Empty { .. } => {}
            ColumnData::Int { values, valid } => {
                for r in r0..=end {
                    if valid.get(r) {
                        idx.ints
                            .entry(values[r])
                            .and_modify(|e| e.1 = r)
                            .or_insert((r, r));
                    }
                }
            }
            ColumnData::Bool { values, valid } => {
                for r in r0..=end {
                    if valid.get(r) {
                        let slot = if values.get(r) {
                            &mut idx.bool_true
                        } else {
                            &mut idx.bool_false
                        };
                        match slot {
                            Some((_, last)) => *last = r,
                            None => *slot = Some((r, r)),
                        }
                    }
                }
            }
            ColumnData::Text { ids, valid } => {
                let mut id_spans: ahash::AHashMap<u32, (usize, usize)> = ahash::AHashMap::new();
                for r in r0..=end {
                    if valid.get(r) {
                        id_spans
                            .entry(ids[r])
                            .and_modify(|e| e.1 = r)
                            .or_insert((r, r));
                    }
                }
                idx.texts.reserve(id_spans.len());
                for (id, (first_r, last_r)) in id_spans {
                    let low = lower_tr_str(pool.get(id));
                    idx.texts
                        .entry(low)
                        .and_modify(|e| {
                            if first_r < e.0 {
                                e.0 = first_r;
                            }
                            if last_r > e.1 {
                                e.1 = last_r;
                            }
                        })
                        .or_insert((first_r, last_r));
                }
            }
            ColumnData::Float { values, valid } | ColumnData::Date { values, valid } => {
                let mut has_non_int = false;
                for r in r0..=end {
                    if valid.get(r) {
                        let v = values[r];
                        if !v.is_finite() || v.fract() != 0.0 || v.abs() >= 1e15 {
                            has_non_int = true;
                            break;
                        }
                    }
                }
                if !has_non_int {
                    for r in r0..=end {
                        if valid.get(r) {
                            let iv = values[r] as i64;
                            idx.ints
                                .entry(iv)
                                .and_modify(|e| e.1 = r)
                                .or_insert((r, r));
                        }
                    }
                } else {
                    for r in r0..=end {
                        if valid.get(r) {
                            let v = values[r];
                            if v.is_finite() {
                                idx.sorted_nums.push((if v == 0.0 { 0.0 } else { v }, r));
                            }
                        }
                    }
                    idx.sorted_nums
                        .sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
                }
            }
            ColumnData::Mixed { values } => {
                let mut has_non_int = false;
                let mut id_spans: ahash::AHashMap<u32, (usize, usize)> = ahash::AHashMap::new();
                for r in r0..=end {
                    match values[r] {
                        CompactValue::Float(v) | CompactValue::Date(v) => {
                            if !v.is_finite() || v.fract() != 0.0 || v.abs() >= 1e15 {
                                has_non_int = true;
                            }
                        }
                        CompactValue::Text(id) => {
                            id_spans
                                .entry(id)
                                .and_modify(|e| e.1 = r)
                                .or_insert((r, r));
                        }
                        CompactValue::Bool(b) => {
                            let slot = if b {
                                &mut idx.bool_true
                            } else {
                                &mut idx.bool_false
                            };
                            match slot {
                                Some((_, last)) => *last = r,
                                None => *slot = Some((r, r)),
                            }
                        }
                        _ => {}
                    }
                }
                if !id_spans.is_empty() {
                    idx.texts.reserve(id_spans.len());
                    for (id, (first_r, last_r)) in id_spans {
                        let low = lower_tr_str(pool.get(id));
                        idx.texts
                            .entry(low)
                            .and_modify(|e| {
                                if first_r < e.0 {
                                    e.0 = first_r;
                                }
                                if last_r > e.1 {
                                    e.1 = last_r;
                                }
                            })
                            .or_insert((first_r, last_r));
                    }
                }
                if !has_non_int {
                    for r in r0..=end {
                        let iv_opt = match values[r] {
                            CompactValue::Int(i) => Some(i),
                            CompactValue::Float(v) | CompactValue::Date(v) => Some(v as i64),
                            _ => None,
                        };
                        if let Some(iv) = iv_opt {
                            idx.ints
                                .entry(iv)
                                .and_modify(|e| e.1 = r)
                                .or_insert((r, r));
                        }
                    }
                } else {
                    for r in r0..=end {
                        let v_opt = match values[r] {
                            CompactValue::Int(i) => Some(i as f64),
                            CompactValue::Float(v) | CompactValue::Date(v) if v.is_finite() => {
                                Some(if v == 0.0 { 0.0 } else { v })
                            }
                            _ => None,
                        };
                        if let Some(v) = v_opt {
                            idx.sorted_nums.push((v, r));
                        }
                    }
                    idx.sorted_nums
                        .sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
                }
            }
        }
        idx
    }

    fn lookup(&self, needle: &Val, last_match: bool) -> Option<usize> {
        match needle.scalar_top_left() {
            Val::Num(n) => {
                if !n.is_finite() {
                    return None;
                }
                let n = if *n == 0.0 { 0.0 } else { *n };
                if !self.sorted_nums.is_empty() {
                    let lo = n - 1e-12;
                    let hi = n + 1e-12;
                    let start = self.sorted_nums.partition_point(|&(v, _)| v < lo);
                    let mut best: Option<usize> = None;
                    for &(v, row) in &self.sorted_nums[start..] {
                        if v >= hi {
                            break;
                        }
                        if (v - n).abs() < 1e-12 {
                            best = Some(match best {
                                None => row,
                                Some(cur) => {
                                    if last_match {
                                        cur.max(row)
                                    } else {
                                        cur.min(row)
                                    }
                                }
                            });
                        }
                    }
                    best
                } else if !self.ints.is_empty() {
                    let rounded = n.round();
                    if (n - rounded).abs() < 1e-12 && rounded.abs() < 1e15 {
                        self.ints
                            .get(&(rounded as i64))
                            .map(|&(first, last)| if last_match { last } else { first })
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            Val::Text(s) => {
                if self.texts.is_empty() {
                    return None;
                }
                let low = lower_tr_str(s);
                self.texts
                    .get(&low)
                    .map(|&(first, last)| if last_match { last } else { first })
            }
            Val::Bool(b) => {
                let slot = if *b { self.bool_true } else { self.bool_false };
                slot.map(|(first, last)| if last_match { last } else { first })
            }
            _ => None,
        }
    }
}

#[derive(Default)]
struct LookupIndexCache {
    session_depth: usize,
    entries: ahash::AHashMap<LookupIndexKey, ColLookupIndex>,
    seen_ranges: ahash::AHashSet<LookupIndexKey>,
}

pub(crate) struct LookupSessionGuard;

impl Drop for LookupSessionGuard {
    fn drop(&mut self) {
        LOOKUP_INDEX_CACHE.with(|c| {
            let mut cache = c.borrow_mut();
            cache.session_depth = cache.session_depth.saturating_sub(1);
            if cache.session_depth == 0 {
                cache.entries.clear();
                cache.seen_ranges.clear();
            }
        });
    }
}

/// Yeniden hesaplama oturumu için tembel sütun arama hash önbelleğini başlatır;
/// oturum bittiğinde (Drop) tüm geçici indeks RAM'ini serbest bırakır.
pub(crate) fn begin_lookup_session() -> LookupSessionGuard {
    LOOKUP_INDEX_CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        if cache.session_depth == 0 {
            cache.entries.clear();
            cache.seen_ranges.clear();
        }
        cache.session_depth += 1;
    });
    LookupSessionGuard
}

/// Hesaplama oturumu içinde bir hücreye yazıldığında yalnızca o sütunun indeksini geçersiz kılar.
#[inline]
pub(crate) fn invalidate_lookup_column(wb_id: u64, sheet_idx: usize, col: usize) {
    LOOKUP_INDEX_CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        if cache.entries.is_empty() && cache.seen_ranges.is_empty() {
            return;
        }
        cache
            .entries
            .retain(|k, _| !(k.wb_id == wb_id && k.sheet_idx == sheet_idx && k.col == col));
        cache
            .seen_ranges
            .retain(|k| !(k.wb_id == wb_id && k.sheet_idx == sheet_idx && k.col == col));
    });
}

/// Tüm arama indeks önbelleğini temizler.
pub(crate) fn clear_lookup_cache() {
    LOOKUP_INDEX_CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        cache.entries.clear();
        cache.seen_ranges.clear();
    });
}

#[inline]
fn lower_tr_char_iter(s: &str) -> impl Iterator<Item = char> + '_ {
    s.chars().flat_map(|c| match c {
        'İ' => 'i'.to_lowercase(),
        'I' => 'ı'.to_lowercase(),
        other => other.to_lowercase(),
    })
}

#[inline]
fn eq_lower_tr_against_lowered(raw: &str, already_lowered: &str) -> bool {
    lower_tr_char_iter(raw).eq(already_lowered.chars())
}

#[inline]
fn cmp_lower_tr_against_lowered(raw: &str, already_lowered: &str) -> std::cmp::Ordering {
    lower_tr_char_iter(raw).cmp(already_lowered.chars())
}

#[inline]
fn compact_equals_needle(
    cv: CompactValue,
    needle: &Val,
    needle_text_lower: Option<&str>,
    pool: &StringPool,
) -> bool {
    match (cv, needle) {
        (CompactValue::Int(i), Val::Num(n)) => ((i as f64) - n).abs() < 1e-12,
        (CompactValue::Float(f) | CompactValue::Date(f), Val::Num(n)) => (f - n).abs() < 1e-12,
        (CompactValue::Bool(b), Val::Bool(nb)) => b == *nb,
        (CompactValue::Text(id), Val::Text(_)) => {
            if let Some(low) = needle_text_lower {
                eq_lower_tr_against_lowered(pool.get(id), low)
            } else {
                false
            }
        }
        _ => false,
    }
}

fn linear_exact_lookup_in_column(
    col_data: &ColumnData,
    pool: &StringPool,
    r0: usize,
    r1: usize,
    needle: &Val,
    last_match: bool,
) -> Option<usize> {
    let end = r1.min(col_data.len().saturating_sub(1));
    if r0 > end {
        return None;
    }
    match (col_data, needle) {
        (ColumnData::Empty { .. }, _) => return None,
        (ColumnData::Int { .. } | ColumnData::Float { .. } | ColumnData::Date { .. }, Val::Text(_) | Val::Bool(_)) => return None,
        (ColumnData::Text { .. }, Val::Num(_) | Val::Bool(_)) => return None,
        (ColumnData::Bool { .. }, Val::Num(_) | Val::Text(_)) => return None,
        _ => {}
    }
    let needle_low = match needle {
        Val::Text(s) => Some(lower_tr_str(s)),
        _ => None,
    };
    let nl = needle_low.as_deref();
    if last_match {
        for r in (r0..=end).rev() {
            if compact_equals_needle(col_data.get_compact(r), needle, nl, pool) {
                return Some(r);
            }
        }
    } else {
        for r in r0..=end {
            if compact_equals_needle(col_data.get_compact(r), needle, nl, pool) {
                return Some(r);
            }
        }
    }
    None
}

/// Tek bir sütundaki `[r0..=r1]` aralığında tam eşleşmeli (`VLOOKUP(..., FALSE)`, `MATCH(..., 0)`,
/// `XLOOKUP(..., match_mode=0)`) aramayı tembel hash indeksiyle O(1) sürede gerçekleştirir.
fn lookup_exact_in_column(
    wb: &Workbook,
    sheet_idx: usize,
    col: usize,
    r0: usize,
    r1: usize,
    needle: &Val,
    last_match: bool,
) -> Option<usize> {
    let sheet = wb.sheets.get(sheet_idx)?;
    let col_data = sheet.columns.get(col)?;
    if matches!(col_data, ColumnData::Empty { .. }) || col_data.len() == 0 || r0 > r1 {
        return None;
    }
    let needle = needle.scalar_top_left();
    if matches!(needle, Val::Empty | Val::Error(_)) {
        return None;
    }
    let end = r1.min(col_data.len().saturating_sub(1));
    if r0 > end {
        return None;
    }
    let span = end - r0 + 1;
    if span < 16 {
        return linear_exact_lookup_in_column(col_data, &wb.string_pool, r0, end, needle, last_match);
    }

    let key = LookupIndexKey {
        wb_id: wb.id,
        sheet_idx,
        col,
        r0,
        r1: end,
    };

    LOOKUP_INDEX_CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        let in_session = cache.session_depth > 0;
        let hit_valid = cache
            .entries
            .get(&key)
            .map(|e| in_session || e.data_revision == sheet.data_revision)
            .unwrap_or(false);
        if hit_valid {
            return cache.entries.get(&key).and_then(|e| e.lookup(needle, last_match));
        }
        if cache.entries.contains_key(&key) {
            cache.entries.remove(&key);
        }

        if cache.seen_ranges.contains(&key) {
            if cache.entries.len() >= 64 {
                cache.entries.clear();
            }
            let built = ColLookupIndex::build(col_data, &wb.string_pool, r0, end, sheet.data_revision);
            let res = built.lookup(needle, last_match);
            cache.entries.insert(key, built);
            return res;
        }

        if cache.seen_ranges.len() >= 256 {
            cache.seen_ranges.clear();
        }
        cache.seen_ranges.insert(key);
        drop(cache);
        linear_exact_lookup_in_column(col_data, &wb.string_pool, r0, end, needle, last_match)
    })
}

fn lower_tr_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            'İ' => out.push('i'),
            'I' => out.push('ı'),
            other => {
                for lc in other.to_lowercase() {
                    out.push(lc);
                }
            }
        }
    }
    out
}

fn eval_defined_name_guarded(name: &str, ctx: &EvalCtx<'_>) -> Val {
    let key = name.trim().to_uppercase();
    let is_cycle = ACTIVE_DEFINED_NAMES.with(|stk| {
        let b = stk.borrow();
        b.len() >= 16 || b.iter().any(|x| x == &key)
    });
    if is_cycle {
        return Val::Error("#REF!".to_string());
    }
    let Some(expr) = resolve_defined_name_expr(&key, ctx) else {
        return Val::Error("#NAME?".to_string());
    };
    ACTIVE_DEFINED_NAMES.with(|stk| stk.borrow_mut().push(key));
    let res = eval_expr(&expr, ctx);
    ACTIVE_DEFINED_NAMES.with(|stk| {
        stk.borrow_mut().pop();
    });
    res
}

fn resolve_defined_name_expr(name: &str, ctx: &EvalCtx<'_>) -> Option<Expr> {
    let key = name.trim().to_uppercase();
    let target = ctx.wb.defined_names.get(&key)?;
    let trimmed = target.trim();
    let formula = if trimmed.starts_with('=') {
        trimmed.to_string()
    } else {
        format!("={}", trimmed)
    };
    let canonical = crate::locale::normalize_to_canonical_en(&formula);
    crate::parser::parse_formula(&canonical).ok()
}

#[inline]
fn snap_additive_cancellation(a: f64, b: f64, res: f64) -> f64 {
    if a != 0.0 && b != 0.0 && res.abs() <= 1e-12 * a.abs().max(b.abs()) {
        0.0
    } else if res == 0.0 {
        0.0
    } else {
        res
    }
}

fn eval_binary(op: BinaryOp, lhs: &Expr, rhs: &Expr, ctx: &EvalCtx<'_>) -> Val {
    let lv = eval_expr(lhs, ctx);
    if lv.is_error() {
        return lv;
    }
    let rv = eval_expr(rhs, ctx);
    if rv.is_error() {
        return rv;
    }

    match op {
        BinaryOp::Concat => match (lv.as_text(), rv.as_text()) {
            (Ok(a), Ok(b)) => Val::Text(format!("{a}{b}")),
            (Err(e), _) | (_, Err(e)) => Val::Error(e),
        },
        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Pow => {
            let (Ok(a), Ok(b)) = (lv.as_num(), rv.as_num()) else {
                return Val::Error("#VALUE!".to_string());
            };
            match op {
                BinaryOp::Add => Val::Num(snap_additive_cancellation(a, b, a + b)),
                BinaryOp::Sub => Val::Num(snap_additive_cancellation(a, b, a - b)),
                BinaryOp::Mul => {
                    let r = a * b;
                    Val::Num(if r == 0.0 { 0.0 } else { r })
                }
                BinaryOp::Div => {
                    if b == 0.0 {
                        Val::Error("#DIV/0!".to_string())
                    } else {
                        Val::Num(a / b)
                    }
                }
                BinaryOp::Pow => {
                    let res = a.powf(b);
                    if res.is_finite() {
                        Val::Num(res)
                    } else {
                        Val::Error("#NUM!".to_string())
                    }
                }
                _ => unreachable!(),
            }
        }
        BinaryOp::Eq | BinaryOp::Neq | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
            let ord = compare_vals(&lv, &rv);
            let res = match op {
                BinaryOp::Eq => ord == std::cmp::Ordering::Equal,
                BinaryOp::Neq => ord != std::cmp::Ordering::Equal,
                BinaryOp::Lt => ord == std::cmp::Ordering::Less,
                BinaryOp::Le => ord != std::cmp::Ordering::Greater,
                BinaryOp::Gt => ord == std::cmp::Ordering::Greater,
                BinaryOp::Ge => ord != std::cmp::Ordering::Less,
                _ => unreachable!(),
            };
            Val::Bool(res)
        }
    }
}

fn compare_vals(a: &Val, b: &Val) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (a, b) {
        (Val::Empty, Val::Empty) => Ordering::Equal,
        (Val::Empty, Val::Num(y)) => 0.0_f64.total_cmp(y),
        (Val::Num(x), Val::Empty) => x.total_cmp(&0.0),
        (Val::Empty, Val::Text(s)) => "".cmp(s.as_str()),
        (Val::Text(s), Val::Empty) => s.as_str().cmp(""),
        (Val::Empty, Val::Bool(y)) => false.cmp(y),
        (Val::Bool(x), Val::Empty) => x.cmp(&false),
        (Val::Num(x), Val::Num(y)) => {
            if (x - y).abs() < 1e-12 {
                Ordering::Equal
            } else {
                x.total_cmp(y)
            }
        }
        (Val::Text(x), Val::Text(y)) => anvilgrid_core::cmp_tr_collation(x, y),
        (Val::Bool(x), Val::Bool(y)) => x.cmp(y),
        // Excel tip sırası: Num < Text < Bool
        (Val::Num(_), Val::Text(_)) | (Val::Num(_), Val::Bool(_)) | (Val::Text(_), Val::Bool(_)) => {
            Ordering::Less
        }
        _ => Ordering::Greater,
    }
}

/// Argüman listesini (aralıklar ve 3B sayfa aralıkları dahil) tüm değerler olarak gezer.
fn collect_arg_values(args: &[Expr], ctx: &EvalCtx<'_>, skip_hidden: bool) -> Result<Vec<Val>, String> {
    collect_arg_values_ex(args, ctx, skip_hidden, skip_hidden, false)
}

const MAX_COLLECTED_ARG_VALS: usize = 2_000_000;
const MAX_COLLECTED_NUMS: usize = 4_000_000;

fn collect_arg_values_ex(
    args: &[Expr],
    ctx: &EvalCtx<'_>,
    skip_filtered: bool,
    skip_manual_hidden: bool,
    skip_subtotals: bool,
) -> Result<Vec<Val>, String> {
    let mut out = Vec::new();
    for arg in args {
        match arg {
            Expr::Range(rr) => {
                let sheets = resolve_sheet_indices(rr, ctx)?;
                for s_idx in sheets {
                    let sheet = &ctx.wb.sheets[s_idx];
                    if sheet.row_count == 0 || sheet.col_count() == 0 {
                        continue;
                    }
                    let (r0, r1_raw, c0, c1_raw) = read_range_bounds_for_sheet(rr, s_idx, ctx);
                    let r1 = r1_raw.min(sheet.row_count.saturating_sub(1));
                    let c1 = c1_raw.min(sheet.col_count().saturating_sub(1));
                    if r0 > r1 || c0 > c1 {
                        continue;
                    }
                    let span_cells = (r1 - r0 + 1).saturating_mul(c1 - c0 + 1);
                    if out.len().saturating_add(span_cells) > MAX_COLLECTED_ARG_VALS {
                        return Err("#NUM!".to_string());
                    }
                    for r in r0..=r1 {
                        if (skip_filtered || skip_manual_hidden)
                            && !is_row_visible(ctx.wb, s_idx, r, skip_manual_hidden)
                        {
                            continue;
                        }
                        for c in c0..=c1 {
                            if skip_subtotals && is_subtotal_formula_cell(sheet, r, c) {
                                continue;
                            }
                            let cv = sheet.get_cell(r, c, &ctx.wb.string_pool);
                            out.push(Val::from_cell_value(cv));
                        }
                    }
                }
            }
            Expr::Name(name) => {
                let key = name.trim().to_uppercase();
                let is_cycle = ACTIVE_DEFINED_NAMES.with(|stk| {
                    let b = stk.borrow();
                    b.len() >= 16 || b.iter().any(|x| x == &key)
                });
                if is_cycle {
                    out.push(Val::Error("#REF!".to_string()));
                } else if let Some(resolved) = resolve_defined_name_expr(&key, ctx) {
                    ACTIVE_DEFINED_NAMES.with(|stk| stk.borrow_mut().push(key));
                    let sub = collect_arg_values_ex(
                        &[resolved],
                        ctx,
                        skip_filtered,
                        skip_manual_hidden,
                        skip_subtotals,
                    );
                    ACTIVE_DEFINED_NAMES.with(|stk| {
                        stk.borrow_mut().pop();
                    });
                    out.extend(sub?);
                } else {
                    out.push(Val::Error("#NAME?".to_string()));
                }
            }
            other => {
                let v = eval_expr(other, ctx);
                flatten_val_into(v, &mut out);
            }
        }
    }
    Ok(out)
}

fn flatten_val_into(v: Val, out: &mut Vec<Val>) {
    match v {
        Val::Array(rows) => {
            for row in rows {
                for cell in row {
                    flatten_val_into(cell, out);
                }
            }
        }
        other => out.push(other),
    }
}

fn collect_numbers(args: &[Expr], ctx: &EvalCtx<'_>, skip_hidden: bool) -> Result<Vec<f64>, String> {
    collect_numbers_ex(args, ctx, skip_hidden, skip_hidden, false)
}

fn collect_numbers_ex(
    args: &[Expr],
    ctx: &EvalCtx<'_>,
    skip_filtered: bool,
    skip_manual_hidden: bool,
    skip_subtotals: bool,
) -> Result<Vec<f64>, String> {
    let mut nums = Vec::new();
    for arg in args {
        match arg {
            Expr::Range(rr) => {
                let sheets = resolve_sheet_indices(rr, ctx)?;
                for s_idx in sheets {
                    let sheet = &ctx.wb.sheets[s_idx];
                    if sheet.row_count == 0 || sheet.col_count() == 0 {
                        continue;
                    }
                    let (r0, r1_raw, c0, c1_raw) = read_range_bounds_for_sheet(rr, s_idx, ctx);
                    let r1 = r1_raw.min(sheet.row_count.saturating_sub(1));
                    let c1 = c1_raw.min(sheet.col_count().saturating_sub(1));
                    if r0 > r1 || c0 > c1 {
                        continue;
                    }
                    let non_empty_cols: Vec<usize> = (c0..=c1)
                        .filter(|&c| {
                            !matches!(sheet.columns[c], anvilgrid_core::ColumnData::Empty { .. })
                        })
                        .collect();
                    if non_empty_cols.is_empty() {
                        continue;
                    }
                    for r in r0..=r1 {
                        if (skip_filtered || skip_manual_hidden)
                            && !is_row_visible(ctx.wb, s_idx, r, skip_manual_hidden)
                        {
                            continue;
                        }
                        for &c in &non_empty_cols {
                            if skip_subtotals && is_subtotal_formula_cell(sheet, r, c) {
                                continue;
                            }
                            if let Some(n) = sheet.columns[c].get_numeric(r) {
                                if nums.len() >= MAX_COLLECTED_NUMS {
                                    return Err("#NUM!".to_string());
                                }
                                nums.push(n);
                            } else if let CellValue::Error(e) =
                                sheet.get_cell(r, c, &ctx.wb.string_pool)
                            {
                                return Err(e);
                            }
                        }
                    }
                }
            }
            Expr::Name(name) => {
                let key = name.trim().to_uppercase();
                let is_cycle = ACTIVE_DEFINED_NAMES.with(|stk| {
                    let b = stk.borrow();
                    b.len() >= 16 || b.iter().any(|x| x == &key)
                });
                if is_cycle {
                    return Err("#REF!".to_string());
                } else if let Some(resolved) = resolve_defined_name_expr(&key, ctx) {
                    ACTIVE_DEFINED_NAMES.with(|stk| stk.borrow_mut().push(key));
                    let sub = collect_numbers_ex(
                        &[resolved],
                        ctx,
                        skip_filtered,
                        skip_manual_hidden,
                        skip_subtotals,
                    );
                    ACTIVE_DEFINED_NAMES.with(|stk| {
                        stk.borrow_mut().pop();
                    });
                    nums.extend(sub?);
                } else {
                    return Err("#NAME?".to_string());
                }
            }
            other => {
                let v = eval_expr(other, ctx);
                push_val_numbers(v, &mut nums)?;
            }
        }
    }
    Ok(nums)
}

fn push_val_numbers(v: Val, nums: &mut Vec<f64>) -> Result<(), String> {
    match v {
        Val::Num(n) => nums.push(n),
        Val::Bool(b) => nums.push(if b { 1.0 } else { 0.0 }),
        Val::Error(e) => return Err(e),
        Val::Text(s) => {
            if let Ok(n) = s.trim().replace(',', ".").parse::<f64>() {
                nums.push(n);
            }
        }
        Val::Empty => {}
        Val::Array(rows) => {
            for row in rows {
                for cell in row {
                    match cell {
                        Val::Num(n) => nums.push(n),
                        Val::Error(e) => return Err(e),
                        Val::Array(_) => push_val_numbers(cell, nums)?,
                        _ => {}
                    }
                }
            }
        }
    }
    Ok(())
}

/// Sıfır bellek tahsisli (streaming) sayısal kümeleme: `SUM`, `SUMSQ`, `AVERAGE`, `MIN`, `MAX` için
/// 1M satırlık tam sütun aralıklarında `Vec<f64>` ayırmadan doğrudan gezerek toplar.
fn stream_numbers_ex(
    args: &[Expr],
    ctx: &EvalCtx<'_>,
    skip_filtered: bool,
    skip_manual_hidden: bool,
    skip_subtotals: bool,
    on_num: &mut impl FnMut(f64),
) -> Result<(), String> {
    for arg in args {
        match arg {
            Expr::Range(rr) => {
                let sheets = resolve_sheet_indices(rr, ctx)?;
                for s_idx in sheets {
                    let sheet = &ctx.wb.sheets[s_idx];
                    if sheet.row_count == 0 || sheet.col_count() == 0 {
                        continue;
                    }
                    let (r0, r1_raw, c0, c1_raw) = read_range_bounds_for_sheet(rr, s_idx, ctx);
                    let r1 = r1_raw.min(sheet.row_count.saturating_sub(1));
                    let c1 = c1_raw.min(sheet.col_count().saturating_sub(1));
                    if r0 > r1 || c0 > c1 {
                        continue;
                    }
                    let non_empty_cols: Vec<usize> = (c0..=c1)
                        .filter(|&c| {
                            !matches!(sheet.columns[c], anvilgrid_core::ColumnData::Empty { .. })
                        })
                        .collect();
                    if non_empty_cols.is_empty() {
                        continue;
                    }
                    for r in r0..=r1 {
                        if (skip_filtered || skip_manual_hidden)
                            && !is_row_visible(ctx.wb, s_idx, r, skip_manual_hidden)
                        {
                            continue;
                        }
                        for &c in &non_empty_cols {
                            if skip_subtotals && is_subtotal_formula_cell(sheet, r, c) {
                                continue;
                            }
                            if let Some(n) = sheet.columns[c].get_numeric(r) {
                                on_num(n);
                            } else if let CellValue::Error(e) =
                                sheet.get_cell(r, c, &ctx.wb.string_pool)
                            {
                                return Err(e);
                            }
                        }
                    }
                }
            }
            Expr::Name(name) => {
                let key = name.trim().to_uppercase();
                let is_cycle = ACTIVE_DEFINED_NAMES.with(|stk| {
                    let b = stk.borrow();
                    b.len() >= 16 || b.iter().any(|x| x == &key)
                });
                if is_cycle {
                    return Err("#REF!".to_string());
                } else if let Some(resolved) = resolve_defined_name_expr(&key, ctx) {
                    ACTIVE_DEFINED_NAMES.with(|stk| stk.borrow_mut().push(key));
                    let sub = stream_numbers_ex(
                        &[resolved],
                        ctx,
                        skip_filtered,
                        skip_manual_hidden,
                        skip_subtotals,
                        on_num,
                    );
                    ACTIVE_DEFINED_NAMES.with(|stk| {
                        stk.borrow_mut().pop();
                    });
                    sub?;
                } else {
                    return Err("#NAME?".to_string());
                }
            }
            other => {
                let v = eval_expr(other, ctx);
                let mut tmp = Vec::new();
                push_val_numbers(v, &mut tmp)?;
                for n in tmp {
                    on_num(n);
                }
            }
        }
    }
    Ok(())
}

/// Sıfır bellek tahsisli (streaming) sayım: `COUNT` (mode=0), `COUNTA` (mode=1), `COUNTBLANK` (mode=2)
/// ve `SUBTOTAL(2|3|102|103)` için `ColumnData::Empty` sütunlarını O(1) sürede atlayarak çalışır.
fn stream_count_ex(
    args: &[Expr],
    ctx: &EvalCtx<'_>,
    mode: u8,
    skip_filtered: bool,
    skip_manual_hidden: bool,
    skip_subtotals: bool,
) -> Result<usize, String> {
    let mut total = 0usize;
    let pool = &ctx.wb.string_pool;
    for arg in args {
        match arg {
            Expr::Range(rr) => {
                let sheets = resolve_sheet_indices(rr, ctx)?;
                for s_idx in sheets {
                    let sheet = &ctx.wb.sheets[s_idx];
                    if mode == 2 {
                        // COUNTBLANK: sonlu aralıkları (`A1:A500`) sayfanın `row_count`/`col_count()`
                        // değerine kırpma; sayfa dışı hücreler boştur ve sayılmalıdır!
                        // Yalnızca tam sütun (`r1 == usize::MAX`) / tam satır (`c1 == usize::MAX`)
                        // başvurularını sayfa boyutuna kırp.
                        let r0 = rr.r0;
                        let r1 = if rr.r1 == usize::MAX {
                            if sheet.row_count == 0 {
                                continue;
                            }
                            sheet.row_count - 1
                        } else {
                            rr.r1
                        };
                        let c0 = rr.c0;
                        let c1 = if rr.c1 == usize::MAX {
                            if sheet.col_count() == 0 {
                                continue;
                            }
                            sheet.col_count() - 1
                        } else {
                            rr.c1
                        };
                        if r0 > r1 || c0 > c1 {
                            continue;
                        }
                        let span_rows = r1 - r0 + 1;
                        for c in c0..=c1 {
                            if c >= sheet.columns.len() {
                                total = total.saturating_add(span_rows);
                                continue;
                            }
                            let col_data = &sheet.columns[c];
                            match col_data {
                                ColumnData::Empty { .. } => {
                                    total = total.saturating_add(span_rows);
                                }
                                ColumnData::Int { valid, .. }
                                | ColumnData::Float { valid, .. }
                                | ColumnData::Date { valid, .. }
                                | ColumnData::Bool { valid, .. } => {
                                    let mut non_empty = 0usize;
                                    if r0 < valid.len() {
                                        let end = r1.min(valid.len() - 1);
                                        for r in r0..=end {
                                            if valid.get(r) {
                                                non_empty += 1;
                                            }
                                        }
                                    }
                                    total = total.saturating_add(span_rows - non_empty);
                                }
                                ColumnData::Text { ids, valid } => {
                                    let mut non_blank = 0usize;
                                    if r0 < valid.len() {
                                        let end = r1.min(valid.len() - 1);
                                        for r in r0..=end {
                                            if valid.get(r) && !pool.get(ids[r]).is_empty() {
                                                non_blank += 1;
                                            }
                                        }
                                    }
                                    total = total.saturating_add(span_rows - non_blank);
                                }
                                ColumnData::Mixed { values } => {
                                    let mut non_blank = 0usize;
                                    if r0 < values.len() {
                                        let end = r1.min(values.len() - 1);
                                        for r in r0..=end {
                                            match values[r] {
                                                CompactValue::Empty => {}
                                                CompactValue::Text(id)
                                                    if pool.get(id).is_empty() => {}
                                                _ => non_blank += 1,
                                            }
                                        }
                                    }
                                    total = total.saturating_add(span_rows - non_blank);
                                }
                            }
                        }
                        continue;
                    }
                    if sheet.row_count == 0 || sheet.col_count() == 0 {
                        continue;
                    }
                    let (r0, r1_raw, c0, c1_raw) = read_range_bounds_for_sheet(rr, s_idx, ctx);
                    let r1 = r1_raw.min(sheet.row_count.saturating_sub(1));
                    let c1 = c1_raw.min(sheet.col_count().saturating_sub(1));
                    if r0 > r1 || c0 > c1 {
                        continue;
                    }
                    let check_vis = skip_filtered || skip_manual_hidden;
                    let has_subtotals = skip_subtotals && !sheet.formulas.is_empty();
                    for c in c0..=c1 {
                        let col_data = &sheet.columns[c];
                        match mode {
                            // COUNT: yalnızca sayısal hücreler (Int / Float / Date)
                            0 => match col_data {
                                ColumnData::Empty { .. }
                                | ColumnData::Text { .. }
                                | ColumnData::Bool { .. } => continue,
                                ColumnData::Int { valid, .. }
                                | ColumnData::Float { valid, .. }
                                | ColumnData::Date { valid, .. } => {
                                    let end = r1.min(valid.len().saturating_sub(1));
                                    if !check_vis && !has_subtotals {
                                        for r in r0..=end {
                                            if valid.get(r) {
                                                total += 1;
                                            }
                                        }
                                    } else {
                                        for r in r0..=end {
                                            if valid.get(r)
                                                && (!check_vis
                                                    || is_row_visible(
                                                        ctx.wb,
                                                        s_idx,
                                                        r,
                                                        skip_manual_hidden,
                                                    ))
                                                && (!has_subtotals
                                                    || !is_subtotal_formula_cell(sheet, r, c))
                                            {
                                                total += 1;
                                            }
                                        }
                                    }
                                }
                                ColumnData::Mixed { values } => {
                                    let end = r1.min(values.len().saturating_sub(1));
                                    for r in r0..=end {
                                        if matches!(
                                            values[r],
                                            CompactValue::Int(_)
                                                | CompactValue::Float(_)
                                                | CompactValue::Date(_)
                                        ) && (!check_vis
                                            || is_row_visible(
                                                ctx.wb,
                                                s_idx,
                                                r,
                                                skip_manual_hidden,
                                            ))
                                            && (!has_subtotals
                                                || !is_subtotal_formula_cell(sheet, r, c))
                                        {
                                            total += 1;
                                        }
                                    }
                                }
                            },
                            // COUNTA: boş olmayan tüm hücreler
                            _ => match col_data {
                                ColumnData::Empty { .. } => continue,
                                ColumnData::Int { valid, .. }
                                | ColumnData::Float { valid, .. }
                                | ColumnData::Date { valid, .. }
                                | ColumnData::Bool { valid, .. }
                                | ColumnData::Text { valid, .. } => {
                                    let end = r1.min(valid.len().saturating_sub(1));
                                    if !check_vis && !has_subtotals {
                                        for r in r0..=end {
                                            if valid.get(r) {
                                                total += 1;
                                            }
                                        }
                                    } else {
                                        for r in r0..=end {
                                            if valid.get(r)
                                                && (!check_vis
                                                    || is_row_visible(
                                                        ctx.wb,
                                                        s_idx,
                                                        r,
                                                        skip_manual_hidden,
                                                    ))
                                                && (!has_subtotals
                                                    || !is_subtotal_formula_cell(sheet, r, c))
                                            {
                                                total += 1;
                                            }
                                        }
                                    }
                                }
                                ColumnData::Mixed { values } => {
                                    let end = r1.min(values.len().saturating_sub(1));
                                    for r in r0..=end {
                                        if !matches!(values[r], CompactValue::Empty)
                                            && (!check_vis
                                                || is_row_visible(
                                                    ctx.wb,
                                                    s_idx,
                                                    r,
                                                    skip_manual_hidden,
                                                ))
                                            && (!has_subtotals
                                                || !is_subtotal_formula_cell(sheet, r, c))
                                        {
                                            total += 1;
                                        }
                                    }
                                }
                            },
                        }
                    }
                }
            }
            Expr::Name(name) => {
                let key = name.trim().to_uppercase();
                let is_cycle = ACTIVE_DEFINED_NAMES.with(|stk| {
                    let b = stk.borrow();
                    b.len() >= 16 || b.iter().any(|x| x == &key)
                });
                if is_cycle {
                    // Orijinal davranışla uyumlu: COUNT/COUNTA/COUNTBLANK hata değerini sayım kuralına göre işler
                    if mode == 1 {
                        total += 1;
                    }
                } else if let Some(resolved) = resolve_defined_name_expr(&key, ctx) {
                    ACTIVE_DEFINED_NAMES.with(|stk| stk.borrow_mut().push(key));
                    let sub = stream_count_ex(
                        &[resolved],
                        ctx,
                        mode,
                        skip_filtered,
                        skip_manual_hidden,
                        skip_subtotals,
                    );
                    ACTIVE_DEFINED_NAMES.with(|stk| {
                        stk.borrow_mut().pop();
                    });
                    total += sub?;
                } else if mode == 1 {
                    total += 1;
                }
            }
            other => {
                let v = eval_expr(other, ctx);
                let mut flat = Vec::new();
                flatten_val_into(v, &mut flat);
                for x in flat {
                    match mode {
                        0 => {
                            if matches!(x, Val::Num(_)) {
                                total += 1;
                            }
                        }
                        1 => {
                            if !matches!(x, Val::Empty) {
                                total += 1;
                            }
                        }
                        _ => {
                            if matches!(x, Val::Empty) || matches!(x, Val::Text(ref s) if s.is_empty())
                            {
                                total += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(total)
}

#[inline]
fn eval_num_arg(expr: &Expr, ctx: &EvalCtx<'_>) -> Result<f64, String> {
    eval_expr(expr, ctx).as_num()
}

#[inline]
fn eval_text_arg(expr: &Expr, ctx: &EvalCtx<'_>) -> Result<String, String> {
    eval_expr(expr, ctx).as_text()
}

#[inline]
fn eval_bool_arg(expr: &Expr, ctx: &EvalCtx<'_>) -> Result<bool, String> {
    eval_expr(expr, ctx).as_bool()
}

fn eval_opt_bool_arg(
    args: &[Expr],
    idx: usize,
    ctx: &EvalCtx<'_>,
    default: bool,
) -> Result<bool, String> {
    match args.get(idx) {
        None => Ok(default),
        Some(e) => {
            let v = eval_expr(e, ctx);
            if matches!(v, Val::Empty) || matches!(&v, Val::Text(s) if s.is_empty()) {
                Ok(default)
            } else {
                v.as_bool()
            }
        }
    }
}

fn eval_function(name: &str, args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    match name {
        // =================== MATEMATİK & İSTATİSTİK ===================
        "SUM" => {
            let mut sum = 0.0_f64;
            match stream_numbers_ex(args, ctx, false, false, false, &mut |x| sum += x) {
                Ok(()) => Val::Num(sum),
                Err(e) => Val::Error(e),
            }
        }
        "SUMSQ" => {
            let mut sum = 0.0_f64;
            match stream_numbers_ex(args, ctx, false, false, false, &mut |x| sum += x * x) {
                Ok(()) => Val::Num(sum),
                Err(e) => Val::Error(e),
            }
        }
        "SUBTOTAL" => eval_subtotal(args, ctx),
        "AVERAGE" => {
            let mut sum = 0.0_f64;
            let mut cnt = 0usize;
            match stream_numbers_ex(args, ctx, false, false, false, &mut |x| {
                sum += x;
                cnt += 1;
            }) {
                Ok(()) if cnt == 0 => Val::Error("#DIV/0!".to_string()),
                Ok(()) => Val::Num(sum / cnt as f64),
                Err(e) => Val::Error(e),
            }
        }
        "COUNT" => match stream_count_ex(args, ctx, 0, false, false, false) {
            Ok(cnt) => Val::Num(cnt as f64),
            Err(e) => Val::Error(e),
        },
        "COUNTA" => match stream_count_ex(args, ctx, 1, false, false, false) {
            Ok(cnt) => Val::Num(cnt as f64),
            Err(e) => Val::Error(e),
        },
        "COUNTBLANK" => {
            if args.is_empty() {
                return Val::Error("#VALUE!".to_string());
            }
            match stream_count_ex(args, ctx, 2, false, false, false) {
                Ok(cnt) => Val::Num(cnt as f64),
                Err(e) => Val::Error(e),
            }
        }
        "MIN" => {
            let mut min_v = f64::INFINITY;
            let mut any = false;
            match stream_numbers_ex(args, ctx, false, false, false, &mut |x| {
                if x < min_v {
                    min_v = x;
                }
                any = true;
            }) {
                Ok(()) if !any => Val::Num(0.0),
                Ok(()) => Val::Num(min_v),
                Err(e) => Val::Error(e),
            }
        }
        "MAX" => {
            let mut max_v = f64::NEG_INFINITY;
            let mut any = false;
            match stream_numbers_ex(args, ctx, false, false, false, &mut |x| {
                if x > max_v {
                    max_v = x;
                }
                any = true;
            }) {
                Ok(()) if !any => Val::Num(0.0),
                Ok(()) => Val::Num(max_v),
                Err(e) => Val::Error(e),
            }
        }
        "MEDIAN" => match collect_numbers(args, ctx, false) {
            Ok(mut nums) if !nums.is_empty() => {
                nums.sort_by(|a, b| a.total_cmp(b));
                let m = nums.len();
                let res = if m % 2 == 1 {
                    nums[m / 2]
                } else {
                    (nums[m / 2 - 1] + nums[m / 2]) * 0.5
                };
                Val::Num(res)
            }
            Ok(_) => Val::Error("#NUM!".to_string()),
            Err(e) => Val::Error(e),
        },
        "PRODUCT" => match collect_numbers(args, ctx, false) {
            Ok(nums) if nums.is_empty() => Val::Num(0.0),
            Ok(nums) => Val::Num(nums.into_iter().product()),
            Err(e) => Val::Error(e),
        },
        "SUMPRODUCT" => eval_sumproduct(args, ctx),
        "ROUND" => eval_round(args, ctx, 0),
        "ROUNDUP" => eval_round(args, ctx, 1),
        "ROUNDDOWN" => eval_round(args, ctx, -1),
        "INT" => eval_single_num(args, ctx, |x| Ok(x.floor())),
        "ABS" => eval_single_num(args, ctx, |x| Ok(x.abs())),
        "SQRT" => eval_single_num(args, ctx, |x| {
            if x < 0.0 {
                Err("#NUM!".to_string())
            } else {
                Ok(x.sqrt())
            }
        }),
        "MOD" => eval_two_nums(args, ctx, |a, b| {
            if b == 0.0 {
                Err("#DIV/0!".to_string())
            } else {
                Ok(a - b * (a / b).floor())
            }
        }),
        "POWER" => eval_two_nums(args, ctx, |a, b| {
            let r = a.powf(b);
            if r.is_finite() {
                Ok(r)
            } else {
                Err("#NUM!".to_string())
            }
        }),

        // =================== KOŞULLU İSTATİSTİK ===================
        "COUNTIF" => eval_countif(args, ctx),
        "COUNTIFS" => eval_countifs(args, ctx),
        "SUMIF" => eval_sum_or_avg_if(args, ctx, false),
        "AVERAGEIF" => eval_sum_or_avg_if(args, ctx, true),
        "SUMIFS" => eval_sumifs(args, ctx),

        // =================== MANTIKSAL ===================
        "IF" => {
            if args.len() < 2 {
                return Val::Error("#VALUE!".to_string());
            }
            let cond = eval_expr(&args[0], ctx);
            match cond.as_bool() {
                Ok(true) => eval_expr(&args[1], ctx),
                Ok(false) => {
                    if args.len() >= 3 {
                        eval_expr(&args[2], ctx)
                    } else {
                        Val::Bool(false)
                    }
                }
                Err(e) => Val::Error(e),
            }
        }
        "IFS" => {
            if args.len() < 2 || args.len() % 2 != 0 {
                return Val::Error("#VALUE!".to_string());
            }
            for pair in args.chunks_exact(2) {
                match eval_expr(&pair[0], ctx).as_bool() {
                    Ok(true) => return eval_expr(&pair[1], ctx),
                    Ok(false) => {}
                    Err(e) => return Val::Error(e),
                }
            }
            Val::Error("#N/A".to_string())
        }
        "AND" => eval_logic_fold(args, ctx, true),
        "OR" => eval_logic_fold(args, ctx, false),
        "XOR" => match collect_arg_values(args, ctx, false) {
            Ok(vals) => {
                let mut trues = 0usize;
                for v in vals {
                    if let Val::Error(e) = v {
                        return Val::Error(e);
                    }
                    if matches!(v, Val::Bool(true)) || matches!(v, Val::Num(n) if n != 0.0) {
                        trues += 1;
                    }
                }
                Val::Bool(trues % 2 == 1)
            }
            Err(e) => Val::Error(e),
        },
        "NOT" => {
            let Some(a) = args.first() else {
                return Val::Error("#VALUE!".to_string());
            };
            match eval_expr(a, ctx).as_bool() {
                Ok(b) => Val::Bool(!b),
                Err(e) => Val::Error(e),
            }
        }
        "IFERROR" => {
            if args.len() < 2 {
                return Val::Error("#VALUE!".to_string());
            }
            let v = eval_expr(&args[0], ctx);
            if v.is_error() {
                eval_expr(&args[1], ctx)
            } else {
                v
            }
        }
        "IFNA" => {
            if args.len() < 2 {
                return Val::Error("#VALUE!".to_string());
            }
            let v = eval_expr(&args[0], ctx);
            if matches!(&v, Val::Error(e) if e == "#N/A") {
                eval_expr(&args[1], ctx)
            } else {
                v
            }
        }
        "SWITCH" => {
            if args.len() < 3 {
                return Val::Error("#VALUE!".to_string());
            }
            let target = eval_expr(&args[0], ctx);
            if target.is_error() {
                return target;
            }
            let mut i = 1;
            while i + 1 < args.len() {
                let cand = eval_expr(&args[i], ctx);
                if cand.is_error() {
                    return cand;
                }
                if compare_vals(&target, &cand) == std::cmp::Ordering::Equal {
                    return eval_expr(&args[i + 1], ctx);
                }
                i += 2;
            }
            if i < args.len() {
                eval_expr(&args[i], ctx)
            } else {
                Val::Error("#N/A".to_string())
            }
        }
        "TRUE" => Val::Bool(true),
        "FALSE" => Val::Bool(false),

        // =================== ARAMA & BAŞVURU ===================
        "VLOOKUP" => eval_vlookup(args, ctx),
        "HLOOKUP" => eval_hlookup(args, ctx),
        "XLOOKUP" => eval_xlookup(args, ctx),
        "FILTER" => eval_filter(args, ctx),
        "UNIQUE" => eval_unique(args, ctx),
        "SORT" => eval_sort(args, ctx),
        "SEQUENCE" => eval_sequence(args, ctx),
        "INDEX" => eval_index(args, ctx),
        "MATCH" => eval_match(args, ctx),
        "INDIRECT" => eval_indirect(args, ctx),
        "OFFSET" => eval_offset(args, ctx),
        "ROW" => match args.first() {
            None => Val::Num((ctx.cur_row + 1) as f64),
            Some(Expr::Cell(c)) => Val::Num((c.row + 1) as f64),
            Some(Expr::Range(r)) => Val::Num((r.r0 + 1) as f64),
            _ => Val::Error("#VALUE!".to_string()),
        },
        "COLUMN" => match args.first() {
            None => Val::Num((ctx.cur_col + 1) as f64),
            Some(Expr::Cell(c)) => Val::Num((c.col + 1) as f64),
            Some(Expr::Range(r)) => Val::Num((r.c0 + 1) as f64),
            _ => Val::Error("#VALUE!".to_string()),
        },
        "ROWS" => match args.first() {
            Some(Expr::Range(r)) => match read_range_bounds(r, ctx) {
                Ok((_, r0, r1, _, _)) => Val::Num(if r1 >= r0 { (r1 - r0 + 1) as f64 } else { 0.0 }),
                Err(e) => Val::Error(e),
            },
            Some(Expr::Cell(_)) => Val::Num(1.0),
            _ => Val::Error("#VALUE!".to_string()),
        },
        "COLUMNS" => match args.first() {
            Some(Expr::Range(r)) => match read_range_bounds(r, ctx) {
                Ok((_, _, _, c0, c1)) => Val::Num(if c1 >= c0 { (c1 - c0 + 1) as f64 } else { 0.0 }),
                Err(e) => Val::Error(e),
            },
            Some(Expr::Cell(_)) => Val::Num(1.0),
            _ => Val::Error("#VALUE!".to_string()),
        },

        // =================== METİN ===================
        "CONCAT" | "CONCATENATE" => match collect_arg_values(args, ctx, false) {
            Ok(vals) => {
                let mut s = String::new();
                for v in vals {
                    match v.as_text() {
                        Ok(t) => s.push_str(&t),
                        Err(e) => return Val::Error(e),
                    }
                }
                Val::Text(s)
            }
            Err(e) => Val::Error(e),
        },
        "TEXTJOIN" => eval_textjoin(args, ctx),
        "LEFT" => eval_left_right(args, ctx, true),
        "RIGHT" => eval_left_right(args, ctx, false),
        "MID" => eval_mid(args, ctx),
        "LEN" => eval_single_text(args, ctx, |s| Val::Num(s.chars().count() as f64)),
        "TRIM" => eval_single_text(args, ctx, |s| {
            let cleaned: Vec<&str> = s.split_whitespace().collect();
            Val::Text(cleaned.join(" "))
        }),
        "UPPER" => eval_single_text(args, ctx, |s| Val::Text(crate::locale::to_upper_tr(&s))),
        "LOWER" => eval_single_text(args, ctx, |s| Val::Text(s.to_lowercase())),
        "PROPER" => eval_single_text(args, ctx, |s| Val::Text(proper_case(&s))),
        "SUBSTITUTE" => eval_substitute(args, ctx),
        "FIND" => eval_find_search(args, ctx, true),
        "SEARCH" => eval_find_search(args, ctx, false),
        "VALUE" => {
            let Some(a) = args.first() else {
                return Val::Error("#VALUE!".to_string());
            };
            match eval_expr(a, ctx).as_num() {
                Ok(n) => Val::Num(n),
                Err(e) => Val::Error(e),
            }
        }
        "REPT" => {
            if args.len() < 2 {
                return Val::Error("#VALUE!".to_string());
            }
            let s = match eval_text_arg(&args[0], ctx) {
                Ok(v) => v,
                Err(e) => return Val::Error(e),
            };
            let n = match eval_num_arg(&args[1], ctx) {
                Ok(v) => v,
                Err(e) => return Val::Error(e),
            };
            if n < 0.0 || !n.is_finite() {
                return Val::Error("#VALUE!".to_string());
            }
            let times = n.floor() as usize;
            if s.chars().count().saturating_mul(times) > 32_767 {
                return Val::Error("#VALUE!".to_string());
            }
            Val::Text(s.repeat(times))
        }

        // =================== TARİH & BİLGİ ===================
        "TODAY" => {
            let now = Local::now().date_naive();
            Val::Num(naive_date_to_excel(now))
        }
        "NOW" => {
            let now = Local::now();
            let d = naive_date_to_excel(now.date_naive());
            let frac = (now.hour() * 3600 + now.minute() * 60 + now.second()) as f64 / 86_400.0;
            Val::Num(d + frac)
        }
        "DATE" => {
            if args.len() < 3 {
                return Val::Error("#VALUE!".to_string());
            }
            let y = match eval_num_arg(&args[0], ctx) {
                Ok(v) => v,
                Err(e) => return Val::Error(e),
            };
            let m = match eval_num_arg(&args[1], ctx) {
                Ok(v) => v,
                Err(e) => return Val::Error(e),
            };
            let d = match eval_num_arg(&args[2], ctx) {
                Ok(v) => v,
                Err(e) => return Val::Error(e),
            };
            if !y.is_finite() || !m.is_finite() || !d.is_finite() {
                return Val::Error("#NUM!".to_string());
            }
            let y_t = y.trunc();
            let m_t = m.trunc();
            let d_t = d.trunc();
            if y_t < (i64::MIN as f64)
                || y_t >= (i64::MAX as f64)
                || m_t < (i64::MIN as f64)
                || m_t >= (i64::MAX as f64)
                || d_t < (i64::MIN as f64)
                || d_t >= (i64::MAX as f64)
            {
                return Val::Error("#NUM!".to_string());
            }
            let y_i = y_t as i64;
            let m_i = m_t as i64;
            let d_i = d_t as i64;
            let base_y = if (0..1900).contains(&y_i) { 1900 + y_i } else { y_i };
            let Some(m_off) = m_i.checked_sub(1) else {
                return Val::Error("#NUM!".to_string());
            };
            let Some(d_off) = d_i.checked_sub(1) else {
                return Val::Error("#NUM!".to_string());
            };
            let Some(total_months) = base_y.checked_mul(12).and_then(|v| v.checked_add(m_off)) else {
                return Val::Error("#NUM!".to_string());
            };
            let adj_y = total_months.div_euclid(12);
            let Ok(adj_y_i32) = i32::try_from(adj_y) else {
                return Val::Error("#NUM!".to_string());
            };
            let adj_m = (total_months.rem_euclid(12) + 1) as u32;
            let Some(day_delta) = chrono::Duration::try_days(d_off) else {
                return Val::Error("#NUM!".to_string());
            };
            match NaiveDate::from_ymd_opt(adj_y_i32, adj_m, 1)
                .and_then(|first| first.checked_add_signed(day_delta))
            {
                Some(dt) => Val::Num(naive_date_to_excel(dt)),
                None => Val::Error("#NUM!".to_string()),
            }
        }
        "YEAR" => eval_date_part(args, ctx, 0),
        "MONTH" => eval_date_part(args, ctx, 1),
        "DAY" => eval_date_part(args, ctx, 2),
        "ISBLANK" => match args.first().map(|a| eval_expr(a, ctx)) {
            Some(Val::Empty) => Val::Bool(true),
            _ => Val::Bool(false),
        },
        "ISNUMBER" => match args.first().map(|a| eval_expr(a, ctx)) {
            Some(Val::Num(_)) => Val::Bool(true),
            _ => Val::Bool(false),
        },
        "ISTEXT" => match args.first().map(|a| eval_expr(a, ctx)) {
            Some(Val::Text(_)) => Val::Bool(true),
            _ => Val::Bool(false),
        },
        "ISERROR" => match args.first().map(|a| eval_expr(a, ctx)) {
            Some(Val::Error(_)) => Val::Bool(true),
            _ => Val::Bool(false),
        },
        "ISNA" => match args.first().map(|a| eval_expr(a, ctx)) {
            Some(Val::Error(e)) if e == "#N/A" => Val::Bool(true),
            _ => Val::Bool(false),
        },
        "ISLOGICAL" => match args.first().map(|a| eval_expr(a, ctx)) {
            Some(Val::Bool(_)) => Val::Bool(true),
            _ => Val::Bool(false),
        },
        "ISFORMULA" => match args.first() {
            Some(Expr::Cell(cr)) => {
                if let Some(s_idx) = resolve_sheet_idx(cr.sheet.as_deref(), ctx) {
                    Val::Bool(
                        ctx.wb.sheets[s_idx]
                            .formulas
                            .contains_key(&(cr.row as u32, cr.col as u32)),
                    )
                } else {
                    Val::Error("#REF!".to_string())
                }
            }
            _ => Val::Bool(false),
        },

        // =================== FİNANSAL (v4.0 & v9.1) ===================
        "PMT" => eval_pmt(args, ctx),
        "RATE" => eval_rate(args, ctx),
        "IPMT" => eval_ipmt(args, ctx),
        "PPMT" => eval_ppmt(args, ctx),
        "SLN" => eval_sln(args, ctx),
        "DB" => eval_db(args, ctx),
        "DDB" => eval_ddb(args, ctx),
        "FV" => eval_fv(args, ctx),
        "PV" => eval_pv(args, ctx),
        "NPV" => eval_npv(args, ctx),
        "NPER" => eval_nper(args, ctx),

        // =================== İLERİ MATEMATİK & TRİGONOMETRİ (v4.0) ===================
        "CEILING" | "CEILING.MATH" => eval_two_nums(args, ctx, |n, sig| {
            if sig == 0.0 {
                Ok(0.0)
            } else {
                Ok((n / sig).ceil() * sig)
            }
        }),
        "FLOOR" | "FLOOR.MATH" => eval_two_nums(args, ctx, |n, sig| {
            if sig == 0.0 {
                Err("#DIV/0!".to_string())
            } else {
                Ok((n / sig).floor() * sig)
            }
        }),
        "SIGN" => eval_single_num(args, ctx, |n| {
            Ok(if n > 0.0 {
                1.0
            } else if n < 0.0 {
                -1.0
            } else {
                0.0
            })
        }),
        "PI" => Val::Num(std::f64::consts::PI),
        "LN" => eval_single_num(args, ctx, |n| {
            if n <= 0.0 {
                Err("#NUM!".to_string())
            } else {
                Ok(n.ln())
            }
        }),
        "LOG10" => eval_single_num(args, ctx, |n| {
            if n <= 0.0 {
                Err("#NUM!".to_string())
            } else {
                Ok(n.log10())
            }
        }),
        "LOG" => {
            let Some(a0) = args.first() else {
                return Val::Error("#VALUE!".to_string());
            };
            let n = match eval_num_arg(a0, ctx) {
                Ok(v) => v,
                Err(e) => return Val::Error(e),
            };
            let base = match eval_opt_num_arg(args, 1, ctx, 10.0) {
                Ok(v) => v,
                Err(e) => return Val::Error(e),
            };
            if n <= 0.0 || base <= 0.0 || (base - 1.0).abs() < 1e-12 {
                Val::Error("#NUM!".to_string())
            } else {
                Val::Num(n.log(base))
            }
        }
        "EXP" => eval_single_num(args, ctx, |n| Ok(n.exp())),
        "SIN" => eval_single_num(args, ctx, |n| Ok(n.sin())),
        "COS" => eval_single_num(args, ctx, |n| Ok(n.cos())),
        "TAN" => eval_single_num(args, ctx, |n| Ok(n.tan())),
        "DEGREES" => eval_single_num(args, ctx, |n| Ok(n.to_degrees())),
        "RADIANS" => eval_single_num(args, ctx, |n| Ok(n.to_radians())),
        "FACT" => eval_single_num(args, ctx, |n| {
            if n < 0.0 || n > 170.0 {
                Err("#NUM!".to_string())
            } else {
                let mut acc = 1.0_f64;
                for i in 2..=(n.floor() as u64) {
                    acc *= i as f64;
                }
                Ok(acc)
            }
        }),
        "RAND" => {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(123456);
            let mixed = nanos.wrapping_mul(2654435761) ^ ((ctx.cur_row as u32) << 13) ^ (ctx.cur_col as u32);
            Val::Num((mixed as f64) / (u32::MAX as f64))
        }
        "RANDBETWEEN" => eval_two_nums(args, ctx, |lo, hi| {
            let a = lo.ceil() as i64;
            let b = hi.floor() as i64;
            if a > b {
                return Err("#NUM!".to_string());
            }
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos() as u64)
                .unwrap_or(42);
            let span = (b - a + 1) as u64;
            let mixed = nanos.wrapping_mul(6364136223846793005).wrapping_add(ctx.cur_row as u64 + 1);
            Ok((a + (mixed % span) as i64) as f64)
        }),

        // =================== İLERİ İSTATİSTİK & KOŞULLU (v4.0) ===================
        "LARGE" => eval_kth_extreme(args, ctx, true),
        "SMALL" => eval_kth_extreme(args, ctx, false),
        "RANK" | "RANK.EQ" => eval_rank(args, ctx),
        "STDEV" | "STDEV.S" => eval_variance_or_stdev(args, ctx, true, true),
        "STDEV.P" | "STDEVP" => eval_variance_or_stdev(args, ctx, false, true),
        "VAR" | "VAR.S" => eval_variance_or_stdev(args, ctx, true, false),
        "VAR.P" | "VARP" => eval_variance_or_stdev(args, ctx, false, false),
        "PERCENTILE" | "PERCENTILE.INC" => eval_percentile(args, ctx),
        "AVERAGEIFS" => eval_multi_cond_agg(args, ctx, 0),
        "MAXIFS" => eval_multi_cond_agg(args, ctx, 1),
        "MINIFS" => eval_multi_cond_agg(args, ctx, 2),

        // =================== İLERİ TARİH, METİN & ARAMA (v4.0) ===================
        "EOMONTH" => eval_edate_or_eomonth(args, ctx, true),
        "EDATE" => eval_edate_or_eomonth(args, ctx, false),
        "WEEKDAY" => eval_weekday(args, ctx),
        "NETWORKDAYS" => eval_networkdays(args, ctx),
        "TEXT" => eval_text_format(args, ctx),
        "EXACT" => {
            if args.len() < 2 {
                return Val::Error("#VALUE!".to_string());
            }
            match (eval_expr(&args[0], ctx).as_text(), eval_expr(&args[1], ctx).as_text()) {
                (Ok(a), Ok(b)) => Val::Bool(a == b),
                (Err(e), _) | (_, Err(e)) => Val::Error(e),
            }
        }
        "CLEAN" => eval_single_text(args, ctx, |s| {
            Val::Text(s.chars().filter(|c| !c.is_control()).collect())
        }),
        "CHOOSE" => {
            if args.len() < 2 {
                return Val::Error("#VALUE!".to_string());
            }
            let idx_f = match eval_num_arg(&args[0], ctx) {
                Ok(v) => v,
                Err(e) => return Val::Error(e),
            };
            let idx = idx_f.floor() as isize;
            if idx < 1 || (idx as usize) >= args.len() {
                Val::Error("#VALUE!".to_string())
            } else {
                eval_expr(&args[idx as usize], ctx)
            }
        }
        _ => Val::Error("#NAME?".to_string()),
    }
}

// =================== ÖZEL FONKSİYON YARDIMCILARI ===================

fn eval_subtotal(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 2 {
        return Val::Error("#VALUE!".to_string());
    }
    let v_code = eval_expr(&args[0], ctx);
    if v_code.is_error() {
        return v_code;
    }
    let Ok(code_f) = v_code.as_num() else {
        return Val::Error("#VALUE!".to_string());
    };
    let code = code_f.trunc() as i32;
    // Standart SUBTOTAL:
    // - 1..=11: yalnızca AutoFilter ile gizlenen satırları atlar (manuel gizli satırları DAHİL eder!)
    // - 101..=111: hem AutoFilter hem manuel gizlenen satırları atlar!
    let (base, skip_manual_hidden) = if (1..=11).contains(&code) {
        (code, false)
    } else if (101..=111).contains(&code) {
        (code - 100, true)
    } else {
        return Val::Error("#VALUE!".to_string());
    };
    let skip_filtered = true;
    let rest = &args[1..];
    match base {
        1 => match collect_numbers_ex(rest, ctx, skip_filtered, skip_manual_hidden, true) {
            Ok(n) if n.is_empty() => Val::Error("#DIV/0!".to_string()),
            Ok(n) => Val::Num(n.iter().sum::<f64>() / n.len() as f64),
            Err(e) => Val::Error(e),
        },
        2 => match stream_count_ex(rest, ctx, 0, skip_filtered, skip_manual_hidden, true) {
            Ok(cnt) => Val::Num(cnt as f64),
            Err(e) => Val::Error(e),
        },
        3 => match stream_count_ex(rest, ctx, 1, skip_filtered, skip_manual_hidden, true) {
            Ok(cnt) => Val::Num(cnt as f64),
            Err(e) => Val::Error(e),
        },
        4 => match collect_numbers_ex(rest, ctx, skip_filtered, skip_manual_hidden, true) {
            Ok(n) if n.is_empty() => Val::Num(0.0),
            Ok(n) => Val::Num(n.into_iter().fold(f64::NEG_INFINITY, f64::max)),
            Err(e) => Val::Error(e),
        },
        5 => match collect_numbers_ex(rest, ctx, skip_filtered, skip_manual_hidden, true) {
            Ok(n) if n.is_empty() => Val::Num(0.0),
            Ok(n) => Val::Num(n.into_iter().fold(f64::INFINITY, f64::min)),
            Err(e) => Val::Error(e),
        },
        6 => match collect_numbers_ex(rest, ctx, skip_filtered, skip_manual_hidden, true) {
            Ok(n) if n.is_empty() => Val::Num(0.0),
            Ok(n) => Val::Num(n.into_iter().product()),
            Err(e) => Val::Error(e),
        },
        7 => match collect_numbers_ex(rest, ctx, skip_filtered, skip_manual_hidden, true) {
            Ok(n) if n.len() < 2 => Val::Error("#DIV/0!".to_string()),
            Ok(n) => {
                let mean = n.iter().sum::<f64>() / n.len() as f64;
                let var = n.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n.len() - 1) as f64;
                Val::Num(var.sqrt())
            }
            Err(e) => Val::Error(e),
        },
        8 => match collect_numbers_ex(rest, ctx, skip_filtered, skip_manual_hidden, true) {
            Ok(n) if n.is_empty() => Val::Error("#DIV/0!".to_string()),
            Ok(n) => {
                let mean = n.iter().sum::<f64>() / n.len() as f64;
                let var = n.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n.len() as f64;
                Val::Num(var.sqrt())
            }
            Err(e) => Val::Error(e),
        },
        9 => match collect_numbers_ex(rest, ctx, skip_filtered, skip_manual_hidden, true) {
            Ok(n) => Val::Num(n.iter().sum()),
            Err(e) => Val::Error(e),
        },
        10 => match collect_numbers_ex(rest, ctx, skip_filtered, skip_manual_hidden, true) {
            Ok(n) if n.len() < 2 => Val::Error("#DIV/0!".to_string()),
            Ok(n) => {
                let mean = n.iter().sum::<f64>() / n.len() as f64;
                let var = n.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n.len() - 1) as f64;
                Val::Num(var)
            }
            Err(e) => Val::Error(e),
        },
        11 => match collect_numbers_ex(rest, ctx, skip_filtered, skip_manual_hidden, true) {
            Ok(n) if n.is_empty() => Val::Error("#DIV/0!".to_string()),
            Ok(n) => {
                let mean = n.iter().sum::<f64>() / n.len() as f64;
                let var = n.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n.len() as f64;
                Val::Num(var)
            }
            Err(e) => Val::Error(e),
        },
        _ => Val::Error("#VALUE!".to_string()),
    }
}

fn eval_sumproduct(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.is_empty() {
        return Val::Error("#VALUE!".to_string());
    }
    let mut matrices: Vec<Vec<Vec<Val>>> = Vec::with_capacity(args.len());
    let mut target_r = 1usize;
    let mut target_c = 1usize;
    for a in args {
        let mat = match eval_matrix(a, ctx) {
            Ok(m) => m,
            Err(e) => return Val::Error(e),
        };
        let r = mat.len();
        let c = mat.first().map(|row| row.len()).unwrap_or(0);
        if r == 0 || c == 0 {
            return Val::Error("#VALUE!".to_string());
        }
        if !(r == 1 && c == 1) {
            if target_r == 1 && target_c == 1 {
                target_r = r;
                target_c = c;
            } else if r != target_r || c != target_c {
                return Val::Error("#VALUE!".to_string());
            }
        }
        matrices.push(mat);
    }

    let mut sum = 0.0;
    for r in 0..target_r {
        for c in 0..target_c {
            let mut prod = 1.0;
            for m in &matrices {
                let v = if m.len() == 1 && m[0].len() == 1 {
                    m[0][0].scalar_top_left()
                } else {
                    m[r][c].scalar_top_left()
                };
                match v {
                    Val::Error(e) => return Val::Error(e.clone()),
                    Val::Num(n) => prod *= *n,
                    Val::Bool(b) => prod *= if *b { 1.0 } else { 0.0 },
                    _ => prod *= 0.0,
                }
            }
            sum += prod;
        }
    }
    Val::Num(if sum == 0.0 { 0.0 } else { sum })
}

fn eval_round(args: &[Expr], ctx: &EvalCtx<'_>, dir: i8) -> Val {
    if args.len() < 2 {
        return Val::Error("#VALUE!".to_string());
    }
    let v0 = eval_expr(&args[0], ctx);
    if v0.is_error() {
        return v0;
    }
    let v1 = eval_expr(&args[1], ctx);
    if v1.is_error() {
        return v1;
    }
    let (Ok(n), Ok(digits)) = (v0.as_num(), v1.as_num()) else {
        return Val::Error("#VALUE!".to_string());
    };
    if !n.is_finite() || !digits.is_finite() {
        return Val::Error("#NUM!".to_string());
    }
    let d_i32 = digits.trunc().clamp(-320.0, 320.0) as i32;
    let res = anvilgrid_core::round_decimal_f64(n, d_i32, dir);
    if res.is_finite() {
        Val::Num(if res == 0.0 { 0.0 } else { res })
    } else {
        Val::Error("#NUM!".to_string())
    }
}

fn eval_single_num(args: &[Expr], ctx: &EvalCtx<'_>, f: impl FnOnce(f64) -> Result<f64, String>) -> Val {
    let Some(a) = args.first() else {
        return Val::Error("#VALUE!".to_string());
    };
    match eval_expr(a, ctx).as_num().and_then(f) {
        Ok(v) => Val::Num(v),
        Err(e) => Val::Error(e),
    }
}

fn eval_two_nums(
    args: &[Expr],
    ctx: &EvalCtx<'_>,
    f: impl FnOnce(f64, f64) -> Result<f64, String>,
) -> Val {
    if args.len() < 2 {
        return Val::Error("#VALUE!".to_string());
    }
    let a = match eval_num_arg(&args[0], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let b = match eval_num_arg(&args[1], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    match f(a, b) {
        Ok(v) => Val::Num(v),
        Err(e) => Val::Error(e),
    }
}

fn eval_logic_fold(args: &[Expr], ctx: &EvalCtx<'_>, is_and: bool) -> Val {
    match collect_arg_values(args, ctx, false) {
        Ok(vals) => {
            let mut found = false;
            for v in vals {
                match v {
                    Val::Error(e) => return Val::Error(e),
                    Val::Bool(b) => {
                        found = true;
                        if is_and && !b {
                            return Val::Bool(false);
                        }
                        if !is_and && b {
                            return Val::Bool(true);
                        }
                    }
                    Val::Num(n) => {
                        found = true;
                        let b = n != 0.0;
                        if is_and && !b {
                            return Val::Bool(false);
                        }
                        if !is_and && b {
                            return Val::Bool(true);
                        }
                    }
                    _ => {}
                }
            }
            if !found {
                Val::Error("#VALUE!".to_string())
            } else {
                Val::Bool(is_and)
            }
        }
        Err(e) => Val::Error(e),
    }
}

#[derive(Clone, Copy)]
enum CritCmpOp {
    Gt,
    Ge,
    Lt,
    Le,
}

/// Önceden derlenmiş Excel ölçütü: `COUNTIF`/`SUMIF`/`COUNTIFS`/`SUMIFS` içinde
/// her satırda metin ayrıştırması veya `String` tahsisi yapmadan `CompactValue` üzerinde çalışır.
enum CompiledCriteria {
    EqNum(f64),
    EqBool(bool),
    EqEmpty,
    EqError(String),
    EqEmptyOrBlankText,
    NotEmpty,
    CmpNum(CritCmpOp, f64),
    CmpText(CritCmpOp, String),
    EqNumOrText(f64, String),
    EqBoolOrText(bool, String),
    EqTextExact(String),
    EqTextWildcard(Vec<char>),
    NotTextInner(Box<CompiledCriteria>),
}

impl CompiledCriteria {
    fn compile(criteria: &Val) -> Self {
        match criteria.scalar_top_left() {
            Val::Num(cn) => Self::EqNum(*cn),
            Val::Bool(cb) => Self::EqBool(*cb),
            Val::Empty => Self::EqEmpty,
            Val::Error(ce) => Self::EqError(ce.clone()),
            Val::Array(_) => Self::EqEmpty,
            Val::Text(s) => Self::compile_text_str(s.trim()),
        }
    }

    fn compile_text_str(t: &str) -> Self {
        if let Some(rest) = t.strip_prefix(">=") {
            let r = rest.trim();
            if let Ok(cn) = r.replace(',', ".").parse::<f64>() {
                return Self::CmpNum(CritCmpOp::Ge, cn);
            }
            return Self::CmpText(CritCmpOp::Ge, lower_tr_str(r));
        }
        if let Some(rest) = t.strip_prefix("<=") {
            let r = rest.trim();
            if let Ok(cn) = r.replace(',', ".").parse::<f64>() {
                return Self::CmpNum(CritCmpOp::Le, cn);
            }
            return Self::CmpText(CritCmpOp::Le, lower_tr_str(r));
        }
        if let Some(rest) = t.strip_prefix("<>") {
            if rest.is_empty() {
                return Self::NotEmpty;
            }
            return Self::NotTextInner(Box::new(Self::compile_text_str(rest.trim())));
        }
        if let Some(rest) = t.strip_prefix('>') {
            let r = rest.trim();
            if let Ok(cn) = r.replace(',', ".").parse::<f64>() {
                return Self::CmpNum(CritCmpOp::Gt, cn);
            }
            return Self::CmpText(CritCmpOp::Gt, lower_tr_str(r));
        }
        if let Some(rest) = t.strip_prefix('<') {
            let r = rest.trim();
            if let Ok(cn) = r.replace(',', ".").parse::<f64>() {
                return Self::CmpNum(CritCmpOp::Lt, cn);
            }
            return Self::CmpText(CritCmpOp::Lt, lower_tr_str(r));
        }
        if let Some(rest) = t.strip_prefix('=') {
            if rest.is_empty() {
                return Self::EqEmpty;
            }
            return Self::compile_text_str(rest.trim());
        }
        if t.is_empty() {
            return Self::EqEmptyOrBlankText;
        }
        if let Ok(cn) = t.replace(',', ".").parse::<f64>() {
            return Self::EqNumOrText(cn, lower_tr_str(t));
        }
        let low = lower_tr_str(t);
        if t.eq_ignore_ascii_case("TRUE") || low == "doğru" {
            return Self::EqBoolOrText(true, low);
        }
        if t.eq_ignore_ascii_case("FALSE") || low == "yanlış" {
            return Self::EqBoolOrText(false, low);
        }
        if t.contains('*') || t.contains('?') {
            return Self::EqTextWildcard(low.chars().collect());
        }
        Self::EqTextExact(low)
    }

    #[inline]
    fn matches_empty(&self) -> bool {
        match self {
            Self::EqEmpty | Self::EqEmptyOrBlankText => true,
            Self::NotTextInner(inner) => !inner.matches_empty(),
            _ => false,
        }
    }

    #[inline]
    fn can_match_column(&self, col_data: &ColumnData) -> bool {
        match col_data {
            ColumnData::Empty { .. } => self.matches_empty(),
            ColumnData::Int { .. } | ColumnData::Float { .. } | ColumnData::Date { .. } => {
                self.matches_empty()
                    || matches!(
                        self,
                        Self::EqNum(_)
                            | Self::NotEmpty
                            | Self::CmpNum(_, _)
                            | Self::EqNumOrText(_, _)
                            | Self::NotTextInner(_)
                    )
            }
            ColumnData::Bool { .. } => {
                self.matches_empty()
                    || matches!(
                        self,
                        Self::EqBool(_)
                            | Self::NotEmpty
                            | Self::EqBoolOrText(_, _)
                            | Self::NotTextInner(_)
                    )
            }
            ColumnData::Text { .. } => {
                self.matches_empty()
                    || matches!(
                        self,
                        Self::NotEmpty
                            | Self::CmpText(_, _)
                            | Self::EqNumOrText(_, _)
                            | Self::EqBoolOrText(_, _)
                            | Self::EqTextExact(_)
                            | Self::EqTextWildcard(_)
                            | Self::NotTextInner(_)
                    )
            }
            ColumnData::Mixed { .. } => true,
        }
    }

    #[inline]
    fn matches_compact(&self, cv: CompactValue, pool: &StringPool) -> bool {
        match self {
            Self::EqNum(cn) => match cv {
                CompactValue::Int(i) => ((i as f64) - cn).abs() < 1e-12,
                CompactValue::Float(f) | CompactValue::Date(f) => (f - cn).abs() < 1e-12,
                _ => false,
            },
            Self::EqBool(cb) => matches!(cv, CompactValue::Bool(vb) if vb == *cb),
            Self::EqEmpty => matches!(cv, CompactValue::Empty),
            Self::EqError(ce) => {
                matches!(cv, CompactValue::Error(id) if pool.get(id) == ce.as_str())
            }
            Self::EqEmptyOrBlankText => match cv {
                CompactValue::Empty => true,
                CompactValue::Text(id) => pool.get(id).is_empty(),
                _ => false,
            },
            Self::NotEmpty => !matches!(cv, CompactValue::Empty | CompactValue::Error(_)),
            Self::CmpNum(op, cn) => {
                let vn = match cv {
                    CompactValue::Int(i) => i as f64,
                    CompactValue::Float(f) | CompactValue::Date(f) => f,
                    _ => return false,
                };
                match op {
                    CritCmpOp::Gt => vn > *cn,
                    CritCmpOp::Ge => vn >= *cn,
                    CritCmpOp::Lt => vn < *cn,
                    CritCmpOp::Le => vn <= *cn,
                }
            }
            Self::CmpText(op, target_low) => match cv {
                CompactValue::Text(id) => {
                    let ord = cmp_lower_tr_against_lowered(pool.get(id), target_low);
                    match op {
                        CritCmpOp::Gt => ord == std::cmp::Ordering::Greater,
                        CritCmpOp::Ge => ord != std::cmp::Ordering::Less,
                        CritCmpOp::Lt => ord == std::cmp::Ordering::Less,
                        CritCmpOp::Le => ord != std::cmp::Ordering::Greater,
                    }
                }
                _ => false,
            },
            Self::EqNumOrText(cn, target_low) => match cv {
                CompactValue::Int(i) => ((i as f64) - cn).abs() < 1e-12,
                CompactValue::Float(f) | CompactValue::Date(f) => (f - cn).abs() < 1e-12,
                CompactValue::Text(id) => eq_lower_tr_against_lowered(pool.get(id), target_low),
                _ => false,
            },
            Self::EqBoolOrText(cb, target_low) => match cv {
                CompactValue::Bool(vb) => vb == *cb,
                CompactValue::Text(id) => eq_lower_tr_against_lowered(pool.get(id), target_low),
                _ => false,
            },
            Self::EqTextExact(target_low) => match cv {
                CompactValue::Text(id) => eq_lower_tr_against_lowered(pool.get(id), target_low),
                _ => false,
            },
            Self::EqTextWildcard(pat) => match cv {
                CompactValue::Text(id) => wildcard_match_chars_iter(pat, lower_tr_char_iter(pool.get(id))),
                _ => false,
            },
            Self::NotTextInner(inner) => {
                if matches!(cv, CompactValue::Error(_)) {
                    false
                } else {
                    !inner.matches_compact(cv, pool)
                }
            }
        }
    }

    fn matches_val(&self, v: &Val) -> bool {
        match self {
            Self::EqNum(cn) => matches!(v, Val::Num(vn) if (vn - cn).abs() < 1e-12),
            Self::EqBool(cb) => matches!(v, Val::Bool(vb) if vb == cb),
            Self::EqEmpty => matches!(v, Val::Empty),
            Self::EqError(ce) => matches!(v, Val::Error(ve) if ve == ce),
            Self::EqEmptyOrBlankText => {
                matches!(v, Val::Empty) || matches!(v, Val::Text(s) if s.is_empty())
            }
            Self::NotEmpty => !matches!(v, Val::Empty | Val::Error(_)),
            Self::CmpNum(op, cn) => match v {
                Val::Num(vn) => match op {
                    CritCmpOp::Gt => *vn > *cn,
                    CritCmpOp::Ge => *vn >= *cn,
                    CritCmpOp::Lt => *vn < *cn,
                    CritCmpOp::Le => *vn <= *cn,
                },
                _ => false,
            },
            Self::CmpText(op, target_low) => match v {
                Val::Text(vt) => {
                    let ord = cmp_lower_tr_against_lowered(vt, target_low);
                    match op {
                        CritCmpOp::Gt => ord == std::cmp::Ordering::Greater,
                        CritCmpOp::Ge => ord != std::cmp::Ordering::Less,
                        CritCmpOp::Lt => ord == std::cmp::Ordering::Less,
                        CritCmpOp::Le => ord != std::cmp::Ordering::Greater,
                    }
                }
                _ => false,
            },
            Self::EqNumOrText(cn, target_low) => match v {
                Val::Num(vn) => (vn - cn).abs() < 1e-12,
                Val::Text(vt) => eq_lower_tr_against_lowered(vt, target_low),
                _ => false,
            },
            Self::EqBoolOrText(cb, target_low) => match v {
                Val::Bool(vb) => vb == cb,
                Val::Text(vt) => eq_lower_tr_against_lowered(vt, target_low),
                _ => false,
            },
            Self::EqTextExact(target_low) => match v {
                Val::Text(vt) => eq_lower_tr_against_lowered(vt, target_low),
                _ => false,
            },
            Self::EqTextWildcard(pat) => match v {
                Val::Text(vt) => wildcard_match_chars_iter(pat, lower_tr_char_iter(vt)),
                _ => false,
            },
            Self::NotTextInner(inner) => {
                if matches!(v, Val::Error(_)) {
                    false
                } else {
                    !inner.matches_val(v)
                }
            }
        }
    }
}

fn wildcard_match_chars_iter(p: &[char], text_iter: impl Iterator<Item = char>) -> bool {
    let t: Vec<char> = text_iter.collect();
    let (mut pi, mut ti) = (0, 0);
    let (mut star_p, mut star_t) = (None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_p = Some(pi);
            star_t = ti;
            pi += 1;
        } else if let Some(sp) = star_p {
            pi = sp + 1;
            star_t += 1;
            ti = star_t;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn wildcard_match(pat: &str, text: &str) -> bool {
    if !pat.contains('*') && !pat.contains('?') {
        return pat == text;
    }
    let p: Vec<char> = pat.chars().collect();
    wildcard_match_chars_iter(&p, text.chars())
}

#[derive(Clone, Copy, Debug)]
struct ResolvedRange {
    sheet_idx: usize,
    r0: usize,
    /// `usize::MAX` ise tam sütun başvurusu (`A:A`).
    r1: usize,
    c0: usize,
    /// `usize::MAX` ise tam satır başvurusu (`1:1`).
    c1: usize,
}

impl ResolvedRange {
    #[inline]
    fn logical_dims(self) -> (usize, usize) {
        let r1 = if self.r1 == usize::MAX {
            EXCEL_MAX_ROWS - 1
        } else {
            self.r1
        };
        let c1 = if self.c1 == usize::MAX {
            EXCEL_MAX_COLS - 1
        } else {
            self.c1
        };
        range_dims(self.r0, r1, self.c0, c1)
    }
}

/// Tek sayfalık bir aralık başvurusunu (`Expr::Range` veya ona çözümlenen `Expr::Name`)
/// sonlu sınırları (`r1`/`c1`) sayfa boyutuna kırpmadan `ResolvedRange` olarak çözümler.
fn resolve_single_sheet_range_raw(
    expr: &Expr,
    ctx: &EvalCtx<'_>,
) -> Result<Option<ResolvedRange>, String> {
    match expr {
        Expr::Range(rr) if rr.sheet_end.is_none() => {
            let Some(s_idx) = resolve_sheet_idx(rr.sheet.as_deref(), ctx) else {
                return Err("#REF!".to_string());
            };
            Ok(Some(ResolvedRange {
                sheet_idx: s_idx,
                r0: rr.r0,
                r1: rr.r1,
                c0: rr.c0,
                c1: rr.c1,
            }))
        }
        Expr::Name(nm) => {
            let key = nm.trim().to_uppercase();
            let is_cycle = ACTIVE_DEFINED_NAMES.with(|stk| {
                let b = stk.borrow();
                b.len() >= 16 || b.iter().any(|x| x == &key)
            });
            if is_cycle {
                return Err("#REF!".to_string());
            }
            let Some(resolved) = resolve_defined_name_expr(&key, ctx) else {
                return Ok(None);
            };
            ACTIVE_DEFINED_NAMES.with(|stk| stk.borrow_mut().push(key));
            let res = resolve_single_sheet_range_raw(&resolved, ctx);
            ACTIVE_DEFINED_NAMES.with(|stk| {
                stk.borrow_mut().pop();
            });
            res
        }
        _ => Ok(None),
    }
}

/// Eşleştirilmiş tek-sayfalık aralıkların (`COUNTIFS`, `SUMIFS`, `AVERAGEIFS`, `MAXIFS`, `MINIFS`,
/// `SUMIF`, `AVERAGEIF`) mantıksal Excel boyutlarını doğrular ve etkin `(satır, sütun)` sayısını döner.
/// - Sonlu aralıklar (`A1:A50`) asla sayfanın `row_count`/`col_count()` değerine kırpılmaz.
/// - Yalnızca tüm eşleştirilmiş aralıklar tam sütun (`r1 == usize::MAX`) / tam satır (`c1 == usize::MAX`)
///   ise eşleştirilmiş sayfalar arasındaki azami dolu satır/sütuna kırpılır.
fn resolve_paired_range_dims(ranges: &[ResolvedRange], wb: &Workbook) -> Option<(usize, usize)> {
    let first = *ranges.first()?;
    let (logical_rows, logical_cols) = first.logical_dims();
    for &r in &ranges[1..] {
        if r.logical_dims() != (logical_rows, logical_cols) {
            return None;
        }
    }
    let all_whole_col = ranges.iter().all(|r| r.r1 == usize::MAX);
    let all_whole_row = ranges.iter().all(|r| r.c1 == usize::MAX);
    let eff_rows = if all_whole_col {
        ranges
            .iter()
            .map(|r| wb.sheets[r.sheet_idx].row_count.saturating_sub(r.r0))
            .max()
            .unwrap_or(0)
            .min(logical_rows)
    } else {
        logical_rows
    };
    let eff_cols = if all_whole_row {
        ranges
            .iter()
            .map(|r| wb.sheets[r.sheet_idx].col_count().saturating_sub(r.c0))
            .max()
            .unwrap_or(0)
            .min(logical_cols)
    } else {
        logical_cols
    };
    Some((eff_rows, eff_cols))
}

#[inline]
fn sheet_col_compact(sheet: &anvilgrid_core::Sheet, col: usize, row: usize) -> CompactValue {
    if col < sheet.columns.len() {
        sheet.columns[col].get_compact(row)
    } else {
        CompactValue::Empty
    }
}

#[inline]
fn can_match_sheet_col(
    compiled: &CompiledCriteria,
    sheet: &anvilgrid_core::Sheet,
    col: usize,
) -> bool {
    if col < sheet.columns.len() {
        compiled.can_match_column(&sheet.columns[col])
    } else {
        compiled.matches_empty()
    }
}

#[inline]
fn sheet_col_is_empty(sheet: &anvilgrid_core::Sheet, col: usize) -> bool {
    col >= sheet.columns.len() || matches!(sheet.columns[col], ColumnData::Empty { .. })
}

#[inline]
fn sheet_col_populated_rows_from(sheet: &anvilgrid_core::Sheet, col: usize, r0: usize) -> usize {
    if col >= sheet.columns.len() {
        return 0;
    }
    match &sheet.columns[col] {
        ColumnData::Empty { .. } => 0,
        cd => cd.len().saturating_sub(r0),
    }
}

#[inline]
fn range_dims(r0: usize, r1: usize, c0: usize, c1: usize) -> (usize, usize) {
    if r0 > r1 || c0 > c1 {
        (0, 0)
    } else {
        (r1 - r0 + 1, c1 - c0 + 1)
    }
}

fn eval_countif(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 2 {
        return Val::Error("#VALUE!".to_string());
    }
    let crit_val = eval_expr(&args[1], ctx);
    let compiled = CompiledCriteria::compile(&crit_val);
    match resolve_single_sheet_range_raw(&args[0], ctx) {
        Ok(Some(rb)) => {
            let sheet = &ctx.wb.sheets[rb.sheet_idx];
            let r1 = if rb.r1 == usize::MAX {
                if sheet.row_count == 0 {
                    return Val::Num(0.0);
                }
                sheet.row_count - 1
            } else {
                rb.r1
            };
            let c1 = if rb.c1 == usize::MAX {
                if sheet.col_count() == 0 {
                    return Val::Num(0.0);
                }
                sheet.col_count() - 1
            } else {
                rb.c1
            };
            let (rows, cols) = range_dims(rb.r0, r1, rb.c0, c1);
            if rows == 0 || cols == 0 {
                return Val::Num(0.0);
            }
            let pool = &ctx.wb.string_pool;
            let mut count = 0usize;
            for c in rb.c0..=c1 {
                if sheet_col_is_empty(sheet, c) {
                    if compiled.matches_empty() {
                        count = count.saturating_add(rows);
                    }
                    continue;
                }
                let col_data = &sheet.columns[c];
                if !compiled.can_match_column(col_data) {
                    continue;
                }
                let pop_rows = col_data.len().saturating_sub(rb.r0).min(rows);
                for dr in 0..pop_rows {
                    if compiled.matches_compact(col_data.get_compact(rb.r0 + dr), pool) {
                        count += 1;
                    }
                }
                let tail = rows - pop_rows;
                if tail > 0 && compiled.matches_empty() {
                    count = count.saturating_add(tail);
                }
            }
            Val::Num(count as f64)
        }
        Ok(None) => match collect_arg_values(&args[0..1], ctx, false) {
            Ok(vals) => Val::Num(vals.iter().filter(|v| compiled.matches_val(v)).count() as f64),
            Err(e) => Val::Error(e),
        },
        Err(e) => Val::Error(e),
    }
}

fn eval_countifs(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 2 || args.len() % 2 != 0 {
        return Val::Error("#VALUE!".to_string());
    }
    let pair_count = args.len() / 2;
    let mut compiled_crits = Vec::with_capacity(pair_count);
    let mut range_boxes: Vec<Option<ResolvedRange>> = Vec::with_capacity(pair_count);
    for ch in args.chunks_exact(2) {
        match resolve_single_sheet_range_raw(&ch[0], ctx) {
            Ok(rb) => range_boxes.push(rb),
            Err(e) => return Val::Error(e),
        }
        compiled_crits.push(CompiledCriteria::compile(&eval_expr(&ch[1], ctx)));
    }

    if range_boxes.iter().all(|b| b.is_some()) {
        let boxes: Vec<ResolvedRange> = range_boxes.into_iter().map(|b| b.unwrap()).collect();
        let Some((rows, cols)) = resolve_paired_range_dims(&boxes, ctx.wb) else {
            return Val::Error("#VALUE!".to_string());
        };
        if rows == 0 || cols == 0 {
            return Val::Num(0.0);
        }
        let pool = &ctx.wb.string_pool;
        let all_match_empty = compiled_crits.iter().all(|c| c.matches_empty());
        let mut count = 0usize;
        for dc in 0..cols {
            let mut impossible = false;
            let mut col_pop_rows = 0usize;
            for (p, rb) in boxes.iter().enumerate() {
                let sh = &ctx.wb.sheets[rb.sheet_idx];
                let col = rb.c0 + dc;
                if !can_match_sheet_col(&compiled_crits[p], sh, col) {
                    impossible = true;
                    break;
                }
                let pr = sheet_col_populated_rows_from(sh, col, rb.r0).min(rows);
                if pr > col_pop_rows {
                    col_pop_rows = pr;
                }
            }
            if impossible {
                continue;
            }
            for dr in 0..col_pop_rows {
                let mut ok = true;
                for (p, rb) in boxes.iter().enumerate() {
                    let cv =
                        sheet_col_compact(&ctx.wb.sheets[rb.sheet_idx], rb.c0 + dc, rb.r0 + dr);
                    if !compiled_crits[p].matches_compact(cv, pool) {
                        ok = false;
                        break;
                    }
                }
                if ok {
                    count += 1;
                }
            }
            let tail = rows - col_pop_rows;
            if tail > 0 && all_match_empty {
                count = count.saturating_add(tail);
            }
        }
        return Val::Num(count as f64);
    }

    // Dizi ifadesi / 3B aralık için genel yedek yol
    let mut pairs = Vec::with_capacity(pair_count);
    for (p, ch) in args.chunks_exact(2).enumerate() {
        let vals = match collect_arg_values(&ch[0..1], ctx, false) {
            Ok(v) => v,
            Err(e) => return Val::Error(e),
        };
        pairs.push((vals, &compiled_crits[p]));
    }
    let n = pairs[0].0.len();
    if pairs.iter().any(|(v, _)| v.len() != n) {
        return Val::Error("#VALUE!".to_string());
    }
    let count = (0..n)
        .filter(|&i| pairs.iter().all(|(v, c)| c.matches_val(&v[i])))
        .count();
    Val::Num(count as f64)
}

fn eval_sum_or_avg_if(args: &[Expr], ctx: &EvalCtx<'_>, is_avg: bool) -> Val {
    if args.len() < 2 {
        return Val::Error("#VALUE!".to_string());
    }
    let crit_val = eval_expr(&args[1], ctx);
    let compiled = CompiledCriteria::compile(&crit_val);

    let chk_box = match resolve_single_sheet_range_raw(&args[0], ctx) {
        Ok(b) => b,
        Err(e) => return Val::Error(e),
    };
    let sum_box = if args.len() >= 3 {
        match resolve_single_sheet_range_raw(&args[2], ctx) {
            Ok(b) => b,
            Err(e) => return Val::Error(e),
        }
    } else {
        chk_box
    };

    if let (Some(chk), Some(sum_r)) = (chk_box, sum_box) {
        if let Some((c_rows, c_cols)) = resolve_paired_range_dims(&[chk, sum_r], ctx.wb) {
            let pool = &ctx.wb.string_pool;
            let mut sum = 0.0;
            let mut cnt = 0usize;
            let check_sheet = &ctx.wb.sheets[chk.sheet_idx];
            let sum_sheet = &ctx.wb.sheets[sum_r.sheet_idx];
            for dc in 0..c_cols {
                let tc = sum_r.c0 + dc;
                if tc >= sum_sheet.columns.len() {
                    continue;
                }
                let sum_col = &sum_sheet.columns[tc];
                if matches!(
                    sum_col,
                    ColumnData::Empty { .. } | ColumnData::Text { .. } | ColumnData::Bool { .. }
                ) {
                    continue;
                }
                let cc = chk.c0 + dc;
                if !can_match_sheet_col(&compiled, check_sheet, cc) {
                    continue;
                }
                // Sayısal homojen toplam sütununda yalnızca geçerli bitleri olan satırlara bak!
                match sum_col {
                    ColumnData::Int { values, valid } => {
                        let max_dr = c_rows.min(valid.len().saturating_sub(sum_r.r0));
                        for dr in 0..max_dr {
                            let tr = sum_r.r0 + dr;
                            if valid.get(tr)
                                && compiled.matches_compact(
                                    sheet_col_compact(check_sheet, cc, chk.r0 + dr),
                                    pool,
                                )
                            {
                                sum += values[tr] as f64;
                                cnt += 1;
                            }
                        }
                    }
                    ColumnData::Float { values, valid } | ColumnData::Date { values, valid } => {
                        let max_dr = c_rows.min(valid.len().saturating_sub(sum_r.r0));
                        for dr in 0..max_dr {
                            let tr = sum_r.r0 + dr;
                            if valid.get(tr)
                                && compiled.matches_compact(
                                    sheet_col_compact(check_sheet, cc, chk.r0 + dr),
                                    pool,
                                )
                            {
                                sum += values[tr];
                                cnt += 1;
                            }
                        }
                    }
                    ColumnData::Mixed { values } => {
                        let max_dr = c_rows.min(values.len().saturating_sub(sum_r.r0));
                        for dr in 0..max_dr {
                            let sv = values[sum_r.r0 + dr];
                            if matches!(
                                sv,
                                CompactValue::Int(_)
                                    | CompactValue::Float(_)
                                    | CompactValue::Date(_)
                                    | CompactValue::Error(_)
                            ) && compiled.matches_compact(
                                sheet_col_compact(check_sheet, cc, chk.r0 + dr),
                                pool,
                            ) {
                                match sv {
                                    CompactValue::Error(id) => {
                                        return Val::Error(pool.get(id).to_string());
                                    }
                                    CompactValue::Int(i) => {
                                        sum += i as f64;
                                        cnt += 1;
                                    }
                                    CompactValue::Float(f) | CompactValue::Date(f) => {
                                        sum += f;
                                        cnt += 1;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            return if is_avg {
                if cnt == 0 {
                    Val::Error("#DIV/0!".to_string())
                } else {
                    Val::Num(sum / cnt as f64)
                }
            } else {
                Val::Num(sum)
            };
        }
    }

    // Genel yedek yol (farklı boyutlu aralıklar veya dinamik dizi ifadeleri)
    let check_vals = match collect_arg_values(&args[0..1], ctx, false) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let target_vals = if args.len() >= 3 {
        match collect_arg_values(&args[2..3], ctx, false) {
            Ok(v) => Some(v),
            Err(e) => return Val::Error(e),
        }
    } else {
        None
    };

    let n = match &target_vals {
        Some(tv) => check_vals.len().min(tv.len()),
        None => check_vals.len(),
    };
    let mut sum = 0.0;
    let mut cnt = 0usize;
    for i in 0..n {
        if compiled.matches_val(&check_vals[i]) {
            let tv = match &target_vals {
                Some(t) => &t[i],
                None => &check_vals[i],
            };
            match tv {
                Val::Error(e) => return Val::Error(e.clone()),
                Val::Num(v) => {
                    sum += *v;
                    cnt += 1;
                }
                _ => {}
            }
        }
    }
    if is_avg {
        if cnt == 0 {
            Val::Error("#DIV/0!".to_string())
        } else {
            Val::Num(sum / cnt as f64)
        }
    } else {
        Val::Num(sum)
    }
}

fn eval_sumifs(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 3 || (args.len() - 1) % 2 != 0 {
        return Val::Error("#VALUE!".to_string());
    }
    let sum_box = match resolve_single_sheet_range_raw(&args[0], ctx) {
        Ok(b) => b,
        Err(e) => return Val::Error(e),
    };
    let pair_count = (args.len() - 1) / 2;
    let mut compiled_crits = Vec::with_capacity(pair_count);
    let mut crit_boxes: Vec<Option<ResolvedRange>> = Vec::with_capacity(pair_count);
    for ch in args[1..].chunks_exact(2) {
        match resolve_single_sheet_range_raw(&ch[0], ctx) {
            Ok(b) => crit_boxes.push(b),
            Err(e) => return Val::Error(e),
        }
        compiled_crits.push(CompiledCriteria::compile(&eval_expr(&ch[1], ctx)));
    }

    if let Some(sum_r) = sum_box {
        if crit_boxes.iter().all(|b| b.is_some()) {
            let cboxes: Vec<ResolvedRange> = crit_boxes.into_iter().map(|b| b.unwrap()).collect();
            let mut all_boxes = Vec::with_capacity(1 + cboxes.len());
            all_boxes.push(sum_r);
            all_boxes.extend_from_slice(&cboxes);
            let Some((rows, cols)) = resolve_paired_range_dims(&all_boxes, ctx.wb) else {
                return Val::Error("#VALUE!".to_string());
            };
            let pool = &ctx.wb.string_pool;
            let sum_sheet = &ctx.wb.sheets[sum_r.sheet_idx];
            let mut sum = 0.0;
            for dc in 0..cols {
                let tc = sum_r.c0 + dc;
                if tc >= sum_sheet.columns.len() {
                    continue;
                }
                let sum_col = &sum_sheet.columns[tc];
                if matches!(
                    sum_col,
                    ColumnData::Empty { .. } | ColumnData::Text { .. } | ColumnData::Bool { .. }
                ) {
                    continue;
                }
                let mut impossible = false;
                for (p, cb) in cboxes.iter().enumerate() {
                    if !can_match_sheet_col(
                        &compiled_crits[p],
                        &ctx.wb.sheets[cb.sheet_idx],
                        cb.c0 + dc,
                    ) {
                        impossible = true;
                        break;
                    }
                }
                if impossible {
                    continue;
                }
                let scan_rows = sum_col.len().saturating_sub(sum_r.r0).min(rows);
                for dr in 0..scan_rows {
                    let sv = sum_col.get_compact(sum_r.r0 + dr);
                    if !matches!(
                        sv,
                        CompactValue::Int(_)
                            | CompactValue::Float(_)
                            | CompactValue::Date(_)
                            | CompactValue::Error(_)
                    ) {
                        continue;
                    }
                    let mut ok = true;
                    for (p, cb) in cboxes.iter().enumerate() {
                        let cv =
                            sheet_col_compact(&ctx.wb.sheets[cb.sheet_idx], cb.c0 + dc, cb.r0 + dr);
                        if !compiled_crits[p].matches_compact(cv, pool) {
                            ok = false;
                            break;
                        }
                    }
                    if ok {
                        match sv {
                            CompactValue::Error(id) => {
                                return Val::Error(pool.get(id).to_string());
                            }
                            CompactValue::Int(i) => sum += i as f64,
                            CompactValue::Float(f) | CompactValue::Date(f) => sum += f,
                            _ => {}
                        }
                    }
                }
            }
            return Val::Num(sum);
        }
    }

    let sum_vals = match collect_arg_values(&args[0..1], ctx, false) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let mut pairs = Vec::with_capacity(pair_count);
    for (p, ch) in args[1..].chunks_exact(2).enumerate() {
        let vals = match collect_arg_values(&ch[0..1], ctx, false) {
            Ok(v) => v,
            Err(e) => return Val::Error(e),
        };
        pairs.push((vals, &compiled_crits[p]));
    }
    let n = sum_vals.len();
    if pairs.iter().any(|(v, _)| v.len() != n) {
        return Val::Error("#VALUE!".to_string());
    }
    let mut sum = 0.0;
    for i in 0..n {
        if pairs.iter().all(|(v, c)| c.matches_val(&v[i])) {
            match &sum_vals[i] {
                Val::Error(e) => return Val::Error(e.clone()),
                Val::Num(v) => sum += *v,
                _ => {}
            }
        }
    }
    Val::Num(sum)
}

#[inline]
fn same_lookup_type(a: &Val, b: &Val) -> bool {
    matches!(
        (a, b),
        (Val::Num(_), Val::Num(_))
            | (Val::Text(_), Val::Text(_))
            | (Val::Bool(_), Val::Bool(_))
    )
}

fn eval_vlookup(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 3 {
        return Val::Error("#VALUE!".to_string());
    }
    let needle = eval_expr(&args[0], ctx);
    if needle.is_error() {
        return needle;
    }
    let resolved_range = match &args[1] {
        Expr::Range(rr) => rr.clone(),
        Expr::Name(nm) => match resolve_defined_name_expr(nm, ctx) {
            Some(Expr::Range(rr)) => rr,
            _ => return Val::Error("#VALUE!".to_string()),
        },
        _ => return Val::Error("#VALUE!".to_string()),
    };
    let rr = &resolved_range;
    let v_col = eval_expr(&args[2], ctx);
    if v_col.is_error() {
        return v_col;
    }
    let Ok(col_idx_f) = v_col.as_num() else {
        return Val::Error("#VALUE!".to_string());
    };
    let col_idx = col_idx_f.floor() as isize;
    if col_idx < 1 {
        return Val::Error("#VALUE!".to_string());
    }
    let approx = if let Some(e) = args.get(3) {
        let va = eval_expr(e, ctx);
        if va.is_error() {
            return va;
        }
        match va.as_bool() {
            Ok(b) => b,
            Err(err) => return Val::Error(err),
        }
    } else {
        true
    };

    let Ok((s_idx, r0, r1, c0, c1)) = read_range_bounds(rr, ctx) else {
        return Val::Error("#REF!".to_string());
    };
    let target_col = c0 + (col_idx as usize - 1);
    if target_col > c1 || r0 > r1 {
        return Val::Error("#REF!".to_string());
    }
    let sheet = &ctx.wb.sheets[s_idx];

    if !approx {
        return match lookup_exact_in_column(ctx.wb, s_idx, c0, r0, r1, &needle, false) {
            Some(r) => Val::from_cell_value(sheet.get_cell(r, target_col, &ctx.wb.string_pool)),
            None => Val::Error("#N/A".to_string()),
        };
    }

    let mut best_approx: Option<usize> = None;
    for r in r0..=r1 {
        let cand = Val::from_cell_value(sheet.get_cell(r, c0, &ctx.wb.string_pool));
        // Boş hücreler (özellikle aralık sonundaki boş satırlar) asla 0 olarak eşleşmemeli!
        if matches!(cand, Val::Empty) {
            continue;
        }
        if !same_lookup_type(&cand, &needle) {
            continue;
        }
        let ord = compare_vals(&cand, &needle);
        if ord == std::cmp::Ordering::Equal {
            return Val::from_cell_value(sheet.get_cell(r, target_col, &ctx.wb.string_pool));
        }
        if ord == std::cmp::Ordering::Less {
            best_approx = Some(r);
        }
    }
    if let Some(r) = best_approx {
        Val::from_cell_value(sheet.get_cell(r, target_col, &ctx.wb.string_pool))
    } else {
        Val::Error("#N/A".to_string())
    }
}

fn eval_hlookup(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 3 {
        return Val::Error("#VALUE!".to_string());
    }
    let needle = eval_expr(&args[0], ctx);
    if needle.is_error() {
        return needle;
    }
    let resolved_range = match &args[1] {
        Expr::Range(rr) => rr.clone(),
        Expr::Name(nm) => match resolve_defined_name_expr(nm, ctx) {
            Some(Expr::Range(rr)) => rr,
            _ => return Val::Error("#VALUE!".to_string()),
        },
        _ => return Val::Error("#VALUE!".to_string()),
    };
    let rr = &resolved_range;
    let v_row = eval_expr(&args[2], ctx);
    if v_row.is_error() {
        return v_row;
    }
    let Ok(row_idx_f) = v_row.as_num() else {
        return Val::Error("#VALUE!".to_string());
    };
    let row_idx = row_idx_f.floor() as isize;
    if row_idx < 1 {
        return Val::Error("#VALUE!".to_string());
    }
    let approx = if let Some(e) = args.get(3) {
        let va = eval_expr(e, ctx);
        if va.is_error() {
            return va;
        }
        match va.as_bool() {
            Ok(b) => b,
            Err(err) => return Val::Error(err),
        }
    } else {
        true
    };
    let Ok((s_idx, r0, r1, c0, c1)) = read_range_bounds(rr, ctx) else {
        return Val::Error("#REF!".to_string());
    };
    let target_row = r0 + (row_idx as usize - 1);
    if target_row > r1 || c0 > c1 {
        return Val::Error("#REF!".to_string());
    }
    let sheet = &ctx.wb.sheets[s_idx];
    let mut best_approx: Option<usize> = None;
    for c in c0..=c1 {
        let cand = Val::from_cell_value(sheet.get_cell(r0, c, &ctx.wb.string_pool));
        if matches!(cand, Val::Empty) {
            continue;
        }
        if approx {
            if !same_lookup_type(&cand, &needle) {
                continue;
            }
            let ord = compare_vals(&cand, &needle);
            if ord == std::cmp::Ordering::Equal {
                return Val::from_cell_value(sheet.get_cell(target_row, c, &ctx.wb.string_pool));
            }
            if ord == std::cmp::Ordering::Less {
                best_approx = Some(c);
            }
        } else if same_lookup_type(&cand, &needle)
            && compare_vals(&cand, &needle) == std::cmp::Ordering::Equal
        {
            return Val::from_cell_value(sheet.get_cell(target_row, c, &ctx.wb.string_pool));
        }
    }
    if let Some(c) = best_approx {
        Val::from_cell_value(sheet.get_cell(target_row, c, &ctx.wb.string_pool))
    } else {
        Val::Error("#N/A".to_string())
    }
}

fn eval_xlookup(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 3 {
        return Val::Error("#VALUE!".to_string());
    }
    let needle = eval_expr(&args[0], ctx);
    if needle.is_error() {
        return needle;
    }

    let match_mode = match eval_opt_num_arg(args, 4, ctx, 0.0) {
        Ok(n) => n as i32,
        Err(e) => return Val::Error(e),
    };
    let search_mode = match eval_opt_num_arg(args, 5, ctx, 1.0) {
        Ok(n) => n as i32,
        Err(e) => return Val::Error(e),
    };

    // Hızlı sütun-bazlı yol: arama ve dönüş aralıkları tek sayfalık aralık ise
    // 50K–1M satırlık tabloları `eval_matrix` ayırmadan (O(1) hash indeksiyle) arar!
    // Sonlu dönüş aralıkları (`Sheet2!B1:B50`) sayfa `row_count`'ına kırpılmaz; sayfa dışı
    // satır/sütun okumaları `#REF!` yerine `CellValue::Empty` olarak döndürülür.
    if let (Ok(Some(lbox)), Ok(Some(rbox))) = (
        resolve_single_sheet_range_raw(&args[1], ctx),
        resolve_single_sheet_range_raw(&args[2], ctx),
    ) {
        let (l_rows, _) = lbox.logical_dims();
        let (r_rows, _) = rbox.logical_dims();
        let rsheet = &ctx.wb.sheets[rbox.sheet_idx];
        let rc1_opt = if rbox.c1 == usize::MAX {
            if rsheet.col_count() == 0 {
                None
            } else {
                Some(rsheet.col_count() - 1)
            }
        } else {
            Some(rbox.c1)
        };
        if lbox.c0 == lbox.c1
            && l_rows > 0
            && r_rows > 0
            && match_mode == 0
            && search_mode != 0
        {
            if let Some(rc1) = rc1_opt {
                if rbox.c0 <= rc1 {
                    let matched_row = lookup_exact_in_column(
                        ctx.wb,
                        lbox.sheet_idx,
                        lbox.c0,
                        lbox.r0,
                        lbox.r1,
                        &needle,
                        search_mode < 0,
                    );
                    if let Some(abs_r) = matched_row {
                        let rel_idx = abs_r - lbox.r0;
                        if rel_idx < r_rows {
                            let ret_r = rbox.r0 + rel_idx;
                            if rbox.c0 == rc1 {
                                return Val::from_cell_value(rsheet.get_cell(
                                    ret_r,
                                    rbox.c0,
                                    &ctx.wb.string_pool,
                                ));
                            }
                            let row: Vec<Val> = (rbox.c0..=rc1)
                                .map(|c| {
                                    Val::from_cell_value(rsheet.get_cell(
                                        ret_r,
                                        c,
                                        &ctx.wb.string_pool,
                                    ))
                                })
                                .collect();
                            return Val::Array(vec![row]);
                        }
                        return Val::Error("#REF!".to_string());
                    }
                    if let Some(not_found) = args.get(3) {
                        let nf = eval_expr(not_found, ctx);
                        return if matches!(&nf, Val::Text(s) if s.is_empty()) && args.len() > 4 {
                            Val::Error("#N/A".to_string())
                        } else {
                            nf
                        };
                    }
                    return Val::Error("#N/A".to_string());
                }
            }
        }
    }

    let lookup_mat = match eval_matrix(&args[1], ctx) {
        Ok(m) => m,
        Err(e) => return Val::Error(e),
    };
    let return_mat = match eval_matrix(&args[2], ctx) {
        Ok(m) => m,
        Err(e) => return Val::Error(e),
    };
    if lookup_mat.is_empty() || lookup_mat[0].is_empty() || return_mat.is_empty() || return_mat[0].is_empty() {
        return Val::Error("#VALUE!".to_string());
    }

    let is_vertical = lookup_mat.len() >= lookup_mat[0].len();
    let lookup_vec: Vec<Val> = if is_vertical {
        lookup_mat.iter().map(|r| r[0].clone()).collect()
    } else {
        lookup_mat[0].clone()
    };

    let indices: Vec<usize> = if search_mode < 0 {
        (0..lookup_vec.len()).rev().collect()
    } else {
        (0..lookup_vec.len()).collect()
    };

    let mut found_idx: Option<usize> = None;
    let mut best_approx: Option<(usize, &Val)> = None;

    for i in indices {
        let cand = &lookup_vec[i];
        if matches!(cand, Val::Empty) {
            continue;
        }
        if match_mode == 2 {
            let pat = lower_tr_str(&needle.as_text().unwrap_or_default());
            let txt = lower_tr_str(&cand.as_text().unwrap_or_default());
            if wildcard_match(&pat, &txt) {
                found_idx = Some(i);
                break;
            }
        } else {
            if !same_lookup_type(cand, &needle) {
                continue;
            }
            let ord = compare_vals(cand, &needle);
            if ord == std::cmp::Ordering::Equal {
                found_idx = Some(i);
                break;
            }
            if match_mode == -1 && ord == std::cmp::Ordering::Less {
                let better = match best_approx {
                    None => true,
                    Some((_, prev)) => compare_vals(cand, prev) == std::cmp::Ordering::Greater,
                };
                if better {
                    best_approx = Some((i, cand));
                }
            } else if match_mode == 1 && ord == std::cmp::Ordering::Greater {
                let better = match best_approx {
                    None => true,
                    Some((_, prev)) => compare_vals(cand, prev) == std::cmp::Ordering::Less,
                };
                if better {
                    best_approx = Some((i, cand));
                }
            }
        }
    }

    let matched = found_idx.or_else(|| best_approx.map(|(i, _)| i));
    if let Some(idx) = matched {
        if is_vertical {
            if idx < return_mat.len() {
                let row = &return_mat[idx];
                if row.len() == 1 {
                    return row[0].clone();
                }
                return Val::Array(vec![row.clone()]);
            }
            return Val::Error("#REF!".to_string());
        } else {
            if idx < return_mat[0].len() {
                if return_mat.len() == 1 {
                    return return_mat[0][idx].clone();
                }
                let col_out: Vec<Vec<Val>> = return_mat.iter().map(|r| vec![r[idx].clone()]).collect();
                return Val::Array(col_out);
            }
            return Val::Error("#REF!".to_string());
        }
    }

    if let Some(not_found) = args.get(3) {
        let nf = eval_expr(not_found, ctx);
        if matches!(&nf, Val::Text(s) if s.is_empty()) && args.len() > 4 {
            Val::Error("#N/A".to_string())
        } else {
            nf
        }
    } else {
        Val::Error("#N/A".to_string())
    }
}

// =================== DİNAMİK DİZİ (SPILL) FONKSİYONLARI (v8.8.0) ===================

/// Bir ifadeyi dinamik dizi (matris) bağlamında değerlendirir.
/// Aralıkları tam `R×C` matris olarak okur ve `B2:B10>100`, `(A2:A10="x")*(C2:C10>5)` gibi
/// eleman bazlı (broadcast destekli) dizi işlemlerini hesaplar.
fn eval_matrix(expr: &Expr, ctx: &EvalCtx<'_>) -> Result<Vec<Vec<Val>>, String> {
    match expr {
        Expr::Range(rr) => {
            let Some(s_idx) = resolve_sheet_idx(rr.sheet.as_deref(), ctx) else {
                return Err("#REF!".to_string());
            };
            let sheet = &ctx.wb.sheets[s_idx];
            let r1 = if rr.r1 == usize::MAX {
                sheet.row_count.saturating_sub(1)
            } else {
                rr.r1
            };
            let c1 = if rr.c1 == usize::MAX {
                sheet.col_count().saturating_sub(1)
            } else {
                rr.c1
            };
            if rr.r0 > r1 || rr.c0 > c1 {
                return Ok(vec![vec![Val::Empty]]);
            }
            let rows_n = r1 - rr.r0 + 1;
            let cols_n = c1 - rr.c0 + 1;
            if rows_n.saturating_mul(cols_n) > 250_000 {
                return Err("#NUM!".to_string());
            }
            let mut mat = Vec::with_capacity(rows_n);
            for r in rr.r0..=r1 {
                let mut row_v = Vec::with_capacity(cols_n);
                for c in rr.c0..=c1 {
                    let cv = if r < sheet.row_count && c < sheet.col_count() {
                        sheet.get_cell(r, c, &ctx.wb.string_pool)
                    } else {
                        CellValue::Empty
                    };
                    row_v.push(Val::from_cell_value(cv));
                }
                mat.push(row_v);
            }
            Ok(mat)
        }
        Expr::Name(nm) => {
            let key = nm.trim().to_uppercase();
            let is_cycle = ACTIVE_DEFINED_NAMES.with(|stk| {
                let b = stk.borrow();
                b.len() >= 16 || b.iter().any(|x| x == &key)
            });
            if is_cycle {
                return Err("#REF!".to_string());
            }
            let Some(resolved) = resolve_defined_name_expr(&key, ctx) else {
                return Err("#NAME?".to_string());
            };
            ACTIVE_DEFINED_NAMES.with(|stk| stk.borrow_mut().push(key));
            let res = eval_matrix(&resolved, ctx);
            ACTIVE_DEFINED_NAMES.with(|stk| {
                stk.borrow_mut().pop();
            });
            res
        }
        Expr::Unary(op, inner) => {
            let mat = eval_matrix(inner, ctx)?;
            let mut out = Vec::with_capacity(mat.len());
            for row in mat {
                let mut r_out = Vec::with_capacity(row.len());
                for v in row {
                    if v.is_error() {
                        r_out.push(v);
                    } else {
                        match v.as_num() {
                            Ok(n) => r_out.push(Val::Num(match op {
                                UnaryOp::Neg => -n,
                                UnaryOp::Pos => n,
                                UnaryOp::Percent => n / 100.0,
                            })),
                            Err(e) => r_out.push(Val::Error(e)),
                        }
                    }
                }
                out.push(r_out);
            }
            Ok(out)
        }
        Expr::Binary(op, lhs, rhs) => {
            let lm = eval_matrix(lhs, ctx)?;
            let rm = eval_matrix(rhs, ctx)?;
            let lr = lm.len();
            let lc = lm.first().map(|r| r.len()).unwrap_or(0);
            let rr = rm.len();
            let rc = rm.first().map(|r| r.len()).unwrap_or(0);
            if lr == 0 || lc == 0 || rr == 0 || rc == 0 {
                return Err("#VALUE!".to_string());
            }
            let out_r = if lr == rr {
                lr
            } else if lr == 1 {
                rr
            } else if rr == 1 {
                lr
            } else {
                return Err("#VALUE!".to_string());
            };
            let out_c = if lc == rc {
                lc
            } else if lc == 1 {
                rc
            } else if rc == 1 {
                lc
            } else {
                return Err("#VALUE!".to_string());
            };
            const MAX_BROADCAST_CELLS: usize = 250_000;
            if out_r.saturating_mul(out_c) > MAX_BROADCAST_CELLS {
                return Err("#NUM!".to_string());
            }
            let mut out = Vec::with_capacity(out_r);
            for r in 0..out_r {
                let mut row_v = Vec::with_capacity(out_c);
                for c in 0..out_c {
                    let lv = &lm[if lr == 1 { 0 } else { r }][if lc == 1 { 0 } else { c }];
                    let rv = &rm[if rr == 1 { 0 } else { r }][if rc == 1 { 0 } else { c }];
                    row_v.push(eval_binary_vals(*op, lv, rv));
                }
                out.push(row_v);
            }
            Ok(out)
        }
        other => match eval_expr(other, ctx) {
            Val::Array(m) => Ok(m),
            v => Ok(vec![vec![v]]),
        },
    }
}

fn eval_binary_vals(op: BinaryOp, lv: &Val, rv: &Val) -> Val {
    if lv.is_error() {
        return lv.clone();
    }
    if rv.is_error() {
        return rv.clone();
    }
    match op {
        BinaryOp::Concat => match (lv.as_text(), rv.as_text()) {
            (Ok(a), Ok(b)) => Val::Text(format!("{a}{b}")),
            (Err(e), _) | (_, Err(e)) => Val::Error(e),
        },
        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Pow => {
            let (Ok(a), Ok(b)) = (lv.as_num(), rv.as_num()) else {
                return Val::Error("#VALUE!".to_string());
            };
            match op {
                BinaryOp::Add => Val::Num(snap_additive_cancellation(a, b, a + b)),
                BinaryOp::Sub => Val::Num(snap_additive_cancellation(a, b, a - b)),
                BinaryOp::Mul => {
                    let r = a * b;
                    Val::Num(if r == 0.0 { 0.0 } else { r })
                }
                BinaryOp::Div => {
                    if b == 0.0 {
                        Val::Error("#DIV/0!".to_string())
                    } else {
                        Val::Num(a / b)
                    }
                }
                BinaryOp::Pow => {
                    let res = a.powf(b);
                    if res.is_finite() {
                        Val::Num(res)
                    } else {
                        Val::Error("#NUM!".to_string())
                    }
                }
                _ => unreachable!(),
            }
        }
        BinaryOp::Eq | BinaryOp::Neq | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
            let ord = compare_vals(lv, rv);
            let res = match op {
                BinaryOp::Eq => ord == std::cmp::Ordering::Equal,
                BinaryOp::Neq => ord != std::cmp::Ordering::Equal,
                BinaryOp::Lt => ord == std::cmp::Ordering::Less,
                BinaryOp::Le => ord != std::cmp::Ordering::Greater,
                BinaryOp::Gt => ord == std::cmp::Ordering::Greater,
                BinaryOp::Ge => ord != std::cmp::Ordering::Less,
                _ => unreachable!(),
            };
            Val::Bool(res)
        }
    }
}

fn wrap_matrix_result(mat: Vec<Vec<Val>>) -> Val {
    if mat.is_empty() || mat[0].is_empty() {
        Val::Error("#CALC!".to_string())
    } else if mat.len() == 1 && mat[0].len() == 1 {
        mat.into_iter().next().unwrap().into_iter().next().unwrap()
    } else {
        Val::Array(mat)
    }
}

fn eval_sequence(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.is_empty() {
        return Val::Error("#VALUE!".to_string());
    }
    let rows_f = match eval_expr(&args[0], ctx).as_num() {
        Ok(n) => n,
        Err(e) => return Val::Error(e),
    };
    let cols_f = match args.get(1) {
        Some(e) => {
            let v = eval_expr(e, ctx);
            if matches!(v, Val::Empty) || matches!(&v, Val::Text(s) if s.is_empty()) {
                1.0
            } else {
                match v.as_num() {
                    Ok(n) => n,
                    Err(err) => return Val::Error(err),
                }
            }
        }
        None => 1.0,
    };
    let start = match args.get(2) {
        Some(e) => {
            let v = eval_expr(e, ctx);
            if matches!(v, Val::Empty) || matches!(&v, Val::Text(s) if s.is_empty()) {
                1.0
            } else {
                match v.as_num() {
                    Ok(n) => n,
                    Err(err) => return Val::Error(err),
                }
            }
        }
        None => 1.0,
    };
    let step = match args.get(3) {
        Some(e) => {
            let v = eval_expr(e, ctx);
            if matches!(v, Val::Empty) || matches!(&v, Val::Text(s) if s.is_empty()) {
                1.0
            } else {
                match v.as_num() {
                    Ok(n) => n,
                    Err(err) => return Val::Error(err),
                }
            }
        }
        None => 1.0,
    };

    if !rows_f.is_finite() || !cols_f.is_finite() {
        return Val::Error("#NUM!".to_string());
    }
    let rows_t = rows_f.trunc();
    let cols_t = cols_f.trunc();
    if rows_t <= 0.0 || cols_t <= 0.0 {
        return Val::Error("#CALC!".to_string());
    }
    if rows_t > 1_048_576.0 || cols_t > 16_384.0 {
        return Val::Error("#NUM!".to_string());
    }
    let (r_u, c_u) = (rows_t as usize, cols_t as usize);
    if r_u > 1_048_576 || c_u > 16_384 || r_u.saturating_mul(c_u) > 100_000 {
        return Val::Error("#NUM!".to_string());
    }

    let mut mat = Vec::with_capacity(r_u);
    let mut idx = 0usize;
    for _ in 0..r_u {
        let mut row_v = Vec::with_capacity(c_u);
        for _ in 0..c_u {
            row_v.push(Val::Num(start + (idx as f64) * step));
            idx += 1;
        }
        mat.push(row_v);
    }
    wrap_matrix_result(mat)
}

fn eval_filter(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 2 {
        return Val::Error("#VALUE!".to_string());
    }
    let arr = match eval_matrix(&args[0], ctx) {
        Ok(m) => m,
        Err(e) => return Val::Error(e),
    };
    let inc = match eval_matrix(&args[1], ctx) {
        Ok(m) => m,
        Err(e) => return Val::Error(e),
    };
    let r_len = arr.len();
    let c_len = arr.first().map(|r| r.len()).unwrap_or(0);
    let ir = inc.len();
    let ic = inc.first().map(|r| r.len()).unwrap_or(0);
    if r_len == 0 || c_len == 0 || ir == 0 || ic == 0 {
        return Val::Error("#VALUE!".to_string());
    }

    let mut out: Vec<Vec<Val>> = Vec::new();
    if ir > 1 && ic > 1 {
        return Val::Error("#VALUE!".to_string());
    }
    if ir == r_len && ic == 1 {
        // Satır bazlı filtreleme
        for r in 0..r_len {
            let cond = &inc[r][0];
            if cond.is_error() {
                return cond.clone();
            }
            if cond.as_bool().unwrap_or(false) {
                out.push(arr[r].clone());
            }
        }
    } else if ic == c_len && ir == 1 {
        // Sütun bazlı filtreleme
        let mut keep_cols = Vec::new();
        for c in 0..c_len {
            let cond = &inc[0][c];
            if cond.is_error() {
                return cond.clone();
            }
            if cond.as_bool().unwrap_or(false) {
                keep_cols.push(c);
            }
        }
        if !keep_cols.is_empty() {
            for row in &arr {
                out.push(keep_cols.iter().map(|&c| row[c].clone()).collect());
            }
        }
    } else {
        return Val::Error("#VALUE!".to_string());
    }

    if out.is_empty() {
        if let Some(if_empty) = args.get(2) {
            eval_expr(if_empty, ctx)
        } else {
            Val::Error("#CALC!".to_string())
        }
    } else {
        wrap_matrix_result(out)
    }
}

fn val_dedup_key(v: &Val) -> String {
    match v {
        Val::Empty => "E:".to_string(),
        Val::Num(n) => {
            if *n == 0.0 {
                "N:0".to_string()
            } else {
                format!("N:{:.12}", n)
            }
        }
        Val::Bool(b) => if *b { "B:1" } else { "B:0" }.to_string(),
        Val::Text(s) => format!("T:{}", lower_tr_str(s)),
        Val::Error(e) => format!("X:{}", e),
        Val::Array(_) => val_dedup_key(v.scalar_top_left()),
    }
}

fn eval_unique(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.is_empty() {
        return Val::Error("#VALUE!".to_string());
    }
    let arr = match eval_matrix(&args[0], ctx) {
        Ok(m) => m,
        Err(e) => return Val::Error(e),
    };
    let by_col = match eval_opt_bool_arg(args, 1, ctx, false) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let exactly_once = match eval_opt_bool_arg(args, 2, ctx, false) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };

    if arr.is_empty() || arr[0].is_empty() {
        return Val::Error("#CALC!".to_string());
    }

    if !by_col {
        let mut counts: std::collections::HashMap<Vec<String>, usize> = std::collections::HashMap::new();
        let keys: Vec<Vec<String>> = arr
            .iter()
            .map(|row| row.iter().map(val_dedup_key).collect())
            .collect();
        for k in &keys {
            *counts.entry(k.clone()).or_insert(0) += 1;
        }
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for (row, k) in arr.into_iter().zip(keys.into_iter()) {
            let c = counts.get(&k).copied().unwrap_or(0);
            if exactly_once && c != 1 {
                continue;
            }
            if seen.insert(k) {
                out.push(row);
            }
        }
        wrap_matrix_result(out)
    } else {
        let r_len = arr.len();
        let c_len = arr[0].len();
        let mut counts: std::collections::HashMap<Vec<String>, usize> = std::collections::HashMap::new();
        let mut col_keys: Vec<Vec<String>> = Vec::with_capacity(c_len);
        for c in 0..c_len {
            let k: Vec<String> = (0..r_len).map(|r| val_dedup_key(&arr[r][c])).collect();
            *counts.entry(k.clone()).or_insert(0) += 1;
            col_keys.push(k);
        }
        let mut seen = std::collections::HashSet::new();
        let mut keep_cols = Vec::new();
        for (c, k) in col_keys.into_iter().enumerate() {
            let cnt = counts.get(&k).copied().unwrap_or(0);
            if exactly_once && cnt != 1 {
                continue;
            }
            if seen.insert(k) {
                keep_cols.push(c);
            }
        }
        if keep_cols.is_empty() {
            return Val::Error("#CALC!".to_string());
        }
        let out: Vec<Vec<Val>> = (0..r_len)
            .map(|r| keep_cols.iter().map(|&c| arr[r][c].clone()).collect())
            .collect();
        wrap_matrix_result(out)
    }
}

fn eval_sort(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.is_empty() {
        return Val::Error("#VALUE!".to_string());
    }
    let mut arr = match eval_matrix(&args[0], ctx) {
        Ok(m) => m,
        Err(e) => return Val::Error(e),
    };
    if arr.is_empty() || arr[0].is_empty() {
        return Val::Error("#VALUE!".to_string());
    }
    let sort_index = match eval_opt_num_arg(args, 1, ctx, 1.0) {
        Ok(v) => v.trunc() as isize,
        Err(e) => return Val::Error(e),
    };
    let sort_order = match eval_opt_num_arg(args, 2, ctx, 1.0) {
        Ok(v) => v.trunc() as i32,
        Err(e) => return Val::Error(e),
    };
    let by_col = match eval_opt_bool_arg(args, 3, ctx, false) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };

    if sort_order != 1 && sort_order != -1 {
        return Val::Error("#VALUE!".to_string());
    }
    let asc = sort_order == 1;

    let cmp_sort_cell = |a: &Val, b: &Val| -> std::cmp::Ordering {
        use std::cmp::Ordering;
        match (a, b) {
            (Val::Empty, Val::Empty) => Ordering::Equal,
            (Val::Empty, _) => Ordering::Greater,
            (_, Val::Empty) => Ordering::Less,
            _ => {
                let ord = compare_vals(a, b);
                if asc { ord } else { ord.reverse() }
            }
        }
    };

    if !by_col {
        let cols = arr[0].len();
        if sort_index < 1 || (sort_index as usize) > cols {
            return Val::Error("#VALUE!".to_string());
        }
        let col_idx = (sort_index - 1) as usize;
        arr.sort_by(|ra, rb| cmp_sort_cell(&ra[col_idx], &rb[col_idx]));
        wrap_matrix_result(arr)
    } else {
        let rows = arr.len();
        let cols = arr[0].len();
        if sort_index < 1 || (sort_index as usize) > rows {
            return Val::Error("#VALUE!".to_string());
        }
        let row_idx = (sort_index - 1) as usize;
        let mut perm: Vec<usize> = (0..cols).collect();
        perm.sort_by(|&ca, &cb| cmp_sort_cell(&arr[row_idx][ca], &arr[row_idx][cb]));
        let out: Vec<Vec<Val>> = arr
            .into_iter()
            .map(|r| perm.iter().map(|&c| r[c].clone()).collect())
            .collect();
        wrap_matrix_result(out)
    }
}

fn eval_index(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 2 {
        return Val::Error("#VALUE!".to_string());
    }
    let Expr::Range(rr) = &args[0] else {
        return Val::Error("#VALUE!".to_string());
    };
    let (s_idx, r0, r1, c0, c1) = match read_range_bounds(rr, ctx) {
        Ok(b) => b,
        Err(e) => return Val::Error(e),
    };
    let row_num = match eval_num_arg(&args[1], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let col_num = match eval_opt_num_arg(args, 2, ctx, 1.0) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let ri = row_num.floor() as isize;
    let ci = col_num.floor() as isize;
    if ri < 1 || ci < 1 {
        return Val::Error("#REF!".to_string());
    }
    let tr = r0 + (ri as usize - 1);
    let tc = c0 + (ci as usize - 1);
    if tr > r1 || tc > c1 {
        return Val::Error("#REF!".to_string());
    }
    Val::from_cell_value(ctx.wb.sheets[s_idx].get_cell(tr, tc, &ctx.wb.string_pool))
}

fn eval_match(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 2 {
        return Val::Error("#VALUE!".to_string());
    }
    let needle = eval_expr(&args[0], ctx);
    if needle.is_error() {
        return needle;
    }
    let match_type = match eval_opt_num_arg(args, 2, ctx, 1.0) {
        Ok(v) => v as i32,
        Err(e) => return Val::Error(e),
    };

    // Tek sütunlu aralık hızlı yolu (`MATCH(x, A1:A50000, 0)` / `MATCH(x, A:A, 0)` -> O(1) hash indeksi)
    if let Ok(Some(rb)) = resolve_single_sheet_range_raw(&args[1], ctx) {
        if rb.c0 == rb.c1 {
            let sheet = &ctx.wb.sheets[rb.sheet_idx];
            if sheet.row_count == 0 || rb.c0 >= sheet.col_count() {
                return Val::Error("#N/A".to_string());
            }
            let r1 = rb.r1.min(sheet.row_count - 1);
            if rb.r0 > r1 {
                return Val::Error("#N/A".to_string());
            }
            if match_type == 0 {
                return match lookup_exact_in_column(
                    ctx.wb,
                    rb.sheet_idx,
                    rb.c0,
                    rb.r0,
                    r1,
                    &needle,
                    false,
                ) {
                    Some(r) => Val::Num((r - rb.r0 + 1) as f64),
                    None => Val::Error("#N/A".to_string()),
                };
            }
            let mut best: Option<usize> = None;
            for r in rb.r0..=r1 {
                let v = Val::from_cell_value(sheet.get_cell(r, rb.c0, &ctx.wb.string_pool));
                if matches!(v, Val::Empty) || !same_lookup_type(&v, &needle) {
                    continue;
                }
                let ord = compare_vals(&v, &needle);
                if ord == std::cmp::Ordering::Equal {
                    return Val::Num((r - rb.r0 + 1) as f64);
                }
                if (match_type > 0 && ord == std::cmp::Ordering::Less)
                    || (match_type < 0 && ord == std::cmp::Ordering::Greater)
                {
                    best = Some(r - rb.r0 + 1);
                }
            }
            return best
                .map(|p| Val::Num(p as f64))
                .unwrap_or_else(|| Val::Error("#N/A".to_string()));
        }
    }

    let vals = match collect_arg_values(&args[1..2], ctx, false) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };

    if match_type == 0 {
        for (i, v) in vals.iter().enumerate() {
            if matches!(v, Val::Empty) {
                continue;
            }
            if same_lookup_type(v, &needle)
                && compare_vals(v, &needle) == std::cmp::Ordering::Equal
            {
                return Val::Num((i + 1) as f64);
            }
        }
        return Val::Error("#N/A".to_string());
    }
    let mut best: Option<usize> = None;
    for (i, v) in vals.iter().enumerate() {
        if matches!(v, Val::Empty) || !same_lookup_type(v, &needle) {
            continue;
        }
        let ord = compare_vals(v, &needle);
        if ord == std::cmp::Ordering::Equal {
            return Val::Num((i + 1) as f64);
        }
        if (match_type > 0 && ord == std::cmp::Ordering::Less)
            || (match_type < 0 && ord == std::cmp::Ordering::Greater)
        {
            best = Some(i + 1);
        }
    }
    best.map(|p| Val::Num(p as f64))
        .unwrap_or_else(|| Val::Error("#N/A".to_string()))
}

fn push_textjoin_piece(out: &mut String, first: &mut bool, delim: &str, piece: &str) -> Result<(), String> {
    const MAX_TEXTJOIN_BYTES: usize = 1_000_000;
    let add_len = piece.len() + if *first { 0 } else { delim.len() };
    if out.len().saturating_add(add_len) > MAX_TEXTJOIN_BYTES {
        return Err("#VALUE!".to_string());
    }
    if !*first {
        out.push_str(delim);
    }
    out.push_str(piece);
    *first = false;
    Ok(())
}

fn stream_textjoin_args(
    args: &[Expr],
    ctx: &EvalCtx<'_>,
    delim: &str,
    ignore_empty: bool,
    out: &mut String,
    first: &mut bool,
) -> Result<(), String> {
    let pool = &ctx.wb.string_pool;
    for arg in args {
        match arg {
            Expr::Range(rr) => {
                let sheets = resolve_sheet_indices(rr, ctx)?;
                for s_idx in sheets {
                    let sheet = &ctx.wb.sheets[s_idx];
                    if sheet.row_count == 0 || sheet.col_count() == 0 {
                        continue;
                    }
                    let (r0, r1_raw, c0, c1_raw) = read_range_bounds_for_sheet(rr, s_idx, ctx);
                    let r1 = r1_raw.min(sheet.row_count.saturating_sub(1));
                    let c1 = c1_raw.min(sheet.col_count().saturating_sub(1));
                    if r0 > r1 || c0 > c1 {
                        continue;
                    }
                    if ignore_empty {
                        let non_empty_cols: Vec<usize> = (c0..=c1)
                            .filter(|&c| !matches!(sheet.columns[c], ColumnData::Empty { .. }))
                            .collect();
                        if non_empty_cols.is_empty() {
                            continue;
                        }
                        for r in r0..=r1 {
                            for &c in &non_empty_cols {
                                match sheet.columns[c].get_compact(r) {
                                    CompactValue::Empty => {}
                                    CompactValue::Error(id) => return Err(pool.get(id).to_string()),
                                    CompactValue::Text(id) => {
                                        let s = pool.get(id);
                                        if !s.is_empty() {
                                            push_textjoin_piece(out, first, delim, s)?;
                                        }
                                    }
                                    CompactValue::Int(i) => {
                                        let s = i.to_string();
                                        push_textjoin_piece(out, first, delim, &s)?;
                                    }
                                    CompactValue::Float(f) | CompactValue::Date(f) => {
                                        let s = if f.fract() == 0.0 && f.abs() < 1e15 {
                                            format!("{}", f as i64)
                                        } else {
                                            format!("{}", f)
                                        };
                                        push_textjoin_piece(out, first, delim, &s)?;
                                    }
                                    CompactValue::Bool(b) => {
                                        let s = if b { "TRUE" } else { "FALSE" };
                                        push_textjoin_piece(out, first, delim, s)?;
                                    }
                                }
                            }
                        }
                    } else {
                        let span_cells = (r1 - r0 + 1).saturating_mul(c1 - c0 + 1);
                        if span_cells > MAX_COLLECTED_ARG_VALS {
                            return Err("#NUM!".to_string());
                        }
                        for r in r0..=r1 {
                            for c in c0..=c1 {
                                match sheet.columns[c].get_compact(r) {
                                    CompactValue::Empty => {
                                        push_textjoin_piece(out, first, delim, "")?;
                                    }
                                    CompactValue::Error(id) => return Err(pool.get(id).to_string()),
                                    CompactValue::Text(id) => {
                                        push_textjoin_piece(out, first, delim, pool.get(id))?;
                                    }
                                    CompactValue::Int(i) => {
                                        let s = i.to_string();
                                        push_textjoin_piece(out, first, delim, &s)?;
                                    }
                                    CompactValue::Float(f) | CompactValue::Date(f) => {
                                        let s = if f.fract() == 0.0 && f.abs() < 1e15 {
                                            format!("{}", f as i64)
                                        } else {
                                            format!("{}", f)
                                        };
                                        push_textjoin_piece(out, first, delim, &s)?;
                                    }
                                    CompactValue::Bool(b) => {
                                        let s = if b { "TRUE" } else { "FALSE" };
                                        push_textjoin_piece(out, first, delim, s)?;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Expr::Name(name) => {
                let key = name.trim().to_uppercase();
                let is_cycle = ACTIVE_DEFINED_NAMES.with(|stk| {
                    let b = stk.borrow();
                    b.len() >= 16 || b.iter().any(|x| x == &key)
                });
                if is_cycle {
                    return Err("#REF!".to_string());
                } else if let Some(resolved) = resolve_defined_name_expr(&key, ctx) {
                    ACTIVE_DEFINED_NAMES.with(|stk| stk.borrow_mut().push(key));
                    let sub = stream_textjoin_args(&[resolved], ctx, delim, ignore_empty, out, first);
                    ACTIVE_DEFINED_NAMES.with(|stk| {
                        stk.borrow_mut().pop();
                    });
                    sub?;
                } else {
                    return Err("#NAME?".to_string());
                }
            }
            other => {
                let v = eval_expr(other, ctx);
                let mut flat = Vec::new();
                flatten_val_into(v, &mut flat);
                for x in flat {
                    let t = x.as_text()?;
                    if !ignore_empty || !t.is_empty() {
                        push_textjoin_piece(out, first, delim, &t)?;
                    }
                }
            }
        }
    }
    Ok(())
}

fn eval_textjoin(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 3 {
        return Val::Error("#VALUE!".to_string());
    }
    let delim = match eval_text_arg(&args[0], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let ignore_empty = match eval_bool_arg(&args[1], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let mut out = String::new();
    let mut first = true;
    match stream_textjoin_args(&args[2..], ctx, &delim, ignore_empty, &mut out, &mut first) {
        Ok(()) => Val::Text(out),
        Err(e) => Val::Error(e),
    }
}

fn eval_left_right(args: &[Expr], ctx: &EvalCtx<'_>, is_left: bool) -> Val {
    if args.is_empty() {
        return Val::Error("#VALUE!".to_string());
    }
    let s = match eval_text_arg(&args[0], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let n = match eval_opt_num_arg(args, 1, ctx, 1.0) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    if !n.is_finite() || n < 0.0 {
        return Val::Error("#VALUE!".to_string());
    }
    let count = n.floor() as usize;
    let chars: Vec<char> = s.chars().collect();
    let res: String = if is_left {
        chars.into_iter().take(count).collect()
    } else {
        let skip = chars.len().saturating_sub(count);
        chars.into_iter().skip(skip).collect()
    };
    Val::Text(res)
}

fn eval_mid(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 3 {
        return Val::Error("#VALUE!".to_string());
    }
    let s = match eval_text_arg(&args[0], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let start = match eval_num_arg(&args[1], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let len = match eval_num_arg(&args[2], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    if !start.is_finite() || !len.is_finite() || start < 1.0 || len < 0.0 {
        return Val::Error("#VALUE!".to_string());
    }
    let start_idx = (start.floor() as usize).saturating_sub(1);
    let take_len = len.floor() as usize;
    let res: String = s.chars().skip(start_idx).take(take_len).collect();
    Val::Text(res)
}

fn eval_single_text(args: &[Expr], ctx: &EvalCtx<'_>, f: impl FnOnce(String) -> Val) -> Val {
    let Some(a) = args.first() else {
        return Val::Error("#VALUE!".to_string());
    };
    match eval_expr(a, ctx).as_text() {
        Ok(s) => f(s),
        Err(e) => Val::Error(e),
    }
}

fn proper_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut new_word = true;
    for ch in s.chars() {
        if ch.is_alphabetic() {
            if new_word {
                out.push_str(&crate::locale::to_upper_tr(&ch.to_string()));
                new_word = false;
            } else {
                for lc in ch.to_lowercase() {
                    out.push(lc);
                }
            }
        } else {
            out.push(ch);
            new_word = true;
        }
    }
    out
}

fn eval_substitute(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 3 {
        return Val::Error("#VALUE!".to_string());
    }
    let text = match eval_text_arg(&args[0], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let old = match eval_text_arg(&args[1], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let new = match eval_text_arg(&args[2], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    if old.is_empty() {
        return Val::Text(text);
    }
    if let Some(inst_expr) = args.get(3) {
        let inst_f = match eval_num_arg(inst_expr, ctx) {
            Ok(v) => v,
            Err(e) => return Val::Error(e),
        };
        if !inst_f.is_finite() || inst_f < 1.0 {
            return Val::Error("#VALUE!".to_string());
        }
        let inst = inst_f.floor() as usize;
        let mut out = String::with_capacity(text.len());
        let mut count = 0usize;
        let mut last = 0usize;
        for (idx, _) in text.match_indices(&old) {
            count += 1;
            if count == inst {
                out.push_str(&text[last..idx]);
                out.push_str(&new);
                last = idx + old.len();
                break;
            }
        }
        out.push_str(&text[last..]);
        Val::Text(out)
    } else {
        Val::Text(text.replace(&old, &new))
    }
}

fn eval_find_search(args: &[Expr], ctx: &EvalCtx<'_>, case_sensitive: bool) -> Val {
    if args.len() < 2 {
        return Val::Error("#VALUE!".to_string());
    }
    let needle = match eval_text_arg(&args[0], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let hay = match eval_text_arg(&args[1], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let start_1 = match eval_opt_num_arg(args, 2, ctx, 1.0) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    if !start_1.is_finite() || start_1 < 1.0 {
        return Val::Error("#VALUE!".to_string());
    }
    let skip = (start_1.floor() as usize) - 1;
    let hay_chars: Vec<char> = hay.chars().collect();
    if skip > hay_chars.len() {
        return Val::Error("#VALUE!".to_string());
    }
    let tail: String = hay_chars[skip..].iter().collect();
    let fold_tr = |s: &str| -> String {
        s.chars()
            .map(|c| match c {
                'İ' => 'i',
                'I' => 'ı',
                _ => c.to_lowercase().next().unwrap_or(c),
            })
            .collect()
    };
    let found = if case_sensitive {
        tail.find(&needle).map(|b| tail[..b].chars().count())
    } else {
        let low_t = fold_tr(&tail);
        let low_n = fold_tr(&needle);
        low_t.find(&low_n).map(|b| low_t[..b].chars().count())
    };
    match found {
        Some(pos) => Val::Num((skip + pos + 1) as f64),
        None => Val::Error("#VALUE!".to_string()),
    }
}

fn naive_date_to_excel(dt: NaiveDate) -> f64 {
    let epoch = NaiveDate::from_ymd_opt(1899, 12, 30).unwrap();
    (dt - epoch).num_days() as f64
}

fn excel_to_naive_date(serial: f64) -> Option<NaiveDate> {
    if !serial.is_finite() {
        return None;
    }
    let floored = serial.floor();
    if floored < (i64::MIN as f64) || floored >= (i64::MAX as f64) {
        return None;
    }
    let delta = chrono::Duration::try_days(floored as i64)?;
    let epoch = NaiveDate::from_ymd_opt(1899, 12, 30)?;
    epoch.checked_add_signed(delta)
}

fn eval_date_part(args: &[Expr], ctx: &EvalCtx<'_>, part: u8) -> Val {
    let Some(a) = args.first() else {
        return Val::Error("#VALUE!".to_string());
    };
    let serial = match eval_num_arg(a, ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let Some(dt) = excel_to_naive_date(serial) else {
        return Val::Error("#NUM!".to_string());
    };
    match part {
        0 => Val::Num(dt.year() as f64),
        1 => Val::Num(dt.month() as f64),
        _ => Val::Num(dt.day() as f64),
    }
}

// =================== v4.0 FİNANSAL, İSTATİSTİK & TARİH YARDIMCILARI ===================

fn calc_pmt_raw(rate: f64, nper: f64, pv: f64, fv: f64, typ: f64) -> Result<f64, String> {
    if nper == 0.0 || !nper.is_finite() {
        return Err("#NUM!".to_string());
    }
    if rate.abs() < 1e-12 {
        return Ok(-(pv + fv) / nper);
    }
    let pvif = (1.0 + rate).powf(nper);
    if !pvif.is_finite() || (pvif - 1.0).abs() < 1e-15 {
        return Err("#NUM!".to_string());
    }
    let mut pmt = rate / (pvif - 1.0) * -(pv * pvif + fv);
    if typ != 0.0 {
        pmt /= 1.0 + rate;
    }
    Ok(pmt)
}

fn calc_fv_raw(rate: f64, nper: f64, pmt: f64, pv: f64, typ: f64) -> f64 {
    if rate.abs() < 1e-12 {
        return -(pv + pmt * nper);
    }
    let factor = (1.0 + rate).powf(nper);
    let mult = if typ != 0.0 { 1.0 + rate } else { 1.0 };
    -(pv * factor + pmt * mult * (factor - 1.0) / rate)
}

fn eval_opt_num_arg(args: &[Expr], idx: usize, ctx: &EvalCtx<'_>, default: f64) -> Result<f64, String> {
    match args.get(idx) {
        None => Ok(default),
        Some(e) => {
            let v = eval_expr(e, ctx);
            if matches!(v, Val::Empty) || matches!(&v, Val::Text(s) if s.is_empty()) {
                Ok(default)
            } else {
                v.as_num()
            }
        }
    }
}

fn eval_rate(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 3 {
        return Val::Error("#VALUE!".to_string());
    }
    let nper = match eval_expr(&args[0], ctx).as_num() {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let pmt = match eval_expr(&args[1], ctx).as_num() {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let pv = match eval_expr(&args[2], ctx).as_num() {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let fv = match eval_opt_num_arg(args, 3, ctx, 0.0) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let typ_raw = match eval_opt_num_arg(args, 4, ctx, 0.0) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let typ = if typ_raw != 0.0 { 1.0 } else { 0.0 };
    let guess = match eval_opt_num_arg(args, 5, ctx, 0.1) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    if nper <= 0.0 || !nper.is_finite() {
        return Val::Error("#NUM!".to_string());
    }
    // Kapalı form hızlı yol: pmt == 0 ise pv*(1+r)^n + fv = 0
    if pmt == 0.0 {
        if pv == 0.0 || fv == 0.0 || (pv > 0.0 && fv > 0.0) || (pv < 0.0 && fv < 0.0) {
            return Val::Error("#NUM!".to_string());
        }
        let ratio = -fv / pv;
        if ratio <= 0.0 {
            return Val::Error("#NUM!".to_string());
        }
        let r = ratio.powf(1.0 / nper) - 1.0;
        return if r.is_finite() {
            Val::Num(r)
        } else {
            Val::Error("#NUM!".to_string())
        };
    }

    let eval_f = |r: f64| -> f64 {
        if r.abs() < 1e-10 {
            pv + pmt * nper + fv
        } else {
            let a = (1.0 + r).powf(nper);
            pv * a + pmt * (1.0 + r * typ) * (a - 1.0) / r + fv
        }
    };
    let eval_df = |r: f64| -> f64 {
        if r.abs() < 1e-8 {
            let h = 1e-6;
            (eval_f(r + h) - eval_f(r - h)) / (2.0 * h)
        } else {
            let a = (1.0 + r).powf(nper);
            let da = nper * (1.0 + r).powf(nper - 1.0);
            let y = (a - 1.0) / r;
            let dy = (r * da - (a - 1.0)) / (r * r);
            pv * da + pmt * (typ * y + (1.0 + r * typ) * dy)
        }
    };

    for start_r in [guess, 0.05, 0.01, -0.05, 0.25, 0.5] {
        let mut r = start_r;
        for _ in 0..100 {
            if r <= -1.0 || !r.is_finite() {
                break;
            }
            let f = eval_f(r);
            if f.abs() < 1e-9 {
                return Val::Num(if r == 0.0 { 0.0 } else { r });
            }
            let df = eval_df(r);
            if !df.is_finite() || df.abs() < 1e-15 {
                break;
            }
            let step = (f / df).clamp(-0.5, 0.5);
            let next_r = r - step;
            if (next_r - r).abs() < 1e-11 && eval_f(next_r).abs() < 1e-7 {
                return Val::Num(if next_r == 0.0 { 0.0 } else { next_r });
            }
            r = next_r;
        }
    }
    Val::Error("#NUM!".to_string())
}

fn eval_ipmt(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 4 {
        return Val::Error("#VALUE!".to_string());
    }
    let rate = match eval_expr(&args[0], ctx).as_num() {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let per = match eval_expr(&args[1], ctx).as_num() {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let nper = match eval_expr(&args[2], ctx).as_num() {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let pv = match eval_expr(&args[3], ctx).as_num() {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let fv = match eval_opt_num_arg(args, 4, ctx, 0.0) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let typ_raw = match eval_opt_num_arg(args, 5, ctx, 0.0) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let typ = if typ_raw != 0.0 { 1.0 } else { 0.0 };
    if per < 1.0 || per > nper || nper <= 0.0 {
        return Val::Error("#NUM!".to_string());
    }
    let pmt = match calc_pmt_raw(rate, nper, pv, fv, typ) {
        Ok(p) => p,
        Err(e) => return Val::Error(e),
    };
    if typ != 0.0 && (per - 1.0).abs() < 1e-9 {
        return Val::Num(0.0);
    }
    let ipmt = if typ != 0.0 {
        calc_fv_raw(rate, per - 1.0, pmt, pv, 1.0) * rate / (1.0 + rate)
    } else {
        calc_fv_raw(rate, per - 1.0, pmt, pv, 0.0) * rate
    };
    if ipmt.is_finite() {
        Val::Num(if ipmt == 0.0 { 0.0 } else { ipmt })
    } else {
        Val::Error("#NUM!".to_string())
    }
}

fn eval_ppmt(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 4 {
        return Val::Error("#VALUE!".to_string());
    }
    let rate = match eval_expr(&args[0], ctx).as_num() {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let per = match eval_expr(&args[1], ctx).as_num() {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let nper = match eval_expr(&args[2], ctx).as_num() {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let pv = match eval_expr(&args[3], ctx).as_num() {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let fv = match eval_opt_num_arg(args, 4, ctx, 0.0) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let typ_raw = match eval_opt_num_arg(args, 5, ctx, 0.0) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let typ = if typ_raw != 0.0 { 1.0 } else { 0.0 };
    if per < 1.0 || per > nper || nper <= 0.0 {
        return Val::Error("#NUM!".to_string());
    }
    let pmt = match calc_pmt_raw(rate, nper, pv, fv, typ) {
        Ok(p) => p,
        Err(e) => return Val::Error(e),
    };
    let ipmt = if typ != 0.0 && (per - 1.0).abs() < 1e-9 {
        0.0
    } else if typ != 0.0 {
        calc_fv_raw(rate, per - 1.0, pmt, pv, 1.0) * rate / (1.0 + rate)
    } else {
        calc_fv_raw(rate, per - 1.0, pmt, pv, 0.0) * rate
    };
    let ppmt = pmt - ipmt;
    if ppmt.is_finite() {
        Val::Num(if ppmt == 0.0 { 0.0 } else { ppmt })
    } else {
        Val::Error("#NUM!".to_string())
    }
}

fn eval_sln(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 3 {
        return Val::Error("#VALUE!".to_string());
    }
    let cost = match eval_num_arg(&args[0], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let salvage = match eval_num_arg(&args[1], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let life = match eval_num_arg(&args[2], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    if life == 0.0 {
        return Val::Error("#DIV/0!".to_string());
    }
    Val::Num((cost - salvage) / life)
}

fn eval_db(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 4 {
        return Val::Error("#VALUE!".to_string());
    }
    let cost = match eval_expr(&args[0], ctx).as_num() {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let salvage = match eval_expr(&args[1], ctx).as_num() {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let life = match eval_expr(&args[2], ctx).as_num() {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let period = match eval_expr(&args[3], ctx).as_num() {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let month = match eval_opt_num_arg(args, 4, ctx, 12.0) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    if !cost.is_finite()
        || !salvage.is_finite()
        || !life.is_finite()
        || !period.is_finite()
        || !month.is_finite()
        || cost < 0.0
        || salvage < 0.0
        || life <= 0.0
        || life > 100_000.0
        || period < 1.0
        || period > life + 1.0
        || month < 1.0
        || month > 12.0
    {
        return Val::Error("#NUM!".to_string());
    }
    let max_period = if month < 12.0 { life + 1.0 } else { life };
    if period > max_period {
        return Val::Error("#NUM!".to_string());
    }
    if cost == 0.0 {
        return Val::Num(0.0);
    }
    let rate = ((1.0 - (salvage / cost).powf(1.0 / life)) * 1000.0).round() / 1000.0;
    let p_target = period.floor() as usize;
    let life_u = life.floor() as usize;
    let mut total_dep = 0.0;
    let mut dep = 0.0;
    for p in 1..=p_target {
        if p == 1 {
            dep = cost * rate * month / 12.0;
        } else if p <= life_u {
            dep = (cost - total_dep) * rate;
        } else {
            dep = ((cost - total_dep) * rate * (12.0 - month)) / 12.0;
        }
        total_dep += dep;
        let book = cost - total_dep;
        if book <= salvage.min(0.0) || dep.abs() < 1e-15 {
            if p < p_target {
                dep = 0.0;
            }
            break;
        }
    }
    Val::Num(if dep == 0.0 { 0.0 } else { dep })
}

fn eval_ddb(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 4 {
        return Val::Error("#VALUE!".to_string());
    }
    let cost = match eval_expr(&args[0], ctx).as_num() {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let salvage = match eval_expr(&args[1], ctx).as_num() {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let life = match eval_expr(&args[2], ctx).as_num() {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let period = match eval_expr(&args[3], ctx).as_num() {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let factor = match eval_opt_num_arg(args, 4, ctx, 2.0) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    if !cost.is_finite()
        || !salvage.is_finite()
        || !life.is_finite()
        || !period.is_finite()
        || !factor.is_finite()
        || cost < 0.0
        || salvage < 0.0
        || life <= 0.0
        || life > 100_000.0
        || period < 1.0
        || period > life
        || factor <= 0.0
    {
        return Val::Error("#NUM!".to_string());
    }
    let p_target = period.floor() as usize;
    let mut book = cost;
    let mut dep = 0.0;
    for p in 1..=p_target {
        dep = (book * (factor / life)).min((book - salvage).max(0.0));
        book -= dep;
        if book <= salvage || dep < 1e-15 {
            if p < p_target {
                dep = 0.0;
            }
            break;
        }
    }
    Val::Num(if dep == 0.0 { 0.0 } else { dep })
}

fn resolve_ref_box(
    expr: &Expr,
    ctx: &EvalCtx<'_>,
    depth: usize,
) -> Result<(usize, usize, usize, usize, usize), String> {
    if depth > 8 {
        return Err("#REF!".to_string());
    }
    match expr {
        Expr::Cell(cr) => {
            let s = resolve_sheet_idx(cr.sheet.as_deref(), ctx).ok_or_else(|| "#REF!".to_string())?;
            Ok((s, cr.row, cr.col, 1, 1))
        }
        Expr::Range(rr) => {
            let (s, r0, r1, c0, c1) = read_range_bounds(rr, ctx)?;
            if r0 > r1 || c0 > c1 {
                return Err("#REF!".to_string());
            }
            Ok((s, r0, c0, r1 - r0 + 1, c1 - c0 + 1))
        }
        Expr::Name(nm) => {
            let resolved = resolve_defined_name_expr(nm, ctx).ok_or_else(|| "#NAME?".to_string())?;
            resolve_ref_box(&resolved, ctx, depth + 1)
        }
        Expr::Call { name, args } if name == "INDIRECT" => {
            let Some(a0) = args.first() else {
                return Err("#VALUE!".to_string());
            };
            let v0 = eval_expr(a0, ctx);
            if let Val::Error(e) = v0 {
                return Err(e);
            }
            if let Some(a1_expr) = args.get(1) {
                let v1 = eval_expr(a1_expr, ctx);
                if let Val::Error(e) = v1 {
                    return Err(e);
                }
                let a1 = v1.as_bool()?;
                if !a1 {
                    return Err("#REF!".to_string());
                }
            }
            let ref_text = v0.as_text()?;
            let trimmed = ref_text.trim();
            if trimmed.is_empty() {
                return Err("#REF!".to_string());
            }
            let parsed = crate::parser::parse_formula(&format!("={}", trimmed))
                .map_err(|_| "#REF!".to_string())?;
            resolve_ref_box(&parsed, ctx, depth + 1)
        }
        Expr::Call { name, args } if name == "OFFSET" => {
            compute_offset_box(args, ctx, depth + 1)
        }
        _ => Err("#VALUE!".to_string()),
    }
}

fn compute_offset_box(
    args: &[Expr],
    ctx: &EvalCtx<'_>,
    depth: usize,
) -> Result<(usize, usize, usize, usize, usize), String> {
    if args.len() < 3 {
        return Err("#VALUE!".to_string());
    }
    let (s_idx, r0, c0, base_h, base_w) = resolve_ref_box(&args[0], ctx, depth)?;
    let parse_offset_i64 = |val: Val, oob_err: &str| -> Result<i64, String> {
        let f = val.as_num()?;
        if !f.is_finite() {
            return Err("#VALUE!".to_string());
        }
        let t = f.trunc();
        if t < -(EXCEL_MAX_ROWS as f64) || t > (EXCEL_MAX_ROWS as f64) {
            return Err(oob_err.to_string());
        }
        Ok(t as i64)
    };
    let rows_off = parse_offset_i64(eval_expr(&args[1], ctx), "#REF!")?;
    let cols_off = parse_offset_i64(eval_expr(&args[2], ctx), "#REF!")?;
    let h = match args.get(3) {
        Some(e) => {
            let v = eval_expr(e, ctx);
            if matches!(v, Val::Empty) || matches!(&v, Val::Text(s) if s.is_empty()) {
                base_h as i64
            } else {
                parse_offset_i64(v, "#REF!")?
            }
        }
        None => base_h as i64,
    };
    let w = match args.get(4) {
        Some(e) => {
            let v = eval_expr(e, ctx);
            if matches!(v, Val::Empty) || matches!(&v, Val::Text(s) if s.is_empty()) {
                base_w as i64
            } else {
                parse_offset_i64(v, "#REF!")?
            }
        }
        None => base_w as i64,
    };
    let nr0_i = (r0 as i64)
        .checked_add(rows_off)
        .ok_or_else(|| "#REF!".to_string())?;
    let nc0_i = (c0 as i64)
        .checked_add(cols_off)
        .ok_or_else(|| "#REF!".to_string())?;
    if nr0_i < 0 || nc0_i < 0 || h <= 0 || w <= 0 {
        return Err("#REF!".to_string());
    }
    let nr0 = nr0_i as usize;
    let nc0 = nc0_i as usize;
    let h_u = h as usize;
    let w_u = w as usize;
    let nr1 = nr0
        .checked_add(h_u)
        .and_then(|v| v.checked_sub(1))
        .ok_or_else(|| "#REF!".to_string())?;
    let nc1 = nc0
        .checked_add(w_u)
        .and_then(|v| v.checked_sub(1))
        .ok_or_else(|| "#REF!".to_string())?;
    if nr0 >= EXCEL_MAX_ROWS
        || nc0 >= EXCEL_MAX_COLS
        || nr1 >= EXCEL_MAX_ROWS
        || nc1 >= EXCEL_MAX_COLS
    {
        return Err("#REF!".to_string());
    }
    Ok((s_idx, nr0, nc0, h_u, w_u))
}

fn eval_box_to_val(s_idx: usize, r0: usize, c0: usize, h: usize, w: usize, ctx: &EvalCtx<'_>) -> Val {
    if s_idx >= ctx.wb.sheets.len() {
        return Val::Error("#REF!".to_string());
    }
    let sheet = &ctx.wb.sheets[s_idx];
    if h == 1 && w == 1 {
        if r0 >= sheet.row_count || c0 >= sheet.col_count() {
            return Val::Empty;
        }
        return Val::from_cell_value(sheet.get_cell(r0, c0, &ctx.wb.string_pool));
    }
    if h.saturating_mul(w) > 250_000 {
        return Val::Error("#NUM!".to_string());
    }
    let mut mat = Vec::with_capacity(h);
    for dr in 0..h {
        let r = r0 + dr;
        let mut row_v = Vec::with_capacity(w);
        for dc in 0..w {
            let c = c0 + dc;
            let cv = if r < sheet.row_count && c < sheet.col_count() {
                sheet.get_cell(r, c, &ctx.wb.string_pool)
            } else {
                CellValue::Empty
            };
            row_v.push(Val::from_cell_value(cv));
        }
        mat.push(row_v);
    }
    wrap_matrix_result(mat)
}

/// `INDIRECT` / `OFFSET` hedeflerinde dinamik döngüsel başvuru (`#CYCLE!`) denetimi.
fn box_creates_cycle(
    s_idx: usize,
    r0: usize,
    c0: usize,
    h: usize,
    w: usize,
    ctx: &EvalCtx<'_>,
) -> bool {
    let origin = (ctx.sheet_idx, ctx.cur_row, ctx.cur_col);
    let r1 = r0.saturating_add(h.saturating_sub(1));
    let c1 = c0.saturating_add(w.saturating_sub(1));
    if s_idx == origin.0 && origin.1 >= r0 && origin.1 <= r1 && origin.2 >= c0 && origin.2 <= c1 {
        return true;
    }
    if s_idx >= ctx.wb.sheets.len() {
        return false;
    }
    // Hedef kutu içinde formül yoksa döngü oluşamaz (O(1) hızlı çıkış)
    let sheet = &ctx.wb.sheets[s_idx];
    if sheet.formulas.is_empty() {
        return false;
    }
    let mut starts: Vec<(usize, usize, usize)> = Vec::new();
    if h == 1 && w == 1 {
        if sheet.formulas.contains_key(&(r0 as u32, c0 as u32)) {
            starts.push((s_idx, r0, c0));
        }
    } else {
        for &(fr, fc) in sheet.formulas.keys() {
            let fru = fr as usize;
            let fcu = fc as usize;
            if fru >= r0 && fru <= r1 && fcu >= c0 && fcu <= c1 {
                starts.push((s_idx, fru, fcu));
                if starts.len() >= 256 {
                    break;
                }
            }
        }
    }
    if starts.is_empty() {
        return false;
    }
    let already_active = ACTIVE_REF_EVAL_CELLS.with(|stk| {
        let b = stk.borrow();
        b.len() >= 32 || b.iter().any(|&x| x == origin)
    });
    if already_active {
        return true;
    }
    ACTIVE_REF_EVAL_CELLS.with(|stk| stk.borrow_mut().push(origin));
    let mut visited: ahash::AHashSet<(usize, usize, usize)> = ahash::AHashSet::new();
    let mut stack = starts;
    let mut found = false;
    while let Some(cur) = stack.pop() {
        if cur == origin {
            found = true;
            break;
        }
        if !visited.insert(cur) || visited.len() > 256 {
            continue;
        }
        let Some(raw) = ctx.wb.sheets.get(cur.0).and_then(|sh| sh.formulas.get(&(cur.1 as u32, cur.2 as u32))) else {
            continue;
        };
        let canon = crate::locale::normalize_to_canonical_en(raw);
        let Ok(expr) = crate::parser::parse_formula(&canon) else {
            continue;
        };
        let mut deps = crate::parser::FormulaDeps::default();
        crate::parser::collect_dependencies_with_wb(&expr, ctx.wb, &mut deps);
        let sub_ctx = EvalCtx {
            wb: ctx.wb,
            sheet_idx: cur.0,
            cur_row: cur.1,
            cur_col: cur.2,
        };
        for cr in &deps.cells {
            if let Some(ts) = resolve_sheet_idx(cr.sheet.as_deref(), &sub_ctx) {
                let nxt = (ts, cr.row, cr.col);
                if nxt == origin {
                    found = true;
                    break;
                }
                if ctx.wb.sheets[ts].formulas.contains_key(&(cr.row as u32, cr.col as u32)) {
                    stack.push(nxt);
                }
            }
        }
        if found {
            break;
        }
        for rr in &deps.ranges {
            if let Ok(sheets) = resolve_sheet_indices(rr, &sub_ctx) {
                for ts in sheets {
                    let (tr0, tr1, tc0, tc1) = read_range_bounds_for_sheet(rr, ts, &sub_ctx);
                    if ts == origin.0 && origin.1 >= tr0 && origin.1 <= tr1 && origin.2 >= tc0 && origin.2 <= tc1 {
                        found = true;
                        break;
                    }
                    for &(fr, fc) in ctx.wb.sheets[ts].formulas.keys() {
                        let fru = fr as usize;
                        let fcu = fc as usize;
                        if fru >= tr0 && fru <= tr1 && fcu >= tc0 && fcu <= tc1 {
                            stack.push((ts, fru, fcu));
                        }
                    }
                }
            }
            if found {
                break;
            }
        }
        if found {
            break;
        }
        // Dinamik INDIRECT / OFFSET hedeflerini de izle
        collect_dynamic_ref_targets(&expr, &sub_ctx, origin, &mut stack, &mut found);
        if found {
            break;
        }
    }
    ACTIVE_REF_EVAL_CELLS.with(|stk| {
        stk.borrow_mut().pop();
    });
    found
}

fn collect_dynamic_ref_targets(
    expr: &Expr,
    ctx: &EvalCtx<'_>,
    origin: (usize, usize, usize),
    stack: &mut Vec<(usize, usize, usize)>,
    found: &mut bool,
) {
    if *found {
        return;
    }
    match expr {
        Expr::Unary(_, e) => collect_dynamic_ref_targets(e, ctx, origin, stack, found),
        Expr::Binary(_, l, r) => {
            collect_dynamic_ref_targets(l, ctx, origin, stack, found);
            collect_dynamic_ref_targets(r, ctx, origin, stack, found);
        }
        Expr::Call { name, args } => {
            if name == "INDIRECT" || name == "OFFSET" {
                let res = if name == "INDIRECT" {
                    resolve_ref_box(expr, ctx, 0)
                } else {
                    compute_offset_box(args, ctx, 0)
                };
                if let Ok((ts, tr0, tc0, th, tw)) = res {
                    let tr1 = tr0.saturating_add(th.saturating_sub(1));
                    let tc1 = tc0.saturating_add(tw.saturating_sub(1));
                    if ts == origin.0
                        && origin.1 >= tr0
                        && origin.1 <= tr1
                        && origin.2 >= tc0
                        && origin.2 <= tc1
                    {
                        *found = true;
                        return;
                    }
                    if let Some(sh) = ctx.wb.sheets.get(ts) {
                        for &(fr, fc) in sh.formulas.keys() {
                            let fru = fr as usize;
                            let fcu = fc as usize;
                            if fru >= tr0 && fru <= tr1 && fcu >= tc0 && fcu <= tc1 {
                                stack.push((ts, fru, fcu));
                            }
                        }
                    }
                }
            }
            for a in args {
                collect_dynamic_ref_targets(a, ctx, origin, stack, found);
                if *found {
                    return;
                }
            }
        }
        _ => {}
    }
}

fn eval_indirect(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.is_empty() {
        return Val::Error("#VALUE!".to_string());
    }
    let v0 = eval_expr(&args[0], ctx);
    if v0.is_error() {
        return v0;
    }
    if let Some(a1_expr) = args.get(1) {
        let v1 = eval_expr(a1_expr, ctx);
        if v1.is_error() {
            return v1;
        }
        let a1 = match v1.as_bool() {
            Ok(b) => b,
            Err(e) => return Val::Error(e),
        };
        if !a1 {
            return Val::Error("#REF!".to_string());
        }
    }
    let Ok(ref_text) = v0.as_text() else {
        return Val::Error("#REF!".to_string());
    };
    let trimmed = ref_text.trim();
    if trimmed.is_empty() {
        return Val::Error("#REF!".to_string());
    }
    let Ok(parsed) = crate::parser::parse_formula(&format!("={}", trimmed)) else {
        return Val::Error("#REF!".to_string());
    };
    match parsed {
        Expr::Cell(cr) => {
            if let Some(ts) = resolve_sheet_idx(cr.sheet.as_deref(), ctx) {
                if box_creates_cycle(ts, cr.row, cr.col, 1, 1, ctx) {
                    return Val::Error("#CYCLE!".to_string());
                }
            }
            read_cell_ref(&cr, ctx)
        }
        Expr::Range(ref rr) => {
            if let Ok(sheets) = resolve_sheet_indices(rr, ctx) {
                for ts in sheets {
                    let (r0, r1, c0, c1) = read_range_bounds_for_sheet(rr, ts, ctx);
                    if r0 <= r1
                        && c0 <= c1
                        && box_creates_cycle(ts, r0, c0, r1 - r0 + 1, c1 - c0 + 1, ctx)
                    {
                        return Val::Error("#CYCLE!".to_string());
                    }
                }
            }
            match eval_matrix(&parsed, ctx) {
                Ok(m) => wrap_matrix_result(m),
                Err(e) => Val::Error(e),
            }
        }
        Expr::Name(nm) => match resolve_defined_name_expr(&nm, ctx) {
            Some(Expr::Range(rr)) => {
                if let Ok(sheets) = resolve_sheet_indices(&rr, ctx) {
                    for ts in sheets {
                        let (r0, r1, c0, c1) = read_range_bounds_for_sheet(&rr, ts, ctx);
                        if r0 <= r1
                            && c0 <= c1
                            && box_creates_cycle(ts, r0, c0, r1 - r0 + 1, c1 - c0 + 1, ctx)
                        {
                            return Val::Error("#CYCLE!".to_string());
                        }
                    }
                }
                match eval_matrix(&Expr::Range(rr), ctx) {
                    Ok(m) => wrap_matrix_result(m),
                    Err(e) => Val::Error(e),
                }
            }
            Some(Expr::Cell(cr)) => {
                if let Some(ts) = resolve_sheet_idx(cr.sheet.as_deref(), ctx) {
                    if box_creates_cycle(ts, cr.row, cr.col, 1, 1, ctx) {
                        return Val::Error("#CYCLE!".to_string());
                    }
                }
                read_cell_ref(&cr, ctx)
            }
            Some(_) => eval_defined_name_guarded(&nm, ctx),
            None => Val::Error("#REF!".to_string()),
        },
        _ => Val::Error("#REF!".to_string()),
    }
}

fn eval_offset(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    match compute_offset_box(args, ctx, 0) {
        Ok((s_idx, r0, c0, h, w)) => {
            if box_creates_cycle(s_idx, r0, c0, h, w, ctx) {
                return Val::Error("#CYCLE!".to_string());
            }
            eval_box_to_val(s_idx, r0, c0, h, w, ctx)
        }
        Err(e) => Val::Error(e),
    }
}

fn eval_pmt(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 3 {
        return Val::Error("#VALUE!".to_string());
    }
    let rate = match eval_num_arg(&args[0], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let nper = match eval_num_arg(&args[1], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let pv = match eval_num_arg(&args[2], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let fv = match eval_opt_num_arg(args, 3, ctx, 0.0) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let typ = match eval_opt_num_arg(args, 4, ctx, 0.0) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    if nper == 0.0 {
        return Val::Error("#NUM!".to_string());
    }
    if rate.abs() < 1e-12 {
        return Val::Num(-(pv + fv) / nper);
    }
    let pvif = (1.0 + rate).powf(nper);
    let mut pmt = rate / (pvif - 1.0) * -(pv * pvif + fv);
    if typ != 0.0 {
        pmt /= 1.0 + rate;
    }
    Val::Num(pmt)
}

fn eval_fv(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 3 {
        return Val::Error("#VALUE!".to_string());
    }
    let rate = match eval_num_arg(&args[0], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let nper = match eval_num_arg(&args[1], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let pmt = match eval_num_arg(&args[2], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let pv = match eval_opt_num_arg(args, 3, ctx, 0.0) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let typ = match eval_opt_num_arg(args, 4, ctx, 0.0) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    if rate.abs() < 1e-12 {
        return Val::Num(-(pv + pmt * nper));
    }
    let factor = (1.0 + rate).powf(nper);
    let mult = if typ != 0.0 { 1.0 + rate } else { 1.0 };
    Val::Num(-(pv * factor + pmt * mult * (factor - 1.0) / rate))
}

fn eval_pv(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 3 {
        return Val::Error("#VALUE!".to_string());
    }
    let rate = match eval_num_arg(&args[0], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let nper = match eval_num_arg(&args[1], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let pmt = match eval_num_arg(&args[2], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let fv = match eval_opt_num_arg(args, 3, ctx, 0.0) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let typ = match eval_opt_num_arg(args, 4, ctx, 0.0) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    if rate.abs() < 1e-12 {
        return Val::Num(-(fv + pmt * nper));
    }
    let factor = (1.0 + rate).powf(nper);
    let mult = if typ != 0.0 { 1.0 + rate } else { 1.0 };
    Val::Num(-((fv + pmt * mult * (factor - 1.0) / rate) / factor))
}

fn eval_npv(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 2 {
        return Val::Error("#VALUE!".to_string());
    }
    let rate = match eval_num_arg(&args[0], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    if (1.0 + rate).abs() < 1e-12 {
        return Val::Error("#DIV/0!".to_string());
    }
    match collect_numbers(&args[1..], ctx, false) {
        Ok(cfs) => {
            let mut sum = 0.0;
            for (i, cf) in cfs.iter().enumerate() {
                sum += cf / (1.0 + rate).powi((i + 1) as i32);
            }
            Val::Num(sum)
        }
        Err(e) => Val::Error(e),
    }
}

fn eval_nper(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 3 {
        return Val::Error("#VALUE!".to_string());
    }
    let rate = match eval_num_arg(&args[0], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let pmt = match eval_num_arg(&args[1], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let pv = match eval_num_arg(&args[2], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let fv = match eval_opt_num_arg(args, 3, ctx, 0.0) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let typ = match eval_opt_num_arg(args, 4, ctx, 0.0) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    if rate.abs() < 1e-12 {
        if pmt == 0.0 {
            return Val::Error("#DIV/0!".to_string());
        }
        return Val::Num(-(pv + fv) / pmt);
    }
    let mult = if typ != 0.0 { 1.0 + rate } else { 1.0 };
    let num = pmt * mult - fv * rate;
    let den = pv * rate + pmt * mult;
    if den == 0.0 || (num / den) <= 0.0 {
        Val::Error("#NUM!".to_string())
    } else {
        Val::Num((num / den).ln() / (1.0 + rate).ln())
    }
}

fn eval_kth_extreme(args: &[Expr], ctx: &EvalCtx<'_>, largest: bool) -> Val {
    if args.len() < 2 {
        return Val::Error("#VALUE!".to_string());
    }
    let mut nums = match collect_numbers(&args[0..1], ctx, false) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let kf = match eval_num_arg(&args[1], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let k = kf.floor() as isize;
    if k < 1 || (k as usize) > nums.len() {
        return Val::Error("#NUM!".to_string());
    }
    nums.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let idx = if largest { nums.len() - k as usize } else { (k - 1) as usize };
    Val::Num(nums[idx])
}

fn eval_rank(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 2 {
        return Val::Error("#VALUE!".to_string());
    }
    let target = match eval_num_arg(&args[0], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let nums = match collect_numbers(&args[1..2], ctx, false) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let ascending = match eval_opt_num_arg(args, 2, ctx, 0.0) {
        Ok(v) => v != 0.0,
        Err(e) => return Val::Error(e),
    };
    if !nums.iter().any(|&x| (x - target).abs() < 1e-12) {
        return Val::Error("#N/A".to_string());
    }
    let better = nums
        .iter()
        .filter(|&&x| if ascending { x < target - 1e-12 } else { x > target + 1e-12 })
        .count();
    Val::Num((better + 1) as f64)
}

fn eval_variance_or_stdev(args: &[Expr], ctx: &EvalCtx<'_>, sample: bool, sqrt_out: bool) -> Val {
    let nums = match collect_numbers(args, ctx, false) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let min_n = if sample { 2 } else { 1 };
    if nums.len() < min_n {
        return Val::Error("#DIV/0!".to_string());
    }
    let mean = nums.iter().sum::<f64>() / nums.len() as f64;
    let denom = if sample { (nums.len() - 1) as f64 } else { nums.len() as f64 };
    let var = nums.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / denom;
    Val::Num(if sqrt_out { var.sqrt() } else { var })
}

fn eval_percentile(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 2 {
        return Val::Error("#VALUE!".to_string());
    }
    let mut nums = match collect_numbers(&args[0..1], ctx, false) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let k = match eval_num_arg(&args[1], ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    if nums.is_empty() || !(0.0..=1.0).contains(&k) {
        return Val::Error("#NUM!".to_string());
    }
    nums.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let pos = k * (nums.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    let frac = pos - lo as f64;
    Val::Num(nums[lo] + (nums[hi] - nums[lo]) * frac)
}

/// `AVERAGEIFS` (mode 0), `MAXIFS` (mode 1), `MINIFS` (mode 2).
fn eval_multi_cond_agg(args: &[Expr], ctx: &EvalCtx<'_>, mode: u8) -> Val {
    if args.len() < 3 || (args.len() - 1) % 2 != 0 {
        return Val::Error("#VALUE!".to_string());
    }
    let pair_count = (args.len() - 1) / 2;
    let target_box = match resolve_single_sheet_range_raw(&args[0], ctx) {
        Ok(b) => b,
        Err(e) => return Val::Error(e),
    };
    let mut compiled_crits = Vec::with_capacity(pair_count);
    let mut crit_boxes: Vec<Option<ResolvedRange>> = Vec::with_capacity(pair_count);
    for p in 0..pair_count {
        match resolve_single_sheet_range_raw(&args[1 + p * 2], ctx) {
            Ok(b) => crit_boxes.push(b),
            Err(e) => return Val::Error(e),
        }
        compiled_crits.push(CompiledCriteria::compile(&eval_expr(&args[2 + p * 2], ctx)));
    }

    if let Some(target_r) = target_box {
        if crit_boxes.iter().all(|b| b.is_some()) {
            let cboxes: Vec<ResolvedRange> = crit_boxes.into_iter().map(|b| b.unwrap()).collect();
            let mut all_boxes = Vec::with_capacity(1 + cboxes.len());
            all_boxes.push(target_r);
            all_boxes.extend_from_slice(&cboxes);
            let Some((rows, cols)) = resolve_paired_range_dims(&all_boxes, ctx.wb) else {
                return Val::Error("#VALUE!".to_string());
            };
            let pool = &ctx.wb.string_pool;
            let target_sheet = &ctx.wb.sheets[target_r.sheet_idx];
            let mut sum = 0.0;
            let mut cnt = 0usize;
            let mut max_v = f64::NEG_INFINITY;
            let mut min_v = f64::INFINITY;
            for dc in 0..cols {
                let tc = target_r.c0 + dc;
                if tc >= target_sheet.columns.len() {
                    continue;
                }
                let target_col = &target_sheet.columns[tc];
                if matches!(
                    target_col,
                    ColumnData::Empty { .. } | ColumnData::Text { .. } | ColumnData::Bool { .. }
                ) {
                    continue;
                }
                let mut impossible = false;
                for (p, cb) in cboxes.iter().enumerate() {
                    if !can_match_sheet_col(
                        &compiled_crits[p],
                        &ctx.wb.sheets[cb.sheet_idx],
                        cb.c0 + dc,
                    ) {
                        impossible = true;
                        break;
                    }
                }
                if impossible {
                    continue;
                }
                let scan_rows = target_col.len().saturating_sub(target_r.r0).min(rows);
                for dr in 0..scan_rows {
                    let tv = target_col.get_compact(target_r.r0 + dr);
                    if !matches!(
                        tv,
                        CompactValue::Int(_)
                            | CompactValue::Float(_)
                            | CompactValue::Date(_)
                            | CompactValue::Error(_)
                    ) {
                        continue;
                    }
                    let mut ok = true;
                    for (p, cb) in cboxes.iter().enumerate() {
                        let cv =
                            sheet_col_compact(&ctx.wb.sheets[cb.sheet_idx], cb.c0 + dc, cb.r0 + dr);
                        if !compiled_crits[p].matches_compact(cv, pool) {
                            ok = false;
                            break;
                        }
                    }
                    if ok {
                        let n = match tv {
                            CompactValue::Error(id) => {
                                return Val::Error(pool.get(id).to_string());
                            }
                            CompactValue::Int(i) => i as f64,
                            CompactValue::Float(f) | CompactValue::Date(f) => f,
                            _ => continue,
                        };
                        sum += n;
                        cnt += 1;
                        if n > max_v {
                            max_v = n;
                        }
                        if n < min_v {
                            min_v = n;
                        }
                    }
                }
            }
            return match mode {
                0 => {
                    if cnt == 0 {
                        Val::Error("#DIV/0!".to_string())
                    } else {
                        Val::Num(sum / cnt as f64)
                    }
                }
                1 => Val::Num(if cnt == 0 { 0.0 } else { max_v }),
                _ => Val::Num(if cnt == 0 { 0.0 } else { min_v }),
            };
        }
    }

    let target_vals = match collect_arg_values(&args[0..1], ctx, false) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let mut crit_ranges = Vec::with_capacity(pair_count);
    for p in 0..pair_count {
        let cr = match collect_arg_values(&args[1 + p * 2..2 + p * 2], ctx, false) {
            Ok(v) => v,
            Err(e) => return Val::Error(e),
        };
        if cr.len() != target_vals.len() {
            return Val::Error("#VALUE!".to_string());
        }
        crit_ranges.push(cr);
    }

    let mut matched = Vec::new();
    for (i, tv) in target_vals.iter().enumerate() {
        let ok = (0..pair_count).all(|p| compiled_crits[p].matches_val(&crit_ranges[p][i]));
        if ok {
            match tv {
                Val::Error(e) => return Val::Error(e.clone()),
                Val::Num(n) => matched.push(*n),
                _ => {}
            }
        }
    }
    match mode {
        0 => {
            if matched.is_empty() {
                Val::Error("#DIV/0!".to_string())
            } else {
                Val::Num(matched.iter().sum::<f64>() / matched.len() as f64)
            }
        }
        1 => {
            if matched.is_empty() {
                Val::Num(0.0)
            } else {
                Val::Num(matched.into_iter().fold(f64::NEG_INFINITY, f64::max))
            }
        }
        _ => {
            if matched.is_empty() {
                Val::Num(0.0)
            } else {
                Val::Num(matched.into_iter().fold(f64::INFINITY, f64::min))
            }
        }
    }
}

fn eval_edate_or_eomonth(args: &[Expr], ctx: &EvalCtx<'_>, end_of_month: bool) -> Val {
    if args.len() < 2 {
        return Val::Error("#VALUE!".to_string());
    }
    let v0 = eval_expr(&args[0], ctx);
    if v0.is_error() {
        return v0;
    }
    let v1 = eval_expr(&args[1], ctx);
    if v1.is_error() {
        return v1;
    }
    let (Ok(serial), Ok(months_f)) = (v0.as_num(), v1.as_num()) else {
        return Val::Error("#VALUE!".to_string());
    };
    if !serial.is_finite() || !months_f.is_finite() || months_f.abs() > 1e12 {
        return Val::Error("#NUM!".to_string());
    }
    let Some(dt) = excel_to_naive_date(serial) else {
        return Val::Error("#NUM!".to_string());
    };
    let months_i64 = months_f.trunc() as i64;
    let Some(total_m) = (dt.year() as i64)
        .checked_mul(12)
        .and_then(|v| v.checked_add(dt.month() as i64 - 1))
        .and_then(|v| v.checked_add(months_i64))
    else {
        return Val::Error("#NUM!".to_string());
    };
    let ny_i64 = total_m.div_euclid(12);
    let Ok(ny) = i32::try_from(ny_i64) else {
        return Val::Error("#NUM!".to_string());
    };
    if !(1900..=9999).contains(&ny) {
        return Val::Error("#NUM!".to_string());
    }
    let nm = (total_m.rem_euclid(12) + 1) as u32;
    let last_day = days_in_month(ny, nm);
    let nd = if end_of_month { last_day } else { dt.day().min(last_day) };
    match NaiveDate::from_ymd_opt(ny, nm, nd) {
        Some(res) => Val::Num(naive_date_to_excel(res)),
        None => Val::Error("#NUM!".to_string()),
    }
}

fn days_in_month(y: i32, m: u32) -> u32 {
    let next_m = if m == 12 {
        y.checked_add(1).and_then(|ny| NaiveDate::from_ymd_opt(ny, 1, 1))
    } else {
        NaiveDate::from_ymd_opt(y, m + 1, 1)
    };
    next_m
        .and_then(|d| d.pred_opt())
        .map(|d| d.day())
        .unwrap_or(28)
}

fn eval_weekday(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    let Some(a0) = args.first() else {
        return Val::Error("#VALUE!".to_string());
    };
    let serial = match eval_num_arg(a0, ctx) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let ret_type = match eval_opt_num_arg(args, 1, ctx, 1.0) {
        Ok(v) => v as i32,
        Err(e) => return Val::Error(e),
    };
    let Some(dt) = excel_to_naive_date(serial) else {
        return Val::Error("#NUM!".to_string());
    };
    let num = match ret_type {
        2 => dt.weekday().number_from_monday(),
        3 => dt.weekday().num_days_from_monday(),
        _ => dt.weekday().number_from_sunday(),
    };
    Val::Num(num as f64)
}

fn eval_networkdays(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 2 {
        return Val::Error("#VALUE!".to_string());
    }
    let v0 = eval_expr(&args[0], ctx);
    if v0.is_error() {
        return v0;
    }
    let v1 = eval_expr(&args[1], ctx);
    if v1.is_error() {
        return v1;
    }
    let (Ok(s1), Ok(s2)) = (v0.as_num(), v1.as_num()) else {
        return Val::Error("#VALUE!".to_string());
    };
    let (Some(d1), Some(d2)) = (excel_to_naive_date(s1), excel_to_naive_date(s2)) else {
        return Val::Error("#NUM!".to_string());
    };

    let mut holidays: std::collections::HashSet<NaiveDate> = std::collections::HashSet::new();
    if let Some(hol_arg) = args.get(2) {
        match collect_arg_values(std::slice::from_ref(hol_arg), ctx, false) {
            Ok(vals) => {
                for v in vals {
                    match v {
                        Val::Empty => {}
                        Val::Error(e) => return Val::Error(e),
                        other => {
                            let Ok(hn) = other.as_num() else {
                                return Val::Error("#VALUE!".to_string());
                            };
                            let Some(hd) = excel_to_naive_date(hn) else {
                                return Val::Error("#NUM!".to_string());
                            };
                            holidays.insert(hd);
                        }
                    }
                }
            }
            Err(e) => return Val::Error(e),
        }
    }

    let sign = if d2 >= d1 { 1.0 } else { -1.0 };
    let (lo, hi) = if d2 >= d1 { (d1, d2) } else { (d2, d1) };
    let total_days = (hi - lo).num_days() + 1;
    let full_weeks = total_days / 7;
    let rem_days = (total_days % 7) as u32;
    let mut workdays = full_weeks * 5;
    let start_wd = lo.weekday().num_days_from_monday();
    for off in 0..rem_days {
        if (start_wd + off) % 7 < 5 {
            workdays += 1;
        }
    }
    for hd in &holidays {
        if *hd >= lo && *hd <= hi && hd.weekday().num_days_from_monday() < 5 {
            workdays -= 1;
        }
    }
    Val::Num(workdays as f64 * sign)
}

fn looks_like_excel_datetime_section(section: &str) -> bool {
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
    if low.contains('0') {
        let bytes = low.as_bytes();
        for (idx, &b) in bytes.iter().enumerate() {
            if b == b'0' {
                let mut j = idx;
                while j > 0 && bytes[j - 1] == b'0' {
                    j -= 1;
                }
                if !(j >= 2 && bytes[j - 1] == b'.' && bytes[j - 2] == b's') {
                    return false;
                }
            }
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

fn format_text_num_safe(n: f64, pat: &str) -> Val {
    if !n.is_finite() {
        return Val::Error("#NUM!".to_string());
    }
    let sections: Vec<&str> = pat.split(';').collect();
    let active_sec = if n < 0.0 && sections.len() >= 2 {
        sections[1]
    } else if n == 0.0 && sections.len() >= 3 {
        sections[2]
    } else {
        sections.first().copied().unwrap_or(pat)
    };
    if looks_like_excel_datetime_section(active_sec) && excel_to_naive_date(n).is_none() {
        return Val::Error("#NUM!".to_string());
    }
    Val::Text(anvilgrid_core::format_with_excel_pattern(n, pat))
}

fn eval_text_format(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 2 {
        return Val::Error("#VALUE!".to_string());
    }
    let v = eval_expr(&args[0], ctx);
    if v.is_error() {
        return v;
    }
    let pat = match eval_text_arg(&args[1], ctx) {
        Ok(p) => p,
        Err(e) => return Val::Error(e),
    };
    match v {
        Val::Num(n) => format_text_num_safe(n, &pat),
        Val::Text(s) => Val::Text(s),
        Val::Empty => format_text_num_safe(0.0, &pat),
        Val::Error(e) => Val::Error(e),
        Val::Bool(b) => Val::Text(if b { "TRUE" } else { "FALSE" }.to_string()),
        Val::Array(_) => {
            let s = v.scalar_top_left().clone();
            match s {
                Val::Num(n) => format_text_num_safe(n, &pat),
                Val::Text(t) => Val::Text(t),
                Val::Empty => format_text_num_safe(0.0, &pat),
                Val::Error(e) => Val::Error(e),
                Val::Bool(b) => Val::Text(if b { "TRUE" } else { "FALSE" }.to_string()),
                Val::Array(_) => Val::Error("#VALUE!".to_string()),
            }
        }
    }
}
