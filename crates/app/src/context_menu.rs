//! MS Excel 365 tarzı bağlam duyarlı sağ tık menüleri (Hücre, Satır Başlığı, Sütun Başlığı)
//! ve menünün hemen üstünde açılan Mini Biçimlendirme Çubuğu (Mini Toolbar).

use egui::{
    Align2, Color32, CornerRadius, Frame, Id, Margin, Order, Pos2, Rect, Response, Sense, Stroke,
    Ui, Vec2,
};
use anvilgrid_core::{
    BorderLine, CellBorders, CellStyle, CellValue, ColumnFilterRule, HAlign, NumberFormat,
};

use crate::icons::{paint_icon, Icon};
use crate::state::AppState;
use crate::theme::{bold_font, regular_font, ExcelPalette};

/// Sağ tık menüsünün hangi bölge üzerinde açıldığını belirtir (Excel'deki 3 farklı menü).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextMenuTarget {
    Cell { phys_row: usize, col: usize },
    RowHeader { phys_row: usize },
    ColHeader { col: usize },
}

#[derive(Clone, Debug)]
pub struct ContextMenuState {
    pub target: ContextMenuTarget,
    pub pos: Pos2,
    pub search_query: String,
    pub just_opened: bool,
    pub pick_from_list_open: bool,
    pub col_unique_preview: Vec<String>,
    /// Son karede çizilen Mini Toolbar ve Ana Menü dikdörtgenleri (sıfır çakışma doğrulaması için).
    pub last_mini_rect: Option<Rect>,
    pub last_menu_rect: Option<Rect>,
}

