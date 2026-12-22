use ahash::{AHashMap, AHashSet};
use rayon::prelude::*;
use std::collections::BTreeMap;

use crate::bitmask::BitMask;
use crate::column::ColumnData;
use crate::string_pool::StringPool;
use crate::style::{RleStyleColumn, StyleTable};

#[derive(Clone, Debug, PartialEq)]
pub enum FilterCondition {
    Equals(String),
    NotEquals(String),
    Contains(String),
    NotContains(String),
    StartsWith(String),
    EndsWith(String),
    GreaterThan(f64),
    GreaterOrEqual(f64),
    LessThan(f64),
    LessOrEqual(f64),
    Between(f64, f64),
    IsBlank,
    IsNotBlank,
}

#[derive(Clone, Debug, Default)]
pub struct ColumnFilterRule {
    /// If `Some`, only rows matching these formatted values (or blanks if `include_blanks`) pass.
    pub allowed_values: Option<AHashSet<String>>,
    pub include_blanks: bool,
    /// Optional Excel text/number condition filter.
    pub condition: Option<FilterCondition>,
}

impl ColumnFilterRule {
    pub fn is_active(&self) -> bool {
        self.allowed_values.is_some() || self.condition.is_some()
    }
}

/// AutoFilter state for a sheet.
/// Visibility uses a 1-bit mask (125 KB per 1M rows) plus a dense `visible_rows` index for O(1) grid rendering.
#[derive(Clone, Debug)]
pub struct SheetFilter {
    pub enabled: bool,
    pub header_row: usize,
    pub rules: BTreeMap<usize, ColumnFilterRule>,
    /// Sorted list of visible physical row indices (always includes `0..=header_row`).
    pub visible_rows: Vec<u32>,
    /// Bitmask over `0..row_count` indicating visible rows.
    pub visible_mask: BitMask,
}

impl Default for SheetFilter {
    fn default() -> Self {
        Self {
            enabled: false,
            header_row: 0,
            rules: BTreeMap::new(),
            visible_rows: Vec::new(),
            visible_mask: BitMask::new(),
        }
    }
}

impl SheetFilter {
    pub fn has_active_rules(&self) -> bool {
        self.enabled && self.rules.values().any(|r| r.is_active())
    }

    pub fn is_col_filtered(&self, col: usize) -> bool {
        self.enabled
            && self
                .rules
                .get(&col)
                .map(|r| r.is_active())
                .unwrap_or(false)
    }

    pub fn visible_row_count(&self, total_rows: usize) -> usize {
        if self.has_active_rules() {
            self.visible_rows.len()
        } else {
            total_rows
        }
    }

    /// Maps a visual row index (0..visible_count) to physical row index in `ColumnData`.
    #[inline]
    pub fn physical_row(&self, visual_row: usize) -> Option<usize> {
        if self.has_active_rules() {
            self.visible_rows.get(visual_row).map(|&r| r as usize)
        } else {
            Some(visual_row)
        }
    }

