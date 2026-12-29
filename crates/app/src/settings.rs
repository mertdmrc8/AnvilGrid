//! MS Excel 365 "Seçenekler / Ayarlar" (`Ctrl+,`) penceresi.
//!
//! Sol kategori kenar çubuğu (Genel & Tema, Formüller, Kaydet, Gelişmiş, Hakkında) ve
//! sağ içerik panelinden oluşur. Tüm değişiklikler anında canlı olarak uygulanır ve
//! `%LOCALAPPDATA%\AnvilGrid\settings.json` dosyasına kalıcı olarak kaydedilir.

use egui::{Align2, CornerRadius, Frame, Margin, Pos2, Rect, Sense, Stroke, Ui, Vec2};

use crate::persistence::{AppSettings, CalcMode, DefaultSaveFormat, EnterMoveDirection};
use crate::state::AppState;
use crate::theme::{
    bold_font, fluent_danger_btn, fluent_primary_btn, fluent_secondary_btn, regular_font,
    ExcelPalette, ThemeMode,
};
use crate::updater;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SettingsCategory {
    #[default]
    General,
    Formulas,
    Save,
    Advanced,
    About,
}

impl SettingsCategory {
    const ALL: &'static [SettingsCategory] = &[
        SettingsCategory::General,
        SettingsCategory::Formulas,
        SettingsCategory::Save,
        SettingsCategory::Advanced,
        SettingsCategory::About,
    ];

    fn label_tr(self) -> &'static str {
        match self {
            SettingsCategory::General => "Genel ve Tema",
            SettingsCategory::Formulas => "Formüller",
            SettingsCategory::Save => "Kaydet ve Kurtar",
            SettingsCategory::Advanced => "Gelişmiş",
            SettingsCategory::About => "Hakkında ve Güncelleme",
        }
    }
}

