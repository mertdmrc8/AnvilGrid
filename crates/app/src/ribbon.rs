//! MS Excel 365 (Fluent UI) üst şerit menü (`Dosya`, `Giriş`, `Ekle`, `Sayfa Düzeni`,
//! `Formüller`, `Veri`, `Gözden Geçir`, `Görünüm`), gruplandırılmış vektörel simgeli komutlar,
//! Ad Kutusu (`A1`) ve `× / ✓ / fx` Formül Çubuğu.

use egui::{Align2, Color32, CornerRadius, Frame, Margin, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};

use rustexcel_core::{parse_a1_ref, ColorRgb, HAlign, NumberFormat, Workbook};

use crate::icons::{paint_icon, Icon};
use crate::state::{AppState, RibbonTab};
use crate::theme::{bold_font, regular_font, ExcelPalette, ThemeMode};
use crate::updater;

const RIBBON_CARD_HEIGHT: f32 = 86.0;
const RIBBON_CONTENT_HEIGHT: f32 = 58.0;

pub fn draw_top_chrome(ctx: &egui::Context, state: &mut AppState) {
    let pal = state.palette();

    // 1. Üst Sekme ve Hızlı Erişim Çubuğu (MS Excel 365)
    egui::TopBottomPanel::top("excel_title_and_tabs")
        .exact_height(34.0)
        .frame(
            Frame::new()
                .fill(pal.title_bg)
                .inner_margin(Margin::symmetric(10, 0)),
        )
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                let top_icon_col = if pal.dark { pal.icon_stroke } else { Color32::WHITE };
                let top_acc = if pal.dark {
                    pal.excel_green_bright
                } else {
                    Color32::from_rgb(200, 245, 215)
                };

                // Hızlı Erişim: Kaydet, Geri Al, Yinele
                if top_icon_btn(ui, Icon::Save, top_icon_col, top_acc, "Kaydet (Ctrl+S)").clicked() {
                    state.save_current_or_prompt(false);
                }
                if top_icon_btn(ui, Icon::Undo, top_icon_col, top_acc, "Geri Al (Ctrl+Z)").clicked()
                    && state.wb.undo()
                {
                    state.sync_formula_bar_from_selection();
                    state.refresh_ram_usage();
                    state.status_message = "Son işlem geri alındı".to_string();
                }
                if top_icon_btn(ui, Icon::Redo, top_icon_col, top_acc, "Yinele (Ctrl+Y)").clicked()
                    && state.wb.redo()
                {
                    state.sync_formula_bar_from_selection();
                    state.refresh_ram_usage();
                    state.status_message = "İşlem yinelendi".to_string();
                }

                ui.add_space(10.0);

                // Excel 365 Sekmeleri
                let tabs = [
                    (RibbonTab::File, "Dosya"),
                    (RibbonTab::Home, "Giriş"),
                    (RibbonTab::Insert, "Ekle"),
                    (RibbonTab::PageLayout, "Sayfa Düzeni"),
                    (RibbonTab::Formulas, "Formüller"),
                    (RibbonTab::Data, "Veri"),
                    (RibbonTab::Review, "Gözden Geçir"),
                    (RibbonTab::View, "Görünüm"),
                ];

                for (tab, label) in tabs {
                    let selected = state.active_tab == tab;
                    if draw_tab_button(ui, &pal, tab == RibbonTab::File, selected, label).clicked() {
                        state.active_tab = tab;
                    }
                }

                // Sağ taraf: Güncelleme, Tema Değiştir, RAM ve Dosya Adı
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mode_icon = match state.theme_mode {
                        ThemeMode::Dark => Icon::ThemeSun,
                        ThemeMode::Light => Icon::ThemeMoon,
                    };
                    if top_icon_btn(
                        ui,
                        mode_icon,
                        top_icon_col,
                        top_acc,
                        "Koyu / Açık Mod Değiştir",
                    )
                    .clicked()
                    {
                        state.toggle_theme();
                    }

                    if let Some(ref rel) = state.available_update {
                        ui.add_space(4.0);
                        let btn = egui::Button::new(
                            egui::RichText::new(format!("v{} Güncelle!", rel.version))
                                .font(bold_font(11.0))
                                .color(Color32::WHITE),
                        )
                        .fill(pal.excel_green)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(4));
                        if ui.add(btn).clicked() {
                            state.update_modal_open = true;
                        }
                    } else {
                        // Her sekmeden 1 tıkla erişilebilen "Güncellemeleri Denetle" tuşu!
                        ui.add_space(4.0);
                        let lbl_col = if pal.dark {
                            pal.text_primary
                        } else {
                            Color32::WHITE
                        };
                        let bg_col = if pal.dark {
                            Color32::from_rgb(48, 48, 48)
                        } else {
                            Color32::from_rgb(24, 92, 55)
                        };
                        let btn = egui::Button::new(
                            egui::RichText::new("Güncellemeleri Denetle")
                                .font(regular_font(11.0))
                                .color(lbl_col),
                        )
                        .fill(bg_col)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(4));
                        if ui
                            .add(btn)
                            .on_hover_text(format!(
                                "Mevcut sürüm v{} — GitHub'dan yeni sürüm kontrol et",
                                updater::CURRENT_VERSION
                            ))
                            .clicked()
                        {
                            state.update_status = "GitHub kontrol ediliyor...".to_string();
                            state.update_modal_open = true;
                            updater::check_for_updates_async(
                                state.update_tx.clone(),
                                ui.ctx().clone(),
                            );
                        }
                    }

                    ui.add_space(10.0);
                    let ram_col = if pal.dark {
                        pal.excel_green_bright
                    } else {
                        Color32::from_rgb(215, 250, 226)
                    };
                    ui.label(
                        egui::RichText::new(format!("RAM: {:.0} MB", state.last_ram_mb))
                            .font(bold_font(11.0))
                            .color(ram_col),
                    );

                    ui.add_space(12.0);
                    let fname = state
                        .wb
                        .file_path
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .and_then(|n| n.to_str())
                        .unwrap_or("Kitap1");
                    let dirty_mark = if state.wb.dirty { " *" } else { "" };
                    let title_col = if pal.dark {
                        pal.text_muted
                    } else {
                        Color32::from_rgb(236, 246, 240)
                    };
                    ui.label(
                        egui::RichText::new(format!(
                            "{}{}  |  RustExcel v{}",
                            fname,
                            dirty_mark,
                            updater::CURRENT_VERSION
                        ))
                        .font(regular_font(12.0))
                        .color(title_col),
                    );
                });
            });
        });

    // 2. Yükseltilmiş MS Excel 365 Şerit (Ribbon) Kartı — sıfır siyah boşluk, sıfır kaydırma çubuğu!
    egui::TopBottomPanel::top("excel_ribbon")
        .exact_height(RIBBON_CARD_HEIGHT + 8.0)
        .resizable(false)
        .frame(
            Frame::new()
                .fill(pal.ribbon_outer_bg)
                .inner_margin(Margin::symmetric(8, 4)),
        )
        .show(ctx, |ui| {
            Frame::new()
                .fill(pal.ribbon_card_bg)
                .stroke(Stroke::new(1.0_f32, pal.ribbon_border))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(6, 4))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.set_max_height(RIBBON_CARD_HEIGHT - 8.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(2.0, 2.0);
                        match state.active_tab {
                            RibbonTab::File => draw_file_ribbon(ui, &pal, state),
                            RibbonTab::Home => draw_home_ribbon(ui, &pal, state),
                            RibbonTab::Insert => draw_insert_ribbon(ui, &pal, state),
                            RibbonTab::PageLayout => draw_page_layout_ribbon(ui, &pal, state),
                            RibbonTab::Formulas => draw_formulas_ribbon(ui, &pal, state),
                            RibbonTab::Data => draw_data_ribbon(ui, &pal, state),
                            RibbonTab::Review => draw_review_ribbon(ui, &pal, state),
                            RibbonTab::View => draw_view_ribbon(ui, &pal, state),
                        }
                    });
                });
        });

    // 3. MS Excel Formül Çubuğu: Ad Kutusu (A1) + [×] [✓] [fx] + Giriş Kutusu
    if state.show_formula_bar {
        egui::TopBottomPanel::top("excel_formula_bar")
            .exact_height(30.0)
            .frame(
                Frame::new()
                    .fill(pal.formula_bar_bg)
                    .inner_margin(Margin::symmetric(8, 3))
                    .stroke(Stroke::new(1.0_f32, pal.ribbon_border)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    // Ad Kutusu (A1)
                    let nb_resp = ui.add(
                        egui::TextEdit::singleline(&mut state.name_box_buffer)
                            .desired_width(84.0)
                            .horizontal_align(egui::Align::Center)
                            .font(regular_font(12.0)),
                    );
                    if nb_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        if let Some((r, c)) = parse_a1_ref(&state.name_box_buffer) {
                            let sheet = state.wb.active_sheet();
                            let vis_r = if sheet.filter.has_active_rules() {
                                sheet
                                    .filter
                                    .visible_rows
                                    .iter()
                                    .position(|&pr| pr as usize == r)
                                    .unwrap_or(0)
                            } else {
                                r.min(sheet.row_count.saturating_sub(1))
                            };
                            state.selection.set_single(vis_r, c);
                            state.scroll_y =
                                (vis_r as f64 * 22.0 * state.zoom as f64 - 120.0).max(0.0);
                            state.sync_formula_bar_from_selection();
                        }
                    }

                    ui.add_space(4.0);

                    // [×] İptal, [✓] Onayla, [fx] İşlev düğmeleri (ekran görüntülerindeki gibi)
                    if formula_bar_btn(ui, &pal, Icon::CancelX, "Düzenlemeyi İptal Et (Esc)").clicked() {
                        state.editing = false;
                        state.formula_bar_focused = false;
                        state.sync_formula_bar_from_selection();
                    }
                    if formula_bar_btn(ui, &pal, Icon::CheckOk, "Değeri Onayla (Enter)").clicked() {
                        state.commit_edit();
                    }
                    if formula_bar_btn(ui, &pal, Icon::FunctionFx, "Formül Sekmesine Git").clicked() {
                        state.active_tab = RibbonTab::Formulas;
                    }

                    ui.add_space(4.0);

                    let avail_w = (ui.available_width() - 4.0).max(120.0);
                    let fb_resp = ui.add(
                        egui::TextEdit::singleline(&mut state.edit_buffer)
                            .desired_width(avail_w)
                            .font(regular_font(12.0)),
                    );
                    if fb_resp.gained_focus() {
                        state.formula_bar_focused = true;
                    }
                    if fb_resp.lost_focus() {
                        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            state.commit_edit();
                        } else if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            state.formula_bar_focused = false;
                            state.editing = false;
                            state.sync_formula_bar_from_selection();
                        } else if state.formula_bar_focused {
                            state.commit_edit();
                        }
                    }
                });
            });
    }
}

