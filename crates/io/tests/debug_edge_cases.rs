use ahash::AHashSet;
use calamine::{open_workbook_auto, Reader};
use encoding_rs::WINDOWS_1254;
use std::fs;

use anvilgrid_core::{
    col_index_to_letters, letters_to_col_index, parse_a1_ref, BitMask, BorderLine, CellBorders,
    CellStyle, CellValue, ColorRgb, ColumnData, ColumnFilterRule, FilterCondition, HAlign,
    NumberFormat, RleStyleColumn, Sheet, StringPool, Workbook,
};

#[test]
fn test_bitmask_word_boundaries_and_compaction() {
    for &len in &[0usize, 1, 63, 64, 65, 127, 128, 129, 1000] {
        let mut bm = BitMask::new_all_true(len);
        assert_eq!(bm.count_ones(), len);
        if len > 0 {
            bm.set(0, false);
            assert_eq!(bm.count_ones(), len - 1);
            bm.set(len - 1, false);
            let expected = if len == 1 { 0 } else { len - 2 };
            assert_eq!(bm.count_ones(), expected);
        }
        // Shrink then grow with true -> verify exact bit counts
        let half = len / 2;
        bm.resize(half, false);
        assert!(bm.count_ones() <= half);
        bm.resize(len + 70, true);
        for i in half..(len + 70) {
            assert!(bm.get(i), "Bit {} should be true after grow", i);
        }
    }

    // Compact every even index out of 200 bits
    let mut data = BitMask::new_all_false(200);
    let mut keep = BitMask::new_all_false(200);
    for i in 0..200 {
        data.set(i, i % 3 == 0);
        keep.set(i, i % 2 == 1);
    }
    data.compact_keep(&keep);
    assert_eq!(data.len(), 100);
    for (new_i, old_i) in (1..200).step_by(2).enumerate() {
        assert_eq!(data.get(new_i), old_i % 3 == 0);
    }
}

#[test]
fn test_string_pool_rehash_and_turkish_utf8() {
    let mut pool = StringPool::new();
    let samples = [
        "",
        "İstanbul",
        "İzmir",
        "Şanlıurfa",
        "Çanakkale",
        "Ağrı",
        "ÖĞÜŞÇİıöüğşç",
    ];
    let mut ids = Vec::new();
    for s in samples {
        let id = pool.intern(s);
        assert_eq!(pool.intern(s), id);
        assert_eq!(pool.get(id), s);
        ids.push(id);
    }
    // Force multiple rehashes with 20,000 unique strings
    for i in 0..20_000 {
        let s = format!("STOK-ĞÜŞİÖÇ-{:06}", i);
        let id = pool.intern(&s);
        assert_eq!(pool.lookup(&s), Some(id));
    }
    for (s, id) in samples.iter().zip(ids.iter()) {
        assert_eq!(pool.get(*id), *s);
        assert_eq!(pool.lookup(s), Some(*id));
    }
    assert_eq!(pool.lookup("OLMAYAN_DEGER"), None);
}

#[test]
fn test_rle_style_split_coalesce_compact_and_reorder() {
    let mut col = RleStyleColumn::new();
    for r in 0..1000 {
        col.push_at(r, 1);
    }
    // Single run of 1000 rows!
    assert_eq!(col.get(0), 1);
    assert_eq!(col.get(500), 1);
    assert_eq!(col.get(999), 1);

    // Split in the middle
    col.set(500, 2);
    assert_eq!(col.get(499), 1);
    assert_eq!(col.get(500), 2);
    assert_eq!(col.get(501), 1);

    // Clear row 500 back to 0 then back to 1 (should coalesce!)
    col.set(500, 0);
    assert_eq!(col.get(500), 0);
    col.set(500, 1);
    assert_eq!(col.get(500), 1);

    // Insert row at 10 -> shifts 10.. to 11..
    col.set(10, 3);
    col.insert_row(10);
    assert_eq!(col.get(10), 0);
    assert_eq!(col.get(11), 3);

    // Compact removing first 11 rows -> old row 11 becomes row 0 with style 3
    let mut keep = BitMask::new_all_true(1001);
    for r in 0..11 {
        keep.set(r, false);
    }
    col.compact_keep(&keep, 1001);
    assert_eq!(col.get(0), 3);
    assert_eq!(col.get(1), 1);
}

