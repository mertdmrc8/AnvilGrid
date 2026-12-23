//! AnvilGrid Koyu/Açık tema renk paleti ve 40'lı renk kartelası.

use egui::{Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, Response, Sense, Stroke, Style, Ui, Vec2, Visuals};
use anvilgrid_core::ColorRgb;
use serde::{Deserialize, Serialize};

/// AnvilGrid Modern Tema Seçenekleri (5 tam kalibreli renk paleti).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThemeMode {
    #[default]
    Dark,
    DarkGray,
    Light,
    White,
    Midnight,
}

impl ThemeMode {
    pub const ALL: &'static [ThemeMode] = &[
        ThemeMode::Dark,
        ThemeMode::DarkGray,
        ThemeMode::Light,
        ThemeMode::White,
        ThemeMode::Midnight,
    ];

    pub fn label_tr(self) -> &'static str {
        match self {
            ThemeMode::Dark => "Koyu (Siyah)",
            ThemeMode::DarkGray => "Koyu Gri",
            ThemeMode::Light => "Renkli (Anvil Yeşili)",
            ThemeMode::White => "Beyaz (Minimal)",
            ThemeMode::Midnight => "Gece Mavisi",
        }
    }

    pub fn desc_tr(self) -> &'static str {
        match self {
            ThemeMode::Dark => "Yüksek kontrastlı modern koyu AnvilGrid görünümü",
            ThemeMode::DarkGray => "Koyu Gri — göz yormayan nötr grafit tonlar",
            ThemeMode::Light => "İmza Anvil yeşili üst bar ve aydınlık beyaz çalışma alanı",
            ThemeMode::White => "Beyaz — ultra sade ve minimalist açık tema",
            ThemeMode::Midnight => "Derin lacivert-slate arka plan ve zümrüt yeşili vurgular",
        }
    }

    pub fn is_dark(self) -> bool {
        matches!(self, ThemeMode::Dark | ThemeMode::DarkGray | ThemeMode::Midnight)
    }

    /// Üst sekme çubuğu açık renkli mi? (`White` temada üst çubuk metin/simgeleri koyu çizilir.)
    pub fn has_light_title_bar(self) -> bool {
        matches!(self, ThemeMode::White)
    }

    /// Windows 10/11 DWM üst başlık çubuğu renkleri: `(caption_rgb, text_rgb, border_rgb, dark_caption)`.
    pub fn window_titlebar_colors(self) -> ([u8; 3], [u8; 3], [u8; 3], bool) {
        let pal = ExcelPalette::for_mode(self);
        let dark_caption = !self.has_light_title_bar();
        let text = if dark_caption {
            if pal.dark {
                pal.text_primary
            } else {
                Color32::WHITE
            }
        } else {
            pal.text_primary
        };
        (
            [pal.title_bg.r(), pal.title_bg.g(), pal.title_bg.b()],
            [text.r(), text.g(), text.b()],
            [pal.ribbon_border.r(), pal.ribbon_border.g(), pal.ribbon_border.b()],
            dark_caption,
        )
    }
}

