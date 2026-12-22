//! Uygulama içi modal pencereler: filtrelenen satır silme onayı, Bul & Değiştir,
//! sayfa yeniden adlandırma, çalışma kitabı istatistikleri ve GitHub otomatik güncelleme diyaloğu.

use egui::{Color32, RichText};
use rustexcel_core::col_index_to_letters;

use crate::state::AppState;
use crate::theme::bold_font;
use crate::updater;

pub fn draw_dialogs(ctx: &egui::Context, state: &mut AppState) {
    draw_confirm_close_dialog(ctx, state);
    draw_fx_dialog(ctx, state);
    draw_confirm_delete_filtered(ctx, state);
    draw_find_replace_dialog(ctx, state);
    draw_sort_dialog(ctx, state);
    draw_text_to_cols_dialog(ctx, state);
    draw_remove_dups_dialog(ctx, state);
    draw_col_summary_dialog(ctx, state);
    draw_rename_sheet_dialog(ctx, state);
    draw_stats_dialog(ctx, state);
    draw_update_dialog(ctx, state);
}

/// Kaydedilmemiş değişiklik varken pencere kapatılırsa MS Excel gibi onay sorar.
fn draw_confirm_close_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.confirm_close_open {
        return;
    }

    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.confirm_close_open = false;
        return;
    }

    let pal = state.palette();
    let fname = state
        .wb
        .file_path
        .as_ref()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("Kitap1")
        .to_string();

    // Arkayı hafifçe karartarak modal odağı belirginleştir
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new("confirm_close_backdrop"))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.allocate_exact_size(screen.size(), egui::Sense::click());
            ui.painter()
                .rect_filled(screen, 0.0, Color32::from_black_alpha(110));
        });

    let mut open = true;
    egui::Window::new("RustExcel — Değişiklikleri Kaydet")
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(390.0);
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "\"{}\" dosyasındaki değişiklikleri kaydetmek istiyor musunuz?",
                    fname
                ))
                .font(bold_font(13.0)),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new("Kaydetmezseniz son yaptığınız düzenlemeler kaybolacaktır.")
                    .color(pal.text_muted),
            );
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("İptal").clicked() {
                        state.confirm_close_open = false;
                    }
                    ui.add_space(4.0);
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Kaydetme")
                                    .font(bold_font(12.0))
                                    .color(Color32::WHITE),
                            )
                            .fill(pal.danger_red),
                        )
                        .clicked()
                    {
                        state.confirm_close_open = false;
                        state.allow_close_confirmed = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    ui.add_space(4.0);
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Kaydet")
                                    .font(bold_font(12.0))
                                    .color(Color32::WHITE),
                            )
                            .fill(pal.excel_green),
                        )
                        .clicked()
                    {
                        if state.save_current_or_prompt(false) {
                            state.confirm_close_open = false;
                            state.allow_close_confirmed = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                });
            });
        });

    if !open {
        state.confirm_close_open = false;
    }
}

