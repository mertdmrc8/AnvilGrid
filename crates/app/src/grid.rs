//! GPU hızlandırmalı 64-bit sanal elektronik tablo ızgarası.
//! Yalnızca ekranda görünür hücreleri tam piksel hizalı keskin fontlarla çizer;
//! Koyu ve Açık tema paletine tam uyumludur.

use egui::{Align2, Color32, CursorIcon, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};

use anvilgrid_core::{
    col_index_to_letters, BorderLine, CellBorders, CellValue, HAlign, Sheet,
    VAlign, ValidationKind, DEFAULT_ROW_HEIGHT,
};

/// Özel satır yükseklikleri ve gizli satırlar için O(log K) hassas dikey konum hesaplayıcısı
/// (`K = özel yüklü + gizli satır sayısı`; 1.048.576+ satırda bile mikrosaniye hızında çalışır).
pub(crate) struct RowMetrics {
    freeze_rows: usize,
    vis_rows_total: usize,
    default_row_h: f32,
    /// Sabitlenmiş (dondurulmuş) satırlar: `(görsel_satır, cells_rect.min.y'den_ofset, yükseklik_px)`.
    frozen_rows: Vec<(usize, f32, f32)>,
    frozen_h: f32,
    /// Kaydırılabilir alandaki varsayılan dışı yüksekliğe sahip satırlar (gizli=0.0 veya özel yükseklik), `vr` artan sıralı.
    special_scroll_rows: Vec<(usize, f32)>,
    /// Her özel satırın kaydırılabilir alandaki üst Y ofseti (`O(log K)` ikili arama için).
    special_top_y: Vec<f64>,
    /// Her özel satır dahil kümülatif `(rh - default_row_h)` farkı (`O(log K)` ikili arama için).
    special_prefix_delta: Vec<f64>,
    total_scrollable_h: f64,
}

impl RowMetrics {
    #[inline]
    fn row_pixel_height(sheet: &Sheet, phys_row: usize, zoom: f32, default_row_h: f32) -> f32 {
        if sheet.is_row_hidden(phys_row) {
            0.0
        } else if let Some(&h) = sheet.row_heights.get(&(phys_row as u32)) {
            (h * zoom).round().max(1.0)
        } else {
            default_row_h
        }
    }

    pub(crate) fn build(sheet: &Sheet, vis_rows_total: usize, freeze_rows: usize, zoom: f32, default_row_h: f32) -> Self {
        let mut frozen_rows = Vec::with_capacity(freeze_rows);
        let mut frozen_h = 0.0_f32;
        for fr in 0..freeze_rows.min(vis_rows_total) {
            let pr = sheet.visual_to_physical_row(fr);
            let rh = Self::row_pixel_height(sheet, pr, zoom, default_row_h);
            if rh > 0.0 {
                frozen_rows.push((fr, frozen_h, rh));
                frozen_h += rh;
            }
        }

        let mut special_scroll_rows: Vec<(usize, f32)> = Vec::new();
        let has_specials = !sheet.row_heights.is_empty() || !sheet.hidden_rows.is_empty();
        if has_specials {
            if !sheet.filter.has_active_rules() {
                // Filtre yok: görsel satır == fiziksel satır → O(K log K) tarama!
                let mut indices: Vec<usize> = Vec::with_capacity(
                    sheet.row_heights.len() + sheet.hidden_rows.len(),
                );
                for &pr in sheet.row_heights.keys() {
                    let vr = pr as usize;
                    if vr >= freeze_rows && vr < vis_rows_total {
                        indices.push(vr);
                    }
                }
                for &pr in &sheet.hidden_rows {
                    let vr = pr as usize;
                    if vr >= freeze_rows && vr < vis_rows_total {
                        indices.push(vr);
                    }
                }
                indices.sort_unstable();
                indices.dedup();
                for vr in indices {
                    let rh = Self::row_pixel_height(sheet, vr, zoom, default_row_h);
                    if (rh - default_row_h).abs() > 0.01 {
                        special_scroll_rows.push((vr, rh));
                    }
                }
            } else {
                // Aktif filtrede görünür fiziksel satırları tara
                for (vr, &pr_u32) in sheet.filter.visible_rows.iter().enumerate() {
                    if vr < freeze_rows || vr >= vis_rows_total {
                        continue;
                    }
                    if sheet.row_heights.contains_key(&pr_u32) || sheet.hidden_rows.contains(&pr_u32) {
                        let rh = Self::row_pixel_height(sheet, pr_u32 as usize, zoom, default_row_h);
                        if (rh - default_row_h).abs() > 0.01 {
                            special_scroll_rows.push((vr, rh));
                        }
                    }
                }
            }
        }

        let def = default_row_h as f64;
        let mut special_top_y = Vec::with_capacity(special_scroll_rows.len());
        let mut special_prefix_delta = Vec::with_capacity(special_scroll_rows.len());
        let mut cum_delta = 0.0_f64;
        for &(vr, rh) in &special_scroll_rows {
            let top = ((vr - freeze_rows) as f64 * def + cum_delta).max(0.0);
            special_top_y.push(top);
            cum_delta += rh as f64 - def;
            special_prefix_delta.push(cum_delta);
        }

        let total_scrollable_h = (vis_rows_total.saturating_sub(freeze_rows) as f64 * def + cum_delta).max(0.0);

        Self {
            freeze_rows,
            vis_rows_total,
            default_row_h,
            frozen_rows,
            frozen_h,
            special_scroll_rows,
            special_top_y,
            special_prefix_delta,
            total_scrollable_h,
        }
    }

    #[inline]
    fn total_content_h(&self) -> f64 {
        self.frozen_h as f64 + self.total_scrollable_h
    }

    /// Kaydırılabilir alandaki `target_vr` satırının üst Y konumunu (piksel) `O(log K)` ikili arama ile döndürür.
    fn scroll_row_top_y(&self, target_vr: usize) -> f64 {
        if target_vr <= self.freeze_rows {
            return 0.0;
        }
        let base = (target_vr - self.freeze_rows) as f64 * self.default_row_h as f64;
        let idx = self.special_scroll_rows.partition_point(|&(vr, _)| vr < target_vr);
        let delta = if idx > 0 {
            self.special_prefix_delta[idx - 1]
        } else {
            0.0
        };
        (base + delta).max(0.0)
    }

    /// `[r0..=r1]` görsel satır aralığının toplam piksel yüksekliğini O(log K) hızda hesaplar
    /// (dev birleştirilmiş hücrelerde `A1:XFD1048576` kare başına 1M döngüye girmeyi önler!).
    fn span_height_px(&self, sheet: &Sheet, r0: usize, r1: usize, zoom: f32) -> f32 {
        if r0 > r1 {
            return 0.0;
        }
        if !sheet.filter.has_active_rules() && r0 >= self.freeze_rows {
            let y0 = self.scroll_row_top_y(r0);
            let y1 = self.scroll_row_top_y(r1.saturating_add(1).min(self.vis_rows_total));
            return (y1 - y0).max(0.0).min(1_000_000.0) as f32;
        }
        // Dondurulmuş veya filtreli kısım için O(log K) + küçük sınırlı döngü
        let mut total = 0.0_f64;
        let frozen_end = r1.min(self.freeze_rows.saturating_sub(1));
        if r0 < self.freeze_rows {
            for r in r0..=frozen_end {
                let pr = sheet.visual_to_physical_row(r);
                total += Self::row_pixel_height(sheet, pr, zoom, self.default_row_h) as f64;
                if total > 1_000_000.0 {
                    return 1_000_000.0;
                }
            }
        }
        let scroll_start = r0.max(self.freeze_rows);
        if scroll_start <= r1 {
            if !sheet.filter.has_active_rules() {
                let y0 = self.scroll_row_top_y(scroll_start);
                let y1 = self.scroll_row_top_y(r1.saturating_add(1).min(self.vis_rows_total));
                total += (y1 - y0).max(0.0);
            } else {
                let capped_r1 = r1.min(scroll_start.saturating_add(2000));
                for r in scroll_start..=capped_r1 {
                    let pr = sheet.visual_to_physical_row(r);
                    total += Self::row_pixel_height(sheet, pr, zoom, self.default_row_h) as f64;
                    if total > 1_000_000.0 {
                        return 1_000_000.0;
                    }
                }
            }
        }
        total.min(1_000_000.0) as f32
    }

    /// Verilen `scroll_y` konumundaki ilk görünür kaydırılabilir satırı ve onun üst Y konumunu `O(log K)` ile döndürür.
    fn row_at_scroll_y(&self, scroll_y: f64) -> (usize, f64) {
        let scroll_y = scroll_y.max(0.0);
        if self.vis_rows_total <= self.freeze_rows {
            return (self.freeze_rows, 0.0);
        }
        let def = self.default_row_h as f64;
        if self.special_scroll_rows.is_empty() {
            let off = (scroll_y / def).floor().max(0.0) as usize;
            let vr = (self.freeze_rows + off).min(self.vis_rows_total - 1);
            return (vr, (vr - self.freeze_rows) as f64 * def);
        }

        // İlk `top_y + spec_h > scroll_y` (gizli satırlarda `spec_h == 0.0` atlanır) öğesini ikili arama ile bul!
        let pos = self.special_top_y.partition_point(|&ty| ty <= scroll_y);
        if pos > 0 {
            // `pos - 1` (ve gizli satır yığını varsa hemen gerisindeki görünür satır) içinde miyiz?
            let prev = pos - 1;
            let (spec_vr, spec_h) = self.special_scroll_rows[prev];
            let prev_top = self.special_top_y[prev];
            if spec_h > 0.0 && scroll_y < prev_top + spec_h as f64 {
                return (spec_vr, prev_top);
            }
            // `prev` özel satırından sonraki normal satır aralığı
            let cur_vr = spec_vr + 1;
            let cur_y = prev_top + spec_h as f64;
            if cur_vr >= self.vis_rows_total {
                return (self.vis_rows_total - 1, cur_y);
            }
            let off = ((scroll_y - cur_y).max(0.0) / def).floor() as usize;
            let vr = (cur_vr + off).min(self.vis_rows_total - 1);
            return (vr, cur_y + (vr - cur_vr) as f64 * def);
        }

        // `scroll_y < special_top_y[0]` → ilk özel satırdan önceki normal satır aralığı
        let off = (scroll_y / def).floor().max(0.0) as usize;
        let vr = (self.freeze_rows + off).min(self.vis_rows_total - 1);
        (vr, (vr - self.freeze_rows) as f64 * def)
    }
}

/// Özel sütun genişlikleri ve gizli sütunlar için O(log K) yatay konum hesaplayıcısı
/// (`16.384` sütuna (`A..XFD`) kadar 0 ek bellek ve mikrosaniye hızında çalışır).
pub(crate) struct ColMetrics {
    freeze_cols: usize,
    col_count: usize,
    default_col_w: f32,
    frozen_cols: Vec<(usize, f32, f32)>,
    frozen_w: f32,
    special_scroll_cols: Vec<(usize, f32)>,
    special_left_x: Vec<f64>,
    total_scrollable_w: f64,
}

impl ColMetrics {
    #[inline]
    fn col_pixel_width(sheet: &Sheet, col: usize, zoom: f32, default_col_w: f32) -> f32 {
        if sheet.is_col_hidden(col) {
            0.0
        } else if let Some(&w) = sheet.col_widths.get(col) {
            if (w - anvilgrid_core::DEFAULT_COL_WIDTH).abs() <= 0.01 {
                default_col_w
            } else {
                (w * zoom).round().max(1.0)
            }
        } else {
            default_col_w
        }
    }

    fn build(sheet: &Sheet, col_count: usize, freeze_cols: usize, zoom: f32, default_col_w: f32) -> Self {
        let mut frozen_cols = Vec::with_capacity(freeze_cols);
        let mut frozen_w = 0.0_f32;
        for fc in 0..freeze_cols.min(col_count) {
            let cw = Self::col_pixel_width(sheet, fc, zoom, default_col_w);
            if cw > 0.0 {
                frozen_cols.push((fc, frozen_w, cw));
                frozen_w += cw;
            }
        }

        let mut special_scroll_cols: Vec<(usize, f32)> = Vec::new();
        let mut indices: Vec<usize> = Vec::new();
        for (c, &w) in sheet.col_widths.iter().enumerate() {
            if c >= freeze_cols && c < col_count && (w - anvilgrid_core::DEFAULT_COL_WIDTH).abs() > 0.01 {
                indices.push(c);
            }
        }
        for &hc in &sheet.hidden_cols {
            if hc >= freeze_cols && hc < col_count {
                indices.push(hc);
            }
        }
        if !indices.is_empty() {
            indices.sort_unstable();
            indices.dedup();
            for c in indices {
                let cw = Self::col_pixel_width(sheet, c, zoom, default_col_w);
                if (cw - default_col_w).abs() > 0.01 {
                    special_scroll_cols.push((c, cw));
                }
            }
        }

        let def = default_col_w as f64;
        let mut special_left_x = Vec::with_capacity(special_scroll_cols.len());
        let mut cum_delta = 0.0_f64;
        for &(c, cw) in &special_scroll_cols {
            let left = ((c - freeze_cols) as f64 * def + cum_delta).max(0.0);
            special_left_x.push(left);
            cum_delta += cw as f64 - def;
        }

        let total_scrollable_w =
            (col_count.saturating_sub(freeze_cols) as f64 * def + cum_delta).max(0.0);

        Self {
            freeze_cols,
            col_count,
            default_col_w,
            frozen_cols,
            frozen_w,
            special_scroll_cols,
            special_left_x,
            total_scrollable_w,
        }
    }

    #[inline]
    fn total_content_w(&self) -> f64 {
        self.frozen_w as f64 + self.total_scrollable_w
    }

    fn col_at_scroll_x(&self, scroll_x: f64) -> (usize, f64) {
        let scroll_x = scroll_x.max(0.0);
        if self.col_count <= self.freeze_cols {
            return (self.freeze_cols, 0.0);
        }
        let def = self.default_col_w as f64;
        if self.special_scroll_cols.is_empty() {
            let off = (scroll_x / def).floor().max(0.0) as usize;
            let c = (self.freeze_cols + off).min(self.col_count - 1);
            return (c, (c - self.freeze_cols) as f64 * def);
        }

        let pos = self.special_left_x.partition_point(|&lx| lx <= scroll_x);
        if pos > 0 {
            let prev = pos - 1;
            let (spec_c, spec_w) = self.special_scroll_cols[prev];
            let prev_left = self.special_left_x[prev];
            if spec_w > 0.0 && scroll_x < prev_left + spec_w as f64 {
                return (spec_c, prev_left);
            }
            let cur_c = spec_c + 1;
            let cur_x = prev_left + spec_w as f64;
            if cur_c >= self.col_count {
                return (self.col_count - 1, cur_x);
            }
            let off = ((scroll_x - cur_x).max(0.0) / def).floor() as usize;
            let c = (cur_c + off).min(self.col_count - 1);
            return (c, cur_x + (c - cur_c) as f64 * def);
        }

        let off = (scroll_x / def).floor().max(0.0) as usize;
        let c = (self.freeze_cols + off).min(self.col_count - 1);
        (c, (c - self.freeze_cols) as f64 * def)
    }
}

use crate::context_menu::{collect_column_pick_list, ContextMenuTarget};
use crate::filter_popup::open_filter_popup;
use crate::state::{AppState, CellCoord, FloatingObjId};
use crate::theme::{bold_font, regular_font, ExcelPalette};

const ROW_HEADER_W: f32 = 56.0;
const COL_HEADER_H: f32 = 24.0;
const SCROLLBAR_THICKNESS: f32 = 13.0;
/// Excel standart maksimum sanal sayfa sınırları (`1.048.576` satır × `16.384` sütun `A..XFD`).
pub const EXCEL_MAX_ROWS: usize = 1_048_576;
pub const EXCEL_MAX_COLS: usize = 16_384;
/// Boş çalışma sayfası için ilk sanal ufuk (0 ekstra veri belleği ile tüm geniş monitörleri %50 zoom'da dahi tamamen doldurur).
pub const BASE_VIRTUAL_ROWS: usize = 1_000;
pub const BASE_VIRTUAL_COLS: usize = 64;

/// Hücre ve satır içi düzenleyici yazı tipini zoom oranıyla orantılı (`5.5..=96.0 px`) ölçekler.
#[inline]
pub fn scaled_cell_font_px(base_pt: f32, zoom: f32) -> f32 {
    ((base_pt * zoom * 2.0).round() * 0.5).clamp(5.5, 96.0)
}

/// Satır/sütun başlığı yazı tipini zoom oranıyla orantılı (`5.5..=96.0 px`) ölçekler.
#[inline]
pub fn scaled_header_font_px(zoom: f32) -> f32 {
    ((11.0 * zoom * 2.0).round() * 0.5).clamp(5.5, 96.0)
}

pub fn draw_spreadsheet_grid(ui: &mut Ui, state: &mut AppState) {
    draw_spreadsheet_grid_pane(ui, state, true);
}

