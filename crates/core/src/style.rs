use ahash::AHashMap;
use serde::{Deserialize, Serialize};

use crate::bitmask::BitMask;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ColorRgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl ColorRgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn from_hex(hex: &str) -> Option<Self> {
        let clean = hex.trim().trim_start_matches('#');
        if !clean.is_ascii() {
            return None;
        }
        let slice = if clean.len() == 8 {
            &clean[2..8] // ARGB -> RGB
        } else if clean.len() == 6 {
            clean
        } else {
            return None;
        };
        let r = u8::from_str_radix(&slice[0..2], 16).ok()?;
        let g = u8::from_str_radix(&slice[2..4], 16).ok()?;
        let b = u8::from_str_radix(&slice[4..6], 16).ok()?;
        Some(Self { r, g, b })
    }

    pub fn to_argb_hex(self) -> String {
        format!("FF{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }
}

/// Hücre kenarlık çizgi stili.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BorderLine {
    #[default]
    None,
    Thin,
    Medium,
    Thick,
    Double,
}

impl BorderLine {
    pub fn is_visible(self) -> bool {
        !matches!(self, BorderLine::None)
    }

    pub fn xlsx_style(self) -> Option<&'static str> {
        match self {
            BorderLine::None => None,
            BorderLine::Thin => Some("thin"),
            BorderLine::Medium => Some("medium"),
            BorderLine::Thick => Some("thick"),
            BorderLine::Double => Some("double"),
        }
    }

    pub fn from_xlsx_style(s: &str) -> Self {
        match s {
            "thin" | "hair" | "dotted" | "dashed" => BorderLine::Thin,
            "medium" | "mediumDashed" => BorderLine::Medium,
            "thick" => BorderLine::Thick,
            "double" => BorderLine::Double,
            _ => BorderLine::None,
        }
    }
}

/// Hücrenin 4 kenarı için bağımsız kenarlık tanımı ve kenarlık rengi.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CellBorders {
    pub top: BorderLine,
    pub bottom: BorderLine,
    pub left: BorderLine,
    pub right: BorderLine,
    pub color: Option<ColorRgb>,
}

impl CellBorders {
    pub fn any(self) -> bool {
        self.top.is_visible()
            || self.bottom.is_visible()
            || self.left.is_visible()
            || self.right.is_visible()
    }

