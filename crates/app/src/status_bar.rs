//! Alt sayfa sekmeleri (`Sayfa1`, `+`) ve MS Excel durum çubuğu
//! (filtre sayacı, seçim özeti `Ortalama`/`Sayı`/`Toplam`, canlı RAM göstergesi ve yakınlaştırma).

use egui::{Color32, CornerRadius, Frame, Margin, RichText, Stroke};

use crate::state::AppState;
use crate::theme::{EXCEL_GREEN, EXCEL_GREEN_DARK, EXCEL_RIBBON_BORDER, EXCEL_STATUS_BG};

pub fn draw_bottom_bars(ctx: &egui::Context, state: &mut AppState) {
    // Recompute selection stats lazily when selection/data changed
    if state.stats_dirty {
        let (r0, r1, c0, c1) = state.selection.normalized();
        let s_idx = state.wb.active_sheet;
        state.cached_stats = state.wb.selection_stats(s_idx, r0, r1, c0, c1);
        state.stats_dirty = false;
    }

    // 1. Sheet Tabs Bar
    egui::TopBottomPanel::bottom("excel_sheet_tabs")
        .exact_height(28.0)
        .frame(
            Frame::new()
                .fill(Color32::from_rgb(235, 235, 235))
                .inner_margin(Margin::symmetric(8, 2))
                .stroke(Stroke::new(1.0_f32, EXCEL_RIBBON_BORDER)),
        )
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                let mut switch_to: Option<usize> = None;
                let mut rename_req: Option<(usize, String)> = None;

                for (idx, sheet) in state.wb.sheets.iter().enumerate() {
                    let active = idx == state.wb.active_sheet;
                    let fill = if active {
                        Color32::WHITE
                    } else {
                        Color32::from_rgb(225, 225, 225)
                    };
                    let text_col = if active {
                        EXCEL_GREEN_DARK
                    } else {
                        Color32::from_rgb(70, 70, 70)
                    };
                    let resp = ui.add(
                        egui::Button::new(
                            RichText::new(&sheet.name)
                                .color(text_col)
                                .strong()
                                .size(12.0),
                        )
                        .fill(fill)
                        .stroke(if active {
                            Stroke::new(1.5_f32, EXCEL_GREEN)
                        } else {
                            Stroke::new(1.0_f32, EXCEL_RIBBON_BORDER)
                        })
                        .corner_radius(CornerRadius::same(2)),
                    );
                    if resp.clicked() && !active {
                        switch_to = Some(idx);
                    }
                    if resp.double_clicked() {
                        rename_req = Some((idx, sheet.name.clone()));
                    }
                }

                if let Some(idx) = switch_to {
                    state.commit_edit();
                    state.wb.active_sheet = idx;
                    state.scroll_x = 0.0;
                    state.scroll_y = 0.0;
                    state.selection = Default::default();
                    state.filter_popup = None;
                    state.sync_formula_bar_from_selection();
                }
                if let Some(req) = rename_req {
                    state.rename_sheet_modal = Some(req);
                }

                if ui
                    .add(
                        egui::Button::new(RichText::new("＋").strong().size(13.0))
                            .fill(Color32::TRANSPARENT)
                            .stroke(Stroke::NONE),
                    )
                    .on_hover_text("Yeni sayfa ekle")
                    .clicked()
                {
                    state.wb.add_sheet(None);
                    state.scroll_x = 0.0;
                    state.scroll_y = 0.0;
                    state.selection = Default::default();
                    state.sync_formula_bar_from_selection();
                }
            });
        });

    // 2. Excel Status Bar (Ready/Filter Count + Average/Count/Sum + RAM + Zoom)
    egui::TopBottomPanel::bottom("excel_status_bar")
        .exact_height(24.0)
        .frame(
            Frame::new()
                .fill(EXCEL_STATUS_BG)
                .inner_margin(Margin::symmetric(10, 2))
                .stroke(Stroke::new(1.0_f32, EXCEL_RIBBON_BORDER)),
        )
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                // Left: Status / Filter count
                let sheet = state.wb.active_sheet();
                if let Some(ref busy) = state.busy_label {
                    ui.spinner();
                    ui.label(RichText::new(busy).color(EXCEL_GREEN_DARK).strong().size(11.5));
                } else if sheet.filter.has_active_rules() {
                    let total = sheet.row_count.saturating_sub(sheet.filter.header_row + 1);
                    let found = sheet
                        .filter
                        .visible_rows
                        .len()
                        .saturating_sub(sheet.filter.header_row + 1);
                    ui.label(
                        RichText::new(format!(
                            "🔽 {} kayıttan {} tanesi bulundu  |  {}",
                            format_tr_int(total),
                            format_tr_int(found),
                            state.status_message
                        ))
                        .color(EXCEL_GREEN_DARK)
                        .size(11.5),
                    );
                } else {
                    ui.label(
                        RichText::new(format!(
                            "{}  |  Toplam {} satır × {} sütun",
                            state.status_message,
                            format_tr_int(sheet.row_count),
                            sheet.col_count()
                        ))
                        .color(Color32::from_gray(75))
                        .size(11.5),
                    );
                }

                // Right: Excel-style live selection summary + RAM + Zoom
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{:.0}%", state.zoom * 100.0))
                            .size(11.5)
                            .color(Color32::from_gray(70)),
                    );
                    ui.separator();

                    let est_heap_mb = state.wb.estimated_heap_bytes() as f64 / (1024.0 * 1024.0);
                    ui.label(
                        RichText::new(format!(
                            "RAM: {:.0} MB (Veri: {:.1} MB)",
                            state.last_ram_mb, est_heap_mb
                        ))
                        .size(11.5)
                        .color(EXCEL_GREEN_DARK),
                    );

                    if state.cached_stats.count > 1 {
                        ui.separator();
                        if state.cached_stats.numeric_count > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "Ortalama: {:.2}   Sayı: {}   Toplam: {:.2}",
                                    state.cached_stats.average,
                                    state.cached_stats.count,
                                    state.cached_stats.sum
                                ))
                                .size(11.5)
                                .color(Color32::from_gray(45)),
                            );
                        } else {
                            ui.label(
                                RichText::new(format!("Sayı: {}", state.cached_stats.count))
                                    .size(11.5)
                                    .color(Color32::from_gray(45)),
                            );
                        }
                    }
                });
            });
        });
}

fn format_tr_int(n: usize) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(b as char);
    }
    out
}