/// 40'lı küratörlü renk paleti (Dolgu, Yazı Tipi ve Kenarlık seçicileri için).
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
            ThemeMode::DarkGray => Self::dark_gray(),
            ThemeMode::Light => Self::light(),
            ThemeMode::White => Self::white(),
            ThemeMode::Midnight => Self::midnight(),
        }
    }

    pub fn dark() -> Self {
        Self {
            dark: true,
            excel_green: Color32::from_rgb(24, 128, 72),
            excel_green_bright: Color32::from_rgb(62, 198, 122),
            danger_red: Color32::from_rgb(220, 62, 66),

            title_bg: Color32::from_rgb(24, 27, 31),
            ribbon_outer_bg: Color32::from_rgb(24, 27, 31),
            ribbon_card_bg: Color32::from_rgb(35, 39, 45),
            ribbon_border: Color32::from_rgb(56, 62, 70),
            ribbon_divider: Color32::from_rgb(60, 66, 75),
            ribbon_group_label: Color32::from_rgb(154, 162, 174),
            btn_hover_bg: Color32::from_rgb(50, 56, 64),
            btn_active_bg: Color32::from_rgb(26, 74, 49),

            formula_bar_bg: Color32::from_rgb(29, 32, 37),
            input_bg: Color32::from_rgb(22, 25, 29),
            input_border: Color32::from_rgb(60, 66, 76),
            text_primary: Color32::from_rgb(240, 243, 247),
            text_muted: Color32::from_rgb(160, 168, 180),
            icon_stroke: Color32::from_rgb(218, 224, 232),

            grid_bg: Color32::from_rgb(21, 24, 28),
            grid_line: Color32::from_rgb(42, 47, 54),
            header_bg: Color32::from_rgb(31, 35, 40),
            header_active_bg: Color32::from_rgb(26, 64, 45),
            header_border: Color32::from_rgb(54, 60, 68),
            header_text: Color32::from_rgb(196, 203, 212),
            header_active_text: Color32::from_rgb(96, 226, 152),
            selection_fill: Color32::from_rgba_unmultiplied(62, 198, 122, 36),
            filter_row_blue: Color32::from_rgb(104, 182, 255),

            tab_bar_bg: Color32::from_rgb(26, 29, 34),
            tab_inactive_bg: Color32::from_rgb(36, 40, 47),
            tab_active_bg: Color32::from_rgb(21, 24, 28),
            status_bg: Color32::from_rgb(22, 25, 29),
            scrollbar_track: Color32::from_rgb(26, 29, 34),
            scrollbar_thumb: Color32::from_rgb(76, 84, 94),
            scrollbar_thumb_hover: Color32::from_rgb(110, 120, 134),
        }
    }

    pub fn light() -> Self {
        Self {
            dark: false,
            excel_green: Color32::from_rgb(16, 124, 65),
            excel_green_bright: Color32::from_rgb(16, 124, 65),
            danger_red: Color32::from_rgb(196, 43, 28),

            title_bg: Color32::from_rgb(16, 124, 65),
            ribbon_outer_bg: Color32::from_rgb(242, 244, 247),
            ribbon_card_bg: Color32::from_rgb(255, 255, 255),
            ribbon_border: Color32::from_rgb(216, 222, 229),
            ribbon_divider: Color32::from_rgb(224, 229, 235),
            ribbon_group_label: Color32::from_rgb(98, 108, 120),
            btn_hover_bg: Color32::from_rgb(232, 244, 237),
            btn_active_bg: Color32::from_rgb(208, 236, 220),

            formula_bar_bg: Color32::from_rgb(246, 248, 250),
            input_bg: Color32::WHITE,
            input_border: Color32::from_rgb(206, 213, 221),
            text_primary: Color32::from_rgb(28, 33, 40),
            text_muted: Color32::from_rgb(96, 106, 118),
            icon_stroke: Color32::from_rgb(52, 60, 70),

            grid_bg: Color32::WHITE,
            grid_line: Color32::from_rgb(223, 228, 234),
            header_bg: Color32::from_rgb(244, 246, 249),
            header_active_bg: Color32::from_rgb(214, 241, 226),
            header_border: Color32::from_rgb(204, 211, 219),
            header_text: Color32::from_rgb(66, 74, 84),
            header_active_text: Color32::from_rgb(16, 104, 56),
            selection_fill: Color32::from_rgba_unmultiplied(16, 124, 65, 26),
            filter_row_blue: Color32::from_rgb(0, 102, 204),

            tab_bar_bg: Color32::from_rgb(236, 240, 244),
            tab_inactive_bg: Color32::from_rgb(226, 231, 236),
            tab_active_bg: Color32::WHITE,
            status_bg: Color32::from_rgb(244, 246, 249),
            scrollbar_track: Color32::from_rgb(240, 243, 246),
            scrollbar_thumb: Color32::from_rgb(184, 192, 202),
            scrollbar_thumb_hover: Color32::from_rgb(138, 148, 160),
        }
    }

    /// MS Excel 365 Koyu Gri (Dark Gray) teması.
    pub fn dark_gray() -> Self {
        Self {
            dark: true,
            excel_green: Color32::from_rgb(33, 138, 82),
            excel_green_bright: Color32::from_rgb(76, 208, 136),
            danger_red: Color32::from_rgb(226, 74, 78),

            title_bg: Color32::from_rgb(48, 52, 58),
            ribbon_outer_bg: Color32::from_rgb(56, 60, 67),
            ribbon_card_bg: Color32::from_rgb(68, 73, 81),
            ribbon_border: Color32::from_rgb(88, 94, 104),
            ribbon_divider: Color32::from_rgb(92, 99, 110),
            ribbon_group_label: Color32::from_rgb(184, 191, 202),
            btn_hover_bg: Color32::from_rgb(82, 88, 98),
            btn_active_bg: Color32::from_rgb(42, 92, 65),

            formula_bar_bg: Color32::from_rgb(60, 64, 72),
            input_bg: Color32::from_rgb(46, 50, 56),
            input_border: Color32::from_rgb(92, 99, 110),
            text_primary: Color32::from_rgb(242, 244, 248),
            text_muted: Color32::from_rgb(184, 191, 202),
            icon_stroke: Color32::from_rgb(228, 232, 238),

            grid_bg: Color32::from_rgb(42, 46, 52),
            grid_line: Color32::from_rgb(66, 72, 80),
            header_bg: Color32::from_rgb(54, 58, 66),
            header_active_bg: Color32::from_rgb(40, 86, 62),
            header_border: Color32::from_rgb(78, 84, 94),
            header_text: Color32::from_rgb(212, 218, 226),
            header_active_text: Color32::from_rgb(112, 234, 166),
            selection_fill: Color32::from_rgba_unmultiplied(76, 208, 136, 38),
            filter_row_blue: Color32::from_rgb(122, 194, 255),

            tab_bar_bg: Color32::from_rgb(50, 54, 60),
            tab_inactive_bg: Color32::from_rgb(62, 67, 75),
            tab_active_bg: Color32::from_rgb(42, 46, 52),
            status_bg: Color32::from_rgb(46, 50, 56),
            scrollbar_track: Color32::from_rgb(50, 54, 60),
            scrollbar_thumb: Color32::from_rgb(104, 112, 124),
            scrollbar_thumb_hover: Color32::from_rgb(138, 148, 162),
        }
    }

    /// MS Excel 365 Beyaz (Minimal White) teması.
    pub fn white() -> Self {
        Self {
            dark: false,
            excel_green: Color32::from_rgb(16, 124, 65),
            excel_green_bright: Color32::from_rgb(16, 124, 65),
            danger_red: Color32::from_rgb(196, 43, 28),

            title_bg: Color32::from_rgb(246, 247, 249),
            ribbon_outer_bg: Color32::from_rgb(250, 251, 252),
            ribbon_card_bg: Color32::WHITE,
            ribbon_border: Color32::from_rgb(225, 229, 235),
            ribbon_divider: Color32::from_rgb(232, 236, 240),
            ribbon_group_label: Color32::from_rgb(110, 118, 129),
            btn_hover_bg: Color32::from_rgb(238, 246, 241),
            btn_active_bg: Color32::from_rgb(214, 239, 225),

            formula_bar_bg: Color32::WHITE,
            input_bg: Color32::WHITE,
            input_border: Color32::from_rgb(214, 220, 226),
            text_primary: Color32::from_rgb(24, 28, 34),
            text_muted: Color32::from_rgb(102, 110, 122),
            icon_stroke: Color32::from_rgb(48, 56, 66),

            grid_bg: Color32::WHITE,
            grid_line: Color32::from_rgb(228, 232, 238),
            header_bg: Color32::from_rgb(248, 249, 251),
            header_active_bg: Color32::from_rgb(222, 244, 231),
            header_border: Color32::from_rgb(214, 220, 226),
            header_text: Color32::from_rgb(72, 80, 90),
            header_active_text: Color32::from_rgb(16, 110, 58),
            selection_fill: Color32::from_rgba_unmultiplied(16, 124, 65, 22),
            filter_row_blue: Color32::from_rgb(0, 102, 204),

            tab_bar_bg: Color32::from_rgb(246, 247, 249),
            tab_inactive_bg: Color32::from_rgb(236, 239, 243),
            tab_active_bg: Color32::WHITE,
            status_bg: Color32::from_rgb(248, 249, 251),
            scrollbar_track: Color32::from_rgb(244, 246, 248),
            scrollbar_thumb: Color32::from_rgb(194, 200, 208),
            scrollbar_thumb_hover: Color32::from_rgb(148, 156, 168),
        }
    }

    /// Modern Gece Mavisi (Midnight Slate) teması.
    pub fn midnight() -> Self {
        Self {
            dark: true,
            excel_green: Color32::from_rgb(16, 148, 96),
            excel_green_bright: Color32::from_rgb(52, 211, 153),
            danger_red: Color32::from_rgb(244, 63, 94),

            title_bg: Color32::from_rgb(15, 23, 42),
            ribbon_outer_bg: Color32::from_rgb(15, 23, 42),
            ribbon_card_bg: Color32::from_rgb(24, 35, 58),
            ribbon_border: Color32::from_rgb(45, 62, 92),
            ribbon_divider: Color32::from_rgb(51, 69, 102),
            ribbon_group_label: Color32::from_rgb(148, 163, 184),
            btn_hover_bg: Color32::from_rgb(36, 51, 82),
            btn_active_bg: Color32::from_rgb(17, 74, 62),

            formula_bar_bg: Color32::from_rgb(19, 29, 50),
            input_bg: Color32::from_rgb(12, 19, 36),
            input_border: Color32::from_rgb(51, 69, 102),
            text_primary: Color32::from_rgb(241, 245, 249),
            text_muted: Color32::from_rgb(148, 163, 184),
            icon_stroke: Color32::from_rgb(203, 213, 225),

            grid_bg: Color32::from_rgb(13, 20, 36),
            grid_line: Color32::from_rgb(30, 43, 68),
            header_bg: Color32::from_rgb(20, 30, 52),
            header_active_bg: Color32::from_rgb(18, 68, 58),
            header_border: Color32::from_rgb(42, 58, 88),
            header_text: Color32::from_rgb(186, 200, 220),
            header_active_text: Color32::from_rgb(74, 222, 170),
            selection_fill: Color32::from_rgba_unmultiplied(52, 211, 153, 34),
            filter_row_blue: Color32::from_rgb(96, 165, 250),

            tab_bar_bg: Color32::from_rgb(16, 25, 44),
            tab_inactive_bg: Color32::from_rgb(26, 38, 64),
            tab_active_bg: Color32::from_rgb(13, 20, 36),
            status_bg: Color32::from_rgb(14, 21, 38),
            scrollbar_track: Color32::from_rgb(16, 25, 44),
            scrollbar_thumb: Color32::from_rgb(64, 84, 120),
            scrollbar_thumb_hover: Color32::from_rgb(94, 118, 160),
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

    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.menu_corner_radius = CornerRadius::same(8);

    visuals.widgets.noninteractive.bg_fill = pal.ribbon_card_bg;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, pal.ribbon_border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, pal.text_primary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(6);

    let (btn_idle, btn_border, btn_hover, btn_hover_border, btn_active) = if pal.dark {
        (
            pal.tab_inactive_bg,
            pal.ribbon_border,
            pal.btn_hover_bg,
            pal.input_border,
            pal.btn_active_bg,
        )
    } else {
        (
            Color32::from_rgb(252, 252, 253),
            Color32::from_rgb(206, 210, 214),
            Color32::from_rgb(240, 245, 242),
            Color32::from_rgb(168, 196, 180),
            Color32::from_rgb(225, 238, 230),
        )
    };

    visuals.widgets.inactive.bg_fill = pal.input_bg;
    visuals.widgets.inactive.weak_bg_fill = btn_idle;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, btn_border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, pal.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);

    visuals.widgets.hovered.bg_fill = btn_hover;
    visuals.widgets.hovered.weak_bg_fill = btn_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, btn_hover_border);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, pal.text_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);

    visuals.widgets.active.bg_fill = btn_active;
    visuals.widgets.active.weak_bg_fill = btn_active;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, pal.excel_green);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, pal.text_primary);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);

    visuals.widgets.open.bg_fill = btn_hover;
    visuals.widgets.open.weak_bg_fill = btn_hover;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, pal.excel_green_bright);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, pal.text_primary);
    visuals.widgets.open.corner_radius = CornerRadius::same(6);
    visuals.window_stroke = Stroke::new(1.0_f32, pal.ribbon_border);
    visuals.window_shadow = egui::Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: Color32::from_black_alpha(if pal.dark { 165 } else { 46 }),
    };
    visuals.popup_shadow = egui::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(if pal.dark { 150 } else { 38 }),
    };

    style.text_styles.insert(egui::TextStyle::Small, regular_font(11.0));
    style.text_styles.insert(egui::TextStyle::Body, regular_font(12.0));
    style.text_styles.insert(egui::TextStyle::Button, regular_font(12.0));
    style.text_styles.insert(egui::TextStyle::Heading, bold_font(15.0));
    style.text_styles.insert(
        egui::TextStyle::Monospace,
        FontId::new(12.0, FontFamily::Monospace),
    );

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(6.0, 5.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.window_margin = egui::Margin::same(14);
    ctx.set_style(style);
}