// ======================= YARDIMCI BİLEŞENLER =======================

fn draw_tab_button(
    ui: &mut Ui,
    pal: &ExcelPalette,
    is_file: bool,
    selected: bool,
    label: &str,
) -> Response {
    let text_w = label.chars().count() as f32 * 7.2 + 18.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(text_w.max(48.0), 28.0), Sense::click());
    let painter = ui.painter();

    if is_file && selected {
        painter.rect_filled(rect, CornerRadius::same(4), pal.excel_green);
    } else if resp.hovered() && !selected {
        let hover_bg = if pal.dark {
            Color32::from_rgb(46, 46, 46)
        } else {
            Color32::from_rgb(24, 92, 55)
        };
        painter.rect_filled(rect, CornerRadius::same(4), hover_bg);
    }

    let text_col = if pal.dark {
        if selected {
            Color32::WHITE
        } else {
            Color32::from_rgb(212, 212, 212)
        }
    } else {
        Color32::WHITE
    };

    let font = if selected {
        bold_font(12.0)
    } else {
        regular_font(12.0)
    };
    painter.text(
        Pos2::new(rect.center().x.round(), rect.center().y.round()),
        Align2::CENTER_CENTER,
        label,
        font,
        text_col,
    );

    // Excel 365 alt yeşil seçim çizgisi
    if selected && !is_file {
        let line_col = if pal.dark {
            pal.excel_green_bright
        } else {
            Color32::WHITE
        };
        let y = (rect.max.y - 1.0).round();
        painter.line_segment(
            [Pos2::new(rect.min.x + 8.0, y), Pos2::new(rect.max.x - 8.0, y)],
            Stroke::new(2.5_f32, line_col),
        );
    }
    resp
}

