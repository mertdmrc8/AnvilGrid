//! MS Excel tarzı üst şerit menü (`Dosya`, `Giriş`, `Veri`, `Formüller`, `Görünüm`),
//! Ad Kutusu (`A1` hızlı konum atlama) ve `fx` Formül Çubuğu bileşenleri.

use egui::{Color32, CornerRadius, Frame, Margin, RichText, Stroke, Ui};

use rustexcel_core::{parse_a1_ref, ColorRgb, HAlign, NumberFormat, Workbook};

use crate::state::{AppState, RibbonTab};
use crate::theme::{
    EXCEL_DANGER_RED, EXCEL_GREEN, EXCEL_GREEN_DARK, EXCEL_GREEN_LIGHT, EXCEL_RIBBON_BG,
    EXCEL_RIBBON_BORDER,
};
use crate::updater;

pub fn draw_top_chrome(ctx: &egui::Context, state: &mut AppState) {
    // 1. MS Excel Green Title / Tab Bar
    egui::TopBottomPanel::top("excel_title_and_tabs")
        .exact_height(34.0)
        .frame(
            Frame::new()
                .fill(EXCEL_GREEN)
                .inner_margin(Margin::symmetric(10, 0)),
        )
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                // Quick Access icons
                if title_icon_btn(ui, "💾", "Kaydet (Ctrl+S)").clicked() {
                    state.save_current_or_prompt(false);
                }
                if title_icon_btn(ui, "↩", "Geri Al (Ctrl+Z)").clicked() && state.wb.undo() {
                    state.sync_formula_bar_from_selection();
                    state.refresh_ram_usage();
                    state.status_message = "Son işlem geri alındı".to_string();
                }
                if title_icon_btn(ui, "↪", "Yinele (Ctrl+Y)").clicked() && state.wb.redo() {
                    state.sync_formula_bar_from_selection();
                    state.refresh_ram_usage();
                    state.status_message = "İşlem yinelendi".to_string();
                }

                ui.add_space(10.0);

                // Excel Ribbon Tabs
                let tabs = [
                    (RibbonTab::File, "Dosya"),
                    (RibbonTab::Home, "Giriş"),
                    (RibbonTab::Data, "Veri"),
                    (RibbonTab::Formulas, "Formüller"),
                    (RibbonTab::View, "Görünüm"),
                ];
                for (tab, label) in tabs {
                    let selected = state.active_tab == tab;
                    let fill = if selected {
                        EXCEL_RIBBON_BG
                    } else {
                        Color32::TRANSPARENT
                    };
                    let text_color = if selected {
                        EXCEL_GREEN_DARK
                    } else {
                        Color32::WHITE
                    };
                    let btn = egui::Button::new(
                        RichText::new(label)
                            .color(text_color)
                            .strong()
                            .size(13.0),
                    )
                    .fill(fill)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius {
                        nw: 4,
                        ne: 4,
                        sw: 0,
                        se: 0,
                    });
                    if ui.add(btn).clicked() {
                        state.active_tab = tab;
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Auto-update badge if available
                    if let Some(ref rel) = state.available_update {
                        let txt = format!("⬆ v{} Güncelle", rel.version);
                        let btn = egui::Button::new(
                            RichText::new(txt).color(EXCEL_GREEN_DARK).strong().size(12.0),
                        )
                        .fill(Color32::from_rgb(255, 244, 179))
                        .corner_radius(CornerRadius::same(4));
                        if ui.add(btn).clicked() {
                            state.update_modal_open = true;
                        }
                        ui.add_space(6.0);
                    }

                    // Live RAM pill (highlights our core advantage!)
                    let ram_text = format!("⚡ RAM: {:.0} MB", state.last_ram_mb);
                    ui.label(
                        RichText::new(ram_text)
                            .color(Color32::from_rgb(215, 245, 225))
                            .size(12.0)
                            .strong(),
                    );

                    ui.add_space(12.0);

                    // Workbook filename
                    let fname = state
                        .wb
                        .file_path
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .and_then(|n| n.to_str())
                        .unwrap_or("Kitap1");
                    let dirty_mark = if state.wb.dirty { " *" } else { "" };
                    ui.label(
                        RichText::new(format!("{}{} — RustExcel", fname, dirty_mark))
                            .color(Color32::from_rgb(235, 245, 238))
                            .size(12.5),
                    );
                });
            });
        });

    // 2. Excel Ribbon Strip
    egui::TopBottomPanel::top("excel_ribbon")
        .exact_height(66.0)
        .frame(
            Frame::new()
                .fill(EXCEL_RIBBON_BG)
                .inner_margin(Margin::symmetric(10, 6))
                .stroke(Stroke::new(1.0_f32, EXCEL_RIBBON_BORDER)),
        )
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| match state.active_tab {
                RibbonTab::File => draw_file_ribbon(ui, state),
                RibbonTab::Home => draw_home_ribbon(ui, state),
                RibbonTab::Data => draw_data_ribbon(ui, state),
                RibbonTab::Formulas => draw_formulas_ribbon(ui, state),
                RibbonTab::View => draw_view_ribbon(ui, state),
            });
        });

    // 3. Name Box + fx Formula Bar
    egui::TopBottomPanel::top("excel_formula_bar")
        .exact_height(28.0)
        .frame(
            Frame::new()
                .fill(Color32::WHITE)
                .inner_margin(Margin::symmetric(6, 3))
                .stroke(Stroke::new(1.0_f32, EXCEL_RIBBON_BORDER)),
        )
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                // Name Box (e.g. A1, type A500000 + Enter to jump)
                let nb_resp = ui.add(
                    egui::TextEdit::singleline(&mut state.name_box_buffer)
                        .desired_width(82.0)
                        .horizontal_align(egui::Align::Center)
                        .font(egui::TextStyle::Body),
                );
                if nb_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    if let Some((r, c)) = parse_a1_ref(&state.name_box_buffer) {
                        let sheet = state.wb.active_sheet();
                        let vis_r = if sheet.filter.has_active_rules() {
                            sheet
                                .filter
                                .visible_rows
                                .iter()
                                .position(|&pr| pr as usize == r)
                                .unwrap_or(0)
                        } else {
                            r.min(sheet.row_count.saturating_sub(1))
                        };
                        state.selection.set_single(vis_r, c);
                        state.scroll_y = (vis_r as f64 * 22.0 * state.zoom as f64 - 120.0).max(0.0);
                        state.sync_formula_bar_from_selection();
                    }
                }

                ui.separator();
                ui.label(
                    RichText::new("fx")
                        .italics()
                        .strong()
                        .color(Color32::from_rgb(100, 100, 100)),
                );
                ui.separator();

                let avail_w = (ui.available_width() - 8.0).max(120.0);
                let fb_resp = ui.add(
                    egui::TextEdit::singleline(&mut state.edit_buffer)
                        .desired_width(avail_w)
                        .frame(false),
                );
                if fb_resp.gained_focus() {
                    state.formula_bar_focused = true;
                }
                if fb_resp.lost_focus() {
                    if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        state.commit_edit();
                    } else if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        state.formula_bar_focused = false;
                        state.editing = false;
                        state.sync_formula_bar_from_selection();
                    } else if state.formula_bar_focused {
                        state.commit_edit();
                    }
                }
            });
        });
}

