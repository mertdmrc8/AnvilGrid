//! MS Excel 365 Koyu/Açık tema renk paleti ve MS Office 40'lı renk kartelası.

use egui::{Color32, FontFamily, FontId, Stroke, Style, Visuals};
use rustexcel_core::ColorRgb;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

/// MS Office tarzı 40'lı küratörlü renk paleti (Dolgu, Yazı Tipi ve Kenarlık seçicileri için).
pub const OFFICE_COLOR_PALETTE: &[&[ColorRgb]] = &[
    &[
        ColorRgb::new(255, 255, 255),
        ColorRgb::new(242, 242, 242),
        ColorRgb::new(217, 217, 217),
        ColorRgb::new(166, 166, 166),
        ColorRgb::new(127, 127, 127),
        ColorRgb::new(89, 89, 89),
        ColorRgb::new(38, 38, 38),
        ColorRgb::new(0, 0, 0),
    ],
    &[
        ColorRgb::new(252, 228, 214),
        ColorRgb::new(255, 242, 204),
        ColorRgb::new(226, 239, 218),
        ColorRgb::new(217, 225, 242),
        ColorRgb::new(221, 235, 247),
        ColorRgb::new(237, 225, 245),
        ColorRgb::new(255, 220, 224),
        ColorRgb::new(217, 242, 242),
    ],
    &[
        ColorRgb::new(244, 176, 132),
        ColorRgb::new(255, 217, 102),
        ColorRgb::new(169, 208, 142),
        ColorRgb::new(142, 169, 219),
        ColorRgb::new(155, 194, 230),
        ColorRgb::new(180, 150, 215),
        ColorRgb::new(242, 139, 130),
        ColorRgb::new(112, 196, 196),
    ],
    &[
        ColorRgb::new(192, 0, 0),
        ColorRgb::new(255, 0, 0),
        ColorRgb::new(255, 192, 0),
        ColorRgb::new(255, 255, 0),
        ColorRgb::new(146, 208, 80),
        ColorRgb::new(0, 176, 80),
        ColorRgb::new(0, 176, 240),
        ColorRgb::new(0, 112, 192),
    ],
    &[
        ColorRgb::new(131, 60, 12),
        ColorRgb::new(128, 96, 0),
        ColorRgb::new(33, 115, 70),
        ColorRgb::new(47, 85, 151),
        ColorRgb::new(31, 78, 120),
        ColorRgb::new(112, 48, 160),
        ColorRgb::new(156, 0, 6),
        ColorRgb::new(0, 32, 96),
    ],
];

#[derive(Clone, Copy, Debug)]
pub struct ExcelPalette {
    pub dark: bool,
    pub excel_green: Color32,
    pub excel_green_bright: Color32,
    pub danger_red: Color32,

    pub title_bg: Color32,
    pub ribbon_outer_bg: Color32,
    pub ribbon_card_bg: Color32,
    pub ribbon_border: Color32,
    pub ribbon_divider: Color32,
    pub ribbon_group_label: Color32,
    pub btn_hover_bg: Color32,
    pub btn_active_bg: Color32,

    pub formula_bar_bg: Color32,
    pub input_bg: Color32,
    pub input_border: Color32,
    pub text_primary: Color32,
    pub text_muted: Color32,
    pub icon_stroke: Color32,

    pub grid_bg: Color32,
    pub grid_line: Color32,
    pub header_bg: Color32,
    pub header_active_bg: Color32,
    pub header_border: Color32,
    pub header_text: Color32,
    pub header_active_text: Color32,
    pub selection_fill: Color32,
    pub filter_row_blue: Color32,

    pub tab_bar_bg: Color32,
    pub tab_inactive_bg: Color32,
    pub tab_active_bg: Color32,
    pub status_bg: Color32,
    pub scrollbar_track: Color32,
    pub scrollbar_thumb: Color32,
    pub scrollbar_thumb_hover: Color32,
}

