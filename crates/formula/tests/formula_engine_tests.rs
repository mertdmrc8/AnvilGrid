//! `FormulaEngine` seam testleri: 70+ çift dilli (TR↔EN) Excel işlevi, artımlı DAG,
//! döngü koruması (`#CYCLE!`), sayfalar arası başvuru, filtre uyumlu `ALTTOPLAM`/`SUBTOTAL`
//! ve göreli/mutlak referans kaydırma.

use ahash::AHashSet;
use anvilgrid_core::{CellValue, ColumnFilterRule, Sheet, Workbook};
use anvilgrid_formula::{
    autocomplete_functions, display_func_name, format_formula_for_display,
    normalize_to_canonical_en, resolve_canonical_func_name, rewrite_formula_on_cols_deleted,
    rewrite_formula_on_cols_inserted, rewrite_formula_on_rows_deleted,
    rewrite_formula_on_rows_inserted, rewrite_workbook_formulas_on_cols_deleted,
    rewrite_workbook_formulas_on_cols_inserted, rewrite_workbook_formulas_on_rows_deleted,
    rewrite_workbook_formulas_on_rows_inserted, shift_formula_references, toggle_last_ref_absolute,
    FormulaEngine, PreparedCfFormula,
};

fn num_val(wb: &Workbook, s: usize, r: usize, c: usize) -> f64 {
    match wb.sheets[s].get_cell(r, c, &wb.string_pool) {
        CellValue::Int(i) => i as f64,
        CellValue::Float(f) | CellValue::Date(f) => f,
        other => panic!("Sayı beklendi ({},{},{}), gelen: {:?}", s, r, c, other),
    }
}

#[test]
fn test_bilingual_math_stats_and_conditional_functions() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Veri");

    // A1:C5 örnek satış tablosu
    let rows = [
        ("Sehir", "Kategori", 0i64),
        ("İstanbul", "Elektronik", 100),
        ("Ankara", "Gıda", 200),
        ("İstanbul", "Elektronik", 300),
        ("İzmir", "Gıda", 400),
    ];
    for (r, (city, cat, val)) in rows.iter().enumerate() {
        wb.sheets[0].set_cell_raw(r, 0, CellValue::Text((*city).into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 1, CellValue::Text((*cat).into()), &mut wb.string_pool);
        if r == 0 {
            wb.sheets[0].set_cell_raw(r, 2, CellValue::Text("Tutar".into()), &mut wb.string_pool);
        } else {
            wb.sheets[0].set_cell_raw(r, 2, CellValue::Int(*val), &mut wb.string_pool);
        }
    }
    wb.sheets[0].finalize_dimensions();

    // Türkçe + ondalık virgüllü formüller
    FormulaEngine::set_formula_cell(&mut wb, 0, 5, 2, "=TOPLA(C2:C5)");
    assert_eq!(num_val(&wb, 0, 5, 2), 1000.0);

    FormulaEngine::set_formula_cell(&mut wb, 0, 6, 2, "=ORTALAMA(C2:C5)");
    assert_eq!(num_val(&wb, 0, 6, 2), 250.0);

    FormulaEngine::set_formula_cell(&mut wb, 0, 7, 2, "=ORTANCA(C2:C5)");
    assert_eq!(num_val(&wb, 0, 7, 2), 250.0);

    FormulaEngine::set_formula_cell(&mut wb, 0, 8, 2, "=MİN(C2:C5)+MAK(C2:C5)");
    assert_eq!(num_val(&wb, 0, 8, 2), 500.0);

    FormulaEngine::set_formula_cell(&mut wb, 0, 9, 2, "=SAY(C2:C5)");
    assert_eq!(num_val(&wb, 0, 9, 2), 4.0);

    FormulaEngine::set_formula_cell(&mut wb, 0, 10, 2, "=BAĞ_DEĞ_DOLU_SAY(A1:A5)");
    assert_eq!(num_val(&wb, 0, 10, 2), 5.0);

    FormulaEngine::set_formula_cell(&mut wb, 0, 11, 2, "=EĞERSAY(A2:A5; \"İstanbul\")");
    assert_eq!(num_val(&wb, 0, 11, 2), 2.0);

    FormulaEngine::set_formula_cell(&mut wb, 0, 12, 2, "=ETOPLA(A2:A5; \"İstanbul\"; C2:C5)");
    assert_eq!(num_val(&wb, 0, 12, 2), 400.0);

    FormulaEngine::set_formula_cell(
        &mut wb,
        0,
        13,
        2,
        "=ÇOKETOPLA(C2:C5; A2:A5; \"İstanbul\"; C2:C5; \">=200\")",
    );
    assert_eq!(num_val(&wb, 0, 13, 2), 300.0);

    FormulaEngine::set_formula_cell(&mut wb, 0, 14, 2, "=EĞERORTALAMA(B2:B5; \"Gıda\"; C2:C5)");
    assert_eq!(num_val(&wb, 0, 14, 2), 300.0);

    FormulaEngine::set_formula_cell(&mut wb, 0, 15, 2, "=EĞER(C6>500; YUVARLA(C6*1,18; 0); 0)");
    assert_eq!(num_val(&wb, 0, 15, 2), 1180.0);

    FormulaEngine::set_formula_cell(&mut wb, 0, 16, 2, "=TOPLA.ÇARPIM(C2:C3; C4:C5)");
    assert_eq!(num_val(&wb, 0, 16, 2), 100.0 * 300.0 + 200.0 * 400.0);

    // Kanonik gösterim çevirisi
    let canonical = normalize_to_canonical_en("=EĞER(A1>10; TOPLA(B1:B5); 0)");
    assert_eq!(canonical, "=IF(A1>10, SUM(B1:B5), 0)");
    assert_eq!(
        format_formula_for_display(&canonical, true),
        "=EĞER(A1>10; TOPLA(B1:B5); 0)"
    );
    assert!(!autocomplete_functions("TOP", true, 5).is_empty());
}

#[test]
fn test_lookup_text_logical_date_and_info_functions() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Stok");
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("SKU-1".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("  ipek eşarp  ".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 2, CellValue::Int(450), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("SKU-2".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 1, CellValue::Text("Pamuk Şal".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 2, CellValue::Int(280), &mut wb.string_pool);
    wb.sheets[0].finalize_dimensions();

    // DÜŞEYARA / ÇAPRAZARA / İNDİS + KAÇINCI
    let v1 = FormulaEngine::set_formula_cell(&mut wb, 0, 3, 0, "=DÜŞEYARA(\"SKU-2\"; A1:C2; 3; YANLIŞ)");
    assert_eq!(v1, CellValue::Int(280));

    let v2 = FormulaEngine::set_formula_cell(
        &mut wb,
        0,
        3,
        1,
        "=ÇAPRAZARA(\"SKU-99\"; A1:A2; C1:C2; \"Yok\")",
    );
    assert_eq!(v2, CellValue::Text("Yok".into()));

    let v3 = FormulaEngine::set_formula_cell(
        &mut wb,
        0,
        3,
        2,
        "=İNDİS(B1:B2; KAÇINCI(\"SKU-2\"; A1:A2; 0))",
    );
    assert_eq!(v3, CellValue::Text("Pamuk Şal".into()));

    // Metin işlevleri
    let t1 = FormulaEngine::set_formula_cell(&mut wb, 0, 4, 0, "=YAZIM.DÜZENİ(KIRP(B1))");
    assert_eq!(t1, CellValue::Text("İpek Eşarp".into()));

    let t2 = FormulaEngine::set_formula_cell(&mut wb, 0, 4, 1, "=SOLDAN(A1; 3)&\"-\"&SAĞDAN(A1; 1)");
    assert_eq!(t2, CellValue::Text("SKU-1".into()));

    let t3 = FormulaEngine::set_formula_cell(&mut wb, 0, 4, 2, "=METİNBİRLEŞTİR(\" | \"; DOĞRU; A1:A2)");
    assert_eq!(t3, CellValue::Text("SKU-1 | SKU-2".into()));

    // Mantıksal + Hata yakalama
    let l1 = FormulaEngine::set_formula_cell(&mut wb, 0, 5, 0, "=EĞERHATA(10/0; 999)");
    assert_eq!(l1, CellValue::Int(999));

    let l2 = FormulaEngine::set_formula_cell(
        &mut wb,
        0,
        5,
        1,
        "=DEĞİŞTİR(\"B\"; \"A\"; 1; \"B\"; 2; 0)",
    );
    assert_eq!(l2, CellValue::Int(2));

    // Tarih
    let d1 = FormulaEngine::set_formula_cell(&mut wb, 0, 6, 0, "=YIL(TARİH(2026; 12; 22))");
    assert_eq!(d1, CellValue::Int(2026));
    let d2 = FormulaEngine::set_formula_cell(&mut wb, 0, 6, 1, "=AY(TARİH(2026; 12; 22))");
    assert_eq!(d2, CellValue::Int(12));
    let d3 = FormulaEngine::set_formula_cell(&mut wb, 0, 6, 2, "=GÜN(TARİH(2026; 12; 22))");
    assert_eq!(d3, CellValue::Int(22));
}

#[test]
fn test_dag_incremental_propagation_cross_sheet_and_cycles() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Girdi");
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Int(10), &mut wb.string_pool); // A1 = 10
    wb.sheets[0].finalize_dimensions();

    let s2 = wb.add_sheet(Some("Özet".to_string()));
    wb.sheets[s2].finalize_dimensions();

    // B1 = A1 * 2, C1 = B1 + 5, Özet!A1 = Girdi!C1 * 10
    FormulaEngine::set_formula_cell(&mut wb, 0, 0, 1, "=A1*2");
    FormulaEngine::set_formula_cell(&mut wb, 0, 0, 2, "=B1+5");
    FormulaEngine::set_formula_cell(&mut wb, s2, 0, 0, "=Girdi!C1*10");

    assert_eq!(num_val(&wb, 0, 0, 1), 20.0);
    assert_eq!(num_val(&wb, 0, 0, 2), 25.0);
    assert_eq!(num_val(&wb, s2, 0, 0), 250.0);

    // A1'i 50 yap -> tüm zincir artımlı olarak güncellenmeli!
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Int(50), &mut wb.string_pool);
    let rep = FormulaEngine::recalculate_from(&mut wb, 0, 0, 0);
    assert_eq!(rep.evaluated_cells, 3);
    assert_eq!(num_val(&wb, 0, 0, 1), 100.0);
    assert_eq!(num_val(&wb, 0, 0, 2), 105.0);
    assert_eq!(num_val(&wb, s2, 0, 0), 1050.0);

    // Döngüsel başvuru: D1 = E1 + 1, E1 = D1 + 1 -> #CYCLE! (sonsuz döngü olmamalı)
    FormulaEngine::set_formula_cell(&mut wb, 0, 0, 3, "=E1+1");
    let cyc = FormulaEngine::set_formula_cell(&mut wb, 0, 0, 4, "=D1+1");
    assert_eq!(cyc, CellValue::Error("#CYCLE!".to_string()));
    assert_eq!(
        wb.sheets[0].get_cell(0, 3, &wb.string_pool),
        CellValue::Error("#CYCLE!".to_string())
    );
}

