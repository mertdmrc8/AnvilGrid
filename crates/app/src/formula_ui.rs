//! AnvilGrid akıllı formül yazma yardımcısı ve renkli başvuru vurgulayıcısı.
//!
//! Hem Formül Çubuğu hem Hücre İçi Düzenleyici tarafından ortak kullanılır:
//! - `↑` / `↓` yön tuşlarıyla öneriler arasında kesintisiz gezinme + `Tab` / tık ile otomatik tamamlama
//! - `Tab` tuşunda odak kaybını önleyen egui olay tüketimi ve imleci otomatik sona taşıma
//! - Aktif işlev argüman ipucu çubuğu (`TOPLA(sayı1; [sayı2]; ...)` içinde bulunulan parametreyi vurgular)
//! - Fare ile hücre/aralık tıklayıp sürükleyerek canlı başvuru ekleme (`=TOPLA(A3:A7`)
//! - `Enter` ile kapanmamış parantezleri otomatik kapatma (`=TOPLA(A3:A7` → `=TOPLA(A3:A7)`)

use egui::{
    text::{CCursor, CCursorRange},
    Align2, Color32, CornerRadius, CursorIcon, EventFilter, Frame, Id, Key, Margin, Modifiers,
    Order, Pos2, Rect, Sense, Stroke, Vec2,
};
use anvilgrid_core::col_index_to_letters;
use anvilgrid_formula::{
    autocomplete_functions, resolve_canonical_func_name, FuncMeta, FUNCTION_CATALOG,
};

use crate::state::AppState;
use crate::theme::{bold_font, regular_font, ExcelPalette};

/// Formül düzenleme ve seçili formül önizlemesinde kullanılan 6 canlı başvuru rengi
/// (Açık ve koyu temalarda WCAG AA ≥ 4.5:1 kontrastı sağlar).
pub const REF_COLORS: [Color32; 6] = [
    Color32::from_rgb(3, 105, 161),   // Mavi
    Color32::from_rgb(185, 28, 28),   // Kırmızı
    Color32::from_rgb(126, 34, 206),  // Mor
    Color32::from_rgb(4, 120, 87),    // Yeşil
    Color32::from_rgb(194, 65, 12),   // Turuncu
    Color32::from_rgb(15, 118, 110),  // Petrol
];

/// Koyu veya açık temaya göre WCAG AA uyumlu 6 formül başvuru rengini döndürür.
pub fn ref_colors(dark: bool) -> [Color32; 6] {
    if dark {
        [
            Color32::from_rgb(96, 165, 250),  // Açık Mavi (≥ 6.8:1)
            Color32::from_rgb(248, 113, 113), // Açık Kırmızı (≥ 6.1:1)
            Color32::from_rgb(192, 132, 252), // Açık Mor (≥ 6.5:1)
            Color32::from_rgb(52, 211, 153),  // Zümrüt (≥ 9.2:1)
            Color32::from_rgb(251, 146, 60),  // Turuncu (≥ 7.8:1)
            Color32::from_rgb(45, 212, 191),  // Turkuaz (≥ 9.5:1)
        ]
    } else {
        REF_COLORS
    }
}