#[derive(Clone, Copy)]
enum FluentBtnKind {
    Primary,
    Danger,
    Secondary,
}

fn draw_fluent_button(ui: &mut Ui, pal: &ExcelPalette, label: &str, kind: FluentBtnKind) -> Response {
    let enabled = ui.is_enabled();
    let font = match kind {
        FluentBtnKind::Secondary => regular_font(12.5),
        FluentBtnKind::Primary | FluentBtnKind::Danger => bold_font(12.5),
    };
    let text_color = if !enabled {
        pal.text_muted.gamma_multiply(0.65)
    } else {
        match kind {
            FluentBtnKind::Primary | FluentBtnKind::Danger => Color32::WHITE,
            FluentBtnKind::Secondary => pal.text_primary,
        }
    };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, text_color);
    let min_w = match kind {
        FluentBtnKind::Secondary => 82.0,
        FluentBtnKind::Primary | FluentBtnKind::Danger => 92.0,
    };
    let size = Vec2::new((galley.size().x + 30.0).max(min_w), 31.0);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let (fill, border, top_hi, bot_sh) = if !enabled {
        (
            pal.tab_inactive_bg.gamma_multiply(0.85),
            pal.ribbon_border.gamma_multiply(0.7),
            Color32::TRANSPARENT,
            Color32::TRANSPARENT,
        )
    } else {
        match kind {
            FluentBtnKind::Primary => {
                let idle = if pal.dark {
                    Color32::from_rgb(32, 134, 76)
                } else {
                    Color32::from_rgb(24, 118, 66)
                };
                let hover = if pal.dark {
                    Color32::from_rgb(42, 154, 90)
                } else {
                    Color32::from_rgb(30, 136, 78)
                };
                let active = Color32::from_rgb(18, 94, 52);
                let f = if resp.is_pointer_button_down_on() {
                    active
                } else if resp.hovered() {
                    hover
                } else {
                    idle
                };
                (
                    f,
                    Color32::from_rgba_unmultiplied(255, 255, 255, if resp.hovered() { 44 } else { 22 }),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 36),
                    Color32::from_rgba_unmultiplied(0, 0, 0, 58),
                )
            }
            FluentBtnKind::Danger => {
                let idle = if pal.dark {
                    Color32::from_rgb(204, 52, 44)
                } else {
                    Color32::from_rgb(196, 43, 28)
                };
                let hover = Color32::from_rgb(220, 62, 48);
                let active = Color32::from_rgb(164, 34, 22);
                let f = if resp.is_pointer_button_down_on() {
                    active
                } else if resp.hovered() {
                    hover
                } else {
                    idle
                };
                (
                    f,
                    Color32::from_rgba_unmultiplied(255, 255, 255, if resp.hovered() { 40 } else { 20 }),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 34),
                    Color32::from_rgba_unmultiplied(0, 0, 0, 58),
                )
            }
            FluentBtnKind::Secondary => {
                let (idle, hover, active, stroke_idle, stroke_hover) = if pal.dark {
                    (
                        pal.tab_inactive_bg,
                        pal.btn_hover_bg,
                        pal.btn_active_bg,
                        pal.ribbon_border,
                        pal.input_border,
                    )
                } else {
                    (
                        Color32::from_rgb(252, 252, 253),
                        Color32::from_rgb(242, 245, 248),
                        Color32::from_rgb(230, 235, 240),
                        Color32::from_rgb(206, 211, 216),
                        Color32::from_rgb(166, 174, 182),
                    )
                };
                let (f, b) = if resp.is_pointer_button_down_on() {
                    (active, stroke_hover)
                } else if resp.hovered() {
                    (hover, stroke_hover)
                } else {
                    (idle, stroke_idle)
                };
                (
                    f,
                    b,
                    Color32::from_rgba_unmultiplied(255, 255, 255, if pal.dark { 18 } else { 180 }),
                    Color32::from_rgba_unmultiplied(0, 0, 0, if pal.dark { 40 } else { 26 }),
                )
            }
        }
    };

    let p = ui.painter();
    let rounding = CornerRadius::same(7);
    p.rect_filled(rect, rounding, fill);
    p.rect_stroke(rect, rounding, Stroke::new(1.0_f32, border), egui::StrokeKind::Inside);

    // Fluent Design üst parlama + alt gölge çizgisi
    let inset_x = 7.0;
    if rect.width() > inset_x * 2.0 {
        p.line_segment(
            [Pos2::new(rect.min.x + inset_x, rect.min.y + 1.0), Pos2::new(rect.max.x - inset_x, rect.min.y + 1.0)],
            Stroke::new(1.0_f32, top_hi),
        );
        p.line_segment(
            [Pos2::new(rect.min.x + inset_x, rect.max.y - 1.0), Pos2::new(rect.max.x - inset_x, rect.max.y - 1.0)],
            Stroke::new(1.0_f32, bot_sh),
        );
    }

    let text_pos = Pos2::new(
        (rect.center().x - galley.size().x * 0.5).round(),
        (rect.center().y - galley.size().y * 0.5).round(),
    );
    p.galley(text_pos, galley, text_color);

    // Hafif odak çerçevesi (klavye / hover derinliği)
    let _ = Rect::NOTHING;
    resp
}

