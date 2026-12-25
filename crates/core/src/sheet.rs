use ahash::{AHashMap, AHashSet};
use rayon::prelude::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering as AtomicOrdering};

static NEXT_WORKBOOK_ID: AtomicU64 = AtomicU64::new(1);

use crate::bitmask::BitMask;
use crate::column::{CellValue, ColumnData, CompactValue, EXCEL_MAX_COLS, EXCEL_MAX_ROWS};
use crate::features::{ChartSpec, CondFormatRule, DataValidation, ScenarioSpec, SlicerSpec};
use crate::filter::{
    extract_unique_values_cascading, ColumnFilterRule, SheetFilter, UniqueColumnValues,
};
use crate::string_pool::StringPool;
use crate::style::{CellStyle, ColorRgb, RleStyleColumn, StyleId, StyleTable};
use crate::undo::{
    BulkStorage, ColMetadataSnapshot, CompactUndoCell, DeletedRowSnapshot, RowMetadataSnapshot,
    UndoAction, UndoStack,
};

pub const DEFAULT_COL_WIDTH: f32 = 96.0;
pub const DEFAULT_ROW_HEIGHT: f32 = 22.0;

#[derive(Clone, Debug, Default)]
pub struct SelectionStats {
    pub count: usize,
    pub numeric_count: usize,
    pub sum: f64,
    pub average: f64,
    pub min: f64,
    pub max: f64,
}

#[derive(Clone, Debug)]
pub struct FindMatch {
    pub row: usize,
    pub col: usize,
}

#[derive(Clone, Debug)]
pub struct WorkbookFindMatch {
    pub sheet_idx: usize,
    pub sheet_name: String,
    pub row: usize,
    pub col: usize,
    pub preview: String,
    pub is_formula: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ColumnSummary {
    pub total_rows: usize,
    pub non_empty: usize,
    pub blanks: usize,
    pub unique_count: usize,
    pub numeric_count: usize,
    pub sum: f64,
    pub avg: f64,
    pub min: f64,
    pub max: f64,
    pub median: f64,
    pub std_dev: f64,
    pub histogram_bins: Vec<usize>,
    pub top_values: Vec<(String, usize)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PaperSize {
    #[default]
    A4,
    A3,
    Letter,
}

impl PaperSize {
    pub fn label(self) -> &'static str {
        match self {
            PaperSize::A4 => "A4",
            PaperSize::A3 => "A3",
            PaperSize::Letter => "Letter",
        }
    }

    pub fn css_name(self) -> &'static str {
        match self {
            PaperSize::A4 => "A4",
            PaperSize::A3 => "A3",
            PaperSize::Letter => "letter",
        }
    }

    /// OOXML `<pageSetup paperSize="...">` kodu (9 = A4, 8 = A3, 1 = Letter).
    pub fn ooxml_code(self) -> u32 {
        match self {
            PaperSize::A4 => 9,
            PaperSize::A3 => 8,
            PaperSize::Letter => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum MarginPreset {
    #[default]
    Normal,
    Narrow,
    Wide,
    Custom,
}

impl MarginPreset {
    pub fn label(self) -> &'static str {
        match self {
            MarginPreset::Normal => "Normal",
            MarginPreset::Narrow => "Dar",
            MarginPreset::Wide => "Geniş",
            MarginPreset::Custom => "Özel",
        }
    }

    pub fn css_mm(self) -> u32 {
        match self {
            MarginPreset::Normal => 18,
            MarginPreset::Narrow => 10,
            MarginPreset::Wide => 25,
            MarginPreset::Custom => 18,
        }
    }

    /// `(üst, alt, sol, sağ)` kenar boşlukları (milimetre).
    pub fn margins_mm(self) -> (u16, u16, u16, u16) {
        match self {
            MarginPreset::Normal => (19, 19, 18, 18),
            MarginPreset::Narrow => (10, 10, 8, 8),
            MarginPreset::Wide => (25, 25, 25, 25),
            MarginPreset::Custom => (19, 19, 18, 18),
        }
    }

    /// OOXML `<pageMargins>` inç değerleri `(left/right, top/bottom)`.
    pub fn ooxml_inches(self) -> (f64, f64) {
        let (t, _b, l, _r) = self.margins_mm();
        (l as f64 / 25.4, t as f64 / 25.4)
    }
}

/// Sayfa Düzeni ve Baskı Ayarları (OOXML `<pageMargins>` / `<pageSetup>` ve HTML/PDF çıktı uyumlu).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageSetup {
    pub landscape: bool,
    pub paper_size: PaperSize,
    pub margin_preset: MarginPreset,
    /// Özel (manuel) kenar boşlukları (milimetre): Üst / Alt / Sol / Sağ.
    pub margin_top_mm: u16,
    pub margin_bottom_mm: u16,
    pub margin_left_mm: u16,
    pub margin_right_mm: u16,
    pub fit_to_width: bool,
    pub print_gridlines: bool,
    /// İsteğe bağlı yazdırma alanı `(r0, c0, r1, c1)` (0-tabanlı fiziksel koordinat).
    pub print_area: Option<(usize, usize, usize, usize)>,
}

impl Default for PageSetup {
    fn default() -> Self {
        Self {
            landscape: false,
            paper_size: PaperSize::A4,
            margin_preset: MarginPreset::Normal,
            margin_top_mm: 19,
            margin_bottom_mm: 19,
            margin_left_mm: 18,
            margin_right_mm: 18,
            fit_to_width: true,
            print_gridlines: true,
            print_area: None,
        }
    }
}

impl PageSetup {
    /// Etkin `(üst, alt, sol, sağ)` kenar boşluklarını milimetre cinsinden döndürür.
    pub fn effective_margins_mm(&self) -> (f32, f32, f32, f32) {
        if self.margin_preset == MarginPreset::Custom {
            (
                self.margin_top_mm.min(80) as f32,
                self.margin_bottom_mm.min(80) as f32,
                self.margin_left_mm.min(80) as f32,
                self.margin_right_mm.min(80) as f32,
            )
        } else {
            let (t, b, l, r) = self.margin_preset.margins_mm();
            (t as f32, b as f32, l as f32, r as f32)
        }
    }

    /// Hazır kenar boşluğu şablonunu uygular ve manuel alanları senkronize eder.
    pub fn apply_margin_preset(&mut self, preset: MarginPreset) {
        self.margin_preset = preset;
        if preset != MarginPreset::Custom {
            let (t, b, l, r) = preset.margins_mm();
            self.margin_top_mm = t;
            self.margin_bottom_mm = b;
            self.margin_left_mm = l;
            self.margin_right_mm = r;
        }
    }

    /// Manuel kenar boşluklarını milimetre cinsinden ayarlar ve şablonu `Custom` yapar.
    pub fn set_custom_margins_mm(&mut self, top: u16, bottom: u16, left: u16, right: u16) {
        self.margin_preset = MarginPreset::Custom;
        self.margin_top_mm = top.min(80);
        self.margin_bottom_mm = bottom.min(80);
        self.margin_left_mm = left.min(80);
        self.margin_right_mm = right.min(80);
    }

    /// OOXML `<pageMargins>` için `(left, right, top, bottom)` inç değerlerini döndürür.
    pub fn ooxml_margins_inches(&self) -> (f64, f64, f64, f64) {
        let (t, b, l, r) = self.effective_margins_mm();
        (l as f64 / 25.4, r as f64 / 25.4, t as f64 / 25.4, b as f64 / 25.4)
    }
}

/// Gerçek MS Excel Tablo tanımı (`xl/tables/table{N}.xml` / `<tableParts>`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableSpec {
    pub name: String,
    pub r0: usize,
    pub c0: usize,
    pub r1: usize,
    pub c1: usize,
    pub style_name: String,
    pub has_filter: bool,
}

