use std::path::Path;

use calamine::{open_workbook, open_workbook_auto, Data, Reader, Sheets, Xls};

use anvilgrid_core::{
    CellStyle, CellValue, NumberFormat, Sheet, StyleId, Workbook, EXCEL_MAX_COLS, EXCEL_MAX_ROWS,
};

use crate::IoError;

/// Eski `.xls` / `.xlt` / `.xlsb` / `.ods` dosyaları için güvenli üst dosya boyutu sınırı (128 MiB).
pub const MAX_LEGACY_FILE_BYTES: u64 = 128 * 1024 * 1024;

/// Opens legacy / binary / OpenDocument spreadsheets (`.xls`, `.xlt`, `.xlsb`, `.ods`) via `calamine`
/// and streams cells directly into our columnar `Workbook`.
pub fn read_legacy_excel(path: &Path) -> Result<Workbook, IoError> {
    let meta = std::fs::metadata(path)?;
    if meta.len() > MAX_LEGACY_FILE_BYTES {
        return Err(IoError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "Dosya güvenli boyut sınırını ({} MiB) aşıyor ({} MiB)",
                MAX_LEGACY_FILE_BYTES / (1024 * 1024),
                meta.len() / (1024 * 1024)
            ),
        )));
    }
    let is_xlt = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("xlt"));
    let mut cal_wb = if is_xlt {
        match open_workbook::<Xls<_>, _>(path) {
            Ok(xls) => Sheets::Xls(xls),
            Err(_) => open_workbook_auto(path).map_err(|e| IoError::Legacy(e.to_string()))?,
        }
    } else {
        open_workbook_auto(path).map_err(|e| IoError::Legacy(e.to_string()))?
    };
    let mut wb = Workbook::new_empty();
    wb.sheets.clear();
    wb.file_path = Some(path.to_path_buf());
    let mut date_style_id: Option<StyleId> = None;

    let sheet_names = cal_wb.sheet_names().to_vec();
    for name in sheet_names {
        if let Ok(range) = cal_wb.worksheet_range(&name) {
            let mut sheet = Sheet::new(name);
            let (start_r, start_c) = range.start().unwrap_or((0, 0));
            for (r_off, row) in range.rows().enumerate() {
                let r = start_r as usize + r_off;
                if r >= EXCEL_MAX_ROWS {
                    break;
                }
                for (c_off, cell) in row.iter().enumerate() {
                    let c = start_c as usize + c_off;
                    if c >= EXCEL_MAX_COLS {
                        break;
                    }
                    match cell {
                        Data::Empty => {}
                        Data::Int(v) => {
                            sheet.set_cell_raw(r, c, CellValue::Int(*v), &mut wb.string_pool);
                        }
                        Data::Float(v) => {
                            if v.is_finite() {
                                sheet.set_cell_raw(r, c, CellValue::Float(*v), &mut wb.string_pool);
                            }
                        }
                        Data::String(s) => {
                            let id = wb.string_pool.intern(s);
                            sheet.set_text_id_raw(r, c, id);
                        }
                        Data::Bool(b) => {
                            sheet.set_cell_raw(r, c, CellValue::Bool(*b), &mut wb.string_pool);
                        }
                        Data::DateTime(dt) => {
                            let raw = dt.as_f64();
                            if !raw.is_finite() {
                                continue;
                            }
                            let sid = *date_style_id.get_or_insert_with(|| {
                                let mut st = CellStyle::default();
                                st.num_fmt = NumberFormat::DateTr;
                                wb.style_table.intern(st)
                            });
                            let serial = if !dt.is_duration() {
                                let probe_1900 = calamine::ExcelDateTime::new(
                                    raw,
                                    calamine::ExcelDateTimeType::DateTime,
                                    false,
                                );
                                if dt.to_ymd_hms_milli() != probe_1900.to_ymd_hms_milli() {
                                    raw + 1462.0
                                } else {
                                    raw
                                }
                            } else {
                                raw
                            };
                            if serial.is_finite() {
                                sheet.set_cell_raw(r, c, CellValue::Date(serial), &mut wb.string_pool);
                                sheet.set_style_id(r, c, sid);
                            }
                        }
                        Data::DateTimeIso(s) | Data::DurationIso(s) => {
                            let id = wb.string_pool.intern(s);
                            sheet.set_text_id_raw(r, c, id);
                        }
                        Data::Error(e) => {
                            sheet.set_cell_raw(
                                r,
                                c,
                                CellValue::Error(format!("{:?}", e)),
                                &mut wb.string_pool,
                            );
                        }
                    }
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
        let mut s = Sheet::new("Sayfa1");
        s.ensure_dimensions(100, 26);
        wb.sheets.push(s);
    }
    wb.active_sheet = 0;
    wb.dirty = false;
    Ok(wb)
}
