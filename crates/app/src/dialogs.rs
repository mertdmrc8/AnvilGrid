//! Uygulama içi modal pencereler: filtrelenen satır silme onayı, Bul & Değiştir,
//! sayfa yeniden adlandırma, çalışma kitabı istatistikleri ve GitHub otomatik güncelleme diyaloğu.

use egui::{Color32, RichText};
use anvilgrid_core::{
    col_index_to_letters, create_pivot_sheet, format_as_table, parse_a1_ref, BorderLine,
    CellBorders, CellValue, ChartKind, ChartSpec, ColorRgb, CondFormatKind, CondFormatRule,
    DataValidation, HAlign, NumberFormat, PivotAgg, PivotSpec, TablePreset, ValidationKind,
};

use crate::state::{
    AppState, DeleteCellsMode, FormatCellsTab, InsertCellsMode, PasteSpecialMode,
    PendingDirtyAction, PendingFormulaOverwrite, SheetDiffKind,
};
use crate::theme::{
    bold_font, fluent_danger_btn, fluent_primary_btn, fluent_secondary_btn, fluent_segmented_tab,
    regular_font, OFFICE_COLOR_PALETTE,
};
use crate::updater;

pub fn draw_dialogs(ctx: &egui::Context, state: &mut AppState) {
    // Tek merkezli Escape kapatma: açık ComboBox/açılır liste varsa önce o kapanır; çoklu modalda YALNIZCA en üstteki tek modal kapanır!
    if !ctx.memory(|m| m.any_popup_open())
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        if state.bg_progress.is_some() {
            state.cancel_active_bg_job();
            return;
        }
        let mut closed_any = false;
        // Öncelik sırası: en üst onay/uyarı istemleri → alt diyaloglar → ana modallar → yardımcı pencereler
        if state.smart_paste_menu_open {
            state.smart_paste_menu_open = false;
            closed_any = true;
        } else if state.pending_formula_overwrite.take().is_some() {
            closed_any = true;
        } else if state.large_copy_warning.take().is_some() {
            closed_any = true;
        } else if state.confirm_close_open {
            state.confirm_close_open = false;
            closed_any = true;
        } else if state.confirm_delete_filtered_open {
            state.confirm_delete_filtered_open = false;
            closed_any = true;
        } else if state.autorecover_prompt.take().is_some() {
            closed_any = true;
        } else if state.rename_sheet_modal.take().is_some() {
            closed_any = true;
        } else if state.custom_numfmt_dialog.open {
            state.custom_numfmt_dialog.open = false;
            closed_any = true;
        } else {
            let flags: [&mut bool; 43] = [
                &mut state.command_palette_open,
                &mut state.sheet_picker_open,
                &mut state.print_dialog.open,
                &mut state.settings_open,
                &mut state.delete_cells_dialog.open,
                &mut state.insert_cells_dialog.open,
                &mut state.format_cells_dialog.open,
                &mut state.protect_sheet_dialog.open,
                &mut state.find_dialog.open,
                &mut state.cond_fmt_dialog.open,
                &mut state.cf_manager_dialog.open,
                &mut state.formula_eval_dialog.open,
                &mut state.scenario_dialog.open,
                &mut state.data_table_dialog.open,
                &mut state.feedback_dialog.open,
                &mut state.validation_dialog.open,
                &mut state.comment_dialog.open,
                &mut state.sort_dialog.open,
                &mut state.pivot_dialog.open,
                &mut state.chart_dialog.open,
                &mut state.name_manager_dialog.open,
                &mut state.row_height_dialog.open,
                &mut state.paste_special_open,
                &mut state.table_format_dialog.open,
                &mut state.hyperlink_dialog.open,
                &mut state.goal_seek_dialog.open,
                &mut state.error_audit_dialog.open,
                &mut state.text_to_cols_dialog.open,
                &mut state.remove_dups_dialog.open,
                &mut state.col_summary_dialog.open,
                &mut state.subtotal_dialog.open,
                &mut state.unhide_sheets_modal_open,
                &mut state.debit_credit_dialog.open,
                &mut state.vat_tevkifat_dialog.open,
                &mut state.compare_sheets_dialog.open,
                &mut state.text_numbers_dialog.open,
                &mut state.fx_dialog_open,
                &mut state.quick_analysis_open,
                &mut state.update_modal_open,
                &mut state.stats_modal_open,
                &mut state.shortcuts_modal_open,
                &mut state.charts_window_open,
                &mut state.watch_window_open,
            ];
            for f in flags {
                if *f {
                    *f = false;
                    closed_any = true;
                    break;
                }
            }
        }
        if closed_any {
            ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
            return;
        }
    }

    draw_autorecover_dialog(ctx, state);
    draw_confirm_close_dialog(ctx, state);
    draw_protect_sheet_dialog(ctx, state);
    draw_delete_cells_dialog(ctx, state);
    draw_insert_cells_dialog(ctx, state);
    draw_format_cells_dialog(ctx, state);
    draw_custom_numfmt_dialog(ctx, state);
    draw_command_palette(ctx, state);
    draw_pivot_dialog(ctx, state);
    draw_chart_dialog(ctx, state);
    draw_name_manager_dialog(ctx, state);
    draw_row_height_dialog(ctx, state);
    draw_paste_special_dialog(ctx, state);
    draw_table_format_dialog(ctx, state);
    draw_hyperlink_dialog(ctx, state);
    draw_goal_seek_dialog(ctx, state);
    draw_error_audit_dialog(ctx, state);
    draw_fx_dialog(ctx, state);
    draw_cond_fmt_dialog(ctx, state);
    draw_cf_manager_dialog(ctx, state);
    draw_formula_eval_dialog(ctx, state);
    draw_watch_window(ctx, state);
    draw_scenario_manager_dialog(ctx, state);
    draw_data_table_dialog(ctx, state);
    crate::feedback::draw_feedback_dialog(ctx, state);
    draw_validation_dialog(ctx, state);
    draw_comment_dialog(ctx, state);
    draw_confirm_delete_filtered(ctx, state);
    draw_find_replace_dialog(ctx, state);
    draw_sort_dialog(ctx, state);
    draw_text_to_cols_dialog(ctx, state);
    draw_remove_dups_dialog(ctx, state);
    draw_col_summary_dialog(ctx, state);
    draw_subtotal_dialog(ctx, state);
    draw_sheet_picker_popup(ctx, state);
    draw_unhide_sheets_dialog(ctx, state);
    draw_rename_sheet_dialog(ctx, state);
    draw_stats_dialog(ctx, state);
    draw_shortcuts_dialog(ctx, state);
    draw_quick_analysis_dialog(ctx, state);
    draw_print_dialog(ctx, state);
    draw_update_dialog(ctx, state);
    draw_large_copy_warning_dialog(ctx, state);
    draw_debit_credit_dialog(ctx, state);
    draw_vat_tevkifat_dialog(ctx, state);
    draw_compare_sheets_dialog(ctx, state);
    draw_formula_overwrite_guard_dialog(ctx, state);
    draw_text_numbers_dialog(ctx, state);
    draw_bg_progress_card(ctx, state);
    crate::settings::draw_settings_dialog(ctx, state);
}

/// Çökme / ani kapanma sonrası algılanan Otomatik Kurtarma penceresi.
fn draw_autorecover_dialog(ctx: &egui::Context, state: &mut AppState) {
    let Some(info) = state.autorecover_prompt.clone() else {
        return;
    };
    let pal = state.palette();
    let mut keep = true;
    egui::Window::new("AnvilGrid — Otomatik Kurtarma")
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(400.0);
            ui.label(
                RichText::new("Önceki oturumdan kurtarılabilir bir çalışma kitabı bulundu!")
                    .font(bold_font(13.0)),
            );
            ui.add_space(6.0);
            ui.label(format!("Dosya: {}", info.original_name));
            ui.label(RichText::new(format!("Yedek Zamanı: {}", info.saved_at)).color(pal.text_muted));
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "Yedeği Sil").clicked() {
                        crate::persistence::clear_autorecover();
                        keep = false;
                    }
                    ui.add_space(6.0);
                    if fluent_primary_btn(ui, &pal, "Kurtar ve Aç").clicked() {
                        state.open_path_async(info.backup_path.clone());
                        keep = false;
                    }
                });
            });
        });
    if !keep {
        state.autorecover_prompt = None;
    }
}

/// Sayfayı Koru / Korumayı Kaldır penceresi (`Gözden Geçir → Sayfayı Koru`).
fn draw_protect_sheet_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.protect_sheet_dialog.open {
        return;
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.protect_sheet_dialog.open = false;
        return;
    }
    let pal = state.palette();
    let s_idx = state.wb.active_sheet;
    let is_prot = state.wb.sheets[s_idx].protected;
    let title = if is_prot {
        "Sayfa Korumasını Kaldır"
    } else {
        "Sayfayı Koru"
    };

    let mut open = true;
    egui::Window::new(title)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(360.0);
            if is_prot {
                ui.label("Aktif sayfa şu an korumalı. Korumayı kaldırmak için onaylayın.");
                if state.wb.sheets[s_idx].protect_password.is_some() {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label("Parola:");
                        ui.add(
                            egui::TextEdit::singleline(&mut state.protect_sheet_dialog.password_input)
                                .password(true)
                                .desired_width(220.0),
                        );
                    });
                }
                if !state.protect_sheet_dialog.error_msg.is_empty() {
                    ui.label(
                        RichText::new(&state.protect_sheet_dialog.error_msg)
                            .color(pal.danger_red),
                    );
                }
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                            state.protect_sheet_dialog.open = false;
                        }
                        ui.add_space(6.0);
                        if fluent_danger_btn(ui, &pal, "Korumayı Kaldır").clicked() {
                            let expected = state.wb.sheets[s_idx].protect_password.as_deref();
                            let entered = state.protect_sheet_dialog.password_input.as_str();
                            if expected.is_none() || expected == Some(entered) {
                                state.wb.sheets[s_idx].protected = false;
                                state.wb.sheets[s_idx].protect_password = None;
                                state.wb.dirty = true;
                                state.protect_sheet_dialog.open = false;
                                state.status_message = "Sayfa koruması kaldırıldı".to_string();
                            } else {
                                state.protect_sheet_dialog.error_msg =
                                    "Parola hatalı! Lütfen tekrar deneyin.".to_string();
                            }
                        }
                    });
                });
            } else {
                ui.radio_value(
                    &mut state.protect_sheet_dialog.formulas_only,
                    false,
                    "Tüm hücreleri kilitle (salt okunur sayfa)",
                );
                ui.radio_value(
                    &mut state.protect_sheet_dialog.formulas_only,
                    true,
                    "Yalnızca formül içeren hücreleri kilitle",
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label("Parola (isteğe bağlı):");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.protect_sheet_dialog.password_input)
                            .password(true)
                            .desired_width(180.0),
                    );
                });
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                            state.protect_sheet_dialog.open = false;
                        }
                        ui.add_space(6.0);
                        if fluent_primary_btn(ui, &pal, "Sayfayı Koru").clicked() {
                            let pw = state.protect_sheet_dialog.password_input.trim().to_string();
                            state.wb.sheets[s_idx].protected = true;
                            state.wb.sheets[s_idx].protect_formulas_only =
                                state.protect_sheet_dialog.formulas_only;
                            state.wb.sheets[s_idx].protect_password =
                                if pw.is_empty() { None } else { Some(pw) };
                            state.wb.dirty = true;
                            state.protect_sheet_dialog.open = false;
                            state.status_message = if state.wb.sheets[s_idx].protect_formulas_only {
                                "Sayfa koruması aktif (formül hücreleri kilitlendi)".to_string()
                            } else {
                                "Sayfa koruması aktif (tüm hücreler kilitlendi)".to_string()
                            };
                        }
                    });
                });
            }
        });
    if !open {
        state.protect_sheet_dialog.open = false;
    }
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
    egui::Window::new("AnvilGrid — Değişiklikleri Kaydet")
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
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                        state.confirm_close_open = false;
                        state.pending_dirty_action = PendingDirtyAction::None;
                    }
                    ui.add_space(6.0);
                    if fluent_danger_btn(ui, &pal, "Kaydetme").clicked() {
                        let act = state.pending_dirty_action.clone();
                        state.confirm_close_open = false;
                        state.pending_dirty_action = PendingDirtyAction::None;
                        execute_pending_dirty_action(ctx, state, act);
                    }
                    ui.add_space(6.0);
                    if fluent_primary_btn(ui, &pal, "Kaydet").clicked() {
                        if state.save_current_or_prompt(false) {
                            let act = state.pending_dirty_action.clone();
                            state.confirm_close_open = false;
                            state.pending_dirty_action = PendingDirtyAction::None;
                            execute_pending_dirty_action(ctx, state, act);
                        }
                    }
                });
            });
        });

    if !open {
        state.confirm_close_open = false;
        state.pending_dirty_action = PendingDirtyAction::None;
    }
}

fn execute_pending_dirty_action(
    ctx: &egui::Context,
    state: &mut AppState,
    action: PendingDirtyAction,
) {
    match action {
        PendingDirtyAction::CloseApp | PendingDirtyAction::None => {
            state.allow_close_confirmed = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        PendingDirtyAction::NewWorkbook => {
            state.reset_to_new_workbook();
        }
        PendingDirtyAction::OpenFile => {
            state.start_open_file_dialog();
        }
        PendingDirtyAction::OpenPath(path) => {
            state.open_path_async(path);
        }
    }
}

/// Koşullu Biçimlendirme kuralları ekleme/yönetme penceresi (8 MS Excel kural türü).
fn draw_cond_fmt_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.cond_fmt_dialog.open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    let kinds = [
        "Büyüktür (>)",
        "Küçüktür (<)",
        "Arasında",
        "Metin Eşittir",
        "Metin İçerir",
        "Yinelenen Değerler",
        "Veri Çubuğu (Data Bar)",
        "3 Renkli Isı Ölçeği (Kırmızı→Sarı→Yeşil)",
        "Formül Kullan (=$C2>1000)",
    ];
    let presets = [
        ("Kırmızı Vurgu", ColorRgb::new(255, 199, 206), ColorRgb::new(156, 0, 6)),
        ("Yeşil Vurgu", ColorRgb::new(198, 239, 206), ColorRgb::new(0, 97, 0)),
        ("Sarı Vurgu", ColorRgb::new(255, 235, 156), ColorRgb::new(156, 101, 0)),
        ("Mavi Vurgu", ColorRgb::new(217, 225, 242), ColorRgb::new(31, 78, 120)),
    ];

    egui::Window::new("Koşullu Biçimlendirme Kuralları")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(420.0);
            let (r0, r1, c0, c1) = state.selection.normalized();
            ui.label(
                RichText::new(format!(
                    "Seçili Aralık: {}{}:{}{}",
                    col_index_to_letters(c0),
                    r0 + 1,
                    col_index_to_letters(c1),
                    r1 + 1
                ))
                .font(bold_font(12.0)),
            );
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                ui.label("Kural Türü:");
                egui::ComboBox::from_id_salt("cf_kind_combo")
                    .selected_text(kinds[state.cond_fmt_dialog.kind_idx.min(kinds.len() - 1)])
                    .width(290.0)
                    .show_ui(ui, |ui| {
                        for (i, &k) in kinds.iter().enumerate() {
                            ui.selectable_value(&mut state.cond_fmt_dialog.kind_idx, i, k);
                        }
                    });
            });

            match state.cond_fmt_dialog.kind_idx {
                0 | 1 | 3 | 4 => {
                    ui.horizontal(|ui| {
                        ui.label("Değer:");
                        ui.text_edit_singleline(&mut state.cond_fmt_dialog.val1);
                    });
                }
                2 => {
                    ui.horizontal(|ui| {
                        ui.label("En Az:");
                        ui.add(egui::TextEdit::singleline(&mut state.cond_fmt_dialog.val1).desired_width(110.0));
                        ui.label("En Çok:");
                        ui.add(egui::TextEdit::singleline(&mut state.cond_fmt_dialog.val2).desired_width(110.0));
                    });
                }
                8 => {
                    ui.horizontal(|ui| {
                        ui.label("Formül:");
                        ui.add(
                            egui::TextEdit::singleline(&mut state.cond_fmt_dialog.val1)
                                .desired_width(290.0)
                                .hint_text("=$C2>1000 veya =B2=\"İstanbul\""),
                        );
                    });
                }
                _ => {}
            }

            if state.cond_fmt_dialog.kind_idx <= 5 || state.cond_fmt_dialog.kind_idx == 8 {
                ui.horizontal(|ui| {
                    ui.label("Biçim Stili:");
                    egui::ComboBox::from_id_salt("cf_preset_combo")
                        .selected_text(presets[state.cond_fmt_dialog.preset_idx.min(presets.len() - 1)].0)
                        .width(180.0)
                        .show_ui(ui, |ui| {
                            for (i, &(lbl, _, _)) in presets.iter().enumerate() {
                                ui.selectable_value(&mut state.cond_fmt_dialog.preset_idx, i, lbl);
                            }
                        });
                });
            }

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if fluent_primary_btn(ui, &pal, "Kural Ekle").clicked() {
                    let s_idx = state.wb.active_sheet;
                    let pr0 = state.wb.sheets[s_idx].visual_to_physical_row(r0);
                    let pr1 = state.wb.sheets[s_idx].visual_to_physical_row(r1);
                    let parse_f = |s: &str| {
                        s.trim()
                            .parse::<f64>()
                            .or_else(|_| s.trim().replace(',', ".").parse::<f64>())
                            .unwrap_or(0.0)
                    };
                    let (_, fill_c, txt_c) = presets[state.cond_fmt_dialog.preset_idx.min(3)];
                    let kind = match state.cond_fmt_dialog.kind_idx {
                        0 => CondFormatKind::GreaterThan(parse_f(&state.cond_fmt_dialog.val1)),
                        1 => CondFormatKind::LessThan(parse_f(&state.cond_fmt_dialog.val1)),
                        2 => CondFormatKind::Between(
                            parse_f(&state.cond_fmt_dialog.val1),
                            parse_f(&state.cond_fmt_dialog.val2),
                        ),
                        3 => CondFormatKind::EqualsText(state.cond_fmt_dialog.val1.clone()),
                        4 => CondFormatKind::ContainsText(state.cond_fmt_dialog.val1.clone()),
                        5 => CondFormatKind::Duplicates,
                        6 => CondFormatKind::DataBar {
                            color: ColorRgb::new(68, 114, 196),
                        },
                        7 => CondFormatKind::ColorScale3 {
                            low: ColorRgb::new(248, 105, 107),
                            mid: ColorRgb::new(255, 235, 132),
                            high: ColorRgb::new(99, 190, 123),
                        },
                        _ => {
                            let raw = state.cond_fmt_dialog.val1.trim();
                            let f = if raw.starts_with('=') {
                                raw.to_string()
                            } else {
                                format!("={}", raw)
                            };
                            CondFormatKind::Formula(f)
                        }
                    };
                    state.wb.sheets[s_idx].cond_formats.push(CondFormatRule {
                        r0: pr0.min(pr1),
                        c0: c0.min(c1),
                        r1: pr0.max(pr1),
                        c1: c0.max(c1),
                        kind,
                        fill_color: Some(fill_c),
                        text_color: Some(txt_c),
                    });
                    state.wb.dirty = true;
                    state.status_message = "Koşullu biçimlendirme kuralı eklendi".to_string();
                }

                if fluent_secondary_btn(ui, &pal, "Kuralları Yönet...").clicked() {
                    state.cond_fmt_dialog.open = false;
                    state.open_cf_manager();
                }

                let s_idx = state.wb.active_sheet;
                if !state.wb.sheets[s_idx].cond_formats.is_empty()
                    && fluent_secondary_btn(ui, &pal, "Tüm Kuralları Temizle").clicked()
                {
                    state.wb.sheets[s_idx].cond_formats.clear();
                    state.wb.dirty = true;
                    state.status_message = "Tüm koşullu biçimlendirme kuralları temizlendi".to_string();
                }
            });

            let s_idx = state.wb.active_sheet;
            if !state.wb.sheets[s_idx].cond_formats.is_empty() {
                ui.separator();
                ui.label(RichText::new("Aktif Kurallar:").font(bold_font(11.5)));
                let mut remove_idx: Option<usize> = None;
                egui::ScrollArea::vertical()
                    .id_salt("cond_fmt_rules_scroll")
                    .max_height(180.0)
                    .show(ui, |ui| {
                        for (i, rule) in state.wb.sheets[s_idx].cond_formats.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::Label::new(format!(
                                        "{}{}:{}{} — {}",
                                        col_index_to_letters(rule.c0),
                                        rule.r0 + 1,
                                        col_index_to_letters(rule.c1),
                                        rule.r1 + 1,
                                        rule.summary_label()
                                    ))
                                    .truncate(),
                                );
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("Sil").clicked() {
                                        remove_idx = Some(i);
                                    }
                                });
                            });
                        }
                    });
                if let Some(idx) = remove_idx {
                    state.wb.sheets[s_idx].cond_formats.remove(idx);
                    state.wb.dirty = true;
                }
            }
        });

    if !open {
        state.cond_fmt_dialog.open = false;
    }
}

/// Veri Doğrulama (Açılır Liste veya Sayı Aralığı) penceresi.
fn draw_validation_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.validation_dialog.open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    egui::Window::new("Veri Doğrulama Kuralları")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(390.0);
            let (r0, r1, c0, c1) = state.selection.normalized();
            ui.label(
                RichText::new(format!(
                    "Hedef Aralık: {}{}:{}{}",
                    col_index_to_letters(c0),
                    r0 + 1,
                    col_index_to_letters(c1),
                    r1 + 1
                ))
                .font(bold_font(12.0)),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.radio_value(&mut state.validation_dialog.is_list, true, "Açılır Liste");
                ui.radio_value(&mut state.validation_dialog.is_list, false, "Sayı Aralığı");
            });
            ui.add_space(4.0);
            if state.validation_dialog.is_list {
                ui.label("İzin verilen değerler (virgülle ayırın):");
                ui.add(
                    egui::TextEdit::singleline(&mut state.validation_dialog.list_text)
                        .desired_width(360.0),
                );
            } else {
                ui.horizontal(|ui| {
                    ui.label("Minimum:");
                    ui.add(egui::TextEdit::singleline(&mut state.validation_dialog.min_str).desired_width(110.0));
                    ui.label("Maksimum:");
                    ui.add(egui::TextEdit::singleline(&mut state.validation_dialog.max_str).desired_width(110.0));
                });
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if fluent_primary_btn(ui, &pal, "Doğrulamayı Uygula").clicked() {
                    let s_idx = state.wb.active_sheet;
                    let pr0 = state.wb.sheets[s_idx].visual_to_physical_row(r0);
                    let pr1 = state.wb.sheets[s_idx].visual_to_physical_row(r1);
                    let kind = if state.validation_dialog.is_list {
                        let items: Vec<String> = state
                            .validation_dialog
                            .list_text
                            .split(',')
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect();
                        ValidationKind::List(items)
                    } else {
                        let min = state
                            .validation_dialog
                            .min_str
                            .trim()
                            .replace(',', ".")
                            .parse::<f64>()
                            .unwrap_or(0.0);
                        let max = state
                            .validation_dialog
                            .max_str
                            .trim()
                            .replace(',', ".")
                            .parse::<f64>()
                            .unwrap_or(100.0);
                        ValidationKind::NumberRange {
                            min: min.min(max),
                            max: min.max(max),
                        }
                    };
                    state.wb.sheets[s_idx].validations.push(DataValidation {
                        r0: pr0.min(pr1),
                        c0: c0.min(c1),
                        r1: pr0.max(pr1),
                        c1: c0.max(c1),
                        kind,
                    });
                    state.wb.dirty = true;
                    state.validation_dialog.open = false;
                    state.status_message = "Veri doğrulama kuralı uygulandı".to_string();
                }
                let s_idx = state.wb.active_sheet;
                if !state.wb.sheets[s_idx].validations.is_empty()
                    && fluent_secondary_btn(ui, &pal, "Kuralları Temizle").clicked()
                {
                    state.wb.sheets[s_idx].validations.clear();
                    state.wb.dirty = true;
                    state.status_message = "Veri doğrulama kuralları temizlendi".to_string();
                }
            });
        });

    if !open {
        state.validation_dialog.open = false;
    }
}

/// Hücre Notu / Açıklama Ekleme & Düzenleme penceresi.
fn draw_comment_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.comment_dialog.open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    let cell_ref = format!(
        "{}{}",
        col_index_to_letters(state.comment_dialog.col),
        state.comment_dialog.phys_row + 1
    );
    egui::Window::new(format!("Hücre Notu — {}", cell_ref))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(340.0);
            ui.label("Not metni (hücrenin sağ üst köşesinde kırmızı üçgenle görünür):");
            ui.add(
                egui::TextEdit::multiline(&mut state.comment_dialog.text)
                    .desired_rows(4)
                    .desired_width(325.0),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if fluent_primary_btn(ui, &pal, "Notu Kaydet").clicked() {
                    let s_idx = state.wb.active_sheet;
                    let key = (
                        state.comment_dialog.phys_row as u32,
                        state.comment_dialog.col as u32,
                    );
                    if state.comment_dialog.text.trim().is_empty() {
                        state.wb.sheets[s_idx].comments.remove(&key);
                    } else {
                        state.wb.sheets[s_idx]
                            .comments
                            .insert(key, state.comment_dialog.text.trim().to_string());
                    }
                    state.wb.dirty = true;
                    state.comment_dialog.open = false;
                    state.status_message = format!("{} hücresinin notu güncellendi", cell_ref);
                }
                if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                    state.comment_dialog.open = false;
                }
            });
        });
    if !open {
        state.comment_dialog.open = false;
    }
}

/// Özet Tablo (Pivot Table) oluşturucu penceresi (`Ekle → Özet Tablo`).
fn draw_pivot_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.pivot_dialog.open {
        return;
    }
    let pal = state.palette();
    let s_idx = state.wb.active_sheet;
    let col_count = state.wb.sheets[s_idx].col_count().max(1);
    let mut col_labels = Vec::with_capacity(col_count);
    let mut buf = String::new();
    for c in 0..col_count {
        state.wb.sheets[s_idx].format_cell_into(
            0,
            c,
            &state.wb.string_pool,
            &state.wb.style_table,
            &mut buf,
        );
        col_labels.push(if buf.trim().is_empty() {
            format!("Sütun {}", col_index_to_letters(c))
        } else {
            format!("{} ({})", col_index_to_letters(c), buf.trim())
        });
    }

    let mut open = true;
    let mut run_pivot = false;
    egui::Window::new("Özet Tablo (Pivot Table) Oluştur")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(410.0);
            ui.label(
                RichText::new("Aktif filtredeki görünür satırlar milisaniyede özetlenir ve yeni sayfada açılır.")
                    .color(pal.text_muted),
            );
            ui.add_space(6.0);

            let rc = state.pivot_dialog.row_col.min(col_count - 1);
            ui.horizontal(|ui| {
                ui.label("Satır Grubu:   ");
                egui::ComboBox::from_id_salt("pivot_row_col")
                    .selected_text(&col_labels[rc])
                    .width(260.0)
                    .show_ui(ui, |ui| {
                        for (i, lbl) in col_labels.iter().enumerate() {
                            ui.selectable_value(&mut state.pivot_dialog.row_col, i, lbl);
                        }
                    });
            });

            ui.horizontal(|ui| {
                ui.checkbox(&mut state.pivot_dialog.use_col_group, "Sütun Grubu:");
                if state.pivot_dialog.use_col_group {
                    let cc = state.pivot_dialog.col_col.min(col_count - 1);
                    egui::ComboBox::from_id_salt("pivot_col_col")
                        .selected_text(&col_labels[cc])
                        .width(245.0)
                        .show_ui(ui, |ui| {
                            for (i, lbl) in col_labels.iter().enumerate() {
                                ui.selectable_value(&mut state.pivot_dialog.col_col, i, lbl);
                            }
                        });
                }
            });

            let vc = state.pivot_dialog.val_col.min(col_count - 1);
            ui.horizontal(|ui| {
                ui.label("Değer Sütunu:");
                egui::ComboBox::from_id_salt("pivot_val_col")
                    .selected_text(&col_labels[vc])
                    .width(260.0)
                    .show_ui(ui, |ui| {
                        for (i, lbl) in col_labels.iter().enumerate() {
                            ui.selectable_value(&mut state.pivot_dialog.val_col, i, lbl);
                        }
                    });
            });

            ui.horizontal(|ui| {
                ui.label("Hesaplama:    ");
                egui::ComboBox::from_id_salt("pivot_agg")
                    .selected_text(state.pivot_dialog.agg.label())
                    .width(180.0)
                    .show_ui(ui, |ui| {
                        for agg in [
                            PivotAgg::Sum,
                            PivotAgg::Count,
                            PivotAgg::Average,
                            PivotAgg::Min,
                            PivotAgg::Max,
                        ] {
                            ui.selectable_value(&mut state.pivot_dialog.agg, agg, agg.label());
                        }
                    });
            });

            ui.checkbox(&mut state.pivot_dialog.has_header, "1. satır başlık satırı");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                        state.pivot_dialog.open = false;
                    }
                    ui.add_space(4.0);
                    if fluent_primary_btn(ui, &pal, "Özet Tablo Oluştur").clicked() {
                        run_pivot = true;
                        state.pivot_dialog.open = false;
                    }
                });
            });
        });

    if !open {
        state.pivot_dialog.open = false;
    }
    if run_pivot {
        let t0 = std::time::Instant::now();
        let spec = PivotSpec {
            source_sheet: s_idx,
            row_col: state.pivot_dialog.row_col,
            col_col: if state.pivot_dialog.use_col_group {
                Some(state.pivot_dialog.col_col)
            } else {
                None
            },
            val_col: state.pivot_dialog.val_col,
            agg: state.pivot_dialog.agg,
            has_header: state.pivot_dialog.has_header,
        };
        match create_pivot_sheet(&mut state.wb, &spec) {
            Ok(new_idx) => {
                state.active_pivot = Some(crate::state::ActivePivotConfig {
                    spec,
                    target_sheet: new_idx,
                    filter_col: None,
                    filter_value: None,
                });
                state.pivot_panel_open = true;
                state.scroll_x = 0.0;
                state.scroll_y = 0.0;
                state.selection = Default::default();
                state.sync_formula_bar_from_selection();
                state.status_message = format!(
                    "Özet Tablo oluşturuldu: '{}' ({} ms)",
                    state.wb.sheets[new_idx].name,
                    t0.elapsed().as_millis()
                );
            }
            Err(e) => {
                state.status_message = format!("Özet Tablo hatası: {}", e);
            }
        }
    }
}

/// Canlı Grafik Ekleme penceresi (`Ekle → Grafik`).
fn draw_chart_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.chart_dialog.open {
        return;
    }
    let pal = state.palette();
    let s_idx = state.wb.active_sheet;
    let col_count = state.wb.sheets[s_idx].col_count().max(1);
    let mut col_labels = Vec::with_capacity(col_count);
    let mut buf = String::new();
    for c in 0..col_count {
        state.wb.sheets[s_idx].format_cell_into(
            0,
            c,
            &state.wb.string_pool,
            &state.wb.style_table,
            &mut buf,
        );
        col_labels.push(if buf.trim().is_empty() {
            format!("Sütun {}", col_index_to_letters(c))
        } else {
            format!("{} ({})", col_index_to_letters(c), buf.trim())
        });
    }

    let mut open = true;
    egui::Window::new("Canlı Grafik Ekle")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(390.0);
            ui.horizontal(|ui| {
                ui.label("Grafik Başlığı:");
                ui.add(egui::TextEdit::singleline(&mut state.chart_dialog.title).desired_width(250.0));
            });
            ui.horizontal(|ui| {
                ui.label("Grafik Türü:   ");
                ui.radio_value(&mut state.chart_dialog.kind, ChartKind::Bar, "Sütun");
                ui.radio_value(&mut state.chart_dialog.kind, ChartKind::Line, "Çizgi");
                ui.radio_value(&mut state.chart_dialog.kind, ChartKind::Pie, "Pasta");
            });
            let lc = state.chart_dialog.label_col.min(col_count - 1);
            ui.horizontal(|ui| {
                ui.label("Etiket Sütunu:");
                egui::ComboBox::from_id_salt("chart_lbl_col")
                    .selected_text(&col_labels[lc])
                    .width(250.0)
                    .show_ui(ui, |ui| {
                        for (i, lbl) in col_labels.iter().enumerate() {
                            ui.selectable_value(&mut state.chart_dialog.label_col, i, lbl);
                        }
                    });
            });
            let vc = state.chart_dialog.value_col.min(col_count - 1);
            ui.horizontal(|ui| {
                ui.label("Değer Sütunu:");
                egui::ComboBox::from_id_salt("chart_val_col")
                    .selected_text(&col_labels[vc])
                    .width(250.0)
                    .show_ui(ui, |ui| {
                        for (i, lbl) in col_labels.iter().enumerate() {
                            ui.selectable_value(&mut state.chart_dialog.value_col, i, lbl);
                        }
                    });
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                        state.chart_dialog.open = false;
                    }
                    ui.add_space(4.0);
                    if fluent_primary_btn(ui, &pal, "Grafiği Oluştur").clicked() {
                        let r_max = state.wb.sheets[s_idx].row_count.saturating_sub(1);
                        let spec = ChartSpec {
                            title: state.chart_dialog.title.trim().to_string(),
                            kind: state.chart_dialog.kind,
                            label_col: state.chart_dialog.label_col,
                            value_col: state.chart_dialog.value_col,
                            r0: 1.min(r_max),
                            r1: r_max,
                            linked_pivot: false,
                        };
                        state.wb.sheets[s_idx].charts.push(spec);
                        state.active_chart_idx = state.wb.sheets[s_idx].charts.len() - 1;
                        state.charts_window_open = true;
                        state.chart_dialog.open = false;
                        state.wb.dirty = true;
                        state.status_message = "Canlı grafik oluşturuldu (filtre değiştikçe otomatik güncellenir)".to_string();
                    }
                });
            });
        });

    if !open {
        state.chart_dialog.open = false;
    }
}

