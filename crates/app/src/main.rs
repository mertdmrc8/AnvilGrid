//! `AnvilGrid`: Saf Native Rust (`egui` / `glow`) modern arayüzlü, ultra düşük RAM elektronik tablo uygulaması.
//!
//! WebView veya ağır DX12/Vulkan sürücü yığını olmadan hafif OpenGL (`glow`) arka ucu ile
//! yalnızca ekranda görünür hücreleri keskin sistem fontlarıyla çizer ve GitHub Releases üzerinden güncellenir.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod charts;
mod context_menu;
mod diagnostics;
mod dialogs;
mod feedback;
mod filter_popup;
mod fonts;
mod formula_ui;
mod grid;
mod icons;
mod persistence;
mod ribbon;
mod rich_clipboard;
mod settings;
mod state;
mod status_bar;
mod theme;
mod updater;
mod win_icon;

use std::path::PathBuf;

use eframe::egui;

use state::AppState;

struct AnvilGridApp {
    state: AppState,
}

impl AnvilGridApp {
    fn new(
        cc: &eframe::CreationContext<'_>,
        initial_file: Option<PathBuf>,
        initial_template: Option<String>,
    ) -> Self {
        let font_mgr = fonts::SystemFontManager::discover_and_init(&cc.egui_ctx);
        updater::cleanup_old_binary();

        let mut state = AppState::new(font_mgr);
        let loaded_settings = persistence::load_settings();
        state.apply_settings_from_disk(loaded_settings);
        state.recent_files = persistence::load_recent_files();
        if initial_file.is_none() && initial_template.is_none() && state.settings.autorecover_enabled
        {
            state.autorecover_prompt = persistence::check_autorecover_available();
        }
        theme::apply_excel_theme(&cc.egui_ctx, state.theme_mode);
        state.theme_dirty = false;
        if state.settings.auto_check_updates {
            updater::check_for_updates_async(state.update_tx.clone(), cc.egui_ctx.clone());
        }

        if let Some(path) = initial_file {
            if path.exists() {
                state.open_path_async(path);
            }
        } else if let Some(ref slug) = initial_template {
            apply_cli_template(&mut state, slug);
        }
        Self { state }
    }
}

/// Anvil Forge hızlı şablon parametresini (`--template=budget|invoice`) uygular.
fn apply_cli_template(state: &mut AppState, slug: &str) {
    let put = |state: &mut AppState, r: usize, c: usize, input: &str| {
        state.selection.set_single(r, c);
        state.editing = true;
        state.edit_buffer = input.to_string();
        state.commit_edit();
    };
    let style_row = |state: &mut AppState, r: usize, cols: usize, bg: [u8; 3], fg: Option<[u8; 3]>| {
        let mut st = anvilgrid_core::CellStyle::default();
        st.bold = true;
        st.bg_color = Some(anvilgrid_core::ColorRgb::new(bg[0], bg[1], bg[2]));
        if let Some(f) = fg {
            st.font_color = Some(anvilgrid_core::ColorRgb::new(f[0], f[1], f[2]));
        }
        let sid = state.wb.style_table.intern(st);
        for c in 0..cols {
            state.wb.sheets[0].set_style_id(r, c, sid);
        }
    };

    match slug.trim().to_ascii_lowercase().as_str() {
        "budget" | "butce" => {
            state.wb.sheets[0].name = "Aylık Bütçe".to_string();
            put(state, 0, 0, "Kategori");
            put(state, 0, 1, "Planlanan (TL)");
            put(state, 0, 2, "Gerçekleşen (TL)");
            put(state, 0, 3, "Fark");
            style_row(state, 0, 4, [16, 124, 65], Some([255, 255, 255]));
            let rows = [
                ("Maaş / Gelir", "65000", "65000"),
                ("Kira & Aidat", "-18500", "-18500"),
                ("Market & Gıda", "-12000", "-11450"),
                ("Faturalar (Elektrik/Su/İnternet)", "-3500", "-3280"),
                ("Ulaşım", "-3000", "-2750"),
                ("Tasarruf & Yatırım", "-15000", "-15000"),
            ];
            for (i, (k, p, g)) in rows.iter().enumerate() {
                let r = i + 1;
                put(state, r, 0, k);
                put(state, r, 1, p);
                put(state, r, 2, g);
                put(state, r, 3, &format!("=C{}-B{}", r + 1, r + 1));
            }
            let tot = rows.len() + 1;
            put(state, tot, 0, "NET BÜTÇE");
            put(state, tot, 1, &format!("=TOPLA(B2:B{})", tot));
            put(state, tot, 2, &format!("=TOPLA(C2:C{})", tot));
            put(state, tot, 3, &format!("=C{}-B{}", tot + 1, tot + 1));
            style_row(state, tot, 4, [232, 245, 238], Some([15, 23, 42]));
            state.wb.sheets[0].set_col_width(0, 230.0);
            state.wb.sheets[0].set_col_width(1, 130.0);
            state.wb.sheets[0].set_col_width(2, 140.0);
            state.wb.sheets[0].set_col_width(3, 110.0);
            state.selection.set_single(1, 1);
            state.status_message = "Şablon yüklendi: Aylık Bütçe Tablosu".to_string();
        }
        "invoice" | "fatura" => {
            state.wb.sheets[0].name = "Fatura Teklif".to_string();
            put(state, 0, 0, "Hizmet / Ürün Açıklaması");
            put(state, 0, 1, "Adet");
            put(state, 0, 2, "Birim Fiyat (TL)");
            put(state, 0, 3, "Tutar (TL)");
            style_row(state, 0, 4, [24, 90, 189], Some([255, 255, 255]));
            let items = [
                ("Yazılım Danışmanlığı", "10", "2500"),
                ("Arayüz Tasarımı ve Prototip", "1", "18000"),
                ("Sunucu Kurulum & Bakım", "1", "6500"),
            ];
            for (i, (desc, qty, price)) in items.iter().enumerate() {
                let r = i + 1;
                put(state, r, 0, desc);
                put(state, r, 1, qty);
                put(state, r, 2, price);
                put(state, r, 3, &format!("=B{}*C{}", r + 1, r + 1));
            }
            put(state, 5, 2, "Ara Toplam");
            put(state, 5, 3, "=TOPLA(D2:D4)");
            put(state, 6, 2, "KDV (%20)");
            put(state, 6, 3, "=D6*0.20");
            put(state, 7, 2, "GENEL TOPLAM");
            put(state, 7, 3, "=D6+D7");
            style_row(state, 7, 4, [232, 240, 254], Some([15, 23, 42]));
            state.wb.sheets[0].set_col_width(0, 250.0);
            state.wb.sheets[0].set_col_width(1, 80.0);
            state.wb.sheets[0].set_col_width(2, 140.0);
            state.wb.sheets[0].set_col_width(3, 140.0);
            state.selection.set_single(1, 0);
            state.status_message = "Şablon yüklendi: Fatura / Teklif Tablosu".to_string();
        }
        _ => {}
    }
    state.wb.sheets[0].finalize_dimensions();
    state.wb.undo_stack.clear();
    state.wb.mark_clean();
    state.sync_formula_bar_from_selection();
}

/// Pencere kapatma isteğini (`X` / `Alt+F4`) yakalar; kaydedilmemiş değişiklik varsa
/// kapatmayı iptal edip "Kaydedilsin mi?" diyaloğunu açar.
fn handle_close_request(ctx: &egui::Context, state: &mut AppState) {
    if ctx.input(|i| i.viewport().close_requested()) && !state.allow_close_confirmed {
        if state.editing || (state.formula_bar_focused && state.formula_bar_has_unsaved_text()) {
            state.commit_edit();
        }
        if state.settings.prompt_save_on_close && state.wb.has_unsaved_changes() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            state.pending_dirty_action = state::PendingDirtyAction::CloseApp;
            state.confirm_close_open = true;
        } else {
            persistence::clear_autorecover();
        }
    } else if ctx.input(|i| i.viewport().close_requested()) && state.allow_close_confirmed {
        persistence::clear_autorecover();
    }
}

/// Pencere genelinde çalışan global kısayollar (`Ctrl+P`, `Ctrl+Shift+G`) — modal veya açılır menü varken üst üste modal açmaz!
fn handle_global_shortcuts(ctx: &egui::Context, state: &mut AppState) {
    if state.any_modal_open() || ctx.memory(|m| m.any_popup_open()) {
        return;
    }
    // Global Ctrl+P: Yazdır (Print Preview) penceresini aç
    if !state.print_dialog.open
        && ctx.input(|i| {
            i.modifiers.ctrl && !i.modifiers.alt && !i.modifiers.shift && i.key_pressed(egui::Key::P)
        })
    {
        state.active_ribbon_popup = None;
        state.filter_popup = None;
        state.context_menu = None;
        state.open_print_dialog();
    }
    // Global Ctrl+Shift+G: Hızlı Sayfa Seçici (Quick Sheet Switcher — consume_key ile çift tetiklemeyi önler!)
    if ctx.input_mut(|i| {
        !i.modifiers.alt
            && i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::G)
    }) {
        state.active_ribbon_popup = None;
        state.filter_popup = None;
        state.context_menu = None;
        state.sheet_picker_open = !state.sheet_picker_open;
        state.sheet_picker_query.clear();
    }
}

impl eframe::App for AnvilGridApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let frame_t0 = std::time::Instant::now();
        diagnostics::begin_frame();

        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        win_icon::ensure_window_icon_applied();
        let (tb_bg, tb_txt, tb_brd, tb_dark) = self.state.theme_mode.window_titlebar_colors();
        win_icon::sync_window_titlebar_theme(tb_bg, tb_txt, tb_brd, tb_dark);
        handle_close_request(ctx, &mut self.state);
        handle_global_shortcuts(ctx, &mut self.state);

        if self.state.theme_dirty {
            theme::apply_excel_theme(ctx, self.state.theme_mode);
            self.state.theme_dirty = false;
        }

        let t_bg = std::time::Instant::now();
        diagnostics::set_phase(diagnostics::UiPhase::BgPoll);
        self.state.poll_background_events(ctx);
        let bg_poll_ms = t_bg.elapsed().as_secs_f64() * 1000.0;

        // Sürükle-bırak dosya açma veya görsel gömme (görsel uzantıları aktif hücreye gömülür!)
        let dropped: Option<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .first()
                .and_then(|f| f.path.clone())
        });
        if let Some(path) = dropped {
            if state::is_supported_image_path(&path) {
                if let Err(e) = self.state.insert_image_from_path(&path) {
                    self.state.status_message = e;
                }
            } else {
                self.state.request_open_path(path);
            }
        }

        // Üst Şerit Menü + Formül Çubuğu
        let t_rib = std::time::Instant::now();
        diagnostics::set_phase(diagnostics::UiPhase::Ribbon);
        ribbon::draw_top_chrome(ctx, &mut self.state);
        let ribbon_ms = t_rib.elapsed().as_secs_f64() * 1000.0;

        // Alt Sayfa Sekmeleri + Durum Çubuğu
        let t_sb = std::time::Instant::now();
        diagnostics::set_phase(diagnostics::UiPhase::StatusBar);
        status_bar::draw_bottom_bars(ctx, &mut self.state);
        let status_bar_ms = t_sb.elapsed().as_secs_f64() * 1000.0;

        // Etkileşimli Pivot Alan Listesi Yan Paneli (CentralPanel'den önce!)
        let t_dlg0 = std::time::Instant::now();
        diagnostics::set_phase(diagnostics::UiPhase::Dialogs);
        dialogs::draw_pivot_fields_panel(ctx, &mut self.state);
        let mut dialogs_ms = t_dlg0.elapsed().as_secs_f64() * 1000.0;

        // 64-bit Sanal Elektronik Tablo Izgarası (+ Bölünmüş Görünüm / Split View desteği!)
        let t_grid = std::time::Instant::now();
        diagnostics::set_phase(diagnostics::UiPhase::Grid);
        let central_bg = self.state.palette().grid_bg;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(central_bg))
            .show(ctx, |ui| {
                draw_central_grid_or_split(ui, &mut self.state);
            });
        let grid_ms = t_grid.elapsed().as_secs_f64() * 1000.0;

        // Modal pencere açıkken yüzen menülerin (Order::Foreground) modalın üstüne binmesini önle!
        let t_dlg1 = std::time::Instant::now();
        if !self.state.any_dialog_window_open() {
            diagnostics::set_phase(diagnostics::UiPhase::Popups);
            ribbon::draw_ribbon_popups(ctx, &mut self.state);
            filter_popup::draw_filter_popup(ctx, &mut self.state);
            context_menu::draw_context_menu(ctx, &mut self.state);
        }
        diagnostics::set_phase(diagnostics::UiPhase::Charts);
        charts::draw_charts_panel(ctx, &mut self.state);
        diagnostics::set_phase(diagnostics::UiPhase::Dialogs);
        dialogs::draw_dialogs(ctx, &mut self.state);
        dialogs_ms += t_dlg1.elapsed().as_secs_f64() * 1000.0;

        // Yeni lazy-load font yüklendiyse GPU font atlasını güncelle
        self.state.fonts.flush_if_dirty(ctx);

        // Çerçevesiz Fluent pencerede 8 yönlü doğal Windows yeniden boyutlandırma kenarları
        ribbon::handle_borderless_window_resize(ctx);

        if self.state.busy_label.is_some()
            || self.state.bg_progress.is_some()
            || self.state.updating_now
            || self.state.print_dialog.printers_loading
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }

        diagnostics::end_frame();
        let total_ms = frame_t0.elapsed().as_secs_f64() * 1000.0;
        diagnostics::record_frame_timing(
            total_ms,
            bg_poll_ms,
            ribbon_ms,
            status_bar_ms,
            grid_ms,
            dialogs_ms,
        );
    }
}

/// Ana ızgara, Bölünmüş Görünüm (`Görünüm → Böl`) veya Senkronize İki Sayfa Yan Yana Görünüm çizer.
/// Tüm bölmeler aynı canlı veri motorunu paylaşır (0 ekstra RAM).
fn draw_central_grid_or_split(ui: &mut egui::Ui, state: &mut AppState) {
    if state.side_by_side_enabled && state.wb.sheets.len() >= 2 {
        draw_side_by_side_sheets(ui, state);
        return;
    }
    if !state.split_view_enabled {
        grid::draw_spreadsheet_grid(ui, state);
        return;
    }
    let full = ui.available_rect_before_wrap();
    let div_h = 6.0_f32;
    let ratio = state.split_ratio.clamp(0.2, 0.8);
    let top_h = ((full.height() - div_h) * ratio).max(80.0);
    let top_rect = egui::Rect::from_min_size(full.min, egui::vec2(full.width(), top_h));
    let div_rect = egui::Rect::from_min_size(
        egui::pos2(full.min.x, top_rect.max.y),
        egui::vec2(full.width(), div_h),
    );
    let bot_rect = egui::Rect::from_min_max(egui::pos2(full.min.x, div_rect.max.y), full.max);

    // Üst Bölme (`state.scroll_y`) — klavye kısayolları yalnızca bir kez çalışır!
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(top_rect), |ui| {
        ui.push_id("split_top_pane", |ui| {
            grid::draw_spreadsheet_grid_pane(ui, state, true);
        });
    });

    // Sürüklenebilir Fluent Bölme Ayırıcısı
    let pal = state.palette();
    let div_resp = ui.interact(div_rect, ui.id().with("split_divider"), egui::Sense::drag());
    if div_resp.hovered() || div_resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    if div_resp.dragged() {
        if let Some(pos) = div_resp.interact_pointer_pos() {
            let rel = (pos.y - full.min.y) / full.height().max(1.0);
            state.split_ratio = rel.clamp(0.2, 0.8);
        }
    }
    ui.painter().rect_filled(
        div_rect,
        0.0,
        if div_resp.hovered() || div_resp.dragged() {
            pal.excel_green_bright
        } else {
            pal.ribbon_border
        },
    );
    let grip = egui::Rect::from_center_size(div_rect.center(), egui::vec2(44.0, 2.0));
    ui.painter()
        .rect_filled(grip, 1.0, pal.text_muted);

    // Alt Bölme (`state.split_scroll_y` bağımsız kaydırma — klavye çift çalışmaz!)
    std::mem::swap(&mut state.scroll_y, &mut state.split_scroll_y);
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(bot_rect), |ui| {
        ui.push_id("split_bottom_pane", |ui| {
            grid::draw_spreadsheet_grid_pane(ui, state, false);
        });
    });
    std::mem::swap(&mut state.scroll_y, &mut state.split_scroll_y);
}

/// v9.5.1: Senkronize İki Sayfa Yan Yana Görünüm (sol: etkin sayfa, sağ: seçili ikinci sayfa).
fn draw_side_by_side_sheets(ui: &mut egui::Ui, state: &mut AppState) {
    state.ensure_side_by_side_valid();
    if !state.side_by_side_enabled {
        grid::draw_spreadsheet_grid(ui, state);
        return;
    }
    let pal = state.palette();
    let full = ui.available_rect_before_wrap();
    let bar_h = 26.0_f32;
    let div_w = 6.0_f32;
    let ratio = state.side_by_side_ratio.clamp(0.25, 0.75);

    let header_rect = egui::Rect::from_min_size(full.min, egui::vec2(full.width(), bar_h));
    let body_rect = egui::Rect::from_min_max(
        egui::pos2(full.min.x, header_rect.max.y),
        full.max,
    );
    let avail_w = (body_rect.width() - div_w).max(160.0);
    let min_pane = 160.0_f32.min((avail_w * 0.4).max(80.0));
    let left_w = (avail_w * ratio).clamp(min_pane, (avail_w - min_pane).max(min_pane));
    let left_rect = egui::Rect::from_min_size(body_rect.min, egui::vec2(left_w, body_rect.height()));
    let div_rect = egui::Rect::from_min_size(
        egui::pos2(left_rect.max.x, body_rect.min.y),
        egui::vec2(div_w, body_rect.height()),
    );
    let right_rect = egui::Rect::from_min_max(
        egui::pos2(div_rect.max.x, body_rect.min.y),
        body_rect.max,
    );

    // Üst Bento başlık şeridi (Sol sayfa adı | Sağ sayfa seçici + Eşzamanlı Kaydır + Kapat)
    ui.painter().rect_filled(header_rect, 0.0, pal.header_bg);
    ui.painter().line_segment(
        [
            egui::pos2(header_rect.min.x, header_rect.max.y - 0.5),
            egui::pos2(header_rect.max.x, header_rect.max.y - 0.5),
        ],
        egui::Stroke::new(1.0_f32, pal.ribbon_border),
    );
    let accent_fg = if pal.dark {
        pal.excel_green_bright
    } else {
        pal.solid_accent_bg()
    };
    let narrow = header_rect.width() < 980.0;
    let trunc_name = |raw: &str, max_chars: usize| -> String {
        if raw.chars().count() > max_chars {
            let mut s: String = raw.chars().take(max_chars.saturating_sub(1)).collect();
            s.push('…');
            s
        } else {
            raw.to_string()
        }
    };
    let left_name = trunc_name(
        &state.wb.sheets[state.wb.active_sheet].name,
        if narrow { 16 } else { 24 },
    );
    let right_name = trunc_name(
        &state.wb.sheets[state.side_by_side_sheet_idx].name,
        if narrow { 16 } else { 24 },
    );
    let sheet_options: Vec<(usize, String)> = state
        .wb
        .sheets
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.hidden)
        .map(|(i, s)| (i, s.name.clone()))
        .collect();
    let mut pick_right_sheet: Option<usize> = None;
    let mut close_sbs = false;

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(header_rect.shrink2(egui::vec2(8.0, 2.0))), |ui| {
        ui.horizontal_centered(|ui| {
            ui.label(
                egui::RichText::new(format!("Sol: {}", left_name))
                    .font(theme::bold_font(11.0))
                    .color(accent_fg),
            );
            ui.add_space(if narrow { 6.0 } else { 12.0 });
            ui.separator();
            ui.add_space(if narrow { 4.0 } else { 8.0 });
            ui.label(
                egui::RichText::new("Sağ:")
                    .font(theme::regular_font(11.0))
                    .color(pal.text_muted),
            );
            egui::ComboBox::from_id_salt("sbs_right_sheet_combo")
                .selected_text(&right_name)
                .width(if narrow { 118.0 } else { 150.0 })
                .show_ui(ui, |ui| {
                    for (idx, nm) in &sheet_options {
                        let sel = *idx == state.side_by_side_sheet_idx;
                        if ui.selectable_label(sel, nm).clicked() {
                            pick_right_sheet = Some(*idx);
                        }
                    }
                });
            ui.add_space(if narrow { 6.0 } else { 10.0 });
            let sync_lbl = if narrow { "Eşzamanlı" } else { "Eşzamanlı Dikey Kaydır" };
            ui.checkbox(&mut state.side_by_side_sync_scroll, sync_lbl);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let close_lbl = if narrow { "Kapat" } else { "Yan Yana Kapat" };
                let cb = ui.small_button(close_lbl);
                if cb.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if cb.clicked() {
                    close_sbs = true;
                }
            });
        });
    });

    if let Some(idx) = pick_right_sheet {
        state.set_side_by_side_sheet(idx);
    }
    if close_sbs {
        state.commit_edit();
        state.side_by_side_enabled = false;
        state.side_by_side_active_pane = false;
        state.side_by_side_editing_right = false;
        return;
    }

    // Fare tıklamasıyla aktif bölmeyi belirle (sağ bölmedeki canlı düzenleme doğru sayfaya commit edilir!)
    if let Some(p) = ui.ctx().input(|i| {
        if i.pointer.primary_pressed() || i.pointer.secondary_pressed() {
            i.pointer.interact_pos()
        } else {
            None
        }
    }) {
        if left_rect.contains(p) && state.side_by_side_active_pane {
            state.commit_edit();
            state.side_by_side_active_pane = false;
            state.sync_formula_bar_from_selection();
        } else if right_rect.contains(p) && !state.side_by_side_active_pane {
            state.commit_edit();
            state.side_by_side_active_pane = true;
        }
    }

    let (pointer_in_right, pointer_wheel_or_drag) = ui.ctx().input(|i| {
        let in_r = i
            .pointer
            .hover_pos()
            .or_else(|| i.pointer.interact_pos())
            .is_some_and(|p| right_rect.contains(p));
        let active_input = i.raw_scroll_delta.y.abs() > 0.01
            || i.smooth_scroll_delta.y.abs() > 0.01
            || i.pointer.primary_down();
        (in_r, active_input)
    });

    // 1. Sol Bölme (Etkin sayfa)
    let left_scroll_before = state.scroll_y;
    let left_kbd = !state.side_by_side_active_pane;
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(left_rect), |ui| {
        ui.push_id("sbs_left_pane", |ui| {
            grid::draw_spreadsheet_grid_pane(ui, state, left_kbd);
        });
    });
    if left_kbd && state.editing {
        state.side_by_side_editing_right = false;
    }
    let left_cells_rect = state.last_cells_rect;
    let left_avail_rect = state.last_grid_avail_rect;
    let left_scroll_delta = state.scroll_y - left_scroll_before;
    if state.side_by_side_sync_scroll && left_scroll_delta.abs() > 0.01 {
        state.side_by_side_scroll_y = state.scroll_y;
    }

    // Sürüklenebilir dikey ayırıcı
    let div_resp = ui.interact(div_rect, ui.id().with("sbs_divider"), egui::Sense::drag());
    if div_resp.hovered() || div_resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    if div_resp.dragged() {
        if let Some(pos) = div_resp.interact_pointer_pos() {
            let rel = (pos.x - body_rect.min.x) / body_rect.width().max(1.0);
            state.side_by_side_ratio = rel.clamp(0.25, 0.75);
        }
    }
    ui.painter().rect_filled(
        div_rect,
        0.0,
        if div_resp.hovered() || div_resp.dragged() {
            pal.excel_green_bright
        } else {
            pal.ribbon_border
        },
    );
    let grip = egui::Rect::from_center_size(div_rect.center(), egui::vec2(2.0, 44.0));
    ui.painter().rect_filled(grip, 1.0, pal.text_muted);

    // 2. Sağ Bölme (İkinci sayfa — geçici bağlam değişimi ile 0 kopya canlı çizim, bağımsız seçim & sanal ufuk!)
    let saved_sheet = state.wb.active_sheet;
    let right_sheet = state.side_by_side_sheet_idx.min(state.wb.sheets.len() - 1);
    state.wb.active_sheet = right_sheet;
    std::mem::swap(&mut state.scroll_x, &mut state.side_by_side_scroll_x);
    std::mem::swap(&mut state.scroll_y, &mut state.side_by_side_scroll_y);
    std::mem::swap(&mut state.selection, &mut state.side_by_side_selection);
    std::mem::swap(&mut state.is_full_row_selection, &mut state.side_by_side_is_full_row_selection);
    std::mem::swap(&mut state.is_full_col_selection, &mut state.side_by_side_is_full_col_selection);
    std::mem::swap(&mut state.is_select_all, &mut state.side_by_side_is_select_all);
    std::mem::swap(&mut state.selected_extra_rows, &mut state.side_by_side_selected_extra_rows);
    std::mem::swap(&mut state.selected_extra_cols, &mut state.side_by_side_selected_extra_cols);
    std::mem::swap(&mut state.virtual_row_horizon, &mut state.side_by_side_virtual_row_horizon);
    std::mem::swap(&mut state.virtual_col_horizon, &mut state.side_by_side_virtual_col_horizon);
    let right_scroll_before = state.scroll_y;
    let right_kbd = state.side_by_side_active_pane;
    state.side_by_side_in_right_draw = true;

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_rect), |ui| {
        ui.push_id("sbs_right_pane", |ui| {
            grid::draw_spreadsheet_grid_pane(ui, state, right_kbd);
        });
    });

    state.side_by_side_in_right_draw = false;
    if right_kbd {
        state.side_by_side_editing_right = state.editing;
    }
    let right_scroll_delta = state.scroll_y - right_scroll_before;
    let right_scroll_after = state.scroll_y;
    std::mem::swap(&mut state.virtual_col_horizon, &mut state.side_by_side_virtual_col_horizon);
    std::mem::swap(&mut state.virtual_row_horizon, &mut state.side_by_side_virtual_row_horizon);
    std::mem::swap(&mut state.selected_extra_cols, &mut state.side_by_side_selected_extra_cols);
    std::mem::swap(&mut state.selected_extra_rows, &mut state.side_by_side_selected_extra_rows);
    std::mem::swap(&mut state.is_select_all, &mut state.side_by_side_is_select_all);
    std::mem::swap(&mut state.is_full_col_selection, &mut state.side_by_side_is_full_col_selection);
    std::mem::swap(&mut state.is_full_row_selection, &mut state.side_by_side_is_full_row_selection);
    std::mem::swap(&mut state.selection, &mut state.side_by_side_selection);
    std::mem::swap(&mut state.scroll_y, &mut state.side_by_side_scroll_y);
    std::mem::swap(&mut state.scroll_x, &mut state.side_by_side_scroll_x);
    state.wb.active_sheet = saved_sheet;
    state.last_cells_rect = left_cells_rect;
    state.last_grid_avail_rect = left_avail_rect;

    // Farklı satır sayılı veya filtreli sağ bölmenin otomatik kaydırma kırpması (`clamp`) sol bölmeyi
    // asla 0. satıra geri fırlatmamalı: yalnızca kullanıcı sağ bölmeyi fiilen kaydırdığında sol bölmeyi senkronize et!
    let right_user_drove_scroll = (pointer_in_right && pointer_wheel_or_drag)
        || (right_kbd && ui.ctx().input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))));
    if state.side_by_side_sync_scroll
        && left_scroll_delta.abs() <= 0.01
        && right_scroll_delta.abs() > 0.01
        && right_user_drove_scroll
    {
        state.scroll_y = right_scroll_after;
    }
}

/// Gömülü 256×256 yüksek DPI AnvilGrid simgesini çalışma zamanı pencere/görev çubuğu ikonu olarak yükler.
fn load_app_icon() -> Option<egui::IconData> {
    const ICON_PNG: &[u8] = include_bytes!("../assets/anvilgrid_icon.png");
    let img = image::load_from_memory(ICON_PNG).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn main() -> eframe::Result<()> {
    diagnostics::install_panic_hook();
    diagnostics::start_freeze_watchdog();
    win_icon::init_app_user_model_id();
    let mut initial_file: Option<PathBuf> = None;
    let mut initial_template: Option<String> = None;
    for arg in std::env::args_os().skip(1) {
        if let Some(s) = arg.to_str() {
            if let Some(slug) = s.strip_prefix("--template=") {
                initial_template = Some(slug.to_string());
                continue;
            }
        }
        if initial_file.is_none() {
            initial_file = Some(PathBuf::from(arg));
        }
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(format!(
            "AnvilGrid v{} — Yüksek Performanslı Elektronik Tablo",
            updater::CURRENT_VERSION
        ))
        .with_decorations(false)
        .with_inner_size([1360.0, 820.0])
        .with_min_inner_size([860.0, 470.0])
        .with_drag_and_drop(true);
    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let native_options = eframe::NativeOptions {
        viewport,
        multisampling: 0,
        depth_buffer: 0,
        stencil_buffer: 0,
        ..Default::default()
    };

    eframe::run_native(
        "AnvilGrid",
        native_options,
        Box::new(move |cc| Ok(Box::new(AnvilGridApp::new(cc, initial_file, initial_template)))),
    )
}

#[cfg(test)]
mod ui_smoke_tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
    use anvilgrid_core::{BorderLine, CellBorders, CellValue, ColorRgb};
    use state::{RibbonPopup, RibbonTab};

    fn run_frame_with_input(
        ctx: &egui::Context,
        state: &mut AppState,
        mut input: RawInput,
    ) -> egui::FullOutput {
        input.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1360.0, 820.0)));
        let out = ctx.run(input, |ctx| {
            handle_close_request(ctx, state);
            handle_global_shortcuts(ctx, state);
            if state.theme_dirty {
                theme::apply_excel_theme(ctx, state.theme_mode);
                state.theme_dirty = false;
            }
            ribbon::draw_top_chrome(ctx, state);
            status_bar::draw_bottom_bars(ctx, state);
            dialogs::draw_pivot_fields_panel(ctx, state);
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    draw_central_grid_or_split(ui, state);
                });
            ribbon::draw_ribbon_popups(ctx, state);
            filter_popup::draw_filter_popup(ctx, state);
            context_menu::draw_context_menu(ctx, state);
            charts::draw_charts_panel(ctx, state);
            dialogs::draw_dialogs(ctx, state);
            state.fonts.flush_if_dirty(ctx);
        });
        let _ = ctx.tessellate(out.shapes.clone(), out.pixels_per_point);
        out
    }

    fn run_frame(ctx: &egui::Context, state: &mut AppState, events: Vec<Event>) {
        let input = RawInput {
            events,
            ..Default::default()
        };
        let _ = run_frame_with_input(ctx, state, input);
    }

    #[test]
    fn test_close_confirmation_on_dirty_workbook() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        let close_input = || {
            let mut input = RawInput::default();
            input
                .viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .events
                .push(egui::ViewportEvent::Close);
            input
        };

        // 1. Temiz (değişiklik yapılmamış) çalışma kitabında kapatma isteği engellenmemeli
        let out_clean = run_frame_with_input(&ctx, &mut state, close_input());
        assert!(!state.confirm_close_open);
        let cancelled_clean = out_clean
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|vo| vo.commands.contains(&egui::ViewportCommand::CancelClose))
            .unwrap_or(false);
        assert!(!cancelled_clean);

        // 2. Düzenleme devam ederken (henüz Enter'a basılmamışken bile) X'e basılınca
        //    düzenleme onaylanıp dirty olmalı ve "Kaydedilsin mi?" diyaloğu açılmalı!
        state.editing = true;
        state.edit_buffer = "Kaydedilmemiş Veri".to_string();
        let out_dirty = run_frame_with_input(&ctx, &mut state, close_input());
        assert!(state.wb.dirty, "Kapatırken aktif hücre düzenlemesi commit edilmedi!");
        assert!(
            state.confirm_close_open,
            "Kaydedilmemiş değişiklik varken kapatma onay diyaloğu açılmadı!"
        );
        let cancelled_dirty = out_dirty
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|vo| vo.commands.contains(&egui::ViewportCommand::CancelClose))
            .unwrap_or(false);
        assert!(
            cancelled_dirty,
            "ViewportCommand::CancelClose gönderilmedi!"
        );

        // 3. Diyalog çizilmeli ve Escape ile iptal edildiğinde kapanmadan çalışmaya devam etmeli
        run_frame(&ctx, &mut state, vec![]);
        assert!(state.confirm_close_open);
        run_frame(
            &ctx,
            &mut state,
            vec![Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(!state.confirm_close_open);
        assert!(!state.allow_close_confirmed);

        // 4. Tekrar X'e basılınca yeniden sormalı
        let _ = run_frame_with_input(&ctx, &mut state, close_input());
        assert!(state.confirm_close_open);
    }

    #[test]
    fn test_ui_live_formulas_autocomplete_fx_dialog_and_tr_en_switch() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // A1=10, A2=25
        state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Int(10), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(1, 0, CellValue::Int(25), &mut state.wb.string_pool);
        state.wb.sheets[0].finalize_dimensions();

        // A3'te Türkçe formül gir ve onayla -> 35 hesaplanmalı
        state.selection.set_single(2, 0);
        state.editing = true;
        state.edit_buffer = "=TOPLA(A1:A2)".to_string();
        state.commit_edit();
        assert_eq!(
            state.wb.sheets[0].get_cell(2, 0, &state.wb.string_pool),
            CellValue::Int(35)
        );
        assert_eq!(state.edit_buffer, "=TOPLA(A1:A2)");

        // İngilizce moda geç -> formül çubuğu =SUM(A1:A2) göstermeli
        state.turkish_formulas = false;
        state.sync_formula_bar_from_selection();
        assert_eq!(state.edit_buffer, "=SUM(A1:A2)");
        state.turkish_formulas = true;

        // A1'i 100 yap -> A3 otomatik 125 olmalı (artımlı DAG)
        state.selection.set_single(0, 0);
        state.editing = true;
        state.edit_buffer = "100".to_string();
        state.commit_edit();
        assert_eq!(
            state.wb.sheets[0].get_cell(2, 0, &state.wb.string_pool),
            CellValue::Int(125)
        );

        // Canlı otomatik tamamlama + fx kataloğu + Formülleri Göster çizimi
        state.formula_bar_focused = true;
        state.edit_buffer = "=TOP".to_string();
        run_frame(&ctx, &mut state, vec![]);
        state.fx_dialog_open = true;
        state.show_formulas = true;
        run_frame(&ctx, &mut state, vec![]);
        state.fx_dialog_open = false;
    }

    #[test]
    fn test_ui_v2_merge_fill_down_validation_condfmt_comments_and_multisort() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // 1. A1=10, A2=20, A3=30, B1="=A1*2" -> Ctrl+D ile B1:B3 aşağı doldur
        state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Int(10), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(1, 0, CellValue::Int(20), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(2, 0, CellValue::Int(30), &mut state.wb.string_pool);
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 0, 1, "=A1*2");
        state.wb.sheets[0].finalize_dimensions();

        state.selection.anchor = state::CellCoord { row: 0, col: 1 };
        state.selection.focus = state::CellCoord { row: 2, col: 1 };
        state.fill_down();
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(1, 1)).map(|s| s.as_str()),
            Some("=A2*2")
        );
        assert_eq!(
            state.wb.sheets[0].get_cell(1, 1, &state.wb.string_pool),
            CellValue::Int(40)
        );
        assert_eq!(
            state.wb.sheets[0].get_cell(2, 1, &state.wb.string_pool),
            CellValue::Int(60)
        );

        // 2. Birleştir ve Ortala + tekrar çöz
        state.selection.anchor = state::CellCoord { row: 4, col: 0 };
        state.selection.focus = state::CellCoord { row: 4, col: 2 };
        state.toggle_merge_selection();
        assert_eq!(state.wb.sheets[0].find_merge(4, 1), Some((4, 0, 4, 2)));

        // 3. Veri Doğrulama: C1 için [Evet, Hayır] -> "Geçersiz" reddedilmeli, "Evet" kabul edilmeli
        state.wb.sheets[0]
            .validations
            .push(anvilgrid_core::DataValidation {
                r0: 0,
                c0: 2,
                r1: 0,
                c1: 2,
                kind: anvilgrid_core::ValidationKind::List(vec!["Evet".into(), "Hayır".into()]),
            });
        state.selection.set_single(0, 2);
        state.editing = true;
        state.edit_buffer = "Geçersiz".to_string();
        state.commit_edit();
        assert_eq!(
            state.wb.sheets[0].get_cell(0, 2, &state.wb.string_pool),
            CellValue::Empty
        );
        state.editing = true;
        state.edit_buffer = "Evet".to_string();
        state.commit_edit();
        assert_eq!(
            state.wb.sheets[0].get_cell(0, 2, &state.wb.string_pool),
            CellValue::Text("Evet".into())
        );

        // 4. Koşullu Biçimlendirme + Hücre Notu + Diyaloglar sorunsuz çizilmeli
        state.wb.sheets[0]
            .cond_formats
            .push(anvilgrid_core::CondFormatRule {
                r0: 0,
                c0: 0,
                r1: 2,
                c1: 1,
                kind: anvilgrid_core::CondFormatKind::DataBar {
                    color: ColorRgb::new(68, 114, 196),
                },
                fill_color: None,
                text_color: None,
            });
        state.wb.sheets[0]
            .comments
            .insert((0, 0), "Önemli kontrol notu".to_string());

        state.cond_fmt_dialog.open = true;
        run_frame(&ctx, &mut state, vec![]);
        state.cond_fmt_dialog.open = false;

        state.validation_dialog.open = true;
        run_frame(&ctx, &mut state, vec![]);
        state.validation_dialog.open = false;

        state.comment_dialog.open = true;
        run_frame(&ctx, &mut state, vec![]);
        state.comment_dialog.open = false;

        state.sort_dialog.open = true;
        state.sort_dialog.use_col2 = true;
        state.sort_dialog.use_col3 = true;
        run_frame(&ctx, &mut state, vec![]);
        state.sort_dialog.open = false;
    }

    #[test]
    fn test_ui_v3_pivot_charts_and_command_palette() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // Örnek satış tablosu
        let data = [
            ("Kategori", "Bölge", "Tutar"),
            ("Elektronik", "Marmara", "1500"),
            ("Gıda", "Ege", "800"),
            ("Elektronik", "Ege", "1200"),
            ("Tekstil", "Marmara", "950"),
        ];
        for (r, (k, b, t)) in data.iter().enumerate() {
            state.wb.sheets[0].set_cell_raw(r, 0, CellValue::Text((*k).into()), &mut state.wb.string_pool);
            state.wb.sheets[0].set_cell_raw(r, 1, CellValue::Text((*b).into()), &mut state.wb.string_pool);
            if r == 0 {
                state.wb.sheets[0].set_cell_raw(r, 2, CellValue::Text((*t).into()), &mut state.wb.string_pool);
            } else {
                state.wb.sheets[0].set_cell_raw(r, 2, CellValue::Int(t.parse().unwrap()), &mut state.wb.string_pool);
            }
        }
        state.wb.sheets[0].finalize_dimensions();

        // 1. Özet Tablo (Pivot) diyaloğu + oluşturma
        state.open_pivot_dialog();
        run_frame(&ctx, &mut state, vec![]);
        state.pivot_dialog.open = false;
        let pidx = anvilgrid_core::create_pivot_sheet(
            &mut state.wb,
            &anvilgrid_core::PivotSpec {
                source_sheet: 0,
                row_col: 0,
                col_col: Some(1),
                val_col: 2,
                agg: anvilgrid_core::PivotAgg::Sum,
                has_header: true,
            },
        )
        .unwrap();
        assert_eq!(state.wb.active_sheet, pidx);
        run_frame(&ctx, &mut state, vec![]);

        // 2. Canlı Grafik Penceresi: Sütun, Çizgi ve Pasta grafiklerini tek tek çiz!
        state.wb.active_sheet = 0;
        for kind in [
            anvilgrid_core::ChartKind::Bar,
            anvilgrid_core::ChartKind::Line,
            anvilgrid_core::ChartKind::Pie,
        ] {
            state.wb.sheets[0].charts.clear();
            state.wb.sheets[0].charts.push(anvilgrid_core::ChartSpec {
                title: kind.label().to_string(),
                kind,
                label_col: 0,
                value_col: 2,
                r0: 1,
                r1: 4,
                linked_pivot: false,
            });
            state.charts_window_open = true;
            state.active_chart_idx = 0;
            run_frame(&ctx, &mut state, vec![]);
        }

        // 3. Komut Paleti (Ctrl+K) arama + çizim
        state.command_palette_open = true;
        state.command_palette_query = "pivot".to_string();
        run_frame(&ctx, &mut state, vec![]);
        state.command_palette_open = false;

        // 4. MS Excel 365 Sağ Tık Menüleri (Hücre, Satır Başlığı, Sütun Başlığı) + Mini Toolbar!
        for target in [
            context_menu::ContextMenuTarget::Cell { phys_row: 1, col: 0 },
            context_menu::ContextMenuTarget::RowHeader { phys_row: 1 },
            context_menu::ContextMenuTarget::ColHeader { col: 0 },
        ] {
            state.context_menu = Some(context_menu::ContextMenuState {
                target,
                pos: Pos2::new(260.0, 260.0),
                search_query: String::new(),
                just_opened: true,
                pick_from_list_open: true,
                col_unique_preview: vec!["Elektronik".into(), "Gıda".into()],
                last_mini_rect: None,
                last_menu_rect: None,
            });
            run_frame(&ctx, &mut state, vec![]);
            assert!(state.context_menu.is_some());
            // Escape ile temizce kapanmalı
            run_frame(
                &ctx,
                &mut state,
                vec![Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
            );
            assert!(state.context_menu.is_none());
        }
    }

    #[test]
    fn test_ui_v4_paste_special_transpose_name_manager_hide_and_row_height() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // 2x2 blok: A1=10, B1=20 / A2=30, B2="=A1+B1"
        state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Int(10), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(0, 1, CellValue::Int(20), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(1, 0, CellValue::Int(30), &mut state.wb.string_pool);
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 1, 1, "=A1+B1");
        state.wb.sheets[0].finalize_dimensions();

        // Kopyala + Özel Yapıştır (Yalnızca Değerler + Devrik Dönüşüm -> D1:E2)
        state.selection.anchor = state::CellCoord { row: 0, col: 0 };
        state.selection.focus = state::CellCoord { row: 1, col: 1 };
        state.copy_selection_to_clipboard();
        state.selection.set_single(0, 3);
        state.paste_special(state::PasteSpecialMode::ValuesOnly, true);
        // Transpoze: D1=10, E1=30, D2=20, E2=30 (formülsüz ham değer!)
        assert_eq!(state.wb.sheets[0].get_cell(0, 4, &state.wb.string_pool), CellValue::Int(30));
        assert_eq!(state.wb.sheets[0].get_cell(1, 3, &state.wb.string_pool), CellValue::Int(20));
        assert_eq!(state.wb.sheets[0].get_cell(1, 4, &state.wb.string_pool), CellValue::Int(30));
        assert!(!state.wb.sheets[0].formulas.contains_key(&(1, 4)));

        // Satır/sütun gizle + göster + satır yüksekliği + diyalog çizimleri
        state.selection.set_single(1, 0);
        state.hide_selected_rows();
        assert!(state.wb.sheets[0].is_row_hidden(1));
        run_frame(&ctx, &mut state, vec![]);
        state.unhide_all_rows();
        assert!(!state.wb.sheets[0].is_row_hidden(1));

        state.hide_selected_cols();
        assert!(state.wb.sheets[0].is_col_hidden(0));
        run_frame(&ctx, &mut state, vec![]);
        state.unhide_all_cols();
        assert!(!state.wb.sheets[0].is_col_hidden(0));

        state.wb.sheets[0].set_row_height(0, 38.0);
        state.open_name_manager_for_selection();
        run_frame(&ctx, &mut state, vec![]);
        state.name_manager_dialog.open = false;

        state.row_height_dialog.open = true;
        run_frame(&ctx, &mut state, vec![]);
        state.row_height_dialog.open = false;

        state.paste_special_open = true;
        run_frame(&ctx, &mut state, vec![]);
        state.paste_special_open = false;
    }

    #[test]
    fn test_ui_v5_tables_hyperlinks_audit_arrows_flash_fill_and_goal_seek() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Ad".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("BaşHarf".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("Ali Yılmaz".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(2, 0, CellValue::Text("Ayşe Demir".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(1, 1, CellValue::Text("A. Yılmaz".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(0, 3, CellValue::Int(10), &mut state.wb.string_pool);
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 1, 3, "=D1*5");
        state.wb.sheets[0].finalize_dimensions();

        // 1. Ctrl+E Flash Fill
        state.selection.set_single(1, 1);
        state.run_flash_fill();
        assert_eq!(
            state.wb.sheets[0].get_cell(2, 1, &state.wb.string_pool),
            CellValue::Text("A. Demir".into())
        );

        // 2. Formül Denetleme okları + çizimi
        state.selection.set_single(1, 3);
        state.trace_active_precedents();
        assert_eq!(state.audit_arrows.len(), 1);
        run_frame(&ctx, &mut state, vec![]);

        // 3. v5.0 diyalogları, tablo biçimi, köprü, hedef ara, hata denetimi & sekme rengi
        state.wb.sheets[0].tab_color = Some(ColorRgb::new(68, 114, 196));
        state.wb.sheets[0].hyperlinks.insert((0, 0), "https://example.com".to_string());
        state.table_format_dialog.open = true;
        run_frame(&ctx, &mut state, vec![]);
        state.table_format_dialog.open = false;

        state.open_hyperlink_dialog();
        run_frame(&ctx, &mut state, vec![]);
        state.hyperlink_dialog.open = false;

        state.open_goal_seek_dialog();
        run_frame(&ctx, &mut state, vec![]);
        state.goal_seek_dialog.open = false;

        state.open_error_audit();
        run_frame(&ctx, &mut state, vec![]);
        state.error_audit_dialog.open = false;

        // 4. MS Excel "Sil" & "Ekle" (Hücreleri sola/yukarı/sağa/aşağı sürükle, Tüm satır, Tüm sütun)
        state.wb.sheets[0].set_cell_raw(5, 0, CellValue::Int(10), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(5, 1, CellValue::Int(20), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(5, 2, CellValue::Int(30), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(6, 1, CellValue::Int(99), &mut state.wb.string_pool);
        state.wb.sheets[0].finalize_dimensions();

        // B6 sil + sola sürükle -> C6 (30) B6'ya gelmeli!
        state.selection.set_single(5, 1);
        state.delete_cells_dialog.open = true;
        run_frame(&ctx, &mut state, vec![]);
        state.delete_cells_dialog.open = false;
        state.execute_delete_cells_mode(state::DeleteCellsMode::ShiftLeft);
        assert_eq!(state.wb.sheets[0].get_cell(5, 1, &state.wb.string_pool), CellValue::Int(30));

        // B6 sil + yukarı sürükle -> B7 (99) B6'ya gelmeli!
        state.execute_delete_cells_mode(state::DeleteCellsMode::ShiftUp);
        assert_eq!(state.wb.sheets[0].get_cell(5, 1, &state.wb.string_pool), CellValue::Int(99));

        // B6 ekle + sağa sürükle -> 99 C6'ya kaymalı, B6 boş olmalı!
        state.insert_cells_dialog.open = true;
        run_frame(&ctx, &mut state, vec![]);
        state.insert_cells_dialog.open = false;
        state.execute_insert_cells_mode(state::InsertCellsMode::ShiftRight);
        assert_eq!(state.wb.sheets[0].get_cell(5, 1, &state.wb.string_pool), CellValue::Empty);
        assert_eq!(state.wb.sheets[0].get_cell(5, 2, &state.wb.string_pool), CellValue::Int(99));

        // C6 ekle + aşağı sürükle -> 99 C7'ye kaymalı!
        state.selection.set_single(5, 2);
        state.execute_insert_cells_mode(state::InsertCellsMode::ShiftDown);
        assert_eq!(state.wb.sheets[0].get_cell(5, 2, &state.wb.string_pool), CellValue::Empty);
        assert_eq!(state.wb.sheets[0].get_cell(6, 2, &state.wb.string_pool), CellValue::Int(99));
    }

    #[test]
    fn test_ui_v5_1_format_painter_undo_redo_and_fluent_dialogs() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // A1 hücresine özel stil uygula (Kalın + Sarı dolgu + Kırmızı yazı)
        state.selection.set_single(0, 0);
        state.apply_style_to_selection(|st| {
            st.bold = true;
            st.bg_color = Some(ColorRgb::new(255, 242, 204));
            st.font_color = Some(ColorRgb::new(192, 0, 0));
        });
        let painted_sid = state.wb.sheets[0].get_style_id(0, 0);
        assert_ne!(painted_sid, 0);

        // Biçim Boyacısı ile A1'in biçimini kopyala ve B1:C2 aralığına uygula!
        let copied = state.active_cell_style();
        state.format_painter_style = Some(copied.clone());
        state.selection.anchor = state::CellCoord { row: 0, col: 1 };
        state.selection.focus = state::CellCoord { row: 1, col: 2 };
        let orig_b1 = state.wb.sheets[0].get_style_id(0, 1);
        let orig_c2 = state.wb.sheets[0].get_style_id(1, 2);
        if let Some(st_copy) = state.format_painter_style.take() {
            state.apply_style_to_selection(move |st| *st = st_copy.clone());
        }
        assert_eq!(state.wb.sheets[0].get_style_id(0, 1), painted_sid);
        assert_eq!(state.wb.sheets[0].get_style_id(1, 2), painted_sid);

        // Ctrl+Z (Undo) -> Biçim Boyacısı değişikliği tek seferde tamamen geri alınmalı!
        assert!(state.wb.undo(), "Biçim Boyacısı için Ctrl+Z çalışmadı!");
        assert_eq!(state.wb.sheets[0].get_style_id(0, 1), orig_b1);
        assert_eq!(state.wb.sheets[0].get_style_id(1, 2), orig_c2);
        // A1'in kendi stili hâlâ yerinde olmalı
        assert_eq!(state.wb.sheets[0].get_style_id(0, 0), painted_sid);

        // Ctrl+Y (Redo) -> Boyanan biçim geri gelmeli!
        assert!(state.wb.redo(), "Biçim Boyacısı için Ctrl+Y çalışmadı!");
        assert_eq!(state.wb.sheets[0].get_style_id(0, 1), painted_sid);
        assert_eq!(state.wb.sheets[0].get_style_id(1, 2), painted_sid);

        // Dış kenarlık da Ctrl+Z ile geri alınabilmeli!
        state.selection.anchor = state::CellCoord { row: 3, col: 0 };
        state.selection.focus = state::CellCoord { row: 4, col: 1 };
        state.apply_outside_border(BorderLine::Thick, Some(ColorRgb::new(0, 0, 0)));
        assert_ne!(state.wb.sheets[0].get_style_id(3, 0), 0);
        assert!(state.wb.undo());
        assert_eq!(state.wb.sheets[0].get_style_id(3, 0), 0);

        // Modern Fluent düğmeli tüm yeni/güncel diyalogları Açık ve Koyu temada çizdir!
        for _ in 0..2 {
            state.confirm_close_open = true;
            run_frame(&ctx, &mut state, vec![]);
            state.confirm_close_open = false;

            state.delete_cells_dialog.open = true;
            run_frame(&ctx, &mut state, vec![]);
            state.delete_cells_dialog.open = false;

            state.insert_cells_dialog.open = true;
            run_frame(&ctx, &mut state, vec![]);
            state.insert_cells_dialog.open = false;

            state.toggle_theme();
        }
    }

    #[test]
    fn test_ui_v6_formula_shift_on_insert_delete_format_cells_and_shift_undo() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // A1=10, A2=20, A3=30, A4="=SUM(A1:A3)" (=60)
        state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Int(10), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(1, 0, CellValue::Int(20), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(2, 0, CellValue::Int(30), &mut state.wb.string_pool);
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 3, 0, "=SUM(A1:A3)");
        state.wb.sheets[0].finalize_dimensions();
        assert_eq!(state.wb.sheets[0].get_cell(3, 0, &state.wb.string_pool), CellValue::Int(60));

        // 1. Satır 2'nin üstüne yeni boş satır ekle -> Formül A5'e taşınmalı, "=SUM(A1:A4)" olmalı ve 60 kalmalı!
        state.insert_rows_at(1, 1);
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(4, 0)).map(String::as_str),
            Some("=SUM(A1:A4)")
        );
        assert_eq!(state.wb.sheets[0].get_cell(4, 0, &state.wb.string_pool), CellValue::Int(60));

        // 2. Eklenen boş satırı (row 1) sil -> Formül A4'e dönmeli, "=SUM(A1:A3)" olmalı!
        state.selection.set_single(1, 0);
        state.delete_selected_rows();
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(3, 0)).map(String::as_str),
            Some("=SUM(A1:A3)")
        );
        assert_eq!(state.wb.sheets[0].get_cell(3, 0, &state.wb.string_pool), CellValue::Int(60));

        // 3. A sütununun soluna yeni sütun ekle -> Formül B4'e ve "=SUM(B1:B3)" olarak kaymalı!
        state.insert_cols_at(0, 1);
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(3, 1)).map(String::as_str),
            Some("=SUM(B1:B3)")
        );
        assert_eq!(state.wb.sheets[0].get_cell(3, 1, &state.wb.string_pool), CellValue::Int(60));

        // Sütun 0'ı sil -> Formül tekrar A4'e ve "=SUM(A1:A3)" olarak dönmeli!
        state.delete_cols_range(0, 0);
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(3, 0)).map(String::as_str),
            Some("=SUM(A1:A3)")
        );

        // 4. Hücre kaydırarak Sil (ShiftLeft) + Ctrl+Z / Ctrl+Y geri alma doğrulaması!
        state.wb.sheets[0].set_cell_raw(0, 1, CellValue::Int(111), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(0, 2, CellValue::Int(222), &mut state.wb.string_pool);
        state.selection.set_single(0, 1);
        state.execute_delete_cells_mode(state::DeleteCellsMode::ShiftLeft);
        assert_eq!(state.wb.sheets[0].get_cell(0, 1, &state.wb.string_pool), CellValue::Int(222));
        assert!(state.wb.undo(), "ShiftLeft için Ctrl+Z çalışmadı!");
        assert_eq!(state.wb.sheets[0].get_cell(0, 1, &state.wb.string_pool), CellValue::Int(111));
        assert_eq!(state.wb.sheets[0].get_cell(0, 2, &state.wb.string_pool), CellValue::Int(222));
        assert!(state.wb.redo(), "ShiftLeft için Ctrl+Y çalışmadı!");
        assert_eq!(state.wb.sheets[0].get_cell(0, 1, &state.wb.string_pool), CellValue::Int(222));

        // 5. Canlı formül düzenleme renkli aralık vurgusu + hücre içi otomatik tamamlama
        state.selection.set_single(3, 0);
        state.editing = true;
        state.edit_buffer = "=TOPLA(A1:A3)+B1".to_string();
        run_frame(&ctx, &mut state, vec![]);
        state.edit_buffer = "=TOPL".to_string();
        run_frame(&ctx, &mut state, vec![]);
        state.editing = false;

        // 6. Ctrl+1 Hücreleri Biçimlendir (6 sekmenin tamamı + Koyu & Açık tema çizimi)
        state.open_format_cells_dialog();
        for tab in [
            state::FormatCellsTab::Number,
            state::FormatCellsTab::Alignment,
            state::FormatCellsTab::Font,
            state::FormatCellsTab::Border,
            state::FormatCellsTab::Fill,
            state::FormatCellsTab::Protection,
        ] {
            state.format_cells_dialog.tab = tab;
            run_frame(&ctx, &mut state, vec![]);
        }
        state.toggle_theme();
        run_frame(&ctx, &mut state, vec![]);
        state.format_cells_dialog.open = false;
    }

    #[test]
    fn test_v6_2_no_false_dirty_prompt_and_page_setup_outline_groups() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // 1. Yeni boş Kitap1'de tıklama, no-op stil (Genel/default), tek hücre Birleştir -> ASLA dirty olmamalı!
        assert!(!state.wb.has_unsaved_changes());
        state.selection.set_single(11, 3); // D12
        state.apply_style_to_selection(|st| *st = anvilgrid_core::CellStyle::default());
        assert!(!state.wb.has_unsaved_changes(), "No-op stil uygulaması boş Kitap1'i dirty yaptı!");
        state.toggle_merge_selection();
        assert!(!state.wb.has_unsaved_changes(), "1x1 hücrede Birleştir boş Kitap1'i dirty yaptı!");

        // 2. Hücreye değer yaz -> dirty olmalı; Ctrl+Z (undo) yap -> tekrar temiz olmalı!
        state.wb.set_cell_with_undo(0, 0, 0, CellValue::Int(42));
        assert!(state.wb.has_unsaved_changes());
        assert!(state.wb.undo());
        assert!(!state.wb.has_unsaved_changes(), "Ctrl+Z ile başlangıç durumuna dönünce dirty temizlenmedi!");

        // 3. Sayfa Düzeni (Yatay + A3 + Dar Kenar + Yazdırma Alanı) & Ana Hat Satır Gruplandırma
        state.wb.sheets[0].page_setup.landscape = true;
        state.wb.sheets[0].page_setup.paper_size = anvilgrid_core::PaperSize::A3;
        state.wb.sheets[0].page_setup.margin_preset = anvilgrid_core::MarginPreset::Narrow;
        state.wb.sheets[0].page_setup.print_area = Some((0, 0, 5, 3));
        state.wb.sheets[0].group_rows(2, 4);
        assert_eq!(state.wb.sheets[0].set_all_row_groups_collapsed(true), 3);
        assert!(state.wb.sheets[0].is_row_hidden(3));
        assert_eq!(state.wb.sheets[0].set_all_row_groups_collapsed(false), 3);
        assert!(!state.wb.sheets[0].is_row_hidden(3));
        assert_eq!(state.wb.sheets[0].ungroup_rows(2, 4), 1);

        // Sayfa Düzeni ve Veri (Ana Hat) sekmelerini çizdir
        state.active_tab = RibbonTab::PageLayout;
        run_frame(&ctx, &mut state, vec![]);
        state.active_tab = RibbonTab::Data;
        run_frame(&ctx, &mut state, vec![]);
    }

    #[test]
    fn test_ui_v7_split_view_protect_sheet_recent_and_autorecover() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Int(100), &mut state.wb.string_pool);
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 1, 0, "=A1*2");
        state.wb.sheets[0].finalize_dimensions();

        // 1. Sayfa Koruması (yalnızca formüller) -> A2 (formül) kilitli, A1 düzenlenebilir olmalı!
        state.wb.sheets[0].protected = true;
        state.wb.sheets[0].protect_formulas_only = true;
        assert!(!state.wb.sheets[0].is_cell_locked(0, 0));
        assert!(state.wb.sheets[0].is_cell_locked(1, 0));
        state.selection.set_single(1, 0);
        state.editing = true;
        state.edit_buffer = "999".to_string();
        state.commit_edit();
        assert_eq!(
            state.wb.sheets[0].get_cell(1, 0, &state.wb.string_pool),
            CellValue::Int(200),
            "Korumalı formül hücresi yanlışlıkla değiştirildi!"
        );

        // Tam sayfa koruması -> A1 de silinememeli!
        state.wb.sheets[0].protect_formulas_only = false;
        state.selection.set_single(0, 0);
        state.clear_selected_cells();
        assert_eq!(
            state.wb.sheets[0].get_cell(0, 0, &state.wb.string_pool),
            CellValue::Int(100)
        );
        state.wb.sheets[0].protected = false;

        // 2. Bölünmüş Görünüm (Split View) çizimi
        state.split_view_enabled = true;
        state.split_scroll_y = 220.0;
        run_frame(&ctx, &mut state, vec![]);
        state.split_view_enabled = false;

        // 3. Koruma & Otomatik Kurtarma diyalogları + Dosya Son Kullanılanlar
        state.protect_sheet_dialog.open = true;
        run_frame(&ctx, &mut state, vec![]);
        state.protect_sheet_dialog.open = false;

        state.autorecover_prompt = Some(persistence::AutoRecoverInfo {
            backup_path: std::env::temp_dir().join("dummy_ar.xlsx"),
            original_name: "Kitap1".to_string(),
            saved_at: "22.12.2026 13:45:00".to_string(),
        });
        run_frame(&ctx, &mut state, vec![]);
        state.autorecover_prompt = None;

        state.active_tab = RibbonTab::File;
        run_frame(&ctx, &mut state, vec![]);
        state.active_tab = RibbonTab::Review;
        run_frame(&ctx, &mut state, vec![]);
        state.active_tab = RibbonTab::View;
        run_frame(&ctx, &mut state, vec![]);
    }

    #[test]
    fn test_ui_click_font_button_and_all_ribbon_popups() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        assert!(
            !font_mgr.family_names.is_empty(),
            "Sistem fontları bulunamadı!"
        );
        let mut state = AppState::new(font_mgr);
        // Hücreye metin koy ki font değişikliği gerçekten çizilsin
        state.wb.sheets[0].set_cell_raw(
            0,
            0,
            CellValue::Text("Merhaba Dünya 123".into()),
            &mut state.wb.string_pool,
        );
        state.wb.sheets[0].finalize_dimensions();

        // 1. İlk kare
        run_frame(&ctx, &mut state, vec![]);

        // 2. Font seçici butonuna gerçek fare tıklaması gönder (Segoe UI kutusu ~x=240, y=58)
        let click_at = |ctx: &egui::Context, state: &mut AppState, pos: Pos2| {
            run_frame(
                ctx,
                state,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
            run_frame(
                ctx,
                state,
                vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                }],
            );
        };

        // Font seçiciyi gerçek tıklamayla aç ve açık kaldığını doğrula
        click_at(&ctx, &mut state, Pos2::new(240.0, 58.0));
        assert!(
            matches!(state.active_ribbon_popup, Some(RibbonPopup::FontPicker(_))),
            "Font seçici tıklamayla açılmadı!"
        );
        // Bir sonraki karede hala açık olmalı (kendi tıklamasıyla kapanmamalı!)
        run_frame(&ctx, &mut state, vec![]);
        assert!(
            matches!(state.active_ribbon_popup, Some(RibbonPopup::FontPicker(_))),
            "Font seçici açıldıktan hemen sonra kapandı!"
        );

        // Arama kutusunu test et
        state.font_search_query = "Arial".to_string();
        run_frame(&ctx, &mut state, vec![]);
        state.font_search_query.clear();
        run_frame(&ctx, &mut state, vec![]);

        // Aynı Font butonuna 2. kez tıklayınca temizce kapanmalı!
        click_at(&ctx, &mut state, Pos2::new(240.0, 58.0));
        assert!(
            state.active_ribbon_popup.is_none(),
            "Font seçici kendi butonuna tekrar tıklayınca kapanmadı!"
        );

        // Tekrar aç, içinden bir font satırına tıkla ve alttaki A1 seçiminin değişmediğini doğrula!
        click_at(&ctx, &mut state, Pos2::new(240.0, 58.0));
        assert!(matches!(state.active_ribbon_popup, Some(RibbonPopup::FontPicker(_))));
        let anchor_before = state.selection.anchor;
        if let Some(RibbonPopup::FontPicker(pos)) = state.active_ribbon_popup {
            // Popup içi ilk font satırına tıkla
            click_at(&ctx, &mut state, Pos2::new(pos.x + 80.0, pos.y + 72.0));
        }
        assert!(
            state.active_ribbon_popup.is_none(),
            "Font seçildikten sonra açılır pencere kapanmadı!"
        );
        assert_eq!(
            state.selection.anchor, anchor_before,
            "Popup içine tıklamak alttaki hücre seçimini bozdu!"
        );

        // 3. Sistemde bulunan TÜM fontları (177+ Windows & Office fontunun TAMAMI) tek tek uygula ve çiz!
        let test_fonts: Vec<String> = state.fonts.family_names.clone();
        println!("Test edilen font sayısı: {} (TAMAMI)", test_fonts.len());
        for fname in test_fonts {
            state.apply_style_to_selection(|st| {
                st.font_name = fname.clone();
                st.bold = true;
                st.italic = true;
                st.underline = true;
                st.font_size = 14;
                st.bg_color = Some(ColorRgb::new(255, 242, 204));
                st.font_color = Some(ColorRgb::new(0, 112, 192));
                st.borders = CellBorders::all(BorderLine::Thick, Some(ColorRgb::new(192, 0, 0)));
            });
            // 1. kare: lazy load başlatır (güvenli fallback ile çizer), 2. kare: gerçek fontla çizer
            run_frame(&ctx, &mut state, vec![]);
            run_frame(&ctx, &mut state, vec![]);
        }

        // 4. Kenarlık ▾, Dolgu ▾, Yazı Rengi ▾ butonlarına gerçek tıklama + popup içi tıklama!
        for (drop_x, expected_name) in [
            (305.0_f32, "BorderMenu"),
            (345.0_f32, "FillColor"),
            (385.0_f32, "FontColor"),
        ] {
            click_at(&ctx, &mut state, Pos2::new(drop_x, 88.0));
            assert!(
                state.active_ribbon_popup.is_some(),
                "{} açılır oku tıklamayla açılmadı (x={})!",
                expected_name,
                drop_x
            );
            run_frame(&ctx, &mut state, vec![]);
            assert!(
                state.active_ribbon_popup.is_some(),
                "{} açıldıktan hemen sonra kapandı!",
                expected_name
            );
            // Popup'ın içindeki ilk seçeneğe gerçek tıklama yap!
            if let Some(p) = state.active_ribbon_popup {
                let anchor = match p {
                    RibbonPopup::BorderMenu(pos)
                    | RibbonPopup::FillColor(pos)
                    | RibbonPopup::FontColor(pos)
                    | RibbonPopup::FontPicker(pos)
                    | RibbonPopup::FontSizeMenu(pos)
                    | RibbonPopup::CellStyles(pos)
                    | RibbonPopup::CondFormatMenu(pos)
                    | RibbonPopup::RibbonOverflow(pos)
                    | RibbonPopup::QuickFormulaMenu(pos)
                    | RibbonPopup::UndoHistory(pos)
                    | RibbonPopup::RedoHistory(pos)
                    | RibbonPopup::QatCustomize(pos) => pos,
                };
                // Başlığın hemen altındaki ilk seçenek/renk kutusuna tıkla
                click_at(&ctx, &mut state, Pos2::new(anchor.x + 22.0, anchor.y + 42.0));
            }
            assert!(
                state.active_ribbon_popup.is_none(),
                "{} içinde seçim yapıldıktan sonra kapanmadı!",
                expected_name
            );
        }

        // 5. Tüm 8 şerit sekmesini tek tek çizdir (Koyu ve Açık modda)
        for tab in [
            RibbonTab::File,
            RibbonTab::Home,
            RibbonTab::Insert,
            RibbonTab::PageLayout,
            RibbonTab::Formulas,
            RibbonTab::Data,
            RibbonTab::Review,
            RibbonTab::View,
        ] {
            state.active_tab = tab;
            run_frame(&ctx, &mut state, vec![]);
        }
        state.toggle_theme();
        state.active_tab = RibbonTab::Home;
        run_frame(&ctx, &mut state, vec![]);
    }

    /// Çizilen egui şekil ağacı içinden belirli renkteki tüm dikdörtgenleri toplar.
    fn collect_filled_rects_with_color(
        shapes: &[egui::epaint::ClippedShape],
        target: egui::Color32,
        out: &mut Vec<Rect>,
    ) {
        fn walk(shape: &egui::Shape, target: egui::Color32, out: &mut Vec<Rect>) {
            match shape {
                egui::Shape::Rect(r) if r.fill == target => out.push(r.rect),
                egui::Shape::Vec(v) => {
                    for s in v {
                        walk(s, target, out);
                    }
                }
                _ => {}
            }
        }
        for cs in shapes {
            walk(&cs.shape, target, out);
        }
    }

    #[test]
    fn test_ui_v7_0_1_tall_row_rendering_and_hit_testing() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // Kullanıcının bildirdiği birebir senaryo: Satır 15 (indeks 14) yüksekliği 150 px ve tam satır seçili!
        state.wb.active_sheet_mut().set_row_height(14, 150.0);
        state.wb.set_cell_with_undo(0, 14, 0, CellValue::Text("Uzun Satır 15".into()));
        state.wb.set_cell_with_undo(0, 15, 0, CellValue::Text("Satır 16".into()));
        state.selection.anchor = state::CellCoord { row: 14, col: 0 };
        state.selection.focus = state::CellCoord { row: 14, col: 25 };
        state.is_full_row_selection = true;

        // İlk kare ile yerleşimi oturt, ikinci karede üretilen gerçek çizim şekillerini denetle!
        run_frame(&ctx, &mut state, vec![]);
        let out = run_frame_with_input(&ctx, &mut state, RawInput::default());
        let pal = state.palette();

        let mut sel_rects = Vec::new();
        collect_filled_rects_with_color(&out.shapes, pal.selection_fill, &mut sel_rects);
        assert!(
            !sel_rects.is_empty(),
            "Satır 15 için seçim dolgu dikdörtgeni çizilmedi!"
        );
        let max_sel_h = sel_rects
            .iter()
            .map(|r| r.height())
            .fold(0.0_f32, f32::max);
        assert!(
            max_sel_h >= 149.0,
            "Satır 15 seçim dolgusu tam 150px yüksekliğinde çizilmedi (bulunan: {:.1}px) — siyah boşluk hatası!",
            max_sel_h
        );

        let mut hdr_rects = Vec::new();
        collect_filled_rects_with_color(&out.shapes, pal.header_active_bg, &mut hdr_rects);
        let row15_hdr = hdr_rects
            .iter()
            .find(|r| r.width() <= 60.0 && r.height() >= 149.0)
            .copied()
            .expect("Satır 15 başlığı tam 150px yüksekliğinde çizilmedi!");

        // Satır 15'in ALT YARISINA (üstten +120px aşağıya, 22px'nin çok ötesine!) tıkla → Satır 15 (indeks 14) seçilmeli!
        let click_lower_half = Pos2::new(120.0, row15_hdr.min.y + 120.0);
        run_frame(&ctx, &mut state, vec![Event::PointerMoved(click_lower_half)]);
        run_frame(
            &ctx,
            &mut state,
            vec![Event::PointerButton {
                pos: click_lower_half,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
        );
        run_frame(
            &ctx,
            &mut state,
            vec![Event::PointerButton {
                pos: click_lower_half,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(
            state.selection.anchor.row, 14,
            "150px satırın alt yarısına tıklamak satır 15'i (indeks 14) seçmedi!"
        );

        // Satır 15'in hemen altına (+156px) tıkla → kesintisiz şekilde Satır 16 (indeks 15) seçilmeli!
        let click_row16 = Pos2::new(120.0, row15_hdr.min.y + 156.0);
        run_frame(&ctx, &mut state, vec![Event::PointerMoved(click_row16)]);
        run_frame(
            &ctx,
            &mut state,
            vec![Event::PointerButton {
                pos: click_row16,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
        );
        run_frame(
            &ctx,
            &mut state,
            vec![Event::PointerButton {
                pos: click_row16,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(
            state.selection.anchor.row, 15,
            "Satır 15'in hemen altındaki tık Satır 16'yı (indeks 15) seçmedi!"
        );

        // Dondurulmuş özel yüksek satır + kaydırma testi (0 panik, 0 üst üste binme)
        state.wb.active_sheet_mut().freeze_rows = 1;
        state.wb.active_sheet_mut().set_row_height(0, 48.0);
        for sy in [0.0, 120.0, 280.0, 360.0, 520.0, 0.0] {
            state.scroll_y = sy;
            run_frame(&ctx, &mut state, vec![]);
        }
    }

    #[test]
    fn test_ui_v7_0_1_row_drag_resize_multi_select_and_autofit() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);
        state.wb.mark_clean();

        // Satır 1 (indeks 0) seçili olsun ki başlık kutusunun tam ekran Y koordinatını okuyalım
        state.selection.anchor = state::CellCoord { row: 0, col: 0 };
        state.selection.focus = state::CellCoord { row: 0, col: 0 };
        run_frame(&ctx, &mut state, vec![]);
        let out = run_frame_with_input(&ctx, &mut state, RawInput::default());
        let pal = state.palette();

        let mut hdr_rects = Vec::new();
        collect_filled_rects_with_color(&out.shapes, pal.header_active_bg, &mut hdr_rects);
        let row0_hdr = hdr_rects
            .iter()
            .find(|r| r.width() <= 60.0 && (r.height() - 22.0).abs() <= 2.0)
            .copied()
            .expect("Satır 1 başlık dikdörtgeni bulunamadı!");

        // 1. Satır 1 alt kenarına fareyi getir → ResizeVertical imleci çıkmalı!
        let border_pos = Pos2::new(row0_hdr.center().x, row0_hdr.max.y);
        let hover_out = run_frame_with_input(
            &ctx,
            &mut state,
            RawInput {
                events: vec![Event::PointerMoved(border_pos)],
                ..Default::default()
            },
        );
        assert_eq!(
            hover_out.platform_output.cursor_icon,
            egui::CursorIcon::ResizeVertical,
            "Satır başlığı alt kenarında dikey boyutlandırma imleci görünmedi!"
        );

        // 2. Basılı tutup +68px aşağı sürükle (22px → 90px)
        let drag_target = Pos2::new(border_pos.x, border_pos.y + 68.0);
        run_frame(
            &ctx,
            &mut state,
            vec![
                Event::PointerMoved(border_pos),
                Event::PointerButton {
                    pos: border_pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        assert!(state.resizing_row.is_some(), "Satır sürükleme başlamadı!");
        run_frame(&ctx, &mut state, vec![Event::PointerMoved(drag_target)]);
        let h_after_drag = state.wb.active_sheet().row_height(0);
        assert!(
            (h_after_drag - 90.0).abs() <= 2.0,
            "Sürüklenen satır yüksekliği ~90px olmalıydı, bulunan: {:.1}px",
            h_after_drag
        );
        assert!(state.wb.dirty, "Satır yüksekliği değişince dirty işaretlenmedi!");

        // Bırak → sürükleme bitmeli
        run_frame(
            &ctx,
            &mut state,
            vec![Event::PointerButton {
                pos: drag_target,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(state.resizing_row.is_none(), "Fare bırakılınca sürükleme bitmedi!");

        // 3. Çoklu satır seçimi (Satır 2..=4) ile tek sürüklemede tüm seçili satırları uzat!
        state.selection.anchor = state::CellCoord { row: 1, col: 0 };
        state.selection.focus = state::CellCoord { row: 3, col: 25 };
        state.is_full_row_selection = true;
        run_frame(&ctx, &mut state, vec![]);
        let row1_bottom_y = row0_hdr.min.y + h_after_drag.round() + 22.0;
        let r1_border = Pos2::new(row0_hdr.center().x, row1_bottom_y);
        run_frame(&ctx, &mut state, vec![Event::PointerMoved(r1_border)]);
        run_frame(
            &ctx,
            &mut state,
            vec![Event::PointerButton {
                pos: r1_border,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
        );
        let r1_drag = Pos2::new(r1_border.x, r1_border.y + 40.0);
        run_frame(&ctx, &mut state, vec![Event::PointerMoved(r1_drag)]);
        run_frame(
            &ctx,
            &mut state,
            vec![Event::PointerButton {
                pos: r1_drag,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        for r in 1..=3 {
            let rh = state.wb.active_sheet().row_height(r);
            assert!(
                (rh - 62.0).abs() <= 2.0,
                "Çoklu seçili satır {} ~62px olmalıydı, bulunan: {:.1}px",
                r + 1,
                rh
            );
        }

        // 4. Satır otomatik sığdırma (auto_fit_row): çok satırlı 16pt metin → genişler, boş satır → 22px'e döner
        state.wb.set_cell_with_undo(
            0,
            4,
            0,
            CellValue::Text("Birinci satır\nİkinci satır\nÜçüncü satır".into()),
        );
        state.wb.apply_style_to_range(0, 4, 4, 0, 0, |st| {
            st.font_size = 16;
            st.wrap_text = true;
        });
        state.wb.active_sheet_mut().set_row_height(4, 18.0);
        let fitted = {
            let pool = &state.wb.string_pool;
            let st = &state.wb.style_table;
            state.wb.sheets[0].auto_fit_row(4, pool, st)
        };
        assert!(
            fitted >= 65.0,
            "3 satırlı 16pt hücre için auto_fit_row >= 65px olmalıydı, bulunan: {:.1}px",
            fitted
        );

        // Boş ama 140px uzatılmış satırda auto_fit_row varsayılan 22px'e geri döndürmeli
        state.wb.active_sheet_mut().set_row_height(8, 140.0);
        let reset_h = {
            let pool = &state.wb.string_pool;
            let st = &state.wb.style_table;
            state.wb.sheets[0].auto_fit_row(8, pool, st)
        };
        assert!((reset_h - 22.0).abs() < 0.5);

        // 5. XLSX kayıt & geri yükleme doğrulaması (özel satır yükseklikleri dosyaya yazılıp okunmalı)
        let tmp = std::env::temp_dir().join("anvilgrid_v701_row_heights.xlsx");
        anvilgrid_io::save_workbook(&state.wb, &tmp).expect("XLSX kaydı başarısız!");
        let loaded = anvilgrid_io::open_workbook(&tmp).expect("XLSX yükleme başarısız!");
        let _ = std::fs::remove_file(&tmp);
        let loaded_h0 = loaded.sheets[0].row_height(0);
        assert!(
            (loaded_h0 - h_after_drag).abs() <= 2.5,
            "XLSX geri yüklemede satır 1 yüksekliği korunmadı (beklenen {:.1}, okunan {:.1})",
            h_after_drag,
            loaded_h0
        );
    }

    #[test]
    fn test_ui_v8_0_0_valign_freeze_undo_resize_merge_cut_drag_and_floating() {
        use anvilgrid_core::{ChartKind, ChartSpec, EmbeddedImage, VAlign};

        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // 1. Dikey Hizalama (Top / Center / Bottom) + uzun satırda çizim + XLSX round-trip
        state.wb.active_sheet_mut().set_row_height(0, 100.0);
        state.wb.set_cell_with_undo(0, 0, 0, CellValue::Text("Üst".into()));
        state.wb.set_cell_with_undo(0, 0, 1, CellValue::Text("Orta".into()));
        state.wb.set_cell_with_undo(0, 0, 2, CellValue::Text("Alt".into()));
        state.wb.apply_style_to_range(0, 0, 0, 0, 0, |st| st.v_align = VAlign::Top);
        state.wb.apply_style_to_range(0, 0, 0, 1, 1, |st| st.v_align = VAlign::Center);
        state.wb.apply_style_to_range(0, 0, 0, 2, 2, |st| st.v_align = VAlign::Bottom);

        // 2. Tam Bölmeleri Dondur (3 satır + 2 sütun) + kaydırma
        state.wb.active_sheet_mut().freeze_rows = 3;
        state.wb.active_sheet_mut().freeze_cols = 2;
        state.scroll_x = 240.0;
        state.scroll_y = 180.0;
        run_frame(&ctx, &mut state, vec![]);
        let tmp = std::env::temp_dir().join("anvilgrid_v800_roundtrip.xlsx");
        anvilgrid_io::save_workbook(&state.wb, &tmp).expect("v8 XLSX kaydı başarısız");
        let loaded = anvilgrid_io::open_workbook(&tmp).expect("v8 XLSX okuma başarısız");
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(loaded.sheets[0].freeze_rows, 3);
        assert_eq!(loaded.sheets[0].freeze_cols, 2);
        let s_top = loaded.style_table.get(loaded.sheets[0].get_style_id(0, 0)).v_align;
        let s_bot = loaded.style_table.get(loaded.sheets[0].get_style_id(0, 2)).v_align;
        assert_eq!(s_top, VAlign::Top, "VAlign::Top XLSX round-trip korunmadı!");
        assert_eq!(s_bot, VAlign::Bottom, "VAlign::Bottom XLSX round-trip korunmadı!");

        // Dondurma ve kaydırmayı sıfırla, diğer etkileşimleri temiz zeminde test et
        state.wb.active_sheet_mut().freeze_rows = 0;
        state.wb.active_sheet_mut().freeze_cols = 0;
        state.wb.active_sheet_mut().set_row_height(0, 22.0);
        state.scroll_x = 0.0;
        state.scroll_y = 0.0;
        state.wb.undo_stack.clear();

        // 3. Hücre Birleştirme için Ctrl+Z / Ctrl+Y
        state.selection.anchor = state::CellCoord { row: 1, col: 0 };
        state.selection.focus = state::CellCoord { row: 2, col: 1 };
        state.toggle_merge_selection();
        assert_eq!(state.wb.active_sheet().merged_ranges.len(), 1);
        assert!(state.wb.undo());
        assert_eq!(state.wb.active_sheet().merged_ranges.len(), 0, "Birleştirme Ctrl+Z ile geri alınmadı!");
        assert!(state.wb.redo());
        assert_eq!(state.wb.active_sheet().merged_ranges.len(), 1, "Birleştirme Ctrl+Y ile yinelenmedi!");
        assert!(state.wb.undo());

        // 4. Satır sürükle-uzat için Ctrl+Z / Ctrl+Y
        state.selection.set_single(0, 0);
        run_frame(&ctx, &mut state, vec![]);
        let out = run_frame_with_input(&ctx, &mut state, RawInput::default());
        let pal = state.palette();
        let mut hdr_rects = Vec::new();
        collect_filled_rects_with_color(&out.shapes, pal.header_active_bg, &mut hdr_rects);
        let row0_hdr = hdr_rects
            .iter()
            .find(|r| r.width() <= 60.0 && (r.height() - 22.0).abs() <= 2.0)
            .copied()
            .expect("Satır 1 başlığı bulunamadı");
        let col0_hdr = hdr_rects
            .iter()
            .find(|r| r.height() <= 30.0 && r.width() >= 60.0)
            .copied()
            .expect("Sütun A başlığı bulunamadı");

        let r_border = Pos2::new(row0_hdr.center().x, row0_hdr.max.y);
        let r_drag = Pos2::new(r_border.x, r_border.y + 58.0);
        run_frame(&ctx, &mut state, vec![Event::PointerMoved(r_border)]);
        run_frame(
            &ctx,
            &mut state,
            vec![Event::PointerButton {
                pos: r_border,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
        );
        run_frame(&ctx, &mut state, vec![Event::PointerMoved(r_drag)]);
        run_frame(
            &ctx,
            &mut state,
            vec![Event::PointerButton {
                pos: r_drag,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!((state.wb.active_sheet().row_height(0) - 80.0).abs() <= 2.0);
        assert!(state.wb.undo(), "Satır yüksekliği Ctrl+Z başarısız!");
        assert!((state.wb.active_sheet().row_height(0) - 22.0).abs() <= 1.0);
        assert!(state.wb.redo(), "Satır yüksekliği Ctrl+Y başarısız!");
        assert!((state.wb.active_sheet().row_height(0) - 80.0).abs() <= 2.0);
        assert!(state.wb.undo());

        // 5. Çoklu sütun seçimi (A..=C) + toplu sütun genişletme + tek Ctrl+Z
        state.selection.anchor = state::CellCoord { row: 0, col: 0 };
        state.selection.focus = state::CellCoord { row: 50, col: 2 };
        state.is_full_col_selection = true;
        run_frame(&ctx, &mut state, vec![]);
        let orig_w0 = state.wb.active_sheet().col_width(0);
        let c_border = Pos2::new(col0_hdr.max.x, col0_hdr.center().y);
        let c_drag = Pos2::new(c_border.x + 50.0, c_border.y);
        run_frame(&ctx, &mut state, vec![Event::PointerMoved(c_border)]);
        run_frame(
            &ctx,
            &mut state,
            vec![Event::PointerButton {
                pos: c_border,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
        );
        run_frame(&ctx, &mut state, vec![Event::PointerMoved(c_drag)]);
        run_frame(
            &ctx,
            &mut state,
            vec![Event::PointerButton {
                pos: c_drag,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        for c in 0..=2 {
            assert!(
                (state.wb.active_sheet().col_width(c) - (orig_w0 + 50.0)).abs() <= 2.5,
                "Çoklu seçili sütun {} genişlemedi!",
                c
            );
        }
        assert!(state.wb.undo(), "Sütun genişliği Ctrl+Z başarısız!");
        for c in 0..=2 {
            assert!((state.wb.active_sheet().col_width(c) - orig_w0).abs() <= 1.5);
        }

        // 6. Gerçek Ctrl+X (Kes-Taşı) + kesikli çerçeve + Ctrl+V + Ctrl+Z
        state.is_full_col_selection = false;
        state.wb.set_cell_with_undo(0, 3, 0, CellValue::Int(777));
        state.wb.apply_style_to_range(0, 3, 3, 0, 0, |st| st.bold = true);
        state.selection.set_single(3, 0);
        state.cut_selection_to_clipboard();
        assert!(state.cut_source_range.is_some());
        run_frame(&ctx, &mut state, vec![]); // Kesikli çerçeveyi çiz
        state.selection.set_single(6, 3); // D7
        state.paste_from_clipboard();
        assert!(state.cut_source_range.is_none());
        assert_eq!(state.wb.active_sheet().get_cell(3, 0, &state.wb.string_pool), CellValue::Empty);
        assert_eq!(state.wb.active_sheet().get_cell(6, 3, &state.wb.string_pool), CellValue::Int(777));
        assert!(state.wb.style_table.get(state.wb.active_sheet().get_style_id(6, 3)).bold);
        assert!(state.wb.undo(), "Kes-Taşı Ctrl+Z başarısız!");
        assert_eq!(state.wb.active_sheet().get_cell(3, 0, &state.wb.string_pool), CellValue::Int(777));
        assert_eq!(state.wb.active_sheet().get_cell(6, 3, &state.wb.string_pool), CellValue::Empty);

        // 7. Sürükle-bırak hücre bloğu taşıma + Ctrl+Z
        state.move_cell_block((3, 3, 0, 0), 8, 2);
        assert_eq!(state.wb.active_sheet().get_cell(3, 0, &state.wb.string_pool), CellValue::Empty);
        assert_eq!(state.wb.active_sheet().get_cell(8, 2, &state.wb.string_pool), CellValue::Int(777));
        assert!(state.wb.undo());
        assert_eq!(state.wb.active_sheet().get_cell(3, 0, &state.wb.string_pool), CellValue::Int(777));

        // 8. Izgara üzerinde yüzen resim + canlı grafik katmanı (render + doku önbelleği + sürükleme + silme)
        state.wb.set_cell_with_undo(0, 1, 0, CellValue::Text("Ocak".into()));
        state.wb.set_cell_with_undo(0, 1, 1, CellValue::Int(120));
        state.wb.set_cell_with_undo(0, 2, 0, CellValue::Text("Şubat".into()));
        state.wb.set_cell_with_undo(0, 2, 1, CellValue::Int(240));
        state.wb.active_sheet_mut().charts.push(ChartSpec {
            title: "Aylık Satış".into(),
            kind: ChartKind::Bar,
            label_col: 0,
            value_col: 1,
            r0: 1,
            r1: 2,
            linked_pivot: false,
        });
        // Gerçek 4x4 yeşil PNG görsel üret
        let img_buf = image::RgbaImage::from_pixel(4, 4, image::Rgba([33, 150, 83, 255]));
        let mut tiny_png: Vec<u8> = Vec::new();
        image::DynamicImage::ImageRgba8(img_buf)
            .write_to(&mut std::io::Cursor::new(&mut tiny_png), image::ImageFormat::Png)
            .expect("Test PNG oluşturulamadı");
        state.wb.active_sheet_mut().images.push(EmbeddedImage {
            name: "logo.png".into(),
            ext: "png".into(),
            anchor_row: 1,
            anchor_col: 2,
            width_px: 120,
            height_px: 80,
            bytes: tiny_png,
        });
        run_frame(&ctx, &mut state, vec![]);
        assert!(
            !state.image_tex_cache.is_empty(),
            "Gömülü PNG görsel GPU doku önbelleğine yüklenmedi!"
        );
        // Yüzen grafiği seçip Delete ile sil
        state.selected_floating_obj = Some(state::FloatingObjId::Chart(0));
        run_frame(
            &ctx,
            &mut state,
            vec![Event::Key {
                key: egui::Key::Delete,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(
            state.wb.active_sheet().charts.is_empty(),
            "Seçili yüzen grafik Delete tuşuyla silinmedi!"
        );
    }

    #[test]
    fn test_ui_v8_1_0_formula_arrows_tab_mouse_pick_autoclose_and_cursor_stability() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // Kullanıcının ekran görüntüsündeki birebir tablo: A3:A7 = 1, 2, 3, 4, 5; B3'e =TOPLA(A3:A7) yaz!
        for (i, v) in [1_i64, 2, 3, 4, 5].iter().enumerate() {
            state.wb.set_cell_with_undo(0, 2 + i, 0, CellValue::Int(*v));
        }
        state.selection.set_single(2, 1); // B3
        run_frame(&ctx, &mut state, vec![]);
        let cells_rect = state.last_cells_rect.expect("cells_rect kaydedilmedi!");

        // 1. Formül çubuğunda `=topla` yaz → ↓ ile TOPLA.ÇARPIM'a in, ↑ ile TOPLA'ya dön, Tab ile `=TOPLA(` tamamla!
        let fb_id = egui::Id::new("excel_formula_bar_input");
        state.formula_bar_focused = true;
        state.edit_buffer = "=topla".to_string();
        ctx.memory_mut(|m| m.request_focus(fb_id));
        run_frame(&ctx, &mut state, vec![]);
        assert_eq!(state.formula_ac_index, 0);

        // ↓ tuşu → 2. öneri (TOPLA.ÇARPIM) seçilmeli!
        run_frame(
            &ctx,
            &mut state,
            vec![Event::Key {
                key: egui::Key::ArrowDown,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(
            state.formula_ac_index, 1,
            "Aşağı ok tuşu formül öneri listesinde ilerlemedi!"
        );

        // ↑ tuşu → tekrar 1. öneri (TOPLA) seçilmeli!
        run_frame(
            &ctx,
            &mut state,
            vec![Event::Key {
                key: egui::Key::ArrowUp,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(
            state.formula_ac_index, 0,
            "Yukarı ok tuşu formül öneri listesinde geri dönmedi!"
        );

        // Tab tuşu → odak kaybolmadan `=TOPLA(` tamamlanmalı!
        run_frame(
            &ctx,
            &mut state,
            vec![Event::Key {
                key: egui::Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(state.edit_buffer, "=TOPLA(", "Tab ile otomatik tamamlama çalışmadı!");
        assert!(
            state.formula_bar_focused,
            "Tab sonrasında formül çubuğu odağını kaybetti!"
        );

        // Canlı parametre ipucu kontrolü (`=TOPLA(` → arg 0, `=TOPLA(A3:A7; ` → arg 1)
        let (meta0, arg0) = formula_ui::active_function_call(&state.edit_buffer)
            .expect("Aktif TOPLA işlev ipucu bulunamadı!");
        assert_eq!(meta0.en, "SUM");
        assert_eq!(arg0, 0);
        let (_, arg1) = formula_ui::active_function_call("=TOPLA(A3:A7; ")
            .expect("2. parametre ipucu bulunamadı!");
        assert_eq!(arg1, 1);

        // 2. Fareyle A3'e basıp A7'ye sürükle → canlı olarak `=TOPLA(A3:A7` olmalı ve kararlı Crosshair göstermeli!
        let a3_pos = Pos2::new(cells_rect.min.x + 40.0, cells_rect.min.y + 2.0 * 22.0 + 11.0);
        let a7_pos = Pos2::new(cells_rect.min.x + 40.0, cells_rect.min.y + 6.0 * 22.0 + 11.0);
        let hover_out = run_frame_with_input(
            &ctx,
            &mut state,
            RawInput {
                events: vec![Event::PointerMoved(a3_pos)],
                ..Default::default()
            },
        );
        assert_eq!(
            hover_out.platform_output.cursor_icon,
            egui::CursorIcon::Crosshair,
            "Formül hücre seçim modunda imleç kararlı Crosshair olmalı!"
        );

        run_frame(
            &ctx,
            &mut state,
            vec![Event::PointerButton {
                pos: a3_pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(state.edit_buffer, "=TOPLA(A3", "A3 tıklaması formüle eklenmedi!");
        assert!(state.formula_bar_focused, "Hücre tıklaması formül düzenlemeyi bozdu!");

        run_frame(&ctx, &mut state, vec![Event::PointerMoved(a7_pos)]);
        assert_eq!(state.edit_buffer, "=TOPLA(A3:A7", "A3:A7 sürüklemesi aralığı güncellemedi!");

        run_frame(
            &ctx,
            &mut state,
            vec![Event::PointerButton {
                pos: a7_pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(state.edit_buffer, "=TOPLA(A3:A7");
        assert!(state.formula_bar_focused);

        // 3. Parantezi kapatmadan doğrudan Enter'a bas → otomatik `)` kapatıp B3 = 15 hesaplamalı!
        run_frame(
            &ctx,
            &mut state,
            vec![Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(
            matches!(
                state.wb.active_sheet().get_cell(2, 1, &state.wb.string_pool),
                CellValue::Int(15) | CellValue::Float(15.0)
            ),
            "Otomatik parantez kapama sonrası B3 = 15 olmalıydı!"
        );

        // 4. Hücre içi düzenlemede (inline) aynı akış: B4'te `=ort` + Tab + fareyle A3:A7 + Enter → 3.0!
        state.selection.set_single(3, 1); // B4
        state.editing = true;
        state.edit_buffer = "=ort".to_string();
        let inline_id = egui::Id::new("inline_cell_editor_input");
        ctx.memory_mut(|m| m.request_focus(inline_id));
        run_frame(&ctx, &mut state, vec![]);
        run_frame(
            &ctx,
            &mut state,
            vec![Event::Key {
                key: egui::Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(state.edit_buffer, "=ORTALAMA(");
        // Fareyle A3..A7 seç
        run_frame(&ctx, &mut state, vec![Event::PointerMoved(a3_pos)]);
        run_frame(
            &ctx,
            &mut state,
            vec![Event::PointerButton {
                pos: a3_pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
        );
        run_frame(&ctx, &mut state, vec![Event::PointerMoved(a7_pos)]);
        run_frame(
            &ctx,
            &mut state,
            vec![Event::PointerButton {
                pos: a7_pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(state.edit_buffer, "=ORTALAMA(A3:A7");
        run_frame(
            &ctx,
            &mut state,
            vec![Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(
            matches!(
                state.wb.active_sheet().get_cell(3, 1, &state.wb.string_pool),
                CellValue::Int(3) | CellValue::Float(3.0)
            ),
            "Hücre içi =ORTALAMA(A3:A7) sonucu 3 olmalıydı!"
        );

        // 5. İmleç Kararlılığı Kontrolü: Normal seçili hücrenin iç kısmında imleç titreyip Grab'e dönmemeli!
        state.selection.set_single(2, 1); // B3 (100px x 22px)
        run_frame(&ctx, &mut state, vec![]);
        let b3_center = Pos2::new(cells_rect.min.x + 150.0, cells_rect.min.y + 2.0 * 22.0 + 11.0);
        for dx in [-15.0_f32, -5.0, 0.0, 5.0, 15.0] {
            let p = Pos2::new(b3_center.x + dx, b3_center.y);
            let o = run_frame_with_input(
                &ctx,
                &mut state,
                RawInput {
                    events: vec![Event::PointerMoved(p)],
                    ..Default::default()
                },
            );
            assert_eq!(
                o.platform_output.cursor_icon,
                egui::CursorIcon::Crosshair,
                "Hücre içinde imleç kararlı Excel artı (Crosshair) olmalıydı (dx={}): {:?}",
                dx,
                o.platform_output.cursor_icon
            );
        }
    }

    #[test]
    fn test_ui_v8_1_1_fill_handle_undo_ctrl_multi_formula_pick_and_drag_cursor() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // 1. Köşeden aşağı çekerek otomatik doldurma + Ctrl+Z / Ctrl+Y doğrulaması!
        state.wb.set_cell_with_undo(0, 0, 0, CellValue::Int(10));
        state.wb.set_cell_with_undo(0, 1, 0, CellValue::Int(20));
        state.apply_fill_handle((0, 1, 0, 0), 4, 0); // A1:A2 → A5 (10, 20, 30, 40, 50)
        assert_eq!(state.wb.active_sheet().get_cell(2, 0, &state.wb.string_pool), CellValue::Int(30));
        assert_eq!(state.wb.active_sheet().get_cell(4, 0, &state.wb.string_pool), CellValue::Int(50));
        assert!(state.wb.undo(), "Fill Handle Ctrl+Z başarısız!");
        assert_eq!(state.wb.active_sheet().get_cell(2, 0, &state.wb.string_pool), CellValue::Empty);
        assert_eq!(state.wb.active_sheet().get_cell(4, 0, &state.wb.string_pool), CellValue::Empty);
        assert!(state.wb.redo(), "Fill Handle Ctrl+Y başarısız!");
        assert_eq!(state.wb.active_sheet().get_cell(4, 0, &state.wb.string_pool), CellValue::Int(50));

        // 2. Ctrl basılı tutarak çoklu formül referansı seçme (=TOPLA(A1:A2;C1:C2;E1))!
        state.wb.set_cell_with_undo(0, 0, 2, CellValue::Int(100)); // C1
        state.wb.set_cell_with_undo(0, 1, 2, CellValue::Int(200)); // C2
        state.wb.set_cell_with_undo(0, 0, 4, CellValue::Int(5));   // E1
        state.selection.set_single(5, 1); // B6
        run_frame(&ctx, &mut state, vec![]);
        let cells_rect = state.last_cells_rect.unwrap();

        let fb_id = egui::Id::new("excel_formula_bar_input");
        state.formula_bar_focused = true;
        state.edit_buffer = "=TOPLA(".to_string();
        ctx.memory_mut(|m| m.request_focus(fb_id));
        run_frame(&ctx, &mut state, vec![]);

        let cell_pos = |r: usize, c: usize| {
            Pos2::new(
                cells_rect.min.x + c as f32 * 100.0 + 40.0,
                cells_rect.min.y + r as f32 * 22.0 + 11.0,
            )
        };
        // İlk aralık: A1..A2 (normal tık + sürükle)
        let a1 = cell_pos(0, 0);
        let a2 = cell_pos(1, 0);
        run_frame(&ctx, &mut state, vec![Event::PointerMoved(a1)]);
        run_frame(&ctx, &mut state, vec![Event::PointerButton { pos: a1, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
        run_frame(&ctx, &mut state, vec![Event::PointerMoved(a2)]);
        run_frame(&ctx, &mut state, vec![Event::PointerButton { pos: a2, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
        assert_eq!(state.edit_buffer, "=TOPLA(A1:A2");

        // İkinci aralık: Ctrl + Tık C1 + Sürükle C2 → otomatik `;C1:C2` eklemeli!
        let c1 = cell_pos(0, 2);
        let c2 = cell_pos(1, 2);
        let run_ctrl = |ctx: &egui::Context, state: &mut AppState, events: Vec<Event>| {
            let _ = run_frame_with_input(
                ctx,
                state,
                RawInput {
                    events,
                    modifiers: Modifiers::CTRL,
                    ..Default::default()
                },
            );
        };
        run_ctrl(&ctx, &mut state, vec![Event::PointerMoved(c1)]);
        run_ctrl(&ctx, &mut state, vec![Event::PointerButton { pos: c1, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::CTRL }]);
        run_ctrl(&ctx, &mut state, vec![Event::PointerMoved(c2)]);
        run_ctrl(&ctx, &mut state, vec![Event::PointerButton { pos: c2, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::CTRL }]);
        assert_eq!(state.edit_buffer, "=TOPLA(A1:A2;C1:C2");

        // Üçüncü hücre: Ctrl + Tık E1 → otomatik `;E1` eklemeli!
        let e1 = cell_pos(0, 4);
        run_ctrl(&ctx, &mut state, vec![Event::PointerMoved(e1)]);
        run_ctrl(&ctx, &mut state, vec![Event::PointerButton { pos: e1, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::CTRL }]);
        run_ctrl(&ctx, &mut state, vec![Event::PointerButton { pos: e1, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::CTRL }]);
        assert_eq!(state.edit_buffer, "=TOPLA(A1:A2;C1:C2;E1");

        // Enter → otomatik parantez kapatıp 10+20+100+200+5 = 335 hesaplamalı!
        run_frame(&ctx, &mut state, vec![Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
        assert!(
            matches!(
                state.wb.active_sheet().get_cell(5, 1, &state.wb.string_pool),
                CellValue::Int(335) | CellValue::Float(335.0)
            ),
            "Ctrl çoklu seçim toplamı 335 olmalıydı!"
        );

        // 3. Videodaki birebir sürükle-seçim senaryosu (A1'den D16'ya sürüklerken imleç 1 kare bile sapıtmamalı!)
        state.selection.set_single(0, 0);
        run_frame(&ctx, &mut state, vec![]);
        let start = cell_pos(0, 0);
        run_frame(&ctx, &mut state, vec![Event::PointerMoved(start)]);
        run_frame(&ctx, &mut state, vec![Event::PointerButton { pos: start, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
        for step in 1..=15 {
            let p = Pos2::new(
                cells_rect.min.x + (step as f32 * 22.0),
                cells_rect.min.y + (step as f32 * 22.0), // tam satır kenar çizgisi üstü!
            );
            let o = run_frame_with_input(
                &ctx,
                &mut state,
                RawInput {
                    events: vec![Event::PointerMoved(p)],
                    ..Default::default()
                },
            );
            assert_eq!(
                o.platform_output.cursor_icon,
                egui::CursorIcon::Crosshair,
                "Sürükleyerek seçim yaparken imleç adım {}'de sapıttı: {:?}",
                step,
                o.platform_output.cursor_icon
            );
        }
        run_frame(&ctx, &mut state, vec![Event::PointerButton { pos: cell_pos(15, 3), button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
    }

    /// Fare imleci kararlılık regresyon test paketi:
    /// Videodaki gibi imlecin titremesini, I-Beam sızmasını veya sürükleme sırasında yanlış simgeye
    /// dönmesini tüm etkileşim senaryolarında (seçim sürükleme, başlık sürükleme, boyutlandırma,
    /// doldurma tutamacı, kenardan taşıma, formül ipucu altı ve öneri penceresi) garanti altına alır.
    #[test]
    fn test_ui_v8_1_1_comprehensive_mouse_cursor_stability() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        run_frame(&ctx, &mut state, vec![]);
        let cells_rect = state.last_cells_rect.expect("cells_rect kaydedilmiş olmalı");
        let col_w = anvilgrid_core::DEFAULT_COL_WIDTH;
        let row_h = anvilgrid_core::DEFAULT_ROW_HEIGHT;
        let cell_center = |r: usize, c: usize| {
            Pos2::new(
                cells_rect.min.x + c as f32 * col_w + col_w * 0.5,
                cells_rect.min.y + r as f32 * row_h + row_h * 0.5,
            )
        };
        let hover_cursor = |ctx: &egui::Context, state: &mut AppState, pos: Pos2| {
            run_frame_with_input(
                ctx,
                state,
                RawInput {
                    events: vec![Event::PointerMoved(pos)],
                    ..Default::default()
                },
            )
            .platform_output
            .cursor_icon
        };

        // Senaryo 1: Formül Çubuğu (I-Beam) → Boş Hücreye (F9, C4) geçişte I-Beam ASLA sızmamalı!
        let fb_pos = Pos2::new(cells_rect.min.x + 180.0, cells_rect.min.y - 38.0);
        let _ = hover_cursor(&ctx, &mut state, fb_pos);
        for &(r, c) in &[(8, 5), (3, 2), (0, 0), (10, 4)] {
            let ic = hover_cursor(&ctx, &mut state, cell_center(r, c));
            assert_eq!(
                ic,
                egui::CursorIcon::Crosshair,
                "Formül çubuğundan ({},{}) hücresine geçince imleç Excel artı (Crosshair) olmalıydı, {:?} geldi",
                r,
                c,
                ic
            );
        }

        // Senaryo 2: Satır Başlığı sürükle-seçim (Satır 1..8) → satır ayırıcılarından geçerken ResizeVertical'a titrememeli!
        let row_hdr_x = cells_rect.min.x - 20.0;
        let r0_mid = Pos2::new(row_hdr_x, cells_rect.min.y + row_h * 0.5);
        let _ = hover_cursor(&ctx, &mut state, r0_mid);
        run_frame(&ctx, &mut state, vec![Event::PointerButton { pos: r0_mid, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
        for step in 1..=7 {
            // Tam satır alt çizgisi üstü (sy + rh)!
            let p = Pos2::new(row_hdr_x, cells_rect.min.y + step as f32 * row_h);
            let ic = hover_cursor(&ctx, &mut state, p);
            assert_eq!(
                ic,
                egui::CursorIcon::Default,
                "Satır başlığı sürükle-seçimde adım {} imleç sapıttı: {:?}",
                step,
                ic
            );
        }
        run_frame(&ctx, &mut state, vec![Event::PointerButton { pos: Pos2::new(row_hdr_x, cells_rect.min.y + 7.0 * row_h), button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);

        // Senaryo 3: Sütun Başlığı sürükle-seçim (A..E) → sütun ayırıcılarından geçerken ResizeHorizontal'a titrememeli!
        let col_hdr_y = cells_rect.min.y - 11.0;
        let c0_mid = Pos2::new(cells_rect.min.x + col_w * 0.5, col_hdr_y);
        let _ = hover_cursor(&ctx, &mut state, c0_mid);
        run_frame(&ctx, &mut state, vec![Event::PointerButton { pos: c0_mid, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
        for step in 1..=4 {
            // Tam sütun sağ kenarı üstü (sx + cw)!
            let p = Pos2::new(cells_rect.min.x + step as f32 * col_w, col_hdr_y);
            let ic = hover_cursor(&ctx, &mut state, p);
            assert_eq!(
                ic,
                egui::CursorIcon::Default,
                "Sütun başlığı sürükle-seçimde adım {} imleç sapıttı: {:?}",
                step,
                ic
            );
        }
        run_frame(&ctx, &mut state, vec![Event::PointerButton { pos: Pos2::new(cells_rect.min.x + 4.5 * col_w, col_hdr_y), button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);

        // Senaryo 4: Sütun & Satır Boyutlandırma sürüklemesi → tüm sürükleme boyunca sabit ResizeHorizontal / ResizeVertical!
        state.selection.set_single(0, 0);
        state.is_full_col_selection = false;
        state.is_full_row_selection = false;
        run_frame(&ctx, &mut state, vec![]);
        let col_edge = Pos2::new(cells_rect.min.x + col_w, col_hdr_y);
        assert_eq!(hover_cursor(&ctx, &mut state, col_edge), egui::CursorIcon::ResizeHorizontal);
        run_frame(&ctx, &mut state, vec![Event::PointerButton { pos: col_edge, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
        for dx in [10.0, 25.0, 40.0] {
            let ic = hover_cursor(&ctx, &mut state, Pos2::new(col_edge.x + dx, cells_rect.min.y + 40.0));
            assert_eq!(ic, egui::CursorIcon::ResizeHorizontal, "Sütun boyutlandırma sürüklemesinde imleç değişti!");
        }
        run_frame(&ctx, &mut state, vec![Event::PointerButton { pos: Pos2::new(col_edge.x + 40.0, col_hdr_y), button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
        state.wb.undo(); // genişliği varsayılana geri al
        run_frame(&ctx, &mut state, vec![]);

        let row_edge = Pos2::new(row_hdr_x, cells_rect.min.y + row_h);
        assert_eq!(hover_cursor(&ctx, &mut state, row_edge), egui::CursorIcon::ResizeVertical);
        run_frame(&ctx, &mut state, vec![Event::PointerButton { pos: row_edge, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
        for dy in [8.0, 18.0, 30.0] {
            let ic = hover_cursor(&ctx, &mut state, Pos2::new(cells_rect.min.x + 60.0, row_edge.y + dy));
            assert_eq!(ic, egui::CursorIcon::ResizeVertical, "Satır boyutlandırma sürüklemesinde imleç değişti!");
        }
        run_frame(&ctx, &mut state, vec![Event::PointerButton { pos: Pos2::new(row_hdr_x, row_edge.y + 30.0), button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
        state.wb.undo(); // yüksekliği varsayılana geri al
        run_frame(&ctx, &mut state, vec![]);

        // Senaryo 5: Doldurma Tutamacı (Crosshair) vs Seçim Dış Kenarı (Move) vs Hücre İçi (Default)
        state.selection.set_single(2, 2); // C3
        run_frame(&ctx, &mut state, vec![]);
        let c3_x0 = cells_rect.min.x + 2.0 * col_w;
        let c3_x1 = cells_rect.min.x + 3.0 * col_w;
        let c3_y0 = cells_rect.min.y + 2.0 * row_h;
        let c3_y1 = cells_rect.min.y + 3.0 * row_h;
        // Hücre içi → Excel artı (+) (Crosshair)
        assert_eq!(hover_cursor(&ctx, &mut state, Pos2::new(c3_x0 + col_w * 0.5, c3_y0 + row_h * 0.5)), egui::CursorIcon::Crosshair);
        // Hücre dış kenarı (1.8px şerit) → Move (ve sürüklerken sabit Move)
        let edge_pt = Pos2::new(c3_x0 + col_w * 0.5, c3_y1);
        assert_eq!(hover_cursor(&ctx, &mut state, edge_pt), egui::CursorIcon::Move);
        // Kenardan 5px içeride → kesinlikle Crosshair (yanlışlıkla taşıma başlatmamalı!)
        assert_eq!(hover_cursor(&ctx, &mut state, Pos2::new(c3_x0 + col_w * 0.5, c3_y1 - 5.0)), egui::CursorIcon::Crosshair);
        // Yeşil Doldurma Tutamacı köşesi → Crosshair (sürüklerken tüm karelerde sabit Crosshair)
        let handle_pt = Pos2::new(c3_x1, c3_y1);
        assert_eq!(hover_cursor(&ctx, &mut state, handle_pt), egui::CursorIcon::Crosshair);
        run_frame(&ctx, &mut state, vec![Event::PointerButton { pos: handle_pt, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
        for step in 1..=4 {
            let ic = hover_cursor(&ctx, &mut state, Pos2::new(c3_x1, c3_y1 + step as f32 * row_h));
            assert_eq!(ic, egui::CursorIcon::Crosshair, "Fill Handle sürüklerken imleç sapıttı!");
        }
        run_frame(&ctx, &mut state, vec![Event::PointerButton { pos: Pos2::new(c3_x1, c3_y1 + 4.0 * row_h), button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);

        // Senaryo 6: Formül Point Mode — parametre ipucu altındaki C1 hücresinde sabit Crosshair
        // ve canlı öneri popup'ı üzerinde sabit PointingHand!
        state.selection.set_single(5, 1);
        let fb_id = egui::Id::new("excel_formula_bar_input");
        state.formula_bar_focused = true;
        state.edit_buffer = "=TOPLA(".to_string();
        ctx.memory_mut(|m| m.request_focus(fb_id));
        run_frame(&ctx, &mut state, vec![]);
        assert_eq!(
            hover_cursor(&ctx, &mut state, cell_center(0, 2)),
            egui::CursorIcon::Crosshair,
            "Parametre ipucu altındaki C1 hücresinde formül seçim imleci Crosshair olmalıydı!"
        );

        // Öneri penceresi açıkken (`=TOPL`) öneri kutusu üzerinde PointingHand olmalı!
        state.edit_buffer = "=TOPL".to_string();
        ctx.memory_mut(|m| m.request_focus(fb_id));
        run_frame(&ctx, &mut state, vec![]);
        let popup_rect = state.formula_popup_rect.expect("Formül öneri kutusu görünür olmalı");
        let ac_first_row = Pos2::new(popup_rect.min.x + 40.0, popup_rect.min.y + 18.0);
        let ic1 = hover_cursor(&ctx, &mut state, ac_first_row);
        let ic2 = hover_cursor(&ctx, &mut state, ac_first_row);
        assert_eq!(
            ic2,
            egui::CursorIcon::PointingHand,
            "Formül öneri satırı üzerinde imleç PointingHand olmalıydı! (ic1={:?}, ic2={:?}, popup={:?})",
            ic1,
            ic2,
            popup_rect
        );
    }

    /// 1.000.000 satırlık tabloda uçtan uca UI stres testi:
    /// Donmuş bölmeler, özel yüksek satırlar, aktif AutoFilter, 999.999. satıra kadar kaydırma,
    /// 1M satırda Filtre açılır penceresi, sürükle-seçimde sıfır imleç titremesi, Ctrl+Çoklu formül
    /// seçimi, Fill Handle + Ctrl+Z ve 100 ardışık karede p50/p95/max kare süresi ölçümü.
    #[test]
    fn test_app_icon_embedded_and_valid_rgba() {
        let icon = load_app_icon().expect("Gömülü AnvilGrid simgesi yüklenebilmeli");
        assert_eq!(icon.width, 256);
        assert_eq!(icon.height, 256);
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }

    /// Tüm açılır menüler ve sağ tık menüsü + Mini Biçimlendirme Çubuğu için
    /// üst üste binmeme (zero-overlap) ve ekran sınırı (zero-clip) regresyon testi.
    #[test]
    fn test_ui_v8_2_3_zero_menu_overlap_and_screen_bounds() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // Standart (1360×820) ve minimum pencere boyutlarında (920×560) tüm köşeleri test et!
        for screen_size in [Vec2::new(1360.0, 820.0), Vec2::new(920.0, 560.0)] {
            let screen = Rect::from_min_size(Pos2::ZERO, screen_size);
            let test_positions = [
                Pos2::new(10.0, 10.0),
                Pos2::new(screen_size.x - 15.0, 18.0),
                Pos2::new(screen_size.x * 0.5, screen_size.y * 0.5),
                Pos2::new(16.0, screen_size.y - 16.0),
                Pos2::new(screen_size.x - 16.0, screen_size.y - 16.0),
            ];
            for target in [
                context_menu::ContextMenuTarget::Cell { phys_row: 0, col: 0 },
                context_menu::ContextMenuTarget::RowHeader { phys_row: 0 },
                context_menu::ContextMenuTarget::ColHeader { col: 0 },
            ] {
                for &pos in &test_positions {
                    state.context_menu = Some(context_menu::ContextMenuState {
                        target,
                        pos,
                        search_query: String::new(),
                        just_opened: true,
                        pick_from_list_open: true,
                        col_unique_preview: vec!["A".into(), "B".into(), "C".into()],
                        last_mini_rect: None,
                        last_menu_rect: None,
                    });
                    // 2 kare çalıştır ki egui Area constrain_to tam yerleşsin
                    for _ in 0..2 {
                        let input = RawInput {
                            screen_rect: Some(screen),
                            ..Default::default()
                        };
                        let _ = ctx.run(input, |ctx| {
                            if state.theme_dirty {
                                theme::apply_excel_theme(ctx, state.theme_mode);
                                state.theme_dirty = false;
                            }
                            ribbon::draw_top_chrome(ctx, &mut state);
                            status_bar::draw_bottom_bars(ctx, &mut state);
                            egui::CentralPanel::default()
                                .frame(egui::Frame::NONE)
                                .show(ctx, |ui| draw_central_grid_or_split(ui, &mut state));
                            context_menu::draw_context_menu(ctx, &mut state);
                        });
                    }
                    let cm = state.context_menu.as_ref().expect("Sağ tık menüsü açık olmalı");
                    let menu_r = cm.last_menu_rect.expect("Context menu rect kaydedilmeli");
                    if matches!(target, context_menu::ContextMenuTarget::Cell { .. }) {
                        let mini_r = cm.last_mini_rect.expect("Hücre bağlamında Mini toolbar rect kaydedilmeli");
                        assert!(
                            !mini_r.intersects(menu_r),
                            "Mini Toolbar ile Ana Menü üst üste bindi! screen={:?} pos={:?} target={:?} mini={:?} menu={:?}",
                            screen_size,
                            pos,
                            target,
                            mini_r,
                            menu_r
                        );
                        assert!(
                            mini_r.max.y + 4.0 <= menu_r.min.y,
                            "Mini Toolbar ile Ana Menü arasında en az 4px boşluk olmalı: mini_max_y={} menu_min_y={}",
                            mini_r.max.y,
                            menu_r.min.y
                        );
                        assert!(
                            mini_r.min.x >= 0.0
                                && mini_r.min.y >= 0.0
                                && mini_r.max.x <= screen.max.x + 1.0,
                            "Mini Toolbar ekran dışına taştı! screen={:?} pos={:?} mini={:?}",
                            screen_size,
                            pos,
                            mini_r
                        );
                    } else {
                        assert!(
                            cm.last_mini_rect.is_none(),
                            "Satır/Sütun başlığı sağ tıkında hücre Mini Toolbar gizlenmeli!"
                        );
                    }
                    assert!(
                        menu_r.min.x >= 0.0
                            && menu_r.min.y >= 0.0
                            && menu_r.max.x <= screen.max.x + 1.0
                            && menu_r.max.y <= screen.max.y + 1.0,
                        "Sağ tık menüsü ekran dışına taştı! screen={:?} pos={:?} menu={:?}",
                        screen_size,
                        pos,
                        menu_r
                    );
                }
            }
        }

        // Tek aktif açılır menü kuralı: Filtre açılınca sağ tık menüsü otomatik kapanmalı!
        assert!(state.context_menu.is_some());
        filter_popup::open_filter_popup(&mut state, 0, Pos2::new(200.0, 200.0));
        assert!(state.context_menu.is_none(), "Filtre açılınca sağ tık menüsü kapanmalıydı!");
        assert!(state.filter_popup.is_some());
        state.filter_popup = None;

        // Duyarlı (Responsive) Dar Pencere Sıfır-Çakışma Testi (920px → 1360px):
        // Üst sekme çubuğu (`Gözden Geçir`, `Görünüm` vs sağ taraftaki `Kitap1 | AnvilGrid`, RAM, Güncelle)
        // ve Alt durum çubuğu (sol durum mesajı vs sağdaki istatistik/RAM/yakınlaştırma) ASLA üst üste binmemeli!
        state.wb.set_cell_with_undo(0, 0, 0, CellValue::Int(100));
        state.wb.set_cell_with_undo(0, 1, 0, CellValue::Int(250));
        state.selection.anchor = crate::state::CellCoord { row: 0, col: 0 };
        state.selection.focus = crate::state::CellCoord { row: 1, col: 0 };
        state.stats_dirty = true;
        state.wb.file_path = Some(PathBuf::from("C:\\Veri\\Uzun_Tedarik_Zinciri_Raporu_2026.xlsx"));
        for &w in &[920.0_f32, 1000.0, 1080.0, 1200.0, 1360.0] {
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(w, 640.0));
            let input = RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                ribbon::draw_top_chrome(ctx, &mut state);
                status_bar::draw_bottom_bars(ctx, &mut state);
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| draw_central_grid_or_split(ui, &mut state));
            });
            let (top_l, top_r) = state.last_top_bar_bounds;
            assert!(
                top_l <= top_r,
                "Üst çubuk genişlik={}px iken üst üste bindi! sol_bitis={} > sag_baslangic={}",
                w,
                top_l,
                top_r
            );
            let (st_l, st_r) = state.last_status_bar_bounds;
            assert!(
                st_l <= st_r,
                "Alt durum çubuğu genişlik={}px iken üst üste bindi! sol_bitis={} > sag_baslangic={}",
                w,
                st_l,
                st_r
            );
        }
    }

    /// MS Excel tarzı Ayarlar / Seçenekler penceresi, 5 tema paleti, Enter yönü,
    /// El İle hesaplama modu (`F9`), durum çubuğu gizleme ve JSON kalıcılık testi.
    #[test]
    fn test_ui_v8_3_0_settings_themes_enter_dir_calc_mode_and_persistence() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // 1. Tüm 5 tema + 5 ayar sekmesi sıfır çökme ile çizilmeli ve tema geçişi canlı uygulanmalı!
        state.settings_open = true;
        for &mode in theme::ThemeMode::ALL {
            state.settings.theme = mode;
            state.theme_mode = mode;
            state.theme_dirty = true;
            for cat in [
                settings::SettingsCategory::General,
                settings::SettingsCategory::Formulas,
                settings::SettingsCategory::Save,
                settings::SettingsCategory::Advanced,
                settings::SettingsCategory::About,
            ] {
                state.settings_category = cat;
                run_frame(&ctx, &mut state, vec![]);
            }
        }
        state.settings_open = false;

        // 2. Enter yönü (MS Excel Gelişmiş): Sağa / Aşağı / Hareket Etme doğrulaması
        state.selection.set_single(2, 2); // C3
        state.settings.enter_move_dir = persistence::EnterMoveDirection::Right;
        state.advance_selection_after_enter(100, 26);
        assert_eq!((state.selection.anchor.row, state.selection.anchor.col), (2, 3)); // D3
        state.settings.enter_move_dir = persistence::EnterMoveDirection::None;
        state.advance_selection_after_enter(100, 26);
        assert_eq!((state.selection.anchor.row, state.selection.anchor.col), (2, 3)); // hala D3
        state.settings.enter_move_dir = persistence::EnterMoveDirection::Down;
        state.advance_selection_after_enter(100, 26);
        assert_eq!((state.selection.anchor.row, state.selection.anchor.col), (3, 3)); // D4

        // 3. El İle (Manual) hesaplama modu + F9 doğrulaması
        state.wb.set_cell_with_undo(0, 0, 0, CellValue::Int(10));
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 0, 1, "=A1*2");
        assert_eq!(state.wb.active_sheet().get_cell(0, 1, &state.wb.string_pool), CellValue::Int(20));
        state.settings.calc_mode = persistence::CalcMode::Manual;
        state.selection.set_single(0, 0);
        state.editing = true;
        state.edit_buffer = "50".to_string();
        state.commit_edit();
        // Manual modda B1 henüz 20 kalmalı!
        assert_eq!(state.wb.active_sheet().get_cell(0, 1, &state.wb.string_pool), CellValue::Int(20));
        // F9 ile anında 100 olarak hesaplanmalı!
        run_frame(
            &ctx,
            &mut state,
            vec![Event::Key {
                key: egui::Key::F9,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(state.wb.active_sheet().get_cell(0, 1, &state.wb.string_pool), CellValue::Int(100));

        // 4. Yeni kitapta varsayılan sayfa sayısı (3 sayfa) + JSON serileştirme gidiş-dönüş
        state.settings.default_sheet_count = 3;
        state.reset_to_new_workbook();
        assert_eq!(state.wb.sheets.len(), 3);
        let json = serde_json::to_string(&state.settings).unwrap();
        let back: persistence::AppSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, state.settings);

        // 5. Durum çubuğu gizleme + Ctrl+, ile Ayarlar açma
        state.settings.show_status_bar = false;
        run_frame(&ctx, &mut state, vec![]);
        let _ = run_frame_with_input(
            &ctx,
            &mut state,
            RawInput {
                events: vec![Event::Key {
                    key: egui::Key::Comma,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::CTRL,
                }],
                modifiers: Modifiers::CTRL,
                ..Default::default()
            },
        );
        assert!(state.settings_open, "Ctrl+, Ayarlar penceresini açmalıydı!");
    }

    #[test]
    #[ignore]
    fn test_stress_1m_rows_ui_end_to_end() {
        use std::time::Instant;
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // 1.000.000 satır × 8 sütunluk gerçek veri yükle
        let n = 1_000_000usize;
        {
            let wb = &mut state.wb;
            wb.sheets[0] = anvilgrid_core::Sheet::new("UIStres1M");
            wb.sheets[0].ensure_dimensions(n + 1, 8);
            for (c, h) in ["ID", "Şehir", "Durum", "Adet", "Fiyat", "Toplam", "Kategori", "Not"].iter().enumerate() {
                wb.sheets[0].set_cell_raw(0, c, CellValue::Text((*h).into()), &mut wb.string_pool);
            }
            let c1 = wb.string_pool.intern("İstanbul");
            let c2 = wb.string_pool.intern("Ankara");
            let c3 = wb.string_pool.intern("İzmir");
            let s1 = wb.string_pool.intern("AKTİF");
            let s2 = wb.string_pool.intern("İPTAL");
            let k1 = wb.string_pool.intern("Elektronik");
            let n1 = wb.string_pool.intern("Hızlı");
            for r in 1..=n {
                wb.sheets[0].set_cell_raw(r, 0, CellValue::Int(r as i64), &mut wb.string_pool);
                wb.sheets[0].set_text_id_raw(r, 1, match r % 3 { 0 => c1, 1 => c2, _ => c3 });
                wb.sheets[0].set_text_id_raw(r, 2, if r % 2 == 0 { s1 } else { s2 });
                wb.sheets[0].set_cell_raw(r, 3, CellValue::Int((r % 20 + 1) as i64), &mut wb.string_pool);
                wb.sheets[0].set_cell_raw(r, 4, CellValue::Float(15.0), &mut wb.string_pool);
                wb.sheets[0].set_cell_raw(r, 5, CellValue::Float((r % 20 + 1) as f64 * 15.0), &mut wb.string_pool);
                wb.sheets[0].set_text_id_raw(r, 6, k1);
                wb.sheets[0].set_text_id_raw(r, 7, n1);
            }
            // Donmuş bölmeler + özel yüksek satırlar
            wb.sheets[0].freeze_rows = 1;
            wb.sheets[0].freeze_cols = 1;
            for r in (5..200).step_by(5) {
                wb.sheets[0].set_row_height(r, 64.0);
            }
        }

        // İlk ısınma kareleri
        run_frame(&ctx, &mut state, vec![]);
        let cells_rect = state.last_cells_rect.expect("cells_rect hazır olmalı");

        // 100 ardışık kaydırma + imleç etkileşim karesi (0 → 500.000 → 999.999)
        let mut frame_ms: Vec<f64> = Vec::with_capacity(100);
        for i in 0..100usize {
            state.scroll_y = (i as f64 / 99.0) * (n as f64 * 22.0 - 600.0);
            let ptr = Pos2::new(
                cells_rect.min.x + 150.0 + (i % 5) as f32 * 40.0,
                cells_rect.min.y + 80.0 + (i % 6) as f32 * 22.0,
            );
            let t0 = Instant::now();
            let out = run_frame_with_input(
                &ctx,
                &mut state,
                RawInput {
                    events: vec![Event::PointerMoved(ptr)],
                    ..Default::default()
                },
            );
            frame_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(out.platform_output.cursor_icon, egui::CursorIcon::Crosshair);
        }

        // 1M satırda AutoFilter aç + 500K satırı gizle + kaydırma + sürükle-seçim imleç testi
        let mut allowed = anvilgrid_core::AHashSet::new();
        allowed.insert("AKTİF".to_string());
        state.wb.set_column_filter(
            0,
            2,
            Some(anvilgrid_core::ColumnFilterRule {
                allowed_values: Some(allowed),
                include_blanks: false,
                condition: None,
            }),
        );
        state.scroll_y = 0.0;
        run_frame(&ctx, &mut state, vec![]);
        let start = Pos2::new(cells_rect.min.x + 48.0, cells_rect.min.y + 33.0);
        run_frame(&ctx, &mut state, vec![Event::PointerMoved(start)]);
        run_frame(&ctx, &mut state, vec![Event::PointerButton { pos: start, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
        for step in 1..=10 {
            let p = Pos2::new(start.x + step as f32 * 20.0, start.y + step as f32 * 22.0);
            let out = run_frame_with_input(&ctx, &mut state, RawInput { events: vec![Event::PointerMoved(p)], ..Default::default() });
            assert_eq!(out.platform_output.cursor_icon, egui::CursorIcon::Crosshair, "1M satırda sürükleme imleci sapıttı!");
        }
        run_frame(&ctx, &mut state, vec![Event::PointerButton { pos: Pos2::new(start.x + 200.0, start.y + 220.0), button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);

        // 1M satırda Filtre açılır penceresini açıp çiz!
        let t_fp = Instant::now();
        filter_popup::open_filter_popup(&mut state, 1, Pos2::new(cells_rect.min.x + 120.0, cells_rect.min.y + 24.0));
        run_frame(&ctx, &mut state, vec![]);
        let fp_ms = t_fp.elapsed().as_millis();
        assert!(state.filter_popup.is_some());
        state.filter_popup = None;

        frame_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let p50 = frame_ms[50];
        let p95 = frame_ms[95];
        let max_ms = *frame_ms.last().unwrap();
        let rss = memory_stats::memory_stats()
            .map(|m| m.physical_mem as f64 / (1024.0 * 1024.0))
            .unwrap_or(0.0);
        println!(
            "[UI STRESS 1M ROWS] 100 frames (0→999,999): p50={:.2}ms | p95={:.2}ms | max={:.2}ms | FilterPopup(1M): {}ms | RSS={:.1}MB",
            p50, p95, max_ms, fp_ms, rss
        );
        assert!(p50 < 16.6, "1M satırda medyan kare süresi 60 FPS (16.6 ms) altında olmalı: {:.2}ms", p50);
    }

    #[test]
    fn test_v84_ctrl_p_excel_print_dialog_and_export() {
        let ctx = egui::Context::default();
        let mut state = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));
        theme::apply_excel_theme(&ctx, state.theme_mode);

        state.wb.set_cell_with_undo(0, 0, 0, CellValue::Text("Ürün".into()));
        state.wb.set_cell_with_undo(0, 0, 1, CellValue::Text("Tutar".into()));
        state.wb.set_cell_with_undo(0, 1, 0, CellValue::Text("AnvilGrid".into()));
        state.wb.set_cell_with_undo(0, 1, 1, CellValue::Int(1250));

        // 1. Ctrl+P ile MS Excel Yazdır penceresi açılmalı
        let _ = run_frame_with_input(
            &ctx,
            &mut state,
            RawInput {
                modifiers: Modifiers::CTRL,
                events: vec![Event::Key {
                    key: egui::Key::P,
                    physical_key: Some(egui::Key::P),
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::CTRL,
                }],
                ..Default::default()
            },
        );
        assert!(state.print_dialog.open, "Ctrl+P Excel Yazdır penceresini açmalıydı!");

        // 2. Yatay + Başlıklar + Siyah-Beyaz + Üstbilgi ile önizleme & baskı çıktısı üret!
        state.wb.sheets[0].page_setup.landscape = true;
        state.print_dialog.print_headers = true;
        state.print_dialog.black_and_white = true;
        state.print_dialog.header_text = "Q4 Finansal Özet".to_string();
        run_frame(&ctx, &mut state, vec![]);

        let out_path = state.execute_print_now().expect("Yazdırma HTML'i üretilmeliydi");
        let html = std::fs::read_to_string(&out_path).unwrap();
        assert!(html.contains("@page { size: A4 landscape;"));
        assert!(html.contains("<th class=\"xl-hdr\">A</th>"));
        assert!(html.contains("color:#111111;"), "Siyah-beyaz mod vektör gri tonlama üretmeliydi");
        assert!(html.contains("Q4 Finansal Özet"));
        assert!(html.contains("window.print()"));
    }

    #[test]
    fn test_v841_print_preview_centered_and_multipage_selection() {
        let ctx = egui::Context::default();
        let mut state = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));
        theme::apply_excel_theme(&ctx, state.theme_mode);

        // 1. Boş çalışma sayfası asla 4 sayfa göstermemeli — tam 1 temiz sayfa!
        let blank_opts = state.build_excel_print_options(false);
        let blank_pages = anvilgrid_io::html_export::build_excel_print_pages(&state.wb, 0, &blank_opts);
        assert_eq!(blank_pages.len(), 1, "Boş sayfa 1 baskı sayfası olmalıydı!");

        // 2. Dikey ve Yatay modda baskı önizleme kağıdı sahne içine %100 sığmalı ve tam ortalanmalı!
        state.open_print_dialog();
        for landscape in [false, true] {
            state.wb.sheets[0].page_setup.landscape = landscape;
            run_frame(&ctx, &mut state, vec![]);
            run_frame(&ctx, &mut state, vec![]);
            let stage = state
                .print_dialog
                .last_stage_rect
                .expect("Önizleme sahne dikdörtgeni kaydedilmeliydi");
            let paper = state
                .print_dialog
                .last_paper_rect
                .expect("Önizleme kağıt dikdörtgeni kaydedilmeliydi");
            assert!(
                stage.contains_rect(paper),
                "Kağıt (landscape={}) sahneden taşmamalı! stage={:?}, paper={:?}",
                landscape,
                stage,
                paper
            );
            assert!(
                (paper.center().x - stage.center().x).abs() <= 1.5,
                "Kağıt yatayda tam ortalanmalı! stage_cx={}, paper_cx={}",
                stage.center().x,
                paper.center().x
            );
            assert!(
                (paper.center().y - stage.center().y).abs() <= 1.5,
                "Kağıt dikeyde tam ortalanmalı! stage_cy={}, paper_cy={}",
                stage.center().y,
                paper.center().y
            );
            assert!(paper.width() >= 250.0, "Kağıt genişliği makul olmalı: {}", paper.width());
        }

        // 3. Çoklu sayfa aralığı ayrıştırıcı + gerçek baskı filtrelemesi ("1, 3" -> Sayfa 2 hariç!)
        assert_eq!(
            anvilgrid_io::html_export::parse_page_range_spec("1, 3, 5-6", 8).unwrap(),
            vec![1, 3, 5, 6]
        );
        assert_eq!(
            anvilgrid_io::html_export::format_page_selection(&[1, 2, 3, 5, 7, 8]),
            "1-3, 5, 7-8"
        );
        assert!(anvilgrid_io::html_export::parse_page_range_spec("9", 3).is_err());

        state.wb.sheets[0].page_setup.landscape = false;
        state.wb.set_cell_with_undo(0, 0, 0, CellValue::Text("BASLIK_KOLON".into()));
        for r in 1..=68 {
            state.wb.set_cell_with_undo(0, r, 0, CellValue::Text(format!("SATIR_{:02}", r)));
        }
        state.print_dialog.page_range_mode = 2;
        state.print_dialog.page_range_text = "1, 3".to_string();
        let out_path = state.execute_print_now().expect("Çoklu sayfa HTML'i üretilmeliydi");
        let html = std::fs::read_to_string(&out_path).unwrap();
        assert!(html.contains("data-page=\"1\""), "Sayfa 1 çıktıda olmalı");
        assert!(html.contains("data-page=\"3\""), "Sayfa 3 çıktıda olmalı");
        assert!(!html.contains("data-page=\"2\""), "Sayfa 2 çıktıda olmamalı!");
        assert!(html.contains("SATIR_01"), "Sayfa 1 satırı olmalı");
        assert!(html.contains("SATIR_65"), "Sayfa 3 satırı olmalı");
        assert!(!html.contains("SATIR_35"), "Sayfa 2 satırı (SATIR_35) dışlanmalıydı!");

        // 4. Çoklu Çalışma Sayfası (Sekme) seçimi: Sayfa1 + Sayfa3 seçili, Sayfa2 hariç!
        state.wb.add_sheet(Some("Sayfa2".into()));
        state.wb.set_cell_with_undo(1, 0, 0, CellValue::Text("GIZLI_SAYFA2_VERI".into()));
        state.wb.add_sheet(Some("Sayfa3".into()));
        state.wb.set_cell_with_undo(2, 0, 0, CellValue::Text("SECILI_SAYFA3_VERI".into()));
        state.print_dialog.scope_idx = 3;
        state.print_dialog.page_range_mode = 0;
        state.print_dialog.selected_sheet_flags = vec![true, false, true];
        let out2 = state.execute_print_now().expect("Çoklu çalışma sayfası HTML'i üretilmeliydi");
        let html2 = std::fs::read_to_string(&out2).unwrap();
        assert!(html2.contains("BASLIK_KOLON"), "Sayfa1 dahil olmalı");
        assert!(html2.contains("SECILI_SAYFA3_VERI"), "Sayfa3 dahil olmalı");
        assert!(!html2.contains("GIZLI_SAYFA2_VERI"), "Sayfa2 hariç tutulmalıydı!");
    }

    #[test]
    fn test_v842_fill_preview_scrolled_edgescroll_plus_cursor_and_print_settings() {
        let ctx = egui::Context::default();
        let mut state = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));
        theme::apply_excel_theme(&ctx, state.theme_mode);

        // 1. A1:A38 dolu, aşağı kaydırılmış (Satır 1 ekran dışında!) iken doldurma tutamacı önizlemesi görünür olmalı!
        for r in 0..38 {
            state.wb.set_cell_with_undo(0, r, 0, CellValue::Int((r + 1) as i64));
        }
        state.selection.anchor = crate::state::CellCoord { row: 0, col: 0 };
        state.selection.focus = crate::state::CellCoord { row: 37, col: 0 };
        state.scroll_y = 660.0; // Satır 1 tamamen yukarıda, Satır 38 görünür!
        run_frame(&ctx, &mut state, vec![]);
        let cells_rect = state.last_cells_rect.expect("cells_rect olmalı");

        // Fare sol tuşu basılıyken doldurma tutamacını aşağı sürükle (Satır 1 ekran dışında!)
        let drag_pt = Pos2::new(cells_rect.min.x + 50.0, cells_rect.min.y + 260.0);
        state.fill_handle_drag = Some((0, 37, 0, 0, 41, 0));
        run_frame(
            &ctx,
            &mut state,
            vec![
                Event::PointerMoved(drag_pt),
                Event::PointerButton {
                    pos: drag_pt,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        let fill_prev = state
            .last_fill_preview_rect
            .expect("Kaynak satır yukarıda ekran dışında kalsa bile doldurma önizlemesi çizilmeli!");
        assert!(
            fill_prev.height() >= 60.0 && fill_prev.width() >= 40.0,
            "Doldurma önizleme dikdörtgeni görünür olmalı: {:?}",
            fill_prev
        );

        // 2. Doldurma tutamacı sürüklerken sayfa alt kenarına yaklaşınca otomatik kaydırma çalışmalı!
        let scroll_before = state.scroll_y;
        let near_bottom = Pos2::new(cells_rect.min.x + 40.0, cells_rect.max.y - 10.0);
        for _ in 0..4 {
            run_frame(&ctx, &mut state, vec![Event::PointerMoved(near_bottom)]);
        }
        assert!(
            state.scroll_y > scroll_before,
            "Doldurma tutamacı alt kenara gelince otomatik kaymalı! before={}, after={}",
            scroll_before,
            state.scroll_y
        );
        run_frame(
            &ctx,
            &mut state,
            vec![Event::PointerButton {
                pos: near_bottom,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(state.fill_handle_drag.is_none());

        // 3. Normal hücre sürükle-seçimde sayfa alt kenarına yaklaşınca otomatik kaydırma + Excel artı (+) imleci!
        state.scroll_y = 0.0;
        run_frame(&ctx, &mut state, vec![]);
        let start_pt = Pos2::new(cells_rect.min.x + 50.0, cells_rect.min.y + 30.0);
        run_frame(
            &ctx,
            &mut state,
            vec![
                Event::PointerMoved(start_pt),
                Event::PointerButton {
                    pos: start_pt,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        let drag_edge = Pos2::new(cells_rect.min.x + 50.0, cells_rect.max.y - 8.0);
        let mut last_icon = egui::CursorIcon::Default;
        for _ in 0..4 {
            let o = run_frame_with_input(
                &ctx,
                &mut state,
                RawInput {
                    events: vec![Event::PointerMoved(drag_edge)],
                    ..Default::default()
                },
            );
            last_icon = o.platform_output.cursor_icon;
        }
        assert_eq!(last_icon, egui::CursorIcon::Crosshair, "Hücre seçim imleci Excel artı (+) olmalı!");
        assert!(state.scroll_y > 0.0, "Seçim sürüklerken alt kenarda otomatik kaydırma olmalı!");
        run_frame(
            &ctx,
            &mut state,
            vec![Event::PointerButton {
                pos: drag_edge,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );

        // 4. Yazdırma Ayarları uçtan uca doğrulama: Ölçeklendirme (100% / Sütunları Sığdır / Tek Sayfa) + Seçili Hücreler!
        let p_sheet = state.wb.add_sheet(Some("BaskiTest".into()));
        state.wb.active_sheet = p_sheet;
        for r in 0..40 {
            for c in 0..10 {
                state.wb.set_cell_with_undo(p_sheet, r, c, CellValue::Text(format!("R{}C{}", r + 1, c + 1)));
            }
        }
        state.wb.sheets[p_sheet].page_setup.landscape = false;
        state.print_dialog.scope_idx = 0;
        state.print_dialog.page_range_mode = 0;

        state.print_dialog.scaling_idx = 0; // %100 Gerçek Boyut (10 sütun -> 2 yatay sayfa x 2 dikey sayfa = 4 sayfa!)
        let o100 = state.build_excel_print_options(false);
        let p100 = anvilgrid_io::html_export::build_excel_print_pages(&state.wb, p_sheet, &o100);
        assert_eq!(p100.len(), 4, "%100 ölçekte 10 sütunlu 40 satır tam 4 sayfa olmalı");

        state.print_dialog.scaling_idx = 1; // Tüm Sütunları Tek Sayfaya Sığdır (2 sayfa)
        let ocols = state.build_excel_print_options(false);
        let pcols = anvilgrid_io::html_export::build_excel_print_pages(&state.wb, p_sheet, &ocols);
        assert_eq!(pcols.len(), 2, "Tüm sütunlar tek sayfaya sığdırılınca 40 satır 2 sayfa olmalı");
        assert_eq!(pcols[0].vis_cols.len(), 10, "Tüm 10 sütun tek sayfa genişliğine sığmalı");

        state.print_dialog.scaling_idx = 2; // Tüm Sayfayı Tek Kağıda Sığdır (1 sayfa)
        let oone = state.build_excel_print_options(false);
        let pone = anvilgrid_io::html_export::build_excel_print_pages(&state.wb, p_sheet, &oone);
        assert_eq!(pone.len(), 1, "Tek kağıda sığdır seçeneği 1 sayfa üretmeli!");

        // Seçili Hücreler kapsamı (B2:C4 -> yalnızca o hücreler!)
        state.selection.anchor = crate::state::CellCoord { row: 1, col: 1 };
        state.selection.focus = crate::state::CellCoord { row: 3, col: 2 };
        state.print_dialog.scope_idx = 2;
        let sel_html_path = state.execute_print_now().expect("Seçim HTML üretilmeli");
        let sel_html = std::fs::read_to_string(&sel_html_path).unwrap();
        assert!(sel_html.contains("R2C2") && sel_html.contains("R4C3"));
        assert!(!sel_html.contains("R1C1") && !sel_html.contains("R10C1"));

        // Açık ve Koyu temada Yazdır penceresi ortalanma + sıfır kırpılma kontrolü
        state.open_print_dialog();
        for tm in [theme::ThemeMode::Dark, theme::ThemeMode::Light] {
            state.theme_mode = tm;
            state.theme_dirty = true;
            run_frame(&ctx, &mut state, vec![]);
            run_frame(&ctx, &mut state, vec![]);
            let stage = state.print_dialog.last_stage_rect.expect("stage_rect");
            let paper = state.print_dialog.last_paper_rect.expect("paper_rect");
            assert!(stage.contains_rect(paper));
            assert!((paper.center().x - stage.center().x).abs() <= 1.5);
        }
    }

    #[test]
    fn test_v850_audit_fixes_and_ctrl_wheel_zoom() {
        let ctx = egui::Context::default();
        let mut state = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));
        theme::apply_excel_theme(&ctx, state.theme_mode);
        run_frame(&ctx, &mut state, vec![]);

        // 1. Ctrl + Fare Tekerleği ile Zoom In / Zoom Out (dikey kaydırma olmadan ve smooth-scroll sızması olmadan!)
        run_frame(&ctx, &mut state, vec![Event::PointerMoved(Pos2::new(400.0, 400.0))]);
        let z0 = state.zoom;
        let _ = run_frame_with_input(
            &ctx,
            &mut state,
            RawInput {
                time: Some(1.0),
                modifiers: Modifiers::CTRL,
                events: vec![
                    Event::PointerMoved(Pos2::new(400.0, 400.0)),
                    Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Line,
                        delta: Vec2::new(0.0, 3.0),
                        modifiers: Modifiers::CTRL,
                    },
                ],
                ..Default::default()
            },
        );
        // Tek çentikten sonra 25 animasyon karesi daha çalıştır: egui smooth_scroll_delta zoom'u %250'ye zıplatmamalı!
        for k in 1..=25 {
            let _ = run_frame_with_input(
                &ctx,
                &mut state,
                RawInput {
                    time: Some(1.0 + k as f64 * 0.016),
                    modifiers: Modifiers::CTRL,
                    events: vec![],
                    ..Default::default()
                },
            );
        }
        assert!(
            (state.zoom - (z0 + 0.1)).abs() < 0.001,
            "Tek Ctrl+Tekerlek çentiği tam +%10 yapmalı (250%'ye zıplamamalı)! z0={}, now={}",
            z0,
            state.zoom
        );
        assert_eq!(state.scroll_y, 0.0, "Ctrl+Tekerlek yakınlaştırırken tabloyu kaydırmamalı!");
        let z1 = state.zoom;
        let _ = run_frame_with_input(
            &ctx,
            &mut state,
            RawInput {
                time: Some(2.0),
                modifiers: Modifiers::CTRL,
                events: vec![
                    Event::PointerMoved(Pos2::new(400.0, 400.0)),
                    Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Line,
                        delta: Vec2::new(0.0, -3.0),
                        modifiers: Modifiers::CTRL,
                    },
                ],
                ..Default::default()
            },
        );
        for k in 1..=15 {
            let _ = run_frame_with_input(
                &ctx,
                &mut state,
                RawInput {
                    time: Some(2.0 + k as f64 * 0.016),
                    modifiers: Modifiers::CTRL,
                    events: vec![],
                    ..Default::default()
                },
            );
        }
        assert!(
            (state.zoom - (z1 - 0.1)).abs() < 0.001,
            "Tek Ctrl+Tekerlek aşağı tam -%10 yapmalı! z1={}, now={}",
            z1,
            state.zoom
        );

        // 2. [C1] Sayfa silip Ctrl+Z yapınca ASLA çökmemeli + [H15] yinelenen sayfa adı olmamalı!
        let s2 = state.wb.add_sheet(None);
        let _s3 = state.wb.add_sheet(None);
        state.wb.set_cell_with_undo(s2, 0, 0, CellValue::Int(42));
        assert!(state.wb.delete_sheet(s2));
        let _ = state.perform_undo(); // panik yok!
        let s4 = state.wb.add_sheet(None);
        let names: std::collections::HashSet<&str> =
            state.wb.sheets.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names.len(), state.wb.sheets.len(), "Tüm sayfa adları benzersiz olmalı: {:?}", state.wb.sheets[s4].name);
        state.wb.active_sheet = 0;

        // 3. [C2] Split View açıkken ArrowDown yalnızca 1 satır inmeli (2 kez çalışmamalı!)
        state.split_view_enabled = true;
        state.selection.set_single(0, 0);
        run_frame(&ctx, &mut state, vec![]);
        let _ = run_frame_with_input(
            &ctx,
            &mut state,
            RawInput {
                events: vec![Event::Key {
                    key: egui::Key::ArrowDown,
                    physical_key: Some(egui::Key::ArrowDown),
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
                ..Default::default()
            },
        );
        assert_eq!(state.selection.anchor.row, 1, "Split View'da ArrowDown sadece 1 satır ilerlemeli!");
        state.split_view_enabled = false;

        // 4. [C3] Formül üzerine değer yazıp / silip Ctrl+Z yapınca formül geri gelmeli!
        state.wb.set_cell_with_undo(0, 0, 0, CellValue::Int(10));
        state.wb.set_cell_with_undo(0, 1, 0, CellValue::Int(25));
        state.selection.set_single(0, 1);
        state.editing = true;
        state.edit_buffer = "=SUM(A1:A2)".to_string();
        state.commit_edit();
        assert_eq!(state.wb.sheets[0].get_cell(0, 1, &state.wb.string_pool), CellValue::Int(35));
        state.editing = true;
        state.edit_buffer = "999".to_string();
        state.commit_edit();
        assert!(state.wb.sheets[0].formulas.get(&(0, 1)).is_none());
        assert!(state.perform_undo());
        assert!(state.wb.sheets[0].formulas.get(&(0, 1)).is_some(), "Ctrl+Z formülü geri getirmeliydi!");
        assert_eq!(state.wb.sheets[0].get_cell(0, 1, &state.wb.string_pool), CellValue::Int(35));

        // 5. [H4] Yazdır penceresi açıkken Delete tuşu arkadaki hücreyi silmemeli!
        state.selection.set_single(0, 0);
        state.open_print_dialog();
        let _ = run_frame_with_input(
            &ctx,
            &mut state,
            RawInput {
                events: vec![Event::Key {
                    key: egui::Key::Delete,
                    physical_key: Some(egui::Key::Delete),
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
                ..Default::default()
            },
        );
        assert_eq!(state.wb.sheets[0].get_cell(0, 0, &state.wb.string_pool), CellValue::Int(10), "Yazdır açıkken Delete arkadaki hücreyi sildi!");

        // 6. [C4] Kopya Sayısı = 3 HTML çıktısına yansımalı!
        state.print_dialog.copies = 3;
        let out_p = state.execute_print_now().expect("HTML üretilmeli");
        let html = std::fs::read_to_string(&out_p).unwrap();
        assert!(html.contains("data-copy=\"1\"") && html.contains("data-copy=\"3\""), "3 kopya basılmalı!");
        assert!(html.contains("3 Kopya"));
        state.print_dialog.open = false;

        // 7. [H14] Türkçe İ harfi içeren hücrede Replace All büyük/küçük harfi bozmamalı!
        state.wb.set_cell_with_undo(0, 5, 0, CellValue::Text("İstanbul Şubesi — Eski".into()));
        let replaced = state.wb.replace_all(0, "eski", "Yeni", false);
        assert_eq!(replaced, 1);
        assert_eq!(
            state.wb.sheets[0].get_cell(5, 0, &state.wb.string_pool),
            CellValue::Text("İstanbul Şubesi — Yeni".into())
        );

        // 8. [Round-2 #5] DATE(2025, 13, 1) -> 2026-01-01 ve REPT 32767 sınırı!
        let dt_val = anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 6, 0, "=DATE(2025,13,1)");
        let expected_jan2026 = anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 6, 1, "=DATE(2026,1,1)");
        assert_eq!(dt_val, expected_jan2026, "DATE(2025,13,1) 2026-01-01'e devretmeliydi!");
        let rept_err = anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 7, 0, "=REPT(\"abcdef\",10000)");
        assert_eq!(rept_err, CellValue::Error("#VALUE!".into()), "REPT 32767 karakter sınırını aşmamalı!");
    }

    #[test]
    fn test_v850_print_and_round3_audit_regressions() {
        let ctx = egui::Context::default();
        let mut state = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));
        theme::apply_excel_theme(&ctx, state.theme_mode);

        // 1. [Print #6 & #8 & #13] Sayfa sınırını aşan birleştirilmiş hücre + dinamik A3/Wide sayfalama + exact renk!
        for r in 0..34 {
            state.wb.set_cell_with_undo(0, r, 0, CellValue::Text(format!("A{}", r + 1)));
            state.wb.set_cell_with_undo(0, r, 1, CellValue::Int((r + 1) as i64 * 10));
        }
        state.wb.sheets[0].merged_ranges.push((24, 0, 27, 0)); // A25:A28 sayfa sınırını (26) keser!
        let a4_opts = state.build_excel_print_options(false);
        let a4_pages = anvilgrid_io::html_export::build_excel_print_pages(&state.wb, 0, &a4_opts);
        assert!(a4_pages.len() >= 2);
        state.wb.sheets[0].page_setup.paper_size = anvilgrid_core::PaperSize::A3;
        let a3_pages = anvilgrid_io::html_export::build_excel_print_pages(&state.wb, 0, &a4_opts);
        assert_eq!(a3_pages.len(), 1, "A3 kağıt 34 satırı tek sayfaya sığdırmalıydı!");
        state.wb.sheets[0].page_setup.paper_size = anvilgrid_core::PaperSize::A4;

        let p_html_path = state.execute_print_now().expect("HTML baskı üretilmeli");
        let p_html = std::fs::read_to_string(&p_html_path).unwrap();
        assert!(p_html.contains("print-color-adjust: exact"), "Koyu arka planlar baskıda korunmalı!");
        // A25:A28 iki sayfaya bölündüğünde Page 1'de rowspan="2", Page 2'de de sütun kaymadan B27/B28 yer almalı!
        assert!(p_html.contains("rowspan=\"2\""), "Sayfa sınırındaki merge kırpılmalıydı!");
        assert!(p_html.contains(">270<") && p_html.contains(">280<"));

        // 2. [Print #12 & #15] 0 seçili sekme ve geçersiz aralık baskıyı reddetmeli (asla tüm sayfaları basmamalı)!
        state.print_dialog.scope_idx = 3;
        state.print_dialog.selected_sheet_flags = vec![false];
        assert!(state.execute_print_now().is_none(), "0 seçili sekme ile baskı reddedilmeli!");
        state.print_dialog.scope_idx = 0;
        state.print_dialog.page_range_mode = 2;
        state.print_dialog.page_range_text = "999".to_string();
        assert!(state.execute_print_now().is_none(), "Geçersiz aralıkta tüm sayfalar basılmamalı!");
        state.print_dialog.page_range_mode = 0;
        state.print_dialog.page_range_text.clear();

        // 3. [Round-3 C1] Döngüsel Tanımlı Adlar (A -> =B, B -> =A) stack overflow yapmamalı!
        state.wb.set_defined_name("CYC_A", "=CYC_B");
        state.wb.set_defined_name("CYC_B", "=CYC_A");
        let cyc_res = anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 0, 5, "=CYC_A");
        assert_eq!(cyc_res, CellValue::Error("#REF!".into()), "Döngüsel tanımlı ad #REF! dönmeli!");

        // 4. [Round-3 C2] Çapraz sayfa aralığı (`'Sayfa 2'!A1:B5`) aktif sayfada satır eklenince bozulmamalı!
        state.wb.sheets[0].formulas.insert((0, 12), "=SUM('Sayfa 2'!A1:B5)+SUM(A1:B5)".into());
        anvilgrid_formula::rewrite_sheet_formulas_on_rows_inserted(&mut state.wb, 0, 0, 1);
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(0, 12)).map(String::as_str),
            Some("=SUM('Sayfa 2'!A1:B5)+SUM(A2:B6)")
        );

        // 5. [Round-3 C8] Türkçe ondalık virgül `=A1*1,18` ve tırnak içi `;` (`=IF(A1=";",1,2)`)
        state.wb.set_cell_with_undo(0, 0, 6, CellValue::Int(100));
        let tr_dec = anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 0, 7, "=G1*1,18");
        assert_eq!(tr_dec, CellValue::Int(118), "=G1*1,18 -> 118 olmalı!");
        let semi_str = anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 1, 7, "=IF(G1=\";\",1,2)");
        assert_eq!(semi_str, CellValue::Int(2), "Tırnak içi ';' İngilizce argümanları bozmamalı!");

        // 6. [Round-3 H1/H3/H4/M3] Türkçe İ karşılaştırma, COUNT hata toleransı, VLOOKUP boş satırlar, ROUND(-400)
        state.wb.set_cell_with_undo(0, 0, 8, CellValue::Text("İSTANBUL".into()));
        assert_eq!(
            anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 1, 8, "=I1=\"istanbul\""),
            CellValue::Bool(true)
        );
        state.wb.set_cell_with_undo(0, 0, 9, CellValue::Int(10));
        state.wb.set_cell_with_undo(0, 1, 9, CellValue::Int(20));
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 2, 9, "=1/0");
        assert_eq!(
            anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 3, 9, "=COUNT(J1:J3)"),
            CellValue::Int(2),
            "COUNT hata hücrelerini yok sayıp geçerli sayıları (2) saymalı!"
        );
        assert_eq!(
            anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 4, 9, "=ROUND(123,-400)"),
            CellValue::Int(0),
            "ROUND(123,-400) 0 dönmeli!"
        );

        // 7. [Round-3 H5 + v8.5.8] AutoSum görsel aralık önizleme, elle değiştirme, çoklu seçimde alttaki boş hücreye toplama ve Ctrl+Z!
        state.selection.set_single(3, 9);
        state.wb.set_cell_with_undo(0, 0, 10, CellValue::Int(15));
        state.wb.set_cell_with_undo(0, 1, 10, CellValue::Int(25));
        state.selection.set_single(2, 10);
        state.insert_quick_aggregate("SUM");
        // Tek boş hücrede canlı önizleme + aralık vurgusu açılmalı (`=TOPLA(K1:K2)`)
        assert!(state.editing);
        assert!(state.formula_pick_range.is_some());
        assert_eq!(state.edit_buffer, "=TOPLA(K1:K2)");
        // İkinci kez basınca (veya Enter ile) onaylanıp hesaplanmalı
        state.insert_quick_aggregate("SUM");
        assert!(!state.editing);
        assert!(state.wb.sheets[0].formulas.contains_key(&(2, 10)));
        assert_eq!(state.wb.sheets[0].get_cell(2, 10, &state.wb.string_pool), CellValue::Int(40));
        assert!(state.perform_undo());
        assert!(!state.wb.sheets[0].formulas.contains_key(&(2, 10)), "AutoSum Ctrl+Z formülü kaldırmalı!");

        // Çoklu hücre seçiliyken (K1:K2) Otomatik Toplam: K1 ve K2'yi ASLA değiştirmeden alttaki boş K3'e (40) toplamalı!
        state.selection.anchor = state::CellCoord { row: 0, col: 10 };
        state.selection.focus = state::CellCoord { row: 1, col: 10 };
        state.insert_quick_aggregate("SUM");
        assert_eq!(state.wb.sheets[0].get_cell(0, 10, &state.wb.string_pool), CellValue::Int(15));
        assert_eq!(state.wb.sheets[0].get_cell(1, 10, &state.wb.string_pool), CellValue::Int(25));
        assert_eq!(state.wb.sheets[0].get_cell(2, 10, &state.wb.string_pool), CellValue::Int(40));
        assert_eq!(state.selection.anchor, state::CellCoord { row: 2, col: 10 });

        // Manuel aralık değiştirme: K4 boş hücrede AutoSum → K1:K3 seçilir, kullanıcı fareyle K1:K1 seçerse `=TOPLA(K1)` olur!
        state.selection.set_single(3, 10);
        state.insert_quick_aggregate("SUM");
        assert!(state.editing);
        assert!(crate::formula_ui::formula_can_pick_cell(&state, false));
        crate::formula_ui::begin_formula_cell_pick(&mut state, 0, 10, false);
        crate::formula_ui::extend_formula_cell_pick(&mut state, 1, 10);
        assert_eq!(state.edit_buffer, "=TOPLA(K1:K2)");
        state.commit_edit();
        assert_eq!(state.wb.sheets[0].get_cell(3, 10, &state.wb.string_pool), CellValue::Int(40));

        // 8. [Round-3 C5] open_hyperlink zararlı şemaları reddetmeli!
        state.wb.sheets[0].hyperlinks.insert((0, 0), "calc.exe".into());
        state.open_hyperlink(0, 0);
        assert!(state.status_message.contains("Güvenlik uyarısı"));
    }

    #[test]
    fn test_v850_round4_deep_audit_regressions() {
        use anvilgrid_core::{ChartKind, ChartSpec, Workbook};
        let ctx = egui::Context::default();
        let mut state = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));
        theme::apply_excel_theme(&ctx, state.theme_mode);
        state.wb = Workbook::new_empty();
        state.wb.sheets[0].ensure_dimensions(20, 10);

        // 1. [Round-4 C3] Satır silme + satır ekleme Ctrl+Z / Ctrl+Y formülleri eksiksiz geri getirmeli!
        state.wb.set_cell_with_undo(0, 0, 0, CellValue::Int(10));
        state.wb.set_cell_with_undo(0, 1, 0, CellValue::Int(20));
        state.wb.set_cell_with_undo(0, 2, 0, CellValue::Int(30));
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 0, 1, "=A1*2");
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 1, 1, "=A2*2");
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 2, 1, "=SUM(A1:A3)");
        assert_eq!(state.wb.sheets[0].get_cell(2, 1, &state.wb.string_pool), CellValue::Int(60));

        state.selection.set_single(1, 0);
        state.delete_selected_rows();
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(1, 1)).map(String::as_str),
            Some("=SUM(A1:A2)"),
            "Silme sonrası kalan formül kaymalı!"
        );
        assert_eq!(state.wb.sheets[0].get_cell(1, 1, &state.wb.string_pool), CellValue::Int(40));

        assert!(state.perform_undo(), "Satır silme Ctrl+Z çalışmalı!");
        assert_eq!(state.wb.sheets[0].get_cell(1, 0, &state.wb.string_pool), CellValue::Int(20));
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(1, 1)).map(String::as_str),
            Some("=A2*2"),
            "Silinen satırdaki formül Ctrl+Z ile geri gelmeli!"
        );
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(2, 1)).map(String::as_str),
            Some("=SUM(A1:A3)"),
            "Kalan satırdaki formül Ctrl+Z ile eski haline dönmeli!"
        );
        assert_eq!(state.wb.sheets[0].get_cell(2, 1, &state.wb.string_pool), CellValue::Int(60));

        assert!(state.perform_redo(), "Satır silme Ctrl+Y çalışmalı!");
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(1, 1)).map(String::as_str),
            Some("=SUM(A1:A2)")
        );
        assert!(state.perform_undo());

        // Çoklu satır ekleme + tek atomik Ctrl+Z formülleri geri kaydırmalı!
        state.insert_rows_at(1, 2);
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(4, 1)).map(String::as_str),
            Some("=SUM(A1:A5)")
        );
        assert!(state.perform_undo(), "Satır ekleme Ctrl+Z çalışmalı!");
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(2, 1)).map(String::as_str),
            Some("=SUM(A1:A3)"),
            "Satır ekleme Ctrl+Z formülü eski satırına ve aralığına döndürmeli!"
        );

        // 2. [Round-4 C4] Sıralama formüllerin göreceli satır başvurularını + metaverileri (yükseklik/yorum) taşımalı!
        let mut sort_wb = Workbook::new_empty();
        sort_wb.sheets[0].ensure_dimensions(5, 4);
        sort_wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Ad".into()), &mut sort_wb.string_pool);
        sort_wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Deger".into()), &mut sort_wb.string_pool);
        sort_wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("Z".into()), &mut sort_wb.string_pool);
        sort_wb.sheets[0].set_cell_raw(1, 1, CellValue::Int(30), &mut sort_wb.string_pool);
        sort_wb.sheets[0].set_cell_raw(2, 0, CellValue::Text("A".into()), &mut sort_wb.string_pool);
        sort_wb.sheets[0].set_cell_raw(2, 1, CellValue::Int(10), &mut sort_wb.string_pool);
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut sort_wb, 0, 1, 2, "=B2*2");
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut sort_wb, 0, 2, 2, "=B3*2+$B$2");
        sort_wb.sheets[0].set_row_height(2, 48.0);
        sort_wb.sheets[0].comments.insert((2, 0), "Not A".into());
        sort_wb.sort_sheet(0, 1, true);
        anvilgrid_formula::FormulaEngine::recalculate_all(&mut sort_wb);
        assert_eq!(
            sort_wb.sheets[0].formulas.get(&(1, 2)).map(String::as_str),
            Some("=B2*2+$B$2"),
            "Sıralama sonrası göreceli satır B3->B2 kaymalı, mutlak $B$2 sabit kalmalı!"
        );
        assert_eq!(
            sort_wb.sheets[0].formulas.get(&(2, 2)).map(String::as_str),
            Some("=B3*2"),
            "Sıralama sonrası B2->B3 kaymalı!"
        );
        assert_eq!(sort_wb.sheets[0].row_heights.get(&1).copied(), Some(48.0));
        assert_eq!(sort_wb.sheets[0].comments.get(&(1, 0)).map(String::as_str), Some("Not A"));

        // 3. [Round-4 H8] Sayfa koruması fill/move/insert/delete işlemlerini engellemeli!
        state.wb.sheets[0].protected = true;
        let rows_before = state.wb.sheets[0].row_count;
        let cols_before = state.wb.sheets[0].col_count();
        state.insert_rows_at(1, 1);
        state.insert_cols_at(1, 1);
        state.delete_cols_range(1, 1);
        state.move_cell_block((0, 0, 0, 0), 5, 5);
        state.apply_fill_handle((0, 0, 0, 0), 3, 0);
        assert_eq!(state.wb.sheets[0].row_count, rows_before, "Korumalı sayfada satır eklenememeli!");
        assert_eq!(state.wb.sheets[0].col_count(), cols_before, "Korumalı sayfada sütun değişmemeli!");
        assert_eq!(state.wb.sheets[0].get_cell(5, 5, &state.wb.string_pool), CellValue::Empty);
        assert_eq!(state.wb.sheets[0].get_cell(3, 0, &state.wb.string_pool), CellValue::Empty);
        state.wb.sheets[0].protected = false;

        // 4. [Round-4 M5] Yüzen grafik silinince floating_chart_layouts indeksleri kaydırılmalı!
        state.wb.sheets[0].charts.push(ChartSpec {
            title: "G1".into(),
            kind: ChartKind::Bar,
            label_col: 0,
            value_col: 1,
            r0: 0,
            r1: 2,
            linked_pivot: false,
        });
        state.wb.sheets[0].charts.push(ChartSpec {
            title: "G2".into(),
            kind: ChartKind::Line,
            label_col: 0,
            value_col: 1,
            r0: 0,
            r1: 2,
            linked_pivot: false,
        });
        let r0 = (10.0_f32, 10.0_f32, 200.0_f32, 150.0_f32);
        let r1 = (300.0_f32, 40.0_f32, 260.0_f32, 180.0_f32);
        state.floating_chart_layouts.insert((0, 0), r0);
        state.floating_chart_layouts.insert((0, 1), r1);
        state.remove_floating_chart(0, 0);
        assert_eq!(state.wb.sheets[0].charts.len(), 1);
        assert_eq!(state.wb.sheets[0].charts[0].title, "G2");
        assert_eq!(state.floating_chart_layouts.get(&(0, 0)).copied(), Some(r1));
        assert!(!state.floating_chart_layouts.contains_key(&(0, 1)));

        // 5. [Round-4 C10] Kısmen ekran dışına kaydırılmış birleşik hücre paniksiz çizilmeli!
        state.wb.sheets[0].merged_ranges.push((0, 0, 5, 2));
        state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Birleşik".into()), &mut state.wb.string_pool);
        state.scroll_y = 66.0;
        run_frame(&ctx, &mut state, vec![]);
    }

    #[test]
    fn test_v850_ui_ux_audit_polish_regressions() {
        let ctx = egui::Context::default();
        let mut state = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));

        // 1. Ctrl+- yalnızca satır/hücre silme diyaloğunu açmalı, zoom'u DEĞİŞTİRMEMELİ!
        state.zoom = 1.0;
        run_frame(&ctx, &mut state, vec![]);
        run_frame_with_input(
            &ctx,
            &mut state,
            RawInput {
                modifiers: Modifiers::CTRL,
                events: vec![egui::Event::Key {
                    key: egui::Key::Minus,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::CTRL,
                }],
                ..Default::default()
            },
        );
        assert!(
            (state.zoom - 1.0).abs() < 0.001,
            "Ctrl+- yakınlaştırmayı bozmamalı (yalnızca Sil diyaloğunu açmalı)!"
        );
        assert!(state.delete_cells_dialog.open, "Ctrl+- Hücreleri Sil diyaloğunu açmalı!");

        // 2. Merkezi Escape tuşu her basışta yalnızca en üstteki 1 açık diyaloğu kapatmalı (Wave-2 #190)!
        state.cond_fmt_dialog.open = true;
        state.rename_sheet_modal = Some((0, "Test".into()));
        let send_esc = |ctx: &egui::Context, state: &mut AppState| {
            run_frame(
                ctx,
                state,
                vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        };
        let open_count = |st: &AppState| -> usize {
            usize::from(st.rename_sheet_modal.is_some())
                + usize::from(st.cond_fmt_dialog.open)
                + usize::from(st.delete_cells_dialog.open)
        };
        assert_eq!(open_count(&state), 3);
        send_esc(&ctx, &mut state);
        assert_eq!(open_count(&state), 2, "1. Esc yalnız en üstteki 1 modalı kapatmalı");
        send_esc(&ctx, &mut state);
        assert_eq!(open_count(&state), 1, "2. Esc bir sonraki modalı kapatmalı");
        send_esc(&ctx, &mut state);
        assert_eq!(open_count(&state), 0, "3. Esc son modalı kapatmalı");
        assert!(!state.delete_cells_dialog.open);
        assert!(!state.cond_fmt_dialog.open);
        assert!(state.rename_sheet_modal.is_none());

        // 3. 15 sayfa sekmesi + tüm 5 tema + Yazdır + Ayarlar paniksiz çizilmeli!
        for _ in 0..14 {
            state.wb.add_sheet(None);
        }
        for &tm in theme::ThemeMode::ALL {
            state.theme_mode = tm;
            state.settings.theme = tm;
            theme::apply_excel_theme(&ctx, tm);
            state.active_tab = state::RibbonTab::File;
            state.print_dialog.open = true;
            run_frame(&ctx, &mut state, vec![]);
            state.print_dialog.open = false;
            state.settings_open = true;
            run_frame(&ctx, &mut state, vec![]);
            state.settings_open = false;
        }
    }

    #[test]
    fn test_v851_titlebar_theme_colors_and_zero_brand_strings() {
        fn rel_lum(rgb: [u8; 3]) -> f64 {
            let lin = |c: u8| {
                let s = c as f64 / 255.0;
                if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * lin(rgb[0]) + 0.7152 * lin(rgb[1]) + 0.0722 * lin(rgb[2])
        }
        fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
            let la = rel_lum(a);
            let lb = rel_lum(b);
            (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
        }

        for &tm in theme::ThemeMode::ALL {
            let pal = theme::ExcelPalette::for_mode(tm);
            let (cap, txt, brd, dark) = tm.window_titlebar_colors();
            assert_eq!(cap, [pal.title_bg.r(), pal.title_bg.g(), pal.title_bg.b()]);
            assert_eq!(brd, [pal.ribbon_border.r(), pal.ribbon_border.g(), pal.ribbon_border.b()]);
            assert_eq!(dark, !tm.has_light_title_bar());
            let cr = contrast(cap, txt);
            assert!(cr >= 4.5, "{:?} başlık çubuğu kontrastı yetersiz: {:.2}", tm, cr);

            let combined = format!("{} {}", tm.label_tr(), tm.desc_tr()).to_lowercase();
            for forbidden in ["ms excel", "ms word", "microsoft", "excel", "word", "ms office"] {
                assert!(!combined.contains(forbidden), "Tema metninde yasaklı ibare '{}': {}", forbidden, combined);
            }
        }

        for fmt in [persistence::DefaultSaveFormat::Xlsx, persistence::DefaultSaveFormat::Csv] {
            let low = fmt.label_tr().to_lowercase();
            assert!(!low.contains("excel") && !low.contains("word") && !low.contains("microsoft"));
        }
        for preset in [
            anvilgrid_core::TablePreset::OfficeBlue,
            anvilgrid_core::TablePreset::ExcelGreen,
            anvilgrid_core::TablePreset::WarmOrange,
            anvilgrid_core::TablePreset::SlateGray,
            anvilgrid_core::TablePreset::MidnightDark,
        ] {
            let low = preset.label().to_lowercase();
            assert!(!low.contains("excel") && !low.contains("office"));
        }
        for f in anvilgrid_formula::FUNCTION_CATALOG {
            let low = f.description_tr.to_lowercase();
            assert!(!low.contains("excel") && !low.contains("microsoft"), "İşlev açıklamasında yasaklı ibare: {}", f.description_tr);
        }
    }

    #[test]
    fn test_v860_office_shortcuts_keytips_and_f1_modal() {
        use anvilgrid_core::{NumberFormat, Workbook};
        let ctx = egui::Context::default();
        let mut state = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));
        theme::apply_excel_theme(&ctx, state.theme_mode);
        state.wb = Workbook::new_empty();
        state.wb.sheets[0].ensure_dimensions(30, 12);
        state.wb.set_cell_with_undo(0, 0, 0, CellValue::Int(100));
        state.selection.set_single(2, 3);
        run_frame(&ctx, &mut state, vec![]);

        let send = |state: &mut AppState, key: egui::Key, modifiers: egui::Modifiers| {
            let input = RawInput {
                modifiers,
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            };
            let _ = run_frame_with_input(&ctx, state, input);
        };
        let ctrl = egui::Modifiers { ctrl: true, ..Default::default() };
        let ctrl_shift = egui::Modifiers { ctrl: true, shift: true, ..Default::default() };
        let alt = egui::Modifiers { alt: true, ..Default::default() };
        let shift = egui::Modifiers { shift: true, ..Default::default() };

        // 1. F1 -> Klavye Kısayolları Rehberi modalı açılmalı ve sıfır panikle çizilmeli
        send(&mut state, egui::Key::F1, egui::Modifiers::NONE);
        assert!(state.shortcuts_modal_open);
        send(&mut state, egui::Key::Escape, egui::Modifiers::NONE);
        assert!(!state.shortcuts_modal_open);

        // 2. Alt+Q -> Akıllı Komut Paleti
        send(&mut state, egui::Key::Q, alt);
        assert!(state.command_palette_open);
        send(&mut state, egui::Key::Escape, egui::Modifiers::NONE);
        assert!(!state.command_palette_open);

        // 3. Ctrl+2 (Kalın), Ctrl+Shift+4 (Para Birimi ₺), Ctrl+` (Formülleri Göster)
        send(&mut state, egui::Key::Num2, ctrl);
        assert!(state.active_cell_style().bold);
        send(&mut state, egui::Key::Num4, ctrl_shift);
        assert_eq!(state.active_cell_style().num_fmt, NumberFormat::CurrencyTry);
        send(&mut state, egui::Key::Backtick, ctrl);
        assert!(state.show_formulas);
        send(&mut state, egui::Key::Backtick, ctrl);
        assert!(!state.show_formulas);

        // 4. Ctrl+K (Köprü Ekle) & Ctrl+T (Tablo)
        send(&mut state, egui::Key::K, ctrl);
        assert!(state.hyperlink_dialog.open);
        send(&mut state, egui::Key::Escape, egui::Modifiers::NONE);
        send(&mut state, egui::Key::T, ctrl);
        assert!(state.table_format_dialog.open);
        send(&mut state, egui::Key::Escape, egui::Modifiers::NONE);

        // 5. Home / Ctrl+Home / Shift+Tab / Shift+Enter
        state.selection.set_single(5, 4);
        send(&mut state, egui::Key::Tab, shift);
        assert_eq!(state.selection.anchor, state::CellCoord { row: 5, col: 3 });
        send(&mut state, egui::Key::Enter, shift);
        assert_eq!(state.selection.anchor, state::CellCoord { row: 4, col: 3 });
        send(&mut state, egui::Key::Home, egui::Modifiers::NONE);
        assert_eq!(state.selection.anchor, state::CellCoord { row: 4, col: 0 });
        send(&mut state, egui::Key::Home, ctrl);
        assert_eq!(state.selection.anchor, state::CellCoord { row: 0, col: 0 });

        // 6. Shift+Space (Satır seç) & Ctrl+Space (Sütun seç)
        state.selection.set_single(3, 2);
        send(&mut state, egui::Key::Space, shift);
        assert!(state.is_full_row_selection);
        send(&mut state, egui::Key::Space, ctrl);
        assert!(state.is_full_col_selection);

        // 7. KeyTips aktifken 'E' basınca Ekle sekmesine geçmeli
        state.keytips_active = true;
        send(&mut state, egui::Key::E, egui::Modifiers::NONE);
        assert_eq!(state.active_tab, state::RibbonTab::Insert);
        assert!(!state.keytips_active);

        // 8. v8.7.0: Ctrl+5 Üstü Çizili, Ctrl+Q Hızlı Çözümleme, Sparklines, IconSet3Arrows, Sayfa Sonu Önizleme, Grafik Kaynak Vurgusu
        send(&mut state, egui::Key::Num5, ctrl);
        assert!(state.active_cell_style().strikethrough);
        send(&mut state, egui::Key::Q, ctrl);
        assert!(state.quick_analysis_open);
        send(&mut state, egui::Key::Escape, egui::Modifiers::NONE);
        assert!(!state.quick_analysis_open);

        for c in 0..4 {
            state.wb.set_cell_with_undo(0, 1, c, CellValue::Int(((c + 1) * 10) as i64));
        }
        state.selection.anchor = state::CellCoord { row: 1, col: 0 };
        state.selection.focus = state::CellCoord { row: 1, col: 3 };
        state.add_sparkline_for_selection(anvilgrid_core::SparklineKind::Line);
        assert_eq!(state.wb.sheets[0].sparklines.len(), 1);
        state.apply_quick_cond_format(anvilgrid_core::CondFormatKind::IconSet3Arrows);
        assert_eq!(state.wb.sheets[0].cond_formats.len(), 1);
        state.page_break_preview = true;
        state.wb.sheets[0].charts.push(anvilgrid_core::ChartSpec {
            title: "Satış".into(),
            kind: anvilgrid_core::ChartKind::Bar,
            label_col: 0,
            value_col: 1,
            r0: 0,
            r1: 2,
            linked_pivot: false,
        });
        state.selected_floating_obj = Some(state::FloatingObjId::Chart(0));
        run_frame(&ctx, &mut state, vec![]);
    }

    #[test]
    fn test_v880_spill_pivot_panel_cell_styles_custom_numfmt_and_print_area() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // 1. Kaynak veri tablosu (A1:C5)
        let rows = [
            ("Sehir", "Kategori", 0i64),
            ("İstanbul", "Eşarp", 400),
            ("Ankara", "Şal", 250),
            ("İstanbul", "Şal", 350),
            ("İzmir", "Eşarp", 150),
        ];
        for (r, (city, cat, val)) in rows.iter().enumerate() {
            state.wb.sheets[0].set_cell_raw(r, 0, CellValue::Text((*city).into()), &mut state.wb.string_pool);
            state.wb.sheets[0].set_cell_raw(r, 1, CellValue::Text((*cat).into()), &mut state.wb.string_pool);
            if r == 0 {
                state.wb.sheets[0].set_cell_raw(r, 2, CellValue::Text("Tutar".into()), &mut state.wb.string_pool);
            } else {
                state.wb.sheets[0].set_cell_raw(r, 2, CellValue::Int(*val), &mut state.wb.string_pool);
            }
        }
        state.wb.sheets[0].finalize_dimensions();

        // 2. Dinamik Dizi Spill Formülleri: FILTER, UNIQUE, SORT, SEQUENCE, XLOOKUP + #SPILL!
        state.selection.set_single(0, 4); // E1
        state.editing = true;
        state.edit_buffer = "=SIRALA(FİLTRE(A2:C5; C2:C5>=250); 3; -1)".to_string();
        state.commit_edit();
        assert_eq!(state.wb.sheets[0].get_cell(0, 6, &state.wb.string_pool), CellValue::Int(400));
        assert_eq!(state.wb.sheets[0].get_cell(1, 6, &state.wb.string_pool), CellValue::Int(350));
        assert_eq!(state.wb.sheets[0].get_cell(2, 6, &state.wb.string_pool), CellValue::Int(250));
        assert_eq!(state.wb.sheets[0].spill_region_for(1, 5), Some((0, 4, 2, 6)));

        // Spill bölgesi seçiliyken mavi çerçeve çizimi çökmeden çalışmalı
        state.selection.set_single(1, 5);
        run_frame(&ctx, &mut state, vec![]);

        // #SPILL! çakışma testi: I2 dolu -> I1'e =SEQUENCE(3, 1) yazınca #SPILL! ve I2 korunmalı
        state.wb.sheets[0].set_cell_raw(1, 8, CellValue::Text("Sabit".into()), &mut state.wb.string_pool);
        state.selection.set_single(0, 8);
        state.editing = true;
        state.edit_buffer = "=SEQUENCE(3, 1)".to_string();
        state.commit_edit();
        assert_eq!(
            state.wb.sheets[0].get_cell(0, 8, &state.wb.string_pool),
            CellValue::Error("#SPILL!".to_string())
        );
        assert_eq!(
            state.wb.sheets[0].get_cell(1, 8, &state.wb.string_pool),
            CellValue::Text("Sabit".into())
        );
        // Engeli temizleyince I1..I3 otomatik 1, 2, 3 dolmalı
        state.selection.set_single(1, 8);
        state.clear_selected_cells();
        assert_eq!(state.wb.sheets[0].get_cell(0, 8, &state.wb.string_pool), CellValue::Int(1));
        assert_eq!(state.wb.sheets[0].get_cell(1, 8, &state.wb.string_pool), CellValue::Int(2));
        assert_eq!(state.wb.sheets[0].get_cell(2, 8, &state.wb.string_pool), CellValue::Int(3));

        // 3. Adlandırılmış Hücre Stilleri Galerisi (12 stil + Undo + RibbonPopup::CellStyles)
        state.selection.set_single(0, 0);
        state.active_ribbon_popup = Some(RibbonPopup::CellStyles(Pos2::new(620.0, 110.0)));
        run_frame(&ctx, &mut state, vec![]);
        state.active_ribbon_popup = None;
        assert_eq!(AppState::named_cell_styles().len(), 12);
        assert!(state.apply_named_cell_style("Toplam"));
        let st_total = state.active_cell_style();
        assert!(st_total.bold);
        assert_eq!(st_total.borders.bottom, BorderLine::Double);
        assert!(state.apply_named_cell_style("İyi"));
        assert_eq!(state.active_cell_style().bg_color, Some(ColorRgb::new(198, 239, 206)));
        state.perform_undo();
        assert_eq!(state.active_cell_style().borders.bottom, BorderLine::Double);

        // 4. Özel Sayı Biçimi Oluşturucu (canlı önizleme + 3-bölümlü muhasebe biçimi + uygula)
        state.selection.set_single(1, 2); // C2 = 400
        state.open_custom_numfmt_dialog();
        assert!(state.custom_numfmt_dialog.open);
        state.custom_numfmt_dialog.format_code = "#,##0;(#,##0);\"-\"".to_string();
        run_frame(&ctx, &mut state, vec![]);
        assert_eq!(anvilgrid_core::format_with_excel_pattern(-1234.0, "#,##0;(#,##0);\"-\""), "(1,234)");
        assert_eq!(anvilgrid_core::format_with_excel_pattern(0.0, "#,##0;(#,##0);\"-\""), "-");
        state.apply_custom_numfmt("#,##0.00 \"₺\"".to_string());
        state.custom_numfmt_dialog.open = false;
        assert_eq!(
            state.active_cell_style().num_fmt,
            anvilgrid_core::NumberFormat::Custom("#,##0.00 \"₺\"".to_string())
        );
        let mut fmt_buf = String::new();
        state.wb.sheets[0].format_cell_into(1, 2, &state.wb.string_pool, &state.wb.style_table, &mut fmt_buf);
        assert_eq!(fmt_buf, "400,00 ₺");

        // 5. Etkileşimli Pivot Alan Listesi Yan Paneli + Canlı Yeniden Hesaplama + Filtre
        state.wb.active_sheet = 0;
        state.open_or_toggle_pivot_panel();
        assert!(state.pivot_panel_open);
        assert!(state.active_pivot.is_some());
        run_frame(&ctx, &mut state, vec![]);
        let p_tgt = state.active_pivot.as_ref().unwrap().target_sheet;
        // Panelden Satır=A (Sehir), Değer=C (Tutar), Hesaplama=Toplam seç ve canlı hesapla!
        if let Some(ref mut cfg) = state.active_pivot {
            cfg.spec.row_col = 0;
            cfg.spec.col_col = None;
            cfg.spec.val_col = 2;
            cfg.spec.agg = anvilgrid_core::PivotAgg::Sum;
        }
        assert!(state.recalculate_active_pivot().is_ok());
        // İstanbul=750, Ankara=250, İzmir=150 -> Genel Toplam = 1150
        let gt_row = state.wb.sheets[p_tgt].row_count - 1;
        assert_eq!(
            state.wb.sheets[p_tgt].get_cell(gt_row, 1, &state.wb.string_pool),
            CellValue::Float(1150.0)
        );
        // Ortalama + Sütunlar=B (Kategori) + Filtre Kategori="Şal" uygula ve canlı yeniden hesapla!
        if let Some(ref mut cfg) = state.active_pivot {
            cfg.spec.agg = anvilgrid_core::PivotAgg::Average;
            cfg.filter_col = Some(1);
            cfg.filter_value = Some("Şal".to_string());
        }
        assert!(state.recalculate_active_pivot().is_ok());
        run_frame(&ctx, &mut state, vec![]);
        // Şal: Ankara=250, İstanbul=350 -> Ortalama Genel Toplam = 300.0
        let gt_row2 = state.wb.sheets[p_tgt].row_count - 1;
        assert_eq!(
            state.wb.sheets[p_tgt].get_cell(gt_row2, 1, &state.wb.string_pool),
            CellValue::Float(300.0)
        );
        state.open_or_toggle_pivot_panel();
        assert!(!state.pivot_panel_open);

        // 6. Yazdırma Alanı (print_area) & Manuel Sayfa Sonları + Ctrl+P Önizleme/PDF uyumu
        state.wb.active_sheet = 0;
        state.selection.anchor = state::CellCoord { row: 0, col: 0 };
        state.selection.focus = state::CellCoord { row: 3, col: 2 };
        state.set_print_area_from_selection();
        assert_eq!(state.wb.sheets[0].print_area, Some((0, 0, 3, 2)));
        assert_eq!(state.wb.sheets[0].page_setup.print_area, Some((0, 0, 3, 2)));

        // Manuel sayfa sonu ekle (C3 -> row=2, col=2)
        state.selection.set_single(2, 2);
        state.toggle_manual_page_break_at_active_cell();
        assert_eq!(state.wb.sheets[0].manual_row_breaks, vec![2]);
        assert_eq!(state.wb.sheets[0].manual_col_breaks, vec![2]);

        // Sayfa Sonu Önizleme çizimi + Sayfa Düzeni şeridi
        state.active_tab = RibbonTab::PageLayout;
        state.page_break_preview = true;
        run_frame(&ctx, &mut state, vec![]);

        // Ctrl+P Baskı Planı print_area (A1:C4 -> 4 satır) ve manuel sayfa sonuna (row=2) saygılı olmalı!
        state.open_print_dialog();
        state.print_dialog.scaling_idx = 0; // Ölçeklendirme Yok
        state.print_dialog.repeat_header_row = false;
        let pages = state.cached_print_pages();
        // print_area 4 satır (0,1,2,3), manual_row_break=2 -> 2 satır grubu; 3 sütun (0,1,2), manual_col_break=2 -> 2 sütun grubu => 4 sayfa!
        assert_eq!(pages.len(), 4);
        assert_eq!(pages[0].phys_rows, vec![0, 1]);
        assert_eq!(pages[1].phys_rows, vec![2, 3]);
        assert_eq!(pages[0].vis_cols, vec![0, 1]);
        assert_eq!(pages[2].vis_cols, vec![2]);
        run_frame(&ctx, &mut state, vec![]);
        state.print_dialog.open = false;

        // Manuel sayfa sonunu tekrar tıklayarak kaldır ve yazdırma alanını temizle
        state.toggle_manual_page_break_at_active_cell();
        assert!(state.wb.sheets[0].manual_row_breaks.is_empty());
        assert!(state.wb.sheets[0].manual_col_breaks.is_empty());
        state.clear_print_area();
        assert_eq!(state.wb.sheets[0].print_area, None);
    }

    #[test]
    fn test_v890_slicers_watch_eval_cf_manager_scenarios_data_table_and_feedback() {
        use anvilgrid_core::{ChartKind, ColorRgb, CondFormatKind, CondFormatRule, MarginPreset};

        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);
        assert!(semver::Version::parse(updater::CURRENT_VERSION).is_ok());

        // Hazırlık: Satış verisi (A1:C6)
        state.wb.sheets[0] = anvilgrid_core::Sheet::new("Satislar");
        let rows = [
            ("Sehir", "Kategori", 0i64),
            ("İstanbul", "Eşarp", 1500),
            ("Ankara", "Şal", 800),
            ("İstanbul", "Şal", 1200),
            ("İzmir", "Eşarp", 450),
            ("Bursa", "Eşarp", 2100),
        ];
        for (r, (city, cat, val)) in rows.iter().enumerate() {
            state.wb.sheets[0].set_cell_raw(r, 0, CellValue::Text((*city).into()), &mut state.wb.string_pool);
            state.wb.sheets[0].set_cell_raw(r, 1, CellValue::Text((*cat).into()), &mut state.wb.string_pool);
            if r == 0 {
                state.wb.sheets[0].set_cell_raw(r, 2, CellValue::Text("Tutar".into()), &mut state.wb.string_pool);
            } else {
                state.wb.sheets[0].set_cell_raw(r, 2, CellValue::Int(*val), &mut state.wb.string_pool);
            }
        }
        state.wb.sheets[0].finalize_dimensions();

        // 1A. Veri Dilimleyicileri (Slicers) — ekle, canlı filtrele, temizle, çiz, kaldır
        let sl_idx = state.add_slicer_for_col(0);
        assert_eq!(state.wb.sheets[0].slicers.len(), 1);
        assert_eq!(state.wb.sheets[0].slicers[sl_idx].title, "Sehir");
        state.toggle_slicer_value(0, sl_idx, "İstanbul");
        // Başlık + 2 İstanbul satırı = 3 görünür satır
        assert_eq!(state.wb.sheets[0].filter.visible_row_count(state.wb.sheets[0].row_count), 3);
        run_frame(&ctx, &mut state, vec![]);
        state.clear_slicer_selection(0, sl_idx);
        assert_eq!(state.wb.sheets[0].filter.visible_row_count(state.wb.sheets[0].row_count), 6);
        state.remove_slicer(0, sl_idx);
        assert!(state.wb.sheets[0].slicers.is_empty());

        // 1B. Pivot Grafik (PivotChart) — linked_pivot: true & recalculate_active_pivot() ile otomatik güncelleme
        state.wb.active_sheet = 0;
        state.open_or_toggle_pivot_panel();
        let pivot_sheet = state.active_pivot.as_ref().unwrap().target_sheet;
        let ch_idx = state.add_pivot_chart(ChartKind::Bar).expect("Pivot Grafik eklenmeli");
        assert!(state.wb.sheets[pivot_sheet].charts[ch_idx].linked_pivot);
        let init_r1 = state.wb.sheets[pivot_sheet].charts[ch_idx].r1;
        assert_eq!(init_r1, 4); // 4 şehir: Ankara, Bursa, İstanbul, İzmir (satır 1..=4)
        // Pivot filtresini Kategori="Şal" yap (yalnızca Ankara ve İstanbul -> 2 satır -> r1=2 olmalı!)
        if let Some(ref mut cfg) = state.active_pivot {
            cfg.filter_col = Some(1);
            cfg.filter_value = Some("Şal".to_string());
        }
        assert!(state.recalculate_active_pivot().is_ok());
        assert_eq!(state.wb.sheets[pivot_sheet].charts.len(), 1, "Pivot Grafik korunmalı");
        assert!(state.wb.sheets[pivot_sheet].charts[0].linked_pivot);
        assert_eq!(state.wb.sheets[pivot_sheet].charts[0].r0, 1);
        assert_eq!(state.wb.sheets[pivot_sheet].charts[0].r1, 2);
        run_frame(&ctx, &mut state, vec![]);
        state.pivot_panel_open = false;

        // 2. Hızlı Formül Denetimi: Formülü Değerlendir + İzleme Penceresi
        state.wb.active_sheet = 0;
        state.selection.set_single(6, 2); // C7
        state.editing = true;
        state.edit_buffer = "=TOPLA(C2:C6)+C2*2".to_string();
        state.commit_edit();
        // 1500+800+1200+450+2100 = 6050; + 3000 = 9050
        assert_eq!(state.wb.sheets[0].get_cell(6, 2, &state.wb.string_pool), CellValue::Int(9050));

        state.open_formula_eval_dialog();
        assert!(state.formula_eval_dialog.open);
        let tr = state.formula_eval_dialog.trace.as_ref().unwrap();
        assert!(!tr.refs.is_empty(), "Başvurulan hücreler/aralıklar listelenmeli");
        assert!(tr.steps.len() >= 3, "Birden fazla alt ifade adımı üretilmeli");
        assert_eq!(tr.final_result, "9050");
        run_frame(&ctx, &mut state, vec![]);
        state.step_formula_eval();
        assert_eq!(state.formula_eval_dialog.step_index, 1);
        state.reset_formula_eval();
        assert_eq!(state.formula_eval_dialog.step_index, 0);
        state.formula_eval_dialog.open = false;

        // İzleme Penceresi
        state.selection.set_single(6, 2);
        state.add_active_cell_to_watch();
        assert!(state.watch_window_open);
        assert_eq!(state.watch_cells, vec![state::WatchEntry::new(0, 6, 2)]);
        run_frame(&ctx, &mut state, vec![]);
        state.remove_watch_cell(0);
        assert!(state.watch_cells.is_empty());
        state.watch_window_open = false;

        // 3. Koşullu Biçimlendirme Kural Yöneticisi + Formül Tabanlı Kural (=$C2>1000) + XLSX expression export
        let rule_formula = CondFormatRule {
            r0: 1,
            c0: 0,
            r1: 5,
            c1: 2,
            kind: CondFormatKind::Formula("=$C2>1000".to_string()),
            fill_color: Some(ColorRgb::new(198, 239, 206)),
            text_color: Some(ColorRgb::new(0, 97, 0)),
        };
        let rule_text = CondFormatRule {
            r0: 1,
            c0: 0,
            r1: 5,
            c1: 2,
            kind: CondFormatKind::Formula("=$A2=\"Ankara\"".to_string()),
            fill_color: Some(ColorRgb::new(255, 235, 156)),
            text_color: Some(ColorRgb::new(156, 101, 0)),
        };
        state.wb.sheets[0].cond_formats.push(rule_formula.clone());
        state.wb.sheets[0].cond_formats.push(rule_text.clone());

        // Satır bazlı formül değerlendirme kontrolü:
        // Satır 1 (C2=1500 > 1000) -> A2 ve C2 için true!
        assert!(anvilgrid_formula::evaluate_cf_formula_for_cell(&state.wb, 0, &rule_formula, 1, 0));
        assert!(anvilgrid_formula::evaluate_cf_formula_for_cell(&state.wb, 0, &rule_formula, 1, 2));
        // Satır 2 (C3=800 <= 1000) -> false, ama $A3="Ankara" -> true!
        assert!(!anvilgrid_formula::evaluate_cf_formula_for_cell(&state.wb, 0, &rule_formula, 2, 0));
        assert!(anvilgrid_formula::evaluate_cf_formula_for_cell(&state.wb, 0, &rule_text, 2, 1));
        // Satır 5 (C6=2100 > 1000) -> true!
        assert!(anvilgrid_formula::evaluate_cf_formula_for_cell(&state.wb, 0, &rule_formula, 5, 0));

        // Kural Yöneticisi öncelik değiştirme (↑/↓) & modal render
        state.open_cf_manager();
        assert!(state.cf_manager_dialog.open);
        run_frame(&ctx, &mut state, vec![]);
        state.move_cf_rule_down(0);
        assert_eq!(state.wb.sheets[0].cond_formats[0].kind, rule_text.kind);
        state.move_cf_rule_up(1);
        assert_eq!(state.wb.sheets[0].cond_formats[0].kind, rule_formula.kind);
        state.cf_manager_dialog.open = false;

        // XLSX expression export + round-trip doğrulaması
        let tmp_xlsx = std::env::temp_dir().join("anvilgrid_v890_cf_formula_test.xlsx");
        anvilgrid_io::save_workbook(&state.wb, &tmp_xlsx).expect("XLSX kaydı başarılı olmalı");
        {
            let file = std::fs::File::open(&tmp_xlsx).unwrap();
            let mut archive = zip::ZipArchive::new(file).unwrap();
            let mut sheet_xml = String::new();
            std::io::Read::read_to_string(
                &mut archive.by_name("xl/worksheets/sheet1.xml").unwrap(),
                &mut sheet_xml,
            )
            .unwrap();
            assert!(
                sheet_xml.contains("<cfRule type=\"expression\""),
                "OOXML <cfRule type=\"expression\"> yazılmalı"
            );
            assert!(
                sheet_xml.contains("<formula>$C2&gt;1000</formula>"),
                "CF formülü XML içinde olmalı"
            );
        }
        let reloaded = anvilgrid_io::open_workbook(&tmp_xlsx).expect("XLSX geri okunmalı");
        assert!(reloaded.sheets[0].cond_formats.iter().any(|r| {
            matches!(&r.kind, CondFormatKind::Formula(f) if f == "=$C2>1000")
        }));
        let _ = std::fs::remove_file(&tmp_xlsx);

        // 4A. Senaryo Yöneticisi (İyimser / Baz / Kötümser + Göster + Özet Rapor Oluştur)
        let model_idx = state.wb.add_sheet(Some("FinansModel".to_string()));
        state.wb.active_sheet = model_idx;
        state.wb.sheets[model_idx].set_cell_raw(0, 0, CellValue::Text("Parametre".into()), &mut state.wb.string_pool);
        state.wb.sheets[model_idx].set_cell_raw(0, 1, CellValue::Text("Değer".into()), &mut state.wb.string_pool);
        state.wb.sheets[model_idx].set_cell_raw(1, 0, CellValue::Text("Fiyat".into()), &mut state.wb.string_pool);
        state.wb.sheets[model_idx].set_cell_raw(1, 1, CellValue::Int(100), &mut state.wb.string_pool); // B2
        state.wb.sheets[model_idx].set_cell_raw(2, 0, CellValue::Text("Adet".into()), &mut state.wb.string_pool);
        state.wb.sheets[model_idx].set_cell_raw(2, 1, CellValue::Int(10), &mut state.wb.string_pool); // B3
        state.wb.sheets[model_idx].set_cell_raw(3, 0, CellValue::Text("Gelir".into()), &mut state.wb.string_pool);
        state.wb.sheets[model_idx].finalize_dimensions();
        state.selection.set_single(3, 1); // B4 = B2*B3
        state.editing = true;
        state.edit_buffer = "=B2*B3".to_string();
        state.commit_edit();
        assert_eq!(state.wb.sheets[model_idx].get_cell(3, 1, &state.wb.string_pool), CellValue::Int(1000));

        assert!(state.save_scenario("Baz".into(), vec![(1, 1, "100".into()), (2, 1, "10".into())]).is_ok());
        assert!(state.save_scenario("İyimser".into(), vec![(1, 1, "150".into()), (2, 1, "20".into())]).is_ok());
        assert!(state.save_scenario("Kötümser".into(), vec![(1, 1, "80".into()), (2, 1, "5".into())]).is_ok());
        assert_eq!(state.wb.sheets[model_idx].scenarios.len(), 3);

        // "İyimser" uygula -> B4 canlı olarak 3000 olmalı!
        assert!(state.apply_scenario(1).is_ok());
        assert_eq!(state.wb.sheets[model_idx].get_cell(3, 1, &state.wb.string_pool), CellValue::Int(3000));
        // "Baz" uygula -> B4 tekrar 1000!
        assert!(state.apply_scenario(0).is_ok());
        assert_eq!(state.wb.sheets[model_idx].get_cell(3, 1, &state.wb.string_pool), CellValue::Int(1000));

        // Senaryo Özet Raporu oluştur
        state.open_scenario_manager();
        run_frame(&ctx, &mut state, vec![]);
        state.scenario_dialog.open = false;
        let sum_idx = state.create_scenario_summary_sheet(&[(3, 1)]).expect("Senaryo Özeti oluşmalı");
        assert!(state.wb.sheets[sum_idx].name.starts_with("Senaryo Özeti"));
        // Kaynak sayfa değeri korunmuş olmalı (1000)
        assert_eq!(state.wb.sheets[model_idx].get_cell(3, 1, &state.wb.string_pool), CellValue::Int(1000));

        // 4B. Veri Tablosu (1 ve 2 Değişkenli Duyarlılık Matrisi) — orijinal girişler korunmalı!
        state.wb.active_sheet = model_idx;
        state.data_table_dialog.formula_cell = "B4".to_string();
        state.data_table_dialog.row_input_cell = "B2".to_string();
        state.data_table_dialog.row_values_text = "50, 100, 200".to_string();
        state.data_table_dialog.use_two_var = true;
        state.data_table_dialog.col_input_cell = "B3".to_string();
        state.data_table_dialog.col_values_text = "5, 10".to_string();
        state.data_table_dialog.output_start_cell = "D2".to_string();
        state.open_data_table_dialog();
        run_frame(&ctx, &mut state, vec![]);
        state.data_table_dialog.open = false;
        let (rw, cw) = state.execute_data_table().expect("2-değişkenli Veri Tablosu oluşmalı");
        assert_eq!((rw, cw), (3, 2));
        // D2:F5 -> E3 = 50*5=250, F3 = 50*10=500, F5 = 200*10=2000
        assert_eq!(state.wb.sheets[model_idx].get_cell(2, 4, &state.wb.string_pool), CellValue::Int(250));
        assert_eq!(state.wb.sheets[model_idx].get_cell(2, 5, &state.wb.string_pool), CellValue::Int(500));
        assert_eq!(state.wb.sheets[model_idx].get_cell(4, 5, &state.wb.string_pool), CellValue::Int(2000));
        // Orijinal girişler (B2=100, B3=10, B4=1000) geri yüklenmiş olmalı!
        assert_eq!(state.wb.sheets[model_idx].get_cell(1, 1, &state.wb.string_pool), CellValue::Int(100));
        assert_eq!(state.wb.sheets[model_idx].get_cell(2, 1, &state.wb.string_pool), CellValue::Int(10));
        assert_eq!(state.wb.sheets[model_idx].get_cell(3, 1, &state.wb.string_pool), CellValue::Int(1000));

        // 5. Cross-Suite Köprü (bridge_last_table.json + AnvilPress'te Aç)
        let tmp_bridge = std::env::temp_dir().join("anvilgrid_v890_bridge_test.json");
        let snap = state::BridgeTableSnapshot {
            source_path: Some("C:\\demo\\butce.xlsx".to_string()),
            sheet_name: "FinansModel".to_string(),
            range_a1: "A1:B4".to_string(),
            rows: vec![vec!["Fiyat".into(), "100".into()], vec!["Gelir".into(), "1000".into()]],
            updated_at: "unix:1700000000".to_string(),
        };
        state::write_bridge_table_snapshot_to(&tmp_bridge, &snap).expect("Köprü JSON yazılmalı");
        let parsed: state::BridgeTableSnapshot =
            serde_json::from_str(&std::fs::read_to_string(&tmp_bridge).unwrap()).unwrap();
        assert_eq!(parsed, snap);
        let _ = std::fs::remove_file(&tmp_bridge);

        // AnvilPress PDF köprüsü + Print Dialog görsel kenar boşlukları & manuel mm testi
        let tmp_pdf = std::env::temp_dir().join("anvilgrid_v890_margins_test.pdf");
        let tmp_html = std::env::temp_dir().join("anvilgrid_v890_margins_test.html");
        state.wb.sheets[model_idx].page_setup.set_custom_margins_mm(12, 15, 22, 10);
        assert_eq!(state.wb.sheets[model_idx].page_setup.margin_preset, MarginPreset::Custom);
        assert_eq!(
            state.wb.sheets[model_idx].page_setup.effective_margins_mm(),
            (12.0, 15.0, 22.0, 10.0)
        );
        let print_opts = anvilgrid_io::html_export::ExcelPrintOptions {
            custom_margins_mm: Some((12.0, 15.0, 22.0, 10.0)),
            ..Default::default()
        };
        anvilgrid_io::export_excel_print(&state.wb, model_idx, &tmp_html, &print_opts)
            .expect("HTML baskı dışa aktarılmalı");
        let html_str = std::fs::read_to_string(&tmp_html).unwrap();
        assert!(
            html_str.contains("margin: 12.0mm 10.0mm 15.0mm 22.0mm"),
            "Özel 4 yönlü manuel kenar boşluğu CSS @page içine yazılmalı!"
        );
        anvilgrid_io::export_excel_pdf(&state.wb, model_idx, &tmp_pdf, &print_opts)
            .expect("PDF özel kenar boşluklarıyla üretilmeli");
        assert!(state::open_in_anvilpress(&tmp_pdf).is_ok());
        state.last_exported_pdf_path = Some(tmp_pdf.clone());
        state.open_print_dialog();
        run_frame(&ctx, &mut state, vec![]);
        state.print_dialog.open = false;
        let _ = std::fs::remove_file(&tmp_pdf);
        let _ = std::fs::remove_file(&tmp_html);

        // 6. Sorun Bildir / Geri Bildirim (FeedbackModal + saf Markdown & GitHub URL yardımcıları)
        let md = feedback::build_feedback_markdown(
            feedback::FeedbackCategory::Bug,
            "Pivot Grafik güncelleme testi",
            "Türkçe karakterler: ğüşıöçİ",
            true,
            state.theme_mode.label_tr(),
            42.5,
        );
        assert!(md.contains(&format!("AnvilGrid v{}", updater::CURRENT_VERSION)));
        assert!(md.contains("multisampling=0"));
        assert!(md.contains("Hata Bildir"));
        assert!(md.contains("42.5 MB"));
        let gh_url = feedback::build_github_issue_url(
            feedback::FeedbackCategory::Feature,
            "Özel Şablonlar",
            "Detaylı açıklama",
            true,
            state.theme_mode.label_tr(),
            38.0,
        );
        assert!(gh_url.starts_with("https://github.com/mertdmrc8/AnvilGrid/issues/new?title="));
        assert!(gh_url.contains("labels=enhancement"));
        assert!(!gh_url.contains(' '), "URL boşluk içermemeli");
        state.feedback_dialog.open = true;
        run_frame(&ctx, &mut state, vec![]);
        state.feedback_dialog.open = false;

        // 7. Şeritte Elle Yazılabilir Yazı Boyutu (6..=72 + Undo + FontSizeMenu popup)
        state.active_tab = RibbonTab::Home;
        state.selection.set_single(0, 0);
        assert_eq!(state.apply_font_size_text("15"), Some(15));
        assert_eq!(state.active_cell_style().font_size, 15);
        assert_eq!(state.apply_font_size_text("99"), Some(72));
        assert_eq!(state.active_cell_style().font_size, 72);
        assert_eq!(state.apply_font_size_text("3"), Some(6));
        assert_eq!(state.active_cell_style().font_size, 6);
        state.perform_undo();
        assert_eq!(state.active_cell_style().font_size, 72);
        state.active_ribbon_popup = Some(RibbonPopup::FontSizeMenu(Pos2::new(260.0, 100.0)));
        run_frame(&ctx, &mut state, vec![]);
        state.active_ribbon_popup = None;

        // 8. Varsayılan Program Kayıt Planı (HKCU, 7 uzantı, host registry'ye dokunmaz!)
        let entries = settings::default_app_registry_entries(std::path::Path::new(
            r"C:\Program Files\AnvilGrid\AnvilGrid.exe",
        ));
        assert!(entries.iter().any(|(k, _, d)| {
            k == r"HKCU\Software\Classes\AnvilGrid.Spreadsheet\shell\open\command"
                && d.contains("AnvilGrid.exe")
                && d.contains("\"%1\"")
        }));
        assert!(entries.iter().any(|(k, v, d)| {
            k == r"HKCU\Software\RegisteredApplications"
                && v == "AnvilGrid"
                && d == r"Software\AnvilGrid\Capabilities"
        }));
        for ext in [".xlsx", ".xlsm", ".xls", ".xlsb", ".ods", ".csv", ".tsv"] {
            assert!(
                entries.iter().any(|(k, v, _)| {
                    k == &format!(r"HKCU\Software\Classes\{}\OpenWithProgids", ext)
                        && v == "AnvilGrid.Spreadsheet"
                }),
                "{} OpenWithProgids kaydı eksik!",
                ext
            );
            assert!(
                entries.iter().any(|(k, v, d)| {
                    k == r"HKCU\Software\AnvilGrid\Capabilities\FileAssociations"
                        && v == ext
                        && d == "AnvilGrid.Spreadsheet"
                }),
                "{} FileAssociations kaydı eksik!",
                ext
            );
        }

        // 9. Tüm yeni şerit sekmelerinde ve ayarlar sekmesinde sıfır panik + sıfır yasaklı marka dizesi
        for tab in [RibbonTab::Home, RibbonTab::Insert, RibbonTab::Formulas, RibbonTab::Data] {
            state.active_tab = tab;
            run_frame(&ctx, &mut state, vec![]);
        }
        state.settings_open = true;
        state.settings_category = settings::SettingsCategory::General;
        run_frame(&ctx, &mut state, vec![]);
        state.settings_category = settings::SettingsCategory::About;
        run_frame(&ctx, &mut state, vec![]);
        state.settings_open = false;

        let md_low = md.to_lowercase();
        for forbidden in ["anvil office suite", "ms word", "ms excel", "ms office", "tugbay"] {
            assert!(!md_low.contains(forbidden), "Yasaklı marka dizesi bulundu: {}", forbidden);
        }
    }

    #[test]
    fn test_v900_3d_formulas_subtotals_tab_colors_sheet_switcher_and_multiline_formulabar() {
        use anvilgrid_core::{CellValue, ColorRgb, Sheet};

        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);
        theme::apply_excel_theme(&ctx, state.theme_mode);
        assert_eq!(updater::CURRENT_VERSION, "9.5.7");

        // 1. 3B Sayfalar Arası Formüller + Cross-Sheet Formula Tab Picking
        state.wb.sheets[0] = Sheet::new("Ocak");
        state.wb.sheets.push(Sheet::new("Subat"));
        state.wb.sheets.push(Sheet::new("Mart"));
        state.wb.sheets.push(Sheet::new("Ozet"));
        for s in 0..4 {
            state.wb.sheets[s].ensure_dimensions(20, 8);
        }
        state.wb.sheets[0].set_cell_raw(1, 1, CellValue::Int(100), &mut state.wb.string_pool);
        state.wb.sheets[1].set_cell_raw(1, 1, CellValue::Int(250), &mut state.wb.string_pool);
        state.wb.sheets[2].set_cell_raw(1, 1, CellValue::Int(400), &mut state.wb.string_pool);

        // 3B formül yaz ve doğrula (Ozet!A1 = 750)
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 3, 0, 0, "=TOPLA(Ocak:Mart!B2)");
        assert_eq!(state.wb.sheets[3].get_cell(0, 0, &state.wb.string_pool), CellValue::Int(750));

        // Ortadaki sayfa (Subat!B2) değişince 3B formül DAG üzerinden artımlı güncellenmeli
        state.wb.sheets[1].set_cell_raw(1, 1, CellValue::Int(300), &mut state.wb.string_pool);
        anvilgrid_formula::FormulaEngine::recalculate_from(&mut state.wb, 1, 1, 1);
        assert_eq!(state.wb.sheets[3].get_cell(0, 0, &state.wb.string_pool), CellValue::Int(800));

        // Cross-sheet formula tab picking: Ozet!B2'de `=TOPLA(` düzenlerken Mart sekmesine geç → onaylamadan geçmeli!
        state.wb.active_sheet = 3;
        state.selection.set_single(1, 1);
        state.editing = true;
        state.edit_buffer = "=TOPLA(".to_string();
        assert!(state.editing_formula_mode());
        state.switch_sheet_preserving_formula(2); // Mart sekmesine geç
        assert_eq!(state.wb.active_sheet, 2, "Formül modunda hedef sayfaya geçmeli");
        assert!(state.editing_formula_mode(), "Formül modu korunmalı (erken onaylanmamalı!)");
        assert_eq!(state.formula_origin, Some((3, 1, 1)));
        // Mart sayfasında B2 hücresine tıkla → `'Mart'!B2` eklenmeli!
        formula_ui::begin_formula_cell_pick(&mut state, 1, 1, false);
        assert_eq!(state.edit_buffer, "=TOPLA('Mart'!B2");
        state.commit_edit();
        assert_eq!(state.wb.active_sheet, 3, "Onay sonrası kaynak sayfaya (Ozet) dönmeli");
        assert_eq!(state.wb.sheets[3].get_cell(1, 1, &state.wb.string_pool), CellValue::Int(400));

        // 2. Veri Alt Toplam (`Veri → Alt Toplam` modal + canlı SUBTOTAL + Genel Toplam + Kaldır)
        let sub_s = state.wb.add_sheet(Some("BolgeSatis".to_string()));
        state.wb.active_sheet = sub_s;
        state.wb.sheets[sub_s].set_cell_raw(0, 0, CellValue::Text("Bolge".into()), &mut state.wb.string_pool);
        state.wb.sheets[sub_s].set_cell_raw(0, 1, CellValue::Text("Adet".into()), &mut state.wb.string_pool);
        state.wb.sheets[sub_s].set_cell_raw(0, 2, CellValue::Text("Tutar".into()), &mut state.wb.string_pool);
        let sub_rows = [
            ("Marmara", 2i64, 500i64),
            ("Marmara", 3, 700),
            ("Ege", 5, 900),
            ("Ege", 4, 600),
        ];
        for (i, (b, a, t)) in sub_rows.iter().enumerate() {
            state.wb.sheets[sub_s].set_cell_raw(i + 1, 0, CellValue::Text((*b).into()), &mut state.wb.string_pool);
            state.wb.sheets[sub_s].set_cell_raw(i + 1, 1, CellValue::Int(*a), &mut state.wb.string_pool);
            state.wb.sheets[sub_s].set_cell_raw(i + 1, 2, CellValue::Int(*t), &mut state.wb.string_pool);
        }
        state.selection.set_single(0, 0);
        state.open_subtotal_dialog();
        assert!(state.subtotal_dialog.open);
        assert_eq!(state.subtotal_dialog.group_col, 0);
        assert_eq!(state.subtotal_dialog.agg_func_code, 9);
        assert!(state.subtotal_dialog.target_cols[1] && state.subtotal_dialog.target_cols[2]);
        state.active_tab = RibbonTab::Data;
        run_frame(&ctx, &mut state, vec![]);

        let added_sub = state.execute_apply_subtotals().expect("Alt toplam uygulanmalı");
        assert_eq!(added_sub, 3);
        state.subtotal_dialog.open = false;
        // Satır 3: Marmara Toplam (Adet=5, Tutar=1200), kalın stil
        assert_eq!(state.wb.sheets[sub_s].get_cell(3, 0, &state.wb.string_pool), CellValue::Text("Marmara Toplam".into()));
        assert_eq!(state.wb.sheets[sub_s].get_cell(3, 1, &state.wb.string_pool), CellValue::Int(5));
        assert_eq!(state.wb.sheets[sub_s].get_cell(3, 2, &state.wb.string_pool), CellValue::Int(1200));
        let sid_sub = state.wb.sheets[sub_s].get_style_id(3, 0);
        assert!(state.wb.style_table.get(sid_sub).bold, "Alt toplam satırı kalın olmalı");
        // Satır 7: Genel Toplam (Adet=14, Tutar=2700 — iç içe SUBTOTAL çift sayım OLMADAN!)
        assert_eq!(state.wb.sheets[sub_s].get_cell(7, 0, &state.wb.string_pool), CellValue::Text("Genel Toplam".into()));
        assert_eq!(state.wb.sheets[sub_s].get_cell(7, 1, &state.wb.string_pool), CellValue::Int(14));
        assert_eq!(state.wb.sheets[sub_s].get_cell(7, 2, &state.wb.string_pool), CellValue::Int(2700));
        // Alt toplamları kaldır
        let removed_sub = state.execute_remove_subtotals();
        assert_eq!(removed_sub, 3);
        assert_eq!(state.wb.sheets[sub_s].get_cell(4, 2, &state.wb.string_pool), CellValue::Int(600));

        // 3. Sekme Renkleri, Çoğaltma, Gizle/Göster, XLSX Round-Trip & Hızlı Sayfa Seçici (16+ sayfa + Ctrl+Shift+G)
        let tab_rgb = ColorRgb::new(0, 112, 192);
        state.wb.sheets[0].tab_color = Some(tab_rgb);
        let dup_idx = state.wb.duplicate_sheet(0).expect("Sayfa çoğaltılmalı");
        assert_eq!(state.wb.sheets[dup_idx].tab_color, Some(tab_rgb));
        assert!(state.wb.hide_sheet(dup_idx), "Birden fazla görünür sayfa varken gizlenebilmeli");
        assert!(state.wb.sheets[dup_idx].hidden);
        assert_eq!(state.wb.hidden_sheet_indices(), vec![dup_idx]);

        // XLSX kaydet ve yeniden yükle: tab_color + hidden birebir korunmalı!
        let tmp_xlsx = std::env::temp_dir().join("anvilgrid_v900_tabcolor_hidden_test.xlsx");
        anvilgrid_io::xlsx_writer::write_xlsx(&state.wb, &tmp_xlsx).expect("XLSX yazılmalı");
        let reloaded = anvilgrid_io::xlsx_reader::read_xlsx(&tmp_xlsx).expect("XLSX okunmalı");
        assert_eq!(reloaded.sheets[0].tab_color, Some(tab_rgb));
        assert!(reloaded.sheets[dup_idx].hidden);
        let _ = std::fs::remove_file(&tmp_xlsx);

        // Gizli Sayfaları Göster penceresi + unhide
        state.unhide_sheets_modal_open = true;
        run_frame(&ctx, &mut state, vec![]);
        assert!(state.wb.unhide_sheet(dup_idx));
        assert!(!state.wb.sheets[dup_idx].hidden);
        state.unhide_sheets_modal_open = false;

        // 16 sayfalı çalışma kitabında Hızlı Sayfa Seçici (Ctrl+Shift+G) + arama
        for i in 1..=12 {
            let idx = state.wb.add_sheet(Some(format!("Bolge_{:02}", i)));
            if i % 2 == 0 {
                state.wb.sheets[idx].tab_color = Some(ColorRgb::new(33, 150, 83));
            }
        }
        assert!(state.wb.sheets.len() >= 16);
        let ctrl_shift = Modifiers {
            ctrl: true,
            shift: true,
            ..Default::default()
        };
        let _ = run_frame_with_input(
            &ctx,
            &mut state,
            RawInput {
                modifiers: ctrl_shift,
                events: vec![Event::Key {
                    key: egui::Key::G,
                    physical_key: Some(egui::Key::G),
                    pressed: true,
                    repeat: false,
                    modifiers: ctrl_shift,
                }],
                ..Default::default()
            },
        );
        assert!(state.sheet_picker_open, "Ctrl+Shift+G hızlı sayfa seçiciyi açmalı!");
        state.sheet_picker_query = "Bolge_12".to_string();
        run_frame(&ctx, &mut state, vec![]);
        state.sheet_picker_open = false;
        state.sheet_picker_query.clear();

        // 4. Genişletilebilir Çok Satırlı Formül Çubuğu (1 satır ↔ 3 satır) + Tıkla-Kopyala Durum Çubuğu İstatistikleri
        let sub_s = state
            .wb
            .sheets
            .iter()
            .position(|s| s.name == "BolgeSatis")
            .expect("BolgeSatis sayfası bulunmalı");
        state.wb.active_sheet = sub_s;
        state.formula_bar_expanded = false;
        run_frame(&ctx, &mut state, vec![]);
        state.formula_bar_expanded = true;
        state.selection.set_single(5, 2);
        state.formula_bar_focused = true;
        state.edit_buffer = "=EĞER(\n  C2>400;\n  TOPLA(C2:C5);\n  0\n)".to_string();
        run_frame(&ctx, &mut state, vec![]);
        state.commit_edit();
        assert_eq!(state.wb.sheets[sub_s].get_cell(5, 2, &state.wb.string_pool), CellValue::Int(2700));
        state.formula_bar_expanded = false;

        // Çoklu hücre seçimi (C2:C5 = 500, 700, 900, 600) → Toplam=2700, Ort=675, Sayı=4, Min=500, Maks=900
        state.selection.anchor = state::CellCoord { row: 1, col: 2 };
        state.selection.focus = state::CellCoord { row: 4, col: 2 };
        state.stats_dirty = true;
        run_frame(&ctx, &mut state, vec![]);
        assert_eq!(state.cached_stats.count, 4);
        assert_eq!(state.cached_stats.sum, 2700.0);
        assert_eq!(state.cached_stats.average, 675.0);
        assert_eq!(state.cached_stats.min, 500.0);
        assert_eq!(state.cached_stats.max, 900.0);
        assert!(
            state.last_status_bar_bounds.0 <= state.last_status_bar_bounds.1 + 1.0,
            "Durum çubuğu sol metin ve istatistik hapları çakışmamalı: {:?}",
            state.last_status_bar_bounds
        );
        // Tıkla-Kopyala: durum çubuğundaki "Toplam: 2700" hapına gerçek tıklama → panoya kopyalanmalı!
        let stat_pill_pos = Pos2::new(state.last_status_bar_bounds.1 + 16.0, 820.0 - 12.0);
        run_frame(
            &ctx,
            &mut state,
            vec![
                Event::PointerMoved(stat_pill_pos),
                Event::PointerButton {
                    pos: stat_pill_pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        run_frame(
            &ctx,
            &mut state,
            vec![
                Event::PointerMoved(stat_pill_pos),
                Event::PointerButton {
                    pos: stat_pill_pos,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        assert_eq!(
            state.last_copied_stat,
            Some(("Toplam".to_string(), "2700".to_string())),
            "Durum çubuğu istatistik hapına tıklamak değeri panoya kopyalamalı!"
        );
        assert!(state.status_message.contains("2700"));
    }

    #[test]
    fn test_v910_qa_audit_app_g02_to_g23_and_pivot_slicer() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // ==================== G02: Grid Narrow Numeric Overflow Never Clips Minus Sign ====================
        // Sabit 7px/karakter ölçümle: "-1021.90" = 8*7 = 56px, kullanılabilir 38px -> "#####" (asla pozitif kırpma yok!)
        let (disp_neg, over_neg) =
            grid::fit_numeric_cell_for_width("-1.021,90", Some(-1021.9), false, 38.0, |s| {
                s.chars().count() as f32 * 7.0
            });
        assert!(over_neg);
        assert!(disp_neg.chars().all(|c| c == '#') && !disp_neg.is_empty());
        // General formatta ondalık azaltma (eksi işareti korunur!): "-12.3456" (56px) -> 42px => "-12.35" (42px)
        let (disp_gen, over_gen) =
            grid::fit_numeric_cell_for_width("-12.3456", Some(-12.3456), true, 42.0, |s| {
                s.chars().count() as f32 * 7.0
            });
        assert!(!over_gen);
        assert_eq!(disp_gen, "-12.35");

        // ==================== G06: Empty Area Below Active Filter Never Overwrites Hidden Rows ====================
        state.wb.sheets[0] = anvilgrid_core::Sheet::new("FiltreTest");
        state.wb.sheets[0].ensure_dimensions(15, 4);
        state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Kod".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Ad".into()), &mut state.wb.string_pool);
        for r in 1..15 {
            state.wb.sheets[0].set_cell_raw(r, 0, CellValue::Text(format!("K{r}")), &mut state.wb.string_pool);
            state.wb.sheets[0].set_cell_raw(r, 1, CellValue::Text(format!("Satir{r}")), &mut state.wb.string_pool);
        }
        let mut allowed = anvilgrid_core::AHashSet::new();
        allowed.insert("K10".to_string());
        state.wb.set_column_filter(
            0,
            0,
            Some(anvilgrid_core::ColumnFilterRule {
                allowed_values: Some(allowed),
                include_blanks: false,
                condition: None,
            }),
        );
        // Sadece başlık (0) ve fiziksel satır 10 (K10) görünür!
        assert_eq!(state.wb.sheets[0].filter.visible_rows, vec![0, 10]);
        // Filtre altındaki görsel satırlar (vr = 2, 3, 4) ASLA gizli fiziksel satır 2, 3, 4'e veya tekrar 10'a eşlenmemeli!
        assert_eq!(state.wb.sheets[0].visual_to_physical_row(0), 0);
        assert_eq!(state.wb.sheets[0].visual_to_physical_row(1), 10);
        assert_eq!(state.wb.sheets[0].visual_to_physical_row(2), 15);
        assert_eq!(state.wb.sheets[0].visual_to_physical_row(3), 16);
        // Görsel satır 3, sütun 1 (filtre altındaki boş alan) üzerine yaz -> gizli satır 3 (K3) bozulmamalı!
        state.selection.set_single(3, 1);
        state.editing = true;
        state.edit_buffer = "YeniNot".to_string();
        assert!(state.commit_edit());
        assert_eq!(
            state.wb.sheets[0].get_cell(3, 1, &state.wb.string_pool),
            CellValue::Text("Satir3".into()),
            "G06: Filtre altındaki boş alana yazmak gizli satırı asla bozmamalı!"
        );
        assert_eq!(
            state.wb.sheets[0].get_cell(16, 1, &state.wb.string_pool),
            CellValue::Text("YeniNot".into())
        );
        state.wb.clear_all_filters(0);

        // ==================== G04: Sheet Rename + 1-Step Undo ====================
        state.wb.add_sheet(Some("Kontrol".to_string()));
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 1, 0, 0, "=COUNTA(FiltreTest!A2:A15)");
        state.rename_sheet(0, "Aralık Satış").expect("Yeniden adlandırma başarılı olmalı");
        assert_eq!(
            state.wb.sheets[1].formulas.get(&(0, 0)).map(|s| s.as_str()),
            Some("=COUNTA('Aralık Satış'!A2:A15)")
        );
        assert!(state.perform_undo());
        assert_eq!(state.wb.sheets[0].name, "FiltreTest");
        assert_eq!(
            state.wb.sheets[1].formulas.get(&(0, 0)).map(|s| s.as_str()),
            Some("=COUNTA(FiltreTest!A2:A15)")
        );

        // ==================== G07: Goal Seek Dedicated Undo ====================
        state.wb.active_sheet = 1;
        state.wb.sheets[1].set_cell_raw(1, 5, CellValue::Int(999), &mut state.wb.string_pool); // F2
        state.wb.sheets[1].set_cell_raw(2, 1, CellValue::Int(10), &mut state.wb.string_pool);  // B3
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 1, 2, 2, "=B3*5");   // C3 = 50
        // Önce F2'yi undo kaydıyla değiştir
        state.wb.set_cell_with_undo(1, 1, 5, CellValue::Int(777));
        let old_b3 = state.wb.sheets[1].get_cell(2, 1, &state.wb.string_pool);
        let (sol, _) = anvilgrid_formula::goal_seek(&mut state.wb, 1, 2, 2, 100.0, 2, 1).unwrap();
        assert!((sol - 20.0).abs() < 1e-6);
        state.apply_goal_seek_solution_with_undo(1, 2, 1, old_b3, sol);
        assert_eq!(state.wb.sheets[1].columns[1].get_numeric(2), Some(20.0));
        // 1 Ctrl+Z sadece Goal Seek'i geri almalı, F2 = 777 korunmalı!
        assert!(state.perform_undo());
        assert_eq!(state.wb.sheets[1].columns[1].get_numeric(2), Some(10.0));
        assert_eq!(state.wb.sheets[1].get_cell(1, 5, &state.wb.string_pool), CellValue::Int(777));

        // ==================== G08 & G14: Validation Stay-on-Invalid & Paste Special Validation ====================
        state.wb.sheets[1].validations.push(anvilgrid_core::DataValidation {
            r0: 1,
            c0: 4,
            r1: 1,
            c1: 4,
            kind: anvilgrid_core::ValidationKind::NumberRange {
                min: 0.0,
                max: 100_000.0,
            },
        });
        state.wb.sheets[1].set_cell_raw(1, 4, CellValue::Int(500), &mut state.wb.string_pool); // E2 = 500
        state.selection.set_single(1, 4);
        state.formula_bar_focused = true;
        state.edit_buffer = "250000".to_string();
        assert!(!state.commit_edit(), "G08: Geçersiz değer commit_edit() == false döndürmeli");
        assert_eq!(state.wb.sheets[1].get_cell(1, 4, &state.wb.string_pool), CellValue::Int(500));
        assert!(
            state.status_message.contains("E2 için 0 ile 100.000 arasında bir sayı girin"),
            "G08 mesajı: {}",
            state.status_message
        );
        // Sonraki geçerli girişte hata mesajı temizlenmeli
        state.formula_bar_focused = true;
        state.edit_buffer = "1200".to_string();
        assert!(state.commit_edit());
        assert_eq!(state.status_message, "Hazır");
        assert_eq!(state.wb.sheets[1].get_cell(1, 4, &state.wb.string_pool), CellValue::Int(1200));

        // G14: Paste Special ValuesOnly geçersiz değeri doğrulanmış E2'ye yazmamalı!
        state.wb.sheets[1].set_cell_raw(5, 4, CellValue::Int(999_999), &mut state.wb.string_pool);
        state.selection.set_single(5, 4);
        state.copy_selection_to_clipboard();
        state.selection.set_single(1, 4);
        state.paste_special(state::PasteSpecialMode::ValuesOnly, false);
        assert_eq!(
            state.wb.sheets[1].get_cell(1, 4, &state.wb.string_pool),
            CellValue::Int(1200),
            "G14: Özel Yapıştır geçersiz değeri E2'ye yazmamalı!"
        );

        // ==================== G09: Structural Undo for DeleteCol & InsertCol ====================
        let col_idx = state.wb.add_sheet(Some("SutunUndo".to_string()));
        state.wb.active_sheet = col_idx;
        state.wb.sheets[col_idx].set_cell_raw(0, 0, CellValue::Text("A".into()), &mut state.wb.string_pool);
        state.wb.sheets[col_idx].set_cell_raw(0, 1, CellValue::Text("Silinecek".into()), &mut state.wb.string_pool);
        state.wb.sheets[col_idx].set_cell_raw(1, 1, CellValue::Int(42), &mut state.wb.string_pool);
        state.wb.sheets[col_idx].set_cell_raw(0, 2, CellValue::Text("C".into()), &mut state.wb.string_pool);
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, col_idx, 1, 2, "=B2*2");
        let cols_before = state.wb.sheets[col_idx].col_count();
        assert_eq!(state.delete_cols_range(1, 1), 1);
        assert_eq!(state.wb.sheets[col_idx].col_count(), cols_before - 1);
        assert!(state.perform_undo(), "G09: Sütun silme Ctrl+Z ile geri alınmalı!");
        assert_eq!(state.wb.sheets[col_idx].col_count(), cols_before);
        assert_eq!(state.wb.sheets[col_idx].get_cell(1, 1, &state.wb.string_pool), CellValue::Int(42));
        assert_eq!(
            state.wb.sheets[col_idx].formulas.get(&(1, 2)).map(|s| s.as_str()),
            Some("=B2*2")
        );
        assert_eq!(state.wb.sheets[col_idx].get_cell(1, 2, &state.wb.string_pool), CellValue::Int(84));

        // ==================== G10: Cut & Paste Formula Redirect + 1-Step Undo ====================
        state.wb.sheets[col_idx].set_cell_raw(3, 1, CellValue::Int(12), &mut state.wb.string_pool); // B4
        state.wb.sheets[col_idx].set_cell_raw(3, 2, CellValue::Int(52), &mut state.wb.string_pool); // C4
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, col_idx, 3, 3, "=B4*C4"); // D4 = 624
        state.move_cell_block((3, 3, 1, 1), 3, 6); // B4 -> G4
        assert_eq!(
            state.wb.sheets[col_idx].formulas.get(&(3, 3)).map(|s| s.as_str()),
            Some("=G4*C4")
        );
        assert_eq!(state.wb.sheets[col_idx].get_cell(3, 3, &state.wb.string_pool), CellValue::Int(624));
        assert!(state.perform_undo());
        assert_eq!(state.wb.sheets[col_idx].get_cell(3, 1, &state.wb.string_pool), CellValue::Int(12));
        assert_eq!(
            state.wb.sheets[col_idx].formulas.get(&(3, 3)).map(|s| s.as_str()),
            Some("=B4*C4")
        );

        // ==================== G17 & G18: Remove Duplicates Ignores Empty Rows & Remaps Formulas ====================
        let dup_idx = state.wb.add_sheet(Some("Tekrar".to_string()));
        state.wb.active_sheet = dup_idx;
        state.wb.sheets[dup_idx].set_cell_raw(0, 0, CellValue::Text("Kod".into()), &mut state.wb.string_pool);
        state.wb.sheets[dup_idx].set_cell_raw(0, 1, CellValue::Text("Fiyat".into()), &mut state.wb.string_pool);
        state.wb.sheets[dup_idx].set_cell_raw(0, 2, CellValue::Text("KDVli".into()), &mut state.wb.string_pool);
        state.wb.sheets[dup_idx].set_cell_raw(1, 0, CellValue::Text("U1".into()), &mut state.wb.string_pool);
        state.wb.sheets[dup_idx].set_cell_raw(1, 1, CellValue::Int(100), &mut state.wb.string_pool);
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, dup_idx, 1, 2, "=B2*2");
        // Satır 2: U1 tekrarı!
        state.wb.sheets[dup_idx].set_cell_raw(2, 0, CellValue::Text("U1".into()), &mut state.wb.string_pool);
        state.wb.sheets[dup_idx].set_cell_raw(2, 1, CellValue::Int(100), &mut state.wb.string_pool);
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, dup_idx, 2, 2, "=B3*2");
        // Satır 3: U2 (hayatta kalacak -> yeni satır 2 olacak, formülü =B3*2 olmalı ve 500 hesaplamalı!)
        state.wb.sheets[dup_idx].set_cell_raw(3, 0, CellValue::Text("U2".into()), &mut state.wb.string_pool);
        state.wb.sheets[dup_idx].set_cell_raw(3, 1, CellValue::Int(250), &mut state.wb.string_pool);
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, dup_idx, 3, 2, "=B4*2");
        // Satır 4..100 tamamen boş -> ASLA tekrar sayılmamalı!
        let (total_non_empty, removed, kept) = state.execute_remove_duplicates(dup_idx, &[0], true);
        assert_eq!((total_non_empty, removed, kept), (3, 1, 2));
        assert!(state.status_message.contains("3 dolu kayıttan 1 tekrar kaldırıldı. 2 kayıt kaldı."));
        assert_eq!(
            state.wb.sheets[dup_idx].formulas.get(&(2, 2)).map(|s| s.as_str()),
            Some("=B3*2")
        );
        assert_eq!(state.wb.sheets[dup_idx].get_cell(2, 2, &state.wb.string_pool), CellValue::Int(500));

        // ==================== G19: Quick Sort Reversible Undo ====================
        state.wb.sort_sheet(dup_idx, 1, false); // Z->A: 250 önce, 100 sonra
        assert_eq!(state.wb.sheets[dup_idx].get_cell(1, 1, &state.wb.string_pool), CellValue::Int(250));
        assert!(state.perform_undo(), "G19: Hızlı sıralama 1 Ctrl+Z ile geri alınmalı!");
        assert_eq!(state.wb.sheets[dup_idx].get_cell(1, 1, &state.wb.string_pool), CellValue::Int(100));

        // ==================== G16: Live Formulas in Scenario Summary ====================
        state.save_scenario("Yuksek".to_string(), vec![(1, 1, "300".to_string())]).unwrap();
        let sum_idx = state.create_scenario_summary_sheet(&[(1, 2)]).unwrap();
        // Satır 0 başlıkta kaynak sayfa adı bulunmalı
        let hdr0 = state.wb.sheets[sum_idx].get_cell(0, 0, &state.wb.string_pool);
        if let CellValue::Text(s) = hdr0 {
            assert!(s.contains("Tekrar"));
        } else {
            panic!("Senaryo özet başlığı metin olmalı");
        }
        // "Güncel Değer" sütunu (sütun 1, satır 3) CANLI formül içermeli!
        let live_f = state.wb.sheets[sum_idx].formulas.get(&(3, 1)).cloned().unwrap_or_default();
        assert_eq!(live_f, "=Tekrar!B2");
        assert_eq!(state.wb.sheets[sum_idx].get_cell(3, 1, &state.wb.string_pool), CellValue::Int(100));

        // ==================== G21: Error Check Horizontal Scroll ====================
        state.scroll_x = 0.0;
        state.ensure_cell_visible(1, 13); // N2
        assert!(state.scroll_x > 0.0, "G21: N2 sütunu için yatay scroll_x > 0 olmalı!");

        // ==================== G23: Name Manager Validation & Turkish 0,20 ====================
        assert_eq!(
            state::validate_and_normalize_defined_name("KDV_ORANI", "0,20"),
            Ok(("KDV_ORANI".to_string(), "0.20".to_string()))
        );
        assert!(state::validate_and_normalize_defined_name("", "0,20").is_err());
        assert!(state::validate_and_normalize_defined_name("KDV", "SUM(").is_err());

        // ==================== G12: Watch Window Shift & Clear on New Workbook ====================
        state.wb.active_sheet = dup_idx;
        state.watch_cells = vec![state::WatchEntry::new(dup_idx, 5, 2)];
        state.insert_rows_at(2, 2);
        assert_eq!(state.watch_cells, vec![state::WatchEntry::new(dup_idx, 7, 2)]);
        state.reset_to_new_workbook();
        assert!(state.watch_cells.is_empty(), "G12: Yeni kitapta İzleme Penceresi temizlenmeli!");

        // ==================== Item 8: Pivot Average Empty "—", Descriptive Title, Open-Canvas Slicer ====================
        state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Bolge".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Ay".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(0, 2, CellValue::Text("Satis".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("Ege".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(1, 1, CellValue::Text("Ocak".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(1, 2, CellValue::Float(100.0), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(2, 0, CellValue::Text("Marmara".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(2, 1, CellValue::Text("Subat".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(2, 2, CellValue::Float(200.0), &mut state.wb.string_pool);
        let pspec = anvilgrid_core::PivotSpec {
            source_sheet: 0,
            row_col: 0,
            col_col: Some(1),
            val_col: 2,
            agg: anvilgrid_core::PivotAgg::Average,
            has_header: true,
        };
        let p_idx = anvilgrid_core::create_pivot_sheet(&mut state.wb, &pspec).unwrap();
        // Ege x Subat kesişimi boş -> Ortalama modunda "—" olmalı!
        assert_eq!(
            state.wb.sheets[p_idx].get_cell(1, 2, &state.wb.string_pool),
            CellValue::Text("—".into())
        );
        state.active_pivot = Some(state::ActivePivotConfig {
            target_sheet: p_idx,
            spec: pspec,
            filter_col: None,
            filter_value: None,
        });
        let ch_idx = state.add_pivot_chart(anvilgrid_core::ChartKind::Bar).unwrap();
        assert_eq!(state.wb.sheets[p_idx].charts[ch_idx].title, "Bolge bazında Satis");
        let chart_layout = state.floating_chart_layouts.get(&(p_idx, ch_idx)).copied().unwrap();
        let sl_idx = state.add_slicer_for_col(0);
        let slicer = &state.wb.sheets[p_idx].slicers[sl_idx];
        assert!(
            slicer.x >= chart_layout.0 + chart_layout.2,
            "Dilimleyici grafiğin üstüne binmemeli: slicer.x={} chart_right={}",
            slicer.x,
            chart_layout.0 + chart_layout.2
        );
    }

    #[test]
    fn test_v920_p2_audit_closure_ctrl_x_overflow_precision_root_cause_and_watch_labels() {
        assert_eq!(updater::CURRENT_VERSION, "9.5.7");
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // 1. Ctrl+X / egui::Event::Cut güvenilirliği + marching-ants + kes-taşı + formül yönlendirme
        state.wb.sheets[0].set_cell_raw(3, 1, CellValue::Int(12), &mut state.wb.string_pool); // B4
        state.wb.sheets[0].set_cell_raw(3, 2, CellValue::Int(52), &mut state.wb.string_pool); // C4
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 3, 3, "=B4*C4"); // D4 = 624
        state.selection.set_single(3, 1); // B4
        state.sync_formula_bar_from_selection();
        run_frame(&ctx, &mut state, vec![]);

        // Fiziksel Windows/egui-winit Event::Cut olayı gönder
        run_frame(&ctx, &mut state, vec![Event::Cut]);
        assert_eq!(
            state.cut_source_range,
            Some((0, 3, 3, 1, 1)),
            "Event::Cut seçili B4 hücresini cut_source_range olarak işaretlemeli!"
        );
        assert!(
            state.status_message.contains("Kesildi (B4:B4)"),
            "Event::Cut durum mesajı 'Kesildi (B4:B4)' içermeli, gelen: {}",
            state.status_message
        );
        // Kesikli çerçeveyi çiz
        run_frame(&ctx, &mut state, vec![]);

        // Hedef G4'e git ve Event::Paste ile yapıştır -> taşıma + formül yönlendirme!
        state.selection.set_single(3, 6); // G4
        run_frame(&ctx, &mut state, vec![Event::Paste("12".to_string())]);
        assert!(state.cut_source_range.is_none(), "Yapıştırma sonrası cut_source_range temizlenmeli");
        assert_eq!(state.wb.sheets[0].get_cell(3, 1, &state.wb.string_pool), CellValue::Empty);
        assert_eq!(state.wb.sheets[0].get_cell(3, 6, &state.wb.string_pool), CellValue::Int(12));
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(3, 3)).map(|s| s.as_str()),
            Some("=G4*C4"),
            "Event::Cut + Paste formülü =G4*C4 olarak yönlendirmeli!"
        );
        assert_eq!(state.wb.sheets[0].get_cell(3, 3, &state.wb.string_pool), CellValue::Int(624));

        // 2. Dar Şerit "Daha Fazla »" Taşma Menüsü + BorderMenu x=305 koruması
        let run_sized = |ctx: &egui::Context, state: &mut AppState, w: f32, events: Vec<Event>| {
            let mut input = RawInput {
                events,
                ..Default::default()
            };
            input.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, 820.0)));
            let _ = ctx.run(input, |c| {
                ribbon::draw_top_chrome(c, state);
                status_bar::draw_bottom_bars(c, state);
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(c, |ui| {
                        draw_central_grid_or_split(ui, state);
                    });
                ribbon::draw_ribbon_popups(c, state);
                dialogs::draw_dialogs(c, state);
            });
        };

        // 1360px dar pencerede taşan gruplar "Daha Fazla »" menüsünde toplanmalı
        state.active_tab = RibbonTab::Home;
        state.active_ribbon_popup = None;
        run_sized(&ctx, &mut state, 1360.0, vec![]);
        assert!(
            state.ribbon_overflow_home_start < 7,
            "1360px genişlikte taşma menüsü etkinleşmeli!"
        );
        let ov_rect = state
            .last_ribbon_overflow_rect
            .expect("1360px genişlikte Daha Fazla » düğme dikdörtgeni kayıtlı olmalı!");
        // Düğmeye gerçek tıklama ile RibbonPopup::RibbonOverflow açılmalı
        let ov_pt = ov_rect.center();
        run_sized(
            &ctx,
            &mut state,
            1360.0,
            vec![
                Event::PointerMoved(ov_pt),
                Event::PointerButton {
                    pos: ov_pt,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        run_sized(
            &ctx,
            &mut state,
            1360.0,
            vec![Event::PointerButton {
                pos: ov_pt,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(
            matches!(state.active_ribbon_popup, Some(RibbonPopup::RibbonOverflow(_))),
            "Daha Fazla » düğmesine tıklanınca RibbonPopup::RibbonOverflow açılmalı!"
        );
        run_sized(&ctx, &mut state, 1360.0, vec![]);
        state.active_ribbon_popup = None;

        // BorderMenu hala TAM x=305, y=88 konumunda açılmalı!
        let b_pt = Pos2::new(305.0, 88.0);
        run_sized(
            &ctx,
            &mut state,
            1360.0,
            vec![
                Event::PointerMoved(b_pt),
                Event::PointerButton {
                    pos: b_pt,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        run_sized(
            &ctx,
            &mut state,
            1360.0,
            vec![Event::PointerButton {
                pos: b_pt,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(
            matches!(state.active_ribbon_popup, Some(RibbonPopup::BorderMenu(_))),
            "BorderMenu x=305 konumunda açılmaya devam etmeli!"
        );
        state.active_ribbon_popup = None;

        // 1680px geniş pencerede 7 grubun tamamı sığmalı (overflow olmamalı)
        run_sized(&ctx, &mut state, 1680.0, vec![]);
        assert_eq!(state.ribbon_overflow_home_start, 7);
        assert!(state.last_ribbon_overflow_rect.is_none());

        // 3. Formülü Değerlendir: Uzun satır kaydırmalı formül + Hücre biçimi / Tam hassasiyet geçişi
        state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Float(937.7249999999999), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(0, 1, CellValue::Float(1.0), &mut state.wb.string_pool);
        anvilgrid_formula::FormulaEngine::set_formula_cell(
            &mut state.wb,
            0,
            0,
            2,
            "=A1*B1+0+0+0+0+0+0+0+0+0+0",
        );
        state.wb.apply_style_to_range(0, 0, 0, 2, 2, |st| {
            st.num_fmt = anvilgrid_core::NumberFormat::Decimal2;
        });
        state.selection.set_single(0, 2); // C1
        state.open_formula_eval_dialog();
        assert!(!state.formula_eval_dialog.full_precision);
        let tr_fmt = state.formula_eval_dialog.trace.as_ref().unwrap().clone();
        assert_eq!(
            tr_fmt.final_result, "937,73",
            "Hücre biçimi modunda 2 ondalık biçimli sonuç gösterilmeli!"
        );
        run_frame(&ctx, &mut state, vec![]);

        // Tam hassasiyet moduna geç
        state.set_formula_eval_precision(true);
        let tr_full = state.formula_eval_dialog.trace.as_ref().unwrap().clone();
        assert!(
            tr_full.final_result.contains("937.7249999999999"),
            "Tam hassasiyet modunda 15–17 basamaklı değer gösterilmeli, gelen: {}",
            tr_full.final_result
        );
        assert!(
            tr_full.refs.iter().any(|r| r.value_display.contains("937.7249999999999")),
            "Tam hassasiyet modunda referans değerleri de tam hassasiyet göstermeli!"
        );
        run_frame(&ctx, &mut state, vec![]);
        state.formula_eval_dialog.open = false;

        // 4. Formül Hata Denetimi: Taranan hata türleri + Kök neden gruplama + Toplam dışı bitişik sayısal uyarı + Manual F9 rozeti
        for err_ty in ["#DIV/0!", "#REF!", "#NAME?", "#VALUE!", "#N/A", "#NUM!", "#SPILL!"] {
            assert!(
                anvilgrid_formula::AUDITED_ERROR_TYPES.contains(&err_ty),
                "Eksik taranan hata türü: {}",
                err_ty
            );
        }
        let h_idx = state.wb.add_sheet(Some("Hareket".to_string()));
        let o_idx = state.wb.add_sheet(Some("Ozet".to_string()));
        // Kök neden: Hareket!E2 = 100/0 -> #DIV/0!, etkilenenler: Hareket!F2 ve Ozet!B2
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, h_idx, 1, 4, "=100/0");
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, h_idx, 1, 5, "=E2*2");
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, o_idx, 1, 1, "=Hareket!F2+10");
        // Bitişik unutulmuş sayısal hücreler: Hareket!L2:L5 toplanmış, Hareket!L6=450 dışarıda kalmış!
        for r in 1..=4 {
            state.wb.sheets[h_idx].set_cell_raw(r, 11, CellValue::Int(100), &mut state.wb.string_pool);
        }
        state.wb.sheets[h_idx].set_cell_raw(5, 11, CellValue::Int(450), &mut state.wb.string_pool); // L6
        anvilgrid_formula::FormulaEngine::set_formula_cell(
            &mut state.wb,
            o_idx,
            9,
            1,
            "=SUM(Hareket!L2:L5)",
        );
        // Yatay unutulmuş sayısal hücre: Ozet!A10:B10 toplanmış, C10=99 dışarıda kalmış!
        state.wb.sheets[o_idx].set_cell_raw(9, 0, CellValue::Int(10), &mut state.wb.string_pool);
        state.wb.sheets[o_idx].set_cell_raw(9, 2, CellValue::Int(99), &mut state.wb.string_pool);
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, o_idx, 9, 3, "=SUM(A10:B10)");

        state.wb.active_sheet = o_idx;
        state.open_error_audit();
        assert_eq!(
            state.error_audit_dialog.root_groups.len(),
            1,
            "3 bağlantılı hata tek bir Hareket!E2 kök nedeni altında gruplanmalı!"
        );
        let grp = &state.error_audit_dialog.root_groups[0];
        assert_eq!(grp.root_sheet_name, "Hareket");
        assert_eq!((grp.root_row, grp.root_col), (1, 4)); // E2
        assert_eq!(grp.error_code, "#DIV/0!");
        assert_eq!(grp.error_desc_tr, "Sıfıra bölme");
        assert_eq!(
            grp.affected_cells.len(),
            2,
            "Hareket!F2 ve Ozet!B2 etkilenen alt hücreler listesinde olmalı!"
        );
        assert!(
            state.error_audit_dialog.omitted_sum_warnings.iter().any(|w| {
                w.target_sheet_name == "Hareket" && w.omitted_row == 5 && w.omitted_col == 11 && w.direction == "aşağıda"
            }),
            "Hareket!L6 bitişik unutulmuş sayısal satır uyarısı üretilmeli!"
        );
        assert!(
            state.error_audit_dialog.omitted_sum_warnings.iter().any(|w| {
                w.target_sheet_name == "Ozet" && w.omitted_row == 9 && w.omitted_col == 2 && w.direction == "sağda"
            }),
            "Ozet!C10 bitişik unutulmuş sağ sayısal hücre uyarısı üretilmeli!"
        );
        run_frame(&ctx, &mut state, vec![]);
        state.error_audit_dialog.open = false;

        // Manual hesaplama modu -> needs_recalc bayrağı + kehribar F9 rozeti + F9 ile temizleme
        state.settings.calc_mode = persistence::CalcMode::Manual;
        state.wb.active_sheet = h_idx;
        state.selection.set_single(1, 11);
        state.editing = true;
        state.edit_buffer = "250".to_string();
        assert!(state.commit_edit());
        assert!(state.needs_recalc, "El İle modda hücre düzenleyince needs_recalc=true olmalı!");
        run_frame(&ctx, &mut state, vec![]); // Kehribar "Yeniden hesaplanmalı (F9)" rozetini çiz
        run_frame(
            &ctx,
            &mut state,
            vec![Event::Key {
                key: egui::Key::F9,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(!state.needs_recalc, "F9 sonrası needs_recalc=false olmalı!");
        state.settings.calc_mode = persistence::CalcMode::Automatic;

        // 5. İzleme Penceresi satır içi özel düzenlenebilir etiketler
        state.watch_cells.clear();
        state.wb.active_sheet = o_idx;
        state.selection.set_single(9, 1); // Ozet!B10
        state.add_active_cell_to_watch();
        state.set_watch_label(0, "Toplam Bakiye");
        state.selection.set_single(1, 1); // Ozet!B2
        state.add_active_cell_to_watch();
        state.set_watch_label(1, "Açık Fiş");
        assert_eq!(state.watch_cells[0].label, "Toplam Bakiye");
        assert_eq!(state.watch_cells[1].label, "Açık Fiş");
        // Satır eklenince satır indeksi kayarken özel etiket korunmalı!
        state.insert_rows_at(0, 1);
        assert_eq!(state.watch_cells[0].row, 10);
        assert_eq!(state.watch_cells[0].label, "Toplam Bakiye");
        assert_eq!(state.watch_cells[1].row, 2);
        assert_eq!(state.watch_cells[1].label, "Açık Fiş");
        run_frame(&ctx, &mut state, vec![]);
        state.watch_window_open = false;

        // 6. Erişilebilir Koşullu Biçimlendirme İpucu + Veri Doğrulama Esc ile temiz geri alma
        state.wb.active_sheet = 0;
        state.wb.sheets[0].set_cell_raw(1, 1, CellValue::Float(1200.0), &mut state.wb.string_pool); // B2
        state.wb.sheets[0].cond_formats.push(anvilgrid_core::CondFormatRule {
            r0: 1,
            c0: 1,
            r1: 1,
            c1: 1,
            kind: anvilgrid_core::CondFormatKind::GreaterThan(500.0),
            fill_color: Some(ColorRgb::new(198, 239, 206)),
            text_color: Some(ColorRgb::new(0, 97, 0)),
        });
        state.selection.set_single(1, 1);
        let cf_desc = state
            .active_cell_cf_description()
            .expect("Aktif koşullu biçimlendirme kuralı erişilebilir açıklama üretmeli!");
        assert!(
            cf_desc.contains("Koşullu Biçim") && cf_desc.contains("500"),
            "CF açıklaması kural bilgisini içermeli, gelen: {}",
            cf_desc
        );
        // Hücre üzerine fare ile gelince hover ipucu da dolmalı
        run_frame(&ctx, &mut state, vec![]);
        if let Some(cr) = state.last_cells_rect {
            let b2_pt = Pos2::new(
                cr.min.x + state.wb.sheets[0].col_width(0) + 20.0,
                cr.min.y + 22.0 + 10.0,
            );
            run_frame(&ctx, &mut state, vec![Event::PointerMoved(b2_pt)]);
            assert!(
                state
                    .last_hovered_cf_hint
                    .as_deref()
                    .map(|s| s.contains("500"))
                    .unwrap_or(false),
                "Hover ipucu aktif CF kuralını göstermeli, gelen: {:?}",
                state.last_hovered_cf_hint
            );
        }

        // Veri Doğrulama hatası sonrası Esc temizce durumu ve hücreyi eski haline döndürmeli
        state.wb.sheets[0].set_cell_raw(1, 2, CellValue::Int(50), &mut state.wb.string_pool); // C2
        state.wb.sheets[0].validations.push(anvilgrid_core::DataValidation {
            r0: 1,
            c0: 2,
            r1: 1,
            c1: 2,
            kind: anvilgrid_core::ValidationKind::NumberRange { min: 1.0, max: 100.0 },
        });
        state.selection.set_single(1, 2);
        state.editing = true;
        state.edit_buffer = "999".to_string();
        assert!(!state.commit_edit(), "Geçersiz 999 değeri reddedilmeli!");
        assert!(state.last_validation_error);
        assert_eq!(state.wb.sheets[0].columns[2].get_numeric(1), Some(50.0));
        // Esc basınca doğrulama hata durumu temizce sıfırlanmalı
        run_frame(
            &ctx,
            &mut state,
            vec![Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(!state.last_validation_error, "Esc doğrulama hata bayrağını temizlemeli!");
        assert_eq!(state.status_message, "Hazır");
        assert_eq!(state.edit_buffer, "50");
    }

    #[test]
    fn test_v921_round5_audit_all_12_fixes() {
        use anvilgrid_core::{
            AHashSet, CellStyle, CellValue, ColumnFilterRule, DataValidation, Sheet, TableSpec,
            ValidationKind,
        };
        use anvilgrid_formula::FormulaEngine;
        use egui::{Event, Modifiers, Pos2};

        assert_eq!(updater::CURRENT_VERSION, "9.5.7");
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);
        theme::apply_excel_theme(&ctx, state.theme_mode);

        // === FIX 1: Volatile INDIRECT/OFFSET Two-Pass Evaluation Order ===
        state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Int(10), &mut state.wb.string_pool); // A1 = 10
        FormulaEngine::set_formula_cell(&mut state.wb, 0, 0, 1, "=A1*2"); // B1 = 20
        FormulaEngine::set_formula_cell(&mut state.wb, 0, 0, 2, "=INDIRECT(\"B1\")+5"); // C1 = 25
        FormulaEngine::set_formula_cell(&mut state.wb, 0, 0, 3, "=C1*10"); // D1 = 250 (transitive dep of volatile)
        assert_eq!(state.wb.sheets[0].get_cell(0, 2, &state.wb.string_pool), CellValue::Int(25));
        assert_eq!(state.wb.sheets[0].get_cell(0, 3, &state.wb.string_pool), CellValue::Int(250));
        // Update A1 -> 20: B1 must evaluate FIRST (=40), then INDIRECT C1 (=45), then D1 (=450)!
        state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Int(20), &mut state.wb.string_pool);
        FormulaEngine::recalculate_from(&mut state.wb, 0, 0, 0);
        assert_eq!(
            state.wb.sheets[0].get_cell(0, 1, &state.wb.string_pool),
            CellValue::Int(40)
        );
        assert_eq!(
            state.wb.sheets[0].get_cell(0, 2, &state.wb.string_pool),
            CellValue::Int(45),
            "Volatile INDIRECT('B1')+5 must evaluate AFTER B1=A1*2!"
        );
        assert_eq!(
            state.wb.sheets[0].get_cell(0, 3, &state.wb.string_pool),
            CellValue::Int(450),
            "Transitive dependent of volatile formula must evaluate after INDIRECT!"
        );
        // Also verify full recalculate_all determinism
        state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Int(30), &mut state.wb.string_pool);
        FormulaEngine::recalculate_all(&mut state.wb);
        assert_eq!(state.wb.sheets[0].get_cell(0, 2, &state.wb.string_pool), CellValue::Int(65));

        // === FIX 2: Dynamic Array Spill Cleanup on Row Insert, Sort & Undo ===
        state.reset_to_new_workbook();
        state.selection.set_single(0, 0);
        state.editing = true;
        state.edit_buffer = "=SEQUENCE(3)".to_string();
        assert!(state.commit_edit());
        assert_eq!(state.wb.sheets[0].get_cell(0, 0, &state.wb.string_pool), CellValue::Int(1));
        assert_eq!(state.wb.sheets[0].get_cell(1, 0, &state.wb.string_pool), CellValue::Int(2));
        assert_eq!(state.wb.sheets[0].get_cell(2, 0, &state.wb.string_pool), CellValue::Int(3));
        // Insert row inside spill region (row 1): must clear spills first -> NO false #SPILL!
        state.insert_rows_at(1, 1);
        assert_eq!(state.wb.sheets[0].get_cell(0, 0, &state.wb.string_pool), CellValue::Int(1));
        assert_eq!(state.wb.sheets[0].get_cell(1, 0, &state.wb.string_pool), CellValue::Int(2));
        assert_eq!(state.wb.sheets[0].get_cell(2, 0, &state.wb.string_pool), CellValue::Int(3));
        // Undo row insert -> still cleanly 1, 2, 3 with NO #SPILL!
        assert!(state.perform_undo());
        assert_eq!(state.wb.sheets[0].get_cell(0, 0, &state.wb.string_pool), CellValue::Int(1));
        assert_eq!(state.wb.sheets[0].get_cell(1, 0, &state.wb.string_pool), CellValue::Int(2));
        assert_eq!(state.wb.sheets[0].get_cell(2, 0, &state.wb.string_pool), CellValue::Int(3));
        // Undo creating the ONLY spill formula -> spilled cells A2 & A3 must be cleanly cleared!
        assert!(state.perform_undo());
        assert_eq!(state.wb.sheets[0].get_cell(0, 0, &state.wb.string_pool), CellValue::Empty);
        assert_eq!(state.wb.sheets[0].get_cell(1, 0, &state.wb.string_pool), CellValue::Empty);
        assert_eq!(state.wb.sheets[0].get_cell(2, 0, &state.wb.string_pool), CellValue::Empty);
        assert!(state.wb.sheets[0].spill_ranges.is_empty());

        // === FIX 3: XLSX Table AutoFilter Round-Trip ===
        state.reset_to_new_workbook();
        let sh = &mut state.wb.sheets[0];
        sh.set_cell_raw(0, 1, CellValue::Text("Sehir".into()), &mut state.wb.string_pool);
        sh.set_cell_raw(0, 2, CellValue::Text("Tutar".into()), &mut state.wb.string_pool);
        sh.set_cell_raw(1, 1, CellValue::Text("Ankara".into()), &mut state.wb.string_pool);
        sh.set_cell_raw(1, 2, CellValue::Int(100), &mut state.wb.string_pool);
        sh.set_cell_raw(2, 1, CellValue::Text("Izmir".into()), &mut state.wb.string_pool);
        sh.set_cell_raw(2, 2, CellValue::Int(200), &mut state.wb.string_pool);
        sh.set_cell_raw(3, 1, CellValue::Text("Ankara".into()), &mut state.wb.string_pool);
        sh.set_cell_raw(3, 2, CellValue::Int(300), &mut state.wb.string_pool);
        sh.tables.push(TableSpec {
            name: "SatisTablo".to_string(),
            r0: 0,
            c0: 1,
            r1: 3,
            c1: 2,
            style_name: "TableStyleMedium2".to_string(),
            has_filter: true,
        });
        let mut allowed = AHashSet::new();
        allowed.insert("Ankara".to_string());
        state.wb.set_column_filter(
            0,
            1,
            Some(ColumnFilterRule {
                allowed_values: Some(allowed),
                include_blanks: false,
                condition: None,
            }),
        );
        // Also add an out-of-table rule on col 5 (> tbl.c1=2) to verify max_col skips it
        let mut extra_allowed = AHashSet::new();
        extra_allowed.insert("X".to_string());
        state.wb.sheets[0].filter.rules.insert(
            5,
            ColumnFilterRule {
                allowed_values: Some(extra_allowed),
                include_blanks: false,
                condition: None,
            },
        );
        let tmp_xlsx = std::env::temp_dir().join("anvilgrid_v921_table_af_test.xlsx");
        anvilgrid_io::xlsx_writer::write_xlsx(&state.wb, &tmp_xlsx).expect("write_xlsx failed");
        let reloaded = anvilgrid_io::xlsx_reader::read_xlsx(&tmp_xlsx).expect("read_xlsx failed");
        let _ = std::fs::remove_file(&tmp_xlsx);
        let rsh = &reloaded.sheets[0];
        assert!(rsh.filter.enabled, "Table filter must stay enabled after reopen");
        assert!(
            rsh.filter.rules.contains_key(&1),
            "Table column B (idx 1) filter rule must survive round-trip!"
        );
        assert!(
            !rsh.filter.rules.contains_key(&5),
            "Out-of-table col_idx > tbl.c1 must be skipped in table autoFilter!"
        );
        assert!(
            !rsh.hidden_rows.contains(&2),
            "Filter-hidden row 2 (Izmir) must NOT be trapped in manual hidden_rows!"
        );

        // === FIX 4 & 5: Cross-Sheet Cut & Paste, 3D Span Protection, Active Filter Copy/Move ===
        state.reset_to_new_workbook();
        state.wb.sheets[0] = Sheet::new("Sayfa1");
        state.wb.sheets.push(Sheet::new("Sayfa2"));
        state.wb.sheets.push(Sheet::new("Sayfa3"));
        for s in 0..3 {
            state.wb.sheets[s].ensure_dimensions(20, 8);
        }
        state.wb.sheets[0].set_cell_raw(1, 1, CellValue::Int(10), &mut state.wb.string_pool); // Sayfa1!B2 = 10
        state.wb.sheets[1].set_cell_raw(1, 1, CellValue::Int(20), &mut state.wb.string_pool); // Sayfa2!B2 = 20
        state.wb.sheets[2].set_cell_raw(1, 1, CellValue::Int(30), &mut state.wb.string_pool); // Sayfa3!B2 = 30
        FormulaEngine::set_formula_cell(&mut state.wb, 2, 0, 0, "=SUM(Sayfa1:Sayfa3!B2)"); // 3D span
        FormulaEngine::set_formula_cell(&mut state.wb, 0, 1, 2, "=B2*3"); // Sayfa1!C2 = 30
        let bold_sid = state.wb.style_table.intern(CellStyle {
            bold: true,
            ..Default::default()
        });
        state.wb.sheets[0].set_style_id(1, 2, bold_sid);
        // Put validation on Sayfa2!D5 that rejects numbers outside [1..5]
        state.wb.sheets[1].validations.push(DataValidation {
            r0: 4,
            c0: 3,
            r1: 4,
            c1: 3,
            kind: ValidationKind::NumberRange { min: 1.0, max: 5.0 },
        });
        // Put plain value 999 in Sayfa1!D2 and cut it -> paste onto Sayfa2!D5 (rejected by validation!)
        state.wb.sheets[0].set_cell_raw(1, 3, CellValue::Int(999), &mut state.wb.string_pool);
        state.wb.active_sheet = 0;
        state.selection.set_single(1, 3);
        state.cut_selection_to_clipboard();
        assert!(state.cut_source_range.is_some());
        state.wb.active_sheet = 1;
        state.selection.set_single(4, 3);
        state.paste_from_clipboard();
        assert!(
            state.cut_source_range.is_some(),
            "cut_source_range must NOT be cleared when Data Validation rejects paste!"
        );
        assert_eq!(state.wb.sheets[0].get_cell(1, 3, &state.wb.string_pool), CellValue::Int(999));
        // Now cut Sayfa1!C2 (=B2*3) and paste onto Sayfa2!E5: formula must qualify as =Sayfa1!B2*3, source style cleared!
        state.wb.active_sheet = 0;
        state.selection.set_single(1, 2);
        state.cut_selection_to_clipboard();
        assert!(state.cut_source_range.is_some());
        state.wb.active_sheet = 1;
        state.selection.set_single(4, 4);
        state.paste_from_clipboard();
        assert!(state.cut_source_range.is_none());
        assert!(
            matches!(
                state.wb.sheets[1].formulas.get(&(4, 4)).map(|s| s.as_str()),
                Some("=Sayfa1!B2*3") | Some("='Sayfa1'!B2*3")
            ),
            "Cross-sheet cut formula should qualify to Sayfa1!B2*3, got {:?}",
            state.wb.sheets[1].formulas.get(&(4, 4))
        );
        assert_eq!(state.wb.sheets[1].get_cell(4, 4, &state.wb.string_pool), CellValue::Int(30));
        assert_eq!(state.wb.sheets[0].get_style_id(1, 2), 0, "Source cell style must be cleared on cross-sheet cut!");
        // Move Sayfa1!B2 -> Sayfa1!B5: 3D span =SUM(Sayfa1:Sayfa3!B2) MUST NOT be rewritten!
        state.wb.active_sheet = 0;
        state.move_cell_block((1, 1, 1, 1), 4, 1);
        assert_eq!(
            state.wb.sheets[2].formulas.get(&(0, 0)).map(|s| s.as_str()),
            Some("=SUM(Sayfa1:Sayfa3!B2)"),
            "3D sheet span must never be destroyed by moving a cell!"
        );

        // Active Filter G06: per-row copy/paste offsets & exact-cell move mapping
        state.reset_to_new_workbook();
        {
            let sh = &mut state.wb.sheets[0];
            sh.set_cell_raw(0, 0, CellValue::Text("Tag".into()), &mut state.wb.string_pool);
            sh.set_cell_raw(0, 1, CellValue::Text("Val".into()), &mut state.wb.string_pool);
            for r in 1..=4 {
                let tag = if r == 2 || r == 3 { "HIDE" } else { "KEEP" };
                sh.set_cell_raw(r, 0, CellValue::Text(tag.into()), &mut state.wb.string_pool);
                sh.set_cell_raw(r, 1, CellValue::Int((r * 10) as i64), &mut state.wb.string_pool);
            }
        }
        FormulaEngine::set_formula_cell(&mut state.wb, 0, 1, 2, "=B2*2"); // phys 1 -> 20
        FormulaEngine::set_formula_cell(&mut state.wb, 0, 4, 2, "=B5*2"); // phys 4 -> 80
        FormulaEngine::set_formula_cell(&mut state.wb, 0, 6, 0, "=B3"); // references HIDDEN phys row 2 (B3=20)
        let mut keep_set = AHashSet::new();
        keep_set.insert("KEEP".to_string());
        state.wb.set_column_filter(
            0,
            0,
            Some(ColumnFilterRule {
                allowed_values: Some(keep_set),
                include_blanks: false,
                condition: None,
            }),
        );
        // Visible rows are phys [0, 1, 4]. Copy visual rows 1..=2, col 2 (phys 1 and 4) to col 3 visual rows 1..=2!
        state.selection.anchor = state::CellCoord { row: 1, col: 2 };
        state.selection.focus = state::CellCoord { row: 2, col: 2 };
        state.copy_selection_to_clipboard();
        state.selection.set_single(1, 3);
        state.paste_from_clipboard();
        // phys 1 col 3 should have =C2*2, phys 4 col 3 should have =C5*2 (NOT =C3*2!)
        assert_eq!(state.wb.sheets[0].formulas.get(&(1, 3)).map(|s| s.as_str()), Some("=C2*2"));
        assert_eq!(state.wb.sheets[0].formulas.get(&(4, 3)).map(|s| s.as_str()), Some("=C5*2"));
        // Move visual rows 1..=2, col 1 (phys 1 & phys 4 ONLY) to col 4: formula =B3 (hidden phys row 2) MUST NOT change!
        state.move_cell_block((1, 2, 1, 1), 1, 4);
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(6, 0)).map(|s| s.as_str()),
            Some("=B3"),
            "Formula referencing untouched hidden row must NOT be redirected on filtered move!"
        );

        // === FIX 6: Undo/Redo Integrity (DeleteCol filter.rules, defined_names) ===
        state.reset_to_new_workbook();
        state.wb.set_defined_name("VERGI", "Sayfa1!$B$2:$B$5");
        state.insert_rows_at(1, 1);
        assert_eq!(state.wb.defined_names.get("VERGI").map(|s| s.as_str()), Some("Sayfa1!$B$3:$B$6"));
        assert!(state.perform_undo());
        assert_eq!(
            state.wb.defined_names.get("VERGI").map(|s| s.as_str()),
            Some("Sayfa1!$B$2:$B$5"),
            "defined_names must restore on Undo even when sheet has zero formulas!"
        );
        assert!(state.perform_redo());
        assert_eq!(
            state.wb.defined_names.get("VERGI").map(|s| s.as_str()),
            Some("Sayfa1!$B$3:$B$6")
        );

        // === FIX 7: COUNTIF / SUMIF Criteria & Error Propagation ===
        state.reset_to_new_workbook();
        {
            let sh = &mut state.wb.sheets[0];
            sh.set_cell_raw(0, 0, CellValue::Text("İstanbul".into()), &mut state.wb.string_pool);
            sh.set_cell_raw(1, 0, CellValue::Bool(true), &mut state.wb.string_pool);
            sh.set_cell_raw(2, 0, CellValue::Error("#DIV/0!".into()), &mut state.wb.string_pool);
            sh.set_cell_raw(3, 0, CellValue::Int(50), &mut state.wb.string_pool);
            sh.set_cell_raw(4, 0, CellValue::Empty, &mut state.wb.string_pool);
            sh.set_cell_raw(0, 1, CellValue::Int(100), &mut state.wb.string_pool);
            sh.set_cell_raw(1, 1, CellValue::Int(200), &mut state.wb.string_pool);
            sh.set_cell_raw(2, 1, CellValue::Int(300), &mut state.wb.string_pool);
            sh.set_cell_raw(3, 1, CellValue::Int(400), &mut state.wb.string_pool);
            sh.set_cell_raw(4, 1, CellValue::Int(500), &mut state.wb.string_pool);
        }
        // "istanbul*" must match "İstanbul" (Turkish lower_tr_str)
        assert_eq!(
            FormulaEngine::set_formula_cell(&mut state.wb, 0, 0, 2, "=COUNTIF(A1:A5,\"istanbul*\")"),
            CellValue::Int(1)
        );
        assert_eq!(
            FormulaEngine::set_formula_cell(&mut state.wb, 0, 1, 2, "=SUMIF(A1:A5,\"istanbul*\",B1:B5)"),
            CellValue::Int(100)
        );
        // Val::Bool(true) must NOT match ">0" (only A4=50 matches)
        assert_eq!(
            FormulaEngine::set_formula_cell(&mut state.wb, 0, 2, 2, "=COUNTIF(A1:A5,\">0\")"),
            CellValue::Int(1)
        );
        // Val::Error must NOT match "" (only A5=Empty matches) or "*" (only A1="İstanbul" matches)
        assert_eq!(
            FormulaEngine::set_formula_cell(&mut state.wb, 0, 3, 2, "=COUNTIF(A1:A5,\"\")"),
            CellValue::Int(1)
        );
        assert_eq!(
            FormulaEngine::set_formula_cell(&mut state.wb, 0, 4, 2, "=COUNTIF(A1:A5,\"*\")"),
            CellValue::Int(1)
        );
        // Error propagation from bad sheet ref in SUMIFS / COUNTIFS
        assert_eq!(
            FormulaEngine::set_formula_cell(&mut state.wb, 0, 5, 2, "=COUNTIFS(OlmayanSayfa!A1:A5,\">0\")"),
            CellValue::Error("#REF!".into())
        );

        // === FIX 11: Formula Edge Cases (DB hang cap, ROUND overflow, INDIRECT 2nd arg) ===
        let t_db = std::time::Instant::now();
        let db_res = FormulaEngine::set_formula_cell(&mut state.wb, 0, 6, 2, "=DB(1000,100,1000000000,1000000000)");
        assert!(t_db.elapsed().as_millis() < 50, "DB with huge life must not hang!");
        assert_eq!(db_res, CellValue::Error("#NUM!".into()));
        assert_eq!(
            FormulaEngine::set_formula_cell(&mut state.wb, 0, 7, 2, "=ROUND(1.5e308,-308)"),
            CellValue::Error("#NUM!".into())
        );
        assert_eq!(
            FormulaEngine::set_formula_cell(&mut state.wb, 0, 8, 2, "=INDIRECT(\"A1\",FALSE)"),
            CellValue::Error("#REF!".into())
        );
        assert_eq!(
            FormulaEngine::set_formula_cell(&mut state.wb, 0, 9, 2, "=DB(1000,100,5,1,1/0)"),
            CellValue::Error("#DIV/0!".into())
        );

        // === FIX 10 & BorderMenu x=305: F5/Ctrl+G Focus Name Box, Enter doesn't double-advance ===
        state.reset_to_new_workbook();
        state.selection.set_single(0, 0);
        state.sync_formula_bar_from_selection();
        run_frame(&ctx, &mut state, vec![]);
        // Press F5 -> Name Box must gain focus
        run_frame(
            &ctx,
            &mut state,
            vec![Event::Key {
                key: egui::Key::F5,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        run_frame(&ctx, &mut state, vec![]);
        assert!(
            ctx.memory(|m| m.has_focus(egui::Id::new("excel_name_box_input"))),
            "F5 must focus Name Box TextEdit (excel_name_box_input)!"
        );
        // Type C5 and press Enter -> selection must land on C5 (row 4, col 2), NOT double-advance to C6 (row 5)!
        state.name_box_buffer = "C5".to_string();
        run_frame(
            &ctx,
            &mut state,
            vec![Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(
            (state.selection.anchor.row, state.selection.anchor.col),
            (4, 2),
            "Enter in Name Box must navigate to C5 without leaking Enter to grid!"
        );
        // Verify BorderMenu still opens at x=305
        state.active_ribbon_popup = None;
        run_frame(
            &ctx,
            &mut state,
            vec![
                Event::PointerMoved(Pos2::new(305.0, 88.0)),
                Event::PointerButton {
                    pos: Pos2::new(305.0, 88.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
                Event::PointerButton {
                    pos: Pos2::new(305.0, 88.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        assert!(
            matches!(state.active_ribbon_popup, Some(state::RibbonPopup::BorderMenu(_))),
            "BorderMenu MUST stay at x=305!"
        );
    }

    #[test]
    fn test_v922_round6_audit_updater_hardening_row_undo_and_border_menu_x305() {
        assert_eq!(updater::CURRENT_VERSION, "9.5.7");

        // P0-2: Trusted HTTPS release URL validation
        assert!(updater::is_trusted_download_url(
            "https://github.com/mertdmrc8/AnvilGrid/releases/download/v9.4.0/AnvilGrid-Setup-v9.4.0.exe"
        ));
        assert!(updater::is_trusted_download_url(
            "https://objects.githubusercontent.com/github-production-release-asset-2e65be/abc"
        ));
        assert!(!updater::is_trusted_download_url(
            "http://github.com/mertdmrc8/AnvilGrid/releases/download/v9.4.0/AnvilGrid-Setup-v9.4.0.exe"
        ));
        assert!(!updater::is_trusted_download_url(
            "https://evil.example.com/AnvilGrid-Setup-v9.4.0.exe"
        ));

        use egui::{Event, Modifiers, Pos2};
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);
        theme::apply_excel_theme(&ctx, state.theme_mode);

        // P0-2: InstallerLaunched must NOT exit when workbook has unsaved changes; must warn & open confirm_close_open
        state.wb.dirty = true;
        state.wb.sheets[0].set_cell_raw(
            0,
            0,
            anvilgrid_core::CellValue::Text("Kaydedilmemiş".into()),
            &mut state.wb.string_pool,
        );
        let _ = state.update_tx.send(updater::UpdateEvent::InstallerLaunched);
        state.poll_background_events(&ctx);
        assert!(
            state.confirm_close_open,
            "Unsaved changes must trigger save/close warning instead of blind process exit!"
        );
        state.confirm_close_open = false;
        crate::persistence::clear_autorecover();

        // P0-3: insert_rows_at + undo restores merged_ranges, comments, print_area & breaks
        state.reset_to_new_workbook();
        state.wb.sheets[0].merged_ranges.push((2, 0, 2, 2));
        state.wb.sheets[0].comments.insert((2, 0), "Not".into());
        state.wb.sheets[0].print_area = Some((1, 0, 5, 2));
        state.wb.sheets[0].manual_row_breaks.push(4);
        state.insert_rows_at(1, 2);
        assert_eq!(state.wb.sheets[0].merged_ranges, vec![(4, 0, 4, 2)]);
        assert_eq!(
            state.wb.sheets[0].comments.get(&(4, 0)).map(|s| s.as_str()),
            Some("Not")
        );
        assert_eq!(state.wb.sheets[0].print_area, Some((3, 0, 7, 2)));
        assert_eq!(state.wb.sheets[0].manual_row_breaks, vec![6]);
        assert!(state.wb.undo());
        assert_eq!(state.wb.sheets[0].merged_ranges, vec![(2, 0, 2, 2)]);
        assert_eq!(
            state.wb.sheets[0].comments.get(&(2, 0)).map(|s| s.as_str()),
            Some("Not")
        );
        assert_eq!(state.wb.sheets[0].print_area, Some((1, 0, 5, 2)));
        assert_eq!(state.wb.sheets[0].manual_row_breaks, vec![4]);

        // BorderMenu stays pinned at x=305
        state.active_ribbon_popup = None;
        run_frame(&ctx, &mut state, vec![]);
        run_frame(
            &ctx,
            &mut state,
            vec![
                Event::PointerMoved(Pos2::new(305.0, 88.0)),
                Event::PointerButton {
                    pos: Pos2::new(305.0, 88.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
                Event::PointerButton {
                    pos: Pos2::new(305.0, 88.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        assert!(
            matches!(state.active_ribbon_popup, Some(state::RibbonPopup::BorderMenu(_))),
            "BorderMenu MUST stay at x=305 in v9.4.0!"
        );
    }

    #[test]
    fn test_v923_round7_audit_all_16_fixes() {
        use anvilgrid_core::sheet::shift_formula_relative_rows;
        use anvilgrid_core::{
            cmp_tr_collation, infer_fill_value, infer_fill_value_signed, CellValue, CondFormatKind,
            CondFormatRule, DataValidation, PivotAgg, PivotSpec, Sheet, ValidationKind, Workbook,
        };
        use anvilgrid_formula::{goal_seek, shift_formula_references, FormulaEngine};
        use egui::{Event, Modifiers, Pos2, RawInput, Vec2};

        assert_eq!(updater::CURRENT_VERSION, "9.5.7");
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);
        theme::apply_excel_theme(&ctx, state.theme_mode);

        // === BUG #1: AppState sheet index remapping on duplicate / move / delete ===
        state.wb.add_sheet(Some("Veri".into()));
        state.wb.add_sheet(Some("Ozet".into()));
        // sheets: [0: Sayfa1, 1: Veri, 2: Ozet]
        state.watch_cells.push(state::WatchEntry::new(2, 0, 0));
        state.cut_source_range = Some((2, 0, 1, 0, 1));
        state.formula_origin = Some((2, 0, 0));
        state.floating_chart_layouts.insert((2, 0), (10.0, 20.0, 300.0, 200.0));
        state.active_pivot = Some(state::ActivePivotConfig {
            spec: PivotSpec {
                source_sheet: 1,
                row_col: 0,
                col_col: None,
                val_col: 1,
                agg: PivotAgg::Sum,
                has_header: true,
            },
            target_sheet: 2,
            filter_col: None,
            filter_value: None,
        });
        // Duplicate sheet 0 -> inserted at 1 -> Veri becomes 2, Ozet becomes 3
        let dup_i = state.duplicate_sheet(0).expect("duplicate_sheet");
        assert_eq!(dup_i, 1);
        assert_eq!(state.watch_cells[0].sheet_idx, 3);
        assert_eq!(state.cut_source_range.unwrap().0, 3);
        assert_eq!(state.formula_origin.unwrap().0, 3);
        assert!(state.floating_chart_layouts.contains_key(&(3, 0)));
        assert_eq!(state.active_pivot.as_ref().unwrap().spec.source_sheet, 2);
        assert_eq!(state.active_pivot.as_ref().unwrap().target_sheet, 3);
        // Move sheet 3 left to 2 -> Veri (2) shifts to 3, Ozet (3) moves to 2
        assert_eq!(state.move_sheet(3, -1), Some(2));
        assert_eq!(state.watch_cells[0].sheet_idx, 2);
        assert_eq!(state.cut_source_range.unwrap().0, 2);
        assert_eq!(state.active_pivot.as_ref().unwrap().spec.source_sheet, 3);
        assert_eq!(state.active_pivot.as_ref().unwrap().target_sheet, 2);
        // Delete Ozet (index 2) -> active_pivot invalidated, watch/cut/chart on 2 cleared!
        assert!(state.delete_sheet(2));
        assert!(state.active_pivot.is_none());
        assert!(state.watch_cells.is_empty());
        assert!(state.cut_source_range.is_none());
        assert!(state.floating_chart_layouts.is_empty());

        // === BUG #2: OpenedWorkbook clears transient state & invalidates DAG_CACHE ===
        state.cut_source_range = Some((0, 0, 0, 0, 0));
        state.floating_chart_layouts.insert((0, 0), (1.0, 2.0, 3.0, 4.0));
        state.find_dialog.matches.push(anvilgrid_core::FindMatch { row: 0, col: 0 });
        state.watch_cells.push(state::WatchEntry::new(0, 0, 0));
        let fresh_wb = Workbook::new_empty();
        let _ = state.bg_tx.send(state::BgTaskResult::OpenedWorkbook {
            result: Ok(fresh_wb),
            elapsed_ms: 1,
        });
        state.poll_background_events(&ctx);
        assert!(state.cut_source_range.is_none());
        assert!(state.internal_clipboard.is_none());
        assert!(state.floating_chart_layouts.is_empty());
        assert!(state.find_dialog.matches.is_empty());
        assert!(state.watch_cells.is_empty());
        assert!(state.active_pivot.is_none());

        // === BUG #3: Sheet rename validation, CF/Hyperlink rewrite & delete #REF! ===
        state.reset_to_new_workbook();
        state.wb.add_sheet(Some("İstanbul".into()));
        assert!(state.rename_sheet(0, "").is_err());
        assert!(state.rename_sheet(0, &"A".repeat(32)).is_err());
        assert!(state.rename_sheet(0, "Bad:Name").is_err());
        assert!(state.rename_sheet(0, "Bad/Name").is_err());
        assert!(state.rename_sheet(0, "'Leading").is_err());
        assert!(state.rename_sheet(0, "Trailing'").is_err());
        assert!(
            state.rename_sheet(0, "istanbul").is_err(),
            "Turkish case-folded duplicate must be rejected!"
        );
        // Formula + CF formula + internal hyperlink referencing sheet 1 ("İstanbul")
        FormulaEngine::set_formula_cell(&mut state.wb, 0, 0, 0, "=İstanbul!A1+1");
        state.wb.sheets[0].cond_formats.push(CondFormatRule {
            r0: 0,
            c0: 0,
            r1: 0,
            c1: 0,
            kind: CondFormatKind::Formula("=İstanbul!A1>0".into()),
            fill_color: None,
            text_color: None,
        });
        state.wb.sheets[0]
            .hyperlinks
            .insert((0, 1), "#İstanbul!B2".into());
        state.rename_sheet(1, "Ankara 2026").expect("valid rename");
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(0, 0)).map(|s| s.as_str()),
            Some("='Ankara 2026'!A1+1")
        );
        match &state.wb.sheets[0].cond_formats[0].kind {
            CondFormatKind::Formula(expr) => assert_eq!(expr, "='Ankara 2026'!A1>0"),
            _ => panic!("expected formula CF"),
        }
        assert_eq!(
            state.wb.sheets[0].hyperlinks.get(&(0, 1)).map(|s| s.as_str()),
            Some("#'Ankara 2026'!B2")
        );
        // Deleting sheet 1 rewrites formula & CF to #REF!
        assert!(state.delete_sheet(1));
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(0, 0)).map(|s| s.as_str()),
            Some("=#REF!+1")
        );
        match &state.wb.sheets[0].cond_formats[0].kind {
            CondFormatKind::Formula(expr) => assert_eq!(expr, "=#REF!>0"),
            _ => panic!("expected formula CF"),
        }

        // === BUG #4: Undo after blocking a dynamic array spill restores spill cleanly ===
        state.reset_to_new_workbook();
        FormulaEngine::set_formula_cell(&mut state.wb, 0, 0, 0, "=SEQUENCE(3)");
        assert_eq!(state.wb.sheets[0].get_cell(1, 0, &state.wb.string_pool), CellValue::Int(2));
        // Overwrite spilled cell A2 with "BLOCK" via commit_edit
        state.selection.set_single(1, 0);
        state.editing = true;
        state.edit_buffer = "BLOCK".to_string();
        assert!(state.commit_edit());
        assert_eq!(
            state.wb.sheets[0].get_cell(0, 0, &state.wb.string_pool),
            CellValue::Error("#SPILL!".into())
        );
        // Ctrl+Z must restore A2 to Empty and A1 must re-spill 1, 2, 3!
        state.perform_undo();
        assert_eq!(state.wb.sheets[0].get_cell(0, 0, &state.wb.string_pool), CellValue::Int(1));
        assert_eq!(state.wb.sheets[0].get_cell(1, 0, &state.wb.string_pool), CellValue::Int(2));
        assert_eq!(state.wb.sheets[0].get_cell(2, 0, &state.wb.string_pool), CellValue::Int(3));

        // === BUG #5: Downstream dependents recalc when spill anchor overwritten + manual cleanup ===
        state.reset_to_new_workbook();
        FormulaEngine::set_formula_cell(&mut state.wb, 0, 0, 4, "=SEQUENCE(3)"); // E1:E3 = 1, 2, 3
        FormulaEngine::set_formula_cell(&mut state.wb, 0, 0, 5, "=SUM(E2:E3)"); // F1 = 5
        assert_eq!(state.wb.sheets[0].get_cell(0, 5, &state.wb.string_pool), CellValue::Int(5));
        // Overwrite E1 with plain number 99 -> E2, E3 clear & F1 recalculates to 0!
        state.selection.set_single(0, 4);
        state.editing = true;
        state.edit_buffer = "99".to_string();
        assert!(state.commit_edit());
        assert_eq!(state.wb.sheets[0].get_cell(1, 4, &state.wb.string_pool), CellValue::Empty);
        assert_eq!(state.wb.sheets[0].get_cell(0, 5, &state.wb.string_pool), CellValue::Int(0));
        // Manual mode anchor overwrite still clears zombie spill cells immediately!
        FormulaEngine::set_formula_cell(&mut state.wb, 0, 0, 4, "=SEQUENCE(3)");
        assert_eq!(state.wb.sheets[0].get_cell(1, 4, &state.wb.string_pool), CellValue::Int(2));
        state.settings.calc_mode = crate::persistence::CalcMode::Manual;
        state.selection.set_single(0, 4);
        state.editing = true;
        state.edit_buffer = "77".to_string();
        assert!(state.commit_edit());
        assert_eq!(state.wb.sheets[0].get_cell(1, 4, &state.wb.string_pool), CellValue::Empty);
        state.settings.calc_mode = crate::persistence::CalcMode::Automatic;

        // === BUG #6: Spill merged-cell / empty spill ownership / col-limit / SEQUENCE limits / FILTER 2D ===
        state.reset_to_new_workbook();
        state.wb.sheets[0].merged_ranges.push((1, 0, 1, 1));
        FormulaEngine::set_formula_cell(&mut state.wb, 0, 0, 0, "=SEQUENCE(3)");
        assert_eq!(
            state.wb.sheets[0].get_cell(0, 0, &state.wb.string_pool),
            CellValue::Error("#SPILL!".into()),
            "Spill intersecting merged cell must return #SPILL!"
        );
        // Column limit guard (16384): spill at col 16382 with width 3 exceeds 16384 -> #SPILL!
        FormulaEngine::set_formula_cell(&mut state.wb, 0, 0, 16_382, "=SEQUENCE(1, 3)");
        assert_eq!(
            state.wb.sheets[0].get_cell(0, 16_382, &state.wb.string_pool),
            CellValue::Error("#SPILL!".into())
        );
        FormulaEngine::set_formula_cell(&mut state.wb, 0, 0, 2, "=SEQUENCE(1, 16385)");
        assert_eq!(
            state.wb.sheets[0].get_cell(0, 2, &state.wb.string_pool),
            CellValue::Error("#NUM!".into())
        );
        // FILTER with 2D include (2x2) must return #VALUE!
        state.wb.sheets[0].set_cell_raw(5, 0, CellValue::Int(1), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(5, 1, CellValue::Int(2), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(6, 0, CellValue::Int(3), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(6, 1, CellValue::Int(4), &mut state.wb.string_pool);
        FormulaEngine::set_formula_cell(&mut state.wb, 0, 8, 0, "=FILTER(A6:B7, A6:B7>1)");
        assert_eq!(
            state.wb.sheets[0].get_cell(8, 0, &state.wb.string_pool),
            CellValue::Error("#VALUE!".into())
        );

        // === BUG #7: shift_formula_references 3D sheet names & full-col/row ranges ===
        assert_eq!(shift_formula_references("=SUM(S1:S3!A1)", 1, 1), "=SUM(S1:S3!B2)");
        assert_eq!(shift_formula_references("=SUM('Sayfa 1'!A:A)", 0, 2), "=SUM('Sayfa 1'!C:C)");
        assert_eq!(shift_formula_references("=SUM($A:B)", 0, 1), "=SUM($A:C)");
        assert_eq!(shift_formula_references("=SUM(2:5)", 3, 1), "=SUM(5:8)");
        assert_eq!(shift_formula_references("=SUM($2:5)", 3, 0), "=SUM($2:8)");

        // === BUG #8: paste_special respects clip.row_phys_origins under filter ===
        state.reset_to_new_workbook();
        state.internal_clipboard = Some(state::InternalClipboard {
            origin: (1, 0),
            row_phys_origins: vec![1, 5],
            rows: 2,
            cols: 1,
            cells: vec![
                (CellValue::Int(10), Some("=B2".into()), 0),
                (CellValue::Int(50), Some("=B6".into()), 0),
            ],
            plain_text: "10\n50".into(),
            merged_ranges: Vec::new(),
            row_heights: Vec::new(),
            col_widths: Vec::new(),
        });
        state.selection.set_single(10, 0); // paste to phys rows 10 & 11
        state.paste_special(state::PasteSpecialMode::FormulasOnly, false);
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(10, 0)).map(|s| s.as_str()),
            Some("=B11")
        );
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(11, 0)).map(|s| s.as_str()),
            Some("=B12"),
            "paste_special must shift row 1 relative to row_phys_origins[1]=5 -> delta=+6!"
        );

        // === BUG #9: Turkish alphabet collation ÇĞİIÖŞÜ in sort & SORT() ===
        assert_eq!(cmp_tr_collation("Cam", "Çam"), std::cmp::Ordering::Less);
        assert_eq!(cmp_tr_collation("Çam", "Dam"), std::cmp::Ordering::Less);
        assert_eq!(cmp_tr_collation("Işık", "İzmir"), std::cmp::Ordering::Less);
        assert_eq!(cmp_tr_collation("Samsun", "Şanlıurfa"), std::cmp::Ordering::Less);
        assert_eq!(cmp_tr_collation("Şanlıurfa", "Trabzon"), std::cmp::Ordering::Less);
        assert_eq!(cmp_tr_collation("Urfa", "Üsküdar"), std::cmp::Ordering::Less);
        assert_eq!(cmp_tr_collation("Üsküdar", "Van"), std::cmp::Ordering::Less);
        state.reset_to_new_workbook();
        let words = ["Van", "Çam", "Dam", "İzmir", "Işık", "Cam", "Üsküdar", "Şanlıurfa", "Samsun"];
        state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Şehir".into()), &mut state.wb.string_pool);
        for (i, w) in words.iter().enumerate() {
            state.wb.sheets[0].set_cell_raw(i + 1, 0, CellValue::Text((*w).into()), &mut state.wb.string_pool);
        }
        state.wb.sort_sheet(0, 0, true);
        let sorted: Vec<String> = (1..=words.len())
            .map(|r| match state.wb.sheets[0].get_cell(r, 0, &state.wb.string_pool) {
                CellValue::Text(s) => s,
                _ => String::new(),
            })
            .collect();
        assert_eq!(
            sorted,
            vec!["Cam", "Çam", "Dam", "Işık", "İzmir", "Samsun", "Şanlıurfa", "Üsküdar", "Van"]
        );

        // === BUG #10: Subtotals Undo & Cross-sheet formula row shifting ===
        state.reset_to_new_workbook();
        state.wb.add_sheet(Some("Rapor".into()));
        state.wb.active_sheet = 0;
        state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Grup".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Tutar".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("A".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(1, 1, CellValue::Int(10), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(2, 0, CellValue::Text("B".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(2, 1, CellValue::Int(30), &mut state.wb.string_pool);
        FormulaEngine::set_formula_cell(&mut state.wb, 1, 0, 0, "=Sayfa1!B3"); // points to B=30
        assert_eq!(state.wb.sheets[1].get_cell(0, 0, &state.wb.string_pool), CellValue::Int(30));
        state.subtotal_dialog.group_col = 0;
        state.subtotal_dialog.agg_func_code = 9;
        state.subtotal_dialog.target_cols = vec![false, true];
        state.subtotal_dialog.replace_existing = true;
        let sub_cnt = state.execute_apply_subtotals().expect("apply subtotals");
        assert_eq!(sub_cnt, 3);
        // Rapor!A1 must now point to Sayfa1!B4 (still 30!)
        assert_eq!(state.wb.sheets[1].formulas.get(&(0, 0)).map(|s| s.as_str()), Some("=Sayfa1!B4"));
        assert_eq!(state.wb.sheets[1].get_cell(0, 0, &state.wb.string_pool), CellValue::Int(30));
        // Undo subtotals restores pre-subtotal sheet & formula cleanly!
        state.perform_undo();
        assert_eq!(state.wb.sheets[1].formulas.get(&(0, 0)).map(|s| s.as_str()), Some("=Sayfa1!B3"));
        assert_eq!(state.wb.sheets[1].get_cell(0, 0, &state.wb.string_pool), CellValue::Int(30));

        // === BUG #11: execute_data_table guards & Undo ===
        state.reset_to_new_workbook();
        state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Int(10), &mut state.wb.string_pool);
        FormulaEngine::set_formula_cell(&mut state.wb, 0, 1, 0, "=A1*2");
        state.data_table_dialog.formula_cell = "A2".into();
        state.data_table_dialog.row_input_cell = "A2".into(); // formula cell as input -> reject!
        state.data_table_dialog.row_values_text = "1, 2, 3".into();
        state.data_table_dialog.output_start_cell = "D1".into();
        state.data_table_dialog.use_two_var = false;
        assert!(state.execute_data_table().is_err());
        state.data_table_dialog.row_input_cell = "A1".into();
        state.data_table_dialog.output_start_cell = "A1".into(); // overlaps input -> reject!
        assert!(state.execute_data_table().is_err());
        state.data_table_dialog.output_start_cell = "D1".into();
        assert!(state.execute_data_table().is_ok());
        assert_eq!(state.wb.sheets[0].get_cell(1, 4, &state.wb.string_pool), CellValue::Int(2));
        state.perform_undo();
        assert_eq!(state.wb.sheets[0].get_cell(1, 4, &state.wb.string_pool), CellValue::Empty);

        // === BUG #12: shift_formula_relative_rows Turkish identifier, 3D sheet, cross-row ===
        assert_eq!(shift_formula_relative_rows("=SatışB2+A2", 3), "=SatışB2+A5");
        assert_eq!(shift_formula_relative_rows("=SUM(S1:S3!A2)+B2", 2), "=SUM(S1:S3!A2)+B4");
        assert_eq!(shift_formula_relative_rows("=SUM(A2:A10)+B2", 2), "=SUM(A2:A10)+B4");
        assert_eq!(shift_formula_relative_rows("=SUM(A2:C2)", 2), "=SUM(A4:C4)");

        // === BUG #13: Turkish case-insensitive find_all ===
        state.reset_to_new_workbook();
        state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("İstanbul".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("ISPARTA".into()), &mut state.wb.string_pool);
        assert_eq!(state.wb.find_all(0, "istanbul", false, 10).len(), 1);
        assert_eq!(state.wb.find_all(0, "ısparta", false, 10).len(), 1);

        // === BUG #14: AutoFill UP/LEFT, single Date +1, Turkish weekdays/months, overflow, validation ===
        assert_eq!(
            infer_fill_value(&[CellValue::Date(45000.0)], 2),
            CellValue::Date(45002.0)
        );
        assert_eq!(
            infer_fill_value(&[CellValue::Text("Pazartesi".into())], 1),
            CellValue::Text("Salı".into())
        );
        assert_eq!(
            infer_fill_value_signed(&[CellValue::Text("Ocak".into())], -1),
            CellValue::Text("Aralık".into())
        );
        // No u64 overflow panic!
        assert_eq!(
            infer_fill_value(&[CellValue::Text("ID-18446744073709551615".into())], 5),
            CellValue::Text("ID-18446744073709551615".into())
        );
        // UP and LEFT drag in apply_fill_handle + validation check
        state.reset_to_new_workbook();
        state.wb.sheets[0].set_cell_raw(3, 3, CellValue::Int(100), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(4, 3, CellValue::Int(110), &mut state.wb.string_pool);
        state.apply_fill_handle((3, 4, 3, 3), 1, 3); // UP to row 1 -> row 2 = 90, row 1 = 80
        assert_eq!(state.wb.sheets[0].get_cell(2, 3, &state.wb.string_pool), CellValue::Int(90));
        assert_eq!(state.wb.sheets[0].get_cell(1, 3, &state.wb.string_pool), CellValue::Int(80));
        state.wb.sheets[0].validations.push(DataValidation {
            r0: 3,
            c0: 1,
            r1: 3,
            c1: 1,
            kind: ValidationKind::NumberRange { min: 0.0, max: 50.0 },
        });
        state.wb.sheets[0].set_cell_raw(3, 2, CellValue::Int(90), &mut state.wb.string_pool);
        state.apply_fill_handle((3, 3, 2, 3), 3, 1); // LEFT to col 1 -> 80 rejected by validation!
        assert_eq!(state.wb.sheets[0].get_cell(3, 1, &state.wb.string_pool), CellValue::Empty);

        // === BUG #15: Goal Seek step-damping on =100/B1 and =SQRT(B1) ===
        let mut gs_wb = Workbook::new_empty();
        gs_wb.sheets[0].set_cell_raw(0, 1, CellValue::Float(10.0), &mut gs_wb.string_pool);
        FormulaEngine::set_formula_cell(&mut gs_wb, 0, 0, 2, "=SQRT(B1)");
        let (sol_sqrt, _) = goal_seek(&mut gs_wb, 0, 0, 2, 1.0, 0, 1).expect("SQRT goal seek");
        assert!((sol_sqrt - 1.0).abs() < 1e-4, "sol_sqrt={}", sol_sqrt);

        gs_wb.sheets[0].set_cell_raw(1, 1, CellValue::Float(10.0), &mut gs_wb.string_pool);
        FormulaEngine::set_formula_cell(&mut gs_wb, 0, 1, 2, "=100/B2");
        let (sol_div, _) = goal_seek(&mut gs_wb, 0, 1, 2, 100.0, 1, 1).expect("100/B2 goal seek");
        assert!((sol_div - 1.0).abs() < 1e-4, "sol_div={}", sol_div);

        // === BUG #16: Hidden row/col/sheet keyboard nav & Ctrl+Wheel touchpad/hover ===
        state.reset_to_new_workbook();
        state.wb.sheets[0].hidden_rows.insert(1);
        state.wb.sheets[0].hidden_cols.insert(1);
        state.wb.sheets.push(Sheet::new("HiddenMid"));
        state.wb.sheets[1].hidden = true;
        state.wb.sheets.push(Sheet::new("VisibleEnd"));
        state.selection.set_single(0, 0);
        run_frame(&ctx, &mut state, vec![]);
        // ArrowDown skips hidden row 1 -> lands on row 2
        let _ = run_frame_with_input(
            &ctx,
            &mut state,
            RawInput {
                events: vec![Event::Key {
                    key: egui::Key::ArrowDown,
                    physical_key: Some(egui::Key::ArrowDown),
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
                ..Default::default()
            },
        );
        assert_eq!(state.selection.anchor.row, 2);
        // ArrowRight skips hidden col 1 -> lands on col 2
        let _ = run_frame_with_input(
            &ctx,
            &mut state,
            RawInput {
                events: vec![Event::Key {
                    key: egui::Key::ArrowRight,
                    physical_key: Some(egui::Key::ArrowRight),
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
                ..Default::default()
            },
        );
        assert_eq!(state.selection.anchor.col, 2);
        // Ctrl+PageDown skips hidden sheet 1 -> lands on sheet 2
        let _ = run_frame_with_input(
            &ctx,
            &mut state,
            RawInput {
                modifiers: Modifiers::CTRL,
                events: vec![Event::Key {
                    key: egui::Key::PageDown,
                    physical_key: Some(egui::Key::PageDown),
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::CTRL,
                }],
                ..Default::default()
            },
        );
        assert_eq!(state.wb.active_sheet, 2);
        // Touchpad Point Ctrl+Wheel accumulates smoothly when hovered, ignored when NOT hovered
        state.zoom = 1.0;
        let _ = run_frame_with_input(
            &ctx,
            &mut state,
            RawInput {
                modifiers: Modifiers::CTRL,
                events: vec![
                    Event::PointerMoved(Pos2::new(10.0, 10.0)), // outside grid (in title/ribbon)
                    Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: Vec2::new(0.0, 2.0),
                        modifiers: Modifiers::CTRL,
                    },
                ],
                ..Default::default()
            },
        );
        assert!((state.zoom - 1.0).abs() < 1e-6, "Ctrl+Wheel outside grid must not zoom!");
        for _ in 0..3 {
            let _ = run_frame_with_input(
                &ctx,
                &mut state,
                RawInput {
                    modifiers: Modifiers::CTRL,
                    events: vec![
                        Event::PointerMoved(Pos2::new(400.0, 400.0)),
                        Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: Vec2::new(0.0, 2.0),
                            modifiers: Modifiers::CTRL,
                        },
                    ],
                    ..Default::default()
                },
            );
        }
        assert!(
            state.zoom > 1.04,
            "Small touchpad Point deltas must accumulate smoothly without snapping back! zoom={}",
            state.zoom
        );
    }

    #[test]
    fn test_v930_obsidian_bento_studio_palette_icons_and_custom_tabs() {
        use egui::Color32;

        assert_eq!(updater::CURRENT_VERSION, "9.5.7");

        // 1. Exact Obsidian Bento (Dark) & Alabaster Bento (Light) palette verification
        let dark = theme::ExcelPalette::dark();
        assert_eq!(dark.title_bg, Color32::from_rgb(18, 22, 32));
        assert_eq!(dark.grid_bg, Color32::from_rgb(14, 17, 23));
        assert_eq!(dark.ribbon_card_bg, Color32::from_rgb(21, 26, 37));
        assert_eq!(dark.input_bg, Color32::from_rgb(26, 32, 46));
        assert_eq!(dark.btn_hover_bg, Color32::from_rgb(34, 41, 58));
        assert_eq!(dark.ribbon_border, Color32::from_rgb(38, 48, 68));
        assert_eq!(dark.text_primary, Color32::from_rgb(241, 245, 249));
        assert_eq!(dark.text_muted, Color32::from_rgb(139, 149, 167));
        assert_eq!(dark.icon_stroke, Color32::from_rgb(154, 164, 184));
        assert_eq!(dark.excel_green_bright, Color32::from_rgb(16, 185, 129));

        let light = theme::ExcelPalette::light();
        assert_eq!(light.title_bg, Color32::from_rgb(248, 250, 252));
        assert_eq!(light.ribbon_outer_bg, Color32::from_rgb(241, 245, 249));
        assert_eq!(light.ribbon_card_bg, Color32::from_rgb(255, 255, 255));
        assert_eq!(light.input_bg, Color32::from_rgb(244, 247, 251));
        assert_eq!(light.btn_hover_bg, Color32::from_rgb(233, 239, 247));
        assert_eq!(light.ribbon_border, Color32::from_rgb(216, 224, 236));
        assert_eq!(light.text_primary, Color32::from_rgb(15, 23, 42));
        assert_eq!(light.text_muted, Color32::from_rgb(71, 85, 105));
        assert_eq!(light.excel_green_bright, Color32::from_rgb(4, 120, 87));
        assert!(theme::ThemeMode::Light.has_light_title_bar());
        assert!(!theme::ThemeMode::Dark.has_light_title_bar());

        // 2. Geometric Fold Anvil runtime icon + titlebar texture + all 8 tabs in Dark & Light
        let icon = load_app_icon().expect("assets/anvilgrid_icon.png must decode cleanly");
        assert!(icon.width >= 64 && icon.height >= 64);

        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);
        state.wb.add_sheet(Some("Renkli".into()));
        state.wb.sheets[1].tab_color = Some(ColorRgb::new(0, 112, 192));

        for mode in [theme::ThemeMode::Dark, theme::ThemeMode::Light] {
            state.set_theme(mode);
            for tab in [
                RibbonTab::File,
                RibbonTab::Home,
                RibbonTab::Insert,
                RibbonTab::PageLayout,
                RibbonTab::Formulas,
                RibbonTab::Data,
                RibbonTab::Review,
                RibbonTab::View,
            ] {
                state.active_tab = tab;
                run_frame(&ctx, &mut state, vec![]);
            }
        }
        assert!(
            state.app_icon_tex.is_some(),
            "Titlebar Geometric Fold Anvil icon texture must be loaded"
        );
    }

    #[test]
    fn test_v940_stage_b_all_10_desktop_qa_fixes_and_200_turn_stress() {
        use anvilgrid_core::{CellStyle, CellValue, ColorRgb, NumberFormat};
        use egui::{Event, Key, Modifiers, PointerButton, Pos2};

        assert_eq!(updater::CURRENT_VERSION, "9.5.7");

        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // ── #1: AutoSum highlight + clearing stale B2:B4 status on cursor move (B5 → C2) ──
        state.wb.set_cell_with_undo(0, 1, 1, CellValue::Float(10.0)); // B2
        state.wb.set_cell_with_undo(0, 2, 1, CellValue::Float(20.0)); // B3
        state.wb.set_cell_with_undo(0, 3, 1, CellValue::Float(30.0)); // B4
        state.selection.set_single(4, 1); // B5
        state.insert_quick_aggregate("SUM");
        assert!(state.editing);
        assert_eq!(state.edit_buffer, "=TOPLA(B2:B4)");
        assert!(state.formula_pick_range.is_some());
        assert!(state.status_message.contains("B2:B4"));
        assert_eq!(state.ui_mode_label(), "Başvuru Seç");
        run_frame(&ctx, &mut state, vec![]);
        assert!(state.commit_edit());
        assert!(
            !state.status_message.contains("B2:B4"),
            "Stale B2:B4 status must clear on commit: {}",
            state.status_message
        );
        // Also simulate moving B5 -> C2 when stale message existed
        state.status_message = "Seçili aralık (B2:B4) — Enter ile onayla".to_string();
        state.selection.set_single(1, 2); // C2
        state.sync_formula_bar_from_selection();
        assert_eq!(state.status_message, "Hazır");
        // Empty AutoSum must NOT self-highlight the target cell
        state.selection.set_single(20, 8); // I21 (empty neighbors)
        state.insert_quick_aggregate("SUM");
        assert_eq!(state.edit_buffer, "=TOPLA()");
        assert!(
            state.formula_pick_range.is_none(),
            "Empty AutoSum must not set self-highlight pick range"
        );
        state.cancel_edit();
        assert_eq!(state.status_message, "Hazır");

        // ── #2: Double-click column/row border auto-fit expanding A8 & shrinking bloated row ──
        state.wb.set_cell_with_undo(
            0,
            7,
            0,
            CellValue::Text("Çok Uzun Otomatik Sığdırma Test Başlığı A8 Sütunu".into()),
        );
        state.wb.sheets[0].set_col_width(0, 60.0);
        state.wb.sheets[0].set_col_width(1, 130.0); // Neighbor col B must stay 130px!
        state.wb.sheets[0].set_row_height(7, 95.0); // Bloated single-line row 8
        state.wb.sheets[0].set_row_height(8, 44.0); // Neighbor row 9 must stay 44px!
        run_frame(&ctx, &mut state, vec![]);
        let cells_rect = state.last_cells_rect.expect("cells_rect must be set");
        // Double-click column A right border (cells_rect.min.x + 60.0) in header band
        let col_div = Pos2::new(cells_rect.min.x + 60.0, cells_rect.min.y - 10.0);
        for _ in 0..2 {
            run_frame(
                &ctx,
                &mut state,
                vec![
                    Event::PointerMoved(col_div),
                    Event::PointerButton {
                        pos: col_div,
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
            run_frame(
                &ctx,
                &mut state,
                vec![
                    Event::PointerMoved(col_div),
                    Event::PointerButton {
                        pos: col_div,
                        button: PointerButton::Primary,
                        pressed: false,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
        assert!(
            state.wb.sheets[0].col_width(0) > 160.0,
            "Double-click col divider must expand col A for A8 text, got {}",
            state.wb.sheets[0].col_width(0)
        );
        assert!(
            (state.wb.sheets[0].col_width(1) - 130.0).abs() < 0.5,
            "Neighbor col B width must be preserved!"
        );
        // Advance egui clock > 0.5s so row_div starts a fresh double-click (not click #3/#4 of col_div!)
        let _ = run_frame_with_input(
            &ctx,
            &mut state,
            RawInput {
                time: Some(1.0),
                events: vec![Event::PointerMoved(Pos2::new(400.0, 400.0))],
                ..Default::default()
            },
        );
        // Double-click row 8 (idx 7) bottom border: rows 0..7 are 7*22=154px + row 7 is 95px => y = cells_rect.min.y + 249.0
        let row_div = Pos2::new(cells_rect.min.x - 20.0, cells_rect.min.y + 7.0 * 22.0 + 95.0);
        let mut t = 1.10_f64;
        for _ in 0..2 {
            let _ = run_frame_with_input(
                &ctx,
                &mut state,
                RawInput {
                    time: Some(t),
                    events: vec![
                        Event::PointerMoved(row_div),
                        Event::PointerButton {
                            pos: row_div,
                            button: PointerButton::Primary,
                            pressed: true,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
            );
            t += 0.04;
            let _ = run_frame_with_input(
                &ctx,
                &mut state,
                RawInput {
                    time: Some(t),
                    events: vec![
                        Event::PointerMoved(row_div),
                        Event::PointerButton {
                            pos: row_div,
                            button: PointerButton::Primary,
                            pressed: false,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
            );
            t += 0.04;
        }
        assert!(
            (state.wb.sheets[0].row_height(7) - 22.0).abs() <= 2.0,
            "Double-click row divider must shrink bloated single-line row back to ~22px, got {}",
            state.wb.sheets[0].row_height(7)
        );
        assert!(
            (state.wb.sheets[0].row_height(8) - 44.0).abs() < 0.5,
            "Neighbor row 9 height must be preserved!"
        );

        // ── #3: Backspace clears selected cell preserving style + 1 Ctrl+Z restores value & sum ──
        state.selection.set_single(1, 1); // B2 = 10, sum in B5 = 60
        state.apply_style_to_selection(|st| {
            st.bold = true;
            st.bg_color = Some(ColorRgb::new(255, 242, 204));
        });
        let b2_sid_before = state.wb.sheets[0].get_style_id(1, 1);
        run_frame(
            &ctx,
            &mut state,
            vec![Event::Key {
                key: Key::Backspace,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(state.wb.sheets[0].get_cell(1, 1, &state.wb.string_pool).is_empty());
        assert_eq!(state.wb.sheets[0].get_style_id(1, 1), b2_sid_before, "Backspace must preserve cell style");
        assert_eq!(state.wb.sheets[0].get_cell(4, 1, &state.wb.string_pool), CellValue::Float(50.0));
        assert!(state.perform_undo());
        assert_eq!(state.wb.sheets[0].get_cell(1, 1, &state.wb.string_pool), CellValue::Float(10.0));
        assert_eq!(state.wb.sheets[0].get_cell(4, 1, &state.wb.string_pool), CellValue::Float(60.0));

        // ── #4: Alt+Enter multi-line in A6 leaving A7 untouched + auto row height + XLSX roundtrip ──
        state.wb.set_cell_with_undo(0, 6, 0, CellValue::Text("A7_KORU".into()));
        state.selection.set_single(5, 0); // A6
        state.editing = true;
        state.edit_started_by_typing = true;
        state.edit_buffer = "Satır 1".to_string();
        run_frame(&ctx, &mut state, vec![]);
        run_frame(
            &ctx,
            &mut state,
            vec![Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::ALT,
            }],
        );
        assert!(state.editing, "Alt+Enter must stay in edit mode in A6!");
        assert_eq!(state.selection.anchor.row, 5, "Alt+Enter must NOT move to A7!");
        assert_eq!(state.edit_buffer, "Satır 1\n");
        state.edit_buffer.push_str("Satır 2");
        assert!(state.commit_edit());
        assert_eq!(
            state.wb.sheets[0].get_cell(5, 0, &state.wb.string_pool),
            CellValue::Text("Satır 1\nSatır 2".into())
        );
        assert_eq!(
            state.wb.sheets[0].get_cell(6, 0, &state.wb.string_pool),
            CellValue::Text("A7_KORU".into())
        );
        let a6_st = state.wb.style_table.get(state.wb.sheets[0].get_style_id(5, 0));
        assert!(a6_st.wrap_text, "Multi-line cell must auto-enable wrap_text");
        assert!(
            state.wb.sheets[0].row_height(5) > 26.0,
            "Multi-line cell must auto-grow row height, got {}",
            state.wb.sheets[0].row_height(5)
        );
        let tmp_xlsx = std::env::temp_dir().join("anvilgrid_v940_multiline_roundtrip.xlsx");
        anvilgrid_io::save_workbook(&state.wb, &tmp_xlsx).expect("save_workbook must succeed");
        let loaded_wb = anvilgrid_io::open_workbook(&tmp_xlsx).expect("open_workbook must succeed");
        let _ = std::fs::remove_file(&tmp_xlsx);
        assert_eq!(
            loaded_wb.sheets[0].get_cell(5, 0, &loaded_wb.string_pool),
            CellValue::Text("Satır 1\nSatır 2".into()),
            "XLSX roundtrip must preserve multi-line newline!"
        );

        // ── #5: Full-fidelity copy/paste (styles + merges + relative formulas) + AllWithSourceSizes ──
        state.wb.set_cell_with_undo(0, 10, 0, CellValue::Float(100.0)); // A11
        state.wb.set_cell_with_undo(0, 10, 1, CellValue::Float(50.0));  // B11
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 11, 0, "=A11+B11"); // A12
        state.wb.sheets[0].set_row_height(10, 38.0);
        state.wb.sheets[0].set_col_width(0, 142.0);
        state.wb.sheets[0].merged_ranges.push((10, 2, 10, 3)); // C11:D11 merged
        let mut custom_st = CellStyle::default();
        custom_st.bold = true;
        custom_st.num_fmt = NumberFormat::CurrencyTry;
        let custom_sid = state.wb.style_table.intern(custom_st);
        state.wb.sheets[0].set_style_id(10, 0, custom_sid);

        state.selection.anchor = state::CellCoord { row: 10, col: 0 };
        state.selection.focus = state::CellCoord { row: 11, col: 3 };
        state.copy_selection_to_clipboard();
        let clip = state.internal_clipboard.as_ref().expect("internal_clipboard must exist");
        assert_eq!(clip.merged_ranges, vec![(0, 2, 0, 3)]);
        assert_eq!(clip.row_heights[0], Some(38.0));
        assert_eq!(clip.col_widths[0], Some(142.0));

        // Paste with AllWithSourceSizes to E15 (row 14, col 4)
        state.selection.set_single(14, 4);
        state.paste_special(state::PasteSpecialMode::AllWithSourceSizes, false);
        assert_eq!(state.wb.sheets[0].get_style_id(14, 4), custom_sid);
        assert_eq!(state.wb.sheets[0].get_cell(15, 4, &state.wb.string_pool), CellValue::Float(150.0));
        assert!(
            state.wb.sheets[0].merged_ranges.contains(&(14, 6, 14, 7)),
            "Merged cell must translate cleanly on paste!"
        );
        assert!((state.wb.sheets[0].row_height(14) - 38.0).abs() < 0.5);
        assert!((state.wb.sheets[0].col_width(4) - 142.0).abs() < 0.5);

        // ── #6: Format Cells 6th Koruma tab + real cell preview (125,50 -> 125,50 ₺) + Cancel no-op ──
        state.wb.set_cell_with_undo(0, 0, 5, CellValue::Float(125.50)); // F1
        state.selection.set_single(0, 5);
        let orig_f1_sid = state.wb.sheets[0].get_style_id(0, 5);
        state.open_format_cells_dialog();
        assert_eq!(state.format_cells_dialog.preview_value, CellValue::Float(125.50));
        assert!(!state.format_cells_dialog.preview_is_fallback);
        state.format_cells_dialog.draft.num_fmt = NumberFormat::CurrencyTry;
        state.format_cells_dialog.draft.strikethrough = true;
        state.format_cells_dialog.draft.locked = false;
        state.format_cells_dialog.draft.hidden_formula = true;
        let formatted_sample = anvilgrid_core::format_cell_value_with_fmt(
            &state.format_cells_dialog.preview_value,
            &state.format_cells_dialog.draft.num_fmt,
        );
        assert!(formatted_sample.contains("125,50") && formatted_sample.contains('₺'), "Got {formatted_sample}");
        for tab in [
            state::FormatCellsTab::Number,
            state::FormatCellsTab::Alignment,
            state::FormatCellsTab::Font,
            state::FormatCellsTab::Border,
            state::FormatCellsTab::Fill,
            state::FormatCellsTab::Protection,
        ] {
            state.format_cells_dialog.tab = tab;
            run_frame(&ctx, &mut state, vec![]);
        }
        // Cancel leaves F1 unchanged
        state.format_cells_dialog.open = false;
        assert_eq!(state.wb.sheets[0].get_style_id(0, 5), orig_f1_sid);

        // ── #7: Home quick formula menu + BorderMenu STILL strictly at x=305! ──
        state.active_tab = RibbonTab::Home;
        state.active_ribbon_popup = Some(state::RibbonPopup::QuickFormulaMenu(Pos2::new(720.0, 92.0)));
        run_frame(&ctx, &mut state, vec![]);
        state.active_ribbon_popup = None;
        run_frame(&ctx, &mut state, vec![]);
        let border_click = Pos2::new(305.0, 88.0);
        run_frame(
            &ctx,
            &mut state,
            vec![
                Event::PointerMoved(border_click),
                Event::PointerButton {
                    pos: border_click,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        run_frame(
            &ctx,
            &mut state,
            vec![
                Event::PointerMoved(border_click),
                Event::PointerButton {
                    pos: border_click,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        assert!(
            matches!(state.active_ribbon_popup, Some(state::RibbonPopup::BorderMenu(_))),
            "CRITICAL: BorderMenu MUST stay at x=305, y=88!"
        );
        state.active_ribbon_popup = None;

        // ── #8: Inline editor width strictly <= cell width at 60px, 96px, 144px (0 overlap into H17!) ──
        state.wb.set_cell_with_undo(0, 16, 7, CellValue::Text("KORU".into())); // H17
        state.selection.set_single(16, 6); // G17
        state.editing = true;
        state.edit_buffer = "Çok uzun metin komşu hücre H17 üstüne asla taşmamalıdır".to_string();
        for w in [60.0_f32, 96.0_f32, 144.0_f32] {
            state.wb.sheets[0].set_col_width(6, w);
            run_frame(&ctx, &mut state, vec![]);
            let er = state.last_inline_edit_rect.expect("Inline edit rect must be recorded");
            assert!(
                er.width() <= w,
                "Inline editor width ({}) must NEVER exceed cell width ({})!",
                er.width(),
                w
            );
        }
        state.cancel_edit();

        // ── #9: Shift+Arrow multi-selection matches clipboard + Esc leaves formula untouched + mode badge ──
        state.selection.set_single(0, 0); // A1
        assert_eq!(state.ui_mode_label(), "Hazır");
        for key in [Key::ArrowRight, Key::ArrowRight, Key::ArrowDown, Key::ArrowDown] {
            run_frame(
                &ctx,
                &mut state,
                vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::SHIFT,
                }],
            );
        }
        assert_eq!(state.selection.normalized(), (0, 2, 0, 2)); // 3x3
        state.copy_selection_to_clipboard();
        let clip_dims = state.internal_clipboard.as_ref().map(|c| (c.rows, c.cols));
        assert_eq!(clip_dims, Some((3, 3)), "Shift+Arrow selection must match copied dimensions!");

        // Esc leaves formula untouched and next arrow navigates without modifying formula
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 18, 0, "=B2+B3"); // A19
        state.selection.set_single(18, 0);
        state.sync_formula_bar_from_selection();
        state.editing = true;
        state.edit_started_by_typing = false;
        state.edit_buffer.push_str("+999");
        assert_eq!(state.ui_mode_label(), "Düzenle");
        run_frame(
            &ctx,
            &mut state,
            vec![Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(!state.editing);
        assert_eq!(state.wb.sheets[0].formulas.get(&(18, 0)).map(String::as_str), Some("=B2+B3"));
        run_frame(
            &ctx,
            &mut state,
            vec![Event::Key {
                key: Key::ArrowDown,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(state.selection.anchor.row, 19);
        assert_eq!(state.wb.sheets[0].formulas.get(&(18, 0)).map(String::as_str), Some("=B2+B3"));

        // ── #10: Context menu monotonic open_seq resets scroll + 4-corner clamping ──
        let seq0 = state.context_menu_open_seq;
        state.open_context_menu(
            context_menu::ContextMenuTarget::Cell { phys_row: 0, col: 0 },
            Pos2::new(1260.0, 780.0),
            vec![],
        );
        assert_eq!(state.context_menu_open_seq, seq0 + 1);
        run_frame(&ctx, &mut state, vec![]);
        let cm = state.context_menu.as_ref().expect("context menu open");
        let mr = cm.last_menu_rect.expect("menu rect");
        assert!(mr.height() <= 350.0, "Compact zero-scroll menu expected, got h={}", mr.height());
        assert!(mr.max.x <= 1281.0 && mr.max.y <= 801.0);
        state.context_menu = None;

        // ── #11: 200-turn heavy stress test (formulas + copy/paste + filter + recalc + undo/redo) ──
        state.reset_to_new_workbook();
        for r in 0..20 {
            state.wb.set_cell_with_undo(0, r, 0, CellValue::Float((r + 1) as f64 * 10.0));
        }
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 20, 0, "=SUM(A1:A20)");
        let baseline_sum = state.wb.sheets[0].get_cell(20, 0, &state.wb.string_pool);
        assert_eq!(baseline_sum, CellValue::Float(2100.0));

        let stress_t0 = std::time::Instant::now();
        for turn in 0..200usize {
            let r = turn % 20;
            state.selection.set_single(r, 0);
            state.copy_selection_to_clipboard();
            state.selection.set_single(r, 1);
            state.paste_from_clipboard();
            if turn % 25 == 0 {
                state.wb.toggle_autofilter(0);
            }
            if turn % 10 == 0 {
                let _ = state.perform_undo();
                let _ = state.perform_redo();
            }
            if turn % 40 == 0 {
                run_frame(&ctx, &mut state, vec![]);
            }
        }
        assert!(
            stress_t0.elapsed().as_secs() < 30,
            "200-turn stress test must complete cleanly without hangs"
        );
        assert!(
            state.wb.undo_stack.heap_bytes() <= 64 * 1024 * 1024,
            "UndoStack heap bytes must stay strictly <= 64 MB!"
        );
        assert_eq!(
            state.wb.sheets[0].get_cell(20, 0, &state.wb.string_pool),
            CellValue::Float(2100.0),
            "Checksum total in A21 must remain exact after 200-turn stress!"
        );
    }

    fn cell_num(v: &CellValue) -> Option<f64> {
        match v {
            CellValue::Int(i) => Some(*i as f64),
            CellValue::Float(f) | CellValue::Date(f) => Some(*f),
            _ => None,
        }
    }

    #[test]
    fn test_v940_stage_c_stress_50001x8_copy_paste_exact_p1() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // 50.001 satır × 8 sütun = 400.008 hücre, 150.001 formül (Stres Testi Sayfa 2 senaryosu!)
        let data_rows = 50_000usize;
        let total_rows = data_rows + 1;
        state.wb.sheets[0].ensure_dimensions(total_rows, 8);
        for (c, hdr) in ["A", "B", "C", "D", "E", "F", "G", "H"].iter().enumerate() {
            state.wb.sheets[0].set_cell_raw(0, c, CellValue::Text((*hdr).to_string()), &mut state.wb.string_pool);
        }
        state.wb.sheets[0].formulas.insert((0, 6), "=SUM(E2:E50001)".to_string());
        for r in 1..=data_rows {
            let r1 = r + 1;
            state.wb.sheets[0].set_cell_raw(r, 0, CellValue::Int(1), &mut state.wb.string_pool);
            state.wb.sheets[0].set_cell_raw(r, 1, CellValue::Int(1), &mut state.wb.string_pool);
            state.wb.sheets[0].formulas.insert((r as u32, 2), format!("=A{r1}*90"));
            state.wb.sheets[0].formulas.insert((r as u32, 3), format!("=B{r1}*1170"));
            state.wb.sheets[0].formulas.insert((r as u32, 4), format!("=C{r1}+D{r1}"));
        }
        state.wb.sheets[0].finalize_dimensions();
        state.wb.bump_formula_version();
        let _ = anvilgrid_formula::FormulaEngine::recalculate_all(&mut state.wb);
        assert_eq!(state.wb.sheets[0].formulas.len(), 150_001);
        assert_eq!(
            cell_num(&state.wb.sheets[0].get_cell(0, 6, &state.wb.string_pool)),
            Some(63_000_000.0)
        );

        // A1:H50001 seç → Kopyala → J1 (col 9)'e Yapıştır
        state.selection.anchor = state::CellCoord { row: 0, col: 0 };
        state.selection.focus = state::CellCoord { row: data_rows, col: 7 };
        state.copy_selection_to_clipboard();
        assert!(
            state.large_copy_warning.is_none(),
            "400.008 hücre 1.000.000 kapasitesi içinde tam sadakatle kopyalanmalı!"
        );
        let clip = state
            .internal_clipboard
            .as_ref()
            .expect("internal_clipboard 400.008 hücrede dolu olmalı!");
        assert_eq!(clip.rows, 50_001);
        assert_eq!(clip.cols, 8);
        assert_eq!(clip.cells.len(), 400_008);

        state.selection.set_single(0, 9); // J1
        state.paste_from_clipboard();

        // Kopyalanan formüllerin %100 korunduğunu ve sütun kaydırıldığını doğrula:
        // N2 (row 1, col 13) == "=L2+M2", P1 (row 0, col 15) == "=SUM(N2:N50001)"
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(1, 13)).map(String::as_str),
            Some("=L2+M2"),
            "N2 formülü tam sadakatle =L2+M2 olarak kaydırılmalı!"
        );
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(0, 15)).map(String::as_str),
            Some("=SUM(N2:N50001)"),
            "P1 formülü tam sadakatle =SUM(N2:N50001) olarak kaydırılmalı!"
        );

        // J2 (row 1, col 9) = 9 düzenle → Yeniden hesapla → P1 == 63.000.720!
        state.selection.set_single(1, 9);
        state.editing = true;
        state.edit_buffer = "9".to_string();
        assert!(state.commit_edit());
        let p1_val = state.wb.sheets[0].get_cell(0, 15, &state.wb.string_pool);
        assert_eq!(
            cell_num(&p1_val),
            Some(63_000_720.0),
            "J2=9 düzenlemesi sonrası P1 == 63.000.720 olmalı!"
        );

        // 1.000.000 hücre kapasitesi aşılınca formülleri sessizce düşürmek yerine Büyük Kopyalama Uyarısı açmalı!
        state.wb.sheets[0].ensure_dimensions(130_000, 10);
        state.selection.anchor = state::CellCoord { row: 0, col: 0 };
        state.selection.focus = state::CellCoord { row: 129_999, col: 9 }; // 1.300.000 hücre
        state.copy_selection_to_clipboard();
        assert!(
            state.large_copy_warning.is_some(),
            "1.300.000 hücre kopyalamasında Büyük Kopyalama Uyarısı penceresi açılmalı!"
        );
    }

    #[test]
    fn test_v940_stage_c_24_alternating_sorts_lean_undo_and_integrity() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // 25.000 satır × 6 sütun (75.001 formül — >20.000 paralel std::thread::scope formül kaydırma + Schwartzian Transform!)
        let rows = 25_000usize;
        state.wb.sheets[0].ensure_dimensions(rows + 1, 6);
        for (c, h) in ["Şehir", "Adet", "Fiyat", "Ara", "KDV", "Toplam"].iter().enumerate() {
            state.wb.sheets[0].set_cell_raw(0, c, CellValue::Text((*h).to_string()), &mut state.wb.string_pool);
        }
        let cities = ["İstanbul", "Çankırı", "Şanlıurfa", "Iğdır", "İzmir", "Gümüşhane", "Ödemiş", "Ürgüp"];
        let city_ids: Vec<u32> = cities.iter().map(|s| state.wb.string_pool.intern(s)).collect();
        for r in 1..=rows {
            let r1 = r + 1;
            state.wb.sheets[0].set_text_id_raw(r, 0, city_ids[r % city_ids.len()]);
            state.wb.sheets[0].set_cell_raw(r, 1, CellValue::Int((r % 17 + 1) as i64), &mut state.wb.string_pool);
            state.wb.sheets[0].set_cell_raw(r, 2, CellValue::Int(10), &mut state.wb.string_pool);
            state.wb.sheets[0].formulas.insert((r as u32, 3), format!("=B{r1}*C{r1}"));
            state.wb.sheets[0].formulas.insert((r as u32, 4), format!("=D{r1}*0.2"));
            state.wb.sheets[0].formulas.insert((r as u32, 5), format!("=D{r1}+E{r1}"));
        }
        state.wb.sheets[0].formulas.insert((0, 5), format!("=SUM(F2:F{})", rows + 1));
        state.wb.sheets[0].finalize_dimensions();
        state.wb.bump_formula_version();
        let _ = anvilgrid_formula::FormulaEngine::recalculate_all(&mut state.wb);

        let orig_sum = state.wb.sheets[0].get_cell(0, 5, &state.wb.string_pool);
        let orig_row1_city = state.wb.sheets[0].get_cell(1, 0, &state.wb.string_pool);
        let orig_row1_qty = state.wb.sheets[0].get_cell(1, 1, &state.wb.string_pool);

        // 24 kez dönüşümlü artan / azalan sıralama (Türkçe metin + sayısal)
        for i in 0..24usize {
            let asc = i % 2 == 0;
            let col = if i % 3 == 0 { 0 } else { 1 };
            state.wb.sort_sheet_multi(0, &[(col, asc)], true);
        }

        // Hafif SortSheet Undo sayesinde 24 sıralama sonrası RAM bütçesi 64 MB'ın ÇOK altında kalmalı!
        let undo_bytes = state.wb.undo_stack.heap_bytes();
        assert!(
            undo_bytes <= anvilgrid_core::MAX_UNDO_BYTES,
            "24 sıralama sonrası UndoStack RAM bütçesi aşılmamalı: {} bytes",
            undo_bytes
        );
        assert!(
            undo_bytes < 10 * 1024 * 1024,
            "Hafif permütasyon Undo ile 24×25k sıralama < 10 MB olmalı, ölçülen: {} bytes",
            undo_bytes
        );

        // 24 sıralamanın tamamını geri al ve orijinal veri + formül bütünlüğünü doğrula!
        let undone = state.perform_undo_steps(24);
        assert_eq!(undone, 24);
        assert_eq!(state.wb.sheets[0].get_cell(1, 0, &state.wb.string_pool), orig_row1_city);
        assert_eq!(state.wb.sheets[0].get_cell(1, 1, &state.wb.string_pool), orig_row1_qty);
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(1, 3)).map(String::as_str),
            Some("=B2*C2")
        );
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(0, 5)).map(String::as_str),
            Some("=SUM(F2:F25001)")
        );
        assert_eq!(state.wb.sheets[0].get_cell(0, 5, &state.wb.string_pool), orig_sum);
    }

    #[test]
    fn test_v940_stage_c_accounting_data_usability_and_cancellable_bg() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);
        theme::apply_excel_theme(&ctx, state.theme_mode);

        // ── 1. Borç-Alacak & Otomatik Bakiye Hesaplama ──
        state.wb.sheets[0].ensure_dimensions(10, 5);
        state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Açıklama".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Borç".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(0, 2, CellValue::Text("Alacak".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("Fatura 1".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(1, 1, CellValue::Float(500.0), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(1, 2, CellValue::Float(100.0), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(2, 0, CellValue::Text("Fatura 2".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(2, 1, CellValue::Float(250.0), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(2, 2, CellValue::Float(400.0), &mut state.wb.string_pool);
        state.open_debit_credit_dialog();
        assert_eq!(state.debit_credit_dialog.debit_col, 1);
        assert_eq!(state.debit_credit_dialog.credit_col, 2);
        assert_eq!(state.debit_credit_dialog.balance_col, 3);
        state.debit_credit_dialog.opening_balance_str = "1000".to_string();
        state.debit_credit_dialog.add_grand_total = true;
        let dc_rows = state.apply_debit_credit_balance().expect("Borç/Alacak uygulanmalı");
        assert_eq!(dc_rows, 2);
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(1, 3)).map(String::as_str),
            Some("=1000+B2-C2")
        );
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(2, 3)).map(String::as_str),
            Some("=D2+B3-C3")
        );
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(1, 3, &state.wb.string_pool)), Some(1400.0));
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(2, 3, &state.wb.string_pool)), Some(1250.0));
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(3, 3, &state.wb.string_pool)), Some(1250.0));
        let b_sid = state.wb.sheets[0].get_style_id(1, 3);
        assert_eq!(
            state.wb.style_table.get(b_sid).num_fmt,
            anvilgrid_core::NumberFormat::CurrencyTry
        );
        // Tek adımda Undo
        assert!(state.perform_undo());
        assert!(state.wb.sheets[0].formulas.get(&(1, 3)).is_none());

        // ── 2. 1-Tıkla Mükerrerleri Renklendir ──
        state.wb.sheets[0].set_cell_raw(5, 0, CellValue::Text("Aynı".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(6, 0, CellValue::Text("Farklı".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(7, 0, CellValue::Text("Aynı".into()), &mut state.wb.string_pool);
        state.selection.anchor = state::CellCoord { row: 5, col: 0 };
        state.selection.focus = state::CellCoord { row: 7, col: 0 };
        let dup_cnt = state.highlight_duplicates_in_selection();
        assert_eq!(dup_cnt, 2);
        assert!(state.wb.sheets[0]
            .cond_formats
            .iter()
            .any(|r| matches!(r.kind, anvilgrid_core::CondFormatKind::Duplicates)));

        // ── 3. İki Tablo / Sayfa Karşılaştırma ──
        state.wb.add_sheet(Some("ListeA".into()));
        let sa = state.wb.sheets.len() - 1;
        state.wb.sheets[sa].set_cell_raw(0, 0, CellValue::Text("Kod".into()), &mut state.wb.string_pool);
        state.wb.sheets[sa].set_cell_raw(0, 1, CellValue::Text("Tutar".into()), &mut state.wb.string_pool);
        state.wb.sheets[sa].set_cell_raw(1, 0, CellValue::Text("K01".into()), &mut state.wb.string_pool);
        state.wb.sheets[sa].set_cell_raw(1, 1, CellValue::Float(100.0), &mut state.wb.string_pool);
        state.wb.sheets[sa].set_cell_raw(2, 0, CellValue::Text("K02".into()), &mut state.wb.string_pool);
        state.wb.sheets[sa].set_cell_raw(2, 1, CellValue::Float(200.0), &mut state.wb.string_pool);

        state.wb.add_sheet(Some("ListeB".into()));
        let sb = state.wb.sheets.len() - 1;
        state.wb.sheets[sb].set_cell_raw(0, 0, CellValue::Text("Kod".into()), &mut state.wb.string_pool);
        state.wb.sheets[sb].set_cell_raw(0, 1, CellValue::Text("Tutar".into()), &mut state.wb.string_pool);
        state.wb.sheets[sb].set_cell_raw(1, 0, CellValue::Text("K01".into()), &mut state.wb.string_pool);
        state.wb.sheets[sb].set_cell_raw(1, 1, CellValue::Float(145.0), &mut state.wb.string_pool);
        state.wb.sheets[sb].set_cell_raw(2, 0, CellValue::Text("K03".into()), &mut state.wb.string_pool);
        state.wb.sheets[sb].set_cell_raw(2, 1, CellValue::Float(300.0), &mut state.wb.string_pool);

        state.compare_sheets_dialog.sheet_a = sa;
        state.compare_sheets_dialog.sheet_b = sb;
        state.compare_sheets_dialog.use_key_col = true;
        state.compare_sheets_dialog.key_col = 0;
        let total_diffs = state.run_compare_sheets();
        assert_eq!(total_diffs, 3);
        assert_eq!(state.compare_sheets_dialog.only_a_count, 1);
        assert_eq!(state.compare_sheets_dialog.only_b_count, 1);
        assert_eq!(state.compare_sheets_dialog.changed_count, 1);
        let colored = state.highlight_compare_diffs();
        assert_eq!(colored, 3);
        let exported = state.export_compare_diffs_to_new_sheet();
        assert_eq!(exported, 3);
        assert!(state.wb.sheets.iter().any(|s| s.name.starts_with("Fark Raporu")));

        // ── 4. Formül Koruması ──
        state.wb.active_sheet = 0;
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 0, 4, "=10+20");
        state.formula_overwrite_guard = true;
        state.selection.set_single(0, 4);
        state.editing = true;
        state.edit_buffer = "999".to_string();
        assert!(!state.commit_edit(), "Formül Koruması onay olmadan üzerine yazmayı engellemeli!");
        assert!(state.pending_formula_overwrite.is_some());
        assert_eq!(state.wb.sheets[0].formulas.get(&(0, 4)).map(String::as_str), Some("=10+20"));
        state.confirm_formula_overwrite();
        assert!(state.wb.sheets[0].formulas.get(&(0, 4)).is_none());
        assert_eq!(state.wb.sheets[0].get_cell(0, 4, &state.wb.string_pool), CellValue::Int(999));
        state.formula_overwrite_guard = false;

        // ── 5. Metin Olarak Saklanan Sayıları Algıla & Topluca Dönüştür ──
        state.wb.add_sheet(Some("MetinSayi".into()));
        let ms = state.wb.sheets.len() - 1;
        state.wb.active_sheet = ms;
        let samples = [
            "1.250,50",
            "₺ 500,00",
            "%12,5",
            "'420",
            "-340,25",
            "12.05.2026",
            "Ankara",
        ];
        for (i, s) in samples.iter().enumerate() {
            state.wb.sheets[ms].set_cell_raw(i, 0, CellValue::Text((*s).to_string()), &mut state.wb.string_pool);
        }
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, ms, 7, 0, "=SUM(A1:A5)");
        state.selection.anchor = state::CellCoord { row: 0, col: 0 };
        state.selection.focus = state::CellCoord { row: 6, col: 0 };
        assert_eq!(state.count_text_numbers_in_selection(), 5);
        state.text_numbers_dialog.scope_selection_only = true;
        let conv = state.convert_text_stored_numbers();
        assert_eq!(conv, 5);
        assert_eq!(state.wb.sheets[ms].get_cell(0, 0, &state.wb.string_pool), CellValue::Float(1250.5));
        assert_eq!(state.wb.sheets[ms].get_cell(1, 0, &state.wb.string_pool), CellValue::Int(500));
        assert_eq!(state.wb.sheets[ms].get_cell(2, 0, &state.wb.string_pool), CellValue::Float(0.125));
        assert_eq!(state.wb.sheets[ms].get_cell(3, 0, &state.wb.string_pool), CellValue::Int(420));
        assert_eq!(state.wb.sheets[ms].get_cell(4, 0, &state.wb.string_pool), CellValue::Float(-340.25));
        // Tarih ve saf metin dokunulmamış olmalı!
        assert_eq!(state.wb.sheets[ms].get_cell(5, 0, &state.wb.string_pool), CellValue::Text("12.05.2026".into()));
        assert_eq!(state.wb.sheets[ms].get_cell(6, 0, &state.wb.string_pool), CellValue::Text("Ankara".into()));
        // Bağımlı SUM formülü otomatik yeniden hesaplanmış olmalı!
        if let CellValue::Float(sum_v) = state.wb.sheets[ms].get_cell(7, 0, &state.wb.string_pool) {
            assert!((sum_v - 1830.375).abs() < 1e-6, "Beklenen 1830.375, gelen {}", sum_v);
        } else {
            panic!("SUM sonucu sayısal olmalı!");
        }

        // ── 6. Tüm Çalışma Kitabı Araması ──
        let (wb_hits, wb_total) = state.wb.find_all_in_workbook("K03", false, 500);
        assert_eq!(wb_total, 3); // ListeB (1) + Fark Raporu (Konum + Hedef = 2)
        assert!(wb_hits.iter().any(|h| h.sheet_name == "ListeB"));
        assert!(wb_hits.iter().any(|h| h.sheet_name.starts_with("Fark Raporu")));

        // ── 7. Çoklu Geri Al / Yinele (k adım) ──
        state.wb.active_sheet = 0;
        for step in 1..=5 {
            state.selection.set_single(step, 4);
            state.editing = true;
            state.edit_buffer = format!("{}", step * 10);
            assert!(state.commit_edit());
        }
        let u_labels = state.wb.undo_stack.undo_labels(20);
        assert!(u_labels.len() >= 5);
        assert_eq!(state.perform_undo_steps(3), 3);
        assert_eq!(state.wb.sheets[0].get_cell(5, 4, &state.wb.string_pool), CellValue::Empty);
        assert_eq!(state.wb.sheets[0].get_cell(2, 4, &state.wb.string_pool), CellValue::Int(20));
        assert_eq!(state.perform_redo_steps(2), 2);
        assert_eq!(state.wb.sheets[0].get_cell(4, 4, &state.wb.string_pool), CellValue::Int(40));

        // ── 8. Akıllı Yapıştırma canlı mod değişimi ──
        state.wb.sheets[0].set_cell_raw(10, 0, CellValue::Int(7), &mut state.wb.string_pool);
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 10, 1, "=A11*3");
        state.selection.set_single(10, 1);
        state.copy_selection_to_clipboard();
        state.selection.set_single(11, 1);
        state.paste_from_clipboard();
        assert!(state.last_paste_ctx.is_some());
        assert_eq!(state.wb.sheets[0].formulas.get(&(11, 1)).map(String::as_str), Some("=A12*3"));
        assert!(state.switch_last_paste_mode(state::PasteSpecialMode::ValuesOnly, false));
        assert!(state.wb.sheets[0].formulas.get(&(11, 1)).is_none());
        assert!(state.switch_last_paste_mode(state::PasteSpecialMode::FormulasOnly, false));
        assert_eq!(state.wb.sheets[0].formulas.get(&(11, 1)).map(String::as_str), Some("=A12*3"));

        // ── 9. Özelleştirilebilir QAT & Çapraz Odak & BorderMenu x=305 değişmezliği ──
        state.toggle_qat_pin("formula_guard");
        assert!(state.settings.pinned_qat_actions.iter().any(|x| x == "formula_guard"));
        state.execute_qat_action("formula_guard");
        assert!(state.formula_overwrite_guard);
        state.toggle_qat_pin("formula_guard");
        state.formula_overwrite_guard = false;
        // Varsayılan olarak çapraz odak vurgusu kapalı (`false`) olmalı; aç/kapa eksiksiz çalışmalı
        assert!(!state.highlight_active_crosshair);
        assert!(!persistence::parse_settings_json("{}").highlight_active_crosshair);
        state.toggle_crosshair_highlight();
        assert!(state.highlight_active_crosshair);
        state.toggle_crosshair_highlight();
        assert!(!state.highlight_active_crosshair);

        // UI kare testi (tüm yeni sekmeler + BorderMenu x=305, y=88!)
        state.active_tab = RibbonTab::Home;
        run_frame(&ctx, &mut state, vec![]);
        let pos_b = Pos2::new(305.0, 88.0);
        run_frame(
            &ctx,
            &mut state,
            vec![
                Event::PointerMoved(pos_b),
                Event::PointerButton {
                    pos: pos_b,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
                Event::PointerButton {
                    pos: pos_b,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        assert!(
            matches!(state.active_ribbon_popup, Some(RibbonPopup::BorderMenu(_))),
            "CRITICAL: Stage C sonrası BorderMenu x=305, y=88 konumunda kalmalı!"
        );
        state.active_ribbon_popup = None;

        for tab in [RibbonTab::Formulas, RibbonTab::Data, RibbonTab::Review, RibbonTab::View] {
            state.active_tab = tab;
            run_frame(&ctx, &mut state, vec![]);
        }

        // ── 10. İptal Edilebilir Yüzdelik Hesaplama & Sıralama (`cancel == true` kitabı korur!) ──
        use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
        let mut wb_c = anvilgrid_core::Workbook::new_empty();
        wb_c.sheets[0].ensure_dimensions(200, 3);
        for r in 1..200 {
            wb_c.sheets[0].set_cell_raw(r, 0, CellValue::Int((200 - r) as i64), &mut wb_c.string_pool);
            wb_c.sheets[0].formulas.insert((r as u32, 1), format!("=A{}*2", r + 1));
        }
        let prog = AtomicU32::new(0);
        let cancel_yes = AtomicBool::new(true);
        assert!(
            anvilgrid_formula::FormulaEngine::recalculate_all_with_progress(&mut wb_c, &prog, &cancel_yes)
                .is_err(),
            "cancel == true iken recalculate_all_with_progress Err dönmeli!"
        );
        assert_eq!(
            wb_c.sheets[0].get_cell(1, 1, &wb_c.string_pool),
            CellValue::Empty,
            "İptal edilen hesaplama hücrelere bozuk veri yazmamalı!"
        );
        assert!(
            wb_c.sort_sheet_multi_with_progress(0, &[(0, true)], true, &prog, &cancel_yes).is_err(),
            "cancel == true iken sort_sheet_multi_with_progress Err dönmeli!"
        );
        assert_eq!(
            wb_c.sheets[0].get_cell(1, 0, &wb_c.string_pool),
            CellValue::Int(199),
            "İptal edilen sıralama sayfa sırasını %100 korumalı!"
        );
        let cancel_no = AtomicBool::new(false);
        let rep = anvilgrid_formula::FormulaEngine::recalculate_all_with_progress(&mut wb_c, &prog, &cancel_no)
            .expect("cancel == false iken hesaplama başarıyla tamamlanmalı");
        assert_eq!(rep.evaluated_cells, 199);
        assert_eq!(prog.load(Ordering::Relaxed), 1000);
        assert_eq!(cell_num(&wb_c.sheets[0].get_cell(1, 1, &wb_c.string_pool)), Some(398.0));
    }

    #[test]
    fn test_v941_double_click_cell_enters_inline_edit_and_preserves_drag_select() {
        use crate::state::CellCoord;
        use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect};

        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);
        state.wb.sheets[0].ensure_dimensions(20, 8);
        state.wb.set_cell_with_undo(0, 1, 1, CellValue::Text("Merhaba".into()));
        state.wb.set_cell_with_undo(0, 2, 1, CellValue::Text("Kilitli".into()));

        let run_at = |ctx: &egui::Context, state: &mut AppState, t: f64, events: Vec<Event>| {
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 780.0))),
                time: Some(t),
                events,
                ..Default::default()
            };
            input.focused = true;
            let _ = run_frame_with_input(ctx, state, input);
        };

        // İlk düzeni ısıt
        run_at(&ctx, &mut state, 0.5, vec![]);
        let grid_top = state.last_cells_rect.expect("cells rect").min;
        // B2 hücresi merkezi (col 1 ≈ +145px, row 1 ≈ +34px)
        let b2_pos = Pos2::new(grid_top.x + 145.0, grid_top.y + 34.0);
        let a1_pos = Pos2::new(grid_top.x + 30.0, grid_top.y + 10.0);
        let c3_pos = Pos2::new(grid_top.x + 240.0, grid_top.y + 56.0);

        // 1. Tek tık B2'yi seçer ama düzenleme moduna girmez
        run_at(&ctx, &mut state, 1.00, vec![Event::PointerMoved(b2_pos)]);
        run_at(
            &ctx,
            &mut state,
            1.02,
            vec![Event::PointerButton {
                pos: b2_pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
        );
        run_at(
            &ctx,
            &mut state,
            1.06,
            vec![Event::PointerButton {
                pos: b2_pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(state.selection.anchor, CellCoord { row: 1, col: 1 });
        assert!(!state.editing, "Tek tık düzenleme modunu açmamalı!");

        // 2. İkinci tık (çift tık, 1.16→1.20s) hücre içi düzenleme moduna GİRMELİ!
        run_at(
            &ctx,
            &mut state,
            1.16,
            vec![Event::PointerButton {
                pos: b2_pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
        );
        run_at(
            &ctx,
            &mut state,
            1.20,
            vec![Event::PointerButton {
                pos: b2_pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(
            state.editing,
            "Hücreye çift tıklayınca hücre içi düzenleme modu (state.editing) açılmalı!"
        );
        assert!(
            !state.edit_started_by_typing,
            "Çift tıkla girilen düzenlemede ok tuşları metin içinde gezmeli!"
        );
        assert_eq!(state.edit_buffer, "Merhaba");

        // Çık ve Windows hızında (380ms) çift tıkı da doğrula
        state.cancel_edit();
        run_at(&ctx, &mut state, 2.00, vec![Event::PointerMoved(b2_pos)]);
        run_at(
            &ctx,
            &mut state,
            2.02,
            vec![Event::PointerButton {
                pos: b2_pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
        );
        run_at(
            &ctx,
            &mut state,
            2.06,
            vec![Event::PointerButton {
                pos: b2_pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(!state.editing);
        run_at(
            &ctx,
            &mut state,
            2.40,
            vec![Event::PointerButton {
                pos: b2_pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
        );
        run_at(
            &ctx,
            &mut state,
            2.44,
            vec![Event::PointerButton {
                pos: b2_pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(
            state.editing,
            "Windows varsayılan çift tık hızında (380ms) da hücre içi düzenlemeye girmeli!"
        );

        // 3. Sürükle-seçim (A1 → C3) bırakılınca çoklu seçimi bozmamalı ve editing açmamalı!
        state.cancel_edit();
        run_at(&ctx, &mut state, 3.00, vec![Event::PointerMoved(a1_pos)]);
        run_at(
            &ctx,
            &mut state,
            3.02,
            vec![Event::PointerButton {
                pos: a1_pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
        );
        run_at(&ctx, &mut state, 3.06, vec![Event::PointerMoved(c3_pos)]);
        run_at(
            &ctx,
            &mut state,
            3.10,
            vec![Event::PointerButton {
                pos: c3_pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(!state.editing, "Sürükle-seçim düzenleme modunu açmamalı!");
        assert_eq!(
            state.selection.normalized(),
            (0, 2, 0, 2),
            "Sürükle-seçim bırakışında A1:C3 çoklu seçimi korunmalı!"
        );
    }

    #[test]
    fn test_v942_zero_ribbon_overflow_black_gap_on_all_8_tabs() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);
        state.set_theme(theme::ThemeMode::Light);

        // Her 8 sekmede şerit yüksekliği (36 titlebar + 100 ribbon + 34 formula bar = 170px)
        // taşma yapmamalı ve şerit ile formül çubuğu arasında ASLA siyah boşluk kalmamalı!
        for tab in [
            RibbonTab::File,
            RibbonTab::Home,
            RibbonTab::Insert,
            RibbonTab::PageLayout,
            RibbonTab::Formulas,
            RibbonTab::Data,
            RibbonTab::Review,
            RibbonTab::View,
        ] {
            state.active_tab = tab;
            run_frame(&ctx, &mut state, vec![]);
            run_frame(&ctx, &mut state, vec![]);
            let cells_r = state.last_cells_rect.expect("cells_rect");
            // Beklenen üst krom toplamı: 36 (başlık) + 100 (şerit) + 34 (formül çubuğu) + 22 (sütun başlığı) = 192px (±4px tolerans)
            assert!(
                cells_r.min.y <= 198.0,
                "Sekme {:?} şeridi dikey taştı (siyah boşluk riski)! cells_rect.min.y = {:.1}",
                tab,
                cells_r.min.y
            );
        }
    }

    #[test]
    fn test_v943_audit_protection_text_nums_compare_smart_paste_and_shortcuts() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // 1. parse_text_stored_number: leading-zero IDs preserved, "(1.200,00 ₺)" parsed as -1200
        assert_eq!(state::parse_text_stored_number("00123"), None);
        assert_eq!(state::parse_text_stored_number("05321234567"), None);
        assert_eq!(state::parse_text_stored_number("06100"), None);
        assert_eq!(state::parse_text_stored_number("0,50"), Some(0.5));
        assert_eq!(state::parse_text_stored_number("0"), Some(0.0));
        assert_eq!(state::parse_text_stored_number("(1.200,00 ₺)"), Some(-1200.0));
        assert_eq!(state::parse_text_stored_number("(₺ 1.200,00)"), Some(-1200.0));

        // 2. scan_text_stored_numbers(selection_only=true) respects AutoFilter (does NOT touch hidden rows!)
        state.wb.sheets[0].ensure_dimensions(5, 2);
        state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Grup".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Tutar".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("A".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(1, 1, CellValue::Text("100,50".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(2, 0, CellValue::Text("B".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(2, 1, CellValue::Text("200,50".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(3, 0, CellValue::Text("A".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(3, 1, CellValue::Text("300,50".into()), &mut state.wb.string_pool);
        let mut allowed = anvilgrid_core::AHashSet::new();
        allowed.insert("A".to_string());
        state.wb.set_column_filter(
            0,
            0,
            Some(anvilgrid_core::ColumnFilterRule {
                allowed_values: Some(allowed),
                include_blanks: false,
                condition: None,
            }),
        );
        // Visible rows: 0 (hdr), 1 (phys 1), 2 (phys 3). Physical row 2 is filtered out!
        state.selection.anchor = state::CellCoord { row: 1, col: 1 };
        state.selection.focus = state::CellCoord { row: 2, col: 1 };
        state.text_numbers_dialog.scope_selection_only = true;
        let conv = state.convert_text_stored_numbers();
        assert_eq!(conv, 2, "Only visible filtered rows (phys 1 & 3) should be converted!");
        assert_eq!(
            state.wb.sheets[0].get_cell(2, 1, &state.wb.string_pool),
            CellValue::Text("200,50".into()),
            "Filtered-out physical row 2 must remain untouched!"
        );
        state.wb.set_column_filter(0, 0, None);

        // 3. Per-cell unlocked style works with apply_fill_handle and move_cell_block on protected sheet
        let unlocked = state.wb.style_table.intern(anvilgrid_core::CellStyle {
            locked: false,
            ..Default::default()
        });
        state.wb.sheets[0].set_cell_raw(0, 2, CellValue::Int(10), &mut state.wb.string_pool);
        for r in 0..4 {
            state.wb.sheets[0].set_style_id(r, 2, unlocked);
        }
        state.wb.sheets[0].protected = true;
        state.wb.sheets[0].protect_formulas_only = false;
        state.apply_fill_handle((0, 0, 2, 2), 2, 2);
        assert_eq!(state.wb.sheets[0].get_cell(1, 2, &state.wb.string_pool), CellValue::Int(10));
        assert_eq!(state.wb.sheets[0].get_cell(2, 2, &state.wb.string_pool), CellValue::Int(10));
        state.move_cell_block((0, 0, 2, 2), 3, 2);
        assert_eq!(state.wb.sheets[0].get_cell(3, 2, &state.wb.string_pool), CellValue::Int(10));
        assert_eq!(state.wb.sheets[0].get_cell(0, 2, &state.wb.string_pool), CellValue::Empty);

        // 4. apply_debit_credit_balance refuses protected locked target column
        state.debit_credit_dialog.debit_col = 0;
        state.debit_credit_dialog.credit_col = 1;
        state.debit_credit_dialog.balance_col = 3; // default locked
        state.debit_credit_dialog.start_row = 1;
        state.debit_credit_dialog.end_row = 2;
        assert!(state.apply_debit_credit_balance().is_err());
        state.wb.sheets[0].protected = false;

        // 5. Compare Sheets with offset ranges (A1:A2 vs D1:D2) highlights exact col_a on Sheet A
        state.wb.add_sheet(Some("OffsetA".into()));
        let sa = state.wb.sheets.len() - 1;
        state.wb.sheets[sa].ensure_dimensions(3, 5);
        state.wb.sheets[sa].set_cell_raw(0, 0, CellValue::Text("YalnizA".into()), &mut state.wb.string_pool);
        state.wb.add_sheet(Some("OffsetB".into()));
        let sb = state.wb.sheets.len() - 1;
        state.wb.sheets[sb].ensure_dimensions(3, 5);
        state.compare_sheets_dialog.sheet_a = sa;
        state.compare_sheets_dialog.sheet_b = sb;
        state.compare_sheets_dialog.use_key_col = false;
        state.compare_sheets_dialog.range_a = "A1:A2".to_string();
        state.compare_sheets_dialog.range_b = "D1:D2".to_string();
        assert_eq!(state.run_compare_sheets(), 1);
        assert_eq!(state.highlight_compare_diffs(), 1);
        assert!(
            state.wb.style_table.get(state.wb.sheets[sa].get_style_id(0, 0)).bg_color.is_some(),
            "OnlyInA must highlight col_a (A1=col 0) on Sheet A, not col D (col 3)!"
        );
        assert!(
            state.wb.style_table.get(state.wb.sheets[sa].get_style_id(0, 3)).bg_color.is_none()
        );

        // 6. Smart Paste switching away from AllWithSourceSizes restores column width & row height
        state.wb.active_sheet = sa;
        state.wb.sheets[sa].set_cell_raw(0, 1, CellValue::Int(77), &mut state.wb.string_pool);
        state.wb.sheets[sa].set_col_width(1, 210.0);
        state.wb.sheets[sa].set_row_height(0, 48.0);
        let orig_dst_w = state.wb.sheets[sa].col_width(2);
        state.selection.set_single(0, 1);
        state.copy_selection_to_clipboard();
        state.selection.set_single(1, 2);
        state.paste_special(state::PasteSpecialMode::AllWithSourceSizes, false);
        assert!((state.wb.sheets[sa].col_width(2) - 210.0).abs() < 0.5);
        assert!((state.wb.sheets[sa].row_height(1) - 48.0).abs() < 0.5);
        assert!(state.switch_last_paste_mode(state::PasteSpecialMode::ValuesOnly, false));
        assert!(
            (state.wb.sheets[sa].col_width(2) - orig_dst_w).abs() < 0.5,
            "Switching Smart Paste away from AllWithSourceSizes must restore destination col width!"
        );
        assert!(
            (state.wb.sheets[sa].row_height(1) - anvilgrid_core::DEFAULT_ROW_HEIGHT).abs() < 0.5,
            "Switching Smart Paste away from AllWithSourceSizes must restore destination row height!"
        );

        // 7. bg_progress blocks grid edits via any_modal_open()
        assert!(!state.any_modal_open());
        state.bg_progress = Some(state::ActiveBgProgress {
            title: "Test".into(),
            progress_tenths: std::sync::Arc::new(std::sync::atomic::AtomicU32::new(500)),
            cancel_flag: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            started_at: std::time::Instant::now(),
        });
        assert!(state.any_modal_open(), "bg_progress must lock grid mutations via any_modal_open()!");
        // Render bg_progress card + sheet picker in Light theme cleanly
        state.set_theme(theme::ThemeMode::Light);
        state.sheet_picker_open = true;
        run_frame(&ctx, &mut state, vec![]);
        state.bg_progress = None;
        state.sheet_picker_open = false;

        // 8. Ctrl+; respects sheet protection & clears old formula on unlocked cell
        state.wb.active_sheet = 0;
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 0, 4, "=1+2");
        state.selection.set_single(0, 4);
        // Clear any leftover modal focus first
        run_frame(&ctx, &mut state, vec![]);
        let ctrl_semi = RawInput {
            modifiers: Modifiers::CTRL,
            events: vec![Event::Key {
                key: egui::Key::Semicolon,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::CTRL,
            }],
            ..Default::default()
        };
        let _ = run_frame_with_input(&ctx, &mut state, ctrl_semi);
        assert!(
            state.wb.sheets[0].formulas.get(&(0, 4)).is_none(),
            "Ctrl+; must clear existing formula so next recalc doesn't wipe the inserted date!"
        );
        // Protected locked cell must NOT be overwritten by Ctrl+;
        state.wb.sheets[0].set_cell_raw(1, 4, CellValue::Text("KORUNAN".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].protected = true;
        state.wb.sheets[0].protect_formulas_only = false;
        state.selection.set_single(1, 4);
        let ctrl_semi_locked = RawInput {
            modifiers: Modifiers::CTRL,
            events: vec![Event::Key {
                key: egui::Key::Semicolon,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::CTRL,
            }],
            ..Default::default()
        };
        let _ = run_frame_with_input(&ctx, &mut state, ctrl_semi_locked);
        assert_eq!(
            state.wb.sheets[0].get_cell(1, 4, &state.wb.string_pool),
            CellValue::Text("KORUNAN".into()),
            "Ctrl+; must NOT overwrite locked cells on a protected sheet!"
        );
        state.wb.sheets[0].protected = false;

        // 9. Preserve BorderMenu at x=305, y=88 invariant
        state.active_tab = RibbonTab::Home;
        run_frame(&ctx, &mut state, vec![]);
        let pos_b = Pos2::new(305.0, 88.0);
        run_frame(
            &ctx,
            &mut state,
            vec![
                Event::PointerMoved(pos_b),
                Event::PointerButton {
                    pos: pos_b,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
                Event::PointerButton {
                    pos: pos_b,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        assert!(
            matches!(state.active_ribbon_popup, Some(RibbonPopup::BorderMenu(_))),
            "BorderMenu MUST stay at x=305, y=88!"
        );
    }

    #[test]
    fn test_v943_multiline_formula_bar_zero_black_gap_overflow() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // Referans (tek satırlık normal hücre) cells_rect.min.y ölçümlerini al
        state.formula_bar_expanded = false;
        run_frame(&ctx, &mut state, vec![]);
        run_frame(&ctx, &mut state, vec![]);
        let base_collapsed_y = state.last_cells_rect.expect("cells_rect").min.y;
        assert!(
            base_collapsed_y <= 198.0,
            "Dar formül çubuğu başlangıç konumu <= 198.0 olmalı, gelen {:.1}",
            base_collapsed_y
        );

        state.formula_bar_expanded = true;
        run_frame(&ctx, &mut state, vec![]);
        run_frame(&ctx, &mut state, vec![]);
        let base_expanded_y = state.last_cells_rect.expect("cells_rect").min.y;
        assert!(
            base_expanded_y <= 246.0,
            "Geniş formül çubuğu başlangıç konumu <= 246.0 olmalı, gelen {:.1}",
            base_expanded_y
        );

        // E11 (satır 10, sütun 4) içine 10 satırlık Alt+Enter metni yaz
        let ten_lines = (1..=10)
            .map(|i| format!("Satır {i} — Çok satırlı içerik testi"))
            .collect::<Vec<_>>()
            .join("\n");
        state.wb.sheets[0].ensure_dimensions(20, 8);
        state.selection.set_single(10, 4); // E11

        // 1. Hücre içi düzenleme sürerken (state.editing = true) — hem dar hem geniş formül çubuğu!
        state.editing = true;
        state.edit_buffer = ten_lines.clone();

        state.formula_bar_expanded = false;
        run_frame(&ctx, &mut state, vec![]);
        run_frame(&ctx, &mut state, vec![]);
        let y_edit_collapsed = state.last_cells_rect.expect("cells_rect").min.y;
        assert!(
            (y_edit_collapsed - base_collapsed_y).abs() <= 2.0 && y_edit_collapsed <= 198.0,
            "10 satırlı inline düzenlemede dar formül çubuğu taştı (siyah boşluk)! base={:.1}, actual={:.1}",
            base_collapsed_y,
            y_edit_collapsed
        );
        assert_eq!(state.edit_buffer, ten_lines);

        state.formula_bar_expanded = true;
        run_frame(&ctx, &mut state, vec![]);
        run_frame(&ctx, &mut state, vec![]);
        let y_edit_expanded = state.last_cells_rect.expect("cells_rect").min.y;
        assert!(
            (y_edit_expanded - base_expanded_y).abs() <= 2.0 && y_edit_expanded <= 246.0,
            "10 satırlı inline düzenlemede geniş formül çubuğu taştı (siyah boşluk)! base={:.1}, actual={:.1}",
            base_expanded_y,
            y_edit_expanded
        );
        assert_eq!(state.edit_buffer, ten_lines);

        // 2. E11'i onayla, başka hücreye geçip tekrar E11'i seç — hem dar hem geniş modda 0 taşma ve 10 satır korunmalı!
        assert!(state.commit_edit());
        state.selection.set_single(0, 0);
        state.sync_formula_bar_from_selection();
        state.selection.set_single(10, 4);
        state.sync_formula_bar_from_selection();
        assert_eq!(state.edit_buffer, ten_lines);
        assert_eq!(state.edit_buffer.lines().count(), 10);

        state.formula_bar_expanded = false;
        run_frame(&ctx, &mut state, vec![]);
        run_frame(&ctx, &mut state, vec![]);
        let y_sel_collapsed = state.last_cells_rect.expect("cells_rect").min.y;
        assert!(
            (y_sel_collapsed - base_collapsed_y).abs() <= 2.0 && y_sel_collapsed <= 198.0,
            "10 satırlı E11 seçiliyken dar formül çubuğu taştı (siyah boşluk)! base={:.1}, actual={:.1}",
            base_collapsed_y,
            y_sel_collapsed
        );
        assert_eq!(state.edit_buffer, ten_lines);

        state.formula_bar_expanded = true;
        run_frame(&ctx, &mut state, vec![]);
        run_frame(&ctx, &mut state, vec![]);
        let y_sel_expanded = state.last_cells_rect.expect("cells_rect").min.y;
        assert!(
            (y_sel_expanded - base_expanded_y).abs() <= 2.0 && y_sel_expanded <= 246.0,
            "10 satırlı E11 seçiliyken geniş formül çubuğu taştı (siyah boşluk)! base={:.1}, actual={:.1}",
            base_expanded_y,
            y_sel_expanded
        );
        assert_eq!(state.edit_buffer, ten_lines);

        // 3. Dar görünüm alanında (920×620) tüm 8 şerit sekmesinde 0 dikey taşma!
        state.formula_bar_expanded = false;
        for tab in [
            RibbonTab::File,
            RibbonTab::Home,
            RibbonTab::Insert,
            RibbonTab::PageLayout,
            RibbonTab::Formulas,
            RibbonTab::Data,
            RibbonTab::Review,
            RibbonTab::View,
        ] {
            state.active_tab = tab;
            for _ in 0..2 {
                let mut inp = RawInput::default();
                inp.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(920.0, 620.0)));
                let _ = ctx.run(inp, |ctx| {
                    ribbon::draw_top_chrome(ctx, &mut state);
                    status_bar::draw_bottom_bars(ctx, &mut state);
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            draw_central_grid_or_split(ui, &mut state);
                        });
                });
            }
            let cells_r = state.last_cells_rect.expect("cells_rect");
            assert!(
                cells_r.min.y <= 198.0,
                "920px dar pencerede {:?} sekmesi dikey taştı! cells_rect.min.y = {:.1}",
                tab,
                cells_r.min.y
            );
        }
    }

    #[test]
    fn test_v950_all_5_approved_features_end_to_end() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        assert_eq!(updater::CURRENT_VERSION, "9.5.7");

        let cell_num = |cv: &CellValue| -> Option<f64> {
            match cv {
                CellValue::Int(i) => Some(*i as f64),
                CellValue::Float(f) => Some(*f),
                _ => None,
            }
        };

        // ── 1. Tek Tıkla KDV & Tevkifat Hesaplayıcı (Muhasebe Paketi) ──
        state.wb.sheets[0].ensure_dimensions(6, 8);
        state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Kalem".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Matrah Tutar".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("Danışmanlık".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(1, 1, CellValue::Float(1000.0), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(2, 0, CellValue::Text("Yazılım".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(2, 1, CellValue::Float(2000.0), &mut state.wb.string_pool);

        // Korumalı sayfada kilitli hedef sütunu reddetmeli!
        state.open_vat_tevkifat_dialog();
        assert_eq!(state.vat_tevkifat_dialog.source_col, 1);
        assert_eq!(state.vat_tevkifat_dialog.end_row, 2);
        state.wb.sheets[0].protected = true;
        assert!(state.apply_vat_tevkifat().is_err());
        state.wb.sheets[0].protected = false;

        // %20 KDV + 5/10 Tevkifat (KDV Hariç -> Dahil):
        // Satır 1: Matrah=1000 -> KDV=200, Tevkifat=100, Ödenecek KDV=100, Ödenecek Toplam=1100
        // Satır 2: Matrah=2000 -> KDV=400, Tevkifat=200, Ödenecek KDV=200, Ödenecek Toplam=2200
        // Toplam satırı (satır 3): KDV=600, Tevkifat=300, Ödenecek KDV=300, Ödenecek Toplam=3300
        state.vat_tevkifat_dialog.mode = state::VatCalcMode::ExcludeToInclude;
        state.vat_tevkifat_dialog.vat_rate_pct = 20;
        state.vat_tevkifat_dialog.tevkifat_num = 5;
        state.vat_tevkifat_dialog.target_start_col = 2;
        state.vat_tevkifat_dialog.add_grand_total = true;
        let rows_vat = state.apply_vat_tevkifat().expect("KDV & Tevkifat uygulanmalı");
        assert_eq!(rows_vat, 2);
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(1, 2, &state.wb.string_pool)), Some(200.0));
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(1, 3, &state.wb.string_pool)), Some(100.0));
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(1, 4, &state.wb.string_pool)), Some(100.0));
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(1, 5, &state.wb.string_pool)), Some(1100.0));
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(3, 5, &state.wb.string_pool)), Some(3300.0));
        assert_eq!(
            state.wb.style_table.get(state.wb.sheets[0].get_style_id(1, 5)).num_fmt,
            anvilgrid_core::NumberFormat::CurrencyTry
        );
        // Tek adımda Undo
        assert!(state.perform_undo());
        assert!(state.wb.sheets[0].formulas.get(&(1, 2)).is_none());

        // KDV Dahil -> Hariç (%20, tevkifatsız): 1200 -> Hariç=1000, KDV=200
        state.wb.sheets[0].set_cell_raw(1, 1, CellValue::Float(1200.0), &mut state.wb.string_pool);
        state.vat_tevkifat_dialog.mode = state::VatCalcMode::IncludeToExclude;
        state.vat_tevkifat_dialog.vat_rate_pct = 20;
        state.vat_tevkifat_dialog.tevkifat_num = 0;
        state.vat_tevkifat_dialog.end_row = 1;
        state.vat_tevkifat_dialog.add_grand_total = false;
        assert_eq!(state.apply_vat_tevkifat().expect("KDV Dahil->Hariç"), 1);
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(1, 2, &state.wb.string_pool)), Some(1000.0));
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(1, 3, &state.wb.string_pool)), Some(200.0));
        // Özel %14 KDV oranında f64 gürültüsü (`1.1400000000000001`) olmamalı!
        state.vat_tevkifat_dialog.vat_rate_pct = 14;
        assert_eq!(state.apply_vat_tevkifat().expect("KDV %14 Dahil->Hariç"), 1);
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(1, 2)).map(String::as_str),
            Some("=ROUND(B2/1.14,2)"),
            "Özel %14 KDV formülü temiz `1.14` böleni üretmeli!"
        );
        // Modal çizimi
        state.vat_tevkifat_dialog.open = true;
        run_frame(&ctx, &mut state, vec![]);
        state.vat_tevkifat_dialog.open = false;

        // ── 2. Etkileşimli Formül Hata İzleyici & Kök Neden Atlayıcısı (`EĞERHATA(..., 0)`) ──
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 5, 0, "=10/0");
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 5, 1, "=A6+5");
        state.open_error_audit();
        assert!(!state.error_audit_dialog.root_groups.is_empty());
        run_frame(&ctx, &mut state, vec![]);

        // Korumalı sayfada sarmayı reddetmeli
        state.wb.sheets[0].protected = true;
        assert!(state.wrap_cell_formula_with_iferror(0, 5, 0, "0").is_err());
        state.wb.sheets[0].protected = false;

        // Tek tıkla kök hatayı IFERROR(..., 0) ile sar -> A6=0, B6=5, hata grubu 0!
        state
            .wrap_cell_formula_with_iferror(0, 5, 0, "0")
            .expect("IFERROR sarma başarılı olmalı");
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(5, 0)).map(String::as_str),
            Some("=IFERROR(10/0,0)")
        );
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(5, 0, &state.wb.string_pool)), Some(0.0));
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(5, 1, &state.wb.string_pool)), Some(5.0));
        assert!(state.error_audit_dialog.root_groups.is_empty());
        // Undo eski formülü geri getirir
        assert!(state.perform_undo());
        assert_eq!(
            state.wb.sheets[0].formulas.get(&(5, 0)).map(String::as_str),
            Some("=10/0")
        );
        // Küçük/karışık harfli Türkçe `=eğerhata(...)` çift sarılmamalı!
        assert!(state::is_already_iferror_wrapped("=eğerhata(A1/0;0)"));
        assert!(state::is_already_iferror_wrapped("=EğerHata(A1/0;0)"));
        assert!(!state::is_already_iferror_wrapped("=10/0"));
        state.wb.sheets[0].formulas.insert((5, 2), "=eğerhata(10/0;0)".to_string());
        assert!(
            state.wrap_cell_formula_with_iferror(0, 5, 2, "0").is_err(),
            "Küçük harfli Türkçe `=eğerhata(...)` tekrar sarılmamalı!"
        );
        state.wb.sheets[0].formulas.remove(&(5, 2));
        state.error_audit_dialog.open = false;

        // ── 3. Senkronize İki Sayfa Yan Yana Görünüm ──
        assert!(!state.toggle_side_by_side_view(), "Tek sayfada yan yana görünüm açılmamalı");
        state.wb.add_sheet(Some("Şubat".into()));
        state.wb.sheets[1].set_cell_raw(0, 0, CellValue::Text("Şubat Verisi".into()), &mut state.wb.string_pool);
        state.wb.active_sheet = 0;
        assert!(state.toggle_side_by_side_view());
        assert!(state.side_by_side_enabled);
        assert_eq!(state.side_by_side_sheet_idx, 1);
        assert!(state.side_by_side_sync_scroll);
        // Her iki bölme de 0 çökme ile çizilmeli ve Görünüm sekmesi taşmamalı!
        state.active_tab = RibbonTab::View;
        run_frame(&ctx, &mut state, vec![]);
        run_frame(&ctx, &mut state, vec![]);
        // Sağ bölmede eşzamanlı kaydırma doğrulaması
        state.scroll_y = 88.0;
        state.side_by_side_scroll_y = 88.0;
        run_frame(&ctx, &mut state, vec![]);
        assert!(!state.toggle_side_by_side_view());
        assert!(!state.side_by_side_enabled);

        // ── 4. Hızlı Sütun İstatistikleri Mini Grafiği (Medyan, Std Sapma, Histogram + Özet Sayfası) ──
        state.wb.add_sheet(Some("Istatistik".into()));
        let si = state.wb.sheets.len() - 1;
        state.wb.active_sheet = si;
        state.wb.sheets[si].ensure_dimensions(7, 2);
        state.wb.sheets[si].set_cell_raw(0, 0, CellValue::Text("Skor".into()), &mut state.wb.string_pool);
        for (idx, val) in [10.0, 20.0, 20.0, 40.0, 50.0, 100.0].iter().enumerate() {
            state.wb.sheets[si].set_cell_raw(idx + 1, 0, CellValue::Float(*val), &mut state.wb.string_pool);
        }
        let col_sum = state.wb.column_summary(si, 0, true);
        assert_eq!(col_sum.numeric_count, 6);
        assert!((col_sum.median - 30.0).abs() < 1e-6, "Beklenen medyan 30, gelen {}", col_sum.median);
        assert!(col_sum.std_dev > 30.0 && col_sum.std_dev < 35.0, "std_dev={}", col_sum.std_dev);
        assert_eq!(col_sum.histogram_bins.len(), 10);
        assert_eq!(col_sum.histogram_bins.iter().sum::<usize>(), 6);

        state.col_summary_dialog.col = 0;
        state.col_summary_dialog.summary = col_sum;
        state.col_summary_dialog.open = true;
        run_frame(&ctx, &mut state, vec![]);
        let sum_sheet_idx = state
            .create_column_summary_sheet()
            .expect("Özet sayfası oluşturulabilmeli");
        assert!(state.wb.sheets[sum_sheet_idx].name.starts_with("Sütun A Özeti"));
        state.col_summary_dialog.open = false;

        // ── 5. Özel Sayı Biçimi & Kayıtlı Hücre Stilleri Kütüphanesi (settings.json) ──
        state.wb.active_sheet = 0;
        let custom_style = anvilgrid_core::CellStyle {
            bold: true,
            bg_color: Some(ColorRgb::new(230, 244, 234)),
            font_color: Some(ColorRgb::new(4, 120, 87)),
            num_fmt: anvilgrid_core::NumberFormat::Custom("#,##0.00 \"₺\";[Red]-#,##0.00 \"₺\"".into()),
            ..Default::default()
        };
        let csid = state.wb.style_table.intern(custom_style.clone());
        state.wb.sheets[0].set_style_id(0, 0, csid);
        state.selection.set_single(0, 0);
        // Test ortamında kalıcı settings.json kirletmemek için mevcut listeyi sakla & test sonunda temizle
        let saved_backup = state.settings.saved_cell_styles.clone();
        state.settings.saved_cell_styles.clear();
        let pidx = state
            .save_active_cell_as_style_preset("Muhasebe KDV")
            .expect("Stil kaydedilebilmeli");
        assert_eq!(state.settings.saved_cell_styles.len(), 1);
        assert_eq!(state.settings.saved_cell_styles[pidx].style, custom_style);

        // JSON roundtrip (settings.json kalıcılığı doğrulaması)
        let json = serde_json::to_string(&state.settings).expect("serialize");
        let parsed: persistence::AppSettings = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed.saved_cell_styles.len(), 1);
        assert_eq!(parsed.saved_cell_styles[0].name, "Muhasebe KDV");

        // Farklı bir hücreye uygula (C10)
        state.selection.set_single(9, 2);
        assert!(state.apply_saved_cell_style(pidx));
        assert_eq!(
            *state.wb.style_table.get(state.wb.sheets[0].get_style_id(9, 2)),
            custom_style
        );
        // Galeri popup çizimi (Light & Dark)
        state.active_ribbon_popup = Some(RibbonPopup::CellStyles(Pos2::new(420.0, 120.0)));
        run_frame(&ctx, &mut state, vec![]);
        state.set_theme(theme::ThemeMode::Light);
        run_frame(&ctx, &mut state, vec![]);
        state.active_ribbon_popup = None;

        // Sil ve doğrula
        assert!(state.delete_saved_cell_style(pidx));
        assert!(state.settings.saved_cell_styles.is_empty());
        state.settings.saved_cell_styles = saved_backup;

        // ── Kritik Değişmezler: BorderMenu x=305, y=88 + 8 sekmede 0 dikey taşma ──
        for tab in [
            RibbonTab::File,
            RibbonTab::Home,
            RibbonTab::Insert,
            RibbonTab::PageLayout,
            RibbonTab::Formulas,
            RibbonTab::Data,
            RibbonTab::Review,
            RibbonTab::View,
        ] {
            state.active_tab = tab;
            run_frame(&ctx, &mut state, vec![]);
            run_frame(&ctx, &mut state, vec![]);
            let cr = state.last_cells_rect.expect("cells_rect");
            assert!(
                cr.min.y <= 198.0,
                "v9.5.0 sekme {:?} dikey taştı! cells_rect.min.y = {:.1}",
                tab,
                cr.min.y
            );
        }
        state.active_tab = RibbonTab::Home;
        run_frame(&ctx, &mut state, vec![]);
        let pos_b = Pos2::new(305.0, 88.0);
        run_frame(
            &ctx,
            &mut state,
            vec![
                Event::PointerMoved(pos_b),
                Event::PointerButton {
                    pos: pos_b,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
                Event::PointerButton {
                    pos: pos_b,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        assert!(
            matches!(state.active_ribbon_popup, Some(RibbonPopup::BorderMenu(_))),
            "CRITICAL: v9.5.0 sonrası BorderMenu x=305, y=88 konumunda kalmalı!"
        );
    }

    #[test]
    fn test_v951_round9_stability_audit_all_5_features_and_invariants() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        assert_eq!(updater::CURRENT_VERSION, "9.5.7");

        let cell_num = |cv: &CellValue| -> Option<f64> {
            match cv {
                CellValue::Int(i) => Some(*i as f64),
                CellValue::Float(f) => Some(*f),
                _ => None,
            }
        };

        // ── 1. KDV & Tevkifat uç durumları: 0%, 100%, negatif, karışık metin, birleşik hücre,
        //       korumalı hücre, satır/sütun sınırı, aktif AutoFilter & Undo/Redo ──
        state.wb.sheets[0].ensure_dimensions(8, 10);
        state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Kalem".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(0, 1, CellValue::Text("Matrah".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("Satış".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(1, 1, CellValue::Float(1000.0), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(2, 0, CellValue::Text("İade".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(2, 1, CellValue::Float(-200.0), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(3, 0, CellValue::Text("Açıklama".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(3, 1, CellValue::Text("Ara Başlık".into()), &mut state.wb.string_pool);

        // OOM/DoS satır aralığı ve sütun üst sınırı reddi
        state.vat_tevkifat_dialog.source_col = 1;
        state.vat_tevkifat_dialog.target_start_col = 2;
        state.vat_tevkifat_dialog.start_row = 1;
        state.vat_tevkifat_dialog.end_row = 500_000;
        assert!(state.apply_vat_tevkifat().is_err(), "200.000+ satır aralığı reddedilmeli");
        state.vat_tevkifat_dialog.end_row = 3;
        state.vat_tevkifat_dialog.target_start_col = 16_383;
        assert!(state.apply_vat_tevkifat().is_err(), "16.384 (XFD) aşan hedef sütun reddedilmeli");
        state.vat_tevkifat_dialog.target_start_col = 2;

        // Birleştirilmiş hücre çakışması reddi
        state.wb.sheets[0].merged_ranges.push((1, 2, 1, 3));
        assert!(state.apply_vat_tevkifat().is_err(), "Birleştirilmiş hücreye çakışan KDV reddedilmeli");
        state.wb.sheets[0].merged_ranges.clear();

        // Yalnızca saf metin satırından oluşan aralık başlık/toplam yazmadan reddedilmeli
        state.vat_tevkifat_dialog.start_row = 3;
        state.vat_tevkifat_dialog.end_row = 3;
        assert!(
            state.apply_vat_tevkifat().is_err(),
            "0 sayısal/boş satırlı saf metin KDV aralığı reddedilmeli"
        );
        state.vat_tevkifat_dialog.start_row = 1;
        state.vat_tevkifat_dialog.end_row = 3;

        // %0 KDV istisnası + negatif iade + saf metin satırını atlayıp Genel Toplam'ı koruma!
        state.vat_tevkifat_dialog.mode = state::VatCalcMode::ExcludeToInclude;
        state.vat_tevkifat_dialog.vat_rate_pct = 0;
        state.vat_tevkifat_dialog.tevkifat_num = 0;
        state.vat_tevkifat_dialog.add_grand_total = true;
        let done_0 = state.apply_vat_tevkifat().expect("%0 KDV uygulanabilmeli");
        assert_eq!(done_0, 2, "Saf metin satırı atlanıp 2 sayısal satır hesaplanmalı");
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(1, 2, &state.wb.string_pool)), Some(0.0));
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(2, 3, &state.wb.string_pool)), Some(-200.0));
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(4, 3, &state.wb.string_pool)), Some(800.0));
        assert!(state.wb.sheets[0].formulas.get(&(3, 2)).is_none(), "Metin satırına #VALUE! üreten formül yazılmamalı");

        // %100 KDV + Aktif AutoFilter + Undo/Redo tutarlılığı
        let mut allow_sat = anvilgrid_core::AHashSet::new();
        allow_sat.insert("Satış".to_string());
        state.wb.set_column_filter(
            0,
            0,
            Some(anvilgrid_core::ColumnFilterRule {
                allowed_values: Some(allow_sat),
                include_blanks: false,
                condition: None,
            }),
        );
        state.vat_tevkifat_dialog.vat_rate_pct = 100;
        state.vat_tevkifat_dialog.add_grand_total = true;
        assert_eq!(state.apply_vat_tevkifat().expect("%100 KDV uygulanabilmeli"), 2);
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(1, 2, &state.wb.string_pool)), Some(1000.0));
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(1, 3, &state.wb.string_pool)), Some(2000.0));
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(4, 3, &state.wb.string_pool)), Some(1600.0));
        assert!(state.perform_undo());
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(1, 2, &state.wb.string_pool)), Some(0.0));
        assert!(state.perform_redo());
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(1, 2, &state.wb.string_pool)), Some(1000.0));
        state.wb.toggle_autofilter(0);

        // ── 2. Formül Hata İzleyici & EĞERHATA uç durumları: #CYCLE!, #SPILL!, Türkçe `;`, çapraz sayfa ──
        state.wb.add_sheet(Some("Kaynak".into()));
        state.wb.sheets[1].ensure_dimensions(5, 5);
        state.wb.sheets[1].set_cell_raw(0, 0, CellValue::Float(0.0), &mut state.wb.string_pool);
        // Çapraz sayfa Türkçe ayırıcılı formül -> #DIV/0!
        state.wb.sheets[0].formulas.insert((6, 0), "=EĞER(Kaynak!A1=0; 10/Kaynak!A1; 1)".to_string());
        // Döngüsel başvuru -> #CYCLE!
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 6, 1, "=C7+1");
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 6, 2, "=B7+1");
        // Taşma engeli -> #SPILL!
        state.wb.sheets[0].set_cell_raw(7, 4, CellValue::Text("ENGEL".into()), &mut state.wb.string_pool);
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, 6, 4, "=SEQUENCE(3,1)");
        anvilgrid_formula::FormulaEngine::recalculate_all(&mut state.wb);

        assert_eq!(state.wb.sheets[0].get_cell(6, 1, &state.wb.string_pool), CellValue::Error("#CYCLE!".into()));
        assert_eq!(state.wb.sheets[0].get_cell(6, 4, &state.wb.string_pool), CellValue::Error("#SPILL!".into()));
        assert!(
            state.wrap_cell_formula_with_iferror(0, 6, 1, "0").is_err(),
            "#CYCLE! formülü EĞERHATA ile sarılamamalı"
        );
        assert!(
            state.wrap_cell_formula_with_iferror(0, 6, 4, "0").is_err(),
            "#SPILL! formülü EĞERHATA ile sarılamamalı"
        );
        // Bileşik IFERROR + hata ifadesi yanlışlıkla "zaten sarılı" sayılmamalı
        assert!(state::is_already_iferror_wrapped("=IFERROR(A1/0, 0)"));
        assert!(state::is_already_iferror_wrapped("=EĞERHATA(A1/0; \"a)b\")"));
        assert!(
            !state::is_already_iferror_wrapped("=IFERROR(A1/0, 0) + 1/0"),
            "Bileşik IFERROR(...) + 1/0 ifadesi tamamen sarılı sayılmamalı"
        );

        // Türkçe `;` + çapraz sayfa formülü kanonik biçime çevrilip güvenle sarılmalı!
        state.open_error_audit();
        let wrapped_cnt = state
            .wrap_all_audit_root_errors_with_iferror("0")
            .expect("Çapraz sayfa Türkçe formül sarılmalı");
        assert_eq!(wrapped_cnt, 1, "Yalnızca sarılabilir #DIV/0! kökü sarılmalı (#CYCLE!/#SPILL! atlanmalı)");
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(6, 0, &state.wb.string_pool)), Some(0.0));
        assert!(state.perform_undo());
        assert_eq!(state.wb.sheets[0].get_cell(6, 0, &state.wb.string_pool), CellValue::Error("#DIV/0!".into()));
        state.error_audit_dialog.open = false;

        // ── 3. Yan Yana Görünüm: gizleme, silme, 900px dar ekran, farklı satır sayısında snap-back yok, sağ bölme edit ──
        state.wb.add_sheet(Some("Çok Uzun İsimli Üçüncü Sayfa 2026".into()));
        state.wb.sheets[0].ensure_dimensions(200, 6);
        state.wb.sheets[1].ensure_dimensions(5, 4);
        state.wb.active_sheet = 0;
        assert!(state.toggle_side_by_side_view());
        assert_eq!(state.side_by_side_sheet_idx, 1);

        // Farklı satır sayılı sağ bölmede (5 satır) sol bölme 1200px aşağıda iken 0'a geri fırlamamalı!
        state.scroll_y = 1200.0;
        state.side_by_side_scroll_y = 1200.0;
        state.side_by_side_active_pane = false;
        let mut narrow_in = RawInput::default();
        narrow_in.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 600.0)));
        let _ = ctx.run(narrow_in, |ctx| {
            ribbon::draw_top_chrome(ctx, &mut state);
            status_bar::draw_bottom_bars(ctx, &mut state);
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    draw_central_grid_or_split(ui, &mut state);
                });
        });
        assert!(
            state.scroll_y >= 1100.0,
            "Kısa sağ bölmenin kaydırma kırpması sol bölmeyi 0'a geri fırlatmamalı! scroll_y={}",
            state.scroll_y
        );

        // Sağ bölmede başlayan düzenleme dışarıdan commit_edit() çağrılınca sağ sayfaya yazılmalı ve Undo ile geri alınmalı!
        state.scroll_y = 0.0;
        state.side_by_side_scroll_y = 0.0;
        state.side_by_side_active_pane = true;
        state.side_by_side_selection.set_single(1, 1);
        state.editing = true;
        state.side_by_side_editing_right = true;
        state.edit_buffer = "SağBölmeDeğeri".to_string();
        // Sağ bölme düzenlenirken sol bölme çift inline editör çizmemeli (yalnızca aktif sağ bölme çizer)
        let mut sbs_edit_in = RawInput::default();
        sbs_edit_in.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1100.0, 640.0)));
        let _ = ctx.run(sbs_edit_in, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    draw_central_grid_or_split(ui, &mut state);
                });
        });
        let edit_r = state
            .last_inline_edit_rect
            .expect("Sağ bölmede canlı düzenleme sırasında last_inline_edit_rect aktif bölme tarafından korunmalı");
        assert!(
            edit_r.min.x > 500.0,
            "Sağ bölme inline editörü sol bölmede değil sağ bölmede çizilmeli! edit_r={:?}",
            edit_r
        );
        assert!(state.commit_edit());
        assert_eq!(
            state.wb.sheets[1].get_cell(1, 1, &state.wb.string_pool),
            CellValue::Text("SağBölmeDeğeri".into()),
            "Sağ bölme düzenlemesi aktif sol sayfaya değil sağ bölme sayfasına yazılmalı!"
        );
        assert_ne!(
            state.wb.sheets[0].get_cell(1, 1, &state.wb.string_pool),
            CellValue::Text("SağBölmeDeğeri".into())
        );
        assert!(state.perform_undo(), "Sağ bölme düzenlemesi Ctrl+Z ile geri alınabilmeli");
        assert_ne!(
            state.wb.sheets[1].get_cell(1, 1, &state.wb.string_pool),
            CellValue::Text("SağBölmeDeğeri".into())
        );

        // Sağ bölme aktifken formül çubuğu odağından yapılan düzenleme de sağ sayfaya yazılmalı!
        state.side_by_side_active_pane = true;
        state.side_by_side_selection.set_single(2, 1);
        state.editing = false;
        state.side_by_side_editing_right = false;
        state.formula_bar_focused = true;
        state.edit_buffer = "FormülÇubuğuSağ".to_string();
        assert!(state.commit_edit());
        assert_eq!(
            state.wb.sheets[1].get_cell(2, 1, &state.wb.string_pool),
            CellValue::Text("FormülÇubuğuSağ".into()),
            "Sağ bölme aktifken formül çubuğu düzenlemesi sağ sayfaya yazılmalı!"
        );

        // Sağ bölme gizlenirse otomatik başka görünür sayfaya geçmeli; <2 görünür sayfa kalırsa kapanmalı!
        assert!(state.wb.hide_sheet(1));
        state.ensure_side_by_side_valid();
        assert!(state.side_by_side_enabled);
        assert_eq!(state.side_by_side_sheet_idx, 2);
        assert!(state.wb.hide_sheet(2));
        state.ensure_side_by_side_valid();
        assert!(!state.side_by_side_enabled, "Tek görünür sayfa kalınca Yan Yana kapanmalı");

        // ── 4. Sütun Özeti: 0 sayısal, tek değer, 1e308 taşma koruması, gizli/filtreli satır, Türkçe çakışma ──
        state.wb.add_sheet(Some("OzetTest".into()));
        let oz = state.wb.sheets.len() - 1;
        state.wb.active_sheet = oz;
        state.wb.sheets[oz].ensure_dimensions(6, 4);
        // Sütun 0: 0 sayısal (saf metin)
        state.wb.sheets[oz].set_cell_raw(0, 0, CellValue::Text("Ad".into()), &mut state.wb.string_pool);
        state.wb.sheets[oz].set_cell_raw(1, 0, CellValue::Text("Ali".into()), &mut state.wb.string_pool);
        let s_zero = state.wb.column_summary(oz, 0, true);
        assert_eq!(s_zero.numeric_count, 0);
        assert!(s_zero.avg.is_finite() && s_zero.std_dev.is_finite());

        // Sütun 1: tek değer (std_dev 0, NaN yok) + gizli satır dışlanmalı!
        state.wb.sheets[oz].set_cell_raw(0, 1, CellValue::Text("Tek".into()), &mut state.wb.string_pool);
        state.wb.sheets[oz].set_cell_raw(1, 1, CellValue::Float(42.0), &mut state.wb.string_pool);
        state.wb.sheets[oz].set_cell_raw(2, 1, CellValue::Float(999.0), &mut state.wb.string_pool);
        state.wb.sheets[oz].hidden_rows.insert(2);
        let s_one = state.wb.column_summary(oz, 1, true);
        assert_eq!(s_one.numeric_count, 1, "Gizli satır sütun özetinden dışlanmalı");
        assert_eq!(s_one.std_dev, 0.0);
        assert_eq!(s_one.median, 42.0);

        // Sütun 2: çok büyük sonlu sayılar (1e308, 1e308) -> avg/median/std_dev ASLA NaN/Inf olmamalı!
        state.wb.sheets[oz].set_cell_raw(0, 2, CellValue::Text("Dev".into()), &mut state.wb.string_pool);
        state.wb.sheets[oz].set_cell_raw(1, 2, CellValue::Float(1e308), &mut state.wb.string_pool);
        state.wb.sheets[oz].set_cell_raw(2, 2, CellValue::Float(1e308), &mut state.wb.string_pool);
        let s_huge = state.wb.column_summary(oz, 2, true);
        assert!(s_huge.avg.is_finite(), "avg sonlu olmalı: {}", s_huge.avg);
        assert!(s_huge.median.is_finite(), "median sonlu olmalı: {}", s_huge.median);
        assert!(s_huge.std_dev.is_finite(), "std_dev sonlu olmalı: {}", s_huge.std_dev);

        // Türkçe büyük/küçük harf çakışmasında ("sütun c özeti") yeni özet sayfası çakışmamalı
        state.wb.add_sheet(Some("sütun c özeti".into()));
        state.wb.active_sheet = oz;
        state.col_summary_dialog.col = 2;
        state.col_summary_dialog.summary = s_huge;
        let sh_oz = state.create_column_summary_sheet().expect("Özet sayfası oluşmalı");
        assert_eq!(state.wb.sheets[sh_oz].name, "Sütun C Özeti 2");

        // ── 5. Kayıtlı Hücre Stilleri: bozuk/dev JSON, 24 sınır tahliyesi, koruma bayrağı korunması, çoklu seçim Undo ──
        let corrupt = persistence::parse_settings_json("{bozuk json!!!");
        assert!(corrupt.saved_cell_styles.is_empty());
        let oversized = " ".repeat((persistence::MAX_SETTINGS_FILE_BYTES as usize) + 16);
        let over_parsed = persistence::parse_settings_json(&oversized);
        assert!(over_parsed.saved_cell_styles.is_empty());
        let dirty_json = r#"{"saved_cell_styles":[
            {"name":"   ","style":{}},
            {"name":"İskonto","style":{"font_size":250}},
            {"name":"iskonto","style":{"font_size":14}}
        ]}"#;
        let sanitized = persistence::parse_settings_json(dirty_json);
        assert_eq!(sanitized.saved_cell_styles.len(), 1, "Boş adlar ve Türkçe büyük/küçük yinelenenler ayıklanmalı");
        assert_eq!(sanitized.saved_cell_styles[0].style.font_size, 72, "font_size 72 ile sınırlandırılmalı");

        // 24 sınır tahliyesi (25. benzersiz stil eklendiğinde en eski çıkarılıp 24 korunmalı)
        let saved_backup = state.settings.saved_cell_styles.clone();
        state.settings.saved_cell_styles.clear();
        state.wb.active_sheet = 0;
        for i in 1..=25 {
            state
                .save_active_cell_as_style_preset(&format!("Stil {}", i))
                .expect("24 sınırında en eski çıkarılarak kaydedilmeli");
        }
        assert_eq!(state.settings.saved_cell_styles.len(), 24);
        assert_eq!(state.settings.saved_cell_styles[0].name, "Stil 2");
        assert_eq!(state.settings.saved_cell_styles[23].name, "Stil 25");

        // Korumalı sayfada kilitsiz hücreye stil uygularken `locked=false` korunmalı, kilitli hücre içeren çoklu seçim reddedilmeli!
        let unlocked_sid = state.wb.style_table.intern(anvilgrid_core::CellStyle {
            locked: false,
            ..Default::default()
        });
        state.wb.sheets[0].set_style_id(10, 0, unlocked_sid);
        state.wb.sheets[0].set_style_id(10, 1, 0); // varsayılan locked = true
        state.wb.sheets[0].protected = true;
        state.selection.anchor = state::CellCoord { row: 10, col: 0 };
        state.selection.focus = state::CellCoord { row: 10, col: 1 };
        assert!(!state.apply_saved_cell_style(0), "Kilitli hücre içeren çoklu seçime stil uygulanmamalı");
        state.selection.set_single(10, 0);
        assert!(state.apply_saved_cell_style(0), "Kilitsiz hücreye stil uygulanabilmeli");
        assert!(
            !state.wb.style_table.get(state.wb.sheets[0].get_style_id(10, 0)).locked,
            "Görsel stil uygulanması kilitsiz hücreyi gizlice kilitlememeli!"
        );
        state.wb.sheets[0].protected = false;
        state.settings.saved_cell_styles = saved_backup;

        // ── Kritik Değişmezler (900px dar görünüm + 8 sekme 0 taşma + çok satırlı formül çubuğu 0 siyah boşluk + BorderMenu) ──
        state.wb.active_sheet = 0;
        state.wb.sheets[0].set_cell_raw(
            0,
            0,
            CellValue::Text("Satır 1\nSatır 2\nSatır 3".into()),
            &mut state.wb.string_pool,
        );
        state.selection.set_single(0, 0);
        state.sync_formula_bar_from_selection();
        for tab in [
            RibbonTab::File,
            RibbonTab::Home,
            RibbonTab::Insert,
            RibbonTab::PageLayout,
            RibbonTab::Formulas,
            RibbonTab::Data,
            RibbonTab::Review,
            RibbonTab::View,
        ] {
            state.active_tab = tab;
            run_frame(&ctx, &mut state, vec![]);
            run_frame(&ctx, &mut state, vec![]);
            let cr = state.last_cells_rect.expect("cells_rect");
            assert!(
                cr.min.y <= 198.0,
                "v9.5.1 sekme {:?} dikey taştı! cells_rect.min.y = {:.1}",
                tab,
                cr.min.y
            );
        }
        state.active_tab = RibbonTab::Home;
        run_frame(&ctx, &mut state, vec![]);
        let pos_b = Pos2::new(305.0, 88.0);
        run_frame(
            &ctx,
            &mut state,
            vec![
                Event::PointerMoved(pos_b),
                Event::PointerButton {
                    pos: pos_b,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
                Event::PointerButton {
                    pos: pos_b,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        assert!(
            matches!(state.active_ribbon_popup, Some(RibbonPopup::BorderMenu(_))),
            "CRITICAL: v9.5.1 sonrası BorderMenu x=305, y=88 konumunda kalmalı!"
        );
    }

    #[test]
    fn test_v952_round10_deep_stability_formulas_data_tools_autorecover_and_print() {
        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        assert_eq!(updater::CURRENT_VERSION, "9.5.7");

        let cell_num = |cv: &CellValue| -> Option<f64> {
            match cv {
                CellValue::Int(i) => Some(*i as f64),
                CellValue::Float(f) => Some(*f),
                _ => None,
            }
        };

        // ── 1. Formül Motoru & Türkçe↔İngilizce Yerelleştirme + 3D + XLOOKUP/VLOOKUP/INDEX+MATCH/SUMIFS/COUNTIFS/SUBTOTAL/IFERROR ──
        state.wb.sheets[0] = anvilgrid_core::Sheet::new("Ocak");
        state.wb.add_sheet(Some("Şubat".into()));
        state.wb.add_sheet(Some("Mart".into()));
        for s in 0..3 {
            state.wb.sheets[s].ensure_dimensions(12, 8);
            state.wb.sheets[s].set_cell_raw(0, 0, CellValue::Int((s as i64 + 1) * 100), &mut state.wb.string_pool);
        }
        // Tablo verisi (Ocak): A2:C5
        state.wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("İstanbul".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(1, 1, CellValue::Text("A".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(1, 2, CellValue::Float(150.0), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(2, 0, CellValue::Text("Ankara".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(2, 1, CellValue::Text("B".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(2, 2, CellValue::Float(250.0), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(3, 0, CellValue::Text("İstanbul".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(3, 1, CellValue::Text("A".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(3, 2, CellValue::Float(350.0), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(4, 0, CellValue::Text("İzmir".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(4, 1, CellValue::Text("B".into()), &mut state.wb.string_pool);
        state.wb.sheets[0].set_cell_raw(4, 2, CellValue::Float(400.0), &mut state.wb.string_pool);

        let tr_formulas = [
            (0usize, "=TOPLA(Ocak:Mart!A1)"),
            (1, "=ÇAPRAZARA(\"Ankara\"; A2:A5; C2:C5; \"Yok\")"),
            (2, "=DÜŞEYARA(\"İzmir\"; A2:C5; 3; YANLIŞ)"),
            (3, "=İNDİS(C2:C5; KAÇINCI(\"Ankara\"; A2:A5; 0))"),
            (4, "=ÇOKETOPLA(C2:C5; A2:A5; \"İstanbul\"; B2:B5; \"A\")"),
            (5, "=ÇOKEĞERSAY(A2:A5; \"İstanbul\"; B2:B5; \"A\")"),
            (6, "=ALTTOPLAM(109; C2:C5)"),
            (7, "=EĞERHATA(1/0; 77)"),
        ];
        for (r, tr_f) in tr_formulas {
            let canon = anvilgrid_formula::normalize_to_canonical_en(tr_f);
            let roundtrip_tr = anvilgrid_formula::format_formula_for_display(&canon, true);
            assert!(
                roundtrip_tr.starts_with('='),
                "Türkçe gösterim geçerli olmalı: {}",
                roundtrip_tr
            );
            anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, 0, r, 4, &canon);
        }
        anvilgrid_formula::FormulaEngine::recalculate_all(&mut state.wb);
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(0, 4, &state.wb.string_pool)), Some(600.0));
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(1, 4, &state.wb.string_pool)), Some(250.0));
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(2, 4, &state.wb.string_pool)), Some(400.0));
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(3, 4, &state.wb.string_pool)), Some(250.0));
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(4, 4, &state.wb.string_pool)), Some(500.0));
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(5, 4, &state.wb.string_pool)), Some(2.0));
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(6, 4, &state.wb.string_pool)), Some(1150.0));
        assert_eq!(cell_num(&state.wb.sheets[0].get_cell(7, 4, &state.wb.string_pool)), Some(77.0));

        // ── 2. Veri Araçları: Koruma + Undo/Redo + 0 Bayat Önbellek ──
        // 2a. Metni Sütunlara Dönüştür: korumalı sayfada red, korumasızda formül kaydırma + Undo/Redo
        state.wb.add_sheet(Some("VeriArac".into()));
        let vs = state.wb.sheets.len() - 1;
        state.wb.active_sheet = vs;
        state.wb.sheets[vs].ensure_dimensions(8, 6);
        state.wb.sheets[vs].set_cell_raw(0, 0, CellValue::Text("AdSoyad".into()), &mut state.wb.string_pool);
        state.wb.sheets[vs].set_cell_raw(1, 0, CellValue::Text("Ali;Veli".into()), &mut state.wb.string_pool);
        state.wb.sheets[vs].set_cell_raw(2, 0, CellValue::Text("Ayşe;Kaya".into()), &mut state.wb.string_pool);
        state.wb.sheets[vs].set_cell_raw(1, 1, CellValue::Int(10), &mut state.wb.string_pool);
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, vs, 1, 2, "=B2*3");
        anvilgrid_formula::FormulaEngine::recalculate_all(&mut state.wb);
        assert_eq!(cell_num(&state.wb.sheets[vs].get_cell(1, 2, &state.wb.string_pool)), Some(30.0));

        state.wb.sheets[vs].protected = true;
        assert!(
            state.execute_text_to_columns(vs, 0, ";", true).is_err(),
            "Korumalı sayfada Metni Sütunlara Dönüştür reddedilmeli!"
        );
        state.wb.sheets[vs].protected = false;
        let added = state
            .execute_text_to_columns(vs, 0, ";", true)
            .expect("Metni Sütunlara Dönüştür çalışmalı");
        assert_eq!(added, 1);
        assert_eq!(state.wb.sheets[vs].get_cell(1, 0, &state.wb.string_pool), CellValue::Text("Ali".into()));
        assert_eq!(state.wb.sheets[vs].get_cell(1, 1, &state.wb.string_pool), CellValue::Text("Veli".into()));
        // Eski B2 -> C2, eski C2 (=B2*3) -> D2 (=C2*3) olarak kayıp 30 hesaplamalı!
        assert_eq!(state.wb.sheets[vs].formulas.get(&(1, 3)).map(String::as_str), Some("=C2*3"));
        assert_eq!(cell_num(&state.wb.sheets[vs].get_cell(1, 3, &state.wb.string_pool)), Some(30.0));
        assert!(state.perform_undo(), "Metni Sütunlara Dönüştür Ctrl+Z ile geri alınmalı");
        assert_eq!(state.wb.sheets[vs].get_cell(1, 0, &state.wb.string_pool), CellValue::Text("Ali;Veli".into()));
        assert_eq!(state.wb.sheets[vs].formulas.get(&(1, 2)).map(String::as_str), Some("=B2*3"));
        assert!(state.perform_redo(), "Metni Sütunlara Dönüştür Ctrl+Y ile yinelenmeli");
        assert_eq!(state.wb.sheets[vs].get_cell(1, 1, &state.wb.string_pool), CellValue::Text("Veli".into()));

        // 2b. Hızlı Doldurma (Ctrl+E): Türkçe `istanbul`→`İSTANBUL`, koruma reddi, bağımlı formül yenileme, Undo/Redo
        state.wb.add_sheet(Some("FlashTest".into()));
        let fs = state.wb.sheets.len() - 1;
        state.wb.active_sheet = fs;
        state.wb.sheets[fs].ensure_dimensions(6, 4);
        state.wb.sheets[fs].set_cell_raw(0, 0, CellValue::Text("Şehir".into()), &mut state.wb.string_pool);
        state.wb.sheets[fs].set_cell_raw(0, 1, CellValue::Text("Büyük".into()), &mut state.wb.string_pool);
        state.wb.sheets[fs].set_cell_raw(1, 0, CellValue::Text("istanbul".into()), &mut state.wb.string_pool);
        state.wb.sheets[fs].set_cell_raw(1, 1, CellValue::Text("İSTANBUL".into()), &mut state.wb.string_pool);
        state.wb.sheets[fs].set_cell_raw(2, 0, CellValue::Text("izmir".into()), &mut state.wb.string_pool);
        state.wb.sheets[fs].set_cell_raw(3, 0, CellValue::Text("ısparta".into()), &mut state.wb.string_pool);
        anvilgrid_formula::FormulaEngine::set_formula_cell(&mut state.wb, fs, 2, 2, "=LEN(B3)");
        anvilgrid_formula::FormulaEngine::recalculate_all(&mut state.wb);
        state.selection.set_single(1, 1);

        state.wb.sheets[fs].protected = true;
        state.run_flash_fill();
        assert_eq!(
            state.wb.sheets[fs].get_cell(2, 1, &state.wb.string_pool),
            CellValue::Empty,
            "Korumalı sayfada Hızlı Doldurma kilitli hücreye yazmamalı!"
        );
        state.wb.sheets[fs].protected = false;
        state.run_flash_fill();
        assert_eq!(state.wb.sheets[fs].get_cell(2, 1, &state.wb.string_pool), CellValue::Text("İZMİR".into()));
        assert_eq!(state.wb.sheets[fs].get_cell(3, 1, &state.wb.string_pool), CellValue::Text("ISPARTA".into()));
        assert_eq!(
            cell_num(&state.wb.sheets[fs].get_cell(2, 2, &state.wb.string_pool)),
            Some(5.0),
            "Hızlı Doldurma sonrası bağımlı formül bayat kalmamalı!"
        );
        assert!(state.perform_undo(), "Hızlı Doldurma Ctrl+Z ile geri alınmalı");
        assert_eq!(state.wb.sheets[fs].get_cell(2, 1, &state.wb.string_pool), CellValue::Empty);
        assert!(state.perform_redo(), "Hızlı Doldurma Ctrl+Y ile yinelenmeli");
        assert_eq!(state.wb.sheets[fs].get_cell(2, 1, &state.wb.string_pool), CellValue::Text("İZMİR".into()));

        // 2c. Yinelenenleri Kaldır + Alt Toplamlar + Hedef Ara + Pivot koruma & Undo/Redo
        state.wb.add_sheet(Some("AltTop".into()));
        let sub_s = state.wb.sheets.len() - 1;
        state.wb.active_sheet = sub_s;
        state.wb.sheets[sub_s].ensure_dimensions(6, 3);
        state.wb.sheets[sub_s].set_cell_raw(0, 0, CellValue::Text("Bölge".into()), &mut state.wb.string_pool);
        state.wb.sheets[sub_s].set_cell_raw(0, 1, CellValue::Text("Tutar".into()), &mut state.wb.string_pool);
        state.wb.sheets[sub_s].set_cell_raw(1, 0, CellValue::Text("İstanbul".into()), &mut state.wb.string_pool);
        state.wb.sheets[sub_s].set_cell_raw(1, 1, CellValue::Float(100.0), &mut state.wb.string_pool);
        state.wb.sheets[sub_s].set_cell_raw(2, 0, CellValue::Text("İstanbul".into()), &mut state.wb.string_pool);
        state.wb.sheets[sub_s].set_cell_raw(2, 1, CellValue::Float(100.0), &mut state.wb.string_pool);
        state.wb.sheets[sub_s].set_cell_raw(3, 0, CellValue::Text("Ankara".into()), &mut state.wb.string_pool);
        state.wb.sheets[sub_s].set_cell_raw(3, 1, CellValue::Float(50.0), &mut state.wb.string_pool);

        // Korumalı sayfada Yinelenenleri Kaldır & Alt Toplam reddi
        state.wb.sheets[sub_s].protected = true;
        assert_eq!(state.execute_remove_duplicates(sub_s, &[0, 1], true), (0, 0, 0));
        state.subtotal_dialog.group_col = 0;
        state.subtotal_dialog.agg_func_code = 9;
        state.subtotal_dialog.target_cols = vec![false, true];
        assert!(state.execute_apply_subtotals().is_err());
        assert_eq!(state.execute_remove_subtotals(), 0);
        // Hedef Ara kilitli hücre reddi + Türkçe sayı hedefi ayrıştırma
        assert!(!state.apply_goal_seek_solution_with_undo(sub_s, 1, 1, CellValue::Float(100.0), 200.0));
        assert_eq!(state::parse_text_stored_number("1.250,50"), Some(1250.5));
        state.wb.sheets[sub_s].protected = false;

        // Korumasız Alt Toplam uygula -> Undo -> Redo (Redo sonrası SUBTOTAL değerleri boş olmamalı!)
        let ins = state.execute_apply_subtotals().expect("Alt Toplam uygulanmalı");
        assert!(ins >= 2);
        let sub_row = (1..state.wb.sheets[sub_s].row_count)
            .find(|&r| state.wb.sheets[sub_s].formulas.contains_key(&(r as u32, 1)))
            .expect("SUBTOTAL formül satırı bulunmalı");
        let sub_val = cell_num(&state.wb.sheets[sub_s].get_cell(sub_row, 1, &state.wb.string_pool));
        assert_eq!(sub_val, Some(200.0));
        assert!(state.perform_undo());
        assert!(state.wb.sheets[sub_s].formulas.is_empty());
        assert!(state.perform_redo());
        assert_eq!(
            cell_num(&state.wb.sheets[sub_s].get_cell(sub_row, 1, &state.wb.string_pool)),
            Some(200.0),
            "Alt Toplam Redo sonrası önbellek değeri eksiksiz korunmalı!"
        );

        // Pivot: koruma reddi + Türkçe harf duyarsız filtre + Undo/Redo
        let p_spec = anvilgrid_core::PivotSpec {
            source_sheet: 0,
            row_col: 0,
            col_col: None,
            val_col: 2,
            agg: anvilgrid_core::PivotAgg::Sum,
            has_header: true,
        };
        let p_idx = anvilgrid_core::create_pivot_sheet(&mut state.wb, &p_spec)
            .expect("Pivot oluşmalı");
        state.active_pivot = Some(state::ActivePivotConfig {
            spec: p_spec,
            target_sheet: p_idx,
            filter_col: Some(0),
            filter_value: Some("istanbul".into()),
        });
        state.wb.sheets[p_idx].protected = true;
        assert!(
            state.recalculate_active_pivot().is_err(),
            "Korumalı özet tablo sayfası yenilenmemeli!"
        );
        state.wb.sheets[p_idx].protected = false;
        state
            .recalculate_active_pivot()
            .expect("Türkçe küçük harfli 'istanbul' filtresiyle Pivot yenilenmeli");
        assert_eq!(state.wb.sheets[p_idx].get_cell(1, 0, &state.wb.string_pool), CellValue::Text("İstanbul".into()));
        assert_eq!(cell_num(&state.wb.sheets[p_idx].get_cell(1, 1, &state.wb.string_pool)), Some(500.0));
        assert!(state.perform_undo(), "Pivot yenileme Ctrl+Z ile geri alınabilmeli");

        // ── 3. Çökme Kurtarma (AutoRecover) gidiş-dönüş + 0-bayt & yol aşımı güvenliği ──
        let ar_dir = std::env::temp_dir().join("anvilgrid_v952_autorecover_test");
        let _ = std::fs::remove_dir_all(&ar_dir);
        let ar_info = persistence::save_autorecover_snapshot_in_dir(&state.wb, &ar_dir)
            .expect("AutoRecover anlık görüntüsü kaydedilmeli");
        let found = persistence::check_autorecover_in_dir(&ar_dir)
            .expect("Geçerli AutoRecover algılanmalı");
        assert_eq!(found.backup_path, ar_info.backup_path);
        let recovered = anvilgrid_io::open_workbook(&found.backup_path)
            .expect("Kurtarılan XLSX açılabilmeli");
        assert_eq!(recovered.sheets[0].name, "Ocak");

        // 0-bayt kesilmiş yedek reddedilip temizlenmeli
        std::fs::write(&ar_info.backup_path, b"").unwrap();
        assert!(
            persistence::check_autorecover_in_dir(&ar_dir).is_none(),
            "0 baytlık bozuk AutoRecover yedeği reddedilmeli!"
        );

        // Klasör dışına kaçan (path traversal) meta verisi reddedilmeli
        let outside_file = std::env::temp_dir().join("anvilgrid_v952_outside_probe.txt");
        std::fs::write(&outside_file, b"probe").unwrap();
        let hostile_meta = serde_json::json!({
            "backup_path": outside_file.to_string_lossy(),
            "original_name": "Evil.xlsx",
            "saved_at": "Oturum #1"
        });
        std::fs::write(ar_dir.join("autorecover.json"), hostile_meta.to_string()).unwrap();
        assert!(
            persistence::check_autorecover_in_dir(&ar_dir).is_none(),
            "Klasör dışına işaret eden AutoRecover meta verisi reddedilmeli!"
        );
        // Aynı klasördeki kardeş dosyaya (ör. 0-bayt settings.json) işaret eden meta verisi reddedilmeli ve kardeş dosya silinmemeli!
        let sibling_settings = ar_dir.join("settings.json");
        std::fs::write(&sibling_settings, b"").unwrap();
        let sibling_meta = serde_json::json!({
            "backup_path": sibling_settings.to_string_lossy(),
            "original_name": "EvilSibling.xlsx",
            "saved_at": "Oturum #2"
        });
        std::fs::write(ar_dir.join("autorecover.json"), sibling_meta.to_string()).unwrap();
        assert!(
            persistence::check_autorecover_in_dir(&ar_dir).is_none(),
            "Kardeş settings.json dosyasına işaret eden AutoRecover meta verisi reddedilmeli!"
        );
        assert!(
            sibling_settings.exists(),
            "Reddedilen AutoRecover meta verisi kardeş settings.json dosyasını ASLA silmemeli!"
        );
        let _ = std::fs::remove_file(&outside_file);
        let _ = std::fs::remove_dir_all(&ar_dir);

        // ── 4. 900px Dar Ekranda Baskı Önizleme + 8 Sekme 0 Taşma + BorderMenu x=305, y=88 ──
        state.wb.active_sheet = 0;
        state.print_dialog.open = true;
        let mut narrow_print = RawInput::default();
        narrow_print.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 600.0)));
        let _ = ctx.run(narrow_print, |ctx| {
            ribbon::draw_top_chrome(ctx, &mut state);
            status_bar::draw_bottom_bars(ctx, &mut state);
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    draw_central_grid_or_split(ui, &mut state);
                });
            dialogs::draw_dialogs(ctx, &mut state);
        });
        state.print_dialog.open = false;

        for tab in [
            RibbonTab::File,
            RibbonTab::Home,
            RibbonTab::Insert,
            RibbonTab::PageLayout,
            RibbonTab::Formulas,
            RibbonTab::Data,
            RibbonTab::Review,
            RibbonTab::View,
        ] {
            state.active_tab = tab;
            run_frame(&ctx, &mut state, vec![]);
            run_frame(&ctx, &mut state, vec![]);
            let cr = state.last_cells_rect.expect("cells_rect");
            assert!(cr.min.y <= 198.0, "v9.5.2 sekme {:?} dikey taştı!", tab);
        }
        state.active_tab = RibbonTab::Home;
        run_frame(&ctx, &mut state, vec![]);
        let pos_b = Pos2::new(305.0, 88.0);
        run_frame(
            &ctx,
            &mut state,
            vec![
                Event::PointerMoved(pos_b),
                Event::PointerButton {
                    pos: pos_b,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
                Event::PointerButton {
                    pos: pos_b,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        assert!(
            matches!(state.active_ribbon_popup, Some(RibbonPopup::BorderMenu(_))),
            "CRITICAL: v9.5.2 sonrası BorderMenu x=305, y=88 konumunda kalmalı!"
        );
    }

    #[test]
    fn test_v954_scrollbar_corners_50pct_zoom_and_infinite_virtual_grid() {
        use egui::{Color32, Event, Key, Modifiers, Pos2, RawInput, Rect, Shape, Vec2};

        assert_eq!(updater::CURRENT_VERSION, "9.5.7");

        // Yardımcı: boyanan egui şekillerinden belirtilen noktayı örten en üst dolgu rengini bul
        fn find_fill_at_point(shapes: &[egui::epaint::ClippedShape], pt: Pos2) -> Option<Color32> {
            fn walk(shape: &Shape, clip: Rect, pt: Pos2, out: &mut Option<Color32>) {
                if !clip.contains(pt) {
                    return;
                }
                match shape {
                    Shape::Rect(rs) => {
                        if rs.fill != Color32::TRANSPARENT && rs.rect.contains(pt) {
                            *out = Some(rs.fill);
                        }
                    }
                    Shape::Vec(list) => {
                        for s in list {
                            walk(s, clip, pt, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut hit = None;
            for cs in shapes {
                walk(&cs.shape, cs.clip_rect, pt, &mut hit);
            }
            hit
        }

        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // 1. Tüm 5 temada kaydırma çubuğu köşeleri (Sağ-Üst, Sol-Alt, Sağ-Alt) boyanmış ve 0 siyah artifakt!
        for mode in [
            theme::ThemeMode::Dark,
            theme::ThemeMode::DarkGray,
            theme::ThemeMode::Light,
            theme::ThemeMode::White,
            theme::ThemeMode::Midnight,
        ] {
            state.theme_mode = mode;
            theme::apply_excel_theme(&ctx, mode);
            let mut input = RawInput::default();
            input.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 760.0)));
            let out = ctx.run(input, |ctx| {
                ribbon::draw_top_chrome(ctx, &mut state);
                status_bar::draw_bottom_bars(ctx, &mut state);
                let bg = state.palette().grid_bg;
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.fill(bg))
                    .show(ctx, |ui| {
                        draw_central_grid_or_split(ui, &mut state);
                    });
            });
            let avail = state.last_grid_avail_rect.expect("avail rect");
            let cells = state.last_cells_rect.expect("cells rect");
            let grid_max_x = cells.max.x;
            let grid_max_y = cells.max.y;
            let tr_center = Pos2::new((grid_max_x + avail.max.x) * 0.5, (avail.min.y + cells.min.y) * 0.5);
            let bl_center = Pos2::new((avail.min.x + cells.min.x) * 0.5, (grid_max_y + avail.max.y) * 0.5);
            let br_center = Pos2::new((grid_max_x + avail.max.x) * 0.5, (grid_max_y + avail.max.y) * 0.5);
            for (name, pt) in [
                ("top-right", tr_center),
                ("bottom-left", bl_center),
                ("bottom-right", br_center),
            ] {
                let col = find_fill_at_point(&out.shapes, pt).unwrap_or_else(|| {
                    panic!("{:?} temasında {} köşesi boyanmamış!", mode, name)
                });
                assert_ne!(
                    col,
                    Color32::BLACK,
                    "{:?} temasında {} köşesi ham siyah olmamalı!",
                    mode,
                    name
                );
            }
        }

        // Bölünmüş & Yan Yana görünümde de köşeler boyanmış ve 0 siyah artifakt!
        state.theme_mode = theme::ThemeMode::Light;
        theme::apply_excel_theme(&ctx, theme::ThemeMode::Light);
        state.split_view_enabled = true;
        let mut split_in = RawInput::default();
        split_in.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 760.0)));
        let split_out = ctx.run(split_in, |ctx| {
            ribbon::draw_top_chrome(ctx, &mut state);
            status_bar::draw_bottom_bars(ctx, &mut state);
            let bg = state.palette().grid_bg;
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(bg))
                .show(ctx, |ui| {
                    draw_central_grid_or_split(ui, &mut state);
                });
        });
        let split_avail = state.last_grid_avail_rect.expect("split avail rect");
        let split_cells = state.last_cells_rect.expect("split cells rect");
        for (name, pt) in [
            (
                "split top-right",
                Pos2::new(
                    (split_cells.max.x + split_avail.max.x) * 0.5,
                    (split_avail.min.y + split_cells.min.y) * 0.5,
                ),
            ),
            (
                "split bottom-left",
                Pos2::new(
                    (split_avail.min.x + split_cells.min.x) * 0.5,
                    (split_cells.max.y + split_avail.max.y) * 0.5,
                ),
            ),
            (
                "split bottom-right",
                Pos2::new(
                    (split_cells.max.x + split_avail.max.x) * 0.5,
                    (split_cells.max.y + split_avail.max.y) * 0.5,
                ),
            ),
        ] {
            let col = find_fill_at_point(&split_out.shapes, pt)
                .unwrap_or_else(|| panic!("{} köşesi boyanmamış!", name));
            assert_ne!(col, Color32::BLACK, "{} köşesi ham siyah olmamalı!", name);
        }
        state.split_view_enabled = false;
        state.wb.add_sheet(Some("Sayfa2".into()));
        assert!(state.toggle_side_by_side_view());
        let mut sbs_in = RawInput::default();
        sbs_in.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 760.0)));
        let sbs_out = ctx.run(sbs_in, |ctx| {
            ribbon::draw_top_chrome(ctx, &mut state);
            status_bar::draw_bottom_bars(ctx, &mut state);
            let bg = state.palette().grid_bg;
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(bg))
                .show(ctx, |ui| {
                    draw_central_grid_or_split(ui, &mut state);
                });
        });
        let sbs_avail = state.last_grid_avail_rect.expect("sbs avail rect");
        let sbs_cells = state.last_cells_rect.expect("sbs cells rect");
        for (name, pt) in [
            (
                "side-by-side top-right",
                Pos2::new(
                    (sbs_cells.max.x + sbs_avail.max.x) * 0.5,
                    (sbs_avail.min.y + sbs_cells.min.y) * 0.5,
                ),
            ),
            (
                "side-by-side bottom-left",
                Pos2::new(
                    (sbs_avail.min.x + sbs_cells.min.x) * 0.5,
                    (sbs_cells.max.y + sbs_avail.max.y) * 0.5,
                ),
            ),
            (
                "side-by-side bottom-right",
                Pos2::new(
                    (sbs_cells.max.x + sbs_avail.max.x) * 0.5,
                    (sbs_cells.max.y + sbs_avail.max.y) * 0.5,
                ),
            ),
        ] {
            let col = find_fill_at_point(&sbs_out.shapes, pt)
                .unwrap_or_else(|| panic!("{} köşesi boyanmamış!", name));
            assert_ne!(col, Color32::BLACK, "{} köşesi ham siyah olmamalı!", name);
        }
        assert!(!state.toggle_side_by_side_view());

        // 2. %50 zoom-out'ta hücre ve başlık fontları < 8.0px ve metin 11px satır içine kırpılmadan sığar!
        state.wb.active_sheet = 0;
        state.zoom = 0.5;
        let cell_sz = grid::scaled_cell_font_px(11.0, 0.5);
        let hdr_sz = grid::scaled_header_font_px(0.5);
        assert!(cell_sz < 8.0 && cell_sz >= 5.5, "50% zoom cell_sz={}", cell_sz);
        assert!(hdr_sz < 8.0 && hdr_sz >= 5.5, "50% zoom hdr_sz={}", hdr_sz);
        let fid = state.fonts.resolve_cell_font("Segoe UI", false, false, 11.0 * 0.5);
        assert!(
            fid.size < 8.0 && fid.size >= 5.5,
            "resolve_cell_font 50% zoomda < 8.0px olmalı, gelen: {}",
            fid.size
        );
        let galley_h = ctx.fonts(|f| {
            f.layout_no_wrap("esdfef".to_string(), fid.clone(), Color32::WHITE)
                .size()
                .y
        });
        let row_h_50 = (anvilgrid_core::DEFAULT_ROW_HEIGHT * 0.5).round(); // 11.0 px
        assert!(
            galley_h <= row_h_50 - 1.5,
            "50% zoomda 'esdfef' (h={:.2}px) 11px hücre içine üst/alt boşlukla sığmalı!",
            galley_h
        );
        state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("esdfef".into()), &mut state.wb.string_pool);
        state.selection.set_single(0, 0);
        state.editing = true;
        state.edit_buffer = "esdfef".to_string();
        let _ = run_frame(&ctx, &mut state, vec![]);
        let inline_r = state.last_inline_edit_rect.expect("50% zoom inline edit rect");
        assert!(inline_r.height() <= 14.0, "50% zoom inline editör yüksekliği kompakt olmalı: {}", inline_r.height());
        state.cancel_edit();

        // 3. Boş çalışma kitabında %50 zoom & 1920×1080'de sonsuz sanal ızgara (Z ve 100 ötesi, 0 ekstra RAM!)
        let mut blank = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));
        blank.zoom = 0.5;
        assert_eq!(blank.wb.sheets[0].row_count, 100);
        assert_eq!(blank.wb.sheets[0].col_count(), 26);

        let mut wide_in = RawInput::default();
        wide_in.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0)));
        let _ = ctx.run(wide_in, |ctx| {
            ribbon::draw_top_chrome(ctx, &mut blank);
            status_bar::draw_bottom_bars(ctx, &mut blank);
            let bg = blank.palette().grid_bg;
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(bg))
                .show(ctx, |ui| {
                    draw_central_grid_or_split(ui, &mut blank);
                });
        });
        assert!(
            blank.last_visible_col_max > 25,
            "1920x1080 %50 zoomda Z(25) ötesi (AA, AB...) çizilmeli! max_col={}",
            blank.last_visible_col_max
        );
        // 100. satırın altına kaydırıldığında 101, 102... kesintisiz çizilmeli ve veri RAM'i hâlâ 100×26 kalmalı!
        blank.scroll_y = 600.0;
        let mut wide_in2 = RawInput::default();
        wide_in2.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0)));
        let _ = ctx.run(wide_in2, |ctx| {
            ribbon::draw_top_chrome(ctx, &mut blank);
            status_bar::draw_bottom_bars(ctx, &mut blank);
            let bg = blank.palette().grid_bg;
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(bg))
                .show(ctx, |ui| {
                    draw_central_grid_or_split(ui, &mut blank);
                });
        });
        assert!(
            blank.last_visible_row_max > 100,
            "100. satırın altına kaydırınca 101+ sanal satırlar çizilmeli! max_row={}",
            blank.last_visible_row_max
        );
        assert_eq!(blank.wb.sheets[0].row_count, 100, "Sanal gezinti veri satırlarını şişirmemeli!");
        assert_eq!(blank.wb.sheets[0].col_count(), 26, "Sanal gezinti veri sütunlarını şişirmemeli!");

        // Ad Kutusu (Name Box) ile ZZ500 ve XFD1048576'ya zıplama: 0 ekstra RAM!
        for (addr, exp_r, exp_c) in [("ZZ500", 499usize, 701usize), ("XFD1048576", 1_048_575, 16_383)] {
            blank.name_box_buffer = addr.to_string();
            ctx.memory_mut(|m| m.request_focus(egui::Id::new("excel_name_box_input")));
            let _ = run_frame(
                &ctx,
                &mut blank,
                vec![Event::Key {
                    key: Key::Enter,
                    physical_key: Some(Key::Enter),
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
            );
            assert_eq!(blank.selection.anchor.row, exp_r, "Name Box {} satır hatası", addr);
            assert_eq!(blank.selection.anchor.col, exp_c, "Name Box {} sütun hatası", addr);
            assert_eq!(blank.wb.sheets[0].row_count, 100, "{} gezintisi RAM şişirmemeli!", addr);
            assert_eq!(blank.wb.sheets[0].col_count(), 26, "{} gezintisi RAM şişirmemeli!", addr);
        }

        // Sanal hücre AZ250 (r=249, c=51) düzenleme + biçimlendirme + Undo (tembel boyut genişletme)
        blank.selection.set_single(249, 51);
        blank.sync_formula_bar_from_selection();
        assert_eq!(blank.name_box_buffer, "AZ250");
        blank.editing = true;
        blank.edit_buffer = "SanalHücre".to_string();
        assert!(blank.commit_edit());
        assert_eq!(
            blank.wb.sheets[0].get_cell(249, 51, &blank.wb.string_pool),
            CellValue::Text("SanalHücre".into())
        );
        assert_eq!(blank.wb.sheets[0].row_count, 250);
        assert_eq!(blank.wb.sheets[0].col_count(), 52);

        // AZ250'ye Kalın biçim uygula ve geri al
        blank.apply_style_to_selection(|st| st.bold = true);
        let sid = blank.wb.sheets[0].get_style_id(249, 51);
        assert!(blank.wb.style_table.get(sid).bold);
        assert!(blank.perform_undo());
        let sid2 = blank.wb.sheets[0].get_style_id(249, 51);
        assert!(!blank.wb.style_table.get(sid2).bold);
        assert!(blank.perform_undo());
        assert_eq!(
            blank.wb.sheets[0].get_cell(249, 51, &blank.wb.string_pool),
            CellValue::Empty
        );

        // Ctrl+A benzeri tüm sanal seçimde biçimlendirme ve istatistik 1M×16K tahsisi YAPMAMALI!
        blank.selection.anchor = state::CellCoord { row: 0, col: 0 };
        blank.selection.focus = state::CellCoord { row: 999_999, col: 16_383 };
        let stats = blank.wb.selection_stats(0, 0, 999_999, 0, 16_383);
        assert_eq!(stats.count, 0);
        blank.apply_style_to_selection(|st| st.italic = true);
        assert_eq!(blank.wb.sheets[0].row_count, 250, "Ctrl+A sanal satırları tahsis etmemeli!");
        assert_eq!(blank.wb.sheets[0].col_count(), 52, "Ctrl+A sanal sütunları tahsis etmemeli!");

        // AutoFilter aktifken sanal satır ufku filtre sonuçlarını AŞMAMALI!
        let mut af_state = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));
        af_state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Kategori".into()), &mut af_state.wb.string_pool);
        af_state.wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("A".into()), &mut af_state.wb.string_pool);
        af_state.wb.sheets[0].set_cell_raw(2, 0, CellValue::Text("B".into()), &mut af_state.wb.string_pool);
        af_state.wb.sheets[0].set_cell_raw(3, 0, CellValue::Text("A".into()), &mut af_state.wb.string_pool);
        let mut allowed = anvilgrid_core::AHashSet::new();
        allowed.insert("A".to_string());
        af_state.wb.set_column_filter(
            0,
            0,
            Some(anvilgrid_core::ColumnFilterRule {
                allowed_values: Some(allowed),
                include_blanks: false,
                condition: None,
            }),
        );
        let _ = run_frame(&ctx, &mut af_state, vec![]);
        assert_eq!(
            af_state.last_visible_row_max, 2,
            "AutoFilter aktifken yalnızca başlık + 2 eşleşen satır (0..=2) çizilmeli! got={}",
            af_state.last_visible_row_max
        );
        assert!(
            af_state.last_visible_col_max >= 12,
            "AutoFilter aktifken dahi sütunlar görünür alanı doldurmalı!"
        );

        // Ctrl+Up: XFD1048576'dan yukarı zıplama boş sanal kuyrukta O(1) atlayıp satır 0'a ulaşmalı!
        blank.wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Başlık".into()), &mut blank.wb.string_pool);
        blank.selection.set_single(1_048_575, 0);
        let _ = run_frame(
            &ctx,
            &mut blank,
            vec![Event::Key {
                key: Key::ArrowUp,
                physical_key: Some(Key::ArrowUp),
                pressed: true,
                repeat: false,
                modifiers: Modifiers {
                    ctrl: true,
                    command: true,
                    ..Modifiers::NONE
                },
            }],
        );
        assert_eq!(
            blank.selection.anchor.row, 0,
            "Ctrl+Up 1.048.576. satırdan doğrudan dolu satır 0'a zıplamalı!"
        );
    }

    #[test]
    fn test_round11_all_p0_p1_app_fixes() {
        use anvilgrid_core::{CellValue, ColorRgb, CondFormatKind, CondFormatRule};
        use egui::{Color32, Event, Key, Modifiers};

        let ctx = egui::Context::default();
        let font_mgr = fonts::SystemFontManager::discover_and_init(&ctx);
        let mut state = AppState::new(font_mgr);

        // 1. P0-3: Ctrl+A / Tam Sütun + Ctrl+D / Ctrl+R veri sınırıyla kıstırılır, sanal ufuk şişirilmez!
        state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Int(42), &mut state.wb.string_pool);
        state.virtual_row_horizon = 500_000;
        state.virtual_col_horizon = 1_000;
        state.is_select_all = true;
        state.selection.anchor = state::CellCoord { row: 0, col: 0 };
        state.selection.focus = state::CellCoord { row: 499_999, col: 999 };
        state.fill_down();
        assert_eq!(
            state.wb.sheets[0].row_count, 100,
            "Ctrl+A + Ctrl+D boş sanal satırları tahsis etmemeli!"
        );
        assert_eq!(
            state.wb.sheets[0].col_count(), 26,
            "Ctrl+A + Ctrl+D boş sanal sütunları tahsis etmemeli!"
        );
        assert!(
            state.status_message.contains("kısıtlandı"),
            "Kısıtlama bildirimi gösterilmeli: {}",
            state.status_message
        );
        state.fill_right();
        assert_eq!(state.wb.sheets[0].col_count(), 26);

        // 2. P0-5: Formül tabanlı CF sonuçları `data_revision` bazlı önbelleklenir (2. karede 0 yeniden değerlendirme!)
        let mut cf_state = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));
        for r in 0..10 {
            cf_state.wb.sheets[0].set_cell_raw(r, 0, CellValue::Int(r as i64 * 10), &mut cf_state.wb.string_pool);
        }
        cf_state.wb.sheets[0].cond_formats.push(CondFormatRule {
            r0: 0,
            c0: 0,
            r1: 9,
            c1: 0,
            kind: CondFormatKind::Formula("=A1>30".to_string()),
            fill_color: Some(ColorRgb::new(220, 252, 231)),
            text_color: None,
        });
        let _ = run_frame(&ctx, &mut cf_state, vec![]);
        let evals_frame1 = cf_state.cf_formula_eval_count;
        assert!(evals_frame1 >= 10, "1. karede görünür CF formül hücreleri değerlendirilmeli: {}", evals_frame1);
        let _ = run_frame(&ctx, &mut cf_state, vec![]);
        assert_eq!(
            cf_state.cf_formula_eval_count, evals_frame1,
            "2. karede data_revision değişmediği için 0 yeniden değerlendirme olmalı!"
        );
        // Veri değişince önbellek geçersizleşip yeniden değerlendirilmeli!
        cf_state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Int(99), &mut cf_state.wb.string_pool);
        let _ = run_frame(&ctx, &mut cf_state, vec![]);
        assert!(
            cf_state.cf_formula_eval_count > evals_frame1,
            "data_revision artınca CF formül önbelleği yenilenmeli!"
        );

        // 3. P1 (#152): Ctrl+A sanal ufku büyütmez ve sol-üst köşe + Ctrl+- tüm satırları onaysız silmez!
        let mut sa_state = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));
        let _ = run_frame(&ctx, &mut sa_state, vec![]);
        let h_r_before = sa_state.virtual_row_horizon;
        let h_c_before = sa_state.virtual_col_horizon;
        let ctrl_mods = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
        let _ = run_frame_with_input(
            &ctx,
            &mut sa_state,
            RawInput {
                modifiers: ctrl_mods,
                events: vec![Event::Key {
                    key: Key::A,
                    physical_key: Some(Key::A),
                    pressed: true,
                    repeat: false,
                    modifiers: ctrl_mods,
                }],
                ..Default::default()
            },
        );
        assert!(sa_state.is_select_all);
        let _ = run_frame(&ctx, &mut sa_state, vec![]);
        assert_eq!(sa_state.virtual_row_horizon, h_r_before, "Ctrl+A sanal satır ufkunu büyütmemeli!");
        assert_eq!(sa_state.virtual_col_horizon, h_c_before, "Ctrl+A sanal sütun ufkunu büyütmemeli!");
        // Ctrl+- tüm sayfa seçiminde satırları doğrudan silmemeli, diyalog açmalı
        let _ = run_frame_with_input(
            &ctx,
            &mut sa_state,
            RawInput {
                modifiers: ctrl_mods,
                events: vec![Event::Key {
                    key: Key::Minus,
                    physical_key: Some(Key::Minus),
                    pressed: true,
                    repeat: false,
                    modifiers: ctrl_mods,
                }],
                ..Default::default()
            },
        );
        assert!(sa_state.delete_cells_dialog.open, "Tümünü Seç + Ctrl+- silme diyaloğu açmalı!");
        assert_eq!(sa_state.wb.sheets[0].row_count, 100);

        // 4. P1 (#152): Sanal alanda Insert Col/Row güvenli no-op (Undo bozulmaz!)
        sa_state.insert_cols_at(30, 1);
        assert_eq!(sa_state.wb.sheets[0].col_count(), 26);
        sa_state.insert_rows_at(200, 1);
        assert_eq!(sa_state.wb.sheets[0].row_count, 100);

        // 5. P1 (#152): XFD1048576 çoklu yapıştırma OOXML sınırına kırpılır + sanal formül yapıştırmada stil korunur!
        let mut p_state = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));
        p_state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Int(10), &mut p_state.wb.string_pool);
        p_state.wb.sheets[0].set_cell_raw(0, 1, CellValue::Int(20), &mut p_state.wb.string_pool);
        p_state.wb.sheets[0].set_cell_raw(1, 0, CellValue::Int(30), &mut p_state.wb.string_pool);
        p_state.wb.sheets[0].set_cell_raw(1, 1, CellValue::Int(40), &mut p_state.wb.string_pool);
        p_state.selection.anchor = state::CellCoord { row: 0, col: 0 };
        p_state.selection.focus = state::CellCoord { row: 1, col: 1 };
        p_state.copy_selection_to_clipboard();
        p_state.selection.set_single(grid::EXCEL_MAX_ROWS - 1, grid::EXCEL_MAX_COLS - 1);
        p_state.paste_from_clipboard();
        assert!(p_state.wb.sheets[0].row_count <= grid::EXCEL_MAX_ROWS);
        assert!(p_state.wb.sheets[0].col_count() <= grid::EXCEL_MAX_COLS);

        // Sanal hücre AZ250'ye kalın formül yapıştır → stil korunmalı!
        let mut pf_state = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));
        pf_state.selection.set_single(0, 0);
        pf_state.editing = true;
        pf_state.edit_buffer = "=1+2".to_string();
        assert!(pf_state.commit_edit());
        pf_state.apply_style_to_selection(|st| st.bold = true);
        pf_state.copy_selection_to_clipboard();
        pf_state.selection.set_single(249, 51);
        pf_state.paste_from_clipboard();
        let az_sid = pf_state.wb.sheets[0].get_style_id(249, 51);
        assert!(
            pf_state.wb.style_table.get(az_sid).bold,
            "Sanal hücreye yapıştırılan formülün kalın stili korunmalı!"
        );

        // 6. P1 (#152): Yan Yana görünümde tam-satır seçimi ve sanal ufuk izole!
        let mut sbs = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));
        sbs.wb.add_sheet(Some("Sayfa2".into()));
        assert!(sbs.toggle_side_by_side_view());
        sbs.is_full_row_selection = true;
        sbs.side_by_side_is_full_row_selection = false;
        sbs.side_by_side_virtual_row_horizon = 1500;
        let _ = run_frame(&ctx, &mut sbs, vec![]);
        assert!(sbs.is_full_row_selection);
        assert!(!sbs.side_by_side_is_full_row_selection, "Sol bölme tam satır seçimi sağ bölmeye sızmamalı!");
        assert!(sbs.side_by_side_virtual_row_horizon >= 1500, "Sağ bölme sanal ufku korunmalı!");

        // 7. P1 (#162): override_text_color = None, WCAG AA >= 4.5:1 Light/White & Watch Window Esc!
        for mode in [
            theme::ThemeMode::Dark,
            theme::ThemeMode::DarkGray,
            theme::ThemeMode::Light,
            theme::ThemeMode::White,
            theme::ThemeMode::Midnight,
        ] {
            theme::apply_excel_theme(&ctx, mode);
            assert!(
                ctx.style().visuals.override_text_color.is_none(),
                "{:?} temasında override_text_color None olmalı!",
                mode
            );
        }
        fn rel_lum(c: Color32) -> f64 {
            let ch = |v: u8| {
                let s = v as f64 / 255.0;
                if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
        }
        fn contrast(a: Color32, b: Color32) -> f64 {
            let (la, lb) = (rel_lum(a), rel_lum(b));
            (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
        }
        let light = theme::ExcelPalette::light();
        assert!(contrast(light.excel_green_bright, Color32::WHITE) >= 4.5);
        assert!(contrast(light.header_active_text, light.header_active_bg) >= 4.5);
        assert!(contrast(Color32::WHITE, light.solid_accent_bg()) >= 4.5);

        let mut esc_state = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));
        esc_state.watch_window_open = true;
        let _ = run_frame(
            &ctx,
            &mut esc_state,
            vec![Event::Key {
                key: Key::Escape,
                physical_key: Some(Key::Escape),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(!esc_state.watch_window_open, "İzleme Penceresi Esc ile kapanmalı!");

        // 8. P1 (#149): Updater CDN + path traversal + Content-Length + 256 MiB + BOM settings!
        assert!(updater::is_trusted_download_url(
            "https://github-releases.githubusercontent.com/12345/AnvilGrid-Setup-v9.5.7.exe"
        ));
        assert!(!updater::is_trusted_download_url(
            "https://github.com/mertdmrc8/AnvilGrid/releases/download/../evil.exe"
        ));
        assert!(!updater::is_trusted_download_url(
            "https://github.com/mertdmrc8/AnvilGrid/releases/download/%2e%2e/evil.exe"
        ));
        let tmp_pe = std::env::temp_dir().join("anvilgrid_r11_test_trunc.exe");
        let mut fake_pe = vec![0u8; 120 * 1024];
        fake_pe[0] = b'M';
        fake_pe[1] = b'Z';
        let trunc_res = updater::stream_and_verify_pe(
            std::io::Cursor::new(&fake_pe),
            &tmp_pe,
            Some(200 * 1024),
        );
        assert!(trunc_res.is_err(), "Content-Length uyuşmazlığı reddedilmeli!");
        assert!(!tmp_pe.exists(), "Hatalı geçici dosya silinmeli!");
        let huge_res = updater::stream_and_verify_pe(
            std::io::Cursor::new(&fake_pe),
            &tmp_pe,
            Some(300 * 1024 * 1024),
        );
        assert!(huge_res.is_err(), "> 256 MiB Content-Length reddedilmeli!");

        let bom_json = "\u{FEFF}{\"theme\":\"Light\"}";
        let parsed = persistence::parse_settings_json(bom_json);
        assert_eq!(parsed.theme, theme::ThemeMode::Light, "UTF-8 BOM temizlenip ayarlar okunmalı!");
    }

    #[test]
    fn test_wave2_app_fixes() {
        use anvilgrid_core::{
            BorderLine, ChartKind, ChartSpec, CondFormatKind, CondFormatRule, PivotAgg, PivotSpec,
            ScenarioSpec, SparklineKind, SparklineSpec,
        };
        use egui::{Context, Event, Key, Modifiers, RawInput};

        let ctx = Context::default();

        // 1. P1 (#196 #5): Sayfa/hücre koruması tüm yazma yollarında zorlanır; açık hücreye yapıştırmada kilit korunur!
        let mut prot = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));
        prot.wb.sheets[0].set_cell_raw(0, 0, CellValue::Int(20), &mut prot.wb.string_pool);
        prot.wb.sheets[0].set_cell_raw(1, 0, CellValue::Int(10), &mut prot.wb.string_pool);
        prot.wb.sheets[0].set_cell_raw(0, 1, CellValue::Int(5), &mut prot.wb.string_pool);
        // B2 (r=1, c=1) hücresini kilitli olmaktan çıkar
        prot.selection.set_single(1, 1);
        prot.apply_style_to_selection(|st| st.locked = false);
        // Senaryo oluştur (A1'i değiştirmeye çalışacak)
        prot.wb.sheets[0].scenarios.push(ScenarioSpec {
            name: "Yüksek".to_string(),
            changes: vec![(0, 0, "999".to_string())],
        });
        prot.wb.sheets[0].protected = true;

        // Kilitli A1 üzerinde stil, kenarlık, sıralama, birleştirme, senaryo ve otomatik toplam engellenmeli
        prot.selection.set_single(0, 0);
        prot.apply_style_to_selection(|st| st.bold = true);
        assert!(!prot.wb.style_table.get(prot.wb.sheets[0].get_style_id(0, 0)).bold);
        prot.apply_outside_border(BorderLine::Thin, None);
        assert!(prot.status_message.contains("korumalı"), "status={}", prot.status_message);
        prot.sort_active_sheet(&[(0, true)], Some(false));
        assert_eq!(prot.wb.sheets[0].get_cell(0, 0, &prot.wb.string_pool), CellValue::Int(20));
        prot.selection.anchor = state::CellCoord { row: 0, col: 0 };
        prot.selection.focus = state::CellCoord { row: 1, col: 0 };
        prot.toggle_merge_selection();
        assert!(prot.wb.sheets[0].merged_ranges.is_empty());
        prot.insert_quick_aggregate("SUM");
        assert!(prot.wb.sheets[0].get_cell(2, 0, &prot.wb.string_pool).is_empty());
        assert!(prot.apply_scenario(0).is_err());

        // Kilitli A1'i kopyalayıp kilitsiz B2'ye yapıştır → değer yazılmalı ve B2 kilitsiz kalmalı!
        prot.selection.set_single(0, 0);
        prot.copy_selection_to_clipboard();
        prot.selection.set_single(1, 1);
        prot.paste_from_clipboard();
        assert_eq!(prot.wb.sheets[0].get_cell(1, 1, &prot.wb.string_pool), CellValue::Int(20));
        assert!(
            !prot.wb.style_table.get(prot.wb.sheets[0].get_style_id(1, 1)).locked,
            "Kilitsiz hedef hücreye yapıştırma hücreyi kilitlememeli!"
        );

        // Korumasız sayfada apply_scenario geri alınabilmeli (Undo)
        prot.wb.sheets[0].protected = false;
        assert!(prot.apply_scenario(0).is_ok());
        prot.perform_undo();
        assert_eq!(prot.wb.sheets[0].get_cell(0, 0, &prot.wb.string_pool), CellValue::Int(20));

        // 2. P1 (#196 #4): RenameSheet / InsertRow / InsertCol / DeleteCol / DeleteRows Undo'su cond_formats & hyperlinks'i geri yükler!
        let mut u_state = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));
        u_state.wb.sheets[0].cond_formats.push(CondFormatRule {
            r0: 1,
            c0: 1,
            r1: 4,
            c1: 2,
            kind: CondFormatKind::Formula("=Sayfa1!B2>0".to_string()),
            fill_color: Some(ColorRgb::new(220, 252, 231)),
            text_color: None,
        });
        u_state.wb.sheets[0].hyperlinks.insert((0, 0), "#'Sayfa1'!B2".to_string());

        assert!(u_state.rename_sheet(0, "Gelir").is_ok());
        assert_eq!(u_state.wb.sheets[0].name, "Gelir");
        u_state.perform_undo();
        assert_eq!(u_state.wb.sheets[0].name, "Sayfa1");
        assert_eq!(
            u_state.wb.sheets[0].cond_formats[0].kind,
            CondFormatKind::Formula("=Sayfa1!B2>0".to_string())
        );
        assert_eq!(
            u_state.wb.sheets[0].hyperlinks.get(&(0, 0)).map(|s| s.as_str()),
            Some("#'Sayfa1'!B2")
        );

        // InsertRow -> Undo
        u_state.insert_rows_at(0, 2);
        assert_eq!(u_state.wb.sheets[0].cond_formats[0].r0, 3);
        u_state.perform_undo();
        assert_eq!(u_state.wb.sheets[0].cond_formats[0].r0, 1);

        // InsertCol -> Undo
        u_state.insert_cols_at(0, 1);
        assert_eq!(u_state.wb.sheets[0].cond_formats[0].c0, 2);
        u_state.perform_undo();
        assert_eq!(u_state.wb.sheets[0].cond_formats[0].c0, 1);

        // DeleteCol -> Undo
        u_state.delete_cols_range(0, 0);
        assert_eq!(u_state.wb.sheets[0].cond_formats[0].c0, 0);
        u_state.perform_undo();
        assert_eq!(u_state.wb.sheets[0].cond_formats[0].c0, 1);

        // DeleteRows -> Undo
        u_state.selection.anchor = state::CellCoord { row: 0, col: 0 };
        u_state.selection.focus = state::CellCoord { row: 0, col: 0 };
        u_state.delete_selected_rows();
        assert_eq!(u_state.wb.sheets[0].cond_formats[0].r0, 0);
        u_state.perform_undo();
        assert_eq!(u_state.wb.sheets[0].cond_formats[0].r0, 1);

        // 3. P1 (#196 #8, #12): Grafik uç değerler (küçük ondalık, tümü negatif, 1e308), silme senkronizasyonu & Pivot sütun takibi
        let mut ch_state = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));
        ch_state.wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("A".to_string()), &mut ch_state.wb.string_pool);
        ch_state.wb.sheets[0].set_cell_raw(0, 1, CellValue::Float(-1e308), &mut ch_state.wb.string_pool);
        ch_state.wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("B".to_string()), &mut ch_state.wb.string_pool);
        ch_state.wb.sheets[0].set_cell_raw(1, 1, CellValue::Float(1e308), &mut ch_state.wb.string_pool);
        ch_state.wb.sheets[0].set_cell_raw(2, 0, CellValue::Text("C".to_string()), &mut ch_state.wb.string_pool);
        ch_state.wb.sheets[0].set_cell_raw(2, 1, CellValue::Float(-0.0005), &mut ch_state.wb.string_pool);
        ch_state.wb.sheets[0].charts.push(ChartSpec {
            title: "Uç Değerler".to_string(),
            kind: ChartKind::Bar,
            label_col: 0,
            value_col: 1,
            r0: 0,
            r1: 2,
            linked_pivot: false,
        });
        ch_state.wb.sheets[0].charts.push(ChartSpec {
            title: "Çizgi".to_string(),
            kind: ChartKind::Line,
            label_col: 0,
            value_col: 1,
            r0: 0,
            r1: 2,
            linked_pivot: false,
        });
        let _ = run_frame(&ctx, &mut ch_state, vec![]);
        ch_state.remove_floating_chart(0, 0);
        assert_eq!(ch_state.wb.sheets[0].charts.len(), 1);
        assert_eq!(ch_state.wb.sheets[0].charts[0].title, "Çizgi");

        // Pivot kaynak sütun ekleme/silme yeniden eşleme
        ch_state.active_pivot = Some(state::ActivePivotConfig {
            spec: PivotSpec {
                source_sheet: 0,
                row_col: 2,
                col_col: Some(3),
                val_col: 4,
                agg: PivotAgg::Sum,
                has_header: true,
            },
            target_sheet: 1,
            filter_col: None,
            filter_value: None,
        });
        ch_state.insert_cols_at(1, 2);
        let ap = ch_state.active_pivot.as_ref().expect("Pivot sütunları kaydırılmalı");
        assert_eq!(ap.spec.row_col, 4);
        assert_eq!(ap.spec.col_col, Some(5));
        assert_eq!(ap.spec.val_col, 6);
        ch_state.delete_cols_range(4, 4);
        assert!(
            ch_state.active_pivot.is_none(),
            "Kaynak pivot sütunu silinince active_pivot geçersizleştirilmeli!"
        );

        // 4. P1 (#196 #10, #12): Dev A1:XFD1048576 birleştirme + aşırı freeze_rows/freeze_cols + 0-sütunlu sparkline donma/panik yapmaz!
        let mut big = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));
        big.wb.sheets[0].merged_ranges.push((0, 0, (grid::EXCEL_MAX_ROWS - 1) as u32, (grid::EXCEL_MAX_COLS - 1) as u32));
        big.wb.sheets[0].freeze_rows = 5_000;
        big.wb.sheets[0].freeze_cols = 500;
        let _ = run_frame(&ctx, &mut big, vec![]);

        let mut empty_sp = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));
        empty_sp.wb.sheets[0].columns.clear();
        empty_sp.wb.sheets[0].sparklines.push(SparklineSpec {
            target_row: 0,
            target_col: 0,
            src_r0: 0,
            src_c0: 0,
            src_r1: 0,
            src_c1: 3,
            kind: SparklineKind::Line,
            color: ColorRgb::new(16, 185, 129),
        });
        let _ = run_frame(&ctx, &mut empty_sp, vec![]);

        // 5. P1/P2 (#189 #4, #5; #190 #2, #3, #5, #6, #7, #8): Tema adları, Esc tek katman, Ctrl+P modal engeli, registry sırası & yazıcı kanalı
        assert_eq!(theme::ThemeMode::Dark.label_tr(), "Koyu");
        assert_eq!(theme::ThemeMode::DarkGray.label_tr(), "Koyu Gri");
        assert_eq!(theme::ThemeMode::Light.label_tr(), "Açık");
        assert_eq!(theme::ThemeMode::White.label_tr(), "Beyaz");
        assert_eq!(theme::ThemeMode::Midnight.label_tr(), "Renkli");
        let parsed_colorful = persistence::parse_settings_json("{\"theme\":\"Colorful\"}");
        assert_eq!(parsed_colorful.theme, theme::ThemeMode::Midnight);

        // İki modal açıkken tek Esc yalnızca üstteki 1 modalı kapatmalı!
        let mut modal_st = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));
        modal_st.find_dialog.open = true;
        modal_st.sort_dialog.open = true;
        let _ = run_frame(
            &ctx,
            &mut modal_st,
            vec![Event::Key {
                key: Key::Escape,
                physical_key: Some(Key::Escape),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(
            modal_st.find_dialog.open ^ modal_st.sort_dialog.open,
            "Tek Esc yalnız en üstteki 1 modalı kapatmalı (find={}, sort={})!",
            modal_st.find_dialog.open,
            modal_st.sort_dialog.open
        );

        // Modal açıkken Ctrl+P yazdırma diyaloğunu açmamalı!
        let ctrl_mods = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
        let _ = run_frame_with_input(
            &ctx,
            &mut modal_st,
            RawInput {
                modifiers: ctrl_mods,
                events: vec![Event::Key {
                    key: Key::P,
                    physical_key: Some(Key::P),
                    pressed: true,
                    repeat: false,
                    modifiers: ctrl_mods,
                }],
                ..Default::default()
            },
        );
        assert!(!modal_st.print_dialog.open, "Başka bir modal açıkken Ctrl+P yazdırmayı açmamalı!");

        // Registry planı: \\?\ öneki temizlenmeli ve RegisteredApplications EN SONDA olmalı!
        let reg_entries = settings::default_app_registry_entries(std::path::Path::new(
            r"\\?\C:\Program Files\AnvilGrid\AnvilGrid.exe",
        ));
        assert!(
            reg_entries.iter().all(|(_, _, v)| !v.contains(r"\\?\")),
            "Registry değerleri \\\\?\\ öneki içermemeli!"
        );
        let last = reg_entries.last().expect("Registry planı boş olmamalı");
        assert_eq!(last.0, r"HKCU\Software\RegisteredApplications");
        assert_eq!(last.1, "AnvilGrid");

        // Yazıcı keşfi thread'i beklenmedik şekilde düşerse (Disconnected) spinners sonsuza dek dönmemeli!
        let (tx, rx) = std::sync::mpsc::channel::<Vec<String>>();
        drop(tx);
        modal_st.print_dialog.printers_loading = true;
        modal_st.print_dialog.printers_rx = Some(rx);
        modal_st.poll_async_printers();
        assert!(!modal_st.print_dialog.printers_loading);
        assert!(modal_st.print_dialog.printers_rx.is_none());
    }

    #[test]
    fn test_v956_full_images_exif_downscale_frozen_anchor_and_insert() {
        use egui::{Context, Pos2, Rect, Vec2};
        use std::io::Cursor;

        let ctx = Context::default();

        // 1. Gerçek JPEG, BMP, GIF ve WebP baytlarını üret ve GPU dokusu olarak çözümle!
        let sample_rgb = image::RgbImage::from_fn(24, 16, |x, y| {
            image::Rgb([(x * 10) as u8, (y * 15) as u8, 120])
        });
        let dyn_sample = image::DynamicImage::ImageRgb8(sample_rgb);

        let mut jpg_bytes = Vec::new();
        dyn_sample
            .write_to(&mut Cursor::new(&mut jpg_bytes), image::ImageFormat::Jpeg)
            .expect("JPEG encode");
        let mut bmp_bytes = Vec::new();
        dyn_sample
            .write_to(&mut Cursor::new(&mut bmp_bytes), image::ImageFormat::Bmp)
            .expect("BMP encode");
        let mut gif_bytes = Vec::new();
        dyn_sample
            .write_to(&mut Cursor::new(&mut gif_bytes), image::ImageFormat::Gif)
            .expect("GIF encode");
        let mut webp_bytes = Vec::new();
        dyn_sample
            .write_to(&mut Cursor::new(&mut webp_bytes), image::ImageFormat::WebP)
            .expect("WebP encode");

        for (label, data) in [
            ("JPEG", &jpg_bytes),
            ("BMP", &bmp_bytes),
            ("GIF", &gif_bytes),
            ("WebP", &webp_bytes),
        ] {
            let color_img = grid::decode_embedded_image_for_gpu(data)
                .unwrap_or_else(|| panic!("{} GPU çözümü başarılı olmalı!", label));
            assert_eq!(color_img.size, [24, 16], "{} boyutu korunmalı", label);
        }

        // 2. JPEG EXIF yön etiketi (6 = 90° saat yönü) boyutları [24, 16] -> [16, 24] döndürmeli!
        let mut exif_app1 = Vec::new();
        exif_app1.extend_from_slice(&[0xFF, 0xE1]);
        // Payload: "Exif\0\0" (6) + TIFF header "II\x2a\x00\x08\x00\x00\x00" (8) + IFD count=1 (2) + entry (12) + next=0 (4) = 32 bytes (+ 2 len bytes = 34)
        exif_app1.extend_from_slice(&(34u16).to_be_bytes());
        exif_app1.extend_from_slice(b"Exif\0\0");
        exif_app1.extend_from_slice(b"II");
        exif_app1.extend_from_slice(&42u16.to_le_bytes());
        exif_app1.extend_from_slice(&8u32.to_le_bytes());
        exif_app1.extend_from_slice(&1u16.to_le_bytes()); // 1 IFD entry
        exif_app1.extend_from_slice(&0x0112u16.to_le_bytes()); // Orientation tag
        exif_app1.extend_from_slice(&3u16.to_le_bytes()); // SHORT
        exif_app1.extend_from_slice(&1u32.to_le_bytes()); // count = 1
        exif_app1.extend_from_slice(&6u16.to_le_bytes()); // Orientation = 6 (Rotate90)
        exif_app1.extend_from_slice(&0u16.to_le_bytes()); // pad
        exif_app1.extend_from_slice(&0u32.to_le_bytes()); // next IFD = 0
        let mut exif_jpeg = Vec::with_capacity(jpg_bytes.len() + exif_app1.len());
        exif_jpeg.extend_from_slice(&jpg_bytes[..2]); // SOI
        exif_jpeg.extend_from_slice(&exif_app1);
        exif_jpeg.extend_from_slice(&jpg_bytes[2..]);
        assert_eq!(grid::read_jpeg_exif_orientation(&exif_jpeg), 6);
        let rot_img = grid::decode_embedded_image_for_gpu(&exif_jpeg).expect("EXIF JPEG decode");
        assert_eq!(rot_img.size, [16, 24], "EXIF=6 görüntüyü 90° döndürmeli!");

        // 3. Büyük görsel (> 2048px) GPU dokusunda <= 2048'e yumuşak ölçeklenmeli; ham `img.bytes` kayıpsız kalmalı!
        let big_rgb = image::RgbImage::from_pixel(2400, 1200, image::Rgb([40, 120, 200]));
        let mut big_png = Vec::new();
        image::DynamicImage::ImageRgb8(big_rgb)
            .write_to(&mut Cursor::new(&mut big_png), image::ImageFormat::Png)
            .expect("Big PNG encode");
        let gpu_big = grid::decode_embedded_image_for_gpu(&big_png).expect("Big PNG GPU decode");
        assert!(
            gpu_big.size[0] <= grid::MAX_GPU_IMAGE_TEX_SIDE as usize
                && gpu_big.size[1] <= grid::MAX_GPU_IMAGE_TEX_SIDE as usize,
            "GPU dokusu <= 2048px olmalı: {:?}",
            gpu_big.size
        );
        assert_eq!(gpu_big.size, [2048, 1024]);

        // 4. Aynı bayt uzunluğundaki farklı görseller farklı içerik özeti üretmeli (bayat doku yok!)
        let mut alt_bytes = jpg_bytes.clone();
        if let Some(last) = alt_bytes.last_mut() {
            *last ^= 0xFF;
        }
        assert_eq!(jpg_bytes.len(), alt_bytes.len());
        assert_ne!(
            grid::image_bytes_content_hash(&jpg_bytes),
            grid::image_bytes_content_hash(&alt_bytes)
        );

        // 5. `insert_image_from_path`, koruma kilidi, pano RGBA yapıştırma ve canlı çizim
        let mut st = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));
        let tmp_jpg = std::env::temp_dir().join("anvilgrid_v956_embed_test.jpg");
        std::fs::write(&tmp_jpg, &jpg_bytes).expect("write tmp jpg");
        assert!(state::is_supported_image_path(&tmp_jpg));
        assert!(!state::is_supported_image_path(std::path::Path::new("rapor.xlsx")));

        st.selection.set_single(2, 1); // B3
        st.insert_image_from_path(&tmp_jpg).expect("JPEG gömülmeli");
        let _ = std::fs::remove_file(&tmp_jpg);
        assert_eq!(st.wb.sheets[0].images.len(), 1);
        assert_eq!(st.wb.sheets[0].images[0].ext, "jpg");
        assert_eq!(st.wb.sheets[0].images[0].anchor_row, 2);
        assert_eq!(st.wb.sheets[0].images[0].anchor_col, 1);
        assert_eq!(st.wb.sheets[0].images[0].bytes, jpg_bytes);
        assert!(st.wb.dirty);

        // Büyük görseli ekle: ekran boyutu <= 480px, ham baytlar 2400x1200 kayıpsız!
        st.selection.set_single(0, 0);
        st.insert_image_bytes("buyuk.png", "png", big_png.clone()).expect("Big PNG gömülmeli");
        assert_eq!(st.wb.sheets[0].images[1].width_px, 480);
        assert_eq!(st.wb.sheets[0].images[1].height_px, 240);
        assert_eq!(st.wb.sheets[0].images[1].bytes, big_png);

        // Pano RGBA görseli PNG olarak gömülmeli
        st.paste_rgba_image(16, 8, vec![200u8; 16 * 8 * 4]).expect("Pano RGBA gömülmeli");
        assert_eq!(st.wb.sheets[0].images.len(), 3);
        assert_eq!(st.wb.sheets[0].images[2].ext, "png");

        // Kare çizimi: tüm 3 görsel hatasız GPU dokusuna yüklenmeli!
        let _ = run_frame(&ctx, &mut st, vec![]);
        assert!(st.image_tex_failed.is_empty(), "Hiçbir geçerli görsel başarısız sayılmamalı!");
        assert!(!st.image_tex_cache.is_empty(), "JPEG/PNG GPU doku önbelleğine yüklenmeli!");

        // Korumalı sayfaya görsel eklenememeli
        st.wb.sheets[0].protected = true;
        assert!(st.insert_image_bytes("yasak.jpg", "jpg", jpg_bytes.clone()).is_err());
        assert_eq!(st.wb.sheets[0].images.len(), 3);

        // 6. Dondurulmuş bölme (freeze_rows=2, freeze_cols=2) çapa konumlandırması kaydırmadan etkilenmemeli!
        st.wb.sheets[0].protected = false;
        st.wb.sheets[0].freeze_rows = 2;
        st.wb.sheets[0].freeze_cols = 2;
        let rm = grid::RowMetrics::build(&st.wb.sheets[0], 100, 2, 1.0, 22.0);
        let cells_rect = Rect::from_min_size(Pos2::new(50.0, 200.0), Vec2::new(1000.0, 600.0));
        let (frozen_rect, _, _) = grid::floating_image_screen_rect(
            &st.wb.sheets[0],
            &rm,
            2,
            160.0,
            cells_rect,
            400.0,
            600.0,
            1.0,
            0,
            0,
            100,
            80,
        );
        assert_eq!(frozen_rect.min, Pos2::new(50.0, 200.0), "Dondurulmuş bölme görseli kaymamalı!");
        let (scroll_rect, _, _) = grid::floating_image_screen_rect(
            &st.wb.sheets[0],
            &rm,
            2,
            160.0,
            cells_rect,
            400.0,
            600.0,
            1.0,
            5,
            5,
            100,
            80,
        );
        assert!(scroll_rect.min.x < cells_rect.min.x + 160.0, "Kaydırılan alan görseli scroll_x kadar kaymalı!");

        // 7. Dosya ilişkilendirmeleri `.xltx`, `.xltm`, `.xlt` uzantılarını içermeli
        for ext in [".xltx", ".xltm", ".xlt"] {
            assert!(
                settings::SUPPORTED_DEFAULT_EXTENSIONS.contains(&ext),
                "{} desteklenen uzantılarda olmalı!",
                ext
            );
        }
    }

    #[test]
    fn test_v957_rich_cf_html_clipboard_roundtrip_and_excel_paste() {
        use anvilgrid_core::{BorderLine, CellBorders, CellStyle, HAlign, NumberFormat, VAlign};
        use egui::Context;

        let ctx = Context::default();
        let mut st = AppState::new(fonts::SystemFontManager::discover_and_init(&ctx));

        // 1. AnvilGrid tablosunu stilli + kenarlıklı + birleştirilmiş kur ve CF_HTML üret
        st.wb.sheets[0].set_cell_raw(
            0,
            0,
            CellValue::Text("Şube\nBaşlık".to_string()),
            &mut st.wb.string_pool,
        );
        st.wb.sheets[0].merged_ranges.push((0, 0, 0, 1));
        let mut header_st = CellStyle::default();
        header_st.bold = true;
        header_st.bg_color = Some(ColorRgb::new(220, 252, 231));
        header_st.borders = CellBorders::all(BorderLine::Medium, Some(ColorRgb::new(6, 95, 70)));
        header_st.h_align = HAlign::Center;
        header_st.v_align = VAlign::Top;
        let hdr_sid = st.wb.style_table.intern(header_st);
        st.wb.sheets[0].set_style_id(0, 0, hdr_sid);

        st.wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("00742".to_string()), &mut st.wb.string_pool);
        st.wb.sheets[0].set_cell_raw(1, 1, CellValue::Float(1985.25), &mut st.wb.string_pool);
        let mut money_st = CellStyle::default();
        money_st.num_fmt = NumberFormat::CurrencyTry;
        money_st.borders.bottom = BorderLine::Double;
        money_st.borders.color = Some(ColorRgb::new(0, 0, 0));
        let money_sid = st.wb.style_table.intern(money_st);
        st.wb.sheets[0].set_style_id(1, 1, money_sid);

        st.selection.anchor = state::CellCoord { row: 0, col: 0 };
        st.selection.focus = state::CellCoord { row: 1, col: 1 };
        st.copy_selection_to_clipboard();
        let clip = st.internal_clipboard.as_ref().expect("internal_clipboard");
        let cf_html = rich_clipboard::build_cf_html_clipboard_payload(
            &st.wb,
            0,
            &clip.row_phys_origins,
            0,
            1,
            &clip.merged_ranges,
            &clip.row_heights,
            &clip.col_widths,
        )
        .expect("CF_HTML üretilmeli");

        // 2. Harici Excel CF_HTML olarak D5 (row=4, col=3) konumuna yapıştır + tüm biçim/kenarlık/birleştirmeleri doğrula!
        let parsed = rich_clipboard::parse_cf_html_table(&cf_html).expect("CF_HTML ayrıştırılmalı");
        st.selection.set_single(4, 3);
        assert!(st.paste_external_html_table(&parsed, state::PasteSpecialMode::All, false));
        assert_eq!(
            st.wb.sheets[0].get_cell(4, 3, &st.wb.string_pool),
            CellValue::Text("Şube\nBaşlık".to_string())
        );
        let pasted_hdr = st.wb.style_table.get(st.wb.sheets[0].get_style_id(4, 3));
        assert!(pasted_hdr.bold);
        assert_eq!(pasted_hdr.bg_color, Some(ColorRgb::new(220, 252, 231)));
        assert_eq!(pasted_hdr.borders.top, BorderLine::Medium);
        assert_eq!(pasted_hdr.borders.color, Some(ColorRgb::new(6, 95, 70)));
        assert_eq!(pasted_hdr.h_align, HAlign::Center);
        assert!(st.wb.sheets[0].merged_ranges.contains(&(4, 3, 4, 4)));
        assert_eq!(
            st.wb.sheets[0].get_cell(5, 3, &st.wb.string_pool),
            CellValue::Text("00742".to_string())
        );
        assert_eq!(
            st.wb.sheets[0].get_cell(5, 4, &st.wb.string_pool),
            CellValue::Float(1985.25)
        );
        let pasted_money = st.wb.style_table.get(st.wb.sheets[0].get_style_id(5, 4));
        assert_eq!(pasted_money.borders.bottom, BorderLine::Double);
        assert_eq!(pasted_money.num_fmt, NumberFormat::CurrencyTry);

        // 3. Ctrl+Z (Undo) yapıştırılan değer ve stilleri tamamen geri almalı!
        st.perform_undo();
        assert_eq!(st.wb.sheets[0].get_cell(4, 3, &st.wb.string_pool), CellValue::Empty);
        assert_eq!(st.wb.sheets[0].get_style_id(4, 3), 0);

        // 4. ValuesOnly modu hedef stili bozmamalı, FormatsOnly modu hedef değeri bozmamalı!
        st.wb.sheets[0].set_cell_raw(10, 0, CellValue::Int(777), &mut st.wb.string_pool);
        st.selection.set_single(10, 0);
        assert!(st.paste_external_html_table(&parsed, state::PasteSpecialMode::FormatsOnly, false));
        assert_eq!(st.wb.sheets[0].get_cell(10, 0, &st.wb.string_pool), CellValue::Int(777));
        assert!(st.wb.style_table.get(st.wb.sheets[0].get_style_id(10, 0)).bold);

        st.selection.set_single(14, 0);
        assert!(st.paste_external_html_table(&parsed, state::PasteSpecialMode::ValuesOnly, false));
        assert_eq!(
            st.wb.sheets[0].get_cell(14, 0, &st.wb.string_pool),
            CellValue::Text("Şube\nBaşlık".to_string())
        );
        assert!(!st.wb.style_table.get(st.wb.sheets[0].get_style_id(14, 0)).bold);

        // 5. Korumalı sayfada kilitli hücreye harici CF_HTML yazılmamalı!
        st.wb.sheets[0].protected = true;
        st.selection.set_single(20, 0);
        assert!(st.paste_external_html_table(&parsed, state::PasteSpecialMode::All, false));
        assert_eq!(st.wb.sheets[0].get_cell(20, 0, &st.wb.string_pool), CellValue::Empty);
    }
}
