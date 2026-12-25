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

#[test]
fn test_round6_xlsx_comments_print_area_breaks_setup_date1904_quotes_charts_and_shared_ranges() {
    use anvilgrid_core::{
        ChartKind, ChartSpec, CondFormatKind, CondFormatRule, DataValidation, EmbeddedImage,
        MarginPreset, PaperSize, ValidationKind,
    };
    use std::io::Write;

    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Rapor 2026");
    wb.sheets[0].ensure_dimensions(20, 6);
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Ürün".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Tutar".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("15\" Monitor".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 1, CellValue::Int(5000), &mut wb.string_pool);

    // Comments, Print Area, Page Breaks, Page Setup
    wb.sheets[0].comments.insert((1, 0), "İndirimli stok & kontrol".into());
    wb.sheets[0].print_area = Some((0, 0, 10, 3));
    wb.sheets[0].page_setup.print_area = Some((0, 0, 10, 3));
    wb.sheets[0].manual_row_breaks = vec![5, 12];
    wb.sheets[0].manual_col_breaks = vec![2];
    wb.sheets[0].page_setup.landscape = true;
    wb.sheets[0].page_setup.paper_size = PaperSize::A3;
    wb.sheets[0].page_setup.apply_margin_preset(MarginPreset::Narrow);
    wb.sheets[0].page_setup.print_gridlines = false;

    // Double-quote validation & conditional formatting
    wb.sheets[0].validations.push(DataValidation {
        r0: 1,
        c0: 0,
        r1: 10,
        c1: 0,
        kind: ValidationKind::List(vec!["15\" Monitor".into(), "27\" Ekran".into()]),
    });
    wb.sheets[0].cond_formats.push(CondFormatRule {
        r0: 1,
        c0: 0,
        r1: 10,
        c1: 0,
        kind: CondFormatKind::EqualsText("15\" Monitor".into()),
        fill_color: None,
        text_color: None,
    });
    wb.sheets[0].cond_formats.push(CondFormatRule {
        r0: 1,
        c0: 0,
        r1: 10,
        c1: 0,
        kind: CondFormatKind::ContainsText("15\"".into()),
        fill_color: None,
        text_color: None,
    });

    // Chart + Embedded Image with specific anchor position
    wb.sheets[0].charts.push(ChartSpec {
        title: "Satış Grafiği".into(),
        kind: ChartKind::Line,
        label_col: 0,
        value_col: 1,
        r0: 1,
        r1: 5,
        linked_pivot: false,
    });
    wb.sheets[0].images.push(EmbeddedImage {
        name: "logo.png".into(),
        ext: "png".into(),
        anchor_row: 3,
        anchor_col: 2,
        width_px: 288,
        height_px: 110,
        bytes: vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0],
    });

    let tmp = std::env::temp_dir().join("anvilgrid_r6_full_roundtrip.xlsx");
    write_xlsx(&wb, &tmp).expect("XLSX yazılabilmeli");

    let reopened = read_xlsx(&tmp).expect("XLSX geri okunabilmeli");
    let sh = &reopened.sheets[0];
    assert_eq!(sh.comments.get(&(1, 0)).map(|s| s.as_str()), Some("İndirimli stok & kontrol"));
    assert_eq!(sh.print_area, Some((0, 0, 10, 3)));
    assert_eq!(sh.page_setup.print_area, Some((0, 0, 10, 3)));
    assert_eq!(sh.manual_row_breaks, vec![5, 12]);
    assert_eq!(sh.manual_col_breaks, vec![2]);
    assert!(sh.page_setup.landscape);
    assert_eq!(sh.page_setup.paper_size, PaperSize::A3);
    assert_eq!(sh.page_setup.margin_preset, MarginPreset::Narrow);
    assert!(!sh.page_setup.print_gridlines);
    assert_eq!(
        sh.validations[0].kind,
        ValidationKind::List(vec!["15\" Monitor".into(), "27\" Ekran".into()])
    );
    assert!(matches!(
        &sh.cond_formats[0].kind,
        CondFormatKind::EqualsText(s) if s == "15\" Monitor"
    ));
    assert!(matches!(
        &sh.cond_formats[1].kind,
        CondFormatKind::ContainsText(s) if s == "15\""
    ));
    assert_eq!(sh.charts.len(), 1);
    assert_eq!(sh.charts[0].kind, ChartKind::Line);
    assert_eq!(sh.charts[0].title, "Satış Grafiği");
    assert_eq!(sh.charts[0].label_col, 0);
    assert_eq!(sh.charts[0].value_col, 1);
    assert_eq!(sh.images.len(), 1);
    assert_eq!((sh.images[0].anchor_row, sh.images[0].anchor_col), (3, 2));
    let _ = std::fs::remove_file(&tmp);

    // Synthesize a 1904-date + full-col/full-row shared formula .xlsx and verify parsing!
    let tmp1904 = std::env::temp_dir().join("anvilgrid_r6_date1904_shared.xlsx");
    {
        let f = std::fs::File::create(&tmp1904).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        z.start_file("xl/workbook.xml", opts).unwrap();
        write!(
            z,
            r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <workbookPr date1904="1"/>
  <sheets><sheet name="S1" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#
        )
        .unwrap();
        z.start_file("xl/_rels/workbook.xml.rels", opts).unwrap();
        write!(
            z,
            r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"#
        )
        .unwrap();
        z.start_file("xl/styles.xml", opts).unwrap();
        write!(
            z,
            r#"<?xml version="1.0" encoding="UTF-8"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <cellXfs count="2"><xf numFmtId="0"/><xf numFmtId="14" applyNumberFormat="1"/></cellXfs>
</styleSheet>"#
        )
        .unwrap();
        z.start_file("xl/worksheets/sheet1.xml", opts).unwrap();
        write!(
            z,
            r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1">
      <c r="A1" s="1"><v>0</v></c>
      <c r="B1"><f t="shared" ref="B1:C1" si="0">SUM(A:A)</f><v>0</v></c>
      <c r="C1"><f t="shared" si="0"/><v>0</v></c>
    </row>
    <row r="2">
      <c r="D2"><f t="shared" ref="D2:D3" si="1">SUM(2:2)</f><v>0</v></c>
    </row>
    <row r="3">
      <c r="D3"><f t="shared" si="1"/><v>0</v></c>
    </row>
  </sheetData>
</worksheet>"#
        )
        .unwrap();
        z.finish().unwrap();
    }
    let wb1904 = read_xlsx(&tmp1904).expect("1904 xlsx okunabilmeli");
    assert_eq!(
        wb1904.sheets[0].get_cell(0, 0, &wb1904.string_pool),
        CellValue::Date(1462.0),
        "date1904='1' serial 0 must adjust to 1462.0!"
    );
    assert_eq!(
        wb1904.sheets[0].formulas.get(&(0, 2)).map(|s| s.as_str()),
        Some("=SUM(B:B)"),
        "Shared formula SUM(A:A) must shift full-col to SUM(B:B)!"
    );
    assert_eq!(
        wb1904.sheets[0].formulas.get(&(2, 3)).map(|s| s.as_str()),
        Some("=SUM(3:3)"),
        "Shared formula SUM(2:2) must shift full-row to SUM(3:3)!"
    );
    let _ = std::fs::remove_file(&tmp1904);
}