/// Hızlı Komut Paleti (`Ctrl+K`): tüm AnvilGrid komutlarına anında erişim.
fn draw_command_palette(ctx: &egui::Context, state: &mut AppState) {
    if !state.command_palette_open {
        return;
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.command_palette_open = false;
        return;
    }
    let pal = state.palette();
    let mut open = true;
    let fx_lbl = format!(
        "İşlev Ekle Kataloğu ({} TR/EN İşlev)",
        anvilgrid_formula::FUNCTION_CATALOG.len()
    );
    let commands: &[(&str, &str, u8)] = &[
        ("Dosya Aç (XLSX / CSV / XLSB / ODS)", "Ctrl+O", 0),
        ("Kaydet", "Ctrl+S", 1),
        ("Yeni Çalışma Kitabı", "Ctrl+N", 2),
        ("Yazdır / Baskı Önizleme", "Ctrl+P", 24),
        ("Otomatik Filtreyi Aç / Kapat", "Ctrl+Shift+L", 3),
        ("Filtrelenen Satırları Sil", "", 4),
        ("Özet Tablo (Pivot Table) Oluştur", "", 5),
        ("Canlı Grafik Ekle (Sütun / Çizgi / Pasta)", "", 6),
        ("Koşullu Biçimlendirme Kuralı Ekle", "", 7),
        ("Veri Doğrulama (Liste / Sayı Aralığı)", "", 8),
        ("Hücreleri Birleştir ve Ortala", "", 9),
        (fx_lbl.as_str(), "fx", 10),
        ("Formülleri Göster / Gizle", "", 11),
        ("Özel Çoklu Sırala (3 Düzey)", "", 12),
        ("PDF Olarak Dışa Aktar (.pdf)", "", 29),
        ("HTML Raporu Olarak Dışa Aktar", "", 13),
        ("Koyu / Açık Tema Değiştir", "", 14),
        ("Güncellemeleri Denetle (GitHub)", "", 15),
        ("Ad Yöneticisi / Ad Tanımla", "", 16),
        ("Özel Yapıştır (Değerler / Formüller / Devrik Dönüşüm)", "Ctrl+Alt+V", 17),
        ("Tablo Olarak Biçimlendir (Zebra Stilleri)", "", 18),
        ("Hızlı Doldurma (Flash Fill)", "Ctrl+E", 19),
        ("Hedef Ara (Durum Çözümlemesi)", "", 20),
        ("Köprü / Bağlantı Ekle", "", 21),
        ("Formül Hata Denetimi", "", 22),
        ("Ayarlar / Seçenekler (Tema, Formüller, Kaydet, Gelişmiş)", "Ctrl+,", 23),
    ];

    let mut chosen: Option<u8> = None;
    let sel_id = egui::Id::new("anvilgrid_cmd_palette_sel_idx");
    egui::Window::new("Hızlı Komut Paleti (Ctrl+K)")
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_TOP, [0.0, 90.0])
        .show(ctx, |ui| {
            ui.set_width(450.0);
            let resp = ui.add(
                egui::TextEdit::singleline(&mut state.command_palette_query)
                    .hint_text("Komut ara: yazdır, pivot, grafik, filtre, koşullu, tema...")
                    .desired_width(440.0),
            );
            resp.request_focus();
            ui.add_space(6.0);

            let q = state.command_palette_query.trim().to_lowercase();
            let filtered: Vec<_> = commands
                .iter()
                .filter(|(lbl, _, _)| q.is_empty() || lbl.to_lowercase().contains(&q))
                .copied()
                .collect();

            let mut sel_idx = ui.data(|d| d.get_temp::<usize>(sel_id)).unwrap_or(0);
            if resp.changed() {
                sel_idx = 0;
            }
            if !filtered.is_empty() {
                if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
                    sel_idx = (sel_idx + 1) % filtered.len();
                } else if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
                    sel_idx = (sel_idx + filtered.len() - 1) % filtered.len();
                }
                sel_idx = sel_idx.min(filtered.len() - 1);
            } else {
                sel_idx = 0;
            }
            ui.data_mut(|d| d.insert_temp(sel_id, sel_idx));

            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                if let Some(&(_, _, id)) = filtered.get(sel_idx) {
                    chosen = Some(id);
                }
            }

            egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                for (row_i, (lbl, shortcut, id)) in filtered.into_iter().enumerate() {
                    let is_sel = row_i == sel_idx;
                    ui.horizontal(|ui| {
                        let r = ui.selectable_label(is_sel, lbl);
                        if r.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if r.clicked() {
                            chosen = Some(id);
                        }
                        if !shortcut.is_empty() {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(shortcut).size(10.5).color(pal.text_muted));
                            });
                        }
                    });
                }
            });
        });

    if !open {
        state.command_palette_open = false;
    }
    if let Some(id) = chosen {
        state.command_palette_open = false;
        state.command_palette_query.clear();
        let s_idx = state.wb.active_sheet;
        match id {
            24 => state.open_print_dialog(),
            0 => state.request_open_file_dialog(),
            1 => {
                state.save_current_or_prompt(false);
            }
            2 => state.request_new_workbook(),
            3 => state.wb.toggle_autofilter(s_idx),
            4 => {
                if state.wb.active_sheet().filter.has_active_rules() {
                    state.confirm_delete_filtered_open = true;
                } else {
                    state.status_message = "Önce bir sütuna filtre uygulayın".to_string();
                }
            }
            5 => state.open_pivot_dialog(),
            6 => state.open_chart_dialog_preset(ChartKind::Bar),
            7 => state.cond_fmt_dialog.open = true,
            8 => state.validation_dialog.open = true,
            9 => state.toggle_merge_selection(),
            10 => state.fx_dialog_open = true,
            11 => state.show_formulas = !state.show_formulas,
            12 => {
                state.sort_dialog.col = state.selection.anchor.col;
                state.sort_dialog.open = true;
            }
            29 => state.export_pdf_report_dialog(false),
            13 => state.export_html_report_dialog(false),
            14 => state.toggle_theme(),
            15 => {
                state.update_status = "GitHub kontrol ediliyor...".to_string();
                state.update_modal_open = true;
                updater::check_for_updates_async(state.update_tx.clone(), ctx.clone());
            }
            16 => state.open_name_manager_for_selection(),
            17 => state.paste_special_open = true,
            18 => state.table_format_dialog.open = true,
            19 => state.run_flash_fill(),
            20 => state.open_goal_seek_dialog(),
            21 => state.open_hyperlink_dialog(),
            22 => state.open_error_audit(),
            23 => state.settings_open = true,
            _ => {}
        }
    }
}

/// Ad Yöneticisi / Ad Tanımla (`Formüller → Ad Yöneticisi` & Sağ Tık `Ad Tanımla...`).
fn draw_name_manager_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.name_manager_dialog.open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    egui::Window::new("Ad Yöneticisi — Tanımlı Adlar (Defined Names)")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(450.0);
            ui.label(
                RichText::new("Formüllerde kullanılacak aralık veya sabit adları tanımlayın (ör. KDV_ORANI = 0.20, SATISLAR = Sayfa1!$B$2:$B$100).")
                    .color(pal.text_muted),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Ad:       ");
                ui.add(
                    egui::TextEdit::singleline(&mut state.name_manager_dialog.new_name)
                        .hint_text("Örn: KDV_ORANI")
                        .desired_width(140.0),
                );
                ui.label("Başvuru:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.name_manager_dialog.new_ref)
                        .hint_text("Sayfa1!$B$2:$B$100 veya 0,20")
                        .desired_width(190.0),
                );
            });
            if !state.name_manager_dialog.error_msg.is_empty() {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(&state.name_manager_dialog.error_msg).color(pal.danger_red),
                );
            }
            ui.add_space(6.0);
            let can_add = !state.name_manager_dialog.new_name.trim().is_empty()
                && !state.name_manager_dialog.new_ref.trim().is_empty();
            let add_resp = ui.add_enabled_ui(can_add, |ui| {
                fluent_primary_btn(ui, &pal, "Adı Ekle / Güncelle")
            });
            if can_add && add_resp.inner.clicked() {
                let raw_nm = state.name_manager_dialog.new_name.clone();
                let raw_rf = state.name_manager_dialog.new_ref.clone();
                match crate::state::validate_and_normalize_defined_name(&raw_nm, &raw_rf) {
                    Ok((norm_name, norm_ref)) => {
                        state.wb.set_defined_name(norm_name.clone(), norm_ref);
                        anvilgrid_formula::FormulaEngine::invalidate_cache();
                        anvilgrid_formula::FormulaEngine::recalculate_all(&mut state.wb);
                        state.name_manager_dialog.new_name.clear();
                        state.name_manager_dialog.error_msg.clear();
                        state.sync_formula_bar_from_selection();
                        state.status_message = format!("Tanımlı ad kaydedildi: {}", norm_name);
                    }
                    Err(e) => {
                        state.name_manager_dialog.error_msg = e;
                    }
                }
            }
            ui.separator();
            if state.wb.defined_names.is_empty() {
                ui.label(RichText::new("Henüz tanımlı ad yok.").color(pal.text_muted));
            } else {
                let names: Vec<(String, String)> = state
                    .wb
                    .defined_names
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                let mut to_remove: Option<String> = None;
                egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                    for (k, v) in names {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&k).font(bold_font(12.0)).color(pal.excel_green_bright));
                            ui.label(format!("= {}", v));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("Sil").clicked() {
                                    to_remove = Some(k.clone());
                                }
                            });
                        });
                    }
                });
                if let Some(rm) = to_remove {
                    state.wb.remove_defined_name(&rm);
                    anvilgrid_formula::FormulaEngine::invalidate_cache();
                    anvilgrid_formula::FormulaEngine::recalculate_all(&mut state.wb);
                    state.sync_formula_bar_from_selection();
                }
            }
        });
    if !open {
        state.name_manager_dialog.open = false;
    }
}

/// Satır Yüksekliği ayarlama penceresi (Satır Başlığı Sağ Tık → `Satır Yüksekliği...`).
fn draw_row_height_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.row_height_dialog.open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    egui::Window::new("Satır Yüksekliği")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(290.0);
            ui.horizontal(|ui| {
                ui.label("Satır yüksekliği (px, 14–320):");
                ui.add(
                    egui::TextEdit::singleline(&mut state.row_height_dialog.height_str)
                        .desired_width(70.0),
                );
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if fluent_primary_btn(ui, &pal, "Uygula").clicked() {
                    if let Ok(h) = state.row_height_dialog.height_str.trim().replace(',', ".").parse::<f32>() {
                        if !h.is_finite() {
                            return;
                        }
                        let vis_rows = state.selected_visual_rows();
                        let s_idx = state.wb.active_sheet;
                        let mut changes = Vec::new();
                        for vr in vis_rows {
                            let pr = state.wb.sheets[s_idx].visual_to_physical_row(vr);
                            let old_h = state.wb.sheets[s_idx].row_height(pr);
                            state.wb.sheets[s_idx].set_row_height(pr, h);
                            let new_h = state.wb.sheets[s_idx].row_height(pr);
                            if (old_h - new_h).abs() > 0.1 {
                                changes.push((pr, old_h, new_h));
                            }
                        }
                        if !changes.is_empty() {
                            state.wb.undo_stack.push(anvilgrid_core::UndoAction::SetRowHeights {
                                sheet_idx: s_idx,
                                changes,
                            });
                            state.wb.dirty = true;
                        }
                        state.row_height_dialog.open = false;
                        state.status_message = format!("Satır yüksekliği {:.0} px yapıldı", h.clamp(14.0, 320.0));
                    }
                }
                if fluent_secondary_btn(ui, &pal, "Varsayılan (22 px)").clicked() {
                    let vis_rows = state.selected_visual_rows();
                    let s_idx = state.wb.active_sheet;
                    let mut changes = Vec::new();
                    for vr in vis_rows {
                        let pr = state.wb.sheets[s_idx].visual_to_physical_row(vr);
                        let old_h = state.wb.sheets[s_idx].row_height(pr);
                        state.wb.sheets[s_idx].set_row_height(pr, anvilgrid_core::DEFAULT_ROW_HEIGHT);
                        let new_h = state.wb.sheets[s_idx].row_height(pr);
                        if (old_h - new_h).abs() > 0.1 {
                            changes.push((pr, old_h, new_h));
                        }
                    }
                    if !changes.is_empty() {
                        state.wb.undo_stack.push(anvilgrid_core::UndoAction::SetRowHeights {
                            sheet_idx: s_idx,
                            changes,
                        });
                        state.wb.dirty = true;
                    }
                    state.row_height_dialog.open = false;
                }
                if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                    state.row_height_dialog.open = false;
                }
            });
        });
    if !open {
        state.row_height_dialog.open = false;
    }
}

/// Özel Yapıştır (`Özel Yapıştır...` / `Ctrl+Alt+V`).
fn draw_paste_special_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.paste_special_open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    egui::Window::new("Özel Yapıştır")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(365.0);
            ui.label(RichText::new("Yapıştırma Seçeneği:").font(bold_font(12.0)));
            ui.add_space(4.0);
            ui.radio_value(&mut state.paste_special_mode, PasteSpecialMode::All, "Tümü (Değer + Formül + Biçim + Birleştirme)");
            ui.radio_value(&mut state.paste_special_mode, PasteSpecialMode::ValuesOnly, "Yalnızca Değerler");
            ui.radio_value(&mut state.paste_special_mode, PasteSpecialMode::FormulasOnly, "Yalnızca Formüller");
            ui.radio_value(&mut state.paste_special_mode, PasteSpecialMode::FormatsOnly, "Yalnızca Biçimlendirmeler");
            ui.radio_value(
                &mut state.paste_special_mode,
                PasteSpecialMode::AllWithSourceSizes,
                "Kaynak Ölçüleriyle Yapıştır",
            );
            if state.paste_special_mode == PasteSpecialMode::AllWithSourceSizes {
                ui.label(
                    RichText::new("  Not: Hedefteki satır/sütun ölçüleri değişir.")
                        .font(crate::theme::regular_font(10.5))
                        .color(pal.text_muted),
                );
            }
            ui.radio_value(
                &mut state.paste_special_mode,
                PasteSpecialMode::ColumnWidths,
                "Yalnızca Sütun Genişlikleri",
            );
            ui.add_space(4.0);
            ui.checkbox(&mut state.paste_special_transpose, "İşlemi Tersine Çevir (Devrik Dönüşüm: Satır ↔ Sütun)");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                        state.paste_special_open = false;
                    }
                    ui.add_space(4.0);
                    if fluent_primary_btn(ui, &pal, "Yapıştır").clicked() {
                        let m = state.paste_special_mode;
                        let tr = state.paste_special_transpose;
                        state.paste_special(m, tr);
                        state.paste_special_open = false;
                    }
                });
            });
        });
    if !open {
        state.paste_special_open = false;
    }
}

/// Tablo Olarak Biçimlendir (`Giriş → Stiller → Tablo Olarak Biçimlendir`).
fn draw_table_format_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.table_format_dialog.open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    egui::Window::new("Tablo Olarak Biçimlendir")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(350.0);
            let (r0, r1, c0, c1) = state.selection.normalized();
            ui.label(
                RichText::new(format!(
                    "Seçili Aralık: {}{}:{}{}",
                    col_index_to_letters(c0),
                    r0 + 1,
                    col_index_to_letters(c1),
                    r1 + 1
                ))
                .font(bold_font(12.0)),
            );
            ui.add_space(6.0);
            for preset in [
                TablePreset::OfficeBlue,
                TablePreset::ExcelGreen,
                TablePreset::WarmOrange,
                TablePreset::SlateGray,
                TablePreset::MidnightDark,
            ] {
                ui.radio_value(&mut state.table_format_dialog.preset, preset, preset.label());
            }
            ui.add_space(4.0);
            ui.checkbox(
                &mut state.table_format_dialog.enable_filter,
                "Başlık satırında Otomatik Filtreyi etkinleştir",
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                        state.table_format_dialog.open = false;
                    }
                    ui.add_space(4.0);
                    if fluent_primary_btn(ui, &pal, "Tablo Uygula").clicked() {
                        let s_idx = state.wb.active_sheet;
                        let pr0 = state.wb.sheets[s_idx].visual_to_physical_row(r0);
                        let pr1 = state.wb.sheets[s_idx].visual_to_physical_row(r1);
                        let rows = format_as_table(
                            &mut state.wb,
                            s_idx,
                            pr0.min(pr1),
                            pr0.max(pr1),
                            c0.min(c1),
                            c0.max(c1),
                            state.table_format_dialog.preset,
                            state.table_format_dialog.enable_filter,
                        );
                        state.table_format_dialog.open = false;
                        state.status_message = format!("{} satırlık alan tablo olarak biçimlendirildi", rows);
                    }
                });
            });
        });
    if !open {
        state.table_format_dialog.open = false;
    }
}

/// Köprü / Bağlantı Ekleme penceresi (`Ekle → Bağlantı` & Sağ Tık `Bağlantı`).
fn draw_hyperlink_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.hyperlink_dialog.open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    let cref = format!(
        "{}{}",
        col_index_to_letters(state.hyperlink_dialog.col),
        state.hyperlink_dialog.phys_row + 1
    );
    egui::Window::new(format!("Bağlantı / Köprü Ekle — {}", cref))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(400.0);
            ui.label(
                RichText::new("Web adresi (https://...) veya sayfa içi bağlantı (#Sayfa2!A1) girin.")
                    .color(pal.text_muted),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Görünen Metin:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.hyperlink_dialog.display_text)
                        .desired_width(260.0),
                );
            });
            ui.horizontal(|ui| {
                ui.label("Adres (URL):  ");
                ui.add(
                    egui::TextEdit::singleline(&mut state.hyperlink_dialog.url)
                        .hint_text("https://github.com/mertdmrc8/AnvilGrid veya #Sayfa2!A1")
                        .desired_width(260.0),
                );
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if fluent_primary_btn(ui, &pal, "Bağlantıyı Kaydet").clicked() {
                    let s_idx = state.wb.active_sheet;
                    let pr = state.hyperlink_dialog.phys_row;
                    let col = state.hyperlink_dialog.col;
                    let url = state.hyperlink_dialog.url.trim().to_string();
                    if !url.is_empty() {
                        state.wb.sheets[s_idx]
                            .hyperlinks
                            .insert((pr as u32, col as u32), url.clone());
                        let disp = if state.hyperlink_dialog.display_text.trim().is_empty() {
                            url.clone()
                        } else {
                            state.hyperlink_dialog.display_text.trim().to_string()
                        };
                        state.wb.sheets[s_idx].set_cell_raw(
                            pr,
                            col,
                            CellValue::Text(disp),
                            &mut state.wb.string_pool,
                        );
                        state.wb.apply_style_to_range(s_idx, pr, pr, col, col, |st| {
                            st.font_color = Some(ColorRgb::new(56, 139, 253));
                            st.underline = true;
                        });
                        state.wb.dirty = true;
                        state.sync_formula_bar_from_selection();
                        state.status_message = format!("Köprü eklendi: {} (Ctrl+Tık ile aç)", url);
                    }
                    state.hyperlink_dialog.open = false;
                }
                let s_idx = state.wb.active_sheet;
                let key = (
                    state.hyperlink_dialog.phys_row as u32,
                    state.hyperlink_dialog.col as u32,
                );
                if state.wb.sheets[s_idx].hyperlinks.contains_key(&key)
                    && fluent_danger_btn(ui, &pal, "Bağlantıyı Kaldır").clicked()
                {
                    state.wb.sheets[s_idx].hyperlinks.remove(&key);
                    state.wb.dirty = true;
                    state.hyperlink_dialog.open = false;
                    state.status_message = "Bağlantı kaldırıldı".to_string();
                }
            });
        });
    if !open {
        state.hyperlink_dialog.open = false;
    }
}

/// Durum Çözümlemesi → Hedef Ara (Goal Seek) penceresi.
fn draw_goal_seek_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.goal_seek_dialog.open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    egui::Window::new("Durum Çözümlemesi — Hedef Ara (Goal Seek)")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(370.0);
            ui.horizontal(|ui| {
                ui.label("Hedef Hücre (Formül):   ");
                ui.add(
                    egui::TextEdit::singleline(&mut state.goal_seek_dialog.target_ref)
                        .desired_width(120.0),
                );
            });
            ui.horizontal(|ui| {
                ui.label("Ulaşılacak Değer:        ");
                ui.add(
                    egui::TextEdit::singleline(&mut state.goal_seek_dialog.goal_str)
                        .desired_width(120.0),
                );
            });
            ui.horizontal(|ui| {
                ui.label("Değiştirilecek Hücre:    ");
                ui.add(
                    egui::TextEdit::singleline(&mut state.goal_seek_dialog.change_ref)
                        .hint_text("ör. B2")
                        .desired_width(120.0),
                );
            });
            if !state.goal_seek_dialog.result_msg.is_empty() {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(&state.goal_seek_dialog.result_msg)
                        .color(pal.excel_green_bright),
                );
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if fluent_primary_btn(ui, &pal, "Hedefi Bul").clicked() {
                    let t_ref = parse_a1_ref(&state.goal_seek_dialog.target_ref);
                    let c_ref = parse_a1_ref(&state.goal_seek_dialog.change_ref);
                    let goal_v = crate::state::parse_text_stored_number(&state.goal_seek_dialog.goal_str)
                        .or_else(|| {
                            state
                                .goal_seek_dialog
                                .goal_str
                                .trim()
                                .replace(',', ".")
                                .parse::<f64>()
                                .ok()
                        })
                        .filter(|v| v.is_finite());
                    match (t_ref, c_ref, goal_v) {
                        (Some((tr, tc)), Some((cr, cc)), Some(gv)) => {
                            let s_idx = state.wb.active_sheet;
                            if state.wb.is_cell_locked(s_idx, cr, cc) {
                                state.goal_seek_dialog.pending_apply = None;
                                state.goal_seek_dialog.result_msg =
                                    "Değiştirilecek hücre korumalı! Önce Gözden Geçir → Korumayı Kaldır kullanın."
                                        .to_string();
                            } else {
                            let orig_val = state.wb.sheets[s_idx].get_cell(cr, cc, &state.wb.string_pool);
                            let mut orig_disp = String::new();
                            state.wb.sheets[s_idx].format_cell_into(
                                cr,
                                cc,
                                &state.wb.string_pool,
                                &state.wb.style_table,
                                &mut orig_disp,
                            );
                            if orig_disp.trim().is_empty() {
                                orig_disp = "0".to_string();
                            }
                            match anvilgrid_formula::goal_seek(&mut state.wb, s_idx, tr, tc, gv, cr, cc) {
                                Ok((sol, iters)) => {
                                    // G07: Önce eski değeri geri koyup kullanıcıya "Önceki değer → Önerilen değer" önizlemesi göster;
                                    // "Uygula" tıklandığında tek adanmış Undo kaydıyla uygula!
                                    state.wb.sheets[s_idx].set_cell_raw(
                                        cr,
                                        cc,
                                        orig_val.clone(),
                                        &mut state.wb.string_pool,
                                    );
                                    anvilgrid_formula::FormulaEngine::recalculate_all(&mut state.wb);
                                    let mut sol_str = String::new();
                                    anvilgrid_core::format_general_float(
                                        anvilgrid_core::round_decimal_f64(sol, 4, 0),
                                        &mut sol_str,
                                    );
                                    let msg = format!(
                                        "{}: {} → {} ({} adımda) — Onaylamak için \"Uygula\"ya basın",
                                        state.goal_seek_dialog.change_ref.to_uppercase(),
                                        orig_disp.trim(),
                                        sol_str,
                                        iters
                                    );
                                    state.goal_seek_dialog.pending_apply =
                                        Some((s_idx, cr, cc, orig_val, sol, iters));
                                    state.goal_seek_dialog.result_msg = msg;
                                }
                                Err(e) => {
                                    state.goal_seek_dialog.pending_apply = None;
                                    state.goal_seek_dialog.result_msg = e;
                                }
                            }
                            }
                        }
                        _ => {
                            state.goal_seek_dialog.pending_apply = None;
                            state.goal_seek_dialog.result_msg =
                                "Lütfen geçerli hücre adresleri (ör. C5, B2) ve sayısal hedef girin."
                                    .to_string();
                        }
                    }
                }
                if let Some((ps, pcr, pcc, orig_v, sol, iters)) =
                    state.goal_seek_dialog.pending_apply.clone()
                {
                    if fluent_primary_btn(ui, &pal, "Uygula").clicked() {
                        if state.apply_goal_seek_solution_with_undo(ps, pcr, pcc, orig_v, sol) {
                            let mut sol_str = String::new();
                            anvilgrid_core::format_general_float(
                                anvilgrid_core::round_decimal_f64(sol, 4, 0),
                                &mut sol_str,
                            );
                            let msg = format!(
                                "Hedef Ara uygulandı: {}{} = {} ({} adımda, Ctrl+Z ile geri alınabilir)",
                                col_index_to_letters(pcc),
                                pcr + 1,
                                sol_str,
                                iters
                            );
                            state.goal_seek_dialog.pending_apply = None;
                            state.goal_seek_dialog.result_msg = msg.clone();
                            state.status_message = msg;
                        } else {
                            state.goal_seek_dialog.pending_apply = None;
                            state.goal_seek_dialog.result_msg = state.status_message.clone();
                        }
                    }
                }
                if fluent_secondary_btn(ui, &pal, "Kapat").clicked() {
                    state.goal_seek_dialog.pending_apply = None;
                    state.goal_seek_dialog.open = false;
                }
            });
        });
    if !open {
        state.goal_seek_dialog.open = false;
    }
}

/// Formül Hata Denetimi penceresi (`Formüller → Hata Denetimi`).
fn draw_error_audit_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.error_audit_dialog.open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    let mut close_btn = false;
    let mut jump_to: Option<(usize, usize, usize)> = None;
    let mut wrap_one: Option<(usize, usize, usize)> = None;
    let mut wrap_all = false;
    let mut rescan = false;
    let mut toggle_expand: Option<usize> = None;

    let total_affected: usize = state
        .error_audit_dialog
        .root_groups
        .iter()
        .map(|g| 1 + g.affected_cells.len())
        .sum();
    let root_count = state.error_audit_dialog.root_groups.len();
    let warn_count = state.error_audit_dialog.omitted_sum_warnings.len();
    let ok_green_fg = if pal.dark {
        pal.excel_green_bright
    } else {
        pal.solid_accent_bg()
    };

    egui::Window::new("Formül Hata Denetimi")
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_width(560.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_min_width(520.0);

            // Taranan hata türlerini açıkça göster
            egui::Frame::new()
                .fill(pal.grid_bg)
                .stroke(egui::Stroke::new(1.0_f32, pal.ribbon_border))
                .corner_radius(egui::CornerRadius::same(5))
                .inner_margin(egui::Margin::symmetric(8, 5))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!(
                                "Taranan hata türleri: {}",
                                anvilgrid_formula::AUDITED_ERROR_TYPES.join(", ")
                            ))
                            .font(crate::theme::regular_font(10.5))
                            .color(pal.text_muted),
                        )
                        .wrap(),
                    );
                });
            ui.add_space(6.0);

            if root_count == 0 && warn_count == 0 {
                ui.label(
                    RichText::new(
                        "Harika! Çalışma kitabında hiçbir formül hatası veya toplam dışı bitişik sayısal satır bulunmadı.",
                    )
                    .font(bold_font(12.0))
                    .color(ok_green_fg),
                );
            } else {
                egui::ScrollArea::vertical()
                    .id_salt("error_audit_grouped_scroll")
                    .max_height(340.0)
                    .show(ui, |ui| {
                        if root_count > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "{} kök neden ({} toplam hatalı hücre) — kök hücreye atlayın veya tek tıkla EĞERHATA(..., 0) ile sarın:",
                                    root_count, total_affected
                                ))
                                .font(bold_font(11.5))
                                .color(pal.danger_red),
                            );
                            ui.add_space(4.0);

                            for (g_idx, grp) in state.error_audit_dialog.root_groups.iter().enumerate() {
                                let expanded = state
                                    .error_audit_dialog
                                    .expanded_groups
                                    .get(g_idx)
                                    .copied()
                                    .unwrap_or(true);
                                let root_ref = format!(
                                    "{}!{}{}",
                                    grp.root_sheet_name,
                                    col_index_to_letters(grp.root_col),
                                    grp.root_row + 1
                                );
                                let header_txt = format!(
                                    "{} • {} ({})",
                                    root_ref, grp.error_code, grp.error_desc_tr
                                );
                                let root_formula_opt = state
                                    .wb
                                    .sheets
                                    .get(grp.root_sheet_idx)
                                    .and_then(|sh| {
                                        sh.formulas.get(&(grp.root_row as u32, grp.root_col as u32))
                                    })
                                    .cloned();
                                let can_wrap_root = grp.error_code != "#CYCLE!"
                                    && grp.error_code != "#SPILL!"
                                    && root_formula_opt
                                        .as_ref()
                                        .is_some_and(|f| !crate::state::is_already_iferror_wrapped(f));

                                egui::Frame::new()
                                    .fill(pal.grid_bg)
                                    .stroke(egui::Stroke::new(1.0_f32, pal.ribbon_border))
                                    .corner_radius(egui::CornerRadius::same(5))
                                    .inner_margin(egui::Margin::symmetric(8, 5))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            if !grp.affected_cells.is_empty() {
                                                let arrow = if expanded { "▾" } else { "▸" };
                                                let tb = ui.add(
                                                    egui::Button::new(
                                                        RichText::new(arrow)
                                                            .font(bold_font(11.5))
                                                            .color(pal.text_muted),
                                                    )
                                                    .frame(false),
                                                );
                                                if tb.hovered() {
                                                    ui.ctx().set_cursor_icon(
                                                        egui::CursorIcon::PointingHand,
                                                    );
                                                }
                                                if tb.clicked() {
                                                    toggle_expand = Some(g_idx);
                                                }
                                            }
                                            let rb = ui.add(
                                                egui::Button::new(
                                                    RichText::new(&header_txt)
                                                        .font(bold_font(11.5))
                                                        .color(pal.danger_red),
                                                )
                                                .frame(false),
                                            );
                                            if rb.hovered() {
                                                ui.ctx().set_cursor_icon(
                                                    egui::CursorIcon::PointingHand,
                                                );
                                            }
                                            if rb.on_hover_text("Kök neden hücresine atla").clicked() {
                                                jump_to = Some((
                                                    grp.root_sheet_idx,
                                                    grp.root_row,
                                                    grp.root_col,
                                                ));
                                            }
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if can_wrap_root {
                                                        let wb_wrap = ui
                                                            .add(
                                                                egui::Button::new(
                                                                    RichText::new("EĞERHATA(..., 0)")
                                                                        .font(bold_font(10.0))
                                                                        .color(Color32::WHITE),
                                                                )
                                                                .fill(pal.solid_accent_bg())
                                                                .corner_radius(egui::CornerRadius::same(4))
                                                                .min_size(egui::vec2(0.0, 20.0)),
                                                            )
                                                            .on_hover_text(
                                                                "Bu formülü tek tıkla =EĞERHATA(<formül>; 0) ile sar (Ctrl+Z ile geri alınabilir)",
                                                            );
                                                        if wb_wrap.hovered() {
                                                            ui.ctx().set_cursor_icon(
                                                                egui::CursorIcon::PointingHand,
                                                            );
                                                        }
                                                        if wb_wrap.clicked() {
                                                            wrap_one = Some((
                                                                grp.root_sheet_idx,
                                                                grp.root_row,
                                                                grp.root_col,
                                                            ));
                                                        }
                                                    }
                                                    if !grp.affected_cells.is_empty() {
                                                        ui.label(
                                                            RichText::new(format!(
                                                                "+{} etkilenen",
                                                                grp.affected_cells.len()
                                                            ))
                                                            .font(crate::theme::regular_font(10.5))
                                                            .color(pal.text_muted),
                                                        );
                                                    }
                                                },
                                            );
                                        });

                                        if expanded && !grp.affected_cells.is_empty() {
                                            ui.add_space(3.0);
                                            for (s_i, s_name, r, c, ec) in &grp.affected_cells {
                                                let dep_can_wrap = ec != "#CYCLE!"
                                                    && ec != "#SPILL!"
                                                    && state
                                                        .wb
                                                        .sheets
                                                        .get(*s_i)
                                                        .and_then(|sh| sh.formulas.get(&(*r as u32, *c as u32)))
                                                        .is_some_and(|f| !crate::state::is_already_iferror_wrapped(f));
                                                ui.horizontal(|ui| {
                                                    ui.add_space(18.0);
                                                    let dep_lbl = format!(
                                                        "↳ {}!{}{}  →  {}",
                                                        s_name,
                                                        col_index_to_letters(*c),
                                                        r + 1,
                                                        ec
                                                    );
                                                    let db = ui.selectable_label(false, dep_lbl);
                                                    if db.hovered() {
                                                        ui.ctx().set_cursor_icon(
                                                            egui::CursorIcon::PointingHand,
                                                        );
                                                    }
                                                    if db.clicked() {
                                                        jump_to = Some((*s_i, *r, *c));
                                                    }
                                                    if dep_can_wrap {
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(egui::Align::Center),
                                                            |ui| {
                                                                let sb = ui
                                                                    .small_button("EĞERHATA(..., 0)")
                                                                    .on_hover_text("Bağımlı formülü EĞERHATA(..., 0) ile sar");
                                                                if sb.hovered() {
                                                                    ui.ctx().set_cursor_icon(
                                                                        egui::CursorIcon::PointingHand,
                                                                    );
                                                                }
                                                                if sb.clicked() {
                                                                    wrap_one = Some((*s_i, *r, *c));
                                                                }
                                                            },
                                                        );
                                                    }
                                                });
                                            }
                                        }
                                    });
                                ui.add_space(4.0);
                            }
                        }

                        if warn_count > 0 {
                            if root_count > 0 {
                                ui.add_space(6.0);
                                ui.separator();
                                ui.add_space(6.0);
                            }
                            let amber_border = Color32::from_rgb(217, 119, 6);
                            let amber_bg = if pal.dark {
                                Color32::from_rgb(56, 38, 12)
                            } else {
                                Color32::from_rgb(255, 248, 225)
                            };
                            let amber_title = if pal.dark {
                                Color32::from_rgb(253, 211, 77)
                            } else {
                                Color32::from_rgb(146, 64, 14)
                            };
                            egui::Frame::new()
                                .fill(amber_bg)
                                .stroke(egui::Stroke::new(1.0_f32, amber_border))
                                .corner_radius(egui::CornerRadius::same(6))
                                .inner_margin(egui::Margin::same(8))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        RichText::new(format!(
                                            "Toplam dışında kalan bitişik sayısal satırlar ({})",
                                            warn_count
                                        ))
                                        .font(bold_font(11.5))
                                        .color(amber_title),
                                    );
                                    ui.add_space(4.0);
                                    for w in &state.error_audit_dialog.omitted_sum_warnings {
                                        let f_ref = format!(
                                            "{}!{}{}",
                                            w.formula_sheet_name,
                                            col_index_to_letters(w.formula_col),
                                            w.formula_row + 1
                                        );
                                        let row_txt = format!(
                                            "{}  →  SUM({}) dışında ({}): {} = {}",
                                            f_ref,
                                            w.summed_range_label,
                                            w.direction,
                                            w.omitted_cell_label,
                                            w.omitted_value_preview
                                        );
                                        ui.horizontal_wrapped(|ui| {
                                            let wb_btn = ui.add(
                                                egui::Button::new(
                                                    RichText::new(&row_txt)
                                                        .font(crate::theme::regular_font(11.0))
                                                        .color(pal.text_primary),
                                                )
                                                .frame(false),
                                            );
                                            if wb_btn.hovered() {
                                                ui.ctx().set_cursor_icon(
                                                    egui::CursorIcon::PointingHand,
                                                );
                                            }
                                            if wb_btn
                                                .on_hover_text("Formül hücresine git")
                                                .clicked()
                                            {
                                                jump_to = Some((
                                                    w.formula_sheet_idx,
                                                    w.formula_row,
                                                    w.formula_col,
                                                ));
                                            }
                                            let cell_btn = ui.small_button("Bitişik hücreye git");
                                            if cell_btn.hovered() {
                                                ui.ctx().set_cursor_icon(
                                                    egui::CursorIcon::PointingHand,
                                                );
                                            }
                                            if cell_btn.clicked() {
                                                jump_to = Some((
                                                    w.target_sheet_idx,
                                                    w.omitted_row,
                                                    w.omitted_col,
                                                ));
                                            }
                                        });
                                    }
                                });
                        }
                    });
            }

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let has_wrappable_root = state.error_audit_dialog.root_groups.iter().any(|g| {
                    g.error_code != "#CYCLE!"
                        && g.error_code != "#SPILL!"
                        && state
                            .wb
                            .sheets
                            .get(g.root_sheet_idx)
                            .and_then(|sh| sh.formulas.get(&(g.root_row as u32, g.root_col as u32)))
                            .is_some_and(|f| !crate::state::is_already_iferror_wrapped(f))
                });
                if has_wrappable_root
                    && fluent_primary_btn(ui, &pal, "Tüm Kök Hataları EĞERHATA(..., 0) ile Sar")
                        .clicked()
                {
                    wrap_all = true;
                }
                if fluent_secondary_btn(ui, &pal, "Yeniden Tara").clicked() {
                    rescan = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "Kapat").clicked() {
                        close_btn = true;
                    }
                });
            });
        });

    if let Some(g_idx) = toggle_expand {
        if let Some(flag) = state.error_audit_dialog.expanded_groups.get_mut(g_idx) {
            *flag = !*flag;
        }
    }
    if let Some((s_idx, r, c)) = wrap_one {
        if let Err(e) = state.wrap_cell_formula_with_iferror(s_idx, r, c, "0") {
            state.status_message = e;
        }
    } else if wrap_all {
        if let Err(e) = state.wrap_all_audit_root_errors_with_iferror("0") {
            state.status_message = e;
        }
    } else if rescan {
        state.open_error_audit();
    }
    if let Some((s_idx, r, c)) = jump_to {
        if s_idx < state.wb.sheets.len() {
            state.wb.active_sheet = s_idx;
            let vr = state.physical_to_visual_row(s_idx, r);
            state.selection.set_single(vr, c);
            // G21: Hem yatay (sütun N gibi) hem dikey kaydırma yaparak hatalı hücreyi görünür kıl!
            state.ensure_cell_visible(vr, c);
            state.sync_formula_bar_from_selection();
            state.error_audit_dialog.open = false;
        }
    } else if !open || close_btn {
        state.error_audit_dialog.open = false;
    }
}

