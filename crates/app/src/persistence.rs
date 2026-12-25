//! Son Kullanılan Dosyalar (`recent_files.json`) ve Otomatik Kurtarma (`autorecover.xlsx`) modülü.
//!
//! `%LOCALAPPDATA%\AnvilGrid` altında hafif JSON ve kurtarma yedeği saklar;
//! temiz çıkışta veya kullanıcı kaydettiğinde kurtarma yedeğini otomatik siler.

use std::path::{Path, PathBuf};

use anvilgrid_core::Workbook;
use serde::{Deserialize, Serialize};

use crate::theme::ThemeMode;

const MAX_RECENT_FILES: usize = 12;
pub const MAX_SETTINGS_FILE_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_SAVED_CELL_STYLES: usize = 24;

/// Gelişmiş: Enter tuşuna basınca seçimin hareket edeceği yön.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum EnterMoveDirection {
    #[default]
    Down,
    Right,
    Up,
    Left,
    None,
}

impl EnterMoveDirection {
    pub const ALL: &'static [EnterMoveDirection] = &[
        EnterMoveDirection::Down,
        EnterMoveDirection::Right,
        EnterMoveDirection::Up,
        EnterMoveDirection::Left,
        EnterMoveDirection::None,
    ];

    pub fn label_tr(self) -> &'static str {
        match self {
            EnterMoveDirection::Down => "Aşağı (Varsayılan)",
            EnterMoveDirection::Right => "Sağa",
            EnterMoveDirection::Up => "Yukarı",
            EnterMoveDirection::Left => "Sola",
            EnterMoveDirection::None => "Hareket Etme (Aynı Hücre)",
        }
    }
}

/// Formüller: Çalışma kitabı hesaplama modu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CalcMode {
    #[default]
    Automatic,
    Manual,
}

impl CalcMode {
    pub fn label_tr(self) -> &'static str {
        match self {
            CalcMode::Automatic => "Otomatik (Değişiklikte anında DAG hesapla)",
            CalcMode::Manual => "El İle (Yalnızca F9 veya Şimdi Hesapla ile)",
        }
    }
}

/// Kaydet: Varsayılan dosya kaydetme biçimi.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DefaultSaveFormat {
    #[default]
    Xlsx,
    Csv,
}

impl DefaultSaveFormat {
    pub fn label_tr(self) -> &'static str {
        match self {
            DefaultSaveFormat::Xlsx => "Elektronik Tablo Çalışma Kitabı (*.xlsx)",
            DefaultSaveFormat::Csv => "UTF-8 Virgül/Noktalı Virgül Ayrılmış (*.csv)",
        }
    }
}

/// Kullanıcının `settings.json`'a kalıcı kaydettiği özel hücre stili / sayı biçimi şablonu.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedCellStylePreset {
    pub name: String,
    pub style: anvilgrid_core::CellStyle,
}

/// Kalıcı kullanıcı ayarları (`%LOCALAPPDATA%\AnvilGrid\settings.json`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    // Genel & Tema
    pub theme: ThemeMode,
    pub default_font_name: String,
    pub default_font_size: u8,
    pub default_sheet_count: usize,
    pub default_zoom_pct: u16,
    // Formüller
    pub turkish_formulas: bool,
    pub calc_mode: CalcMode,
    pub formula_autocomplete: bool,
    pub show_formulas: bool,
    // Kaydet & Kurtarma
    pub default_save_format: DefaultSaveFormat,
    pub autorecover_enabled: bool,
    pub autorecover_minutes: u32,
    pub prompt_save_on_close: bool,
    // Gelişmiş
    pub enter_move_dir: EnterMoveDirection,
    pub enable_fill_handle_and_drag: bool,
    pub show_gridlines: bool,
    pub show_headers: bool,
    pub show_formula_bar: bool,
    pub show_status_bar: bool,
    // v9.4.0 Aşama C: Çapraz odak, Formül Koruması ve Özelleştirilebilir QAT
    pub highlight_active_crosshair: bool,
    pub formula_overwrite_guard: bool,
    pub pinned_qat_actions: Vec<String>,
    // v9.5.0: Kayıtlı Özel Hücre Stilleri & Muhasebe Sayı Biçimi Kütüphanesi
    #[serde(default)]
    pub saved_cell_styles: Vec<SavedCellStylePreset>,
    // Güncellemeler
    pub auto_check_updates: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark,
            default_font_name: "Segoe UI".to_string(),
            default_font_size: 11,
            default_sheet_count: 1,
            default_zoom_pct: 100,
            turkish_formulas: true,
            calc_mode: CalcMode::Automatic,
            formula_autocomplete: true,
            show_formulas: false,
            default_save_format: DefaultSaveFormat::Xlsx,
            autorecover_enabled: true,
            autorecover_minutes: 3,
            prompt_save_on_close: true,
            enter_move_dir: EnterMoveDirection::Down,
            enable_fill_handle_and_drag: true,
            show_gridlines: true,
            show_headers: true,
            show_formula_bar: true,
            show_status_bar: true,
            highlight_active_crosshair: false,
            formula_overwrite_guard: false,
            pinned_qat_actions: Vec::new(),
            saved_cell_styles: Vec::new(),
            auto_check_updates: true,
        }
    }
}

