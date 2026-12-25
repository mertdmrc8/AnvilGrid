use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};
use tempfile::NamedTempFile;

use crate::column::{CellValue, ColumnData, CompactValue};
use crate::features::{ChartSpec, CondFormatRule, DataValidation, SlicerSpec, SparklineSpec};
use crate::filter::ColumnFilterRule;
use crate::sheet::{Sheet, TableSpec};
use crate::style::{RleStyleColumn, StyleId};

/// Satır bazlı yapısal işlemler (Sil / Ekle) için tam meta veri anlık görüntüsü.
#[derive(Clone, Debug, Default)]
pub struct RowMetadataSnapshot {
    pub merged_ranges: Vec<(u32, u32, u32, u32)>,
    pub comments: Vec<((u32, u32), String)>,
    pub hyperlinks: Vec<((u32, u32), String)>,
    pub row_heights: Vec<(u32, f32)>,
    pub hidden_rows: Vec<u32>,
    pub validations: Vec<DataValidation>,
    pub cond_formats: Vec<CondFormatRule>,
    pub print_area: Option<(u32, u32, u32, u32)>,
    pub page_setup_print_area: Option<(usize, usize, usize, usize)>,
    pub manual_row_breaks: Vec<u32>,
    pub tables: Vec<TableSpec>,
    pub sparklines: Vec<SparklineSpec>,
    pub row_groups: Vec<(usize, usize, bool)>,
    pub charts: Vec<ChartSpec>,
    pub filter_header_row: usize,
}

/// Sütun bazlı yapısal işlemler (Sütun Sil / Geri Al) için ek meta veri anlık görüntüsü.
#[derive(Clone, Debug, Default)]
pub struct ColMetadataSnapshot {
    pub tables: Vec<TableSpec>,
    pub sparklines: Vec<SparklineSpec>,
    pub print_area: Option<(u32, u32, u32, u32)>,
    pub page_setup_print_area: Option<(usize, usize, usize, usize)>,
    pub manual_col_breaks: Vec<u32>,
    pub charts: Vec<ChartSpec>,
    pub slicers: Vec<SlicerSpec>,
    pub sort_state: Option<(usize, bool)>,
}

/// 20.000+ satırlık toplu silmelerde Undo verisi RAM yerine LZ4 sıkıştırmalı geçici diske yazılır.
const SPILL_TO_DISK_ROW_THRESHOLD: usize = 20_000;
const MAX_UNDO_HISTORY: usize = 50;
/// Undo/Redo yığını için maksimum bellek bütçesi (64 MiB).
pub const MAX_UNDO_BYTES: usize = 64 * 1024 * 1024;

#[inline]
fn cell_value_heap_bytes(v: &CellValue) -> usize {
    match v {
        CellValue::Text(s) | CellValue::Error(s) => s.capacity(),
        _ => 0,
    }
}

fn formulas_vec_heap_bytes(v: &[((u32, u32), String)]) -> usize {
    v.len() * std::mem::size_of::<((u32, u32), String)>()
        + v.iter().map(|(_, s)| s.capacity()).sum::<usize>()
}

fn all_formulas_heap_bytes(v: &[(usize, Vec<((u32, u32), String)>)]) -> usize {
    v.len() * std::mem::size_of::<(usize, Vec<((u32, u32), String)>)>()
        + v.iter()
            .map(|(_, inner)| {
                inner.capacity() * std::mem::size_of::<((u32, u32), String)>()
                    + inner.iter().map(|(_, s)| s.capacity()).sum::<usize>()
            })
            .sum::<usize>()
}

fn all_cond_formats_heap_bytes(v: &[(usize, Vec<CondFormatRule>)]) -> usize {
    v.len() * std::mem::size_of::<(usize, Vec<CondFormatRule>)>()
        + v.iter()
            .map(|(_, inner)| inner.capacity() * std::mem::size_of::<CondFormatRule>())
            .sum::<usize>()
}

fn defined_names_heap_bytes(m: &BTreeMap<String, String>) -> usize {
    m.iter()
        .map(|(k, v)| 64 + k.capacity() + v.capacity())
        .sum()
}

fn row_meta_heap_bytes(m: &RowMetadataSnapshot) -> usize {
    m.merged_ranges.capacity() * std::mem::size_of::<(u32, u32, u32, u32)>()
        + m.comments.capacity() * std::mem::size_of::<((u32, u32), String)>()
        + m.comments.iter().map(|(_, s)| s.capacity()).sum::<usize>()
        + m.hyperlinks.capacity() * std::mem::size_of::<((u32, u32), String)>()
        + m.hyperlinks.iter().map(|(_, s)| s.capacity()).sum::<usize>()
        + m.row_heights.capacity() * std::mem::size_of::<(u32, f32)>()
        + m.hidden_rows.capacity() * std::mem::size_of::<u32>()
        + m.validations.capacity() * std::mem::size_of::<DataValidation>()
        + m.cond_formats.capacity() * std::mem::size_of::<CondFormatRule>()
        + m.manual_row_breaks.capacity() * std::mem::size_of::<u32>()
        + m.tables.capacity() * std::mem::size_of::<TableSpec>()
        + m.sparklines.capacity() * std::mem::size_of::<SparklineSpec>()
        + m.row_groups.capacity() * std::mem::size_of::<(usize, usize, bool)>()
        + m.charts.capacity() * std::mem::size_of::<ChartSpec>()
}

/// Sıfır `String` klonlamalı kompakt hücre anlık görüntüsü.
/// `StringPool` yalnızca eklemeli (append-only) olduğu için `u32` metin ID'leri silme/geri alma boyunca geçerlidir!
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum CompactUndoCell {
    Int(i64),
    Float(f64),
    Date(f64),
    Bool(bool),
    TextId(u32),
    ErrorId(u32),
}

impl CompactUndoCell {
    pub fn from_compact(v: CompactValue) -> Option<Self> {
        match v {
            CompactValue::Empty => None,
            CompactValue::Int(x) => Some(Self::Int(x)),
            CompactValue::Float(x) => Some(Self::Float(x)),
            CompactValue::Date(x) => Some(Self::Date(x)),
            CompactValue::Bool(x) => Some(Self::Bool(x)),
            CompactValue::Text(id) => Some(Self::TextId(id)),
            CompactValue::Error(id) => Some(Self::ErrorId(id)),
        }
    }
}

