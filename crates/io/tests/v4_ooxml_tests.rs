//! v4.0.0 Tam OOXML Uyumluluk & Round-Trip Testleri:
//! - `<numFmts>` (₺, $, €, tarih, binlik ayırıcı)
//! - `<definedNames>` (`KDV_ORANI`, `SATISLAR`)
//! - Satır yüksekliği (`ht`), gizli satır & sütun (`hidden="1"`)
//! - `<conditionalFormatting>` + `<dxfs>` (GreaterThan, DataBar, ColorScale3, Duplicates)
//! - `<dataValidations>` (Liste ve Sayı Aralığı)

use anvilgrid_core::{
    CellStyle, CellValue, ColorRgb, CondFormatKind, CondFormatRule, DataValidation, NumberFormat,
    Sheet, ValidationKind, Workbook,
};
use anvilgrid_formula::FormulaEngine;

#[test]
fn test_v4_full_ooxml_roundtrip_numfmts_names_hide_cf_and_dv() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Finans");

    let st_try = wb.style_table.intern(CellStyle {
        num_fmt: NumberFormat::CurrencyTry,
        ..Default::default()
    });
    let st_usd = wb.style_table.intern(CellStyle {
        num_fmt: NumberFormat::CurrencyUsd,
        ..Default::default()
    });
    let st_eur = wb.style_table.intern(CellStyle {
        num_fmt: NumberFormat::Custom("#,##0.00\" €\"".to_string()),
        ..Default::default()
    });

    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Ürün".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Fiyat (TL)".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 2, CellValue::Text("USD".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 3, CellValue::Text("EUR".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 4, CellValue::Text("Durum".into()), &mut wb.string_pool);

    for (i, (name, tl, usd, eur, status)) in [
        ("Sunucu", 12500.5, 420.25, 385.0, "Onaylı"),
        ("Yazılım", 8750.0, 290.0, 260.5, "Bekliyor"),
        ("Lisans", 4200.0, 140.0, 125.0, "Onaylı"),
    ]
    .iter()
    .enumerate()
    {
        let r = i + 1;
        wb.sheets[0].set_cell_raw(r, 0, CellValue::Text((*name).into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 1, CellValue::Float(*tl), &mut wb.string_pool);
        wb.sheets[0].set_style_id(r, 1, st_try);
        wb.sheets[0].set_cell_raw(r, 2, CellValue::Float(*usd), &mut wb.string_pool);
        wb.sheets[0].set_style_id(r, 2, st_usd);
        wb.sheets[0].set_cell_raw(r, 3, CellValue::Float(*eur), &mut wb.string_pool);
        wb.sheets[0].set_style_id(r, 3, st_eur);
        wb.sheets[0].set_cell_raw(r, 4, CellValue::Text((*status).into()), &mut wb.string_pool);
    }

    // Binlik ayırıcılı format çıktısını doğrula!
    let mut fmt_buf = String::new();
    wb.sheets[0].format_cell_into(1, 1, &wb.string_pool, &wb.style_table, &mut fmt_buf);
    assert_eq!(fmt_buf, "12.500,50 ₺");
    wb.sheets[0].format_cell_into(1, 2, &wb.string_pool, &wb.style_table, &mut fmt_buf);
    assert_eq!(fmt_buf, "$420.25");
    wb.sheets[0].format_cell_into(1, 3, &wb.string_pool, &wb.style_table, &mut fmt_buf);
    assert_eq!(fmt_buf, "385.00 €");

    // Tanımlı Ad + canlı formül
    wb.set_defined_name("KDV_ORANI", "0.20");
    wb.set_defined_name("TL_TOPLAM_ARALIK", "Finans!$B$2:$B$4");
    FormulaEngine::set_formula_cell(&mut wb, 0, 4, 1, "=SUM(TL_TOPLAM_ARALIK)*(1+KDV_ORANI)");
    wb.sheets[0].set_style_id(4, 1, st_try);

    // Satır yüksekliği, gizli satır & gizli sütun
    wb.sheets[0].set_row_height(0, 34.0);
    wb.sheets[0].hidden_rows.insert(3);
    wb.sheets[0].hidden_cols.insert(3);
    wb.sheets[0].freeze_rows = 1;

    // Koşullu Biçimlendirme kuralları (GreaterThan + DataBar + Duplicates)
    wb.sheets[0].cond_formats.push(CondFormatRule {
        r0: 1,
        c0: 1,
        r1: 3,
        c1: 1,
        kind: CondFormatKind::GreaterThan(9000.0),
        fill_color: Some(ColorRgb::new(198, 239, 206)),
        text_color: Some(ColorRgb::new(0, 97, 0)),
    });
    wb.sheets[0].cond_formats.push(CondFormatRule {
        r0: 1,
        c0: 2,
        r1: 3,
        c1: 2,
        kind: CondFormatKind::DataBar {
            color: ColorRgb::new(68, 114, 196),
        },
        fill_color: None,
        text_color: None,
    });
    wb.sheets[0].cond_formats.push(CondFormatRule {
        r0: 1,
        c0: 4,
        r1: 3,
        c1: 4,
        kind: CondFormatKind::Duplicates,
        fill_color: Some(ColorRgb::new(255, 235, 156)),
        text_color: Some(ColorRgb::new(156, 101, 0)),
    });

    // Veri Doğrulama (Liste + Sayı Aralığı)
    wb.sheets[0].validations.push(DataValidation {
        r0: 1,
        c0: 4,
        r1: 10,
        c1: 4,
        kind: ValidationKind::List(vec!["Onaylı".into(), "Bekliyor".into(), "Reddedildi".into()]),
    });
    wb.sheets[0].validations.push(DataValidation {
        r0: 1,
        c0: 1,
        r1: 10,
        c1: 1,
        kind: ValidationKind::NumberRange {
            min: 0.0,
            max: 1_000_000.0,
        },
    });
    wb.sheets[0].finalize_dimensions();

    // Kaydet ve geri oku!
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v4_ooxml_full.xlsx");
    anvilgrid_io::save_workbook(&wb, &path).unwrap();
    if let Ok(extra) = std::env::var("ANVILGRID_V4_VERIFY_OUT") {
        let _ = std::fs::copy(&path, &extra);
    }

    let re = anvilgrid_io::open_workbook(&path).unwrap();
    assert_eq!(re.defined_names.get("KDV_ORANI").map(|s| s.as_str()), Some("0.20"));
    assert_eq!(
        re.defined_names.get("TL_TOPLAM_ARALIK").map(|s| s.as_str()),
        Some("Finans!$B$2:$B$4")
    );
    assert!((re.sheets[0].row_height(0) - 34.0).abs() < 1.5);
    assert!(re.sheets[0].hidden_rows.contains(&3));
    assert!(re.sheets[0].hidden_cols.contains(&3));
    assert_eq!(re.sheets[0].cond_formats.len(), 3);
    assert_eq!(re.sheets[0].validations.len(), 2);
    assert_eq!(
        re.style_table.get(re.sheets[0].get_style_id(1, 1)).num_fmt,
        NumberFormat::CurrencyTry
    );
    assert_eq!(
        re.style_table.get(re.sheets[0].get_style_id(1, 2)).num_fmt,
        NumberFormat::CurrencyUsd
    );
}
