//! AnvilGrid — Obsidian / Alabaster Bento Studio üst şerit menü (`Dosya`, `Giriş`, `Ekle`,
//! `Sayfa Düzeni`, `Formüller`, `Veri`, `Gözden Geçir`, `Görünüm`), canlı font/renk/kenarlık
//! seçici açılır pencereleri, Ad Kutusu (`A1`) ve `× / ✓ / fx` Formül Çubuğu.

use std::time::{SystemTime, UNIX_EPOCH};

use egui::{
    Align2, Color32, CornerRadius, Frame, Id, Margin, Order, Pos2, Rect, Response, Sense, Stroke,
    Ui, Vec2,
};

use anvilgrid_core::{
    parse_a1_ref, BorderLine, CellBorders, CellStyle, CellValue, ChartKind, ColorRgb, HAlign,
    NumberFormat,
};

use crate::icons::{paint_icon, Icon};
use crate::state::{AppState, RibbonPopup, RibbonTab};
use crate::theme::{bold_font, regular_font, ExcelPalette, OFFICE_COLOR_PALETTE};
use crate::updater;

const RIBBON_CARD_HEIGHT: f32 = 92.0;
const RIBBON_CONTENT_HEIGHT: f32 = 64.0;

const FONT_SIZES: &[u8] = &[8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 36, 48, 72];

pub fn draw_top_chrome(ctx: &egui::Context, state: &mut AppState) {
    let pal = state.palette();

    // Önceki karede grid Tab/Shift+Tab işlendiyse egui end_pass odak kaymasını temizle
    let drop_tab_id = Id::new("anvilgrid_drop_tab_focus");
    if ctx.data(|d| d.get_temp::<bool>(drop_tab_id).unwrap_or(false)) {
        ctx.data_mut(|d| d.insert_temp(drop_tab_id, false));
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
    }

    // Hücre/formül düzenleme dışındayken Tab / Shift+Tab'ın egui odak yöneticisi tarafından
    // Ad Kutusu veya Formül Çubuğu TextEdit'ine kaçırılmasını önle ve doğrudan hücrede ilerlet!
    if !state.editing
        && !state.formula_bar_focused
        && !state.any_modal_open()
        && !ctx.wants_keyboard_input()
    {
        let tab_info = ctx.input(|i| {
            let has_tab = i.raw.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Key {
                        key: egui::Key::Tab,
                        pressed: true,
                        ..
                    }
                )
            });
            if has_tab && !i.modifiers.ctrl && !i.modifiers.alt {
                Some(i.modifiers.shift)
            } else {
                None
            }
        });
        if let Some(shift) = tab_info {
            ctx.data_mut(|d| d.insert_temp(drop_tab_id, true));
            ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
            ctx.input_mut(|i| {
                i.events.retain(|e| {
                    !matches!(
                        e,
                        egui::Event::Key {
                            key: egui::Key::Tab,
                            ..
                        }
                    )
                });
            });
            let col_count = state.wb.active_sheet().col_count().max(1);
            let cur = state.selection.anchor;
            let next_col = if shift {
                cur.col.saturating_sub(1)
            } else {
                (cur.col + 1).min(col_count.saturating_sub(1))
            };
            state.is_full_row_selection = false;
            state.is_full_col_selection = false;
            state.selected_extra_rows.clear();
            state.selected_extra_cols.clear();
            state.selection.set_single(cur.row, next_col);
            state.sync_formula_bar_from_selection();
        }
    }

    // 1. Birleşik Çerçevesiz Fluent Başlık, Hızlı Erişim, Sekme ve Pencere Kontrol Çubuğu (36px)
    egui::TopBottomPanel::top("excel_title_and_tabs")
        .exact_height(36.0)
        .frame(
            Frame::new()
                .fill(pal.title_bg)
                .inner_margin(Margin {
                    left: 8,
                    right: 0,
                    top: 0,
                    bottom: 0,
                }),
        )
        .show(ctx, |ui| {
            let bar_rect = ui.max_rect();
            let is_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            ui.horizontal_centered(|ui| {
                let light_top = state.theme_mode.has_light_title_bar();
                let top_icon_col = if pal.dark || light_top {
                    pal.icon_stroke
                } else {
                    Color32::WHITE
                };
                let top_acc = if pal.dark || light_top {
                    pal.excel_green_bright
                } else {
                    Color32::from_rgb(200, 245, 215)
                };

                // Geometric Fold Anvil uygulama simgesi (assets/anvilgrid_icon.png)
                let (badge_r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                if let Some(tex_id) = state.ensure_app_icon_tex(ctx) {
                    ui.painter().image(
                        tex_id,
                        badge_r,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    let badge_bg = if pal.dark || light_top {
                        pal.solid_accent_bg()
                    } else {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 36)
                    };
                    ui.painter().rect_filled(badge_r, CornerRadius::same(5), badge_bg);
                    ui.painter().text(
                        badge_r.center(),
                        Align2::CENTER_CENTER,
                        "A",
                        bold_font(12.0),
                        Color32::WHITE,
                    );
                }
                ui.add_space(4.0);

                // Hızlı Erişim (QAT): Kaydet, Geri Al ▾, Yinele ▾, Yazdır + Özelleştirilebilir Kısayollar (sıkı aralık — 920px'te 0 çakışma!)
                let mut qat_exec: Option<String> = None;
                let can_show_extra_qat = bar_rect.width() >= 980.0;
                let qat_hover_fill = if pal.dark {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 28)
                } else {
                    Color32::from_rgba_unmultiplied(15, 23, 42, 18)
                };
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.5;
                    if top_icon_btn(ui, Icon::Save, top_icon_col, top_acc, "Kaydet (Ctrl+S)").clicked() {
                        state.save_current_or_prompt(false);
                    }
                    let can_undo = state.wb.undo_stack.can_undo();
                    let undo_col = if can_undo { top_icon_col } else { top_icon_col.gamma_multiply(0.38) };
                    if top_icon_btn_enabled(ui, Icon::Undo, undo_col, top_acc, "Geri Al (Ctrl+Z)", can_undo).clicked() && can_undo {
                        state.perform_undo();
                    }
                    // Geri Al Geçmiş Açılır Oku (▾)
                    {
                        let (ar, aresp) = ui.allocate_exact_size(Vec2::new(10.0, 22.0), Sense::click());
                        if can_undo && aresp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            ui.painter().rect_filled(ar, 4.0, qat_hover_fill);
                        }
                        let ac = ar.center();
                        let acol = if can_undo { top_icon_col } else { top_icon_col.gamma_multiply(0.35) };
                        ui.painter().add(egui::Shape::convex_polygon(
                            vec![
                                Pos2::new(ac.x - 2.8, ac.y - 1.0),
                                Pos2::new(ac.x + 2.8, ac.y - 1.0),
                                Pos2::new(ac.x, ac.y + 2.2),
                            ],
                            acol,
                            Stroke::NONE,
                        ));
                        if aresp.on_hover_text("Geri Alma Geçmişi (Çoklu Adım)").clicked() && can_undo {
                            let p = Pos2::new(ar.min.x - 18.0, ar.max.y + 4.0);
                            toggle_ribbon_popup(state, RibbonPopup::UndoHistory(p), ar);
                        }
                    }
                    let can_redo = state.wb.undo_stack.can_redo();
                    let redo_col = if can_redo { top_icon_col } else { top_icon_col.gamma_multiply(0.38) };
                    if top_icon_btn_enabled(ui, Icon::Redo, redo_col, top_acc, "Yinele (Ctrl+Y)", can_redo).clicked() && can_redo {
                        state.perform_redo();
                    }
                    // Yinele Geçmiş Açılır Oku (▾)
                    {
                        let (ar, aresp) = ui.allocate_exact_size(Vec2::new(10.0, 22.0), Sense::click());
                        if can_redo && aresp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            ui.painter().rect_filled(ar, 4.0, qat_hover_fill);
                        }
                        let ac = ar.center();
                        let acol = if can_redo { top_icon_col } else { top_icon_col.gamma_multiply(0.35) };
                        ui.painter().add(egui::Shape::convex_polygon(
                            vec![
                                Pos2::new(ac.x - 2.8, ac.y - 1.0),
                                Pos2::new(ac.x + 2.8, ac.y - 1.0),
                                Pos2::new(ac.x, ac.y + 2.2),
                            ],
                            acol,
                            Stroke::NONE,
                        ));
                        if aresp.on_hover_text("Yineleme Geçmişi (Çoklu Adım)").clicked() && can_redo {
                            let p = Pos2::new(ar.min.x - 18.0, ar.max.y + 4.0);
                            toggle_ribbon_popup(state, RibbonPopup::RedoHistory(p), ar);
                        }
                    }
                    if top_icon_btn(ui, Icon::PrintHtml, top_icon_col, top_acc, "Yazdır (Ctrl+P)").clicked() {
                        state.open_print_dialog();
                    }

                    // Kullanıcının sabitlediği özelleştirilebilir QAT kısayolları (dar ekranda çakışma yapmaz)
                    if can_show_extra_qat {
                        let max_pinned = (((bar_rect.width() - 960.0) / 28.0).floor().max(0.0) as usize).min(10);
                        let pinned_ids = state.settings.pinned_qat_actions.clone();
                        for pid in pinned_ids.iter().take(max_pinned) {
                            let (ico, tip) = qat_action_icon_and_tip(pid);
                            let active_accent = match pid.as_str() {
                                "formula_guard" if state.formula_overwrite_guard => top_acc,
                                "format_painter" if state.format_painter_style.is_some() => top_acc,
                                "autofilter" if state.wb.active_sheet().filter.enabled => top_acc,
                                _ => top_icon_col,
                            };
                            if top_icon_btn(ui, ico, active_accent, top_acc, tip).clicked() {
                                qat_exec = Some(pid.clone());
                            }
                        }
                    }

                    // Hızlı Erişim Özelleştir (`▾`) açılır menü tetikleyicisi
                    {
                        let (qr, qresp) = ui.allocate_exact_size(Vec2::new(14.0, 22.0), Sense::click());
                        let is_open = matches!(state.active_ribbon_popup, Some(RibbonPopup::QatCustomize(_)));
                        if qresp.hovered() || is_open {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            ui.painter().rect_filled(qr, 4.0, qat_hover_fill);
                        }
                        ui.painter().text(
                            qr.center(),
                            Align2::CENTER_CENTER,
                            "▾",
                            bold_font(10.5),
                            if is_open { top_acc } else { top_icon_col },
                        );
                        if qresp
                            .on_hover_text("Hızlı Erişim Araç Çubuğunu Özelleştir")
                            .clicked()
                        {
                            let p = Pos2::new(qr.min.x, qr.max.y + 4.0);
                            toggle_ribbon_popup(state, RibbonPopup::QatCustomize(p), qr);
                        }
                    }
                });
                if let Some(exec_id) = qat_exec {
                    state.execute_qat_action(&exec_id);
                }

                ui.add_space(3.0);

                // Şerit Sekmeleri + Alt KeyTips klavye rozetleri
                let tabs = [
                    (RibbonTab::File, "Dosya", "D"),
                    (RibbonTab::Home, "Giriş", "G"),
                    (RibbonTab::Insert, "Ekle", "E"),
                    (RibbonTab::PageLayout, "Sayfa Düzeni", "S"),
                    (RibbonTab::Formulas, "Formüller", "F"),
                    (RibbonTab::Data, "Veri", "V"),
                    (RibbonTab::Review, "Gözden Geçir", "Z"),
                    (RibbonTab::View, "Görünüm", "R"),
                ];

                for (tab, label, keytip) in tabs {
                    let selected = state.active_tab == tab;
                    let r = draw_tab_button(ui, &pal, tab == RibbonTab::File, selected, label);
                    if state.keytips_active {
                        paint_keytip_badge(ui.ctx(), r.rect.center_bottom(), keytip, &pal);
                    }
                    if r.clicked() {
                        state.active_tab = tab;
                        state.active_ribbon_popup = None;
                        state.keytips_active = false;
                    }
                }

                let left_end_x = ui.cursor().min.x;
                let mut right_min_x = ui.max_rect().max.x;

                // Sağ taraf: Pencere kontrol düğmeleri (Kapat / Ekranı Kapla / Simge Durumu) en sağa yaslı;
                // geri kalan öğeler öncelik sırasıyla sığdığı kadar çizilir (asla sol sekmelerle çakışmaz!).
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let r_win_ctrls = draw_window_control_buttons(
                        ui,
                        ctx,
                        top_icon_col,
                        light_top,
                        is_maximized,
                    );
                    right_min_x = right_min_x.min(r_win_ctrls.min.x);

                    // Pencere düğmeleri ile uygulama araçları arasında zarif dikey ayırıcı
                    ui.add_space(4.0);
                    let (sep_r, _) = ui.allocate_exact_size(Vec2::new(1.0, 18.0), Sense::hover());
                    ui.painter().rect_filled(
                        sep_r,
                        0.0,
                        top_icon_col.gamma_multiply(0.22),
                    );
                    ui.add_space(4.0);
                    right_min_x = right_min_x.min(sep_r.min.x - 4.0);

                    let r_settings = top_icon_btn(
                        ui,
                        Icon::SettingsGear,
                        top_icon_col,
                        top_acc,
                        "Ayarlar / Seçenekler (Ctrl+,)",
                    );
                    right_min_x = right_min_x.min(r_settings.rect.min.x);
                    if r_settings.clicked() {
                        state.settings_open = !state.settings_open;
                    }
                    if right_min_x - left_end_x >= 40.0 {
                        let mode_icon = if state.theme_mode.is_dark() {
                            Icon::ThemeSun
                        } else {
                            Icon::ThemeMoon
                        };
                        let r_theme = top_icon_btn(
                            ui,
                            mode_icon,
                            top_icon_col,
                            top_acc,
                            "Koyu / Açık Mod Hızlı Geçiş (5 Tema için Ayarlar)",
                        );
                        right_min_x = right_min_x.min(r_theme.rect.min.x);
                        if r_theme.clicked() {
                            state.toggle_theme();
                        }
                    }
                    if right_min_x - left_end_x >= 40.0 {
                        let r_cmd = top_icon_btn(
                            ui,
                            Icon::CommandPalette,
                            top_icon_col,
                            top_acc,
                            "Komut Ara / Akıllı Palet (Alt+Q veya Ctrl+Shift+P)",
                        );
                        right_min_x = right_min_x.min(r_cmd.rect.min.x);
                        if r_cmd.clicked() {
                            state.command_palette_open = !state.command_palette_open;
                            state.command_palette_query.clear();
                        }
                    }
                    if right_min_x - left_end_x >= 40.0 {
                        let r_help = ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("?")
                                        .font(bold_font(12.0))
                                        .color(top_icon_col),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::NONE)
                                .min_size(Vec2::splat(26.0)),
                            )
                            .on_hover_text("Klavye Kısayolları Rehberi (F1)");
                        right_min_x = right_min_x.min(r_help.rect.min.x);
                        if r_help.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if r_help.clicked() {
                            state.shortcuts_modal_open = !state.shortcuts_modal_open;
                        }
                    }
                    let rem_for_fb = right_min_x - left_end_x - 8.0;
                    if rem_for_fb >= 96.0 {
                        ui.add_space(4.0);
                        let fb_lbl_col = if pal.dark || light_top {
                            pal.text_primary
                        } else {
                            Color32::WHITE
                        };
                        let fb_bg = if pal.dark {
                            pal.tab_inactive_bg
                        } else if light_top {
                            Color32::from_rgb(232, 236, 242)
                        } else {
                            Color32::from_rgb(13, 98, 52)
                        };
                        let fb_brd = if pal.dark || light_top {
                            pal.ribbon_border
                        } else {
                            Color32::from_rgba_unmultiplied(255, 255, 255, 42)
                        };
                        let r_fb = ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("Geri Bildirim")
                                        .font(regular_font(11.0))
                                        .color(fb_lbl_col),
                                )
                                .fill(fb_bg)
                                .stroke(Stroke::new(1.0_f32, fb_brd))
                                .corner_radius(CornerRadius::same(12)),
                            )
                            .on_hover_text("Sorun Bildir / Geri Bildirim Gönder");
                        right_min_x = right_min_x.min(r_fb.rect.min.x);
                        if r_fb.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if r_fb.clicked() {
                            state.feedback_dialog.open = !state.feedback_dialog.open;
                        }
                    } else if rem_for_fb >= 34.0 {
                        let r_fb = ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("!")
                                        .font(bold_font(12.0))
                                        .color(top_icon_col),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::NONE)
                                .min_size(Vec2::splat(26.0)),
                            )
                            .on_hover_text("Sorun Bildir / Geri Bildirim");
                        right_min_x = right_min_x.min(r_fb.rect.min.x);
                        if r_fb.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if r_fb.clicked() {
                            state.feedback_dialog.open = !state.feedback_dialog.open;
                        }
                    }

                    let rem_after_icons = (right_min_x - left_end_x - 10.0).max(0.0);
                    if let Some(ref rel) = state.available_update {
                        if rem_after_icons >= 82.0 {
                            ui.add_space(4.0);
                            let upd_lbl = if rem_after_icons >= 120.0 {
                                format!("v{} Güncelle!", rel.version)
                            } else {
                                "Güncelle!".to_string()
                            };
                            let btn = egui::Button::new(
                                egui::RichText::new(upd_lbl)
                                    .font(bold_font(11.0))
                                    .color(Color32::WHITE),
                            )
                            .fill(pal.solid_accent_bg())
                            .stroke(Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 45)))
                            .corner_radius(CornerRadius::same(12));
                            let r = ui.add(btn);
                            right_min_x = right_min_x.min(r.rect.min.x);
                            if r.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if r.clicked() {
                                state.update_modal_open = true;
                            }
                        }
                    } else if rem_after_icons >= 74.0 {
                        ui.add_space(4.0);
                        let lbl_col = if pal.dark || light_top {
                            pal.text_primary
                        } else {
                            Color32::WHITE
                        };
                        let bg_col = if pal.dark {
                            pal.tab_inactive_bg
                        } else if light_top {
                            Color32::from_rgb(232, 236, 242)
                        } else {
                            Color32::from_rgb(13, 98, 52)
                        };
                        let border_col = if pal.dark || light_top {
                            pal.ribbon_border
                        } else {
                            Color32::from_rgba_unmultiplied(255, 255, 255, 42)
                        };
                        let upd_text = if rem_after_icons >= 164.0 {
                            "Güncellemeleri Denetle"
                        } else {
                            "Güncelle"
                        };
                        let btn = egui::Button::new(
                            egui::RichText::new(upd_text)
                                .font(regular_font(11.0))
                                .color(lbl_col),
                        )
                        .fill(bg_col)
                        .stroke(Stroke::new(1.0_f32, border_col))
                        .corner_radius(CornerRadius::same(12));
                        let r = ui.add(btn).on_hover_text(format!(
                            "Mevcut sürüm v{} — GitHub'dan yeni sürüm kontrol et",
                            updater::CURRENT_VERSION
                        ));
                        right_min_x = right_min_x.min(r.rect.min.x);
                        if r.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if r.clicked() {
                            state.update_status = "GitHub kontrol ediliyor...".to_string();
                            state.update_modal_open = true;
                            updater::check_for_updates_async(
                                state.update_tx.clone(),
                                ui.ctx().clone(),
                            );
                        }
                    }

                    // RAM kapsülü (en az 104px boşluk varsa göster — dar pencerede alt durum çubuğunda zaten görünür!)
                    let rem_for_ram = right_min_x - left_end_x - 10.0;
                    if rem_for_ram >= 104.0 {
                        ui.add_space(8.0);
                        let ram_pill_bg = if pal.dark || light_top {
                            pal.btn_active_bg
                        } else {
                            Color32::from_rgba_unmultiplied(255, 255, 255, 28)
                        };
                        let ram_col = if pal.dark || light_top {
                            pal.excel_green_bright
                        } else {
                            Color32::from_rgb(225, 252, 234)
                        };
                        let ram_resp = Frame::new()
                            .fill(ram_pill_bg)
                            .stroke(Stroke::new(
                                1.0_f32,
                                if pal.dark || light_top {
                                    pal.btn_active_border
                                } else {
                                    Color32::from_rgba_unmultiplied(255, 255, 255, 36)
                                },
                            ))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(8, 2))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 0.0);
                                    let (dot_r, _) = ui.allocate_exact_size(Vec2::splat(6.0), Sense::hover());
                                    ui.painter().circle_filled(dot_r.center(), 3.0, ram_col);
                                    ui.label(
                                        egui::RichText::new(format!("RAM: {:.0} MB", state.last_ram_mb))
                                            .font(bold_font(11.0))
                                            .color(ram_col),
                                    );
                                });
                            });
                        right_min_x = right_min_x.min(ram_resp.response.rect.min.x);
                    }

                    // Dosya adı + sürüm etiketi: yalnızca yeterli boşluk varsa ve kırpılarak göster (asla çakışmaz!)
                    let rem_for_title = right_min_x - left_end_x - 18.0;
                    if rem_for_title >= 90.0 {
                        ui.add_space(10.0);
                        let fname = state
                            .wb
                            .file_path
                            .as_ref()
                            .and_then(|p| p.file_name())
                            .and_then(|n| n.to_str())
                            .unwrap_or("Kitap1");
                        let dirty_mark = if state.wb.has_unsaved_changes() { " *" } else { "" };
                        let title_col = if pal.dark || light_top {
                            pal.text_muted
                        } else {
                            Color32::from_rgb(236, 246, 240)
                        };
                        let full_title = if rem_for_title >= 195.0 {
                            format!("{}{}  |  AnvilGrid v{}", fname, dirty_mark, updater::CURRENT_VERSION)
                        } else {
                            let max_c = ((rem_for_title / 7.5) as usize).clamp(8, 24);
                            format!("{}{}", truncate_label(fname, max_c), dirty_mark)
                        };
                        let tr = ui.add(
                            egui::Label::new(
                                egui::RichText::new(full_title)
                                    .font(regular_font(12.0))
                                    .color(title_col),
                            )
                            .truncate()
                            .sense(Sense::click_and_drag()),
                        );
                        if tr.drag_started_by(egui::PointerButton::Primary) {
                            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                        }
                        if tr.double_clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_maximized));
                        }
                        right_min_x = right_min_x.min(tr.rect.min.x);
                    }
                });

                // Sekmeler ile sağ araçlar arasındaki boş çubuk alanı: sürükle → pencere taşı, çift tık → ekranı kapla!
                let drag_top = if is_maximized { bar_rect.min.y } else { bar_rect.min.y + 4.0 };
                if right_min_x > left_end_x + 4.0 {
                    let drag_rect = Rect::from_min_max(
                        Pos2::new(left_end_x, drag_top),
                        Pos2::new(right_min_x, bar_rect.max.y),
                    );
                    let drag_resp = ui.interact(
                        drag_rect,
                        Id::new("anvilgrid_titlebar_drag_area"),
                        Sense::click_and_drag(),
                    );
                    if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    if drag_resp.double_clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_maximized));
                    }
                }
                state.last_top_bar_bounds = (left_end_x, right_min_x);
            });
        });

    // 2. Yüzen Obsidian / Alabaster Bento Şerit (Ribbon) Kartı
    egui::TopBottomPanel::top("excel_ribbon")
        .exact_height(RIBBON_CARD_HEIGHT + 8.0)
        .resizable(false)
        .frame(
            Frame::new()
                .fill(pal.ribbon_outer_bg)
                .inner_margin(Margin::symmetric(8, 4)),
        )
        .show(ctx, |ui| {
            Frame::new()
                .fill(pal.ribbon_card_bg)
                .stroke(Stroke::new(1.0_f32, pal.ribbon_border))
                .corner_radius(CornerRadius::same(9))
                .shadow(egui::Shadow {
                    offset: [0, 3],
                    blur: 12,
                    spread: 0,
                    color: Color32::from_black_alpha(if pal.dark { 82 } else { 18 }),
                })
                .inner_margin(Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    let ribbon_avail_w = ui.available_width();
                    ui.set_min_width(ribbon_avail_w);
                    ui.set_max_height(RIBBON_CARD_HEIGHT - 8.0);
                    // Geniş ekranda kaydırma çubuğu SIFIR görünür; dar pencerede taşan gruplar "Daha Fazla »" menüsünde toplanır!
                    egui::ScrollArea::horizontal()
                        .id_salt(("excel_ribbon_scroll", state.active_tab))
                        .min_scrolled_height(0.0)
                        .max_height(RIBBON_CARD_HEIGHT - 8.0)
                        .scroll_bar_visibility(
                            egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                        )
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);
                                match state.active_tab {
                                    RibbonTab::File => draw_file_ribbon(ui, &pal, state),
                                    RibbonTab::Home => {
                                        draw_home_ribbon(ui, &pal, state, ribbon_avail_w)
                                    }
                                    RibbonTab::Insert => draw_insert_ribbon(ui, &pal, state),
                                    RibbonTab::PageLayout => draw_page_layout_ribbon(ui, &pal, state),
                                    RibbonTab::Formulas => draw_formulas_ribbon(ui, &pal, state),
                                    RibbonTab::Data => draw_data_ribbon(ui, &pal, state),
                                    RibbonTab::Review => draw_review_ribbon(ui, &pal, state),
                                    RibbonTab::View => draw_view_ribbon(ui, &pal, state),
                                }
                            });
                        });
                });
        });

    // 3. Bento Formül Çubuğu Kartı: Ad Kutusu (A1) + [×] [✓] [fx] + Giriş Kutusu + [▾/▴]
    if state.show_formula_bar {
        let fb_panel_h = if state.formula_bar_expanded { 82.0 } else { 34.0 };
        egui::TopBottomPanel::top("excel_formula_bar")
            .exact_height(fb_panel_h)
            .frame(
                Frame::new()
                    .fill(pal.ribbon_outer_bg)
                    .inner_margin(Margin {
                        left: 8,
                        right: 8,
                        top: 0,
                        bottom: 4,
                    }),
            )
            .show(ctx, |ui| {
                ui.set_max_height(fb_panel_h - 4.0);
                Frame::new()
                    .fill(pal.formula_bar_bg)
                    .stroke(Stroke::new(1.0_f32, pal.ribbon_border))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                ui.set_max_height(fb_panel_h - 10.0);
                let row_layout = if state.formula_bar_expanded {
                    egui::Layout::left_to_right(egui::Align::Min)
                } else {
                    egui::Layout::left_to_right(egui::Align::Center)
                };
                ui.with_layout(row_layout, |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let nb_resp = ui.add(
                        egui::TextEdit::singleline(&mut state.name_box_buffer)
                            .id(Id::new("excel_name_box_input"))
                            .desired_width(76.0)
                            .horizontal_align(egui::Align::Center)
                            .font(bold_font(12.0))
                            .text_color(pal.excel_green_bright),
                    );
                    if nb_resp.has_focus() {
                        ui.painter().rect_stroke(
                            nb_resp.rect.expand(1.0),
                            CornerRadius::same(6),
                            Stroke::new(1.5_f32, pal.excel_green_bright),
                            egui::StrokeKind::Outside,
                        );
                    }
                    if (nb_resp.lost_focus() || nb_resp.has_focus())
                        && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
                    {
                        nb_resp.surrender_focus();
                        if let Some((r, c)) = parse_a1_ref(&state.name_box_buffer) {
                            let sheet = state.wb.active_sheet();
                            let clamped_c = c.min(crate::grid::EXCEL_MAX_COLS - 1);
                            let vis_r = if sheet.filter.has_active_rules() {
                                sheet
                                    .filter
                                    .visible_rows
                                    .iter()
                                    .position(|&pr| pr as usize == r)
                                    .unwrap_or(0)
                            } else {
                                r.min(crate::grid::EXCEL_MAX_ROWS - 1)
                            };
                            let row_h = (anvilgrid_core::DEFAULT_ROW_HEIGHT * state.zoom)
                                .round()
                                .max(1.0) as f64;
                            let freeze_c = sheet.freeze_cols.min(clamped_c);
                            let target_x = crate::grid::col_scroll_x_offset(
                                sheet,
                                freeze_c,
                                clamped_c,
                                state.zoom,
                            );
                            state.is_full_row_selection = false;
                            state.is_full_col_selection = false;
                            state.selected_extra_rows.clear();
                            state.selected_extra_cols.clear();
                            state.selection.set_single(vis_r, clamped_c);
                            state.scroll_y = (vis_r as f64 * row_h - 120.0).max(0.0);
                            state.scroll_x = (target_x - 120.0).max(0.0);
                            state.sync_formula_bar_from_selection();
                        }
                    }

                    // İnce 1px dikey Bento ayırıcı
                    let (fsep1, _) = ui.allocate_exact_size(Vec2::new(7.0, 18.0), Sense::hover());
                    let fx1 = fsep1.center().x.round();
                    ui.painter().line_segment(
                        [Pos2::new(fx1, fsep1.min.y + 2.0), Pos2::new(fx1, fsep1.max.y - 2.0)],
                        Stroke::new(1.0_f32, pal.ribbon_divider),
                    );

                    if formula_bar_btn(ui, &pal, Icon::CancelX, "Düzenlemeyi İptal Et (Esc)")
                        .clicked()
                    {
                        state.cancel_edit();
                    }
                    if formula_bar_btn(ui, &pal, Icon::CheckOk, "Değeri Onayla (Enter)").clicked() {
                        state.commit_edit();
                    }
                    let fx_tip = format!(
                        "İşlev Ekle (fx — {} Türkçe/İngilizce İşlev)",
                        anvilgrid_formula::FUNCTION_CATALOG.len()
                    );
                    if formula_bar_btn(ui, &pal, Icon::FunctionFx, &fx_tip).clicked() {
                        state.fx_dialog_open = true;
                    }

                    // Hızlı İşlevler (`Σ ▾`) — tüm sekmelerden 1 tıkla TOPLA / ORTALAMA / SAY / MAK / MİN / fx!
                    let qf_open = matches!(
                        state.active_ribbon_popup,
                        Some(RibbonPopup::QuickFormulaMenu(_))
                    );
                    let (qf_rect, qf_resp) =
                        ui.allocate_exact_size(Vec2::new(26.0, 22.0), Sense::click());
                    if qf_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if qf_open {
                        paint_active_plate(ui.painter(), qf_rect, &pal, 4);
                    } else if qf_resp.hovered() {
                        paint_hover_plate(ui.painter(), qf_rect, &pal, 4);
                    }
                    ui.painter().text(
                        Pos2::new(qf_rect.min.x + 9.0, qf_rect.center().y.round()),
                        Align2::CENTER_CENTER,
                        "Σ",
                        bold_font(12.5),
                        if qf_open { pal.excel_green_bright } else { pal.text_primary },
                    );
                    ui.painter().text(
                        Pos2::new(qf_rect.max.x - 6.0, qf_rect.center().y.round()),
                        Align2::CENTER_CENTER,
                        "▾",
                        regular_font(9.0),
                        pal.text_muted,
                    );
                    if qf_resp
                        .on_hover_text("Hızlı İşlevler: Otomatik Toplam, Ortalama, Sayıları Say, Mak, Min, İşlev Ekle")
                        .clicked()
                    {
                        toggle_ribbon_popup(
                            state,
                            RibbonPopup::QuickFormulaMenu(Pos2::new(
                                qf_rect.min.x,
                                qf_rect.max.y + 4.0,
                            )),
                            qf_rect,
                        );
                    }

                    let (fsep2, _) = ui.allocate_exact_size(Vec2::new(7.0, 18.0), Sense::hover());
                    let fx2 = fsep2.center().x.round();
                    ui.painter().line_segment(
                        [Pos2::new(fx2, fsep2.min.y + 2.0), Pos2::new(fx2, fsep2.max.y - 2.0)],
                        Stroke::new(1.0_f32, pal.ribbon_divider),
                    );

                    state.formula_popup_rect = None;
                    let fb_id = Id::new("excel_formula_bar_input");
                    let tab_completed =
                        crate::formula_ui::handle_formula_keys_before_textedit(ctx, state, fb_id);

                    // Alt+Enter: Formül çubuğunda imleç konumuna `\n` ekle ve dar ise 3 satıra genişlet!
                    let alt_enter_fb = state.formula_bar_focused
                        && !state.editing
                        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::Enter));
                    if alt_enter_fb {
                        let char_pos = egui::TextEdit::load_state(ctx, fb_id)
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
                        state.formula_bar_expanded = true;
                        if let Some(mut ts) = egui::TextEdit::load_state(ctx, fb_id) {
                            let next_c = egui::text::CCursor::new(char_pos + 1);
                            ts.cursor.set_char_range(Some(egui::text::CCursorRange::one(next_c)));
                            ts.store(ctx, fb_id);
                        }
                        ctx.memory_mut(|m| m.request_focus(fb_id));
                    }

                    // Çok satırlı modda salt Enter (Alt/Shift olmadan) yeni satır yerine formülü onaylar!
                    let multiline_enter_commit = !alt_enter_fb
                        && state.formula_bar_expanded
                        && state.formula_bar_focused
                        && !state.editing
                        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));

                    let avail_w = (ui.available_width() - 30.0).max(120.0);
                    let fb_text_col = pal.text_primary;
                    let fb_dark = pal.dark;
                    let fb_font = regular_font(12.0);
                    let mut fb_layouter = |ui: &egui::Ui, buf: &str, wrap_width: f32| {
                        let job = crate::formula_ui::build_formula_syntax_layout_job(
                            buf,
                            fb_font.clone(),
                            fb_text_col,
                            wrap_width,
                            fb_dark,
                        );
                        ui.fonts(|f| f.layout_job(job))
                    };
                    // Çok satırlı (`Alt+Enter`) hücrelerde `TextEdit` asla `TopBottomPanel::exact_height`
                    // dışına taşıp ızgarayı aşağı iterek siyah boşluk üretmemelidir — her iki mod da
                    // kesin yükseklik sınırlı `ScrollArea` içine hapsedilir ve `\n` içeriği %100 korunur!
                    let fb_box_h = if state.formula_bar_expanded { 66.0 } else { 22.0 };
                    let mut fb_resp_opt: Option<Response> = None;
                    let fb_box_resp = ui.allocate_ui_with_layout(
                        Vec2::new(avail_w, fb_box_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_max_size(Vec2::new(avail_w, fb_box_h));
                            if state.formula_bar_expanded {
                                egui::ScrollArea::vertical()
                                    .id_salt("excel_formula_bar_multiline_scroll")
                                    .min_scrolled_height(0.0)
                                    .max_width(avail_w)
                                    .max_height(fb_box_h)
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        let r = ui.add_sized(
                                            Vec2::new((avail_w - 8.0).max(80.0), fb_box_h - 2.0),
                                            egui::TextEdit::multiline(&mut state.edit_buffer)
                                                .id(fb_id)
                                                .desired_width((avail_w - 8.0).max(80.0))
                                                .desired_rows(3)
                                                .font(regular_font(12.0))
                                                .layouter(&mut fb_layouter),
                                        );
                                        fb_resp_opt = Some(r);
                                    });
                            } else {
                                egui::ScrollArea::vertical()
                                    .id_salt("excel_formula_bar_collapsed_scroll")
                                    .min_scrolled_height(0.0)
                                    .max_width(avail_w)
                                    .max_height(fb_box_h)
                                    .auto_shrink([false, true])
                                    .scroll_bar_visibility(
                                        egui::scroll_area::ScrollBarVisibility::AlwaysHidden,
                                    )
                                    .show(ui, |ui| {
                                        let r = ui.add(
                                            egui::TextEdit::singleline(&mut state.edit_buffer)
                                                .id(fb_id)
                                                .desired_width(avail_w)
                                                .font(regular_font(12.0))
                                                .layouter(&mut fb_layouter),
                                        );
                                        fb_resp_opt = Some(r);
                                    });
                            }
                        },
                    );
                    let fb_box_rect = fb_box_resp.response.rect;
                    let fb_resp = fb_resp_opt.unwrap();

                    // Sağ uçta kompakt ▾ / ▴ çok satırlı formül çubuğu aç/kapa düğmesi
                    ui.add_space(2.0);
                    let (exp_rect, exp_resp) =
                        ui.allocate_exact_size(Vec2::new(22.0, 22.0), Sense::click());
                    if exp_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        ui.painter()
                            .rect_filled(exp_rect, CornerRadius::same(4), pal.btn_hover_bg);
                    }
                    let exp_glyph = if state.formula_bar_expanded { "▴" } else { "▾" };
                    ui.painter().text(
                        exp_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        exp_glyph,
                        bold_font(12.0),
                        pal.text_primary,
                    );
                    let exp_tip = if state.formula_bar_expanded {
                        "Formül çubuğunu daralt (1 satır — Ctrl+Shift+U)"
                    } else {
                        "Formül çubuğunu genişlet (3 satır — Ctrl+Shift+U)"
                    };
                    if exp_resp.on_hover_text(exp_tip).clicked() {
                        state.formula_bar_expanded = !state.formula_bar_expanded;
                    }

                    if !state.editing {
                        crate::formula_ui::apply_cursor_to_end_if_needed(ctx, state, fb_id);
                    }
                    if fb_resp.has_focus() || (state.formula_bar_focused && !state.editing) {
                        ui.painter().rect_stroke(
                            fb_box_rect.expand(1.0),
                            CornerRadius::same(6),
                            Stroke::new(1.8_f32, pal.excel_green_bright),
                            egui::StrokeKind::Outside,
                        );
                    }
                    if fb_resp.gained_focus() {
                        state.formula_bar_focused = true;
                        state.editing = false;
                        state.edit_started_by_typing = false;
                    }
                    // Kullanıcı klavyeyle yeni karakter yazdığında son fare seçim aralığını kilitle
                    // (Otomatik Toplam'ın `=TOPLA(B2:B4)` sonundaki `)` parantezini koru!)
                    if fb_resp.changed() {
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

                    // Canlı formül otomatik tamamlama (↑↓ + Tab + açıklama) ve parametre ipucu çubuğu
                    let mut picked_autocomplete = tab_completed;
                    if (fb_resp.has_focus() || state.formula_bar_focused)
                        && !state.editing
                        && state.edit_buffer.trim_start().starts_with('=')
                    {
                        let ac_pos = Pos2::new(fb_box_rect.min.x, fb_box_rect.max.y + 3.0);
                        if crate::formula_ui::draw_formula_assist_popup(
                            ctx,
                            state,
                            &pal,
                            ac_pos,
                            fb_id,
                            "formula_autocomplete_popup",
                        ) {
                            picked_autocomplete = true;
                        }
                        if picked_autocomplete {
                            crate::formula_ui::apply_cursor_to_end_if_needed(ctx, state, fb_id);
                        }
                    }

                    // G08: Formül çubuğundayken Enter / Escape / odak kaybı yönetimi
                    // `consume_key` ile Enter tuşunu tüketerek aynı karede grid'in 2. kez aşağı ilerlemesini (F2→F4) önle!
                    let enter_pressed = if state.formula_bar_focused && !state.editing {
                        multiline_enter_commit
                            || (!state.formula_bar_expanded
                                && ui.input_mut(|i| {
                                    i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                                        || i.consume_key(egui::Modifiers::SHIFT, egui::Key::Enter)
                                }))
                    } else {
                        false
                    };
                    let esc_pressed = ui.input(|i| i.key_pressed(egui::Key::Escape));
                    if state.formula_bar_focused && !state.editing {
                        if enter_pressed {
                            let committed = state.commit_edit();
                            fb_resp.surrender_focus();
                            if committed {
                                let vis_rows = state
                                    .wb
                                    .active_sheet()
                                    .filter
                                    .visible_row_count(state.wb.active_sheet().row_count)
                                    .max(50);
                                let cols = state.wb.active_sheet().col_count().max(26);
                                state.advance_selection_after_enter(vis_rows, cols);
                            }
                        } else if esc_pressed {
                            state.cancel_edit();
                            fb_resp.surrender_focus();
                        } else if fb_resp.lost_focus() && !picked_autocomplete {
                            // Kullanıcı formül yazarken tabloda hücre/aralık, sayfa sekmesi veya öneri tıklıyorsa ONAYLAMA!
                            let (ptr, ctrl_down) = ui.input(|i| {
                                (
                                    i.pointer.interact_pos().or_else(|| i.pointer.hover_pos()),
                                    i.modifiers.ctrl || i.modifiers.command,
                                )
                            });
                            let over_grid = ptr
                                .zip(state.last_cells_rect)
                                .map(|(p, r)| r.contains(p))
                                .unwrap_or(false);
                            let over_ac = ptr
                                .zip(state.formula_popup_rect)
                                .map(|(p, r)| r.contains(p))
                                .unwrap_or(false);
                            let over_sheet_tabs = ptr
                                .zip(state.last_sheet_tab_bar_rect)
                                .map(|(p, r)| r.contains(p))
                                .unwrap_or(false);
                            let over_exp_btn = ptr
                                .map(|p| exp_rect.expand(4.0).contains(p))
                                .unwrap_or(false);
                            let keep_for_pick = state.formula_picking_drag
                                || over_ac
                                || over_exp_btn
                                || (over_sheet_tabs && state.editing_formula_mode())
                                || (over_grid
                                    && crate::formula_ui::formula_can_pick_cell(state, ctrl_down));
                            if !keep_for_pick {
                                state.commit_edit();
                            }
                        }
                    }
                });
                    });
            });
    }
}

