//! Alt sayfa sekmeleri (`Sayfa1`, `+`) ve MS Excel durum çubuğu (Koyu/Açık tema uyumlu).

use egui::{CornerRadius, Frame, Margin, RichText, Stroke};

use crate::state::AppState;
use crate::theme::{bold_font, regular_font};

pub fn draw_bottom_bars(ctx: &egui::Context, state: &mut AppState) {
    let pal = state.palette();

    if state.stats_dirty {
        let (r0, r1, c0, c1) = state.selection.normalized();
        let s_idx = state.wb.active_sheet;
        state.cached_stats = state.wb.selection_stats(s_idx, r0, r1, c0, c1);
        state.stats_dirty = false;
    }

    // 1. En Altta: MS Excel Durum Çubuğu (egui'de ilk bottom panel en alta yerleşir)
    egui::TopBottomPanel::bottom("excel_status_bar")
        .exact_height(24.0)
        .frame(
            Frame::new()
                .fill(pal.status_bg)
                .inner_margin(Margin::symmetric(10, 2))
                .stroke(Stroke::new(1.0_f32, pal.ribbon_border)),
        )
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                let sheet = state.wb.active_sheet();
                if let Some(ref busy) = state.busy_label {
                    ui.spinner();
                    ui.label(
                        RichText::new(busy)
                            .font(bold_font(11.0))
                            .color(pal.excel_green_bright),
                    );
                } else if sheet.filter.has_active_rules() {
                    let total = sheet.row_count.saturating_sub(sheet.filter.header_row + 1);
                    let found = sheet
                        .filter
                        .visible_rows
                        .len()
                        .saturating_sub(sheet.filter.header_row + 1);
                    let sel_rows = state.selected_visual_rows().len();
                    let sel_hint = if sel_rows > 1 {
                        format!(
                            "  |  Seçili: {} satır (Sil: Sağ Tık veya Ctrl+-)",
                            format_tr_int(sel_rows)
                        )
                    } else {
                        String::new()
                    };
                    ui.label(
                        RichText::new(format!(
                            "Filtre: {} kayıttan {} tanesi bulundu{}  |  {}",
                            format_tr_int(total),
                            format_tr_int(found),
                            sel_hint,
                            state.status_message
                        ))
                        .font(regular_font(11.0))
                        .color(pal.excel_green_bright),
                    );
                } else {
                    ui.label(
                        RichText::new(format!(
                            "{}  |  Toplam {} satır x {} sütun",
                            state.status_message,
                            format_tr_int(sheet.row_count),
                            sheet.col_count()
                        ))
                        .font(regular_font(11.0))
                        .color(pal.text_muted),
                    );
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("v{}", crate::updater::CURRENT_VERSION))
                            .font(regular_font(11.0))
                            .color(pal.text_muted),
                    );
                    ui.separator();
                    ui.label(
                        RichText::new(format!("{:.0}%", state.zoom * 100.0))
                            .font(regular_font(11.0))
                            .color(pal.text_muted),
                    );
                    ui.separator();

                    let est_heap_mb = state.wb.estimated_heap_bytes() as f64 / (1024.0 * 1024.0);
                    ui.label(
                        RichText::new(format!(
                            "RAM: {:.0} MB (Veri: {:.1} MB)",
                            state.last_ram_mb, est_heap_mb
                        ))
                        .font(bold_font(11.0))
                        .color(pal.excel_green_bright),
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
                                .font(regular_font(11.0))
                                .color(pal.text_primary),
                            );
                        } else {
                            ui.label(
                                RichText::new(format!("Sayı: {}", state.cached_stats.count))
                                    .font(regular_font(11.0))
                                    .color(pal.text_primary),
                            );
                        }
                    }
                });
            });
        });

    // 2. Durum Çubuğunun Üstünde (Doğrudan Tablonun Altında): Sayfa Sekmeleri
    egui::TopBottomPanel::bottom("excel_sheet_tabs")
        .exact_height(26.0)
        .frame(
            Frame::new()
                .fill(pal.tab_bar_bg)
                .inner_margin(Margin::symmetric(8, 2))
                .stroke(Stroke::new(1.0_f32, pal.ribbon_border)),
        )
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                let mut switch_to: Option<usize> = None;
                let mut rename_req: Option<(usize, String)> = None;

                for (idx, sheet) in state.wb.sheets.iter().enumerate() {
                    let active = idx == state.wb.active_sheet;
                    let fill = if active {
                        pal.tab_active_bg
                    } else {
                        pal.tab_inactive_bg
                    };
                    let text_col = if active {
                        pal.excel_green_bright
                    } else {
                        pal.text_muted
                    };
                    let font = if active {
                        bold_font(12.0)
                    } else {
                        regular_font(12.0)
                    };
                    let resp = ui.add(
                        egui::Button::new(RichText::new(&sheet.name).font(font).color(text_col))
                            .fill(fill)
                            .stroke(if active {
                                Stroke::new(1.5_f32, pal.excel_green_bright)
                            } else {
                                Stroke::new(1.0_f32, pal.ribbon_border)
                            })
                            .corner_radius(CornerRadius::same(3)),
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
                        egui::Button::new(RichText::new("+").font(bold_font(14.0)).color(pal.text_primary))
                            .fill(egui::Color32::TRANSPARENT)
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