/// Formül metni içindeki hücre/aralık başvurularını (yerel ve çapraz sayfa dahil)
/// `ref_colors(dark)` ile aynı sırayla renklendiren `egui::text::LayoutJob` üretir.
pub fn build_formula_syntax_layout_job(
    text: &str,
    font: egui::FontId,
    base_color: Color32,
    wrap_width: f32,
    dark: bool,
) -> egui::text::LayoutJob {
    use egui::text::{LayoutJob, TextFormat};

    let colors = ref_colors(dark);
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;
    let base_fmt = TextFormat {
        font_id: font.clone(),
        color: base_color,
        ..Default::default()
    };

    if !text.trim_start().starts_with('=') {
        job.append(text, 0.0, base_fmt);
        return job;
    }

    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut last_emit = 0usize;
    let mut in_str = false;
    let mut color_idx = 0usize;

    let parse_a1_end = |start: usize| -> Option<usize> {
        let mut p = start;
        if p < len && bytes[p] == b'$' {
            p += 1;
        }
        let col_start = p;
        while p < len && bytes[p].is_ascii_alphabetic() {
            p += 1;
        }
        let col_len = p - col_start;
        if col_len == 0 || col_len > 3 {
            return None;
        }
        if p < len && bytes[p] == b'$' {
            p += 1;
        }
        let row_start = p;
        while p < len && bytes[p].is_ascii_digit() {
            p += 1;
        }
        if p == row_start || p - row_start > 7 {
            return None;
        }
        if p < len && (bytes[p].is_ascii_alphanumeric() || bytes[p] == b'_' || bytes[p] == b'(') {
            return None;
        }
        Some(p)
    };

    let next_char_idx = |pos: usize| -> usize {
        pos + text[pos..].chars().next().map(|c| c.len_utf8()).unwrap_or(1)
    };

    while i < len {
        let b = bytes[i];
        if b == b'"' {
            in_str = !in_str;
            i += 1;
            continue;
        }
        if in_str {
            i = next_char_idx(i);
            continue;
        }

        // Önceki karakter tanımlayıcı devamıysa yeni başvuru başlatma
        let prev_ok = i == 0 || {
            let pb = bytes[i - 1];
            !(pb.is_ascii_alphanumeric() || pb == b'_' || pb == b'.' || pb >= 0x80)
        };
        if !prev_ok {
            i = next_char_idx(i);
            continue;
        }

        // 1) Tırnaklı sayfa öneki: `'Sayfa Adı'!A1[:B2]`
        if b == b'\'' {
            let mut p = i + 1;
            let mut closed = false;
            while p < len {
                if bytes[p] == b'\'' {
                    if p + 1 < len && bytes[p + 1] == b'\'' {
                        p += 2;
                        continue;
                    }
                    p += 1;
                    closed = true;
                    break;
                }
                p += 1;
            }
            if closed && p < len && bytes[p] == b'!' {
                let ref_start = p + 1;
                if let Some(mut ref_end) = parse_a1_end(ref_start) {
                    if ref_end < len && bytes[ref_end] == b':' {
                        if let Some(end2) = parse_a1_end(ref_end + 1) {
                            ref_end = end2;
                        }
                    }
                    if i > last_emit {
                        job.append(&text[last_emit..i], 0.0, base_fmt.clone());
                    }
                    let c = colors[color_idx % colors.len()];
                    color_idx += 1;
                    job.append(
                        &text[i..ref_end],
                        0.0,
                        TextFormat {
                            font_id: font.clone(),
                            color: c,
                            ..Default::default()
                        },
                    );
                    last_emit = ref_end;
                    i = ref_end;
                    continue;
                }
            }
        }

        // 2) Tırnaksız sayfa öneki (`Sayfa2!A1[:B2]`)
        if b.is_ascii_alphabetic() || b == b'_' || b >= 0x80 {
            let mut p = i;
            while p < len {
                let ch = text[p..].chars().next().unwrap_or('\0');
                if ch.is_alphanumeric() || ch == '_' {
                    p += ch.len_utf8();
                } else {
                    break;
                }
            }
            if p > i && p < len && bytes[p] == b'!' {
                let ref_start = p + 1;
                if let Some(mut ref_end) = parse_a1_end(ref_start) {
                    if ref_end < len && bytes[ref_end] == b':' {
                        if let Some(end2) = parse_a1_end(ref_end + 1) {
                            ref_end = end2;
                        }
                    }
                    if i > last_emit {
                        job.append(&text[last_emit..i], 0.0, base_fmt.clone());
                    }
                    let c = colors[color_idx % colors.len()];
                    color_idx += 1;
                    job.append(
                        &text[i..ref_end],
                        0.0,
                        TextFormat {
                            font_id: font.clone(),
                            color: c,
                            ..Default::default()
                        },
                    );
                    last_emit = ref_end;
                    i = ref_end;
                    continue;
                }
            }
        }

        // 3) Yerel hücre/aralık başvurusu (`A1`, `$B$2:$D$5`)
        if b == b'$' || b.is_ascii_alphabetic() {
            if let Some(mut ref_end) = parse_a1_end(i) {
                if ref_end < len && bytes[ref_end] == b':' {
                    if let Some(end2) = parse_a1_end(ref_end + 1) {
                        ref_end = end2;
                    }
                }
                if i > last_emit {
                    job.append(&text[last_emit..i], 0.0, base_fmt.clone());
                }
                let c = colors[color_idx % colors.len()];
                color_idx += 1;
                job.append(
                    &text[i..ref_end],
                    0.0,
                    TextFormat {
                        font_id: font.clone(),
                        color: c,
                        ..Default::default()
                    },
                );
                last_emit = ref_end;
                i = ref_end;
                continue;
            }
        }

        let step = text[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        i += step;
    }

    if last_emit < len {
        job.append(&text[last_emit..], 0.0, base_fmt);
    }
    job
}

/// Kullanıcının şu anda `=` ile başlayan canlı bir formül düzenleyip düzenlemediğini döndürür.
#[inline]
pub fn is_formula_editing(state: &AppState) -> bool {
    (state.editing || state.formula_bar_focused) && state.edit_buffer.trim_start().starts_with('=')
}

/// Formül düzenlerken tabloya tıklayıp/sürükleyerek hücre başvurusu eklenebilecek konumda mı?
/// `ctrl_multi == true` iken (`Ctrl+Tık` / `Ctrl+Sürükle`) mevcut bir başvurunun hemen ardından da
/// otomatik `;` / `,` ekleyerek çoklu başvuru seçimine izin verir.
pub fn formula_can_pick_cell(state: &AppState, ctrl_multi: bool) -> bool {
    if !is_formula_editing(state) {
        return false;
    }
    let has_active_pick_span = state
        .formula_pick_range
        .map(|(b0, b1, _, _, _, _)| {
            b0 <= b1
                && b1 <= state.edit_buffer.len()
                && state.edit_buffer.is_char_boundary(b0)
                && state.edit_buffer.is_char_boundary(b1)
                && (b1 == state.edit_buffer.len()
                    || state.edit_buffer[b1..].trim() == ")")
        })
        .unwrap_or(false);
    if has_active_pick_span {
        return true;
    }
    let trimmed = state.edit_buffer.trim_end();
    if trimmed.ends_with("()") {
        return true;
    }
    if ctrl_multi {
        // Kapanmış parantez veya boş `=` hariç her aktif referans/argüman konumunda Ctrl ile çoklu seçim yapılabilir
        return !trimmed.ends_with(')');
    }
    matches!(
        trimmed.chars().last(),
        Some('=' | '(' | ';' | ',' | '+' | '-' | '*' | '/' | '^' | '&' | '<' | '>' | ':' | '%')
    )
}

/// Formülün sonundaki kapanmamış `(` parantezlerini (metin sabitleri dışındaki) otomatik kapatır.
pub fn auto_close_formula_parens(formula: &str) -> String {
    let mut depth: i32 = 0;
    let mut in_str = false;
    for ch in formula.chars() {
        if ch == '"' {
            in_str = !in_str;
        } else if !in_str {
            if ch == '(' {
                depth += 1;
            } else if ch == ')' {
                depth = (depth - 1).max(0);
            }
        }
    }
    if depth <= 0 {
        return formula.to_string();
    }
    let mut out = String::with_capacity(formula.len() + depth as usize);
    out.push_str(formula);
    for _ in 0..depth {
        out.push(')');
    }
    out
}

/// Sayfa adından Excel uyumlu `'Sayfa2'!` önekini üretir (tek tırnakları `''` olarak kaçar).
fn format_cross_sheet_prefix(state: &AppState) -> String {
    if let Some((orig_s, _, _)) = state.formula_origin {
        if orig_s != state.wb.active_sheet {
            let escaped = state.wb.sheets[state.wb.active_sheet]
                .name
                .replace('\'', "''");
            return format!("'{}'!", escaped);
        }
    }
    String::new()
}

/// Formül düzenlerken hücreye tıklandığında başvuru (`A3` veya başka sayfadaysa `'Sayfa2'!A3`) ekler veya aktif başvuruyu günceller.
/// `ctrl_multi == true` (`Ctrl+Tık` / `Ctrl+Sürükle`) ise önceki başvuruyu korur, araya `;` (veya `,`)
/// koyar ve yeni çoklu başvuruyu ekler (`=TOPLA(A3:A5;C3:C5`).
pub fn begin_formula_cell_pick(state: &mut AppState, vr: usize, col: usize, ctrl_multi: bool) {
    let s_idx = state.wb.active_sheet;
    let pr = state.wb.sheets[s_idx].visual_to_physical_row(vr);
    let prefix = format_cross_sheet_prefix(state);
    let ref_str = format!("{}{}{}", prefix, col_index_to_letters(col), pr + 1);

    if ctrl_multi {
        let insert_at = state
            .formula_pick_range
            .and_then(|(b0, b1, _, _, _, _)| {
                if b0 <= b1
                    && b1 <= state.edit_buffer.len()
                    && state.edit_buffer.is_char_boundary(b1)
                    && (b1 == state.edit_buffer.len() || state.edit_buffer[b1..].trim() == ")")
                {
                    Some(b1)
                } else {
                    None
                }
            })
            .unwrap_or(state.edit_buffer.len());
        let before_last = state.edit_buffer[..insert_at].trim_end().chars().last();
        let needs_sep = !matches!(
            before_last,
            None | Some('=' | '(' | ';' | ',' | '+' | '-' | '*' | '/' | '^' | '&' | '<' | '>' | ':' | '%')
        );
        let mut insertion = String::new();
        if needs_sep {
            insertion.push(if state.turkish_formulas { ';' } else { ',' });
        }
        let ref_offset = insertion.len();
        insertion.push_str(&ref_str);
        state.edit_buffer.insert_str(insert_at, &insertion);
        let b0 = insert_at + ref_offset;
        state.formula_pick_range = Some((b0, b0 + ref_str.len(), vr, col, vr, col));
    } else {
        let replace_span = state.formula_pick_range.and_then(|(b0, b1, _, _, _, _)| {
            if b0 <= b1
                && b1 <= state.edit_buffer.len()
                && state.edit_buffer.is_char_boundary(b0)
                && state.edit_buffer.is_char_boundary(b1)
                && (b1 == state.edit_buffer.len() || state.edit_buffer[b1..].trim() == ")")
            {
                Some((b0, b1))
            } else {
                None
            }
        });

        if let Some((b0, b1)) = replace_span {
            state.edit_buffer.replace_range(b0..b1, &ref_str);
            state.formula_pick_range = Some((b0, b0 + ref_str.len(), vr, col, vr, col));
        } else if state.edit_buffer.trim_end().ends_with("()") {
            let trimmed_len = state.edit_buffer.trim_end().len();
            let b0 = trimmed_len - 1;
            state.edit_buffer.insert_str(b0, &ref_str);
            state.formula_pick_range = Some((b0, b0 + ref_str.len(), vr, col, vr, col));
        } else {
            let b0 = state.edit_buffer.len();
            state.edit_buffer.push_str(&ref_str);
            state.formula_pick_range = Some((b0, b0 + ref_str.len(), vr, col, vr, col));
        }
    }
    state.formula_picking_drag = true;
    state.formula_cursor_to_end = true;
    state.formula_ac_index = 0;
}

/// Fareyle sürüklerken canlı aralığı (`A3` → `A3:A7`) günceller.
pub fn extend_formula_cell_pick(state: &mut AppState, target_vr: usize, target_col: usize) {
    let Some((b0, b1, avr, acol, fvr, fcol)) = state.formula_pick_range else {
        return;
    };
    if target_vr == fvr && target_col == fcol {
        return;
    }
    if b0 > b1
        || b1 > state.edit_buffer.len()
        || !state.edit_buffer.is_char_boundary(b0)
        || !state.edit_buffer.is_char_boundary(b1)
    {
        return;
    }
    let s_idx = state.wb.active_sheet;
    let apr = state.wb.sheets[s_idx].visual_to_physical_row(avr);
    let tpr = state.wb.sheets[s_idx].visual_to_physical_row(target_vr);
    let (r0, r1) = (apr.min(tpr), apr.max(tpr));
    let (c0, c1) = (acol.min(target_col), acol.max(target_col));
    let prefix = format_cross_sheet_prefix(state);
    let ref_str = if r0 == r1 && c0 == c1 {
        format!("{}{}{}", prefix, col_index_to_letters(c0), r0 + 1)
    } else {
        format!(
            "{}{}{}:{}{}",
            prefix,
            col_index_to_letters(c0),
            r0 + 1,
            col_index_to_letters(c1),
            r1 + 1
        )
    };
    state.edit_buffer.replace_range(b0..b1, &ref_str);
    state.formula_pick_range = Some((b0, b0 + ref_str.len(), avr, acol, target_vr, target_col));
    state.formula_cursor_to_end = true;
}

/// Tamponun sonundaki fonksiyon adı önekini (`=TOPL` → `(1, "TOPL")`, `=A1+ORT` → `(4, "ORT")`) bulur.
pub fn trailing_formula_ident(buf: &str) -> Option<(usize, &str)> {
    if !buf.trim_start().starts_with('=') {
        return None;
    }
    let mut start = buf.len();
    for (idx, ch) in buf.char_indices().rev() {
        if ch.is_alphabetic() || ch == '_' || ch == '.' {
            start = idx;
        } else {
            break;
        }
    }
    if start < buf.len() {
        let slice = &buf[start..];
        // Hücre adresi gibi rakamla devam etmiyorsa veya saf harf/nokta ise işlev öneki say
        if !slice.is_empty() && !slice.chars().all(|c| c.is_ascii_digit()) {
            // Önündeki karakter rakamsa (ör. A1X) işlev değil
            if start > 0 {
                if let Some(prev) = buf[..start].chars().next_back() {
                    if prev.is_ascii_digit() {
                        return None;
                    }
                }
            }
            return Some((start, slice));
        }
    }
    None
}

/// İmlecin içinde bulunduğu en içteki açık fonksiyon çağrısını (`(FuncMeta, aktif_parametre_indeksi)`) bulur.
pub fn active_function_call(buf: &str) -> Option<(&'static FuncMeta, usize)> {
    if !buf.trim_start().starts_with('=') {
        return None;
    }
    let bytes = buf.as_bytes();
    let mut depth: i32 = 0;
    let mut arg_index: usize = 0;
    let mut in_str = false;
    let mut open_pos: Option<usize> = None;

    for (idx, ch) in buf.char_indices().rev() {
        if ch == '"' {
            in_str = !in_str;
            continue;
        }
        if in_str {
            continue;
        }
        match ch {
            ')' => depth += 1,
            '(' => {
                if depth == 0 {
                    open_pos = Some(idx);
                    break;
                } else {
                    depth -= 1;
                }
            }
            ';' | ',' if depth == 0 => {
                arg_index += 1;
            }
            _ => {}
        }
    }

    let paren_idx = open_pos?;
    let before = &buf[..paren_idx];
    let mut name_start = paren_idx;
    for (idx, ch) in before.char_indices().rev() {
        if ch.is_alphabetic() || ch.is_ascii_digit() || ch == '_' || ch == '.' {
            name_start = idx;
        } else {
            break;
        }
    }
    if name_start >= bytes.len() || name_start == paren_idx {
        return None;
    }
    let raw_name = &buf[name_start..paren_idx];
    let canon = resolve_canonical_func_name(raw_name);
    let meta = FUNCTION_CATALOG.iter().find(|m| m.en == canon.as_str())?;
    Some((meta, arg_index))
}

/// `TextEdit` çizilmeden ÖNCE çağrılır: odak kilidi koyar ve `↑`/`↓`/`Tab`/`F4` tuşlarını
/// odak kaybolmadan temizce tüketir. `Tab` ile tamamlama yapıldıysa `true` döndürür.
pub fn handle_formula_keys_before_textedit(
    ctx: &egui::Context,
    state: &mut AppState,
    editor_id: Id,
) -> bool {
    let has_focus = ctx.memory(|m| m.has_focus(editor_id));
    if !has_focus || !state.edit_buffer.trim_start().starts_with('=') {
        return false;
    }

    // Tab ve tüm yön tuşlarının odağı başka bileşene (şerit vb.) kaçırmasını engelle!
    ctx.memory_mut(|m| {
        m.set_focus_lock_filter(
            editor_id,
            EventFilter {
                tab: true,
                vertical_arrows: true,
                horizontal_arrows: true,
                escape: true,
            },
        );
    });

    // F4: Son hücre başvurusunda $A$1 ↔ A$1 ↔ $A1 ↔ A1 kilidini çevir
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F4)) {
        state.edit_buffer = anvilgrid_formula::toggle_last_ref_absolute(&state.edit_buffer);
        state.formula_cursor_to_end = true;
        return false;
    }

    let Some((start_byte, prefix_owned)) =
        trailing_formula_ident(&state.edit_buffer).map(|(s, p)| (s, p.to_string()))
    else {
        state.formula_ac_index = 0;
        state.formula_ac_last_prefix.clear();
        return false;
    };

    if state.formula_ac_last_prefix != prefix_owned {
        state.formula_ac_last_prefix = prefix_owned.clone();
        state.formula_ac_index = 0;
    }

    let suggestions = autocomplete_functions(&prefix_owned, state.turkish_formulas, 8);
    if suggestions.is_empty() {
        return false;
    }
    if state.formula_ac_index >= suggestions.len() {
        state.formula_ac_index = 0;
    }

    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)) {
        state.formula_ac_index = (state.formula_ac_index + 1) % suggestions.len();
        return false;
    }
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp)) {
        state.formula_ac_index = if state.formula_ac_index == 0 {
            suggestions.len() - 1
        } else {
            state.formula_ac_index - 1
        };
        return false;
    }
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab)) {
        let chosen = suggestions[state.formula_ac_index];
        let disp = if state.turkish_formulas {
            chosen.tr
        } else {
            chosen.en
        };
        state.edit_buffer.truncate(start_byte);
        state.edit_buffer.push_str(disp);
        state.edit_buffer.push('(');
        state.formula_pick_range = None;
        state.formula_ac_index = 0;
        state.formula_ac_last_prefix.clear();
        state.formula_cursor_to_end = true;
        return true;
    }

    false
}

