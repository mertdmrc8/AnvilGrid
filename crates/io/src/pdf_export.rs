//! Saf Rust, harici bağımlılıksız doğrudan çok sayfalı PDF 1.4 (ISO-32000-1) elektronik tablo dışa aktarıcısı.
//!
//! - `build_excel_print_pages` planını kullanarak Canlı Baskı Önizleme ile %100 WYSIWYG çıktı üretir.
//! - A4 / A3 / Letter ve Dikey / Yatay kağıt boyutları, kenar boşlukları, 1. satır yineleme,
//!   kılavuz çizgileri, A/B/1/2 başlıkları, hücre dolgu/yazı renkleri, kalın/italik/hizalama,
//!   üstbilgi/altbilgi, sayfa numaralandırma ve siyah-beyaz modu eksiksiz destekler.
//! - Türkçe karakterler (`Ğ ğ Ş ş İ ı Ç ç Ö ö Ü ü`) için WinAnsiEncoding + PostScript AGL
//!   `Differences` tablosu kullanır; `AnvilPress`, Chrome, Edge ve Adobe Reader'da kusursuz açılır.

use std::collections::{BTreeSet, HashSet};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use anvilgrid_core::{col_index_to_letters, round_decimal_f64, HAlign, NumberFormat, PaperSize, Workbook};

use crate::html_export::{
    build_excel_print_pages_with_limit, resolve_print_margins_mm, ExcelPrintOptions,
    ExcelPrintScaling, MAX_EXPORT_ROWS, MAX_PRINT_PAGES,
};
use crate::IoError;

const PT_PER_MM: f32 = 72.0 / 25.4;