/// Tek bir silinmiş satırın seyrek (yalnızca dolu/stilli hücreler) kompakt kaydı.
#[derive(Serialize, Deserialize)]
pub struct DeletedRowSnapshot {
    pub row_index: u32,
    pub cells: Vec<(u32, Option<CompactUndoCell>, StyleId)>,
}

/// Toplu silinen satırlar için bellek veya LZ4 disk tamponu.
/// 20.000+ satırda parça parça (chunked) diske yazılarak RAM tepe değeri ~4 MB altında tutulur!
#[derive(Debug)]
pub enum BulkStorage {
    InMemory(Vec<u8>),
    /// Her parça `[u32 byte_len][lz4_compressed_chunk]` formatında diske akışlı yazılır.
    OnDisk {
        file: NamedTempFile,
        chunk_count: usize,
    },
}

impl BulkStorage {
    /// Akışlı (streaming) toplu kayıt: `iter` parçalar halinde sıkıştırılıp diske yazılır.
    pub fn store_streaming<I>(total_rows: usize, mut iter: I) -> std::io::Result<Self>
    where
        I: Iterator<Item = DeletedRowSnapshot>,
    {
        if total_rows < SPILL_TO_DISK_ROW_THRESHOLD {
            let all: Vec<DeletedRowSnapshot> = iter.collect();
            let raw = bincode::serialize(&all)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
            let compressed = lz4_flex::compress_prepend_size(&raw);
            return Ok(BulkStorage::InMemory(compressed));
        }

        // Büyük silmeler: 4.096 satırlık parçalar halinde doğrudan diske LZ4 akışı!
        const CHUNK_ROWS: usize = 4_096;
        let mut file = NamedTempFile::new()?;
        let mut chunk_buf: Vec<DeletedRowSnapshot> = Vec::with_capacity(CHUNK_ROWS);
        let mut chunk_count = 0usize;

        while let Some(snap) = iter.next() {
            chunk_buf.push(snap);
            if chunk_buf.len() >= CHUNK_ROWS {
                write_lz4_chunk(&mut file, &chunk_buf)?;
                chunk_buf.clear();
                chunk_count += 1;
            }
        }
        if !chunk_buf.is_empty() {
            write_lz4_chunk(&mut file, &chunk_buf)?;
            chunk_count += 1;
        }
        file.flush()?;
        Ok(BulkStorage::OnDisk { file, chunk_count })
    }

    pub fn load(&mut self) -> std::io::Result<Vec<DeletedRowSnapshot>> {
        match self {
            BulkStorage::InMemory(bytes) => {
                let raw = lz4_flex::decompress_size_prepended(bytes)
                    .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
                bincode::deserialize(&raw)
                    .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
            }
            BulkStorage::OnDisk { file, chunk_count } => {
                file.seek(SeekFrom::Start(0))?;
                let mut all = Vec::new();
                let mut len_buf = [0u8; 4];
                for _ in 0..*chunk_count {
                    file.read_exact(&mut len_buf)?;
                    let clen = u32::from_le_bytes(len_buf) as usize;
                    let mut comp = vec![0u8; clen];
                    file.read_exact(&mut comp)?;
                    let raw = lz4_flex::decompress_size_prepended(&comp)
                        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
                    let mut part: Vec<DeletedRowSnapshot> = bincode::deserialize(&raw)
                        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
                    all.append(&mut part);
                }
                Ok(all)
            }
        }
    }

    pub fn heap_bytes(&self) -> usize {
        match self {
            BulkStorage::InMemory(b) => b.capacity(),
            BulkStorage::OnDisk { .. } => 0,
        }
    }
}

fn write_lz4_chunk(file: &mut NamedTempFile, chunk: &[DeletedRowSnapshot]) -> std::io::Result<()> {
    let raw = bincode::serialize(chunk)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
    let comp = lz4_flex::compress_prepend_size(&raw);
    let len_bytes = (comp.len() as u32).to_le_bytes();
    file.write_all(&len_bytes)?;
    file.write_all(&comp)?;
    Ok(())
}

