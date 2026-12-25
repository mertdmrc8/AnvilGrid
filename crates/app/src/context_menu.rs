//! AnvilGrid bağlam duyarlı sağ tık menüleri (Hücre, Satır Başlığı, Sütun Başlığı)
//! ve Hücre bağlamında menünün hemen üstünde açılan kompakt Mini Biçimlendirme Çubuğu.
//!
//! v9.4.0: Sıfır kaydırmalı Obsidian Bento hiyerarşisi — sık kullanılan komutlar (`Kes`, `Kopyala`,
//! `Yapıştır`, `Özel Yapıştır ▸`) her zaman en üstte sabit; `Ekle ▸`, `Sil ▸`, `Temizle ▸`,
//! `Sırala & Filtrele ▸` temiz yan alt menülerle açılır; 4 köşe ekran sınırlaması garantilidir.

use egui::{
    Align2, Color32, CornerRadius, Frame, Id, Margin, Order, Pos2, Rect, Response, Sense, Stroke,
    Ui, Vec2,
};
use anvilgrid_core::{
    BorderLine, CellBorders, CellStyle, ColumnFilterRule, HAlign, NumberFormat,
};

use crate::icons::{paint_icon, Icon};
use crate::state::{AppState, PasteSpecialMode};
use crate::theme::{bold_font, regular_font, ExcelPalette};

/// Sağ tık menüsünün hangi bölge üzerinde açıldığını belirtir.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextMenuTarget {
    Cell { phys_row: usize, col: usize },
    RowHeader { phys_row: usize },
    ColHeader { col: usize },
}

/// Hücre sağ tık menüsünde açılabilen yan alt menüler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextSubmenu {
    PasteSpecial,
    Insert,
    Delete,
    Clear,
    SortFilter,
}

#[derive(Clone, Debug)]
pub struct ContextMenuState {
    pub target: ContextMenuTarget,
    pub pos: Pos2,
    #[allow(dead_code)]
    pub search_query: String,
    pub just_opened: bool,
    #[allow(dead_code)]
    pub pick_from_list_open: bool,
    #[allow(dead_code)]
    pub col_unique_preview: Vec<String>,
    /// Son karede çizilen Mini Toolbar (`Cell` için `Some`, `RowHeader`/`ColHeader` için `None`) ve Ana Menü dikdörtgeni.
    pub last_mini_rect: Option<Rect>,
    pub last_menu_rect: Option<Rect>,
}

