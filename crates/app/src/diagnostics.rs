//! Gizlilik-korumalı (PII'sız) performans telemetrisi, çökme kancası (panic hook) ve
//! arayüz donma gözcüsü (`freeze watchdog`).
//!
//! `%LOCALAPPDATA%\AnvilGrid\diagnostics.log` dosyasına yalnızca anonim zamanlama, bellek
//! sayaçları, sürüm, aşama ve komut etiketleri yazar — ASLA hücre değeri, belge metni,
//! dosya adı veya kullanıcı verisi kaydetmez.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024; // 2 MiB
const FREEZE_THRESHOLD_MS: u64 = 5_000;
const SLOW_FRAME_THRESHOLD_MS: f64 = 100.0;
const SLOW_FRAME_RATE_LIMIT_MS: u64 = 2_000;
const SLOW_OP_THRESHOLD_MS: u128 = 250;
const SNAPSHOT_INTERVAL_MS: u64 = 300_000; // 5 dakika

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiPhase {
    Idle = 0,
    BgPoll = 1,
    Ribbon = 2,
    StatusBar = 3,
    Grid = 4,
    Popups = 5,
    Charts = 6,
    Dialogs = 7,
}

impl UiPhase {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::BgPoll,
            2 => Self::Ribbon,
            3 => Self::StatusBar,
            4 => Self::Grid,
            5 => Self::Popups,
            6 => Self::Charts,
            7 => Self::Dialogs,
            _ => Self::Idle,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::BgPoll => "bg_poll",
            Self::Ribbon => "ribbon",
            Self::StatusBar => "status_bar",
            Self::Grid => "grid",
            Self::Popups => "popups",
            Self::Charts => "charts",
            Self::Dialogs => "dialogs",
        }
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmdTag {
    None = 0,
    Edit = 1,
    Recalc = 2,
    Paste = 3,
    Save = 4,
    Open = 5,
    Sort = 6,
    Filter = 7,
    AutoRecover = 8,
    InsertRows = 9,
    Undo = 10,
    Redo = 11,
    DataTable = 12,
}

impl CmdTag {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Edit,
            2 => Self::Recalc,
            3 => Self::Paste,
            4 => Self::Save,
            5 => Self::Open,
            6 => Self::Sort,
            7 => Self::Filter,
            8 => Self::AutoRecover,
            9 => Self::InsertRows,
            10 => Self::Undo,
            11 => Self::Redo,
            12 => Self::DataTable,
            _ => Self::None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Edit => "edit",
            Self::Recalc => "recalc",
            Self::Paste => "paste",
            Self::Save => "save",
            Self::Open => "open",
            Self::Sort => "sort",
            Self::Filter => "filter",
            Self::AutoRecover => "autorecover",
            Self::InsertRows => "insert_rows",
            Self::Undo => "undo",
            Self::Redo => "redo",
            Self::DataTable => "data_table",
        }
    }
}

static PROCESS_START: OnceLock<Instant> = OnceLock::new();
static WATCHDOG_STARTED: OnceLock<()> = OnceLock::new();
static PANIC_HOOK_INSTALLED: OnceLock<()> = OnceLock::new();
static LOG_MUTEX: Mutex<()> = Mutex::new(());

static IN_UPDATE: AtomicBool = AtomicBool::new(false);
static UPDATE_START_MS: AtomicU64 = AtomicU64::new(0);
static CURRENT_PHASE: AtomicU8 = AtomicU8::new(UiPhase::Idle as u8);
static LAST_CMD_TAG: AtomicU8 = AtomicU8::new(CmdTag::None as u8);
static LAST_SLOW_FRAME_MS: AtomicU64 = AtomicU64::new(0);
static LAST_SNAPSHOT_MS: AtomicU64 = AtomicU64::new(0);

#[inline]
fn monotonic_ms() -> u64 {
    let start = PROCESS_START.get_or_init(Instant::now);
    start.elapsed().as_millis() as u64
}

#[inline]
fn unix_ts_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn diagnostics_log_path() -> PathBuf {
    crate::persistence::app_data_dir().join("diagnostics.log")
}