/// İşlev Ekle (`fx`) penceresi: 71 Türkçe/İngilizce Excel işlevinde kategori ve arama filtresi.
fn draw_fx_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.fx_dialog_open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    let categories = [
        "Tümü",
        "Matematik",
        "İstatistik",
        "Koşullu",
        "Mantıksal",
        "Arama",
        "Metin",
        "Tarih",
        "Bilgi",
    ];

    egui::Window::new("İşlev Ekle (fx) — Çift Dilli Formül Kataloğu")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(500.0);
            ui.horizontal(|ui| {
                ui.label("Ara:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.fx_search)
                        .hint_text("TOPLA, DÜŞEYARA, EĞER, SUM, VLOOKUP...")
                        .desired_width(240.0),
                );
                ui.label("Kategori:");
                egui::ComboBox::from_id_salt("fx_cat_combo")
                    .selected_text(&state.fx_category)
                    .width(120.0)
                    .show_ui(ui, |ui| {
                        for &cat in &categories {
                            ui.selectable_value(&mut state.fx_category, cat.to_string(), cat);
                        }
                    });
            });
            ui.add_space(6.0);
            let q = state.fx_search.trim().to_lowercase();
            let filtered: Vec<&rustexcel_formula::FuncMeta> = rustexcel_formula::FUNCTION_CATALOG
                .iter()
                .filter(|m| {
                    (state.fx_category == "Tümü" || m.category == state.fx_category)
                        && (q.is_empty()
                            || m.tr.to_lowercase().contains(&q)
                            || m.en.to_lowercase().contains(&q)
                            || m.description_tr.to_lowercase().contains(&q))
                })
                .collect();

            ui.label(
                RichText::new(format!(
                    "{} işlev bulundu (tıklayınca formül çubuğuna eklenir)",
                    filtered.len()
                ))
                .color(pal.text_muted),
            );
            ui.add_space(4.0);

            egui::ScrollArea::vertical()
                .max_height(320.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for meta in filtered {
                        let name = if state.turkish_formulas { meta.tr } else { meta.en };
                        let syn = if state.turkish_formulas {
                            meta.syntax_tr
                        } else {
                            meta.syntax_en
                        };
                        egui::Frame::new()
                            .fill(pal.input_bg)
                            .stroke(egui::Stroke::new(1.0_f32, pal.ribbon_border))
                            .corner_radius(egui::CornerRadius::same(4))
                            .inner_margin(egui::Margin::symmetric(8, 5))
                            .show(ui, |ui| {
                                ui.set_min_width(472.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("{}  ({})", meta.tr, meta.en))
                                            .font(bold_font(12.0))
                                            .color(pal.excel_green_bright),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new("Ekle")
                                                            .font(bold_font(11.0))
                                                            .color(Color32::WHITE),
                                                    )
                                                    .fill(pal.excel_green),
                                                )
                                                .clicked()
                                            {
                                                state.edit_buffer = format!("={}(", name);
                                                state.formula_bar_focused = true;
                                                state.editing = true;
                                                state.fx_dialog_open = false;
                                                state.status_message = format!(
                                                    "İşlev eklendi: {} — parametreleri tamamlayıp Enter'a basın",
                                                    syn
                                                );
                                            }
                                        },
                                    );
                                });
                                ui.label(RichText::new(syn).monospace().size(11.0));
                                ui.label(
                                    RichText::new(meta.description_tr)
                                        .size(11.0)
                                        .color(pal.text_muted),
                                );
                            });
                        ui.add_space(3.0);
                    }
                });
        });

    if !open {
        state.fx_dialog_open = false;
    }
}

fn draw_confirm_delete_filtered(ctx: &egui::Context, state: &mut AppState) {
    if !state.confirm_delete_filtered_open {
        return;
    }
    let pal = state.palette();
    let sheet = state.wb.active_sheet();
    let count = sheet
        .filter
        .visible_rows
        .len()
        .saturating_sub(sheet.filter.header_row + 1);

    let mut open = true;
    egui::Window::new("Filtrelenen Satırları Sil")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(
                RichText::new(format!(
                    "Aktif filtrede eşleşen {} veri satırı tablodan silinecek.",
                    count
                ))
                .font(bold_font(13.0)),
            );
            ui.add_space(4.0);
            ui.label("- Başlık satırı korunur.");
            ui.label("- Sütunlar yerinde sıkıştırılır, RAM artışı yaşanmaz.");
            ui.label("- Ctrl+Z ile geri alabilirsiniz.");
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("İptal").clicked() {
                        state.confirm_delete_filtered_open = false;
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(format!("{} Satırı Sil", count))
                                    .font(bold_font(12.0))
                                    .color(Color32::WHITE),
                            )
                            .fill(pal.danger_red),
                        )
                        .clicked()
                    {
                        state.confirm_delete_filtered_open = false;
                        state.execute_delete_filtered_visible_rows();
                    }
                });
            });
        });

    if !open {
        state.confirm_delete_filtered_open = false;
    }
}