fn top_icon_btn(
    ui: &mut Ui,
    icon: Icon,
    color: Color32,
    accent: Color32,
    tooltip: &str,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(26.0, 24.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(4),
            Color32::from_rgba_unmultiplied(255, 255, 255, 25),
        );
    }
    paint_icon(ui.painter(), rect.shrink(4.0), icon, color, accent);
    resp.on_hover_text(tooltip)
}

fn formula_bar_btn(ui: &mut Ui, pal: &ExcelPalette, icon: Icon, tooltip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(24.0, 22.0), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(3), pal.btn_hover_bg);
    }
    paint_icon(
        ui.painter(),
        rect.shrink(3.0),
        icon,
        pal.icon_stroke,
        pal.excel_green_bright,
    );
    resp.on_hover_text(tooltip)
}

/// MS Excel şerit grubu: yalnızca kendi içeriği kadar genişler (ekranı şişirmez!),
/// alt grup adını grubun tam ortasına keskin şekilde çizer ve sağa ince ayırıcı ekler.
fn ribbon_group(
    ui: &mut Ui,
    pal: &ExcelPalette,
    title: &str,
    add_contents: impl FnOnce(&mut Ui),
) {
    let min_title_w = (title.chars().count() as f32 * 6.2 + 12.0).max(48.0);
    let inner = ui.vertical(|ui| {
        ui.set_min_width(min_title_w);
        ui.set_min_height(RIBBON_CONTENT_HEIGHT + 16.0);
        ui.horizontal(|ui| {
            ui.set_min_height(RIBBON_CONTENT_HEIGHT);
            add_contents(ui);
        });
        // Grup başlığı için 14px alt boşluk ayır (genişliği şişirmeden!)
        ui.allocate_exact_size(Vec2::new(min_title_w, 14.0), Sense::hover());
    });

    // Grup başlığını grubun gerçek sınırının tam altına ortala
    let grect = inner.response.rect;
    ui.painter().text(
        Pos2::new(grect.center().x.round(), (grect.max.y - 7.0).round()),
        Align2::CENTER_CENTER,
        title,
        regular_font(10.5),
        pal.ribbon_group_label,
    );

    // Sağ dikey ayırıcı çizgi
    let (sep_rect, _) =
        ui.allocate_exact_size(Vec2::new(10.0, RIBBON_CONTENT_HEIGHT + 14.0), Sense::hover());
    let x = sep_rect.center().x.round();
    ui.painter().line_segment(
        [
            Pos2::new(x, sep_rect.min.y + 4.0),
            Pos2::new(x, sep_rect.max.y - 4.0),
        ],
        Stroke::new(1.0_f32, pal.ribbon_divider),
    );
}

/// Büyük dikey Excel şerit düğmesi (üstte 24px vektör simge, altta 1 veya 2 satır anlaşılır yazı).
#[allow(clippy::too_many_arguments)]
fn big_btn(
    ui: &mut Ui,
    pal: &ExcelPalette,
    icon: Icon,
    line1: &str,
    line2: &str,
    active: bool,
    danger: bool,
    enabled: bool,
    tooltip: &str,
) -> Response {
    let max_chars = line1.chars().count().max(line2.chars().count());
    let width = ((max_chars as f32 * 6.5) + 18.0).clamp(54.0, 118.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, RIBBON_CONTENT_HEIGHT), sense);
    let painter = ui.painter();

    if danger && enabled {
        let fill = if resp.hovered() {
            Color32::from_rgb(225, 65, 68)
        } else {
            pal.danger_red
        };
        painter.rect_filled(rect, CornerRadius::same(4), fill);
    } else if active && enabled {
        painter.rect_filled(rect, CornerRadius::same(4), pal.btn_active_bg);
        painter.rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(1.0_f32, pal.excel_green_bright),
            egui::StrokeKind::Inside,
        );
    } else if resp.hovered() && enabled {
        painter.rect_filled(rect, CornerRadius::same(4), pal.btn_hover_bg);
    }

    let icon_color = if !enabled {
        pal.text_muted.gamma_multiply(0.55)
    } else if danger {
        Color32::WHITE
    } else {
        pal.icon_stroke
    };
    let accent = if !enabled {
        pal.text_muted.gamma_multiply(0.55)
    } else if danger {
        Color32::WHITE
    } else {
        pal.excel_green_bright
    };
    let text_color = if !enabled {
        pal.text_muted.gamma_multiply(0.55)
    } else if danger {
        Color32::WHITE
    } else {
        pal.text_primary
    };

    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.center().x, rect.min.y + 18.0),
        Vec2::splat(22.0),
    );
    paint_icon(painter, icon_rect, icon, icon_color, accent);

    if line2.is_empty() {
        painter.text(
            Pos2::new(rect.center().x.round(), (rect.max.y - 16.0).round()),
            Align2::CENTER_CENTER,
            line1,
            regular_font(11.0),
            text_color,
        );
    } else {
        painter.text(
            Pos2::new(rect.center().x.round(), (rect.max.y - 21.0).round()),
            Align2::CENTER_CENTER,
            line1,
            regular_font(11.0),
            text_color,
        );
        painter.text(
            Pos2::new(rect.center().x.round(), (rect.max.y - 8.0).round()),
            Align2::CENTER_CENTER,
            line2,
            regular_font(11.0),
            text_color,
        );
    }

    resp.on_hover_text(tooltip)
}