/// MS Excel "Sil" diyaloğu (`Hücreleri sola sürükle`, `Hücreleri yukarı sürükle`, `Tüm satır`, `Tüm sütun`).
fn draw_delete_cells_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.delete_cells_dialog.open {
        return;
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.delete_cells_dialog.open = false;
        return;
    }
    let enter_pressed = ctx.input(|i| i.key_pressed(egui::Key::Enter));
    let pal = state.palette();

    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new("delete_cells_backdrop"))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.allocate_exact_size(screen.size(), egui::Sense::click());
            ui.painter()
                .rect_filled(screen, 0.0, Color32::from_black_alpha(90));
        });

    let mut open = true;
    let mut confirm = enter_pressed;
    egui::Window::new("Sil")
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(280.0);
            ui.add_space(4.0);
            ui.label(RichText::new("Sil").font(bold_font(12.5)).color(pal.text_muted));
            ui.add_space(4.0);
            ui.radio_value(
                &mut state.delete_cells_dialog.mode,
                DeleteCellsMode::ShiftLeft,
                "Hücreleri sola sürükle",
            );
            ui.radio_value(
                &mut state.delete_cells_dialog.mode,
                DeleteCellsMode::ShiftUp,
                "Hücreleri yukarı sürükle",
            );
            ui.radio_value(
                &mut state.delete_cells_dialog.mode,
                DeleteCellsMode::EntireRow,
                "Tüm satır",
            );
            ui.radio_value(
                &mut state.delete_cells_dialog.mode,
                DeleteCellsMode::EntireColumn,
                "Tüm sütun",
            );
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                        state.delete_cells_dialog.open = false;
                    }
                    ui.add_space(6.0);
                    if fluent_primary_btn(ui, &pal, "Tamam").clicked() {
                        confirm = true;
                    }
                });
            });
        });

    if confirm {
        let mode = state.delete_cells_dialog.mode;
        state.delete_cells_dialog.open = false;
        state.execute_delete_cells_mode(mode);
    } else if !open {
        state.delete_cells_dialog.open = false;
    }
}

/// MS Excel "Ekle" diyaloğu (`Hücreleri sağa sürükle`, `Hücreleri aşağı sürükle`, `Tüm satır`, `Tüm sütun`).
fn draw_insert_cells_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.insert_cells_dialog.open {
        return;
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.insert_cells_dialog.open = false;
        return;
    }
    let enter_pressed = ctx.input(|i| i.key_pressed(egui::Key::Enter));
    let pal = state.palette();

    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new("insert_cells_backdrop"))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.allocate_exact_size(screen.size(), egui::Sense::click());
            ui.painter()
                .rect_filled(screen, 0.0, Color32::from_black_alpha(90));
        });

    let mut open = true;
    let mut confirm = enter_pressed;
    egui::Window::new("Ekle")
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(280.0);
            ui.add_space(4.0);
            ui.label(RichText::new("Ekle").font(bold_font(12.5)).color(pal.text_muted));
            ui.add_space(4.0);
            ui.radio_value(
                &mut state.insert_cells_dialog.mode,
                InsertCellsMode::ShiftRight,
                "Hücreleri sağa sürükle",
            );
            ui.radio_value(
                &mut state.insert_cells_dialog.mode,
                InsertCellsMode::ShiftDown,
                "Hücreleri aşağı sürükle",
            );
            ui.radio_value(
                &mut state.insert_cells_dialog.mode,
                InsertCellsMode::EntireRow,
                "Tüm satır",
            );
            ui.radio_value(
                &mut state.insert_cells_dialog.mode,
                InsertCellsMode::EntireColumn,
                "Tüm sütun",
            );
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                        state.insert_cells_dialog.open = false;
                    }
                    ui.add_space(6.0);
                    if fluent_primary_btn(ui, &pal, "Tamam").clicked() {
                        confirm = true;
                    }
                });
            });
        });

    if confirm {
        let mode = state.insert_cells_dialog.mode;
        state.insert_cells_dialog.open = false;
        state.execute_insert_cells_mode(mode);
    } else if !open {
        state.insert_cells_dialog.open = false;
    }
}

/// MS Excel birleşik "Hücreleri Biçimlendir..." (`Ctrl+1`) penceresi:
/// 5 sekme (`Sayı`, `Hizalama`, `Yazı Tipi`, `Kenarlık`, `Dolgu`) + canlı önizleme + `Ctrl+Z` geri alma.
fn draw_format_cells_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.format_cells_dialog.open {
        return;
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.format_cells_dialog.open = false;
        return;
    }
    let pal = state.palette();
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new("format_cells_backdrop"))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.allocate_exact_size(screen.size(), egui::Sense::click());
            ui.painter()
                .rect_filled(screen, 0.0, Color32::from_black_alpha(95));
        });

    let mut open = true;
    let mut apply_now = false;
    let available_fonts = state.fonts.family_names.clone();

    egui::Window::new("Hücreleri Biçimlendir (Ctrl+1)")
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(530.0);

            // Modern Fluent Segmentli Sekme Şeridi (Sayı | Hizalama | Yazı Tipi | Kenarlık | Dolgu | Koruma)
            egui::Frame::new()
                .fill(pal.input_bg)
                .stroke(egui::Stroke::new(1.0_f32, pal.ribbon_border))
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::same(3))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(4.0, 0.0);
                        for (tab, label) in [
                            (FormatCellsTab::Number, "Sayı"),
                            (FormatCellsTab::Alignment, "Hizalama"),
                            (FormatCellsTab::Font, "Yazı Tipi"),
                            (FormatCellsTab::Border, "Kenarlık"),
                            (FormatCellsTab::Fill, "Dolgu"),
                            (FormatCellsTab::Protection, "Koruma"),
                        ] {
                            let active = state.format_cells_dialog.tab == tab;
                            if fluent_segmented_tab(ui, &pal, label, active).clicked() {
                                state.format_cells_dialog.tab = tab;
                            }
                        }
                    });
                });
            ui.add_space(8.0);

            let preview_val_snapshot = state.format_cells_dialog.preview_value.clone();
            let fc_body_max_h = (ctx.screen_rect().height() - 250.0).clamp(180.0, 355.0);
            egui::ScrollArea::vertical()
                .id_salt("fc_tab_body_scroll")
                .max_height(fc_body_max_h)
                .auto_shrink([false, true])
                .show(ui, |ui| {
            match state.format_cells_dialog.tab {
                FormatCellsTab::Number => {
                    ui.label(RichText::new("Sayı Biçimi Kategorisi:").font(bold_font(12.0)));
                    ui.add_space(4.0);
                    let presets: &[(&str, NumberFormat)] = &[
                        ("Genel", NumberFormat::General),
                        ("Sayı (Tam)", NumberFormat::Integer),
                        ("Ondalık (2 Basamak)", NumberFormat::Decimal2),
                        ("Para Birimi (₺)", NumberFormat::CurrencyTry),
                        ("Para Birimi ($)", NumberFormat::CurrencyUsd),
                        ("Yüzde (%)", NumberFormat::Percent),
                        ("Tarih (GG.AA.YYYY)", NumberFormat::DateTr),
                        ("Tarih (YYYY-AA-GG)", NumberFormat::DateIso),
                    ];
                    for (lbl, fmt) in presets {
                        let sel = state.format_cells_dialog.draft.num_fmt == *fmt;
                        let sample = anvilgrid_core::format_cell_value_with_fmt(&preview_val_snapshot, fmt);
                        ui.horizontal(|ui| {
                            if ui.radio(sel, *lbl).clicked() {
                                state.format_cells_dialog.draft.num_fmt = fmt.clone();
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(sample).color(pal.text_muted));
                            });
                        });
                    }
                    ui.add_space(4.0);
                    // Ondalık basamak yardımcısı (0..=6)
                    ui.horizontal(|ui| {
                        ui.label("Ondalık Basamak:");
                        let mut dec = state.format_cells_dialog.decimal_places;
                        if ui.add(egui::DragValue::new(&mut dec).range(0..=6)).changed() {
                            state.format_cells_dialog.decimal_places = dec;
                            let code = if dec == 0 {
                                "#,##0".to_string()
                            } else {
                                format!("#,##0.{}", "0".repeat(dec as usize))
                            };
                            state.format_cells_dialog.custom_fmt_text = code.clone();
                            state.format_cells_dialog.draft.num_fmt = NumberFormat::Custom(code);
                        }
                        let neg_ex = anvilgrid_core::format_cell_value_with_fmt(
                            &CellValue::Float(-125.5),
                            &state.format_cells_dialog.draft.num_fmt,
                        );
                        let zero_ex = anvilgrid_core::format_cell_value_with_fmt(
                            &CellValue::Float(0.0),
                            &state.format_cells_dialog.draft.num_fmt,
                        );
                        ui.label(
                            RichText::new(format!("Negatif: {}  |  Sıfır: {}", neg_ex, zero_ex))
                                .font(crate::theme::regular_font(10.5))
                                .color(pal.text_muted),
                        );
                    });
                    ui.add_space(4.0);
                    let is_custom = matches!(state.format_cells_dialog.draft.num_fmt, NumberFormat::Custom(_));
                    ui.horizontal(|ui| {
                        if ui.radio(is_custom, "Özel Biçim:").clicked() {
                            state.format_cells_dialog.draft.num_fmt =
                                NumberFormat::Custom(state.format_cells_dialog.custom_fmt_text.clone());
                        }
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut state.format_cells_dialog.custom_fmt_text)
                                .hint_text("#,##0.00 \"₺\" veya dd.mm.yyyy")
                                .desired_width(250.0),
                        );
                        if resp.changed() {
                            state.format_cells_dialog.draft.num_fmt =
                                NumberFormat::Custom(state.format_cells_dialog.custom_fmt_text.clone());
                        }
                    });
                    ui.add_space(6.0);
                    if fluent_secondary_btn(ui, &pal, "Özel Sayı Biçimi Oluşturucu...").clicked() {
                        state.format_cells_dialog.open = false;
                        state.open_custom_numfmt_dialog();
                    }
                }
                FormatCellsTab::Alignment => {
                    ui.label(RichText::new("Yatay Metin Hizalama:").font(bold_font(12.0)));
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut state.format_cells_dialog.draft.h_align, HAlign::General, "Genel");
                        ui.radio_value(&mut state.format_cells_dialog.draft.h_align, HAlign::Left, "Sola Hizala");
                        ui.radio_value(&mut state.format_cells_dialog.draft.h_align, HAlign::Center, "Ortala");
                        ui.radio_value(&mut state.format_cells_dialog.draft.h_align, HAlign::Right, "Sağa Hizala");
                    });
                    ui.add_space(10.0);
                    ui.label(RichText::new("Dikey Metin Hizalama:").font(bold_font(12.0)));
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut state.format_cells_dialog.draft.v_align, anvilgrid_core::VAlign::Top, "Üste Hizala");
                        ui.radio_value(&mut state.format_cells_dialog.draft.v_align, anvilgrid_core::VAlign::Center, "Ortaya Hizala");
                        ui.radio_value(&mut state.format_cells_dialog.draft.v_align, anvilgrid_core::VAlign::Bottom, "Alta Hizala");
                    });
                    ui.add_space(10.0);
                    ui.label(RichText::new("Metin Denetimi:").font(bold_font(12.0)));
                    ui.add_space(4.0);
                    ui.checkbox(&mut state.format_cells_dialog.draft.wrap_text, "Metni Kaydır (Wrap Text)");
                }
                FormatCellsTab::Font => {
                    ui.horizontal(|ui| {
                        ui.label("Ara:");
                        ui.add(
                            egui::TextEdit::singleline(&mut state.format_cells_dialog.font_search)
                                .hint_text("Calibri, Aptos, Arial, Segoe UI...")
                                .desired_width(240.0),
                        );
                        ui.label("Boyut:");
                        let mut sz = state.format_cells_dialog.draft.font_size;
                        egui::ComboBox::from_id_salt("fmt_cells_font_sz")
                            .selected_text(format!("{} pt", sz))
                            .width(72.0)
                            .show_ui(ui, |ui| {
                                for s in [8u8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 36, 48] {
                                    ui.selectable_value(&mut sz, s, format!("{} pt", s));
                                }
                            });
                        state.format_cells_dialog.draft.font_size = sz;
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut state.format_cells_dialog.draft.bold, "Kalın (K)");
                        ui.checkbox(&mut state.format_cells_dialog.draft.italic, "İtalik (T)");
                        ui.checkbox(&mut state.format_cells_dialog.draft.underline, "Altı Çizili (A)");
                        ui.checkbox(&mut state.format_cells_dialog.draft.strikethrough, "Üstü Çizili");
                    });
                    ui.add_space(4.0);
                    let fq = state.format_cells_dialog.font_search.trim().to_lowercase();
                    let filtered_fonts: Vec<&String> = available_fonts
                        .iter()
                        .filter(|fname| fq.is_empty() || fname.to_lowercase().contains(&fq))
                        .collect();
                    let mut load_budget: usize = 4;
                    egui::ScrollArea::vertical()
                        .id_salt("fc_font_list_scroll")
                        .max_height(116.0)
                        .auto_shrink([false, false])
                        .show_rows(ui, 24.0, filtered_fonts.len(), |ui, range| {
                            for i in range {
                                let fname = filtered_fonts[i];
                                let sel = state.format_cells_dialog.draft.font_name == *fname;
                                let is_sym = crate::fonts::SystemFontManager::is_symbol_font(fname);
                                let fid = state.fonts.resolve_preview_font(fname, 13.0, &mut load_budget);
                                let lbl_fid = if is_sym { crate::theme::regular_font(12.0) } else { fid };
                                if ui
                                    .selectable_label(sel, RichText::new(fname.as_str()).font(lbl_fid))
                                    .clicked()
                                {
                                    state.format_cells_dialog.draft.font_name = fname.clone();
                                }
                            }
                        });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label("Yazı Rengi:");
                        if ui.small_button("Otomatik").clicked() {
                            state.format_cells_dialog.draft.font_color = None;
                        }
                    });
                    draw_office_swatch_grid(ui, &mut state.format_cells_dialog.draft.font_color, "fc_font_col");
                }
                FormatCellsTab::Border => {
                    ui.horizontal(|ui| {
                        ui.label("Çizgi Stili:");
                        for (bl, lbl) in [
                            (BorderLine::None, "Yok"),
                            (BorderLine::Thin, "İnce"),
                            (BorderLine::Medium, "Orta"),
                            (BorderLine::Thick, "Kalın"),
                            (BorderLine::Double, "Çift"),
                        ] {
                            ui.radio_value(&mut state.format_cells_dialog.border_line, bl, lbl);
                        }
                    });
                    ui.add_space(6.0);
                    let active_line = state.format_cells_dialog.border_line;
                    let active_col = state.format_cells_dialog.border_color;
                    ui.horizontal(|ui| {
                        if fluent_secondary_btn(ui, &pal, "Yok").clicked() {
                            state.format_cells_dialog.draft.borders = CellBorders::default();
                        }
                        if fluent_secondary_btn(ui, &pal, "Dış Çerçeve").clicked() {
                            state.format_cells_dialog.draft.borders = CellBorders::all(active_line, active_col);
                        }
                        if fluent_secondary_btn(ui, &pal, "Tüm Kenarlıklar").clicked() {
                            state.format_cells_dialog.draft.borders = CellBorders::all(active_line, active_col);
                        }
                    });
                    ui.add_space(6.0);
                    // Etkileşimli görsel kenarlık diyagramı (kenarlara tıklayarak aç/kapat!)
                    ui.horizontal(|ui| {
                        let (diag_rect, diag_resp) =
                            ui.allocate_exact_size(egui::vec2(148.0, 82.0), egui::Sense::click());
                        if diag_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        let dp = ui.painter();
                        dp.rect_filled(diag_rect, 6.0, pal.grid_bg);
                        dp.rect_stroke(
                            diag_rect,
                            6.0,
                            egui::Stroke::new(1.0_f32, pal.ribbon_border),
                            egui::StrokeKind::Inside,
                        );
                        let inner = diag_rect.shrink(14.0);
                        dp.text(
                            inner.center(),
                            egui::Align2::CENTER_CENTER,
                            "Kenara Tıkla",
                            crate::theme::regular_font(10.5),
                            pal.text_muted,
                        );
                        let b = &mut state.format_cells_dialog.draft.borders;
                        let stroke_c = b
                            .color
                            .map(|c| Color32::from_rgb(c.r, c.g, c.b))
                            .unwrap_or(pal.text_primary);
                        let paint_edge = |p0: egui::Pos2, p1: egui::Pos2, bl: BorderLine| {
                            if bl.is_visible() {
                                let w = match bl {
                                    BorderLine::Thin => 1.5_f32,
                                    BorderLine::Medium => 2.5_f32,
                                    BorderLine::Thick => 3.5_f32,
                                    BorderLine::Double => 2.5_f32,
                                    BorderLine::None => 0.0,
                                };
                                dp.line_segment([p0, p1], egui::Stroke::new(w, stroke_c));
                            } else {
                                dp.line_segment(
                                    [p0, p1],
                                    egui::Stroke::new(1.0_f32, pal.ribbon_border.gamma_multiply(0.5)),
                                );
                            }
                        };
                        paint_edge(inner.left_top(), inner.right_top(), b.top);
                        paint_edge(inner.left_bottom(), inner.right_bottom(), b.bottom);
                        paint_edge(inner.left_top(), inner.left_bottom(), b.left);
                        paint_edge(inner.right_top(), inner.right_bottom(), b.right);
                        if diag_resp.clicked() {
                            if let Some(pos) = diag_resp.interact_pointer_pos() {
                                let dt = (pos.y - inner.min.y).abs();
                                let db = (pos.y - inner.max.y).abs();
                                let dl = (pos.x - inner.min.x).abs();
                                let dr = (pos.x - inner.max.x).abs();
                                let min_d = dt.min(db).min(dl).min(dr);
                                if (min_d - dt).abs() < 0.1 {
                                    b.top = if b.top.is_visible() { BorderLine::None } else { active_line };
                                } else if (min_d - db).abs() < 0.1 {
                                    b.bottom = if b.bottom.is_visible() { BorderLine::None } else { active_line };
                                } else if (min_d - dl).abs() < 0.1 {
                                    b.left = if b.left.is_visible() { BorderLine::None } else { active_line };
                                } else {
                                    b.right = if b.right.is_visible() { BorderLine::None } else { active_line };
                                }
                                b.color = active_col;
                            }
                        }
                        ui.vertical(|ui| {
                            let b = &mut state.format_cells_dialog.draft.borders;
                            if ui.selectable_label(b.top.is_visible(), "Üst Kenar").clicked() {
                                b.top = if b.top.is_visible() { BorderLine::None } else { active_line };
                                b.color = active_col;
                            }
                            if ui.selectable_label(b.bottom.is_visible(), "Alt Kenar").clicked() {
                                b.bottom = if b.bottom.is_visible() { BorderLine::None } else { active_line };
                                b.color = active_col;
                            }
                            if ui.selectable_label(b.left.is_visible(), "Sol Kenar").clicked() {
                                b.left = if b.left.is_visible() { BorderLine::None } else { active_line };
                                b.color = active_col;
                            }
                            if ui.selectable_label(b.right.is_visible(), "Sağ Kenar").clicked() {
                                b.right = if b.right.is_visible() { BorderLine::None } else { active_line };
                                b.color = active_col;
                            }
                        });
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label("Kenarlık Rengi:");
                        if ui.small_button("Otomatik").clicked() {
                            state.format_cells_dialog.border_color = None;
                            state.format_cells_dialog.draft.borders.color = None;
                        }
                    });
                    if draw_office_swatch_grid(ui, &mut state.format_cells_dialog.border_color, "fc_bdr_col") {
                        state.format_cells_dialog.draft.borders.color = state.format_cells_dialog.border_color;
                    }
                }
                FormatCellsTab::Fill => {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Arka Plan Dolgu Rengi:").font(bold_font(12.0)));
                        if ui.small_button("Dolgu Yok").clicked() {
                            state.format_cells_dialog.draft.bg_color = None;
                        }
                    });
                    ui.add_space(6.0);
                    draw_office_swatch_grid(ui, &mut state.format_cells_dialog.draft.bg_color, "fc_fill_col");
                }
                FormatCellsTab::Protection => {
                    ui.label(RichText::new("Hücre Koruma Seçenekleri:").font(bold_font(12.0)));
                    ui.add_space(6.0);
                    ui.checkbox(&mut state.format_cells_dialog.draft.locked, "Kilitli");
                    ui.checkbox(&mut state.format_cells_dialog.draft.hidden_formula, "Gizli Formül");
                    ui.add_space(10.0);
                    egui::Frame::new()
                        .fill(pal.input_bg)
                        .stroke(egui::Stroke::new(1.0_f32, pal.ribbon_border))
                        .corner_radius(egui::CornerRadius::same(6))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(
                                    "Kilitli hücrelerin düzenlenmesini engellemek ve Gizli Formülleri formül çubuğundan saklamak için Gözden Geçir → Sayfayı Koru seçeneğini etkinleştirin.",
                                )
                                .font(crate::theme::regular_font(11.0))
                                .color(pal.text_muted),
                            );
                        });
                }
            }
                });

            // Yan Yana Canlı "Önce" / "Sonra" Önizleme Kutuları (GERÇEK seçili hücre değeri + tüm stiller + kenarlıklar!)
            ui.add_space(8.0);
            let val_note = if state.format_cells_dialog.preview_is_fallback {
                "Canlı Önizleme (Örnek değer: 125,50)"
            } else {
                "Canlı Önizleme (Seçili hücre değeri)"
            };
            ui.label(
                RichText::new(val_note)
                    .font(bold_font(11.0))
                    .color(pal.text_muted),
            );
            ui.add_space(3.0);
            let orig_style = state.format_cells_dialog.orig_style.clone();
            let draft_style = state.format_cells_dialog.draft.clone();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(10.0, 0.0);
                draw_format_preview_card(
                    ui,
                    &pal,
                    &mut state.fonts,
                    "Önce",
                    &preview_val_snapshot,
                    &orig_style,
                    250.0,
                );
                draw_format_preview_card(
                    ui,
                    &pal,
                    &mut state.fonts,
                    "Sonra",
                    &preview_val_snapshot,
                    &draft_style,
                    250.0,
                );
            });

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                        state.format_cells_dialog.open = false;
                    }
                    ui.add_space(6.0);
                    if fluent_primary_btn(ui, &pal, "Tamam").clicked() {
                        apply_now = true;
                    }
                });
            });
        });

    if apply_now {
        let final_style = state.format_cells_dialog.draft.clone();
        let wrap_turned_on = final_style.wrap_text && !state.format_cells_dialog.orig_style.wrap_text;
        state.apply_style_to_selection(move |st| *st = final_style.clone());
        if wrap_turned_on {
            state.auto_fit_selected_rows_after_wrap();
        }
        state.format_cells_dialog.open = false;
        state.status_message = "Hücre biçimi uygulandı (Ctrl+Z ile geri alınabilir)".to_string();
    } else if !open {
        state.format_cells_dialog.open = false;
    }
}

fn draw_format_preview_card(
    ui: &mut egui::Ui,
    pal: &crate::theme::ExcelPalette,
    fonts: &mut crate::fonts::SystemFontManager,
    heading: &str,
    val: &CellValue,
    style: &anvilgrid_core::CellStyle,
    card_w: f32,
) {
    let formatted = anvilgrid_core::format_cell_value_with_fmt(val, &style.num_fmt);
    let preview_bg = style
        .bg_color
        .map(|c| Color32::from_rgb(c.r, c.g, c.b))
        .unwrap_or(pal.grid_bg);
    let preview_fg = if let Some(fc) = style.font_color {
        Color32::from_rgb(fc.r, fc.g, fc.b)
    } else if let Some(bc) = style.bg_color {
        let lum = 0.299 * bc.r as f32 + 0.587 * bc.g as f32 + 0.114 * bc.b as f32;
        if lum > 140.0 {
            Color32::from_rgb(24, 24, 24)
        } else {
            Color32::WHITE
        }
    } else {
        pal.text_primary
    };
    let fid = fonts.resolve_cell_font(
        &style.font_name,
        style.bold,
        style.italic,
        (style.font_size as f32 * 1.1).clamp(10.0, 20.0),
    );
    ui.vertical(|ui| {
        ui.set_width(card_w);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(heading)
                    .font(bold_font(10.5))
                    .color(pal.text_primary),
            );
            if style.locked {
                ui.label(
                    RichText::new("Kilitli")
                        .font(crate::theme::regular_font(9.5))
                        .color(pal.excel_green_bright),
                );
            }
        });
        let (box_rect, _) = ui.allocate_exact_size(egui::vec2(card_w, 42.0), egui::Sense::hover());
        let p = ui.painter().with_clip_rect(box_rect.intersect(ui.clip_rect()));
        p.rect_filled(box_rect, 5.0, preview_bg);
        p.rect_stroke(
            box_rect,
            5.0,
            egui::Stroke::new(1.0_f32, pal.ribbon_border),
            egui::StrokeKind::Inside,
        );
        // Kenarlık çizimleri (üst/alt/sol/sağ)
        let b_col = style
            .borders
            .color
            .map(|c| Color32::from_rgb(c.r, c.g, c.b))
            .unwrap_or(preview_fg);
        let bw = |bl: BorderLine| match bl {
            BorderLine::Thin => 1.5_f32,
            BorderLine::Medium => 2.5_f32,
            BorderLine::Thick => 3.5_f32,
            BorderLine::Double => 2.5_f32,
            BorderLine::None => 0.0,
        };
        let b_in = box_rect.shrink(2.0);
        if style.borders.top.is_visible() {
            p.line_segment([b_in.left_top(), b_in.right_top()], egui::Stroke::new(bw(style.borders.top), b_col));
        }
        if style.borders.bottom.is_visible() {
            p.line_segment([b_in.left_bottom(), b_in.right_bottom()], egui::Stroke::new(bw(style.borders.bottom), b_col));
        }
        if style.borders.left.is_visible() {
            p.line_segment([b_in.left_top(), b_in.left_bottom()], egui::Stroke::new(bw(style.borders.left), b_col));
        }
        if style.borders.right.is_visible() {
            p.line_segment([b_in.right_top(), b_in.right_bottom()], egui::Stroke::new(bw(style.borders.right), b_col));
        }
        // Yatay & dikey hizalama + altı çizili / üstü çizili metin
        let h_align = match style.h_align {
            HAlign::Left => egui::Align::LEFT,
            HAlign::Center => egui::Align::Center,
            HAlign::Right => egui::Align::RIGHT,
            HAlign::General => match val {
                CellValue::Int(_) | CellValue::Float(_) | CellValue::Date(_) => egui::Align::RIGHT,
                _ => egui::Align::LEFT,
            },
        };
        let v_align = match style.v_align {
            anvilgrid_core::VAlign::Top => egui::Align::TOP,
            anvilgrid_core::VAlign::Center => egui::Align::Center,
            anvilgrid_core::VAlign::Bottom => egui::Align::BOTTOM,
        };
        let text_x = match h_align {
            egui::Align::LEFT => b_in.min.x + 8.0,
            egui::Align::Center => b_in.center().x,
            egui::Align::RIGHT => b_in.max.x - 8.0,
        };
        let text_y = match v_align {
            egui::Align::TOP => b_in.min.y + 4.0,
            egui::Align::Center => b_in.center().y,
            egui::Align::BOTTOM => b_in.max.y - 4.0,
        };
        let galley = p.layout_no_wrap(formatted, fid, preview_fg);
        let anchor = egui::Align2([h_align, v_align]);
        let text_rect = anchor.anchor_size(egui::pos2(text_x, text_y), galley.size());
        p.galley(text_rect.min, galley, preview_fg);
        if style.underline {
            p.line_segment(
                [
                    egui::pos2(text_rect.min.x, text_rect.max.y - 1.0),
                    egui::pos2(text_rect.max.x, text_rect.max.y - 1.0),
                ],
                egui::Stroke::new(1.1_f32, preview_fg),
            );
        }
        if style.strikethrough {
            p.line_segment(
                [
                    egui::pos2(text_rect.min.x, text_rect.center().y),
                    egui::pos2(text_rect.max.x, text_rect.center().y),
                ],
                egui::Stroke::new(1.1_f32, preview_fg),
            );
        }
    });
}

fn draw_office_swatch_grid(
    ui: &mut egui::Ui,
    selected: &mut Option<ColorRgb>,
    id_prefix: &str,
) -> bool {
    let mut changed = false;
    for (ri, row) in OFFICE_COLOR_PALETTE.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
            for (ci, &rgb) in row.iter().enumerate() {
                let c32 = Color32::from_rgb(rgb.r, rgb.g, rgb.b);
                let is_sel = *selected == Some(rgb);
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(24.0, 18.0), egui::Sense::click());
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                ui.painter().rect_filled(rect, 3.0, c32);
                let border = if is_sel {
                    egui::Stroke::new(2.0_f32, Color32::from_rgb(33, 150, 83))
                } else {
                    egui::Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(128, 128, 128, 110))
                };
                ui.painter().rect_stroke(rect, 3.0, border, egui::StrokeKind::Inside);
                let _ = (id_prefix, ri, ci);
                if resp.clicked() {
                    *selected = Some(rgb);
                    changed = true;
                }
            }
        });
    }
    changed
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
        "Finansal",
        "Matematik",
        "İstatistik",
        "Koşullu",
        "Mantıksal",
        "Arama",
        "Dinamik Dizi",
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
            let q = anvilgrid_formula::normalize_tr_search(state.fx_search.trim());
            let filtered: Vec<&anvilgrid_formula::FuncMeta> = anvilgrid_formula::FUNCTION_CATALOG
                .iter()
                .filter(|m| {
                    (state.fx_category == "Tümü" || m.category == state.fx_category)
                        && (q.is_empty()
                            || anvilgrid_formula::normalize_tr_search(m.tr).contains(&q)
                            || anvilgrid_formula::normalize_tr_search(m.en).contains(&q)
                            || anvilgrid_formula::normalize_tr_search(m.description_tr).contains(&q))
                })
                .collect();

            let count_lbl = if filtered.is_empty() {
                "0 işlev bulundu — arama terimini veya kategoriyi değiştirin.".to_string()
            } else {
                format!(
                    "{} işlev bulundu (tıklayınca formül çubuğuna eklenir)",
                    filtered.len()
                )
            };
            ui.label(RichText::new(count_lbl).color(pal.text_muted));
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
                                                    .fill(pal.solid_accent_bg()),
                                                )
                                                .clicked()
                                            {
                                                state.edit_buffer = format!("={}(", name);
                                                state.editing = false;
                                                state.formula_bar_focused = true;
                                                state.formula_cursor_to_end = true;
                                                ctx.memory_mut(|m| {
                                                    m.request_focus(egui::Id::new(
                                                        "excel_formula_bar_input",
                                                    ));
                                                });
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
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                        state.confirm_delete_filtered_open = false;
                    }
                    ui.add_space(6.0);
                    let lbl = format!("{} Satırı Sil", count);
                    if fluent_danger_btn(ui, &pal, &lbl).clicked() {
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
        .resizable(true)
        .default_width(470.0)
        .show(ctx, |ui| {
            ui.set_min_width(450.0);
            let mut trigger_find = false;

            // Kapsam Seçici: Etkin Sayfa / Tüm Çalışma Kitabı
            ui.horizontal(|ui| {
                ui.label(RichText::new("Kapsam:").font(bold_font(11.0)).color(pal.text_muted));
                if fluent_segmented_tab(ui, &pal, "Etkin Sayfa", !state.find_dialog.search_workbook)
                    .clicked()
                {
                    state.find_dialog.search_workbook = false;
                }
                if fluent_segmented_tab(
                    ui,
                    &pal,
                    "Tüm Çalışma Kitabı",
                    state.find_dialog.search_workbook,
                )
                .clicked()
                {
                    state.find_dialog.search_workbook = true;
                }
            });
            ui.add_space(6.0);

            egui::Grid::new("anvilgrid_find_grid")
                .num_columns(2)
                .spacing([8.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Aranan:");
                    let fr = ui.add(
                        egui::TextEdit::singleline(&mut state.find_dialog.find_text)
                            .desired_width(340.0),
                    );
                    if fr.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        trigger_find = true;
                    }
                    ui.end_row();
                    if state.find_dialog.replace_mode {
                        ui.label("Yeni Değer:");
                        ui.add(
                            egui::TextEdit::singleline(&mut state.find_dialog.replace_text)
                                .desired_width(340.0),
                        );
                        ui.end_row();
                    }
                });
            ui.checkbox(&mut state.find_dialog.case_sensitive, "Büyük/küçük harf duyarlı");
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if fluent_primary_btn(ui, &pal, "Tümünü Bul").clicked() || trigger_find {
                    let query = state.find_dialog.find_text.clone();
                    let cs = state.find_dialog.case_sensitive;
                    let (detailed, total) = if state.find_dialog.search_workbook {
                        state.wb.find_all_in_workbook(&query, cs, 500)
                    } else {
                        let s_idx = state.wb.active_sheet;
                        state.wb.find_all_detailed(s_idx, &query, cs, 500)
                    };
                    state.find_dialog.matches = detailed
                        .iter()
                        .map(|m| anvilgrid_core::FindMatch {
                            row: m.row,
                            col: m.col,
                        })
                        .collect();
                    state.find_dialog.detailed_matches = detailed;
                    state.find_dialog.total_match_count = total;
                    state.find_dialog.current_match = 0;
                    state.find_dialog.status = if total > 500 {
                        format!("{} eşleşme bulundu (ilk 500 gösteriliyor)", total)
                    } else {
                        format!("{} eşleşme bulundu", total)
                    };
                    jump_to_current_match(state);
                }

                if !state.find_dialog.detailed_matches.is_empty()
                    && fluent_secondary_btn(ui, &pal, "Önceki").clicked()
                {
                    let len = state.find_dialog.detailed_matches.len();
                    state.find_dialog.current_match = (state.find_dialog.current_match + len - 1) % len;
                    jump_to_current_match(state);
                }

                if !state.find_dialog.detailed_matches.is_empty()
                    && fluent_secondary_btn(ui, &pal, "Sonraki").clicked()
                {
                    state.find_dialog.current_match =
                        (state.find_dialog.current_match + 1) % state.find_dialog.detailed_matches.len();
                    jump_to_current_match(state);
                }

                if state.find_dialog.replace_mode
                    && fluent_secondary_btn(ui, &pal, "Tümünü Değiştir").clicked()
                {
                    let find = state.find_dialog.find_text.clone();
                    let rep = state.find_dialog.replace_text.clone();
                    let cs = state.find_dialog.case_sensitive;
                    let mut total_replaced = 0usize;
                    if state.find_dialog.search_workbook {
                        for si in 0..state.wb.sheets.len() {
                            total_replaced += state.wb.replace_all(si, &find, &rep, cs);
                        }
                    } else {
                        let s_idx = state.wb.active_sheet;
                        total_replaced = state.wb.replace_all(s_idx, &find, &rep, cs);
                    }
                    if total_replaced > 0 {
                        state.recalc_if_needed();
                        state.stats_dirty = true;
                    }
                    state.find_dialog.status = format!("{} hücre değiştirildi", total_replaced);
                    state.sync_formula_bar_from_selection();
                }
            });

            if !state.find_dialog.status.is_empty() {
                ui.add_space(5.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(&state.find_dialog.status)
                            .font(bold_font(11.0))
                            .color(pal.excel_green_bright),
                    );
                });
            }

            // Tıklanabilir Sonuç Listesi (`Sayfa | Hücre | Değer / Formül`)
            if !state.find_dialog.detailed_matches.is_empty() {
                ui.add_space(6.0);
                ui.separator();
                ui.horizontal(|ui| {
                    ui.add_sized([110.0, 18.0], egui::Label::new(RichText::new("Sayfa").font(bold_font(10.5)).color(pal.text_muted)));
                    ui.add_sized([62.0, 18.0], egui::Label::new(RichText::new("Hücre").font(bold_font(10.5)).color(pal.text_muted)));
                    ui.label(RichText::new("Değer / Formül").font(bold_font(10.5)).color(pal.text_muted));
                });
                let mut clicked_idx: Option<usize> = None;
                let cur_idx = state.find_dialog.current_match;
                egui::ScrollArea::vertical()
                    .id_salt("anvilgrid_find_results_scroll")
                    .max_height(190.0)
                    .show(ui, |ui| {
                        for (idx, m) in state.find_dialog.detailed_matches.iter().enumerate() {
                            let selected = idx == cur_idx;
                            let cell_a1 = format!("{}{}", col_index_to_letters(m.col), m.row + 1);
                            let (row_r, resp) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width().max(420.0), 22.0),
                                egui::Sense::click(),
                            );
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                ui.painter().rect_filled(row_r, 4.0, pal.btn_hover_bg);
                            } else if selected {
                                ui.painter().rect_filled(row_r, 4.0, pal.btn_active_bg);
                            }
                            let txt_col = if selected {
                                if pal.dark {
                                    pal.excel_green_bright
                                } else {
                                    pal.solid_accent_bg()
                                }
                            } else {
                                pal.text_primary
                            };
                            let sheet_clip = egui::Rect::from_min_max(
                                egui::Pos2::new(row_r.min.x + 4.0, row_r.min.y),
                                egui::Pos2::new(row_r.min.x + 114.0, row_r.max.y),
                            );
                            ui.painter()
                                .with_clip_rect(sheet_clip.intersect(ui.clip_rect()))
                                .text(
                                    egui::Pos2::new(row_r.min.x + 6.0, row_r.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    &m.sheet_name,
                                    regular_font(11.0),
                                    pal.text_muted,
                                );
                            let cell_clip = egui::Rect::from_min_max(
                                egui::Pos2::new(row_r.min.x + 116.0, row_r.min.y),
                                egui::Pos2::new(row_r.min.x + 178.0, row_r.max.y),
                            );
                            ui.painter()
                                .with_clip_rect(cell_clip.intersect(ui.clip_rect()))
                                .text(
                                    egui::Pos2::new(row_r.min.x + 118.0, row_r.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    &cell_a1,
                                    bold_font(11.0),
                                    txt_col,
                                );
                            let preview_clip = egui::Rect::from_min_max(
                                egui::Pos2::new(row_r.min.x + 182.0, row_r.min.y),
                                egui::Pos2::new(row_r.max.x - 6.0, row_r.max.y),
                            );
                            ui.painter()
                                .with_clip_rect(preview_clip.intersect(ui.clip_rect()))
                                .text(
                                    egui::Pos2::new(row_r.min.x + 184.0, row_r.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    &m.preview,
                                    regular_font(11.0),
                                    pal.text_primary,
                                );
                            if resp.clicked() {
                                clicked_idx = Some(idx);
                            }
                        }
                    });
                if let Some(idx) = clicked_idx {
                    state.find_dialog.current_match = idx;
                    jump_to_current_match(state);
                }
            }
        });
    if !open {
        state.find_dialog.open = false;
    }
}

