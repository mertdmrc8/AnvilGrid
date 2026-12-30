//! Excel uyumlu çift yönlü `CF_HTML` + `CF_UNICODETEXT` zengin tablo pano motoru.
//!
//! - **AnvilGrid → Excel / Word / AnvilWrite / Tarayıcı:**
//!   Kenarlıklar (4 kenar bağımsız: `Thin`/`Medium`/`Thick`/`Double` + renk), dolgu rengi,
//!   yazı tipi/boyut/kalın/italik/altı çizili/üstü çizili/metin rengi, yatay+dikey hizalama,
//!   metin kaydırma (`white-space:normal`), birleştirilmiş hücreler (`colspan`/`rowspan`),
//!   sütun genişlikleri, satır yükseklikleri, `x:num`, `mso-number-format` ve çok satırlı
//!   `Alt+Enter` (`<br style='mso-data-placement:same-cell'>`) dahil eksiksiz Windows `CF_HTML`
//!   + `CF_UNICODETEXT` çıktısı üretir (tam UTF-8 bayt ofsetleriyle!).
//! - **Excel / Word / Tarayıcı → AnvilGrid:**
//!   Windows panosundaki `HTML Format` (`CF_HTML`) verisini okur; `<style>` CSS sınıf kurallarını
//!   (`.xl65`, `td`, `th`, `tr`) satır içi `style=""` ile birleştirir; kenarlık, dolgu, yazı tipi,
//!   hizalama, `colspan`/`rowspan`, `x:num`, `<br>` ve Türkçe HTML varlıklarını ayrıştırır.

use std::collections::HashMap;
use std::fmt::Write as FmtWrite;

use anvilgrid_core::{
    AHashSet, BorderLine, CellBorders, CellStyle, CellValue, ColorRgb, HAlign, NumberFormat,
    VAlign, Workbook, DEFAULT_COL_WIDTH,
};

/// `CF_HTML` zengin kopyalama için üst hücre sınırı (dev seçimlerde hızlı düz TSV'ye düşer).
pub const MAX_CF_HTML_COPY_CELLS: usize = 20_000;
/// `CF_HTML` kopyalama/okuma için üst bayt sınırı (16 MiB).
pub const MAX_CF_HTML_PAYLOAD_BYTES: usize = 16 * 1024 * 1024;
/// Harici `CF_HTML` ayrıştırma için üst hücre sınırı (50.000 hücre).
pub const MAX_CF_HTML_PARSE_CELLS: usize = 50_000;
/// Varsayılan satır yüksekliği (px).
const DEFAULT_ROW_HEIGHT_PX: f32 = 22.0;

/// Ayrıştırılmış tek bir harici HTML tablo hücresi.
#[derive(Clone, Debug)]
pub struct ParsedHtmlCell {
    pub value: CellValue,
    pub raw_text: String,
    pub style: CellStyle,
    pub has_explicit_style: bool,
}

/// Ayrıştırılmış harici `CF_HTML` tablo verisi.
#[derive(Clone, Debug)]
pub struct ParsedHtmlTable {
    pub rows: usize,
    pub cols: usize,
    /// Satır-öncelikli `rows * cols` hücre dizisi.
    pub cells: Vec<ParsedHtmlCell>,
    /// Göreli birleştirilmiş aralıklar: `(r0, c0, r1, c1)`.
    pub merged_ranges: Vec<(usize, usize, usize, usize)>,
    /// Kaynak satır yükseklikleri (px).
    pub row_heights: Vec<Option<f32>>,
    /// Kaynak sütun genişlikleri (px).
    pub col_widths: Vec<Option<f32>>,
}

// ============================================================================
// 1. ANVILGRID -> EXCEL (CF_HTML ÜRETİCİ)
// ============================================================================

fn border_line_to_css(line: BorderLine, color_hex: &str) -> String {
    match line {
        BorderLine::None => "none".to_string(),
        BorderLine::Thin => format!("0.5pt solid {}", color_hex),
        BorderLine::Medium => format!("1.5pt solid {}", color_hex),
        BorderLine::Thick => format!("2.25pt solid {}", color_hex),
        BorderLine::Double => format!("1.5pt double {}", color_hex),
    }
}

fn color_to_hex(c: ColorRgb) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b)
}

fn escape_html_text(src: &str, out: &mut String) {
    for ch in src.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\r' => {}
            '\n' => out.push_str("<br style='mso-data-placement:same-cell'>"),
            _ => out.push(ch),
        }
    }
}

fn escape_css_string_val(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    for ch in src.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\'' | '\r' | '\n' => {}
            _ => out.push(ch),
        }
    }
    out
}

