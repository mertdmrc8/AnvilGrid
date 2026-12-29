//! Excel uyumluluk okuyucusu:
//! - Excel 2003 XML SpreadsheetML (`.xml` ve XML kılıklı `.xls`/`.xlt`)
//! - HTML tabloları (`.htm`, `.html` ve Türk bankaları / e-Devlet / GİB / ERP HTML kılıklı `.xls`)
//! - MHTML tek dosya web sayfaları (`.mht`, `.mhtml` ve MHTML kılıklı `.xls`)
//! - Akıllı içerik koklama (`sniff_file_header`)

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::Path;

use base64::Engine as _;
use encoding_rs::{Encoding, UTF_16BE, UTF_16LE, WINDOWS_1254};
use quick_xml::events::Event;
use quick_xml::Reader;

use anvilgrid_core::{
    CellStyle, CellValue, NumberFormat, Sheet, StyleId, Workbook, EXCEL_MAX_COLS, EXCEL_MAX_ROWS,
};

use crate::IoError;

/// XML / HTML / MHTML dosyaları için güvenli üst dosya boyutu sınırı (128 MiB).
pub const MAX_COMPAT_FILE_BYTES: u64 = 128 * 1024 * 1024;
/// Tek bir dosyadan üretilebilecek maksimum çalışma sayfası sayısı.
pub const MAX_COMPAT_SHEETS: usize = 256;
/// HTML `colspan` üst sınırı (kötü amaçlı/bozuk tablolarda bellek taşmasını önler).
const MAX_HTML_COLSPAN: usize = 256;
/// HTML `rowspan` üst sınırı (kötü amaçlı/bozuk tablolarda bellek taşmasını önler).
const MAX_HTML_ROWSPAN: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SniffedFormat {
    Zip,
    Ole2,
    SpreadsheetMl,
    Mhtml,
    Html,
    DelimitedText,
    BinaryUnknown,
}

/// Dosyanın ilk ~4 KiB başlık baytlarını okuyarak gerçek içerik biçimini algılar.
pub fn sniff_file_header(path: &Path) -> Result<SniffedFormat, IoError> {
    let mut f = File::open(path)?;
    let mut buf = [0u8; 4096];
    let n = f.read(&mut buf)?;
    Ok(sniff_header_bytes(&buf[..n]))
}

pub fn sniff_header_bytes(raw: &[u8]) -> SniffedFormat {
    if raw.len() >= 4
        && (raw.starts_with(b"PK\x03\x04")
            || raw.starts_with(b"PK\x05\x06")
            || raw.starts_with(b"PK\x07\x08"))
    {
        return SniffedFormat::Zip;
    }
    if raw.len() >= 8 && raw.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        return SniffedFormat::Ole2;
    }

    // UTF-16 BOM algılandıysa metin olarak çözerek kokla
    let decoded_utf16: Option<String> = if raw.starts_with(&[0xFF, 0xFE]) {
        Some(UTF_16LE.decode(&raw[2..]).0.into_owned())
    } else if raw.starts_with(&[0xFE, 0xFF]) {
        Some(UTF_16BE.decode(&raw[2..]).0.into_owned())
    } else {
        None
    };

    let text_cow: std::borrow::Cow<'_, str> = if let Some(ref s) = decoded_utf16 {
        std::borrow::Cow::Borrowed(s.as_str())
    } else {
        let stripped = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(raw);
        // NUL bayt içeren ikili dosyaları metin olarak sınıflandırma
        if stripped.contains(&0u8) {
            return SniffedFormat::BinaryUnknown;
        }
        String::from_utf8_lossy(stripped)
    };

    let lower = text_cow.to_ascii_lowercase();
    let trimmed = lower.trim_start();

    // 1. Excel 2003 XML SpreadsheetML
    if lower.contains("urn:schemas-microsoft-com:office:spreadsheet")
        || (lower.contains("mso-application") && lower.contains("excel.sheet"))
        || (lower.contains("<workbook")
            && (lower.contains("<worksheet")
                || lower.contains("xmlns:ss=")
                || lower.contains("office:spreadsheet")))
    {
        return SniffedFormat::SpreadsheetMl;
    }

    // 2. MHTML (MIME multipart/related veya MIME başlıkları)
    let mut head_end = trimmed.len().min(1024);
    while head_end > 0 && !trimmed.is_char_boundary(head_end) {
        head_end -= 1;
    }
    let head_prefix = &trimmed[..head_end];
    if head_prefix.contains("mime-version:")
        && (head_prefix.contains("multipart/related")
            || head_prefix.contains("content-type:")
            || head_prefix.contains("content-transfer-encoding:"))
    {
        return SniffedFormat::Mhtml;
    }
    if head_prefix.starts_with("content-type:") && head_prefix.contains("multipart/related") {
        return SniffedFormat::Mhtml;
    }

    // 3. HTML / XHTML tabloları
    if trimmed.starts_with("<!doctype html")
        || trimmed.starts_with("<html")
        || trimmed.starts_with("<table")
        || trimmed.starts_with("<head")
        || trimmed.starts_with("<meta")
        || trimmed.starts_with("<style")
        || trimmed.starts_with("<body")
        || trimmed.starts_with("<tr")
        || trimmed.starts_with("<thead")
        || trimmed.starts_with("<tbody")
        || (trimmed.starts_with("<!--")
            && (lower.contains("<html") || lower.contains("<table") || lower.contains("<meta")))
        || (trimmed.starts_with("<?xml")
            && (lower.contains("<html") || lower.contains("xhtml") || lower.contains("<table")))
        || (trimmed.starts_with('<')
            && (lower.contains("<table") && (lower.contains("<tr") || lower.contains("<td"))))
    {
        return SniffedFormat::Html;
    }

    SniffedFormat::DelimitedText
}

fn read_bounded_bytes(path: &Path) -> Result<Vec<u8>, IoError> {
    let meta = std::fs::metadata(path)?;
    if meta.len() > MAX_COMPAT_FILE_BYTES {
        return Err(IoError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "Dosya güvenli boyut sınırını ({} MiB) aşıyor ({} MiB)",
                MAX_COMPAT_FILE_BYTES / (1024 * 1024),
                meta.len() / (1024 * 1024)
            ),
        )));
    }
    let mut f = File::open(path)?;
    let mut buf = Vec::with_capacity((meta.len() as usize).min(4 * 1024 * 1024));
    f.read_to_end(&mut buf)?;
    Ok(buf)
}

/// Dosya veya MHTML parçası baytlarını UTF-8 / BOM / UTF-16 / `encoding` / `charset` / Windows-1254
/// algılamasıyla temiz UTF-8 metnine dönüştürür.
pub fn decode_text_bytes(raw: &[u8], declared_charset: Option<&str>) -> String {
    if let Some(rest) = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return match std::str::from_utf8(rest) {
            Ok(s) => s.to_string(),
            Err(_) => WINDOWS_1254.decode(rest).0.into_owned(),
        };
    }
    if let Some(rest) = raw.strip_prefix(&[0xFF, 0xFE]) {
        return UTF_16LE.decode(rest).0.into_owned();
    }
    if let Some(rest) = raw.strip_prefix(&[0xFE, 0xFF]) {
        return UTF_16BE.decode(rest).0.into_owned();
    }

    let hint_owned = declared_charset
        .map(|s| s.trim().trim_matches('"').trim_matches('\'').to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| detect_declared_charset(raw));

    if let Some(ref label) = hint_owned {
        let low = label.to_ascii_lowercase();
        if low == "utf-8" || low == "utf8" {
            return match std::str::from_utf8(raw) {
                Ok(s) => s.to_string(),
                Err(_) => WINDOWS_1254.decode(raw).0.into_owned(),
            };
        }
        if matches!(
            low.as_str(),
            "windows-1254" | "cp1254" | "iso-8859-9" | "latin5" | "turkish" | "csisolatin5"
        ) {
            return WINDOWS_1254.decode(raw).0.into_owned();
        }
        if let Some(enc) = Encoding::for_label(low.as_bytes()) {
            return enc.decode(raw).0.into_owned();
        }
    }

    match std::str::from_utf8(raw) {
        Ok(s) => s.to_string(),
        Err(_) => WINDOWS_1254.decode(raw).0.into_owned(),
    }
}