fn draw_find_replace_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.find_dialog.open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    let title = if state.find_dialog.replace_mode {
        "Bul ve Değiştir (Ctrl+H)"
    } else {
        "Bul (Ctrl+F)"
    };
    egui::Window::new(title)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.set_width(360.0);
            ui.horizontal(|ui| {
                ui.label("Aranan:      ");
                ui.text_edit_singleline(&mut state.find_dialog.find_text);
            });
            if state.find_dialog.replace_mode {
                ui.horizontal(|ui| {
                    ui.label("Yeni Değer:");
                    ui.text_edit_singleline(&mut state.find_dialog.replace_text);
                });
            }
            ui.checkbox(&mut state.find_dialog.case_sensitive, "Büyük/küçük harf duyarlı");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Tümünü Bul")
                                .font(bold_font(12.0))
                                .color(Color32::WHITE),
                        )
                        .fill(pal.excel_green),
                    )
                    .clicked()
                {
                    let s_idx = state.wb.active_sheet;
                    let matches = state.wb.find_all(
                        s_idx,
                        &state.find_dialog.find_text,
                        state.find_dialog.case_sensitive,
                        10_000,
                    );
                    state.find_dialog.status = format!("{} eşleşme bulundu", matches.len());
                    state.find_dialog.matches = matches;
                    state.find_dialog.current_match = 0;
                    jump_to_current_match(state);
                }

                if !state.find_dialog.matches.is_empty() && ui.button("Sonraki").clicked() {
                    state.find_dialog.current_match =
                        (state.find_dialog.current_match + 1) % state.find_dialog.matches.len();
                    jump_to_current_match(state);
                }

                if state.find_dialog.replace_mode && ui.button("Tümünü Değiştir").clicked() {
                    let s_idx = state.wb.active_sheet;
                    let find = state.find_dialog.find_text.clone();
                    let rep = state.find_dialog.replace_text.clone();
                    let cs = state.find_dialog.case_sensitive;
                    let n = state.wb.replace_all(s_idx, &find, &rep, cs);
                    state.find_dialog.status = format!("{} hücre değiştirildi", n);
                    state.sync_formula_bar_from_selection();
                }
            });
            if !state.find_dialog.status.is_empty() {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(&state.find_dialog.status).color(pal.excel_green_bright),
                );
            }
        });
    if !open {
        state.find_dialog.open = false;
    }
}

fn jump_to_current_match(state: &mut AppState) {
    if let Some(m) = state
        .find_dialog
        .matches
        .get(state.find_dialog.current_match)
        .cloned()
    {
        state.selection.set_single(m.row, m.col);
        state.scroll_y = (m.row as f64 * 22.0 * state.zoom as f64 - 120.0).max(0.0);
        state.sync_formula_bar_from_selection();
    }
}

fn draw_sort_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.sort_dialog.open {
        return;
    }
    let pal = state.palette();
    let s_idx = state.wb.active_sheet;
    let col_count = state.wb.sheets[s_idx].col_count().max(1);
    let mut col_labels: Vec<String> = Vec::with_capacity(col_count);
    let mut buf = String::new();
    for c in 0..col_count {
        state.wb.sheets[s_idx].format_cell_into(
            0,
            c,
            &state.wb.string_pool,
            &state.wb.style_table,
            &mut buf,
        );
        let lbl = if buf.is_empty() {
            format!("Sütun {}", col_index_to_letters(c))
        } else {
            format!("{} ({})", col_index_to_letters(c), buf)
        };
        col_labels.push(lbl);
    }

    let mut open = true;
    let mut run_sort = false;
    egui::Window::new("Özel Sırala")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(340.0);
            let cur_col = state.sort_dialog.col.min(col_count - 1);
            ui.horizontal(|ui| {
                ui.label("Sıralama Ölçütü:");
                egui::ComboBox::from_id_salt("sort_col_select")
                    .selected_text(&col_labels[cur_col])
                    .width(200.0)
                    .show_ui(ui, |ui| {
                        for (c, lbl) in col_labels.iter().enumerate() {
                            ui.selectable_value(&mut state.sort_dialog.col, c, lbl);
                        }
                    });
            });
            ui.horizontal(|ui| {
                ui.label("Sıralama Düzeni:");
                ui.radio_value(&mut state.sort_dialog.ascending, true, "A'dan Z'ye (Artan)");
                ui.radio_value(&mut state.sort_dialog.ascending, false, "Z'den A'ya (Azalan)");
            });
            ui.checkbox(&mut state.sort_dialog.has_header, "Verilerimde üstbilgi (başlık) satırı var");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("İptal").clicked() {
                        state.sort_dialog.open = false;
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Sırala")
                                    .font(bold_font(12.0))
                                    .color(Color32::WHITE),
                            )
                            .fill(pal.excel_green),
                        )
                        .clicked()
                    {
                        run_sort = true;
                        state.sort_dialog.open = false;
                    }
                });
            });
        });

    if !open {
        state.sort_dialog.open = false;
    }
    if run_sort {
        let t0 = std::time::Instant::now();
        let col = state.sort_dialog.col;
        let asc = state.sort_dialog.ascending;
        let has_hdr = state.sort_dialog.has_header;
        state.wb.sheets[s_idx].sort_by_column(
            col,
            asc,
            has_hdr,
            &state.wb.string_pool,
            &state.wb.style_table,
        );
        state.wb.dirty = true;
        state.sync_formula_bar_from_selection();
        state.status_message = format!(
            "Sütun {} sıralandı ({} ms)",
            col_index_to_letters(col),
            t0.elapsed().as_millis()
        );
    }
}

