//! Son Kullanılan Dosyalar (`recent_files.json`) ve Otomatik Kurtarma (`autorecover.xlsx`) modülü.
//!
//! `%LOCALAPPDATA%\AnvilGrid` altında hafif JSON ve kurtarma yedeği saklar;
//! temiz çıkışta veya kullanıcı kaydettiğinde kurtarma yedeğini otomatik siler.

use std::path::{Path, PathBuf};

use anvilgrid_core::Workbook;
use serde::{Deserialize, Serialize};

const MAX_RECENT_FILES: usize = 12;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AutoRecoverInfo {
    pub backup_path: PathBuf,
    pub original_name: String,
    pub saved_at: String,
}

pub fn app_data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("AnvilGrid");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn recent_files_path() -> PathBuf {
    app_data_dir().join("recent_files.json")
}

fn autorecover_xlsx_path() -> PathBuf {
    app_data_dir().join("autorecover.xlsx")
}

fn autorecover_meta_path() -> PathBuf {
    app_data_dir().join("autorecover.json")
}

pub fn load_recent_files() -> Vec<PathBuf> {
    let p = recent_files_path();
    let Ok(raw) = std::fs::read_to_string(&p) else {
        return Vec::new();
    };
    let list: Vec<PathBuf> = serde_json::from_str(&raw).unwrap_or_default();
    list.into_iter().take(MAX_RECENT_FILES).collect()
}

pub fn save_recent_files(list: &[PathBuf]) {
    if let Ok(json) = serde_json::to_string_pretty(list) {
        let _ = std::fs::write(recent_files_path(), json);
    }
}

pub fn record_recent_file(list: &mut Vec<PathBuf>, path: &Path) {
    let p_buf = path.to_path_buf();
    list.retain(|existing| existing != &p_buf);
    list.insert(0, p_buf);
    list.truncate(MAX_RECENT_FILES);
    save_recent_files(list);
}

pub fn save_autorecover_snapshot(wb: &Workbook) -> Result<AutoRecoverInfo, String> {
    let target = autorecover_xlsx_path();
    let tmp = app_data_dir().join("autorecover.tmp.xlsx");
    anvilgrid_io::save_workbook(wb, &tmp).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&target);
    std::fs::rename(&tmp, &target).map_err(|e| e.to_string())?;

    let original_name = wb
        .file_path
        .as_ref()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("Kitap1")
        .to_string();
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let now = format!("Oturum #{}", secs % 100_000);
    let info = AutoRecoverInfo {
        backup_path: target,
        original_name,
        saved_at: now,
    };
    if let Ok(json) = serde_json::to_string_pretty(&info) {
        let _ = std::fs::write(autorecover_meta_path(), json);
    }
    Ok(info)
}

pub fn check_autorecover_available() -> Option<AutoRecoverInfo> {
    let meta_p = autorecover_meta_path();
    let raw = std::fs::read_to_string(&meta_p).ok()?;
    let info: AutoRecoverInfo = serde_json::from_str(&raw).ok()?;
    if info.backup_path.exists() {
        Some(info)
    } else {
        let _ = std::fs::remove_file(&meta_p);
        None
    }
}

pub fn clear_autorecover() {
    let _ = std::fs::remove_file(autorecover_xlsx_path());
    let _ = std::fs::remove_file(autorecover_meta_path());
}
