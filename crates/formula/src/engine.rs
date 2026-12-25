//! `FormulaEngine`: Önbellekli AST + Artımlı Bağımlılık Grafiği (DAG), döngüsel başvuru
//! (`#CYCLE!`) koruması, filtre-duyarlı `SUBTOTAL` yenilemesi ve çift dilli formül motoru.
//!
//! Optimizasyon 1A:
//! - 0 formüllü çalışma kitaplarında önbellek HİÇ tahsis edilmez (+0 byte RAM).
//! - Formüllü çalışma kitaplarında ayrıştırılmış `Expr` AST'leri, doğrudan hücre → bağımlı
//!   haritası (`cell_dependents`), sayfa bazlı aralık listesi (`range_dependents_by_sheet`)
//!   ve formül → formül ters kenar grafiği (`formula_dependents`) önbelleğe alınır.
//! - Tek bir veri hücresi değiştiğinde `recalculate_from` 50.000 formülü yeniden ayrıştırmaz;
//!   doğrudan O(1) arama + yalnızca etkilenen alt küme üzerinde topolojik değerlendirme yapar (< 1 ms!).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering as AtomicOrdering};

use ahash::{AHashMap, AHashSet, AHasher};
use anvilgrid_core::{CellValue, Workbook};

use crate::eval::{
    begin_lookup_session, clear_lookup_cache, eval_expr, invalidate_lookup_column, EvalCtx,
};
use crate::locale::normalize_to_canonical_en;
use crate::parser::{collect_dependencies_with_wb, parse_formula, Expr, FormulaDeps};

/// Çalışma kitabı genelinde benzersiz hücre adresi: `(sheet_idx, row, col)`.
pub type CellAddr = (usize, u32, u32);

#[derive(Clone, Debug, Default)]
pub struct RecalcReport {
    pub evaluated_cells: usize,
    pub cycles_detected: usize,
}

#[derive(Clone)]
struct ParsedFormulaEntry {
    raw: String,
    expr: Result<Expr, String>,
    deps: FormulaDeps,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CacheKey {
    wb_id: u64,
    formula_version: u64,
    total_formulas: usize,
    sheet_names_hash: u64,
    defined_names_hash: u64,
}

/// Önbelleğe alınmış sütun bazlı aralık indeksi: `(r0, r1, formula_addr)` `(r1, r0)` sırasına göre dizili
/// ve `suffix_min_r0` ile O(log F + K) aralık kesişimi sorgusu sağlar.
struct ColRangeBucket {
    entries: Vec<(usize, usize, CellAddr)>,
    suffix_min_r0: Vec<usize>,
}

impl ColRangeBucket {
    fn from_unsorted(mut entries: Vec<(usize, usize, CellAddr)>) -> Self {
        entries.sort_unstable_by_key(|&(r0, r1, addr)| (r1, r0, addr));
        let mut suffix_min_r0 = vec![usize::MAX; entries.len()];
        let mut cur_min = usize::MAX;
        for i in (0..entries.len()).rev() {
            if entries[i].0 < cur_min {
                cur_min = entries[i].0;
            }
            suffix_min_r0[i] = cur_min;
        }
        Self {
            entries,
            suffix_min_r0,
        }
    }