/// Ayarlar / Seçenekler modal penceresini çizer.
pub fn draw_settings_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.settings_open {
        return;
    }

    if !ctx.memory(|m| m.any_popup_open())
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        state.settings_open = false;
        return;
    }

    let pal = state.palette();
    let mut open = state.settings_open;
    let mut close_clicked = false;
    let mut changed = false;

    // Ekran boyutuna göre kesin sabit pencere boyutu — egui geri-besleme döngüsüyle
    // kendi kendine büyüme hatasını %100 engeller!
    let screen = ctx.screen_rect();
    let win_w = (screen.width() - 48.0).clamp(560.0, 740.0).floor();
    let win_h = (screen.height() - 72.0).clamp(400.0, 540.0).floor();
    let body_h = (win_h - 94.0).max(220.0);
    let right_w = (win_w - 174.0 - 44.0).max(320.0);

    egui::Window::new("AnvilGrid Ayarlar")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .fixed_size(Vec2::new(win_w, win_h))
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .frame(
            Frame::window(&ctx.style())
                .fill(pal.ribbon_card_bg)
                .stroke(Stroke::new(1.0_f32, pal.ribbon_border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(12)),
        )
        .show(ctx, |ui| {
            ui.set_min_size(Vec2::new(win_w - 24.0, win_h - 48.0));
            ui.set_max_size(Vec2::new(win_w - 24.0, win_h - 48.0));
            ui.horizontal(|ui| {
                // SOL KATEGORİ KENAR ÇUBUĞU (MS Excel Seçenekleri stili)
                ui.vertical(|ui| {
                    ui.set_width(174.0);
                    ui.set_min_height(body_h);
                    Frame::new()
                        .fill(pal.ribbon_outer_bg)
                        .stroke(Stroke::new(1.0_f32, pal.ribbon_border))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(6))
                        .show(ui, |ui| {
                            ui.set_width(160.0);
                            ui.set_min_height((body_h - 12.0).max(188.0));
                            ui.label(
                                egui::RichText::new("Kategoriler")
                                    .font(bold_font(11.0))
                                    .color(pal.text_muted),
                            );
                            ui.add_space(6.0);
                            for &cat in SettingsCategory::ALL {
                                let selected = state.settings_category == cat;
                                let (r, resp) = ui.allocate_exact_size(
                                    Vec2::new(158.0, 30.0),
                                    Sense::click(),
                                );
                                if resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if selected {
                                    ui.painter().rect_filled(
                                        r,
                                        CornerRadius::same(6),
                                        pal.btn_active_bg,
                                    );
                                    let bar = Rect::from_min_size(
                                        Pos2::new(r.min.x + 2.0, r.min.y + 5.0),
                                        Vec2::new(3.0, r.height() - 10.0),
                                    );
                                    ui.painter().rect_filled(bar, 1.5, pal.excel_green_bright);
                                } else if resp.hovered() {
                                    ui.painter().rect_filled(
                                        r,
                                        CornerRadius::same(6),
                                        pal.btn_hover_bg,
                                    );
                                }
                                ui.painter().text(
                                    Pos2::new(r.min.x + 12.0, r.center().y.round()),
                                    Align2::LEFT_CENTER,
                                    cat.label_tr(),
                                    if selected {
                                        bold_font(12.0)
                                    } else {
                                        regular_font(12.0)
                                    },
                                    if selected {
                                        pal.excel_green_bright
                                    } else {
                                        pal.text_primary
                                    },
                                );
                                if resp.clicked() {
                                    state.settings_category = cat;
                                }
                                ui.add_space(2.0);
                            }
                        });
                });

                ui.add_space(10.0);

                // SAĞ İÇERİK PANELİ (sabit hesaplı genişlik — pencereyi itip büyütmez!)
                ui.vertical(|ui| {
                    ui.set_width(right_w);
                    egui::ScrollArea::vertical()
                        .id_salt("anvilgrid_settings_body")
                        .max_height(body_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_width((right_w - 14.0).max(280.0));
                            match state.settings_category {
                                SettingsCategory::General => {
                                    changed |= draw_general_tab(ui, &pal, state);
                                }
                                SettingsCategory::Formulas => {
                                    changed |= draw_formulas_tab(ui, &pal, state);
                                }
                                SettingsCategory::Save => {
                                    changed |= draw_save_tab(ui, &pal, state);
                                }
                                SettingsCategory::Advanced => {
                                    changed |= draw_advanced_tab(ui, &pal, state);
                                }
                                SettingsCategory::About => {
                                    changed |= draw_about_tab(ui, &pal, state);
                                }
                            }
                        });
                });
            });

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if fluent_danger_btn(ui, &pal, "Varsayılanlara Sıfırla").clicked() {
                    state.reset_settings_to_default();
                    changed = false; // reset_settings_to_default zaten kaydetti
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_primary_btn(ui, &pal, "Tamam").clicked() {
                        close_clicked = true;
                    }
                    ui.label(
                        egui::RichText::new("Değişiklikler otomatik kaydedilir")
                            .font(regular_font(11.0))
                            .color(pal.text_muted),
                    );
                });
            });
        });

    if changed {
        state.apply_and_save_settings();
    }
    state.settings_open = open && !close_clicked;
}

fn section_heading(ui: &mut Ui, pal: &ExcelPalette, title: &str) {
    ui.label(
        egui::RichText::new(title)
            .font(bold_font(13.0))
            .color(pal.excel_green_bright),
    );
    ui.add_space(4.0);
}