/// Çalışma kitabını aktif yazdırma seçenekleriyle doğrudan geçerli çok sayfalı `.pdf` dosyasına yazar.
/// Dönen değer: dışa aktarılan toplam satır sayısı.
pub fn export_excel_print_pdf(
    wb: &Workbook,
    active_sheet_idx: usize,
    path: &Path,
    opts: &ExcelPrintOptions,
) -> Result<usize, IoError> {
    let (mut pages_plan, mut truncated) =
        build_excel_print_pages_with_limit(wb, active_sheet_idx, opts);
    if let Some(ref sel) = opts.selected_pages {
        let allowed: BTreeSet<usize> = sel.iter().copied().collect();
        pages_plan.retain(|p| allowed.contains(&p.global_page_num));
    }
    if pages_plan.is_empty() {
        return Err(IoError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Dışa aktarılacak baskı sayfası bulunamadı.",
        )));
    }

    let multi_sheet = pages_plan
        .iter()
        .map(|p| p.sheet_idx)
        .collect::<BTreeSet<_>>()
        .len()
        > 1;

    // Gerçek satır yüksekliklerine göre sayfaları ön-böl (özel yüksek satırlarda asla `break;` ile satır düşürme!)
    struct ExpandedPdfPage {
        sheet_idx: usize,
        sheet_name: String,
        vis_cols: Vec<usize>,
        phys_rows: Vec<usize>,
        has_repeated_header: bool,
        page_w: f32,
        page_h: f32,
        margin_top: f32,
        margin_bottom: f32,
        margin_left: f32,
        margin_right: f32,
        usable_w: f32,
        table_avail_h: f32,
        page_in_sheet: usize,
        total_in_sheet: usize,
    }

    let mut expanded_pages: Vec<ExpandedPdfPage> = Vec::with_capacity(pages_plan.len());
    let header_line = opts.header_text.trim();
    let footer_reserve = 22.0_f32;
    let col_hdr_h = if opts.print_headers { 16.0_f32 } else { 0.0 };

    for plan in &pages_plan {
        if expanded_pages.len() >= MAX_PRINT_PAGES {
            truncated = true;
            break;
        }
        let sheet = &wb.sheets[plan.sheet_idx];
        let ps = &sheet.page_setup;
        let (raw_w_mm, raw_h_mm) = match ps.paper_size {
            PaperSize::A4 => (210.0_f32, 297.0_f32),
            PaperSize::A3 => (297.0_f32, 420.0_f32),
            PaperSize::Letter => (215.9_f32, 279.4_f32),
        };
        let (w_mm, h_mm) = if ps.landscape {
            (raw_h_mm, raw_w_mm)
        } else {
            (raw_w_mm, raw_h_mm)
        };
        let page_w = w_mm * PT_PER_MM;
        let page_h = h_mm * PT_PER_MM;
        let (mt_mm, mb_mm, ml_mm, mr_mm) = resolve_print_margins_mm(ps, opts);
        let margin_top = (mt_mm * PT_PER_MM).clamp(0.0, page_h * 0.35);
        let margin_bottom = (mb_mm * PT_PER_MM).clamp(0.0, page_h * 0.35);
        let margin_left = (ml_mm * PT_PER_MM).clamp(0.0, page_w * 0.35);
        let margin_right = (mr_mm * PT_PER_MM).clamp(0.0, page_w * 0.35);
        let usable_w = (page_w - margin_left - margin_right).max(160.0);

        let mut top_used = 0.0_f32;
        if !header_line.is_empty() {
            top_used += 18.0;
        }
        if multi_sheet || !plan.sheet_name.is_empty() {
            top_used += 17.0;
        }
        let table_avail_h = (page_h - margin_top - top_used - (margin_bottom + footer_reserve)).max(80.0);

        if opts.scaling == ExcelPrintScaling::FitSheetOnePage || plan.phys_rows.is_empty() {
            expanded_pages.push(ExpandedPdfPage {
                sheet_idx: plan.sheet_idx,
                sheet_name: plan.sheet_name.clone(),
                vis_cols: plan.vis_cols.clone(),
                phys_rows: plan.phys_rows.clone(),
                has_repeated_header: plan.has_repeated_header,
                page_w,
                page_h,
                margin_top,
                margin_bottom,
                margin_left,
                margin_right,
                usable_w,
                table_avail_h,
                page_in_sheet: plan.page_in_sheet,
                total_in_sheet: plan.total_in_sheet,
            });
            continue;
        }

        // Çok sayfalı modda gerçek satır yükseklik toplamı `table_avail_h`'yi aşıyorsa alt sayfalara böl!
        let body_avail_h = (table_avail_h - col_hdr_h).max(24.0);
        let repeat_hdr = opts.repeat_header_row && !plan.phys_rows.is_empty();
        let hdr_row = plan.phys_rows[0];
        let hdr_h = (sheet.row_height(hdr_row) * 0.78).clamp(15.0, 56.0);

        let mut cur_rows: Vec<usize> = Vec::new();
        let mut cur_h = 0.0_f32;
        let mut is_first_chunk = true;

        for &pr in &plan.phys_rows {
            let rh = (sheet.row_height(pr) * 0.78).clamp(15.0, 56.0);
            if !cur_rows.is_empty() && cur_h + rh > body_avail_h {
                if expanded_pages.len() >= MAX_PRINT_PAGES {
                    truncated = true;
                    cur_rows.clear();
                    break;
                }
                expanded_pages.push(ExpandedPdfPage {
                    sheet_idx: plan.sheet_idx,
                    sheet_name: plan.sheet_name.clone(),
                    vis_cols: plan.vis_cols.clone(),
                    phys_rows: std::mem::take(&mut cur_rows),
                    has_repeated_header: if is_first_chunk {
                        plan.has_repeated_header
                    } else {
                        repeat_hdr
                    },
                    page_w,
                    page_h,
                    margin_top,
                    margin_bottom,
                    margin_left,
                    margin_right,
                    usable_w,
                    table_avail_h,
                    page_in_sheet: 0,
                    total_in_sheet: 0,
                });
                is_first_chunk = false;
                cur_h = 0.0;
                if repeat_hdr && pr != hdr_row && hdr_h + rh <= body_avail_h {
                    cur_rows.push(hdr_row);
                    cur_h += hdr_h;
                }
            }
            cur_rows.push(pr);
            cur_h += rh;
        }
        if !cur_rows.is_empty() {
            if expanded_pages.len() >= MAX_PRINT_PAGES {
                truncated = true;
            } else {
                expanded_pages.push(ExpandedPdfPage {
                    sheet_idx: plan.sheet_idx,
                    sheet_name: plan.sheet_name.clone(),
                    vis_cols: plan.vis_cols.clone(),
                    phys_rows: cur_rows,
                    has_repeated_header: if is_first_chunk {
                        plan.has_repeated_header
                    } else {
                        repeat_hdr
                    },
                    page_w,
                    page_h,
                    margin_top,
                    margin_bottom,
                    margin_left,
                    margin_right,
                    usable_w,
                    table_avail_h,
                    page_in_sheet: 0,
                    total_in_sheet: 0,
                });
            }
        }
    }

    // Sayfa içi numaraları tutarlı hale getir
    let mut sheet_totals: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    for ep in &expanded_pages {
        *sheet_totals.entry(ep.sheet_idx).or_insert(0) += 1;
    }
    let mut sheet_counters: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    for ep in &mut expanded_pages {
        let cnt = sheet_counters.entry(ep.sheet_idx).or_insert(0);
        *cnt += 1;
        ep.page_in_sheet = *cnt;
        ep.total_in_sheet = sheet_totals[&ep.sheet_idx];
    }

    let total_pages = expanded_pages.len();
    let mut page_entries: Vec<(f32, f32, String)> = Vec::with_capacity(total_pages);
    let mut total_rows_written = 0usize;
    let mut cell_buf = String::with_capacity(128);

    for (page_i, plan) in expanded_pages.iter().enumerate() {
        let sheet = &wb.sheets[plan.sheet_idx];
        let page_w = plan.page_w;
        let page_h = plan.page_h;
        let margin_top = plan.margin_top;
        let margin_bottom = plan.margin_bottom;
        let margin_left = plan.margin_left;
        let margin_right = plan.margin_right;
        let usable_w = plan.usable_w;

        let mut s = String::with_capacity(16384);
        // Temiz beyaz sayfa zemini
        s.push_str(&format!(
            "q 1 1 1 rg 0 0 {:.2} {:.2} re f Q\n",
            page_w, page_h
        ));

        let mut cur_y = page_h - margin_top;

        // Üstbilgi (sayfa kenar boşlukları içine sığacak şekilde güvenli kırpma)
        if !header_line.is_empty() {
            let hdr_max_chars = ((usable_w / 4.6).floor() as usize).max(8);
            let hdr_fit = truncate_pdf_cell(header_line, hdr_max_chars);
            let enc = encode_pdf_tr_bytes(&hdr_fit);
            let est_w = pdf_display_char_len(&hdr_fit) as f32 * 4.6;
            let hx = (margin_left + (usable_w - est_w) * 0.5).max(margin_left);
            s.push_str(&format!(
                "q {:.2} {:.2} {:.2} 16.00 re W n BT /F2 8.5 Tf 0.30 0.34 0.40 rg 1 0 0 1 {:.2} {:.2} Tm ({}) Tj ET Q\n",
                margin_left,
                cur_y - 13.0,
                usable_w,
                hx,
                cur_y - 8.0,
                enc
            ));
            cur_y -= 18.0;
        }

        // Çoklu sayfa / çalışma sayfası başlığı
        if multi_sheet || !plan.sheet_name.is_empty() {
            let title = if plan.total_in_sheet > 1 {
                format!(
                    "{} (Sayfa {}/{})",
                    plan.sheet_name, plan.page_in_sheet, plan.total_in_sheet
                )
            } else {
                plan.sheet_name.clone()
            };
            s.push_str(&format!(
                "BT /F2 9.5 Tf 0.12 0.16 0.22 rg 1 0 0 1 {:.2} {:.2} Tm ({}) Tj ET\n",
                margin_left,
                cur_y - 9.0,
                encode_pdf_tr_bytes(&title)
            ));
            cur_y -= 17.0;
        }

        let table_avail_h = plan.table_avail_h;

        // Sütun genişliklerini hesapla (mevcut sayfa genişliğine temiz sığdır)
        let row_hdr_w = if opts.print_headers { 26.0_f32 } else { 0.0 };
        let raw_col_ws: Vec<f32> = plan
            .vis_cols
            .iter()
            .map(|&c| (sheet.col_width(c) * 0.72).clamp(32.0, 220.0))
            .collect();
        let raw_total_w: f32 = raw_col_ws.iter().sum::<f32>().max(1.0);
        let data_avail_w = (usable_w - row_hdr_w).max(80.0);
        let col_scale = match opts.scaling {
            ExcelPrintScaling::FitAllColumnsOnePage | ExcelPrintScaling::FitSheetOnePage => {
                (data_avail_w / raw_total_w).min(1.25)
            }
            ExcelPrintScaling::NoScaling => {
                if raw_total_w > data_avail_w {
                    data_avail_w / raw_total_w
                } else {
                    1.0
                }
            }
        };
        let col_ws: Vec<f32> = raw_col_ws
            .iter()
            .map(|&w| (w * col_scale).max(16.0))
            .collect();
        let table_w: f32 = row_hdr_w + col_ws.iter().sum::<f32>();

        // Satır yüksekliklerini hesapla (FitSheetOnePage dahil TÜM satırlar eksiksiz sığar, asla satır düşmez!)
        let base_row_hs: Vec<f32> = plan
            .phys_rows
            .iter()
            .map(|&r| (sheet.row_height(r) * 0.78).clamp(15.0, 56.0))
            .collect();
        let total_raw_h: f32 = col_hdr_h + base_row_hs.iter().sum::<f32>();
        let row_scale = if total_raw_h > table_avail_h && total_raw_h > 0.0 {
            (table_avail_h / total_raw_h).min(1.0)
        } else {
            1.0
        };
        let row_hs: Vec<f32> = base_row_hs
            .iter()
            .map(|&h| (h * row_scale).max(4.0))
            .collect();
        let eff_col_hdr_h = col_hdr_h * row_scale;
        let base_font_pt = (8.5 * col_scale.min(row_scale).clamp(0.50, 1.05)).clamp(4.5, 10.5);

        // Sütun başlıkları (A, B, C...)
        if opts.print_headers {
            let y_bot = cur_y - eff_col_hdr_h;
            s.push_str(&format!(
                "q 0.93 0.95 0.97 rg {:.2} {:.2} {:.2} {:.2} re f Q\n",
                margin_left, y_bot, table_w, eff_col_hdr_h
            ));
            let mut x = margin_left;
            if row_hdr_w > 0.0 {
                s.push_str(&format!(
                    "q 0.5 w 0.76 0.80 0.85 RG {:.2} {:.2} {:.2} {:.2} re S Q\n",
                    x, y_bot, row_hdr_w, eff_col_hdr_h
                ));
                x += row_hdr_w;
            }
            for (ci, &c) in plan.vis_cols.iter().enumerate() {
                let cw = col_ws[ci];
                s.push_str(&format!(
                    "q 0.5 w 0.76 0.80 0.85 RG {:.2} {:.2} {:.2} {:.2} re S Q\n",
                    x, y_bot, cw, eff_col_hdr_h
                ));
                let lbl = col_index_to_letters(c);
                let tw = lbl.len() as f32 * base_font_pt * 0.54;
                let tx = x + ((cw - tw) * 0.5).max(2.0);
                let ty = y_bot + (eff_col_hdr_h - base_font_pt) * 0.5 + 1.5;
                s.push_str(&format!(
                    "BT /F2 {:.2} Tf 0.22 0.26 0.34 rg 1 0 0 1 {:.2} {:.2} Tm ({}) Tj ET\n",
                    base_font_pt, tx, ty, lbl
                ));
                x += cw;
            }
            cur_y = y_bot;
        }

        // Satır üst koordinatlarını ve sütun sol koordinatlarını önceden hesapla (birleştirilmiş hücre çizimi için)
        let row_len = plan.phys_rows.len();
        let col_len = plan.vis_cols.len();
        let mut row_y_tops: Vec<f32> = Vec::with_capacity(row_len);
        {
            let mut y_acc = cur_y;
            for &rh in &row_hs {
                row_y_tops.push(y_acc);
                y_acc -= rh;
            }
        }
        let mut col_x_lefts: Vec<f32> = Vec::with_capacity(col_len);
        {
            let mut x_acc = margin_left + row_hdr_w;
            for &cw in &col_ws {
                col_x_lefts.push(x_acc);
                x_acc += cw;
            }
        }
        let mut rendered_skip: HashSet<(usize, usize)> = HashSet::new();

        // Veri satırları (birleştirilmiş hücreler tek blok olarak çizilir, hiçbir satır atlanmaz!)
        for (ri, &phys_r) in plan.phys_rows.iter().enumerate() {
            let rh = row_hs[ri];
            let y_top = row_y_tops[ri];
            let y_bot = y_top - rh;
            total_rows_written += 1;

            // Satır numarası başlığı (1, 2, 3...)
            if opts.print_headers {
                let x = margin_left;
                s.push_str(&format!(
                    "q 0.93 0.95 0.97 rg {:.2} {:.2} {:.2} {:.2} re f 0.5 w 0.76 0.80 0.85 RG {:.2} {:.2} {:.2} {:.2} re S Q\n",
                    x, y_bot, row_hdr_w, rh, x, y_bot, row_hdr_w, rh
                ));
                let r_lbl = (phys_r + 1).to_string();
                let tw = r_lbl.len() as f32 * base_font_pt * 0.52;
                let tx = x + ((row_hdr_w - tw) * 0.5).max(2.0);
                let ty = y_bot + (rh - base_font_pt) * 0.5 + 1.5;
                s.push_str(&format!(
                    "BT /F2 {:.2} Tf 0.28 0.32 0.40 rg 1 0 0 1 {:.2} {:.2} Tm ({}) Tj ET\n",
                    (base_font_pt * 0.92).max(4.5),
                    tx,
                    ty,
                    r_lbl
                ));
            }

            for (ci, &c) in plan.vis_cols.iter().enumerate() {
                if rendered_skip.contains(&(ri, ci)) {
                    continue;
                }
                let x = col_x_lefts[ci];
                let mut cell_w = col_ws[ci];
                let mut cell_h = rh;
                let mut src_r = phys_r;
                let mut src_c = c;

                if let Some((mr0, mc0, mr1, mc1)) = sheet.find_merge(phys_r, c) {
                    let mr0 = mr0 as usize;
                    let mc0 = mc0 as usize;
                    let mr1 = mr1 as usize;
                    let mc1 = mc1 as usize;
                    let mut cs = 1usize;
                    while ci + cs < col_len {
                        let nc = plan.vis_cols[ci + cs];
                        if nc >= mc0 && nc <= mc1 {
                            cs += 1;
                        } else {
                            break;
                        }
                    }
                    let mut rs = 1usize;
                    if !(ri == 0 && plan.has_repeated_header) {
                        while ri + rs < row_len {
                            let nr = plan.phys_rows[ri + rs];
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
                                rendered_skip.insert((ri + dr, ci + dc));
                            }
                        }
                    }
                    cell_w = col_ws[ci..ci + cs].iter().sum::<f32>();
                    cell_h = row_hs[ri..ri + rs].iter().sum::<f32>();
                    src_r = mr0;
                    src_c = mc0;
                }

                let cell_y_bot = y_top - cell_h;
                let sid = sheet.get_style_id(src_r, src_c);
                let st = wb.style_table.get(sid);

                // Hücre dolgu rengi
                if !opts.black_and_white {
                    if let Some(bg) = st.bg_color {
                        s.push_str(&format!(
                            "q {:.3} {:.3} {:.3} rg {:.2} {:.2} {:.2} {:.2} re f Q\n",
                            bg.r as f32 / 255.0,
                            bg.g as f32 / 255.0,
                            bg.b as f32 / 255.0,
                            x,
                            cell_y_bot,
                            cell_w,
                            cell_h
                        ));
                    }
                }

                // Kılavuz çizgisi / kenarlık (birleştirilmiş hücrede tüm birleşik alanı sarar)
                if opts.print_gridlines {
                    s.push_str(&format!(
                        "q 0.40 w 0.82 0.85 0.89 RG {:.2} {:.2} {:.2} {:.2} re S Q\n",
                        x, cell_y_bot, cell_w, cell_h
                    ));
                }

                // Hücre metni
                cell_buf.clear();
                sheet.format_cell_into(src_r, src_c, &wb.string_pool, &wb.style_table, &mut cell_buf);
                let text = cell_buf.trim();
                if !text.is_empty() {
                    let is_num = sheet
                        .columns
                        .get(src_c)
                        .and_then(|col| col.get_numeric(src_r))
                        .is_some();
                    let font_key = match (st.bold, st.italic) {
                        (true, true) => "/F4",
                        (true, false) => "/F2",
                        (false, true) => "/F3",
                        (false, false) => "/F1",
                    };
                    let fpt = ((st.font_size as f32 * 0.78).clamp(6.5, 13.0)
                        * col_scale.min(row_scale).clamp(0.55, 1.05))
                    .clamp(4.5, (cell_h - 2.0).max(4.5));
                    let (fr, fg, fb) = if opts.black_and_white {
                        (0.08_f32, 0.08, 0.08)
                    } else if let Some(fc) = st.font_color {
                        (fc.r as f32 / 255.0, fc.g as f32 / 255.0, fc.b as f32 / 255.0)
                    } else {
                        (0.08, 0.11, 0.16)
                    };

                    // Hücre genişliğine göre metni taşmadan kırp (dönüşüm sonrası genişlik: `₺`->"TL"=2, `…`->"..."=3!)
                    let pad_x = 3.0_f32;
                    let inner_w = (cell_w - pad_x * 2.0).max(6.0);
                    let max_chars = ((inner_w / (fpt * 0.52)).floor() as usize).max(1);
                    let display = if is_num {
                        let raw_num = sheet
                            .columns
                            .get(src_c)
                            .and_then(|col| col.get_numeric(src_r));
                        fit_pdf_numeric_cell(text, raw_num, &st.num_fmt, max_chars)
                    } else {
                        truncate_pdf_cell(text, max_chars)
                    };
                    let est_w = pdf_display_char_len(&display) as f32 * fpt * 0.50;

                    let tx = match st.h_align {
                        HAlign::Right => (x + cell_w - pad_x - est_w).max(x + pad_x),
                        HAlign::Center => x + ((cell_w - est_w) * 0.5).max(pad_x),
                        HAlign::Left => x + pad_x,
                        HAlign::General => {
                            if is_num {
                                (x + cell_w - pad_x - est_w).max(x + pad_x)
                            } else {
                                x + pad_x
                            }
                        }
                    };
                    let ty = cell_y_bot + (cell_h - fpt) * 0.5 + 1.5;

                    // Hücre içi güvenli kırpma (clip rect) ile komşu sütunlara asla taşmaz!
                    s.push_str(&format!(
                        "q {:.2} {:.2} {:.2} {:.2} re W n BT {} {:.2} Tf {:.3} {:.3} {:.3} rg 1 0 0 1 {:.2} {:.2} Tm ({}) Tj ET Q\n",
                        x + 1.0,
                        cell_y_bot + 0.5,
                        (cell_w - 2.0).max(2.0),
                        (cell_h - 1.0).max(2.0),
                        font_key,
                        fpt,
                        fr,
                        fg,
                        fb,
                        tx,
                        ty,
                        encode_pdf_tr_bytes(&display)
                    ));
                }
            }
        }

        // Altbilgi + Sayfa numarası (altbilgi sağdaki sayfa numarasıyla asla çakışmaz!)
        let footer_y = margin_bottom + 6.0;
        let pg_lbl = format!("Sayfa {} / {}", page_i + 1, total_pages);
        let pg_w = pdf_display_char_len(&pg_lbl) as f32 * 4.3;
        let footer_txt_owned;
        let footer_txt = if truncated && page_i + 1 == total_pages {
            let note = format!(
                "Not: En fazla {} sayfa / {} satir ile sinirlandirildi",
                MAX_PRINT_PAGES, MAX_EXPORT_ROWS
            );
            if opts.footer_text.trim().is_empty() {
                footer_txt_owned = note;
            } else {
                footer_txt_owned = format!("{} | {}", opts.footer_text.trim(), note);
            }
            footer_txt_owned.as_str()
        } else {
            opts.footer_text.trim()
        };
        if !footer_txt.is_empty() {
            let footer_avail_w = (usable_w - pg_w - 14.0).max(24.0);
            let footer_max_chars = ((footer_avail_w / 4.4).floor() as usize).max(4);
            let footer_fit = truncate_pdf_cell(footer_txt, footer_max_chars);
            s.push_str(&format!(
                "q {:.2} {:.2} {:.2} 14.00 re W n BT /F1 8.0 Tf 0.40 0.44 0.50 rg 1 0 0 1 {:.2} {:.2} Tm ({}) Tj ET Q\n",
                margin_left,
                footer_y - 3.0,
                footer_avail_w,
                margin_left,
                footer_y,
                encode_pdf_tr_bytes(&footer_fit)
            ));
        }
        s.push_str(&format!(
            "BT /F1 8.0 Tf 0.40 0.44 0.50 rg 1 0 0 1 {:.2} {:.2} Tm ({}) Tj ET\n",
            (page_w - margin_right - pg_w).max(margin_left),
            footer_y,
            encode_pdf_tr_bytes(&pg_lbl)
        ));

        page_entries.push((page_w, page_h, s));
    }

    write_pdf_document(path, &page_entries)?;
    Ok(total_rows_written)
}