    #[inline]
    fn for_each_containing(&self, tr: usize, mut f: impl FnMut(CellAddr)) {
        let start = self.entries.partition_point(|e| e.1 < tr);
        for i in start..self.entries.len() {
            if self.suffix_min_r0[i] > tr {
                break;
            }
            if self.entries[i].0 <= tr {
                f(self.entries[i].2);
            }
        }
    }
}

/// Önbelleğe alınmış çalışma kitabı AST + bağımlılık grafiği.
struct CachedFormulaGraph {
    key: CacheKey,
    parsed: AHashMap<CellAddr, ParsedFormulaEntry>,
    /// Herhangi bir hücre (veri veya formül) → ona doğrudan bağlı formüller (O(1) erişim!).
    cell_dependents: AHashMap<CellAddr, Vec<CellAddr>>,
    /// Sütun bazlı indekslenmiş dar aralık başvuruları (`c1 - c0 <= 16`).
    range_deps_by_col: Vec<AHashMap<usize, ColRangeBucket>>,
    /// Geniş aralık başvuruları (`c1 - c0 > 16`, ör. tam satır veya geniş matris).
    wide_range_deps_by_sheet: Vec<Vec<(usize, usize, usize, usize, CellAddr)>>,
    /// Sadece formül düğümleri arasındaki ters kenarlar (`dep_formula -> [dependent_formulas]`).
    formula_dependents: AHashMap<CellAddr, Vec<CellAddr>>,
    /// Aralık→formül kenar sayısı bütçeyi (`MAX_EAGER_RANGE_EDGES`) aştıysa O(F²) patlamayı
    /// önlemek için kademeli aralık sorgulamasına geçilir.
    range_edges_overflowed: bool,
    /// `TODAY`/`NOW`/`RAND` gibi uçucu (volatile) formüller.
    volatile_formulas: Vec<CellAddr>,
    /// `SUBTOTAL` / `ALTTOPLAM` içeren filtre-duyarlı formüller.
    subtotal_formulas: Vec<CellAddr>,
}

thread_local! {
    static DAG_CACHE: RefCell<Option<CachedFormulaGraph>> = const { RefCell::new(None) };
}

fn compute_cache_key(wb: &Workbook) -> CacheKey {
    let mut total_formulas = 0usize;
    let mut h = AHasher::default();
    wb.sheets.len().hash(&mut h);
    for sh in &wb.sheets {
        total_formulas += sh.formulas.len();
        sh.name.hash(&mut h);
    }
    let mut nh = AHasher::default();
    wb.defined_names.len().hash(&mut nh);
    for (k, v) in &wb.defined_names {
        k.hash(&mut nh);
        v.hash(&mut nh);
    }
    CacheKey {
        wb_id: wb.id,
        formula_version: wb.formula_version,
        total_formulas,
        sheet_names_hash: h.finish(),
        defined_names_hash: nh.finish(),
    }
}

impl CachedFormulaGraph {
    fn build(wb: &Workbook, key: CacheKey) -> Self {
        const MAX_INDEXED_RANGE_COLS: usize = 16;
        const MAX_EAGER_RANGE_EDGES: usize = 250_000;

        let mut parsed: AHashMap<CellAddr, ParsedFormulaEntry> =
            AHashMap::with_capacity(key.total_formulas);
        let mut cell_dependents: AHashMap<CellAddr, Vec<CellAddr>> =
            AHashMap::with_capacity(key.total_formulas);
        let mut raw_range_deps_by_col: Vec<AHashMap<usize, Vec<(usize, usize, CellAddr)>>> =
            vec![AHashMap::new(); wb.sheets.len()];
        let mut wide_range_deps_by_sheet: Vec<Vec<(usize, usize, usize, usize, CellAddr)>> =
            vec![Vec::new(); wb.sheets.len()];
        let mut volatile_formulas = Vec::new();
        let mut subtotal_formulas = Vec::new();

        // Sayfa → sütun → sıralı formül satırları indeksi (aralık ters kenarlarını O(log F) ile bulmak için)
        let mut formulas_by_sheet_col: Vec<AHashMap<usize, Vec<(usize, CellAddr)>>> =
            vec![AHashMap::new(); wb.sheets.len()];

        for (s_idx, sheet) in wb.sheets.iter().enumerate() {
            for (&(r, c), raw) in &sheet.formulas {
                let addr = (s_idx, r, c);
                let expr = parse_formula(raw);
                let mut deps = FormulaDeps::default();
                if let Ok(ref e) = expr {
                    collect_dependencies_with_wb(e, wb, &mut deps);
                }
                if deps.is_volatile {
                    volatile_formulas.push(addr);
                }
                if deps.uses_subtotal {
                    subtotal_formulas.push(addr);
                }
                for cr in &deps.cells {
                    if let Some(ts) = resolve_sheet_by_name(wb, cr.sheet.as_deref(), s_idx) {
                        cell_dependents
                            .entry((ts, cr.row as u32, cr.col as u32))
                            .or_default()
                            .push(addr);
                    }
                }
                for rr in &deps.ranges {
                    if let Some((s0, s1)) = resolve_sheet_range(
                        wb,
                        rr.sheet.as_deref(),
                        rr.sheet_end.as_deref(),
                        s_idx,
                    ) {
                        let col_span = rr.c1.saturating_sub(rr.c0);
                        for ts in s0..=s1 {
                            if ts < raw_range_deps_by_col.len() {
                                if col_span <= MAX_INDEXED_RANGE_COLS {
                                    for c_i in rr.c0..=rr.c1 {
                                        raw_range_deps_by_col[ts]
                                            .entry(c_i)
                                            .or_default()
                                            .push((rr.r0, rr.r1, addr));
                                    }
                                } else {
                                    wide_range_deps_by_sheet[ts]
                                        .push((rr.r0, rr.r1, rr.c0, rr.c1, addr));
                                }
                            }
                        }
                    }
                }
                formulas_by_sheet_col[s_idx]
                    .entry(c as usize)
                    .or_default()
                    .push((r as usize, addr));

                parsed.insert(
                    addr,
                    ParsedFormulaEntry {
                        raw: raw.clone(),
                        expr,
                        deps,
                    },
                );
            }
        }

        for col_map in &mut formulas_by_sheet_col {
            for row_list in col_map.values_mut() {
                row_list.sort_unstable_by_key(|&(r, addr)| (r, addr));
            }
        }

        // Formül → formül ters kenarları (Kahn topolojik sıralama + BFS geçişliliği için)
        let mut formula_dependents: AHashMap<CellAddr, Vec<CellAddr>> =
            AHashMap::with_capacity(key.total_formulas.min(1024));
        for (&dep_addr, dsts) in &cell_dependents {
            if parsed.contains_key(&dep_addr) {
                formula_dependents.insert(dep_addr, dsts.clone());
            }
        }

        // Aralık → formül kenarlarını bütçeli olarak maddeleştir; bütçe aşılırsa O(F²) bellek patlamasını durdur!
        let mut eager_range_edges = 0usize;
        let mut range_edges_overflowed = false;

        'eager: for (ts, col_ranges) in raw_range_deps_by_col.iter().enumerate() {
            let col_map = &formulas_by_sheet_col[ts];
            if col_map.is_empty() {
                continue;
            }
            for (&col_idx, ranges) in col_ranges {
                let Some(row_list) = col_map.get(&col_idx) else {
                    continue;
                };
                for &(r0, r1, f_addr) in ranges {
                    let lo = row_list.partition_point(|&(r, _)| r < r0);
                    let hi = row_list.partition_point(|&(r, _)| r <= r1);
                    let match_count = hi.saturating_sub(lo);
                    if eager_range_edges.saturating_add(match_count) > MAX_EAGER_RANGE_EDGES {
                        range_edges_overflowed = true;
                        break 'eager;
                    }
                    for &(_, cand) in &row_list[lo..hi] {
                        formula_dependents.entry(cand).or_default().push(f_addr);
                    }
                    eager_range_edges += match_count;
                }
            }
        }
        if !range_edges_overflowed {
            'eager_wide: for (ts, ranges) in wide_range_deps_by_sheet.iter().enumerate() {
                let col_map = &formulas_by_sheet_col[ts];
                if col_map.is_empty() {
                    continue;
                }
                for &(r0, r1, c0, c1, f_addr) in ranges {
                    for (&col_idx, row_list) in col_map {
                        if col_idx >= c0 && col_idx <= c1 {
                            let lo = row_list.partition_point(|&(r, _)| r < r0);
                            let hi = row_list.partition_point(|&(r, _)| r <= r1);
                            let match_count = hi.saturating_sub(lo);
                            if eager_range_edges.saturating_add(match_count) > MAX_EAGER_RANGE_EDGES
                            {
                                range_edges_overflowed = true;
                                break 'eager_wide;
                            }
                            for &(_, cand) in &row_list[lo..hi] {
                                formula_dependents.entry(cand).or_default().push(f_addr);
                            }
                            eager_range_edges += match_count;
                        }
                    }
                }
            }
        }

