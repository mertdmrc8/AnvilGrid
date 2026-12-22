//! `RustExcel`: Saf Native Rust (`egui` / `glow`) MS Excel 365 arayüzlü, ultra düşük RAM elektronik tablo uygulaması.
//!
//! WebView veya ağır DX12/Vulkan sürücü yığını olmadan hafif OpenGL (`glow`) arka ucu ile
//! yalnızca ekranda görünür hücreleri keskin sistem fontlarıyla çizer ve GitHub Releases üzerinden güncellenir.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod dialogs;
mod filter_popup;
mod fonts;
mod grid;
mod icons;
mod ribbon;
mod state;
mod status_bar;
mod theme;
mod updater;

use std::path::PathBuf;

use eframe::egui;

use state::AppState;

struct RustExcelApp {
    state: AppState,
}

impl RustExcelApp {
    fn new(cc: &eframe::CreationContext<'_>, initial_file: Option<PathBuf>) -> Self {
        let font_mgr = fonts::SystemFontManager::discover_and_init(&cc.egui_ctx);
        updater::cleanup_old_binary();

        let mut state = AppState::new(font_mgr);
        theme::apply_excel_theme(&cc.egui_ctx, state.theme_mode);
        state.theme_dirty = false;
        updater::check_for_updates_async(state.update_tx.clone(), cc.egui_ctx.clone());

        if let Some(path) = initial_file {
            if path.exists() {
                state.open_path_async(path);
            }
        }
        Self { state }
    }
}

impl eframe::App for RustExcelApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.state.theme_dirty {
            theme::apply_excel_theme(ctx, self.state.theme_mode);
            self.state.theme_dirty = false;
        }

        self.state.poll_background_events(ctx);

        // Sürükle-bırak dosya açma
        let dropped: Option<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .first()
                .and_then(|f| f.path.clone())
        });
        if let Some(path) = dropped {
            self.state.open_path_async(path);
        }

        // Üst MS Excel 365 Şerit Menü + Formül Çubuğu
        ribbon::draw_top_chrome(ctx, &mut self.state);

        // Alt Sayfa Sekmeleri + Durum Çubuğu
        status_bar::draw_bottom_bars(ctx, &mut self.state);

        // 64-bit Sanal Elektronik Tablo Izgarası
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                grid::draw_spreadsheet_grid(ui, &mut self.state);
            });

        // AutoFilter Açılır Penceresi, Şerit Seçicileri (Font/Renk/Kenarlık) ve Diyaloglar
        ribbon::draw_ribbon_popups(ctx, &mut self.state);
        filter_popup::draw_filter_popup(ctx, &mut self.state);
        dialogs::draw_dialogs(ctx, &mut self.state);

        // Yeni lazy-load font yüklendiyse GPU font atlasını güncelle
        self.state.fonts.flush_if_dirty(ctx);

        if self.state.busy_label.is_some() || self.state.updating_now {
            ctx.request_repaint();
        }
    }
}

fn main() -> eframe::Result<()> {
    let initial_file = std::env::args_os().nth(1).map(PathBuf::from);

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(format!(
                "RustExcel v{} — Yüksek Performanslı Elektronik Tablo",
                updater::CURRENT_VERSION
            ))
            .with_inner_size([1360.0, 820.0])
            .with_min_inner_size([920.0, 560.0])
            .with_drag_and_drop(true),
        multisampling: 0,
        depth_buffer: 0,
        stencil_buffer: 0,
        ..Default::default()
    };

    eframe::run_native(
        "RustExcel",
        native_options,
        Box::new(move |cc| Ok(Box::new(RustExcelApp::new(cc, initial_file)))),
    )
}