fn write_pdf_document(path: &Path, pages: &[(f32, f32, String)]) -> Result<(), IoError> {
    crate::atomic_write_file(path, |tmp_path| write_pdf_document_to_file(tmp_path, pages))
}

fn write_pdf_document_to_file(path: &Path, pages: &[(f32, f32, String)]) -> Result<(), IoError> {
    let file = File::create(path)?;
    let mut w = BufWriter::new(file);
    let mut offsets: Vec<usize> = vec![0];
    let mut pos = 0usize;

    let write_raw = |w: &mut BufWriter<File>, pos: &mut usize, data: &[u8]| -> Result<(), IoError> {
        w.write_all(data)?;
        *pos += data.len();
        Ok(())
    };
    let emit_obj = |w: &mut BufWriter<File>,
                    id: usize,
                    body: &str,
                    offsets: &mut Vec<usize>,
                    pos: &mut usize|
     -> Result<(), IoError> {
        offsets.push(*pos);
        let full = format!("{} 0 obj\n{}\nendobj\n", id, body);
        write_raw(w, pos, full.as_bytes())
    };

    write_raw(&mut w, &mut pos, b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n")?;

    let first_page_obj = 8usize;
    let mut kids = String::new();
    for i in 0..pages.len() {
        kids.push_str(&format!("{} 0 R ", first_page_obj + i * 2));
    }

    emit_obj(&mut w, 1, "<< /Type /Catalog /Pages 2 0 R >>", &mut offsets, &mut pos)?;
    emit_obj(
        &mut w,
        2,
        &format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids, pages.len()),
        &mut offsets,
        &mut pos,
    )?;
    // Türkçe özel harf eşlemesi (WinAnsi boş yuvaları + PostScript AGL isimleri):
    // 129=Ğ, 141=ğ, 143=Ş, 144=ş, 157=İ, 173=ı
    emit_obj(
        &mut w,
        3,
        "<< /Type /Encoding /BaseEncoding /WinAnsiEncoding /Differences [129 /Gbreve 141 /gbreve 143 /Scedilla /scedilla 157 /Idotaccent 173 /dotlessi] >>",
        &mut offsets,
        &mut pos,
    )?;
    emit_obj(
        &mut w,
        4,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding 3 0 R >>",
        &mut offsets,
        &mut pos,
    )?;
    emit_obj(
        &mut w,
        5,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding 3 0 R >>",
        &mut offsets,
        &mut pos,
    )?;
    emit_obj(
        &mut w,
        6,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Oblique /Encoding 3 0 R >>",
        &mut offsets,
        &mut pos,
    )?;
    emit_obj(
        &mut w,
        7,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-BoldOblique /Encoding 3 0 R >>",
        &mut offsets,
        &mut pos,
    )?;

    for (i, (pw, ph, stream)) in pages.iter().enumerate() {
        let page_id = first_page_obj + i * 2;
        let content_id = page_id + 1;
        emit_obj(
            &mut w,
            page_id,
            &format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /Font << /F1 4 0 R /F2 5 0 R /F3 6 0 R /F4 7 0 R >> >> /Contents {} 0 R >>",
                pw, ph, content_id
            ),
            &mut offsets,
            &mut pos,
        )?;
        let body = format!(
            "<< /Length {} >>\nstream\n{}endstream",
            stream.len(),
            stream
        );
        emit_obj(&mut w, content_id, &body, &mut offsets, &mut pos)?;
    }

    let xref_pos = pos;
    let total_objs = offsets.len();
    write_raw(
        &mut w,
        &mut pos,
        format!("xref\n0 {}\n0000000000 65535 f \n", total_objs).as_bytes(),
    )?;
    for off in offsets.iter().skip(1) {
        write_raw(
            &mut w,
            &mut pos,
            format!("{:010} 00000 n \n", off).as_bytes(),
        )?;
    }
    write_raw(
        &mut w,
        &mut pos,
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
            total_objs, xref_pos
        )
        .as_bytes(),
    )?;
    w.flush()?;
    let file = w.into_inner().map_err(|e| IoError::Io(e.into_error()))?;
    file.sync_all()?;
    Ok(())
}