#[derive(Debug)]
pub enum UndoAction {
    SetCell {
        sheet_idx: usize,
        row: usize,
        col: usize,
        old_val: CellValue,
        new_val: CellValue,
        old_style: StyleId,
        new_style: StyleId,
    },
    SetCellsBatch {
        sheet_idx: usize,
        changes: Vec<(usize, usize, CellValue, CellValue)>,
    },
    /// Toplu hücre biçimi değişikliği (Biçim Boyacısı, Kalın, Renk, Kenarlık vb. için `Ctrl+Z` / `Ctrl+Y`).
    SetStylesBatch {
        sheet_idx: usize,
        changes: Vec<(usize, usize, StyleId, StyleId)>,
    },
    /// Hücre kaydırarak Sil/Ekle (`ShiftLeft`, `ShiftUp`, `ShiftRight`, `ShiftDown`) için değer + stil + formül anlık görüntüsü.
    SetCellsFullBatch {
        sheet_idx: usize,
        changes: Vec<(
            usize,
            usize,
            CellValue,
            CellValue,
            StyleId,
            StyleId,
            Option<String>,
            Option<String>,
        )>,
    },
    /// Satır yüksekliği değişiklikleri (`(fiziksel_satır, eski_px, yeni_px)`) için `Ctrl+Z` / `Ctrl+Y`.
    SetRowHeights {
        sheet_idx: usize,
        changes: Vec<(usize, f32, f32)>,
    },
    /// Sütun genişliği değişiklikleri (`(sütun, eski_px, yeni_px)`) için `Ctrl+Z` / `Ctrl+Y`.
    SetColWidths {
        sheet_idx: usize,
        changes: Vec<(usize, f32, f32)>,
    },
    /// Hücre birleştirme / ayırma değişiklikleri için `Ctrl+Z` / `Ctrl+Y`.
    SetMergedRanges {
        sheet_idx: usize,
        old_ranges: Vec<(u32, u32, u32, u32)>,
        new_ranges: Vec<(u32, u32, u32, u32)>,
    },
    DeleteRows {
        sheet_idx: usize,
        deleted_indices: Vec<u32>,
        storage: BulkStorage,
        /// Satır silmeden önceki sayfa formülleri (silinen + kaydırılmadan önceki formülleri Ctrl+Z ile tam kurtarır).
        prev_formulas: Vec<((u32, u32), String)>,
        /// Satır silindikten ve formüller kaydırıldıktan sonraki sayfa formülleri (Ctrl+Y Redo için).
        after_formulas: Vec<((u32, u32), String)>,
        /// Çapraz sayfa formülleri ve tanımlı adlar (G11).
        prev_all_formulas: Vec<(usize, Vec<((u32, u32), String)>)>,
        after_all_formulas: Vec<(usize, Vec<((u32, u32), String)>)>,
        prev_defined_names: BTreeMap<String, String>,
        after_defined_names: BTreeMap<String, String>,
        prev_all_cond_formats: Vec<(usize, Vec<CondFormatRule>)>,
        after_all_cond_formats: Vec<(usize, Vec<CondFormatRule>)>,
        /// Satır silmeden önceki tüm satır meta verileri (birleştirme, yorum, köprü, yükseklik, gizli satır, kural, baskı alanı, sayfa sonu).
        prev_row_meta: RowMetadataSnapshot,
    },
    InsertRow {
        sheet_idx: usize,
        at_row: usize,
        count: usize,
        prev_formulas: Vec<((u32, u32), String)>,
        after_formulas: Vec<((u32, u32), String)>,
        prev_all_formulas: Vec<(usize, Vec<((u32, u32), String)>)>,
        after_all_formulas: Vec<(usize, Vec<((u32, u32), String)>)>,
        prev_defined_names: BTreeMap<String, String>,
        after_defined_names: BTreeMap<String, String>,
        prev_all_cond_formats: Vec<(usize, Vec<CondFormatRule>)>,
        after_all_cond_formats: Vec<(usize, Vec<CondFormatRule>)>,
        /// Satır eklemeden önceki tüm satır meta verileri.
        prev_row_meta: RowMetadataSnapshot,
    },
    /// G09: Yapısal Sütun Ekleme için tam geri alma kaydı (tüm sayfaların formülleri + tanımlı adlar).
    InsertCol {
        sheet_idx: usize,
        at_col: usize,
        count: usize,
        prev_all_formulas: Vec<(usize, Vec<((u32, u32), String)>)>,
        after_all_formulas: Vec<(usize, Vec<((u32, u32), String)>)>,
        prev_defined_names: BTreeMap<String, String>,
        after_defined_names: BTreeMap<String, String>,
        prev_all_cond_formats: Vec<(usize, Vec<CondFormatRule>)>,
        after_all_cond_formats: Vec<(usize, Vec<CondFormatRule>)>,
    },
    /// G09: Yapısal Sütun Silme için tam geri alma kaydı (sütun verisi, stilleri, genişliği, meta verileri ve tüm formüller).
    DeleteCol {
        sheet_idx: usize,
        at_col: usize,
        col_data: ColumnData,
        col_styles: RleStyleColumn,
        col_width: f32,
        was_hidden: bool,
        prev_comments: Vec<((u32, u32), String)>,
        prev_hyperlinks: Vec<((u32, u32), String)>,
        prev_validations: Vec<DataValidation>,
        prev_cond_formats: Vec<CondFormatRule>,
        prev_merged_ranges: Vec<(u32, u32, u32, u32)>,
        prev_filter_rules: Vec<(usize, ColumnFilterRule)>,
        prev_all_formulas: Vec<(usize, Vec<((u32, u32), String)>)>,
        after_all_formulas: Vec<(usize, Vec<((u32, u32), String)>)>,
        prev_defined_names: BTreeMap<String, String>,
        after_defined_names: BTreeMap<String, String>,
        prev_all_cond_formats: Vec<(usize, Vec<CondFormatRule>)>,
        after_all_cond_formats: Vec<(usize, Vec<CondFormatRule>)>,
    },
    /// G04: Sayfa yeniden adlandırma + tüm sayfalardaki yeniden yazılan formüllerin 1 adımda geri alınması.
    RenameSheet {
        sheet_idx: usize,
        old_name: String,
        new_name: String,
        prev_all_formulas: Vec<(usize, Vec<((u32, u32), String)>)>,
        after_all_formulas: Vec<(usize, Vec<((u32, u32), String)>)>,
        prev_defined_names: BTreeMap<String, String>,
        after_defined_names: BTreeMap<String, String>,
        prev_all_cond_formats: Vec<(usize, Vec<CondFormatRule>)>,
        after_all_cond_formats: Vec<(usize, Vec<CondFormatRule>)>,
        prev_all_hyperlinks: Vec<(usize, Vec<((u32, u32), String)>)>,
        after_all_hyperlinks: Vec<(usize, Vec<((u32, u32), String)>)>,
    },
    /// G10: Kes & Yapıştır sonrası kaynak/hedef hücreler + yönlendirilen tüm formüllerin 1 adımda geri alınması.
    MoveCellsWithFormulas {
        sheet_idx: usize,
        cell_changes: Vec<(usize, usize, usize, CellValue, CellValue, StyleId, StyleId)>,
        prev_all_formulas: Vec<(usize, Vec<((u32, u32), String)>)>,
        after_all_formulas: Vec<(usize, Vec<((u32, u32), String)>)>,
        prev_defined_names: BTreeMap<String, String>,
        after_defined_names: BTreeMap<String, String>,
    },
    /// G19: Hızlı ve Çok Seviyeli Sıralama için 1 adımda tamamen geri alınabilir hafif permütasyon kaydı
    /// (200k satırda 160 MB formül kopyası yerine yalnızca 0.8 MB `perm` tutar!).
    SortSheet {
        sheet_idx: usize,
        perm: Vec<u32>,
        old_sort_state: Option<(usize, bool)>,
        new_sort_state: Option<(usize, bool)>,
        /// Yalnızca sıralamada satır sınırı dışına taşıp `#REF!` üreten nadir formüllerin orijinal metni.
        overflow_prev_formulas: Vec<((u32, u32), String)>,
    },
    /// Alt Toplam (Subtotals) gibi tüm sayfa yapısını değiştiren işlemler için tam sayfa anlık görüntüsü.
    ReplaceSheetSnapshot {
        sheet_idx: usize,
        prev_sheet: Box<Sheet>,
        after_sheet: Box<Sheet>,
        prev_all_formulas: Vec<(usize, Vec<((u32, u32), String)>)>,
        after_all_formulas: Vec<(usize, Vec<((u32, u32), String)>)>,
        prev_defined_names: BTreeMap<String, String>,
        after_defined_names: BTreeMap<String, String>,
    },
}

