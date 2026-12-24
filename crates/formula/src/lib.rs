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
    FormulaRefItem, OmittedSumWarning, PrecedentDetail, RootCauseErrorGroup, AUDITED_ERROR_TYPES,
};
pub use engine::{FormulaEngine, RecalcReport};
pub use eval::{eval_expr, EvalCtx, Val};
pub use locale::{
    autocomplete_functions, display_func_name, format_formula_for_display, normalize_tr_search,
    normalize_to_canonical_en, resolve_canonical_func_name, FuncMeta, FUNCTION_CATALOG,
};
pub use parser::{
    collect_dependencies, collect_dependencies_with_wb, parse_formula, CellRef, Expr, FormulaDeps,
    RangeRef,
};
pub use shift::{
    eq_sheet_name_tr_shift, extract_formula_ref_highlights, format_sheet_prefix,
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