#[test]
fn test_subtotal_respects_autofilter_and_reference_shifting() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Satis");
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Sehir".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Tutar".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("İstanbul".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 1, CellValue::Int(100), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(2, 0, CellValue::Text("Ankara".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(2, 1, CellValue::Int(250), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(3, 0, CellValue::Text("İstanbul".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(3, 1, CellValue::Int(150), &mut wb.string_pool);
    wb.sheets[0].finalize_dimensions();

    // C1 = ALTTOPLAM(109; B2:B4)
    FormulaEngine::set_formula_cell(&mut wb, 0, 0, 2, "=ALTTOPLAM(109; B2:B4)");
    assert_eq!(num_val(&wb, 0, 0, 2), 500.0);

    // İstanbul'u filtrele -> yalnızca 100 + 150 = 250 görünür olmalı!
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
    FormulaEngine::recalculate_subtotals(&mut wb, 0);
    assert_eq!(num_val(&wb, 0, 0, 2), 250.0);

    // Referans kaydırma ve F4 kilidi
    assert_eq!(
        shift_formula_references("=SUM($A$1:B2)+$C1+D$2", 2, 1),
        "=SUM($A$1:C4)+$C3+E$2"
    );
    assert_eq!(toggle_last_ref_absolute("=SUM(A1:B2)"), "=SUM(A1:$B$2)");
    assert_eq!(toggle_last_ref_absolute("=SUM(A1:$B$2)"), "=SUM(A1:B$2)");
    assert_eq!(toggle_last_ref_absolute("=SUM(A1:B$2)"), "=SUM(A1:$B2)");
    assert_eq!(toggle_last_ref_absolute("=SUM(A1:$B2)"), "=SUM(A1:B2)");
}

#[test]
fn test_v4_financial_stats_date_text_and_defined_names() {
    let mut wb = Workbook::new_empty();
    for (r, v) in [10, 20, 30, 40, 50].iter().enumerate() {
        wb.sheets[0].set_cell_raw(r, 0, CellValue::Int(*v), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(
            r,
            1,
            CellValue::Text(if r % 2 == 0 { "A" } else { "B" }.into()),
            &mut wb.string_pool,
        );
    }
    wb.sheets[0].finalize_dimensions();

    // Tanımlı Adlar (Defined Names): sabit + aralık
    wb.set_defined_name("KDV_ORANI", "0.20");
    wb.set_defined_name("FIYATLAR", "Sayfa1!$A$1:$A$5");
    FormulaEngine::set_formula_cell(&mut wb, 0, 0, 2, "=TOPLA(FIYATLAR)*(1+KDV_ORANI)");
    assert!((num_val(&wb, 0, 0, 2) - 180.0).abs() < 1e-6);

    // Finansal: PMT / FV / PV / NPV
    FormulaEngine::set_formula_cell(&mut wb, 0, 1, 2, "=PMT(0.01, 12, -10000)");
    assert!((num_val(&wb, 0, 1, 2) - 888.4878867834167).abs() < 1e-4);
    FormulaEngine::set_formula_cell(&mut wb, 0, 2, 2, "=NPV(0.1, 110, 121)");
    assert!((num_val(&wb, 0, 2, 2) - 200.0).abs() < 1e-4);

    // İstatistik: LARGE, SMALL, RANK, STDEV, PERCENTILE, AVERAGEIFS, MAXIFS, MINIFS
    FormulaEngine::set_formula_cell(&mut wb, 0, 3, 2, "=BÜYÜK(A1:A5; 2)");
    assert_eq!(num_val(&wb, 0, 3, 2), 40.0);
    FormulaEngine::set_formula_cell(&mut wb, 0, 4, 2, "=KÜÇÜK(A1:A5; 2)");
    assert_eq!(num_val(&wb, 0, 4, 2), 20.0);
    FormulaEngine::set_formula_cell(&mut wb, 0, 5, 2, "=RANK(40; A1:A5)");
    assert_eq!(num_val(&wb, 0, 5, 2), 2.0);
    FormulaEngine::set_formula_cell(&mut wb, 0, 6, 2, "=STDSAPMA(A1:A5)");
    assert!((num_val(&wb, 0, 6, 2) - 15.811388300841896).abs() < 1e-5);
    FormulaEngine::set_formula_cell(&mut wb, 0, 7, 2, "=ÇOKORTALAMAEĞER(A1:A5; B1:B5; \"A\")");
    assert_eq!(num_val(&wb, 0, 7, 2), 30.0);
    FormulaEngine::set_formula_cell(&mut wb, 0, 8, 2, "=ÇOKEĞERMAK(A1:A5; B1:B5; \"B\")");
    assert_eq!(num_val(&wb, 0, 8, 2), 40.0);
    FormulaEngine::set_formula_cell(&mut wb, 0, 9, 2, "=ÇOKEĞERMİN(A1:A5; B1:B5; \"B\")");
    assert_eq!(num_val(&wb, 0, 9, 2), 20.0);

    // Matematik, Tarih, Metin & Bilgi
    FormulaEngine::set_formula_cell(&mut wb, 0, 10, 2, "=TAVANAYUVARLA(23; 5) + TABANAYUVARLA(23; 5) + ÇARPINIM(5)");
    assert_eq!(num_val(&wb, 0, 10, 2), 25.0 + 20.0 + 120.0);
    FormulaEngine::set_formula_cell(&mut wb, 0, 11, 2, "=TAMİŞGÜNÜ(TARİH(2025;1;1); TARİH(2025;1;10))");
    assert_eq!(num_val(&wb, 0, 11, 2), 8.0);
    FormulaEngine::set_formula_cell(&mut wb, 0, 12, 2, "=METNEÇEVİR(12345.67; \"$#,##0.00\")");
    assert_eq!(wb.sheets[0].get_cell(12, 2, &wb.string_pool), CellValue::Text("$12,345.67".into()));
    FormulaEngine::set_formula_cell(&mut wb, 0, 13, 2, "=ELEMAN(2; \"Elma\"; \"Armut\"; \"Muz\")");
    assert_eq!(wb.sheets[0].get_cell(13, 2, &wb.string_pool), CellValue::Text("Armut".into()));
    FormulaEngine::set_formula_cell(&mut wb, 0, 14, 2, "=EFORMÜLSE(C1)");
    assert_eq!(wb.sheets[0].get_cell(14, 2, &wb.string_pool), CellValue::Bool(true));
}

#[test]
fn test_v6_structural_formula_ref_shifting_and_highlights() {
    use anvilgrid_formula::{
        extract_formula_ref_highlights, rewrite_formula_on_cols_deleted,
        rewrite_formula_on_cols_inserted, rewrite_formula_on_rows_deleted,
        rewrite_formula_on_rows_inserted,
    };

    // 1. Satır ekleme -> alt satırlar ve aralıklar otomatik kaymalı (mutlak $ dahil, diğer sayfa hariç!)
    assert_eq!(
        rewrite_formula_on_rows_inserted("=SUM(A1:A10)+$B$5+Sayfa2!A5", 2, 1),
        "=SUM(A1:A11)+$B$6+Sayfa2!A5"
    );
    assert_eq!(
        rewrite_formula_on_rows_inserted("=A3*B3", 0, 2),
        "=A5*B5"
    );

    // 2. Satır silme -> aralık daralmalı, silinen tekil başvuru #REF! olmalı
    assert_eq!(
        rewrite_formula_on_rows_deleted("=SUM(A1:A10)+B12", &[3]),
        "=SUM(A1:A9)+B11"
    );
    assert_eq!(
        rewrite_formula_on_rows_deleted("=A2+B5", &[1]),
        "=#REF!+B4"
    );
    assert_eq!(
        rewrite_formula_on_rows_deleted("=SUM(A2:A3)", &[1, 2]),
        "=SUM(#REF!)"
    );

    // 3. Sütun ekleme / silme
    assert_eq!(
        rewrite_formula_on_cols_inserted("=SUM(B1:D1)+A1", 1, 2),
        "=SUM(D1:F1)+A1"
    );
    assert_eq!(
        rewrite_formula_on_cols_deleted("=SUM(A1:D1)+E1", 1, 1),
        "=SUM(A1:C1)+D1"
    );
    assert_eq!(
        rewrite_formula_on_cols_deleted("=B2+C2", 1, 1),
        "=#REF!+B2"
    );

    // 4. Canlı renkli hücre/aralık vurgulama ayrıştırıcısı (TR ve EN)
    let hl = extract_formula_ref_highlights("=TOPLA(A1:B3; $D$5) + Sayfa2!Z9");
    assert_eq!(hl, vec![(0, 0, 2, 1), (4, 3, 4, 3)]);
}

#[test]
fn test_v880_dynamic_array_spill_formulas_and_collision() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Satislar");

    // A1:C6 kaynak verisi
    let data = [
        ("Sehir", "Urun", 0i64),
        ("İstanbul", "Eşarp", 300),
        ("Ankara", "Şal", 150),
        ("İstanbul", "Şal", 450),
        ("İzmir", "Eşarp", 200),
        ("Ankara", "Eşarp", 500),
    ];
    for (r, (city, prod, amt)) in data.iter().enumerate() {
        wb.sheets[0].set_cell_raw(r, 0, CellValue::Text((*city).into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 1, CellValue::Text((*prod).into()), &mut wb.string_pool);
        if r == 0 {
            wb.sheets[0].set_cell_raw(r, 2, CellValue::Text("Tutar".into()), &mut wb.string_pool);
        } else {
            wb.sheets[0].set_cell_raw(r, 2, CellValue::Int(*amt), &mut wb.string_pool);
        }
    }
    wb.sheets[0].finalize_dimensions();

    // 1. SEQUENCE / SIRALI (2×3 matris: 10'dan başlayıp 5 artarak) -> E1:G2
    FormulaEngine::set_formula_cell(&mut wb, 0, 0, 4, "=SIRALI(2; 3; 10; 5)");
    assert_eq!(num_val(&wb, 0, 0, 4), 10.0);
    assert_eq!(num_val(&wb, 0, 0, 5), 15.0);
    assert_eq!(num_val(&wb, 0, 0, 6), 20.0);
    assert_eq!(num_val(&wb, 0, 1, 4), 25.0);
    assert_eq!(num_val(&wb, 0, 1, 5), 30.0);
    assert_eq!(num_val(&wb, 0, 1, 6), 35.0);
    assert_eq!(wb.sheets[0].spill_region_for(0, 4), Some((0, 4, 1, 6)));
    assert_eq!(wb.sheets[0].spill_region_for(1, 6), Some((0, 4, 1, 6)));

    // 2. Küçülme temizliği: E1'i =SEQUENCE(1, 2, 1, 1) yapınca E2:G2 ve G1 temizlenmeli!
    FormulaEngine::set_formula_cell(&mut wb, 0, 0, 4, "=SEQUENCE(1, 2, 1, 1)");
    assert_eq!(num_val(&wb, 0, 0, 4), 1.0);
    assert_eq!(num_val(&wb, 0, 0, 5), 2.0);
    assert_eq!(wb.sheets[0].get_cell(0, 6, &wb.string_pool), CellValue::Empty);
    assert_eq!(wb.sheets[0].get_cell(1, 4, &wb.string_pool), CellValue::Empty);
    assert_eq!(wb.sheets[0].spill_region_for(0, 4), Some((0, 4, 0, 5)));

    // 3. UNIQUE / BENZERSİZ -> E4:E6 ("İstanbul", "Ankara", "İzmir")
    FormulaEngine::set_formula_cell(&mut wb, 0, 3, 4, "=BENZERSİZ(A2:A6)");
    assert_eq!(wb.sheets[0].get_cell(3, 4, &wb.string_pool), CellValue::Text("İstanbul".into()));
    assert_eq!(wb.sheets[0].get_cell(4, 4, &wb.string_pool), CellValue::Text("Ankara".into()));
    assert_eq!(wb.sheets[0].get_cell(5, 4, &wb.string_pool), CellValue::Text("İzmir".into()));
    assert_eq!(wb.sheets[0].spill_region_for(4, 4), Some((3, 4, 5, 4)));

    // 4. FILTER / FİLTRE (A2:C6 tablosunu C2:C6>=300 ile filtrele) -> H1:J3 (3 satır × 3 sütun)
    FormulaEngine::set_formula_cell(&mut wb, 0, 0, 7, "=FİLTRE(A2:C6; C2:C6>=300; \"Yok\")");
    assert_eq!(wb.sheets[0].get_cell(0, 7, &wb.string_pool), CellValue::Text("İstanbul".into()));
    assert_eq!(num_val(&wb, 0, 0, 9), 300.0);
    assert_eq!(wb.sheets[0].get_cell(1, 7, &wb.string_pool), CellValue::Text("İstanbul".into()));
    assert_eq!(num_val(&wb, 0, 1, 9), 450.0);
    assert_eq!(wb.sheets[0].get_cell(2, 7, &wb.string_pool), CellValue::Text("Ankara".into()));
    assert_eq!(num_val(&wb, 0, 2, 9), 500.0);
    assert_eq!(wb.sheets[0].spill_region_for(0, 7), Some((0, 7, 2, 9)));

    // 5. SORT / SIRALA (iç içe SORT(FILTER(...), 3, -1) -> tutara göre azalan!) -> H5:J7
    FormulaEngine::set_formula_cell(&mut wb, 0, 4, 7, "=SIRALA(FİLTRE(A2:C6; C2:C6>=300); 3; -1)");
    assert_eq!(num_val(&wb, 0, 4, 9), 500.0);
    assert_eq!(num_val(&wb, 0, 5, 9), 450.0);
    assert_eq!(num_val(&wb, 0, 6, 9), 300.0);

    // 6. Çok sütunlu spill XLOOKUP / ÇAPRAZARA -> K1:L1 ("Şal", 150)
    FormulaEngine::set_formula_cell(&mut wb, 0, 0, 10, "=ÇAPRAZARA(\"Ankara\"; A2:A6; B2:C6; \"Yok\")");
    assert_eq!(wb.sheets[0].get_cell(0, 10, &wb.string_pool), CellValue::Text("Şal".into()));
    assert_eq!(num_val(&wb, 0, 0, 11), 150.0);
    assert_eq!(wb.sheets[0].spill_region_for(0, 11), Some((0, 10, 0, 11)));

    // 7. #SPILL! çakışma koruması: M2 hücresine kullanıcı verisi koy, M1'e =SEQUENCE(3, 1) yaz!
    wb.sheets[0].set_cell_raw(1, 12, CellValue::Text("Engel".into()), &mut wb.string_pool);
    let res = FormulaEngine::set_formula_cell(&mut wb, 0, 0, 12, "=SEQUENCE(3, 1)");
    assert_eq!(res, CellValue::Error("#SPILL!".to_string()));
    // Kullanıcı verisi kesinlikle ezilmemeli!
    assert_eq!(wb.sheets[0].get_cell(1, 12, &wb.string_pool), CellValue::Text("Engel".into()));
    assert_eq!(wb.sheets[0].get_cell(2, 12, &wb.string_pool), CellValue::Empty);

    // 8. Engeli temizleyince M1 otomatik olarak #SPILL!'den kurtulup 1, 2, 3 taşmalı!
    wb.sheets[0].set_cell_raw(1, 12, CellValue::Empty, &mut wb.string_pool);
    FormulaEngine::recalculate_from(&mut wb, 0, 1, 12);
    assert_eq!(num_val(&wb, 0, 0, 12), 1.0);
    assert_eq!(num_val(&wb, 0, 1, 12), 2.0);
    assert_eq!(num_val(&wb, 0, 2, 12), 3.0);

    // 9. Aktif taşma bölgesinin ortasına kullanıcı verisi yazılırsa #SPILL! vermeli ve diğer taşan hücreleri temizlemeli!
    wb.sheets[0].set_cell_raw(1, 12, CellValue::Text("YeniEngel".into()), &mut wb.string_pool);
    FormulaEngine::recalculate_from(&mut wb, 0, 1, 12);
    assert_eq!(
        wb.sheets[0].get_cell(0, 12, &wb.string_pool),
        CellValue::Error("#SPILL!".to_string())
    );
    assert_eq!(wb.sheets[0].get_cell(1, 12, &wb.string_pool), CellValue::Text("YeniEngel".into()));
    assert_eq!(wb.sheets[0].get_cell(2, 12, &wb.string_pool), CellValue::Empty);

    // 10. Taşan aralıktan beslenen downstream formül (=SUM(E1:F1) -> 1 + 2 = 3)
    FormulaEngine::set_formula_cell(&mut wb, 0, 2, 4, "=SUM(E1:F1)");
    assert_eq!(num_val(&wb, 0, 2, 4), 3.0);
    // E1'i =SEQUENCE(1, 2, 10, 5) yapınca E1:F1 = [10, 15] ve E3 = 25 olmalı!
    FormulaEngine::set_formula_cell(&mut wb, 0, 0, 4, "=SEQUENCE(1, 2, 10, 5)");
    assert_eq!(num_val(&wb, 0, 2, 4), 25.0);
}

#[test]
fn test_v900_3d_cross_sheet_formulas() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Ocak");
    wb.sheets.push(Sheet::new("Subat"));
    wb.sheets.push(Sheet::new("Mart"));
    wb.sheets.push(Sheet::new("Ozet"));
    for s in 0..4 {
        wb.sheets[s].ensure_dimensions(20, 8);
    }

    // Ocak, Subat, Mart sayfalarının B2 ve C2:C4 hücrelerine veriler koy
    // B2: 10, 20, 30 (toplam=60, ort=20, min=10, max=30, carpim=6000, count=3)
    wb.sheets[0].set_cell_raw(1, 1, CellValue::Int(10), &mut wb.string_pool);
    wb.sheets[1].set_cell_raw(1, 1, CellValue::Int(20), &mut wb.string_pool);
    wb.sheets[2].set_cell_raw(1, 1, CellValue::Int(30), &mut wb.string_pool);

    // C2:C4 (satır 1..=3, sütun 2): her sayfada 2 sayı + 1 metin (COUNTA=9, COUNT=6)
    wb.sheets[0].set_cell_raw(1, 2, CellValue::Int(100), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(2, 2, CellValue::Int(200), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(3, 2, CellValue::Text("Not1".into()), &mut wb.string_pool);

    wb.sheets[1].set_cell_raw(1, 2, CellValue::Int(300), &mut wb.string_pool);
    wb.sheets[1].set_cell_raw(2, 2, CellValue::Int(400), &mut wb.string_pool);
    wb.sheets[1].set_cell_raw(3, 2, CellValue::Text("Not2".into()), &mut wb.string_pool);

    wb.sheets[2].set_cell_raw(1, 2, CellValue::Int(500), &mut wb.string_pool);
    wb.sheets[2].set_cell_raw(2, 2, CellValue::Int(600), &mut wb.string_pool);
    wb.sheets[2].set_cell_raw(3, 2, CellValue::Text("Not3".into()), &mut wb.string_pool);

    // 1. Tüm toplama işlevleri (EN + TR çift dilli!)
    FormulaEngine::set_formula_cell(&mut wb, 3, 0, 0, "=SUM(Ocak:Mart!B2)");
    assert_eq!(num_val(&wb, 3, 0, 0), 60.0);

    FormulaEngine::set_formula_cell(&mut wb, 3, 1, 0, "=TOPLA(Ocak:Mart!C2:C4)");
    assert_eq!(num_val(&wb, 3, 1, 0), 2100.0);

    FormulaEngine::set_formula_cell(&mut wb, 3, 2, 0, "=ORTALAMA(Ocak:Mart!B2)");
    assert_eq!(num_val(&wb, 3, 2, 0), 20.0);

    FormulaEngine::set_formula_cell(&mut wb, 3, 3, 0, "=BAĞ_DEĞ_SAY(Ocak:Mart!C2:C4)");
    assert_eq!(num_val(&wb, 3, 3, 0), 6.0);

    FormulaEngine::set_formula_cell(&mut wb, 3, 4, 0, "=BAĞ_DEĞ_DOLU_SAY(Ocak:Mart!C2:C4)");
    assert_eq!(num_val(&wb, 3, 4, 0), 9.0);

    FormulaEngine::set_formula_cell(&mut wb, 3, 5, 0, "=MİN(Ocak:Mart!B2)");
    assert_eq!(num_val(&wb, 3, 5, 0), 10.0);

    FormulaEngine::set_formula_cell(&mut wb, 3, 6, 0, "=MAKS(Ocak:Mart!B2)");
    assert_eq!(num_val(&wb, 3, 6, 0), 30.0);

    FormulaEngine::set_formula_cell(&mut wb, 3, 7, 0, "=ÇARPIM(Ocak:Mart!B2)");
    assert_eq!(num_val(&wb, 3, 7, 0), 6000.0);

    // 2. Artımlı DAG bağımlılık testi: ortadaki sayfa (Subat!B2) değişince Ozet'teki TÜM 3B formüller otomatik güncellenmeli!
    wb.sheets[1].set_cell_raw(1, 1, CellValue::Int(50), &mut wb.string_pool);
    FormulaEngine::recalculate_from(&mut wb, 1, 1, 1);
    assert_eq!(num_val(&wb, 3, 0, 0), 90.0); // 10 + 50 + 30
    assert_eq!(num_val(&wb, 3, 2, 0), 30.0); // (10+50+30)/3
    assert_eq!(num_val(&wb, 3, 6, 0), 50.0); // MAX = 50
    assert_eq!(num_val(&wb, 3, 7, 0), 15000.0); // 10*50*30

    // 3. Boşluklu tırnaklı sayfa adları: 'Ocak 2026':'Mart 2026'!B2 ve 'Ocak 2026:Mart 2026'!B2:C2
    wb.sheets[0].name = "Ocak 2026".to_string();
    wb.sheets[1].name = "Şubat 2026".to_string();
    wb.sheets[2].name = "Mart 2026".to_string();
    wb.bump_formula_version();

    FormulaEngine::set_formula_cell(&mut wb, 3, 0, 1, "=SUM('Ocak 2026':'Mart 2026'!B2)");
    assert_eq!(num_val(&wb, 3, 0, 1), 90.0);

    FormulaEngine::set_formula_cell(&mut wb, 3, 1, 1, "=TOPLA('Ocak 2026:Mart 2026'!B2:C2)");
    assert_eq!(num_val(&wb, 3, 1, 1), 90.0 + 100.0 + 300.0 + 500.0);

    // Ortadaki boşluklu sayfa değişince DAG güncellemesi
    wb.sheets[1].set_cell_raw(1, 1, CellValue::Int(20), &mut wb.string_pool);
    FormulaEngine::recalculate_from(&mut wb, 1, 1, 1);
    assert_eq!(num_val(&wb, 3, 0, 1), 60.0);

    // 4. Olmayan sayfa adı → #REF!
    let err = FormulaEngine::set_formula_cell(&mut wb, 3, 2, 1, "=SUM('Ocak 2026':Nisan!B2)");
    assert_eq!(err, CellValue::Error("#REF!".to_string()));

    // 5. Veri Alt Toplam (apply_subtotals + nested SUBTOTAL çift sayım koruması + remove_subtotals)
    let sub_idx = wb.add_sheet(Some("Satislar".to_string()));
    wb.sheets[sub_idx].set_cell_raw(0, 0, CellValue::Text("Bolge".into()), &mut wb.string_pool);
    wb.sheets[sub_idx].set_cell_raw(0, 1, CellValue::Text("Tutar".into()), &mut wb.string_pool);
    let data = [
        ("Marmara", 100i64),
        ("Marmara", 250),
        ("Ege", 400),
        ("Ege", 150),
    ];
    for (i, (reg, val)) in data.iter().enumerate() {
        wb.sheets[sub_idx].set_cell_raw(i + 1, 0, CellValue::Text((*reg).into()), &mut wb.string_pool);
        wb.sheets[sub_idx].set_cell_raw(i + 1, 1, CellValue::Int(*val), &mut wb.string_pool);
    }
    let inserted = anvilgrid_core::apply_subtotals(&mut wb, sub_idx, 0, 9, &[1], true)
        .expect("Alt toplamlar eklenmeli");
    assert_eq!(inserted, 3); // Marmara Toplam + Ege Toplam + Genel Toplam
    FormulaEngine::recalculate_all(&mut wb);

    // Satır 3: Marmara Toplam = 350, Satır 6: Ege Toplam = 550, Satır 7: Genel Toplam = 900 (ASLA 1800 değil!)
    assert_eq!(wb.sheets[sub_idx].get_cell(3, 0, &wb.string_pool), CellValue::Text("Marmara Toplam".into()));
    assert_eq!(num_val(&wb, sub_idx, 3, 1), 350.0);
    assert_eq!(wb.sheets[sub_idx].get_cell(6, 0, &wb.string_pool), CellValue::Text("Ege Toplam".into()));
    assert_eq!(num_val(&wb, sub_idx, 6, 1), 550.0);
    assert_eq!(wb.sheets[sub_idx].get_cell(7, 0, &wb.string_pool), CellValue::Text("Genel Toplam".into()));
    assert_eq!(num_val(&wb, sub_idx, 7, 1), 900.0);

    // Alt toplamları kaldırınca özgün 4 veri satırı + 1 başlık kalmalı
    let removed = anvilgrid_core::remove_subtotals(&mut wb, sub_idx);
    assert_eq!(removed, 3);
    assert_eq!(wb.sheets[sub_idx].get_cell(1, 0, &wb.string_pool), CellValue::Text("Marmara".into()));
    assert_eq!(wb.sheets[sub_idx].get_cell(4, 0, &wb.string_pool), CellValue::Text("Ege".into()));
}

#[test]
fn test_v910_qa_audit_g01_g04_g05_g10_g11_g13_g20_g22_and_9_functions() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Hareket");
    wb.sheets.push(Sheet::new("Kontrol"));
    wb.sheets[0].ensure_dimensions(2500, 16);
    wb.sheets[1].ensure_dimensions(60, 16);

    // ==================== G01: Half-Cent Decimal Rounding & IEEE-754 Snap ====================
    // F00019 & F00391 + yarım kuruş testleri
    let rounding_cases: &[(&str, f64)] = &[
        ("=ROUND(125.03*10*0.75, 2)", 937.73),
        ("=ROUND(-10*184.67*0.95, 2)", -1754.37),
        ("=ROUND(1.005, 2)", 1.01),
        ("=ROUND(-1.005, 2)", -1.01),
        ("=ROUND(1.015, 2)", 1.02),
        ("=ROUND(1.025, 2)", 1.03),
        ("=ROUND(-1.015, 2)", -1.02),
        ("=ROUND(-1.025, 2)", -1.03),
        ("=ROUND(1005/1000, 2)", 1.01),
        ("=ROUND(15, -1)", 20.0),
        ("=ROUND(-15, -1)", -20.0),
        ("=ROUND(9.995, 2)", 10.0),
        ("=ROUNDUP(1.001, 2)", 1.01),
        ("=ROUNDDOWN(-1.999, 2)", -1.99),
        ("=NPV(10%, 110, 121) - 200", 0.0),
    ];
    for (idx, &(formula, expected)) in rounding_cases.iter().enumerate() {
        FormulaEngine::set_formula_cell(&mut wb, 1, idx, 0, formula);
        let got = num_val(&wb, 1, idx, 0);
        assert!(
            (got - expected).abs() < 1e-12,
            "G01 hatası: {} => {} (beklenen {})",
            formula,
            got,
            expected
        );
    }
    // General float display cleanup
    let mut gbuf = String::new();
    anvilgrid_core::format_general_float(184959.49999999997, &mut gbuf);
    assert_eq!(gbuf, "184959.5");
    gbuf.clear();
    anvilgrid_core::format_general_float(-1021.9000000000001, &mut gbuf);
    assert_eq!(gbuf, "-1021.9");
    gbuf.clear();
    anvilgrid_core::format_general_float(-0.0, &mut gbuf);
    assert_eq!(gbuf, "0");

    // ==================== G05: TEXT() Zero-Padding ====================
    let text_cases: &[(&str, &str)] = &[
        ("=TEXT(34,\"00000\")", "00034"),
        ("=TEXT(7,\"00000\")", "00007"),
        ("=TEXT(0,\"00000\")", "00000"),
        ("=TEXT(123456,\"00000\")", "123456"),
        ("=TEXT(1.2,\"000.00\")", "001.20"),
    ];
    for (idx, &(formula, expected)) in text_cases.iter().enumerate() {
        FormulaEngine::set_formula_cell(&mut wb, 1, idx, 1, formula);
        assert_eq!(
            wb.sheets[1].get_cell(idx, 1, &wb.string_pool),
            CellValue::Text(expected.to_string()),
            "G05 hatası: {}",
            formula
        );
    }

    // ==================== 9 New Functions + Turkish Aliases & Accent Search ====================
    // D2:D5 = [10, 20, 30, 40] (row 1..=4, col 3 on Kontrol)
    for (i, v) in [10i64, 20, 30, 40].iter().enumerate() {
        wb.sheets[1].set_cell_raw(1 + i, 3, CellValue::Int(*v), &mut wb.string_pool);
    }
    let func9_cases: &[(&str, f64)] = &[
        ("=ROUND(RATE(12,0,-10000,11268.25),4)", 0.01),
        ("=YUVARLA(FAİZ_ORANI(12;0;-10000;11268,25);4)", 0.01),
        ("=ROUND(IPMT(0.01,1,12,12000),2)", -120.0),
        ("=YUVARLA(FAİZTUTARI(0,01;1;12;12000);2)", -120.0),
        ("=ROUND(PPMT(0.01,1,12,12000),2)", -946.19),
        ("=YUVARLA(ANA_PARA_ÖDEMESİ(0,01;1;12;12000);2)", -946.19),
        ("=SLN(10000,1000,5)", 1800.0),
        ("=DA(10000;1000;5)", 1800.0),
        ("=ROUND(DB(10000,1000,5,1),2)", 3690.0),
        ("=YUVARLA(AZALANBAKİYE(10000;1000;5;1);2)", 3690.0),
        ("=DDB(10000,1000,5,1)", 4000.0),
        ("=ÇİFTAZALANBAKİYE(10000;1000;5;1)", 4000.0),
        ("=SUM(INDIRECT(\"D2:D5\"))", 100.0),
        ("=INDIRECT(\"D2\")", 10.0),
        ("=IFERROR(INDIRECT(\"D2\"),\"Bulunamadı\")", 10.0),
        ("=TOPLA(DOLAYLI(\"D2:D5\"))", 100.0),
        ("=SUM(OFFSET(D2,0,0,4,1))", 100.0),
        ("=OFFSET(D2,1,0)", 20.0),
        ("=TOPLA(KAYDIR(D2;0;0;4;1))", 100.0),
        ("=SUMSQ(D2:D5)", 3000.0),
        ("=TOPKARE(D2:D5)", 3000.0),
        ("=ROUND(SQRT(SUMSQ(D2:D5)),2)", 54.77),
    ];
    for (idx, &(formula, expected)) in func9_cases.iter().enumerate() {
        FormulaEngine::set_formula_cell(&mut wb, 1, idx, 5, formula);
        let got = num_val(&wb, 1, idx, 5);
        assert!(
            (got - expected).abs() < 1e-9,
            "9-fonksiyon hatası: {} => {} (beklenen {})",
            formula,
            got,
            expected
        );
    }
    // Türkçe aksan duyarsız katalog araması: "duseyara" -> DÜŞEYARA
    let ac = anvilgrid_formula::autocomplete_functions("duseyara", true, 5);
    assert!(ac.iter().any(|m| m.en == "VLOOKUP" && m.tr == "DÜŞEYARA"));

    // ==================== G11 & G04 & G13: Cross-Sheet Insert, Rename & Trace Precedents ====================
    // Hareket!L2:L2401 (col 11, rows 1..=2400) doldur
    for r in 1..=2400 {
        wb.sheets[0].set_cell_raw(r, 11, CellValue::Int(10), &mut wb.string_pool);
    }
    wb.sheets[0].set_cell_raw(2400, 11, CellValue::Int(3555), &mut wb.string_pool);
    // Kontrol!B16 (row 15, col 1) = SUM(Hareket!L2:L2401)
    FormulaEngine::set_formula_cell(&mut wb, 1, 15, 1, "=SUM(Hareket!L2:L2401)");
    assert_eq!(num_val(&wb, 1, 15, 1), 2399.0 * 10.0 + 3555.0);

    // G13: Cross-sheet trace precedents
    let precs = anvilgrid_formula::trace_precedents_detailed(&wb, 1, 15, 1);
    assert_eq!(precs.len(), 1);
    assert!(precs[0].is_cross_sheet);
    assert_eq!(precs[0].display_ref(), "Hareket!L2:L2401");

    // G11: Insert row 4 (index 3) on Hareket -> Kontrol!B16 must expand to L2:L2402!
    wb.sheets[0].insert_empty_row(3);
    anvilgrid_formula::rewrite_workbook_formulas_on_rows_inserted(&mut wb, 0, 3, 1);
    FormulaEngine::recalculate_all(&mut wb);
    assert_eq!(
        wb.sheets[1].formulas.get(&(15, 1)).map(|s| s.as_str()),
        Some("=SUM(Hareket!L2:L2402)")
    );
    assert_eq!(num_val(&wb, 1, 15, 1), 2399.0 * 10.0 + 3555.0);

    // G04: Rename Hareket -> "Aralık Satış" updates Kontrol!B16 and defined_names!
    wb.set_defined_name("BAKIYELER", "Hareket!$D$2:$D$5");
    wb.sheets[0].name = "Aralık Satış".to_string();
    anvilgrid_formula::rewrite_formulas_on_sheet_rename(&mut wb, "Hareket", "Aralık Satış");
    FormulaEngine::recalculate_all(&mut wb);
    assert_eq!(
        wb.sheets[1].formulas.get(&(15, 1)).map(|s| s.as_str()),
        Some("=SUM('Aralık Satış'!L2:L2402)")
    );
    assert_eq!(num_val(&wb, 1, 15, 1), 2399.0 * 10.0 + 3555.0);
    assert_eq!(
        wb.defined_names.get("BAKIYELER").map(|s| s.as_str()),
        Some("'Aralık Satış'!$D$2:$D$5")
    );

    // ==================== G22: Defined Names DAG Dependencies + Turkish 0,20 ====================
    wb.sheets[0].set_cell_raw(1, 3, CellValue::Int(100), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(2, 3, CellValue::Int(200), &mut wb.string_pool);
    FormulaEngine::set_formula_cell(&mut wb, 1, 20, 1, "=SUM(BAKIYELER)");
    assert_eq!(num_val(&wb, 1, 20, 1), 300.0);
    // Edit 'Aralık Satış'!D2 via recalculate_from -> Kontrol!B21 MUST recalculate immediately!
    wb.sheets[0].set_cell_raw(1, 3, CellValue::Int(500), &mut wb.string_pool);
    FormulaEngine::recalculate_from(&mut wb, 0, 1, 3);
    assert_eq!(num_val(&wb, 1, 20, 1), 700.0);

    // Turkish decimal comma in defined name
    wb.set_defined_name("KDV_ORANI", "0,20");
    FormulaEngine::set_formula_cell(&mut wb, 1, 21, 1, "=100*KDV_ORANI");
    assert_eq!(num_val(&wb, 1, 21, 1), 20.0);

    // ==================== G20: SUMIF/SUMIFS/AVERAGEIF/AVERAGEIFS Error Propagation ====================
    wb.sheets[1].set_cell_raw(30, 0, CellValue::Text("A".into()), &mut wb.string_pool);
    wb.sheets[1].set_cell_raw(31, 0, CellValue::Text("A".into()), &mut wb.string_pool);
    wb.sheets[1].set_cell_raw(32, 0, CellValue::Text("B".into()), &mut wb.string_pool);
    wb.sheets[1].set_cell_raw(30, 1, CellValue::Int(50), &mut wb.string_pool);
    FormulaEngine::set_formula_cell(&mut wb, 1, 31, 1, "=1/0"); // #DIV/0!
    wb.sheets[1].set_cell_raw(32, 1, CellValue::Int(75), &mut wb.string_pool);

    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 1, 33, 1, "=SUMIF(A31:A33,\"A\",B31:B33)"),
        CellValue::Error("#DIV/0!".to_string())
    );
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 1, 34, 1, "=SUMIFS(B31:B33,A31:A33,\"A\")"),
        CellValue::Error("#DIV/0!".to_string())
    );
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 1, 35, 1, "=AVERAGEIF(A31:A33,\"A\",B31:B33)"),
        CellValue::Error("#DIV/0!".to_string())
    );
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 1, 36, 1, "=AVERAGEIFS(B31:B33,A31:A33,\"A\")"),
        CellValue::Error("#DIV/0!".to_string())
    );
    // Non-matching row "B" still succeeds (75)!
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 1, 37, 1, "=SUMIF(A31:A33,\"B\",B31:B33)"),
        CellValue::Int(75)
    );

    // ==================== G10: Cut & Paste Formula Redirect ====================
    wb.sheets[1].set_cell_raw(40, 1, CellValue::Int(12), &mut wb.string_pool); // B41
    wb.sheets[1].set_cell_raw(40, 2, CellValue::Int(52), &mut wb.string_pool); // C41
    FormulaEngine::set_formula_cell(&mut wb, 1, 40, 3, "=B41*C41"); // D41 = 624
    assert_eq!(num_val(&wb, 1, 40, 3), 624.0);
    // Move B41 -> G41 (row 40, col 6)
    wb.sheets[1].set_cell_raw(40, 6, CellValue::Int(12), &mut wb.string_pool);
    wb.sheets[1].set_cell_raw(40, 1, CellValue::Empty, &mut wb.string_pool);
    anvilgrid_formula::redirect_formulas_on_move(&mut wb, 1, 40, 1, 40, 1, 1, 40, 6);
    FormulaEngine::recalculate_all(&mut wb);
    assert_eq!(
        wb.sheets[1].formulas.get(&(40, 3)).map(|s| s.as_str()),
        Some("=G41*C41")
    );
    assert_eq!(num_val(&wb, 1, 40, 3), 624.0);
}

