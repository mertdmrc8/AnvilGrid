//! Saf Rust, harici bağımlılıksız doğrudan çok sayfalı PDF 1.4 (ISO-32000-1) elektronik tablo dışa aktarıcısı.
//!
//! - `build_excel_print_pages` planını kullanarak Canlı Baskı Önizleme ile %100 WYSIWYG çıktı üretir.
//! - A4 / A3 / Letter ve Dikey / Yatay kağıt boyutları, kenar boşlukları, 1. satır yineleme,
//!   kılavuz çizgileri, A/B/1/2 başlıkları, hücre dolgu/yazı renkleri, kalın/italik/hizalama,
//!   üstbilgi/altbilgi, sayfa numaralandırma ve siyah-beyaz modu eksiksiz destekler.
//! - Türkçe karakterler (`Ğ ğ Ş ş İ ı Ç ç Ö ö Ü ü`) için WinAnsiEncoding + PostScript AGL
//!   `Differences` tablosu kullanır; `AnvilPress`, Chrome, Edge ve Adobe Reader'da kusursuz açılır.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use anvilgrid_core::{col_index_to_letters, round_decimal_f64, HAlign, NumberFormat, PaperSize, Workbook};

use crate::html_export::{
    build_excel_print_pages, resolve_print_margins_mm, ExcelPrintOptions, ExcelPrintScaling,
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
    let mut pages_plan = build_excel_print_pages(wb, active_sheet_idx, opts);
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

    let total_pages = pages_plan.len();
    let multi_sheet = pages_plan
        .iter()
        .map(|p| p.sheet_idx)
        .collect::<BTreeSet<_>>()
        .len()
        > 1;

    let mut page_entries: Vec<(f32, f32, String)> = Vec::with_capacity(total_pages);
    let mut total_rows_written = 0usize;
    let mut cell_buf = String::with_capacity(128);

    for (page_i, plan) in pages_plan.iter().enumerate() {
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

        let mut s = String::with_capacity(16384);
        // Temiz beyaz sayfa zemini
        s.push_str(&format!(
            "q 1 1 1 rg 0 0 {:.2} {:.2} re f Q\n",
            page_w, page_h
        ));

        let mut cur_y = page_h - margin_top;

        // Üstbilgi
        let header_line = opts.header_text.trim();
        if !header_line.is_empty() {
            let enc = encode_pdf_tr_bytes(header_line);
            let est_w = header_line.chars().count() as f32 * 4.6;
            let hx = (margin_left + (usable_w - est_w) * 0.5).max(margin_left);
            s.push_str(&format!(
                "BT /F2 8.5 Tf 0.30 0.34 0.40 rg 1 0 0 1 {:.2} {:.2} Tm ({}) Tj ET\n",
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

        let footer_reserve = 22.0_f32;
        let table_avail_h = (cur_y - (margin_bottom + footer_reserve)).max(80.0);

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

        // Satır yüksekliklerini hesapla
        let col_hdr_h = if opts.print_headers { 16.0_f32 } else { 0.0 };
        let base_row_hs: Vec<f32> = plan
            .phys_rows
            .iter()
            .map(|&r| (sheet.row_height(r) * 0.78).clamp(15.0, 56.0))
            .collect();
        let total_raw_h: f32 = col_hdr_h + base_row_hs.iter().sum::<f32>();
        let row_scale = if total_raw_h > table_avail_h {
            (table_avail_h / total_raw_h).clamp(0.45, 1.0)
        } else {
            1.0
        };
        let row_hs: Vec<f32> = base_row_hs
            .iter()
            .map(|&h| (h * row_scale).max(11.0))
            .collect();
        let eff_col_hdr_h = col_hdr_h * row_scale;
        let base_font_pt = (8.5 * col_scale.min(row_scale).clamp(0.68, 1.05)).clamp(6.0, 10.5);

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

        // Veri satırları
        for (ri, &phys_r) in plan.phys_rows.iter().enumerate() {
            let rh = row_hs[ri];
            let y_bot = cur_y - rh;
            if y_bot < margin_bottom + footer_reserve - 2.0 {
                break;
            }
            total_rows_written += 1;
            let mut x = margin_left;

            // Satır numarası başlığı (1, 2, 3...)
            if opts.print_headers {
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
                    (base_font_pt * 0.92).max(5.8),
                    tx,
                    ty,
                    r_lbl
                ));
                x += row_hdr_w;
            }

            for (ci, &c) in plan.vis_cols.iter().enumerate() {
                let cw = col_ws[ci];
                let sid = sheet.get_style_id(phys_r, c);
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
                            y_bot,
                            cw,
                            rh
                        ));
                    }
                }

                // Kılavuz çizgisi / kenarlık
                if opts.print_gridlines {
                    s.push_str(&format!(
                        "q 0.40 w 0.82 0.85 0.89 RG {:.2} {:.2} {:.2} {:.2} re S Q\n",
                        x, y_bot, cw, rh
                    ));
                }

                // Hücre metni
                cell_buf.clear();
                sheet.format_cell_into(phys_r, c, &wb.string_pool, &wb.style_table, &mut cell_buf);
                let text = cell_buf.trim();
                if !text.is_empty() {
                    let is_num = sheet
                        .columns
                        .get(c)
                        .and_then(|col| col.get_numeric(phys_r))
                        .is_some();
                    let font_key = match (st.bold, st.italic) {
                        (true, true) => "/F4",
                        (true, false) => "/F2",
                        (false, true) => "/F3",
                        (false, false) => "/F1",
                    };
                    let fpt = ((st.font_size as f32 * 0.78).clamp(6.5, 13.0)
                        * col_scale.min(row_scale).clamp(0.72, 1.05))
                    .clamp(5.8, (rh - 3.0).max(5.8));
                    let (fr, fg, fb) = if opts.black_and_white {
                        (0.08_f32, 0.08, 0.08)
                    } else if let Some(fc) = st.font_color {
                        (fc.r as f32 / 255.0, fc.g as f32 / 255.0, fc.b as f32 / 255.0)
                    } else {
                        (0.08, 0.11, 0.16)
                    };

                    // Hücre genişliğine göre metni taşmadan kırp (G02: sayısal hücrelerde eksi/basamak asla sessizce kırpılmaz!)
                    let pad_x = 3.0_f32;
                    let inner_w = (cw - pad_x * 2.0).max(6.0);
                    let max_chars = ((inner_w / (fpt * 0.52)).floor() as usize).max(1);
                    let display = if is_num {
                        let raw_num = sheet
                            .columns
                            .get(c)
                            .and_then(|col| col.get_numeric(phys_r));
                        fit_pdf_numeric_cell(text, raw_num, &st.num_fmt, max_chars)
                    } else {
                        truncate_pdf_cell(text, max_chars)
                    };
                    let est_w = display.chars().count() as f32 * fpt * 0.50;

                    let tx = match st.h_align {
                        HAlign::Right => (x + cw - pad_x - est_w).max(x + pad_x),
                        HAlign::Center => x + ((cw - est_w) * 0.5).max(pad_x),
                        HAlign::Left => x + pad_x,
                        HAlign::General => {
                            if is_num {
                                (x + cw - pad_x - est_w).max(x + pad_x)
                            } else {
                                x + pad_x
                            }
                        }
                    };
                    let ty = y_bot + (rh - fpt) * 0.5 + 1.5;

                    // Hücre içi güvenli kırpma (clip rect) ile komşu sütunlara asla taşmaz!
                    s.push_str(&format!(
                        "q {:.2} {:.2} {:.2} {:.2} re W n BT {} {:.2} Tf {:.3} {:.3} {:.3} rg 1 0 0 1 {:.2} {:.2} Tm ({}) Tj ET Q\n",
                        x + 1.0,
                        y_bot + 0.5,
                        (cw - 2.0).max(2.0),
                        (rh - 1.0).max(2.0),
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

                x += cw;
            }
            cur_y = y_bot;
        }

        // Altbilgi + Sayfa numarası
        let footer_y = margin_bottom + 6.0;
        let footer_txt = opts.footer_text.trim();
        if !footer_txt.is_empty() {
            s.push_str(&format!(
                "BT /F1 8.0 Tf 0.40 0.44 0.50 rg 1 0 0 1 {:.2} {:.2} Tm ({}) Tj ET\n",
                margin_left,
                footer_y,
                encode_pdf_tr_bytes(footer_txt)
            ));
        }
        let pg_lbl = format!("Sayfa {} / {}", page_i + 1, total_pages);
        let pg_w = pg_lbl.chars().count() as f32 * 4.3;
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
    Ok(())
}

fn fit_pdf_numeric_cell(
    text: &str,
    raw_num: Option<f64>,
    fmt: &NumberFormat,
    max_chars: usize,
) -> String {
    let single = text.replace(['\r', '\n'], " ");
    if single.chars().count() <= max_chars {
        return single;
    }
    if matches!(fmt, NumberFormat::General) {
        if let Some(val) = raw_num {
            if val.is_finite() {
                if let Some((int_part, frac_part)) = single.split_once('.') {
                    if int_part.chars().count() <= max_chars {
                        let avail_dec = max_chars
                            .saturating_sub(int_part.chars().count())
                            .saturating_sub(1);
                        let max_dec = frac_part.chars().count().min(avail_dec);
                        for d in (0..=max_dec).rev() {
                            let r = round_decimal_f64(val, d as i32, 0);
                            let cand = if d == 0 {
                                format!("{:.0}", if r == 0.0 { 0.0 } else { r })
                            } else {
                                format!("{:.*}", d, if r == 0.0 { 0.0 } else { r })
                            };
                            if cand.chars().count() <= max_chars {
                                return cand;
                            }
                        }
                    }
                }
                for prec in [2usize, 1, 0] {
                    let cand = format!("{:.*}E", prec, val);
                    let _ = cand;
                    let sci = format!("{:.*e}", prec, val).to_uppercase();
                    if sci.chars().count() <= max_chars {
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
    let count = single.chars().count();
    if count <= max_chars {
        return single;
    }
    if max_chars <= 2 {
        return single.chars().take(max_chars).collect();
    }
    let mut out: String = single.chars().take(max_chars - 1).collect();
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
