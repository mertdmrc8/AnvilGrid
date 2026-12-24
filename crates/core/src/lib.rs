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
    apply_subtotals, create_pivot_sheet, flash_fill_column, format_as_table, infer_fill_value,
    rebuild_pivot_sheet, remove_subtotals, subtotal_func_label, ChartKind, ChartSpec,
    CondFormatCache, CondFormatKind, CondFormatRule, CondFormatVisual, DataValidation, PivotAgg,
    PivotSpec, ScenarioSpec, SlicerSpec, SparklineKind, SparklineSpec, TablePreset,
    ValidationKind,
};
pub use filter::{
    extract_unique_values_cascading, ColumnFilterRule, FilterCondition, SheetFilter,
    UniqueColumnValues,
};
pub use sheet::{
    ColumnSummary, EmbeddedImage, FindMatch, MarginPreset, PageSetup, PaperSize, SelectionStats,
    Sheet, TableSpec, Workbook, DEFAULT_COL_WIDTH, DEFAULT_ROW_HEIGHT,
};
pub use string_pool::StringPool;
pub use style::{
    BorderLine, CellBorders, CellStyle, ColorRgb, HAlign, NumberFormat, RleStyleColumn, StyleId,
    StyleTable, VAlign,
};
pub use undo::{UndoAction, UndoStack};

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
}