#[test]
fn test_round6_subtotal_spec_lookup_dates_and_indirect_cycle() {
    // 1. SUBTOTAL(9) vs SUBTOTAL(109), codes 7/8/10/11, and SUBTOTAL(2) with error cell
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Sub");
    wb.sheets[0].ensure_dimensions(15, 6);
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Cat".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Val".into()), &mut wb.string_pool);
    // Rows 1..=4: 10, 20, 30, 40
    for (i, (cat, v)) in [("A", 10.0), ("A", 20.0), ("B", 30.0), ("A", 40.0)].iter().enumerate() {
        let r = i + 1;
        wb.sheets[0].set_cell_raw(r, 0, CellValue::Text((*cat).into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 1, CellValue::Float(*v), &mut wb.string_pool);
    }
    // Row 5 has an error cell
    wb.sheets[0].set_cell_raw(5, 0, CellValue::Text("A".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(5, 1, CellValue::Error("#DIV/0!".into()), &mut wb.string_pool);

    // Manually hide row 2 (value 20)
    wb.sheets[0].hidden_rows.insert(2);
    // AutoFilter Cat == "A" (filters out row 3 value 30)
    let mut allowed = anvilgrid_core::AHashSet::new();
    allowed.insert("A".to_string());
    wb.set_column_filter(
        0,
        0,
        Some(ColumnFilterRule {
            allowed_values: Some(allowed),
            include_blanks: false,
            condition: None,
        }),
    );

    // SUBTOTAL(9, B2:B5) includes manually hidden row 2 (10 + 20 + 40 = 70), excludes filtered row 3 (30)
    wb.sheets[0].formulas.insert((6, 1), "=SUBTOTAL(9, B2:B5)".into());
    // SUBTOTAL(109, B2:B5) excludes BOTH filtered row 3 AND manually hidden row 2 (10 + 40 = 50)
    wb.sheets[0].formulas.insert((7, 1), "=SUBTOTAL(109, B2:B5)".into());
    // SUBTOTAL(7, B2:B5) = STDEV.S(10, 20, 40) = sqrt(((10-23.333)^2 + (20-23.333)^2 + (40-23.333)^2)/2)
    wb.sheets[0].formulas.insert((8, 1), "=SUBTOTAL(7, B2:B5)".into());
    // SUBTOTAL(8, B2:B5) = STDEV.P(10, 20, 40)
    wb.sheets[0].formulas.insert((9, 1), "=SUBTOTAL(8, B2:B5)".into());
    // SUBTOTAL(10, B2:B5) = VAR.S(10, 20, 40) = 233.333333...
    wb.sheets[0].formulas.insert((10, 1), "=SUBTOTAL(10, B2:B5)".into());
    // SUBTOTAL(11, B2:B5) = VAR.P(10, 20, 40) = 155.555555...
    wb.sheets[0].formulas.insert((11, 1), "=SUBTOTAL(11, B2:B5)".into());
    // SUBTOTAL(2, B2:B6) counts valid numbers (10, 20, 40 = 3) even though B6 is #DIV/0!
    wb.sheets[0].formulas.insert((12, 1), "=SUBTOTAL(2, B2:B6)".into());
    // SUBTOTAL(102, B2:B6) counts unhidden valid numbers (10, 40 = 2) even though B6 is #DIV/0!
    wb.sheets[0].formulas.insert((13, 1), "=SUBTOTAL(102, B2:B6)".into());

    FormulaEngine::recalculate_all(&mut wb);
    assert!((num_val(&wb, 0, 6, 1) - 70.0).abs() < 1e-9);
    assert!((num_val(&wb, 0, 7, 1) - 50.0).abs() < 1e-9);
    assert!((num_val(&wb, 0, 10, 1) - (700.0 / 3.0)).abs() < 1e-6);
    assert!((num_val(&wb, 0, 11, 1) - (1400.0 / 9.0)).abs() < 1e-6);
    assert!((num_val(&wb, 0, 8, 1) - (700.0_f64 / 3.0).sqrt()).abs() < 1e-6);
    assert!((num_val(&wb, 0, 9, 1) - (1400.0_f64 / 9.0).sqrt()).abs() < 1e-6);
    assert_eq!(num_val(&wb, 0, 12, 1), 3.0);
    assert_eq!(num_val(&wb, 0, 13, 1), 2.0);

    // 2. Lookups (HLOOKUP approx, MATCH(0, {empty, 0}, 0) == 2, VLOOKUP type mismatch == #N/A),
    //    NETWORKDAYS with holiday, EDATE overflow #NUM!, INDIRECT cycle #CYCLE!
    let mut wb2 = Workbook::new_empty();
    wb2.sheets[0] = Sheet::new("Look");
    wb2.sheets[0].ensure_dimensions(20, 10);
    // HLOOKUP table in A1:C2 -> [10, 20, 30] / ["Low", "Mid", "High"]
    wb2.sheets[0].set_cell_raw(0, 0, CellValue::Int(10), &mut wb2.string_pool);
    wb2.sheets[0].set_cell_raw(0, 1, CellValue::Int(20), &mut wb2.string_pool);
    wb2.sheets[0].set_cell_raw(0, 2, CellValue::Int(30), &mut wb2.string_pool);
    wb2.sheets[0].set_cell_raw(1, 0, CellValue::Text("Low".into()), &mut wb2.string_pool);
    wb2.sheets[0].set_cell_raw(1, 1, CellValue::Text("Mid".into()), &mut wb2.string_pool);
    wb2.sheets[0].set_cell_raw(1, 2, CellValue::Text("High".into()), &mut wb2.string_pool);
    // HLOOKUP(25, A1:C2, 2, TRUE) == "Mid"
    wb2.sheets[0].formulas.insert((2, 0), "=HLOOKUP(25, A1:C2, 2, TRUE)".into());
    // HLOOKUP(25, A1:C2, 2, FALSE) == "#N/A"
    wb2.sheets[0].formulas.insert((2, 1), "=HLOOKUP(25, A1:C2, 2, FALSE)".into());

    // MATCH(0, {empty, 0}, 0) == 2 (D1 empty, D2 = 0)
    wb2.sheets[0].set_cell_raw(1, 3, CellValue::Int(0), &mut wb2.string_pool);
    wb2.sheets[0].formulas.insert((2, 3), "=MATCH(0, D1:D2, 0)".into());

    // VLOOKUP("B", {100, "C"}, 2, TRUE) == "#N/A" (E1=100, F1="X", E2="C", F2="Y")
    wb2.sheets[0].set_cell_raw(0, 4, CellValue::Int(100), &mut wb2.string_pool);
    wb2.sheets[0].set_cell_raw(0, 5, CellValue::Text("X".into()), &mut wb2.string_pool);
    wb2.sheets[0].set_cell_raw(1, 4, CellValue::Text("C".into()), &mut wb2.string_pool);
    wb2.sheets[0].set_cell_raw(1, 5, CellValue::Text("Y".into()), &mut wb2.string_pool);
    wb2.sheets[0].formulas.insert((2, 4), "=VLOOKUP(\"B\", E1:F2, 2, TRUE)".into());

    // NETWORKDAYS(2026-01-05 [Mon], 2026-01-09 [Fri], {2026-01-07 [Wed]}) == 4
    wb2.sheets[0].formulas.insert((4, 0), "=DATE(2026,1,5)".into());
    wb2.sheets[0].formulas.insert((4, 1), "=DATE(2026,1,9)".into());
    wb2.sheets[0].formulas.insert((4, 2), "=DATE(2026,1,7)".into());
    wb2.sheets[0].formulas.insert((4, 3), "=NETWORKDAYS(A5, B5, C5)".into());

    // EDATE huge overflow -> #NUM!
    wb2.sheets[0].formulas.insert((5, 0), "=EDATE(A5, 99999999999999)".into());

    // Static INDIRECT cycle: A7 = INDIRECT("B7"), B7 = A7
    wb2.sheets[0].formulas.insert((6, 0), "=INDIRECT(\"B7\")".into());
    wb2.sheets[0].formulas.insert((6, 1), "=A7".into());
    // Dynamic INDIRECT self-cycle: C8 = "A8", A8 = INDIRECT(C8)
    wb2.sheets[0].set_cell_raw(7, 2, CellValue::Text("A8".into()), &mut wb2.string_pool);
    wb2.sheets[0].formulas.insert((7, 0), "=INDIRECT(C8)".into());

    let rep = FormulaEngine::recalculate_all(&mut wb2);
    assert_eq!(wb2.sheets[0].get_cell(2, 0, &wb2.string_pool), CellValue::Text("Mid".into()));
    assert_eq!(wb2.sheets[0].get_cell(2, 1, &wb2.string_pool), CellValue::Error("#N/A".into()));
    assert_eq!(num_val(&wb2, 0, 2, 3), 2.0);
    assert_eq!(wb2.sheets[0].get_cell(2, 4, &wb2.string_pool), CellValue::Error("#N/A".into()));
    assert_eq!(num_val(&wb2, 0, 4, 3), 4.0);
    assert_eq!(wb2.sheets[0].get_cell(5, 0, &wb2.string_pool), CellValue::Error("#NUM!".into()));
    assert_eq!(wb2.sheets[0].get_cell(6, 0, &wb2.string_pool), CellValue::Error("#CYCLE!".into()));
    assert_eq!(wb2.sheets[0].get_cell(6, 1, &wb2.string_pool), CellValue::Error("#CYCLE!".into()));
    assert_eq!(wb2.sheets[0].get_cell(7, 0, &wb2.string_pool), CellValue::Error("#CYCLE!".into()));
    assert!(rep.cycles_detected >= 3);
}

#[test]
fn test_v943_audit_spill_ordering_followup_and_full_row_ranges() {
    // 1. Downstream formula at A1 (`=B2*10`) sorts BEFORE spill anchor at B1 (`=SEQUENCE(3,1)`)
    //    in `recalculate_all` — spill followup MUST update A1 from stale 0 to 20!
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Spill");
    wb.sheets[0].ensure_dimensions(6, 4);
    wb.sheets[0].formulas.insert((0, 0), "=B2*10".into());
    wb.sheets[0].formulas.insert((0, 1), "=SEQUENCE(3, 1)".into());
    wb.sheets[0].formulas.insert((0, 2), "=A1+B3".into());
    FormulaEngine::recalculate_all(&mut wb);
    assert_eq!(num_val(&wb, 0, 0, 1), 1.0);
    assert_eq!(num_val(&wb, 0, 1, 1), 2.0);
    assert_eq!(num_val(&wb, 0, 2, 1), 3.0);
    assert_eq!(
        num_val(&wb, 0, 0, 0),
        20.0,
        "A1 (`=B2*10`) evaluated before B1 spill must be updated in followup pass!"
    );
    assert_eq!(
        num_val(&wb, 0, 0, 2),
        23.0,
        "Transitive dependent C1 (`=A1+B3`) must also receive updated value!"
    );

    // 2. Full-row ranges with `$` and cross-sheet prefix: `$1:$2`, `Veri!1:2`, `'Sayfa 2'!$1:$2`
    let mut wb2 = Workbook::new_empty();
    wb2.sheets[0] = Sheet::new("Ozet");
    wb2.sheets[0].ensure_dimensions(5, 4);
    wb2.sheets[0].set_cell_raw(0, 0, CellValue::Int(10), &mut wb2.string_pool);
    wb2.sheets[0].set_cell_raw(0, 1, CellValue::Int(20), &mut wb2.string_pool);
    wb2.sheets[0].set_cell_raw(1, 0, CellValue::Int(30), &mut wb2.string_pool);

    wb2.add_sheet(Some("Veri".into()));
    wb2.sheets[1].ensure_dimensions(4, 3);
    wb2.sheets[1].set_cell_raw(0, 0, CellValue::Int(5), &mut wb2.string_pool);
    wb2.sheets[1].set_cell_raw(1, 2, CellValue::Int(15), &mut wb2.string_pool);

    wb2.add_sheet(Some("Sayfa 2".into()));
    wb2.sheets[2].ensure_dimensions(4, 3);
    wb2.sheets[2].set_cell_raw(0, 1, CellValue::Int(7), &mut wb2.string_pool);
    wb2.sheets[2].set_cell_raw(1, 0, CellValue::Int(8), &mut wb2.string_pool);

    wb2.sheets[0].formulas.insert((3, 0), "=SUM($1:$2)".into());
    wb2.sheets[0].formulas.insert((3, 1), "=SUM(Veri!1:2)".into());
    wb2.sheets[0].formulas.insert((3, 2), "=SUM('Sayfa 2'!$1:$2)".into());
    FormulaEngine::recalculate_all(&mut wb2);
    assert_eq!(num_val(&wb2, 0, 3, 0), 60.0);
    assert_eq!(num_val(&wb2, 0, 3, 1), 20.0);
    assert_eq!(num_val(&wb2, 0, 3, 2), 15.0);
}

#[test]
fn test_r11_p0_50k_row_lookup_index_and_streaming_aggregates() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Tablo");
    let n = 50_000usize;
    wb.sheets[0].ensure_dimensions(n, 8);

    // 50K lookup tablosu: A = kod, B = değer, C = kategori
    for r in 0..n {
        let code = if r == 100 {
            "İstanbul".to_string()
        } else if r == 49_900 {
            "İSTANBUL".to_string()
        } else {
            format!("KOD-{:05}", r + 1)
        };
        wb.sheets[0].set_cell_raw(r, 0, CellValue::Text(code), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 1, CellValue::Int((r + 1) as i64), &mut wb.string_pool);
        let cat = if r % 2 == 0 { "Elma" } else { "Armut" };
        wb.sheets[0].set_cell_raw(r, 2, CellValue::Text(cat.into()), &mut wb.string_pool);
    }

    // 2.000 adet VLOOKUP(..., FALSE), 2.000 adet MATCH(..., 0), 2.000 adet XLOOKUP(..., 0, 1)
    let f_count = 2_000usize;
    for i in 0..f_count {
        let target_row = (i * 23 + 17) % n;
        let key = if target_row == 100 || target_row == 49_900 {
            "istanbul".to_string()
        } else {
            format!("KOD-{:05}", target_row + 1)
        };
        wb.sheets[0].set_cell_raw(i, 3, CellValue::Text(key), &mut wb.string_pool);
        wb.sheets[0]
            .formulas
            .insert((i as u32, 4), format!("=VLOOKUP(D{}, $A$1:$B${}, 2, FALSE)", i + 1, n));
        wb.sheets[0]
            .formulas
            .insert((i as u32, 5), format!("=MATCH(D{}, $A$1:$A${}, 0)", i + 1, n));
        wb.sheets[0]
            .formulas
            .insert((i as u32, 6), format!("=XLOOKUP(D{}, $A$1:$A${}, $B$1:$B${}, -1, 0, 1)", i + 1, n, n));
    }
    // Türkçe ilk eşleşme vs son eşleşme (XLOOKUP search_mode = -1) + akışlı koşullu toplam/sayım
    wb.sheets[0].formulas.insert((0, 7), format!("=VLOOKUP(\"istanbul\", $A$1:$B${}, 2, FALSE)", n));
    wb.sheets[0].formulas.insert((1, 7), format!("=XLOOKUP(\"istanbul\", $A$1:$A${}, $B$1:$B${}, -1, 0, -1)", n, n));
    wb.sheets[0].formulas.insert((2, 7), format!("=COUNTIF($C$1:$C${}, \"elma\")", n));
    wb.sheets[0].formulas.insert((3, 7), format!("=SUMIF($C$1:$C${}, \"Elma\", $B$1:$B${})", n, n));
    wb.sheets[0].formulas.insert((4, 7), format!("=SUMIFS($B$1:$B${}, $C$1:$C${}, \"Elma\", $B$1:$B${}, \"<=10\")", n, n, n));
    wb.sheets[0].formulas.insert((5, 7), format!("=COUNTIFS($C$1:$C${}, \"Armut\", $B$1:$B${}, \"<=10\")", n, n));

    let t0 = std::time::Instant::now();
    let rep = FormulaEngine::recalculate_all(&mut wb);
    let elapsed = t0.elapsed();

    assert_eq!(rep.evaluated_cells, f_count * 3 + 6);
    assert!(
        elapsed.as_secs() < 5,
        "6,000 exact lookups + conditional aggregates on 50K rows took too long: {:?}",
        elapsed
    );

    // Doğruluk kontrolleri
    for i in [0usize, 1, 17, 500, 1999] {
        let target_row = (i * 23 + 17) % n;
        let expected = if target_row == 49_900 { 101.0 } else { (target_row + 1) as f64 };
        assert_eq!(num_val(&wb, 0, i, 4), expected, "VLOOKUP row {i}");
        assert_eq!(num_val(&wb, 0, i, 5), expected, "MATCH row {i}");
        assert_eq!(num_val(&wb, 0, i, 6), expected, "XLOOKUP row {i}");
    }
    // Türkçe ilk eşleşme (satır 101) vs son eşleşme (satır 49901)
    assert_eq!(num_val(&wb, 0, 0, 7), 101.0);
    assert_eq!(num_val(&wb, 0, 1, 7), 49_901.0);
    // 25.000 adet "Elma" (indeks 0,2,4,... -> değerler 1,3,5,...,49999 -> toplam = 25000^2 = 625_000_000)
    assert_eq!(num_val(&wb, 0, 2, 7), 25_000.0);
    assert_eq!(num_val(&wb, 0, 3, 7), 625_000_000.0);
    // <=10 olan Elmalar: 1 + 3 + 5 + 7 + 9 = 25
    assert_eq!(num_val(&wb, 0, 4, 7), 25.0);
    // <=10 olan Armutlar: 2, 4, 6, 8, 10 -> 5 adet
    assert_eq!(num_val(&wb, 0, 5, 7), 5.0);

    // Arama sütununda mutasyon sonrası önbellek geçersizleştirme doğrulaması
    wb.sheets[0].set_cell_raw(100, 0, CellValue::Text("ANKARA".into()), &mut wb.string_pool);
    FormulaEngine::recalculate_from(&mut wb, 0, 100, 0);
    assert_eq!(num_val(&wb, 0, 0, 7), 49_901.0);
}

#[test]
fn test_r11_p0_full_column_1m_row_streaming_no_num_error() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Milyon");
    // AZ1048576'ya değer yaz -> row_count = 1_048_576, col_count = 52; A..AY boş sütunlar!
    wb.sheets[0].ensure_dimensions(1_048_576, 52);
    wb.sheets[0].set_cell_raw(1_048_575, 51, CellValue::Text("end".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Int(10), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 0, CellValue::Int(20), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 1, CellValue::Int(30), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 2, CellValue::Text("x".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 2, CellValue::Text("Merhaba".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(2, 2, CellValue::Text("Dünya".into()), &mut wb.string_pool);

    wb.sheets[0].formulas.insert((0, 4), "=COUNTA(AA:AY)".into());
    wb.sheets[0].formulas.insert((1, 4), "=COUNT(AA:AY)".into());
    wb.sheets[0].formulas.insert((2, 4), "=COUNT(A:B)".into());
    wb.sheets[0].formulas.insert((3, 4), "=COUNTA(A:C)".into());
    wb.sheets[0].formulas.insert((4, 4), "=COUNTBLANK(AA:AB)".into());
    wb.sheets[0].formulas.insert((5, 4), "=COUNTIF(A:B, \">0\")".into());
    wb.sheets[0].formulas.insert((6, 4), "=COUNTIF(AA:AY, \">0\")".into());
    wb.sheets[0].formulas.insert((7, 4), "=SUMIF(C:C, \"x\", A:A)".into());
    wb.sheets[0].formulas.insert((8, 4), "=SUMIFS(A:A, C:C, \"x\", B:B, \">15\")".into());
    wb.sheets[0].formulas.insert((9, 4), "=COUNTIFS(C:C, \"x\", AA:AA, \"\")".into());
    wb.sheets[0].formulas.insert((10, 4), "=SUBTOTAL(2, A:B)".into());
    wb.sheets[0].formulas.insert((11, 4), "=SUBTOTAL(3, AA:AY)".into());
    wb.sheets[0].formulas.insert((12, 4), "=TEXTJOIN(\"-\", TRUE, AA:AY)".into());
    wb.sheets[0].formulas.insert((13, 4), "=TEXTJOIN(\"-\", TRUE, C:C)".into());
    wb.sheets[0].formulas.insert((14, 4), "=XLOOKUP(\"x\", C:C, A:A)".into());

    let t0 = std::time::Instant::now();
    FormulaEngine::recalculate_all(&mut wb);
    let elapsed = t0.elapsed();
    assert!(
        elapsed.as_secs() < 5,
        "1M-row full-column streaming aggregates took too long: {:?}",
        elapsed
    );

    assert_eq!(num_val(&wb, 0, 0, 4), 0.0);
    assert_eq!(num_val(&wb, 0, 1, 4), 0.0);
    assert_eq!(num_val(&wb, 0, 2, 4), 3.0);
    assert_eq!(num_val(&wb, 0, 3, 4), 6.0);
    assert_eq!(num_val(&wb, 0, 4, 4), (2 * 1_048_576) as f64);
    assert_eq!(num_val(&wb, 0, 5, 4), 3.0);
    assert_eq!(num_val(&wb, 0, 6, 4), 0.0);
    assert_eq!(num_val(&wb, 0, 7, 4), 10.0);
    assert_eq!(num_val(&wb, 0, 8, 4), 10.0);
    assert_eq!(num_val(&wb, 0, 9, 4), 1.0);
    assert_eq!(num_val(&wb, 0, 10, 4), 3.0);
    assert_eq!(num_val(&wb, 0, 11, 4), 0.0);
    assert_eq!(wb.sheets[0].get_cell(12, 4, &wb.string_pool), CellValue::Text("".into()));
    assert_eq!(
        wb.sheets[0].get_cell(13, 4, &wb.string_pool),
        CellValue::Text("x-Merhaba-Dünya".into())
    );
    assert_eq!(num_val(&wb, 0, 14, 4), 10.0);
}

#[test]
fn test_r11_p1_sumproduct_array_expressions() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Dizi");
    wb.sheets[0].ensure_dimensions(10, 6);

    let items = [("Elma", 10, 2), ("Armut", 25, 3), ("Elma", 15, 4), ("Muz", 5, 5), ("Elma", 20, 6)];
    for (r, (name, qty, price)) in items.iter().enumerate() {
        wb.sheets[0].set_cell_raw(r, 0, CellValue::Text((*name).into()), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 1, CellValue::Int(*qty), &mut wb.string_pool);
        wb.sheets[0].set_cell_raw(r, 2, CellValue::Int(*price), &mut wb.string_pool);
    }

    // (A1:A5="Elma")*(B1:B5) -> 10 + 15 + 20 = 45
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 0, 4, "=SUMPRODUCT((A1:A5=\"Elma\")*(B1:B5))"),
        CellValue::Int(45)
    );
    // Türkçe TOPLA.ÇARPIM + çift eksi `--`: (B1:B5>10) -> rows 1(25*3=75), 2(15*4=60), 4(20*6=120) => 255
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 1, 4, "=TOPLA.ÇARPIM(--(B1:B5>10); B1:B5; C1:C5)"),
        CellValue::Int(255)
    );
    // 1x1 skaler yayılım: SUMPRODUCT(B1:B5, 2) -> (10+25+15+5+20)*2 = 150
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 2, 4, "=SUMPRODUCT(B1:B5, 2)"),
        CellValue::Int(150)
    );
    // Boyut uyuşmazlığı -> #VALUE!
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 3, 4, "=SUMPRODUCT(B1:B5, C1:C3)"),
        CellValue::Error("#VALUE!".into())
    );
    // Hata yayılımı: D1..D3 içinde #DIV/0!
    wb.sheets[0].set_cell_raw(0, 3, CellValue::Int(1), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 3, CellValue::Error("#DIV/0!".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(2, 3, CellValue::Int(3), &mut wb.string_pool);
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 4, 4, "=SUMPRODUCT(B1:B3, D1:D3)"),
        CellValue::Error("#DIV/0!".into())
    );
}