fn title_icon_btn(ui: &mut Ui, icon: &str, tooltip: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(icon).color(Color32::WHITE).size(14.0))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE),
    )
    .on_hover_text(tooltip)
}

fn ribbon_btn(ui: &mut Ui, label: &str, tooltip: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(12.5))
            .min_size(egui::vec2(0.0, 34.0))
            .corner_radius(CornerRadius::same(3)),
    )
    .on_hover_text(tooltip)
}

fn ribbon_accent_btn(ui: &mut Ui, label: &str, fill: Color32, text: Color32, tooltip: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(12.5).color(text).strong())
            .fill(fill)
            .min_size(egui::vec2(0.0, 34.0))
            .corner_radius(CornerRadius::same(4)),
    )
    .on_hover_text(tooltip)
}

fn draw_file_ribbon(ui: &mut Ui, state: &mut AppState) {
    if ribbon_btn(ui, "📄 Yeni", "Boş çalışma kitabı oluştur").clicked() {
        state.wb = Workbook::new_empty();
        state.scroll_x = 0.0;
        state.scroll_y = 0.0;
        state.selection = Default::default();
        state.sync_formula_bar_from_selection();
        state.status_message = "Yeni çalışma kitabı oluşturuldu".to_string();
    }
    if ribbon_accent_btn(
        ui,
        "📂 Aç (Ctrl+O)",
        EXCEL_GREEN,
        Color32::WHITE,
        "XLSX, XLSM, XLSB, XLS, CSV, TSV, ODS aç",
    )
    .clicked()
    {
        state.start_open_file_dialog();
    }
    if ribbon_btn(ui, "💾 Kaydet", "Mevcut dosyayı kaydet (Ctrl+S)").clicked() {
        state.save_current_or_prompt(false);
    }
    if ribbon_btn(ui, "💾 Farklı Kaydet", "Yeni XLSX / CSV olarak kaydet").clicked() {
        state.save_current_or_prompt(true);
    }
    ui.separator();
    if ribbon_btn(
        ui,
        "📤 Görünür Satırları Dışa Aktar",
        "Yalnızca aktif filtrede görünen satırları yeni XLSX veya CSV olarak kaydeder",
    )
    .clicked()
    {
        state.export_visible_dialog();
    }
    ui.separator();
    if ribbon_btn(
        ui,
        "🔄 Güncellemeleri Denetle",
        "GitHub Releases üzerinden yeni sürüm kontrolü yap",
    )
    .clicked()
    {
        state.update_status = "GitHub kontrol ediliyor...".to_string();
        state.update_modal_open = true;
        updater::check_for_updates_async(state.update_tx.clone());
    }
}

