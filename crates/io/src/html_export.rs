//! Yazdırılabilir HTML5 / PDF Rapor Dışa Aktarıcısı (`Dosya → HTML Rapor / Yazdır`).
//!
//! Aktif sayfanın görünür (filtreye saygılı) satırlarını, birleştirilmiş hücrelerini,
//! yazı/dolgu renklerini, kenarlıklarını, koşullu biçimlendirmesini, sayfa aralığı /
//! çoklu sayfa seçimini (`1, 3, 5-8`) ve çoklu çalışma sayfası seçimini `@media print`
//! uyumlu tek dosya HTML raporu olarak yazar.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use base64::Engine as _;

use anvilgrid_core::{BorderLine, ColumnData, CondFormatCache, HAlign, Sheet, Workbook};

use crate::IoError;

/// Büyük çalışma kitaplarında UI donmasını ve bellek taşmasını önlemek için baskı/HTML/PDF sayfa üst sınırı.
pub const MAX_PRINT_PAGES: usize = 500;
/// Baskı/HTML/PDF dışa aktarımında işlenecek maksimum satır sayısı.
pub const MAX_EXPORT_ROWS: usize = 50_000;
/// HTML/Yazdır çıktısında gömülebilecek maksimum görsel sayısı.
pub const MAX_HTML_EMBEDDED_IMAGES: usize = 64;
/// HTML/Yazdır çıktısında tek bir görsel için maksimum ham bayt boyutu (8 MiB).
pub const MAX_HTML_IMAGE_BYTES: usize = 8 * 1024 * 1024;
/// HTML/Yazdır çıktısında tüm görseller için toplam ham bayt bütçesi (32 MiB).
pub const MAX_HTML_TOTAL_IMAGE_BYTES: usize = 32 * 1024 * 1024;

/// Excel Yazdırma kapsamı (`Etkin Sayfa` / `Tüm Çalışma Kitabı` / `Seçim` / `Seçili Çalışma Sayfaları`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExcelPrintScope {
    ActiveSheet,
    EntireWorkbook,
    Selection((usize, usize, usize, usize)),
    /// Filtreli/sıralı sayfalarda kullanıcının gerçekten seçtiği fiziksel satırların kesin listesi.
    SelectionRows {
        phys_rows: Vec<usize>,
        c0: usize,
        c1: usize,
    },
    SelectedSheets(Vec<usize>),
}

/// Excel Yazdırma ölçeklendirmesi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExcelPrintScaling {
    NoScaling,
    FitAllColumnsOnePage,
    FitSheetOnePage,
}

/// MS Excel 365 Yazdır (Ctrl+P) dışa aktarım seçenekleri.
#[derive(Clone, Debug)]
pub struct ExcelPrintOptions {
    pub scope: ExcelPrintScope,
    pub scaling: ExcelPrintScaling,
    pub visible_only: bool,
    pub print_gridlines: bool,
    pub print_headers: bool,
    pub repeat_header_row: bool,
    pub black_and_white: bool,
    pub header_text: String,
    pub footer_text: String,
    pub auto_print: bool,
    /// `None` = tüm sayfalar; `Some(vec)` = yalnızca belirtilen 1-tabanlı baskı sayfaları (ör. `[1, 3, 5, 6]`).
    pub selected_pages: Option<Vec<usize>>,
    /// Sayfa başına satır sayısı (0 ise yönlendirmeye göre otomatik: Dikey 26, Yatay 18).
    pub rows_per_page: usize,
    /// Kopya sayısı (`1..=99`; 1'den büyükse harmanlanmış kopyalar olarak basılır).
    pub copies: u32,
    /// Seçili hedef yazıcı adı (bilgilendirme / çıktı başlığı için).
    pub printer_name: String,
    /// İsteğe bağlı manuel kenar boşlukları `(üst, alt, sol, sağ)` milimetre cinsinden (`None` ise `sheet.page_setup`).
    pub custom_margins_mm: Option<(f32, f32, f32, f32)>,
}

impl Default for ExcelPrintOptions {
    fn default() -> Self {
        Self {
            scope: ExcelPrintScope::ActiveSheet,
            scaling: ExcelPrintScaling::FitAllColumnsOnePage,
            visible_only: true,
            print_gridlines: true,
            print_headers: false,
            repeat_header_row: true,
            black_and_white: false,
            header_text: String::new(),
            footer_text: String::new(),
            auto_print: false,
            selected_pages: None,
            rows_per_page: 0,
            copies: 1,
            printer_name: String::new(),
            custom_margins_mm: None,
        }
    }
}

/// Sayfa ve yazdırma seçeneklerinden etkin `(üst, alt, sol, sağ)` kenar boşluklarını (mm) çözer.
pub fn resolve_print_margins_mm(
    ps: &anvilgrid_core::PageSetup,
    opts: &ExcelPrintOptions,
) -> (f32, f32, f32, f32) {
    let (mt, mb, ml, mr) = opts
        .custom_margins_mm
        .unwrap_or_else(|| ps.effective_margins_mm());
    (
        mt.clamp(0.0, 80.0),
        mb.clamp(0.0, 80.0),
        ml.clamp(0.0, 80.0),
        mr.clamp(0.0, 80.0),
    )
}

/// Bir baskı sayfasının kesin planı — hem Canlı Baskı Önizlemesi hem de HTML/PDF çıktısı bunu kullanır (%100 WYSIWYG).
#[derive(Clone, Debug)]
pub struct ExcelPrintPagePlan {
    pub global_page_num: usize,
    pub sheet_idx: usize,
    pub sheet_name: String,
    pub page_in_sheet: usize,
    pub total_in_sheet: usize,
    pub vis_cols: Vec<usize>,
    /// Bu sayfada basılacak fiziksel satır indeksleri (1. satır yineleme etkinse sonraki sayfalarda başlık satırı dahildir).
    pub phys_rows: Vec<usize>,
    pub has_repeated_header: bool,
}