#[test]
fn test_round6_export_visible_rows_excludes_manual_hidden_rows_and_cols() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Gizli");
    wb.sheets[0].ensure_dimensions(4, 3);
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Ad".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("GizliSutun".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 2, CellValue::Text("Sehir".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("Ali".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 1, CellValue::Text("SECRET_COL".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 2, CellValue::Text("Ankara".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(2, 0, CellValue::Text("SECRET_ROW".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(2, 1, CellValue::Text("SECRET_BOTH".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(2, 2, CellValue::Text("Izmir".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(3, 0, CellValue::Text("Veli".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(3, 1, CellValue::Text("SECRET_COL2".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(3, 2, CellValue::Text("Bursa".into()), &mut wb.string_pool);

    // Manually hide row 2 and col 1
    wb.sheets[0].hidden_rows.insert(2);
    wb.sheets[0].hidden_cols.insert(1);

    let tmp_xlsx = std::env::temp_dir().join("anvilgrid_r6_visible_only.xlsx");
    anvilgrid_io::export_visible_rows(&wb, 0, &tmp_xlsx).expect("visible xlsx");
    let f = std::fs::File::open(&tmp_xlsx).unwrap();
    let mut z = zip::ZipArchive::new(f).unwrap();
    let mut sst = String::new();
    std::io::Read::read_to_string(&mut z.by_name("xl/sharedStrings.xml").unwrap(), &mut sst)
        .unwrap();
    assert!(!sst.contains("SECRET_ROW"), "Manual hidden row leaked into sharedStrings!");
    assert!(!sst.contains("SECRET_COL"), "Manual hidden col leaked into sharedStrings!");
    let reopened = read_xlsx(&tmp_xlsx).unwrap();
    assert_eq!(reopened.sheets[0].row_count, 3);
    assert_eq!(reopened.sheets[0].col_count(), 2);
    assert_eq!(
        reopened.sheets[0].get_cell(1, 1, &reopened.string_pool),
        CellValue::Text("Ankara".into())
    );
    let _ = std::fs::remove_file(&tmp_xlsx);

    let tmp_csv = std::env::temp_dir().join("anvilgrid_r6_visible_only.csv");
    anvilgrid_io::export_visible_rows(&wb, 0, &tmp_csv).expect("visible csv");
    let csv_txt = std::fs::read_to_string(&tmp_csv).unwrap();
    assert!(!csv_txt.contains("SECRET_ROW"));
    assert!(!csv_txt.contains("SECRET_COL"));
    assert!(csv_txt.contains("Ali;Ankara"));
    assert!(csv_txt.contains("Veli;Bursa"));
    let _ = std::fs::remove_file(&tmp_csv);
}

