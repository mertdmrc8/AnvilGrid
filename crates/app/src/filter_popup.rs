//! AnvilGrid AutoFilter açılır penceresi (Obsidian / Alabaster Bento tema uyumlu, sıfır emoji).

use egui::{Color32, CornerRadius, Frame, Margin, RichText, Stroke};

use anvilgrid_core::{col_index_to_letters, AHashSet, ColumnFilterRule, FilterCondition};

use crate::state::{AppState, ConditionKind, FilterPopupState};
use crate::theme::{bold_font, fluent_primary_btn, fluent_secondary_btn, regular_font};

const MAX_CHECKLIST_ITEMS: usize = 5_000;

pub fn open_filter_popup(state: &mut AppState, col: usize, anchor_pos: egui::Pos2) {
    let s_idx = state.wb.active_sheet;
    let unique = state
        .wb
        .unique_values_for_column(s_idx, col, MAX_CHECKLIST_ITEMS);

    let existing = state.wb.sheets[s_idx].filter.rules.get(&col).cloned();
    let mut selected_values = AHashSet::with_capacity(unique.items.len());
    let mut include_blanks = true;
    let mut all_selected = true;
    let mut cond_kind = ConditionKind::None;
    let mut cond_val1 = String::new();
    let mut cond_val2 = String::new();

    if let Some(rule) = existing {
        if let Some(allowed) = rule.allowed_values {
            selected_values = allowed;
            include_blanks = rule.include_blanks;
            all_selected = false;
        } else {
            for (v, _) in &unique.items {
                selected_values.insert(v.clone());
            }
        }
        if let Some(cond) = rule.condition {
            match cond {
                FilterCondition::Equals(s) => {
                    cond_kind = ConditionKind::Equals;
                    cond_val1 = s;
                }
                FilterCondition::NotEquals(s) => {
                    cond_kind = ConditionKind::NotEquals;
                    cond_val1 = s;
                }
                FilterCondition::Contains(s) => {
                    cond_kind = ConditionKind::Contains;
                    cond_val1 = s;
                }
                FilterCondition::NotContains(s) => {
                    cond_kind = ConditionKind::NotContains;
                    cond_val1 = s;
                }
                FilterCondition::StartsWith(s) => {
                    cond_kind = ConditionKind::StartsWith;
                    cond_val1 = s;
                }
                FilterCondition::EndsWith(s) => {
                    cond_kind = ConditionKind::EndsWith;
                    cond_val1 = s;
                }
                FilterCondition::GreaterThan(v) => {
                    cond_kind = ConditionKind::GreaterThan;
                    cond_val1 = v.to_string();
                }
                FilterCondition::GreaterOrEqual(v) => {
                    cond_kind = ConditionKind::GreaterOrEqual;
                    cond_val1 = v.to_string();
                }
                FilterCondition::LessThan(v) => {
                    cond_kind = ConditionKind::LessThan;
                    cond_val1 = v.to_string();
                }
                FilterCondition::LessOrEqual(v) => {
                    cond_kind = ConditionKind::LessOrEqual;
                    cond_val1 = v.to_string();
                }
                FilterCondition::Between(a, b) => {
                    cond_kind = ConditionKind::Between;
                    cond_val1 = a.to_string();
                    cond_val2 = b.to_string();
                }
                FilterCondition::AboveAverage => cond_kind = ConditionKind::AboveAverage,
                FilterCondition::BelowAverage => cond_kind = ConditionKind::BelowAverage,
                FilterCondition::IsBlank => cond_kind = ConditionKind::IsBlank,
                FilterCondition::IsNotBlank => cond_kind = ConditionKind::IsNotBlank,
            }
        }
    } else {
        for (v, _) in &unique.items {
            selected_values.insert(v.clone());
        }
    }

    state.context_menu = None;
    state.active_ribbon_popup = None;
    state.filter_popup = Some(FilterPopupState {
        col,
        anchor_pos,
        unique,
        search_query: String::new(),
        add_to_existing: false,
        selected_values,
        include_blanks,
        all_selected,
        cond_kind,
        cond_val1,
        cond_val2,
    });
}

