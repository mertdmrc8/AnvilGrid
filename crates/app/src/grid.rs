use egui::{Align2, Color32, CursorIcon, FontId, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};

use rustexcel_core::{col_index_to_letters, HAlign, DEFAULT_ROW_HEIGHT};

use crate::filter_popup::open_filter_popup;
use crate::state::{AppState, CellCoord};
use crate::theme::{
    EXCEL_CELL_TEXT, EXCEL_FILTER_ACTIVE_ROW_TEXT, EXCEL_GREEN, EXCEL_GREEN_DARK,
    EXCEL_GRID_LINE, EXCEL_HEADER_ACTIVE_BG, EXCEL_HEADER_BG, EXCEL_HEADER_TEXT,
    EXCEL_SELECTION_FILL,
};

const ROW_HEADER_W: f32 = 58.0;
const COL_HEADER_H: f32 = 24.0;
const SCROLLBAR_THICKNESS: f32 = 14.0;

/// GPU-painted 64-bit virtualized MS Excel Grid.
/// Only visible viewport cells (~40 rows × 20 cols) are ever formatted or painted each frame.
pub fn draw_spreadsheet_grid(ui: &mut Ui, state: &mut AppState) {
    let avail = ui.available_rect_before_wrap();
    if avail.width() < 60.0 || avail.height() < 60.0 {
        return;
    }

    let zoom = state.zoom;
    let row_h = (DEFAULT_ROW_HEIGHT * zoom).round();
    let row_header_w = (ROW_HEADER_W * zoom).round();
    let col_header_h = (COL_HEADER_H * zoom).round();

    let grid_outer = Rect::from_min_max(
        avail.min,
        Pos2::new(
            avail.max.x - SCROLLBAR_THICKNESS,
            avail.max.y - SCROLLBAR_THICKNESS,
        ),
    );
    let cells_rect = Rect::from_min_max(
        Pos2::new(grid_outer.min.x + row_header_w, grid_outer.min.y + col_header_h),
        grid_outer.max,
    );

    let (vis_rows_total, col_count, filter_enabled, header_row, has_active_filter, freeze_rows) = {
        let sheet = state.wb.active_sheet();
        let vr = sheet.filter.visible_row_count(sheet.row_count).max(50);
        let cc = sheet.col_count().max(26);
        (
            vr,
            cc,
            sheet.filter.enabled,
            sheet.filter.header_row,
            sheet.filter.has_active_rules(),
            sheet.freeze_rows.min(1),
        )
    };

    // Total virtual dimensions in f64 (handles 1,048,576+ rows cleanly!)
    let total_content_h = vis_rows_total as f64 * row_h as f64;
    let total_content_w: f64 = {
        let sheet = state.wb.active_sheet();
        (0..col_count).map(|c| (sheet.col_width(c) * zoom) as f64).sum()
    };

    let max_scroll_y = (total_content_h - cells_rect.height() as f64).max(0.0);
    let max_scroll_x = (total_content_w - cells_rect.width() as f64).max(0.0);
    state.scroll_y = state.scroll_y.clamp(0.0, max_scroll_y);
    state.scroll_x = state.scroll_x.clamp(0.0, max_scroll_x);

    // Allocate interactive area for the grid
    let response = ui.allocate_rect(grid_outer, Sense::click_and_drag());

    // Mouse wheel scrolling (Shift = horizontal, Ctrl = zoom, normal = vertical)
    if response.hovered() {
        let (scroll_delta, modifiers) = ui.input(|i| (i.smooth_scroll_delta, i.modifiers));
        if modifiers.ctrl && scroll_delta.y.abs() > 0.1 {
            state.zoom = (state.zoom + scroll_delta.y * 0.001).clamp(0.7, 1.8);
        } else if modifiers.shift {
            state.scroll_x = (state.scroll_x - (scroll_delta.y + scroll_delta.x) as f64 * 1.5)
                .clamp(0.0, max_scroll_x);
        } else {
            if scroll_delta.y.abs() > 0.0 {
                state.scroll_y =
                    (state.scroll_y - scroll_delta.y as f64 * 1.6).clamp(0.0, max_scroll_y);
            }
            if scroll_delta.x.abs() > 0.0 {
                state.scroll_x =
                    (state.scroll_x - scroll_delta.x as f64 * 1.5).clamp(0.0, max_scroll_x);
            }
        }
    }

    // Compute visible columns slice
    let mut visible_cols: Vec<(usize, f32, f32)> = Vec::with_capacity(32); // (col_idx, x_screen, width)
    {
        let sheet = state.wb.active_sheet();
        let mut x_acc = 0.0f64;
        for c in 0..col_count {
            let w = (sheet.col_width(c) * zoom).round();
            let x_end = x_acc + w as f64;
            if x_end >= state.scroll_x {
                let sx = cells_rect.min.x + (x_acc - state.scroll_x) as f32;
                if sx > cells_rect.max.x {
                    break;
                }
                visible_cols.push((c, sx, w));
            }
            x_acc = x_end;
        }
    }

    // Compute visible rows slice (accounting for frozen top row if enabled)
    let frozen_h = freeze_rows as f32 * row_h;
    let first_scroll_row = ((state.scroll_y / row_h as f64).floor() as usize).max(freeze_rows);
    let visible_row_slots = ((cells_rect.height() / row_h).ceil() as usize) + 2;

    let mut visible_rows_layout: Vec<(usize, f32)> = Vec::with_capacity(visible_row_slots + 2);
    for fr in 0..freeze_rows {
        visible_rows_layout.push((fr, cells_rect.min.y + fr as f32 * row_h));
    }
    for i in 0..visible_row_slots {
        let vr = first_scroll_row + i;
        if vr >= vis_rows_total {
            break;
        }
        let sy = cells_rect.min.y
            + frozen_h
            + ((vr - freeze_rows) as f64 * row_h as f64 - state.scroll_y) as f32;
        if sy > cells_rect.max.y {
            break;
        }
        if sy + row_h >= cells_rect.min.y + frozen_h {
            visible_rows_layout.push((vr, sy));
        }
    }

    // Handle column resize hover/drag + grid mouse interactions
    handle_grid_pointer(
        ui,
        &response,
        state,
        grid_outer,
        cells_rect,
        row_header_w,
        col_header_h,
        row_h,
        zoom,
        filter_enabled,
        header_row,
        &visible_cols,
        &visible_rows_layout,
        vis_rows_total,
        col_count,
    );

    // Handle Excel keyboard navigation (when not typing in a text box)
    handle_grid_keyboard(
        ui,
        state,
        cells_rect,
        row_h,
        vis_rows_total,
        col_count,
        max_scroll_y,
    );

    // ===================== PAINTING =====================
    let painter = ui.painter_at(grid_outer);
    painter.rect_filled(grid_outer, 0.0, Color32::WHITE);

    let (sel_r0, sel_r1, sel_c0, sel_c1) = state.selection.normalized();
    let font_normal = FontId::proportional(12.5 * zoom);
    let font_bold = FontId::proportional(12.5 * zoom);
    let font_header = FontId::proportional(11.5 * zoom);

    // 1. Paint Cells
    let cell_painter = ui.painter_at(cells_rect);
    let mut text_buf = String::with_capacity(64);
    let sheet = state.wb.active_sheet();

    for &(vr, sy) in &visible_rows_layout {
        let phys_row = sheet.filter.physical_row(vr);
        let is_header_row = filter_enabled && phys_row == Some(header_row);

        for &(c, sx, cw) in &visible_cols {
            let rect = Rect::from_min_size(Pos2::new(sx, sy), Vec2::new(cw, row_h));
            let mut bg = Color32::WHITE;
            let mut fg = EXCEL_CELL_TEXT;
            let mut h_align = HAlign::General;
            let mut is_bold = false;

            if let Some(pr) = phys_row {
                let sid = sheet.get_style_id(pr, c);
                if sid != 0 {
                    let st = state.wb.style_table.get(sid);
                    if let Some(bgc) = st.bg_color {
                        bg = Color32::from_rgb(bgc.r, bgc.g, bgc.b);
                    }
                    if let Some(fgc) = st.font_color {
                        fg = Color32::from_rgb(fgc.r, fgc.g, fgc.b);
                    }
                    h_align = st.h_align;
                    is_bold = st.bold;
                }
            }

            if bg != Color32::WHITE {
                cell_painter.rect_filled(rect, 0.0, bg);
            }

            // Selection highlight
            if vr >= sel_r0 && vr <= sel_r1 && c >= sel_c0 && c <= sel_c1 {
                if !(vr == state.selection.anchor.row && c == state.selection.anchor.col) {
                    cell_painter.rect_filled(rect, 0.0, EXCEL_SELECTION_FILL);
                }
            }

            // Gridlines
            if state.show_gridlines {
                cell_painter.line_segment(
                    [rect.right_top(), rect.right_bottom()],
                    Stroke::new(1.0_f32, EXCEL_GRID_LINE),
                );
                cell_painter.line_segment(
                    [rect.left_bottom(), rect.right_bottom()],
                    Stroke::new(1.0_f32, EXCEL_GRID_LINE),
                );
            }

            // Cell text
            if let Some(pr) = phys_row {
                if c < sheet.col_count() && pr < sheet.row_count {
                    sheet.format_cell_into(
                        pr,
                        c,
                        &state.wb.string_pool,
                        &state.wb.style_table,
                        &mut text_buf,
                    );
                    if !text_buf.is_empty() {
                        let is_num = sheet.columns[c].get_numeric(pr).is_some();
                        let right_pad = if is_header_row { 20.0 } else { 5.0 };
                        let (align, pos) = match h_align {
                            HAlign::Right => (
                                Align2::RIGHT_CENTER,
                                Pos2::new(rect.max.x - right_pad, rect.center().y),
                            ),
                            HAlign::Center => (Align2::CENTER_CENTER, rect.center()),
                            HAlign::Left => (
                                Align2::LEFT_CENTER,
                                Pos2::new(rect.min.x + 5.0, rect.center().y),
                            ),
                            HAlign::General => {
                                if is_num {
                                    (
                                        Align2::RIGHT_CENTER,
                                        Pos2::new(rect.max.x - right_pad, rect.center().y),
                                    )
                                } else {
                                    (
                                        Align2::LEFT_CENTER,
                                        Pos2::new(rect.min.x + 5.0, rect.center().y),
                                    )
                                }
                            }
                        };

                        let clipped = cell_painter.with_clip_rect(rect.shrink2(Vec2::new(2.0, 0.0)));
                        clipped.text(
                            pos,
                            align,
                            &text_buf,
                            if is_bold {
                                font_bold.clone()
                            } else {
                                font_normal.clone()
                            },
                            fg,
                        );
                    }
                }
            }

            // AutoFilter dropdown arrow button on header row!
            if is_header_row {
                let btn_size = (16.0 * zoom).round();
                let btn_rect = Rect::from_min_size(
                    Pos2::new(rect.max.x - btn_size - 2.0, rect.center().y - btn_size * 0.5),
                    Vec2::splat(btn_size),
                );
                let col_filtered = sheet.filter.is_col_filtered(c);
                let btn_bg = if col_filtered {
                    EXCEL_GREEN
                } else {
                    Color32::from_rgb(240, 240, 240)
                };
                let arrow_col = if col_filtered {
                    Color32::WHITE
                } else {
                    Color32::from_rgb(80, 80, 80)
                };
                cell_painter.rect_filled(btn_rect, 2.0, btn_bg);
                cell_painter.rect_stroke(
                    btn_rect,
                    2.0,
                    Stroke::new(1.0_f32, Color32::from_rgb(185, 185, 185)),
                    egui::StrokeKind::Inside,
                );
                cell_painter.text(
                    btn_rect.center(),
                    Align2::CENTER_CENTER,
                    if col_filtered { "⧩" } else { "▾" },
                    FontId::proportional(11.0 * zoom),
                    arrow_col,
                );
            }
        }
    }

    // Frozen row divider line
    if freeze_rows > 0 {
        let fy = cells_rect.min.y + frozen_h;
        cell_painter.line_segment(
            [Pos2::new(cells_rect.min.x, fy), Pos2::new(cells_rect.max.x, fy)],
            Stroke::new(1.5_f32, Color32::from_rgb(120, 120, 120)),
        );
    }

    // 2. Paint Active Selection Green Border + Fill Handle (classic MS Excel look!)
    let sel_min_x = visible_cols
        .iter()
        .find(|(c, _, _)| *c == sel_c0)
        .map(|(_, x, _)| *x);
    let sel_max_x = visible_cols
        .iter()
        .find(|(c, _, _)| *c == sel_c1)
        .map(|(_, x, w)| *x + *w);
    let sel_min_y = visible_rows_layout
        .iter()
        .find(|(r, _)| *r == sel_r0)
        .map(|(_, y)| *y);
    let sel_max_y = visible_rows_layout
        .iter()
        .find(|(r, _)| *r == sel_r1)
        .map(|(_, y)| *y + row_h);

    if let (Some(x0), Some(x1), Some(y0), Some(y1)) = (sel_min_x, sel_max_x, sel_min_y, sel_max_y) {
        let srect = Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
        cell_painter.rect_stroke(
            srect,
            0.0,
            Stroke::new(2.0_f32, EXCEL_GREEN),
            egui::StrokeKind::Inside,
        );
        // Bottom-right fill handle square
        let handle = Rect::from_center_size(srect.right_bottom(), Vec2::splat(6.0));
        cell_painter.rect_filled(handle, 0.0, EXCEL_GREEN);
        cell_painter.rect_stroke(
            handle,
            0.0,
            Stroke::new(1.0_f32, Color32::WHITE),
            egui::StrokeKind::Outside,
        );
    }

    // 3. Paint Column Headers (A, B, C...)
    let col_hdr_rect = Rect::from_min_max(
        Pos2::new(cells_rect.min.x, grid_outer.min.y),
        Pos2::new(grid_outer.max.x, cells_rect.min.y),
    );
    let col_hdr_painter = ui.painter_at(col_hdr_rect);
    col_hdr_painter.rect_filled(col_hdr_rect, 0.0, EXCEL_HEADER_BG);

    for &(c, sx, cw) in &visible_cols {
        let rect = Rect::from_min_size(Pos2::new(sx, grid_outer.min.y), Vec2::new(cw, col_header_h));
        let in_sel = c >= sel_c0 && c <= sel_c1;
        if in_sel {
            col_hdr_painter.rect_filled(rect, 0.0, EXCEL_HEADER_ACTIVE_BG);
            col_hdr_painter.line_segment(
                [rect.left_bottom(), rect.right_bottom()],
                Stroke::new(2.0_f32, EXCEL_GREEN),
            );
        } else {
            col_hdr_painter.line_segment(
                [rect.left_bottom(), rect.right_bottom()],
                Stroke::new(1.0_f32, Color32::from_rgb(198, 198, 198)),
            );
        }
        col_hdr_painter.line_segment(
            [rect.right_top(), rect.right_bottom()],
            Stroke::new(1.0_f32, Color32::from_rgb(198, 198, 198)),
        );
        col_hdr_painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            col_index_to_letters(c),
            font_header.clone(),
            if in_sel {
                EXCEL_GREEN_DARK
            } else {
                EXCEL_HEADER_TEXT
            },
        );
    }

    // 4. Paint Row Headers (1, 2, 3... — blue text when filtered just like MS Excel!)
    let row_hdr_rect = Rect::from_min_max(
        Pos2::new(grid_outer.min.x, cells_rect.min.y),
        Pos2::new(cells_rect.min.x, grid_outer.max.y),
    );
    let row_hdr_painter = ui.painter_at(row_hdr_rect);
    row_hdr_painter.rect_filled(row_hdr_rect, 0.0, EXCEL_HEADER_BG);

    for &(vr, sy) in &visible_rows_layout {
        let rect = Rect::from_min_size(Pos2::new(grid_outer.min.x, sy), Vec2::new(row_header_w, row_h));
        let in_sel = vr >= sel_r0 && vr <= sel_r1;
        if in_sel {
            row_hdr_painter.rect_filled(rect, 0.0, EXCEL_HEADER_ACTIVE_BG);
            row_hdr_painter.line_segment(
                [rect.right_top(), rect.right_bottom()],
                Stroke::new(2.0_f32, EXCEL_GREEN),
            );
        } else {
            row_hdr_painter.line_segment(
                [rect.right_top(), rect.right_bottom()],
                Stroke::new(1.0_f32, Color32::from_rgb(198, 198, 198)),
            );
        }
        row_hdr_painter.line_segment(
            [rect.left_bottom(), rect.right_bottom()],
            Stroke::new(1.0_f32, Color32::from_rgb(198, 198, 198)),
        );

        let phys_num = sheet.filter.physical_row(vr).unwrap_or(vr) + 1;
        let text_col = if has_active_filter && vr > header_row {
            EXCEL_FILTER_ACTIVE_ROW_TEXT
        } else if in_sel {
            EXCEL_GREEN_DARK
        } else {
            EXCEL_HEADER_TEXT
        };
        row_hdr_painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            phys_num.to_string(),
            font_header.clone(),
            text_col,
        );
    }

    // 5. Top-left Select-All Corner Triangle
    let corner_rect = Rect::from_min_size(grid_outer.min, Vec2::new(row_header_w, col_header_h));
    painter.rect_filled(corner_rect, 0.0, EXCEL_HEADER_BG);
    painter.rect_stroke(
        corner_rect,
        0.0,
        Stroke::new(1.0_f32, Color32::from_rgb(198, 198, 198)),
        egui::StrokeKind::Inside,
    );
    let tri = vec![
        Pos2::new(corner_rect.max.x - 4.0, corner_rect.max.y - 4.0),
        Pos2::new(corner_rect.max.x - 14.0, corner_rect.max.y - 4.0),
        Pos2::new(corner_rect.max.x - 4.0, corner_rect.max.y - 14.0),
    ];
    painter.add(egui::Shape::convex_polygon(
        tri,
        Color32::from_rgb(180, 180, 180),
        Stroke::NONE,
    ));

    // 6. Inline Cell Editor overlay when editing
    if state.editing {
        let anchor = state.selection.anchor;
        if let (Some(&(_, sx, cw)), Some(&(_, sy))) = (
            visible_cols.iter().find(|(c, _, _)| *c == anchor.col),
            visible_rows_layout.iter().find(|(r, _)| *r == anchor.row),
        ) {
            let edit_rect = Rect::from_min_size(Pos2::new(sx + 1.0, sy + 1.0), Vec2::new((cw - 2.0).max(80.0), row_h - 2.0));
            egui::Area::new(egui::Id::new("inline_cell_editor"))
                .fixed_pos(edit_rect.min)
                .order(egui::Order::Foreground)
                .show(ui.ctx(), |ui| {
                    let resp = ui.add_sized(
                        edit_rect.size(),
                        egui::TextEdit::singleline(&mut state.edit_buffer)
                            .frame(true)
                            .margin(egui::Margin::symmetric(3, 1)),
                    );
                    resp.request_focus();
                    if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        state.commit_edit();
                        let next_r = (anchor.row + 1).min(vis_rows_total.saturating_sub(1));
                        state.selection.set_single(next_r, anchor.col);
                        state.sync_formula_bar_from_selection();
                    } else if ui.input(|i| i.key_pressed(egui::Key::Tab)) {
                        state.commit_edit();
                        let next_c = (anchor.col + 1).min(col_count.saturating_sub(1));
                        state.selection.set_single(anchor.row, next_c);
                        state.sync_formula_bar_from_selection();
                    } else if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        state.editing = false;
                        state.sync_formula_bar_from_selection();
                    }
                });
        }
    }

    // 7. Right-Click Excel Context Menu
    response.context_menu(|ui| {
        if ui.button("📋 Kopyala (Ctrl+C)").clicked() {
            state.copy_selection_to_clipboard();
            ui.close_menu();
        }
        if ui.button("📥 Yapıştır (Ctrl+V)").clicked() {
            state.paste_from_clipboard();
            ui.close_menu();
        }
        if ui.button("🧹 Hücre İçeriğini Temizle (Del)").clicked() {
            state.clear_selected_cells();
            ui.close_menu();
        }
        ui.separator();
        if ui.button("➕ Üste Satır Ekle").clicked() {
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
            ui.close_menu();
        }
        if ui.button("🗑 Seçili Satır(lar)ı Sil").clicked() {
            state.delete_selected_rows();
            ui.close_menu();
        }
        if state.wb.active_sheet().filter.has_active_rules() {
            ui.separator();
            if ui
                .button(
                    egui::RichText::new("🔥 Filtrelenen TÜM Görünür Satırları Sil")
                        .color(crate::theme::EXCEL_DANGER_RED)
                        .strong(),
                )
                .clicked()
            {
                state.confirm_delete_filtered_open = true;
                ui.close_menu();
            }
            if ui.button("✂ Sadece Filtrelenen Satırları Tut").clicked() {
                state.execute_keep_only_filtered_rows();
                ui.close_menu();
            }
        }
    });

    // 8. Custom Smooth 64-bit Vertical & Horizontal Scrollbars
    draw_vertical_scrollbar(
        ui,
        Rect::from_min_max(
            Pos2::new(grid_outer.max.x, cells_rect.min.y),
            Pos2::new(avail.max.x, grid_outer.max.y),
        ),
        &mut state.scroll_y,
        max_scroll_y,
        cells_rect.height() as f64,
        total_content_h,
    );
    draw_horizontal_scrollbar(
        ui,
        Rect::from_min_max(
            Pos2::new(cells_rect.min.x, grid_outer.max.y),
            Pos2::new(grid_outer.max.x, avail.max.y),
        ),
        &mut state.scroll_x,
        max_scroll_x,
        cells_rect.width() as f64,
        total_content_w,
    );
}