/// Sayfa içi gömülü görsel (`xl/media/image{N}.png|jpg` + `xl/drawings/drawing{N}.xml`).
#[derive(Clone, Debug)]
pub struct EmbeddedImage {
    pub name: String,
    pub ext: String,
    pub anchor_row: usize,
    pub anchor_col: usize,
    pub width_px: u32,
    pub height_px: u32,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct Sheet {
    pub name: String,
    pub columns: Vec<ColumnData>,
    pub styles: Vec<RleStyleColumn>,
    /// Sparse formula map (`(row, col) -> "=SUM(A1:A10)"`) for Phase 1 preservation & Phase 2 engine.
    pub formulas: AHashMap<(u32, u32), String>,
    pub col_widths: Vec<f32>,
    /// Özel satır yükseklikleri (piksel; yalnızca varsayılan 22px'den farklı satırlar saklanır).
    pub row_heights: AHashMap<u32, f32>,
    /// Kullanıcı tarafından manuel gizlenen satırlar (0-tabanlı fiziksel satır indeksleri).
    pub hidden_rows: AHashSet<u32>,
    /// Kullanıcı tarafından manuel gizlenen sütunlar (0-tabanlı sütun indeksleri).
    pub hidden_cols: AHashSet<usize>,
    pub row_count: usize,
    pub filter: SheetFilter,
    pub freeze_rows: usize,
    pub freeze_cols: usize,
    pub merged_ranges: Vec<(u32, u32, u32, u32)>,
    pub cond_formats: Vec<CondFormatRule>,
    pub validations: Vec<DataValidation>,
    pub comments: AHashMap<(u32, u32), String>,
    /// Hücre köprüleri (`https://...` veya dahili `#Sayfa2!A1`).
    pub hyperlinks: AHashMap<(u32, u32), String>,
    /// Sayfa sekmesi rengi (Tab Color).
    pub tab_color: Option<ColorRgb>,
    /// Sayfa gizli mi (`state="hidden"`).
    pub hidden: bool,
    pub charts: Vec<ChartSpec>,
    /// Sayfa Düzeni & Baskı ayarları (Dikey/Yatay, A4/A3/Letter, Kenar Boşlukları, Yazdırma Alanı).
    pub page_setup: PageSetup,
    /// Ana Hat satır grupları: `(başlangıç_satırı, bitiş_satırı, daraltıldı_mı)`.
    pub row_groups: Vec<(usize, usize, bool)>,
    /// Sayfa Koruması (`Gözden Geçir → Sayfayı Koru` / OOXML `<sheetProtection>`).
    pub protected: bool,
    /// Yalnızca formül hücrelerini kilitle (diğer hücreler düzenlenebilir kalsın).
    pub protect_formulas_only: bool,
    /// İsteğe bağlı sayfa koruma parolası (düz metin veya doğrulama amaçlı).
    pub protect_password: Option<String>,
    /// Gerçek Excel Tabloları (`xl/tables/table*.xml`).
    pub tables: Vec<TableSpec>,
    /// Sayfa içi gömülü görseller (`xl/media/*`).
    pub images: Vec<EmbeddedImage>,
    /// Hücre içi mini grafikler (Sparklines — Çizgi / Sütun / Kazanç-Kayıp).
    pub sparklines: Vec<crate::features::SparklineSpec>,
    /// Dinamik dizi taşma bölgeleri: `anchor (r, c) -> (end_r, end_c)` (kapsayıcı, anchor dahil).
    pub spill_ranges: AHashMap<(u32, u32), (u32, u32)>,
    /// Taşan hücrelerin kaynak formül hücresi: `spilled_cell (r, c) -> anchor (r, c)`.
    pub spill_sources: AHashMap<(u32, u32), (u32, u32)>,
    /// Seçili yazdırma alanı `(r0, c0, r1, c1)` (0-tabanlı fiziksel koordinat).
    pub print_area: Option<(u32, u32, u32, u32)>,
    /// Kullanıcının eklediği manuel yatay sayfa sonu satır indeksleri.
    pub manual_row_breaks: Vec<u32>,
    /// Kullanıcının eklediği manuel dikey sayfa sonu sütun indeksleri.
    pub manual_col_breaks: Vec<u32>,
    /// Etkileşimli Veri Dilimleyicileri (Slicers).
    pub slicers: Vec<SlicerSpec>,
    /// Ne Olur / Senaryo Yöneticisi senaryoları.
    pub scenarios: Vec<ScenarioSpec>,
    /// Şu anda `#SPILL!` ile engellenmiş dinamik dizi formül koordinatları (artımlı recalc'ta tam taramayı önler).
    pub spill_blocked_anchors: AHashSet<(u32, u32)>,
    /// Monotonik veri/değer revizyon sayacı (UI/koşullu biçim/grafik/dilimleyici önbellek geçersizleştirme).
    pub data_revision: u64,
    /// Monotonik filtre/sıralama revizyon sayacı.
    pub filter_revision: u64,
    /// Monotonik yerleşim (genişlik/yükseklik/birleştirme/gizli satır-sütun) revizyon sayacı.
    pub layout_revision: u64,
    /// `delete_col` öncesi sütun meta verilerini `UndoAction::DeleteCol` için geriye dönük uyumlu saklar.
    deleted_col_meta_undo: Vec<(usize, ColMetadataSnapshot)>,
}

impl Sheet {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            columns: Vec::new(),
            styles: Vec::new(),
            formulas: AHashMap::new(),
            col_widths: Vec::new(),
            row_heights: AHashMap::new(),
            hidden_rows: AHashSet::new(),
            hidden_cols: AHashSet::new(),
            row_count: 0,
            filter: SheetFilter::default(),
            freeze_rows: 0,
            freeze_cols: 0,
            merged_ranges: Vec::new(),
            cond_formats: Vec::new(),
            validations: Vec::new(),
            comments: AHashMap::new(),
            hyperlinks: AHashMap::new(),
            tab_color: None,
            hidden: false,
            charts: Vec::new(),
            page_setup: PageSetup::default(),
            row_groups: Vec::new(),
            protected: false,
            protect_formulas_only: false,
            protect_password: None,
            tables: Vec::new(),
            images: Vec::new(),
            sparklines: Vec::new(),
            spill_ranges: AHashMap::new(),
            spill_sources: AHashMap::new(),
            print_area: None,
            manual_row_breaks: Vec::new(),
            manual_col_breaks: Vec::new(),
            slicers: Vec::new(),
            scenarios: Vec::new(),
            spill_blocked_anchors: AHashSet::new(),
            data_revision: 0,
            filter_revision: 0,
            layout_revision: 0,
            deleted_col_meta_undo: Vec::new(),
        }
    }

    #[inline]
    pub fn bump_data_revision(&mut self) {
        self.data_revision = self.data_revision.wrapping_add(1);
    }

    #[inline]
    pub fn bump_filter_revision(&mut self) {
        self.filter_revision = self.filter_revision.wrapping_add(1);
    }

    #[inline]
    pub fn bump_layout_revision(&mut self) {
        self.layout_revision = self.layout_revision.wrapping_add(1);
    }

    /// G06: Görsel satır indeksini kesin fiziksel satır indeksine eşler.
    /// Aktif filtre varken filtre sonucunun altındaki boş satırlar asla gizli fiziksel
    /// satırlara düşmez; her zaman `self.row_count + (visual_row - visible_rows.len())` adresine gider.
    #[inline]
    pub fn visual_to_physical_row(&self, visual_row: usize) -> usize {
        if self.filter.has_active_rules() {
            let vis_len = self.filter.visible_rows.len();
            if visual_row < vis_len {
                self.filter.visible_rows[visual_row] as usize
            } else {
                self.row_count + (visual_row - vis_len)
            }
        } else {
            visual_row
        }
    }

    /// Etkin yazdırma alanını döndürür (`sheet.print_area` öncelikli, yoksa `page_setup.print_area`).
    pub fn effective_print_area(&self) -> Option<(usize, usize, usize, usize)> {
        self.print_area
            .map(|(r0, c0, r1, c1)| (r0 as usize, c0 as usize, r1 as usize, c1 as usize))
            .or(self.page_setup.print_area)
    }

    /// Yazdırma alanını hem `sheet.print_area` hem `page_setup.print_area` üzerinde senkronize ayarlar.
    pub fn set_print_area(&mut self, area: Option<(u32, u32, u32, u32)>) {
        self.print_area = area;
        self.page_setup.print_area =
            area.map(|(r0, c0, r1, c1)| (r0 as usize, c0 as usize, r1 as usize, c1 as usize));
    }

    /// Aktif hücrede manuel yatay/dikey sayfa sonu ekler veya kaldırır.
    /// Dönen değer: `(row_break_added, col_break_added)` (true = eklendi, false = kaldırıldı veya 0'dı).
    pub fn toggle_manual_page_break(&mut self, row: u32, col: u32) -> (Option<bool>, Option<bool>) {
        let row_res = if row > 0 {
            if let Some(pos) = self.manual_row_breaks.iter().position(|&r| r == row) {
                self.manual_row_breaks.remove(pos);
                Some(false)
            } else {
                self.manual_row_breaks.push(row);
                self.manual_row_breaks.sort_unstable();
                self.manual_row_breaks.dedup();
                Some(true)
            }
        } else {
            None
        };
        let col_res = if col > 0 {
            if let Some(pos) = self.manual_col_breaks.iter().position(|&c| c == col) {
                self.manual_col_breaks.remove(pos);
                Some(false)
            } else {
                self.manual_col_breaks.push(col);
                self.manual_col_breaks.sort_unstable();
                self.manual_col_breaks.dedup();
                Some(true)
            }
        } else {
            None
        };
        (row_res, col_res)
    }

    /// Belirtilen hücre bir dinamik dizi taşma bölgesine aitse `(r0, c0, r1, c1)` döndürür.
    pub fn spill_region_for(&self, row: usize, col: usize) -> Option<(usize, usize, usize, usize)> {
        let key = (row as u32, col as u32);
        if let Some(&(er, ec)) = self.spill_ranges.get(&key) {
            return Some((row, col, er as usize, ec as usize));
        }
        if let Some(&anchor) = self.spill_sources.get(&key) {
            if let Some(&(er, ec)) = self.spill_ranges.get(&anchor) {
                return Some((anchor.0 as usize, anchor.1 as usize, er as usize, ec as usize));
            }
        }
        None
    }

    /// Bir taşma formülü (anchor) için yalnızca bu anchor'a ait eski taşmış hücreleri temizler.
    pub fn clear_spill_for_anchor(
        &mut self,
        anchor_r: usize,
        anchor_c: usize,
        pool: &mut StringPool,
    ) {
        let anchor = (anchor_r as u32, anchor_c as u32);
        if let Some((er, ec)) = self.spill_ranges.remove(&anchor) {
            for r in anchor_r..=(er as usize) {
                for c in anchor_c..=(ec as usize) {
                    if r == anchor_r && c == anchor_c {
                        continue;
                    }
                    let k = (r as u32, c as u32);
                    if self.spill_sources.get(&k) == Some(&anchor) {
                        self.spill_sources.remove(&k);
                        if c < self.columns.len() && r < self.row_count {
                            self.columns[c].set_cell(r, CellValue::Empty, pool);
                        }
                    }
                }
            }
        }
    }

    /// Sayfadaki tüm aktif dinamik dizi taşma (spill) hücrelerini temizler.
    /// Yapısal satır/sütun ekleme-silme ve sıralama öncesinde çağrılarak bayat taşmış değerlerin
    /// kaydırılıp sahte `#SPILL!` hatası üretmesini engeller.
    pub fn clear_all_spills(&mut self) {
        self.spill_blocked_anchors.clear();
        if self.spill_ranges.is_empty() && self.spill_sources.is_empty() {
            return;
        }
        let mut dummy_pool = StringPool::new();
        let anchors: Vec<(u32, u32)> = self.spill_ranges.keys().copied().collect();
        for (ar, ac) in anchors {
            self.clear_spill_for_anchor(ar as usize, ac as usize, &mut dummy_pool);
        }
        if !self.spill_sources.is_empty() {
            let leftover: Vec<(u32, u32)> = self.spill_sources.drain().map(|(k, _)| k).collect();
            for (r, c) in leftover {
                let ru = r as usize;
                let cu = c as usize;
                if cu < self.columns.len() && ru < self.row_count {
                    self.columns[cu].set_cell(ru, CellValue::Empty, &mut dummy_pool);
                }
            }
        }
        self.bump_data_revision();
    }

    /// Belirtilen hücrenin aktif sayfa koruması nedeniyle kilitli olup olmadığını döndürür.
    pub fn is_cell_locked(&self, phys_row: usize, col: usize) -> bool {
        if !self.protected {
            return false;
        }
        if self.protect_formulas_only {
            self.formulas.contains_key(&(phys_row as u32, col as u32))
        } else {
            true
        }
    }

    /// Hücre stilinin `CellStyle.locked` alanını da dikkate alarak kilit durumunu döndürür.
    pub fn is_cell_locked_with_styles(
        &self,
        phys_row: usize,
        col: usize,
        styles: &StyleTable,
    ) -> bool {
        if !self.protected {
            return false;
        }
        if self.protect_formulas_only {
            self.formulas.contains_key(&(phys_row as u32, col as u32))
        } else {
            let sid = self.get_style_id(phys_row, col);
            styles.get(sid).locked
        }
    }

    /// Sayfanın tamamen boş (hiç veri, formül, stil, not, grafik, birleştirme vb. olmadan) olup olmadığını kontrol eder.
    pub fn is_completely_blank(&self) -> bool {
        if !self.formulas.is_empty()
            || !self.comments.is_empty()
            || !self.merged_ranges.is_empty()
            || !self.cond_formats.is_empty()
            || !self.validations.is_empty()
            || !self.hyperlinks.is_empty()
            || !self.charts.is_empty()
            || !self.row_heights.is_empty()
            || !self.hidden_rows.is_empty()
            || !self.hidden_cols.is_empty()
            || !self.row_groups.is_empty()
            || !self.tables.is_empty()
            || !self.images.is_empty()
            || self.protected
            || self.tab_color.is_some()
            || self.hidden
            || self.freeze_rows > 0
            || self.freeze_cols > 0
            || self.filter.enabled
            || self.page_setup != PageSetup::default()
            || self.print_area.is_some()
            || !self.manual_row_breaks.is_empty()
            || !self.manual_col_breaks.is_empty()
            || !self.spill_ranges.is_empty()
            || !self.slicers.is_empty()
            || !self.scenarios.is_empty()
        {
            return false;
        }
        for c in &self.columns {
            if !matches!(c, ColumnData::Empty { .. }) {
                for r in 0..self.row_count {
                    if !c.is_cell_empty(r) {
                        return false;
                    }
                }
            }
        }
        for s in &self.styles {
            if !s.is_empty() {
                return false;
            }
        }
        true
    }

    /// Ana Hat (Outline): `r0..=r1` fiziksel satırlarını bir grup olarak ekler.
    pub fn group_rows(&mut self, r0: usize, r1: usize) {
        let (a, b) = (r0.min(r1), r0.max(r1));
        if !self.row_groups.iter().any(|&(ga, gb, _)| ga == a && gb == b) {
            self.row_groups.push((a, b, false));
            self.bump_layout_revision();
        }
    }

    /// Ana Hat (Outline): `r0..=r1` aralığıyla kesişen satır gruplarını çözer ve gizli satırlarını açar.
    pub fn ungroup_rows(&mut self, r0: usize, r1: usize) -> usize {
        let (a, b) = (r0.min(r1), r0.max(r1));
        let before = self.row_groups.len();
        let mut removed_ranges = Vec::new();
        self.row_groups.retain(|&(ga, gb, _)| {
            let overlaps = !(gb < a || ga > b);
            if overlaps {
                removed_ranges.push((ga, gb));
            }
            !overlaps
        });
        for (ga, gb) in removed_ranges {
            for r in ga..=gb {
                self.hidden_rows.remove(&(r as u32));
            }
        }
        let removed = before - self.row_groups.len();
        if removed > 0 {
            self.bump_layout_revision();
        }
        removed
    }

    /// Tüm satır gruplarını daraltır (`collapsed = true`) veya genişletir (`collapsed = false`).
    pub fn set_all_row_groups_collapsed(&mut self, collapsed: bool) -> usize {
        let mut affected = 0usize;
        for (ga, gb, state) in &mut self.row_groups {
            *state = collapsed;
            for r in *ga..=*gb {
                if collapsed {
                    self.hidden_rows.insert(r as u32);
                } else {
                    self.hidden_rows.remove(&(r as u32));
                }
                affected += 1;
            }
        }
        if affected > 0 {
            self.bump_layout_revision();
        }
        affected
    }

    /// Belirtilen hücrenin dahil olduğu birleşik aralığı `(r0, c0, r1, c1)` döndürür.
    pub fn find_merge(&self, row: usize, col: usize) -> Option<(u32, u32, u32, u32)> {
        let r = row as u32;
        let c = col as u32;
        self.merged_ranges
            .iter()
            .copied()
            .find(|&(r0, c0, r1, c1)| r >= r0 && r <= r1 && c >= c0 && c <= c1)
    }

    /// Seçili aralığı birleştirir veya halihazırda birleşikse ayırır; birleştirildiyse `true` döner.
    pub fn toggle_merge(&mut self, r0: usize, c0: usize, r1: usize, c1: usize) -> bool {
        let (ra, rb) = (r0.min(r1) as u32, r0.max(r1) as u32);
        let (ca, cb) = (c0.min(c1) as u32, c0.max(c1) as u32);
        let before = self.merged_ranges.len();
        self.merged_ranges
            .retain(|&(mr0, mc0, mr1, mc1)| mr1 < ra || mr0 > rb || mc1 < ca || mc0 > cb);
        if self.merged_ranges.len() < before {
            self.bump_layout_revision();
            return false; // Var olan birleştirme kaldırıldı
        }
        if ra == rb && ca == cb {
            return false;
        }
        self.merged_ranges.push((ra, ca, rb, cb));
        self.bump_layout_revision();
        true
    }

    /// Birleştirilmiş aralıkları normalize eder, tek hücreli veya çakışan kopyaları temizler.
    pub fn sanitize_merges(&mut self) {
        let mut clean: Vec<(u32, u32, u32, u32)> = Vec::with_capacity(self.merged_ranges.len());
        for &(r0, c0, r1, c1) in &self.merged_ranges {
            let (ra, rb) = (r0.min(r1), r0.max(r1));
            let (ca, cb) = (c0.min(c1), c0.max(c1));
            if ra == rb && ca == cb {
                continue;
            }
            let overlaps = clean
                .iter()
                .any(|&(er0, ec0, er1, ec1)| !(er1 < ra || er0 > rb || ec1 < ca || ec0 > cb));
            if !overlaps {
                clean.push((ra, ca, rb, cb));
            }
        }
        self.merged_ranges = clean;
    }

    /// Hücreye uygulanacak veri doğrulama kuralını bulur.
    pub fn validation_for_cell(&self, row: usize, col: usize) -> Option<&DataValidation> {
        self.validations.iter().find(|v| v.contains(row, col))
    }

    pub fn col_count(&self) -> usize {
        self.columns.len()
    }

    pub fn ensure_dimensions(&mut self, min_rows: usize, min_cols: usize) {
        let clamped_rows = min_rows.min(EXCEL_MAX_ROWS);
        let clamped_cols = min_cols.min(EXCEL_MAX_COLS);
        if clamped_rows > self.row_count {
            self.row_count = clamped_rows;
        }
        while self.columns.len() < clamped_cols {
            self.columns.push(ColumnData::new_empty(self.row_count));
            self.styles.push(RleStyleColumn::new());
            if self.col_widths.len() < self.columns.len() {
                self.col_widths.push(DEFAULT_COL_WIDTH);
            }
        }
    }

    #[inline]
    pub fn col_width(&self, col: usize) -> f32 {
        self.col_widths
            .get(col)
            .copied()
            .unwrap_or(DEFAULT_COL_WIDTH)
    }

    pub fn set_col_width(&mut self, col: usize, width: f32) {
        let clamped = width.clamp(24.0, 600.0);
        if col >= self.col_widths.len() {
            self.col_widths.resize(col + 1, DEFAULT_COL_WIDTH);
        }
        self.col_widths[col] = clamped;
        self.bump_layout_revision();
    }

    /// Belirtilen satırın piksel yüksekliğini döndürür (varsayılan `DEFAULT_ROW_HEIGHT`).
    #[inline]
    pub fn row_height(&self, row: usize) -> f32 {
        self.row_heights
            .get(&(row as u32))
            .copied()
            .unwrap_or(DEFAULT_ROW_HEIGHT)
    }

    pub fn set_row_height(&mut self, row: usize, height: f32) {
        let clamped = height.clamp(14.0, 640.0);
        if (clamped - DEFAULT_ROW_HEIGHT).abs() < 0.5 {
            self.row_heights.remove(&(row as u32));
        } else {
            self.row_heights.insert(row as u32, clamped);
        }
        self.bump_layout_revision();
    }

    pub fn is_col_hidden(&self, col: usize) -> bool {
        self.hidden_cols.contains(&col)
    }

    pub fn is_row_hidden(&self, row: usize) -> bool {
        self.hidden_rows.contains(&(row as u32))
    }

    #[inline]
    pub fn get_style_id(&self, row: usize, col: usize) -> StyleId {
        self.styles.get(col).map(|s| s.get(row)).unwrap_or(0)
    }

    pub fn set_style_id(&mut self, row: usize, col: usize, style_id: StyleId) {
        if row >= EXCEL_MAX_ROWS || col >= EXCEL_MAX_COLS {
            return;
        }
        self.ensure_dimensions(row + 1, col + 1);
        self.styles[col].set(row, style_id);
    }

    pub fn get_cell(&self, row: usize, col: usize, pool: &StringPool) -> CellValue {
        self.columns
            .get(col)
            .map(|c| c.get_owned(row, pool))
            .unwrap_or(CellValue::Empty)
    }

    pub fn format_cell_into(
        &self,
        row: usize,
        col: usize,
        pool: &StringPool,
        style_table: &StyleTable,
        out: &mut String,
    ) {
        out.clear();
        if let Some(col_data) = self.columns.get(col) {
            let sid = self.get_style_id(row, col);
            let style = if sid != 0 {
                Some(style_table.get(sid))
            } else {
                None
            };
            col_data.format_into(row, pool, style, out);
        }
    }

    pub fn set_cell_raw(&mut self, row: usize, col: usize, val: CellValue, pool: &mut StringPool) {
        if row >= EXCEL_MAX_ROWS || col >= EXCEL_MAX_COLS {
            return;
        }
        self.spill_sources.remove(&(row as u32, col as u32));
        self.ensure_dimensions(row + 1, col + 1);
        self.columns[col].set_cell(row, val, pool);
        self.bump_data_revision();
    }

    pub fn set_text_id_raw(&mut self, row: usize, col: usize, text_id: u32) {
        if row >= EXCEL_MAX_ROWS || col >= EXCEL_MAX_COLS {
            return;
        }
        self.ensure_dimensions(row + 1, col + 1);
        self.columns[col].set_text_id(row, text_id);
        self.bump_data_revision();
    }

    /// Synchronizes all columns to `self.row_count` after streaming load.
    pub fn finalize_dimensions(&mut self) {
        for col in &mut self.columns {
            if col.len() < self.row_count {
                col.resize_empty(self.row_count);
            }
        }
        while self.styles.len() < self.columns.len() {
            self.styles.push(RleStyleColumn::new());
        }
        while self.col_widths.len() < self.columns.len() {
            self.col_widths.push(DEFAULT_COL_WIDTH);
        }
    }

    /// Sorts data rows by `col` in parallel, then permutes columns one-by-one for minimal RAM overhead.
    pub fn sort_by_column(
        &mut self,
        col: usize,
        ascending: bool,
        has_header: bool,
        pool: &StringPool,
        style_table: &StyleTable,
    ) {
        if self.row_count <= 1 || col >= self.columns.len() {
            return;
        }
        let start_row = if has_header {
            (self.filter.header_row + 1).min(self.row_count)
        } else {
            0
        };
        if start_row >= self.row_count {
            return;
        }
        self.clear_all_spills();

        let mut perm: Vec<u32> = (0..self.row_count as u32).collect();
        let target_col = &self.columns[col];

        perm[start_row..].par_sort_unstable_by(|&a, &b| {
            target_col.compare_rows(a as usize, b as usize, pool, ascending)
        });

        // Permute columns sequentially to keep peak RAM to 1 column (~8 MB per 1M rows)
        for c in &mut self.columns {
            if c.len() < self.row_count {
                c.resize_empty(self.row_count);
            }
            c.reorder(&perm);
        }
        for s in &mut self.styles {
            s.reorder(&perm);
        }

        self.remap_row_metadata_on_sort(&perm);

        self.filter.sort_state = Some((col, ascending));
        if self.filter.has_active_rules() {
            self.filter
                .recompute(self.row_count, &self.columns, &self.styles, pool, style_table);
        }
        self.bump_data_revision();
        self.bump_filter_revision();
        self.bump_layout_revision();
    }

    /// Satır bazlı tüm meta verilerin anlık görüntüsünü alır (Undo için).
    pub fn snapshot_row_metadata(&self) -> RowMetadataSnapshot {
        RowMetadataSnapshot {
            merged_ranges: self.merged_ranges.clone(),
            comments: self.comments.iter().map(|(&k, v)| (k, v.clone())).collect(),
            hyperlinks: self.hyperlinks.iter().map(|(&k, v)| (k, v.clone())).collect(),
            row_heights: self.row_heights.iter().map(|(&k, &v)| (k, v)).collect(),
            hidden_rows: self.hidden_rows.iter().copied().collect(),
            validations: self.validations.clone(),
            cond_formats: self.cond_formats.clone(),
            print_area: self.print_area,
            page_setup_print_area: self.page_setup.print_area,
            manual_row_breaks: self.manual_row_breaks.clone(),
            tables: self.tables.clone(),
            sparklines: self.sparklines.clone(),
            row_groups: self.row_groups.clone(),
            charts: self.charts.clone(),
            filter_header_row: self.filter.header_row,
        }
    }

    /// Kaydedilmiş satır meta veri anlık görüntüsünü sayfaya geri yükler (Undo için).
    pub fn restore_row_metadata(&mut self, snap: &RowMetadataSnapshot) {
        self.merged_ranges = snap.merged_ranges.clone();
        self.comments = snap.comments.iter().cloned().collect();
        self.hyperlinks = snap.hyperlinks.iter().cloned().collect();
        self.row_heights = snap.row_heights.iter().copied().collect();
        self.hidden_rows = snap.hidden_rows.iter().copied().collect();
        self.validations = snap.validations.clone();
        self.cond_formats = snap.cond_formats.clone();
        self.print_area = snap.print_area;
        self.page_setup.print_area = snap.page_setup_print_area;
        self.manual_row_breaks = snap.manual_row_breaks.clone();
        self.tables = snap.tables.clone();
        self.sparklines = snap.sparklines.clone();
        self.row_groups = snap.row_groups.clone();
        self.charts = snap.charts.clone();
        self.filter.header_row = snap.filter_header_row;
    }

    /// Sütun bazlı ek meta verilerin anlık görüntüsünü alır (tablo, sparkline, baskı alanı, sayfa sonu, grafik).
    pub fn snapshot_col_metadata(&self) -> ColMetadataSnapshot {
        ColMetadataSnapshot {
            tables: self.tables.clone(),
            sparklines: self.sparklines.clone(),
            print_area: self.print_area,
            page_setup_print_area: self.page_setup.print_area,
            manual_col_breaks: self.manual_col_breaks.clone(),
            charts: self.charts.clone(),
            slicers: self.slicers.clone(),
            sort_state: self.filter.sort_state,
        }
    }

    /// Kaydedilmiş sütun meta veri anlık görüntüsünü sayfaya geri yükler.
    pub fn restore_col_metadata(&mut self, snap: &ColMetadataSnapshot) {
        self.tables = snap.tables.clone();
        self.sparklines = snap.sparklines.clone();
        self.print_area = snap.print_area;
        self.page_setup.print_area = snap.page_setup_print_area;
        self.manual_col_breaks = snap.manual_col_breaks.clone();
        self.charts = snap.charts.clone();
        self.slicers = snap.slicers.clone();
        self.filter.sort_state = snap.sort_state;
    }

    /// Sıralama sonrası (`perm[new_r] = old_r`) formüllerin göreceli satır başvurularını yeni
    /// konumlarına göre kaydırır ve tüm satır meta verilerini senkronize eder.
    /// Satır sınırı dışına taşıp `#REF!` üreten nadir formüllerin orijinal metnini döndürür (çoğunlukla boş).
    pub fn remap_row_metadata_on_sort(&mut self, perm: &[u32]) -> Vec<((u32, u32), String)> {
        self.remap_row_metadata_on_sort_with_progress(perm, None, None)
            .unwrap_or_default()
    }

    /// Sıralama sonrası formül kaydırmasını (`> 20.000` formülde `std::thread::scope` ile paralel)
    /// ve satır meta verilerini ilerleme/iptal desteğiyle uygular.
    pub fn remap_row_metadata_on_sort_with_progress(
        &mut self,
        perm: &[u32],
        progress_tenths: Option<&AtomicU32>,
        cancel: Option<&AtomicBool>,
    ) -> Result<Vec<((u32, u32), String)>, &'static str> {
        self.clear_all_spills();
        if self.formulas.is_empty()
            && self.row_heights.is_empty()
            && self.hidden_rows.is_empty()
            && self.comments.is_empty()
            && self.hyperlinks.is_empty()
            && self.merged_ranges.is_empty()
            && self.validations.is_empty()
            && self.cond_formats.is_empty()
            && self.manual_row_breaks.is_empty()
            && self.print_area.is_none()
            && self.page_setup.print_area.is_none()
            && self.tables.is_empty()
            && self.sparklines.is_empty()
            && self.row_groups.is_empty()
        {
            return Ok(Vec::new());
        }
        let mut inv = vec![0u32; self.row_count];
        for (new_r, &old_r) in perm.iter().enumerate() {
            if (old_r as usize) < inv.len() {
                inv[old_r as usize] = new_r as u32;
            }
        }
        let remap_range = |r0: usize, r1: usize| -> (usize, usize) {
            if r0 == r1 {
                if let Some(&nr) = inv.get(r0) {
                    return (nr as usize, nr as usize);
                }
                return (r0, r1);
            }
            if r1 < inv.len() {
                let mut mn = usize::MAX;
                let mut mx = 0usize;
                for r in r0..=r1 {
                    let nr = inv[r] as usize;
                    mn = mn.min(nr);
                    mx = mx.max(nr);
                }
                if mx >= mn && (mx - mn) == (r1 - r0) {
                    return (mn, mx);
                }
            }
            (r0, r1)
        };
        let mut overflow_prev: Vec<((u32, u32), String)> = Vec::new();
        if !self.formulas.is_empty() {
            let f_len = self.formulas.len();
            if f_len > 20_000 {
                // `std::thread::scope` ile harici kütüphane gerektirmeyen paralel formül kaydırma!
                let entries: Vec<((u32, u32), String)> = self.formulas.drain().collect();
                let num_threads = std::thread::available_parallelism()
                    .map(|n| n.get())
                    .unwrap_or(1)
                    .clamp(1, 16);
                let chunk_size = (entries.len() + num_threads - 1) / num_threads;
                let processed_total = AtomicU32::new(0);
                let cancelled_flag = AtomicBool::new(false);
                let inv_ref = &inv;
                let total_f = entries.len().max(1) as u64;

                let chunk_results: Vec<(Vec<((u32, u32), String)>, Vec<((u32, u32), String)>)> =
                    std::thread::scope(|s| {
                        let mut handles = Vec::with_capacity(num_threads);
                        for chunk in entries.chunks(chunk_size) {
                            let proc_ref = &processed_total;
                            let cancel_local = &cancelled_flag;
                            handles.push(s.spawn(move || {
                                let mut out = Vec::with_capacity(chunk.len());
                                let mut ov = Vec::new();
                                for (idx, ((r, c), f)) in chunk.iter().enumerate() {
                                    if (idx & 1023) == 0 {
                                        if cancel
                                            .map(|fl| fl.load(AtomicOrdering::Relaxed))
                                            .unwrap_or(false)
                                        {
                                            cancel_local.store(true, AtomicOrdering::Relaxed);
                                            return (out, ov);
                                        }
                                        if idx > 0 {
                                            let done = proc_ref.fetch_add(1024, AtomicOrdering::Relaxed)
                                                as u64
                                                + 1024;
                                            if let Some(p) = progress_tenths {
                                                let pct = 700 + ((done * 280) / total_f).min(280) as u32;
                                                p.store(pct, AtomicOrdering::Relaxed);
                                            }
                                        }
                                    }
                                    if let Some(&nr) = inv_ref.get(*r as usize) {
                                        let delta = nr as isize - *r as isize;
                                        let shifted = if delta != 0 {
                                            let s_f = shift_formula_relative_rows(f, delta);
                                            if s_f.contains("#REF!") && !f.contains("#REF!") {
                                                ov.push(((*r, *c), f.clone()));
                                            }
                                            s_f
                                        } else {
                                            f.clone()
                                        };
                                        out.push(((nr, *c), shifted));
                                    } else {
                                        out.push(((*r, *c), f.clone()));
                                    }
                                }
                                (out, ov)
                            }));
                        }
                        handles
                            .into_iter()
                            .map(|h| h.join().unwrap_or_default())
                            .collect()
                    });

                if cancelled_flag.load(AtomicOrdering::Relaxed) {
                    // Orijinal formülleri bozmadan geri yükle!
                    self.formulas = entries.into_iter().collect();
                    return Err("Sıralama kullanıcı tarafından iptal edildi");
                }
                self.formulas.reserve(entries.len());
                for (part, ov_part) in chunk_results {
                    for (k, v) in part {
                        self.formulas.insert(k, v);
                    }
                    overflow_prev.extend(ov_part);
                }
            } else {
                let entries: Vec<((u32, u32), String)> = self.formulas.drain().collect();
                let mut new_formulas: AHashMap<(u32, u32), String> =
                    AHashMap::with_capacity(entries.len());
                for (idx, ((r, c), f)) in entries.iter().enumerate() {
                    if (idx & 1023) == 0
                        && cancel
                            .map(|fl| fl.load(AtomicOrdering::Relaxed))
                            .unwrap_or(false)
                    {
                        self.formulas = entries.into_iter().collect();
                        return Err("Sıralama kullanıcı tarafından iptal edildi");
                    }
                    if let Some(&nr) = inv.get(*r as usize) {
                        let delta = nr as isize - *r as isize;
                        let shifted = if delta != 0 {
                            let s_f = shift_formula_relative_rows(f, delta);
                            if s_f.contains("#REF!") && !f.contains("#REF!") {
                                overflow_prev.push(((*r, *c), f.clone()));
                            }
                            s_f
                        } else {
                            f.clone()
                        };
                        new_formulas.insert((nr, *c), shifted);
                    } else {
                        new_formulas.insert((*r, *c), f.clone());
                    }
                }
                self.formulas = new_formulas;
            }
        }
        if !self.row_heights.is_empty() {
            let old = std::mem::take(&mut self.row_heights);
            for (r, h) in old {
                if let Some(&nr) = inv.get(r as usize) {
                    self.row_heights.insert(nr, h);
                } else {
                    self.row_heights.insert(r, h);
                }
            }
        }
        if !self.hidden_rows.is_empty() {
            let old = std::mem::take(&mut self.hidden_rows);
            for r in old {
                if let Some(&nr) = inv.get(r as usize) {
                    self.hidden_rows.insert(nr);
                } else {
                    self.hidden_rows.insert(r);
                }
            }
        }
        if !self.comments.is_empty() {
            let old = std::mem::take(&mut self.comments);
            for ((r, c), txt) in old {
                if let Some(&nr) = inv.get(r as usize) {
                    self.comments.insert((nr, c), txt);
                } else {
                    self.comments.insert((r, c), txt);
                }
            }
        }
        if !self.hyperlinks.is_empty() {
            let old = std::mem::take(&mut self.hyperlinks);
            for ((r, c), url) in old {
                if let Some(&nr) = inv.get(r as usize) {
                    self.hyperlinks.insert((nr, c), url);
                } else {
                    self.hyperlinks.insert((r, c), url);
                }
            }
        }
        if !self.merged_ranges.is_empty() {
            for mr in &mut self.merged_ranges {
                let (nr0, nr1) = remap_range(mr.0 as usize, mr.2 as usize);
                mr.0 = nr0 as u32;
                mr.2 = nr1 as u32;
            }
        }
        for dv in &mut self.validations {
            let (nr0, nr1) = remap_range(dv.r0, dv.r1);
            dv.r0 = nr0;
            dv.r1 = nr1;
        }
        for cf in &mut self.cond_formats {
            let (nr0, nr1) = remap_range(cf.r0, cf.r1);
            cf.r0 = nr0;
            cf.r1 = nr1;
        }
        if !self.manual_row_breaks.is_empty() {
            for rb in &mut self.manual_row_breaks {
                if let Some(&nr) = inv.get(*rb as usize) {
                    *rb = nr;
                }
            }
            self.manual_row_breaks.sort_unstable();
            self.manual_row_breaks.dedup();
        }
        if let Some((r0, c0, r1, c1)) = self.print_area {
            let (nr0, nr1) = remap_range(r0 as usize, r1 as usize);
            self.print_area = Some((nr0 as u32, c0, nr1 as u32, c1));
        }
        if let Some((r0, c0, r1, c1)) = self.page_setup.print_area {
            let (nr0, nr1) = remap_range(r0, r1);
            self.page_setup.print_area = Some((nr0, c0, nr1, c1));
        }
        for tbl in &mut self.tables {
            let (nr0, nr1) = remap_range(tbl.r0, tbl.r1);
            tbl.r0 = nr0;
            tbl.r1 = nr1;
        }
        for sp in &mut self.sparklines {
            if let Some(&nr) = inv.get(sp.target_row) {
                sp.target_row = nr as usize;
            }
            let (nr0, nr1) = remap_range(sp.src_r0, sp.src_r1);
            sp.src_r0 = nr0;
            sp.src_r1 = nr1;
        }
        for grp in &mut self.row_groups {
            let (nr0, nr1) = remap_range(grp.0, grp.1);
            grp.0 = nr0;
            grp.1 = nr1;
        }
        Ok(overflow_prev)
    }

    /// Schwartzian Transform + paralel formül kaydırmalı + iptal/ilerleme destekli çok seviyeli sayfa sıralaması.
    /// İptal edilirse sayfa sütun/stil/formül verileri bozulmadan `Err` döner!
    pub fn sort_sheet_multi_with_progress(
        &mut self,
        pool: &StringPool,
        keys: &[(usize, bool)],
        has_header: bool,
        progress_tenths: &AtomicU32,
        cancel: &AtomicBool,
    ) -> Result<Option<(Vec<u32>, Vec<((u32, u32), String)>)>, &'static str> {
        if keys.is_empty() {
            return Ok(None);
        }
        let start = if has_header && self.row_count > 1 {
            if self.filter.enabled {
                (self.filter.header_row + 1).min(self.row_count)
            } else {
                1
            }
        } else {
            0
        };
        if self.row_count <= start + 1 {
            progress_tenths.store(1000, AtomicOrdering::Relaxed);
            return Ok(None);
        }
        if cancel.load(AtomicOrdering::Relaxed) {
            return Err("Sıralama kullanıcı tarafından iptal edildi");
        }
        progress_tenths.store(50, AtomicOrdering::Relaxed);

        // Schwartzian Transform: Türkçe alfabe sıralama anahtarlarını `O(N)` sürede tek seferde ön-hesapla!
        let has_text_key = keys.iter().any(|&(c, _)| {
            matches!(
                self.columns.get(c),
                Some(ColumnData::Text { .. } | ColumnData::Mixed { .. })
            )
        });
        let text_ranks: Vec<u32> = if has_text_key && !pool.is_empty() {
            let plen = pool.len();
            let mut keyed: Vec<(Vec<u32>, u32)> = Vec::with_capacity(plen);
            for id in 0..plen as u32 {
                if (id & 2047) == 0 {
                    if cancel.load(AtomicOrdering::Relaxed) {
                        return Err("Sıralama kullanıcı tarafından iptal edildi");
                    }
                    let pct = 50 + ((id as u64 * 180) / plen.max(1) as u64) as u32;
                    progress_tenths.store(pct, AtomicOrdering::Relaxed);
                }
                keyed.push((tr_sort_key(pool.get(id)), id));
            }
            if cancel.load(AtomicOrdering::Relaxed) {
                return Err("Sıralama kullanıcı tarafından iptal edildi");
            }
            progress_tenths.store(240, AtomicOrdering::Relaxed);
            keyed.par_sort_unstable_by(|a, b| a.0.cmp(&b.0));
            if cancel.load(AtomicOrdering::Relaxed) {
                return Err("Sıralama kullanıcı tarafından iptal edildi");
            }
            let mut ranks = vec![0u32; plen];
            let mut cur_rank = 0u32;
            for (pos, (k, id)) in keyed.iter().enumerate() {
                if pos > 0 && keyed[pos - 1].0 != *k {
                    cur_rank += 1;
                }
                ranks[*id as usize] = cur_rank;
            }
            progress_tenths.store(340, AtomicOrdering::Relaxed);
            ranks
        } else {
            progress_tenths.store(200, AtomicOrdering::Relaxed);
            Vec::new()
        };

        if cancel.load(AtomicOrdering::Relaxed) {
            return Err("Sıralama kullanıcı tarafından iptal edildi");
        }

        let mut perm: Vec<u32> = (0..self.row_count as u32).collect();
        let data_slice = &mut perm[start..];

        data_slice.par_sort_unstable_by(|&a, &b| {
            let ra = a as usize;
            let rb = b as usize;
            for &(col, asc) in keys {
                let Some(col_data) = self.columns.get(col) else {
                    continue;
                };
                let ea = col_data.is_cell_empty(ra);
                let eb = col_data.is_cell_empty(rb);
                if ea && eb {
                    continue;
                }
                if ea {
                    return std::cmp::Ordering::Greater;
                }
                if eb {
                    return std::cmp::Ordering::Less;
                }
                let ord = match col_data {
                    ColumnData::Int { values, .. } => values[ra].cmp(&values[rb]),
                    ColumnData::Float { values, .. } | ColumnData::Date { values, .. } => {
                        values[ra].total_cmp(&values[rb])
                    }
                    ColumnData::Bool { values, .. } => values.get(ra).cmp(&values.get(rb)),
                    ColumnData::Text { ids, .. } => {
                        let ia = ids[ra];
                        let ib = ids[rb];
                        if ia == ib {
                            std::cmp::Ordering::Equal
                        } else {
                            text_ranks[ia as usize].cmp(&text_ranks[ib as usize])
                        }
                    }
                    ColumnData::Mixed { values } => {
                        match (values[ra], values[rb]) {
                            (CompactValue::Text(ia), CompactValue::Text(ib)) if !text_ranks.is_empty() => {
                                if ia == ib {
                                    std::cmp::Ordering::Equal
                                } else {
                                    text_ranks[ia as usize].cmp(&text_ranks[ib as usize])
                                }
                            }
                            _ => col_data.compare_rows(ra, rb, pool, true),
                        }
                    }
                    ColumnData::Empty { .. } => std::cmp::Ordering::Equal,
                };
                if ord != std::cmp::Ordering::Equal {
                    return if asc { ord } else { ord.reverse() };
                }
            }
            ra.cmp(&rb)
        });

        // Sütun/stil mutasyonundan ÖNCE iptal kontrolü: iptal edildiyse canlı sayfa %100 dokunulmamış kalır!
        if cancel.load(AtomicOrdering::Relaxed) {
            return Err("Sıralama kullanıcı tarafından iptal edildi");
        }
        progress_tenths.store(600, AtomicOrdering::Relaxed);

        self.clear_all_spills();
        let col_cnt = self.columns.len().max(1);
        for (ci, c) in self.columns.iter_mut().enumerate() {
            if c.len() < self.row_count {
                c.resize_empty(self.row_count);
            }
            c.reorder(&perm);
            let pct = 600 + (((ci + 1) * 70) / col_cnt) as u32;
            progress_tenths.store(pct.min(670), AtomicOrdering::Relaxed);
        }
        for s in &mut self.styles {
            s.reorder(&perm);
        }
        progress_tenths.store(700, AtomicOrdering::Relaxed);

        let overflow_prev = match self.remap_row_metadata_on_sort_with_progress(
            &perm,
            Some(progress_tenths),
            Some(cancel),
        ) {
            Ok(ov) => ov,
            Err(e) => {
                // İptal edildiyse sütun ve stil permütasyonunu tersine çevirerek sayfayı %100 koru!
                let mut inv = vec![0u32; perm.len()];
                for (new_r, &old_r) in perm.iter().enumerate() {
                    if (old_r as usize) < inv.len() {
                        inv[old_r as usize] = new_r as u32;
                    }
                }
                for c in &mut self.columns {
                    c.reorder(&inv);
                }
                for s in &mut self.styles {
                    s.reorder(&inv);
                }
                return Err(e);
            }
        };
        self.filter.sort_state = Some(keys[0]);
        progress_tenths.store(1000, AtomicOrdering::Relaxed);
        Ok(Some((perm, overflow_prev)))
    }

    /// Core in-place deletion by `keep` mask (`keep.get(r) == false` rows are deleted).
    /// Returns number of deleted rows.
    pub fn compact_by_keep_mask(&mut self, keep: &BitMask) -> usize {
        self.clear_all_spills();
        let old_count = self.row_count;
        let new_count = keep.count_ones();
        let deleted = old_count.saturating_sub(new_count);
        if deleted == 0 {
            return 0;
        }

        // Compact columns one-by-one IN PLACE (0 extra heap allocation!)
        for col in &mut self.columns {
            if col.len() < old_count {
                col.resize_empty(old_count);
            }
            col.compact_keep(keep);
        }
        for style_col in &mut self.styles {
            style_col.compact_keep(keep, old_count);
        }

        let has_any_row_meta = !self.formulas.is_empty()
            || !self.merged_ranges.is_empty()
            || !self.comments.is_empty()
            || !self.hyperlinks.is_empty()
            || !self.row_heights.is_empty()
            || !self.hidden_rows.is_empty()
            || !self.validations.is_empty()
            || !self.cond_formats.is_empty()
            || !self.manual_row_breaks.is_empty()
            || self.print_area.is_some()
            || self.page_setup.print_area.is_some()
            || !self.tables.is_empty()
            || !self.sparklines.is_empty()
            || !self.row_groups.is_empty()
            || !self.charts.is_empty();

        if has_any_row_meta {
            let mut old_to_new = vec![u32::MAX; old_count];
            let mut nr = 0u32;
            for r in 0..old_count {
                if keep.get(r) {
                    old_to_new[r] = nr;
                    nr += 1;
                }
            }
            let map_point = |r: usize| -> Option<usize> {
                if r < old_count {
                    let m = old_to_new[r];
                    if m != u32::MAX { Some(m as usize) } else { None }
                } else {
                    Some(r.saturating_sub(deleted))
                }
            };
            let map_range = |r0: usize, r1: usize| -> Option<(usize, usize)> {
                if r0 > r1 {
                    return None;
                }
                if r0 >= old_count {
                    return Some((r0.saturating_sub(deleted), r1.saturating_sub(deleted)));
                }
                let upper = r1.min(old_count - 1);
                let mut first_kept: Option<usize> = None;
                let mut last_kept: Option<usize> = None;
                for r in r0..=upper {
                    let m = old_to_new[r];
                    if m != u32::MAX {
                        let mu = m as usize;
                        if first_kept.is_none() {
                            first_kept = Some(mu);
                        }
                        last_kept = Some(mu);
                    }
                }
                if r1 >= old_count {
                    let nr1 = r1.saturating_sub(deleted);
                    let nr0 = first_kept.unwrap_or(new_count);
                    if nr0 <= nr1 {
                        Some((nr0, nr1))
                    } else {
                        None
                    }
                } else {
                    match (first_kept, last_kept) {
                        (Some(a), Some(b)) if a <= b => Some((a, b)),
                        _ => None,
                    }
                }
            };

            if !self.formulas.is_empty() {
                let old_formulas = std::mem::take(&mut self.formulas);
                for ((r, c), f) in old_formulas {
                    if let Some(mapped) = map_point(r as usize) {
                        self.formulas.insert((mapped as u32, c), f);
                    }
                }
            }
            if !self.comments.is_empty() {
                let old = std::mem::take(&mut self.comments);
                for ((r, c), txt) in old {
                    if let Some(mapped) = map_point(r as usize) {
                        self.comments.insert((mapped as u32, c), txt);
                    }
                }
            }
            if !self.hyperlinks.is_empty() {
                let old = std::mem::take(&mut self.hyperlinks);
                for ((r, c), url) in old {
                    if let Some(mapped) = map_point(r as usize) {
                        self.hyperlinks.insert((mapped as u32, c), url);
                    }
                }
            }
            if !self.row_heights.is_empty() {
                let old = std::mem::take(&mut self.row_heights);
                for (r, h) in old {
                    if let Some(mapped) = map_point(r as usize) {
                        self.row_heights.insert(mapped as u32, h);
                    }
                }
            }
            if !self.hidden_rows.is_empty() {
                let old = std::mem::take(&mut self.hidden_rows);
                for r in old {
                    if let Some(mapped) = map_point(r as usize) {
                        self.hidden_rows.insert(mapped as u32);
                    }
                }
            }
            if !self.merged_ranges.is_empty() {
                self.merged_ranges.retain_mut(|mr| {
                    if let Some((nr0, nr1)) = map_range(mr.0 as usize, mr.2 as usize) {
                        mr.0 = nr0 as u32;
                        mr.2 = nr1 as u32;
                        mr.0 < mr.2 || mr.1 < mr.3
                    } else {
                        false
                    }
                });
            }
            if !self.validations.is_empty() {
                self.validations.retain_mut(|dv| {
                    if let Some((nr0, nr1)) = map_range(dv.r0, dv.r1) {
                        dv.r0 = nr0;
                        dv.r1 = nr1;
                        true
                    } else {
                        false
                    }
                });
            }
            if !self.cond_formats.is_empty() {
                self.cond_formats.retain_mut(|cf| {
                    if let Some((nr0, nr1)) = map_range(cf.r0, cf.r1) {
                        cf.r0 = nr0;
                        cf.r1 = nr1;
                        true
                    } else {
                        false
                    }
                });
            }
            if !self.manual_row_breaks.is_empty() {
                let mut next = Vec::with_capacity(self.manual_row_breaks.len());
                for &rb in &self.manual_row_breaks {
                    if let Some(mapped) = map_point(rb as usize) {
                        next.push(mapped as u32);
                    }
                }
                next.sort_unstable();
                next.dedup();
                self.manual_row_breaks = next;
            }
            if let Some((r0, c0, r1, c1)) = self.print_area {
                self.print_area = map_range(r0 as usize, r1 as usize)
                    .map(|(nr0, nr1)| (nr0 as u32, c0, nr1 as u32, c1));
            }
            if let Some((r0, c0, r1, c1)) = self.page_setup.print_area {
                self.page_setup.print_area =
                    map_range(r0, r1).map(|(nr0, nr1)| (nr0, c0, nr1, c1));
            }
            if !self.tables.is_empty() {
                self.tables.retain_mut(|tbl| {
                    if let Some((nr0, nr1)) = map_range(tbl.r0, tbl.r1) {
                        tbl.r0 = nr0;
                        tbl.r1 = nr1;
                        true
                    } else {
                        false
                    }
                });
            }
            if !self.sparklines.is_empty() {
                self.sparklines.retain_mut(|sp| {
                    let Some(new_tr) = map_point(sp.target_row) else {
                        return false;
                    };
                    let Some((nr0, nr1)) = map_range(sp.src_r0, sp.src_r1) else {
                        return false;
                    };
                    sp.target_row = new_tr;
                    sp.src_r0 = nr0;
                    sp.src_r1 = nr1;
                    true
                });
            }
            if !self.row_groups.is_empty() {
                self.row_groups.retain_mut(|grp| {
                    if let Some((nr0, nr1)) = map_range(grp.0, grp.1) {
                        grp.0 = nr0;
                        grp.1 = nr1;
                        true
                    } else {
                        false
                    }
                });
            }
            if !self.charts.is_empty() {
                self.charts.retain_mut(|ch| {
                    if let Some((nr0, nr1)) = map_range(ch.r0, ch.r1) {
                        ch.r0 = nr0;
                        ch.r1 = nr1;
                        true
                    } else {
                        false
                    }
                });
            }
        }

        if self.filter.header_row > 0 {
            let limit = self.filter.header_row.min(old_count);
            let mut deleted_above = 0usize;
            for r in 0..limit {
                if !keep.get(r) {
                    deleted_above += 1;
                }
            }
            self.filter.header_row = self
                .filter
                .header_row
                .saturating_sub(deleted_above)
                .min(new_count.saturating_sub(1));
        }

        self.row_count = new_count;
        self.shrink_excess_capacity();
        self.bump_data_revision();
        self.bump_filter_revision();
        self.bump_layout_revision();
        deleted
    }

    /// Toplu satır silme sonrası tüm yardımcı tamponların (stil, formül, filtre listesi)
    /// kullanılmayan kapasitesini işletim sistemine geri iade eder.
    pub fn shrink_excess_capacity(&mut self) {
        for s in &mut self.styles {
            s.shrink_to_fit();
        }
        if self.formulas.capacity() > self.formulas.len() * 2 + 128 {
            self.formulas.shrink_to_fit();
        }
        if self.filter.visible_rows.capacity() > self.filter.visible_rows.len() + 4096 {
            self.filter.visible_rows.shrink_to_fit();
        }
    }

    pub fn insert_empty_row(&mut self, at_row: usize) {
        self.insert_empty_rows_bulk(at_row, 1);
    }

    /// `at_row` konumuna `count` adet boş satırı tek geçişli `resize + copy_within` ve tek HashMap kaydırmasıyla ekler.
    pub fn insert_empty_rows_bulk(&mut self, at_row: usize, count: usize) {
        if count == 0 || self.row_count >= EXCEL_MAX_ROWS || at_row >= EXCEL_MAX_ROWS {
            return;
        }
        let count = count.min(EXCEL_MAX_ROWS - self.row_count);
        if count == 0 {
            return;
        }
        self.clear_all_spills();
        let pos = at_row.min(self.row_count);
        let delta_u32 = count as u32;
        for col in &mut self.columns {
            col.insert_empty_rows(pos, count);
        }
        for s in &mut self.styles {
            s.insert_rows(pos, count);
        }
        if !self.formulas.is_empty() {
            let old = std::mem::take(&mut self.formulas);
            for ((r, c), f) in old {
                let nr = if (r as usize) >= pos { r + delta_u32 } else { r };
                self.formulas.insert((nr, c), f);
            }
        }
        if !self.comments.is_empty() {
            let old = std::mem::take(&mut self.comments);
            for ((r, c), txt) in old {
                let nr = if (r as usize) >= pos { r + delta_u32 } else { r };
                self.comments.insert((nr, c), txt);
            }
        }
        if !self.hyperlinks.is_empty() {
            let old = std::mem::take(&mut self.hyperlinks);
            for ((r, c), url) in old {
                let nr = if (r as usize) >= pos { r + delta_u32 } else { r };
                self.hyperlinks.insert((nr, c), url);
            }
        }
        if !self.row_heights.is_empty() {
            let old = std::mem::take(&mut self.row_heights);
            for (r, h) in old {
                let nr = if (r as usize) >= pos { r + delta_u32 } else { r };
                self.row_heights.insert(nr, h);
            }
        }
        if !self.hidden_rows.is_empty() {
            let old = std::mem::take(&mut self.hidden_rows);
            for r in old {
                let nr = if (r as usize) >= pos { r + delta_u32 } else { r };
                self.hidden_rows.insert(nr);
            }
        }
        for mr in &mut self.merged_ranges {
            if mr.0 as usize >= pos {
                mr.0 += delta_u32;
            }
            if mr.2 as usize >= pos {
                mr.2 += delta_u32;
            }
        }
        for dv in &mut self.validations {
            if dv.r0 >= pos {
                dv.r0 += count;
            }
            if dv.r1 >= pos {
                dv.r1 += count;
            }
        }
        for cf in &mut self.cond_formats {
            if cf.r0 >= pos {
                cf.r0 += count;
            }
            if cf.r1 >= pos {
                cf.r1 += count;
            }
        }
        for rb in &mut self.manual_row_breaks {
            if *rb as usize >= pos {
                *rb += delta_u32;
            }
        }
        if let Some((ref mut r0, _, ref mut r1, _)) = self.print_area {
            if *r0 as usize >= pos {
                *r0 += delta_u32;
            }
            if *r1 as usize >= pos {
                *r1 += delta_u32;
            }
        }
        if let Some((ref mut r0, _, ref mut r1, _)) = self.page_setup.print_area {
            if *r0 >= pos {
                *r0 += count;
            }
            if *r1 >= pos {
                *r1 += count;
            }
        }
        for tbl in &mut self.tables {
            if tbl.r0 >= pos {
                tbl.r0 += count;
            }
            if tbl.r1 >= pos {
                tbl.r1 += count;
            }
        }
        for sp in &mut self.sparklines {
            if sp.target_row >= pos {
                sp.target_row += count;
            }
            if sp.src_r0 >= pos {
                sp.src_r0 += count;
            }
            if sp.src_r1 >= pos {
                sp.src_r1 += count;
            }
        }
        for grp in &mut self.row_groups {
            if grp.0 >= pos {
                grp.0 += count;
            }
            if grp.1 >= pos {
                grp.1 += count;
            }
        }
        for ch in &mut self.charts {
            if ch.r0 >= pos {
                ch.r0 = (ch.r0 + count).min(EXCEL_MAX_ROWS - 1);
            }
            if ch.r1 >= pos {
                ch.r1 = (ch.r1 + count).min(EXCEL_MAX_ROWS - 1);
            }
        }
        if (self.filter.enabled || self.filter.header_row > 0) && pos <= self.filter.header_row {
            self.filter.header_row = (self.filter.header_row + count).min(EXCEL_MAX_ROWS - 1);
        }
        self.row_count += count;
        self.bump_data_revision();
        self.bump_filter_revision();
        self.bump_layout_revision();
    }

    /// Belirtilen konuma boş sütun ekler (mevcut sütunları ve formül/meta verileri sağa kaydırır).
    pub fn insert_empty_col(&mut self, at_col: usize) {
        if self.columns.len() >= EXCEL_MAX_COLS || at_col >= EXCEL_MAX_COLS {
            return;
        }
        self.clear_all_spills();
        let pos = at_col.min(self.columns.len());
        self.columns.insert(pos, ColumnData::new_empty(self.row_count));
        self.styles.insert(pos, RleStyleColumn::new());
        self.col_widths.insert(pos, DEFAULT_COL_WIDTH);
        if !self.formulas.is_empty() {
            let old = std::mem::take(&mut self.formulas);
            for ((r, c), f) in old {
                let nc = if (c as usize) >= pos { c + 1 } else { c };
                self.formulas.insert((r, nc), f);
            }
        }
        if !self.comments.is_empty() {
            let old = std::mem::take(&mut self.comments);
            for ((r, c), txt) in old {
                let nc = if (c as usize) >= pos { c + 1 } else { c };
                self.comments.insert((r, nc), txt);
            }
        }
        if !self.hyperlinks.is_empty() {
            let old = std::mem::take(&mut self.hyperlinks);
            for ((r, c), url) in old {
                let nc = if (c as usize) >= pos { c + 1 } else { c };
                self.hyperlinks.insert((r, nc), url);
            }
        }
        if !self.hidden_cols.is_empty() {
            let old = std::mem::take(&mut self.hidden_cols);
            for c in old {
                self.hidden_cols.insert(if c >= pos { c + 1 } else { c });
            }
        }
        if !self.filter.rules.is_empty() {
            let old = std::mem::take(&mut self.filter.rules);
            for (c, rule) in old {
                self.filter.rules.insert(if c >= pos { c + 1 } else { c }, rule);
            }
        }
        for dv in &mut self.validations {
            if dv.c0 >= pos {
                dv.c0 += 1;
            }
            if dv.c1 >= pos {
                dv.c1 += 1;
            }
        }
        for cf in &mut self.cond_formats {
            if cf.c0 >= pos {
                cf.c0 += 1;
            }
            if cf.c1 >= pos {
                cf.c1 += 1;
            }
        }
        for mr in &mut self.merged_ranges {
            if mr.1 as usize >= pos {
                mr.1 += 1;
            }
            if mr.3 as usize >= pos {
                mr.3 += 1;
            }
        }
        for cb in &mut self.manual_col_breaks {
            if *cb as usize >= pos {
                *cb += 1;
            }
        }
        if let Some((_, ref mut c0, _, ref mut c1)) = self.print_area {
            if *c0 as usize >= pos {
                *c0 += 1;
            }
            if *c1 as usize >= pos {
                *c1 += 1;
            }
        }
        if let Some((_, ref mut c0, _, ref mut c1)) = self.page_setup.print_area {
            if *c0 >= pos {
                *c0 += 1;
            }
            if *c1 >= pos {
                *c1 += 1;
            }
        }
        for tbl in &mut self.tables {
            if tbl.c0 >= pos {
                tbl.c0 += 1;
            }
            if tbl.c1 >= pos {
                tbl.c1 += 1;
            }
        }
        for sp in &mut self.sparklines {
            if sp.target_col >= pos {
                sp.target_col += 1;
            }
            if sp.src_c0 >= pos {
                sp.src_c0 += 1;
            }
            if sp.src_c1 >= pos {
                sp.src_c1 += 1;
            }
        }
        for ch in &mut self.charts {
            if ch.label_col >= pos {
                ch.label_col += 1;
            }
            if ch.value_col >= pos {
                ch.value_col += 1;
            }
        }
        for sl in &mut self.slicers {
            if sl.col_index >= pos {
                sl.col_index += 1;
            }
        }
        if let Some((ref mut sc, _)) = self.filter.sort_state {
            if *sc >= pos {
                *sc += 1;
            }
        }
        self.bump_data_revision();
        self.bump_filter_revision();
        self.bump_layout_revision();
    }

    /// Belirtilen sütunu siler (en az 1 sütun bırakır; sağındaki formül ve meta verileri sola kaydırır).
    pub fn delete_col(&mut self, col: usize) -> bool {
        self.delete_col_inner(col, true)
    }

    fn delete_col_inner(&mut self, col: usize, record_col_meta_undo: bool) -> bool {
        if self.columns.len() <= 1 || col >= self.columns.len() {
            return false;
        }
        if record_col_meta_undo {
            let snap = self.snapshot_col_metadata();
            if self.deleted_col_meta_undo.len() >= 64 {
                self.deleted_col_meta_undo.remove(0);
            }
            self.deleted_col_meta_undo.push((col, snap));
        }
        self.clear_all_spills();
        self.columns.remove(col);
        if col < self.styles.len() {
            self.styles.remove(col);
        }
        if col < self.col_widths.len() {
            self.col_widths.remove(col);
        }
        if !self.filter.rules.is_empty() {
            let old = std::mem::take(&mut self.filter.rules);
            for (c, rule) in old {
                if c < col {
                    self.filter.rules.insert(c, rule);
                } else if c > col {
                    self.filter.rules.insert(c - 1, rule);
                }
            }
        }
        if let Some((sc, asc)) = self.filter.sort_state {
            if sc == col {
                self.filter.sort_state = None;
            } else if sc > col {
                self.filter.sort_state = Some((sc - 1, asc));
            }
        }
        if !self.formulas.is_empty() {
            let old = std::mem::take(&mut self.formulas);
            for ((r, c), f) in old {
                let cu = c as usize;
                if cu < col {
                    self.formulas.insert((r, c), f);
                } else if cu > col {
                    self.formulas.insert((r, c - 1), f);
                }
            }
        }
        if !self.comments.is_empty() {
            let old = std::mem::take(&mut self.comments);
            for ((r, c), txt) in old {
                let cu = c as usize;
                if cu < col {
                    self.comments.insert((r, c), txt);
                } else if cu > col {
                    self.comments.insert((r, c - 1), txt);
                }
            }
        }
        if !self.hyperlinks.is_empty() {
            let old = std::mem::take(&mut self.hyperlinks);
            for ((r, c), url) in old {
                let cu = c as usize;
                if cu < col {
                    self.hyperlinks.insert((r, c), url);
                } else if cu > col {
                    self.hyperlinks.insert((r, c - 1), url);
                }
            }
        }
        if !self.hidden_cols.is_empty() {
            let old = std::mem::take(&mut self.hidden_cols);
            for c in old {
                if c < col {
                    self.hidden_cols.insert(c);
                } else if c > col {
                    self.hidden_cols.insert(c - 1);
                }
            }
        }
        self.validations.retain_mut(|dv| {
            if dv.c0 == col && dv.c1 == col {
                return false;
            }
            if dv.c0 > col {
                dv.c0 -= 1;
            }
            if dv.c1 >= col {
                dv.c1 = dv.c1.saturating_sub(1);
            }
            dv.c0 <= dv.c1
        });
        self.cond_formats.retain_mut(|cf| {
            if cf.c0 == col && cf.c1 == col {
                return false;
            }
            if cf.c0 > col {
                cf.c0 -= 1;
            }
            if cf.c1 >= col {
                cf.c1 = cf.c1.saturating_sub(1);
            }
            cf.c0 <= cf.c1
        });
        let col_u32 = col as u32;
        self.merged_ranges.retain_mut(|mr| {
            if mr.1 == col_u32 && mr.3 == col_u32 {
                return false;
            }
            if mr.1 > col_u32 {
                mr.1 -= 1;
            }
            if mr.3 >= col_u32 {
                mr.3 = mr.3.saturating_sub(1);
            }
            mr.1 <= mr.3 && (mr.0 != mr.2 || mr.1 != mr.3)
        });
        if !self.manual_col_breaks.is_empty() {
            let mut next = Vec::with_capacity(self.manual_col_breaks.len());
            for &cb in &self.manual_col_breaks {
                let cu = cb as usize;
                if cu < col {
                    next.push(cb);
                } else if cu > col {
                    next.push(cb - 1);
                }
            }
            next.sort_unstable();
            next.dedup();
            self.manual_col_breaks = next;
        }
        if let Some((r0, c0, r1, c1)) = self.print_area {
            if c0 == col_u32 && c1 == col_u32 {
                self.print_area = None;
            } else {
                let nc0 = if c0 > col_u32 { c0 - 1 } else { c0 };
                let nc1 = if c1 >= col_u32 {
                    c1.saturating_sub(1)
                } else {
                    c1
                };
                self.print_area = if nc0 <= nc1 {
                    Some((r0, nc0, r1, nc1))
                } else {
                    None
                };
            }
        }
        if let Some((r0, c0, r1, c1)) = self.page_setup.print_area {
            if c0 == col && c1 == col {
                self.page_setup.print_area = None;
            } else {
                let nc0 = if c0 > col { c0 - 1 } else { c0 };
                let nc1 = if c1 >= col {
                    c1.saturating_sub(1)
                } else {
                    c1
                };
                self.page_setup.print_area = if nc0 <= nc1 {
                    Some((r0, nc0, r1, nc1))
                } else {
                    None
                };
            }
        }
        self.tables.retain_mut(|tbl| {
            if tbl.c0 == col && tbl.c1 == col {
                return false;
            }
            if tbl.c0 > col {
                tbl.c0 -= 1;
            }
            if tbl.c1 >= col {
                tbl.c1 = tbl.c1.saturating_sub(1);
            }
            tbl.c0 <= tbl.c1
        });
        self.sparklines.retain_mut(|sp| {
            if sp.target_col == col {
                return false;
            }
            if sp.target_col > col {
                sp.target_col -= 1;
            }
            if sp.src_c0 == col && sp.src_c1 == col {
                return false;
            }
            if sp.src_c0 > col {
                sp.src_c0 -= 1;
            }
            if sp.src_c1 >= col {
                sp.src_c1 = sp.src_c1.saturating_sub(1);
            }
            sp.src_c0 <= sp.src_c1
        });
        self.charts.retain_mut(|ch| {
            if ch.label_col == col || ch.value_col == col {
                return false;
            }
            if ch.label_col > col {
                ch.label_col -= 1;
            }
            if ch.value_col > col {
                ch.value_col -= 1;
            }
            true
        });
        self.slicers.retain_mut(|sl| {
            if sl.col_index == col {
                return false;
            }
            if sl.col_index > col {
                sl.col_index -= 1;
            }
            true
        });
        self.bump_data_revision();
        self.bump_filter_revision();
        self.bump_layout_revision();
        true
    }

    /// `UndoAction::DeleteCol` sırasında sütun meta verilerini tam geri yükler (anlık görüntü yoksa +1 kaydırır).
    fn restore_or_shift_col_meta_on_undo_delete(&mut self, pos: usize) {
        if let Some((snap_col, _)) = self.deleted_col_meta_undo.last() {
            if *snap_col == pos {
                if let Some((_, snap)) = self.deleted_col_meta_undo.pop() {
                    self.restore_col_metadata(&snap);
                    return;
                }
            }
        }
        for cb in &mut self.manual_col_breaks {
            if *cb as usize >= pos {
                *cb += 1;
            }
        }
        if let Some((_, ref mut c0, _, ref mut c1)) = self.print_area {
            if *c0 as usize >= pos {
                *c0 += 1;
            }
            if *c1 as usize >= pos {
                *c1 += 1;
            }
        }
        if let Some((_, ref mut c0, _, ref mut c1)) = self.page_setup.print_area {
            if *c0 >= pos {
                *c0 += 1;
            }
            if *c1 >= pos {
                *c1 += 1;
            }
        }
        for tbl in &mut self.tables {
            if tbl.c0 >= pos {
                tbl.c0 += 1;
            }
            if tbl.c1 >= pos {
                tbl.c1 += 1;
            }
        }
        for sp in &mut self.sparklines {
            if sp.target_col >= pos {
                sp.target_col += 1;
            }
            if sp.src_c0 >= pos {
                sp.src_c0 += 1;
            }
            if sp.src_c1 >= pos {
                sp.src_c1 += 1;
            }
        }
        for ch in &mut self.charts {
            if ch.label_col >= pos {
                ch.label_col += 1;
            }
            if ch.value_col >= pos {
                ch.value_col += 1;
            }
        }
        for sl in &mut self.slicers {
            if sl.col_index >= pos {
                sl.col_index += 1;
            }
        }
        if let Some((ref mut sc, _)) = self.filter.sort_state {
            if *sc >= pos {
                *sc += 1;
            }
        }
    }

    /// Seçili hücreleri siler ve sağındaki hücreleri sola kaydırır (MS Excel `Hücreleri sola sürükle`).
    pub fn delete_cells_shift_left(
        &mut self,
        r0: usize,
        r1: usize,
        c0: usize,
        c1: usize,
        pool: &mut StringPool,
    ) {
        let col_count = self.col_count();
        if self.row_count == 0 || col_count == 0 || r0 > r1 || c0 > c1 || c0 >= col_count {
            return;
        }
        let end_r = r1.min(self.row_count - 1);
        let end_c = c1.min(col_count - 1);
        let shift = end_c - c0 + 1;

        for r in r0..=end_r {
            for c in c0..col_count {
                let src_c = c + shift;
                if src_c < col_count {
                    let val = self.get_cell(r, src_c, pool);
                    let sid = self.get_style_id(r, src_c);
                    let f = self.formulas.remove(&(r as u32, src_c as u32));
                    self.set_cell_raw(r, c, val, pool);
                    self.set_style_id(r, c, sid);
                    if let Some(formula) = f {
                        self.formulas.insert((r as u32, c as u32), formula);
                    } else {
                        self.formulas.remove(&(r as u32, c as u32));
                    }
                } else {
                    self.set_cell_raw(r, c, CellValue::Empty, pool);
                    self.set_style_id(r, c, 0);
                    self.formulas.remove(&(r as u32, c as u32));
                }
            }
        }
    }

    /// Seçili hücreleri siler ve altındaki hücreleri yukarı kaydırır (MS Excel `Hücreleri yukarı sürükle`).
    pub fn delete_cells_shift_up(
        &mut self,
        r0: usize,
        r1: usize,
        c0: usize,
        c1: usize,
        pool: &mut StringPool,
    ) {
        let col_count = self.col_count();
        if self.row_count == 0 || col_count == 0 || r0 > r1 || c0 > c1 || r0 >= self.row_count {
            return;
        }
        let end_r = r1.min(self.row_count - 1);
        let end_c = c1.min(col_count - 1);
        let shift = end_r - r0 + 1;

        for c in c0..=end_c {
            for r in r0..self.row_count {
                let src_r = r + shift;
                if src_r < self.row_count {
                    let val = self.get_cell(src_r, c, pool);
                    let sid = self.get_style_id(src_r, c);
                    let f = self.formulas.remove(&(src_r as u32, c as u32));
                    self.set_cell_raw(r, c, val, pool);
                    self.set_style_id(r, c, sid);
                    if let Some(formula) = f {
                        self.formulas.insert((r as u32, c as u32), formula);
                    } else {
                        self.formulas.remove(&(r as u32, c as u32));
                    }
                } else {
                    self.set_cell_raw(r, c, CellValue::Empty, pool);
                    self.set_style_id(r, c, 0);
                    self.formulas.remove(&(r as u32, c as u32));
                }
            }
        }
    }

    /// Seçili alana boş hücre ekleyip mevcut hücreleri sağa kaydırır (MS Excel `Hücreleri sağa sürükle`).
    pub fn insert_cells_shift_right(
        &mut self,
        r0: usize,
        r1: usize,
        c0: usize,
        c1: usize,
        pool: &mut StringPool,
    ) {
        if r0 > r1 || c0 > c1 {
            return;
        }
        let shift = c1 - c0 + 1;
        let old_cols = self.col_count();
        let new_cols = old_cols.max(c0) + shift;
        let end_r = r1.min(self.row_count.saturating_sub(1));
        self.ensure_dimensions(end_r + 1, new_cols);

        for r in r0..=end_r {
            for c in (c0..old_cols).rev() {
                let dst_c = c + shift;
                let val = self.get_cell(r, c, pool);
                let sid = self.get_style_id(r, c);
                let f = self.formulas.remove(&(r as u32, c as u32));
                self.set_cell_raw(r, dst_c, val, pool);
                self.set_style_id(r, dst_c, sid);
                if let Some(formula) = f {
                    self.formulas.insert((r as u32, dst_c as u32), formula);
                }
            }
            for c in c0..=(c0 + shift - 1) {
                self.set_cell_raw(r, c, CellValue::Empty, pool);
                self.set_style_id(r, c, 0);
                self.formulas.remove(&(r as u32, c as u32));
            }
        }
    }

    /// Seçili alana boş hücre ekleyip mevcut hücreleri aşağı kaydırır (MS Excel `Hücreleri aşağı sürükle`).
    pub fn insert_cells_shift_down(
        &mut self,
        r0: usize,
        r1: usize,
        c0: usize,
        c1: usize,
        pool: &mut StringPool,
    ) {
        if r0 > r1 || c0 > c1 {
            return;
        }
        let shift = r1 - r0 + 1;
        let old_rows = self.row_count;
        let new_rows = old_rows.max(r0) + shift;
        let end_c = c1.min(self.col_count().saturating_sub(1));
        self.ensure_dimensions(new_rows, end_c + 1);

        for c in c0..=end_c {
            for r in (r0..old_rows).rev() {
                let dst_r = r + shift;
                let val = self.get_cell(r, c, pool);
                let sid = self.get_style_id(r, c);
                let f = self.formulas.remove(&(r as u32, c as u32));
                self.set_cell_raw(dst_r, c, val, pool);
                self.set_style_id(dst_r, c, sid);
                if let Some(formula) = f {
                    self.formulas.insert((dst_r as u32, c as u32), formula);
                }
            }
            for r in r0..=(r0 + shift - 1) {
                self.set_cell_raw(r, c, CellValue::Empty, pool);
                self.set_style_id(r, c, 0);
                self.formulas.remove(&(r as u32, c as u32));
            }
        }
    }

    /// Tek bir metin satırının piksel genişliğini (font boyutu, kalınlık ve Türkçe/geniş gliflere göre) kestirir.
    fn estimate_line_width_px(line: &str, font_size: f32, bold: bool) -> f32 {
        let mut ems = 0.0_f32;
        for ch in line.chars() {
            ems += match ch {
                'W' | 'M' | 'Ğ' | 'Ö' | 'Ü' | 'Ş' | 'Ç' | '₺' | '€' | '@' | '%' => 0.80,
                'w' | 'm' | '#' | '&' => 0.74,
                'I' | 'İ' | 'i' | 'ı' | 'l' | 'j' | 't' | 'f' | 'r' | '.' | ',' | ':' | ';'
                | '\'' | '!' | '|' => 0.36,
                ' ' => 0.34,
                '0'..='9' => 0.58,
                c if c.is_uppercase() => 0.68,
                _ => 0.56,
            };
        }
        let bold_mul = if bold { 1.08 } else { 1.0 };
        ems * font_size * bold_mul
    }

    /// `wrap_text` açıkken tek bir paragrafın `avail_w` piksel genişliğe kaç satırda sığacağını hesaplar.
    fn count_wrapped_lines(part: &str, avail_w: f32, font_size: f32, bold: bool) -> usize {
        if part.is_empty() {
            return 1;
        }
        let max_w = avail_w.max(16.0);
        let full_w = Self::estimate_line_width_px(part, font_size, bold);
        if full_w <= max_w {
            return 1;
        }
        let space_w = Self::estimate_line_width_px(" ", font_size, bold);
        let mut lines = 1usize;
        let mut cur_w = 0.0_f32;
        for word in part.split(' ') {
            let ww = Self::estimate_line_width_px(word, font_size, bold);
            if cur_w == 0.0 {
                if ww <= max_w {
                    cur_w = ww;
                } else {
                    let extra = (ww / max_w).ceil().max(1.0) as usize;
                    lines += extra - 1;
                    cur_w = ww - ((extra - 1) as f32 * max_w);
                }
            } else if cur_w + space_w + ww <= max_w {
                cur_w += space_w + ww;
            } else {
                lines += 1;
                if ww <= max_w {
                    cur_w = ww;
                } else {
                    let extra = (ww / max_w).ceil().max(1.0) as usize;
                    lines += extra - 1;
                    cur_w = ww - ((extra - 1) as f32 * max_w);
                }
            }
        }
        lines.max(1)
    }

    /// Sütun genişliğini çok satırlı metinlerin en uzun satırına, font boyutu/kalınlığına,
    /// sayı biçimine ve yatay birleştirmelere duyarlı olarak otomatik ayarlar (ilk 5.000 satırı tarar).
    pub fn auto_fit_col(&mut self, col: usize, pool: &StringPool, style_table: &StyleTable) {
        if col >= self.columns.len() {
            return;
        }
        let scan_end = self.row_count.min(5_000);
        let mut max_px = 48.0_f32;
        let mut buf = String::with_capacity(64);
        for r in 0..scan_end {
            if self.columns[col].is_cell_empty(r) {
                continue;
            }
            // Yatay olarak birden fazla sütuna birleştirilmiş hücreleri tek sütun genişliğine şişirme!
            if let Some((_, mc0, _, mc1)) = self.find_merge(r, col) {
                if mc1 > mc0 {
                    continue;
                }
            }
            self.format_cell_into(r, col, pool, style_table, &mut buf);
            if buf.is_empty() {
                continue;
            }
            let sid = self.get_style_id(r, col);
            let st = style_table.get(sid);
            let fsize = (st.font_size as f32).max(8.0);
            let mut longest_line_px = 0.0_f32;
            for line in buf.split('\n') {
                let lw = Self::estimate_line_width_px(line, fsize, st.bold);
                if lw > longest_line_px {
                    longest_line_px = lw;
                }
            }
            let est = longest_line_px + 18.0;
            if est > max_px {
                max_px = est;
            }
        }
        self.set_col_width(col, max_px.clamp(36.0, 560.0));
    }

    /// Belirtilen satırın yüksekliğini içerdiği en büyük fonta, satır sonlarına (`\n`),
    /// metin kaydırmaya (`wrap_text`) ve yatay birleştirilmiş sütun toplam genişliğine göre
    /// otomatik ayarlar; tek satırlı hücrelerde standart `22.0px`'e daraltır (tavan `640.0px`).
    pub fn auto_fit_row(
        &mut self,
        row: usize,
        pool: &StringPool,
        style_table: &StyleTable,
    ) -> f32 {
        let mut max_px = DEFAULT_ROW_HEIGHT;
        let mut buf = String::with_capacity(64);
        if row < self.row_count {
            for c in 0..self.columns.len() {
                if self.columns[c].is_cell_empty(row) {
                    continue;
                }
                let (avail_w, other_merge_rows_h) = if let Some((mr0, mc0, mr1, mc1)) =
                    self.find_merge(row, c)
                {
                    if mr0 as usize != row || mc0 as usize != c {
                        continue;
                    }
                    let mut total_w = 0.0_f32;
                    for cc in (mc0 as usize)..=(mc1 as usize) {
                        if !self.is_col_hidden(cc) {
                            total_w += self.col_width(cc);
                        }
                    }
                    let mut other_h = 0.0_f32;
                    if mr1 > mr0 {
                        for rr in ((mr0 as usize) + 1)..=(mr1 as usize) {
                            if !self.is_row_hidden(rr) {
                                other_h += self.row_height(rr);
                            }
                        }
                    }
                    ((total_w - 12.0).max(20.0), other_h)
                } else {
                    ((self.col_width(c) - 12.0).max(20.0), 0.0)
                };

                self.format_cell_into(row, c, pool, style_table, &mut buf);
                if buf.is_empty() {
                    continue;
                }
                let sid = self.get_style_id(row, c);
                let st = style_table.get(sid);
                let fsize = (st.font_size as f32).max(8.0);
                let line_h = fsize * 1.45;
                let mut lines = 0usize;
                for part in buf.split('\n') {
                    if st.wrap_text {
                        lines += Self::count_wrapped_lines(part, avail_w, fsize, st.bold);
                    } else {
                        lines += 1;
                    }
                }
                let needed_total = (lines.max(1) as f32 * line_h) + 6.0;
                let est = (needed_total - other_merge_rows_h).max(DEFAULT_ROW_HEIGHT);
                if est > max_px {
                    max_px = est;
                }
            }
        }
        let final_h = max_px.clamp(DEFAULT_ROW_HEIGHT, 640.0);
        self.set_row_height(row, final_h);
        final_h
    }

    pub fn heap_bytes(&self) -> usize {
        let cols: usize = self.columns.iter().map(|c| c.heap_bytes()).sum();
        let styles: usize = self.styles.iter().map(|s| s.heap_bytes()).sum();
        let filter = self.filter.visible_rows.capacity() * 4 + self.filter.visible_mask.heap_bytes();
        cols + styles + filter
    }
}

