//! Excel formül AST değerlendiricisi (Evaluator).
//! 70+ yerleşik Excel fonksiyonu (Matematik, İstatistik, Koşullu, Mantıksal, Arama, Metin, Tarih, Bilgi),
//! sayfalar arası başvurular, filtre uyumlu `SUBTOTAL` (101-111) ve Excel hata yayılımı.

use chrono::{Datelike, Local, NaiveDate, Timelike};
use anvilgrid_core::{CellValue, Workbook};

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
        "COUNT" => {
            // Aralıktaki hata/metin/boş hücreleri yok sayarak yalnızca geçerli sayıları sayar!
            match collect_arg_values(args, ctx, false) {
                Ok(vals) => {
                    let cnt = vals.iter().filter(|v| matches!(v, Val::Num(_))).count();
                    Val::Num(cnt as f64)
                }
                Err(e) => Val::Error(e),
            }
        }
        "COUNTA" => match collect_arg_values(args, ctx, false) {
            Ok(vals) => Val::Num(vals.iter().filter(|v| !matches!(v, Val::Empty)).count() as f64),
            Err(e) => Val::Error(e),
        },
        "COUNTBLANK" => {
            if args.is_empty() {
                return Val::Error("#VALUE!".to_string());
            }
            match collect_arg_values(args, ctx, false) {
                Ok(vals) => Val::Num(
                    vals.iter()
                        .filter(|v| matches!(v, Val::Empty) || matches!(v, Val::Text(s) if s.is_empty()))
                        .count() as f64,
                ),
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
            let Ok(s) = eval_expr(&args[0], ctx).as_text() else {
                return Val::Error("#VALUE!".to_string());
            };
            let Ok(n) = eval_expr(&args[1], ctx).as_num() else {
                return Val::Error("#VALUE!".to_string());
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
            let (Ok(y), Ok(m), Ok(d)) = (
                eval_expr(&args[0], ctx).as_num(),
                eval_expr(&args[1], ctx).as_num(),
                eval_expr(&args[2], ctx).as_num(),
            ) else {
                return Val::Error("#VALUE!".to_string());
            };
            let y_i = y.trunc() as i64;
            let m_i = m.trunc() as i64;
            let d_i = d.trunc() as i64;
            let base_y = if (0..1900).contains(&y_i) { 1900 + y_i } else { y_i };
            let total_months = base_y.saturating_mul(12).saturating_add(m_i - 1);
            let adj_y = total_months.div_euclid(12);
            let adj_m = (total_months.rem_euclid(12) + 1) as u32;
            match NaiveDate::from_ymd_opt(adj_y as i32, adj_m, 1)
                .and_then(|first| first.checked_add_signed(chrono::Duration::days(d_i - 1)))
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
            let Ok(n) = eval_expr(a0, ctx).as_num() else {
                return Val::Error("#VALUE!".to_string());
            };
            let base = args
                .get(1)
                .and_then(|e| eval_expr(e, ctx).as_num().ok())
                .unwrap_or(10.0);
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
            let Ok(idx_f) = eval_expr(&args[0], ctx).as_num() else {
                return Val::Error("#VALUE!".to_string());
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
        2 => match collect_arg_values_ex(rest, ctx, skip_filtered, skip_manual_hidden, true) {
            Ok(vals) => {
                let cnt = vals.iter().filter(|v| matches!(v, Val::Num(_))).count();
                Val::Num(cnt as f64)
            }
            Err(e) => Val::Error(e),
        },
        3 => match collect_arg_values_ex(rest, ctx, skip_filtered, skip_manual_hidden, true) {
            Ok(v) => Val::Num(v.iter().filter(|x| !matches!(x, Val::Empty)).count() as f64),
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
    let mut arrays: Vec<Vec<f64>> = Vec::with_capacity(args.len());
    for a in args {
        match collect_arg_values(std::slice::from_ref(a), ctx, false) {
            Ok(vals) => {
                let mut arr = Vec::with_capacity(vals.len());
                for v in vals {
                    match v {
                        Val::Num(n) => arr.push(n),
                        Val::Bool(b) => arr.push(if b { 1.0 } else { 0.0 }),
                        Val::Error(e) => return Val::Error(e),
                        _ => arr.push(0.0),
                    }
                }
                arrays.push(arr);
            }
            Err(e) => return Val::Error(e),
        }
    }
    let len = arrays[0].len();
    if arrays.iter().any(|a| a.len() != len) {
        return Val::Error("#VALUE!".to_string());
    }
    let mut sum = 0.0;
    for i in 0..len {
        let mut prod = 1.0;
        for a in &arrays {
            prod *= a[i];
        }
        sum += prod;
    }
    Val::Num(sum)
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
    let (Ok(a), Ok(b)) = (
        eval_expr(&args[0], ctx).as_num(),
        eval_expr(&args[1], ctx).as_num(),
    ) else {
        return Val::Error("#VALUE!".to_string());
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

/// Excel ölçüt eşleştirici (`">100"`, `"<=50"`, `"<>Ankara"`, `"İstanbul*"`, `"2025"`).
fn matches_criteria(val: &Val, criteria: &Val) -> bool {
    match criteria {
        Val::Num(cn) => match val {
            Val::Num(vn) => (vn - cn).abs() < 1e-12,
            _ => false,
        },
        Val::Bool(cb) => matches!(val, Val::Bool(vb) if vb == cb),
        Val::Empty => matches!(val, Val::Empty),
        Val::Error(ce) => matches!(val, Val::Error(ve) if ve == ce),
        Val::Array(_) => matches_criteria(val, criteria.scalar_top_left()),
        Val::Text(s) => {
            if matches!(val, Val::Error(_)) {
                return false;
            }
            let t = s.trim();
            if let Some(rest) = t.strip_prefix(">=") {
                if let Ok(cn) = rest.trim().replace(',', ".").parse::<f64>() {
                    return matches!(val, Val::Num(vn) if *vn >= cn);
                }
                if let Val::Text(vt) = val {
                    return lower_tr_str(vt) >= lower_tr_str(rest.trim());
                }
                return false;
            } else if let Some(rest) = t.strip_prefix("<=") {
                if let Ok(cn) = rest.trim().replace(',', ".").parse::<f64>() {
                    return matches!(val, Val::Num(vn) if *vn <= cn);
                }
                if let Val::Text(vt) = val {
                    return lower_tr_str(vt) <= lower_tr_str(rest.trim());
                }
                return false;
            } else if let Some(rest) = t.strip_prefix("<>") {
                if rest.is_empty() {
                    return !matches!(val, Val::Empty);
                }
                return !matches_criteria(val, &Val::Text(rest.to_string()));
            } else if let Some(rest) = t.strip_prefix('>') {
                if let Ok(cn) = rest.trim().replace(',', ".").parse::<f64>() {
                    return matches!(val, Val::Num(vn) if *vn > cn);
                }
                if let Val::Text(vt) = val {
                    return lower_tr_str(vt) > lower_tr_str(rest.trim());
                }
                return false;
            } else if let Some(rest) = t.strip_prefix('<') {
                if let Ok(cn) = rest.trim().replace(',', ".").parse::<f64>() {
                    return matches!(val, Val::Num(vn) if *vn < cn);
                }
                if let Val::Text(vt) = val {
                    return lower_tr_str(vt) < lower_tr_str(rest.trim());
                }
                return false;
            } else if let Some(rest) = t.strip_prefix('=') {
                if rest.is_empty() {
                    return matches!(val, Val::Empty);
                }
                return matches_criteria(val, &Val::Text(rest.to_string()));
            }
            if t.is_empty() {
                return matches!(val, Val::Empty) || matches!(val, Val::Text(vt) if vt.is_empty());
            }
            if let Ok(cn) = t.replace(',', ".").parse::<f64>() {
                if let Val::Num(vn) = val {
                    return (vn - cn).abs() < 1e-12;
                }
            }
            if t.eq_ignore_ascii_case("TRUE") || lower_tr_str(t) == "doğru" {
                if let Val::Bool(b) = val {
                    return *b;
                }
            } else if t.eq_ignore_ascii_case("FALSE") || lower_tr_str(t) == "yanlış" {
                if let Val::Bool(b) = val {
                    return !*b;
                }
            }
            if t.contains('*') || t.contains('?') {
                return match val {
                    Val::Text(vt) => wildcard_match(&lower_tr_str(t), &lower_tr_str(vt)),
                    _ => false,
                };
            }
            match val {
                Val::Text(vt) => lower_tr_str(vt) == lower_tr_str(t),
                _ => false,
            }
        }
    }
}

fn wildcard_match(pat: &str, text: &str) -> bool {
    if !pat.contains('*') && !pat.contains('?') {
        return pat == text;
    }
    let p: Vec<char> = pat.chars().collect();
    let t: Vec<char> = text.chars().collect();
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

fn eval_countif(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 2 {
        return Val::Error("#VALUE!".to_string());
    }
    let crit = eval_expr(&args[1], ctx);
    match collect_arg_values(&args[0..1], ctx, false) {
        Ok(vals) => Val::Num(vals.iter().filter(|v| matches_criteria(v, &crit)).count() as f64),
        Err(e) => Val::Error(e),
    }
}

fn eval_countifs(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 2 || args.len() % 2 != 0 {
        return Val::Error("#VALUE!".to_string());
    }
    let mut pairs = Vec::new();
    for ch in args.chunks_exact(2) {
        let vals = match collect_arg_values(&ch[0..1], ctx, false) {
            Ok(v) => v,
            Err(e) => return Val::Error(e),
        };
        let crit = eval_expr(&ch[1], ctx);
        pairs.push((vals, crit));
    }
    let n = pairs[0].0.len();
    if pairs.iter().any(|(v, _)| v.len() != n) {
        return Val::Error("#VALUE!".to_string());
    }
    let count = (0..n)
        .filter(|&i| pairs.iter().all(|(v, c)| matches_criteria(&v[i], c)))
        .count();
    Val::Num(count as f64)
}

fn eval_sum_or_avg_if(args: &[Expr], ctx: &EvalCtx<'_>, is_avg: bool) -> Val {
    if args.len() < 2 {
        return Val::Error("#VALUE!".to_string());
    }
    let check_vals = match collect_arg_values(&args[0..1], ctx, false) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let crit = eval_expr(&args[1], ctx);
    let target_vals = if args.len() >= 3 {
        match collect_arg_values(&args[2..3], ctx, false) {
            Ok(v) => v,
            Err(e) => return Val::Error(e),
        }
    } else {
        check_vals.clone()
    };

    let n = check_vals.len().min(target_vals.len());
    let mut sum = 0.0;
    let mut cnt = 0usize;
    for i in 0..n {
        if matches_criteria(&check_vals[i], &crit) {
            match &target_vals[i] {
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
    let sum_vals = match collect_arg_values(&args[0..1], ctx, false) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let mut pairs = Vec::new();
    for ch in args[1..].chunks_exact(2) {
        let vals = match collect_arg_values(&ch[0..1], ctx, false) {
            Ok(v) => v,
            Err(e) => return Val::Error(e),
        };
        let crit = eval_expr(&ch[1], ctx);
        pairs.push((vals, crit));
    }
    let n = sum_vals.len();
    if pairs.iter().any(|(v, _)| v.len() != n) {
        return Val::Error("#VALUE!".to_string());
    }
    let mut sum = 0.0;
    for i in 0..n {
        if pairs.iter().all(|(v, c)| matches_criteria(&v[i], c)) {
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

    let mut best_approx: Option<usize> = None;
    for r in r0..=r1 {
        let cand = Val::from_cell_value(sheet.get_cell(r, c0, &ctx.wb.string_pool));
        // Boş hücreler (özellikle aralık sonundaki boş satırlar) asla 0 olarak eşleşmemeli!
        if matches!(cand, Val::Empty) {
            continue;
        }
        if approx {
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
        } else if same_lookup_type(&cand, &needle)
            && compare_vals(&cand, &needle) == std::cmp::Ordering::Equal
        {
            return Val::from_cell_value(sheet.get_cell(r, target_col, &ctx.wb.string_pool));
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

    let match_mode = args
        .get(4)
        .and_then(|e| {
            let v = eval_expr(e, ctx);
            if matches!(v, Val::Empty) || matches!(&v, Val::Text(s) if s.is_empty()) {
                None
            } else {
                v.as_num().ok()
            }
        })
        .unwrap_or(0.0) as i32;
    let search_mode = args
        .get(5)
        .and_then(|e| {
            let v = eval_expr(e, ctx);
            if matches!(v, Val::Empty) || matches!(&v, Val::Text(s) if s.is_empty()) {
                None
            } else {
                v.as_num().ok()
            }
        })
        .unwrap_or(1.0) as i32;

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
    let by_col = args
        .get(1)
        .and_then(|e| {
            let v = eval_expr(e, ctx);
            if matches!(v, Val::Empty) || matches!(&v, Val::Text(s) if s.is_empty()) {
                None
            } else {
                v.as_bool().ok()
            }
        })
        .unwrap_or(false);
    let exactly_once = args
        .get(2)
        .and_then(|e| {
            let v = eval_expr(e, ctx);
            if matches!(v, Val::Empty) || matches!(&v, Val::Text(s) if s.is_empty()) {
                None
            } else {
                v.as_bool().ok()
            }
        })
        .unwrap_or(false);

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
    let sort_index = args
        .get(1)
        .and_then(|e| {
            let v = eval_expr(e, ctx);
            if matches!(v, Val::Empty) || matches!(&v, Val::Text(s) if s.is_empty()) {
                None
            } else {
                v.as_num().ok()
            }
        })
        .unwrap_or(1.0)
        .trunc() as isize;
    let sort_order = args
        .get(2)
        .and_then(|e| {
            let v = eval_expr(e, ctx);
            if matches!(v, Val::Empty) || matches!(&v, Val::Text(s) if s.is_empty()) {
                None
            } else {
                v.as_num().ok()
            }
        })
        .unwrap_or(1.0)
        .trunc() as i32;
    let by_col = args
        .get(3)
        .and_then(|e| {
            let v = eval_expr(e, ctx);
            if matches!(v, Val::Empty) || matches!(&v, Val::Text(s) if s.is_empty()) {
                None
            } else {
                v.as_bool().ok()
            }
        })
        .unwrap_or(false);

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
    let Ok((s_idx, r0, r1, c0, c1)) = read_range_bounds(rr, ctx) else {
        return Val::Error("#REF!".to_string());
    };
    let Ok(row_num) = eval_expr(&args[1], ctx).as_num() else {
        return Val::Error("#VALUE!".to_string());
    };
    let col_num = args
        .get(2)
        .and_then(|e| eval_expr(e, ctx).as_num().ok())
        .unwrap_or(1.0);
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
    let Ok(vals) = collect_arg_values(&args[1..2], ctx, false) else {
        return Val::Error("#REF!".to_string());
    };
    let match_type = args
        .get(2)
        .and_then(|e| eval_expr(e, ctx).as_num().ok())
        .unwrap_or(1.0) as i32;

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

fn eval_textjoin(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 3 {
        return Val::Error("#VALUE!".to_string());
    }
    let Ok(delim) = eval_expr(&args[0], ctx).as_text() else {
        return Val::Error("#VALUE!".to_string());
    };
    let Ok(ignore_empty) = eval_expr(&args[1], ctx).as_bool() else {
        return Val::Error("#VALUE!".to_string());
    };
    let Ok(vals) = collect_arg_values(&args[2..], ctx, false) else {
        return Val::Error("#VALUE!".to_string());
    };
    let mut parts = Vec::new();
    for v in vals {
        match v.as_text() {
            Ok(t) => {
                if !ignore_empty || !t.is_empty() {
                    parts.push(t);
                }
            }
            Err(e) => return Val::Error(e),
        }
    }
    Val::Text(parts.join(&delim))
}

fn eval_left_right(args: &[Expr], ctx: &EvalCtx<'_>, is_left: bool) -> Val {
    if args.is_empty() {
        return Val::Error("#VALUE!".to_string());
    }
    let Ok(s) = eval_expr(&args[0], ctx).as_text() else {
        return Val::Error("#VALUE!".to_string());
    };
    let n = args
        .get(1)
        .and_then(|e| eval_expr(e, ctx).as_num().ok())
        .unwrap_or(1.0);
    if n < 0.0 {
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
    let Ok(s) = eval_expr(&args[0], ctx).as_text() else {
        return Val::Error("#VALUE!".to_string());
    };
    let (Ok(start), Ok(len)) = (
        eval_expr(&args[1], ctx).as_num(),
        eval_expr(&args[2], ctx).as_num(),
    ) else {
        return Val::Error("#VALUE!".to_string());
    };
    if start < 1.0 || len < 0.0 {
        return Val::Error("#VALUE!".to_string());
    }
    let res: String = s
        .chars()
        .skip((start.floor() as usize) - 1)
        .take(len.floor() as usize)
        .collect();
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
    let (Ok(text), Ok(old), Ok(new)) = (
        eval_expr(&args[0], ctx).as_text(),
        eval_expr(&args[1], ctx).as_text(),
        eval_expr(&args[2], ctx).as_text(),
    ) else {
        return Val::Error("#VALUE!".to_string());
    };
    if old.is_empty() {
        return Val::Text(text);
    }
    if let Some(inst_expr) = args.get(3) {
        let Ok(inst_f) = eval_expr(inst_expr, ctx).as_num() else {
            return Val::Error("#VALUE!".to_string());
        };
        let inst = inst_f.floor() as usize;
        if inst == 0 {
            return Val::Error("#VALUE!".to_string());
        }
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
    let (Ok(needle), Ok(hay)) = (
        eval_expr(&args[0], ctx).as_text(),
        eval_expr(&args[1], ctx).as_text(),
    ) else {
        return Val::Error("#VALUE!".to_string());
    };
    let start_1 = args
        .get(2)
        .and_then(|e| eval_expr(e, ctx).as_num().ok())
        .unwrap_or(1.0);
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
    let epoch = NaiveDate::from_ymd_opt(1899, 12, 30)?;
    epoch.checked_add_signed(chrono::Duration::days(serial.floor() as i64))
}

fn eval_date_part(args: &[Expr], ctx: &EvalCtx<'_>, part: u8) -> Val {
    let Some(a) = args.first() else {
        return Val::Error("#VALUE!".to_string());
    };
    let Ok(serial) = eval_expr(a, ctx).as_num() else {
        return Val::Error("#VALUE!".to_string());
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
            if matches!(v, Val::Empty) {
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
    let (Ok(cost), Ok(salvage), Ok(life)) = (
        eval_expr(&args[0], ctx).as_num(),
        eval_expr(&args[1], ctx).as_num(),
        eval_expr(&args[2], ctx).as_num(),
    ) else {
        return Val::Error("#VALUE!".to_string());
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
    let rows_off = eval_expr(&args[1], ctx).as_num()?.trunc() as isize;
    let cols_off = eval_expr(&args[2], ctx).as_num()?.trunc() as isize;
    let h = match args.get(3) {
        Some(e) => {
            let v = eval_expr(e, ctx);
            if matches!(v, Val::Empty) || matches!(&v, Val::Text(s) if s.is_empty()) {
                base_h as isize
            } else {
                v.as_num()?.trunc() as isize
            }
        }
        None => base_h as isize,
    };
    let w = match args.get(4) {
        Some(e) => {
            let v = eval_expr(e, ctx);
            if matches!(v, Val::Empty) || matches!(&v, Val::Text(s) if s.is_empty()) {
                base_w as isize
            } else {
                v.as_num()?.trunc() as isize
            }
        }
        None => base_w as isize,
    };
    let nr0 = r0 as isize + rows_off;
    let nc0 = c0 as isize + cols_off;
    if nr0 < 0 || nc0 < 0 || h <= 0 || w <= 0 {
        return Err("#REF!".to_string());
    }
    Ok((s_idx, nr0 as usize, nc0 as usize, h as usize, w as usize))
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
    let (Ok(rate), Ok(nper), Ok(pv)) = (
        eval_expr(&args[0], ctx).as_num(),
        eval_expr(&args[1], ctx).as_num(),
        eval_expr(&args[2], ctx).as_num(),
    ) else {
        return Val::Error("#VALUE!".to_string());
    };
    let fv = args.get(3).and_then(|e| eval_expr(e, ctx).as_num().ok()).unwrap_or(0.0);
    let typ = args.get(4).and_then(|e| eval_expr(e, ctx).as_num().ok()).unwrap_or(0.0);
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
    let (Ok(rate), Ok(nper), Ok(pmt)) = (
        eval_expr(&args[0], ctx).as_num(),
        eval_expr(&args[1], ctx).as_num(),
        eval_expr(&args[2], ctx).as_num(),
    ) else {
        return Val::Error("#VALUE!".to_string());
    };
    let pv = args.get(3).and_then(|e| eval_expr(e, ctx).as_num().ok()).unwrap_or(0.0);
    let typ = args.get(4).and_then(|e| eval_expr(e, ctx).as_num().ok()).unwrap_or(0.0);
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
    let (Ok(rate), Ok(nper), Ok(pmt)) = (
        eval_expr(&args[0], ctx).as_num(),
        eval_expr(&args[1], ctx).as_num(),
        eval_expr(&args[2], ctx).as_num(),
    ) else {
        return Val::Error("#VALUE!".to_string());
    };
    let fv = args.get(3).and_then(|e| eval_expr(e, ctx).as_num().ok()).unwrap_or(0.0);
    let typ = args.get(4).and_then(|e| eval_expr(e, ctx).as_num().ok()).unwrap_or(0.0);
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
    let Ok(rate) = eval_expr(&args[0], ctx).as_num() else {
        return Val::Error("#VALUE!".to_string());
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
    let (Ok(rate), Ok(pmt), Ok(pv)) = (
        eval_expr(&args[0], ctx).as_num(),
        eval_expr(&args[1], ctx).as_num(),
        eval_expr(&args[2], ctx).as_num(),
    ) else {
        return Val::Error("#VALUE!".to_string());
    };
    let fv = args.get(3).and_then(|e| eval_expr(e, ctx).as_num().ok()).unwrap_or(0.0);
    let typ = args.get(4).and_then(|e| eval_expr(e, ctx).as_num().ok()).unwrap_or(0.0);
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
    let Ok(mut nums) = collect_numbers(&args[0..1], ctx, false) else {
        return Val::Error("#VALUE!".to_string());
    };
    let Ok(kf) = eval_expr(&args[1], ctx).as_num() else {
        return Val::Error("#VALUE!".to_string());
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
    let Ok(target) = eval_expr(&args[0], ctx).as_num() else {
        return Val::Error("#VALUE!".to_string());
    };
    let Ok(nums) = collect_numbers(&args[1..2], ctx, false) else {
        return Val::Error("#VALUE!".to_string());
    };
    let ascending = args
        .get(2)
        .and_then(|e| eval_expr(e, ctx).as_num().ok())
        .unwrap_or(0.0)
        != 0.0;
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
    let Ok(nums) = collect_numbers(args, ctx, false) else {
        return Val::Error("#VALUE!".to_string());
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
    let Ok(mut nums) = collect_numbers(&args[0..1], ctx, false) else {
        return Val::Error("#VALUE!".to_string());
    };
    let Ok(k) = eval_expr(&args[1], ctx).as_num() else {
        return Val::Error("#VALUE!".to_string());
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
    let target_vals = match collect_arg_values(&args[0..1], ctx, false) {
        Ok(v) => v,
        Err(e) => return Val::Error(e),
    };
    let pair_count = (args.len() - 1) / 2;
    let mut crit_ranges = Vec::with_capacity(pair_count);
    let mut crits = Vec::with_capacity(pair_count);
    for p in 0..pair_count {
        let cr = match collect_arg_values(&args[1 + p * 2..2 + p * 2], ctx, false) {
            Ok(v) => v,
            Err(e) => return Val::Error(e),
        };
        if cr.len() != target_vals.len() {
            return Val::Error("#VALUE!".to_string());
        }
        crit_ranges.push(cr);
        crits.push(eval_expr(&args[2 + p * 2], ctx));
    }

    let mut matched = Vec::new();
    for (i, tv) in target_vals.iter().enumerate() {
        let ok = (0..pair_count).all(|p| matches_criteria(&crit_ranges[p][i], &crits[p]));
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
    let Ok(serial) = eval_expr(a0, ctx).as_num() else {
        return Val::Error("#VALUE!".to_string());
    };
    let ret_type = args
        .get(1)
        .and_then(|e| eval_expr(e, ctx).as_num().ok())
        .unwrap_or(1.0) as i32;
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

fn eval_text_format(args: &[Expr], ctx: &EvalCtx<'_>) -> Val {
    if args.len() < 2 {
        return Val::Error("#VALUE!".to_string());
    }
    let v = eval_expr(&args[0], ctx);
    let Ok(pat) = eval_expr(&args[1], ctx).as_text() else {
        return Val::Error("#VALUE!".to_string());
    };
    match v {
        Val::Num(n) => Val::Text(anvilgrid_core::format_with_excel_pattern(n, &pat)),
        Val::Text(s) => Val::Text(s),
        Val::Empty => Val::Text(anvilgrid_core::format_with_excel_pattern(0.0, &pat)),
        Val::Error(e) => Val::Error(e),
        Val::Bool(b) => Val::Text(if b { "TRUE" } else { "FALSE" }.to_string()),
        Val::Array(_) => {
            let s = v.scalar_top_left().clone();
            match s {
                Val::Num(n) => Val::Text(anvilgrid_core::format_with_excel_pattern(n, &pat)),
                Val::Text(t) => Val::Text(t),
                Val::Empty => Val::Text(anvilgrid_core::format_with_excel_pattern(0.0, &pat)),
                Val::Error(e) => Val::Error(e),
                Val::Bool(b) => Val::Text(if b { "TRUE" } else { "FALSE" }.to_string()),
                Val::Array(_) => Val::Error("#VALUE!".to_string()),
            }
        }
    }
}
