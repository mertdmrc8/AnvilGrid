//! `FormulaEngine`: Artımlı bağımlılık grafiği (DAG), döngüsel başvuru (`#CYCLE!`) koruması,
//! filtre-duyarlı `SUBTOTAL` yenilemesi ve çift dilli formül girişi sağlayan derin modül.

use std::collections::VecDeque;

use ahash::{AHashMap, AHashSet};
use rustexcel_core::{CellValue, Workbook};

use crate::eval::{eval_expr, EvalCtx};
use crate::locale::normalize_to_canonical_en;
use crate::parser::{collect_dependencies, parse_formula, Expr, FormulaDeps};

/// Çalışma kitabı genelinde benzersiz hücre adresi: `(sheet_idx, row, col)`.
pub type CellAddr = (usize, u32, u32);

#[derive(Clone, Debug, Default)]
pub struct RecalcReport {
    pub evaluated_cells: usize,
    pub cycles_detected: usize,
}

struct ParsedFormulaEntry {
    expr: Result<Expr, String>,
    deps: FormulaDeps,
}

/// Derin `FormulaEngine` arayüzü: tüm formül ayrıştırma, DAG sıralama, artımlı yenileme ve
/// döngü tespiti bu küçük arayüz arkasında toplanır.
pub struct FormulaEngine;

impl FormulaEngine {
    /// Kullanıcıdan gelen (Türkçe veya İngilizce) formülü kanonik İngilizceye çevirip hücreye yazar,
    /// ardından yalnızca etkilenen bağımlı hücreleri topolojik sırayla yeniden hesaplar.
    pub fn set_formula_cell(
        wb: &mut Workbook,
        sheet_idx: usize,
        row: usize,
        col: usize,
        raw_input: &str,
    ) -> CellValue {
        let canonical = normalize_to_canonical_en(raw_input);
        wb.sheets[sheet_idx]
            .formulas
            .insert((row as u32, col as u32), canonical);
        wb.dirty = true;
        let _ = Self::recalculate_from(wb, sheet_idx, row, col);
        wb.sheets[sheet_idx].get_cell(row, col, &wb.string_pool)
    }

    /// Çalışma kitabındaki TÜM formülleri bağımlılık sırasına (topolojik sıralama) göre hesaplar.
    pub fn recalculate_all(wb: &mut Workbook) -> RecalcReport {
        let parsed = parse_all_formulas(wb);
        if parsed.is_empty() {
            return RecalcReport::default();
        }
        let targets: AHashSet<CellAddr> = parsed.keys().copied().collect();
        evaluate_subset(wb, &parsed, &targets)
    }

    /// Değişen tek bir hücreden (`sheet_idx, row, col`) etkilenen tüm formülleri (artı `TODAY`/`NOW`)
    /// artımlı olarak topolojik sırayla yeniden hesaplar.
    pub fn recalculate_from(
        wb: &mut Workbook,
        sheet_idx: usize,
        row: usize,
        col: usize,
    ) -> RecalcReport {
        let parsed = parse_all_formulas(wb);
        if parsed.is_empty() {
            return RecalcReport::default();
        }

        let changed = (sheet_idx, row as u32, col as u32);
        let dependents = build_reverse_edges(wb, &parsed);

        let mut affected: AHashSet<CellAddr> = AHashSet::new();
        let mut queue: VecDeque<CellAddr> = VecDeque::new();

        if parsed.contains_key(&changed) {
            affected.insert(changed);
            queue.push_back(changed);
        }
        // Değişen hücreye doğrudan bağlı tüm formülleri (tekil hücre veya aralık) bul
        for (&addr, entry) in &parsed {
            if entry.deps.is_volatile || depends_on_cell(wb, addr.0, &entry.deps, changed) {
                if affected.insert(addr) {
                    queue.push_back(addr);
                }
            }
        }
        // Geçişli (transitive) bağımlıları BFS ile topla
        while let Some(node) = queue.pop_front() {
            if let Some(nexts) = dependents.get(&node) {
                for &nxt in nexts {
                    if affected.insert(nxt) {
                        queue.push_back(nxt);
                    }
                }
            }
        }

        evaluate_subset(wb, &parsed, &affected)
    }