pub fn draw_spreadsheet_grid_pane(ui: &mut Ui, state: &mut AppState, handle_keyboard: bool) {
    let avail = ui.available_rect_before_wrap();
    if avail.width() < 60.0 || avail.height() < 60.0 {
        return;
    }

    let pal = state.palette();
    let zoom = state.zoom;
    let row_h = (DEFAULT_ROW_HEIGHT * zoom).round();
    let row_header_w = if state.show_headers {
        (ROW_HEADER_W * zoom).round()
    } else {
        0.0
    };
    let col_header_h = if state.show_headers {
        (COL_HEADER_H * zoom).round()
    } else {
        0.0
    };

    let grid_outer = Rect::from_min_max(
        avail.min,
        Pos2::new(
            avail.max.x - SCROLLBAR_THICKNESS,
            avail.max.y - SCROLLBAR_THICKNESS,
        ),
    );
    let cells_rect = Rect::from_min_max(
        Pos2::new(grid_outer.min.x + row_header_w, grid_outer.min.y + col_header_h),
        grid_outer.max,
    );
    state.last_cells_rect = Some(cells_rect);
    state.last_grid_avail_rect = Some(avail);

    let default_col_w = (anvilgrid_core::DEFAULT_COL_WIDTH * zoom).round().max(1.0);
    let vp_cols_needed = ((cells_rect.width() / default_col_w).ceil() as usize) + 8;
    let vp_rows_needed = ((cells_rect.height() / row_h.max(1.0)).ceil() as usize) + 16;

    // Tam satır / tam sütun / Ctrl+A seçiminde `focus` ufkun kendisini yapay olarak şişirmesin
    let sel_max_r = if state.is_select_all {
        0
    } else if state.is_full_col_selection {
        state.selection.anchor.row
    } else {
        state.selection.anchor.row.max(state.selection.focus.row)
    };
    let sel_max_c = if state.is_select_all {
        0
    } else if state.is_full_row_selection {
        state.selection.anchor.col
    } else {
        state.selection.anchor.col.max(state.selection.focus.col)
    };
    let scroll_right_c =
        ((state.scroll_x + cells_rect.width() as f64) / default_col_w as f64).ceil() as usize + 2;
    let scroll_bot_r =
        ((state.scroll_y + cells_rect.height() as f64) / row_h.max(1.0) as f64).ceil() as usize + 2;

    let (vis_rows_total, col_count, filter_enabled, header_row, has_active_filter, freeze_rows, freeze_cols) = {
        let sheet = state.wb.active_sheet();
        let has_filter = sheet.filter.has_active_rules();

        // Sütunlar her zaman görünür alanı doldurur ve kaydırdıkça/gezdikçe XFD (16.384)'e kadar pürüzsüz büyür (0 ekstra RAM!)
        // Yan yana görünümde sağ bölmenin ufku `draw_side_by_side_sheets` tarafından bağımsız olarak takas edilir.
        let base_c = sheet
            .col_count()
            .max(BASE_VIRTUAL_COLS)
            .max(vp_cols_needed)
            .max(sel_max_c.saturating_add(26));
        let mut v_cols = state.virtual_col_horizon.max(base_c);
        if scroll_right_c.saturating_add(16) >= v_cols {
            v_cols = v_cols.max(scroll_right_c.saturating_add(32));
        }
        v_cols = v_cols.min(EXCEL_MAX_COLS);
        state.virtual_col_horizon = v_cols;

        // Satırlar: aktif AutoFilter varsa yalnızca eşleşen görünür satırlar (G06);
        // aksi halde 1.048.576 satıra kadar sanal olarak büyür (0 ekstra veri belleği!)
        let vr = if has_filter {
            sheet.filter.visible_row_count(sheet.row_count).max(1)
        } else {
            let base_r = sheet
                .row_count
                .max(BASE_VIRTUAL_ROWS)
                .max(vp_rows_needed)
                .max(sel_max_r.saturating_add(200));
            let mut v_rows = state.virtual_row_horizon.max(base_r);
            if scroll_bot_r.saturating_add(100) >= v_rows {
                v_rows = v_rows.max(scroll_bot_r.saturating_add(500));
            }
            v_rows = v_rows.min(EXCEL_MAX_ROWS);
            state.virtual_row_horizon = v_rows;
            v_rows
        };

        (
            vr,
            v_cols,
            sheet.filter.enabled,
            sheet.filter.header_row,
            has_filter,
            sheet.freeze_rows.min(200).min(vr.saturating_sub(1)),
            sheet.freeze_cols.min(50).min(v_cols.saturating_sub(1)),
        )
    };

    // 64-bit sanal kaydırma sınırları ve önbellekli RowMetrics (O(log K), 0 tahsis sabit karede!)
    let rm_key = {
        let sh = state.wb.active_sheet();
        (
            state.wb.active_sheet,
            sh.layout_revision,
            sh.filter_revision,
            zoom.to_bits(),
            freeze_rows,
            vis_rows_total,
        )
    };
    let row_metrics_arc = if let Some((k, ref arc)) = state.cached_row_metrics {
        if k == rm_key {
            std::sync::Arc::clone(arc)
        } else {
            let built = std::sync::Arc::new(RowMetrics::build(
                state.wb.active_sheet(),
                vis_rows_total,
                freeze_rows,
                zoom,
                row_h,
            ));
            state.cached_row_metrics = Some((rm_key, std::sync::Arc::clone(&built)));
            built
        }
    } else {
        let built = std::sync::Arc::new(RowMetrics::build(
            state.wb.active_sheet(),
            vis_rows_total,
            freeze_rows,
            zoom,
            row_h,
        ));
        state.cached_row_metrics = Some((rm_key, std::sync::Arc::clone(&built)));
        built
    };
    let row_metrics: &RowMetrics = &row_metrics_arc;
    let total_content_h = row_metrics.total_content_h();
    let col_metrics = ColMetrics::build(
        state.wb.active_sheet(),
        col_count,
        freeze_cols,
        zoom,
        default_col_w,
    );
    let frozen_w = col_metrics.frozen_w;
    let total_scrollable_w = col_metrics.total_scrollable_w;
    let total_content_w = col_metrics.total_content_w();

    let scrollable_viewport_h = (cells_rect.height() - row_metrics.frozen_h).max(1.0) as f64;
    let scrollable_viewport_w = (cells_rect.width() - frozen_w).max(1.0) as f64;
    let max_scroll_y = (row_metrics.total_scrollable_h - scrollable_viewport_h).max(0.0);
    let max_scroll_x = (total_scrollable_w - scrollable_viewport_w).max(0.0);
    state.scroll_y = state.scroll_y.clamp(0.0, max_scroll_y);
    state.scroll_x = state.scroll_x.clamp(0.0, max_scroll_x);

    let response = ui.allocate_rect(grid_outer, Sense::click_and_drag());

    // Fare tekerleği ile kaydırma + Ctrl+Tekerlek ile yakınlaştırma/uzaklaştırma (%50 - %250)
    // ÖNEMLİ: `egui::InputState::zoom_delta()` pürüzsüz kaydırma animasyonu boyunca ~25 kare tekrar tetiklenir
    // ve tek çentikte %250'ye zıplatır! Bu yüzden doğrudan ham `Event::MouseWheel` / `Event::Zoom` olayları okunur.
    if handle_keyboard && !state.any_modal_open() {
        let hovered = response.hovered();
        let (line_step, point_step, pinch_factor, ctrl_down) = ui.input(|i| {
            let ctrl = i.modifiers.ctrl || i.modifiers.command;
            let mut l_step = 0.0_f32;
            let mut p_step = 0.0_f32;
            let mut pinch: Option<f32> = None;
            if hovered {
                for ev in &i.events {
                    match ev {
                        egui::Event::MouseWheel { unit, delta, modifiers }
                            if ctrl || modifiers.ctrl || modifiers.command =>
                        {
                            if delta.y.abs() > 0.001 {
                                match unit {
                                    egui::MouseWheelUnit::Line | egui::MouseWheelUnit::Page => {
                                        l_step += delta.y.signum() * 0.10;
                                    }
                                    egui::MouseWheelUnit::Point => {
                                        p_step += (delta.y / 120.0).clamp(-0.15, 0.15);
                                    }
                                }
                            }
                        }
                        egui::Event::Zoom(f) if (*f - 1.0).abs() > 0.001 => {
                            pinch = Some(pinch.unwrap_or(1.0) * *f);
                        }
                        _ => {}
                    }
                }
            }
            (l_step, p_step, pinch, ctrl)
        });
        if line_step.abs() > 0.0001 {
            state.zoom = (((state.zoom + line_step) * 20.0).round() / 20.0).clamp(0.5, 2.5);
        } else if point_step.abs() > 0.0001 {
            // Dokunmatik yüzey (Point) küçük artışları kare bazında yuvarlanmadan pürüzsüz birikir
            state.zoom = (state.zoom + point_step).clamp(0.5, 2.5);
        } else if let Some(pf) = pinch_factor {
            state.zoom = (state.zoom * pf).clamp(0.5, 2.5);
        } else if ctrl_down && !ui.ctx().wants_keyboard_input() {
            // Ctrl+Wheel ile yakınlaştırma yapılır; Ctrl+0 standart Sütun Gizle, Ctrl+- Sil kısayoludur.
            if ui.input(|i| i.modifiers.alt && i.key_pressed(egui::Key::Num0)) {
                state.zoom = 1.0;
            }
        }
    }
    if response.hovered() {
        let (scroll_delta, modifiers, has_zoom_ev) = ui.input(|i| {
            let hz = i.events.iter().any(|e| {
                matches!(e, egui::Event::Zoom(f) if (*f - 1.0).abs() > 0.001)
                    || matches!(e, egui::Event::MouseWheel { modifiers, .. } if modifiers.ctrl || modifiers.command)
            });
            (i.smooth_scroll_delta, i.modifiers, hz)
        });
        if modifiers.ctrl || modifiers.command || has_zoom_ev {
            // Yakınlaştırma sırasında tablo dikey kaymaz!
        } else if modifiers.shift {
            state.scroll_x = (state.scroll_x - (scroll_delta.y + scroll_delta.x) as f64 * 1.5)
                .clamp(0.0, max_scroll_x);
        } else {
            if scroll_delta.y.abs() > 0.0 {
                state.scroll_y =
                    (state.scroll_y - scroll_delta.y as f64 * 1.6).clamp(0.0, max_scroll_y);
            }
            if scroll_delta.x.abs() > 0.0 {
                state.scroll_x =
                    (state.scroll_x - scroll_delta.x as f64 * 1.5).clamp(0.0, max_scroll_x);
            }
        }
    }

    // Görünür sütunları O(log K) ColMetrics ile hesapla (önce dondurulmuş sütunlar, sonra kaydırılabilir görünür pencere!)
    let mut visible_cols: Vec<(usize, f32, f32)> = Vec::with_capacity(vp_cols_needed.min(128));
    for &(fc, rel_x, cw) in &col_metrics.frozen_cols {
        let sx = (cells_rect.min.x + rel_x).round();
        if sx > cells_rect.max.x {
            break;
        }
        visible_cols.push((fc, sx, cw));
    }
    {
        let sheet = state.wb.active_sheet();
        let (mut c, first_col_x) = col_metrics.col_at_scroll_x(state.scroll_x);
        let mut cur_x = cells_rect.min.x + frozen_w + (first_col_x - state.scroll_x) as f32;
        let scroll_left_x = cells_rect.min.x + frozen_w;
        let max_emitted = vp_cols_needed + 64;
        let mut emitted = 0usize;
        while c < col_count && cur_x <= cells_rect.max.x && emitted < max_emitted {
            let cw = ColMetrics::col_pixel_width(sheet, c, zoom, default_col_w);
            if cw > 0.0 {
                let sx = cur_x.round();
                if sx + cw >= scroll_left_x {
                    visible_cols.push((c, sx, cw));
                    emitted += 1;
                }
                cur_x += cw;
            }
            c += 1;
        }
    }

    // Görünür satırları kesin `(görsel_satır, ekran_y, satır_yüksekliği_px)` olarak hesapla
    let frozen_h = row_metrics.frozen_h;
    let visible_row_slots = ((cells_rect.height() / row_h).ceil() as usize) + 4;
    let mut visible_rows_layout: Vec<(usize, f32, f32)> = Vec::with_capacity(visible_row_slots + 2);
    for &(fr, rel_y, rh) in &row_metrics.frozen_rows {
        let sy = (cells_rect.min.y + rel_y).round();
        if sy > cells_rect.max.y {
            break;
        }
        visible_rows_layout.push((fr, sy, rh));
    }
    {
        let sheet = state.wb.active_sheet();
        let (mut vr, first_row_y) = row_metrics.row_at_scroll_y(state.scroll_y);
        let mut cur_y = cells_rect.min.y + frozen_h + (first_row_y - state.scroll_y) as f32;
        let scroll_top_y = cells_rect.min.y + frozen_h;
        let max_emitted = visible_row_slots + 64;
        let mut emitted = 0usize;
        while vr < vis_rows_total && cur_y <= cells_rect.max.y && emitted < max_emitted {
            let pr = sheet.visual_to_physical_row(vr);
            let rh = RowMetrics::row_pixel_height(sheet, pr, zoom, row_h);
            if rh > 0.0 {
                let sy = cur_y.round();
                if sy + rh >= scroll_top_y {
                    visible_rows_layout.push((vr, sy, rh));
                    emitted += 1;
                }
                cur_y += rh;
            }
            vr += 1;
        }
    }

    // Yüzen resim/grafik etkileşimi varsa hücre seçiminden önce yakala!
    let floating_consumed_pointer = handle_floating_objects_pointer(
        ui,
        state,
        cells_rect,
        zoom,
        row_h,
        &row_metrics,
        frozen_w,
        freeze_cols,
    );

    if !floating_consumed_pointer {
        handle_grid_pointer(
            ui,
            &response,
            state,
            grid_outer,
            cells_rect,
            row_header_w,
            col_header_h,
            row_h,
            zoom,
            filter_enabled,
            header_row,
            &row_metrics,
            frozen_w,
            freeze_cols,
            &visible_cols,
            &visible_rows_layout,
            vis_rows_total,
            col_count,
            max_scroll_y,
            max_scroll_x,
        );
    }

    if handle_keyboard {
        handle_grid_keyboard(
            ui,
            state,
            cells_rect,
            row_h,
            zoom,
            &row_metrics,
            frozen_w,
            freeze_cols,
            vis_rows_total,
            col_count,
            max_scroll_y,
            max_scroll_x,
        );
    }

    if !state.side_by_side_in_right_draw {
        state.last_visible_col_max = visible_cols.iter().map(|&(c, _, _)| c).max().unwrap_or(0);
        state.last_visible_row_max = visible_rows_layout.iter().map(|&(vr, _, _)| vr).max().unwrap_or(0);
    }

    // ===================== ÇİZİM (KESKİN TAM PİKSEL) =====================
    // Tüm `avail` alanını önce tema kaydırma çubuğu rengiyle boya → 0 siyah OpenGL köşe artifaktı!
    let avail_painter = ui.painter_at(avail);
    avail_painter.rect_filled(avail, 0.0, pal.scrollbar_track);

    let painter = ui.painter_at(grid_outer);
    painter.rect_filled(grid_outer, 0.0, pal.grid_bg);

    let (sel_r0, sel_r1, sel_c0, sel_c1) = state.selection.normalized();
    let hdr_font_px = scaled_header_font_px(zoom);
    let font_header = regular_font(hdr_font_px);
    let font_header_bold = bold_font(hdr_font_px);

    // 1. Hücreleri çiz (tüm sistem/Office fontları lazy-load ile, önbellekli koşullu biçimlendirme, birleştirilmiş hücreler, notlar ve 4 kenarlı özel kenarlıklar!)
    let active_s_idx = state.wb.active_sheet;
    let cf_cache = state.get_or_build_cf_cache(active_s_idx);
    let cf_formula_rules: Vec<(usize, String, anvilgrid_formula::PreparedCfFormula)> = state
        .wb
        .active_sheet()
        .cond_formats
        .iter()
        .enumerate()
        .filter_map(|(idx, r)| match &r.kind {
            anvilgrid_core::CondFormatKind::Formula(raw) => {
                let norm = anvilgrid_formula::normalize_cf_formula(raw);
                if norm.is_empty() {
                    None
                } else {
                    let prep = anvilgrid_formula::PreparedCfFormula::new(&norm, r.r0, r.c0);
                    Some((idx, norm, prep))
                }
            }
            _ => None,
        })
        .collect();
    // Formül tabanlı CF sonuçlarını `data_revision` + `formula_version` bazlı önbellekten çek (her karede yeniden parse/eval SIFIR!)
    let (cf_formula_key, mut cf_formula_map) = if !cf_formula_rules.is_empty() {
        use std::hash::{Hash, Hasher};
        let sh = &state.wb.sheets[active_s_idx];
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for &(idx, ref norm, _) in &cf_formula_rules {
            idx.hash(&mut h);
            norm.hash(&mut h);
            sh.cond_formats[idx].r0.hash(&mut h);
            sh.cond_formats[idx].r1.hash(&mut h);
            sh.cond_formats[idx].c0.hash(&mut h);
            sh.cond_formats[idx].c1.hash(&mut h);
        }
        let key = (
            active_s_idx,
            sh.data_revision,
            state.wb.formula_version,
            cf_formula_rules.len(),
            h.finish(),
        );
        let map = match state.cached_cf_formula.take() {
            Some((k, m)) if k == key => m,
            _ => anvilgrid_core::AHashMap::new(),
        };
        (Some(key), map)
    } else {
        (None, anvilgrid_core::AHashMap::new())
    };
    let mut cf_formula_misses: u64 = 0;
    let hover_pos = ui.input(|i| i.pointer.hover_pos());
    let mut hovered_comment: Option<(Pos2, String)> = None;
    let mut hovered_cf_desc: Option<String> = None;
    let cell_painter = ui.painter_at(cells_rect);
    // 4-kadranlı dondurma kırpma alanları (kaydırılan hücreler asla dondurulmuş satır/sütunların üstüne taşmaz!)
    let frozen_split_x = (cells_rect.min.x + frozen_w).min(cells_rect.max.x);
    let frozen_split_y = (cells_rect.min.y + frozen_h).min(cells_rect.max.y);
    let painter_tl = ui.painter_at(Rect::from_min_max(
        cells_rect.min,
        Pos2::new(frozen_split_x, frozen_split_y),
    ));
    let painter_tr = ui.painter_at(Rect::from_min_max(
        Pos2::new(frozen_split_x, cells_rect.min.y),
        Pos2::new(cells_rect.max.x, frozen_split_y),
    ));
    let painter_bl = ui.painter_at(Rect::from_min_max(
        Pos2::new(cells_rect.min.x, frozen_split_y),
        Pos2::new(frozen_split_x, cells_rect.max.y),
    ));
    let painter_br = ui.painter_at(Rect::from_min_max(
        Pos2::new(frozen_split_x, frozen_split_y),
        cells_rect.max,
    ));
    let mut text_buf = String::with_capacity(64);
    let mut cf_buf = String::with_capacity(64);
    let mut drawn_merges: std::collections::HashSet<(u32, u32)> = std::collections::HashSet::new();

    for &(vr, sy, rh) in &visible_rows_layout {
        let phys_row = state.wb.active_sheet().filter.physical_row(vr);
        let is_header_row = filter_enabled && phys_row == Some(header_row);

        for &(c, sx, cw) in &visible_cols {
            let row_painter = match (vr < freeze_rows, c < freeze_cols) {
                (true, true) => &painter_tl,
                (true, false) => &painter_tr,
                (false, true) => &painter_bl,
                (false, false) => &painter_br,
            };
            let mut rect = Rect::from_min_size(Pos2::new(sx, sy), Vec2::new(cw, rh));
            let mut is_merged_origin = false;
            let mut eff_pr = phys_row;
            let mut eff_c = c;
            if let Some(pr) = phys_row {
                let sheet = state.wb.active_sheet();
                if let Some((mr0, mc0, mr1, mc1)) = sheet.find_merge(pr, c) {
                    if !drawn_merges.insert((mr0, mc0)) {
                        // Birleştirilmiş alan bu karede zaten çizildi
                        continue;
                    }
                    let (mr0, mc0, mr1, mc1) = (mr0 as usize, mc0 as usize, mr1 as usize, mc1 as usize);
                    is_merged_origin = true;
                    eff_pr = Some(mr0);
                    eff_c = mc0;
                    // Ana hücre (mr0, mc0) ekran dışına kaydırılmış olsa bile görünür parçayı O(log K) konumda çiz!
                    let off_x = (col_scroll_x_offset(sheet, 0, c, zoom)
                        - col_scroll_x_offset(sheet, 0, mc0, zoom))
                    .max(0.0)
                    .min(1_000_000.0) as f32;
                    let off_y: f32 = if !sheet.filter.has_active_rules() && pr > mr0 {
                        row_metrics.span_height_px(sheet, mr0, pr - 1, zoom)
                    } else {
                        0.0
                    };
                    let merged_w = (col_scroll_x_offset(sheet, 0, mc1.saturating_add(1), zoom)
                        - col_scroll_x_offset(sheet, 0, mc0, zoom))
                    .max(cw as f64)
                    .min(1_000_000.0) as f32;
                    let merged_h = row_metrics.span_height_px(sheet, mr0, mr1, zoom);
                    rect = Rect::from_min_size(
                        Pos2::new(sx - off_x, sy - off_y),
                        Vec2::new(merged_w, merged_h.max(rh)),
                    );
                }
            }
            let mut bg = pal.grid_bg;
            let mut fg = pal.text_primary;
            let mut h_align = HAlign::General;
            let mut v_align = VAlign::Center;
            let mut font_name = "Segoe UI".to_string();
            let mut font_size: u8 = 11;
            let mut is_bold = false;
            let mut is_italic = false;
            let mut is_underline = false;
            let mut is_strike = false;
            let mut wrap_text = false;
            let mut borders = CellBorders::default();
            let mut data_bar: Option<(f32, Color32)> = None;
            let mut icon_arrow: Option<i8> = None;
            let mut cell_cf_vis = anvilgrid_core::CondFormatVisual::default();

            if let Some(pr) = eff_pr {
                let sheet = state.wb.active_sheet();
                let sid = sheet.get_style_id(pr, eff_c);
                if sid != 0 {
                    let st = state.wb.style_table.get(sid);
                    if let Some(bgc) = st.bg_color {
                        bg = Color32::from_rgb(bgc.r, bgc.g, bgc.b);
                        let lum = 0.299 * bgc.r as f32 + 0.587 * bgc.g as f32 + 0.114 * bgc.b as f32;
                        fg = if lum > 140.0 {
                            Color32::from_rgb(24, 24, 24)
                        } else {
                            Color32::WHITE
                        };
                    }
                    if let Some(fgc) = st.font_color {
                        let f_lum = 0.299 * fgc.r as f32 + 0.587 * fgc.g as f32 + 0.114 * fgc.b as f32;
                        // Dolgusuz hücrelerde koyu temada düşük parlaklıklı yazıları okunaklı tona uyarla
                        if st.bg_color.is_none() && pal.dark && f_lum < 95.0 {
                            let spread = fgc.r.max(fgc.g).max(fgc.b) - fgc.r.min(fgc.g).min(fgc.b);
                            if spread <= 20 {
                                fg = pal.text_primary;
                            } else {
                                let target = Color32::from_rgb(226, 238, 255);
                                let t = 0.58_f32;
                                fg = Color32::from_rgb(
                                    (fgc.r as f32 * (1.0 - t) + target.r() as f32 * t).round() as u8,
                                    (fgc.g as f32 * (1.0 - t) + target.g() as f32 * t).round() as u8,
                                    (fgc.b as f32 * (1.0 - t) + target.b() as f32 * t).round() as u8,
                                );
                            }
                        } else if st.bg_color.is_none() && !pal.dark && f_lum > 225.0 {
                            fg = pal.text_primary;
                        } else {
                            fg = Color32::from_rgb(fgc.r, fgc.g, fgc.b);
                        }
                    }
                    h_align = st.h_align;
                    v_align = st.v_align;
                    font_name = st.font_name.clone();
                    font_size = st.font_size;
                    is_bold = st.bold;
                    is_italic = st.italic;
                    is_underline = st.underline;
                    is_strike = st.strikethrough;
                    wrap_text = st.wrap_text;
                    borders = st.borders;
                }

                // Koşullu Biçimlendirme kurallarını uygula (Dolgu / Yazı Rengi / Veri Çubuğu / 3-Renkli Ölçek)
                if let Some(ref cache) = cf_cache {
                    let num_val = sheet.columns.get(eff_c).and_then(|col| col.get_numeric(pr));
                    sheet.format_cell_into(
                        pr,
                        eff_c,
                        &state.wb.string_pool,
                        &state.wb.style_table,
                        &mut cf_buf,
                    );
                    let mut vis = cache.evaluate_cell(sheet, pr, eff_c, num_val, &cf_buf);
                    if !cf_formula_rules.is_empty() {
                        let s_idx_cf = state.wb.active_sheet;
                        for &(r_idx, _, ref prep) in &cf_formula_rules {
                            let rule = &sheet.cond_formats[r_idx];
                            if rule.contains(pr, eff_c) {
                                let matched = if let Some(&cached_res) =
                                    cf_formula_map.get(&(r_idx, pr, eff_c))
                                {
                                    cached_res
                                } else {
                                    cf_formula_misses += 1;
                                    let res = prep.eval_at(&state.wb, s_idx_cf, pr, eff_c);
                                    if cf_formula_map.len() < 65_536 {
                                        cf_formula_map.insert((r_idx, pr, eff_c), res);
                                    }
                                    res
                                };
                                if matched {
                                    if r_idx < 32 {
                                        vis.matched_mask |= 1u32 << r_idx;
                                    }
                                    if rule.fill_color.is_some() {
                                        vis.bg_color = rule.fill_color;
                                    }
                                    if rule.text_color.is_some() {
                                        vis.text_color = rule.text_color;
                                    }
                                }
                            }
                        }
                    }
                    cell_cf_vis = vis;
                    if let Some(bgc) = vis.bg_color {
                        bg = Color32::from_rgb(bgc.r, bgc.g, bgc.b);
                        let lum = 0.299 * bgc.r as f32 + 0.587 * bgc.g as f32 + 0.114 * bgc.b as f32;
                        fg = if lum > 140.0 {
                            Color32::from_rgb(24, 24, 24)
                        } else {
                            Color32::WHITE
                        };
                    }
                    if let Some(fgc) = vis.text_color {
                        fg = Color32::from_rgb(fgc.r, fgc.g, fgc.b);
                    }
                    if let Some((frac, dbc)) = vis.data_bar {
                        data_bar = Some((
                            frac,
                            Color32::from_rgba_unmultiplied(dbc.r, dbc.g, dbc.b, 125),
                        ));
                    }
                    if vis.icon_arrow.is_some() {
                        icon_arrow = vis.icon_arrow;
                    }
                }
            }

            if bg != pal.grid_bg || is_merged_origin {
                row_painter.rect_filled(rect, 0.0, bg);
            }

            // Aktif Satır & Sütun Çapraz Odak Vurgusu (~%6 yumuşak zümrüt ton — hücre dolgusunu ve sınırları asla örtmez!)
            if state.highlight_active_crosshair {
                let anchor_r = state.selection.anchor.row;
                let anchor_c = state.selection.anchor.col;
                if (vr == anchor_r || c == anchor_c) && !(vr == anchor_r && c == anchor_c) {
                    let tint = if pal.dark {
                        Color32::from_rgba_unmultiplied(16, 185, 129, 16)
                    } else {
                        Color32::from_rgba_unmultiplied(16, 185, 129, 15)
                    };
                    row_painter.rect_filled(rect, 0.0, tint);
                }
            }

            if let Some((frac, bar_col)) = data_bar {
                let bar_w = ((rect.width() - 4.0) * frac).max(2.0);
                let bar_rect = Rect::from_min_size(
                    Pos2::new(rect.min.x + 2.0, rect.min.y + 2.0),
                    Vec2::new(bar_w, (rect.height() - 4.0).max(2.0)),
                );
                row_painter.rect_filled(bar_rect, 2.0, bar_col);
            }

            // 3'lü Ok Simge Kümesi (Yeşil ▲ / Kehribar ▶ / Kırmızı ▼)
            if let Some(dir) = icon_arrow {
                let ic = Pos2::new(rect.min.x + 9.0, rect.center().y);
                let (pts, col) = if dir > 0 {
                    (
                        vec![
                            Pos2::new(ic.x, ic.y - 4.0),
                            Pos2::new(ic.x + 4.2, ic.y + 3.5),
                            Pos2::new(ic.x - 4.2, ic.y + 3.5),
                        ],
                        Color32::from_rgb(22, 163, 74),
                    )
                } else if dir == 0 {
                    (
                        vec![
                            Pos2::new(ic.x + 4.2, ic.y),
                            Pos2::new(ic.x - 3.5, ic.y - 4.0),
                            Pos2::new(ic.x - 3.5, ic.y + 4.0),
                        ],
                        Color32::from_rgb(217, 119, 6),
                    )
                } else {
                    (
                        vec![
                            Pos2::new(ic.x, ic.y + 4.0),
                            Pos2::new(ic.x + 4.2, ic.y - 3.5),
                            Pos2::new(ic.x - 4.2, ic.y - 3.5),
                        ],
                        Color32::from_rgb(220, 38, 38),
                    )
                };
                row_painter.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
            }

            // Hücre İçi Mini Grafik (Sparkline — Çizgi / Sütun / Kazanç-Kayıp)
            if let Some(pr) = eff_pr {
                let sheet_sp = state.wb.active_sheet();
                if !sheet_sp.sparklines.is_empty() {
                    if let Some(sp) = sheet_sp
                        .sparklines
                        .iter()
                        .find(|s| s.target_row == pr && s.target_col == eff_c)
                    {
                        paint_cell_sparkline(&row_painter, rect, sheet_sp, sp);
                    }
                }
            }

            let in_extra_row = state.selected_extra_rows.contains(&vr);
            let in_extra_col = state.selected_extra_cols.contains(&c);
            if in_extra_row
                || in_extra_col
                || (vr >= sel_r0 && vr <= sel_r1 && c >= sel_c0 && c <= sel_c1)
            {
                if in_extra_row
                    || in_extra_col
                    || !(vr == state.selection.anchor.row && c == state.selection.anchor.col)
                {
                    row_painter.rect_filled(rect, 0.0, pal.selection_fill);
                }
            }

            if state.show_gridlines {
                row_painter.line_segment(
                    [rect.right_top(), rect.right_bottom()],
                    Stroke::new(1.0_f32, pal.grid_line),
                );
                row_painter.line_segment(
                    [rect.left_bottom(), rect.right_bottom()],
                    Stroke::new(1.0_f32, pal.grid_line),
                );
            }

            if borders.any() {
                let bcol = borders
                    .color
                    .map(|c| Color32::from_rgb(c.r, c.g, c.b))
                    .unwrap_or_else(|| {
                        if pal.dark {
                            Color32::from_rgb(225, 225, 225)
                        } else {
                            Color32::from_rgb(20, 20, 20)
                        }
                    });
                paint_cell_border_side(row_painter, rect.left_top(), rect.right_top(), borders.top, bcol, true);
                paint_cell_border_side(row_painter, rect.left_bottom(), rect.right_bottom(), borders.bottom, bcol, true);
                paint_cell_border_side(row_painter, rect.left_top(), rect.left_bottom(), borders.left, bcol, false);
                paint_cell_border_side(row_painter, rect.right_top(), rect.right_bottom(), borders.right, bcol, false);
            }

            if let Some(pr) = eff_pr {
                let (has_text, is_num, is_err) = {
                    let sheet = state.wb.active_sheet();
                    if state.show_formulas {
                        if let Some(f) = sheet.formulas.get(&(pr as u32, eff_c as u32)) {
                            text_buf.clear();
                            text_buf.push_str(&anvilgrid_formula::format_formula_for_display(
                                f,
                                state.turkish_formulas,
                            ));
                            (true, false, false)
                        } else if eff_c < sheet.col_count() && pr < sheet.row_count {
                            sheet.format_cell_into(
                                pr,
                                eff_c,
                                &state.wb.string_pool,
                                &state.wb.style_table,
                                &mut text_buf,
                            );
                            let err = text_buf.starts_with('#');
                            (!text_buf.is_empty(), sheet.columns[eff_c].get_numeric(pr).is_some(), err)
                        } else {
                            text_buf.clear();
                            (false, false, false)
                        }
                    } else if eff_c < sheet.col_count() && pr < sheet.row_count {
                        sheet.format_cell_into(
                            pr,
                            eff_c,
                            &state.wb.string_pool,
                            &state.wb.style_table,
                            &mut text_buf,
                        );
                        let err = text_buf.starts_with('#')
                            && matches!(
                                text_buf.as_str(),
                                "#DIV/0!" | "#VALUE!" | "#REF!" | "#NAME?" | "#N/A" | "#NUM!" | "#CYCLE!" | "#ERROR!"
                            );
                        (!text_buf.is_empty(), sheet.columns[eff_c].get_numeric(pr).is_some(), err)
                    } else {
                        text_buf.clear();
                        (false, false, false)
                    }
                };
                if is_err {
                    fg = pal.danger_red;
                } else if state.wb.active_sheet().hyperlinks.contains_key(&(pr as u32, eff_c as u32)) {
                    fg = if pal.dark {
                        Color32::from_rgb(96, 172, 255)
                    } else {
                        pal.filter_row_blue
                    };
                    is_underline = true;
                }
                if has_text {
                    let pad_x = (4.0 * zoom).max(1.5);
                    let pad_y = (1.5 * zoom).max(0.5);
                    let right_pad = if is_header_row {
                        (20.0 * zoom).max(10.0)
                    } else {
                        pad_x
                    };
                    let cy = rect.center().y;
                    let (align, pos) = match h_align {
                        HAlign::Right => (
                            Align2::RIGHT_CENTER,
                            Pos2::new((rect.max.x - right_pad).round(), cy),
                        ),
                        HAlign::Center => (
                            Align2::CENTER_CENTER,
                            Pos2::new(rect.center().x.round(), cy),
                        ),
                        HAlign::Left => (
                            Align2::LEFT_CENTER,
                            Pos2::new((rect.min.x + pad_x).round(), cy),
                        ),
                        HAlign::General => {
                            if is_num {
                                (
                                    Align2::RIGHT_CENTER,
                                    Pos2::new((rect.max.x - right_pad).round(), cy),
                                )
                            } else {
                                (
                                    Align2::LEFT_CENTER,
                                    Pos2::new((rect.min.x + pad_x).round(), cy),
                                )
                            }
                        }
                    };

                    let fid = state
                        .fonts
                        .resolve_cell_font(&font_name, is_bold, is_italic, font_size as f32 * zoom);
                    let clipped = row_painter.with_clip_rect(
                        rect.shrink2(Vec2::new((2.0 * zoom).max(0.5), (1.0 * zoom).max(0.5)))
                            .intersect(row_painter.clip_rect()),
                    );
                    let mut numeric_overflow_full: Option<String> = None;
                    let galley = if wrap_text {
                        let wrap_w = (rect.width() - right_pad - pad_x).max(12.0);
                        clipped.layout(text_buf.clone(), fid, fg, wrap_w)
                    } else if text_buf.contains('\n') {
                        clipped.layout(text_buf.clone(), fid, fg, f32::INFINITY)
                    } else if is_num && !state.show_formulas {
                        // G02: Sayısal hücrede eksi işareti veya baş basamaklar ASLA sessizce kırpılmaz!
                        let avail_w = (rect.width() - right_pad - pad_x).max(6.0);
                        let raw_g = clipped.layout_no_wrap(text_buf.clone(), fid.clone(), fg);
                        if raw_g.size().x <= avail_w {
                            raw_g
                        } else {
                            let (raw_num, is_general) = {
                                let sheet = state.wb.active_sheet();
                                let sid = sheet.get_style_id(pr, eff_c);
                                let is_gen = matches!(
                                    state.wb.style_table.get(sid).num_fmt,
                                    anvilgrid_core::NumberFormat::General
                                );
                                let rn = if eff_c < sheet.col_count() && pr < sheet.row_count {
                                    sheet.columns[eff_c].get_numeric(pr)
                                } else {
                                    None
                                };
                                (rn, is_gen)
                            };
                            let (fitted, overflowed) = fit_numeric_cell_for_width(
                                &text_buf,
                                raw_num,
                                is_general,
                                avail_w,
                                |s| clipped.layout_no_wrap(s.to_string(), fid.clone(), fg).size().x,
                            );
                            if overflowed {
                                numeric_overflow_full = Some(text_buf.clone());
                            }
                            clipped.layout_no_wrap(fitted, fid, fg)
                        }
                    } else {
                        clipped.layout_no_wrap(text_buf.clone(), fid, fg)
                    };
                    if let Some(full_val) = numeric_overflow_full {
                        if ui.rect_contains_pointer(rect) {
                            egui::show_tooltip_at_pointer(
                                ui.ctx(),
                                ui.layer_id(),
                                egui::Id::new(("num_overflow_tip", pr, eff_c)),
                                |ui| {
                                    ui.label(full_val);
                                },
                            );
                        }
                    }
                    let gsize = galley.size();
                    let text_y = if gsize.y > rect.height() - 2.0 * pad_y {
                        (rect.center().y - gsize.y * 0.5).max(rect.min.y + pad_y)
                    } else {
                        match v_align {
                            VAlign::Top => (rect.min.y + pad_y).round(),
                            VAlign::Center => (pos.y - gsize.y * 0.5).round(),
                            VAlign::Bottom => (rect.max.y - gsize.y - pad_y).round(),
                        }
                    };
                    let text_pos = match align {
                        Align2::LEFT_CENTER => Pos2::new(pos.x, text_y),
                        Align2::CENTER_CENTER => Pos2::new((pos.x - gsize.x * 0.5).round(), text_y),
                        Align2::RIGHT_CENTER => Pos2::new((pos.x - gsize.x).round(), text_y),
                        _ => Pos2::new(pos.x, text_y),
                    };
                    clipped.galley(text_pos, galley, fg);

                    if is_underline {
                        let uy = (text_pos.y + gsize.y - 1.0).round();
                        clipped.line_segment(
                            [Pos2::new(text_pos.x, uy), Pos2::new(text_pos.x + gsize.x, uy)],
                            Stroke::new(1.0_f32, fg),
                        );
                    }
                    if is_strike {
                        let sy = (text_pos.y + gsize.y * 0.52).round();
                        clipped.line_segment(
                            [Pos2::new(text_pos.x, sy), Pos2::new(text_pos.x + gsize.x, sy)],
                            Stroke::new(1.1_f32, fg),
                        );
                    }
                }
            }

            // Hücre Notu / Açıklama (sağ üst köşede MS Excel kırmızı üçgen + hover önizleme!)
            if let Some(pr) = eff_pr {
                if let Some(comment) = state.wb.active_sheet().comments.get(&(pr as u32, eff_c as u32)) {
                    let tri = vec![
                        Pos2::new(rect.max.x - 1.0, rect.min.y + 1.0),
                        Pos2::new(rect.max.x - 8.0, rect.min.y + 1.0),
                        Pos2::new(rect.max.x - 1.0, rect.min.y + 8.0),
                    ];
                    row_painter.add(egui::Shape::convex_polygon(
                        tri,
                        Color32::from_rgb(220, 48, 52),
                        Stroke::NONE,
                    ));
                    if let Some(hp) = hover_pos {
                        if rect.contains(hp) && hovered_comment.is_none() {
                            hovered_comment = Some((
                                Pos2::new(rect.max.x + 6.0, rect.min.y),
                                comment.clone(),
                            ));
                        }
                    }
                } else if let Some(link) = state.wb.active_sheet().hyperlinks.get(&(pr as u32, c as u32)) {
                    if let Some(hp) = hover_pos {
                        if rect.contains(hp) && hovered_comment.is_none() {
                            hovered_comment = Some((
                                Pos2::new(rect.min.x, rect.max.y + 4.0),
                                format!("Köprü: {} (Ctrl+Tık ile aç)", link),
                            ));
                        }
                    }
                }

                // Erişilebilir Koşullu Biçimlendirme kuralı hover açıklaması (Sayfa 38)
                if cell_cf_vis.matched_mask != 0 {
                    if let Some(hp) = hover_pos {
                        if rect.contains(hp) {
                            let sheet_cf = state.wb.active_sheet();
                            let mut cf_parts: Vec<String> = Vec::new();
                            for (r_idx, rule) in sheet_cf.cond_formats.iter().enumerate() {
                                if r_idx < 32 && (cell_cf_vis.matched_mask & (1u32 << r_idx)) != 0 {
                                    cf_parts.push(rule.accessible_description(&cell_cf_vis));
                                }
                            }
                            if !cf_parts.is_empty() {
                                let cf_txt = cf_parts.join(" | ");
                                hovered_cf_desc = Some(cf_txt.clone());
                                if let Some((_, ref mut existing)) = hovered_comment {
                                    existing.push('\n');
                                    existing.push_str(&cf_txt);
                                } else {
                                    hovered_comment = Some((
                                        Pos2::new(rect.min.x, rect.max.y + 4.0),
                                        cf_txt,
                                    ));
                                }
                            }
                        }
                    }
                }
            }

            // AutoFilter başlık düğmesi (aktif filtrede huni, sıralı sütunda ↑/↓ ok!)
            if is_header_row {
                let sheet = state.wb.active_sheet();
                let btn_size = (16.0 * zoom).round();
                let btn_rect = Rect::from_min_size(
                    Pos2::new(
                        (rect.max.x - btn_size - 2.0).round(),
                        (rect.center().y - btn_size * 0.5).round(),
                    ),
                    Vec2::splat(btn_size),
                );
                let col_filtered = sheet.filter.is_col_filtered(c);
                let sort_dir = sheet
                    .filter
                    .sort_state
                    .and_then(|(sc, asc)| if sc == c { Some(asc) } else { None });
                let btn_bg = if col_filtered {
                    pal.solid_accent_bg()
                } else if sort_dir.is_some() {
                    pal.header_active_bg
                } else {
                    pal.header_bg
                };
                let arrow_col = if col_filtered {
                    Color32::WHITE
                } else if sort_dir.is_some() {
                    pal.excel_green_bright
                } else {
                    pal.header_text
                };
                row_painter.rect_filled(btn_rect, 2.0, btn_bg);
                row_painter.rect_stroke(
                    btn_rect,
                    2.0,
                    Stroke::new(1.0_f32, pal.header_border),
                    egui::StrokeKind::Inside,
                );
                let bc = btn_rect.center();
                if col_filtered {
                    // Keskin küçük vektörel huni simgesi
                    let funnel = vec![
                        Pos2::new((bc.x - 4.5).round(), (bc.y - 3.5).round()),
                        Pos2::new((bc.x + 4.5).round(), (bc.y - 3.5).round()),
                        Pos2::new((bc.x + 1.0).round(), (bc.y + 0.5).round()),
                        Pos2::new((bc.x + 1.0).round(), (bc.y + 4.0).round()),
                        Pos2::new((bc.x - 1.0).round(), (bc.y + 3.0).round()),
                        Pos2::new((bc.x - 1.0).round(), (bc.y + 0.5).round()),
                    ];
                    row_painter.add(egui::Shape::convex_polygon(funnel, arrow_col, Stroke::NONE));
                } else if let Some(asc) = sort_dir {
                    // Sıralama yön oku (↑ artan, ↓ azalan)
                    let st = Stroke::new(1.4_f32, arrow_col);
                    row_painter.line_segment(
                        [
                            Pos2::new(bc.x.round(), (bc.y - 4.0).round()),
                            Pos2::new(bc.x.round(), (bc.y + 4.0).round()),
                        ],
                        st,
                    );
                    if asc {
                        row_painter.line_segment(
                            [
                                Pos2::new((bc.x - 3.0).round(), (bc.y - 1.0).round()),
                                Pos2::new(bc.x.round(), (bc.y - 4.0).round()),
                            ],
                            st,
                        );
                        row_painter.line_segment(
                            [
                                Pos2::new((bc.x + 3.0).round(), (bc.y - 1.0).round()),
                                Pos2::new(bc.x.round(), (bc.y - 4.0).round()),
                            ],
                            st,
                        );
                    } else {
                        row_painter.line_segment(
                            [
                                Pos2::new((bc.x - 3.0).round(), (bc.y + 1.0).round()),
                                Pos2::new(bc.x.round(), (bc.y + 4.0).round()),
                            ],
                            st,
                        );
                        row_painter.line_segment(
                            [
                                Pos2::new((bc.x + 3.0).round(), (bc.y + 1.0).round()),
                                Pos2::new(bc.x.round(), (bc.y + 4.0).round()),
                            ],
                            st,
                        );
                    }
                } else {
                    let tri = vec![
                        Pos2::new((bc.x - 3.5).round(), (bc.y - 1.5).round()),
                        Pos2::new((bc.x + 3.5).round(), (bc.y - 1.5).round()),
                        Pos2::new(bc.x.round(), (bc.y + 2.5).round()),
                    ];
                    row_painter.add(egui::Shape::convex_polygon(tri, arrow_col, Stroke::NONE));
                }
            }
        }
    }

    if freeze_rows > 0 {
        let fy = (cells_rect.min.y + frozen_h).round();
        cell_painter.line_segment(
            [Pos2::new(cells_rect.min.x, fy), Pos2::new(cells_rect.max.x, fy)],
            Stroke::new(1.5_f32, pal.excel_green_bright),
        );
    }
    if freeze_cols > 0 {
        let fx = (cells_rect.min.x + frozen_w).round();
        cell_painter.line_segment(
            [Pos2::new(fx, cells_rect.min.y), Pos2::new(fx, cells_rect.max.y)],
            Stroke::new(1.5_f32, pal.excel_green_bright),
        );
    }

    // G13: Formül Denetleme Okları (`Etkileyenleri İzle` = Mavi, `Bağımlıları İzle` = Turuncu)
    // Okları rakamların ortasından değil hücrelerin alt kenarı boyunca çiz!
    if !state.audit_arrows.is_empty() {
        let cell_bottom_anchor = |phys_r: usize, col: usize, is_source: bool| -> Option<Pos2> {
            let sheet = state.wb.active_sheet();
            let &(_, sx, cw) = visible_cols.iter().find(|(c, _, _)| *c == col)?;
            let &(_, sy, rh) = visible_rows_layout
                .iter()
                .find(|(vr, _, _)| sheet.filter.physical_row(*vr) == Some(phys_r))?;
            let ax = if is_source {
                sx + (cw * 0.22).min(16.0)
            } else {
                sx + (cw * 0.78).max(cw - 16.0)
            };
            Some(Pos2::new(ax, sy + rh - 2.5))
        };
        for &((r0, c0), (r1, c1), is_dep) in &state.audit_arrows {
            if let (Some(p0), Some(p1)) = (
                cell_bottom_anchor(r0, c0, true),
                cell_bottom_anchor(r1, c1, false),
            ) {
                let arrow_col = if is_dep {
                    Color32::from_rgb(245, 148, 48)
                } else {
                    Color32::from_rgb(56, 139, 253)
                };
                cell_painter.circle_filled(p0, 3.5, arrow_col);
                cell_painter.line_segment([p0, p1], Stroke::new(1.6_f32, arrow_col));
                let dir = (p1 - p0).normalized();
                let perp = Vec2::new(-dir.y, dir.x);
                let tip = p1 - dir * 2.0;
                let left = tip - dir * 7.5 + perp * 3.5;
                let right = tip - dir * 7.5 - perp * 3.5;
                cell_painter.add(egui::Shape::convex_polygon(
                    vec![tip, left, right],
                    arrow_col,
                    Stroke::NONE,
                ));
            }
        }
    }

    // G13: Çapraz sayfa etkileyenler/bağımlılar şeridi (tıklayınca ilgili sayfa ve aralığa gider)
    if !state.cross_sheet_precedents.is_empty() {
        let banner_pos = Pos2::new((cells_rect.max.x - 350.0).max(cells_rect.min.x + 8.0), cells_rect.min.y + 8.0);
        let mut jump_prec: Option<anvilgrid_formula::PrecedentDetail> = None;
        let mut close_banner = false;
        let items = state.cross_sheet_precedents.clone();
        egui::Area::new(egui::Id::new("cross_sheet_precedents_banner"))
            .fixed_pos(banner_pos)
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(pal.ribbon_card_bg)
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(56, 139, 253)))
                    .corner_radius(egui::CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.set_max_width(330.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("Çapraz Sayfa Başvuruları")
                                    .font(bold_font(11.0))
                                    .color(Color32::from_rgb(56, 139, 253)),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let xbtn = ui.small_button("×");
                                if xbtn.hovered() {
                                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                }
                                if xbtn.clicked() {
                                    close_banner = true;
                                }
                            });
                        });
                        ui.add_space(3.0);
                        ui.horizontal_wrapped(|ui| {
                            for d in &items {
                                let lbl = d.display_ref();
                                let btn = ui.add(
                                    egui::Button::new(
                                        egui::RichText::new(lbl)
                                            .font(bold_font(10.5))
                                            .color(pal.text_primary),
                                    )
                                    .fill(pal.btn_hover_bg)
                                    .stroke(Stroke::new(1.0_f32, pal.ribbon_border))
                                    .corner_radius(egui::CornerRadius::same(4)),
                                );
                                if btn.hovered() {
                                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                }
                                if btn.clicked() {
                                    jump_prec = Some(d.clone());
                                }
                            }
                        });
                    });
            });
        if close_banner {
            state.cross_sheet_precedents.clear();
        } else if let Some(d) = jump_prec {
            if d.sheet_idx < state.wb.sheets.len() {
                state.wb.active_sheet = d.sheet_idx;
                let vr0 = state.physical_to_visual_row(d.sheet_idx, d.r0);
                let vr1 = state.physical_to_visual_row(d.sheet_idx, d.r1);
                state.selection.anchor = CellCoord { row: vr0, col: d.c0 };
                state.selection.focus = CellCoord { row: vr1, col: d.c1 };
                state.ensure_cell_visible(vr0, d.c0);
                state.sync_formula_bar_from_selection();
                state.status_message = format!("Gidildi: {}", d.display_ref());
            }
        }
    }

    // 1.85. Seçili Grafiğin Kaynak Veri Aralığını Renkli Çerçeveyle Vurgula (GridCraft tarzı!)
    if let Some(FloatingObjId::Chart(ci)) = state.selected_floating_obj {
        let sheet_ref = state.wb.active_sheet();
        if let Some(ch) = sheet_ref.charts.get(ci) {
            let draw_col_box = |col_idx: usize, color: Color32| {
                let mut min_y: Option<f32> = None;
                let mut max_y: Option<f32> = None;
                for &(vr, sy, rh) in &visible_rows_layout {
                    if let Some(pr) = sheet_ref.filter.physical_row(vr) {
                        if pr >= ch.r0 && pr <= ch.r1 {
                            min_y = Some(min_y.map_or(sy, |m| m.min(sy)));
                            max_y = Some(max_y.map_or(sy + rh, |m| m.max(sy + rh)));
                        }
                    }
                }
                if let Some(&(_, sx, cw)) = visible_cols.iter().find(|(c, _, _)| *c == col_idx) {
                    if let (Some(y0), Some(y1)) = (min_y, max_y) {
                        let r = Rect::from_min_max(Pos2::new(sx, y0), Pos2::new(sx + cw, y1));
                        cell_painter.rect_filled(
                            r,
                            0.0,
                            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 26),
                        );
                        cell_painter.rect_stroke(
                            r,
                            0.0,
                            Stroke::new(2.0_f32, color),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
            };
            draw_col_box(ch.label_col, Color32::from_rgb(124, 58, 237));
            draw_col_box(ch.value_col, Color32::from_rgb(37, 99, 235));
        }
    }

    // 1.86. Sayfa Sonu Önizleme (Yazdırma Alanı + Manuel Sayfa Sonları + Otomatik Kesikli Sınırlar)
    if state.page_break_preview {
        let sheet_ref = state.wb.active_sheet();
        let pb_col = Color32::from_rgb(37, 99, 235);
        let manual_pb_col = Color32::from_rgb(29, 78, 216);
        let wm_col = Color32::from_rgba_unmultiplied(37, 99, 235, 38);
        let page_cols = 8usize;
        let page_rows = 40usize;

        // 1.86a. Özel Yazdırma Alanı (print_area) vurgusu + dış alan karartma
        if let Some((pa_r0, pa_c0, pa_r1, pa_c1)) = sheet_ref.effective_print_area() {
            let mut ax0: Option<f32> = None;
            let mut ax1: Option<f32> = None;
            for &(c, sx, cw) in &visible_cols {
                if c >= pa_c0 && c <= pa_c1 {
                    ax0 = Some(ax0.map_or(sx, |m| m.min(sx)));
                    ax1 = Some(ax1.map_or(sx + cw, |m| m.max(sx + cw)));
                }
            }
            let mut ay0: Option<f32> = None;
            let mut ay1: Option<f32> = None;
            for &(vr, sy, rh) in &visible_rows_layout {
                if let Some(pr) = sheet_ref.filter.physical_row(vr) {
                    if pr >= pa_r0 && pr <= pa_r1 {
                        ay0 = Some(ay0.map_or(sy, |m| m.min(sy)));
                        ay1 = Some(ay1.map_or(sy + rh, |m| m.max(sy + rh)));
                    }
                }
            }
            let dim = Color32::from_rgba_unmultiplied(15, 23, 42, if pal.dark { 96 } else { 42 });
            if let (Some(x0), Some(x1), Some(y0), Some(y1)) = (ax0, ax1, ay0, ay1) {
                let pa_rect = Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
                if y0 > cells_rect.min.y {
                    cell_painter.rect_filled(
                        Rect::from_min_max(cells_rect.min, Pos2::new(cells_rect.max.x, y0)),
                        0.0,
                        dim,
                    );
                }
                if y1 < cells_rect.max.y {
                    cell_painter.rect_filled(
                        Rect::from_min_max(Pos2::new(cells_rect.min.x, y1), cells_rect.max),
                        0.0,
                        dim,
                    );
                }
                if x0 > cells_rect.min.x {
                    cell_painter.rect_filled(
                        Rect::from_min_max(Pos2::new(cells_rect.min.x, y0), Pos2::new(x0, y1)),
                        0.0,
                        dim,
                    );
                }
                if x1 < cells_rect.max.x {
                    cell_painter.rect_filled(
                        Rect::from_min_max(Pos2::new(x1, y0), Pos2::new(cells_rect.max.x, y1)),
                        0.0,
                        dim,
                    );
                }
                cell_painter.rect_stroke(
                    pa_rect,
                    0.0,
                    Stroke::new(2.2_f32, Color32::from_rgb(79, 70, 229)),
                    egui::StrokeKind::Inside,
                );
            }
        }

        // 1.86b. Otomatik kesikli sayfa sonları + filigranlar
        for &(c, sx, cw) in &visible_cols {
            let is_manual_col = sheet_ref.manual_col_breaks.contains(&(c as u32));
            if c > 0 && c % page_cols == 0 && !is_manual_col {
                let mut y = cells_rect.min.y;
                while y < cells_rect.max.y {
                    cell_painter.line_segment(
                        [Pos2::new(sx, y), Pos2::new(sx, (y + 7.0).min(cells_rect.max.y))],
                        Stroke::new(1.8_f32, pb_col),
                    );
                    y += 12.0;
                }
            }
            if is_manual_col {
                cell_painter.line_segment(
                    [Pos2::new(sx, cells_rect.min.y), Pos2::new(sx, cells_rect.max.y)],
                    Stroke::new(2.6_f32, manual_pb_col),
                );
            }
            if c % page_cols == 0 {
                let px_mid = sx + (cw * 3.0).min(cells_rect.width() * 0.4);
                for &(vr, sy, _rh) in &visible_rows_layout {
                    if vr % page_rows == 8 {
                        let page_num = (vr / page_rows) + (c / page_cols) * 10 + 1;
                        cell_painter.text(
                            Pos2::new(px_mid, sy),
                            Align2::CENTER_CENTER,
                            format!("Sayfa {}", page_num),
                            bold_font(22.0),
                            wm_col,
                        );
                    }
                }
            }
        }
        for &(vr, sy, _rh) in &visible_rows_layout {
            let pr = sheet_ref.visual_to_physical_row(vr);
            let is_manual_row = sheet_ref.manual_row_breaks.contains(&(pr as u32));
            if is_manual_row {
                cell_painter.line_segment(
                    [Pos2::new(cells_rect.min.x, sy), Pos2::new(cells_rect.max.x, sy)],
                    Stroke::new(2.6_f32, manual_pb_col),
                );
            } else if vr > 0 && vr % page_rows == 0 {
                let mut x = cells_rect.min.x;
                while x < cells_rect.max.x {
                    cell_painter.line_segment(
                        [Pos2::new(x, sy), Pos2::new((x + 7.0).min(cells_rect.max.x), sy)],
                        Stroke::new(1.8_f32, pb_col),
                    );
                    x += 12.0;
                }
            }
        }
    }

    // 1.87. Dinamik Dizi Taşma (Spill) Bölgesi İnce Açık Mavi Çerçevesi
    {
        let sheet_ref = state.wb.active_sheet();
        let anchor_pr = sheet_ref
            .visual_to_physical_row(state.selection.anchor.row);
        if let Some((sr0, sc0, sr1, sc1)) =
            sheet_ref.spill_region_for(anchor_pr, state.selection.anchor.col)
        {
            let mut sx0: Option<f32> = None;
            let mut sx1: Option<f32> = None;
            for &(c, sx, cw) in &visible_cols {
                if c >= sc0 && c <= sc1 {
                    sx0 = Some(sx0.map_or(sx, |m| m.min(sx)));
                    sx1 = Some(sx1.map_or(sx + cw, |m| m.max(sx + cw)));
                }
            }
            let mut sy0: Option<f32> = None;
            let mut sy1: Option<f32> = None;
            for &(vr, sy, rh) in &visible_rows_layout {
                if let Some(pr) = sheet_ref.filter.physical_row(vr) {
                    if pr >= sr0 && pr <= sr1 {
                        sy0 = Some(sy0.map_or(sy, |m| m.min(sy)));
                        sy1 = Some(sy1.map_or(sy + rh, |m| m.max(sy + rh)));
                    }
                }
            }
            if let (Some(x0), Some(x1), Some(y0), Some(y1)) = (sx0, sx1, sy0, sy1) {
                let spill_rect = Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
                let spill_blue = Color32::from_rgb(56, 152, 236);
                cell_painter.rect_filled(
                    spill_rect,
                    0.0,
                    Color32::from_rgba_unmultiplied(56, 152, 236, 14),
                );
                cell_painter.rect_stroke(
                    spill_rect,
                    0.0,
                    Stroke::new(1.8_f32, spill_blue),
                    egui::StrokeKind::Inside,
                );
            }
        }
    }

    // 1.9. Formül Başvuru Vurgulaması:
    // - Düzenleme/Otomatik Toplam modunda: yerel VE çapraz sayfa canlı 2px renkli çerçeveler + eşleşen renkte marching ants!
    // - Seçili formül hücresinde (F2'ye basmadan önce bile): hafif 1.5px renkli başvuru önizlemesi!
    let is_editing_formula =
        (state.editing || state.formula_bar_focused) && state.edit_buffer.trim_start().starts_with('=');
    let selected_formula_preview: Option<String> = if !is_editing_formula {
        let sh = state.wb.active_sheet();
        let anchor = state.selection.anchor;
        let pr = sh.visual_to_physical_row(anchor.row);
        let sid = sh.get_style_id(pr, anchor.col);
        let st = state.wb.style_table.get(sid);
        if sh.protected && st.hidden_formula {
            None
        } else {
            sh.formulas.get(&(pr as u32, anchor.col as u32)).cloned()
        }
    } else {
        None
    };

    if is_editing_formula || selected_formula_preview.is_some() {
        let ref_colors = crate::formula_ui::ref_colors(pal.dark);
        let active_sheet_name = state.wb.active_sheet().name.clone();
        let origin_sheet_name = if is_editing_formula {
            state
                .formula_origin
                .and_then(|(os, _, _)| state.wb.sheets.get(os))
                .map(|s| s.name.clone())
                .unwrap_or_else(|| active_sheet_name.clone())
        } else {
            active_sheet_name.clone()
        };
        let formula_src = if is_editing_formula {
            state.edit_buffer.as_str()
        } else {
            selected_formula_preview.as_deref().unwrap_or("")
        };
        let highlights = anvilgrid_formula::extract_formula_ref_highlights_for_sheet(
            formula_src,
            &origin_sheet_name,
            &active_sheet_name,
        );
        let sheet_ref = state.wb.active_sheet();

        // Aktif `formula_pick_range` varsa fiziksel aralığını hesapla ve hangi `REF_COLORS` indeksine denk geldiğini bul!
        let active_pick_phys = if is_editing_formula {
            state.formula_pick_range.map(|(_, _, avr, acol, fvr, fcol)| {
                let p0 = sheet_ref.visual_to_physical_row(avr);
                let p1 = sheet_ref.visual_to_physical_row(fvr);
                (p0.min(p1), acol.min(fcol), p0.max(p1), acol.max(fcol))
            })
        } else {
            None
        };
        let mut pick_color_idx: Option<usize> = None;

        for (idx, (pr0, c0, pr1, c1)) in highlights.into_iter().enumerate() {
            let color = ref_colors[idx % ref_colors.len()];
            let is_picked_box = active_pick_phys == Some((pr0, c0, pr1, c1));
            if is_picked_box {
                pick_color_idx = Some(idx);
            }
            let mut min_y: Option<f32> = None;
            let mut max_y: Option<f32> = None;
            for &(vr, sy, rh) in &visible_rows_layout {
                if let Some(pr) = sheet_ref.filter.physical_row(vr) {
                    if pr >= pr0 && pr <= pr1 {
                        min_y = Some(min_y.map_or(sy, |m| m.min(sy)));
                        max_y = Some(max_y.map_or(sy + rh, |m| m.max(sy + rh)));
                    }
                }
            }
            let mut min_x: Option<f32> = None;
            let mut max_x: Option<f32> = None;
            for &(c, sx, cw) in &visible_cols {
                if c >= c0 && c <= c1 {
                    min_x = Some(min_x.map_or(sx, |m| m.min(sx)));
                    max_x = Some(max_x.map_or(sx + cw, |m| m.max(sx + cw)));
                }
            }
            if let (Some(x0), Some(x1), Some(y0), Some(y1)) = (min_x, max_x, min_y, max_y) {
                let hrect = Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
                let fill_alpha = if is_editing_formula { 34 } else { 18 };
                cell_painter.rect_filled(
                    hrect,
                    0.0,
                    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), fill_alpha),
                );
                // Aktif marching-ants aralığının üstüne ikinci kez katı çerçeve çizme!
                if !is_picked_box {
                    let stroke_w = if is_editing_formula { 2.0_f32 } else { 1.5_f32 };
                    let stroke_col = if is_editing_formula {
                        color
                    } else {
                        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 165)
                    };
                    cell_painter.rect_stroke(
                        hrect,
                        0.0,
                        Stroke::new(stroke_w, stroke_col),
                        egui::StrokeKind::Inside,
                    );
                }
            }
        }
        // Formül düzenlerken fareyle/oklarla aktif seçilen aralık için eşleşen `REF_COLORS` renginde marching ants!
        if is_editing_formula {
            if let Some((_, _, avr, acol, fvr, fcol)) = state.formula_pick_range {
                let (pr0, pr1) = (avr.min(fvr), avr.max(fvr));
                let (pc0, pc1) = (acol.min(fcol), acol.max(fcol));
                let mut px0: Option<f32> = None;
                let mut px1: Option<f32> = None;
                for &(c, sx, cw) in &visible_cols {
                    if c >= pc0 && c <= pc1 {
                        px0 = Some(px0.map_or(sx, |m| m.min(sx)));
                        px1 = Some(px1.map_or(sx + cw, |m| m.max(sx + cw)));
                    }
                }
                let mut py0: Option<f32> = None;
                let mut py1: Option<f32> = None;
                for &(vr, sy, rh) in &visible_rows_layout {
                    if vr >= pr0 && vr <= pr1 {
                        py0 = Some(py0.map_or(sy, |m| m.min(sy)));
                        py1 = Some(py1.map_or(sy + rh, |m| m.max(sy + rh)));
                    }
                }
                if let (Some(x0), Some(x1), Some(y0), Some(y1)) = (px0, px1, py0, py1) {
                    let phase = (ui.input(|i| i.time) * 20.0) as f32;
                    let prect = Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
                    let ant_col = ref_colors[pick_color_idx.unwrap_or(0) % ref_colors.len()];
                    paint_dashed_rect(&cell_painter, prect, ant_col, 2.0, phase);
                }
            }
        }
    }

    // 2. Aktif Seçim Yeşil Çerçevesi ve Doldurma Tutamacı (tüm satır/kısmi kaydırılmış seçimleri de çerçeveler!)
    let mut vis_x0: Option<f32> = None;
    let mut vis_x1: Option<f32> = None;
    let mut has_left_edge = false;
    let mut has_right_edge = false;
    for &(c, sx, cw) in &visible_cols {
        if c >= sel_c0 && c <= sel_c1 {
            vis_x0 = Some(vis_x0.map_or(sx, |m| m.min(sx)));
            vis_x1 = Some(vis_x1.map_or(sx + cw, |m| m.max(sx + cw)));
            if c == sel_c0 {
                has_left_edge = true;
            }
            if c == sel_c1 {
                has_right_edge = true;
            }
        }
    }
    let mut vis_y0: Option<f32> = None;
    let mut vis_y1: Option<f32> = None;
    let mut has_top_edge = false;
    let mut has_bot_edge = false;
    for &(r, sy, rh) in &visible_rows_layout {
        if r >= sel_r0 && r <= sel_r1 {
            vis_y0 = Some(vis_y0.map_or(sy, |m| m.min(sy)));
            vis_y1 = Some(vis_y1.map_or(sy + rh, |m| m.max(sy + rh)));
            if r == sel_r0 {
                has_top_edge = true;
            }
            if r == sel_r1 {
                has_bot_edge = true;
            }
        }
    }
    let anchor_row_h = visible_rows_layout
        .iter()
        .find(|(r, _, _)| *r == state.selection.anchor.row)
        .map(|(_, _, h)| *h)
        .unwrap_or(row_h);

    if let (Some(x0), Some(x1), Some(y0), Some(y1)) = (vis_x0, vis_x1, vis_y0, vis_y1) {
        let srect = Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
        let sel_stroke = Stroke::new(2.0_f32, pal.excel_green_bright);
        if has_top_edge && has_bot_edge && has_left_edge && has_right_edge {
            cell_painter.rect_stroke(srect, 0.0, sel_stroke, egui::StrokeKind::Inside);
        } else {
            if has_top_edge {
                cell_painter.line_segment(
                    [Pos2::new(x0, y0 + 1.0), Pos2::new(x1, y0 + 1.0)],
                    sel_stroke,
                );
            }
            if has_bot_edge {
                cell_painter.line_segment(
                    [Pos2::new(x0, y1 - 1.0), Pos2::new(x1, y1 - 1.0)],
                    sel_stroke,
                );
            }
            if has_left_edge {
                cell_painter.line_segment(
                    [Pos2::new(x0 + 1.0, y0), Pos2::new(x0 + 1.0, y1)],
                    sel_stroke,
                );
            }
            if has_right_edge {
                cell_painter.line_segment(
                    [Pos2::new(x1 - 1.0, y0), Pos2::new(x1 - 1.0, y1)],
                    sel_stroke,
                );
            }
        }
        if has_bot_edge && has_right_edge {
            let handle = Rect::from_center_size(srect.right_bottom(), Vec2::splat(7.0));
            cell_painter.rect_filled(handle, 0.0, pal.excel_green_bright);
            cell_painter.rect_stroke(
                handle,
                0.0,
                Stroke::new(1.0_f32, pal.grid_bg),
                egui::StrokeKind::Outside,
            );
        }

        // Veri Doğrulama (Liste) hücresi seçiliyse sağ kenarda hızlı açılır ok (▾) çiz
        let anchor_pr = state
            .wb
            .active_sheet()
            .visual_to_physical_row(state.selection.anchor.row);
        let anchor_col = state.selection.anchor.col;
        let has_list_dv = matches!(
            state
                .wb
                .active_sheet()
                .validation_for_cell(anchor_pr, anchor_col)
                .map(|dv| &dv.kind),
            Some(ValidationKind::List(_))
        );
        if has_list_dv {
            let dv_btn = Rect::from_min_size(
                Pos2::new(x1 + 1.0, y0),
                Vec2::new(18.0, anchor_row_h.min(26.0)),
            );
            cell_painter.rect_filled(dv_btn, 2.0, pal.header_bg);
            cell_painter.rect_stroke(
                dv_btn,
                2.0,
                Stroke::new(1.0_f32, pal.excel_green_bright),
                egui::StrokeKind::Inside,
            );
            let bc = dv_btn.center();
            let tri = vec![
                Pos2::new(bc.x - 3.5, bc.y - 1.5),
                Pos2::new(bc.x + 3.5, bc.y - 1.5),
                Pos2::new(bc.x, bc.y + 2.5),
            ];
            cell_painter.add(egui::Shape::convex_polygon(
                tri,
                pal.excel_green_bright,
                Stroke::NONE,
            ));
            let dv_resp = ui.interact(dv_btn, ui.id().with("dv_drop_btn"), Sense::click());
            if dv_resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if dv_resp.clicked() {
                state.validation_dropdown_cell = Some((
                    anchor_pr,
                    anchor_col,
                    Pos2::new(x0, y0 + anchor_row_h + 2.0),
                ));
            }
        }
    }

    // Doldurma Tutamacı sürükleme önizleme çerçevesi (kaydırılmış / kısmen görünür aralıklarda bile %100 görünür!)
    state.last_fill_preview_rect = None;
    if let Some((sr0, sr1, sc0, sc1, tr, tc)) = state.fill_handle_drag {
        let p_r0 = sr0.min(tr);
        let p_r1 = sr1.max(tr);
        let p_c0 = sc0.min(tc);
        let p_c1 = sc1.max(tc);

        let mut fx0: Option<f32> = None;
        let mut fx1: Option<f32> = None;
        for &(c, sx, cw) in &visible_cols {
            if c >= p_c0 && c <= p_c1 {
                fx0 = Some(fx0.map_or(sx, |m| m.min(sx)));
                fx1 = Some(fx1.map_or(sx + cw, |m| m.max(sx + cw)));
            }
        }
        let mut fy0: Option<f32> = None;
        let mut fy1: Option<f32> = None;
        for &(r, sy, rh) in &visible_rows_layout {
            if r >= p_r0 && r <= p_r1 {
                fy0 = Some(fy0.map_or(sy, |m| m.min(sy)));
                fy1 = Some(fy1.map_or(sy + rh, |m| m.max(sy + rh)));
            }
        }
        // Kaynak satır/sütun viewport dışına kaydıysa görünür kenara kadar uzat!
        if let (Some(mut x0), Some(mut x1), Some(mut y0), Some(mut y1)) = (fx0, fx1, fy0, fy1) {
            if let Some(&(first_r, _, _)) = visible_rows_layout.first() {
                if p_r0 < first_r {
                    y0 = cells_rect.min.y;
                }
            }
            if let Some(&(last_r, _, _)) = visible_rows_layout.last() {
                if p_r1 > last_r {
                    y1 = cells_rect.max.y;
                }
            }
            if let Some(&(first_c, _, _)) = visible_cols.first() {
                if p_c0 < first_c {
                    x0 = cells_rect.min.x;
                }
            }
            if let Some(&(last_c, _, _)) = visible_cols.last() {
                if p_c1 > last_c {
                    x1 = cells_rect.max.x;
                }
            }
            let prect = Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
            state.last_fill_preview_rect = Some(prect);
            cell_painter.rect_filled(
                prect,
                0.0,
                Color32::from_rgba_unmultiplied(32, 168, 96, 40),
            );
            let phase = (ui.input(|i| i.time) * 14.0) as f32;
            paint_dashed_rect(&cell_painter, prect, pal.excel_green_bright, 2.2, phase);

            // Canlı Excel doldurma ipucu etiketi (eklenen satır/sütun ve aralık önizlemesi)
            let extra_r = tr.saturating_sub(sr1);
            let extra_c = tc.saturating_sub(sc1);
            if extra_r > 0 || extra_c > 0 {
                let badge_txt = if extra_r > 0 {
                    format!(
                        "{}{}:{}{} (+{} satır)",
                        col_index_to_letters(p_c0),
                        p_r0 + 1,
                        col_index_to_letters(p_c1),
                        p_r1 + 1,
                        extra_r
                    )
                } else {
                    format!(
                        "{}{}:{}{} (+{} sütun)",
                        col_index_to_letters(p_c0),
                        p_r0 + 1,
                        col_index_to_letters(p_c1),
                        p_r1 + 1,
                        extra_c
                    )
                };
                let bw = (badge_txt.chars().count() as f32 * 6.4 + 16.0).max(96.0);
                let bx = (prect.max.x + 8.0).min(cells_rect.max.x - bw - 6.0).max(cells_rect.min.x + 4.0);
                let min_by = cells_rect.min.y + 4.0;
                let max_by = (cells_rect.max.y - 24.0).max(min_by);
                let by = (prect.max.y - 22.0).clamp(min_by, max_by);
                let br = Rect::from_min_size(Pos2::new(bx, by), Vec2::new(bw, 20.0));
                cell_painter.rect_filled(br, 4.0, pal.solid_accent_bg());
                cell_painter.text(
                    br.center(),
                    Align2::CENTER_CENTER,
                    badge_txt,
                    bold_font(10.2),
                    Color32::WHITE,
                );
            }
        }
    }

    // Gerçek Ctrl+X Kes-Taşı Kesikli Çerçevesi ("Marching Ants")
    if let Some((cut_s, cr0, cr1, cc0, cc1)) = state.cut_source_range {
        if cut_s == state.wb.active_sheet {
            let mut cx0: Option<f32> = None;
            let mut cx1: Option<f32> = None;
            for &(c, sx, cw) in &visible_cols {
                if c >= cc0 && c <= cc1 {
                    cx0 = Some(cx0.map_or(sx, |m| m.min(sx)));
                    cx1 = Some(cx1.map_or(sx + cw, |m| m.max(sx + cw)));
                }
            }
            let mut cy0: Option<f32> = None;
            let mut cy1: Option<f32> = None;
            for &(r, sy, rh) in &visible_rows_layout {
                if r >= cr0 && r <= cr1 {
                    cy0 = Some(cy0.map_or(sy, |m| m.min(sy)));
                    cy1 = Some(cy1.map_or(sy + rh, |m| m.max(sy + rh)));
                }
            }
            if let (Some(x0), Some(x1), Some(y0), Some(y1)) = (cx0, cx1, cy0, cy1) {
                let phase = (ui.input(|i| i.time) * 18.0) as f32;
                paint_dashed_rect(
                    &cell_painter,
                    Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1)),
                    pal.excel_green_bright,
                    2.0,
                    phase,
                );
            }
        }
    }

    // Sürükle-Bırak ile Hücre Bloğu Taşıma hedef önizleme çerçevesi
    if let Some((sr0, sr1, sc0, sc1, tr, tc)) = state.move_cells_drag {
        let dr = sr1 - sr0;
        let dc = sc1 - sc0;
        let mut mx0: Option<f32> = None;
        let mut mx1: Option<f32> = None;
        for &(c, sx, cw) in &visible_cols {
            if c >= tc && c <= tc + dc {
                mx0 = Some(mx0.map_or(sx, |m| m.min(sx)));
                mx1 = Some(mx1.map_or(sx + cw, |m| m.max(sx + cw)));
            }
        }
        let mut my0: Option<f32> = None;
        let mut my1: Option<f32> = None;
        for &(r, sy, rh) in &visible_rows_layout {
            if r >= tr && r <= tr + dr {
                my0 = Some(my0.map_or(sy, |m| m.min(sy)));
                my1 = Some(my1.map_or(sy + rh, |m| m.max(sy + rh)));
            }
        }
        if let (Some(x0), Some(x1), Some(y0), Some(y1)) = (mx0, mx1, my0, my1) {
            let mrect = Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
            cell_painter.rect_filled(
                mrect,
                0.0,
                Color32::from_rgba_unmultiplied(42, 168, 102, 26),
            );
            paint_dashed_rect(&cell_painter, mrect, pal.excel_green_bright, 2.0, 0.0);
        }
    }

    // 2.5. Izgara Üzerinde Yüzen Resim ve Canlı Grafik Katmanı
    draw_floating_objects_overlay(
        ui,
        state,
        &pal,
        cells_rect,
        zoom,
        row_h,
        &row_metrics,
        frozen_w,
        freeze_cols,
    );

    // 2.6. Akıllı Yapıştırma: Yapıştırma sonrası sağ-alt köşede yüzen `(Ctrl) Yapıştır ▾` hapı!
    if let Some(pctx) = state.last_paste_ctx.clone() {
        if pctx.sheet_idx != state.wb.active_sheet
            || state.wb.undo_stack.current_rev() != pctx.post_paste_rev
        {
            state.last_paste_ctx = None;
            state.smart_paste_menu_open = false;
        } else if !state.any_dialog_window_open() {
            let end_vr = pctx.start_vr.saturating_add(pctx.rows.saturating_sub(1));
            let end_c = pctx.start_c.saturating_add(pctx.cols.saturating_sub(1));
            let mut px1: Option<f32> = None;
            for &(c, sx, cw) in &visible_cols {
                if c == end_c {
                    px1 = Some(sx + cw);
                    break;
                }
            }
            let mut py1: Option<f32> = None;
            for &(r, sy, rh) in &visible_rows_layout {
                if r == end_vr {
                    py1 = Some(sy + rh);
                    break;
                }
            }
            if let (Some(rx), Some(ry)) = (px1, py1) {
                let pill_w = 104.0_f32;
                let pill_h = 22.0_f32;
                let px = (rx + 4.0)
                    .min(cells_rect.max.x - pill_w - 6.0)
                    .max(cells_rect.min.x + 4.0);
                let py = (ry + 4.0)
                    .min(cells_rect.max.y - pill_h - 6.0)
                    .max(cells_rect.min.y + 4.0);
                let screen = ui.ctx().screen_rect().shrink(6.0);
                let mut opened_this_frame = false;
                let pill_area = egui::Area::new(egui::Id::new("anvilgrid_smart_paste_pill"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(Pos2::new(px, py))
                    .constrain_to(screen)
                    .show(ui.ctx(), |ui| {
                        let resp = ui.add(
                            egui::Button::new(
                                egui::RichText::new("(Ctrl) Yapıştır ▾")
                                    .font(bold_font(10.5))
                                    .color(pal.text_primary),
                            )
                            .fill(pal.ribbon_card_bg)
                            .stroke(Stroke::new(1.2_f32, pal.excel_green_bright))
                            .corner_radius(egui::CornerRadius::same(6))
                            .min_size(Vec2::new(pill_w, pill_h)),
                        );
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if resp
                            .on_hover_text("Akıllı Yapıştırma: yapıştırma biçimini canlı değiştir")
                            .clicked()
                        {
                            state.smart_paste_menu_open = !state.smart_paste_menu_open;
                            if state.smart_paste_menu_open {
                                opened_this_frame = true;
                            }
                        }
                    });
                let pill_rect = pill_area.response.rect;

                if state.smart_paste_menu_open {
                    let menu_h = 264.0_f32;
                    let menu_x = px.min(screen.max.x - 216.0).max(8.0);
                    let menu_y = if py + pill_h + 4.0 + menu_h <= cells_rect.max.y {
                        py + pill_h + 4.0
                    } else {
                        (py - menu_h - 4.0).max(cells_rect.min.y + 4.0)
                    };
                    let menu_pos = Pos2::new(menu_x, menu_y);
                    let mut chosen: Option<(crate::state::PasteSpecialMode, bool)> = None;
                    let mut dismiss = false;
                    let active_row_fg = if pal.dark {
                        pal.excel_green_bright
                    } else {
                        pal.solid_accent_bg()
                    };
                    let menu_area = egui::Area::new(egui::Id::new("anvilgrid_smart_paste_menu"))
                        .order(egui::Order::Foreground)
                        .fixed_pos(menu_pos)
                        .constrain_to(screen)
                        .show(ui.ctx(), |ui| {
                            egui::Frame::new()
                                .fill(pal.ribbon_card_bg)
                                .stroke(Stroke::new(1.0_f32, pal.ribbon_border))
                                .corner_radius(egui::CornerRadius::same(8))
                                .inner_margin(egui::Margin::same(6))
                                .shadow(egui::Shadow {
                                    offset: [0, 6],
                                    blur: 16,
                                    spread: 0,
                                    color: Color32::from_black_alpha(if pal.dark { 145 } else { 36 }),
                                })
                                .show(ui, |ui| {
                                    ui.set_width(198.0);
                                    ui.label(
                                        egui::RichText::new("Akıllı Yapıştırma Seçenekleri")
                                            .font(bold_font(10.8))
                                            .color(pal.text_muted),
                                    );
                                    ui.add_space(4.0);
                                    use crate::state::PasteSpecialMode as PSM;
                                    let opts: [(&str, PSM, bool); 7] = [
                                        ("Tümü (Varsayılan)", PSM::All, false),
                                        ("Yalnızca Değerler", PSM::ValuesOnly, false),
                                        ("Yalnızca Formüller", PSM::FormulasOnly, false),
                                        ("Yalnızca Biçimlendirmeler", PSM::FormatsOnly, false),
                                        ("Kaynak Ölçüleriyle Yapıştır", PSM::AllWithSourceSizes, false),
                                        ("Sütun Genişlikleri", PSM::ColumnWidths, false),
                                        ("Devrik (Satır ↔ Sütun)", PSM::All, true),
                                    ];
                                    for (lbl, mode, tr) in opts {
                                        let active = pctx.mode == mode && pctx.transpose == tr;
                                        let (r, resp) = ui.allocate_exact_size(
                                            Vec2::new(194.0, 24.0),
                                            Sense::click(),
                                        );
                                        if resp.hovered() {
                                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                            ui.painter().rect_filled(r, 4.0, pal.btn_hover_bg);
                                        } else if active {
                                            ui.painter().rect_filled(r, 4.0, pal.btn_active_bg);
                                        }
                                        ui.painter().text(
                                            Pos2::new(r.min.x + 8.0, r.center().y),
                                            Align2::LEFT_CENTER,
                                            if active {
                                                format!("✓ {}", lbl)
                                            } else {
                                                format!("   {}", lbl)
                                            },
                                            if active { bold_font(11.0) } else { regular_font(11.0) },
                                            if active { active_row_fg } else { pal.text_primary },
                                        );
                                        if resp.clicked() {
                                            chosen = Some((mode, tr));
                                        }
                                    }
                                    ui.separator();
                                    let (cr, cresp) = ui.allocate_exact_size(
                                        Vec2::new(194.0, 22.0),
                                        Sense::click(),
                                    );
                                    if cresp.hovered() {
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                        ui.painter().rect_filled(cr, 4.0, pal.btn_hover_bg);
                                    }
                                    ui.painter().text(
                                        Pos2::new(cr.min.x + 8.0, cr.center().y),
                                        Align2::LEFT_CENTER,
                                        "Kapat (Esc)",
                                        regular_font(10.5),
                                        pal.text_muted,
                                    );
                                    if cresp.clicked() {
                                        dismiss = true;
                                    }
                                });
                        });
                    let menu_rect = menu_area.response.rect;
                    if let Some((mode, tr)) = chosen {
                        state.switch_last_paste_mode(mode, tr);
                    } else if dismiss {
                        state.smart_paste_menu_open = false;
                        state.last_paste_ctx = None;
                    } else if !opened_this_frame {
                        let outside_click = ui.ctx().input(|i| {
                            (i.pointer.primary_pressed() || i.pointer.secondary_pressed())
                                && i.pointer
                                    .interact_pos()
                                    .map(|p| !pill_rect.contains(p) && !menu_rect.contains(p))
                                    .unwrap_or(false)
                        });
                        if outside_click {
                            state.smart_paste_menu_open = false;
                        }
                    }
                }
            }
        }
    }

    if let Some(key) = cf_formula_key {
        state.cached_cf_formula = Some((key, cf_formula_map));
        state.cf_formula_eval_count = state.cf_formula_eval_count.saturating_add(cf_formula_misses);
    }
    state.last_hovered_cf_hint = hovered_cf_desc;

    // Hücre Notu / Erişilebilir Koşullu Biçimlendirme Hover Kartı (ekran kenarından taşmayı önler)
    if let Some((pos, text)) = hovered_comment {
        let screen = ui.ctx().screen_rect().shrink(6.0);
        egui::Area::new(egui::Id::new("cell_comment_tooltip"))
            .order(egui::Order::Tooltip)
            .fixed_pos(pos)
            .constrain_to(screen)
            .interactable(false)
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgb(255, 250, 205))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(200, 170, 60)))
                    .corner_radius(egui::CornerRadius::same(4))
                    .inner_margin(egui::Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.set_max_width(240.0);
                        ui.label(
                            egui::RichText::new(text)
                                .font(regular_font(11.5))
                                .color(Color32::from_rgb(35, 30, 15)),
                        );
                    });
            });
    }

    // Veri Doğrulama Liste Açılır Seçicisi (ekran sınırlı, kaydırılabilir ve dışarı tıklayınca kapanır)
    if let Some((dv_pr, dv_col, dv_pos)) = state.validation_dropdown_cell {
        let items = match state
            .wb
            .active_sheet()
            .validation_for_cell(dv_pr, dv_col)
            .map(|d| &d.kind)
        {
            Some(ValidationKind::List(list)) => Some(list.clone()),
            _ => None,
        };
        if let Some(items) = items {
            let mut close = false;
            let screen = ui.ctx().screen_rect().shrink(6.0);
            let dv_area = egui::Area::new(egui::Id::new("dv_list_popup"))
                .order(egui::Order::Foreground)
                .fixed_pos(dv_pos)
                .constrain_to(screen)
                .show(ui.ctx(), |ui| {
                    egui::Frame::new()
                        .fill(pal.ribbon_card_bg)
                        .stroke(Stroke::new(1.0_f32, pal.excel_green_bright))
                        .corner_radius(egui::CornerRadius::same(6))
                        .inner_margin(egui::Margin::same(4))
                        .show(ui, |ui| {
                            ui.set_min_width(156.0);
                            egui::ScrollArea::vertical()
                                .id_salt("dv_list_popup_scroll")
                                .max_height(220.0)
                                .show(ui, |ui| {
                                    for item in &items {
                                        let r = ui.selectable_label(false, item);
                                        if r.hovered() {
                                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                        }
                                        if r.clicked() {
                                            let s_idx = state.wb.active_sheet;
                                            state.wb.set_cell_with_undo(
                                                s_idx,
                                                dv_pr,
                                                dv_col,
                                                CellValue::parse_user_input(item),
                                            );
                                            if state.settings.calc_mode
                                                == crate::persistence::CalcMode::Automatic
                                            {
                                                let _ = anvilgrid_formula::FormulaEngine::recalculate_from(
                                                    &mut state.wb,
                                                    s_idx,
                                                    dv_pr,
                                                    dv_col,
                                                );
                                            } else {
                                                state.needs_recalc = true;
                                            }
                                            state.sync_formula_bar_from_selection();
                                            close = true;
                                        }
                                    }
                                });
                        });
                });
            let clicked_outside = ui.input(|i| {
                i.pointer.primary_pressed()
                    && i.pointer
                        .interact_pos()
                        .map(|p| !dv_area.response.rect.contains(p))
                        .unwrap_or(false)
            });
            if close || clicked_outside || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                state.validation_dropdown_cell = None;
            }
        } else {
            state.validation_dropdown_cell = None;
        }
    }

    // 3. Sütun ve Satır Başlıkları
    if state.show_headers {
        let col_hdr_rect = Rect::from_min_max(
            Pos2::new(cells_rect.min.x, grid_outer.min.y),
            Pos2::new(grid_outer.max.x, cells_rect.min.y),
        );
        let col_hdr_painter = ui.painter_at(col_hdr_rect);
        let scroll_col_hdr_painter = ui.painter_at(Rect::from_min_max(
            Pos2::new(cells_rect.min.x + frozen_w, grid_outer.min.y),
            Pos2::new(grid_outer.max.x, cells_rect.min.y),
        ));
        col_hdr_painter.rect_filled(col_hdr_rect, 0.0, pal.header_bg);

        for &(c, sx, cw) in &visible_cols {
            let hdr_p = if c < freeze_cols {
                &col_hdr_painter
            } else {
                &scroll_col_hdr_painter
            };
            let rect = Rect::from_min_size(Pos2::new(sx, grid_outer.min.y), Vec2::new(cw, col_header_h));
            let in_sel = state.is_col_selected(c);
            if in_sel {
                hdr_p.rect_filled(rect, 0.0, pal.header_active_bg);
                hdr_p.line_segment(
                    [rect.left_bottom(), rect.right_bottom()],
                    Stroke::new(2.0_f32, pal.excel_green_bright),
                );
            } else {
                hdr_p.line_segment(
                    [rect.left_bottom(), rect.right_bottom()],
                    Stroke::new(1.0_f32, pal.header_border),
                );
            }
            hdr_p.line_segment(
                [rect.right_top(), rect.right_bottom()],
                Stroke::new(1.0_f32, pal.header_border),
            );
            hdr_p.text(
                Pos2::new(rect.center().x.round(), rect.center().y.round()),
                Align2::CENTER_CENTER,
                col_index_to_letters(c),
                if in_sel {
                    font_header_bold.clone()
                } else {
                    font_header.clone()
                },
                if in_sel {
                    pal.header_active_text
                } else {
                    pal.header_text
                },
            );
        }

        let row_hdr_rect = Rect::from_min_max(
            Pos2::new(grid_outer.min.x, cells_rect.min.y),
            Pos2::new(cells_rect.min.x, grid_outer.max.y),
        );
        let row_hdr_painter = ui.painter_at(row_hdr_rect);
        let scroll_row_hdr_painter = ui.painter_at(Rect::from_min_max(
            Pos2::new(grid_outer.min.x, cells_rect.min.y + frozen_h),
            Pos2::new(cells_rect.min.x, grid_outer.max.y),
        ));
        row_hdr_painter.rect_filled(row_hdr_rect, 0.0, pal.header_bg);

        for &(vr, sy, rh) in &visible_rows_layout {
            let hdr_p = if vr < freeze_rows {
                &row_hdr_painter
            } else {
                &scroll_row_hdr_painter
            };
            let rect = Rect::from_min_size(Pos2::new(grid_outer.min.x, sy), Vec2::new(row_header_w, rh));
            let in_sel = state.is_visual_row_selected(vr);
            if in_sel {
                hdr_p.rect_filled(rect, 0.0, pal.header_active_bg);
                hdr_p.line_segment(
                    [rect.right_top(), rect.right_bottom()],
                    Stroke::new(2.0_f32, pal.excel_green_bright),
                );
            } else {
                hdr_p.line_segment(
                    [rect.right_top(), rect.right_bottom()],
                    Stroke::new(1.0_f32, pal.header_border),
                );
            }
            hdr_p.line_segment(
                [rect.left_bottom(), rect.right_bottom()],
                Stroke::new(1.0_f32, pal.header_border),
            );

            // G06: Aktif filtre altındaki boş satırlar ASLA gizli satır numaralarını tekrarlamaz!
            let phys_num = state.wb.active_sheet().visual_to_physical_row(vr) + 1;
            let text_col = if has_active_filter && vr > header_row {
                pal.filter_row_blue
            } else if in_sel {
                pal.header_active_text
            } else {
                pal.header_text
            };
            hdr_p.text(
                Pos2::new(rect.center().x.round(), rect.center().y.round()),
                Align2::CENTER_CENTER,
                phys_num.to_string(),
                if in_sel {
                    font_header_bold.clone()
                } else {
                    font_header.clone()
                },
                text_col,
            );
        }

        // Sol üst Tümünü Seç köşesi
        let corner_rect = Rect::from_min_size(grid_outer.min, Vec2::new(row_header_w, col_header_h));
        painter.rect_filled(corner_rect, 0.0, pal.header_bg);
        painter.rect_stroke(
            corner_rect,
            0.0,
            Stroke::new(1.0_f32, pal.header_border),
            egui::StrokeKind::Inside,
        );
        let tri = vec![
            Pos2::new(corner_rect.max.x - 4.0, corner_rect.max.y - 4.0),
            Pos2::new(corner_rect.max.x - 13.0, corner_rect.max.y - 4.0),
            Pos2::new(corner_rect.max.x - 4.0, corner_rect.max.y - 13.0),
        ];
        painter.add(egui::Shape::convex_polygon(tri, pal.header_border, Stroke::NONE));
    }

    // 3.5. Aktif Satır/Sütun Sürükle-Boyutlandır Kılavuz Çizgisi ve Canlı Piksel Göstergesi
    if let Some((vr, phys_row, _, _)) = state.resizing_row.as_ref() {
        let (vr, phys_row) = (*vr, *phys_row);
        if let Some(&(_, sy, rh)) = visible_rows_layout.iter().find(|(r, _, _)| *r == vr) {
            let line_y = (sy + rh).round();
            painter.line_segment(
                [Pos2::new(grid_outer.min.x, line_y), Pos2::new(grid_outer.max.x, line_y)],
                Stroke::new(1.5_f32, pal.excel_green_bright),
            );
            let cur_h = state.wb.active_sheet().row_height(phys_row);
            let badge_pos = Pos2::new(
                (cells_rect.min.x + 8.0).min(grid_outer.max.x - 140.0),
                (line_y - 24.0).max(cells_rect.min.y + 4.0),
            );
            let badge_rect = Rect::from_min_size(badge_pos, Vec2::new(124.0, 20.0));
            painter.rect_filled(badge_rect, 4.0, pal.ribbon_card_bg);
            painter.rect_stroke(
                badge_rect,
                4.0,
                Stroke::new(1.0_f32, pal.excel_green_bright),
                egui::StrokeKind::Inside,
            );
            painter.text(
                badge_rect.center(),
                Align2::CENTER_CENTER,
                format!("Yükseklik: {:.0} px", cur_h),
                bold_font(10.5),
                pal.text_primary,
            );
        }
    }
    if let Some((col, _, _)) = state.resizing_col.as_ref() {
        let col = *col;
        if let Some(&(_, sx, cw)) = visible_cols.iter().find(|(c, _, _)| *c == col) {
            let line_x = (sx + cw).round();
            painter.line_segment(
                [Pos2::new(line_x, grid_outer.min.y), Pos2::new(line_x, grid_outer.max.y)],
                Stroke::new(1.5_f32, pal.excel_green_bright),
            );
            let cur_w = state.wb.active_sheet().col_width(col);
            let badge_pos = Pos2::new(
                (line_x + 6.0).min(grid_outer.max.x - 132.0),
                cells_rect.min.y + 4.0,
            );
            let badge_rect = Rect::from_min_size(badge_pos, Vec2::new(122.0, 20.0));
            painter.rect_filled(badge_rect, 4.0, pal.ribbon_card_bg);
            painter.rect_stroke(
                badge_rect,
                4.0,
                Stroke::new(1.0_f32, pal.excel_green_bright),
                egui::StrokeKind::Inside,
            );
            painter.text(
                badge_rect.center(),
                Align2::CENTER_CENTER,
                format!("Genişlik: {:.0} px", cur_w),
                bold_font(10.5),
                pal.text_primary,
            );
        }
    }

    // 4. Hücre İçi Canlı Düzenleme (Sıfır komşu taşması + Alt+Enter çok satırlı + 3-mod ayrımı + renkli sözdizimi!)
    // Yalnızca klavye odağına sahip aktif bölme (Yan Yana / Bölünmüş Görünümde çift editör çakışmasını önler!)
    if handle_keyboard {
        state.last_inline_edit_rect = None;
    }
    if handle_keyboard && state.editing {
        let anchor = state.selection.anchor;
        if let (Some(&(_, sx, cw)), Some(&(_, sy, rh))) = (
            visible_cols.iter().find(|(c, _, _)| *c == anchor.col),
            visible_rows_layout.iter().find(|(r, _, _)| *r == anchor.row),
        ) {
            // Hücre genişliği: kesinlikle aktif hücrenin (veya birleştirilmişse tam birleştirme bloğunun) görsel genişliği!
            // ASLA `.max(120.0)` ile komşu sütunun üzerine taşmaz!
            let (cell_span_w, cell_span_h) = {
                let sh = state.wb.active_sheet();
                let pr = sh.visual_to_physical_row(anchor.row);
                if let Some((mr0, mc0, mr1, mc1)) = sh.find_merge(pr, anchor.col) {
                    if mr0 as usize == pr && mc0 as usize == anchor.col {
                        let mw: f32 = (mc0 as usize..=mc1 as usize)
                            .filter(|&cc| !sh.is_col_hidden(cc))
                            .map(|cc| (sh.col_width(cc) * zoom).round())
                            .sum();
                        let mh: f32 = (mr0 as usize..=mr1 as usize)
                            .map(|rr| RowMetrics::row_pixel_height(sh, rr, zoom, row_h))
                            .sum();
                        (mw.max(cw), mh.max(rh))
                    } else {
                        (cw, rh)
                    }
                } else {
                    (cw, rh)
                }
            };
            let explicit_lines = state.edit_buffer.split('\n').count().max(1);
            let inline_font_px = scaled_cell_font_px(11.0, zoom);
            let line_h = inline_font_px + (4.0 * zoom).max(1.5);
            let wanted_h = if explicit_lines > 1 {
                cell_span_h.max(explicit_lines as f32 * line_h + (6.0 * zoom).max(2.0))
            } else {
                cell_span_h
            };
            let min_edit_h = (row_h - 1.0).clamp(10.0, 18.0);
            let max_h = (cells_rect.max.y - sy - 1.0).max(min_edit_h);
            let max_w = (cells_rect.max.x - sx - 1.0).max(16.0);
            let edit_w = (cell_span_w - 2.0).clamp(16.0, max_w);
            let edit_h = (wanted_h - 2.0).clamp(min_edit_h, max_h);
            let edit_rect = Rect::from_min_size(
                Pos2::new(sx + 1.0, sy + 1.0),
                Vec2::new(edit_w, edit_h),
            );
            state.last_inline_edit_rect = Some(edit_rect);

            let inline_id = egui::Id::new("inline_cell_editor_input");
            // Tüm yön tuşlarını, Tab ve Escape'i hem düz hem formül düzenlemede kilitle → odak ASLA şeride kaçmaz!
            if ui.ctx().memory(|m| m.has_focus(inline_id)) {
                ui.ctx().memory_mut(|m| {
                    m.set_focus_lock_filter(
                        inline_id,
                        egui::EventFilter {
                            tab: true,
                            vertical_arrows: true,
                            horizontal_arrows: true,
                            escape: true,
                        },
                    );
                });
            }

            let tab_completed =
                crate::formula_ui::handle_formula_keys_before_textedit(ui.ctx(), state, inline_id);

            // Alt+Enter, Shift+Enter, düz Enter, Tab, Escape ve 3-modlu ok tuşlarını TextEdit görmeden önce işle!
            let alt_enter = ui.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::Enter));
            if alt_enter {
                let char_pos = egui::TextEdit::load_state(ui.ctx(), inline_id)
                    .and_then(|ts| ts.cursor.char_range())
                    .map(|r| r.primary.index)
                    .unwrap_or_else(|| state.edit_buffer.chars().count());
                let byte_pos = state
                    .edit_buffer
                    .char_indices()
                    .nth(char_pos)
                    .map(|(b, _)| b)
                    .unwrap_or(state.edit_buffer.len());
                state.edit_buffer.insert(byte_pos, '\n');
                if let Some(mut ts) = egui::TextEdit::load_state(ui.ctx(), inline_id) {
                    let next_c = egui::text::CCursor::new(char_pos + 1);
                    ts.cursor
                        .set_char_range(Some(egui::text::CCursorRange::one(next_c)));
                    ts.store(ui.ctx(), inline_id);
                }
                ui.ctx().memory_mut(|m| m.request_focus(inline_id));
            }

            let shift_enter = !alt_enter
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::Enter));
            let plain_enter = !alt_enter
                && !shift_enter
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
            let esc_pressed = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            let tab_pressed = !tab_completed
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab));

            // 3-Modlu ok tuşu davranışı:
            // - Formül Düzenleme (`Başvuru Seç`): yalnızca `formula_can_pick_cell` ise başvuru seç/genişlet!
            // - Düz Metin (Doğrudan yazarak / Enter Modu): ok tuşu onaylar ve komşu hücreye geçer!
            // - Düz Metin (`F2` / çift-tık Düzenle Modu): ok tuşları metin içinde imleç hareket ettirir (ASLA başvuru eklemez)!
            let mut arrow_commit_move: Option<(isize, isize)> = None;
            let is_formula_now = state.edit_buffer.trim_start().starts_with('=');
            if !alt_enter && !shift_enter && !plain_enter && !esc_pressed && !tab_pressed {
                if is_formula_now {
                    if crate::formula_ui::formula_can_pick_cell(state, false)
                        && !crate::formula_ui::has_active_formula_autocomplete(state)
                    {
                        let shift_mod = ui.input(|i| i.modifiers.shift);
                        let mods = if shift_mod {
                            egui::Modifiers::SHIFT
                        } else {
                            egui::Modifiers::NONE
                        };
                        let delta = ui.input_mut(|i| {
                            if i.consume_key(mods, egui::Key::ArrowDown) {
                                Some((1isize, 0isize))
                            } else if i.consume_key(mods, egui::Key::ArrowUp) {
                                Some((-1, 0))
                            } else if i.consume_key(mods, egui::Key::ArrowRight) {
                                Some((0, 1))
                            } else if i.consume_key(mods, egui::Key::ArrowLeft) {
                                Some((0, -1))
                            } else {
                                None
                            }
                        });
                        if let Some((dr, dc)) = delta {
                            crate::formula_ui::step_formula_arrow_pick(
                                state,
                                dr,
                                dc,
                                shift_mod,
                                vis_rows_total,
                                col_count,
                            );
                        }
                    }
                } else if state.edit_started_by_typing {
                    arrow_commit_move = ui.input_mut(|i| {
                        if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                            Some((1isize, 0isize))
                        } else if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                            Some((-1, 0))
                        } else if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) {
                            Some((0, 1))
                        } else if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft) {
                            Some((0, -1))
                        } else {
                            None
                        }
                    });
                }
            }

            if esc_pressed {
                state.cancel_edit();
            } else if shift_enter {
                if state.commit_edit() {
                    let up = step_visible_row(
                        state.wb.active_sheet(),
                        state.selection.anchor.row,
                        -1,
                        vis_rows_total,
                    );
                    let c = state.selection.anchor.col;
                    state.selection.set_single(up, c);
                    state.sync_formula_bar_from_selection();
                    state.ensure_cell_visible(up, c);
                }
            } else if plain_enter {
                if state.commit_edit() {
                    state.advance_selection_after_enter(vis_rows_total, col_count);
                }
            } else if tab_pressed {
                if state.commit_edit() {
                    let next_c = step_visible_col(
                        state.wb.active_sheet(),
                        anchor.col,
                        1,
                        col_count,
                    );
                    state.selection.set_single(anchor.row, next_c);
                    state.sync_formula_bar_from_selection();
                    state.ensure_cell_visible(anchor.row, next_c);
                }
            } else if let Some((dr, dc)) = arrow_commit_move {
                if state.commit_edit() {
                    let nr = if dr != 0 {
                        step_visible_row(state.wb.active_sheet(), anchor.row, dr, vis_rows_total)
                    } else {
                        anchor.row
                    };
                    let nc = if dc != 0 {
                        step_visible_col(state.wb.active_sheet(), anchor.col, dc, col_count)
                    } else {
                        anchor.col
                    };
                    state.selection.set_single(nr, nc);
                    state.sync_formula_bar_from_selection();
                    state.ensure_cell_visible(nr, nc);
                }
            } else {
                let inline_text_col = pal.text_primary;
                let inline_dark = pal.dark;
                let inline_font = regular_font(inline_font_px);
                let inline_margin = egui::Margin::symmetric(
                    (3.0 * zoom).round().clamp(1.0, 4.0) as i8,
                    if zoom < 0.75 { 0 } else { 1 },
                );
                let mut inline_layouter =
                    |ui: &egui::Ui, buf: &str, _wrap_width: f32| {
                        let job = crate::formula_ui::build_formula_syntax_layout_job(
                            buf,
                            inline_font.clone(),
                            inline_text_col,
                            f32::INFINITY,
                            inline_dark,
                        );
                        ui.fonts(|f| f.layout_job(job))
                    };

                egui::Area::new(egui::Id::new("inline_cell_editor"))
                    .fixed_pos(edit_rect.min)
                    .order(egui::Order::Foreground)
                    .show(ui.ctx(), |ui| {
                        ui.set_max_width(edit_rect.width());
                        ui.set_max_height(edit_rect.height());
                        ui.set_clip_rect(edit_rect.intersect(cells_rect));
                        let resp = ui.add_sized(
                            edit_rect.size(),
                            egui::TextEdit::multiline(&mut state.edit_buffer)
                                .id(inline_id)
                                .desired_width((edit_rect.width() - 6.0).max(12.0))
                                .desired_rows(explicit_lines.min(8))
                                .clip_text(true)
                                .font(regular_font(inline_font_px))
                                .frame(true)
                                .margin(inline_margin)
                                .layouter(&mut inline_layouter),
                        );
                        if !state.formula_picking_drag {
                            let ptr = ui.input(|i| i.pointer.hover_pos());
                            let over_popup = ptr
                                .zip(state.formula_popup_rect)
                                .map(|(p, r)| r.contains(p))
                                .unwrap_or(false);
                            let over_tabs = ptr
                                .zip(state.last_sheet_tab_bar_rect)
                                .map(|(p, r)| r.contains(p))
                                .unwrap_or(false);
                            if !over_popup && !over_tabs && !resp.has_focus() {
                                resp.request_focus();
                            }
                        }
                        crate::formula_ui::apply_cursor_to_end_if_needed(ui.ctx(), state, inline_id);
                        if resp.changed() {
                            if let Some((_, b1, _, _, _, _)) = state.formula_pick_range {
                                let still_tail = b1 == state.edit_buffer.len()
                                    || state
                                        .edit_buffer
                                        .get(b1..)
                                        .map(|tail| tail.trim() == ")")
                                        .unwrap_or(false);
                                if !still_tail {
                                    state.formula_pick_range = None;
                                }
                            }
                        }

                        // Hücre içi formül düzenlerken canlı öneri listesi (↑↓ + Tab + açıklama) ve parametre ipucu!
                        let mut inline_ac_accepted = tab_completed;
                        if state.edit_buffer.trim_start().starts_with('=') {
                            let ac_pos = Pos2::new(edit_rect.min.x, edit_rect.max.y + 3.0);
                            if crate::formula_ui::draw_formula_assist_popup(
                                ui.ctx(),
                                state,
                                &pal,
                                ac_pos,
                                inline_id,
                                "inline_formula_ac_popup",
                            ) {
                                inline_ac_accepted = true;
                            }
                            if inline_ac_accepted {
                                crate::formula_ui::apply_cursor_to_end_if_needed(
                                    ui.ctx(),
                                    state,
                                    inline_id,
                                );
                            }
                        }
                    });
            }
        }
    }

    // 5. Sağ tık menüsü `context_menu::draw_context_menu` ile (Hücre / Satır Başlığı / Sütun Başlığı + Mini Toolbar) çizilir.

    // 6. 64-bit Kaydırma Çubukları
    draw_vertical_scrollbar(
        ui,
        &pal,
        Rect::from_min_max(
            Pos2::new(grid_outer.max.x, cells_rect.min.y),
            Pos2::new(avail.max.x, grid_outer.max.y),
        ),
        &mut state.scroll_y,
        max_scroll_y,
        cells_rect.height() as f64,
        total_content_h,
    );
    draw_horizontal_scrollbar(
        ui,
        &pal,
        Rect::from_min_max(
            Pos2::new(cells_rect.min.x, grid_outer.max.y),
            Pos2::new(grid_outer.max.x, avail.max.y),
        ),
        &mut state.scroll_x,
        max_scroll_x,
        cells_rect.width() as f64,
        total_content_w,
    );

    // 6.5. Kaydırma çubuğu köşeleri (Sağ-Üst, Sol-Alt, Sağ-Alt) — tüm 5 temada 0 siyah OpenGL köşe artifaktı!
    if col_header_h > 0.0 {
        let tr_corner = Rect::from_min_max(
            Pos2::new(grid_outer.max.x, grid_outer.min.y),
            Pos2::new(avail.max.x, cells_rect.min.y),
        );
        avail_painter.rect_filled(tr_corner, 0.0, pal.header_bg);
        avail_painter.line_segment(
            [tr_corner.left_top(), tr_corner.left_bottom()],
            Stroke::new(1.0_f32, pal.ribbon_border),
        );
        avail_painter.line_segment(
            [tr_corner.left_bottom(), tr_corner.right_bottom()],
            Stroke::new(1.0_f32, pal.header_border),
        );
    }
    if row_header_w > 0.0 {
        let bl_corner = Rect::from_min_max(
            Pos2::new(grid_outer.min.x, grid_outer.max.y),
            Pos2::new(cells_rect.min.x, avail.max.y),
        );
        avail_painter.rect_filled(bl_corner, 0.0, pal.scrollbar_track);
        avail_painter.line_segment(
            [bl_corner.left_top(), bl_corner.right_top()],
            Stroke::new(1.0_f32, pal.ribbon_border),
        );
        avail_painter.line_segment(
            [bl_corner.right_top(), bl_corner.right_bottom()],
            Stroke::new(1.0_f32, pal.header_border),
        );
    }
    let br_corner = Rect::from_min_max(
        Pos2::new(grid_outer.max.x, grid_outer.max.y),
        Pos2::new(avail.max.x, avail.max.y),
    );
    avail_painter.rect_filled(br_corner, 0.0, pal.scrollbar_track);
    avail_painter.line_segment(
        [br_corner.left_top(), br_corner.right_top()],
        Stroke::new(1.0_f32, pal.ribbon_border),
    );
    avail_painter.line_segment(
        [br_corner.left_top(), br_corner.left_bottom()],
        Stroke::new(1.0_f32, pal.ribbon_border),
    );
}

