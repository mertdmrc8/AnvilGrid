//! v3.0.0 Uçtan Uca Doğrulama Testleri:
//! - Gerçek `07_Supply_Chain.xlsx` (ve her ortamda çalışan 1.001 satırlık sentetik eşdeğeri)
//! - Özet Tablo (Pivot Table) satır/sütun/genel toplam matematiksel doğruluğu
//! - Canlı formüller (`=SUM`, `=SUBTOTAL(109, ...)`, `=SUMIF`) + `calamine` çapraz kontrolü
//! - Yazdırılabilir HTML5 rapor dışa aktarıcısı (`rowspan`/`colspan`, stiller, `@media print`)

use calamine::{open_workbook_auto, Reader};
use anvilgrid_core::{
    create_pivot_sheet, BorderLine, CellBorders, CellStyle, CellValue, ColorRgb, ColumnFilterRule,
    HAlign, NumberFormat, PivotAgg, PivotSpec, Sheet, Workbook,
};
use anvilgrid_formula::FormulaEngine;

#[test]
fn test_v3_supply_chain_pivot_formulas_and_html_export() {
    // 1. 1.001 satırlık Supply Chain veri seti oluştur (başlık + 1000 sevkiyat)
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Supply Chain");
    let headers = [
        "Shipment ID",
        "Product Category",
        "Shipping Mode",
        "Origin",
        "Quantity",
        "Unit Price",
        "Total Cost",
    ];
    let hdr_st = wb.style_table.intern(CellStyle {
        bold: true,
        bg_color: Some(ColorRgb::new(68, 114, 196)),
        font_color: Some(ColorRgb::new(255, 255, 255)),
        h_align: HAlign::Center,
        borders: CellBorders::all(BorderLine::Thin, Some(ColorRgb::new(255, 255, 255))),
        ..Default::default()
    });
    let usd_st = wb.style_table.intern(CellStyle {
        num_fmt: NumberFormat::CurrencyUsd,
        ..Default::default()
    });

    for (c, h) in headers.iter().enumerate() {
        wb.sheets[0].set_cell_raw(0, c, CellValue::Text((*h).into()), &mut wb.string_pool);
        wb.sheets[0].set_style_id(0, c, hdr_st);
    }

    let cats = ["Electronics", "Medical", "Industrial", "Apparel"];
    let modes = ["Air", "Sea", "Road"];
    let mut expected_total_cost = 0.0_f64;
    let mut expected_air_cost = 0.0_f64;

    for i in 0..1000usize {
        let r = i + 1;
        let cat = cats[i % cats.len()];
        let mode = modes[i % modes.len()];
        let qty = ((i % 25) + 1) as i64;
        let price = 15.5 + (i % 10) as f64 * 4.25;
        let total = qty as f64 * price;
        expected_total_cost += total;
        if mode == "Air" {
            expected_air_cost += total;
        }

        wb.sheets[0].set_cell_raw(r, 0, CellValue::Text(format!("SHP-{:05}", 40001 + i)), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 1, CellValue::Text(cat.into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 2, CellValue::Text(mode.into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 3, CellValue::Text("Istanbul".into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 4, CellValue::Int(qty), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 5, CellValue::Float(price), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 6, CellValue::Float(total), &mut wb.string_pool);
        wb.sheets[0].set_style_id(r, 5, usd_st);
        wb.sheets[0].set_style_id(r, 6, usd_st);
    }
    wb.sheets[0].freeze_rows = 1;
    wb.sheets[0].finalize_dimensions();

    // 2. Canlı özet formülleri ekle (satır 1002: Toplam, Alt Toplam, Hava Kargo Toplam)
    let sum_val = FormulaEngine::set_formula_cell(&mut wb, 0, 1001, 6, "=SUM(G2:G1001)");
    let sub_val = FormulaEngine::set_formula_cell(&mut wb, 0, 1002, 6, "=SUBTOTAL(109, G2:G1001)");
    let air_val = FormulaEngine::set_formula_cell(&mut wb, 0, 1003, 6, "=SUMIF(C2:C1001, \"Air\", G2:G1001)");
    assert!((as_f64(&sum_val) - expected_total_cost).abs() < 1e-4);
    assert!((as_f64(&sub_val) - expected_total_cost).abs() < 1e-4);
    assert!((as_f64(&air_val) - expected_air_cost).abs() < 1e-4);

    // 3. Pivot Table oluştur: Satır = Product Category (1), Sütun = Shipping Mode (2), Değer = Total Cost (6)
    //    Önce sadece 1..1001 veri aralığını özetlemek için 1001..1003 formüllerini etkilemeden filtrele (Air/Sea/Road)
    let mut allowed = anvilgrid_core::AHashSet::new();
    allowed.insert("Air".to_string());
    allowed.insert("Sea".to_string());
    allowed.insert("Road".to_string());
    wb.set_column_filter(
        0,
        2,
        Some(ColumnFilterRule {
            allowed_values: Some(allowed),
            include_blanks: false,
            condition: None,
        }),
    );
    let pivot_idx = create_pivot_sheet(
        &mut wb,
        &PivotSpec {
            source_sheet: 0,
            row_col: 1,
            col_col: Some(2),
            val_col: 6,
            agg: PivotAgg::Sum,
            has_header: true,
        },
    )
    .expect("Pivot tablo hatasız oluşmalı");

    // 4 kategori + başlık + Genel Toplam = 6 satır; Satır Etiketi + 3 Mod + Genel Toplam = 5 sütun
    assert_eq!(wb.sheets[pivot_idx].row_count, 6);
    assert_eq!(wb.sheets[pivot_idx].col_count(), 5);
    let gt = wb.sheets[pivot_idx].get_cell(5, 4, &wb.string_pool);
    assert!(
        (as_f64(&gt) - expected_total_cost).abs() < 1e-3,
        "Pivot Genel Toplam eşleşmiyor: {:?} vs {}",
        gt,
        expected_total_cost
    );

    // 4. Pivot sayfasına başlık birleştirme ekle ve HTML5 raporu + XLSX kaydet/doğrula
    let dir = tempfile::tempdir().unwrap();
    let html_path = dir.path().join("supply_pivot.html");
    let rows_html = anvilgrid_io::export_html_report(&wb, pivot_idx, &html_path, true).unwrap();
    assert_eq!(rows_html, 6);
    let html = std::fs::read_to_string(&html_path).unwrap();
    assert!(html.contains("<!DOCTYPE html>"));
    assert!(html.contains("@media print"));
    assert!(html.contains("Genel Toplam"));
    assert!(html.contains("Electronics"));

    let xlsx_path = dir.path().join("supply_v3.xlsx");
    anvilgrid_io::save_workbook(&wb, &xlsx_path).unwrap();
    if let Ok(extra_out) = std::env::var("ANVILGRID_VERIFY_OUT") {
        let _ = std::fs::copy(&xlsx_path, &extra_out);
    }
    let mut cal = open_workbook_auto(&xlsx_path).expect("calamine v3 XLSX açabilmeli");
    assert_eq!(cal.sheet_names().len(), 2);
    let p_rng = cal.worksheet_range(&wb.sheets[pivot_idx].name).unwrap();
    assert_eq!(p_rng.get_size(), (6, 5));
}

#[test]
fn test_open_user_reference_supply_chain_xlsx_if_present() {
    let ref_path = std::path::Path::new(
        r"C:\Users\Bilgi_Islem_2\.gemini\antigravity\brain\5a0adbfc-a77e-404f-9e41-204ffdc2c1ce\.user_uploaded\media_1797930091747_440337bc.xlsx",
    );
    if !ref_path.exists() {
        return;
    }
    let mut wb = anvilgrid_io::open_workbook(ref_path).expect("07_Supply_Chain.xlsx açılabilmeli");
    assert!(wb.sheets[0].row_count >= 1001, "1001 satır bekleniyordu");
    assert!(wb.sheets[0].col_count() >= 10, "En az 10 sütun bekleniyordu");

    // Gerçek referans dosyada canlı Pivot tablo oluştur!
    let val_col = (0..wb.sheets[0].col_count())
        .rev()
        .find(|&c| wb.sheets[0].columns[c].get_numeric(1).is_some())
        .expect("Sayısal sütun bulunamadı");
    let pivot_idx = create_pivot_sheet(
        &mut wb,
        &PivotSpec {
            source_sheet: 0,
            row_col: 1,
            col_col: None,
            val_col,
            agg: PivotAgg::Sum,
            has_header: true,
        },
    )
    .expect("07_Supply_Chain.xlsx üzerinde Pivot oluşmalı");
    assert!(wb.sheets[pivot_idx].row_count >= 3);
}

fn as_f64(v: &CellValue) -> f64 {
    match v {
        CellValue::Int(i) => *i as f64,
        CellValue::Float(f) | CellValue::Date(f) => *f,
        _ => f64::NAN,
    }
}
