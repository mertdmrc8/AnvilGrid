//! v5.0.0 Uçtan Uca Doğrulama Testleri:
//! - Hızlı Doldurma (Flash Fill): ayırıcı sonek, iki sütun birleştirme, baş harf + soyad
//! - Durum Çözümlemesi → Hedef Ara (Goal Seek): canlı formül sayısal çözücü
//! - Formül Denetleme: Etkileyenleri İzle, Bağımlıları İzle, Hata Denetimi
//! - Tablo Olarak Biçimlendir + Harici/Dahili Köprüler (`<hyperlinks>`) + Sekme Rengi (`<tabColor>`) OOXML round-trip

use anvilgrid_core::{
    flash_fill_column, format_as_table, CellValue, ColorRgb, Sheet, TablePreset, Workbook,
};
use anvilgrid_formula::{
    audit_sheet_errors, goal_seek, trace_dependents, trace_precedents, FormulaEngine,
};

#[test]
fn test_v5_flash_fill_goal_seek_audit_tables_hyperlinks_and_ooxml() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Analiz");

    // 1. Flash Fill (Hızlı Doldurma): A sütunu "SHP-40001..40003", B2'ye örnek "40001" yaz -> B3, B4 otomatik dolsun!
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Kod".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("No".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("SHP-40001".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(2, 0, CellValue::Text("SHP-40002".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(3, 0, CellValue::Text("SHP-40003".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 1, CellValue::Text("40001".into()), &mut wb.string_pool);
    wb.sheets[0].finalize_dimensions();

    let filled = flash_fill_column(&mut wb, 0, 1).expect("Flash fill çalışmalı");
    assert_eq!(filled, 2);
    assert_eq!(wb.sheets[0].get_cell(2, 1, &wb.string_pool), CellValue::Int(40002));
    assert_eq!(wb.sheets[0].get_cell(3, 1, &wb.string_pool), CellValue::Int(40003));

    // 2. Goal Seek (Hedef Ara): D2 = Fiyat (10), D3 = Adet (50), D4 = =D2*D3*1.20 -> Hedef D4=1200 için D2=20 olmalı!
    wb.sheets[0].set_cell_raw(1, 3, CellValue::Float(10.0), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(2, 3, CellValue::Float(50.0), &mut wb.string_pool);
    FormulaEngine::set_formula_cell(&mut wb, 0, 3, 3, "=D2*D3*1.2");
    wb.sheets[0].finalize_dimensions();

    let (sol, iters) = goal_seek(&mut wb, 0, 3, 3, 1200.0, 1, 3).expect("Goal seek yakınsamalı");
    assert!((sol - 20.0).abs() < 1e-4, "Beklenen 20.0, bulunan {} ({} adım)", sol, iters);
    let d4 = wb.sheets[0].columns[3].get_numeric(3).unwrap_or(0.0);
    assert!((d4 - 1200.0).abs() < 1e-4, "Beklenen 1200.0, bulunan {}", d4);

    // 3. Formül Denetleme: Etkileyenler, Bağımlılar ve Hata Denetimi
    let precs = trace_precedents(&wb, 0, 3, 3);
    assert!(precs.contains(&(0, 1, 3)) && precs.contains(&(0, 2, 3)));
    let deps = trace_dependents(&wb, 0, 1, 3);
    assert!(deps.contains(&(0, 3, 3)));

    FormulaEngine::set_formula_cell(&mut wb, 0, 4, 3, "=10/0");
    let errs = audit_sheet_errors(&wb, 0);
    assert_eq!(errs, vec![(4, 3, "#DIV/0!".to_string())]);
    // Hata hücresini temizleyelim ki gerçek Excel testinde temiz hesaplama olsun
    wb.sheets[0].formulas.remove(&(4, 3));
    wb.sheets[0].set_cell_raw(4, 3, CellValue::Empty, &mut wb.string_pool);

    // 4. Tablo Olarak Biçimlendir + Sekme Rengi + Harici & Dahili Köprüler + Sayfa Çoğaltma
    let styled_rows = format_as_table(&mut wb, 0, 0, 3, 0, 1, TablePreset::OfficeBlue, true);
    assert_eq!(styled_rows, 4);
    wb.sheets[0].tab_color = Some(ColorRgb::new(33, 150, 83));
    wb.sheets[0].hyperlinks.insert((0, 4), "https://github.com/mertdmrc8/AnvilGrid".to_string());
    wb.sheets[0].set_cell_raw(0, 4, CellValue::Text("AnvilGrid Repo".into()), &mut wb.string_pool);

    let dup_idx = wb.duplicate_sheet(0).expect("Sayfa çoğaltılabilmeli");
    assert_eq!(wb.sheets[dup_idx].name, "Analiz (2)");
    wb.sheets[0].hyperlinks.insert((1, 4), "#'Analiz (2)'!A1".to_string());
    wb.sheets[0].set_cell_raw(1, 4, CellValue::Text("Sayfa 2'ye Git".into()), &mut wb.string_pool);
    wb.active_sheet = 0;

    // 5. OOXML Round-trip + gerçek MS Excel doğrulaması için isteğe bağlı çıktı
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v5_full.xlsx");
    anvilgrid_io::save_workbook(&wb, &path).unwrap();
    if let Ok(extra) = std::env::var("ANVILGRID_V5_VERIFY_OUT") {
        let _ = std::fs::copy(&path, &extra);
    }

    let re = anvilgrid_io::open_workbook(&path).unwrap();
    assert_eq!(re.sheets.len(), 2);
    assert_eq!(re.sheets[0].tab_color, Some(ColorRgb::new(33, 150, 83)));
    assert_eq!(
        re.sheets[0].hyperlinks.get(&(0, 4)).map(|s| s.as_str()),
        Some("https://github.com/mertdmrc8/AnvilGrid")
    );
    assert_eq!(
        re.sheets[0].hyperlinks.get(&(1, 4)).map(|s| s.as_str()),
        Some("#'Analiz (2)'!A1")
    );
}