#[allow(clippy::too_many_arguments)]
fn handle_grid_pointer(
    ui: &mut Ui,
    response: &Response,
    state: &mut AppState,
    grid_outer: Rect,
    cells_rect: Rect,
    row_header_w: f32,
    col_header_h: f32,
    row_h: f32,
    zoom: f32,
    filter_enabled: bool,
    header_row: usize,
    visible_cols: &[(usize, f32, f32)],
    visible_rows_layout: &[(usize, f32)],
    vis_rows_total: usize,
    col_count: usize,
) {
    // Handle active column drag resize
    if let Some((col, start_x, start_w)) = state.resizing_col {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        if ui.input(|i| i.pointer.primary_down()) {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                let delta = (pos.x - start_x) / zoom;
                state.wb.active_sheet_mut().set_col_width(col, start_w + delta);
            }
        } else {
            state.resizing_col = None;
        }
        return;
    }

    let hover_pos = ui.input(|i| i.pointer.hover_pos());

    // Detect hover over column resize border in header
    if let Some(pos) = hover_pos {
        if pos.y >= grid_outer.min.y && pos.y <= cells_rect.min.y && pos.x >= cells_rect.min.x {
            for &(c, sx, cw) in visible_cols {
                if (pos.x - (sx + cw)).abs() <= 4.0 {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                    if ui.input(|i| i.pointer.primary_pressed()) {
                        let base_w = state.wb.active_sheet().col_width(c);
                        state.resizing_col = Some((c, pos.x, base_w));
                        return;
                    }
                }
            }
        }
    }

    // Handle click / double-click / drag selection
    if response.clicked() || response.double_clicked() || response.drag_started() {
        let Some(pos) = response.interact_pointer_pos() else {
            return;
        };

        if state.editing {
            state.commit_edit();
        }

        // Top-left corner: Select All
        if pos.x < grid_outer.min.x + row_header_w && pos.y < grid_outer.min.y + col_header_h {
            state.selection.anchor = CellCoord { row: 0, col: 0 };
            state.selection.focus = CellCoord {
                row: vis_rows_total.saturating_sub(1),
                col: col_count.saturating_sub(1),
            };
            state.sync_formula_bar_from_selection();
            return;
        }

        // Column header click: Select entire column
        if pos.y < cells_rect.min.y && pos.x >= cells_rect.min.x {
            if let Some(&(c, _, _)) = visible_cols
                .iter()
                .find(|&&(_, sx, cw)| pos.x >= sx && pos.x < sx + cw)
            {
                state.selection.anchor = CellCoord { row: 0, col: c };
                state.selection.focus = CellCoord {
                    row: vis_rows_total.saturating_sub(1),
                    col: c,
                };
                state.sync_formula_bar_from_selection();
            }
            return;
        }

        // Row header click: Select entire row
        if pos.x < cells_rect.min.x && pos.y >= cells_rect.min.y {
            if let Some(&(vr, _)) = visible_rows_layout
                .iter()
                .find(|&&(_, sy)| pos.y >= sy && pos.y < sy + row_h)
            {
                let shift = ui.input(|i| i.modifiers.shift);
                if shift {
                    state.selection.focus = CellCoord {
                        row: vr,
                        col: col_count.saturating_sub(1),
                    };
                } else {
                    state.selection.anchor = CellCoord { row: vr, col: 0 };
                    state.selection.focus = CellCoord {
                        row: vr,
                        col: col_count.saturating_sub(1),
                    };
                }
                state.sync_formula_bar_from_selection();
            }
            return;
        }

        // Inside cells area
        if cells_rect.contains(pos) {
            let hit_col = visible_cols
                .iter()
                .find(|&&(_, sx, cw)| pos.x >= sx && pos.x < sx + cw)
                .copied();
            let hit_row = visible_rows_layout
                .iter()
                .find(|&&(_, sy)| pos.y >= sy && pos.y < sy + row_h)
                .copied();

            if let (Some((c, sx, cw)), Some((vr, sy))) = (hit_col, hit_row) {
                // Check AutoFilter dropdown button click
                let phys_row = state.wb.active_sheet().filter.physical_row(vr);
                if filter_enabled && phys_row == Some(header_row) {
                    let btn_size = (16.0 * zoom).round();
                    let btn_rect = Rect::from_min_size(
                        Pos2::new(sx + cw - btn_size - 2.0, sy + (row_h - btn_size) * 0.5),
                        Vec2::splat(btn_size + 4.0),
                    );
                    if btn_rect.contains(pos) && response.clicked() {
                        open_filter_popup(state, c, Pos2::new(sx, sy + row_h + 2.0));
                        return;
                    }
                }

                let shift = ui.input(|i| i.modifiers.shift);
                if shift {
                    state.selection.focus = CellCoord { row: vr, col: c };
                    state.stats_dirty = true;
                } else {
                    state.selection.set_single(vr, c);
                    state.sync_formula_bar_from_selection();
                    if response.double_clicked() {
                        state.editing = true;
                    } else if response.drag_started() {
                        state.is_dragging_selection = true;
                    }
                }
            }
        }
    }

    // Continue drag selection
    if state.is_dragging_selection {
        if ui.input(|i| i.pointer.primary_down()) {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                let hit_col = visible_cols
                    .iter()
                    .find(|&&(_, sx, cw)| pos.x >= sx && pos.x < sx + cw)
                    .map(|&(c, _, _)| c);
                let hit_row = visible_rows_layout
                    .iter()
                    .find(|&&(_, sy)| pos.y >= sy && pos.y < sy + row_h)
                    .map(|&(vr, _)| vr);
                if let (Some(c), Some(vr)) = (hit_col, hit_row) {
                    if state.selection.focus != (CellCoord { row: vr, col: c }) {
                        state.selection.focus = CellCoord { row: vr, col: c };
                        state.stats_dirty = true;
                    }
                }
            }
        } else {
            state.is_dragging_selection = false;
        }
    }
}