fn detect_declared_charset(raw: &[u8]) -> Option<String> {
    let sample = &raw[..raw.len().min(4096)];
    let ascii = String::from_utf8_lossy(sample);
    let low = ascii.to_ascii_lowercase();

    // 1. XML prolog: <?xml ... encoding="windows-1254"?>
    if let Some(xml_start) = low.find("<?xml") {
        if let Some(xml_end_rel) = low[xml_start..].find("?>") {
            let prolog = &ascii[xml_start..xml_start + xml_end_rel];
            let prolog_low = &low[xml_start..xml_start + xml_end_rel];
            if let Some(enc) = extract_param_value(prolog, prolog_low, "encoding") {
                return Some(enc);
            }
        }
    }

    // 2. HTML <meta charset="..."> veya <meta http-equiv="Content-Type" content="text/html; charset=...">
    if let Some(cs) = extract_param_value(&ascii, &low, "charset") {
        return Some(cs);
    }

    None
}

fn extract_param_value(orig: &str, low: &str, key: &str) -> Option<String> {
    let mut search_from = 0usize;
    while let Some(rel) = low[search_from..].find(key) {
        let pos = search_from + rel;
        let before_ok = pos == 0
            || !orig.as_bytes()[pos - 1].is_ascii_alphanumeric()
                && orig.as_bytes()[pos - 1] != b'-';
        let after = pos + key.len();
        search_from = after;
        if !before_ok || after >= orig.len() {
            continue;
        }
        let rest = &orig[after..];
        let rest_trim = rest.trim_start();
        let Some(after_eq) = rest_trim.strip_prefix('=') else {
            continue;
        };
        let val_start = after_eq.trim_start();
        let val = if let Some(q) = val_start.strip_prefix('"') {
            q.split('"').next().unwrap_or("")
        } else if let Some(q) = val_start.strip_prefix('\'') {
            q.split('\'').next().unwrap_or("")
        } else {
            val_start
                .split(|c: char| {
                    c.is_ascii_whitespace() || c == ';' || c == '>' || c == '"' || c == '\''
                })
                .next()
                .unwrap_or("")
        };
        let clean = val.trim();
        if !clean.is_empty() && clean.len() <= 40 {
            return Some(clean.to_string());
        }
    }
    None
}

fn sanitize_sheet_name(raw: &str, fallback_idx: usize, used: &mut HashSet<String>) -> String {
    let mut clean: String = raw
        .trim()
        .chars()
        .map(|c| match c {
            ':' | '\\' | '/' | '?' | '*' | '[' | ']' => '_',
            c if c.is_control() => ' ',
            other => other,
        })
        .collect();
    clean = clean.trim().chars().take(31).collect();
    if clean.is_empty() {
        clean = format!("Sayfa{}", fallback_idx);
    }
    let mut candidate = clean.clone();
    let mut suffix = 2usize;
    while !used.insert(candidate.to_lowercase()) {
        let suf = format!("_{suffix}");
        let max_base = 31usize.saturating_sub(suf.len());
        let base: String = clean.chars().take(max_base).collect();
        candidate = format!("{base}{suf}");
        suffix += 1;
    }
    candidate
}

// ============================================================================
// 1. Excel 2003 XML SpreadsheetML Okuyucu
// ============================================================================

/// Excel 2003 XML SpreadsheetML (`.xml` veya XML kılıklı `.xls`) dosyasını `Workbook` olarak okur.
pub fn read_spreadsheetml_xml(path: &Path) -> Result<Workbook, IoError> {
    let raw = read_bounded_bytes(path)?;
    let decoded = decode_text_bytes(&raw, None);
    let mut wb = parse_spreadsheetml_str(&decoded)?;
    wb.file_path = Some(path.to_path_buf());
    wb.mark_clean();
    Ok(wb)
}