fn draw_general_tab(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) -> bool {
    let mut changed = false;

    section_heading(ui, pal, "Ofis Teması (Görünüm)");
    ui.label(
        egui::RichText::new("AnvilGrid arayüzü için tercih ettiğiniz temayı seçin:")
            .font(regular_font(11.5))
            .color(pal.text_muted),
    );
    ui.add_space(6.0);

    // 5 Canlı Önizlemeli Tema Kartı
    for &mode in ThemeMode::ALL {
        let selected = state.settings.theme == mode;
        let preview = ExcelPalette::for_mode(mode);
        let card_w = (ui.available_width() - 4.0).max(320.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(card_w, 46.0), Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let bg = if selected {
            pal.btn_active_bg
        } else if resp.hovered() {
            pal.btn_hover_bg
        } else {
            pal.ribbon_outer_bg
        };
        let stroke_col = if selected {
            pal.excel_green_bright
        } else {
            pal.ribbon_border
        };
        ui.painter().rect_filled(rect, CornerRadius::same(7), bg);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(7),
            Stroke::new(if selected { 1.6_f32 } else { 1.0_f32 }, stroke_col),
            egui::StrokeKind::Inside,
        );

        // Mini canlı tema pencere önizlemesi (48×30 px)
        let sw = Rect::from_min_size(Pos2::new(rect.min.x + 10.0, rect.min.y + 8.0), Vec2::new(48.0, 30.0));
        ui.painter().rect_filled(sw, CornerRadius::same(4), preview.grid_bg);
        let sw_top = Rect::from_min_max(sw.min, Pos2::new(sw.max.x, sw.min.y + 8.0));
        ui.painter().rect_filled(sw_top, CornerRadius::same(2), preview.title_bg);
        let sw_rib = Rect::from_min_max(
            Pos2::new(sw.min.x + 2.0, sw.min.y + 9.0),
            Pos2::new(sw.max.x - 2.0, sw.min.y + 15.0),
        );
        ui.painter().rect_filled(sw_rib, CornerRadius::same(2), preview.ribbon_card_bg);
        let sw_sel = Rect::from_min_size(Pos2::new(sw.min.x + 6.0, sw.min.y + 18.0), Vec2::new(16.0, 8.0));
        ui.painter().rect_filled(sw_sel, 1.0, preview.selection_fill);
        ui.painter().rect_stroke(
            sw_sel,
            1.0,
            Stroke::new(1.0_f32, preview.excel_green_bright),
            egui::StrokeKind::Inside,
        );
        ui.painter().rect_stroke(
            sw,
            CornerRadius::same(4),
            Stroke::new(1.0_f32, preview.ribbon_border),
            egui::StrokeKind::Inside,
        );

        ui.painter().text(
            Pos2::new(sw.max.x + 12.0, rect.min.y + 15.0),
            Align2::LEFT_CENTER,
            mode.label_tr(),
            bold_font(12.0),
            if selected {
                pal.excel_green_bright
            } else {
                pal.text_primary
            },
        );
        let desc_clip = Rect::from_min_max(
            Pos2::new(sw.max.x + 12.0, rect.min.y),
            Pos2::new((rect.max.x - 56.0).max(sw.max.x + 24.0), rect.max.y),
        );
        ui.painter()
            .with_clip_rect(desc_clip.intersect(ui.clip_rect()))
            .text(
            Pos2::new(sw.max.x + 12.0, rect.min.y + 32.0),
            Align2::LEFT_CENTER,
            mode.desc_tr(),
            regular_font(10.5),
            pal.text_muted,
        );

        if selected {
            ui.painter().text(
                Pos2::new(rect.max.x - 14.0, rect.center().y),
                Align2::RIGHT_CENTER,
                "Aktif",
                bold_font(11.0),
                pal.excel_green_bright,
            );
        }

        if resp.clicked() && !selected {
            state.settings.theme = mode;
            changed = true;
        }
        ui.add_space(4.0);
    }

    ui.add_space(10.0);
    section_heading(ui, pal, "Yeni Çalışma Kitabı Oluşturulurken");

    // Varsayılan yazı tipi (her seçenek kendi gerçek yazı tipiyle önizlemeli!)
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Varsayılan yazı tipi:").font(regular_font(12.0)));
        let common_fonts = [
            "Segoe UI",
            "Calibri",
            "Aptos Narrow",
            "Aptos",
            "Arial",
            "Consolas",
            "Times New Roman",
            "Georgia",
            "Verdana",
            "Tahoma",
        ];
        let mut budget = 10usize;
        let sel_fid = state
            .fonts
            .resolve_preview_font(&state.settings.default_font_name, 13.0, &mut budget);
        egui::ComboBox::from_id_salt("settings_default_font")
            .selected_text(
                egui::RichText::new(&state.settings.default_font_name).font(sel_fid),
            )
            .width(195.0)
            .show_ui(ui, |ui| {
                for f in common_fonts {
                    let fid = state.fonts.resolve_preview_font(f, 13.5, &mut budget);
                    if ui
                        .selectable_value(
                            &mut state.settings.default_font_name,
                            f.to_string(),
                            egui::RichText::new(format!("{}  (AaBb)", f)).font(fid),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                }
            });
    });

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Varsayılan yazı boyutu:").font(regular_font(12.0)));
        egui::ComboBox::from_id_salt("settings_default_font_size")
            .selected_text(format!("{} pt", state.settings.default_font_size))
            .width(90.0)
            .show_ui(ui, |ui| {
                for sz in [8u8, 9, 10, 11, 12, 14, 16, 18, 20] {
                    if ui
                        .selectable_value(&mut state.settings.default_font_size, sz, format!("{} pt", sz))
                        .changed()
                    {
                        changed = true;
                    }
                }
            });
    });

    // Canlı varsayılan yazı tipi önizleme kartı
    ui.add_space(6.0);
    let mut prev_budget = 2usize;
    let prev_px = (state.settings.default_font_size as f32 * 1.2).clamp(11.0, 22.0);
    let prev_fid = state.fonts.resolve_preview_font(
        &state.settings.default_font_name,
        prev_px,
        &mut prev_budget,
    );
    egui::Frame::new()
        .fill(pal.grid_bg)
        .stroke(egui::Stroke::new(1.0_f32, pal.ribbon_border))
        .corner_radius(egui::CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(format!(
                    "Canlı Önizleme — {} ({} pt)",
                    state.settings.default_font_name, state.settings.default_font_size
                ))
                .font(regular_font(10.0))
                .color(pal.text_muted),
            );
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new(
                    "AaBbCcÇçĞğİıÖöŞşÜü — Bütçe Toplamı: 125.450,00 ₺",
                )
                .font(prev_fid)
                .color(pal.text_primary),
            );
        });

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Yeni kitaba eklenecek sayfa sayısı:").font(regular_font(12.0)));
        if ui
            .add(egui::DragValue::new(&mut state.settings.default_sheet_count).range(1..=5))
            .changed()
        {
            changed = true;
        }
    });

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Varsayılan yakınlaştırma:").font(regular_font(12.0)));
        if ui
            .add(
                egui::Slider::new(&mut state.settings.default_zoom_pct, 50..=250)
                    .step_by(10.0)
                    .suffix("%"),
            )
            .changed()
        {
            state.zoom = (state.settings.default_zoom_pct as f32 / 100.0).clamp(0.5, 2.5);
            changed = true;
        }
    });

    ui.add_space(12.0);
    section_heading(ui, pal, "Varsayılan Program");
    ui.label(
        egui::RichText::new(
            "AnvilGrid'i desteklenen elektronik tablo dosya türleri için varsayılan uygulama olarak kaydedin:",
        )
        .font(regular_font(11.5))
        .color(pal.text_muted),
    );
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
        for ext in SUPPORTED_DEFAULT_EXTENSIONS {
            Frame::new()
                .fill(pal.grid_bg)
                .stroke(Stroke::new(1.0_f32, pal.ribbon_border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(8, 2))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(*ext)
                            .font(bold_font(10.5))
                            .color(pal.excel_green_bright),
                    );
                });
        }
    });
    ui.add_space(6.0);
    if fluent_primary_btn(ui, pal, "AnvilGrid'i Varsayılan Program Olarak Ayarla").clicked() {
        match register_as_default_app() {
            Ok(msg) => {
                state.status_message = msg;
            }
            Err(err) => {
                state.status_message = format!("Varsayılan program kaydı hatası: {}", err);
            }
        }
    }

    changed
}