fn jump_to_current_match(state: &mut AppState) {
    if let Some(m) = state
        .find_dialog
        .detailed_matches
        .get(state.find_dialog.current_match)
        .cloned()
    {
        if m.sheet_idx < state.wb.sheets.len() && m.sheet_idx != state.wb.active_sheet {
            state.wb.active_sheet = m.sheet_idx;
            state.scroll_x = 0.0;
            state.scroll_y = 0.0;
        }
        state.selection.set_single(m.row, m.col);
        state.ensure_cell_visible(m.row, m.col);
        state.sync_formula_bar_from_selection();
        state.stats_dirty = true;
    } else if let Some(m) = state
        .find_dialog
        .matches
        .get(state.find_dialog.current_match)
        .cloned()
    {
        state.selection.set_single(m.row, m.col);
        state.ensure_cell_visible(m.row, m.col);
        state.sync_formula_bar_from_selection();
        state.stats_dirty = true;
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
    egui::Window::new("Özel Çoklu Sırala (3 Düzeye Kadar)")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(430.0);
            let cur_col = state.sort_dialog.col.min(col_count - 1);
            ui.horizontal(|ui| {
                ui.label("1. Düzey:");
                egui::ComboBox::from_id_salt("sort_col_select")
                    .selected_text(&col_labels[cur_col])
                    .width(190.0)
                    .show_ui(ui, |ui| {
                        for (c, lbl) in col_labels.iter().enumerate() {
                            ui.selectable_value(&mut state.sort_dialog.col, c, lbl);
                        }
                    });
                ui.radio_value(&mut state.sort_dialog.ascending, true, "A→Z");
                ui.radio_value(&mut state.sort_dialog.ascending, false, "Z→A");
            });

            ui.horizontal(|ui| {
                let prev_use2 = state.sort_dialog.use_col2;
                ui.checkbox(&mut state.sort_dialog.use_col2, "2. Düzey:");
                // G19: Yeni düzey eklendiğinde kullanılmayan ilk sütunu otomatik seç!
                if !prev_use2 && state.sort_dialog.use_col2 {
                    if let Some(unused) = (0..col_count).find(|&c| c != state.sort_dialog.col) {
                        state.sort_dialog.col2 = unused;
                    }
                }
                if state.sort_dialog.use_col2 {
                    let cur2 = state.sort_dialog.col2.min(col_count - 1);
                    egui::ComboBox::from_id_salt("sort_col2_select")
                        .selected_text(&col_labels[cur2])
                        .width(175.0)
                        .show_ui(ui, |ui| {
                            for (c, lbl) in col_labels.iter().enumerate() {
                                ui.selectable_value(&mut state.sort_dialog.col2, c, lbl);
                            }
                        });
                    ui.radio_value(&mut state.sort_dialog.asc2, true, "A→Z");
                    ui.radio_value(&mut state.sort_dialog.asc2, false, "Z→A");
                }
            });

            if state.sort_dialog.use_col2 {
                ui.horizontal(|ui| {
                    let prev_use3 = state.sort_dialog.use_col3;
                    ui.checkbox(&mut state.sort_dialog.use_col3, "3. Düzey:");
                    if !prev_use3 && state.sort_dialog.use_col3 {
                        if let Some(unused) = (0..col_count)
                            .find(|&c| c != state.sort_dialog.col && c != state.sort_dialog.col2)
                        {
                            state.sort_dialog.col3 = unused;
                        }
                    }
                    if state.sort_dialog.use_col3 {
                        let cur3 = state.sort_dialog.col3.min(col_count - 1);
                        egui::ComboBox::from_id_salt("sort_col3_select")
                            .selected_text(&col_labels[cur3])
                            .width(175.0)
                            .show_ui(ui, |ui| {
                                for (c, lbl) in col_labels.iter().enumerate() {
                                    ui.selectable_value(&mut state.sort_dialog.col3, c, lbl);
                                }
                            });
                        ui.radio_value(&mut state.sort_dialog.asc3, true, "A→Z");
                        ui.radio_value(&mut state.sort_dialog.asc3, false, "Z→A");
                    }
                });
            }

            ui.add_space(4.0);
            ui.checkbox(&mut state.sort_dialog.has_header, "Verilerimde üstbilgi (başlık) satırı var");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                        state.sort_dialog.open = false;
                    }
                    ui.add_space(4.0);
                    if fluent_primary_btn(ui, &pal, "Sırala").clicked() {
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
        let mut keys = vec![(state.sort_dialog.col, state.sort_dialog.ascending)];
        if state.sort_dialog.use_col2 {
            keys.push((state.sort_dialog.col2, state.sort_dialog.asc2));
            if state.sort_dialog.use_col3 {
                keys.push((state.sort_dialog.col3, state.sort_dialog.asc3));
            }
        }
        let has_hdr = state.sort_dialog.has_header;
        state.sort_active_sheet(&keys, Some(has_hdr));
        state.status_message = format!(
            "{} düzeyli sıralama tamamlandı ({} ms)",
            keys.len(),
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
                    if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                        state.text_to_cols_dialog.open = false;
                    }
                    ui.add_space(4.0);
                    if fluent_primary_btn(ui, &pal, "Sütunlara Böl").clicked() {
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
        match state.execute_text_to_columns(s_idx, col, &delim, has_hdr) {
            Ok(added) if added > 0 => {
                state.status_message = format!(
                    "Sütun {} bölündü: {} yeni sütun eklendi ({} ms, Ctrl+Z ile geri alınabilir)",
                    col_index_to_letters(col),
                    added,
                    t0.elapsed().as_millis()
                );
            }
            Ok(_) => {
                state.status_message = "Seçilen ayırıcıyla bölünecek veri bulunamadı".to_string();
            }
            Err(e) => {
                state.status_message = e;
            }
        }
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
                    if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                        state.remove_dups_dialog.open = false;
                    }
                    ui.add_space(4.0);
                    if fluent_primary_btn(ui, &pal, "Yinelenenleri Kaldır").clicked() {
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
        let has_hdr = state.remove_dups_dialog.has_header;
        let _ = state.execute_remove_duplicates(s_idx, &cols, has_hdr);
    }
}

fn draw_col_summary_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.col_summary_dialog.open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    let mut close_btn = false;
    let mut create_sheet = false;
    let col_letter = col_index_to_letters(state.col_summary_dialog.col);
    let sum = state.col_summary_dialog.summary.clone();
    let accent_fg = if pal.dark {
        pal.excel_green_bright
    } else {
        pal.solid_accent_bg()
    };

    egui::Window::new(format!("Sütun {} Özeti & Dağılım Analizi", col_letter))
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_width(430.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_min_width(400.0);

            // Genel sayım KPI bandı
            egui::Frame::new()
                .fill(pal.grid_bg)
                .stroke(egui::Stroke::new(1.0_f32, pal.ribbon_border))
                .corner_radius(egui::CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("Satır: {}", sum.total_rows))
                                .font(bold_font(11.0)),
                        );
                        ui.separator();
                        ui.label(
                            RichText::new(format!("Dolu: {}", sum.non_empty))
                                .font(regular_font(11.0))
                                .color(accent_fg),
                        );
                        ui.separator();
                        ui.label(
                            RichText::new(format!("Boş: {}", sum.blanks))
                                .font(regular_font(11.0))
                                .color(pal.text_muted),
                        );
                        ui.separator();
                        ui.label(
                            RichText::new(format!("Benzersiz: {}", sum.unique_count))
                                .font(bold_font(11.0)),
                        );
                    });
                });

            if sum.numeric_count > 0 {
                ui.add_space(6.0);
                egui::Frame::new()
                    .fill(pal.grid_bg)
                    .stroke(egui::Stroke::new(1.0_f32, pal.ribbon_border))
                    .corner_radius(egui::CornerRadius::same(6))
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let fmt_stat = |v: f64| -> String {
                            if v.is_finite() {
                                format!("{:.2}", v)
                            } else {
                                "Taşma".to_string()
                            }
                        };
                        egui::Grid::new("col_sum_num_grid")
                            .num_columns(4)
                            .spacing([12.0, 4.0])
                            .show(ui, |ui| {
                                ui.label(RichText::new("Toplam:").color(pal.text_muted));
                                ui.label(RichText::new(fmt_stat(sum.sum)).font(bold_font(11.5)).color(accent_fg));
                                ui.label(RichText::new("Ortalama:").color(pal.text_muted));
                                ui.label(RichText::new(fmt_stat(sum.avg)).font(bold_font(11.5)));
                                ui.end_row();

                                ui.label(RichText::new("Medyan:").color(pal.text_muted));
                                ui.label(RichText::new(fmt_stat(sum.median)).font(bold_font(11.5)));
                                ui.label(RichText::new("Std. Sapma:").color(pal.text_muted));
                                ui.label(RichText::new(fmt_stat(sum.std_dev)).font(bold_font(11.5)));
                                ui.end_row();

                                ui.label(RichText::new("En Küçük:").color(pal.text_muted));
                                ui.label(RichText::new(fmt_stat(sum.min)).font(regular_font(11.0)));
                                ui.label(RichText::new("En Büyük:").color(pal.text_muted));
                                ui.label(RichText::new(fmt_stat(sum.max)).font(regular_font(11.0)));
                                ui.end_row();
                            });

                        // Sayısal Dağılım Mini Grafiği (10-dilimli Sparkline Histogram)
                        if !sum.histogram_bins.is_empty() {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(format!(
                                    "Sayısal Dağılım Mini Grafiği ({} sayısal değer)",
                                    sum.numeric_count
                                ))
                                .font(bold_font(10.5))
                                .color(pal.text_muted),
                            );
                            ui.add_space(3.0);
                            let (hist_rect, _) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width().max(200.0), 42.0),
                                egui::Sense::hover(),
                            );
                            let p = ui.painter().with_clip_rect(hist_rect.intersect(ui.clip_rect()));
                            p.rect_filled(hist_rect, 4.0, pal.input_bg);
                            let max_bin = sum.histogram_bins.iter().copied().max().unwrap_or(1).max(1);
                            let n_bins = sum.histogram_bins.len();
                            let gap = 3.0_f32;
                            let pad = 4.0_f32;
                            let bar_w = ((hist_rect.width() - pad * 2.0 - gap * (n_bins.saturating_sub(1) as f32))
                                / n_bins as f32)
                                .max(4.0);
                            let max_bar_h = (hist_rect.height() - pad * 2.0).max(6.0);
                            let bar_col = pal.solid_accent_bg();
                            for (i, &cnt) in sum.histogram_bins.iter().enumerate() {
                                let frac = cnt as f32 / max_bin as f32;
                                let bh = if cnt > 0 { (max_bar_h * frac).max(3.0) } else { 1.5 };
                                let x0 = hist_rect.min.x + pad + i as f32 * (bar_w + gap);
                                let y0 = hist_rect.max.y - pad - bh;
                                let r = egui::Rect::from_min_size(
                                    egui::Pos2::new(x0, y0),
                                    egui::vec2(bar_w, bh),
                                );
                                p.rect_filled(
                                    r,
                                    2.0,
                                    if cnt > 0 {
                                        bar_col
                                    } else {
                                        pal.ribbon_border
                                    },
                                );
                            }
                        }
                    });
            }

            if !sum.top_values.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new("En Sık Geçen Değerler (Dağılım Çubukları):")
                        .font(bold_font(11.5))
                        .color(accent_fg),
                );
                ui.add_space(3.0);
                let max_cnt = sum.top_values.iter().map(|(_, c)| *c).max().unwrap_or(1).max(1);
                let denom = sum.non_empty.max(1) as f64;
                egui::ScrollArea::vertical()
                    .id_salt("col_summary_top_values_scroll")
                    .max_height(180.0)
                    .show(ui, |ui| {
                        for (val, cnt) in &sum.top_values {
                            let row_w = ui.available_width().max(260.0);
                            let (row_r, _) =
                                ui.allocate_exact_size(egui::vec2(row_w, 22.0), egui::Sense::hover());
                            let pct = (*cnt as f64 / denom) * 100.0;
                            let lbl_w = (row_w * 0.42).clamp(90.0, 170.0);
                            let stat_w = 88.0_f32;
                            let bar_area_w = (row_w - lbl_w - stat_w - 14.0).max(36.0);

                            let lbl_clip = egui::Rect::from_min_size(
                                row_r.min,
                                egui::vec2(lbl_w, row_r.height()),
                            );
                            ui.painter()
                                .with_clip_rect(lbl_clip.intersect(ui.clip_rect()))
                                .text(
                                    egui::Pos2::new(row_r.min.x + 2.0, row_r.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    val,
                                    regular_font(11.0),
                                    pal.text_primary,
                                );

                            let bar_bg = egui::Rect::from_min_size(
                                egui::Pos2::new(row_r.min.x + lbl_w + 6.0, row_r.center().y - 5.0),
                                egui::vec2(bar_area_w, 10.0),
                            );
                            let clipped_p = ui.painter().with_clip_rect(row_r.intersect(ui.clip_rect()));
                            clipped_p.rect_filled(bar_bg, 3.0, pal.input_bg);
                            let fill_w = (bar_area_w * (*cnt as f32 / max_cnt as f32)).max(3.0);
                            let bar_fg = egui::Rect::from_min_size(
                                bar_bg.min,
                                egui::vec2(fill_w, bar_bg.height()),
                            );
                            clipped_p.rect_filled(bar_fg, 3.0, pal.solid_accent_bg());

                            let stat_clip = egui::Rect::from_min_max(
                                egui::Pos2::new(bar_bg.max.x + 4.0, row_r.min.y),
                                row_r.max,
                            );
                            ui.painter()
                                .with_clip_rect(stat_clip.intersect(ui.clip_rect()))
                                .text(
                                    egui::Pos2::new(row_r.max.x - 2.0, row_r.center().y),
                                    egui::Align2::RIGHT_CENTER,
                                    format!("{} (%{:.0})", cnt, pct),
                                    regular_font(10.5),
                                    pal.text_muted,
                                );
                        }
                    });
            }

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if fluent_primary_btn(ui, &pal, "Özet Sayfası Oluştur").clicked() {
                    create_sheet = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "Kapat").clicked() {
                        close_btn = true;
                    }
                });
            });
        });

    if create_sheet {
        if let Err(e) = state.create_column_summary_sheet() {
            state.status_message = e;
        }
        state.col_summary_dialog.open = false;
    } else if !open || close_btn {
        state.col_summary_dialog.open = false;
    }
}

fn draw_rename_sheet_dialog(ctx: &egui::Context, state: &mut AppState) {
    let Some((idx, mut name)) = state.rename_sheet_modal.take() else {
        return;
    };
    let pal = state.palette();
    let mut keep = true;
    let mut open = true;
    egui::Window::new("Sayfayı Yeniden Adlandır")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(290.0);
            let te = ui.add(egui::TextEdit::singleline(&mut name).desired_width(276.0));
            te.request_focus();
            let enter_ok = te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                        keep = false;
                    }
                    ui.add_space(4.0);
                    if (fluent_primary_btn(ui, &pal, "Kaydet").clicked() || enter_ok)
                        && !name.trim().is_empty()
                    {
                        if let Err(e) = state.rename_sheet(idx, &name) {
                            state.status_message = e;
                        }
                        keep = false;
                    }
                });
            });
        });
    if keep && open {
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
            ui.label(format!(
                "Tablo: {}  |  Grafik: {}  |  Görsel: {}  |  Koruma: {}",
                sheet.tables.len(),
                sheet.charts.len(),
                sheet.images.len(),
                if sheet.protected { "Aktif" } else { "Yok" }
            ));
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
    egui::Window::new("AnvilGrid Otomatik Güncelleme")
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
                    if fluent_primary_btn(ui, &pal, "İndir ve Otomatik Güncelle").clicked() {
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
                ui.add_space(8.0);
                if fluent_secondary_btn(ui, &pal, "Tekrar Kontrol Et").clicked() {
                    state.update_status = "GitHub kontrol ediliyor...".to_string();
                    updater::check_for_updates_async(state.update_tx.clone(), ctx.clone());
                }
            }
        });
    if !open {
        state.update_modal_open = false;
    }
}

/// UI/UX Pro Max — MS Excel 365 Yazdır (`Ctrl+P`) Penceresi:
/// Sol sütunda tüm Excel yazdırma özellikleri (Yazıcı, Kopya, Sayfa Aralığı / Çoklu Sayfa Seçimi,
/// Kapsam & Çoklu Çalışma Sayfası, Yönlendirme, Kağıt, Kenar, Ölçek, Kılavuz, Başlıklar, 1. Satır Yinele,
/// Siyah-Beyaz, Üst/Alt Bilgi); sağda tam ortalanmış gerçek Dikey/Yatay kağıt canlı önizleme & sayfa seçici!
fn draw_print_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.print_dialog.open {
        return;
    }
    state.poll_async_printers();
    if state.print_dialog.printers_loading {
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
    }
    state.sync_print_sheet_flags();
    let pal = state.palette();
    let mut open = state.print_dialog.open;
    let s_idx = state.wb.active_sheet;

    // 60-FPS önbellekli baskı sayfa planı (her karede büyük çalışma kitabını tekrar taramaz ve tüm diziyi klonlamaz!)
    let cur_preview_page = state.print_dialog.preview_page;
    let (total_pages, edit_sheet_idx) = {
        let pages = state.cached_print_pages();
        let tp = pages.len().max(1);
        let preview_idx = cur_preview_page.min(tp - 1);
        let es = pages
            .get(preview_idx)
            .map(|p| p.sheet_idx)
            .unwrap_or(s_idx);
        (tp, es)
    };
    if state.print_dialog.preview_page >= total_pages {
        state.print_dialog.preview_page = total_pages - 1;
    }
    let edit_sheet_idx = edit_sheet_idx.min(state.wb.sheets.len().saturating_sub(1));
    let no_sheets_checked = state.print_dialog.scope_idx == 3
        && !state.print_dialog.selected_sheet_flags.iter().any(|&on| on);

    // Seçili baskı sayfalarını çöz (1-tabanlı)
    let custom_parse = if state.print_dialog.page_range_mode == 2 {
        Some(anvilgrid_io::html_export::parse_page_range_spec(
            &state.print_dialog.page_range_text,
            total_pages,
        ))
    } else {
        None
    };
    let selected_pages: Vec<usize> = match state.print_dialog.page_range_mode {
        1 => vec![state.print_dialog.preview_page + 1],
        2 => match &custom_parse {
            Some(Ok(v)) => v.clone(),
            _ => Vec::new(),
        },
        _ => (1..=total_pages).collect(),
    };
    let can_print = !selected_pages.is_empty() && !no_sheets_checked;

    let screen = ctx.screen_rect();
    let modal_w = (screen.width() - 40.0).clamp(760.0, 900.0);
    let modal_h = (screen.height() - 68.0).clamp(440.0, 568.0);
    let left_w = 344.0_f32;
    let scroll_h = (modal_h - 122.0).max(220.0);
    let stage_w = (modal_w - left_w - 46.0).max(360.0);
    let stage_h = (modal_h - 40.0).max(320.0);

    egui::Window::new("Yazdır — AnvilGrid (Ctrl+P)")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .fixed_size([modal_w, modal_h])
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.horizontal_top(|ui| {
                // ── SOL SÜTUN: MS Excel Yazdırma Ayarları ──
                ui.vertical(|ui| {
                    ui.set_width(left_w);
                    egui::ScrollArea::vertical()
                        .id_salt("anvilgrid_print_settings_scroll")
                        .max_height(scroll_h)
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new("Yazıcı ve Kopya")
                                    .font(bold_font(12.2))
                                    .color(pal.excel_green_bright),
                            );
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                egui::ComboBox::from_id_salt("anvilgrid_print_printer")
                                    .width(270.0)
                                    .selected_text(&state.print_dialog.selected_printer)
                                    .show_ui(ui, |ui| {
                                        let list = state.print_dialog.printers.clone();
                                        for pr in list {
                                            if ui
                                                .selectable_label(
                                                    state.print_dialog.selected_printer == pr,
                                                    &pr,
                                                )
                                                .clicked()
                                            {
                                                state.print_dialog.selected_printer = pr;
                                            }
                                        }
                                    });
                                let ref_lbl = if state.print_dialog.printers_loading {
                                    "..."
                                } else {
                                    "Yenile"
                                };
                                if ui
                                    .add_enabled(
                                        !state.print_dialog.printers_loading,
                                        egui::Button::new(ref_lbl).small(),
                                    )
                                    .on_hover_text("Windows yazıcı listesini yeniden tara")
                                    .clicked()
                                {
                                    state.start_async_printer_discovery();
                                }
                            });
                            ui.add_space(5.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Kopya Sayısı:").font(bold_font(11.0)));
                                ui.add(
                                    egui::DragValue::new(&mut state.print_dialog.copies)
                                        .range(1..=99)
                                        .speed(0.2),
                                );
                            });

                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(6.0);

                            // ── 2. YAZDIRMA KAPSAMI VE SAYFA SEÇİMİ ──
                            ui.label(
                                RichText::new("Yazdırma Kapsamı ve Sayfalar")
                                    .font(bold_font(12.2))
                                    .color(pal.excel_green_bright),
                            );
                            ui.add_space(4.0);

                            // Ne Yazdırılacak (Etiketli, açık ve anlaşılır — filtre aktifse fiziksel satır sayısı gösterilir!)
                            let (sel_r0, sel_r1, sel_c0, sel_c1) = state.selection.normalized();
                            let sel_ref = if state.wb.sheets[s_idx].filter.has_active_rules() {
                                let pr0 = state.wb.sheets[s_idx].visual_to_physical_row(sel_r0);
                                let pr1 = state.wb.sheets[s_idx].visual_to_physical_row(sel_r1);
                                format!(
                                    "{}{}:{}{} ({} satır)",
                                    col_index_to_letters(sel_c0),
                                    pr0.min(pr1) + 1,
                                    col_index_to_letters(sel_c1),
                                    pr0.max(pr1) + 1,
                                    sel_r1.saturating_sub(sel_r0) + 1
                                )
                            } else {
                                format!(
                                    "{}{}:{}{}",
                                    col_index_to_letters(sel_c0),
                                    sel_r0 + 1,
                                    col_index_to_letters(sel_c1),
                                    sel_r1 + 1
                                )
                            };
                            let active_name = state.wb.sheets[s_idx].name.clone();
                            let sheet_cnt = state.wb.sheets.len();
                            let scope_labels = [
                                format!("Etkin Sayfa ({})", active_name),
                                format!("Tüm Çalışma Kitabı ({} sayfa)", sheet_cnt),
                                format!("Seçili Hücreler ({})", sel_ref),
                                "Seçili Çalışma Sayfaları...".to_string(),
                            ];
                            ui.label(
                                RichText::new("Ne Yazdırılacak:")
                                    .font(bold_font(10.5))
                                    .color(pal.text_muted),
                            );
                            ui.add_space(2.0);
                            egui::ComboBox::from_id_salt("anvilgrid_print_scope")
                                .width(332.0)
                                .selected_text(&scope_labels[state.print_dialog.scope_idx.min(3) as usize])
                                .show_ui(ui, |ui| {
                                    for (i, lbl) in scope_labels.iter().enumerate() {
                                        if ui
                                            .selectable_label(state.print_dialog.scope_idx == i as u8, lbl)
                                            .clicked()
                                        {
                                            state.print_dialog.scope_idx = i as u8;
                                            state.print_dialog.preview_page = 0;
                                            state.print_dialog.page_range_mode = 0;
                                            state.print_dialog.page_range_text.clear();
                                        }
                                    }
                                });

                            // Çoklu Çalışma Sayfası (Sekme) Seçici
                            if state.print_dialog.scope_idx == 3 {
                                ui.add_space(4.0);
                                egui::Frame::new()
                                    .fill(pal.input_bg)
                                    .stroke(egui::Stroke::new(1.0_f32, pal.ribbon_border))
                                    .corner_radius(egui::CornerRadius::same(6))
                                    .inner_margin(egui::Margin::symmetric(8, 6))
                                    .show(ui, |ui| {
                                        ui.set_width(316.0);
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new("Dahil Edilecek Sekmeler:")
                                                    .font(bold_font(10.3))
                                                    .color(pal.text_muted),
                                            );
                                            if ui.small_button("Tümü").clicked() {
                                                for f in &mut state.print_dialog.selected_sheet_flags {
                                                    *f = true;
                                                }
                                            }
                                            if ui.small_button("Sadece Aktif").clicked() {
                                                for (i, f) in state
                                                    .print_dialog
                                                    .selected_sheet_flags
                                                    .iter_mut()
                                                    .enumerate()
                                                {
                                                    *f = i == s_idx;
                                                }
                                            }
                                        });
                                        ui.horizontal_wrapped(|ui| {
                                            for (i, sh) in state.wb.sheets.iter().enumerate() {
                                                if let Some(flag) =
                                                    state.print_dialog.selected_sheet_flags.get_mut(i)
                                                {
                                                    if ui.checkbox(flag, &sh.name).changed() {
                                                        state.print_dialog.preview_page = 0;
                                                        state.print_dialog.page_range_mode = 0;
                                                        state.print_dialog.page_range_text.clear();
                                                    }
                                                }
                                            }
                                        });
                                        if no_sheets_checked {
                                            ui.label(
                                                RichText::new("En az bir çalışma sayfası seçmelisiniz.")
                                                    .font(crate::theme::regular_font(10.0))
                                                    .color(Color32::from_rgb(220, 68, 68)),
                                            );
                                        }
                                    });
                            }

                            // Yalnızca Seçim modunda değilken ve özel Yazdırma Alanı tanımlıysa rozet göster
                            if state.print_dialog.scope_idx != 2 {
                                if let Some((pr0, pc0, pr1, pc1)) =
                                    state.wb.sheets[edit_sheet_idx].effective_print_area()
                                {
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "Aktif Yazdırma Alanı: {}{}:{}{}",
                                                col_index_to_letters(pc0),
                                                pr0 + 1,
                                                col_index_to_letters(pc1),
                                                pr1 + 1
                                            ))
                                            .font(crate::theme::regular_font(10.2))
                                            .color(pal.excel_green_bright),
                                        );
                                        if ui.small_button("Kaldır").clicked() {
                                            state.wb.sheets[edit_sheet_idx].set_print_area(None);
                                            state.wb.dirty = true;
                                        }
                                    });
                                }
                            }

                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("Baskı Sayfaları:")
                                    .font(bold_font(10.5))
                                    .color(pal.text_muted),
                            );
                            ui.add_space(2.0);
                            ui.horizontal(|ui| {
                                if print_pill_btn(
                                    ui,
                                    &pal,
                                    "Tüm Sayfalar",
                                    state.print_dialog.page_range_mode == 0,
                                )
                                .clicked()
                                {
                                    state.print_dialog.page_range_mode = 0;
                                }
                                if print_pill_btn(
                                    ui,
                                    &pal,
                                    "Geçerli Sayfa",
                                    state.print_dialog.page_range_mode == 1,
                                )
                                .clicked()
                                {
                                    state.print_dialog.page_range_mode = 1;
                                }
                                if print_pill_btn(
                                    ui,
                                    &pal,
                                    "Özel / Seç",
                                    state.print_dialog.page_range_mode == 2,
                                )
                                .clicked()
                                {
                                    state.print_dialog.page_range_mode = 2;
                                    if state.print_dialog.page_range_text.trim().is_empty() {
                                        state.print_dialog.page_range_text = if total_pages > 1 {
                                            format!("1-{}", total_pages)
                                        } else {
                                            "1".to_string()
                                        };
                                    }
                                }
                            });

                            if state.print_dialog.page_range_mode == 2 {
                                ui.add_space(4.0);
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.print_dialog.page_range_text)
                                        .desired_width(332.0)
                                        .hint_text(format!("Ör: 1, 3, 5-{} (veya sağdan sayfa tıklayın)", total_pages)),
                                );
                                match &custom_parse {
                                    Some(Ok(v)) => {
                                        ui.label(
                                            RichText::new(format!(
                                                "Yazdırılacak ({} sayfa): {}",
                                                v.len(),
                                                anvilgrid_io::html_export::format_page_selection(v)
                                            ))
                                            .font(crate::theme::regular_font(10.2))
                                            .color(pal.excel_green_bright),
                                        );
                                    }
                                    Some(Err(err)) => {
                                        ui.label(
                                            RichText::new(err)
                                                .font(crate::theme::regular_font(10.2))
                                                .color(Color32::from_rgb(220, 68, 68)),
                                        );
                                    }
                                    None => {}
                                }
                            } else {
                                let info = if state.print_dialog.page_range_mode == 1 {
                                    format!(
                                        "Yalnızca geçerli sayfa ({} / {}) yazdırılacak.",
                                        state.print_dialog.preview_page + 1,
                                        total_pages
                                    )
                                } else {
                                    format!("Toplam {} baskı sayfası yazdırılacak.", total_pages)
                                };
                                ui.label(
                                    RichText::new(info)
                                        .font(crate::theme::regular_font(10.2))
                                        .color(pal.text_muted),
                                );
                            }

                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(6.0);

                            // ── 3. SAYFA DÜZENİ VE ÖLÇEKLENDİRME (Önizlenen çalışma sayfasına uygulanır!) ──
                            let layout_hdr = if edit_sheet_idx != s_idx {
                                format!("Sayfa Düzeni ({})", state.wb.sheets[edit_sheet_idx].name)
                            } else {
                                "Sayfa Düzeni ve Ölçek".to_string()
                            };
                            ui.label(
                                RichText::new(layout_hdr)
                                    .font(bold_font(12.2))
                                    .color(pal.excel_green_bright),
                            );
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Yönlendirme:").font(bold_font(10.8)));
                                let land = state.wb.sheets[edit_sheet_idx].page_setup.landscape;
                                if print_pill_btn(ui, &pal, "Dikey", !land).clicked() {
                                    state.wb.sheets[edit_sheet_idx].page_setup.landscape = false;
                                    state.print_dialog.page_range_mode = 0;
                                    state.print_dialog.page_range_text.clear();
                                    state.wb.dirty = true;
                                }
                                if print_pill_btn(ui, &pal, "Yatay", land).clicked() {
                                    state.wb.sheets[edit_sheet_idx].page_setup.landscape = true;
                                    state.print_dialog.page_range_mode = 0;
                                    state.print_dialog.page_range_text.clear();
                                    state.wb.dirty = true;
                                }
                            });

                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                let cur_paper = state.wb.sheets[edit_sheet_idx].page_setup.paper_size;
                                egui::ComboBox::from_id_salt("anvilgrid_print_paper")
                                    .width(332.0)
                                    .selected_text(format!("Kağıt Boyutu: {}", cur_paper.label()))
                                    .show_ui(ui, |ui| {
                                        for ps in [
                                            anvilgrid_core::PaperSize::A4,
                                            anvilgrid_core::PaperSize::A3,
                                            anvilgrid_core::PaperSize::Letter,
                                        ] {
                                            if ui.selectable_label(cur_paper == ps, ps.label()).clicked() {
                                                state.wb.sheets[edit_sheet_idx].page_setup.paper_size = ps;
                                                state.print_dialog.page_range_mode = 0;
                                                state.print_dialog.page_range_text.clear();
                                                state.wb.dirty = true;
                                            }
                                        }
                                    });
                            });

                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("Kenar Boşlukları (Görsel Önizlemeli & Manuel mm):")
                                    .font(bold_font(10.5))
                                    .color(pal.text_muted),
                            );
                            ui.add_space(3.0);
                            let cur_margin = state.wb.sheets[edit_sheet_idx].page_setup.margin_preset;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(5.0, 4.0);
                                for (preset, lbl, sub, pad_px) in [
                                    (anvilgrid_core::MarginPreset::Normal, "Normal", "19/18 mm", 5.0_f32),
                                    (anvilgrid_core::MarginPreset::Narrow, "Dar", "10/8 mm", 2.5_f32),
                                    (anvilgrid_core::MarginPreset::Wide, "Geniş", "25/25 mm", 8.0_f32),
                                    (anvilgrid_core::MarginPreset::Custom, "Özel", "Manuel", 5.5_f32),
                                ] {
                                    let active = cur_margin == preset;
                                    let (card_r, resp) = ui.allocate_exact_size(
                                        egui::vec2(79.0, 56.0),
                                        egui::Sense::click(),
                                    );
                                    if resp.hovered() {
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                    }
                                    let fill = if active {
                                        pal.btn_active_bg
                                    } else if resp.hovered() {
                                        pal.btn_hover_bg
                                    } else {
                                        pal.input_bg
                                    };
                                    ui.painter().rect_filled(card_r, egui::CornerRadius::same(6), fill);
                                    ui.painter().rect_stroke(
                                        card_r,
                                        egui::CornerRadius::same(6),
                                        egui::Stroke::new(
                                            if active { 1.6_f32 } else { 1.0_f32 },
                                            if active { pal.excel_green_bright } else { pal.ribbon_border },
                                        ),
                                        egui::StrokeKind::Inside,
                                    );
                                    // Mini kağıt simgesi + görsel kenar boşluğu bantları
                                    let page_icon = egui::Rect::from_min_size(
                                        egui::pos2(card_r.center().x - 11.0, card_r.min.y + 5.0),
                                        egui::vec2(22.0, 26.0),
                                    );
                                    ui.painter().rect_filled(page_icon, 2.0, Color32::WHITE);
                                    ui.painter().rect_stroke(
                                        page_icon,
                                        2.0,
                                        egui::Stroke::new(0.9_f32, Color32::from_rgb(148, 163, 184)),
                                        egui::StrokeKind::Inside,
                                    );
                                    let band_col = if active {
                                        Color32::from_rgba_unmultiplied(16, 124, 65, 55)
                                    } else {
                                        Color32::from_rgba_unmultiplied(100, 116, 139, 45)
                                    };
                                    let inner_icon = page_icon.shrink(pad_px.min(8.0));
                                    // Kenar boşluğu şeritleri (üst, alt, sol, sağ)
                                    ui.painter().rect_filled(
                                        egui::Rect::from_min_max(page_icon.min, egui::pos2(page_icon.max.x, inner_icon.min.y)),
                                        0.0,
                                        band_col,
                                    );
                                    ui.painter().rect_filled(
                                        egui::Rect::from_min_max(egui::pos2(page_icon.min.x, inner_icon.max.y), page_icon.max),
                                        0.0,
                                        band_col,
                                    );
                                    ui.painter().rect_filled(
                                        egui::Rect::from_min_max(egui::pos2(page_icon.min.x, inner_icon.min.y), egui::pos2(inner_icon.min.x, inner_icon.max.y)),
                                        0.0,
                                        band_col,
                                    );
                                    ui.painter().rect_filled(
                                        egui::Rect::from_min_max(egui::pos2(inner_icon.max.x, inner_icon.min.y), egui::pos2(page_icon.max.x, inner_icon.max.y)),
                                        0.0,
                                        band_col,
                                    );
                                    // İç içerik çizgileri
                                    let line_col = if active { pal.excel_green } else { Color32::from_rgb(120, 132, 148) };
                                    for li in 0..3 {
                                        let ly = inner_icon.min.y + 2.5 + li as f32 * 3.0;
                                        if ly < inner_icon.max.y - 1.0 {
                                            ui.painter().line_segment(
                                                [egui::pos2(inner_icon.min.x + 1.0, ly), egui::pos2(inner_icon.max.x - 1.0, ly)],
                                                egui::Stroke::new(0.8_f32, line_col),
                                            );
                                        }
                                    }
                                    ui.painter().text(
                                        egui::pos2(card_r.center().x, card_r.min.y + 39.0),
                                        egui::Align2::CENTER_CENTER,
                                        lbl,
                                        bold_font(9.8),
                                        if active { pal.excel_green_bright } else { pal.text_primary },
                                    );
                                    ui.painter().text(
                                        egui::pos2(card_r.center().x, card_r.min.y + 50.0),
                                        egui::Align2::CENTER_CENTER,
                                        sub,
                                        crate::theme::regular_font(8.6),
                                        pal.text_muted,
                                    );
                                    if resp.clicked() {
                                        state.wb.sheets[edit_sheet_idx]
                                            .page_setup
                                            .apply_margin_preset(preset);
                                        state.print_dialog.page_range_mode = 0;
                                        state.print_dialog.page_range_text.clear();
                                        state.wb.dirty = true;
                                    }
                                }
                            });

                            // 4 Manuel Kenar Boşluğu (mm) — doğrudan düzenlenebilir, değiştirince Özel moduna geçer!
                            ui.add_space(4.0);
                            egui::Frame::new()
                                .fill(pal.grid_bg)
                                .stroke(egui::Stroke::new(1.0_f32, pal.ribbon_border))
                                .corner_radius(egui::CornerRadius::same(6))
                                .inner_margin(egui::Margin::symmetric(8, 5))
                                .show(ui, |ui| {
                                    let ps_mut = &mut state.wb.sheets[edit_sheet_idx].page_setup;
                                    let mut manual_changed = false;
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing = egui::vec2(5.0, 2.0);
                                        ui.label(RichText::new("Üst:").font(bold_font(10.0)));
                                        manual_changed |= ui
                                            .add(
                                                egui::DragValue::new(&mut ps_mut.margin_top_mm)
                                                    .range(0..=60)
                                                    .suffix(" mm"),
                                            )
                                            .changed();
                                        ui.add_space(4.0);
                                        ui.label(RichText::new("Alt:").font(bold_font(10.0)));
                                        manual_changed |= ui
                                            .add(
                                                egui::DragValue::new(&mut ps_mut.margin_bottom_mm)
                                                    .range(0..=60)
                                                    .suffix(" mm"),
                                            )
                                            .changed();
                                    });
                                    ui.add_space(2.0);
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing = egui::vec2(5.0, 2.0);
                                        ui.label(RichText::new("Sol:").font(bold_font(10.0)));
                                        manual_changed |= ui
                                            .add(
                                                egui::DragValue::new(&mut ps_mut.margin_left_mm)
                                                    .range(0..=60)
                                                    .suffix(" mm"),
                                            )
                                            .changed();
                                        ui.add_space(4.0);
                                        ui.label(RichText::new("Sağ:").font(bold_font(10.0)));
                                        manual_changed |= ui
                                            .add(
                                                egui::DragValue::new(&mut ps_mut.margin_right_mm)
                                                    .range(0..=60)
                                                    .suffix(" mm"),
                                            )
                                            .changed();
                                    });
                                    if manual_changed {
                                        ps_mut.margin_preset = anvilgrid_core::MarginPreset::Custom;
                                        state.print_dialog.page_range_mode = 0;
                                        state.print_dialog.page_range_text.clear();
                                        state.wb.dirty = true;
                                    }
                                });

                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("Ölçeklendirme (Sığdırma):")
                                    .font(bold_font(10.5))
                                    .color(pal.text_muted),
                            );
                            ui.add_space(2.0);
                            let scale_labels = [
                                "Gerçek Boyut (%100 — Sütunlara Böl)",
                                "Tüm Sütunları Tek Sayfaya Sığdır",
                                "Tüm Sayfayı Tek Kağıda Sığdır (1 Sayfa)",
                            ];
                            egui::ComboBox::from_id_salt("anvilgrid_print_scaling")
                                .width(332.0)
                                .selected_text(scale_labels[state.print_dialog.scaling_idx.min(2) as usize])
                                .show_ui(ui, |ui| {
                                    for (i, lbl) in scale_labels.iter().enumerate() {
                                        if ui
                                            .selectable_label(state.print_dialog.scaling_idx == i as u8, *lbl)
                                            .clicked()
                                        {
                                            state.print_dialog.scaling_idx = i as u8;
                                            state.print_dialog.preview_page = 0;
                                            state.print_dialog.page_range_mode = 0;
                                            state.print_dialog.page_range_text.clear();
                                            state.wb.sheets[edit_sheet_idx].page_setup.fit_to_width = i != 0;
                                            state.wb.dirty = true;
                                        }
                                    }
                                });

                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(6.0);

                            // ── 4. GÖRÜNÜM VE BAŞLIK SEÇENEKLERİ ──
                            ui.label(
                                RichText::new("Görünüm ve Başlıklar")
                                    .font(bold_font(12.2))
                                    .color(pal.excel_green_bright),
                            );
                            ui.add_space(4.0);
                            let mut gl = state.wb.sheets[edit_sheet_idx].page_setup.print_gridlines;
                            if ui
                                .checkbox(&mut gl, "Kılavuz çizgilerini (hücre sınırlarını) yazdır")
                                .on_hover_text("Kağıtta açık gri hücre sınır çizgilerinin görünmesini sağlar.")
                                .changed()
                            {
                                state.wb.sheets[edit_sheet_idx].page_setup.print_gridlines = gl;
                                state.wb.dirty = true;
                            }
                            ui.checkbox(
                                &mut state.print_dialog.print_headers,
                                "Satır ve sütun başlıklarını (A, B, 1, 2) göster",
                            )
                            .on_hover_text("Her sayfanın üstüne A-B-C, soluna 1-2-3 başlık şeridi ekler.");
                            ui.checkbox(
                                &mut state.print_dialog.repeat_header_row,
                                "1. satırı her sayfada başlık olarak yinele",
                            )
                            .on_hover_text("Çok sayfalı tablolarda tablonun ilk satırını 2. ve sonraki sayfalarda otomatik tekrarlar.");
                            ui.checkbox(
                                &mut state.print_dialog.visible_only,
                                "Gizli ve filtrelenmiş satırları atla",
                            )
                            .on_hover_text("Aktif filtre veya gizleme ile saklanan satırları kağıda basmaz.");
                            ui.checkbox(
                                &mut state.print_dialog.black_and_white,
                                "Siyah-beyaz (gri tonlama) yazdır",
                            )
                            .on_hover_text("Renkli hücre dolgularını ve yazı renklerini mürekkep tasarrufu için gri tonlamaya çevirir.");

                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Üstbilgi:").font(bold_font(10.5)));
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.print_dialog.header_text)
                                        .desired_width(268.0)
                                        .hint_text("Sayfa üst sağında görünecek metin..."),
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Altbilgi: ").font(bold_font(10.5)));
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.print_dialog.footer_text)
                                        .desired_width(268.0)
                                        .hint_text("Sayfa alt ortasında görünecek metin..."),
                                );
                            });
                        });

                    ui.add_space(6.0);
                    if let Some(pdf_path) = state.last_exported_pdf_path.clone() {
                        let pdf_name = pdf_path
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("rapor.pdf")
                            .to_string();
                        egui::Frame::new()
                            .fill(pal.btn_active_bg)
                            .stroke(egui::Stroke::new(1.0_f32, pal.excel_green_bright))
                            .corner_radius(egui::CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(8, 5))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!("Son PDF: {}", pdf_name))
                                                .font(bold_font(10.5))
                                                .color(pal.excel_green_bright),
                                        )
                                        .truncate(),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if fluent_primary_btn(ui, &pal, "AnvilPress'te Aç").clicked() {
                                                match crate::state::open_in_anvilpress(&pdf_path) {
                                                    Ok(msg) => state.status_message = msg,
                                                    Err(err) => state.status_message = err,
                                                }
                                            }
                                        },
                                    );
                                });
                            });
                        ui.add_space(4.0);
                    }
                    ui.separator();
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.set_width(left_w);
                        ui.add_enabled_ui(can_print, |ui| {
                            if fluent_primary_btn(ui, &pal, "Yazdır").clicked() {
                                state.execute_print_now();
                                state.print_dialog.open = false;
                            }
                            if fluent_secondary_btn(ui, &pal, "PDF Kaydet").clicked() {
                                state.export_pdf_report_dialog(true);
                            }
                        });
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.set_width(left_w);
                        ui.add_enabled_ui(can_print, |ui| {
                            if fluent_secondary_btn(ui, &pal, "HTML Kaydet").clicked() {
                                state.print_dialog.open = false;
                                state.export_html_report_dialog(true);
                            }
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if fluent_secondary_btn(ui, &pal, "Kapat").clicked() {
                                state.print_dialog.open = false;
                            }
                        });
                    });
                });

                ui.add_space(10.0);

                // ── SAĞ SÜTUN: Gerçek Dikey / Yatay Kağıt Canlı Baskı Önizlemesi ──
                // KRİTİK: `horizontal_top` içinde `Frame::show` yatay yerleşimi miras alır;
                // içini mutlaka `ui.vertical(...)` ile sarmalayarak başlık + kağıt + çoklu sayfa çubuğunu dikey diz!
                egui::Frame::new()
                    .fill(if pal.dark {
                        pal.grid_bg
                    } else {
                        Color32::from_rgb(226, 232, 240)
                    })
                    .stroke(egui::Stroke::new(1.0_f32, pal.ribbon_border))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_min_size(egui::vec2(stage_w, stage_h));
                            ui.set_max_size(egui::vec2(stage_w, stage_h));
                            draw_excel_live_print_preview(
                                ui,
                                &pal,
                                state,
                                &selected_pages,
                                stage_w,
                                stage_h,
                            );
                        });
                    });
            });
        });

    if !open {
        state.print_dialog.open = false;
    }
}

