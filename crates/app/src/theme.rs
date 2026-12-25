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
    #[serde(alias = "Colorful")]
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
            ThemeMode::Dark => "Koyu",
            ThemeMode::DarkGray => "Koyu Gri",
            ThemeMode::Light => "Açık",
            ThemeMode::White => "Beyaz",
            ThemeMode::Midnight => "Renkli",
        }
    }

    pub fn desc_tr(self) -> &'static str {
        match self {
            ThemeMode::Dark => "Obsidian Bento Studio — derin koyu çalışma alanı ve zümrüt vurgular",
            ThemeMode::DarkGray => "Koyu Gri — göz yormayan nötr grafit tonlar",
            ThemeMode::Light => "Alabaster Bento Studio — aydınlık yüzeyler ve zümrüt vurgular",
            ThemeMode::White => "Beyaz — ultra sade ve minimalist açık tema",
            ThemeMode::Midnight => "Derin lacivert-slate arka plan ve zümrüt yeşili vurgular",
        }
    }

    pub fn is_dark(self) -> bool {
        matches!(self, ThemeMode::Dark | ThemeMode::DarkGray | ThemeMode::Midnight)
    }

    /// Üst sekme çubuğu açık renkli mi? (`Light` ve `White` temalarda üst çubuk metin/simgeleri koyu çizilir.)
    pub fn has_light_title_bar(self) -> bool {
        matches!(self, ThemeMode::Light | ThemeMode::White)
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
    pub btn_active_border: Color32,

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
    /// Beyaz metin (`Color32::WHITE`) üzerinde WCAG-AA uyumlu (5.48:1) koyu zümrüt dolgu rengi (`#047857`).
    #[inline]
    pub fn solid_accent_bg(&self) -> Color32 {
        Color32::from_rgb(4, 120, 87)
    }

    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::DarkGray => Self::dark_gray(),
            ThemeMode::Light => Self::light(),
            ThemeMode::White => Self::white(),
            ThemeMode::Midnight => Self::midnight(),
        }
    }

    /// Obsidian Bento Studio (Koyu) teması.
    pub fn dark() -> Self {
        Self {
            dark: true,
            excel_green: Color32::from_rgb(16, 185, 129),
            excel_green_bright: Color32::from_rgb(16, 185, 129),
            danger_red: Color32::from_rgb(239, 68, 68),

            title_bg: Color32::from_rgb(18, 22, 32),
            ribbon_outer_bg: Color32::from_rgb(18, 22, 32),
            ribbon_card_bg: Color32::from_rgb(21, 26, 37),
            ribbon_border: Color32::from_rgb(38, 48, 68),
            ribbon_divider: Color32::from_rgb(38, 48, 68),
            ribbon_group_label: Color32::from_rgb(139, 149, 167),
            btn_hover_bg: Color32::from_rgb(34, 41, 58),
            btn_active_bg: Color32::from_rgba_unmultiplied(16, 185, 129, 38),
            btn_active_border: Color32::from_rgba_unmultiplied(16, 185, 129, 133),

            formula_bar_bg: Color32::from_rgb(21, 26, 37),
            input_bg: Color32::from_rgb(26, 32, 46),
            input_border: Color32::from_rgb(38, 48, 68),
            text_primary: Color32::from_rgb(241, 245, 249),
            text_muted: Color32::from_rgb(139, 149, 167),
            icon_stroke: Color32::from_rgb(154, 164, 184),

            grid_bg: Color32::from_rgb(14, 17, 23),
            grid_line: Color32::from_rgb(30, 37, 52),
            header_bg: Color32::from_rgb(26, 32, 46),
            header_active_bg: Color32::from_rgb(20, 44, 42),
            header_border: Color32::from_rgb(38, 48, 68),
            header_text: Color32::from_rgb(154, 164, 184),
            header_active_text: Color32::from_rgb(16, 185, 129),
            selection_fill: Color32::from_rgba_unmultiplied(16, 185, 129, 34),
            filter_row_blue: Color32::from_rgb(96, 165, 250),

            tab_bar_bg: Color32::from_rgb(18, 22, 32),
            tab_inactive_bg: Color32::from_rgb(26, 32, 46),
            tab_active_bg: Color32::from_rgb(21, 26, 37),
            status_bg: Color32::from_rgb(18, 22, 32),
            scrollbar_track: Color32::from_rgb(18, 22, 32),
            scrollbar_thumb: Color32::from_rgb(44, 54, 76),
            scrollbar_thumb_hover: Color32::from_rgb(64, 78, 108),
        }
    }

    /// Alabaster Bento Studio (Açık) teması (WCAG AA >= 4.5:1 tüm metin ve aktif vurgular).
    pub fn light() -> Self {
        Self {
            dark: false,
            excel_green: Color32::from_rgb(4, 120, 87),
            excel_green_bright: Color32::from_rgb(4, 120, 87),
            danger_red: Color32::from_rgb(220, 38, 38),

            title_bg: Color32::from_rgb(248, 250, 252),
            ribbon_outer_bg: Color32::from_rgb(241, 245, 249),
            ribbon_card_bg: Color32::from_rgb(255, 255, 255),
            ribbon_border: Color32::from_rgb(216, 224, 236),
            ribbon_divider: Color32::from_rgb(216, 224, 236),
            ribbon_group_label: Color32::from_rgb(71, 85, 105),
            btn_hover_bg: Color32::from_rgb(233, 239, 247),
            btn_active_bg: Color32::from_rgba_unmultiplied(4, 120, 87, 36),
            btn_active_border: Color32::from_rgba_unmultiplied(4, 120, 87, 133),

            formula_bar_bg: Color32::from_rgb(255, 255, 255),
            input_bg: Color32::from_rgb(244, 247, 251),
            input_border: Color32::from_rgb(216, 224, 236),
            text_primary: Color32::from_rgb(15, 23, 42),
            text_muted: Color32::from_rgb(71, 85, 105),
            icon_stroke: Color32::from_rgb(71, 85, 105),

            grid_bg: Color32::from_rgb(255, 255, 255),
            grid_line: Color32::from_rgb(226, 232, 240),
            header_bg: Color32::from_rgb(244, 247, 251),
            header_active_bg: Color32::from_rgb(223, 244, 236),
            header_border: Color32::from_rgb(216, 224, 236),
            header_text: Color32::from_rgb(71, 85, 105),
            header_active_text: Color32::from_rgb(6, 95, 70),
            selection_fill: Color32::from_rgba_unmultiplied(4, 120, 87, 26),
            filter_row_blue: Color32::from_rgb(2, 132, 199),

            tab_bar_bg: Color32::from_rgb(248, 250, 252),
            tab_inactive_bg: Color32::from_rgb(241, 245, 249),
            tab_active_bg: Color32::from_rgb(255, 255, 255),
            status_bg: Color32::from_rgb(248, 250, 252),
            scrollbar_track: Color32::from_rgb(241, 245, 249),
            scrollbar_thumb: Color32::from_rgb(203, 213, 225),
            scrollbar_thumb_hover: Color32::from_rgb(148, 163, 184),
        }
    }

    /// Koyu Gri (Graphite Bento) teması.
    pub fn dark_gray() -> Self {
        Self {
            dark: true,
            excel_green: Color32::from_rgb(16, 185, 129),
            excel_green_bright: Color32::from_rgb(52, 211, 153),
            danger_red: Color32::from_rgb(239, 68, 68),

            title_bg: Color32::from_rgb(40, 44, 52),
            ribbon_outer_bg: Color32::from_rgb(44, 49, 58),
            ribbon_card_bg: Color32::from_rgb(54, 60, 70),
            ribbon_border: Color32::from_rgb(74, 82, 96),
            ribbon_divider: Color32::from_rgb(74, 82, 96),
            ribbon_group_label: Color32::from_rgb(166, 175, 190),
            btn_hover_bg: Color32::from_rgb(66, 73, 86),
            btn_active_bg: Color32::from_rgba_unmultiplied(16, 185, 129, 42),
            btn_active_border: Color32::from_rgba_unmultiplied(52, 211, 153, 133),

            formula_bar_bg: Color32::from_rgb(54, 60, 70),
            input_bg: Color32::from_rgb(42, 47, 55),
            input_border: Color32::from_rgb(74, 82, 96),
            text_primary: Color32::from_rgb(241, 245, 249),
            text_muted: Color32::from_rgb(166, 175, 190),
            icon_stroke: Color32::from_rgb(186, 194, 208),

            grid_bg: Color32::from_rgb(36, 40, 48),
            grid_line: Color32::from_rgb(58, 64, 76),
            header_bg: Color32::from_rgb(46, 51, 60),
            header_active_bg: Color32::from_rgb(34, 74, 60),
            header_border: Color32::from_rgb(70, 78, 92),
            header_text: Color32::from_rgb(190, 198, 212),
            header_active_text: Color32::from_rgb(52, 211, 153),
            selection_fill: Color32::from_rgba_unmultiplied(52, 211, 153, 36),
            filter_row_blue: Color32::from_rgb(122, 194, 255),

            tab_bar_bg: Color32::from_rgb(40, 44, 52),
            tab_inactive_bg: Color32::from_rgb(52, 57, 67),
            tab_active_bg: Color32::from_rgb(54, 60, 70),
            status_bg: Color32::from_rgb(40, 44, 52),
            scrollbar_track: Color32::from_rgb(40, 44, 52),
            scrollbar_thumb: Color32::from_rgb(90, 98, 114),
            scrollbar_thumb_hover: Color32::from_rgb(124, 134, 152),
        }
    }

    /// Beyaz (Minimal White) teması (WCAG AA >= 4.5:1 tüm metin ve aktif vurgular).
    pub fn white() -> Self {
        Self {
            dark: false,
            excel_green: Color32::from_rgb(4, 120, 87),
            excel_green_bright: Color32::from_rgb(4, 120, 87),
            danger_red: Color32::from_rgb(220, 38, 38),

            title_bg: Color32::from_rgb(250, 251, 253),
            ribbon_outer_bg: Color32::from_rgb(248, 250, 252),
            ribbon_card_bg: Color32::WHITE,
            ribbon_border: Color32::from_rgb(224, 230, 239),
            ribbon_divider: Color32::from_rgb(224, 230, 239),
            ribbon_group_label: Color32::from_rgb(100, 116, 139),
            btn_hover_bg: Color32::from_rgb(238, 243, 249),
            btn_active_bg: Color32::from_rgba_unmultiplied(4, 120, 87, 34),
            btn_active_border: Color32::from_rgba_unmultiplied(4, 120, 87, 133),

            formula_bar_bg: Color32::WHITE,
            input_bg: Color32::from_rgb(248, 250, 252),
            input_border: Color32::from_rgb(220, 227, 236),
            text_primary: Color32::from_rgb(15, 23, 42),
            text_muted: Color32::from_rgb(71, 85, 105),
            icon_stroke: Color32::from_rgb(71, 85, 105),

            grid_bg: Color32::WHITE,
            grid_line: Color32::from_rgb(232, 237, 244),
            header_bg: Color32::from_rgb(248, 250, 252),
            header_active_bg: Color32::from_rgb(224, 245, 236),
            header_border: Color32::from_rgb(220, 227, 236),
            header_text: Color32::from_rgb(71, 85, 105),
            header_active_text: Color32::from_rgb(6, 95, 70),
            selection_fill: Color32::from_rgba_unmultiplied(4, 120, 87, 24),
            filter_row_blue: Color32::from_rgb(2, 132, 199),

            tab_bar_bg: Color32::from_rgb(250, 251, 253),
            tab_inactive_bg: Color32::from_rgb(241, 245, 249),
            tab_active_bg: Color32::WHITE,
            status_bg: Color32::from_rgb(250, 251, 253),
            scrollbar_track: Color32::from_rgb(248, 250, 252),
            scrollbar_thumb: Color32::from_rgb(203, 213, 225),
            scrollbar_thumb_hover: Color32::from_rgb(148, 163, 184),
        }
    }

    /// Modern Gece Mavisi (Midnight Slate) teması.
    pub fn midnight() -> Self {
        Self {
            dark: true,
            excel_green: Color32::from_rgb(16, 185, 129),
            excel_green_bright: Color32::from_rgb(52, 211, 153),
            danger_red: Color32::from_rgb(244, 63, 94),

            title_bg: Color32::from_rgb(15, 23, 42),
            ribbon_outer_bg: Color32::from_rgb(15, 23, 42),
            ribbon_card_bg: Color32::from_rgb(22, 33, 56),
            ribbon_border: Color32::from_rgb(42, 58, 88),
            ribbon_divider: Color32::from_rgb(42, 58, 88),
            ribbon_group_label: Color32::from_rgb(148, 163, 184),
            btn_hover_bg: Color32::from_rgb(34, 49, 78),
            btn_active_bg: Color32::from_rgba_unmultiplied(16, 185, 129, 38),
            btn_active_border: Color32::from_rgba_unmultiplied(52, 211, 153, 133),

            formula_bar_bg: Color32::from_rgb(22, 33, 56),
            input_bg: Color32::from_rgb(18, 27, 48),
            input_border: Color32::from_rgb(42, 58, 88),
            text_primary: Color32::from_rgb(241, 245, 249),
            text_muted: Color32::from_rgb(148, 163, 184),
            icon_stroke: Color32::from_rgb(160, 174, 196),

            grid_bg: Color32::from_rgb(12, 18, 34),
            grid_line: Color32::from_rgb(28, 41, 66),
            header_bg: Color32::from_rgb(20, 30, 52),
            header_active_bg: Color32::from_rgb(18, 60, 56),
            header_border: Color32::from_rgb(42, 58, 88),
            header_text: Color32::from_rgb(166, 182, 206),
            header_active_text: Color32::from_rgb(52, 211, 153),
            selection_fill: Color32::from_rgba_unmultiplied(52, 211, 153, 34),
            filter_row_blue: Color32::from_rgb(96, 165, 250),

            tab_bar_bg: Color32::from_rgb(15, 23, 42),
            tab_inactive_bg: Color32::from_rgb(24, 36, 62),
            tab_active_bg: Color32::from_rgb(22, 33, 56),
            status_bg: Color32::from_rgb(15, 23, 42),
            scrollbar_track: Color32::from_rgb(15, 23, 42),
            scrollbar_thumb: Color32::from_rgb(58, 76, 112),
            scrollbar_thumb_hover: Color32::from_rgb(88, 112, 154),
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
    // Seçili ComboBox/selectable_label öğelerinin `selection.stroke` (Color32::WHITE, 5.48:1) alması için override_text_color = None!
    visuals.override_text_color = None;
    visuals.selection.bg_fill = pal.solid_accent_bg();
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);

    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.menu_corner_radius = CornerRadius::same(8);

    visuals.widgets.noninteractive.bg_fill = pal.ribbon_card_bg;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, pal.ribbon_border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, pal.text_primary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(6);

    let (btn_idle, btn_border, btn_hover, btn_hover_border, btn_active) = if pal.dark {
        (
            pal.input_bg,
            pal.ribbon_border,
            pal.btn_hover_bg,
            pal.ribbon_border,
            pal.btn_active_bg,
        )
    } else {
        (
            pal.input_bg,
            pal.ribbon_border,
            pal.btn_hover_bg,
            pal.ribbon_border,
            pal.btn_active_bg,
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
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, pal.btn_active_border);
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
                let idle = pal.solid_accent_bg();
                // WCAG AA (>= 7.6:1 beyaz metinle) koyu zümrüt hover tonu
                let hover = Color32::from_rgb(6, 95, 70);
                let active = Color32::from_rgb(6, 78, 59);
                let f = if resp.is_pointer_button_down_on() {
                    active
                } else if resp.hovered() {
                    hover
                } else {
                    idle
                };
                (
                    f,
                    Color32::from_rgba_unmultiplied(255, 255, 255, if resp.hovered() { 48 } else { 24 }),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 36),
                    Color32::from_rgba_unmultiplied(0, 0, 0, 52),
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

/// Modal içi modern Bento segmentli sekme düğmesi (zümrüt aktif kapsül + hairline kenarlık).
pub fn fluent_segmented_tab(ui: &mut Ui, pal: &ExcelPalette, label: &str, active: bool) -> Response {
    let font = if active { bold_font(12.0) } else { regular_font(12.0) };
    let text_color = if active {
        pal.excel_green_bright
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
    let rnd = CornerRadius::same(7);
    if active {
        p.rect_filled(rect, rnd, pal.btn_active_bg);
        p.rect_stroke(
            rect,
            rnd,
            Stroke::new(1.0_f32, pal.btn_active_border),
            egui::StrokeKind::Inside,
        );
        // Alt kısımda zarif 2px zümrüt aktif sekme göstergesi
        let bar = Rect::from_min_max(
            Pos2::new(rect.min.x + 12.0, rect.max.y - 2.5),
            Pos2::new(rect.max.x - 12.0, rect.max.y - 0.5),
        );
        p.rect_filled(bar, CornerRadius::same(1), pal.excel_green_bright);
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