fn settings_path() -> PathBuf {
    app_data_dir().join("settings.json")
}

/// Deserialized kullanıcı ayarlarını bozuk/aşırı değerlere karşı güvenli sınırlara getirir.
pub fn sanitize_settings(s: &mut AppSettings) {
    s.default_font_size = s.default_font_size.clamp(6, 72);
    s.default_sheet_count = s.default_sheet_count.clamp(1, 32);
    s.default_zoom_pct = s.default_zoom_pct.clamp(50, 400);
    s.autorecover_minutes = s.autorecover_minutes.clamp(1, 120);
    if s.default_font_name.trim().is_empty() {
        s.default_font_name = "Segoe UI".to_string();
    } else if s.default_font_name.chars().count() > 64 {
        s.default_font_name = s.default_font_name.chars().take(64).collect();
    }
    if s.pinned_qat_actions.len() > 24 {
        s.pinned_qat_actions.truncate(24);
    }

    let mut clean_styles: Vec<SavedCellStylePreset> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for mut preset in std::mem::take(&mut s.saved_cell_styles) {
        let trimmed = preset.name.trim();
        if trimmed.is_empty() {
            continue;
        }
        let clean_name: String = trimmed.chars().take(32).collect();
        let low = anvilgrid_core::lower_tr_str(&clean_name);
        if !seen.insert(low) {
            continue;
        }
        preset.name = clean_name;
        preset.style.font_size = preset.style.font_size.clamp(6, 72);
        if preset.style.font_name.chars().count() > 64 {
            preset.style.font_name = preset.style.font_name.chars().take(64).collect();
        }
        if let anvilgrid_core::NumberFormat::Custom(ref mut fmt) = preset.style.num_fmt {
            if fmt.chars().count() > 128 {
                *fmt = fmt.chars().take(128).collect();
            }
        }
        clean_styles.push(preset);
        if clean_styles.len() >= MAX_SAVED_CELL_STYLES {
            break;
        }
    }
    s.saved_cell_styles = clean_styles;
}

/// Ham `settings.json` metnini UTF-8 BOM temizliği, boyut sınırı ve alan doğrulamasıyla güvenli biçimde ayrıştırır.
pub fn parse_settings_json(raw: &str) -> AppSettings {
    if raw.len() as u64 > MAX_SETTINGS_FILE_BYTES {
        return AppSettings::default();
    }
    let clean = raw.strip_prefix('\u{FEFF}').unwrap_or(raw);
    let mut settings: AppSettings = serde_json::from_str(clean).unwrap_or_default();
    sanitize_settings(&mut settings);
    settings
}

pub fn load_settings() -> AppSettings {
    if cfg!(test) {
        return AppSettings::default();
    }
    let p = settings_path();
    let Ok(meta) = std::fs::metadata(&p) else {
        return AppSettings::default();
    };
    if meta.len() > MAX_SETTINGS_FILE_BYTES {
        return AppSettings::default();
    }
    let Ok(raw) = std::fs::read_to_string(&p) else {
        return AppSettings::default();
    };
    parse_settings_json(&raw)
}