#[allow(clippy::too_many_arguments)]
fn handle_grid_pointer(
    ui: &mut Ui,
    response: &Response,
    state: &mut AppState,
    grid_outer: Rect,
    cells_rect: Rect,
    row_header_w: f32,
    col_header_h: f32,
    _row_h: f32,
    zoom: f32,
    filter_enabled: bool,
    header_row: usize,
    row_metrics: &RowMetrics,
    frozen_w: f32,
    freeze_cols: usize,
    visible_cols: &[(usize, f32, f32)],
    visible_rows_layout: &[(usize, f32, f32)],
    vis_rows_total: usize,
    col_count: usize,
    max_scroll_y: f64,
    max_scroll_x: f64,
) {
    if state.any_modal_open() {
        return;
    }

    // Doldurma Tutamacı (Fill Handle) sürükleme kontrolü + kenar otomatik kaydırma + Escape iptali!
    if let Some((sr0, sr1, sc0, sc1, mut tr, mut tc)) = state.fill_handle_drag {
        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            state.fill_handle_drag = None;
            state.last_fill_preview_rect = None;
            return;
        }
        if ui.input(|i| i.pointer.primary_down()) {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                let scroll_top = cells_rect.min.y + row_metrics.frozen_h;
                let scroll_bot = cells_rect.max.y;
                let scroll_left = cells_rect.min.x + frozen_w;
                let scroll_right = cells_rect.max.x;
                let edge_y = 28.0_f32;
                let edge_x = 34.0_f32;

                if pos.y > scroll_bot - edge_y && state.scroll_y < max_scroll_y {
                    let depth = (pos.y - (scroll_bot - edge_y)).max(0.0);
                    let speed = (depth * 0.65 + 6.0).min(110.0) as f64;
                    state.scroll_y = (state.scroll_y + speed).clamp(0.0, max_scroll_y);
                    ui.ctx().request_repaint();
                } else if pos.y < scroll_top + edge_y && state.scroll_y > 0.0 {
                    let depth = ((scroll_top + edge_y) - pos.y).max(0.0);
                    let speed = (depth * 0.65 + 6.0).min(110.0) as f64;
                    state.scroll_y = (state.scroll_y - speed).clamp(0.0, max_scroll_y);
                    ui.ctx().request_repaint();
                }
                if pos.x > scroll_right - edge_x && state.scroll_x < max_scroll_x {
                    let depth = (pos.x - (scroll_right - edge_x)).max(0.0);
                    let speed = (depth * 0.65 + 6.0).min(110.0) as f64;
                    state.scroll_x = (state.scroll_x + speed).clamp(0.0, max_scroll_x);
                    ui.ctx().request_repaint();
                } else if pos.x < scroll_left + edge_x && state.scroll_x > 0.0 {
                    let depth = ((scroll_left + edge_x) - pos.x).max(0.0);
                    let speed = (depth * 0.65 + 6.0).min(110.0) as f64;
                    state.scroll_x = (state.scroll_x - speed).clamp(0.0, max_scroll_x);
                    ui.ctx().request_repaint();
                }

                let hit_vr = visible_rows_layout
                    .iter()
                    .find(|&&(_, sy, rh)| pos.y >= sy && pos.y < sy + rh)
                    .map(|&(vr, _, _)| vr)
                    .unwrap_or_else(|| {
                        if pos.y <= scroll_top + edge_y {
                            visible_rows_layout.first().map(|&(vr, _, _)| vr).unwrap_or(0)
                        } else {
                            let rel_y = (pos.y - scroll_top) as f64 + state.scroll_y;
                            let (idx, _) = row_metrics.row_at_scroll_y(rel_y);
                            idx.min(vis_rows_total.saturating_sub(1))
                        }
                    });

                let hit_c = visible_cols
                    .iter()
                    .find(|&&(_, sx, cw)| pos.x >= sx && pos.x < sx + cw)
                    .map(|&(c, _, _)| c)
                    .unwrap_or_else(|| {
                        if pos.x >= scroll_right - edge_x {
                            visible_cols.last().map(|&(c, _, _)| c).unwrap_or(tc)
                        } else if pos.x <= scroll_left + edge_x {
                            visible_cols.first().map(|&(c, _, _)| c).unwrap_or(0)
                        } else {
                            sc1
                        }
                    });

                // Yalnızca baskın eksene doğru doldur (Aşağı, Yukarı, Sağa ve Sola sürükleme destekli)
                let vert_dist = if hit_vr > sr1 {
                    hit_vr - sr1
                } else if hit_vr < sr0 {
                    sr0 - hit_vr
                } else {
                    0
                };
                let horiz_dist = if hit_c > sc1 {
                    hit_c - sc1
                } else if hit_c < sc0 {
                    sc0 - hit_c
                } else {
                    0
                };
                if vert_dist >= horiz_dist {
                    tr = if hit_vr > sr1 || hit_vr < sr0 {
                        hit_vr
                    } else {
                        sr1
                    };
                    tc = sc1;
                } else {
                    tc = if hit_c > sc1 || hit_c < sc0 {
                        hit_c
                    } else {
                        sc1
                    };
                    tr = sr1;
                }
                state.fill_handle_drag = Some((sr0, sr1, sc0, sc1, tr, tc));
            }
        } else {
            state.fill_handle_drag = None;
            if tr != sr1 || tc != sc1 {
                state.apply_fill_handle((sr0, sr1, sc0, sc1), tr, tc);
                return;
            }
            if !response.double_clicked() {
                return;
            }
        }
        if state.fill_handle_drag.is_some() {
            return;
        }
    }

    // Seçim kenarından sürükle-bırak hücre taşıma kontrolü
    if let Some((sr0, sr1, sc0, sc1, mut tr, mut tc)) = state.move_cells_drag {
        ui.ctx().set_cursor_icon(CursorIcon::Move);
        if ui.input(|i| i.pointer.primary_down()) {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                if let Some(&(vr, _, _)) = visible_rows_layout
                    .iter()
                    .find(|&&(_, sy, rh)| pos.y >= sy && pos.y < sy + rh)
                {
                    tr = vr;
                }
                if let Some(&(c, _, _)) = visible_cols
                    .iter()
                    .find(|&&(_, sx, cw)| pos.x >= sx && pos.x < sx + cw)
                {
                    tc = c;
                }
                state.move_cells_drag = Some((sr0, sr1, sc0, sc1, tr, tc));
            }
        } else {
            state.move_cells_drag = None;
            state.move_cell_block((sr0, sr1, sc0, sc1), tr, tc);
        }
        return;
    }

    // Başlık ayırıcı kenarına ÇİFT TIKLAMA → Otomatik Sığdır (drag-resize'dan ÖNCE kontrol edilir, ASLA ölü kod olmaz!)
    if response.double_clicked() {
        if let Some(pos) = ui.input(|i| i.pointer.hover_pos().or_else(|| i.pointer.interact_pos())) {
            // Sütun başlığı sağ kenarı çift tık (5.5px tolerans)
            if pos.y >= grid_outer.min.y && pos.y <= cells_rect.min.y && pos.x >= cells_rect.min.x {
                if let Some(&(c, _, _)) = visible_cols
                    .iter()
                    .find(|&&(_, sx, cw)| (pos.x - (sx + cw)).abs() <= 5.5)
                {
                    state.pending_col_resize = None;
                    state.resizing_col = None;
                    let s_idx = state.wb.active_sheet;
                    let target_cols: Vec<usize> =
                        if state.is_full_col_selection && state.is_col_selected(c) {
                            state.selected_cols()
                        } else {
                            vec![c]
                        };
                    let mut changes = Vec::new();
                    let mut last_w = 100.0;
                    for tc in target_cols {
                        let prev_w = state.wb.sheets[s_idx].col_width(tc);
                        let pool = &state.wb.string_pool;
                        let st = &state.wb.style_table;
                        state.wb.sheets[s_idx].auto_fit_col(tc, pool, st);
                        last_w = state.wb.sheets[s_idx].col_width(tc);
                        if (prev_w - last_w).abs() > 0.1 {
                            changes.push((tc, prev_w, last_w));
                        }
                    }
                    if !changes.is_empty() {
                        state.wb.undo_stack.push(anvilgrid_core::UndoAction::SetColWidths {
                            sheet_idx: s_idx,
                            changes,
                        });
                        state.wb.dirty = true;
                    }
                    state.status_message = format!(
                        "Sütun {} otomatik sığdırıldı ({:.0} px)",
                        col_index_to_letters(c),
                        last_w
                    );
                    return;
                }
            }
            // Satır başlığı alt kenarı çift tık (5.5px tolerans)
            if row_header_w > 0.0
                && pos.x >= grid_outer.min.x
                && pos.x <= cells_rect.min.x
                && pos.y >= cells_rect.min.y
                && pos.y <= grid_outer.max.y
            {
                if let Some(&(vr, _, _)) = visible_rows_layout
                    .iter()
                    .find(|&&(_, sy, rh)| (pos.y - (sy + rh)).abs() <= 5.5)
                {
                    state.pending_row_resize = None;
                    state.resizing_row = None;
                    let s_idx = state.wb.active_sheet;
                    let pr = state.wb.sheets[s_idx].visual_to_physical_row(vr);
                    let target_rows: Vec<usize> =
                        if state.is_full_row_selection && state.is_visual_row_selected(vr) {
                            state
                                .selected_visual_rows()
                                .into_iter()
                                .map(|r| state.wb.sheets[s_idx].visual_to_physical_row(r))
                                .collect()
                        } else {
                            vec![pr]
                        };
                    let mut changes = Vec::new();
                    let mut last_h = DEFAULT_ROW_HEIGHT;
                    for tr in target_rows {
                        let prev_h = state.wb.sheets[s_idx].row_height(tr);
                        let pool = &state.wb.string_pool;
                        let st = &state.wb.style_table;
                        last_h = state.wb.sheets[s_idx].auto_fit_row(tr, pool, st);
                        if (prev_h - last_h).abs() > 0.1 {
                            changes.push((tr, prev_h, last_h));
                        }
                    }
                    if !changes.is_empty() {
                        state.wb.undo_stack.push(anvilgrid_core::UndoAction::SetRowHeights {
                            sheet_idx: s_idx,
                            changes,
                        });
                        state.wb.dirty = true;
                    }
                    state.status_message = format!(
                        "Satır {} otomatik sığdırıldı ({:.0} px)",
                        pr + 1,
                        last_h
                    );
                    return;
                }
            }
        }
    }

    // Aktif sütun genişliği sürüklemesi (tüm hover kontrollerinden ÖNCE — sıfır imleç titremesi!)
    if let Some((col, start_x, init_cols)) = state.resizing_col.clone() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        if ui.input(|i| i.pointer.primary_down()) {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                if (pos.x - start_x).abs() > 2.0 {
                    let base_w = init_cols
                        .iter()
                        .find(|&&(c, _)| c == col)
                        .map(|&(_, w)| w)
                        .unwrap_or(100.0);
                    let delta = (pos.x - start_x) / zoom;
                    let new_w = (base_w + delta).clamp(24.0, 600.0);
                    let mut changed = false;
                    {
                        let sheet = state.wb.active_sheet_mut();
                        for &(tc, _) in &init_cols {
                            if (sheet.col_width(tc) - new_w).abs() > 0.1 {
                                sheet.set_col_width(tc, new_w);
                                changed = true;
                            }
                        }
                    }
                    if changed {
                        state.wb.dirty = true;
                    }
                    state.status_message = format!(
                        "Sütun {} genişliği: {:.0} px",
                        col_index_to_letters(col),
                        new_w
                    );
                }
            }
            return;
        } else {
            let s_idx = state.wb.active_sheet;
            let mut changes = Vec::new();
            for (tc, old_w) in init_cols {
                let new_w = state.wb.sheets[s_idx].col_width(tc);
                if (old_w - new_w).abs() > 0.1 {
                    changes.push((tc, old_w, new_w));
                }
            }
            state.resizing_col = None;
            if !changes.is_empty() {
                state.wb.undo_stack.push(anvilgrid_core::UndoAction::SetColWidths {
                    sheet_idx: s_idx,
                    changes,
                });
                state.wb.dirty = true;
                return;
            }
        }
    }

    // Aktif satır yüksekliği sürüklemesi (tüm hover kontrollerinden ÖNCE — sıfır imleç titremesi!)
    if let Some((_vr, phys_row, start_y, init_rows)) = state.resizing_row.clone() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
        if ui.input(|i| i.pointer.primary_down()) {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                if (pos.y - start_y).abs() > 2.0 {
                    let base_h = init_rows
                        .iter()
                        .find(|&&(r, _)| r == phys_row)
                        .map(|&(_, h)| h)
                        .unwrap_or(DEFAULT_ROW_HEIGHT);
                    let delta = (pos.y - start_y) / zoom;
                    let new_h = (base_h + delta).clamp(14.0, 640.0);
                    let mut changed = false;
                    {
                        let sheet = state.wb.active_sheet_mut();
                        for &(pr, _) in &init_rows {
                            if (sheet.row_height(pr) - new_h).abs() > 0.1 {
                                sheet.set_row_height(pr, new_h);
                                changed = true;
                            }
                        }
                    }
                    if changed {
                        state.wb.dirty = true;
                    }
                    state.status_message =
                        format!("Satır {} yüksekliği: {:.0} px", phys_row + 1, new_h);
                }
            }
            return;
        } else {
            let s_idx = state.wb.active_sheet;
            let mut changes = Vec::new();
            for (pr, old_h) in init_rows {
                let new_h = state.wb.sheets[s_idx].row_height(pr);
                if (old_h - new_h).abs() > 0.1 {
                    changes.push((pr, old_h, new_h));
                }
            }
            state.resizing_row = None;
            if !changes.is_empty() {
                state.wb.undo_stack.push(anvilgrid_core::UndoAction::SetRowHeights {
                    sheet_idx: s_idx,
                    changes,
                });
                state.wb.dirty = true;
                return;
            }
        }
    }

    // Aktif hücre / satır başlığı / sütun başlığı sürükleme seçimi
    // (Tüm hover imleç kontrollerinden ÖNCE çalışır → sürüklerken imleç ASLA sapıtmaz/titremez!)
    if state.is_row_header_drag || state.is_col_header_drag || state.is_dragging_selection {
        // MS Excel gibi hücre sürüklemede artı (+), başlık sürüklemede klasik ok imleci!
        ui.ctx().set_cursor_icon(if state.is_dragging_selection {
            CursorIcon::Crosshair
        } else {
            CursorIcon::Default
        });
        if ui.input(|i| i.pointer.primary_down()) {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                let frozen_h = row_metrics.frozen_h;
                let scroll_top = cells_rect.min.y + frozen_h;
                let scroll_bot = cells_rect.max.y;
                let edge_y = 28.0_f32;
                let edge_x = 34.0_f32;
                if !state.is_col_header_drag {
                    if pos.y > scroll_bot - edge_y && state.scroll_y < max_scroll_y {
                        let depth = (pos.y - (scroll_bot - edge_y)).max(0.0);
                        let speed = (depth * 0.65 + 6.0).min(120.0) as f64;
                        state.scroll_y = (state.scroll_y + speed).clamp(0.0, max_scroll_y);
                        ui.ctx().request_repaint();
                    } else if pos.y < scroll_top + edge_y && state.scroll_y > 0.0 {
                        let depth = ((scroll_top + edge_y) - pos.y).max(0.0);
                        let speed = (depth * 0.65 + 6.0).min(120.0) as f64;
                        state.scroll_y = (state.scroll_y - speed).clamp(0.0, max_scroll_y);
                        ui.ctx().request_repaint();
                    }
                }
                if state.is_col_header_drag || state.is_dragging_selection {
                    let scroll_left = cells_rect.min.x + frozen_w;
                    let scroll_right = cells_rect.max.x;
                    if pos.x > scroll_right - edge_x && state.scroll_x < max_scroll_x {
                        let depth = (pos.x - (scroll_right - edge_x)).max(0.0);
                        let speed = (depth * 0.65 + 6.0).min(120.0) as f64;
                        state.scroll_x = (state.scroll_x + speed).clamp(0.0, max_scroll_x);
                        ui.ctx().request_repaint();
                    } else if pos.x < scroll_left + edge_x && state.scroll_x > 0.0 {
                        let depth = ((scroll_left + edge_x) - pos.x).max(0.0);
                        let speed = (depth * 0.65 + 6.0).min(120.0) as f64;
                        state.scroll_x = (state.scroll_x - speed).clamp(0.0, max_scroll_x);
                        ui.ctx().request_repaint();
                    }
                }

                let target_vr = if let Some(&(vr, _, _)) = visible_rows_layout
                    .iter()
                    .find(|&&(_, sy, rh)| pos.y >= sy && pos.y < sy + rh)
                {
                    vr
                } else {
                    let rel_y = (pos.y - scroll_top) as f64 + state.scroll_y;
                    let (idx, _) = row_metrics.row_at_scroll_y(rel_y);
                    idx.min(vis_rows_total.saturating_sub(1))
                };

                let target_col = visible_cols
                    .iter()
                    .find(|&&(_, sx, cw)| pos.x >= sx && pos.x < sx + cw)
                    .map(|&(c, _, _)| c)
                    .unwrap_or_else(|| {
                        if pos.x < cells_rect.min.x + frozen_w {
                            freeze_cols.saturating_sub(1)
                        } else {
                            visible_cols
                                .last()
                                .map(|&(c, _, _)| c)
                                .unwrap_or(state.selection.focus.col)
                        }
                    });

                if state.is_row_header_drag {
                    let next_focus = CellCoord {
                        row: target_vr,
                        col: col_count.saturating_sub(1),
                    };
                    if state.selection.focus != next_focus {
                        state.selection.focus = next_focus;
                        state.stats_dirty = true;
                    }
                } else if state.is_col_header_drag {
                    let next_focus = CellCoord {
                        row: vis_rows_total.saturating_sub(1),
                        col: target_col,
                    };
                    if state.selection.focus != next_focus {
                        state.selection.focus = next_focus;
                        state.stats_dirty = true;
                    }
                } else {
                    let next_focus = CellCoord {
                        row: target_vr,
                        col: target_col,
                    };
                    if state.selection.focus != next_focus {
                        state.selection.focus = next_focus;
                        state.stats_dirty = true;
                    }
                }
            }
        } else {
            // Sürükleyerek aralık seçimi tamamlandığında Biçim Boyacısı aktifse tüm aralığa uygula!
            if let Some(copied_style) = state.format_painter_style.take() {
                state.apply_style_to_selection(move |st| *st = copied_style.clone());
                state.status_message =
                    "Biçim seçili aralığa uygulandı (Ctrl+Z ile geri alınabilir)".to_string();
            }
            let was_cell_drag = state.is_dragging_selection;
            let is_multi_range = state.selection.anchor != state.selection.focus;
            state.is_dragging_selection = false;
            state.is_row_header_drag = false;
            state.is_col_header_drag = false;
            if is_multi_range {
                state.last_cell_click = None;
            }
            // Gerçek aralık sürüklemesi veya başlık sürüklemesi bittiyse seçimi koruyarak dön.
            // Tek/çift tıklama bırakışında (`double_clicked()` veya tek hücre `clicked()`)
            // aşağıya düş ki hücre içi çift-tık düzenleme, Ctrl+Tık köprü ve filtre oku çalışsın!
            let allow_fallthrough = was_cell_drag
                && (response.double_clicked() || (response.clicked() && !is_multi_range));
            if !allow_fallthrough {
                return;
            }
        }
        if state.is_row_header_drag || state.is_col_header_drag || state.is_dragging_selection {
            return;
        }
    }

    // 0. Formül yazarken fareyle hücre/aralık seçme (MS Excel Point Mode: tıkla = A3, sürükle = A3:A7!)
    if state.formula_picking_drag {
        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        if ui.input(|i| i.pointer.primary_down()) {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                let scroll_top = cells_rect.min.y + row_metrics.frozen_h;
                let scroll_bot = cells_rect.max.y;
                if pos.y > scroll_bot {
                    let speed = ((pos.y - scroll_bot) * 0.7 + 8.0).min(90.0) as f64;
                    state.scroll_y = (state.scroll_y + speed).clamp(0.0, max_scroll_y);
                    ui.ctx().request_repaint();
                } else if pos.y < scroll_top && state.scroll_y > 0.0 {
                    let speed = ((scroll_top - pos.y) * 0.7 + 8.0).min(90.0) as f64;
                    state.scroll_y = (state.scroll_y - speed).clamp(0.0, max_scroll_y);
                    ui.ctx().request_repaint();
                }
                let scroll_left = cells_rect.min.x + frozen_w;
                let scroll_right = cells_rect.max.x;
                if pos.x > scroll_right {
                    let speed = ((pos.x - scroll_right) * 0.7 + 8.0).min(90.0) as f64;
                    state.scroll_x = (state.scroll_x + speed).clamp(0.0, max_scroll_x);
                    ui.ctx().request_repaint();
                } else if pos.x < scroll_left && state.scroll_x > 0.0 {
                    let speed = ((scroll_left - pos.x) * 0.7 + 8.0).min(90.0) as f64;
                    state.scroll_x = (state.scroll_x - speed).clamp(0.0, max_scroll_x);
                    ui.ctx().request_repaint();
                }
                let hit_row = visible_rows_layout
                    .iter()
                    .find(|&&(_, sy, rh)| pos.y >= sy && pos.y < sy + rh)
                    .map(|&(vr, _, _)| vr);
                let hit_col = visible_cols
                    .iter()
                    .find(|&&(_, sx, cw)| pos.x >= sx && pos.x < sx + cw)
                    .map(|&(c, _, _)| c);
                if let (Some(vr), Some(c)) = (hit_row, hit_col) {
                    crate::formula_ui::extend_formula_cell_pick(state, vr, c);
                }
            }
        } else {
            state.formula_picking_drag = false;
            state.formula_cursor_to_end = true;
            if state.formula_bar_focused && !state.editing {
                ui.ctx()
                    .memory_mut(|m| m.request_focus(egui::Id::new("excel_formula_bar_input")));
            }
        }
        return;
    }

    // 0.5. MS Excel tarzı imleç: hücre ızgarası üzerinde artı (+), satır/sütun başlıklarında ok!
    // (Formül çubuğundaki I-Beam sızmaz ve formül öneri penceresinin PointingHand imlecini ASLA ezmez!)
    let ctrl_down = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
    let hover_pos_global = ui.input(|i| i.pointer.hover_pos());
    let over_ac_global = hover_pos_global
        .zip(state.formula_popup_rect)
        .map(|(p, r)| r.contains(p))
        .unwrap_or(false);
    let pointer_on_grid_layer = hover_pos_global
        .map(|p| {
            grid_outer.contains(p)
                && ui.ctx().layer_id_at(p) == Some(response.layer_id)
        })
        .unwrap_or(false);
    if (response.hovered() || response.contains_pointer() || pointer_on_grid_layer) && !over_ac_global {
        let over_cells = hover_pos_global.map(|p| cells_rect.contains(p)).unwrap_or(false);
        ui.ctx().set_cursor_icon(if over_cells {
            CursorIcon::Crosshair
        } else {
            CursorIcon::Default
        });
    }

    if crate::formula_ui::formula_can_pick_cell(state, ctrl_down) {
        if let Some(pos) = ui.input(|i| i.pointer.hover_pos()) {
            let over_ac = state
                .formula_popup_rect
                .map(|r| r.contains(pos))
                .unwrap_or(false);
            let over_inline = if state.editing {
                state
                    .last_inline_edit_rect
                    .map(|er| er.contains(pos))
                    .unwrap_or_else(|| {
                        let anchor = state.selection.anchor;
                        match (
                            visible_cols.iter().find(|(c, _, _)| *c == anchor.col),
                            visible_rows_layout.iter().find(|(r, _, _)| *r == anchor.row),
                        ) {
                            (Some(&(_, sx, cw)), Some(&(_, sy, rh))) => {
                                let er = Rect::from_min_size(
                                    Pos2::new(sx + 1.0, sy + 1.0),
                                    Vec2::new((cw - 2.0).max(16.0), (rh - 2.0).max(18.0)),
                                );
                                er.contains(pos)
                            }
                            _ => false,
                        }
                    })
            } else {
                false
            };
            // `arg_hint` ipucu çubuğu etkileşimsiz Tooltip olduğu için altındaki B1:F2 hücrelerine
            // tıklamak / Ctrl+tıklamak her zaman doğrudan çalışır.
            if cells_rect.contains(pos) && !over_ac && !over_inline {
                ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
                if ui.input(|i| i.pointer.primary_pressed()) {
                    let hit_row = visible_rows_layout
                        .iter()
                        .find(|&&(_, sy, rh)| pos.y >= sy && pos.y < sy + rh)
                        .map(|&(vr, _, _)| vr);
                    let hit_col = visible_cols
                        .iter()
                        .find(|&&(_, sx, cw)| pos.x >= sx && pos.x < sx + cw)
                        .map(|&(c, _, _)| c);
                    if let (Some(vr), Some(c)) = (hit_row, hit_col) {
                        crate::formula_ui::begin_formula_cell_pick(state, vr, c, ctrl_down);
                        return;
                    }
                }
            }
        }
    }

    // Seçim sağ alt köşesindeki yeşil doldurma tutamacı & seçim çerçevesi taşıma kenarları
    // (Yalnızca ızgara doğrudan hover ediliyorsa, basılı sürükleme yokken ve düzenleme kapalıyken çalışır — SIFIR titreme!)
    let allow_hover_handles = response.hovered()
        && state.settings.enable_fill_handle_and_drag
        && !state.editing
        && !state.formula_bar_focused
        && (!ui.input(|i| i.pointer.any_down()) || ui.input(|i| i.pointer.primary_pressed()));
    if allow_hover_handles {
        let (sel_r0, sel_r1, sel_c0, sel_c1) = state.selection.normalized();
        let x0_opt = visible_cols.iter().find(|(c, _, _)| *c == sel_c0).map(|(_, x, _)| *x);
        let x1_opt = visible_cols
            .iter()
            .find(|(c, _, _)| *c == sel_c1)
            .map(|(_, x, w)| *x + *w);
        let y0_opt = visible_rows_layout
            .iter()
            .find(|(r, _, _)| *r == sel_r0)
            .map(|(_, y, _)| *y);
        let y1_opt = visible_rows_layout
            .iter()
            .find(|(r, _, _)| *r == sel_r1)
            .map(|(_, y, h)| *y + *h);
        if let Some(pos) = ui.input(|i| i.pointer.hover_pos()) {
            let over_ac = state
                .formula_popup_rect
                .map(|r| r.contains(pos))
                .unwrap_or(false);
            if !over_ac {
                if let (Some(x1), Some(y1)) = (x1_opt, y1_opt) {
                    let handle_hit = Rect::from_center_size(Pos2::new(x1, y1), Vec2::splat(13.0));
                    if handle_hit.contains(pos) {
                        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
                        if response.double_clicked() {
                            // MS Excel çift-tık otomatik doldurma: komşu sütunun son dolu satırına kadar doldur!
                            let s_idx = state.wb.active_sheet;
                            let mut last_adj = sel_r1;
                            let sheet = &state.wb.sheets[s_idx];
                            let probe_cols: Vec<usize> = [
                                sel_c0.checked_sub(1),
                                Some(sel_c1 + 1).filter(|&c| c < col_count),
                            ]
                            .into_iter()
                            .flatten()
                            .collect();
                            for pc in probe_cols {
                                for vr in (sel_r1 + 1)..vis_rows_total {
                                    let Some(pr) = sheet.filter.physical_row(vr) else {
                                        break;
                                    };
                                    if sheet.columns.get(pc).map(|col| col.is_cell_empty(pr)).unwrap_or(true) {
                                        break;
                                    }
                                    last_adj = last_adj.max(vr);
                                }
                            }
                            if last_adj > sel_r1 {
                                state.apply_fill_handle((sel_r0, sel_r1, sel_c0, sel_c1), last_adj, sel_c1);
                            }
                            return;
                        }
                        if ui.input(|i| i.pointer.primary_pressed()) {
                            state.fill_handle_drag =
                                Some((sel_r0, sel_r1, sel_c0, sel_c1, sel_r1, sel_c1));
                            return;
                        }
                    }
                }
                if !state.is_full_row_selection
                    && !state.is_full_col_selection
                    && cells_rect.contains(pos)
                {
                    if let (Some(x0), Some(x1), Some(y0), Some(y1)) =
                        (x0_opt, x1_opt, y0_opt, y1_opt)
                    {
                        let srect = Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
                        let on_handle =
                            Rect::from_center_size(srect.right_bottom(), Vec2::splat(11.0))
                                .contains(pos);
                        // Sadece yeşil çerçevenin ince 1.8px dış kenarında MS Excel 4-yönlü taşıma imleci
                        let near_h_edge = pos.x >= x0 + 4.0
                            && pos.x <= x1 - 4.0
                            && ((pos.y - y0).abs() <= 1.8 || (pos.y - y1).abs() <= 1.8);
                        let near_v_edge = pos.y >= y0 + 4.0
                            && pos.y <= y1 - 4.0
                            && ((pos.x - x0).abs() <= 1.8 || (pos.x - x1).abs() <= 1.8);
                        if (near_h_edge || near_v_edge) && !on_handle {
                            ui.ctx().set_cursor_icon(CursorIcon::Move);
                            if ui.input(|i| i.pointer.primary_pressed()) {
                                state.move_cells_drag =
                                    Some((sel_r0, sel_r1, sel_c0, sel_c1, sel_r0, sel_c0));
                                return;
                            }
                        }
                    }
                }
            }
        }
    }

    // Sütun/satır başlığı kenarı yeniden boyutlandırma hover'ı (5.5px tolerans + ipucu + 2px eşikli sürükleme!)
    let allow_header_resize_hover = response.hovered()
        && (!ui.input(|i| i.pointer.any_down()) || ui.input(|i| i.pointer.primary_pressed()));
    if allow_header_resize_hover {
        if let Some(pos) = ui.input(|i| i.pointer.hover_pos().or_else(|| i.pointer.interact_pos())) {
            let pal_tip = state.palette();
            // Sütun başlığı sağ kenarı: 5.5px tolerans + hover tooltip + 2px eşikli drag-resize
            if pos.y >= grid_outer.min.y && pos.y <= cells_rect.min.y && pos.x >= cells_rect.min.x {
                for &(c, sx, cw) in visible_cols {
                    if (pos.x - (sx + cw)).abs() <= 5.5 {
                        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                        let tip_pos = Pos2::new(
                            (pos.x + 10.0).min(ui.ctx().screen_rect().max.x - 168.0),
                            (cells_rect.min.y + 4.0).max(grid_outer.min.y + 24.0),
                        );
                        egui::Area::new(egui::Id::new("hdr_autofit_tip"))
                            .order(egui::Order::Tooltip)
                            .interactable(false)
                            .fixed_pos(tip_pos)
                            .show(ui.ctx(), |ui| {
                                egui::Frame::new()
                                    .fill(pal_tip.ribbon_card_bg)
                                    .stroke(Stroke::new(1.0_f32, pal_tip.ribbon_border))
                                    .corner_radius(egui::CornerRadius::same(4))
                                    .inner_margin(egui::Margin::symmetric(7, 3))
                                    .show(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new("Çift tıkla, içeriğe sığdır")
                                                .font(regular_font(10.5))
                                                .color(pal_tip.text_primary),
                                        );
                                    });
                            });
                        if ui.input(|i| i.pointer.primary_pressed()) {
                            let s_idx = state.wb.active_sheet;
                            let target_cols: Vec<usize> =
                                if state.is_full_col_selection && state.is_col_selected(c) {
                                    state.selected_cols()
                                } else {
                                    vec![c]
                                };
                            let init_cols: Vec<(usize, f32)> = target_cols
                                .into_iter()
                                .map(|tc| (tc, state.wb.sheets[s_idx].col_width(tc)))
                                .collect();
                            state.resizing_col = Some((c, pos.x, init_cols));
                            return;
                        }
                        break;
                    }
                }
            }

            // Satır başlığı alt kenarı: 5.5px tolerans + hover tooltip + 2px eşikli drag-resize
            if row_header_w > 0.0
                && pos.x >= grid_outer.min.x
                && pos.x <= cells_rect.min.x
                && pos.y >= cells_rect.min.y
                && pos.y <= grid_outer.max.y
            {
                for &(vr, sy, rh) in visible_rows_layout {
                    if (pos.y - (sy + rh)).abs() <= 5.5 {
                        ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
                        let tip_pos = Pos2::new(
                            (cells_rect.min.x + 6.0).min(ui.ctx().screen_rect().max.x - 168.0),
                            (pos.y - 10.0).max(cells_rect.min.y + 4.0),
                        );
                        egui::Area::new(egui::Id::new("hdr_autofit_tip"))
                            .order(egui::Order::Tooltip)
                            .interactable(false)
                            .fixed_pos(tip_pos)
                            .show(ui.ctx(), |ui| {
                                egui::Frame::new()
                                    .fill(pal_tip.ribbon_card_bg)
                                    .stroke(Stroke::new(1.0_f32, pal_tip.ribbon_border))
                                    .corner_radius(egui::CornerRadius::same(4))
                                    .inner_margin(egui::Margin::symmetric(7, 3))
                                    .show(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new("Çift tıkla, içeriğe sığdır")
                                                .font(regular_font(10.5))
                                                .color(pal_tip.text_primary),
                                        );
                                    });
                            });
                        if ui.input(|i| i.pointer.primary_pressed()) {
                            let s_idx = state.wb.active_sheet;
                            let pr = state.wb.sheets[s_idx].visual_to_physical_row(vr);
                            let target_rows: Vec<usize> =
                                if state.is_full_row_selection && state.is_visual_row_selected(vr) {
                                    state
                                        .selected_visual_rows()
                                        .into_iter()
                                        .map(|r| state.wb.sheets[s_idx].visual_to_physical_row(r))
                                        .collect()
                                } else {
                                    vec![pr]
                                };
                            let init_rows: Vec<(usize, f32)> = target_rows
                                .into_iter()
                                .map(|tr| (tr, state.wb.sheets[s_idx].row_height(tr)))
                                .collect();
                            state.resizing_row = Some((vr, pr, pos.y, init_rows));
                            return;
                        }
                        break;
                    }
                }
            }
        }
    }

    // Sağ tık: MS Excel 365 Hücre / Satır Başlığı / Sütun Başlığı menüsünü + Mini Toolbar'ı aç!
    // Seçili satıra/hücreye sağ tıklandıysa çoklu seçimi KORUR; dışına tıklandıysa önce onu seçer.
    if response.secondary_clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            // 1. Sütun başlığı sağ tıkı
            if pos.y < cells_rect.min.y && pos.x >= cells_rect.min.x {
                if let Some(&(c, _, _)) = visible_cols
                    .iter()
                    .find(|&&(_, sx, cw)| pos.x >= sx && pos.x < sx + cw)
                {
                    let (_, _, sc0, sc1) = state.selection.normalized();
                    if !(c >= sc0 && c <= sc1) {
                        state.selected_extra_rows.clear();
                        state.selection.anchor = CellCoord { row: 0, col: c };
                        state.selection.focus = CellCoord {
                            row: vis_rows_total.saturating_sub(1),
                            col: c,
                        };
                        state.is_full_row_selection = false;
                        state.sync_formula_bar_from_selection();
                    }
                    state.open_context_menu(ContextMenuTarget::ColHeader { col: c }, pos, Vec::new());
                    return;
                }
            }
            // 2. Satır başlığı veya hücre sağ tıkı
            if let Some(&(vr, _, _)) = visible_rows_layout
                .iter()
                .find(|&&(_, sy, rh)| pos.y >= sy && pos.y < sy + rh)
            {
                let pr = state.wb.active_sheet().visual_to_physical_row(vr);
                if pos.x < cells_rect.min.x {
                    if !state.is_visual_row_selected(vr) {
                        state.selected_extra_rows.clear();
                        state.selection.anchor = CellCoord { row: vr, col: 0 };
                        state.selection.focus = CellCoord {
                            row: vr,
                            col: col_count.saturating_sub(1),
                        };
                        state.is_full_row_selection = true;
                        state.sync_formula_bar_from_selection();
                    }
                    state.open_context_menu(ContextMenuTarget::RowHeader { phys_row: pr }, pos, Vec::new());
                    return;
                } else if let Some(&(c, _, _)) = visible_cols
                    .iter()
                    .find(|&&(_, sx, cw)| pos.x >= sx && pos.x < sx + cw)
                {
                    let (sr0, sr1, sc0, sc1) = state.selection.normalized();
                    let in_sel = (vr >= sr0 && vr <= sr1 && c >= sc0 && c <= sc1)
                        || state.selected_extra_rows.contains(&vr);
                    if !in_sel {
                        state.selected_extra_rows.clear();
                        state.selection.set_single(vr, c);
                        state.is_full_row_selection = false;
                        state.sync_formula_bar_from_selection();
                    }
                    let unique_list = collect_column_pick_list(state, c);
                    state.open_context_menu(
                        ContextMenuTarget::Cell {
                            phys_row: pr,
                            col: c,
                        },
                        pos,
                        unique_list,
                    );
                    return;
                }
            }
        }
    }

    // Sürükle-seçim kararlılığı (Issue #05): `drag_started()` sırasında `press_origin()` kullanılarak
    // başlangıç çıpası (`anchor`, ör. A1) ASLA sürükleme eşiğinden sonraki hücreye kaymaz!
    let primary_pressed_in_grid = response.hovered() && ui.input(|i| i.pointer.primary_pressed());
    if primary_pressed_in_grid || response.clicked() || response.double_clicked() || response.drag_started() {
        let pos = if response.drag_started() {
            ui.input(|i| i.pointer.press_origin())
                .or_else(|| response.interact_pointer_pos())
        } else {
            response
                .interact_pointer_pos()
                .or_else(|| ui.input(|i| i.pointer.hover_pos()))
        };
        let Some(pos) = pos else {
            return;
        };
        // Şerit/araç çubuğu düğmesinden kalan egui odağını bırak ki ok / Shift+Ok tuşları şeride kaçmasın!
        if !state.editing && !state.formula_bar_focused {
            if let Some(fid) = ui.ctx().memory(|m| m.focused()) {
                ui.ctx().memory_mut(|m| m.surrender_focus(fid));
            }
        }

        if state.editing || state.formula_bar_focused {
            if cells_rect.contains(pos) && crate::formula_ui::formula_can_pick_cell(state, ctrl_down) {
                let hit_row = visible_rows_layout
                    .iter()
                    .find(|&&(_, sy, rh)| pos.y >= sy && pos.y < sy + rh)
                    .map(|&(vr, _, _)| vr);
                let hit_col = visible_cols
                    .iter()
                    .find(|&&(_, sx, cw)| pos.x >= sx && pos.x < sx + cw)
                    .map(|&(c, _, _)| c);
                if let (Some(vr), Some(c)) = (hit_row, hit_col) {
                    crate::formula_ui::begin_formula_cell_pick(state, vr, c, ctrl_down);
                    return;
                }
            }
            state.commit_edit();
        }

        // Sol üst köşe: Tümünü Seç (`is_select_all = true`, sanal ufku şişirmez ve `Ctrl+-` tüm satırları onaysız silmez!)
        if row_header_w > 0.0
            && col_header_h > 0.0
            && pos.x < grid_outer.min.x + row_header_w
            && pos.y < grid_outer.min.y + col_header_h
        {
            state.selected_extra_rows.clear();
            state.selected_extra_cols.clear();
            state.selection.anchor = CellCoord { row: 0, col: 0 };
            state.selection.focus = CellCoord {
                row: vis_rows_total.saturating_sub(1),
                col: col_count.saturating_sub(1),
            };
            state.is_select_all = true;
            state.is_full_row_selection = false;
            state.is_full_col_selection = false;
            state.stats_dirty = true;
            state.sync_formula_bar_from_selection();
            return;
        }

        // Sütun başlığı tıkı / sürükleme / Shift+Tık / Ctrl+Tık (MS Excel çoklu sütun seçimi!)
        if pos.y < cells_rect.min.y && pos.x >= cells_rect.min.x {
            if let Some(&(c, _, _)) = visible_cols
                .iter()
                .find(|&&(_, sx, cw)| pos.x >= sx && pos.x < sx + cw)
            {
                state.selected_extra_rows.clear();
                state.is_full_row_selection = false;
                state.is_select_all = false;
                let (shift, ctrl) = ui.input(|i| (i.modifiers.shift, i.modifiers.ctrl || i.modifiers.command));
                if ctrl && response.clicked() {
                    let (_, _, c0, c1) = state.selection.normalized();
                    if state.is_full_col_selection {
                        for sc in c0..=c1 {
                            state.selected_extra_cols.insert(sc);
                        }
                    }
                    if state.selected_extra_cols.contains(&c) {
                        state.selected_extra_cols.remove(&c);
                        if let Some(&fallback) = state.selected_extra_cols.iter().next() {
                            state.selection.anchor = CellCoord { row: 0, col: fallback };
                            state.selection.focus = CellCoord {
                                row: vis_rows_total.saturating_sub(1),
                                col: fallback,
                            };
                            state.is_full_col_selection = true;
                        } else {
                            state.is_full_col_selection = false;
                            state.selection.set_single(0, c);
                        }
                    } else {
                        state.selected_extra_cols.insert(c);
                        state.selection.anchor = CellCoord { row: 0, col: c };
                        state.selection.focus = CellCoord {
                            row: vis_rows_total.saturating_sub(1),
                            col: c,
                        };
                        state.is_full_col_selection = true;
                    }
                } else if shift {
                    state.selection.anchor.row = 0;
                    state.selection.focus = CellCoord {
                        row: vis_rows_total.saturating_sub(1),
                        col: c,
                    };
                    state.is_full_col_selection = true;
                } else {
                    state.selected_extra_cols.clear();
                    state.selection.anchor = CellCoord { row: 0, col: c };
                    state.selection.focus = CellCoord {
                        row: vis_rows_total.saturating_sub(1),
                        col: c,
                    };
                    state.is_full_col_selection = true;
                    if response.drag_started() {
                        state.is_col_header_drag = true;
                    }
                }
                state.sync_formula_bar_from_selection();
            }
            return;
        }

        // Satır başlığı tıkı / sürükleme / Shift+Tık / Ctrl+Tık (MS Excel satır seçimi!)
        if pos.x < cells_rect.min.x && pos.y >= cells_rect.min.y {
            if let Some(&(vr, _, _)) = visible_rows_layout
                .iter()
                .find(|&&(_, sy, rh)| pos.y >= sy && pos.y < sy + rh)
            {
                state.is_select_all = false;
                state.is_full_col_selection = false;
                state.selected_extra_cols.clear();
                let (shift, ctrl) = ui.input(|i| (i.modifiers.shift, i.modifiers.ctrl || i.modifiers.command));
                if ctrl && response.clicked() {
                    // Mevcut aralığı ekstra sete taşı, sonra tıklanan satırı aç/kapat
                    let (r0, r1, _, _) = state.selection.normalized();
                    for r in r0..=r1 {
                        state.selected_extra_rows.insert(r);
                    }
                    if state.selected_extra_rows.contains(&vr) {
                        state.selected_extra_rows.remove(&vr);
                        if let Some(&fallback) = state.selected_extra_rows.iter().next() {
                            state.selection.anchor = CellCoord { row: fallback, col: 0 };
                            state.selection.focus = CellCoord {
                                row: fallback,
                                col: col_count.saturating_sub(1),
                            };
                            state.is_full_row_selection = true;
                        } else {
                            state.is_full_row_selection = false;
                            state.selection.set_single(vr, 0);
                        }
                    } else {
                        state.selected_extra_rows.insert(vr);
                        state.selection.anchor = CellCoord { row: vr, col: 0 };
                        state.selection.focus = CellCoord {
                            row: vr,
                            col: col_count.saturating_sub(1),
                        };
                        state.is_full_row_selection = true;
                    }
                } else if shift {
                    state.selection.anchor.col = 0;
                    state.selection.focus = CellCoord {
                        row: vr,
                        col: col_count.saturating_sub(1),
                    };
                    state.is_full_row_selection = true;
                } else {
                    state.selected_extra_rows.clear();
                    state.selection.anchor = CellCoord { row: vr, col: 0 };
                    state.selection.focus = CellCoord {
                        row: vr,
                        col: col_count.saturating_sub(1),
                    };
                    state.is_full_row_selection = true;
                    if response.drag_started() {
                        state.is_row_header_drag = true;
                    }
                }
                state.sync_formula_bar_from_selection();
            }
            return;
        }

        // Hücre alanı içi tık / sürükleme
        if cells_rect.contains(pos) {
            let hit_col = visible_cols
                .iter()
                .find(|&&(_, sx, cw)| pos.x >= sx && pos.x < sx + cw)
                .copied();
            let hit_row = visible_rows_layout
                .iter()
                .find(|&&(_, sy, rh)| pos.y >= sy && pos.y < sy + rh)
                .copied();

            if let (Some((c, sx, cw)), Some((vr, sy, rh))) = (hit_col, hit_row) {
                let phys_row = state.wb.active_sheet().filter.physical_row(vr);
                if filter_enabled && phys_row == Some(header_row) {
                    let btn_size = (16.0 * zoom).round();
                    let btn_rect = Rect::from_min_size(
                        Pos2::new(sx + cw - btn_size - 2.0, sy + (rh - btn_size) * 0.5),
                        Vec2::splat(btn_size + 4.0),
                    );
                    if btn_rect.contains(pos) && response.clicked() {
                        open_filter_popup(state, c, Pos2::new(sx, sy + rh + 2.0));
                        return;
                    }
                }

                let (shift, ctrl) = ui.input(|i| (i.modifiers.shift, i.modifiers.ctrl || i.modifiers.command));
                // Ctrl+Tık köprü hücresindeyse bağlantıyı aç!
                if ctrl && response.clicked() {
                    if let Some(pr) = phys_row {
                        if state.wb.active_sheet().hyperlinks.contains_key(&(pr as u32, c as u32)) {
                            state.open_hyperlink(pr, c);
                            return;
                        }
                    }
                }
                state.selected_extra_rows.clear();
                state.selected_extra_cols.clear();
                state.is_full_row_selection = false;
                state.is_full_col_selection = false;
                state.is_select_all = false;
                state.selected_floating_obj = None;
                if shift {
                    state.selection.focus = CellCoord { row: vr, col: c };
                    state.stats_dirty = true;
                } else {
                    // [C10] Birleştirilmiş hücrenin gölge (slave) hücresine tıklanırsa ana (master) hücreye yapış!
                    let (snap_r, snap_c) = if let Some(pr) = phys_row {
                        if let Some((mr0, mc0, _, _)) = state.wb.active_sheet().find_merge(pr, c) {
                            let mr0 = mr0 as usize;
                            let mc0 = mc0 as usize;
                            let m_vr = if state.wb.active_sheet().filter.has_active_rules() {
                                (0..vis_rows_total)
                                    .find(|&v| state.wb.active_sheet().filter.physical_row(v) == Some(mr0))
                                    .unwrap_or(vr)
                            } else {
                                mr0
                            };
                            (m_vr, mc0)
                        } else {
                            (vr, c)
                        }
                    } else {
                        (vr, c)
                    };
                    state.selection.set_single(snap_r, snap_c);
                    state.sync_formula_bar_from_selection();
                    let now_t = ui.input(|i| i.time);
                    let timed_double_click = response.clicked()
                        && !shift
                        && !ctrl
                        && state
                            .last_cell_click
                            .map(|(lr, lc, lt)| {
                                lr == snap_r && lc == snap_c && (now_t - lt) > 0.01 && (now_t - lt) <= 0.48
                            })
                            .unwrap_or(false);
                    if response.double_clicked() || timed_double_click {
                        state.last_cell_click = None;
                        let s_idx = state.wb.active_sheet;
                        let snap_pr = state.wb.sheets[s_idx].filter.physical_row(snap_r);
                        let is_locked = snap_pr
                            .map(|pr| state.wb.is_cell_locked(s_idx, pr, snap_c))
                            .unwrap_or(false);
                        if is_locked {
                            state.status_message =
                                "Bu hücre korumalı! Düzenlemek için Gözden Geçir → Korumayı Kaldır kullanın."
                                    .to_string();
                        } else {
                            state.editing = true;
                            state.edit_started_by_typing = false;
                            state.formula_cursor_to_end = true;
                            ui.ctx().memory_mut(|m| {
                                m.request_focus(egui::Id::new("inline_cell_editor_input"));
                            });
                            ui.ctx().request_repaint();
                        }
                    } else if primary_pressed_in_grid || response.drag_started() {
                        state.is_dragging_selection = true;
                        // Sürükleme başladıysa anlık fare konumunu hemen `focus` olarak güncelle (anchor A1 sabit kalır!)
                        if let Some(cur_pos) = response.interact_pointer_pos() {
                            if let (Some(&(fc, _, _)), Some(&(fvr, _, _))) = (
                                visible_cols.iter().find(|&&(_, sx, cw)| cur_pos.x >= sx && cur_pos.x < sx + cw),
                                visible_rows_layout.iter().find(|&&(_, sy, rh)| cur_pos.y >= sy && cur_pos.y < sy + rh),
                            ) {
                                if fvr != snap_r || fc != snap_c {
                                    state.selection.focus = CellCoord { row: fvr, col: fc };
                                    state.stats_dirty = true;
                                    state.last_cell_click = None;
                                }
                            }
                        }
                    } else if response.clicked() && !shift && !ctrl {
                        state.last_cell_click = Some((snap_r, snap_c, now_t));
                    }
                }
                // Biçim Boyacısı aktifse seçili hücreye kopyalanmış stili hemen uygula!
                if response.clicked() {
                    if let Some(copied_style) = state.format_painter_style.take() {
                        state.apply_style_to_selection(move |st| *st = copied_style.clone());
                        state.status_message = "Biçim uygulandı".to_string();
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_grid_keyboard(
    ui: &mut Ui,
    state: &mut AppState,
    cells_rect: Rect,
    row_h: f32,
    zoom: f32,
    row_metrics: &RowMetrics,
    frozen_w: f32,
    freeze_cols: usize,
    vis_rows_total: usize,
    col_count: usize,
    max_scroll_y: f64,
    max_scroll_x: f64,
) {
    if state.editing {
        // [H6] Düzenlenen hücre kaydırılarak ekran dışına çıktıysa dahi Escape / Enter klavyeyi kilitlemesin!
        // (Ekranda görünüyorsa Alt+Enter/Enter/Esc'i hücre içi düzenleyici yönetir.)
        if !ui.ctx().wants_keyboard_input() && state.last_inline_edit_rect.is_none() {
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                state.cancel_edit();
            } else if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
                state.commit_edit();
            }
        }
        return;
    }
    if state.formula_bar_focused || state.any_modal_open() {
        return;
    }
    // Düzenleme yeni kapandıysa (`Esc`/`Enter`/`cancel_edit`) eski inline/formül editör odağını hemen bırak
    // ki hemen ardından basılan ok / Shift+Ok tuşu 1 kare boyunca yutulmasın!
    let inline_id = egui::Id::new("inline_cell_editor_input");
    if ui.ctx().memory(|m| m.has_focus(inline_id)) {
        ui.ctx().memory_mut(|m| m.surrender_focus(inline_id));
    }
    let fb_id = egui::Id::new("excel_formula_bar_input");
    if ui.ctx().memory(|m| m.has_focus(fb_id)) {
        ui.ctx().memory_mut(|m| m.surrender_focus(fb_id));
    }
    if ui.ctx().wants_keyboard_input() {
        return;
    }

    let (ctrl, shift, alt) = ui.input(|i| {
        (
            i.modifiers.ctrl || i.modifiers.command,
            i.modifiers.shift,
            i.modifiers.alt,
        )
    });

    // Alt bas-bırak → Şerit KeyTips (GridCraft / Ofis klavye şerit gezinmesi)
    let any_key_pressed = ui.input(|i| {
        i.events
            .iter()
            .any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))
    });
    if alt && !ctrl && !shift && !any_key_pressed {
        state.alt_held_alone = true;
    } else if any_key_pressed && alt {
        state.alt_held_alone = false;
    } else if !alt && state.alt_held_alone {
        state.alt_held_alone = false;
        state.keytips_active = !state.keytips_active;
    }
    if state.keytips_active {
        if ui.input(|i| i.pointer.any_pressed() || i.key_pressed(egui::Key::Escape)) {
            state.keytips_active = false;
            return;
        }
        let tab_pick = ui.input(|i| {
            if i.key_pressed(egui::Key::D) {
                Some(crate::state::RibbonTab::File)
            } else if i.key_pressed(egui::Key::G) {
                Some(crate::state::RibbonTab::Home)
            } else if i.key_pressed(egui::Key::E) {
                Some(crate::state::RibbonTab::Insert)
            } else if i.key_pressed(egui::Key::S) {
                Some(crate::state::RibbonTab::PageLayout)
            } else if i.key_pressed(egui::Key::F) {
                Some(crate::state::RibbonTab::Formulas)
            } else if i.key_pressed(egui::Key::V) {
                Some(crate::state::RibbonTab::Data)
            } else if i.key_pressed(egui::Key::Z) {
                Some(crate::state::RibbonTab::Review)
            } else if i.key_pressed(egui::Key::R) {
                Some(crate::state::RibbonTab::View)
            } else {
                None
            }
        });
        if let Some(tab) = tab_pick {
            state.active_tab = tab;
            state.active_ribbon_popup = None;
            state.keytips_active = false;
            return;
        }
    }

    // F1 : Klavye Kısayolları Rehberi
    if !ctrl && !alt && !shift && ui.input(|i| i.key_pressed(egui::Key::F1)) {
        state.shortcuts_modal_open = !state.shortcuts_modal_open;
        return;
    }
    // F12 : Farklı Kaydet
    if !ctrl && !alt && !shift && ui.input(|i| i.key_pressed(egui::Key::F12)) {
        state.save_current_or_prompt(true);
        return;
    }
    // F5 : Hücreye Git (Ad Kutusuna odaklan)
    if !ctrl && !alt && !shift && ui.input(|i| i.key_pressed(egui::Key::F5)) {
        ui.ctx().memory_mut(|m| m.request_focus(egui::Id::new("excel_name_box_input")));
        state.status_message = "Git (F5 / Ctrl+G): Ad Kutusuna hücre adresi yazıp Enter'a basın".to_string();
        return;
    }
    // Alt+Q : Akıllı Komut Arama (Tell Me)
    if alt && !ctrl && ui.input(|i| i.key_pressed(egui::Key::Q)) {
        state.keytips_active = false;
        state.active_ribbon_popup = None;
        state.filter_popup = None;
        state.context_menu = None;
        state.command_palette_open = !state.command_palette_open;
        state.command_palette_query.clear();
        return;
    }

    // Ctrl+1 : Hücreleri Biçimlendir...
    if ctrl && !shift && !alt && ui.input(|i| i.key_pressed(egui::Key::Num1)) {
        state.open_format_cells_dialog();
        return;
    }

    // Alt+= veya Ctrl+Shift+T : Otomatik Toplam kısayolu!
    if (alt && !ctrl && ui.input(|i| i.key_pressed(egui::Key::Equals)))
        || (ctrl && shift && !alt && ui.input(|i| i.key_pressed(egui::Key::T)))
    {
        state.keytips_active = false;
        state.insert_quick_aggregate("SUM");
        return;
    }
    // Türkçe-Q AltGr (Ctrl+Alt) metin girişlerinin Ctrl kısayollarını tetiklemesini önle!
    let ctrl_only = ctrl && !alt;
    // Ctrl+B / Ctrl+I / Ctrl+U (ve klasik Ctrl+2/3/4) : Kalın / İtalik / Altı Çizili
    if ctrl_only && !shift && ui.input(|i| i.key_pressed(egui::Key::B) || i.key_pressed(egui::Key::Num2)) {
        let target = !state.active_cell_style().bold;
        state.apply_style_to_selection(|st| st.bold = target);
        return;
    }
    if ctrl_only && !shift && ui.input(|i| i.key_pressed(egui::Key::I) || i.key_pressed(egui::Key::Num3)) {
        let target = !state.active_cell_style().italic;
        state.apply_style_to_selection(|st| st.italic = target);
        return;
    }
    if ctrl_only && !shift && ui.input(|i| i.key_pressed(egui::Key::U) || i.key_pressed(egui::Key::Num4)) {
        let target = !state.active_cell_style().underline;
        state.apply_style_to_selection(|st| st.underline = target);
        return;
    }
    // Ctrl+5 : Üstü Çizili (Strikethrough)
    if ctrl_only && !shift && ui.input(|i| i.key_pressed(egui::Key::Num5)) {
        let target = !state.active_cell_style().strikethrough;
        state.apply_style_to_selection(|st| st.strikethrough = target);
        return;
    }
    // Ctrl+Q : Hızlı Çözümleme (Quick Analysis)
    if ctrl_only && !shift && ui.input(|i| i.key_pressed(egui::Key::Q)) {
        state.quick_analysis_open = !state.quick_analysis_open;
        return;
    }

    // Ctrl+Shift+1/3/4/5/` : Hızlı Sayı / Tarih / Para Birimi / Yüzde / Genel biçimi
    if ctrl_only && shift && ui.input(|i| i.key_pressed(egui::Key::Num1)) {
        state.apply_style_to_selection(|st| st.num_fmt = anvilgrid_core::NumberFormat::Decimal2);
        state.status_message = "Sayı biçimi uygulandı (Ctrl+Shift+1)".to_string();
        return;
    }
    if ctrl_only && shift && ui.input(|i| i.key_pressed(egui::Key::Num3)) {
        state.apply_style_to_selection(|st| st.num_fmt = anvilgrid_core::NumberFormat::DateTr);
        state.status_message = "Tarih biçimi uygulandı (Ctrl+Shift+3)".to_string();
        return;
    }
    if ctrl_only && shift && ui.input(|i| i.key_pressed(egui::Key::Num4)) {
        state.apply_style_to_selection(|st| st.num_fmt = anvilgrid_core::NumberFormat::CurrencyTry);
        state.status_message = "Para birimi biçimi uygulandı (Ctrl+Shift+4)".to_string();
        return;
    }
    if ctrl_only && shift && ui.input(|i| i.key_pressed(egui::Key::Num5)) {
        state.apply_style_to_selection(|st| st.num_fmt = anvilgrid_core::NumberFormat::Percent);
        state.status_message = "Yüzde biçimi uygulandı (Ctrl+Shift+5)".to_string();
        return;
    }
    if ctrl_only && shift && ui.input(|i| i.key_pressed(egui::Key::Backtick)) {
        state.apply_style_to_selection(|st| st.num_fmt = anvilgrid_core::NumberFormat::General);
        state.status_message = "Genel sayı biçimi uygulandı".to_string();
        return;
    }
    // Ctrl+` : Formülleri Göster / Gizle
    if ctrl_only && !shift && ui.input(|i| i.key_pressed(egui::Key::Backtick)) {
        state.show_formulas = !state.show_formulas;
        state.status_message = if state.show_formulas {
            "Formülleri Göster açıldı (Ctrl+`)".to_string()
        } else {
            "Formülleri Göster kapatıldı (Ctrl+`)".to_string()
        };
        return;
    }

    // Ctrl+K : Köprü Ekle (Standart Ofis kısayolu)
    if ctrl_only && !shift && ui.input(|i| i.key_pressed(egui::Key::K)) {
        state.active_ribbon_popup = None;
        state.filter_popup = None;
        state.context_menu = None;
        state.open_hyperlink_dialog();
        return;
    }
    // Ctrl+Shift+P : Hızlı Komut Paleti (Alt+Q ile birlikte)
    if ctrl_only && shift && ui.input(|i| i.key_pressed(egui::Key::P)) {
        state.active_ribbon_popup = None;
        state.filter_popup = None;
        state.context_menu = None;
        state.command_palette_open = true;
        state.command_palette_query.clear();
        return;
    }
    // Ctrl+Shift+G : Hızlı Sayfa Seçici (Quick Sheet Switcher)
    if ctrl_only && shift && ui.input(|i| i.key_pressed(egui::Key::G)) {
        state.active_ribbon_popup = None;
        state.filter_popup = None;
        state.context_menu = None;
        state.sheet_picker_open = !state.sheet_picker_open;
        state.sheet_picker_query.clear();
        return;
    }
    // Ctrl+Shift+U : Çok Satırlı Formül Çubuğunu Genişlet / Daralt
    if ctrl_only && shift && ui.input(|i| i.key_pressed(egui::Key::U)) {
        state.formula_bar_expanded = !state.formula_bar_expanded;
        return;
    }
    // Ctrl+T : Tablo Olarak Biçimlendir
    if ctrl_only && !shift && ui.input(|i| i.key_pressed(egui::Key::T)) {
        state.active_ribbon_popup = None;
        state.table_format_dialog.open = true;
        return;
    }
    // Ctrl+N : Yeni Çalışma Kitabı
    if ctrl_only && !shift && ui.input(|i| i.key_pressed(egui::Key::N)) {
        state.request_new_workbook();
        return;
    }
    // Ctrl+G : Hücreye Git (Ad Kutusuna odaklan)
    if ctrl_only && !shift && ui.input(|i| i.key_pressed(egui::Key::G)) {
        ui.ctx().memory_mut(|m| m.request_focus(egui::Id::new("excel_name_box_input")));
        state.status_message = "Git (Ctrl+G): Ad Kutusuna hücre adresi yazıp Enter'a basın".to_string();
        return;
    }
    // Ctrl+9 / Ctrl+Shift+9 : Satırları Gizle / Göster
    if ctrl_only && ui.input(|i| i.key_pressed(egui::Key::Num9)) {
        if shift {
            state.unhide_all_rows();
        } else {
            state.hide_selected_rows();
        }
        return;
    }
    // Ctrl+0 / Ctrl+Shift+0 : Sütunları Gizle / Göster
    if ctrl_only && ui.input(|i| i.key_pressed(egui::Key::Num0)) {
        if shift {
            state.unhide_all_cols();
        } else {
            state.hide_selected_cols();
        }
        return;
    }
    // Ctrl+; (Bugünün Tarihi) ve Ctrl+Shift+; (Şu Anki Saat)
    if ctrl_only && ui.input(|i| i.key_pressed(egui::Key::Semicolon) || i.key_pressed(egui::Key::Colon)) {
        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
            + 3 * 3600;
        let text = if shift || ui.input(|i| i.key_pressed(egui::Key::Colon)) {
            let day_secs = now_secs.rem_euclid(86_400);
            format!("{:02}:{:02}", day_secs / 3600, (day_secs % 3600) / 60)
        } else {
            let z = now_secs.div_euclid(86_400) + 719_468;
            let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
            let doe = (z - era * 146_097) as u64;
            let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
            let y = yoe as i64 + era * 400;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let d = doy - (153 * mp + 2) / 5 + 1;
            let m = if mp < 10 { mp + 3 } else { mp - 9 };
            let y = y + if m <= 2 { 1 } else { 0 };
            format!("{:02}.{:02}.{:04}", d, m, y)
        };
        let s_idx = state.wb.active_sheet;
        let anchor = state.selection.anchor;
        let pr = state.wb.sheets[s_idx].visual_to_physical_row(anchor.row);
        if state.wb.is_cell_locked(s_idx, pr, anchor.col) {
            state.status_message =
                "Bu hücre korumalı! Tarih/saat eklemek için Gözden Geçir → Korumayı Kaldır kullanın."
                    .to_string();
            return;
        }
        state.edit_buffer = text.clone();
        state.editing = true;
        if state.commit_edit() {
            state.status_message = format!("Eklendi: {}", text);
        }
        return;
    }
    // Ctrl++ / Ctrl+Shift+= : Hücre veya Satır Ekle
    if ctrl_only
        && ui.input(|i| i.key_pressed(egui::Key::Plus) || (shift && i.key_pressed(egui::Key::Equals)))
    {
        if state.is_full_row_selection {
            let (r0, r1, _, _) = state.selection.normalized();
            let s_idx = state.wb.active_sheet;
            let pr = state.wb.sheets[s_idx].visual_to_physical_row(r0);
            state.insert_rows_at(pr, r1 - r0 + 1);
        } else if state.is_full_col_selection {
            let (_, _, c0, c1) = state.selection.normalized();
            state.insert_cols_at(c0, c1 - c0 + 1);
        } else {
            state.insert_cells_dialog.open = true;
        }
        return;
    }
    // Shift+Space : Tüm Satırı Seç | Ctrl+Space : Tüm Sütunu Seç
    if shift && !ctrl && !alt && ui.input(|i| i.key_pressed(egui::Key::Space)) {
        let r = state.selection.anchor.row;
        state.is_full_row_selection = true;
        state.is_full_col_selection = false;
        state.is_select_all = false;
        state.selection.anchor = CellCoord { row: r, col: 0 };
        state.selection.focus = CellCoord {
            row: r,
            col: col_count.saturating_sub(1),
        };
        state.stats_dirty = true;
        return;
    }
    if ctrl_only && !shift && ui.input(|i| i.key_pressed(egui::Key::Space)) {
        let c = state.selection.anchor.col;
        state.is_full_col_selection = true;
        state.is_full_row_selection = false;
        state.is_select_all = false;
        state.selection.anchor = CellCoord { row: 0, col: c };
        state.selection.focus = CellCoord {
            row: vis_rows_total.saturating_sub(1),
            col: c,
        };
        state.stats_dirty = true;
        return;
    }
    // Ctrl+PageDown / Ctrl+PageUp : Görünür Çalışma Sayfaları Arasında Gezinme (gizli sayfaları atla!)
    if ctrl_only && ui.input(|i| i.key_pressed(egui::Key::PageDown)) {
        let total = state.wb.sheets.len();
        if let Some(next_idx) = ((state.wb.active_sheet + 1)..total)
            .find(|&i| !state.wb.sheets[i].hidden)
        {
            state.wb.active_sheet = next_idx;
            state.reset_transient_interaction_state();
            state.sync_formula_bar_from_selection();
            state.stats_dirty = true;
        }
        return;
    }
    if ctrl_only && ui.input(|i| i.key_pressed(egui::Key::PageUp)) {
        if let Some(prev_idx) = (0..state.wb.active_sheet)
            .rev()
            .find(|&i| !state.wb.sheets[i].hidden)
        {
            state.wb.active_sheet = prev_idx;
            state.reset_transient_interaction_state();
            state.sync_formula_bar_from_selection();
            state.stats_dirty = true;
        }
        return;
    }

    // Ctrl+, : AnvilGrid Seçenekleri (Ayarlar)
    if ctrl_only && !shift && ui.input(|i| i.key_pressed(egui::Key::Comma)) {
        state.active_ribbon_popup = None;
        state.filter_popup = None;
        state.context_menu = None;
        state.settings_open = !state.settings_open;
        return;
    }

    // F9 : Tüm formülleri şimdi yeniden hesapla (El İle hesaplama modu + büyük kitapta arka plan ilerleme dahil)
    if !ctrl && !shift && ui.input(|i| i.key_pressed(egui::Key::F9)) {
        state.trigger_recalculate_all();
        return;
    }

    // Ctrl+E : Hızlı Doldurma (Flash Fill)
    if ctrl_only && !shift && ui.input(|i| i.key_pressed(egui::Key::E)) {
        state.run_flash_fill();
        return;
    }

    // Ctrl+D (Aşağı Doldur) ve Ctrl+R (Sağa Doldur)
    if ctrl_only && !shift && ui.input(|i| i.key_pressed(egui::Key::D)) {
        state.fill_down();
        return;
    }
    if ctrl_only && !shift && ui.input(|i| i.key_pressed(egui::Key::R)) {
        state.fill_right();
        return;
    }

    if ctrl_only && shift && ui.input(|i| i.key_pressed(egui::Key::L)) {
        let s = state.wb.active_sheet;
        state.wb.toggle_autofilter(s);
        return;
    }
    if ctrl_only && ui.input(|i| i.key_pressed(egui::Key::O)) {
        state.request_open_file_dialog();
        return;
    }
    if ctrl_only && ui.input(|i| i.key_pressed(egui::Key::S)) {
        state.save_current_or_prompt(shift);
        return;
    }
    if ctrl_only && !shift && ui.input(|i| i.key_pressed(egui::Key::P)) {
        state.active_ribbon_popup = None;
        state.filter_popup = None;
        state.context_menu = None;
        state.open_print_dialog();
        return;
    }
    if ctrl_only && ui.input(|i| i.key_pressed(egui::Key::Z)) {
        if shift {
            state.perform_redo();
        } else {
            state.perform_undo();
        }
        return;
    }
    if ctrl_only && ui.input(|i| i.key_pressed(egui::Key::Y)) {
        state.perform_redo();
        return;
    }
    // Windows / egui-winit güvenilirliği: Ctrl+X/C/V bazen Key::X yerine doğrudan Event::Cut/Copy/Paste üretir!
    let (has_cut_event, has_copy_event, has_paste_event) = ui.input(|i| {
        let mut cut = false;
        let mut copy = false;
        let mut paste = false;
        for ev in i.events.iter().chain(i.raw.events.iter()) {
            match ev {
                egui::Event::Cut => cut = true,
                egui::Event::Copy => copy = true,
                egui::Event::Paste(_) => paste = true,
                _ => {}
            }
        }
        (cut, copy, paste)
    });
    if has_copy_event || (ctrl_only && ui.input(|i| i.key_pressed(egui::Key::C))) {
        state.copy_selection_to_clipboard();
        return;
    }
    if has_cut_event || (ctrl_only && !shift && ui.input(|i| i.key_pressed(egui::Key::X))) {
        state.cut_selection_to_clipboard();
        ui.ctx().request_repaint();
        return;
    }
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        if state.bg_progress.is_some() {
            state.cancel_active_bg_job();
            return;
        }
        state.cut_source_range = None;
        state.selected_floating_obj = None;
        state.format_painter_style = None;
        state.last_paste_ctx = None;
        state.smart_paste_menu_open = false;
        if state.last_validation_error {
            state.last_validation_error = false;
            state.sync_formula_bar_from_selection();
            state.status_message = "Hazır".to_string();
        }
        return;
    }
    // Ctrl+Alt+V : Özel Yapıştır
    if ctrl && alt && ui.input(|i| i.key_pressed(egui::Key::V)) {
        state.paste_special_open = true;
        return;
    }
    if has_paste_event || (ctrl_only && ui.input(|i| i.key_pressed(egui::Key::V))) {
        state.paste_from_clipboard();
        return;
    }
    if ctrl_only && ui.input(|i| i.key_pressed(egui::Key::F)) {
        state.active_ribbon_popup = None;
        state.filter_popup = None;
        state.context_menu = None;
        state.find_dialog.open = true;
        state.find_dialog.replace_mode = false;
        return;
    }
    if ctrl_only && ui.input(|i| i.key_pressed(egui::Key::H)) {
        state.active_ribbon_popup = None;
        state.filter_popup = None;
        state.context_menu = None;
        state.find_dialog.open = true;
        state.find_dialog.replace_mode = true;
        return;
    }
    if ctrl_only && ui.input(|i| i.key_pressed(egui::Key::Minus)) {
        if state.is_select_all {
            state.delete_cells_dialog.open = true;
        } else if state.is_full_row_selection {
            state.delete_selected_rows();
        } else if state.is_full_col_selection {
            let (_, _, c0, c1) = state.selection.normalized();
            state.delete_cols_range(c0, c1);
        } else {
            state.delete_cells_dialog.open = true;
        }
        return;
    }
    if ctrl_only && ui.input(|i| i.key_pressed(egui::Key::A)) {
        state.is_select_all = true;
        state.is_full_row_selection = false;
        state.is_full_col_selection = false;
        state.selected_extra_rows.clear();
        state.selected_extra_cols.clear();
        state.selected_floating_obj = None;
        state.selection.anchor = CellCoord { row: 0, col: 0 };
        state.selection.focus = CellCoord {
            row: vis_rows_total.saturating_sub(1),
            col: col_count.saturating_sub(1),
        };
        state.stats_dirty = true;
        return;
    }

    if ui.input(|i| i.key_pressed(egui::Key::F2)) {
        let s_idx = state.wb.active_sheet;
        let anchor = state.selection.anchor;
        let pr = state.wb.sheets[s_idx].visual_to_physical_row(anchor.row);
        if state.wb.is_cell_locked(s_idx, pr, anchor.col) {
            state.status_message =
                "Bu hücre korumalı! Düzenlemek için Gözden Geçir → Korumayı Kaldır kullanın.".to_string();
        } else {
            state.editing = true;
            state.edit_started_by_typing = false;
            state.formula_cursor_to_end = true;
            ui.ctx().memory_mut(|m| {
                m.request_focus(egui::Id::new("inline_cell_editor_input"));
            });
        }
        return;
    }
    if ui.input(|i| i.key_pressed(egui::Key::Backspace)) {
        state.clear_selected_cells();
        return;
    }
    if ui.input(|i| i.key_pressed(egui::Key::Delete)) {
        if let Some(obj) = state.selected_floating_obj {
            let s_idx = state.wb.active_sheet;
            if state.wb.sheets[s_idx].protected {
                state.status_message =
                    "Sayfa korumalı! Nesne silmek için Gözden Geçir → Korumayı Kaldır kullanın."
                        .to_string();
                return;
            }
            state.selected_floating_obj = None;
            match obj {
                FloatingObjId::Image(i) => {
                    if i < state.wb.sheets[s_idx].images.len() {
                        state.wb.sheets[s_idx].images.remove(i);
                        state.image_tex_cache.clear();
                        state.image_tex_failed.clear();
                        state.wb.dirty = true;
                        state.status_message = "Gömülü görsel silindi".to_string();
                    }
                }
                FloatingObjId::Chart(i) => {
                    state.remove_floating_chart(s_idx, i);
                }
                FloatingObjId::Slicer(i) => {
                    state.remove_slicer(s_idx, i);
                }
            }
            return;
        }
        state.clear_selected_cells();
        return;
    }

    let mut moved = false;
    let cur = if shift {
        state.selection.focus
    } else {
        state.selection.anchor
    };
    let mut next = cur;
    let page_rows = (cells_rect.height() / row_h).floor().max(1.0) as usize;

    let arrow_pressed_with_mods = |ui: &mut Ui, key: egui::Key| -> Option<(bool, bool)> {
        ui.input_mut(|i| {
            let mut found: Option<(bool, bool)> = None;
            for ev in &i.events {
                if let egui::Event::Key {
                    key: k,
                    pressed: true,
                    modifiers,
                    ..
                } = ev
                {
                    if *k == key {
                        let alt_any = modifiers.alt || i.modifiers.alt;
                        let c = (modifiers.ctrl
                            || modifiers.command
                            || i.modifiers.ctrl
                            || i.modifiers.command)
                            && !alt_any;
                        let s = modifiers.shift || i.modifiers.shift;
                        found = Some((c, s));
                        break;
                    }
                }
            }
            if let Some((c, s)) = found {
                let m = egui::Modifiers {
                    alt: false,
                    ctrl: c,
                    shift: s,
                    mac_cmd: false,
                    command: c,
                };
                i.consume_key(m, key);
            }
            found
        })
    };

    let mut effective_shift = shift;
    if let Some((c_mod, s_mod)) = arrow_pressed_with_mods(ui, egui::Key::ArrowDown) {
        effective_shift = s_mod;
        let base = if effective_shift { state.selection.focus } else { state.selection.anchor };
        next = base;
        next.row = if c_mod {
            jump_row_edge(state, base.row, base.col, 1, vis_rows_total)
        } else {
            step_visible_row(state.wb.active_sheet(), base.row, 1, vis_rows_total)
        };
        moved = true;
    } else if let Some((c_mod, s_mod)) = arrow_pressed_with_mods(ui, egui::Key::ArrowUp) {
        effective_shift = s_mod;
        let base = if effective_shift { state.selection.focus } else { state.selection.anchor };
        next = base;
        next.row = if c_mod {
            jump_row_edge(state, base.row, base.col, -1, vis_rows_total)
        } else {
            step_visible_row(state.wb.active_sheet(), base.row, -1, vis_rows_total)
        };
        moved = true;
    } else if let Some((c_mod, s_mod)) = arrow_pressed_with_mods(ui, egui::Key::ArrowRight) {
        effective_shift = s_mod;
        let base = if effective_shift { state.selection.focus } else { state.selection.anchor };
        next = base;
        next.col = if c_mod {
            jump_col_edge(state, base.row, base.col, 1, col_count)
        } else {
            step_visible_col(state.wb.active_sheet(), base.col, 1, col_count)
        };
        moved = true;
    } else if let Some((c_mod, s_mod)) = arrow_pressed_with_mods(ui, egui::Key::ArrowLeft) {
        effective_shift = s_mod;
        let base = if effective_shift { state.selection.focus } else { state.selection.anchor };
        next = base;
        next.col = if c_mod {
            jump_col_edge(state, base.row, base.col, -1, col_count)
        } else {
            step_visible_col(state.wb.active_sheet(), base.col, -1, col_count)
        };
        moved = true;
    } else if ui.input(|i| i.key_pressed(egui::Key::Home)) {
        let sh = state.wb.active_sheet();
        next.col = first_visible_col(sh, col_count);
        if ctrl_only {
            next.row = first_visible_row(sh, vis_rows_total);
        }
        moved = true;
    } else if ctrl_only && ui.input(|i| i.key_pressed(egui::Key::End)) {
        let s = state.wb.active_sheet();
        let last_r = s.row_count.saturating_sub(1).min(vis_rows_total.saturating_sub(1));
        let last_c = s.col_count().saturating_sub(1).min(col_count.saturating_sub(1));
        next.row = last_r;
        next.col = last_c;
        moved = true;
    } else if ui.input(|i| i.key_pressed(egui::Key::PageDown)) {
        next.row = (cur.row + page_rows).min(vis_rows_total.saturating_sub(1));
        moved = true;
    } else if ui.input(|i| i.key_pressed(egui::Key::PageUp)) {
        next.row = cur.row.saturating_sub(page_rows);
        moved = true;
    } else if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        if shift {
            let up = step_visible_row(
                state.wb.active_sheet(),
                state.selection.anchor.row,
                -1,
                vis_rows_total,
            );
            let c = state.selection.anchor.col;
            state.selection.set_single(up, c);
            state.sync_formula_bar_from_selection();
            state.ensure_cell_visible(up, c);
        } else {
            state.advance_selection_after_enter(vis_rows_total, col_count);
        }
        return;
    }

    if moved {
        state.is_full_row_selection = false;
        state.is_full_col_selection = false;
        state.is_select_all = false;
        state.selected_extra_rows.clear();
        state.selected_extra_cols.clear();
        state.selected_floating_obj = None;
        if effective_shift {
            state.selection.focus = next;
            state.stats_dirty = true;
        } else {
            state.selection.set_single(next.row, next.col);
            state.sync_formula_bar_from_selection();
        }
        if next.row >= row_metrics.freeze_rows {
            let target_y = row_metrics.scroll_row_top_y(next.row);
            let next_pr = state
                .wb
                .active_sheet()
                .visual_to_physical_row(next.row);
            let next_rh = RowMetrics::row_pixel_height(state.wb.active_sheet(), next_pr, zoom, row_h)
                .max(row_h) as f64;
            let view_h = (cells_rect.height() - row_metrics.frozen_h).max(1.0) as f64;
            if target_y < state.scroll_y {
                state.scroll_y = target_y.clamp(0.0, max_scroll_y);
            } else if target_y + next_rh > state.scroll_y + view_h {
                state.scroll_y = (target_y + next_rh - view_h).clamp(0.0, max_scroll_y);
            }
        }
        if next.col >= freeze_cols {
            let sheet = state.wb.active_sheet();
            let target_x = col_scroll_x_offset(sheet, freeze_cols, next.col, zoom);
            let col_w = (sheet.col_width(next.col) * zoom).round() as f64;
            let view_w = (cells_rect.width() - frozen_w).max(1.0) as f64;
            if target_x < state.scroll_x {
                state.scroll_x = target_x.clamp(0.0, max_scroll_x);
            } else if target_x + col_w > state.scroll_x + view_w {
                state.scroll_x = (target_x + col_w - view_w).clamp(0.0, max_scroll_x);
            }
        }
        return;
    }

    let typed_text: Option<String> = ui.input(|i| {
        for ev in &i.events {
            if let egui::Event::Text(t) = ev {
                if !t.is_empty() && !t.chars().all(|c| c.is_control()) {
                    return Some(t.clone());
                }
            }
        }
        None
    });
    if let Some(txt) = typed_text {
        let s_idx = state.wb.active_sheet;
        let anchor = state.selection.anchor;
        let pr = state.wb.sheets[s_idx].visual_to_physical_row(anchor.row);
        if state.wb.is_cell_locked(s_idx, pr, anchor.col) {
            state.status_message =
                "Bu hücre korumalı! Düzenlemek için Gözden Geçir → Korumayı Kaldır kullanın."
                    .to_string();
        } else {
            state.edit_buffer = txt;
            state.editing = true;
            state.edit_started_by_typing = true;
            state.formula_cursor_to_end = true;
        }
    }
}