fn draw_home_ribbon(ui: &mut Ui, state: &mut AppState) {
    if ribbon_btn(ui, "📂 Aç", "Dosya aç (Ctrl+O)").clicked() {
        state.start_open_file_dialog();
    }
    if ribbon_btn(ui, "📋 Kopyala", "Seçili alanı kopyala (Ctrl+C)").clicked() {
        state.copy_selection_to_clipboard();
    }
    if ribbon_btn(ui, "📥 Yapıştır", "Panodan yapıştır (Ctrl+V)").clicked() {
        state.paste_from_clipboard();
    }
    ui.separator();

    // Font styling buttons
    if ribbon_btn(ui, "K", "Kalın (Bold)").clicked() {
        apply_style_toggle(state, |st| st.bold = !st.bold);
    }
    if ribbon_btn(ui, "T", "İtalik").clicked() {
        apply_style_toggle(state, |st| st.italic = !st.italic);
    }

    // Quick Fill colors (Excel-style)
    let fills = [
        ("🟡", Some(ColorRgb::new(255, 242, 204)), "Sarı Dolgu"),
        ("🟢", Some(ColorRgb::new(226, 239, 218)), "Yeşil Dolgu"),
        ("🔴", Some(ColorRgb::new(252, 228, 214)), "Kırmızı/Turuncu Dolgu"),
        ("⬜", None, "Dolguyu Temizle"),
    ];
    for (icon, col, tip) in fills {
        if ribbon_btn(ui, icon, tip).clicked() {
            apply_style_toggle(state, move |st| st.bg_color = col);
        }
    }

    ui.separator();
    // Alignment
    if ribbon_btn(ui, "⬅", "Sola Hizala").clicked() {
        apply_style_toggle(state, |st| st.h_align = HAlign::Left);
    }
    if ribbon_btn(ui, "⬌", "Ortala").clicked() {
        apply_style_toggle(state, |st| st.h_align = HAlign::Center);
    }
    if ribbon_btn(ui, "➡", "Sağa Hizala").clicked() {
        apply_style_toggle(state, |st| st.h_align = HAlign::Right);
    }
    ui.separator();

    // Quick number formats
    if ribbon_btn(ui, "₺", "TL Para Biçimi").clicked() {
        apply_style_toggle(state, |st| st.num_fmt = NumberFormat::CurrencyTry);
    }
    if ribbon_btn(ui, "%", "Yüzde Biçimi").clicked() {
        apply_style_toggle(state, |st| st.num_fmt = NumberFormat::Percent);
    }
    if ribbon_btn(ui, ",00", "2 Ondalık").clicked() {
        apply_style_toggle(state, |st| st.num_fmt = NumberFormat::Decimal2);
    }
    ui.separator();

    // Quick Filter & Delete right from Home tab (like MS Excel Sort & Filter group!)
    let filter_on = state.wb.active_sheet().filter.enabled;
    let filter_fill = if filter_on {
        EXCEL_GREEN_LIGHT
    } else {
        Color32::from_rgb(247, 247, 247)
    };
    if ribbon_accent_btn(
        ui,
        "🔽 Filtre",
        filter_fill,
        EXCEL_GREEN_DARK,
        "Otomatik Filtreyi Aç/Kapat (Ctrl+Shift+L)",
    )
    .clicked()
    {
        let s = state.wb.active_sheet;
        state.wb.toggle_autofilter(s);
    }

    if state.wb.active_sheet().filter.has_active_rules() {
        if ribbon_accent_btn(
            ui,
            "🗑 Filtrelenen Satırları Sil",
            EXCEL_DANGER_RED,
            Color32::WHITE,
            "Aktif filtrede görünen veri satırlarını düşük RAM ile anında siler (başlık korunur)",
        )
        .clicked()
        {
            state.confirm_delete_filtered_open = true;
        }
    }

    if ribbon_btn(ui, "🔍 Bul / Değiştir", "Bul ve Değiştir (Ctrl+F / Ctrl+H)").clicked() {
        state.find_dialog.open = true;
        state.find_dialog.replace_mode = true;
    }
}