// ======================= AÇILIR ŞERİT SEÇİCİLERİ (FONT / RENK / KENARLIK) =======================

fn toggle_ribbon_popup(state: &mut AppState, popup: RibbonPopup, trigger_rect: Rect) {
    let same_kind = match (&state.active_ribbon_popup, &popup) {
        (Some(RibbonPopup::FontPicker(_)), RibbonPopup::FontPicker(_))
        | (Some(RibbonPopup::FontSizeMenu(_)), RibbonPopup::FontSizeMenu(_))
        | (Some(RibbonPopup::FillColor(_)), RibbonPopup::FillColor(_))
        | (Some(RibbonPopup::FontColor(_)), RibbonPopup::FontColor(_))
        | (Some(RibbonPopup::BorderMenu(_)), RibbonPopup::BorderMenu(_))
        | (Some(RibbonPopup::CellStyles(_)), RibbonPopup::CellStyles(_))
        | (Some(RibbonPopup::CondFormatMenu(_)), RibbonPopup::CondFormatMenu(_))
        | (Some(RibbonPopup::RibbonOverflow(_)), RibbonPopup::RibbonOverflow(_))
        | (Some(RibbonPopup::QuickFormulaMenu(_)), RibbonPopup::QuickFormulaMenu(_))
        | (Some(RibbonPopup::UndoHistory(_)), RibbonPopup::UndoHistory(_))
        | (Some(RibbonPopup::RedoHistory(_)), RibbonPopup::RedoHistory(_))
        | (Some(RibbonPopup::QatCustomize(_)), RibbonPopup::QatCustomize(_)) => true,
        _ => false,
    };
    if same_kind {
        state.active_ribbon_popup = None;
        state.ribbon_popup_just_opened = false;
        state.ribbon_popup_trigger_rect = None;
    } else {
        state.active_ribbon_popup = Some(popup);
        state.ribbon_popup_just_opened = true;
        state.ribbon_popup_trigger_rect = Some(trigger_rect);
        state.context_menu = None;
        state.filter_popup = None;
    }
}

/// Şerit açılır pencerelerini (Font seçici, Dolgu rengi, Yazı rengi, Kenarlık menüsü) çizer.
pub fn draw_ribbon_popups(ctx: &egui::Context, state: &mut AppState) {
    let Some(popup) = state.active_ribbon_popup else {
        return;
    };

    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.active_ribbon_popup = None;
        return;
    }

    let pal = state.palette();
    let screen = ctx.screen_rect();
    let mut close_now = false;

    let area_pos = match popup {
        RibbonPopup::FontPicker(p) => Pos2::new(p.x.min(screen.max.x - 270.0).max(8.0), p.y),
        RibbonPopup::FontSizeMenu(p) => Pos2::new(p.x.min(screen.max.x - 90.0).max(8.0), p.y),
        RibbonPopup::FillColor(p) | RibbonPopup::FontColor(p) => {
            Pos2::new(p.x.min(screen.max.x - 230.0).max(8.0), p.y)
        }
        RibbonPopup::BorderMenu(p) => Pos2::new(p.x.min(screen.max.x - 235.0).max(8.0), p.y),
        RibbonPopup::CellStyles(p) => Pos2::new(p.x.min(screen.max.x - 360.0).max(8.0), p.y),
        RibbonPopup::CondFormatMenu(p) => Pos2::new(p.x.min(screen.max.x - 250.0).max(8.0), p.y),
        RibbonPopup::RibbonOverflow(p) => Pos2::new(p.x.min(screen.max.x - 278.0).max(8.0), p.y),
        RibbonPopup::QuickFormulaMenu(p) => Pos2::new(p.x.min(screen.max.x - 240.0).max(8.0), p.y),
        RibbonPopup::UndoHistory(p) | RibbonPopup::RedoHistory(p) => {
            Pos2::new(p.x.min(screen.max.x - 255.0).max(8.0), p.y)
        }
        RibbonPopup::QatCustomize(p) => Pos2::new(p.x.min(screen.max.x - 255.0).max(8.0), p.y),
    };

    let area_resp = egui::Area::new(Id::new("ribbon_floating_popup"))
        .order(Order::Foreground)
        .fixed_pos(area_pos)
        .constrain_to(screen.shrink(6.0))
        .show(ctx, |ui| {
            Frame::new()
                .fill(pal.ribbon_card_bg)
                .stroke(Stroke::new(1.0_f32, pal.ribbon_border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(8))
                .shadow(egui::Shadow {
                    offset: [0, 6],
                    blur: 18,
                    spread: 0,
                    color: Color32::from_black_alpha(if pal.dark { 145 } else { 36 }),
                })
                .show(ui, |ui| match popup {
                    RibbonPopup::FontPicker(_) => {
                        close_now = draw_font_picker_body(ui, &pal, state);
                    }
                    RibbonPopup::FontSizeMenu(_) => {
                        close_now = draw_font_size_menu_body(ui, &pal, state);
                    }
                    RibbonPopup::FillColor(_) => {
                        close_now = draw_color_picker_body(ui, &pal, state, true);
                    }
                    RibbonPopup::FontColor(_) => {
                        close_now = draw_color_picker_body(ui, &pal, state, false);
                    }
                    RibbonPopup::BorderMenu(_) => {
                        close_now = draw_border_menu_body(ui, &pal, state);
                    }
                    RibbonPopup::CellStyles(_) => {
                        close_now = draw_cell_styles_body(ui, &pal, state);
                    }
                    RibbonPopup::CondFormatMenu(_) => {
                        close_now = draw_cond_format_menu_body(ui, &pal, state);
                    }
                    RibbonPopup::RibbonOverflow(_) => {
                        close_now = draw_ribbon_overflow_body(ui, &pal, state);
                    }
                    RibbonPopup::QuickFormulaMenu(_) => {
                        close_now = draw_quick_formula_menu_body(ui, &pal, state);
                    }
                    RibbonPopup::UndoHistory(_) => {
                        close_now = draw_undo_redo_history_body(ui, &pal, state, true);
                    }
                    RibbonPopup::RedoHistory(_) => {
                        close_now = draw_undo_redo_history_body(ui, &pal, state, false);
                    }
                    RibbonPopup::QatCustomize(_) => {
                        close_now = draw_qat_customize_body(ui, &pal, state);
                    }
                });
        });

    // Açıldığı karede kapanmasını önle; sonraki karede dış tıklamada kapat
    // (Kendi açma butonuna tekrar tıklandığında toggle_ribbon_popup kapatır!)
    if state.ribbon_popup_just_opened {
        state.ribbon_popup_just_opened = false;
    } else if !close_now {
        let trig = state.ribbon_popup_trigger_rect;
        let clicked_outside = ctx.input(|i| {
            if !i.pointer.any_pressed() {
                return false;
            }
            match i.pointer.interact_pos() {
                Some(pos) => {
                    let in_popup = area_resp.response.rect.contains(pos);
                    let in_trigger = trig.map(|r| r.contains(pos)).unwrap_or(false);
                    !in_popup && !in_trigger
                }
                None => false,
            }
        });
        if clicked_outside {
            close_now = true;
        }
    }

    if close_now {
        state.active_ribbon_popup = None;
        state.ribbon_popup_trigger_rect = None;
    }
}

fn draw_font_size_menu_body(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) -> bool {
    let mut picked = false;
    let cur = state.active_cell_style().font_size;
    ui.set_width(64.0);
    egui::ScrollArea::vertical()
        .id_salt("ribbon_font_size_popup_scroll")
        .max_height(240.0)
        .show(ui, |ui| {
            for &sz in FONT_SIZES {
                let active = cur == sz;
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(56.0, 22.0), Sense::click());
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if active {
                    ui.painter().rect_filled(rect, 3.0, pal.solid_accent_bg());
                } else if resp.hovered() {
                    ui.painter().rect_filled(rect, 3.0, pal.btn_hover_bg);
                }
                ui.painter().text(
                    Pos2::new(rect.min.x + 10.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    format!("{}", sz),
                    if active { bold_font(11.5) } else { regular_font(11.5) },
                    if active { Color32::WHITE } else { pal.text_primary },
                );
                if resp.clicked() {
                    state.apply_style_to_selection(|st| st.font_size = sz);
                    state.font_size_input = sz.to_string();
                    state.font_size_input_editing = false;
                    state.status_message = format!("Yazı boyutu {} pt yapıldı", sz);
                    picked = true;
                }
            }
        });
    picked
}