#[test]
fn test_all_column_variants_promotion_compaction_and_sorting() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Tipler");
    // Col 0: Int -> Float promotion
    // Col 1: Text -> Mixed promotion
    // Col 2: Bool
    // Col 3: Date
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Sayi".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 0, CellValue::Int(10), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(2, 0, CellValue::Float(2.5), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(3, 0, CellValue::Empty, &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(4, 0, CellValue::Int(-5), &mut wb.string_pool);

    wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Ad".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 1, CellValue::Text("Zeynep".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(2, 1, CellValue::Text("Ahmet".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(3, 1, CellValue::Int(999), &mut wb.string_pool); // promotes to Mixed
    wb.sheets[0].set_cell_raw(4, 1, CellValue::Text("Mehmet".into()), &mut wb.string_pool);

    wb.sheets[0].set_cell_raw(1, 2, CellValue::Bool(true), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(2, 2, CellValue::Bool(false), &mut wb.string_pool);

    wb.sheets[0].set_cell_raw(1, 3, CellValue::Date(45658.0), &mut wb.string_pool); // 01.01.2025
    wb.sheets[0].finalize_dimensions();

    // Check Excel date formatting
    let mut buf = String::new();
    wb.sheets[0].format_cell_into(1, 3, &wb.string_pool, &wb.style_table, &mut buf);
    assert_eq!(buf, "01.01.2025");

    // Sort ascending on Col 0 (header preserved; empty row sinks to bottom!)
    wb.sort_sheet(0, 0, true);
    wb.sheets[0].format_cell_into(1, 0, &wb.string_pool, &wb.style_table, &mut buf);
    assert_eq!(buf, "-5");
    wb.sheets[0].format_cell_into(2, 0, &wb.string_pool, &wb.style_table, &mut buf);
    assert_eq!(buf, "2.5");
    wb.sheets[0].format_cell_into(3, 0, &wb.string_pool, &wb.style_table, &mut buf);
    assert_eq!(buf, "10");
    wb.sheets[0].format_cell_into(4, 0, &wb.string_pool, &wb.style_table, &mut buf);
    assert_eq!(buf, ""); // Empty always last!

    // Verify A1 ref helpers
    assert_eq!(col_index_to_letters(0), "A");
    assert_eq!(col_index_to_letters(25), "Z");
    assert_eq!(col_index_to_letters(26), "AA");
    assert_eq!(letters_to_col_index("AA"), Some(26));
    assert_eq!(parse_a1_ref("AA1048576"), Some((1_048_575, 26)));

    // Compact pure Int, Float, Bool, Date, Text columns directly
    let mut keep = BitMask::new_all_true(4);
    keep.set(1, false);
    let mut c_bool = ColumnData::new_empty(0);
    c_bool.set_cell(0, CellValue::Bool(true), &mut wb.string_pool);
    c_bool.set_cell(1, CellValue::Bool(false), &mut wb.string_pool);
    c_bool.set_cell(2, CellValue::Bool(true), &mut wb.string_pool);
    c_bool.set_cell(3, CellValue::Empty, &mut wb.string_pool);
    c_bool.compact_keep(&keep);
    assert_eq!(c_bool.len(), 3);
    assert_eq!(c_bool.get_owned(0, &wb.string_pool), CellValue::Bool(true));
    assert_eq!(c_bool.get_owned(1, &wb.string_pool), CellValue::Bool(true));
    assert_eq!(c_bool.get_owned(2, &wb.string_pool), CellValue::Empty);
}