/// Boyut sınırlı (`<= 2 MB`, 1 yedek `.1`) günlük satırı ekler.
pub fn append_log_line_to(path: &Path, line: &str) {
    let _guard = match LOG_MUTEX.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    if let Ok(meta) = fs::metadata(path) {
        if meta.len() >= MAX_LOG_BYTES {
            let backup = PathBuf::from(format!("{}.1", path.display()));
            let _ = fs::remove_file(&backup);
            let _ = fs::rename(path, &backup);
        }
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{}", line);
    }
}

fn log_event(line: &str) {
    if cfg!(test) {
        return;
    }
    append_log_line_to(&diagnostics_log_path(), line);
}

#[inline]
pub fn begin_frame() {
    let now = monotonic_ms();
    UPDATE_START_MS.store(now, Ordering::Relaxed);
    CURRENT_PHASE.store(UiPhase::BgPoll as u8, Ordering::Relaxed);
    IN_UPDATE.store(true, Ordering::Release);
}

#[inline]
pub fn set_phase(phase: UiPhase) {
    CURRENT_PHASE.store(phase as u8, Ordering::Relaxed);
}

#[inline]
pub fn end_frame() {
    IN_UPDATE.store(false, Ordering::Release);
    CURRENT_PHASE.store(UiPhase::Idle as u8, Ordering::Relaxed);
}

#[inline]
pub fn set_last_cmd(tag: CmdTag) {
    LAST_CMD_TAG.store(tag as u8, Ordering::Relaxed);
}

/// Çökme durumunda sürüm, iş parçacığı, arayüz aşaması ve kaynak konumunu gizlilik-korumalı kaydeder.
pub fn install_panic_hook() {
    PANIC_HOOK_INSTALLED.get_or_init(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let thread_name = std::thread::current()
                .name()
                .unwrap_or("unnamed")
                .to_string();
            let phase = UiPhase::from_u8(CURRENT_PHASE.load(Ordering::Relaxed)).as_str();
            let cmd = CmdTag::from_u8(LAST_CMD_TAG.load(Ordering::Relaxed)).as_str();
            let loc = info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                .unwrap_or_else(|| "unknown".to_string());
            let raw_msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                "non-string panic payload".to_string()
            };
            let clean_msg: String = raw_msg
                .chars()
                .take(240)
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect();
            let line = format!(
                "[ts={}] PANIC version={} thread={} phase={} cmd={} loc={} msg={}",
                unix_ts_secs(),
                crate::updater::CURRENT_VERSION,
                thread_name,
                phase,
                cmd,
                loc,
                clean_msg
            );
            log_event(&line);
            prev(info);
        }));
    });
}

/// 1 saniyede bir kilit-serbest atomikleri kontrol eden hafif donma gözcüsü (`> 5000 ms` -> 1 kez kayıt).
pub fn start_freeze_watchdog() {
    if cfg!(test) {
        return;
    }
    WATCHDOG_STARTED.get_or_init(|| {
        let _ = PROCESS_START.get_or_init(Instant::now);
        let _ = std::thread::Builder::new()
            .name("anvilgrid-freeze-watchdog".to_string())
            .spawn(|| {
                let mut reported_start_ms: u64 = u64::MAX;
                loop {
                    std::thread::sleep(Duration::from_secs(1));
                    if !IN_UPDATE.load(Ordering::Acquire) {
                        continue;
                    }
                    let start_ms = UPDATE_START_MS.load(Ordering::Relaxed);
                    let elapsed = monotonic_ms().saturating_sub(start_ms);
                    if elapsed > FREEZE_THRESHOLD_MS && reported_start_ms != start_ms {
                        reported_start_ms = start_ms;
                        let phase =
                            UiPhase::from_u8(CURRENT_PHASE.load(Ordering::Relaxed)).as_str();
                        let cmd = CmdTag::from_u8(LAST_CMD_TAG.load(Ordering::Relaxed)).as_str();
                        let line = format!(
                            "[ts={}] UI_FREEZE_DETECTED version={} phase={} cmd={} elapsed_ms={}",
                            unix_ts_secs(),
                            crate::updater::CURRENT_VERSION,
                            phase,
                            cmd,
                            elapsed
                        );
                        log_event(&line);
                    }
                }
            });
    });
}