    /// AutoFilter değiştiğinde ilgili sayfadaki tüm `SUBTOTAL` / `ALTTOPLAM` formüllerini
    /// (ve onlara bağımlı formülleri) anında yeniden hesaplar.
    pub fn recalculate_subtotals(wb: &mut Workbook, sheet_idx: usize) -> RecalcReport {
        let parsed = parse_all_formulas(wb);
        if parsed.is_empty() {
            return RecalcReport::default();
        }
        let dependents = build_reverse_edges(wb, &parsed);
        let mut affected: AHashSet<CellAddr> = AHashSet::new();
        let mut queue: VecDeque<CellAddr> = VecDeque::new();

        for (&addr, entry) in &parsed {
            if entry.deps.uses_subtotal && (addr.0 == sheet_idx || references_sheet(wb, &entry.deps, sheet_idx)) {
                if affected.insert(addr) {
                    queue.push_back(addr);
                }
            }
        }
        while let Some(node) = queue.pop_front() {
            if let Some(nexts) = dependents.get(&node) {
                for &nxt in nexts {
                    if affected.insert(nxt) {
                        queue.push_back(nxt);
                    }
                }
            }
        }
        evaluate_subset(wb, &parsed, &affected)
    }
}

fn parse_all_formulas(wb: &Workbook) -> AHashMap<CellAddr, ParsedFormulaEntry> {
    let mut map = AHashMap::new();
    for (s_idx, sheet) in wb.sheets.iter().enumerate() {
        for (&(r, c), raw) in &sheet.formulas {
            let expr = parse_formula(raw);
            let mut deps = FormulaDeps::default();
            if let Ok(ref e) = expr {
                collect_dependencies(e, &mut deps);
            }
            map.insert((s_idx, r, c), ParsedFormulaEntry { expr, deps });
        }
    }
    map
}

fn resolve_sheet_by_name(wb: &Workbook, name: Option<&str>, default_idx: usize) -> Option<usize> {
    match name {
        None => Some(default_idx),
        Some(n) => wb.sheets.iter().position(|s| s.name.eq_ignore_ascii_case(n)),
    }
}

fn depends_on_cell(wb: &Workbook, formula_sheet: usize, deps: &FormulaDeps, target: CellAddr) -> bool {
    for cr in &deps.cells {
        if let Some(s) = resolve_sheet_by_name(wb, cr.sheet.as_deref(), formula_sheet) {
            if s == target.0 && cr.row as u32 == target.1 && cr.col as u32 == target.2 {
                return true;
            }
        }
    }
    for rr in &deps.ranges {
        if let Some(s) = resolve_sheet_by_name(wb, rr.sheet.as_deref(), formula_sheet) {
            if s == target.0
                && (target.1 as usize) >= rr.r0
                && (target.1 as usize) <= rr.r1
                && (target.2 as usize) >= rr.c0
                && (target.2 as usize) <= rr.c1
            {
                return true;
            }
        }
    }
    false
}

fn references_sheet(wb: &Workbook, deps: &FormulaDeps, sheet_idx: usize) -> bool {
    for cr in &deps.cells {
        if let Some(s) = resolve_sheet_by_name(wb, cr.sheet.as_deref(), sheet_idx) {
            if s == sheet_idx {
                return true;
            }
        }
    }
    for rr in &deps.ranges {
        if let Some(s) = resolve_sheet_by_name(wb, rr.sheet.as_deref(), sheet_idx) {
            if s == sheet_idx {
                return true;
            }
        }
    }
    false
}

