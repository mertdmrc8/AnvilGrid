use std::borrow::Cow;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use encoding_rs::WINDOWS_1254;
use memmap2::Mmap;

use anvilgrid_core::{CellValue, ColumnData, Sheet, Workbook, EXCEL_MAX_COLS, EXCEL_MAX_ROWS};

use crate::IoError;

/// CSV / TSV okuma için güvenli üst dosya boyutu sınırı (512 MiB).
pub const MAX_CSV_FILE_BYTES: u64 = 512 * 1024 * 1024;

/// Ultra-fast memory-mapped CSV / TSV reader.
/// Automatically detects UTF-8 / UTF-8 BOM / Turkish Windows-1254 encoding and delimiter (`,`, `;`, `\t`, `|`).
pub fn read_csv(path: &Path) -> Result<Workbook, IoError> {
    let file = File::open(path)?;
    let meta = file.metadata()?;
    if meta.len() > MAX_CSV_FILE_BYTES {
        return Err(IoError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "CSV dosyası güvenli boyut sınırını ({} MiB) aşıyor ({} MiB)",
                MAX_CSV_FILE_BYTES / (1024 * 1024),
                meta.len() / (1024 * 1024)
            ),
        )));
    }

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
        if row_idx >= EXCEL_MAX_ROWS {
            break;
        }
        for (col_idx, field) in record.iter().enumerate() {
            if col_idx >= EXCEL_MAX_COLS || field.is_empty() {
                continue;
            }
            if row_idx == 0 {
                // Keep header row as text
                let id = wb.string_pool.intern(field);
                sheet.set_text_id_raw(row_idx, col_idx, id);
            } else {
                let val = parse_csv_field(field, delimiter);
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

fn parse_csv_field(field: &str, delimiter: u8) -> CellValue {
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
    // Türkçe `;` ayırıcılı CSV'de binlik noktalı tamsayılar (`1.234`, `1.234.567`, `-12.345`)
    // `f64::from_str` öncesinde çözümlenir (0.123 gibi ondalıklar hariç tutulur).
    if delimiter == b';' && t.contains('.') && !t.contains(',') {
        let (sign, unsigned) = if let Some(rest) = t.strip_prefix('-') {
            ("-", rest)
        } else if let Some(rest) = t.strip_prefix('+') {
            ("+", rest)
        } else {
            ("", t)
        };
        let groups: Vec<&str> = unsigned.split('.').collect();
        if groups.len() >= 2
            && !groups[0].is_empty()
            && groups[0].len() <= 3
            && groups[0].bytes().all(|b| b.is_ascii_digit())
            && !groups[0].starts_with('0')
            && groups[1..]
                .iter()
                .all(|g| g.len() == 3 && g.bytes().all(|b| b.is_ascii_digit()))
        {
            let mut digits = String::with_capacity(t.len());
            digits.push_str(sign);
            for g in &groups {
                digits.push_str(g);
            }
            if let Ok(iv) = digits.parse::<i64>() {
                return CellValue::Int(iv);
            }
        }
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

        let col_count = sheet.col_count();
        let all_vis_cols: Vec<usize> = if visible_only {
            (0..col_count)
                .filter(|c| !sheet.hidden_cols.contains(c))
                .collect()
        } else {
            (0..col_count).collect()
        };

        // Seyrek budama: yalnızca gerçekten veri barındırabilen sütunları tarayarak
        // sondaki tamamen boş sütun ve satırları bul (XFD1048576'da GB'lık boş virgülleri önle!)
        let candidate_active: Vec<(usize, usize)> = all_vis_cols
            .iter()
            .enumerate()
            .filter(|&(_, &c)| !matches!(sheet.columns[c], ColumnData::Empty { .. }))
            .map(|(out_c, &c)| (out_c, c))
            .collect();

        if candidate_active.is_empty() || sheet.row_count == 0 {
            let mut wtr = csv::WriterBuilder::new()
                .delimiter(delimiter)
                .from_writer(bw);
            wtr.flush()?;
            let bw = wtr.into_inner().map_err(|e| IoError::Io(e.into_error()))?;
            let file = bw.into_inner().map_err(|e| IoError::Io(e.into_error()))?;
            file.sync_all()?;
            return Ok(());
        }

        // Dışa aktarılacak satır kaynağında sondaki boş satır/sütun sınırlarını hesapla
        let filtered_rows: Option<Vec<usize>> = if visible_only && sheet.filter.has_active_rules() {
            Some(
                sheet
                    .filter
                    .visible_rows
                    .iter()
                    .copied()
                    .filter(|r| !sheet.hidden_rows.contains(r))
                    .map(|r| r as usize)
                    .collect(),
            )
        } else {
            None
        };

        let mut last_non_empty_out_col: Option<usize> = None;
        let mut last_non_empty_row_idx: Option<usize> = None;

        if let Some(ref frows) = filtered_rows {
            for &(out_c, c) in candidate_active.iter().rev() {
                if let Some(pos) = frows.iter().rposition(|&pr| !sheet.columns[c].is_cell_empty(pr))
                {
                    if last_non_empty_out_col.map_or(true, |cur| out_c > cur) {
                        last_non_empty_out_col = Some(out_c);
                    }
                    if last_non_empty_row_idx.map_or(true, |cur| pos > cur) {
                        last_non_empty_row_idx = Some(pos);
                    }
                }
            }
        } else {
            let check_hidden = visible_only && !sheet.hidden_rows.is_empty();
            for &(out_c, c) in candidate_active.iter().rev() {
                let col = &sheet.columns[c];
                let mut found_r: Option<usize> = None;
                for pr in (0..sheet.row_count).rev() {
                    if check_hidden && sheet.hidden_rows.contains(&(pr as u32)) {
                        continue;
                    }
                    if !col.is_cell_empty(pr) {
                        found_r = Some(pr);
                        break;
                    }
                }
                if let Some(r) = found_r {
                    if last_non_empty_out_col.map_or(true, |cur| out_c > cur) {
                        last_non_empty_out_col = Some(out_c);
                    }
                    if last_non_empty_row_idx.map_or(true, |cur| r > cur) {
                        last_non_empty_row_idx = Some(r);
                    }
                }
            }
        }

        let (Some(max_out_c), Some(max_row_idx)) = (last_non_empty_out_col, last_non_empty_row_idx)
        else {
            let mut wtr = csv::WriterBuilder::new()
                .delimiter(delimiter)
                .from_writer(bw);
            wtr.flush()?;
            let bw = wtr.into_inner().map_err(|e| IoError::Io(e.into_error()))?;
            let file = bw.into_inner().map_err(|e| IoError::Io(e.into_error()))?;
            file.sync_all()?;
            return Ok(());
        };

        let vis_cols = &all_vis_cols[..=max_out_c];
        let active_cols: Vec<(usize, usize)> = candidate_active
            .into_iter()
            .filter(|&(out_c, _)| out_c <= max_out_c)
            .collect();
        // Geniş seyrek sayfalarda (>256 sütun, örn. XFD1048576) her boş satıra 16K virgül
        // basmak yerine satır sonundaki boş sütunları esnek biçimde buda (GB -> MB, ms!).
        let sparse_row_trim = vis_cols.len() > 256;

        let mut wtr = csv::WriterBuilder::new()
            .delimiter(delimiter)
            .flexible(sparse_row_trim)
            .from_writer(bw);

        let mut row_fields: Vec<String> = (0..vis_cols.len())
            .map(|_| String::new())
            .collect();

        let write_phys_row = |wtr: &mut csv::Writer<BufWriter<File>>,
                              row_fields: &mut [String],
                              phys: usize|
         -> Result<(), IoError> {
            if sparse_row_trim {
                let mut row_last_out: Option<usize> = None;
                for &(out_c, c) in active_cols.iter().rev() {
                    if !sheet.columns[c].is_cell_empty(phys) {
                        row_last_out = Some(out_c);
                        break;
                    }
                }
                let Some(last_oc) = row_last_out else {
                    wtr.write_record([""])?;
                    return Ok(());
                };
                for &(out_c, c) in &active_cols {
                    if out_c > last_oc {
                        break;
                    }
                    sheet.format_cell_into(
                        phys,
                        c,
                        &wb.string_pool,
                        &wb.style_table,
                        &mut row_fields[out_c],
                    );
                }
                wtr.write_record(&row_fields[..=last_oc])?;
                for &(out_c, _) in &active_cols {
                    if out_c > last_oc {
                        break;
                    }
                    row_fields[out_c].clear();
                }
            } else {
                for f in row_fields.iter_mut() {
                    f.clear();
                }
                for &(out_c, c) in &active_cols {
                    sheet.format_cell_into(
                        phys,
                        c,
                        &wb.string_pool,
                        &wb.style_table,
                        &mut row_fields[out_c],
                    );
                }
                wtr.write_record(&*row_fields)?;
            }
            Ok(())
        };

        if let Some(ref frows) = filtered_rows {
            for &phys in &frows[..=max_row_idx] {
                write_phys_row(&mut wtr, &mut row_fields, phys)?;
            }
        } else if visible_only {
            let check_hidden = !sheet.hidden_rows.is_empty();
            for phys in 0..=max_row_idx {
                if check_hidden && sheet.hidden_rows.contains(&(phys as u32)) {
                    continue;
                }
                write_phys_row(&mut wtr, &mut row_fields, phys)?;
            }
        } else {
            for phys in 0..=max_row_idx {
                write_phys_row(&mut wtr, &mut row_fields, phys)?;
            }
        }

        wtr.flush()?;
        let bw = wtr.into_inner().map_err(|e| IoError::Io(e.into_error()))?;
        let file = bw.into_inner().map_err(|e| IoError::Io(e.into_error()))?;
        file.sync_all()?;
        Ok(())
    })
}