/// UI/UX Pro Max kompakt segment / sayfa seçici hap düğmesi (AnvilGrid Excel Yeşili aksanlı).
fn print_pill_btn(
    ui: &mut egui::Ui,
    pal: &crate::theme::ExcelPalette,
    label: &str,
    active: bool,
) -> egui::Response {
    let w = (label.chars().count() as f32 * 6.8 + 18.0).max(52.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 24.0), egui::Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let fill = if active {
        pal.solid_accent_bg()
    } else if resp.hovered() {
        pal.btn_hover_bg
    } else {
        pal.input_bg
    };
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::same(5), fill);
    ui.painter().rect_stroke(
        rect,
        egui::CornerRadius::same(5),
        egui::Stroke::new(
            1.0_f32,
            if active {
                pal.excel_green_bright
            } else {
                pal.ribbon_border
            },
        ),
        egui::StrokeKind::Inside,
    );
    let fg = if active {
        Color32::WHITE
    } else {
        pal.text_primary
    };
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        bold_font(10.6),
        fg,
    );
    resp
}

/// Sayfa numarasını çoklu seçim kümesine ekler/çıkarır ve `page_range_text` metnini günceller.
fn toggle_print_page_in_selection(
    state: &mut AppState,
    page_num: usize,
    total_pages: usize,
    current_selected: &[usize],
    exclusive_start_from_all: bool,
) {
    let mut set: std::collections::BTreeSet<usize> = current_selected.iter().copied().collect();
    if state.print_dialog.page_range_mode == 0 && exclusive_start_from_all {
        set.clear();
        set.insert(page_num);
    } else if set.contains(&page_num) {
        if set.len() > 1 {
            set.remove(&page_num);
        }
    } else {
        set.insert(page_num);
    }
    let list: Vec<usize> = set.into_iter().collect();
    if list.len() == total_pages {
        state.print_dialog.page_range_mode = 0;
        state.print_dialog.page_range_text.clear();
    } else {
        state.print_dialog.page_range_mode = 2;
        state.print_dialog.page_range_text = anvilgrid_io::html_export::format_page_selection(&list);
    }
}

/// Gerçek kağıt boyutuna ve yönlendirmesine göre tam ortalanmış canlı tablo baskı önizlemesi
/// + etkileşimli çoklu sayfa seçici çubuğu çizer.
fn draw_excel_live_print_preview(
    ui: &mut egui::Ui,
    pal: &crate::theme::ExcelPalette,
    state: &mut AppState,
    selected_pages: &[usize],
    stage_w: f32,
    stage_h: f32,
) {
    let cur_preview_page = state.print_dialog.preview_page;
    let (total_pages, multi_sheet, plan) = {
        let pages = state.cached_print_pages();
        let tp = pages.len().max(1);
        let ci = cur_preview_page.min(tp - 1);
        let ms = pages
            .iter()
            .map(|p| p.sheet_idx)
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            > 1;
        (tp, ms, pages[ci].clone())
    };
    let cur_idx = state.print_dialog.preview_page.min(total_pages - 1);
    state.print_dialog.preview_page = cur_idx;
    let plan = &plan;
    let page_num = plan.global_page_num;
    let sheet_idx = plan.sheet_idx;
    let ps = state.wb.sheets[sheet_idx].page_setup.clone();
    let landscape = ps.landscape;
    let is_selected = selected_pages.contains(&page_num);

    // 1. Üst Önizleme Başlık Çubuğu (dinamik genişlik; uzun sayfa adları kırpılır)
    ui.horizontal(|ui| {
        ui.set_width(stage_w);
        let short_name: String = if plan.sheet_name.chars().count() > 16 {
            format!("{}…", plan.sheet_name.chars().take(15).collect::<String>())
        } else {
            plan.sheet_name.clone()
        };
        ui.label(
            RichText::new(format!(
                "Baskı Önizleme — {} ({} {})",
                short_name,
                ps.paper_size.label(),
                if landscape { "Yatay" } else { "Dikey" }
            ))
            .font(bold_font(11.2))
            .color(pal.text_primary),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // Geçerli sayfayı yazdırma kapsamına dahil et / çıkar hapı
            let inc_lbl = if is_selected { "Seçili" } else { "Atla" };
            let (tr, tresp) = ui.allocate_exact_size(egui::vec2(52.0, 22.0), egui::Sense::click());
            if tresp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let tfill = if is_selected {
                pal.solid_accent_bg()
            } else {
                pal.input_bg
            };
            ui.painter()
                .rect_filled(tr, egui::CornerRadius::same(11), tfill);
            ui.painter().rect_stroke(
                tr,
                egui::CornerRadius::same(11),
                egui::Stroke::new(
                    1.0_f32,
                    if is_selected {
                        pal.excel_green_bright
                    } else {
                        pal.ribbon_border
                    },
                ),
                egui::StrokeKind::Inside,
            );
            ui.painter().text(
                tr.center(),
                egui::Align2::CENTER_CENTER,
                inc_lbl,
                bold_font(9.8),
                if is_selected {
                    Color32::WHITE
                } else {
                    pal.text_muted
                },
            );
            if tresp
                .on_hover_text("Bu sayfayı yazdırma listesine ekle / çıkar")
                .clicked()
            {
                toggle_print_page_in_selection(state, page_num, total_pages, selected_pages, false);
            }

            ui.add_space(4.0);
            if ui
                .add_enabled(cur_idx + 1 < total_pages, egui::Button::new(">").small())
                .clicked()
            {
                state.print_dialog.preview_page = cur_idx + 1;
            }
            ui.label(
                RichText::new(format!("Sayfa {} / {}", page_num, total_pages))
                    .font(bold_font(10.5))
                    .color(pal.text_muted),
            );
            if ui
                .add_enabled(cur_idx > 0, egui::Button::new("<").small())
                .clicked()
            {
                state.print_dialog.preview_page = cur_idx - 1;
            }
        });
    });

    ui.add_space(8.0);

    // 2. Ortalanmış Kağıt Önizleme Sahnesi (dinamik boyutlu, sıfır taşma!)
    let paper_stage_h = (stage_h - 58.0).max(200.0);
    let (stage_rect, _) =
        ui.allocate_exact_size(egui::vec2(stage_w, paper_stage_h), egui::Sense::hover());

    // Gerçek kağıt en-boy oranı (A4 210:297, A3 297:420, Letter 215.9:279.4)
    let (raw_w, raw_h) = match ps.paper_size {
        anvilgrid_core::PaperSize::Letter => (215.9_f32, 279.4_f32),
        anvilgrid_core::PaperSize::A3 => (297.0_f32, 420.0_f32),
        anvilgrid_core::PaperSize::A4 => (210.0_f32, 297.0_f32),
    };
    let (aspect_w, aspect_h) = if landscape {
        (raw_h, raw_w)
    } else {
        (raw_w, raw_h)
    };
    let max_pw = (stage_w - 28.0).max(120.0);
    let max_ph = (paper_stage_h - 24.0).max(120.0);
    let scale_fit = (max_pw / aspect_w).min(max_ph / aspect_h);
    let paper_w = (aspect_w * scale_fit).round();
    let paper_h = (aspect_h * scale_fit).round();
    let paper_rect = egui::Rect::from_center_size(stage_rect.center(), egui::vec2(paper_w, paper_h));

    // Telemetri: testler kağıdın sahne içine tam oturduğunu ve ortalandığını doğrular!
    state.print_dialog.last_stage_rect = Some(stage_rect);
    state.print_dialog.last_paper_rect = Some(paper_rect);

    let painter = ui.painter();

    // Yumuşak kağıt gölgesi + bembeyaz sayfa
    painter.rect_filled(
        paper_rect.translate(egui::vec2(3.0, 5.0)),
        egui::CornerRadius::same(2),
        Color32::from_black_alpha(65),
    );
    painter.rect_filled(paper_rect, egui::CornerRadius::same(2), Color32::WHITE);
    painter.rect_stroke(
        paper_rect,
        egui::CornerRadius::same(2),
        egui::Stroke::new(
            1.2_f32,
            if is_selected {
                Color32::from_rgb(186, 196, 208)
            } else {
                Color32::from_rgb(200, 120, 120)
            },
        ),
        egui::StrokeKind::Inside,
    );

    let (mt_mm, mb_mm, ml_mm, mr_mm) = ps.effective_margins_mm();
    let pad_top = (mt_mm * scale_fit).clamp(4.0, paper_h * 0.36);
    let pad_bot = (mb_mm * scale_fit).clamp(4.0, paper_h * 0.36);
    let pad_left = (ml_mm * scale_fit).clamp(4.0, paper_w * 0.36);
    let pad_right = (mr_mm * scale_fit).clamp(4.0, paper_w * 0.36);
    let inner = egui::Rect::from_min_max(
        egui::pos2(paper_rect.min.x + pad_left, paper_rect.min.y + pad_top),
        egui::pos2(paper_rect.max.x - pad_right, paper_rect.max.y - pad_bot),
    );
    if ps.margin_preset == anvilgrid_core::MarginPreset::Custom {
        painter.rect_stroke(
            inner,
            0.0,
            egui::Stroke::new(0.8_f32, Color32::from_rgba_unmultiplied(16, 124, 65, 95)),
            egui::StrokeKind::Outside,
        );
    }

    // Üstbilgi & Altbilgi (yalnızca tanımlıysa, kağıt ve görünüm içine kırpılmış!)
    let inner_clip = inner.intersect(ui.clip_rect());
    let inner_painter = painter.with_clip_rect(inner_clip);
    let mut grid_top = inner.min.y;
    if !state.print_dialog.header_text.trim().is_empty() {
        inner_painter.text(
            egui::pos2(inner.max.x, inner.min.y + 3.0),
            egui::Align2::RIGHT_TOP,
            state.print_dialog.header_text.trim(),
            crate::theme::regular_font(7.5),
            Color32::from_rgb(90, 100, 114),
        );
        grid_top += 13.0;
    }
    if multi_sheet {
        inner_painter.text(
            egui::pos2(inner.min.x, grid_top + 1.0),
            egui::Align2::LEFT_TOP,
            format!("{} (Sayfa {} / {})", plan.sheet_name, plan.page_in_sheet, plan.total_in_sheet),
            bold_font(7.5),
            Color32::from_rgb(4, 120, 87),
        );
        grid_top += 12.0;
    }
    let grid_bottom = if !state.print_dialog.footer_text.trim().is_empty() || total_pages > 1 {
        let ftr = match (state.print_dialog.footer_text.trim().is_empty(), total_pages > 1) {
            (false, true) => format!("{} — Sayfa {} / {}", state.print_dialog.footer_text.trim(), page_num, total_pages),
            (false, false) => state.print_dialog.footer_text.trim().to_string(),
            (true, true) => format!("Sayfa {} / {}", page_num, total_pages),
            (true, false) => String::new(),
        };
        inner_painter.text(
            egui::pos2(inner.center().x, inner.max.y - 2.0),
            egui::Align2::CENTER_BOTTOM,
            ftr,
            crate::theme::regular_font(7.2),
            Color32::from_rgb(100, 112, 126),
        );
        inner.max.y - 13.0
    } else {
        inner.max.y
    };

    let show_hdrs = state.print_dialog.print_headers;
    let vis_cols = &plan.vis_cols;
    // Ölçeklendirmeye göre tüm sütunları veya %100 doğal sütunları birebir göster!
    let display_cols = vis_cols.len().min(20).max(1);
    let hdr_col_w = if show_hdrs { 20.0 } else { 0.0 };
    let cell_w = ((inner.width() - hdr_col_w) / display_cols as f32).max(10.0);
    let fit_all_one_page = state.print_dialog.scaling_idx == 2;
    let max_preview_rows = if plan.phys_rows.is_empty() {
        if landscape { 12 } else { 18 }
    } else if fit_all_one_page {
        plan.phys_rows.len().min(60)
    } else {
        plan.phys_rows.len().min(60)
    };
    let min_rh = if fit_all_one_page { 4.5_f32 } else { 7.5_f32 };
    let row_h = ((grid_bottom - grid_top)
        / (max_preview_rows + if show_hdrs { 1 } else { 0 }) as f32)
        .clamp(min_rh, 16.0);
    let cell_font_sz = (row_h * 0.56).clamp(5.0, 7.6);
    let grid_stroke = if ps.print_gridlines {
        egui::Stroke::new(0.5_f32, Color32::from_rgb(208, 214, 222))
    } else {
        egui::Stroke::NONE
    };
    let bw = state.print_dialog.black_and_white;
    let mut y = grid_top;

    // A, B, C sütun başlıkları (etkinse)
    if show_hdrs {
        let corner = egui::Rect::from_min_size(egui::pos2(inner.min.x, y), egui::vec2(hdr_col_w, row_h));
        inner_painter.rect_filled(corner, 0.0, Color32::from_rgb(238, 242, 246));
        inner_painter.rect_stroke(
            corner,
            0.0,
            egui::Stroke::new(0.5_f32, Color32::from_rgb(190, 198, 208)),
            egui::StrokeKind::Inside,
        );
        for ci in 0..display_cols {
            let x = inner.min.x + hdr_col_w + ci as f32 * cell_w;
            let hr = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(cell_w, row_h));
            inner_painter.rect_filled(hr, 0.0, Color32::from_rgb(238, 242, 246));
            inner_painter.rect_stroke(
                hr,
                0.0,
                egui::Stroke::new(0.5_f32, Color32::from_rgb(190, 198, 208)),
                egui::StrokeKind::Inside,
            );
            inner_painter.text(
                hr.center(),
                egui::Align2::CENTER_CENTER,
                col_index_to_letters(vis_cols[ci]),
                bold_font(6.8),
                Color32::from_rgb(51, 65, 85),
            );
        }
        y += row_h;
    }

    // Veri satırları (birleştirilmiş hücreler, koşullu biçimlendirme, kenarlık ve hizalama dahil!)
    if plan.phys_rows.is_empty() {
        if ps.print_gridlines {
            for ri in 0..max_preview_rows {
                if y + row_h > grid_bottom + 0.5 {
                    break;
                }
                if show_hdrs {
                    let rhr = egui::Rect::from_min_size(
                        egui::pos2(inner.min.x, y),
                        egui::vec2(hdr_col_w, row_h),
                    );
                    inner_painter.rect_filled(rhr, 0.0, Color32::from_rgb(238, 242, 246));
                    inner_painter.rect_stroke(
                        rhr,
                        0.0,
                        egui::Stroke::new(0.5_f32, Color32::from_rgb(190, 198, 208)),
                        egui::StrokeKind::Inside,
                    );
                    inner_painter.text(
                        rhr.center(),
                        egui::Align2::CENTER_CENTER,
                        format!("{}", ri + 1),
                        crate::theme::regular_font(6.6),
                        Color32::from_rgb(71, 85, 105),
                    );
                }
                for ci in 0..display_cols {
                    let cr = egui::Rect::from_min_size(
                        egui::pos2(inner.min.x + hdr_col_w + ci as f32 * cell_w, y),
                        egui::vec2(cell_w, row_h),
                    );
                    inner_painter.rect_stroke(cr, 0.0, grid_stroke, egui::StrokeKind::Inside);
                }
                y += row_h;
            }
        }
    } else {
        let cf_cache = state.get_or_build_cf_cache(sheet_idx);
        let sheet = &state.wb.sheets[sheet_idx];
        let rows_slice = &plan.phys_rows[..plan.phys_rows.len().min(max_preview_rows)];
        let visible_rows_fit = ((grid_bottom - y) / row_h).floor().max(1.0) as usize;
        let rows_count = rows_slice.len().min(visible_rows_fit);
        let mut rendered_skip: std::collections::HashSet<(usize, usize)> =
            std::collections::HashSet::new();
        let mut buf = String::with_capacity(32);

        for r_pos in 0..rows_count {
            let pr = rows_slice[r_pos];
            if show_hdrs {
                let rhr = egui::Rect::from_min_size(
                    egui::pos2(inner.min.x, y),
                    egui::vec2(hdr_col_w, row_h),
                );
                inner_painter.rect_filled(rhr, 0.0, Color32::from_rgb(238, 242, 246));
                inner_painter.rect_stroke(
                    rhr,
                    0.0,
                    egui::Stroke::new(0.5_f32, Color32::from_rgb(190, 198, 208)),
                    egui::StrokeKind::Inside,
                );
                inner_painter.text(
                    rhr.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("{}", pr + 1),
                    crate::theme::regular_font(6.6),
                    Color32::from_rgb(71, 85, 105),
                );
            }
            for ci in 0..display_cols {
                if rendered_skip.contains(&(r_pos, ci)) {
                    continue;
                }
                let c = vis_cols[ci];
                let mut cs = 1usize;
                let mut rs = 1usize;
                let mut src_r = pr;
                let mut src_c = c;
                if let Some((mr0, mc0, mr1, mc1)) = sheet.find_merge(pr, c) {
                    let mr0 = mr0 as usize;
                    let mc0 = mc0 as usize;
                    let mr1 = mr1 as usize;
                    let mc1 = mc1 as usize;
                    while ci + cs < display_cols {
                        let nc = vis_cols[ci + cs];
                        if nc >= mc0 && nc <= mc1 {
                            cs += 1;
                        } else {
                            break;
                        }
                    }
                    if !(r_pos == 0 && plan.has_repeated_header) {
                        while r_pos + rs < rows_count {
                            let nr = rows_slice[r_pos + rs];
                            if nr >= mr0 && nr <= mr1 {
                                rs += 1;
                            } else {
                                break;
                            }
                        }
                    }
                    for dr in 0..rs {
                        for dc in 0..cs {
                            if dr != 0 || dc != 0 {
                                rendered_skip.insert((r_pos + dr, ci + dc));
                            }
                        }
                    }
                    src_r = mr0;
                    src_c = mc0;
                }
                let cr = egui::Rect::from_min_size(
                    egui::pos2(inner.min.x + hdr_col_w + ci as f32 * cell_w, y),
                    egui::vec2(cell_w * cs as f32, row_h * rs as f32),
                );
                sheet.format_cell_into(src_r, src_c, &state.wb.string_pool, &state.wb.style_table, &mut buf);
                let sid = sheet.get_style_id(src_r, src_c);
                let st = state.wb.style_table.get(sid);
                let mut bg = st.bg_color;
                let mut fg_opt = st.font_color;
                if let Some(cache) = &cf_cache {
                    let num_val = sheet.columns.get(src_c).and_then(|col| col.get_numeric(src_r));
                    let vis = cache.evaluate_cell(sheet, src_r, src_c, num_val, &buf);
                    if vis.bg_color.is_some() {
                        bg = vis.bg_color;
                    }
                    if vis.text_color.is_some() {
                        fg_opt = vis.text_color;
                    }
                }
                if let Some(bgc) = bg {
                    let col = if bw {
                        let g = ((bgc.r as u16 * 3 + bgc.g as u16 * 6 + bgc.b as u16) / 10) as u8;
                        Color32::from_rgb(g.max(228), g.max(228), g.max(228))
                    } else {
                        Color32::from_rgb(bgc.r, bgc.g, bgc.b)
                    };
                    inner_painter.rect_filled(cr, 0.0, col);
                }
                if ps.print_gridlines {
                    inner_painter.rect_stroke(cr, 0.0, grid_stroke, egui::StrokeKind::Inside);
                }
                if st.borders.any() {
                    let bc = if bw {
                        Color32::from_rgb(34, 34, 34)
                    } else {
                        st.borders
                            .color
                            .map(|c| Color32::from_rgb(c.r, c.g, c.b))
                            .unwrap_or(Color32::from_rgb(34, 34, 34))
                    };
                    let bw_px = |l: anvilgrid_core::BorderLine| match l {
                        anvilgrid_core::BorderLine::None => 0.0_f32,
                        anvilgrid_core::BorderLine::Thin => 0.7_f32,
                        anvilgrid_core::BorderLine::Medium => 1.2_f32,
                        anvilgrid_core::BorderLine::Thick | anvilgrid_core::BorderLine::Double => 1.7_f32,
                    };
                    let wt = bw_px(st.borders.top);
                    if wt > 0.0 {
                        inner_painter.line_segment([cr.left_top(), cr.right_top()], egui::Stroke::new(wt, bc));
                    }
                    let wb_l = bw_px(st.borders.bottom);
                    if wb_l > 0.0 {
                        inner_painter.line_segment([cr.left_bottom(), cr.right_bottom()], egui::Stroke::new(wb_l, bc));
                    }
                    let wl = bw_px(st.borders.left);
                    if wl > 0.0 {
                        inner_painter.line_segment([cr.left_top(), cr.left_bottom()], egui::Stroke::new(wl, bc));
                    }
                    let wr = bw_px(st.borders.right);
                    if wr > 0.0 {
                        inner_painter.line_segment([cr.right_top(), cr.right_bottom()], egui::Stroke::new(wr, bc));
                    }
                }
                if !buf.is_empty() {
                    let fg = if bw {
                        Color32::from_rgb(20, 20, 20)
                    } else {
                        fg_opt
                            .map(|fc| Color32::from_rgb(fc.r, fc.g, fc.b))
                            .unwrap_or(Color32::from_rgb(24, 28, 34))
                    };
                    let font = if st.bold {
                        bold_font(cell_font_sz)
                    } else {
                        crate::theme::regular_font(cell_font_sz)
                    };
                    let is_num = sheet
                        .columns
                        .get(src_c)
                        .and_then(|col| col.get_numeric(src_r))
                        .is_some();
                    let (pos, align) = match st.h_align {
                        anvilgrid_core::HAlign::Center => (cr.center(), egui::Align2::CENTER_CENTER),
                        anvilgrid_core::HAlign::Right => {
                            (egui::pos2(cr.max.x - 2.0, cr.center().y), egui::Align2::RIGHT_CENTER)
                        }
                        anvilgrid_core::HAlign::General if is_num => {
                            (egui::pos2(cr.max.x - 2.0, cr.center().y), egui::Align2::RIGHT_CENTER)
                        }
                        _ => (egui::pos2(cr.min.x + 2.0, cr.center().y), egui::Align2::LEFT_CENTER),
                    };
                    let cell_painter = inner_painter.with_clip_rect(cr.shrink(1.0).intersect(inner_clip));
                    let first_line = buf.lines().next().unwrap_or(&buf);
                    cell_painter.text(pos, align, first_line, font, fg);
                }
            }
            y += row_h;
        }
    }

    // Sayfa yazdırma kapsamı dışındaysa sahne üst köşesinde açık rozet göster
    if !is_selected {
        painter.rect_filled(
            paper_rect,
            egui::CornerRadius::same(2),
            Color32::from_rgba_unmultiplied(15, 23, 42, 42),
        );
        let badge = egui::Rect::from_center_size(
            egui::pos2(paper_rect.center().x, paper_rect.min.y + 18.0),
            egui::vec2(174.0, 22.0),
        );
        painter.rect_filled(badge, egui::CornerRadius::same(11), Color32::from_rgb(185, 56, 56));
        painter.text(
            badge.center(),
            egui::Align2::CENTER_CENTER,
            "Bu sayfa yazdırılmayacak",
            bold_font(10.0),
            Color32::WHITE,
        );
    }

    ui.add_space(6.0);

    // 3. Alt Çoklu Sayfa Seçici Çubuğu (UI/UX Pro Max — tek tıkla birden fazla sayfa seç!)
    ui.horizontal(|ui| {
        ui.set_width(stage_w);
        ui.label(
            RichText::new("Sayfalar:")
                .font(bold_font(10.2))
                .color(pal.text_muted),
        );
        egui::ScrollArea::horizontal()
            .id_salt("anvilgrid_print_page_chips")
            .max_width((stage_w - 122.0).max(160.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for p in 1..=total_pages {
                        let p_sel = selected_pages.contains(&p);
                        let p_cur = p == page_num;
                        let p_lbl = p.to_string();
                        let chip_w = (p_lbl.len() as f32 * 7.0 + 14.0).max(26.0);
                        let (cr, cresp) =
                            ui.allocate_exact_size(egui::vec2(chip_w, 22.0), egui::Sense::click());
                        if cresp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        let fill = if p_sel {
                            pal.solid_accent_bg()
                        } else if cresp.hovered() {
                            pal.btn_hover_bg
                        } else {
                            pal.input_bg
                        };
                        let stroke_col = if p_cur {
                            if pal.dark {
                                Color32::WHITE
                            } else {
                                Color32::from_rgb(15, 23, 42)
                            }
                        } else if p_sel {
                            pal.excel_green_bright
                        } else {
                            pal.ribbon_border
                        };
                        ui.painter()
                            .rect_filled(cr, egui::CornerRadius::same(5), fill);
                        ui.painter().rect_stroke(
                            cr,
                            egui::CornerRadius::same(5),
                            egui::Stroke::new(if p_cur { 1.6_f32 } else { 1.0_f32 }, stroke_col),
                            egui::StrokeKind::Inside,
                        );
                        ui.painter().text(
                            cr.center(),
                            egui::Align2::CENTER_CENTER,
                            &p_lbl,
                            bold_font(10.2),
                            if p_sel {
                                Color32::WHITE
                            } else {
                                pal.text_primary
                            },
                        );
                        let tip = if state.print_dialog.page_range_mode == 1 {
                            format!("Sayfa {}'i geçerli sayfa olarak görüntüle", p)
                        } else if state.print_dialog.page_range_mode == 0 {
                            format!("Sayfa {}'i seç (çoklu seçim için diğer sayfalara da tıklayın)", p)
                        } else if p_sel {
                            format!("Sayfa {} seçili — kaldırmak için tıklayın", p)
                        } else {
                            format!("Sayfa {}'i yazdırmaya ekle", p)
                        };
                        if cresp.on_hover_text(tip).clicked() {
                            state.print_dialog.preview_page = p - 1;
                            if state.print_dialog.page_range_mode != 1 {
                                toggle_print_page_in_selection(
                                    state,
                                    p,
                                    total_pages,
                                    selected_pages,
                                    true,
                                );
                            }
                        }
                    }
                });
            });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if state.print_dialog.page_range_mode != 0 && ui.small_button("Tümü").clicked() {
                state.print_dialog.page_range_mode = 0;
                state.print_dialog.page_range_text.clear();
            }
        });
    });
}

