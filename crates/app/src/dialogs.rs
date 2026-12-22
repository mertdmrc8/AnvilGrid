//! Uygulama içi modal pencereler: filtrelenen satır silme onayı, Bul & Değiştir,
//! sayfa yeniden adlandırma ve GitHub otomatik güncelleme diyaloğu.

use egui::{Color32, RichText};

use crate::state::AppState;
use crate::theme::{EXCEL_DANGER_RED, EXCEL_GREEN, EXCEL_GREEN_DARK};
use crate::updater;

pub fn draw_dialogs(ctx: &egui::Context, state: &mut AppState) {
    draw_confirm_delete_filtered(ctx, state);
    draw_find_replace_dialog(ctx, state);
    draw_rename_sheet_dialog(ctx, state);
    draw_update_dialog(ctx, state);
}

fn draw_confirm_delete_filtered(ctx: &egui::Context, state: &mut AppState) {
    if !state.confirm_delete_filtered_open {
        return;
    }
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
                    "Aktif filtrede eşleşen {} veri satırı kalıcı olarak tablodan silinecek.",
                    count
                ))
                .strong()
                .size(13.5),
            );
            ui.add_space(4.0);
            ui.label("• Başlık satırı korunur.");
            ui.label("• Sütunlar yerinde sıkıştırılır — RAM artışı yaşanmaz.");
            ui.label("• Ctrl+Z ile geri alabilirsiniz.");
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("İptal").clicked() {
                        state.confirm_delete_filtered_open = false;
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(format!("🗑 {} Satırı Sil", count))
                                    .color(Color32::WHITE)
                                    .strong(),
                            )
                            .fill(EXCEL_DANGER_RED),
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
                        egui::Button::new(RichText::new("Tümünü Bul").color(Color32::WHITE))
                            .fill(EXCEL_GREEN),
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

                if !state.find_dialog.matches.is_empty() && ui.button("Sonraki ▶").clicked() {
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
                    RichText::new(&state.find_dialog.status)
                        .color(EXCEL_GREEN_DARK)
                        .size(12.0),
                );
            }
        });
    if !open {
        state.find_dialog.open = false;
    }
}

fn jump_to_current_match(state: &mut AppState) {
    if let Some(m) = state.find_dialog.matches.get(state.find_dialog.current_match).cloned() {
        state.selection.set_single(m.row, m.col);
        state.scroll_y = (m.row as f64 * 22.0 * state.zoom as f64 - 120.0).max(0.0);
        state.sync_formula_bar_from_selection();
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

fn draw_update_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.update_modal_open {
        return;
    }
    let mut open = true;
    egui::Window::new("RustExcel Otomatik Güncelleme")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(format!(
                "Mevcut Sürüm: v{}",
                updater::CURRENT_VERSION
            ));
            ui.label(format!(
                "GitHub Deposu: github.com/{}/{}",
                updater::GITHUB_OWNER,
                updater::GITHUB_REPO
            ));
            ui.separator();

            if let Some(ref rel) = state.available_update.clone() {
                ui.label(
                    RichText::new(format!("Yeni Sürüm Hazır: {} (v{})", rel.tag_name, rel.version))
                        .color(EXCEL_GREEN_DARK)
                        .strong()
                        .size(14.0),
                );
                if let Some(ref asset) = rel.asset_name {
                    ui.label(RichText::new(format!("Paket: {}", asset)).size(11.5).color(Color32::from_gray(90)));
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
                                RichText::new("⬇ İndir ve Otomatik Güncelle")
                                    .color(Color32::WHITE)
                                    .strong(),
                            )
                            .fill(EXCEL_GREEN),
                        )
                        .clicked()
                    {
                        state.updating_now = true;
                        updater::download_and_install_async(url.clone(), state.update_tx.clone());
                    }
                } else {
                    ui.hyperlink_to("GitHub Release Sayfasını Aç", &rel.html_url);
                }
            } else {
                ui.label(&state.update_status);
            }
        });
    if !open {
        state.update_modal_open = false;
    }
}