impl UndoAction {
    pub fn sheet_idx(&self) -> usize {
        match self {
            Self::SetCell { sheet_idx, .. }
            | Self::SetCellsBatch { sheet_idx, .. }
            | Self::SetStylesBatch { sheet_idx, .. }
            | Self::SetCellsFullBatch { sheet_idx, .. }
            | Self::SetRowHeights { sheet_idx, .. }
            | Self::SetColWidths { sheet_idx, .. }
            | Self::SetMergedRanges { sheet_idx, .. }
            | Self::DeleteRows { sheet_idx, .. }
            | Self::InsertRow { sheet_idx, .. }
            | Self::InsertCol { sheet_idx, .. }
            | Self::DeleteCol { sheet_idx, .. }
            | Self::RenameSheet { sheet_idx, .. }
            | Self::MoveCellsWithFormulas { sheet_idx, .. }
            | Self::SortSheet { sheet_idx, .. }
            | Self::ReplaceSheetSnapshot { sheet_idx, .. } => *sheet_idx,
        }
    }

    pub fn sheet_idx_mut(&mut self) -> &mut usize {
        match self {
            Self::SetCell { sheet_idx, .. }
            | Self::SetCellsBatch { sheet_idx, .. }
            | Self::SetStylesBatch { sheet_idx, .. }
            | Self::SetCellsFullBatch { sheet_idx, .. }
            | Self::SetRowHeights { sheet_idx, .. }
            | Self::SetColWidths { sheet_idx, .. }
            | Self::SetMergedRanges { sheet_idx, .. }
            | Self::DeleteRows { sheet_idx, .. }
            | Self::InsertRow { sheet_idx, .. }
            | Self::InsertCol { sheet_idx, .. }
            | Self::DeleteCol { sheet_idx, .. }
            | Self::RenameSheet { sheet_idx, .. }
            | Self::MoveCellsWithFormulas { sheet_idx, .. }
            | Self::SortSheet { sheet_idx, .. }
            | Self::ReplaceSheetSnapshot { sheet_idx, .. } => sheet_idx,
        }
    }
    fn remap_inner_on_sheet_deleted(&mut self, deleted_idx: usize) {
        fn remap_indexed<T>(vec: &mut Vec<(usize, T)>, deleted_idx: usize) {
            vec.retain_mut(|(si, _)| {
                if *si == deleted_idx {
                    false
                } else {
                    if *si > deleted_idx {
                        *si -= 1;
                    }
                    true
                }
            });
        }
        match self {
            Self::DeleteRows {
                prev_all_formulas,
                after_all_formulas,
                prev_all_cond_formats,
                after_all_cond_formats,
                ..
            }
            | Self::InsertRow {
                prev_all_formulas,
                after_all_formulas,
                prev_all_cond_formats,
                after_all_cond_formats,
                ..
            }
            | Self::InsertCol {
                prev_all_formulas,
                after_all_formulas,
                prev_all_cond_formats,
                after_all_cond_formats,
                ..
            }
            | Self::DeleteCol {
                prev_all_formulas,
                after_all_formulas,
                prev_all_cond_formats,
                after_all_cond_formats,
                ..
            } => {
                remap_indexed(prev_all_formulas, deleted_idx);
                remap_indexed(after_all_formulas, deleted_idx);
                remap_indexed(prev_all_cond_formats, deleted_idx);
                remap_indexed(after_all_cond_formats, deleted_idx);
            }
            Self::RenameSheet {
                prev_all_formulas,
                after_all_formulas,
                prev_all_cond_formats,
                after_all_cond_formats,
                prev_all_hyperlinks,
                after_all_hyperlinks,
                ..
            } => {
                remap_indexed(prev_all_formulas, deleted_idx);
                remap_indexed(after_all_formulas, deleted_idx);
                remap_indexed(prev_all_cond_formats, deleted_idx);
                remap_indexed(after_all_cond_formats, deleted_idx);
                remap_indexed(prev_all_hyperlinks, deleted_idx);
                remap_indexed(after_all_hyperlinks, deleted_idx);
            }
            Self::ReplaceSheetSnapshot {
                prev_all_formulas,
                after_all_formulas,
                ..
            } => {
                remap_indexed(prev_all_formulas, deleted_idx);
                remap_indexed(after_all_formulas, deleted_idx);
            }
            Self::MoveCellsWithFormulas {
                cell_changes,
                prev_all_formulas,
                after_all_formulas,
                ..
            } => {
                cell_changes.retain_mut(|c| {
                    if c.0 == deleted_idx {
                        false
                    } else {
                        if c.0 > deleted_idx {
                            c.0 -= 1;
                        }
                        true
                    }
                });
                remap_indexed(prev_all_formulas, deleted_idx);
                remap_indexed(after_all_formulas, deleted_idx);
            }
            _ => {}
        }
    }

    fn remap_inner_on_sheet_inserted(&mut self, inserted_idx: usize) {
        fn remap_indexed<T>(vec: &mut Vec<(usize, T)>, inserted_idx: usize) {
            for (si, _) in vec.iter_mut() {
                if *si >= inserted_idx {
                    *si += 1;
                }
            }
        }
        match self {
            Self::DeleteRows {
                prev_all_formulas,
                after_all_formulas,
                prev_all_cond_formats,
                after_all_cond_formats,
                ..
            }
            | Self::InsertRow {
                prev_all_formulas,
                after_all_formulas,
                prev_all_cond_formats,
                after_all_cond_formats,
                ..
            }
            | Self::InsertCol {
                prev_all_formulas,
                after_all_formulas,
                prev_all_cond_formats,
                after_all_cond_formats,
                ..
            }
            | Self::DeleteCol {
                prev_all_formulas,
                after_all_formulas,
                prev_all_cond_formats,
                after_all_cond_formats,
                ..
            } => {
                remap_indexed(prev_all_formulas, inserted_idx);
                remap_indexed(after_all_formulas, inserted_idx);
                remap_indexed(prev_all_cond_formats, inserted_idx);
                remap_indexed(after_all_cond_formats, inserted_idx);
            }
            Self::RenameSheet {
                prev_all_formulas,
                after_all_formulas,
                prev_all_cond_formats,
                after_all_cond_formats,
                prev_all_hyperlinks,
                after_all_hyperlinks,
                ..
            } => {
                remap_indexed(prev_all_formulas, inserted_idx);
                remap_indexed(after_all_formulas, inserted_idx);
                remap_indexed(prev_all_cond_formats, inserted_idx);
                remap_indexed(after_all_cond_formats, inserted_idx);
                remap_indexed(prev_all_hyperlinks, inserted_idx);
                remap_indexed(after_all_hyperlinks, inserted_idx);
            }
            Self::ReplaceSheetSnapshot {
                prev_all_formulas,
                after_all_formulas,
                ..
            } => {
                remap_indexed(prev_all_formulas, inserted_idx);
                remap_indexed(after_all_formulas, inserted_idx);
            }
            Self::MoveCellsWithFormulas {
                cell_changes,
                prev_all_formulas,
                after_all_formulas,
                ..
            } => {
                for c in cell_changes.iter_mut() {
                    if c.0 >= inserted_idx {
                        c.0 += 1;
                    }
                }
                remap_indexed(prev_all_formulas, inserted_idx);
                remap_indexed(after_all_formulas, inserted_idx);
            }
            _ => {}
        }
    }