fn draw_formulas_tab(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) -> bool {
    let mut changed = false;

    section_heading(ui, pal, "Hesaplama Seçenekleri");
    ui.label(
        egui::RichText::new("Çalışma kitabı hesaplama modu:")
            .font(regular_font(12.0))
            .color(pal.text_muted),
    );
    for mode in [CalcMode::Automatic, CalcMode::Manual] {
        if ui
            .radio_value(&mut state.settings.calc_mode, mode, mode.label_tr())
            .changed()
        {
            if mode == CalcMode::Automatic && state.needs_recalc {
                let _ = anvilgrid_formula::FormulaEngine::recalculate_all(&mut state.wb);
                state.needs_recalc = false;
                state.sync_formula_bar_from_selection();
            }
            changed = true;
        }
    }
    ui.add_space(4.0);
    if fluent_secondary_btn(ui, pal, "Şimdi Tüm Formülleri Hesapla (F9)").clicked() {
        let rep = anvilgrid_formula::FormulaEngine::recalculate_all(&mut state.wb);
        state.needs_recalc = false;
        state.sync_formula_bar_from_selection();
        state.status_message = format!("{} formül yeniden hesaplandı", rep.evaluated_cells);
    }

    ui.add_space(12.0);
    section_heading(ui, pal, "Formüllerle Çalışma");
    if ui
        .checkbox(
            &mut state.settings.turkish_formulas,
            "Türkçe formül adlarını ve ';' ayırıcısını kullan (TOPLA, EĞER, DÜŞEYARA)",
        )
        .changed()
    {
        changed = true;
    }
    if ui
        .checkbox(
            &mut state.settings.formula_autocomplete,
            "Formül Otomatik Tamamlama ve canlı parametre ipucu çubuğunu göster",
        )
        .changed()
    {
        changed = true;
    }
    if ui
        .checkbox(
            &mut state.settings.show_formulas,
            "Hücrelerde hesaplanan sonuçlar yerine formülleri göster (Ctrl+~)",
        )
        .changed()
    {
        changed = true;
    }
    if ui
        .checkbox(
            &mut state.settings.formula_overwrite_guard,
            "Formül Koruması: Formül hücresinin üzerine düz veri yazarken / silerken onay sor",
        )
        .changed()
    {
        changed = true;
    }

    ui.add_space(12.0);
    section_heading(ui, pal, "Formül Bellek Yönetimi");
    ui.label(
        egui::RichText::new(
            "AnvilGrid 50.000+ formülde anlık (~2 ms) tepki için ayrıştırılmış AST/DAG önbelleği tutar. \
             0 formüllü dosyalarda önbellek hiç bellek kullanmaz.",
        )
        .font(regular_font(11.0))
        .color(pal.text_muted),
    );
    ui.add_space(4.0);
    if fluent_secondary_btn(ui, pal, "Formül AST/DAG Önbelleğini Temizle").clicked() {
        anvilgrid_formula::FormulaEngine::invalidate_cache();
        state.refresh_ram_usage();
        state.status_message = "Formül önbelleği temizlendi".to_string();
    }

    changed
}