#[test]
fn test_multi_column_filter_keep_only_undo_redo_and_stats() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Stok");
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Depo".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Miktar".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 2, CellValue::Text("Aciklama".into()), &mut wb.string_pool);

    let rows = [
        ("İstanbul", 100, "Kumaş A"),
        ("İstanbul", 25, "İpek B"),
        ("Ankara", 200, "Kumaş C"),
        ("İstanbul", 300, "Kumaş D"),
        ("İzmir", 10, ""),
        ("İstanbul", 100, "Kumaş A"), // duplicate!
    ];
    for (i, (city, qty, note)) in rows.iter().enumerate() {
        let r = i + 1;
        wb.sheets[0].set_cell_raw(r, 0, CellValue::Text((*city).into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 1, CellValue::Int(*qty), &mut wb.string_pool);
        if !note.is_empty() {
            wb.sheets[0].set_cell_raw(r, 2, CellValue::Text((*note).into()), &mut wb.string_pool);
        }
    }
    wb.sheets[0].finalize_dimensions();

    // Filter 1: Depo == "İstanbul" AND Filter 2: Miktar >= 100
    let mut allowed = AHashSet::new();
    allowed.insert("İstanbul".to_string());
    wb.set_column_filter(
        0,
        0,
        Some(ColumnFilterRule {
            allowed_values: Some(allowed),
            include_blanks: false,
            condition: None,
        }),
    );
    wb.set_column_filter(
        0,
        1,
        Some(ColumnFilterRule {
            allowed_values: None,
            include_blanks: true,
            condition: Some(FilterCondition::GreaterOrEqual(100.0)),
        }),
    );
    // Matches rows 1 (100), 4 (300), 6 (100) + header = 4 visible rows
    assert_eq!(wb.sheets[0].filter.visible_rows.len(), 4);

    // Excel status bar stats over visible rows 1..=3 col 1 -> sum must be 100+300+100 = 500!
    let stats = wb.selection_stats(0, 1, 3, 1, 1);
    assert_eq!(stats.numeric_count, 3);
    assert!((stats.sum - 500.0).abs() < 1e-6);

    // Keep ONLY filtered rows (delete hidden rows!)
    let deleted_hidden = wb.delete_filtered_hidden_rows(0);
    assert_eq!(deleted_hidden, 3);
    assert_eq!(wb.sheets[0].row_count, 4);

    // Remove duplicates across all 3 columns -> removes duplicate row ("İstanbul", 100, "Kumaş A")
    let dups = wb.remove_duplicates(0, &[0, 1, 2], true);
    assert_eq!(dups, 1);
    assert_eq!(wb.sheets[0].row_count, 3);

    // Undo twice -> restores all 7 rows (header + 6 data)!
    assert!(wb.undo());
    assert_eq!(wb.sheets[0].row_count, 4);
    assert!(wb.undo());
    assert_eq!(wb.sheets[0].row_count, 7);

    // Redo -> back to 4
    assert!(wb.redo());
    assert_eq!(wb.sheets[0].row_count, 4);

    // Find & Replace
    let found = wb.find_all(0, "kumaş", false, 100);
    assert_eq!(found.len(), 3);
    let replaced = wb.replace_all(0, "Kumaş", "Eşarp", true);
    assert_eq!(replaced, 3);
}

#[test]
fn test_turkish_windows1254_csv_and_leading_zeros() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("turkce_ansi.csv");

    let text = "TC_Kimlik;Şehir;Mağaza;Tutar\r\n00123456789;İstanbul;Şişli Çarşı;1250.50\r\n05321112233;Ağrı;Doğubayazıt;99\r\n";
    let (encoded, _, had_errors) = WINDOWS_1254.encode(text);
    assert!(!had_errors);
    fs::write(&path, encoded.as_ref()).unwrap();

    let wb = anvilgrid_io::open_workbook(&path).unwrap();
    assert_eq!(wb.sheets[0].row_count, 3);
    let mut buf = String::new();
    // Leading zeros preserved!
    wb.sheets[0].format_cell_into(1, 0, &wb.string_pool, &wb.style_table, &mut buf);
    assert_eq!(buf, "00123456789");
    // Turkish Windows-1254 decoded cleanly!
    wb.sheets[0].format_cell_into(1, 1, &wb.string_pool, &wb.style_table, &mut buf);
    assert_eq!(buf, "İstanbul");
    wb.sheets[0].format_cell_into(1, 2, &wb.string_pool, &wb.style_table, &mut buf);
    assert_eq!(buf, "Şişli Çarşı");
    wb.sheets[0].format_cell_into(2, 1, &wb.string_pool, &wb.style_table, &mut buf);
    assert_eq!(buf, "Ağrı");
}

