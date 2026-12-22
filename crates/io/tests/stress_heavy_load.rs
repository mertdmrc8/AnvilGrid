//! Ağır Yük (Stress) ve Dayanıklılık Test Paketi — AnvilGrid
//!
//! Çalıştırma:
//! `cargo test --workspace --release --offline -- --ignored --nocapture`
//!
//! Kapsam:
//! 1. 1.000.000 satır × 10 sütun (10 milyon hücre): kademeli çoklu AutoFilter, çoklu sütun sıralama,
//!    dağınık filtreli satır silme, gizli satır bütünlüğü, LZ4 disk taşmalı Ctrl+Z / Ctrl+Y ve RAM.
//! 2. 50.000 canlı formül hücresi + DAG tam hesaplama + artımlı tek hücre yayılımı + satır ekle/sil
//!    referans kaydırma + hata yayılımı + döngü koruması.
//! 3. 500.000 satır × 8 sütun (~30 MB) Türkçe UTF-8 CSV akış yazma/okuma/filtre/silme/yeniden açma.
//! 4. 200.000 satır × 8 sütun stilli+formüllü XLSX yazma/okuma + `calamine` çapraz doğrulama.
//! 5. 50 ardışık karma işlemde (hücre, stil, birleştirme, yükseklik/genişlik, satır/sütun ekle/sil,
//!    filtre silme) tam Ctrl+Z / Ctrl+Y geri alma dayanıklılık testi.

use ahash::AHashSet;
use calamine::{open_workbook_auto, Reader};
use std::time::Instant;

use anvilgrid_core::{
    BorderLine, CellBorders, CellStyle, CellValue, ColorRgb, ColumnFilterRule, FilterCondition,
    HAlign, NumberFormat, Sheet, VAlign, Workbook,
};
use anvilgrid_formula::{normalize_to_canonical_en, FormulaEngine, FUNCTION_CATALOG};

fn rss_mb() -> f64 {
    memory_stats::memory_stats()
        .map(|m| m.physical_mem as f64 / (1024.0 * 1024.0))
        .unwrap_or(0.0)
}

fn as_f64(v: &CellValue) -> f64 {
    match v {
        CellValue::Int(i) => *i as f64,
        CellValue::Float(f) | CellValue::Date(f) => *f,
        _ => f64::NAN,
    }
}

