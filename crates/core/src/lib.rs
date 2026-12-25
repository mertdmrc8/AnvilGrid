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
    ColumnData,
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
pub use undo::{RowMetadataSnapshot, UndoAction, UndoStack, MAX_UNDO_BYTES};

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
}
