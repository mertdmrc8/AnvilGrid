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

    // 1. En Altta: MS Excel Durum Çubuğu (Ayarlar → Gelişmiş'ten gizlenebilir)
    if state.settings.show_status_bar {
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
                let total_w = ui.available_width();
                let has_stats = state.cached_stats.count > 1;
                // Sağ blok için güvenli genişlik ayır → sol durum metni dar pencerede `…` ile kesilir, ASLA çakışmaz!
                let right_reserve = if has_stats { 480.0_f32 } else { 300.0_f32 }.min(total_w * 0.62);
                let left_max_w = (total_w - right_reserve - 8.0).max(120.0);

                let left_resp = ui.allocate_ui_with_layout(
                    egui::vec2(left_max_w, 20.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_max_width(left_max_w);
                        let sheet = state.wb.active_sheet();
                        if let Some(ref busy) = state.busy_label {
                            ui.spinner();
                            ui.add(
                                egui::Label::new(
                                    RichText::new(busy)
                                        .font(bold_font(11.0))
                                        .color(pal.excel_green_bright),
                                )
                                .truncate(),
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
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "Filtre: {} kayıttan {} tanesi bulundu{}  |  {}",
                                        format_tr_int(total),
                                        format_tr_int(found),
                                        sel_hint,
                                        state.status_message
                                    ))
                                    .font(regular_font(11.0))
                                    .color(pal.excel_green_bright),
                                )
                                .truncate(),
                            );
                        } else {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "{}  |  Toplam {} satır x {} sütun",
                                        state.status_message,
                                        format_tr_int(sheet.row_count),
                                        sheet.col_count()
                                    ))
                                    .font(regular_font(11.0))
                                    .color(pal.text_muted),
                                )
                                .truncate(),
                            );
                        }
                    },
                );
                let left_end_x = left_resp.response.rect.max.x;
                let mut right_min_x = ui.max_rect().max.x;

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let r_ver = ui.label(
                        RichText::new(format!("v{}", crate::updater::CURRENT_VERSION))
                            .font(regular_font(11.0))
                            .color(pal.text_muted),
                    );
                    right_min_x = right_min_x.min(r_ver.rect.min.x);
                    ui.separator();

                    // Etkileşimli Yakınlaştırma Kontrolü (`-` | `100%` | `+`)
                    let zoom_plus = ui.add(
                        egui::Button::new(RichText::new("+").font(bold_font(11.5)).color(pal.text_primary))
                            .fill(egui::Color32::TRANSPARENT)
                            .stroke(Stroke::NONE)
                            .min_size(egui::vec2(18.0, 18.0)),
                    );
                    right_min_x = right_min_x.min(zoom_plus.rect.min.x);
                    if zoom_plus.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if zoom_plus.on_hover_text("Yakınlaştır (+10%)").clicked() {
                        state.zoom = (state.zoom + 0.1).clamp(0.5, 2.5);
                    }

                    let zoom_pct = ui.add(
                        egui::Button::new(
                            RichText::new(format!("{:.0}%", state.zoom * 100.0))
                                .font(bold_font(11.0))
                                .color(pal.text_primary),
                        )
                        .fill(egui::Color32::TRANSPARENT)
                        .stroke(Stroke::NONE)
                        .min_size(egui::vec2(38.0, 18.0)),
                    );
                    right_min_x = right_min_x.min(zoom_pct.rect.min.x);
                    if zoom_pct.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if zoom_pct.on_hover_text("Yakınlaştırmayı %100'e sıfırla").clicked() {
                        state.zoom = 1.0;
                    }

                    // Etkileşimli Yakınlaştırma Kaydırıcısı (geniş ekranda MS Excel 365 deneyimi)
                    if right_min_x - left_end_x >= 180.0 {
                        let sl = ui.add_sized(
                            egui::vec2(68.0, 16.0),
                            egui::Slider::new(&mut state.zoom, 0.5..=2.5)
                                .show_value(false)
                                .step_by(0.05),
                        );
                        right_min_x = right_min_x.min(sl.rect.min.x);
                        if sl.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                    }

                    let zoom_minus = ui.add(
                        egui::Button::new(RichText::new("−").font(bold_font(11.5)).color(pal.text_primary))
                            .fill(egui::Color32::TRANSPARENT)
                            .stroke(Stroke::NONE)
                            .min_size(egui::vec2(18.0, 18.0)),
                    );
                    right_min_x = right_min_x.min(zoom_minus.rect.min.x);
                    if zoom_minus.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if zoom_minus.on_hover_text("Uzaklaştır (-10%)").clicked() {
                        state.zoom = (state.zoom - 0.1).clamp(0.5, 2.5);
                    }

                    if right_min_x - left_end_x >= 145.0 {
                        ui.separator();
                        let est_heap_mb = state.wb.estimated_heap_bytes() as f64 / (1024.0 * 1024.0);
                        let ram_txt = if right_min_x - left_end_x >= 185.0 {
                            format!("RAM: {:.0} MB (Veri: {:.1} MB)", state.last_ram_mb, est_heap_mb)
                        } else {
                            format!("RAM: {:.0} MB", state.last_ram_mb)
                        };
                        let r_ram = ui.label(
                            RichText::new(ram_txt)
                                .font(bold_font(11.0))
                                .color(pal.excel_green_bright),
                        );
                        right_min_x = right_min_x.min(r_ram.rect.min.x);
                    }

                    if state.cached_stats.count > 1 && right_min_x - left_end_x >= 140.0 {
                        ui.separator();
                        let stat_txt = if state.cached_stats.numeric_count > 0 {
                            if right_min_x - left_end_x >= 240.0 {
                                format!(
                                    "Ortalama: {:.2}   Sayı: {}   Toplam: {:.2}",
                                    state.cached_stats.average,
                                    state.cached_stats.count,
                                    state.cached_stats.sum
                                )
                            } else {
                                format!("Top: {:.2} ({})", state.cached_stats.sum, state.cached_stats.count)
                            }
                        } else {
                            format!("Sayı: {}", state.cached_stats.count)
                        };
                        let r_st = ui.label(
                            RichText::new(stat_txt)
                                .font(regular_font(11.0))
                                .color(pal.text_primary),
                        );
                        right_min_x = right_min_x.min(r_st.rect.min.x);
                    }
                });
                state.last_status_bar_bounds = (left_end_x, right_min_x);
            });
        });
    }

    // 2. Durum Çubuğunun Üstünde (Doğrudan Tablonun Altında): Sayfa Sekmeleri
    egui::TopBottomPanel::bottom("excel_sheet_tabs")
        .exact_height(28.0)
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
                let mut dup_req: Option<usize> = None;
                let mut move_req: Option<(usize, isize)> = None;
                let mut del_req: Option<usize> = None;
                let mut color_req: Option<(usize, Option<anvilgrid_core::ColorRgb>)> = None;
                let sheet_count = state.wb.sheets.len();

                let max_tabs_w = (ui.available_width() - 36.0).max(160.0);
                egui::ScrollArea::horizontal()
                    .id_salt("excel_sheet_tabs_scroll")
                    .max_width(max_tabs_w)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.horizontal_centered(|ui| {
                            for (idx, sheet) in state.wb.sheets.iter().enumerate() {
                    let active = idx == state.wb.active_sheet;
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
                    let galley = ui
                        .painter()
                        .layout_no_wrap(sheet.name.clone(), font, text_col);
                    let tab_w = (galley.size().x + 24.0).max(74.0);
                    let (rect, resp) =
                        ui.allocate_exact_size(egui::vec2(tab_w, 22.0), egui::Sense::click());
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let fill = if active {
                        pal.tab_active_bg
                    } else if resp.hovered() {
                        pal.btn_hover_bg
                    } else {
                        pal.tab_inactive_bg
                    };
                    let rnd = CornerRadius::same(5);
                    ui.painter().rect_filled(rect, rnd, fill);
                    ui.painter().rect_stroke(
                        rect,
                        rnd,
                        Stroke::new(
                            1.0_f32,
                            if active { pal.ribbon_border } else { egui::Color32::TRANSPARENT },
                        ),
                        egui::StrokeKind::Inside,
                    );
                    let tpos = egui::Pos2::new(
                        (rect.center().x - galley.size().x * 0.5).round(),
                        (rect.center().y - galley.size().y * 0.5).round(),
                    );
                    ui.painter().galley(tpos, galley, text_col);

                    let indicator = sheet
                        .tab_color
                        .map(|c| egui::Color32::from_rgb(c.r, c.g, c.b))
                        .or(if active { Some(pal.excel_green_bright) } else { None });
                    if let Some(ic) = indicator {
                        let bar = egui::Rect::from_min_max(
                            egui::Pos2::new(rect.min.x + 8.0, rect.max.y - 2.5),
                            egui::Pos2::new(rect.max.x - 8.0, rect.max.y - 0.5),
                        );
                        ui.painter().rect_filled(bar, CornerRadius::same(2), ic);
                    }
                    if resp.clicked() && !active {
                        switch_to = Some(idx);
                    }
                    if resp.double_clicked() {
                        rename_req = Some((idx, sheet.name.clone()));
                    }
                    resp.context_menu(|ui| {
                        if ui.button("Yeniden Adlandır").clicked() {
                            rename_req = Some((idx, sheet.name.clone()));
                            ui.close_menu();
                        }
                        if ui.button("Sayfayı Çoğalt (Kopyala)").clicked() {
                            dup_req = Some(idx);
                            ui.close_menu();
                        }
                        if idx > 0 && ui.button("Sola Taşı").clicked() {
                            move_req = Some((idx, -1));
                            ui.close_menu();
                        }
                        if idx + 1 < sheet_count && ui.button("Sağa Taşı").clicked() {
                            move_req = Some((idx, 1));
                            ui.close_menu();
                        }
                        ui.separator();
                        ui.menu_button("Sekme Rengi", |ui| {
                            for (lbl, col) in [
                                ("Yeşil", Some(anvilgrid_core::ColorRgb::new(33, 150, 83))),
                                ("Mavi", Some(anvilgrid_core::ColorRgb::new(68, 114, 196))),
                                ("Turuncu", Some(anvilgrid_core::ColorRgb::new(237, 125, 49))),
                                ("Kırmızı", Some(anvilgrid_core::ColorRgb::new(220, 62, 66))),
                                ("Mor", Some(anvilgrid_core::ColorRgb::new(155, 89, 182))),
                                ("Renk Yok", None),
                            ] {
                                if ui.button(lbl).clicked() {
                                    color_req = Some((idx, col));
                                    ui.close_menu();
                                }
                            }
                        });
                        if sheet_count > 1 {
                            ui.separator();
                            if ui
                                .button(RichText::new("Sayfayı Sil").color(pal.danger_red))
                                .clicked()
                            {
                                del_req = Some(idx);
                                ui.close_menu();
                            }
                        }
                    });
                }
                        });
                    });

                if let Some(idx) = switch_to {
                    state.commit_edit();
                    state.wb.active_sheet = idx;
                    state.reset_transient_interaction_state();
                    state.scroll_x = 0.0;
                    state.scroll_y = 0.0;
                    state.selection = Default::default();
                    state.audit_arrows.clear();
                    state.sync_formula_bar_from_selection();
                }
                if let Some(req) = rename_req {
                    state.rename_sheet_modal = Some(req);
                }
                if let Some(idx) = dup_req {
                    if let Some(ni) = state.wb.duplicate_sheet(idx) {
                        state.sync_formula_bar_from_selection();
                        state.status_message =
                            format!("Sayfa çoğaltıldı: {}", state.wb.sheets[ni].name);
                    }
                }
                if let Some((idx, delta)) = move_req {
                    state.wb.move_sheet(idx, delta);
                }
                if let Some((idx, col)) = color_req {
                    if let Some(s) = state.wb.sheets.get_mut(idx) {
                        s.tab_color = col;
                        state.wb.dirty = true;
                    }
                }
                if let Some(idx) = del_req {
                    if state.wb.delete_sheet(idx) {
                        state.selection = Default::default();
                        state.sync_formula_bar_from_selection();
                        state.status_message = "Sayfa silindi".to_string();
                    }
                }

                let (plus_rect, plus_resp) =
                    ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::click());
                if plus_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    ui.painter().circle_filled(plus_rect.center(), 10.0, pal.btn_hover_bg);
                }
                ui.painter().text(
                    plus_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "+",
                    bold_font(14.0),
                    pal.text_primary,
                );
                if plus_resp.on_hover_text("Yeni sayfa ekle").clicked() {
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