/// Yatay kompakt simge + yazı düğmesi (üst üste 2 veya 3 satır yığınlar için).
fn small_row_btn(
    ui: &mut Ui,
    pal: &ExcelPalette,
    icon: Icon,
    label: &str,
    enabled: bool,
    tooltip: &str,
) -> Response {
    let w = (label.chars().count() as f32 * 6.5 + 30.0).clamp(76.0, 148.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 19.0), sense);
    let painter = ui.painter();

    if resp.hovered() && enabled {
        painter.rect_filled(rect, CornerRadius::same(3), pal.btn_hover_bg);
    }

    let col = if enabled {
        pal.icon_stroke
    } else {
        pal.text_muted.gamma_multiply(0.5)
    };
    let txt_col = if enabled {
        pal.text_primary
    } else {
        pal.text_muted.gamma_multiply(0.5)
    };
    let acc = if enabled {
        pal.excel_green_bright
    } else {
        col
    };

    let icon_rect = Rect::from_min_size(Pos2::new(rect.min.x + 3.0, rect.min.y + 2.0), Vec2::splat(15.0));
    paint_icon(painter, icon_rect, icon, col, acc);
    painter.text(
        Pos2::new((rect.min.x + 22.0).round(), rect.center().y.round()),
        Align2::LEFT_CENTER,
        label,
        regular_font(11.0),
        txt_col,
    );
    resp.on_hover_text(tooltip)
}

/// Yalnızca simgeli kompakt 24×24 düğme (Yazı Tipi / Hizalama / Sayı satırları için).
fn mini_icon_btn(
    ui: &mut Ui,
    pal: &ExcelPalette,
    icon: Icon,
    active: bool,
    tooltip: &str,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(24.0, 24.0), Sense::click());
    let painter = ui.painter();
    if active {
        painter.rect_filled(rect, CornerRadius::same(3), pal.btn_active_bg);
    } else if resp.hovered() {
        painter.rect_filled(rect, CornerRadius::same(3), pal.btn_hover_bg);
    }
    paint_icon(
        painter,
        rect.shrink(3.0),
        icon,
        pal.icon_stroke,
        pal.excel_green_bright,
    );
    resp.on_hover_text(tooltip)
}

// ======================= SEKMELER =======================

fn draw_file_ribbon(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) {
    ribbon_group(ui, pal, "Çalışma Kitabı", |ui| {
        if big_btn(ui, pal, Icon::NewFile, "Yeni", "Kitap", false, false, true, "Yeni boş çalışma kitabı oluştur").clicked() {
            state.wb = Workbook::new_empty();
            state.scroll_x = 0.0;
            state.scroll_y = 0.0;
            state.selection = Default::default();
            state.sync_formula_bar_from_selection();
            state.status_message = "Yeni çalışma kitabı oluşturuldu".to_string();
        }
        if big_btn(ui, pal, Icon::OpenFolder, "Dosya", "Aç", true, false, true, "XLSX, XLSM, XLSB, XLS, CSV, TSV, ODS aç (Ctrl+O)").clicked() {
            state.start_open_file_dialog();
        }
        if big_btn(ui, pal, Icon::Save, "Kaydet", "", false, false, true, "Mevcut dosyayı kaydet (Ctrl+S)").clicked() {
            state.save_current_or_prompt(false);
        }
        if big_btn(ui, pal, Icon::Save, "Farklı", "Kaydet", false, false, true, "Yeni XLSX veya CSV olarak kaydet").clicked() {
            state.save_current_or_prompt(true);
        }
    });

    ribbon_group(ui, pal, "Dışa Aktar", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::Export,
            "Görünürleri",
            "Dışa Aktar",
            false,
            false,
            true,
            "Yalnızca aktif filtrede görünen satırları yeni XLSX veya CSV olarak kaydeder",
        )
        .clicked()
        {
            state.export_visible_dialog();
        }
    });

    ribbon_group(ui, pal, "Uygulama", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::UpdateSync,
            "Güncelleme",
            "Denetle",
            false,
            false,
            true,
            "GitHub Releases üzerinden otomatik güncelleme kontrolü yap",
        )
        .clicked()
        {
            state.update_status = "GitHub kontrol ediliyor...".to_string();
            state.update_modal_open = true;
            updater::check_for_updates_async(state.update_tx.clone(), ui.ctx().clone());
        }
    });
}

