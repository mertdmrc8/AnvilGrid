//! Formül hücre başvurularını göreli/mutlak (`$A$1`, `$A1`, `A$1`, `A1`) kurallarına göre
//! kaydıran yardımcı modül (Doldurma Tutamacı, Ctrl+D / Ctrl+R, kopyala-yapıştır ve satır/sütun ekleme).

use anvilgrid_core::{col_index_to_letters, letters_to_col_index};

const EXCEL_MAX_ROWS: usize = 1_048_576;
const EXCEL_MAX_COLS: usize = 16_384;
const EXCEL_MAX_ROW_IDX: usize = EXCEL_MAX_ROWS - 1;
const EXCEL_MAX_COL_IDX: usize = EXCEL_MAX_COLS - 1;

/// Kanonik formüldeki göreli hücre başvurularını (`A1`, `$A1`, `A$1`) ve tam sütun/satır
/// aralıklarını (`A:B`, `$A:B`, `2:5`, `$2:5`) `(d_row, d_col)` kadar kaydırır.
/// `$` ile kilitlenmiş satır/sütunlara ve 3B/tırnaklı sayfa öneklerine (`S1:S3!`, `'Sayfa 1'!`)
/// dokunmaz; sınır dışına düşenleri `#REF!` yapar.
pub fn shift_formula_references(formula: &str, d_row: isize, d_col: isize) -> String {
    if !formula.starts_with('=') || (d_row == 0 && d_col == 0) {
        return formula.to_string();
    }

    let chars: Vec<char> = formula.chars().collect();
    let mut out = String::with_capacity(formula.len() + 8);
    let mut i = 0;
    let mut in_string = false;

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

        if ch == '"' {
            in_string = true;
            out.push(ch);
            i += 1;
            continue;
        }

        // Sayfa öneklerini (3B `S1:S3!`, tırnaklı `'Sayfa 1'!`, `'S 1':'S 3'!` dahil) aynen koru;
        // ardından gelen hücre/aralık başvurusu bir sonraki adımda kaydırılır.
        if let Some((raw_prefix, _s1, _s2, consumed)) = try_parse_sheet_prefix_at(&chars, i) {
            out.push_str(&raw_prefix);
            i += consumed;
            continue;
        }

        // Tek tırnaklı ancak '!' içermeyen parça varsa güvenli kopyala
        if ch == '\'' {
            out.push(ch);
            i += 1;
            while i < chars.len() {
                let c = chars[i];
                out.push(c);
                i += 1;
                if c == '\'' {
                    if i < chars.len() && chars[i] == '\'' {
                        out.push('\'');
                        i += 1;
                    } else {
                        break;
                    }
                }
            }
            continue;
        }

        // Olası hücre / tam sütun / tam satır başvurusu başlangıcı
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
            if let Some((shifted, consumed)) = try_shift_full_col_range(&chars[i..], d_col) {
                let after = i + consumed;
                let bad_after = after < chars.len()
                    && (chars[after].is_alphanumeric()
                        || matches!(chars[after], '_' | '(' | '!' | '.'));
                if !bad_after {
                    out.push_str(&shifted);
                    i += consumed;
                    continue;
                }
            }
        }
        if !prev_is_ident && (ch == '$' || ch.is_ascii_digit()) {
            if let Some((shifted, consumed)) = try_shift_full_row_range(&chars[i..], d_row) {
                let after = i + consumed;
                let bad_after = after < chars.len()
                    && (chars[after].is_alphanumeric()
                        || matches!(chars[after], '_' | '(' | '!' | '.'));
                if !bad_after {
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

/// Tam sütun aralığını (`A:A`, `$B:$D`) ayrıştırır: `(abs1, c1, abs2, c2, consumed)`.
fn parse_full_col_range_parts(slice: &[char]) -> Option<(bool, usize, bool, usize, usize)> {
    let mut k = 0usize;
    let abs1 = if slice.get(k) == Some(&'$') {
        k += 1;
        true
    } else {
        false
    };
    let c1_start = k;
    while k < slice.len() && slice[k].is_ascii_alphabetic() {
        k += 1;
    }
    let c1_len = k - c1_start;
    if c1_len == 0 || c1_len > 3 {
        return None;
    }
    if slice.get(k) != Some(&':') {
        return None;
    }
    let c1_str: String = slice[c1_start..k].iter().collect();
    let c1_idx = letters_to_col_index(&c1_str)?;
    if c1_idx >= EXCEL_MAX_COLS {
        return None;
    }
    k += 1; // ':'

    let abs2 = if slice.get(k) == Some(&'$') {
        k += 1;
        true
    } else {
        false
    };
    let c2_start = k;
    while k < slice.len() && slice[k].is_ascii_alphabetic() {
        k += 1;
    }
    let c2_len = k - c2_start;
    if c2_len == 0 || c2_len > 3 {
        return None;
    }
    let c2_str: String = slice[c2_start..k].iter().collect();
    let c2_idx = letters_to_col_index(&c2_str)?;
    if c2_idx >= EXCEL_MAX_COLS {
        return None;
    }
    Some((abs1, c1_idx, abs2, c2_idx, k))
}

/// Tam satır aralığını (`2:5`, `$1:$3`) ayrıştırır: `(abs1, r1, abs2, r2, consumed)` (0-tabanlı satırlar).
fn parse_full_row_range_parts(slice: &[char]) -> Option<(bool, usize, bool, usize, usize)> {
    let mut k = 0usize;
    let abs1 = if slice.get(k) == Some(&'$') {
        k += 1;
        true
    } else {
        false
    };
    let r1_start = k;
    while k < slice.len() && slice[k].is_ascii_digit() {
        k += 1;
    }
    if k == r1_start || slice.get(k) != Some(&':') {
        return None;
    }
    let r1_str: String = slice[r1_start..k].iter().collect();
    let r1_1: usize = r1_str.parse().ok()?;
    if r1_1 == 0 || r1_1 > EXCEL_MAX_ROWS {
        return None;
    }
    k += 1; // ':'

    let abs2 = if slice.get(k) == Some(&'$') {
        k += 1;
        true
    } else {
        false
    };
    let r2_start = k;
    while k < slice.len() && slice[k].is_ascii_digit() {
        k += 1;
    }
    if k == r2_start {
        return None;
    }
    let r2_str: String = slice[r2_start..k].iter().collect();
    let r2_1: usize = r2_str.parse().ok()?;
    if r2_1 == 0 || r2_1 > EXCEL_MAX_ROWS {
        return None;
    }
    Some((abs1, r1_1 - 1, abs2, r2_1 - 1, k))
}

fn fmt_full_col_range(abs1: bool, c1: usize, abs2: bool, c2: usize) -> String {
    let mut res = String::with_capacity(9);
    if abs1 {
        res.push('$');
    }
    res.push_str(&col_index_to_letters(c1));
    res.push(':');
    if abs2 {
        res.push('$');
    }
    res.push_str(&col_index_to_letters(c2));
    res
}

fn fmt_full_row_range(abs1: bool, r1: usize, abs2: bool, r2: usize) -> String {
    let mut res = String::with_capacity(18);
    if abs1 {
        res.push('$');
    }
    res.push_str(&(r1 + 1).to_string());
    res.push(':');
    if abs2 {
        res.push('$');
    }
    res.push_str(&(r2 + 1).to_string());
    res
}

fn try_shift_full_col_range(slice: &[char], d_col: isize) -> Option<(String, usize)> {
    let (abs1, c1_idx, abs2, c2_idx, k) = parse_full_col_range_parts(slice)?;
    let nc1 = if abs1 { c1_idx as isize } else { c1_idx as isize + d_col };
    let nc2 = if abs2 { c2_idx as isize } else { c2_idx as isize + d_col };
    if nc1 < 0 || nc1 >= EXCEL_MAX_COLS as isize || nc2 < 0 || nc2 >= EXCEL_MAX_COLS as isize {
        return Some(("#REF!".to_string(), k));
    }
    Some((fmt_full_col_range(abs1, nc1 as usize, abs2, nc2 as usize), k))
}

fn try_shift_full_row_range(slice: &[char], d_row: isize) -> Option<(String, usize)> {
    let (abs1, r1_idx, abs2, r2_idx, k) = parse_full_row_range_parts(slice)?;
    let nr1 = if abs1 { r1_idx as isize } else { r1_idx as isize + d_row };
    let nr2 = if abs2 { r2_idx as isize } else { r2_idx as isize + d_row };
    if nr1 < 0 || nr1 >= EXCEL_MAX_ROWS as isize || nr2 < 0 || nr2 >= EXCEL_MAX_ROWS as isize {
        return Some(("#REF!".to_string(), k));
    }
    Some((fmt_full_row_range(abs1, nr1 as usize, abs2, nr2 as usize), k))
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

/// Yapısal satır/sütun değişikliklerinde (`Satır Ekle/Sil`, `Sütun Ekle/Sil`) formül içindeki
/// tekil hücre (`B5`), aralık (`B2:B10`) ve tam sütun/satır (`A:C`, `2:5`) başvurularını
/// MS Excel kurallarıyla yeniden yazar.
/// Not: Yapısal ekleme/silmede `$B$10` gibi mutlak başvurular da aynı fiziksel veriyi izlemek için kayar!
fn rewrite_structural_refs<FCell, FRange>(
    formula: &str,
    map_cell: FCell,
    map_range: FRange,
) -> String
where
    FCell: FnMut(bool, usize, bool, usize) -> String,
    FRange: FnMut((bool, usize, bool, usize), (bool, usize, bool, usize)) -> String,
{
    rewrite_structural_refs_full(
        formula,
        map_cell,
        map_range,
        |(ac1, c1), (ac2, c2)| fmt_full_col_range(ac1, c1, ac2, c2),
        |(ar1, r1), (ar2, r2)| fmt_full_row_range(ar1, r1, ar2, r2),
    )
}

fn rewrite_structural_refs_full<FCell, FRange, FCol, FRow>(
    formula: &str,
    mut map_cell: FCell,
    mut map_range: FRange,
    mut map_full_col: FCol,
    mut map_full_row: FRow,
) -> String
where
    FCell: FnMut(bool, usize, bool, usize) -> String,
    FRange: FnMut((bool, usize, bool, usize), (bool, usize, bool, usize)) -> String,
    FCol: FnMut((bool, usize), (bool, usize)) -> String,
    FRow: FnMut((bool, usize), (bool, usize)) -> String,
{
    if !formula.starts_with('=') {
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
                if i + 1 < chars.len() && chars[i + 1] == '\'' {
                    out.push('\'');
                    i += 1;
                } else {
                    in_quoted_sheet = false;
                }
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

        // Başka sayfaya ait başvurulara (`Sayfa2!A1`, `'Sayfa 2'!A1:B5`, `Sayfa2!A:C`, `Sayfa2!2:5`)
        // bu sayfanın satır/sütun değişiminde DOKUNMA!
        if i > 0 && chars[i - 1] == '!' {
            if (ch == '$' || ch.is_ascii_alphabetic())
                && parse_ref_parts(&chars[i..]).is_some()
            {
                let (_, _, _, _, len1) = parse_ref_parts(&chars[i..]).unwrap();
                let mut skip_end = i + len1;
                if skip_end < chars.len() && chars[skip_end] == ':' {
                    if let Some((_, _, _, _, len2)) = parse_ref_parts(&chars[skip_end + 1..]) {
                        skip_end = skip_end + 1 + len2;
                    }
                }
                for &sc in &chars[i..skip_end] {
                    out.push(sc);
                }
                i = skip_end;
                continue;
            }
            if let Some((_, _, _, _, len_fc)) = parse_full_col_range_parts(&chars[i..]) {
                let skip_end = i + len_fc;
                for &sc in &chars[i..skip_end] {
                    out.push(sc);
                }
                i = skip_end;
                continue;
            }
            if let Some((_, _, _, _, len_fr)) = parse_full_row_range_parts(&chars[i..]) {
                let skip_end = i + len_fr;
                for &sc in &chars[i..skip_end] {
                    out.push(sc);
                }
                i = skip_end;
                continue;
            }
        }

        let prev_is_ident_or_bang = i > 0
            && (chars[i - 1].is_alphanumeric()
                || chars[i - 1] == '_'
                || chars[i - 1] == '.'
                || chars[i - 1] == '!');

        if !prev_is_ident_or_bang && (ch == '$' || ch.is_ascii_alphabetic()) {
            if let Some((ac1, cs1, ar1, rs1, len1)) = parse_ref_parts(&chars[i..]) {
                let after1 = i + len1;
                let bad_after1 = after1 < chars.len()
                    && (chars[after1] == '('
                        || chars[after1] == '!'
                        || chars[after1].is_alphanumeric()
                        || chars[after1] == '_');
                if !bad_after1 {
                    if let (Some(c1), Ok(r1_1)) = (letters_to_col_index(&cs1), rs1.parse::<usize>()) {
                        let r1 = r1_1 - 1;
                        // Aralık (`A1:B10`) kontrolü
                        if after1 < chars.len() && chars[after1] == ':' {
                            if let Some((ac2, cs2, ar2, rs2, len2)) =
                                parse_ref_parts(&chars[after1 + 1..])
                            {
                                let after2 = after1 + 1 + len2;
                                let bad_after2 = after2 < chars.len()
                                    && (chars[after2] == '('
                                        || chars[after2] == '!'
                                        || chars[after2].is_alphanumeric()
                                        || chars[after2] == '_');
                                if !bad_after2 {
                                    if let (Some(c2), Ok(r2_1)) =
                                        (letters_to_col_index(&cs2), rs2.parse::<usize>())
                                    {
                                        let r2 = r2_1 - 1;
                                        out.push_str(&map_range(
                                            (ac1, c1, ar1, r1),
                                            (ac2, c2, ar2, r2),
                                        ));
                                        i = after2;
                                        continue;
                                    }
                                }
                            }
                        }
                        out.push_str(&map_cell(ac1, c1, ar1, r1));
                        i = after1;
                        continue;
                    }
                }
            }
            if let Some((ac1, c1, ac2, c2, len_fc)) = parse_full_col_range_parts(&chars[i..]) {
                let after = i + len_fc;
                let bad_after = after < chars.len()
                    && (chars[after].is_alphanumeric()
                        || matches!(chars[after], '_' | '(' | '!' | '.'));
                if !bad_after {
                    out.push_str(&map_full_col((ac1, c1), (ac2, c2)));
                    i = after;
                    continue;
                }
            }
        }
        if !prev_is_ident_or_bang && (ch == '$' || ch.is_ascii_digit()) {
            if let Some((ar1, r1, ar2, r2, len_fr)) = parse_full_row_range_parts(&chars[i..]) {
                let after = i + len_fr;
                let bad_after = after < chars.len()
                    && (chars[after].is_alphanumeric()
                        || matches!(chars[after], '_' | '(' | '!' | '.'));
                if !bad_after {
                    out.push_str(&map_full_row((ar1, r1), (ar2, r2)));
                    i = after;
                    continue;
                }
            }
        }
        out.push(ch);
        i += 1;
    }
    out
}

fn fmt_ref(abs_c: bool, c: usize, abs_r: bool, r: usize) -> String {
    let mut s = String::with_capacity(8);
    if abs_c {
        s.push('$');
    }
    s.push_str(&col_index_to_letters(c));
    if abs_r {
        s.push('$');
    }
    s.push_str(&(r + 1).to_string());
    s
}

/// Satır eklemesinde tekil hücre veya aralık ucu için Excel sınır korumalı (`<= 1_048_576`) kaydırma.
#[inline]
fn shift_row_on_insert(r: usize, at_row: usize, count: usize) -> usize {
    if r >= at_row {
        r.saturating_add(count)
    } else {
        r
    }
}

/// Sütun eklemesinde tekil hücre veya aralık ucu için Excel sınır korumalı (`<= 16_384`) kaydırma.
#[inline]
fn shift_col_on_insert(c: usize, at_col: usize, count: usize) -> usize {
    if c >= at_col {
        c.saturating_add(count)
    } else {
        c
    }
}

fn map_row_range_on_insert(
    r1: usize,
    r2: usize,
    at_row: usize,
    count: usize,
) -> Option<(usize, usize)> {
    let nr1 = shift_row_on_insert(r1, at_row, count);
    let nr2 = shift_row_on_insert(r2, at_row, count);
    if nr1 >= EXCEL_MAX_ROWS && nr2 >= EXCEL_MAX_ROWS {
        None
    } else {
        Some((nr1.min(EXCEL_MAX_ROW_IDX), nr2.min(EXCEL_MAX_ROW_IDX)))
    }
}

fn map_col_range_on_insert(
    c1: usize,
    c2: usize,
    at_col: usize,
    count: usize,
) -> Option<(usize, usize)> {
    let nc1 = shift_col_on_insert(c1, at_col, count);
    let nc2 = shift_col_on_insert(c2, at_col, count);
    if nc1 >= EXCEL_MAX_COLS && nc2 >= EXCEL_MAX_COLS {
        None
    } else {
        Some((nc1.min(EXCEL_MAX_COL_IDX), nc2.min(EXCEL_MAX_COL_IDX)))
    }
}

fn map_row_range_on_delete(
    r1: usize,
    r2: usize,
    deleted_rows_sorted: &[u32],
) -> Option<(usize, usize)> {
    let is_del = |r: usize| deleted_rows_sorted.binary_search(&(r as u32)).is_ok();
    let del_before = |r: usize| deleted_rows_sorted.partition_point(|&d| (d as usize) < r);
    let (lo, hi) = (r1.min(r2), r1.max(r2));
    let del_in = deleted_rows_sorted.partition_point(|&d| (d as usize) <= hi)
        - deleted_rows_sorted.partition_point(|&d| (d as usize) < lo);
    if del_in >= hi - lo + 1 {
        return None;
    }
    let mut nlo = lo;
    while nlo <= hi && is_del(nlo) {
        nlo += 1;
    }
    let mut nhi = hi;
    while nhi >= lo && is_del(nhi) {
        if nhi == 0 {
            break;
        }
        nhi -= 1;
    }
    let mapped_lo = nlo - del_before(nlo);
    let mapped_hi = nhi - del_before(nhi);
    if r1 <= r2 {
        Some((mapped_lo, mapped_hi))
    } else {
        Some((mapped_hi, mapped_lo))
    }
}

fn map_col_range_on_delete(
    c1: usize,
    c2: usize,
    at_col: usize,
    count: usize,
) -> Option<(usize, usize)> {
    let end_del = at_col + count - 1;
    let is_del = |c: usize| c >= at_col && c <= end_del;
    let map_c = |c: usize| if c > end_del { c - count } else { c };
    let (lo, hi) = (c1.min(c2), c1.max(c2));
    if lo >= at_col && hi <= end_del {
        return None;
    }
    let nlo = if is_del(lo) { end_del + 1 } else { lo };
    let nhi = if is_del(hi) {
        at_col.saturating_sub(1)
    } else {
        hi
    };
    let mapped_lo = map_c(nlo);
    let mapped_hi = map_c(nhi);
    if c1 <= c2 {
        Some((mapped_lo, mapped_hi))
    } else {
        Some((mapped_hi, mapped_lo))
    }
}

/// `at_row` konumuna `count` adet satır eklendiğinde formüldeki satır başvurularını aşağı kaydırır.
pub fn rewrite_formula_on_rows_inserted(formula: &str, at_row: usize, count: usize) -> String {
    if count == 0 {
        return formula.to_string();
    }
    rewrite_structural_refs_full(
        formula,
        |ac, c, ar, r| {
            let nr = shift_row_on_insert(r, at_row, count);
            if nr >= EXCEL_MAX_ROWS {
                "#REF!".to_string()
            } else {
                fmt_ref(ac, c, ar, nr)
            }
        },
        |(ac1, c1, ar1, r1), (ac2, c2, ar2, r2)| match map_row_range_on_insert(r1, r2, at_row, count)
        {
            Some((nr1, nr2)) => format!("{}:{}", fmt_ref(ac1, c1, ar1, nr1), fmt_ref(ac2, c2, ar2, nr2)),
            None => "#REF!".to_string(),
        },
        |(ac1, c1), (ac2, c2)| fmt_full_col_range(ac1, c1, ac2, c2),
        |(ar1, r1), (ar2, r2)| match map_row_range_on_insert(r1, r2, at_row, count) {
            Some((nr1, nr2)) => fmt_full_row_range(ar1, nr1, ar2, nr2),
            None => "#REF!".to_string(),
        },
    )
}

/// Sıralı `deleted_rows_sorted` fiziksel satırları silindiğinde formül başvurularını günceller
/// (aralıklar daralır, tümü silinen başvurular `#REF!` olur).
pub fn rewrite_formula_on_rows_deleted(formula: &str, deleted_rows_sorted: &[u32]) -> String {
    if deleted_rows_sorted.is_empty() {
        return formula.to_string();
    }
    let is_del = |r: usize| deleted_rows_sorted.binary_search(&(r as u32)).is_ok();
    let del_before = |r: usize| deleted_rows_sorted.partition_point(|&d| (d as usize) < r);

    rewrite_structural_refs_full(
        formula,
        |ac, c, ar, r| {
            if is_del(r) {
                "#REF!".to_string()
            } else {
                fmt_ref(ac, c, ar, r - del_before(r))
            }
        },
        |(ac1, c1, ar1, r1), (ac2, c2, ar2, r2)| match map_row_range_on_delete(
            r1,
            r2,
            deleted_rows_sorted,
        ) {
            Some((nr1, nr2)) => format!("{}:{}", fmt_ref(ac1, c1, ar1, nr1), fmt_ref(ac2, c2, ar2, nr2)),
            None => "#REF!".to_string(),
        },
        |(ac1, c1), (ac2, c2)| fmt_full_col_range(ac1, c1, ac2, c2),
        |(ar1, r1), (ar2, r2)| match map_row_range_on_delete(r1, r2, deleted_rows_sorted) {
            Some((nr1, nr2)) => fmt_full_row_range(ar1, nr1, ar2, nr2),
            None => "#REF!".to_string(),
        },
    )
}

/// `at_col` konumuna `count` adet sütun eklendiğinde formüldeki sütun başvurularını sağa kaydırır.
pub fn rewrite_formula_on_cols_inserted(formula: &str, at_col: usize, count: usize) -> String {
    if count == 0 {
        return formula.to_string();
    }
    rewrite_structural_refs_full(
        formula,
        |ac, c, ar, r| {
            let nc = shift_col_on_insert(c, at_col, count);
            if nc >= EXCEL_MAX_COLS {
                "#REF!".to_string()
            } else {
                fmt_ref(ac, nc, ar, r)
            }
        },
        |(ac1, c1, ar1, r1), (ac2, c2, ar2, r2)| match map_col_range_on_insert(c1, c2, at_col, count)
        {
            Some((nc1, nc2)) => format!("{}:{}", fmt_ref(ac1, nc1, ar1, r1), fmt_ref(ac2, nc2, ar2, r2)),
            None => "#REF!".to_string(),
        },
        |(ac1, c1), (ac2, c2)| match map_col_range_on_insert(c1, c2, at_col, count) {
            Some((nc1, nc2)) => fmt_full_col_range(ac1, nc1, ac2, nc2),
            None => "#REF!".to_string(),
        },
        |(ar1, r1), (ar2, r2)| fmt_full_row_range(ar1, r1, ar2, r2),
    )
}

/// `at_col..at_col+count` sütunları silindiğinde formül başvurularını sola kaydırır veya daraltır.
pub fn rewrite_formula_on_cols_deleted(formula: &str, at_col: usize, count: usize) -> String {
    if count == 0 {
        return formula.to_string();
    }
    let end_del = at_col + count - 1;
    let is_del = |c: usize| c >= at_col && c <= end_del;
    let map_c = |c: usize| if c > end_del { c - count } else { c };

    rewrite_structural_refs_full(
        formula,
        |ac, c, ar, r| {
            if is_del(c) {
                "#REF!".to_string()
            } else {
                fmt_ref(ac, map_c(c), ar, r)
            }
        },
        |(ac1, c1, ar1, r1), (ac2, c2, ar2, r2)| match map_col_range_on_delete(c1, c2, at_col, count)
        {
            Some((nc1, nc2)) => format!("{}:{}", fmt_ref(ac1, nc1, ar1, r1), fmt_ref(ac2, nc2, ar2, r2)),
            None => "#REF!".to_string(),
        },
        |(ac1, c1), (ac2, c2)| match map_col_range_on_delete(c1, c2, at_col, count) {
            Some((nc1, nc2)) => fmt_full_col_range(ac1, nc1, ac2, nc2),
            None => "#REF!".to_string(),
        },
        |(ar1, r1), (ar2, r2)| fmt_full_row_range(ar1, r1, ar2, r2),
    )
}

/// Aktif sayfadaki (ve G11 ile tüm çalışma kitabındaki) formülleri satır eklemesi sonrası günceller.
pub fn rewrite_sheet_formulas_on_rows_inserted(
    wb: &mut anvilgrid_core::Workbook,
    sheet_idx: usize,
    at_row: usize,
    count: usize,
) {
    rewrite_workbook_formulas_on_rows_inserted(wb, sheet_idx, at_row, count);
}

/// Aktif sayfadaki (ve G11 ile tüm çalışma kitabındaki) formülleri satır silmesi sonrası günceller.
pub fn rewrite_sheet_formulas_on_rows_deleted(
    wb: &mut anvilgrid_core::Workbook,
    sheet_idx: usize,
    deleted_rows_sorted: &[u32],
) {
    rewrite_workbook_formulas_on_rows_deleted(wb, sheet_idx, deleted_rows_sorted);
}

/// Aktif sayfadaki (ve G11 ile tüm çalışma kitabındaki) formülleri sütun eklemesi sonrası günceller.
pub fn rewrite_sheet_formulas_on_cols_inserted(
    wb: &mut anvilgrid_core::Workbook,
    sheet_idx: usize,
    at_col: usize,
    count: usize,
) {
    rewrite_workbook_formulas_on_cols_inserted(wb, sheet_idx, at_col, count);
}

/// Aktif sayfadaki (ve G11 ile tüm çalışma kitabındaki) formülleri sütun silmesi sonrası günceller.
pub fn rewrite_sheet_formulas_on_cols_deleted(
    wb: &mut anvilgrid_core::Workbook,
    sheet_idx: usize,
    at_col: usize,
    count: usize,
) {
    rewrite_workbook_formulas_on_cols_deleted(wb, sheet_idx, at_col, count);
}

// ======================= G04 / G10 / G11: SAYFA-DUYARLI FORMÜL YENİDEN YAZICI =======================

pub fn eq_sheet_name_tr_shift(a: &str, b: &str) -> bool {
    if a.eq_ignore_ascii_case(b) {
        return true;
    }
    let norm = |s: &str| -> String {
        s.chars()
            .flat_map(|c| match c {
                'İ' => 'i'.to_lowercase(),
                'I' => 'ı'.to_lowercase(),
                _ => c.to_lowercase(),
            })
            .collect()
    };
    norm(a) == norm(b)
}

fn sheet_name_needs_quotes(name: &str) -> bool {
    if name.is_empty() {
        return true;
    }
    let first = name.chars().next().unwrap();
    if first.is_ascii_digit() {
        return true;
    }
    for ch in name.chars() {
        if !(ch.is_ascii_alphanumeric() || ch == '_') {
            return true;
        }
    }
    // Hücre başvurusu (A1, R1C1 gibi) gibi görünüyorsa tırnakla
    if anvilgrid_core::parse_a1_ref(name).is_some() {
        return true;
    }
    false
}

/// Sayfa adını formülde kullanılabilecek geçerli öneke dönüştürür (boşluk, Türkçe veya özel karakter varsa `'...'` ile sarar).
pub fn format_sheet_prefix(name: &str) -> String {
    if sheet_name_needs_quotes(name) {
        format!("'{}'", name.replace('\'', "''"))
    } else {
        name.to_string()
    }
}

fn unquote_sheet_token(raw: &str) -> String {
    let t = raw.trim();
    if t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2 {
        t[1..t.len() - 1].replace("''", "'")
    } else {
        t.to_string()
    }
}

/// `chars[start..]` konumunda bir sayfa öneki (`Sheet!`, `'Sheet 1'!`, `S1:S3!`, `'S 1':'S 3'!`, `'S 1:S 3'!`)
/// varsa `(raw_prefix_with_bang, sheet_start, sheet_end_opt, consumed_chars)` döndürür.
fn try_parse_sheet_prefix_at(chars: &[char], start: usize) -> Option<(String, String, Option<String>, usize)> {
    let n = chars.len();
    if start >= n {
        return None;
    }
    // Önceki karakter tanımlayıcı veya '!' ise sayfa öneki başlayamaz
    if start > 0
        && (chars[start - 1].is_alphanumeric()
            || chars[start - 1] == '_'
            || chars[start - 1] == '.'
            || chars[start - 1] == '!')
    {
        return None;
    }
    let mut i = start;
    // 1. Parça: tırnaklı veya tırnaksız sayfa adı
    let first: String;
    if chars[i] == '\'' {
        i += 1;
        let mut s = String::new();
        let mut closed = false;
        while i < n {
            if chars[i] == '\'' {
                if i + 1 < n && chars[i + 1] == '\'' {
                    s.push('\'');
                    i += 2;
                } else {
                    i += 1;
                    closed = true;
                    break;
                }
            } else {
                s.push(chars[i]);
                i += 1;
            }
        }
        if !closed {
            return None;
        }
        first = s;
    } else if chars[i].is_alphabetic() || chars[i] == '_' {
        let s_start = i;
        while i < n && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '.') {
            i += 1;
        }
        first = chars[s_start..i].iter().collect();
    } else {
        return None;
    }

    // 3B sayfa aralığı (`:` + ikinci sayfa adı) var mı?
    if i < n && chars[i] == ':' {
        let colon_pos = i;
        i += 1;
        if i < n {
            let second_opt: Option<String> = if chars[i] == '\'' {
                i += 1;
                let mut s = String::new();
                let mut closed = false;
                while i < n {
                    if chars[i] == '\'' {
                        if i + 1 < n && chars[i + 1] == '\'' {
                            s.push('\'');
                            i += 2;
                        } else {
                            i += 1;
                            closed = true;
                            break;
                        }
                    } else {
                        s.push(chars[i]);
                        i += 1;
                    }
                }
                if closed { Some(s) } else { None }
            } else if chars[i].is_alphabetic() || chars[i] == '_' {
                let s_start = i;
                while i < n && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '.') {
                    i += 1;
                }
                Some(chars[s_start..i].iter().collect())
            } else {
                None
            };
            if let Some(second) = second_opt {
                if i < n && chars[i] == '!' {
                    i += 1;
                    let raw: String = chars[start..i].iter().collect();
                    return Some((raw, first, Some(second), i - start));
                }
            }
        }
        i = colon_pos;
    }

    if i < n && chars[i] == '!' {
        i += 1;
        let raw: String = chars[start..i].iter().collect();
        // Tek tırnak içinde 3B (`'Ocak 2026:Mart 2026'!`) desteği
        if chars[start] == '\'' {
            if let Some((a, b)) = first.split_once(':') {
                return Some((raw, unquote_sheet_token(a), Some(unquote_sheet_token(b)), i - start));
            }
        }
        return Some((raw, first, None, i - start));
    }
    None
}

/// G04: Bir formüldeki tüm sayfa adı başvurularını (tırnaklı, tırnaksız ve 3B aralıklar dahil)
/// `old_name` → `new_name` olarak yeniden yazar; yeni ad boşluk/Türkçe karakter içeriyorsa otomatik tırnaklar.
pub fn rewrite_formula_on_sheet_rename(formula: &str, old_name: &str, new_name: &str) -> String {
    if old_name.is_empty() || new_name.is_empty() || old_name == new_name {
        return formula.to_string();
    }
    let chars: Vec<char> = formula.chars().collect();
    let mut out = String::with_capacity(formula.len() + 16);
    let mut i = 0;
    let mut in_string = false;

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
        if ch == '"' {
            in_string = true;
            out.push(ch);
            i += 1;
            continue;
        }

        if let Some((raw_prefix, s1, s2_opt, consumed)) = try_parse_sheet_prefix_at(&chars, i) {
            let m1 = eq_sheet_name_tr_shift(&s1, old_name);
            let m2 = s2_opt
                .as_deref()
                .map(|s2| eq_sheet_name_tr_shift(s2, old_name))
                .unwrap_or(false);
            if m1 || m2 {
                let ns1 = if m1 { new_name } else { s1.as_str() };
                if let Some(s2) = s2_opt.as_deref() {
                    let ns2 = if m2 { new_name } else { s2 };
                    if sheet_name_needs_quotes(ns1) || sheet_name_needs_quotes(ns2) {
                        out.push_str(&format!(
                            "'{}':'{}'!",
                            ns1.replace('\'', "''"),
                            ns2.replace('\'', "''")
                        ));
                    } else {
                        out.push_str(&format!("{}:{}!", ns1, ns2));
                    }
                } else {
                    out.push_str(&format!("{}!", format_sheet_prefix(ns1)));
                }
            } else {
                out.push_str(&raw_prefix);
            }
            i += consumed;
            continue;
        }

        out.push(ch);
        i += 1;
    }
    out
}

/// G04: Tüm çalışma kitabındaki formüllerde, koşullu biçimlendirme formüllerinde,
/// dahili köprülerde (`#Sayfa!A1`) ve tanımlı adlarda (`defined_names`) sayfa adı değişimini yansıtır.
pub fn rewrite_formulas_on_sheet_rename(
    wb: &mut anvilgrid_core::Workbook,
    old_name: &str,
    new_name: &str,
) {
    if old_name.is_empty() || new_name.is_empty() || old_name == new_name {
        return;
    }
    for sheet in &mut wb.sheets {
        for f in sheet.formulas.values_mut() {
            *f = rewrite_formula_on_sheet_rename(f, old_name, new_name);
        }
        for cf in &mut sheet.cond_formats {
            if let anvilgrid_core::CondFormatKind::Formula(ref mut expr) = cf.kind {
                let had_eq = expr.trim_start().starts_with('=');
                let temp = if had_eq {
                    expr.clone()
                } else {
                    format!("={}", expr)
                };
                let rewritten = rewrite_formula_on_sheet_rename(&temp, old_name, new_name);
                *expr = if had_eq {
                    rewritten
                } else {
                    rewritten.strip_prefix('=').unwrap_or(&rewritten).to_string()
                };
            }
        }
        for url in sheet.hyperlinks.values_mut() {
            if let Some(rest) = url.strip_prefix('#') {
                let temp = format!("={}", rest);
                let rewritten = rewrite_formula_on_sheet_rename(&temp, old_name, new_name);
                let stripped = rewritten.strip_prefix('=').unwrap_or(&rewritten);
                *url = format!("#{}", stripped);
            }
        }
    }
    for val in wb.defined_names.values_mut() {
        let had_eq = val.trim_start().starts_with('=');
        let temp = if had_eq {
            val.clone()
        } else {
            format!("={}", val)
        };
        let rewritten = rewrite_formula_on_sheet_rename(&temp, old_name, new_name);
        *val = if had_eq {
            rewritten
        } else {
            rewritten.strip_prefix('=').unwrap_or(&rewritten).to_string()
        };
    }
    wb.bump_formula_version();
}

/// Sayfa silindiğinde tek bir formüldeki `deleted_name` sayfasına işaret eden tüm başvuruları
/// (hücre, aralık, tam sütun/satır, 3B sayfa aralığı uçları dahil) `#REF!` ile değiştirir.
pub fn rewrite_formula_on_sheet_delete(formula: &str, deleted_name: &str) -> String {
    if deleted_name.is_empty() || formula.is_empty() {
        return formula.to_string();
    }
    let chars: Vec<char> = formula.chars().collect();
    let n = chars.len();
    let mut out = String::with_capacity(formula.len() + 8);
    let mut i = 0;
    let mut in_string = false;

    while i < n {
        let ch = chars[i];
        if in_string {
            out.push(ch);
            if ch == '"' {
                if i + 1 < n && chars[i + 1] == '"' {
                    out.push('"');
                    i += 1;
                } else {
                    in_string = false;
                }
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

        if let Some((raw_prefix, s1, s2_opt, pref_len)) = try_parse_sheet_prefix_at(&chars, i) {
            let m1 = eq_sheet_name_tr_shift(&s1, deleted_name);
            let m2 = s2_opt
                .as_deref()
                .map(|s2| eq_sheet_name_tr_shift(s2, deleted_name))
                .unwrap_or(false);
            if m1 || m2 {
                let mut end = i + pref_len;
                if end < n {
                    if let Some((_, _, _, _, len1)) = parse_ref_parts(&chars[end..]) {
                        end += len1;
                        if end < n && chars[end] == ':' {
                            if let Some((_, _, _, _, len2)) = parse_ref_parts(&chars[end + 1..]) {
                                end += 1 + len2;
                            }
                        }
                    } else if let Some((_, len_fc)) = try_shift_full_col_range(&chars[end..], 0) {
                        end += len_fc;
                    } else if let Some((_, len_fr)) = try_shift_full_row_range(&chars[end..], 0) {
                        end += len_fr;
                    }
                }
                out.push_str("#REF!");
                i = end;
                continue;
            } else {
                out.push_str(&raw_prefix);
                i += pref_len;
                continue;
            }
        }

        out.push(ch);
        i += 1;
    }
    out
}

/// Sayfa silindiğinde kalan tüm sayfalardaki hücre formüllerinde, tanımlı adlarda ve
/// koşullu biçimlendirme formül kurallarında silinen sayfaya yapılan başvuruları `#REF!` yapar.
pub fn rewrite_formulas_on_sheet_delete(wb: &mut anvilgrid_core::Workbook, deleted_name: &str) {
    if deleted_name.is_empty() {
        return;
    }
    for sheet in &mut wb.sheets {
        for f in sheet.formulas.values_mut() {
            *f = rewrite_formula_on_sheet_delete(f, deleted_name);
        }
        for cf in &mut sheet.cond_formats {
            if let anvilgrid_core::CondFormatKind::Formula(ref mut expr) = cf.kind {
                let had_eq = expr.trim_start().starts_with('=');
                let temp = if had_eq {
                    expr.clone()
                } else {
                    format!("={}", expr)
                };
                let rewritten = rewrite_formula_on_sheet_delete(&temp, deleted_name);
                *expr = if had_eq {
                    rewritten
                } else {
                    rewritten.strip_prefix('=').unwrap_or(&rewritten).to_string()
                };
            }
        }
    }
    for val in wb.defined_names.values_mut() {
        let had_eq = val.trim_start().starts_with('=');
        let temp = if had_eq {
            val.clone()
        } else {
            format!("={}", val)
        };
        let rewritten = rewrite_formula_on_sheet_delete(&temp, deleted_name);
        *val = if had_eq {
            rewritten
        } else {
            rewritten.strip_prefix('=').unwrap_or(&rewritten).to_string()
        };
    }
    wb.bump_formula_version();
}

/// Sayfa-duyarlı yapısal formül yeniden yazıcısı: `owner_sheet_idx` sayfasındaki `formula` içindeki
/// `target_sheet_idx` sayfasına işaret eden (aynı sayfa VEYA çapraz sayfa VEYA isteğe bağlı 3B aralıklı)
/// tüm hücre, aralık ve tam sütun/satır başvurularını günceller.
/// `skip_3d_spans = true` ise `Sayfa1:Sayfa3!B2` gibi 3B sayfa aralıklarına dokunmaz.
fn rewrite_refs_targeting_sheet<FCell, FRange>(
    formula: &str,
    owner_sheet_idx: usize,
    target_sheet_idx: usize,
    sheet_names: &[String],
    skip_3d_spans: bool,
    map_cell: FCell,
    map_range: FRange,
) -> String
where
    FCell: FnMut(Option<&str>, bool, usize, bool, usize) -> String,
    FRange: FnMut(Option<&str>, (bool, usize, bool, usize), (bool, usize, bool, usize)) -> String,
{
    rewrite_refs_targeting_sheet_full(
        formula,
        owner_sheet_idx,
        target_sheet_idx,
        sheet_names,
        skip_3d_spans,
        map_cell,
        map_range,
        |pref, (ac1, c1), (ac2, c2)| prepend_prefix(pref, fmt_full_col_range(ac1, c1, ac2, c2)),
        |pref, (ar1, r1), (ar2, r2)| prepend_prefix(pref, fmt_full_row_range(ar1, r1, ar2, r2)),
    )
}

#[allow(clippy::too_many_arguments)]
fn rewrite_refs_targeting_sheet_full<FCell, FRange, FCol, FRow>(
    formula: &str,
    owner_sheet_idx: usize,
    target_sheet_idx: usize,
    sheet_names: &[String],
    skip_3d_spans: bool,
    mut map_cell: FCell,
    mut map_range: FRange,
    mut map_full_col: FCol,
    mut map_full_row: FRow,
) -> String
where
    FCell: FnMut(Option<&str>, bool, usize, bool, usize) -> String,
    FRange: FnMut(Option<&str>, (bool, usize, bool, usize), (bool, usize, bool, usize)) -> String,
    FCol: FnMut(Option<&str>, (bool, usize), (bool, usize)) -> String,
    FRow: FnMut(Option<&str>, (bool, usize), (bool, usize)) -> String,
{
    if !formula.starts_with('=') {
        return formula.to_string();
    }
    let find_sheet = |name: &str| -> Option<usize> {
        sheet_names
            .iter()
            .position(|sn| eq_sheet_name_tr_shift(sn, name))
    };

    let chars: Vec<char> = formula.chars().collect();
    let mut out = String::with_capacity(formula.len() + 16);
    let mut i = 0;
    let mut in_string = false;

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
        if ch == '"' {
            in_string = true;
            out.push(ch);
            i += 1;
            continue;
        }

        // 1. Sayfa önekli başvuru (`Hareket!L2:L2401`, `'Aralık Satış'!A1`, `Sayfa2!A:C`, `Sayfa2!2:5`, `Ocak:Mart!B2:B10`)
        if let Some((raw_prefix, s1, s2_opt, pref_len)) = try_parse_sheet_prefix_at(&chars, i) {
            let ref_start = i + pref_len;
            let matches_target = if let Some(s2) = s2_opt.as_deref() {
                if skip_3d_spans {
                    false
                } else if let (Some(i1), Some(i2)) = (find_sheet(&s1), find_sheet(s2)) {
                    target_sheet_idx >= i1.min(i2) && target_sheet_idx <= i1.max(i2)
                } else {
                    false
                }
            } else {
                find_sheet(&s1) == Some(target_sheet_idx)
            };

            if ref_start < chars.len() {
                if let Some((ac1, cs1, ar1, rs1, len1)) = parse_ref_parts(&chars[ref_start..]) {
                    let after1 = ref_start + len1;
                    let bad_after1 = after1 < chars.len()
                        && (chars[after1] == '('
                            || chars[after1] == '!'
                            || chars[after1].is_alphanumeric()
                            || chars[after1] == '_');
                    if !bad_after1 {
                        if let (Some(c1), Ok(r1_1)) =
                            (letters_to_col_index(&cs1), rs1.parse::<usize>())
                        {
                            let r1 = r1_1 - 1;
                            // Aralık (`Sheet!A1:B10`)
                            if after1 < chars.len() && chars[after1] == ':' {
                                if let Some((ac2, cs2, ar2, rs2, len2)) =
                                    parse_ref_parts(&chars[after1 + 1..])
                                {
                                    let after2 = after1 + 1 + len2;
                                    let bad_after2 = after2 < chars.len()
                                        && (chars[after2] == '('
                                            || chars[after2] == '!'
                                            || chars[after2].is_alphanumeric()
                                            || chars[after2] == '_');
                                    if !bad_after2 {
                                        if let (Some(c2), Ok(r2_1)) =
                                            (letters_to_col_index(&cs2), rs2.parse::<usize>())
                                        {
                                            let r2 = r2_1 - 1;
                                            if matches_target {
                                                out.push_str(&map_range(
                                                    Some(&raw_prefix),
                                                    (ac1, c1, ar1, r1),
                                                    (ac2, c2, ar2, r2),
                                                ));
                                            } else {
                                                for &c in &chars[i..after2] {
                                                    out.push(c);
                                                }
                                            }
                                            i = after2;
                                            continue;
                                        }
                                    }
                                }
                            }
                            if matches_target {
                                out.push_str(&map_cell(Some(&raw_prefix), ac1, c1, ar1, r1));
                            } else {
                                for &c in &chars[i..after1] {
                                    out.push(c);
                                }
                            }
                            i = after1;
                            continue;
                        }
                    }
                }
                if let Some((ac1, c1, ac2, c2, len_fc)) =
                    parse_full_col_range_parts(&chars[ref_start..])
                {
                    let after = ref_start + len_fc;
                    let bad_after = after < chars.len()
                        && (chars[after].is_alphanumeric()
                            || matches!(chars[after], '_' | '(' | '!' | '.'));
                    if !bad_after {
                        if matches_target {
                            out.push_str(&map_full_col(Some(&raw_prefix), (ac1, c1), (ac2, c2)));
                        } else {
                            for &c in &chars[i..after] {
                                out.push(c);
                            }
                        }
                        i = after;
                        continue;
                    }
                }
                if let Some((ar1, r1, ar2, r2, len_fr)) =
                    parse_full_row_range_parts(&chars[ref_start..])
                {
                    let after = ref_start + len_fr;
                    let bad_after = after < chars.len()
                        && (chars[after].is_alphanumeric()
                            || matches!(chars[after], '_' | '(' | '!' | '.'));
                    if !bad_after {
                        if matches_target {
                            out.push_str(&map_full_row(Some(&raw_prefix), (ar1, r1), (ar2, r2)));
                        } else {
                            for &c in &chars[i..after] {
                                out.push(c);
                            }
                        }
                        i = after;
                        continue;
                    }
                }
            }
            out.push_str(&raw_prefix);
            i = ref_start;
            continue;
        }

        // 2. Öneksiz (aynı sayfa) başvuru
        let prev_is_ident_or_bang = i > 0
            && (chars[i - 1].is_alphanumeric()
                || chars[i - 1] == '_'
                || chars[i - 1] == '.'
                || chars[i - 1] == '!');

        if owner_sheet_idx == target_sheet_idx
            && !prev_is_ident_or_bang
            && (ch == '$' || ch.is_ascii_alphabetic())
        {
            if let Some((ac1, cs1, ar1, rs1, len1)) = parse_ref_parts(&chars[i..]) {
                let after1 = i + len1;
                let bad_after1 = after1 < chars.len()
                    && (chars[after1] == '('
                        || chars[after1] == '!'
                        || chars[after1].is_alphanumeric()
                        || chars[after1] == '_');
                if !bad_after1 {
                    if let (Some(c1), Ok(r1_1)) = (letters_to_col_index(&cs1), rs1.parse::<usize>())
                    {
                        let r1 = r1_1 - 1;
                        if after1 < chars.len() && chars[after1] == ':' {
                            if let Some((ac2, cs2, ar2, rs2, len2)) =
                                parse_ref_parts(&chars[after1 + 1..])
                            {
                                let after2 = after1 + 1 + len2;
                                let bad_after2 = after2 < chars.len()
                                    && (chars[after2] == '('
                                        || chars[after2] == '!'
                                        || chars[after2].is_alphanumeric()
                                        || chars[after2] == '_');
                                if !bad_after2 {
                                    if let (Some(c2), Ok(r2_1)) =
                                        (letters_to_col_index(&cs2), rs2.parse::<usize>())
                                    {
                                        let r2 = r2_1 - 1;
                                        out.push_str(&map_range(
                                            None,
                                            (ac1, c1, ar1, r1),
                                            (ac2, c2, ar2, r2),
                                        ));
                                        i = after2;
                                        continue;
                                    }
                                }
                            }
                        }
                        out.push_str(&map_cell(None, ac1, c1, ar1, r1));
                        i = after1;
                        continue;
                    }
                }
            }
            if let Some((ac1, c1, ac2, c2, len_fc)) = parse_full_col_range_parts(&chars[i..]) {
                let after = i + len_fc;
                let bad_after = after < chars.len()
                    && (chars[after].is_alphanumeric()
                        || matches!(chars[after], '_' | '(' | '!' | '.'));
                if !bad_after {
                    out.push_str(&map_full_col(None, (ac1, c1), (ac2, c2)));
                    i = after;
                    continue;
                }
            }
        }
        if owner_sheet_idx == target_sheet_idx
            && !prev_is_ident_or_bang
            && (ch == '$' || ch.is_ascii_digit())
        {
            if let Some((ar1, r1, ar2, r2, len_fr)) = parse_full_row_range_parts(&chars[i..]) {
                let after = i + len_fr;
                let bad_after = after < chars.len()
                    && (chars[after].is_alphanumeric()
                        || matches!(chars[after], '_' | '(' | '!' | '.'));
                if !bad_after {
                    out.push_str(&map_full_row(None, (ar1, r1), (ar2, r2)));
                    i = after;
                    continue;
                }
            }
        }

        out.push(ch);
        i += 1;
    }
    out
}

fn prepend_prefix(prefix: Option<&str>, body: String) -> String {
    if body == "#REF!" {
        body
    } else if let Some(p) = prefix {
        format!("{}{}", p, body)
    } else {
        body
    }
}

fn rewrite_cf_formula_expr(expr: &mut String, mut rewrite_fn: impl FnMut(&str) -> String) {
    let had_eq = expr.trim_start().starts_with('=');
    let temp = if had_eq {
        expr.clone()
    } else {
        format!("={}", expr)
    };
    let rewritten = rewrite_fn(&temp);
    *expr = if had_eq {
        rewritten
    } else {
        rewritten.strip_prefix('=').unwrap_or(&rewritten).to_string()
    };
}

/// G11: Satır eklemesinde hedef sayfadaki VE diğer tüm sayfalardaki formülleri,
/// koşullu biçimlendirme formüllerini ve tanımlı adları günceller.
pub fn rewrite_workbook_formulas_on_rows_inserted(
    wb: &mut anvilgrid_core::Workbook,
    target_sheet_idx: usize,
    at_row: usize,
    count: usize,
) {
    if count == 0 || target_sheet_idx >= wb.sheets.len() {
        return;
    }
    let sheet_names: Vec<String> = wb.sheets.iter().map(|s| s.name.clone()).collect();

    let map_cell_fn = |pref: Option<&str>, ac: bool, c: usize, ar: bool, r: usize| -> String {
        let nr = shift_row_on_insert(r, at_row, count);
        if nr >= EXCEL_MAX_ROWS {
            "#REF!".to_string()
        } else {
            prepend_prefix(pref, fmt_ref(ac, c, ar, nr))
        }
    };
    let map_range_fn = |pref: Option<&str>,
                        (ac1, c1, ar1, r1): (bool, usize, bool, usize),
                        (ac2, c2, ar2, r2): (bool, usize, bool, usize)|
     -> String {
        match map_row_range_on_insert(r1, r2, at_row, count) {
            Some((nr1, nr2)) => prepend_prefix(
                pref,
                format!(
                    "{}:{}",
                    fmt_ref(ac1, c1, ar1, nr1),
                    fmt_ref(ac2, c2, ar2, nr2)
                ),
            ),
            None => "#REF!".to_string(),
        }
    };
    let map_full_col_fn =
        |pref: Option<&str>, (ac1, c1): (bool, usize), (ac2, c2): (bool, usize)| -> String {
            prepend_prefix(pref, fmt_full_col_range(ac1, c1, ac2, c2))
        };
    let map_full_row_fn =
        |pref: Option<&str>, (ar1, r1): (bool, usize), (ar2, r2): (bool, usize)| -> String {
            match map_row_range_on_insert(r1, r2, at_row, count) {
                Some((nr1, nr2)) => prepend_prefix(pref, fmt_full_row_range(ar1, nr1, ar2, nr2)),
                None => "#REF!".to_string(),
            }
        };

    for (owner_idx, sheet) in wb.sheets.iter_mut().enumerate() {
        for f in sheet.formulas.values_mut() {
            *f = rewrite_refs_targeting_sheet_full(
                f,
                owner_idx,
                target_sheet_idx,
                &sheet_names,
                false,
                map_cell_fn,
                map_range_fn,
                map_full_col_fn,
                map_full_row_fn,
            );
        }
        for cf in &mut sheet.cond_formats {
            if let anvilgrid_core::CondFormatKind::Formula(ref mut expr) = cf.kind {
                rewrite_cf_formula_expr(expr, |temp| {
                    rewrite_refs_targeting_sheet_full(
                        temp,
                        owner_idx,
                        target_sheet_idx,
                        &sheet_names,
                        false,
                        map_cell_fn,
                        map_range_fn,
                        map_full_col_fn,
                        map_full_row_fn,
                    )
                });
            }
        }
    }
    for val in wb.defined_names.values_mut() {
        rewrite_cf_formula_expr(val, |temp| {
            rewrite_refs_targeting_sheet_full(
                temp,
                usize::MAX,
                target_sheet_idx,
                &sheet_names,
                false,
                map_cell_fn,
                map_range_fn,
                map_full_col_fn,
                map_full_row_fn,
            )
        });
    }
    wb.bump_formula_version();
}

/// G11 & G17: Satır silinmesinde hedef sayfadaki VE diğer tüm sayfalardaki formülleri,
/// koşullu biçimlendirme formüllerini ve tanımlı adları günceller.
pub fn rewrite_workbook_formulas_on_rows_deleted(
    wb: &mut anvilgrid_core::Workbook,
    target_sheet_idx: usize,
    deleted_rows_sorted: &[u32],
) {
    if deleted_rows_sorted.is_empty() || target_sheet_idx >= wb.sheets.len() {
        return;
    }
    let sheet_names: Vec<String> = wb.sheets.iter().map(|s| s.name.clone()).collect();
    let is_del = |r: usize| deleted_rows_sorted.binary_search(&(r as u32)).is_ok();
    let del_before = |r: usize| deleted_rows_sorted.partition_point(|&d| (d as usize) < r);

    let map_cell_fn = |pref: Option<&str>, ac: bool, c: usize, ar: bool, r: usize| -> String {
        if is_del(r) {
            "#REF!".to_string()
        } else {
            prepend_prefix(pref, fmt_ref(ac, c, ar, r - del_before(r)))
        }
    };
    let map_range_fn = |pref: Option<&str>,
                        (ac1, c1, ar1, r1): (bool, usize, bool, usize),
                        (ac2, c2, ar2, r2): (bool, usize, bool, usize)|
     -> String {
        match map_row_range_on_delete(r1, r2, deleted_rows_sorted) {
            Some((nr1, nr2)) => prepend_prefix(
                pref,
                format!(
                    "{}:{}",
                    fmt_ref(ac1, c1, ar1, nr1),
                    fmt_ref(ac2, c2, ar2, nr2)
                ),
            ),
            None => "#REF!".to_string(),
        }
    };
    let map_full_col_fn =
        |pref: Option<&str>, (ac1, c1): (bool, usize), (ac2, c2): (bool, usize)| -> String {
            prepend_prefix(pref, fmt_full_col_range(ac1, c1, ac2, c2))
        };
    let map_full_row_fn =
        |pref: Option<&str>, (ar1, r1): (bool, usize), (ar2, r2): (bool, usize)| -> String {
            match map_row_range_on_delete(r1, r2, deleted_rows_sorted) {
                Some((nr1, nr2)) => prepend_prefix(pref, fmt_full_row_range(ar1, nr1, ar2, nr2)),
                None => "#REF!".to_string(),
            }
        };

    for (owner_idx, sheet) in wb.sheets.iter_mut().enumerate() {
        for f in sheet.formulas.values_mut() {
            *f = rewrite_refs_targeting_sheet_full(
                f,
                owner_idx,
                target_sheet_idx,
                &sheet_names,
                false,
                map_cell_fn,
                map_range_fn,
                map_full_col_fn,
                map_full_row_fn,
            );
        }
        for cf in &mut sheet.cond_formats {
            if let anvilgrid_core::CondFormatKind::Formula(ref mut expr) = cf.kind {
                rewrite_cf_formula_expr(expr, |temp| {
                    rewrite_refs_targeting_sheet_full(
                        temp,
                        owner_idx,
                        target_sheet_idx,
                        &sheet_names,
                        false,
                        map_cell_fn,
                        map_range_fn,
                        map_full_col_fn,
                        map_full_row_fn,
                    )
                });
            }
        }
    }
    for val in wb.defined_names.values_mut() {
        rewrite_cf_formula_expr(val, |temp| {
            rewrite_refs_targeting_sheet_full(
                temp,
                usize::MAX,
                target_sheet_idx,
                &sheet_names,
                false,
                map_cell_fn,
                map_range_fn,
                map_full_col_fn,
                map_full_row_fn,
            )
        });
    }
    wb.bump_formula_version();
}

/// G11: Sütun eklemesinde hedef sayfadaki VE diğer tüm sayfalardaki formülleri,
/// koşullu biçimlendirme formüllerini ve tanımlı adları günceller.
pub fn rewrite_workbook_formulas_on_cols_inserted(
    wb: &mut anvilgrid_core::Workbook,
    target_sheet_idx: usize,
    at_col: usize,
    count: usize,
) {
    if count == 0 || target_sheet_idx >= wb.sheets.len() {
        return;
    }
    let sheet_names: Vec<String> = wb.sheets.iter().map(|s| s.name.clone()).collect();

    let map_cell_fn = |pref: Option<&str>, ac: bool, c: usize, ar: bool, r: usize| -> String {
        let nc = shift_col_on_insert(c, at_col, count);
        if nc >= EXCEL_MAX_COLS {
            "#REF!".to_string()
        } else {
            prepend_prefix(pref, fmt_ref(ac, nc, ar, r))
        }
    };
    let map_range_fn = |pref: Option<&str>,
                        (ac1, c1, ar1, r1): (bool, usize, bool, usize),
                        (ac2, c2, ar2, r2): (bool, usize, bool, usize)|
     -> String {
        match map_col_range_on_insert(c1, c2, at_col, count) {
            Some((nc1, nc2)) => prepend_prefix(
                pref,
                format!(
                    "{}:{}",
                    fmt_ref(ac1, nc1, ar1, r1),
                    fmt_ref(ac2, nc2, ar2, r2)
                ),
            ),
            None => "#REF!".to_string(),
        }
    };
    let map_full_col_fn =
        |pref: Option<&str>, (ac1, c1): (bool, usize), (ac2, c2): (bool, usize)| -> String {
            match map_col_range_on_insert(c1, c2, at_col, count) {
                Some((nc1, nc2)) => prepend_prefix(pref, fmt_full_col_range(ac1, nc1, ac2, nc2)),
                None => "#REF!".to_string(),
            }
        };
    let map_full_row_fn =
        |pref: Option<&str>, (ar1, r1): (bool, usize), (ar2, r2): (bool, usize)| -> String {
            prepend_prefix(pref, fmt_full_row_range(ar1, r1, ar2, r2))
        };

    for (owner_idx, sheet) in wb.sheets.iter_mut().enumerate() {
        for f in sheet.formulas.values_mut() {
            *f = rewrite_refs_targeting_sheet_full(
                f,
                owner_idx,
                target_sheet_idx,
                &sheet_names,
                false,
                map_cell_fn,
                map_range_fn,
                map_full_col_fn,
                map_full_row_fn,
            );
        }
        for cf in &mut sheet.cond_formats {
            if let anvilgrid_core::CondFormatKind::Formula(ref mut expr) = cf.kind {
                rewrite_cf_formula_expr(expr, |temp| {
                    rewrite_refs_targeting_sheet_full(
                        temp,
                        owner_idx,
                        target_sheet_idx,
                        &sheet_names,
                        false,
                        map_cell_fn,
                        map_range_fn,
                        map_full_col_fn,
                        map_full_row_fn,
                    )
                });
            }
        }
    }
    for val in wb.defined_names.values_mut() {
        rewrite_cf_formula_expr(val, |temp| {
            rewrite_refs_targeting_sheet_full(
                temp,
                usize::MAX,
                target_sheet_idx,
                &sheet_names,
                false,
                map_cell_fn,
                map_range_fn,
                map_full_col_fn,
                map_full_row_fn,
            )
        });
    }
    wb.bump_formula_version();
}

/// G11: Sütun silinmesinde hedef sayfadaki VE diğer tüm sayfalardaki formülleri,
/// koşullu biçimlendirme formüllerini ve tanımlı adları günceller.
pub fn rewrite_workbook_formulas_on_cols_deleted(
    wb: &mut anvilgrid_core::Workbook,
    target_sheet_idx: usize,
    at_col: usize,
    count: usize,
) {
    if count == 0 || target_sheet_idx >= wb.sheets.len() {
        return;
    }
    let sheet_names: Vec<String> = wb.sheets.iter().map(|s| s.name.clone()).collect();
    let end_del = at_col + count - 1;
    let is_del = |c: usize| c >= at_col && c <= end_del;
    let map_c = |c: usize| if c > end_del { c - count } else { c };

    let map_cell_fn = |pref: Option<&str>, ac: bool, c: usize, ar: bool, r: usize| -> String {
        if is_del(c) {
            "#REF!".to_string()
        } else {
            prepend_prefix(pref, fmt_ref(ac, map_c(c), ar, r))
        }
    };
    let map_range_fn = |pref: Option<&str>,
                        (ac1, c1, ar1, r1): (bool, usize, bool, usize),
                        (ac2, c2, ar2, r2): (bool, usize, bool, usize)|
     -> String {
        match map_col_range_on_delete(c1, c2, at_col, count) {
            Some((nc1, nc2)) => prepend_prefix(
                pref,
                format!(
                    "{}:{}",
                    fmt_ref(ac1, nc1, ar1, r1),
                    fmt_ref(ac2, nc2, ar2, r2)
                ),
            ),
            None => "#REF!".to_string(),
        }
    };
    let map_full_col_fn =
        |pref: Option<&str>, (ac1, c1): (bool, usize), (ac2, c2): (bool, usize)| -> String {
            match map_col_range_on_delete(c1, c2, at_col, count) {
                Some((nc1, nc2)) => prepend_prefix(pref, fmt_full_col_range(ac1, nc1, ac2, nc2)),
                None => "#REF!".to_string(),
            }
        };
    let map_full_row_fn =
        |pref: Option<&str>, (ar1, r1): (bool, usize), (ar2, r2): (bool, usize)| -> String {
            prepend_prefix(pref, fmt_full_row_range(ar1, r1, ar2, r2))
        };

    for (owner_idx, sheet) in wb.sheets.iter_mut().enumerate() {
        for f in sheet.formulas.values_mut() {
            *f = rewrite_refs_targeting_sheet_full(
                f,
                owner_idx,
                target_sheet_idx,
                &sheet_names,
                false,
                map_cell_fn,
                map_range_fn,
                map_full_col_fn,
                map_full_row_fn,
            );
        }
        for cf in &mut sheet.cond_formats {
            if let anvilgrid_core::CondFormatKind::Formula(ref mut expr) = cf.kind {
                rewrite_cf_formula_expr(expr, |temp| {
                    rewrite_refs_targeting_sheet_full(
                        temp,
                        owner_idx,
                        target_sheet_idx,
                        &sheet_names,
                        false,
                        map_cell_fn,
                        map_range_fn,
                        map_full_col_fn,
                        map_full_row_fn,
                    )
                });
            }
        }
    }
    for val in wb.defined_names.values_mut() {
        rewrite_cf_formula_expr(val, |temp| {
            rewrite_refs_targeting_sheet_full(
                temp,
                usize::MAX,
                target_sheet_idx,
                &sheet_names,
                false,
                map_cell_fn,
                map_range_fn,
                map_full_col_fn,
                map_full_row_fn,
            )
        });
    }
    wb.bump_formula_version();
}

/// G10: Kes & Yapıştır (Cut & Paste) sırasında `src` kutusu içindeki hücrelere işaret eden
/// tüm bağımlı formülleri (göreli, mutlak, karma ve çapraz sayfa dahil) hedef koordinatlara yönlendirir.
#[allow(clippy::too_many_arguments)]
pub fn redirect_formulas_on_move(
    wb: &mut anvilgrid_core::Workbook,
    src_sheet: usize,
    src_r0: usize,
    src_c0: usize,
    src_r1: usize,
    src_c1: usize,
    dst_sheet: usize,
    dst_r0: usize,
    dst_c0: usize,
) {
    if src_sheet >= wb.sheets.len() || dst_sheet >= wb.sheets.len() {
        return;
    }
    if src_sheet == dst_sheet && src_r0 == dst_r0 && src_c0 == dst_c0 {
        return;
    }
    let sheet_names: Vec<String> = wb.sheets.iter().map(|s| s.name.clone()).collect();
    let dst_prefix = format!("{}!", format_sheet_prefix(&sheet_names[dst_sheet]));
    let dr = dst_r0 as isize - src_r0 as isize;
    let dc = dst_c0 as isize - src_c0 as isize;
    let in_src = |r: usize, c: usize| r >= src_r0 && r <= src_r1 && c >= src_c0 && c <= src_c1;

    for (owner_idx, sheet) in wb.sheets.iter_mut().enumerate() {
        for f in sheet.formulas.values_mut() {
            *f = rewrite_refs_targeting_sheet(
                f,
                owner_idx,
                src_sheet,
                &sheet_names,
                true,
                |pref, ac, c, ar, r| {
                    if in_src(r, c) {
                        let nr = (r as isize + dr) as usize;
                        let nc = (c as isize + dc) as usize;
                        let body = fmt_ref(ac, nc, ar, nr);
                        if owner_idx == dst_sheet && pref.is_none() {
                            body
                        } else if owner_idx == dst_sheet && src_sheet != dst_sheet {
                            body
                        } else if owner_idx != dst_sheet {
                            format!("{}{}", dst_prefix, body)
                        } else {
                            prepend_prefix(pref, body)
                        }
                    } else {
                        prepend_prefix(pref, fmt_ref(ac, c, ar, r))
                    }
                },
                |pref, (ac1, c1, ar1, r1), (ac2, c2, ar2, r2)| {
                    let (rlo, rhi) = (r1.min(r2), r1.max(r2));
                    let (clo, chi) = (c1.min(c2), c1.max(c2));
                    if in_src(rlo, clo) && in_src(rhi, chi) {
                        let nr1 = (r1 as isize + dr) as usize;
                        let nc1 = (c1 as isize + dc) as usize;
                        let nr2 = (r2 as isize + dr) as usize;
                        let nc2 = (c2 as isize + dc) as usize;
                        let body = format!(
                            "{}:{}",
                            fmt_ref(ac1, nc1, ar1, nr1),
                            fmt_ref(ac2, nc2, ar2, nr2)
                        );
                        if owner_idx == dst_sheet && pref.is_none() {
                            body
                        } else if owner_idx == dst_sheet && src_sheet != dst_sheet {
                            body
                        } else if owner_idx != dst_sheet {
                            format!("{}{}", dst_prefix, body)
                        } else {
                            prepend_prefix(pref, body)
                        }
                    } else {
                        prepend_prefix(
                            pref,
                            format!(
                                "{}:{}",
                                fmt_ref(ac1, c1, ar1, r1),
                                fmt_ref(ac2, c2, ar2, r2)
                            ),
                        )
                    }
                },
            );
        }
    }
    for val in wb.defined_names.values_mut() {
        let had_eq = val.trim_start().starts_with('=');
        let temp = if had_eq { val.clone() } else { format!("={}", val) };
        let rewritten = rewrite_refs_targeting_sheet(
            &temp,
            usize::MAX,
            src_sheet,
            &sheet_names,
            true,
            |pref, ac, c, ar, r| {
                if in_src(r, c) {
                    let nr = (r as isize + dr) as usize;
                    let nc = (c as isize + dc) as usize;
                    format!("{}{}", dst_prefix, fmt_ref(ac, nc, ar, nr))
                } else {
                    prepend_prefix(pref, fmt_ref(ac, c, ar, r))
                }
            },
            |pref, (ac1, c1, ar1, r1), (ac2, c2, ar2, r2)| {
                let (rlo, rhi) = (r1.min(r2), r1.max(r2));
                let (clo, chi) = (c1.min(c2), c1.max(c2));
                if in_src(rlo, clo) && in_src(rhi, chi) {
                    let nr1 = (r1 as isize + dr) as usize;
                    let nc1 = (c1 as isize + dc) as usize;
                    let nr2 = (r2 as isize + dr) as usize;
                    let nc2 = (c2 as isize + dc) as usize;
                    format!(
                        "{}{}:{}",
                        dst_prefix,
                        fmt_ref(ac1, nc1, ar1, nr1),
                        fmt_ref(ac2, nc2, ar2, nr2)
                    )
                } else {
                    prepend_prefix(
                        pref,
                        format!(
                            "{}:{}",
                            fmt_ref(ac1, c1, ar1, r1),
                            fmt_ref(ac2, c2, ar2, r2)
                        ),
                    )
                }
            },
        );
        *val = if had_eq {
            rewritten
        } else {
            rewritten.strip_prefix('=').unwrap_or(&rewritten).to_string()
        };
    }
    wb.bump_formula_version();
}

/// Çapraz sayfa Kes & Yapıştır (Cut & Paste) sırasında taşınan formüldeki sayfa öneksiz (yerel)
/// başvurulara kaynak sayfanın adını ekler (`=A1*2` → `=Sayfa1!A1*2`), mevcut sayfa öneklerine dokunmaz.
pub fn qualify_unqualified_refs_for_sheet(formula: &str, sheet_name: &str) -> String {
    if !formula.starts_with('=') || sheet_name.is_empty() {
        return formula.to_string();
    }
    let src_prefix = format!("{}!", format_sheet_prefix(sheet_name));
    let names = [sheet_name.to_string()];
    rewrite_refs_targeting_sheet_full(
        formula,
        0,
        0,
        &names,
        true,
        |pref, ac, c, ar, r| {
            let body = fmt_ref(ac, c, ar, r);
            if let Some(p) = pref {
                format!("{}{}", p, body)
            } else {
                format!("{}{}", src_prefix, body)
            }
        },
        |pref, (ac1, c1, ar1, r1), (ac2, c2, ar2, r2)| {
            let body = format!(
                "{}:{}",
                fmt_ref(ac1, c1, ar1, r1),
                fmt_ref(ac2, c2, ar2, r2)
            );
            if let Some(p) = pref {
                format!("{}{}", p, body)
            } else {
                format!("{}{}", src_prefix, body)
            }
        },
        |pref, (ac1, c1), (ac2, c2)| {
            let body = fmt_full_col_range(ac1, c1, ac2, c2);
            if let Some(p) = pref {
                format!("{}{}", p, body)
            } else {
                format!("{}{}", src_prefix, body)
            }
        },
        |pref, (ar1, r1), (ar2, r2)| {
            let body = fmt_full_row_range(ar1, r1, ar2, r2);
            if let Some(p) = pref {
                format!("{}{}", p, body)
            } else {
                format!("{}{}", src_prefix, body)
            }
        },
    )
}

/// G06 / G10: Kes & Yapıştır (özellikle aktif filtre altında kesintili fiziksel satırlar için)
/// tam birebir taşınan fiziksel hücre eşlemesine (`(src_r, src_c) -> (dst_r, dst_c)`) göre
/// bağımlı formülleri ve tanımlı adları yönlendirir; dokunulmayan gizli satırlara ve 3B sayfa
/// aralıklarına (`Sayfa1:Sayfa3!B2`) asla dokunmaz.
pub fn redirect_formulas_on_cell_map(
    wb: &mut anvilgrid_core::Workbook,
    src_sheet: usize,
    dst_sheet: usize,
    moved_pairs: &[((usize, usize), (usize, usize))],
) {
    if moved_pairs.is_empty()
        || src_sheet >= wb.sheets.len()
        || dst_sheet >= wb.sheets.len()
    {
        return;
    }
    if src_sheet == dst_sheet && moved_pairs.iter().all(|(s, d)| s == d) {
        return;
    }
    let map: ahash::AHashMap<(usize, usize), (usize, usize)> =
        moved_pairs.iter().copied().collect();
    let sheet_names: Vec<String> = wb.sheets.iter().map(|s| s.name.clone()).collect();
    let dst_prefix = format!("{}!", format_sheet_prefix(&sheet_names[dst_sheet]));

    let map_range_uniform = |r1: usize, c1: usize, r2: usize, c2: usize| -> Option<((usize, usize), (usize, usize))> {
        let (rlo, rhi) = (r1.min(r2), r1.max(r2));
        let (clo, chi) = (c1.min(c2), c1.max(c2));
        let area = (rhi - rlo + 1).saturating_mul(chi - clo + 1);
        if area > map.len() {
            return None;
        }
        let &(nr1, nc1) = map.get(&(r1, c1))?;
        let &(nr2, nc2) = map.get(&(r2, c2))?;
        let dr = nr1 as isize - r1 as isize;
        let dc = nc1 as isize - c1 as isize;
        for rr in rlo..=rhi {
            for cc in clo..=chi {
                let &(tr, tc) = map.get(&(rr, cc))?;
                if tr as isize != rr as isize + dr || tc as isize != cc as isize + dc {
                    return None;
                }
            }
        }
        Some(((nr1, nc1), (nr2, nc2)))
    };

    for (owner_idx, sheet) in wb.sheets.iter_mut().enumerate() {
        for f in sheet.formulas.values_mut() {
            *f = rewrite_refs_targeting_sheet(
                f,
                owner_idx,
                src_sheet,
                &sheet_names,
                true,
                |pref, ac, c, ar, r| {
                    if let Some(&(nr, nc)) = map.get(&(r, c)) {
                        let body = fmt_ref(ac, nc, ar, nr);
                        if owner_idx == dst_sheet && (pref.is_none() || src_sheet != dst_sheet) {
                            body
                        } else if owner_idx != dst_sheet {
                            format!("{}{}", dst_prefix, body)
                        } else {
                            prepend_prefix(pref, body)
                        }
                    } else {
                        prepend_prefix(pref, fmt_ref(ac, c, ar, r))
                    }
                },
                |pref, (ac1, c1, ar1, r1), (ac2, c2, ar2, r2)| {
                    if let Some(((nr1, nc1), (nr2, nc2))) = map_range_uniform(r1, c1, r2, c2) {
                        let body = format!(
                            "{}:{}",
                            fmt_ref(ac1, nc1, ar1, nr1),
                            fmt_ref(ac2, nc2, ar2, nr2)
                        );
                        if owner_idx == dst_sheet && (pref.is_none() || src_sheet != dst_sheet) {
                            body
                        } else if owner_idx != dst_sheet {
                            format!("{}{}", dst_prefix, body)
                        } else {
                            prepend_prefix(pref, body)
                        }
                    } else {
                        prepend_prefix(
                            pref,
                            format!(
                                "{}:{}",
                                fmt_ref(ac1, c1, ar1, r1),
                                fmt_ref(ac2, c2, ar2, r2)
                            ),
                        )
                    }
                },
            );
        }
    }
    for val in wb.defined_names.values_mut() {
        let had_eq = val.trim_start().starts_with('=');
        let temp = if had_eq { val.clone() } else { format!("={}", val) };
        let rewritten = rewrite_refs_targeting_sheet(
            &temp,
            usize::MAX,
            src_sheet,
            &sheet_names,
            true,
            |pref, ac, c, ar, r| {
                if let Some(&(nr, nc)) = map.get(&(r, c)) {
                    format!("{}{}", dst_prefix, fmt_ref(ac, nc, ar, nr))
                } else {
                    prepend_prefix(pref, fmt_ref(ac, c, ar, r))
                }
            },
            |pref, (ac1, c1, ar1, r1), (ac2, c2, ar2, r2)| {
                if let Some(((nr1, nc1), (nr2, nc2))) = map_range_uniform(r1, c1, r2, c2) {
                    format!(
                        "{}{}:{}",
                        dst_prefix,
                        fmt_ref(ac1, nc1, ar1, nr1),
                        fmt_ref(ac2, nc2, ar2, nr2)
                    )
                } else {
                    prepend_prefix(
                        pref,
                        format!(
                            "{}:{}",
                            fmt_ref(ac1, c1, ar1, r1),
                            fmt_ref(ac2, c2, ar2, r2)
                        ),
                    )
                }
            },
        );
        *val = if had_eq {
            rewritten
        } else {
            rewritten.strip_prefix('=').unwrap_or(&rewritten).to_string()
        };
    }
    wb.bump_formula_version();
}

/// Canlı düzenlenen formüldeki (TR veya EN) aynı sayfa hücre/aralık başvurularını renkli vurgulama için çıkarır.
/// Dönen değer: `(r0, c0, r1, c1)` normalleştirilmiş fiziksel koordinat listesi.
pub fn extract_formula_ref_highlights(formula: &str) -> Vec<(usize, usize, usize, usize)> {
    let refs = std::cell::RefCell::new(Vec::new());
    if !formula.trim_start().starts_with('=') {
        return Vec::new();
    }
    let trimmed = formula.trim_start();
    let _ = rewrite_structural_refs(
        trimmed,
        |_ac, c, _ar, r| {
            let item = (r, c, r, c);
            let mut v = refs.borrow_mut();
            if !v.contains(&item) && v.len() < 16 {
                v.push(item);
            }
            String::new()
        },
        |(_ac1, c1, _ar1, r1), (_ac2, c2, _ar2, r2)| {
            let item = (r1.min(r2), c1.min(c2), r1.max(r2), c1.max(c2));
            let mut v = refs.borrow_mut();
            if !v.contains(&item) && v.len() < 16 {
                v.push(item);
            }
            String::new()
        },
    );
    refs.into_inner()
}

/// Canlı düzenlenen formüldeki (TR veya EN) belirtilen `current_sheet_name` sayfasını hedefleyen
/// tüm yerel VE çapraz sayfa (`Sayfa1!A1:B5`, `'Sayfa 1'!A1:B5`, 3B `S1:S3!A1`) hücre/aralık başvurularını çıkarır.
pub fn extract_formula_ref_highlights_for_sheet(
    formula: &str,
    active_sheet_name: &str,
    current_sheet_name: &str,
) -> Vec<(usize, usize, usize, usize)> {
    let trimmed = formula.trim_start();
    if !trimmed.starts_with('=') {
        return Vec::new();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    let mut out: Vec<(usize, usize, usize, usize)> = Vec::new();
    let mut i = 1usize;
    let mut in_string = false;
    let same_as_owner = eq_sheet_name_tr_shift(active_sheet_name, current_sheet_name);

    let push_unique = |out: &mut Vec<(usize, usize, usize, usize)>, item: (usize, usize, usize, usize)| {
        if !out.contains(&item) && out.len() < 16 {
            out.push(item);
        }
    };

    while i < chars.len() {
        let ch = chars[i];
        if in_string {
            if ch == '"' {
                if i + 1 < chars.len() && chars[i + 1] == '"' {
                    i += 2;
                    continue;
                }
                in_string = false;
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            in_string = true;
            i += 1;
            continue;
        }

        // Çapraz sayfa veya nitelikli sayfa öneki (`Sayfa1!A1:B5`, `'Sayfa 1'!A1`, `S1:S3!A1`)
        if let Some((_raw_pref, s1, s2_opt, consumed)) = try_parse_sheet_prefix_at(&chars, i) {
            let targets_current = eq_sheet_name_tr_shift(&s1, current_sheet_name)
                || s2_opt
                    .as_deref()
                    .is_some_and(|s2| eq_sheet_name_tr_shift(s2, current_sheet_name));
            let ref_start = i + consumed;
            if ref_start < chars.len()
                && (chars[ref_start] == '$' || chars[ref_start].is_ascii_alphabetic())
            {
                if let Some((_ac1, cs1, _ar1, rs1, len1)) = parse_ref_parts(&chars[ref_start..]) {
                    let after1 = ref_start + len1;
                    let bad_after1 = after1 < chars.len()
                        && (chars[after1] == '('
                            || chars[after1] == '!'
                            || chars[after1].is_alphanumeric()
                            || chars[after1] == '_');
                    if !bad_after1 {
                        if let (Some(c1), Ok(r1_1)) =
                            (letters_to_col_index(&cs1), rs1.parse::<usize>())
                        {
                            let r1 = r1_1 - 1;
                            if after1 < chars.len() && chars[after1] == ':' {
                                if let Some((_ac2, cs2, _ar2, rs2, len2)) =
                                    parse_ref_parts(&chars[after1 + 1..])
                                {
                                    let after2 = after1 + 1 + len2;
                                    let bad_after2 = after2 < chars.len()
                                        && (chars[after2] == '('
                                            || chars[after2] == '!'
                                            || chars[after2].is_alphanumeric()
                                            || chars[after2] == '_');
                                    if !bad_after2 {
                                        if let (Some(c2), Ok(r2_1)) =
                                            (letters_to_col_index(&cs2), rs2.parse::<usize>())
                                        {
                                            let r2 = r2_1 - 1;
                                            if targets_current {
                                                push_unique(
                                                    &mut out,
                                                    (r1.min(r2), c1.min(c2), r1.max(r2), c1.max(c2)),
                                                );
                                            }
                                            i = after2;
                                            continue;
                                        }
                                    }
                                }
                            }
                            if targets_current {
                                push_unique(&mut out, (r1, c1, r1, c1));
                            }
                            i = after1;
                            continue;
                        }
                    }
                }
            }
            i = ref_start;
            continue;
        }

        // Tek tırnaklı ama '!' ile bitmeyen parça varsa güvenli atla
        if ch == '\'' {
            i += 1;
            while i < chars.len() {
                if chars[i] == '\'' {
                    if i + 1 < chars.len() && chars[i + 1] == '\'' {
                        i += 2;
                    } else {
                        i += 1;
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            continue;
        }

        // Yerel (sayfa öneksiz) hücre / aralık başvurusu — yalnızca sahip sayfa görüntüleniyorsa vurgula
        let prev_is_ident_or_bang = i > 0
            && (chars[i - 1].is_alphanumeric()
                || chars[i - 1] == '_'
                || chars[i - 1] == '.'
                || chars[i - 1] == '!');
        if !prev_is_ident_or_bang && (ch == '$' || ch.is_ascii_alphabetic()) {
            if let Some((_ac1, cs1, _ar1, rs1, len1)) = parse_ref_parts(&chars[i..]) {
                let after1 = i + len1;
                let bad_after1 = after1 < chars.len()
                    && (chars[after1] == '('
                        || chars[after1] == '!'
                        || chars[after1].is_alphanumeric()
                        || chars[after1] == '_');
                if !bad_after1 {
                    if let (Some(c1), Ok(r1_1)) =
                        (letters_to_col_index(&cs1), rs1.parse::<usize>())
                    {
                        let r1 = r1_1 - 1;
                        if after1 < chars.len() && chars[after1] == ':' {
                            if let Some((_ac2, cs2, _ar2, rs2, len2)) =
                                parse_ref_parts(&chars[after1 + 1..])
                            {
                                let after2 = after1 + 1 + len2;
                                let bad_after2 = after2 < chars.len()
                                    && (chars[after2] == '('
                                        || chars[after2] == '!'
                                        || chars[after2].is_alphanumeric()
                                        || chars[after2] == '_');
                                if !bad_after2 {
                                    if let (Some(c2), Ok(r2_1)) =
                                        (letters_to_col_index(&cs2), rs2.parse::<usize>())
                                    {
                                        let r2 = r2_1 - 1;
                                        if same_as_owner {
                                            push_unique(
                                                &mut out,
                                                (r1.min(r2), c1.min(c2), r1.max(r2), c1.max(c2)),
                                            );
                                        }
                                        i = after2;
                                        continue;
                                    }
                                }
                            }
                        }
                        if same_as_owner {
                            push_unique(&mut out, (r1, c1, r1, c1));
                        }
                        i = after1;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    out
}
