//! AnvilGrid — Linear / SF Hairline Precision vektörel şerit ve araç çubuğu simge seti.
//! Tüm uygulama içi simgeler `egui::Painter` ile 20×20 optik ızgarada `1.35px–1.45px` ince çizgi
//! hassasiyetiyle, yumuşatılmış köşelerle ve sıfır emoji ile çizilir.

use egui::{Align2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, Vec2};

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
    // Analiz, Biçimlendirme & Görselleştirme
    MergeCells,
    CondFormat,
    DataValidation,
    CommentNote,
    PivotTable,
    ChartBar,
    ChartLine,
    ChartPie,
    InsertImage,
    PrintHtml,
    CommandPalette,
    SettingsGear,
}

fn arc_points(center: Pos2, radius: f32, start_rad: f32, end_rad: f32, steps: usize) -> Vec<Pos2> {
    let n = steps.max(4);
    let mut pts = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let a = start_rad + (end_rad - start_rad) * t;
        pts.push(Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin()));
    }
    pts
}

pub fn paint_icon(painter: &Painter, rect: Rect, icon: Icon, color: Color32, accent: Color32) {
    let c = Pos2::new(rect.center().x.round(), rect.center().y.round());
    let s = rect.width().min(rect.height());
    let u = (s / 20.0).max(0.6);

    // Piksel-keskin yarı-piksel destekli optik koordinat yardımcısı
    let p = |dx: f32, dy: f32| -> Pos2 { Pos2::new(c.x + dx * u, c.y + dy * u) };
    let px = |dx: f32, dy: f32| -> Pos2 {
        Pos2::new((c.x + dx * u).round(), (c.y + dy * u).round())
    };

    // Linear / SF Hairline Precision optik çizgi kalınlıkları (1.35px–1.45px)
    let w_hair = (1.38 * u).clamp(1.35, 1.42);
    let w_acc = (1.42 * u).clamp(1.38, 1.45);
    let st = Stroke::new(w_hair, color);
    let st_acc = Stroke::new(w_acc, accent);
    let danger_col = Color32::from_rgb(239, 68, 68);
    let st_red = Stroke::new(w_acc, danger_col);
    let r_sm = CornerRadius::same(2);
    let r_xs = CornerRadius::same(1);
    let acc_tint = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 44);
    let red_tint = Color32::from_rgba_unmultiplied(239, 68, 68, 44);

    match icon {
        Icon::NewFile => {
            let doc = Rect::from_min_max(px(-5.5, -7.5), px(5.5, 7.5));
            painter.rect_stroke(doc, r_sm, st, egui::StrokeKind::Inside);
            painter.line_segment([p(1.5, -7.2), p(1.5, -3.2)], st);
            painter.line_segment([p(1.5, -3.2), p(5.2, -3.2)], st);
            painter.line_segment([p(-2.8, 1.2), p(2.8, 1.2)], st_acc);
            painter.line_segment([p(0.0, -1.6), p(0.0, 4.0)], st_acc);
        }
        Icon::OpenFolder => {
            let pts = vec![
                p(-7.2, -5.2),
                p(-1.8, -5.2),
                p(0.0, -3.0),
                p(7.2, -3.0),
                p(7.2, 6.2),
                p(-7.2, 6.2),
            ];
            painter.add(Shape::closed_line(pts, st));
            painter.line_segment([p(-7.0, -0.4), p(7.0, -0.4)], st_acc);
        }
        Icon::Save => {
            let body = Rect::from_min_max(px(-6.8, -6.8), px(6.8, 6.8));
            painter.rect_stroke(body, r_sm, st, egui::StrokeKind::Inside);
            let slot = Rect::from_min_max(px(-3.6, -6.8), px(2.6, -2.2));
            painter.rect_stroke(slot, r_xs, st, egui::StrokeKind::Inside);
            let label = Rect::from_min_max(px(-3.8, 1.2), px(3.8, 6.8));
            painter.rect_filled(label, r_xs, acc_tint);
            painter.rect_stroke(label, r_xs, st_acc, egui::StrokeKind::Inside);
        }
        Icon::SaveAs => {
            let body = Rect::from_min_max(px(-7.0, -7.0), px(4.2, 5.2));
            painter.rect_stroke(body, r_sm, st, egui::StrokeKind::Inside);
            let slot = Rect::from_min_max(px(-4.0, -7.0), px(1.2, -3.0));
            painter.rect_stroke(slot, r_xs, st, egui::StrokeKind::Inside);
            // Sağ altta keskin kalem çizgisi
            painter.line_segment([p(1.2, 7.0), p(7.0, 1.2)], st_acc);
            painter.line_segment([p(4.8, -0.8), p(7.0, 1.2)], st_acc);
            painter.line_segment([p(1.2, 7.0), p(3.2, 6.6)], st_acc);
        }
        Icon::Export => {
            let doc = Rect::from_min_max(px(-7.0, -6.8), px(2.2, 6.8));
            painter.rect_stroke(doc, r_sm, st, egui::StrokeKind::Inside);
            painter.line_segment([p(-0.5, 0.0), p(7.4, 0.0)], st_acc);
            painter.line_segment([p(4.4, -3.0), p(7.4, 0.0)], st_acc);
            painter.line_segment([p(4.4, 3.0), p(7.4, 0.0)], st_acc);
        }
        Icon::Undo => {
            // Zarif kavisli geri al oku
            let mut pts = vec![p(-5.8, -2.0), p(1.4, -2.0)];
            pts.extend(arc_points(p(1.4, 2.0), 4.0 * u, -std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2, 8));
            pts.push(p(-1.2, 6.0));
            painter.add(Shape::line(pts, st));
            painter.line_segment([p(-5.8, -2.0), p(-2.6, -5.2)], st);
            painter.line_segment([p(-5.8, -2.0), p(-2.6, 1.2)], st);
        }
        Icon::Redo => {
            let mut pts = vec![p(5.8, -2.0), p(-1.4, -2.0)];
            pts.extend(arc_points(p(-1.4, 2.0), 4.0 * u, -std::f32::consts::FRAC_PI_2, -1.5 * std::f32::consts::PI, 8));
            pts.push(p(1.2, 6.0));
            painter.add(Shape::line(pts, st));
            painter.line_segment([p(5.8, -2.0), p(2.6, -5.2)], st);
            painter.line_segment([p(5.8, -2.0), p(2.6, 1.2)], st);
        }
        Icon::UpdateSync => {
            let a1_end: f32 = -0.35;
            let a2_end: f32 = a1_end + std::f32::consts::PI;
            let arc1 = arc_points(c, 5.8 * u, -2.6, a1_end, 12);
            let arc2 = arc_points(c, 5.8 * u, 0.54, a2_end, 12);
            let tip1 = *arc1.last().unwrap();
            let tip2 = *arc2.last().unwrap();
            painter.add(Shape::line(arc1, st_acc));
            painter.add(Shape::line(arc2, st));
            let draw_head = |tip: Pos2, end_rad: f32, stroke: Stroke| {
                let tx = -end_rad.sin();
                let ty = end_rad.cos();
                let bx = -tx;
                let by = -ty;
                let nx = -by;
                let ny = bx;
                let len = 3.0 * u;
                let w1 = Pos2::new(tip.x + (bx * 0.78 + nx * 0.62) * len, tip.y + (by * 0.78 + ny * 0.62) * len);
                let w2 = Pos2::new(tip.x + (bx * 0.78 - nx * 0.62) * len, tip.y + (by * 0.78 - ny * 0.62) * len);
                painter.line_segment([tip, w1], stroke);
                painter.line_segment([tip, w2], stroke);
            };
            draw_head(tip1, a1_end, st_acc);
            draw_head(tip2, a2_end, st);
        }
        Icon::Paste => {
            let board = Rect::from_min_max(px(-6.8, -5.6), px(3.6, 6.8));
            painter.rect_stroke(board, r_sm, st, egui::StrokeKind::Inside);
            let clip = Rect::from_min_max(px(-3.6, -7.6), px(0.6, -4.4));
            painter.rect_filled(clip, r_xs, accent);
            let sheet = Rect::from_min_max(px(-1.0, -0.8), px(6.8, 7.6));
            painter.rect_filled(sheet, r_xs, acc_tint);
            painter.rect_stroke(sheet, r_xs, st_acc, egui::StrokeKind::Inside);
            painter.line_segment([p(1.0, 2.2), p(4.8, 2.2)], st_acc);
            painter.line_segment([p(1.0, 4.8), p(4.0, 4.8)], st_acc);
        }
        Icon::Cut => {
            painter.circle_stroke(p(-4.2, 4.4), 2.4 * u, st);
            painter.circle_stroke(p(4.2, 4.4), 2.4 * u, st);
            painter.line_segment([p(-2.6, 2.4), p(4.6, -6.2)], st);
            painter.line_segment([p(2.6, 2.4), p(-4.6, -6.2)], st);
        }
        Icon::Copy => {
            let back = Rect::from_min_max(px(-6.4, -7.2), px(2.4, 3.4));
            painter.rect_stroke(back, r_sm, st, egui::StrokeKind::Inside);
            let front = Rect::from_min_max(px(-2.4, -3.2), px(6.4, 7.4));
            painter.rect_filled(front, r_sm, acc_tint);
            painter.rect_stroke(front, r_sm, st_acc, egui::StrokeKind::Inside);
        }
        Icon::FormatPainter => {
            let head = Rect::from_min_max(px(-5.2, -7.2), px(5.2, -1.6));
            painter.rect_filled(
                head,
                r_xs,
                Color32::from_rgba_unmultiplied(245, 185, 66, 130),
            );
            painter.rect_stroke(head, r_xs, st, egui::StrokeKind::Inside);
            let handle = Rect::from_min_max(px(-1.6, -1.6), px(1.6, 7.2));
            painter.rect_stroke(handle, r_xs, st_acc, egui::StrokeKind::Inside);
        }
        Icon::ClearEraser => {
            let poly = vec![p(-1.8, -5.8), p(6.6, -0.8), p(1.2, 6.2), p(-6.6, 1.8)];
            painter.add(Shape::closed_line(poly, st));
            painter.line_segment([p(-2.5, 6.2), p(6.8, 6.2)], st_red);
        }
        Icon::ClearStyle => {
            painter.text(p(-2.6, -1.2), Align2::CENTER_CENTER, "A", bold_font(s * 0.56), color);
            painter.line_segment([p(2.0, 1.8), p(7.0, 6.8)], st_red);
            painter.line_segment([p(7.0, 1.8), p(2.0, 6.8)], st_red);
        }
        Icon::FontSizeUp => {
            painter.text(p(-2.2, 1.0), Align2::CENTER_CENTER, "A", bold_font(s * 0.64), color);
            painter.line_segment([p(3.4, -2.4), p(5.8, -5.2)], st_acc);
            painter.line_segment([p(5.8, -5.2), p(8.2, -2.4)], st_acc);
        }
        Icon::FontSizeDown => {
            painter.text(p(-2.2, 1.4), Align2::CENTER_CENTER, "A", bold_font(s * 0.52), color);
            painter.line_segment([p(3.4, -4.8), p(5.8, -2.0)], st);
            painter.line_segment([p(5.8, -2.0), p(8.2, -4.8)], st);
        }
        Icon::Bold => {
            painter.text(c, Align2::CENTER_CENTER, "K", bold_font(s * 0.68), color);
        }
        Icon::Italic => {
            painter.line_segment([p(-1.2, -5.8), p(4.2, -5.8)], st);
            painter.line_segment([p(1.5, -5.8), p(-1.5, 5.8)], st);
            painter.line_segment([p(-4.2, 5.8), p(1.2, 5.8)], st);
        }
        Icon::Underline => {
            painter.text(
                Pos2::new(c.x, c.y - 1.8 * u),
                Align2::CENTER_CENTER,
                "A",
                bold_font(s * 0.58),
                color,
            );
            painter.line_segment([p(-5.2, 5.8), p(5.2, 5.8)], st);
        }
        Icon::BorderGrid => {
            let r = Rect::from_min_max(px(-6.2, -6.2), px(6.2, 6.2));
            painter.rect_stroke(r, r_xs, st, egui::StrokeKind::Inside);
            painter.line_segment([px(0.0, -6.0), px(0.0, 6.0)], st);
            painter.line_segment([px(-6.0, 0.0), px(6.0, 0.0)], st);
        }
        Icon::FillBucket(col) => {
            let bucket = vec![p(-5.4, -1.6), p(-0.6, -6.4), p(4.2, -1.6), p(-0.6, 2.8)];
            painter.add(Shape::closed_line(bucket, st));
            painter.circle_filled(p(5.4, 1.4), 1.9 * u, col);
            let bar = Rect::from_min_max(px(-7.2, 5.0), px(7.2, 8.2));
            painter.rect_filled(bar, r_xs, col);
            painter.rect_stroke(
                bar,
                r_xs,
                Stroke::new(0.8_f32, Color32::from_gray(115)),
                egui::StrokeKind::Inside,
            );
        }
        Icon::FontColor(fc) => {
            painter.text(
                Pos2::new(c.x, c.y - 2.4 * u),
                Align2::CENTER_CENTER,
                "A",
                bold_font(s * 0.62),
                color,
            );
            let bar = Rect::from_min_max(px(-7.2, 5.0), px(7.2, 8.2));
            painter.rect_filled(bar, r_xs, fc);
            painter.rect_stroke(
                bar,
                r_xs,
                Stroke::new(0.8_f32, Color32::from_gray(115)),
                egui::StrokeKind::Inside,
            );
        }
        Icon::AlignLeft => {
            for (y, w) in [(-5.0, 6.4), (-1.6, 2.2), (1.8, 6.4), (5.2, 3.6)] {
                painter.line_segment([px(-6.4, y), px(w, y)], st);
            }
        }
        Icon::AlignCenter => {
            for (y, hw) in [(-5.0, 6.4), (-1.6, 3.6), (1.8, 6.4), (5.2, 3.6)] {
                painter.line_segment([px(-hw, y), px(hw, y)], st);
            }
        }
        Icon::AlignRight => {
            for (y, l) in [(-5.0, -6.4), (-1.6, -2.2), (1.8, -6.4), (5.2, -3.6)] {
                painter.line_segment([px(l, y), px(6.4, y)], st);
            }
        }
        Icon::AlignTop => {
            painter.line_segment([px(-6.4, -6.0), px(6.4, -6.0)], st_acc);
            painter.line_segment([px(-4.8, -2.6), px(4.8, -2.6)], st);
            painter.line_segment([px(-3.2, 0.8), px(3.2, 0.8)], st);
        }
        Icon::AlignMiddle => {
            painter.line_segment([px(-4.8, -3.4), px(4.8, -3.4)], st);
            painter.line_segment([px(-6.4, 0.0), px(6.4, 0.0)], st_acc);
            painter.line_segment([px(-4.8, 3.4), px(4.8, 3.4)], st);
        }
        Icon::AlignBottom => {
            painter.line_segment([px(-3.2, -0.8), px(3.2, -0.8)], st);
            painter.line_segment([px(-4.8, 2.6), px(4.8, 2.6)], st);
            painter.line_segment([px(-6.4, 6.0), px(6.4, 6.0)], st_acc);
        }
        Icon::WrapText => {
            painter.line_segment([px(-6.8, -5.0), px(6.8, -5.0)], st);
            painter.line_segment([px(-6.8, 0.0), px(4.8, 0.0)], st);
            painter.line_segment([p(4.8, 0.0), p(4.8, 4.4)], st_acc);
            painter.line_segment([p(4.8, 4.4), p(0.2, 4.4)], st_acc);
            painter.line_segment([p(2.2, 2.4), p(0.2, 4.4)], st_acc);
            painter.line_segment([p(2.2, 6.4), p(0.2, 4.4)], st_acc);
            painter.line_segment([px(-6.8, 4.8), px(-2.6, 4.8)], st);
        }
        Icon::Currency => {
            painter.text(c, Align2::CENTER_CENTER, "₺", bold_font(s * 0.68), accent);
        }
        Icon::Percent => {
            painter.text(c, Align2::CENTER_CENTER, "%", bold_font(s * 0.64), color);
        }
        Icon::Decimals => {
            painter.text(c, Align2::CENTER_CENTER, ",00", bold_font(s * 0.54), color);
        }
        Icon::DateCal => {
            let r = Rect::from_min_max(px(-6.2, -5.2), px(6.2, 6.4));
            painter.rect_stroke(r, r_sm, st, egui::StrokeKind::Inside);
            painter.line_segment([px(-6.0, -1.4), px(6.0, -1.4)], st);
            painter.line_segment([px(-3.2, -7.2), px(-3.2, -3.8)], st_acc);
            painter.line_segment([px(3.2, -7.2), px(3.2, -3.8)], st_acc);
        }
        Icon::InsertRow => {
            let r = Rect::from_min_max(px(-6.8, -6.2), px(6.8, 6.2));
            painter.rect_stroke(r, r_sm, st, egui::StrokeKind::Inside);
            let band = Rect::from_min_max(px(-6.0, -2.0), px(6.0, 2.0));
            painter.rect_filled(band, CornerRadius::ZERO, acc_tint);
            painter.line_segment([p(0.0, -3.6), p(0.0, 3.6)], st_acc);
            painter.line_segment([p(-3.6, 0.0), p(3.6, 0.0)], st_acc);
        }
        Icon::DeleteRow => {
            let r = Rect::from_min_max(px(-6.8, -6.2), px(6.8, 6.2));
            painter.rect_stroke(r, r_sm, st, egui::StrokeKind::Inside);
            let band = Rect::from_min_max(px(-6.0, -2.0), px(6.0, 2.0));
            painter.rect_filled(band, CornerRadius::ZERO, red_tint);
            painter.line_segment([p(-3.0, -3.0), p(3.0, 3.0)], st_red);
            painter.line_segment([p(3.0, -3.0), p(-3.0, 3.0)], st_red);
        }
        Icon::InsertCol => {
            let r = Rect::from_min_max(px(-6.8, -6.2), px(6.8, 6.2));
            painter.rect_stroke(r, r_sm, st, egui::StrokeKind::Inside);
            let band = Rect::from_min_max(px(-2.2, -5.6), px(2.2, 5.6));
            painter.rect_filled(band, CornerRadius::ZERO, acc_tint);
            painter.line_segment([p(0.0, -3.2), p(0.0, 3.2)], st_acc);
            painter.line_segment([p(-3.2, 0.0), p(3.2, 0.0)], st_acc);
        }
        Icon::DeleteCol => {
            let r = Rect::from_min_max(px(-6.8, -6.2), px(6.8, 6.2));
            painter.rect_stroke(r, r_sm, st, egui::StrokeKind::Inside);
            let band = Rect::from_min_max(px(-2.2, -5.6), px(2.2, 5.6));
            painter.rect_filled(band, CornerRadius::ZERO, red_tint);
            painter.line_segment([p(-2.8, -2.8), p(2.8, 2.8)], st_red);
            painter.line_segment([p(2.8, -2.8), p(-2.8, 2.8)], st_red);
        }
        Icon::AutoFit => {
            painter.line_segment([px(-7.2, -6.0), px(-7.2, 6.0)], st);
            painter.line_segment([px(7.2, -6.0), px(7.2, 6.0)], st);
            painter.line_segment([p(-4.8, 0.0), p(4.8, 0.0)], st_acc);
            painter.line_segment([p(-2.4, -2.8), p(-5.0, 0.0)], st_acc);
            painter.line_segment([p(-2.4, 2.8), p(-5.0, 0.0)], st_acc);
            painter.line_segment([p(2.4, -2.8), p(5.0, 0.0)], st_acc);
            painter.line_segment([p(2.4, 2.8), p(5.0, 0.0)], st_acc);
        }
        Icon::AutoSum => {
            painter.line_segment([p(5.8, -6.6), p(-5.8, -6.6)], st);
            painter.line_segment([p(-5.8, -6.6), p(1.0, 0.0)], st);
            painter.line_segment([p(1.0, 0.0), p(-5.8, 6.6)], st);
            painter.line_segment([p(-5.8, 6.6), p(5.8, 6.6)], st);
        }
        Icon::SortAsc => {
            painter.text(p(-3.6, -3.4), Align2::CENTER_CENTER, "A", bold_font(s * 0.42), accent);
            painter.text(p(-3.6, 3.8), Align2::CENTER_CENTER, "Z", bold_font(s * 0.42), color);
            painter.line_segment([p(4.4, -5.8), p(4.4, 5.8)], st);
            painter.line_segment([p(2.0, 3.0), p(4.4, 5.8)], st);
            painter.line_segment([p(6.8, 3.0), p(4.4, 5.8)], st);
        }
        Icon::SortDesc => {
            painter.text(p(-3.6, -3.4), Align2::CENTER_CENTER, "Z", bold_font(s * 0.42), accent);
            painter.text(p(-3.6, 3.8), Align2::CENTER_CENTER, "A", bold_font(s * 0.42), color);
            painter.line_segment([p(4.4, -5.8), p(4.4, 5.8)], st);
            painter.line_segment([p(2.0, -3.0), p(4.4, -5.8)], st);
            painter.line_segment([p(6.8, -3.0), p(4.4, -5.8)], st);
        }
        Icon::SortCustom => {
            let l = Rect::from_min_max(px(-7.2, -6.2), px(-0.6, 6.2));
            let r = Rect::from_min_max(px(0.6, -6.2), px(7.2, 6.2));
            painter.rect_stroke(l, r_xs, st, egui::StrokeKind::Inside);
            painter.rect_stroke(r, r_xs, st_acc, egui::StrokeKind::Inside);
            painter.text(p(-3.9, -2.4), Align2::CENTER_CENTER, "Z", bold_font(s * 0.34), color);
            painter.text(p(-3.9, 2.8), Align2::CENTER_CENTER, "A", bold_font(s * 0.34), color);
            painter.text(p(3.9, -2.4), Align2::CENTER_CENTER, "A", bold_font(s * 0.34), accent);
            painter.text(p(3.9, 2.8), Align2::CENTER_CENTER, "Z", bold_font(s * 0.34), accent);
        }
        Icon::Filter => {
            let funnel = vec![
                p(-7.0, -6.2),
                p(7.0, -6.2),
                p(1.8, 0.4),
                p(1.8, 6.6),
                p(-1.8, 4.8),
                p(-1.8, 0.4),
            ];
            painter.add(Shape::closed_line(funnel, st));
        }
        Icon::FilterClear => {
            let funnel = vec![
                p(-7.2, -6.2),
                p(4.4, -6.2),
                p(-0.2, 0.0),
                p(-0.2, 5.8),
                p(-3.0, 4.4),
                p(-3.0, 0.0),
            ];
            painter.add(Shape::closed_line(funnel, st));
            painter.line_segment([p(2.4, 1.6), p(7.2, 6.4)], st_red);
            painter.line_segment([p(7.2, 1.6), p(2.4, 6.4)], st_red);
        }
        Icon::FilterDelete => {
            let funnel = vec![
                p(-7.6, -6.2),
                p(3.8, -6.2),
                p(-0.6, 0.0),
                p(-0.6, 5.8),
                p(-3.4, 4.4),
                p(-3.4, 0.0),
            ];
            painter.add(Shape::closed_line(funnel, st));
            let badge = Rect::from_center_size(p(4.4, 3.8), Vec2::splat(7.2 * u));
            painter.rect_filled(badge, r_sm, danger_col);
            let xst = Stroke::new(w_hair, Color32::WHITE);
            painter.line_segment([p(2.5, 1.9), p(6.3, 5.7)], xst);
            painter.line_segment([p(6.3, 1.9), p(2.5, 5.7)], xst);
        }
        Icon::FilterKeep => {
            let funnel = vec![
                p(-7.6, -6.2),
                p(3.8, -6.2),
                p(-0.6, 0.0),
                p(-0.6, 5.8),
                p(-3.4, 4.4),
                p(-3.4, 0.0),
            ];
            painter.add(Shape::closed_line(funnel, st));
            painter.line_segment([p(1.4, 3.8), p(3.6, 6.2)], st_acc);
            painter.line_segment([p(3.6, 6.2), p(7.6, 1.0)], st_acc);
        }
        Icon::ReapplyFilter => {
            let funnel = vec![
                p(-7.2, -6.2),
                p(4.4, -6.2),
                p(-0.2, 0.0),
                p(-0.2, 5.8),
                p(-3.0, 4.4),
                p(-3.0, 0.0),
            ];
            painter.add(Shape::closed_line(funnel, st));
            painter.circle_stroke(p(4.4, 3.8), 2.8 * u, st_acc);
        }
        Icon::Search => {
            painter.circle_stroke(p(-1.4, -1.4), 4.8 * u, st);
            painter.line_segment([p(2.2, 2.2), p(6.8, 6.8)], st_acc);
        }
        Icon::RemoveDuplicates => {
            let r1 = Rect::from_min_max(px(-6.8, -6.4), px(2.8, -2.4));
            let r2 = Rect::from_min_max(px(-6.8, -1.0), px(2.8, 2.8));
            let r3 = Rect::from_min_max(px(-6.8, 3.8), px(2.8, 7.2));
            painter.rect_stroke(r1, r_xs, st, egui::StrokeKind::Inside);
            painter.rect_filled(r2, r_xs, acc_tint);
            painter.rect_stroke(r2, r_xs, st_acc, egui::StrokeKind::Inside);
            painter.rect_stroke(r3, r_xs, st, egui::StrokeKind::Inside);
            painter.line_segment([p(4.4, -0.8), p(7.8, 2.8)], st_red);
            painter.line_segment([p(7.8, -0.8), p(4.4, 2.8)], st_red);
        }
        Icon::TextToColumns => {
            painter.line_segment([px(-7.2, -4.8), px(-1.6, -4.8)], st);
            painter.line_segment([px(-7.2, -1.4), px(-2.6, -1.4)], st);
            painter.line_segment([px(-7.2, 2.0), px(-1.6, 2.0)], st);
            painter.line_segment([p(-3.8, 5.4), p(0.4, 5.4)], st_acc);
            painter.line_segment([p(-1.4, 3.6), p(0.4, 5.4)], st_acc);
            painter.line_segment([p(-1.4, 7.2), p(0.4, 5.4)], st_acc);
            let col_r = Rect::from_min_max(px(2.0, -6.2), px(7.2, 6.2));
            painter.rect_stroke(col_r, r_xs, st_acc, egui::StrokeKind::Inside);
            painter.line_segment([px(2.2, -1.8), px(7.0, -1.8)], st);
            painter.line_segment([px(2.2, 2.4), px(7.0, 2.4)], st);
        }
        Icon::TrimClean => {
            painter.line_segment([px(-6.4, -4.8), px(6.4, -4.8)], st);
            painter.line_segment([px(-3.6, 0.0), px(3.6, 0.0)], st_acc);
            painter.line_segment([px(-6.4, 4.8), px(6.4, 4.8)], st);
            painter.line_segment([px(-7.2, 0.0), px(-5.0, 0.0)], st_acc);
            painter.line_segment([px(5.0, 0.0), px(7.2, 0.0)], st_acc);
        }
        Icon::DeleteEmptyRows => {
            let r1 = Rect::from_min_max(px(-6.8, -6.4), px(6.8, -2.4));
            let r2 = Rect::from_min_max(px(-6.8, -1.0), px(6.8, 2.8));
            let r3 = Rect::from_min_max(px(-6.8, 3.8), px(6.8, 7.2));
            painter.rect_stroke(r1, r_xs, st, egui::StrokeKind::Inside);
            painter.rect_filled(r2, r_xs, red_tint);
            painter.rect_stroke(r2, r_xs, st_red, egui::StrokeKind::Inside);
            painter.rect_stroke(r3, r_xs, st, egui::StrokeKind::Inside);
            painter.line_segment([p(-2.8, 0.9), p(2.8, 0.9)], st_red);
        }
        Icon::CsvImport => {
            let r = Rect::from_min_max(px(-6.4, -7.2), px(6.4, 7.2));
            painter.rect_stroke(r, r_sm, st, egui::StrokeKind::Inside);
            painter.text(p(0.0, 0.8), Align2::CENTER_CENTER, "CSV", bold_font(s * 0.35), accent);
        }
        Icon::FunctionFx => {
            painter.text(c, Align2::CENTER_CENTER, "fx", bold_font(s * 0.64), accent);
        }
        Icon::GlobeLang => {
            painter.circle_stroke(c, 6.2 * u, st);
            painter.line_segment([p(-6.2, 0.0), p(6.2, 0.0)], st);
            painter.line_segment([p(0.0, -6.2), p(0.0, 6.2)], st_acc);
        }
        Icon::ThemeMoon => {
            // Pürüzsüz SF / Linear hilal ayı
            let outer = arc_points(c, 5.8 * u, 0.55, 4.95, 14);
            let mut crescent = outer;
            let inner = arc_points(p(2.4, -1.6), 4.6 * u, 4.4, 1.3, 10);
            crescent.extend(inner);
            painter.add(Shape::closed_line(crescent, st));
        }
        Icon::ThemeSun => {
            painter.circle_stroke(c, 3.2 * u, st_acc);
            for k in 0..8 {
                let ang = (k as f32) * std::f32::consts::FRAC_PI_4;
                let (sa, ca) = ang.sin_cos();
                painter.line_segment([p(ca * 4.8, sa * 4.8), p(ca * 7.0, sa * 7.0)], st);
            }
        }
        Icon::FreezePanes => {
            let r = Rect::from_min_max(px(-6.8, -6.2), px(6.8, 6.2));
            painter.rect_stroke(r, r_sm, st, egui::StrokeKind::Inside);
            let hdr = Rect::from_min_max(px(-6.0, -5.6), px(6.0, -1.6));
            painter.rect_filled(hdr, CornerRadius::ZERO, acc_tint);
            painter.line_segment([px(-6.6, -1.4), px(6.6, -1.4)], st_acc);
            painter.line_segment([px(0.0, -1.4), px(0.0, 6.0)], st);
        }
        Icon::ZoomIn => {
            painter.circle_stroke(p(-1.4, -1.4), 4.8 * u, st);
            painter.line_segment([p(-3.4, -1.4), p(0.6, -1.4)], st_acc);
            painter.line_segment([p(-1.4, -3.4), p(-1.4, 0.6)], st_acc);
            painter.line_segment([p(2.2, 2.2), p(6.8, 6.8)], st);
        }
        Icon::ZoomOut => {
            painter.circle_stroke(p(-1.4, -1.4), 4.8 * u, st);
            painter.line_segment([p(-3.4, -1.4), p(0.6, -1.4)], st_red);
            painter.line_segment([p(2.2, 2.2), p(6.8, 6.8)], st);
        }
        Icon::ZoomReset => {
            let r = Rect::from_min_max(px(-7.2, -5.8), px(7.2, 5.8));
            painter.rect_stroke(r, r_sm, st, egui::StrokeKind::Inside);
            painter.text(c, Align2::CENTER_CENTER, "100", bold_font(s * 0.40), accent);
        }
        Icon::TableSheet => {
            let r = Rect::from_min_max(px(-6.8, -5.8), px(6.8, 6.2));
            painter.rect_stroke(r, r_sm, st, egui::StrokeKind::Inside);
            painter.line_segment([px(-6.6, -1.8), px(6.6, -1.8)], st_acc);
            painter.line_segment([px(-2.0, -1.8), px(-2.0, 6.0)], st);
            painter.line_segment([px(2.6, -1.8), px(2.6, 6.0)], st);
        }
        Icon::InfoStats => {
            let r = Rect::from_min_max(px(-6.8, -6.2), px(6.8, 6.2));
            painter.rect_stroke(r, r_sm, st, egui::StrokeKind::Inside);
            painter.line_segment([px(-3.4, 3.8), px(-3.4, 0.2)], st_acc);
            painter.line_segment([px(0.0, 3.8), px(0.0, -3.2)], st_acc);
            painter.line_segment([px(3.4, 3.8), px(3.4, -1.4)], st_acc);
        }
        Icon::CancelX => {
            painter.line_segment([p(-4.2, -4.2), p(4.2, 4.2)], st_red);
            painter.line_segment([p(4.2, -4.2), p(-4.2, 4.2)], st_red);
        }
        Icon::CheckOk => {
            painter.line_segment([p(-5.2, 0.4), p(-1.4, 4.2)], st_acc);
            painter.line_segment([p(-1.4, 4.2), p(5.6, -4.2)], st_acc);
        }
        Icon::MergeCells => {
            let r = Rect::from_min_max(px(-7.2, -5.2), px(7.2, 5.2));
            painter.rect_stroke(r, r_sm, st, egui::StrokeKind::Inside);
            painter.line_segment([p(-5.2, 0.0), p(-1.4, 0.0)], st_acc);
            painter.line_segment([p(-3.0, -1.8), p(-1.4, 0.0)], st_acc);
            painter.line_segment([p(-3.0, 1.8), p(-1.4, 0.0)], st_acc);
            painter.line_segment([p(5.2, 0.0), p(1.4, 0.0)], st_acc);
            painter.line_segment([p(3.0, -1.8), p(1.4, 0.0)], st_acc);
            painter.line_segment([p(3.0, 1.8), p(1.4, 0.0)], st_acc);
        }
        Icon::CondFormat => {
            let r = Rect::from_min_max(px(-6.8, -6.8), px(6.8, 6.8));
            painter.rect_stroke(r, r_sm, st, egui::StrokeKind::Inside);
            painter.rect_filled(
                Rect::from_min_max(px(-5.0, -4.8), px(4.6, -2.0)),
                r_xs,
                accent,
            );
            painter.rect_filled(
                Rect::from_min_max(px(-5.0, -1.0), px(1.8, 1.6)),
                r_xs,
                Color32::from_rgb(245, 185, 66),
            );
            painter.rect_filled(
                Rect::from_min_max(px(-5.0, 2.6), px(-0.6, 5.2)),
                r_xs,
                danger_col,
            );
        }
        Icon::DataValidation => {
            let r1 = Rect::from_min_max(px(-6.8, -6.2), px(1.4, -1.0));
            let r2 = Rect::from_min_max(px(-6.8, 1.0), px(1.4, 6.2));
            painter.rect_stroke(r1, r_xs, st, egui::StrokeKind::Inside);
            painter.rect_stroke(r2, r_xs, st, egui::StrokeKind::Inside);
            painter.line_segment([p(2.8, -3.4), p(4.6, -1.6)], st_acc);
            painter.line_segment([p(4.6, -1.6), p(7.2, -5.2)], st_acc);
            painter.circle_stroke(p(5.0, 3.6), 2.5 * u, st_red);
            painter.line_segment([p(3.4, 2.0), p(6.6, 5.2)], st_red);
        }
        Icon::CommentNote => {
            let r = Rect::from_min_max(px(-6.8, -6.2), px(6.8, 3.8));
            painter.rect_stroke(r, r_sm, st, egui::StrokeKind::Inside);
            painter.line_segment([p(-3.2, 3.8), p(-5.2, 7.0)], st);
            painter.line_segment([p(-5.2, 7.0), p(0.0, 3.8)], st);
            painter.line_segment([px(-3.8, -2.8), px(3.8, -2.8)], st_acc);
            painter.line_segment([px(-3.8, 0.4), px(2.0, 0.4)], st);
        }
        Icon::PivotTable => {
            let r = Rect::from_min_max(px(-6.8, -6.8), px(6.8, 6.8));
            painter.rect_stroke(r, r_sm, st, egui::StrokeKind::Inside);
            let hdr = Rect::from_min_max(px(-6.0, -6.0), px(6.0, -2.4));
            painter.rect_filled(hdr, CornerRadius::ZERO, acc_tint);
            painter.line_segment([px(-6.6, -2.2), px(6.6, -2.2)], st_acc);
            painter.line_segment([px(-2.2, -6.6), px(-2.2, 6.6)], st_acc);
            painter.line_segment([p(0.6, 3.4), p(4.4, 3.4)], st_acc);
            painter.line_segment([p(4.4, 3.4), p(4.4, 0.2)], st_acc);
            painter.line_segment([p(2.8, 1.8), p(4.4, 0.2)], st_acc);
            painter.line_segment([p(6.0, 1.8), p(4.4, 0.2)], st_acc);
        }
        Icon::ChartBar => {
            painter.line_segment([px(-6.8, 6.2), px(7.2, 6.2)], st);
            painter.rect_filled(
                Rect::from_min_max(px(-5.4, 0.6), px(-2.4, 5.6)),
                r_xs,
                Color32::from_rgb(96, 165, 250),
            );
            painter.rect_filled(
                Rect::from_min_max(px(-1.2, -4.8), px(1.8, 5.6)),
                r_xs,
                accent,
            );
            painter.rect_filled(
                Rect::from_min_max(px(3.0, -1.8), px(6.0, 5.6)),
                r_xs,
                Color32::from_rgb(245, 158, 11),
            );
        }
        Icon::ChartLine => {
            painter.line_segment([px(-6.6, -6.2), px(-6.6, 6.2)], st);
            painter.line_segment([px(-6.6, 6.2), px(6.8, 6.2)], st);
            let pts = [p(-4.8, 3.2), p(-1.4, -1.4), p(2.0, 1.0), p(5.8, -4.8)];
            for w in pts.windows(2) {
                painter.line_segment([w[0], w[1]], st_acc);
            }
            for pt in pts {
                painter.circle_filled(pt, 1.5 * u, accent);
            }
        }
        Icon::ChartPie => {
            painter.circle_stroke(p(0.0, 0.4), 6.0 * u, st);
            painter.line_segment([p(0.0, 0.4), p(0.0, -5.6)], st_acc);
            painter.line_segment([p(0.0, 0.4), p(5.4, 2.6)], st_acc);
            let tri = vec![p(0.4, 0.0), p(0.4, -4.8), p(4.8, 2.0)];
            painter.add(Shape::convex_polygon(tri, acc_tint, Stroke::NONE));
        }
        Icon::InsertImage => {
            let r = Rect::from_min_max(px(-7.5, -6.0), px(7.5, 6.0));
            painter.rect_stroke(r, r_sm, st, egui::StrokeKind::Inside);
            painter.circle_stroke(p(-3.2, -2.2), 1.5 * u, st_acc);
            painter.add(Shape::line(
                vec![p(-6.2, 4.5), p(-1.5, -0.5), p(1.8, 2.6), p(4.0, 0.4), p(6.2, 4.5)],
                st_acc,
            ));
        }

        Icon::PrintHtml => {
            let top = Rect::from_min_max(px(-4.2, -6.8), px(4.2, -2.2));
            let body = Rect::from_min_max(px(-6.8, -2.2), px(6.8, 3.0));
            let bot = Rect::from_min_max(px(-4.2, 1.2), px(4.2, 6.8));
            painter.rect_stroke(top, r_xs, st, egui::StrokeKind::Inside);
            painter.rect_stroke(body, r_sm, st, egui::StrokeKind::Inside);
            painter.rect_filled(bot, r_xs, acc_tint);
            painter.rect_stroke(bot, r_xs, st_acc, egui::StrokeKind::Inside);
        }
        Icon::CommandPalette => {
            let r = Rect::from_min_max(px(-7.2, -5.8), px(7.2, 5.8));
            painter.rect_stroke(r, r_sm, st, egui::StrokeKind::Inside);
            painter.line_segment([p(-4.2, -2.4), p(-1.4, 0.0)], st_acc);
            painter.line_segment([p(-1.4, 0.0), p(-4.2, 2.4)], st_acc);
            painter.line_segment([p(0.6, 2.4), p(4.6, 2.4)], st);
        }
        Icon::SettingsGear => {
            painter.circle_stroke(c, 4.2 * u, st);
            painter.circle_stroke(c, 1.7 * u, st_acc);
            for k in 0..8 {
                let ang = (k as f32) * std::f32::consts::FRAC_PI_4;
                let (sa, ca) = ang.sin_cos();
                painter.line_segment([p(ca * 4.4, sa * 4.4), p(ca * 6.8, sa * 6.8)], st);
            }
        }
    }
}