fn draw_home_ribbon(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) {
    // 1. Pano
    ribbon_group(ui, pal, "Pano", |ui| {
        if big_btn(ui, pal, Icon::Paste, "Yapıştır", "", false, false, true, "Panodan yapıştır (Ctrl+V)").clicked() {
            state.paste_from_clipboard();
        }
        ui.vertical(|ui| {
            if small_row_btn(ui, pal, Icon::Cut, "Kes", true, "Kopyala ve temizle").clicked() {
                state.copy_selection_to_clipboard();
                state.clear_selected_cells();
            }
            if small_row_btn(ui, pal, Icon::Copy, "Kopyala", true, "Seçimi panoya kopyala (Ctrl+C)").clicked() {
                state.copy_selection_to_clipboard();
            }
            if small_row_btn(ui, pal, Icon::ClearEraser, "Temizle", true, "Seçili hücreleri temizle (Del)").clicked() {
                state.clear_selected_cells();
            }
        });
    });

    // 2. Yazı Tipi
    ribbon_group(ui, pal, "Yazı Tipi", |ui| {
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                Frame::new()
                    .fill(pal.input_bg)
                    .stroke(Stroke::new(1.0_f32, pal.input_border))
                    .corner_radius(CornerRadius::same(3))
                    .inner_margin(Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new("Segoe UI").font(regular_font(12.0)));
                    });
                Frame::new()
                    .fill(pal.input_bg)
                    .stroke(Stroke::new(1.0_f32, pal.input_border))
                    .corner_radius(CornerRadius::same(3))
                    .inner_margin(Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new("11").font(regular_font(12.0)));
                    });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if mini_icon_btn(ui, pal, Icon::Bold, false, "Kalın").clicked() {
                    apply_style_toggle(state, |st| st.bold = !st.bold);
                }
                if mini_icon_btn(ui, pal, Icon::Italic, false, "İtalik").clicked() {
                    apply_style_toggle(state, |st| st.italic = !st.italic);
                }
                if mini_icon_btn(ui, pal, Icon::Underline, false, "Altı Çizili").clicked() {
                    apply_style_toggle(state, |st| st.underline = !st.underline);
                }
                if mini_icon_btn(ui, pal, Icon::BorderGrid, false, "Kenarlık Aç/Kapat").clicked() {
                    apply_style_toggle(state, |st| st.border_thin = !st.border_thin);
                }
                if mini_icon_btn(
                    ui,
                    pal,
                    Icon::FillColor(Some(Color32::from_rgb(245, 200, 66))),
                    false,
                    "Sarı Hücre Dolgusu",
                )
                .clicked()
                {
                    apply_style_toggle(state, |st| st.bg_color = Some(ColorRgb::new(255, 242, 204)));
                }
                if mini_icon_btn(
                    ui,
                    pal,
                    Icon::FillColor(Some(Color32::from_rgb(130, 205, 130))),
                    false,
                    "Yeşil Hücre Dolgusu",
                )
                .clicked()
                {
                    apply_style_toggle(state, |st| st.bg_color = Some(ColorRgb::new(226, 239, 218)));
                }
                if mini_icon_btn(
                    ui,
                    pal,
                    Icon::FontColor(Color32::from_rgb(220, 65, 65)),
                    false,
                    "Dolguyu Temizle",
                )
                .clicked()
                {
                    apply_style_toggle(state, |st| st.bg_color = None);
                }
            });
        });
    });

    // 3. Hizalama
    ribbon_group(ui, pal, "Hizalama", |ui| {
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                if mini_icon_btn(ui, pal, Icon::AlignLeft, false, "Sola Hizala").clicked() {
                    apply_style_toggle(state, |st| st.h_align = HAlign::Left);
                }
                if mini_icon_btn(ui, pal, Icon::AlignCenter, false, "Ortala").clicked() {
                    apply_style_toggle(state, |st| st.h_align = HAlign::Center);
                }
                if mini_icon_btn(ui, pal, Icon::AlignRight, false, "Sağa Hizala").clicked() {
                    apply_style_toggle(state, |st| st.h_align = HAlign::Right);
                }
            });
            ui.add_space(4.0);
            if small_row_btn(ui, pal, Icon::WrapText, "Metni Kaydır", true, "Hücre içi metin kaydırma").clicked() {
                apply_style_toggle(state, |st| st.wrap_text = !st.wrap_text);
            }
        });
    });

    // 4. Sayı
    ribbon_group(ui, pal, "Sayı", |ui| {
        ui.vertical(|ui| {
            Frame::new()
                .fill(pal.input_bg)
                .stroke(Stroke::new(1.0_f32, pal.input_border))
                .corner_radius(CornerRadius::same(3))
                .inner_margin(Margin::symmetric(10, 3))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new("Genel").font(regular_font(12.0)));
                });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if mini_icon_btn(ui, pal, Icon::Currency, false, "TL Para Birimi").clicked() {
                    apply_style_toggle(state, |st| st.num_fmt = NumberFormat::CurrencyTry);
                }
                if mini_icon_btn(ui, pal, Icon::Percent, false, "Yüzde Biçimi").clicked() {
                    apply_style_toggle(state, |st| st.num_fmt = NumberFormat::Percent);
                }
                if mini_icon_btn(ui, pal, Icon::Decimals, false, "2 Ondalık Basamak").clicked() {
                    apply_style_toggle(state, |st| st.num_fmt = NumberFormat::Decimal2);
                }
                if mini_icon_btn(ui, pal, Icon::DateCal, false, "Tarih Biçimi (GG.AA.YYYY)").clicked() {
                    apply_style_toggle(state, |st| st.num_fmt = NumberFormat::DateTr);
                }
            });
        });
    });

    // 5. Hücreler
    ribbon_group(ui, pal, "Hücreler", |ui| {
        if big_btn(ui, pal, Icon::InsertRow, "Ekle", "", false, false, true, "Seçili konumun üstüne boş satır ekle").clicked() {
            let s_idx = state.wb.active_sheet;
            let vr = state.selection.anchor.row;
            let pr = state.wb.sheets[s_idx].filter.physical_row(vr).unwrap_or(vr);
            state.wb.sheets[s_idx].insert_empty_row(pr);
            state.wb.undo_stack.push(rustexcel_core::UndoAction::InsertRow {
                sheet_idx: s_idx,
                at_row: pr,
            });
            state.wb.dirty = true;
            state.sync_formula_bar_from_selection();
        }
        if big_btn(ui, pal, Icon::DeleteRow, "Sil", "", false, false, true, "Seçili satır(lar)ı sil").clicked() {
            state.delete_selected_rows();
        }
    });

    // 6. Düzenleme (MS Excel Giriş sağ grubu!)
    ribbon_group(ui, pal, "Düzenleme", |ui| {
        let s_idx = state.wb.active_sheet;
        let filter_on = state.wb.active_sheet().filter.enabled;
        let has_rules = state.wb.active_sheet().filter.has_active_rules();

        if big_btn(
            ui,
            pal,
            Icon::Filter,
            "Sırala ve",
            "Filtre",
            filter_on,
            false,
            true,
            "Otomatik Filtreyi Aç / Kapat (Ctrl+Shift+L)",
        )
        .clicked()
        {
            state.wb.toggle_autofilter(s_idx);
        }

        if has_rules {
            if big_btn(
                ui,
                pal,
                Icon::FilterDelete,
                "Filtreleneni",
                "Sil",
                false,
                true,
                true,
                "Aktif filtrede görünen veri satırlarını düşük RAM ile anında siler",
            )
            .clicked()
            {
                state.confirm_delete_filtered_open = true;
            }
        }

        if big_btn(ui, pal, Icon::Search, "Bul ve", "Seç", false, false, true, "Bul ve Değiştir (Ctrl+F / Ctrl+H)").clicked() {
            state.find_dialog.open = true;
            state.find_dialog.replace_mode = true;
        }
    });
}