    /// Recomputes `visible_mask` and `visible_rows` in parallel across active column rules.
    pub fn recompute(
        &mut self,
        row_count: usize,
        columns: &[ColumnData],
        styles: &[RleStyleColumn],
        pool: &StringPool,
        style_table: &StyleTable,
    ) {
        if !self.has_active_rules() || row_count == 0 {
            self.visible_rows.clear();
            self.visible_mask = BitMask::new();
            return;
        }

        let header = self.header_row.min(row_count.saturating_sub(1));
        let data_start = header + 1;
        let data_len = row_count.saturating_sub(data_start);

        // Pre-resolve fast-path text IDs per column rule so filtering 1M rows runs in milliseconds!
        let active_rules: Vec<(usize, &ColumnFilterRule, Option<AHashSet<u32>>)> = self
            .rules
            .iter()
            .filter(|(_, r)| r.is_active())
            .map(|(&col, rule)| {
                let fast_ids = if let (Some(allowed), Some(ColumnData::Text { .. })) =
                    (&rule.allowed_values, columns.get(col))
                {
                    let mut set = AHashSet::with_capacity(allowed.len());
                    for s in allowed {
                        if let Some(id) = pool.lookup(s) {
                            set.insert(id);
                        }
                    }
                    Some(set)
                } else {
                    None
                };
                (col, rule, fast_ids)
            })
            .collect();

        // Parallel chunk evaluation
        const CHUNK: usize = 32_768;
        let num_chunks = (data_len + CHUNK - 1) / CHUNK;
        let chunk_matches: Vec<Vec<u32>> = (0..num_chunks)
            .into_par_iter()
            .map(|chunk_idx| {
                let start = data_start + chunk_idx * CHUNK;
                let end = (start + CHUNK).min(row_count);
                let mut local = Vec::new();
                let mut scratch = String::with_capacity(64);
                for row in start..end {
                    let mut pass = true;
                    for &(col, rule, ref fast_ids) in &active_rules {
                        let col_data = columns.get(col);
                        let col_style = styles.get(col);
                        if !eval_cell_rule(
                            row,
                            col_data,
                            col_style,
                            pool,
                            style_table,
                            rule,
                            fast_ids.as_ref(),
                            &mut scratch,
                        ) {
                            pass = false;
                            break;
                        }
                    }
                    if pass {
                        local.push(row as u32);
                    }
                }
                local
            })
            .collect();

        let total_visible = (header + 1) + chunk_matches.iter().map(|v| v.len()).sum::<usize>();
        let mut visible_rows = Vec::with_capacity(total_visible);
        let mut visible_mask = BitMask::new_all_false(row_count);

        for r in 0..=header {
            visible_rows.push(r as u32);
            visible_mask.set(r, true);
        }
        for chunk in chunk_matches {
            for r in chunk {
                visible_rows.push(r);
                visible_mask.set(r as usize, true);
            }
        }

        self.visible_rows = visible_rows;
        self.visible_mask = visible_mask;
    }

    pub fn clear_all_rules(&mut self) {
        self.rules.clear();
        self.visible_rows.clear();
        self.visible_mask = BitMask::new();
    }
}

#[allow(clippy::too_many_arguments)]
fn eval_cell_rule(
    row: usize,
    col_data: Option<&ColumnData>,
    col_style: Option<&RleStyleColumn>,
    pool: &StringPool,
    style_table: &StyleTable,
    rule: &ColumnFilterRule,
    fast_text_ids: Option<&AHashSet<u32>>,
    scratch: &mut String,
) -> bool {
    let is_empty = col_data.map(|c| c.is_cell_empty(row)).unwrap_or(true);

    // 1. Value-set check
    if let Some(allowed) = &rule.allowed_values {
        if is_empty {
            if !rule.include_blanks {
                return false;
            }
        } else if let (Some(ids), Some(ColumnData::Text { ids: col_ids, .. })) =
            (fast_text_ids, col_data)
        {
            if !ids.contains(&col_ids[row]) {
                return false;
            }
        } else {
            let sid = col_style.map(|s| s.get(row)).unwrap_or(0);
            let style = if sid != 0 {
                Some(style_table.get(sid))
            } else {
                None
            };
            col_data.unwrap().format_into(row, pool, style, scratch);
            if !allowed.contains(scratch.as_str()) {
                return false;
            }
        }
    }

    // 2. Condition check
    if let Some(cond) = &rule.condition {
        match cond {
            FilterCondition::IsBlank => return is_empty,
            FilterCondition::IsNotBlank => return !is_empty,
            FilterCondition::GreaterThan(v) => {
                return col_data
                    .and_then(|c| c.get_numeric(row))
                    .map(|x| x > *v)
                    .unwrap_or(false);
            }
            FilterCondition::GreaterOrEqual(v) => {
                return col_data
                    .and_then(|c| c.get_numeric(row))
                    .map(|x| x >= *v)
                    .unwrap_or(false);
            }
            FilterCondition::LessThan(v) => {
                return col_data
                    .and_then(|c| c.get_numeric(row))
                    .map(|x| x < *v)
                    .unwrap_or(false);
            }
            FilterCondition::LessOrEqual(v) => {
                return col_data
                    .and_then(|c| c.get_numeric(row))
                    .map(|x| x <= *v)
                    .unwrap_or(false);
            }
            FilterCondition::Between(lo, hi) => {
                return col_data
                    .and_then(|c| c.get_numeric(row))
                    .map(|x| x >= *lo && x <= *hi)
                    .unwrap_or(false);
            }
            _ => {
                if is_empty {
                    return matches!(
                        cond,
                        FilterCondition::NotEquals(_) | FilterCondition::NotContains(_)
                    );
                }
                let sid = col_style.map(|s| s.get(row)).unwrap_or(0);
                let style = if sid != 0 {
                    Some(style_table.get(sid))
                } else {
                    None
                };
                col_data.unwrap().format_into(row, pool, style, scratch);
                let cell_low = scratch.to_lowercase();
                return match cond {
                    FilterCondition::Equals(t) => cell_low == t.to_lowercase(),
                    FilterCondition::NotEquals(t) => cell_low != t.to_lowercase(),
                    FilterCondition::Contains(t) => cell_low.contains(&t.to_lowercase()),
                    FilterCondition::NotContains(t) => !cell_low.contains(&t.to_lowercase()),
                    FilterCondition::StartsWith(t) => cell_low.starts_with(&t.to_lowercase()),
                    FilterCondition::EndsWith(t) => cell_low.ends_with(&t.to_lowercase()),
                    _ => true,
                };
            }
        }
    }

    true
}