/// PDF karakter ikamesi sonrası görünen karakter genişliğini ölçer (`₺` -> `"TL"` = 2, `…` -> `"..."` = 3).
fn pdf_display_char_len(s: &str) -> usize {
    s.chars()
        .map(|c| match c {
            '₺' => 2,
            '…' => 3,
            _ => 1,
        })
        .sum()
}

fn fit_pdf_numeric_cell(
    text: &str,
    raw_num: Option<f64>,
    fmt: &NumberFormat,
    max_chars: usize,
) -> String {
    let single = text.replace(['\r', '\n'], " ");
    if pdf_display_char_len(&single) <= max_chars {
        return single;
    }
    if matches!(fmt, NumberFormat::General) {
        if let Some(val) = raw_num {
            if val.is_finite() {
                if let Some((int_part, frac_part)) = single.split_once('.') {
                    let int_w = pdf_display_char_len(int_part);
                    if int_w <= max_chars {
                        let avail_dec = max_chars
                            .saturating_sub(int_w)
                            .saturating_sub(1);
                        let max_dec = frac_part.chars().count().min(avail_dec);
                        for d in (0..=max_dec).rev() {
                            let r = round_decimal_f64(val, d as i32, 0);
                            let cand = if d == 0 {
                                format!("{:.0}", if r == 0.0 { 0.0 } else { r })
                            } else {
                                format!("{:.*}", d, if r == 0.0 { 0.0 } else { r })
                            };
                            if pdf_display_char_len(&cand) <= max_chars {
                                return cand;
                            }
                        }
                    }
                }
                for prec in [2usize, 1, 0] {
                    let sci = format!("{:.*e}", prec, val).to_uppercase();
                    if pdf_display_char_len(&sci) <= max_chars {
                        return sci;
                    }
                }
            }
        }
    }
    "#".repeat(max_chars.max(1))
}