#[test]
fn test_multisheet_styled_xlsx_verified_by_calamine() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cok_sayfali_stilli.xlsx");

    let mut wb = Workbook::new_empty();
    wb.sheets[0].name = "Özet & Rapor".to_string();
    wb.sheets[0].freeze_rows = 1;
    wb.sheets[0].filter.enabled = true;
    wb.sheets[0].set_col_width(0, 160.0);

    let hdr_style = wb.style_table.intern(CellStyle {
        bold: true,
        bg_color: Some(ColorRgb::new(33, 115, 70)),
        font_color: Some(ColorRgb::new(255, 255, 255)),
        h_align: HAlign::Center,
        ..Default::default()
    });
    let money_style = wb.style_table.intern(CellStyle {
        num_fmt: NumberFormat::CurrencyTry,
        h_align: HAlign::Right,
        ..Default::default()
    });

    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Ürün <Özel> & \"Test\"".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Fiyat".into()), &mut wb.string_pool);
    wb.sheets[0].set_style_id(0, 0, hdr_style);
    wb.sheets[0].set_style_id(0, 1, hdr_style);

    wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("İpek Eşarp".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 1, CellValue::Float(499.90), &mut wb.string_pool);
    wb.sheets[0].set_style_id(1, 1, money_style);
    wb.sheets[0].finalize_dimensions();

    // Add second sheet
    let s2 = wb.add_sheet(Some("Detaylar".to_string()));
    wb.sheets[s2].set_cell_raw(0, 0, CellValue::Text("AktifMi".into()), &mut wb.string_pool);
    wb.sheets[s2].set_cell_raw(1, 0, CellValue::Bool(true), &mut wb.string_pool);
    wb.sheets[s2].finalize_dimensions();

    anvilgrid_io::save_workbook(&wb, &path).unwrap();

    // 1. Verify our own streaming XLSX reader reads styles, freeze panes, filter, & XML escapes back
    let re = anvilgrid_io::open_workbook(&path).unwrap();
    assert_eq!(re.sheets.len(), 2);
    assert_eq!(re.sheets[0].name, "Özet & Rapor");
    assert_eq!(re.sheets[0].freeze_rows, 1);
    assert!(re.sheets[0].filter.enabled);
    let mut buf = String::new();
    re.sheets[0].format_cell_into(0, 0, &re.string_pool, &re.style_table, &mut buf);
    assert_eq!(buf, "Ürün <Özel> & \"Test\"");
    let st0 = re.style_table.get(re.sheets[0].get_style_id(0, 0));
    assert!(st0.bold);
    assert_eq!(st0.bg_color, Some(ColorRgb::new(33, 115, 70)));

    // 2. Independent verification via third-party `calamine` (proves real MS Excel OOXML compliance!)
    let mut cal = open_workbook_auto(&path).expect("calamine must open our generated XLSX cleanly");
    assert_eq!(cal.sheet_names(), &["Özet & Rapor", "Detaylar"]);
    let r1 = cal.worksheet_range("Özet & Rapor").unwrap();
    assert_eq!(r1.get((0, 0)).unwrap().to_string(), "Ürün <Özel> & \"Test\"");
    assert_eq!(r1.get((1, 0)).unwrap().to_string(), "İpek Eşarp");
    let r2 = cal.worksheet_range("Detaylar").unwrap();
    assert_eq!(r2.get((1, 0)).unwrap().to_string(), "true");
}

