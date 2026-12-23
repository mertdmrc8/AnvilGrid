//! Formül Denetleme (`Etkileyenleri İzle`, `Bağımlıları İzle`, `Hata Denetimi`)
//! ve `Durum Çözümlemesi → Hedef Ara (Goal Seek)` sayısal çözücüsü.

use anvilgrid_core::{CellValue, Workbook};

use crate::engine::FormulaEngine;
use crate::parser::{collect_dependencies, parse_formula, FormulaDeps};

/// Bir formül hücresinin etkileyenlerini (Precedents) döndürür: `(sheet_idx, row, col)`.
pub fn trace_precedents(
    wb: &Workbook,
    sheet_idx: usize,
    row: usize,
    col: usize,
) -> Vec<(usize, usize, usize)> {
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
    collect_dependencies(&expr, &mut deps);

    let mut out = Vec::new();
    for cr in deps.cells {
        let s_idx = resolve_sheet(wb, cr.sheet.as_deref(), sheet_idx);
        let item = (s_idx, cr.row, cr.col);
        if !out.contains(&item) {
            out.push(item);
        }
    }
    for rr in deps.ranges {
        let s_idx = resolve_sheet(wb, rr.sheet.as_deref(), sheet_idx);
        // Aralık için sol-üst köşeyi temsil noktası olarak göster (büyük aralıklarda ok karmaşasını önler)
        let item = (s_idx, rr.r0, rr.c0);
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
            collect_dependencies(&expr, &mut deps);

            let hits_cell = deps.cells.iter().any(|cr| {
                resolve_sheet(wb, cr.sheet.as_deref(), s_idx) == target_sheet
                    && cr.row == target_row
                    && cr.col == target_col
            });
            let hits_range = deps.ranges.iter().any(|rr| {
                resolve_sheet(wb, rr.sheet.as_deref(), s_idx) == target_sheet
                    && target_row >= rr.r0
                    && target_row <= rr.r1
                    && target_col >= rr.c0
                    && target_col <= rr.c1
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

fn resolve_sheet(wb: &Workbook, name: Option<&str>, fallback: usize) -> usize {
    match name {
        None => fallback,
        Some(n) => wb
            .sheets
            .iter()
            .position(|s| s.name.eq_ignore_ascii_case(n))
            .unwrap_or(fallback),
    }
}