fn draw_save_tab(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) -> bool {
    let mut changed = false;

    section_heading(ui, pal, "Çalışma Kitaplarını Kaydet");
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Dosyaları şu biçimde kaydet:").font(regular_font(12.0)));
        egui::ComboBox::from_id_salt("settings_default_save_fmt")
            .selected_text(state.settings.default_save_format.label_tr())
            .width(260.0)
            .show_ui(ui, |ui| {
                for fmt in [DefaultSaveFormat::Xlsx, DefaultSaveFormat::Csv] {
                    if ui
                        .selectable_value(&mut state.settings.default_save_format, fmt, fmt.label_tr())
                        .changed()
                    {
                        changed = true;
                    }
                }
            });
    });

    ui.add_space(10.0);
    section_heading(ui, pal, "Otomatik Kurtarma (AutoRecover)");
    if ui
        .checkbox(
            &mut state.settings.autorecover_enabled,
            "Otomatik Kurtarma bilgilerini periyodik olarak kaydet",
        )
        .changed()
    {
        changed = true;
    }
    ui.add_enabled_ui(state.settings.autorecover_enabled, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Kayıt sıklığı (dakika):").font(regular_font(12.0)));
            if ui
                .add(egui::DragValue::new(&mut state.settings.autorecover_minutes).range(1..=30))
                .changed()
            {
                changed = true;
            }
        });
    });
    ui.label(
        egui::RichText::new(format!(
            "Kurtarma klasörü: {}",
            crate::persistence::app_data_dir().display()
        ))
        .font(regular_font(10.5))
        .color(pal.text_muted),
    );

    ui.add_space(10.0);
    section_heading(ui, pal, "Çıkış Koruması");
    if ui
        .checkbox(
            &mut state.settings.prompt_save_on_close,
            "Kaydedilmemiş değişiklik varsa kapatırken 'Kaydedilsin mi?' uyarısı göster",
        )
        .changed()
    {
        changed = true;
    }

    changed
}