pub fn draw_filter_popup(ctx: &egui::Context, state: &mut AppState) {
    let Some(mut popup) = state.filter_popup.take() else {
        return;
    };

    let pal = state.palette();
    let col = popup.col;
    let col_letter = col_index_to_letters(col);
    let mut keep_open = true;
    let mut apply_now = false;
    let mut clear_col_filter = false;
    let mut sort_req: Option<bool> = None;

    let screen = ctx.screen_rect();
    let popup_w = 316.0;
    let x = popup.anchor_pos.x.min(screen.right() - popup_w - 12.0).max(8.0);
    let y = popup.anchor_pos.y.min(screen.bottom() - 470.0).max(40.0);

    egui::Area::new(egui::Id::new("excel_autofilter_popup"))
        .fixed_pos(egui::pos2(x.round(), y.round()))
        .constrain_to(screen.shrink(6.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            Frame::new()
                .fill(pal.ribbon_card_bg)
                .stroke(Stroke::new(1.0_f32, pal.ribbon_border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(10))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 6],
                    blur: 18,
                    spread: 0,
                    color: Color32::from_black_alpha(if pal.dark { 140 } else { 36 }),
                })
                .show(ui, |ui| {
                    ui.set_width(popup_w - 20.0);

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("Sütun {} Filtresi", col_letter))
                                .font(bold_font(13.0))
                                .color(pal.excel_green_bright),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Kapat").clicked() {
                                keep_open = false;
                            }
                        });
                    });
                    ui.separator();

                    if ui
                        .add(
                            egui::Button::new("A'dan Z'ye / Küçükten Büyüğe Sırala")
                                .min_size(egui::vec2(ui.available_width(), 24.0)),
                        )
                        .clicked()
                    {
                        sort_req = Some(true);
                        keep_open = false;
                    }
                    if ui
                        .add(
                            egui::Button::new("Z'den A'ya / Büyükten Küçüğe Sırala")
                                .min_size(egui::vec2(ui.available_width(), 24.0)),
                        )
                        .clicked()
                    {
                        sort_req = Some(false);
                        keep_open = false;
                    }
                    if ui
                        .add(
                            egui::Button::new(format!("'{}' Sütunu Filtresini Temizle", col_letter))
                                .min_size(egui::vec2(ui.available_width(), 24.0)),
                        )
                        .clicked()
                    {
                        clear_col_filter = true;
                        keep_open = false;
                    }

                    ui.separator();

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Koşul:").font(bold_font(12.0)));
                        egui::ComboBox::from_id_salt("filter_cond_combo")
                            .selected_text(cond_label(popup.cond_kind))
                            .width(205.0)
                            .show_ui(ui, |ui| {
                                for kind in ALL_CONDS {
                                    ui.selectable_value(&mut popup.cond_kind, kind, cond_label(kind));
                                }
                            });
                    });

                    if !matches!(
                        popup.cond_kind,
                        ConditionKind::None
                            | ConditionKind::IsBlank
                            | ConditionKind::IsNotBlank
                            | ConditionKind::AboveAverage
                            | ConditionKind::BelowAverage
                    ) {
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut popup.cond_val1)
                                    .hint_text("Değer girin...")
                                    .desired_width(if popup.cond_kind == ConditionKind::Between {
                                        122.0
                                    } else {
                                        268.0
                                    }),
                            );
                            if popup.cond_kind == ConditionKind::Between {
                                ui.label("-");
                                ui.add(
                                    egui::TextEdit::singleline(&mut popup.cond_val2)
                                        .hint_text("Üst değer...")
                                        .desired_width(122.0),
                                );
                            }
                        });
                    }

                    ui.separator();

                    ui.add(
                        egui::TextEdit::singleline(&mut popup.search_query)
                            .hint_text("Değerlerde ara...")
                            .desired_width(ui.available_width()),
                    );
                    if !popup.search_query.is_empty() {
                        ui.checkbox(
                            &mut popup.add_to_existing,
                            "Geçerli seçimi mevcut filtreye ekle",
                        );
                    }

                    let query_low = anvilgrid_core::lower_tr_str(&popup.search_query);
                    let filtered_indices: Vec<usize> = popup
                        .unique
                        .items
                        .iter()
                        .enumerate()
                        .filter(|(_, (val, _))| {
                            query_low.is_empty()
                                || anvilgrid_core::lower_tr_str(val).contains(&query_low)
                        })
                        .map(|(i, _)| i)
                        .collect();

                    ui.horizontal(|ui| {
                        let all_checked = filtered_indices
                            .iter()
                            .all(|&i| popup.selected_values.contains(&popup.unique.items[i].0))
                            && (!query_low.is_empty()
                                || popup.unique.blank_count == 0
                                || popup.include_blanks);
                        let mut chk = all_checked;
                        if ui.checkbox(&mut chk, "(Tümünü Seç)").changed() {
                            if chk {
                                for &i in &filtered_indices {
                                    popup.selected_values.insert(popup.unique.items[i].0.clone());
                                }
                                if query_low.is_empty() {
                                    popup.include_blanks = true;
                                }
                                popup.all_selected = query_low.is_empty();
                            } else {
                                for &i in &filtered_indices {
                                    popup.selected_values.remove(&popup.unique.items[i].0);
                                }
                                if query_low.is_empty() {
                                    popup.include_blanks = false;
                                }
                                popup.all_selected = false;
                            }
                        }
                        if popup.unique.truncated {
                            ui.label(
                                RichText::new(format!("(İlk {} / {})", MAX_CHECKLIST_ITEMS, popup.unique.total_unique))
                                    .font(regular_font(11.0))
                                    .color(pal.text_muted),
                            );
                        }
                    });

                    Frame::new()
                        .fill(pal.input_bg)
                        .stroke(Stroke::new(1.0_f32, pal.input_border))
                        .inner_margin(Margin::same(4))
                        .show(ui, |ui| {
                            let row_h = 20.0;
                            let extra_blank =
                                usize::from(popup.unique.blank_count > 0 && query_low.is_empty());
                            let total_rows = filtered_indices.len() + extra_blank;

                            egui::ScrollArea::vertical()
                                .max_height(190.0)
                                .auto_shrink([false, false])
                                .show_rows(ui, row_h, total_rows, |ui, range| {
                                    for idx in range {
                                        if extra_blank == 1 && idx == filtered_indices.len() {
                                            if ui
                                                .checkbox(
                                                    &mut popup.include_blanks,
                                                    format!("(Boş olanlar)  [{}]", popup.unique.blank_count),
                                                )
                                                .changed()
                                            {
                                                popup.all_selected = false;
                                            }
                                        } else if let Some(&item_idx) = filtered_indices.get(idx) {
                                            let (ref val, count) = popup.unique.items[item_idx];
                                            let mut checked = popup.selected_values.contains(val);
                                            let label = if val.chars().count() > 28 {
                                                let cut: String = val.chars().take(28).collect();
                                                format!("{}...  [{}]", cut, count)
                                            } else {
                                                format!("{}  [{}]", val, count)
                                            };
                                            if ui.checkbox(&mut checked, label).changed() {
                                                if checked {
                                                    popup.selected_values.insert(val.clone());
                                                } else {
                                                    popup.selected_values.remove(val);
                                                }
                                                popup.all_selected = false;
                                            }
                                        }
                                    }
                                });
                        });

                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if fluent_secondary_btn(ui, &pal, "İptal").clicked() {
                                keep_open = false;
                            }
                            ui.add_space(4.0);
                            if fluent_primary_btn(ui, &pal, "Tamam").clicked() {
                                apply_now = true;
                                keep_open = false;
                            }
                        });
                    });
                });
        });

    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        keep_open = false;
    }

    let s_idx = state.wb.active_sheet;
    if let Some(asc) = sort_req {
        let t0 = std::time::Instant::now();
        state.sort_active_sheet(&[(col, asc)], None);
        if state.bg_progress.is_none() {
            state.status_message = format!(
                "Sütun {} sıralandı ({} ms)",
                col_letter,
                t0.elapsed().as_millis()
            );
        }
    } else if clear_col_filter {
        state.wb.set_column_filter(s_idx, col, None);
        anvilgrid_formula::FormulaEngine::recalculate_subtotals(&mut state.wb, s_idx);
        state.scroll_y = 0.0;
        state.stats_dirty = true;
        state.sync_formula_bar_from_selection();
        state.status_message = format!("Sütun {} filtresi temizlendi", col_letter);
    } else if apply_now {
        let t0 = std::time::Instant::now();
        let all_vals_checked = popup
            .unique
            .items
            .iter()
            .all(|(v, _)| popup.selected_values.contains(v))
            && (popup.unique.blank_count == 0 || popup.include_blanks);

        let allowed_values = if all_vals_checked && popup.search_query.is_empty() {
            None
        } else if !popup.search_query.is_empty() {
            let q = anvilgrid_core::lower_tr_str(&popup.search_query);
            let mut set: AHashSet<String> = if popup.add_to_existing {
                state.wb.sheets[s_idx]
                    .filter
                    .rules
                    .get(&col)
                    .and_then(|r| r.allowed_values.clone())
                    .unwrap_or_default()
            } else {
                AHashSet::new()
            };
            for (v, _) in &popup.unique.items {
                if anvilgrid_core::lower_tr_str(v).contains(&q) && popup.selected_values.contains(v)
                {
                    set.insert(v.clone());
                }
            }
            Some(set)
        } else {
            Some(popup.selected_values.clone())
        };

        let condition = build_condition(popup.cond_kind, &popup.cond_val1, &popup.cond_val2);

        let rule = ColumnFilterRule {
            allowed_values,
            include_blanks: popup.include_blanks && popup.search_query.is_empty(),
            condition,
        };

        if rule.is_active() {
            state.wb.set_column_filter(s_idx, col, Some(rule));
        } else {
            state.wb.set_column_filter(s_idx, col, None);
        }
        anvilgrid_formula::FormulaEngine::recalculate_subtotals(&mut state.wb, s_idx);
        state.scroll_y = 0.0;
        state.selection.set_single(0, col);
        state.stats_dirty = true;
        state.sync_formula_bar_from_selection();

        let sheet = state.wb.active_sheet();
        if sheet.filter.has_active_rules() {
            let found = sheet
                .filter
                .visible_rows
                .len()
                .saturating_sub(sheet.filter.header_row + 1);
            let total = sheet.row_count.saturating_sub(sheet.filter.header_row + 1);
            state.status_message = format!(
                "{} kayıttan {} tanesi bulundu ({} ms)",
                total,
                found,
                t0.elapsed().as_millis()
            );
        } else {
            state.status_message = "Filtre uygulandı (tüm satırlar görünür)".to_string();
        }
    }

    if keep_open && !ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.filter_popup = Some(popup);
    }
}

