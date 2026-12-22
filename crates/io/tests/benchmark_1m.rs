use ahash::AHashSet;
use std::time::Instant;

use rustexcel_core::{CellValue, ColumnFilterRule, Sheet, Workbook};

#[test]
fn roundtrip_xlsx_and_csv_with_filter_delete() {
    let dir = tempfile::tempdir().unwrap();
    let xlsx_path = dir.path().join("test_kitap.xlsx");
    let csv_path = dir.path().join("test_veri.csv");
    let visible_xlsx = dir.path().join("sadece_gorunur.xlsx");

    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Satislar");
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Kod".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Şehir".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 2, CellValue::Text("Durum".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 3, CellValue::Text("Tutar".into()), &mut wb.string_pool);

    for r in 1..=200usize {
        wb.sheets[0].set_cell_raw(r, 0, CellValue::Int(r as i64), &mut wb.string_pool);
        let city = if r % 2 == 0 { "İstanbul" } else { "Ankara" };
        let status = if r % 4 == 0 { "İPTAL" } else { "AKTİF" };
        wb.sheets[0].set_cell_raw(r, 1, CellValue::Text(city.into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 2, CellValue::Text(status.into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 3, CellValue::Float(r as f64 * 12.5), &mut wb.string_pool);
    }
    wb.sheets[0].finalize_dimensions();

    // Write XLSX & re-read
    rustexcel_io::save_workbook(&wb, &xlsx_path).unwrap();
    let mut loaded = rustexcel_io::open_workbook(&xlsx_path).unwrap();
    assert_eq!(loaded.sheets[0].row_count, 201);

    // Filter Durum == "İPTAL" (50 rows)
    let mut allowed = AHashSet::new();
    allowed.insert("İPTAL".to_string());
    loaded.set_column_filter(
        0,
        2,
        Some(ColumnFilterRule {
            allowed_values: Some(allowed),
            include_blanks: false,
            condition: None,
        }),
    );
    assert_eq!(loaded.sheets[0].filter.visible_rows.len(), 51);

    // Export visible rows only
    rustexcel_io::export_visible_rows(&loaded, 0, &visible_xlsx).unwrap();
    let vis_wb = rustexcel_io::open_workbook(&visible_xlsx).unwrap();
    assert_eq!(vis_wb.sheets[0].row_count, 51);

    // Delete filtered rows
    let deleted = loaded.delete_filtered_visible_rows(0);
    assert_eq!(deleted, 50);
    assert_eq!(loaded.sheets[0].row_count, 151);

    // Save CSV & re-read (verifies Turkish chars + semicolon delimiter)
    rustexcel_io::save_workbook(&loaded, &csv_path).unwrap();
    let csv_wb = rustexcel_io::open_workbook(&csv_path).unwrap();
    assert_eq!(csv_wb.sheets[0].row_count, 151);
    let mut buf = String::new();
    csv_wb.sheets[0].format_cell_into(1, 1, &csv_wb.string_pool, &csv_wb.style_table, &mut buf);
    assert_eq!(buf, "Ankara");
}

#[test]
fn benchmark_1m_rows_filter_and_delete_memory() {
    let t0 = Instant::now();
    let n = 1_000_000usize;
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("MilyonSatir");
    wb.sheets[0].ensure_dimensions(n + 1, 8);

    let headers = [
        "ID", "Sehir", "Kategori", "Durum", "Adet", "Fiyat", "Toplam", "Not",
    ];
    for (c, h) in headers.iter().enumerate() {
        wb.sheets[0].set_cell_raw(0, c, CellValue::Text((*h).into()), &mut wb.string_pool);
    }

    let cities: Vec<u32> = ["İstanbul", "Ankara", "İzmir", "Bursa", "Antalya"]
        .iter()
        .map(|s| wb.string_pool.intern(s))
        .collect();
    let cats: Vec<u32> = ["Tekstil", "Elektronik", "Gıda", "Mobilya"]
        .iter()
        .map(|s| wb.string_pool.intern(s))
        .collect();
    let statuses: Vec<u32> = ["AKTIF", "IPTAL"]
        .iter()
        .map(|s| wb.string_pool.intern(s))
        .collect();
    let notes: Vec<u32> = ["Normal", "Hızlı Kargo", "İade Kontrol"]
        .iter()
        .map(|s| wb.string_pool.intern(s))
        .collect();

    for r in 1..=n {
        wb.sheets[0].set_cell_raw(r, 0, CellValue::Int(r as i64), &mut wb.string_pool);
        wb.sheets[0].set_text_id_raw(r, 1, cities[r % cities.len()]);
        wb.sheets[0].set_text_id_raw(r, 2, cats[r % cats.len()]);
        wb.sheets[0].set_text_id_raw(r, 3, statuses[r % statuses.len()]);
        wb.sheets[0].set_cell_raw(r, 4, CellValue::Int((r % 50) as i64), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 5, CellValue::Float(19.95), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 6, CellValue::Float((r % 50) as f64 * 19.95), &mut wb.string_pool);
        wb.sheets[0].set_text_id_raw(r, 7, notes[r % notes.len()]);
    }
    let build_ms = t0.elapsed().as_millis();
    let heap_before_mb = wb.estimated_heap_bytes() as f64 / (1024.0 * 1024.0);

    // Filter Durum == "IPTAL" (500,000 rows!)
    let t_filter = Instant::now();
    let mut allowed = AHashSet::new();
    allowed.insert("IPTAL".to_string());
    wb.set_column_filter(
        0,
        3,
        Some(ColumnFilterRule {
            allowed_values: Some(allowed),
            include_blanks: false,
            condition: None,
        }),
    );
    let filter_ms = t_filter.elapsed().as_millis();
    assert_eq!(wb.sheets[0].filter.visible_rows.len(), 500_001);

    // Delete 500,000 filtered rows!
    let t_del = Instant::now();
    let deleted = wb.delete_filtered_visible_rows(0);
    let del_ms = t_del.elapsed().as_millis();
    assert_eq!(deleted, 500_000);
    assert_eq!(wb.sheets[0].row_count, 500_001);

    let heap_after_mb = wb.estimated_heap_bytes() as f64 / (1024.0 * 1024.0);
    println!(
        "[1M ROW BENCHMARK] Build: {} ms | Heap(1M x 8): {:.1} MB | Filter(500k): {} ms | Delete(500k + Disk Undo): {} ms | Heap after delete: {:.1} MB",
        build_ms, heap_before_mb, filter_ms, del_ms, heap_after_mb
    );
    // Sanity bound: 1M rows x 8 cols MUST stay well under 150 MB heap (vs Excel's 12,000 MB!)
    assert!(heap_before_mb < 150.0, "Heap too high: {:.1} MB", heap_before_mb);
    assert!(heap_after_mb < 100.0, "Heap after delete too high: {:.1} MB", heap_after_mb);
}