pub fn save_settings(settings: &AppSettings) {
    if cfg!(test) {
        return;
    }
    if let Ok(json) = serde_json::to_string_pretty(settings) {
        let _ = anvilgrid_io::atomic_write_bytes(&settings_path(), json.as_bytes());
    }
}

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

pub fn load_recent_files() -> Vec<PathBuf> {
    if cfg!(test) {
        return Vec::new();
    }
    let p = recent_files_path();
    let Ok(raw) = std::fs::read_to_string(&p) else {
        return Vec::new();
    };
    let clean = raw.strip_prefix('\u{FEFF}').unwrap_or(&raw);
    let list: Vec<PathBuf> = serde_json::from_str(clean).unwrap_or_default();
    list.into_iter().take(MAX_RECENT_FILES).collect()
}

pub fn save_recent_files(list: &[PathBuf]) {
    if cfg!(test) {
        return;
    }
    if let Ok(json) = serde_json::to_string_pretty(list) {
        let _ = anvilgrid_io::atomic_write_bytes(&recent_files_path(), json.as_bytes());
    }
}

pub fn record_recent_file(list: &mut Vec<PathBuf>, path: &Path) {
    let p_buf = path.to_path_buf();
    list.retain(|existing| existing != &p_buf);
    list.insert(0, p_buf);
    list.truncate(MAX_RECENT_FILES);
    save_recent_files(list);
}

pub fn save_autorecover_snapshot_in_dir(
    wb: &Workbook,
    dir: &Path,
) -> Result<AutoRecoverInfo, String> {
    let _ = std::fs::create_dir_all(dir);
    let target = dir.join("autorecover.xlsx");
    let meta_p = dir.join("autorecover.json");
    let tmp = anvilgrid_io::make_sibling_temp_path(&target);
    if let Err(e) = anvilgrid_io::save_workbook(wb, &tmp) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    if let Err(e) = anvilgrid_io::atomic_replace_file(&tmp, &target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.to_string());
    }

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
        let _ = anvilgrid_io::atomic_write_bytes(&meta_p, json.as_bytes());
    }
    Ok(info)
}

pub fn check_autorecover_in_dir(dir: &Path) -> Option<AutoRecoverInfo> {
    let meta_p = dir.join("autorecover.json");
    let meta_stat = std::fs::metadata(&meta_p).ok()?;
    if meta_stat.len() == 0 || meta_stat.len() > MAX_SETTINGS_FILE_BYTES {
        let _ = std::fs::remove_file(&meta_p);
        return None;
    }
    let raw = std::fs::read_to_string(&meta_p).ok()?;
    let info: AutoRecoverInfo = match serde_json::from_str(&raw) {
        Ok(i) => i,
        Err(_) => {
            let _ = std::fs::remove_file(&meta_p);
            return None;
        }
    };
    // Güvenlik: yedek dosya kesinlikle `dir/autorecover.xlsx` olmalı ve 0 bayttan büyük olmalıdır!
    let expected_dir = std::fs::canonicalize(dir).ok()?;
    let expected_backup = expected_dir.join("autorecover.xlsx");
    let resolved_backup = match std::fs::canonicalize(&info.backup_path) {
        Ok(p) => p,
        Err(_) => {
            let _ = std::fs::remove_file(&meta_p);
            return None;
        }
    };
    if resolved_backup != expected_backup {
        let _ = std::fs::remove_file(&meta_p);
        return None;
    }
    let backup_len = std::fs::metadata(&resolved_backup)
        .map(|m| m.len())
        .unwrap_or(0);
    if backup_len == 0 {
        let _ = std::fs::remove_file(&meta_p);
        let _ = std::fs::remove_file(&resolved_backup);
        return None;
    }
    Some(info)
}

pub fn clear_autorecover_in_dir(dir: &Path) {
    let _ = std::fs::remove_file(dir.join("autorecover.xlsx"));
    let _ = std::fs::remove_file(dir.join("autorecover.json"));
}

pub fn save_autorecover_snapshot(wb: &Workbook) -> Result<AutoRecoverInfo, String> {
    save_autorecover_snapshot_in_dir(wb, &app_data_dir())
}

pub fn check_autorecover_available() -> Option<AutoRecoverInfo> {
    check_autorecover_in_dir(&app_data_dir())
}

pub fn clear_autorecover() {
    clear_autorecover_in_dir(&app_data_dir());
}