/// Top-level Workbook holding all sheets, global `StringPool`, `StyleTable`, and `UndoStack`.
#[derive(Debug)]
pub struct Workbook {
    pub sheets: Vec<Sheet>,
    pub active_sheet: usize,
    pub string_pool: StringPool,
    pub style_table: StyleTable,
    pub file_path: Option<PathBuf>,
    pub dirty: bool,
    /// En son kaydedilen/açılan temiz durumdaki Undo yığını derinliği (`Ctrl+Z` ile temiz duruma dönüldüğünü algılar).
    pub clean_undo_len: Option<usize>,
    pub undo_stack: UndoStack,
    /// Tanımlı Adlar (`Ad Yöneticisi` / `<definedNames>`): büyük harf ad -> formül veya aralık (`Sayfa1!$B$2:$B$100`, `0.20`).
    pub defined_names: std::collections::BTreeMap<String, String>,
    /// Formül AST/DAG önbelleğinin çalışma kitabını O(1) tanıması için benzersiz kimlik.
    pub id: u64,
    /// Formüller veya sayfa yapısı değiştiğinde artan sürüm sayacı (DAG önbellek geçersizleştirme).
    pub formula_version: u64,
}

impl Default for Workbook {
    fn default() -> Self {
        Self::new_empty()
    }
}

