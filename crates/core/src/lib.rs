//! `anvilgrid-core`: Sütun bazlı (columnar) düşük RAM elektronik tablo çekirdek motoru.
//!
//! Temel tasarım ilkeleri:
//! - Hücre bazlı ağır nesneler yerine sütun başına tip-özel diziler (`ColumnData`)
//! - Tekrarlayan metinler için sıfır kopyalı UTF-8 havuzu (`StringPool`)
//! - Stil/renk bilgisi için Run-Length Encoding sıkıştırması (`RleStyleColumn`)
//! - 1 milyon satırda ~125 KB yer tutan 1-bit `BitMask` filtreleme ve yerinde (in-place) satır silme
//! - 25.000+ satırlık toplu silmelerde RAM'i şişirmeyen LZ4 disk taşmalı `UndoStack`

pub mod bitmask;
pub mod column;
pub mod features;
pub mod filter;
pub mod sheet;
pub mod string_pool;
pub mod style;
pub mod undo;

pub use ahash::{AHashMap, AHashSet};
pub use bitmask::BitMask;
pub use column::{
    col_index_to_letters, format_cell_value_with_fmt, format_excel_date, format_general_float,
    format_with_excel_pattern, letters_to_col_index, parse_a1_ref, round_decimal_f64, CellValue,
    ColumnData, EXCEL_MAX_COLS, EXCEL_MAX_ROWS,
};
pub use features::{
    apply_subtotals, apply_subtotals_tracked, create_pivot_sheet, flash_fill_column,
    format_as_table, infer_fill_value, infer_fill_value_signed, rebuild_pivot_sheet,
    remove_subtotals, remove_subtotals_tracked, subtotal_func_label, ChartKind, ChartSpec,
    CondFormatCache, CondFormatKind, CondFormatRule, CondFormatVisual, DataValidation, PivotAgg,
    PivotSpec, ScenarioSpec, SlicerSpec, SparklineKind, SparklineSpec, TablePreset,
    ValidationKind,
};
pub use filter::{
    extract_unique_values_cascading, ColumnFilterRule, FilterCondition, SheetFilter,
    UniqueColumnValues,
};
pub use sheet::{
    cmp_tr_collation, lower_tr_char, lower_tr_str, tr_sort_key, upper_tr_char, upper_tr_str,
    ColumnSummary, EmbeddedImage, FindMatch, MarginPreset, PageSetup, PaperSize, SelectionStats,
    Sheet, TableSpec, Workbook, WorkbookFindMatch, DEFAULT_COL_WIDTH, DEFAULT_ROW_HEIGHT,
};
pub use string_pool::StringPool;
pub use style::{
    BorderLine, CellBorders, CellStyle, ColorRgb, HAlign, NumberFormat, RleStyleColumn, StyleId,
    StyleTable, VAlign,
};
pub use undo::{
    ColMetadataSnapshot, RowMetadataSnapshot, UndoAction, UndoStack, MAX_UNDO_BYTES,
};

#[cfg(test)]
mod tests {
    use super::*;
    use ahash::AHashSet;