fn handle_grid_keyboard(
    ui: &mut Ui,
    state: &mut AppState,
    cells_rect: Rect,
    row_h: f32,
    vis_rows_total: usize,
    col_count: usize,
    max_scroll_y: f64,
) {
    if state.editing || state.formula_bar_focused || state.filter_popup.is_some() || state.find_dialog.open {
        return;
    }
    if ui.ctx().wants_keyboard_input() {
        return;
    }

    let (ctrl, shift) = ui.input(|i| (i.modifiers.ctrl || i.modifiers.command, i.modifiers.shift));

    // Global Excel shortcuts
    if ctrl && shift && ui.input(|i| i.key_pressed(egui::Key::L)) {
        let s = state.wb.active_sheet;
        state.wb.toggle_autofilter(s);
        return;
    }
    if ctrl && ui.input(|i| i.key_pressed(egui::Key::O)) {
        state.start_open_file_dialog();
        return;
    }
    if ctrl && ui.input(|i| i.key_pressed(egui::Key::S)) {
        state.save_current_or_prompt(false);
        return;
    }
    if ctrl && ui.input(|i| i.key_pressed(egui::Key::Z)) {
        if state.wb.undo() {
            state.sync_formula_bar_from_selection();
            state.refresh_ram_usage();
            state.status_message = "Geri alındı".to_string();
        }
        return;
    }
    if ctrl && ui.input(|i| i.key_pressed(egui::Key::Y)) {
        if state.wb.redo() {
            state.sync_formula_bar_from_selection();
            state.refresh_ram_usage();
            state.status_message = "Yinelendi".to_string();
        }
        return;
    }
    if ctrl && ui.input(|i| i.key_pressed(egui::Key::C)) {
        state.copy_selection_to_clipboard();
        return;
    }
    if ctrl && ui.input(|i| i.key_pressed(egui::Key::V)) {
        state.paste_from_clipboard();
        return;
    }
    if ctrl && ui.input(|i| i.key_pressed(egui::Key::F)) {
        state.find_dialog.open = true;
        state.find_dialog.replace_mode = false;
        return;
    }
    if ctrl && ui.input(|i| i.key_pressed(egui::Key::H)) {
        state.find_dialog.open = true;
        state.find_dialog.replace_mode = true;
        return;
    }
    if ctrl && ui.input(|i| i.key_pressed(egui::Key::A)) {
        state.selection.anchor = CellCoord { row: 0, col: 0 };
        state.selection.focus = CellCoord {
            row: vis_rows_total.saturating_sub(1),
            col: col_count.saturating_sub(1),
        };
        state.stats_dirty = true;
        return;
    }

    if ui.input(|i| i.key_pressed(egui::Key::F2)) {
        state.editing = true;
        return;
    }
    if ui.input(|i| i.key_pressed(egui::Key::Delete)) {
        state.clear_selected_cells();
        return;
    }

    // Navigation keys
    let mut moved = false;
    let cur = if shift {
        state.selection.focus
    } else {
        state.selection.anchor
    };
    let mut next = cur;

    let page_rows = (cells_rect.height() / row_h).floor().max(1.0) as usize;

    if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
        next.row = if ctrl {
            vis_rows_total.saturating_sub(1)
        } else {
            (cur.row + 1).min(vis_rows_total.saturating_sub(1))
        };
        moved = true;
    } else if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
        next.row = if ctrl { 0 } else { cur.row.saturating_sub(1) };
        moved = true;
    } else if ui.input(|i| i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::Tab)) {
        next.col = if ctrl {
            col_count.saturating_sub(1)
        } else {
            (cur.col + 1).min(col_count.saturating_sub(1))
        };
        moved = true;
    } else if ui.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
        next.col = if ctrl { 0 } else { cur.col.saturating_sub(1) };
        moved = true;
    } else if ui.input(|i| i.key_pressed(egui::Key::PageDown)) {
        next.row = (cur.row + page_rows).min(vis_rows_total.saturating_sub(1));
        moved = true;
    } else if ui.input(|i| i.key_pressed(egui::Key::PageUp)) {
        next.row = cur.row.saturating_sub(page_rows);
        moved = true;
    } else if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        next.row = (cur.row + 1).min(vis_rows_total.saturating_sub(1));
        moved = true;
    }

    if moved {
        if shift {
            state.selection.focus = next;
            state.stats_dirty = true;
        } else {
            state.selection.set_single(next.row, next.col);
            state.sync_formula_bar_from_selection();
        }
        // Keep active row in viewport
        let target_y = next.row as f64 * row_h as f64;
        let view_h = cells_rect.height() as f64;
        if target_y < state.scroll_y {
            state.scroll_y = target_y.clamp(0.0, max_scroll_y);
        } else if target_y + row_h as f64 > state.scroll_y + view_h {
            state.scroll_y = (target_y + row_h as f64 - view_h).clamp(0.0, max_scroll_y);
        }
        return;
    }

    // Typing any printable character directly starts editing the active cell (exact MS Excel behavior!)
    let typed_text: Option<String> = ui.input(|i| {
        for ev in &i.events {
            if let egui::Event::Text(t) = ev {
                if !t.is_empty() && !t.chars().all(|c| c.is_control()) {
                    return Some(t.clone());
                }
            }
        }
        None
    });
    if let Some(txt) = typed_text {
        state.edit_buffer = txt;
        state.editing = true;
    }
}