fn parse_spreadsheetml_str(xml_text: &str) -> Result<Workbook, IoError> {
    let mut reader = Reader::from_str(xml_text);
    reader.config_mut().trim_text(false);

    let mut wb = Workbook::new_empty();
    wb.sheets.clear();
    let mut used_names: HashSet<String> = HashSet::new();

    let mut date_tr_style: Option<StyleId> = None;
    let mut saw_spreadsheetml = false;

    let mut cur_sheet: Option<Sheet> = None;
    let mut in_table = false;
    let mut cur_row: usize = 0;
    let mut has_started_row = false;
    let mut next_col: usize = 0;
    let mut cur_col: usize = 0;
    let mut in_cell = false;
    let mut in_comment = false;
    let mut in_data = false;
    let mut cur_data_type = String::new();
    let mut data_buf = String::with_capacity(128);
    let mut comment_buf = String::new();
    let mut next_col_def: usize = 0;

    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) => match e.local_name().as_ref() {
                b"Workbook" => {
                    saw_spreadsheetml = true;
                }
                b"Worksheet" => {
                    saw_spreadsheetml = true;
                    if wb.sheets.len() >= MAX_COMPAT_SHEETS {
                        return Err(IoError::Xml(format!(
                            "Çalışma kitabındaki sayfa sayısı güvenli sınırı ({MAX_COMPAT_SHEETS}) aşıyor"
                        )));
                    }
                    let raw_name = attr_str_local(e, b"Name").unwrap_or_default();
                    let name = sanitize_sheet_name(&raw_name, wb.sheets.len() + 1, &mut used_names);
                    cur_sheet = Some(Sheet::new(name));
                    in_table = false;
                    cur_row = 0;
                    has_started_row = false;
                    next_col_def = 0;
                }
                b"Table" if cur_sheet.is_some() => {
                    in_table = true;
                    cur_row = 0;
                    has_started_row = false;
                    next_col_def = 0;
                }
                b"Column" if in_table => {
                    apply_ss_column(e, cur_sheet.as_mut(), &mut next_col_def);
                }
                b"Row" if in_table => {
                    if let Some(idx_1based) = attr_usize_local(e, b"Index") {
                        cur_row = idx_1based.saturating_sub(1);
                    } else if has_started_row {
                        cur_row = cur_row.saturating_add(1);
                    }
                    has_started_row = true;
                    next_col = 0;
                    if cur_row < EXCEL_MAX_ROWS {
                        if let (Some(sh), Some(ht)) = (
                            cur_sheet.as_mut(),
                            attr_str_local(e, b"Height")
                                .and_then(|s| s.parse::<f32>().ok())
                                .filter(|v| v.is_finite() && *v > 0.0),
                        ) {
                            sh.set_row_height(cur_row, (ht / 0.75).clamp(14.0, 320.0));
                        }
                    }
                }
                b"Cell" if in_table => {
                    in_cell = true;
                    in_comment = false;
                    in_data = false;
                    data_buf.clear();
                    comment_buf.clear();
                    cur_data_type.clear();
                    if let Some(idx_1based) = attr_usize_local(e, b"Index") {
                        cur_col = idx_1based.saturating_sub(1);
                    } else {
                        cur_col = next_col;
                    }
                    let cur_merge_across = attr_usize_local(e, b"MergeAcross")
                        .unwrap_or(0)
                        .min(EXCEL_MAX_COLS.saturating_sub(1));
                    let cur_merge_down = attr_usize_local(e, b"MergeDown")
                        .unwrap_or(0)
                        .min(EXCEL_MAX_ROWS.saturating_sub(1));
                    next_col = cur_col
                        .saturating_add(1)
                        .saturating_add(cur_merge_across);

                    if (cur_merge_across > 0 || cur_merge_down > 0)
                        && cur_row < EXCEL_MAX_ROWS
                        && cur_col < EXCEL_MAX_COLS
                    {
                        if let Some(sh) = cur_sheet.as_mut() {
                            let r1 = cur_row
                                .saturating_add(cur_merge_down)
                                .min(EXCEL_MAX_ROWS - 1);
                            let c1 = cur_col
                                .saturating_add(cur_merge_across)
                                .min(EXCEL_MAX_COLS - 1);
                            sh.merged_ranges.push((
                                cur_row as u32,
                                cur_col as u32,
                                r1 as u32,
                                c1 as u32,
                            ));
                        }
                    }
                }
                b"Comment" if in_cell => {
                    in_comment = true;
                    comment_buf.clear();
                }
                b"Data" if in_cell && !in_comment => {
                    in_data = true;
                    data_buf.clear();
                    cur_data_type = attr_str_local(e, b"Type").unwrap_or_default();
                }
                _ => {}
            },
            Ok(Event::Empty(ref e)) => match e.local_name().as_ref() {
                b"Column" if in_table => {
                    apply_ss_column(e, cur_sheet.as_mut(), &mut next_col_def);
                }
                b"Row" if in_table => {
                    if let Some(idx_1based) = attr_usize_local(e, b"Index") {
                        cur_row = idx_1based.saturating_sub(1);
                    } else if has_started_row {
                        cur_row = cur_row.saturating_add(1);
                    }
                    has_started_row = true;
                    next_col = 0;
                }
                b"Cell" if in_table => {
                    let c = if let Some(idx_1based) = attr_usize_local(e, b"Index") {
                        idx_1based.saturating_sub(1)
                    } else {
                        next_col
                    };
                    let ma = attr_usize_local(e, b"MergeAcross")
                        .unwrap_or(0)
                        .min(EXCEL_MAX_COLS.saturating_sub(1));
                    let md = attr_usize_local(e, b"MergeDown")
                        .unwrap_or(0)
                        .min(EXCEL_MAX_ROWS.saturating_sub(1));
                    next_col = c.saturating_add(1).saturating_add(ma);
                    if (ma > 0 || md > 0) && cur_row < EXCEL_MAX_ROWS && c < EXCEL_MAX_COLS {
                        if let Some(sh) = cur_sheet.as_mut() {
                            let r1 = cur_row.saturating_add(md).min(EXCEL_MAX_ROWS - 1);
                            let c1 = c.saturating_add(ma).min(EXCEL_MAX_COLS - 1);
                            sh.merged_ranges
                                .push((cur_row as u32, c as u32, r1 as u32, c1 as u32));
                        }
                    }
                }
                _ => {}
            },
            Ok(Event::Text(ref e)) => {
                if in_comment {
                    if let Ok(t) = e.unescape() {
                        comment_buf.push_str(&t);
                    }
                } else if in_data {
                    if let Ok(t) = e.unescape() {
                        data_buf.push_str(&t);
                    }
                }
            }
            Ok(Event::CData(ref e)) => {
                if let Ok(t) = std::str::from_utf8(e.as_ref()) {
                    if in_comment {
                        comment_buf.push_str(t);
                    } else if in_data {
                        data_buf.push_str(t);
                    }
                }
            }
            Ok(Event::End(ref e)) => match e.local_name().as_ref() {
                b"Comment" if in_comment => {
                    in_comment = false;
                    if cur_row < EXCEL_MAX_ROWS && cur_col < EXCEL_MAX_COLS {
                        let txt = comment_buf.trim();
                        if !txt.is_empty() {
                            if let Some(sh) = cur_sheet.as_mut() {
                                sh.comments
                                    .insert((cur_row as u32, cur_col as u32), txt.to_string());
                            }
                        }
                    }
                }
                b"Data" if in_data => {
                    in_data = false;
                    if cur_row < EXCEL_MAX_ROWS && cur_col < EXCEL_MAX_COLS {
                        if let Some(sh) = cur_sheet.as_mut() {
                            write_spreadsheetml_cell(
                                sh,
                                cur_row,
                                cur_col,
                                &cur_data_type,
                                &data_buf,
                                &mut wb,
                                &mut date_tr_style,
                            );
                        }
                    }
                }
                b"Cell" => {
                    in_cell = false;
                    in_comment = false;
                    in_data = false;
                }
                b"Table" => {
                    in_table = false;
                }
                b"Worksheet" => {
                    if let Some(mut sh) = cur_sheet.take() {
                        if sh.row_count == 0 {
                            sh.ensure_dimensions(100, 26);
                        } else {
                            sh.finalize_dimensions();
                        }
                        wb.sheets.push(sh);
                    }
                    in_table = false;
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(e) => return Err(IoError::Xml(e.to_string())),
            _ => {}
        }
    }

    if !saw_spreadsheetml && wb.sheets.is_empty() {
        return Err(IoError::Xml(
            "Geçerli bir Excel 2003 XML (SpreadsheetML) çalışma kitabı bulunamadı".to_string(),
        ));
    }

    if wb.sheets.is_empty() {
        let mut s = Sheet::new("Sayfa1");
        s.ensure_dimensions(100, 26);
        wb.sheets.push(s);
    }
    wb.active_sheet = 0;
    Ok(wb)
}

fn apply_ss_column(
    e: &quick_xml::events::BytesStart<'_>,
    sheet: Option<&mut Sheet>,
    next_col_def: &mut usize,
) {
    let start = if let Some(idx_1based) = attr_usize_local(e, b"Index") {
        idx_1based.saturating_sub(1)
    } else {
        *next_col_def
    };
    let span = attr_usize_local(e, b"Span").unwrap_or(0).min(1024);
    *next_col_def = start.saturating_add(1).saturating_add(span);
    if let (Some(sh), Some(w_pt)) = (
        sheet,
        attr_str_local(e, b"Width")
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v > 0.0),
    ) {
        let px = (w_pt / 0.75).clamp(28.0, 500.0);
        let end = start.saturating_add(span).min(1023);
        for c in start..=end {
            sh.set_col_width(c, px);
        }
    }
}

fn write_spreadsheetml_cell(
    sheet: &mut Sheet,
    row: usize,
    col: usize,
    ss_type: &str,
    raw_val: &str,
    wb: &mut Workbook,
    date_tr_style: &mut Option<StyleId>,
) {
    if raw_val.is_empty() {
        return;
    }
    match ss_type.to_ascii_lowercase().as_str() {
        "number" => {
            let t = raw_val.trim();
            if !t.contains('.') && !t.contains('e') && !t.contains('E') {
                if let Ok(iv) = t.parse::<i64>() {
                    sheet.set_cell_raw(row, col, CellValue::Int(iv), &mut wb.string_pool);
                    return;
                }
            }
            if let Ok(fv) = t.parse::<f64>() {
                if fv.is_finite() {
                    sheet.set_cell_raw(row, col, CellValue::Float(fv), &mut wb.string_pool);
                    return;
                }
            }
            let id = wb.string_pool.intern(raw_val);
            sheet.set_text_id_raw(row, col, id);
        }
        "datetime" => {
            if let Some(serial) = parse_iso8601_datetime_to_excel_serial(raw_val.trim()) {
                let sid = *date_tr_style.get_or_insert_with(|| {
                    let mut st = CellStyle::default();
                    st.num_fmt = NumberFormat::DateTr;
                    wb.style_table.intern(st)
                });
                sheet.set_cell_raw(row, col, CellValue::Date(serial), &mut wb.string_pool);
                sheet.set_style_id(row, col, sid);
            } else {
                let id = wb.string_pool.intern(raw_val.trim());
                sheet.set_text_id_raw(row, col, id);
            }
        }
        "boolean" => {
            let t = raw_val.trim();
            let b = t == "1" || t.eq_ignore_ascii_case("true");
            sheet.set_cell_raw(row, col, CellValue::Bool(b), &mut wb.string_pool);
        }
        "error" => {
            sheet.set_cell_raw(
                row,
                col,
                CellValue::Error(raw_val.trim().to_string()),
                &mut wb.string_pool,
            );
        }
        "string" => {
            let id = wb.string_pool.intern(raw_val);
            sheet.set_text_id_raw(row, col, id);
        }
        _ => {
            let (val, fmt) = parse_compat_cell_value(raw_val, false);
            apply_parsed_cell(sheet, row, col, val, fmt, wb, &mut HashMap::new());
        }
    }
}