fn draw_cond_format_menu_body(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) -> bool {
    let mut close = false;
    ui.set_width(228.0);
    ui.label(
        egui::RichText::new("Koşullu Biçimlendirme")
            .font(bold_font(11.5))
            .color(pal.text_primary),
    );
    ui.add_space(4.0);

    let menu_item = |ui: &mut Ui, title: &str, subtitle: &str| -> bool {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(220.0, 34.0), Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            ui.painter().rect_filled(rect, 4.0, pal.btn_hover_bg);
        }
        ui.painter().text(
            Pos2::new(rect.min.x + 8.0, rect.min.y + 11.0),
            Align2::LEFT_CENTER,
            title,
            bold_font(11.2),
            pal.text_primary,
        );
        ui.painter().text(
            Pos2::new(rect.min.x + 8.0, rect.min.y + 24.5),
            Align2::LEFT_CENTER,
            subtitle,
            regular_font(9.6),
            pal.text_muted,
        );
        resp.clicked()
    };

    if menu_item(ui, "Mükerrerleri Renklendir (1 Tık)", "Seçili aralık/sütundaki tekrarları anında vurgula") {
        state.highlight_duplicates_in_selection();
        close = true;
    }
    if menu_item(ui, "Yeni Kural Ekle...", "Büyüktür, Küçüktür, Veri Çubuğu, Ölçek") {
        state.cond_fmt_dialog.kind_idx = 0;
        state.cond_fmt_dialog.open = true;
        close = true;
    }
    if menu_item(ui, "Formülle Kural Ekle...", "Özel formül (ör. =$C2>1000)") {
        state.open_cf_formula_dialog();
        close = true;
    }
    let rule_count = state.wb.active_sheet().cond_formats.len();
    if menu_item(
        ui,
        "Kuralları Yönet...",
        &format!("Öncelik sırala, düzenle, sil ({} kural)", rule_count),
    ) {
        state.open_cf_manager();
        close = true;
    }
    if rule_count > 0 {
        ui.separator();
        if menu_item(ui, "Tüm Kuralları Temizle", "Aktif sayfadaki kuralları kaldır") {
            let s_idx = state.wb.active_sheet;
            state.wb.sheets[s_idx].cond_formats.clear();
            state.wb.dirty = true;
            state.status_message = "Tüm koşullu biçimlendirme kuralları temizlendi".to_string();
            close = true;
        }
    }
    close
}

fn draw_font_picker_body(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) -> bool {
    let mut picked = false;
    let current_font = state.active_cell_style().font_name;

    ui.set_width(276.0);
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(format!(
                "Yazı Tipleri ({} kurulu)",
                state.fonts.family_names.len()
            ))
            .font(bold_font(11.5))
            .color(pal.text_primary),
        );
    });
    ui.add_space(4.0);

    ui.add(
        egui::TextEdit::singleline(&mut state.font_search_query)
            .hint_text("Font ara (Aptos, Calibri, Arial...)")
            .desired_width(264.0)
            .font(regular_font(12.0)),
    );
    ui.add_space(4.0);

    let q = state.font_search_query.trim().to_lowercase();
    let filtered: Vec<String> = state
        .fonts
        .family_names
        .iter()
        .filter(|name| q.is_empty() || name.to_lowercase().contains(&q))
        .cloned()
        .collect();

    let mut hovered_font: Option<String> = None;
    let mut load_budget: usize = 4;

    if filtered.is_empty() {
        ui.label(
            egui::RichText::new("Eşleşen font bulunamadı.")
                .font(regular_font(11.5))
                .color(pal.text_muted),
        );
    } else {
        egui::ScrollArea::vertical()
            .id_salt("ag_font_picker_scroll")
            .max_height(264.0)
            .auto_shrink([false, false])
            .show_rows(ui, 26.0, filtered.len(), |ui, range| {
                for idx in range {
                    let name = &filtered[idx];
                    let is_cur = name.eq_ignore_ascii_case(&current_font);
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(260.0, 25.0), Sense::click());
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        hovered_font = Some(name.clone());
                    }
                    if is_cur {
                        ui.painter()
                            .rect_filled(rect, CornerRadius::same(4), pal.btn_active_bg);
                        ui.painter().rect_stroke(
                            rect,
                            CornerRadius::same(4),
                            Stroke::new(1.0_f32, pal.excel_green_bright),
                            egui::StrokeKind::Inside,
                        );
                    } else if resp.hovered() {
                        ui.painter()
                            .rect_filled(rect, CornerRadius::same(4), pal.btn_hover_bg);
                    }
                    if is_cur {
                        let p = ui.painter();
                        let cx = rect.min.x + 12.0;
                        let cy = rect.center().y;
                        let ck = Stroke::new(1.7_f32, pal.excel_green_bright);
                        p.line_segment([Pos2::new(cx - 4.0, cy), Pos2::new(cx - 1.0, cy + 3.2)], ck);
                        p.line_segment([Pos2::new(cx - 1.0, cy + 3.2), Pos2::new(cx + 4.5, cy - 3.5)], ck);
                    }
                    let is_sym = crate::fonts::SystemFontManager::is_symbol_font(name);
                    let preview_fid = state
                        .fonts
                        .resolve_preview_font(name, 13.5, &mut load_budget);
                    let label_fid = if is_sym {
                        regular_font(12.0)
                    } else {
                        preview_fid.clone()
                    };
                    let left_pad = if is_cur { 24.0 } else { 10.0 };
                    let text_clip = Rect::from_min_max(
                        Pos2::new(rect.min.x + left_pad, rect.min.y),
                        Pos2::new(rect.max.x - 42.0, rect.max.y),
                    );
                    ui.painter()
                        .with_clip_rect(text_clip.intersect(ui.clip_rect()))
                        .text(
                        Pos2::new(rect.min.x + left_pad, rect.center().y.round()),
                        Align2::LEFT_CENTER,
                        name.clone(),
                        label_fid,
                        pal.text_primary,
                    );
                    ui.painter().text(
                        Pos2::new(rect.max.x - 8.0, rect.center().y.round()),
                        Align2::RIGHT_CENTER,
                        "Aa",
                        preview_fid,
                        pal.text_muted,
                    );
                    if resp.clicked() {
                        let chosen = name.clone();
                        state.apply_style_to_selection(|st| st.font_name = chosen.clone());
                        state.status_message = format!("Yazı tipi değiştirildi: {}", name);
                        picked = true;
                    }
                }
            });
    }
    // Alt canlı önizleme şeridi (üzerine gelinen veya seçili yazı tipi)
    let preview_name = hovered_font.as_deref().unwrap_or(&current_font);
    ui.add_space(5.0);
    let (pr, _) = ui.allocate_exact_size(Vec2::new(264.0, 46.0), Sense::hover());
    ui.painter()
        .rect_filled(pr, CornerRadius::same(5), pal.grid_bg);
    ui.painter().rect_stroke(
        pr,
        CornerRadius::same(5),
        Stroke::new(1.0_f32, pal.ribbon_border),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        Pos2::new(pr.min.x + 8.0, pr.min.y + 11.0),
        Align2::LEFT_CENTER,
        format!("Önizleme: {}", preview_name),
        regular_font(9.5),
        pal.text_muted,
    );
    let sample_fid = state
        .fonts
        .resolve_preview_font(preview_name, 14.5, &mut load_budget);
    ui.painter()
        .with_clip_rect(pr.shrink2(Vec2::new(6.0, 2.0)).intersect(ui.clip_rect()))
        .text(
            Pos2::new(pr.min.x + 8.0, pr.min.y + 30.0),
            Align2::LEFT_CENTER,
            "AaBbÇçĞğİıÖöŞşÜü 1.250,00 ₺",
            sample_fid,
            pal.text_primary,
        );
    picked
}

fn draw_color_picker_body(
    ui: &mut Ui,
    pal: &ExcelPalette,
    state: &mut AppState,
    is_fill: bool,
) -> bool {
    let mut picked = false;
    ui.set_width(210.0);

    let title = if is_fill {
        "Dolgu Rengi"
    } else {
        "Yazı Tipi Rengi"
    };
    ui.label(
        egui::RichText::new(title)
            .font(bold_font(11.5))
            .color(pal.text_primary),
    );
    ui.add_space(6.0);

    let swatch_sz = Vec2::splat(22.0);
    for row in OFFICE_COLOR_PALETTE {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            for &c in *row {
                let c32 = Color32::from_rgb(c.r, c.g, c.b);
                let (rect, resp) = ui.allocate_exact_size(swatch_sz, Sense::click());
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                ui.painter().rect_filled(rect, CornerRadius::same(3), c32);
                let border_col = if resp.hovered() {
                    pal.excel_green_bright
                } else {
                    Color32::from_gray(115)
                };
                let stroke_w = if resp.hovered() { 2.0_f32 } else { 1.0_f32 };
                ui.painter().rect_stroke(
                    rect,
                    CornerRadius::same(3),
                    Stroke::new(stroke_w, border_col),
                    egui::StrokeKind::Inside,
                );
                if resp.clicked() {
                    if is_fill {
                        state.last_fill_color = c;
                        state.apply_style_to_selection(|st| st.bg_color = Some(c));
                        state.status_message = "Hücre dolgu rengi uygulandı".to_string();
                    } else {
                        state.last_font_color = c;
                        state.apply_style_to_selection(|st| st.font_color = Some(c));
                        state.status_message = "Yazı tipi rengi uygulandı".to_string();
                    }
                    picked = true;
                }
            }
        });
        ui.add_space(2.0);
    }

    ui.add_space(4.0);
    ui.separator();
    ui.add_space(4.0);

    let clear_label = if is_fill {
        "Dolgu Yok (Temizle)"
    } else {
        "Otomatik Renk"
    };
    if popup_action_row(ui, pal, clear_label, 206.0).clicked() {
        if is_fill {
            state.apply_style_to_selection(|st| st.bg_color = None);
            state.status_message = "Hücre dolgusu temizlendi".to_string();
        } else {
            state.apply_style_to_selection(|st| st.font_color = None);
            state.status_message = "Yazı rengi otomatik yapıldı".to_string();
        }
        picked = true;
    }

    picked
}

fn draw_border_menu_body(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) -> bool {
    let mut picked = false;
    ui.set_width(214.0);
    ui.label(
        egui::RichText::new("Kenarlık Seçenekleri")
            .font(bold_font(11.5))
            .color(pal.text_primary),
    );
    ui.add_space(4.0);

    let col = state.last_border_color;
    let items: [(&str, u8); 9] = [
        ("Tüm Kenarlıklar", 0),
        ("Dış Kenarlıklar", 1),
        ("Kalın Dış Kenarlık", 2),
        ("Alt Kenarlık", 3),
        ("Üst Kenarlık", 4),
        ("Sol Kenarlık", 5),
        ("Sağ Kenarlık", 6),
        ("Çift Alt Kenarlık", 7),
        ("Kenarlık Yok (Temizle)", 8),
    ];

    for (label, id) in items {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(210.0, 26.0), Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            ui.painter()
                .rect_filled(rect, CornerRadius::same(4), pal.btn_hover_bg);
        }
        let icon_r = Rect::from_center_size(Pos2::new(rect.min.x + 15.0, rect.center().y), Vec2::splat(13.0));
        let muted = Stroke::new(0.8_f32, pal.ribbon_border);
        let active = Stroke::new(if id == 2 { 2.0_f32 } else { 1.4_f32 }, pal.text_primary);
        let p = ui.painter();
        p.rect_stroke(icon_r, 0.0, muted, egui::StrokeKind::Inside);
        match id {
            0 => {
                p.rect_stroke(icon_r, 0.0, active, egui::StrokeKind::Inside);
                p.line_segment([Pos2::new(icon_r.center().x, icon_r.min.y), Pos2::new(icon_r.center().x, icon_r.max.y)], active);
                p.line_segment([Pos2::new(icon_r.min.x, icon_r.center().y), Pos2::new(icon_r.max.x, icon_r.center().y)], active);
            }
            1 | 2 => {
                p.rect_stroke(icon_r, 0.0, active, egui::StrokeKind::Inside);
            }
            3 => { p.line_segment([icon_r.left_bottom(), icon_r.right_bottom()], active); }
            4 => { p.line_segment([icon_r.left_top(), icon_r.right_top()], active); }
            5 => { p.line_segment([icon_r.left_top(), icon_r.left_bottom()], active); }
            6 => { p.line_segment([icon_r.right_top(), icon_r.right_bottom()], active); }
            7 => {
                p.line_segment([icon_r.left_bottom(), icon_r.right_bottom()], Stroke::new(1.1_f32, pal.text_primary));
                p.line_segment(
                    [Pos2::new(icon_r.min.x, icon_r.max.y - 2.6), Pos2::new(icon_r.max.x, icon_r.max.y - 2.6)],
                    Stroke::new(1.1_f32, pal.text_primary),
                );
            }
            _ => {
                let xst = Stroke::new(1.3_f32, Color32::from_rgb(220, 82, 82));
                p.line_segment([icon_r.min + Vec2::splat(2.5), icon_r.max - Vec2::splat(2.5)], xst);
                p.line_segment(
                    [Pos2::new(icon_r.max.x - 2.5, icon_r.min.y + 2.5), Pos2::new(icon_r.min.x + 2.5, icon_r.max.y - 2.5)],
                    xst,
                );
            }
        }
        p.text(
            Pos2::new(rect.min.x + 30.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            regular_font(11.5),
            pal.text_primary,
        );
        if resp.clicked() {
            match id {
                0 => state.apply_style_to_selection(|st| {
                    st.borders = CellBorders::all(BorderLine::Thin, col);
                }),
                1 => state.apply_outside_border(BorderLine::Thin, col),
                2 => state.apply_outside_border(BorderLine::Thick, col),
                3 => state.apply_style_to_selection(|st| {
                    st.borders.bottom = BorderLine::Thin;
                    st.borders.color = col;
                }),
                4 => state.apply_style_to_selection(|st| {
                    st.borders.top = BorderLine::Thin;
                    st.borders.color = col;
                }),
                5 => state.apply_style_to_selection(|st| {
                    st.borders.left = BorderLine::Thin;
                    st.borders.color = col;
                }),
                6 => state.apply_style_to_selection(|st| {
                    st.borders.right = BorderLine::Thin;
                    st.borders.color = col;
                }),
                7 => state.apply_style_to_selection(|st| {
                    st.borders.bottom = BorderLine::Double;
                    st.borders.color = col;
                }),
                _ => state.apply_style_to_selection(|st| {
                    st.borders = CellBorders::default();
                }),
            }
            state.status_message = format!("Kenarlık uygulandı: {}", label.trim());
            picked = true;
        }
    }

    ui.add_space(4.0);
    ui.separator();
    ui.add_space(4.0);
    ui.label(
        egui::RichText::new("Kenarlık Çizgi Rengi")
            .font(regular_font(10.5))
            .color(pal.text_muted),
    );
    ui.add_space(3.0);

    let border_colors: [(Option<ColorRgb>, Color32, &str); 8] = [
        (None, pal.icon_stroke, "Otomatik"),
        (Some(ColorRgb::new(0, 0, 0)), Color32::BLACK, "Siyah"),
        (Some(ColorRgb::new(255, 255, 255)), Color32::WHITE, "Beyaz"),
        (
            Some(ColorRgb::new(128, 128, 128)),
            Color32::from_rgb(128, 128, 128),
            "Gri",
        ),
        (
            Some(ColorRgb::new(33, 115, 70)),
            Color32::from_rgb(33, 115, 70),
            "Anvil Yeşili",
        ),
        (
            Some(ColorRgb::new(0, 112, 192)),
            Color32::from_rgb(0, 112, 192),
            "Mavi",
        ),
        (
            Some(ColorRgb::new(192, 0, 0)),
            Color32::from_rgb(192, 0, 0),
            "Kırmızı",
        ),
        (
            Some(ColorRgb::new(237, 125, 49)),
            Color32::from_rgb(237, 125, 49),
            "Turuncu",
        ),
    ];

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
        for (opt_rgb, preview, tip) in border_colors {
            let selected = state.last_border_color == opt_rgb;
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            ui.painter()
                .rect_filled(rect, CornerRadius::same(3), preview);
            let stroke_col = if selected || resp.hovered() {
                pal.excel_green_bright
            } else {
                Color32::from_gray(115)
            };
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(3),
                Stroke::new(if selected { 2.0_f32 } else { 1.0_f32 }, stroke_col),
                egui::StrokeKind::Inside,
            );
            if resp.on_hover_text(tip).clicked() {
                state.last_border_color = opt_rgb;
                state.apply_style_to_selection(|st| {
                    if st.borders.any() {
                        st.borders.color = opt_rgb;
                    }
                });
                state.status_message = format!("Kenarlık rengi: {}", tip);
            }
        }
    });

    picked
}

fn draw_cell_styles_body(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) -> bool {
    let mut picked = false;
    let presets = AppState::named_cell_styles();
    ui.set_width(336.0);
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("Hücre Stilleri Galerisi")
                .font(bold_font(12.0))
                .color(pal.text_primary),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                egui::RichText::new("12 hazır stil")
                    .font(regular_font(10.5))
                    .color(pal.text_muted),
            );
        });
    });
    ui.add_space(6.0);

    let card_sz = Vec2::new(106.0, 34.0);
    for row_chunk in presets.chunks(3) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for preset in row_chunk {
                let (rect, resp) = ui.allocate_exact_size(card_sz, Sense::click());
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let p = ui.painter();
                let bg = preset
                    .style
                    .bg_color
                    .map(|c| Color32::from_rgb(c.r, c.g, c.b))
                    .unwrap_or(pal.input_bg);
                let mut fg = preset
                    .style
                    .font_color
                    .map(|c| Color32::from_rgb(c.r, c.g, c.b))
                    .unwrap_or(pal.text_primary);
                if preset.style.bg_color.is_none() && pal.dark {
                    let lum =
                        0.299 * fg.r() as f32 + 0.587 * fg.g() as f32 + 0.114 * fg.b() as f32;
                    if lum < 120.0 {
                        let target = Color32::from_rgb(226, 238, 255);
                        let t = 0.58_f32;
                        fg = Color32::from_rgb(
                            (fg.r() as f32 * (1.0 - t) + target.r() as f32 * t).round() as u8,
                            (fg.g() as f32 * (1.0 - t) + target.g() as f32 * t).round() as u8,
                            (fg.b() as f32 * (1.0 - t) + target.b() as f32 * t).round() as u8,
                        );
                    }
                }
                p.rect_filled(rect, CornerRadius::same(5), bg);

                // Önizleme kenarlıkları (Başlık 1-3 alt çizgi, Toplam üst+çift alt, Not/Giriş çerçeve)
                let bcol = preset
                    .style
                    .borders
                    .color
                    .map(|c| Color32::from_rgb(c.r, c.g, c.b))
                    .unwrap_or(pal.ribbon_border);
                if preset.style.borders.top.is_visible() {
                    p.line_segment(
                        [Pos2::new(rect.min.x + 4.0, rect.min.y + 3.0), Pos2::new(rect.max.x - 4.0, rect.min.y + 3.0)],
                        Stroke::new(1.0_f32, bcol),
                    );
                }
                match preset.style.borders.bottom {
                    BorderLine::None => {}
                    BorderLine::Thin => {
                        p.line_segment(
                            [Pos2::new(rect.min.x + 4.0, rect.max.y - 3.0), Pos2::new(rect.max.x - 4.0, rect.max.y - 3.0)],
                            Stroke::new(1.2_f32, bcol),
                        );
                    }
                    BorderLine::Medium => {
                        p.line_segment(
                            [Pos2::new(rect.min.x + 4.0, rect.max.y - 3.0), Pos2::new(rect.max.x - 4.0, rect.max.y - 3.0)],
                            Stroke::new(2.0_f32, bcol),
                        );
                    }
                    BorderLine::Thick => {
                        p.line_segment(
                            [Pos2::new(rect.min.x + 4.0, rect.max.y - 3.5), Pos2::new(rect.max.x - 4.0, rect.max.y - 3.5)],
                            Stroke::new(2.6_f32, bcol),
                        );
                    }
                    BorderLine::Double => {
                        p.line_segment(
                            [Pos2::new(rect.min.x + 4.0, rect.max.y - 5.0), Pos2::new(rect.max.x - 4.0, rect.max.y - 5.0)],
                            Stroke::new(1.0_f32, bcol),
                        );
                        p.line_segment(
                            [Pos2::new(rect.min.x + 4.0, rect.max.y - 2.5), Pos2::new(rect.max.x - 4.0, rect.max.y - 2.5)],
                            Stroke::new(1.0_f32, bcol),
                        );
                    }
                }

                let frame_stroke = if resp.hovered() {
                    Stroke::new(1.8_f32, pal.excel_green_bright)
                } else if preset.style.borders.left.is_visible() {
                    Stroke::new(1.0_f32, bcol)
                } else {
                    Stroke::new(1.0_f32, pal.ribbon_border)
                };
                p.rect_stroke(rect, CornerRadius::same(5), frame_stroke, egui::StrokeKind::Inside);

                let fsize = (preset.style.font_size as f32).clamp(11.0, 13.5);
                let fid = if preset.style.bold {
                    bold_font(fsize)
                } else {
                    regular_font(fsize)
                };
                p.text(
                    Pos2::new(rect.center().x.round(), rect.center().y.round()),
                    Align2::CENTER_CENTER,
                    preset.name,
                    fid,
                    fg,
                );

                if resp.clicked() {
                    state.apply_named_cell_style(preset.name);
                    picked = true;
                }
            }
        });
        ui.add_space(4.0);
    }

    // v9.5.0: Kayıtlı Özel Hücre Stilleri & Muhasebe Sayı Biçimi Kütüphanesi (settings.json)
    ui.add_space(4.0);
    ui.separator();
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("Kayıtlı Stillerim (Kalıcı)")
                .font(bold_font(11.5))
                .color(pal.text_primary),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                egui::RichText::new(format!("{} / 24", state.settings.saved_cell_styles.len()))
                    .font(regular_font(10.0))
                    .color(pal.text_muted),
            );
        });
    });
    ui.add_space(4.0);

    let saved_clone = state.settings.saved_cell_styles.clone();
    let mut apply_saved_idx: Option<usize> = None;
    let mut del_saved_idx: Option<usize> = None;
    if saved_clone.is_empty() {
        ui.label(
            egui::RichText::new(
                "Henüz kayıtlı stil yok — aktif hücreyi aşağıdan kaydedip tüm kitaplarda kullanın.",
            )
            .font(regular_font(10.5))
            .color(pal.text_muted),
        );
    } else {
        egui::ScrollArea::vertical()
            .id_salt("saved_cell_styles_scroll")
            .min_scrolled_height(0.0)
            .max_height(132.0)
            .show(ui, |ui| {
                for (idx, preset) in saved_clone.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let row_w = (ui.available_width() - 26.0).max(160.0);
                        let (r, resp) =
                            ui.allocate_exact_size(Vec2::new(row_w, 26.0), Sense::click());
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        let bg = preset
                            .style
                            .bg_color
                            .map(|c| Color32::from_rgb(c.r, c.g, c.b))
                            .unwrap_or(pal.input_bg);
                        let fg = preset
                            .style
                            .font_color
                            .map(|c| Color32::from_rgb(c.r, c.g, c.b))
                            .unwrap_or(pal.text_primary);
                        let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
                        p.rect_filled(r, CornerRadius::same(4), bg);
                        p.rect_stroke(
                            r,
                            CornerRadius::same(4),
                            Stroke::new(
                                if resp.hovered() { 1.5_f32 } else { 1.0_f32 },
                                if resp.hovered() {
                                    pal.excel_green_bright
                                } else {
                                    pal.ribbon_border
                                },
                            ),
                            egui::StrokeKind::Inside,
                        );
                        let name_clip = Rect::from_min_max(
                            Pos2::new(r.min.x + 6.0, r.min.y),
                            Pos2::new((r.max.x - 68.0).max(r.min.x + 20.0), r.max.y),
                        );
                        ui.painter()
                            .with_clip_rect(name_clip.intersect(ui.clip_rect()))
                            .text(
                                Pos2::new(r.min.x + 8.0, r.center().y),
                                Align2::LEFT_CENTER,
                                &preset.name,
                                if preset.style.bold {
                                    bold_font(11.0)
                                } else {
                                    regular_font(11.0)
                                },
                                fg,
                            );
                        let fmt_lbl = match &preset.style.num_fmt {
                            NumberFormat::General => "Genel",
                            NumberFormat::Integer => "Tam Sayı",
                            NumberFormat::Decimal2 => "0,00",
                            NumberFormat::Percent => "Yüzde %",
                            NumberFormat::CurrencyTry => "Para ₺",
                            NumberFormat::CurrencyUsd => "Para $",
                            NumberFormat::DateTr => "Tarih TR",
                            NumberFormat::DateIso => "Tarih ISO",
                            NumberFormat::Custom(_) => "Özel Biçim",
                        };
                        let fmt_clip = Rect::from_min_max(
                            Pos2::new((r.max.x - 66.0).max(r.min.x), r.min.y),
                            r.max,
                        );
                        ui.painter()
                            .with_clip_rect(fmt_clip.intersect(ui.clip_rect()))
                            .text(
                                Pos2::new(r.max.x - 6.0, r.center().y),
                                Align2::RIGHT_CENTER,
                                fmt_lbl,
                                regular_font(9.5),
                                pal.text_muted,
                            );
                        if resp.clicked() {
                            apply_saved_idx = Some(idx);
                        }
                        let (dr, dresp) =
                            ui.allocate_exact_size(Vec2::new(22.0, 26.0), Sense::click());
                        if dresp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            ui.painter()
                                .with_clip_rect(dr.intersect(ui.clip_rect()))
                                .rect_filled(dr, CornerRadius::same(4), pal.btn_hover_bg);
                        }
                        ui.painter()
                            .with_clip_rect(dr.intersect(ui.clip_rect()))
                            .text(
                                dr.center(),
                                Align2::CENTER_CENTER,
                                "×",
                                bold_font(12.0),
                                pal.danger_red,
                            );
                        if dresp.on_hover_text("Kayıtlı stili sil").clicked() {
                            del_saved_idx = Some(idx);
                        }
                    });
                    ui.add_space(3.0);
                }
            });
    }
    if let Some(idx) = apply_saved_idx {
        state.apply_saved_cell_style(idx);
        picked = true;
    } else if let Some(idx) = del_saved_idx {
        state.delete_saved_cell_style(idx);
    }

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let te = ui.add(
            egui::TextEdit::singleline(&mut state.saved_style_name_input)
                .hint_text("Aktif hücre stili adı (ör. KDV Tutarı)")
                .desired_width(238.0),
        );
        let save_btn = ui.add(
            egui::Button::new(
                egui::RichText::new("Kaydet")
                    .font(bold_font(11.0))
                    .color(Color32::WHITE),
            )
            .fill(pal.solid_accent_bg())
            .corner_radius(CornerRadius::same(5))
            .min_size(Vec2::new(72.0, 24.0)),
        );
        if save_btn.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let enter_save = te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if save_btn.clicked() || enter_save {
            let nm = state.saved_style_name_input.clone();
            match state.save_active_cell_as_style_preset(&nm) {
                Ok(_) => state.saved_style_name_input.clear(),
                Err(e) => state.status_message = e,
            }
        }
    });

    picked
}