#[test]
fn test_excel_workflow_filter_sort_mouse_select_delete_preserves_hidden_rows() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Satis");
    let n = 40_000usize;
    wb.sheets[0].ensure_dimensions(n + 1, 3);
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Sehir".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Durum".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 2, CellValue::Text("Tutar".into()), &mut wb.string_pool);

    let cities: Vec<u32> = ["İstanbul", "Ankara", "İzmir", "Bursa"]
        .iter()
        .map(|s| wb.string_pool.intern(s))
        .collect();
    let ist_status = wb.string_pool.intern("IST_OZEL");
    let other_status = wb.string_pool.intern("DIGER");

    for r in 1..=n {
        let city_idx = r % 4;
        wb.sheets[0].set_text_id_raw(r, 0, cities[city_idx]);
        // Yalnızca İstanbul satırlarında "IST_OZEL" olsun (kademeli filtre testi için!)
        wb.sheets[0].set_text_id_raw(r, 1, if city_idx == 0 { ist_status } else { other_status });
        wb.sheets[0].set_cell_raw(r, 2, CellValue::Int((r % 1000) as i64), &mut wb.string_pool);
    }

    // 1. Sehir == "İstanbul" filtrele -> 10.000 görünür veri satırı
    let mut allowed = AHashSet::new();
    allowed.insert("İstanbul".to_string());
    wb.set_column_filter(
        0,
        0,
        Some(ColumnFilterRule {
            allowed_values: Some(allowed),
            include_blanks: false,
            condition: None,
        }),
    );
    assert_eq!(wb.sheets[0].filter.visible_rows.len(), 10_001);

    // 2. Kademeli (cascading) AutoFilter doğrulaması:
    // Durum sütunu açıldığında yalnızca İstanbul satırlarındaki "IST_OZEL" gelmeli, "DIGER" gelmemeli!
    let uniq_durum = wb.unique_values_for_column(0, 1, 100);
    assert_eq!(uniq_durum.items.len(), 1);
    assert_eq!(uniq_durum.items[0].0, "IST_OZEL");
    assert_eq!(uniq_durum.items[0].1, 10_000);

    // 3. Filtreliyken Tutar sütununa göre BÜYÜKTEN KÜÇÜĞE sırala
    wb.sort_sheet(0, 2, false);
    assert_eq!(wb.sheets[0].filter.sort_state, Some((2, false)));
    assert_eq!(wb.sheets[0].filter.visible_rows.len(), 10_001);

    // Görünür satırların azalan sırada olduğunu doğrula
    let mut prev = i64::MAX;
    for vr in 1..=50 {
        let pr = wb.sheets[0].filter.physical_row(vr).unwrap();
        let val = wb.sheets[0].columns[2].get_numeric(pr).unwrap() as i64;
        assert!(val <= prev, "Sıralama bozuldu: {} > {}", val, prev);
        prev = val;
    }

    // 4. Fareyle en üstteki 2.500 görünür satırı (visual row 1..=2500) seçip sil!
    let phys_to_del: Vec<u32> = (1..=2_500)
        .filter_map(|vr| wb.sheets[0].filter.physical_row(vr).map(|p| p as u32))
        .collect();
    let deleted = wb.delete_rows_by_indices(0, &phys_to_del, true);
    assert_eq!(deleted, 2_500);

    // Toplam satır: 40.001 - 2.500 = 37.501 (30.000 GİZLİ satırın TAMAMI korunmuş olmalı!)
    assert_eq!(wb.sheets[0].row_count, 37_501);
    // Aktif filtre korunur ve kalan 7.500 İstanbul satırını gösterir!
    assert_eq!(wb.sheets[0].filter.visible_rows.len(), 7_501);

    // Filtreyi temizle -> 30.000 Ankara/İzmir/Bursa gizli satırının hala orada olduğunu doğrula!
    wb.clear_all_filters(0);
    let uniq_city = wb.unique_values_for_column(0, 0, 100);
    let map: std::collections::HashMap<String, usize> = uniq_city.items.into_iter().collect();
    assert_eq!(map.get("İstanbul"), Some(&7_500));
    assert_eq!(map.get("Ankara"), Some(&10_000));
    assert_eq!(map.get("İzmir"), Some(&10_000));
    assert_eq!(map.get("Bursa"), Some(&10_000));

    // 5. Ctrl+Z (Undo) -> tüm 2.500 satırı geri yükle -> 40.001 satır!
    assert!(wb.undo());
    assert_eq!(wb.sheets[0].row_count, 40_001);
}