fn attr_str_local(e: &quick_xml::events::BytesStart<'_>, local_key: &[u8]) -> Option<String> {
    for a in e.attributes().flatten() {
        if a.key.local_name().as_ref() == local_key {
            return a.unescape_value().ok().map(|v| v.into_owned());
        }
    }
    None
}

fn attr_usize_local(e: &quick_xml::events::BytesStart<'_>, local_key: &[u8]) -> Option<usize> {
    attr_str_local(e, local_key)?.trim().parse::<usize>().ok()
}

// ============================================================================
// 2. MHTML (`.mht`, `.mhtml` & MHTML kılıklı `.xls`) Okuyucu
// ============================================================================

/// MHTML (MIME `multipart/related` veya tek parça `quoted-printable` / `base64`) dosyasını `Workbook` olarak okur.
pub fn read_mhtml_table(path: &Path) -> Result<Workbook, IoError> {
    let raw = read_bounded_bytes(path)?;
    let html_docs = extract_mhtml_html_documents(&raw);
    let default_stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Sayfa1");
    let mut wb = build_workbook_from_html_docs(&html_docs, default_stem);
    wb.file_path = Some(path.to_path_buf());
    wb.mark_clean();
    Ok(wb)
}

/// HTML (`.htm`, `.html` veya HTML kılıklı `.xls`) dosyasını `Workbook` olarak okur.
pub fn read_html_table(path: &Path) -> Result<Workbook, IoError> {
    let raw = read_bounded_bytes(path)?;
    let decoded = decode_text_bytes(&raw, None);
    let default_stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Sayfa1");
    let mut wb = build_workbook_from_html_docs(&[decoded], default_stem);
    wb.file_path = Some(path.to_path_buf());
    wb.mark_clean();
    Ok(wb)
}

fn extract_mhtml_html_documents(raw: &[u8]) -> Vec<String> {
    let Some((header_bytes, body_bytes)) = split_mime_header_body(raw) else {
        return vec![decode_text_bytes(raw, None)];
    };
    let headers = parse_mime_headers(header_bytes);
    let top_ct = headers.get("content-type").cloned().unwrap_or_default();
    let top_cte = headers
        .get("content-transfer-encoding")
        .cloned()
        .unwrap_or_default();

    if let Some(boundary) = extract_mime_param(&top_ct, "boundary") {
        let mut table_docs: Vec<String> = Vec::new();
        let mut fallback_html_docs: Vec<String> = Vec::new();
        for part in split_multipart_parts(body_bytes, &boundary) {
            let Some((p_hdr_bytes, p_body)) = split_mime_header_body(part) else {
                continue;
            };
            let p_hdrs = parse_mime_headers(p_hdr_bytes);
            let p_ct = p_hdrs.get("content-type").cloned().unwrap_or_default();
            let p_ct_low = p_ct.to_ascii_lowercase();
            let is_html = p_ct_low.is_empty()
                || p_ct_low.contains("text/html")
                || p_ct_low.contains("application/xhtml");
            if !is_html {
                continue;
            }
            let p_cte = p_hdrs
                .get("content-transfer-encoding")
                .map(|s| s.as_str())
                .unwrap_or("");
            let decoded_bytes = decode_transfer_encoding(p_body, p_cte);
            let charset = extract_mime_param(&p_ct, "charset");
            let html = decode_text_bytes(&decoded_bytes, charset.as_deref());
            let low = html.to_ascii_lowercase();
            if low.contains("<table") {
                table_docs.push(html);
            } else if low.contains("<html") || low.contains("<body") {
                fallback_html_docs.push(html);
            }
        }
        if !table_docs.is_empty() {
            return table_docs;
        }
        if !fallback_html_docs.is_empty() {
            return fallback_html_docs;
        }
    }

    // Tek parçalı MHTML (boundary yok, doğrudan MIME başlıkları + HTML gövdesi)
    if !top_ct.is_empty() || !top_cte.is_empty() || headers.contains_key("mime-version") {
        let decoded_bytes = decode_transfer_encoding(body_bytes, &top_cte);
        let charset = extract_mime_param(&top_ct, "charset");
        return vec![decode_text_bytes(&decoded_bytes, charset.as_deref())];
    }

    vec![decode_text_bytes(raw, None)]
}

fn split_mime_header_body(raw: &[u8]) -> Option<(&[u8], &[u8])> {
    let mut i = 0usize;
    while i + 1 < raw.len() {
        if i + 3 < raw.len()
            && raw[i] == b'\r'
            && raw[i + 1] == b'\n'
            && raw[i + 2] == b'\r'
            && raw[i + 3] == b'\n'
        {
            return Some((&raw[..i], &raw[i + 4..]));
        }
        if raw[i] == b'\n' && raw[i + 1] == b'\n' {
            return Some((&raw[..i], &raw[i + 2..]));
        }
        i += 1;
    }
    None
}

fn parse_mime_headers(header_bytes: &[u8]) -> HashMap<String, String> {
    let text = String::from_utf8_lossy(header_bytes);
    let mut map: HashMap<String, String> = HashMap::new();
    let mut last_key: Option<String> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.starts_with(' ') || line.starts_with('\t') {
            if let Some(ref k) = last_key {
                if let Some(val) = map.get_mut(k) {
                    val.push(' ');
                    val.push_str(line.trim());
                }
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            map.insert(key.clone(), val);
            last_key = Some(key);
        }
    }
    map
}

fn extract_mime_param(header_val: &str, param_name: &str) -> Option<String> {
    let low = header_val.to_ascii_lowercase();
    extract_param_value(header_val, &low, param_name)
}

fn split_multipart_parts<'a>(body: &'a [u8], boundary: &str) -> Vec<&'a [u8]> {
    let delim = format!("--{boundary}");
    let delim_bytes = delim.as_bytes();
    let mut positions: Vec<usize> = Vec::new();
    let mut i = 0usize;
    while i + delim_bytes.len() <= body.len() {
        if &body[i..i + delim_bytes.len()] == delim_bytes {
            let at_line_start = i == 0 || body[i - 1] == b'\n' || body[i - 1] == b'\r';
            if at_line_start {
                positions.push(i);
                i += delim_bytes.len();
                continue;
            }
        }
        i += 1;
    }

    let mut parts = Vec::new();
    for idx in 0..positions.len() {
        let mut start = positions[idx] + delim_bytes.len();
        if body.get(start..start + 2) == Some(b"--") {
            break;
        }
        if body.get(start) == Some(&b'\r') {
            start += 1;
        }
        if body.get(start) == Some(&b'\n') {
            start += 1;
        }
        let mut end = if idx + 1 < positions.len() {
            positions[idx + 1]
        } else {
            body.len()
        };
        if end > start && body[end - 1] == b'\n' {
            end -= 1;
        }
        if end > start && body[end - 1] == b'\r' {
            end -= 1;
        }
        if start < end {
            parts.push(&body[start..end]);
        }
    }
    parts
}

fn decode_transfer_encoding(body: &[u8], cte: &str) -> Vec<u8> {
    match cte.trim().to_ascii_lowercase().as_str() {
        "quoted-printable" => decode_quoted_printable(body),
        "base64" => {
            let cleaned: Vec<u8> = body
                .iter()
                .copied()
                .filter(|b| !b.is_ascii_whitespace())
                .collect();
            base64::engine::general_purpose::STANDARD
                .decode(&cleaned)
                .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(&cleaned))
                .unwrap_or_else(|_| body.to_vec())
        }
        _ => body.to_vec(),
    }
}