/// HTML açılış/kapanış etiketinin `>` sonunu tek/çift tırnak içindeki nitelik değerlerini
/// (ör. `style='mso-number-format:"[>1000]#,##0";'`) atlayarak güvenle bulur.
fn find_html_tag_close(s: &str, start: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = start;
    let mut in_quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_quote {
            if b == q {
                in_quote = None;
            }
        } else if b == b'\'' || b == b'"' {
            in_quote = Some(b);
        } else if b == b'>' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn is_leading_zero_numeric_text(s: &str) -> bool {
    let t = s.trim();
    t.len() >= 2 && t.starts_with('0') && t.bytes().all(|b| b.is_ascii_digit())
}

fn mso_number_format_css(num_fmt: &NumberFormat, val: &CellValue) -> Option<String> {
    match num_fmt {
        NumberFormat::Integer => Some("#,##0".to_string()),
        NumberFormat::Decimal2 => Some("#,##0.00".to_string()),
        NumberFormat::Percent => Some("0.00%".to_string()),
        NumberFormat::CurrencyTry => Some("#,##0.00\\ \"₺\"".to_string()),
        NumberFormat::CurrencyUsd => Some("\"$\"#,##0.00".to_string()),
        NumberFormat::DateTr => Some("dd\\.mm\\.yyyy".to_string()),
        NumberFormat::DateIso => Some("yyyy\\-mm\\-dd".to_string()),
        NumberFormat::Custom(pat) => {
            if pat.trim() == "@" {
                Some("\\@".to_string())
            } else if !pat.trim().is_empty() {
                Some(escape_css_string_val(pat.trim()))
            } else {
                None
            }
        }
        NumberFormat::General => {
            if let CellValue::Text(s) = val {
                if is_leading_zero_numeric_text(s) {
                    return Some("\\@".to_string());
                }
            }
            None
        }
    }
}

/// Seçili hücre aralığından Excel/Word uyumlu tam `CF_HTML` pano yükü (tam UTF-8 bayt ofsetli
/// Windows başlığı dahil) oluşturur. Boyut veya hücre sınırı aşılırsa `None` döner.
#[allow(clippy::too_many_arguments)]
pub fn build_cf_html_clipboard_payload(
    wb: &Workbook,
    sheet_idx: usize,
    row_phys_origins: &[usize],
    c0: usize,
    end_c: usize,
    merged_ranges: &[(usize, usize, usize, usize)],
    row_heights: &[Option<f32>],
    col_widths: &[Option<f32>],
) -> Option<String> {
    let sheet = wb.sheets.get(sheet_idx)?;
    let rows = row_phys_origins.len();
    if rows == 0 || c0 > end_c {
        return None;
    }
    let cols = end_c - c0 + 1;
    let total_cells = rows.checked_mul(cols)?;
    if total_cells == 0 || total_cells > MAX_CF_HTML_COPY_CELLS {
        return None;
    }

    // Birleştirilmiş hücre haritası (seçim penceresine kırpılmış)
    let mut merge_spans: HashMap<(usize, usize), (usize, usize)> = HashMap::new();
    let mut covered: AHashSet<(usize, usize)> = AHashSet::new();
    for &(mr0, mc0, mr1, mc1) in merged_ranges {
        if mr0 >= rows || mc0 >= cols {
            continue;
        }
        let r1 = mr1.min(rows - 1);
        let c1 = mc1.min(cols - 1);
        if r1 < mr0 || c1 < mc0 || (r1 == mr0 && c1 == mc0) {
            continue;
        }
        let rspan = r1 - mr0 + 1;
        let cspan = c1 - mc0 + 1;
        merge_spans.insert((mr0, mc0), (rspan, cspan));
        for rr in mr0..=r1 {
            for cc in mc0..=c1 {
                if rr != mr0 || cc != mc0 {
                    covered.insert((rr, cc));
                }
            }
        }
    }

    let html_prefix = concat!(
        "<html xmlns:o=\"urn:schemas-microsoft-com:office:office\"\r\n",
        "xmlns:x=\"urn:schemas-microsoft-com:office:excel\"\r\n",
        "xmlns=\"http://www.w3.org/TR/REC-html40\">\r\n",
        "<head>\r\n",
        "<meta http-equiv=Content-Type content=\"text/html; charset=utf-8\">\r\n",
        "<meta name=ProgId content=Excel.Sheet>\r\n",
        "<style>\r\n",
        "table { mso-displayed-decimal-separator:\"\\,\"; mso-displayed-thousand-separator:\"\\.\"; }\r\n",
        "td { padding-top:1px; padding-right:1px; padding-left:1px; mso-ignore:padding; color:#000000; ",
        "font-size:11pt; font-weight:400; font-style:normal; text-decoration:none; ",
        "font-family:'Segoe UI', sans-serif; mso-font-charset:162; text-align:general; ",
        "vertical-align:middle; border:none; white-space:nowrap; }\r\n",
        "</style>\r\n",
        "</head>\r\n",
        "<body>\r\n",
        "<!--StartFragment-->"
    );

    let mut table_html = String::with_capacity((total_cells * 128).min(512 * 1024));
    table_html.push_str(
        "<table border=0 cellpadding=0 cellspacing=0 style='border-collapse:collapse;table-layout:fixed'>\r\n",
    );

    // Sütun genişlikleri (<colgroup><col ...>)
    table_html.push_str("<colgroup>\r\n");
    for dc in 0..cols {
        let w_px = col_widths
            .get(dc)
            .and_then(|w| *w)
            .unwrap_or(DEFAULT_COL_WIDTH)
            .clamp(16.0, 1200.0);
        let w_pt = w_px * 0.75;
        let _ = writeln!(
            table_html,
            " <col width=\"{}\" style='mso-width-source:userset;width:{:.2}pt'>\r",
            w_px.round() as u32,
            w_pt
        );
    }
    table_html.push_str("</colgroup>\r\n");

    let mut cell_buf = String::with_capacity(64);
    for (rel_r, &pr) in row_phys_origins.iter().enumerate() {
        let h_px = row_heights
            .get(rel_r)
            .and_then(|h| *h)
            .unwrap_or(DEFAULT_ROW_HEIGHT_PX)
            .clamp(10.0, 600.0);
        let h_pt = h_px * 0.75;
        let _ = writeln!(
            table_html,
            " <tr height=\"{}\" style='mso-height-source:userset;height:{:.2}pt'>\r",
            h_px.round() as u32,
            h_pt
        );

        for dc in 0..cols {
            if covered.contains(&(rel_r, dc)) {
                continue;
            }
            let col = c0 + dc;
            let sid = sheet.get_style_id(pr, col);
            let style = wb.style_table.get(sid);
            let val = sheet.get_cell(pr, col, &wb.string_pool);
            sheet.format_cell_into(pr, col, &wb.string_pool, &wb.style_table, &mut cell_buf);

            // Birleştirilmiş hücrelerde alt/sağ dış kenarlıkları köşe hücrelerinden devral
            let (rspan, cspan) = merge_spans.get(&(rel_r, dc)).copied().unwrap_or((1, 1));
            let mut borders = style.borders;
            if rspan > 1 || cspan > 1 {
                let bot_pr = row_phys_origins
                    .get(rel_r + rspan - 1)
                    .copied()
                    .unwrap_or(pr);
                let right_col = col + cspan - 1;
                if !borders.bottom.is_visible() {
                    let bs = wb.style_table.get(sheet.get_style_id(bot_pr, col)).borders;
                    if bs.bottom.is_visible() {
                        borders.bottom = bs.bottom;
                        if borders.color.is_none() {
                            borders.color = bs.color;
                        }
                    }
                }
                if !borders.right.is_visible() {
                    let rs = wb.style_table.get(sheet.get_style_id(pr, right_col)).borders;
                    if rs.right.is_visible() {
                        borders.right = rs.right;
                        if borders.color.is_none() {
                            borders.color = rs.color;
                        }
                    }
                }
            }

            table_html.push_str("  <td");
            if rspan > 1 {
                let _ = write!(table_html, " rowspan=\"{}\"", rspan);
            }
            if cspan > 1 {
                let _ = write!(table_html, " colspan=\"{}\"", cspan);
            }

            // Sayısal hücreler için Excel `x:num` (açık Metin `@` biçimi hariç)
            let is_explicit_text = matches!(&style.num_fmt, NumberFormat::Custom(p) if p.trim() == "@");
            if !is_explicit_text {
                match &val {
                    CellValue::Int(n) => {
                        let _ = write!(table_html, " x:num=\"{}\"", n);
                    }
                    CellValue::Float(f) if f.is_finite() => {
                        let _ = write!(table_html, " x:num=\"{}\"", f);
                    }
                    _ => {}
                }
            }

            // Satır içi CSS stilleri (4 kenarlık bağımsız, dolgu, yazı tipi, hizalama, sayı biçimi)
            let mut css = String::with_capacity(192);
            let b_hex = borders
                .color
                .map(color_to_hex)
                .unwrap_or_else(|| "#000000".to_string());
            let _ = write!(
                css,
                "border-top:{};border-right:{};border-bottom:{};border-left:{};",
                border_line_to_css(borders.top, &b_hex),
                border_line_to_css(borders.right, &b_hex),
                border_line_to_css(borders.bottom, &b_hex),
                border_line_to_css(borders.left, &b_hex),
            );

            if let Some(bg) = style.bg_color {
                let _ = write!(css, "background:{};", color_to_hex(bg));
            }
            if let Some(fc) = style.font_color {
                let _ = write!(css, "color:{};", color_to_hex(fc));
            }
            let font_esc = escape_css_string_val(if style.font_name.trim().is_empty() {
                "Segoe UI"
            } else {
                &style.font_name
            });
            let _ = write!(
                css,
                "font-family:\"{}\",sans-serif;font-size:{}pt;font-weight:{};",
                font_esc,
                style.font_size.clamp(6, 72),
                if style.bold { 700 } else { 400 }
            );
            if style.italic {
                css.push_str("font-style:italic;");
            }
            match (style.underline, style.strikethrough) {
                (true, true) => css.push_str("text-decoration:underline line-through;"),
                (true, false) => css.push_str("text-decoration:underline;"),
                (false, true) => css.push_str("text-decoration:line-through;"),
                (false, false) => {}
            }
            match style.h_align {
                HAlign::Left => css.push_str("text-align:left;"),
                HAlign::Center => css.push_str("text-align:center;"),
                HAlign::Right => css.push_str("text-align:right;"),
                HAlign::General => {}
            }
            match style.v_align {
                VAlign::Top => css.push_str("vertical-align:top;"),
                VAlign::Center => css.push_str("vertical-align:middle;"),
                VAlign::Bottom => css.push_str("vertical-align:bottom;"),
            }
            if style.wrap_text || cell_buf.contains('\n') {
                css.push_str("white-space:normal;");
            } else {
                css.push_str("white-space:nowrap;");
            }
            if let Some(num_css) = mso_number_format_css(&style.num_fmt, &val) {
                let _ = write!(css, "mso-number-format:\"{}\";", num_css);
            }

            let _ = write!(table_html, " style='{}'>", css);
            escape_html_text(&cell_buf, &mut table_html);
            table_html.push_str("</td>\r\n");

            if table_html.len() > MAX_CF_HTML_PAYLOAD_BYTES {
                return None;
            }
        }
        table_html.push_str(" </tr>\r\n");
    }
    table_html.push_str("</table>");

    let html_suffix = "<!--EndFragment-->\r\n</body>\r\n</html>";

    // Sabit uzunluklu (105 bayt) Windows CF_HTML başlığı — TÜM ofsetler kesin UTF-8 BAYT cinsindendir!
    const HEADER_LEN: usize = 105;
    let start_html = HEADER_LEN;
    let start_fragment = start_html + html_prefix.len();
    let end_fragment = start_fragment + table_html.len();
    let end_html = end_fragment + html_suffix.len();
    if end_html > MAX_CF_HTML_PAYLOAD_BYTES {
        return None;
    }

    let header = format!(
        "Version:0.9\r\nStartHTML:{:010}\r\nEndHTML:{:010}\r\nStartFragment:{:010}\r\nEndFragment:{:010}\r\n",
        start_html, end_html, start_fragment, end_fragment
    );
    debug_assert_eq!(header.len(), HEADER_LEN);

    let mut payload = String::with_capacity(end_html);
    payload.push_str(&header);
    payload.push_str(html_prefix);
    payload.push_str(&table_html);
    payload.push_str(html_suffix);
    Some(payload)
}

// ============================================================================
// 2. WIN32 ATOMİK ÇİFT FORMATLI PANO YAZMA & CF_HTML OKUMA
// ============================================================================

#[cfg(windows)]
mod win32_clip {
    use std::ffi::c_void;
    use std::ptr;

    const CF_UNICODETEXT: u32 = 13;
    const GMEM_MOVEABLE: u32 = 0x0002;

    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(hwnd_new_owner: *mut c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn SetClipboardData(u_format: u32, h_mem: *mut c_void) -> *mut c_void;
        fn GetClipboardData(u_format: u32) -> *mut c_void;
        fn RegisterClipboardFormatW(lpsz_format: *const u16) -> u32;
        fn IsClipboardFormatAvailable(format: u32) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalAlloc(u_flags: u32, dw_bytes: usize) -> *mut c_void;
        fn GlobalLock(h_mem: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(h_mem: *mut c_void) -> i32;
        fn GlobalFree(h_mem: *mut c_void) -> *mut c_void;
        fn GlobalSize(h_mem: *mut c_void) -> usize;
    }

    fn register_html_format() -> u32 {
        let name: Vec<u16> = "HTML Format\0".encode_utf16().collect();
        unsafe { RegisterClipboardFormatW(name.as_ptr()) }
    }

    fn open_clipboard_with_retry() -> bool {
        let backoffs = [15u64, 30, 45];
        for attempt in 0..4 {
            if unsafe { OpenClipboard(ptr::null_mut()) } != 0 {
                return true;
            }
            if attempt < backoffs.len() {
                std::thread::sleep(std::time::Duration::from_millis(backoffs[attempt]));
            }
        }
        false
    }

    unsafe fn set_bytes_clipboard(format: u32, bytes: &[u8]) -> bool {
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
        if hmem.is_null() {
            return false;
        }
        let dst = GlobalLock(hmem) as *mut u8;
        if dst.is_null() {
            GlobalFree(hmem);
            return false;
        }
        ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
        GlobalUnlock(hmem);
        if SetClipboardData(format, hmem).is_null() {
            GlobalFree(hmem);
            return false;
        }
        true
    }

    pub fn write_dual(plain_tsv: &str, cf_html: Option<&str>) -> bool {
        if !open_clipboard_with_retry() {
            return false;
        }
        let ok = unsafe {
            if EmptyClipboard() == 0 {
                false
            } else {
                // 1. CF_UNICODETEXT (UTF-16LE + NUL)
                let utf16: Vec<u16> = plain_tsv
                    .encode_utf16()
                    .chain(std::iter::once(0u16))
                    .collect();
                let u16_bytes = std::slice::from_raw_parts(
                    utf16.as_ptr() as *const u8,
                    utf16.len() * std::mem::size_of::<u16>(),
                );
                let text_ok = set_bytes_clipboard(CF_UNICODETEXT, u16_bytes);

                // 2. HTML Format / CF_HTML (UTF-8 + NUL)
                if let Some(html) = cf_html {
                    let cf_html_fmt = register_html_format();
                    if cf_html_fmt != 0 {
                        let mut html_bytes = Vec::with_capacity(html.len() + 1);
                        html_bytes.extend_from_slice(html.as_bytes());
                        html_bytes.push(0);
                        let _ = set_bytes_clipboard(cf_html_fmt, &html_bytes);
                    }
                }
                text_ok
            }
        };
        unsafe {
            CloseClipboard();
        }
        ok
    }

    pub fn read_cf_html(max_bytes: usize) -> Option<String> {
        let cf_html_fmt = register_html_format();
        if cf_html_fmt == 0 || unsafe { IsClipboardFormatAvailable(cf_html_fmt) } == 0 {
            return None;
        }
        if !open_clipboard_with_retry() {
            return None;
        }
        let res = unsafe {
            let handle = GetClipboardData(cf_html_fmt);
            if handle.is_null() {
                None
            } else {
                let sz = GlobalSize(handle);
                if sz == 0 || sz > max_bytes.saturating_add(1) {
                    None
                } else {
                    let ptr = GlobalLock(handle) as *const u8;
                    if ptr.is_null() {
                        None
                    } else {
                        let slice = std::slice::from_raw_parts(ptr, sz);
                        let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
                        let out = String::from_utf8_lossy(&slice[..end]).into_owned();
                        GlobalUnlock(handle);
                        Some(out)
                    }
                }
            }
        };
        unsafe {
            CloseClipboard();
        }
        res
    }
}

/// Hem `CF_UNICODETEXT` hem `HTML Format` (`CF_HTML`) verisini tek atomik Windows pano işleminde yazar.
/// Birim testlerde (`cfg!(test)`) gerçek işletim sistemi panosuna dokunmaz.
pub fn write_text_and_html_to_os_clipboard(plain_tsv: &str, cf_html: Option<&str>) -> bool {
    if cfg!(test) {
        return true;
    }
    #[cfg(windows)]
    {
        if win32_clip::write_dual(plain_tsv, cf_html) {
            return true;
        }
    }
    #[cfg(not(windows))]
    {
        let _ = cf_html;
    }
    arboard::Clipboard::new()
        .ok()
        .and_then(|mut cb| cb.set_text(plain_tsv.to_string()).ok())
        .is_some()
}

/// İşletim sistemi panosundan `HTML Format` (`CF_HTML`) verisini okur.
/// Birim testlerde (`cfg!(test)`) gerçek işletim sistemi panosuna dokunmaz.
pub fn read_cf_html_from_os_clipboard() -> Option<String> {
    if cfg!(test) {
        return None;
    }
    #[cfg(windows)]
    {
        win32_clip::read_cf_html(MAX_CF_HTML_PAYLOAD_BYTES)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

// ============================================================================
// 3. EXCEL / WORD / TARAYICI -> ANVILGRID (CF_HTML AYRIŞTIRICI)
// ============================================================================

#[derive(Clone, Debug, Default)]
struct CssDeclMap {
    props: Vec<(String, String)>,
}

impl CssDeclMap {
    fn parse_inline(css: &str) -> Self {
        let mut props = Vec::new();
        let mut cur = String::new();
        let mut in_quote: Option<char> = None;
        for ch in css.chars() {
            if let Some(q) = in_quote {
                cur.push(ch);
                if ch == q {
                    in_quote = None;
                }
            } else if ch == '\'' || ch == '"' {
                in_quote = Some(ch);
                cur.push(ch);
            } else if ch == ';' {
                Self::push_decl(&mut props, &cur);
                cur.clear();
            } else {
                cur.push(ch);
            }
        }
        Self::push_decl(&mut props, &cur);
        Self { props }
    }

    fn push_decl(props: &mut Vec<(String, String)>, decl: &str) {
        if let Some((k, v)) = decl.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().trim_end_matches("!important").trim().to_string();
            if !key.is_empty() && !val.is_empty() {
                props.push((key, val));
            }
        }
    }
}

fn parse_css_color(raw: &str) -> Option<ColorRgb> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let low = s.to_ascii_lowercase();
    if low == "none" || low == "transparent" || low == "auto" || low == "initial" || low == "inherit" {
        return None;
    }
    if let Some(hex) = s.strip_prefix('#') {
        if !hex.is_ascii() {
            return None;
        }
        if hex.len() == 6 {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            return Some(ColorRgb::new(r, g, b));
        } else if hex.len() == 3 {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            return Some(ColorRgb::new(r, g, b));
        }
        return None;
    }
    if let Some(inner) = low
        .strip_prefix("rgb(")
        .or_else(|| low.strip_prefix("rgba("))
        .and_then(|rest| rest.strip_suffix(')'))
    {
        let parts: Vec<&str> = inner.split(',').collect();
        if parts.len() >= 3 {
            let r = parts[0].trim().parse::<u8>().ok()?;
            let g = parts[1].trim().parse::<u8>().ok()?;
            let b = parts[2].trim().parse::<u8>().ok()?;
            return Some(ColorRgb::new(r, g, b));
        }
    }
    match low.as_str() {
        "black" | "windowtext" => Some(ColorRgb::new(0, 0, 0)),
        "white" | "window" => Some(ColorRgb::new(255, 255, 255)),
        "red" => Some(ColorRgb::new(255, 0, 0)),
        "yellow" => Some(ColorRgb::new(255, 255, 0)),
        "green" => Some(ColorRgb::new(0, 128, 0)),
        "lime" => Some(ColorRgb::new(0, 255, 0)),
        "blue" => Some(ColorRgb::new(0, 0, 255)),
        "navy" => Some(ColorRgb::new(0, 0, 128)),
        "gray" | "grey" => Some(ColorRgb::new(128, 128, 128)),
        "silver" => Some(ColorRgb::new(192, 192, 192)),
        "orange" => Some(ColorRgb::new(255, 165, 0)),
        "purple" => Some(ColorRgb::new(128, 0, 128)),
        "maroon" => Some(ColorRgb::new(128, 0, 0)),
        "teal" => Some(ColorRgb::new(0, 128, 128)),
        "aqua" | "cyan" => Some(ColorRgb::new(0, 255, 255)),
        "fuchsia" | "magenta" => Some(ColorRgb::new(255, 0, 255)),
        "olive" => Some(ColorRgb::new(128, 128, 0)),
        _ => None,
    }
}

fn parse_css_length_pt(raw: &str) -> Option<f32> {
    let low = raw.trim().to_ascii_lowercase();
    if let Some(v) = low.strip_suffix("pt") {
        v.trim().parse::<f32>().ok().filter(|n| n.is_finite())
    } else if let Some(v) = low.strip_suffix("px") {
        v.trim()
            .parse::<f32>()
            .ok()
            .filter(|n| n.is_finite())
            .map(|px| px * 0.75)
    } else {
        low.parse::<f32>().ok().filter(|n| n.is_finite())
    }
}

fn parse_css_length_px(raw: &str) -> Option<f32> {
    let low = raw.trim().to_ascii_lowercase();
    if let Some(v) = low.strip_suffix("px") {
        v.trim().parse::<f32>().ok().filter(|n| n.is_finite())
    } else if let Some(v) = low.strip_suffix("pt") {
        v.trim()
            .parse::<f32>()
            .ok()
            .filter(|n| n.is_finite())
            .map(|pt| pt * (4.0 / 3.0))
    } else {
        low.parse::<f32>().ok().filter(|n| n.is_finite())
    }
}

fn parse_css_border_shorthand(val: &str) -> (BorderLine, Option<ColorRgb>) {
    let low = val.trim().to_ascii_lowercase();
    if low == "none" || low == "0" || low == "hidden" {
        return (BorderLine::None, None);
    }
    let mut style_kind: Option<&str> = None;
    let mut width_pt: Option<f32> = None;
    let mut color: Option<ColorRgb> = None;

    // `rgb(r, g, b)` içindeki boşlukları parçalamamak için özel token ayırıcı
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut paren_depth = 0usize;
    for ch in val.chars() {
        match ch {
            '(' => {
                paren_depth += 1;
                cur.push(ch);
            }
            ')' => {
                paren_depth = paren_depth.saturating_sub(1);
                cur.push(ch);
            }
            c if c.is_whitespace() && paren_depth == 0 => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }

    for tok in &tokens {
        let tl = tok.to_ascii_lowercase();
        match tl.as_str() {
            "none" | "hidden" => return (BorderLine::None, None),
            "solid" | "dashed" | "dotted" | "double" | "groove" | "ridge" | "inset" | "outset" => {
                style_kind = Some(match tl.as_str() {
                    "double" => "double",
                    "dashed" => "dashed",
                    "dotted" => "dotted",
                    _ => "solid",
                });
            }
            "thin" => width_pt = Some(0.5),
            "medium" => width_pt = Some(1.5),
            "thick" => width_pt = Some(2.25),
            _ => {
                if let Some(pt) = parse_css_length_pt(tok) {
                    width_pt = Some(pt);
                } else if let Some(c) = parse_css_color(tok) {
                    color = Some(c);
                }
            }
        }
    }

    if style_kind.is_none() && width_pt.map(|w| w <= 0.0).unwrap_or(true) {
        return (BorderLine::None, color);
    }
    let line = if style_kind == Some("double") {
        BorderLine::Double
    } else if let Some(w) = width_pt {
        if w <= 0.0 {
            BorderLine::None
        } else if w >= 2.0 {
            BorderLine::Thick
        } else if w >= 1.1 {
            BorderLine::Medium
        } else {
            BorderLine::Thin
        }
    } else {
        BorderLine::Thin
    };
    (line, color)
}

fn apply_css_declarations(style: &mut CellStyle, decls: &CssDeclMap, has_explicit: &mut bool) {
    for (k, v) in &decls.props {
        match k.as_str() {
            "border" => {
                let (line, col) = parse_css_border_shorthand(v);
                style.borders = CellBorders::all(line, col.or(style.borders.color));
                if line.is_visible() {
                    *has_explicit = true;
                }
            }
            "border-top" => {
                let (line, col) = parse_css_border_shorthand(v);
                style.borders.top = line;
                if let Some(c) = col {
                    style.borders.color = Some(c);
                }
                if line.is_visible() {
                    *has_explicit = true;
                }
            }
            "border-right" => {
                let (line, col) = parse_css_border_shorthand(v);
                style.borders.right = line;
                if let Some(c) = col {
                    style.borders.color = Some(c);
                }
                if line.is_visible() {
                    *has_explicit = true;
                }
            }
            "border-bottom" => {
                let (line, col) = parse_css_border_shorthand(v);
                style.borders.bottom = line;
                if let Some(c) = col {
                    style.borders.color = Some(c);
                }
                if line.is_visible() {
                    *has_explicit = true;
                }
            }
            "border-left" => {
                let (line, col) = parse_css_border_shorthand(v);
                style.borders.left = line;
                if let Some(c) = col {
                    style.borders.color = Some(c);
                }
                if line.is_visible() {
                    *has_explicit = true;
                }
            }
            "border-color" => {
                if let Some(c) = parse_css_color(v) {
                    style.borders.color = Some(c);
                }
            }
            "background" | "background-color" => {
                // `background:#FFFF00 none repeat scroll 0 0` gibi çoklu değerlerde ilk geçerli rengi al
                let mut found = parse_css_color(v);
                if found.is_none() {
                    for tok in v.split_whitespace() {
                        if let Some(c) = parse_css_color(tok) {
                            found = Some(c);
                            break;
                        }
                    }
                }
                if let Some(c) = found {
                    style.bg_color = Some(c);
                    *has_explicit = true;
                } else if v.eq_ignore_ascii_case("none") || v.eq_ignore_ascii_case("transparent") {
                    style.bg_color = None;
                }
            }
            "color" => {
                if let Some(c) = parse_css_color(v) {
                    if c != ColorRgb::new(0, 0, 0) {
                        style.font_color = Some(c);
                        *has_explicit = true;
                    } else {
                        style.font_color = None;
                    }
                }
            }
            "font-family" => {
                if let Some(first) = v.split(',').next() {
                    let clean = first.trim().trim_matches(|c| c == '\'' || c == '"').trim();
                    if !clean.is_empty() {
                        style.font_name = clean.to_string();
                        *has_explicit = true;
                    }
                }
            }
            "font-size" => {
                if let Some(pt) = parse_css_length_pt(v) {
                    style.font_size = pt.round().clamp(6.0, 72.0) as u8;
                    *has_explicit = true;
                }
            }
            "font-weight" => {
                let vl = v.to_ascii_lowercase();
                if vl == "bold" || vl == "bolder" || vl.parse::<u32>().map(|n| n >= 600).unwrap_or(false)
                {
                    style.bold = true;
                    *has_explicit = true;
                } else if vl == "normal" || vl.parse::<u32>().map(|n| n < 600).unwrap_or(false) {
                    style.bold = false;
                }
            }
            "font-style" => {
                let vl = v.to_ascii_lowercase();
                if vl == "italic" || vl == "oblique" {
                    style.italic = true;
                    *has_explicit = true;
                } else if vl == "normal" {
                    style.italic = false;
                }
            }
            "text-decoration" | "text-decoration-line" => {
                let vl = v.to_ascii_lowercase();
                if vl == "none" {
                    style.underline = false;
                    style.strikethrough = false;
                } else {
                    if vl.contains("underline") {
                        style.underline = true;
                        *has_explicit = true;
                    }
                    if vl.contains("line-through") {
                        style.strikethrough = true;
                        *has_explicit = true;
                    }
                }
            }
            "text-align" => {
                match v.to_ascii_lowercase().as_str() {
                    "left" | "start" => {
                        style.h_align = HAlign::Left;
                        *has_explicit = true;
                    }
                    "center" => {
                        style.h_align = HAlign::Center;
                        *has_explicit = true;
                    }
                    "right" | "end" => {
                        style.h_align = HAlign::Right;
                        *has_explicit = true;
                    }
                    "general" => style.h_align = HAlign::General,
                    _ => {}
                }
            }
            "vertical-align" => {
                match v.to_ascii_lowercase().as_str() {
                    "top" => {
                        style.v_align = VAlign::Top;
                        *has_explicit = true;
                    }
                    "middle" | "center" => {
                        style.v_align = VAlign::Center;
                    }
                    "bottom" => {
                        style.v_align = VAlign::Bottom;
                        *has_explicit = true;
                    }
                    _ => {}
                }
            }
            "white-space" => {
                let vl = v.to_ascii_lowercase();
                if vl == "normal" || vl == "pre-wrap" || vl == "pre-line" {
                    style.wrap_text = true;
                    *has_explicit = true;
                } else if vl == "nowrap" {
                    style.wrap_text = false;
                }
            }
            "mso-number-format" => {
                let clean = v
                    .trim()
                    .trim_matches(|c| c == '"' || c == '\'')
                    .replace("\\.", ".")
                    .replace("\\-", "-")
                    .replace("\\ ", " ")
                    .replace("\\\"", "\"");
                if clean == "\\@" || clean == "@" {
                    style.num_fmt = NumberFormat::Custom("@".to_string());
                    *has_explicit = true;
                } else if clean.contains('%') {
                    style.num_fmt = NumberFormat::Percent;
                    *has_explicit = true;
                } else if clean.contains('₺') || clean.contains("TL") {
                    style.num_fmt = NumberFormat::CurrencyTry;
                    *has_explicit = true;
                } else if clean.contains('$') {
                    style.num_fmt = NumberFormat::CurrencyUsd;
                    *has_explicit = true;
                } else if clean.eq_ignore_ascii_case("dd.mm.yyyy") {
                    style.num_fmt = NumberFormat::DateTr;
                    *has_explicit = true;
                } else if clean.eq_ignore_ascii_case("yyyy-mm-dd") {
                    style.num_fmt = NumberFormat::DateIso;
                    *has_explicit = true;
                } else if clean == "#,##0.00" || clean == "0.00" || clean == "Fixed" {
                    style.num_fmt = NumberFormat::Decimal2;
                    *has_explicit = true;
                } else if clean == "#,##0" || clean == "0" {
                    style.num_fmt = NumberFormat::Integer;
                    *has_explicit = true;
                } else if !clean.is_empty() && !clean.eq_ignore_ascii_case("General") {
                    style.num_fmt = NumberFormat::Custom(clean);
                    *has_explicit = true;
                }
            }
            _ => {}
        }
    }
}

fn extract_style_sheet_rules(html: &str) -> HashMap<String, CssDeclMap> {
    let mut rules: HashMap<String, CssDeclMap> = HashMap::new();
    let lower = html.to_ascii_lowercase();
    let mut search_from = 0usize;
    while let Some(rel_start) = lower[search_from..].find("<style") {
        let tag_start = search_from + rel_start;
        let Some(rel_gt) = lower[tag_start..].find('>') else {
            break;
        };
        let body_start = tag_start + rel_gt + 1;
        let Some(rel_end) = lower[body_start..].find("</style>") else {
            break;
        };
        let body_end = body_start + rel_end;
        search_from = body_end + 8;

        // `body_start..body_end` sınırları ASCII etiketlerden geldiği için UTF-8 uyumludur
        if !html.is_char_boundary(body_start) || !html.is_char_boundary(body_end) {
            continue;
        }
        let mut css_text = html[body_start..body_end].to_string();
        css_text = css_text.replace("<!--", " ").replace("-->", " ");
        // `/* ... */` CSS yorumlarını temizle
        while let Some(cs) = css_text.find("/*") {
            if let Some(ce) = css_text[cs + 2..].find("*/") {
                css_text.replace_range(cs..cs + 2 + ce + 2, " ");
            } else {
                css_text.truncate(cs);
                break;
            }
        }

        let mut pos = 0usize;
        while let Some(brace_open) = css_text[pos..].find('{') {
            let sel_part = css_text[pos..pos + brace_open].trim();
            let block_start = pos + brace_open + 1;
            let Some(brace_close) = css_text[block_start..].find('}') else {
                break;
            };
            let block_body = &css_text[block_start..block_start + brace_close];
            pos = block_start + brace_close + 1;

            if sel_part.starts_with('@') {
                continue;
            }
            let decls = CssDeclMap::parse_inline(block_body);
            if decls.props.is_empty() {
                continue;
            }
            for sel in sel_part.split(',') {
                let s_key = sel.trim().to_ascii_lowercase();
                if !s_key.is_empty() {
                    rules
                        .entry(s_key)
                        .or_default()
                        .props
                        .extend(decls.props.iter().cloned());
                }
            }
        }
    }
    rules
}

fn decode_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            if let Some(semi_rel) = input[i + 1..].find(';') {
                if semi_rel <= 12 {
                    let entity = &input[i + 1..i + 1 + semi_rel];
                    let decoded: Option<char> = if let Some(hex) = entity
                        .strip_prefix("#x")
                        .or_else(|| entity.strip_prefix("#X"))
                    {
                        u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
                    } else if let Some(dec) = entity.strip_prefix('#') {
                        dec.parse::<u32>().ok().and_then(char::from_u32)
                    } else {
                        match entity {
                            "amp" => Some('&'),
                            "lt" => Some('<'),
                            "gt" => Some('>'),
                            "quot" => Some('"'),
                            "apos" => Some('\''),
                            "nbsp" => Some(' '),
                            "ccedil" => Some('ç'),
                            "Ccedil" => Some('Ç'),
                            "ouml" => Some('ö'),
                            "Ouml" => Some('Ö'),
                            "uuml" => Some('ü'),
                            "Uuml" => Some('Ü'),
                            "euro" => Some('€'),
                            "pound" => Some('£'),
                            "ndash" => Some('–'),
                            "mdash" => Some('—'),
                            _ => None,
                        }
                    };
                    if let Some(ch) = decoded {
                        out.push(ch);
                        i += semi_rel + 2;
                        continue;
                    }
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Bir HTML açılış etiketinin (`<td class="xl65" colspan=2 style='...'>`) niteliklerini ayrıştırır.
fn parse_html_attrs(attr_str: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let bytes = attr_str.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let k_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
            && bytes[i] != b'>'
        {
            i += 1;
        }
        let key = attr_str[k_start..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            let val = if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let q = bytes[i];
                i += 1;
                let v_start = i;
                while i < bytes.len() && bytes[i] != q {
                    i += 1;
                }
                let slice = &attr_str[v_start..i];
                if i < bytes.len() {
                    i += 1;
                }
                decode_html_entities(slice)
            } else {
                let v_start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                    i += 1;
                }
                decode_html_entities(&attr_str[v_start..i])
            };
            if !key.is_empty() {
                map.insert(key, val);
            }
        } else if !key.is_empty() {
            map.insert(key, String::new());
        }
    }
    map
}

fn parse_cf_html_header_offset(raw: &str, key: &str) -> Option<usize> {
    let mut end = raw.len().min(512);
    while end > 0 && !raw.is_char_boundary(end) {
        end -= 1;
    }
    let head = &raw[..end];
    for line in head.lines() {
        if let Some(rest) = line.strip_prefix(key) {
            return rest.trim().parse::<usize>().ok();
        }
    }
    None
}

/// Bir `CF_HTML` veya ham HTML dizesinden ilk `<table>` içeriğini stiller, kenarlıklar,
/// birleştirilmiş hücreler ve boyutlarla birlikte ayrıştırır.
pub fn parse_cf_html_table(raw_cf_html: &str) -> Option<ParsedHtmlTable> {
    if raw_cf_html.is_empty() || raw_cf_html.len() > MAX_CF_HTML_PAYLOAD_BYTES {
        return None;
    }

    // Tam HTML belgesini (CSS `<style>` için) ve parça (`StartFragment..EndFragment`) aralığını çıkar
    let start_html = parse_cf_html_header_offset(raw_cf_html, "StartHTML:").unwrap_or(0);
    let end_html = parse_cf_html_header_offset(raw_cf_html, "EndHTML:").unwrap_or(raw_cf_html.len());
    let html_doc = if start_html < end_html
        && end_html <= raw_cf_html.len()
        && raw_cf_html.is_char_boundary(start_html)
        && raw_cf_html.is_char_boundary(end_html)
    {
        &raw_cf_html[start_html..end_html]
    } else {
        raw_cf_html
    };

    let css_rules = extract_style_sheet_rules(html_doc);

    let start_frag = parse_cf_html_header_offset(raw_cf_html, "StartFragment:");
    let end_frag = parse_cf_html_header_offset(raw_cf_html, "EndFragment:");
    let scan_slice = match (start_frag, end_frag) {
        (Some(sf), Some(ef))
            if sf < ef
                && ef <= raw_cf_html.len()
                && raw_cf_html.is_char_boundary(sf)
                && raw_cf_html.is_char_boundary(ef) =>
        {
            let frag = &raw_cf_html[sf..ef];
            if frag.to_ascii_lowercase().contains("<table") {
                frag
            } else {
                html_doc
            }
        }
        _ => html_doc,
    };

    let scan_low = scan_slice.to_ascii_lowercase();
    let table_start = scan_low.find("<table")?;
    let table_end = scan_low[table_start..]
        .find("</table>")
        .map(|rel| table_start + rel + 8)
        .unwrap_or(scan_slice.len());
    let table_src = &scan_slice[table_start..table_end];

    // Akışlı HTML etiket tarayıcı: <col>, <tr>, <td>, <th>, <br>, metin düğümleri
    let mut col_widths: Vec<Option<f32>> = Vec::new();
    let mut row_heights: Vec<Option<f32>> = Vec::new();
    let mut grid_cells: Vec<Vec<Option<ParsedHtmlCell>>> = Vec::new();
    let mut occupied: Vec<Vec<bool>> = Vec::new();
    let mut merged_ranges: Vec<(usize, usize, usize, usize)> = Vec::new();

    let mut cur_row_idx: Option<usize> = None;
    let mut cur_tr_decls: CssDeclMap = CssDeclMap::default();
    let mut in_cell = false;
    let mut cell_is_th = false;
    let mut cell_attrs: HashMap<String, String> = HashMap::new();
    let mut cell_text_buf = String::new();
    let mut max_cols = 0usize;
    let mut total_cells_parsed = 0usize;

    let finalize_cell = |cur_row_idx: Option<usize>,
                         cell_is_th: bool,
                         cell_attrs: &HashMap<String, String>,
                         cell_text_buf: &str,
                         cur_tr_decls: &CssDeclMap,
                         css_rules: &HashMap<String, CssDeclMap>,
                         grid_cells: &mut Vec<Vec<Option<ParsedHtmlCell>>>,
                         occupied: &mut Vec<Vec<bool>>,
                         merged_ranges: &mut Vec<(usize, usize, usize, usize)>,
                         max_cols: &mut usize,
                         total_cells_parsed: &mut usize| {
        let Some(r) = cur_row_idx else {
            return;
        };
        if *total_cells_parsed >= MAX_CF_HTML_PARSE_CELLS {
            return;
        }
        while occupied.len() <= r {
            occupied.push(Vec::new());
            grid_cells.push(Vec::new());
        }
        let mut c = 0usize;
        while c < occupied[r].len() && occupied[r][c] {
            c += 1;
        }
        let colspan = cell_attrs
            .get("colspan")
            .and_then(|s| s.trim().parse::<usize>().ok())
            .unwrap_or(1)
            .clamp(1, 512);
        let rowspan = cell_attrs
            .get("rowspan")
            .and_then(|s| s.trim().parse::<usize>().ok())
            .unwrap_or(1)
            .clamp(1, 512);

        // Stil katmanlama sırası: td/th genel kural -> tr satır içi -> .class kuralları -> HTML nitelikleri -> td style=""
        let mut style = CellStyle::default();
        let mut has_explicit = false;
        if let Some(d) = css_rules.get("td") {
            apply_css_declarations(&mut style, d, &mut has_explicit);
        }
        if cell_is_th {
            style.bold = true;
            has_explicit = true;
            if let Some(d) = css_rules.get("th") {
                apply_css_declarations(&mut style, d, &mut has_explicit);
            }
        }
        if !cur_tr_decls.props.is_empty() {
            apply_css_declarations(&mut style, cur_tr_decls, &mut has_explicit);
        }
        if let Some(cls_attr) = cell_attrs.get("class") {
            for cls in cls_attr.split_whitespace() {
                let cl = cls.to_ascii_lowercase();
                if let Some(d) = css_rules.get(&format!(".{}", cl)) {
                    apply_css_declarations(&mut style, d, &mut has_explicit);
                }
                if let Some(d) = css_rules.get(&format!("td.{}", cl)) {
                    apply_css_declarations(&mut style, d, &mut has_explicit);
                }
            }
        }
        if let Some(bg) = cell_attrs.get("bgcolor").and_then(|v| parse_css_color(v)) {
            style.bg_color = Some(bg);
            has_explicit = true;
        }
        if let Some(al) = cell_attrs.get("align") {
            match al.trim().to_ascii_lowercase().as_str() {
                "left" => {
                    style.h_align = HAlign::Left;
                    has_explicit = true;
                }
                "center" => {
                    style.h_align = HAlign::Center;
                    has_explicit = true;
                }
                "right" => {
                    style.h_align = HAlign::Right;
                    has_explicit = true;
                }
                _ => {}
            }
        }
        if let Some(va) = cell_attrs.get("valign") {
            match va.trim().to_ascii_lowercase().as_str() {
                "top" => {
                    style.v_align = VAlign::Top;
                    has_explicit = true;
                }
                "middle" => style.v_align = VAlign::Center,
                "bottom" => {
                    style.v_align = VAlign::Bottom;
                    has_explicit = true;
                }
                _ => {}
            }
        }
        if let Some(inline) = cell_attrs.get("style") {
            let decls = CssDeclMap::parse_inline(inline);
            apply_css_declarations(&mut style, &decls, &mut has_explicit);
        }

        // Hücre metni: satır sonlarını koru, baştaki/sondaki gereksiz HTML boşluklarını temizle
        let decoded = decode_html_entities(cell_text_buf);
        let cleaned = clean_cell_html_text(&decoded);
        if cleaned.contains('\n') {
            style.wrap_text = true;
        }

        let is_text_fmt = matches!(&style.num_fmt, NumberFormat::Custom(p) if p.trim() == "@");
        let value = if let Some(xnum) = cell_attrs.get("x:num") {
            let trimmed = xnum.trim();
            if let Ok(f) = trimmed.parse::<f64>() {
                if f.is_finite() {
                    if !trimmed.contains('.')
                        && !trimmed.contains('e')
                        && !trimmed.contains('E')
                        && f.fract() == 0.0
                        && f >= i64::MIN as f64
                        && f <= i64::MAX as f64
                    {
                        CellValue::Int(f as i64)
                    } else {
                        CellValue::Float(f)
                    }
                } else {
                    CellValue::parse_user_input(&cleaned)
                }
            } else {
                CellValue::parse_user_input(&cleaned)
            }
        } else if cell_attrs.contains_key("x:str") || is_text_fmt {
            if cleaned.is_empty() {
                CellValue::Empty
            } else {
                CellValue::Text(cleaned.clone())
            }
        } else {
            CellValue::parse_user_input(&cleaned)
        };

        let anchor_cell = ParsedHtmlCell {
            value,
            raw_text: cleaned,
            style: style.clone(),
            has_explicit_style: has_explicit,
        };

        for dr in 0..rowspan {
            let rr = r + dr;
            while occupied.len() <= rr {
                occupied.push(Vec::new());
                grid_cells.push(Vec::new());
            }
            if occupied[rr].len() < c + colspan {
                occupied[rr].resize(c + colspan, false);
                grid_cells[rr].resize(c + colspan, None);
            }
            for dc in 0..colspan {
                let cc = c + dc;
                occupied[rr][cc] = true;
                if dr == 0 && dc == 0 {
                    grid_cells[rr][cc] = Some(anchor_cell.clone());
                } else {
                    // Birleştirilmiş iç hücreler kenarlık/dolgu stilini koruyabilir, değer boştur
                    grid_cells[rr][cc] = Some(ParsedHtmlCell {
                        value: CellValue::Empty,
                        raw_text: String::new(),
                        style: style.clone(),
                        has_explicit_style: has_explicit,
                    });
                }
            }
        }
        if rowspan > 1 || colspan > 1 {
            merged_ranges.push((r, c, r + rowspan - 1, c + colspan - 1));
        }
        *max_cols = (*max_cols).max(c + colspan);
        *total_cells_parsed += rowspan * colspan;
    };

    let bytes = table_src.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            // HTML yorumu <!-- ... -->
            if table_src[i..].starts_with("<!--") {
                if let Some(end_c) = table_src[i + 4..].find("-->") {
                    i += 4 + end_c + 3;
                    continue;
                } else {
                    break;
                }
            }
            let Some(gt_abs) = find_html_tag_close(table_src, i + 1) else {
                break;
            };
            let tag_inner = table_src[i + 1..gt_abs].trim();
            i = gt_abs + 1;

            let is_closing = tag_inner.starts_with('/');
            let inner_no_slash = tag_inner.trim_start_matches('/').trim();
            let mut name_end = 0usize;
            for (idx, ch) in inner_no_slash.char_indices() {
                if ch.is_ascii_whitespace() || ch == '/' {
                    break;
                }
                name_end = idx + ch.len_utf8();
            }
            let tag_name = inner_no_slash[..name_end].to_ascii_lowercase();
            let attr_part = inner_no_slash[name_end..].trim_end_matches('/').trim();

            match (is_closing, tag_name.as_str()) {
                (false, "col") => {
                    let attrs = parse_html_attrs(attr_part);
                    let span = attrs
                        .get("span")
                        .and_then(|s| s.trim().parse::<usize>().ok())
                        .unwrap_or(1)
                        .clamp(1, 256);
                    let mut w_px = attrs
                        .get("width")
                        .and_then(|s| parse_css_length_px(s));
                    if w_px.is_none() {
                        if let Some(st) = attrs.get("style") {
                            for (k, v) in CssDeclMap::parse_inline(st).props {
                                if k == "width" {
                                    w_px = parse_css_length_px(&v);
                                }
                            }
                        }
                    }
                    let clamped = w_px.map(|w| w.clamp(16.0, 1200.0));
                    for _ in 0..span {
                        if col_widths.len() < 16_384 {
                            col_widths.push(clamped);
                        }
                    }
                }
                (false, "tr") => {
                    if in_cell {
                        finalize_cell(
                            cur_row_idx,
                            cell_is_th,
                            &cell_attrs,
                            &cell_text_buf,
                            &cur_tr_decls,
                            &css_rules,
                            &mut grid_cells,
                            &mut occupied,
                            &mut merged_ranges,
                            &mut max_cols,
                            &mut total_cells_parsed,
                        );
                        in_cell = false;
                        cell_text_buf.clear();
                    }
                    let r_idx = row_heights.len();
                    let attrs = parse_html_attrs(attr_part);
                    let mut h_px = attrs.get("height").and_then(|s| parse_css_length_px(s));
                    let mut tr_decls = CssDeclMap::default();
                    if let Some(st) = attrs.get("style") {
                        tr_decls = CssDeclMap::parse_inline(st);
                        if h_px.is_none() {
                            for (k, v) in &tr_decls.props {
                                if k == "height" {
                                    h_px = parse_css_length_px(v);
                                }
                            }
                        }
                    }
                    row_heights.push(h_px.map(|h| h.clamp(10.0, 600.0)));
                    cur_tr_decls = tr_decls;
                    cur_row_idx = Some(r_idx);
                }
                (true, "tr") => {
                    if in_cell {
                        finalize_cell(
                            cur_row_idx,
                            cell_is_th,
                            &cell_attrs,
                            &cell_text_buf,
                            &cur_tr_decls,
                            &css_rules,
                            &mut grid_cells,
                            &mut occupied,
                            &mut merged_ranges,
                            &mut max_cols,
                            &mut total_cells_parsed,
                        );
                        in_cell = false;
                        cell_text_buf.clear();
                    }
                    cur_row_idx = None;
                }
                (false, "td") | (false, "th") => {
                    if in_cell {
                        finalize_cell(
                            cur_row_idx,
                            cell_is_th,
                            &cell_attrs,
                            &cell_text_buf,
                            &cur_tr_decls,
                            &css_rules,
                            &mut grid_cells,
                            &mut occupied,
                            &mut merged_ranges,
                            &mut max_cols,
                            &mut total_cells_parsed,
                        );
                    }
                    if cur_row_idx.is_none() {
                        let r_idx = row_heights.len();
                        row_heights.push(None);
                        cur_row_idx = Some(r_idx);
                    }
                    in_cell = true;
                    cell_is_th = tag_name == "th";
                    cell_attrs = parse_html_attrs(attr_part);
                    cell_text_buf.clear();
                }
                (true, "td") | (true, "th") => {
                    if in_cell {
                        finalize_cell(
                            cur_row_idx,
                            cell_is_th,
                            &cell_attrs,
                            &cell_text_buf,
                            &cur_tr_decls,
                            &css_rules,
                            &mut grid_cells,
                            &mut occupied,
                            &mut merged_ranges,
                            &mut max_cols,
                            &mut total_cells_parsed,
                        );
                        in_cell = false;
                        cell_text_buf.clear();
                    }
                }
                (false, "br") => {
                    if in_cell {
                        cell_text_buf.push('\n');
                    }
                }
                (false, "b") | (false, "strong") => {
                    if in_cell {
                        let st = cell_attrs.entry("style".to_string()).or_default();
                        st.push_str(";font-weight:700");
                    }
                }
                (false, "i") | (false, "em") => {
                    if in_cell {
                        let st = cell_attrs.entry("style".to_string()).or_default();
                        st.push_str(";font-style:italic");
                    }
                }
                (false, "u") => {
                    if in_cell {
                        let st = cell_attrs.entry("style".to_string()).or_default();
                        st.push_str(";text-decoration:underline");
                    }
                }
                (false, "s") | (false, "strike") | (false, "del") => {
                    if in_cell {
                        let st = cell_attrs.entry("style".to_string()).or_default();
                        st.push_str(";text-decoration:line-through");
                    }
                }
                _ => {}
            }
        } else {
            let next_lt = table_src[i..]
                .find('<')
                .map(|rel| i + rel)
                .unwrap_or(bytes.len());
            if in_cell {
                cell_text_buf.push_str(&table_src[i..next_lt]);
            }
            i = next_lt;
        }
    }

    if in_cell {
        finalize_cell(
            cur_row_idx,
            cell_is_th,
            &cell_attrs,
            &cell_text_buf,
            &cur_tr_decls,
            &css_rules,
            &mut grid_cells,
            &mut occupied,
            &mut merged_ranges,
            &mut max_cols,
            &mut total_cells_parsed,
        );
    }

    let rows = grid_cells.len();
    let cols = max_cols;
    if rows == 0 || cols == 0 || rows.saturating_mul(cols) > MAX_CF_HTML_PARSE_CELLS {
        return None;
    }

    let mut flat_cells = Vec::with_capacity(rows * cols);
    for r in 0..rows {
        for c in 0..cols {
            if let Some(cell) = grid_cells[r].get(c).and_then(|opt| opt.clone()) {
                flat_cells.push(cell);
            } else {
                flat_cells.push(ParsedHtmlCell {
                    value: CellValue::Empty,
                    raw_text: String::new(),
                    style: CellStyle::default(),
                    has_explicit_style: false,
                });
            }
        }
    }
    row_heights.resize(rows, None);
    col_widths.resize(cols, None);

    Some(ParsedHtmlTable {
        rows,
        cols,
        cells: flat_cells,
        merged_ranges,
        row_heights,
        col_widths,
    })
}

