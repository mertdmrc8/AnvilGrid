use std::io::{Read, Write};
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

use anvilgrid_core::{CellValue, NumberFormat, Sheet, TableSpec, Workbook};
use anvilgrid_io::{atomic_write_bytes, make_sibling_temp_path, open_workbook, save_workbook};

fn write_zip_entries(path: &std::path::Path, entries: &[(&str, &[u8])]) {
    let f = std::fs::File::create(path).unwrap();
    let mut zip = ZipWriter::new(f);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for &(name, data) in entries {
        zip.start_file(name, opts).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn test_wave2_p0_xlsx_image_zip_bomb_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let bomb_path = dir.path().join("image_bomb.xlsx");

    let wb_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"
          xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="Sayfa1" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#;
    let wb_rels = br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#;
    let sheet_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData>
</worksheet>"#;
    let sheet_rels = br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rIdD1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/>
</Relationships>"#;
    let draw_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"></xdr:wsDr>"#;
    let draw_rels = br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rIdI1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/image1.png"/>
</Relationships>"#;

    // 18 MiB sıfır verisi deflate ile ~18 KB sıkışır; 16 MiB görsel sınırında reddedilmeli!
    let huge_png = vec![0u8; 18 * 1024 * 1024];
    write_zip_entries(
        &bomb_path,
        &[
            ("xl/workbook.xml", wb_xml),
            ("xl/_rels/workbook.xml.rels", wb_rels),
            ("xl/worksheets/sheet1.xml", sheet_xml),
            ("xl/worksheets/_rels/sheet1.xml.rels", sheet_rels),
            ("xl/drawings/drawing1.xml", draw_xml),
            ("xl/drawings/_rels/drawing1.xml.rels", draw_rels),
            ("xl/media/image1.png", &huge_png),
        ],
    );

    let res = open_workbook(&bomb_path);
    assert!(res.is_err(), "18 MiB sıkıştırılmış görsel bombası reddedilmeli!");
}

#[test]
fn test_wave2_p0_xlsx_sheet_count_cap_and_xml_entry_cap_rejected() {
    let dir = tempfile::tempdir().unwrap();

    // 1. >256 sayfalık workbook.xml reddedilmeli
    let many_sheets_path = dir.path().join("many_sheets.xlsx");
    let mut wb_xml = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets>"#,
    );
    for i in 1..=260 {
        wb_xml.push_str(&format!(
            r#"<sheet name="S{i}" sheetId="{i}" r:id="rId{i}"/>"#
        ));
    }
    wb_xml.push_str("</sheets></workbook>");
    write_zip_entries(&many_sheets_path, &[("xl/workbook.xml", wb_xml.as_bytes())]);
    assert!(
        open_workbook(&many_sheets_path).is_err(),
        ">256 sayfalık çalışma kitabı reddedilmeli"
    );

    // 2. >128 MiB XML girdisi deflate ile küçük kalsa bile BudgetedReader ile reddedilmeli
    let xml_bomb_path = dir.path().join("xml_bomb.xlsx");
    {
        let f = std::fs::File::create(&xml_bomb_path).unwrap();
        let mut zip = ZipWriter::new(f);
        let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("xl/workbook.xml", opts).unwrap();
        zip.write_all(
            br#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="S1" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
        )
        .unwrap();
        zip.start_file("xl/_rels/workbook.xml.rels", opts).unwrap();
        zip.write_all(
            br#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
        )
        .unwrap();
        zip.start_file("xl/worksheets/sheet1.xml", opts).unwrap();
        zip.write_all(
            br#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>"#,
        )
        .unwrap();
        let spaces = vec![b' '; 1024 * 1024];
        for _ in 0..130 {
            zip.write_all(&spaces).unwrap();
        }
        zip.write_all(b"</sheetData></worksheet>").unwrap();
        zip.finish().unwrap();
    }
    assert!(
        open_workbook(&xml_bomb_path).is_err(),
        "130 MiB sıkıştırılmış XML girdisi reddedilmeli"
    );
}

#[test]
fn test_wave2_p1_malformed_xlsx_guards() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("malformed.xlsx");

    let wb_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"
          xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="Bozuk" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#;
    let wb_rels = br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#;
    let styles_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <cellXfs count="2">
    <xf numFmtId="0" fontId="0" fillId="0" borderId="0"/>
    <xf numFmtId="14" fontId="0" fillId="0" borderId="0"/>
  </cellXfs>
</styleSheet>"#;
    let sheet_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetViews><sheetView workbookViewId="0"><pane ySplit="1e30" xSplit="99999"/></sheetView></sheetViews>
  <cols><col min="1" max="1" width="NaN"/><col min="2" max="2" width="inf"/></cols>
  <sheetData>
    <row r="1" ht="NaN">
      <c r="A1"><v>NaN</v></c>
      <c r="B1"><v>inf</v></c>
      <c r="C1" s="1"><v>1e12</v></c>
      <c r="D1" t="d"><v>99999999-01-01</v></c>
      <c r="E1"><v>42</v></c>
    </row>
    <row r="18446744073709551615" ht="NaN"/>
  </sheetData>