    fn remap_inner_on_sheet_moved(&mut self, from: usize, to: usize) {
        fn map_idx(si: usize, from: usize, to: usize) -> usize {
            if si == from {
                to
            } else if from < to && si > from && si <= to {
                si - 1
            } else if to < from && si >= to && si < from {
                si + 1
            } else {
                si
            }
        }
        fn remap_indexed<T>(vec: &mut Vec<(usize, T)>, from: usize, to: usize) {
            for (si, _) in vec.iter_mut() {
                *si = map_idx(*si, from, to);
            }
        }
        match self {
            Self::DeleteRows {
                prev_all_formulas,
                after_all_formulas,
                prev_all_cond_formats,
                after_all_cond_formats,
                ..
            }
            | Self::InsertRow {
                prev_all_formulas,
                after_all_formulas,
                prev_all_cond_formats,
                after_all_cond_formats,
                ..
            }
            | Self::InsertCol {
                prev_all_formulas,
                after_all_formulas,
                prev_all_cond_formats,
                after_all_cond_formats,
                ..
            }
            | Self::DeleteCol {
                prev_all_formulas,
                after_all_formulas,
                prev_all_cond_formats,
                after_all_cond_formats,
                ..
            } => {
                remap_indexed(prev_all_formulas, from, to);
                remap_indexed(after_all_formulas, from, to);
                remap_indexed(prev_all_cond_formats, from, to);
                remap_indexed(after_all_cond_formats, from, to);
            }
            Self::RenameSheet {
                prev_all_formulas,
                after_all_formulas,
                prev_all_cond_formats,
                after_all_cond_formats,
                prev_all_hyperlinks,
                after_all_hyperlinks,
                ..
            } => {
                remap_indexed(prev_all_formulas, from, to);
                remap_indexed(after_all_formulas, from, to);
                remap_indexed(prev_all_cond_formats, from, to);
                remap_indexed(after_all_cond_formats, from, to);
                remap_indexed(prev_all_hyperlinks, from, to);
                remap_indexed(after_all_hyperlinks, from, to);
            }
            Self::ReplaceSheetSnapshot {
                prev_all_formulas,
                after_all_formulas,
                ..
            } => {
                remap_indexed(prev_all_formulas, from, to);
                remap_indexed(after_all_formulas, from, to);
            }
            Self::MoveCellsWithFormulas {
                cell_changes,
                prev_all_formulas,
                after_all_formulas,
                ..
            } => {
                for c in cell_changes.iter_mut() {
                    c.0 = map_idx(c.0, from, to);
                }
                remap_indexed(prev_all_formulas, from, to);
                remap_indexed(after_all_formulas, from, to);
            }
            _ => {}
        }
    }
    pub fn heap_bytes(&self) -> usize {
        let base = std::mem::size_of::<Self>();
        let extra = match self {
            Self::SetCell {
                old_val, new_val, ..
            } => cell_value_heap_bytes(old_val) + cell_value_heap_bytes(new_val),
            Self::SetCellsBatch { changes, .. } => {
                changes.capacity() * std::mem::size_of::<(usize, usize, CellValue, CellValue)>()
                    + changes
                        .iter()
                        .map(|(_, _, ov, nv)| cell_value_heap_bytes(ov) + cell_value_heap_bytes(nv))
                        .sum::<usize>()
            }
            Self::SetStylesBatch { changes, .. } => {
                changes.capacity() * std::mem::size_of::<(usize, usize, StyleId, StyleId)>()
            }
            Self::SetCellsFullBatch { changes, .. } => {
                changes.capacity()
                    * std::mem::size_of::<(
                        usize,
                        usize,
                        CellValue,
                        CellValue,
                        StyleId,
                        StyleId,
                        Option<String>,
                        Option<String>,
                    )>()
                    + changes
                        .iter()
                        .map(|(_, _, ov, nv, _, _, of, nf)| {
                            cell_value_heap_bytes(ov)
                                + cell_value_heap_bytes(nv)
                                + of.as_ref().map(|s| s.capacity()).unwrap_or(0)
                                + nf.as_ref().map(|s| s.capacity()).unwrap_or(0)
                        })
                        .sum::<usize>()
            }
            Self::SetRowHeights { changes, .. } | Self::SetColWidths { changes, .. } => {
                changes.capacity() * std::mem::size_of::<(usize, f32, f32)>()
            }
            Self::SetMergedRanges {
                old_ranges,
                new_ranges,
                ..
            } => {
                (old_ranges.capacity() + new_ranges.capacity())
                    * std::mem::size_of::<(u32, u32, u32, u32)>()
            }
            Self::DeleteRows {
                deleted_indices,
                storage,
                prev_formulas,
                after_formulas,
                prev_all_formulas,
                after_all_formulas,
                prev_defined_names,
                after_defined_names,
                prev_all_cond_formats,
                after_all_cond_formats,
                prev_row_meta,
                ..
            } => {
                deleted_indices.capacity() * std::mem::size_of::<u32>()
                    + storage.heap_bytes()
                    + formulas_vec_heap_bytes(prev_formulas)
                    + formulas_vec_heap_bytes(after_formulas)
                    + all_formulas_heap_bytes(prev_all_formulas)
                    + all_formulas_heap_bytes(after_all_formulas)
                    + defined_names_heap_bytes(prev_defined_names)
                    + defined_names_heap_bytes(after_defined_names)
                    + all_cond_formats_heap_bytes(prev_all_cond_formats)
                    + all_cond_formats_heap_bytes(after_all_cond_formats)
                    + row_meta_heap_bytes(prev_row_meta)
            }
            Self::InsertRow {
                prev_formulas,
                after_formulas,
                prev_all_formulas,
                after_all_formulas,
                prev_defined_names,
                after_defined_names,
                prev_all_cond_formats,
                after_all_cond_formats,
                prev_row_meta,
                ..
            } => {
                formulas_vec_heap_bytes(prev_formulas)
                    + formulas_vec_heap_bytes(after_formulas)
                    + all_formulas_heap_bytes(prev_all_formulas)
                    + all_formulas_heap_bytes(after_all_formulas)
                    + defined_names_heap_bytes(prev_defined_names)
                    + defined_names_heap_bytes(after_defined_names)
                    + all_cond_formats_heap_bytes(prev_all_cond_formats)
                    + all_cond_formats_heap_bytes(after_all_cond_formats)
                    + row_meta_heap_bytes(prev_row_meta)
            }
            Self::InsertCol {
                prev_all_formulas,
                after_all_formulas,
                prev_defined_names,
                after_defined_names,
                prev_all_cond_formats,
                after_all_cond_formats,
                ..
            } => {
                all_formulas_heap_bytes(prev_all_formulas)
                    + all_formulas_heap_bytes(after_all_formulas)
                    + defined_names_heap_bytes(prev_defined_names)
                    + defined_names_heap_bytes(after_defined_names)
                    + all_cond_formats_heap_bytes(prev_all_cond_formats)
                    + all_cond_formats_heap_bytes(after_all_cond_formats)
            }
            Self::DeleteCol {
                col_data,
                col_styles,
                prev_comments,
                prev_hyperlinks,
                prev_validations,
                prev_cond_formats,
                prev_merged_ranges,
                prev_filter_rules,
                prev_all_formulas,
                after_all_formulas,
                prev_defined_names,
                after_defined_names,
                prev_all_cond_formats,
                after_all_cond_formats,
                ..
            } => {
                col_data.heap_bytes()
                    + col_styles.heap_bytes()
                    + prev_comments.capacity() * std::mem::size_of::<((u32, u32), String)>()
                    + prev_comments.iter().map(|(_, s)| s.capacity()).sum::<usize>()
                    + prev_hyperlinks.capacity() * std::mem::size_of::<((u32, u32), String)>()
                    + prev_hyperlinks.iter().map(|(_, s)| s.capacity()).sum::<usize>()
                    + prev_validations.capacity() * std::mem::size_of::<DataValidation>()
                    + prev_cond_formats.capacity() * std::mem::size_of::<CondFormatRule>()
                    + prev_merged_ranges.capacity() * std::mem::size_of::<(u32, u32, u32, u32)>()
                    + prev_filter_rules.capacity() * std::mem::size_of::<(usize, ColumnFilterRule)>()
                    + all_formulas_heap_bytes(prev_all_formulas)
                    + all_formulas_heap_bytes(after_all_formulas)
                    + defined_names_heap_bytes(prev_defined_names)
                    + defined_names_heap_bytes(after_defined_names)
                    + all_cond_formats_heap_bytes(prev_all_cond_formats)
                    + all_cond_formats_heap_bytes(after_all_cond_formats)
            }
            Self::RenameSheet {
                old_name,
                new_name,
                prev_all_formulas,
                after_all_formulas,
                prev_defined_names,
                after_defined_names,
                prev_all_cond_formats,
                after_all_cond_formats,
                prev_all_hyperlinks,
                after_all_hyperlinks,
                ..
            } => {
                old_name.capacity()
                    + new_name.capacity()
                    + all_formulas_heap_bytes(prev_all_formulas)
                    + all_formulas_heap_bytes(after_all_formulas)
                    + defined_names_heap_bytes(prev_defined_names)
                    + defined_names_heap_bytes(after_defined_names)
                    + all_cond_formats_heap_bytes(prev_all_cond_formats)
                    + all_cond_formats_heap_bytes(after_all_cond_formats)
                    + all_formulas_heap_bytes(prev_all_hyperlinks)
                    + all_formulas_heap_bytes(after_all_hyperlinks)
            }
            Self::MoveCellsWithFormulas {
                cell_changes,
                prev_all_formulas,
                after_all_formulas,
                prev_defined_names,
                after_defined_names,
                ..
            } => {
                cell_changes.capacity()
                    * std::mem::size_of::<(usize, usize, usize, CellValue, CellValue, StyleId, StyleId)>()
                    + cell_changes
                        .iter()
                        .map(|(_, _, _, ov, nv, _, _)| {
                            cell_value_heap_bytes(ov) + cell_value_heap_bytes(nv)
                        })
                        .sum::<usize>()
                    + all_formulas_heap_bytes(prev_all_formulas)
                    + all_formulas_heap_bytes(after_all_formulas)
                    + defined_names_heap_bytes(prev_defined_names)
                    + defined_names_heap_bytes(after_defined_names)
            }
            Self::SortSheet {
                perm,
                overflow_prev_formulas,
                ..
            } => {
                perm.capacity() * std::mem::size_of::<u32>()
                    + formulas_vec_heap_bytes(overflow_prev_formulas)
            }
            Self::ReplaceSheetSnapshot {
                prev_sheet,
                after_sheet,
                prev_all_formulas,
                after_all_formulas,
                prev_defined_names,
                after_defined_names,
                ..
            } => {
                prev_sheet.heap_bytes()
                    + after_sheet.heap_bytes()
                    + all_formulas_heap_bytes(prev_all_formulas)
                    + all_formulas_heap_bytes(after_all_formulas)
                    + defined_names_heap_bytes(prev_defined_names)
                    + defined_names_heap_bytes(after_defined_names)
            }
        };
        base + extra
    }