/// F1 — Standart Ofis Klavye Kısayolları Rehberi modalı.
fn draw_shortcuts_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.shortcuts_modal_open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    egui::Window::new(format!(
        "AnvilGrid v{} — Klavye Kısayolları Rehberi (F1)",
        crate::updater::CURRENT_VERSION
    ))
    .open(&mut open)
    .collapsible(false)
    .resizable(false)
    .fixed_size(egui::vec2(540.0, 440.0))
    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
    .show(ctx, |ui| {
        ui.label(
            RichText::new("Standart elektronik tablo klavye kısayolları ve Alt şerit ipuçları (KeyTips)")
                .font(crate::theme::regular_font(11.5))
                .color(pal.text_muted),
        );
        ui.add_space(6.0);
        egui::ScrollArea::vertical().max_height(355.0).show(ui, |ui| {
            egui::Grid::new("anvilgrid_shortcuts_grid")
                .num_columns(2)
                .spacing([18.0, 5.0])
                .striped(true)
                .show(ui, |ui| {
                    for (k, d) in [
                        ("Alt (bas-bırak)", "Şerit klavye ipuçlarını (KeyTips) aç/kapat (D, G, E, S, F, V, Z, R)"),
                        ("Alt+Q / Ctrl+Shift+P", "Komut Ara / Akıllı Komut Paleti"),
                        ("Ctrl+Q", "Hızlı Çözümleme (Veri Çubuğu, Simge Kümesi, Sparkline, Toplam)"),
                        ("Ctrl+N / Ctrl+O", "Yeni Çalışma Kitabı / Dosya Aç"),
                        ("Ctrl+S / F12", "Kaydet / Farklı Kaydet (Ctrl+Shift+S)"),
                        ("Ctrl+P", "Yazdır ve PDF Dışa Aktar"),
                        ("Ctrl+Z / Ctrl+Y", "Geri Al / Yinele (Ctrl+Shift+Z)"),
                        ("Ctrl+X / C / V", "Kes / Kopyala / Yapıştır (Ctrl+Alt+V Özel Yapıştır)"),
                        ("Ctrl+B / I / U / 5", "Kalın / İtalik / Altı Çizili / Üstü Çizili"),
                        ("Ctrl+1", "Hücreleri Biçimlendir penceresi"),
                        ("Ctrl+Shift+1 / 3 / 4 / 5", "Sayı / Tarih / Para Birimi (₺) / Yüzde (%) biçimi"),
                        ("Alt+= / Ctrl+Shift+T", "Otomatik Toplam (canlı görsel aralık seçimi)"),
                        ("Ctrl+`", "Formülleri Göster / Gizle"),
                        ("F2 / F4 / F9", "Hücreyi Düzenle / $A$1 Sabitle / Tümünü Hesapla"),
                        ("Ctrl+F / H / G (F5)", "Bul / Bul ve Değiştir / Hücreye Git"),
                        ("Ctrl+K / Ctrl+T", "Köprü Ekle / Tablo Olarak Biçimlendir"),
                        ("Ctrl+D / R / E", "Aşağı Doldur / Sağa Doldur / Hızlı Doldurma"),
                        ("Ctrl+Shift+L", "Otomatik Filtre Aç / Kapat"),
                        ("Ctrl+; / Ctrl+Shift+;", "Bugünün Tarihini / Şu Anki Saati Ekle"),
                        ("Ctrl+9 / Ctrl+Shift+9", "Seçili Satırları Gizle / Göster"),
                        ("Ctrl+0 / Ctrl+Shift+0", "Seçili Sütunları Gizle / Göster"),
                        ("Ctrl++ / Ctrl+-", "Hücre-Satır Ekle / Sil"),
                        ("Shift+Space / Ctrl+Space", "Tüm Satırı Seç / Tüm Sütunu Seç"),
                        ("Home / Ctrl+Home / End", "Satır Başı / A1 / Son Kullanılan Hücre"),
                        ("Ctrl+PgUp / PgDn", "Önceki / Sonraki Çalışma Sayfası"),
                        ("Ctrl+Tekerlek", "Yakınlaştır / Uzaklaştır"),
                        ("Ctrl+,", "Ayarlar / Seçenekler"),
                    ] {
                        ui.label(
                            RichText::new(k)
                                .font(bold_font(11.0))
                                .color(pal.excel_green_bright),
                        );
                        ui.label(RichText::new(d).font(crate::theme::regular_font(11.0)));
                        ui.end_row();
                    }
                });
        });
        ui.add_space(8.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Kapat (Esc)").clicked() {
                state.shortcuts_modal_open = false;
            }
        });
    });
    if !open {
        state.shortcuts_modal_open = false;
    }
}

/// Ctrl+Q — Hızlı Çözümleme (Quick Analysis) tek tıkla görselleştirme ve özetleme paneli.
fn draw_quick_analysis_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.quick_analysis_open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    egui::Window::new("Hızlı Çözümleme (Ctrl+Q)")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .fixed_size(egui::vec2(460.0, 275.0))
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.label(
                RichText::new("Seçili aralığa tek tıkla biçimlendirme, mini grafik veya toplam uygulayın:")
                    .font(crate::theme::regular_font(11.5))
                    .color(pal.text_muted),
            );
            ui.add_space(8.0);

            ui.label(RichText::new("Koşullu Biçimlendirme").font(bold_font(11.5)));
            ui.horizontal(|ui| {
                if ui.button("Veri Çubukları").clicked() {
                    state.apply_quick_cond_format(anvilgrid_core::CondFormatKind::DataBar {
                        color: anvilgrid_core::ColorRgb::new(37, 99, 235),
                    });
                    state.quick_analysis_open = false;
                }
                if ui.button("3 Renkli Isı Ölçeği").clicked() {
                    state.apply_quick_cond_format(anvilgrid_core::CondFormatKind::ColorScale3 {
                        low: anvilgrid_core::ColorRgb::new(248, 105, 107),
                        mid: anvilgrid_core::ColorRgb::new(255, 235, 132),
                        high: anvilgrid_core::ColorRgb::new(99, 190, 123),
                    });
                    state.quick_analysis_open = false;
                }
                if ui.button("Ok Simgeleri (▲ ▶ ▼)").clicked() {
                    state.apply_quick_cond_format(anvilgrid_core::CondFormatKind::IconSet3Arrows);
                    state.quick_analysis_open = false;
                }
            });

            ui.add_space(8.0);
            ui.label(RichText::new("Hücre İçi Mini Grafikler (Sparklines)").font(bold_font(11.5)));
            ui.horizontal(|ui| {
                if ui.button("Çizgi Mini Grafik").clicked() {
                    state.add_sparkline_for_selection(anvilgrid_core::SparklineKind::Line);
                    state.quick_analysis_open = false;
                }
                if ui.button("Sütun Mini Grafik").clicked() {
                    state.add_sparkline_for_selection(anvilgrid_core::SparklineKind::Column);
                    state.quick_analysis_open = false;
                }
                if ui.button("Kazanç / Kayıp").clicked() {
                    state.add_sparkline_for_selection(anvilgrid_core::SparklineKind::WinLoss);
                    state.quick_analysis_open = false;
                }
            });

            ui.add_space(8.0);
            ui.label(RichText::new("Toplamlar, Grafik ve Tablo").font(bold_font(11.5)));
            ui.horizontal(|ui| {
                if ui.button("Otomatik Toplam").clicked() {
                    state.quick_analysis_open = false;
                    state.insert_quick_aggregate("SUM");
                }
                if ui.button("Ortalama").clicked() {
                    state.quick_analysis_open = false;
                    state.insert_quick_aggregate("AVG");
                }
                if ui.button("Sütun Grafiği").clicked() {
                    state.quick_analysis_open = false;
                    state.open_chart_dialog_preset(anvilgrid_core::ChartKind::Bar);
                }
                if ui.button("Tablo Biçimlendir").clicked() {
                    state.quick_analysis_open = false;
                    state.table_format_dialog.open = true;
                }
            });
        });
    if !open {
        state.quick_analysis_open = false;
    }
}

/// Etkileşimli sağ yan panel: **Pivot Alan Listesi** (`SidePanel::right("pivot_fields_panel")`).
/// Kaynak sayfanın tüm sütun başlıklarını listeler; Satırlar, Sütunlar, Değerler (Toplam/Ortalama/Say/Min/Maks)
/// ve Filtre alanlarında yapılan her tıklamada özet tablo sayfasını anında yeniden hesaplar!
pub fn draw_pivot_fields_panel(ctx: &egui::Context, state: &mut AppState) {
    if !state.pivot_panel_open {
        return;
    }
    let Some(mut cfg) = state.active_pivot.clone() else {
        state.pivot_panel_open = false;
        return;
    };
    if cfg.spec.source_sheet >= state.wb.sheets.len()
        || cfg.target_sheet >= state.wb.sheets.len()
        || cfg.spec.source_sheet == cfg.target_sheet
    {
        state.pivot_panel_open = false;
        state.active_pivot = None;
        return;
    }

    let pal = state.palette();
    let src_idx = cfg.spec.source_sheet;
    let src_name = state.wb.sheets[src_idx].name.clone();
    let tgt_name = state.wb.sheets[cfg.target_sheet].name.clone();
    let col_count = state.wb.sheets[src_idx].col_count().max(1);
    let mut col_labels = Vec::with_capacity(col_count);
    let mut buf = String::new();
    for c in 0..col_count {
        state.wb.sheets[src_idx].format_cell_into(
            0,
            c,
            &state.wb.string_pool,
            &state.wb.style_table,
            &mut buf,
        );
        col_labels.push(if buf.trim().is_empty() {
            format!("Sütun {}", col_index_to_letters(c))
        } else {
            format!("{}: {}", col_index_to_letters(c), buf.trim())
        });
    }

    // Aktif filtre sütunu seçiliyse benzersiz değerleri önbellekten oku (yalnızca data_revision değişince tara!)
    let mut filter_unique_vals: Vec<String> = Vec::new();
    if let Some(fc) = cfg.filter_col {
        if fc < col_count {
            let src_rev = state.wb.sheets[src_idx].data_revision;
            let cache_key = (src_idx, fc, src_rev);
            if let Some((k, ref vals)) = state.pivot_filter_vals_cache {
                if k == cache_key {
                    filter_unique_vals = vals.clone();
                }
            }
            if filter_unique_vals.is_empty() {
                let src = &state.wb.sheets[src_idx];
                let start_r = if cfg.spec.has_header && src.row_count > 1 {
                    1
                } else {
                    0
                };
                let mut seen = std::collections::BTreeSet::new();
                let max_scan = src.row_count.min(start_r + 50_000);
                for r in start_r..max_scan {
                    src.format_cell_into(r, fc, &state.wb.string_pool, &state.wb.style_table, &mut buf);
                    let v = if buf.trim().is_empty() {
                        "(Boş)".to_string()
                    } else {
                        buf.trim().to_string()
                    };
                    seen.insert(v);
                    if seen.len() >= 120 {
                        break;
                    }
                }
                filter_unique_vals = seen.into_iter().collect();
                state.pivot_filter_vals_cache = Some((cache_key, filter_unique_vals.clone()));
            }
        }
    }

    let mut changed = false;
    let mut close_panel = false;
    let mut go_sheet: Option<usize> = None;
    let mut add_pivot_chart_now = false;

    egui::SidePanel::right("pivot_fields_panel")
        .resizable(true)
        .default_width(288.0)
        .min_width(248.0)
        .max_width(390.0)
        .frame(
            egui::Frame::new()
                .fill(pal.ribbon_card_bg)
                .stroke(egui::Stroke::new(1.0_f32, pal.ribbon_border))
                .inner_margin(egui::Margin::same(10)),
        )
        .show(ctx, |ui| {
            // Başlık Satırı + Vektör Kapat Düğmesi
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("Pivot Alan Listesi")
                            .font(bold_font(13.5))
                            .color(pal.text_primary),
                    );
                    ui.label(
                        RichText::new(format!("Kaynak: {}  ->  {}", src_name, tgt_name))
                            .font(crate::theme::regular_font(10.5))
                            .color(pal.text_muted),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                    let (xr, xresp) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
                    if xresp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        ui.painter().rect_filled(xr, egui::CornerRadius::same(4), pal.btn_hover_bg);
                    }
                    let c = xr.center();
                    let st = egui::Stroke::new(1.4_f32, pal.text_primary);
                    ui.painter().line_segment([egui::pos2(c.x - 4.5, c.y - 4.5), egui::pos2(c.x + 4.5, c.y + 4.5)], st);
                    ui.painter().line_segment([egui::pos2(c.x + 4.5, c.y - 4.5), egui::pos2(c.x - 4.5, c.y + 4.5)], st);
                    if xresp.on_hover_text("Paneli Kapat").clicked() {
                        close_panel = true;
                    }
                });
            });

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);

            // 1. Kaynak Sütun Alanları (Hızlı Atama Haplarıyla)
            ui.label(
                RichText::new("Kaynak Alanlar (Hızlı Atama)")
                    .font(bold_font(11.5))
                    .color(pal.text_primary),
            );
            ui.add_space(4.0);

            let pill_btn = |ui: &mut egui::Ui, label: &str, active: bool, accent: Color32, tip: &str| -> bool {
                let fill = if active {
                    accent
                } else {
                    pal.input_bg
                };
                let txt_col = if active { Color32::WHITE } else { pal.text_muted };
                let btn = egui::Button::new(
                    RichText::new(label)
                        .font(bold_font(9.5))
                        .color(txt_col),
                )
                .fill(fill)
                .stroke(egui::Stroke::new(1.0_f32, if active { accent } else { pal.ribbon_border }))
                .corner_radius(egui::CornerRadius::same(4))
                .min_size(egui::vec2(28.0, 19.0));
                let r = ui.add(btn).on_hover_text(tip);
                if r.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                r.clicked()
            };

            egui::ScrollArea::vertical()
                .id_salt("pivot_fields_cols_scroll")
                .max_height(185.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for (ci, lbl) in col_labels.iter().enumerate() {
                        let is_row = cfg.spec.row_col == ci;
                        let is_col = cfg.spec.col_col == Some(ci);
                        let is_val = cfg.spec.val_col == ci;
                        let is_fil = cfg.filter_col == Some(ci);
                        egui::Frame::new()
                            .fill(if is_row || is_col || is_val || is_fil {
                                pal.btn_hover_bg
                            } else {
                                pal.grid_bg
                            })
                            .stroke(egui::Stroke::new(1.0_f32, pal.ribbon_border))
                            .corner_radius(egui::CornerRadius::same(5))
                            .inner_margin(egui::Margin::symmetric(6, 4))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(lbl)
                                                .font(crate::theme::regular_font(11.0))
                                                .color(pal.text_primary),
                                        )
                                        .truncate(),
                                    );
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.spacing_mut().item_spacing = egui::vec2(3.0, 0.0);
                                        if pill_btn(ui, "Fil", is_fil, Color32::from_rgb(124, 58, 237), "Filtre alanı olarak ata / kaldır") {
                                            if is_fil {
                                                cfg.filter_col = None;
                                                cfg.filter_value = None;
                                            } else {
                                                cfg.filter_col = Some(ci);
                                                cfg.filter_value = None;
                                            }
                                            changed = true;
                                        }
                                        if pill_btn(ui, "Değ", is_val, Color32::from_rgb(217, 119, 6), "Değerler alanına ata") {
                                            cfg.spec.val_col = ci;
                                            changed = true;
                                        }
                                        if pill_btn(ui, "Süt", is_col, Color32::from_rgb(37, 99, 235), "Sütunlar alanına ata / kaldır") {
                                            cfg.spec.col_col = if is_col { None } else { Some(ci) };
                                            changed = true;
                                        }
                                        if pill_btn(ui, "Sat", is_row, pal.solid_accent_bg(), "Satırlar alanına ata") {
                                            cfg.spec.row_col = ci;
                                            changed = true;
                                        }
                                    });
                                });
                            });
                        ui.add_space(3.0);
                    }
                });

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);

            // 2. 4 Görev Kartı: Satırlar, Sütunlar, Değerler, Filtre
            egui::ScrollArea::vertical()
                .id_salt("pivot_fields_zones_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let zone_card = |ui: &mut egui::Ui, title: &str, badge_col: Color32, body: &mut dyn FnMut(&mut egui::Ui)| {
                        egui::Frame::new()
                            .fill(pal.grid_bg)
                            .stroke(egui::Stroke::new(1.0_f32, pal.ribbon_border))
                            .corner_radius(egui::CornerRadius::same(6))
                            .inner_margin(egui::Margin::same(8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let (dr, _) = ui.allocate_exact_size(egui::vec2(7.0, 7.0), egui::Sense::hover());
                                    ui.painter().circle_filled(dr.center(), 3.5, badge_col);
                                    ui.label(
                                        RichText::new(title)
                                            .font(bold_font(11.0))
                                            .color(pal.text_primary),
                                    );
                                });
                                ui.add_space(4.0);
                                body(ui);
                            });
                        ui.add_space(6.0);
                    };

                    // SATIRLAR
                    zone_card(ui, "Satırlar", pal.excel_green, &mut |ui| {
                        let rc = cfg.spec.row_col.min(col_count - 1);
                        egui::ComboBox::from_id_salt("pp_row_col")
                            .selected_text(&col_labels[rc])
                            .width(ui.available_width() - 4.0)
                            .show_ui(ui, |ui| {
                                for (i, lbl) in col_labels.iter().enumerate() {
                                    if ui.selectable_value(&mut cfg.spec.row_col, i, lbl).clicked() {
                                        changed = true;
                                    }
                                }
                            });
                    });

                    // SÜTUNLAR
                    zone_card(ui, "Sütunlar", Color32::from_rgb(37, 99, 235), &mut |ui| {
                        let cur_lbl = match cfg.spec.col_col {
                            Some(cc) if cc < col_labels.len() => col_labels[cc].as_str(),
                            _ => "(Yok — Tek Sütun)",
                        };
                        egui::ComboBox::from_id_salt("pp_col_col")
                            .selected_text(cur_lbl)
                            .width(ui.available_width() - 4.0)
                            .show_ui(ui, |ui| {
                                if ui.selectable_label(cfg.spec.col_col.is_none(), "(Yok — Tek Sütun)").clicked() {
                                    cfg.spec.col_col = None;
                                    changed = true;
                                }
                                for (i, lbl) in col_labels.iter().enumerate() {
                                    if ui.selectable_label(cfg.spec.col_col == Some(i), lbl).clicked() {
                                        cfg.spec.col_col = Some(i);
                                        changed = true;
                                    }
                                }
                            });
                    });

                    // DEĞERLER + HESAPLAMA SEÇİCİ
                    zone_card(ui, "Değerler", Color32::from_rgb(217, 119, 6), &mut |ui| {
                        let vc = cfg.spec.val_col.min(col_count - 1);
                        egui::ComboBox::from_id_salt("pp_val_col")
                            .selected_text(&col_labels[vc])
                            .width(ui.available_width() - 4.0)
                            .show_ui(ui, |ui| {
                                for (i, lbl) in col_labels.iter().enumerate() {
                                    if ui.selectable_value(&mut cfg.spec.val_col, i, lbl).clicked() {
                                        changed = true;
                                    }
                                }
                            });
                        ui.add_space(5.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                            for (agg, short_lbl) in [
                                (PivotAgg::Sum, "Toplam"),
                                (PivotAgg::Average, "Ortalama"),
                                (PivotAgg::Count, "Say"),
                                (PivotAgg::Min, "Min"),
                                (PivotAgg::Max, "Maks"),
                            ] {
                                let active = cfg.spec.agg == agg;
                                let btn = egui::Button::new(
                                    RichText::new(short_lbl)
                                        .font(if active { bold_font(10.5) } else { crate::theme::regular_font(10.5) })
                                        .color(if active { Color32::WHITE } else { pal.text_primary }),
                                )
                                .fill(if active { pal.solid_accent_bg() } else { pal.input_bg })
                                .stroke(egui::Stroke::new(1.0_f32, if active { pal.excel_green_bright } else { pal.ribbon_border }))
                                .corner_radius(egui::CornerRadius::same(10));
                                let r = ui.add(btn);
                                if r.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if r.clicked() {
                                    cfg.spec.agg = agg;
                                    changed = true;
                                }
                            }
                        });
                    });

                    // FİLTRE (İsteğe Bağlı Değer Filtresi)
                    zone_card(ui, "Filtre", Color32::from_rgb(124, 58, 237), &mut |ui| {
                        let fil_col_lbl = match cfg.filter_col {
                            Some(fc) if fc < col_labels.len() => col_labels[fc].as_str(),
                            _ => "(Filtre Yok)",
                        };
                        egui::ComboBox::from_id_salt("pp_filter_col")
                            .selected_text(fil_col_lbl)
                            .width(ui.available_width() - 4.0)
                            .show_ui(ui, |ui| {
                                if ui.selectable_label(cfg.filter_col.is_none(), "(Filtre Yok)").clicked() {
                                    cfg.filter_col = None;
                                    cfg.filter_value = None;
                                    changed = true;
                                }
                                for (i, lbl) in col_labels.iter().enumerate() {
                                    if ui.selectable_label(cfg.filter_col == Some(i), lbl).clicked() {
                                        cfg.filter_col = Some(i);
                                        cfg.filter_value = None;
                                        changed = true;
                                    }
                                }
                            });
                        if cfg.filter_col.is_some() {
                            ui.add_space(4.0);
                            let cur_val = cfg.filter_value.as_deref().unwrap_or("(Tümü)");
                            egui::ComboBox::from_id_salt("pp_filter_val")
                                .selected_text(cur_val)
                                .width(ui.available_width() - 4.0)
                                .show_ui(ui, |ui| {
                                    if ui.selectable_label(cfg.filter_value.is_none(), "(Tümü)").clicked() {
                                        cfg.filter_value = None;
                                        changed = true;
                                    }
                                    for v in &filter_unique_vals {
                                        let sel = cfg.filter_value.as_deref() == Some(v.as_str());
                                        if ui.selectable_label(sel, v).clicked() {
                                            cfg.filter_value = Some(v.clone());
                                            changed = true;
                                        }
                                    }
                                });
                        }
                    });

                    if ui.checkbox(&mut cfg.spec.has_header, "1. satır başlık satırı").changed() {
                        changed = true;
                    }
                    // Madde 8: Pivot sayfasında bağlı Pivot Grafik ve birden fazla değer sütunu varsa seri seçici göster
                    if cfg.target_sheet < state.wb.sheets.len() {
                        let tgt_sh = &state.wb.sheets[cfg.target_sheet];
                        let tgt_cols = tgt_sh.col_count();
                        if tgt_cols > 2 && tgt_sh.charts.iter().any(|ch| ch.linked_pivot) {
                            let mut cur_val_col = tgt_sh
                                .charts
                                .iter()
                                .find(|ch| ch.linked_pivot)
                                .map(|ch| ch.value_col)
                                .unwrap_or(1)
                                .min(tgt_cols - 1);
                            let mut series_lbls: Vec<(usize, String)> = Vec::new();
                            let mut hbuf = String::new();
                            for c in 1..tgt_cols {
                                tgt_sh.format_cell_into(
                                    0,
                                    c,
                                    &state.wb.string_pool,
                                    &state.wb.style_table,
                                    &mut hbuf,
                                );
                                let lbl = if hbuf.trim().is_empty() {
                                    format!("Sütun {}", col_index_to_letters(c))
                                } else {
                                    hbuf.trim().to_string()
                                };
                                series_lbls.push((c, lbl));
                            }
                            let cur_txt = series_lbls
                                .iter()
                                .find(|(c, _)| *c == cur_val_col)
                                .map(|(_, l)| l.clone())
                                .unwrap_or_else(|| "Seri 1".to_string());
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Grafik Serisi:").font(bold_font(10.5)));
                                egui::ComboBox::from_id_salt("pp_chart_series_col")
                                    .selected_text(cur_txt)
                                    .width(ui.available_width() - 4.0)
                                    .show_ui(ui, |ui| {
                                        for (c, lbl) in &series_lbls {
                                            if ui.selectable_value(&mut cur_val_col, *c, lbl).clicked() {
                                                for ch in &mut state.wb.sheets[cfg.target_sheet].charts {
                                                    if ch.linked_pivot {
                                                        ch.value_col = *c;
                                                    }
                                                }
                                                state.wb.dirty = true;
                                            }
                                        }
                                    });
                            });
                        }
                    }
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        if fluent_primary_btn(ui, &pal, "Yenile").clicked() {
                            changed = true;
                        }
                        if fluent_secondary_btn(ui, &pal, "Pivot Grafik Ekle").clicked() {
                            add_pivot_chart_now = true;
                        }
                        if state.wb.active_sheet == cfg.target_sheet {
                            if fluent_secondary_btn(ui, &pal, "Kaynak Sayfa").clicked() {
                                go_sheet = Some(cfg.spec.source_sheet);
                            }
                        } else if fluent_secondary_btn(ui, &pal, "Özet Sayfası").clicked() {
                            go_sheet = Some(cfg.target_sheet);
                        }
                    });
                });
        });

    if close_panel {
        state.pivot_panel_open = false;
    }
    if let Some(gs) = go_sheet {
        if gs < state.wb.sheets.len() {
            state.wb.active_sheet = gs;
            state.sync_formula_bar_from_selection();
        }
    }
    if changed {
        state.active_pivot = Some(cfg);
        if let Err(e) = state.recalculate_active_pivot() {
            state.status_message = e;
        }
    }
    if add_pivot_chart_now {
        if let Err(e) = state.add_pivot_chart(ChartKind::Bar) {
            state.status_message = e;
        }
    }
}

/// Özel Sayı Biçimi Oluşturucu modalı (`Giriş → Sayı → #` veya `Hücreleri Biçimlendir → Özel Sayı Biçimi Oluşturucu...`).
fn draw_custom_numfmt_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.custom_numfmt_dialog.open {
        return;
    }
    let pal = state.palette();
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new("custom_numfmt_backdrop"))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.allocate_exact_size(screen.size(), egui::Sense::click());
            ui.painter()
                .rect_filled(screen, 0.0, Color32::from_black_alpha(95));
        });

    // Aktif hücrenin sayısal değerini (yoksa 12345.67) canlı önizleme örneği olarak al
    let sample_val = {
        let sh = state.wb.active_sheet();
        let pr = sh
            .visual_to_physical_row(state.selection.anchor.row);
        sh.columns
            .get(state.selection.anchor.col)
            .and_then(|c| c.get_numeric(pr))
            .unwrap_or(12345.67)
    };

    let mut open = true;
    let mut apply_code: Option<String> = None;

    egui::Window::new("Özel Sayı Biçimi Oluşturucu")
        .open(&mut open)
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(440.0);
            ui.label(
                RichText::new("Sayı, para birimi, yüzde veya tarih biçim kodunu girin ya da hazır bir şablon seçin.")
                    .font(crate::theme::regular_font(11.0))
                    .color(pal.text_muted),
            );
            ui.add_space(8.0);

            // Canlı Önizleme Kartı
            let code_now = state.custom_numfmt_dialog.format_code.clone();
            let preview_str = anvilgrid_core::format_with_excel_pattern(sample_val, &code_now);
            egui::Frame::new()
                .fill(pal.grid_bg)
                .stroke(egui::Stroke::new(1.0_f32, pal.excel_green_bright))
                .corner_radius(egui::CornerRadius::same(6))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Canlı Önizleme")
                                .font(bold_font(11.0))
                                .color(pal.excel_green_bright),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("Örnek değer: {}", sample_val))
                                    .font(crate::theme::regular_font(10.0))
                                    .color(pal.text_muted),
                            );
                        });
                    });
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(&preview_str)
                            .font(bold_font(16.0))
                            .color(pal.text_primary),
                    );
                    if code_now.contains(';') {
                        let neg_prev = anvilgrid_core::format_with_excel_pattern(-sample_val.abs(), &code_now);
                        let zero_prev = anvilgrid_core::format_with_excel_pattern(0.0, &code_now);
                        ui.add_space(3.0);
                        ui.label(
                            RichText::new(format!("Negatif: {}   |   Sıfır: {}", neg_prev, zero_prev))
                                .font(crate::theme::regular_font(10.5))
                                .color(pal.text_muted),
                        );
                    }
                });

            ui.add_space(10.0);
            ui.label(RichText::new("Biçim Kodu:").font(bold_font(11.5)));
            ui.add_space(3.0);
            let te = ui.add(
                egui::TextEdit::singleline(&mut state.custom_numfmt_dialog.format_code)
                    .desired_width(ui.available_width())
                    .hint_text("#,##0.00 \"₺\"")
                    .font(crate::theme::regular_font(13.0)),
            );
            if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                apply_code = Some(state.custom_numfmt_dialog.format_code.clone());
            }

            ui.add_space(10.0);
            ui.label(RichText::new("Hızlı Şablonlar:").font(bold_font(11.0)).color(pal.text_muted));
            ui.add_space(4.0);
            let presets: &[(&str, &str)] = &[
                ("#,##0.00 \"₺\"", "TL Para Birimi"),
                ("\"$\"#,##0.00", "ABD Doları"),
                ("0.0%", "Yüzde"),
                ("dd.mm.yyyy", "Tarih (TR)"),
                ("yyyy-mm-dd", "Tarih (ISO)"),
                ("#,##0;(#,##0);\"-\"", "Muhasebe"),
            ];
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                for &(code, desc) in presets {
                    let active = state.custom_numfmt_dialog.format_code.trim() == code;
                    let btn = egui::Button::new(
                        RichText::new(code)
                            .font(if active { bold_font(11.0) } else { crate::theme::regular_font(11.0) })
                            .color(if active { Color32::WHITE } else { pal.text_primary }),
                    )
                    .fill(if active { pal.solid_accent_bg() } else { pal.input_bg })
                    .stroke(egui::Stroke::new(1.0_f32, if active { pal.excel_green_bright } else { pal.ribbon_border }))
                    .corner_radius(egui::CornerRadius::same(12));
                    let r = ui.add(btn).on_hover_text(desc);
                    if r.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if r.clicked() {
                        state.custom_numfmt_dialog.format_code = code.to_string();
                    }
                }
            });

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                        state.custom_numfmt_dialog.open = false;
                    }
                    ui.add_space(6.0);
                    if fluent_primary_btn(ui, &pal, "Uygula").clicked() {
                        apply_code = Some(state.custom_numfmt_dialog.format_code.clone());
                    }
                });
            });
        });

    if !open {
        state.custom_numfmt_dialog.open = false;
    }
    if let Some(code) = apply_code {
        state.apply_custom_numfmt(code);
        state.custom_numfmt_dialog.open = false;
    }
}

// ==================== v8.9.0: KOŞULLU BİÇİMLENDİRME KURAL YÖNETİCİSİ ====================

/// Koşullu Biçimlendirme Kural Yöneticisi (`Giriş → Koşullu Biçimlendirme → Kuralları Yönet...`).
fn draw_cf_manager_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.cf_manager_dialog.open {
        return;
    }
    let pal = state.palette();
    let s_idx = state.wb.active_sheet;
    let mut open = true;
    let mut move_up: Option<usize> = None;
    let mut move_down: Option<usize> = None;
    let mut del_idx: Option<usize> = None;
    let mut start_edit: Option<usize> = None;
    let mut save_edit = false;
    let mut open_formula_new = false;
    let mut open_generic_new = false;
    let mut clear_all = false;

    let swatches: &[(ColorRgb, &str)] = &[
        (ColorRgb::new(255, 199, 206), "Açık Kırmızı"),
        (ColorRgb::new(198, 239, 206), "Açık Yeşil"),
        (ColorRgb::new(255, 235, 156), "Açık Sarı"),
        (ColorRgb::new(217, 225, 242), "Açık Mavi"),
        (ColorRgb::new(244, 176, 132), "Turuncu"),
        (ColorRgb::new(156, 0, 6), "Koyu Kırmızı"),
        (ColorRgb::new(0, 97, 0), "Koyu Yeşil"),
        (ColorRgb::new(31, 78, 120), "Koyu Mavi"),
    ];

    egui::Window::new("Koşullu Biçimlendirme Kural Yöneticisi")
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_size([620.0, 420.0])
        .min_width(540.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if fluent_primary_btn(ui, &pal, "+ Formülle Kural Ekle").clicked() {
                    open_formula_new = true;
                }
                if fluent_secondary_btn(ui, &pal, "+ Yeni Kural").clicked() {
                    open_generic_new = true;
                }
                let count = state.wb.sheets[s_idx].cond_formats.len();
                if count > 0 && fluent_danger_btn(ui, &pal, "Tümünü Temizle").clicked() {
                    clear_all = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{} kural", count))
                            .font(bold_font(11.0))
                            .color(pal.text_muted),
                    );
                });
            });

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);

            let rules_snapshot = state.wb.sheets[s_idx].cond_formats.clone();
            if rules_snapshot.is_empty() {
                ui.vertical_centered(|ui| {
                    ui.add_space(28.0);
                    ui.label(
                        RichText::new("Bu sayfada henüz koşullu biçimlendirme kuralı yok.")
                            .color(pal.text_muted),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("İpucu: \"+ Formülle Kural Ekle\" ile =$C2>1000 gibi satır bazlı kurallar tanımlayabilirsiniz.")
                            .font(crate::theme::regular_font(10.8))
                            .color(pal.text_muted),
                    );
                    ui.add_space(28.0);
                });
            } else {
                egui::ScrollArea::vertical()
                    .id_salt("cf_manager_rules_scroll")
                    .max_height(260.0)
                    .show(ui, |ui| {
                        for (i, rule) in rules_snapshot.iter().enumerate() {
                            let is_editing = state.cf_manager_dialog.editing_idx == Some(i);
                            let range_str = format!(
                                "{}{}:{}{}",
                                col_index_to_letters(rule.c0),
                                rule.r0 + 1,
                                col_index_to_letters(rule.c1),
                                rule.r1 + 1
                            );
                            egui::Frame::new()
                                .fill(if is_editing { pal.btn_active_bg } else { pal.grid_bg })
                                .stroke(egui::Stroke::new(
                                    1.0_f32,
                                    if is_editing { pal.excel_green_bright } else { pal.ribbon_border },
                                ))
                                .corner_radius(egui::CornerRadius::same(6))
                                .inner_margin(egui::Margin::symmetric(8, 6))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!("#{}", i + 1))
                                                .font(bold_font(11.0))
                                                .color(pal.excel_green_bright),
                                        );
                                        // Renk önizleme örneği
                                        let (sw_r, _) = ui.allocate_exact_size(
                                            egui::vec2(38.0, 20.0),
                                            egui::Sense::hover(),
                                        );
                                        let bg = rule
                                            .fill_color
                                            .map(|c| Color32::from_rgb(c.r, c.g, c.b))
                                            .unwrap_or(pal.input_bg);
                                        let fg = rule
                                            .text_color
                                            .map(|c| Color32::from_rgb(c.r, c.g, c.b))
                                            .unwrap_or(pal.text_primary);
                                        ui.painter().rect_filled(sw_r, 3.0, bg);
                                        ui.painter().rect_stroke(
                                            sw_r,
                                            3.0,
                                            egui::Stroke::new(1.0_f32, pal.ribbon_border),
                                            egui::StrokeKind::Inside,
                                        );
                                        ui.painter().text(
                                            sw_r.center(),
                                            egui::Align2::CENTER_CENTER,
                                            "Aa",
                                            bold_font(10.0),
                                            fg,
                                        );

                                        ui.label(
                                            RichText::new(&range_str)
                                                .font(bold_font(11.0))
                                                .color(pal.text_primary),
                                        );
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(rule.summary_label())
                                                    .font(crate::theme::regular_font(11.0))
                                                    .color(pal.text_primary),
                                            )
                                            .truncate(),
                                        );

                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let r_del = ui.small_button("Sil");
                                                if r_del.hovered() {
                                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                                }
                                                if r_del.clicked() {
                                                    del_idx = Some(i);
                                                }
                                                let r_ed = ui.small_button(if is_editing { "İptal" } else { "Düzenle" });
                                                if r_ed.hovered() {
                                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                                }
                                                if r_ed.clicked() {
                                                    if is_editing {
                                                        state.cf_manager_dialog.editing_idx = None;
                                                    } else {
                                                        start_edit = Some(i);
                                                    }
                                                }
                                                let r_dn = ui.add_enabled(
                                                    i + 1 < rules_snapshot.len(),
                                                    egui::Button::new("↓").small(),
                                                );
                                                if r_dn.hovered() {
                                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                                }
                                                if r_dn.clicked() {
                                                    move_down = Some(i);
                                                }
                                                let r_up = ui.add_enabled(
                                                    i > 0,
                                                    egui::Button::new("↑").small(),
                                                );
                                                if r_up.hovered() {
                                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                                }
                                                if r_up.clicked() {
                                                    move_up = Some(i);
                                                }
                                            },
                                        );
                                    });

                                    // Satır içi düzenleme bölümü (aralık, formül/değer, dolgu/yazı renkleri)
                                    if is_editing {
                                        ui.add_space(6.0);
                                        ui.separator();
                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            ui.label("Aralık:");
                                            ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut state.cf_manager_dialog.edit_range,
                                                )
                                                .desired_width(110.0),
                                            );
                                            ui.label("Formül / Değer:");
                                            ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut state.cf_manager_dialog.edit_formula_or_val,
                                                )
                                                .desired_width(240.0),
                                            );
                                        });
                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            ui.label("Dolgu:");
                                            for &(col_rgb, tip) in &swatches[..5] {
                                                let sel = state.cf_manager_dialog.edit_fill == Some(col_rgb);
                                                let (r, resp) = ui.allocate_exact_size(
                                                    egui::vec2(20.0, 18.0),
                                                    egui::Sense::click(),
                                                );
                                                if resp.hovered() {
                                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                                }
                                                ui.painter().rect_filled(
                                                    r,
                                                    3.0,
                                                    Color32::from_rgb(col_rgb.r, col_rgb.g, col_rgb.b),
                                                );
                                                ui.painter().rect_stroke(
                                                    r,
                                                    3.0,
                                                    egui::Stroke::new(
                                                        if sel { 2.0_f32 } else { 1.0_f32 },
                                                        if sel { pal.excel_green_bright } else { pal.ribbon_border },
                                                    ),
                                                    egui::StrokeKind::Inside,
                                                );
                                                if resp.on_hover_text(tip).clicked() {
                                                    state.cf_manager_dialog.edit_fill = Some(col_rgb);
                                                }
                                            }
                                            ui.add_space(10.0);
                                            ui.label("Yazı:");
                                            for &(col_rgb, tip) in &swatches[5..] {
                                                let sel = state.cf_manager_dialog.edit_text == Some(col_rgb);
                                                let (r, resp) = ui.allocate_exact_size(
                                                    egui::vec2(20.0, 18.0),
                                                    egui::Sense::click(),
                                                );
                                                if resp.hovered() {
                                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                                }
                                                ui.painter().rect_filled(
                                                    r,
                                                    3.0,
                                                    Color32::from_rgb(col_rgb.r, col_rgb.g, col_rgb.b),
                                                );
                                                ui.painter().rect_stroke(
                                                    r,
                                                    3.0,
                                                    egui::Stroke::new(
                                                        if sel { 2.0_f32 } else { 1.0_f32 },
                                                        if sel { pal.excel_green_bright } else { pal.ribbon_border },
                                                    ),
                                                    egui::StrokeKind::Inside,
                                                );
                                                if resp.on_hover_text(tip).clicked() {
                                                    state.cf_manager_dialog.edit_text = Some(col_rgb);
                                                }
                                            }
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if fluent_primary_btn(ui, &pal, "Kaydet").clicked() {
                                                        save_edit = true;
                                                    }
                                                },
                                            );
                                        });
                                    }
                                });
                            ui.add_space(4.0);
                        }
                    });
            }

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "Kapat").clicked() {
                        state.cf_manager_dialog.open = false;
                    }
                });
            });
        });

    if !open {
        state.cf_manager_dialog.open = false;
    }
    if clear_all {
        state.wb.sheets[s_idx].cond_formats.clear();
        state.cf_manager_dialog.editing_idx = None;
        state.wb.dirty = true;
        state.status_message = "Tüm koşullu biçimlendirme kuralları temizlendi".to_string();
    } else if let Some(idx) = del_idx {
        state.delete_cf_rule(idx);
        state.cf_manager_dialog.editing_idx = None;
    } else if let Some(idx) = move_up {
        state.move_cf_rule_up(idx);
        if state.cf_manager_dialog.editing_idx == Some(idx) {
            state.cf_manager_dialog.editing_idx = Some(idx - 1);
        }
    } else if let Some(idx) = move_down {
        state.move_cf_rule_down(idx);
        if state.cf_manager_dialog.editing_idx == Some(idx) {
            state.cf_manager_dialog.editing_idx = Some(idx + 1);
        }
    } else if let Some(idx) = start_edit {
        if let Some(rule) = state.wb.sheets[s_idx].cond_formats.get(idx) {
            state.cf_manager_dialog.editing_idx = Some(idx);
            state.cf_manager_dialog.edit_range = format!(
                "{}{}:{}{}",
                col_index_to_letters(rule.c0),
                rule.r0 + 1,
                col_index_to_letters(rule.c1),
                rule.r1 + 1
            );
            state.cf_manager_dialog.edit_formula_or_val = match &rule.kind {
                CondFormatKind::GreaterThan(v) => v.to_string(),
                CondFormatKind::LessThan(v) => v.to_string(),
                CondFormatKind::Between(a, b) => format!("{}, {}", a, b),
                CondFormatKind::EqualsText(s) | CondFormatKind::ContainsText(s) => s.clone(),
                CondFormatKind::Formula(f) => f.clone(),
                _ => String::new(),
            };
            state.cf_manager_dialog.edit_fill = rule.fill_color;
            state.cf_manager_dialog.edit_text = rule.text_color;
        }
    } else if save_edit {
        if let Some(idx) = state.cf_manager_dialog.editing_idx {
            if let Some(rule) = state.wb.sheets[s_idx].cond_formats.get_mut(idx) {
                if let Some((r0, c0, r1, c1)) = parse_a1_range_str(&state.cf_manager_dialog.edit_range) {
                    rule.r0 = r0;
                    rule.c0 = c0;
                    rule.r1 = r1;
                    rule.c1 = c1;
                }
                let txt = state.cf_manager_dialog.edit_formula_or_val.trim();
                match &mut rule.kind {
                    CondFormatKind::Formula(ref mut f) => {
                        if !txt.is_empty() {
                            *f = if txt.starts_with('=') {
                                txt.to_string()
                            } else {
                                format!("={}", txt)
                            };
                        }
                    }
                    CondFormatKind::GreaterThan(ref mut v) | CondFormatKind::LessThan(ref mut v) => {
                        if let Ok(n) = txt.replace(',', ".").parse::<f64>() {
                            *v = n;
                        }
                    }
                    CondFormatKind::EqualsText(ref mut s) | CondFormatKind::ContainsText(ref mut s) => {
                        *s = txt.to_string();
                    }
                    _ => {}
                }
                rule.fill_color = state.cf_manager_dialog.edit_fill;
                rule.text_color = state.cf_manager_dialog.edit_text;
                state.wb.dirty = true;
                state.status_message = "Koşullu biçimlendirme kuralı güncellendi".to_string();
            }
            state.cf_manager_dialog.editing_idx = None;
        }
    }
    if open_formula_new {
        state.cf_manager_dialog.open = false;
        state.open_cf_formula_dialog();
    } else if open_generic_new {
        state.cf_manager_dialog.open = false;
        state.cond_fmt_dialog.kind_idx = 0;
        state.cond_fmt_dialog.open = true;
    }
}