#[test]
fn test_r11_p1_error_propagation_across_functions() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Hata");
    wb.sheets[0].ensure_dimensions(10, 6);
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Int(10), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 0, CellValue::Int(20), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(2, 0, CellValue::Int(30), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 3, CellValue::Int(10), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 3, CellValue::Error("#DIV/0!".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(2, 3, CellValue::Int(30), &mut wb.string_pool);

    let cases: &[(&str, &str)] = &[
        ("=INDEX(A1:C5, 1, 1/0)", "#DIV/0!"),
        ("=INDEX(A1:C5, #N/A, 1)", "#N/A"),
        ("=LEFT(\"abc\", #N/A)", "#N/A"),
        ("=RIGHT(\"abc\", 1/0)", "#DIV/0!"),
        ("=MID(\"abc\", 1, #REF!)", "#REF!"),
        ("=REPT(\"a\", #N/A)", "#N/A"),
        ("=SUBSTITUTE(\"abc\", \"a\", \"b\", 1/0)", "#DIV/0!"),
        ("=FIND(\"a\", \"abc\", #REF!)", "#REF!"),
        ("=SEARCH(\"a\", \"abc\", #N/A)", "#N/A"),
        ("=PMT(0.05, 12, 1000, #REF!)", "#REF!"),
        ("=FV(0.05, 12, -100, #N/A)", "#N/A"),
        ("=PV(0.05, 12, -100, 1/0)", "#DIV/0!"),
        ("=NPER(0.05, -100, 1000, #REF!)", "#REF!"),
        ("=NPV(#N/A, 100, 200)", "#N/A"),
        ("=SLN(1000, #REF!, 5)", "#REF!"),
        ("=LOG(100, 1/0)", "#DIV/0!"),
        ("=MOD(1/0, 2)", "#DIV/0!"),
        ("=POWER(2, #N/A)", "#N/A"),
        ("=DATE(2026, #REF!, 1)", "#REF!"),
        ("=YEAR(1/0)", "#DIV/0!"),
        ("=MONTH(#N/A)", "#N/A"),
        ("=DAY(#REF!)", "#REF!"),
        ("=WEEKDAY(45000, 1/0)", "#DIV/0!"),
        ("=LARGE(A1:A3, #N/A)", "#N/A"),
        ("=SMALL(A1:A3, 1/0)", "#DIV/0!"),
        ("=RANK(10, A1:A3, #REF!)", "#REF!"),
        ("=PERCENTILE(A1:A3, 1/0)", "#DIV/0!"),
        ("=STDEV(D1:D3)", "#DIV/0!"),
        ("=VAR(D1:D3)", "#DIV/0!"),
        ("=SWITCH(1, 1/0, \"a\", 1, \"b\")", "#DIV/0!"),
        ("=CHOOSE(#N/A, \"a\", \"b\")", "#N/A"),
        ("=MATCH(10, A1:A3, #REF!)", "#REF!"),
        ("=XLOOKUP(10, A1:A3, A1:A3, \"no\", 1/0)", "#DIV/0!"),
        ("=SORT(A1:A3, #N/A)", "#N/A"),
        ("=UNIQUE(A1:A3, #REF!)", "#REF!"),
        ("=TEXT(10, #N/A)", "#N/A"),
        ("=TEXTJOIN(#REF!, TRUE, A1:A3)", "#REF!"),
    ];

    for (idx, &(formula, expected_err)) in cases.iter().enumerate() {
        let res = FormulaEngine::set_formula_cell(&mut wb, 0, idx, 5, formula);
        assert_eq!(
            res,
            CellValue::Error(expected_err.to_string()),
            "Formula `{formula}` should propagate `{expected_err}`, got `{res:?}`"
        );
    }
}

#[test]
fn test_r11_p1_xlfn_xlws_prefix_stripping() {
    assert_eq!(resolve_canonical_func_name("_xlfn.XLOOKUP"), "XLOOKUP");
    assert_eq!(resolve_canonical_func_name("_xlfn._xlws.FILTER"), "FILTER");
    assert_eq!(resolve_canonical_func_name("_XLFN._XLWS.sort"), "SORT");
    assert_eq!(display_func_name("_xlfn.XLOOKUP", true), "ÇAPRAZARA");
    assert_eq!(display_func_name("_xlfn._xlws.FILTER", false), "FILTER");

    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Excel365");
    wb.sheets[0].ensure_dimensions(10, 8);
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("A".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("B".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(2, 0, CellValue::Text("C".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 1, CellValue::Int(10), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 1, CellValue::Int(30), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(2, 1, CellValue::Int(20), &mut wb.string_pool);

    // XLSX yüklemesini simüle ederek doğrudan ham `_xlfn.`/`_xlws.` formülleri ekle
    wb.sheets[0]
        .formulas
        .insert((0, 3), "=_xlfn.XLOOKUP(\"B\", A1:A3, B1:B3)".into());
    wb.sheets[0]
        .formulas
        .insert((1, 3), "=_xlfn.IFS(B1>20, \"yuksek\", B2>20, \"tamam\")".into());
    wb.sheets[0]
        .formulas
        .insert((2, 3), "=_xlfn.TEXTJOIN(\",\", TRUE, A1:A3)".into());
    wb.sheets[0]
        .formulas
        .insert((3, 3), "=_xlfn.MAXIFS(B1:B3, B1:B3, \"<30\")".into());
    wb.sheets[0]
        .formulas
        .insert((0, 5), "=_xlfn._xlws.FILTER(A1:A3, B1:B3>=20)".into());
    wb.sheets[0]
        .formulas
        .insert((0, 6), "=_XLFN.SEQUENCE(3, 1, 5, 5)".into());

    FormulaEngine::recalculate_all(&mut wb);

    assert_eq!(num_val(&wb, 0, 0, 3), 30.0);
    assert_eq!(wb.sheets[0].get_cell(1, 3, &wb.string_pool), CellValue::Text("tamam".into()));
    assert_eq!(wb.sheets[0].get_cell(2, 3, &wb.string_pool), CellValue::Text("A,B,C".into()));
    assert_eq!(num_val(&wb, 0, 3, 3), 20.0);
    assert_eq!(wb.sheets[0].get_cell(0, 5, &wb.string_pool), CellValue::Text("B".into()));
    assert_eq!(wb.sheets[0].get_cell(1, 5, &wb.string_pool), CellValue::Text("C".into()));
    assert_eq!(num_val(&wb, 0, 0, 6), 5.0);
    assert_eq!(num_val(&wb, 0, 1, 6), 10.0);
    assert_eq!(num_val(&wb, 0, 2, 6), 15.0);
}

#[test]
fn test_r11_p1_shift_whole_col_row_cf_formula_and_bounds() {
    use anvilgrid_core::{ColorRgb, CondFormatKind, CondFormatRule};

    // 1. Tam sütun / tam satır başvuruları + CF Formula + sınır taşması
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Sayfa1");
    wb.add_sheet(Some("Sayfa2".into()));
    wb.sheets[0].ensure_dimensions(10, 10);
    wb.sheets[1].ensure_dimensions(10, 10);

    wb.sheets[0]
        .formulas
        .insert((0, 0), "=VLOOKUP(E1,Sayfa2!A:C,2,0)".into());
    wb.sheets[0].formulas.insert((1, 0), "=SUM(C:C)".into());
    wb.sheets[0].formulas.insert((2, 0), "=SUM($B:$D)".into());
    wb.sheets[0].formulas.insert((3, 0), "=SUM(2:5)".into());
    wb.sheets[0].formulas.insert((4, 0), "=SUM(Sayfa2!$2:$4)".into());
    wb.sheets[0].formulas.insert((5, 0), "=SUM(A2:A1048576)".into());
    wb.sheets[0].formulas.insert((6, 0), "=$A$1048576".into());
    wb.sheets[0].formulas.insert((7, 0), "=$XFD1".into());
    wb.sheets[0].formulas.insert((8, 0), "=SUM(B1:XFD1)".into());
    wb.sheets[0].formulas.insert((9, 0), "=SUM(XFD:XFD)".into());

    wb.sheets[0].cond_formats.push(CondFormatRule {
        r0: 1,
        c0: 0,
        r1: 99,
        c1: 0,
        kind: CondFormatKind::Formula("=$C2>$F$1".into()),
        fill_color: Some(ColorRgb { r: 255, g: 200, b: 200 }),
        text_color: Some(ColorRgb { r: 120, g: 0, b: 0 }),
    });

    // Sayfa2'de A sütunu önüne 1 sütun ekle -> Sayfa2!A:C => Sayfa2!B:D
    rewrite_workbook_formulas_on_cols_inserted(&mut wb, 1, 0, 1);
    assert_eq!(
        wb.sheets[0].formulas.get(&(0, 0)).map(|s| s.as_str()),
        Some("=VLOOKUP(E1,Sayfa2!B:D,2,0)")
    );

    // Sayfa1'de 1. satıra (index 0) 1 satır ekle:
    // - 2:5 -> 3:6
    // - A2:A1048576 -> A3:A1048576 (kırpılmış, A1048577 değil!)
    // - $A$1048576 -> #REF!
    // - CF Formula =$C2>$F$1 -> =$C3>$F$2
    rewrite_workbook_formulas_on_rows_inserted(&mut wb, 0, 0, 1);
    assert_eq!(wb.sheets[0].formulas.get(&(3, 0)).map(|s| s.as_str()), Some("=SUM(3:6)"));
    assert_eq!(
        wb.sheets[0].formulas.get(&(5, 0)).map(|s| s.as_str()),
        Some("=SUM(A3:A1048576)")
    );
    assert_eq!(wb.sheets[0].formulas.get(&(6, 0)).map(|s| s.as_str()), Some("=#REF!"));
    assert_eq!(
        wb.sheets[0].cond_formats[0].kind,
        CondFormatKind::Formula("=$C3>$F$2".into())
    );

    // Sayfa1'de A sütunu önüne 1 sütun ekle:
    // - $XFD2 -> #REF! (XFE2 değil!)
    // - B2:XFD2 -> C2:XFD2 (kırpılmış!)
    // - XFD:XFD -> #REF!
    // - CF Formula =$C3>$F$2 -> =$D3>$G$2
    rewrite_workbook_formulas_on_cols_inserted(&mut wb, 0, 0, 1);
    assert_eq!(wb.sheets[0].formulas.get(&(7, 0)).map(|s| s.as_str()), Some("=#REF!"));
    assert_eq!(
        wb.sheets[0].formulas.get(&(8, 0)).map(|s| s.as_str()),
        Some("=SUM(C2:XFD2)")
    );
    assert_eq!(wb.sheets[0].formulas.get(&(9, 0)).map(|s| s.as_str()), Some("=SUM(#REF!)"));
    assert_eq!(
        wb.sheets[0].cond_formats[0].kind,
        CondFormatKind::Formula("=$D3>$G$2".into())
    );

    // Sayfa1'de D sütununu (eski C, index 3) sil -> `D:D` (eski C:C) => #REF!, `$C:$E` => `$C:$D`, CF `=$D3>$G$2` => `=#REF!>$F$2`
    rewrite_workbook_formulas_on_cols_deleted(&mut wb, 0, 3, 1);
    assert_eq!(wb.sheets[0].formulas.get(&(1, 0)).map(|s| s.as_str()), Some("=SUM(#REF!)"));
    assert_eq!(wb.sheets[0].formulas.get(&(2, 0)).map(|s| s.as_str()), Some("=SUM($C:$D)"));
    assert_eq!(
        wb.sheets[0].cond_formats[0].kind,
        CondFormatKind::Formula("=#REF!>$F$2".into())
    );

    // Sayfa2'de 2..4. satırların (index 1, 2, 3) tamamını sil -> Sayfa2!$2:$4 => #REF!
    rewrite_workbook_formulas_on_rows_deleted(&mut wb, 1, &[1, 2, 3]);
    assert_eq!(wb.sheets[0].formulas.get(&(4, 0)).map(|s| s.as_str()), Some("=SUM(#REF!)"));

    // Tek formül yardımcı fonksiyonu sınır + tam satır/sütun testi
    assert_eq!(
        rewrite_formula_on_rows_inserted("=SUM(A2:A1048576)+$A$1048576", 0, 1),
        "=SUM(A3:A1048576)+#REF!"
    );
    assert_eq!(
        rewrite_formula_on_cols_inserted("=SUM(B:XFD)+$XFD1", 0, 1),
        "=SUM(C:XFD)+#REF!"
    );
    assert_eq!(rewrite_formula_on_cols_deleted("=SUM(C:C)", 2, 1), "=SUM(#REF!)");
    assert_eq!(rewrite_formula_on_rows_deleted("=SUM(2:5)", &[1, 2]), "=SUM(2:3)");

    // PreparedCfFormula hızlı değerlendirme doğrulaması (hem göreli hem mutlak kural)
    let mut wb_cf = Workbook::new_empty();
    wb_cf.sheets[0].ensure_dimensions(5, 4);
    wb_cf.sheets[0].set_cell_raw(0, 2, CellValue::Int(50), &mut wb_cf.string_pool);
    wb_cf.sheets[0].set_cell_raw(1, 2, CellValue::Int(150), &mut wb_cf.string_pool);
    wb_cf.sheets[0].set_cell_raw(0, 3, CellValue::Int(100), &mut wb_cf.string_pool);

    let prep_rel = PreparedCfFormula::new("=$C1>$D$1", 0, 0);
    assert!(!prep_rel.eval_at(&wb_cf, 0, 0, 0));
    assert!(prep_rel.eval_at(&wb_cf, 0, 1, 0));
    let prep_abs = PreparedCfFormula::new("=$D$1=100", 0, 0);
    assert!(prep_abs.eval_at(&wb_cf, 0, 0, 0));
    assert!(prep_abs.eval_at(&wb_cf, 0, 3, 2));
}

#[test]
fn test_w2_p0_safe_chrono_duration_date_and_text_overflow_guards() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("TarihGuvenlik");
    wb.sheets[0].ensure_dimensions(15, 5);
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Float(f64::NAN), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 0, CellValue::Float(f64::INFINITY), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(2, 0, CellValue::Float(f64::NEG_INFINITY), &mut wb.string_pool);

    // P0 #196 #1: Aşırı tarih serileri ve i64::MIN taşmaları asla paniklememeli, #NUM! dönmelidir.
    let overflow_cases = [
        "=YEAR(1e12)",
        "=MONTH(1e12)",
        "=DAY(1e12)",
        "=WEEKDAY(1e12)",
        "=YEAR(-1e12)",
        "=YEAR(A1)",
        "=YEAR(A2)",
        "=YEAR(A3)",
        "=DATE(2024, 1, 1e12)",
        "=DATE(2024, 1, -1e12)",
        "=DATE(2024, -9223372036854775808, 1)",
        "=DATE(2024, 1, -9223372036854775808)",
        "=DATE(1e30, 1, 1)",
        "=DATE(2024, A1, 1)",
        "=DATE(2024, 1, A2)",
        "=TEXT(1e12, \"dd.mm.yyyy\")",
        "=TEXT(1e12, \"yyyy-mm-dd hh:mm\")",
        "=TEXT(A1, \"dd.mm.yyyy\")",
        "=TEXT(A2, \"#,##0\")",
    ];
    for (i, formula) in overflow_cases.iter().enumerate() {
        let res = FormulaEngine::set_formula_cell(&mut wb, 0, i, 2, formula);
        assert_eq!(
            res,
            CellValue::Error("#NUM!".to_string()),
            "Formula `{formula}` should return #NUM!, got `{res:?}`"
        );
    }

    // Geçerli tarih ve sayı biçimlendirmesi bozulmamış olmalı
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 0, 3, "=YEAR(DATE(2024, 13, 1))"),
        CellValue::Int(2025)
    );
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 1, 3, "=TEXT(DATE(2024, 3, 15), \"dd.mm.yyyy\")"),
        CellValue::Text("15.03.2024".to_string())
    );
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 2, 3, "=TEXT(1e12, \"#,##0\")"),
        CellValue::Text("1,000,000,000,000".to_string())
    );
}