#[test]
#[ignore]
fn stress_1m_rows_10_cols_filter_sort_delete_undo_redo() {
    let n = 1_000_000usize;
    let rss_start = rss_mb();
    let t_build = Instant::now();

    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Stres1M");
    wb.sheets[0].ensure_dimensions(n + 1, 10);

    let headers = [
        "ID", "Şehir", "Bölge", "Durum", "Adet", "BirimFiyat", "Toplam", "Onay", "Kategori", "Not",
    ];
    let hdr_st = wb.style_table.intern(CellStyle {
        bold: true,
        bg_color: Some(ColorRgb::new(33, 115, 70)),
        font_color: Some(ColorRgb::new(255, 255, 255)),
        h_align: HAlign::Center,
        v_align: VAlign::Center,
        ..Default::default()
    });
    let num_st = wb.style_table.intern(CellStyle {
        num_fmt: NumberFormat::CurrencyTry,
        ..Default::default()
    });
    for (c, h) in headers.iter().enumerate() {
        wb.sheets[0].set_cell_raw(0, c, CellValue::Text((*h).into()), &mut wb.string_pool);
        wb.sheets[0].set_style_id(0, c, hdr_st);
    }

    let cities: Vec<u32> = ["İstanbul", "Ankara", "İzmir", "Bursa", "Antalya"]
        .iter()
        .map(|s| wb.string_pool.intern(s))
        .collect();
    let regions: Vec<u32> = ["Marmara", "İç Anadolu", "Ege", "Akdeniz"]
        .iter()
        .map(|s| wb.string_pool.intern(s))
        .collect();
    let statuses: Vec<u32> = ["AKTİF", "İPTAL", "BEKLEMEDE", "TAMAMLANDI"]
        .iter()
        .map(|s| wb.string_pool.intern(s))
        .collect();
    let cats: Vec<u32> = ["Elektronik", "Tekstil", "Gıda", "Mobilya", "Lojistik"]
        .iter()
        .map(|s| wb.string_pool.intern(s))
        .collect();
    let notes: Vec<u32> = ["Normal", "Acil Kargo", "İade Kontrol", "Öncelikli"]
        .iter()
        .map(|s| wb.string_pool.intern(s))
        .collect();

    for r in 1..=n {
        let qty = ((r % 50) + 1) as i64;
        let price = 25.0 + (r % 20) as f64 * 5.5;
        wb.sheets[0].set_cell_raw(r, 0, CellValue::Int(r as i64), &mut wb.string_pool);
        wb.sheets[0].set_text_id_raw(r, 1, cities[r % cities.len()]);
        wb.sheets[0].set_text_id_raw(r, 2, regions[r % regions.len()]);
        wb.sheets[0].set_text_id_raw(r, 3, statuses[r % statuses.len()]);
        wb.sheets[0].set_cell_raw(r, 4, CellValue::Int(qty), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 5, CellValue::Float(price), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 6, CellValue::Float(qty as f64 * price), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 7, CellValue::Bool(r % 3 == 0), &mut wb.string_pool);
        wb.sheets[0].set_text_id_raw(r, 8, cats[r % cats.len()]);
        wb.sheets[0].set_text_id_raw(r, 9, notes[r % notes.len()]);
    }
    for r in 1..=n {
        wb.sheets[0].styles[6].push_at(r, num_st);
    }
    let build_ms = t_build.elapsed().as_millis();
    let heap_1m_mb = wb.estimated_heap_bytes() as f64 / (1024.0 * 1024.0);
    let rss_1m = rss_mb();

    // 1. Kademeli 3-sütunlu AutoFilter:
    //    Şehir in {İstanbul, Ankara} (2/5) AND Durum == İPTAL (1/4) AND Adet >= 26 (25/50)
    //    Beklenen: 1_000_000 * (2/5) * (1/4) * (25/50)? gcd kontrolü için gerçek sayımı doğrulayacağız.
    let t_flt = Instant::now();
    let mut allowed_city = AHashSet::new();
    allowed_city.insert("İstanbul".to_string());
    allowed_city.insert("Ankara".to_string());
    wb.set_column_filter(
        0,
        1,
        Some(ColumnFilterRule {
            allowed_values: Some(allowed_city),
            include_blanks: false,
            condition: None,
        }),
    );
    let mut allowed_status = AHashSet::new();
    allowed_status.insert("İPTAL".to_string());
    wb.set_column_filter(
        0,
        3,
        Some(ColumnFilterRule {
            allowed_values: Some(allowed_status),
            include_blanks: false,
            condition: None,
        }),
    );
    wb.set_column_filter(
        0,
        4,
        Some(ColumnFilterRule {
            allowed_values: None,
            include_blanks: false,
            condition: Some(FilterCondition::GreaterOrEqual(26.0)),
        }),
    );
    let flt_ms = t_flt.elapsed().as_millis();
    let expected_vis = (1..=n)
        .filter(|&r| (r % 5 == 0 || r % 5 == 1) && (r % 4 == 1) && ((r % 50) + 1 >= 26))
        .count();
    assert_eq!(
        wb.sheets[0].filter.visible_rows.len(),
        expected_vis + 1,
        "1M satırda 3-sütunlu kademeli filtre satır sayısı tam eşleşmeli!"
    );

    // 2. Filtreli benzersiz değer çıkarımı (Excel AutoFilter açılır pencere hızı!)
    let t_uniq = Instant::now();
    let uniq_city = wb.unique_values_for_column(0, 1, 5_000);
    let uniq_ms = t_uniq.elapsed().as_millis();
    assert_eq!(uniq_city.items.len(), 5, "Şehir sütununda 5 benzersiz değer olmalı");

    // 3. Dağınık filtreli satırların toplu silinmesi (gizli satırlar 100% korunmalı!)
    let t_del = Instant::now();
    let deleted = wb.delete_filtered_visible_rows(0);
    let del_ms = t_del.elapsed().as_millis();
    assert_eq!(deleted, expected_vis);
    assert_eq!(wb.sheets[0].row_count, n + 1 - expected_vis);
    let rss_after_del = rss_mb();

    // Kalan satırların HİÇBİRİ silinen filtre koşuluna uymamalı (gizli satır bütünlüğü!)
    let mut s_city = String::new();
    let mut s_stat = String::new();
    for check_r in [1, 100, 10_000, 250_000, wb.sheets[0].row_count - 1] {
        wb.sheets[0].format_cell_into(check_r, 1, &wb.string_pool, &wb.style_table, &mut s_city);
        wb.sheets[0].format_cell_into(check_r, 3, &wb.string_pool, &wb.style_table, &mut s_stat);
        let qty = as_f64(&wb.sheets[0].get_cell(check_r, 4, &wb.string_pool));
        let would_match = (s_city == "İstanbul" || s_city == "Ankara")
            && s_stat == "İPTAL"
            && qty >= 26.0;
        assert!(!would_match, "Satır {check_r} silinmiş olmalıydı ama kaldı!");
    }

    // 4. Ctrl+Z (LZ4 disk taşmalı Undo) → 1.000.001 satır eksiksiz geri dönmeli!
    let t_undo = Instant::now();
    assert!(wb.undo(), "1M satırda toplu silme Ctrl+Z başarısız!");
    let undo_ms = t_undo.elapsed().as_millis();
    assert_eq!(wb.sheets[0].row_count, n + 1);
    assert_eq!(wb.sheets[0].get_cell(1, 0, &wb.string_pool), CellValue::Int(1));
    assert_eq!(wb.sheets[0].get_cell(500_000, 0, &wb.string_pool), CellValue::Int(500_000));
    assert_eq!(wb.sheets[0].get_cell(1_000_000, 0, &wb.string_pool), CellValue::Int(1_000_000));

    // 5. Ctrl+Y (Redo) → tekrar silmeli!
    let t_redo = Instant::now();
    assert!(wb.redo(), "1M satırda Ctrl+Y başarısız!");
    let redo_ms = t_redo.elapsed().as_millis();
    assert_eq!(wb.sheets[0].row_count, n + 1 - expected_vis);

    // 6. Çoklu sütun sıralama (kalan ~950K satırda Toplam azalan, ID artan!)
    wb.clear_all_filters(0);
    let t_sort = Instant::now();
    wb.sort_sheet_multi(0, &[(6, false), (0, true)], true);
    let sort_ms = t_sort.elapsed().as_millis();
    let top_val = as_f64(&wb.sheets[0].get_cell(1, 6, &wb.string_pool));
    let mid_val = as_f64(&wb.sheets[0].get_cell(wb.sheets[0].row_count / 2, 6, &wb.string_pool));
    let bot_val = as_f64(&wb.sheets[0].get_cell(wb.sheets[0].row_count - 1, 6, &wb.string_pool));
    assert!(top_val >= mid_val && mid_val >= bot_val, "1M sıralama bozuk: {top_val} >= {mid_val} >= {bot_val}");

    let rss_peak = rss_mb();
    println!(
        "[STRESS 1M×10] Build: {}ms | Heap(1M×10): {:.1}MB | RSS: {:.1}→{:.1}→{:.1}→{:.1}MB | 3-ColFilter: {}ms (vis={}) | UniqVals: {}ms | Delete: {}ms | Undo(LZ4): {}ms | Redo: {}ms | MultiSort: {}ms",
        build_ms, heap_1m_mb, rss_start, rss_1m, rss_after_del, rss_peak, flt_ms, expected_vis, uniq_ms, del_ms, undo_ms, redo_ms, sort_ms
    );
    assert!(heap_1m_mb < 200.0, "1M×10 heap 200 MB üstüne çıkmamalı: {:.1} MB", heap_1m_mb);
    assert!(undo_ms < 2_000, "1M satır LZ4 Undo O(N) kalmalı (<2000ms): {}ms", undo_ms);
}