fn draw_text_to_cols_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.text_to_cols_dialog.open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    let mut run_split = false;

    egui::Window::new("Metni Sütunlara Dönüştür")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(360.0);
            ui.label(
                RichText::new(format!(
                    "Hedef Sütun: {}",
                    col_index_to_letters(state.text_to_cols_dialog.col)
                ))
                .font(bold_font(12.0)),
            );
            ui.add_space(4.0);
            ui.label("Ayırıcı karakteri seçin:");
            ui.radio_value(&mut state.text_to_cols_dialog.delimiter_preset, 0, "Noktalı Virgül ( ; )");
            ui.radio_value(&mut state.text_to_cols_dialog.delimiter_preset, 1, "Virgül ( , )");
            ui.radio_value(&mut state.text_to_cols_dialog.delimiter_preset, 2, "Sekme ( Tab )");
            ui.radio_value(&mut state.text_to_cols_dialog.delimiter_preset, 3, "Boşluk ( Space )");
            ui.radio_value(&mut state.text_to_cols_dialog.delimiter_preset, 4, "Dikey Çizgi ( | )");
            ui.horizontal(|ui| {
                ui.radio_value(&mut state.text_to_cols_dialog.delimiter_preset, 5, "Diğer:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.text_to_cols_dialog.custom_delim)
                        .desired_width(60.0),
                );
            });
            ui.checkbox(&mut state.text_to_cols_dialog.has_header, "1. satır başlık (bölünmesin)");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("İptal").clicked() {
                        state.text_to_cols_dialog.open = false;
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Sütunlara Böl")
                                    .font(bold_font(12.0))
                                    .color(Color32::WHITE),
                            )
                            .fill(pal.excel_green),
                        )
                        .clicked()
                    {
                        run_split = true;
                        state.text_to_cols_dialog.open = false;
                    }
                });
            });
        });

    if !open {
        state.text_to_cols_dialog.open = false;
    }
    if run_split {
        let delim = match state.text_to_cols_dialog.delimiter_preset {
            0 => ";",
            1 => ",",
            2 => "\t",
            3 => " ",
            4 => "|",
            _ => state.text_to_cols_dialog.custom_delim.as_str(),
        }
        .to_string();
        let s_idx = state.wb.active_sheet;
        let col = state.text_to_cols_dialog.col;
        let has_hdr = state.text_to_cols_dialog.has_header;
        let t0 = std::time::Instant::now();
        let added = state.wb.split_column_by_delimiter(s_idx, col, &delim, has_hdr);
        state.sync_formula_bar_from_selection();
        state.status_message = if added > 0 {
            format!(
                "Sütun {} bölündü: {} yeni sütun eklendi ({} ms)",
                col_index_to_letters(col),
                added,
                t0.elapsed().as_millis()
            )
        } else {
            "Seçilen ayırıcıyla bölünecek veri bulunamadı".to_string()
        };
    }
}