    /// Geri Al / Yinele geçmiş açılır listesi için okunaklı Türkçe işlem adı.
    pub fn label_tr(&self) -> String {
        match self {
            Self::SetCell { .. } => "Hücre Düzenle".to_string(),
            Self::SetCellsBatch { changes, .. } => {
                if changes.len() <= 1 {
                    "Hücre Düzenle".to_string()
                } else {
                    format!("Hücreleri Güncelle ({})", changes.len())
                }
            }
            Self::SetStylesBatch { changes, .. } => {
                format!("Biçimlendir ({})", changes.len())
            }
            Self::SetCellsFullBatch { changes, .. } => {
                if changes.len() <= 1 {
                    "Hücre Düzenle".to_string()
                } else {
                    format!("Toplu Hücre / Yapıştır ({})", changes.len())
                }
            }
            Self::SetRowHeights { changes, .. } => {
                format!("Satır Yüksekliği ({})", changes.len())
            }
            Self::SetColWidths { changes, .. } => {
                format!("Sütun Genişliği ({})", changes.len())
            }
            Self::SetMergedRanges { .. } => "Hücreleri Birleştir / Ayır".to_string(),
            Self::DeleteRows { deleted_indices, .. } => {
                format!("Satır Sil ({})", deleted_indices.len())
            }
            Self::InsertRow { count, .. } => format!("Satır Ekle ({})", count),
            Self::InsertCol { count, .. } => format!("Sütun Ekle ({})", count),
            Self::DeleteCol { .. } => "Sütun Sil".to_string(),
            Self::RenameSheet { old_name, new_name, .. } => {
                format!("Sayfayı Adlandır ({} → {})", old_name, new_name)
            }
            Self::MoveCellsWithFormulas { .. } => "Hücreleri Taşı".to_string(),
            Self::SortSheet { new_sort_state, .. } => {
                if let Some((_, asc)) = new_sort_state {
                    if *asc {
                        "Sırala (A→Z)".to_string()
                    } else {
                        "Sırala (Z→A)".to_string()
                    }
                } else {
                    "Sırala".to_string()
                }
            }
            Self::ReplaceSheetSnapshot { .. } => "Tablo Yapısı Değiştir".to_string(),
        }
    }
}

