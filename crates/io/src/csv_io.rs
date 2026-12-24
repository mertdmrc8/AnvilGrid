use std::borrow::Cow;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use encoding_rs::WINDOWS_1254;
use memmap2::Mmap;

use anvilgrid_core::{CellValue, Sheet, Workbook};

use crate::IoError;

/// Ultra-fast memory-mapped CSV / TSV reader.
/// Automatically detects UTF-8 / UTF-8 BOM / Turkish Windows-1254 encoding and delimiter (`,`, `;`, `\t`, `|`).
pub fn read_csv(path: &Path) -> Result<Workbook, IoError> {
    let file = File::open(path)?;
    let meta = file.metadata()?;

    let mut wb = Workbook::new_empty();
    wb.sheets.clear();
    wb.file_path = Some(path.to_path_buf());

    let sheet_name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Veri")
        .chars()
        .take(31)
        .collect::<String>();

    let mut sheet = Sheet::new(sheet_name);

    if meta.len() == 0 {
        sheet.ensure_dimensions(100, 26);
        wb.sheets.push(sheet);
        return Ok(wb);
    }

    // Safety: read-only memory map of input CSV file
    let mmap = unsafe { Mmap::map(&file)? };
    let raw_bytes: &[u8] = &mmap;

    // Strip UTF-8 BOM if present
    let stripped = raw_bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(raw_bytes);

    // Check UTF-8 validity; fallback to Turkish Windows-1254 if invalid UTF-8
    let text_bytes: Cow<'_, [u8]> = match std::str::from_utf8(stripped) {
        Ok(_) => Cow::Borrowed(stripped),
        Err(_) => {
            let (decoded, _, _) = WINDOWS_1254.decode(stripped);
            Cow::Owned(decoded.into_owned().into_bytes())
        }
    };

    let delimiter = detect_delimiter(&text_bytes, path);

    let mut rdr = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(delimiter)
        .from_reader(text_bytes.as_ref());

    let mut record = csv::StringRecord::new();
    let mut row_idx = 0usize;

    while rdr.read_record(&mut record)? {
        for (col_idx, field) in record.iter().enumerate() {
            if field.is_empty() {
                continue;
            }
            if row_idx == 0 {
                // Keep header row as text
                let id = wb.string_pool.intern(field);
                sheet.set_text_id_raw(row_idx, col_idx, id);
            } else {
                let val = parse_csv_field(field);
                match val {
                    CellValue::Text(s) => {
                        let id = wb.string_pool.intern(&s);
                        sheet.set_text_id_raw(row_idx, col_idx, id);
                    }
                    other => {
                        sheet.set_cell_raw(row_idx, col_idx, other, &mut wb.string_pool);
                    }
                }
            }
        }
        row_idx += 1;
    }

    if sheet.row_count == 0 {
        sheet.ensure_dimensions(100, 26);
    } else {
        sheet.finalize_dimensions();
    }

    wb.sheets.push(sheet);
    wb.active_sheet = 0;
    wb.dirty = false;
    Ok(wb)
}

fn parse_csv_field(field: &str) -> CellValue {
    let t = field.trim();
    if t.is_empty() {
        return CellValue::Empty;
    }
    // Preserve leading-zero identifiers (TC Kimlik, phone numbers, stock codes like "00123")
    if t.len() > 1 && t.starts_with('0') && !t.starts_with("0.") && !t.starts_with("0,") {
        return CellValue::Text(field.to_string());
    }
    if let Ok(iv) = t.parse::<i64>() {
        return CellValue::Int(iv);
    }
    if let Ok(fv) = t.parse::<f64>() {
        if fv.is_finite() {
            return CellValue::Float(fv);
        }
    }
    // Türkçe ondalık virgül (`12,50` veya `1.234,56`) desteği — katı 3 basamak binlik kuralı!
    if t.contains(',') && t.matches(',').count() == 1 {
        let (sign, unsigned) = if let Some(rest) = t.strip_prefix('-') {
            ("-", rest)
        } else if let Some(rest) = t.strip_prefix('+') {
            ("+", rest)
        } else {
            ("", t)
        };
        if let Some((int_part, frac_part)) = unsigned.split_once(',') {
            let frac_ok = !frac_part.is_empty() && frac_part.bytes().all(|b| b.is_ascii_digit());
            let int_ok = if !frac_ok || int_part.is_empty() {
                false
            } else if int_part.contains('.') {
                let groups: Vec<&str> = int_part.split('.').collect();
                groups.len() >= 2
                    && !groups[0].is_empty()
                    && groups[0].len() <= 3
                    && groups[0].bytes().all(|b| b.is_ascii_digit())
                    && !(groups[0].len() > 1 && groups[0].starts_with('0'))
                    && groups[1..]
                        .iter()
                        .all(|g| g.len() == 3 && g.bytes().all(|b| b.is_ascii_digit()))
            } else {
                int_part.bytes().all(|b| b.is_ascii_digit())
                    && !(int_part.len() > 1 && int_part.starts_with('0'))
            };
            if int_ok {
                let clean_int = if int_part.contains('.') {
                    int_part.replace('.', "")
                } else {
                    int_part.to_string()
                };
                let normalized = format!("{sign}{clean_int}.{frac_part}");
                if let Ok(fv) = normalized.parse::<f64>() {
                    if fv.is_finite() {
                        return CellValue::Float(fv);
                    }
                }
            }
        }
    }
    if t.eq_ignore_ascii_case("true") {
        return CellValue::Bool(true);
    }
    if t.eq_ignore_ascii_case("false") {
        return CellValue::Bool(false);
    }
    CellValue::Text(field.to_string())
}