fn qat_action_icon_and_tip(id: &str) -> (Icon, &'static str) {
    match id {
        "auto_sum" => (Icon::AutoSum, "Otomatik Toplam (Alt+=)"),
        "average" => (Icon::FunctionFx, "Hızlı Ortalama"),
        "format_painter" => (Icon::FormatPainter, "Biçim Boyacısı"),
        "format_cells" => (Icon::BorderGrid, "Hücreleri Biçimlendir (Ctrl+1)"),
        "sort_asc" => (Icon::SortAsc, "Sırala A→Z"),
        "autofilter" => (Icon::Filter, "Otomatik Filtre (Ctrl+Shift+L)"),
        "formula_guard" => (Icon::DataValidation, "Formül Koruması (Aç/Kapat)"),
        "compare_sheets" => (Icon::TableSheet, "Tablo Karşılaştır"),
        "vat_tevkifat" => (Icon::Percent, "KDV & Tevkifat Hesaplayıcı"),
        "export_pdf" => (Icon::Export, "PDF Dışa Aktar"),
        "recalc_now" => (Icon::UpdateSync, "Şimdi Hesapla (F9)"),
        _ => (Icon::SettingsGear, "Hızlı Erişim"),
    }
}

/// Çoklu Geri Al / Yinele geçmiş açılır listesi (en fazla 20 işlem; `k`. satıra gelince `1..=k` vurgulanır!).
fn draw_undo_redo_history_body(
    ui: &mut Ui,
    pal: &ExcelPalette,
    state: &mut AppState,
    is_undo: bool,
) -> bool {
    let mut close = false;
    ui.set_width(236.0);
    let labels = if is_undo {
        state.wb.undo_stack.undo_labels(20)
    } else {
        state.wb.undo_stack.redo_labels(20)
    };
    let heading = if is_undo {
        "Geri Alma Geçmişi"
    } else {
        "Yineleme Geçmişi"
    };
    ui.label(
        egui::RichText::new(heading)
            .font(bold_font(11.5))
            .color(pal.text_primary),
    );
    ui.add_space(4.0);
    if labels.is_empty() {
        ui.label(
            egui::RichText::new("Geçmiş boş")
                .font(regular_font(11.0))
                .color(pal.text_muted),
        );
        return false;
    }

    let hover_id = ui.id().with(if is_undo { "undo_hist_hover" } else { "redo_hist_hover" });
    let prev_hover: usize = ui.ctx().data(|d| d.get_temp(hover_id).unwrap_or(0));
    let mut new_hover = 0usize;
    let mut clicked_steps = 0usize;

    egui::ScrollArea::vertical()
        .id_salt(if is_undo { "undo_hist_scroll" } else { "redo_hist_scroll" })
        .max_height(260.0)
        .show(ui, |ui| {
            for (i, lbl) in labels.iter().enumerate() {
                let step = i + 1;
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(224.0, 23.0), Sense::click());
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    new_hover = step;
                }
                let highlighted = prev_hover > 0 && step <= prev_hover;
                if highlighted {
                    ui.painter().rect_filled(rect, 4.0, pal.btn_active_bg);
                }
                let row_fg = if highlighted {
                    if pal.dark {
                        pal.excel_green_bright
                    } else {
                        pal.solid_accent_bg()
                    }
                } else {
                    pal.text_primary
                };
                ui.painter()
                    .with_clip_rect(rect.shrink2(Vec2::new(4.0, 0.0)).intersect(ui.clip_rect()))
                    .text(
                        Pos2::new(rect.min.x + 8.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        format!("{}. {}", step, lbl),
                        if highlighted { bold_font(11.0) } else { regular_font(11.0) },
                        row_fg,
                    );
                if resp.clicked() {
                    clicked_steps = step;
                }
            }
        });

    ui.ctx().data_mut(|d| d.insert_temp(hover_id, new_hover));
    ui.separator();
    let footer = if new_hover > 0 {
        if is_undo {
            format!("{} adımı geri al", new_hover)
        } else {
            format!("{} adımı yinele", new_hover)
        }
    } else if is_undo {
        format!("Toplam {} geri alınabilir işlem", state.wb.undo_stack.undo_len())
    } else {
        format!("Toplam {} yinelenebilir işlem", state.wb.undo_stack.redo_len())
    };
    let footer_accent = if pal.dark {
        pal.excel_green_bright
    } else {
        pal.solid_accent_bg()
    };
    ui.label(
        egui::RichText::new(footer)
            .font(bold_font(10.5))
            .color(if new_hover > 0 { footer_accent } else { pal.text_muted }),
    );

    if clicked_steps > 0 {
        if is_undo {
            state.perform_undo_steps(clicked_steps);
        } else {
            state.perform_redo_steps(clicked_steps);
        }
        ui.ctx().data_mut(|d| d.insert_temp(hover_id, 0usize));
        close = true;
    }
    close
}

/// Hızlı Erişim Araç Çubuğu (QAT) özelleştirme açılır menüsü.
fn draw_qat_customize_body(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) -> bool {
    ui.set_width(236.0);
    ui.label(
        egui::RichText::new("Hızlı Erişim Özelleştir")
            .font(bold_font(11.5))
            .color(pal.text_primary),
    );
    ui.label(
        egui::RichText::new("Üst başlık çubuğuna sabitlemek istediğiniz kısayolları seçin:")
            .font(regular_font(10.0))
            .color(pal.text_muted),
    );
    ui.add_space(4.0);
    let mut toggle_id: Option<&'static str> = None;
    for &(id, label) in crate::state::QAT_CATALOG {
        let mut pinned = state.settings.pinned_qat_actions.iter().any(|x| x == id);
        if ui.checkbox(&mut pinned, label).changed() {
            toggle_id = Some(id);
        }
    }
    if let Some(id) = toggle_id {
        state.toggle_qat_pin(id);
    }
    false
}

fn draw_quick_formula_menu_body(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) -> bool {
    let mut close = false;
    let w = 224.0_f32;
    ui.set_width(w);
    ui.label(
        egui::RichText::new("Hızlı İşlevler")
            .font(bold_font(11.5))
            .color(pal.text_primary),
    );
    ui.add_space(4.0);
    for (label, mode) in [
        ("Otomatik Toplam (TOPLA)", "SUM"),
        ("Ortalama (ORTALAMA)", "AVG"),
        ("Sayıları Say (BAĞ_DEĞ_SAY)", "COUNT"),
        ("En Büyük Değer (MAK)", "MAX"),
        ("En Küçük Değer (MİN)", "MIN"),
    ] {
        if popup_action_row(ui, pal, label, w).clicked() {
            state.insert_quick_aggregate(mode);
            close = true;
        }
    }
    ui.add_space(2.0);
    ui.separator();
    ui.add_space(2.0);
    if popup_action_row(ui, pal, "İşlev Ekle (fx)...", w).clicked() {
        state.fx_dialog_open = true;
        close = true;
    }
    close
}

fn draw_ribbon_overflow_body(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) -> bool {
    let mut close = false;
    let start = state.ribbon_overflow_home_start;
    let w = 252.0;
    ui.set_width(w);
    ui.label(
        egui::RichText::new("Diğer Şerit Komutları")
            .font(bold_font(11.5))
            .color(pal.text_primary),
    );
    ui.add_space(4.0);

    egui::ScrollArea::vertical()
        .id_salt("ribbon_overflow_menu_scroll")
        .max_height(360.0)
        .show(ui, |ui| {
            if start <= 4 {
                ui.label(
                    egui::RichText::new("Stiller")
                        .font(bold_font(10.5))
                        .color(pal.text_muted),
                );
                if popup_action_row(ui, pal, "Koşullu Biçimlendirme (Yeni Kural)...", w).clicked() {
                    state.cond_fmt_dialog.kind_idx = 0;
                    state.cond_fmt_dialog.open = true;
                    close = true;
                }
                if popup_action_row(ui, pal, "Formülle Koşullu Biçim Ekle...", w).clicked() {
                    state.open_cf_formula_dialog();
                    close = true;
                }
                if popup_action_row(ui, pal, "Koşullu Biçim Kurallarını Yönet...", w).clicked() {
                    state.open_cf_manager();
                    close = true;
                }
                if popup_action_row(ui, pal, "Tablo Olarak Biçimlendir...", w).clicked() {
                    state.table_format_dialog.open = true;
                    close = true;
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    if style_preset_chip(
                        ui,
                        pal,
                        "Normal",
                        pal.input_bg,
                        pal.text_primary,
                        false,
                        56.0,
                    )
                    .clicked()
                    {
                        state.apply_style_to_selection(|st| *st = CellStyle::default());
                        close = true;
                    }
                    if style_preset_chip(
                        ui,
                        pal,
                        "Başlık",
                        Color32::from_rgb(33, 115, 70),
                        Color32::WHITE,
                        true,
                        56.0,
                    )
                    .clicked()
                    {
                        state.apply_style_to_selection(|st| {
                            st.bold = true;
                            st.bg_color = Some(ColorRgb::new(33, 115, 70));
                            st.font_color = Some(ColorRgb::new(255, 255, 255));
                            st.borders.bottom = BorderLine::Medium;
                        });
                        close = true;
                    }
                    if style_preset_chip(
                        ui,
                        pal,
                        "İyi",
                        Color32::from_rgb(198, 239, 206),
                        Color32::from_rgb(0, 97, 0),
                        false,
                        56.0,
                    )
                    .clicked()
                    {
                        state.apply_style_to_selection(|st| {
                            st.bg_color = Some(ColorRgb::new(198, 239, 206));
                            st.font_color = Some(ColorRgb::new(0, 97, 0));
                        });
                        close = true;
                    }
                    if style_preset_chip(
                        ui,
                        pal,
                        "Kötü",
                        Color32::from_rgb(255, 199, 206),
                        Color32::from_rgb(156, 0, 6),
                        false,
                        56.0,
                    )
                    .clicked()
                    {
                        state.apply_style_to_selection(|st| {
                            st.bg_color = Some(ColorRgb::new(255, 199, 206));
                            st.font_color = Some(ColorRgb::new(156, 0, 6));
                        });
                        close = true;
                    }
                });
                ui.add_space(4.0);
                ui.separator();
            }

            if start <= 5 {
                ui.label(
                    egui::RichText::new("Hücreler")
                        .font(bold_font(10.5))
                        .color(pal.text_muted),
                );
                if popup_action_row(ui, pal, "Satır Ekle", w).clicked() {
                    insert_row_above_selection(state);
                    close = true;
                }
                if popup_action_row(ui, pal, "Satır Sil (Ctrl+-)", w).clicked() {
                    state.delete_selected_rows();
                    close = true;
                }
                if popup_action_row(ui, pal, "Sütun Ekle", w).clicked() {
                    let col = state.selection.anchor.col;
                    state.insert_cols_at(col, 1);
                    close = true;
                }
                if popup_action_row(ui, pal, "Sütun Sil", w).clicked() {
                    let col = state.selection.anchor.col;
                    state.delete_cols_range(col, col);
                    close = true;
                }
                if popup_action_row(ui, pal, "Sütun Genişliğini Sığdır", w).clicked() {
                    auto_fit_selected_columns(state);
                    close = true;
                }
                if popup_action_row(ui, pal, "Hücre İçeriğini Temizle (Del)", w).clicked() {
                    state.clear_selected_cells();
                    close = true;
                }
                ui.add_space(4.0);
                ui.separator();
            }

            if start <= 6 {
                ui.label(
                    egui::RichText::new("Düzenleme")
                        .font(bold_font(10.5))
                        .color(pal.text_muted),
                );
                let s_idx = state.wb.active_sheet;
                let has_rules = state.wb.active_sheet().filter.has_active_rules();
                if popup_action_row(ui, pal, "Σ Otomatik Toplam (Alt+=)", w).clicked() {
                    state.insert_quick_aggregate("SUM");
                    close = true;
                }
                if popup_action_row(ui, pal, "Ortalama (ORTALAMA)", w).clicked() {
                    state.insert_quick_aggregate("AVG");
                    close = true;
                }
                if popup_action_row(ui, pal, "Sayıları Say (BAĞ_DEĞ_SAY)", w).clicked() {
                    state.insert_quick_aggregate("COUNT");
                    close = true;
                }
                if popup_action_row(ui, pal, "En Büyük / En Küçük (MAK / MİN)", w).clicked() {
                    state.insert_quick_aggregate("MAX");
                    close = true;
                }
                if popup_action_row(ui, pal, "İşlev Ekle (fx)...", w).clicked() {
                    state.fx_dialog_open = true;
                    close = true;
                }
                ui.separator();
                if popup_action_row(ui, pal, "Sırala ve Filtre (Ctrl+Shift+L)", w).clicked() {
                    state.wb.toggle_autofilter(s_idx);
                    close = true;
                }
                if has_rules
                    && popup_action_row(ui, pal, "Filtrelenen Satırları Sil...", w).clicked()
                {
                    state.confirm_delete_filtered_open = true;
                    close = true;
                }
                if popup_action_row(ui, pal, "Bul ve Değiştir (Ctrl+F / Ctrl+H)", w).clicked() {
                    state.find_dialog.open = true;
                    state.find_dialog.replace_mode = true;
                    close = true;
                }
            }
        });

    close
}

fn popup_action_row(ui: &mut Ui, pal: &ExcelPalette, label: &str, width: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 24.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        paint_hover_plate(ui.painter(), rect, pal, 4);
    }
    ui.painter().text(
        Pos2::new(rect.min.x + 8.0, rect.center().y.round()),
        Align2::LEFT_CENTER,
        label,
        regular_font(12.0),
        pal.text_primary,
    );
    resp
}

// ======================= YARDIMCI BİLEŞENLER =======================

fn hover_border_color(pal: &ExcelPalette) -> Color32 {
    pal.ribbon_border
}

/// Linear / Bento hover kapsülü: yumuşak arka plan + 1px hairline çerçeve.
fn paint_hover_plate(painter: &egui::Painter, rect: Rect, pal: &ExcelPalette, radius: u8) {
    painter.rect_filled(rect, CornerRadius::same(radius), pal.btn_hover_bg);
    painter.rect_stroke(
        rect,
        CornerRadius::same(radius),
        Stroke::new(1.0_f32, hover_border_color(pal)),
        egui::StrokeKind::Inside,
    );
}

/// Zümrüt aktif araç kapsülü: %15 accent dolgu + %52 accent 1px hairline kenarlık.
fn paint_active_plate(painter: &egui::Painter, rect: Rect, pal: &ExcelPalette, radius: u8) {
    painter.rect_filled(rect, CornerRadius::same(radius), pal.btn_active_bg);
    painter.rect_stroke(
        rect,
        CornerRadius::same(radius),
        Stroke::new(1.0_f32, pal.btn_active_border),
        egui::StrokeKind::Inside,
    );
}

fn measure_text_width(ui: &Ui, text: &str, font: egui::FontId) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    ui.painter()
        .layout_no_wrap(text.to_string(), font, Color32::WHITE)
        .size()
        .x
}

fn draw_tab_button(
    ui: &mut Ui,
    pal: &ExcelPalette,
    is_file: bool,
    selected: bool,
    label: &str,
) -> Response {
    let font = if selected || is_file {
        bold_font(12.0)
    } else {
        regular_font(12.0)
    };
    let text_w = measure_text_width(ui, label, font.clone()) + 20.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(text_w.max(48.0), 28.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter();
    let light_title_bg = !pal.dark && pal.title_bg.r() > 200 && pal.title_bg.g() > 200;

    if is_file {
        // "Dosya" sekmesi: aktifken canlı zümrüt hap, pasifken zümrüt tonlu Bento hapı
        let pill_rnd = CornerRadius::same(7);
        if selected {
            let solid = pal.solid_accent_bg();
            painter.rect_filled(rect, pill_rnd, solid);
            painter.rect_stroke(
                rect,
                pill_rnd,
                Stroke::new(1.0_f32, pal.excel_green_bright),
                egui::StrokeKind::Inside,
            );
        } else {
            let fill = if resp.hovered() {
                Color32::from_rgba_unmultiplied(
                    pal.excel_green_bright.r(),
                    pal.excel_green_bright.g(),
                    pal.excel_green_bright.b(),
                    58,
                )
            } else {
                pal.btn_active_bg
            };
            painter.rect_filled(rect, pill_rnd, fill);
            painter.rect_stroke(
                rect,
                pill_rnd,
                Stroke::new(1.0_f32, pal.btn_active_border),
                egui::StrokeKind::Inside,
            );
        }
    } else if selected {
        // Aktif içerik sekmesi: yükseltilmiş Bento sekme kartı + 2px zümrüt alt gösterge
        let tab_rnd = CornerRadius::same(7);
        painter.rect_filled(rect, tab_rnd, pal.ribbon_card_bg);
        painter.rect_stroke(
            rect,
            tab_rnd,
            Stroke::new(1.0_f32, pal.ribbon_border),
            egui::StrokeKind::Inside,
        );
    } else if resp.hovered() {
        let hover_bg = if pal.dark || light_title_bg {
            pal.btn_hover_bg
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 34)
        };
        painter.rect_filled(rect, CornerRadius::same(6), hover_bg);
    }

    let text_col = if is_file {
        if selected {
            Color32::WHITE
        } else if pal.dark || light_title_bg {
            pal.excel_green_bright
        } else {
            Color32::WHITE
        }
    } else if selected {
        pal.text_primary
    } else if pal.dark || light_title_bg {
        pal.text_muted
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 210)
    };

    painter.text(
        Pos2::new(rect.center().x.round(), rect.center().y.round()),
        Align2::CENTER_CENTER,
        label,
        font,
        text_col,
    );

    if selected && !is_file {
        let line_col = if pal.dark || light_title_bg {
            pal.excel_green_bright
        } else {
            Color32::WHITE
        };
        let pill = Rect::from_min_max(
            Pos2::new(rect.min.x + 10.0, rect.max.y - 2.5),
            Pos2::new(rect.max.x - 10.0, rect.max.y - 0.5),
        );
        painter.rect_filled(pill, CornerRadius::same(1), line_col);
    }
    resp
}

fn top_icon_btn(
    ui: &mut Ui,
    icon: Icon,
    color: Color32,
    accent: Color32,
    tooltip: &str,
) -> Response {
    top_icon_btn_enabled(ui, icon, color, accent, tooltip, true)
}

fn top_icon_btn_enabled(
    ui: &mut Ui,
    icon: Icon,
    color: Color32,
    accent: Color32,
    tooltip: &str,
    enabled: bool,
) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(26.0, 24.0), sense);
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        let dark_icon = (color.r() as u16 + color.g() as u16 + color.b() as u16) < 384;
        let hover_fill = if dark_icon {
            Color32::from_rgba_unmultiplied(
                15,
                23,
                42,
                if resp.is_pointer_button_down_on() { 30 } else { 16 },
            )
        } else {
            Color32::from_rgba_unmultiplied(
                255,
                255,
                255,
                if resp.is_pointer_button_down_on() { 44 } else { 26 },
            )
        };
        ui.painter().rect_filled(rect, CornerRadius::same(5), hover_fill);
    }
    paint_icon(ui.painter(), rect.shrink(4.0), icon, color, accent);
    resp.on_hover_text(tooltip)
}

fn formula_bar_btn(ui: &mut Ui, pal: &ExcelPalette, icon: Icon, tooltip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(24.0, 22.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        paint_hover_plate(ui.painter(), rect, pal, 4);
    }
    paint_icon(
        ui.painter(),
        rect.shrink(3.0),
        icon,
        pal.icon_stroke,
        pal.excel_green_bright,
    );
    resp.on_hover_text(tooltip)
}

/// Bento şerit grubu: yalnızca içeriği kadar genişler, alt grup başlığını tam ortaya
/// çizer ve sağa tam boy ince dikey ayırıcı yerleştirir.
fn ribbon_group(
    ui: &mut Ui,
    pal: &ExcelPalette,
    title: &str,
    add_contents: impl FnOnce(&mut Ui),
) {
    let min_title_w = (measure_text_width(ui, title, regular_font(10.5)) + 14.0).max(52.0);
    let inner = ui.vertical(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);
        ui.set_min_width(min_title_w);
        ui.set_min_height(RIBBON_CONTENT_HEIGHT + 16.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(3.0, 2.0);
            ui.set_min_height(RIBBON_CONTENT_HEIGHT);
            add_contents(ui);
        });
        ui.allocate_exact_size(Vec2::new(min_title_w, 14.0), Sense::hover());
    });

    let grect = inner.response.rect;
    ui.painter().text(
        Pos2::new(grect.center().x.round(), (grect.max.y - 6.0).round()),
        Align2::CENTER_CENTER,
        title,
        regular_font(10.5),
        pal.ribbon_group_label,
    );

    let (sep_rect, _) =
        ui.allocate_exact_size(Vec2::new(9.0, RIBBON_CONTENT_HEIGHT + 14.0), Sense::hover());
    let x = sep_rect.center().x.round();
    ui.painter().line_segment(
        [
            Pos2::new(x, sep_rect.min.y + 3.0),
            Pos2::new(x, sep_rect.max.y - 3.0),
        ],
        Stroke::new(1.0_f32, pal.ribbon_divider),
    );
}

/// Büyük dikey Excel 365 şerit düğmesi: gerçek ölçülmüş metin genişliği, 24px ortalanmış simge
/// ve bölmeye tam oturan hover/aktif vurgulama.
#[allow(clippy::too_many_arguments)]
fn big_btn(
    ui: &mut Ui,
    pal: &ExcelPalette,
    icon: Icon,
    line1: &str,
    line2: &str,
    active: bool,
    danger: bool,
    enabled: bool,
    tooltip: &str,
) -> Response {
    let f = regular_font(11.0);
    let w1 = measure_text_width(ui, line1, f.clone());
    let w2 = measure_text_width(ui, line2, f.clone());
    let width = (w1.max(w2) + 16.0).clamp(50.0, 108.0).round();

    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, RIBBON_CONTENT_HEIGHT), sense);
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter();

    if danger && enabled {
        let fill = if resp.hovered() {
            Color32::from_rgb(239, 68, 68)
        } else {
            pal.danger_red
        };
        painter.rect_filled(rect, CornerRadius::same(6), fill);
        if resp.hovered() {
            painter.rect_stroke(
                rect,
                CornerRadius::same(6),
                Stroke::new(1.0_f32, Color32::from_rgb(252, 165, 165)),
                egui::StrokeKind::Inside,
            );
        }
    } else if active && enabled {
        paint_active_plate(painter, rect, pal, 6);
    } else if resp.hovered() && enabled {
        paint_hover_plate(painter, rect, pal, 6);
    }

    let icon_color = if !enabled {
        pal.text_muted.gamma_multiply(0.55)
    } else if danger {
        Color32::WHITE
    } else if active {
        pal.excel_green_bright
    } else {
        pal.icon_stroke
    };
    let accent = if !enabled {
        pal.text_muted.gamma_multiply(0.55)
    } else if danger {
        Color32::WHITE
    } else {
        pal.excel_green_bright
    };
    let text_color = if !enabled {
        pal.text_muted.gamma_multiply(0.55)
    } else if danger {
        Color32::WHITE
    } else if active {
        pal.excel_green_bright
    } else {
        pal.text_primary
    };

    let icon_center_y = if line2.is_empty() {
        rect.min.y + 22.0
    } else {
        rect.min.y + 19.0
    };
    let icon_rect =
        Rect::from_center_size(Pos2::new(rect.center().x, icon_center_y), Vec2::splat(24.0));
    paint_icon(painter, icon_rect, icon, icon_color, accent);

    if line2.is_empty() {
        painter.text(
            Pos2::new(rect.center().x.round(), (rect.max.y - 16.0).round()),
            Align2::CENTER_CENTER,
            line1,
            f,
            text_color,
        );
    } else {
        painter.text(
            Pos2::new(rect.center().x.round(), (rect.max.y - 21.0).round()),
            Align2::CENTER_CENTER,
            line1,
            f.clone(),
            text_color,
        );
        painter.text(
            Pos2::new(rect.center().x.round(), (rect.max.y - 8.0).round()),
            Align2::CENTER_CENTER,
            line2,
            f,
            text_color,
        );
    }

    resp.on_hover_text(tooltip)
}