/// G02: Sayısal hücre metninin kullanılabilir genişliğe sığmasını sağlar; eksi işareti veya
/// baş basamakları ASLA sessizce kırpmaz! Genel biçimde ondalık azaltır veya bilimsel gösterime
/// geçer; yine de sığmazsa (veya özel/para biçimindeyse) hücre genişliğini dolduran `###` döndürür.
pub(crate) fn fit_numeric_cell_for_width(
    text: &str,
    raw_num: Option<f64>,
    is_general: bool,
    avail_w: f32,
    measure: impl Fn(&str) -> f32,
) -> (String, bool) {
    if measure(text) <= avail_w {
        return (text.to_string(), false);
    }
    if is_general {
        if let Some(val) = raw_num {
            if val.is_finite() {
                if !text.contains('E') && !text.contains('e') {
                    if let Some((int_part, frac_part)) = text.split_once('.') {
                        if measure(int_part) <= avail_w {
                            let start_d = frac_part.chars().count().saturating_sub(1);
                            for d in (0..=start_d).rev() {
                                let r = anvilgrid_core::round_decimal_f64(val, d as i32, 0);
                                let clean = if r == 0.0 { 0.0 } else { r };
                                let cand = if d == 0 {
                                    format!("{:.0}", clean)
                                } else {
                                    format!("{:.*}", d, clean)
                                };
                                if measure(&cand) <= avail_w {
                                    return (cand, false);
                                }
                            }
                        }
                    }
                }
                for prec in [2usize, 1, 0] {
                    let sci = format!("{:.*e}", prec, val).to_uppercase();
                    if measure(&sci) <= avail_w {
                        return (sci, false);
                    }
                }
            }
        }
    }
    let hash_w = measure("#").max(4.0);
    let count = ((avail_w / hash_w).floor() as usize).max(1);
    ("#".repeat(count), true)
}

