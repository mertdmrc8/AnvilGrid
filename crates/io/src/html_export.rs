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

use anvilgrid_core::{BorderLine, ColumnData, CondFormatCache, HAlign, Sheet, Workbook};

use crate::IoError;

/// Excel Yazdırma kapsamı (`Etkin Sayfa` / `Tüm Çalışma Kitabı` / `Seçim` / `Seçili Çalışma Sayfaları`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExcelPrintScope {
    ActiveSheet,
    EntireWorkbook,
    Selection((usize, usize, usize, usize)),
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
        }
    }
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
            if !st_col.is_empty() {
                let mut first_styled = None;
                for r in 0..sheet.row_count {
                    if st_col.get(r) != 0 {
                        first_styled = Some(r);
                        break;
                    }
                }
                if let Some(sr0) = first_styled {
                    let mut sr1 = sr0;
                    for r in (sr0..sheet.row_count).rev() {
                        if st_col.get(r) != 0 {
                            sr1 = r;
                            break;
                        }
                    }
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

    if found {
        Some((min_r, min_c, max_r, max_c))
    } else {
        None
    }
}

/// Çalışma kitabı ve yazdırma ayarlarına göre tüm baskı sayfalarını kesin olarak planlar.
/// Hem `draw_excel_live_print_preview` hem de `export_excel_print_html` bu planı kullanır.
pub fn build_excel_print_pages(
    wb: &Workbook,
    active_sheet_idx: usize,
    opts: &ExcelPrintOptions,
) -> Vec<ExcelPrintPagePlan> {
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
        ExcelPrintScope::ActiveSheet | ExcelPrintScope::Selection(_) => {
            vec![active_sheet_idx.min(wb.sheets.len().saturating_sub(1))]
        }
    };

    let mut all_pages: Vec<ExcelPrintPagePlan> = Vec::new();
    let mut global_page = 1usize;

    for &s_idx in &target_sheets {
        let sheet = &wb.sheets[s_idx];
        let ps = &sheet.page_setup;
        let col_count = sheet.col_count().max(1);
        let default_cols = if ps.landscape { 10 } else { 7 };

        let (pa_r0, pa_c0, pa_r1, pa_c1, is_blank_sheet) = match &opts.scope {
            ExcelPrintScope::Selection((r0, c0, r1, c1)) => (
                *r0,
                (*c0).min(col_count - 1),
                *r1,
                (*c1).min(col_count - 1),
                false,
            ),
            _ => match ps.print_area {
                Some((r0, c0, r1, c1)) => (
                    r0,
                    c0.min(col_count - 1),
                    r1,
                    c1.min(col_count - 1),
                    false,
                ),
                None => match compute_sheet_used_bounds(sheet) {
                    Some((_mr0, _mc0, mr1, mc1)) => (0, 0, mr1, mc1.min(col_count - 1), false),
                    None => (0, 0, 0, default_cols.min(col_count) - 1, true),
                },
            },
        };

        let vis_cols: Vec<usize> = (pa_c0..=pa_c1)
            .filter(|&c| c < col_count && (!opts.visible_only || !sheet.is_col_hidden(c)))
            .collect();
        let vis_cols = if vis_cols.is_empty() {
            vec![0]
        } else {
            vis_cols
        };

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

        let vis_total = if opts.visible_only {
            sheet.filter.visible_row_count(sheet.row_count)
        } else {
            sheet.row_count
        };
        let mut sheet_phys_rows: Vec<usize> = Vec::new();
        for vr in 0..vis_total {
            let pr = if opts.visible_only {
                match sheet.filter.physical_row(vr) {
                    Some(p) => p,
                    None => continue,
                }
            } else {
                vr
            };
            if pr < pa_r0 || pr > pa_r1 || (opts.visible_only && sheet.is_row_hidden(pr)) {
                continue;
            }
            sheet_phys_rows.push(pr);
        }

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

        let rpp = if opts.scaling == ExcelPrintScaling::FitSheetOnePage {
            sheet_phys_rows.len().max(1)
        } else if opts.rows_per_page > 0 {
            opts.rows_per_page
        } else if ps.landscape {
            18
        } else {
            26
        };

        let mut chunks: Vec<(Vec<usize>, bool)> = Vec::new();
        if sheet_phys_rows.len() <= rpp {
            chunks.push((sheet_phys_rows, false));
        } else if opts.repeat_header_row && rpp >= 2 {
            let header_r = sheet_phys_rows[0];
            chunks.push((sheet_phys_rows[..rpp].to_vec(), false));
            let body_per_page = (rpp - 1).max(1);
            let mut offset = rpp;
            while offset < sheet_phys_rows.len() {
                let end = (offset + body_per_page).min(sheet_phys_rows.len());
                let mut page_rows = Vec::with_capacity(1 + (end - offset));
                page_rows.push(header_r);
                page_rows.extend_from_slice(&sheet_phys_rows[offset..end]);
                chunks.push((page_rows, true));
                offset = end;
            }
        } else {
            for chunk in sheet_phys_rows.chunks(rpp) {
                chunks.push((chunk.to_vec(), false));
            }
        }

        let col_chunks: Vec<Vec<usize>> = match opts.scaling {
            ExcelPrintScaling::NoScaling => {
                let cols_per_page = if ps.landscape { 8 } else { 5 };
                if vis_cols.len() > cols_per_page {
                    vis_cols.chunks(cols_per_page).map(|c| c.to_vec()).collect()
                } else {
                    vec![vis_cols.clone()]
                }
            }
            ExcelPrintScaling::FitAllColumnsOnePage | ExcelPrintScaling::FitSheetOnePage => {
                vec![vis_cols.clone()]
            }
        };

        let total_in_sheet = (chunks.len() * col_chunks.len()).max(1);
        let mut sheet_page_i = 0usize;
        for col_slice in &col_chunks {
            for (rows, rep_hdr) in &chunks {
                sheet_page_i += 1;
                all_pages.push(ExcelPrintPagePlan {
                    global_page_num: global_page,
                    sheet_idx: s_idx,
                    sheet_name: sheet.name.clone(),
                    page_in_sheet: sheet_page_i,
                    total_in_sheet,
                    vis_cols: col_slice.clone(),
                    phys_rows: rows.clone(),
                    has_repeated_header: *rep_hdr,
                });
                global_page += 1;
            }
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
    all_pages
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
    };
    export_excel_print_html(wb, sheet_idx, path, &opts)
}

/// Tam MS Excel 365 yazdırma seçenekleriyle (Etkin Sayfa / Tüm Kitap / Seçim / Çoklu Çalışma Sayfası,
/// Sayfa Aralığı / Çoklu Sayfa Seçimi `1, 3, 5-8`, A-B-1-2 başlıklar, 1. satır yineleme, siyah-beyaz,
/// üst/alt bilgi, otomatik `window.print()`) baskıya hazır HTML üretir.
pub fn export_excel_print_html(
    wb: &Workbook,
    sheet_idx: usize,
    path: &Path,
    opts: &ExcelPrintOptions,
) -> Result<usize, IoError> {
    let active = &wb.sheets[sheet_idx];
    let file = File::create(path)?;
    let mut w = BufWriter::with_capacity(64 * 1024, file);

    let all_pages = build_excel_print_pages(wb, sheet_idx, opts);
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

    let title = escape_html(&active.name);
    let ps = &active.page_setup;
    let orient = if ps.landscape { "landscape" } else { "portrait" };
    let paper = ps.paper_size.css_name();
    let margin_mm = ps.margin_preset.css_mm();
    let cell_border = if opts.print_gridlines {
        "1px solid #d4d8dd"
    } else {
        "1px solid transparent"
    };
    let table_width = match opts.scaling {
        ExcelPrintScaling::NoScaling => "auto",
        ExcelPrintScaling::FitAllColumnsOnePage | ExcelPrintScaling::FitSheetOnePage => "100%",
    };
    let table_font = match opts.scaling {
        ExcelPrintScaling::FitSheetOnePage => "10.5px",
        _ => "12px",
    };
    let bw_css = if opts.black_and_white {
        "filter: grayscale(100%) contrast(1.12);"
    } else {
        ""
    };
    let page_badge = match &opts.selected_pages {
        Some(sel) if !sel.is_empty() => format!(
            "Seçili Sayfalar: {} ({}/{})",
            format_page_selection(sel),
            pages_to_emit.len(),
            total_plan_pages
        ),
        _ => format!("{} Sayfa", pages_to_emit.len()),
    };
    let setup_badge = format!(
        "{} · {} · Kenar: {} · {}",
        ps.paper_size.label(),
        if ps.landscape { "Yatay" } else { "Dikey" },
        ps.margin_preset.label(),
        page_badge
    );
    writeln!(
        w,
        r#"<!DOCTYPE html>
<html lang="tr">
<head>
<meta charset="UTF-8">
<title>{title} — AnvilGrid Yazdır</title>
<style>
  @page {{ size: {paper} {orient}; margin: {margin_mm}mm; }}
  body {{ font-family: 'Segoe UI', Calibri, Arial, sans-serif; margin: 18px; color: #1b1b1b; background: #fff; {bw_css} }}
  .toolbar {{ display: flex; justify-content: space-between; align-items: center; margin-bottom: 12px; padding: 8px 14px; background: #f3f6f4; border: 1px solid #d4dfd8; border-radius: 8px; }}
  .toolbar h1 {{ font-size: 15px; margin: 0; color: #107C41; }}
  .badge {{ font-size: 12px; color: #52606d; margin-left: 10px; font-weight: 500; }}
  .btn {{ background: #107C41; color: #fff; border: none; padding: 7px 14px; border-radius: 6px; cursor: pointer; font-weight: 600; }}
  .btn:hover {{ background: #0d6234; }}
  .print-hdr {{ font-size: 11px; color: #475569; text-align: right; margin-bottom: 6px; border-bottom: 1px solid #e2e8f0; padding-bottom: 3px; }}
  .print-ftr {{ font-size: 10.5px; color: #64748b; text-align: center; margin-top: 8px; border-top: 1px solid #e2e8f0; padding-top: 3px; }}
  .page-sheet {{ margin-bottom: 16px; }}
  .page-break {{ page-break-before: always; break-before: page; }}
  .sheet-title {{ font-size: 13px; font-weight: 700; color: #107C41; margin: 4px 0 6px 0; }}
  table {{ border-collapse: collapse; width: {table_width}; font-size: {table_font}; }}
  thead {{ display: table-header-group; }}
  td, th {{ border: {cell_border}; padding: 4px 8px; white-space: nowrap; }}
  th.xl-hdr {{ background: #f1f5f9; color: #334155; font-weight: 600; text-align: center; border: 1px solid #cbd5e1; }}
  @media print {{
    .toolbar {{ display: none !important; }}
    body {{ margin: 0; }}
    .page-sheet {{ margin-bottom: 0; }}
    tr {{ page-break-inside: avoid; }}
  }}
</style>
</head>
<body>
<div class="toolbar">
  <div><h1 style="display:inline;">AnvilGrid Yazdır — {title}</h1><span class="badge">{setup_badge}</span></div>
  <button class="btn" onclick="window.print()">Yazdır / PDF Olarak Kaydet</button>
</div>"#
    )?;

    let mut total_rows_written = 0usize;
    let mut cell_buf = String::with_capacity(64);
    let mut cf_caches: std::collections::HashMap<usize, CondFormatCache> =
        std::collections::HashMap::new();

    let distinct_sheets: BTreeSet<usize> = pages_to_emit.iter().map(|p| p.sheet_idx).collect();
    let multi_sheet = distinct_sheets.len() > 1;

    for (emit_i, page) in pages_to_emit.iter().enumerate() {
        let sheet = &wb.sheets[page.sheet_idx];
        if !sheet.cond_formats.is_empty() && !cf_caches.contains_key(&page.sheet_idx) {
            cf_caches.insert(
                page.sheet_idx,
                CondFormatCache::build(sheet, &wb.string_pool, &wb.style_table),
            );
        }
        let cf_cache = cf_caches.get(&page.sheet_idx);

        let cls = if emit_i > 0 {
            "page-sheet page-break"
        } else {
            "page-sheet"
        };
        writeln!(
            w,
            "<section class=\"{}\" data-page=\"{}\">",
            cls, page.global_page_num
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

        writeln!(w, "<table>")?;
        if opts.print_headers {
            writeln!(w, "<thead><tr><th class=\"xl-hdr\"></th>")?;
            for &c in &page.vis_cols {
                write!(
                    w,
                    "<th class=\"xl-hdr\">{}</th>",
                    anvilgrid_core::col_index_to_letters(c)
                )?;
            }
            writeln!(w, "</tr></thead>")?;
        }

        writeln!(w, "<tbody>")?;
        for &pr in &page.phys_rows {
            writeln!(w, "<tr>")?;
            if opts.print_headers {
                write!(w, "<th class=\"xl-hdr\">{}</th>", pr + 1)?;
            }
            for &c in &page.vis_cols {
                let mut span_attr = String::new();
                if let Some((mr0, mc0, mr1, mc1)) = sheet.find_merge(pr, c) {
                    if pr != mr0 as usize || c != mc0 as usize {
                        continue;
                    }
                    let rs = mr1 - mr0 + 1;
                    let cs = mc1 - mc0 + 1;
                    if rs > 1 {
                        span_attr.push_str(&format!(" rowspan=\"{}\"", rs));
                    }
                    if cs > 1 {
                        span_attr.push_str(&format!(" colspan=\"{}\"", cs));
                    }
                }

                sheet.format_cell_into(pr, c, &wb.string_pool, &wb.style_table, &mut cell_buf);
                let sid = sheet.get_style_id(pr, c);
                let st = wb.style_table.get(sid);

                let mut bg = st.bg_color;
                let mut fg = st.font_color;
                if let Some(cache) = cf_cache {
                    let num_val = sheet.columns.get(c).and_then(|col| col.get_numeric(pr));
                    let vis = cache.evaluate_cell(sheet, pr, c, num_val, &cell_buf);
                    if vis.bg_color.is_some() {
                        bg = vis.bg_color;
                    }
                    if vis.text_color.is_some() {
                        fg = vis.text_color;
                    }
                }

                let mut css = String::new();
                if !opts.black_and_white {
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
                    .get(c)
                    .and_then(|col| col.get_numeric(pr))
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
                            css.push_str(&format!("border-{}:{};", side, spec));
                        }
                    }
                }

                let style_attr = if css.is_empty() {
                    String::new()
                } else {
                    format!(" style=\"{}\"", css)
                };
                write!(w, "<td{span_attr}{style_attr}>{}</td>", escape_html(&cell_buf))?;
            }
            writeln!(w, "</tr>")?;
            total_rows_written += 1;
        }
        writeln!(w, "</tbody></table>")?;

        if !opts.footer_text.trim().is_empty() {
            writeln!(
                w,
                "<div class=\"print-ftr\">{}</div>",
                escape_html(opts.footer_text.trim())
            )?;
        }
        writeln!(w, "</section>")?;
    }

    if opts.auto_print {
        writeln!(
            w,
            "<script>window.addEventListener('load', function() {{ setTimeout(function() {{ window.print(); }}, 250); }});</script>"
        )?;
    }
    writeln!(w, "</body>\n</html>")?;
    w.flush()?;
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
