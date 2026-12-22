//! `RustExcel`: Saf Native Rust (`egui` / `wgpu`) MS Excel arayüzlü elektronik tablo uygulaması.
//!
//! WebView veya ağır çalışma zamanı kullanmadan, GPU hızlandırmalı 64-bit sanal ızgara ile
//! yalnızca ekranda görünen hücreleri çizer ve GitHub Releases üzerinden otomatik güncellenir.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod dialogs;
mod filter_popup;
mod grid;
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
        theme::apply_excel_theme(&cc.egui_ctx);
        updater::cleanup_old_binary();

        let mut state = AppState::new();
        updater::check_for_updates_async(state.update_tx.clone());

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
        self.state.poll_background_events(ctx);

        // Support drag-and-drop of Excel/CSV files directly onto the window
        let dropped: Option<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .first()
                .and_then(|f| f.path.clone())
        });
        if let Some(path) = dropped {
            self.state.open_path_async(path);
        }

        // Top MS Excel Chrome: Green Title/Tabs + Ribbon + Name Box + Formula Bar
        ribbon::draw_top_chrome(ctx, &mut self.state);

        // Bottom Bars: Sheet Tabs + Excel Status Bar
        status_bar::draw_bottom_bars(ctx, &mut self.state);

        // Central 64-bit Virtual Spreadsheet Grid
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                grid::draw_spreadsheet_grid(ui, &mut self.state);
            });

        // Floating AutoFilter Popup & Modal Dialogs
        filter_popup::draw_filter_popup(ctx, &mut self.state);
        dialogs::draw_dialogs(ctx, &mut self.state);

        // Keep UI repainting smoothly while background I/O or update is running
        if self.state.busy_label.is_some() || self.state.updating_now {
            ctx.request_repaint();
        }
    }
}

fn main() -> eframe::Result<()> {
    let initial_file = std::env::args_os().nth(1).map(PathBuf::from);

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("RustExcel — Yüksek Performanslı Elektronik Tablo")
            .with_inner_size([1360.0, 820.0])
            .with_min_inner_size([900.0, 560.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };

    eframe::run_native(
        "RustExcel",
        native_options,
        Box::new(move |cc| Ok(Box::new(RustExcelApp::new(cc, initial_file)))),
    )
}