/// Modern Windows 11 / Fluent Design birincil aksiyon düğmesi (Excel yeşili, yuvarlatılmış).
pub fn fluent_primary_btn(ui: &mut Ui, pal: &ExcelPalette, label: &str) -> Response {
    draw_fluent_button(ui, pal, label, FluentBtnKind::Primary)
}

/// Modern Windows 11 / Fluent Design uyarı / silme düğmesi (kırmızı, yuvarlatılmış).
pub fn fluent_danger_btn(ui: &mut Ui, pal: &ExcelPalette, label: &str) -> Response {
    draw_fluent_button(ui, pal, label, FluentBtnKind::Danger)
}

/// Modern Windows 11 / Fluent Design ikincil düğme (`İptal`, `Kapat`, vb.).
pub fn fluent_secondary_btn(ui: &mut Ui, pal: &ExcelPalette, label: &str) -> Response {
    draw_fluent_button(ui, pal, label, FluentBtnKind::Secondary)
}

/// Modal içi modern Fluent segmentli sekme düğmesi (yüksek kontrastlı aktif kapsül + zümrüt vurgu).
pub fn fluent_segmented_tab(ui: &mut Ui, pal: &ExcelPalette, label: &str, active: bool) -> Response {
    let font = if active { bold_font(12.0) } else { regular_font(12.0) };
    let text_color = if active {
        pal.text_primary
    } else {
        pal.text_muted
    };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, text_color);
    let size = Vec2::new((galley.size().x + 22.0).max(74.0), 28.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let p = ui.painter();
    let rnd = CornerRadius::same(6);
    if active {
        let bg = if pal.dark {
            pal.btn_hover_bg
        } else {
            Color32::WHITE
        };
        let border = if pal.dark {
            pal.input_border
        } else {
            Color32::from_rgb(206, 213, 221)
        };
        p.rect_filled(rect, rnd, bg);
        p.rect_stroke(rect, rnd, Stroke::new(1.0_f32, border), egui::StrokeKind::Inside);
        // Alt kısımda zarif zümrüt aktif sekme kapsülü
        let bar = Rect::from_min_max(
            Pos2::new(rect.min.x + 12.0, rect.max.y - 2.5),
            Pos2::new(rect.max.x - 12.0, rect.max.y - 0.5),
        );
        p.rect_filled(bar, CornerRadius::same(2), pal.excel_green_bright);
    } else if resp.hovered() {
        p.rect_filled(rect, rnd, pal.btn_hover_bg);
    }
    let text_pos = Pos2::new(
        (rect.center().x - galley.size().x * 0.5).round(),
        (rect.center().y - galley.size().y * 0.5).round(),
    );
    p.galley(text_pos, galley, text_color);
    resp
}