    pub fn all(line: BorderLine, color: Option<ColorRgb>) -> Self {
        Self {
            top: line,
            bottom: line,
            left: line,
            right: line,
            color,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum HAlign {
    #[default]
    General,
    Left,
    Center,
    Right,
}

/// Dikey hücre metin hizalaması (`Üste / Ortaya / Alta Hizala` — OOXML `<alignment vertical="..."/>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum VAlign {
    Top,
    #[default]
    Center,
    Bottom,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum NumberFormat {
    #[default]
    General,
    Integer,
    Decimal2,
    Percent,
    CurrencyTry,
    CurrencyUsd,
    DateIso,
    DateTr,
    Custom(String),
}

impl NumberFormat {
    pub fn display_label(&self) -> &'static str {
        match self {
            NumberFormat::General => "Genel",
            NumberFormat::Integer => "Sayı (0)",
            NumberFormat::Decimal2 => "Ondalık (0,00)",
            NumberFormat::Percent => "Yüzde (%)",
            NumberFormat::CurrencyTry => "Para Birimi (₺)",
            NumberFormat::CurrencyUsd => "Dolar ($)",
            NumberFormat::DateTr => "Tarih (GG.AA.YYYY)",
            NumberFormat::DateIso => "Tarih (YYYY-AA-GG)",
            NumberFormat::Custom(_) => "Özel",
        }
    }
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct CellStyle {
    pub font_name: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    #[serde(default)]
    pub strikethrough: bool,
    pub font_size: u8,
    pub font_color: Option<ColorRgb>,
    pub bg_color: Option<ColorRgb>,
    pub h_align: HAlign,
    pub v_align: VAlign,
    pub num_fmt: NumberFormat,
    pub wrap_text: bool,
    pub borders: CellBorders,
    #[serde(default = "default_true")]
    pub locked: bool,
    #[serde(default)]
    pub hidden_formula: bool,
}

impl Default for CellStyle {
    fn default() -> Self {
        Self {
            font_name: "Segoe UI".to_string(),
            bold: false,
            italic: false,
            underline: false,
            strikethrough: false,
            font_size: 11,
            font_color: None,
            bg_color: None,
            h_align: HAlign::General,
            v_align: VAlign::Center,
            num_fmt: NumberFormat::General,
            wrap_text: false,
            borders: CellBorders::default(),
            locked: true,
            hidden_formula: false,
        }
    }
}

pub type StyleId = u32;

/// Çalışma kitabı genelinde tekilleştirilmiş stil tablosu. `StyleId(0)` her zaman varsayılan stildir.
#[derive(Clone, Debug)]
pub struct StyleTable {
    styles: Vec<CellStyle>,
    index: AHashMap<CellStyle, StyleId>,
}

impl Default for StyleTable {
    fn default() -> Self {
        let mut table = Self {
            styles: Vec::new(),
            index: AHashMap::new(),
        };
        table.intern(CellStyle::default());
        table
    }
}

impl StyleTable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn intern(&mut self, style: CellStyle) -> StyleId {
        if let Some(&id) = self.index.get(&style) {
            return id;
        }
        let id = self.styles.len() as StyleId;
        self.index.insert(style.clone(), id);
        self.styles.push(style);
        id
    }

    #[inline]
    pub fn get(&self, id: StyleId) -> &CellStyle {
        self.styles.get(id as usize).unwrap_or(&self.styles[0])
    }

    pub fn all(&self) -> &[CellStyle] {
        &self.styles
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StyleRun {
    pub start_row: u32,
    pub len: u32,
    pub style_id: StyleId,
}

/// Sütun başına Run-Length Encoded stil depolaması (1M satırda ~12 byte!).
#[derive(Clone, Debug, Default)]
pub struct RleStyleColumn {
    runs: Vec<StyleRun>,
}

impl RleStyleColumn {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    #[inline]
    pub fn get(&self, row: usize) -> StyleId {
        if self.runs.is_empty() {
            return 0;
        }
        let r = row as u32;
        let idx = self.runs.partition_point(|run| run.start_row + run.len <= r);
        if let Some(run) = self.runs.get(idx) {
            if r >= run.start_row && r < run.start_row + run.len {
                return run.style_id;
            }
        }
        0
    }

    pub fn push_at(&mut self, row: usize, style_id: StyleId) {
        if style_id == 0 {
            return;
        }
        let r = row as u32;
        if let Some(last) = self.runs.last_mut() {
            if last.style_id == style_id && last.start_row + last.len == r {
                last.len += 1;
                return;
            }
            if r >= last.start_row + last.len {
                self.runs.push(StyleRun {
                    start_row: r,
                    len: 1,
                    style_id,
                });
                return;
            }
        } else {
            self.runs.push(StyleRun {
                start_row: r,
                len: 1,
                style_id,
            });
            return;
        }
        self.set(row, style_id);
    }

    pub fn set(&mut self, row: usize, style_id: StyleId) {
        let r = row as u32;
        let idx = self.runs.partition_point(|run| run.start_row + run.len <= r);

        if let Some(&existing) = self.runs.get(idx) {
            if r >= existing.start_row && r < existing.start_row + existing.len {
                if existing.style_id == style_id {
                    return;
                }
                let left_len = r - existing.start_row;
                let right_start = r + 1;
                let right_len = (existing.start_row + existing.len) - right_start;

                self.runs.remove(idx);
                let mut insert_pos = idx;
                if left_len > 0 {
                    self.runs.insert(
                        insert_pos,
                        StyleRun {
                            start_row: existing.start_row,
                            len: left_len,
                            style_id: existing.style_id,
                        },
                    );
                    insert_pos += 1;
                }
                if style_id != 0 {
                    self.runs.insert(
                        insert_pos,
                        StyleRun {
                            start_row: r,
                            len: 1,
                            style_id,
                        },
                    );
                    insert_pos += 1;
                }
                if right_len > 0 {
                    self.runs.insert(
                        insert_pos,
                        StyleRun {
                            start_row: right_start,
                            len: right_len,
                            style_id: existing.style_id,
                        },
                    );
                }
                self.coalesce_around(idx);
                return;
            }
        }

        if style_id != 0 {
            self.runs.insert(
                idx,
                StyleRun {
                    start_row: r,
                    len: 1,
                    style_id,
                },
            );
            self.coalesce_around(idx);
        }
    }

    /// `[r0..=r1]` satır aralığına tek hamlede `sid` stilini uygular — O(log K + etkilenen koşu).
    /// Bitişik eş-stilli koşuları otomatik birleştirir (`coalesce`).
    pub fn set_range(&mut self, r0: usize, r1: usize, sid: StyleId) {
        if r0 > r1 {
            return;
        }
        let start = r0 as u32;
        let end_excl = (r1 as u32).saturating_add(1);
        if end_excl <= start {
            return;
        }
        let first_ov = self.runs.partition_point(|run| run.start_row + run.len <= start);
        let last_ov = self.runs.partition_point(|run| run.start_row < end_excl);

        if first_ov == last_ov && sid == 0 {
            return;
        }
        if last_ov - first_ov == 1 {
            let only = self.runs[first_ov];
            if only.style_id == sid
                && only.start_row <= start
                && only.start_row + only.len >= end_excl
            {
                return;
            }
        }

        let mut replacement: [Option<StyleRun>; 3] = [None, None, None];
        let mut rep_len = 0usize;

        if first_ov < last_ov {
            let first_run = self.runs[first_ov];
            if first_run.start_row < start {
                replacement[rep_len] = Some(StyleRun {
                    start_row: first_run.start_row,
                    len: start - first_run.start_row,
                    style_id: first_run.style_id,
                });
                rep_len += 1;
            }
        }
        if sid != 0 {
            replacement[rep_len] = Some(StyleRun {
                start_row: start,
                len: end_excl - start,
                style_id: sid,
            });
            rep_len += 1;
        }
        if first_ov < last_ov {
            let last_run = self.runs[last_ov - 1];
            let last_end = last_run.start_row + last_run.len;
            if last_end > end_excl {
                replacement[rep_len] = Some(StyleRun {
                    start_row: end_excl,
                    len: last_end - end_excl,
                    style_id: last_run.style_id,
                });
                rep_len += 1;
            }
        }

        self.runs
            .splice(first_ov..last_ov, replacement[..rep_len].iter().flatten().copied());

        let start_c = first_ov.saturating_sub(1);
        let mut i = start_c;
        while i + 1 < self.runs.len() && i <= first_ov + rep_len + 1 {
            let a = self.runs[i];
            let b = self.runs[i + 1];
            if a.style_id == b.style_id && a.start_row + a.len == b.start_row {
                self.runs[i].len += b.len;
                self.runs.remove(i + 1);
            } else {
                i += 1;
            }
        }
    }

    /// `[r0..=r1]` aralığını örten kesintisiz `(seg_r0, seg_r1, style_id)` dilimlerini `out` vektörüne yazar (`0` dahil).
    pub fn collect_segments_in_range(
        &self,
        r0: usize,
        r1: usize,
        out: &mut Vec<(usize, usize, StyleId)>,
    ) {
        out.clear();
        if r0 > r1 {
            return;
        }
        let mut cur = r0 as u32;
        let end_incl = r1 as u32;
        let mut idx = self.runs.partition_point(|run| run.start_row + run.len <= cur);
        while cur <= end_incl {
            if let Some(&run) = self.runs.get(idx) {
                if run.start_row > end_incl {
                    out.push((cur as usize, end_incl as usize, 0));
                    break;
                }
                if run.start_row > cur {
                    out.push((cur as usize, (run.start_row - 1) as usize, 0));
                    cur = run.start_row;
                }
                let run_end_incl = run.start_row + run.len - 1;
                let seg_end = run_end_incl.min(end_incl);
                out.push((cur as usize, seg_end as usize, run.style_id));
                if seg_end == end_incl {
                    break;
                }
                cur = seg_end + 1;
                idx += 1;
            } else {
                out.push((cur as usize, end_incl as usize, 0));
                break;
            }
        }
    }

    /// Bu sütunda stil atanmış ilk ve son satır indekslerini O(1)'de döndürür.
    pub fn row_bounds(&self) -> Option<(usize, usize)> {
        let first = self.runs.first()?;
        let last = self.runs.last()?;
        let min_r = first.start_row as usize;
        let max_r = (last.start_row + last.len).saturating_sub(1) as usize;
        Some((min_r, max_r))
    }

    fn coalesce_around(&mut self, idx: usize) {
        let start = idx.saturating_sub(1);
        let mut i = start;
        while i + 1 < self.runs.len() && i <= idx + 2 {
            let a = self.runs[i];
            let b = self.runs[i + 1];
            if a.style_id == b.style_id && a.start_row + a.len == b.start_row {
                self.runs[i].len += b.len;
                self.runs.remove(i + 1);
            } else {
                i += 1;
            }
        }
    }

    pub fn compact_keep(&mut self, keep: &BitMask, row_count: usize) {
        if self.runs.is_empty() {
            return;
        }
        let mut new_runs: Vec<StyleRun> = Vec::with_capacity(self.runs.len().min(4096));
        let mut run_idx = 0usize;
        let mut new_row = 0u32;
        let n = row_count.min(keep.len());

        for old_row in 0..n {
            while run_idx < self.runs.len()
                && (self.runs[run_idx].start_row + self.runs[run_idx].len) <= old_row as u32
            {
                run_idx += 1;
            }
            if keep.get(old_row) {
                if let Some(run) = self.runs.get(run_idx) {
                    let r = old_row as u32;
                    if r >= run.start_row && r < run.start_row + run.len {
                        if let Some(last) = new_runs.last_mut() {
                            if last.style_id == run.style_id
                                && last.start_row + last.len == new_row
                            {
                                last.len += 1;
                            } else {
                                new_runs.push(StyleRun {
                                    start_row: new_row,
                                    len: 1,
                                    style_id: run.style_id,
                                });
                            }
                        } else {
                            new_runs.push(StyleRun {
                                start_row: new_row,
                                len: 1,
                                style_id: run.style_id,
                            });
                        }
                    }
                }
                new_row += 1;
            }
        }
        self.runs = new_runs;
    }

    pub fn reorder(&mut self, perm: &[u32]) {
        if self.runs.is_empty() {
            return;
        }
        let mut new_col = RleStyleColumn::new();
        for (new_row, &old_row) in perm.iter().enumerate() {
            let sid = self.get(old_row as usize);
            if sid != 0 {
                new_col.push_at(new_row, sid);
            }
        }
        *self = new_col;
    }

    pub fn insert_row(&mut self, at_row: usize) {
        self.insert_rows(at_row, 1);
    }

    pub fn insert_rows(&mut self, at_row: usize, count: usize) {
        if count == 0 {
            return;
        }
        let r = at_row as u32;
        let delta = count as u32;
        let mut i = 0;
        while i < self.runs.len() {
            let run = self.runs[i];
            if run.start_row >= r {
                self.runs[i].start_row += delta;
            } else if run.start_row + run.len > r {
                let left_len = r - run.start_row;
                let right_len = run.len - left_len;
                self.runs[i].len = left_len;
                self.runs.insert(
                    i + 1,
                    StyleRun {
                        start_row: r + delta,
                        len: right_len,
                        style_id: run.style_id,
                    },
                );
                i += 1;
            }
            i += 1;
        }
    }

    pub fn shrink_to_fit(&mut self) {
        if self.runs.capacity() > self.runs.len() + 64 {
            self.runs.shrink_to_fit();
        }
    }

    pub fn heap_bytes(&self) -> usize {
        self.runs.capacity() * std::mem::size_of::<StyleRun>()
    }
}