fn draw_data_ribbon(ui: &mut Ui, state: &mut AppState) {
    let s_idx = state.wb.active_sheet;
    let active_col = state.selection.anchor.col;

    if ribbon_btn(ui, "⬆ A→Z Sırala", "Seçili sütuna göre artan sırala").clicked() {
        let t0 = std::time::Instant::now();
        state.wb.sort_sheet(s_idx, active_col, true);
        state.sync_formula_bar_from_selection();
        state.status_message = format!("A→Z sıralandı ({} ms)", t0.elapsed().as_millis());
    }
    if ribbon_btn(ui, "⬇ Z→A Sırala", "Seçili sütuna göre azalan sırala").clicked() {
        let t0 = std::time::Instant::now();
        state.wb.sort_sheet(s_idx, active_col, false);
        state.sync_formula_bar_from_selection();
        state.status_message = format!("Z→A sıralandı ({} ms)", t0.elapsed().as_millis());
    }
    ui.separator();

    let filter_on = state.wb.active_sheet().filter.enabled;
    if ribbon_accent_btn(
        ui,
        if filter_on {
            "🔽 Filtre: AÇIK"
        } else {
            "🔽 Filtre Aç"
        },
        if filter_on {
            EXCEL_GREEN
        } else {
            Color32::from_rgb(235, 235, 235)
        },
        if filter_on {
            Color32::WHITE
        } else {
            Color32::BLACK
        },
        "Otomatik Filtre (Ctrl+Shift+L)",
    )
    .clicked()
    {
        state.wb.toggle_autofilter(s_idx);
    }

    let has_rules = state.wb.active_sheet().filter.has_active_rules();
    if ui
        .add_enabled(
            has_rules,
            egui::Button::new(RichText::new("✖ Filtreyi Temizle").size(12.5))
                .min_size(egui::vec2(0.0, 34.0)),
        )
        .clicked()
    {
        state.wb.clear_all_filters(s_idx);
        state.scroll_y = 0.0;
        state.sync_formula_bar_from_selection();
        state.status_message = "Tüm filtreler temizlendi".to_string();
    }

    ui.separator();

    // Signature Low-RAM Bulk Delete Buttons!
    if ui
        .add_enabled(
            has_rules,
            egui::Button::new(
                RichText::new("🗑 Filtrelenen (Görünür) Satırları Sil")
                    .color(Color32::WHITE)
                    .strong()
                    .size(12.5),
            )
            .fill(if has_rules {
                EXCEL_DANGER_RED
            } else {
                Color32::from_gray(180)
            })
            .min_size(egui::vec2(0.0, 34.0))
            .corner_radius(CornerRadius::same(4)),
        )
        .on_hover_text("Filtrede eşleşen satırları yerinde sıkıştırarak siler — RAM şişmez!")
        .clicked()
    {
        state.confirm_delete_filtered_open = true;
    }

    if ui
        .add_enabled(
            has_rules,
            egui::Button::new(RichText::new("✂ Sadece Filtrelenenleri Tut").size(12.5))
                .min_size(egui::vec2(0.0, 34.0)),
        )
        .on_hover_text("Filtre dışında kalan gizli satırları siler, yalnızca görünür veriyi bırakır")
        .clicked()
    {
        state.execute_keep_only_filtered_rows();
    }

    ui.separator();

    if ribbon_btn(
        ui,
        "🧹 Yinelenenleri Kaldır",
        "Seçili sütundaki tekrar eden satırları kaldırır",
    )
    .clicked()
    {
        let (_, _, c0, c1) = state.selection.normalized();
        let cols: Vec<usize> = (c0..=c1).collect();
        let t0 = std::time::Instant::now();
        let removed = state.wb.remove_duplicates(s_idx, &cols, true);
        state.sync_formula_bar_from_selection();
        state.refresh_ram_usage();
        state.status_message = format!(
            "{} yinelenen satır kaldırıldı ({} ms) — RAM: {:.0} MB",
            removed,
            t0.elapsed().as_millis(),
            state.last_ram_mb
        );
    }
}