/// Sağ tık menüsünü ve üstündeki Mini Biçimlendirme Çubuğunu TEK dikey konteyner içinde çizer.
/// Bu mimari sayesinde Mini Toolbar ile Ana Menü hiçbir DPI, tema veya ekran kenarında ASLA üst üste binmez!
pub fn draw_context_menu(ctx: &egui::Context, state: &mut AppState) {
    let Some(menu_snapshot) = state.context_menu.clone() else {
        return;
    };

    // Başka bir açılır pencereyle üst üste binmesini önle (tek aktif açılır menü kuralı)
    state.active_ribbon_popup = None;
    state.filter_popup = None;

    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.context_menu = None;
        return;
    }

    let pal = state.palette();
    let screen = ctx.screen_rect();
    let menu_w = 248.0_f32;
    let mini_w = 286.0_f32;
    let est_mini_h = 74.0_f32;
    let max_scroll_h = (screen.height() - 148.0).clamp(150.0, 560.0);
    let est_menu_h = match menu_snapshot.target {
        ContextMenuTarget::Cell { .. } => (530.0_f32).min(max_scroll_h + 52.0),
        ContextMenuTarget::RowHeader { .. } => 330.0,
        ContextMenuTarget::ColHeader { .. } => 340.0,
    };
    let est_total_h = est_mini_h + 6.0 + est_menu_h;

    // İlk karede bile ekran içinde kalacak şekilde güvenli başlangıç konumu hesapla
    let safe_bounds = screen.shrink(6.0);
    let stack_x = menu_snapshot
        .pos
        .x
        .min(safe_bounds.max.x - mini_w)
        .max(safe_bounds.min.x);
    let desired_stack_y = menu_snapshot.pos.y - est_mini_h - 6.0;
    let stack_y = desired_stack_y
        .min(safe_bounds.max.y - est_total_h)
        .max(safe_bounds.min.y);
    let stack_pos = Pos2::new(stack_x.round(), stack_y.round());

    let mut close_now = false;
    let active_st = state.active_cell_style();
    let mut query = menu_snapshot.search_query.clone();
    let mut toggle_pick_list = false;
    let mut pick_value: Option<String> = None;
    let mut mini_rect_out = Rect::NOTHING;
    let mut menu_rect_out = Rect::NOTHING;

    let stack_area = egui::Area::new(Id::new("excel_context_menu_stack"))
        .order(Order::Foreground)
        .fixed_pos(stack_pos)
        .constrain_to(safe_bounds)
        .show(ctx, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(0.0, 0.0);

                // 1. ÜST MİNİ BİÇİMLENDİRME ÇUBUĞU (MS Excel 365 Floating Mini Toolbar)
                let mini_frame = Frame::new()
                    .fill(pal.ribbon_card_bg)
                    .stroke(Stroke::new(1.0_f32, pal.ribbon_border))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(7, 5))
                    .shadow(egui::Shadow {
                        offset: [0, 3],
                        blur: 10,
                        spread: 0,
                        color: Color32::from_black_alpha(120),
                    })
                    .show(ui, |ui| {
                        ui.set_width(mini_w - 14.0);
                        // Satır 1: Font adı, Boyut, A↑, A↓, Para Birimi, %, Ondalık, Birleştir
                        ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(3.0, 2.0);
                        let font_lbl = truncate_str(&active_st.font_name, 10);
                        let (fr, f_resp) = ui.allocate_exact_size(Vec2::new(76.0, 22.0), Sense::click());
                        if f_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        ui.painter().rect_filled(
                            fr,
                            CornerRadius::same(3),
                            if f_resp.hovered() { pal.btn_hover_bg } else { pal.input_bg },
                        );
                        ui.painter().rect_stroke(
                            fr,
                            CornerRadius::same(3),
                            Stroke::new(1.0_f32, if f_resp.hovered() { pal.excel_green_bright } else { pal.input_border }),
                            egui::StrokeKind::Inside,
                        );
                        ui.painter().text(
                            Pos2::new(fr.min.x + 5.0, fr.center().y.round()),
                            Align2::LEFT_CENTER,
                            font_lbl,
                            regular_font(11.0),
                            pal.text_primary,
                        );
                        if f_resp.on_hover_text("Yazı Tipi ve Biçim Ayarlarını Aç (Ctrl+1)").clicked() {
                            state.format_cells_dialog.draft = active_st.clone();
                            state.format_cells_dialog.tab = crate::state::FormatCellsTab::Font;
                            state.format_cells_dialog.open = true;
                            state.context_menu = None;
                        }

                        let (sr, s_resp) = ui.allocate_exact_size(Vec2::new(28.0, 22.0), Sense::click());
                        if s_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        ui.painter().rect_filled(
                            sr,
                            CornerRadius::same(3),
                            if s_resp.hovered() { pal.btn_hover_bg } else { pal.input_bg },
                        );
                        ui.painter().rect_stroke(
                            sr,
                            CornerRadius::same(3),
                            Stroke::new(1.0_f32, if s_resp.hovered() { pal.excel_green_bright } else { pal.input_border }),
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
                            state.format_cells_dialog.draft = active_st.clone();
                            state.format_cells_dialog.tab = crate::state::FormatCellsTab::Font;
                            state.format_cells_dialog.open = true;
                            state.context_menu = None;
                        }

                        if mini_btn(ui, &pal, Icon::FontSizeUp, false, "Yazı Boyutunu Büyüt").clicked() {
                            let next = (active_st.font_size + 2).min(48);
                            state.apply_style_to_selection(|st| st.font_size = next);
                        }
                        if mini_btn(ui, &pal, Icon::FontSizeDown, false, "Yazı Boyutunu Küçült").clicked() {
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
                            state.apply_style_to_selection(|st| st.num_fmt = NumberFormat::CurrencyTry);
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
                            state.apply_style_to_selection(|st| st.num_fmt = NumberFormat::Percent);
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
                            state.apply_style_to_selection(|st| st.num_fmt = NumberFormat::Decimal2);
                        }
                        if mini_btn(ui, &pal, Icon::MergeCells, false, "Birleştir ve Ortala").clicked() {
                            state.toggle_merge_selection();
                            close_now = true;
                        }
                    });

                    ui.add_space(3.0);

                    // Satır 2: Kalın, İtalik, Altı Çizili, Ortala, Dolgu, Yazı Rengi, Kenarlık, Biçim Boyacısı
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(3.0, 2.0);
                        if mini_btn(ui, &pal, Icon::Bold, active_st.bold, "Kalın (Ctrl+B)").clicked() {
                            let v = !active_st.bold;
                            state.apply_style_to_selection(|st| st.bold = v);
                        }
                        if mini_btn(ui, &pal, Icon::Italic, active_st.italic, "İtalik (Ctrl+I)").clicked() {
                            let v = !active_st.italic;
                            state.apply_style_to_selection(|st| st.italic = v);
                        }
                        if mini_btn(ui, &pal, Icon::Underline, active_st.underline, "Altı Çizili (Ctrl+U)").clicked() {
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
                        if mini_btn(ui, &pal, Icon::FillBucket(fill_c), false, "Dolgu Rengi Uygula").clicked() {
                            let c = state.last_fill_color;
                            state.apply_style_to_selection(|st| st.bg_color = Some(c));
                        }
                        let font_c = Color32::from_rgb(
                            state.last_font_color.r,
                            state.last_font_color.g,
                            state.last_font_color.b,
                        );
                        if mini_btn(ui, &pal, Icon::FontColor(font_c), false, "Yazı Rengi Uygula").clicked() {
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
                                "Biçim Boyacısı aktif — biçimi uygulamak için hedef hücreye tıklayın".to_string();
                            close_now = true;
                        }
                        if mini_btn(ui, &pal, Icon::ClearStyle, false, "Biçimlendirmeyi Temizle").clicked() {
                            state.apply_style_to_selection(|st| *st = CellStyle::default());
                            state.status_message = "Hücre biçimleri sıfırlandı".to_string();
                            close_now = true;
                        }
                    });
                });
                mini_rect_out = mini_frame.response.rect;

                // Mini Toolbar ile Ana Menü arasında kesin 6px boşluk (ASLA üst üste binmez!)
                ui.add_space(6.0);

                // 2. ANA BAĞLAM MENÜSÜ (Hücre / Satır Başlığı / Sütun Başlığı)
                let menu_frame = Frame::new()
                    .fill(pal.ribbon_card_bg)
                    .stroke(Stroke::new(1.0_f32, pal.ribbon_border))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(6, 6))
                    .shadow(egui::Shadow {
                        offset: [0, 6],
                        blur: 16,
                        spread: 0,
                        color: Color32::from_black_alpha(140),
                    })
                    .show(ui, |ui| {
                        ui.set_width(menu_w);
                        ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);

                        // "Menülerde ara" kutusu (MS Excel 365!)
                        ui.add(
                            egui::TextEdit::singleline(&mut query)
                                .hint_text("Menülerde ara")
                                .desired_width(menu_w - 4.0)
                                .font(regular_font(12.0)),
                        );
                        ui.add_space(4.0);

                        egui::ScrollArea::vertical()
                            .id_salt("excel_ctx_menu_scroll")
                            .max_height(max_scroll_h)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.set_width(menu_w);
                                ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);

                    let q = query.trim().to_lowercase();
                    let matches_q = |lbl: &str| q.is_empty() || lbl.to_lowercase().contains(&q);

                    // --- Pano Bölümü (tüm menülerde ortak) ---
                    if matches_q("Kes")
                        && ctx_row(ui, &pal, Some(Icon::Cut), "Kes", "Ctrl+X", false, menu_w).clicked()
                    {
                        state.cut_selection_to_clipboard();
                        close_now = true;
                    }
                    if matches_q("Kopyala")
                        && ctx_row(ui, &pal, Some(Icon::Copy), "Kopyala", "Ctrl+C", false, menu_w).clicked()
                    {
                        state.copy_selection_to_clipboard();
                        close_now = true;
                    }
                    if matches_q("Yapıştır")
                        && ctx_row(ui, &pal, Some(Icon::Paste), "Yapıştır", "Ctrl+V", false, menu_w).clicked()
                    {
                        state.paste_from_clipboard();
                        close_now = true;
                    }
                    if matches_q("Özel Yapıştır")
                        && ctx_row(ui, &pal, Some(Icon::Paste), "Özel Yapıştır...", "Ctrl+Alt+V", false, menu_w).clicked()
                    {
                        state.paste_special_open = true;
                        close_now = true;
                    }
                    ui.separator();

                    match menu_snapshot.target {
                        ContextMenuTarget::Cell { phys_row, col } => {
                            let s_idx = state.wb.active_sheet;
                            if matches_q("Ekle")
                                && ctx_row(ui, &pal, Some(Icon::InsertRow), "Ekle...", "", false, menu_w).clicked()
                            {
                                state.insert_cells_dialog.open = true;
                                close_now = true;
                            }
                            if matches_q("Sil")
                                && ctx_row(ui, &pal, Some(Icon::DeleteRow), "Sil...", "Ctrl+-", true, menu_w).clicked()
                            {
                                state.delete_cells_dialog.open = true;
                                close_now = true;
                            }
                            if matches_q("İçeriği Temizle")
                                && ctx_row(ui, &pal, Some(Icon::ClearEraser), "İçeriği Temizle", "Del", false, menu_w).clicked()
                            {
                                state.clear_selected_cells();
                                close_now = true;
                            }
                            ui.separator();

                            // Filtre İşlemleri (Hızlı: Seçili Hücre Değerine Göre Filtrele!)
                            let mut cell_txt = String::new();
                            state.wb.sheets[s_idx].format_cell_into(
                                phys_row,
                                col,
                                &state.wb.string_pool,
                                &state.wb.style_table,
                                &mut cell_txt,
                            );
                            let filt_val_lbl = if cell_txt.trim().is_empty() {
                                "Filtre: Yalnızca Boşları Göster".to_string()
                            } else {
                                format!("Filtre: \"{}\" Değerine Göre", truncate_str(cell_txt.trim(), 14))
                            };
                            if matches_q(&filt_val_lbl)
                                && ctx_row(ui, &pal, Some(Icon::Filter), &filt_val_lbl, "", false, menu_w).clicked()
                            {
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
                                state.status_message = format!("Sütun \"{}\" değerine göre filtrelendi", cell_txt.trim());
                                close_now = true;
                            }
                            if state.wb.sheets[s_idx].filter.has_active_rules() {
                                if matches_q("Filtreyi Temizle")
                                    && ctx_row(ui, &pal, Some(Icon::FilterClear), "Filtreyi Temizle", "", false, menu_w).clicked()
                                {
                                    state.wb.clear_all_filters(s_idx);
                                    anvilgrid_formula::FormulaEngine::recalculate_subtotals(&mut state.wb, s_idx);
                                    state.scroll_y = 0.0;
                                    state.sync_formula_bar_from_selection();
                                    close_now = true;
                                }
                                if matches_q("Filtrelenen Satırları Sil")
                                    && ctx_row(ui, &pal, Some(Icon::FilterDelete), "Filtrelenen Tüm Satırları Sil", "", true, menu_w).clicked()
                                {
                                    state.confirm_delete_filtered_open = true;
                                    close_now = true;
                                }
                            }

                            // Sırala (A→Z, Z→A, Özel Sırala)
                            if matches_q("Sırala A'dan Z'ye")
                                && ctx_row(ui, &pal, Some(Icon::SortAsc), "Sırala: A'dan Z'ye", "", false, menu_w).clicked()
                            {
                                state.wb.sort_sheet(s_idx, col, true);
                                state.sync_formula_bar_from_selection();
                                close_now = true;
                            }
                            if matches_q("Sırala Z'den A'ya")
                                && ctx_row(ui, &pal, Some(Icon::SortDesc), "Sırala: Z'den A'ya", "", false, menu_w).clicked()
                            {
                                state.wb.sort_sheet(s_idx, col, false);
                                state.sync_formula_bar_from_selection();
                                close_now = true;
                            }
                            if matches_q("Özel Sırala")
                                && ctx_row(ui, &pal, Some(Icon::SortCustom), "Özel Çoklu Sırala...", "", false, menu_w).clicked()
                            {
                                state.sort_dialog.col = col;
                                state.sort_dialog.open = true;
                                close_now = true;
                            }
                            ui.separator();

                            // Not / Açıklama
                            let has_note = state.wb.sheets[s_idx]
                                .comments
                                .contains_key(&(phys_row as u32, col as u32));
                            let note_lbl = if has_note { "Notu Düzenle" } else { "Yeni Not" };
                            if matches_q(note_lbl)
                                && ctx_row(ui, &pal, Some(Icon::CommentNote), note_lbl, "", false, menu_w).clicked()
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
                            if has_note
                                && matches_q("Notu Sil")
                                && ctx_row(ui, &pal, Some(Icon::ClearEraser), "Notu Sil", "", false, menu_w).clicked()
                            {
                                state.wb.sheets[s_idx].comments.remove(&(phys_row as u32, col as u32));
                                state.wb.dirty = true;
                                close_now = true;
                            }

                            // Biçimlendirme & Veri Doğrulama & Aşağı Açılan Listeden Al
                            if matches_q("Hücreleri Biçimlendir")
                                && ctx_row(ui, &pal, Some(Icon::FormatPainter), "Hücreleri Biçimlendir...", "Ctrl+1", false, menu_w).clicked()
                            {
                                state.open_format_cells_dialog();
                                close_now = true;
                            }
                            if matches_q("Koşullu Biçimlendirme")
                                && ctx_row(ui, &pal, Some(Icon::CondFormat), "Koşullu Biçimlendirme...", "", false, menu_w).clicked()
                            {
                                state.cond_fmt_dialog.open = true;
                                close_now = true;
                            }
                            if matches_q("Veri Doğrulama")
                                && ctx_row(ui, &pal, Some(Icon::DataValidation), "Veri Doğrulama...", "", false, menu_w).clicked()
                            {
                                state.validation_dialog.open = true;
                                close_now = true;
                            }
                            if matches_q("Ad Tanımla")
                                && ctx_row(ui, &pal, Some(Icon::FunctionFx), "Ad Tanımla...", "", false, menu_w).clicked()
                            {
                                state.open_name_manager_for_selection();
                                close_now = true;
                            }
                            let has_link = state.wb.sheets[s_idx]
                                .hyperlinks
                                .contains_key(&(phys_row as u32, col as u32));
                            if matches_q("Bağlantı Köprü")
                                && ctx_row(
                                    ui,
                                    &pal,
                                    Some(Icon::GlobeLang),
                                    if has_link { "Bağlantıyı Düzenle..." } else { "Bağlantı..." },
                                    "",
                                    false,
                                    menu_w,
                                )
                                .clicked()
                            {
                                state.open_hyperlink_dialog();
                                close_now = true;
                            }
                            if has_link
                                && matches_q("Köprü Aç")
                                && ctx_row(ui, &pal, Some(Icon::Export), "Köprü Aç", "Ctrl+Tık", false, menu_w).clicked()
                            {
                                state.open_hyperlink(phys_row, col);
                                close_now = true;
                            }
                            if matches_q("Aşağı Açılan Listeden Al")
                                && ctx_row(
                                    ui,
                                    &pal,
                                    Some(Icon::DataValidation),
                                    "Aşağı Açılan Listeden Al...",
                                    if menu_snapshot.pick_from_list_open { "v" } else { ">" },
                                    false,
                                    menu_w,
                                )
                                .clicked()
                            {
                                toggle_pick_list = true;
                            }
                            if menu_snapshot.pick_from_list_open {
                                egui::ScrollArea::vertical().max_height(110.0).show(ui, |ui| {
                                    for item in &menu_snapshot.col_unique_preview {
                                        if ui.selectable_label(false, item).clicked() {
                                            pick_value = Some(item.clone());
                                        }
                                    }
                                });
                            }
                        }
                        ContextMenuTarget::RowHeader { phys_row } => {
                            let s_idx = state.wb.active_sheet;
                            let sel_rows = state.selected_visual_rows().len();
                            if matches_q("Ekle")
                                && ctx_row(ui, &pal, Some(Icon::InsertRow), "Ekle (Üste Satır)", "", false, menu_w).clicked()
                            {
                                state.insert_rows_at(phys_row, 1);
                                close_now = true;
                            }
                            let del_lbl = if sel_rows > 1 {
                                format!("Sil ({} Seçili Satır)", sel_rows)
                            } else {
                                "Sil".to_string()
                            };
                            if matches_q(&del_lbl)
                                && ctx_row(ui, &pal, Some(Icon::DeleteRow), &del_lbl, "Ctrl+-", true, menu_w).clicked()
                            {
                                state.delete_selected_rows();
                                close_now = true;
                            }
                            if matches_q("İçeriği Temizle")
                                && ctx_row(ui, &pal, Some(Icon::ClearEraser), "İçeriği Temizle", "Del", false, menu_w).clicked()
                            {
                                state.clear_selected_cells();
                                close_now = true;
                            }
                            ui.separator();
                            if matches_q("Hücreleri Biçimlendir")
                                && ctx_row(ui, &pal, Some(Icon::FormatPainter), "Hücreleri Biçimlendir...", "Ctrl+1", false, menu_w).clicked()
                            {
                                state.open_format_cells_dialog();
                                close_now = true;
                            }
                            if matches_q("Hücreleri Biçimlendir Koşullu")
                                && ctx_row(ui, &pal, Some(Icon::CondFormat), "Koşullu Biçimlendirme...", "", false, menu_w).clicked()
                            {
                                state.cond_fmt_dialog.open = true;
                                close_now = true;
                            }
                            if matches_q("Biçimi Sıfırla")
                                && ctx_row(ui, &pal, Some(Icon::ClearStyle), "Satır Biçimini Temizle", "", false, menu_w).clicked()
                            {
                                state.apply_style_to_selection(|st| *st = CellStyle::default());
                                close_now = true;
                            }
                            if matches_q("Satır Yüksekliği")
                                && ctx_row(ui, &pal, Some(Icon::AutoFit), "Satır Yüksekliği...", "", false, menu_w).clicked()
                            {
                                let h = state.wb.sheets[s_idx].row_height(phys_row);
                                state.row_height_dialog.height_str = format!("{:.0}", h);
                                state.row_height_dialog.open = true;
                                close_now = true;
                            }
                            if matches_q("Gizle")
                                && ctx_row(ui, &pal, None, "Gizle", "", false, menu_w).clicked()
                            {
                                state.hide_selected_rows();
                                close_now = true;
                            }
                            if matches_q("Göster")
                                && ctx_row(ui, &pal, None, "Göster", "", false, menu_w).clicked()
                            {
                                state.unhide_all_rows();
                                close_now = true;
                            }
                            if state.wb.sheets[s_idx].filter.has_active_rules() {
                                ui.separator();
                                if matches_q("Filtrelenen Satırları Sil")
                                    && ctx_row(ui, &pal, Some(Icon::FilterDelete), "Filtrelenen Tüm Satırları Sil", "", true, menu_w).clicked()
                                {
                                    state.confirm_delete_filtered_open = true;
                                    close_now = true;
                                }
                                if matches_q("Göster Tüm Filtreleri Temizle")
                                    && ctx_row(ui, &pal, Some(Icon::FilterClear), "Göster (Filtreleri Temizle)", "", false, menu_w).clicked()
                                {
                                    state.wb.clear_all_filters(s_idx);
                                    anvilgrid_formula::FormulaEngine::recalculate_subtotals(&mut state.wb, s_idx);
                                    state.scroll_y = 0.0;
                                    state.sync_formula_bar_from_selection();
                                    close_now = true;
                                }
                            }
                        }
                        ContextMenuTarget::ColHeader { col } => {
                            let s_idx = state.wb.active_sheet;
                            if matches_q("Sütun Ekle")
                                && ctx_row(ui, &pal, Some(Icon::InsertCol), "Ekle (Sola Sütun)", "", false, menu_w).clicked()
                            {
                                state.insert_cols_at(col, 1);
                                close_now = true;
                            }
                            if matches_q("Sütunu Sil")
                                && ctx_row(ui, &pal, Some(Icon::DeleteCol), "Sütunu Sil", "", true, menu_w).clicked()
                            {
                                state.delete_cols_range(col, col);
                                close_now = true;
                            }
                            if matches_q("İçeriği Temizle")
                                && ctx_row(ui, &pal, Some(Icon::ClearEraser), "İçeriği Temizle", "Del", false, menu_w).clicked()
                            {
                                state.clear_selected_cells();
                                close_now = true;
                            }
                            ui.separator();
                            if matches_q("Sütun Genişliğini Sığdır")
                                && ctx_row(ui, &pal, Some(Icon::AutoFit), "Sütun Genişliğini Sığdır", "", false, menu_w).clicked()
                            {
                                state.wb.sheets[s_idx].auto_fit_col(
                                    col,
                                    &state.wb.string_pool,
                                    &state.wb.style_table,
                                );
                                close_now = true;
                            }
                            if matches_q("Gizle")
                                && ctx_row(ui, &pal, None, "Gizle", "", false, menu_w).clicked()
                            {
                                state.hide_selected_cols();
                                close_now = true;
                            }
                            if matches_q("Göster")
                                && ctx_row(ui, &pal, None, "Göster", "", false, menu_w).clicked()
                            {
                                state.unhide_all_cols();
                                close_now = true;
                            }
                            if matches_q("Sırala A'dan Z'ye")
                                && ctx_row(ui, &pal, Some(Icon::SortAsc), "A'dan Z'ye Sırala", "", false, menu_w).clicked()
                            {
                                state.wb.sort_sheet(s_idx, col, true);
                                state.sync_formula_bar_from_selection();
                                close_now = true;
                            }
                            if matches_q("Sırala Z'den A'ya")
                                && ctx_row(ui, &pal, Some(Icon::SortDesc), "Z'den A'ya Sırala", "", false, menu_w).clicked()
                            {
                                state.wb.sort_sheet(s_idx, col, false);
                                state.sync_formula_bar_from_selection();
                                close_now = true;
                            }
                            if matches_q("Sütun Özeti")
                                && ctx_row(ui, &pal, Some(Icon::InfoStats), "Sütun Özeti...", "", false, menu_w).clicked()
                            {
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

    if let Some(val) = pick_value {
        if let ContextMenuTarget::Cell { phys_row, col } = menu_snapshot.target {
            let s_idx = state.wb.active_sheet;
            state.wb.set_cell_with_undo(s_idx, phys_row, col, CellValue::parse_user_input(&val));
            if state.wb.sheets.iter().any(|s| !s.formulas.is_empty()) {
                anvilgrid_formula::FormulaEngine::recalculate_all(&mut state.wb);
            }
            state.sync_formula_bar_from_selection();
        }
        close_now = true;
    }

    if let Some(ref mut cm) = state.context_menu {
        cm.search_query = query;
        cm.last_mini_rect = Some(mini_rect_out);
        cm.last_menu_rect = Some(menu_rect_out);
        if toggle_pick_list {
            cm.pick_from_list_open = !cm.pick_from_list_open;
        }
        if cm.just_opened {
            cm.just_opened = false;
        } else if !close_now {
            let outside = ctx.input(|i| {
                if !i.pointer.any_pressed() {
                    return false;
                }
                match i.pointer.interact_pos() {
                    Some(pos) => !menu_rect_out.contains(pos) && !mini_rect_out.contains(pos),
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
    }
}

/// Hücre sağ tıkında "Aşağı Açılan Listeden Al" için sütundaki en fazla 25 benzersiz değeri toplar.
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

fn ctx_row(
    ui: &mut Ui,
    pal: &ExcelPalette,
    icon: Option<Icon>,
    label: &str,
    shortcut: &str,
    danger: bool,
    width: f32,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 25.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), pal.btn_hover_bg);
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
    ui.painter().text(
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
