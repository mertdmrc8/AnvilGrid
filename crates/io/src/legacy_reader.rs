use std::path::Path;

use calamine::{open_workbook_auto, Data, Reader};

use anvilgrid_core::{CellStyle, CellValue, NumberFormat, Sheet, StyleId, Workbook};

use crate::IoError;

/// Opens legacy / binary / OpenDocument spreadsheets (`.xls`, `.xlsb`, `.ods`) via `calamine`
/// and streams cells directly into our columnar `Workbook`.
pub fn read_legacy_excel(path: &Path) -> Result<Workbook, IoError> {
    let mut cal_wb = open_workbook_auto(path).map_err(|e| IoError::Legacy(e.to_string()))?;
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
                for (c_off, cell) in row.iter().enumerate() {
                    let c = start_c as usize + c_off;
                    match cell {
                        Data::Empty => {}
                        Data::Int(v) => {
                            sheet.set_cell_raw(r, c, CellValue::Int(*v), &mut wb.string_pool);
                        }
                        Data::Float(v) => {
                            sheet.set_cell_raw(r, c, CellValue::Float(*v), &mut wb.string_pool);
                        }
                        Data::String(s) => {
                            let id = wb.string_pool.intern(s);
                            sheet.set_text_id_raw(r, c, id);
                        }
                        Data::Bool(b) => {
                            sheet.set_cell_raw(r, c, CellValue::Bool(*b), &mut wb.string_pool);
                        }
                        Data::DateTime(dt) => {
                            let sid = *date_style_id.get_or_insert_with(|| {
                                let mut st = CellStyle::default();
                                st.num_fmt = NumberFormat::DateTr;
                                wb.style_table.intern(st)
                            });
                            let raw = dt.as_f64();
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
                            sheet.set_cell_raw(r, c, CellValue::Date(serial), &mut wb.string_pool);
                            sheet.set_style_id(r, c, sid);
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