/// Sağ tık menüsünü ve (yalnızca Hücre bağlamında) üstündeki Mini Biçimlendirme Çubuğunu çizer.
pub fn draw_context_menu(ctx: &egui::Context, state: &mut AppState) {
    let Some(menu_snapshot) = state.context_menu.clone() else {
        return;
    };

    // Tek aktif açılır menü kuralı
    state.active_ribbon_popup = None;
    state.filter_popup = None;

    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.context_menu = None;
        state.context_menu_submenu = None;
        return;
    }

    let pal = state.palette();
    let screen = ctx.screen_rect();
    let is_cell = matches!(menu_snapshot.target, ContextMenuTarget::Cell { .. });
    let menu_w = 242.0_f32;
    let mini_w = 286.0_f32;
    let est_mini_h = if is_cell { 66.0_f32 } else { 0.0_f32 };
    let est_menu_h = match menu_snapshot.target {
        ContextMenuTarget::Cell { .. } => 296.0_f32,
        ContextMenuTarget::RowHeader { .. } => 316.0_f32,
        ContextMenuTarget::ColHeader { .. } => 316.0_f32,
    };
    let max_scroll_h = (screen.height() - est_mini_h - 24.0).clamp(150.0, 420.0);
    let est_total_h = if is_cell {
        est_mini_h + 6.0 + est_menu_h.min(max_scroll_h + 12.0)
    } else {
        est_menu_h.min(max_scroll_h + 12.0)
    };
    let outer_w = if is_cell { mini_w } else { menu_w + 14.0 };

    // 4 köşe güvenli ekran sınırlaması: üst komutlar (`Kes`) HER ZAMAN görünür kalır!
    let safe_bounds = screen.shrink(6.0);
    let stack_x = menu_snapshot
        .pos
        .x
        .min(safe_bounds.max.x - outer_w)
        .max(safe_bounds.min.x);
    let desired_stack_y = if is_cell {
        menu_snapshot.pos.y - est_mini_h - 6.0
    } else {
        menu_snapshot.pos.y
    };
    let stack_y = desired_stack_y
        .min(safe_bounds.max.y - est_total_h)
        .max(safe_bounds.min.y);
    let stack_pos = Pos2::new(stack_x.round(), stack_y.round());

    let mut close_now = false;
    let active_st = state.active_cell_style();
    let mut mini_rect_out: Option<Rect> = None;
    let mut menu_rect_out = Rect::NOTHING;
    let mut submenu_anchor_y: Option<f32> = None;
    let open_seq = state.context_menu_open_seq;

    let stack_area = egui::Area::new(Id::new("excel_context_menu_stack"))
        .order(Order::Foreground)
        .fixed_pos(stack_pos)
        .constrain_to(safe_bounds)
        .show(ctx, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(0.0, 0.0);

                // 1. MİNİ BİÇİMLENDİRME ÇUBUĞU (Yalnızca Hücre sağ tıkında — Satır/Sütun başlığında gizli!)
                if is_cell {
                    let mini_frame = Frame::new()
                        .fill(pal.ribbon_card_bg)
                        .stroke(Stroke::new(1.0_f32, pal.ribbon_border))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(7, 5))
                        .shadow(egui::Shadow {
                            offset: [0, 4],
                            blur: 14,
                            spread: 0,
                            color: Color32::from_black_alpha(if pal.dark { 135 } else { 36 }),
                        })
                        .show(ui, |ui| {
                            ui.set_width(mini_w - 14.0);
                            // Satır 1: Font adı, Boyut, A↑, A↓, Para Birimi, %, Ondalık, Birleştir
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(3.0, 2.0);
                                let font_lbl = truncate_str(&active_st.font_name, 10);
                                let (fr, f_resp) =
                                    ui.allocate_exact_size(Vec2::new(76.0, 22.0), Sense::click());
                                if f_resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                ui.painter().rect_filled(
                                    fr,
                                    CornerRadius::same(3),
                                    if f_resp.hovered() {
                                        pal.btn_hover_bg
                                    } else {
                                        pal.input_bg
                                    },
                                );
                                ui.painter().rect_stroke(
                                    fr,
                                    CornerRadius::same(3),
                                    Stroke::new(
                                        1.0_f32,
                                        if f_resp.hovered() {
                                            pal.excel_green_bright
                                        } else {
                                            pal.input_border
                                        },
                                    ),
                                    egui::StrokeKind::Inside,
                                );
                                ui.painter().text(
                                    Pos2::new(fr.min.x + 5.0, fr.center().y.round()),
                                    Align2::LEFT_CENTER,
                                    font_lbl,
                                    regular_font(11.0),
                                    pal.text_primary,
                                );
                                if f_resp
                                    .on_hover_text("Yazı Tipi ve Biçim Ayarlarını Aç (Ctrl+1)")
                                    .clicked()
                                {
                                    state.open_format_cells_dialog();
                                    state.format_cells_dialog.tab =
                                        crate::state::FormatCellsTab::Font;
                                    close_now = true;
                                }

                                let (sr, s_resp) =
                                    ui.allocate_exact_size(Vec2::new(28.0, 22.0), Sense::click());
                                if s_resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                ui.painter().rect_filled(
                                    sr,
                                    CornerRadius::same(3),
                                    if s_resp.hovered() {
                                        pal.btn_hover_bg
                                    } else {
                                        pal.input_bg
                                    },
                                );
                                ui.painter().rect_stroke(
                                    sr,
                                    CornerRadius::same(3),
                                    Stroke::new(
                                        1.0_f32,
                                        if s_resp.hovered() {
                                            pal.excel_green_bright
                                        } else {
                                            pal.input_border
                                        },
                                    ),
                                    egui::StrokeKind::Inside,
                                );
                                ui.painter().text(
                                    sr.center(),
                                    Align2::CENTER_CENTER,
                                    format!("{}", active_st.font_size),
                                    regular_font(11.0),
                                    pal.text_primary,
                                );
                                if s_resp.on_hover_text("Yazı Boyutu Seç (Ctrl+1)").clicked() {
                                    state.open_format_cells_dialog();
                                    state.format_cells_dialog.tab =
                                        crate::state::FormatCellsTab::Font;
                                    close_now = true;
                                }

                                if mini_btn(ui, &pal, Icon::FontSizeUp, false, "Yazı Boyutunu Büyüt")
                                    .clicked()
                                {
                                    let next = (active_st.font_size + 2).min(48);
                                    state.apply_style_to_selection(|st| st.font_size = next);
                                }
                                if mini_btn(
                                    ui,
                                    &pal,
                                    Icon::FontSizeDown,
                                    false,
                                    "Yazı Boyutunu Küçült",
                                )
                                .clicked()
                                {
                                    let prev = active_st.font_size.saturating_sub(2).max(8);
                                    state.apply_style_to_selection(|st| st.font_size = prev);
                                }
                                if mini_btn(
                                    ui,
                                    &pal,
                                    Icon::Currency,
                                    active_st.num_fmt == NumberFormat::CurrencyTry,
                                    "TL Para Birimi",
                                )
                                .clicked()
                                {
                                    state.apply_style_to_selection(|st| {
                                        st.num_fmt = NumberFormat::CurrencyTry
                                    });
                                }
                                if mini_btn(
                                    ui,
                                    &pal,
                                    Icon::Percent,
                                    active_st.num_fmt == NumberFormat::Percent,
                                    "Yüzde Biçimi (%)",
                                )
                                .clicked()
                                {
                                    state.apply_style_to_selection(|st| {
                                        st.num_fmt = NumberFormat::Percent
                                    });
                                }
                                if mini_btn(
                                    ui,
                                    &pal,
                                    Icon::Decimals,
                                    active_st.num_fmt == NumberFormat::Decimal2,
                                    "2 Ondalık Basamak",
                                )
                                .clicked()
                                {
                                    state.apply_style_to_selection(|st| {
                                        st.num_fmt = NumberFormat::Decimal2
                                    });
                                }
                                if mini_btn(
                                    ui,
                                    &pal,
                                    Icon::MergeCells,
                                    false,
                                    "Birleştir ve Ortala",
                                )
                                .clicked()
                                {
                                    state.toggle_merge_selection();
                                    close_now = true;
                                }
                            });

                            ui.add_space(3.0);

                            // Satır 2: Kalın, İtalik, Altı Çizili, Ortala, Dolgu, Yazı Rengi, Kenarlık, Biçim Boyacısı
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(3.0, 2.0);
                                if mini_btn(ui, &pal, Icon::Bold, active_st.bold, "Kalın (Ctrl+B)")
                                    .clicked()
                                {
                                    let v = !active_st.bold;
                                    state.apply_style_to_selection(|st| st.bold = v);
                                }
                                if mini_btn(
                                    ui,
                                    &pal,
                                    Icon::Italic,
                                    active_st.italic,
                                    "İtalik (Ctrl+I)",
                                )
                                .clicked()
                                {
                                    let v = !active_st.italic;
                                    state.apply_style_to_selection(|st| st.italic = v);
                                }
                                if mini_btn(
                                    ui,
                                    &pal,
                                    Icon::Underline,
                                    active_st.underline,
                                    "Altı Çizili (Ctrl+U)",
                                )
                                .clicked()
                                {
                                    let v = !active_st.underline;
                                    state.apply_style_to_selection(|st| st.underline = v);
                                }
                                if mini_btn(
                                    ui,
                                    &pal,
                                    Icon::AlignCenter,
                                    active_st.h_align == HAlign::Center,
                                    "Ortala",
                                )
                                .clicked()
                                {
                                    state.apply_style_to_selection(|st| st.h_align = HAlign::Center);
                                }
                                let fill_c = Color32::from_rgb(
                                    state.last_fill_color.r,
                                    state.last_fill_color.g,
                                    state.last_fill_color.b,
                                );
                                if mini_btn(
                                    ui,
                                    &pal,
                                    Icon::FillBucket(fill_c),
                                    false,
                                    "Dolgu Rengi Uygula",
                                )
                                .clicked()
                                {
                                    let c = state.last_fill_color;
                                    state.apply_style_to_selection(|st| st.bg_color = Some(c));
                                }
                                let font_c = Color32::from_rgb(
                                    state.last_font_color.r,
                                    state.last_font_color.g,
                                    state.last_font_color.b,
                                );
                                if mini_btn(
                                    ui,
                                    &pal,
                                    Icon::FontColor(font_c),
                                    false,
                                    "Yazı Rengi Uygula",
                                )
                                .clicked()
                                {
                                    let c = state.last_font_color;
                                    state.apply_style_to_selection(|st| st.font_color = Some(c));
                                }
                                if mini_btn(
                                    ui,
                                    &pal,
                                    Icon::BorderGrid,
                                    active_st.borders.any(),
                                    "Tüm Kenarlıkları Aç / Kapat",
                                )
                                .clicked()
                                {
                                    let turn_on = !active_st.borders.any();
                                    let bc = state.last_border_color;
                                    state.apply_style_to_selection(|st| {
                                        st.borders = if turn_on {
                                            CellBorders::all(BorderLine::Thin, bc)
                                        } else {
                                            CellBorders::default()
                                        };
                                    });
                                }
                                if mini_btn(
                                    ui,
                                    &pal,
                                    Icon::FormatPainter,
                                    state.format_painter_style.is_some(),
                                    "Biçim Boyacısı",
                                )
                                .clicked()
                                {
                                    state.format_painter_style = Some(active_st.clone());
                                    state.status_message =
                                        "Biçim Boyacısı aktif — biçimi uygulamak için hedef hücreye tıklayın"
                                            .to_string();
                                    close_now = true;
                                }
                                if mini_btn(
                                    ui,
                                    &pal,
                                    Icon::ClearStyle,
                                    false,
                                    "Biçimlendirmeyi Temizle",
                                )
                                .clicked()
                                {
                                    state.apply_style_to_selection(|st| *st = CellStyle::default());
                                    state.status_message = "Hücre biçimleri sıfırlandı".to_string();
                                    close_now = true;
                                }
                            });
                        });
                    mini_rect_out = Some(mini_frame.response.rect);

                    // Mini Toolbar ile Ana Menü arasında kesin 6px boşluk
                    ui.add_space(6.0);
                }

                // 2. KOMPAKT SIFIR-KAYDIRMALI ANA BAĞLAM MENÜSÜ
                let menu_frame = Frame::new()
                    .fill(pal.ribbon_card_bg)
                    .stroke(Stroke::new(1.0_f32, pal.ribbon_border))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(6, 6))
                    .shadow(egui::Shadow {
                        offset: [0, 6],
                        blur: 18,
                        spread: 0,
                        color: Color32::from_black_alpha(if pal.dark { 145 } else { 42 }),
                    })
                    .show(ui, |ui| {
                        ui.set_width(menu_w);
                        ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);

                        // Çok dar ekranlarda bile kesilmemesi için monotonik ID'li ScrollArea (her açılışta 0.0!)
                        let mut sa = egui::ScrollArea::vertical()
                            .id_salt(("excel_ctx_menu_scroll", open_seq))
                            .max_height(max_scroll_h)
                            .auto_shrink([false, true]);
                        if menu_snapshot.just_opened {
                            sa = sa.vertical_scroll_offset(0.0);
                        }
                        sa.show(ui, |ui| {
                            ui.set_width(menu_w);
                            ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);

                            // --- En Üstte Sabit Pano Komutları (Kes / Kopyala / Yapıştır) ---
                            let cut_r = ctx_row(ui, &pal, Some(Icon::Cut), "Kes", "Ctrl+X", false, false, menu_w);
                            if cut_r.hovered() {
                                state.context_menu_submenu = None;
                            }
                            if cut_r.clicked() {
                                state.cut_selection_to_clipboard();
                                close_now = true;
                            }
                            let copy_r = ctx_row(ui, &pal, Some(Icon::Copy), "Kopyala", "Ctrl+C", false, false, menu_w);
                            if copy_r.hovered() {
                                state.context_menu_submenu = None;
                            }
                            if copy_r.clicked() {
                                state.copy_selection_to_clipboard();
                                close_now = true;
                            }
                            let paste_r = ctx_row(ui, &pal, Some(Icon::Paste), "Yapıştır", "Ctrl+V", false, false, menu_w);
                            if paste_r.hovered() {
                                state.context_menu_submenu = None;
                            }
                            if paste_r.clicked() {
                                state.paste_from_clipboard();
                                close_now = true;
                            }

                            match menu_snapshot.target {
                                ContextMenuTarget::Cell { .. } => {
                                    // Özel Yapıştır ▸ (alt menü)
                                    let ps_active = state.context_menu_submenu == Some(ContextSubmenu::PasteSpecial);
                                    let ps_r = ctx_row(
                                        ui,
                                        &pal,
                                        Some(Icon::Paste),
                                        "Özel Yapıştır",
                                        "▸",
                                        false,
                                        ps_active,
                                        menu_w,
                                    );
                                    if ps_r.hovered() || ps_r.clicked() {
                                        state.context_menu_submenu = Some(ContextSubmenu::PasteSpecial);
                                    }
                                    if state.context_menu_submenu == Some(ContextSubmenu::PasteSpecial) {
                                        submenu_anchor_y = Some(ps_r.rect.min.y);
                                    }

                                    ui.separator();

                                    // Ekle ▸
                                    let ins_active = state.context_menu_submenu == Some(ContextSubmenu::Insert);
                                    let ins_r = ctx_row(
                                        ui,
                                        &pal,
                                        Some(Icon::InsertRow),
                                        "Ekle",
                                        "▸",
                                        false,
                                        ins_active,
                                        menu_w,
                                    );
                                    if ins_r.hovered() || ins_r.clicked() {
                                        state.context_menu_submenu = Some(ContextSubmenu::Insert);
                                    }
                                    if state.context_menu_submenu == Some(ContextSubmenu::Insert) {
                                        submenu_anchor_y = Some(ins_r.rect.min.y);
                                    }

                                    // Sil ▸
                                    let del_active = state.context_menu_submenu == Some(ContextSubmenu::Delete);
                                    let del_r = ctx_row(
                                        ui,
                                        &pal,
                                        Some(Icon::DeleteRow),
                                        "Sil",
                                        "▸",
                                        true,
                                        del_active,
                                        menu_w,
                                    );
                                    if del_r.hovered() || del_r.clicked() {
                                        state.context_menu_submenu = Some(ContextSubmenu::Delete);
                                    }
                                    if state.context_menu_submenu == Some(ContextSubmenu::Delete) {
                                        submenu_anchor_y = Some(del_r.rect.min.y);
                                    }

                                    // Temizle ▸
                                    let clr_active = state.context_menu_submenu == Some(ContextSubmenu::Clear);
                                    let clr_r = ctx_row(
                                        ui,
                                        &pal,
                                        Some(Icon::ClearEraser),
                                        "Temizle",
                                        "▸",
                                        false,
                                        clr_active,
                                        menu_w,
                                    );
                                    if clr_r.hovered() || clr_r.clicked() {
                                        state.context_menu_submenu = Some(ContextSubmenu::Clear);
                                    }
                                    if state.context_menu_submenu == Some(ContextSubmenu::Clear) {
                                        submenu_anchor_y = Some(clr_r.rect.min.y);
                                    }

                                    // Sırala & Filtrele ▸
                                    let sf_active = state.context_menu_submenu == Some(ContextSubmenu::SortFilter);
                                    let sf_r = ctx_row(
                                        ui,
                                        &pal,
                                        Some(Icon::Filter),
                                        "Sırala & Filtrele",
                                        "▸",
                                        false,
                                        sf_active,
                                        menu_w,
                                    );
                                    if sf_r.hovered() || sf_r.clicked() {
                                        state.context_menu_submenu = Some(ContextSubmenu::SortFilter);
                                    }
                                    if state.context_menu_submenu == Some(ContextSubmenu::SortFilter) {
                                        submenu_anchor_y = Some(sf_r.rect.min.y);
                                    }

                                    ui.separator();

                                    // Doğrudan 1-tık Hücreleri Biçimlendir...
                                    let fmt_r = ctx_row(
                                        ui,
                                        &pal,
                                        Some(Icon::FormatPainter),
                                        "Hücreleri Biçimlendir...",
                                        "Ctrl+1",
                                        false,
                                        false,
                                        menu_w,
                                    );
                                    if fmt_r.hovered() {
                                        state.context_menu_submenu = None;
                                    }
                                    if fmt_r.clicked() {
                                        state.open_format_cells_dialog();
                                        close_now = true;
                                    }
                                }

                                ContextMenuTarget::RowHeader { phys_row } => {
                                    let s_idx = state.wb.active_sheet;
                                    let sel_rows = state.selected_visual_row_count();
                                    ui.separator();
                                    if ctx_row(ui, &pal, Some(Icon::InsertRow), "Satır Ekle (Üste)", "", false, false, menu_w).clicked() {
                                        state.insert_rows_at(phys_row, 1);
                                        close_now = true;
                                    }
                                    let del_lbl = if sel_rows > 1 {
                                        format!("Satır Sil ({} Seçili)", sel_rows)
                                    } else {
                                        "Satır Sil".to_string()
                                    };
                                    if ctx_row(ui, &pal, Some(Icon::DeleteRow), &del_lbl, "Ctrl+-", true, false, menu_w).clicked() {
                                        state.delete_selected_rows();
                                        close_now = true;
                                    }
                                    if ctx_row(ui, &pal, Some(Icon::ClearEraser), "İçeriği Temizle", "Del", false, false, menu_w).clicked() {
                                        state.clear_selected_cells();
                                        close_now = true;
                                    }
                                    ui.separator();
                                    if ctx_row(ui, &pal, Some(Icon::AutoFit), "Satır Yüksekliği...", "", false, false, menu_w).clicked() {
                                        let h = state.wb.sheets[s_idx].row_height(phys_row);
                                        state.row_height_dialog.height_str = format!("{:.0}", h);
                                        state.row_height_dialog.open = true;
                                        close_now = true;
                                    }
                                    if ctx_row(ui, &pal, Some(Icon::AutoFit), "Otomatik Sığdır", "", false, false, menu_w).clicked() {
                                        let vis_rows = state.selected_visual_rows();
                                        let mut changes = Vec::new();
                                        for vr in vis_rows {
                                            let pr = state.wb.sheets[s_idx].visual_to_physical_row(vr);
                                            let prev_h = state.wb.sheets[s_idx].row_height(pr);
                                            let pool = &state.wb.string_pool;
                                            let st = &state.wb.style_table;
                                            let new_h = state.wb.sheets[s_idx].auto_fit_row(pr, pool, st);
                                            if (prev_h - new_h).abs() > 0.1 {
                                                changes.push((pr, prev_h, new_h));
                                            }
                                        }
                                        if !changes.is_empty() {
                                            state.wb.undo_stack.push(anvilgrid_core::UndoAction::SetRowHeights {
                                                sheet_idx: s_idx,
                                                changes,
                                            });
                                            state.wb.dirty = true;
                                        }
                                        close_now = true;
                                    }
                                    if ctx_row(ui, &pal, None, "Gizle", "Ctrl+9", false, false, menu_w).clicked() {
                                        state.hide_selected_rows();
                                        close_now = true;
                                    }
                                    if ctx_row(ui, &pal, None, "Göster", "Ctrl+Shift+9", false, false, menu_w).clicked() {
                                        state.unhide_all_rows();
                                        close_now = true;
                                    }
                                    ui.separator();
                                    if ctx_row(ui, &pal, Some(Icon::FormatPainter), "Hücreleri Biçimlendir...", "Ctrl+1", false, false, menu_w).clicked() {
                                        state.open_format_cells_dialog();
                                        close_now = true;
                                    }
                                }

                                ContextMenuTarget::ColHeader { col } => {
                                    let s_idx = state.wb.active_sheet;
                                    ui.separator();
                                    if ctx_row(ui, &pal, Some(Icon::InsertCol), "Sütun Ekle (Sola)", "", false, false, menu_w).clicked() {
                                        state.insert_cols_at(col, 1);
                                        close_now = true;
                                    }
                                    if ctx_row(ui, &pal, Some(Icon::DeleteCol), "Sütun Sil", "", true, false, menu_w).clicked() {
                                        state.delete_cols_range(col, col);
                                        close_now = true;
                                    }
                                    if ctx_row(ui, &pal, Some(Icon::ClearEraser), "İçeriği Temizle", "Del", false, false, menu_w).clicked() {
                                        state.clear_selected_cells();
                                        close_now = true;
                                    }
                                    ui.separator();
                                    if ctx_row(ui, &pal, Some(Icon::AutoFit), "Sütun Genişliğini Sığdır", "", false, false, menu_w).clicked() {
                                        let prev_w = state.wb.sheets[s_idx].col_width(col);
                                        let pool = &state.wb.string_pool;
                                        let st = &state.wb.style_table;
                                        state.wb.sheets[s_idx].auto_fit_col(col, pool, st);
                                        let new_w = state.wb.sheets[s_idx].col_width(col);
                                        if (prev_w - new_w).abs() > 0.1 {
                                            state.wb.undo_stack.push(anvilgrid_core::UndoAction::SetColWidths {
                                                sheet_idx: s_idx,
                                                changes: vec![(col, prev_w, new_w)],
                                            });
                                            state.wb.dirty = true;
                                        }
                                        close_now = true;
                                    }
                                    if ctx_row(ui, &pal, None, "Gizle", "Ctrl+0", false, false, menu_w).clicked() {
                                        state.hide_selected_cols();
                                        close_now = true;
                                    }
                                    if ctx_row(ui, &pal, None, "Göster", "Ctrl+Shift+0", false, false, menu_w).clicked() {
                                        state.unhide_all_cols();
                                        close_now = true;
                                    }
                                    ui.separator();
                                    if ctx_row(ui, &pal, Some(Icon::SortAsc), "A'dan Z'ye Sırala", "", false, false, menu_w).clicked() {
                                        state.sort_active_sheet(&[(col, true)], None);
                                        close_now = true;
                                    }
                                    if ctx_row(ui, &pal, Some(Icon::SortDesc), "Z'den A'ya Sırala", "", false, false, menu_w).clicked() {
                                        state.sort_active_sheet(&[(col, false)], None);
                                        close_now = true;
                                    }
                                    if ctx_row(ui, &pal, Some(Icon::InfoStats), "Sütun Özeti...", "", false, false, menu_w).clicked() {
                                        state.col_summary_dialog.col = col;
                                        state.col_summary_dialog.summary = state.wb.column_summary(s_idx, col, true);
                                        state.col_summary_dialog.open = true;
                                        close_now = true;
                                    }
                                }
                            }
                        });
                    });
                menu_rect_out = menu_frame.response.rect;
            });
        });
    let _ = stack_area;

    // 3. YAN ALT MENÜ (Özel Yapıştır / Ekle / Sil / Temizle / Sırala & Filtrele)
    let mut submenu_rect_out: Option<Rect> = None;
    if let (ContextMenuTarget::Cell { phys_row, col }, Some(sub)) =
        (menu_snapshot.target, state.context_menu_submenu)
    {
        let sub_w = 246.0_f32;
        let sub_outer_w = sub_w + 14.0;
        let prefer_right_x = menu_rect_out.max.x + 4.0;
        let sub_x = if prefer_right_x + sub_outer_w <= safe_bounds.max.x {
            prefer_right_x
        } else {
            (menu_rect_out.min.x - sub_outer_w - 4.0).max(safe_bounds.min.x)
        };
        let sub_y = submenu_anchor_y
            .unwrap_or(menu_rect_out.min.y)
            .min(safe_bounds.max.y - 230.0)
            .max(safe_bounds.min.y);
        let sub_area = egui::Area::new(Id::new("excel_context_submenu"))
            .order(Order::Foreground)
            .fixed_pos(Pos2::new(sub_x.round(), sub_y.round()))
            .constrain_to(safe_bounds)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(pal.ribbon_card_bg)
                    .stroke(Stroke::new(1.0_f32, pal.ribbon_border))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(6, 6))
                    .shadow(egui::Shadow {
                        offset: [0, 6],
                        blur: 18,
                        spread: 0,
                        color: Color32::from_black_alpha(if pal.dark { 145 } else { 42 }),
                    })
                    .show(ui, |ui| {
                        ui.set_width(sub_w);
                        ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);
                        let s_idx = state.wb.active_sheet;
                        match sub {
                            ContextSubmenu::PasteSpecial => {
                                if ctx_row(ui, &pal, Some(Icon::Paste), "Tümü", "", false, false, sub_w).clicked() {
                                    state.paste_special(PasteSpecialMode::All, false);
                                    close_now = true;
                                }
                                if ctx_row(ui, &pal, None, "Yalnızca Değerler", "", false, false, sub_w).clicked() {
                                    state.paste_special(PasteSpecialMode::ValuesOnly, false);
                                    close_now = true;
                                }
                                if ctx_row(ui, &pal, Some(Icon::FunctionFx), "Yalnızca Formüller", "", false, false, sub_w).clicked() {
                                    state.paste_special(PasteSpecialMode::FormulasOnly, false);
                                    close_now = true;
                                }
                                if ctx_row(ui, &pal, Some(Icon::FormatPainter), "Yalnızca Biçimlendirmeler", "", false, false, sub_w).clicked() {
                                    state.paste_special(PasteSpecialMode::FormatsOnly, false);
                                    close_now = true;
                                }
                                ui.separator();
                                if ctx_row(
                                    ui,
                                    &pal,
                                    Some(Icon::AutoFit),
                                    "Kaynak Ölçüleriyle Yapıştır",
                                    "",
                                    false,
                                    false,
                                    sub_w,
                                )
                                .on_hover_text("Değer, formül, biçim + kaynak satır/sütun ölçülerini uygular (hedef ölçüler değişir)")
                                .clicked()
                                {
                                    state.paste_special(PasteSpecialMode::AllWithSourceSizes, false);
                                    close_now = true;
                                }
                                if ctx_row(ui, &pal, Some(Icon::AutoFit), "Yalnızca Sütun Genişlikleri", "", false, false, sub_w).clicked() {
                                    state.paste_special(PasteSpecialMode::ColumnWidths, false);
                                    close_now = true;
                                }
                                if ctx_row(ui, &pal, None, "Devrik (Satır ↔ Sütun)", "", false, false, sub_w).clicked() {
                                    state.paste_special(PasteSpecialMode::All, true);
                                    close_now = true;
                                }
                                ui.separator();
                                if ctx_row(ui, &pal, Some(Icon::Paste), "Özel Yapıştır Penceresi...", "Ctrl+Alt+V", false, false, sub_w).clicked() {
                                    state.paste_special_open = true;
                                    close_now = true;
                                }
                            }
                            ContextSubmenu::Insert => {
                                if ctx_row(ui, &pal, Some(Icon::InsertRow), "Satır Ekle", "", false, false, sub_w).clicked() {
                                    state.insert_rows_at(phys_row, 1);
                                    close_now = true;
                                }
                                if ctx_row(ui, &pal, Some(Icon::InsertCol), "Sütun Ekle", "", false, false, sub_w).clicked() {
                                    state.insert_cols_at(col, 1);
                                    close_now = true;
                                }
                                if ctx_row(ui, &pal, Some(Icon::InsertRow), "Hücre Ekle...", "", false, false, sub_w).clicked() {
                                    state.insert_cells_dialog.open = true;
                                    close_now = true;
                                }
                                ui.separator();
                                let has_note = state.wb.sheets[s_idx]
                                    .comments
                                    .contains_key(&(phys_row as u32, col as u32));
                                if ctx_row(
                                    ui,
                                    &pal,
                                    Some(Icon::CommentNote),
                                    if has_note { "Yorumu Düzenle..." } else { "Yorum Ekle..." },
                                    "",
                                    false,
                                    false,
                                    sub_w,
                                )
                                .clicked()
                                {
                                    state.comment_dialog.phys_row = phys_row;
                                    state.comment_dialog.col = col;
                                    state.comment_dialog.text = state.wb.sheets[s_idx]
                                        .comments
                                        .get(&(phys_row as u32, col as u32))
                                        .cloned()
                                        .unwrap_or_default();
                                    state.comment_dialog.open = true;
                                    close_now = true;
                                }
                                if ctx_row(ui, &pal, Some(Icon::GlobeLang), "Köprü Ekle...", "Ctrl+K", false, false, sub_w).clicked() {
                                    state.open_hyperlink_dialog();
                                    close_now = true;
                                }
                            }
                            ContextSubmenu::Delete => {
                                if ctx_row(ui, &pal, Some(Icon::DeleteRow), "Satır Sil", "Ctrl+-", true, false, sub_w).clicked() {
                                    state.delete_selected_rows();
                                    close_now = true;
                                }
                                if ctx_row(ui, &pal, Some(Icon::DeleteCol), "Sütun Sil", "", true, false, sub_w).clicked() {
                                    state.delete_cols_range(col, col);
                                    close_now = true;
                                }
                                if ctx_row(ui, &pal, Some(Icon::DeleteRow), "Hücre Sil...", "", true, false, sub_w).clicked() {
                                    state.delete_cells_dialog.open = true;
                                    close_now = true;
                                }
                            }
                            ContextSubmenu::Clear => {
                                if ctx_row(ui, &pal, Some(Icon::ClearEraser), "İçeriği Temizle", "Del", false, false, sub_w).clicked() {
                                    state.clear_selected_cells();
                                    close_now = true;
                                }
                                if ctx_row(ui, &pal, Some(Icon::ClearStyle), "Biçimleri Temizle", "", false, false, sub_w).clicked() {
                                    state.apply_style_to_selection(|st| *st = CellStyle::default());
                                    state.status_message = "Hücre biçimleri sıfırlandı".to_string();
                                    close_now = true;
                                }
                                if ctx_row(ui, &pal, Some(Icon::ClearEraser), "Tümünü Temizle", "", true, false, sub_w).clicked() {
                                    state.clear_selected_cells();
                                    state.apply_style_to_selection(|st| *st = CellStyle::default());
                                    state.status_message = "Hücre içeriği ve biçimleri temizlendi".to_string();
                                    close_now = true;
                                }
                            }
                            ContextSubmenu::SortFilter => {
                                if ctx_row(ui, &pal, Some(Icon::SortAsc), "A→Z Sırala", "", false, false, sub_w).clicked() {
                                    state.sort_active_sheet(&[(col, true)], None);
                                    close_now = true;
                                }
                                if ctx_row(ui, &pal, Some(Icon::SortDesc), "Z→A Sırala", "", false, false, sub_w).clicked() {
                                    state.sort_active_sheet(&[(col, false)], None);
                                    close_now = true;
                                }
                                ui.separator();
                                if ctx_row(ui, &pal, Some(Icon::Filter), "Otomatik Filtre", "Ctrl+Shift+L", false, false, sub_w).clicked() {
                                    state.wb.toggle_autofilter(s_idx);
                                    close_now = true;
                                }
                                let mut cell_txt = String::new();
                                state.wb.sheets[s_idx].format_cell_into(
                                    phys_row,
                                    col,
                                    &state.wb.string_pool,
                                    &state.wb.style_table,
                                    &mut cell_txt,
                                );
                                let filt_lbl = if cell_txt.trim().is_empty() {
                                    "Boş Değerlere Göre Filtrele".to_string()
                                } else {
                                    format!("\"{}\" Değerine Göre Filtrele", truncate_str(cell_txt.trim(), 10))
                                };
                                if ctx_row(ui, &pal, Some(Icon::Filter), &filt_lbl, "", false, false, sub_w).clicked() {
                                    if !state.wb.sheets[s_idx].filter.enabled {
                                        state.wb.toggle_autofilter(s_idx);
                                    }
                                    let mut allowed = anvilgrid_core::AHashSet::new();
                                    let inc_blank = cell_txt.trim().is_empty();
                                    if !inc_blank {
                                        allowed.insert(cell_txt.clone());
                                    }
                                    state.wb.set_column_filter(
                                        s_idx,
                                        col,
                                        Some(ColumnFilterRule {
                                            allowed_values: Some(allowed),
                                            include_blanks: inc_blank,
                                            condition: None,
                                        }),
                                    );
                                    anvilgrid_formula::FormulaEngine::recalculate_subtotals(&mut state.wb, s_idx);
                                    state.scroll_y = 0.0;
                                    state.sync_formula_bar_from_selection();
                                    close_now = true;
                                }
                                if state.wb.sheets[s_idx].filter.has_active_rules() {
                                    if ctx_row(ui, &pal, Some(Icon::FilterClear), "Filtreyi Temizle", "", false, false, sub_w).clicked() {
                                        state.wb.clear_all_filters(s_idx);
                                        anvilgrid_formula::FormulaEngine::recalculate_subtotals(&mut state.wb, s_idx);
                                        state.scroll_y = 0.0;
                                        state.sync_formula_bar_from_selection();
                                        close_now = true;
                                    }
                                }
                            }
                        }
                    });
            });
        submenu_rect_out = Some(sub_area.response.rect);
    }

    if let Some(ref mut cm) = state.context_menu {
        cm.last_mini_rect = mini_rect_out;
        cm.last_menu_rect = Some(menu_rect_out);
        if cm.just_opened {
            cm.just_opened = false;
        } else if !close_now {
            let outside = ctx.input(|i| {
                if !i.pointer.any_pressed() {
                    return false;
                }
                match i.pointer.interact_pos() {
                    Some(pos) => {
                        let in_menu = menu_rect_out.contains(pos);
                        let in_mini = mini_rect_out.map(|r| r.contains(pos)).unwrap_or(false);
                        let in_sub = submenu_rect_out.map(|r| r.contains(pos)).unwrap_or(false);
                        !in_menu && !in_mini && !in_sub
                    }
                    None => false,
                }
            });
            if outside {
                close_now = true;
            }
        }
    }

    if close_now {
        state.context_menu = None;
        state.context_menu_submenu = None;
    }
}