/// Unique value summary for rendering Excel's AutoFilter dropdown checklist smoothly even on 1M rows.
#[derive(Clone, Debug)]
pub struct UniqueColumnValues {
    pub items: Vec<(String, usize)>,
    pub blank_count: usize,
    pub total_unique: usize,
    pub truncated: bool,
}

/// Extracts unique values from a column (fast path on `StringPool` IDs for text columns).
pub fn extract_unique_values(
    col: Option<&ColumnData>,
    col_style: Option<&RleStyleColumn>,
    row_start: usize,
    row_count: usize,
    pool: &StringPool,
    style_table: &StyleTable,
    max_items: usize,
) -> UniqueColumnValues {
    let Some(col_data) = col else {
        return UniqueColumnValues {
            items: Vec::new(),
            blank_count: row_count.saturating_sub(row_start),
            total_unique: 0,
            truncated: false,
        };
    };

    let mut blank_count = 0usize;

    // Fast path for interned text columns: hash u32 IDs instead of cloning Strings!
    if let ColumnData::Text { ids, valid } = col_data {
        let mut counts: AHashMap<u32, usize> = AHashMap::new();
        for row in row_start..row_count {
            if row >= ids.len() || !valid.get(row) {
                blank_count += 1;
            } else {
                *counts.entry(ids[row]).or_insert(0) += 1;
            }
        }
        let total_unique = counts.len();
        let mut items: Vec<(String, usize)> = counts
            .into_iter()
            .take(max_items)
            .map(|(id, c)| (pool.get(id).to_string(), c))
            .collect();
        items.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
        return UniqueColumnValues {
            items,
            blank_count,
            total_unique,
            truncated: total_unique > max_items,
        };
    }

    // General path for numeric / date / bool / mixed columns
    let mut counts: AHashMap<String, usize> = AHashMap::new();
    let mut scratch = String::with_capacity(64);
    for row in row_start..row_count {
        if col_data.is_cell_empty(row) {
            blank_count += 1;
        } else {
            let sid = col_style.map(|s| s.get(row)).unwrap_or(0);
            let style = if sid != 0 {
                Some(style_table.get(sid))
            } else {
                None
            };
            col_data.format_into(row, pool, style, &mut scratch);
            if let Some(c) = counts.get_mut(scratch.as_str()) {
                *c += 1;
            } else if counts.len() < max_items + 1 {
                counts.insert(scratch.clone(), 1);
            }
        }
    }

    let truncated = counts.len() > max_items;
    let total_unique = counts.len();
    let mut items: Vec<(String, usize)> = counts.into_iter().take(max_items).collect();
    items.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    UniqueColumnValues {
        items,
        blank_count,
        total_unique,
        truncated,
    }
}
