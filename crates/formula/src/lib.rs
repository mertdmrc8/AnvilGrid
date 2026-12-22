//! `rustexcel-formula`: Çift dilli (Türkçe ↔ İngilizce) Excel formül motoru ve artımlı DAG.

pub mod audit;
pub mod engine;
pub mod eval;
pub mod lexer;
pub mod locale;
pub mod parser;
pub mod shift;

pub use audit::{audit_sheet_errors, goal_seek, trace_dependents, trace_precedents};
pub use engine::{FormulaEngine, RecalcReport};
pub use eval::{eval_expr, EvalCtx, Val};
pub use locale::{
    autocomplete_functions, display_func_name, format_formula_for_display,
    normalize_to_canonical_en, resolve_canonical_func_name, FuncMeta, FUNCTION_CATALOG,
};
pub use parser::{collect_dependencies, parse_formula, CellRef, Expr, FormulaDeps, RangeRef};
pub use shift::{shift_formula_references, toggle_last_ref_absolute};