fn clean_cell_html_text(decoded: &str) -> String {
    // `<br>` etiketinden gelen gerçek `\n` satır sonlarını koru, HTML girintisi/CR/LF boşluklarını normalleştir
    let mut lines: Vec<String> = Vec::new();
    for raw_line in decoded.replace('\r', "").split('\n') {
        let mut norm = String::with_capacity(raw_line.len());
        let mut prev_ws = false;
        for ch in raw_line.chars() {
            if ch == ' ' || ch == '\t' {
                if !prev_ws {
                    norm.push(' ');
                    prev_ws = true;
                }
            } else {
                norm.push(ch);
                prev_ws = false;
            }
        }
        lines.push(norm.trim().to_string());
    }
    // Baştaki ve sondaki boş satırları at (Excel `<td ...>\r\n  Metin\r\n</td>` biçiminden gelenler)
    while lines.first().map(|l| l.is_empty()).unwrap_or(false) {
        lines.remove(0);
    }
    while lines.last().map(|l| l.is_empty()).unwrap_or(false) {
        lines.pop();
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cf_html_utf8_byte_offsets_and_full_roundtrip() {
        let mut wb = Workbook::new_empty();
        let sh = &mut wb.sheets[0];
        sh.set_col_width(0, 140.0);
        sh.set_col_width(1, 110.0);
        sh.row_heights.insert(0, 32.0);
        sh.row_heights.insert(1, 26.0);

        // Başlık: birleştirilmiş A1:B1, kalın + italik + altı çizili + sarı dolgu + mavi kalın alt kenarlık + Türkçe karakterler
        sh.set_cell_raw(
            0,
            0,
            CellValue::Text("İstanbul Şube\nÖzet Raporu".to_string()),
            &mut wb.string_pool,
        );
        sh.merged_ranges.push((0, 0, 0, 1));
        let mut hdr_style = CellStyle::default();
        hdr_style.bold = true;
        hdr_style.italic = true;
        hdr_style.underline = true;
        hdr_style.font_name = "Calibri".to_string();
        hdr_style.font_size = 13;
        hdr_style.font_color = Some(ColorRgb::new(15, 23, 42));
        hdr_style.bg_color = Some(ColorRgb::new(254, 240, 138));
        hdr_style.h_align = HAlign::Center;
        hdr_style.v_align = VAlign::Top;
        hdr_style.wrap_text = true;
        hdr_style.borders = CellBorders {
            top: BorderLine::Thin,
            right: BorderLine::Medium,
            bottom: BorderLine::Thick,
            left: BorderLine::Double,
            color: Some(ColorRgb::new(29, 78, 216)),
        };
        let hdr_sid = wb.style_table.intern(hdr_style);
        sh.set_style_id(0, 0, hdr_sid);

        // A2: Başında sıfır olan TC / kod (mso-number-format:"\@")
        sh.set_cell_raw(1, 0, CellValue::Text("01234567890".to_string()), &mut wb.string_pool);
        // B2: Para birimi ₺ sayısal değer (x:num + CurrencyTry)
        sh.set_cell_raw(1, 1, CellValue::Float(1250.5), &mut wb.string_pool);
        let mut num_style = CellStyle::default();
        num_style.num_fmt = NumberFormat::CurrencyTry;
        num_style.borders = CellBorders::all(BorderLine::Thin, Some(ColorRgb::new(0, 0, 0)));
        let num_sid = wb.style_table.intern(num_style);
        sh.set_style_id(1, 1, num_sid);

        let payload = build_cf_html_clipboard_payload(
            &wb,
            0,
            &[0, 1],
            0,
            1,
            &[(0, 0, 0, 1)],
            &[Some(32.0), Some(26.0)],
            &[Some(140.0), Some(110.0)],
        )
        .expect("CF_HTML payload üretilmeli");

        // 1. Kesin UTF-8 BAYT ofsetlerini doğrula (çok baytlı ğüşöçıİ₺ karakterlerine rağmen!)
        let start_html = parse_cf_html_header_offset(&payload, "StartHTML:").unwrap();
        let end_html = parse_cf_html_header_offset(&payload, "EndHTML:").unwrap();
        let start_frag = parse_cf_html_header_offset(&payload, "StartFragment:").unwrap();
        let end_frag = parse_cf_html_header_offset(&payload, "EndFragment:").unwrap();
        assert_eq!(end_html, payload.len(), "EndHTML kesin toplam UTF-8 bayt uzunluğu olmalı!");
        assert!(payload[start_html..end_html].starts_with("<html "));
        assert!(payload[start_html..end_html].ends_with("</html>"));
        assert!(payload[start_frag..end_frag].starts_with("<table "));
        assert!(payload[start_frag..end_frag].ends_with("</table>"));
        assert!(payload.contains("<br style='mso-data-placement:same-cell'>"));
        assert!(payload.contains("x:num=\"1250.5\""));
        assert!(payload.contains("mso-number-format:\"\\@\""));
        assert!(payload.contains("border-top:0.5pt solid #1D4ED8"));
        assert!(payload.contains("border-right:1.5pt solid #1D4ED8"));
        assert!(payload.contains("border-bottom:2.25pt solid #1D4ED8"));
        assert!(payload.contains("border-left:1.5pt double #1D4ED8"));
        assert!(!payload.contains("border=1"), "Kenarlıksız hücreler için table border=1 olmamalı!");

        // 2. Kendi ürettiğimiz CF_HTML'i geri ayrıştır (round-trip!)
        let parsed = parse_cf_html_table(&payload).expect("CF_HTML geri ayrıştırılmalı");
        assert_eq!(parsed.rows, 2);
        assert_eq!(parsed.cols, 2);
        assert_eq!(parsed.merged_ranges, vec![(0, 0, 0, 1)]);
        let c00 = &parsed.cells[0];
        assert_eq!(c00.value, CellValue::Text("İstanbul Şube\nÖzet Raporu".to_string()));
        assert!(c00.style.bold && c00.style.italic && c00.style.underline);
        assert_eq!(c00.style.bg_color, Some(ColorRgb::new(254, 240, 138)));
        assert_eq!(c00.style.borders.top, BorderLine::Thin);
        assert_eq!(c00.style.borders.right, BorderLine::Medium);
        assert_eq!(c00.style.borders.bottom, BorderLine::Thick);
        assert_eq!(c00.style.borders.left, BorderLine::Double);
        assert_eq!(c00.style.borders.color, Some(ColorRgb::new(29, 78, 216)));
        assert_eq!(c00.style.h_align, HAlign::Center);
        assert_eq!(c00.style.v_align, VAlign::Top);
        // A2 başında sıfır metin olarak korunmalı!
        assert_eq!(parsed.cells[2].value, CellValue::Text("01234567890".to_string()));
        // B2 x:num + ₺ sayısal değer olarak geri okunmalı!
        assert_eq!(parsed.cells[3].value, CellValue::Float(1250.5));
        assert_eq!(parsed.cells[3].style.num_fmt, NumberFormat::CurrencyTry);
        assert_eq!(parsed.cells[3].style.borders.top, BorderLine::Thin);
    }

    #[test]
    fn test_parse_realistic_excel_cf_html_with_css_classes() {
        let excel_snippet = concat!(
            "Version:0.9\r\n",
            "StartHTML:0000000097\r\n",
            "EndHTML:0000000999\r\n",
            "StartFragment:0000000400\r\n",
            "EndFragment:0000000900\r\n",
            "<html xmlns:x=\"urn:schemas-microsoft-com:office:excel\"><head><style>\r\n",
            "<!--\r\n",
            "td { font-family:Calibri; font-size:11pt; }\r\n",
            ".xl65 { border:.5pt solid windowtext; background:#FFFF00; font-weight:700; color:#1D4ED8; text-align:center; }\r\n",
            ".xl66 { border-bottom:1.5pt solid #DC2626; mso-number-format:\"#,##0.00\"; }\r\n",
            "-->\r\n",
            "</style></head><body><!--StartFragment-->",
            "<table>",
            "<col width=120><col width=90>",
            "<tr height=28><td class=xl65 colspan=2>&#350;ube &amp; Gelir<br style='mso-data-placement:same-cell'>2026</td></tr>",
            "<tr height=22><td style='border:1.5pt double #000000'>&Ccedil;ankaya</td><td class=xl66 x:num=\"4500.75\">4.500,75</td></tr>",
            "</table><!--EndFragment--></body></html>"
        );
        let parsed = parse_cf_html_table(excel_snippet).expect("Excel CF_HTML ayrıştırılmalı");
        assert_eq!(parsed.rows, 2);
        assert_eq!(parsed.cols, 2);
        assert_eq!(parsed.merged_ranges, vec![(0, 0, 0, 1)]);
        assert_eq!(parsed.col_widths[0], Some(120.0));
        assert_eq!(parsed.row_heights[0], Some(28.0));

        let hdr = &parsed.cells[0];
        assert_eq!(hdr.value, CellValue::Text("Şube & Gelir\n2026".to_string()));
        assert!(hdr.style.bold);
        assert_eq!(hdr.style.bg_color, Some(ColorRgb::new(255, 255, 0)));
        assert_eq!(hdr.style.font_color, Some(ColorRgb::new(29, 78, 216)));
        assert_eq!(hdr.style.borders.top, BorderLine::Thin);
        assert_eq!(hdr.style.borders.color, Some(ColorRgb::new(0, 0, 0)));
        assert_eq!(hdr.style.h_align, HAlign::Center);

        let left = &parsed.cells[2];
        assert_eq!(left.value, CellValue::Text("Çankaya".to_string()));
        assert_eq!(left.style.borders.left, BorderLine::Double);

        let right = &parsed.cells[3];
        assert_eq!(right.value, CellValue::Float(4500.75));
        assert_eq!(right.style.borders.bottom, BorderLine::Medium);
        assert_eq!(right.style.borders.color, Some(ColorRgb::new(220, 38, 38)));
        assert_eq!(right.style.num_fmt, NumberFormat::Decimal2);
    }

    #[test]
    fn test_non_ascii_css_hex_color_no_panic() {
        assert_eq!(parse_css_color("#ğ1"), None);
        assert_eq!(parse_css_color("#1ğ234"), None);
        assert_eq!(parse_css_color("#0f8"), Some(ColorRgb::new(0, 255, 136)));
        assert_eq!(parse_css_color("rgb(16, 185, 129)"), Some(ColorRgb::new(16, 185, 129)));
    }

    #[test]
    fn test_conditional_custom_numfmt_with_angle_brackets_roundtrip() {
        // 1. AnvilGrid -> CF_HTML -> AnvilGrid: `[>1000]#,##0;[<0]-#,##0;0` HTML-kaçışlı yazılmalı ve temiz dönmeli!
        let mut wb = Workbook::new_empty();
        wb.sheets[0].set_cell_raw(0, 0, CellValue::Float(1500.0), &mut wb.string_pool);
        let mut st = CellStyle::default();
        st.bold = true;
        st.num_fmt = NumberFormat::Custom("[>1000]#,##0;[<0]-#,##0;0".to_string());
        let sid = wb.style_table.intern(st);
        wb.sheets[0].set_style_id(0, 0, sid);

        let payload = build_cf_html_clipboard_payload(
            &wb,
            0,
            &[0],
            0,
            0,
            &[],
            &[None],
            &[None],
        )
        .expect("CF_HTML üretilmeli");
        assert!(
            payload.contains("[&gt;1000]#,##0;[&lt;0]-#,##0;0"),
            "style='...' içindeki > ve < HTML varlığı olarak kaçışlanmalı!"
        );
        let parsed = parse_cf_html_table(&payload).expect("CF_HTML ayrıştırılmalı");
        assert_eq!(parsed.cells[0].value, CellValue::Int(1500));
        assert!(parsed.cells[0].style.bold);
        assert_eq!(
            parsed.cells[0].style.num_fmt,
            NumberFormat::Custom("[>1000]#,##0;[<0]-#,##0;0".to_string())
        );

        // 2. Harici Excel HTML'inde tırnak içi kaçışsız literal `>` olsa bile etiket sınırı bozulmamalı!
        let raw_excel = concat!(
            "<table><tr>",
            "<td style='mso-number-format:\"[>1000]#,##0;[<0]-#,##0;0\";font-weight:700' x:num=\"1500\">1.500</td>",
            "</tr></table>"
        );
        let parsed_ext = parse_cf_html_table(raw_excel).expect("Harici literal '>' içeren td ayrıştırılmalı");
        assert_eq!(parsed_ext.cells[0].raw_text, "1.500");
        assert_eq!(parsed_ext.cells[0].value, CellValue::Int(1500));
        assert!(parsed_ext.cells[0].style.bold);
        assert_eq!(
            parsed_ext.cells[0].style.num_fmt,
            NumberFormat::Custom("[>1000]#,##0;[<0]-#,##0;0".to_string())
        );
    }
}