fn truncate_pdf_cell(s: &str, max_chars: usize) -> String {
    let single = s.replace(['\r', '\n'], " ");
    if pdf_display_char_len(&single) <= max_chars {
        return single;
    }
    if max_chars <= 3 {
        let mut out = String::new();
        let mut acc = 0usize;
        for ch in single.chars() {
            let cw = match ch {
                '₺' => 2,
                '…' => 3,
                _ => 1,
            };
            if acc + cw > max_chars {
                break;
            }
            out.push(ch);
            acc += cw;
        }
        return out;
    }
    let budget = max_chars - 3; // `…` PDF'te `"..."` olarak 3 karakter kaplar
    let mut out = String::new();
    let mut acc = 0usize;
    for ch in single.chars() {
        let cw = match ch {
            '₺' => 2,
            '…' => 3,
            _ => 1,
        };
        if acc + cw > budget {
            break;
        }
        out.push(ch);
        acc += cw;
    }
    out.push('…');
    out
}

fn encode_pdf_tr_bytes(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    for c in s.chars() {
        let byte = match c {
            'Ğ' => Some(129u8),
            'ğ' => Some(141u8),
            'Ş' => Some(143u8),
            'ş' => Some(144u8),
            'İ' => Some(157u8),
            'ı' => Some(173u8),
            'Ç' => Some(0xC7),
            'ç' => Some(0xE7),
            'Ö' => Some(0xD6),
            'ö' => Some(0xF6),
            'Ü' => Some(0xDC),
            'ü' => Some(0xFC),
            '•' => Some(0x95),
            '—' => Some(0x97),
            '–' => Some(0x96),
            '€' => Some(0x80),
            '…' => {
                out.push_str("...");
                continue;
            }
            '‘' | '’' => {
                out.push('\'');
                continue;
            }
            '“' | '”' => {
                out.push('"');
                continue;
            }
            '₺' => {
                out.push_str("TL");
                continue;
            }
            '(' => {
                out.push_str("\\(");
                continue;
            }
            ')' => {
                out.push_str("\\)");
                continue;
            }
            '\\' => {
                out.push_str("\\\\");
                continue;
            }
            ch if (ch as u32) >= 32 && (ch as u32) <= 126 => {
                out.push(ch);
                continue;
            }
            ch if (ch as u32) >= 160 && (ch as u32) <= 255 => Some(ch as u8),
            _ => Some(b' '),
        };
        if let Some(b) = byte {
            out.push_str(&format!("\\{:03o}", b));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use anvilgrid_core::{CellStyle, CellValue, ColorRgb};

    #[test]
    fn test_export_native_pdf_valid_header_pages_and_turkish() {
        let mut wb = Workbook::new_empty();
        wb.sheets[0].name = "Bütçe Özeti".to_string();
        wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Kategori".into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Tutar (₺)".into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(0, 2, CellValue::Text("Açıklama".into()), &mut wb.string_pool);
        let mut hdr = CellStyle::default();
        hdr.bold = true;
        hdr.bg_color = Some(ColorRgb::new(16, 124, 65));
        hdr.font_color = Some(ColorRgb::new(255, 255, 255));
        let sid = wb.style_table.intern(hdr);
        for c in 0..3 {
            wb.sheets[0].set_style_id(0, c, sid);
        }
        wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("Öğrenci Bursu".into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(1, 1, CellValue::Float(12500.5), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(
            1,
            2,
            CellValue::Text("Şubat İşlemi — ĞğŞşİı".into()),
            &mut wb.string_pool,
        );

        let tmp = std::env::temp_dir().join("anvilgrid_native_pdf_unit_test.pdf");
        let opts = ExcelPrintOptions {
            header_text: "AnvilGrid Raporu".to_string(),
            footer_text: "Gizli Belge".to_string(),
            print_headers: true,
            ..Default::default()
        };
        let rows = export_excel_print_pdf(&wb, 0, &tmp, &opts).expect("PDF dışa aktarılabilmeli");
        assert!(rows >= 2);
        let raw = std::fs::read(&tmp).expect("PDF okunabilmeli");
        assert!(raw.starts_with(b"%PDF-1.4\n"));
        let txt = String::from_utf8_lossy(&raw);
        assert!(txt.contains("/Type /Catalog"));
        assert!(txt.contains("/Gbreve"));
        assert!(txt.contains("%%EOF"));
        let _ = std::fs::remove_file(&tmp);
    }
}