const ALL_CONDS: [ConditionKind; 16] = [
    ConditionKind::None,
    ConditionKind::Equals,
    ConditionKind::NotEquals,
    ConditionKind::Contains,
    ConditionKind::NotContains,
    ConditionKind::StartsWith,
    ConditionKind::EndsWith,
    ConditionKind::GreaterThan,
    ConditionKind::GreaterOrEqual,
    ConditionKind::LessThan,
    ConditionKind::LessOrEqual,
    ConditionKind::Between,
    ConditionKind::AboveAverage,
    ConditionKind::BelowAverage,
    ConditionKind::IsBlank,
    ConditionKind::IsNotBlank,
];

fn cond_label(k: ConditionKind) -> &'static str {
    match k {
        ConditionKind::None => "(Koşul Yok)",
        ConditionKind::Equals => "Eşittir",
        ConditionKind::NotEquals => "Eşit Değildir",
        ConditionKind::Contains => "İçerir",
        ConditionKind::NotContains => "İçermez",
        ConditionKind::StartsWith => "İle Başlar",
        ConditionKind::EndsWith => "İle Biter",
        ConditionKind::GreaterThan => "Büyüktür (>)",
        ConditionKind::GreaterOrEqual => "Büyük veya Eşittir (>=)",
        ConditionKind::LessThan => "Küçüktür (<)",
        ConditionKind::LessOrEqual => "Küçük veya Eşittir (<=)",
        ConditionKind::Between => "Arasında",
        ConditionKind::AboveAverage => "Ortalamanın Üstünde",
        ConditionKind::BelowAverage => "Ortalamanın Altında",
        ConditionKind::IsBlank => "Boş Olanlar",
        ConditionKind::IsNotBlank => "Boş Olmayanlar",
    }
}

