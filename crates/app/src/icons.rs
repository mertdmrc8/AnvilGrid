//! MS Excel 365 (Fluent UI) tarzı benzersiz, yüksek kontrastlı vektörel çizgi simgeleri.
//! Her komutun kendi ayırt edilebilir silueti vardır; 20x20 normalize ızgarada piksel hizalı çizilir.

use egui::{Align2, Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2};

use crate::theme::bold_font;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    // Dosya & Hızlı Erişim
    NewFile,
    OpenFolder,
    Save,
    SaveAs,
    Export,
    Undo,
    Redo,
    UpdateSync,
    // Pano
    Paste,
    Cut,
    Copy,
    FormatPainter,
    ClearEraser,
    ClearStyle,
    // Yazı Tipi & Hizalama & Sayı
    FontSizeUp,
    FontSizeDown,
    Bold,
    Italic,
    Underline,
    BorderGrid,
    FillBucket(Color32),
    FontColor(Color32),
    AlignLeft,
    AlignCenter,
    AlignRight,
    AlignTop,
    AlignMiddle,
    AlignBottom,
    WrapText,
    Currency,
    Percent,
    Decimals,
    DateCal,
    // Hücreler & Düzenleme & Veri
    InsertRow,
    DeleteRow,
    InsertCol,
    DeleteCol,
    AutoFit,
    AutoSum,
    SortAsc,
    SortDesc,
    SortCustom,
    Filter,
    FilterClear,
    FilterDelete,
    FilterKeep,
    ReapplyFilter,
    Search,
    RemoveDuplicates,
    TextToColumns,
    TrimClean,
    DeleteEmptyRows,
    CsvImport,
    // Formüller & Görünüm
    FunctionFx,
    GlobeLang,
    ThemeMoon,
    ThemeSun,
    FreezePanes,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    TableSheet,
    InfoStats,
    // Formül Çubuğu
    CancelX,
    CheckOk,
    // v2.0 & v3.0 Analiz, Biçimlendirme & Görselleştirme
    MergeCells,
    CondFormat,
    DataValidation,
    CommentNote,
    PivotTable,
    ChartBar,
    ChartLine,
    ChartPie,
    PrintHtml,
    CommandPalette,
    SettingsGear,
}

fn fluent_glyph(icon: Icon) -> Option<&'static str> {
    match icon {
        Icon::OpenFolder => Some("\u{E8B7}"),
        Icon::Save => Some("\u{E74E}"),
        Icon::Undo => Some("\u{E7A7}"),
        Icon::Redo => Some("\u{E7A6}"),
        Icon::UpdateSync => Some("\u{E72C}"),
        Icon::Paste => Some("\u{E77F}"),
        Icon::Cut => Some("\u{E8C6}"),
        Icon::Copy => Some("\u{E8C8}"),
        Icon::Search => Some("\u{E721}"),
        Icon::Filter => Some("\u{E71C}"),
        Icon::ThemeSun => Some("\u{E706}"),
        Icon::ThemeMoon => Some("\u{E708}"),
        Icon::ZoomIn => Some("\u{E8A3}"),
        Icon::ZoomOut => Some("\u{E71F}"),
        Icon::PrintHtml => Some("\u{E749}"),
        Icon::SettingsGear => Some("\u{E713}"),
        Icon::CancelX => Some("\u{E711}"),
        Icon::CheckOk => Some("\u{E73E}"),
        _ => None,
    }
}

