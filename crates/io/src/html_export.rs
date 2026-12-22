//! Yazdırılabilir HTML5 / PDF Rapor Dışa Aktarıcısı (`Dosya → HTML Rapor / Yazdır`).
//!
//! Aktif sayfanın görünür (filtreye saygılı) satırlarını, birleştirilmiş hücrelerini,
//! yazı/dolgu renklerini, kenarlıklarını ve koşullu biçimlendirmesini `@media print`
//! uyumlu tek dosya HTML raporu olarak yazar.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use rustexcel_core::{BorderLine, CondFormatCache, HAlign, Workbook};

use crate::IoError;

pub fn export_sheet_html(
    wb: &Workbook,
    sheet_idx: usize,
    path: &Path,
    visible_only: bool,
) -> Result<usize, IoError> {
    let sheet = &wb.sheets[sheet_idx];
    let file = File::create(path)?;
    let mut w = BufWriter::with_capacity(64 * 1024, file);

    let cf_cache = if !sheet.cond_formats.is_empty() {
        Some(CondFormatCache::build(sheet, &wb.string_pool, &wb.style_table))
    } else {
        None
    };

    let title = escape_html(&sheet.name);
    let ps = &sheet.page_setup;
    let orient = if ps.landscape { "landscape" } else { "portrait" };
    let paper = ps.paper_size.css_name();
    let margin_mm = ps.margin_preset.css_mm();
    let cell_border = if ps.print_gridlines {
        "1px solid #d8d8d8"
    } else {
        "1px solid transparent"
    };
    let table_width = if ps.fit_to_width { "100%" } else { "auto" };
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
<title>{title} — RustExcel Rapor</title>
<style>
  @page {{ size: {paper} {orient}; margin: {margin_mm}mm; }}
  body {{ font-family: 'Segoe UI', Calibri, Arial, sans-serif; margin: 18px; color: #1b1b1b; background: #fff; }}
  .toolbar {{ display: flex; justify-content: space-between; align-items: center; margin-bottom: 12px; padding: 8px 14px; background: #f3f6f4; border: 1px solid #d4dfd8; border-radius: 8px; }}
  .toolbar h1 {{ font-size: 15px; margin: 0; color: #107C41; }}
  .badge {{ font-size: 12px; color: #52606d; margin-left: 10px; font-weight: 500; }}
  .btn {{ background: #107C41; color: #fff; border: none; padding: 7px 14px; border-radius: 6px; cursor: pointer; font-weight: 600; }}
  .btn:hover {{ background: #0d6234; }}
  table {{ border-collapse: collapse; width: {table_width}; font-size: 12px; }}
  td {{ border: {cell_border}; padding: 4px 8px; white-space: nowrap; }}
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
  <div><h1 style="display:inline;">RustExcel Rapor — {title}</h1><span class="badge">{setup_badge}</span></div>
  <button class="btn" onclick="window.print()">Yazdır / PDF Olarak Kaydet</button>
</div>
<table>"#
    )?;

    let col_count = sheet.col_count();
    let (pa_r0, pa_c0, pa_r1, pa_c1) = match ps.print_area {
        Some((r0, c0, r1, c1)) => (
            r0,
            c0.min(col_count.saturating_sub(1)),
            r1,
            c1.min(col_count.saturating_sub(1)),
        ),
        None => (0, 0, usize::MAX, col_count.saturating_sub(1)),
    };
    let vis_total = if visible_only {
        sheet.filter.visible_row_count(sheet.row_count)
    } else {
        sheet.row_count
    };
    let mut cell_buf = String::with_capacity(64);
    let mut rows_written = 0usize;

    for vr in 0..vis_total {
        let pr = if visible_only {
            let Some(p) = sheet.filter.physical_row(vr) else {
                continue;
            };
            p
        } else {
            vr
        };
        if pr < pa_r0 || pr > pa_r1 || (visible_only && sheet.is_row_hidden(pr)) {
            continue;
        }
        writeln!(w, "<tr>")?;
        for c in pa_c0..=pa_c1 {
            if c >= col_count || (visible_only && sheet.is_col_hidden(c)) {
                continue;
            }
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
            if let Some(bgc) = bg {
                css.push_str(&format!("background:#{:02X}{:02X}{:02X};", bgc.r, bgc.g, bgc.b));
            }
            if let Some(fgc) = fg {
                css.push_str(&format!("color:#{:02X}{:02X}{:02X};", fgc.r, fgc.g, fgc.b));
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
                let bc = st
                    .borders
                    .color
                    .map(|c| format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b))
                    .unwrap_or_else(|| "#222".to_string());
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
        rows_written += 1;
    }

    writeln!(w, "</table>\n</body>\n</html>")?;
    w.flush()?;
    Ok(rows_written)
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
