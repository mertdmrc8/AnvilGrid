//! v2.0 & v3.0 çekirdek alan modelleri ve derin motorlar:
//! - Koşullu Biçimlendirme (`CondFormatRule`, `CondFormatCache`)
//! - Veri Doğrulama (`DataValidation`, `ValidationKind`)
//! - Özet Tablo / Pivot Motoru (`PivotSpec`, `PivotAgg`, `build_pivot_sheet`)
//! - Yerleşik Grafik Tanımları (`ChartSpec`, `ChartKind`)
//! - Akıllı Seri Tahmini (`infer_fill_next_value` — Doldurma Tutamacı için)

use std::collections::{BTreeMap, BTreeSet};

use ahash::{AHashMap, AHashSet};
use serde::{Deserialize, Serialize};

use crate::column::CellValue;
use crate::sheet::{Sheet, Workbook};
use crate::string_pool::StringPool;
use crate::style::{BorderLine, CellStyle, ColorRgb, HAlign, NumberFormat, StyleTable};

// ======================= KOŞULLU BİÇİMLENDİRME =======================

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CondFormatKind {
    GreaterThan(f64),
    LessThan(f64),
    Between(f64, f64),
    EqualsText(String),
    ContainsText(String),
    Duplicates,
    DataBar {
        color: ColorRgb,
    },
    ColorScale3 {
        low: ColorRgb,
        mid: ColorRgb,
        high: ColorRgb,
    },
    /// 3'lü Ok Simge Kümesi (Yeşil ▲ / Kehribar ▶ / Kırmızı ▼ — GridCraft tarzı).
    IconSet3Arrows,
    /// Formül tabanlı koşullu biçimlendirme kuralı (ör. `=$C2>1000`, `=B2="İstanbul"`).
    Formula(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CondFormatRule {
    pub r0: usize,
    pub c0: usize,
    pub r1: usize,
    pub c1: usize,
    pub kind: CondFormatKind,
    pub fill_color: Option<ColorRgb>,
    pub text_color: Option<ColorRgb>,
}

impl CondFormatRule {
    pub fn contains(&self, row: usize, col: usize) -> bool {
        row >= self.r0 && row <= self.r1 && col >= self.c0 && col <= self.c1
    }

    pub fn summary_label(&self) -> String {
        match &self.kind {
            CondFormatKind::GreaterThan(v) => format!("Büyüktür > {}", v),
            CondFormatKind::LessThan(v) => format!("Küçüktür < {}", v),
            CondFormatKind::Between(a, b) => format!("Arasında {}..{}", a, b),
            CondFormatKind::EqualsText(s) => format!("Eşittir \"{}\"", s),
            CondFormatKind::ContainsText(s) => format!("İçerir \"{}\"", s),
            CondFormatKind::Duplicates => "Yinelenen Değerler".to_string(),
            CondFormatKind::DataBar { .. } => "Veri Çubuğu (Data Bar)".to_string(),
            CondFormatKind::ColorScale3 { .. } => "3 Renkli Isı Ölçeği".to_string(),
            CondFormatKind::IconSet3Arrows => "3'lü Ok Simge Kümesi (▲▶▼)".to_string(),
            CondFormatKind::Formula(expr) => format!("Formül: {}", expr),
        }
    }

    /// Erişilebilir (ekran okuyucu / hücre ipucu) koşullu biçimlendirme açıklaması.
    pub fn accessible_description(&self, vis: &CondFormatVisual) -> String {
        let base = self.summary_label();
        match &self.kind {
            CondFormatKind::DataBar { .. } => {
                if let Some((frac, _)) = vis.data_bar {
                    format!("Koşullu Biçim: {} (%{:.0})", base, frac * 100.0)
                } else {
                    format!("Koşullu Biçim: {}", base)
                }
            }
            CondFormatKind::IconSet3Arrows => {
                let dir_txt = match vis.icon_arrow {
                    Some(1) => "Yüksek (Yukarı)",
                    Some(0) => "Orta (Yatay)",
                    Some(-1) => "Düşük (Aşağı)",
                    _ => "",
                };
                if dir_txt.is_empty() {
                    format!("Koşullu Biçim: {}", base)
                } else {
                    format!("Koşullu Biçim: {} — {}", base, dir_txt)
                }
            }
            _ => format!("Koşullu Biçim: {}", base),
        }
    }
}

/// Bir hücreye uygulanacak koşullu biçimlendirme görsel çıktısı.
#[derive(Clone, Copy, Debug, Default)]
pub struct CondFormatVisual {
    pub bg_color: Option<ColorRgb>,
    pub text_color: Option<ColorRgb>,
    /// Veri çubuğu doluluk oranı (`0.0..=1.0`) ve rengi.
    pub data_bar: Option<(f32, ColorRgb)>,
    /// Simge kümesi oku: `Some(1)` yeşil yukarı ▲, `Some(0)` kehribar yatay ▶, `Some(-1)` kırmızı aşağı ▼.
    pub icon_arrow: Option<i8>,
    /// Bu hücrede eşleşen koşullu biçimlendirme kural indeksleri bit maskesi (sıfır tahsis, erişilebilir ipucu için).
    pub matched_mask: u32,
}

struct RuleStats {
    min: f64,
    max: f64,
    duplicates: AHashSet<String>,
}

/// Kare başına bir kez oluşturulan hızlı koşullu biçimlendirme önbelleği.
#[derive(Default)]
pub struct CondFormatCache {
    stats: Vec<RuleStats>,
    /// Önbelleğin üretildiği sayfa `data_revision` değeri.
    pub data_revision: u64,
    /// Önbelleğin üretildiği kural sayısı.
    pub rule_count: usize,
    /// `CondFormatKind::Formula` değerlendirme sonuçları önbelleği: `(rule_idx, phys_row, col) -> bool`.
    /// `data_revision` veya `rule_count` değiştiğinde temizlenir.
    pub formula_results: AHashMap<(usize, usize, usize), bool>,
}

impl CondFormatCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Tüm istatistik ve formül önbelleklerini temizler.
    pub fn invalidate(&mut self) {
        self.stats.clear();
        self.formula_results.clear();
        self.data_revision = 0;
        self.rule_count = 0;
    }

    /// `data_revision` veya `rule_count` değiştiyse formül sonuç önbelleğini temizler.
    pub fn ensure_valid(&mut self, data_revision: u64, rule_count: usize) {
        if self.data_revision != data_revision || self.rule_count != rule_count {
            self.formula_results.clear();
            self.data_revision = data_revision;
            self.rule_count = rule_count;
        }
    }

    pub fn build(sheet: &Sheet, pool: &StringPool, style_table: &StyleTable) -> Self {
        let mut stats = Vec::with_capacity(sheet.cond_formats.len());
        if sheet.col_count() == 0 || sheet.row_count == 0 {
            for _ in &sheet.cond_formats {
                stats.push(RuleStats {
                    min: f64::INFINITY,
                    max: f64::NEG_INFINITY,
                    duplicates: AHashSet::new(),
                });
            }
            return Self {
                stats,
                data_revision: sheet.data_revision,
                rule_count: sheet.cond_formats.len(),
                formula_results: AHashMap::new(),
            };
        }
        const MAX_CF_TOTAL_SCAN_CELLS: usize = 2_000_000;
        let mut total_scanned = 0usize;
        let mut buf = String::with_capacity(64);
        for rule in &sheet.cond_formats {
            let mut min = f64::INFINITY;
            let mut max = f64::NEG_INFINITY;
            let mut duplicates = AHashSet::new();

            let r_end = rule.r1.min(sheet.row_count - 1);
            let c_end = rule.c1.min(sheet.col_count() - 1);
            let need_minmax = matches!(
                rule.kind,
                CondFormatKind::DataBar { .. }
                    | CondFormatKind::ColorScale3 { .. }
                    | CondFormatKind::IconSet3Arrows
            );
            let need_dups = matches!(rule.kind, CondFormatKind::Duplicates);

            if (need_minmax || need_dups)
                && rule.r0 <= r_end
                && rule.c0 <= c_end
                && total_scanned < MAX_CF_TOTAL_SCAN_CELLS
            {
                let mut seen: AHashSet<String> = AHashSet::new();
                // En fazla 50.000 satır ve toplam 2.000.000 hücreyi tarayarak büyük dosyalarda kare süresini koru
                let max_r = r_end.min(rule.r0.saturating_add(50_000));
                'row_loop: for r in rule.r0..=max_r {
                    for c in rule.c0..=c_end {
                        total_scanned += 1;
                        if total_scanned > MAX_CF_TOTAL_SCAN_CELLS {
                            break 'row_loop;
                        }
                        if need_minmax {
                            if let Some(n) = sheet.columns[c].get_numeric(r) {
                                if n.is_finite() {
                                    if n < min {
                                        min = n;
                                    }
                                    if n > max {
                                        max = n;
                                    }
                                }
                            }
                        }
                        if need_dups && !sheet.columns[c].is_cell_empty(r) {
                            sheet.format_cell_into(r, c, pool, style_table, &mut buf);
                            let low = buf.trim().to_lowercase();
                            if !low.is_empty() && !seen.insert(low.clone()) {
                                duplicates.insert(low);
                            }
                        }
                    }
                }
            }
            stats.push(RuleStats {
                min,
                max,
                duplicates,
            });
        }
        Self {
            stats,
            data_revision: sheet.data_revision,
            rule_count: sheet.cond_formats.len(),
            formula_results: AHashMap::new(),
        }
    }

    pub fn evaluate_cell(
        &self,
        sheet: &Sheet,
        row: usize,
        col: usize,
        num_val: Option<f64>,
        text_val: &str,
    ) -> CondFormatVisual {
        let mut out = CondFormatVisual::default();
        for (idx, rule) in sheet.cond_formats.iter().enumerate() {
            if !rule.contains(row, col) {
                continue;
            }
            let st = &self.stats[idx];
            match &rule.kind {
                CondFormatKind::GreaterThan(thr) => {
                    if let Some(v) = num_val {
                        if v > *thr {
                            if idx < 32 {
                                out.matched_mask |= 1u32 << idx;
                            }
                            if rule.fill_color.is_some() {
                                out.bg_color = rule.fill_color;
                            }
                            if rule.text_color.is_some() {
                                out.text_color = rule.text_color;
                            }
                        }
                    }
                }
                CondFormatKind::LessThan(thr) => {
                    if let Some(v) = num_val {
                        if v < *thr {
                            if idx < 32 {
                                out.matched_mask |= 1u32 << idx;
                            }
                            if rule.fill_color.is_some() {
                                out.bg_color = rule.fill_color;
                            }
                            if rule.text_color.is_some() {
                                out.text_color = rule.text_color;
                            }
                        }
                    }
                }
                CondFormatKind::Between(a, b) => {
                    if let Some(v) = num_val {
                        let lo = a.min(*b);
                        let hi = a.max(*b);
                        if v >= lo && v <= hi {
                            if idx < 32 {
                                out.matched_mask |= 1u32 << idx;
                            }
                            if rule.fill_color.is_some() {
                                out.bg_color = rule.fill_color;
                            }
                            if rule.text_color.is_some() {
                                out.text_color = rule.text_color;
                            }
                        }
                    }
                }
                CondFormatKind::EqualsText(needle) => {
                    if text_val.trim().eq_ignore_ascii_case(needle.trim()) {
                        if idx < 32 {
                            out.matched_mask |= 1u32 << idx;
                        }
                        if rule.fill_color.is_some() {
                            out.bg_color = rule.fill_color;
                        }
                        if rule.text_color.is_some() {
                            out.text_color = rule.text_color;
                        }
                    }
                }
                CondFormatKind::ContainsText(needle) => {
                    if !needle.is_empty()
                        && text_val.to_lowercase().contains(&needle.to_lowercase())
                    {
                        if idx < 32 {
                            out.matched_mask |= 1u32 << idx;
                        }
                        if rule.fill_color.is_some() {
                            out.bg_color = rule.fill_color;
                        }
                        if rule.text_color.is_some() {
                            out.text_color = rule.text_color;
                        }
                    }
                }
                CondFormatKind::Duplicates => {
                    let low = text_val.trim().to_lowercase();
                    if !low.is_empty() && st.duplicates.contains(&low) {
                        if idx < 32 {
                            out.matched_mask |= 1u32 << idx;
                        }
                        if rule.fill_color.is_some() {
                            out.bg_color = rule.fill_color;
                        }
                        if rule.text_color.is_some() {
                            out.text_color = rule.text_color;
                        }
                    }
                }
                CondFormatKind::DataBar { color } => {
                    if let Some(v) = num_val {
                        if st.max.is_finite() && st.min.is_finite() {
                            if idx < 32 {
                                out.matched_mask |= 1u32 << idx;
                            }
                            let span = (st.max - st.min).max(1e-9);
                            let frac = ((v - st.min) / span).clamp(0.05, 1.0) as f32;
                            out.data_bar = Some((frac, *color));
                        }
                    }
                }
                CondFormatKind::ColorScale3 { low, mid, high } => {
                    if let Some(v) = num_val {
                        if st.max.is_finite() && st.min.is_finite() {
                            if idx < 32 {
                                out.matched_mask |= 1u32 << idx;
                            }
                            let span = (st.max - st.min).max(1e-9);
                            let t = ((v - st.min) / span).clamp(0.0, 1.0) as f32;
                            let col_rgb = if t < 0.5 {
                                lerp_rgb(*low, *mid, t * 2.0)
                            } else {
                                lerp_rgb(*mid, *high, (t - 0.5) * 2.0)
                            };
                            out.bg_color = Some(col_rgb);
                        }
                    }
                }
                CondFormatKind::IconSet3Arrows => {
                    if let Some(v) = num_val {
                        if st.max.is_finite() && st.min.is_finite() {
                            if idx < 32 {
                                out.matched_mask |= 1u32 << idx;
                            }
                            let span = (st.max - st.min).max(1e-9);
                            let t = ((v - st.min) / span).clamp(0.0, 1.0);
                            out.icon_arrow = Some(if t >= 0.67 {
                                1
                            } else if t >= 0.33 {
                                0
                            } else {
                                -1
                            });
                        }
                    }
                }
                CondFormatKind::Formula(_) => {
                    if self.formula_results.get(&(idx, row, col)).copied() == Some(true) {
                        if idx < 32 {
                            out.matched_mask |= 1u32 << idx;
                        }
                        if rule.fill_color.is_some() {
                            out.bg_color = rule.fill_color;
                        }
                        if rule.text_color.is_some() {
                            out.text_color = rule.text_color;
                        }
                    }
                }
            }
        }
        out
    }
}