    #[test]
    fn test_filter_and_delete_100k_rows_low_memory() {
        let mut wb = Workbook::new_empty();
        wb.sheets[0] = Sheet::new("Veri");
        let n = 100_000usize;
        wb.sheets[0].ensure_dimensions(n + 1, 4);

        // Header
        wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("ID".into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Sehir".into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(0, 2, CellValue::Text("Durum".into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(0, 3, CellValue::Text("Tutar".into()), &mut wb.string_pool);

        let cities = ["İstanbul", "Ankara", "İzmir", "Bursa"];
        let statuses = ["AKTIF", "IPTAL"];
        let city_ids: Vec<u32> = cities.iter().map(|c| wb.string_pool.intern(c)).collect();
        let status_ids: Vec<u32> = statuses.iter().map(|s| wb.string_pool.intern(s)).collect();

        for r in 1..=n {
            wb.sheets[0].set_cell_raw(r, 0, CellValue::Int(r as i64), &mut wb.string_pool);
            wb.sheets[0].set_text_id_raw(r, 1, city_ids[r % 4]);
            wb.sheets[0].set_text_id_raw(r, 2, status_ids[r % 2]);
            wb.sheets[0].set_cell_raw(r, 3, CellValue::Float((r as f64) * 1.5), &mut wb.string_pool);
        }

        // Filter Durum == "IPTAL" (50,000 rows)
        let mut allowed = AHashSet::new();
        allowed.insert("IPTAL".to_string());
        wb.set_column_filter(
            0,
            2,
            Some(ColumnFilterRule {
                allowed_values: Some(allowed),
                include_blanks: false,
                condition: None,
            }),
        );
        // Header + 50,000 matching rows
        assert_eq!(wb.sheets[0].filter.visible_rows.len(), 50_001);

        // Delete all filtered rows!
        let deleted = wb.delete_filtered_visible_rows(0);
        assert_eq!(deleted, 50_000);
        assert_eq!(wb.sheets[0].row_count, 50_001);

        // Verify remaining rows are all AKTIF
        let mut buf = String::new();
        for r in 1..=10 {
            wb.sheets[0].format_cell_into(r, 2, &wb.string_pool, &wb.style_table, &mut buf);
            assert_eq!(buf, "AKTIF");
        }

        // Verify Undo restores all 100,001 rows (via disk-spilled LZ4 snapshot!)
        assert!(wb.undo());
        assert_eq!(wb.sheets[0].row_count, 100_001);
        wb.sheets[0].format_cell_into(2, 2, &wb.string_pool, &wb.style_table, &mut buf);
        assert_eq!(buf, "AKTIF");
        wb.sheets[0].format_cell_into(1, 2, &wb.string_pool, &wb.style_table, &mut buf);
        assert_eq!(buf, "IPTAL");
    }

    #[test]
    fn test_round6_row_insert_delete_sort_metadata_and_split_col() {
        let mut wb = Workbook::new_empty();
        wb.sheets[0] = Sheet::new("Meta");
        wb.sheets[0].ensure_dimensions(6, 4);
        // Header + 4 data rows
        wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Key".into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Val".into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(1, 0, CellValue::Int(30), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(2, 0, CellValue::Int(10), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(3, 0, CellValue::Int(20), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(4, 0, CellValue::Text("A-B".into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(4, 1, CellValue::Text("Right".into()), &mut wb.string_pool);

        wb.sheets[0].merged_ranges.push((2, 1, 2, 2)); // horizontal merge on row 2
        wb.sheets[0].comments.insert((2, 0), "Row2 Note".to_string());
        wb.sheets[0].hyperlinks.insert((3, 0), "https://example.com".to_string());
        wb.sheets[0].row_heights.insert(2, 40.0);
        wb.sheets[0].hidden_rows.insert(3);
        wb.sheets[0].manual_row_breaks.push(3);
        wb.sheets[0].print_area = Some((1, 0, 4, 2));
        wb.sheets[0].page_setup.print_area = Some((1, 0, 4, 2));
        wb.sheets[0].validations.push(DataValidation {
            r0: 2,
            c0: 0,
            r1: 3,
            c1: 0,
            kind: ValidationKind::NumberRange { min: 0.0, max: 100.0 },
        });
        wb.sheets[0].cond_formats.push(CondFormatRule {
            r0: 2,
            c0: 0,
            r1: 3,
            c1: 0,
            kind: CondFormatKind::GreaterThan(15.0),
            fill_color: None,
            text_color: None,
        });

        // 1. Insert row at index 1 -> all metadata at row >= 1 shifts +1
        wb.sheets[0].insert_empty_row(1);
        assert_eq!(wb.sheets[0].merged_ranges, vec![(3, 1, 3, 2)]);
        assert_eq!(wb.sheets[0].comments.get(&(3, 0)).map(|s| s.as_str()), Some("Row2 Note"));
        assert_eq!(wb.sheets[0].hyperlinks.get(&(4, 0)).map(|s| s.as_str()), Some("https://example.com"));
        assert_eq!(wb.sheets[0].row_heights.get(&3).copied(), Some(40.0));
        assert!(wb.sheets[0].hidden_rows.contains(&4));
        assert_eq!(wb.sheets[0].manual_row_breaks, vec![4]);
        assert_eq!(wb.sheets[0].print_area, Some((2, 0, 5, 2)));
        assert_eq!(wb.sheets[0].validations[0].r0, 3);
        assert_eq!(wb.sheets[0].cond_formats[0].r1, 4);

        // 2. Delete inserted row 1 via delete_rows_by_indices (with undo) -> shifts back -1
        let del = wb.delete_rows_by_indices(0, &[1], true);
        assert_eq!(del, 1);
        assert_eq!(wb.sheets[0].merged_ranges, vec![(2, 1, 2, 2)]);
        assert_eq!(wb.sheets[0].comments.get(&(2, 0)).map(|s| s.as_str()), Some("Row2 Note"));
        assert_eq!(wb.sheets[0].manual_row_breaks, vec![3]);
        assert_eq!(wb.sheets[0].print_area, Some((1, 0, 4, 2)));

        // Delete row 2 (which owns the merge & comment), then Undo must restore them!
        wb.delete_rows_by_indices(0, &[2], true);
        assert!(wb.sheets[0].merged_ranges.is_empty());
        assert!(!wb.sheets[0].comments.contains_key(&(2, 0)));
        assert!(wb.undo());
        assert_eq!(wb.sheets[0].merged_ranges, vec![(2, 1, 2, 2)]);
        assert_eq!(wb.sheets[0].comments.get(&(2, 0)).map(|s| s.as_str()), Some("Row2 Note"));

        // 3. Sort ascending on col 0 (rows 1..=3: 30, 10, 20 -> 10 moves from row 2 to row 1!)
        wb.sort_sheet_multi(0, &[(0, true)], true);
        assert_eq!(wb.sheets[0].comments.get(&(1, 0)).map(|s| s.as_str()), Some("Row2 Note"));
        assert_eq!(wb.sheets[0].merged_ranges, vec![(1, 1, 1, 2)]);
        // Undo sort restores original row 2 positions
        assert!(wb.undo());
        assert_eq!(wb.sheets[0].comments.get(&(2, 0)).map(|s| s.as_str()), Some("Row2 Note"));
        assert_eq!(wb.sheets[0].merged_ranges, vec![(2, 1, 2, 2)]);

        // 4. split_column_by_delimiter routes through insert_empty_col so col 1+ metadata shifts right!
        wb.sheets[0].comments.insert((4, 1), "Col1 Note".to_string());
        let added = wb.split_column_by_delimiter(0, 0, "-", true);
        assert_eq!(added, 1);
        assert_eq!(
            wb.sheets[0].comments.get(&(4, 2)).map(|s| s.as_str()),
            Some("Col1 Note"),
            "split_column_by_delimiter must shift comments in columns to the right!"
        );
        assert_eq!(
            wb.sheets[0].merged_ranges,
            vec![(2, 2, 2, 3)],
            "split_column_by_delimiter must shift merged_ranges in columns to the right!"
        );
    }

    #[test]
    fn test_stage_a_cell_style_protection_and_revisions() {
        let mut wb = Workbook::new_empty();
        let def = CellStyle::default();
        assert!(def.locked);
        assert!(!def.hidden_formula);

        let unlocked_sid = wb.style_table.intern(CellStyle {
            locked: false,
            ..Default::default()
        });
        wb.sheets[0].set_style_id(0, 0, unlocked_sid);
        wb.sheets[0].formulas.insert((1, 0), "=1+1".to_string());

        // Unprotected -> nothing locked
        assert!(!wb.is_cell_locked(0, 0, 0));
        assert!(!wb.is_cell_locked(0, 1, 0));
        assert!(!wb.is_cell_locked(0, 2, 0));

        // Protected (full) -> unlocked cell is editable, default cells are locked
        wb.sheets[0].protected = true;
        wb.sheets[0].protect_formulas_only = false;
        assert!(!wb.is_cell_locked(0, 0, 0));
        assert!(wb.is_cell_locked(0, 1, 0));
        assert!(wb.is_cell_locked(0, 2, 0));

        // Protected (formulas only) -> only formula cell is locked
        wb.sheets[0].protect_formulas_only = true;
        assert!(!wb.is_cell_locked(0, 0, 0));
        assert!(wb.is_cell_locked(0, 1, 0));
        assert!(!wb.is_cell_locked(0, 2, 0));

        // Monotonic revisions
        let d0 = wb.sheets[0].data_revision;
        let l0 = wb.sheets[0].layout_revision;
        let f0 = wb.sheets[0].filter_revision;
        wb.sheets[0].set_cell_raw(0, 0, CellValue::Int(42), &mut wb.string_pool);
        assert!(wb.sheets[0].data_revision > d0);
        wb.sheets[0].set_col_width(0, 140.0);
        assert!(wb.sheets[0].layout_revision > l0);
        wb.toggle_autofilter(0);
        assert!(wb.sheets[0].filter_revision > f0);
    }

    #[test]
    fn test_stage_a_bulk_row_insert_and_autofit() {
        let mut wb = Workbook::new_empty();
        wb.sheets[0] = Sheet::new("Bulk");
        wb.sheets[0].ensure_dimensions(10, 4);
        for r in 0..10 {
            wb.sheets[0].set_cell_raw(r, 0, CellValue::Int(r as i64), &mut wb.string_pool);
        }
        wb.sheets[0].formulas.insert((5, 1), "=A6*2".to_string());
        wb.sheets[0].comments.insert((5, 0), "Note5".to_string());
        wb.sheets[0].merged_ranges.push((4, 1, 4, 3));

        wb.sheets[0].insert_empty_rows_bulk(2, 250);
        assert_eq!(wb.sheets[0].row_count, 260);
        assert_eq!(wb.sheets[0].get_cell(1, 0, &wb.string_pool), CellValue::Int(1));
        assert_eq!(wb.sheets[0].get_cell(2, 0, &wb.string_pool), CellValue::Empty);
        assert_eq!(wb.sheets[0].get_cell(251, 0, &wb.string_pool), CellValue::Empty);
        assert_eq!(wb.sheets[0].get_cell(252, 0, &wb.string_pool), CellValue::Int(2));
        assert_eq!(wb.sheets[0].get_cell(259, 0, &wb.string_pool), CellValue::Int(9));
        assert_eq!(wb.sheets[0].formulas.get(&(255, 1)).map(|s| s.as_str()), Some("=A6*2"));
        assert_eq!(wb.sheets[0].comments.get(&(255, 0)).map(|s| s.as_str()), Some("Note5"));
        assert_eq!(wb.sheets[0].merged_ranges, vec![(254, 1, 254, 3)]);

        // Auto-fit col: multi-line text uses longest line, not sum of all lines; skips horizontal merge
        let mut wb2 = Workbook::new_empty();
        wb2.sheets[0] = Sheet::new("Fit");
        wb2.sheets[0].ensure_dimensions(6, 4);
        wb2.sheets[0].set_cell_raw(0, 0, CellValue::Text("A\nB\nC\nD\nE\nF\nG\nH".into()), &mut wb2.string_pool);
        // Horizontal merge A2:C2 with very long text should NOT inflate col 0
        wb2.sheets[0].merged_ranges.push((1, 0, 1, 2));
        wb2.sheets[0].set_cell_raw(
            1,
            0,
            CellValue::Text("Çok uzun birleştirilmiş başlık metni bu tek sütunu şişirmemeli".into()),
            &mut wb2.string_pool,
        );
        wb2.sheets[0].auto_fit_col(0, &wb2.string_pool, &wb2.style_table);
        assert!(
            wb2.sheets[0].col_width(0) < 90.0,
            "Multi-line 1-char lines + horizontal merge must not inflate col width: {}",
            wb2.sheets[0].col_width(0)
        );

        // Auto-fit row: wrapped text in 3-col horizontal merge uses full 3-col width (~288px)
        let wrap_sid = wb2.style_table.intern(CellStyle {
            wrap_text: true,
            ..Default::default()
        });
        wb2.sheets[0].set_style_id(1, 0, wrap_sid);
        wb2.sheets[0].set_cell_raw(
            1,
            0,
            CellValue::Text("Kısa bir birleştirilmiş cümle".into()),
            &mut wb2.string_pool,
        );
        let merged_h = wb2.sheets[0].auto_fit_row(1, &wb2.string_pool, &wb2.style_table);
        assert!(
            (merged_h - DEFAULT_ROW_HEIGHT).abs() < 1.0,
            "Single-line text across 3 merged cols must fit in 1 line (~22px), got {merged_h}"
        );

        // Tall multi-line row > 320px up to 640px
        let many_lines = (0..25).map(|i| format!("Satır {i}")).collect::<Vec<_>>().join("\n");
        wb2.sheets[0].set_cell_raw(3, 0, CellValue::Text(many_lines), &mut wb2.string_pool);
        let tall_h = wb2.sheets[0].auto_fit_row(3, &wb2.string_pool, &wb2.style_table);
        assert!(
            tall_h > 320.0 && tall_h <= 640.0,
            "25-line row should expand beyond 320px cap up to 640px, got {tall_h}"
        );
    }

    #[test]
    fn test_stage_a_undo_memory_budget_64mb() {
        let mut stack = UndoStack::new();
        // Push 10 actions each ~10 MB of Text strings -> total would be 100 MB, budget must evict oldest <= 64 MB!
        for i in 0..10 {
            let big = "X".repeat(10 * 1024 * 1024);
            stack.push(UndoAction::SetCell {
                sheet_idx: 0,
                row: i,
                col: 0,
                old_val: CellValue::Empty,
                new_val: CellValue::Text(big),
                old_style: 0,
                new_style: 0,
            });
        }
        assert!(
            stack.heap_bytes() <= MAX_UNDO_BYTES,
            "UndoStack heap_bytes ({}) must stay <= MAX_UNDO_BYTES ({})",
            stack.heap_bytes(),
            MAX_UNDO_BYTES
        );
        assert!(stack.undo_len() >= 1 && stack.undo_len() <= 6);
    }

    #[test]
    fn test_v943_audit_sort_cancel_rollback_protection_and_find_hidden() {
        use std::sync::atomic::{AtomicBool, AtomicU32};

        // 1. Sort remap cancel (<=20k formulas) must restore formulas intact AND preserve formulas past row_count
        let mut sh = Sheet::new("SortCancel");
        sh.ensure_dimensions(5, 2);
        for r in 0..5 {
            sh.formulas.insert((r as u32, 1), format!("=A{}", r + 1));
        }
        sh.formulas.insert((10, 1), "=A11".to_string()); // past row_count=5
        let perm = vec![0u32, 4, 3, 2, 1];
        let prog = AtomicU32::new(0);
        let cancel_yes = AtomicBool::new(true);
        assert!(sh
            .remap_row_metadata_on_sort_with_progress(&perm, Some(&prog), Some(&cancel_yes))
            .is_err());
        assert_eq!(sh.formulas.len(), 6, "Cancelled remap must preserve all formulas!");
        assert_eq!(sh.formulas.get(&(1, 1)).map(String::as_str), Some("=A2"));
        assert_eq!(sh.formulas.get(&(10, 1)).map(String::as_str), Some("=A11"));

        let cancel_no = AtomicBool::new(false);
        assert!(sh
            .remap_row_metadata_on_sort_with_progress(&perm, Some(&prog), Some(&cancel_no))
            .is_ok());
        assert_eq!(
            sh.formulas.get(&(10, 1)).map(String::as_str),
            Some("=A11"),
            "Formula beyond row_count must not be silently dropped on sort!"
        );

        // 2. replace_all respects per-cell CellStyle.locked = false on protected sheet
        let mut wb = Workbook::new_empty();
        wb.sheets[0] = Sheet::new("Koruma");
        wb.sheets[0].ensure_dimensions(4, 2);
        wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("ESKI".into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("ESKI".into()), &mut wb.string_pool);
        let unlocked = wb.style_table.intern(CellStyle {
            locked: false,
            ..Default::default()
        });
        let hidden_f = wb.style_table.intern(CellStyle {
            locked: true,
            hidden_formula: true,
            ..Default::default()
        });
        wb.sheets[0].set_style_id(0, 0, unlocked);
        wb.sheets[0].set_style_id(2, 0, hidden_f);
        wb.sheets[0].formulas.insert((2, 0), "=GIZLI_FORMUL(1)".to_string());
        wb.sheets[0].set_cell_raw(2, 0, CellValue::Int(42), &mut wb.string_pool);
        wb.sheets[0].protected = true;
        wb.sheets[0].protect_formulas_only = false;

        let replaced = wb.replace_all(0, "ESKI", "YENI", false);
        assert_eq!(replaced, 1, "Only unlocked cell A1 should be replaced!");
        assert_eq!(wb.sheets[0].get_cell(0, 0, &wb.string_pool), CellValue::Text("YENI".into()));
        assert_eq!(wb.sheets[0].get_cell(1, 0, &wb.string_pool), CellValue::Text("ESKI".into()));

        // 3. find_all_detailed must NOT leak hidden_formula on protected sheet
        let (hits_secret, total_secret) = wb.find_all_detailed(0, "GIZLI_FORMUL", false, 50);
        assert_eq!(total_secret, 0);
        assert!(hits_secret.is_empty());

        // 4. find_all_in_workbook skips hidden sheets
        wb.add_sheet(Some("GizliSayfa".into()));
        wb.sheets[1].set_cell_raw(0, 0, CellValue::Text("SAKLIVERI".into()), &mut wb.string_pool);
        wb.sheets[1].hidden = true;
        let (wb_hits, wb_total) = wb.find_all_in_workbook("SAKLIVERI", false, 50);
        assert_eq!(wb_total, 0);
        assert!(wb_hits.is_empty());
    }

    #[test]
    fn test_round11_excel_bounds_parse_ensure_insert_guards() {
        assert_eq!(parse_a1_ref("A1"), Some((0, 0)));
        assert_eq!(parse_a1_ref("XFD1048576"), Some((EXCEL_MAX_ROWS - 1, EXCEL_MAX_COLS - 1)));
        assert_eq!(parse_a1_ref("XFE1"), None);
        assert_eq!(parse_a1_ref("A1048577"), None);
        assert_eq!(parse_a1_ref("A3000000000"), None);
        assert_eq!(parse_a1_ref("ZZZZZZZ1"), None);
        assert_eq!(parse_a1_ref("A0"), None);

        let mut sh = Sheet::new("Bounds");
        sh.ensure_dimensions(5_000_000, 100_000);
        assert_eq!(sh.row_count, EXCEL_MAX_ROWS);
        assert_eq!(sh.col_count(), EXCEL_MAX_COLS);

        // Sınırda ekleme taşmamalı
        sh.insert_empty_rows_bulk(0, 10);
        assert_eq!(sh.row_count, EXCEL_MAX_ROWS);
        sh.insert_empty_col(0);
        assert_eq!(sh.col_count(), EXCEL_MAX_COLS);

        // Sınıra yakın satır ekleme kalan bütçeye kırpılmalı
        let mut sh2 = Sheet::new("NearLimit");
        sh2.ensure_dimensions(EXCEL_MAX_ROWS - 2, 2);
        sh2.insert_empty_rows_bulk(0, 10);
        assert_eq!(sh2.row_count, EXCEL_MAX_ROWS);
    }

    #[test]
    fn test_round11_time_datetime_formatting() {
        let t_0830 = 8.5 / 24.0; // 0.3541666666666667
        let t_1430 = 14.5 / 24.0;
        let t_0305 = 185.0 / 86_400.0;
        let dt_2024 = 45_365.0 + t_0830; // 14.03.2024 08:30:00

        assert_eq!(format_with_excel_pattern(t_0830, "h:mm"), "8:30");
        assert_eq!(format_with_excel_pattern(t_0830, "hh:mm"), "08:30");
        assert_eq!(format_with_excel_pattern(t_0830, "h:mm AM/PM"), "8:30 AM");
        assert_eq!(format_with_excel_pattern(t_0830, "h:mm:ss"), "8:30:00");
        assert_eq!(format_with_excel_pattern(t_1430, "h:mm AM/PM"), "2:30 PM");
        assert_eq!(format_with_excel_pattern(t_1430, "hh:mm"), "14:30");
        assert_eq!(format_with_excel_pattern(t_0305, "mm:ss"), "03:05");
        assert_eq!(format_with_excel_pattern(t_0305, "mm:ss.0"), "03:05.0");
        assert_eq!(format_with_excel_pattern(1.5, "[h]:mm:ss"), "36:00:00");
        assert_eq!(
            format_with_excel_pattern(dt_2024, "dd.mm.yyyy hh:mm"),
            "14.03.2024 08:30"
        );
        assert_eq!(
            format_with_excel_pattern(dt_2024, "yyyy-mm-dd hh:mm:ss"),
            "2024-03-14 08:30:00"
        );
        assert_eq!(
            format_cell_value_with_fmt(
                &CellValue::Date(t_0830),
                &NumberFormat::Custom("hh:mm".into())
            ),
            "08:30"
        );
        assert_eq!(
            format_cell_value_with_fmt(
                &CellValue::Date(dt_2024),
                &NumberFormat::Custom("dd.mm.yyyy hh:mm".into())
            ),
            "14.03.2024 08:30"
        );
    }

    #[test]
    fn test_round11_delete_col_metadata_shift_header_row_and_undo() {
        let mut wb = Workbook::new_empty();
        wb.sheets[0] = Sheet::new("Meta");
        wb.sheets[0].ensure_dimensions(10, 6);
        wb.sheets[0].tables.push(TableSpec {
            name: "Tablo1".into(),
            r0: 1,
            c0: 1,
            r1: 5,
            c1: 3,
            style_name: "TableStyleMedium2".into(),
            has_filter: true,
        });
        wb.sheets[0].sparklines.push(SparklineSpec {
            target_row: 1,
            target_col: 4,
            src_r0: 1,
            src_c0: 1,
            src_r1: 1,
            src_c1: 3,
            kind: SparklineKind::Line,
            color: ColorRgb::new(16, 124, 65),
        });
        wb.sheets[0].print_area = Some((0, 1, 5, 3));
        wb.sheets[0].page_setup.print_area = Some((0, 1, 5, 3));
        wb.sheets[0].manual_col_breaks = vec![2, 4];
        wb.sheets[0].charts.push(ChartSpec {
            title: "Satis".into(),
            kind: ChartKind::Bar,
            label_col: 1,
            value_col: 3,
            r0: 1,
            r1: 5,
            linked_pivot: false,
        });

        // 1. InsertCol at 0 shifts B:D -> C:E, then Undo restores B:D!
        wb.sheets[0].insert_empty_col(0);
        assert_eq!((wb.sheets[0].tables[0].c0, wb.sheets[0].tables[0].c1), (2, 4));
        assert_eq!(wb.sheets[0].sparklines[0].target_col, 5);
        assert_eq!((wb.sheets[0].sparklines[0].src_c0, wb.sheets[0].sparklines[0].src_c1), (2, 4));
        assert_eq!(wb.sheets[0].print_area, Some((0, 2, 5, 4)));
        assert_eq!(wb.sheets[0].page_setup.print_area, Some((0, 2, 5, 4)));
        assert_eq!(wb.sheets[0].manual_col_breaks, vec![3, 5]);
        assert_eq!((wb.sheets[0].charts[0].label_col, wb.sheets[0].charts[0].value_col), (2, 4));

        wb.undo_stack.push(UndoAction::InsertCol {
            sheet_idx: 0,
            at_col: 0,
            count: 1,
            prev_all_formulas: Vec::new(),
            after_all_formulas: Vec::new(),
            prev_defined_names: Default::default(),
            after_defined_names: Default::default(),
            prev_all_cond_formats: Vec::new(),
            after_all_cond_formats: Vec::new(),
        });
        assert!(wb.undo());
        assert_eq!((wb.sheets[0].tables[0].c0, wb.sheets[0].tables[0].c1), (1, 3));
        assert_eq!(wb.sheets[0].sparklines[0].target_col, 4);
        assert_eq!((wb.sheets[0].sparklines[0].src_c0, wb.sheets[0].sparklines[0].src_c1), (1, 3));
        assert_eq!(wb.sheets[0].print_area, Some((0, 1, 5, 3)));
        assert_eq!(wb.sheets[0].page_setup.print_area, Some((0, 1, 5, 3)));
        assert_eq!(wb.sheets[0].manual_col_breaks, vec![2, 4]);
        assert_eq!((wb.sheets[0].charts[0].label_col, wb.sheets[0].charts[0].value_col), (1, 3));

        // 2. DeleteCol at 0 shifts B:D -> A:C, then Undo restores exact B:D!
        let col_data = wb.sheets[0].columns[0].clone();
        let col_styles = wb.sheets[0].styles[0].clone();
        assert!(wb.sheets[0].delete_col(0));
        assert_eq!((wb.sheets[0].tables[0].c0, wb.sheets[0].tables[0].c1), (0, 2));
        assert_eq!(wb.sheets[0].sparklines[0].target_col, 3);
        assert_eq!(wb.sheets[0].print_area, Some((0, 0, 5, 2)));
        assert_eq!(wb.sheets[0].page_setup.print_area, Some((0, 0, 5, 2)));
        assert_eq!(wb.sheets[0].manual_col_breaks, vec![1, 3]);
        assert_eq!((wb.sheets[0].charts[0].label_col, wb.sheets[0].charts[0].value_col), (0, 2));

        wb.undo_stack.push(UndoAction::DeleteCol {
            sheet_idx: 0,
            at_col: 0,
            col_data,
            col_styles,
            col_width: DEFAULT_COL_WIDTH,
            was_hidden: false,
            prev_comments: Vec::new(),
            prev_hyperlinks: Vec::new(),
            prev_validations: Vec::new(),
            prev_cond_formats: Vec::new(),
            prev_merged_ranges: Vec::new(),
            prev_filter_rules: Vec::new(),
            prev_all_formulas: Vec::new(),
            after_all_formulas: Vec::new(),
            prev_defined_names: Default::default(),
            after_defined_names: Default::default(),
            prev_all_cond_formats: Vec::new(),
            after_all_cond_formats: Vec::new(),
        });
        assert!(wb.undo());
        assert_eq!((wb.sheets[0].tables[0].c0, wb.sheets[0].tables[0].c1), (1, 3));
        assert_eq!(wb.sheets[0].sparklines[0].target_col, 4);
        assert_eq!(wb.sheets[0].print_area, Some((0, 1, 5, 3)));
        assert_eq!(wb.sheets[0].page_setup.print_area, Some((0, 1, 5, 3)));
        assert_eq!(wb.sheets[0].manual_col_breaks, vec![2, 4]);
        assert_eq!((wb.sheets[0].charts[0].label_col, wb.sheets[0].charts[0].value_col), (1, 3));

        // 3. AutoFilter header_row shifting on row insert / delete + Undo
        wb.sheets[0].filter.enabled = true;
        wb.sheets[0].filter.header_row = 2;
        wb.sheets[0].insert_empty_rows_bulk(0, 2);
        assert_eq!(wb.sheets[0].filter.header_row, 4);
        // Satır altına ekleme header_row'u değiştirmemeli
        wb.sheets[0].insert_empty_rows_bulk(5, 3);
        assert_eq!(wb.sheets[0].filter.header_row, 4);

        let deleted = wb.delete_rows_by_indices(0, &[0, 1], true);
        assert_eq!(deleted, 2);
        assert_eq!(wb.sheets[0].filter.header_row, 2);
        assert!(wb.undo());
        assert_eq!(wb.sheets[0].filter.header_row, 4);
    }

    #[test]
    fn test_round11_rle_set_range_and_batch_style_100k() {
        let mut rle = RleStyleColumn::new();
        rle.set_range(10, 50, 1);
        rle.set_range(20, 30, 2);
        rle.set_range(25, 27, 0);
        rle.set_range(51, 60, 1);
        assert_eq!(rle.get(9), 0);
        assert_eq!(rle.get(10), 1);
        assert_eq!(rle.get(19), 1);
        assert_eq!(rle.get(20), 2);
        assert_eq!(rle.get(25), 0);
        assert_eq!(rle.get(28), 2);
        assert_eq!(rle.get(31), 1);
        assert_eq!(rle.get(60), 1);
        assert_eq!(rle.get(61), 0);
        assert_eq!(rle.row_bounds(), Some((10, 60)));

        // 100K satır toplu stil uygulama: O(K) hız + doğru changes_out kaydı
        let mut wb = Workbook::new_empty();
        wb.sheets[0] = Sheet::new("BigStyle");
        wb.sheets[0].ensure_dimensions(100_000, 3);
        let italic_sid = wb.style_table.intern(CellStyle {
            italic: true,
            ..Default::default()
        });
        wb.sheets[0].styles[0].set_range(10_000, 19_999, italic_sid);

        let t0 = std::time::Instant::now();
        let mut changes = Vec::new();
        wb.apply_style_to_range_collecting(
            0,
            0,
            99_999,
            0,
            1,
            |st| st.bold = true,
            &mut changes,
            true,
        );
        assert!(
            t0.elapsed().as_millis() < 500,
            "100K satır toplu stil uygulaması <500ms olmalı (gerçekleşen {:?})",
            t0.elapsed()
        );
        assert_eq!(changes.len(), 200_000);
        assert!(wb.style_table.get(wb.sheets[0].get_style_id(0, 0)).bold);
        assert!(!wb.style_table.get(wb.sheets[0].get_style_id(0, 0)).italic);
        assert!(wb.style_table.get(wb.sheets[0].get_style_id(15_000, 0)).bold);
        assert!(wb.style_table.get(wb.sheets[0].get_style_id(15_000, 0)).italic);
        assert!(wb.style_table.get(wb.sheets[0].get_style_id(99_999, 1)).bold);
    }

    #[test]
    fn test_round11_cond_format_cache_formula_results() {
        let mut wb = Workbook::new_empty();
        wb.sheets[0] = Sheet::new("CF");
        wb.sheets[0].ensure_dimensions(5, 2);
        wb.sheets[0].cond_formats.push(CondFormatRule {
            r0: 0,
            c0: 0,
            r1: 4,
            c1: 0,
            kind: CondFormatKind::Formula("=$A1>10".into()),
            fill_color: Some(ColorRgb::new(255, 200, 200)),
            text_color: Some(ColorRgb::new(150, 0, 0)),
        });

        let mut cache = CondFormatCache::build(&wb.sheets[0], &wb.string_pool, &wb.style_table);
        assert_eq!(cache.data_revision, wb.sheets[0].data_revision);
        assert_eq!(cache.rule_count, 1);
        assert!(cache.formula_results.is_empty());

        cache.formula_results.insert((0, 2, 0), true);
        let vis = cache.evaluate_cell(&wb.sheets[0], 2, 0, None, "");
        assert_eq!(vis.matched_mask, 1);
        assert_eq!(vis.bg_color, Some(ColorRgb::new(255, 200, 200)));

        // Aynı revizyonda önbellek korunur
        cache.ensure_valid(wb.sheets[0].data_revision, 1);
        assert_eq!(cache.formula_results.len(), 1);

        // data_revision veya rule_count değişince temizlenir
        wb.sheets[0].bump_data_revision();
        cache.ensure_valid(wb.sheets[0].data_revision, 1);
        assert!(cache.formula_results.is_empty());

        cache.formula_results.insert((0, 1, 0), true);
        cache.ensure_valid(wb.sheets[0].data_revision, 2);
        assert!(cache.formula_results.is_empty());

        cache.formula_results.insert((0, 1, 0), true);
        cache.invalidate();
        assert!(cache.formula_results.is_empty());
        assert_eq!(cache.data_revision, 0);
        assert_eq!(cache.rule_count, 0);
    }

    #[test]
    fn test_wave2_p0_safe_date_serials_no_panic() {
        let extreme_serials = [
            1e12,
            1e300,
            -1e12,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
            f64::MAX,
        ];
        for s in extreme_serials {
            let mut out = String::new();
            format_excel_date(s, Some(&NumberFormat::DateTr), &mut out);
            assert!(!out.is_empty());

            out.clear();
            format_excel_date(s, Some(&NumberFormat::DateIso), &mut out);
            assert!(!out.is_empty());

            out.clear();
            format_excel_date(
                s,
                Some(&NumberFormat::Custom("dd.mm.yyyy hh:mm".into())),
                &mut out,
            );
            assert!(!out.is_empty());

            let pat = format_with_excel_pattern(s, "[h]:mm:ss");
            assert!(!pat.is_empty());
        }
        let mut normal = String::new();
        format_excel_date(45_365.0, Some(&NumberFormat::DateTr), &mut normal);
        assert_eq!(normal, "14.03.2024");
    }

    #[test]
    fn test_wave2_p1_undo_cond_formats_and_hyperlinks_all_variants() {
        let mut wb = Workbook::new_empty();
        wb.sheets[0] = Sheet::new("Veri");
        wb.sheets[0].ensure_dimensions(5, 3);
        wb.add_sheet(Some("Ozet".into()));
        wb.sheets[1].ensure_dimensions(5, 3);

        let orig_cf = CondFormatRule {
            r0: 0,
            c0: 0,
            r1: 2,
            c1: 0,
            kind: CondFormatKind::Formula("=Veri!A3>10".into()),
            fill_color: Some(ColorRgb::new(255, 220, 220)),
            text_color: None,
        };
        wb.sheets[1].cond_formats.push(orig_cf.clone());
        wb.sheets[1]
            .hyperlinks
            .insert((0, 0), "#Veri!A1".to_string());

        // 1. DeleteRows + patch_last_row_delete_cond_formats -> Undo & Redo
        let prev_cf = wb.snapshot_all_cond_formats();
        assert_eq!(wb.delete_rows_by_indices(0, &[0], true), 1);
        wb.sheets[1].cond_formats[0].kind = CondFormatKind::Formula("=Veri!A2>10".into());
        let after_cf = wb.snapshot_all_cond_formats();
        wb.undo_stack
            .patch_last_row_delete_cond_formats(prev_cf, after_cf);

        assert!(wb.undo());
        assert_eq!(
            wb.sheets[1].cond_formats[0].kind,
            CondFormatKind::Formula("=Veri!A3>10".into())
        );
        assert!(wb.redo());
        assert_eq!(
            wb.sheets[1].cond_formats[0].kind,
            CondFormatKind::Formula("=Veri!A2>10".into())
        );

        // 2. RenameSheet restores both cross-sheet cond_formats and internal hyperlinks on Undo/Redo
        let prev_cf2 = wb.snapshot_all_cond_formats();
        let prev_hl2 = wb.snapshot_all_hyperlinks();
        wb.sheets[0].name = "YeniVeri".into();
        wb.sheets[1].cond_formats[0].kind = CondFormatKind::Formula("=YeniVeri!A2>10".into());
        wb.sheets[1]
            .hyperlinks
            .insert((0, 0), "#YeniVeri!A1".to_string());
        let after_cf2 = wb.snapshot_all_cond_formats();
        let after_hl2 = wb.snapshot_all_hyperlinks();
        wb.undo_stack.push(UndoAction::RenameSheet {
            sheet_idx: 0,
            old_name: "Veri".into(),
            new_name: "YeniVeri".into(),
            prev_all_formulas: Vec::new(),
            after_all_formulas: Vec::new(),
            prev_defined_names: Default::default(),
            after_defined_names: Default::default(),
            prev_all_cond_formats: prev_cf2,
            after_all_cond_formats: after_cf2,
            prev_all_hyperlinks: prev_hl2,
            after_all_hyperlinks: after_hl2,
        });

        assert!(wb.undo());
        assert_eq!(wb.sheets[0].name, "Veri");
        assert_eq!(
            wb.sheets[1].cond_formats[0].kind,
            CondFormatKind::Formula("=Veri!A2>10".into())
        );
        assert_eq!(
            wb.sheets[1].hyperlinks.get(&(0, 0)).map(String::as_str),
            Some("#Veri!A1")
        );
        assert!(wb.redo());
        assert_eq!(wb.sheets[0].name, "YeniVeri");
        assert_eq!(
            wb.sheets[1].cond_formats[0].kind,
            CondFormatKind::Formula("=YeniVeri!A2>10".into())
        );
        assert_eq!(
            wb.sheets[1].hyperlinks.get(&(0, 0)).map(String::as_str),
            Some("#YeniVeri!A1")
        );
    }

    #[test]
    fn test_wave2_p1_duplicate_sheet_31_char_and_unique_tables() {
        let mut wb = Workbook::new_empty();
        // Tam 31 karakterlik Türkçe ad
        let long_name = "İstanbul_Satış_Raporu_2026_Özet";
        assert_eq!(long_name.chars().count(), 31);
        wb.sheets[0] = Sheet::new(long_name);
        wb.sheets[0].tables.push(TableSpec {
            name: "Tablo1".into(),
            r0: 0,
            c0: 0,
            r1: 3,
            c1: 2,
            style_name: "TableStyleMedium2".into(),
            has_filter: true,
        });

        let dup1 = wb.duplicate_sheet(0).expect("duplicate_sheet başarılı olmalı");
        let dup1_name = wb.sheets[dup1].name.clone();
        let dup1_tbl = wb.sheets[dup1].tables[0].name.clone();
        assert!(
            dup1_name.chars().count() <= 31,
            "Kopyalanan sayfa adı 31 karakteri aşmamalı: '{}'",
            dup1_name
        );
        assert_ne!(
            lower_tr_str(&dup1_tbl),
            lower_tr_str(&wb.sheets[0].tables[0].name),
            "Kopyalanan sayfadaki tablo adı benzersiz olmalı"
        );

        // Türkçe büyük/küçük harf duyarsız çakışma kontrolü (dup1 adını küçük harfle değiştirsek bile çakışmayı algılamalı!)
        wb.sheets[dup1].name = lower_tr_str(&dup1_name);
        let dup2 = wb.duplicate_sheet(0).expect("ikinci kopya başarılı olmalı");
        assert!(wb.sheets[dup2].name.chars().count() <= 31);
        assert_ne!(
            lower_tr_str(&dup1_name),
            lower_tr_str(&wb.sheets[dup2].name)
        );
        assert_ne!(
            lower_tr_str(&dup1_tbl),
            lower_tr_str(&wb.sheets[dup2].tables[0].name)
        );
    }

    #[test]
    fn test_wave2_p1_pivot_revision_bounds_empty_min_max_and_header_only() {
        let mut wb = Workbook::new_empty();
        wb.sheets[0] = Sheet::new("Satis");
        wb.sheets[0].ensure_dimensions(4, 3);
        wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Kategori".into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Bolge".into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(0, 2, CellValue::Text("Tutar".into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("A".into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(1, 1, CellValue::Text("Kuzey".into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(1, 2, CellValue::Float(100.0), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(2, 0, CellValue::Text("B".into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(2, 1, CellValue::Text("Guney".into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(2, 2, CellValue::Float(200.0), &mut wb.string_pool);

        // 1. OOB col_col hata dönmeli ve boş sayfa bırakmamalı
        let sheets_before = wb.sheets.len();
        let oob_err = create_pivot_sheet(
            &mut wb,
            &PivotSpec {
                source_sheet: 0,
                row_col: 0,
                col_col: Some(99),
                val_col: 2,
                agg: PivotAgg::Sum,
                has_header: true,
            },
        );
        assert!(oob_err.is_err());
        assert_eq!(wb.sheets.len(), sheets_before);

        // 2. Min çapraz tablosunda boş hücre (A, Guney) sahte 0.0 yerine "—" olmalı
        let p_idx = create_pivot_sheet(
            &mut wb,
            &PivotSpec {
                source_sheet: 0,
                row_col: 0,
                col_col: Some(1),
                val_col: 2,
                agg: PivotAgg::Min,
                has_header: true,
            },
        )
        .expect("Min pivot oluşmalı");
        assert_eq!(
            wb.sheets[p_idx].get_cell(1, 1, &wb.string_pool),
            CellValue::Text("—".into()),
            "(A, Guney) boş Min hücresi '—' olmalı, sahte 0.0 değil!"
        );

        // 3. rebuild_pivot_sheet data_revision'ı sıfırlamamalı, kesinlikle artırmalı!
        let rev_before = wb.sheets[p_idx].data_revision;
        rebuild_pivot_sheet(
            &mut wb,
            p_idx,
            &PivotSpec {
                source_sheet: 0,
                row_col: 0,
                col_col: Some(1),
                val_col: 2,
                agg: PivotAgg::Max,
                has_header: true,
            },
            None,
        )
        .expect("rebuild başarılı olmalı");
        assert!(
            wb.sheets[p_idx].data_revision > rev_before,
            "rebuild_pivot_sheet data_revision artırmalı ({} > {})",
            wb.sheets[p_idx].data_revision,
            rev_before
        );

        // 4. Yalnızca başlık satırlı 1 satırlık sayfada başlık toplanmamalı ve bağlı grafik boş aralık almalı
        let mut wb_hdr = Workbook::new_empty();
        wb_hdr.sheets[0] = Sheet::new("Baslik");
        wb_hdr.sheets[0].set_cell_raw(0, 0, CellValue::Text("Ad".into()), &mut wb_hdr.string_pool);
        wb_hdr.sheets[0].set_cell_raw(0, 1, CellValue::Text("Tutar".into()), &mut wb_hdr.string_pool);
        wb_hdr.sheets[0].finalize_dimensions();
        let hp = create_pivot_sheet(
            &mut wb_hdr,
            &PivotSpec {
                source_sheet: 0,
                row_col: 0,
                col_col: None,
                val_col: 1,
                agg: PivotAgg::Sum,
                has_header: true,
            },
        )
        .expect("Tek başlık satırlı pivot hatasız çalışmalı");
        // Yalnızca Başlık (satır 0) + Genel Toplam (satır 1) = 2 satır
        assert_eq!(wb_hdr.sheets[hp].row_count, 2);
        wb_hdr.sheets[hp].charts.push(ChartSpec {
            title: "Pivot Grafik".into(),
            kind: ChartKind::Bar,
            label_col: 0,
            value_col: 1,
            r0: 1,
            r1: 1,
            linked_pivot: true,
        });
        rebuild_pivot_sheet(
            &mut wb_hdr,
            hp,
            &PivotSpec {
                source_sheet: 0,
                row_col: 0,
                col_col: None,
                val_col: 1,
                agg: PivotAgg::Sum,
                has_header: true,
            },
            None,
        )
        .unwrap();
        assert!(
            wb_hdr.sheets[hp].charts[0].r0 > wb_hdr.sheets[hp].charts[0].r1,
            "Boş pivot grafiği 'Genel Toplam' satırını hedeflememeli"
        );

        // 5. >1000 benzersiz sütunlu çapraz tablo temiz Err dönmeli
        let mut wb_wide = Workbook::new_empty();
        wb_wide.sheets[0] = Sheet::new("Genis");
        wb_wide.sheets[0].ensure_dimensions(1_005, 3);
        for r in 1..=1_003 {
            wb_wide.sheets[0].set_cell_raw(r, 0, CellValue::Text("R1".into()), &mut wb_wide.string_pool);
            wb_wide.sheets[0].set_cell_raw(r, 1, CellValue::Text(format!("C{r}")), &mut wb_wide.string_pool);
            wb_wide.sheets[0].set_cell_raw(r, 2, CellValue::Int(1), &mut wb_wide.string_pool);
        }
        let wide_err = create_pivot_sheet(
            &mut wb_wide,
            &PivotSpec {
                source_sheet: 0,
                row_col: 0,
                col_col: Some(1),
                val_col: 2,
                agg: PivotAgg::Sum,
                has_header: true,
            },
        );
        assert!(wide_err.is_err(), ">1000 çapraz sütunlu pivot reddedilmeli");
    }

    #[test]
    fn test_wave2_p1_chart_row_shift_and_undo() {
        let mut wb = Workbook::new_empty();
        wb.sheets[0] = Sheet::new("Grafik");
        wb.sheets[0].ensure_dimensions(10, 3);
        wb.sheets[0].charts.push(ChartSpec {
            title: "C1".into(),
            kind: ChartKind::Line,
            label_col: 0,
            value_col: 1,
            r0: 2,
            r1: 5,
            linked_pivot: false,
        });

        // Satır 1'e 3 satır ekle -> grafik aralığı 5..=8 olmalı
        wb.sheets[0].insert_empty_rows_bulk(1, 3);
        assert_eq!((wb.sheets[0].charts[0].r0, wb.sheets[0].charts[0].r1), (5, 8));

        // Grafik satırlarının tamamını sil -> grafik budanmalı, Undo geri getirmeli!
        wb.delete_rows_by_indices(0, &[5, 6, 7, 8], true);
        assert!(wb.sheets[0].charts.is_empty());
        assert!(wb.undo());
        assert_eq!(wb.sheets[0].charts.len(), 1);
        assert_eq!((wb.sheets[0].charts[0].r0, wb.sheets[0].charts[0].r1), (5, 8));
    }

    #[test]
    fn test_wave2_p2_data_validation_tr_and_cond_format_cache_guards() {
        // 1. DataValidation Türkçe liste + sayı formatları
        let dv_list = DataValidation {
            r0: 0,
            c0: 0,
            r1: 10,
            c1: 0,
            kind: ValidationKind::List(vec!["İstanbul".into(), "ISPARTA".into(), "İzmir".into()]),
        };
        assert!(dv_list.validate("istanbul").is_ok());
        assert!(dv_list.validate("ısparta").is_ok());
        assert!(dv_list.validate("İZMİR").is_ok());
        assert!(dv_list.validate("Ankara").is_err());

        let dv_num = DataValidation {
            r0: 0,
            c0: 0,
            r1: 10,
            c1: 0,
            kind: ValidationKind::NumberRange {
                min: 100.0,
                max: 2_000.0,
            },
        };
        assert!(dv_num.validate("1.250,50").is_ok());
        assert!(dv_num.validate("1.000").is_ok());
        assert!(dv_num.validate("1.25").is_err()); // 1.25 < 100
        assert!(dv_num.validate("NaN").is_err());
        assert!(dv_num.validate("inf").is_err());

        // 2. 0-sütunlu / 0-satırlı sayfada CondFormatCache::build ve selection_stats paniklememeli
        let mut wb0 = Workbook::new_empty();
        wb0.sheets[0] = Sheet::new("Bos");
        wb0.sheets[0].cond_formats.push(CondFormatRule {
            r0: 0,
            c0: 0,
            r1: 100,
            c1: 100,
            kind: CondFormatKind::DataBar {
                color: ColorRgb::new(0, 120, 215),
            },
            fill_color: None,
            text_color: None,
        });
        let cache0 = CondFormatCache::build(&wb0.sheets[0], &wb0.string_pool, &wb0.style_table);
        assert_eq!(cache0.rule_count, 1);
        let stats0 = wb0.selection_stats(0, 0, 10, 0, 10);
        assert_eq!(stats0.count, 0);

        // 3. A1:XFD1048576 koşullu biçimlendirme 2M hücre sınırı sayesinde hızla bitmeli
        wb0.sheets[0].ensure_dimensions(1_000, 16_384);
        wb0.sheets[0].cond_formats[0].r1 = EXCEL_MAX_ROWS - 1;
        wb0.sheets[0].cond_formats[0].c1 = EXCEL_MAX_COLS - 1;
        let t0 = std::time::Instant::now();
        let _cache_big = CondFormatCache::build(&wb0.sheets[0], &wb0.string_pool, &wb0.style_table);
        assert!(
            t0.elapsed().as_secs() < 5,
            "Geniş sqref üzerinde CondFormatCache::build donmamalı"
        );
    }
}