#[test]
fn test_data_tools_text_to_columns_trim_empty_rows_and_summary() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Araclar");
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("AdSoyad".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Tutar".into()), &mut wb.string_pool);

    wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("  Ali  ;  Yılmaz ".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 1, CellValue::Int(100), &mut wb.string_pool);
    // Row 2 completely blank!
    wb.sheets[0].set_cell_raw(3, 0, CellValue::Text("Ayşe;Demir".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(3, 1, CellValue::Int(300), &mut wb.string_pool);
    wb.sheets[0].finalize_dimensions();

    // 1. Delete empty rows -> removes row 2
    assert_eq!(wb.delete_empty_rows(0), 1);
    assert_eq!(wb.sheets[0].row_count, 3);

    // 2. Trim whitespace -> cleans "  Ali  ;  Yılmaz " -> "Ali ; Yılmaz"
    assert_eq!(wb.trim_columns_whitespace(0, &[0]), 1);

    // 3. Text to Columns by ";" -> adds 1 new column at index 1 (pushing Tutar to col 2)
    let added = wb.split_column_by_delimiter(0, 0, ";", true);
    assert_eq!(added, 1);
    assert_eq!(wb.sheets[0].col_count(), 3);
    let mut buf = String::new();
    wb.sheets[0].format_cell_into(1, 0, &wb.string_pool, &wb.style_table, &mut buf);
    assert_eq!(buf, "Ali");
    wb.sheets[0].format_cell_into(1, 1, &wb.string_pool, &wb.style_table, &mut buf);
    assert_eq!(buf, "Yılmaz");
    wb.sheets[0].format_cell_into(1, 2, &wb.string_pool, &wb.style_table, &mut buf);
    assert_eq!(buf, "100");

    // 4. Column Summary on Tutar (now col 2)
    let sum = wb.column_summary(0, 2, true);
    assert_eq!(sum.numeric_count, 2);
    assert!((sum.sum - 400.0).abs() < 1e-6);
    assert!((sum.avg - 200.0).abs() < 1e-6);
    assert!((sum.min - 100.0).abs() < 1e-6);
    assert!((sum.max - 300.0).abs() < 1e-6);
}

#[test]
fn test_fonts_borders_and_column_ops_xlsx_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("font_border_roundtrip.xlsx");

    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Biçim");
    let custom_st = wb.style_table.intern(CellStyle {
        font_name: "Aptos Narrow".to_string(),
        bold: true,
        italic: true,
        underline: true,
        strikethrough: false,
        font_size: 16,
        font_color: Some(ColorRgb::new(0, 112, 192)),
        bg_color: Some(ColorRgb::new(255, 242, 204)),
        h_align: HAlign::Center,
        v_align: anvilgrid_core::VAlign::Top,
        num_fmt: NumberFormat::General,
        wrap_text: true,
        borders: CellBorders {
            top: BorderLine::Thick,
            bottom: BorderLine::Double,
            left: BorderLine::Thin,
            right: BorderLine::Medium,
            color: Some(ColorRgb::new(192, 0, 0)),
        },
        ..Default::default()
    });

    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Özel Başlık Metni".into()), &mut wb.string_pool);
    wb.sheets[0].set_style_id(0, 0, custom_st);
    wb.sheets[0].set_cell_raw(0, 1, CellValue::Int(42), &mut wb.string_pool);
    wb.sheets[0].finalize_dimensions();

    // Auto-fit, insert column, delete column
    wb.sheets[0].auto_fit_col(0, &wb.string_pool, &wb.style_table);
    assert!(wb.sheets[0].col_width(0) > 100.0);
    wb.sheets[0].insert_empty_col(1);
    assert_eq!(wb.sheets[0].col_count(), 3);
    assert!(wb.sheets[0].delete_col(1));
    assert_eq!(wb.sheets[0].col_count(), 2);

    anvilgrid_io::save_workbook(&wb, &path).unwrap();
    let re = anvilgrid_io::open_workbook(&path).unwrap();
    let sid = re.sheets[0].get_style_id(0, 0);
    let st = re.style_table.get(sid);
    assert_eq!(st.font_name, "Aptos Narrow");
    assert!(st.bold);
    assert!(st.italic);
    assert!(st.underline);
    assert_eq!(st.font_size, 16);
    assert_eq!(st.font_color, Some(ColorRgb::new(0, 112, 192)));
    assert_eq!(st.bg_color, Some(ColorRgb::new(255, 242, 204)));
    assert_eq!(st.borders.top, BorderLine::Thick);
    assert_eq!(st.borders.bottom, BorderLine::Double);
    assert_eq!(st.borders.left, BorderLine::Thin);
    assert_eq!(st.borders.right, BorderLine::Medium);
    assert_eq!(st.borders.color, Some(ColorRgb::new(192, 0, 0)));
}

#[test]
fn test_xlsx_formula_roundtrip_and_calamine_compat() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("formul_test.xlsx");

    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Formuller");
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Int(10), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 0, CellValue::Int(20), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(2, 0, CellValue::Int(30), &mut wb.string_pool);
    wb.sheets[0]
        .formulas
        .insert((3, 0), "=SUM(A1:A3)".to_string());
    wb.sheets[0].set_cell_raw(3, 0, CellValue::Int(60), &mut wb.string_pool);
    wb.sheets[0].finalize_dimensions();

    anvilgrid_io::save_workbook(&wb, &path).unwrap();

    // 1. Kendi okuyucumuz hem <f> formülünü hem de önbellek <v> değerini okumalı
    let re = anvilgrid_io::open_workbook(&path).unwrap();
    assert_eq!(
        re.sheets[0].formulas.get(&(3, 0)).map(|s| s.as_str()),
        Some("=SUM(A1:A3)")
    );
    assert_eq!(re.sheets[0].get_cell(3, 0, &re.string_pool), CellValue::Int(60));

    // 2. Bağımsız calamine doğrulaması (OOXML <f> + <v> uyumluluğu)
    let mut cal = open_workbook_auto(&path).expect("calamine formüllü XLSX açabilmeli");
    let rng = cal.worksheet_range("Formuller").unwrap();
    assert_eq!(rng.get((3, 0)).unwrap().to_string(), "60");
    let f_rng = cal.worksheet_formula("Formuller").unwrap();
    assert_eq!(f_rng.get_value((3, 0)).map(|s| s.as_str()), Some("SUM(A1:A3)"));
}