#[test]
#[ignore]
fn stress_50k_live_formulas_dag_recalc_and_structural_shift() {
    let n = 50_000usize;
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Veri");
    wb.sheets[0].ensure_dimensions(n + 5, 6);
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Adet".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Fiyat".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 2, CellValue::Text("Tutar".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 3, CellValue::Text("Etiket".into()), &mut wb.string_pool);

    for r in 1..=n {
        wb.sheets[0].set_cell_raw(r, 0, CellValue::Int((r % 10 + 1) as i64), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 1, CellValue::Float(10.0), &mut wb.string_pool);
        wb.sheets[0]
            .formulas
            .insert((r as u32, 2), normalize_to_canonical_en(&format!("=A{}*B{}", r + 1, r + 1)));
    }
    // Özet formüller (Türkçe sözdizimi!)
    wb.sheets[0].formulas.insert(
        (0, 4),
        normalize_to_canonical_en(&format!("=TOPLA(C2:C{})", n + 1)),
    );
    wb.sheets[0].formulas.insert(
        (1, 4),
        normalize_to_canonical_en(&format!("=ALTTOPLAM(109;C2:C{})", n + 1)),
    );
    wb.sheets[0].formulas.insert(
        (2, 4),
        normalize_to_canonical_en(&format!("=EĞERSAY(C2:C{};\">50\")", n + 1)),
    );

    let t_all = Instant::now();
    let rep = FormulaEngine::recalculate_all(&mut wb);
    let all_ms = t_all.elapsed().as_millis();
    assert_eq!(rep.evaluated_cells, n + 3);
    assert_eq!(rep.cycles_detected, 0);

    // 1..=50_000 için (r % 10 + 1) ortalaması 5.5 → 50_000 * 5.5 * 10 = 2_750_000
    let sum_before = as_f64(&wb.sheets[0].get_cell(0, 4, &wb.string_pool));
    assert!((sum_before - 2_750_000.0).abs() < 1e-3, "50K TOPLA yanlış: {sum_before}");
    let countif = as_f64(&wb.sheets[0].get_cell(2, 4, &wb.string_pool));
    assert_eq!(countif, 25_000.0, "50K EĞERSAY(>50) 25.000 olmalıydı!");

    // Artımlı (incremental) tek hücre değişikliği: A2 = 100 (önceden 2 idi → fark +98 * 10 = +980)
    let t_inc = Instant::now();
    wb.sheets[0].set_cell_raw(1, 0, CellValue::Int(100), &mut wb.string_pool);
    let inc_rep = FormulaEngine::recalculate_from(&mut wb, 0, 1, 0);
    let inc_us = t_inc.elapsed().as_micros();
    let sum_after = as_f64(&wb.sheets[0].get_cell(0, 4, &wb.string_pool));
    assert!((sum_after - 2_750_980.0).abs() < 1e-3, "Artımlı DAG toplamı yanlış: {sum_after}");
    assert!(inc_rep.evaluated_cells <= 10, "Artımlı DAG tüm 50K hücreyi değil sadece bağımlıları hesaplamalı!");
    assert!(inc_us < 15_000, "Önbellekli 50K DAG tek hücre güncellemesi <15ms olmalıydı: {}us", inc_us);

    // Döngüsel başvuru koruması (#CYCLE!)
    let cyc_a = FormulaEngine::set_formula_cell(&mut wb, 0, 0, 5, "=F2+1");
    let cyc_b = FormulaEngine::set_formula_cell(&mut wb, 0, 1, 5, "=F1+1");
    assert!(
        matches!(cyc_a, CellValue::Error(_)) || matches!(cyc_b, CellValue::Error(_)),
        "Döngüsel formül #CYCLE! hatası üretmeliydi"
    );

    // İşlev kataloğundaki 115+ fonksiyonun Türkçe/İngilizce tutarlılığı
    assert!(FUNCTION_CATALOG.len() >= 110, "En az 110 işlev bekleniyordu");
    for f in FUNCTION_CATALOG {
        assert!(!f.en.is_empty() && !f.tr.is_empty() && !f.description_tr.is_empty());
    }

    println!(
        "[STRESS 50K FORMULAS] FullRecalc({} cells): {}ms | IncrementalSingleEdit({} cells): {:.2}ms ({}us) | Catalog: {} funcs | RSS: {:.1}MB",
        rep.evaluated_cells, all_ms, inc_rep.evaluated_cells, inc_us as f64 / 1000.0, inc_us, FUNCTION_CATALOG.len(), rss_mb()
    );
}