        let range_deps_by_col: Vec<AHashMap<usize, ColRangeBucket>> = raw_range_deps_by_col
            .into_iter()
            .map(|m| {
                m.into_iter()
                    .map(|(col_idx, v)| (col_idx, ColRangeBucket::from_unsorted(v)))
                    .collect()
            })
            .collect();

        Self {
            key,
            parsed,
            cell_dependents,
            range_deps_by_col,
            wide_range_deps_by_sheet,
            formula_dependents,
            range_edges_overflowed,
            volatile_formulas,
            subtotal_formulas,
        }
    }

    #[inline]
    fn for_each_range_dependent(&self, cell: CellAddr, mut f: impl FnMut(CellAddr)) {
        let tr = cell.1 as usize;
        let tc = cell.2 as usize;
        if let Some(col_map) = self.range_deps_by_col.get(cell.0) {
            if let Some(bucket) = col_map.get(&tc) {
                bucket.for_each_containing(tr, &mut f);
            }
        }
        if let Some(wide) = self.wide_range_deps_by_sheet.get(cell.0) {
            for &(r0, r1, c0, c1, f_addr) in wide {
                if tr >= r0 && tr <= r1 && tc >= c0 && tc <= c1 {
                    f(f_addr);
                }
            }
        }
    }

    /// Belirli bir `affected` kümesi içinde ham formül metni önbellekle uyuşuyor mu kontrol eder
    /// (bir test veya çağırıcı `sheet.formulas` alanını doğrudan değiştirdiyse yakalar).
    fn verify_affected_fresh(&self, wb: &Workbook, targets: &AHashSet<CellAddr>) -> bool {
        for &(s, r, c) in targets {
            let Some(sh) = wb.sheets.get(s) else {
                return false;
            };
            match (sh.formulas.get(&(r, c)), self.parsed.get(&(s, r, c))) {
                (Some(cur_raw), Some(entry)) if cur_raw == &entry.raw => {}
                _ => return false,
            }
        }
        true
    }

    fn collect_direct_dependents(
        &self,
        changed: CellAddr,
        affected: &mut AHashSet<CellAddr>,
        queue: &mut VecDeque<CellAddr>,
    ) {
        if self.parsed.contains_key(&changed) && affected.insert(changed) {
            queue.push_back(changed);
        }
        if let Some(dsts) = self.cell_dependents.get(&changed) {
            for &dst in dsts {
                if affected.insert(dst) {
                    queue.push_back(dst);
                }
            }
        }
        self.for_each_range_dependent(changed, |f_addr| {
            if affected.insert(f_addr) {
                queue.push_back(f_addr);
            }
        });
        for &v in &self.volatile_formulas {
            if affected.insert(v) {
                queue.push_back(v);
            }
        }
    }

    fn expand_transitive_dependents(
        &self,
        affected: &mut AHashSet<CellAddr>,
        queue: &mut VecDeque<CellAddr>,
    ) {
        while let Some(node) = queue.pop_front() {
            if let Some(nexts) = self.formula_dependents.get(&node) {
                for &nxt in nexts {
                    if affected.insert(nxt) {
                        queue.push_back(nxt);
                    }
                }
            }
            if self.range_edges_overflowed {
                self.for_each_range_dependent(node, |nxt| {
                    if affected.insert(nxt) {
                        queue.push_back(nxt);
                    }
                });
            }
        }
    }
}

fn with_cached_graph<R>(wb: &Workbook, f: impl FnOnce(&CachedFormulaGraph) -> R) -> Option<R> {
    let key = compute_cache_key(wb);
    if key.total_formulas == 0 {
        // 0 formüllü çalışma kitaplarında önbellek HİÇ tahsis edilmez (+0 byte RAM)
        return None;
    }
    DAG_CACHE.with(|cell| {
        let mut slot = cell.borrow_mut();
        let needs_rebuild = match slot.as_ref() {
            Some(g) => g.key != key,
            None => true,
        };
        if needs_rebuild {
            *slot = Some(CachedFormulaGraph::build(wb, key));
        }
        slot.as_ref().map(f)
    })
}

fn rebuild_and_with_graph<R>(wb: &Workbook, f: impl FnOnce(&CachedFormulaGraph) -> R) -> Option<R> {
    let key = compute_cache_key(wb);
    if key.total_formulas == 0 {
        return None;
    }
    DAG_CACHE.with(|cell| {
        let mut slot = cell.borrow_mut();
        *slot = Some(CachedFormulaGraph::build(wb, key));
        slot.as_ref().map(f)
    })
}

/// Derin `FormulaEngine` arayüzü: önbellekli AST, artımlı DAG sıralama ve döngü koruması.
pub struct FormulaEngine;

impl FormulaEngine {
    /// Formül AST/DAG önbelleğini manuel olarak temizler ve RAM'ini anında serbest bırakır.
    pub fn invalidate_cache() {
        DAG_CACHE.with(|cell| {
            *cell.borrow_mut() = None;
        });
        clear_lookup_cache();
    }

