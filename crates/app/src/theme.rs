//! MS Excel 365 açık renk paleti ve Windows Türkçe sistem fontları (`Segoe UI`/`Calibri`) yükleyicisi.

use egui::{Color32, FontData, FontDefinitions, FontFamily, Stroke, Style, Visuals};
use std::sync::Arc;

// Authentic MS Excel 365 color palette
pub const EXCEL_GREEN: Color32 = Color32::from_rgb(33, 115, 70); // #217346
pub const EXCEL_GREEN_DARK: Color32 = Color32::from_rgb(24, 92, 55); // #185C37
pub const EXCEL_GREEN_LIGHT: Color32 = Color32::from_rgb(230, 244, 234); // #E6F4EA
pub const EXCEL_SELECTION_FILL: Color32 = Color32::from_rgba_premultiplied(33, 115, 70, 28);
pub const EXCEL_RIBBON_BG: Color32 = Color32::from_rgb(243, 243, 243); // #F3F3F3
pub const EXCEL_RIBBON_BORDER: Color32 = Color32::from_rgb(212, 212, 212);
pub const EXCEL_HEADER_BG: Color32 = Color32::from_rgb(243, 243, 243);
pub const EXCEL_HEADER_ACTIVE_BG: Color32 = Color32::from_rgb(211, 240, 224);
pub const EXCEL_HEADER_TEXT: Color32 = Color32::from_rgb(68, 68, 68);
pub const EXCEL_GRID_LINE: Color32 = Color32::from_rgb(217, 217, 217);
pub const EXCEL_CELL_TEXT: Color32 = Color32::from_rgb(30, 30, 30);
pub const EXCEL_FILTER_ACTIVE_ROW_TEXT: Color32 = Color32::from_rgb(0, 102, 204); // Excel's signature blue row numbers when filtered!
pub const EXCEL_DANGER_RED: Color32 = Color32::from_rgb(196, 43, 28);
pub const EXCEL_STATUS_BG: Color32 = Color32::from_rgb(243, 243, 243);

pub fn apply_excel_theme(ctx: &egui::Context) {
    setup_windows_turkish_fonts(ctx);

    let mut style = Style::default();
    let mut visuals = Visuals::light();
    visuals.panel_fill = Color32::WHITE;
    visuals.window_fill = Color32::WHITE;
    visuals.extreme_bg_color = Color32::WHITE;
    visuals.faint_bg_color = EXCEL_RIBBON_BG;
    visuals.selection.bg_fill = EXCEL_GREEN;
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, EXCEL_RIBBON_BORDER);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(247, 247, 247);
    visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, EXCEL_CELL_TEXT);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(225, 238, 230);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(225, 238, 230);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, EXCEL_GREEN_DARK);
    visuals.widgets.active.bg_fill = EXCEL_GREEN_LIGHT;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, EXCEL_GREEN_DARK);
    visuals.window_stroke = Stroke::new(1.0_f32, Color32::from_rgb(190, 190, 190));

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(5.0, 4.0);
    style.spacing.button_padding = egui::vec2(7.0, 3.0);
    ctx.set_style(style);
}

/// Loads Windows Segoe UI / Calibri fonts so Turkish characters (`ç, ğ, ı, İ, ö, ş, ü`) render crisply like MS Excel.
fn setup_windows_turkish_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let candidates = [
        ("segoe_ui", "C:\\Windows\\Fonts\\segoeui.ttf"),
        ("calibri", "C:\\Windows\\Fonts\\calibri.ttf"),
        ("arial", "C:\\Windows\\Fonts\\arial.ttf"),
    ];

    for (name, path) in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert(name.to_owned(), Arc::new(FontData::from_owned(bytes)));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, name.to_owned());
            break;
        }
    }

    if let Ok(bytes) = std::fs::read("C:\\Windows\\Fonts\\consola.ttf") {
        fonts
            .font_data
            .insert("consolas".to_owned(), Arc::new(FontData::from_owned(bytes)));
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "consolas".to_owned());
    }

    ctx.set_fonts(fonts);
}
