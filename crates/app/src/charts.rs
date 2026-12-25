//! Yerleşik Canlı Etkileşimli Vektör Grafik Motoru (`Sütun`, `Çizgi`, `Pasta`).
//!
//! Aktif sayfadaki görünür (filtreye saygılı) satırlardan canlı veri çeker, fareyle
//! sütun/nokta/dilim üzerine gelince anında kategori ve değer baloncuğu gösterir.

use std::collections::BTreeMap;

use egui::{Align2, Color32, CornerRadius, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};
use anvilgrid_core::{ChartKind, ChartSpec};

use crate::state::AppState;
use crate::theme::{bold_font, regular_font, ExcelPalette};

const SERIES_COLORS: &[Color32] = &[
    Color32::from_rgb(68, 114, 196),  // Office Mavi
    Color32::from_rgb(33, 150, 83),   // Excel Yeşil
    Color32::from_rgb(237, 125, 49),  // Turuncu
    Color32::from_rgb(165, 105, 189), // Mor
    Color32::from_rgb(235, 87, 87),   // Kırmızı
    Color32::from_rgb(47, 179, 179),  // Turkuaz
    Color32::from_rgb(242, 189, 58),  // Altın Sarısı
    Color32::from_rgb(112, 130, 152), // Gri-Mavi
];

/// Aktif sayfanın canlı grafik penceresini çizer (birden fazla grafik arasında geçiş + tür değiştirme).
pub fn draw_charts_panel(ctx: &egui::Context, state: &mut AppState) {
    let s_idx = state.wb.active_sheet;
    let chart_count = state.wb.sheets[s_idx].charts.len();
    if !state.charts_window_open || chart_count == 0 {
        return;
    }
    if state.active_chart_idx >= chart_count {
        state.active_chart_idx = chart_count - 1;
    }

    let pal = state.palette();
    let mut open = true;
    let mut delete_active = false;

    egui::Window::new("Canlı Grafikler — AnvilGrid")
        .open(&mut open)
        .default_size([560.0, 380.0])
        .min_width(420.0)
        .min_height(300.0)
        .resizable(true)
        .collapsible(true)
        .show(ctx, |ui| {
            // Üst araç çubuğu: Grafik seçici + Tür değiştir + Sil
            ui.horizontal(|ui| {
                if chart_count > 1 {
                    for i in 0..chart_count {
                        let title = state.wb.sheets[s_idx].charts[i].title.clone();
                        let sel = state.active_chart_idx == i;
                        if ui.selectable_label(sel, title).clicked() {
                            state.active_chart_idx = i;
                        }
                    }
                    ui.separator();
                }

                let cur_kind = state.wb.sheets[s_idx].charts[state.active_chart_idx].kind;
                for (k, lbl) in [
                    (ChartKind::Bar, "Sütun"),
                    (ChartKind::Line, "Çizgi"),
                    (ChartKind::Pie, "Pasta"),
                ] {
                    if ui.selectable_label(cur_kind == k, lbl).clicked() {
                        state.wb.sheets[s_idx].charts[state.active_chart_idx].kind = k;
                        state.wb.dirty = true;
                    }
                }

                // Madde 8: Birden fazla veri sütunu varsa (özellikle Pivot Grafikler) seri sütun seçicisi!
                let sheet_cols = state.wb.sheets[s_idx].col_count();
                if sheet_cols > 2 {
                    ui.separator();
                    let cur_vc = state.wb.sheets[s_idx].charts[state.active_chart_idx]
                        .value_col
                        .min(sheet_cols - 1);
                    let mut cur_lbl = String::new();
                    state.wb.sheets[s_idx].format_cell_into(
                        0,
                        cur_vc,
                        &state.wb.string_pool,
                        &state.wb.style_table,
                        &mut cur_lbl,
                    );
                    if cur_lbl.trim().is_empty() {
                        cur_lbl = format!("Sütun {}", anvilgrid_core::col_index_to_letters(cur_vc));
                    }
                    egui::ComboBox::from_id_salt("chart_panel_series_select")
                        .selected_text(format!("Seri: {}", cur_lbl.trim()))
                        .width(120.0)
                        .show_ui(ui, |ui| {
                            let mut hbuf = String::new();
                            for c in 1..sheet_cols {
                                state.wb.sheets[s_idx].format_cell_into(
                                    0,
                                    c,
                                    &state.wb.string_pool,
                                    &state.wb.style_table,
                                    &mut hbuf,
                                );
                                let lbl = if hbuf.trim().is_empty() {
                                    format!("Sütun {}", anvilgrid_core::col_index_to_letters(c))
                                } else {
                                    hbuf.trim().to_string()
                                };
                                if ui.selectable_label(cur_vc == c, lbl).clicked() {
                                    state.wb.sheets[s_idx].charts[state.active_chart_idx].value_col = c;
                                    state.wb.dirty = true;
                                }
                            }
                        });
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Grafiği Sil").clicked() {
                        delete_active = true;
                    }
                });
            });

            ui.separator();

            let spec = state.wb.sheets[s_idx].charts[state.active_chart_idx].clone();
            let points = extract_chart_series_cached(state, s_idx, state.active_chart_idx, &spec);

            if points.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.label("Grafik için seçili sütunda sayısal veri bulunamadı.");
                });
                return;
            }

            let avail = ui.available_size();
            let (rect, resp) = ui.allocate_exact_size(avail.max(Vec2::new(360.0, 220.0)), Sense::hover());
            let hover_pos = resp.hover_pos();
            draw_chart_canvas(ui, &pal, rect, &spec, &points, hover_pos);
        });

    if delete_active {
        let idx = state.active_chart_idx;
        state.remove_floating_chart(s_idx, idx);
        state.chart_series_cache.retain(|&(si, _), _| si != s_idx);
        if state.wb.sheets[s_idx].charts.is_empty() {
            state.charts_window_open = false;
            state.active_chart_idx = 0;
        } else {
            state.active_chart_idx = idx.min(state.wb.sheets[s_idx].charts.len() - 1);
        }
    } else if !open {
        state.charts_window_open = false;
    }
}