fn draw_vertical_scrollbar(
    ui: &mut Ui,
    track: Rect,
    scroll_y: &mut f64,
    max_scroll: f64,
    viewport_h: f64,
    content_h: f64,
) {
    let resp = ui.allocate_rect(track, Sense::click_and_drag());
    let painter = ui.painter();
    painter.rect_filled(track, 0.0, Color32::from_rgb(240, 240, 240));
    if max_scroll <= 0.0 || content_h <= 0.0 {
        return;
    }
    let ratio = (viewport_h / content_h).clamp(0.04, 1.0);
    let thumb_h = (track.height() as f64 * ratio).max(28.0) as f32;
    let travel = (track.height() - thumb_h).max(1.0);
    let frac = (*scroll_y / max_scroll).clamp(0.0, 1.0) as f32;
    let thumb = Rect::from_min_size(
        Pos2::new(track.min.x + 2.0, track.min.y + frac * travel),
        Vec2::new(track.width() - 4.0, thumb_h),
    );

    let hovered = resp.hovered() || resp.dragged();
    painter.rect_filled(
        thumb,
        3.0,
        if hovered {
            Color32::from_rgb(145, 145, 145)
        } else {
            Color32::from_rgb(190, 190, 190)
        },
    );

    if resp.dragged() {
        let dy = resp.drag_delta().y as f64;
        *scroll_y = (*scroll_y + (dy / travel as f64) * max_scroll).clamp(0.0, max_scroll);
    } else if resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let f = ((pos.y - track.min.y - thumb_h * 0.5) / travel).clamp(0.0, 1.0) as f64;
            *scroll_y = f * max_scroll;
        }
    }
}