impl Workbook {
    pub fn new_empty() -> Self {
        let mut sheet = Sheet::new("Sayfa1");
        sheet.ensure_dimensions(100, 26);
        Self {
            sheets: vec![sheet],
            active_sheet: 0,
            string_pool: StringPool::new(),
            style_table: StyleTable::new(),
            file_path: None,
            dirty: false,
            clean_undo_len: Some(0),
            undo_stack: UndoStack::new(),
            defined_names: std::collections::BTreeMap::new(),
            id: NEXT_WORKBOOK_ID.fetch_add(1, AtomicOrdering::Relaxed),
            formula_version: 0,
        }
    }

    /// Formül veya yapısal değişiklikte DAG önbelleğinin yenilenmesini tetikler.
    #[inline]
    pub fn bump_formula_version(&mut self) {
        self.formula_version = self.formula_version.wrapping_add(1);
    }

    /// Belirtilen sayfa ve hücrenin `CellStyle.locked` + sayfa koruma ayarlarına göre kilitli olup olmadığını döndürür.
    pub fn is_cell_locked(&self, sheet_idx: usize, phys_row: usize, col: usize) -> bool {
        self.sheets
            .get(sheet_idx)
            .map(|sh| sh.is_cell_locked_with_styles(phys_row, col, &self.style_table))
            .unwrap_or(false)
    }