fn draw_advanced_tab(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) -> bool {
    let mut changed = false;

    section_heading(ui, pal, "Düzenleme Seçenekleri");
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("Enter tuşuna bastıktan sonra seçimi taşı:")
                .font(regular_font(12.0)),
        );
        egui::ComboBox::from_id_salt("settings_enter_dir")
            .selected_text(state.settings.enter_move_dir.label_tr())
            .width(190.0)
            .show_ui(ui, |ui| {
                for &dir in EnterMoveDirection::ALL {
                    if ui
                        .selectable_value(&mut state.settings.enter_move_dir, dir, dir.label_tr())
                        .changed()
                    {
                        changed = true;
                    }
                }
            });
    });

    ui.add_space(6.0);
    if ui
        .checkbox(
            &mut state.settings.enable_fill_handle_and_drag,
            "Doldurma tutamacını (Fill Handle) ve hücre kenarından sürükleyip bırakmayı etkinleştir",
        )
        .changed()
    {
        changed = true;
    }

    ui.add_space(12.0);
    section_heading(ui, pal, "Görüntüleme Seçenekleri");
    if ui
        .checkbox(&mut state.settings.show_formula_bar, "Formül çubuğunu göster")
        .changed()
    {
        changed = true;
    }
    if ui
        .checkbox(&mut state.settings.show_gridlines, "Kılavuz çizgilerini göster")
        .changed()
    {
        changed = true;
    }
    if ui
        .checkbox(&mut state.settings.show_headers, "Satır ve sütun başlıklarını göster")
        .changed()
    {
        changed = true;
    }
    if ui
        .checkbox(&mut state.settings.show_status_bar, "Alt durum çubuğunu göster")
        .changed()
    {
        changed = true;
    }
    if ui
        .checkbox(
            &mut state.settings.highlight_active_crosshair,
            "Aktif satır ve sütun çapraz odak vurgusunu göster",
        )
        .changed()
    {
        changed = true;
    }

    changed
}

fn draw_about_tab(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) -> bool {
    let mut changed = false;

    section_heading(ui, pal, "AnvilGrid — Anvil Forge");
    ui.label(
        egui::RichText::new(format!("Sürüm: v{}", updater::CURRENT_VERSION))
            .font(bold_font(12.5))
            .color(pal.text_primary),
    );
    ui.label(
        egui::RichText::new(
            "Anvil Forge ekosisteminin saf Rust (egui / glow) tabanlı, ultra düşük RAM tüketimli, \
             modern OOXML (.xlsx) uyumlu elektronik tablo uygulaması.",
        )
        .font(regular_font(11.5))
        .color(pal.text_muted),
    );
    ui.add_space(6.0);
    let est_mb = state.wb.estimated_heap_bytes() as f64 / (1024.0 * 1024.0);
    ui.label(
        egui::RichText::new(format!(
            "Anlık Bellek: {:.1} MB (Veri motoru: {:.2} MB)  |  Kurulu Fontlar: {}",
            state.last_ram_mb,
            est_mb,
            state.fonts.family_names.len()
        ))
        .font(regular_font(11.5))
        .color(pal.excel_green_bright),
    );
    ui.label(
        egui::RichText::new("GitHub Deposu: https://github.com/mertdmrc8/AnvilGrid")
            .font(regular_font(11.5))
            .color(pal.text_muted),
    );

    ui.add_space(12.0);
    section_heading(ui, pal, "Otomatik Güncelleme");
    if ui
        .checkbox(
            &mut state.settings.auto_check_updates,
            "Uygulama açılışında GitHub Releases üzerinden yeni sürümü otomatik denetle",
        )
        .changed()
    {
        changed = true;
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if fluent_primary_btn(ui, pal, "Şimdi Güncellemeleri Denetle").clicked() {
            state.update_status = "GitHub kontrol ediliyor...".to_string();
            state.update_modal_open = true;
            updater::check_for_updates_async(state.update_tx.clone(), ui.ctx().clone());
        }
        if fluent_secondary_btn(ui, pal, "Geri Bildirim / Sorun Bildir").clicked() {
            state.settings_open = false;
            state.feedback_dialog.open = true;
        }
    });

    changed
}