/// Yatay kompakt simge + yazı düğmesi (3 satırlı dikey yığınlarda 20px × 3 + 4px = 64px tam oturur).
fn small_row_btn(
    ui: &mut Ui,
    pal: &ExcelPalette,
    icon: Icon,
    label: &str,
    active: bool,
    enabled: bool,
    fixed_width: f32,
    tooltip: &str,
) -> Response {
    let w = if fixed_width > 0.0 {
        fixed_width
    } else {
        (measure_text_width(ui, label, regular_font(11.0)) + 28.0).clamp(68.0, 140.0)
    };
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w.round(), 20.0), sense);
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter();

    if active && enabled {
        paint_active_plate(painter, rect, pal, 5);
    } else if resp.hovered() && enabled {
        paint_hover_plate(painter, rect, pal, 5);
    }

    let col = if !enabled {
        pal.text_muted.gamma_multiply(0.5)
    } else if active {
        pal.excel_green_bright
    } else {
        pal.icon_stroke
    };
    let txt_col = if !enabled {
        pal.text_muted.gamma_multiply(0.5)
    } else if active {
        pal.excel_green_bright
    } else {
        pal.text_primary
    };
    let acc = if enabled {
        pal.excel_green_bright
    } else {
        col
    };

    let icon_rect = Rect::from_center_size(
        Pos2::new((rect.min.x + 11.0).round(), rect.center().y.round()),
        Vec2::splat(15.0),
    );
    paint_icon(painter, icon_rect, icon, col, acc);
    let txt_clip = Rect::from_min_max(
        Pos2::new(rect.min.x + 20.0, rect.min.y),
        Pos2::new((rect.max.x - 3.0).max(rect.min.x + 21.0), rect.max.y),
    );
    painter
        .with_clip_rect(txt_clip.intersect(painter.clip_rect()))
        .text(
        Pos2::new((rect.min.x + 22.0).round(), rect.center().y.round()),
        Align2::LEFT_CENTER,
        label,
        regular_font(11.0),
        txt_col,
    );
    resp.on_hover_text(tooltip)
}

/// Yalnızca simgeli kompakt 24×24 düğme (bölmeye tam oturan hover + aktif vurgu).
fn mini_icon_btn(
    ui: &mut Ui,
    pal: &ExcelPalette,
    icon: Icon,
    active: bool,
    tooltip: &str,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(24.0, 24.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter();
    if active {
        paint_active_plate(painter, rect, pal, 5);
    } else if resp.hovered() {
        paint_hover_plate(painter, rect, pal, 5);
    }
    paint_icon(
        painter,
        rect.shrink(3.5),
        icon,
        if active { pal.excel_green_bright } else { pal.icon_stroke },
        pal.excel_green_bright,
    );
    resp.on_hover_text(tooltip)
}

/// İki parçalı şerit düğmesi: sol (24×24) hızlı uygular, sağ `▾` (13×24) açılır menüyü açar.
/// Dönen değer: `(ana_tıklandı, ok_tıklandı, açılır_pencere_konumu)`.
fn split_icon_dropdown_btn(
    ui: &mut Ui,
    pal: &ExcelPalette,
    icon: Icon,
    active: bool,
    main_tip: &str,
    drop_tip: &str,
) -> (bool, bool, Pos2, Rect) {
    let (total_rect, _) = ui.allocate_exact_size(Vec2::new(37.0, 24.0), Sense::empty());
    let left_rect = Rect::from_min_max(
        total_rect.min,
        Pos2::new(total_rect.min.x + 24.0, total_rect.max.y),
    );
    let right_rect = Rect::from_min_max(
        Pos2::new(total_rect.min.x + 24.0, total_rect.min.y),
        total_rect.max,
    );

    let left_id = ui.id().with("split_l").with(main_tip);
    let right_id = ui.id().with("split_r").with(main_tip);
    let left_resp = ui.interact(left_rect, left_id, Sense::click());
    let right_resp = ui.interact(right_rect, right_id, Sense::click());

    let painter = ui.painter();
    let any_hover = left_resp.hovered() || right_resp.hovered();
    if any_hover {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    if active {
        paint_active_plate(painter, total_rect, pal, 5);
    } else if any_hover {
        paint_hover_plate(painter, total_rect, pal, 5);
        // Hover olunan yarımı ekstra hafif vurgula + orta ayırıcı çiz
        let sub_rect = if left_resp.hovered() {
            left_rect
        } else {
            right_rect
        };
        painter.rect_filled(
            sub_rect.shrink(1.0),
            CornerRadius::same(4),
            Color32::from_rgba_unmultiplied(255, 255, 255, if pal.dark { 14 } else { 22 }),
        );
        painter.line_segment(
            [
                Pos2::new(left_rect.max.x.round(), total_rect.min.y + 3.0),
                Pos2::new(left_rect.max.x.round(), total_rect.max.y - 3.0),
            ],
            Stroke::new(1.0_f32, hover_border_color(pal)),
        );
    }

    paint_icon(
        painter,
        Rect::from_center_size(left_rect.center(), Vec2::splat(17.0)),
        icon,
        if active { pal.excel_green_bright } else { pal.icon_stroke },
        pal.excel_green_bright,
    );

    // Sağ kısımda keskin küçük aşağı ok (▾)
    let cx = right_rect.center().x.round();
    let cy = right_rect.center().y.round();
    let chev = Stroke::new(1.3_f32, pal.text_muted);
    painter.line_segment([Pos2::new(cx - 3.0, cy - 1.5), Pos2::new(cx, cy + 2.0)], chev);
    painter.line_segment([Pos2::new(cx + 3.0, cy - 1.5), Pos2::new(cx, cy + 2.0)], chev);

    let l_clicked = left_resp.on_hover_text(main_tip).clicked();
    let r_clicked = right_resp.on_hover_text(drop_tip).clicked();
    (
        l_clicked,
        r_clicked,
        Pos2::new(total_rect.min.x, total_rect.max.y + 4.0),
        right_rect,
    )
}

/// Stil galerisi için kompakt canlı önizlemeli düğme (Normal, Başlık, İyi, Kötü, Nötr, Vurgu).
fn style_preset_chip(
    ui: &mut Ui,
    pal: &ExcelPalette,
    label: &str,
    bg: Color32,
    fg: Color32,
    bold: bool,
    width: f32,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 24.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(5), bg);
    let border = if resp.hovered() {
        pal.excel_green_bright
    } else {
        pal.input_border
    };
    painter.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(if resp.hovered() { 1.5_f32 } else { 1.0_f32 }, border),
        egui::StrokeKind::Inside,
    );
    painter.text(
        Pos2::new(rect.center().x.round(), rect.center().y.round()),
        Align2::CENTER_CENTER,
        label,
        if bold {
            bold_font(11.0)
        } else {
            regular_font(11.0)
        },
        fg,
    );
    resp
}

// ======================= SEKMELER =======================

fn draw_file_ribbon(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) {
    ribbon_group(ui, pal, "Çalışma Kitabı", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::NewFile,
            "Yeni",
            "Kitap",
            false,
            false,
            true,
            "Yeni boş çalışma kitabı oluştur",
        )
        .clicked()
        {
            state.request_new_workbook();
        }
        if big_btn(
            ui,
            pal,
            Icon::OpenFolder,
            "Dosya",
            "Aç",
            false,
            false,
            true,
            "XLSX, XLSM, XLSB, XLS, CSV, TSV, ODS aç (Ctrl+O)",
        )
        .clicked()
        {
            state.request_open_file_dialog();
        }
        if big_btn(
            ui,
            pal,
            Icon::Save,
            "Kaydet",
            "",
            false,
            false,
            true,
            "Mevcut dosyayı kaydet (Ctrl+S)",
        )
        .clicked()
        {
            state.save_current_or_prompt(false);
        }
        if big_btn(
            ui,
            pal,
            Icon::SaveAs,
            "Farklı",
            "Kaydet",
            false,
            false,
            true,
            "Yeni XLSX veya CSV olarak kaydet",
        )
        .clicked()
        {
            state.save_current_or_prompt(true);
        }
    });

    ribbon_group(ui, pal, "Dışa Aktar", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::Export,
            "Görünürleri",
            "Dışa Aktar",
            false,
            false,
            true,
            "Yalnızca aktif filtrede görünen satırları yeni XLSX veya CSV olarak kaydeder",
        )
        .clicked()
        {
            state.export_visible_dialog();
        }
        if big_btn(
            ui,
            pal,
            Icon::PrintHtml,
            "Yazdır",
            "(Ctrl+P)",
            state.print_dialog.open,
            false,
            true,
            "Yazdır penceresini aç (Yazıcı, Yönlendirme, Ölçeklendirme ve Canlı Baskı Önizleme — Ctrl+P)",
        )
        .clicked()
        {
            state.open_print_dialog();
        }
        if big_btn(
            ui,
            pal,
            Icon::Export,
            "PDF Olarak",
            "Dışa Aktar",
            false,
            false,
            true,
            "Aktif sayfayı stilleri, renkleri ve Türkçe karakter desteğiyle doğrudan PDF (.pdf) olarak kaydeder",
        )
        .clicked()
        {
            state.export_pdf_report_dialog(false);
        }
        if big_btn(
            ui,
            pal,
            Icon::Export,
            "HTML Rapor",
            "Kaydet",
            false,
            false,
            true,
            "Aktif sayfayı stilleri ve birleşik hücreleriyle bağımsız HTML raporu olarak dışa aktarır",
        )
        .clicked()
        {
            state.export_html_report_dialog(false);
        }
    });

    ribbon_group(ui, pal, "Son Kullanılanlar", |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);
            if state.recent_files.is_empty() {
                ui.add_space(16.0);
                ui.label(
                    egui::RichText::new("Henüz açılan dosya yok")
                        .font(regular_font(11.0))
                        .color(pal.text_muted),
                );
            } else {
                let mut open_recent: Option<std::path::PathBuf> = None;
                for p in state.recent_files.iter().take(3) {
                    let fname = p
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("dosya");
                    let short = truncate_label(fname, 24);
                    if small_row_btn(
                        ui,
                        pal,
                        Icon::OpenFolder,
                        &short,
                        false,
                        true,
                        180.0,
                        &p.display().to_string(),
                    )
                    .clicked()
                    {
                        open_recent = Some(p.clone());
                    }
                }
                if let Some(p) = open_recent {
                    if p.exists() {
                        state.open_path_async(p);
                    } else {
                        state.status_message = "Dosya konumunda bulunamadı".to_string();
                    }
                }
            }
        });
    });

    ribbon_group(ui, pal, "Uygulama", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::SettingsGear,
            "Seçenekler",
            "(Ayarlar)",
            state.settings_open,
            false,
            true,
            "AnvilGrid Seçenekleri: Temalar, Formüller, Kaydet, Gelişmiş ve Güncelleme ayarları (Ctrl+,)",
        )
        .clicked()
        {
            state.settings_open = true;
        }
        if big_btn(
            ui,
            pal,
            Icon::Save,
            "Kurtarma",
            "Yedeği Al",
            false,
            false,
            true,
            "Anında Otomatik Kurtarma yedeği oluştur (ani kapanmada geri getirilebilir)",
        )
        .clicked()
        {
            match crate::persistence::save_autorecover_snapshot(&state.wb) {
                Ok(info) => {
                    state.status_message = format!("Kurtarma yedeği alındı ({})", info.saved_at);
                }
                Err(e) => {
                    state.status_message = format!("Kurtarma yedeği hatası: {}", e);
                }
            }
        }
        if big_btn(
            ui,
            pal,
            Icon::UpdateSync,
            "Güncelleme",
            "Denetle",
            false,
            false,
            true,
            "GitHub Releases üzerinden otomatik güncelleme kontrolü yap",
        )
        .clicked()
        {
            state.update_status = "GitHub kontrol ediliyor...".to_string();
            state.update_modal_open = true;
            updater::check_for_updates_async(state.update_tx.clone(), ui.ctx().clone());
        }
    });
}