/// Kullanıcı sayfa aralığı ifadesini (`"1, 3, 5-8"`, `"2-4; 7"`, `"5-3"`) 1-tabanlı sıralı ve tekil sayfa listesine ayrıştırır.
pub fn parse_page_range_spec(spec: &str, max_page: usize) -> Result<Vec<usize>, String> {
    let max_p = max_page.max(1);
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err("En az bir sayfa numarası girin (ör. 1, 3, 5-7)".to_string());
    }
    let mut set = BTreeSet::new();
    for raw_part in trimmed.split(|c| c == ',' || c == ';') {
        let part = raw_part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((a_str, b_str)) = part.split_once('-') {
            let a = a_str
                .trim()
                .parse::<usize>()
                .map_err(|_| format!("Geçersiz aralık: '{}'", part))?;
            let b = b_str
                .trim()
                .parse::<usize>()
                .map_err(|_| format!("Geçersiz aralık: '{}'", part))?;
            if a == 0 || b == 0 || a > max_p || b > max_p {
                return Err(format!("Sayfa aralığı 1 ile {} arasında olmalıdır ('{}')", max_p, part));
            }
            let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
            for p in lo..=hi {
                set.insert(p);
            }
        } else {
            let p = part
                .parse::<usize>()
                .map_err(|_| format!("Geçersiz sayfa numarası: '{}'", part))?;
            if p == 0 || p > max_p {
                return Err(format!("Sayfa {} geçersiz (toplam {} sayfa)", p, max_p));
            }
            set.insert(p);
        }
    }
    if set.is_empty() {
        return Err("En az bir sayfa seçilmelidir".to_string());
    }
    Ok(set.into_iter().collect())
}

/// Sıralı 1-tabanlı sayfa listesini kompakt metne dönüştürür (`[1, 2, 3, 5, 7, 8]` -> `"1-3, 5, 7-8"`).
pub fn format_page_selection(pages: &[usize]) -> String {
    if pages.is_empty() {
        return String::new();
    }
    let mut sorted: Vec<usize> = pages.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut parts: Vec<String> = Vec::new();
    let mut start = sorted[0];
    let mut prev = sorted[0];
    for &p in &sorted[1..] {
        if p == prev + 1 {
            prev = p;
        } else {
            if start == prev {
                parts.push(start.to_string());
            } else {
                parts.push(format!("{}-{}", start, prev));
            }
            start = p;
            prev = p;
        }
    }
    if start == prev {
        parts.push(start.to_string());
    } else {
        parts.push(format!("{}-{}", start, prev));
    }
    parts.join(", ")
}

/// Sayfada gerçekten veri veya biçimlendirme bulunan en uzak `(min_row, min_col, max_row, max_col)` sınırlarını hesaplar.
/// Boş çalışma sayfalarında `None` döndürür (böylece boş sayfa gereksiz yere `Sayfa 1 / 4` göstermez!).
pub fn compute_sheet_used_bounds(sheet: &Sheet) -> Option<(usize, usize, usize, usize)> {
    let mut min_r = usize::MAX;
    let mut min_c = usize::MAX;
    let mut max_r = 0usize;
    let mut max_c = 0usize;
    let mut found = false;

    for (c, col) in sheet.columns.iter().enumerate() {
        if !matches!(col, ColumnData::Empty { .. }) {
            let mut c_first: Option<usize> = None;
            for r in 0..sheet.row_count {
                if !col.is_cell_empty(r) {
                    c_first = Some(r);
                    break;
                }
            }
            if let Some(first_r) = c_first {
                let mut last_r = first_r;
                for r in (first_r..sheet.row_count).rev() {
                    if !col.is_cell_empty(r) {
                        last_r = r;
                        break;
                    }
                }
                found = true;
                min_r = min_r.min(first_r);
                max_r = max_r.max(last_r);
                min_c = min_c.min(c);
                max_c = max_c.max(c);
            }
        }
        if let Some(st_col) = sheet.styles.get(c) {
            if let Some((sr0, sr1)) = st_col.row_bounds() {
                if sr0 < sheet.row_count {
                    let sr1 = sr1.min(sheet.row_count.saturating_sub(1));
                    found = true;
                    min_r = min_r.min(sr0);
                    max_r = max_r.max(sr1);
                    min_c = min_c.min(c);
                    max_c = max_c.max(c);
                }
            }
        }
    }

    for &(r_u32, c_u32) in sheet.formulas.keys() {
        let r = r_u32 as usize;
        let c = c_u32 as usize;
        if r < sheet.row_count && c < sheet.col_count() {
            found = true;
            min_r = min_r.min(r);
            max_r = max_r.max(r);
            min_c = min_c.min(c);
            max_c = max_c.max(c);
        }
    }

    // Birleştirilmiş hücrelerin sağ/alt uçlarını da kullanılan alana dahil et (A1:F1 gibi birleştirmeler kırpılmasın!)
    for &(mr0, mc0, mr1, mc1) in &sheet.merged_ranges {
        let r0 = (mr0 as usize).min(sheet.row_count.saturating_sub(1));
        let r1 = (mr1 as usize).min(sheet.row_count.saturating_sub(1));
        let c0 = (mc0 as usize).min(sheet.col_count().saturating_sub(1));
        let c1 = (mc1 as usize).min(sheet.col_count().saturating_sub(1));
        if sheet.row_count > 0 && sheet.col_count() > 0 {
            found = true;
            min_r = min_r.min(r0);
            max_r = max_r.max(r1);
            min_c = min_c.min(c0);
            max_c = max_c.max(c1);
        }
    }

    if found {
        Some((min_r, min_c, max_r, max_c))
    } else {
        None
    }
}

/// Kağıt boyutu, yönlendirme, kenar boşluğu ve üst/alt bilgi rezervine göre sayfa başına satır & sütun kapasitesini hesaplar.
pub fn compute_sheet_page_capacity(
    ps: &anvilgrid_core::PageSetup,
    opts: &ExcelPrintOptions,
    multi_sheet: bool,
) -> (usize, usize) {
    let (raw_w_mm, raw_h_mm) = match ps.paper_size {
        anvilgrid_core::PaperSize::A3 => (297.0_f32, 420.0_f32),
        anvilgrid_core::PaperSize::Letter => (215.9_f32, 279.4_f32),
        anvilgrid_core::PaperSize::A4 => (210.0_f32, 297.0_f32),
    };
    let (w_mm, h_mm) = if ps.landscape {
        (raw_h_mm, raw_w_mm)
    } else {
        (raw_w_mm, raw_h_mm)
    };
    let (mt_mm, mb_mm, ml_mm, mr_mm) = resolve_print_margins_mm(ps, opts);
    let usable_w_pt = ((w_mm - ml_mm - mr_mm) * 2.8346).max(160.0);
    let usable_h_pt = ((h_mm - mt_mm - mb_mm) * 2.8346).max(160.0);

    let mut reserve_h = 46.0_f32;
    if !opts.header_text.trim().is_empty() {
        reserve_h += 24.0;
    }
    if !opts.footer_text.trim().is_empty() {
        reserve_h += 24.0;
    }
    if opts.print_headers {
        reserve_h += 22.0;
    }
    if multi_sheet {
        reserve_h += 22.0;
    }
    let row_pitch_pt = if ps.landscape { 26.0_f32 } else { 26.5_f32 };
    let rpp = ((usable_h_pt - reserve_h).max(110.0) / row_pitch_pt)
        .round()
        .clamp(6.0, 80.0) as usize;

    let reserve_w = if opts.print_headers { 32.0_f32 } else { 0.0 };
    let col_pitch_pt = if ps.landscape { 96.0_f32 } else { 98.0_f32 };
    let cpp = ((usable_w_pt - reserve_w).max(140.0) / col_pitch_pt)
        .round()
        .clamp(2.0, 24.0) as usize;
    (rpp, cpp)
}