/// Kare süresi `> 100 ms` olduğunda hız-sınırlı olarak aşama kırılımını kaydeder.
pub fn record_frame_timing(
    total_ms: f64,
    bg_poll_ms: f64,
    ribbon_ms: f64,
    status_bar_ms: f64,
    grid_ms: f64,
    dialogs_ms: f64,
) {
    if total_ms <= SLOW_FRAME_THRESHOLD_MS {
        return;
    }
    let now = monotonic_ms();
    let prev = LAST_SLOW_FRAME_MS.load(Ordering::Relaxed);
    if now.saturating_sub(prev) < SLOW_FRAME_RATE_LIMIT_MS {
        return;
    }
    if LAST_SLOW_FRAME_MS
        .compare_exchange(prev, now, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    let cmd = CmdTag::from_u8(LAST_CMD_TAG.load(Ordering::Relaxed)).as_str();
    let line = format!(
        "[ts={}] SLOW_FRAME version={} total_ms={:.1} bg_poll_ms={:.1} ribbon_ms={:.1} status_bar_ms={:.1} grid_ms={:.1} dialogs_ms={:.1} last_cmd={}",
        unix_ts_secs(),
        crate::updater::CURRENT_VERSION,
        total_ms,
        bg_poll_ms,
        ribbon_ms,
        status_bar_ms,
        grid_ms,
        dialogs_ms,
        cmd
    );
    log_event(&line);
}

/// `> 250 ms` süren işlemleri (`recalc`, `open`, `save`, `autorecover`, `paste`, `sort`, `filter`) kaydeder.
pub fn record_op_timing(op_name: &'static str, elapsed_ms: u128, extra_metrics: &str) {
    if elapsed_ms <= SLOW_OP_THRESHOLD_MS {
        return;
    }
    let line = format!(
        "[ts={}] SLOW_OP version={} op={} elapsed_ms={} {}",
        unix_ts_secs(),
        crate::updater::CURRENT_VERSION,
        op_name,
        elapsed_ms,
        extra_metrics
    );
    log_event(&line);
}

/// 5 dakikada bir anonim bellek ve önbellek sağlık özetini kaydeder.
pub fn maybe_record_periodic_snapshot(
    physical_mb: f64,
    wb_heap_mb: f64,
    undo_bytes: usize,
    undo_len: usize,
    formula_count: usize,
    image_tex_count: usize,
) {
    let now = monotonic_ms();
    let prev = LAST_SNAPSHOT_MS.load(Ordering::Relaxed);
    if prev != 0 && now.saturating_sub(prev) < SNAPSHOT_INTERVAL_MS {
        return;
    }
    if LAST_SNAPSHOT_MS
        .compare_exchange(prev, now, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    let line = format!(
        "[ts={}] HEALTH_SNAPSHOT version={} physical_mb={:.1} wb_heap_mb={:.2} undo_bytes={} undo_len={} formula_count={} image_tex_count={}",
        unix_ts_secs(),
        crate::updater::CURRENT_VERSION,
        physical_mb,
        wb_heap_mb,
        undo_bytes,
        undo_len,
        formula_count,
        image_tex_count
    );
    log_event(&line);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_diagnostics_log_rotation_cap() {
        let dir = std::env::temp_dir().join(format!(
            "anvilgrid_diag_test_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        let log_path = dir.join("diagnostics.log");
        let backup_path = dir.join("diagnostics.log.1");
        let _ = fs::remove_file(&log_path);
        let _ = fs::remove_file(&backup_path);

        // Write just over 2 MiB to trigger rotation on the next append
        fs::write(&log_path, vec![b'A'; (MAX_LOG_BYTES as usize) + 16]).unwrap();
        append_log_line_to(&log_path, "[ts=1] TEST_ROTATE ok=true");

        assert!(backup_path.exists(), "diagnostics.log.1 yedek dosyası oluşmalı");
        let fresh = fs::read_to_string(&log_path).unwrap();
        assert!(fresh.contains("TEST_ROTATE"));
        assert!(fresh.len() < 1024);

        let _ = fs::remove_file(&log_path);
        let _ = fs::remove_file(&backup_path);
        let _ = fs::remove_dir(&dir);
    }
}
