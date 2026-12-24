use std::fs::File;
use std::io::BufReader;

use anvilgrid_core::{
    format_as_table, CellValue, ChartKind, ChartSpec, EmbeddedImage, TablePreset, Workbook,
};
use anvilgrid_io::{open_workbook, save_workbook};
use zip::ZipArchive;

/// Minimal geçerli 1x1 şeffaf PNG dosyası (67 bayt).
const TINY_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

#[test]
fn test_v7_ooxml_charts_tables_images_and_sheet_protection_roundtrip() {
    let mut wb = Workbook::new_empty();
    let s = &mut wb.sheets[0];
    s.name = "Satislar".to_string();
    s.set_cell_raw(0, 0, CellValue::Text("Kategori".into()), &mut wb.string_pool);
    s.set_cell_raw(0, 1, CellValue::Text("Ciro".into()), &mut wb.string_pool);
    s.set_cell_raw(1, 0, CellValue::Text("Elektronik".into()), &mut wb.string_pool);
    s.set_cell_raw(1, 1, CellValue::Int(12500), &mut wb.string_pool);
    s.set_cell_raw(2, 0, CellValue::Text("Tekstil".into()), &mut wb.string_pool);
    s.set_cell_raw(2, 1, CellValue::Int(8400), &mut wb.string_pool);
    s.set_cell_raw(3, 0, CellValue::Text("Makine".into()), &mut wb.string_pool);
    s.set_cell_raw(3, 1, CellValue::Int(19200), &mut wb.string_pool);
    s.finalize_dimensions();

    // 1. Gerçek Excel Tablosu (`xl/tables/table1.xml`)
    format_as_table(&mut wb, 0, 0, 3, 0, 1, TablePreset::OfficeBlue, true);
    assert_eq!(wb.sheets[0].tables.len(), 1);

    // 2. Gerçek MS Excel Gömülü Grafiği (`xl/charts/chart1.xml` + `xl/drawings/drawing1.xml`)
    wb.sheets[0].charts.push(ChartSpec {
        title: "Kategori Bazli Ciro".to_string(),
        kind: ChartKind::Bar,
        label_col: 0,
        value_col: 1,
        r0: 1,
        r1: 3,
        linked_pivot: false,
    });

    // 3. Gömülü PNG Görseli (`xl/media/image1.png`)
    wb.sheets[0].images.push(EmbeddedImage {
        name: "logo.png".to_string(),
        ext: "png".to_string(),
        anchor_row: 5,
        anchor_col: 0,
        width_px: 120,
        height_px: 80,
        bytes: TINY_PNG.to_vec(),
    });

    // 4. Sayfa Koruması (`<sheetProtection sheet="1"/>`)
    wb.sheets[0].protected = true;

    let tmp_path = std::env::var_os("ANVILGRID_V7_OUT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("anvilgrid_v7_ooxml_test.xlsx"));
    save_workbook(&wb, &tmp_path).expect("v7 xlsx yazilamadi");

    // ZIP içi OOXML parçalarını doğrula
    {
        let f = File::open(&tmp_path).unwrap();
        let mut arc = ZipArchive::new(BufReader::new(f)).unwrap();
        assert!(arc.by_name("xl/tables/table1.xml").is_ok(), "table1.xml eksik!");
        assert!(arc.by_name("xl/charts/chart1.xml").is_ok(), "chart1.xml eksik!");
        assert!(arc.by_name("xl/drawings/drawing1.xml").is_ok(), "drawing1.xml eksik!");
        assert!(arc.by_name("xl/media/image1.png").is_ok(), "image1.png eksik!");
    }

    // Geri okuma (round-trip) doğrulaması
    let loaded = open_workbook(&tmp_path).expect("v7 xlsx geri okunamadi");
    assert!(loaded.sheets[0].protected, "Sayfa koruması geri okunamadi!");
    assert_eq!(loaded.sheets[0].tables.len(), 1, "Excel tablosu geri okunamadi!");
    assert_eq!(loaded.sheets[0].images.len(), 1, "Gömülü görsel geri okunamadi!");
    assert_eq!(loaded.sheets[0].images[0].bytes, TINY_PNG);

    if std::env::var_os("ANVILGRID_V7_OUT").is_none() {
        let _ = std::fs::remove_file(&tmp_path);
    }
}
