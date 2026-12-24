//! v9.1.0 QA Audit I/O Regresyon Testleri: G02 (PDF sayı taşması), G03 (AutoFilter `.xlsx` kalıcılığı),
//! ve G15 (Senaryolar `<scenarios>` `.xlsx` kalıcılığı).

use anvilgrid_core::{
    AHashSet, CellStyle, CellValue, ColumnFilterRule, NumberFormat, ScenarioSpec, Sheet, Workbook,
};
use anvilgrid_io::html_export::ExcelPrintOptions;
use anvilgrid_io::pdf_export::export_excel_print_pdf;
use anvilgrid_io::xlsx_reader::read_xlsx;
use anvilgrid_io::xlsx_writer::write_xlsx;

#[test]
fn test_g03_autofilter_criteria_and_hidden_rows_xlsx_roundtrip() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Hareket");
    wb.sheets[0].ensure_dimensions(2401, 3);
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Cari".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Tutar".into()), &mut wb.string_pool);

    // 2,400 satır: 200 tanesi "C01", geri kalanı "C02".."C12"
    for r in 1..=2400 {
        let code = format!("C{:02}", ((r - 1) % 12) + 1);
        wb.sheets[0].set_cell_raw(r, 0, CellValue::Text(code), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 1, CellValue::Int(r as i64 * 10), &mut wb.string_pool);
    }

    // Aktif C01 filtresi uygula (200 satır + 1 başlık = 201 görünür)
    let mut allowed = AHashSet::new();
    allowed.insert("C01".to_string());
    wb.set_column_filter(
        0,
        0,
        Some(ColumnFilterRule {
            allowed_values: Some(allowed),
            include_blanks: false,
            condition: None,
        }),
    );
    assert_eq!(wb.sheets[0].filter.visible_rows.len(), 201);

    let tmp = std::env::temp_dir().join("anvilgrid_g03_autofilter_roundtrip.xlsx");
    write_xlsx(&wb, &tmp).expect("XLSX yazılabilmeli");

    // Ham sheet1.xml içinde <filterColumn> ve hidden="1" olduğunu doğrula
    let file = std::fs::File::open(&tmp).expect("XLSX açılabilmeli");
    let mut zip = zip::ZipArchive::new(file).expect("ZIP okunabilmeli");
    let mut xml_txt = String::new();
    std::io::Read::read_to_string(
        &mut zip.by_name("xl/worksheets/sheet1.xml").unwrap(),
        &mut xml_txt,
    )
    .unwrap();
    assert!(xml_txt.contains("<filterColumn colId=\"0\">"), "filterColumn yazılmalı");
    assert!(xml_txt.contains("<filter val=\"C01\"/>"), "filter val yazılmalı");
    assert!(xml_txt.contains("hidden=\"1\""), "Filtre dışı satırlar hidden=\"1\" olmalı");

    // Tekrar aç: tam 200 filtrelenmiş satır (+1 başlık = 201) görünmeli!
    let mut reopened = read_xlsx(&tmp).expect("XLSX geri okunabilmeli");
    assert!(reopened.sheets[0].filter.enabled);
    assert!(reopened.sheets[0].filter.has_active_rules());
    assert_eq!(reopened.sheets[0].filter.visible_rows.len(), 201);
    assert_eq!(reopened.sheets[0].row_count, 2401);

    // Filtreyi temizleyince TÜM 2.400 satır (2401 satır başlık dahil) görünür olmalı (gizli kalmamalı!)
    reopened.clear_all_filters(0);
    assert!(!reopened.sheets[0].filter.has_active_rules());
    assert!(
        reopened.sheets[0].hidden_rows.is_empty(),
        "AutoFilter temizlenince filtre nedeniyle gizli satırlar kalmamalı!"
    );
    assert_eq!(
        reopened.sheets[0].filter.visible_row_count(reopened.sheets[0].row_count),
        2401
    );

    let _ = std::fs::remove_file(&tmp);
}

#[test]
fn test_g15_scenarios_ooxml_xlsx_roundtrip() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Model");
    wb.sheets[0].ensure_dimensions(25, 8);
    wb.sheets[0].set_cell_raw(19, 3, CellValue::Int(10), &mut wb.string_pool); // D20
    wb.sheets[0].scenarios.push(ScenarioSpec {
        name: "İyimser".to_string(),
        changes: vec![(19, 3, "20".to_string()), (19, 4, "0.15".to_string())],
    });
    wb.sheets[0].scenarios.push(ScenarioSpec {
        name: "Kötümser".to_string(),
        changes: vec![(19, 3, "5".to_string())],
    });

    let tmp = std::env::temp_dir().join("anvilgrid_g15_scenarios_roundtrip.xlsx");
    write_xlsx(&wb, &tmp).expect("Senaryolu XLSX yazılabilmeli");

    let reopened = read_xlsx(&tmp).expect("Senaryolu XLSX geri okunabilmeli");
    assert_eq!(reopened.sheets[0].scenarios.len(), 2);
    assert_eq!(reopened.sheets[0].scenarios[0].name, "İyimser");
    assert_eq!(
        reopened.sheets[0].scenarios[0].changes,
        vec![(19, 3, "20".to_string()), (19, 4, "0.15".to_string())]
    );
    assert_eq!(reopened.sheets[0].scenarios[1].name, "Kötümser");
    assert_eq!(
        reopened.sheets[0].scenarios[1].changes,
        vec![(19, 3, "5".to_string())]
    );

    let _ = std::fs::remove_file(&tmp);
}

#[test]
fn test_g02_pdf_narrow_negative_number_never_clips_minus_sign() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("DarSutun");
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Tutar".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 0, CellValue::Float(-1021.90), &mut wb.string_pool);
    let sid = wb.style_table.intern(CellStyle {
        num_fmt: NumberFormat::Decimal2,
        ..Default::default()
    });
    wb.sheets[0].set_style_id(1, 0, sid);
    // Çok dar sütun (32px -> ~23pt -> 4-5 karakter)
    wb.sheets[0].set_col_width(0, 32.0);
    // Çok sütun ekle ki ölçek daralsın
    for c in 1..14 {
        wb.sheets[0].set_cell_raw(0, c, CellValue::Text(format!("S{c}")), &mut wb.string_pool);
        wb.sheets[0].set_col_width(c, 80.0);
    }

    let tmp = std::env::temp_dir().join("anvilgrid_g02_pdf_overflow.pdf");
    let opts = ExcelPrintOptions::default();
    let _ = export_excel_print_pdf(&wb, 0, &tmp, &opts).expect("PDF yazılabilmeli");
    let raw_bytes = std::fs::read(&tmp).expect("PDF okunabilmeli");
    let raw = String::from_utf8_lossy(&raw_bytes);
    // Eksi işareti kırpılıp pozitif "1.021,90" ya da "-1.02…" olarak asla görünmemeli; "###" üretmeli!
    assert!(
        raw.contains("###"),
        "Dar sütunda sığmayan negatif sayı PDF'te '###' göstermeli!"
    );
    assert!(
        !raw.contains("(1.021,90)"),
        "Negatif sayı asla pozitif gibi kırpılmamalı!"
    );
    let _ = std::fs::remove_file(&tmp);
}
