//! Excel formül sözdizimi çözümleyicisi (Recursive-Descent / Pratt Parser) ve AST.
//! Excel'in tam işleç önceliğini (`:` > tekli +/- > `%` > `^` > `* /` > `+ -` > `&` > karşılaştırma) uygular.

use anvilgrid_core::{letters_to_col_index, parse_a1_ref, EXCEL_MAX_COLS, EXCEL_MAX_ROWS};

use crate::lexer::{tokenize, Token};
use crate::locale::resolve_canonical_func_name;

#[derive(Clone, Debug, PartialEq)]
pub struct CellRef {
    pub sheet: Option<String>,
    pub row: usize,
    pub col: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RangeRef {
    pub sheet: Option<String>,
    /// İsteğe bağlı 3B bitiş sayfası (`Sayfa1:Sayfa3!B2` veya `'Ocak 2026':'Mart 2026'!C2:C5`).
    pub sheet_end: Option<String>,
    pub r0: usize,
    pub c0: usize,
    pub r1: usize,
    pub c1: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Pos,
    Percent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Concat,
    Eq,
    Neq,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Number(f64),
    String(String),
    Bool(bool),
    Error(String),
    Cell(CellRef),
    Range(RangeRef),
    /// Tanımlı Ad başvurusu (ör. `KDV_ORANI`, `SATISLAR`).
    Name(String),
    Unary(UnaryOp, Box<Expr>),
    Binary(BinaryOp, Box<Expr>, Box<Expr>),
    Call { name: String, args: Vec<Expr> },
}

/// Bir formülün bağımlı olduğu tekil hücreler ve aralıklar.
#[derive(Clone, Debug, Default)]
pub struct FormulaDeps {
    pub cells: Vec<CellRef>,
    pub ranges: Vec<RangeRef>,
    pub names: Vec<String>,
    pub is_volatile: bool,
    pub uses_subtotal: bool,
}

pub fn collect_dependencies(expr: &Expr, out: &mut FormulaDeps) {
    match expr {
        Expr::Cell(c) => out.cells.push(c.clone()),
        Expr::Range(r) => out.ranges.push(r.clone()),
        Expr::Name(n) => {
            out.names.push(n.clone());
            // Tanımlı adlar hücreye/aralığa işaret edebilir; doğrudan çağrılarda volatile kalsın
            out.is_volatile = true;
        }
        Expr::Unary(_, e) => collect_dependencies(e, out),
        Expr::Binary(_, l, r) => {
            collect_dependencies(l, out);
            collect_dependencies(r, out);
        }
        Expr::Call { name, args } => {
            if matches!(
                name.as_str(),
                "TODAY" | "NOW" | "RAND" | "RANDBETWEEN" | "INDIRECT" | "OFFSET"
            ) {
                out.is_volatile = true;
            }
            if name == "SUBTOTAL" {
                out.uses_subtotal = true;
            }
            for a in args {
                collect_dependencies(a, out);
            }
        }
        _ => {}
    }
}

/// G22: `Expr::Name` tanımlı adlarını `wb.defined_names` üzerinden gerçek hücre/aralık bağımlılıklarına
/// özyinelemeli (döngü korumalı) olarak açarak DAG ve denetim araçlarının doğru kenarlar kurmasını sağlar.
pub fn collect_dependencies_with_wb(
    expr: &Expr,
    wb: &anvilgrid_core::Workbook,
    out: &mut FormulaDeps,
) {
    let mut visited = std::collections::HashSet::new();
    collect_deps_recursive(expr, wb, out, &mut visited);
}

fn collect_deps_recursive(
    expr: &Expr,
    wb: &anvilgrid_core::Workbook,
    out: &mut FormulaDeps,
    visited_names: &mut std::collections::HashSet<String>,
) {
    match expr {
        Expr::Cell(c) => out.cells.push(c.clone()),
        Expr::Range(r) => out.ranges.push(r.clone()),
        Expr::Name(n) => {
            let key = n.trim().to_uppercase();
            out.names.push(key.clone());
            if visited_names.insert(key.clone()) {
                if let Some(target) = wb.defined_names.get(&key) {
                    let raw = if target.trim_start().starts_with('=') {
                        target.clone()
                    } else {
                        format!("={}", target)
                    };
                    let canon = crate::locale::normalize_to_canonical_en(&raw);
                    if let Ok(resolved_expr) = parse_formula(&canon) {
                        collect_deps_recursive(&resolved_expr, wb, out, visited_names);
                    }
                }
                visited_names.remove(&key);
            }
        }
        Expr::Unary(_, e) => collect_deps_recursive(e, wb, out, visited_names),
        Expr::Binary(_, l, r) => {
            collect_deps_recursive(l, wb, out, visited_names);
            collect_deps_recursive(r, wb, out, visited_names);
        }
        Expr::Call { name, args } => {
            if matches!(
                name.as_str(),
                "TODAY" | "NOW" | "RAND" | "RANDBETWEEN" | "INDIRECT" | "OFFSET"
            ) {
                out.is_volatile = true;
            }
            if name == "SUBTOTAL" {
                out.uses_subtotal = true;
            }
            // Statik literal INDIRECT("A1") / INDIRECT("Sayfa2!A1:B5") hedeflerini DAG kenarlarına ekle
            if name == "INDIRECT" {
                let a1_ok = match args.get(1) {
                    None => true,
                    Some(Expr::Bool(b)) => *b,
                    Some(Expr::Number(n)) => *n != 0.0,
                    _ => false,
                };
                if a1_ok {
                    if let Some(Expr::String(ref_txt)) = args.first() {
                        let trimmed = ref_txt.trim();
                        if !trimmed.is_empty() {
                            let canon = crate::locale::normalize_to_canonical_en(&format!("={}", trimmed));
                            if let Ok(target_expr) = parse_formula(&canon) {
                                if matches!(target_expr, Expr::Cell(_) | Expr::Range(_) | Expr::Name(_)) {
                                    collect_deps_recursive(&target_expr, wb, out, visited_names);
                                }
                            }
                        }
                    }
                }
            }
            // Statik sabit ofsetli OFFSET(ref, dr, dc[, h, w]) hedefini DAG kenarlarına ekle
            if name == "OFFSET" && args.len() >= 3 {
                let lit_i64 = |e: &Expr| -> Option<i64> {
                    let v = match e {
                        Expr::Number(n) => *n,
                        Expr::Unary(UnaryOp::Neg, inner) => match inner.as_ref() {
                            Expr::Number(n) => -*n,
                            _ => return None,
                        },
                        Expr::Unary(UnaryOp::Pos, inner) => match inner.as_ref() {
                            Expr::Number(n) => *n,
                            _ => return None,
                        },
                        _ => return None,
                    };
                    if !v.is_finite() {
                        return None;
                    }
                    let t = v.trunc();
                    if t < -(EXCEL_MAX_ROWS as f64) || t > (EXCEL_MAX_ROWS as f64) {
                        return None;
                    }
                    Some(t as i64)
                };
                if let (Some(dr), Some(dc)) = (lit_i64(&args[1]), lit_i64(&args[2])) {
                    let base = match &args[0] {
                        Expr::Cell(c) => Some((c.sheet.clone(), c.row, c.col, 1usize, 1usize)),
                        Expr::Range(r)
                            if r.sheet_end.is_none()
                                && r.r1 != usize::MAX
                                && r.c1 != usize::MAX
                                && r.r1 >= r.r0
                                && r.c1 >= r.c0 =>
                        {
                            Some((
                                r.sheet.clone(),
                                r.r0,
                                r.c0,
                                r.r1 - r.r0 + 1,
                                r.c1 - r.c0 + 1,
                            ))
                        }
                        _ => None,
                    };
                    if let Some((sh, r0, c0, bh, bw)) = base {
                        let opt_dim = |arg: Option<&Expr>, default_v: usize| -> Option<i64> {
                            match arg {
                                None => Some(default_v as i64),
                                Some(Expr::String(s)) if s.is_empty() => Some(default_v as i64),
                                Some(e) => lit_i64(e),
                            }
                        };
                        if let (Some(h_i), Some(w_i)) =
                            (opt_dim(args.get(3), bh), opt_dim(args.get(4), bw))
                        {
                            if let (Some(nr0_i), Some(nc0_i)) = (
                                (r0 as i64).checked_add(dr),
                                (c0 as i64).checked_add(dc),
                            ) {
                                if nr0_i >= 0
                                    && nc0_i >= 0
                                    && h_i > 0
                                    && w_i > 0
                                    && (nr0_i as usize) < EXCEL_MAX_ROWS
                                    && (nc0_i as usize) < EXCEL_MAX_COLS
                                {
                                    let nr0 = nr0_i as usize;
                                    let nc0 = nc0_i as usize;
                                    let h = h_i as usize;
                                    let w = w_i as usize;
                                    if let (Some(r1), Some(c1)) = (
                                        nr0.checked_add(h).and_then(|v| v.checked_sub(1)),
                                        nc0.checked_add(w).and_then(|v| v.checked_sub(1)),
                                    ) {
                                        if r1 < EXCEL_MAX_ROWS && c1 < EXCEL_MAX_COLS {
                                            if h == 1 && w == 1 {
                                                out.cells.push(CellRef {
                                                    sheet: sh,
                                                    row: nr0,
                                                    col: nc0,
                                                });
                                            } else {
                                                out.ranges.push(RangeRef {
                                                    sheet: sh,
                                                    sheet_end: None,
                                                    r0: nr0,
                                                    c0: nc0,
                                                    r1,
                                                    c1,
                                                });
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            for a in args {
                collect_deps_recursive(a, wb, out, visited_names);
            }
        }
        _ => {}
    }
}

const MAX_PARSE_DEPTH: usize = 128;

pub fn parse_formula(canonical_en: &str) -> Result<Expr, String> {
    let tokens = tokenize(canonical_en)?;
    let mut parser = Parser {
        tokens,
        pos: 0,
        depth: 0,
    };
    let expr = parser.parse_comparison()?;
    if parser.peek() != &Token::Eof {
        return Err(format!("Beklenmeyen ifade sonu: {:?}", parser.peek()));
    }
    Ok(expr)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
}

impl Parser {
    fn enter_depth(&mut self) -> Result<(), String> {
        if self.depth >= MAX_PARSE_DEPTH {
            return Err("Formül iç içe derinlik sınırı aşıldı".to_string());
        }
        self.depth += 1;
        Ok(())
    }

    fn leave_depth(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }
    fn peek(&self) -> &Token {
        self.tokens.get(self.pos).unwrap_or(&Token::Eof)
    }

    fn advance(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.pos < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn parse_comparison(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_concat()?;
        let mut ops = 0usize;
        loop {
            let op = match self.peek() {
                Token::Eq => BinaryOp::Eq,
                Token::Neq => BinaryOp::Neq,
                Token::Lt => BinaryOp::Lt,
                Token::Le => BinaryOp::Le,
                Token::Gt => BinaryOp::Gt,
                Token::Ge => BinaryOp::Ge,
                _ => break,
            };
            self.advance();
            if let Err(e) = self.enter_depth() {
                self.depth = self.depth.saturating_sub(ops);
                return Err(e);
            }
            ops += 1;
            let right = match self.parse_concat() {
                Ok(r) => r,
                Err(e) => {
                    self.depth = self.depth.saturating_sub(ops);
                    return Err(e);
                }
            };
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        self.depth = self.depth.saturating_sub(ops);
        Ok(left)
    }

    fn parse_concat(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_add_sub()?;
        let mut ops = 0usize;
        while self.peek() == &Token::Ampersand {
            self.advance();
            if let Err(e) = self.enter_depth() {
                self.depth = self.depth.saturating_sub(ops);
                return Err(e);
            }
            ops += 1;
            let right = match self.parse_add_sub() {
                Ok(r) => r,
                Err(e) => {
                    self.depth = self.depth.saturating_sub(ops);
                    return Err(e);
                }
            };
            left = Expr::Binary(BinaryOp::Concat, Box::new(left), Box::new(right));
        }
        self.depth = self.depth.saturating_sub(ops);
        Ok(left)
    }

    fn parse_add_sub(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_mul_div()?;
        let mut ops = 0usize;
        loop {
            let op = match self.peek() {
                Token::Plus => BinaryOp::Add,
                Token::Minus => BinaryOp::Sub,
                _ => break,
            };
            self.advance();
            if let Err(e) = self.enter_depth() {
                self.depth = self.depth.saturating_sub(ops);
                return Err(e);
            }
            ops += 1;
            let right = match self.parse_mul_div() {
                Ok(r) => r,
                Err(e) => {
                    self.depth = self.depth.saturating_sub(ops);
                    return Err(e);
                }
            };
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        self.depth = self.depth.saturating_sub(ops);
        Ok(left)
    }

    fn parse_mul_div(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_power()?;
        let mut ops = 0usize;
        loop {
            let op = match self.peek() {
                Token::Star => BinaryOp::Mul,
                Token::Slash => BinaryOp::Div,
                _ => break,
            };
            self.advance();
            if let Err(e) = self.enter_depth() {
                self.depth = self.depth.saturating_sub(ops);
                return Err(e);
            }
            ops += 1;
            let right = match self.parse_power() {
                Ok(r) => r,
                Err(e) => {
                    self.depth = self.depth.saturating_sub(ops);
                    return Err(e);
                }
            };
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        self.depth = self.depth.saturating_sub(ops);
        Ok(left)
    }

    fn parse_power(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_unary()?;
        let mut ops = 0usize;
        while self.peek() == &Token::Caret {
            self.advance();
            if let Err(e) = self.enter_depth() {
                self.depth = self.depth.saturating_sub(ops);
                return Err(e);
            }
            ops += 1;
            let right = match self.parse_unary() {
                Ok(r) => r,
                Err(e) => {
                    self.depth = self.depth.saturating_sub(ops);
                    return Err(e);
                }
            };
            left = Expr::Binary(BinaryOp::Pow, Box::new(left), Box::new(right));
        }
        self.depth = self.depth.saturating_sub(ops);
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expr, String> {
        match self.peek() {
            Token::Minus => {
                self.advance();
                self.enter_depth()?;
                let inner = self.parse_unary();
                self.leave_depth();
                Ok(Expr::Unary(UnaryOp::Neg, Box::new(inner?)))
            }
            Token::Plus => {
                self.advance();
                self.enter_depth()?;
                let inner = self.parse_unary();
                self.leave_depth();
                Ok(Expr::Unary(UnaryOp::Pos, Box::new(inner?)))
            }
            _ => self.parse_postfix(),
        }
    }

    fn parse_postfix(&mut self) -> Result<Expr, String> {
        let mut expr = self.parse_primary()?;
        let mut ops = 0usize;
        while self.peek() == &Token::Percent {
            self.advance();
            if let Err(e) = self.enter_depth() {
                self.depth = self.depth.saturating_sub(ops);
                return Err(e);
            }
            ops += 1;
            expr = Expr::Unary(UnaryOp::Percent, Box::new(expr));
        }
        self.depth = self.depth.saturating_sub(ops);
        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<Expr, String> {
        match self.advance() {
            Token::Number(n) => {
                // Tam satır aralığı desteği: `1:1`, `2:5` (MS Excel satır aralığı)
                if self.peek() == &Token::Colon && n.fract() == 0.0 && n >= 1.0 && n <= 1_048_576.0 {
                    let saved = self.pos;
                    self.advance();
                    if let Token::Number(m) = self.peek().clone() {
                        if m.fract() == 0.0 && m >= 1.0 && m <= 1_048_576.0 {
                            self.advance();
                            let r0 = (n as usize) - 1;
                            let r1 = (m as usize) - 1;
                            return Ok(Expr::Range(RangeRef {
                                sheet: None,
                                sheet_end: None,
                                r0: r0.min(r1),
                                c0: 0,
                                r1: r0.max(r1),
                                c1: usize::MAX,
                            }));
                        }
                    }
                    self.pos = saved;
                }
                Ok(Expr::Number(n))
            }
            Token::String(s) => Ok(Expr::String(s)),
            Token::Bool(b) => Ok(Expr::Bool(b)),
            Token::Error(e) => Ok(Expr::Error(e)),
            Token::LParen => {
                self.enter_depth()?;
                let inner = self.parse_comparison();
                self.leave_depth();
                let inner = inner?;
                if self.advance() != Token::RParen {
                    return Err("Kapanmamış parantez ')'".to_string());
                }
                Ok(inner)
            }
            Token::Ident(ident) => {
                // Fonksiyon çağrısı mı?
                if self.peek() == &Token::LParen {
                    self.advance();
                    self.enter_depth()?;
                    let mut args = Vec::new();
                    if self.peek() != &Token::RParen {
                        loop {
                            if self.peek() == &Token::Comma || self.peek() == &Token::RParen {
                                // Boş argüman (ör. IF(A1>0, , 0) veya IF(A1>0, 1, ))
                                args.push(Expr::String(String::new()));
                            } else {
                                match self.parse_comparison() {
                                    Ok(arg) => args.push(arg),
                                    Err(e) => {
                                        self.leave_depth();
                                        return Err(e);
                                    }
                                }
                            }
                            if self.peek() == &Token::Comma {
                                self.advance();
                            } else {
                                break;
                            }
                        }
                    }
                    self.leave_depth();
                    if self.advance() != Token::RParen {
                        return Err(format!("'{}' çağrısında ')' eksik", ident));
                    }
                    let canonical = resolve_canonical_func_name(&ident);
                    return Ok(Expr::Call {
                        name: canonical,
                        args,
                    });
                }

                // Aralık başvurusu mu? (`A1:B10`, `A:A`, `$1:$3`, `Sayfa2!1:3`, `Sayfa2!A1:B20`, `Sayfa1:Sayfa3!B2`, `Sayfa1:Sayfa3!C2:C5`)
                if self.peek() == &Token::Colon {
                    self.advance();
                    let rhs_tok = self.advance();
                    let rhs_ident_opt = match rhs_tok {
                        Token::Ident(s) => Some(s),
                        Token::Number(m)
                            if m.fract() == 0.0 && m >= 1.0 && m <= 1_048_576.0 =>
                        {
                            Some((m as usize).to_string())
                        }
                        _ => None,
                    };
                    if let Some(rhs_ident) = rhs_ident_opt {
                        // 3B sayfa aralığı: `Sayfa1` `:` `Sayfa3!B2` veya `Ocak` `:` `'Mart 2026'!C2` (+ isteğe bağlı `:C5`)
                        if !ident.contains('!') && rhs_ident.contains('!') {
                            let sheet_start = unquote_sheet_name(&ident);
                            let (sheet_end_opt, coord_a) = split_sheet_prefix(&rhs_ident);
                            let sheet_end = sheet_end_opt.ok_or_else(|| {
                                format!("Geçersiz 3B sayfa aralığı: {}:{}", ident, rhs_ident)
                            })?;
                            if self.peek() == &Token::Colon {
                                self.advance();
                                let end_tok = self.advance();
                                let coord_b_opt = match end_tok {
                                    Token::Ident(s) => Some(s),
                                    Token::Number(m)
                                        if m.fract() == 0.0 && m >= 1.0 && m <= 1_048_576.0 =>
                                    {
                                        Some((m as usize).to_string())
                                    }
                                    _ => None,
                                };
                                if let Some(coord_b) = coord_b_opt {
                                    if let Some(mut range) = parse_coord_range(coord_a, &coord_b) {
                                        range.sheet = Some(sheet_start);
                                        range.sheet_end = Some(sheet_end);
                                        return Ok(Expr::Range(range));
                                    }
                                }
                                return Err(format!("Geçersiz 3B aralık: {}:{}", ident, rhs_ident));
                            }
                            let clean_a = coord_a.replace('$', "");
                            if let Some((r, c)) = parse_a1_ref(&clean_a) {
                                return Ok(Expr::Range(RangeRef {
                                    sheet: Some(sheet_start),
                                    sheet_end: Some(sheet_end),
                                    r0: r,
                                    c0: c,
                                    r1: r,
                                    c1: c,
                                }));
                            }
                            return Err(format!("Geçersiz 3B hücre başvurusu: {}:{}", ident, rhs_ident));
                        }

                        if let Some(range) = parse_range_tokens(&ident, &rhs_ident) {
                            return Ok(Expr::Range(range));
                        }
                    }
                    return Err(format!("Geçersiz aralık: {}", ident));
                }

                // Tırnaklı 3B tekil hücre başvurusu (`'Ocak 2026':'Mart 2026'!B2` veya `'Ocak 2026:Mart 2026'!B2`)
                if let (Some(sh_start), Some(sh_end), coord) = split_sheet_prefix_3d(&ident) {
                    let clean = coord.replace('$', "");
                    if let Some((r, c)) = parse_a1_ref(&clean) {
                        return Ok(Expr::Range(RangeRef {
                            sheet: Some(sh_start),
                            sheet_end: Some(sh_end),
                            r0: r,
                            c0: c,
                            r1: r,
                            c1: c,
                        }));
                    }
                    return Err(format!("Geçersiz 3B hücre başvurusu: {}", ident));
                }

                // Tekil hücre başvurusu (`$A$1`, `Sayfa2!B5`)
                if let Some(cell_ref) = parse_cell_token(&ident) {
                    return Ok(Expr::Cell(cell_ref));
                }

                // Tanımlı Ad (Ad Yöneticisi) olabilir — değerlendiricide çözülür (yoksa #NAME?)
                Ok(Expr::Name(ident))
            }
            other => Err(format!("Beklenmeyen ifade: {:?}", other)),
        }
    }
}

fn unquote_sheet_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2 {
        trimmed[1..trimmed.len() - 1].replace("''", "'")
    } else {
        trimmed.to_string()
    }
}

/// `'Ocak 2026':'Mart 2026'`, `'Ocak 2026:Mart 2026'`, `'Ocak 2026':Mart`, `Ocak:Mart`, `'Sayfa 2'` veya `Sayfa2`
/// biçimindeki sayfa önekini `(başlangıç_sayfa, isteğe_bağlı_bitiş_sayfa)` olarak ayrıştırır.
fn parse_sheet_spec(sheet_part: &str) -> (String, Option<String>) {
    let chars: Vec<char> = sheet_part.chars().collect();
    if chars.is_empty() {
        return (String::new(), None);
    }
    if chars[0] == '\'' {
        let mut i = 1usize;
        let mut first = String::new();
        while i < chars.len() {
            if chars[i] == '\'' {
                if i + 1 < chars.len() && chars[i + 1] == '\'' {
                    first.push('\'');
                    i += 2;
                } else {
                    i += 1;
                    break;
                }
            } else {
                first.push(chars[i]);
                i += 1;
            }
        }
        if i < chars.len() && chars[i] == ':' {
            let rest: String = chars[i + 1..].iter().collect();
            let second = unquote_sheet_name(&rest);
            return (first, Some(second));
        }
        if let Some((a, b)) = first.split_once(':') {
            return (a.to_string(), Some(b.to_string()));
        }
        return (first, None);
    }
    if let Some((a, b)) = sheet_part.split_once(':') {
        return (unquote_sheet_name(a), Some(unquote_sheet_name(b)));
    }
    (sheet_part.to_string(), None)
}

fn split_sheet_prefix_3d(raw: &str) -> (Option<String>, Option<String>, &str) {
    if let Some(bang) = raw.rfind('!') {
        let sheet_part = &raw[..bang];
        let (start, end) = parse_sheet_spec(sheet_part);
        (Some(start), end, &raw[bang + 1..])
    } else {
        (None, None, raw)
    }
}

fn split_sheet_prefix(raw: &str) -> (Option<String>, &str) {
    if let Some(bang) = raw.rfind('!') {
        let sheet_part = &raw[..bang];
        let clean = unquote_sheet_name(sheet_part);
        (Some(clean), &raw[bang + 1..])
    } else {
        (None, raw)
    }
}

pub fn parse_cell_token(raw: &str) -> Option<CellRef> {
    let (sheet, coord) = split_sheet_prefix(raw);
    let clean = coord.replace('$', "");
    let (row, col) = parse_a1_ref(&clean)?;
    Some(CellRef { sheet, row, col })
}

fn parse_coord_range(a: &str, b: &str) -> Option<RangeRef> {
    let clean_a = a.replace('$', "");
    let clean_b = b.replace('$', "");

    // Tam sütun aralığı: A:A veya B:D
    if let (Some(c0), Some(c1)) = (letters_to_col_index(&clean_a), letters_to_col_index(&clean_b)) {
        return Some(RangeRef {
            sheet: None,
            sheet_end: None,
            r0: 0,
            c0: c0.min(c1),
            r1: usize::MAX, // değerlendirici sayfanın gerçek row_count'ına kırpar!
            c1: c0.max(c1),
        });
    }

    // Tam satır aralığı: $1:$3, Sayfa2!1:3, 'Sayfa 2'!$2:$5
    if !clean_a.is_empty()
        && !clean_b.is_empty()
        && clean_a.bytes().all(|b| b.is_ascii_digit())
        && clean_b.bytes().all(|b| b.is_ascii_digit())
    {
        if let (Ok(ra1), Ok(rb1)) = (clean_a.parse::<usize>(), clean_b.parse::<usize>()) {
            if (1..=1_048_576).contains(&ra1) && (1..=1_048_576).contains(&rb1) {
                let r0 = ra1 - 1;
                let r1 = rb1 - 1;
                return Some(RangeRef {
                    sheet: None,
                    sheet_end: None,
                    r0: r0.min(r1),
                    c0: 0,
                    r1: r0.max(r1),
                    c1: usize::MAX,
                });
            }
        }
    }

    let (r0, c0) = parse_a1_ref(&clean_a)?;
    let (r1, c1) = parse_a1_ref(&clean_b)?;
    Some(RangeRef {
        sheet: None,
        sheet_end: None,
        r0: r0.min(r1),
        c0: c0.min(c1),
        r1: r0.max(r1),
        c1: c0.max(c1),
    })
}

fn parse_range_tokens(lhs: &str, rhs: &str) -> Option<RangeRef> {
    let (sheet_l, sheet_end_l, a) = split_sheet_prefix_3d(lhs);
    let (sheet_r, sheet_end_r, b) = split_sheet_prefix_3d(rhs);
    let mut range = parse_coord_range(a, b)?;
    range.sheet = sheet_l.or(sheet_r);
    range.sheet_end = sheet_end_l.or(sheet_end_r);
    Some(range)
}