fn draw_insert_ribbon(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) {
    ribbon_group(ui, pal, "Sayfalar & Satırlar", |ui| {
        if big_btn(ui, pal, Icon::TableSheet, "Yeni", "Sayfa", false, false, true, "Çalışma kitabına yeni sayfa ekle").clicked() {
            state.wb.add_sheet(None);
            state.scroll_x = 0.0;
            state.scroll_y = 0.0;
            state.selection = Default::default();
            state.sync_formula_bar_from_selection();
        }
        if big_btn(ui, pal, Icon::InsertRow, "Üste Satır", "Ekle", false, false, true, "Seçili satırın üstüne boş satır ekle").clicked() {
            let s_idx = state.wb.active_sheet;
            let vr = state.selection.anchor.row;
            let pr = state.wb.sheets[s_idx].filter.physical_row(vr).unwrap_or(vr);
            state.wb.sheets[s_idx].insert_empty_row(pr);
            state.wb.undo_stack.push(rustexcel_core::UndoAction::InsertRow {
                sheet_idx: s_idx,
                at_row: pr,
            });
            state.wb.dirty = true;
            state.sync_formula_bar_from_selection();
        }
    });
}

fn draw_page_layout_ribbon(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) {
    ribbon_group(ui, pal, "Sayfa Seçenekleri", |ui| {
        ui.vertical(|ui| {
            ui.add_space(6.0);
            ui.checkbox(&mut state.show_gridlines, "Kılavuz Çizgileri");
            ui.checkbox(&mut state.show_headers, "Satır/Sütun Başlıkları");
        });
    });

    ribbon_group(ui, pal, "Ölçeklendirme", |ui| {
        if big_btn(ui, pal, Icon::ZoomReset, "%100", "Ölçek", false, false, true, "Görünümü %100 yap").clicked() {
            state.zoom = 1.0;
        }
    });
}

fn draw_formulas_ribbon(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) {
    ribbon_group(ui, pal, "İşlev Kitaplığı", |ui| {
        let lang_top = if state.turkish_formulas { "Türkçe" } else { "English" };
        let lang_bot = if state.turkish_formulas { "TOPLA / EĞER" } else { "SUM / IF" };
        if big_btn(
            ui,
            pal,
            Icon::GlobeLang,
            lang_top,
            lang_bot,
            true,
            false,
            true,
            "Formül dilini Türkçe ve İngilizce arasında değiştir",
        )
        .clicked()
        {
            state.turkish_formulas = !state.turkish_formulas;
        }
        let _ = big_btn(
            ui,
            pal,
            Icon::AutoSum,
            "Otomatik",
            "Toplam",
            false,
            false,
            false,
            "Faz 2: Çift dilli (TR/EN) formül motoru ile etkinleşecek",
        );
        let _ = big_btn(
            ui,
            pal,
            Icon::FunctionFx,
            "İşlev",
            "Ekle",
            false,
            false,
            false,
            "Faz 2: DÜŞEYARA, EĞER, ALTTOPLAM, ÇOKETOPLA formül motoru",
        );
    });
}