#[test]
fn test_round6_csv_strict_turkish_numbers_and_pdf_html_fixes() {
    // 1. Strict Turkish number parsing in CSV
    let tmp_csv = std::env::temp_dir().join("anvilgrid_r6_strict_tr.csv");
    std::fs::write(
        &tmp_csv,
        "ID;Ham;Deger;Not\n1;1.2,3;1.234,56;a\n2;12.05,2026;-12,50;b\n3;1.234,;0,75;c\n",
    )
    .unwrap();
    let wb_csv = anvilgrid_io::csv_io::read_csv(&tmp_csv).expect("CSV okunabilmeli");
    assert_eq!(
        wb_csv.sheets[0].get_cell(1, 1, &wb_csv.string_pool),
        CellValue::Text("1.2,3".into())
    );
    assert_eq!(
        wb_csv.sheets[0].get_cell(2, 1, &wb_csv.string_pool),
        CellValue::Text("12.05,2026".into())
    );
    assert_eq!(
        wb_csv.sheets[0].get_cell(3, 1, &wb_csv.string_pool),
        CellValue::Text("1.234,".into())
    );
    assert_eq!(
        wb_csv.sheets[0].get_cell(1, 2, &wb_csv.string_pool),
        CellValue::Float(1234.56)
    );
    assert_eq!(
        wb_csv.sheets[0].get_cell(2, 2, &wb_csv.string_pool),
        CellValue::Float(-12.50)
    );
    assert_eq!(
        wb_csv.sheets[0].get_cell(3, 2, &wb_csv.string_pool),
        CellValue::Float(0.75)
    );
    let _ = std::fs::remove_file(&tmp_csv);

    // 2. HTML print plan when ALL columns in print area are hidden must stay empty (not vec![0]!)
    let mut wb_hid = Workbook::new_empty();
    wb_hid.sheets[0].ensure_dimensions(3, 2);
    wb_hid.sheets[0].set_cell_raw(0, 0, CellValue::Text("A".into()), &mut wb_hid.string_pool);
    wb_hid.sheets[0].print_area = Some((0, 0, 2, 1));
    wb_hid.sheets[0].hidden_cols.insert(0);
    wb_hid.sheets[0].hidden_cols.insert(1);
    let pages = anvilgrid_io::html_export::build_excel_print_pages(
        &wb_hid,
        0,
        &ExcelPrintOptions::default(),
    );
    assert!(
        pages.iter().all(|p| p.vis_cols.is_empty()),
        "All hidden print-area columns must NOT fall back to vec![0]!"
    );

    // 3. PDF merges + tall row pagination (0 dropped rows!) + ₺ width
    let mut wb_pdf = Workbook::new_empty();
    wb_pdf.sheets[0] = Sheet::new("PdfR6");
    wb_pdf.sheets[0].ensure_dimensions(25, 3);
    wb_pdf.sheets[0].set_cell_raw(0, 0, CellValue::Text("Birleşik Başlık".into()), &mut wb_pdf.string_pool);
    wb_pdf.sheets[0].merged_ranges.push((0, 0, 0, 2));
    for r in 1..25 {
        wb_pdf.sheets[0].set_cell_raw(r, 0, CellValue::Text(format!("Satır {r} ₺")), &mut wb_pdf.string_pool);
        wb_pdf.sheets[0].set_row_height(r, 64.0); // tall custom rows -> forces extra PDF pages
    }
    let tmp_pdf = std::env::temp_dir().join("anvilgrid_r6_merges_pages.pdf");
    let rows_out = export_excel_print_pdf(&wb_pdf, 0, &tmp_pdf, &ExcelPrintOptions::default())
        .expect("PDF yazılabilmeli");
    assert!(
        rows_out >= 25,
        "PDF exporter must NEVER silently drop tall rows (wrote {})!",
        rows_out
    );
    let _ = std::fs::remove_file(&tmp_pdf);
}

