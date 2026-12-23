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
    AboveAverage,
    BelowAverage,
    IsBlank,
    IsNotBlank,
}

#[derive(Clone, Debug, Default)]
pub struct ColumnFilterRule {
    /// `Some` ise yalnızca bu biçimlendirilmiş değerler (ve `include_blanks` ise boşlar) geçer.
    pub allowed_values: Option<AHashSet<String>>,
    pub include_blanks: bool,
    /// İsteğe bağlı Excel metin/sayı koşul filtresi.
    pub condition: Option<FilterCondition>,
}

impl ColumnFilterRule {
    pub fn is_active(&self) -> bool {
        self.allowed_values.is_some() || self.condition.is_some()
    }
}

/// Sayfa AutoFilter durumu.
/// 1 milyon satırda görünürlük maskesi yalnızca ~125 KB RAM tutar.
#[derive(Clone, Debug)]
pub struct SheetFilter {
    pub enabled: bool,
    pub header_row: usize,
    pub rules: BTreeMap<usize, ColumnFilterRule>,
    /// Son sıralama bilgisi: `(col_idx, ascending)` — başlıkta `↑`/`↓` göstermek için.
    pub sort_state: Option<(usize, bool)>,
    /// Görünür fiziksel satır indeksleri (sıralı; `0..=header_row` her zaman dahildir).
    pub visible_rows: Vec<u32>,
    /// `0..row_count` aralığında 1-bit görünürlük maskesi.
    pub visible_mask: BitMask,
}

impl Default for SheetFilter {
    fn default() -> Self {
        Self {
            enabled: false,
            header_row: 0,
            rules: BTreeMap::new(),
            sort_state: None,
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

    /// Görsel satır indeksini (`0..visible_count`) fiziksel `ColumnData` satır indeksine çevirir.
    #[inline]
    pub fn physical_row(&self, visual_row: usize) -> Option<usize> {
        if self.has_active_rules() {
            self.visible_rows.get(visual_row).map(|&r| r as usize)
        } else {
            Some(visual_row)
        }
    }

    /// Aktif tüm sütun kurallarını paralel olarak yeniden hesaplar.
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

        let prepared = prepare_rules(&self.rules, None, data_start, row_count, columns, pool);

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
                    for pr in &prepared {
                        if !eval_prepared_rule(
                            row,
                            columns.get(pr.col),
                            styles.get(pr.col),
                            pool,
                            style_table,
                            pr,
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

struct PreparedRule<'a> {
    col: usize,
    rule: &'a ColumnFilterRule,
    fast_text_ids: Option<AHashSet<u32>>,
    cond_avg: Option<f64>,
    cond_needle_low: Option<String>,
}

fn prepare_rules<'a>(
    rules: &'a BTreeMap<usize, ColumnFilterRule>,
    exclude_col: Option<usize>,
    data_start: usize,
    row_count: usize,
    columns: &[ColumnData],
    pool: &StringPool,
) -> Vec<PreparedRule<'a>> {
    rules
        .iter()
        .filter(|(&col, r)| r.is_active() && exclude_col != Some(col))
        .map(|(&col, rule)| {
            let fast_text_ids = if let (Some(allowed), Some(ColumnData::Text { .. })) =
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

            let cond_avg = match rule.condition {
                Some(FilterCondition::AboveAverage | FilterCondition::BelowAverage) => {
                    columns.get(col).and_then(|c| {
                        let mut sum = 0.0;
                        let mut cnt = 0usize;
                        for r in data_start..row_count {
                            if let Some(v) = c.get_numeric(r) {
                                sum += v;
                                cnt += 1;
                            }
                        }
                        if cnt > 0 {
                            Some(sum / cnt as f64)
                        } else {
                            None
                        }
                    })
                }
                _ => None,
            };

            let cond_needle_low = match &rule.condition {
                Some(
                    FilterCondition::Equals(s)
                    | FilterCondition::NotEquals(s)
                    | FilterCondition::Contains(s)
                    | FilterCondition::NotContains(s)
                    | FilterCondition::StartsWith(s)
                    | FilterCondition::EndsWith(s),
                ) => Some(lower_tr_filter(s)),
                _ => None,
            };

            PreparedRule {
                col,
                rule,
                fast_text_ids,
                cond_avg,
                cond_needle_low,
            }
        })
        .collect()
}

fn lower_tr_filter(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            'İ' => out.push('i'),
            'I' => out.push('ı'),
            other => {
                for lc in other.to_lowercase() {
                    out.push(lc);
                }
            }
        }
    }
    out
}