impl ExcelPalette {
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Light => Self::light(),
        }
    }

    pub fn dark() -> Self {
        Self {
            dark: true,
            excel_green: Color32::from_rgb(33, 115, 70),
            excel_green_bright: Color32::from_rgb(56, 178, 108),
            danger_red: Color32::from_rgb(209, 52, 56),

            title_bg: Color32::from_rgb(28, 28, 28),
            ribbon_outer_bg: Color32::from_rgb(28, 28, 28),
            ribbon_card_bg: Color32::from_rgb(42, 42, 42),
            ribbon_border: Color32::from_rgb(64, 64, 64),
            ribbon_divider: Color32::from_rgb(72, 72, 72),
            ribbon_group_label: Color32::from_rgb(165, 165, 165),
            btn_hover_bg: Color32::from_rgb(58, 58, 58),
            btn_active_bg: Color32::from_rgb(33, 82, 54),

            formula_bar_bg: Color32::from_rgb(30, 30, 30),
            input_bg: Color32::from_rgb(38, 38, 38),
            input_border: Color32::from_rgb(74, 74, 74),
            text_primary: Color32::from_rgb(238, 238, 238),
            text_muted: Color32::from_rgb(168, 168, 168),
            icon_stroke: Color32::from_rgb(220, 220, 220),

            grid_bg: Color32::from_rgb(24, 24, 24),
            grid_line: Color32::from_rgb(52, 52, 52),
            header_bg: Color32::from_rgb(36, 36, 36),
            header_active_bg: Color32::from_rgb(30, 68, 46),
            header_border: Color32::from_rgb(66, 66, 66),
            header_text: Color32::from_rgb(200, 200, 200),
            header_active_text: Color32::from_rgb(110, 224, 156),
            selection_fill: Color32::from_rgba_unmultiplied(56, 178, 108, 38),
            filter_row_blue: Color32::from_rgb(96, 175, 255),

            tab_bar_bg: Color32::from_rgb(30, 30, 30),
            tab_inactive_bg: Color32::from_rgb(40, 40, 40),
            tab_active_bg: Color32::from_rgb(24, 24, 24),
            status_bg: Color32::from_rgb(28, 28, 28),
            scrollbar_track: Color32::from_rgb(32, 32, 32),
            scrollbar_thumb: Color32::from_rgb(88, 88, 88),
            scrollbar_thumb_hover: Color32::from_rgb(120, 120, 120),
        }
    }

    pub fn light() -> Self {
        Self {
            dark: false,
            excel_green: Color32::from_rgb(33, 115, 70),
            excel_green_bright: Color32::from_rgb(33, 115, 70),
            danger_red: Color32::from_rgb(196, 43, 28),

            title_bg: Color32::from_rgb(33, 115, 70),
            ribbon_outer_bg: Color32::from_rgb(243, 243, 243),
            ribbon_card_bg: Color32::from_rgb(252, 252, 252),
            ribbon_border: Color32::from_rgb(212, 212, 212),
            ribbon_divider: Color32::from_rgb(218, 218, 218),
            ribbon_group_label: Color32::from_rgb(102, 102, 102),
            btn_hover_bg: Color32::from_rgb(232, 242, 236),
            btn_active_bg: Color32::from_rgb(211, 236, 221),

            formula_bar_bg: Color32::from_rgb(245, 245, 245),
            input_bg: Color32::WHITE,
            input_border: Color32::from_rgb(206, 206, 206),
            text_primary: Color32::from_rgb(32, 32, 32),
            text_muted: Color32::from_rgb(102, 102, 102),
            icon_stroke: Color32::from_rgb(56, 56, 56),

            grid_bg: Color32::WHITE,
            grid_line: Color32::from_rgb(217, 217, 217),
            header_bg: Color32::from_rgb(243, 243, 243),
            header_active_bg: Color32::from_rgb(211, 240, 224),
            header_border: Color32::from_rgb(198, 198, 198),
            header_text: Color32::from_rgb(68, 68, 68),
            header_active_text: Color32::from_rgb(24, 92, 55),
            selection_fill: Color32::from_rgba_unmultiplied(33, 115, 70, 30),
            filter_row_blue: Color32::from_rgb(0, 102, 204),

            tab_bar_bg: Color32::from_rgb(235, 235, 235),
            tab_inactive_bg: Color32::from_rgb(225, 225, 225),
            tab_active_bg: Color32::WHITE,
            status_bg: Color32::from_rgb(243, 243, 243),
            scrollbar_track: Color32::from_rgb(240, 240, 240),
            scrollbar_thumb: Color32::from_rgb(188, 188, 188),
            scrollbar_thumb_hover: Color32::from_rgb(142, 142, 142),
        }
    }
}

pub fn bold_font(size: f32) -> FontId {
    FontId::new(size.round(), FontFamily::Name("semibold".into()))
}

pub fn regular_font(size: f32) -> FontId {
    FontId::new(size.round(), FontFamily::Proportional)
}

pub fn apply_excel_theme(ctx: &egui::Context, mode: ThemeMode) {
    let pal = ExcelPalette::for_mode(mode);
    let mut style = Style::default();
    let mut visuals = if pal.dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.panel_fill = pal.grid_bg;
    visuals.window_fill = pal.ribbon_card_bg;
    visuals.extreme_bg_color = pal.input_bg;
    visuals.faint_bg_color = pal.ribbon_outer_bg;
    visuals.override_text_color = Some(pal.text_primary);
    visuals.selection.bg_fill = pal.excel_green;
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);

    visuals.widgets.noninteractive.bg_fill = pal.ribbon_card_bg;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, pal.ribbon_border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, pal.text_primary);

    visuals.widgets.inactive.bg_fill = pal.input_bg;
    visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, pal.input_border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, pal.text_primary);

    visuals.widgets.hovered.bg_fill = pal.btn_hover_bg;
    visuals.widgets.hovered.weak_bg_fill = pal.btn_hover_bg;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, pal.ribbon_border);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, pal.text_primary);

    visuals.widgets.active.bg_fill = pal.btn_active_bg;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, pal.text_primary);
    visuals.window_stroke = Stroke::new(1.0_f32, pal.ribbon_border);

    style.text_styles.insert(egui::TextStyle::Small, regular_font(11.0));
    style.text_styles.insert(egui::TextStyle::Body, regular_font(12.0));
    style.text_styles.insert(egui::TextStyle::Button, regular_font(12.0));
    style.text_styles.insert(egui::TextStyle::Heading, bold_font(15.0));
    style.text_styles.insert(
        egui::TextStyle::Monospace,
        FontId::new(12.0, FontFamily::Monospace),
    );

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(4.0, 3.0);
    style.spacing.button_padding = egui::vec2(6.0, 3.0);
    ctx.set_style(style);
}
