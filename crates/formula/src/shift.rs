//! Formül hücre başvurularını göreli/mutlak (`$A$1`, `$A1`, `A$1`, `A1`) kurallarına göre
//! kaydıran yardımcı modül (Doldurma Tutamacı, Ctrl+D / Ctrl+R, kopyala-yapıştır ve satır/sütun ekleme).

use rustexcel_core::{col_index_to_letters, letters_to_col_index};

/// Kanonik formüldeki göreli hücre başvurularını `(d_row, d_col)` kadar kaydırır.
/// `$` ile kilitlenmiş satır veya sütunlara dokunmaz; sınır dışına düşenleri `#REF!` yapar.
pub fn shift_formula_references(formula: &str, d_row: isize, d_col: isize) -> String {
    if !formula.starts_with('=') || (d_row == 0 && d_col == 0) {
        return formula.to_string();
    }

    let chars: Vec<char> = formula.chars().collect();
    let mut out = String::with_capacity(formula.len() + 8);
    let mut i = 0;
    let mut in_string = false;
    let mut in_quoted_sheet = false;

    while i < chars.len() {
        let ch = chars[i];
        if in_string {
            out.push(ch);
            if ch == '"' {
                if i + 1 < chars.len() && chars[i + 1] == '"' {
                    out.push('"');
                    i += 1;
                } else {
                    in_string = false;
                }
            }
            i += 1;
            continue;
        }
        if in_quoted_sheet {
            out.push(ch);
            if ch == '\'' {
                in_quoted_sheet = false;
            }
            i += 1;
            continue;
        }

        if ch == '"' {
            in_string = true;
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == '\'' {
            in_quoted_sheet = true;
            out.push(ch);
            i += 1;
            continue;
        }

        // Olası hücre başvurusu başlangıcı: harf veya '$'
        let prev_is_ident = i > 0
            && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_' || chars[i - 1] == '.');
        if !prev_is_ident && (ch == '$' || ch.is_ascii_alphabetic()) {
            if let Some((shifted, consumed)) = try_shift_single_ref(&chars[i..], d_row, d_col) {
                // Arkasından '(' geliyorsa fonksiyon adıdır (ör. LOG10(...)), dokunma!
                let after = i + consumed;
                let followed_by_paren = after < chars.len() && chars[after] == '(';
                let followed_by_bang = after < chars.len() && chars[after] == '!';
                let followed_by_ident = after < chars.len()
                    && (chars[after].is_alphanumeric() || chars[after] == '_');
                if !followed_by_paren && !followed_by_bang && !followed_by_ident {
                    out.push_str(&shifted);
                    i += consumed;
                    continue;
                }
            }
        }

        out.push(ch);
        i += 1;
    }

    out
}

/// F4 kısayolu için aktif formüldeki son hücre başvurusunun `$` kilidini döngüsel çevirir:
/// `A1` -> `$A$1` -> `A$1` -> `$A1` -> `A1`.
pub fn toggle_last_ref_absolute(formula: &str) -> String {
    if !formula.starts_with('=') {
        return formula.to_string();
    }
    let chars: Vec<char> = formula.chars().collect();
    let mut last_match: Option<(usize, usize, bool, String, bool, String)> = None;
    let mut i = 1;
    let mut in_string = false;
    while i < chars.len() {
        if chars[i] == '"' {
            in_string = !in_string;
            i += 1;
            continue;
        }
        if !in_string {
            let prev_is_ident =
                i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_' || chars[i - 1] == '.');
            if !prev_is_ident && (chars[i] == '$' || chars[i].is_ascii_alphabetic()) {
                if let Some((abs_c, col_s, abs_r, row_s, consumed)) = parse_ref_parts(&chars[i..]) {
                    let after = i + consumed;
                    let ok = after >= chars.len()
                        || (!chars[after].is_alphanumeric()
                            && chars[after] != '_'
                            && chars[after] != '('
                            && chars[after] != '!');
                    if ok {
                        last_match = Some((i, i + consumed, abs_c, col_s, abs_r, row_s));
                        i += consumed;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }

    let Some((start, end, abs_c, col_s, abs_r, row_s)) = last_match else {
        return formula.to_string();
    };
    let (nc, nr) = match (abs_c, abs_r) {
        (false, false) => (true, true),
        (true, true) => (false, true),
        (false, true) => (true, false),
        (true, false) => (false, false),
    };
    let mut out = String::with_capacity(formula.len() + 2);
    for ch in &chars[..start] {
        out.push(*ch);
    }
    if nc {
        out.push('$');
    }
    out.push_str(&col_s);
    if nr {
        out.push('$');
    }
    out.push_str(&row_s);
    for ch in &chars[end..] {
        out.push(*ch);
    }
    out
}

fn parse_ref_parts(slice: &[char]) -> Option<(bool, String, bool, String, usize)> {
    let mut k = 0;
    let abs_col = if slice.get(k) == Some(&'$') {
        k += 1;
        true
    } else {
        false
    };
    let col_start = k;
    while k < slice.len() && slice[k].is_ascii_alphabetic() {
        k += 1;
    }
    let col_len = k - col_start;
    if col_len == 0 || col_len > 3 {
        return None;
    }
    let col_str: String = slice[col_start..k].iter().collect();
    let _col_idx = letters_to_col_index(&col_str)?;

    let abs_row = if slice.get(k) == Some(&'$') {
        k += 1;
        true
    } else {
        false
    };
    let row_start = k;
    while k < slice.len() && slice[k].is_ascii_digit() {
        k += 1;
    }
    if k == row_start {
        return None;
    }
    let row_str: String = slice[row_start..k].iter().collect();
    let row_1: usize = row_str.parse().ok()?;
    if row_1 == 0 || row_1 > 1_048_576 {
        return None;
    }
    Some((abs_col, col_str, abs_row, row_str, k))
}

fn try_shift_single_ref(slice: &[char], d_row: isize, d_col: isize) -> Option<(String, usize)> {
    let (abs_col, col_str, abs_row, row_str, consumed) = parse_ref_parts(slice)?;
    let col_idx = letters_to_col_index(&col_str)? as isize;
    let row_idx = (row_str.parse::<usize>().ok()? - 1) as isize;

    let new_col = if abs_col { col_idx } else { col_idx + d_col };
    let new_row = if abs_row { row_idx } else { row_idx + d_row };

    if new_col < 0 || new_row < 0 || new_col >= 16_384 || new_row >= 1_048_576 {
        return Some(("#REF!".to_string(), consumed));
    }

    let mut res = String::with_capacity(consumed + 2);
    if abs_col {
        res.push('$');
    }
    res.push_str(&col_index_to_letters(new_col as usize));
    if abs_row {
        res.push('$');
    }
    res.push_str(&(new_row as usize + 1).to_string());
    Some((res, consumed))
}
