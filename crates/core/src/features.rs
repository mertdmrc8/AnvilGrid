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
}

struct RuleStats {
    min: f64,
    max: f64,
    duplicates: AHashSet<String>,
}

/// Kare başına bir kez oluşturulan hızlı koşullu biçimlendirme önbelleği.
pub struct CondFormatCache {
    stats: Vec<RuleStats>,
}

impl CondFormatCache {
    pub fn build(sheet: &Sheet, pool: &StringPool, style_table: &StyleTable) -> Self {
        let mut stats = Vec::with_capacity(sheet.cond_formats.len());
        let mut buf = String::with_capacity(64);
        for rule in &sheet.cond_formats {
            let mut min = f64::INFINITY;
            let mut max = f64::NEG_INFINITY;
            let mut duplicates = AHashSet::new();

            let r_end = rule.r1.min(sheet.row_count.saturating_sub(1));
            let c_end = rule.c1.min(sheet.col_count().saturating_sub(1));
            let need_minmax = matches!(
                rule.kind,
                CondFormatKind::DataBar { .. } | CondFormatKind::ColorScale3 { .. }
            );
            let need_dups = matches!(rule.kind, CondFormatKind::Duplicates);

            if (need_minmax || need_dups) && rule.r0 <= r_end && rule.c0 <= c_end {
                let mut seen: AHashSet<String> = AHashSet::new();
                // En fazla 50.000 hücreyi tarayarak büyük dosyalarda kare süresini koru
                let max_r = r_end.min(rule.r0 + 50_000);
                for r in rule.r0..=max_r {
                    for c in rule.c0..=c_end {
                        if need_minmax {
                            if let Some(n) = sheet.columns[c].get_numeric(r) {
                                if n < min {
                                    min = n;
                                }
                                if n > max {
                                    max = n;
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
        Self { stats }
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
                            let span = (st.max - st.min).max(1e-9);
                            let frac = ((v - st.min) / span).clamp(0.05, 1.0) as f32;
                            out.data_bar = Some((frac, *color));
                        }
                    }
                }
                CondFormatKind::ColorScale3 { low, mid, high } => {
                    if let Some(v) = num_val {
                        if st.max.is_finite() && st.min.is_finite() {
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
                if items.iter().any(|x| x.eq_ignore_ascii_case(trimmed)) {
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
                let parsed = trimmed
                    .parse::<f64>()
                    .or_else(|_| trimmed.replace(',', ".").parse::<f64>());
                match parsed {
                    Ok(v) if v >= *min && v <= *max => Ok(()),
                    _ => Err(format!(
                        "Geçersiz sayı: değer {} ile {} arasında olmalıdır",
                        min, max
                    )),
                }
            }
        }
    }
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
        match agg {
            PivotAgg::Sum => self.sum,
            PivotAgg::Count => self.count as f64,
            PivotAgg::Average => {
                if self.count == 0 {
                    0.0
                } else {
                    self.sum / self.count as f64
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
        }
    }
}

/// Ham veri sayfasından milisaniyede biçimlendirilmiş yeni bir Özet Tablo (Pivot Table) sayfası oluşturur!
pub fn create_pivot_sheet(wb: &mut Workbook, spec: &PivotSpec) -> Result<usize, String> {
    if spec.source_sheet >= wb.sheets.len() {
        return Err("Kaynak sayfa bulunamadı".to_string());
    }
    let src = &wb.sheets[spec.source_sheet];
    if spec.row_col >= src.col_count() || spec.val_col >= src.col_count() {
        return Err("Seçilen sütun sayfa sınırları dışında".to_string());
    }
    let start_row = if spec.has_header && src.row_count > 1 {
        1
    } else {
        0
    };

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

    // Filtre aktifse yalnızca görünür veri satırlarını özetle (MS Excel uyumlu!)
    let vis_count = src.filter.visible_row_count(src.row_count);
    for vr in 0..vis_count {
        let Some(pr) = src.filter.physical_row(vr) else {
            continue;
        };
        if pr < start_row {
            continue;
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
        cells.entry((rk.clone(), ck.clone())).or_default().push(num);
        row_totals.entry(rk).or_default().push(num);
        col_totals.entry(ck).or_default().push(num);
        grand_total.push(num);
    }

    let mut base_name = format!("Özet_{}", src.name);
    if base_name.chars().count() > 28 {
        base_name = base_name.chars().take(28).collect();
    }
    let mut final_name = base_name.clone();
    let mut suffix = 2usize;
    while wb.sheets.iter().any(|s| s.name == final_name) {
        final_name = format!("{}_{}", base_name, suffix);
        suffix += 1;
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

    let new_idx = wb.sheets.len();
    wb.sheets.push(Sheet::new(final_name));
    let has_col_group = spec.col_col.is_some();
    let col_list: Vec<String> = col_keys.into_iter().collect();
    let row_list: Vec<String> = row_keys.into_iter().collect();

    // Başlık satırı
    wb.sheets[new_idx].set_cell_raw(0, 0, CellValue::Text(row_hdr), &mut wb.string_pool);
    wb.sheets[new_idx].set_style_id(0, 0, hdr_style);
    for (ci, ck) in col_list.iter().enumerate() {
        wb.sheets[new_idx].set_cell_raw(0, ci + 1, CellValue::Text(ck.clone()), &mut wb.string_pool);
        wb.sheets[new_idx].set_style_id(0, ci + 1, hdr_style);
    }
    if has_col_group {
        let tc = col_list.len() + 1;
        wb.sheets[new_idx].set_cell_raw(0, tc, CellValue::Text("Genel Toplam".into()), &mut wb.string_pool);
        wb.sheets[new_idx].set_style_id(0, tc, hdr_style);
    }

    // Veri satırları
    for (ri, rk) in row_list.iter().enumerate() {
        let r = ri + 1;
        wb.sheets[new_idx].set_cell_raw(r, 0, CellValue::Text(rk.clone()), &mut wb.string_pool);
        for (ci, ck) in col_list.iter().enumerate() {
            let v = cells
                .get(&(rk.clone(), ck.clone()))
                .map(|a| a.finish(spec.agg))
                .unwrap_or(0.0);
            wb.sheets[new_idx].set_cell_raw(r, ci + 1, CellValue::Float(v), &mut wb.string_pool);
            wb.sheets[new_idx].set_style_id(r, ci + 1, val_style);
        }
        if has_col_group {
            let tc = col_list.len() + 1;
            let rt = row_totals.get(rk).map(|a| a.finish(spec.agg)).unwrap_or(0.0);
            wb.sheets[new_idx].set_cell_raw(r, tc, CellValue::Float(rt), &mut wb.string_pool);
            wb.sheets[new_idx].set_style_id(r, tc, total_style);
        }
    }

    // Genel Toplam satırı
    let gt_row = row_list.len() + 1;
    wb.sheets[new_idx].set_cell_raw(gt_row, 0, CellValue::Text("Genel Toplam".into()), &mut wb.string_pool);
    wb.sheets[new_idx].set_style_id(gt_row, 0, total_style);
    for (ci, ck) in col_list.iter().enumerate() {
        let ct = col_totals.get(ck).map(|a| a.finish(spec.agg)).unwrap_or(0.0);
        wb.sheets[new_idx].set_cell_raw(gt_row, ci + 1, CellValue::Float(ct), &mut wb.string_pool);
        wb.sheets[new_idx].set_style_id(gt_row, ci + 1, total_style);
    }
    if has_col_group {
        let tc = col_list.len() + 1;
        wb.sheets[new_idx].set_cell_raw(
            gt_row,
            tc,
            CellValue::Float(grand_total.finish(spec.agg)),
            &mut wb.string_pool,
        );
        wb.sheets[new_idx].set_style_id(gt_row, tc, total_style);
    }

    wb.sheets[new_idx].freeze_rows = 1;
    wb.sheets[new_idx].finalize_dimensions();
    let cc = wb.sheets[new_idx].col_count();
    for c in 0..cc {
        wb.sheets[new_idx].auto_fit_col(c, &wb.string_pool, &wb.style_table);
    }
    wb.active_sheet = new_idx;
    wb.dirty = true;
    Ok(new_idx)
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
}

// ======================= AKILLI SERİ DOLDURMA =======================

/// Doldurma tutamacı (Fill Handle) için akıllı seri değeri üretir:
/// - 2+ sayısal kaynak varsa aritmetik farkı sürdürür (`10, 20` -> `30, 40`).
/// - Metin+sayı soneki varsa sayıyı artırır (`SHP-40001` -> `SHP-40002`).
/// - Tek kaynakta değeri tekrarlar.
pub fn infer_fill_value(source_vals: &[CellValue], step_from_start: usize) -> CellValue {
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
            let delta = ns[ns.len() - 1] - ns[ns.len() - 2];
            let extra = (step_from_start - source_vals.len() + 1) as f64;
            let next = ns[ns.len() - 1] + delta * extra;
            if next.fract() == 0.0 && next.abs() < 1e15 {
                return CellValue::Int(next as i64);
            }
            return CellValue::Float(next);
        }
    }

    // 2. Tek eleman metin + sondaki tamsayı (ör. "SHP-40001" -> "SHP-40002")
    if source_vals.len() == 1 {
        if let CellValue::Text(ref s) = source_vals[0] {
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
                    let next = base + step_from_start as u64;
                    let width = num_part.len();
                    return CellValue::Text(format!("{}{:0width$}", prefix, next, width = width));
                }
            }
        }
    }

    source_vals[step_from_start % source_vals.len()].clone()
}