/// Çalışma kitabı ve yazdırma ayarlarına göre tüm baskı sayfalarını kesin olarak planlar.
/// Hem `draw_excel_live_print_preview` hem de `export_excel_print_html` bu planı kullanır.
/// 1M satırlık sayfalarda UI donmasını önlemek için `MAX_EXPORT_ROWS` ve `MAX_PRINT_PAGES` üst sınırlarını uygular.
pub fn build_excel_print_pages(
    wb: &Workbook,
    active_sheet_idx: usize,
    opts: &ExcelPrintOptions,
) -> Vec<ExcelPrintPagePlan> {
    build_excel_print_pages_with_limit(wb, active_sheet_idx, opts).0
}

/// Baskı sayfalarını güvenli üst sınırlarla (`MAX_PRINT_PAGES`, `MAX_EXPORT_ROWS`) planlar ve
/// kırpılma olup olmadığını (`truncated: bool`) döndürür.
pub fn build_excel_print_pages_with_limit(
    wb: &Workbook,
    active_sheet_idx: usize,
    opts: &ExcelPrintOptions,
) -> (Vec<ExcelPrintPagePlan>, bool) {
    let target_sheets: Vec<usize> = match &opts.scope {
        ExcelPrintScope::EntireWorkbook => (0..wb.sheets.len()).collect(),
        ExcelPrintScope::SelectedSheets(list) => {
            let valid: Vec<usize> = list
                .iter()
                .copied()
                .filter(|&i| i < wb.sheets.len())
                .collect();
            if valid.is_empty() {
                vec![active_sheet_idx.min(wb.sheets.len().saturating_sub(1))]
            } else {
                valid
            }
        }
        ExcelPrintScope::ActiveSheet
        | ExcelPrintScope::Selection(_)
        | ExcelPrintScope::SelectionRows { .. } => {
            vec![active_sheet_idx.min(wb.sheets.len().saturating_sub(1))]
        }
    };

    let multi_sheet = target_sheets.len() > 1;
    let mut all_pages: Vec<ExcelPrintPagePlan> = Vec::new();
    let mut global_page = 1usize;
    let mut total_planned_rows = 0usize;
    let mut truncated = false;

    for &s_idx in &target_sheets {
        if all_pages.len() >= MAX_PRINT_PAGES || total_planned_rows >= MAX_EXPORT_ROWS {
            truncated = true;
            break;
        }
        let sheet = &wb.sheets[s_idx];
        let ps = &sheet.page_setup;
        let col_count = sheet.col_count().max(1);
        let default_cols = if ps.landscape { 10 } else { 7 };

        let (pa_r0, pa_c0, pa_r1, pa_c1, is_blank_sheet, explicit_rows) = match &opts.scope {
            ExcelPrintScope::Selection((r0, c0, r1, c1)) => (
                *r0,
                (*c0).min(col_count - 1),
                *r1,
                (*c1).min(col_count - 1),
                false,
                None,
            ),
            ExcelPrintScope::SelectionRows { phys_rows, c0, c1 } => (
                0,
                (*c0).min(col_count - 1),
                0,
                (*c1).min(col_count - 1),
                false,
                Some(phys_rows.clone()),
            ),
            _ => match sheet.effective_print_area() {
                Some((r0, c0, r1, c1)) => (
                    r0,
                    c0.min(col_count - 1),
                    r1,
                    c1.min(col_count - 1),
                    false,
                    None,
                ),
                None => match compute_sheet_used_bounds(sheet) {
                    Some((_mr0, _mc0, mr1, mc1)) => (0, 0, mr1, mc1.min(col_count - 1), false, None),
                    None => (0, 0, 0, default_cols.min(col_count) - 1, true, None),
                },
            },
        };

        let vis_cols: Vec<usize> = (pa_c0..=pa_c1)
            .filter(|&c| c < col_count && (!opts.visible_only || !sheet.is_col_hidden(c)))
            .collect();

        if is_blank_sheet {
            all_pages.push(ExcelPrintPagePlan {
                global_page_num: global_page,
                sheet_idx: s_idx,
                sheet_name: sheet.name.clone(),
                page_in_sheet: 1,
                total_in_sheet: 1,
                vis_cols,
                phys_rows: Vec::new(),
                has_repeated_header: false,
            });
            global_page += 1;
            continue;
        }

        let remaining_row_budget = MAX_EXPORT_ROWS.saturating_sub(total_planned_rows);
        let mut sheet_phys_rows: Vec<usize> = Vec::new();
        if let Some(exp) = explicit_rows {
            for pr in exp {
                if pr < sheet.row_count && (!opts.visible_only || !sheet.is_row_hidden(pr)) {
                    if sheet_phys_rows.len() >= remaining_row_budget {
                        truncated = true;
                        break;
                    }
                    sheet_phys_rows.push(pr);
                }
            }
        } else {
            let vis_total = if opts.visible_only {
                sheet.filter.visible_row_count(sheet.row_count)
            } else {
                sheet.row_count
            };
            for vr in 0..vis_total {
                let pr = if opts.visible_only {
                    match sheet.filter.physical_row(vr) {
                        Some(p) => p,
                        None => continue,
                    }
                } else {
                    vr
                };
                if pr < pa_r0 {
                    continue;
                }
                if pr > pa_r1 {
                    if !opts.visible_only || !sheet.filter.has_active_rules() {
                        break;
                    }
                    continue;
                }
                if opts.visible_only && sheet.is_row_hidden(pr) {
                    continue;
                }
                if sheet_phys_rows.len() >= remaining_row_budget {
                    truncated = true;
                    break;
                }
                sheet_phys_rows.push(pr);
            }
        }
        total_planned_rows += sheet_phys_rows.len();

        if sheet_phys_rows.is_empty() {
            all_pages.push(ExcelPrintPagePlan {
                global_page_num: global_page,
                sheet_idx: s_idx,
                sheet_name: sheet.name.clone(),
                page_in_sheet: 1,
                total_in_sheet: 1,
                vis_cols,
                phys_rows: Vec::new(),
                has_repeated_header: false,
            });
            global_page += 1;
            continue;
        }

        let (dyn_rpp, dyn_cpp) = compute_sheet_page_capacity(ps, opts, multi_sheet);
        let rpp = if opts.scaling == ExcelPrintScaling::FitSheetOnePage {
            sheet_phys_rows.len().max(1)
        } else if opts.rows_per_page > 0 {
            opts.rows_per_page
        } else {
            dyn_rpp
        };

        let row_breaks: BTreeSet<usize> = if opts.scaling == ExcelPrintScaling::FitSheetOnePage {
            BTreeSet::new()
        } else {
            sheet.manual_row_breaks.iter().map(|&r| r as usize).collect()
        };

        let mut chunks: Vec<(Vec<usize>, bool)> = Vec::new();
        if row_breaks.is_empty() && sheet_phys_rows.len() <= rpp {
            chunks.push((sheet_phys_rows, false));
        } else if opts.repeat_header_row && rpp >= 2 {
            let header_r = sheet_phys_rows[0];
            let mut cur: Vec<usize> = Vec::new();
            let mut is_first_page = true;
            for (idx, &pr) in sheet_phys_rows.iter().enumerate() {
                let manual_break = idx > 0 && row_breaks.contains(&pr) && !cur.is_empty();
                let limit_hit = cur.len() >= rpp;
                if (manual_break || limit_hit) && !cur.is_empty() {
                    chunks.push((std::mem::take(&mut cur), !is_first_page));
                    is_first_page = false;
                    if pr != header_r {
                        cur.push(header_r);
                    }
                }
                cur.push(pr);
            }
            if !cur.is_empty() {
                chunks.push((cur, !is_first_page));
            }
        } else {
            let mut cur: Vec<usize> = Vec::new();
            for (idx, &pr) in sheet_phys_rows.iter().enumerate() {
                let manual_break = idx > 0 && row_breaks.contains(&pr) && !cur.is_empty();
                if (manual_break || cur.len() >= rpp) && !cur.is_empty() {
                    chunks.push((std::mem::take(&mut cur), false));
                }
                cur.push(pr);
            }
            if !cur.is_empty() {
                chunks.push((cur, false));
            }
        }

        let col_breaks: BTreeSet<usize> = match opts.scaling {
            ExcelPrintScaling::NoScaling => {
                sheet.manual_col_breaks.iter().map(|&c| c as usize).collect()
            }
            ExcelPrintScaling::FitAllColumnsOnePage | ExcelPrintScaling::FitSheetOnePage => {
                BTreeSet::new()
            }
        };

        let col_chunks: Vec<Vec<usize>> = match opts.scaling {
            ExcelPrintScaling::NoScaling => {
                let cols_per_page = dyn_cpp;
                if col_breaks.is_empty() {
                    if vis_cols.len() > cols_per_page {
                        vis_cols.chunks(cols_per_page).map(|c| c.to_vec()).collect()
                    } else {
                        vec![vis_cols.clone()]
                    }
                } else {
                    let mut out_cols: Vec<Vec<usize>> = Vec::new();
                    let mut cur: Vec<usize> = Vec::new();
                    for (idx, &c) in vis_cols.iter().enumerate() {
                        let manual_break = idx > 0 && col_breaks.contains(&c) && !cur.is_empty();
                        if (manual_break || cur.len() >= cols_per_page) && !cur.is_empty() {
                            out_cols.push(std::mem::take(&mut cur));
                        }
                        cur.push(c);
                    }
                    if !cur.is_empty() {
                        out_cols.push(cur);
                    }
                    if out_cols.is_empty() {
                        out_cols.push(Vec::new());
                    }
                    out_cols
                }
            }
            ExcelPrintScaling::FitAllColumnsOnePage | ExcelPrintScaling::FitSheetOnePage => {
                vec![vis_cols.clone()]
            }
        };

        let sheet_start_idx = all_pages.len();
        let mut sheet_page_i = 0usize;
        'sheet_pages: for col_slice in &col_chunks {
            for (rows, rep_hdr) in &chunks {
                if all_pages.len() >= MAX_PRINT_PAGES {
                    truncated = true;
                    break 'sheet_pages;
                }
                sheet_page_i += 1;
                all_pages.push(ExcelPrintPagePlan {
                    global_page_num: global_page,
                    sheet_idx: s_idx,
                    sheet_name: sheet.name.clone(),
                    page_in_sheet: sheet_page_i,
                    total_in_sheet: 0,
                    vis_cols: col_slice.clone(),
                    phys_rows: rows.clone(),
                    has_repeated_header: *rep_hdr,
                });
                global_page += 1;
            }
        }
        let actual_in_sheet = sheet_page_i.max(1);
        for pg in &mut all_pages[sheet_start_idx..] {
            pg.total_in_sheet = actual_in_sheet;
        }
    }

    if all_pages.is_empty() {
        let s_idx = active_sheet_idx.min(wb.sheets.len().saturating_sub(1));
        all_pages.push(ExcelPrintPagePlan {
            global_page_num: 1,
            sheet_idx: s_idx,
            sheet_name: wb.sheets[s_idx].name.clone(),
            page_in_sheet: 1,
            total_in_sheet: 1,
            vis_cols: (0..7.min(wb.sheets[s_idx].col_count().max(1))).collect(),
            phys_rows: Vec::new(),
            has_repeated_header: false,
        });
    }
    (all_pages, truncated)
}