/// Gerekirse `TextEdit` imlecini aktif başvuru sonuna (parantez içi veya metin sonu) taşır ve odağı korur.
pub fn apply_cursor_to_end_if_needed(ctx: &egui::Context, state: &mut AppState, editor_id: Id) {
    if !state.formula_cursor_to_end {
        return;
    }
    state.formula_cursor_to_end = false;
    let target_byte = state
        .formula_pick_range
        .and_then(|(_, b1, _, _, _, _)| {
            if b1 <= state.edit_buffer.len() && state.edit_buffer.is_char_boundary(b1) {
                Some(b1)
            } else {
                None
            }
        })
        .unwrap_or_else(|| {
            let trimmed = state.edit_buffer.trim_end();
            if trimmed.starts_with('=') && trimmed.ends_with("()") {
                trimmed.len() - 1
            } else {
                state.edit_buffer.len()
            }
        });
    let char_idx = state.edit_buffer[..target_byte].chars().count();
    if let Some(mut ts) = egui::TextEdit::load_state(ctx, editor_id) {
        ts.cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(char_idx))));
        ts.store(ctx, editor_id);
    }
    ctx.memory_mut(|m| m.request_focus(editor_id));
}

/// Formül otomatik tamamlama açılır listesini (↑↓ ile seçili satır + açıklama) VEYA
/// aktif işlev parametre ipucu çubuğunu çizer. Tıklamayla tamamlama yapıldıysa `true` döndürür.
pub fn draw_formula_assist_popup(
    ctx: &egui::Context,
    state: &mut AppState,
    pal: &ExcelPalette,
    anchor_pos: Pos2,
    editor_id: Id,
    area_id_salt: &str,
) -> bool {
    if !is_formula_editing(state) || !state.settings.formula_autocomplete {
        return false;
    }
    let screen = ctx.screen_rect();

    // 1. İşlev adı öneki yazılıyorsa: Otomatik Tamamlama Listesi
    if let Some((start_byte, prefix_owned)) =
        trailing_formula_ident(&state.edit_buffer).map(|(s, p)| (s, p.to_string()))
    {
        if state.formula_ac_last_prefix != prefix_owned {
            state.formula_ac_last_prefix = prefix_owned.clone();
            state.formula_ac_index = 0;
        }
        let suggestions = autocomplete_functions(&prefix_owned, state.turkish_formulas, 8);
        if !suggestions.is_empty() {
            let sel_idx = state.formula_ac_index.min(suggestions.len() - 1);
            state.formula_ac_index = sel_idx;
            let popup_w = 390.0_f32;
            let pos = Pos2::new(
                anchor_pos.x.min(screen.max.x - popup_w - 8.0).max(8.0),
                anchor_pos.y.min(screen.max.y - 240.0).max(32.0),
            );
            let mut accepted: Option<&'static str> = None;

            let area = egui::Area::new(Id::new(area_id_salt))
                .order(Order::Foreground)
                .fixed_pos(pos)
                .constrain_to(screen.shrink(6.0))
                .show(ctx, |ui| {
                    Frame::new()
                        .fill(pal.ribbon_card_bg)
                        .stroke(Stroke::new(1.0_f32, pal.ribbon_border))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::same(6))
                        .shadow(egui::Shadow {
                            offset: [0, 6],
                            blur: 16,
                            spread: 0,
                            color: Color32::from_black_alpha(110),
                        })
                        .show(ui, |ui| {
                            ui.set_width(popup_w);
                            for (idx, meta) in suggestions.iter().enumerate() {
                                let disp = if state.turkish_formulas {
                                    meta.tr
                                } else {
                                    meta.en
                                };
                                let syn = if state.turkish_formulas {
                                    meta.syntax_tr
                                } else {
                                    meta.syntax_en
                                };
                                let is_sel = idx == sel_idx;
                                let (r, resp) = ui.allocate_exact_size(
                                    Vec2::new(popup_w - 4.0, 24.0),
                                    Sense::click(),
                                );
                                if resp.hovered() {
                                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                                }
                                if is_sel {
                                    ui.painter().rect_filled(
                                        r,
                                        CornerRadius::same(4),
                                        pal.btn_active_bg,
                                    );
                                    let bar = Rect::from_min_size(
                                        Pos2::new(r.min.x + 1.0, r.min.y + 4.0),
                                        Vec2::new(3.0, r.height() - 8.0),
                                    );
                                    ui.painter().rect_filled(bar, 1.5, pal.excel_green_bright);
                                } else if resp.hovered() {
                                    ui.painter().rect_filled(
                                        r,
                                        CornerRadius::same(4),
                                        pal.btn_hover_bg,
                                    );
                                }
                                ui.painter().text(
                                    Pos2::new(r.min.x + 9.0, r.center().y.round()),
                                    Align2::LEFT_CENTER,
                                    disp,
                                    bold_font(11.5),
                                    if is_sel {
                                        pal.excel_green_bright
                                    } else {
                                        pal.text_primary
                                    },
                                );
                                let syn_short: String = if syn.chars().count() > 35 {
                                    let mut s: String = syn.chars().take(34).collect();
                                    s.push('…');
                                    s
                                } else {
                                    syn.to_string()
                                };
                                ui.painter().text(
                                    Pos2::new(r.min.x + 146.0, r.center().y.round()),
                                    Align2::LEFT_CENTER,
                                    syn_short,
                                    regular_font(10.5),
                                    pal.text_muted,
                                );
                                if resp.clicked() {
                                    accepted = Some(disp);
                                }
                            }

                            // Alt bilgi: seçili işlevin Türkçe açıklaması + klavye kısayol ipucu
                            ui.add_space(4.0);
                            let sep_y = ui.cursor().min.y;
                            ui.painter().line_segment(
                                [
                                    Pos2::new(ui.min_rect().min.x, sep_y),
                                    Pos2::new(ui.min_rect().min.x + popup_w - 4.0, sep_y),
                                ],
                                Stroke::new(1.0_f32, pal.ribbon_border),
                            );
                            ui.add_space(4.0);
                            let active_meta = suggestions[sel_idx];
                            ui.label(
                                egui::RichText::new(active_meta.description_tr)
                                    .font(regular_font(10.5))
                                    .color(pal.text_primary),
                            );
                            ui.label(
                                egui::RichText::new("↑↓ Gez   ·   Tab / Tıkla: Tamamla   ·   Esc: İptal")
                                    .font(regular_font(9.5))
                                    .color(pal.text_muted),
                            );
                        });
                });

            state.formula_popup_rect = Some(area.response.rect);

            if let Some(disp) = accepted {
                state.edit_buffer.truncate(start_byte);
                state.edit_buffer.push_str(disp);
                state.edit_buffer.push('(');
                state.formula_pick_range = None;
                state.formula_ac_index = 0;
                state.formula_ac_last_prefix.clear();
                state.formula_cursor_to_end = true;
                ctx.memory_mut(|m| m.request_focus(editor_id));
                return true;
            }
            return false;
        }
    }

    // 2. Açık bir işlev parantezi içindeysek (`=TOPLA(`): Canlı Parametre İpucu Çubuğu!
    if let Some((meta, arg_idx)) = active_function_call(&state.edit_buffer) {
        let syn = if state.turkish_formulas {
            meta.syntax_tr
        } else {
            meta.syntax_en
        };
        let sep_char = if state.turkish_formulas { ';' } else { ',' };
        let pos = Pos2::new(
            anchor_pos.x.min(screen.max.x - 420.0).max(8.0),
            anchor_pos.y.min(screen.max.y - 72.0).max(32.0),
        );
        let _ = egui::Area::new(Id::new((area_id_salt, "arg_hint")))
            .order(Order::Tooltip)
            .interactable(false)
            .fixed_pos(pos)
            .constrain_to(screen.shrink(6.0))
            .show(ctx, |ui| {
                Frame::new()
                    .fill(pal.ribbon_card_bg)
                    .stroke(Stroke::new(1.0_f32, pal.excel_green_bright))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(9, 5))
                    .shadow(egui::Shadow {
                        offset: [0, 4],
                        blur: 10,
                        spread: 0,
                        color: Color32::from_black_alpha(95),
                    })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            if let Some(open_p) = syn.find('(') {
                                let close_p = syn.rfind(')').unwrap_or(syn.len());
                                let fname = &syn[..=open_p];
                                let inner = &syn[open_p + 1..close_p];
                                ui.label(
                                    egui::RichText::new(fname)
                                        .font(bold_font(11.5))
                                        .color(pal.text_primary),
                                );
                                let params: Vec<&str> = inner.split(sep_char).collect();
                                let last_idx = params.len().saturating_sub(1);
                                for (i, p) in params.iter().enumerate() {
                                    let is_cur = i == arg_idx
                                        || (arg_idx >= params.len()
                                            && i == last_idx
                                            && p.contains("..."));
                                    let txt = if i + 1 < params.len() {
                                        format!("{p}{sep_char}")
                                    } else {
                                        (*p).to_string()
                                    };
                                    ui.label(
                                        egui::RichText::new(txt)
                                            .font(if is_cur {
                                                bold_font(11.5)
                                            } else {
                                                regular_font(11.0)
                                            })
                                            .color(if is_cur {
                                                pal.excel_green_bright
                                            } else {
                                                pal.text_muted
                                            }),
                                    );
                                }
                                ui.label(
                                    egui::RichText::new(")")
                                        .font(bold_font(11.5))
                                        .color(pal.text_primary),
                                );
                            } else {
                                ui.label(
                                    egui::RichText::new(syn)
                                        .font(bold_font(11.5))
                                        .color(pal.excel_green_bright),
                                );
                            }
                        });
                        ui.label(
                            egui::RichText::new(
                                "Tıkla/Sürükle: Aralık · Ctrl+Tık/Sürükle: Çoklu aralık · F4: $ sabitle · Enter: Onayla",
                            )
                            .font(regular_font(9.5))
                            .color(pal.text_muted),
                        );
                    });
            });
    }
    false
}