fn draw_data_ribbon(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) {
    let s_idx = state.wb.active_sheet;
    let active_col = state.selection.anchor.col;
    let filter_on = state.wb.active_sheet().filter.enabled;
    let has_rules = state.wb.active_sheet().filter.has_active_rules();
    let has_file = state.wb.file_path.is_some();

    // 1. Verileri Al ve Dönüştür
    ribbon_group(ui, pal, "Verileri Al ve Dönüştür", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::OpenFolder,
            "Verileri",
            "Al",
            false,
            false,
            true,
            "XLSX, XLSM, XLSB, XLS, ODS çalışma kitabı aç (Ctrl+O)",
        )
        .clicked()
        {
            state.start_open_file_dialog();
        }
        if big_btn(
            ui,
            pal,
            Icon::CsvImport,
            "Metin /",
            "CSV'den",
            false,
            false,
            true,
            "Büyük CSV / TSV / TXT dosyasını otomatik ayırıcı ve Türkçe kodlamayla aç",
        )
        .clicked()
        {
            state.start_open_csv_dialog();
        }
        if big_btn(
            ui,
            pal,
            Icon::Export,
            "Görünürleri",
            "Aktar",
            false,
            false,
            true,
            "Yalnızca aktif filtrede görünen satırları yeni XLSX veya CSV olarak kaydet",
        )
        .clicked()
        {
            state.export_visible_dialog();
        }
        if big_btn(
            ui,
            pal,
            Icon::UpdateSync,
            "Tümünü",
            "Yenile",
            false,
            false,
            has_file,
            "Açık dosyayı diskten yeniden yükle",
        )
        .clicked()
        {
            if let Some(p) = state.wb.file_path.clone() {
                state.open_path_async(p);
            }
        }
    });

    // 2. Sırala ve Filtre Uygula (MS Excel Veri sekmesi ile birebir düzen!)
    ribbon_group(ui, pal, "Sırala ve Filtre Uygula", |ui| {
        ui.vertical(|ui| {
            ui.add_space(4.0);
            if mini_icon_btn(ui, pal, Icon::SortAsc, false, "Seçili sütunu A'dan Z'ye sırala").clicked() {
                let t0 = std::time::Instant::now();
                state.wb.sort_sheet(s_idx, active_col, true);
                state.sync_formula_bar_from_selection();
                state.status_message = format!("A'dan Z'ye sıralandı ({} ms)", t0.elapsed().as_millis());
            }
            ui.add_space(4.0);
            if mini_icon_btn(ui, pal, Icon::SortDesc, false, "Seçili sütunu Z'den A'ya sırala").clicked() {
                let t0 = std::time::Instant::now();
                state.wb.sort_sheet(s_idx, active_col, false);
                state.sync_formula_bar_from_selection();
                state.status_message = format!("Z'den A'ya sıralandı ({} ms)", t0.elapsed().as_millis());
            }
        });

        if big_btn(
            ui,
            pal,
            Icon::SortCustom,
            "Sırala",
            "",
            state.sort_dialog.open,
            false,
            true,
            "Özel Sıralama: sütun, yön ve başlık satırı seç",
        )
        .clicked()
        {
            state.sort_dialog.col = active_col;
            state.sort_dialog.open = true;
        }

        if big_btn(
            ui,
            pal,
            Icon::Filter,
            "Filtre",
            "",
            filter_on,
            false,
            true,
            "Otomatik Filtreyi Aç / Kapat (Ctrl+Shift+L)",
        )
        .clicked()
        {
            state.wb.toggle_autofilter(s_idx);
        }

        ui.vertical(|ui| {
            if small_row_btn(ui, pal, Icon::FilterClear, "Temizle", has_rules, "Tüm aktif sütun filtrelerini temizle").clicked() {
                state.wb.clear_all_filters(s_idx);
                state.scroll_y = 0.0;
                state.sync_formula_bar_from_selection();
                state.status_message = "Tüm filtreler temizlendi".to_string();
            }
            if small_row_btn(ui, pal, Icon::ReapplyFilter, "Yeniden Uygula", has_rules, "Aktif filtre kurallarını veriye yeniden uygula").clicked() {
                let t0 = std::time::Instant::now();
                state.wb.recompute_filter(s_idx);
                state.sync_formula_bar_from_selection();
                state.status_message = format!("Filtre yeniden uygulandı ({} ms)", t0.elapsed().as_millis());
            }
            if small_row_btn(ui, pal, Icon::FilterKeep, "Sadece Tut", has_rules, "Gizli satırları sil, yalnızca filtrelenenleri tut").clicked() {
                state.execute_keep_only_filtered_rows();
            }
        });

        if big_btn(
            ui,
            pal,
            Icon::FilterDelete,
            "Filtreleneni",
            "Sil",
            false,
            true,
            has_rules,
            "Aktif filtrede görünen satırları düşük RAM ile anında siler (başlık korunur)",
        )
        .clicked()
        {
            state.confirm_delete_filtered_open = true;
        }
    });

    // 3. Veri Araçları
    ribbon_group(ui, pal, "Veri Araçları", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::TextToColumns,
            "Metni Sütuna",
            "Dönüştür",
            state.text_to_cols_dialog.open,
            false,
            true,
            "Seçili sütunu ayırıcıya (; , Tab |) göre yeni sütunlara böl",
        )
        .clicked()
        {
            state.text_to_cols_dialog.col = active_col;
            state.text_to_cols_dialog.open = true;
        }

        if big_btn(
            ui,
            pal,
            Icon::RemoveDuplicates,
            "Yinelenenleri",
            "Kaldır",
            state.remove_dups_dialog.open,
            false,
            true,
            "Seçtiğin sütunlara göre tekrar eden satırları kaldır",
        )
        .clicked()
        {
            let cc = state.wb.active_sheet().col_count();
            let (_, _, c0, c1) = state.selection.normalized();
            state.remove_dups_dialog.selected_cols =
                (0..cc).map(|c| c >= c0 && c <= c1).collect();
            state.remove_dups_dialog.open = true;
        }

        ui.vertical(|ui| {
            if small_row_btn(
                ui,
                pal,
                Icon::TrimClean,
                "Boşlukları Temizle",
                true,
                "Seçili sütun(lar)daki baş/son ve fazla boşlukları temizler (KIRP)",
            )
            .clicked()
            {
                let (_, _, c0, c1) = state.selection.normalized();
                let cols: Vec<usize> = (c0..=c1).collect();
                let t0 = std::time::Instant::now();
                let n = state.wb.trim_columns_whitespace(s_idx, &cols);
                state.sync_formula_bar_from_selection();
                state.status_message = format!(
                    "{} hücrede fazla boşluk temizlendi ({} ms)",
                    n,
                    t0.elapsed().as_millis()
                );
            }
            if small_row_btn(
                ui,
                pal,
                Icon::DeleteEmptyRows,
                "Boş Satırları Sil",
                true,
                "Sayfadaki tamamen boş satırları tek tıkla siler (Ctrl+Z ile geri alınabilir)",
            )
            .clicked()
            {
                let t0 = std::time::Instant::now();
                let n = state.wb.delete_empty_rows(s_idx);
                state.sync_formula_bar_from_selection();
                state.refresh_ram_usage();
                state.status_message = format!(
                    "{} boş satır silindi ({} ms) — RAM: {:.0} MB",
                    n,
                    t0.elapsed().as_millis(),
                    state.last_ram_mb
                );
            }
            if small_row_btn(
                ui,
                pal,
                Icon::DeleteRow,
                "Seçili Satırı Sil",
                true,
                "Fareyle seçili görünür satır(lar)ı siler (Ctrl+-)",
            )
            .clicked()
            {
                state.delete_selected_rows();
            }
        });
    });

    // 4. Analiz ve Arama
    ribbon_group(ui, pal, "Analiz", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::InfoStats,
            "Sütun",
            "Özeti",
            state.col_summary_dialog.open,
            false,
            true,
            "Seçili sütunun benzersiz sayısı, boş sayısı, toplam/ortalama ve en sık değerlerini göster",
        )
        .clicked()
        {
            state.col_summary_dialog.col = active_col;
            state.col_summary_dialog.summary = state.wb.column_summary(s_idx, active_col, true);
            state.col_summary_dialog.open = true;
        }
        if big_btn(
            ui,
            pal,
            Icon::Search,
            "Bul ve",
            "Değiştir",
            state.find_dialog.open,
            false,
            true,
            "Bul ve Değiştir (Ctrl+H)",
        )
        .clicked()
        {
            state.find_dialog.open = true;
            state.find_dialog.replace_mode = true;
        }
    });
}