fn parse_a1_range_str(spec: &str) -> Option<(usize, usize, usize, usize)> {
    let trimmed = spec.trim();
    if let Some((a, b)) = trimmed.split_once(':') {
        let (r0, c0) = parse_a1_ref(a.trim())?;
        let (r1, c1) = parse_a1_ref(b.trim())?;
        Some((r0.min(r1), c0.min(c1), r0.max(r1), c0.max(c1)))
    } else {
        let (r, c) = parse_a1_ref(trimmed)?;
        Some((r, c, r, c))
    }
}

// ==================== v8.9.0: HIZLI FORMÜL DENETİMİ ====================

/// Adım adım Formül Değerlendirme modalı (`Formüller → Formülü Değerlendir`).
fn draw_formula_eval_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.formula_eval_dialog.open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    let mut do_step = false;
    let mut do_reset = false;
    let mut switch_precision: Option<bool> = None;

    let sheet_name = state
        .wb
        .sheets
        .get(state.formula_eval_dialog.sheet_idx)
        .map(|s| s.name.as_str())
        .unwrap_or("Sayfa1");
    let cell_ref = format!(
        "{}!{}{}",
        sheet_name,
        col_index_to_letters(state.formula_eval_dialog.col),
        state.formula_eval_dialog.row + 1
    );
    let full_prec = state.formula_eval_dialog.full_precision;

    egui::Window::new("Formülü Değerlendir")
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_width(520.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_min_width(490.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Hücre:").font(bold_font(11.5)));
                ui.label(
                    RichText::new(&cell_ref)
                        .font(bold_font(12.0))
                        .color(pal.excel_green_bright),
                );
                // 2 seçenekli hassasiyet geçişi: Hücre biçimi ↔ Tam hassasiyet (Sayfa 31)
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let seg_btn = |ui: &mut egui::Ui, lbl: &str, active: bool| -> bool {
                        let fill = if active {
                            pal.solid_accent_bg()
                        } else {
                            pal.tab_inactive_bg
                        };
                        let fg = if active {
                            Color32::WHITE
                        } else {
                            pal.text_primary
                        };
                        let stroke = if active {
                            egui::Stroke::new(1.0_f32, pal.excel_green_bright)
                        } else {
                            egui::Stroke::new(1.0_f32, pal.ribbon_border)
                        };
                        let r = ui.add(
                            egui::Button::new(RichText::new(lbl).font(bold_font(10.5)).color(fg))
                                .fill(fill)
                                .stroke(stroke)
                                .corner_radius(egui::CornerRadius::same(4)),
                        );
                        if r.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        r.clicked()
                    };
                    if seg_btn(ui, "Tam hassasiyet", full_prec) {
                        switch_precision = Some(true);
                    }
                    if seg_btn(ui, "Hücre biçimi", !full_prec) {
                        switch_precision = Some(false);
                    }
                });
            });
            ui.add_space(6.0);

            if let Some(ref tr) = state.formula_eval_dialog.trace {
                let total_steps = tr.steps.len().max(1);
                let cur_step = state.formula_eval_dialog.step_index.min(total_steps - 1);
                let cur_expr = tr
                    .steps
                    .get(cur_step)
                    .map(|s| s.as_str())
                    .unwrap_or(&tr.original_formula);

                ui.label(
                    RichText::new(format!("Değerlendirme Adımı ({} / {}):", cur_step + 1, total_steps))
                        .font(bold_font(11.0))
                        .color(pal.text_muted),
                );
                egui::Frame::new()
                    .fill(pal.grid_bg)
                    .stroke(egui::Stroke::new(1.2_f32, pal.excel_green_bright))
                    .corner_radius(egui::CornerRadius::same(6))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        let box_w = (ui.available_width()).max(460.0);
                        ui.set_width(box_w);
                        egui::ScrollArea::vertical()
                            .id_salt("formula_eval_expr_wrap_scroll")
                            .max_height(130.0)
                            .show(ui, |ui| {
                                ui.set_max_width(box_w - 8.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(cur_expr)
                                            .font(bold_font(13.0))
                                            .color(pal.text_primary),
                                    )
                                    .wrap(),
                                );
                            });
                    });

                ui.add_space(8.0);
                ui.label(
                    RichText::new("Başvurulan Hücreler ve Güncel Değerleri:")
                        .font(bold_font(11.0))
                        .color(pal.text_muted),
                );
                egui::Frame::new()
                    .fill(pal.grid_bg)
                    .stroke(egui::Stroke::new(1.0_f32, pal.ribbon_border))
                    .corner_radius(egui::CornerRadius::same(6))
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        let box_w = ui.available_width().max(468.0);
                        ui.set_width(box_w);
                        if tr.refs.is_empty() {
                            ui.label(
                                RichText::new("Bu ifadede dış hücre başvurusu yok.")
                                    .color(pal.text_muted),
                            );
                        } else {
                            egui::ScrollArea::vertical()
                                .id_salt("formula_eval_refs_scroll")
                                .max_height(130.0)
                                .show(ui, |ui| {
                                    for item in &tr.refs {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                RichText::new(&item.ref_label)
                                                    .font(bold_font(11.0))
                                                    .color(pal.excel_green_bright),
                                            );
                                            ui.label("=");
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&item.value_display)
                                                        .font(crate::theme::regular_font(11.0))
                                                        .color(pal.text_primary),
                                                )
                                                .wrap(),
                                            );
                                        });
                                    }
                                });
                        }
                    });

                ui.add_space(8.0);
                let mode_tag = if full_prec {
                    "Tam hassasiyet"
                } else {
                    "Hücre biçimi"
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!("Nihai Hesaplanan Sonuç ({}):", mode_tag))
                            .font(bold_font(11.5)),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(&tr.final_result)
                                .font(bold_font(12.5))
                                .color(pal.excel_green_bright),
                        )
                        .wrap(),
                    );
                });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(6.0);
                let can_step = cur_step + 1 < total_steps;
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(can_step, |ui| {
                        if fluent_primary_btn(ui, &pal, "Değerlendir").clicked() {
                            do_step = true;
                        }
                    });
                    if fluent_secondary_btn(ui, &pal, "Sıfırla").clicked() {
                        do_reset = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if fluent_secondary_btn(ui, &pal, "Kapat").clicked() {
                            state.formula_eval_dialog.open = false;
                        }
                    });
                });
            }
        });

    if !open {
        state.formula_eval_dialog.open = false;
    }
    if let Some(fp) = switch_precision {
        state.set_formula_eval_precision(fp);
    }
    if do_step {
        state.step_formula_eval();
    }
    if do_reset {
        state.reset_formula_eval();
    }
}

/// Yüzen, engelleyici olmayan İzleme Penceresi (`Formüller → İzleme Penceresi`).
fn draw_watch_window(ctx: &egui::Context, state: &mut AppState) {
    if !state.watch_window_open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    let mut add_active = false;
    let mut remove_idx: Option<usize> = None;
    let mut jump_target: Option<(usize, usize, usize)> = None;

    // G12: İzleme Penceresi başlığında aktif çalışma kitabının dosya adını göster
    let wb_title = state
        .wb
        .file_path
        .as_ref()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("Kitap1");
    egui::Window::new(format!("İzleme Penceresi — {}", wb_title))
        .id(egui::Id::new("anvilgrid_watch_window"))
        .open(&mut open)
        .default_size([640.0, 240.0])
        .min_width(500.0)
        .min_height(160.0)
        .resizable(true)
        .collapsible(true)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if fluent_primary_btn(ui, &pal, "Etkin Hücreyi İzle").clicked() {
                    add_active = true;
                }
                if !state.watch_cells.is_empty()
                    && fluent_secondary_btn(ui, &pal, "Tümünü Temizle").clicked()
                {
                    state.watch_cells.clear();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{} hücre izleniyor", state.watch_cells.len()))
                            .font(crate::theme::regular_font(10.5))
                            .color(pal.text_muted),
                    );
                });
            });

            ui.add_space(6.0);
            ui.separator();

            if state.watch_cells.is_empty() {
                ui.add_space(16.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new("İzlenen hücre yok — \"Etkin Hücreyi İzle\" ile takip ekleyin.")
                            .color(pal.text_muted),
                    );
                });
            } else {
                // Başlık satırı (Etiket sütunu dahil — Sayfa 30)
                ui.horizontal(|ui| {
                    ui.add_sized([120.0, 18.0], egui::Label::new(RichText::new("Etiket").font(bold_font(10.5))));
                    ui.add_sized([88.0, 18.0], egui::Label::new(RichText::new("Sayfa").font(bold_font(10.5))));
                    ui.add_sized([52.0, 18.0], egui::Label::new(RichText::new("Hücre").font(bold_font(10.5))));
                    ui.add_sized([104.0, 18.0], egui::Label::new(RichText::new("Güncel Değer").font(bold_font(10.5))));
                    ui.add_sized([155.0, 18.0], egui::Label::new(RichText::new("Formül").font(bold_font(10.5))));
                });
                ui.separator();

                let mut val_buf = String::with_capacity(64);
                let count = state.watch_cells.len();
                egui::ScrollArea::vertical()
                    .id_salt("watch_window_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for idx in 0..count {
                            let s_idx = state.watch_cells[idx].sheet_idx;
                            let r = state.watch_cells[idx].row;
                            let c = state.watch_cells[idx].col;
                            if s_idx >= state.wb.sheets.len() {
                                continue;
                            }
                            let (s_name, val_disp, formula_disp) = {
                                let sh = &state.wb.sheets[s_idx];
                                let s_name = sh.name.clone();
                                sh.format_cell_into(
                                    r as usize,
                                    c as usize,
                                    &state.wb.string_pool,
                                    &state.wb.style_table,
                                    &mut val_buf,
                                );
                                let val_disp = if val_buf.is_empty() {
                                    "(Boş)".to_string()
                                } else {
                                    val_buf.clone()
                                };
                                let formula_disp = sh
                                    .formulas
                                    .get(&(r, c))
                                    .map(|f| {
                                        anvilgrid_formula::format_formula_for_display(
                                            f,
                                            state.turkish_formulas,
                                        )
                                    })
                                    .unwrap_or_else(|| "—".to_string());
                                (s_name, val_disp, formula_disp)
                            };
                            let ref_str = format!("{}{}", col_index_to_letters(c as usize), r + 1);

                            ui.horizontal(|ui| {
                                ui.add_sized(
                                    [120.0, 20.0],
                                    egui::TextEdit::singleline(&mut state.watch_cells[idx].label)
                                        .hint_text("Etiket ekle...")
                                        .font(crate::theme::regular_font(10.5))
                                        .id_salt(("watch_label_edit", idx, s_idx, r, c)),
                                );
                                ui.add_sized(
                                    [88.0, 20.0],
                                    egui::Label::new(RichText::new(&s_name).font(crate::theme::regular_font(11.0))).truncate(),
                                );
                                let ref_btn = ui.add_sized(
                                    [52.0, 20.0],
                                    egui::Button::new(
                                        RichText::new(&ref_str)
                                            .font(bold_font(11.0))
                                            .color(pal.excel_green_bright),
                                    )
                                    .frame(false),
                                );
                                if ref_btn.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if ref_btn.clicked() {
                                    jump_target = Some((s_idx, r as usize, c as usize));
                                }
                                ui.add_sized(
                                    [104.0, 20.0],
                                    egui::Label::new(RichText::new(&val_disp).font(bold_font(11.0))).truncate(),
                                );
                                ui.add_sized(
                                    [155.0, 20.0],
                                    egui::Label::new(
                                        RichText::new(&formula_disp)
                                            .font(crate::theme::regular_font(10.5))
                                            .color(pal.text_muted),
                                    )
                                    .truncate(),
                                );
                                let r_rm = ui.small_button("Kaldır");
                                if r_rm.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if r_rm.clicked() {
                                    remove_idx = Some(idx);
                                }
                            });
                        }
                    });
            }
        });

    if !open {
        state.watch_window_open = false;
    }
    if add_active {
        state.add_active_cell_to_watch();
    }
    if let Some(idx) = remove_idx {
        state.remove_watch_cell(idx);
    }
    if let Some((si, pr, col)) = jump_target {
        if si < state.wb.sheets.len() {
            state.wb.active_sheet = si;
            let vr = state.physical_to_visual_row(si, pr);
            state.selection.set_single(vr, col);
            state.ensure_cell_visible(vr, col);
            state.sync_formula_bar_from_selection();
        }
    }
}

// ==================== v8.9.0: SENARYO YÖNETİCİSİ & VERİ TABLOSU ====================

/// Senaryo Yöneticisi modalı (`Veri → Senaryo Yöneticisi`).
fn draw_scenario_manager_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.scenario_dialog.open {
        return;
    }
    let pal = state.palette();
    let s_idx = state.wb.active_sheet;
    let mut open = true;
    let mut apply_idx: Option<usize> = None;
    let mut delete_idx: Option<usize> = None;
    let mut save_now = false;
    let mut build_summary = false;

    egui::Window::new("Senaryo Yöneticisi — Ne Olur Analizi")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(510.0);
            ui.label(
                RichText::new("Kayıtlı Senaryolar")
                    .font(bold_font(12.0))
                    .color(pal.excel_green_bright),
            );
            ui.add_space(4.0);

            let scenarios = state.wb.sheets[s_idx].scenarios.clone();
            if scenarios.is_empty() {
                ui.label(
                    RichText::new("Henüz kayıtlı senaryo yok. Aşağıdan İyimser / Baz / Kötümser senaryoları kaydedin.")
                        .color(pal.text_muted),
                );
            } else {
                egui::ScrollArea::vertical()
                    .id_salt("scenario_list_scroll")
                    .max_height(130.0)
                    .show(ui, |ui| {
                        for (i, sc) in scenarios.iter().enumerate() {
                            let selected = state.scenario_dialog.selected_idx == Some(i);
                            egui::Frame::new()
                                .fill(if selected { pal.btn_active_bg } else { pal.grid_bg })
                                .stroke(egui::Stroke::new(
                                    1.0_f32,
                                    if selected { pal.excel_green_bright } else { pal.ribbon_border },
                                ))
                                .corner_radius(egui::CornerRadius::same(5))
                                .inner_margin(egui::Margin::symmetric(8, 5))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        if ui
                                            .selectable_label(selected, RichText::new(&sc.name).font(bold_font(11.5)))
                                            .clicked()
                                        {
                                            state.scenario_dialog.selected_idx = Some(i);
                                        }
                                        ui.label(
                                            RichText::new(format!("({} hücre)", sc.changes.len()))
                                                .font(crate::theme::regular_font(10.5))
                                                .color(pal.text_muted),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui.small_button("Sil").clicked() {
                                                    delete_idx = Some(i);
                                                }
                                                if fluent_primary_btn(ui, &pal, "Sayfaya Uygula").clicked() {
                                                    apply_idx = Some(i);
                                                }
                                            },
                                        );
                                    });
                                    // G16: Her senaryo kartında açık önizleme (`Hareket!D20: 10 → 20`) göster
                                    let sheet_name = &state.wb.sheets[s_idx].name;
                                    let mut cur_buf = String::new();
                                    let mut preview_parts: Vec<String> = Vec::new();
                                    for &(cr, cc, ref target_v) in sc.changes.iter().take(4) {
                                        state.wb.sheets[s_idx].format_cell_into(
                                            cr as usize,
                                            cc as usize,
                                            &state.wb.string_pool,
                                            &state.wb.style_table,
                                            &mut cur_buf,
                                        );
                                        let cur_s = if cur_buf.trim().is_empty() {
                                            "(Boş)"
                                        } else {
                                            cur_buf.trim()
                                        };
                                        preview_parts.push(format!(
                                            "{}!{}{}: {} → {}",
                                            sheet_name,
                                            col_index_to_letters(cc as usize),
                                            cr + 1,
                                            cur_s,
                                            target_v
                                        ));
                                    }
                                    if !preview_parts.is_empty() {
                                        ui.label(
                                            RichText::new(preview_parts.join("  |  "))
                                                .font(crate::theme::regular_font(10.0))
                                                .color(pal.text_muted),
                                        );
                                    }
                                });
                            ui.add_space(3.0);
                        }
                    });
            }

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);

            // Yeni Senaryo Ekle / Güncelle
            ui.label(
                RichText::new("Yeni Senaryo Kaydet")
                    .font(bold_font(12.0))
                    .color(pal.excel_green_bright),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Senaryo Adı:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.scenario_dialog.new_name)
                        .desired_width(180.0),
                );
                for preset in ["İyimser", "Baz", "Kötümser"] {
                    let r = ui.small_button(preset);
                    if r.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if r.clicked() {
                        state.scenario_dialog.new_name = preset.to_string();
                    }
                }
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new("Değişen Hücreler ve Senaryo Değerleri:")
                    .font(bold_font(10.8))
                    .color(pal.text_muted),
            );
            let mut rm_entry: Option<usize> = None;
            egui::ScrollArea::vertical()
                .id_salt("scenario_entries_scroll")
                .max_height(110.0)
                .show(ui, |ui| {
                    for (idx, (r, c, val)) in state.scenario_dialog.change_entries.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("{}{}", col_index_to_letters(*c as usize), *r + 1))
                                    .font(bold_font(11.0))
                                    .color(pal.excel_green_bright),
                            );
                            ui.add(egui::TextEdit::singleline(val).desired_width(220.0));
                            if ui.small_button("×").clicked() {
                                rm_entry = Some(idx);
                            }
                        });
                    }
                });
            if let Some(rm) = rm_entry {
                state.scenario_dialog.change_entries.remove(rm);
            }
            ui.horizontal(|ui| {
                ui.label("Hücre Ekle:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.scenario_dialog.add_cell_ref)
                        .desired_width(64.0)
                        .hint_text("B2"),
                );
                ui.label("Değer:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.scenario_dialog.add_cell_val)
                        .desired_width(120.0)
                        .hint_text("1500"),
                );
                if fluent_secondary_btn(ui, &pal, "+ Ekle").clicked() {
                    if let Some((r, c)) = parse_a1_ref(state.scenario_dialog.add_cell_ref.trim()) {
                        let val = state.scenario_dialog.add_cell_val.trim().to_string();
                        if let Some(ex) = state
                            .scenario_dialog
                            .change_entries
                            .iter_mut()
                            .find(|(er, ec, _)| *er == r as u32 && *ec == c as u32)
                        {
                            ex.2 = val;
                        } else {
                            state
                                .scenario_dialog
                                .change_entries
                                .push((r as u32, c as u32, val));
                        }
                        state.scenario_dialog.add_cell_ref.clear();
                        state.scenario_dialog.add_cell_val.clear();
                    } else {
                        state.scenario_dialog.error_msg =
                            "Geçerli bir hücre adresi girin (ör. B2)".to_string();
                    }
                }
            });

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Özet Sonuç Hücreleri (isteğe bağlı):");
                ui.add(
                    egui::TextEdit::singleline(&mut state.scenario_dialog.result_cells_input)
                        .desired_width(180.0)
                        .hint_text("ör. B5, C5 (boş = otomatik)"),
                );
            });

            if !state.scenario_dialog.error_msg.is_empty() {
                ui.label(
                    RichText::new(&state.scenario_dialog.error_msg).color(pal.danger_red),
                );
            }

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if fluent_primary_btn(ui, &pal, "Senaryoyu Kaydet").clicked() {
                    save_now = true;
                }
                if !scenarios.is_empty()
                    && fluent_secondary_btn(ui, &pal, "Özet Rapor Oluştur").clicked()
                {
                    build_summary = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "Kapat").clicked() {
                        state.scenario_dialog.open = false;
                    }
                });
            });
        });

    if !open {
        state.scenario_dialog.open = false;
    }
    if let Some(i) = delete_idx {
        if i < state.wb.sheets[s_idx].scenarios.len() {
            state.wb.sheets[s_idx].scenarios.remove(i);
            state.wb.dirty = true;
        }
    }
    if let Some(i) = apply_idx {
        if let Err(e) = state.apply_scenario(i) {
            state.scenario_dialog.error_msg = e;
        } else {
            state.scenario_dialog.error_msg.clear();
        }
    }
    if save_now {
        let name = state.scenario_dialog.new_name.clone();
        let changes = state.scenario_dialog.change_entries.clone();
        match state.save_scenario(name, changes) {
            Ok(()) => state.scenario_dialog.error_msg.clear(),
            Err(e) => state.scenario_dialog.error_msg = e,
        }
    }
    if build_summary {
        let mut res_cells = Vec::new();
        for tok in state
            .scenario_dialog
            .result_cells_input
            .split(|c| c == ',' || c == ';')
        {
            if let Some((r, c)) = parse_a1_ref(tok.trim()) {
                res_cells.push((r as u32, c as u32));
            }
        }
        match state.create_scenario_summary_sheet(&res_cells) {
            Ok(_) => {
                state.scenario_dialog.open = false;
            }
            Err(e) => state.scenario_dialog.error_msg = e,
        }
    }
}

/// Veri Tablosu (1/2 Değişkenli Duyarlılık Matrisi) modalı (`Veri → Veri Tablosu`).
fn draw_data_table_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.data_table_dialog.open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    let mut run_now = false;

    egui::Window::new("Veri Tablosu — Duyarlılık Matrisi")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(450.0);
            ui.label(
                RichText::new("Giriş değerlerini sırayla test ederek formül sonuçlarını duyarlılık tablosuna yazar; orijinal giriş hücreleri korunur.")
                    .font(crate::theme::regular_font(11.0))
                    .color(pal.text_muted),
            );
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                ui.radio_value(&mut state.data_table_dialog.use_two_var, false, "1 Değişkenli Tablo");
                ui.radio_value(&mut state.data_table_dialog.use_two_var, true, "2 Değişkenli Matris");
            });
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                ui.label("Formül Hücresi:    ");
                ui.add(
                    egui::TextEdit::singleline(&mut state.data_table_dialog.formula_cell)
                        .desired_width(90.0)
                        .hint_text("B5"),
                );
                ui.label("Çıktı Başlangıcı:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.data_table_dialog.output_start_cell)
                        .desired_width(90.0)
                        .hint_text("D2"),
                );
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Satır Giriş Hücresi:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.data_table_dialog.row_input_cell)
                        .desired_width(90.0)
                        .hint_text("B2"),
                );
            });
            ui.horizontal(|ui| {
                ui.label("Satır Değerleri:   ");
                ui.add(
                    egui::TextEdit::singleline(&mut state.data_table_dialog.row_values_text)
                        .desired_width(290.0)
                        .hint_text("10, 20, 30, 40, 50"),
                );
            });

            if state.data_table_dialog.use_two_var {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("Sütun Giriş Hücresi:");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.data_table_dialog.col_input_cell)
                            .desired_width(90.0)
                            .hint_text("B3"),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label("Sütun Değerleri:   ");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.data_table_dialog.col_values_text)
                            .desired_width(290.0)
                            .hint_text("0.05, 0.10, 0.15"),
                    );
                });
            }

            if !state.data_table_dialog.error_msg.is_empty() {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(&state.data_table_dialog.error_msg).color(pal.danger_red),
                );
            }

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if fluent_primary_btn(ui, &pal, "Tabloyu Hesapla ve Yaz").clicked() {
                    run_now = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "Kapat").clicked() {
                        state.data_table_dialog.open = false;
                    }
                });
            });
        });

    if !open {
        state.data_table_dialog.open = false;
    }
    if run_now {
        match state.execute_data_table() {
            Ok(_) => {
                state.data_table_dialog.error_msg.clear();
                state.data_table_dialog.open = false;
            }
            Err(e) => {
                state.data_table_dialog.error_msg = e;
            }
        }
    }
}

// ==================== v9.0.0: VERİ ALT TOPLAM, HIZLI SAYFA SEÇİCİ & GİZLİ SAYFALAR ====================

fn draw_subtotal_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.subtotal_dialog.open {
        return;
    }
    let pal = state.palette();
    let s_idx = state.wb.active_sheet;
    let col_n = state.subtotal_dialog.target_cols.len().max(1);

    let mut col_labels: Vec<String> = Vec::with_capacity(col_n);
    let mut buf = String::with_capacity(64);
    for c in 0..col_n {
        let letters = col_index_to_letters(c);
        buf.clear();
        if c < state.wb.sheets[s_idx].col_count() && state.wb.sheets[s_idx].row_count > 0 {
            state.wb.sheets[s_idx].format_cell_into(
                0,
                c,
                &state.wb.string_pool,
                &state.wb.style_table,
                &mut buf,
            );
        }
        let hdr = buf.trim();
        if hdr.is_empty() {
            col_labels.push(format!("Sütun {}", letters));
        } else {
            col_labels.push(format!("{} — {}", letters, hdr));
        }
    }

    const AGG_OPTIONS: [(u8, &str); 5] = [
        (9, "Toplam"),
        (1, "Ortalama"),
        (3, "Say"),
        (5, "Min"),
        (4, "Maks"),
    ];

    let mut open = true;
    let mut apply_now = false;
    let mut remove_now = false;

    egui::Window::new("Alt Toplam")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .fixed_size(egui::vec2(420.0, 350.0))
        .show(ctx, |ui| {
            ui.label(
                RichText::new("Ardışık grupların her değişiminde canlı SUBTOTAL özet satırı ve Genel Toplam ekler.")
                    .color(pal.text_muted),
            );
            ui.add_space(8.0);

            // 1. Her değişiklikte sütunu
            ui.horizontal(|ui| {
                ui.label(RichText::new("Her değişiklikte:").font(bold_font(12.0)));
                let cur_lbl = col_labels
                    .get(state.subtotal_dialog.group_col)
                    .cloned()
                    .unwrap_or_else(|| "Sütun A".to_string());
                egui::ComboBox::from_id_salt("subtotal_group_col_combo")
                    .selected_text(cur_lbl)
                    .width(240.0)
                    .show_ui(ui, |ui| {
                        for (c, lbl) in col_labels.iter().enumerate() {
                            let resp = ui.selectable_value(
                                &mut state.subtotal_dialog.group_col,
                                c,
                                lbl.as_str(),
                            );
                            if resp.hovered() {
                                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                        }
                    });
            });

            ui.add_space(6.0);

            // 2. Fonksiyon Kullan
            ui.horizontal(|ui| {
                ui.label(RichText::new("Fonksiyon Kullan:").font(bold_font(12.0)));
                let cur_fn = AGG_OPTIONS
                    .iter()
                    .find(|&&(code, _)| code == state.subtotal_dialog.agg_func_code)
                    .map(|&(_, name)| name)
                    .unwrap_or("Toplam");
                egui::ComboBox::from_id_salt("subtotal_agg_func_combo")
                    .selected_text(cur_fn)
                    .width(240.0)
                    .show_ui(ui, |ui| {
                        for &(code, name) in &AGG_OPTIONS {
                            let resp = ui.selectable_value(
                                &mut state.subtotal_dialog.agg_func_code,
                                code,
                                name,
                            );
                            if resp.hovered() {
                                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                        }
                    });
            });

            ui.add_space(8.0);
            ui.label(RichText::new("Alt toplam eklenecek sütunlar:").font(bold_font(12.0)));
            ui.add_space(2.0);
            egui::Frame::new()
                .fill(pal.tab_bar_bg)
                .stroke(egui::Stroke::new(1.0_f32, pal.ribbon_border))
                .corner_radius(egui::CornerRadius::same(6))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("subtotal_target_cols_scroll")
                        .max_height(130.0)
                        .show(ui, |ui| {
                            for (c, lbl) in col_labels.iter().enumerate() {
                                if let Some(flag) = state.subtotal_dialog.target_cols.get_mut(c) {
                                    let resp = ui.checkbox(flag, lbl.as_str());
                                    if resp.hovered() {
                                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                                    }
                                }
                            }
                        });
                });

            ui.add_space(6.0);
            let repl_resp = ui.checkbox(
                &mut state.subtotal_dialog.replace_existing,
                "Var olan alt toplamları değiştir",
            );
            if repl_resp.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            }

            if !state.subtotal_dialog.error_msg.is_empty() {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(&state.subtotal_dialog.error_msg).color(pal.danger_red),
                );
            }

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if fluent_danger_btn(ui, &pal, "Alt Toplamları Kaldır").clicked() {
                    remove_now = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_primary_btn(ui, &pal, "Alt Toplamları Uygula").clicked() {
                        apply_now = true;
                    }
                    if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                        state.subtotal_dialog.open = false;
                    }
                });
            });
        });

    if !open {
        state.subtotal_dialog.open = false;
    }
    if remove_now {
        let _ = state.execute_remove_subtotals();
        state.subtotal_dialog.error_msg.clear();
        state.subtotal_dialog.open = false;
    } else if apply_now {
        match state.execute_apply_subtotals() {
            Ok(_) => {
                state.subtotal_dialog.error_msg.clear();
                state.subtotal_dialog.open = false;
            }
            Err(e) => {
                state.subtotal_dialog.error_msg = e;
            }
        }
    }
}