    /// Kullanıcıdan gelen (Türkçe veya İngilizce) formülü kanonik İngilizceye çevirip hücreye yazar,
    /// ardından yalnızca etkilenen bağımlı hücreleri topolojik sırayla yeniden hesaplar.
    pub fn set_formula_cell(
        wb: &mut Workbook,
        sheet_idx: usize,
        row: usize,
        col: usize,
        raw_input: &str,
    ) -> CellValue {
        wb.sheets[sheet_idx].ensure_dimensions(row + 1, col + 1);
        let canonical = normalize_to_canonical_en(raw_input);
        wb.sheets[sheet_idx]
            .formulas
            .insert((row as u32, col as u32), canonical);
        wb.bump_formula_version();
        wb.dirty = true;
        let _ = Self::recalculate_from(wb, sheet_idx, row, col);
        wb.sheets[sheet_idx].get_cell(row, col, &wb.string_pool)
    }

    /// Çalışma kitabındaki TÜM formülleri bağımlılık sırasına (topolojik sıralama) göre hesaplar.
    pub fn recalculate_all(wb: &mut Workbook) -> RecalcReport {
        let prog = AtomicU32::new(0);
        let cancel = AtomicBool::new(false);
        Self::recalculate_all_with_progress(wb, &prog, &cancel).unwrap_or_default()
    }

    /// Çalışma kitabındaki TÜM formülleri yüzdelik ilerleme (`progress_tenths`: `0..=1000`, yani `%0.0–%100.0`)
    /// ve güvenli iptal (`cancel`) desteğiyle topolojik sırada hesaplar.
    /// Her ~1.024 formülde `cancel` denetlenir; iptal edilirse `Err` döner.
    pub fn recalculate_all_with_progress(
        wb: &mut Workbook,
        progress_tenths: &AtomicU32,
        cancel: &AtomicBool,
    ) -> Result<RecalcReport, &'static str> {
        if cancel.load(AtomicOrdering::Relaxed) {
            return Err("Hesaplama kullanıcı tarafından iptal edildi");
        }
        progress_tenths.store(20, AtomicOrdering::Relaxed);
        // Artık formül olmayan yetim taşma (spill) bölgelerini temizle
        for s_idx in 0..wb.sheets.len() {
            let orphaned: Vec<(u32, u32)> = wb.sheets[s_idx]
                .spill_ranges
                .keys()
                .copied()
                .filter(|k| !wb.sheets[s_idx].formulas.contains_key(k))
                .collect();
            for (r, c) in orphaned {
                wb.sheets[s_idx].clear_spill_for_anchor(r as usize, c as usize, &mut wb.string_pool);
            }
            let sh = &mut wb.sheets[s_idx];
            sh.spill_blocked_anchors
                .retain(|k| sh.formulas.contains_key(k));
        }
        let key = compute_cache_key(wb);
        if key.total_formulas == 0 {
            progress_tenths.store(1000, AtomicOrdering::Relaxed);
            return Ok(RecalcReport::default());
        }
        if cancel.load(AtomicOrdering::Relaxed) {
            return Err("Hesaplama kullanıcı tarafından iptal edildi");
        }
        progress_tenths.store(80, AtomicOrdering::Relaxed);
        // recalculate_all her zaman taze grafiği kurup önbelleğe alır
        let plan = rebuild_and_with_graph(wb, |g| {
            let targets: AHashSet<CellAddr> = g.parsed.keys().copied().collect();
            build_eval_plan(g, &targets)
        });
        if cancel.load(AtomicOrdering::Relaxed) {
            return Err("Hesaplama kullanıcı tarafından iptal edildi");
        }
        progress_tenths.store(180, AtomicOrdering::Relaxed);
        match plan {
            Some((order, cycle_nodes)) => {
                let rep = execute_eval_plan_with_spill_followups_progress(
                    wb,
                    &order,
                    &cycle_nodes,
                    Some(progress_tenths),
                    Some(cancel),
                )?;
                progress_tenths.store(1000, AtomicOrdering::Relaxed);
                Ok(rep)
            }
            None => {
                progress_tenths.store(1000, AtomicOrdering::Relaxed);
                Ok(RecalcReport::default())
            }
        }
    }

    /// Değişen tek bir hücreden (`sheet_idx, row, col`) etkilenen tüm formülleri (artı `TODAY`/`NOW`)
    /// önbellekli DAG ile artımlı ve topolojik sırada yeniden hesaplar.
    pub fn recalculate_from(
        wb: &mut Workbook,
        sheet_idx: usize,
        row: usize,
        col: usize,
    ) -> RecalcReport {
        let changed = (sheet_idx, row as u32, col as u32);
        // Eğer değişen hücre eski bir spill anchor idi ama artık formül değilse,
        // temizlemeden ÖNCE eski taşan hücre koordinatlarını topla ki downstream bağımlılar (ör. =SUM(E2:E3)) güncellensin!
        let mut cleared_spill_cells: Vec<CellAddr> = Vec::new();
        if sheet_idx < wb.sheets.len()
            && !wb.sheets[sheet_idx].formulas.contains_key(&(row as u32, col as u32))
        {
            wb.sheets[sheet_idx]
                .spill_blocked_anchors
                .remove(&(row as u32, col as u32));
            if let Some(&(er, ec)) = wb.sheets[sheet_idx]
                .spill_ranges
                .get(&(row as u32, col as u32))
            {
                for r in (row as u32)..=er {
                    for c in (col as u32)..=ec {
                        if r != row as u32 || c != col as u32 {
                            cleared_spill_cells.push((sheet_idx, r, c));
                        }
                    }
                }
                wb.sheets[sheet_idx].clear_spill_for_anchor(row, col, &mut wb.string_pool);
            }
        }

        // Değişen hücre mevcut bir spill bölgesinin içine düştüyse veya sayfada #SPILL! bekleyen formüller varsa
        // bu anchor formülleri de yeniden değerlendirme kümesine ekle (O(|spill_blocked_anchors|), tam tarama yok!).
        let mut extra_spill_anchors: Vec<CellAddr> = Vec::new();
        if let Some(sh) = wb.sheets.get(sheet_idx) {
            let cr = row as u32;
            let cc = col as u32;
            for (&(ar, ac), &(er, ec)) in &sh.spill_ranges {
                if cr >= ar && cr <= er && cc >= ac && cc <= ec {
                    extra_spill_anchors.push((sheet_idx, ar, ac));
                }
            }
            for &(fr, fc) in &sh.spill_blocked_anchors {
                if sh.formulas.contains_key(&(fr, fc)) {
                    extra_spill_anchors.push((sheet_idx, fr, fc));
                }
            }
        }

        let planned = with_cached_graph(wb, |g| {
            let mut affected: AHashSet<CellAddr> = AHashSet::new();
            let mut queue: VecDeque<CellAddr> = VecDeque::new();
            g.collect_direct_dependents(changed, &mut affected, &mut queue);
            for &cs in &cleared_spill_cells {
                g.collect_direct_dependents(cs, &mut affected, &mut queue);
            }
            for &sa in &extra_spill_anchors {
                if g.parsed.contains_key(&sa) && affected.insert(sa) {
                    queue.push_back(sa);
                }
            }
            g.expand_transitive_dependents(&mut affected, &mut queue);
            if !g.verify_affected_fresh(wb, &affected) {
                return None;
            }
            Some(build_eval_plan(g, &affected))
        });

        match planned {
            None => RecalcReport::default(),
            Some(Some((order, cycle_nodes))) => {
                execute_eval_plan_with_spill_followups(wb, &order, &cycle_nodes)
            }
            Some(None) => {
                // Ham formül metni önbellek dışı değişmiş: taze grafikle yeniden dene
                let fresh = rebuild_and_with_graph(wb, |g| {
                    let mut affected: AHashSet<CellAddr> = AHashSet::new();
                    let mut queue: VecDeque<CellAddr> = VecDeque::new();
                    g.collect_direct_dependents(changed, &mut affected, &mut queue);
                    for &cs in &cleared_spill_cells {
                        g.collect_direct_dependents(cs, &mut affected, &mut queue);
                    }
                    for &sa in &extra_spill_anchors {
                        if g.parsed.contains_key(&sa) && affected.insert(sa) {
                            queue.push_back(sa);
                        }
                    }
                    g.expand_transitive_dependents(&mut affected, &mut queue);
                    build_eval_plan(g, &affected)
                });
                match fresh {
                    Some((order, cycle_nodes)) => {
                        execute_eval_plan_with_spill_followups(wb, &order, &cycle_nodes)
                    }
                    None => RecalcReport::default(),
                }
            }
        }
    }

    /// AutoFilter değiştiğinde ilgili sayfadaki tüm `SUBTOTAL` / `ALTTOPLAM` formüllerini
    /// (ve onlara bağımlı formülleri) önbellekli DAG ile anında yeniden hesaplar.
    pub fn recalculate_subtotals(wb: &mut Workbook, sheet_idx: usize) -> RecalcReport {
        let planned = with_cached_graph(wb, |g| {
            let mut affected: AHashSet<CellAddr> = AHashSet::new();
            let mut queue: VecDeque<CellAddr> = VecDeque::new();
            for &addr in &g.subtotal_formulas {
                if let Some(entry) = g.parsed.get(&addr) {
                    if addr.0 == sheet_idx || references_sheet(wb, addr.0, &entry.deps, sheet_idx) {
                        if affected.insert(addr) {
                            queue.push_back(addr);
                        }
                    }
                }
            }
            g.expand_transitive_dependents(&mut affected, &mut queue);
            build_eval_plan(g, &affected)
        });
        match planned {
            Some((order, cycle_nodes)) => execute_eval_plan_with_spill_followups(wb, &order, &cycle_nodes),
            None => RecalcReport::default(),
        }
    }
}