fn detect_delimiter(bytes: &[u8], path: &Path) -> u8 {
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        if ext.eq_ignore_ascii_case("tsv") {
            return b'\t';
        }
    }
    let sample_len = bytes.len().min(32 * 1024);
    let sample = &bytes[..sample_len];
    let candidates = [b';', b',', b'\t', b'|'];
    let mut best = b',';
    let mut best_score = 0usize;

    for &delim in &candidates {
        let mut in_quotes = false;
        let mut count = 0usize;
        for &b in sample {
            if b == b'"' {
                in_quotes = !in_quotes;
            } else if !in_quotes && b == delim {
                count += 1;
            }
        }
        if count > best_score {
            best_score = count;
            best = delim;
        }
    }
    best
}

/// Streams a sheet (or only its visible filtered/unhidden rows & cols) to CSV with UTF-8 BOM atomically.
pub fn write_csv(
    wb: &Workbook,
    sheet_idx: usize,
    path: &Path,
    delimiter: u8,
    visible_only: bool,
) -> Result<(), IoError> {
    crate::atomic_write_file(path, |tmp_path| {
        let sheet = &wb.sheets[sheet_idx];
        let file = File::create(tmp_path)?;
        let mut bw = BufWriter::with_capacity(512 * 1024, file);
        // Write UTF-8 BOM so Turkish chars open properly across spreadsheet tools
        bw.write_all(&[0xEF, 0xBB, 0xBF])?;

        let mut wtr = csv::WriterBuilder::new()
            .delimiter(delimiter)
            .from_writer(bw);

        let col_count = sheet.col_count();
        let vis_cols: Vec<usize> = if visible_only {
            (0..col_count)
                .filter(|c| !sheet.hidden_cols.contains(c))
                .collect()
        } else {
            (0..col_count).collect()
        };

        let mut row_fields: Vec<String> = (0..vis_cols.len())
            .map(|_| String::with_capacity(32))
            .collect();

        if visible_only {
            if sheet.filter.has_active_rules() {
                for &phys_u32 in &sheet.filter.visible_rows {
                    if sheet.hidden_rows.contains(&phys_u32) {
                        continue;
                    }
                    let phys = phys_u32 as usize;
                    for (out_c, &c) in vis_cols.iter().enumerate() {
                        sheet.format_cell_into(
                            phys,
                            c,
                            &wb.string_pool,
                            &wb.style_table,
                            &mut row_fields[out_c],
                        );
                    }
                    wtr.write_record(&row_fields)?;
                }
            } else {
                for phys in 0..sheet.row_count {
                    if sheet.hidden_rows.contains(&(phys as u32)) {
                        continue;
                    }
                    for (out_c, &c) in vis_cols.iter().enumerate() {
                        sheet.format_cell_into(
                            phys,
                            c,
                            &wb.string_pool,
                            &wb.style_table,
                            &mut row_fields[out_c],
                        );
                    }
                    wtr.write_record(&row_fields)?;
                }
            }
        } else {
            for phys in 0..sheet.row_count {
                for (out_c, &c) in vis_cols.iter().enumerate() {
                    sheet.format_cell_into(
                        phys,
                        c,
                        &wb.string_pool,
                        &wb.style_table,
                        &mut row_fields[out_c],
                    );
                }
                wtr.write_record(&row_fields)?;
            }
        }

        wtr.flush()?;
        let bw = wtr.into_inner().map_err(|e| IoError::Io(e.into_error()))?;
        let file = bw.into_inner().map_err(|e| IoError::Io(e.into_error()))?;
        file.sync_all()?;
        Ok(())
    })
}
