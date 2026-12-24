//! Formül Denetleme (`Etkileyenleri İzle`, `Bağımlıları İzle`, `Hata Denetimi`)
//! ve `Durum Çözümlemesi → Hedef Ara (Goal Seek)` sayısal çözücüsü.

use anvilgrid_core::{col_index_to_letters, CellValue, CondFormatKind, CondFormatRule, Workbook};

use crate::engine::FormulaEngine;
use crate::eval::{eval_expr, EvalCtx, Val};
use crate::locale::{display_func_name, format_formula_for_display, normalize_to_canonical_en};
use crate::parser::{
    collect_dependencies_with_wb, parse_formula, BinaryOp, Expr, FormulaDeps, UnaryOp,
};
use crate::shift::shift_formula_references;

/// G13: Çapraz sayfa dahil ayrıntılı etkileyen başvuru bilgisi (tıklanabilir kaynak aralığıyla).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrecedentDetail {
    pub sheet_idx: usize,
    pub sheet_name: String,
    pub r0: usize,
    pub c0: usize,
    pub r1: usize,
    pub c1: usize,
    pub is_cross_sheet: bool,
}

impl PrecedentDetail {
    pub fn display_ref(&self) -> String {
        let range = if self.r0 == self.r1 && self.c0 == self.c1 {
            format!("{}{}", col_index_to_letters(self.c0), self.r0 + 1)
        } else {
            format!(
                "{}{}:{}{}",
                col_index_to_letters(self.c0),
                self.r0 + 1,
                col_index_to_letters(self.c1),
                self.r1 + 1
            )
        };
        if self.is_cross_sheet {
            format!("{}!{}", self.sheet_name, range)
        } else {
            range
        }
    }
}

/// G13: Bir formül hücresinin aynı sayfa VE çapraz sayfa etkileyenlerini (tanımlı adlar dahil) döndürür.
pub fn trace_precedents_detailed(
    wb: &Workbook,
    sheet_idx: usize,
    row: usize,
    col: usize,
) -> Vec<PrecedentDetail> {
    let Some(formula) = wb
        .sheets
        .get(sheet_idx)
        .and_then(|s| s.formulas.get(&(row as u32, col as u32)))
    else {
        return Vec::new();
    };
    let Ok(expr) = parse_formula(formula) else {
        return Vec::new();
    };
    let mut deps = FormulaDeps::default();
    collect_dependencies_with_wb(&expr, wb, &mut deps);

    let mut out = Vec::new();
    for cr in deps.cells {
        let Some(s_idx) = resolve_sheet_opt(wb, cr.sheet.as_deref(), sheet_idx) else {
            continue;
        };
        let detail = PrecedentDetail {
            sheet_idx: s_idx,
            sheet_name: wb.sheets[s_idx].name.clone(),
            r0: cr.row,
            c0: cr.col,
            r1: cr.row,
            c1: cr.col,
            is_cross_sheet: s_idx != sheet_idx,
        };
        if !out.contains(&detail) {
            out.push(detail);
        }
    }
    for rr in deps.ranges {
        let Some((s0, s1)) =
            resolve_sheet_span_opt(wb, rr.sheet.as_deref(), rr.sheet_end.as_deref(), sheet_idx)
        else {
            continue;
        };
        for s_idx in s0..=s1 {
            let max_r = wb.sheets[s_idx].row_count.saturating_sub(1);
            let max_c = wb.sheets[s_idx].col_count().saturating_sub(1);
            let r1 = if rr.r1 == usize::MAX { max_r } else { rr.r1 };
            let c1 = if rr.c1 == usize::MAX { max_c } else { rr.c1 };
            let detail = PrecedentDetail {
                sheet_idx: s_idx,
                sheet_name: wb.sheets[s_idx].name.clone(),
                r0: rr.r0,
                c0: rr.c0,
                r1,
                c1,
                is_cross_sheet: s_idx != sheet_idx,
            };
            if !out.contains(&detail) {
                out.push(detail);
            }
        }
    }
    out
}