fn eq_sheet_name_tr(a: &str, b: &str) -> bool {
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

fn resolve_sheet_by_name(wb: &Workbook, name: Option<&str>, default_idx: usize) -> Option<usize> {
    match name {
        None => Some(default_idx),
        Some(n) => wb.sheets.iter().position(|s| eq_sheet_name_tr(&s.name, n)),
    }
}

fn resolve_sheet_range(
    wb: &Workbook,
    start: Option<&str>,
    end: Option<&str>,
    default_idx: usize,
) -> Option<(usize, usize)> {
    let s0 = resolve_sheet_by_name(wb, start, default_idx)?;
    if let Some(end_name) = end {
        let s1 = resolve_sheet_by_name(wb, Some(end_name), default_idx)?;
        Some((s0.min(s1), s0.max(s1)))
    } else {
        Some((s0, s0))
    }
}

fn references_sheet(
    wb: &Workbook,
    owner_sheet: usize,
    deps: &FormulaDeps,
    target_sheet: usize,
) -> bool {
    for cr in &deps.cells {
        if let Some(s) = resolve_sheet_by_name(wb, cr.sheet.as_deref(), owner_sheet) {
            if s == target_sheet {
                return true;
            }
        }
    }
    for rr in &deps.ranges {
        if let Some((s0, s1)) =
            resolve_sheet_range(wb, rr.sheet.as_deref(), rr.sheet_end.as_deref(), owner_sheet)
        {
            if target_sheet >= s0 && target_sheet <= s1 {
                return true;
            }
        }
    }
    false
}

/// Belirli bir alt küme üzerinde Kahn topolojik sıralaması kurar.
/// `range_edges_overflowed` durumunda (ör. 50.000 kümülatif formül) O(F²) kenar patlamasını önlemek için
/// katmanlı (Tier 0: aralıksız formüller → Tier 1: aralık formülleri satır sırasıyla → Tier 2: bunların
/// doğrudan bağımlıları) O(F log F) sıralama uygular.
fn kahn_topo_sort(
    g: &CachedFormulaGraph,
    phase: &AHashSet<CellAddr>,
) -> (Vec<(CellAddr, Result<Expr, String>)>, Vec<CellAddr>) {
    if phase.is_empty() {
        return (Vec::new(), Vec::new());
    }

    if g.range_edges_overflowed && phase.len() > 2_000 {
        let mut tier1: AHashSet<CellAddr> = AHashSet::new();
        for &addr in phase {
            if g.parsed
                .get(&addr)
                .map(|e| !e.deps.ranges.is_empty())
                .unwrap_or(false)
            {
                tier1.insert(addr);
            }
        }
        let mut tier2: AHashSet<CellAddr> = AHashSet::new();
        let mut q: VecDeque<CellAddr> = tier1.iter().copied().collect();
        while let Some(u) = q.pop_front() {
            if let Some(nexts) = g.formula_dependents.get(&u) {
                for &v in nexts {
                    if phase.contains(&v) && !tier1.contains(&v) && tier2.insert(v) {
                        q.push_back(v);
                    }
                }
            }
        }
        let tier0: AHashSet<CellAddr> = phase
            .iter()
            .copied()
            .filter(|a| !tier1.contains(a) && !tier2.contains(a))
            .collect();

        let (mut order, mut cycles) = kahn_topo_sort_direct(g, &tier0);
        let (t1_order, t1_cycles) = kahn_topo_sort_direct(g, &tier1);
        let (t2_order, t2_cycles) = kahn_topo_sort_direct(g, &tier2);
        order.extend(t1_order);
        order.extend(t2_order);
        cycles.extend(t1_cycles);
        cycles.extend(t2_cycles);
        return (order, cycles);
    }

    kahn_topo_sort_direct(g, phase)
}

fn kahn_topo_sort_direct(
    g: &CachedFormulaGraph,
    phase: &AHashSet<CellAddr>,
) -> (Vec<(CellAddr, Result<Expr, String>)>, Vec<CellAddr>) {
    if phase.is_empty() {
        return (Vec::new(), Vec::new());
    }

    let mut in_degree: AHashMap<CellAddr, usize> = phase.iter().map(|&a| (a, 0)).collect();
    let mut adj: AHashMap<CellAddr, Vec<CellAddr>> = AHashMap::new();

    for &src in phase {
        let mut seen = AHashSet::new();
        if let Some(dsts) = g.formula_dependents.get(&src) {
            for &dst in dsts {
                if phase.contains(&dst) && seen.insert(dst) {
                    adj.entry(src).or_default().push(dst);
                    *in_degree.entry(dst).or_insert(0) += 1;
                }
            }
        }
        if g.range_edges_overflowed && phase.len() <= 2_000 {
            g.for_each_range_dependent(src, |dst| {
                if phase.contains(&dst) && seen.insert(dst) {
                    adj.entry(src).or_default().push(dst);
                    *in_degree.entry(dst).or_insert(0) += 1;
                }
            });
        }
    }

    let mut ready_vec: Vec<CellAddr> = in_degree
        .iter()
        .filter(|(_, &deg)| deg == 0)
        .map(|(&addr, _)| addr)
        .collect();
    ready_vec.sort_unstable();
    let mut ready: VecDeque<CellAddr> = ready_vec.into();

    let mut order_addrs = Vec::with_capacity(phase.len());
    while let Some(u) = ready.pop_front() {
        order_addrs.push(u);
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

    let mut order = Vec::with_capacity(order_addrs.len());
    for &addr in &order_addrs {
        if let Some(entry) = g.parsed.get(&addr) {
            order.push((addr, entry.expr.clone()));
        }
    }

    let mut cycle_nodes = Vec::new();
    if order_addrs.len() < phase.len() {
        let done: AHashSet<CellAddr> = order_addrs.into_iter().collect();
        for &addr in phase {
            if !done.contains(&addr) {
                cycle_nodes.push(addr);
            }
        }
    }

    (order, cycle_nodes)
}

/// Önbellekli DAG üzerinde iki aşamalı Kahn topolojik sıralaması kurar:
/// 1. Geçiş: Uçucu olmayan (non-volatile) tüm formüller topolojik sırada hesaplanır.
/// 2. Geçiş: Uçucu formüller (`INDIRECT`, `OFFSET`, `NOW`, `TODAY`, `RAND` vb.) ve bunların
///    geçişli bağımlıları, dinamik hedefleri güncellendikten SONRA topolojik sırada hesaplanır.
/// Dönen değer: `(sıralı_değerlendirilecekler, döngü_hücreleri)`.
fn build_eval_plan(
    g: &CachedFormulaGraph,
    targets: &AHashSet<CellAddr>,
) -> (Vec<(CellAddr, Result<Expr, String>)>, Vec<CellAddr>) {
    if targets.is_empty() {
        return (Vec::new(), Vec::new());
    }

    // Uçucu formülleri ve onların targets içindeki geçişli bağımlılarını 2. geçişe ayır
    let mut volatile_phase: AHashSet<CellAddr> = AHashSet::new();
    let mut vqueue: VecDeque<CellAddr> = VecDeque::new();
    for &addr in targets {
        if g.parsed.get(&addr).map(|e| e.deps.is_volatile).unwrap_or(false)
            && volatile_phase.insert(addr)
        {
            vqueue.push_back(addr);
        }
    }
    while let Some(u) = vqueue.pop_front() {
        if let Some(nexts) = g.formula_dependents.get(&u) {
            for &v in nexts {
                if targets.contains(&v) && volatile_phase.insert(v) {
                    vqueue.push_back(v);
                }
            }
        }
        if g.range_edges_overflowed {
            g.for_each_range_dependent(u, |v| {
                if targets.contains(&v) && volatile_phase.insert(v) {
                    vqueue.push_back(v);
                }
            });
        }
    }

    if volatile_phase.is_empty() {
        return kahn_topo_sort(g, targets);
    }

    let non_volatile_phase: AHashSet<CellAddr> = targets
        .iter()
        .copied()
        .filter(|a| !volatile_phase.contains(a))
        .collect();

    let (mut order, mut cycle_nodes) = kahn_topo_sort(g, &non_volatile_phase);
    let (v_order, v_cycles) = kahn_topo_sort(g, &volatile_phase);
    order.extend(v_order);
    cycle_nodes.extend(v_cycles);
    (order, cycle_nodes)
}

fn execute_eval_plan_progress(
    wb: &mut Workbook,
    order: &[(CellAddr, Result<Expr, String>)],
    cycle_nodes: &[CellAddr],
    progress_tenths: Option<&AtomicU32>,
    cancel: Option<&AtomicBool>,
) -> Result<(RecalcReport, Vec<CellAddr>, Vec<CellAddr>), &'static str> {
    let mut report = RecalcReport::default();
    let mut spilled_touched: Vec<CellAddr> = Vec::new();
    let mut spilled_anchors: Vec<CellAddr> = Vec::new();
    let total_order = order.len().max(1) as u64;

    for (idx, (addr, expr_res)) in order.iter().enumerate() {
        if (idx & 1023) == 0 {
            if cancel
                .map(|c| c.load(AtomicOrdering::Relaxed))
                .unwrap_or(false)
            {
                return Err("Hesaplama kullanıcı tarafından iptal edildi");
            }
            if let Some(p) = progress_tenths {
                let pct = 180 + ((idx as u64 * 780) / total_order) as u32;
                p.store(pct.min(960), AtomicOrdering::Relaxed);
            }
        }
        let (s_idx, ar_u32, ac_u32) = *addr;
        let ar = ar_u32 as usize;
        let ac = ac_u32 as usize;
        let matrix: Vec<Vec<CellValue>> = match expr_res {
            Ok(expr) => {
                let ctx = EvalCtx {
                    wb,
                    sheet_idx: s_idx,
                    cur_row: ar,
                    cur_col: ac,
                };
                eval_expr(expr, &ctx).into_matrix()
            }
            Err(_) => vec![vec![CellValue::Error("#ERROR!".to_string())]],
        };

        let rows = matrix.len();
        let cols = matrix.first().map(|r| r.len()).unwrap_or(0);
        if rows <= 1 && cols <= 1 {
            // Skaler sonuç: varsa eski taşma hücrelerini temizle
            if let Some(&(old_er, old_ec)) = wb.sheets[s_idx].spill_ranges.get(&(ar_u32, ac_u32)) {
                for r in ar..=(old_er as usize) {
                    for c in ac..=(old_ec as usize) {
                        if r != ar || c != ac {
                            spilled_touched.push((s_idx, r as u32, c as u32));
                        }
                    }
                }
                for c in ac..=(old_ec as usize) {
                    invalidate_lookup_column(wb.id, s_idx, c);
                }
            }
            wb.sheets[s_idx].clear_spill_for_anchor(ar, ac, &mut wb.string_pool);
            wb.sheets[s_idx]
                .spill_blocked_anchors
                .remove(&(ar_u32, ac_u32));
            let scalar = matrix
                .into_iter()
                .next()
                .and_then(|r| r.into_iter().next())
                .unwrap_or(CellValue::Empty);
            if matches!(&scalar, CellValue::Error(e) if e == "#CYCLE!") {
                report.cycles_detected += 1;
            }
            wb.sheets[s_idx].set_cell_raw(ar, ac, scalar, &mut wb.string_pool);
            invalidate_lookup_column(wb.id, s_idx, ac);
        } else {
            // Dinamik dizi (Spill) sonucu: sayfa sınırı, birleştirilmiş hücre ve kullanıcı verisi/diğer spill çakışması kontrolü
            let anchor = (ar_u32, ac_u32);
            let end_r = ar.saturating_add(rows - 1);
            let end_c = ac.saturating_add(cols - 1);
            let mut blocked = end_r >= 1_048_576 || end_c >= 16_384;
            if !blocked && !wb.sheets[s_idx].merged_ranges.is_empty() {
                let a_r0 = ar as u32;
                let a_c0 = ac as u32;
                let a_r1 = end_r as u32;
                let a_c1 = end_c as u32;
                if wb.sheets[s_idx]
                    .merged_ranges
                    .iter()
                    .any(|&(mr0, mc0, mr1, mc1)| {
                        a_r0 <= mr1 && a_r1 >= mr0 && a_c0 <= mc1 && a_c1 >= mc0
                    })
                {
                    blocked = true;
                }
            }
            if !blocked {
                'check: for dr in 0..rows {
                    for dc in 0..cols {
                        if dr == 0 && dc == 0 {
                            continue;
                        }
                        let tr = ar + dr;
                        let tc = ac + dc;
                        if tr >= 1_048_576 || tc >= 16_384 {
                            blocked = true;
                            break 'check;
                        }
                        let tk = (tr as u32, tc as u32);
                        if wb.sheets[s_idx].formulas.contains_key(&tk) {
                            blocked = true;
                            break 'check;
                        }
                        match wb.sheets[s_idx].spill_sources.get(&tk) {
                            Some(&other) if other != anchor => {
                                blocked = true;
                                break 'check;
                            }
                            Some(_) => {
                                // Bu anchor'a ait mevcut taşma hücresi
                            }
                            None => {
                                let existing = wb.sheets[s_idx].get_cell(tr, tc, &wb.string_pool);
                                if !existing.is_empty() {
                                    blocked = true;
                                    break 'check;
                                }
                            }
                        }
                    }
                }
            }

            if blocked {
                if let Some(&(old_er, old_ec)) = wb.sheets[s_idx].spill_ranges.get(&anchor) {
                    for r in ar..=(old_er as usize) {
                        for c in ac..=(old_ec as usize) {
                            if r != ar || c != ac {
                                spilled_touched.push((s_idx, r as u32, c as u32));
                            }
                        }
                    }
                    for c in ac..=(old_ec as usize) {
                        invalidate_lookup_column(wb.id, s_idx, c);
                    }
                }
                wb.sheets[s_idx].clear_spill_for_anchor(ar, ac, &mut wb.string_pool);
                wb.sheets[s_idx].spill_blocked_anchors.insert(anchor);
                wb.sheets[s_idx].set_cell_raw(
                    ar,
                    ac,
                    CellValue::Error("#SPILL!".to_string()),
                    &mut wb.string_pool,
                );
                invalidate_lookup_column(wb.id, s_idx, ac);
            } else {
                wb.sheets[s_idx].spill_blocked_anchors.remove(&anchor);
                // Eski taşan hücreleri temizle (küçülme durumunda artık hücre kalmasın)
                if let Some(&(old_er, old_ec)) = wb.sheets[s_idx].spill_ranges.get(&anchor) {
                    for r in ar..=(old_er as usize) {
                        for c in ac..=(old_ec as usize) {
                            if r != ar || c != ac {
                                spilled_touched.push((s_idx, r as u32, c as u32));
                            }
                        }
                    }
                    for c in ac..=(old_ec as usize) {
                        invalidate_lookup_column(wb.id, s_idx, c);
                    }
                }
                wb.sheets[s_idx].clear_spill_for_anchor(ar, ac, &mut wb.string_pool);
                for (dr, row_vals) in matrix.into_iter().enumerate() {
                    for (dc, cell_val) in row_vals.into_iter().enumerate() {
                        let tr = ar + dr;
                        let tc = ac + dc;
                        wb.sheets[s_idx].set_cell_raw(tr, tc, cell_val, &mut wb.string_pool);
                        if dr != 0 || dc != 0 {
                            wb.sheets[s_idx]
                                .spill_sources
                                .insert((tr as u32, tc as u32), anchor);
                            spilled_touched.push((s_idx, tr as u32, tc as u32));
                        }
                    }
                }
                for dc in 0..cols {
                    invalidate_lookup_column(wb.id, s_idx, ac + dc);
                }
                wb.sheets[s_idx]
                    .spill_ranges
                    .insert(anchor, ((ar + rows - 1) as u32, (ac + cols - 1) as u32));
                spilled_anchors.push(*addr);
            }
        }
        report.evaluated_cells += 1;
    }

    for &addr in cycle_nodes {
        wb.sheets[addr.0].clear_spill_for_anchor(addr.1 as usize, addr.2 as usize, &mut wb.string_pool);
        wb.sheets[addr.0]
            .spill_blocked_anchors
            .remove(&(addr.1, addr.2));
        wb.sheets[addr.0].set_cell_raw(
            addr.1 as usize,
            addr.2 as usize,
            CellValue::Error("#CYCLE!".to_string()),
            &mut wb.string_pool,
        );
        invalidate_lookup_column(wb.id, addr.0, addr.2 as usize);
        report.cycles_detected += 1;
    }

    Ok((report, spilled_touched, spilled_anchors))
}