</worksheet>"#;

    write_zip_entries(
        &path,
        &[
            ("xl/workbook.xml", wb_xml),
            ("xl/_rels/workbook.xml.rels", wb_rels),
            ("xl/styles.xml", styles_xml),
            ("xl/worksheets/sheet1.xml", sheet_xml),
        ],
    );

    let wb = open_workbook(&path).expect("Bozuk ama zararsız xlsx güvenle açılmalı");
    let sh = &wb.sheets[0];
    assert_eq!(sh.freeze_rows, 200);
    assert_eq!(sh.freeze_cols, 50);
    assert!(sh.col_width(0).is_finite());
    assert!(sh.col_width(1).is_finite());
    assert_eq!(sh.get_cell(0, 0, &wb.string_pool), CellValue::Empty);
    assert_eq!(sh.get_cell(0, 1, &wb.string_pool), CellValue::Empty);
    assert_eq!(sh.get_cell(0, 4, &wb.string_pool), CellValue::Int(42));
    // Tarih serisi 1e12 paniklemeden biçimlenmeli!
    let mut formatted = String::new();
    sh.format_cell_into(0, 2, &wb.string_pool, &wb.style_table, &mut formatted);
    assert!(!formatted.is_empty());
    // Format date doğrudan çağrı
    let mut out = String::new();
    anvilgrid_core::format_excel_date(1e12, Some(&NumberFormat::DateTr), &mut out);
    assert!(!out.is_empty());
}

#[test]
fn test_wave2_p1_xlsx_writer_deduplicates_table_names() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("S1");
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Baslik".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 0, CellValue::Int(10), &mut wb.string_pool);
    wb.sheets[0].tables.push(TableSpec {
        name: "Tablo1".into(),
        r0: 0,
        c0: 0,
        r1: 1,
        c1: 0,
        style_name: "TableStyleMedium2".into(),
        has_filter: true,
    });
    let mut s2 = Sheet::new("S2");
    s2.set_cell_raw(0, 0, CellValue::Text("Baslik".into()), &mut wb.string_pool);
    s2.set_cell_raw(1, 0, CellValue::Int(20), &mut wb.string_pool);
    // Aynı tablo adı bilerek konuldu — writer tekilleştirmeli!
    s2.tables.push(TableSpec {
        name: "Tablo1".into(),
        r0: 0,
        c0: 0,
        r1: 1,
        c1: 0,
        style_name: "TableStyleMedium2".into(),
        has_filter: true,
    });
    wb.sheets.push(s2);

    let dir = tempfile::tempdir().unwrap();
    let out_path = dir.path().join("dedup_tables.xlsx");
    save_workbook(&wb, &out_path).unwrap();

    let f = std::fs::File::open(&out_path).unwrap();
    let mut archive = zip::ZipArchive::new(f).unwrap();
    let mut t1 = String::new();
    let mut t2 = String::new();
    archive.by_name("xl/tables/table1.xml").unwrap().read_to_string(&mut t1).unwrap();
    archive.by_name("xl/tables/table2.xml").unwrap().read_to_string(&mut t2).unwrap();
    assert!(t1.contains("name=\"Tablo1\""));
    assert!(!t2.contains("name=\"Tablo1\""));
    assert!(t2.contains("name=\"Tablo1_2\""));
}

#[test]
fn test_wave2_p1_atomic_replace_short_temp_and_long_path() {
    let dir = tempfile::tempdir().unwrap();
    let normal = dir.path().join("rapor.xlsx");
    let tmp = make_sibling_temp_path(&normal);
    let fname = tmp.file_name().unwrap().to_string_lossy();
    assert!(
        fname.starts_with(".ag") && fname.ends_with(".tmp") && fname.len() < 32,
        "Geçici dosya adı kısa olmalı: {fname}"
    );

    // 245+ karakterlik derin klasör yolunda atomik yazma çalışmalı!
    let mut deep = dir.path().to_path_buf();
    for i in 0..8 {
        deep.push(format!("uzun_klasor_adi_segment_{i:02}_abcdefghij"));
    }
    let long_dir = anvilgrid_io::to_win32_long_path_if_needed(&deep);
    std::fs::create_dir_all(&long_dir).unwrap();
    let long_file = deep.join("hedef_dosya_adi.bin");
    assert!(
        long_file.to_string_lossy().len() >= 240,
        "Test yolu >=240 karakter olmalı: {}",
        long_file.to_string_lossy().len()
    );
    atomic_write_bytes(&long_file, b"AnvilGrid-LongPath-OK").unwrap();
    let long_file_read = anvilgrid_io::to_win32_long_path_if_needed(&long_file);
    let got = std::fs::read(&long_file_read).unwrap();
    assert_eq!(got, b"AnvilGrid-LongPath-OK");
}

#[cfg(windows)]
#[test]
fn test_wave2_p1_atomic_replace_locked_file_retry_and_clear_error() {
    use std::os::windows::fs::OpenOptionsExt;

    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("kilitli.xlsx");
    std::fs::write(&target, b"ORIGINAL_DATA").unwrap();

    // Dosyayı paylaşım dışı (share_mode = 0) açarak Excel/AV kilidini simüle et
    let _lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&target)
        .unwrap();

    let t0 = std::time::Instant::now();
    let err = atomic_write_bytes(&target, b"NEW_DATA")
        .expect_err("Kilitli dosya üzerine yazma hata dönmeli");
    // 3 yeniden deneme beklemesi (25 + 50 + 75 = 150ms) uygulanmış olmalı
    assert!(
        t0.elapsed().as_millis() >= 100,
        "Paylaşım ihlali yeniden denemesi beklenenden erken bitti: {:?}",
        t0.elapsed()
    );
    let msg = err.to_string();
    assert!(
        msg.contains("kilitli") || msg.contains("engellendi"),
        "Anlaşılır Türkçe kilit hatası bekleniyordu, gelen: {msg}"
    );
    drop(_lock);
    // Orijinal dosya kesinlikle bozulmamış olmalı!
    assert_eq!(std::fs::read(&target).unwrap(), b"ORIGINAL_DATA");
}