fn decode_quoted_printable(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0usize;
    while i < input.len() {
        if input[i] == b'=' {
            if i + 2 < input.len() && input[i + 1] == b'\r' && input[i + 2] == b'\n' {
                i += 3;
                continue;
            }
            if i + 1 < input.len() && input[i + 1] == b'\n' {
                i += 2;
                continue;
            }
            if i + 2 < input.len() {
                if let (Some(hi), Some(lo)) = (hex_val(input[i + 1]), hex_val(input[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(input[i]);
        i += 1;
    }
    out
}

#[inline]
fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

// ============================================================================
// 3. HTML Tablo Ayrıştırıcı (`<table>`, `<tr>`, `<th>`, `<td>`, `colspan`/`rowspan`)
// ============================================================================

struct HtmlCellRaw {
    row: usize,
    col: usize,
    text: String,
    is_header: bool,
    force_text: bool,
}

struct HtmlTableParsed {
    caption: String,
    cells: Vec<HtmlCellRaw>,
    merges: Vec<(u32, u32, u32, u32)>,
}

struct HtmlTableBuilder {
    caption: String,
    in_caption: bool,
    cur_row: usize,
    row_open: bool,
    row_has_cells: bool,
    cur_col: usize,
    occupied: HashSet<(usize, usize)>,
    active_cell: Option<HtmlCellRaw>,
    cells: Vec<HtmlCellRaw>,
    merges: Vec<(u32, u32, u32, u32)>,
}

impl HtmlTableBuilder {
    fn new() -> Self {
        Self {
            caption: String::new(),
            in_caption: false,
            cur_row: 0,
            row_open: false,
            row_has_cells: false,
            cur_col: 0,
            occupied: HashSet::new(),
            active_cell: None,
            cells: Vec::new(),
            merges: Vec::new(),
        }
    }

    fn flush_cell(&mut self) {
        if let Some(cell) = self.active_cell.take() {
            if !cell.text.trim().is_empty() {
                self.cells.push(cell);
            }
        }
    }

    fn start_row(&mut self) {
        self.flush_cell();
        if self.row_open && self.row_has_cells {
            self.cur_row = self.cur_row.saturating_add(1);
        }
        self.row_open = true;
        self.row_has_cells = false;
        self.cur_col = 0;
    }

    fn end_row(&mut self) {
        self.flush_cell();
        if self.row_open {
            if self.row_has_cells {
                self.cur_row = self.cur_row.saturating_add(1);
            }
            self.row_open = false;
            self.row_has_cells = false;
            self.cur_col = 0;
        }
    }

    fn start_cell(&mut self, is_header: bool, attrs: &str) {
        self.flush_cell();
        if !self.row_open {
            self.row_open = true;
            self.cur_col = 0;
        }
        while self.cur_col < EXCEL_MAX_COLS && self.occupied.contains(&(self.cur_row, self.cur_col))
        {
            self.cur_col += 1;
        }
        let col = self.cur_col;
        let row = self.cur_row;
        let colspan = parse_html_attr_usize(attrs, "colspan")
            .unwrap_or(1)
            .clamp(1, MAX_HTML_COLSPAN);
        let rowspan = parse_html_attr_usize(attrs, "rowspan")
            .unwrap_or(1)
            .clamp(1, MAX_HTML_ROWSPAN);

        let effective_cs = colspan.min(EXCEL_MAX_COLS.saturating_sub(col).max(1));
        let effective_rs = rowspan.min(EXCEL_MAX_ROWS.saturating_sub(row).max(1));

        if row < EXCEL_MAX_ROWS && col < EXCEL_MAX_COLS {
            for dr in 0..effective_rs {
                for dc in 0..effective_cs {
                    self.occupied.insert((row + dr, col + dc));
                }
            }
            if effective_cs > 1 || effective_rs > 1 {
                self.merges.push((
                    row as u32,
                    col as u32,
                    (row + effective_rs - 1) as u32,
                    (col + effective_cs - 1) as u32,
                ));
            }
            let force_text = attrs_force_excel_text(attrs);
            self.active_cell = Some(HtmlCellRaw {
                row,
                col,
                text: String::new(),
                is_header,
                force_text,
            });
        }
        self.row_has_cells = true;
        self.cur_col = col.saturating_add(effective_cs);
    }

    fn finish(mut self) -> HtmlTableParsed {
        self.flush_cell();
        HtmlTableParsed {
            caption: self.caption,
            cells: self.cells,
            merges: self.merges,
        }
    }
}

fn build_workbook_from_html_docs(docs: &[String], default_stem: &str) -> Workbook {
    let mut wb = Workbook::new_empty();
    wb.sheets.clear();
    let mut used_names: HashSet<String> = HashSet::new();
    let mut style_cache: HashMap<CompatStyleKey, StyleId> = HashMap::new();

    for doc in docs {
        let (doc_title, tables) = parse_html_document_tables(doc);
        let non_empty: Vec<HtmlTableParsed> = tables
            .into_iter()
            .filter(|t| !t.cells.is_empty())
            .collect();

        for (t_idx, table) in non_empty.iter().enumerate() {
            if wb.sheets.len() >= MAX_COMPAT_SHEETS {
                break;
            }
            let raw_name = if !table.caption.trim().is_empty() {
                table.caption.trim().to_string()
            } else if non_empty.len() == 1 && !doc_title.trim().is_empty() {
                doc_title.trim().to_string()
            } else if wb.sheets.is_empty() && non_empty.len() == 1 && docs.len() == 1 {
                default_stem.to_string()
            } else if !doc_title.trim().is_empty() {
                format!("{} {}", doc_title.trim(), t_idx + 1)
            } else {
                format!("Sayfa{}", wb.sheets.len() + 1)
            };
            let sheet_name = sanitize_sheet_name(&raw_name, wb.sheets.len() + 1, &mut used_names);
            let mut sheet = Sheet::new(sheet_name);

            for &(r0, c0, r1, c1) in &table.merges {
                sheet.merged_ranges.push((r0, c0, r1, c1));
            }
            for cell in &table.cells {
                if cell.row >= EXCEL_MAX_ROWS || cell.col >= EXCEL_MAX_COLS {
                    continue;
                }
                let decoded = decode_html_entities(&cell.text);
                let normalized = normalize_html_cell_text(&decoded);
                if normalized.is_empty() {
                    continue;
                }
                if cell.force_text || cell.is_header {
                    let id = wb.string_pool.intern(&normalized);
                    sheet.set_text_id_raw(cell.row, cell.col, id);
                    if cell.is_header {
                        let sid = get_or_intern_compat_style(
                            &mut wb,
                            &mut style_cache,
                            CompatStyleKey::HeaderBold,
                        );
                        sheet.set_style_id(cell.row, cell.col, sid);
                    }
                } else {
                    let (val, fmt) = parse_compat_cell_value(&normalized, false);
                    apply_parsed_cell(
                        &mut sheet,
                        cell.row,
                        cell.col,
                        val,
                        fmt,
                        &mut wb,
                        &mut style_cache,
                    );
                }
            }
            if sheet.row_count == 0 {
                sheet.ensure_dimensions(100, 26);
            } else {
                sheet.finalize_dimensions();
            }
            wb.sheets.push(sheet);
        }
    }

    if wb.sheets.is_empty() {
        let sheet_name = sanitize_sheet_name(default_stem, 1, &mut used_names);
        let mut s = Sheet::new(sheet_name);
        s.ensure_dimensions(100, 26);
        wb.sheets.push(s);
    }
    wb.active_sheet = 0;
    wb
}

fn parse_html_document_tables(html: &str) -> (String, Vec<HtmlTableParsed>) {
    let bytes = html.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    let mut title = String::new();
    let mut in_title = false;
    let mut skip_raw_tag: Option<&'static str> = None;
    let mut table_stack: Vec<HtmlTableBuilder> = Vec::new();
    let mut completed_tables: Vec<HtmlTableParsed> = Vec::new();

    while i < len {
        if let Some(end_tag) = skip_raw_tag {
            // `<script>`, `<style>`, `<noscript>` içeriğini kapanış etiketine kadar atla
            if let Some(rel) = find_ascii_case_insensitive(&html[i..], end_tag) {
                i += rel + end_tag.len();
                if let Some(gt) = html[i..].find('>') {
                    i += gt + 1;
                }
                skip_raw_tag = None;
                continue;
            } else {
                break;
            }
        }

        if bytes[i] == b'<' {
            // HTML yorumu <!-- ... -->
            if html[i..].starts_with("<!--") {
                if let Some(end_rel) = html[i + 4..].find("-->") {
                    i += 4 + end_rel + 3;
                } else {
                    break;
                }
                continue;
            }
            // DOCTYPE / XML bildirimleri <! ... > veya <? ... ?>
            if i + 1 < len && (bytes[i + 1] == b'!' || bytes[i + 1] == b'?') {
                if let Some(gt) = html[i + 1..].find('>') {
                    i += 1 + gt + 1;
                } else {
                    break;
                }
                continue;
            }

            // Etiketin kapanış `>` karakterini tırnaklara saygılı şekilde bul
            let Some(tag_end) = find_html_tag_end(bytes, i + 1) else {
                break;
            };
            let tag_inner = html[i + 1..tag_end].trim();
            i = tag_end + 1;
            if tag_inner.is_empty() {
                continue;
            }

            let is_closing = tag_inner.starts_with('/');
            let after_slash = if is_closing {
                tag_inner[1..].trim_start()
            } else {
                tag_inner
            };
            let name_end = after_slash
                .find(|c: char| c.is_ascii_whitespace() || c == '/')
                .unwrap_or(after_slash.len());
            let tag_name = after_slash[..name_end].to_ascii_lowercase();
            let attrs = &after_slash[name_end..];

            if !is_closing {
                match tag_name.as_str() {
                    "script" => {
                        if !tag_inner.ends_with('/') {
                            skip_raw_tag = Some("</script");
                        }
                    }
                    "style" => {
                        if !tag_inner.ends_with('/') {
                            skip_raw_tag = Some("</style");
                        }
                    }
                    "noscript" => {
                        if !tag_inner.ends_with('/') {
                            skip_raw_tag = Some("</noscript");
                        }
                    }
                    "title" => {
                        in_title = true;
                        title.clear();
                    }
                    "table" => {
                        table_stack.push(HtmlTableBuilder::new());
                    }
                    "caption" => {
                        if let Some(tbl) = table_stack.last_mut() {
                            tbl.in_caption = true;
                            tbl.caption.clear();
                        }
                    }
                    "tr" => {
                        if let Some(tbl) = table_stack.last_mut() {
                            tbl.start_row();
                        }
                    }
                    "td" => {
                        if let Some(tbl) = table_stack.last_mut() {
                            tbl.start_cell(false, attrs);
                        }
                    }
                    "th" => {
                        if let Some(tbl) = table_stack.last_mut() {
                            tbl.start_cell(true, attrs);
                        }
                    }
                    "br" => {
                        if let Some(tbl) = table_stack.last_mut() {
                            if let Some(cell) = tbl.active_cell.as_mut() {
                                cell.text.push('\n');
                            }
                        }
                    }
                    _ => {}
                }
            } else {
                match tag_name.as_str() {
                    "title" => in_title = false,
                    "caption" => {
                        if let Some(tbl) = table_stack.last_mut() {
                            tbl.in_caption = false;
                        }
                    }
                    "td" | "th" => {
                        if let Some(tbl) = table_stack.last_mut() {
                            tbl.flush_cell();
                        }
                    }
                    "tr" => {
                        if let Some(tbl) = table_stack.last_mut() {
                            tbl.end_row();
                        }
                    }
                    "table" => {
                        if let Some(tbl) = table_stack.pop() {
                            completed_tables.push(tbl.finish());
                        }
                    }
                    "p" | "div" => {
                        if let Some(tbl) = table_stack.last_mut() {
                            if let Some(cell) = tbl.active_cell.as_mut() {
                                if !cell.text.is_empty() && !cell.text.ends_with('\n') {
                                    cell.text.push('\n');
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        } else {
            let next_lt = html[i..].find('<').map(|rel| i + rel).unwrap_or(len);
            let chunk = &html[i..next_lt];
            i = next_lt;
            if in_title {
                title.push_str(chunk);
            } else if let Some(tbl) = table_stack.last_mut() {
                if tbl.in_caption {
                    tbl.caption.push_str(chunk);
                } else if let Some(cell) = tbl.active_cell.as_mut() {
                    cell.text.push_str(chunk);
                }
            }
        }
    }

    while let Some(tbl) = table_stack.pop() {
        completed_tables.push(tbl.finish());
    }

    let clean_title = normalize_html_cell_text(&decode_html_entities(&title));
    (clean_title, completed_tables)
}

fn find_html_tag_end(bytes: &[u8], mut i: usize) -> Option<usize> {
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'>' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn find_ascii_case_insensitive(haystack: &str, needle_lower: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle_lower.as_bytes();
    if n.is_empty() || n.len() > h.len() {
        return None;
    }
    for pos in 0..=h.len() - n.len() {
        if h[pos..pos + n.len()].eq_ignore_ascii_case(n) {
            return Some(pos);
        }
    }
    None
}

fn parse_html_attr_usize(attrs: &str, attr_name: &str) -> Option<usize> {
    let low = attrs.to_ascii_lowercase();
    let val = extract_param_value(attrs, &low, attr_name)?;
    let digits: String = val.chars().take_while(|c| c.is_ascii_digit()).collect();
    let parsed = digits.parse::<usize>().ok()?;
    if parsed == 0 {
        Some(1)
    } else {
        Some(parsed)
    }
}

fn attrs_force_excel_text(attrs: &str) -> bool {
    let low = attrs.to_ascii_lowercase();
    low.contains("mso-number-format") && (low.contains("\\@") || low.contains("\"@\"") || low.contains("'@'"))
}

fn normalize_html_cell_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = false;
    for ch in s.chars() {
        if ch == '\u{00A0}' {
            if !prev_space && !out.is_empty() {
                out.push(' ');
                prev_space = true;
            }
        } else if ch == '\n' {
            while out.ends_with(' ') {
                out.pop();
            }
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            prev_space = true;
        } else if ch.is_whitespace() {
            if !prev_space && !out.is_empty() {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out.trim().to_string()
}

/// HTML adlandırılmış (`&ccedil;`, `&ouml;`, `&uuml;`, `&nbsp;`, `&amp;`, `&euro;` vb.),
/// ondalık (`&#305;`, `&#304;`, `&#287;`, `&#286;`, `&#351;`, `&#350;`) ve onaltılık (`&#x...;`)
/// karakter varlıklarını çözer.
pub fn decode_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            if let Some(semi_rel) = input[i + 1..].find(';') {
                if semi_rel >= 1 && semi_rel <= 16 {
                    let entity = &input[i + 1..i + 1 + semi_rel];
                    if let Some(decoded) = decode_single_entity(entity) {
                        out.push_str(decoded.as_str());
                        i += semi_rel + 2;
                        continue;
                    }
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn decode_single_entity(entity: &str) -> Option<String> {
    if let Some(num) = entity.strip_prefix('#') {
        let code = if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
            u32::from_str_radix(hex, 16).ok()?
        } else {
            num.parse::<u32>().ok()?
        };
        if code == 0 {
            return None;
        }
        return char::from_u32(code).map(|c| c.to_string());
    }

    let ch = match entity {
        "amp" | "AMP" => '&',
        "lt" | "LT" => '<',
        "gt" | "GT" => '>',
        "quot" | "QUOT" => '"',
        "apos" => '\'',
        "nbsp" | "NBSP" => ' ',
        "ccedil" => 'ç',
        "Ccedil" => 'Ç',
        "ouml" => 'ö',
        "Ouml" => 'Ö',
        "uuml" => 'ü',
        "Uuml" => 'Ü',
        "gbreve" => 'ğ',
        "Gbreve" => 'Ğ',
        "scedil" => 'ş',
        "Scedil" => 'Ş',
        "inodot" => 'ı',
        "Idot" => 'İ',
        "acirc" => 'â',
        "Acirc" => 'Â',
        "icirc" => 'î',
        "Icirc" => 'Î',
        "ucirc" => 'û',
        "Ucirc" => 'Û',
        "aacute" => 'á',
        "Aacute" => 'Á',
        "eacute" => 'é',
        "Eacute" => 'É',
        "iacute" => 'í',
        "Iacute" => 'Í',
        "oacute" => 'ó',
        "Oacute" => 'Ó',
        "uacute" => 'ú',
        "Uacute" => 'Ú',
        "auml" => 'ä',
        "Auml" => 'Ä',
        "euml" => 'ë',
        "Euml" => 'Ë',
        "iuml" => 'ï',
        "Iuml" => 'Ï',
        "szlig" => 'ß',
        "ntilde" => 'ñ',
        "Ntilde" => 'Ñ',
        "euro" => '€',
        "pound" => '£',
        "yen" => '¥',
        "cent" => '¢',
        "curren" => '¤',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "deg" => '°',
        "plusmn" => '±',
        "times" => '×',
        "divide" => '÷',
        "ndash" => '–',
        "mdash" => '—',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "hellip" => '…',
        "bull" => '•',
        "middot" => '·',
        "frac12" => '½',
        "frac14" => '¼',
        "frac34" => '¾',
        _ => return None,
    };
    Some(ch.to_string())
}

// ============================================================================
// 4. Akıllı Sayı / Türkçe Sayı / Para Birimi / Tarih Ayrıştırıcı
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum CompatStyleKey {
    HeaderBold,
    DateTr,
    DateIso,
    CurrencyTry,
    CurrencyUsd,
    Percent,
}

fn get_or_intern_compat_style(
    wb: &mut Workbook,
    cache: &mut HashMap<CompatStyleKey, StyleId>,
    key: CompatStyleKey,
) -> StyleId {
    *cache.entry(key).or_insert_with(|| {
        let mut st = CellStyle::default();
        match key {
            CompatStyleKey::HeaderBold => st.bold = true,
            CompatStyleKey::DateTr => st.num_fmt = NumberFormat::DateTr,
            CompatStyleKey::DateIso => st.num_fmt = NumberFormat::DateIso,
            CompatStyleKey::CurrencyTry => st.num_fmt = NumberFormat::CurrencyTry,
            CompatStyleKey::CurrencyUsd => st.num_fmt = NumberFormat::CurrencyUsd,
            CompatStyleKey::Percent => st.num_fmt = NumberFormat::Percent,
        }
        wb.style_table.intern(st)
    })
}

fn apply_parsed_cell(
    sheet: &mut Sheet,
    row: usize,
    col: usize,
    val: CellValue,
    style_key: Option<CompatStyleKey>,
    wb: &mut Workbook,
    style_cache: &mut HashMap<CompatStyleKey, StyleId>,
) {
    match val {
        CellValue::Empty => return,
        CellValue::Text(s) => {
            let id = wb.string_pool.intern(&s);
            sheet.set_text_id_raw(row, col, id);
        }
        other => {
            sheet.set_cell_raw(row, col, other, &mut wb.string_pool);
        }
    }
    if let Some(sk) = style_key {
        let sid = get_or_intern_compat_style(wb, style_cache, sk);
        sheet.set_style_id(row, col, sid);
    }
}

fn parse_compat_cell_value(raw: &str, force_text: bool) -> (CellValue, Option<CompatStyleKey>) {
    let t = raw.trim();
    if t.is_empty() {
        return (CellValue::Empty, None);
    }
    if force_text || t.contains('\n') {
        return (CellValue::Text(t.to_string()), None);
    }

    // Başında 0 olan kimlik/telefon/hesap/stok kodlarını koru ("00123", "05321234567")
    if t.len() > 1 && t.starts_with('0') && !t.starts_with("0.") && !t.starts_with("0,") {
        if t.bytes().all(|b| b.is_ascii_digit()) {
            return (CellValue::Text(t.to_string()), None);
        }
    }

    // 1. Tarihler: ISO (YYYY-MM-DD...) veya Türkçe (DD.MM.YYYY / DD/MM/YYYY)
    if let Some(serial) = parse_iso8601_datetime_to_excel_serial(t) {
        return (CellValue::Date(serial), Some(CompatStyleKey::DateIso));
    }
    if let Some(serial) = parse_tr_date_to_excel_serial(t) {
        return (CellValue::Date(serial), Some(CompatStyleKey::DateTr));
    }

    // 2. Yüzde ("18%", "12,5%", "%18")
    if let Some(inner) = t.strip_suffix('%').or_else(|| t.strip_prefix('%')) {
        if let Some(v) = parse_locale_number(inner.trim()) {
            return (CellValue::Float(v / 100.0), Some(CompatStyleKey::Percent));
        }
    }

    // 3. Para birimi (TL / ₺ / USD / $)
    if let Some(inner) = strip_try_currency(t) {
        if let Some(v) = parse_locale_number(inner) {
            return (CellValue::Float(v), Some(CompatStyleKey::CurrencyTry));
        }
    }
    if let Some(inner) = strip_usd_currency(t) {
        if let Some(v) = parse_locale_number(inner) {
            return (CellValue::Float(v), Some(CompatStyleKey::CurrencyUsd));
        }
    }

    // 4. Saf tamsayı
    if let Ok(iv) = t.parse::<i64>() {
        return (CellValue::Int(iv), None);
    }

    // 5. Türkçe / İngilizce binlik-ondalık sayı (1.234,56 | 12,50 | 1.234.567 | 1,234.56 | 12.50)
    if let Some(v) = parse_locale_number(t) {
        if v.fract() == 0.0
            && v >= i64::MIN as f64
            && v <= i64::MAX as f64
            && !t.contains(',')
            && t.matches('.').count() >= 2
        {
            return (CellValue::Int(v as i64), None);
        }
        return (CellValue::Float(v), None);
    }

    // 6. Mantıksal değerler
    if t.eq_ignore_ascii_case("true") {
        return (CellValue::Bool(true), None);
    }
    if t.eq_ignore_ascii_case("false") {
        return (CellValue::Bool(false), None);
    }

    (CellValue::Text(t.to_string()), None)
}

fn strip_try_currency(s: &str) -> Option<&str> {
    if let Some(r) = s.strip_suffix('₺') {
        return Some(r.trim());
    }
    if let Some(r) = s.strip_prefix('₺') {
        return Some(r.trim());
    }
    let b = s.as_bytes();
    if b.len() > 2 && b[b.len() - 2..].eq_ignore_ascii_case(b"tl") {
        let head = &s[..b.len() - 2];
        if head.ends_with(' ') || head.as_bytes().last().is_some_and(|c| c.is_ascii_digit()) {
            return Some(head.trim());
        }
    }
    if b.len() > 3 && b[b.len() - 3..].eq_ignore_ascii_case(b"try") {
        let head = &s[..b.len() - 3];
        if head.ends_with(' ') {
            return Some(head.trim());
        }
    }
    None
}

fn strip_usd_currency(s: &str) -> Option<&str> {
    if let Some(r) = s.strip_prefix('$') {
        return Some(r.trim());
    }
    if let Some(r) = s.strip_suffix('$') {
        return Some(r.trim());
    }
    let b = s.as_bytes();
    if b.len() > 3 && b[b.len() - 3..].eq_ignore_ascii_case(b"usd") {
        let head = &s[..b.len() - 3];
        if head.ends_with(' ') {
            return Some(head.trim());
        }
    }
    None
}

/// Türkçe (`1.234,56`, `12,50`, `1.234.567`) ve İngilizce (`1,234.56`, `12.50`, `1,234,567`) sayıları ayrıştırır.
fn parse_locale_number(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    let (sign, unsigned) = if let Some(r) = t.strip_prefix('-') {
        ("-", r.trim_start())
    } else if let Some(r) = t.strip_prefix('+') {
        ("+", r.trim_start())
    } else {
        ("", t)
    };
    if unsigned.is_empty() {
        return None;
    }
    // Başında gereksiz sıfırlı kimlikleri sayıya çevirme ("00123")
    if unsigned.len() > 1
        && unsigned.starts_with('0')
        && !unsigned.starts_with("0.")
        && !unsigned.starts_with("0,")
    {
        return None;
    }

    let dot_cnt = unsigned.matches('.').count();
    let comma_cnt = unsigned.matches(',').count();

    // Durum A: Hem nokta hem virgül var -> son görülen ondalık ayırıcıdır
    if dot_cnt > 0 && comma_cnt > 0 {
        let last_dot = unsigned.rfind('.').unwrap();
        let last_comma = unsigned.rfind(',').unwrap();
        if last_comma > last_dot && comma_cnt == 1 {
            // Türkçe: 1.234,56
            let (int_part, frac_part) = unsigned.split_once(',')?;
            if valid_thousands_groups(int_part, '.')
                && !frac_part.is_empty()
                && frac_part.bytes().all(|b| b.is_ascii_digit())
            {
                let norm = format!("{sign}{}.{frac_part}", int_part.replace('.', ""));
                return norm.parse::<f64>().ok().filter(|v| v.is_finite());
            }
            return None;
        } else if last_dot > last_comma && dot_cnt == 1 {
            // İngilizce: 1,234.56
            let (int_part, frac_part) = unsigned.split_once('.')?;
            if valid_thousands_groups(int_part, ',')
                && !frac_part.is_empty()
                && frac_part.bytes().all(|b| b.is_ascii_digit())
            {
                let norm = format!("{sign}{}.{frac_part}", int_part.replace(',', ""));
                return norm.parse::<f64>().ok().filter(|v| v.is_finite());
            }
            return None;
        }
        return None;
    }

    // Durum B: Sadece virgül var
    if comma_cnt == 1 && dot_cnt == 0 {
        let (int_part, frac_part) = unsigned.split_once(',')?;
        if !int_part.is_empty()
            && !frac_part.is_empty()
            && int_part.bytes().all(|b| b.is_ascii_digit())
            && frac_part.bytes().all(|b| b.is_ascii_digit())
        {
            let norm = format!("{sign}{int_part}.{frac_part}");
            return norm.parse::<f64>().ok().filter(|v| v.is_finite());
        }
        return None;
    }
    if comma_cnt >= 2 && dot_cnt == 0 {
        if valid_thousands_groups(unsigned, ',') {
            let norm = format!("{sign}{}", unsigned.replace(',', ""));
            return norm.parse::<f64>().ok().filter(|v| v.is_finite());
        }
        return None;
    }

    // Durum C: Çoklu nokta (1.234.567 -> Türkçe binlik tamsayı)
    if dot_cnt >= 2 && comma_cnt == 0 {
        if valid_thousands_groups(unsigned, '.') {
            let norm = format!("{sign}{}", unsigned.replace('.', ""));
            return norm.parse::<f64>().ok().filter(|v| v.is_finite());
        }
        return None;
    }

    // Durum D: Standart noktalı veya saf sayı
    let norm = format!("{sign}{unsigned}");
    norm.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn valid_thousands_groups(s: &str, sep: char) -> bool {
    let groups: Vec<&str> = s.split(sep).collect();
    groups.len() >= 2
        && !groups[0].is_empty()
        && groups[0].len() <= 3
        && groups[0].bytes().all(|b| b.is_ascii_digit())
        && !(groups[0].len() > 1 && groups[0].starts_with('0'))
        && groups[1..]
            .iter()
            .all(|g| g.len() == 3 && g.bytes().all(|b| b.is_ascii_digit()))
}

fn parse_iso8601_datetime_to_excel_serial(s: &str) -> Option<f64> {
    let (date_part, time_part) = if let Some((d, t)) = s.split_once('T') {
        (d, Some(t))
    } else if let Some((d, t)) = s.split_once(' ') {
        (d, Some(t))
    } else {
        (s, None)
    };
    let mut parts = date_part.split('-');
    let y_str = parts.next()?;
    if y_str.len() != 4 {
        return None;
    }
    let y: i32 = y_str.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let base_serial = ymd_to_excel_serial(y, m, d)?;
    let time_frac = match time_part {
        Some(tp) if !tp.trim().is_empty() => parse_time_fraction(tp.trim())?,
        _ => 0.0,
    };
    Some(base_serial + time_frac)
}

fn parse_tr_date_to_excel_serial(s: &str) -> Option<f64> {
    let (date_part, time_part) = match s.split_once(' ') {
        Some((d, t)) => (d, Some(t.trim())),
        None => (s, None),
    };
    let sep = if date_part.contains('.') {
        '.'
    } else if date_part.contains('/') {
        '/'
    } else {
        return None;
    };
    let mut parts = date_part.split(sep);
    let d_str = parts.next()?;
    let m_str = parts.next()?;
    let y_str = parts.next()?;
    if parts.next().is_some()
        || !(1..=2).contains(&d_str.len())
        || !(1..=2).contains(&m_str.len())
        || y_str.len() != 4
    {
        return None;
    }
    let d: u32 = d_str.parse().ok()?;
    let m: u32 = m_str.parse().ok()?;
    let y: i32 = y_str.parse().ok()?;
    if !(1900..=2100).contains(&y) {
        return None;
    }
    let base_serial = ymd_to_excel_serial(y, m, d)?;
    let time_frac = match time_part {
        Some(tp) if !tp.is_empty() => parse_time_fraction(tp)?,
        _ => 0.0,
    };
    Some(base_serial + time_frac)
}

fn parse_time_fraction(tp: &str) -> Option<f64> {
    let clean = tp
        .trim_end_matches('Z')
        .split(['+', '-'])
        .next()
        .unwrap_or(tp);
    let mut parts = clean.split(':');
    let hh: u32 = parts.next()?.parse().ok()?;
    let mm: u32 = parts.next()?.parse().ok()?;
    let ss_f: f64 = match parts.next() {
        Some(s) => s.parse().ok()?,
        None => 0.0,
    };
    if parts.next().is_some() || hh >= 24 || mm >= 60 || !(0.0..60.0).contains(&ss_f) {
        return None;
    }
    Some((hh as f64 * 3600.0 + mm as f64 * 60.0 + ss_f) / 86_400.0)
}

fn ymd_to_excel_serial(y: i32, m: u32, d: u32) -> Option<f64> {
    if !(1..=9999).contains(&y) || !(1..=12).contains(&m) || d == 0 {
        return None;
    }
    let is_leap = (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0);
    let max_d = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => if is_leap { 29 } else { 28 },
        _ => return None,
    };
    if d > max_d {
        return None;
    }
    let y_adj = if m <= 2 { y - 1 } else { y };
    let era = if y_adj >= 0 { y_adj } else { y_adj - 399 } / 400;
    let yoe = (y_adj - era * 400) as u32;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days_since_epoch = era * 146_097 + doe as i32 - 719_468;
    let serial = days_since_epoch + 25_569;
    Some(serial as f64)
}