fn execute_eval_plan_with_spill_followups(
    wb: &mut Workbook,
    order: &[(CellAddr, Result<Expr, String>)],
    cycle_nodes: &[CellAddr],
) -> RecalcReport {
    execute_eval_plan_with_spill_followups_progress(wb, order, cycle_nodes, None, None)
        .unwrap_or_default()
}

fn execute_eval_plan_with_spill_followups_progress(
    wb: &mut Workbook,
    order: &[(CellAddr, Result<Expr, String>)],
    cycle_nodes: &[CellAddr],
    progress_tenths: Option<&AtomicU32>,
    cancel: Option<&AtomicBool>,
) -> Result<RecalcReport, &'static str> {
    let _lookup_session = begin_lookup_session();
    let (mut total, mut touched, initial_anchors) =
        execute_eval_plan_progress(wb, order, cycle_nodes, progress_tenths, cancel)?;
    // Yalnızca taşma üreten anchor'ları hariç tut — 1. geçişte taşma hücresinden ÖNCE hesaplanan
    // downstream formüller (ör. A1=`=B2*10`, B1=`=SEQUENCE(3,1)`) takip geçişinde taze değeri almalıdır!
    let mut spill_anchors_done: AHashSet<CellAddr> = initial_anchors.into_iter().collect();
    // Taşan hücrelere bağımlı downstream formülleri (ör. =SUM(E1:E5), =B2*10) en fazla 2 geçişte güncelle
    for _ in 0..2 {
        if touched.is_empty() {
            break;
        }
        if cancel
            .map(|c| c.load(AtomicOrdering::Relaxed))
            .unwrap_or(false)
        {
            return Err("Hesaplama kullanıcı tarafından iptal edildi");
        }
        let follow = with_cached_graph(wb, |g| {
            let mut affected: AHashSet<CellAddr> = AHashSet::new();
            let mut queue: VecDeque<CellAddr> = VecDeque::new();
            for &t in &touched {
                g.collect_direct_dependents(t, &mut affected, &mut queue);
            }
            // Zaten taşma üretmiş anchor'ları tekrar döngüye sokma
            affected.retain(|a| !spill_anchors_done.contains(a));
            queue.retain(|a| affected.contains(a));
            g.expand_transitive_dependents(&mut affected, &mut queue);
            affected.retain(|a| !spill_anchors_done.contains(a));
            if affected.is_empty() {
                None
            } else {
                Some(build_eval_plan(g, &affected))
            }
        });
        match follow {
            Some(Some((f_order, f_cycles))) if !f_order.is_empty() || !f_cycles.is_empty() => {
                let (rep2, next_touched, next_anchors) =
                    execute_eval_plan_progress(wb, &f_order, &f_cycles, None, cancel)?;
                for a in next_anchors {
                    spill_anchors_done.insert(a);
                }
                total.evaluated_cells += rep2.evaluated_cells;
                total.cycles_detected += rep2.cycles_detected;
                touched = next_touched;
            }
            _ => break,
        }
    }
    Ok(total)
}