/// Bir formül hücresinin etkileyenlerini (Precedents) döndürür: `(sheet_idx, row, col)`.
pub fn trace_precedents(
    wb: &Workbook,
    sheet_idx: usize,
    row: usize,
    col: usize,
) -> Vec<(usize, usize, usize)> {
    let mut out = Vec::new();
    for d in trace_precedents_detailed(wb, sheet_idx, row, col) {
        let item = (d.sheet_idx, d.r0, d.c0);
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

/// Bir hücreye bağımlı olan tüm formül hücrelerini (Dependents) döndürür: `(sheet_idx, row, col)`.
pub fn trace_dependents(
    wb: &Workbook,
    target_sheet: usize,
    target_row: usize,
    target_col: usize,
) -> Vec<(usize, usize, usize)> {
    let mut out = Vec::new();
    for (s_idx, sheet) in wb.sheets.iter().enumerate() {
        for (&(r, c), formula) in &sheet.formulas {
            let Ok(expr) = parse_formula(formula) else {
                continue;
            };
            let mut deps = FormulaDeps::default();
            collect_dependencies_with_wb(&expr, wb, &mut deps);

            let hits_cell = deps.cells.iter().any(|cr| {
                resolve_sheet_opt(wb, cr.sheet.as_deref(), s_idx) == Some(target_sheet)
                    && cr.row == target_row
                    && cr.col == target_col
            });
            let hits_range = deps.ranges.iter().any(|rr| {
                if let Some((s0, s1)) = resolve_sheet_span_opt(
                    wb,
                    rr.sheet.as_deref(),
                    rr.sheet_end.as_deref(),
                    s_idx,
                ) {
                    target_sheet >= s0
                        && target_sheet <= s1
                        && target_row >= rr.r0
                        && target_row <= rr.r1
                        && target_col >= rr.c0
                        && target_col <= rr.c1
                } else {
                    false
                }
            });
            if hits_cell || hits_range {
                out.push((s_idx, r as usize, c as usize));
            }
        }
    }
    out.sort_unstable();
    out
}

/// Sayfadaki tüm Excel formül/hücre hatalarını (`#DIV/0!`, `#REF!`, `#NAME?`, `#VALUE!`, `#N/A`, `#NUM!`, `#CYCLE!`) tarar.
pub fn audit_sheet_errors(wb: &Workbook, sheet_idx: usize) -> Vec<(usize, usize, String)> {
    let Some(sheet) = wb.sheets.get(sheet_idx) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut buf = String::with_capacity(32);
    for c in 0..sheet.col_count() {
        for r in 0..sheet.row_count {
            if sheet.columns[c].is_cell_empty(r) {
                continue;
            }
            sheet.format_cell_into(r, c, &wb.string_pool, &wb.style_table, &mut buf);
            if matches!(
                buf.as_str(),
                "#DIV/0!" | "#VALUE!" | "#REF!" | "#NAME?" | "#N/A" | "#NUM!" | "#CYCLE!" | "#ERROR!"
            ) {
                out.push((r, c, buf.clone()));
            }
        }
    }
    out.sort_by_key(|&(r, c, _)| (r, c));
    out
}

/// MS Excel `Durum Çözümlemesi → Hedef Ara (Goal Seek)`:
/// `(change_r, change_c)` giriş hücresini değiştirerek `(target_r, target_c)` formül hücresini
/// `goal_value` hedefine yakınsatır (Sekant / Newton-Raphson çözücü).
pub fn goal_seek(
    wb: &mut Workbook,
    sheet_idx: usize,
    target_r: usize,
    target_c: usize,
    goal_value: f64,
    change_r: usize,
    change_c: usize,
) -> Result<(f64, usize), String> {
    if sheet_idx >= wb.sheets.len() {
        return Err("Geçersiz sayfa".to_string());
    }
    if !wb.sheets[sheet_idx]
        .formulas
        .contains_key(&(target_r as u32, target_c as u32))
    {
        return Err("Hedef hücre canlı bir formül içermelidir".to_string());
    }
    if wb.sheets[sheet_idx]
        .formulas
        .contains_key(&(change_r as u32, change_c as u32))
    {
        return Err("Değiştirilecek hücre bir formül değil, ham sayısal değer olmalıdır".to_string());
    }

    let orig_val = wb.sheets[sheet_idx].get_cell(change_r, change_c, &wb.string_pool);
    let mut x0 = match &orig_val {
        CellValue::Int(i) => *i as f64,
        CellValue::Float(f) | CellValue::Date(f) => *f,
        _ => 1.0,
    };

    let eval_err = |wb: &mut Workbook, x: f64| -> Result<f64, String> {
        wb.sheets[sheet_idx].set_cell_raw(change_r, change_c, CellValue::Float(x), &mut wb.string_pool);
        FormulaEngine::recalculate_all(wb);
        match wb.sheets[sheet_idx].get_cell(target_r, target_c, &wb.string_pool) {
            CellValue::Int(i) => Ok(i as f64 - goal_value),
            CellValue::Float(f) | CellValue::Date(f) if f.is_finite() => Ok(f - goal_value),
            CellValue::Error(e) => Err(format!("Hedef formül hata verdi: {}", e)),
            _ => Err("Hedef formül sayısal bir sonuç üretmedi".to_string()),
        }
    };

    let restore = |wb: &mut Workbook, orig: CellValue| {
        wb.sheets[sheet_idx].set_cell_raw(change_r, change_c, orig, &mut wb.string_pool);
        FormulaEngine::recalculate_all(wb);
    };

    let mut f0 = match eval_err(wb, x0) {
        Ok(v) => v,
        Err(e) => {
            restore(wb, orig_val);
            return Err(e);
        }
    };
    if f0.abs() < 1e-6 {
        return Ok((x0, 0));
    }

    let mut x1 = if x0.abs() > 1e-3 { x0 * 1.05 } else { x0 + 1.0 };
    let mut f1 = match eval_err(wb, x1) {
        Ok(v) => v,
        Err(e) => {
            restore(wb, orig_val);
            return Err(e);
        }
    };

    for iter in 1..=80 {
        if f1.abs() < 1e-6 {
            // Tam sayıya çok yakınsa temizle
            let final_x = if (x1 - x1.round()).abs() < 1e-7 {
                x1.round()
            } else {
                x1
            };
            wb.sheets[sheet_idx].set_cell_raw(
                change_r,
                change_c,
                CellValue::Float(final_x),
                &mut wb.string_pool,
            );
            FormulaEngine::recalculate_all(wb);
            wb.dirty = true;
            return Ok((final_x, iter));
        }

        let df = f1 - f0;
        let step = if df.abs() < 1e-14 {
            // Türev sıfıra yakınsa küçük bir dürtme uygula
            (x1 - x0).signum() * 0.5
        } else {
            let raw_step = -f1 * (x1 - x0) / df;
            let max_step = (x1.abs() * 10.0).max(1e6);
            raw_step.clamp(-max_step, max_step)
        };
        let x2 = x1 + step;
        if !x2.is_finite() {
            break;
        }
        let f2 = match eval_err(wb, x2) {
            Ok(v) => v,
            Err(e) => {
                restore(wb, orig_val);
                return Err(e);
            }
        };
        x0 = x1;
        f0 = f1;
        x1 = x2;
        f1 = f2;
    }

    // Yakınsamazsa eski değeri geri yükle
    restore(wb, orig_val);
    Err("Hedef Ara yakınsamadı — başlangıç değerini veya formülü kontrol edin".to_string())
}

fn eq_sheet_name_tr_audit(a: &str, b: &str) -> bool {
    if a.eq_ignore_ascii_case(b) {
        return true;
    }
    let norm = |s: &str| -> String {
        s.chars()
            .flat_map(|c| match c {
                'İ' => 'i'.to_lowercase(),
                'I' => 'ı'.to_lowercase(),
                _ => c.to_lowercase(),
            })
            .collect()
    };
    norm(a) == norm(b)
}

fn resolve_sheet_opt(wb: &Workbook, name: Option<&str>, fallback: usize) -> Option<usize> {
    match name {
        None => Some(fallback),
        Some(n) => wb.sheets.iter().position(|s| eq_sheet_name_tr_audit(&s.name, n)),
    }
}

fn resolve_sheet(wb: &Workbook, name: Option<&str>, fallback: usize) -> usize {
    resolve_sheet_opt(wb, name, fallback).unwrap_or(fallback)
}

fn resolve_sheet_span_opt(
    wb: &Workbook,
    start: Option<&str>,
    end: Option<&str>,
    fallback: usize,
) -> Option<(usize, usize)> {
    let s0 = resolve_sheet_opt(wb, start, fallback)?;
    if let Some(en) = end {
        let s1 = resolve_sheet_opt(wb, Some(en), s0)?;
        Some((s0.min(s1), s0.max(s1)))
    } else {
        Some((s0, s0))
    }
}

// ======================= FORMÜL DEĞERLENDİRME (ADIM ADIM) =======================

/// Formül değerlendirme penceresinde gösterilen tekil hücre veya aralık başvurusu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormulaRefItem {
    pub ref_label: String,
    pub value_display: String,
}

/// Bir formülün adım adım değerlendirme izi (`Formüller → Formülü Değerlendir`).
#[derive(Clone, Debug)]
pub struct FormulaEvalTrace {
    pub original_formula: String,
    pub refs: Vec<FormulaRefItem>,
    pub steps: Vec<String>,
    pub final_result: String,
}

/// Aktif hücredeki formülün tüm başvurularını, alt ifade değerlendirme adımlarını ve nihai sonucunu üretir.
pub fn build_formula_eval_trace(
    wb: &Workbook,
    sheet_idx: usize,
    row: usize,
    col: usize,
    turkish: bool,
) -> FormulaEvalTrace {
    let Some(sheet) = wb.sheets.get(sheet_idx) else {
        return FormulaEvalTrace {
            original_formula: String::new(),
            refs: Vec::new(),
            steps: vec!["(Geçersiz sayfa)".to_string()],
            final_result: String::new(),
        };
    };

    let mut cur_val_buf = String::new();
    sheet.format_cell_into(row, col, &wb.string_pool, &wb.style_table, &mut cur_val_buf);

    let Some(raw_formula) = sheet.formulas.get(&(row as u32, col as u32)) else {
        let disp = if cur_val_buf.is_empty() {
            "(Boş hücre)".to_string()
        } else {
            cur_val_buf.clone()
        };
        return FormulaEvalTrace {
            original_formula: disp.clone(),
            refs: Vec::new(),
            steps: vec![disp.clone()],
            final_result: disp,
        };
    };

    let display_orig = format_formula_for_display(raw_formula, turkish);
    let canonical = normalize_to_canonical_en(raw_formula);
    let Ok(mut expr) = parse_formula(&canonical) else {
        return FormulaEvalTrace {
            original_formula: display_orig.clone(),
            refs: Vec::new(),
            steps: vec![display_orig, "#ERROR!".to_string()],
            final_result: "#ERROR!".to_string(),
        };
    };

    let mut deps = FormulaDeps::default();
    collect_dependencies_with_wb(&expr, wb, &mut deps);

    let mut refs: Vec<FormulaRefItem> = Vec::new();
    let mut seen_labels: Vec<String> = Vec::new();
    let mut cell_buf = String::with_capacity(64);

    for cr in &deps.cells {
        let label = match &cr.sheet {
            Some(sn) => format!("{}!{}{}", sn, col_index_to_letters(cr.col), cr.row + 1),
            None => format!("{}{}", col_index_to_letters(cr.col), cr.row + 1),
        };
        if seen_labels.contains(&label) {
            continue;
        }
        seen_labels.push(label.clone());
        let s_i = resolve_sheet(wb, cr.sheet.as_deref(), sheet_idx);
        cell_buf.clear();
        if let Some(sh) = wb.sheets.get(s_i) {
            sh.format_cell_into(cr.row, cr.col, &wb.string_pool, &wb.style_table, &mut cell_buf);
        }
        let val_disp = if cell_buf.is_empty() {
            "(Boş)".to_string()
        } else {
            cell_buf.clone()
        };
        refs.push(FormulaRefItem {
            ref_label: label,
            value_display: val_disp,
        });
    }

    for rr in &deps.ranges {
        let label = match (&rr.sheet, &rr.sheet_end) {
            (Some(s0), Some(s1)) if rr.r0 == rr.r1 && rr.c0 == rr.c1 => format!(
                "{}:{}!{}{}",
                s0,
                s1,
                col_index_to_letters(rr.c0),
                rr.r0 + 1
            ),
            (Some(s0), Some(s1)) => format!(
                "{}:{}!{}{}:{}{}",
                s0,
                s1,
                col_index_to_letters(rr.c0),
                rr.r0 + 1,
                col_index_to_letters(rr.c1),
                rr.r1 + 1
            ),
            (Some(sn), None) => format!(
                "{}!{}{}:{}{}",
                sn,
                col_index_to_letters(rr.c0),
                rr.r0 + 1,
                col_index_to_letters(rr.c1),
                rr.r1 + 1
            ),
            _ => format!(
                "{}{}:{}{}",
                col_index_to_letters(rr.c0),
                rr.r0 + 1,
                col_index_to_letters(rr.c1),
                rr.r1 + 1
            ),
        };
        if seen_labels.contains(&label) {
            continue;
        }
        seen_labels.push(label.clone());
        let s_i = resolve_sheet(wb, rr.sheet.as_deref(), sheet_idx);
        let mut preview = Vec::new();
        let mut total_cells = 0usize;
        if let Some(sh) = wb.sheets.get(s_i) {
            let max_r = rr.r1.min(sh.row_count.saturating_sub(1));
            let max_c = rr.c1.min(sh.col_count().saturating_sub(1));
            if rr.r0 <= max_r && rr.c0 <= max_c {
                for r in rr.r0..=max_r {
                    for c in rr.c0..=max_c {
                        total_cells += 1;
                        if preview.len() < 6 {
                            sh.format_cell_into(r, c, &wb.string_pool, &wb.style_table, &mut cell_buf);
                            preview.push(if cell_buf.is_empty() {
                                "0".to_string()
                            } else {
                                cell_buf.clone()
                            });
                        }
                    }
                }
            }
        }
        let suffix = if total_cells > preview.len() {
            format!("; … ({} hücre)", total_cells)
        } else {
            String::new()
        };
        refs.push(FormulaRefItem {
            ref_label: label,
            value_display: format!("{{{preview_joined}{suffix}}}", preview_joined = preview.join("; ")),
        });
    }

    let ctx = EvalCtx {
        wb,
        sheet_idx,
        cur_row: row,
        cur_col: col,
    };

    let mut steps: Vec<String> = Vec::new();
    steps.push(format!("={}", format_expr(&expr, turkish)));

    // En içteki indirgenebilir alt ifadeyi adım adım değerlendir (en fazla 32 adım).
    for _ in 0..32 {
        if !reduce_one_step(&mut expr, &ctx) {
            break;
        }
        let next_s = if is_literal_expr(&expr) {
            format_expr(&expr, turkish)
        } else {
            format!("={}", format_expr(&expr, turkish))
        };
        if steps.last().map(|s| s.as_str()) != Some(next_s.as_str()) {
            steps.push(next_s);
        }
        if is_literal_expr(&expr) {
            break;
        }
    }

    let final_val = eval_expr(&expr, &ctx);
    let final_result = format_val_display(&final_val);
    if steps.last().map(|s| s.as_str()) != Some(final_result.as_str()) {
        steps.push(final_result.clone());
    }

    FormulaEvalTrace {
        original_formula: display_orig,
        refs,
        steps,
        final_result,
    }
}

fn is_literal_expr(e: &Expr) -> bool {
    matches!(
        e,
        Expr::Number(_) | Expr::String(_) | Expr::Bool(_) | Expr::Error(_)
    )
}

fn is_leaf_arg(e: &Expr) -> bool {
    is_literal_expr(e) || matches!(e, Expr::Range(_))
}

fn val_to_literal_expr(v: Val) -> Expr {
    match v.scalar_top_left() {
        Val::Empty => Expr::Number(0.0),
        Val::Num(n) => {
            if n.is_finite() {
                Expr::Number(*n)
            } else {
                Expr::Error("#NUM!".to_string())
            }
        }
        Val::Bool(b) => Expr::Bool(*b),
        Val::Text(s) => Expr::String(s.clone()),
        Val::Error(e) => Expr::Error(e.clone()),
        Val::Array(_) => Expr::Error("#VALUE!".to_string()),
    }
}

/// Soldan sağa en içteki tek bir alt ifadeyi gerçek değerine indirger.
fn reduce_one_step(expr: &mut Expr, ctx: &EvalCtx<'_>) -> bool {
    match expr {
        Expr::Number(_) | Expr::String(_) | Expr::Bool(_) | Expr::Error(_) | Expr::Range(_) => {
            false
        }
        Expr::Cell(_) | Expr::Name(_) => {
            let val = eval_expr(expr, ctx);
            *expr = val_to_literal_expr(val);
            true
        }
        Expr::Unary(_, inner) => {
            if reduce_one_step(inner, ctx) {
                return true;
            }
            let val = eval_expr(expr, ctx);
            *expr = val_to_literal_expr(val);
            true
        }
        Expr::Binary(_, left, right) => {
            if reduce_one_step(left, ctx) {
                return true;
            }
            if reduce_one_step(right, ctx) {
                return true;
            }
            let val = eval_expr(expr, ctx);
            *expr = val_to_literal_expr(val);
            true
        }
        Expr::Call { args, .. } => {
            for a in args.iter_mut() {
                if !is_leaf_arg(a) && reduce_one_step(a, ctx) {
                    return true;
                }
            }
            let val = eval_expr(expr, ctx);
            *expr = val_to_literal_expr(val);
            true
        }
    }
}

fn format_num_clean(n: f64) -> String {
    if n.fract().abs() < 1e-12 && n.abs() < 1e15 {
        format!("{}", n.round() as i64)
    } else {
        let s = format!("{:.6}", n);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn format_val_display(v: &Val) -> String {
    match v.scalar_top_left() {
        Val::Empty => "0".to_string(),
        Val::Num(n) => {
            if n.is_finite() {
                format_num_clean(*n)
            } else {
                "#NUM!".to_string()
            }
        }
        Val::Bool(b) => if *b { "DOĞRU" } else { "YANLIŞ" }.to_string(),
        Val::Text(s) => s.clone(),
        Val::Error(e) => e.clone(),
        Val::Array(_) => "#VALUE!".to_string(),
    }
}

fn format_expr(expr: &Expr, turkish: bool) -> String {
    let sep = if turkish { "; " } else { ", " };
    match expr {
        Expr::Number(n) => format_num_clean(*n),
        Expr::String(s) => format!("\"{}\"", s.replace('"', "\"\"")),
        Expr::Bool(b) => {
            if turkish {
                if *b { "DOĞRU" } else { "YANLIŞ" }
            } else if *b {
                "TRUE"
            } else {
                "FALSE"
            }
            .to_string()
        }
        Expr::Error(e) => e.clone(),
        Expr::Name(n) => n.clone(),
        Expr::Cell(c) => match &c.sheet {
            Some(sn) => format!("{}!{}{}", sn, col_index_to_letters(c.col), c.row + 1),
            None => format!("{}{}", col_index_to_letters(c.col), c.row + 1),
        },
        Expr::Range(r) => match &r.sheet {
            Some(sn) => format!(
                "{}!{}{}:{}{}",
                sn,
                col_index_to_letters(r.c0),
                r.r0 + 1,
                col_index_to_letters(r.c1),
                r.r1 + 1
            ),
            None => format!(
                "{}{}:{}{}",
                col_index_to_letters(r.c0),
                r.r0 + 1,
                col_index_to_letters(r.c1),
                r.r1 + 1
            ),
        },
        Expr::Unary(op, e) => match op {
            UnaryOp::Neg => format!("-{}", format_expr(e, turkish)),
            UnaryOp::Pos => format!("+{}", format_expr(e, turkish)),
            UnaryOp::Percent => format!("{}%", format_expr(e, turkish)),
        },
        Expr::Binary(op, l, r) => {
            let op_s = match op {
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::Pow => "^",
                BinaryOp::Concat => "&",
                BinaryOp::Eq => "=",
                BinaryOp::Neq => "<>",
                BinaryOp::Lt => "<",
                BinaryOp::Le => "<=",
                BinaryOp::Gt => ">",
                BinaryOp::Ge => ">=",
            };
            format!("({}{}{})", format_expr(l, turkish), op_s, format_expr(r, turkish))
        }
        Expr::Call { name, args } => {
            let fname = display_func_name(name, turkish);
            let formatted_args: Vec<String> =
                args.iter().map(|a| format_expr(a, turkish)).collect();
            format!("{}({})", fname, formatted_args.join(sep))
        }
    }
}

// ======================= KOŞULLU BİÇİMLENDİRME FORMÜL DEĞERLENDİRİCİSİ =======================

/// Koşullu biçimlendirme formülünü kanonik İngilizce biçime (başında `=` ile) dönüştürür.
pub fn normalize_cf_formula(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let with_eq = if trimmed.starts_with('=') {
        trimmed.to_string()
    } else {
        format!("={}", trimmed)
    };
    normalize_to_canonical_en(&with_eq)
}

/// Ön-normalize edilmiş kanonik formülü (`=$C2>1000`, `=B2="İstanbul"` vb.) `(r0, c0)` tabanından
/// `(row, col)` hücresine göreli kaydırarak değerlendirir.
pub fn evaluate_cf_formula_canonical(
    wb: &Workbook,
    sheet_idx: usize,
    canonical_formula: &str,
    rule_r0: usize,
    rule_c0: usize,
    row: usize,
    col: usize,
) -> bool {
    if canonical_formula.is_empty() || sheet_idx >= wb.sheets.len() {
        return false;
    }
    let d_row = row as isize - rule_r0 as isize;
    let d_col = col as isize - rule_c0 as isize;
    let shifted = if d_row != 0 || d_col != 0 {
        shift_formula_references(canonical_formula, d_row, d_col)
    } else {
        canonical_formula.to_string()
    };
    let Ok(expr) = parse_formula(&shifted) else {
        return false;
    };
    let ctx = EvalCtx {
        wb,
        sheet_idx,
        cur_row: row,
        cur_col: col,
    };
    let val = eval_expr(&expr, &ctx);
    val.as_bool().unwrap_or(false)
}

/// Bir `CondFormatRule` içindeki `CondFormatKind::Formula(...)` kuralını `(row, col)` hücresi için değerlendirir.
pub fn evaluate_cf_formula_for_cell(
    wb: &Workbook,
    sheet_idx: usize,
    rule: &CondFormatRule,
    row: usize,
    col: usize,
) -> bool {
    if !rule.contains(row, col) {
        return false;
    }
    let CondFormatKind::Formula(ref raw) = rule.kind else {
        return false;
    };
    let canonical = normalize_cf_formula(raw);
    evaluate_cf_formula_canonical(wb, sheet_idx, &canonical, rule.r0, rule.c0, row, col)
}