fn draw_review_ribbon(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) {
    ribbon_group(ui, pal, "Çalışma Kitabı", |ui| {
        if big_btn(
            ui,
            pal,
            Icon::InfoStats,
            "Kitap",
            "İstatistikleri",
            state.stats_modal_open,
            false,
            true,
            "Satır, sütun, metin havuzu ve bellek kullanım istatistiklerini göster",
        )
        .clicked()
        {
            state.stats_modal_open = true;
        }
        if big_btn(ui, pal, Icon::Search, "Bul ve", "Değiştir", false, false, true, "Metin ara ve değiştir").clicked() {
            state.find_dialog.open = true;
            state.find_dialog.replace_mode = true;
        }
    });
}

fn draw_view_ribbon(ui: &mut Ui, pal: &ExcelPalette, state: &mut AppState) {
    let s_idx = state.wb.active_sheet;

    ribbon_group(ui, pal, "Koyu Mod", |ui| {
        let icon = match state.theme_mode {
            ThemeMode::Dark => Icon::ThemeSun,
            ThemeMode::Light => Icon::ThemeMoon,
        };
        if big_btn(
            ui,
            pal,
            icon,
            "Mod",
            "Değiştir",
            state.theme_mode == ThemeMode::Dark,
            false,
            true,
            "MS Excel Koyu Mod / Açık Mod geçişi",
        )
        .clicked()
        {
            state.toggle_theme();
        }
    });

    ribbon_group(ui, pal, "Göster", |ui| {
        ui.vertical(|ui| {
            ui.checkbox(&mut state.show_gridlines, "Kılavuz Çizgileri");
            ui.checkbox(&mut state.show_formula_bar, "Formül Çubuğu");
            ui.checkbox(&mut state.show_headers, "Başlıklar");
        });
    });

    ribbon_group(ui, pal, "Yakınlaştır", |ui| {
        if big_btn(ui, pal, Icon::ZoomIn, "Yakınlaştır", "", false, false, true, "Yakınlaştırmayı +%10 artır").clicked() {
            state.zoom = (state.zoom + 0.1).min(1.8);
        }
        if big_btn(ui, pal, Icon::ZoomReset, "%100", "", (state.zoom - 1.0).abs() < 0.01, false, true, "Varsayılan %100 görünüm").clicked() {
            state.zoom = 1.0;
        }
    });

    ribbon_group(ui, pal, "Pencere", |ui| {
        let frozen = state.wb.sheets[s_idx].freeze_rows > 0;
        if big_btn(
            ui,
            pal,
            Icon::FreezePanes,
            "Bölmeleri",
            "Dondur",
            frozen,
            false,
            true,
            "1. başlık satırını kaydırmada sabit tutar",
        )
        .clicked()
        {
            state.wb.sheets[s_idx].freeze_rows = if frozen { 0 } else { 1 };
        }
    });
}

fn apply_style_toggle(state: &mut AppState, mutate: impl Fn(&mut rustexcel_core::CellStyle)) {
    let (r0, r1, c0, c1) = state.selection.normalized();
    let s_idx = state.wb.active_sheet;
    let vis_total = state.wb.sheets[s_idx]
        .filter
        .visible_row_count(state.wb.sheets[s_idx].row_count);
    let end_r = r1.min(vis_total.saturating_sub(1)).min(r0 + 100_000);
    for vr in r0..=end_r {
        if let Some(pr) = state.wb.sheets[s_idx].filter.physical_row(vr) {
            state.wb.apply_style_to_range(s_idx, pr, pr, c0, c1, &mutate);
        }
    }
}