fn draw_home_ribbon(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState, ribbon_avail_w: f32) {
    let start_x = ui.cursor().min.x;
    let active_st = state.active_cell_style();

    // 1. Pano
    ribbon_group(ui, pal, "Pano", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::Paste,
            "Yapıştır",
            "",
            false,
            false,
            true,
            "Panodan yapıştır (Ctrl+V)",
        )
        .clicked()
        {
            state.paste_from_clipboard();
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);
            if small_row_btn(ui, pal, Icon::Cut, "Kes", state.cut_source_range.is_some(), true, 108.0, "Seçili hücreleri kes ve yapıştırınca taşı (Ctrl+X)").clicked() {
                state.cut_selection_to_clipboard();
            }
            if small_row_btn(ui, pal, Icon::Copy, "Kopyala", false, true, 108.0, "Seçimi panoya kopyala (Ctrl+C)").clicked() {
                state.copy_selection_to_clipboard();
            }
            let fp_active = state.format_painter_style.is_some();
            if small_row_btn(
                ui,
                pal,
                Icon::FormatPainter,
                "Biçim Boyacısı",
                fp_active,
                true,
                108.0,
                "Aktif hücrenin stilini kopyala; tıkladığın bir sonraki hücreye uygular",
            )
            .clicked()
            {
                if fp_active {
                    state.format_painter_style = None;
                    state.status_message = "Biçim Boyacısı kapatıldı".to_string();
                } else {
                    state.format_painter_style = Some(active_st.clone());
                    state.status_message =
                        "Biçim Boyacısı aktif — biçimi uygulamak için bir hücreye tıklayın".to_string();
                }
            }
        });
    });

    // 2. Yazı Tipi (Tümü canlı ve çalışır: 100+ sistem/Office fontu, boyut, K/T/A_, Kenarlık, Dolgu, Yazı Rengi)
    ribbon_group(ui, pal, "Yazı Tipi", |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(3.0, 5.0);
            ui.spacing_mut().interact_size.y = 24.0;
            ui.add_space(5.0);

            // Satır 1: Font Seçici + Boyut ComboBox + A↑ + A↓
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(3.0, 2.0);

                // Tıklanabilir Font Seçici Kutusu (tüm sistem yazı tiplerini açar)
                let font_open = matches!(state.active_ribbon_popup, Some(RibbonPopup::FontPicker(_)));
                let (frect, fresp) = ui.allocate_exact_size(Vec2::new(124.0, 24.0), Sense::click());
                if fresp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                ui.painter().rect_filled(
                    frect,
                    CornerRadius::same(5),
                    if font_open {
                        pal.btn_active_bg
                    } else if fresp.hovered() {
                        pal.btn_hover_bg
                    } else {
                        pal.input_bg
                    },
                );
                ui.painter().rect_stroke(
                    frect,
                    CornerRadius::same(5),
                    Stroke::new(
                        1.0_f32,
                        if font_open {
                            pal.btn_active_border
                        } else if fresp.hovered() {
                            hover_border_color(pal)
                        } else {
                            pal.input_border
                        },
                    ),
                    egui::StrokeKind::Inside,
                );
                let display_font = truncate_label(&active_st.font_name, 14);
                ui.painter().text(
                    Pos2::new(frect.min.x + 7.0, frect.center().y.round()),
                    Align2::LEFT_CENTER,
                    display_font,
                    regular_font(11.5),
                    pal.text_primary,
                );
                let cx = (frect.max.x - 9.0).round();
                let cy = frect.center().y.round();
                let chev = Stroke::new(1.3_f32, pal.text_muted);
                ui.painter()
                    .line_segment([Pos2::new(cx - 3.0, cy - 1.5), Pos2::new(cx, cy + 2.0)], chev);
                ui.painter()
                    .line_segment([Pos2::new(cx + 3.0, cy - 1.5), Pos2::new(cx, cy + 2.0)], chev);

                if fresp
                    .on_hover_text(format!(
                        "Yazı Tipi: {} ({} sistem yazı tipi arasından seç)",
                        active_st.font_name,
                        state.fonts.family_names.len()
                    ))
                    .clicked()
                {
                    state.font_search_query.clear();
                    toggle_ribbon_popup(
                        state,
                        RibbonPopup::FontPicker(Pos2::new(frect.min.x, frect.max.y + 4.0)),
                        frect,
                    );
                }

                // Elle Yazılabilir Yazı Boyutu + ▾ Açılır Liste (toplam tam 46px — BorderMenu x=305 korunur!)
                if !state.font_size_input_editing {
                    let cur_s = active_st.font_size.to_string();
                    if state.font_size_input != cur_s {
                        state.font_size_input = cur_s;
                    }
                }
                let size_open = matches!(
                    state.active_ribbon_popup,
                    Some(RibbonPopup::FontSizeMenu(_))
                );
                let sz_frame = Frame::new()
                    .fill(pal.input_bg)
                    .stroke(Stroke::new(
                        1.0_f32,
                        if size_open || state.font_size_input_editing {
                            pal.excel_green_bright
                        } else {
                            pal.input_border
                        },
                    ))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::ZERO)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        ui.horizontal(|ui| {
                            let te_resp = ui.add_sized(
                                Vec2::new(28.0, 22.0),
                                egui::TextEdit::singleline(&mut state.font_size_input)
                                    .frame(false)
                                    .font(regular_font(11.5))
                                    .horizontal_align(egui::Align::Center)
                                    .vertical_align(egui::Align::Center)
                                    .id_salt("ribbon_font_size_edit"),
                            );
                            if te_resp.gained_focus() {
                                state.font_size_input_editing = true;
                            }
                            let enter_pressed = (te_resp.has_focus() || te_resp.lost_focus())
                                && ui.input_mut(|i| {
                                    i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                                });
                            if enter_pressed || (state.font_size_input_editing && te_resp.lost_focus()) {
                                let txt = state.font_size_input.clone();
                                if state.apply_font_size_text(&txt).is_none() {
                                    state.font_size_input = active_st.font_size.to_string();
                                }
                                state.font_size_input_editing = false;
                                if enter_pressed {
                                    te_resp.surrender_focus();
                                }
                            }

                            let (arr_rect, arr_resp) =
                                ui.allocate_exact_size(Vec2::new(16.0, 22.0), Sense::click());
                            if arr_resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                ui.painter().rect_filled(arr_rect, 2.0, pal.btn_hover_bg);
                            }
                            let acx = arr_rect.center().x.round();
                            let acy = arr_rect.center().y.round();
                            let chev = Stroke::new(1.2_f32, pal.text_muted);
                            ui.painter().line_segment(
                                [Pos2::new(acx - 2.5, acy - 1.5), Pos2::new(acx, acy + 1.5)],
                                chev,
                            );
                            ui.painter().line_segment(
                                [Pos2::new(acx + 2.5, acy - 1.5), Pos2::new(acx, acy + 1.5)],
                                chev,
                            );
                            if arr_resp
                                .on_hover_text("Yazı Tipi Boyutu (elle yazın veya listeden seçin: 6–72 pt)")
                                .clicked()
                            {
                                toggle_ribbon_popup(
                                    state,
                                    RibbonPopup::FontSizeMenu(Pos2::new(
                                        arr_rect.min.x - 28.0,
                                        arr_rect.max.y + 4.0,
                                    )),
                                    arr_rect,
                                );
                            }
                        });
                    });
                let _ = sz_frame;

                // Yazı Boyutunu Büyüt (A↑) / Küçült (A↓)
                if mini_icon_btn(ui, pal, Icon::FontSizeUp, false, "Yazı Tipi Boyutunu Büyüt")
                    .clicked()
                {
                    let next = FONT_SIZES
                        .iter()
                        .copied()
                        .find(|&s| s > active_st.font_size)
                        .unwrap_or(72);
                    state.apply_style_to_selection(|st| st.font_size = next);
                }
                if mini_icon_btn(ui, pal, Icon::FontSizeDown, false, "Yazı Tipi Boyutunu Küçült")
                    .clicked()
                {
                    let prev = FONT_SIZES
                        .iter()
                        .rev()
                        .copied()
                        .find(|&s| s < active_st.font_size)
                        .unwrap_or(8);
                    state.apply_style_to_selection(|st| st.font_size = prev);
                }
            });

            // Satır 2: Kalın, İtalik, Altı Çizili, Kenarlık ▾, Dolgu Rengi ▾, Yazı Rengi ▾
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(3.0, 2.0);
                if mini_icon_btn(ui, pal, Icon::Bold, active_st.bold, "Kalın (Ctrl+B)").clicked() {
                    let target = !active_st.bold;
                    state.apply_style_to_selection(|st| st.bold = target);
                }
                if mini_icon_btn(ui, pal, Icon::Italic, active_st.italic, "İtalik (Ctrl+I)")
                    .clicked()
                {
                    let target = !active_st.italic;
                    state.apply_style_to_selection(|st| st.italic = target);
                }
                if mini_icon_btn(
                    ui,
                    pal,
                    Icon::Underline,
                    active_st.underline,
                    "Altı Çizili (Ctrl+U)",
                )
                .clicked()
                {
                    let target = !active_st.underline;
                    state.apply_style_to_selection(|st| st.underline = target);
                }

                // Kenarlık (Sol: Tüm kenarlık aç/kapat | Sağ ▾: 9 kenarlık + renk menüsü)
                let border_open =
                    matches!(state.active_ribbon_popup, Some(RibbonPopup::BorderMenu(_)));
                let (b_main, b_drop, b_pos, b_trig) = split_icon_dropdown_btn(
                    ui,
                    pal,
                    Icon::BorderGrid,
                    active_st.borders.any() || border_open,
                    "Tüm Kenarlıkları Aç / Kapat",
                    "Kenarlık türünü ve çizgi rengini özelleştir",
                );
                if b_main {
                    let turn_on = !active_st.borders.any();
                    let col = state.last_border_color;
                    state.apply_style_to_selection(|st| {
                        st.borders = if turn_on {
                            CellBorders::all(BorderLine::Thin, col)
                        } else {
                            CellBorders::default()
                        };
                    });
                }
                if b_drop {
                    toggle_ribbon_popup(state, RibbonPopup::BorderMenu(b_pos), b_trig);
                }

                // Dolgu Rengi (Sol: Son seçili rengi uygula | Sağ ▾: 40 renkli Office paleti)
                let fill_open =
                    matches!(state.active_ribbon_popup, Some(RibbonPopup::FillColor(_)));
                let fill_preview = Color32::from_rgb(
                    state.last_fill_color.r,
                    state.last_fill_color.g,
                    state.last_fill_color.b,
                );
                let (f_main, f_drop, f_pos, f_trig) = split_icon_dropdown_btn(
                    ui,
                    pal,
                    Icon::FillBucket(fill_preview),
                    fill_open,
                    "Seçili dolgu rengini uygula",
                    "40 renkli dolgu paletini aç",
                );
                if f_main {
                    let c = state.last_fill_color;
                    state.apply_style_to_selection(|st| st.bg_color = Some(c));
                }
                if f_drop {
                    toggle_ribbon_popup(state, RibbonPopup::FillColor(f_pos), f_trig);
                }

                // Yazı Tipi Rengi (Sol: Son yazı rengini uygula | Sağ ▾: 40 renkli Office paleti)
                let fc_open =
                    matches!(state.active_ribbon_popup, Some(RibbonPopup::FontColor(_)));
                let fc_preview = Color32::from_rgb(
                    state.last_font_color.r,
                    state.last_font_color.g,
                    state.last_font_color.b,
                );
                let (fc_main, fc_drop, fc_pos, fc_trig) = split_icon_dropdown_btn(
                    ui,
                    pal,
                    Icon::FontColor(fc_preview),
                    fc_open,
                    "Seçili yazı rengini uygula",
                    "40 renkli yazı rengi paletini aç",
                );
                if fc_main {
                    let c = state.last_font_color;
                    state.apply_style_to_selection(|st| st.font_color = Some(c));
                }
                if fc_drop {
                    toggle_ribbon_popup(state, RibbonPopup::FontColor(fc_pos), fc_trig);
                }
                let st_bg = if active_st.strikethrough {
                    pal.btn_active_bg
                } else {
                    Color32::TRANSPARENT
                };
                let st_btn = ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new("ab")
                                .font(regular_font(10.5))
                                .strikethrough()
                                .color(if active_st.strikethrough {
                                    pal.excel_green_bright
                                } else {
                                    pal.icon_stroke
                                }),
                        )
                        .fill(st_bg)
                        .stroke(if active_st.strikethrough {
                            Stroke::new(1.0_f32, pal.btn_active_border)
                        } else {
                            Stroke::NONE
                        })
                        .corner_radius(CornerRadius::same(5))
                        .min_size(Vec2::splat(22.0)),
                    )
                    .on_hover_text("Üstü Çizili (Ctrl+5)");
                if st_btn.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if st_btn.clicked() {
                    let target = !active_st.strikethrough;
                    state.apply_style_to_selection(|st| st.strikethrough = target);
                }
            });
        });
    });

    // 3. Hizalama (üstte dikey, altta yatay hizalama, sağda Metni Kaydır + Birleştir)
    ribbon_group(ui, pal, "Hizalama", |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(3.0, 5.0);
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(3.0, 2.0);
                if mini_icon_btn(
                    ui,
                    pal,
                    Icon::AlignTop,
                    active_st.v_align == anvilgrid_core::VAlign::Top,
                    "Üste Hizala",
                )
                .clicked()
                {
                    state.apply_style_to_selection(|st| st.v_align = anvilgrid_core::VAlign::Top);
                }
                if mini_icon_btn(
                    ui,
                    pal,
                    Icon::AlignMiddle,
                    active_st.v_align == anvilgrid_core::VAlign::Center,
                    "Ortaya Hizala (Dikey)",
                )
                .clicked()
                {
                    state.apply_style_to_selection(|st| st.v_align = anvilgrid_core::VAlign::Center);
                }
                if mini_icon_btn(
                    ui,
                    pal,
                    Icon::AlignBottom,
                    active_st.v_align == anvilgrid_core::VAlign::Bottom,
                    "Alta Hizala",
                )
                .clicked()
                {
                    state.apply_style_to_selection(|st| st.v_align = anvilgrid_core::VAlign::Bottom);
                }
                if mini_icon_btn(
                    ui,
                    pal,
                    Icon::ClearStyle,
                    false,
                    "Seçili hücrelerin tüm biçimlendirmesini sıfırla",
                )
                .clicked()
                {
                    state.apply_style_to_selection(|st| *st = CellStyle::default());
                    state.status_message = "Hücre biçimleri sıfırlandı".to_string();
                }
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(3.0, 2.0);
                if mini_icon_btn(
                    ui,
                    pal,
                    Icon::AlignLeft,
                    active_st.h_align == HAlign::Left,
                    "Sola Hizala",
                )
                .clicked()
                {
                    state.apply_style_to_selection(|st| st.h_align = HAlign::Left);
                }
                if mini_icon_btn(
                    ui,
                    pal,
                    Icon::AlignCenter,
                    active_st.h_align == HAlign::Center,
                    "Ortala",
                )
                .clicked()
                {
                    state.apply_style_to_selection(|st| st.h_align = HAlign::Center);
                }
                if mini_icon_btn(
                    ui,
                    pal,
                    Icon::AlignRight,
                    active_st.h_align == HAlign::Right,
                    "Sağa Hizala",
                )
                .clicked()
                {
                    state.apply_style_to_selection(|st| st.h_align = HAlign::Right);
                }
            });
        });

        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(2.0, 5.0);
            ui.add_space(6.0);
            if small_row_btn(
                ui,
                pal,
                Icon::WrapText,
                "Metni Kaydır",
                active_st.wrap_text,
                true,
                104.0,
                "Hücre içi metni kaydır",
            )
            .clicked()
            {
                let target = !active_st.wrap_text;
                state.apply_style_to_selection(|st| st.wrap_text = target);
                if target {
                    state.auto_fit_selected_rows_after_wrap();
                }
            }
            let anchor_pr = state
                .wb
                .active_sheet()
                .visual_to_physical_row(state.selection.anchor.row);
            let is_merged = state
                .wb
                .active_sheet()
                .find_merge(anchor_pr, state.selection.anchor.col)
                .is_some();
            if small_row_btn(
                ui,
                pal,
                Icon::MergeCells,
                "Birleştir",
                is_merged,
                true,
                104.0,
                "Seçili hücreleri birleştir ve ortala (veya birleştirmeyi çöz)",
            )
            .clicked()
            {
                state.toggle_merge_selection();
            }
        });
    });

    // 4. Sayı
    ribbon_group(ui, pal, "Sayı", |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(3.0, 5.0);
            ui.spacing_mut().interact_size.y = 24.0;
            ui.add_space(5.0);

            let formats = [
                NumberFormat::General,
                NumberFormat::Integer,
                NumberFormat::Decimal2,
                NumberFormat::CurrencyTry,
                NumberFormat::CurrencyUsd,
                NumberFormat::Percent,
                NumberFormat::DateTr,
                NumberFormat::DateIso,
            ];
            let mut cur_fmt = active_st.num_fmt.clone();
            egui::ComboBox::from_id_salt("ribbon_num_fmt_combo")
                .selected_text(cur_fmt.display_label())
                .width(114.0)
                .show_ui(ui, |ui| {
                    for fmt in &formats {
                        if ui
                            .selectable_value(&mut cur_fmt, fmt.clone(), fmt.display_label())
                            .clicked()
                        {
                            let chosen = fmt.clone();
                            state.apply_style_to_selection(|st| st.num_fmt = chosen.clone());
                        }
                    }
                    ui.separator();
                    if ui.selectable_label(false, "Özel Sayı Biçimi...").clicked() {
                        state.open_custom_numfmt_dialog();
                    }
                });

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(3.0, 2.0);
                if mini_icon_btn(
                    ui,
                    pal,
                    Icon::Currency,
                    active_st.num_fmt == NumberFormat::CurrencyTry,
                    "TL Para Birimi (₺)",
                )
                .clicked()
                {
                    state.apply_style_to_selection(|st| st.num_fmt = NumberFormat::CurrencyTry);
                }
                if mini_icon_btn(
                    ui,
                    pal,
                    Icon::Percent,
                    active_st.num_fmt == NumberFormat::Percent,
                    "Yüzde Biçimi (%)",
                )
                .clicked()
                {
                    state.apply_style_to_selection(|st| st.num_fmt = NumberFormat::Percent);
                }
                if mini_icon_btn(
                    ui,
                    pal,
                    Icon::Decimals,
                    active_st.num_fmt == NumberFormat::Decimal2,
                    "2 Ondalık Basamak (0,00)",
                )
                .clicked()
                {
                    state.apply_style_to_selection(|st| st.num_fmt = NumberFormat::Decimal2);
                }
                if mini_icon_btn(
                    ui,
                    pal,
                    Icon::DateCal,
                    active_st.num_fmt == NumberFormat::DateTr,
                    "Tarih Biçimi (GG.AA.YYYY)",
                )
                .clicked()
                {
                    state.apply_style_to_selection(|st| st.num_fmt = NumberFormat::DateTr);
                }
                let custom_active = matches!(active_st.num_fmt, NumberFormat::Custom(_))
                    || state.custom_numfmt_dialog.open;
                let (cr, cresp) = ui.allocate_exact_size(Vec2::new(22.0, 22.0), Sense::click());
                if cresp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if custom_active {
                    paint_active_plate(ui.painter(), cr, pal, 4);
                } else if cresp.hovered() {
                    paint_hover_plate(ui.painter(), cr, pal, 4);
                }
                ui.painter().text(
                    cr.center(),
                    Align2::CENTER_CENTER,
                    "#",
                    bold_font(12.0),
                    pal.text_primary,
                );
                if cresp
                    .on_hover_text("Özel Sayı Biçimi Oluşturucu... (canlı önizleme ve hazır şablonlar)")
                    .clicked()
                {
                    state.open_custom_numfmt_dialog();
                }
            });
        });
    });

    // Sağdaki grupların dar pencerede kesilmesini önle: taşan grupları "Daha Fazla »" açılır menüsüne al!
    // (Pano + Yazı Tipi + Hizalama + Sayı konumu birebir korunur → BorderMenu x=305 ASLA kaymaz!)
    let used_w = (ui.cursor().min.x - start_x).max(0.0);
    let rem_w = (ribbon_avail_w - used_w).max(0.0);
    let has_rules_for_w = state.wb.active_sheet().filter.has_active_rules();
    const STILLER_W: f32 = 356.0;
    const HUCRELER_W: f32 = 212.0;
    let duzenleme_w: f32 = if has_rules_for_w { 296.0 } else { 230.0 };
    const OVERFLOW_BTN_W: f32 = 76.0;

    let overflow_start = if rem_w >= STILLER_W + HUCRELER_W + duzenleme_w {
        7
    } else if rem_w >= STILLER_W + HUCRELER_W + OVERFLOW_BTN_W {
        6
    } else if rem_w >= STILLER_W + OVERFLOW_BTN_W {
        5
    } else {
        4
    };
    state.ribbon_overflow_home_start = overflow_start;
    state.last_ribbon_overflow_rect = None;

    // 5. Stiller (Koşullu Biçimlendirme + Tablo Olarak Biçimlendir + Hazır Hücre Stilleri)
    if overflow_start > 4 {
    ribbon_group(ui, pal, "Stiller", |ui| {
        let cf_menu_open = matches!(
            state.active_ribbon_popup,
            Some(RibbonPopup::CondFormatMenu(_))
        );
        let cf_resp = big_btn(
            ui,
            pal,
            Icon::CondFormat,
            "Koşullu",
            "Biçim",
            cf_menu_open
                || state.cond_fmt_dialog.open
                || state.cf_manager_dialog.open
                || !state.wb.active_sheet().cond_formats.is_empty(),
            false,
            true,
            "Koşullu Biçimlendirme: Yeni Kural, Formülle Kural Ekle (=$C2>1000) veya Kuralları Yönet...",
        );
        if cf_resp.clicked() {
            toggle_ribbon_popup(
                state,
                RibbonPopup::CondFormatMenu(Pos2::new(cf_resp.rect.min.x, cf_resp.rect.max.y + 4.0)),
                cf_resp.rect,
            );
        }
        if big_btn(
            ui,
            pal,
            Icon::TableSheet,
            "Tablo",
            "Biçimi",
            state.table_format_dialog.open,
            false,
            true,
            "Seçili aralığı Tablo stiliyle (kalın başlık, zebra şeritler ve filtre) biçimlendir",
        )
        .clicked()
        {
            state.table_format_dialog.open = true;
        }
        let styles_open = matches!(state.active_ribbon_popup, Some(RibbonPopup::CellStyles(_)));
        let cs_resp = big_btn(
            ui,
            pal,
            Icon::FormatPainter,
            "Hücre",
            "Stilleri",
            styles_open,
            false,
            true,
            "12 adlandırılmış Hücre Stili galerisini aç (Normal, Başlık 1-3, Toplam, İyi, Kötü, Nötr, Vurgu 1-2, Not, Giriş)",
        );
        if cs_resp.clicked() {
            toggle_ribbon_popup(
                state,
                RibbonPopup::CellStyles(Pos2::new(cs_resp.rect.min.x, cs_resp.rect.max.y + 4.0)),
                cs_resp.rect,
            );
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(3.0, 5.0);
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(3.0, 2.0);
                if style_preset_chip(
                    ui,
                    pal,
                    "Normal",
                    pal.input_bg,
                    pal.text_primary,
                    false,
                    50.0,
                )
                .on_hover_text("Varsayılan hücre stiline dön")
                .clicked()
                {
                    state.apply_style_to_selection(|st| *st = CellStyle::default());
                }
                if style_preset_chip(
                    ui,
                    pal,
                    "Başlık",
                    Color32::from_rgb(33, 115, 70),
                    Color32::WHITE,
                    true,
                    50.0,
                )
                .on_hover_text("Yeşil tablo başlığı (Kalın + Beyaz yazı + Alt çizgi)")
                .clicked()
                {
                    state.apply_style_to_selection(|st| {
                        st.bold = true;
                        st.bg_color = Some(ColorRgb::new(33, 115, 70));
                        st.font_color = Some(ColorRgb::new(255, 255, 255));
                        st.borders.bottom = BorderLine::Medium;
                    });
                }
                if style_preset_chip(
                    ui,
                    pal,
                    "İyi",
                    Color32::from_rgb(198, 239, 206),
                    Color32::from_rgb(0, 97, 0),
                    false,
                    44.0,
                )
                .on_hover_text("Olumlu / İyi vurgusu (Yeşil)")
                .clicked()
                {
                    state.apply_style_to_selection(|st| {
                        st.bg_color = Some(ColorRgb::new(198, 239, 206));
                        st.font_color = Some(ColorRgb::new(0, 97, 0));
                    });
                }
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(3.0, 2.0);
                if style_preset_chip(
                    ui,
                    pal,
                    "Kötü",
                    Color32::from_rgb(255, 199, 206),
                    Color32::from_rgb(156, 0, 6),
                    false,
                    50.0,
                )
                .on_hover_text("Uyarı / Kötü vurgusu (Kırmızı)")
                .clicked()
                {
                    state.apply_style_to_selection(|st| {
                        st.bg_color = Some(ColorRgb::new(255, 199, 206));
                        st.font_color = Some(ColorRgb::new(156, 0, 6));
                    });
                }
                if style_preset_chip(
                    ui,
                    pal,
                    "Nötr",
                    Color32::from_rgb(255, 235, 156),
                    Color32::from_rgb(156, 101, 0),
                    false,
                    50.0,
                )
                .on_hover_text("Nötr / Dikkat vurgusu (Sarı)")
                .clicked()
                {
                    state.apply_style_to_selection(|st| {
                        st.bg_color = Some(ColorRgb::new(255, 235, 156));
                        st.font_color = Some(ColorRgb::new(156, 101, 0));
                    });
                }
                if style_preset_chip(
                    ui,
                    pal,
                    "Vurgu",
                    Color32::from_rgb(217, 225, 242),
                    Color32::from_rgb(31, 78, 120),
                    true,
                    44.0,
                )
                .on_hover_text("Mavi vurgu stili")
                .clicked()
                {
                    state.apply_style_to_selection(|st| {
                        st.bold = true;
                        st.bg_color = Some(ColorRgb::new(217, 225, 242));
                        st.font_color = Some(ColorRgb::new(31, 78, 120));
                    });
                }
            });
        });
    });
    }

    // 6. Hücreler (Satır & Sütun Ekle/Sil + Sığdır + Temizle)
    if overflow_start > 5 {
    ribbon_group(ui, pal, "Hücreler", |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);
            if small_row_btn(
                ui,
                pal,
                Icon::InsertRow,
                "Satır Ekle",
                false,
                true,
                88.0,
                "Seçili satırın üstüne boş satır ekle",
            )
            .clicked()
            {
                insert_row_above_selection(state);
            }
            if small_row_btn(
                ui,
                pal,
                Icon::DeleteRow,
                "Satır Sil",
                false,
                true,
                88.0,
                "Seçili satır(lar)ı sil (Ctrl+-)",
            )
            .clicked()
            {
                state.delete_selected_rows();
            }
            if small_row_btn(
                ui,
                pal,
                Icon::AutoFit,
                "Sığdır",
                false,
                true,
                88.0,
                "Seçili sütun genişliğini içeriğe göre otomatik ayarla",
            )
            .clicked()
            {
                auto_fit_selected_columns(state);
            }
        });

        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);
            if small_row_btn(
                ui,
                pal,
                Icon::InsertCol,
                "Sütun Ekle",
                false,
                true,
                92.0,
                "Seçili sütunun soluna yeni boş sütun ekle",
            )
            .clicked()
            {
                let col = state.selection.anchor.col;
                state.insert_cols_at(col, 1);
            }
            if small_row_btn(
                ui,
                pal,
                Icon::DeleteCol,
                "Sütun Sil",
                false,
                true,
                92.0,
                "Aktif sütunu sil",
            )
            .clicked()
            {
                let col = state.selection.anchor.col;
                state.delete_cols_range(col, col);
            }
            if small_row_btn(
                ui,
                pal,
                Icon::ClearEraser,
                "Temizle",
                false,
                true,
                92.0,
                "Seçili hücrelerin içeriğini temizle (Del)",
            )
            .clicked()
            {
                state.clear_selected_cells();
            }
        });
    });
    }

    // 7. Düzenleme (Otomatik Toplam ▾ + Sırala ve Filtre + Bul ve Seç — BorderMenu x=305 ASLA kaymaz!)
    if overflow_start > 6 {
    ribbon_group(ui, pal, "Düzenleme", |ui| {
        let s_idx = state.wb.active_sheet;
        let filter_on = state.wb.active_sheet().filter.enabled;
        let has_rules = state.wb.active_sheet().filter.has_active_rules();
        let qf_open = matches!(
            state.active_ribbon_popup,
            Some(RibbonPopup::QuickFormulaMenu(_))
        );

        // Bölünmüş Σ Otomatik Toplam ▾ düğmesi (ana tık = TOPLA, ▾ = 6 hızlı işlev menüsü)
        // Not: `ribbon_group` zaten `ui.horizontal` içinde çalıştığı için iç içe `ui.horizontal`
        // kullanılmaz (aksi halde egui dikey taşma yaratıp şerit altında siyah boşluk bırakır).
        if big_btn(
            ui,
            pal,
            Icon::AutoSum,
            "Otomatik",
            "Toplam",
            false,
            false,
            true,
            "Otomatik Toplam (=TOPLA / Alt+=) — seçili sütun/satır toplamını anında ekler",
        )
        .clicked()
        {
            state.insert_quick_aggregate("SUM");
        }
        ui.add_space(-2.0);
        let (arr_rect, arr_resp) =
            ui.allocate_exact_size(Vec2::new(16.0, RIBBON_CONTENT_HEIGHT), Sense::click());
        if arr_resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if qf_open {
            paint_active_plate(ui.painter(), arr_rect, pal, 5);
        } else if arr_resp.hovered() {
            paint_hover_plate(ui.painter(), arr_rect, pal, 5);
        }
        ui.painter().text(
            arr_rect.center(),
            Align2::CENTER_CENTER,
            "▾",
            bold_font(11.0),
            if qf_open { pal.excel_green_bright } else { pal.text_primary },
        );
        if arr_resp
            .on_hover_text("Hızlı İşlevler: Toplam, Ortalama, Sayıları Say, Mak, Min, İşlev Ekle (fx)")
            .clicked()
        {
            toggle_ribbon_popup(
                state,
                RibbonPopup::QuickFormulaMenu(Pos2::new(
                    arr_rect.min.x - 56.0,
                    arr_rect.max.y + 4.0,
                )),
                arr_rect,
            );
        }

        if big_btn(
            ui,
            pal,
            Icon::Filter,
            "Sırala ve",
            "Filtre",
            filter_on,
            false,
            true,
            "Otomatik Filtreyi Aç / Kapat (Ctrl+Shift+L)",
        )
        .clicked()
        {
            state.wb.toggle_autofilter(s_idx);
        }

        if has_rules
            && big_btn(
                ui,
                pal,
                Icon::FilterDelete,
                "Filtreleneni",
                "Sil",
                false,
                true,
                true,
                "Aktif filtrede görünen veri satırlarını düşük RAM ile anında siler",
            )
            .clicked()
        {
            state.confirm_delete_filtered_open = true;
        }

        if big_btn(
            ui,
            pal,
            Icon::Search,
            "Bul ve",
            "Seç",
            state.find_dialog.open,
            false,
            true,
            "Bul ve Değiştir (Ctrl+F / Ctrl+H)",
        )
        .clicked()
        {
            state.find_dialog.open = true;
            state.find_dialog.replace_mode = true;
        }
    });
    }

    // Dar pencerede taşan gruplar için sağ uçta temiz "Daha Fazla »" açılır düğmesi
    if overflow_start < 7 {
        let ov_open = matches!(
            state.active_ribbon_popup,
            Some(RibbonPopup::RibbonOverflow(_))
        );
        let (ov_rect, ov_resp) =
            ui.allocate_exact_size(Vec2::new(66.0, RIBBON_CONTENT_HEIGHT), Sense::click());
        if ov_resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let p = ui.painter();
        if ov_open {
            paint_active_plate(p, ov_rect, pal, 5);
        } else if ov_resp.hovered() {
            paint_hover_plate(p, ov_rect, pal, 5);
        }
        // Çift ok (») vektör çizimi (sıfır emoji!)
        let cx = ov_rect.center().x.round();
        let cy = (ov_rect.min.y + 18.0).round();
        let st = Stroke::new(
            1.6_f32,
            if ov_open {
                pal.excel_green_bright
            } else {
                pal.text_primary
            },
        );
        for dx in [-3.5_f32, 2.0_f32] {
            p.line_segment([Pos2::new(cx + dx - 3.0, cy - 4.0), Pos2::new(cx + dx + 1.0, cy)], st);
            p.line_segment([Pos2::new(cx + dx + 1.0, cy), Pos2::new(cx + dx - 3.0, cy + 4.0)], st);
        }
        p.text(
            Pos2::new(ov_rect.center().x.round(), (ov_rect.min.y + 39.0).round()),
            Align2::CENTER_CENTER,
            "Daha",
            regular_font(10.5),
            pal.text_primary,
        );
        p.text(
            Pos2::new(ov_rect.center().x.round(), (ov_rect.min.y + 52.0).round()),
            Align2::CENTER_CENTER,
            "Fazla »",
            bold_font(10.5),
            if ov_open {
                pal.excel_green_bright
            } else {
                pal.text_primary
            },
        );
        state.last_ribbon_overflow_rect = Some(ov_rect);
        let tip = match overflow_start {
            4 => "Daha Fazla: Stiller, Hücreler ve Düzenleme komutları",
            5 => "Daha Fazla: Hücreler ve Düzenleme komutları",
            _ => "Daha Fazla: Düzenleme komutları (Sırala/Filtre, Bul ve Seç)",
        };
        if ov_resp.on_hover_text(tip).clicked() {
            toggle_ribbon_popup(
                state,
                RibbonPopup::RibbonOverflow(Pos2::new(
                    ov_rect.max.x - 260.0,
                    ov_rect.max.y + 4.0,
                )),
                ov_rect,
            );
        }
    }
}

fn draw_insert_ribbon(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) {
    ribbon_group(ui, pal, "Özet Tablo (Pivot)", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::PivotTable,
            "Özet Tablo",
            "(Pivot)",
            state.pivot_dialog.open,
            false,
            true,
            "Seçili sayfadaki verileri satır/sütun gruplarına göre milisaniyede özetle",
        )
        .clicked()
        {
            state.open_pivot_dialog();
        }
        if big_btn(
            ui,
            pal,
            Icon::TableSheet,
            "Pivot Alan",
            "Listesi",
            state.pivot_panel_open,
            false,
            true,
            "Canlı etkileşimli Pivot Alan Listesi yan panelini aç / kapat",
        )
        .clicked()
        {
            state.open_or_toggle_pivot_panel();
        }
        if big_btn(
            ui,
            pal,
            Icon::ChartBar,
            "Pivot",
            "Grafik",
            false,
            false,
            true,
            "Özet Tabloya bağlı canlı Pivot Grafik ekler (Pivot güncellendikçe otomatik yenilenir)",
        )
        .clicked()
        {
            if let Err(e) = state.add_pivot_chart(ChartKind::Bar) {
                state.status_message = e;
            }
        }
        if big_btn(
            ui,
            pal,
            Icon::Filter,
            "Dilimleyici",
            "(Slicer)",
            !state.wb.active_sheet().slicers.is_empty(),
            false,
            true,
            "Seçili sütun için tıklanabilir canlı Veri Dilimleyici (Slicer) kartı ekler",
        )
        .clicked()
        {
            state.add_slicer_for_active_col();
        }
    });

    ribbon_group(ui, pal, "Mini Grafik", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::ChartLine,
            "Çizgi",
            "Mini Grafik",
            false,
            false,
            true,
            "Seçili satır/sütun verileri için hücre içi çizgi mini grafik (Sparkline) ekler",
        )
        .clicked()
        {
            state.add_sparkline_for_selection(anvilgrid_core::SparklineKind::Line);
        }
        if big_btn(
            ui,
            pal,
            Icon::ChartBar,
            "Sütun",
            "Mini Grafik",
            false,
            false,
            true,
            "Seçili satır/sütun verileri için hücre içi sütun mini grafik (Sparkline) ekler",
        )
        .clicked()
        {
            state.add_sparkline_for_selection(anvilgrid_core::SparklineKind::Column);
        }
    });

    ribbon_group(ui, pal, "Grafikler (Canlı)", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::ChartBar,
            "Sütun",
            "Grafiği",
            false,
            false,
            true,
            "Canlı etkileşimli Sütun Grafiği oluştur",
        )
        .clicked()
        {
            state.open_chart_dialog_preset(ChartKind::Bar);
        }
        if big_btn(
            ui,
            pal,
            Icon::ChartLine,
            "Çizgi",
            "Grafiği",
            false,
            false,
            true,
            "Canlı etkileşimli Çizgi Grafiği oluştur",
        )
        .clicked()
        {
            state.open_chart_dialog_preset(ChartKind::Line);
        }
        if big_btn(
            ui,
            pal,
            Icon::ChartPie,
            "Pasta",
            "Grafiği",
            false,
            false,
            true,
            "Canlı etkileşimli Pasta Grafiği oluştur",
        )
        .clicked()
        {
            state.open_chart_dialog_preset(ChartKind::Pie);
        }
        let has_charts = !state.wb.active_sheet().charts.is_empty();
        if has_charts
            && big_btn(
                ui,
                pal,
                Icon::InfoStats,
                "Grafikleri",
                if state.charts_window_open { "Gizle" } else { "Göster" },
                state.charts_window_open,
                false,
                true,
                "Bu sayfadaki canlı grafik penceresini aç / kapat",
            )
            .clicked()
        {
            state.charts_window_open = !state.charts_window_open;
        }
    });

    ribbon_group(ui, pal, "Sayfa & Yapı", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::TableSheet,
            "Yeni",
            "Sayfa",
            false,
            false,
            true,
            "Çalışma kitabına yeni sayfa ekle",
        )
        .clicked()
        {
            state.wb.add_sheet(None);
            state.scroll_x = 0.0;
            state.scroll_y = 0.0;
            state.selection = Default::default();
            state.sync_formula_bar_from_selection();
        }
        if big_btn(
            ui,
            pal,
            Icon::InsertRow,
            "Üste Satır",
            "Ekle",
            false,
            false,
            true,
            "Seçili satırın üstüne boş satır ekle",
        )
        .clicked()
        {
            insert_row_above_selection(state);
        }
        if big_btn(
            ui,
            pal,
            Icon::InsertCol,
            "Sola Sütun",
            "Ekle",
            false,
            false,
            true,
            "Seçili sütunun soluna boş sütun ekle",
        )
        .clicked()
        {
            let col = state.selection.anchor.col;
            state.insert_cols_at(col, 1);
        }
    });

    ribbon_group(ui, pal, "Hızlı Ekle", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::DateCal,
            "Bugünün",
            "Tarihi",
            false,
            false,
            true,
            "Aktif hücreye bugünün tarihini standart tarih biçiminde ekle",
        )
        .clicked()
        {
            let s_idx = state.wb.active_sheet;
            let vr = state.selection.anchor.row;
            let col = state.selection.anchor.col;
            let pr = state.wb.sheets[s_idx].visual_to_physical_row(vr);
            let serial = today_excel_serial();
            state
                .wb
                .set_cell_with_undo(s_idx, pr, col, CellValue::Float(serial));
            state
                .wb
                .apply_style_to_range(s_idx, pr, pr, col, col, |st| {
                    st.num_fmt = NumberFormat::DateTr;
                });
            state.sync_formula_bar_from_selection();
            state.status_message = "Bugünün tarihi eklendi".to_string();
        }
        if big_btn(
            ui,
            pal,
            Icon::GlobeLang,
            "Bağlantı",
            "(Köprü)",
            state.hyperlink_dialog.open,
            false,
            true,
            "Aktif hücreye Web adresi (https://...) veya sayfa içi köprü (#Sayfa2!A1) ekle",
        )
        .clicked()
        {
            state.open_hyperlink_dialog();
        }
    });
}