#[inline]
fn is_vis_row_hidden(sheet: &anvilgrid_core::Sheet, vr: usize) -> bool {
    sheet
        .filter
        .physical_row(vr)
        .map(|pr| sheet.hidden_rows.contains(&(pr as u32)))
        .unwrap_or(false)
}

fn step_visible_row(
    sheet: &anvilgrid_core::Sheet,
    start_vr: usize,
    dir: isize,
    vis_total: usize,
) -> usize {
    if vis_total == 0 {
        return 0;
    }
    let max_vr = (vis_total - 1) as isize;
    let mut r = start_vr as isize + dir;
    while r >= 0 && r <= max_vr {
        let ru = r as usize;
        if !is_vis_row_hidden(sheet, ru) {
            return ru;
        }
        r += dir;
    }
    start_vr
}

fn first_visible_row(sheet: &anvilgrid_core::Sheet, vis_total: usize) -> usize {
    for vr in 0..vis_total {
        if !is_vis_row_hidden(sheet, vr) {
            return vr;
        }
    }
    0
}

fn step_visible_col(
    sheet: &anvilgrid_core::Sheet,
    start_col: usize,
    dir: isize,
    col_count: usize,
) -> usize {
    if col_count == 0 {
        return 0;
    }
    let max_c = (col_count - 1) as isize;
    let mut c = start_col as isize + dir;
    while c >= 0 && c <= max_c {
        let cu = c as usize;
        if !sheet.hidden_cols.contains(&cu) {
            return cu;
        }
        c += dir;
    }
    start_col
}