#[test]
fn test_v943_audit_xlsx_cell_protection_locked_and_hidden_formula_roundtrip() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("KorumaRT");
    wb.sheets[0].ensure_dimensions(4, 3);
    wb.sheets[0].protected = true;

    let unlocked_sid = wb.style_table.intern(anvilgrid_core::CellStyle {
        locked: false,
        hidden_formula: false,
        ..Default::default()
    });
    let hidden_sid = wb.style_table.intern(anvilgrid_core::CellStyle {
        locked: true,
        hidden_formula: true,
        ..Default::default()
    });
    let both_sid = wb.style_table.intern(anvilgrid_core::CellStyle {
        locked: false,
        hidden_formula: true,
        wrap_text: true,
        ..Default::default()
    });

    wb.sheets[0].set_cell_raw(0, 0, CellValue::Int(100), &mut wb.string_pool);
    wb.sheets[0].set_style_id(0, 0, unlocked_sid);
    wb.sheets[0].formulas.insert((1, 0), "=A1*2".into());
    wb.sheets[0].set_cell_raw(1, 0, CellValue::Int(200), &mut wb.string_pool);
    wb.sheets[0].set_style_id(1, 0, hidden_sid);
    wb.sheets[0].set_cell_raw(2, 0, CellValue::Text("Açık+Gizli".into()), &mut wb.string_pool);
    wb.sheets[0].set_style_id(2, 0, both_sid);

    let tmp = std::env::temp_dir().join("anvilgrid_v943_cell_protection_rt.xlsx");
    anvilgrid_io::save_workbook(&wb, &tmp).expect("XLSX yazılabilmeli");
    let loaded = anvilgrid_io::open_workbook(&tmp).expect("XLSX okunabilmeli");
    let _ = std::fs::remove_file(&tmp);

    assert!(loaded.sheets[0].protected);
    let st0 = loaded.style_table.get(loaded.sheets[0].get_style_id(0, 0));
    assert!(!st0.locked, "A1 unlocked flag must survive XLSX roundtrip!");
    assert!(!st0.hidden_formula);

    let st1 = loaded.style_table.get(loaded.sheets[0].get_style_id(1, 0));
    assert!(st1.locked);
    assert!(st1.hidden_formula, "A2 hidden_formula flag must survive XLSX roundtrip!");

    let st2 = loaded.style_table.get(loaded.sheets[0].get_style_id(2, 0));
    assert!(!st2.locked, "A3 unlocked flag must survive XLSX roundtrip!");
    assert!(st2.hidden_formula, "A3 hidden_formula flag must survive XLSX roundtrip!");
    assert!(st2.wrap_text);

    assert!(!loaded.is_cell_locked(0, 0, 0));
    assert!(loaded.is_cell_locked(0, 1, 0));
}

