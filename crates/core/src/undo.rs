use serde::{Deserialize, Serialize};
use std::io::{Read, Seek, SeekFrom, Write};
use tempfile::NamedTempFile;

use crate::column::CellValue;
use crate::style::StyleId;

/// Threshold above which bulk-deleted row snapshots spill from RAM to an LZ4-compressed temp file.
/// Prevents Undo from ever ballooning RAM like MS Excel!
const SPILL_TO_DISK_ROW_THRESHOLD: usize = 25_000;
const MAX_UNDO_HISTORY: usize = 50;

#[derive(Serialize, Deserialize)]
pub struct DeletedRowSnapshot {
    pub row_index: u32,
    pub cells: Vec<(u32, CellValue, StyleId)>,
}

#[derive(Debug)]
pub enum BulkStorage {
    InMemory(Vec<u8>),
    OnDisk(NamedTempFile),
}

impl BulkStorage {
    pub fn store(rows: &[DeletedRowSnapshot]) -> std::io::Result<Self> {
        let raw = bincode::serialize(rows)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        let compressed = lz4_flex::compress_prepend_size(&raw);
        if rows.len() >= SPILL_TO_DISK_ROW_THRESHOLD {
            let mut file = NamedTempFile::new()?;
            file.write_all(&compressed)?;
            file.flush()?;
            Ok(BulkStorage::OnDisk(file))
        } else {
            Ok(BulkStorage::InMemory(compressed))
        }
    }

    pub fn load(&mut self) -> std::io::Result<Vec<DeletedRowSnapshot>> {
        let compressed = match self {
            BulkStorage::InMemory(bytes) => bytes.clone(),
            BulkStorage::OnDisk(file) => {
                file.seek(SeekFrom::Start(0))?;
                let mut buf = Vec::new();
                file.read_to_end(&mut buf)?;
                buf
            }
        };
        let raw = lz4_flex::decompress_size_prepended(&compressed)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        bincode::deserialize(&raw)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
    }

    pub fn heap_bytes(&self) -> usize {
        match self {
            BulkStorage::InMemory(b) => b.capacity(),
            BulkStorage::OnDisk(_) => 0,
        }
    }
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
    DeleteRows {
        sheet_idx: usize,
        deleted_indices: Vec<u32>,
        storage: BulkStorage,
    },
    InsertRow {
        sheet_idx: usize,
        at_row: usize,
    },
}

#[derive(Debug, Default)]
pub struct UndoStack {
    undo: Vec<UndoAction>,
    redo: Vec<UndoAction>,
}

impl UndoStack {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, action: UndoAction) {
        self.redo.clear();
        if self.undo.len() >= MAX_UNDO_HISTORY {
            self.undo.remove(0);
        }
        self.undo.push(action);
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn pop_undo(&mut self) -> Option<UndoAction> {
        self.undo.pop()
    }

    pub fn push_redo(&mut self, action: UndoAction) {
        self.redo.push(action);
    }

    pub fn pop_redo(&mut self) -> Option<UndoAction> {
        self.redo.pop()
    }

    pub fn push_undo_direct(&mut self, action: UndoAction) {
        self.undo.push(action);
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    pub fn heap_bytes(&self) -> usize {
        self.undo
            .iter()
            .chain(self.redo.iter())
            .map(|a| match a {
                UndoAction::DeleteRows {
                    deleted_indices,
                    storage,
                    ..
                } => deleted_indices.capacity() * 4 + storage.heap_bytes(),
                UndoAction::SetCellsBatch { changes, .. } => changes.capacity() * 64,
                _ => 64,
            })
            .sum()
    }
}