pub fn export_sheet_html(
    wb: &Workbook,
    sheet_idx: usize,
    path: &Path,
    visible_only: bool,
) -> Result<usize, IoError> {
    let ps = &wb.sheets[sheet_idx].page_setup;
    let opts = ExcelPrintOptions {
        scope: ExcelPrintScope::ActiveSheet,
        scaling: if ps.fit_to_width {
            ExcelPrintScaling::FitAllColumnsOnePage
        } else {
            ExcelPrintScaling::NoScaling
        },
        visible_only,
        print_gridlines: ps.print_gridlines,
        print_headers: false,
        repeat_header_row: true,
        black_and_white: false,
        header_text: String::new(),
        footer_text: String::new(),
        auto_print: false,
        selected_pages: None,
        rows_per_page: 0,
        copies: 1,
        printer_name: String::new(),
        custom_margins_mm: None,
    };
    export_excel_print_html(wb, sheet_idx, path, &opts)
}

/// Tam yazdırma seçenekleriyle (Etkin Sayfa / Tüm Kitap / Seçim / Çoklu Çalışma Sayfası,
/// Sayfa Aralığı / Çoklu Sayfa Seçimi `1, 3, 5-8`, A-B-1-2 başlıklar, 1. satır yineleme, siyah-beyaz,
/// üst/alt bilgi, otomatik `window.print()`) baskıya hazır HTML üretir.
pub fn export_excel_print_html(
    wb: &Workbook,
    sheet_idx: usize,
    path: &Path,
    opts: &ExcelPrintOptions,
) -> Result<usize, IoError> {
    crate::atomic_write_file(path, |tmp_path| {
        export_excel_print_html_to_file(wb, sheet_idx, tmp_path, opts)
    })
}

