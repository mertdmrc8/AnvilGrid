//! `FormulaEngine` seam testleri: 70+ çift dilli (TR↔EN) Excel işlevi, artımlı DAG,
//! döngü koruması (`#CYCLE!`), sayfalar arası başvuru, filtre uyumlu `ALTTOPLAM`/`SUBTOTAL`
//! ve göreli/mutlak referans kaydırma.

use ahash::AHashSet;
use rustexcel_core::{CellValue, ColumnFilterRule, Sheet, Workbook};
use rustexcel_formula::{
    autocomplete_functions, format_formula_for_display, normalize_to_canonical_en,
    shift_formula_references, toggle_last_ref_absolute, FormulaEngine,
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
    use rustexcel_formula::{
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
