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
    col_index_to_letters, format_excel_date, format_general_float, format_with_excel_pattern,
    letters_to_col_index, parse_a1_ref, round_decimal_f64, CellValue, ColumnData,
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
    cmp_tr_collation, lower_tr_char, lower_tr_str, ColumnSummary, EmbeddedImage, FindMatch,
    MarginPreset, PageSetup, PaperSize, SelectionStats, Sheet, TableSpec, Workbook,
    DEFAULT_COL_WIDTH, DEFAULT_ROW_HEIGHT,
};
pub use string_pool::StringPool;
pub use style::{
    BorderLine, CellBorders, CellStyle, ColorRgb, HAlign, NumberFormat, RleStyleColumn, StyleId,
    StyleTable, VAlign,
};
pub use undo::{RowMetadataSnapshot, UndoAction, UndoStack};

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
}