/// Hücre sağ tıkında sütundaki en fazla 25 benzersiz değeri toplar.
pub fn collect_column_pick_list(state: &AppState, col: usize) -> Vec<String> {
    let sheet = state.wb.active_sheet();
    let mut seen = anvilgrid_core::AHashSet::new();
    let mut out = Vec::new();
    let mut buf = String::with_capacity(48);
    let max_r = sheet.row_count.min(2000);
    for r in 1..max_r {
        if col >= sheet.col_count() || sheet.columns[col].is_cell_empty(r) {
            continue;
        }
        sheet.format_cell_into(r, col, &state.wb.string_pool, &state.wb.style_table, &mut buf);
        let t = buf.trim().to_string();
        if !t.is_empty() && seen.insert(t.clone()) {
            out.push(t);
            if out.len() >= 25 {
                break;
            }
        }
    }
    out.sort();
    out
}

fn mini_btn(ui: &mut Ui, pal: &ExcelPalette, icon: Icon, active: bool, tip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(22.0, 22.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if active {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(3), pal.btn_active_bg);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(3),
            Stroke::new(1.0_f32, pal.excel_green_bright),
            egui::StrokeKind::Inside,
        );
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), pal.btn_hover_bg);
    }
    paint_icon(
        ui.painter(),
        rect.shrink(3.0),
        icon,
        pal.icon_stroke,
        pal.excel_green_bright,
    );
    resp.on_hover_text(tip)
}