fn draw_remove_dups_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.remove_dups_dialog.open {
        return;
    }
    let pal = state.palette();
    let s_idx = state.wb.active_sheet;
    let col_count = state.wb.sheets[s_idx].col_count();
    if state.remove_dups_dialog.selected_cols.len() != col_count {
        state.remove_dups_dialog.selected_cols.resize(col_count, true);
    }

    let mut open = true;
    let mut run_dedup = false;
    egui::Window::new("Yinelenenleri Kaldır")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(340.0);
            ui.label("Tekrar kontrolü yapılacak sütunları seçin:");
            ui.horizontal(|ui| {
                if ui.small_button("Tümünü Seç").clicked() {
                    for v in &mut state.remove_dups_dialog.selected_cols {
                        *v = true;
                    }
                }
                if ui.small_button("Seçimi Kaldır").clicked() {
                    for v in &mut state.remove_dups_dialog.selected_cols {
                        *v = false;
                    }
                }
            });
            ui.checkbox(&mut state.remove_dups_dialog.has_header, "Verilerimde üstbilgi var");
            ui.separator();

            let mut buf = String::new();
            egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                for c in 0..col_count {
                    state.wb.sheets[s_idx].format_cell_into(
                        0,
                        c,
                        &state.wb.string_pool,
                        &state.wb.style_table,
                        &mut buf,
                    );
                    let lbl = if buf.is_empty() {
                        format!("Sütun {}", col_index_to_letters(c))
                    } else {
                        format!("{} — {}", col_index_to_letters(c), buf)
                    };
                    ui.checkbox(&mut state.remove_dups_dialog.selected_cols[c], lbl);
                }
            });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("İptal").clicked() {
                        state.remove_dups_dialog.open = false;
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Yinelenenleri Kaldır")
                                    .font(bold_font(12.0))
                                    .color(Color32::WHITE),
                            )
                            .fill(pal.excel_green),
                        )
                        .clicked()
                    {
                        run_dedup = true;
                        state.remove_dups_dialog.open = false;
                    }
                });
            });
        });

    if !open {
        state.remove_dups_dialog.open = false;
    }
    if run_dedup {
        let cols: Vec<usize> = state
            .remove_dups_dialog
            .selected_cols
            .iter()
            .enumerate()
            .filter_map(|(i, &sel)| if sel { Some(i) } else { None })
            .collect();
        let t0 = std::time::Instant::now();
        let removed = state
            .wb
            .remove_duplicates(s_idx, &cols, state.remove_dups_dialog.has_header);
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

fn draw_col_summary_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.col_summary_dialog.open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    let col_letter = col_index_to_letters(state.col_summary_dialog.col);
    let sum = &state.col_summary_dialog.summary;

    egui::Window::new(format!("Sütun {} Özeti", col_letter))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(340.0);
            ui.label(format!("Toplam Veri Satırı: {}", sum.total_rows));
            ui.label(format!("Dolu Hücre: {}  |  Boş Hücre: {}", sum.non_empty, sum.blanks));
            ui.label(format!("Benzersiz Değer Sayısı: {}", sum.unique_count));
            if sum.numeric_count > 0 {
                ui.separator();
                ui.label(format!("Sayısal Hücre: {}", sum.numeric_count));
                ui.label(format!("Toplam: {:.2}  |  Ortalama: {:.2}", sum.sum, sum.avg));
                ui.label(format!("En Küçük: {:.2}  |  En Büyük: {:.2}", sum.min, sum.max));
            }
            if !sum.top_values.is_empty() {
                ui.separator();
                ui.label(
                    RichText::new("En Sık Geçen Değerler:")
                        .font(bold_font(12.0))
                        .color(pal.excel_green_bright),
                );
                egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                    for (val, cnt) in &sum.top_values {
                        ui.horizontal(|ui| {
                            ui.label(val);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(format!("{} adet", cnt)).color(pal.text_muted));
                            });
                        });
                    }
                });
            }
        });
    if !open {
        state.col_summary_dialog.open = false;
    }
}