#[derive(Debug)]
pub struct UndoStack {
    undo: Vec<UndoAction>,
    redo: Vec<UndoAction>,
    undo_revs: Vec<u64>,
    redo_revs: Vec<u64>,
    undo_labels: Vec<Option<String>>,
    redo_labels: Vec<Option<String>>,
    cur_rev: u64,
    next_rev: u64,
}

impl Default for UndoStack {
    fn default() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            undo_revs: Vec::new(),
            redo_revs: Vec::new(),
            undo_labels: Vec::new(),
            redo_labels: Vec::new(),
            cur_rev: 0,
            next_rev: 1,
        }
    }
}

impl UndoStack {
    /// Sayfa silindiğinde ilgili sayfanın geri alma kayıtlarını temizler ve sonraki indeksleri kaydırır (çökme önleme!).
    pub fn remap_on_sheet_deleted(&mut self, deleted_idx: usize) {
        let mut keep_undo = Vec::with_capacity(self.undo.len());
        let mut keep_undo_revs = Vec::with_capacity(self.undo_revs.len());
        let mut keep_undo_labels = Vec::with_capacity(self.undo_labels.len());
        for (i, mut a) in self.undo.drain(..).enumerate() {
            let rev = self.undo_revs.get(i).copied();
            let lbl = self.undo_labels.get(i).cloned().flatten();
            let s = a.sheet_idx_mut();
            if *s != deleted_idx {
                if *s > deleted_idx {
                    *s -= 1;
                }
                a.remap_inner_on_sheet_deleted(deleted_idx);
                keep_undo.push(a);
                if let Some(r) = rev {
                    keep_undo_revs.push(r);
                }
                keep_undo_labels.push(lbl);
            }
        }
        self.undo = keep_undo;
        self.undo_revs = keep_undo_revs;
        self.undo_labels = keep_undo_labels;

        let mut keep_redo = Vec::with_capacity(self.redo.len());
        let mut keep_redo_revs = Vec::with_capacity(self.redo_revs.len());
        let mut keep_redo_labels = Vec::with_capacity(self.redo_labels.len());
        for (i, mut a) in self.redo.drain(..).enumerate() {
            let rev = self.redo_revs.get(i).copied();
            let lbl = self.redo_labels.get(i).cloned().flatten();
            let s = a.sheet_idx_mut();
            if *s != deleted_idx {
                if *s > deleted_idx {
                    *s -= 1;
                }
                a.remap_inner_on_sheet_deleted(deleted_idx);
                keep_redo.push(a);
                if let Some(r) = rev {
                    keep_redo_revs.push(r);
                }
                keep_redo_labels.push(lbl);
            }
        }
        self.redo = keep_redo;
        self.redo_revs = keep_redo_revs;
        self.redo_labels = keep_redo_labels;
    }

    /// Sayfa araya eklendiğinde (kopyalandığında) sonraki sayfa indekslerini +1 kaydırır.
    pub fn remap_on_sheet_inserted(&mut self, inserted_idx: usize) {
        for stack in [&mut self.undo, &mut self.redo] {
            for a in stack.iter_mut() {
                let s = a.sheet_idx_mut();
                if *s >= inserted_idx {
                    *s += 1;
                }
                a.remap_inner_on_sheet_inserted(inserted_idx);
            }
        }
    }

    /// Sayfa taşındığında (`from -> to`) tüm geri alma kayıtlarının sayfa indekslerini eşler.
    pub fn remap_on_sheet_moved(&mut self, from: usize, to: usize) {
        if from == to {
            return;
        }
        for stack in [&mut self.undo, &mut self.redo] {
            for a in stack.iter_mut() {
                let s = a.sheet_idx_mut();
                if *s == from {
                    *s = to;
                } else if from < to && *s > from && *s <= to {
                    *s -= 1;
                } else if to < from && *s >= to && *s < from {
                    *s += 1;
                }
                a.remap_inner_on_sheet_moved(from, to);
            }
        }
    }
}