/// Formül düzenlerken otomatik tamamlama öneri listesi açık mı?
pub fn has_active_formula_autocomplete(state: &AppState) -> bool {
    if !is_formula_editing(state) || !state.settings.formula_autocomplete {
        return false;
    }
    let Some((_, prefix)) = trailing_formula_ident(&state.edit_buffer) else {
        return false;
    };
    !autocomplete_functions(prefix, state.turkish_formulas, 1).is_empty()
}

/// Formül düzenleme modunda (`Başvuru Seç`) yön tuşlarıyla hücre/aralık başvurusu seçer veya genişletir.
pub fn step_formula_arrow_pick(
    state: &mut AppState,
    d_row: isize,
    d_col: isize,
    shift: bool,
    vis_rows_total: usize,
    col_count: usize,
) -> bool {
    if !formula_can_pick_cell(state, false) || has_active_formula_autocomplete(state) {
        return false;
    }
    let max_r = vis_rows_total.saturating_sub(1) as isize;
    let max_c = col_count.saturating_sub(1) as isize;
    if let Some((_, _, avr, acol, fvr, fcol)) = state.formula_pick_range {
        let (br, bc) = if shift { (fvr, fcol) } else { (avr, acol) };
        let nr = (br as isize + d_row).clamp(0, max_r) as usize;
        let nc = (bc as isize + d_col).clamp(0, max_c) as usize;
        if shift {
            extend_formula_cell_pick(state, nr, nc);
        } else {
            begin_formula_cell_pick(state, nr, nc, false);
            state.formula_picking_drag = false;
        }
        state.ensure_cell_visible(nr, nc);
        return true;
    }
    let anchor = state.selection.anchor;
    let nr = (anchor.row as isize + d_row).clamp(0, max_r) as usize;
    let nc = (anchor.col as isize + d_col).clamp(0, max_c) as usize;
    begin_formula_cell_pick(state, nr, nc, false);
    state.formula_picking_drag = false;
    state.ensure_cell_visible(nr, nc);
    true
}