fn draw_page_layout_ribbon(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) {
    let s_idx = state.wb.active_sheet;

    ribbon_group(ui, pal, "Sayfa Yapısı", |ui| {
        let is_land = state.wb.sheets[s_idx].page_setup.landscape;
        if big_btn(
            ui,
            pal,
            Icon::PrintHtml,
            "Yönlendirme",
            if is_land { "Yatay" } else { "Dikey" },
            is_land,
            false,
            true,
            "Yazdırma ve PDF sayfa yönünü Dikey / Yatay arasında değiştir",
        )
        .clicked()
        {
            state.wb.sheets[s_idx].page_setup.landscape = !is_land;
            state.wb.dirty = true;
            state.status_message = if !is_land {
                "Sayfa yönü Yatay (Landscape) yapıldı".to_string()
            } else {
                "Sayfa yönü Dikey (Portrait) yapıldı".to_string()
            };
        }

        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(2.0, 4.0);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Boyut:").font(regular_font(11.0)).color(pal.text_muted));
                let mut cur_paper = state.wb.sheets[s_idx].page_setup.paper_size;
                egui::ComboBox::from_id_salt("pl_paper_size")
                    .selected_text(cur_paper.label())
                    .width(74.0)
                    .show_ui(ui, |ui| {
                        for p in [
                            anvilgrid_core::PaperSize::A4,
                            anvilgrid_core::PaperSize::A3,
                            anvilgrid_core::PaperSize::Letter,
                        ] {
                            if ui.selectable_value(&mut cur_paper, p, p.label()).clicked() {
                                state.wb.sheets[s_idx].page_setup.paper_size = p;
                                state.wb.dirty = true;
                            }
                        }
                    });
            });
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Kenar:").font(regular_font(11.0)).color(pal.text_muted));
                let mut cur_margin = state.wb.sheets[s_idx].page_setup.margin_preset;
                egui::ComboBox::from_id_salt("pl_margin_preset")
                    .selected_text(cur_margin.label())
                    .width(74.0)
                    .show_ui(ui, |ui| {
                        for m in [
                            anvilgrid_core::MarginPreset::Normal,
                            anvilgrid_core::MarginPreset::Narrow,
                            anvilgrid_core::MarginPreset::Wide,
                        ] {
                            if ui.selectable_value(&mut cur_margin, m, m.label()).clicked() {
                                state.wb.sheets[s_idx].page_setup.margin_preset = m;
                                state.wb.dirty = true;
                            }
                        }
                    });
            });
        });

        let has_pa = state.wb.sheets[s_idx].effective_print_area().is_some();
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);
            if small_row_btn(
                ui,
                pal,
                Icon::BorderGrid,
                "Yazdırma Alanı Belirle",
                has_pa,
                true,
                166.0,
                "Seçili hücre aralığını yazdırma / PDF alanı olarak belirle",
            )
            .clicked()
            {
                state.set_print_area_from_selection();
            }
            if small_row_btn(
                ui,
                pal,
                Icon::ClearEraser,
                "Yazdırma Alanını Temizle",
                false,
                has_pa,
                166.0,
                "Özel yazdırma alanını kaldır (tüm sayfayı yazdır)",
            )
            .clicked()
            {
                state.clear_print_area();
            }
            if small_row_btn(
                ui,
                pal,
                Icon::PrintHtml,
                "Baskı Önizle",
                false,
                true,
                166.0,
                "Sayfa düzeni ayarlarıyla canlı baskı önizlemesini aç (Ctrl+P)",
            )
            .clicked()
            {
                state.open_print_dialog();
            }
        });

        let active_pr = state.wb.sheets[s_idx]
            .visual_to_physical_row(state.selection.anchor.row) as u32;
        let active_col_u32 = state.selection.anchor.col as u32;
        let has_break_here = state.wb.sheets[s_idx].manual_row_breaks.contains(&active_pr)
            || state.wb.sheets[s_idx].manual_col_breaks.contains(&active_col_u32);
        if big_btn(
            ui,
            pal,
            Icon::InsertRow,
            "Sayfa Sonu",
            "Ekle / Kaldır",
            has_break_here,
            false,
            true,
            "Aktif hücrede manuel yatay/dikey sayfa sonu ekle veya kaldır",
        )
        .clicked()
        {
            state.toggle_manual_page_break_at_active_cell();
        }
        if big_btn(
            ui,
            pal,
            Icon::PrintHtml,
            "Sayfa Sonu",
            "Önizleme",
            state.page_break_preview,
            false,
            true,
            "Yazdırma alanı ve manuel sayfa sonlarını ızgara üzerinde canlı görüntüle",
        )
        .clicked()
        {
            state.page_break_preview = !state.page_break_preview;
            state.status_message = if state.page_break_preview {
                "Sayfa Sonu Önizleme açıldı".to_string()
            } else {
                "Normal görünüm".to_string()
            };
        }
    });

    ribbon_group(ui, pal, "Sayfa Seçenekleri", |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(2.0, 3.0);
            ui.add_space(2.0);
            ui.checkbox(&mut state.show_gridlines, "Kılavuz Çizgileri");
            ui.checkbox(&mut state.show_headers, "Satır/Sütun Başlıkları");
            let mut fit = state.wb.sheets[s_idx].page_setup.fit_to_width;
            if ui.checkbox(&mut fit, "Sayfaya Sığdır (Baskı)").changed() {
                state.wb.sheets[s_idx].page_setup.fit_to_width = fit;
                state.wb.dirty = true;
            }
        });
    });

    ribbon_group(ui, pal, "Düzen & Ölçek", |ui| {
        let frozen = state.wb.sheets[s_idx].freeze_rows > 0 || state.wb.sheets[s_idx].freeze_cols > 0;
        if big_btn(
            ui,
            pal,
            Icon::FreezePanes,
            "Bölmeleri",
            "Dondur",
            frozen,
            false,
            true,
            "Seçili hücreye göre üst satırları ve sol sütunları dondur / çöz",
        )
        .clicked()
        {
            state.toggle_freeze_panes_smart();
        }
        if big_btn(
            ui,
            pal,
            Icon::AutoFit,
            "Sütunu",
            "Sığdır",
            false,
            false,
            true,
            "Seçili sütunları en uzun içeriğe göre otomatik genişlet",
        )
        .clicked()
        {
            auto_fit_selected_columns(state);
        }
        if big_btn(
            ui,
            pal,
            Icon::ZoomReset,
            "%100",
            "Ölçek",
            (state.zoom - 1.0).abs() < 0.01,
            false,
            true,
            "Görünümü %100 yap",
        )
        .clicked()
        {
            state.zoom = 1.0;
        }
    });
}

fn draw_formulas_ribbon(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) {
    ribbon_group(ui, pal, "İşlev Kitaplığı", |ui| {
        let fx_cat_tip = format!(
            "{} Türkçe/İngilizce işlev kataloğunu aç (TOPLA, EĞER, DÜŞEYARA, ÇAPRAZARA, ALTTOPLAM...)",
            anvilgrid_formula::FUNCTION_CATALOG.len()
        );
        if big_btn(
            ui,
            pal,
            Icon::FunctionFx,
            "İşlev",
            "Ekle",
            state.fx_dialog_open,
            false,
            true,
            &fx_cat_tip,
        )
        .clicked()
        {
            state.fx_dialog_open = true;
        }
        let lang_top = if state.turkish_formulas {
            "Türkçe"
        } else {
            "English"
        };
        let lang_bot = if state.turkish_formulas {
            "TOPLA / EĞER"
        } else {
            "SUM / IF"
        };
        if big_btn(
            ui,
            pal,
            Icon::GlobeLang,
            lang_top,
            lang_bot,
            true,
            false,
            true,
            "Formül dilini Türkçe ve İngilizce arasında değiştir",
        )
        .clicked()
        {
            state.turkish_formulas = !state.turkish_formulas;
            state.sync_formula_bar_from_selection();
        }
    });

    ribbon_group(ui, pal, "Otomatik Hesapla", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::AutoSum,
            "Otomatik",
            "Toplam",
            false,
            false,
            true,
            "Üst sayısal aralık için canlı =TOPLA(...) / =ALTTOPLAM(109; ...) formülü ekler (Alt+=)",
        )
        .clicked()
        {
            state.insert_quick_aggregate("SUM");
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);
            if small_row_btn(
                ui,
                pal,
                Icon::FunctionFx,
                "Ortalama",
                false,
                true,
                96.0,
                "Canlı =ORTALAMA(...) formülü ekle",
            )
            .clicked()
            {
                state.insert_quick_aggregate("AVG");
            }
            if small_row_btn(
                ui,
                pal,
                Icon::Decimals,
                "Sayıları Say",
                false,
                true,
                112.0,
                "Canlı =SAY(...) formülü ekle",
            )
            .clicked()
            {
                state.insert_quick_aggregate("COUNT");
            }
            if small_row_btn(
                ui,
                pal,
                Icon::SortDesc,
                "En Büyük (Mak)",
                false,
                true,
                112.0,
                "Canlı =MAK(...) formülü ekle",
            )
            .clicked()
            {
                state.insert_quick_aggregate("MAX");
            }
        });
        if big_btn(
            ui,
            pal,
            Icon::SortAsc,
            "En Küçük",
            "(Min)",
            false,
            false,
            true,
            "Canlı =MİN(...) formülü ekle",
        )
        .clicked()
        {
            state.insert_quick_aggregate("MIN");
        }
    });

    ribbon_group(ui, pal, "Tanımlı Adlar", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::TableSheet,
            "Ad",
            "Yöneticisi",
            state.name_manager_dialog.open,
            false,
            true,
            "Tanımlı Adlar (Defined Names): aralık ve sabit adları oluştur/yönet (ör. KDV_ORANI, SATISLAR)",
        )
        .clicked()
        {
            state.open_name_manager_for_selection();
        }
    });

    ribbon_group(ui, pal, "Denetleme & Hesaplama", |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);
            if small_row_btn(
                ui,
                pal,
                Icon::SortAsc,
                "Etkileyenleri İzle",
                false,
                true,
                122.0,
                "Aktif formülün beslendiği kaynak hücreleri mavi oklarla göster",
            )
            .clicked()
            {
                state.trace_active_precedents();
            }
            if small_row_btn(
                ui,
                pal,
                Icon::SortDesc,
                "Bağımlıları İzle",
                false,
                true,
                122.0,
                "Bu hücreye bağlı olan formülleri turuncu oklarla göster",
            )
            .clicked()
            {
                state.trace_active_dependents();
            }
            if small_row_btn(
                ui,
                pal,
                Icon::CancelX,
                "Okları Kaldır",
                false,
                !state.audit_arrows.is_empty(),
                122.0,
                "Formül izleme oklarını temizle",
            )
            .clicked()
            {
                state.audit_arrows.clear();
                state.status_message = "İzleme okları kaldırıldı".to_string();
            }
        });
        if big_btn(
            ui,
            pal,
            Icon::DataValidation,
            "Hata",
            "Denetimi",
            state.error_audit_dialog.open,
            false,
            true,
            "Sayfadaki tüm #DIV/0!, #REF!, #NAME?, #VALUE!, #N/A, #CYCLE! hatalarını listele",
        )
        .clicked()
        {
            state.open_error_audit();
        }
        if big_btn(
            ui,
            pal,
            Icon::FunctionFx,
            "Formülü",
            "Değerlendir",
            state.formula_eval_dialog.open,
            false,
            true,
            "Aktif hücredeki formülü adım adım değerlendir ve tüm başvurulan hücre değerlerini incele",
        )
        .clicked()
        {
            state.open_formula_eval_dialog();
        }
        if big_btn(
            ui,
            pal,
            Icon::InfoStats,
            "İzleme",
            "Penceresi",
            state.watch_window_open,
            false,
            true,
            "Seçtiğiniz hücrelerin canlı değerlerini ve formüllerini yüzen İzleme Penceresinde takip edin",
        )
        .clicked()
        {
            state.watch_window_open = !state.watch_window_open;
        }
        if big_btn(
            ui,
            pal,
            Icon::Search,
            "Formülleri",
            "Göster",
            state.show_formulas,
            false,
            true,
            "Hücrelerde sonuç yerine formül metnini göster",
        )
        .clicked()
        {
            state.show_formulas = !state.show_formulas;
        }
        if big_btn(
            ui,
            pal,
            Icon::Currency,
            "Borç / Alacak",
            "Bakiye",
            state.debit_credit_dialog.open,
            false,
            true,
            "Borç ve Alacak sütunlarından otomatik yürüyen bakiye formülleri ve ₺ biçimi oluştur",
        )
        .clicked()
        {
            state.open_debit_credit_dialog();
        }
        if big_btn(
            ui,
            pal,
            Icon::DataValidation,
            "Formül",
            "Koruması",
            state.formula_overwrite_guard,
            false,
            true,
            "Formül hücrelerinin üzerine yanlışlıkla düz veri yazılmadan önce onay uyarısı göster",
        )
        .clicked()
        {
            state.toggle_formula_overwrite_guard();
        }
        if big_btn(
            ui,
            pal,
            Icon::UpdateSync,
            "Şimdi",
            "Hesapla",
            false,
            false,
            true,
            "Tüm çalışma kitabındaki formülleri bağımlılık sırasıyla yeniden hesapla (F9)",
        )
        .clicked()
        {
            state.trigger_recalculate_all();
        }
    });
}

fn draw_data_ribbon(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) {
    let s_idx = state.wb.active_sheet;
    let active_col = state.selection.anchor.col;
    let filter_on = state.wb.active_sheet().filter.enabled;
    let has_rules = state.wb.active_sheet().filter.has_active_rules();
    let has_file = state.wb.file_path.is_some();

    // 1. Verileri Al ve Dönüştür
    ribbon_group(ui, pal, "Verileri Al ve Dönüştür", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::OpenFolder,
            "Verileri",
            "Al",
            false,
            false,
            true,
            "XLSX, XLSM, XLSB, XLS, ODS çalışma kitabı aç (Ctrl+O)",
        )
        .clicked()
        {
            state.start_open_file_dialog();
        }
        if big_btn(
            ui,
            pal,
            Icon::CsvImport,
            "Metin /",
            "CSV'den",
            false,
            false,
            true,
            "Büyük CSV / TSV / TXT dosyasını otomatik ayırıcı ve Türkçe kodlamayla aç",
        )
        .clicked()
        {
            state.start_open_csv_dialog();
        }
        if big_btn(
            ui,
            pal,
            Icon::Export,
            "Görünürleri",
            "Aktar",
            false,
            false,
            true,
            "Yalnızca aktif filtrede görünen satırları yeni XLSX veya CSV olarak kaydet",
        )
        .clicked()
        {
            state.export_visible_dialog();
        }
        if big_btn(
            ui,
            pal,
            Icon::UpdateSync,
            "Tümünü",
            "Yenile",
            false,
            false,
            has_file,
            "Açık dosyayı diskten yeniden yükle",
        )
        .clicked()
        {
            if let Some(p) = state.wb.file_path.clone() {
                state.open_path_async(p);
            }
        }
    });

    // 2. Sırala ve Filtre Uygula
    ribbon_group(ui, pal, "Sırala ve Filtre Uygula", |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(2.0, 4.0);
            ui.add_space(3.0);
            if mini_icon_btn(ui, pal, Icon::SortAsc, false, "Seçili sütunu A'dan Z'ye sırala")
                .clicked()
            {
                let t0 = std::time::Instant::now();
                state.sort_active_sheet(&[(active_col, true)], None);
                state.status_message =
                    format!("A'dan Z'ye sıralandı ({} ms)", t0.elapsed().as_millis());
            }
            if mini_icon_btn(ui, pal, Icon::SortDesc, false, "Seçili sütunu Z'den A'ya sırala")
                .clicked()
            {
                let t0 = std::time::Instant::now();
                state.sort_active_sheet(&[(active_col, false)], None);
                state.status_message =
                    format!("Z'den A'ya sıralandı ({} ms)", t0.elapsed().as_millis());
            }
        });

        if big_btn(
            ui,
            pal,
            Icon::SortCustom,
            "Sırala",
            "",
            state.sort_dialog.open,
            false,
            true,
            "Özel Sıralama: sütun, yön ve başlık satırı seç",
        )
        .clicked()
        {
            state.sort_dialog.col = active_col;
            state.sort_dialog.open = true;
        }

        if big_btn(
            ui,
            pal,
            Icon::Filter,
            "Filtre",
            "",
            filter_on,
            false,
            true,
            "Otomatik Filtreyi Aç / Kapat (Ctrl+Shift+L)",
        )
        .clicked()
        {
            state.wb.toggle_autofilter(s_idx);
        }

        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);
            if small_row_btn(
                ui,
                pal,
                Icon::FilterClear,
                "Temizle",
                false,
                has_rules,
                116.0,
                "Tüm aktif sütun filtrelerini temizle",
            )
            .clicked()
            {
                state.wb.clear_all_filters(s_idx);
                anvilgrid_formula::FormulaEngine::recalculate_subtotals(&mut state.wb, s_idx);
                state.scroll_y = 0.0;
                state.sync_formula_bar_from_selection();
                state.status_message = "Tüm filtreler temizlendi".to_string();
            }
            if small_row_btn(
                ui,
                pal,
                Icon::ReapplyFilter,
                "Yeniden Uygula",
                false,
                has_rules,
                116.0,
                "Aktif filtre kurallarını veriye yeniden uygula",
            )
            .clicked()
            {
                let t0 = std::time::Instant::now();
                state.wb.recompute_filter(s_idx);
                anvilgrid_formula::FormulaEngine::recalculate_subtotals(&mut state.wb, s_idx);
                state.sync_formula_bar_from_selection();
                state.status_message =
                    format!("Filtre yeniden uygulandı ({} ms)", t0.elapsed().as_millis());
            }
            if small_row_btn(
                ui,
                pal,
                Icon::FilterKeep,
                "Sadece Tut",
                false,
                has_rules,
                116.0,
                "Gizli satırları sil, yalnızca filtrelenenleri tut",
            )
            .clicked()
            {
                state.execute_keep_only_filtered_rows();
            }
        });

        if big_btn(
            ui,
            pal,
            Icon::FilterDelete,
            "Filtreleneni",
            "Sil",
            false,
            true,
            has_rules,
            "Aktif filtrede görünen satırları düşük RAM ile anında siler (başlık korunur)",
        )
        .clicked()
        {
            state.confirm_delete_filtered_open = true;
        }
        if big_btn(
            ui,
            pal,
            Icon::Filter,
            "Dilimleyici",
            "(Slicer)",
            !state.wb.active_sheet().slicers.is_empty(),
            false,
            true,
            "Seçili sütun için tıklanabilir canlı Veri Dilimleyici (Slicer) kartı ekler",
        )
        .clicked()
        {
            state.add_slicer_for_active_col();
        }
    });

    // 3. Veri Araçları
    ribbon_group(ui, pal, "Veri Araçları", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::TextToColumns,
            "Metni Sütuna",
            "Dönüştür",
            state.text_to_cols_dialog.open,
            false,
            true,
            "Seçili sütunu ayırıcıya (; , Tab |) göre yeni sütunlara böl",
        )
        .clicked()
        {
            state.text_to_cols_dialog.col = active_col;
            state.text_to_cols_dialog.open = true;
        }

        if big_btn(
            ui,
            pal,
            Icon::RemoveDuplicates,
            "Yinelenenleri",
            "Kaldır",
            state.remove_dups_dialog.open,
            false,
            true,
            "Seçtiğin sütunlara göre tekrar eden satırları kaldır",
        )
        .clicked()
        {
            let cc = state.wb.active_sheet().col_count();
            let (_, _, c0, c1) = state.selection.normalized();
            state.remove_dups_dialog.selected_cols =
                (0..cc).map(|c| c >= c0 && c <= c1).collect();
            state.remove_dups_dialog.open = true;
        }

        if big_btn(
            ui,
            pal,
            Icon::DataValidation,
            "Veri",
            "Doğrulama",
            state.validation_dialog.open || !state.wb.active_sheet().validations.is_empty(),
            false,
            true,
            "Seçili aralığa Açılır Liste veya Sayı Aralığı doğrulama kuralı ekle",
        )
        .clicked()
        {
            state.validation_dialog.open = true;
        }

        if big_btn(
            ui,
            pal,
            Icon::CondFormat,
            "Mükerrerleri",
            "Renklendir",
            false,
            false,
            true,
            "Seçili sütun/aralıktaki tekrar eden (mükerrer) kayıtları tek tıkla renklendirir ve sayar",
        )
        .clicked()
        {
            state.highlight_duplicates_in_selection();
        }

        if big_btn(
            ui,
            pal,
            Icon::Currency,
            "Borç / Alacak",
            "Bakiye",
            state.debit_credit_dialog.open,
            false,
            true,
            "Borç ve Alacak sütunlarından otomatik yürüyen bakiye (₺ #,##0.00) oluştur",
        )
        .clicked()
        {
            state.open_debit_credit_dialog();
        }

        if big_btn(
            ui,
            pal,
            Icon::Percent,
            "KDV /",
            "Tevkifat",
            state.vat_tevkifat_dialog.open,
            false,
            true,
            "Tek tıkla KDV Hariç/Dahil (%1, %10, %20) ve Tevkifat (2/10–9/10) formül sütunları oluştur",
        )
        .clicked()
        {
            state.open_vat_tevkifat_dialog();
        }

        if big_btn(
            ui,
            pal,
            Icon::TableSheet,
            "Tablo",
            "Karşılaştır",
            state.compare_sheets_dialog.open,
            false,
            true,
            "İki sayfa veya tabloyu karşılaştır: eksikler, yeniler, sayısal farklar ve tek tıkla rapor",
        )
        .clicked()
        {
            state.open_compare_sheets_dialog();
        }

        if big_btn(
            ui,
            pal,
            Icon::Decimals,
            "Metin Sayı",
            "Dönüştür",
            state.text_numbers_dialog.open,
            false,
            true,
            "Metin olarak saklanmış sayıları (1.250,50 / ₺ 500 / %12,5) algıla ve topluca gerçek sayıya dönüştür",
        )
        .clicked()
        {
            state.open_text_numbers_dialog();
        }

        if big_btn(
            ui,
            pal,
            Icon::CommandPalette,
            "Hızlı",
            "Doldurma",
            false,
            false,
            true,
            "Hızlı Doldurma (Ctrl+E): örnek hücreden sol sütun örüntüsünü algılayıp tüm sütunu otomatik doldurur",
        )
        .clicked()
        {
            state.run_flash_fill();
        }

        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);
            if small_row_btn(
                ui,
                pal,
                Icon::TrimClean,
                "Boşlukları Temizle",
                false,
                true,
                126.0,
                "Seçili sütun(lar)daki baş/son ve fazla boşlukları temizler (KIRP)",
            )
            .clicked()
            {
                let (_, _, c0, c1) = state.selection.normalized();
                let cols: Vec<usize> = (c0..=c1).collect();
                let t0 = std::time::Instant::now();
                let n = state.wb.trim_columns_whitespace(s_idx, &cols);
                state.sync_formula_bar_from_selection();
                state.status_message = format!(
                    "{} hücrede fazla boşluk temizlendi ({} ms)",
                    n,
                    t0.elapsed().as_millis()
                );
            }
            if small_row_btn(
                ui,
                pal,
                Icon::DeleteEmptyRows,
                "Boş Satırları Sil",
                false,
                true,
                126.0,
                "Sayfadaki tamamen boş satırları tek tıkla siler (Ctrl+Z ile geri alınabilir)",
            )
            .clicked()
            {
                let _ = state.execute_delete_empty_rows();
            }
            if small_row_btn(
                ui,
                pal,
                Icon::DeleteRow,
                "Seçili Satırı Sil",
                false,
                true,
                126.0,
                "Fareyle seçili görünür satır(lar)ı siler (Ctrl+-)",
            )
            .clicked()
            {
                state.delete_selected_rows();
            }
        });
    });

    // 4. Analiz & Tahmin
    ribbon_group(ui, pal, "Analiz & Tahmin", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::PivotTable,
            "Pivot Alan",
            "Listesi",
            state.pivot_panel_open,
            false,
            true,
            "Canlı etkileşimli Pivot Alan Listesi yan panelini aç / kapat",
        )
        .clicked()
        {
            state.open_or_toggle_pivot_panel();
        }
        if big_btn(
            ui,
            pal,
            Icon::FunctionFx,
            "Hedef Ara",
            "(Goal Seek)",
            state.goal_seek_dialog.open,
            false,
            true,
            "Durum Çözümlemesi → Hedef Ara: hedef formül değerine ulaşmak için giriş hücresini otomatik çöz",
        )
        .clicked()
        {
            state.open_goal_seek_dialog();
        }
        if big_btn(
            ui,
            pal,
            Icon::TableSheet,
            "Senaryo",
            "Yöneticisi",
            state.scenario_dialog.open,
            false,
            true,
            "İyimser / Baz / Kötümser senaryoları kaydedin, canlı uygulayın veya karşılaştırmalı Özet Rapor oluşturun",
        )
        .clicked()
        {
            state.open_scenario_manager();
        }
        if big_btn(
            ui,
            pal,
            Icon::InfoStats,
            "Veri",
            "Tablosu",
            state.data_table_dialog.open,
            false,
            true,
            "1 veya 2 değişkenli Duyarlılık / Ne Olur Analizi matrisi oluşturun",
        )
        .clicked()
        {
            state.open_data_table_dialog();
        }
        if big_btn(
            ui,
            pal,
            Icon::InfoStats,
            "Sütun",
            "Özeti",
            state.col_summary_dialog.open,
            false,
            true,
            "Seçili sütunun benzersiz sayısı, boş sayısı, toplam/ortalama ve en sık değerlerini göster",
        )
        .clicked()
        {
            state.col_summary_dialog.col = active_col;
            state.col_summary_dialog.summary = state.wb.column_summary(s_idx, active_col, true);
            state.col_summary_dialog.open = true;
        }
        if big_btn(
            ui,
            pal,
            Icon::Search,
            "Bul ve",
            "Değiştir",
            state.find_dialog.open,
            false,
            true,
            "Bul ve Değiştir (Ctrl+H)",
        )
        .clicked()
        {
            state.find_dialog.open = true;
            state.find_dialog.replace_mode = true;
        }
    });

    // 5. Ana Hat (Satır Gruplandırma / Daralt / Genişlet / Alt Toplam)
    ribbon_group(ui, pal, "Ana Hat", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::AutoSum,
            "Alt",
            "Toplam",
            state.subtotal_dialog.open,
            false,
            true,
            "Seçili gruplama sütunundaki her değişiklikte canlı SUBTOTAL satırları ve Genel Toplam ekle",
        )
        .clicked()
        {
            state.open_subtotal_dialog();
        }
        let has_groups = !state.wb.sheets[s_idx].row_groups.is_empty();
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);
            if small_row_btn(
                ui,
                pal,
                Icon::InsertRow,
                "Gruplandır",
                false,
                true,
                96.0,
                "Seçili satırları daraltılabilir Ana Hat grubu yap",
            )
            .clicked()
            {
                let (r0, r1, _, _) = state.selection.normalized();
                let pr0 = state.wb.sheets[s_idx].visual_to_physical_row(r0);
                let pr1 = state.wb.sheets[s_idx].visual_to_physical_row(r1);
                state.wb.sheets[s_idx].group_rows(pr0, pr1);
                state.wb.dirty = true;
                state.status_message = format!("Satır {}-{} gruplandırıldı", pr0.min(pr1) + 1, pr0.max(pr1) + 1);
            }
            if small_row_btn(
                ui,
                pal,
                Icon::DeleteRow,
                "Grubu Çöz",
                false,
                has_groups,
                96.0,
                "Seçili satırlardaki Ana Hat grubunu kaldır",
            )
            .clicked()
            {
                let (r0, r1, _, _) = state.selection.normalized();
                let pr0 = state.wb.sheets[s_idx].visual_to_physical_row(r0);
                let pr1 = state.wb.sheets[s_idx].visual_to_physical_row(r1);
                let removed = state.wb.sheets[s_idx].ungroup_rows(pr0, pr1);
                if removed > 0 {
                    state.wb.dirty = true;
                    state.status_message = format!("{} satır grubu çözüldü", removed);
                }
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(3.0, 0.0);
                if small_row_btn(
                    ui,
                    pal,
                    Icon::ZoomOut,
                    "Daralt",
                    false,
                    has_groups,
                    66.0,
                    "Tüm gruplandırılmış satırları gizle (daralt)",
                )
                .clicked()
                {
                    let n = state.wb.sheets[s_idx].set_all_row_groups_collapsed(true);
                    state.status_message = format!("{} gruplu satır daraltıldı", n);
                }
                if small_row_btn(
                    ui,
                    pal,
                    Icon::ZoomIn,
                    "Aç",
                    false,
                    has_groups,
                    50.0,
                    "Tüm gruplandırılmış satırları göster (genişlet)",
                )
                .clicked()
                {
                    let n = state.wb.sheets[s_idx].set_all_row_groups_collapsed(false);
                    state.status_message = format!("{} gruplu satır genişletildi", n);
                }
            });
        });
    });
}