fn first_visible_col(sheet: &anvilgrid_core::Sheet, col_count: usize) -> usize {
    for c in 0..col_count {
        if !sheet.hidden_cols.contains(&c) {
            return c;
        }
    }
    0
}

/// `Ctrl+Yukarı/Aşağı` veri bloğu kenarına zıplama yardımcısı (gizli satırları atlar).
fn jump_row_edge(
    state: &AppState,
    start_vr: usize,
    col: usize,
    dir: isize,
    vis_total: usize,
) -> usize {
    if vis_total == 0 {
        return 0;
    }
    let sheet = state.wb.active_sheet();
    let is_filled = |vr: usize| -> bool {
        sheet
            .filter
            .physical_row(vr)
            .and_then(|pr| sheet.columns.get(col).map(|c| !c.is_cell_empty(pr)))
            .unwrap_or(false)
    };
    let next_r = step_visible_row(sheet, start_vr, dir, vis_total);
    if next_r == start_vr {
        return start_vr;
    }
    let cur_filled = is_filled(start_vr);
    let next_filled = is_filled(next_r);
    // Boş sanal kuyrukta O(1) hızlı zıplama (1M sanal satırda döngüye girmez!)
    let has_filter = sheet.filter.has_active_rules();
    let data_end_vr = if has_filter {
        vis_total
    } else {
        sheet.row_count.min(vis_total)
    };
    let mut r = next_r;
    if !cur_filled && !next_filled {
        if dir > 0 && next_r >= data_end_vr {
            return vis_total.saturating_sub(1);
        }
        if dir < 0 && next_r >= data_end_vr {
            if data_end_vr == 0 {
                return first_visible_row(sheet, vis_total);
            }
            let mut jump_r = data_end_vr - 1;
            while jump_r > 0 && is_vis_row_hidden(sheet, jump_r) {
                jump_r -= 1;
            }
            if is_filled(jump_r) {
                return jump_r;
            }
            r = jump_r;
        }
    }
    // Güvenlik sınırı: en fazla 200.000 satır tara
    for _ in 0..200_000 {
        let nru = step_visible_row(sheet, r, dir, vis_total);
        if nru == r {
            return r;
        }
        if cur_filled && next_filled {
            if !is_filled(nru) {
                return r;
            }
        } else {
            if is_filled(r) {
                return r;
            }
            if dir > 0 && nru >= data_end_vr {
                return vis_total.saturating_sub(1);
            }
        }
        r = nru;
    }
    r
}