fn eval_prepared_rule(
    row: usize,
    col_data: Option<&ColumnData>,
    col_style: Option<&RleStyleColumn>,
    pool: &StringPool,
    style_table: &StyleTable,
    pr: &PreparedRule<'_>,
    scratch: &mut String,
) -> bool {
    let is_empty = col_data.map(|c| c.is_cell_empty(row)).unwrap_or(true);

    // 1. Değer kümesi kontrolü
    if let Some(allowed) = &pr.rule.allowed_values {
        if is_empty {
            if !pr.rule.include_blanks {
                return false;
            }
        } else if let (Some(ids), Some(ColumnData::Text { ids: col_ids, .. })) =
            (&pr.fast_text_ids, col_data)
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

    // 2. Koşul kontrolü
    if let Some(cond) = &pr.rule.condition {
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
            FilterCondition::AboveAverage => {
                let Some(avg) = pr.cond_avg else {
                    return false;
                };
                return col_data
                    .and_then(|c| c.get_numeric(row))
                    .map(|x| x > avg)
                    .unwrap_or(false);
            }
            FilterCondition::BelowAverage => {
                let Some(avg) = pr.cond_avg else {
                    return false;
                };
                return col_data
                    .and_then(|c| c.get_numeric(row))
                    .map(|x| x < avg)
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
                let cell_low = lower_tr_filter(scratch);
                let needle = pr.cond_needle_low.as_deref().unwrap_or("");
                return match cond {
                    FilterCondition::Equals(_) => cell_low == needle,
                    FilterCondition::NotEquals(_) => cell_low != needle,
                    FilterCondition::Contains(_) => cell_low.contains(needle),
                    FilterCondition::NotContains(_) => !cell_low.contains(needle),
                    FilterCondition::StartsWith(_) => cell_low.starts_with(needle),
                    FilterCondition::EndsWith(_) => cell_low.ends_with(needle),
                    _ => true,
                };
            }
        }
    }

    true
}

/// AutoFilter açılır penceresi için benzersiz değer özeti.
#[derive(Clone, Debug)]
pub struct UniqueColumnValues {
    pub items: Vec<(String, usize)>,
    pub blank_count: usize,
    pub total_unique: usize,
    pub truncated: bool,
}

/// MS Excel uyumlu **kademeli (cascading)** benzersiz değer çıkarıcı:
/// Diğer sütunlardaki aktif filtrelerden geçen satırlar üzerinden `target_col` değerlerini toplar!
#[allow(clippy::too_many_arguments)]
pub fn extract_unique_values_cascading(
    target_col: usize,
    columns: &[ColumnData],
    styles: &[RleStyleColumn],
    other_rules: &BTreeMap<usize, ColumnFilterRule>,
    row_start: usize,
    row_count: usize,
    pool: &StringPool,
    style_table: &StyleTable,
    max_items: usize,
) -> UniqueColumnValues {
    let Some(col_data) = columns.get(target_col) else {
        return UniqueColumnValues {
            items: Vec::new(),
            blank_count: row_count.saturating_sub(row_start),
            total_unique: 0,
            truncated: false,
        };
    };

    let prepared_others = prepare_rules(
        other_rules,
        Some(target_col),
        row_start,
        row_count,
        columns,
        pool,
    );
    let has_others = !prepared_others.is_empty();
    let col_style = styles.get(target_col);

    let mut blank_count = 0usize;
    let mut filter_scratch = String::with_capacity(64);

    // Metin sütunları için hızlı yol: u32 havuz ID'si sayımı
    if let ColumnData::Text { ids, valid } = col_data {
        let mut counts: AHashMap<u32, usize> = AHashMap::new();
        for row in row_start..row_count {
            if has_others
                && !prepared_others.iter().all(|pr| {
                    eval_prepared_rule(
                        row,
                        columns.get(pr.col),
                        styles.get(pr.col),
                        pool,
                        style_table,
                        pr,
                        &mut filter_scratch,
                    )
                })
            {
                continue;
            }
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

    // Genel yol (sayı / tarih / karışık sütunlar)
    let mut counts: AHashMap<String, usize> = AHashMap::new();
    let mut val_scratch = String::with_capacity(64);
    for row in row_start..row_count {
        if has_others
            && !prepared_others.iter().all(|pr| {
                eval_prepared_rule(
                    row,
                    columns.get(pr.col),
                    styles.get(pr.col),
                    pool,
                    style_table,
                    pr,
                    &mut filter_scratch,
                )
            })
        {
            continue;
        }
        if col_data.is_cell_empty(row) {
            blank_count += 1;
        } else {
            let sid = col_style.map(|s| s.get(row)).unwrap_or(0);
            let style = if sid != 0 {
                Some(style_table.get(sid))
            } else {
                None
            };
            col_data.format_into(row, pool, style, &mut val_scratch);
            if let Some(c) = counts.get_mut(val_scratch.as_str()) {
                *c += 1;
            } else if counts.len() < max_items + 1 {
                counts.insert(val_scratch.clone(), 1);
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