fn draw_rename_sheet_dialog(ctx: &egui::Context, state: &mut AppState) {
    let Some((idx, mut name)) = state.rename_sheet_modal.take() else {
        return;
    };
    let mut keep = true;
    egui::Window::new("Sayfayı Yeniden Adlandır")
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.text_edit_singleline(&mut name);
            ui.horizontal(|ui| {
                if ui.button("Kaydet").clicked() && !name.trim().is_empty() {
                    if let Some(s) = state.wb.sheets.get_mut(idx) {
                        s.name = name.trim().to_string();
                        state.wb.dirty = true;
                    }
                    keep = false;
                }
                if ui.button("İptal").clicked() {
                    keep = false;
                }
            });
        });
    if keep {
        state.rename_sheet_modal = Some((idx, name));
    }
}

fn draw_stats_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.stats_modal_open {
        return;
    }
    let mut open = true;
    let sheet = state.wb.active_sheet();
    let heap_mb = state.wb.estimated_heap_bytes() as f64 / (1024.0 * 1024.0);
    egui::Window::new("Çalışma Kitabı İstatistikleri")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(320.0);
            ui.label(format!("Aktif Sayfa: {}", sheet.name));
            ui.label(format!("Toplam Sayfa: {}", state.wb.sheets.len()));
            ui.label(format!("Satır Sayısı: {}", sheet.row_count));
            ui.label(format!("Sütun Sayısı: {}", sheet.col_count()));
            ui.label(format!("Benzersiz Metin Havuzu: {}", state.wb.string_pool.len()));
            ui.label(format!("Benzersiz Stil Sayısı: {}", state.wb.style_table.all().len()));
            ui.separator();
            ui.label(format!("Veri Motoru Belleği: {:.2} MB", heap_mb));
            ui.label(format!("Toplam Süreç RAM: {:.1} MB", state.last_ram_mb));
        });
    if !open {
        state.stats_modal_open = false;
    }
}

fn draw_update_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.update_modal_open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    egui::Window::new("RustExcel Otomatik Güncelleme")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(format!("Mevcut Sürüm: v{}", updater::CURRENT_VERSION));
            ui.label(format!(
                "GitHub Deposu: github.com/{}/{}",
                updater::GITHUB_OWNER,
                updater::GITHUB_REPO
            ));
            ui.separator();

            if let Some(ref rel) = state.available_update.clone() {
                ui.label(
                    RichText::new(format!("Yeni Sürüm Hazır: {} (v{})", rel.tag_name, rel.version))
                        .font(bold_font(14.0))
                        .color(pal.excel_green_bright),
                );
                if let Some(ref asset) = rel.asset_name {
                    ui.label(RichText::new(format!("Paket: {}", asset)).color(pal.text_muted));
                }
                if !rel.notes.is_empty() {
                    egui::ScrollArea::vertical().max_height(120.0).show(ui, |ui| {
                        ui.label(&rel.notes);
                    });
                }
                ui.add_space(8.0);
                if state.updating_now {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("İndiriliyor ve kuruluyor...");
                    });
                } else if let Some(ref url) = rel.download_url {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("İndir ve Otomatik Güncelle")
                                    .font(bold_font(12.0))
                                    .color(Color32::WHITE),
                            )
                            .fill(pal.excel_green),
                        )
                        .clicked()
                    {
                        state.updating_now = true;
                        updater::download_and_install_async(
                            url.clone(),
                            rel.is_setup_installer,
                            state.update_tx.clone(),
                            ctx.clone(),
                        );
                    }
                } else {
                    ui.hyperlink_to("GitHub Release Sayfasını Aç", &rel.html_url);
                }
            } else {
                ui.label(&state.update_status);
                ui.add_space(6.0);
                if ui.button("Tekrar Kontrol Et").clicked() {
                    state.update_status = "GitHub kontrol ediliyor...".to_string();
                    updater::check_for_updates_async(state.update_tx.clone(), ctx.clone());
                }
            }
        });
    if !open {
        state.update_modal_open = false;
    }
}