impl UndoStack {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, action: UndoAction) {
        self.redo.clear();
        self.redo_revs.clear();
        self.redo_labels.clear();
        if self.undo.len() >= MAX_UNDO_HISTORY {
            self.undo.remove(0);
            if !self.undo_revs.is_empty() {
                self.undo_revs.remove(0);
            }
            if !self.undo_labels.is_empty() {
                self.undo_labels.remove(0);
            }
        }
        self.undo.push(action);
        self.undo_revs.push(self.cur_rev);
        self.undo_labels.push(None);
        self.cur_rev = self.next_rev;
        self.next_rev = self.next_rev.wrapping_add(1).max(1);
        self.enforce_memory_budget();
    }

    /// En son eklenen geri alma kaydına özel Türkçe etiket atar (ör. `"Otomatik Toplam"`, `"Yapıştır"`).
    pub fn set_last_label(&mut self, label: impl Into<String>) {
        if let Some(slot) = self.undo_labels.last_mut() {
            *slot = Some(label.into());
        }
    }

    /// Bellek bütçesini (`MAX_UNDO_BYTES = 64 MiB`) aşan en eski geri alma kayıtlarını kademeli olarak tahliye eder.
    /// En az 1 kayıt korunur böylece son işlem her zaman geri alınabilir.
    fn enforce_memory_budget(&mut self) {
        let mut total = self.heap_bytes();
        while total > MAX_UNDO_BYTES && self.undo.len() > 1 {
            let removed = self.undo.remove(0);
            if !self.undo_revs.is_empty() {
                self.undo_revs.remove(0);
            }
            if !self.undo_labels.is_empty() {
                self.undo_labels.remove(0);
            }
            total = total.saturating_sub(removed.heap_bytes());
        }
        while total > MAX_UNDO_BYTES && self.redo.len() > 1 {
            let removed = self.redo.remove(0);
            if !self.redo_revs.is_empty() {
                self.redo_revs.remove(0);
            }
            if !self.redo_labels.is_empty() {
                self.redo_labels.remove(0);
            }
            total = total.saturating_sub(removed.heap_bytes());
        }
    }

    /// En son `DeleteRows` veya `InsertRow` kaydının formül kaydırma sonrası durumunu günceller (Redo tutarlılığı).
    pub fn set_last_after_formulas(&mut self, formulas: Vec<((u32, u32), String)>) {
        if let Some(last) = self.undo.last_mut() {
            match last {
                UndoAction::DeleteRows { after_formulas, .. }
                | UndoAction::InsertRow { after_formulas, .. } => {
                    *after_formulas = formulas;
                }
                _ => {}
            }
        }
        self.enforce_memory_budget();
    }

    /// En son yapısal kaydın (satır/sütun ekle-sil) tüm sayfalardaki formül ve tanımlı ad sonrası durumunu kaydeder.
    pub fn set_last_after_all_formulas(
        &mut self,
        all_formulas: Vec<(usize, Vec<((u32, u32), String)>)>,
        defined_names: BTreeMap<String, String>,
    ) {
        if let Some(last) = self.undo.last_mut() {
            match last {
                UndoAction::DeleteRows {
                    after_all_formulas,
                    after_defined_names,
                    ..
                }
                | UndoAction::InsertRow {
                    after_all_formulas,
                    after_defined_names,
                    ..
                }
                | UndoAction::InsertCol {
                    after_all_formulas,
                    after_defined_names,
                    ..
                }
                | UndoAction::DeleteCol {
                    after_all_formulas,
                    after_defined_names,
                    ..
                } => {
                    *after_all_formulas = all_formulas;
                    *after_defined_names = defined_names;
                }
                _ => {}
            }
        }
        self.enforce_memory_budget();
    }

    /// En son `DeleteRows` kaydının çapraz sayfa koşullu biçimlendirme anlık görüntülerini günceller.
    pub fn patch_last_row_delete_cond_formats(
        &mut self,
        prev: Vec<(usize, Vec<CondFormatRule>)>,
        after: Vec<(usize, Vec<CondFormatRule>)>,
    ) {
        if let Some(UndoAction::DeleteRows {
            prev_all_cond_formats,
            after_all_cond_formats,
            ..
        }) = self.undo.last_mut()
        {
            *prev_all_cond_formats = prev;
            *after_all_cond_formats = after;
        }
        self.enforce_memory_budget();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    /// En son yapılandan başlayarak en fazla `max` adet Geri Al işlem etiketini döndürür.
    pub fn undo_labels(&self, max: usize) -> Vec<String> {
        let len = self.undo.len();
        let take = len.min(max);
        let mut out = Vec::with_capacity(take);
        for i in (len - take..len).rev() {
            let lbl = self
                .undo_labels
                .get(i)
                .and_then(|o| o.clone())
                .unwrap_or_else(|| self.undo[i].label_tr());
            out.push(lbl);
        }
        out
    }

    /// En son geri alınandan başlayarak en fazla `max` adet Yinele işlem etiketini döndürür.
    pub fn redo_labels(&self, max: usize) -> Vec<String> {
        let len = self.redo.len();
        let take = len.min(max);
        let mut out = Vec::with_capacity(take);
        for i in (len - take..len).rev() {
            let lbl = self
                .redo_labels
                .get(i)
                .and_then(|o| o.clone())
                .unwrap_or_else(|| self.redo[i].label_tr());
            out.push(lbl);
        }
        out
    }

    pub fn current_rev(&self) -> u64 {
        self.cur_rev
    }

    pub fn pop_undo(&mut self) -> Option<UndoAction> {
        let act = self.undo.pop()?;
        let lbl = self.undo_labels.pop().unwrap_or(None);
        self.redo_labels.push(lbl);
        self.redo_revs.push(self.cur_rev);
        self.cur_rev = self.undo_revs.pop().unwrap_or(0);
        Some(act)
    }

    pub fn push_redo(&mut self, action: UndoAction) {
        if self.redo.len() >= MAX_UNDO_HISTORY {
            self.redo.remove(0);
            if !self.redo_revs.is_empty() {
                self.redo_revs.remove(0);
            }
            if !self.redo_labels.is_empty() {
                self.redo_labels.remove(0);
            }
        }
        self.redo.push(action);
        if self.redo_labels.len() < self.redo.len() {
            self.redo_labels.push(None);
        }
        self.enforce_memory_budget();
    }

    pub fn pop_redo(&mut self) -> Option<UndoAction> {
        let act = self.redo.pop()?;
        let lbl = self.redo_labels.pop().unwrap_or(None);
        self.undo_labels.push(lbl);
        self.undo_revs.push(self.cur_rev);
        self.cur_rev = self.redo_revs.pop().unwrap_or(self.cur_rev);
        Some(act)
    }

    pub fn push_undo_direct(&mut self, action: UndoAction) {
        if self.undo.len() >= MAX_UNDO_HISTORY {
            self.undo.remove(0);
            if !self.undo_revs.is_empty() {
                self.undo_revs.remove(0);
            }
            if !self.undo_labels.is_empty() {
                self.undo_labels.remove(0);
            }
        }
        self.undo.push(action);
        if self.undo_labels.len() < self.undo.len() {
            self.undo_labels.push(None);
        }
        self.enforce_memory_budget();
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.undo_revs.clear();
        self.redo_revs.clear();
        self.undo_labels.clear();
        self.redo_labels.clear();
        self.cur_rev = 0;
        self.next_rev = 1;
    }

    pub fn heap_bytes(&self) -> usize {
        self.undo
            .iter()
            .chain(self.redo.iter())
            .map(|a| a.heap_bytes())
            .sum()
    }
}