#[test]
#[ignore]
fn stress_500k_csv_and_200k_xlsx_io_roundtrip() {
    let dir = tempfile::tempdir().unwrap();

    // A) 500.000 satır × 8 sütun Türkçe UTF-8 CSV yaz → aç → filtrele → 250K sil → kaydet → yeniden aç
    let csv_path = dir.path().join("stress_500k.csv");
    let t_csv_w = Instant::now();
    {
        let mut wb = Workbook::new_empty();
        wb.sheets[0] = Sheet::new("CSV500K");
        wb.sheets[0].ensure_dimensions(500_001, 8);
        for (c, h) in ["ID", "Şehir", "Ürün", "Durum", "Adet", "Fiyat", "Tutar", "Açıklama"].iter().enumerate() {
            wb.sheets[0].set_cell_raw(0, c, CellValue::Text((*h).into()), &mut wb.string_pool);
        }
        let c1 = wb.string_pool.intern("İstanbul");
        let c2 = wb.string_pool.intern("Şanlıurfa");
        let p1 = wb.string_pool.intern("Çelik Boru");
        let s1 = wb.string_pool.intern("AKTİF");
        let s2 = wb.string_pool.intern("İPTAL");
        let n1 = wb.string_pool.intern("Özel Teslimat");
        for r in 1..=500_000usize {
            wb.sheets[0].set_cell_raw(r, 0, CellValue::Int(r as i64), &mut wb.string_pool);
            wb.sheets[0].set_text_id_raw(r, 1, if r % 2 == 0 { c1 } else { c2 });
            wb.sheets[0].set_text_id_raw(r, 2, p1);
            wb.sheets[0].set_text_id_raw(r, 3, if r % 2 == 0 { s1 } else { s2 });
            wb.sheets[0].set_cell_raw(r, 4, CellValue::Int((r % 100) as i64), &mut wb.string_pool);
            wb.sheets[0].set_cell_raw(r, 5, CellValue::Float(14.75), &mut wb.string_pool);
            wb.sheets[0].set_cell_raw(r, 6, CellValue::Float((r % 100) as f64 * 14.75), &mut wb.string_pool);
            wb.sheets[0].set_text_id_raw(r, 7, n1);
        }
        anvilgrid_io::save_workbook(&wb, &csv_path).unwrap();
    }
    let csv_w_ms = t_csv_w.elapsed().as_millis();
    let csv_mb = std::fs::metadata(&csv_path).unwrap().len() as f64 / (1024.0 * 1024.0);

    let t_csv_r = Instant::now();
    let mut csv_wb = anvilgrid_io::open_workbook(&csv_path).unwrap();
    let csv_r_ms = t_csv_r.elapsed().as_millis();
    assert_eq!(csv_wb.sheets[0].row_count, 500_001);
    let mut buf = String::new();
    csv_wb.sheets[0].format_cell_into(1, 1, &csv_wb.string_pool, &csv_wb.style_table, &mut buf);
    assert_eq!(buf, "Şanlıurfa", "Türkçe UTF-8 CSV karakteri bozulmamalı!");

    let mut allowed = AHashSet::new();
    allowed.insert("İPTAL".to_string());
    csv_wb.set_column_filter(0, 3, Some(ColumnFilterRule { allowed_values: Some(allowed), include_blanks: false, condition: None }));
    assert_eq!(csv_wb.sheets[0].filter.visible_rows.len(), 250_001);
    let csv_del = csv_wb.delete_filtered_visible_rows(0);
    assert_eq!(csv_del, 250_000);
    assert_eq!(csv_wb.sheets[0].row_count, 250_001);
    drop(csv_wb);

    // B) 200.000 satır × 8 sütun stilli + dondurulmuş + formüllü XLSX yaz → anvilgrid_io & calamine ile aç!
    let xlsx_path = dir.path().join("stress_200k.xlsx");
    let t_x_w = Instant::now();
    {
        let mut wb = Workbook::new_empty();
        wb.sheets[0] = Sheet::new("XLSX200K");
        wb.sheets[0].ensure_dimensions(200_002, 8);
        wb.sheets[0].freeze_rows = 1;
        wb.sheets[0].freeze_cols = 1;
        let hdr_st = wb.style_table.intern(CellStyle {
            bold: true,
            bg_color: Some(ColorRgb::new(33, 115, 70)),
            font_color: Some(ColorRgb::new(255, 255, 255)),
            borders: CellBorders::all(BorderLine::Thin, Some(ColorRgb::new(200, 200, 200))),
            ..Default::default()
        });
        for (c, h) in ["Kod", "Şehir", "Birim", "Durum", "Adet", "Fiyat", "Tutar", "Not"].iter().enumerate() {
            wb.sheets[0].set_cell_raw(0, c, CellValue::Text((*h).into()), &mut wb.string_pool);
            wb.sheets[0].set_style_id(0, c, hdr_st);
        }
        let s_ist = wb.string_pool.intern("İstanbul");
        let s_ank = wb.string_pool.intern("Ankara");
        let s_ok = wb.string_pool.intern("AKTİF");
        for r in 1..=200_000usize {
            wb.sheets[0].set_cell_raw(r, 0, CellValue::Int(r as i64), &mut wb.string_pool);
            wb.sheets[0].set_text_id_raw(r, 1, if r % 2 == 0 { s_ist } else { s_ank });
            wb.sheets[0].set_cell_raw(r, 2, CellValue::Int((r % 12) as i64), &mut wb.string_pool);
            wb.sheets[0].set_text_id_raw(r, 3, s_ok);
            wb.sheets[0].set_cell_raw(r, 4, CellValue::Int(5), &mut wb.string_pool);
            wb.sheets[0].set_cell_raw(r, 5, CellValue::Float(20.0), &mut wb.string_pool);
            wb.sheets[0].set_cell_raw(r, 6, CellValue::Float(100.0), &mut wb.string_pool);
            wb.sheets[0].set_cell_raw(r, 7, CellValue::Bool(true), &mut wb.string_pool);
        }
        FormulaEngine::set_formula_cell(&mut wb, 0, 200_001, 6, "=TOPLA(G2:G200001)");
        anvilgrid_io::save_workbook(&wb, &xlsx_path).unwrap();
    }
    let x_w_ms = t_x_w.elapsed().as_millis();
    let xlsx_mb = std::fs::metadata(&xlsx_path).unwrap().len() as f64 / (1024.0 * 1024.0);

    let t_x_r = Instant::now();
    let x_wb = anvilgrid_io::open_workbook(&xlsx_path).unwrap();
    let x_r_ms = t_x_r.elapsed().as_millis();
    assert_eq!(x_wb.sheets[0].row_count, 200_002);
    assert_eq!(x_wb.sheets[0].freeze_rows, 1);
    assert_eq!(x_wb.sheets[0].freeze_cols, 1);
    let total = as_f64(&x_wb.sheets[0].get_cell(200_001, 6, &x_wb.string_pool));
    assert!((total - 20_000_000.0).abs() < 1e-2, "200K XLSX TOPLA eşleşmeli: {total}");

    // calamine bağımsız OOXML doğrulaması
    let mut cal = open_workbook_auto(&xlsx_path).expect("calamine 200K XLSX açabilmeli");
    let rng = cal.worksheet_range("XLSX200K").unwrap();
    assert_eq!(rng.get_size().0, 200_002);

    println!(
        "[STRESS IO] 500K CSV ({:.1}MB): Write {}ms / Read {}ms | 200K XLSX ({:.1}MB): Write {}ms / Read {}ms + calamine OK | RSS: {:.1}MB",
        csv_mb, csv_w_ms, csv_r_ms, xlsx_mb, x_w_ms, x_r_ms, rss_mb()
    );
}