fn lerp_rgb(a: ColorRgb, b: ColorRgb, t: f32) -> ColorRgb {
    let t = t.clamp(0.0, 1.0);
    ColorRgb::new(
        (a.r as f32 + (b.r as f32 - a.r as f32) * t).round() as u8,
        (a.g as f32 + (b.g as f32 - a.g as f32) * t).round() as u8,
        (a.b as f32 + (b.b as f32 - a.b as f32) * t).round() as u8,
    )
}

// ======================= VERİ DOĞRULAMA =======================

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ValidationKind {
    List(Vec<String>),
    NumberRange { min: f64, max: f64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DataValidation {
    pub r0: usize,
    pub c0: usize,
    pub r1: usize,
    pub c1: usize,
    pub kind: ValidationKind,
}

impl DataValidation {
    pub fn contains(&self, row: usize, col: usize) -> bool {
        row >= self.r0 && row <= self.r1 && col >= self.c0 && col <= self.c1
    }

    pub fn validate(&self, raw_input: &str) -> Result<(), String> {
        let trimmed = raw_input.trim();
        if trimmed.is_empty() || trimmed.starts_with('=') {
            return Ok(());
        }
        match &self.kind {
            ValidationKind::List(items) => {
                let trimmed_low = crate::lower_tr_str(trimmed);
                if items
                    .iter()
                    .any(|x| crate::lower_tr_str(x.trim()) == trimmed_low)
                {
                    Ok(())
                } else {
                    Err(format!(
                        "Geçersiz değer: '{}' izin verilen listede yok ({})",
                        trimmed,
                        items.join(", ")
                    ))
                }
            }
            ValidationKind::NumberRange { min, max } => {
                let parsed = parse_validation_number(trimmed);
                match parsed {
                    Some(v) if v.is_finite() && v >= *min && v <= *max => Ok(()),
                    _ => Err(format!(
                        "Geçersiz sayı: değer {} ile {} arasında olmalıdır",
                        min, max
                    )),
                }
            }
        }
    }
}

/// Türkçe binlik nokta ve ondalık virgül (`1.250,50`, `1.000`, `-12.345,6`) ile
/// standart noktalı sayıları (`1250.5`, `0.125`) güvenli biçimde çözümler.
fn parse_validation_number(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    let (sign, unsigned) = if let Some(rest) = t.strip_prefix('-') {
        ("-", rest)
    } else if let Some(rest) = t.strip_prefix('+') {
        ("+", rest)
    } else {
        ("", t)
    };

    // 1. Türkçe ondalık virgüllü format: `12,50` veya `1.250,50`
    if unsigned.contains(',') && unsigned.matches(',').count() == 1 {
        if let Some((int_part, frac_part)) = unsigned.split_once(',') {
            let frac_ok = !frac_part.is_empty() && frac_part.bytes().all(|b| b.is_ascii_digit());
            let int_ok = if !frac_ok || int_part.is_empty() {
                false
            } else if int_part.contains('.') {
                let groups: Vec<&str> = int_part.split('.').collect();
                groups.len() >= 2
                    && !groups[0].is_empty()
                    && groups[0].len() <= 3
                    && groups[0].bytes().all(|b| b.is_ascii_digit())
                    && !(groups[0].len() > 1 && groups[0].starts_with('0'))
                    && groups[1..]
                        .iter()
                        .all(|g| g.len() == 3 && g.bytes().all(|b| b.is_ascii_digit()))
            } else {
                int_part.bytes().all(|b| b.is_ascii_digit())
            };
            if int_ok {
                let clean_int = if int_part.contains('.') {
                    int_part.replace('.', "")
                } else {
                    int_part.to_string()
                };
                let normalized = format!("{sign}{clean_int}.{frac_part}");
                return normalized.parse::<f64>().ok().filter(|v| v.is_finite());
            }
        }
        return None;
    }

    // 2. Türkçe binlik noktalı tam sayı formatı: `1.000`, `1.250.000` (0.123 veya 1.25 hariç!)
    if unsigned.contains('.') {
        let groups: Vec<&str> = unsigned.split('.').collect();
        if groups.len() >= 2
            && !groups[0].is_empty()
            && groups[0].len() <= 3
            && groups[0].bytes().all(|b| b.is_ascii_digit())
            && !groups[0].starts_with('0')
            && groups[1..]
                .iter()
                .all(|g| g.len() == 3 && g.bytes().all(|b| b.is_ascii_digit()))
        {
            let mut digits = String::with_capacity(t.len());
            digits.push_str(sign);
            for g in &groups {
                digits.push_str(g);
            }
            if let Ok(v) = digits.parse::<f64>() {
                if v.is_finite() {
                    return Some(v);
                }
            }
        }
    }

    // 3. Standart sayı formatı (`42`, `12.5`, `0.125`, `1e3`)
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

// ======================= ÖZET TABLO (PIVOT TABLE) MOTORU =======================

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PivotAgg {
    Sum,
    Count,
    Average,
    Min,
    Max,
}

impl PivotAgg {
    pub fn label(self) -> &'static str {
        match self {
            PivotAgg::Sum => "Toplam",
            PivotAgg::Count => "Say",
            PivotAgg::Average => "Ortalama",
            PivotAgg::Min => "En Küçük (Min)",
            PivotAgg::Max => "En Büyük (Mak)",
        }
    }
}

#[derive(Clone, Debug)]
pub struct PivotSpec {
    pub source_sheet: usize,
    pub row_col: usize,
    pub col_col: Option<usize>,
    pub val_col: usize,
    pub agg: PivotAgg,
    pub has_header: bool,
}

#[derive(Default)]
struct AggState {
    count: usize,
    num_count: usize,
    sum: f64,
    min: f64,
    max: f64,
}

impl AggState {
    fn push(&mut self, num: Option<f64>) {
        if self.count == 0 {
            self.min = f64::INFINITY;
            self.max = f64::NEG_INFINITY;
        }
        self.count += 1;
        if let Some(v) = num {
            self.num_count += 1;
            self.sum += v;
            if v < self.min {
                self.min = v;
            }
            if v > self.max {
                self.max = v;
            }
        }
    }

    fn finish(&self, agg: PivotAgg) -> f64 {
        let raw = match agg {
            PivotAgg::Sum => self.sum,
            PivotAgg::Count => self.count as f64,
            PivotAgg::Average => {
                if self.num_count == 0 {
                    0.0
                } else {
                    self.sum / self.num_count as f64
                }
            }
            PivotAgg::Min => {
                if self.min.is_finite() {
                    self.min
                } else {
                    0.0
                }
            }
            PivotAgg::Max => {
                if self.max.is_finite() {
                    self.max
                } else {
                    0.0
                }
            }
        };
        if raw == 0.0 || raw.abs() < 1e-12 {
            0.0
        } else {
            raw
        }
    }

    fn is_empty_for(&self, agg: PivotAgg) -> bool {
        match agg {
            PivotAgg::Average | PivotAgg::Min | PivotAgg::Max => self.num_count == 0,
            PivotAgg::Sum | PivotAgg::Count => self.count == 0,
        }
    }
}

/// Ham veri sayfasından milisaniyede biçimlendirilmiş yeni bir Özet Tablo (Pivot Table) sayfası oluşturur!
pub fn create_pivot_sheet(wb: &mut Workbook, spec: &PivotSpec) -> Result<usize, String> {
    if spec.source_sheet >= wb.sheets.len() {
        return Err("Kaynak sayfa bulunamadı".to_string());
    }
    let src_name = wb.sheets[spec.source_sheet].name.clone();
    let src_cols = wb.sheets[spec.source_sheet].col_count();
    if spec.row_col >= src_cols
        || spec.val_col >= src_cols
        || spec.col_col.is_some_and(|cc| cc >= src_cols)
    {
        return Err("Seçilen sütun sayfa sınırları dışında".to_string());
    }

    let mut base_name = format!("Özet_{}", src_name);
    if base_name.chars().count() > 26 {
        base_name = base_name.chars().take(26).collect();
    }
    let mut final_name = base_name.clone();
    let mut suffix = 2usize;
    while wb.sheets.iter().any(|s| {
        crate::lower_tr_str(&s.name) == crate::lower_tr_str(&final_name)
    }) {
        final_name = format!("{}_{}", base_name, suffix).chars().take(31).collect();
        suffix += 1;
    }

    let new_idx = wb.sheets.len();
    wb.sheets.push(Sheet::new(final_name));
    if let Err(e) = rebuild_pivot_sheet(wb, new_idx, spec, None) {
        wb.sheets.pop();
        return Err(e);
    }
    wb.active_sheet = new_idx;
    wb.dirty = true;
    Ok(new_idx)
}

/// Mevcut bir Özet Tablo (Pivot Table) sayfasını canlı olarak yeniden hesaplar (isteğe bağlı değer filtresiyle).
pub fn rebuild_pivot_sheet(
    wb: &mut Workbook,
    target_sheet: usize,
    spec: &PivotSpec,
    filter: Option<(usize, &str)>,
) -> Result<(), String> {
    const MAX_PIVOT_COL_GROUPS: usize = 1_000;
    const MAX_PIVOT_CELLS: usize = 2_000_000;

    if spec.source_sheet >= wb.sheets.len() {
        return Err("Kaynak sayfa bulunamadı".to_string());
    }
    if target_sheet >= wb.sheets.len() {
        return Err("Hedef özet sayfası bulunamadı".to_string());
    }
    if wb.sheets[target_sheet].protected {
        return Err(
            "Hedef özet tablo sayfası korumalı! Yenilemek için Gözden Geçir → Korumayı Kaldır kullanın."
                .to_string(),
        );
    }
    if spec.source_sheet == target_sheet {
        return Err("Kaynak ve hedef sayfa aynı olamaz".to_string());
    }
    let src = &wb.sheets[spec.source_sheet];
    if spec.row_col >= src.col_count()
        || spec.val_col >= src.col_count()
        || spec.col_col.is_some_and(|cc| cc >= src.col_count())
    {
        return Err("Seçilen sütun sayfa sınırları dışında".to_string());
    }
    let start_row = if spec.has_header { 1 } else { 0 };

    let mut row_hdr = String::new();
    let mut val_hdr = String::new();
    if spec.has_header && src.row_count > 0 {
        src.format_cell_into(0, spec.row_col, &wb.string_pool, &wb.style_table, &mut row_hdr);
        src.format_cell_into(0, spec.val_col, &wb.string_pool, &wb.style_table, &mut val_hdr);
    }
    if row_hdr.is_empty() {
        row_hdr = "Satır Etiketleri".to_string();
    }
    if val_hdr.is_empty() {
        val_hdr = "Değer".to_string();
    }

    let mut row_keys: BTreeSet<String> = BTreeSet::new();
    let mut col_keys: BTreeSet<String> = BTreeSet::new();
    let mut cells: AHashMap<(String, String), AggState> = AHashMap::new();
    let mut row_totals: BTreeMap<String, AggState> = BTreeMap::new();
    let mut col_totals: BTreeMap<String, AggState> = BTreeMap::new();
    let mut grand_total = AggState::default();

    let mut rk_buf = String::with_capacity(48);
    let mut ck_buf = String::with_capacity(48);
    let mut fk_buf = String::with_capacity(48);

    let active_filter = filter.and_then(|(fc, fv)| {
        let trimmed = fv.trim();
        if fc < src.col_count() && !trimmed.is_empty() && trimmed != "(Tümü)" {
            Some((fc, trimmed))
        } else {
            None
        }
    });

    // Filtre aktifse yalnızca görünür veri satırlarını özetle
    let vis_count = src.filter.visible_row_count(src.row_count);
    for vr in 0..vis_count {
        let Some(pr) = src.filter.physical_row(vr) else {
            continue;
        };
        if pr < start_row {
            continue;
        }
        if let Some((fc, expected)) = active_filter {
            src.format_cell_into(pr, fc, &wb.string_pool, &wb.style_table, &mut fk_buf);
            let fval = if fk_buf.trim().is_empty() {
                "(Boş)"
            } else {
                fk_buf.trim()
            };
            if crate::lower_tr_str(fval) != crate::lower_tr_str(expected) {
                continue;
            }
        }
        src.format_cell_into(pr, spec.row_col, &wb.string_pool, &wb.style_table, &mut rk_buf);
        let rk = if rk_buf.trim().is_empty() {
            "(Boş)".to_string()
        } else {
            rk_buf.trim().to_string()
        };

        let ck = if let Some(cc) = spec.col_col {
            if cc < src.col_count() {
                src.format_cell_into(pr, cc, &wb.string_pool, &wb.style_table, &mut ck_buf);
                if ck_buf.trim().is_empty() {
                    "(Boş)".to_string()
                } else {
                    ck_buf.trim().to_string()
                }
            } else {
                "Toplam".to_string()
            }
        } else {
            format!("{} ({})", spec.agg.label(), val_hdr)
        };

        let num = src.columns[spec.val_col].get_numeric(pr);
        row_keys.insert(rk.clone());
        col_keys.insert(ck.clone());
        if spec.col_col.is_some() && col_keys.len() > MAX_PIVOT_COL_GROUPS {
            return Err(format!(
                "Çapraz özet tablo sütun sayısı sınırı ({MAX_PIVOT_COL_GROUPS}) aşıldı"
            ));
        }
        if row_keys.len() + 2 > crate::EXCEL_MAX_ROWS {
            return Err(format!(
                "Özet tablo satır sayısı Excel sınırını ({}) aşıyor",
                crate::EXCEL_MAX_ROWS
            ));
        }
        if row_keys.len().saturating_mul(col_keys.len()) > MAX_PIVOT_CELLS {
            return Err(format!(
                "Özet tablo hücre sayısı güvenli sınırı ({MAX_PIVOT_CELLS}) aşıyor"
            ));
        }
        cells.entry((rk.clone(), ck.clone())).or_default().push(num);
        row_totals.entry(rk).or_default().push(num);
        col_totals.entry(ck).or_default().push(num);
        grand_total.push(num);
    }

    let has_col_group = spec.col_col.is_some();
    let col_list: Vec<String> = col_keys.into_iter().collect();
    let row_list: Vec<String> = row_keys.into_iter().collect();
    let total_out_cols = col_list.len() + 1 + usize::from(has_col_group);
    let total_out_rows = row_list.len() + 2;
    if has_col_group && col_list.len() > MAX_PIVOT_COL_GROUPS {
        return Err(format!(
            "Çapraz özet tablo sütun sayısı sınırı ({MAX_PIVOT_COL_GROUPS}) aşıldı"
        ));
    }
    if total_out_cols > crate::EXCEL_MAX_COLS || total_out_rows > crate::EXCEL_MAX_ROWS {
        return Err("Özet tablo boyutları Excel satır/sütun sınırlarını aşıyor".to_string());
    }
    if row_list.len().saturating_mul(col_list.len()) > MAX_PIVOT_CELLS {
        return Err(format!(
            "Özet tablo hücre sayısı güvenli sınırı ({MAX_PIVOT_CELLS}) aşıyor"
        ));
    }

    let hdr_style = wb.style_table.intern(CellStyle {
        bold: true,
        bg_color: Some(ColorRgb::new(33, 115, 70)),
        font_color: Some(ColorRgb::new(255, 255, 255)),
        h_align: HAlign::Center,
        borders: crate::style::CellBorders {
            bottom: BorderLine::Medium,
            ..Default::default()
        },
        ..Default::default()
    });
    let total_style = wb.style_table.intern(CellStyle {
        bold: true,
        bg_color: Some(ColorRgb::new(217, 225, 242)),
        font_color: Some(ColorRgb::new(31, 78, 120)),
        num_fmt: if spec.agg == PivotAgg::Count {
            NumberFormat::Integer
        } else {
            NumberFormat::Decimal2
        },
        borders: crate::style::CellBorders {
            top: BorderLine::Thin,
            bottom: BorderLine::Double,
            ..Default::default()
        },
        ..Default::default()
    });
    let val_style = wb.style_table.intern(CellStyle {
        num_fmt: if spec.agg == PivotAgg::Count {
            NumberFormat::Integer
        } else {
            NumberFormat::Decimal2
        },
        ..Default::default()
    });

    let target_name = wb.sheets[target_sheet].name.clone();
    let prev_data_rev = wb.sheets[target_sheet].data_revision;
    let prev_layout_rev = wb.sheets[target_sheet].layout_revision;
    let prev_filter_rev = wb.sheets[target_sheet].filter_revision;
    let existing_charts = std::mem::take(&mut wb.sheets[target_sheet].charts);
    let existing_slicers = std::mem::take(&mut wb.sheets[target_sheet].slicers);
    wb.sheets[target_sheet] = Sheet::new(target_name);
    wb.sheets[target_sheet].data_revision = prev_data_rev.wrapping_add(1).max(1);
    wb.sheets[target_sheet].layout_revision = prev_layout_rev.wrapping_add(1).max(1);
    wb.sheets[target_sheet].filter_revision = prev_filter_rev.wrapping_add(1).max(1);

    // Başlık satırı
    wb.sheets[target_sheet].set_cell_raw(0, 0, CellValue::Text(row_hdr), &mut wb.string_pool);
    wb.sheets[target_sheet].set_style_id(0, 0, hdr_style);
    for (ci, ck) in col_list.iter().enumerate() {
        wb.sheets[target_sheet].set_cell_raw(0, ci + 1, CellValue::Text(ck.clone()), &mut wb.string_pool);
        wb.sheets[target_sheet].set_style_id(0, ci + 1, hdr_style);
    }
    if has_col_group {
        let tc = col_list.len() + 1;
        wb.sheets[target_sheet].set_cell_raw(0, tc, CellValue::Text("Genel Toplam".into()), &mut wb.string_pool);
        wb.sheets[target_sheet].set_style_id(0, tc, hdr_style);
    }

    // Veri satırları
    let empty_dash_style = wb.style_table.intern(CellStyle {
        h_align: HAlign::Center,
        font_color: Some(ColorRgb::new(148, 163, 184)),
        ..Default::default()
    });
    for (ri, rk) in row_list.iter().enumerate() {
        let r = ri + 1;
        wb.sheets[target_sheet].set_cell_raw(r, 0, CellValue::Text(rk.clone()), &mut wb.string_pool);
        for (ci, ck) in col_list.iter().enumerate() {
            let cell_agg = cells.get(&(rk.clone(), ck.clone()));
            if cell_agg.map(|a| a.is_empty_for(spec.agg)).unwrap_or(true) {
                wb.sheets[target_sheet].set_cell_raw(
                    r,
                    ci + 1,
                    CellValue::Text("—".into()),
                    &mut wb.string_pool,
                );
                wb.sheets[target_sheet].set_style_id(r, ci + 1, empty_dash_style);
            } else {
                let v = cell_agg.map(|a| a.finish(spec.agg)).unwrap_or(0.0);
                let v = if v == 0.0 { 0.0 } else { v };
                wb.sheets[target_sheet].set_cell_raw(r, ci + 1, CellValue::Float(v), &mut wb.string_pool);
                wb.sheets[target_sheet].set_style_id(r, ci + 1, val_style);
            }
        }
        if has_col_group {
            let tc = col_list.len() + 1;
            let row_agg = row_totals.get(rk);
            if row_agg.map(|a| a.is_empty_for(spec.agg)).unwrap_or(true) {
                wb.sheets[target_sheet].set_cell_raw(r, tc, CellValue::Text("—".into()), &mut wb.string_pool);
                wb.sheets[target_sheet].set_style_id(r, tc, total_style);
            } else {
                let rt = row_agg.map(|a| a.finish(spec.agg)).unwrap_or(0.0);
                let rt = if rt == 0.0 { 0.0 } else { rt };
                wb.sheets[target_sheet].set_cell_raw(r, tc, CellValue::Float(rt), &mut wb.string_pool);
                wb.sheets[target_sheet].set_style_id(r, tc, total_style);
            }
        }
    }

    // Genel Toplam satırı
    let gt_row = row_list.len() + 1;
    wb.sheets[target_sheet].set_cell_raw(gt_row, 0, CellValue::Text("Genel Toplam".into()), &mut wb.string_pool);
    wb.sheets[target_sheet].set_style_id(gt_row, 0, total_style);
    for (ci, ck) in col_list.iter().enumerate() {
        let col_agg = col_totals.get(ck);
        if col_agg.map(|a| a.is_empty_for(spec.agg)).unwrap_or(true) {
            wb.sheets[target_sheet].set_cell_raw(gt_row, ci + 1, CellValue::Text("—".into()), &mut wb.string_pool);
            wb.sheets[target_sheet].set_style_id(gt_row, ci + 1, total_style);
        } else {
            let ct = col_agg.map(|a| a.finish(spec.agg)).unwrap_or(0.0);
            let ct = if ct == 0.0 { 0.0 } else { ct };
            wb.sheets[target_sheet].set_cell_raw(gt_row, ci + 1, CellValue::Float(ct), &mut wb.string_pool);
            wb.sheets[target_sheet].set_style_id(gt_row, ci + 1, total_style);
        }
    }
    if has_col_group {
        let tc = col_list.len() + 1;
        if grand_total.is_empty_for(spec.agg) {
            wb.sheets[target_sheet].set_cell_raw(gt_row, tc, CellValue::Text("—".into()), &mut wb.string_pool);
        } else {
            let gt_val = grand_total.finish(spec.agg);
            wb.sheets[target_sheet].set_cell_raw(
                gt_row,
                tc,
                CellValue::Float(if gt_val == 0.0 { 0.0 } else { gt_val }),
                &mut wb.string_pool,
            );
        }
        wb.sheets[target_sheet].set_style_id(gt_row, tc, total_style);
    }

    wb.sheets[target_sheet].freeze_rows = 1;
    wb.sheets[target_sheet].finalize_dimensions();
    let cc = wb.sheets[target_sheet].col_count();
    for c in 0..cc {
        wb.sheets[target_sheet].auto_fit_col(c, &wb.string_pool, &wb.style_table);
    }
    // Özet sayfaya bağlı Pivot Grafikleri ve Dilimleyicileri koru ve aralıklarını güncelle!
    let default_val_col = if cc > 1 { 1 } else { 0 };
    let mut restored_charts = existing_charts;
    for ch in &mut restored_charts {
        if ch.linked_pivot {
            ch.label_col = 0;
            if ch.value_col == 0 || ch.value_col >= cc {
                ch.value_col = default_val_col;
            }
            if row_list.is_empty() {
                // Boş özet tabloda "Genel Toplam" satırını grafik olarak çizme!
                ch.r0 = 1;
                ch.r1 = 0;
            } else {
                ch.r0 = 1;
                ch.r1 = row_list.len();
            }
        }
    }
    wb.sheets[target_sheet].charts = restored_charts;
    wb.sheets[target_sheet].slicers = existing_slicers;
    if wb.sheets[target_sheet].data_revision <= prev_data_rev {
        wb.sheets[target_sheet].data_revision = prev_data_rev.wrapping_add(1).max(1);
    }
    wb.dirty = true;
    Ok(())
}

// ======================= GRAFİK TANIMLARI =======================

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChartKind {
    Bar,
    Line,
    Pie,
}

impl ChartKind {
    pub fn label(self) -> &'static str {
        match self {
            ChartKind::Bar => "Sütun Grafiği",
            ChartKind::Line => "Çizgi Grafiği",
            ChartKind::Pie => "Pasta Grafiği",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChartSpec {
    pub title: String,
    pub kind: ChartKind,
    pub label_col: usize,
    pub value_col: usize,
    pub r0: usize,
    pub r1: usize,
    /// `true` ise özet tablo (Pivot) her yeniden hesaplandığında aralık otomatik güncellenir.
    #[serde(default)]
    pub linked_pivot: bool,
}

// ======================= VERİ DİLİMLEYİCİLERİ (SLICERS) =======================

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SlicerSpec {
    pub id: u32,
    pub title: String,
    pub col_index: usize,
    pub selected_values: Vec<String>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

// ======================= SENARYO YÖNETİCİSİ (WHAT-IF SCENARIOS) =======================

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScenarioSpec {
    pub name: String,
    pub changes: Vec<(u32, u32, String)>,
}

// ======================= HÜCRE İÇİ MİNİ GRAFİKLER (SPARKLINES) =======================

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SparklineKind {
    Line,
    Column,
    WinLoss,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SparklineSpec {
    pub target_row: usize,
    pub target_col: usize,
    pub src_r0: usize,
    pub src_c0: usize,
    pub src_r1: usize,
    pub src_c1: usize,
    pub kind: SparklineKind,
    pub color: ColorRgb,
}

// ======================= AKILLI SERİ DOLDURMA =======================

/// Doldurma tutamacı (Fill Handle) için akıllı seri değeri üretir:
/// - 2+ sayısal kaynak varsa aritmetik farkı sürdürür (`10, 20` -> `30, 40`).
/// - Tek tarih hücresini gün bazlı artırır (`Date(d)` -> `Date(d + step)`).
/// - Türkçe gün/ay adlarını döngüsel sürdürür (`Pazartesi..Pazar`, `Pzt..Paz`, `Ocak..Aralık`, `Oca..Ara`).
/// - Metin+sayı soneki varsa sayıyı taşma-güvenli artırır (`SHP-40001` -> `SHP-40002`).
/// - Tek kaynakta değeri tekrarlar.
pub fn infer_fill_value(source_vals: &[CellValue], step_from_start: usize) -> CellValue {
    infer_fill_value_signed(source_vals, step_from_start as isize)
}

const TR_DAYS_FULL: [&str; 7] = [
    "Pazartesi",
    "Salı",
    "Çarşamba",
    "Perşembe",
    "Cuma",
    "Cumartesi",
    "Pazar",
];
const TR_DAYS_SHORT: [&str; 7] = ["Pzt", "Sal", "Çar", "Per", "Cum", "Cmt", "Paz"];
const TR_MONTHS_FULL: [&str; 12] = [
    "Ocak",
    "Şubat",
    "Mart",
    "Nisan",
    "Mayıs",
    "Haziran",
    "Temmuz",
    "Ağustos",
    "Eylül",
    "Ekim",
    "Kasım",
    "Aralık",
];
const TR_MONTHS_SHORT: [&str; 12] = [
    "Oca", "Şub", "Mar", "Nis", "May", "Haz", "Tem", "Ağu", "Eyl", "Eki", "Kas", "Ara",
];

fn upper_tr_str(s: &str) -> String {
    s.chars()
        .map(|ch| match ch {
            'i' => 'İ',
            'ı' => 'I',
            'ç' => 'Ç',
            'ğ' => 'Ğ',
            'ö' => 'Ö',
            'ş' => 'Ş',
            'ü' => 'Ü',
            other => other.to_uppercase().next().unwrap_or(other),
        })
        .collect()
}

fn match_tr_cycle(input: &str, step_from_start: isize) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let low = crate::sheet::lower_tr_str(trimmed);
    let is_all_upper = trimmed
        .chars()
        .any(|c| c.is_alphabetic())
        && trimmed == upper_tr_str(trimmed);
    let is_all_lower = trimmed == low;

    for list in [
        &TR_DAYS_FULL[..],
        &TR_DAYS_SHORT[..],
        &TR_MONTHS_FULL[..],
        &TR_MONTHS_SHORT[..],
    ] {
        if let Some(pos) = list
            .iter()
            .position(|&item| crate::sheet::lower_tr_str(item) == low)
        {
            let next_idx = (pos as isize + step_from_start).rem_euclid(list.len() as isize) as usize;
            let raw = list[next_idx];
            return Some(if is_all_upper {
                upper_tr_str(raw)
            } else if is_all_lower {
                crate::sheet::lower_tr_str(raw)
            } else {
                raw.to_string()
            });
        }
    }
    None
}

/// İleri (`step_from_start >= 0`) veya geri (`step_from_start < 0`, Yukarı/Sol sürükleme) yönlü
/// akıllı doldurma seri değeri üretir.
pub fn infer_fill_value_signed(source_vals: &[CellValue], step_from_start: isize) -> CellValue {
    if source_vals.is_empty() {
        return CellValue::Empty;
    }
    // 1. Tümü sayısal ve en az 2 elemanlıysa aritmetik dizi
    if source_vals.len() >= 2 {
        let nums: Option<Vec<f64>> = source_vals
            .iter()
            .map(|v| match v {
                CellValue::Int(i) => Some(*i as f64),
                CellValue::Float(f) | CellValue::Date(f) => Some(*f),
                _ => None,
            })
            .collect();
        if let Some(ns) = nums {
            let all_dates = source_vals.iter().all(|v| matches!(v, CellValue::Date(_)));
            let next = if step_from_start < 0 {
                let delta = ns[1] - ns[0];
                ns[0] + delta * (step_from_start as f64)
            } else {
                let delta = ns[ns.len() - 1] - ns[ns.len() - 2];
                let extra = (step_from_start as usize)
                    .saturating_add(1)
                    .saturating_sub(source_vals.len()) as f64;
                ns[ns.len() - 1] + delta * extra
            };
            if all_dates {
                return CellValue::Date(next);
            }
            if next.fract() == 0.0 && next.abs() < 1e15 {
                return CellValue::Int(next as i64);
            }
            return CellValue::Float(next);
        }
    }

    // 2. Tek elemanlı özel seriler: Tarih (+step gün), Türkçe gün/ay adları, Metin+sayı soneki
    if source_vals.len() == 1 {
        if let CellValue::Date(d) = source_vals[0] {
            return CellValue::Date(d + step_from_start as f64);
        }
        if let CellValue::Text(ref s) = source_vals[0] {
            if let Some(cycled) = match_tr_cycle(s, step_from_start) {
                return CellValue::Text(cycled);
            }
            let digit_start = s
                .char_indices()
                .rev()
                .take_while(|(_, ch)| ch.is_ascii_digit())
                .last()
                .map(|(idx, _)| idx);
            if let Some(ds) = digit_start {
                let prefix = &s[..ds];
                let num_part = &s[ds..];
                if let Ok(base) = num_part.parse::<u64>() {
                    let next = if step_from_start >= 0 {
                        base.saturating_add(step_from_start as u64)
                    } else {
                        base.saturating_sub(step_from_start.unsigned_abs() as u64)
                    };
                    let width = num_part.len();
                    return CellValue::Text(format!("{}{:0width$}", prefix, next, width = width));
                }
            }
        }
    }

    let idx = step_from_start.rem_euclid(source_vals.len() as isize) as usize;
    source_vals[idx].clone()
}

// ======================= TABLO OLARAK BİÇİMLENDİR (v5.0) =======================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TablePreset {
    OfficeBlue,
    ExcelGreen,
    WarmOrange,
    SlateGray,
    MidnightDark,
}

impl TablePreset {
    pub fn label(self) -> &'static str {
        match self {
            TablePreset::OfficeBlue => "Klasik Mavi Tablo",
            TablePreset::ExcelGreen => "Anvil Yeşil Tablo",
            TablePreset::WarmOrange => "Turuncu Tablo",
            TablePreset::SlateGray => "Kurumsal Gri Tablo",
            TablePreset::MidnightDark => "Koyu Antrasit Tablo",
        }
    }

    pub fn colors(self) -> (ColorRgb, ColorRgb, ColorRgb, ColorRgb) {
        // (header_bg, band_bg, border_color, header_fg)
        match self {
            TablePreset::OfficeBlue => (
                ColorRgb::new(68, 114, 196),
                ColorRgb::new(217, 225, 242),
                ColorRgb::new(142, 169, 219),
                ColorRgb::new(255, 255, 255),
            ),
            TablePreset::ExcelGreen => (
                ColorRgb::new(33, 115, 70),
                ColorRgb::new(226, 239, 218),
                ColorRgb::new(169, 208, 142),
                ColorRgb::new(255, 255, 255),
            ),
            TablePreset::WarmOrange => (
                ColorRgb::new(237, 125, 49),
                ColorRgb::new(252, 228, 214),
                ColorRgb::new(244, 176, 132),
                ColorRgb::new(255, 255, 255),
            ),
            TablePreset::SlateGray => (
                ColorRgb::new(91, 107, 124),
                ColorRgb::new(237, 240, 244),
                ColorRgb::new(180, 190, 200),
                ColorRgb::new(255, 255, 255),
            ),
            TablePreset::MidnightDark => (
                ColorRgb::new(38, 42, 48),
                ColorRgb::new(56, 62, 70),
                ColorRgb::new(96, 104, 116),
                ColorRgb::new(255, 255, 255),
            ),
        }
    }
}

/// Seçili aralığı MS Excel `Tablo Olarak Biçimlendir` şablonuyla biçimlendirir:
/// kalın başlık, zebra satırlar, kenarlıklar, AutoFilter ve isteğe bağlı alt toplam satırı!
pub fn format_as_table(
    wb: &mut Workbook,
    sheet_idx: usize,
    r0: usize,
    r1: usize,
    c0: usize,
    c1: usize,
    preset: TablePreset,
    enable_filter: bool,
) -> usize {
    if sheet_idx >= wb.sheets.len() || r1 < r0 || c1 < c0 {
        return 0;
    }
    let (hdr_bg, band_bg, bdr_col, hdr_fg) = preset.colors();
    let max_r = r1.min(r0 + 50_000);

    // Başlık satırı
    wb.apply_style_to_range(sheet_idx, r0, r0, c0, c1, |st| {
        st.bold = true;
        st.bg_color = Some(hdr_bg);
        st.font_color = Some(hdr_fg);
        st.borders.top = BorderLine::Thin;
        st.borders.bottom = BorderLine::Medium;
        st.borders.color = Some(bdr_col);
    });

    // Veri satırları (zebra şeritler + ince yatay çizgiler)
    for r in (r0 + 1)..=max_r {
        let is_band = (r - r0) % 2 == 1;
        wb.apply_style_to_range(sheet_idx, r, r, c0, c1, |st| {
            if is_band {
                st.bg_color = Some(band_bg);
            } else {
                st.bg_color = None;
            }
            st.borders.bottom = BorderLine::Thin;
            st.borders.color = Some(bdr_col);
            if r == max_r {
                st.borders.bottom = BorderLine::Medium;
            }
        });
    }

    if enable_filter {
        wb.sheets[sheet_idx].filter.enabled = true;
        wb.sheets[sheet_idx].filter.header_row = r0;
    }
    let style_name = match preset {
        TablePreset::OfficeBlue => "TableStyleMedium2",
        TablePreset::ExcelGreen => "TableStyleMedium7",
        TablePreset::WarmOrange => "TableStyleMedium3",
        TablePreset::SlateGray => "TableStyleMedium1",
        TablePreset::MidnightDark => "TableStyleDark1",
    };
    let next_id = wb.sheets[sheet_idx].tables.len() + 1;
    let tbl_name = format!("Tablo{}_{}", sheet_idx + 1, next_id);
    wb.sheets[sheet_idx]
        .tables
        .retain(|t| t.r1 < r0 || t.r0 > max_r || t.c1 < c0 || t.c0 > c1);
    wb.sheets[sheet_idx].tables.push(crate::TableSpec {
        name: tbl_name,
        r0,
        c0,
        r1: max_r,
        c1,
        style_name: style_name.to_string(),
        has_filter: enable_filter,
    });
    wb.dirty = true;
    max_r - r0 + 1
}

// ======================= HIZLI DOLDURMA / FLASH FILL (Ctrl+E — v5.0) =======================

#[derive(Clone, Debug)]
enum FlashPattern {
    Upper(usize),
    Lower(usize),
    PrefixBefore { src_col: usize, delim: String },
    SuffixAfter { src_col: usize, delim: String },
    FirstWord(usize),
    LastWord(usize),
    InitialAndLast(usize),
    ConcatTwo { c1: usize, sep: String, c2: usize },
}

/// MS Excel `Hızlı Doldurma (Ctrl+E)`: hedef sütundaki örnek hücre(ler)den sol sütunlarla
/// olan örüntüyü otomatik çıkarır ve sütunun geri kalanını milisaniyede doldurur!
pub fn flash_fill_column(wb: &mut Workbook, sheet_idx: usize, target_col: usize) -> Result<usize, String> {
    if sheet_idx >= wb.sheets.len() || target_col == 0 {
        return Err("Hızlı Doldurma için sol tarafta kaynak veri sütunu olmalıdır".to_string());
    }
    let row_count = wb.sheets[sheet_idx].row_count;
    if row_count < 2 {
        return Err("Doldurulacak yeterli satır yok".to_string());
    }

    // Hedef sütundaki ilk dolu veri örneğini bul (satır 1'den başlayarak, satır 0 başlık olabilir)
    let mut example_row: Option<usize> = None;
    let mut example_out = String::new();
    let mut buf = String::new();
    for r in 1..row_count.min(200) {
        if target_col < wb.sheets[sheet_idx].col_count()
            && !wb.sheets[sheet_idx].columns[target_col].is_cell_empty(r)
        {
            wb.sheets[sheet_idx].format_cell_into(r, target_col, &wb.string_pool, &wb.style_table, &mut buf);
            if !buf.trim().is_empty() {
                example_row = Some(r);
                example_out = buf.trim().to_string();
                break;
            }
        }
    }
    let Some(ex_r) = example_row else {
        return Err("Önce hedef sütunda en az 1 örnek hücre yazın (ör. ilk satıra sonuç örneği)".to_string());
    };

    // Sol komşu sütun değerlerini oku
    let left_c = target_col - 1;
    let mut left_ex = String::new();
    wb.sheets[sheet_idx].format_cell_into(ex_r, left_c, &wb.string_pool, &wb.style_table, &mut left_ex);
    let left_ex = left_ex.trim().to_string();

    let mut pattern: Option<FlashPattern> = None;

    // 1. İki sol sütunun birleşimi mi? (ör. Ad + " " + Soyad)
    if target_col >= 2 {
        let c1 = target_col - 2;
        let c2 = target_col - 1;
        let mut s1 = String::new();
        let mut s2 = String::new();
        wb.sheets[sheet_idx].format_cell_into(ex_r, c1, &wb.string_pool, &wb.style_table, &mut s1);
        wb.sheets[sheet_idx].format_cell_into(ex_r, c2, &wb.string_pool, &wb.style_table, &mut s2);
        let (t1, t2) = (s1.trim(), s2.trim());
        if !t1.is_empty() && !t2.is_empty() && example_out.starts_with(t1) && example_out.ends_with(t2) {
            let mid_start = t1.len();
            let mid_end = example_out.len().saturating_sub(t2.len());
            if mid_end >= mid_start {
                let sep = example_out[mid_start..mid_end].to_string();
                pattern = Some(FlashPattern::ConcatTwo { c1, sep, c2 });
            }
        }
    }

    // 2. Tek sol sütun dönüşümleri (Türkçe i↔İ, ı↔I duyarlı)
    if pattern.is_none() && !left_ex.is_empty() {
        let up_tr = crate::upper_tr_str(&left_ex);
        let low_tr = crate::lower_tr_str(&left_ex);
        if (example_out == up_tr || example_out == left_ex.to_uppercase()) && example_out != left_ex
        {
            pattern = Some(FlashPattern::Upper(left_c));
        } else if (example_out == low_tr || example_out == left_ex.to_lowercase())
            && example_out != left_ex
        {
            pattern = Some(FlashPattern::Lower(left_c));
        } else {
            // Ayırıcı bazlı önek/sonek (`-`, `_`, `/`, `@`, `.`, ` `)
            for delim in ["-", "_", "@", "/", ".", " ", ":", ";"] {
                if let Some((pre, suf)) = left_ex.split_once(delim) {
                    if example_out == pre.trim() {
                        pattern = Some(FlashPattern::PrefixBefore {
                            src_col: left_c,
                            delim: delim.to_string(),
                        });
                        break;
                    }
                    if example_out == suf.trim() {
                        pattern = Some(FlashPattern::SuffixAfter {
                            src_col: left_c,
                            delim: delim.to_string(),
                        });
                        break;
                    }
                }
            }
        }
    }

    // 3. Kelime çıkarımı (ilk kelime, son kelime, baş harf + soyad)
    if pattern.is_none() && !left_ex.is_empty() {
        let words: Vec<&str> = left_ex.split_whitespace().collect();
        if words.len() >= 2 {
            if example_out == words[0] {
                pattern = Some(FlashPattern::FirstWord(left_c));
            } else if example_out == *words.last().unwrap() {
                pattern = Some(FlashPattern::LastWord(left_c));
            } else if let Some(first_ch) = words[0].chars().next() {
                let init_last = format!("{}. {}", first_ch, words.last().unwrap());
                if example_out.eq_ignore_ascii_case(&init_last) {
                    pattern = Some(FlashPattern::InitialAndLast(left_c));
                }
            }
        }
    }

    let Some(pat) = pattern else {
        return Err("Örnek ile sol sütun arasında eşleşen bir Hızlı Doldurma örüntüsü bulunamadı".to_string());
    };

    let mut filled = 0usize;
    let mut skipped_locked = 0usize;
    let mut changes: Vec<(usize, usize, CellValue, CellValue)> = Vec::new();
    let mut b1 = String::new();
    let mut b2 = String::new();
    for r in 1..row_count {
        if r == ex_r {
            continue;
        }
        if target_col < wb.sheets[sheet_idx].col_count()
            && !wb.sheets[sheet_idx].columns[target_col].is_cell_empty(r)
        {
            continue; // Kullanıcının zaten doldurduğu satıra dokunma
        }
        if wb.is_cell_locked(sheet_idx, r, target_col) {
            skipped_locked += 1;
            continue;
        }
        let val_opt: Option<String> = match &pat {
            FlashPattern::Upper(c) => {
                wb.sheets[sheet_idx].format_cell_into(r, *c, &wb.string_pool, &wb.style_table, &mut b1);
                let t = b1.trim();
                if t.is_empty() { None } else { Some(crate::upper_tr_str(t)) }
            }
            FlashPattern::Lower(c) => {
                wb.sheets[sheet_idx].format_cell_into(r, *c, &wb.string_pool, &wb.style_table, &mut b1);
                let t = b1.trim();
                if t.is_empty() { None } else { Some(crate::lower_tr_str(t)) }
            }
            FlashPattern::PrefixBefore { src_col, delim } => {
                wb.sheets[sheet_idx].format_cell_into(r, *src_col, &wb.string_pool, &wb.style_table, &mut b1);
                b1.trim().split_once(delim.as_str()).map(|(p, _)| p.trim().to_string())
            }
            FlashPattern::SuffixAfter { src_col, delim } => {
                wb.sheets[sheet_idx].format_cell_into(r, *src_col, &wb.string_pool, &wb.style_table, &mut b1);
                b1.trim().split_once(delim.as_str()).map(|(_, s)| s.trim().to_string())
            }
            FlashPattern::FirstWord(c) => {
                wb.sheets[sheet_idx].format_cell_into(r, *c, &wb.string_pool, &wb.style_table, &mut b1);
                b1.split_whitespace().next().map(|w| w.to_string())
            }
            FlashPattern::LastWord(c) => {
                wb.sheets[sheet_idx].format_cell_into(r, *c, &wb.string_pool, &wb.style_table, &mut b1);
                b1.split_whitespace().last().map(|w| w.to_string())
            }
            FlashPattern::InitialAndLast(c) => {
                wb.sheets[sheet_idx].format_cell_into(r, *c, &wb.string_pool, &wb.style_table, &mut b1);
                let ws: Vec<&str> = b1.split_whitespace().collect();
                if ws.len() >= 2 {
                    ws[0].chars().next().map(|ch| format!("{}. {}", ch, ws.last().unwrap()))
                } else {
                    None
                }
            }
            FlashPattern::ConcatTwo { c1, sep, c2 } => {
                wb.sheets[sheet_idx].format_cell_into(r, *c1, &wb.string_pool, &wb.style_table, &mut b1);
                wb.sheets[sheet_idx].format_cell_into(r, *c2, &wb.string_pool, &wb.style_table, &mut b2);
                let (t1, t2) = (b1.trim(), b2.trim());
                if t1.is_empty() && t2.is_empty() {
                    None
                } else {
                    Some(format!("{}{}{}", t1, sep, t2))
                }
            }
        };
        if let Some(res) = val_opt {
            let old_val = wb.sheets[sheet_idx].get_cell(r, target_col, &wb.string_pool);
            let new_val = CellValue::parse_user_input(&res);
            wb.sheets[sheet_idx].set_cell_raw(
                r,
                target_col,
                new_val.clone(),
                &mut wb.string_pool,
            );
            changes.push((r, target_col, old_val, new_val));
            filled += 1;
        }
    }

    if filled == 0 && skipped_locked > 0 {
        return Err(
            "Hedef hücreler korumalı! Hızlı Doldurma için Gözden Geçir → Korumayı Kaldır kullanın."
                .to_string(),
        );
    }

    if filled > 0 {
        wb.sheets[sheet_idx].finalize_dimensions();
        wb.undo_stack.push(crate::UndoAction::SetCellsBatch {
            sheet_idx,
            changes,
        });
        wb.undo_stack.set_last_label("Hızlı Doldurma");
        wb.dirty = true;
    }
    Ok(filled)
}

// ======================= v9.0.0: VERİ ALT TOPLAM (DATA SUBTOTALS) =======================

/// Alt toplam işlev kodunun Türkçe özet etiketini döndürür.
pub fn subtotal_func_label(agg_func_code: u8) -> Result<&'static str, String> {
    let base = if agg_func_code >= 100 {
        agg_func_code - 100
    } else {
        agg_func_code
    };
    match base {
        9 => Ok("Toplam"),
        1 => Ok("Ortalama"),
        2 | 3 => Ok("Say"),
        5 => Ok("Min"),
        4 => Ok("Maks"),
        6 => Ok("Çarpım"),
        _ => Err(format!("Desteklenmeyen Alt Toplam işlev kodu: {}", agg_func_code)),
    }
}

/// Sayfadaki mevcut tüm `=SUBTOTAL(...)` alt toplam özet satırlarını kaldırır ve
/// silinen sıralı fiziksel satır indekslerini döndürür (formül kaydırma & Undo için).
pub fn remove_subtotals_tracked(wb: &mut Workbook, sheet_idx: usize) -> Vec<u32> {
    if sheet_idx >= wb.sheets.len() {
        return Vec::new();
    }
    let row_count = wb.sheets[sheet_idx].row_count;
    if row_count <= 1 {
        return Vec::new();
    }
    let mut subtotal_rows: Vec<u32> = Vec::new();
    let mut seen: AHashSet<usize> = AHashSet::new();
    for (&(r, _c), formula) in &wb.sheets[sheet_idx].formulas {
        if r >= 1 && (r as usize) < row_count {
            let trimmed = formula.trim().to_ascii_uppercase();
            if (trimmed.starts_with("=SUBTOTAL(") || trimmed.starts_with("=ALTTOPLAM("))
                && seen.insert(r as usize)
            {
                subtotal_rows.push(r);
            }
        }
    }
    if subtotal_rows.is_empty() {
        return Vec::new();
    }
    subtotal_rows.sort_unstable();
    let mut keep = crate::bitmask::BitMask::new_all_true(row_count);
    for &r in &subtotal_rows {
        keep.set(r as usize, false);
    }
    let removed = wb.sheets[sheet_idx].compact_by_keep_mask(&keep);
    if removed > 0 {
        wb.sheets[sheet_idx].row_groups.clear();
        wb.sheets[sheet_idx].hidden_rows.clear();
        wb.sheets[sheet_idx].finalize_dimensions();
        if wb.sheets[sheet_idx].filter.has_active_rules() {
            wb.recompute_filter(sheet_idx);
        }
        wb.bump_formula_version();
        wb.dirty = true;
    }
    subtotal_rows
}

/// Sayfadaki mevcut tüm `=SUBTOTAL(...)` alt toplam özet satırlarını kaldırır.
/// Silinen özet satır sayısını döndürür.
pub fn remove_subtotals(wb: &mut Workbook, sheet_idx: usize) -> usize {
    remove_subtotals_tracked(wb, sheet_idx).len()
}

/// `Veri → Alt Toplam`: özet satırlarını ekler ve sırasıyla
/// `(eklenen_satır_indeksleri, yeni_subtotal_formül_hücreleri)` bilgisini döndürür.
/// `insert_formulas = false` verildiğinde yeni `=SUBTOTAL(...)` formüllerini henüz `sheet.formulas`
/// içine yazmaz; böylece çağıran mevcut çapraz-sayfa formüllerini satır kaydırmayla güncelleyip
/// ardından yeni `=SUBTOTAL(...)` formüllerini dokunulmadan yerleştirebilir.
#[allow(clippy::too_many_arguments)]
pub fn apply_subtotals_tracked(
    wb: &mut Workbook,
    sheet_idx: usize,
    group_col: usize,
    agg_func_code: u8,
    target_cols: &[usize],
    replace_existing: bool,
    insert_formulas: bool,
) -> Result<(Vec<u32>, Vec<usize>, Vec<((u32, u32), String)>), String> {
    if sheet_idx >= wb.sheets.len() {
        return Err("Geçersiz sayfa indeksi".to_string());
    }
    let suffix = subtotal_func_label(agg_func_code)?;
    let mut cols: Vec<usize> = target_cols.to_vec();
    cols.sort_unstable();
    cols.dedup();
    if cols.is_empty() {
        return Err("En az bir hedef sütun seçilmelidir".to_string());
    }

    let removed_old = if replace_existing {
        remove_subtotals_tracked(wb, sheet_idx)
    } else {
        Vec::new()
    };

    let max_needed_col = cols.iter().copied().max().unwrap_or(0).max(group_col);
    wb.sheets[sheet_idx].ensure_dimensions(2, max_needed_col + 1);
    wb.sheets[sheet_idx].finalize_dimensions();

    // Başlık satırı (satır 0) hariç son dolu veri satırını bul
    let row_count = wb.sheets[sheet_idx].row_count;
    let col_count = wb.sheets[sheet_idx].col_count();
    let mut last_data_row = 0usize;
    for r in 1..row_count {
        let mut any_non_empty = false;
        if group_col < col_count && !wb.sheets[sheet_idx].columns[group_col].is_cell_empty(r) {
            any_non_empty = true;
        }
        if !any_non_empty {
            for &tc in &cols {
                if tc < col_count && !wb.sheets[sheet_idx].columns[tc].is_cell_empty(r) {
                    any_non_empty = true;
                    break;
                }
            }
        }
        if any_non_empty {
            last_data_row = r;
        }
    }
    if last_data_row < 1 {
        return Err("Alt toplam hesaplanacak veri satırı bulunamadı".to_string());
    }

    // Ardışık grupları topla: `(grup_etiketi, başlangıç_satırı, bitiş_satırı)`
    let mut groups: Vec<(String, usize, usize)> = Vec::new();
    let mut buf = String::with_capacity(64);
    let mut cur_label: Option<String> = None;
    let mut cur_start = 1usize;

    for r in 1..=last_data_row {
        wb.sheets[sheet_idx].format_cell_into(
            r,
            group_col,
            &wb.string_pool,
            &wb.style_table,
            &mut buf,
        );
        let key = buf.trim().to_string();
        match &cur_label {
            None => {
                cur_label = Some(key);
                cur_start = r;
            }
            Some(prev) if prev == &key => {}
            Some(prev) => {
                groups.push((prev.clone(), cur_start, r - 1));
                cur_label = Some(key);
                cur_start = r;
            }
        }
    }
    if let Some(prev) = cur_label {
        groups.push((prev, cur_start, last_data_row));
    }
    if groups.is_empty() {
        return Err("Gruplanacak veri bulunamadı".to_string());
    }

    // Özet satırı ve Genel Toplam satırı stilleri
    let mut sub_style = CellStyle::default();
    sub_style.bold = true;
    sub_style.bg_color = Some(ColorRgb::new(237, 244, 240));
    sub_style.borders.top = BorderLine::Thin;
    sub_style.borders.bottom = BorderLine::Thin;
    let sub_sid = wb.style_table.intern(sub_style);

    let mut grand_style = CellStyle::default();
    grand_style.bold = true;
    grand_style.bg_color = Some(ColorRgb::new(220, 236, 227));
    grand_style.borders.top = BorderLine::Medium;
    grand_style.borders.bottom = BorderLine::Double;
    let grand_sid = wb.style_table.intern(grand_style);

    // Tablo genişliği (stil boyanacak son sütun)
    let mut style_end_col = max_needed_col;
    for c in 0..col_count {
        if !wb.sheets[sheet_idx].columns[c].is_cell_empty(0) {
            style_end_col = style_end_col.max(c);
        }
    }

    let mut inserted_positions: Vec<usize> = Vec::with_capacity(groups.len() + 1);
    let mut generated_formulas: Vec<((u32, u32), String)> = Vec::new();
    let mut inserted = 0usize;
    for (label, orig_start, orig_end) in groups {
        let cur_start = orig_start + inserted;
        let cur_end = orig_end + inserted;
        let insert_pos = cur_end + 1;

        wb.sheets[sheet_idx].insert_empty_row(insert_pos);
        inserted_positions.push(insert_pos);
        let display_group = if label.is_empty() {
            "(Boş)".to_string()
        } else {
            label
        };
        let row_label = format!("{} {}", display_group, suffix);
        wb.sheets[sheet_idx].set_cell_raw(
            insert_pos,
            group_col,
            CellValue::Text(row_label),
            &mut wb.string_pool,
        );
        for c in 0..=style_end_col {
            wb.sheets[sheet_idx].set_style_id(insert_pos, c, sub_sid);
        }
        for &tc in &cols {
            let col_l = crate::column::col_index_to_letters(tc);
            let formula = format!(
                "=SUBTOTAL({}, {}{}:{}{})",
                agg_func_code,
                col_l,
                cur_start + 1,
                col_l,
                cur_end + 1
            );
            if insert_formulas {
                wb.sheets[sheet_idx]
                    .formulas
                    .insert((insert_pos as u32, tc as u32), formula.clone());
            }
            generated_formulas.push(((insert_pos as u32, tc as u32), formula));
        }
        wb.sheets[sheet_idx].group_rows(cur_start, cur_end);
        inserted += 1;
    }

    // En alta Genel Toplam / Genel Özet satırı
    let grand_pos = last_data_row + inserted + 1;
    wb.sheets[sheet_idx].insert_empty_row(grand_pos);
    inserted_positions.push(grand_pos);
    let grand_label = format!("Genel {}", suffix);
    wb.sheets[sheet_idx].set_cell_raw(
        grand_pos,
        group_col,
        CellValue::Text(grand_label),
        &mut wb.string_pool,
    );
    for c in 0..=style_end_col {
        wb.sheets[sheet_idx].set_style_id(grand_pos, c, grand_sid);
    }
    for &tc in &cols {
        let col_l = crate::column::col_index_to_letters(tc);
        // Satır 2..=grand_pos (1-tabanlı: ilk veri satırından son grup özetine kadar;
        // SUBTOTAL iç içe SUBTOTAL hücrelerini otomatik atladığı için çift sayım olmaz!)
        let formula = format!(
            "=SUBTOTAL({}, {}2:{}{})",
            agg_func_code, col_l, col_l, grand_pos
        );
        if insert_formulas {
            wb.sheets[sheet_idx]
                .formulas
                .insert((grand_pos as u32, tc as u32), formula.clone());
        }
        generated_formulas.push(((grand_pos as u32, tc as u32), formula));
    }

    wb.sheets[sheet_idx].finalize_dimensions();
    if wb.sheets[sheet_idx].filter.has_active_rules() {
        wb.recompute_filter(sheet_idx);
    }
    wb.bump_formula_version();
    wb.dirty = true;
    Ok((removed_old, inserted_positions, generated_formulas))
}

/// `Veri → Alt Toplam`: `group_col` sütunundaki ardışık grupların her değişiminde
/// kalın stilli özet satırı (`"<Grup> Toplam"` / `"<Grup> Ortalama"` / vb.) ve canlı
/// `=SUBTOTAL(code, C2:C5)` formülleri ekler; en alta kalın `"Genel Toplam"` (veya ilgili işlev)
/// satırı yerleştirir. Eklenen toplam özet satırı sayısını döndürür.
pub fn apply_subtotals(
    wb: &mut Workbook,
    sheet_idx: usize,
    group_col: usize,
    agg_func_code: u8,
    target_cols: &[usize],
    replace_existing: bool,
) -> Result<usize, String> {
    let (_, inserted, _) = apply_subtotals_tracked(
        wb,
        sheet_idx,
        group_col,
        agg_func_code,
        target_cols,
        replace_existing,
        true,
    )?;
    Ok(inserted.len())
}
