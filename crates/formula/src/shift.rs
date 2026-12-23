//! Formül hücre başvurularını göreli/mutlak (`$A$1`, `$A1`, `A$1`, `A1`) kurallarına göre
//! kaydıran yardımcı modül (Doldurma Tutamacı, Ctrl+D / Ctrl+R, kopyala-yapıştır ve satır/sütun ekleme).

use anvilgrid_core::{col_index_to_letters, letters_to_col_index};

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

/// Yapısal satır/sütun değişikliklerinde (`Satır Ekle/Sil`, `Sütun Ekle/Sil`) formül içindeki
/// tekil hücre (`B5`) ve aralık (`B2:B10`) başvurularını MS Excel kurallarıyla yeniden yazar.
/// Not: Yapısal ekleme/silmede `$B$10` gibi mutlak başvurular da aynı fiziksel veriyi izlemek için kayar!
fn rewrite_structural_refs<FCell, FRange>(
    formula: &str,
    mut map_cell: FCell,
    mut map_range: FRange,
) -> String
where
    FCell: FnMut(bool, usize, bool, usize) -> String,
    FRange: FnMut((bool, usize, bool, usize), (bool, usize, bool, usize)) -> String,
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

        // Başka sayfaya ait başvurulara (`Sayfa2!A1` veya `'Sayfa 2'!A1:B5`) bu sayfanın satır/sütun değişiminde
        // DOKUNMA — özellikle `:` sonrasındaki ikinci koordinatı (`B5`) da atla!
        if i > 0 && chars[i - 1] == '!' && (ch == '$' || ch.is_ascii_alphabetic()) {
            if let Some((_, _, _, _, len1)) = parse_ref_parts(&chars[i..]) {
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

/// `at_row` konumuna `count` adet satır eklendiğinde formüldeki satır başvurularını aşağı kaydırır.
pub fn rewrite_formula_on_rows_inserted(formula: &str, at_row: usize, count: usize) -> String {
    if count == 0 {
        return formula.to_string();
    }
    let shift_r = |r: usize| if r >= at_row { r + count } else { r };
    rewrite_structural_refs(
        formula,
        |ac, c, ar, r| fmt_ref(ac, c, ar, shift_r(r)),
        |(ac1, c1, ar1, r1), (ac2, c2, ar2, r2)| {
            format!(
                "{}:{}",
                fmt_ref(ac1, c1, ar1, shift_r(r1)),
                fmt_ref(ac2, c2, ar2, shift_r(r2))
            )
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

    rewrite_structural_refs(
        formula,
        |ac, c, ar, r| {
            if is_del(r) {
                "#REF!".to_string()
            } else {
                fmt_ref(ac, c, ar, r - del_before(r))
            }
        },
        |(ac1, c1, ar1, r1), (ac2, c2, ar2, r2)| {
            let (lo, hi) = (r1.min(r2), r1.max(r2));
            let del_in = deleted_rows_sorted.partition_point(|&d| (d as usize) <= hi)
                - deleted_rows_sorted.partition_point(|&d| (d as usize) < lo);
            if del_in >= hi - lo + 1 {
                return "#REF!".to_string();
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
            let (nr1, nr2) = if r1 <= r2 {
                (mapped_lo, mapped_hi)
            } else {
                (mapped_hi, mapped_lo)
            };
            format!("{}:{}", fmt_ref(ac1, c1, ar1, nr1), fmt_ref(ac2, c2, ar2, nr2))
        },
    )
}

/// `at_col` konumuna `count` adet sütun eklendiğinde formüldeki sütun başvurularını sağa kaydırır.
pub fn rewrite_formula_on_cols_inserted(formula: &str, at_col: usize, count: usize) -> String {
    if count == 0 {
        return formula.to_string();
    }
    let shift_c = |c: usize| if c >= at_col { c + count } else { c };
    rewrite_structural_refs(
        formula,
        |ac, c, ar, r| fmt_ref(ac, shift_c(c), ar, r),
        |(ac1, c1, ar1, r1), (ac2, c2, ar2, r2)| {
            format!(
                "{}:{}",
                fmt_ref(ac1, shift_c(c1), ar1, r1),
                fmt_ref(ac2, shift_c(c2), ar2, r2)
            )
        },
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

    rewrite_structural_refs(
        formula,
        |ac, c, ar, r| {
            if is_del(c) {
                "#REF!".to_string()
            } else {
                fmt_ref(ac, map_c(c), ar, r)
            }
        },
        |(ac1, c1, ar1, r1), (ac2, c2, ar2, r2)| {
            let (lo, hi) = (c1.min(c2), c1.max(c2));
            if lo >= at_col && hi <= end_del {
                return "#REF!".to_string();
            }
            let nlo = if is_del(lo) { end_del + 1 } else { lo };
            let nhi = if is_del(hi) {
                at_col.saturating_sub(1)
            } else {
                hi
            };
            let mapped_lo = map_c(nlo);
            let mapped_hi = map_c(nhi);
            let (nc1, nc2) = if c1 <= c2 {
                (mapped_lo, mapped_hi)
            } else {
                (mapped_hi, mapped_lo)
            };
            format!("{}:{}", fmt_ref(ac1, nc1, ar1, r1), fmt_ref(ac2, nc2, ar2, r2))
        },
    )
}

/// Aktif sayfadaki tüm formülleri satır eklemesi sonrası günceller.
pub fn rewrite_sheet_formulas_on_rows_inserted(
    wb: &mut anvilgrid_core::Workbook,
    sheet_idx: usize,
    at_row: usize,
    count: usize,
) {
    if count == 0 || sheet_idx >= wb.sheets.len() || wb.sheets[sheet_idx].formulas.is_empty() {
        return;
    }
    for f in wb.sheets[sheet_idx].formulas.values_mut() {
        *f = rewrite_formula_on_rows_inserted(f, at_row, count);
    }
}

/// Aktif sayfadaki tüm formülleri satır silmesi sonrası günceller.
pub fn rewrite_sheet_formulas_on_rows_deleted(
    wb: &mut anvilgrid_core::Workbook,
    sheet_idx: usize,
    deleted_rows_sorted: &[u32],
) {
    if deleted_rows_sorted.is_empty()
        || sheet_idx >= wb.sheets.len()
        || wb.sheets[sheet_idx].formulas.is_empty()
    {
        return;
    }
    for f in wb.sheets[sheet_idx].formulas.values_mut() {
        *f = rewrite_formula_on_rows_deleted(f, deleted_rows_sorted);
    }
}

/// Aktif sayfadaki tüm formülleri sütun eklemesi sonrası günceller.
pub fn rewrite_sheet_formulas_on_cols_inserted(
    wb: &mut anvilgrid_core::Workbook,
    sheet_idx: usize,
    at_col: usize,
    count: usize,
) {
    if count == 0 || sheet_idx >= wb.sheets.len() || wb.sheets[sheet_idx].formulas.is_empty() {
        return;
    }
    for f in wb.sheets[sheet_idx].formulas.values_mut() {
        *f = rewrite_formula_on_cols_inserted(f, at_col, count);
    }
}

/// Aktif sayfadaki tüm formülleri sütun silmesi sonrası günceller.
pub fn rewrite_sheet_formulas_on_cols_deleted(
    wb: &mut anvilgrid_core::Workbook,
    sheet_idx: usize,
    at_col: usize,
    count: usize,
) {
    if count == 0 || sheet_idx >= wb.sheets.len() || wb.sheets[sheet_idx].formulas.is_empty() {
        return;
    }
    for f in wb.sheets[sheet_idx].formulas.values_mut() {
        *f = rewrite_formula_on_cols_deleted(f, at_col, count);
    }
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