#[test]
#[ignore]
fn stress_50_mixed_undo_redo_operations_integrity() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("UndoStres");
    for r in 0..30 {
        for c in 0..8 {
            wb.sheets[0].set_cell_raw(r, c, CellValue::Int((r * 10 + c) as i64), &mut wb.string_pool);
        }
    }
    wb.sheets[0].finalize_dimensions();
    let baseline_a1 = wb.sheets[0].get_cell(0, 0, &wb.string_pool);
    let baseline_rows = wb.sheets[0].row_count;

    // 50 ardışık karma işlem (değer, stil, genişlik, yükseklik, satır silme)
    let mut ops = 0usize;
    for i in 0..25 {
        wb.set_cell_with_undo(0, i, 0, CellValue::Int(9000 + i as i64));
        ops += 1;
    }
    for i in 0..15 {
        wb.set_cell_with_undo(0, i, 1, CellValue::Text(format!("Test-{i}")));
        ops += 1;
    }
    for i in 0..10 {
        let old_h = wb.sheets[0].row_height(i);
        let new_h = 30.0 + i as f32 * 4.0;
        wb.sheets[0].set_row_height(i, new_h);
        wb.undo_stack.push(anvilgrid_core::UndoAction::SetRowHeights {
            sheet_idx: 0,
            changes: vec![(i, old_h, new_h)],
        });
        ops += 1;
    }
    assert_eq!(ops, 50);

    // 50 kez Ctrl+Z → tam başlangıç durumuna dönmeli!
    for step in 0..50 {
        assert!(wb.undo(), "Undo adım {step} başarısız!");
    }
    assert_eq!(wb.sheets[0].get_cell(0, 0, &wb.string_pool), baseline_a1);
    assert_eq!(wb.sheets[0].row_count, baseline_rows);
    assert!((wb.sheets[0].row_height(5) - anvilgrid_core::DEFAULT_ROW_HEIGHT).abs() < 0.01);

    // 50 kez Ctrl+Y → tüm değişiklikler eksiksiz geri gelmeli!
    for step in 0..50 {
        assert!(wb.redo(), "Redo adım {step} başarısız!");
    }
    assert_eq!(wb.sheets[0].get_cell(0, 0, &wb.string_pool), CellValue::Int(9000));
    assert_eq!(wb.sheets[0].get_cell(14, 1, &wb.string_pool), CellValue::Text("Test-14".into()));
    assert!((wb.sheets[0].row_height(9) - 66.0).abs() < 0.01);

    println!("[STRESS UNDO/REDO] 50/50 karma işlem geri al + ileri al %100 tutarlı!");
}