/// `Ctrl+Sol/Sağ` veri bloğu kenarına zıplama yardımcısı (gizli sütunları atlar).
fn jump_col_edge(
    state: &AppState,
    vr: usize,
    start_col: usize,
    dir: isize,
    col_count: usize,
) -> usize {
    if col_count == 0 {
        return 0;
    }
    let sheet = state.wb.active_sheet();
    let Some(pr) = sheet.filter.physical_row(vr) else {
        return start_col;
    };
    let is_filled = |c: usize| -> bool {
        sheet
            .columns
            .get(c)
            .map(|col| !col.is_cell_empty(pr))
            .unwrap_or(false)
    };
    let next_c = step_visible_col(sheet, start_col, dir, col_count);
    if next_c == start_col {
        return start_col;
    }
    let cur_filled = is_filled(start_col);
    let next_filled = is_filled(next_c);
    let data_end_c = sheet.col_count().min(col_count);
    let mut c = next_c;
    if !cur_filled && !next_filled {
        if dir > 0 && next_c >= data_end_c {
            return col_count.saturating_sub(1);
        }
        if dir < 0 && next_c >= data_end_c {
            if data_end_c == 0 {
                return first_visible_col(sheet, col_count);
            }
            let mut jump_c = data_end_c - 1;
            while jump_c > 0 && sheet.is_col_hidden(jump_c) {
                jump_c -= 1;
            }
            if is_filled(jump_c) {
                return jump_c;
            }
            c = jump_c;
        }
    }
    for _ in 0..16_384 {
        let ncu = step_visible_col(sheet, c, dir, col_count);
        if ncu == c {
            return c;
        }
        if cur_filled && next_filled {
            if !is_filled(ncu) {
                return c;
            }
        } else {
            if is_filled(c) {
                return c;
            }
            if dir > 0 && ncu >= data_end_c {
                return col_count.saturating_sub(1);
            }
        }
        c = ncu;
    }
    c
}

fn draw_vertical_scrollbar(
    ui: &mut Ui,
    pal: &ExcelPalette,
    track: Rect,
    scroll_y: &mut f64,
    max_scroll: f64,
    viewport_h: f64,
    content_h: f64,
) {
    let resp = ui.allocate_rect(track, Sense::click_and_drag());
    let painter = ui.painter();
    painter.rect_filled(track, 0.0, pal.scrollbar_track);
    painter.line_segment(
        [track.left_top(), track.left_bottom()],
        Stroke::new(1.0_f32, pal.ribbon_border),
    );
    if max_scroll <= 0.0 || content_h <= 0.0 {
        return;
    }
    let ratio = (viewport_h / content_h).clamp(0.04, 1.0);
    let thumb_h = (track.height() as f64 * ratio).max(28.0) as f32;
    let travel = (track.height() - thumb_h).max(1.0);
    let frac = (*scroll_y / max_scroll).clamp(0.0, 1.0) as f32;
    let thumb = Rect::from_min_size(
        Pos2::new(track.min.x + 2.5, track.min.y + frac * travel),
        Vec2::new(track.width() - 5.0, thumb_h),
    );

    let hovered = resp.hovered() || resp.dragged();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    painter.rect_filled(
        thumb,
        4.0,
        if hovered {
            pal.scrollbar_thumb_hover
        } else {
            pal.scrollbar_thumb
        },
    );

    if resp.dragged() {
        let dy = resp.drag_delta().y as f64;
        *scroll_y = (*scroll_y + (dy / travel as f64) * max_scroll).clamp(0.0, max_scroll);
    } else if resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let f = ((pos.y - track.min.y - thumb_h * 0.5) / travel).clamp(0.0, 1.0) as f64;
            *scroll_y = f * max_scroll;
        }
    }
}

fn draw_horizontal_scrollbar(
    ui: &mut Ui,
    pal: &ExcelPalette,
    track: Rect,
    scroll_x: &mut f64,
    max_scroll: f64,
    viewport_w: f64,
    content_w: f64,
) {
    let resp = ui.allocate_rect(track, Sense::click_and_drag());
    let painter = ui.painter();
    painter.rect_filled(track, 0.0, pal.scrollbar_track);
    painter.line_segment(
        [track.left_top(), track.right_top()],
        Stroke::new(1.0_f32, pal.ribbon_border),
    );
    if max_scroll <= 0.0 || content_w <= 0.0 {
        return;
    }
    let ratio = (viewport_w / content_w).clamp(0.05, 1.0);
    let thumb_w = (track.width() as f64 * ratio).max(28.0) as f32;
    let travel = (track.width() - thumb_w).max(1.0);
    let frac = (*scroll_x / max_scroll).clamp(0.0, 1.0) as f32;
    let thumb = Rect::from_min_size(
        Pos2::new(track.min.x + frac * travel, track.min.y + 2.5),
        Vec2::new(thumb_w, track.height() - 5.0),
    );

    let hovered = resp.hovered() || resp.dragged();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    painter.rect_filled(
        thumb,
        4.0,
        if hovered {
            pal.scrollbar_thumb_hover
        } else {
            pal.scrollbar_thumb
        },
    );

    if resp.dragged() {
        let dx = resp.drag_delta().x as f64;
        *scroll_x = (*scroll_x + (dx / travel as f64) * max_scroll).clamp(0.0, max_scroll);
    } else if resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let f = ((pos.x - track.min.x - thumb_w * 0.5) / travel).clamp(0.0, 1.0) as f64;
            *scroll_x = f * max_scroll;
        }
    }
}

/// Tek bir hücre kenarlığını (İnce, Orta, Kalın veya Çift Çizgi) piksel hizalı çizer.
fn paint_cell_border_side(
    painter: &egui::Painter,
    a: Pos2,
    b: Pos2,
    line: BorderLine,
    color: Color32,
    horizontal: bool,
) {
    match line {
        BorderLine::None => {}
        BorderLine::Thin => {
            painter.line_segment([a, b], Stroke::new(1.0_f32, color));
        }
        BorderLine::Medium => {
            painter.line_segment([a, b], Stroke::new(2.0_f32, color));
        }
        BorderLine::Thick => {
            painter.line_segment([a, b], Stroke::new(3.0_f32, color));
        }
        BorderLine::Double => {
            let off = if horizontal {
                Vec2::new(0.0, -2.0)
            } else {
                Vec2::new(-2.0, 0.0)
            };
            painter.line_segment([a, b], Stroke::new(1.0_f32, color));
            painter.line_segment([a + off, b + off], Stroke::new(1.0_f32, color));
        }
    }
}



/// `freeze_cols` sonrasındaki sütunlar için `target_col` sol X ofsetini (piksel) O(K) hızda hesaplar
/// (`16.384` sütuna kadar mikrosaniye altında çalışır!).
pub(crate) fn col_scroll_x_offset(sheet: &Sheet, freeze_cols: usize, target_col: usize, zoom: f32) -> f64 {
    if target_col <= freeze_cols {
        return 0.0;
    }
    let def_w = (anvilgrid_core::DEFAULT_COL_WIDTH * zoom).round().max(1.0) as f64;
    let mut x = (target_col - freeze_cols) as f64 * def_w;
    let custom_end = sheet.col_widths.len().min(target_col);
    for c in freeze_cols..custom_end {
        if sheet.is_col_hidden(c) {
            x -= def_w;
        } else {
            let w = (sheet.col_widths[c] * zoom).round().max(1.0) as f64;
            x += w - def_w;
        }
    }
    for &hc in &sheet.hidden_cols {
        if hc >= custom_end && hc < target_col {
            x -= def_w;
        }
    }
    x.max(0.0)
}

/// Kesikli (Marching Ants / önizleme) dikdörtgen kenarlığı çizer.
fn paint_dashed_rect(
    painter: &egui::Painter,
    rect: Rect,
    color: Color32,
    thickness: f32,
    phase: f32,
) {
    let dash = 6.0_f32;
    let gap = 4.0_f32;
    let step = dash + gap;
    let st = Stroke::new(thickness, color);
    let draw_edge = |a: Pos2, b: Pos2| {
        let delta = b - a;
        let len = delta.length();
        if len < 1.0 {
            return;
        }
        let dir = delta / len;
        let mut t = phase.rem_euclid(step);
        while t < len {
            let t0 = t;
            let t1 = (t + dash).min(len);
            painter.line_segment([a + dir * t0, a + dir * t1], st);
            t += step;
        }
    };
    draw_edge(rect.left_top(), rect.right_top());
    draw_edge(rect.right_top(), rect.right_bottom());
    draw_edge(rect.right_bottom(), rect.left_bottom());
    draw_edge(rect.left_bottom(), rect.left_top());
}

/// GPU dokusu için güvenli maksimum kenar boyutu (düşük VRAM / eski OpenGL kartlarında taşmayı önler;
/// ham `img.bytes` `.xlsx` kaydı için kayıpsız korunur).
pub(crate) const MAX_GPU_IMAGE_TEX_SIDE: u32 = 2048;

/// Gömülü görsel baytları için hızlı içerik özeti (aynı bayt uzunluğundaki görsel değişimlerinde
/// eski GPU dokusunun önbellekten yanlış dönmesini önler).
pub(crate) fn image_bytes_content_hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ (bytes.len() as u64);
    let mix = |h: &mut u64, slice: &[u8]| {
        for &b in slice {
            *h ^= b as u64;
            *h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    if bytes.len() <= 65_536 {
        mix(&mut h, bytes);
    } else {
        mix(&mut h, &bytes[..16_384]);
        let mid = bytes.len() / 2;
        mix(&mut h, &bytes[mid.saturating_sub(8_192)..(mid + 8_192).min(bytes.len())]);
        mix(&mut h, &bytes[bytes.len() - 16_384..]);
    }
    h
}

/// JPEG APP1 EXIF yönlendirme etiketini (`0x0112`, 1..=8) sınır kontrollü okur.
pub(crate) fn read_jpeg_exif_orientation(bytes: &[u8]) -> u16 {
    if bytes.len() < 14 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return 1;
    }
    let mut i = 2usize;
    let mut segments_seen = 0usize;
    while i + 4 <= bytes.len() && segments_seen < 256 {
        segments_seen += 1;
        while i < bytes.len() && bytes[i] != 0xFF {
            i += 1;
        }
        while i < bytes.len() && bytes[i] == 0xFF {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let marker = bytes[i];
        i += 1;
        if marker == 0xD9 || marker == 0xDA {
            break; // EOI / SOS
        }
        if marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            continue;
        }
        if i + 2 > bytes.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
        if seg_len < 2 || i + seg_len > bytes.len() {
            break;
        }
        let payload = &bytes[i + 2..i + seg_len];
        i += seg_len;
        if marker == 0xE1 && payload.len() >= 14 && &payload[0..6] == b"Exif\0\0" {
            let tiff = &payload[6..];
            let le = match &tiff[0..2] {
                b"II" => true,
                b"MM" => false,
                _ => continue,
            };
            let rd16 = |off: usize| -> Option<u16> {
                let s = tiff.get(off..off + 2)?;
                Some(if le {
                    u16::from_le_bytes([s[0], s[1]])
                } else {
                    u16::from_be_bytes([s[0], s[1]])
                })
            };
            let rd32 = |off: usize| -> Option<u32> {
                let s = tiff.get(off..off + 4)?;
                Some(if le {
                    u32::from_le_bytes([s[0], s[1], s[2], s[3]])
                } else {
                    u32::from_be_bytes([s[0], s[1], s[2], s[3]])
                })
            };
            if rd16(2) != Some(42) {
                continue;
            }
            let Some(ifd_off) = rd32(4).map(|v| v as usize) else {
                continue;
            };
            let Some(entry_count) = rd16(ifd_off).map(|v| (v as usize).min(256)) else {
                continue;
            };
            for e in 0..entry_count {
                let eoff = ifd_off.saturating_add(2).saturating_add(e.saturating_mul(12));
                if rd16(eoff) == Some(0x0112) {
                    if let Some(orient) = rd16(eoff + 8) {
                        if (1..=8).contains(&orient) {
                            return orient;
                        }
                    }
                }
            }
        }
    }
    1
}

fn apply_exif_orientation(img: image::DynamicImage, orientation: u16) -> image::DynamicImage {
    match orientation {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

/// Gömülü görsel baytlarını (PNG/JPEG/BMP/GIF/WebP/TIFF/ICO) çözer, JPEG EXIF yönünü uygular ve
/// GPU belleğini korumak için `2048px` üstündeki görselleri yumuşak biçimde ölçekler (`img.bytes` değişmez).
pub(crate) fn decode_embedded_image_for_gpu(bytes: &[u8]) -> Option<egui::ColorImage> {
    let mut dyn_img = image::load_from_memory(bytes).ok()?;
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        let orient = read_jpeg_exif_orientation(bytes);
        if orient != 1 {
            dyn_img = apply_exif_orientation(dyn_img, orient);
        }
    }
    if dyn_img.width() > MAX_GPU_IMAGE_TEX_SIDE || dyn_img.height() > MAX_GPU_IMAGE_TEX_SIDE {
        dyn_img = dyn_img.resize(
            MAX_GPU_IMAGE_TEX_SIDE,
            MAX_GPU_IMAGE_TEX_SIDE,
            image::imageops::FilterType::Triangle,
        );
    }
    let rgba = dyn_img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

/// Gömülü görselin dondurulmuş bölmeleri (freeze_rows / freeze_cols) doğru hesaba katan ekran dikdörtgenini verir.
#[allow(clippy::too_many_arguments)]
pub(crate) fn floating_image_screen_rect(
    sheet: &Sheet,
    row_metrics: &RowMetrics,
    freeze_cols: usize,
    frozen_w: f32,
    cells_rect: Rect,
    scroll_x: f64,
    scroll_y: f64,
    zoom: f32,
    anchor_row: usize,
    anchor_col: usize,
    width_px: u32,
    height_px: u32,
) -> (Rect, f32, f32) {
    let (cx, cy) = cell_content_origin(
        sheet,
        row_metrics,
        freeze_cols,
        frozen_w,
        zoom,
        anchor_row,
        anchor_col,
    );
    let sx = if anchor_col < freeze_cols {
        (cells_rect.min.x + cx).round()
    } else {
        (cells_rect.min.x + cx - scroll_x as f32).round()
    };
    let sy = if anchor_row < row_metrics.freeze_rows {
        (cells_rect.min.y + cy).round()
    } else {
        (cells_rect.min.y + cy - scroll_y as f32).round()
    };
    let rw = (width_px as f32 * zoom).round().max(32.0);
    let rh = (height_px as f32 * zoom).round().max(24.0);
    (Rect::from_min_size(Pos2::new(sx, sy), Vec2::new(rw, rh)), cx, cy)
}

/// Bir `(anchor_row, anchor_col)` konumunun ızgara içeriği piksel koordinatını hesaplar.
fn cell_content_origin(
    sheet: &Sheet,
    row_metrics: &RowMetrics,
    freeze_cols: usize,
    frozen_w: f32,
    zoom: f32,
    row: usize,
    col: usize,
) -> (f32, f32) {
    let x = if col < freeze_cols {
        col_scroll_x_offset(sheet, 0, col, zoom) as f32
    } else {
        frozen_w + col_scroll_x_offset(sheet, freeze_cols, col, zoom) as f32
    };
    let y = if row < row_metrics.freeze_rows {
        row_metrics
            .frozen_rows
            .iter()
            .find(|&&(r, _, _)| r == row)
            .map(|&(_, rel_y, _)| rel_y)
            .unwrap_or(0.0)
    } else {
        row_metrics.frozen_h + row_metrics.scroll_row_top_y(row) as f32
    };
    (x, y)
}

/// Ekran koordinatındaki bir X değerine en yakın sütun indeksini bulur.
fn content_x_to_col(sheet: &Sheet, x_px: f32, zoom: f32) -> usize {
    let default_col_w = (anvilgrid_core::DEFAULT_COL_WIDTH * zoom).round().max(1.0);
    let cm = ColMetrics::build(sheet, EXCEL_MAX_COLS, 0, zoom, default_col_w);
    let (c, _) = cm.col_at_scroll_x(x_px.max(0.0) as f64);
    c
}

fn default_chart_layout(idx: usize) -> (f32, f32, f32, f32) {
    (
        380.0 + (idx as f32 * 34.0),
        36.0 + (idx as f32 * 34.0),
        360.0,
        220.0,
    )
}

/// Yüzen gömülü görseller ve canlı grafiklerin fare etkileşimini (seçme, sürükle-taşıma, köşeden boyutlandırma) yönetir.
#[allow(clippy::too_many_arguments)]
fn handle_floating_objects_pointer(
    ui: &mut Ui,
    state: &mut AppState,
    cells_rect: Rect,
    zoom: f32,
    _row_h: f32,
    row_metrics: &RowMetrics,
    frozen_w: f32,
    freeze_cols: usize,
) -> bool {
    if !state.show_floating_objects {
        return false;
    }
    let s_idx = state.wb.active_sheet;
    let img_count = state.wb.sheets[s_idx].images.len();
    let chart_count = state.wb.sheets[s_idx].charts.len();
    let slicer_count = state.wb.sheets[s_idx].slicers.len();
    if img_count == 0 && chart_count == 0 && slicer_count == 0 {
        state.floating_drag = None;
        return false;
    }

    // Aktif sürükleme / boyutlandırma devam ediyorsa işle
    if let Some((obj_id, is_resize, start_mouse, init_x, init_y, init_w, init_h)) = state.floating_drag {
        ui.ctx().set_cursor_icon(if is_resize {
            CursorIcon::ResizeNwSe
        } else {
            CursorIcon::Grabbing
        });
        if ui.input(|i| i.pointer.primary_down()) {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                let dx = (pos.x - start_mouse.x) / zoom;
                let dy = (pos.y - start_mouse.y) / zoom;
                match obj_id {
                    FloatingObjId::Image(i) => {
                        if i < state.wb.sheets[s_idx].images.len() {
                            if is_resize {
                                state.wb.sheets[s_idx].images[i].width_px =
                                    (init_w + dx).clamp(48.0, 1200.0).round() as u32;
                                state.wb.sheets[s_idx].images[i].height_px =
                                    (init_h + dy).clamp(36.0, 900.0).round() as u32;
                            } else {
                                let target_screen_x = init_x + (pos.x - start_mouse.x);
                                let target_screen_y = init_y + (pos.y - start_mouse.y);
                                let rel_x = (target_screen_x - cells_rect.min.x).max(0.0);
                                let rel_y = (target_screen_y - cells_rect.min.y).max(0.0);
                                let new_col = if freeze_cols > 0 && rel_x < frozen_w {
                                    content_x_to_col(&state.wb.sheets[s_idx], rel_x, zoom)
                                        .min(freeze_cols.saturating_sub(1))
                                } else {
                                    let default_col_w =
                                        (anvilgrid_core::DEFAULT_COL_WIDTH * zoom).round().max(1.0);
                                    let cm = ColMetrics::build(
                                        &state.wb.sheets[s_idx],
                                        EXCEL_MAX_COLS,
                                        freeze_cols,
                                        zoom,
                                        default_col_w,
                                    );
                                    let (c, _) = cm.col_at_scroll_x(
                                        ((rel_x - frozen_w).max(0.0) as f64 + state.scroll_x).max(0.0),
                                    );
                                    c
                                };
                                let new_row = if row_metrics.freeze_rows > 0 && rel_y < row_metrics.frozen_h {
                                    row_metrics
                                        .frozen_rows
                                        .iter()
                                        .find(|&&(_, ry, rh)| rel_y >= ry && rel_y < ry + rh)
                                        .map(|&(r, _, _)| r)
                                        .unwrap_or(0)
                                } else {
                                    let (r, _) = row_metrics.row_at_scroll_y(
                                        ((rel_y - row_metrics.frozen_h).max(0.0) as f64 + state.scroll_y)
                                            .max(0.0),
                                    );
                                    r
                                };
                                state.wb.sheets[s_idx].images[i].anchor_col = new_col;
                                state.wb.sheets[s_idx].images[i].anchor_row = new_row;
                            }
                            state.wb.dirty = true;
                        }
                    }
                    FloatingObjId::Chart(i) => {
                        if i < state.wb.sheets[s_idx].charts.len() {
                            let entry = state
                                .floating_chart_layouts
                                .entry((s_idx, i))
                                .or_insert_with(|| default_chart_layout(i));
                            if is_resize {
                                entry.2 = (init_w + dx).clamp(220.0, 960.0);
                                entry.3 = (init_h + dy).clamp(150.0, 680.0);
                            } else {
                                entry.0 = (init_x + dx).max(0.0);
                                entry.1 = (init_y + dy).max(0.0);
                            }
                        }
                    }
                    FloatingObjId::Slicer(i) => {
                        if i < state.wb.sheets[s_idx].slicers.len() {
                            let sl = &mut state.wb.sheets[s_idx].slicers[i];
                            if is_resize {
                                sl.width = (init_w + dx).clamp(156.0, 420.0);
                                sl.height = (init_h + dy).clamp(140.0, 560.0);
                            } else {
                                sl.x = (init_x + dx).max(0.0);
                                sl.y = (init_y + dy).max(0.0);
                            }
                            state.wb.dirty = true;
                        }
                    }
                }
            }
        } else {
            state.floating_drag = None;
        }
        return true;
    }

    let Some(pos) = ui.input(|i| i.pointer.hover_pos()) else {
        return false;
    };
    if !cells_rect.contains(pos) {
        return false;
    }

    // En üstte olan Veri Dilimleyicileri (Slicers) için hit-test
    for i in (0..slicer_count).rev() {
        let sl = &state.wb.sheets[s_idx].slicers[i];
        let (ox, oy, w, h) = (sl.x, sl.y, sl.width, sl.height);
        let rect = Rect::from_min_size(
            Pos2::new(
                (cells_rect.min.x + ox * zoom - state.scroll_x as f32).round(),
                (cells_rect.min.y + oy * zoom - state.scroll_y as f32).round(),
            ),
            Vec2::new((w * zoom).round(), (h * zoom).round()),
        );
        if !rect.contains(pos) {
            continue;
        }
        let resize_rect = Rect::from_min_max(
            Pos2::new(rect.max.x - 14.0, rect.max.y - 14.0),
            rect.max,
        );
        let header_drag_rect = Rect::from_min_size(
            rect.min,
            Vec2::new((rect.width() - 78.0).max(20.0), 26.0),
        );
        let header_btns_rect = Rect::from_min_max(
            Pos2::new((rect.max.x - 78.0).max(rect.min.x), rect.min.y),
            Pos2::new(rect.max.x, rect.min.y + 26.0),
        );
        if header_btns_rect.contains(pos) {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            return true;
        }
        if resize_rect.contains(pos) {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeNwSe);
            if ui.input(|inp| inp.pointer.primary_pressed()) {
                state.selected_floating_obj = Some(FloatingObjId::Slicer(i));
                state.floating_drag = Some((FloatingObjId::Slicer(i), true, pos, ox, oy, w, h));
                return true;
            }
        } else if header_drag_rect.contains(pos) {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
            if ui.input(|inp| inp.pointer.primary_pressed()) {
                state.selected_floating_obj = Some(FloatingObjId::Slicer(i));
                state.floating_drag = Some((FloatingObjId::Slicer(i), false, pos, ox, oy, w, h));
                return true;
            }
        } else if ui.input(|inp| inp.pointer.primary_pressed()) {
            state.selected_floating_obj = Some(FloatingObjId::Slicer(i));
            return true;
        }
        return true;
    }

    // Üstte olan grafiklerden geriye doğru hit-test
    for i in (0..chart_count).rev() {
        let (ox, oy, w, h) = state
            .floating_chart_layouts
            .get(&(s_idx, i))
            .copied()
            .unwrap_or_else(|| default_chart_layout(i));
        let rect = Rect::from_min_size(
            Pos2::new(
                (cells_rect.min.x + ox * zoom - state.scroll_x as f32).round(),
                (cells_rect.min.y + oy * zoom - state.scroll_y as f32).round(),
            ),
            Vec2::new((w * zoom).round(), (h * zoom).round()),
        );
        if !rect.contains(pos) {
            continue;
        }
        let resize_rect = Rect::from_min_max(
            Pos2::new(rect.max.x - 14.0, rect.max.y - 14.0),
            rect.max,
        );
        let header_drag_rect = Rect::from_min_size(
            rect.min,
            Vec2::new((rect.width() - 70.0).max(20.0), 24.0),
        );
        let header_btns_rect = Rect::from_min_max(
            Pos2::new((rect.max.x - 70.0).max(rect.min.x), rect.min.y),
            Pos2::new(rect.max.x, rect.min.y + 24.0),
        );
        if header_btns_rect.contains(pos) {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            return true;
        }
        if resize_rect.contains(pos) {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeNwSe);
            if ui.input(|inp| inp.pointer.primary_pressed()) {
                state.selected_floating_obj = Some(FloatingObjId::Chart(i));
                state.floating_drag = Some((FloatingObjId::Chart(i), true, pos, ox, oy, w, h));
                return true;
            }
        } else if header_drag_rect.contains(pos) {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
            if ui.input(|inp| inp.pointer.primary_pressed()) {
                state.selected_floating_obj = Some(FloatingObjId::Chart(i));
                state.floating_drag = Some((FloatingObjId::Chart(i), false, pos, ox, oy, w, h));
                return true;
            }
        } else if ui.input(|inp| inp.pointer.primary_pressed()) {
            state.selected_floating_obj = Some(FloatingObjId::Chart(i));
            return true;
        }
        return true;
    }

    // Gömülü görseller için hit-test (dondurulmuş bölme farkındalıklı)
    for i in (0..img_count).rev() {
        let img = &state.wb.sheets[s_idx].images[i];
        let (rect, _, _) = floating_image_screen_rect(
            &state.wb.sheets[s_idx],
            row_metrics,
            freeze_cols,
            frozen_w,
            cells_rect,
            state.scroll_x,
            state.scroll_y,
            zoom,
            img.anchor_row,
            img.anchor_col,
            img.width_px,
            img.height_px,
        );
        if !rect.contains(pos) {
            continue;
        }
        let resize_rect = Rect::from_min_max(
            Pos2::new(rect.max.x - 14.0, rect.max.y - 14.0),
            rect.max,
        );
        let (iw, ih) = (img.width_px as f32, img.height_px as f32);
        if resize_rect.contains(pos) {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeNwSe);
            if ui.input(|inp| inp.pointer.primary_pressed()) {
                state.selected_floating_obj = Some(FloatingObjId::Image(i));
                state.floating_drag = Some((FloatingObjId::Image(i), true, pos, rect.min.x, rect.min.y, iw, ih));
                return true;
            }
        } else {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
            if ui.input(|inp| inp.pointer.primary_pressed()) {
                state.selected_floating_obj = Some(FloatingObjId::Image(i));
                state.floating_drag = Some((FloatingObjId::Image(i), false, pos, rect.min.x, rect.min.y, iw, ih));
                return true;
            }
        }
        return true;
    }

    false
}