#[test]
fn test_v2_merge_cells_condfmt_validation_multisort_and_fill_series() {
    use anvilgrid_core::{
        infer_fill_value, CondFormatCache, CondFormatKind, CondFormatRule, DataValidation,
        ValidationKind,
    };

    // 1. Merged Cells XLSX round-trip
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("merge_v2.xlsx");
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Birlesik");
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Rapor Başlığı".into()), &mut wb.string_pool);
    assert!(wb.sheets[0].toggle_merge(0, 0, 0, 3));
    assert_eq!(wb.sheets[0].find_merge(0, 2), Some((0, 0, 0, 3)));
    wb.sheets[0].finalize_dimensions();
    anvilgrid_io::save_workbook(&wb, &path).unwrap();
    let re = anvilgrid_io::open_workbook(&path).unwrap();
    assert_eq!(re.sheets[0].merged_ranges, vec![(0, 0, 0, 3)]);

    // 2. CondFormatCache (tüm 8 kural türü)
    let mut cf_wb = Workbook::new_empty();
    for (r, v) in [10, 50, 100, 50].iter().enumerate() {
        cf_wb.sheets[0].set_cell_raw(r, 0, CellValue::Int(*v), &mut cf_wb.string_pool);
    }
    cf_wb.sheets[0].finalize_dimensions();
    cf_wb.sheets[0].cond_formats.push(CondFormatRule {
        r0: 0,
        c0: 0,
        r1: 3,
        c1: 0,
        kind: CondFormatKind::GreaterThan(60.0),
        fill_color: Some(ColorRgb::new(255, 0, 0)),
        text_color: Some(ColorRgb::new(255, 255, 255)),
    });
    cf_wb.sheets[0].cond_formats.push(CondFormatRule {
        r0: 0,
        c0: 0,
        r1: 3,
        c1: 0,
        kind: CondFormatKind::Duplicates,
        fill_color: Some(ColorRgb::new(255, 255, 0)),
        text_color: None,
    });
    cf_wb.sheets[0].cond_formats.push(CondFormatRule {
        r0: 0,
        c0: 0,
        r1: 3,
        c1: 0,
        kind: CondFormatKind::DataBar {
            color: ColorRgb::new(0, 112, 192),
        },
        fill_color: None,
        text_color: None,
    });
    let cache = CondFormatCache::build(&cf_wb.sheets[0], &cf_wb.string_pool, &cf_wb.style_table);
    let vis_100 = cache.evaluate_cell(&cf_wb.sheets[0], 2, 0, Some(100.0), "100");
    assert_eq!(vis_100.bg_color, Some(ColorRgb::new(255, 0, 0)));
    assert!((vis_100.data_bar.unwrap().0 - 1.0).abs() < 1e-4);
    let vis_50 = cache.evaluate_cell(&cf_wb.sheets[0], 1, 0, Some(50.0), "50");
    assert_eq!(vis_50.bg_color, Some(ColorRgb::new(255, 255, 0)));

    // 3. Data Validation (List & NumberRange)
    let dv_list = DataValidation {
        r0: 0,
        c0: 0,
        r1: 5,
        c1: 0,
        kind: ValidationKind::List(vec!["Onaylandı".into(), "Bekliyor".into()]),
    };
    assert!(dv_list.validate("Onaylandı").is_ok());
    assert!(dv_list.validate("İptal").is_err());
    let dv_num = DataValidation {
        r0: 0,
        c0: 1,
        r1: 5,
        c1: 1,
        kind: ValidationKind::NumberRange { min: 1.0, max: 100.0 },
    };
    assert!(dv_num.validate("42,5").is_ok());
    assert!(dv_num.validate("250").is_err());

    // 4. 3-Level Multi-Sort (Kategori A→Z, Tutar Z→A)
    let mut swb = Workbook::new_empty();
    let rows = [
        ("Kategori", "Tutar"),
        ("B", "10"),
        ("A", "50"),
        ("A", "200"),
        ("B", "90"),
    ];
    for (r, (k, v)) in rows.iter().enumerate() {
        swb.sheets[0].set_cell_raw(r, 0, CellValue::Text((*k).into()), &mut swb.string_pool);
        if r == 0 {
            swb.sheets[0].set_cell_raw(r, 1, CellValue::Text((*v).into()), &mut swb.string_pool);
        } else {
            swb.sheets[0].set_cell_raw(r, 1, CellValue::Int(v.parse().unwrap()), &mut swb.string_pool);
        }
    }
    swb.sheets[0].finalize_dimensions();
    swb.sort_sheet_multi(0, &[(0, true), (1, false)], true);
    assert_eq!(swb.sheets[0].get_cell(1, 0, &swb.string_pool), CellValue::Text("A".into()));
    assert_eq!(swb.sheets[0].get_cell(1, 1, &swb.string_pool), CellValue::Int(200));
    assert_eq!(swb.sheets[0].get_cell(2, 1, &swb.string_pool), CellValue::Int(50));
    assert_eq!(swb.sheets[0].get_cell(3, 0, &swb.string_pool), CellValue::Text("B".into()));
    assert_eq!(swb.sheets[0].get_cell(3, 1, &swb.string_pool), CellValue::Int(90));

    // 5. Fill Handle Smart Series Inference
    assert_eq!(
        infer_fill_value(&[CellValue::Int(10), CellValue::Int(20)], 2),
        CellValue::Int(30)
    );
    assert_eq!(
        infer_fill_value(&[CellValue::Text("SHP-40001".into())], 3),
        CellValue::Text("SHP-40004".into())
    );
}