    /// Arka plan Otomatik Kurtarma yazımı için `UndoStack` olmadan hafif bir anlık görüntü kopyası oluşturur.
    pub fn clone_for_snapshot(&self) -> Self {
        Self {
            sheets: self.sheets.clone(),
            active_sheet: self.active_sheet,
            string_pool: self.string_pool.clone(),
            style_table: self.style_table.clone(),
            file_path: self.file_path.clone(),
            dirty: self.dirty,
            clean_undo_len: self.clean_undo_len,
            undo_stack: UndoStack::new(),
            defined_names: self.defined_names.clone(),
            id: self.id,
            formula_version: self.formula_version,
        }
    }

    /// Çalışma kitabını kaydedilmiş/temiz olarak işaretler.
    pub fn mark_clean(&mut self) {
        self.dirty = false;
        self.clean_undo_len = Some(self.undo_stack.current_rev() as usize);
    }

    /// Gerçekten kaydedilmemiş anlamlı bir değişiklik olup olmadığını döndürür.
    /// Hiç düzenlenmemiş veya tümüyle boş `Kitap1` için asla gereksiz "Kaydedilsin mi?" sormaz!
    pub fn has_unsaved_changes(&self) -> bool {
        if !self.dirty {
            return false;
        }
        if self.file_path.is_none()
            && self.sheets.len() == 1
            && self.sheets[0].name == "Sayfa1"
            && self.defined_names.is_empty()
            && self.sheets[0].is_completely_blank()
        {
            return false;
        }
        true
    }

    /// Yeni bir tanımlı ad (`Ad Tanımla`) ekler veya günceller.
    pub fn set_defined_name(&mut self, name: impl Into<String>, refers_to: impl Into<String>) {
        let key = name.into().trim().to_uppercase();
        if !key.is_empty() {
            let val = refers_to.into().trim().trim_start_matches('=').to_string();
            self.defined_names.insert(key, val);
            self.bump_formula_version();
            self.dirty = true;
        }
    }

    pub fn remove_defined_name(&mut self, name: &str) -> bool {
        let removed = self.defined_names.remove(&name.trim().to_uppercase()).is_some();
        if removed {
            self.bump_formula_version();
            self.dirty = true;
        }
        removed
    }

    /// Görünür (gizli olmayan) sayfa sayısını döndürür.
    pub fn visible_sheet_count(&self) -> usize {
        self.sheets.iter().filter(|s| !s.hidden).count()
    }

    /// Gizli sayfaların indekslerini döndürür.
    pub fn hidden_sheet_indices(&self) -> Vec<usize> {
        self.sheets
            .iter()
            .enumerate()
            .filter_map(|(i, s)| if s.hidden { Some(i) } else { None })
            .collect()
    }

    /// Belirtilen sayfayı gizler (en az 1 görünür sayfa kalmalıdır).
    pub fn hide_sheet(&mut self, idx: usize) -> bool {
        if idx >= self.sheets.len() || self.sheets[idx].hidden || self.visible_sheet_count() <= 1 {
            return false;
        }
        self.sheets[idx].hidden = true;
        if self.active_sheet == idx {
            if let Some(first_vis) = self.sheets.iter().position(|s| !s.hidden) {
                self.active_sheet = first_vis;
            }
        }
        self.dirty = true;
        true
    }

    /// Gizli bir sayfayı yeniden görünür yapar ve aktif sayfa olarak seçer.
    pub fn unhide_sheet(&mut self, idx: usize) -> bool {
        if idx >= self.sheets.len() || !self.sheets[idx].hidden {
            return false;
        }
        self.sheets[idx].hidden = false;
        self.active_sheet = idx;
        self.dirty = true;
        true
    }

    /// Belirtilen sayfayı kopyalar ve hemen yanına benzersiz bir isimle ekler.
    pub fn duplicate_sheet(&mut self, idx: usize) -> Option<usize> {
        if idx >= self.sheets.len() {
            return None;
        }
        let mut copy = self.sheets[idx].clone();
        copy.hidden = false;
        let base = copy.name.clone();
        let mut n = 2usize;
        let cand = loop {
            let suffix = format!(" ({})", n);
            let max_base_chars = 31usize.saturating_sub(suffix.chars().count());
            let trunc_base: String = base.chars().take(max_base_chars).collect();
            let trimmed = trunc_base.trim_end();
            let c = if trimmed.is_empty() {
                format!("Sayfa{}", suffix).chars().take(31).collect::<String>()
            } else {
                format!("{}{}", trimmed, suffix)
            };
            let c_low = lower_tr_str(&c);
            if !self.sheets.iter().any(|s| lower_tr_str(&s.name) == c_low) {
                break c;
            }
            n += 1;
        };
        copy.name = cand;

        // Kopyalanan sayfadaki OOXML Excel tablolarına çalışma kitabı genelinde benzersiz adlar ata
        if !copy.tables.is_empty() {
            let mut used_tables: AHashSet<String> = self
                .sheets
                .iter()
                .flat_map(|s| s.tables.iter().map(|t| lower_tr_str(&t.name)))
                .collect();
            for tbl in &mut copy.tables {
                let raw_base = if tbl.name.trim().is_empty() {
                    "Tablo".to_string()
                } else {
                    tbl.name.clone()
                };
                let mut t_suffix = 2usize;
                let unique_name = loop {
                    let cand_name = format!("{}_{}", raw_base, t_suffix);
                    if used_tables.insert(lower_tr_str(&cand_name)) {
                        break cand_name;
                    }
                    t_suffix += 1;
                };
                tbl.name = unique_name;
            }
        }

        let new_idx = idx + 1;
        self.sheets.insert(new_idx, copy);
        self.undo_stack.remap_on_sheet_inserted(new_idx);
        self.active_sheet = new_idx;
        self.bump_formula_version();
        self.dirty = true;
        Some(new_idx)
    }

    /// Sayfayı sola (`delta = -1`) veya sağa (`delta = 1`) taşır.
    pub fn move_sheet(&mut self, idx: usize, delta: isize) -> Option<usize> {
        let target = idx as isize + delta;
        if idx >= self.sheets.len() || target < 0 || target as usize >= self.sheets.len() {
            return None;
        }
        let dest = target as usize;
        let s = self.sheets.remove(idx);
        self.sheets.insert(dest, s);
        self.undo_stack.remap_on_sheet_moved(idx, dest);
        self.active_sheet = dest;
        self.bump_formula_version();
        self.dirty = true;
        Some(dest)
    }

    /// Belirtilen sayfayı siler (en az 1 görünür sayfa kalır).
    pub fn delete_sheet(&mut self, idx: usize) -> bool {
        if self.sheets.len() <= 1 || idx >= self.sheets.len() {
            return false;
        }
        if !self.sheets[idx].hidden && self.visible_sheet_count() <= 1 {
            return false;
        }
        self.sheets.remove(idx);
        self.undo_stack.remap_on_sheet_deleted(idx);
        if self.active_sheet >= self.sheets.len() || self.sheets[self.active_sheet].hidden {
            self.active_sheet = self
                .sheets
                .iter()
                .position(|s| !s.hidden)
                .unwrap_or(self.sheets.len().saturating_sub(1));
        }
        self.bump_formula_version();
        self.dirty = true;
        true
    }

    pub fn active_sheet(&self) -> &Sheet {
        &self.sheets[self.active_sheet.min(self.sheets.len().saturating_sub(1))]
    }

    pub fn active_sheet_mut(&mut self) -> &mut Sheet {
        let idx = self.active_sheet.min(self.sheets.len().saturating_sub(1));
        &mut self.sheets[idx]
    }

    pub fn add_sheet(&mut self, name: Option<String>) -> usize {
        let final_name = name.unwrap_or_else(|| {
            let mut n = self.sheets.len() + 1;
            let mut cand = format!("Sayfa{}", n);
            while self.sheets.iter().any(|s| s.name == cand) {
                n += 1;
                cand = format!("Sayfa{}", n);
            }
            cand
        });
        let mut sheet = Sheet::new(final_name);
        sheet.ensure_dimensions(100, 26);
        self.sheets.push(sheet);
        self.active_sheet = self.sheets.len() - 1;
        self.bump_formula_version();
        self.dirty = true;
        self.active_sheet
    }

    pub fn set_cell_with_undo(
        &mut self,
        sheet_idx: usize,
        row: usize,
        col: usize,
        new_val: CellValue,
    ) {
        let old_val = self.sheets[sheet_idx].get_cell(row, col, &self.string_pool);
        let old_style = self.sheets[sheet_idx].get_style_id(row, col);
        if old_val == new_val {
            return;
        }
        self.sheets[sheet_idx].set_cell_raw(row, col, new_val.clone(), &mut self.string_pool);
        self.undo_stack.push(UndoAction::SetCell {
            sheet_idx,
            row,
            col,
            old_val,
            new_val,
            old_style,
            new_style: old_style,
        });
        self.dirty = true;
        if self.sheets[sheet_idx].filter.has_active_rules() {
            self.recompute_filter(sheet_idx);
        }
    }

    pub fn apply_style_to_range(
        &mut self,
        sheet_idx: usize,
        r0: usize,
        r1: usize,
        c0: usize,
        c1: usize,
        mutate: impl Fn(&mut CellStyle),
    ) {
        let mut dummy = Vec::new();
        self.apply_style_to_range_collecting(sheet_idx, r0, r1, c0, c1, mutate, &mut dummy, false);
    }