#[allow(clippy::too_many_arguments)]
fn ctx_row(
    ui: &mut Ui,
    pal: &ExcelPalette,
    icon: Option<Icon>,
    label: &str,
    shortcut: &str,
    danger: bool,
    active: bool,
    width: f32,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 25.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), pal.btn_hover_bg);
    } else if active {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), pal.btn_active_bg);
    }
    let text_col = if danger {
        pal.danger_red
    } else {
        pal.text_primary
    };
    if let Some(ic) = icon {
        let ir = Rect::from_center_size(Pos2::new(rect.min.x + 14.0, rect.center().y), Vec2::splat(15.0));
        paint_icon(
            ui.painter(),
            ir,
            ic,
            if danger { pal.danger_red } else { pal.icon_stroke },
            pal.excel_green_bright,
        );
    }
    let label_max_x = if shortcut.is_empty() {
        rect.max.x - 8.0
    } else {
        (rect.max.x - 68.0).max(rect.min.x + 64.0)
    };
    let label_clip = Rect::from_min_max(
        Pos2::new(rect.min.x + 28.0, rect.min.y),
        Pos2::new(label_max_x, rect.max.y),
    );
    ui.painter()
        .with_clip_rect(label_clip.intersect(ui.clip_rect()))
        .text(
            Pos2::new(rect.min.x + 30.0, rect.center().y.round()),
            Align2::LEFT_CENTER,
            label,
            if danger { bold_font(12.0) } else { regular_font(12.0) },
            text_col,
        );
    if !shortcut.is_empty() {
        ui.painter().text(
            Pos2::new(rect.max.x - 8.0, rect.center().y.round()),
            Align2::RIGHT_CENTER,
            shortcut,
            regular_font(10.5),
            pal.text_muted,
        );
    }
    resp
}

fn truncate_str(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let t: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{}…", t)
    }
}