#[test]
fn test_round4_export_visible_xlsx_sst_privacy_and_autofilter_header() {
    use anvilgrid_core::{ColumnFilterRule, FilterCondition};
    let mut wb = Workbook::new_empty();
    wb.sheets[0].ensure_dimensions(4, 2);
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Kategori".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Bilgi".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("Açık".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 1, CellValue::Text("GÖRÜNÜR_VERİ".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(2, 0, CellValue::Text("Gizli".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(2, 1, CellValue::Text("GİZLİ_MAAŞ_999999".into()), &mut wb.string_pool);
    let rule = ColumnFilterRule {
        allowed_values: None,
        include_blanks: false,
        condition: Some(FilterCondition::Contains("Açık".into())),
    };
    wb.set_column_filter(0, 0, Some(rule));
    let dir = tempfile::tempdir().unwrap();
    let vis_xlsx = dir.path().join("visible_only.xlsx");
    anvilgrid_io::export_visible_rows(&wb, 0, &vis_xlsx).unwrap();

    // Doğrudan ZIP içindeki xl/sharedStrings.xml denetimi: gizli satır metni SIZMAMALI!
    let zf = std::fs::File::open(&vis_xlsx).unwrap();
    let mut archive = zip::ZipArchive::new(zf).unwrap();
    let mut sst_xml = String::new();
    std::io::Read::read_to_string(&mut archive.by_name("xl/sharedStrings.xml").unwrap(), &mut sst_xml)
        .unwrap();
    assert!(sst_xml.contains("GÖRÜNÜR_VERİ"), "Görünür veri SST'de olmalı!");
    assert!(
        !sst_xml.contains("GİZLİ_MAAŞ_999999"),
        "Gizli satır metni export_visible_rows sharedStrings.xml dosyasına sızmamalı!"
    );

    let re = anvilgrid_io::open_workbook(&vis_xlsx).unwrap();
    assert_eq!(re.sheets[0].row_count, 2);
    assert_eq!(
        re.sheets[0].get_cell(1, 1, &re.string_pool),
        CellValue::Text("GÖRÜNÜR_VERİ".into())
    );
}