/// Önbellekli grafik serisi çıkarıcı (`(sheet_idx, chart_idx)` → `(data_revision, filter_revision, ...)`).
pub(crate) fn extract_chart_series_cached(
    state: &mut AppState,
    s_idx: usize,
    chart_idx: usize,
    spec: &ChartSpec,
) -> Vec<(String, f64)> {
    let sh = &state.wb.sheets[s_idx];
    let rev_key = (
        sh.data_revision,
        sh.filter_revision,
        spec.label_col,
        spec.value_col,
        spec.r0,
        spec.r1,
    );
    if let Some((cached_rev, cached_pts)) = state.chart_series_cache.get(&(s_idx, chart_idx)) {
        if *cached_rev == rev_key {
            return cached_pts.clone();
        }
    }
    let pts = extract_chart_series(state, s_idx, spec);
    state
        .chart_series_cache
        .insert((s_idx, chart_idx), (rev_key, pts.clone()));
    pts
}

/// Aktif sayfanın görünür (filtreli) satırlarından kategori-değer çiftlerini çıkarır.
/// Tekrar eden kategori adları otomatik olarak toplanır (ör. Supply Chain'de Ürün Kategorisi → Toplam Maliyet!).
pub(crate) fn extract_chart_series(state: &AppState, s_idx: usize, spec: &ChartSpec) -> Vec<(String, f64)> {
    let sheet = &state.wb.sheets[s_idx];
    if spec.value_col >= sheet.col_count() {
        return Vec::new();
    }
    let mut grouped: BTreeMap<String, f64> = BTreeMap::new();
    let mut ordered_raw: Vec<(String, f64)> = Vec::new();
    let mut lbl_buf = String::with_capacity(48);

    let vis_total = sheet.filter.visible_row_count(sheet.row_count);
    let mut row_hits = 0usize;
    for vr in 0..vis_total {
        let Some(pr) = sheet.filter.physical_row(vr) else {
            continue;
        };
        if pr < spec.r0 || pr > spec.r1 {
            continue;
        }
        let Some(val) = sheet.columns[spec.value_col].get_numeric(pr) else {
            continue;
        };
        if !val.is_finite() {
            continue;
        }
        if spec.label_col < sheet.col_count() {
            sheet.format_cell_into(pr, spec.label_col, &state.wb.string_pool, &state.wb.style_table, &mut lbl_buf);
        } else {
            lbl_buf.clear();
        }
        let lbl = if lbl_buf.trim().is_empty() {
            format!("Satır {}", pr + 1)
        } else {
            lbl_buf.trim().to_string()
        };
        let entry = grouped.entry(lbl.clone()).or_insert(0.0);
        let next_sum = *entry + val;
        if next_sum.is_finite() {
            *entry = next_sum;
        }
        if ordered_raw.len() < 32 {
            ordered_raw.push((lbl, val));
        }
        row_hits += 1;
        if row_hits >= 50_000 {
            break;
        }
    }

    // Kategoriler tekrar ediyorsa gruplanmış toplamları göster, aksi halde orijinal satır sırasını koru
    let mut data: Vec<(String, f64)> = if grouped.len() < row_hits && grouped.len() <= 24 {
        let mut v: Vec<(String, f64)> = grouped.into_iter().collect();
        v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        v
    } else if ordered_raw.len() <= 24 {
        ordered_raw
    } else {
        let mut v: Vec<(String, f64)> = grouped.into_iter().collect();
        v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        v.truncate(20);
        v
    };
    data.truncate(24);
    data
}