fn draw_sheet_picker_popup(ctx: &egui::Context, state: &mut AppState) {
    if !state.sheet_picker_open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    let mut pick_idx: Option<usize> = None;

    egui::Window::new("Hızlı Sayfa Seçici")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::LEFT_BOTTOM, egui::vec2(12.0, -58.0))
        .fixed_size(egui::vec2(350.0, 320.0))
        .show(ctx, |ui| {
            let search_resp = ui.add(
                egui::TextEdit::singleline(&mut state.sheet_picker_query)
                    .desired_width(ui.available_width())
                    .hint_text("Sayfa ara... (Ctrl+Shift+G)"),
            );
            if state.sheet_picker_query.is_empty() && !search_resp.has_focus() {
                search_resp.request_focus();
            }

            let q_low = state.sheet_picker_query.trim().to_lowercase();
            let matching: Vec<(usize, String, Option<ColorRgb>, usize, bool)> = state
                .wb
                .sheets
                .iter()
                .enumerate()
                .filter(|(_, s)| q_low.is_empty() || s.name.to_lowercase().contains(&q_low))
                .map(|(i, s)| (i, s.name.clone(), s.tab_color, s.row_count, s.hidden))
                .collect();

            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                if let Some(&(first_i, _, _, _, _)) = matching.first() {
                    pick_idx = Some(first_i);
                }
            }

            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "{} / {} sayfa gösteriliyor",
                    matching.len(),
                    state.wb.sheets.len()
                ))
                .size(11.0)
                .color(pal.text_muted),
            );
            ui.add_space(4.0);

            egui::ScrollArea::vertical()
                .id_salt("sheet_picker_list_scroll")
                .max_height(235.0)
                .show(ui, |ui| {
                    for (idx, name, tab_color, rows, is_hidden) in &matching {
                        let is_active = *idx == state.wb.active_sheet;
                        let (r, resp) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 26.0),
                            egui::Sense::click(),
                        );
                        if resp.hovered() {
                            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if is_active {
                            ui.painter().rect_filled(
                                r,
                                egui::CornerRadius::same(6),
                                pal.btn_active_bg,
                            );
                            ui.painter().rect_stroke(
                                r,
                                egui::CornerRadius::same(6),
                                egui::Stroke::new(1.0_f32, pal.btn_active_border),
                                egui::StrokeKind::Inside,
                            );
                        } else if resp.hovered() {
                            ui.painter().rect_filled(
                                r,
                                egui::CornerRadius::same(6),
                                pal.btn_hover_bg,
                            );
                        }

                        // Renkli sekme noktası
                        let dot_col = tab_color
                            .map(|c| Color32::from_rgb(c.r, c.g, c.b))
                            .unwrap_or(if is_active {
                                pal.excel_green_bright
                            } else {
                                pal.text_muted
                            });
                        ui.painter().circle_filled(
                            egui::Pos2::new(r.min.x + 12.0, r.center().y),
                            4.5,
                            dot_col,
                        );

                        let label_txt = if *is_hidden {
                            format!("{} (Gizli)", name)
                        } else {
                            name.clone()
                        };
                        let active_accent_fg = if pal.dark {
                            pal.excel_green_bright
                        } else {
                            pal.solid_accent_bg()
                        };
                        let name_clip = egui::Rect::from_min_max(
                            egui::Pos2::new(r.min.x + 22.0, r.min.y),
                            egui::Pos2::new((r.max.x - 66.0).max(r.min.x + 24.0), r.max.y),
                        );
                        ui.painter()
                            .with_clip_rect(name_clip.intersect(ui.clip_rect()))
                            .text(
                                egui::Pos2::new(r.min.x + 24.0, r.center().y),
                                egui::Align2::LEFT_CENTER,
                                label_txt,
                                if is_active {
                                    bold_font(12.0)
                                } else {
                                    crate::theme::regular_font(12.0)
                                },
                                if is_active {
                                    active_accent_fg
                                } else if *is_hidden {
                                    pal.text_muted
                                } else {
                                    pal.text_primary
                                },
                            );

                        let row_txt = format!("{} satır", rows);
                        let row_clip = egui::Rect::from_min_max(
                            egui::Pos2::new((r.max.x - 66.0).max(r.min.x), r.min.y),
                            r.max,
                        );
                        ui.painter()
                            .with_clip_rect(row_clip.intersect(ui.clip_rect()))
                            .text(
                                egui::Pos2::new(r.max.x - 8.0, r.center().y),
                                egui::Align2::RIGHT_CENTER,
                                row_txt,
                                crate::theme::regular_font(10.5),
                                pal.text_muted,
                            );

                        if resp.clicked() {
                            pick_idx = Some(*idx);
                        }
                    }
                });
        });

    if !open {
        state.sheet_picker_open = false;
    }
    if let Some(idx) = pick_idx {
        state.sheet_picker_open = false;
        state.sheet_picker_query.clear();
        state.switch_sheet_preserving_formula(idx);
    }
}

fn draw_unhide_sheets_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.unhide_sheets_modal_open {
        return;
    }
    let pal = state.palette();
    let hidden: Vec<(usize, String, Option<ColorRgb>)> = state
        .wb
        .sheets
        .iter()
        .enumerate()
        .filter(|(_, s)| s.hidden)
        .map(|(i, s)| (i, s.name.clone(), s.tab_color))
        .collect();

    let mut open = true;
    let mut unhide_one: Option<usize> = None;
    let mut unhide_all = false;

    egui::Window::new("Gizli Sayfaları Göster")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .fixed_size(egui::vec2(340.0, 240.0))
        .show(ctx, |ui| {
            if hidden.is_empty() {
                ui.label(RichText::new("Gizli sayfa bulunmuyor.").color(pal.text_muted));
            } else {
                ui.label(
                    RichText::new("Yeniden görünür yapmak istediğiniz sayfayı seçin:")
                        .color(pal.text_muted),
                );
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .id_salt("unhide_sheets_scroll")
                    .max_height(145.0)
                    .show(ui, |ui| {
                        for (idx, name, tab_col) in &hidden {
                            ui.horizontal(|ui| {
                                let (dot_r, _) =
                                    ui.allocate_exact_size(egui::vec2(14.0, 20.0), egui::Sense::hover());
                                let dc = tab_col
                                    .map(|c| Color32::from_rgb(c.r, c.g, c.b))
                                    .unwrap_or(pal.text_muted);
                                ui.painter().circle_filled(dot_r.center(), 4.5, dc);
                                ui.label(RichText::new(name).font(bold_font(12.0)));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if fluent_primary_btn(ui, &pal, "Göster").clicked() {
                                            unhide_one = Some(*idx);
                                        }
                                    },
                                );
                            });
                            ui.add_space(2.0);
                        }
                    });
            }
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if !hidden.is_empty() && fluent_secondary_btn(ui, &pal, "Tümünü Göster").clicked() {
                    unhide_all = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "Kapat").clicked() {
                        state.unhide_sheets_modal_open = false;
                    }
                });
            });
        });

    if !open {
        state.unhide_sheets_modal_open = false;
    }
    if unhide_all {
        let count = hidden.len();
        for (idx, _, _) in hidden {
            state.wb.unhide_sheet(idx);
        }
        state.sync_formula_bar_from_selection();
        state.status_message = format!("{} gizli sayfa gösterildi", count);
        state.unhide_sheets_modal_open = false;
    } else if let Some(idx) = unhide_one {
        let sname = state.wb.sheets[idx].name.clone();
        state.wb.unhide_sheet(idx);
        state.sync_formula_bar_from_selection();
        state.status_message = format!("Sayfa görünür yapıldı: {}", sname);
        if state.wb.hidden_sheet_indices().is_empty() {
            state.unhide_sheets_modal_open = false;
        }
    }
}

// ==================== v9.4.0 AŞAMA C: YENİ DİYALOGLAR & İLERLEME KARTI ====================

/// 1.000.000 hücre kapasitesi aşıldığında gösterilen Büyük Kopyalama Uyarısı penceresi.
fn draw_large_copy_warning_dialog(ctx: &egui::Context, state: &mut AppState) {
    let Some(warn) = state.large_copy_warning.clone() else {
        return;
    };
    let pal = state.palette();
    let mut copy_values = false;
    let mut cancel = false;
    egui::Window::new("Büyük Kopyalama Uyarısı — 1.000.000 hücre kapasitesi aşıldı")
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(450.0);
            ui.label(
                RichText::new(format!(
                    "Seçtiğiniz aralık {} satır × {} sütun = {} hücre içeriyor.",
                    warn.rows, warn.cols, warn.total_cells
                ))
                .font(bold_font(12.5)),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "Tam formül ve stil sadakatiyle kopyalama kapasitesi 1.000.000 hücredir. \
                     Formüllerinizin sessizce kaybolmaması için işlem durduruldu.",
                )
                .color(pal.text_muted),
            );
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                        cancel = true;
                    }
                    ui.add_space(6.0);
                    if fluent_primary_btn(ui, &pal, "Yalnızca Değerleri Kopyala").clicked() {
                        copy_values = true;
                    }
                });
            });
        });
    if copy_values {
        state.copy_selection_values_only_fallback();
    } else if cancel {
        state.large_copy_warning = None;
        state.status_message = "Büyük kopyalama iptal edildi".to_string();
    }
}

/// Muhasebe: Borç / Alacak ve Otomatik Yürüyen Bakiye penceresi.
fn draw_debit_credit_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.debit_credit_dialog.open {
        return;
    }
    let pal = state.palette();
    let col_count = state.wb.active_sheet().col_count().max(6).min(64);
    let col_labels: Vec<String> = (0..col_count)
        .map(|c| {
            let mut hdr = String::new();
            let sh = state.wb.active_sheet();
            if c < sh.col_count() && sh.row_count > 0 {
                sh.format_cell_into(0, c, &state.wb.string_pool, &state.wb.style_table, &mut hdr);
            }
            if hdr.trim().is_empty() {
                format!("Sütun {}", col_index_to_letters(c))
            } else {
                format!("{} ({})", col_index_to_letters(c), hdr.trim())
            }
        })
        .collect();

    let mut open = true;
    let mut apply = false;
    egui::Window::new("Borç / Alacak & Otomatik Bakiye Hesaplama")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(420.0);
            ui.label(
                RichText::new("Canlı yürüyen bakiye formülleri (=Açılış + Borç - Alacak) ve ₺ #,##0.00 biçimi uygular.")
                    .font(regular_font(11.0))
                    .color(pal.text_muted),
            );
            ui.add_space(8.0);
            egui::Grid::new("anvilgrid_dc_grid")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Borç Sütunu:");
                    egui::ComboBox::from_id_salt("dc_debit_col")
                        .selected_text(
                            col_labels
                                .get(state.debit_credit_dialog.debit_col)
                                .cloned()
                                .unwrap_or_else(|| col_index_to_letters(state.debit_credit_dialog.debit_col)),
                        )
                        .width(230.0)
                        .show_ui(ui, |ui| {
                            for (i, lbl) in col_labels.iter().enumerate() {
                                ui.selectable_value(&mut state.debit_credit_dialog.debit_col, i, lbl);
                            }
                        });
                    ui.end_row();

                    ui.label("Alacak Sütunu:");
                    egui::ComboBox::from_id_salt("dc_credit_col")
                        .selected_text(
                            col_labels
                                .get(state.debit_credit_dialog.credit_col)
                                .cloned()
                                .unwrap_or_else(|| col_index_to_letters(state.debit_credit_dialog.credit_col)),
                        )
                        .width(230.0)
                        .show_ui(ui, |ui| {
                            for (i, lbl) in col_labels.iter().enumerate() {
                                ui.selectable_value(&mut state.debit_credit_dialog.credit_col, i, lbl);
                            }
                        });
                    ui.end_row();

                    ui.label("Hedef Bakiye Sütunu:");
                    egui::ComboBox::from_id_salt("dc_balance_col")
                        .selected_text(
                            col_labels
                                .get(state.debit_credit_dialog.balance_col)
                                .cloned()
                                .unwrap_or_else(|| col_index_to_letters(state.debit_credit_dialog.balance_col)),
                        )
                        .width(230.0)
                        .show_ui(ui, |ui| {
                            for (i, lbl) in col_labels.iter().enumerate() {
                                ui.selectable_value(&mut state.debit_credit_dialog.balance_col, i, lbl);
                            }
                        });
                    ui.end_row();

                    ui.label("Başlangıç Satırı (1-tabanlı):");
                    let mut sr1 = state.debit_credit_dialog.start_row + 1;
                    if ui.add(egui::DragValue::new(&mut sr1).range(1..=1_000_000)).changed() {
                        state.debit_credit_dialog.start_row = sr1.saturating_sub(1);
                    }
                    ui.end_row();

                    ui.label("Bitiş Satırı (1-tabanlı):");
                    let mut er1 = state.debit_credit_dialog.end_row + 1;
                    if ui.add(egui::DragValue::new(&mut er1).range(1..=1_000_000)).changed() {
                        state.debit_credit_dialog.end_row = er1.saturating_sub(1);
                    }
                    ui.end_row();

                    ui.label("Açılış Bakiyesi (₺):");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.debit_credit_dialog.opening_balance_str)
                            .desired_width(160.0),
                    );
                    ui.end_row();
                });

            ui.add_space(6.0);
            ui.checkbox(
                &mut state.debit_credit_dialog.add_grand_total,
                "En alta kalın 'Genel Toplam' satırı ekle",
            );
            if !state.debit_credit_dialog.error_msg.is_empty() {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(&state.debit_credit_dialog.error_msg).color(pal.danger_red),
                );
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                        state.debit_credit_dialog.open = false;
                    }
                    ui.add_space(6.0);
                    if fluent_primary_btn(ui, &pal, "Bakiye Formüllerini Uygula").clicked() {
                        apply = true;
                    }
                });
            });
        });

    if !open {
        state.debit_credit_dialog.open = false;
    }
    if apply {
        match state.apply_debit_credit_balance() {
            Ok(_) => {
                state.debit_credit_dialog.open = false;
            }
            Err(e) => {
                state.debit_credit_dialog.error_msg = e;
            }
        }
    }
}

/// Tek Tıkla KDV & Tevkifat Hesaplayıcı (Muhasebe Paketi) penceresi.
fn draw_vat_tevkifat_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.vat_tevkifat_dialog.open {
        return;
    }
    let pal = state.palette();
    let s_idx = state.wb.active_sheet;
    let col_count = state.wb.sheets[s_idx].col_count().max(12).min(64);
    let mut col_labels: Vec<String> = Vec::with_capacity(col_count);
    let mut buf = String::new();
    for c in 0..col_count {
        buf.clear();
        if c < state.wb.sheets[s_idx].col_count() {
            state.wb.sheets[s_idx].format_cell_into(
                0,
                c,
                &state.wb.string_pool,
                &state.wb.style_table,
                &mut buf,
            );
        }
        let let_s = col_index_to_letters(c);
        if buf.trim().is_empty() {
            col_labels.push(format!("Sütun {}", let_s));
        } else {
            col_labels.push(format!("{} ({})", let_s, buf.trim()));
        }
    }

    let mut open = true;
    let mut apply = false;

    egui::Window::new("KDV & Tevkifat Hesaplayıcı (Muhasebe)")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(440.0);
            ui.label(
                RichText::new(
                    "Tutar sütunundan canlı KDV Hariç/Dahil ve Tevkifat formül sütunları (₺ #,##0.00) üretir.",
                )
                .font(regular_font(11.2))
                .color(pal.text_muted),
            );
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                ui.label(RichText::new("Hesap Yönü:").font(bold_font(11.0)).color(pal.text_muted));
                if fluent_segmented_tab(
                    ui,
                    &pal,
                    "KDV Hariç → Dahil",
                    state.vat_tevkifat_dialog.mode == crate::state::VatCalcMode::ExcludeToInclude,
                )
                .clicked()
                {
                    state.vat_tevkifat_dialog.mode = crate::state::VatCalcMode::ExcludeToInclude;
                }
                if fluent_segmented_tab(
                    ui,
                    &pal,
                    "KDV Dahil → Hariç",
                    state.vat_tevkifat_dialog.mode == crate::state::VatCalcMode::IncludeToExclude,
                )
                .clicked()
                {
                    state.vat_tevkifat_dialog.mode = crate::state::VatCalcMode::IncludeToExclude;
                }
            });
            ui.add_space(8.0);

            egui::Grid::new("anvilgrid_vat_tevkifat_grid")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Kaynak Tutar Sütunu:");
                    egui::ComboBox::from_id_salt("vat_src_col")
                        .selected_text(
                            col_labels
                                .get(state.vat_tevkifat_dialog.source_col)
                                .cloned()
                                .unwrap_or_else(|| {
                                    col_index_to_letters(state.vat_tevkifat_dialog.source_col)
                                }),
                        )
                        .width(230.0)
                        .show_ui(ui, |ui| {
                            for (i, lbl) in col_labels.iter().enumerate() {
                                ui.selectable_value(&mut state.vat_tevkifat_dialog.source_col, i, lbl);
                            }
                        });
                    ui.end_row();

                    ui.label("Hedef Başlangıç Sütunu:");
                    egui::ComboBox::from_id_salt("vat_tgt_col")
                        .selected_text(
                            col_labels
                                .get(state.vat_tevkifat_dialog.target_start_col)
                                .cloned()
                                .unwrap_or_else(|| {
                                    col_index_to_letters(state.vat_tevkifat_dialog.target_start_col)
                                }),
                        )
                        .width(230.0)
                        .show_ui(ui, |ui| {
                            for (i, lbl) in col_labels.iter().enumerate() {
                                ui.selectable_value(
                                    &mut state.vat_tevkifat_dialog.target_start_col,
                                    i,
                                    lbl,
                                );
                            }
                        });
                    ui.end_row();

                    ui.label("KDV Oranı (%):");
                    ui.horizontal(|ui| {
                        for &rate in &[1u32, 10, 20] {
                            let active = state.vat_tevkifat_dialog.vat_rate_pct == rate;
                            let b = ui.add(
                                egui::Button::new(
                                    RichText::new(format!("%{}", rate))
                                        .font(bold_font(11.0))
                                        .color(if active { Color32::WHITE } else { pal.text_primary }),
                                )
                                .fill(if active {
                                    pal.solid_accent_bg()
                                } else {
                                    pal.input_bg
                                })
                                .corner_radius(egui::CornerRadius::same(4))
                                .min_size(egui::vec2(40.0, 22.0)),
                            );
                            if b.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if b.clicked() {
                                state.vat_tevkifat_dialog.vat_rate_pct = rate;
                            }
                        }
                        ui.add(
                            egui::DragValue::new(&mut state.vat_tevkifat_dialog.vat_rate_pct)
                                .range(0..=100)
                                .prefix("%"),
                        );
                    });
                    ui.end_row();

                    ui.label("Tevkifat Oranı:");
                    let tev_label = |n: u32| -> &'static str {
                        match n {
                            0 => "Yok (Tevkifatsız)",
                            2 => "2/10 Tevkifat",
                            3 => "3/10 Tevkifat",
                            4 => "4/10 Tevkifat",
                            5 => "5/10 Tevkifat",
                            7 => "7/10 Tevkifat",
                            9 => "9/10 Tevkifat",
                            _ => "Özel Tevkifat",
                        }
                    };
                    egui::ComboBox::from_id_salt("vat_tevkifat_ratio")
                        .selected_text(tev_label(state.vat_tevkifat_dialog.tevkifat_num))
                        .width(180.0)
                        .show_ui(ui, |ui| {
                            for &n in &[0u32, 2, 3, 4, 5, 7, 9] {
                                ui.selectable_value(
                                    &mut state.vat_tevkifat_dialog.tevkifat_num,
                                    n,
                                    tev_label(n),
                                );
                            }
                        });
                    ui.end_row();

                    ui.label("Başlangıç Satırı (1-tabanlı):");
                    let mut sr1 = state.vat_tevkifat_dialog.start_row + 1;
                    if ui.add(egui::DragValue::new(&mut sr1).range(1..=1_000_000)).changed() {
                        state.vat_tevkifat_dialog.start_row = sr1.saturating_sub(1);
                    }
                    ui.end_row();

                    ui.label("Bitiş Satırı (1-tabanlı):");
                    let mut er1 = state.vat_tevkifat_dialog.end_row + 1;
                    if ui.add(egui::DragValue::new(&mut er1).range(1..=1_000_000)).changed() {
                        state.vat_tevkifat_dialog.end_row = er1.saturating_sub(1);
                    }
                    ui.end_row();
                });

            ui.add_space(6.0);
            ui.checkbox(
                &mut state.vat_tevkifat_dialog.add_grand_total,
                "En alta kalın 'Genel Toplam' satırı ekle",
            );
            if !state.vat_tevkifat_dialog.error_msg.is_empty() {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(&state.vat_tevkifat_dialog.error_msg).color(pal.danger_red),
                );
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                        state.vat_tevkifat_dialog.open = false;
                    }
                    ui.add_space(6.0);
                    if fluent_primary_btn(ui, &pal, "KDV Formüllerini Uygula").clicked() {
                        apply = true;
                    }
                });
            });
        });

    if !open {
        state.vat_tevkifat_dialog.open = false;
    }
    if apply {
        match state.apply_vat_tevkifat() {
            Ok(_) => {
                state.vat_tevkifat_dialog.open = false;
            }
            Err(e) => {
                state.vat_tevkifat_dialog.error_msg = e;
            }
        }
    }
}

/// İki Tablo / Sayfa Karşılaştırma penceresi.
fn draw_compare_sheets_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.compare_sheets_dialog.open {
        return;
    }
    let pal = state.palette();
    let sheet_names: Vec<String> = state.wb.sheets.iter().map(|s| s.name.clone()).collect();
    let mut open = true;
    let mut run_cmp = false;
    let mut do_highlight = false;
    let mut do_export = false;

    egui::Window::new("İki Tablo / Sayfa Karşılaştır")
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_width(660.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_min_width(620.0);
            egui::Grid::new("anvilgrid_cmp_grid")
                .num_columns(4)
                .spacing([8.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Kaynak Sayfa A:");
                    egui::ComboBox::from_id_salt("cmp_sheet_a")
                        .selected_text(
                            sheet_names
                                .get(state.compare_sheets_dialog.sheet_a)
                                .cloned()
                                .unwrap_or_default(),
                        )
                        .width(150.0)
                        .show_ui(ui, |ui| {
                            for (i, nm) in sheet_names.iter().enumerate() {
                                ui.selectable_value(&mut state.compare_sheets_dialog.sheet_a, i, nm);
                            }
                        });
                    ui.label("Aralık A (opsiyonel):");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.compare_sheets_dialog.range_a)
                            .hint_text("ör. A1:F100")
                            .desired_width(120.0),
                    );
                    ui.end_row();

                    ui.label("Hedef Sayfa B:");
                    egui::ComboBox::from_id_salt("cmp_sheet_b")
                        .selected_text(
                            sheet_names
                                .get(state.compare_sheets_dialog.sheet_b)
                                .cloned()
                                .unwrap_or_default(),
                        )
                        .width(150.0)
                        .show_ui(ui, |ui| {
                            for (i, nm) in sheet_names.iter().enumerate() {
                                ui.selectable_value(&mut state.compare_sheets_dialog.sheet_b, i, nm);
                            }
                        });
                    ui.label("Aralık B (opsiyonel):");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.compare_sheets_dialog.range_b)
                            .hint_text("ör. A1:F100")
                            .desired_width(120.0),
                    );
                    ui.end_row();
                });

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.checkbox(
                    &mut state.compare_sheets_dialog.use_key_col,
                    "Anahtar (Key) sütuna göre kayıt eşleştir:",
                );
                if state.compare_sheets_dialog.use_key_col {
                    egui::ComboBox::from_id_salt("cmp_key_col")
                        .selected_text(format!(
                            "Sütun {}",
                            col_index_to_letters(state.compare_sheets_dialog.key_col)
                        ))
                        .width(100.0)
                        .show_ui(ui, |ui| {
                            for c in 0..26 {
                                ui.selectable_value(
                                    &mut state.compare_sheets_dialog.key_col,
                                    c,
                                    format!("Sütun {}", col_index_to_letters(c)),
                                );
                            }
                        });
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_primary_btn(ui, &pal, "Karşılaştır").clicked() {
                        run_cmp = true;
                    }
                });
            });

            if state.compare_sheets_dialog.ran {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let badge = |ui: &mut egui::Ui, lbl: &str, cnt: usize, col: Color32| {
                        egui::Frame::new()
                            .fill(pal.ribbon_outer_bg)
                            .stroke(egui::Stroke::new(1.0_f32, col))
                            .corner_radius(egui::CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(8, 3))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!("{}: {}", lbl, cnt))
                                        .font(bold_font(11.0))
                                        .color(col),
                                );
                            });
                    };
                    let col_only_a = if pal.dark {
                        Color32::from_rgb(248, 113, 113)
                    } else {
                        Color32::from_rgb(185, 28, 28)
                    };
                    let col_only_b = if pal.dark {
                        Color32::from_rgb(96, 165, 250)
                    } else {
                        Color32::from_rgb(29, 78, 216)
                    };
                    let col_diff = if pal.dark {
                        Color32::from_rgb(251, 191, 36)
                    } else {
                        Color32::from_rgb(146, 64, 14)
                    };
                    badge(
                        ui,
                        "Yalnız A'da (Eksik)",
                        state.compare_sheets_dialog.only_a_count,
                        col_only_a,
                    );
                    badge(
                        ui,
                        "Yalnız B'de (Yeni)",
                        state.compare_sheets_dialog.only_b_count,
                        col_only_b,
                    );
                    badge(
                        ui,
                        "Farklı Değerler",
                        state.compare_sheets_dialog.changed_count,
                        col_diff,
                    );
                });

                ui.add_space(6.0);
                if !state.compare_sheets_dialog.diffs.is_empty() {
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.add_sized([120.0, 18.0], egui::Label::new(RichText::new("Durum").font(bold_font(10.5)).color(pal.text_muted)));
                        ui.add_sized([105.0, 18.0], egui::Label::new(RichText::new("Konum").font(bold_font(10.5)).color(pal.text_muted)));
                        ui.add_sized([125.0, 18.0], egui::Label::new(RichText::new("Kaynak A").font(bold_font(10.5)).color(pal.text_muted)));
                        ui.add_sized([125.0, 18.0], egui::Label::new(RichText::new("Hedef B").font(bold_font(10.5)).color(pal.text_muted)));
                        ui.label(RichText::new("Fark").font(bold_font(10.5)).color(pal.text_muted));
                    });
                    egui::ScrollArea::vertical()
                        .id_salt("anvilgrid_cmp_diff_scroll")
                        .max_height(220.0)
                        .show(ui, |ui| {
                            let row_only_a = if pal.dark {
                                Color32::from_rgb(248, 113, 113)
                            } else {
                                Color32::from_rgb(185, 28, 28)
                            };
                            let row_only_b = if pal.dark {
                                Color32::from_rgb(96, 165, 250)
                            } else {
                                Color32::from_rgb(29, 78, 216)
                            };
                            let row_diff = if pal.dark {
                                Color32::from_rgb(251, 191, 36)
                            } else {
                                Color32::from_rgb(146, 64, 14)
                            };
                            for e in state.compare_sheets_dialog.diffs.iter().take(500) {
                                ui.horizontal(|ui| {
                                    let kind_col = match e.kind {
                                        SheetDiffKind::OnlyInA => row_only_a,
                                        SheetDiffKind::OnlyInB => row_only_b,
                                        SheetDiffKind::ValueDiff => row_diff,
                                    };
                                    ui.add_sized(
                                        [120.0, 18.0],
                                        egui::Label::new(
                                            RichText::new(e.kind.label_tr())
                                                .font(bold_font(10.5))
                                                .color(kind_col),
                                        )
                                        .truncate(),
                                    );
                                    ui.add_sized(
                                        [105.0, 18.0],
                                        egui::Label::new(RichText::new(&e.location).font(regular_font(10.8)))
                                            .truncate(),
                                    );
                                    ui.add_sized(
                                        [125.0, 18.0],
                                        egui::Label::new(RichText::new(&e.val_a).font(regular_font(10.8)))
                                            .truncate(),
                                    );
                                    ui.add_sized(
                                        [125.0, 18.0],
                                        egui::Label::new(RichText::new(&e.val_b).font(regular_font(10.8)))
                                            .truncate(),
                                    );
                                    let delta_s = e
                                        .numeric_delta
                                        .map(|d| format!("{:+.2}", d))
                                        .unwrap_or_else(|| "—".to_string());
                                    let accent_fg = if pal.dark {
                                        pal.excel_green_bright
                                    } else {
                                        pal.solid_accent_bg()
                                    };
                                    ui.label(
                                        RichText::new(delta_s)
                                            .font(bold_font(10.5))
                                            .color(accent_fg),
                                    );
                                });
                            }
                        });
                } else {
                    let accent_fg = if pal.dark {
                        pal.excel_green_bright
                    } else {
                        pal.solid_accent_bg()
                    };
                    ui.label(
                        RichText::new(&state.compare_sheets_dialog.status)
                            .font(bold_font(11.5))
                            .color(accent_fg),
                    );
                }

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if !state.compare_sheets_dialog.diffs.is_empty() {
                        if fluent_secondary_btn(ui, &pal, "Farkları Renklendir").clicked() {
                            do_highlight = true;
                        }
                        if fluent_primary_btn(ui, &pal, "Fark Raporunu Yeni Sayfaya Aktar")
                            .clicked()
                        {
                            do_export = true;
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if fluent_secondary_btn(ui, &pal, "Kapat").clicked() {
                            state.compare_sheets_dialog.open = false;
                        }
                    });
                });
            }
        });

    if !open {
        state.compare_sheets_dialog.open = false;
    }
    if run_cmp {
        state.run_compare_sheets();
    }
    if do_highlight {
        state.highlight_compare_diffs();
    }
    if do_export {
        state.export_compare_diffs_to_new_sheet();
        state.compare_sheets_dialog.open = false;
    }
}

/// Formül Koruması: Formül hücresini düz veri/Sil ile değiştirmeden önce gösterilen onay penceresi.
fn draw_formula_overwrite_guard_dialog(ctx: &egui::Context, state: &mut AppState) {
    let Some(pending) = state.pending_formula_overwrite.clone() else {
        return;
    };
    let pal = state.palette();
    let mut confirm = false;
    let mut cancel = false;
    egui::Window::new("Formül Değiştirme Uyarısı")
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_width(430.0);
            match &pending {
                PendingFormulaOverwrite::EditCell {
                    phys_row,
                    col,
                    existing_formula,
                    ..
                } => {
                    let a1 = format!("{}{}", col_index_to_letters(*col), phys_row + 1);
                    ui.label(
                        RichText::new(format!(
                            "Bu hücrede ({}) '{}' formülü var. Değiştirmek istiyor musunuz?",
                            a1, existing_formula
                        ))
                        .font(bold_font(12.0)),
                    );
                }
                PendingFormulaOverwrite::ClearSelection { formula_cells, .. } => {
                    let sample = formula_cells
                        .first()
                        .map(|(r, c, f)| format!("{}{}: {}", col_index_to_letters(*c), r + 1, f))
                        .unwrap_or_default();
                    ui.label(
                        RichText::new(format!(
                            "Seçili aralıkta {} adet formül hücresi var (ör. {}). Silmek istiyor musunuz?",
                            formula_cells.len(),
                            sample
                        ))
                        .font(bold_font(12.0)),
                    );
                }
            }
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "Formül Koruması etkin olduğu için yanlışlıkla silme/üzerine yazma engellendi.",
                )
                .font(regular_font(11.0))
                .color(pal.text_muted),
            );
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                        cancel = true;
                    }
                    ui.add_space(6.0);
                    if fluent_danger_btn(ui, &pal, "Yine de Değiştir").clicked() {
                        confirm = true;
                    }
                });
            });
        });

    if confirm {
        state.confirm_formula_overwrite();
    } else if cancel {
        state.pending_formula_overwrite = None;
        state.status_message = "Formül korundu — değişiklik iptal edildi".to_string();
    }
}

/// Metin Olarak Saklanan Sayıları Algıla & Topluca Dönüştür penceresi.
fn draw_text_numbers_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.text_numbers_dialog.open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    let mut rescan = false;
    let mut convert = false;

    egui::Window::new("Metin Olarak Saklanan Sayıları Dönüştür")
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_width(480.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.set_min_width(450.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Tarama Kapsamı:").font(bold_font(11.0)).color(pal.text_muted));
                if fluent_segmented_tab(
                    ui,
                    &pal,
                    "Seçili Aralık",
                    state.text_numbers_dialog.scope_selection_only,
                )
                .clicked()
                {
                    state.text_numbers_dialog.scope_selection_only = true;
                    rescan = true;
                }
                if fluent_segmented_tab(
                    ui,
                    &pal,
                    "Tüm Etkin Sayfa",
                    !state.text_numbers_dialog.scope_selection_only,
                )
                .clicked()
                {
                    state.text_numbers_dialog.scope_selection_only = false;
                    rescan = true;
                }
            });
            ui.add_space(8.0);
            let cnt = state.text_numbers_dialog.candidates.len();
            if cnt == 0 {
                ui.label(
                    RichText::new("Bu kapsamda metin olarak saklanmış sayı bulunamadı.")
                        .font(regular_font(12.0))
                        .color(pal.text_muted),
                );
            } else {
                let accent_fg = if pal.dark {
                    pal.excel_green_bright
                } else {
                    pal.solid_accent_bg()
                };
                ui.label(
                    RichText::new(format!(
                        "{} adet metin olarak saklanmış sayı tespit edildi (tek Ctrl+Z ile geri alınabilir):",
                        cnt
                    ))
                    .font(bold_font(12.0))
                    .color(accent_fg),
                );
                ui.add_space(6.0);
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("anvilgrid_text_nums_scroll")
                    .max_height(200.0)
                    .show(ui, |ui| {
                        for (r, c, raw, parsed) in state.text_numbers_dialog.candidates.iter().take(100) {
                            let a1 = format!("{}{}", col_index_to_letters(*c), r + 1);
                            ui.horizontal(|ui| {
                                ui.add_sized(
                                    [56.0, 18.0],
                                    egui::Label::new(RichText::new(a1).font(bold_font(11.0)).color(pal.text_muted)),
                                );
                                ui.add_sized(
                                    [160.0, 18.0],
                                    egui::Label::new(RichText::new(format!("\"{}\"", raw)).font(regular_font(11.0)))
                                        .truncate(),
                                );
                                ui.label(RichText::new("→").color(accent_fg));
                                ui.label(
                                    RichText::new(format!("{}", parsed))
                                        .font(bold_font(11.0))
                                        .color(accent_fg),
                                );
                            });
                        }
                    });
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "Kapat").clicked() {
                        state.text_numbers_dialog.open = false;
                    }
                    ui.add_space(6.0);
                    if cnt > 0 && fluent_primary_btn(ui, &pal, "Tümünü Sayıya Dönüştür").clicked() {
                        convert = true;
                    }
                });
            });
        });

    if !open {
        state.text_numbers_dialog.open = false;
    }
    if rescan {
        state.text_numbers_dialog.candidates =
            state.scan_text_stored_numbers(state.text_numbers_dialog.scope_selection_only);
    }
    if convert {
        state.convert_text_stored_numbers();
        state.text_numbers_dialog.open = false;
    }
}

/// Büyük hesaplama / sıralama işlemleri için yüzen Obsidian Bento İşlem İlerlemesi kartı (`%0–%100` + Güvenli İptal).
fn draw_bg_progress_card(ctx: &egui::Context, state: &mut AppState) {
    let Some(ref bg) = state.bg_progress else {
        return;
    };
    let pal = state.palette();
    let tenths = bg
        .progress_tenths
        .load(std::sync::atomic::Ordering::Relaxed)
        .min(1000);
    let pct_int = tenths / 10;
    let frac = tenths as f32 / 1000.0;
    let elapsed_s = bg.started_at.elapsed().as_secs_f32();
    let cancelling = bg.cancel_flag.load(std::sync::atomic::Ordering::Relaxed);
    let title = bg.title.clone();
    let mut click_cancel = false;

    egui::Area::new(egui::Id::new("anvilgrid_bg_progress_card"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::RIGHT_BOTTOM, [-18.0, -64.0])
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(pal.ribbon_card_bg)
                .stroke(egui::Stroke::new(1.2_f32, pal.excel_green_bright))
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::same(12))
                .shadow(egui::Shadow {
                    offset: [0, 8],
                    blur: 22,
                    spread: 0,
                    color: Color32::from_black_alpha(if pal.dark { 170 } else { 48 }),
                })
                .show(ui, |ui| {
                    ui.set_width(300.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("İşlem İlerlemesi")
                                .font(bold_font(12.0))
                                .color(pal.text_primary),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let pct_fg = if pal.dark {
                                pal.excel_green_bright
                            } else {
                                pal.solid_accent_bg()
                            };
                            ui.label(
                                RichText::new(format!("%{}", pct_int))
                                    .font(bold_font(13.0))
                                    .color(pct_fg),
                            );
                        });
                    });
                    ui.label(
                        RichText::new(&title)
                            .font(regular_font(11.0))
                            .color(pal.text_muted),
                    );
                    ui.add_space(6.0);
                    let (bar_r, _) = ui.allocate_exact_size(egui::vec2(296.0, 8.0), egui::Sense::hover());
                    ui.painter().rect_filled(bar_r, 4.0, pal.ribbon_outer_bg);
                    let fill_w = (bar_r.width() * frac).max(6.0);
                    let fill_r = egui::Rect::from_min_size(bar_r.min, egui::vec2(fill_w, bar_r.height()));
                    ui.painter().rect_filled(fill_r, 4.0, pal.excel_green_bright);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("Geçen süre: {:.1} sn", elapsed_s))
                                .font(regular_font(10.5))
                                .color(pal.text_muted),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if cancelling {
                                ui.label(
                                    RichText::new("İptal ediliyor...")
                                        .font(bold_font(10.5))
                                        .color(pal.danger_red),
                                );
                            } else if fluent_danger_btn(ui, &pal, "Güvenli İptal (Esc)").clicked() {
                                click_cancel = true;
                            }
                        });
                    });
                });
        });

    if click_cancel {
        state.cancel_active_bg_job();
    }
}