/// Desteklenen varsayılan dosya uzantıları.
pub const SUPPORTED_DEFAULT_EXTENSIONS: &[&str] = &[
    ".xlsx", ".xlsm", ".xltx", ".xltm", ".xls", ".xlt", ".xlsb", ".ods", ".csv", ".tsv",
];

/// Windows `\\?\` / `\\?\UNC\` uzun yol önekini kayıt defteri uyumluluğu için temizler.
fn strip_win32_verbatim_prefix(path: &std::path::Path) -> String {
    let s = path.to_string_lossy();
    if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{}", unc)
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        s.into_owned()
    }
}

/// Belgelenmiş kullanıcı bazlı (`HKCU`) Windows dosya ilişkilendirme kayıt planını üretir (UAC gerektirmez).
/// Her öğe: `(reg_key, value_name, value_data)` — `value_name` boşsa varsayılan `(Default)` değerdir.
/// `RegisteredApplications` anahtarı, tüm ProgID ve uzantı kayıtları başarılı olduktan sonra EN SON yazılır!
pub fn default_app_registry_entries(exe_path: &std::path::Path) -> Vec<(String, String, String)> {
    let exe_str = strip_win32_verbatim_prefix(exe_path);
    let prog_id = "AnvilGrid.Spreadsheet";
    let mut entries: Vec<(String, String, String)> = vec![
        (
            format!(r"HKCU\Software\Classes\{}", prog_id),
            String::new(),
            "AnvilGrid Elektronik Tablo".to_string(),
        ),
        (
            format!(r"HKCU\Software\Classes\{}\DefaultIcon", prog_id),
            String::new(),
            format!("\"{}\",0", exe_str),
        ),
        (
            format!(r"HKCU\Software\Classes\{}\shell\open\command", prog_id),
            String::new(),
            format!("\"{}\" \"%1\"", exe_str),
        ),
        (
            r"HKCU\Software\AnvilGrid\Capabilities".to_string(),
            "ApplicationName".to_string(),
            "AnvilGrid".to_string(),
        ),
        (
            r"HKCU\Software\AnvilGrid\Capabilities".to_string(),
            "ApplicationDescription".to_string(),
            "Ultra düşük RAM tüketimli, modern elektronik tablo uygulaması".to_string(),
        ),
    ];

    for &ext in SUPPORTED_DEFAULT_EXTENSIONS {
        entries.push((
            format!(r"HKCU\Software\Classes\{}\OpenWithProgids", ext),
            prog_id.to_string(),
            String::new(),
        ));
        entries.push((
            r"HKCU\Software\AnvilGrid\Capabilities\FileAssociations".to_string(),
            ext.to_string(),
            prog_id.to_string(),
        ));
    }

    // RegisteredApplications en sona yazılır → kısmi hata durumunda yarım uygulama kaydı oluşmaz!
    entries.push((
        r"HKCU\Software\RegisteredApplications".to_string(),
        "AnvilGrid".to_string(),
        r"Software\AnvilGrid\Capabilities".to_string(),
    ));

    entries
}