pub(crate) fn draw_chart_canvas(
    ui: &mut Ui,
    pal: &ExcelPalette,
    rect: Rect,
    spec: &ChartSpec,
    points: &[(String, f64)],
    hover_pos: Option<Pos2>,
) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(6), pal.grid_bg);
    painter.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, pal.ribbon_border),
        egui::StrokeKind::Inside,
    );

    // Başlık
    painter.text(
        Pos2::new(rect.center().x, rect.min.y + 14.0),
        Align2::CENTER_CENTER,
        &spec.title,
        bold_font(13.0),
        pal.text_primary,
    );

    let plot = Rect::from_min_max(
        Pos2::new(rect.min.x + 56.0, rect.min.y + 32.0),
        Pos2::new(rect.max.x - 16.0, rect.max.y - 38.0),
    );
    if plot.width() < 40.0 || plot.height() < 40.0 {
        return;
    }

    let mut tooltip: Option<(Pos2, String)> = None;

    match spec.kind {
        ChartKind::Bar | ChartKind::Line => {
            let mut max_v = points
                .iter()
                .map(|(_, v)| *v)
                .filter(|v| v.is_finite())
                .fold(0.0_f64, f64::max);
            let min_v = points
                .iter()
                .map(|(_, v)| *v)
                .filter(|v| v.is_finite())
                .fold(0.0_f64, f64::min)
                .min(0.0);
            if min_v == 0.0 && max_v == 0.0 {
                max_v = 1.0;
            }
            // Çok büyük aralıklarda ([1e308, -1e308]) `max_v - min_v` taşmasını engelle
            let half_span = max_v * 0.5 - min_v * 0.5;
            let norm_frac = |v: f64| -> f32 {
                if !v.is_finite() || !half_span.is_finite() || half_span <= 0.0 {
                    0.0
                } else {
                    (((v * 0.5 - min_v * 0.5) / half_span) as f32).clamp(0.0, 1.0)
                }
            };

            // Yatay kılavuz çizgileri ve Y ekseni değerleri
            for step in 0..=4 {
                let frac = step as f32 / 4.0;
                let y = (plot.max.y - frac * plot.height()).round();
                let val = min_v + (half_span * (frac as f64)) * 2.0;
                painter.line_segment(
                    [Pos2::new(plot.min.x, y), Pos2::new(plot.max.x, y)],
                    Stroke::new(1.0_f32, pal.grid_line),
                );
                painter.text(
                    Pos2::new(plot.min.x - 6.0, y),
                    Align2::RIGHT_CENTER,
                    compact_num(val),
                    regular_font(10.0),
                    pal.text_muted,
                );
            }

            let n = points.len().max(1);
            let slot_w = plot.width() / n as f32;

            if spec.kind == ChartKind::Bar {
                let bar_w = (slot_w * 0.66).clamp(6.0, 48.0);
                let zero_y = plot.max.y - norm_frac(0.0) * plot.height();
                for (i, (lbl, v)) in points.iter().enumerate() {
                    let cx = plot.min.x + (i as f32 + 0.5) * slot_w;
                    let vy = plot.max.y - norm_frac(*v) * plot.height();
                    let bar_rect = Rect::from_min_max(
                        Pos2::new(cx - bar_w * 0.5, vy.min(zero_y)),
                        Pos2::new(cx + bar_w * 0.5, vy.max(zero_y)),
                    );
                    let col = SERIES_COLORS[i % SERIES_COLORS.len()];
                    let hovered = hover_pos.map(|p| bar_rect.expand(4.0).contains(p)).unwrap_or(false);
                    painter.rect_filled(
                        bar_rect,
                        CornerRadius::same(3),
                        if hovered { col.gamma_multiply(1.18) } else { col },
                    );
                    if hovered {
                        painter.rect_stroke(
                            bar_rect,
                            CornerRadius::same(3),
                            Stroke::new(1.5_f32, pal.text_primary),
                            egui::StrokeKind::Inside,
                        );
                        tooltip = Some((
                            Pos2::new(cx, bar_rect.min.y - 6.0),
                            format!("{}: {}", lbl, format_pretty_val(*v)),
                        ));
                    }
                    // X ekseni etiketi
                    if n <= 12 || i % ((n + 9) / 10) == 0 {
                        let short = truncate_str(lbl, 11);
                        painter.text(
                            Pos2::new(cx, plot.max.y + 12.0),
                            Align2::CENTER_CENTER,
                            short,
                            regular_font(9.5),
                            pal.text_muted,
                        );
                    }
                }
            } else {
                // Çizgi Grafiği
                let mut poly: Vec<Pos2> = Vec::with_capacity(n);
                for (i, (_, v)) in points.iter().enumerate() {
                    let cx = plot.min.x + (i as f32 + 0.5) * slot_w;
                    let vy = plot.max.y - norm_frac(*v) * plot.height();
                    poly.push(Pos2::new(cx, vy));
                }
                let line_col = SERIES_COLORS[0];
                for w in poly.windows(2) {
                    painter.line_segment([w[0], w[1]], Stroke::new(2.2_f32, line_col));
                }
                for (i, (pt, (lbl, v))) in poly.iter().zip(points.iter()).enumerate() {
                    let hovered = hover_pos.map(|p| p.distance(*pt) <= 10.0).unwrap_or(false);
                    painter.circle_filled(
                        *pt,
                        if hovered { 5.5 } else { 3.5 },
                        if hovered { pal.excel_green_bright } else { line_col },
                    );
                    if hovered {
                        tooltip = Some((
                            Pos2::new(pt.x, pt.y - 10.0),
                            format!("{}: {}", lbl, format_pretty_val(*v)),
                        ));
                    }
                    if n <= 12 || i % ((n + 9) / 10) == 0 {
                        painter.text(
                            Pos2::new(pt.x, plot.max.y + 12.0),
                            Align2::CENTER_CENTER,
                            truncate_str(lbl, 11),
                            regular_font(9.5),
                            pal.text_muted,
                        );
                    }
                }
            }
        }
        ChartKind::Pie => {
            let total: f64 = points.iter().map(|(_, v)| v.max(0.0)).sum();
            if total <= 0.0 {
                return;
            }
            let radius = (plot.height().min(plot.width() * 0.52) * 0.46).max(36.0);
            let center = Pos2::new(plot.min.x + radius + 24.0, plot.center().y);
            let mut angle = -std::f32::consts::FRAC_PI_2;

            let legend_x = center.x + radius + 28.0;
            let mut legend_y = plot.min.y + 6.0;

            for (i, (lbl, v)) in points.iter().enumerate() {
                let val = v.max(0.0);
                let frac = (val / total) as f32;
                let sweep = frac * std::f32::consts::TAU;
                let col = SERIES_COLORS[i % SERIES_COLORS.len()];

                // Dilimi her zaman dışbükey alt-dilimlere (<= 90°) bölerek çiz (> %50 dilimlerde içbükey bozulma olmaz!)
                let max_chunk = std::f32::consts::FRAC_PI_2;
                let chunks = ((sweep / max_chunk).ceil() as usize).max(1);
                let chunk_sweep = sweep / chunks as f32;
                for ci in 0..chunks {
                    let a0 = angle + chunk_sweep * ci as f32;
                    let steps = ((chunk_sweep * 18.0).ceil() as usize).clamp(3, 24);
                    let mut verts = Vec::with_capacity(steps + 2);
                    verts.push(center);
                    for s in 0..=steps {
                        let a = a0 + chunk_sweep * (s as f32 / steps as f32);
                        verts.push(Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin()));
                    }
                    painter.add(Shape::convex_polygon(verts, col, Stroke::NONE));
                }
                if sweep < std::f32::consts::TAU - 0.01 {
                    let p0 = Pos2::new(center.x + radius * angle.cos(), center.y + radius * angle.sin());
                    painter.line_segment([center, p0], Stroke::new(1.0_f32, pal.grid_bg));
                }

                // Fare bu dilimin üstünde mi?
                if let Some(hp) = hover_pos {
                    let d = hp - center;
                    if d.length() <= radius {
                        let mut a = d.y.atan2(d.x);
                        while a < angle {
                            a += std::f32::consts::TAU;
                        }
                        if a >= angle && a <= angle + sweep {
                            tooltip = Some((
                                hp,
                                format!("{} — {} ({:.1}%)", lbl, format_pretty_val(*v), frac * 100.0),
                            ));
                        }
                    }
                }

                // Sağ tarafta açıklama (legend)
                if legend_y + 16.0 <= plot.max.y + 20.0 {
                    let sw = Rect::from_min_size(Pos2::new(legend_x, legend_y), Vec2::splat(10.0));
                    painter.rect_filled(sw, CornerRadius::same(2), col);
                    painter.text(
                        Pos2::new(legend_x + 15.0, legend_y + 5.0),
                        Align2::LEFT_CENTER,
                        format!("{} ({:.1}%)", truncate_str(lbl, 16), frac * 100.0),
                        regular_font(10.5),
                        pal.text_primary,
                    );
                    legend_y += 16.0;
                }

                angle += sweep;
            }
        }
    }

    if let Some((pos, msg)) = tooltip {
        let g = painter.layout_no_wrap(msg, bold_font(11.0), Color32::WHITE);
        let box_sz = g.size() + Vec2::new(12.0, 8.0);
        let min_bx = rect.min.x + 4.0;
        let max_bx = (rect.max.x - box_sz.x - 4.0).max(min_bx);
        let bx = (pos.x - box_sz.x * 0.5).clamp(min_bx, max_bx);
        let by = (pos.y - box_sz.y - 4.0).max(rect.min.y + 4.0);
        let brect = Rect::from_min_size(Pos2::new(bx, by), box_sz);
        painter.rect_filled(brect, CornerRadius::same(4), Color32::from_rgb(28, 32, 36));
        painter.rect_stroke(
            brect,
            CornerRadius::same(4),
            Stroke::new(1.0_f32, pal.excel_green_bright),
            egui::StrokeKind::Inside,
        );
        painter.galley(Pos2::new(bx + 6.0, by + 4.0), g, Color32::WHITE);
    }
}

fn compact_num(v: f64) -> String {
    let a = v.abs();
    if a >= 1_000_000.0 {
        format!("{:.1}M", v / 1_000_000.0)
    } else if a >= 1_000.0 {
        format!("{:.1}K", v / 1_000.0)
    } else if v.fract().abs() < 1e-6 {
        format!("{:.0}", v)
    } else {
        format!("{:.1}", v)
    }
}

fn format_pretty_val(v: f64) -> String {
    if v.fract().abs() < 1e-6 {
        format!("{:.0}", v)
    } else {
        format!("{:.2}", v)
    }
}

fn truncate_str(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let t: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{}…", t)
    }
}