fn build_condition(kind: ConditionKind, v1: &str, v2: &str) -> Option<FilterCondition> {
    let parse_num = |s: &str| -> Option<f64> {
        crate::state::parse_text_stored_number(s).or_else(|| {
            s.trim()
                .replace(',', ".")
                .parse::<f64>()
                .ok()
                .filter(|x| x.is_finite())
        })
    };
    match kind {
        ConditionKind::None => None,
        ConditionKind::Equals => Some(FilterCondition::Equals(v1.to_string())),
        ConditionKind::NotEquals => Some(FilterCondition::NotEquals(v1.to_string())),
        ConditionKind::Contains => Some(FilterCondition::Contains(v1.to_string())),
        ConditionKind::NotContains => Some(FilterCondition::NotContains(v1.to_string())),
        ConditionKind::StartsWith => Some(FilterCondition::StartsWith(v1.to_string())),
        ConditionKind::EndsWith => Some(FilterCondition::EndsWith(v1.to_string())),
        ConditionKind::GreaterThan => parse_num(v1).map(FilterCondition::GreaterThan),
        ConditionKind::GreaterOrEqual => parse_num(v1).map(FilterCondition::GreaterOrEqual),
        ConditionKind::LessThan => parse_num(v1).map(FilterCondition::LessThan),
        ConditionKind::LessOrEqual => parse_num(v1).map(FilterCondition::LessOrEqual),
        ConditionKind::Between => Some(FilterCondition::Between(parse_num(v1)?, parse_num(v2)?)),
        ConditionKind::AboveAverage => Some(FilterCondition::AboveAverage),
        ConditionKind::BelowAverage => Some(FilterCondition::BelowAverage),
        ConditionKind::IsBlank => Some(FilterCondition::IsBlank),
        ConditionKind::IsNotBlank => Some(FilterCondition::IsNotBlank),
    }
}
