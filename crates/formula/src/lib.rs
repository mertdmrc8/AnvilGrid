//! `anvilgrid-formula`: Çift dilli (Türkçe ↔ İngilizce) Excel formül motoru ve artımlı DAG.

pub mod audit;
pub mod engine;
pub mod eval;
pub mod lexer;
pub mod locale;
pub mod parser;
pub mod shift;

pub use audit::{
    audit_omitted_adjacent_sum_cells, audit_sheet_errors, audit_workbook_error_groups,
    build_formula_eval_trace, build_formula_eval_trace_with_precision, error_code_description_tr,
    evaluate_cf_formula_canonical, evaluate_cf_formula_for_cell, goal_seek, normalize_cf_formula,
    trace_dependents, trace_precedents, trace_precedents_detailed, FormulaEvalTrace,
    FormulaRefItem, OmittedSumWarning, PrecedentDetail, PreparedCfFormula, RootCauseErrorGroup,
    AUDITED_ERROR_TYPES,
};
pub use engine::{FormulaEngine, RecalcReport};
pub use eval::{eval_expr, EvalCtx, Val};
pub use locale::{
    autocomplete_functions, display_func_name, format_formula_for_display, normalize_tr_search,
    normalize_to_canonical_en, resolve_canonical_func_name, strip_xl_func_prefixes, FuncMeta,
    FUNCTION_CATALOG,
};
pub use parser::{
    collect_dependencies, collect_dependencies_with_wb, parse_formula, CellRef, Expr, FormulaDeps,
    RangeRef,
};
pub use shift::{
    eq_sheet_name_tr_shift, extract_formula_ref_highlights,
    extract_formula_ref_highlights_for_sheet, format_sheet_prefix,
    qualify_unqualified_refs_for_sheet, redirect_formulas_on_cell_map, redirect_formulas_on_move,
    rewrite_formula_on_cols_deleted, rewrite_formula_on_cols_inserted,
    rewrite_formula_on_rows_deleted, rewrite_formula_on_rows_inserted,
    rewrite_formula_on_sheet_delete, rewrite_formula_on_sheet_rename,
    rewrite_formulas_on_sheet_delete, rewrite_formulas_on_sheet_rename,
    rewrite_sheet_formulas_on_cols_deleted, rewrite_sheet_formulas_on_cols_inserted,
    rewrite_sheet_formulas_on_rows_deleted, rewrite_sheet_formulas_on_rows_inserted,
    rewrite_workbook_formulas_on_cols_deleted, rewrite_workbook_formulas_on_cols_inserted,
    rewrite_workbook_formulas_on_rows_deleted, rewrite_workbook_formulas_on_rows_inserted,
    shift_formula_references, toggle_last_ref_absolute,
};

#[cfg(test)]
mod stage_a_tests {
    use super::*;
    use anvilgrid_core::{CellValue, Sheet, Workbook};

    #[test]
    fn test_stage_a_dag_scaling_no_quadratic_explosion() {
        let mut wb = Workbook::new_empty();
        wb.sheets[0] = Sheet::new("Scale");
        let n = 4_000usize;
        wb.sheets[0].ensure_dimensions(n, 3);
        wb.sheets[0].formulas.insert((0, 0), "=1".to_string());
        for r in 1..n {
            wb.sheets[0]
                .formulas
                .insert((r as u32, 0), format!("=A{}+1", r));
        }
        // Cumulative sums over formula column A: would produce 4000*4001/2 = 8M edges without overflow guard!
        for r in 0..n {
            wb.sheets[0]
                .formulas
                .insert((r as u32, 1), format!("=SUM($A$1:A{})", r + 1));
        }
        wb.bump_formula_version();
        let t0 = std::time::Instant::now();
        let rep = FormulaEngine::recalculate_all(&mut wb);
        let elapsed = t0.elapsed();
        assert_eq!(rep.evaluated_cells, n * 2);
        // Sum of 1..=4000 = 4000 * 4001 / 2 = 8_002_000
        assert_eq!(
            wb.sheets[0].get_cell(n - 1, 1, &wb.string_pool),
            CellValue::Int((n * (n + 1) / 2) as i64)
        );
        assert!(
            elapsed.as_secs() < 5,
            "4,000 cumulative formula recalc took too long: {:?}",
            elapsed
        );
    }

    #[test]
    fn test_stage_a_broadcast_oom_guard_and_spill_blocked_anchors() {
        let mut wb = Workbook::new_empty();
        wb.sheets[0].ensure_dimensions(10, 10);

        // 1000x1 + 1x1000 = 1,000,000 cells > 250,000 broadcast cap inside eval_matrix -> #NUM! (no OOM!)
        let v = FormulaEngine::set_formula_cell(
            &mut wb,
            0,
            0,
            0,
            "=SORT(SEQUENCE(1000,1)+SEQUENCE(1,1000))",
        );
        assert_eq!(v, CellValue::Error("#NUM!".to_string()));

        // Spill blocked anchor tracking: B2 blocks B1=SEQUENCE(3)
        wb.sheets[0].set_cell_raw(1, 1, CellValue::Int(999), &mut wb.string_pool);
        let sp = FormulaEngine::set_formula_cell(&mut wb, 0, 0, 1, "=SEQUENCE(3)");
        assert_eq!(sp, CellValue::Error("#SPILL!".to_string()));
        assert!(wb.sheets[0].spill_blocked_anchors.contains(&(0, 1)));

        // Clearing B2 unblocks B1 via spill_blocked_anchors without scanning all formulas
        wb.sheets[0].set_cell_raw(1, 1, CellValue::Empty, &mut wb.string_pool);
        FormulaEngine::recalculate_from(&mut wb, 0, 1, 1);
        assert!(!wb.sheets[0].spill_blocked_anchors.contains(&(0, 1)));
        assert_eq!(wb.sheets[0].get_cell(0, 1, &wb.string_pool), CellValue::Int(1));
        assert_eq!(wb.sheets[0].get_cell(1, 1, &wb.string_pool), CellValue::Int(2));
        assert_eq!(wb.sheets[0].get_cell(2, 1, &wb.string_pool), CellValue::Int(3));
    }

    #[test]
    fn test_stage_a_goal_seek_and_cross_sheet_highlights() {
        let mut wb = Workbook::new_empty();
        wb.sheets[0].set_cell_raw(0, 0, CellValue::Float(2.0), &mut wb.string_pool);
        FormulaEngine::set_formula_cell(&mut wb, 0, 0, 1, "=A1*A1+2*A1");
        // Solve x^2 + 2x = 35 -> x = 5
        let (sol, _iters) = goal_seek(&mut wb, 0, 0, 1, 35.0, 0, 0).expect("goal_seek converged");
        assert!((sol - 5.0).abs() < 1e-4, "Expected x=5, got {sol}");

        // Cross-sheet formula highlights
        let f = "=SUM(A1:B2)+Sayfa2!C3:D4+'Satış 2026'!E5";
        let on_s1 = extract_formula_ref_highlights_for_sheet(f, "Sayfa1", "Sayfa1");
        assert_eq!(on_s1, vec![(0, 0, 1, 1)]);
        let on_s2 = extract_formula_ref_highlights_for_sheet(f, "Sayfa1", "Sayfa2");
        assert_eq!(on_s2, vec![(2, 2, 3, 3)]);
        let on_s3 = extract_formula_ref_highlights_for_sheet(f, "Sayfa1", "Satış 2026");
        assert_eq!(on_s3, vec![(4, 4, 4, 4)]);
    }
}