pub fn paint_icon(painter: &Painter, rect: Rect, icon: Icon, color: Color32, accent: Color32) {
    let c = Pos2::new(rect.center().x.round(), rect.center().y.round());
    let s = rect.width().min(rect.height());
    if crate::fonts::has_fluent_icons(painter.ctx()) {
        if let Some(glyph) = fluent_glyph(icon) {
            let glyph_px = (s * 0.84).round().clamp(11.0, 24.0);
            let tint = match icon {
                Icon::UpdateSync => accent,
                Icon::CancelX => Color32::from_rgb(232, 78, 82),
                Icon::CheckOk => accent,
                _ => color,
            };
            painter.text(
                c,
                Align2::CENTER_CENTER,
                glyph,
                egui::FontId::new(glyph_px, egui::FontFamily::Name("fluent_icons".into())),
                tint,
            );
            return;
        }
    }
    let u = (s / 20.0).max(0.6);
    let p = |dx: f32, dy: f32| -> Pos2 {
        Pos2::new((c.x + dx * u).round(), (c.y + dy * u).round())
    };
    let st = Stroke::new((1.35 * u).clamp(1.1, 1.8), color);
    let st_acc = Stroke::new((1.45 * u).clamp(1.2, 1.9), accent);
    let red = Stroke::new((1.5 * u).clamp(1.2, 1.9), Color32::from_rgb(232, 78, 82));

    match icon {
        Icon::NewFile => {
            let r = Rect::from_min_max(p(-6.0, -8.0), p(6.0, 8.0));
            painter.rect_stroke(r, 1.0, st, egui::StrokeKind::Inside);
            painter.line_segment([p(1.5, -8.0), p(1.5, -3.5)], st);
            painter.line_segment([p(1.5, -3.5), p(6.0, -3.5)], st);
            painter.line_segment([p(-3.0, 0.5), p(3.0, 0.5)], st_acc);
            painter.line_segment([p(0.0, -2.5), p(0.0, 3.5)], st_acc);
        }
        Icon::OpenFolder => {
            painter.line_segment([p(-8.0, -5.5), p(-2.0, -5.5)], st);
            painter.line_segment([p(-2.0, -5.5), p(0.0, -3.0)], st);
            painter.line_segment([p(0.0, -3.0), p(8.0, -3.0)], st);
            painter.line_segment([p(8.0, -3.0), p(8.0, 6.5)], st);
            painter.line_segment([p(8.0, 6.5), p(-8.0, 6.5)], st);
            painter.line_segment([p(-8.0, 6.5), p(-8.0, -5.5)], st);
            painter.line_segment([p(-8.0, -0.5), p(8.0, -0.5)], st_acc);
        }
        Icon::Save => {
            let r = Rect::from_min_max(p(-7.0, -7.0), p(7.0, 7.0));
            painter.rect_stroke(r, 1.0, st, egui::StrokeKind::Inside);
            let top = Rect::from_min_max(p(-4.0, -7.0), p(3.0, -2.0));
            painter.rect_stroke(top, 0.0, st, egui::StrokeKind::Inside);
            let bot = Rect::from_min_max(p(-4.0, 1.0), p(4.0, 7.0));
            painter.rect_stroke(bot, 0.0, st_acc, egui::StrokeKind::Inside);
        }
        Icon::SaveAs => {
            // Disket + sağ altta kalem rozeti (Kaydet'ten açıkça ayrılır!)
            let r = Rect::from_min_max(p(-7.5, -7.5), p(4.5, 5.5));
            painter.rect_stroke(r, 1.0, st, egui::StrokeKind::Inside);
            let top = Rect::from_min_max(p(-4.5, -7.5), p(1.5, -3.0));
            painter.rect_stroke(top, 0.0, st, egui::StrokeKind::Inside);
            painter.line_segment([p(1.0, 7.5), p(7.5, 1.0)], st_acc);
            painter.line_segment([p(5.0, -1.5), p(7.5, 1.0)], st_acc);
        }
        Icon::Export => {
            let r = Rect::from_min_max(p(-7.5, -7.0), p(2.5, 7.0));
            painter.rect_stroke(r, 1.0, st, egui::StrokeKind::Inside);
            painter.line_segment([p(0.0, 0.0), p(8.0, 0.0)], st_acc);
            painter.line_segment([p(4.5, -3.5), p(8.0, 0.0)], st_acc);
            painter.line_segment([p(4.5, 3.5), p(8.0, 0.0)], st_acc);
        }
        Icon::Undo => {
            painter.line_segment([p(-6.0, -2.0), p(3.0, -2.0)], st);
            painter.line_segment([p(3.0, -2.0), p(6.0, 1.0)], st);
            painter.line_segment([p(6.0, 1.0), p(6.0, 4.5)], st);
            painter.line_segment([p(6.0, 4.5), p(2.0, 6.5)], st);
            painter.line_segment([p(-6.0, -2.0), p(-2.0, -6.0)], st);
            painter.line_segment([p(-6.0, -2.0), p(-2.0, 2.0)], st);
        }
        Icon::Redo => {
            painter.line_segment([p(6.0, -2.0), p(-3.0, -2.0)], st);
            painter.line_segment([p(-3.0, -2.0), p(-6.0, 1.0)], st);
            painter.line_segment([p(-6.0, 1.0), p(-6.0, 4.5)], st);
            painter.line_segment([p(-6.0, 4.5), p(-2.0, 6.5)], st);
            painter.line_segment([p(6.0, -2.0), p(2.0, -6.0)], st);
            painter.line_segment([p(6.0, -2.0), p(2.0, 2.0)], st);
        }
        Icon::UpdateSync => {
            painter.circle_stroke(c, 6.0 * u, st_acc);
            painter.line_segment([p(3.0, -5.5), p(6.5, -5.5)], st_acc);
            painter.line_segment([p(6.5, -5.5), p(6.5, -2.0)], st_acc);
        }
        Icon::Paste => {
            let board = Rect::from_min_max(p(-7.0, -6.0), p(4.0, 7.0));
            painter.rect_stroke(board, 1.0, st, egui::StrokeKind::Inside);
            let clip = Rect::from_min_max(p(-4.0, -8.0), p(1.0, -4.5));
            painter.rect_filled(clip, 1.0, accent);
            let sheet = Rect::from_min_max(p(-1.0, -1.0), p(7.0, 8.0));
            painter.rect_filled(
                sheet,
                1.0,
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 40),
            );
            painter.rect_stroke(sheet, 1.0, st_acc, egui::StrokeKind::Inside);
        }
        Icon::Cut => {
            painter.circle_stroke(p(-4.5, 4.5), 2.5 * u, st);
            painter.circle_stroke(p(4.5, 4.5), 2.5 * u, st);
            painter.line_segment([p(-3.0, 2.5), p(5.0, -6.5)], st);
            painter.line_segment([p(3.0, 2.5), p(-5.0, -6.5)], st);
        }
        Icon::Copy => {
            let back = Rect::from_min_max(p(-6.5, -7.5), p(2.5, 3.5));
            painter.rect_stroke(back, 1.0, st, egui::StrokeKind::Inside);
            let front = Rect::from_min_max(p(-2.5, -3.5), p(6.5, 7.5));
            painter.rect_stroke(front, 1.0, st_acc, egui::StrokeKind::Inside);
        }
        Icon::FormatPainter => {
            // Boya fırçası: üst fırça başı + sap
            let head = Rect::from_min_max(p(-5.5, -7.5), p(5.5, -1.5));
            painter.rect_filled(
                head,
                1.0,
                Color32::from_rgba_unmultiplied(245, 195, 66, 160),
            );
            painter.rect_stroke(head, 1.0, st, egui::StrokeKind::Inside);
            painter.line_segment([p(-5.5, -1.5), p(5.5, -1.5)], st);
            let handle = Rect::from_min_max(p(-1.8, -1.5), p(1.8, 7.5));
            painter.rect_stroke(handle, 1.0, st_acc, egui::StrokeKind::Inside);
        }
        Icon::ClearEraser => {
            let poly = vec![p(-2.0, -6.0), p(7.0, -1.0), p(1.0, 6.5), p(-7.0, 2.0)];
            painter.add(Shape::closed_line(poly, st));
            painter.line_segment([p(-3.0, 6.5), p(7.0, 6.5)], red);
        }
        Icon::ClearStyle => {
            painter.text(p(-2.5, -1.5), Align2::CENTER_CENTER, "A", bold_font(s * 0.58), color);
            painter.line_segment([p(2.0, 1.5), p(7.5, 7.0)], red);
            painter.line_segment([p(7.5, 1.5), p(2.0, 7.0)], red);
        }
        Icon::FontSizeUp => {
            painter.text(p(-2.0, 1.0), Align2::CENTER_CENTER, "A", bold_font(s * 0.66), color);
            painter.line_segment([p(3.5, -2.5), p(6.0, -5.5)], st_acc);
            painter.line_segment([p(6.0, -5.5), p(8.5, -2.5)], st_acc);
        }
        Icon::FontSizeDown => {
            painter.text(p(-2.0, 1.5), Align2::CENTER_CENTER, "A", bold_font(s * 0.54), color);
            painter.line_segment([p(3.5, -5.0), p(6.0, -2.0)], st);
            painter.line_segment([p(6.0, -2.0), p(8.5, -5.0)], st);
        }
        Icon::Bold => {
            painter.text(c, Align2::CENTER_CENTER, "K", bold_font(s * 0.72), color);
        }
        Icon::Italic => {
            // Gerçek eğik İtalik çizimi (dik harfle karışmaz!)
            painter.line_segment([p(-1.5, -6.0), p(4.5, -6.0)], st);
            painter.line_segment([p(1.5, -6.0), p(-1.5, 6.0)], st);
            painter.line_segment([p(-4.5, 6.0), p(1.5, 6.0)], st);
        }
        Icon::Underline => {
            painter.text(
                Pos2::new(c.x, c.y - 2.0 * u),
                Align2::CENTER_CENTER,
                "A",
                bold_font(s * 0.60),
                color,
            );
            painter.line_segment([p(-5.5, 6.0), p(5.5, 6.0)], st);
        }
        Icon::BorderGrid => {
            let r = Rect::from_min_max(p(-6.5, -6.5), p(6.5, 6.5));
            painter.rect_stroke(r, 0.0, st, egui::StrokeKind::Inside);
            painter.line_segment([p(0.0, -6.5), p(0.0, 6.5)], st);
            painter.line_segment([p(-6.5, 0.0), p(6.5, 0.0)], st);
        }
        Icon::FillBucket(col) => {
            // Eğik boya kovası + damla + belirgin kalın alt renk şeridi
            let bucket = vec![p(-5.5, -1.5), p(-0.5, -6.5), p(4.5, -1.5), p(-0.5, 3.0)];
            painter.add(Shape::closed_line(bucket, st));
            painter.circle_filled(p(5.5, 1.5), 2.0 * u, col);
            let bar = Rect::from_min_max(p(-7.5, 5.0), p(7.5, 8.5));
            painter.rect_filled(bar, 1.0, col);
            painter.rect_stroke(bar, 1.0, Stroke::new(0.8_f32, Color32::from_gray(110)), egui::StrokeKind::Inside);
        }
        Icon::FontColor(fc) => {
            painter.text(
                Pos2::new(c.x, c.y - 2.5 * u),
                Align2::CENTER_CENTER,
                "A",
                bold_font(s * 0.64),
                color,
            );
            let bar = Rect::from_min_max(p(-7.5, 5.0), p(7.5, 8.5));
            painter.rect_filled(bar, 1.0, fc);
            painter.rect_stroke(bar, 1.0, Stroke::new(0.8_f32, Color32::from_gray(110)), egui::StrokeKind::Inside);
        }
        Icon::AlignLeft => {
            for (y, w) in [(-5.0, 6.5), (-1.5, 2.0), (2.0, 6.5), (5.5, 3.5)] {
                painter.line_segment([p(-6.5, y), p(w, y)], st);
            }
        }
        Icon::AlignCenter => {
            for (y, hw) in [(-5.0, 6.5), (-1.5, 3.5), (2.0, 6.5), (5.5, 3.5)] {
                painter.line_segment([p(-hw, y), p(hw, y)], st);
            }
        }
        Icon::AlignRight => {
            for (y, l) in [(-5.0, -6.5), (-1.5, -2.0), (2.0, -6.5), (5.5, -3.5)] {
                painter.line_segment([p(l, y), p(6.5, y)], st);
            }
        }
        Icon::AlignTop => {
            painter.line_segment([p(-6.5, -6.5), p(6.5, -6.5)], st_acc);
            painter.line_segment([p(-5.0, -3.0), p(5.0, -3.0)], st);
            painter.line_segment([p(-3.5, 0.5), p(3.5, 0.5)], st);
        }
        Icon::AlignMiddle => {
            painter.line_segment([p(-5.0, -3.5), p(5.0, -3.5)], st);
            painter.line_segment([p(-6.5, 0.0), p(6.5, 0.0)], st_acc);
            painter.line_segment([p(-5.0, 3.5), p(5.0, 3.5)], st);
        }
        Icon::AlignBottom => {
            painter.line_segment([p(-3.5, -0.5), p(3.5, -0.5)], st);
            painter.line_segment([p(-5.0, 3.0), p(5.0, 3.0)], st);
            painter.line_segment([p(-6.5, 6.5), p(6.5, 6.5)], st_acc);
        }
        Icon::WrapText => {
            painter.line_segment([p(-7.0, -5.0), p(7.0, -5.0)], st);
            painter.line_segment([p(-7.0, 0.0), p(5.0, 0.0)], st);
            painter.line_segment([p(5.0, 0.0), p(5.0, 4.5)], st_acc);
            painter.line_segment([p(5.0, 4.5), p(0.0, 4.5)], st_acc);
            painter.line_segment([p(2.0, 2.5), p(0.0, 4.5)], st_acc);
            painter.line_segment([p(2.0, 6.5), p(0.0, 4.5)], st_acc);
            painter.line_segment([p(-7.0, 5.0), p(-2.5, 5.0)], st);
        }
        Icon::Currency => {
            painter.text(c, Align2::CENTER_CENTER, "₺", bold_font(s * 0.72), accent);
        }
        Icon::Percent => {
            painter.text(c, Align2::CENTER_CENTER, "%", bold_font(s * 0.68), color);
        }
        Icon::Decimals => {
            painter.text(c, Align2::CENTER_CENTER, ",00", bold_font(s * 0.56), color);
        }
        Icon::DateCal => {
            let r = Rect::from_min_max(p(-6.5, -5.5), p(6.5, 6.5));
            painter.rect_stroke(r, 1.0, st, egui::StrokeKind::Inside);
            painter.line_segment([p(-6.5, -1.5), p(6.5, -1.5)], st);
            painter.line_segment([p(-3.5, -7.5), p(-3.5, -4.0)], st_acc);
            painter.line_segment([p(3.5, -7.5), p(3.5, -4.0)], st_acc);
        }
        Icon::InsertRow => {
            let r = Rect::from_min_max(p(-7.0, -6.5), p(7.0, 6.5));
            painter.rect_stroke(r, 1.0, st, egui::StrokeKind::Inside);
            let band = Rect::from_min_max(p(-6.5, -2.0), p(6.5, 2.0));
            painter.rect_filled(band, 0.0, Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 100));
            painter.line_segment([p(0.0, -4.0), p(0.0, 4.0)], st_acc);
            painter.line_segment([p(-4.0, 0.0), p(4.0, 0.0)], st_acc);
        }
        Icon::DeleteRow => {
            let r = Rect::from_min_max(p(-7.0, -6.5), p(7.0, 6.5));
            painter.rect_stroke(r, 1.0, st, egui::StrokeKind::Inside);
            let band = Rect::from_min_max(p(-6.5, -2.0), p(6.5, 2.0));
            painter.rect_filled(band, 0.0, Color32::from_rgba_unmultiplied(220, 60, 60, 90));
            painter.line_segment([p(-3.5, -3.5), p(3.5, 3.5)], red);
            painter.line_segment([p(3.5, -3.5), p(-3.5, 3.5)], red);
        }
        Icon::InsertCol => {
            let r = Rect::from_min_max(p(-7.0, -6.5), p(7.0, 6.5));
            painter.rect_stroke(r, 1.0, st, egui::StrokeKind::Inside);
            let band = Rect::from_min_max(p(-2.5, -6.0), p(2.5, 6.0));
            painter.rect_filled(band, 0.0, Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 100));
            painter.line_segment([p(0.0, -3.5), p(0.0, 3.5)], st_acc);
            painter.line_segment([p(-3.5, 0.0), p(3.5, 0.0)], st_acc);
        }
        Icon::DeleteCol => {
            let r = Rect::from_min_max(p(-7.0, -6.5), p(7.0, 6.5));
            painter.rect_stroke(r, 1.0, st, egui::StrokeKind::Inside);
            let band = Rect::from_min_max(p(-2.5, -6.0), p(2.5, 6.0));
            painter.rect_filled(band, 0.0, Color32::from_rgba_unmultiplied(220, 60, 60, 90));
            painter.line_segment([p(-3.0, -3.0), p(3.0, 3.0)], red);
            painter.line_segment([p(3.0, -3.0), p(-3.0, 3.0)], red);
        }
        Icon::AutoFit => {
            painter.line_segment([p(-7.5, -6.5), p(-7.5, 6.5)], st);
            painter.line_segment([p(7.5, -6.5), p(7.5, 6.5)], st);
            painter.line_segment([p(-5.0, 0.0), p(5.0, 0.0)], st_acc);
            painter.line_segment([p(-2.5, -3.0), p(-5.5, 0.0)], st_acc);
            painter.line_segment([p(-2.5, 3.0), p(-5.5, 0.0)], st_acc);
            painter.line_segment([p(2.5, -3.0), p(5.5, 0.0)], st_acc);
            painter.line_segment([p(2.5, 3.0), p(5.5, 0.0)], st_acc);
        }
        Icon::AutoSum => {
            painter.line_segment([p(6.0, -7.0), p(-6.0, -7.0)], st);
            painter.line_segment([p(-6.0, -7.0), p(1.0, 0.0)], st);
            painter.line_segment([p(1.0, 0.0), p(-6.0, 7.0)], st);
            painter.line_segment([p(-6.0, 7.0), p(6.0, 7.0)], st);
        }
        Icon::SortAsc => {
            painter.text(p(-3.5, -3.5), Align2::CENTER_CENTER, "A", bold_font(s * 0.44), accent);
            painter.text(p(-3.5, 4.0), Align2::CENTER_CENTER, "Z", bold_font(s * 0.44), color);
            painter.line_segment([p(4.5, -6.0), p(4.5, 6.0)], st);
            painter.line_segment([p(2.0, 3.0), p(4.5, 6.0)], st);
            painter.line_segment([p(7.0, 3.0), p(4.5, 6.0)], st);
        }
        Icon::SortDesc => {
            painter.text(p(-3.5, -3.5), Align2::CENTER_CENTER, "Z", bold_font(s * 0.44), accent);
            painter.text(p(-3.5, 4.0), Align2::CENTER_CENTER, "A", bold_font(s * 0.44), color);
            painter.line_segment([p(4.5, -6.0), p(4.5, 6.0)], st);
            painter.line_segment([p(2.0, -3.0), p(4.5, -6.0)], st);
            painter.line_segment([p(7.0, -3.0), p(4.5, -6.0)], st);
        }
        Icon::SortCustom => {
            let l = Rect::from_min_max(p(-7.5, -6.5), p(-0.5, 6.5));
            let r = Rect::from_min_max(p(0.5, -6.5), p(7.5, 6.5));
            painter.rect_stroke(l, 1.0, st, egui::StrokeKind::Inside);
            painter.rect_stroke(r, 1.0, st_acc, egui::StrokeKind::Inside);
            painter.text(p(-4.0, -2.5), Align2::CENTER_CENTER, "Z", bold_font(s * 0.36), color);
            painter.text(p(-4.0, 3.0), Align2::CENTER_CENTER, "A", bold_font(s * 0.36), color);
            painter.text(p(4.0, -2.5), Align2::CENTER_CENTER, "A", bold_font(s * 0.36), accent);
            painter.text(p(4.0, 3.0), Align2::CENTER_CENTER, "Z", bold_font(s * 0.36), accent);
        }
        Icon::Filter => {
            let funnel = vec![
                p(-7.5, -6.5),
                p(7.5, -6.5),
                p(2.0, 0.5),
                p(2.0, 7.0),
                p(-2.0, 5.0),
                p(-2.0, 0.5),
            ];
            painter.add(Shape::closed_line(funnel, st));
        }
        Icon::FilterClear => {
            let funnel = vec![
                p(-7.5, -6.5),
                p(4.5, -6.5),
                p(0.0, 0.0),
                p(0.0, 6.0),
                p(-3.0, 4.5),
                p(-3.0, 0.0),
            ];
            painter.add(Shape::closed_line(funnel, st));
            painter.line_segment([p(2.5, 1.5), p(7.5, 6.5)], red);
            painter.line_segment([p(7.5, 1.5), p(2.5, 6.5)], red);
        }
        Icon::FilterDelete => {
            let funnel = vec![
                p(-8.0, -6.5),
                p(4.0, -6.5),
                p(-0.5, 0.0),
                p(-0.5, 6.0),
                p(-3.5, 4.5),
                p(-3.5, 0.0),
            ];
            painter.add(Shape::closed_line(funnel, st));
            let badge = Rect::from_center_size(p(4.5, 4.0), Vec2::splat(7.5 * u));
            painter.rect_filled(badge, 2.0, Color32::from_rgb(209, 52, 56));
            let xst = Stroke::new((1.5 * u).clamp(1.2, 1.8), Color32::WHITE);
            painter.line_segment([p(2.5, 2.0), p(6.5, 6.0)], xst);
            painter.line_segment([p(6.5, 2.0), p(2.5, 6.0)], xst);
        }
        Icon::FilterKeep => {
            let funnel = vec![
                p(-8.0, -6.5),
                p(4.0, -6.5),
                p(-0.5, 0.0),
                p(-0.5, 6.0),
                p(-3.5, 4.5),
                p(-3.5, 0.0),
            ];
            painter.add(Shape::closed_line(funnel, st));
            painter.line_segment([p(1.5, 4.0), p(3.8, 6.5)], st_acc);
            painter.line_segment([p(3.8, 6.5), p(8.0, 1.0)], st_acc);
        }
        Icon::ReapplyFilter => {
            let funnel = vec![
                p(-7.5, -6.5),
                p(4.5, -6.5),
                p(0.0, 0.0),
                p(0.0, 6.0),
                p(-3.0, 4.5),
                p(-3.0, 0.0),
            ];
            painter.add(Shape::closed_line(funnel, st));
            painter.circle_stroke(p(4.5, 4.0), 3.0 * u, st_acc);
        }
        Icon::Search => {
            painter.circle_stroke(p(-1.5, -1.5), 5.0 * u, st);
            painter.line_segment([p(2.5, 2.5), p(7.0, 7.0)], st_acc);
        }
        Icon::RemoveDuplicates => {
            let r1 = Rect::from_min_max(p(-7.0, -6.5), p(3.0, -2.5));
            let r2 = Rect::from_min_max(p(-7.0, -1.0), p(3.0, 3.0));
            let r3 = Rect::from_min_max(p(-7.0, 4.0), p(3.0, 7.5));
            painter.rect_stroke(r1, 0.0, st, egui::StrokeKind::Inside);
            painter.rect_filled(r2, 0.0, Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 65));
            painter.rect_stroke(r2, 0.0, st_acc, egui::StrokeKind::Inside);
            painter.rect_stroke(r3, 0.0, st, egui::StrokeKind::Inside);
            painter.line_segment([p(4.5, -1.0), p(8.0, 3.0)], red);
            painter.line_segment([p(8.0, -1.0), p(4.5, 3.0)], red);
        }
        Icon::TextToColumns => {
            painter.line_segment([p(-7.5, -5.0), p(-1.5, -5.0)], st);
            painter.line_segment([p(-7.5, -1.5), p(-2.5, -1.5)], st);
            painter.line_segment([p(-7.5, 2.0), p(-1.5, 2.0)], st);
            painter.line_segment([p(-4.0, 5.5), p(0.5, 5.5)], st_acc);
            painter.line_segment([p(-1.5, 3.5), p(0.5, 5.5)], st_acc);
            painter.line_segment([p(-1.5, 7.5), p(0.5, 5.5)], st_acc);
            let col_r = Rect::from_min_max(p(2.0, -6.5), p(7.5, 6.5));
            painter.rect_stroke(col_r, 0.0, st_acc, egui::StrokeKind::Inside);
            painter.line_segment([p(2.0, -2.0), p(7.5, -2.0)], st);
            painter.line_segment([p(2.0, 2.5), p(7.5, 2.5)], st);
        }
        Icon::TrimClean => {
            painter.line_segment([p(-6.5, -5.0), p(6.5, -5.0)], st);
            painter.line_segment([p(-4.0, 0.0), p(4.0, 0.0)], st_acc);
            painter.line_segment([p(-6.5, 5.0), p(6.5, 5.0)], st);
            painter.line_segment([p(-7.5, 0.0), p(-5.0, 0.0)], st_acc);
            painter.line_segment([p(5.0, 0.0), p(7.5, 0.0)], st_acc);
        }
        Icon::DeleteEmptyRows => {
            let r1 = Rect::from_min_max(p(-7.0, -6.5), p(7.0, -2.5));
            let r2 = Rect::from_min_max(p(-7.0, -1.0), p(7.0, 3.0));
            let r3 = Rect::from_min_max(p(-7.0, 4.0), p(7.0, 7.5));
            painter.rect_stroke(r1, 0.0, st, egui::StrokeKind::Inside);
            painter.rect_stroke(r2, 0.0, red, egui::StrokeKind::Inside);
            painter.rect_stroke(r3, 0.0, st, egui::StrokeKind::Inside);
            painter.line_segment([p(-3.0, 1.0), p(3.0, 1.0)], red);
        }
        Icon::CsvImport => {
            let r = Rect::from_min_max(p(-6.5, -7.5), p(6.5, 7.5));
            painter.rect_stroke(r, 1.0, st, egui::StrokeKind::Inside);
            painter.text(p(0.0, 1.0), Align2::CENTER_CENTER, "CSV", bold_font(s * 0.36), accent);
        }
        Icon::FunctionFx => {
            painter.text(c, Align2::CENTER_CENTER, "fx", bold_font(s * 0.66), accent);
        }
        Icon::GlobeLang => {
            painter.circle_stroke(c, 6.5 * u, st);
            painter.line_segment([p(-6.5, 0.0), p(6.5, 0.0)], st);
            painter.line_segment([p(0.0, -6.5), p(0.0, 6.5)], st_acc);
        }
        Icon::ThemeMoon => {
            let arc = vec![
                p(2.0, -6.5),
                p(-3.5, -4.5),
                p(-6.0, 0.0),
                p(-3.5, 5.0),
                p(2.5, 6.5),
                p(6.0, 4.0),
                p(1.5, 3.5),
                p(-1.0, 0.0),
                p(1.0, -3.5),
            ];
            painter.add(Shape::closed_line(arc, st));
        }
        Icon::ThemeSun => {
            painter.circle_stroke(c, 3.5 * u, st_acc);
            for (dx, dy) in [
                (0.0, -7.0),
                (0.0, 7.0),
                (-7.0, 0.0),
                (7.0, 0.0),
                (-5.0, -5.0),
                (5.0, 5.0),
                (-5.0, 5.0),
                (5.0, -5.0),
            ] {
                painter.line_segment([p(dx * 0.65, dy * 0.65), p(dx, dy)], st);
            }
        }
        Icon::FreezePanes => {
            let r = Rect::from_min_max(p(-7.0, -6.5), p(7.0, 6.5));
            painter.rect_stroke(r, 1.0, st, egui::StrokeKind::Inside);
            let hdr = Rect::from_min_max(p(-6.5, -6.0), p(6.5, -1.5));
            painter.rect_filled(hdr, 0.0, Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 110));
            painter.line_segment([p(-7.0, -1.5), p(7.0, -1.5)], st_acc);
            painter.line_segment([p(0.0, -1.5), p(0.0, 6.5)], st);
        }
        Icon::ZoomIn => {
            painter.circle_stroke(p(-1.5, -1.5), 5.0 * u, st);
            painter.line_segment([p(-3.5, -1.5), p(0.5, -1.5)], st_acc);
            painter.line_segment([p(-1.5, -3.5), p(-1.5, 0.5)], st_acc);
            painter.line_segment([p(2.5, 2.5), p(7.0, 7.0)], st);
        }
        Icon::ZoomOut => {
            painter.circle_stroke(p(-1.5, -1.5), 5.0 * u, st);
            painter.line_segment([p(-3.5, -1.5), p(0.5, -1.5)], red);
            painter.line_segment([p(2.5, 2.5), p(7.0, 7.0)], st);
        }
        Icon::ZoomReset => {
            let r = Rect::from_min_max(p(-7.5, -6.0), p(7.5, 6.0));
            painter.rect_stroke(r, 1.0, st, egui::StrokeKind::Inside);
            painter.text(c, Align2::CENTER_CENTER, "100", bold_font(s * 0.42), accent);
        }
        Icon::TableSheet => {
            let r = Rect::from_min_max(p(-7.0, -6.0), p(7.0, 6.5));
            painter.rect_stroke(r, 1.0, st, egui::StrokeKind::Inside);
            painter.line_segment([p(-7.0, -2.0), p(7.0, -2.0)], st_acc);
            painter.line_segment([p(-2.0, -2.0), p(-2.0, 6.5)], st);
            painter.line_segment([p(3.0, -2.0), p(3.0, 6.5)], st);
        }
        Icon::InfoStats => {
            let r = Rect::from_min_max(p(-7.0, -6.5), p(7.0, 6.5));
            painter.rect_stroke(r, 1.0, st, egui::StrokeKind::Inside);
            painter.line_segment([p(-3.5, 4.0), p(-3.5, 0.0)], st_acc);
            painter.line_segment([p(0.0, 4.0), p(0.0, -3.5)], st_acc);
            painter.line_segment([p(3.5, 4.0), p(3.5, -1.5)], st_acc);
        }
        Icon::CancelX => {
            painter.line_segment([p(-4.5, -4.5), p(4.5, 4.5)], red);
            painter.line_segment([p(4.5, -4.5), p(-4.5, 4.5)], red);
        }
        Icon::CheckOk => {
            let grn = Stroke::new((1.7 * u).clamp(1.3, 2.0), accent);
            painter.line_segment([p(-5.5, 0.5), p(-1.5, 4.5)], grn);
            painter.line_segment([p(-1.5, 4.5), p(6.0, -4.5)], grn);
        }
        Icon::MergeCells => {
            let r = Rect::from_min_max(p(-7.5, -5.5), p(7.5, 5.5));
            painter.rect_stroke(r, 1.0, st, egui::StrokeKind::Inside);
            painter.line_segment([p(-5.5, 0.0), p(-1.5, 0.0)], st_acc);
            painter.line_segment([p(-3.2, -2.0), p(-1.5, 0.0)], st_acc);
            painter.line_segment([p(-3.2, 2.0), p(-1.5, 0.0)], st_acc);
            painter.line_segment([p(5.5, 0.0), p(1.5, 0.0)], st_acc);
            painter.line_segment([p(3.2, -2.0), p(1.5, 0.0)], st_acc);
            painter.line_segment([p(3.2, 2.0), p(1.5, 0.0)], st_acc);
        }
        Icon::CondFormat => {
            let r = Rect::from_min_max(p(-7.0, -7.0), p(7.0, 7.0));
            painter.rect_stroke(r, 1.0, st, egui::StrokeKind::Inside);
            painter.rect_filled(
                Rect::from_min_max(p(-5.5, -5.2), p(5.0, -2.2)),
                1.0,
                Color32::from_rgb(76, 175, 80),
            );
            painter.rect_filled(
                Rect::from_min_max(p(-5.5, -1.2), p(2.0, 1.8)),
                1.0,
                Color32::from_rgb(245, 194, 66),
            );
            painter.rect_filled(
                Rect::from_min_max(p(-5.5, 2.8), p(-0.5, 5.4)),
                1.0,
                Color32::from_rgb(232, 78, 82),
            );
        }
        Icon::DataValidation => {
            let r1 = Rect::from_min_max(p(-7.0, -6.5), p(1.5, -1.0));
            let r2 = Rect::from_min_max(p(-7.0, 1.0), p(1.5, 6.5));
            painter.rect_stroke(r1, 1.0, st, egui::StrokeKind::Inside);
            painter.rect_stroke(r2, 1.0, st, egui::StrokeKind::Inside);
            // Yeşil onay işareti üstte
            painter.line_segment([p(3.0, -3.5), p(4.8, -1.8)], st_acc);
            painter.line_segment([p(4.8, -1.8), p(7.5, -5.5)], st_acc);
            // Kırmızı yasak çemberi altta
            painter.circle_stroke(p(5.2, 3.8), 2.8 * u, red);
            painter.line_segment([p(3.5, 2.0), p(7.0, 5.5)], red);
        }
        Icon::CommentNote => {
            let r = Rect::from_min_max(p(-7.0, -6.5), p(7.0, 4.0));
            painter.rect_stroke(r, 1.5, st, egui::StrokeKind::Inside);
            painter.line_segment([p(-3.5, 4.0), p(-5.5, 7.5)], st);
            painter.line_segment([p(-5.5, 7.5), p(0.0, 4.0)], st);
            painter.line_segment([p(-4.0, -3.0), p(4.0, -3.0)], st_acc);
            painter.line_segment([p(-4.0, 0.5), p(2.0, 0.5)], st);
        }
        Icon::PivotTable => {
            let r = Rect::from_min_max(p(-7.0, -7.0), p(7.0, 7.0));
            painter.rect_stroke(r, 1.0, st, egui::StrokeKind::Inside);
            let hdr = Rect::from_min_max(p(-6.5, -6.5), p(6.5, -2.5));
            painter.rect_filled(
                hdr,
                0.0,
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 110),
            );
            painter.line_segment([p(-7.0, -2.5), p(7.0, -2.5)], st_acc);
            painter.line_segment([p(-2.5, -7.0), p(-2.5, 7.0)], st_acc);
            // Sağ altta özet oku
            painter.line_segment([p(0.5, 3.5), p(4.5, 3.5)], st_acc);
            painter.line_segment([p(4.5, 3.5), p(4.5, 0.0)], st_acc);
            painter.line_segment([p(2.8, 1.6), p(4.5, 0.0)], st_acc);
            painter.line_segment([p(6.2, 1.6), p(4.5, 0.0)], st_acc);
        }
        Icon::ChartBar => {
            painter.line_segment([p(-7.0, 6.5), p(7.5, 6.5)], st);
            painter.rect_filled(
                Rect::from_min_max(p(-5.8, 0.5), p(-2.6, 6.0)),
                1.0,
                Color32::from_rgb(68, 114, 196),
            );
            painter.rect_filled(
                Rect::from_min_max(p(-1.2, -5.0), p(2.0, 6.0)),
                1.0,
                accent,
            );
            painter.rect_filled(
                Rect::from_min_max(p(3.4, -2.0), p(6.6, 6.0)),
                1.0,
                Color32::from_rgb(237, 125, 49),
            );
        }
        Icon::ChartLine => {
            painter.line_segment([p(-7.0, -6.5), p(-7.0, 6.5)], st);
            painter.line_segment([p(-7.0, 6.5), p(7.0, 6.5)], st);
            let pts = [p(-5.0, 3.5), p(-1.5, -1.5), p(2.0, 1.0), p(6.0, -5.0)];
            for w in pts.windows(2) {
                painter.line_segment([w[0], w[1]], st_acc);
            }
            for pt in pts {
                painter.circle_filled(pt, 1.6 * u, accent);
            }
        }
        Icon::ChartPie => {
            painter.circle_stroke(p(0.0, 0.5), 6.2 * u, st);
            painter.line_segment([p(0.0, 0.5), p(0.0, -5.7)], st_acc);
            painter.line_segment([p(0.0, 0.5), p(5.6, 2.8)], st_acc);
            let tri = vec![p(0.5, 0.0), p(0.5, -5.0), p(5.0, 2.0)];
            painter.add(Shape::convex_polygon(
                tri,
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 140),
                Stroke::NONE,
            ));
        }
        Icon::PrintHtml => {
            let top = Rect::from_min_max(p(-4.5, -7.0), p(4.5, -2.5));
            let body = Rect::from_min_max(p(-7.0, -2.5), p(7.0, 3.0));
            let bot = Rect::from_min_max(p(-4.5, 1.0), p(4.5, 7.0));
            painter.rect_stroke(top, 1.0, st, egui::StrokeKind::Inside);
            painter.rect_stroke(body, 1.5, st, egui::StrokeKind::Inside);
            painter.rect_filled(bot, 1.0, Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 60));
            painter.rect_stroke(bot, 1.0, st_acc, egui::StrokeKind::Inside);
        }
        Icon::CommandPalette => {
            let r = Rect::from_min_max(p(-7.5, -6.0), p(7.5, 6.0));
            painter.rect_stroke(r, 2.0, st, egui::StrokeKind::Inside);
            painter.line_segment([p(-4.5, -2.5), p(-1.5, 0.0)], st_acc);
            painter.line_segment([p(-1.5, 0.0), p(-4.5, 2.5)], st_acc);
            painter.line_segment([p(0.5, 2.5), p(4.8, 2.5)], st);
        }
        Icon::SettingsGear => {
            // Keskin 8-dişli Fluent Ayarlar çarkı
            painter.circle_stroke(c, 4.4 * u, st);
            painter.circle_stroke(c, 1.8 * u, st_acc);
            for k in 0..8 {
                let ang = (k as f32) * std::f32::consts::FRAC_PI_4;
                let (sa, ca) = ang.sin_cos();
                painter.line_segment(
                    [p(ca * 4.5, sa * 4.5), p(ca * 6.8, sa * 6.8)],
                    Stroke::new(1.8 * u.max(0.8), color),
                );
            }
        }
    }
}