/// `dependency -> [formüller]` ters kenar haritası (yalnızca formül düğümleri arasında).
fn build_reverse_edges(
    wb: &Workbook,
    parsed: &AHashMap<CellAddr, ParsedFormulaEntry>,
) -> AHashMap<CellAddr, Vec<CellAddr>> {
    let mut rev: AHashMap<CellAddr, Vec<CellAddr>> = AHashMap::new();
    let formula_addrs: Vec<CellAddr> = parsed.keys().copied().collect();
    for (&addr, entry) in parsed {
        // 1. Doğrudan hücre başvuruları
        for cr in &entry.deps.cells {
            if let Some(s) = resolve_sheet_by_name(wb, cr.sheet.as_deref(), addr.0) {
                let dep = (s, cr.row as u32, cr.col as u32);
                if parsed.contains_key(&dep) {
                    rev.entry(dep).or_default().push(addr);
                }
            }
        }
        // 2. Aralık içinde kalan formül hücreleri
        for rr in &entry.deps.ranges {
            if let Some(s) = resolve_sheet_by_name(wb, rr.sheet.as_deref(), addr.0) {
                for &cand in &formula_addrs {
                    if cand.0 == s
                        && (cand.1 as usize) >= rr.r0
                        && (cand.1 as usize) <= rr.r1
                        && (cand.2 as usize) >= rr.c0
                        && (cand.2 as usize) <= rr.c1
                    {
                        rev.entry(cand).or_default().push(addr);
                    }
                }
            }
        }
    }
    rev
}

/// Kahn topolojik sıralaması ile alt kümeyi değerlendirir; döngüde kalanlara `#CYCLE!` yazar.
fn evaluate_subset(
    wb: &mut Workbook,
    parsed: &AHashMap<CellAddr, ParsedFormulaEntry>,
    targets: &AHashSet<CellAddr>,
) -> RecalcReport {
    if targets.is_empty() {
        return RecalcReport::default();
    }

    let rev = build_reverse_edges(wb, parsed);
    let mut in_degree: AHashMap<CellAddr, usize> = targets.iter().map(|&a| (a, 0)).collect();
    let mut adj: AHashMap<CellAddr, Vec<CellAddr>> = AHashMap::new();

    for (&src, dsts) in &rev {
        if !targets.contains(&src) {
            continue;
        }
        let mut seen = AHashSet::new();
        for &dst in dsts {
            if targets.contains(&dst) && seen.insert(dst) {
                adj.entry(src).or_default().push(dst);
                *in_degree.entry(dst).or_insert(0) += 1;
            }
        }
    }

    let mut ready: VecDeque<CellAddr> = in_degree
        .iter()
        .filter(|(_, &deg)| deg == 0)
        .map(|(&addr, _)| addr)
        .collect();

    let mut order = Vec::with_capacity(targets.len());
    while let Some(u) = ready.pop_front() {
        order.push(u);
        if let Some(nexts) = adj.get(&u) {
            for &v in nexts {
                if let Some(deg) = in_degree.get_mut(&v) {
                    *deg = deg.saturating_sub(1);
                    if *deg == 0 {
                        ready.push_back(v);
                    }
                }
            }
        }
    }

    let mut report = RecalcReport::default();

    // 1. Topolojik sırada değerlendir
    for addr in &order {
        let val = match parsed.get(addr) {
            Some(entry) => match &entry.expr {
                Ok(expr) => {
                    let ctx = EvalCtx {
                        wb,
                        sheet_idx: addr.0,
                        cur_row: addr.1 as usize,
                        cur_col: addr.2 as usize,
                    };
                    eval_expr(expr, &ctx).into_cell_value()
                }
                Err(_) => CellValue::Error("#ERROR!".to_string()),
            },
            None => continue,
        };
        wb.sheets[addr.0].set_cell_raw(addr.1 as usize, addr.2 as usize, val, &mut wb.string_pool);
        report.evaluated_cells += 1;
    }

    // 2. Döngüsel başvurular (order'da olmayan düğümler) -> `#CYCLE!`
    if order.len() < targets.len() {
        let done: AHashSet<CellAddr> = order.into_iter().collect();
        for &addr in targets {
            if !done.contains(&addr) {
                wb.sheets[addr.0].set_cell_raw(
                    addr.1 as usize,
                    addr.2 as usize,
                    CellValue::Error("#CYCLE!".to_string()),
                    &mut wb.string_pool,
                );
                report.cycles_detected += 1;
            }
        }
    }

    report
}