fn draw_horizontal_scrollbar(
    ui: &mut Ui,
    track: Rect,
    scroll_x: &mut f64,
    max_scroll: f64,
    viewport_w: f64,
    content_w: f64,
) {
    let resp = ui.allocate_rect(track, Sense::click_and_drag());
    let painter = ui.painter();
    painter.rect_filled(track, 0.0, Color32::from_rgb(240, 240, 240));
    if max_scroll <= 0.0 || content_w <= 0.0 {
        return;
    }
    let ratio = (viewport_w / content_w).clamp(0.05, 1.0);
    let thumb_w = (track.width() as f64 * ratio).max(28.0) as f32;
    let travel = (track.width() - thumb_w).max(1.0);
    let frac = (*scroll_x / max_scroll).clamp(0.0, 1.0) as f32;
    let thumb = Rect::from_min_size(
        Pos2::new(track.min.x + frac * travel, track.min.y + 2.0),
        Vec2::new(thumb_w, track.height() - 4.0),
    );

    let hovered = resp.hovered() || resp.dragged();
    painter.rect_filled(
        thumb,
        3.0,
        if hovered {
            Color32::from_rgb(145, 145, 145)
        } else {
            Color32::from_rgb(190, 190, 190)
        },
    );

    if resp.dragged() {
        let dx = resp.drag_delta().x as f64;
        *scroll_x = (*scroll_x + (dx / travel as f64) * max_scroll).clamp(0.0, max_scroll);
    } else if resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let f = ((pos.x - track.min.x - thumb_w * 0.5) / travel).clamp(0.0, 1.0) as f64;
            *scroll_x = f * max_scroll;
        }
    }
}