fn draw_formulas_ribbon(ui: &mut Ui, state: &mut AppState) {
    let lang_label = if state.turkish_formulas {
        "🌐 Formül Dili: Türkçe (TOPLA, EĞER, DÜŞEYARA)"
    } else {
        "🌐 Formula Language: English (SUM, IF, VLOOKUP)"
    };
    if ribbon_accent_btn(
        ui,
        lang_label,
        EXCEL_GREEN_LIGHT,
        EXCEL_GREEN_DARK,
        "Türkçe ve İngilizce formül adları arasında geçiş yap",
    )
    .clicked()
    {
        state.turkish_formulas = !state.turkish_formulas;
    }
    ui.separator();
    ui.label(
        RichText::new("Faz 2: Çift dilli (TR/EN) formül motoru ve DAG bağımlılık grafiği bir sonraki aşamada etkinleşecek. Mevcut XLSX formülleri ve önbellek değerleri korunur.")
            .color(Color32::from_gray(90))
            .size(12.0),
    );
}

fn draw_view_ribbon(ui: &mut Ui, state: &mut AppState) {
    let s_idx = state.wb.active_sheet;
    ui.checkbox(&mut state.show_gridlines, "Kılavuz Çizgileri");
    ui.separator();

    let frozen = state.wb.sheets[s_idx].freeze_rows > 0;
    if ribbon_btn(
        ui,
        if frozen {
            "❄ Üst Satır Dondurma: AÇIK"
        } else {
            "❄ Üst Satırı Dondur"
        },
        "1. başlık satırını kaydırmada sabit tutar",
    )
    .clicked()
    {
        state.wb.sheets[s_idx].freeze_rows = if frozen { 0 } else { 1 };
    }

    ui.separator();
    ui.label("Yakınlaştırma:");
    ui.add(egui::Slider::new(&mut state.zoom, 0.7..=1.8).fixed_decimals(2));
    if ui.button("100%").clicked() {
        state.zoom = 1.0;
    }
}

fn apply_style_toggle(state: &mut AppState, mutate: impl Fn(&mut rustexcel_core::CellStyle)) {
    let (r0, r1, c0, c1) = state.selection.normalized();
    let s_idx = state.wb.active_sheet;
    let vis_total = state.wb.sheets[s_idx]
        .filter
        .visible_row_count(state.wb.sheets[s_idx].row_count);
    let end_r = r1.min(vis_total.saturating_sub(1)).min(r0 + 100_000);
    for vr in r0..=end_r {
        if let Some(pr) = state.wb.sheets[s_idx].filter.physical_row(vr) {
            state.wb.apply_style_to_range(s_idx, pr, pr, c0, c1, &mutate);
        }
    }
}
