//! Yazdırılabilir HTML5 / PDF Rapor Dışa Aktarıcısı (`Dosya → HTML Rapor / Yazdır`).
//!
//! Aktif sayfanın görünür (filtreye saygılı) satırlarını, birleştirilmiş hücrelerini,
//! yazı/dolgu renklerini, kenarlıklarını ve koşullu biçimlendirmesini `@media print`
//! uyumlu tek dosya HTML raporu olarak yazar.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use anvilgrid_core::{BorderLine, CondFormatCache, HAlign, Workbook};

use crate::IoError;

/// Excel Yazdırma kapsamı (`Etkin Sayfa` / `Tüm Çalışma Kitabı` / `Seçim`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExcelPrintScope {
    ActiveSheet,
    EntireWorkbook,
    Selection((usize, usize, usize, usize)),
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
        }
    }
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
    };
    export_excel_print_html(wb, sheet_idx, path, &opts)
}

/// Tam MS Excel 365 yazdırma seçenekleriyle (Etkin Sayfa / Tüm Kitap / Seçim, A-B-1-2 başlıklar,
/// 1. satır yineleme, siyah-beyaz, üst/alt bilgi, otomatik `window.print()`) baskıya hazır HTML üretir.
pub fn export_excel_print_html(
    wb: &Workbook,
    sheet_idx: usize,
    path: &Path,
    opts: &ExcelPrintOptions,
) -> Result<usize, IoError> {
    let active = &wb.sheets[sheet_idx];
    let file = File::create(path)?;
    let mut w = BufWriter::with_capacity(64 * 1024, file);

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
    let setup_badge = format!(
        "{} · {} · Kenar: {}",
        ps.paper_size.label(),
        if ps.landscape { "Yatay" } else { "Dikey" },
        ps.margin_preset.label()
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
  .sheet-title {{ font-size: 13px; font-weight: 700; color: #107C41; margin: 10px 0 4px 0; }}
  .sheet-break {{ page-break-before: always; }}
  table {{ border-collapse: collapse; width: {table_width}; font-size: {table_font}; }}
  thead {{ display: table-header-group; }}
  td, th {{ border: {cell_border}; padding: 4px 8px; white-space: nowrap; }}
  th.xl-hdr {{ background: #f1f5f9; color: #334155; font-weight: 600; text-align: center; border: 1px solid #cbd5e1; }}
  @media print {{
    .toolbar {{ display: none !important; }}
    body {{ margin: 0; }}
    table {{ page-break-inside: auto; }}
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
    if !opts.header_text.trim().is_empty() {
        writeln!(w, "<div class=\"print-hdr\">{}</div>", escape_html(opts.header_text.trim()))?;
    }

    let target_sheets: Vec<usize> = match opts.scope {
        ExcelPrintScope::EntireWorkbook => (0..wb.sheets.len()).collect(),
        ExcelPrintScope::ActiveSheet | ExcelPrintScope::Selection(_) => vec![sheet_idx],
    };

    let mut total_rows_written = 0usize;
    let mut cell_buf = String::with_capacity(64);

    for (loop_i, &s_idx) in target_sheets.iter().enumerate() {
        let sheet = &wb.sheets[s_idx];
        let cf_cache = if !sheet.cond_formats.is_empty() {
            Some(CondFormatCache::build(sheet, &wb.string_pool, &wb.style_table))
        } else {
            None
        };
        if loop_i > 0 {
            writeln!(w, "<div class=\"sheet-break\"></div>")?;
        }
        if target_sheets.len() > 1 {
            writeln!(w, "<div class=\"sheet-title\">{}</div>", escape_html(&sheet.name))?;
        }
        let col_count = sheet.col_count();
        let (pa_r0, pa_c0, pa_r1, pa_c1) = match opts.scope {
            ExcelPrintScope::Selection((r0, c0, r1, c1)) => (
                r0,
                c0.min(col_count.saturating_sub(1)),
                r1,
                c1.min(col_count.saturating_sub(1)),
            ),
            _ => match sheet.page_setup.print_area {
                Some((r0, c0, r1, c1)) => (
                    r0,
                    c0.min(col_count.saturating_sub(1)),
                    r1,
                    c1.min(col_count.saturating_sub(1)),
                ),
                None => (0, 0, usize::MAX, col_count.saturating_sub(1)),
            },
        };
        let vis_cols: Vec<usize> = (pa_c0..=pa_c1)
            .filter(|&c| c < col_count && (!opts.visible_only || !sheet.is_col_hidden(c)))
            .collect();

        writeln!(w, "<table>")?;
        if opts.print_headers {
            writeln!(w, "<thead><tr><th class=\"xl-hdr\"></th>")?;
            for &c in &vis_cols {
                write!(
                    w,
                    "<th class=\"xl-hdr\">{}</th>",
                    anvilgrid_core::col_index_to_letters(c)
                )?;
            }
            writeln!(w, "</tr></thead>")?;
        }

        let vis_total = if opts.visible_only {
            sheet.filter.visible_row_count(sheet.row_count)
        } else {
            sheet.row_count
        };
        let mut sheet_rows_written = 0usize;

        for vr in 0..vis_total {
            let pr = if opts.visible_only {
                let Some(p) = sheet.filter.physical_row(vr) else {
                    continue;
                };
                p
            } else {
                vr
            };
            if pr < pa_r0 || pr > pa_r1 || (opts.visible_only && sheet.is_row_hidden(pr)) {
                continue;
            }
            let wrap_thead = opts.repeat_header_row && !opts.print_headers && sheet_rows_written == 0;
            if wrap_thead {
                writeln!(w, "<thead>")?;
            }
            writeln!(w, "<tr>")?;
            if opts.print_headers {
                write!(w, "<th class=\"xl-hdr\">{}</th>", pr + 1)?;
            }
            for &c in &vis_cols {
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
                if let Some(ref cache) = cf_cache {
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
                        css.push_str(&format!("background:#{:02X}{:02X}{:02X};", bgc.r, bgc.g, bgc.b));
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
                let is_num = sheet.columns.get(c).and_then(|col| col.get_numeric(pr)).is_some();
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
            if wrap_thead {
                writeln!(w, "</thead><tbody>")?;
            }
            sheet_rows_written += 1;
            total_rows_written += 1;
        }
        if opts.repeat_header_row && !opts.print_headers && sheet_rows_written > 0 {
            writeln!(w, "</tbody>")?;
        }
        writeln!(w, "</table>")?;
    }

    if !opts.footer_text.trim().is_empty() {
        writeln!(w, "<div class=\"print-ftr\">{}</div>", escape_html(opts.footer_text.trim()))?;
    }
    if opts.auto_print {
        writeln!(w, "<script>window.addEventListener('load', function() {{ setTimeout(function() {{ window.print(); }}, 250); }});</script>")?;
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