    /// Belirtilen aralığa stil uygular ve isteğe bağlı olarak değişen `(satır, sütun, eski_stil, yeni_stil)` kayıtlarını toplar.
    /// RLE koşu tabanlı `set_range` + çağrı içi `AHashMap<StyleId, StyleId>` önbelleğiyle 100K+ satırda O(K) çalışır.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_style_to_range_collecting(
        &mut self,
        sheet_idx: usize,
        r0: usize,
        r1: usize,
        c0: usize,
        c1: usize,
        mutate: impl Fn(&mut CellStyle),
        changes_out: &mut Vec<(usize, usize, StyleId, StyleId)>,
        record_changes: bool,
    ) {
        let sheet = &mut self.sheets[sheet_idx];
        if sheet.row_count == 0 || r0 > r1 || c0 > c1 {
            return;
        }
        let max_r = r1.min(sheet.row_count.saturating_sub(1));
        if r0 > max_r {
            return;
        }
        let max_c = c1.min(EXCEL_MAX_COLS - 1);
        if c0 > max_c {
            return;
        }
        let mut sid_map: AHashMap<StyleId, StyleId> = AHashMap::new();
        let mut segments: Vec<(usize, usize, StyleId)> = Vec::new();
        let mut any_changed = false;

        for c in c0..=max_c {
            segments.clear();
            if let Some(st_col) = sheet.styles.get(c) {
                st_col.collect_segments_in_range(r0, max_r, &mut segments);
            } else {
                segments.push((r0, max_r, 0));
            }
            let mut ensured_col = false;
            for &(sr0, sr1, old_sid) in &segments {
                let new_sid = *sid_map.entry(old_sid).or_insert_with(|| {
                    let mut st = self.style_table.get(old_sid).clone();
                    mutate(&mut st);
                    self.style_table.intern(st)
                });
                if new_sid != old_sid {
                    if !ensured_col {
                        sheet.ensure_dimensions(max_r + 1, c + 1);
                        ensured_col = true;
                    }
                    any_changed = true;
                    sheet.styles[c].set_range(sr0, sr1, new_sid);
                    if record_changes && changes_out.len() < 200_000 {
                        let rem = 200_000 - changes_out.len();
                        let take = (sr1 - sr0 + 1).min(rem);
                        for r in sr0..(sr0 + take) {
                            changes_out.push((r, c, old_sid, new_sid));
                        }
                    }
                }
            }
        }
        if any_changed {
            self.dirty = true;
        }
    }

    pub fn toggle_autofilter(&mut self, sheet_idx: usize) {
        let sheet = &mut self.sheets[sheet_idx];
        if sheet.filter.enabled {
            sheet.filter.enabled = false;
            sheet.filter.clear_all_rules();
        } else {
            sheet.filter.enabled = true;
            sheet.filter.header_row = 0;
        }
        sheet.bump_filter_revision();
    }

    pub fn set_column_filter(&mut self, sheet_idx: usize, col: usize, rule: Option<ColumnFilterRule>) {
        let sheet = &mut self.sheets[sheet_idx];
        sheet.filter.enabled = true;
        match rule {
            Some(r) if r.is_active() => {
                sheet.filter.rules.insert(col, r);
            }
            _ => {
                sheet.filter.rules.remove(&col);
            }
        }
        self.recompute_filter(sheet_idx);
    }

    pub fn clear_all_filters(&mut self, sheet_idx: usize) {
        self.sheets[sheet_idx].filter.clear_all_rules();
        self.sheets[sheet_idx].bump_filter_revision();
    }

    pub fn recompute_filter(&mut self, sheet_idx: usize) {
        let sheet = &mut self.sheets[sheet_idx];
        sheet.filter.recompute(
            sheet.row_count,
            &sheet.columns,
            &sheet.styles,
            &self.string_pool,
            &self.style_table,
        );
        sheet.bump_filter_revision();
    }

    pub fn unique_values_for_column(
        &self,
        sheet_idx: usize,
        col: usize,
        max_items: usize,
    ) -> UniqueColumnValues {
        let sheet = &self.sheets[sheet_idx];
        let start = if sheet.filter.enabled {
            sheet.filter.header_row + 1
        } else {
            1
        };
        extract_unique_values_cascading(
            col,
            &sheet.columns,
            &sheet.styles,
            &sheet.filter.rules,
            start.min(sheet.row_count),
            sheet.row_count,
            &self.string_pool,
            &self.style_table,
            max_items,
        )
    }

    /// Tüm sayfalardaki formüllerin anlık görüntüsünü alır (çapraz sayfa Undo/Redo için).
    pub fn snapshot_all_formulas(&self) -> Vec<(usize, Vec<((u32, u32), String)>)> {
        self.sheets
            .iter()
            .enumerate()
            .filter_map(|(si, sh)| {
                if sh.formulas.is_empty() {
                    None
                } else {
                    Some((si, sh.formulas.iter().map(|(&k, v)| (k, v.clone())).collect()))
                }
            })
            .collect()
    }

    /// `snapshot_all_formulas` ile alınan formül haritalarını tüm sayfalara geri yükler.
    pub fn restore_all_formulas(&mut self, snap: &[(usize, Vec<((u32, u32), String)>)]) {
        for sh in &mut self.sheets {
            sh.formulas.clear();
        }
        for (si, entries) in snap {
            if let Some(sh) = self.sheets.get_mut(*si) {
                sh.formulas = entries.iter().cloned().collect();
            }
        }
    }

    /// Tüm sayfalardaki koşullu biçimlendirme kurallarının anlık görüntüsünü alır (çapraz sayfa Undo/Redo için).
    pub fn snapshot_all_cond_formats(&self) -> Vec<(usize, Vec<CondFormatRule>)> {
        self.sheets
            .iter()
            .enumerate()
            .filter_map(|(si, sh)| {
                if sh.cond_formats.is_empty() {
                    None
                } else {
                    Some((si, sh.cond_formats.clone()))
                }
            })
            .collect()
    }

    /// `snapshot_all_cond_formats` ile alınan kuralları tüm sayfalara geri yükler.
    pub fn restore_all_cond_formats(&mut self, snap: &[(usize, Vec<CondFormatRule>)]) {
        for sh in &mut self.sheets {
            if !sh.cond_formats.is_empty() {
                sh.cond_formats.clear();
                sh.bump_data_revision();
            }
        }
        for (si, rules) in snap {
            if let Some(sh) = self.sheets.get_mut(*si) {
                sh.cond_formats = rules.clone();
                sh.bump_data_revision();
            }
        }
    }

    /// Tüm sayfalardaki köprülerin anlık görüntüsünü alır (`RenameSheet` Undo/Redo için).
    pub fn snapshot_all_hyperlinks(&self) -> Vec<(usize, Vec<((u32, u32), String)>)> {
        self.sheets
            .iter()
            .enumerate()
            .filter_map(|(si, sh)| {
                if sh.hyperlinks.is_empty() {
                    None
                } else {
                    Some((si, sh.hyperlinks.iter().map(|(&k, v)| (k, v.clone())).collect()))
                }
            })
            .collect()
    }

    /// `snapshot_all_hyperlinks` ile alınan köprüleri tüm sayfalara geri yükler.
    pub fn restore_all_hyperlinks(&mut self, snap: &[(usize, Vec<((u32, u32), String)>)]) {
        for sh in &mut self.sheets {
            sh.hyperlinks.clear();
        }
        for (si, entries) in snap {
            if let Some(sh) = self.sheets.get_mut(*si) {
                sh.hyperlinks = entries.iter().cloned().collect();
            }
        }
    }

    pub fn sort_sheet(&mut self, sheet_idx: usize, col: usize, ascending: bool) {
        let has_header =
            self.sheets[sheet_idx].filter.enabled || self.sheets[sheet_idx].row_count > 1;
        self.sort_sheet_multi(sheet_idx, &[(col, ascending)], has_header);
    }

    /// Çok seviyeli paralel sıralama (Schwartzian Transform + `std::thread::scope` paralel formül kaydırma +
    /// bellek-dostu hafif permütasyon Undo).
    pub fn sort_sheet_multi(
        &mut self,
        sheet_idx: usize,
        keys: &[(usize, bool)],
        has_header: bool,
    ) {
        let prog = AtomicU32::new(0);
        let cancel = AtomicBool::new(false);
        let _ = self.sort_sheet_multi_with_progress(sheet_idx, keys, has_header, &prog, &cancel);
    }

    /// İlerleme yüzdesi (`0..=1000` binde bir) ve güvenli iptal bayrağı destekli çok seviyeli sıralama.
    pub fn sort_sheet_multi_with_progress(
        &mut self,
        sheet_idx: usize,
        keys: &[(usize, bool)],
        has_header: bool,
        progress_tenths: &AtomicU32,
        cancel: &AtomicBool,
    ) -> Result<(), &'static str> {
        if keys.is_empty() || sheet_idx >= self.sheets.len() {
            progress_tenths.store(1000, AtomicOrdering::Relaxed);
            return Ok(());
        }
        let old_sort_state = self.sheets[sheet_idx].filter.sort_state;
        let pool = &self.string_pool;
        let Some((perm, overflow_prev_formulas)) = self.sheets[sheet_idx]
            .sort_sheet_multi_with_progress(pool, keys, has_header, progress_tenths, cancel)?
        else {
            return Ok(());
        };
        if self.sheets[sheet_idx].filter.has_active_rules() {
            self.recompute_filter(sheet_idx);
        }
        self.undo_stack.push(UndoAction::SortSheet {
            sheet_idx,
            perm,
            old_sort_state,
            new_sort_state: Some(keys[0]),
            overflow_prev_formulas,
        });
        self.bump_formula_version();
        self.dirty = true;
        Ok(())
    }

    /// **Signature Feature**: Deletes all currently filtered (visible) data rows with near-zero RAM spike.
    /// Header rows (`0..=header_row`) are preserved. Filter rules are cleared afterward so remaining rows show immediately.
    pub fn delete_filtered_visible_rows(&mut self, sheet_idx: usize) -> usize {
        let sheet = &self.sheets[sheet_idx];
        if !sheet.filter.has_active_rules() {
            return 0;
        }
        let header = sheet.filter.header_row;
        let to_delete: Vec<u32> = sheet
            .filter
            .visible_rows
            .iter()
            .copied()
            .filter(|&r| (r as usize) > header)
            .collect();
        let count = self.delete_rows_by_indices(sheet_idx, &to_delete, true);
        self.sheets[sheet_idx].filter.clear_all_rules();
        count
    }

    /// Deletes all **hidden** (non-matching) data rows, keeping ONLY the currently filtered visible rows!
    pub fn delete_filtered_hidden_rows(&mut self, sheet_idx: usize) -> usize {
        let sheet = &self.sheets[sheet_idx];
        if !sheet.filter.has_active_rules() {
            return 0;
        }
        let header = sheet.filter.header_row;
        let mut to_delete = Vec::new();
        for r in (header + 1)..sheet.row_count {
            if !sheet.filter.visible_mask.get(r) {
                to_delete.push(r as u32);
            }
        }
        let count = self.delete_rows_by_indices(sheet_idx, &to_delete, true);
        self.sheets[sheet_idx].filter.clear_all_rules();
        count
    }

    /// Deletes arbitrary physical rows (supports contiguous or discontiguous filtered selections).
    /// When `record_undo` is true, snapshots are LZ4-compressed (and spilled to temp disk if >=25k rows).
    pub fn delete_rows_by_indices(
        &mut self,
        sheet_idx: usize,
        rows_to_delete: &[u32],
        record_undo: bool,
    ) -> usize {
        if rows_to_delete.is_empty() {
            return 0;
        }
        let row_count = self.sheets[sheet_idx].row_count;
        let mut keep = BitMask::new_all_true(row_count);
        let mut deleted_sorted = Vec::with_capacity(rows_to_delete.len());

        for &r in rows_to_delete {
            let idx = r as usize;
            if idx < row_count && keep.get(idx) {
                keep.set(idx, false);
                deleted_sorted.push(r);
            }
        }
        if deleted_sorted.is_empty() {
            return 0;
        }
        deleted_sorted.sort_unstable();
        self.sheets[sheet_idx].clear_all_spills();

        let prev_formulas: Vec<((u32, u32), String)> = if record_undo
            && !self.sheets[sheet_idx].formulas.is_empty()
        {
            self.sheets[sheet_idx]
                .formulas
                .iter()
                .map(|(&k, v)| (k, v.clone()))
                .collect()
        } else {
            Vec::new()
        };
        let prev_all_formulas = if record_undo {
            self.snapshot_all_formulas()
        } else {
            Vec::new()
        };
        let prev_defined_names = if record_undo {
            self.defined_names.clone()
        } else {
            std::collections::BTreeMap::new()
        };
        let prev_all_cond_formats = if record_undo {
            self.snapshot_all_cond_formats()
        } else {
            Vec::new()
        };
        let prev_row_meta = if record_undo {
            self.sheets[sheet_idx].snapshot_row_metadata()
        } else {
            RowMetadataSnapshot::default()
        };

        let pending_undo_storage = if record_undo {
            // Sıfır `String` klonlamalı + akışlı LZ4 disk tamponlu Undo kaydı (500K satırda <4 MB geçici RAM!)
            let sheet = &self.sheets[sheet_idx];
            let col_count = sheet.col_count();
            let snap_iter = deleted_sorted.iter().map(|&r| {
                let row = r as usize;
                let mut cells = Vec::new();
                for c in 0..col_count {
                    let cv = sheet.columns[c].get_compact(row);
                    let undo_cell = CompactUndoCell::from_compact(cv);
                    let sid = sheet.get_style_id(row, c);
                    if undo_cell.is_some() || sid != 0 {
                        cells.push((c as u32, undo_cell, sid));
                    }
                }
                DeletedRowSnapshot {
                    row_index: r,
                    cells,
                }
            });
            BulkStorage::store_streaming(deleted_sorted.len(), snap_iter).ok()
        } else {
            None
        };

        let deleted = self.sheets[sheet_idx].compact_by_keep_mask(&keep);
        if let Some(storage) = pending_undo_storage {
            let after_formulas: Vec<((u32, u32), String)> = if !self.sheets[sheet_idx].formulas.is_empty()
                || !prev_formulas.is_empty()
            {
                self.sheets[sheet_idx]
                    .formulas
                    .iter()
                    .map(|(&k, v)| (k, v.clone()))
                    .collect()
            } else {
                Vec::new()
            };
            let after_all_formulas = self.snapshot_all_formulas();
            let after_defined_names = self.defined_names.clone();
            let after_all_cond_formats = self.snapshot_all_cond_formats();
            self.undo_stack.push(UndoAction::DeleteRows {
                sheet_idx,
                deleted_indices: deleted_sorted,
                storage,
                prev_formulas,
                after_formulas,
                prev_all_formulas,
                after_all_formulas,
                prev_defined_names,
                after_defined_names,
                prev_all_cond_formats,
                after_all_cond_formats,
                prev_row_meta,
            });
        }
        if deleted > 0 {
            self.bump_formula_version();
            self.dirty = true;
            if self.sheets[sheet_idx].filter.has_active_rules() {
                self.recompute_filter(sheet_idx);
            }
        }
        deleted
    }

    /// G18: "Yinelenenleri Kaldır" — tamamen boş satırları asla tekrar saymaz ve silmez.
    /// Dönen değer: `(toplam_dolu_kayıt, kaldırılan_tekrar_sayısı, kalan_dolu_kayıt, silinen_fiziksel_satırlar)`.
    pub fn remove_duplicates_detailed(
        &mut self,
        sheet_idx: usize,
        cols: &[usize],
        has_header: bool,
    ) -> (usize, usize, usize, Vec<u32>) {
        let sheet = &self.sheets[sheet_idx];
        if sheet.row_count == 0 || cols.is_empty() {
            return (0, 0, 0, Vec::new());
        }
        let start = if has_header { 1 } else { 0 };
        if start >= sheet.row_count {
            return (0, 0, 0, Vec::new());
        }
        let col_count = sheet.col_count();
        let mut seen: AHashSet<String> = AHashSet::new();
        let mut dup_rows = Vec::new();
        let mut total_non_empty = 0usize;
        let mut key = String::with_capacity(128);
        let mut cell_buf = String::with_capacity(64);

        for r in start..sheet.row_count {
            let mut row_has_any_data = false;
            for c in 0..col_count {
                if !sheet.columns[c].is_cell_empty(r)
                    || sheet.formulas.contains_key(&(r as u32, c as u32))
                {
                    row_has_any_data = true;
                    break;
                }
            }
            if !row_has_any_data {
                continue;
            }
            total_non_empty += 1;
            key.clear();
            for (i, &c) in cols.iter().enumerate() {
                if i > 0 {
                    key.push('\x1f');
                }
                sheet.format_cell_into(r, c, &self.string_pool, &self.style_table, &mut cell_buf);
                key.push_str(&cell_buf);
            }
            if !seen.insert(key.clone()) {
                dup_rows.push(r as u32);
            }
        }
        let removed = self.delete_rows_by_indices(sheet_idx, &dup_rows, true);
        let kept = total_non_empty.saturating_sub(removed);
        (total_non_empty, removed, kept, dup_rows)
    }

    /// Excel "Yinelenenleri Kaldır" (Remove Duplicates) across specified columns.
    pub fn remove_duplicates(&mut self, sheet_idx: usize, cols: &[usize], has_header: bool) -> usize {
        self.remove_duplicates_detailed(sheet_idx, cols, has_header).1
    }

    /// Excel "Metni Sütunlara Dönüştür": seçili sütunu ayırıcıya göre bölerek sağa yeni sütunlar açar.
    /// Oluşturulan ek sütun sayısını döndürür.
    pub fn split_column_by_delimiter(
        &mut self,
        sheet_idx: usize,
        col: usize,
        delimiter: &str,
        has_header: bool,
    ) -> usize {
        if delimiter.is_empty() || col >= self.sheets[sheet_idx].col_count() {
            return 0;
        }
        let row_count = self.sheets[sheet_idx].row_count;
        let start_row = if has_header { 1 } else { 0 };
        let mut buf = String::with_capacity(128);

        // 1. Maksimum parça sayısını bul
        let mut max_parts = 1usize;
        for r in start_row..row_count {
            if self.sheets[sheet_idx].columns[col].is_cell_empty(r) {
                continue;
            }
            self.sheets[sheet_idx].format_cell_into(
                r,
                col,
                &self.string_pool,
                &self.style_table,
                &mut buf,
            );
            let parts = buf.split(delimiter).count();
            if parts > max_parts {
                max_parts = parts;
            }
        }
        if max_parts <= 1 {
            return 0;
        }
        let extra_cols = (max_parts - 1).min(64);
        let insert_at = col + 1;

        // 2. Sağa `extra_cols` adet yeni boş sütun ekle (`insert_empty_col` ile tüm meta verileri kaydır!)
        for offset in 0..extra_cols {
            self.sheets[sheet_idx].insert_empty_col(insert_at + offset);
        }

        // Başlık varsa yeni sütunlara anlamlı başlık adları yaz
        if has_header && row_count > 0 {
            self.sheets[sheet_idx].format_cell_into(
                0,
                col,
                &self.string_pool,
                &self.style_table,
                &mut buf,
            );
            let base = if buf.is_empty() {
                "Sütun".to_string()
            } else {
                buf.clone()
            };
            for offset in 0..extra_cols {
                let hdr = format!("{}_{}", base, offset + 2);
                self.sheets[sheet_idx].set_cell_raw(
                    0,
                    insert_at + offset,
                    CellValue::Text(hdr),
                    &mut self.string_pool,
                );
            }
        }

        // 3. Satırları ayırıp hedef sütunlara yaz
        let mut parts_buf: Vec<String> = Vec::with_capacity(extra_cols + 1);
        for r in start_row..row_count {
            if self.sheets[sheet_idx].columns[col].is_cell_empty(r) {
                continue;
            }
            self.sheets[sheet_idx].format_cell_into(
                r,
                col,
                &self.string_pool,
                &self.style_table,
                &mut buf,
            );
            parts_buf.clear();
            for p in buf.split(delimiter).take(extra_cols + 1) {
                parts_buf.push(p.trim().to_string());
            }
            if parts_buf.len() > 1 {
                for (i, part) in parts_buf.iter().enumerate() {
                    let val = CellValue::parse_user_input(part);
                    self.sheets[sheet_idx].set_cell_raw(
                        r,
                        col + i,
                        val,
                        &mut self.string_pool,
                    );
                }
            }
        }

        self.dirty = true;
        if self.sheets[sheet_idx].filter.has_active_rules() {
            self.recompute_filter(sheet_idx);
        }
        extra_cols
    }

    /// Tamamen boş satırları yerinde sıkıştırarak siler (Undo destekli) ve silinen fiziksel satır indekslerini döndürür.
    pub fn delete_empty_rows_detailed(&mut self, sheet_idx: usize) -> Vec<u32> {
        let sheet = &self.sheets[sheet_idx];
        let col_count = sheet.col_count();
        let mut empty_rows = Vec::new();
        for r in 0..sheet.row_count {
            let mut all_empty = true;
            for c in 0..col_count {
                if !sheet.columns[c].is_cell_empty(r)
                    || sheet.formulas.contains_key(&(r as u32, c as u32))
                {
                    all_empty = false;
                    break;
                }
            }
            if all_empty {
                empty_rows.push(r as u32);
            }
        }
        let deleted = self.delete_rows_by_indices(sheet_idx, &empty_rows, true);
        if deleted > 0 {
            empty_rows.sort_unstable();
            empty_rows
        } else {
            Vec::new()
        }
    }

    /// Tamamen boş satırları yerinde sıkıştırarak siler (Undo destekli).
    pub fn delete_empty_rows(&mut self, sheet_idx: usize) -> usize {
        self.delete_empty_rows_detailed(sheet_idx).len()
    }

    /// Seçili sütun(lar)daki metinlerin baş/son ve fazla iç boşluklarını temizler (Excel KIRP / TRIM).
    pub fn trim_columns_whitespace(&mut self, sheet_idx: usize, cols: &[usize]) -> usize {
        let row_count = self.sheets[sheet_idx].row_count;
        let mut changed = 0usize;
        let mut buf = String::with_capacity(64);
        let mut changes = Vec::new();

        for &c in cols {
            if c >= self.sheets[sheet_idx].col_count() {
                continue;
            }
            for r in 0..row_count {
                if self.sheets[sheet_idx].columns[c].get_text_id(r).is_none() {
                    continue;
                }
                self.sheets[sheet_idx].format_cell_into(
                    r,
                    c,
                    &self.string_pool,
                    &self.style_table,
                    &mut buf,
                );
                let cleaned: String = buf.split_whitespace().collect::<Vec<_>>().join(" ");
                if cleaned != buf {
                    let old_val = self.sheets[sheet_idx].get_cell(r, c, &self.string_pool);
                    let new_val = if cleaned.is_empty() {
                        CellValue::Empty
                    } else {
                        CellValue::Text(cleaned)
                    };
                    self.sheets[sheet_idx].set_cell_raw(
                        r,
                        c,
                        new_val.clone(),
                        &mut self.string_pool,
                    );
                    if changes.len() < 50_000 {
                        changes.push((r, c, old_val, new_val));
                    }
                    changed += 1;
                }
            }
        }
        if !changes.is_empty() {
            self.undo_stack
                .push(UndoAction::SetCellsBatch { sheet_idx, changes });
            self.dirty = true;
        }
        changed
    }

    /// Seçili sütun için hızlı özet analiz (benzersiz, boş, toplam, ortalama, min, max, ilk 15 değer).
    /// Aktif Otomatik Filtre ve gizli satırları saygıyla dikkate alır; çok büyük sayılarda `NaN`/`Inf` taşması üretmez.
    pub fn column_summary(&self, sheet_idx: usize, col: usize, has_header: bool) -> ColumnSummary {
        let sheet = &self.sheets[sheet_idx];
        let mut out = ColumnSummary {
            min: f64::INFINITY,
            max: f64::NEG_INFINITY,
            ..Default::default()
        };
        if col >= sheet.col_count() || sheet.row_count == 0 {
            out.min = 0.0;
            out.max = 0.0;
            return out;
        }
        let start = if has_header && sheet.row_count > 1 { 1 } else { 0 };
        let col_data = &sheet.columns[col];
        let mut freq: AHashMap<String, usize> = AHashMap::new();
        let mut numeric_samples: Vec<f64> = Vec::new();
        let mut buf = String::with_capacity(64);
        let filter_active = sheet.filter.has_active_rules();
        let header_row = sheet.filter.header_row;

        let mut process_row = |r: usize| {
            if r >= sheet.row_count || sheet.is_row_hidden(r) {
                return;
            }
            out.total_rows += 1;
            if col_data.is_cell_empty(r) {
                out.blanks += 1;
                return;
            }
            out.non_empty += 1;
            if let Some(num) = col_data.get_numeric(r) {
                if num.is_finite() {
                    out.numeric_count += 1;
                    out.sum += num;
                    if num < out.min {
                        out.min = num;
                    }
                    if num > out.max {
                        out.max = num;
                    }
                    if numeric_samples.len() < 500_000 {
                        numeric_samples.push(num);
                    }
                }
            }
            sheet.format_cell_into(r, col, &self.string_pool, &self.style_table, &mut buf);
            if let Some(c) = freq.get_mut(buf.as_str()) {
                *c += 1;
            } else if freq.len() < 100_000 {
                freq.insert(buf.clone(), 1);
            }
        };

        if filter_active {
            for &pr_u32 in &sheet.filter.visible_rows {
                let r = pr_u32 as usize;
                if has_header && r == header_row {
                    continue;
                }
                process_row(r);
            }
        } else {
            for r in start..sheet.row_count {
                process_row(r);
            }
        }

        out.unique_count = freq.len();
        if out.numeric_count > 0 {
            if !numeric_samples.is_empty() {
                numeric_samples.sort_by(|a, b| a.total_cmp(b));
                let n = numeric_samples.len();
                out.median = if n % 2 == 1 {
                    numeric_samples[n / 2]
                } else {
                    // Taşmasız orta nokta: `(a + b) * 0.5` yerine `a * 0.5 + b * 0.5`
                    numeric_samples[n / 2 - 1] * 0.5 + numeric_samples[n / 2] * 0.5
                };
                // Çok büyük f64 değerlerinde (`1e308`) taşmasız ortalama & standart sapma
                let max_abs = out.min.abs().max(out.max.abs());
                if max_abs > 1e150 {
                    let inv = 1.0 / max_abs;
                    let mean_s = numeric_samples.iter().map(|&x| x * inv).sum::<f64>() / n as f64;
                    out.avg = mean_s * max_abs;
                    if n > 1 {
                        let var_s = numeric_samples
                            .iter()
                            .map(|&x| {
                                let d = x * inv - mean_s;
                                d * d
                            })
                            .sum::<f64>()
                            / (n - 1) as f64;
                        let sd = if var_s.is_finite() && var_s >= 0.0 {
                            var_s.sqrt() * max_abs
                        } else {
                            0.0
                        };
                        out.std_dev = if sd.is_finite() { sd } else { 0.0 };
                    }
                } else {
                    let mean = numeric_samples.iter().sum::<f64>() / n as f64;
                    out.avg = if out.sum.is_finite() {
                        out.sum / out.numeric_count as f64
                    } else if mean.is_finite() {
                        mean
                    } else {
                        0.0
                    };
                    if n > 1 {
                        let var = numeric_samples
                            .iter()
                            .map(|x| {
                                let d = x - mean;
                                d * d
                            })
                            .sum::<f64>()
                            / (n - 1) as f64;
                        out.std_dev = if var.is_finite() && var >= 0.0 {
                            var.sqrt()
                        } else {
                            0.0
                        };
                    }
                }
                if !out.avg.is_finite() {
                    out.avg = 0.0;
                }
                if !out.median.is_finite() {
                    out.median = 0.0;
                }
                if !out.std_dev.is_finite() {
                    out.std_dev = 0.0;
                }
                // 10 dilimli dağılım histogramı (sparkline mini grafiği için)
                let bins = 10usize;
                let mut hist = vec![0usize; bins];
                let span = out.max - out.min;
                if span > 1e-12 && span.is_finite() {
                    for &v in &numeric_samples {
                        let frac = ((v - out.min) / span).clamp(0.0, 1.0);
                        let idx = ((frac * bins as f64).floor() as usize).min(bins - 1);
                        hist[idx] += 1;
                    }
                } else if !span.is_finite() && max_abs > 0.0 {
                    let inv = 1.0 / max_abs;
                    let min_s = out.min * inv;
                    let span_s = out.max * inv - min_s;
                    if span_s > 1e-12 && span_s.is_finite() {
                        for &v in &numeric_samples {
                            let frac = ((v * inv - min_s) / span_s).clamp(0.0, 1.0);
                            let idx = ((frac * bins as f64).floor() as usize).min(bins - 1);
                            hist[idx] += 1;
                        }
                    } else {
                        hist[bins / 2] = numeric_samples.len();
                    }
                } else {
                    hist[bins / 2] = numeric_samples.len();
                }
                out.histogram_bins = hist;
            } else {
                out.avg = if out.sum.is_finite() {
                    out.sum / out.numeric_count as f64
                } else {
                    0.0
                };
            }
        } else {
            out.min = 0.0;
            out.max = 0.0;
        }
        let mut top: Vec<(String, usize)> = freq.into_iter().collect();
        top.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        top.truncate(15);
        out.top_values = top;
        out
    }

    pub fn undo(&mut self) -> bool {
        let Some(mut action) = self.undo_stack.pop_undo() else {
            return false;
        };
        match &mut action {
            UndoAction::SetCell {
                sheet_idx,
                row,
                col,
                old_val,
                old_style,
                ..
            } => {
                let s = *sheet_idx;
                let r = *row;
                let c = *col;
                self.sheets[s].set_cell_raw(r, c, old_val.clone(), &mut self.string_pool);
                self.sheets[s].set_style_id(r, c, *old_style);
                if self.sheets[s].filter.has_active_rules() {
                    self.recompute_filter(s);
                }
            }
            UndoAction::SetCellsBatch { sheet_idx, changes } => {
                let s = *sheet_idx;
                for (r, c, old_val, _) in changes.iter() {
                    self.sheets[s].set_cell_raw(*r, *c, old_val.clone(), &mut self.string_pool);
                }
                if self.sheets[s].filter.has_active_rules() {
                    self.recompute_filter(s);
                }
            }
            UndoAction::SetStylesBatch { sheet_idx, changes } => {
                let s = *sheet_idx;
                for &(r, c, old_sid, _) in changes.iter().rev() {
                    self.sheets[s].set_style_id(r, c, old_sid);
                }
            }
            UndoAction::SetCellsFullBatch { sheet_idx, changes } => {
                let s = *sheet_idx;
                for (r, c, old_val, _, old_sid, _, old_f, _) in changes.iter().rev() {
                    self.sheets[s].set_cell_raw(*r, *c, old_val.clone(), &mut self.string_pool);
                    self.sheets[s].set_style_id(*r, *c, *old_sid);
                    if let Some(f) = old_f {
                        self.sheets[s].formulas.insert((*r as u32, *c as u32), f.clone());
                    } else {
                        self.sheets[s].formulas.remove(&(*r as u32, *c as u32));
                    }
                }
                if self.sheets[s].filter.has_active_rules() {
                    self.recompute_filter(s);
                }
            }
            UndoAction::SetRowHeights { sheet_idx, changes } => {
                let s = *sheet_idx;
                for &(pr, old_h, _) in changes.iter().rev() {
                    self.sheets[s].set_row_height(pr, old_h);
                }
            }
            UndoAction::SetColWidths { sheet_idx, changes } => {
                let s = *sheet_idx;
                for &(col, old_w, _) in changes.iter().rev() {
                    self.sheets[s].set_col_width(col, old_w);
                }
            }
            UndoAction::SetMergedRanges {
                sheet_idx,
                old_ranges,
                ..
            } => {
                self.sheets[*sheet_idx].merged_ranges = old_ranges.clone();
            }
            UndoAction::DeleteRows {
                sheet_idx,
                storage,
                prev_formulas,
                prev_all_formulas,
                prev_defined_names,
                prev_all_cond_formats,
                after_all_cond_formats,
                prev_row_meta,
                ..
            } => {
                let s = *sheet_idx;
                if let Ok(rows) = storage.load() {
                    self.restore_deleted_rows(s, rows);
                }
                self.sheets[s].restore_row_metadata(prev_row_meta);
                if !prev_all_formulas.is_empty() {
                    self.restore_all_formulas(prev_all_formulas);
                } else if !prev_formulas.is_empty() {
                    self.sheets[s].formulas = prev_formulas.iter().cloned().collect();
                }
                self.defined_names = prev_defined_names.clone();
                if !prev_all_cond_formats.is_empty() || !after_all_cond_formats.is_empty() {
                    self.restore_all_cond_formats(prev_all_cond_formats);
                }
                if self.sheets[s].filter.has_active_rules() {
                    self.recompute_filter(s);
                }
            }
            UndoAction::InsertRow {
                sheet_idx,
                at_row,
                count,
                prev_formulas,
                prev_all_formulas,
                prev_defined_names,
                prev_all_cond_formats,
                after_all_cond_formats,
                prev_row_meta,
                ..
            } => {
                let s = *sheet_idx;
                let rows: Vec<u32> = (*at_row..(*at_row + (*count).max(1)))
                    .map(|r| r as u32)
                    .collect();
                self.delete_rows_by_indices(s, &rows, false);
                self.sheets[s].restore_row_metadata(prev_row_meta);
                if !prev_all_formulas.is_empty() {
                    self.restore_all_formulas(prev_all_formulas);
                } else if !prev_formulas.is_empty() {
                    self.sheets[s].formulas = prev_formulas.iter().cloned().collect();
                }
                self.defined_names = prev_defined_names.clone();
                if !prev_all_cond_formats.is_empty() || !after_all_cond_formats.is_empty() {
                    self.restore_all_cond_formats(prev_all_cond_formats);
                }
                if self.sheets[s].filter.has_active_rules() {
                    self.recompute_filter(s);
                }
            }
            UndoAction::InsertCol {
                sheet_idx,
                at_col,
                count,
                prev_all_formulas,
                prev_defined_names,
                prev_all_cond_formats,
                after_all_cond_formats,
                ..
            } => {
                let s = *sheet_idx;
                for _ in 0..(*count).max(1) {
                    self.sheets[s].delete_col_inner(*at_col, false);
                }
                if !prev_all_formulas.is_empty() {
                    self.restore_all_formulas(prev_all_formulas);
                }
                self.defined_names = prev_defined_names.clone();
                if !prev_all_cond_formats.is_empty() || !after_all_cond_formats.is_empty() {
                    self.restore_all_cond_formats(prev_all_cond_formats);
                }
                if self.sheets[s].filter.has_active_rules() {
                    self.recompute_filter(s);
                }
            }
            UndoAction::DeleteCol {
                sheet_idx,
                at_col,
                col_data,
                col_styles,
                col_width,
                was_hidden,
                prev_comments,
                prev_hyperlinks,
                prev_validations,
                prev_cond_formats,
                prev_merged_ranges,
                prev_filter_rules,
                prev_all_formulas,
                prev_defined_names,
                prev_all_cond_formats,
                after_all_cond_formats,
                ..
            } => {
                let s = *sheet_idx;
                self.sheets[s].clear_all_spills();
                let pos = (*at_col).min(self.sheets[s].columns.len());
                self.sheets[s].columns.insert(pos, col_data.clone());
                self.sheets[s].styles.insert(pos, col_styles.clone());
                self.sheets[s].col_widths.insert(pos, *col_width);
                if !self.sheets[s].hidden_cols.is_empty() || *was_hidden {
                    let old = std::mem::take(&mut self.sheets[s].hidden_cols);
                    for c in old {
                        self.sheets[s].hidden_cols.insert(if c >= pos { c + 1 } else { c });
                    }
                    if *was_hidden {
                        self.sheets[s].hidden_cols.insert(pos);
                    }
                }
                self.sheets[s].comments = prev_comments.iter().cloned().collect();
                self.sheets[s].hyperlinks = prev_hyperlinks.iter().cloned().collect();
                self.sheets[s].validations = prev_validations.clone();
                self.sheets[s].cond_formats = prev_cond_formats.clone();
                self.sheets[s].merged_ranges = prev_merged_ranges.clone();
                self.sheets[s].filter.rules = prev_filter_rules.iter().cloned().collect();
                self.sheets[s].restore_or_shift_col_meta_on_undo_delete(pos);
                self.restore_all_formulas(prev_all_formulas);
                self.defined_names = prev_defined_names.clone();
                if !prev_all_cond_formats.is_empty() || !after_all_cond_formats.is_empty() {
                    self.restore_all_cond_formats(prev_all_cond_formats);
                }
                self.sheets[s].finalize_dimensions();
                if self.sheets[s].filter.has_active_rules() {
                    self.recompute_filter(s);
                }
            }
            UndoAction::RenameSheet {
                sheet_idx,
                old_name,
                prev_all_formulas,
                prev_defined_names,
                prev_all_cond_formats,
                after_all_cond_formats,
                prev_all_hyperlinks,
                after_all_hyperlinks,
                ..
            } => {
                let s = *sheet_idx;
                if s < self.sheets.len() {
                    self.sheets[s].name = old_name.clone();
                }
                self.restore_all_formulas(prev_all_formulas);
                self.defined_names = prev_defined_names.clone();
                if !prev_all_cond_formats.is_empty() || !after_all_cond_formats.is_empty() {
                    self.restore_all_cond_formats(prev_all_cond_formats);
                }
                if !prev_all_hyperlinks.is_empty() || !after_all_hyperlinks.is_empty() {
                    self.restore_all_hyperlinks(prev_all_hyperlinks);
                }
            }
            UndoAction::MoveCellsWithFormulas {
                cell_changes,
                prev_all_formulas,
                prev_defined_names,
                ..
            } => {
                for (si, r, c, old_val, _, old_sid, _) in cell_changes.iter().rev() {
                    if *si < self.sheets.len() {
                        self.sheets[*si].set_cell_raw(*r, *c, old_val.clone(), &mut self.string_pool);
                        self.sheets[*si].set_style_id(*r, *c, *old_sid);
                    }
                }
                self.restore_all_formulas(prev_all_formulas);
                self.defined_names = prev_defined_names.clone();
                for si in 0..self.sheets.len() {
                    if self.sheets[si].filter.has_active_rules() {
                        self.recompute_filter(si);
                    }
                }
            }
            UndoAction::SortSheet {
                sheet_idx,
                perm,
                old_sort_state,
                overflow_prev_formulas,
                ..
            } => {
                let s = *sheet_idx;
                if perm.len() == self.sheets[s].row_count {
                    let mut inv = vec![0u32; perm.len()];
                    for (new_r, &old_r) in perm.iter().enumerate() {
                        if (old_r as usize) < inv.len() {
                            inv[old_r as usize] = new_r as u32;
                        }
                    }
                    let sh = &mut self.sheets[s];
                    sh.clear_all_spills();
                    for c in &mut sh.columns {
                        if c.len() < sh.row_count {
                            c.resize_empty(sh.row_count);
                        }
                        c.reorder(&inv);
                    }
                    for st in &mut sh.styles {
                        st.reorder(&inv);
                    }
                    let _ = sh.remap_row_metadata_on_sort(&inv);
                    for (k, orig_f) in overflow_prev_formulas {
                        sh.formulas.insert(*k, orig_f.clone());
                    }
                    sh.filter.sort_state = *old_sort_state;
                    if sh.filter.has_active_rules() {
                        self.recompute_filter(s);
                    }
                }
            }
            UndoAction::ReplaceSheetSnapshot {
                sheet_idx,
                prev_sheet,
                prev_all_formulas,
                prev_defined_names,
                ..
            } => {
                let s = *sheet_idx;
                if s < self.sheets.len() {
                    self.sheets[s] = (**prev_sheet).clone();
                }
                self.restore_all_formulas(prev_all_formulas);
                self.defined_names = prev_defined_names.clone();
            }
        }
        let s_bump = action.sheet_idx();
        if let Some(sh) = self.sheets.get_mut(s_bump) {
            sh.bump_data_revision();
            sh.bump_filter_revision();
            sh.bump_layout_revision();
        }
        self.undo_stack.push_redo(action);
        self.bump_formula_version();
        self.dirty = self.clean_undo_len != Some(self.undo_stack.current_rev() as usize);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(action) = self.undo_stack.pop_redo() else {
            return false;
        };
        match &action {
            UndoAction::SetCell {
                sheet_idx,
                row,
                col,
                new_val,
                new_style,
                ..
            } => {
                let s = *sheet_idx;
                self.sheets[s].set_cell_raw(*row, *col, new_val.clone(), &mut self.string_pool);
                self.sheets[s].set_style_id(*row, *col, *new_style);
                if self.sheets[s].filter.has_active_rules() {
                    self.recompute_filter(s);
                }
            }
            UndoAction::SetCellsBatch { sheet_idx, changes } => {
                let s = *sheet_idx;
                for (r, c, _, new_val) in changes.iter() {
                    self.sheets[s].set_cell_raw(*r, *c, new_val.clone(), &mut self.string_pool);
                }
                if self.sheets[s].filter.has_active_rules() {
                    self.recompute_filter(s);
                }
            }
            UndoAction::SetStylesBatch { sheet_idx, changes } => {
                let s = *sheet_idx;
                for &(r, c, _, new_sid) in changes.iter() {
                    self.sheets[s].set_style_id(r, c, new_sid);
                }
            }
            UndoAction::SetCellsFullBatch { sheet_idx, changes } => {
                let s = *sheet_idx;
                for (r, c, _, new_val, _, new_sid, _, new_f) in changes.iter() {
                    self.sheets[s].set_cell_raw(*r, *c, new_val.clone(), &mut self.string_pool);
                    self.sheets[s].set_style_id(*r, *c, *new_sid);
                    if let Some(f) = new_f {
                        self.sheets[s].formulas.insert((*r as u32, *c as u32), f.clone());
                    } else {
                        self.sheets[s].formulas.remove(&(*r as u32, *c as u32));
                    }
                }
                if self.sheets[s].filter.has_active_rules() {
                    self.recompute_filter(s);
                }
            }
            UndoAction::SetRowHeights { sheet_idx, changes } => {
                let s = *sheet_idx;
                for &(pr, _, new_h) in changes.iter() {
                    self.sheets[s].set_row_height(pr, new_h);
                }
            }
            UndoAction::SetColWidths { sheet_idx, changes } => {
                let s = *sheet_idx;
                for &(col, _, new_w) in changes.iter() {
                    self.sheets[s].set_col_width(col, new_w);
                }
            }
            UndoAction::SetMergedRanges {
                sheet_idx,
                new_ranges,
                ..
            } => {
                self.sheets[*sheet_idx].merged_ranges = new_ranges.clone();
            }
            UndoAction::DeleteRows {
                sheet_idx,
                deleted_indices,
                after_formulas,
                prev_all_formulas,
                after_all_formulas,
                after_defined_names,
                prev_all_cond_formats,
                after_all_cond_formats,
                ..
            } => {
                let s = *sheet_idx;
                let idxs = deleted_indices.clone();
                self.delete_rows_by_indices(s, &idxs, false);
                if !after_all_formulas.is_empty() || !prev_all_formulas.is_empty() {
                    self.restore_all_formulas(after_all_formulas);
                } else if !after_formulas.is_empty() || !self.sheets[s].formulas.is_empty() {
                    self.sheets[s].formulas = after_formulas.iter().cloned().collect();
                }
                self.defined_names = after_defined_names.clone();
                if !prev_all_cond_formats.is_empty() || !after_all_cond_formats.is_empty() {
                    self.restore_all_cond_formats(after_all_cond_formats);
                }
            }
            UndoAction::InsertRow {
                sheet_idx,
                at_row,
                count,
                after_formulas,
                prev_all_formulas,
                after_all_formulas,
                after_defined_names,
                prev_all_cond_formats,
                after_all_cond_formats,
                ..
            } => {
                let s = *sheet_idx;
                self.sheets[s].insert_empty_rows_bulk(*at_row, (*count).max(1));
                if !after_all_formulas.is_empty() || !prev_all_formulas.is_empty() {
                    self.restore_all_formulas(after_all_formulas);
                } else if !after_formulas.is_empty() {
                    self.sheets[s].formulas = after_formulas.iter().cloned().collect();
                }
                self.defined_names = after_defined_names.clone();
                if !prev_all_cond_formats.is_empty() || !after_all_cond_formats.is_empty() {
                    self.restore_all_cond_formats(after_all_cond_formats);
                }
                if self.sheets[s].filter.has_active_rules() {
                    self.recompute_filter(s);
                }
            }
            UndoAction::InsertCol {
                sheet_idx,
                at_col,
                count,
                after_all_formulas,
                after_defined_names,
                prev_all_cond_formats,
                after_all_cond_formats,
                ..
            } => {
                let s = *sheet_idx;
                for _ in 0..(*count).max(1) {
                    self.sheets[s].insert_empty_col(*at_col);
                }
                if !after_all_formulas.is_empty() {
                    self.restore_all_formulas(after_all_formulas);
                }
                self.defined_names = after_defined_names.clone();
                if !prev_all_cond_formats.is_empty() || !after_all_cond_formats.is_empty() {
                    self.restore_all_cond_formats(after_all_cond_formats);
                }
                if self.sheets[s].filter.has_active_rules() {
                    self.recompute_filter(s);
                }
            }
            UndoAction::DeleteCol {
                sheet_idx,
                at_col,
                after_all_formulas,
                after_defined_names,
                prev_all_cond_formats,
                after_all_cond_formats,
                ..
            } => {
                let s = *sheet_idx;
                self.sheets[s].delete_col(*at_col);
                self.restore_all_formulas(after_all_formulas);
                self.defined_names = after_defined_names.clone();
                if !prev_all_cond_formats.is_empty() || !after_all_cond_formats.is_empty() {
                    self.restore_all_cond_formats(after_all_cond_formats);
                }
                if self.sheets[s].filter.has_active_rules() {
                    self.recompute_filter(s);
                }
            }
            UndoAction::RenameSheet {
                sheet_idx,
                new_name,
                after_all_formulas,
                after_defined_names,
                prev_all_cond_formats,
                after_all_cond_formats,
                prev_all_hyperlinks,
                after_all_hyperlinks,
                ..
            } => {
                let s = *sheet_idx;
                if s < self.sheets.len() {
                    self.sheets[s].name = new_name.clone();
                }
                self.restore_all_formulas(after_all_formulas);
                self.defined_names = after_defined_names.clone();
                if !prev_all_cond_formats.is_empty() || !after_all_cond_formats.is_empty() {
                    self.restore_all_cond_formats(after_all_cond_formats);
                }
                if !prev_all_hyperlinks.is_empty() || !after_all_hyperlinks.is_empty() {
                    self.restore_all_hyperlinks(after_all_hyperlinks);
                }
            }
            UndoAction::MoveCellsWithFormulas {
                cell_changes,
                after_all_formulas,
                after_defined_names,
                ..
            } => {
                for (si, r, c, _, new_val, _, new_sid) in cell_changes.iter() {
                    if *si < self.sheets.len() {
                        self.sheets[*si].set_cell_raw(*r, *c, new_val.clone(), &mut self.string_pool);
                        self.sheets[*si].set_style_id(*r, *c, *new_sid);
                    }
                }
                self.restore_all_formulas(after_all_formulas);
                self.defined_names = after_defined_names.clone();
                for si in 0..self.sheets.len() {
                    if self.sheets[si].filter.has_active_rules() {
                        self.recompute_filter(si);
                    }
                }
            }
            UndoAction::SortSheet {
                sheet_idx,
                perm,
                new_sort_state,
                ..
            } => {
                let s = *sheet_idx;
                if perm.len() == self.sheets[s].row_count {
                    let sh = &mut self.sheets[s];
                    sh.clear_all_spills();
                    for c in &mut sh.columns {
                        if c.len() < sh.row_count {
                            c.resize_empty(sh.row_count);
                        }
                        c.reorder(perm);
                    }
                    for st in &mut sh.styles {
                        st.reorder(perm);
                    }
                    let _ = sh.remap_row_metadata_on_sort(perm);
                    sh.filter.sort_state = *new_sort_state;
                    if sh.filter.has_active_rules() {
                        self.recompute_filter(s);
                    }
                }
            }
            UndoAction::ReplaceSheetSnapshot {
                sheet_idx,
                after_sheet,
                after_all_formulas,
                after_defined_names,
                ..
            } => {
                let s = *sheet_idx;
                if s < self.sheets.len() {
                    self.sheets[s] = (**after_sheet).clone();
                }
                self.restore_all_formulas(after_all_formulas);
                self.defined_names = after_defined_names.clone();
            }
        }
        let s_bump = action.sheet_idx();
        if let Some(sh) = self.sheets.get_mut(s_bump) {
            sh.bump_data_revision();
            sh.bump_filter_revision();
            sh.bump_layout_revision();
        }
        self.undo_stack.push_undo_direct(action);
        self.bump_formula_version();
        self.dirty = self.clean_undo_len != Some(self.undo_stack.current_rev() as usize);
        true
    }

    /// Toplu satır silme işlemini geri alırken (Ctrl+Z) tüm sütunları paralel ve kesin O(N)
    /// tek geçişte yeniden kurar. `RleStyleColumn::push_at` kesin artan satır sırasıyla
    /// çağrıldığı için 1M stilli satırda `O(K²)` vektör kaydırması oluşmaz.
    fn restore_deleted_rows(&mut self, sheet_idx: usize, mut deleted: Vec<DeletedRowSnapshot>) {
        if deleted.is_empty() {
            return;
        }
        deleted.sort_unstable_by_key(|d| d.row_index);

        let sheet = &mut self.sheets[sheet_idx];
        sheet.clear_all_spills();
        let restored_total = sheet.row_count + deleted.len();
        let mut final_col_count = sheet.col_count();

        let mut is_deleted = BitMask::new_all_false(restored_total);
        for d in &deleted {
            let r = d.row_index as usize;
            if r < restored_total {
                is_deleted.set(r, true);
            }
            for &(c, _, _) in &d.cells {
                if (c as usize) + 1 > final_col_count {
                    final_col_count = (c as usize) + 1;
                }
            }
        }

        // Silinen hücreleri sütun bazında zaten sıralı dizilere dağıt (hash araması yok, sıfır O(K²)!)
        let mut per_col_deleted: Vec<Vec<(usize, Option<CompactUndoCell>, StyleId)>> =
            vec![Vec::new(); final_col_count];
        for d in deleted {
            let r = d.row_index as usize;
            if r >= restored_total {
                continue;
            }
            for (c, uc, sid) in d.cells {
                per_col_deleted[c as usize].push((r, uc, sid));
            }
        }

        let old_cols = std::mem::take(&mut sheet.columns);
        let old_styles = std::mem::take(&mut sheet.styles);

        // Sütunları paralel olarak tek O(N) geçişte yeniden oluştur
        let rebuilt: Vec<(ColumnData, RleStyleColumn)> = (0..final_col_count)
            .into_par_iter()
            .map(|c| {
                let mut nc = ColumnData::new_empty(restored_total);
                let mut ns = RleStyleColumn::new();
                let oc = old_cols.get(c);
                let os = old_styles.get(c);
                let col_del = &per_col_deleted[c];
                let mut old_r = 0usize;
                let mut del_i = 0usize;

                for r in 0..restored_total {
                    if !is_deleted.get(r) {
                        if let Some(oc_ref) = oc {
                            let cv = oc_ref.get_compact(old_r);
                            if !matches!(cv, CompactValue::Empty) {
                                nc.set_compact(r, cv);
                            }
                        }
                        if let Some(os_ref) = os {
                            let sid = os_ref.get(old_r);
                            if sid != 0 {
                                ns.push_at(r, sid);
                            }
                        }
                        old_r += 1;
                    } else if del_i < col_del.len() && col_del[del_i].0 == r {
                        let (_, uc, sid) = col_del[del_i];
                        if let Some(uc) = uc {
                            let cv = match uc {
                                CompactUndoCell::Int(x) => CompactValue::Int(x),
                                CompactUndoCell::Float(x) => CompactValue::Float(x),
                                CompactUndoCell::Date(x) => CompactValue::Date(x),
                                CompactUndoCell::Bool(x) => CompactValue::Bool(x),
                                CompactUndoCell::TextId(id) => CompactValue::Text(id),
                                CompactUndoCell::ErrorId(id) => CompactValue::Error(id),
                            };
                            nc.set_compact(r, cv);
                        }
                        if sid != 0 {
                            ns.push_at(r, sid);
                        }
                        del_i += 1;
                    }
                }
                (nc, ns)
            })
            .collect();

        let (new_cols, new_styles): (Vec<_>, Vec<_>) = rebuilt.into_iter().unzip();
        sheet.columns = new_cols;
        sheet.styles = new_styles;
        sheet.row_count = restored_total;
        sheet.finalize_dimensions();
        if sheet.filter.has_active_rules() {
            self.recompute_filter(sheet_idx);
        }
    }

    /// Computes Excel Status Bar statistics (Count, Sum, Average) over visible cells in visual range.
    pub fn selection_stats(
        &self,
        sheet_idx: usize,
        vis_r0: usize,
        vis_r1: usize,
        c0: usize,
        c1: usize,
    ) -> SelectionStats {
        let sheet = &self.sheets[sheet_idx];
        let mut stats = SelectionStats {
            min: f64::INFINITY,
            max: f64::NEG_INFINITY,
            ..Default::default()
        };
        let max_vis = sheet.filter.visible_row_count(sheet.row_count);
        if max_vis == 0 || sheet.col_count() == 0 {
            stats.min = 0.0;
            stats.max = 0.0;
            return stats;
        }
        let end_r = vis_r1.min(max_vis - 1);
        let end_c = c1.min(sheet.col_count() - 1);
        if vis_r0 > end_r || c0 > end_c {
            stats.min = 0.0;
            stats.max = 0.0;
            return stats;
        }
        // Cap live UI scan to 200k cells so dragging Ctrl+Shift+Down on 1M rows stays 60 FPS
        let mut scanned = 0usize;
        for vr in vis_r0..=end_r {
            let Some(pr) = sheet.filter.physical_row(vr) else {
                continue;
            };
            for c in c0..=end_c {
                scanned += 1;
                if scanned > 200_000 {
                    break;
                }
                let col = &sheet.columns[c];
                if !col.is_cell_empty(pr) {
                    stats.count += 1;
                    if let Some(num) = col.get_numeric(pr) {
                        stats.numeric_count += 1;
                        stats.sum += num;
                        if num < stats.min {
                            stats.min = num;
                        }
                        if num > stats.max {
                            stats.max = num;
                        }
                    }
                }
            }
            if scanned > 200_000 {
                break;
            }
        }
        if stats.numeric_count > 0 {
            stats.average = stats.sum / stats.numeric_count as f64;
        } else {
            stats.min = 0.0;
            stats.max = 0.0;
        }
        stats
    }

    pub fn find_all(
        &self,
        sheet_idx: usize,
        query: &str,
        case_sensitive: bool,
        max_results: usize,
    ) -> Vec<FindMatch> {
        if query.is_empty() {
            return Vec::new();
        }
        let sheet = &self.sheets[sheet_idx];
        let needle = if case_sensitive {
            query.to_string()
        } else {
            lower_tr_str(query)
        };
        let mut results = Vec::new();
        let mut buf = String::with_capacity(64);
        let vis_count = sheet.filter.visible_row_count(sheet.row_count);

        for vr in 0..vis_count {
            let Some(pr) = sheet.filter.physical_row(vr) else {
                continue;
            };
            for c in 0..sheet.col_count() {
                if sheet.columns[c].is_cell_empty(pr) {
                    continue;
                }
                sheet.format_cell_into(pr, c, &self.string_pool, &self.style_table, &mut buf);
                let matched = if case_sensitive {
                    buf.contains(&needle)
                } else {
                    lower_tr_str(&buf).contains(&needle)
                };
                if matched {
                    results.push(FindMatch { row: vr, col: c });
                    if results.len() >= max_results {
                        return results;
                    }
                }
            }
        }
        results
    }

    /// Tek bir sayfada değer ve formül önizlemeleriyle ayrıntılı arama yapar.
    /// `(görüntülenecek_sonuçlar, toplam_eşleşme_sayısı)` döndürür.
    pub fn find_all_detailed(
        &self,
        sheet_idx: usize,
        query: &str,
        case_sensitive: bool,
        max_displayed: usize,
    ) -> (Vec<WorkbookFindMatch>, usize) {
        if query.is_empty() || sheet_idx >= self.sheets.len() {
            return (Vec::new(), 0);
        }
        let needle = if case_sensitive {
            query.to_string()
        } else {
            lower_tr_str(query)
        };
        let mut results = Vec::new();
        let mut total = 0usize;
        let mut buf = String::with_capacity(64);
        let sheet = &self.sheets[sheet_idx];
        let vis_count = sheet.filter.visible_row_count(sheet.row_count);
        for vr in 0..vis_count {
            let Some(pr) = sheet.filter.physical_row(vr) else {
                continue;
            };
            for c in 0..sheet.col_count() {
                let hide_formula = sheet.protected
                    && self
                        .style_table
                        .get(sheet.get_style_id(pr, c))
                        .hidden_formula;
                let formula_opt = if hide_formula {
                    None
                } else {
                    sheet.formulas.get(&(pr as u32, c as u32))
                };
                let is_empty_val = sheet.columns[c].is_cell_empty(pr);
                if is_empty_val && formula_opt.is_none() {
                    continue;
                }
                buf.clear();
                if !is_empty_val {
                    sheet.format_cell_into(pr, c, &self.string_pool, &self.style_table, &mut buf);
                }
                let val_match = if case_sensitive {
                    buf.contains(&needle)
                } else {
                    lower_tr_str(&buf).contains(&needle)
                };
                let form_match = formula_opt.map_or(false, |f| {
                    if case_sensitive {
                        f.contains(&needle)
                    } else {
                        lower_tr_str(f).contains(&needle)
                    }
                });
                if val_match || form_match {
                    total += 1;
                    if results.len() < max_displayed {
                        let preview = match formula_opt {
                            Some(f) if !buf.is_empty() => format!("{}  ({})", buf, f),
                            Some(f) => f.clone(),
                            None => buf.clone(),
                        };
                        results.push(WorkbookFindMatch {
                            sheet_idx,
                            sheet_name: sheet.name.clone(),
                            row: vr,
                            col: c,
                            preview,
                            is_formula: formula_opt.is_some(),
                        });
                    }
                }
            }
        }
        (results, total)
    }

    /// Tüm çalışma kitabındaki tüm görünür sayfalarda ayrıntılı arama yapar.
    pub fn find_all_in_workbook(
        &self,
        query: &str,
        case_sensitive: bool,
        max_displayed: usize,
    ) -> (Vec<WorkbookFindMatch>, usize) {
        if query.is_empty() {
            return (Vec::new(), 0);
        }
        let mut results = Vec::new();
        let mut total = 0usize;
        for s_idx in 0..self.sheets.len() {
            if self.sheets[s_idx].hidden {
                continue;
            }
            let remaining = max_displayed.saturating_sub(results.len());
            let (mut part, part_total) =
                self.find_all_detailed(s_idx, query, case_sensitive, remaining);
            total += part_total;
            results.append(&mut part);
        }
        (results, total)
    }

    pub fn replace_all(
        &mut self,
        sheet_idx: usize,
        find: &str,
        replace: &str,
        case_sensitive: bool,
    ) -> usize {
        if find.is_empty() {
            return 0;
        }
        let mut changes = Vec::new();
        let mut buf = String::with_capacity(64);
        let find_low_tr = lower_tr_str(find);

        {
            let sheet = &self.sheets[sheet_idx];
            let vis_count = sheet.filter.visible_row_count(sheet.row_count);
            for vr in 0..vis_count {
                let Some(pr) = sheet.filter.physical_row(vr) else {
                    continue;
                };
                for c in 0..sheet.col_count() {
                    if sheet.columns[c].is_cell_empty(pr)
                        || sheet.is_cell_locked_with_styles(pr, c, &self.style_table)
                    {
                        continue;
                    }
                    sheet.format_cell_into(pr, c, &self.string_pool, &self.style_table, &mut buf);
                    let updated = if case_sensitive {
                        if buf.contains(find) {
                            Some(buf.replace(find, replace))
                        } else {
                            None
                        }
                    } else if lower_tr_str(&buf).contains(&find_low_tr) {
                        let replaced = replace_case_insensitive(&buf, find, replace);
                        if replaced != buf {
                            Some(replaced)
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some(new_str) = updated {
                        let old_val = sheet.get_cell(pr, c, &self.string_pool);
                        let new_val = CellValue::parse_user_input(&new_str);
                        changes.push((pr, c, old_val, new_val));
                    }
                }
            }
        }

        let count = changes.len();
        if count > 0 {
            let mut full_changes = Vec::with_capacity(count);
            for (pr, c, old_val, new_val) in changes {
                let sid = self.sheets[sheet_idx].get_style_id(pr, c);
                let old_f = self.sheets[sheet_idx]
                    .formulas
                    .remove(&(pr as u32, c as u32));
                if old_f.is_some()
                    || self.sheets[sheet_idx]
                        .spill_ranges
                        .contains_key(&(pr as u32, c as u32))
                {
                    self.sheets[sheet_idx].clear_spill_for_anchor(pr, c, &mut self.string_pool);
                }
                self.sheets[sheet_idx].set_cell_raw(
                    pr,
                    c,
                    new_val.clone(),
                    &mut self.string_pool,
                );
                full_changes.push((pr, c, old_val, new_val, sid, sid, old_f, None));
            }
            self.undo_stack.push(UndoAction::SetCellsFullBatch {
                sheet_idx,
                changes: full_changes,
            });
            self.bump_formula_version();
            self.dirty = true;
            if self.sheets[sheet_idx].filter.has_active_rules() {
                self.recompute_filter(sheet_idx);
            }
        }
        count
    }

    pub fn estimated_heap_bytes(&self) -> usize {
        let sheets: usize = self.sheets.iter().map(|s| s.heap_bytes()).sum();
        sheets + self.string_pool.heap_bytes() + self.undo_stack.heap_bytes()
    }
}

pub fn lower_tr_char(ch: char) -> char {
    match ch {
        'İ' => 'i',
        'I' => 'ı',
        'Ç' => 'ç',
        'Ğ' => 'ğ',
        'Ö' => 'ö',
        'Ş' => 'ş',
        'Ü' => 'ü',
        'A'..='Z' => (ch as u8 + 32) as char,
        other => other.to_lowercase().next().unwrap_or(other),
    }
}

pub fn lower_tr_str(s: &str) -> String {
    s.chars().map(lower_tr_char).collect()
}

pub fn upper_tr_char(ch: char) -> char {
    match ch {
        'i' => 'İ',
        'ı' => 'I',
        'ç' => 'Ç',
        'ğ' => 'Ğ',
        'ö' => 'Ö',
        'ş' => 'Ş',
        'ü' => 'Ü',
        'a'..='z' => (ch as u8 - 32) as char,
        other => other.to_uppercase().next().unwrap_or(other),
    }
}

pub fn upper_tr_str(s: &str) -> String {
    s.chars().map(upper_tr_char).collect()
}

#[inline]
fn tr_char_sort_key(ch: char) -> u32 {
    match lower_tr_char(ch) {
        'a' => 100,
        'b' => 101,
        'c' => 102,
        'ç' => 103,
        'd' => 104,
        'e' => 105,
        'f' => 106,
        'g' => 107,
        'ğ' => 108,
        'h' => 109,
        'ı' => 110,
        'i' => 111,
        'j' => 112,
        'k' => 113,
        'l' => 114,
        'm' => 115,
        'n' => 116,
        'o' => 117,
        'ö' => 118,
        'p' => 119,
        'q' => 120,
        'r' => 121,
        's' => 122,
        'ş' => 123,
        't' => 124,
        'u' => 125,
        'ü' => 126,
        'v' => 127,
        'w' => 128,
        'x' => 129,
        'y' => 130,
        'z' => 131,
        other => {
            let code = other as u32;
            if code < ('a' as u32) {
                code
            } else {
                200 + code
            }
        }
    }
}

/// Schwartzian Transform için bir metnin Türkçe alfabe sıralama anahtarını tek seferde üretir (`O(len)`).
pub fn tr_sort_key(s: &str) -> Vec<u32> {
    s.chars().map(tr_char_sort_key).collect()
}

/// Tam Türkçe alfabe harmanlaması (`a < b < c < ç < d < e < f < g < ğ < h < ı < i < j < k < l < m < n < o < ö < p < q < r < s < ş < t < u < ü < v < w < x < y < z`,
/// Türkçe büyük/küçük harf katlaması `İ -> i`, `I -> ı` dahil).
pub fn cmp_tr_collation(a: &str, b: &str) -> std::cmp::Ordering {
    a.chars()
        .map(tr_char_sort_key)
        .cmp(b.chars().map(tr_char_sort_key))
}

fn replace_case_insensitive(haystack: &str, needle: &str, replacement: &str) -> String {
    let n_chars: Vec<char> = needle.chars().map(lower_tr_char).collect();
    if n_chars.is_empty() {
        return haystack.to_string();
    }
    let h_chars: Vec<(usize, char, char)> = haystack
        .char_indices()
        .map(|(b, ch)| (b, ch, lower_tr_char(ch)))
        .collect();
    if h_chars.len() < n_chars.len() {
        return haystack.to_string();
    }
    let mut out = String::with_capacity(haystack.len());
    let mut i = 0usize;
    let mut last_byte = 0usize;
    while i + n_chars.len() <= h_chars.len() {
        let mut matched = true;
        for k in 0..n_chars.len() {
            if h_chars[i + k].2 != n_chars[k] {
                matched = false;
                break;
            }
        }
        if matched {
            let start_b = h_chars[i].0;
            let end_b = if i + n_chars.len() < h_chars.len() {
                h_chars[i + n_chars.len()].0
            } else {
                haystack.len()
            };
            out.push_str(&haystack[last_byte..start_b]);
            out.push_str(replacement);
            last_byte = end_b;
            i += n_chars.len();
        } else {
            i += 1;
        }
    }
    out.push_str(&haystack[last_byte..]);
    out
}

/// Sıralama sırasında bir formüldeki aynı sayfaya ait göreceli satır başvurularını (`A2`, `$A2`)
/// `delta_row` kadar kaydırır; mutlak satırları (`A$2`, `$A$2`), metin sabitlerini (`"A2"`),
/// Türkçe tanımlayıcı bitişiklerini (`SatışB2`), başka sayfa / 3B başvurularını (`S1:S3!A2:B5`,
/// `'Satış 2026'!A2`) ve satırlar arası dikey aralıkları (`A2:A10`) dokunmadan korur.
pub fn shift_formula_relative_rows(formula: &str, delta_row: isize) -> String {
    if delta_row == 0 || formula.is_empty() {
        return formula.to_string();
    }
    let chars: Vec<char> = formula.chars().collect();
    let len = chars.len();
    let mut out = String::with_capacity(formula.len() + 8);
    let mut i = 0usize;

    while i < len {
        let ch = chars[i];
        // Metin sabiti ("...") atla
        if ch == '"' {
            out.push(ch);
            i += 1;
            while i < len {
                let c = chars[i];
                out.push(c);
                i += 1;
                if c == '"' {
                    if i < len && chars[i] == '"' {
                        out.push('"');
                        i += 1;
                    } else {
                        break;
                    }
                }
            }
            continue;
        }

        // Başka sayfa veya 3B sayfa öneki (`Sayfa2!A1:B5`, `S1:S3!A2`, `'Satış 2026'!A2:B5`, `'S1':'S3'!A2`) atla
        if let Some(end_idx) = try_skip_sheet_prefixed_ref_chars(&chars, i) {
            for &c in &chars[i..end_idx] {
                out.push(c);
            }
            i = end_idx;
            continue;
        }

        // Önceki karakter Unicode tanımlayıcı veya '!' değilse A1 başvurusu adayını dene
        let prev_is_ident = i > 0
            && (chars[i - 1].is_alphanumeric() || matches!(chars[i - 1], '_' | '.' | '!'));
        if !prev_is_ident && (ch == '$' || ch.is_ascii_alphabetic()) {
            if let Some((col_abs1, col_s1, row_abs1, row_num1, len1)) =
                parse_a1_ref_chars(&chars[i..])
            {
                let after1 = i + len1;
                let bad_after1 = after1 < len
                    && (chars[after1].is_alphanumeric()
                        || matches!(chars[after1], '_' | '(' | '.' | '!'));
                if !bad_after1 {
                    // Aralık (`A2:B2` veya `A2:A10`) kontrolü
                    if after1 < len && chars[after1] == ':' {
                        if let Some((col_abs2, col_s2, row_abs2, row_num2, len2)) =
                            parse_a1_ref_chars(&chars[after1 + 1..])
                        {
                            let after2 = after1 + 1 + len2;
                            let bad_after2 = after2 < len
                                && (chars[after2].is_alphanumeric()
                                    || matches!(chars[after2], '_' | '(' | '.' | '!'));
                            if !bad_after2 {
                                if row_num1 != row_num2 {
                                    // Satırlar arası dikey aralığı (`A2:A10`) sıralamada bozma!
                                    for &c in &chars[i..after2] {
                                        out.push(c);
                                    }
                                } else {
                                    let p1 = format_shifted_row_ref(
                                        col_abs1, &col_s1, row_abs1, row_num1, delta_row,
                                    );
                                    let p2 = format_shifted_row_ref(
                                        col_abs2, &col_s2, row_abs2, row_num2, delta_row,
                                    );
                                    if p1 == "#REF!" || p2 == "#REF!" {
                                        out.push_str("#REF!");
                                    } else {
                                        out.push_str(&p1);
                                        out.push(':');
                                        out.push_str(&p2);
                                    }
                                }
                                i = after2;
                                continue;
                            }
                        }
                    }

                    // Tekil hücre başvurusu
                    out.push_str(&format_shifted_row_ref(
                        col_abs1, &col_s1, row_abs1, row_num1, delta_row,
                    ));
                    i = after1;
                    continue;
                }
            }
        }

        out.push(ch);
        i += 1;
    }
    out
}

fn format_shifted_row_ref(
    col_abs: bool,
    col_str: &str,
    row_abs: bool,
    row_num: isize,
    delta_row: isize,
) -> String {
    let mut s = String::with_capacity(col_str.len() + 8);
    if row_abs {
        if col_abs {
            s.push('$');
        }
        s.push_str(col_str);
        s.push('$');
        s.push_str(&row_num.to_string());
    } else {
        let new_row = row_num + delta_row;
        if !(1..=1_048_576).contains(&new_row) {
            return "#REF!".to_string();
        }
        if col_abs {
            s.push('$');
        }
        s.push_str(col_str);
        s.push_str(&new_row.to_string());
    }
    s
}

fn parse_a1_ref_chars(slice: &[char]) -> Option<(bool, String, bool, isize, usize)> {
    let mut k = 0usize;
    let col_abs = if slice.get(k) == Some(&'$') {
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
    if !crate::column::letters_to_col_index(&col_str).is_some_and(|c| c < 16_384) {
        return None;
    }
    let row_abs = if slice.get(k) == Some(&'$') {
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
    let row_num: isize = row_str.parse().ok()?;
    if !(1..=1_048_576).contains(&row_num) {
        return None;
    }
    Some((col_abs, col_str, row_abs, row_num, k))
}

fn try_skip_sheet_prefixed_ref_chars(chars: &[char], start: usize) -> Option<usize> {
    let n = chars.len();
    if start >= n {
        return None;
    }
    if start > 0
        && (chars[start - 1].is_alphanumeric() || matches!(chars[start - 1], '_' | '.' | '!'))
    {
        return None;
    }
    let mut i = start;
    // 1. sayfa adı (tırnaklı veya tırnaksız)
    if chars[i] == '\'' {
        i += 1;
        let mut closed = false;
        while i < n {
            if chars[i] == '\'' {
                if i + 1 < n && chars[i + 1] == '\'' {
                    i += 2;
                } else {
                    i += 1;
                    closed = true;
                    break;
                }
            } else {
                i += 1;
            }
        }
        if !closed {
            return None;
        }
    } else if chars[i].is_alphabetic() || chars[i] == '_' {
        while i < n && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '.') {
            i += 1;
        }
    } else {
        return None;
    }

    // Opsiyonel 3B sayfa aralığı (`:S3` veya `:'S 3'`)
    if i < n && chars[i] == ':' {
        let colon_pos = i;
        i += 1;
        let ok_second = if i < n && chars[i] == '\'' {
            i += 1;
            let mut closed = false;
            while i < n {
                if chars[i] == '\'' {
                    if i + 1 < n && chars[i + 1] == '\'' {
                        i += 2;
                    } else {
                        i += 1;
                        closed = true;
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            closed
        } else if i < n && (chars[i].is_alphabetic() || chars[i] == '_') {
            while i < n && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '.') {
                i += 1;
            }
            true
        } else {
            false
        };
        if !(ok_second && i < n && chars[i] == '!') {
            i = colon_pos;
        }
    }

    if i < n && chars[i] == '!' {
        i += 1;
        i = skip_a1_range_chars(chars, i);
        return Some(i);
    }
    None
}

fn skip_a1_range_chars(chars: &[char], mut i: usize) -> usize {
    let len = chars.len();
    for part in 0..2 {
        let start = i;
        if i < len && chars[i] == '$' {
            i += 1;
        }
        let col_s = i;
        while i < len && chars[i].is_ascii_alphabetic() {
            i += 1;
        }
        if i < len && chars[i] == '$' {
            i += 1;
        }
        let row_s = i;
        while i < len && chars[i].is_ascii_digit() {
            i += 1;
        }
        if i == col_s && i == row_s {
            return start;
        }
        if part == 0 && i < len && chars[i] == ':' {
            i += 1;
        } else {
            break;
        }
    }
    i
}