#[test]
fn test_w2_p1_cross_sheet_finite_ranges_xlookup_ifs_and_blank_counts() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Sheet1");
    let s2 = wb.add_sheet(Some("Sheet2".to_string()));
    assert_eq!(s2, 1);
    wb.sheets[s2] = Sheet::new("Sheet2");

    // Sheet1: 50 satır (A1:A50 anahtarlar, B1:B50 sayılar)
    for r in 0..50 {
        wb.sheets[0].set_cell_raw(
            r,
            0,
            CellValue::Text(if r == 19 {
                "key_at_row_20".to_string()
            } else if r == 4 {
                "key_at_row_5".to_string()
            } else if r < 3 {
                "x".to_string()
            } else {
                format!("k{r}")
            }),
            &mut wb.string_pool,
        );
        wb.sheets[0].set_cell_raw(r, 1, CellValue::Int((r as i64) + 1), &mut wb.string_pool);
    }
    wb.sheets[0].finalize_dimensions();
    assert_eq!(wb.sheets[0].row_count, 50);

    // Sheet2: yalnızca 10 satır (A1:A10 ölçüt, B1:B10 değer)
    for r in 0..10 {
        wb.sheets[1].set_cell_raw(
            r,
            0,
            CellValue::Text(if r < 3 { "x" } else { "z" }.to_string()),
            &mut wb.string_pool,
        );
        wb.sheets[1].set_cell_raw(
            r,
            1,
            CellValue::Text(if r < 2 { "y" } else if r == 4 { "FOUND_ROW_5" } else { "other" }.to_string()),
            &mut wb.string_pool,
        );
    }
    wb.sheets[1].finalize_dimensions();
    assert_eq!(wb.sheets[1].row_count, 10);

    // 1. XLOOKUP: Sheet1 50 satır, Sheet2 10 satır -> satır 20 eşleşmesi #REF! değil Empty/0 dönmeli
    let xl_empty = FormulaEngine::set_formula_cell(
        &mut wb,
        0,
        0,
        4,
        "=XLOOKUP(\"key_at_row_20\", Sheet1!A1:A50, Sheet2!B1:B50)",
    );
    assert_eq!(xl_empty, CellValue::Int(0));

    // XLOOKUP tam sütun (A:A -> B:B) satır 20 eşleşmesi de #REF! değil 0 dönmeli
    let xl_whole = FormulaEngine::set_formula_cell(
        &mut wb,
        0,
        1,
        4,
        "=XLOOKUP(\"key_at_row_20\", Sheet1!A:A, Sheet2!B:B)",
    );
    assert_eq!(xl_whole, CellValue::Int(0));

    // XLOOKUP satır 5 eşleşmesi Sheet2!B5 değerini dönmeli
    let xl_hit = FormulaEngine::set_formula_cell(
        &mut wb,
        0,
        2,
        4,
        "=XLOOKUP(\"key_at_row_5\", Sheet1!A1:A50, Sheet2!B1:B50)",
    );
    assert_eq!(xl_hit, CellValue::Text("FOUND_ROW_5".to_string()));

    // XLOOKUP çok sütunlu dönüş (Sheet2!B1:C50, C sütunu Sheet2 col_count dışında) -> Empty spill, #REF! değil
    FormulaEngine::set_formula_cell(
        &mut wb,
        0,
        3,
        4,
        "=XLOOKUP(\"key_at_row_20\", Sheet1!A1:A50, Sheet2!B1:C50)",
    );
    assert_eq!(wb.sheets[0].get_cell(3, 4, &wb.string_pool), CellValue::Empty);
    assert_eq!(wb.sheets[0].get_cell(3, 5, &wb.string_pool), CellValue::Empty);

    // XLOOKUP açıkça daha kısa dönüş aralığı (B1:B10) -> #REF!
    let xl_short = FormulaEngine::set_formula_cell(
        &mut wb,
        0,
        4,
        4,
        "=XLOOKUP(\"key_at_row_20\", Sheet1!A1:A50, Sheet2!B1:B10)",
    );
    assert_eq!(xl_short, CellValue::Error("#REF!".to_string()));

    // 2. SUMIFS / COUNTIFS / AVERAGEIFS / MAXIFS / MINIFS sayfalar arası farklı row_count ile #VALUE! vermemeli
    // Sheet2!A1:A3 = "x", Sheet1!B1:B3 = 1, 2, 3 -> toplam 6, ort 2, max 3, min 1
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 5, 4, "=SUMIFS(Sheet1!B1:B50, Sheet2!A1:A50, \"x\")"),
        CellValue::Int(6)
    );
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 6, 4, "=AVERAGEIFS(Sheet1!B1:B50, Sheet2!A1:A50, \"x\")"),
        CellValue::Int(2)
    );
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 7, 4, "=MAXIFS(Sheet1!B1:B50, Sheet2!A1:A50, \"x\")"),
        CellValue::Int(3)
    );
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 8, 4, "=MINIFS(Sheet1!B1:B50, Sheet2!A1:A50, \"x\")"),
        CellValue::Int(1)
    );
    // Sheet2!A11:A50 sayfa dışında (boş) -> "" ölçütüyle Sheet1!B11:B50 toplamı = (11..=50).sum() = 1220
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 9, 4, "=SUMIFS(Sheet1!B1:B50, Sheet2!A1:A50, \"\")"),
        CellValue::Int(1220)
    );
    // Tam sütun sayfalar arası COUNTIFS: Sheet1!A1:A3="x" ve Sheet2!B1:B2="y" -> 2 satır eşleşir
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 10, 4, "=COUNTIFS(Sheet1!A:A, \"x\", Sheet2!B:B, \"y\")"),
        CellValue::Int(2)
    );
    // Gerçek boyut uyuşmazlığı (50 vs 40) hâlâ #VALUE! döndürmeli
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 11, 4, "=SUMIFS(Sheet1!B1:B50, Sheet2!A1:A40, \"x\")"),
        CellValue::Error("#VALUE!".to_string())
    );

    // 3. COUNTIF(A1:A500, "") ve COUNTBLANK(A1:A500) 100 satırlık ve 1 dolu hücreli sayfada 499 döndürmeli
    let s3 = wb.add_sheet(Some("BlankTest".to_string()));
    wb.sheets[s3] = Sheet::new("BlankTest");
    wb.sheets[s3].ensure_dimensions(100, 3);
    wb.sheets[s3].set_cell_raw(0, 0, CellValue::Text("dolu".to_string()), &mut wb.string_pool);
    assert_eq!(wb.sheets[s3].row_count, 100);
    assert_eq!(wb.sheets[s3].col_count(), 3);

    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, s3, 0, 1, "=COUNTIF(A1:A500, \"\")"),
        CellValue::Int(499)
    );
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, s3, 1, 1, "=COUNTBLANK(A1:A500)"),
        CellValue::Int(499)
    );
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, s3, 2, 1, "=COUNTIFS(A1:A500, \"\")"),
        CellValue::Int(499)
    );
    // Tamamen sayfa row_count / col_count dışındaki sonlu aralıklar da eksiksiz sayılmalı
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, s3, 3, 1, "=COUNTIF(A200:A500, \"\")"),
        CellValue::Int(301)
    );
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, s3, 4, 1, "=COUNTBLANK(A200:A500)"),
        CellValue::Int(301)
    );
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, s3, 5, 1, "=COUNTIF(Z1:Z500, \"\")"),
        CellValue::Int(500)
    );
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, s3, 6, 1, "=COUNTBLANK(Z1:Z500)"),
        CellValue::Int(500)
    );
}