#[cfg(target_os = "windows")]
mod win_reg {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    type Hkey = isize;
    const HKEY_CURRENT_USER: Hkey = -2147483647isize; // 0x8000_0001
    const KEY_SET_VALUE: u32 = 0x0002;
    const KEY_CREATE_SUB_KEY: u32 = 0x0004;
    const REG_SZ: u32 = 1;
    const SHCNE_ASSOCCHANGED: i32 = 0x0800_0000;
    const SHCNF_IDLIST: u32 = 0x0000;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegCreateKeyExW(
            hkey: Hkey,
            subkey: *const u16,
            reserved: u32,
            class: *const u16,
            options: u32,
            sam_desired: u32,
            security_attrs: *const core::ffi::c_void,
            result: *mut Hkey,
            disposition: *mut u32,
        ) -> i32;
        fn RegSetValueExW(
            hkey: Hkey,
            value_name: *const u16,
            reserved: u32,
            dw_type: u32,
            data: *const u8,
            cb_data: u32,
        ) -> i32;
        fn RegCloseKey(hkey: Hkey) -> i32;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHChangeNotify(
            event_id: i32,
            flags: u32,
            item1: *const core::ffi::c_void,
            item2: *const core::ffi::c_void,
        );
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    pub fn write_hkcu_sz(full_key: &str, value_name: &str, data: &str) -> Result<(), String> {
        let subkey = full_key
            .strip_prefix(r"HKCU\")
            .or_else(|| full_key.strip_prefix(r"HKEY_CURRENT_USER\"))
            .ok_or_else(|| format!("Desteklenmeyen kayıt kökü: {}", full_key))?;
        let w_sub = to_wide(subkey);
        let mut hkey: Hkey = 0;
        let mut disp: u32 = 0;
        let rc = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                w_sub.as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_SET_VALUE | KEY_CREATE_SUB_KEY,
                std::ptr::null(),
                &mut hkey,
                &mut disp,
            )
        };
        if rc != 0 {
            return Err(format!("Kayıt anahtarı açılamadı ({}): hata {}", full_key, rc));
        }
        let w_val = if value_name.is_empty() {
            None
        } else {
            Some(to_wide(value_name))
        };
        let w_data = to_wide(data);
        let byte_len = (w_data.len() * std::mem::size_of::<u16>()) as u32;
        let set_rc = unsafe {
            RegSetValueExW(
                hkey,
                w_val.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
                0,
                REG_SZ,
                w_data.as_ptr() as *const u8,
                byte_len,
            )
        };
        unsafe {
            RegCloseKey(hkey);
        }
        if set_rc != 0 {
            return Err(format!("Kayıt değeri yazılamadı ({}): hata {}", full_key, set_rc));
        }
        Ok(())
    }

    pub fn notify_assoc_changed() {
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, std::ptr::null(), std::ptr::null());
        }
    }
}

/// AnvilGrid'i yalnızca geçerli kullanıcı için (`HKCU`) Windows dosya ilişkilendirmelerine kaydeder
/// (doğrudan Win32 Registry API + `SHChangeNotify`) ve Windows Varsayılan Uygulamalar ayarını açar.
pub fn register_as_default_app() -> Result<String, String> {
    let exe_path =
        std::env::current_exe().map_err(|e| format!("Uygulama yolu alınamadı: {}", e))?;
    let entries = default_app_registry_entries(&exe_path);
    if cfg!(test) {
        return Ok(format!(
            "Varsayılan program kayıt planı hazır ({} kayıt)",
            entries.len()
        ));
    }
    #[cfg(target_os = "windows")]
    {
        for (key, val_name, data) in &entries {
            win_reg::write_hkcu_sz(key, val_name, data)?;
        }
        win_reg::notify_assoc_changed();
        let _ = crate::win_icon::open_shell_target("ms-settings:defaultapps");
        Ok("AnvilGrid kaydedildi — Windows Varsayılan Uygulamalar açıldı".to_string())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = entries;
        Ok("Varsayılan program kaydı yalnızca Windows'ta desteklenir".to_string())
    }
}

/// Varsayılan ayarları geri döndürür (dış testler ve reset için yardımcı).
pub fn default_settings() -> AppSettings {
    AppSettings::default()
}