/// Izgara üzerinde yüzen gömülü görselleri (`sheet.images`) ve canlı grafikleri (`sheet.charts`) çizer.
#[allow(clippy::too_many_arguments)]
fn draw_floating_objects_overlay(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &ExcelPalette,
    cells_rect: Rect,
    zoom: f32,
    _row_h: f32,
    row_metrics: &RowMetrics,
    frozen_w: f32,
    freeze_cols: usize,
) {
    if !state.show_floating_objects {
        return;
    }
    let s_idx = state.wb.active_sheet;
    let img_count = state.wb.sheets[s_idx].images.len();
    let chart_count = state.wb.sheets[s_idx].charts.len();
    let slicer_count = state.wb.sheets[s_idx].slicers.len();
    if img_count == 0 && chart_count == 0 && slicer_count == 0 {
        return;
    }

    let overlay_painter = ui.painter_at(cells_rect);

    // 1. Gömülü Görseller (lazy GPU doku önbelleği + EXIF yön + <=2048px ölçekleme + içerik özeti anahtarı)
    for i in 0..img_count {
        let (anchor_row, anchor_col, w_px, h_px, bytes_len, content_hash, name) = {
            let img = &state.wb.sheets[s_idx].images[i];
            (
                img.anchor_row,
                img.anchor_col,
                img.width_px,
                img.height_px,
                img.bytes.len(),
                image_bytes_content_hash(&img.bytes),
                img.name.clone(),
            )
        };
        let (rect, _, _) = floating_image_screen_rect(
            &state.wb.sheets[s_idx],
            row_metrics,
            freeze_cols,
            frozen_w,
            cells_rect,
            state.scroll_x,
            state.scroll_y,
            zoom,
            anchor_row,
            anchor_col,
            w_px,
            h_px,
        );
        if !rect.intersects(cells_rect) {
            continue;
        }

        let cache_key = (s_idx, i, bytes_len, content_hash);
        if !state.image_tex_cache.contains_key(&cache_key) && !state.image_tex_failed.contains(&cache_key) {
            let bytes = &state.wb.sheets[s_idx].images[i].bytes;
            if let Some(color_img) = decode_embedded_image_for_gpu(bytes) {
                let tex = ui.ctx().load_texture(
                    format!("sheet_img_{}_{}_{}_{:x}", s_idx, i, bytes_len, content_hash),
                    color_img,
                    egui::TextureOptions::LINEAR,
                );
                state.image_tex_cache.insert(cache_key, tex);
            } else {
                state.image_tex_failed.insert(cache_key);
            }
        }

        if let Some(tex) = state.image_tex_cache.get(&cache_key) {
            overlay_painter.image(
                tex.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            overlay_painter.rect_filled(rect, 4.0, pal.ribbon_card_bg);
            overlay_painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                format!("Görsel: {}", name),
                regular_font(11.0),
                pal.text_muted,
            );
        }

        let is_sel = state.selected_floating_obj == Some(FloatingObjId::Image(i));
        let border_col = if is_sel {
            pal.excel_green_bright
        } else {
            pal.ribbon_border
        };
        overlay_painter.rect_stroke(
            rect,
            2.0,
            Stroke::new(if is_sel { 2.0_f32 } else { 1.0_f32 }, border_col),
            egui::StrokeKind::Inside,
        );
        if is_sel {
            let grip = Rect::from_center_size(rect.right_bottom(), Vec2::splat(9.0));
            overlay_painter.rect_filled(grip, 2.0, pal.excel_green_bright);
            overlay_painter.rect_stroke(
                grip,
                2.0,
                Stroke::new(1.0_f32, pal.grid_bg),
                egui::StrokeKind::Outside,
            );
        }
    }

    // 2. Canlı Yüzen Grafikler (doğrudan sayfa üzerinde etkileşimli vektörel önizleme + Büyüt / Taşı / Boyutlandır)
    let mut open_studio_idx: Option<usize> = None;
    let mut delete_chart_idx: Option<usize> = None;
    let hover_pos = ui.input(|i| i.pointer.hover_pos());
    for i in 0..chart_count {
        let (ox, oy, w, h) = state
            .floating_chart_layouts
            .get(&(s_idx, i))
            .copied()
            .unwrap_or_else(|| default_chart_layout(i));
        let rect = Rect::from_min_size(
            Pos2::new(
                (cells_rect.min.x + ox * zoom - state.scroll_x as f32).round(),
                (cells_rect.min.y + oy * zoom - state.scroll_y as f32).round(),
            ),
            Vec2::new((w * zoom).round(), (h * zoom).round()),
        );
        if !rect.intersects(cells_rect) {
            continue;
        }
        let is_sel = state.selected_floating_obj == Some(FloatingObjId::Chart(i));
        overlay_painter.rect_filled(rect, 6.0, pal.ribbon_card_bg);
        overlay_painter.rect_stroke(
            rect,
            6.0,
            Stroke::new(
                if is_sel { 2.0_f32 } else { 1.0_f32 },
                if is_sel {
                    pal.excel_green_bright
                } else {
                    pal.ribbon_border
                },
            ),
            egui::StrokeKind::Inside,
        );

        let header_h = 24.0_f32;
        let hdr_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), header_h));
        overlay_painter.rect_filled(hdr_rect, 4.0, pal.header_bg);
        let spec = state.wb.sheets[s_idx].charts[i].clone();
        let title_clip = Rect::from_min_max(
            hdr_rect.min,
            Pos2::new((hdr_rect.max.x - 72.0).max(hdr_rect.min.x + 16.0), hdr_rect.max.y),
        );
        overlay_painter.with_clip_rect(title_clip.intersect(cells_rect)).text(
            Pos2::new(hdr_rect.min.x + 8.0, hdr_rect.center().y),
            Align2::LEFT_CENTER,
            &spec.title,
            bold_font(11.0),
            pal.text_primary,
        );

        // Sağ üst: Büyüt + Kapat düğmeleri
        let close_btn = Rect::from_min_size(
            Pos2::new(hdr_rect.max.x - 22.0, hdr_rect.min.y + 3.0),
            Vec2::new(18.0, 18.0),
        );
        let expand_btn = Rect::from_min_size(
            Pos2::new(hdr_rect.max.x - 66.0, hdr_rect.min.y + 3.0),
            Vec2::new(40.0, 18.0),
        );
        if cells_rect.contains(expand_btn.center()) {
            let exp_resp = ui
                .interact(expand_btn, ui.id().with(("fl_ch_exp", s_idx, i)), Sense::click())
                .on_hover_text("Grafik Stüdyosunda Aç");
            if exp_resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            overlay_painter.rect_filled(
                expand_btn,
                3.0,
                if exp_resp.hovered() {
                    pal.btn_hover_bg
                } else {
                    pal.ribbon_card_bg
                },
            );
            overlay_painter.text(
                expand_btn.center(),
                Align2::CENTER_CENTER,
                "Büyüt",
                regular_font(9.5),
                pal.text_primary,
            );
            if exp_resp.clicked() {
                open_studio_idx = Some(i);
            }
        }
        if cells_rect.contains(close_btn.center()) {
            let cls_resp = ui
                .interact(close_btn, ui.id().with(("fl_ch_cls", s_idx, i)), Sense::click())
                .on_hover_text("Grafiği Sil");
            if cls_resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            overlay_painter.rect_filled(
                close_btn,
                3.0,
                if cls_resp.hovered() {
                    pal.danger_red
                } else {
                    pal.ribbon_card_bg
                },
            );
            overlay_painter.text(
                close_btn.center(),
                Align2::CENTER_CENTER,
                "×",
                bold_font(11.5),
                if cls_resp.hovered() {
                    Color32::WHITE
                } else {
                    pal.text_muted
                },
            );
            if cls_resp.clicked() {
                delete_chart_idx = Some(i);
            }
        }

        // Canlı vektörel grafik gövdesi
        let body_rect = Rect::from_min_max(
            Pos2::new(rect.min.x + 4.0, rect.min.y + header_h + 2.0),
            Pos2::new(rect.max.x - 4.0, rect.max.y - 4.0),
        )
        .intersect(cells_rect);
        if body_rect.width() > 40.0 && body_rect.height() > 40.0 {
            let points = crate::charts::extract_chart_series_cached(state, s_idx, i, &spec);
            if !points.is_empty() {
                let hp = hover_pos.filter(|p| body_rect.contains(*p));
                crate::charts::draw_chart_canvas(ui, pal, body_rect, &spec, &points, hp);
            } else {
                overlay_painter.text(
                    body_rect.center(),
                    Align2::CENTER_CENTER,
                    "Sayısal veri yok",
                    regular_font(11.0),
                    pal.text_muted,
                );
            }
        }

        // Sağ alt boyutlandırma tutamacı
        let grip = Rect::from_center_size(rect.right_bottom(), Vec2::splat(9.0));
        overlay_painter.rect_filled(grip, 2.0, pal.excel_green_bright);
    }

    if let Some(idx) = open_studio_idx {
        state.active_chart_idx = idx;
        state.charts_window_open = true;
    }
    if let Some(idx) = delete_chart_idx {
        state.remove_floating_chart(s_idx, idx);
    }

    // 3. Etkileşimli Yüzen Veri Dilimleyici (Slicer) Kartları
    if slicer_count > 0 {
        let mut toggle_pill: Option<(usize, String)> = None;
        let mut clear_slicer_idx: Option<usize> = None;
        let mut remove_slicer_idx: Option<usize> = None;

        for i in 0..slicer_count {
            let sl = state.wb.sheets[s_idx].slicers[i].clone();
            let rect = Rect::from_min_size(
                Pos2::new(
                    (cells_rect.min.x + sl.x * zoom - state.scroll_x as f32).round(),
                    (cells_rect.min.y + sl.y * zoom - state.scroll_y as f32).round(),
                ),
                Vec2::new((sl.width * zoom).round(), (sl.height * zoom).round()),
            );
            if !rect.intersects(cells_rect) {
                continue;
            }
            let is_sel = state.selected_floating_obj == Some(FloatingObjId::Slicer(i));
            let has_filter = !sl.selected_values.is_empty();

            overlay_painter.rect_filled(rect, 7.0, pal.ribbon_card_bg);
            overlay_painter.rect_stroke(
                rect,
                7.0,
                Stroke::new(
                    if is_sel || has_filter { 1.8_f32 } else { 1.0_f32 },
                    if is_sel || has_filter {
                        pal.excel_green_bright
                    } else {
                        pal.ribbon_border
                    },
                ),
                egui::StrokeKind::Inside,
            );

            let header_h = 26.0_f32;
            let hdr_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), header_h));
            overlay_painter.rect_filled(hdr_rect, 6.0, pal.header_bg);

            let title_text = if has_filter {
                format!("{} ({})", sl.title, sl.selected_values.len())
            } else {
                sl.title.clone()
            };
            let title_clip = Rect::from_min_max(
                hdr_rect.min,
                Pos2::new((hdr_rect.max.x - 76.0).max(hdr_rect.min.x + 16.0), hdr_rect.max.y),
            );
            overlay_painter
                .with_clip_rect(title_clip.intersect(cells_rect))
                .text(
                    Pos2::new(hdr_rect.min.x + 8.0, hdr_rect.center().y),
                    Align2::LEFT_CENTER,
                    &title_text,
                    bold_font(11.0),
                    pal.text_primary,
                );

            // Sağ üst: "Temizle" + "×" düğmeleri
            let close_btn = Rect::from_min_size(
                Pos2::new(hdr_rect.max.x - 22.0, hdr_rect.min.y + 4.0),
                Vec2::new(18.0, 18.0),
            );
            let clear_btn = Rect::from_min_size(
                Pos2::new(hdr_rect.max.x - 72.0, hdr_rect.min.y + 4.0),
                Vec2::new(46.0, 18.0),
            );
            if cells_rect.contains(clear_btn.center()) {
                let clr_resp = ui
                    .interact(clear_btn, ui.id().with(("fl_sl_clr", s_idx, sl.id)), Sense::click())
                    .on_hover_text("Dilimleyici filtresini temizle");
                if clr_resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                overlay_painter.rect_filled(
                    clear_btn,
                    3.0,
                    if clr_resp.hovered() {
                        pal.btn_hover_bg
                    } else if has_filter {
                        pal.excel_green.gamma_multiply(0.25)
                    } else {
                        pal.ribbon_card_bg
                    },
                );
                overlay_painter.text(
                    clear_btn.center(),
                    Align2::CENTER_CENTER,
                    "Temizle",
                    regular_font(9.5),
                    if has_filter {
                        pal.excel_green_bright
                    } else {
                        pal.text_muted
                    },
                );
                if clr_resp.clicked() {
                    clear_slicer_idx = Some(i);
                }
            }
            if cells_rect.contains(close_btn.center()) {
                let cls_resp = ui
                    .interact(close_btn, ui.id().with(("fl_sl_cls", s_idx, sl.id)), Sense::click())
                    .on_hover_text("Dilimleyiciyi Kaldır");
                if cls_resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                overlay_painter.rect_filled(
                    close_btn,
                    3.0,
                    if cls_resp.hovered() {
                        pal.danger_red
                    } else {
                        pal.ribbon_card_bg
                    },
                );
                overlay_painter.text(
                    close_btn.center(),
                    Align2::CENTER_CENTER,
                    "×",
                    bold_font(11.5),
                    if cls_resp.hovered() {
                        Color32::WHITE
                    } else {
                        pal.text_muted
                    },
                );
                if cls_resp.clicked() {
                    remove_slicer_idx = Some(i);
                }
            }

            // Benzersiz sütun değerlerini önbellekten oku (yalnızca data_revision veya filter_revision değişince hesapla!)
            let distinct_vals = {
                let rev_key = {
                    let sh = &state.wb.sheets[s_idx];
                    (sh.data_revision, sh.filter_revision)
                };
                if let Some((cached_rev, cached_vals)) = state.slicer_unique_cache.get(&(s_idx, sl.id)) {
                    if *cached_rev == rev_key {
                        cached_vals.clone()
                    } else {
                        let sh = &state.wb.sheets[s_idx];
                        let start_r = if sh.row_count > 1 {
                            (sh.filter.header_row + 1).min(sh.row_count)
                        } else {
                            0
                        };
                        let uniq = anvilgrid_core::extract_unique_values_cascading(
                            sl.col_index,
                            &sh.columns,
                            &sh.styles,
                            &sh.filter.rules,
                            start_r,
                            sh.row_count,
                            &state.wb.string_pool,
                            &state.wb.style_table,
                            120,
                        );
                        let mut vals: Vec<(String, usize)> = uniq.items;
                        if uniq.blank_count > 0 {
                            vals.push(("(Boş)".to_string(), uniq.blank_count));
                        }
                        state
                            .slicer_unique_cache
                            .insert((s_idx, sl.id), (rev_key, vals.clone()));
                        vals
                    }
                } else {
                    let sh = &state.wb.sheets[s_idx];
                    let start_r = if sh.row_count > 1 {
                        (sh.filter.header_row + 1).min(sh.row_count)
                    } else {
                        0
                    };
                    let uniq = anvilgrid_core::extract_unique_values_cascading(
                        sl.col_index,
                        &sh.columns,
                        &sh.styles,
                        &sh.filter.rules,
                        start_r,
                        sh.row_count,
                        &state.wb.string_pool,
                        &state.wb.style_table,
                        120,
                    );
                    let mut vals: Vec<(String, usize)> = uniq.items;
                    if uniq.blank_count > 0 {
                        vals.push(("(Boş)".to_string(), uniq.blank_count));
                    }
                    state
                        .slicer_unique_cache
                        .insert((s_idx, sl.id), (rev_key, vals.clone()));
                    vals
                }
            };

            let body_rect = Rect::from_min_max(
                Pos2::new(rect.min.x + 6.0, rect.min.y + header_h + 5.0),
                Pos2::new(rect.max.x - 6.0, rect.max.y - 10.0),
            )
            .intersect(cells_rect);

            if body_rect.width() > 36.0 && body_rect.height() > 24.0 {
                let mut child_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(body_rect)
                        .layout(egui::Layout::top_down(egui::Align::LEFT)),
                );
                child_ui.set_clip_rect(body_rect.intersect(cells_rect).intersect(ui.clip_rect()));
                egui::ScrollArea::vertical()
                    .id_salt(("slicer_scroll", s_idx, sl.id))
                    .max_height(body_rect.height())
                    .auto_shrink([false, false])
                    .show(&mut child_ui, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                        if distinct_vals.is_empty() {
                            ui.label(
                                egui::RichText::new("Bu sütunda veri yok")
                                    .font(regular_font(10.5))
                                    .color(pal.text_muted),
                            );
                        } else {
                            let pill_w = (body_rect.width() - 10.0).max(60.0);
                            for (val, count) in &distinct_vals {
                                let is_active = sl.selected_values.iter().any(|v| v == val);
                                let (pr, presp) = ui.allocate_exact_size(
                                    Vec2::new(pill_w, 22.0),
                                    Sense::click(),
                                );
                                if presp.hovered() {
                                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                }
                                let fill = if is_active {
                                    pal.solid_accent_bg()
                                } else if presp.hovered() {
                                    pal.btn_hover_bg
                                } else {
                                    pal.input_bg
                                };
                                ui.painter().rect_filled(pr, 4.0, fill);
                                ui.painter().rect_stroke(
                                    pr,
                                    4.0,
                                    Stroke::new(
                                        1.0_f32,
                                        if is_active {
                                            pal.excel_green_bright
                                        } else {
                                            pal.ribbon_border
                                        },
                                    ),
                                    egui::StrokeKind::Inside,
                                );
                                let txt_col = if is_active {
                                    Color32::WHITE
                                } else {
                                    pal.text_primary
                                };
                                let cnt_col = if is_active {
                                    Color32::WHITE
                                } else {
                                    pal.text_muted
                                };
                                ui.painter()
                                    .with_clip_rect(
                                        Rect::from_min_max(
                                            pr.min,
                                            Pos2::new(
                                                (pr.max.x - 32.0).max(pr.min.x + 12.0),
                                                pr.max.y,
                                            ),
                                        )
                                        .intersect(ui.clip_rect()),
                                    )
                                    .text(
                                        Pos2::new(pr.min.x + 7.0, pr.center().y),
                                        Align2::LEFT_CENTER,
                                        val,
                                        if is_active {
                                            bold_font(10.5)
                                        } else {
                                            regular_font(10.5)
                                        },
                                        txt_col,
                                    );
                                ui.painter().text(
                                    Pos2::new(pr.max.x - 6.0, pr.center().y),
                                    Align2::RIGHT_CENTER,
                                    format!("{}", count),
                                    regular_font(9.5),
                                    cnt_col,
                                );
                                if presp.clicked() {
                                    toggle_pill = Some((i, val.clone()));
                                }
                            }
                        }
                    });
            }

            // Sağ alt boyutlandırma tutamacı
            let grip = Rect::from_center_size(rect.right_bottom(), Vec2::splat(8.0));
            overlay_painter.rect_filled(grip, 2.0, pal.excel_green_bright);
        }

        if let Some((idx, val)) = toggle_pill {
            state.toggle_slicer_value(s_idx, idx, &val);
        } else if let Some(idx) = clear_slicer_idx {
            state.clear_slicer_selection(s_idx, idx);
        } else if let Some(idx) = remove_slicer_idx {
            state.remove_slicer(s_idx, idx);
        }
    }
}

#[cfg(test)]
mod row_metrics_tests {
    use super::*;
    use anvilgrid_core::{CellValue, StringPool};

    #[test]
    fn test_row_metrics_exact_scroll_and_tall_rows() {
        let mut sheet = Sheet::new("Test");
        sheet.ensure_dimensions(100, 10);
        // Satır 1 (dondurulmuş) = 44 px, Satır 15 (indeks 14) = 150 px, Satır 6 (indeks 5) gizli
        sheet.set_row_height(0, 44.0);
        sheet.set_row_height(14, 150.0);
        sheet.hidden_rows.insert(5);

        let metrics = RowMetrics::build(&sheet, 100, 1, 1.0, 22.0);
        assert_eq!(metrics.frozen_h, 44.0);
        // 99 kaydırılabilir satır: 1 gizli (-22), 1 adet 150px (+128) => 99*22 - 22 + 128 = 2284
        assert_eq!(metrics.total_scrollable_h, 99.0 * 22.0 - 22.0 + 128.0);
        assert_eq!(metrics.total_content_h(), 44.0 + 2284.0);

        // Satır 14'ün üst Y konumu: satır 1..13 arası 13 satır, 1'i (5) gizli => 12 * 22 = 264
        let y14 = metrics.scroll_row_top_y(14);
        assert_eq!(y14, 12.0 * 22.0);
        // Satır 15 (görsel 15, yani 16. satır) tam olarak 264 + 150 = 414'te başlamalı (0 px boşluk!)
        let y15 = metrics.scroll_row_top_y(15);
        assert_eq!(y15, 264.0 + 150.0);

        // Uzun satırın her pikselinde row_at_scroll_y kesintisiz olarak satır 14'ü döndürmeli
        for dy in [0.0, 10.0, 75.0, 149.0] {
            let (vr, top) = metrics.row_at_scroll_y(y14 + dy);
            assert_eq!(vr, 14, "dy={} için yanlış satır!", dy);
            assert_eq!(top, y14);
        }
        // Tam 150. pikselde satır 15 başlamalı
        let (vr_next, top_next) = metrics.row_at_scroll_y(y15);
        assert_eq!(vr_next, 15);
        assert_eq!(top_next, y15);
    }

    #[test]
    fn test_row_metrics_with_active_filter() {
        use anvilgrid_core::{ColumnFilterRule, StyleTable};
        let mut sheet = Sheet::new("Filtered");
        let mut pool = StringPool::new();
        let style_table = StyleTable::new();
        sheet.ensure_dimensions(10, 2);
        sheet.set_cell_raw(0, 0, CellValue::Text("Kategori".into()), &mut pool);
        for r in 1..10 {
            let val = if r % 2 == 0 { "A" } else { "B" };
            sheet.set_cell_raw(r, 0, CellValue::Text(val.into()), &mut pool);
        }
        sheet.set_row_height(4, 110.0); // Fiziksel satır 4 ("A")
        sheet.filter.enabled = true;
        sheet.filter.header_row = 0;
        let allowed = std::iter::once("A".to_string()).collect();
        sheet.filter.rules.insert(
            0,
            ColumnFilterRule {
                allowed_values: Some(allowed),
                ..Default::default()
            },
        );
        sheet.filter.recompute(
            sheet.row_count,
            &sheet.columns,
            &sheet.styles,
            &pool,
            &style_table,
        );
        // Görünür satırlar: [0 (başlık), 2, 4, 6, 8]
        assert_eq!(sheet.filter.visible_rows, vec![0, 2, 4, 6, 8]);

        let metrics = RowMetrics::build(&sheet, sheet.filter.visible_rows.len(), 0, 1.0, 22.0);
        // Görsel 0(pr=0,22), 1(pr=2,22), 2(pr=4,110), 3(pr=6,22), 4(pr=8,22) => toplam 198
        assert_eq!(metrics.total_content_h(), 4.0 * 22.0 + 110.0);
        assert_eq!(metrics.scroll_row_top_y(2), 44.0);
        assert_eq!(metrics.scroll_row_top_y(3), 154.0);
        let (vr, top) = metrics.row_at_scroll_y(120.0);
        assert_eq!(vr, 2);
        assert_eq!(top, 44.0);
    }
}

/// Hücre içi mini grafik (Sparkline: Çizgi / Sütun / Kazanç-Kayıp) çizer — sıfır ek bellek/GPU maliyeti!
fn paint_cell_sparkline(
    painter: &egui::Painter,
    rect: Rect,
    sheet: &anvilgrid_core::Sheet,
    sp: &anvilgrid_core::SparklineSpec,
) {
    if sheet.row_count == 0 || sheet.col_count() == 0 {
        return;
    }
    let mut vals: Vec<f64> = Vec::new();
    let r_end = sp.src_r1.min(sheet.row_count.saturating_sub(1));
    let c_end = sp.src_c1.min(sheet.col_count().saturating_sub(1));
    if sp.src_r0 <= r_end && sp.src_c0 <= c_end {
        'sp_scan: for r in sp.src_r0..=r_end {
            for c in sp.src_c0..=c_end {
                if let Some(v) = sheet.columns[c].get_numeric(r) {
                    if v.is_finite() {
                        vals.push(v);
                        if vals.len() >= 256 {
                            break 'sp_scan;
                        }
                    }
                }
            }
        }
    }
    if vals.len() < 2 {
        return;
    }
    let inner = rect.shrink2(Vec2::new(4.0, 3.0));
    if inner.width() < 8.0 || inner.height() < 6.0 {
        return;
    }
    let min_v = vals.iter().copied().fold(f64::INFINITY, f64::min);
    let max_v = vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = (max_v - min_v).max(1e-9);
    let col = Color32::from_rgb(sp.color.r, sp.color.g, sp.color.b);

    match sp.kind {
        anvilgrid_core::SparklineKind::Line => {
            let n = vals.len();
            let mut pts = Vec::with_capacity(n);
            for (i, &v) in vals.iter().enumerate() {
                let x = inner.min.x + inner.width() * (i as f32 / (n - 1) as f32);
                let norm = ((v - min_v) / span) as f32;
                let y = inner.max.y - inner.height() * norm;
                pts.push(Pos2::new(x, y));
            }
            painter.add(egui::Shape::line(pts.clone(), Stroke::new(1.5_f32, col)));
            if let Some(&last) = pts.last() {
                painter.circle_filled(last, 2.2, col);
            }
        }
        anvilgrid_core::SparklineKind::Column => {
            let n = vals.len();
            let bw = (inner.width() / n as f32 - 1.5).max(2.0);
            let step = inner.width() / n as f32;
            for (i, &v) in vals.iter().enumerate() {
                let norm = ((v - min_v) / span).clamp(0.1, 1.0) as f32;
                let bh = (inner.height() * norm).max(2.0);
                let x = inner.min.x + i as f32 * step + 0.5;
                let bar = Rect::from_min_size(Pos2::new(x, inner.max.y - bh), Vec2::new(bw, bh));
                painter.rect_filled(bar, 1.0, col);
            }
        }
        anvilgrid_core::SparklineKind::WinLoss => {
            let n = vals.len();
            let bw = (inner.width() / n as f32 - 1.5).max(2.0);
            let step = inner.width() / n as f32;
            let mid_y = inner.center().y;
            let half_h = (inner.height() * 0.45).max(2.0);
            for (i, &v) in vals.iter().enumerate() {
                let x = inner.min.x + i as f32 * step + 0.5;
                let (bar, c) = if v >= 0.0 {
                    (
                        Rect::from_min_size(Pos2::new(x, mid_y - half_h), Vec2::new(bw, half_h)),
                        Color32::from_rgb(22, 163, 74),
                    )
                } else {
                    (
                        Rect::from_min_size(Pos2::new(x, mid_y), Vec2::new(bw, half_h)),
                        Color32::from_rgb(220, 38, 38),
                    )
                };
                painter.rect_filled(bar, 1.0, c);
            }
        }
    }
}