fn draw_review_ribbon(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) {
    let s_idx = state.wb.active_sheet;
    let vr = state.selection.anchor.row;
    let col = state.selection.anchor.col;
    let pr = state.wb.sheets[s_idx].visual_to_physical_row(vr);
    let has_note = state.wb.sheets[s_idx]
        .comments
        .contains_key(&(pr as u32, col as u32));

    ribbon_group(ui, pal, "Notlar & Açıklamalar", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::CommentNote,
            if has_note { "Notu" } else { "Not" },
            if has_note { "Düzenle" } else { "Ekle" },
            has_note,
            false,
            true,
            "Aktif hücreye açıklama notu ekle veya mevcut notu düzenle (üzerine gelince görünür)",
        )
        .clicked()
        {
            state.comment_dialog.phys_row = pr;
            state.comment_dialog.col = col;
            state.comment_dialog.text = state.wb.sheets[s_idx]
                .comments
                .get(&(pr as u32, col as u32))
                .cloned()
                .unwrap_or_default();
            state.comment_dialog.open = true;
        }
        if big_btn(
            ui,
            pal,
            Icon::ClearEraser,
            "Notu",
            "Sil",
            false,
            false,
            has_note,
            "Aktif hücredeki açıklama notunu kaldır",
        )
        .clicked()
        {
            state.wb.sheets[s_idx].comments.remove(&(pr as u32, col as u32));
            state.wb.dirty = true;
            state.status_message = "Hücre notu silindi".to_string();
        }
    });

    ribbon_group(ui, pal, "Koruma", |ui| {
        let is_prot = state.wb.sheets[s_idx].protected;
        if big_btn(
            ui,
            pal,
            Icon::DataValidation,
            if is_prot { "Korumayı" } else { "Sayfayı" },
            if is_prot { "Kaldır" } else { "Koru" },
            is_prot,
            false,
            true,
            "Aktif sayfayı (veya yalnızca formül hücrelerini) yanlışlıkla düzenlenmeye karşı kilitle / aç",
        )
        .clicked()
        {
            state.protect_sheet_dialog.formulas_only =
                state.wb.sheets[s_idx].protect_formulas_only;
            state.protect_sheet_dialog.password_input.clear();
            state.protect_sheet_dialog.error_msg.clear();
            state.protect_sheet_dialog.open = true;
        }
        if big_btn(
            ui,
            pal,
            Icon::FunctionFx,
            "Formül",
            "Koruması",
            state.formula_overwrite_guard,
            false,
            true,
            "Formül hücresini düz veri/Sil ile değiştirmeden önce onay uyarısı göster",
        )
        .clicked()
        {
            state.toggle_formula_overwrite_guard();
        }
    });

    ribbon_group(ui, pal, "Çalışma Kitabı", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::TableSheet,
            "Tablo",
            "Karşılaştır",
            state.compare_sheets_dialog.open,
            false,
            true,
            "İki sayfayı veya tabloyu karşılaştır ve fark raporu oluştur",
        )
        .clicked()
        {
            state.open_compare_sheets_dialog();
        }
        if big_btn(
            ui,
            pal,
            Icon::InfoStats,
            "Kitap",
            "İstatistikleri",
            state.stats_modal_open,
            false,
            true,
            "Satır, sütun, metin havuzu ve bellek kullanım istatistiklerini göster",
        )
        .clicked()
        {
            state.stats_modal_open = true;
        }
        if big_btn(
            ui,
            pal,
            Icon::Search,
            "Bul ve",
            "Değiştir",
            state.find_dialog.open,
            false,
            true,
            "Metin ara ve değiştir",
        )
        .clicked()
        {
            state.find_dialog.open = true;
            state.find_dialog.replace_mode = true;
        }
    });
}

fn draw_view_ribbon(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) {
    let s_idx = state.wb.active_sheet;

    ribbon_group(ui, pal, "Tema", |ui| {
        let icon = if state.theme_mode.is_dark() {
            Icon::ThemeSun
        } else {
            Icon::ThemeMoon
        };
        if big_btn(
            ui,
            pal,
            icon,
            "Mod",
            "Değiştir",
            state.theme_mode.is_dark(),
            false,
            true,
            "Koyu / Açık Mod hızlı geçişi",
        )
        .clicked()
        {
            state.toggle_theme();
        }
        if big_btn(
            ui,
            pal,
            Icon::SettingsGear,
            "Temalar",
            "(5 Tema)",
            state.settings_open && state.settings_category == crate::settings::SettingsCategory::General,
            false,
            true,
            "5 Anvil teması (Koyu, Koyu Gri, Renkli, Beyaz, Gece Mavisi) ve Seçenekler",
        )
        .clicked()
        {
            state.settings_category = crate::settings::SettingsCategory::General;
            state.settings_open = true;
        }
    });

    ribbon_group(ui, pal, "Göster", |ui| {
        ui.vertical(|ui| {
            ui.add_space(6.0);
            if ui.checkbox(&mut state.show_gridlines, "Kılavuz Çizgileri").changed() {
                state.settings.show_gridlines = state.show_gridlines;
            }
            ui.add_space(4.0);
            if ui.checkbox(&mut state.show_formula_bar, "Formül Çubuğu").changed() {
                state.settings.show_formula_bar = state.show_formula_bar;
            }
        });
        ui.add_space(6.0);
        ui.vertical(|ui| {
            ui.add_space(6.0);
            if ui.checkbox(&mut state.show_headers, "Başlıklar").changed() {
                state.settings.show_headers = state.show_headers;
            }
            ui.add_space(4.0);
            if ui
                .checkbox(&mut state.highlight_active_crosshair, "Çapraz Odak")
                .on_hover_text("Aktif satır ve sütunu hafif zümrüt tonuyla vurgula")
                .changed()
            {
                state.settings.highlight_active_crosshair = state.highlight_active_crosshair;
                crate::persistence::save_settings(&state.settings);
            }
        });
        ui.add_space(6.0);
        if big_btn(
            ui,
            pal,
            Icon::PrintHtml,
            "Sayfa Sonu",
            "Önizleme",
            state.page_break_preview,
            false,
            true,
            "Yazdırma sınırlarını mavi kesikli çizgiler ve Sayfa 1/2 filigranıyla göster",
        )
        .clicked()
        {
            state.page_break_preview = !state.page_break_preview;
            state.status_message = if state.page_break_preview {
                "Sayfa Sonu Önizleme açıldı".to_string()
            } else {
                "Normal görünüm".to_string()
            };
        }
    });

    ribbon_group(ui, pal, "Yakınlaştır", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::ZoomIn,
            "Yakınlaştır",
            "",
            false,
            false,
            true,
            "Yakınlaştırmayı +%10 artır",
        )
        .clicked()
        {
            state.zoom = (state.zoom + 0.1).min(2.5);
        }
        if big_btn(
            ui,
            pal,
            Icon::ZoomOut,
            "Uzaklaştır",
            "",
            false,
            false,
            true,
            "Yakınlaştırmayı -%10 azalt",
        )
        .clicked()
        {
            state.zoom = (state.zoom - 0.1).max(0.5);
        }
        if big_btn(
            ui,
            pal,
            Icon::ZoomReset,
            "%100",
            "",
            (state.zoom - 1.0).abs() < 0.01,
            false,
            true,
            "Varsayılan %100 görünüm",
        )
        .clicked()
        {
            state.zoom = 1.0;
        }
    });

    ribbon_group(ui, pal, "Pencere", |ui| {
        let fr = state.wb.sheets[s_idx].freeze_rows;
        let fc = state.wb.sheets[s_idx].freeze_cols;
        let frozen = fr > 0 || fc > 0;
        if big_btn(
            ui,
            pal,
            Icon::FreezePanes,
            "Bölmeleri",
            "Dondur",
            frozen,
            false,
            true,
            "A1'deyken 1. satırı; başka hücredeyken üstündeki satırları ve solundaki sütunları dondurur / çözer",
        )
        .clicked()
        {
            state.toggle_freeze_panes_smart();
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);
            if small_row_btn(
                ui,
                pal,
                Icon::FreezePanes,
                "Üst Satırı Dondur",
                fr == 1 && fc == 0,
                true,
                128.0,
                "1. başlık satırını sabitler",
            )
            .clicked()
            {
                state.wb.sheets[s_idx].freeze_rows = if fr == 1 && fc == 0 { 0 } else { 1 };
                state.wb.sheets[s_idx].freeze_cols = 0;
                state.wb.dirty = true;
                state.status_message = if state.wb.sheets[s_idx].freeze_rows == 1 {
                    "Üst satır donduruldu".to_string()
                } else {
                    "Bölme dondurma kaldırıldı".to_string()
                };
            }
            if small_row_btn(
                ui,
                pal,
                Icon::FreezePanes,
                "İlk Sütunu Dondur",
                fc == 1 && fr == 0,
                true,
                128.0,
                "A sütununu yatay kaydırmada sabitler",
            )
            .clicked()
            {
                state.wb.sheets[s_idx].freeze_cols = if fc == 1 && fr == 0 { 0 } else { 1 };
                state.wb.sheets[s_idx].freeze_rows = 0;
                state.wb.dirty = true;
                state.status_message = if state.wb.sheets[s_idx].freeze_cols == 1 {
                    "İlk sütun (A) donduruldu".to_string()
                } else {
                    "Bölme dondurma kaldırıldı".to_string()
                };
            }
            if small_row_btn(
                ui,
                pal,
                Icon::CancelX,
                "Bölmeleri Çöz",
                false,
                frozen,
                128.0,
                "Tüm dondurulmuş satır ve sütunları serbest bırakır",
            )
            .clicked()
            {
                state.wb.sheets[s_idx].freeze_rows = 0;
                state.wb.sheets[s_idx].freeze_cols = 0;
                state.wb.dirty = true;
                state.status_message = "Bölme dondurma kaldırıldı".to_string();
            }
        });
        if big_btn(
            ui,
            pal,
            Icon::BorderGrid,
            "Böl",
            "(Split)",
            state.split_view_enabled,
            false,
            true,
            "Ekranı bağımsız kaydırılabilir üst ve alt iki bölmeye ayır (büyük tablolarda karşılaştırma için)",
        )
        .clicked()
        {
            state.split_view_enabled = !state.split_view_enabled;
            if state.split_view_enabled {
                state.side_by_side_enabled = false;
                state.split_scroll_y = state.scroll_y;
                state.status_message =
                    "Bölünmüş Görünüm (Split View) açıldı — üst ve alt bölmeyi bağımsız kaydırabilirsiniz"
                        .to_string();
            } else {
                state.status_message = "Bölünmüş Görünüm kapatıldı".to_string();
            }
        }
        if big_btn(
            ui,
            pal,
            Icon::TableSheet,
            "Yan Yana",
            "İki Sayfa",
            state.side_by_side_enabled,
            false,
            true,
            "İki farklı çalışma sayfasını aynı pencerede yan yana açıp eşzamanlı kaydırarak karşılaştır",
        )
        .clicked()
        {
            state.toggle_side_by_side_view();
        }
        if state.side_by_side_enabled {
            ui.vertical(|ui| {
                ui.add_space(16.0);
                ui.checkbox(&mut state.side_by_side_sync_scroll, "Eşzamanlı Kaydır")
                    .on_hover_text("Her iki sayfanın dikey kaydırmasını senkronize et");
            });
        }
    });
}

// ======================= YARDIMCI İŞLEMLER =======================

fn insert_row_above_selection(state: &mut AppState) {
    let s_idx = state.wb.active_sheet;
    let vr = state.selection.anchor.row;
    let pr = state.wb.sheets[s_idx].visual_to_physical_row(vr);
    state.insert_rows_at(pr, 1);
}

fn auto_fit_selected_columns(state: &mut AppState) {
    let s_idx = state.wb.active_sheet;
    let (_, _, c0, c1) = state.selection.normalized();
    for c in c0..=c1 {
        state.wb.sheets[s_idx].auto_fit_col(c, &state.wb.string_pool, &state.wb.style_table);
    }
    state.status_message = "Sütun genişliği içeriğe göre ayarlandı".to_string();
}

fn today_excel_serial() -> f64 {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Türkiye (UTC+3) için gün kaymasını önlemek adına yerel offset +3 saat ekle
    let days = (secs + 3 * 3600) / 86_400;
    (days + 25_569) as f64
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else {
        let cut: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{}…", cut)
    }
}

/// Alt tuşuyla açılan Şerit KeyTips klavye rozetlerini çizer (GridCraft / Office standardı).
fn paint_keytip_badge(ctx: &egui::Context, anchor: Pos2, letters: &str, pal: &ExcelPalette) {
    let painter = ctx.layer_painter(egui::LayerId::new(
        Order::Tooltip,
        Id::new("anvilgrid_ribbon_keytips"),
    ));
    let galley = painter.layout_no_wrap(letters.to_string(), bold_font(10.0), Color32::WHITE);
    let sz = galley.size() + Vec2::new(8.0, 3.0);
    let rect = Rect::from_center_size(Pos2::new(anchor.x, anchor.y + 4.0), sz);
    painter.rect_filled(rect, CornerRadius::same(3), Color32::from_rgb(24, 28, 36));
    painter.rect_stroke(
        rect,
        CornerRadius::same(3),
        Stroke::new(1.0_f32, pal.excel_green_bright),
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.min + Vec2::new(4.0, 1.5), galley, Color32::WHITE);
}

/// Sağ üst Fluent pencere kontrol düğmeleri (`−` Simge Durumu, `□`/`❐` Ekranı Kapla/Geri Yükle, `×` Kapat).
/// `right_to_left` düzeni içinde çağrılır ve kapladığı toplam dikdörtgeni döndürür.
pub fn draw_window_control_buttons(
    ui: &mut Ui,
    ctx: &egui::Context,
    icon_col: Color32,
    light_top: bool,
    is_maximized: bool,
) -> Rect {
    let prev_spacing = ui.spacing().item_spacing.x;
    ui.spacing_mut().item_spacing.x = 0.0;
    let btn_sz = Vec2::new(36.0, 36.0);
    let hover_neutral = if light_top {
        Color32::from_rgba_unmultiplied(15, 23, 42, 18)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 26)
    };
    let close_red = Color32::from_rgb(196, 43, 28);

    // 1. Kapat (`×`) — en sağda
    let (r_close, resp_close) = ui.allocate_exact_size(btn_sz, Sense::click());
    if resp_close.hovered() {
        ui.painter().rect_filled(r_close, 0.0, close_red);
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let cc = r_close.center();
    let x_col = if resp_close.hovered() { Color32::WHITE } else { icon_col };
    let x_st = Stroke::new(1.3_f32, x_col);
    ui.painter().line_segment([Pos2::new(cc.x - 4.5, cc.y - 4.5), Pos2::new(cc.x + 4.5, cc.y + 4.5)], x_st);
    ui.painter().line_segment([Pos2::new(cc.x + 4.5, cc.y - 4.5), Pos2::new(cc.x - 4.5, cc.y + 4.5)], x_st);
    if resp_close.on_hover_text("Kapat (Alt+F4)").clicked() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    // 2. Ekranı Kapla / Geri Yükle (`□` / `❐`)
    let (r_max, resp_max) = ui.allocate_exact_size(btn_sz, Sense::click());
    if resp_max.hovered() {
        ui.painter().rect_filled(r_max, 0.0, hover_neutral);
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let mc = r_max.center();
    let m_st = Stroke::new(1.2_f32, icon_col);
    if is_maximized {
        // Üst üste binen çift pencere simgesi (Geri Yükle)
        let front = Rect::from_center_size(Pos2::new(mc.x - 1.0, mc.y + 1.0), Vec2::splat(7.5));
        ui.painter().rect_stroke(front, 0.0, m_st, egui::StrokeKind::Inside);
        ui.painter().line_segment([Pos2::new(front.min.x + 2.0, front.min.y - 2.0), Pos2::new(front.max.x + 2.0, front.min.y - 2.0)], m_st);
        ui.painter().line_segment([Pos2::new(front.max.x + 2.0, front.min.y - 2.0), Pos2::new(front.max.x + 2.0, front.max.y - 2.0)], m_st);
    } else {
        let sq = Rect::from_center_size(mc, Vec2::splat(9.0));
        ui.painter().rect_stroke(sq, 0.0, m_st, egui::StrokeKind::Inside);
    }
    let max_tip = if is_maximized { "Önceki Boyut" } else { "Ekranı Kapla" };
    if resp_max.on_hover_text(max_tip).clicked() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_maximized));
    }

    // 3. Simge Durumuna Küçült (`−`)
    let (r_min, resp_min) = ui.allocate_exact_size(btn_sz, Sense::click());
    if resp_min.hovered() {
        ui.painter().rect_filled(r_min, 0.0, hover_neutral);
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let nc = r_min.center();
    ui.painter().line_segment(
        [Pos2::new(nc.x - 5.0, nc.y), Pos2::new(nc.x + 5.0, nc.y)],
        Stroke::new(1.25_f32, icon_col),
    );
    if resp_min.on_hover_text("Simge Durumuna Küçült").clicked() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
    }

    ui.spacing_mut().item_spacing.x = prev_spacing;
    r_min.union(r_close)
}

/// Çerçevesiz (`with_decorations(false)`) pencerede 8 yönlü kenar/köşe yeniden boyutlandırma.
pub fn handle_borderless_window_resize(ctx: &egui::Context) {
    let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    if is_max {
        return;
    }
    let (hover_pos, primary_pressed, any_down) = ctx.input(|i| {
        (
            i.pointer.hover_pos(),
            i.pointer.primary_pressed(),
            i.pointer.any_down(),
        )
    });
    let Some(pos) = hover_pos else {
        return;
    };
    let screen = ctx.screen_rect();
    let edge = 5.0_f32;
    let corner = 10.0_f32;
    let left = pos.x <= screen.min.x + edge;
    let right = pos.x >= screen.max.x - edge;
    let top = pos.y <= screen.min.y + 3.5;
    let bottom = pos.y >= screen.max.y - edge;
    let near_left = pos.x <= screen.min.x + corner;
    let near_right = pos.x >= screen.max.x - corner;
    let near_top = pos.y <= screen.min.y + 3.5;
    let near_bottom = pos.y >= screen.max.y - corner;

    // Sağ üstteki Kapat (`×`) butonuna tıklamayı engellememek için yalnızca en dış 2.5px kenarda NE boyutu ver
    let in_close_zone = pos.x >= screen.max.x - 36.0 && pos.y <= screen.min.y + 36.0;
    let dir = if (left && near_top) || (top && near_left) {
        Some(egui::ResizeDirection::NorthWest)
    } else if (!in_close_zone && ((right && near_top) || (top && near_right)))
        || (pos.x >= screen.max.x - 2.5 && pos.y <= screen.min.y + 2.5)
    {
        Some(egui::ResizeDirection::NorthEast)
    } else if (left && near_bottom) || (bottom && near_left) {
        Some(egui::ResizeDirection::SouthWest)
    } else if (right && near_bottom) || (bottom && near_right) {
        Some(egui::ResizeDirection::SouthEast)
    } else if left {
        Some(egui::ResizeDirection::West)
    } else if right && !in_close_zone {
        Some(egui::ResizeDirection::East)
    } else if top && !in_close_zone {
        Some(egui::ResizeDirection::North)
    } else if bottom {
        Some(egui::ResizeDirection::South)
    } else {
        None
    };

    if let Some(d) = dir {
        let cursor = match d {
            egui::ResizeDirection::North | egui::ResizeDirection::South => egui::CursorIcon::ResizeVertical,
            egui::ResizeDirection::East | egui::ResizeDirection::West => egui::CursorIcon::ResizeHorizontal,
            egui::ResizeDirection::NorthWest | egui::ResizeDirection::SouthEast => egui::CursorIcon::ResizeNwSe,
            egui::ResizeDirection::NorthEast | egui::ResizeDirection::SouthWest => egui::CursorIcon::ResizeNeSw,
        };
        if !any_down || primary_pressed {
            ctx.set_cursor_icon(cursor);
        }
        if primary_pressed {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(d));
        }
    }
}


