//! Alt Bento sayfa sekmesi hapları (`Sayfa1`, `+`) ve AnvilGrid durum çubuğu (Obsidian / Alabaster tema uyumlu).

use egui::{CornerRadius, Frame, Margin, RichText, Stroke};

use crate::state::AppState;
use crate::theme::{bold_font, regular_font};

pub fn draw_bottom_bars(ctx: &egui::Context, state: &mut AppState) {
    let pal = state.palette();

    if state.stats_dirty {
        let (r0, r1, c0, c1) = state.selection.normalized();
        let s_idx = state.wb.active_sheet;
        state.cached_stats = state.wb.selection_stats(s_idx, r0, r1, c0, c1);
        state.cached_text_num_count = state.count_text_numbers_in_selection();
        state.stats_dirty = false;
    }

    let (sel_r0, sel_r1, sel_c0, sel_c1) = state.selection.normalized();
    let sel_rows_dim = sel_r1.saturating_sub(sel_r0) + 1;
    let sel_cols_dim = sel_c1.saturating_sub(sel_c0) + 1;
    let is_multi_sel = sel_rows_dim > 1 || sel_cols_dim > 1;
    let filter_active = state.wb.active_sheet().filter.has_active_rules();

    // 1. En Altta: AnvilGrid Durum Çubuğu (Ayarlar → Gelişmiş'ten gizlenebilir)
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
            // `exact_height(24.0)` (iç 20px) içinde düğmelerin asla taşmaması için kompakt dikey dolgu
            ui.spacing_mut().button_padding = egui::vec2(5.0, 1.0);
            ui.horizontal_centered(|ui| {
                let total_w = ui.available_width();
                let has_stats = state.cached_stats.count > 1 || is_multi_sel;
                // Sağ blok için güvenli genişlik ayır → sol durum metni dar pencerede `…` ile kesilir, ASLA çakışmaz!
                let right_reserve = if has_stats { 680.0_f32 } else { 320.0_f32 }.min(total_w * 0.72);
                let left_max_w = (total_w - right_reserve - 8.0).max(110.0);

                let mut trigger_manual_recalc = false;
                let mut open_text_nums = false;
                let left_resp = ui.allocate_ui_with_layout(
                    egui::vec2(left_max_w, 20.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_max_width(left_max_w);
                        // El İle hesaplama modunda kirli hücreler varsa keskin kehribar F9 rozeti göster!
                        if state.settings.calc_mode == crate::persistence::CalcMode::Manual
                            && state.needs_recalc
                        {
                            let badge_bg = if pal.dark {
                                egui::Color32::from_rgb(92, 58, 12)
                            } else {
                                egui::Color32::from_rgb(254, 243, 199)
                            };
                            let badge_fg = if pal.dark {
                                egui::Color32::from_rgb(253, 211, 77)
                            } else {
                                egui::Color32::from_rgb(146, 64, 14)
                            };
                            let badge_brd = egui::Color32::from_rgb(217, 119, 6);
                            let rb = ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Yeniden hesaplanmalı (F9)")
                                            .font(bold_font(10.5))
                                            .color(badge_fg),
                                    )
                                    .fill(badge_bg)
                                    .stroke(Stroke::new(1.0_f32, badge_brd))
                                    .corner_radius(CornerRadius::same(4))
                                    .small()
                                    .min_size(egui::vec2(0.0, 18.0)),
                                )
                                .on_hover_text(
                                    "El İle hesaplama modu: Formülleri güncellemek için tıklayın veya F9 tuşuna basın",
                                );
                            if rb.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if rb.clicked() {
                                trigger_manual_recalc = true;
                            }
                            ui.add_space(6.0);
                        }
                        // Mod rozeti: Hazır / Düzenle / Başvuru Seç
                        let mode_lbl = state.ui_mode_label();
                        let pill_green_fg = if pal.dark {
                            egui::Color32::from_rgb(110, 231, 183)
                        } else {
                            egui::Color32::from_rgb(6, 95, 70)
                        };
                        let (m_bg, m_fg, m_brd) = match mode_lbl {
                            "Başvuru Seç" => (
                                if pal.dark {
                                    egui::Color32::from_rgb(16, 62, 92)
                                } else {
                                    egui::Color32::from_rgb(219, 234, 254)
                                },
                                if pal.dark {
                                    egui::Color32::from_rgb(125, 211, 252)
                                } else {
                                    egui::Color32::from_rgb(3, 105, 161)
                                },
                                egui::Color32::from_rgb(14, 165, 233),
                            ),
                            "Düzenle" => (
                                if pal.dark {
                                    egui::Color32::from_rgb(22, 68, 46)
                                } else {
                                    egui::Color32::from_rgb(220, 252, 231)
                                },
                                pill_green_fg,
                                pal.excel_green_bright,
                            ),
                            _ => (
                                pal.input_bg,
                                pal.text_muted,
                                pal.ribbon_border,
                            ),
                        };
                        egui::Frame::new()
                            .fill(m_bg)
                            .stroke(Stroke::new(1.0_f32, m_brd))
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::symmetric(6, 1))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(mode_lbl)
                                        .font(bold_font(10.0))
                                        .color(m_fg),
                                );
                            });
                        ui.add_space(6.0);

                        // Çoklu seçim canlı boyut hapı (`8×6` / `50.001×8`) — kopyalamadan ÖNCE daima görünür!
                        if is_multi_sel {
                            let dim_txt = format!(
                                "{}×{}",
                                format_tr_int(sel_rows_dim),
                                format_tr_int(sel_cols_dim)
                            );
                            egui::Frame::new()
                                .fill(if pal.dark {
                                    egui::Color32::from_rgb(20, 56, 40)
                                } else {
                                    egui::Color32::from_rgb(220, 252, 231)
                                })
                                .stroke(Stroke::new(1.0_f32, pal.excel_green_bright))
                                .corner_radius(CornerRadius::same(4))
                                .inner_margin(Margin::symmetric(6, 1))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(dim_txt)
                                            .font(bold_font(10.2))
                                            .color(pill_green_fg),
                                    );
                                });
                            ui.add_space(5.0);
                        }

                        // Metin olarak saklanan sayı algılama ipucu hapı (tıklayınca toplu dönüştürme modalını açar!)
                        if state.cached_text_num_count > 0 {
                            let tn_bg = if pal.dark {
                                egui::Color32::from_rgb(82, 54, 16)
                            } else {
                                egui::Color32::from_rgb(254, 243, 199)
                            };
                            let tn_fg = if pal.dark {
                                egui::Color32::from_rgb(253, 211, 77)
                            } else {
                                egui::Color32::from_rgb(146, 64, 14)
                            };
                            let tn_btn = ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(format!(
                                            "Metin Sayı: {}",
                                            state.cached_text_num_count
                                        ))
                                        .font(bold_font(10.0))
                                        .color(tn_fg),
                                    )
                                    .fill(tn_bg)
                                    .stroke(Stroke::new(1.0_f32, egui::Color32::from_rgb(217, 119, 6)))
                                    .corner_radius(CornerRadius::same(4))
                                    .small()
                                    .min_size(egui::vec2(0.0, 17.0)),
                                )
                                .on_hover_text(
                                    "Seçimde metin olarak saklanmış sayılar var — topluca sayıya dönüştürmek için tıklayın",
                                );
                            if tn_btn.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if tn_btn.clicked() {
                                open_text_nums = true;
                            }
                            ui.add_space(5.0);
                        }

                        let cf_hint = if state.status_message == "Hazır" {
                            state.active_cell_cf_description_cached()
                        } else {
                            None
                        };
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
                            // Madde 8: Pivot sayfasında "Genel Toplam" satırını filtre kayıt sayısından hariç tut!
                            let last_is_grand_total = if sheet.row_count > 1 && sheet.col_count() > 0 {
                                let mut gt_buf = String::new();
                                sheet.format_cell_into(
                                    sheet.row_count - 1,
                                    0,
                                    &state.wb.string_pool,
                                    &state.wb.style_table,
                                    &mut gt_buf,
                                );
                                gt_buf.trim().eq_ignore_ascii_case("Genel Toplam")
                            } else {
                                false
                            };
                            let gt_phys = sheet.row_count.saturating_sub(1) as u32;
                            let gt_in_vis = last_is_grand_total
                                && sheet.filter.visible_rows.binary_search(&gt_phys).is_ok();
                            let total = sheet
                                .row_count
                                .saturating_sub(sheet.filter.header_row + 1)
                                .saturating_sub(usize::from(last_is_grand_total));
                            let found = sheet
                                .filter
                                .visible_rows
                                .len()
                                .saturating_sub(sheet.filter.header_row + 1)
                                .saturating_sub(usize::from(gt_in_vis));
                            let sel_rows = state.selected_visual_row_count();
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
                            let status_text = if let Some(ref cf_desc) = cf_hint {
                                format!(
                                    "{}  |  {}  |  Toplam {} satır x {} sütun",
                                    state.status_message,
                                    cf_desc,
                                    format_tr_int(sheet.row_count),
                                    sheet.col_count()
                                )
                            } else {
                                format!(
                                    "{}  |  Toplam {} satır x {} sütun",
                                    state.status_message,
                                    format_tr_int(sheet.row_count),
                                    sheet.col_count()
                                )
                            };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(status_text)
                                        .font(regular_font(11.0))
                                        .color(pal.text_muted),
                                )
                                .truncate(),
                            );
                        }
                    },
                );
                if trigger_manual_recalc {
                    state.trigger_recalculate_all();
                }
                if open_text_nums {
                    state.open_text_numbers_dialog();
                }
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
                            .small()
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
                        .small()
                        .min_size(egui::vec2(38.0, 18.0)),
                    );
                    right_min_x = right_min_x.min(zoom_pct.rect.min.x);
                    if zoom_pct.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if zoom_pct.on_hover_text("Yakınlaştırmayı %100'e sıfırla").clicked() {
                        state.zoom = 1.0;
                    }

                    // Etkileşimli Yakınlaştırma Kaydırıcısı (yalnızca kullanıcı sürüklediğinde 5% adım uygular;
                    // dokunmatik yüzey hassas yakınlaştırmasını her karede geri yuvarlamaz!)
                    if right_min_x - left_end_x >= 180.0 {
                        let mut slider_zoom = state.zoom;
                        let sl = ui.add_sized(
                            egui::vec2(68.0, 16.0),
                            egui::Slider::new(&mut slider_zoom, 0.5..=2.5)
                                .show_value(false)
                                .step_by(0.05),
                        );
                        if sl.changed() && (sl.dragged() || sl.drag_stopped() || sl.clicked() || sl.has_focus()) {
                            state.zoom = slider_zoom;
                        }
                        right_min_x = right_min_x.min(sl.rect.min.x);
                        if sl.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                    }

                    let zoom_minus = ui.add(
                        egui::Button::new(RichText::new("−").font(bold_font(11.5)).color(pal.text_primary))
                            .fill(egui::Color32::TRANSPARENT)
                            .stroke(Stroke::NONE)
                            .small()
                            .min_size(egui::vec2(18.0, 18.0)),
                    );
                    right_min_x = right_min_x.min(zoom_minus.rect.min.x);
                    if zoom_minus.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if zoom_minus.on_hover_text("Uzaklaştır (-10%)").clicked() {
                        state.zoom = (state.zoom - 0.1).clamp(0.5, 2.5);
                    }

                    if right_min_x - left_end_x >= 180.0 {
                        ui.separator();
                        let ch_on = state.highlight_active_crosshair;
                        let (ch_rect, ch_btn) = ui.allocate_exact_size(
                            egui::vec2(20.0, 18.0),
                            egui::Sense::click(),
                        );
                        right_min_x = right_min_x.min(ch_rect.min.x);
                        if ch_btn.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            ui.painter().rect_filled(
                                ch_rect,
                                CornerRadius::same(4),
                                if ch_on { pal.btn_active_bg } else { pal.btn_hover_bg },
                            );
                        } else if ch_on {
                            ui.painter()
                                .rect_filled(ch_rect, CornerRadius::same(4), pal.btn_active_bg);
                        }
                        if ch_on {
                            ui.painter().rect_stroke(
                                ch_rect,
                                CornerRadius::same(4),
                                Stroke::new(1.0_f32, pal.btn_active_border),
                                egui::StrokeKind::Inside,
                            );
                        }
                        // 12×12 Linear Hairline Çapraz Odak vektör simgesi
                        let c_col = if ch_on {
                            if pal.dark {
                                pal.excel_green_bright
                            } else {
                                pal.solid_accent_bg()
                            }
                        } else {
                            pal.icon_stroke
                        };
                        let box_r = egui::Rect::from_center_size(ch_rect.center(), egui::vec2(11.0, 11.0));
                        let st = Stroke::new(1.3_f32, c_col);
                        ui.painter().rect_stroke(box_r, CornerRadius::same(2), st, egui::StrokeKind::Inside);
                        ui.painter().line_segment(
                            [egui::Pos2::new(box_r.min.x + 1.5, box_r.center().y), egui::Pos2::new(box_r.max.x - 1.5, box_r.center().y)],
                            st,
                        );
                        ui.painter().line_segment(
                            [egui::Pos2::new(box_r.center().x, box_r.min.y + 1.5), egui::Pos2::new(box_r.center().x, box_r.max.y - 1.5)],
                            st,
                        );
                        if ch_btn
                            .on_hover_text("Aktif Satır & Sütun Çapraz Odak Vurgusu (Aç/Kapat)")
                            .clicked()
                        {
                            state.toggle_crosshair_highlight();
                        }
                    }

                    if right_min_x - left_end_x >= 145.0 {
                        ui.separator();
                        let est_heap_mb = state.last_est_heap_mb;
                        let ram_txt = if right_min_x - left_end_x >= 250.0 {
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

                    if state.cached_stats.count > 1 && right_min_x - left_end_x >= 80.0 {
                        let stats_to_try: Vec<(&str, String)> = if state.cached_stats.numeric_count > 0 {
                            let sum_lbl = if filter_active {
                                "Görünen Toplam"
                            } else {
                                "Toplam"
                            };
                            vec![
                                (sum_lbl, format_stat_num(state.cached_stats.sum)),
                                ("Ortalama", format_stat_num(state.cached_stats.average)),
                                ("Adet", state.cached_stats.count.to_string()),
                                ("Min", format_stat_num(state.cached_stats.min)),
                                ("Maks", format_stat_num(state.cached_stats.max)),
                            ]
                        } else {
                            vec![("Adet", state.cached_stats.count.to_string())]
                        };

                        // Öncelik sırasıyla gerçek metin genişliğini ölç (0 çakışma garantisi),
                        // ardından sağdan-sola (RTL) düzende ters sırayla çiz ki soldan sağa
                        // klasik Excel düzeni (`Toplam | Ortalama | Adet | Min | Maks`) korunsun!
                        let avail_for_stats = (right_min_x - left_end_x - 22.0).max(0.0);
                        let item_gap = ui.spacing().item_spacing.x;
                        let mut fitted: Vec<(&str, String, std::sync::Arc<egui::Galley>, f32)> = Vec::new();
                        let mut used_w = 0.0_f32;
                        for (lbl, val_s) in stats_to_try {
                            let text = format!("{}: {}", lbl, val_s);
                            let galley = ui
                                .painter()
                                .layout_no_wrap(text, regular_font(11.0), pal.text_primary);
                            let w = galley.size().x + 12.0;
                            let extra = if fitted.is_empty() { w } else { w + item_gap };
                            if used_w + extra <= avail_for_stats {
                                used_w += extra;
                                fitted.push((lbl, val_s, galley, w));
                            } else {
                                break;
                            }
                        }
                        if !fitted.is_empty() {
                            let sresp = ui.separator();
                            right_min_x = right_min_x.min(sresp.rect.min.x);
                            for (lbl, val_s, galley, w) in fitted.into_iter().rev() {
                                draw_measured_stat_pill(
                                    ui,
                                    ctx,
                                    &pal,
                                    lbl,
                                    &val_s,
                                    galley,
                                    w,
                                    &mut right_min_x,
                                    state,
                                );
                            }
                        }
                    }
                });
                state.last_status_bar_bounds = (left_end_x, right_min_x);
            });
        });
    }

    // 2. Durum Çubuğunun Üstünde (Doğrudan Tablonun Altında): Bento Sayfa Sekmeleri + Hızlı Sayfa Seçici
    let sheet_bar_resp = egui::TopBottomPanel::bottom("excel_sheet_tabs")
        .exact_height(30.0)
        .frame(
            Frame::new()
                .fill(pal.tab_bar_bg)
                .inner_margin(Margin::symmetric(8, 3))
                .stroke(Stroke::new(1.0_f32, pal.ribbon_border)),
        )
        .show(ctx, |ui| {
            // `exact_height(24.0)` (iç 20px) içinde düğmelerin asla taşmaması için kompakt dikey dolgu
            ui.spacing_mut().button_padding = egui::vec2(5.0, 1.0);
            ui.horizontal_centered(|ui| {
                // Sol uç: Hızlı Sayfa Seçici (`≡` vektör çizgileri — Ctrl+Shift+G)
                let (pick_rect, pick_resp) =
                    ui.allocate_exact_size(egui::vec2(24.0, 23.0), egui::Sense::click());
                if pick_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if state.sheet_picker_open {
                    ui.painter()
                        .rect_filled(pick_rect, CornerRadius::same(6), pal.btn_active_bg);
                    ui.painter().rect_stroke(
                        pick_rect,
                        CornerRadius::same(6),
                        Stroke::new(1.0_f32, pal.btn_active_border),
                        egui::StrokeKind::Inside,
                    );
                } else if pick_resp.hovered() {
                    ui.painter()
                        .rect_filled(pick_rect, CornerRadius::same(6), pal.btn_hover_bg);
                }
                let line_col = if state.sheet_picker_open {
                    pal.excel_green_bright
                } else {
                    pal.icon_stroke
                };
                let cx = pick_rect.center().x;
                let cy = pick_rect.center().y;
                for dy in [-4.0_f32, 0.0, 4.0] {
                    ui.painter().line_segment(
                        [
                            egui::Pos2::new(cx - 5.5, (cy + dy).round()),
                            egui::Pos2::new(cx + 5.5, (cy + dy).round()),
                        ],
                        Stroke::new(1.4_f32, line_col),
                    );
                }
                if pick_resp
                    .on_hover_text("Tüm Sayfalar / Hızlı Sayfa Seçici (Ctrl+Shift+G)")
                    .clicked()
                {
                    state.sheet_picker_open = !state.sheet_picker_open;
                    state.sheet_picker_query.clear();
                }

                ui.add_space(2.0);

                let mut switch_to: Option<usize> = None;
                let mut rename_req: Option<(usize, String)> = None;
                let mut dup_req: Option<usize> = None;
                let mut move_req: Option<(usize, isize)> = None;
                let mut hide_req: Option<usize> = None;
                let mut open_unhide = false;
                let mut del_req: Option<usize> = None;
                let mut color_req: Option<(usize, Option<anvilgrid_core::ColorRgb>)> = None;
                let sheet_count = state.wb.sheets.len();
                let visible_count = state.wb.visible_sheet_count();
                let hidden_count = sheet_count.saturating_sub(visible_count);

                let max_tabs_w = (ui.available_width() - 36.0).max(140.0);
                egui::ScrollArea::horizontal()
                    .id_salt("excel_sheet_tabs_scroll")
                    .max_width(max_tabs_w)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.horizontal_centered(|ui| {
                            for (idx, sheet) in state.wb.sheets.iter().enumerate() {
                    if sheet.hidden {
                        continue;
                    }
                    let active = idx == state.wb.active_sheet;
                    let custom_col = sheet.tab_color.map(|tc| egui::Color32::from_rgb(tc.r, tc.g, tc.b));
                    let text_col = if active {
                        if custom_col.is_some() {
                            pal.text_primary
                        } else {
                            pal.excel_green_bright
                        }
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
                    let tab_w = (galley.size().x + 26.0).max(76.0);
                    let (rect, resp) =
                        ui.allocate_exact_size(egui::vec2(tab_w, 23.0), egui::Sense::click());
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let (fill, border_col) = if active {
                        if let Some(ic) = custom_col {
                            (
                                egui::Color32::from_rgba_unmultiplied(ic.r(), ic.g(), ic.b(), 34),
                                egui::Color32::from_rgba_unmultiplied(ic.r(), ic.g(), ic.b(), 145),
                            )
                        } else {
                            (pal.btn_active_bg, pal.btn_active_border)
                        }
                    } else if resp.hovered() {
                        (pal.btn_hover_bg, pal.ribbon_border)
                    } else {
                        (egui::Color32::TRANSPARENT, egui::Color32::TRANSPARENT)
                    };
                    let rnd = CornerRadius::same(7);
                    if active {
                        ui.painter().rect_filled(rect, rnd, pal.tab_active_bg);
                    }
                    ui.painter().rect_filled(rect, rnd, fill);
                    ui.painter().rect_stroke(
                        rect,
                        rnd,
                        Stroke::new(1.0_f32, border_col),
                        egui::StrokeKind::Inside,
                    );
                    let tpos = egui::Pos2::new(
                        (rect.center().x - galley.size().x * 0.5).round(),
                        (rect.center().y - galley.size().y * 0.5 - 0.5).round(),
                    );
                    ui.painter().galley(tpos, galley, text_col);

                    // Renkli sekmelerde kullanıcı rengini koruyan 3px alt vurgu; renksiz aktif sekmede zümrüt gösterge
                    if let Some(ic) = custom_col {
                        let bar = egui::Rect::from_min_max(
                            egui::Pos2::new(rect.min.x + 8.0, rect.max.y - 2.8),
                            egui::Pos2::new(rect.max.x - 8.0, rect.max.y - 0.3),
                        );
                        ui.painter().rect_filled(bar, CornerRadius::same(2), ic);
                    } else if active {
                        let bar = egui::Rect::from_min_max(
                            egui::Pos2::new(rect.min.x + 10.0, rect.max.y - 2.5),
                            egui::Pos2::new(rect.max.x - 10.0, rect.max.y - 0.5),
                        );
                        ui.painter()
                            .rect_filled(bar, CornerRadius::same(2), pal.excel_green_bright);
                    }
                    let mut clicked_tab_now: Option<usize> = None;
                    if resp.clicked() {
                        clicked_tab_now = Some(idx);
                        if !active {
                            switch_to = Some(idx);
                        }
                    }
                    // G04: Hızlıca farklı sekmeler arasında tıklarken yanlışlıkla yeniden adlandırmayı önle —
                    // çift tık yalnızca ilk ve ikinci tık AYNI sekme üzerinde olduğunda yeniden adlandırma açar!
                    if resp.double_clicked() && state.last_clicked_sheet_tab == Some(idx) {
                        rename_req = Some((idx, sheet.name.clone()));
                    }
                    if let Some(cidx) = clicked_tab_now {
                        state.last_clicked_sheet_tab = Some(cidx);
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
                            const TAB_SWATCHES: [(&str, anvilgrid_core::ColorRgb); 8] = [
                                ("Yeşil", anvilgrid_core::ColorRgb::new(33, 150, 83)),
                                ("Mavi", anvilgrid_core::ColorRgb::new(0, 112, 192)),
                                ("Lacivert", anvilgrid_core::ColorRgb::new(31, 78, 121)),
                                ("Turuncu", anvilgrid_core::ColorRgb::new(237, 125, 49)),
                                ("Altın Sarısı", anvilgrid_core::ColorRgb::new(214, 158, 0)),
                                ("Kırmızı", anvilgrid_core::ColorRgb::new(220, 62, 66)),
                                ("Mor", anvilgrid_core::ColorRgb::new(142, 68, 173)),
                                ("Turkuaz", anvilgrid_core::ColorRgb::new(0, 151, 167)),
                            ];
                            for (lbl, rgb) in TAB_SWATCHES {
                                let (sw_rect, sw_resp) = ui.allocate_exact_size(
                                    egui::vec2(138.0, 22.0),
                                    egui::Sense::click(),
                                );
                                if sw_resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                    ui.painter().rect_filled(
                                        sw_rect,
                                        CornerRadius::same(4),
                                        pal.btn_hover_bg,
                                    );
                                }
                                let box_r = egui::Rect::from_min_size(
                                    egui::Pos2::new(sw_rect.min.x + 6.0, sw_rect.center().y - 6.0),
                                    egui::vec2(12.0, 12.0),
                                );
                                ui.painter().rect_filled(
                                    box_r,
                                    CornerRadius::same(2),
                                    egui::Color32::from_rgb(rgb.r, rgb.g, rgb.b),
                                );
                                ui.painter().text(
                                    egui::Pos2::new(box_r.max.x + 8.0, sw_rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    lbl,
                                    regular_font(11.5),
                                    pal.text_primary,
                                );
                                if sw_resp.clicked() {
                                    color_req = Some((idx, Some(rgb)));
                                    ui.close_menu();
                                }
                            }
                            ui.separator();
                            if ui.button("Rengi Temizle").clicked() {
                                color_req = Some((idx, None));
                                ui.close_menu();
                            }
                        });
                        if visible_count > 1 && ui.button("Sayfayı Gizle").clicked() {
                            hide_req = Some(idx);
                            ui.close_menu();
                        }
                        if hidden_count > 0
                            && ui
                                .button(format!("Gizli Sayfaları Göster... ({})", hidden_count))
                                .clicked()
                        {
                            open_unhide = true;
                            ui.close_menu();
                        }
                        if visible_count > 1 {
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
                    state.switch_sheet_preserving_formula(idx);
                }
                if let Some(req) = rename_req {
                    state.rename_sheet_modal = Some(req);
                }
                if let Some(idx) = dup_req {
                    if let Some(ni) = state.duplicate_sheet(idx) {
                        state.status_message =
                            format!("Sayfa çoğaltıldı: {}", state.wb.sheets[ni].name);
                    }
                }
                if let Some((idx, delta)) = move_req {
                    let _ = state.move_sheet(idx, delta);
                }
                if let Some((idx, col)) = color_req {
                    if let Some(s) = state.wb.sheets.get_mut(idx) {
                        s.tab_color = col;
                        state.wb.dirty = true;
                        state.status_message = if col.is_some() {
                            format!("Sekme rengi güncellendi: {}", s.name)
                        } else {
                            format!("Sekme rengi temizlendi: {}", s.name)
                        };
                    }
                }
                if let Some(idx) = hide_req {
                    let sname = state.wb.sheets.get(idx).map(|s| s.name.clone()).unwrap_or_default();
                    if state.wb.hide_sheet(idx) {
                        state.ensure_side_by_side_valid();
                        state.selection = Default::default();
                        state.sync_formula_bar_from_selection();
                        state.status_message = format!("Sayfa gizlendi: {}", sname);
                    }
                }
                if open_unhide {
                    state.unhide_sheets_modal_open = true;
                }
                if let Some(idx) = del_req {
                    if state.delete_sheet(idx) {
                        state.status_message = "Sayfa silindi".to_string();
                    }
                }

                let (plus_rect, plus_resp) =
                    ui.allocate_exact_size(egui::vec2(23.0, 23.0), egui::Sense::click());
                if plus_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    ui.painter()
                        .rect_filled(plus_rect, CornerRadius::same(6), pal.btn_hover_bg);
                    ui.painter().rect_stroke(
                        plus_rect,
                        CornerRadius::same(6),
                        Stroke::new(1.0_f32, pal.ribbon_border),
                        egui::StrokeKind::Inside,
                    );
                }
                let pc = plus_rect.center();
                let pst = Stroke::new(1.4_f32, if plus_resp.hovered() { pal.excel_green_bright } else { pal.icon_stroke });
                ui.painter().line_segment([egui::Pos2::new(pc.x - 4.5, pc.y), egui::Pos2::new(pc.x + 4.5, pc.y)], pst);
                ui.painter().line_segment([egui::Pos2::new(pc.x, pc.y - 4.5), egui::Pos2::new(pc.x, pc.y + 4.5)], pst);
                if plus_resp.on_hover_text("Yeni sayfa ekle").clicked() {
                    state.wb.add_sheet(None);
                    state.scroll_x = 0.0;
                    state.scroll_y = 0.0;
                    state.selection = Default::default();
                    state.sync_formula_bar_from_selection();
                }
            });
        });
    state.last_sheet_tab_bar_rect = Some(sheet_bar_resp.response.rect);
}

#[allow(clippy::too_many_arguments)]
fn draw_measured_stat_pill(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    pal: &crate::theme::ExcelPalette,
    label: &str,
    val_str: &str,
    galley: std::sync::Arc<egui::Galley>,
    w: f32,
    right_min_x: &mut f32,
    state: &mut AppState,
) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 18.0), egui::Sense::click());
    *right_min_x = (*right_min_x).min(rect.min.x);
    if resp.hovered() {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), pal.btn_hover_bg);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(1.0_f32, pal.ribbon_border),
            egui::StrokeKind::Inside,
        );
    }
    let pos = egui::Pos2::new(
        (rect.center().x - galley.size().x * 0.5).round(),
        (rect.center().y - galley.size().y * 0.5).round(),
    );
    ui.painter().galley(pos, galley, pal.text_primary);
    let tip = format!("Panoya kopyalamak için tıklayın: {} = {}", label, val_str);
    if resp.on_hover_text(tip).clicked() {
        ctx.copy_text(val_str.to_string());
        state.last_copied_stat = Some((label.to_string(), val_str.to_string()));
        state.status_message = format!("Panoya kopyalandı: {} = {}", label, val_str);
    }
}

fn format_stat_num(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_string();
    }
    if (v - v.round()).abs() < 1e-9 && v.abs() < 1e15 {
        format!("{}", v.round() as i64)
    } else {
        format!("{:.2}", v)
    }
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
