//! MS Excel 365 Koyu/Açık tema renk paleti ve MS Office 40'lı renk kartelası.

use egui::{Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, Response, Sense, Stroke, Style, Ui, Vec2, Visuals};
use anvilgrid_core::ColorRgb;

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
            Color32::from_rgb(52, 52, 54),
            Color32::from_rgb(78, 78, 82),
            Color32::from_rgb(64, 64, 68),
            Color32::from_rgb(104, 104, 110),
            Color32::from_rgb(44, 44, 46),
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
    let font = match kind {
        FluentBtnKind::Secondary => regular_font(12.5),
        FluentBtnKind::Primary | FluentBtnKind::Danger => bold_font(12.5),
    };
    let text_color = match kind {
        FluentBtnKind::Primary | FluentBtnKind::Danger => Color32::WHITE,
        FluentBtnKind::Secondary => pal.text_primary,
    };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, text_color);
    let min_w = match kind {
        FluentBtnKind::Secondary => 82.0,
        FluentBtnKind::Primary | FluentBtnKind::Danger => 92.0,
    };
    let size = Vec2::new((galley.size().x + 30.0).max(min_w), 31.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let (fill, border, top_hi, bot_sh) = match kind {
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
                    Color32::from_rgb(54, 54, 58),
                    Color32::from_rgb(68, 68, 74),
                    Color32::from_rgb(44, 44, 48),
                    Color32::from_rgb(82, 82, 88),
                    Color32::from_rgb(112, 112, 120),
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
            Color32::from_rgb(52, 58, 66)
        } else {
            Color32::WHITE
        };
        let border = if pal.dark {
            Color32::from_rgb(76, 84, 96)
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