#[test]
fn test_v952_round10_turkish_number_parsing_formula_xlsx_and_pdf_header_footer() {
    // 1. Türkçe ve uluslararası binlik + ondalık sayı ve Türkçe mantıksal giriş ayrıştırması
    assert_eq!(CellValue::parse_user_input("1.234,56"), CellValue::Float(1234.56));
    assert_eq!(CellValue::parse_user_input("-12.345.678,90"), CellValue::Float(-12345678.90));
    assert_eq!(CellValue::parse_user_input("1,234.56"), CellValue::Float(1234.56));
    assert_eq!(CellValue::parse_user_input("1.234.567"), CellValue::Int(1234567));
    assert_eq!(CellValue::parse_user_input("1,234,567"), CellValue::Int(1234567));
    assert_eq!(CellValue::parse_user_input("123,45"), CellValue::Float(123.45));
    assert_eq!(CellValue::parse_user_input("1.234"), CellValue::Float(1.234));
    assert_eq!(CellValue::parse_user_input("doğru"), CellValue::Bool(true));
    assert_eq!(CellValue::parse_user_input("Yanlış"), CellValue::Bool(false));
    // Tarih, IP, sürüm ve baştan sıfırlı kodlar asla sayıya çevrilmemeli
    assert_eq!(CellValue::parse_user_input("12.05.2026"), CellValue::Text("12.05.2026".into()));
    assert_eq!(CellValue::parse_user_input("192.168.1.1"), CellValue::Text("192.168.1.1".into()));
    assert_eq!(CellValue::parse_user_input("01.234,56"), CellValue::Text("01.234,56".into()));
    assert_eq!(CellValue::parse_user_input("0.100.200"), CellValue::Text("0.100.200".into()));
    assert_eq!(CellValue::parse_user_input("0.123,45"), CellValue::Text("0.123,45".into()));
    assert_eq!(CellValue::parse_user_input("0.000.000"), CellValue::Text("0.000.000".into()));

    // 2. Uzun üstbilgi/altbilgi + dar negatif sayı + çoklu sayfa Native PDF kırpma & çakışmasızlık testi
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Finans Özeti");
    wb.sheets[0].ensure_dimensions(60, 4);
    wb.sheets[0].col_widths.insert(1, 44.0);
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Kalem".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Tutar".into()), &mut wb.string_pool);
    for r in 1..60 {
        wb.sheets[0].set_cell_raw(r, 0, CellValue::Text(format!("Satır ŞĞİ {}", r)), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 1, CellValue::Float(-12345.6789 - r as f64), &mut wb.string_pool);
    }
    let pdf_path = std::env::temp_dir().join("anvilgrid_v952_pdf_hdr_ftr.pdf");
    let opts = anvilgrid_io::html_export::ExcelPrintOptions {
        header_text: "2026 Yılı Kapsamlı Finansal Denetim ve Yönetim Kurulu Ayrıntılı Karşılaştırma Raporu — Çok Uzun Üstbilgi Başlığı".into(),
        footer_text: "Gizli Kurumsal İç Rapor — İstanbul Bölge Müdürlüğü Mali İşler Daire Başkanlığı Tarafından Hazırlanmıştır".into(),
        print_gridlines: true,
        print_headers: true,
        repeat_header_row: true,
        ..Default::default()
    };
    let rows_out = anvilgrid_io::pdf_export::export_excel_print_pdf(&wb, 0, &pdf_path, &opts)
        .expect("PDF dışa aktarım başarılı olmalı");
    assert!(rows_out >= 60);
    let pdf_bytes = std::fs::read(&pdf_path).expect("PDF okunabilmeli");
    let _ = std::fs::remove_file(&pdf_path);
    assert!(pdf_bytes.starts_with(b"%PDF-1.4"));
    let pdf_latin = String::from_utf8_lossy(&pdf_bytes);
    assert!(pdf_latin.contains("re W n"), "PDF üstbilgi/altbilgi/hücre kırpma dikdörtgeni içermeli");
    assert!(pdf_latin.contains("Sayfa 1 / "), "Sayfa numarası yazılmalı");
    assert!(!pdf_latin.contains("(12346)"), "Dar negatif sayıda eksi işareti asla düşmemeli!");

    // 3. 3D formül + XLOOKUP/VLOOKUP/INDEX/MATCH/SUMIFS/COUNTIFS/SUBTOTAL/IFERROR XLSX gidiş-dönüşü
    let mut wb_f = Workbook::new_empty();
    wb_f.sheets[0] = Sheet::new("Ocak");
    wb_f.add_sheet(Some("Şubat".into()));
    wb_f.add_sheet(Some("Mart".into()));
    for s in 0..3 {
        wb_f.sheets[s].ensure_dimensions(5, 4);
        wb_f.sheets[s].set_cell_raw(0, 0, CellValue::Int((s as i64 + 1) * 10), &mut wb_f.string_pool);
    }
    wb_f.sheets[0].formulas.insert((1, 0), "=SUM(Ocak:Mart!A1)".into());
    wb_f.sheets[0].formulas.insert((2, 0), "=XLOOKUP(\"Elma\",B1:B3,C1:C3,\"Yok\")".into());
    wb_f.sheets[0].formulas.insert((3, 0), "=IFERROR(VLOOKUP(\"A\",B1:C3,2,FALSE),0)".into());
    let xlsx_path = std::env::temp_dir().join("anvilgrid_v952_formulas_rt.xlsx");
    anvilgrid_io::save_workbook(&wb_f, &xlsx_path).expect("Formüllü XLSX yazılmalı");
    let loaded = anvilgrid_io::open_workbook(&xlsx_path).expect("Formüllü XLSX okunmalı");
    let _ = std::fs::remove_file(&xlsx_path);
    assert_eq!(loaded.sheets[0].formulas.get(&(1, 0)).map(String::as_str), Some("=SUM(Ocak:Mart!A1)"));
    assert_eq!(loaded.sheets[0].formulas.get(&(2, 0)).map(String::as_str), Some("=XLOOKUP(\"Elma\",B1:B3,C1:C3,\"Yok\")"));
    assert_eq!(loaded.sheets[0].formulas.get(&(3, 0)).map(String::as_str), Some("=IFERROR(VLOOKUP(\"A\",B1:C3,2,FALSE),0)"));
}