fn export_excel_print_html_to_file(
    wb: &Workbook,
    sheet_idx: usize,
    path: &Path,
    opts: &ExcelPrintOptions,
) -> Result<usize, IoError> {
    let (all_pages, truncated) = build_excel_print_pages_with_limit(wb, sheet_idx, opts);
    let total_plan_pages = all_pages.len();
    let selected_set: Option<BTreeSet<usize>> = opts
        .selected_pages
        .as_ref()
        .map(|v| v.iter().copied().collect());
    let pages_to_emit: Vec<&ExcelPrintPagePlan> = all_pages
        .iter()
        .filter(|pg| {
            selected_set
                .as_ref()
                .map(|set| set.contains(&pg.global_page_num))
                .unwrap_or(true)
        })
        .collect();

    let file = File::create(path)?;
    let mut w = BufWriter::with_capacity(64 * 1024, file);

    // Çoklu sayfa / seçili sayfalarda başlık ve varsayılan kağıt ayarını ilk basılacak sayfadan al!
    let primary_sheet_idx = pages_to_emit
        .first()
        .map(|p| p.sheet_idx)
        .unwrap_or(sheet_idx)
        .min(wb.sheets.len().saturating_sub(1));
    let primary_sheet = &wb.sheets[primary_sheet_idx];
    let title = escape_html(&primary_sheet.name);
    let ps = &primary_sheet.page_setup;
    let orient = if ps.landscape { "landscape" } else { "portrait" };
    let paper = ps.paper_size.css_name();
    let (mt_mm, mb_mm, ml_mm, mr_mm) = resolve_print_margins_mm(ps, opts);
    let page_margin_css = format!("{mt_mm:.1}mm {mr_mm:.1}mm {mb_mm:.1}mm {ml_mm:.1}mm");
    let table_width = match opts.scaling {
        ExcelPrintScaling::NoScaling => "auto",
        ExcelPrintScaling::FitAllColumnsOnePage | ExcelPrintScaling::FitSheetOnePage => "100%",
    };
    let max_cols_emitted = pages_to_emit
        .iter()
        .map(|p| p.vis_cols.len())
        .max()
        .unwrap_or(1);
    let table_font = match opts.scaling {
        ExcelPrintScaling::FitSheetOnePage => {
            let max_rows = pages_to_emit
                .iter()
                .map(|p| p.phys_rows.len())
                .max()
                .unwrap_or(1);
            if max_rows > 55 || max_cols_emitted > 14 {
                "8px"
            } else if max_rows > 35 || max_cols_emitted > 10 {
                "9.2px"
            } else {
                "10.5px"
            }
        }
        ExcelPrintScaling::FitAllColumnsOnePage => {
            if max_cols_emitted > 14 {
                "8.5px"
            } else if max_cols_emitted > 9 {
                "10px"
            } else {
                "11.5px"
            }
        }
        ExcelPrintScaling::NoScaling => "11.5px",
    };
    let cell_pad = match opts.scaling {
        ExcelPrintScaling::FitSheetOnePage => "2px 4px",
        ExcelPrintScaling::FitAllColumnsOnePage if max_cols_emitted > 10 => "3px 5px",
        _ => "3px 7px",
    };
    let cell_wrap = match opts.scaling {
        ExcelPrintScaling::NoScaling => "pre-wrap",
        ExcelPrintScaling::FitAllColumnsOnePage | ExcelPrintScaling::FitSheetOnePage => "pre-wrap",
    };
    let table_layout = match opts.scaling {
        ExcelPrintScaling::NoScaling => "auto",
        ExcelPrintScaling::FitAllColumnsOnePage | ExcelPrintScaling::FitSheetOnePage => "auto",
    };
    let copies = opts.copies.clamp(1, 99);
    let page_badge = match &opts.selected_pages {
        Some(sel) if !sel.is_empty() => format!(
            "Seçili Sayfalar: {} ({}/{})",
            format_page_selection(sel),
            pages_to_emit.len(),
            total_plan_pages
        ),
        _ => format!("{} Sayfa", pages_to_emit.len()),
    };
    let copy_badge = if copies > 1 {
        format!(" · {} Kopya", copies)
    } else {
        String::new()
    };
    let printer_badge = if !opts.printer_name.trim().is_empty() {
        format!(" · Yazıcı: {}", escape_html(opts.printer_name.trim()))
    } else {
        String::new()
    };
    let setup_badge = format!(
        "{} · {} · Kenar: {} · {}{}{}",
        ps.paper_size.label(),
        if ps.landscape { "Yatay" } else { "Dikey" },
        ps.margin_preset.label(),
        page_badge,
        copy_badge,
        printer_badge
    );
    // Çoklu çalışma sayfası baskısında her sayfanın kendi Dikey/Yatay/Kağıt/Kenar/Kılavuz ayarı için isimli @page kuralları
    let mut per_sheet_page_css = String::new();
    let distinct_sheets: BTreeSet<usize> = pages_to_emit.iter().map(|p| p.sheet_idx).collect();
    for &si in &distinct_sheets {
        let sps = &wb.sheets[si].page_setup;
        let so = if sps.landscape { "landscape" } else { "portrait" };
        let use_gl = if distinct_sheets.len() > 1 {
            sps.print_gridlines
        } else {
            opts.print_gridlines
        };
        let gl_border = if use_gl {
            "1px solid #d4d8dd"
        } else {
            "1px solid transparent"
        };
        let (smt, smb, sml, smr) = if distinct_sheets.len() > 1 {
            sps.effective_margins_mm()
        } else {
            resolve_print_margins_mm(sps, opts)
        };
        per_sheet_page_css.push_str(&format!(
            "  @page sheet_{si} {{ size: {} {}; margin: {smt:.1}mm {smr:.1}mm {smb:.1}mm {sml:.1}mm; }}\n  section[data-sheet=\"{si}\"] {{ page: sheet_{si}; }}\n  section[data-sheet=\"{si}\"] td, section[data-sheet=\"{si}\"] th {{ border: {gl_border}; }}\n",
            sps.paper_size.css_name(),
            so,
        ));
    }
    let default_border = if opts.print_gridlines {
        "1px solid #d4d8dd"
    } else {
        "1px solid transparent"
    };
    let fit_one_page_flag = opts.scaling == ExcelPrintScaling::FitSheetOnePage;
    let (fit_w_mm, fit_h_mm) = match ps.paper_size {
        anvilgrid_core::PaperSize::A3 => (297.0_f32, 420.0_f32),
        anvilgrid_core::PaperSize::Letter => (215.9_f32, 279.4_f32),
        anvilgrid_core::PaperSize::A4 => (210.0_f32, 297.0_f32),
    };
    let (fit_pw, fit_ph) = if ps.landscape {
        (fit_h_mm, fit_w_mm)
    } else {
        (fit_w_mm, fit_h_mm)
    };
    let usable_px_w = ((fit_pw - ml_mm - mr_mm) * 3.7795).max(320.0);
    let usable_px_h = ((fit_ph - mt_mm - mb_mm) * 3.7795).max(320.0);

    writeln!(
        w,
        r#"<!DOCTYPE html>
<html lang="tr">
<head>
<meta charset="UTF-8">
<title>{title} — AnvilGrid Yazdır</title>
<style>
  @page {{ size: {paper} {orient}; margin: {page_margin_css}; }}
{per_sheet_page_css}  * {{ -webkit-print-color-adjust: exact !important; print-color-adjust: exact !important; box-sizing: border-box; }}
  body {{ font-family: 'Segoe UI', Calibri, Arial, sans-serif; margin: 18px; color: #1b1b1b; background: #fff; }}
  .toolbar {{ display: flex; justify-content: space-between; align-items: center; margin-bottom: 12px; padding: 8px 14px; background: #f3f6f4; border: 1px solid #d4dfd8; border-radius: 8px; }}
  .toolbar h1 {{ font-size: 15px; margin: 0; color: #107C41; }}
  .badge {{ font-size: 12px; color: #52606d; margin-left: 10px; font-weight: 500; }}
  .btn {{ background: #107C41; color: #fff; border: none; padding: 7px 14px; border-radius: 6px; cursor: pointer; font-weight: 600; }}
  .btn:hover {{ background: #0d6234; }}
  .print-hdr {{ font-size: 11px; color: #475569; text-align: right; margin-bottom: 5px; border-bottom: 1px solid #e2e8f0; padding-bottom: 3px; }}
  .print-ftr {{ font-size: 10.5px; color: #64748b; text-align: center; margin-top: 6px; border-top: 1px solid #e2e8f0; padding-top: 3px; }}
  .page-sheet {{ margin-bottom: 16px; }}
  .page-break {{ page-break-before: always; break-before: page; }}
  .sheet-title {{ font-size: 12.5px; font-weight: 700; color: #107C41; margin: 3px 0 5px 0; }}
  table {{ border-collapse: collapse; width: {table_width}; table-layout: {table_layout}; font-size: {table_font}; }}
  thead {{ display: table-header-group; }}
  td, th {{ border: {default_border}; padding: {cell_pad}; white-space: {cell_wrap}; overflow-wrap: anywhere; line-height: 1.25; }}
  th.xl-hdr {{ background: #f1f5f9; color: #334155; font-weight: 600; text-align: center; border: 1px solid #cbd5e1 !important; white-space: nowrap; }}
  .sheet-images {{ display: flex; flex-wrap: wrap; gap: 12px; margin-top: 10px; align-items: flex-start; }}
  .sheet-img {{ margin: 0; padding: 4px; border: 1px solid #e2e8f0; border-radius: 4px; background: #fff; page-break-inside: avoid; break-inside: avoid; }}
  .sheet-img img {{ display: block; max-width: 100%; height: auto; }}
  @media print {{
    .toolbar {{ display: none !important; }}
    body {{ margin: 0; }}
    .page-sheet {{ margin-bottom: 0; }}
    tr {{ page-break-inside: avoid; break-inside: avoid; }}
  }}
</style>
</head>
<body>
<div class="toolbar">
  <div><h1 style="display:inline;">AnvilGrid Yazdır — {title}</h1><span class="badge">{setup_badge}</span></div>
  <button class="btn" onclick="window.print()">Yazdır / PDF Olarak Kaydet</button>
</div>"#
    )?;
    if truncated {
        writeln!(
            w,
            "<div class=\"truncation-note\" style=\"margin-bottom:10px;padding:8px 12px;background:#fef3c7;border:1px solid #f59e0b;border-radius:6px;font-size:12px;color:#92400e;\">Not: Büyük çalışma kitabı güvenlik sınırı nedeniyle en fazla {} sayfa / {} satır ile sınırlandırıldı.</div>",
            MAX_PRINT_PAGES, MAX_EXPORT_ROWS
        )?;
    }

    let mut total_rows_written = 0usize;
    let mut cell_buf = String::with_capacity(64);
    let mut cf_caches: std::collections::HashMap<usize, CondFormatCache> =
        std::collections::HashMap::new();

    let multi_sheet = distinct_sheets.len() > 1;
    let mut emit_seq = 0usize;
    let mut total_images_emitted = 0usize;
    let mut total_image_bytes_emitted = 0usize;

    for copy_i in 0..copies {
      let mut emitted_image_sheets: std::collections::HashSet<usize> =
          std::collections::HashSet::new();
      for page in &pages_to_emit {
        let sheet = &wb.sheets[page.sheet_idx];
        if !sheet.cond_formats.is_empty() && !cf_caches.contains_key(&page.sheet_idx) {
            cf_caches.insert(
                page.sheet_idx,
                CondFormatCache::build(sheet, &wb.string_pool, &wb.style_table),
            );
        }
        let cf_cache = cf_caches.get(&page.sheet_idx);

        let cls = if emit_seq > 0 {
            "page-sheet page-break"
        } else {
            "page-sheet"
        };
        emit_seq += 1;
        writeln!(
            w,
            "<section class=\"{}\" data-page=\"{}\" data-sheet=\"{}\" data-copy=\"{}\">",
            cls,
            page.global_page_num,
            page.sheet_idx,
            copy_i + 1
        )?;

        if !opts.header_text.trim().is_empty() {
            writeln!(
                w,
                "<div class=\"print-hdr\">{}</div>",
                escape_html(opts.header_text.trim())
            )?;
        }
        if multi_sheet {
            writeln!(
                w,
                "<div class=\"sheet-title\">{} (Sayfa {} / {})</div>",
                escape_html(&page.sheet_name),
                page.page_in_sheet,
                page.total_in_sheet
            )?;
        }

        // Boş sayfa + kılavuz çizgisi açıksa önizlemeyle birebir uyumlu boş kılavuz satırları yaz
        let use_page_gl = if multi_sheet {
            sheet.page_setup.print_gridlines
        } else {
            opts.print_gridlines
        };

        // Birleştirilmiş hücreleri bu sayfanın kesin (r_pos, c_pos) dilimine kırparak tablo kaymasını %100 önle!
        let row_len = page.phys_rows.len();
        let col_len = page.vis_cols.len();
        let mut rendered_skip: std::collections::HashSet<(usize, usize)> =
            std::collections::HashSet::new();

        let write_row_cells = |w: &mut BufWriter<File>,
                               r_pos: usize,
                               pr: usize,
                               rendered_skip: &mut std::collections::HashSet<(usize, usize)>,
                               cell_buf: &mut String|
         -> Result<(), IoError> {
            writeln!(w, "<tr>")?;
            if opts.print_headers {
                write!(w, "<th class=\"xl-hdr\">{}</th>", pr + 1)?;
            }
            for (c_pos, &c) in page.vis_cols.iter().enumerate() {
                if rendered_skip.contains(&(r_pos, c_pos)) {
                    continue;
                }
                let mut span_attr = String::new();
                let mut src_r = pr;
                let mut src_c = c;
                if let Some((mr0, mc0, mr1, mc1)) = sheet.find_merge(pr, c) {
                    let mr0 = mr0 as usize;
                    let mc0 = mc0 as usize;
                    let mr1 = mr1 as usize;
                    let mc1 = mc1 as usize;
                    // Yatay yayılım: bu sayfa diliminde [mc0..=mc1] içinde kalan ardışık sütun sayısı
                    let mut cs = 1usize;
                    while c_pos + cs < col_len {
                        let nc = page.vis_cols[c_pos + cs];
                        if nc >= mc0 && nc <= mc1 {
                            cs += 1;
                        } else {
                            break;
                        }
                    }
                    // Dikey yayılım: yinelenen başlık satırında (r_pos == 0 && has_repeated_header)
                    // asla veri satırlarına taşma yapma!
                    let mut rs = 1usize;
                    if !(r_pos == 0 && page.has_repeated_header) {
                        while r_pos + rs < row_len {
                            let nr = page.phys_rows[r_pos + rs];
                            if nr >= mr0 && nr <= mr1 {
                                rs += 1;
                            } else {
                                break;
                            }
                        }
                    }
                    for dr in 0..rs {
                        for dc in 0..cs {
                            if dr != 0 || dc != 0 {
                                rendered_skip.insert((r_pos + dr, c_pos + dc));
                            }
                        }
                    }
                    if rs > 1 {
                        span_attr.push_str(&format!(" rowspan=\"{}\"", rs));
                    }
                    if cs > 1 {
                        span_attr.push_str(&format!(" colspan=\"{}\"", cs));
                    }
                    // Bölünmüş birleştirmede bu sayfadaki ilk görünür parça kaynak değer/stili gösterir
                    src_r = mr0;
                    src_c = mc0;
                }

                sheet.format_cell_into(src_r, src_c, &wb.string_pool, &wb.style_table, cell_buf);
                let sid = sheet.get_style_id(src_r, src_c);
                let st = wb.style_table.get(sid);

                let mut bg = st.bg_color;
                let mut fg = st.font_color;
                if let Some(cache) = cf_cache {
                    let num_val = sheet.columns.get(src_c).and_then(|col| col.get_numeric(src_r));
                    let vis = cache.evaluate_cell(sheet, src_r, src_c, num_val, cell_buf);
                    if vis.bg_color.is_some() {
                        bg = vis.bg_color;
                    }
                    if vis.text_color.is_some() {
                        fg = vis.text_color;
                    }
                }

                let mut css = String::new();
                if opts.black_and_white {
                    // Vektör keskinliğini koruyan saf gri tonlama (Chromium bitmap rasterizasyonu yapmaz!)
                    if let Some(bgc) = bg {
                        let lum = ((bgc.r as u16 * 3 + bgc.g as u16 * 6 + bgc.b as u16) / 10) as u8;
                        let soft = lum.max(228);
                        css.push_str(&format!("background:#{:02X}{:02X}{:02X};", soft, soft, soft));
                    }
                    css.push_str("color:#111111;");
                } else {
                    if let Some(bgc) = bg {
                        css.push_str(&format!(
                            "background:#{:02X}{:02X}{:02X};",
                            bgc.r, bgc.g, bgc.b
                        ));
                    }
                    if let Some(fgc) = fg {
                        css.push_str(&format!("color:#{:02X}{:02X}{:02X};", fgc.r, fgc.g, fgc.b));
                    }
                }
                if st.bold {
                    css.push_str("font-weight:700;");
                }
                if st.italic {
                    css.push_str("font-style:italic;");
                }
                if st.underline {
                    css.push_str("text-decoration:underline;");
                }
                let is_num = sheet
                    .columns
                    .get(src_c)
                    .and_then(|col| col.get_numeric(src_r))
                    .is_some();
                match st.h_align {
                    HAlign::Center => css.push_str("text-align:center;"),
                    HAlign::Right => css.push_str("text-align:right;"),
                    HAlign::Left => css.push_str("text-align:left;"),
                    HAlign::General if is_num => css.push_str("text-align:right;"),
                    _ => {}
                }
                if st.borders.any() {
                    let bc = if opts.black_and_white {
                        "#222".to_string()
                    } else {
                        st.borders
                            .color
                            .map(|c| format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b))
                            .unwrap_or_else(|| "#222".to_string())
                    };
                    for (side, line) in [
                        ("top", st.borders.top),
                        ("bottom", st.borders.bottom),
                        ("left", st.borders.left),
                        ("right", st.borders.right),
                    ] {
                        if let Some(spec) = border_css(line, &bc) {
                            css.push_str(&format!("border-{}:{} !important;", side, spec));
                        }
                    }
                }

                let style_attr = if css.is_empty() {
                    String::new()
                } else {
                    format!(" style=\"{}\"", css)
                };
                write!(w, "<td{span_attr}{style_attr}>{}</td>", escape_html(cell_buf))?;
            }
            writeln!(w, "</tr>")?;
            Ok(())
        };

        // 1. satır yineleme etkinse başlık satırını `<thead>` içine koy (tarayıcı taşmasında dahi başlık tekrarlanır!)
        let header_row_in_thead =
            opts.repeat_header_row && !page.phys_rows.is_empty() && (page.has_repeated_header || page.total_in_sheet > 1);

        writeln!(w, "<table>")?;
        if opts.print_headers || header_row_in_thead {
            writeln!(w, "<thead>")?;
            if opts.print_headers {
                writeln!(w, "<tr><th class=\"xl-hdr\"></th>")?;
                for &c in &page.vis_cols {
                    write!(
                        w,
                        "<th class=\"xl-hdr\">{}</th>",
                        anvilgrid_core::col_index_to_letters(c)
                    )?;
                }
                writeln!(w, "</tr>")?;
            }
            if header_row_in_thead {
                let pr0 = page.phys_rows[0];
                write_row_cells(&mut w, 0, pr0, &mut rendered_skip, &mut cell_buf)?;
                total_rows_written += 1;
            }
            writeln!(w, "</thead>")?;
        }

        writeln!(w, "<tbody>")?;
        if page.phys_rows.is_empty() {
            if use_page_gl {
                let blank_rows = if sheet.page_setup.landscape { 12 } else { 18 };
                for ri in 0..blank_rows {
                    writeln!(w, "<tr>")?;
                    if opts.print_headers {
                        write!(w, "<th class=\"xl-hdr\">{}</th>", ri + 1)?;
                    }
                    for _ in &page.vis_cols {
                        write!(w, "<td>&nbsp;</td>")?;
                    }
                    writeln!(w, "</tr>")?;
                }
            }
        } else {
            let start_pos = if header_row_in_thead { 1 } else { 0 };
            for (offset, &pr) in page.phys_rows[start_pos..].iter().enumerate() {
                let r_pos = start_pos + offset;
                write_row_cells(&mut w, r_pos, pr, &mut rendered_skip, &mut cell_buf)?;
                total_rows_written += 1;
            }
        }
        writeln!(w, "</tbody></table>")?;

        if !sheet.images.is_empty() && emitted_image_sheets.insert(page.sheet_idx) {
            let mut opened_wrap = false;
            for img in &sheet.images {
                if total_images_emitted >= MAX_HTML_EMBEDDED_IMAGES {
                    break;
                }
                if img.bytes.is_empty() || img.bytes.len() > MAX_HTML_IMAGE_BYTES {
                    continue;
                }
                if total_image_bytes_emitted.saturating_add(img.bytes.len())
                    > MAX_HTML_TOTAL_IMAGE_BYTES
                {
                    continue;
                }
                let Some(mime) = html_image_mime(&img.ext, &img.bytes) else {
                    continue;
                };
                if !opened_wrap {
                    writeln!(w, "<div class=\"sheet-images\">")?;
                    opened_wrap = true;
                }
                let b64 = base64::engine::general_purpose::STANDARD.encode(&img.bytes);
                let alt = escape_html(&img.name);
                let w_px = img.width_px.clamp(16, 1200);
                writeln!(
                    w,
                    "<figure class=\"sheet-img\"><img src=\"data:{mime};base64,{b64}\" alt=\"{alt}\" style=\"width:{w_px}px;max-width:100%;height:auto;\"/></figure>"
                )?;
                total_images_emitted += 1;
                total_image_bytes_emitted += img.bytes.len();
            }
            if opened_wrap {
                writeln!(w, "</div>")?;
            }
        }

        let footer_txt = opts.footer_text.trim();
        let page_num_footer = if total_plan_pages > 1 {
            format!("Sayfa {} / {}", page.global_page_num, total_plan_pages)
        } else {
            String::new()
        };
        let combined_footer = match (footer_txt.is_empty(), page_num_footer.is_empty()) {
            (false, false) => format!("{} — {}", footer_txt, page_num_footer),
            (false, true) => footer_txt.to_string(),
            (true, false) => page_num_footer,
            (true, true) => String::new(),
        };
        if !combined_footer.is_empty() {
            writeln!(
                w,
                "<div class=\"print-ftr\">{}</div>",
                escape_html(&combined_footer)
            )?;
        }
        writeln!(w, "</section>")?;
      }
    }

    if fit_one_page_flag {
        writeln!(
            w,
            "<script>(function(){{function fit(){{var maxW={:.1},maxH={:.1};document.querySelectorAll('section.page-sheet').forEach(function(s){{s.style.zoom='1';var w=s.scrollWidth||1,h=s.scrollHeight||1;var k=Math.min(1,maxW/w,maxH/h);if(k<0.99){{s.style.zoom=k.toFixed(3);}}}});}}window.addEventListener('load',fit);window.addEventListener('beforeprint',fit);}})();</script>",
            usable_px_w, usable_px_h
        )?;
    }

    if opts.auto_print {
        writeln!(
            w,
            "<script>window.addEventListener('load', function() {{ setTimeout(function() {{ window.print(); }}, 250); }});</script>"
        )?;
    }
    writeln!(w, "</body>\n</html>")?;
    w.flush()?;
    let file = w.into_inner().map_err(|e| IoError::Io(e.into_error()))?;
    file.sync_all()?;
    Ok(total_rows_written)
}

fn border_css(line: BorderLine, color: &str) -> Option<String> {
    match line {
        BorderLine::None => None,
        BorderLine::Thin => Some(format!("1px solid {color}")),
        BorderLine::Medium => Some(format!("2px solid {color}")),
        BorderLine::Thick => Some(format!("3px solid {color}")),
        BorderLine::Double => Some(format!("3px double {color}")),
    }
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

fn html_image_mime(ext: &str, bytes: &[u8]) -> Option<&'static str> {
    if let Some(sniffed) = crate::xlsx_reader::sniff_image_ext_from_bytes(bytes) {
        return match sniffed {
            "png" => Some("image/png"),
            "jpg" | "jpeg" | "jfif" => Some("image/jpeg"),
            "gif" => Some("image/gif"),
            "webp" => Some("image/webp"),
            "bmp" => Some("image/bmp"),
            "ico" => Some("image/x-icon"),
            _ => None, // TIFF vb. tarayıcıda standart <img> desteği yoktur
        };
    }
    let _ = ext;
    None
}