#[test]
fn test_w2_p1_flat_binary_chain_depth_and_offset_mid_overflow_guards() {
    use anvilgrid_formula::parse_formula;

    // 1. Düz ikili işleç zincirleri (2000+ `+`, 3000+ `+`, `*`, `&`, `^`, `%`) yığın taşması yapmadan hata dönmeli
    let chain_2000 = format!("=1{}", "+1".repeat(2000));
    assert!(parse_formula(&chain_2000).is_err(), "2000-op + chain must be rejected");

    let chain_3000 = format!("=1{}", "+1".repeat(3000));
    assert!(parse_formula(&chain_3000).is_err(), "3000-op + chain must hit token cap");

    let mul_200 = format!("=1{}", "*1".repeat(200));
    assert!(parse_formula(&mul_200).is_err(), "200-op * chain must hit depth cap");

    let concat_200 = format!("=\"a\"{}", "&\"a\"".repeat(200));
    assert!(parse_formula(&concat_200).is_err(), "200-op & chain must hit depth cap");

    let pct_200 = format!("=1{}", "%".repeat(200));
    assert!(parse_formula(&pct_200).is_err(), "200 postfix % chain must hit depth cap");

    // Normal derinlikteki formüller ve çok argümanlı SUM çalışmaya devam etmeli
    let ok_chain = format!("=1{}", "+1".repeat(50));
    assert!(parse_formula(&ok_chain).is_ok());

    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Guvenlik");
    wb.sheets[0].ensure_dimensions(10, 6);
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Int(42), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 0, CellValue::Int(99), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(0, 1, CellValue::Float(f64::NAN), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 1, CellValue::Float(f64::INFINITY), &mut wb.string_pool);

    // FormulaEngine üzerinden de 2000-op zincir güvenle hata hücresi üretmeli (panik / stack overflow yok)
    let res_chain = FormulaEngine::set_formula_cell(&mut wb, 0, 0, 3, &chain_2000);
    assert!(matches!(res_chain, CellValue::Error(_)), "got {res_chain:?}");

    let res_ok = FormulaEngine::set_formula_cell(&mut wb, 0, 1, 3, &ok_chain);
    assert_eq!(res_ok, CellValue::Int(51));

    // 2. OFFSET taşma, sınır dışı ve NaN korumaları (hem eval hem DAG bağımlılık çıkarımı)
    let offset_ref_cases = [
        "=OFFSET(A2, 1e30, 0)",
        "=OFFSET(A2, -1e30, 0)",
        "=OFFSET(A2, 0, 1e30)",
        "=OFFSET(A2, 0, 20000)",
        "=OFFSET(A2, 1048575, 0)",
        "=OFFSET(A1, 0, 0, 1e30, 1)",
        "=OFFSET(A1, 0, 0, 1, 16385)",
    ];
    for (i, formula) in offset_ref_cases.iter().enumerate() {
        let res = FormulaEngine::set_formula_cell(&mut wb, 0, i, 4, formula);
        assert_eq!(
            res,
            CellValue::Error("#REF!".to_string()),
            "OFFSET `{formula}` should return #REF!, got `{res:?}`"
        );
    }
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 7, 4, "=OFFSET(A2, B1, 0)"),
        CellValue::Error("#VALUE!".to_string())
    );
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 8, 4, "=OFFSET(A2, B2, 0)"),
        CellValue::Error("#VALUE!".to_string())
    );
    // Geçerli OFFSET hâlâ çalışmalı
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 9, 4, "=OFFSET(A1, 1, 0)"),
        CellValue::Int(99)
    );

    // 3. MID / LEFT / RIGHT NaN ve Inf korumaları (0usize - 1 underflow panik olmamalı!)
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 0, 5, "=MID(\"a\", B1, 1)"),
        CellValue::Error("#VALUE!".to_string())
    );
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 1, 5, "=MID(\"a\", 1, B1)"),
        CellValue::Error("#VALUE!".to_string())
    );
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 2, 5, "=MID(\"a\", B2, 1)"),
        CellValue::Error("#VALUE!".to_string())
    );
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 3, 5, "=MID(\"a\", 1, B2)"),
        CellValue::Error("#VALUE!".to_string())
    );
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 4, 5, "=MID(\"abc\", 1e30, 1)"),
        CellValue::Text(String::new())
    );
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 5, 5, "=LEFT(\"abc\", B1)"),
        CellValue::Error("#VALUE!".to_string())
    );
    assert_eq!(
        FormulaEngine::set_formula_cell(&mut wb, 0, 6, 5, "=MID(\"Merhaba\", 4, 4)"),
        CellValue::Text("haba".to_string())
    );
}
