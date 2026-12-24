//! `anvilgrid-io`: Çok formatlı akışlı (streaming) elektronik tablo G/Ç katmanı.
//!
//! Desteklenen formatlar:
//! - `.xlsx` / `.xlsm`: DOM oluşturmadan doğrudan sütun motoruna yazan `zip` + `quick-xml` akışı
//! - `.csv` / `.tsv`: `memmap2` tabanlı hızlı okuma, otomatik ayırıcı ve Türkçe `Windows-1254` / `UTF-8` algılama
//! - `.xls` / `.xlsb` / `.ods`: `calamine` adaptörü üzerinden geriye dönük klasik elektronik tablo uyumluluğu

pub mod csv_io;
pub mod html_export;
pub mod legacy_reader;
pub mod pdf_export;
pub mod xlsx_reader;
pub mod xlsx_writer;

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use thiserror::Error;

use anvilgrid_core::Workbook;

static ATOMIC_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Hedef dosyanın yanında benzersiz geçici dosya yolu üretir.
pub fn make_sibling_temp_path(path: &Path) -> PathBuf {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("anvilgrid_out");
    let pid = std::process::id();
    let seq = ATOMIC_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    parent.join(format!(".{fname}.anvilgrid.tmp.{pid}.{seq}.{ts}"))
}

/// Geçici dosyayı hedef dosyanın üzerine atomik olarak taşır (hedef dosyayı önceden ASLA silmez!).
#[cfg(windows)]
pub fn atomic_replace_file(tmp_path: &Path, target_path: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    const MOVEFILE_REPLACE_EXISTING: u32 = 0x0000_0001;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x0000_0008;
    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileExW(
            lp_existing_file_name: *const u16,
            lp_new_file_name: *const u16,
            dw_flags: u32,
        ) -> i32;
    }
    let src: Vec<u16> = tmp_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let dst: Vec<u16> = target_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let ok = unsafe {
        MoveFileExW(
            src.as_ptr(),
            dst.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok != 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(not(windows))]
pub fn atomic_replace_file(tmp_path: &Path, target_path: &Path) -> std::io::Result<()> {
    std::fs::rename(tmp_path, target_path)
}

/// Bayt dilimini kardeş geçici dosyaya `flush` + `sync_all` + atomik değiştirme ile yazar.
pub fn atomic_write_bytes(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp_path = make_sibling_temp_path(path);
    let write_res: std::io::Result<()> = (|| {
        let mut f = File::create(&tmp_path)?;
        f.write_all(data)?;
        f.flush()?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }
    if let Err(e) = atomic_replace_file(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }
    Ok(())
}

/// Kardeş geçici dosya oluşturup yazıcı fonksiyonu çalıştırır, `sync_all` sonrası atomik olarak hedefin yerine geçirir.
pub fn atomic_write_file<T, F>(path: &Path, write_fn: F) -> Result<T, IoError>
where
    F: FnOnce(&Path) -> Result<T, IoError>,
{
    let tmp_path = make_sibling_temp_path(path);
    match write_fn(&tmp_path) {
        Ok(val) => {
            if let Err(e) = atomic_replace_file(&tmp_path, path) {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(IoError::Io(e));
            }
            Ok(val)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp_path);
            Err(e)
        }
    }
}

#[derive(Debug, Error)]
pub enum IoError {
    #[error("Dosya G/Ç hatası: {0}")]
    Io(#[from] std::io::Error),
    #[error("ZIP arşiv hatası: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("XML ayrıştırma hatası: {0}")]
    Xml(String),
    #[error("CSV hatası: {0}")]
    Csv(#[from] csv::Error),
    #[error("Eski elektronik tablo/ODS okuma hatası: {0}")]
    Legacy(String),
    #[error("Desteklenmeyen dosya formatı: {0}")]
    UnsupportedFormat(String),
}

/// Opens any supported spreadsheet format (`.xlsx`, `.xlsm`, `.xlsb`, `.xls`, `.ods`, `.csv`, `.tsv`).
pub fn open_workbook(path: &Path) -> Result<Workbook, IoError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    match ext.as_str() {
        "xlsx" | "xlsm" => xlsx_reader::read_xlsx(path),
        "csv" | "tsv" | "txt" => csv_io::read_csv(path),
        "xls" | "xlsb" | "ods" => legacy_reader::read_legacy_excel(path),
        other => Err(IoError::UnsupportedFormat(other.to_string())),
    }
}

/// Saves the workbook based on file extension (`.xlsx` or `.csv`/`.tsv`).
pub fn save_workbook(wb: &Workbook, path: &Path) -> Result<(), IoError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("xlsx")
        .to_lowercase();

    match ext.as_str() {
        "csv" => csv_io::write_csv(wb, wb.active_sheet, path, b';', false),
        "tsv" => csv_io::write_csv(wb, wb.active_sheet, path, b'\t', false),
        "pdf" => {
            let ps = &wb.sheets[wb.active_sheet].page_setup;
            let opts = html_export::ExcelPrintOptions {
                scope: html_export::ExcelPrintScope::ActiveSheet,
                scaling: if ps.fit_to_width {
                    html_export::ExcelPrintScaling::FitAllColumnsOnePage
                } else {
                    html_export::ExcelPrintScaling::NoScaling
                },
                visible_only: true,
                print_gridlines: ps.print_gridlines,
                ..Default::default()
            };
            pdf_export::export_excel_print_pdf(wb, wb.active_sheet, path, &opts).map(|_| ())
        }
        _ => xlsx_writer::write_xlsx(wb, path),
    }
}

/// Exports ONLY currently visible (filtered) rows of the active sheet to `.xlsx` or `.csv`.
pub fn export_visible_rows(wb: &Workbook, sheet_idx: usize, path: &Path) -> Result<(), IoError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("xlsx")
        .to_lowercase();

    match ext.as_str() {
        "csv" => csv_io::write_csv(wb, sheet_idx, path, b';', true),
        "tsv" => csv_io::write_csv(wb, sheet_idx, path, b'\t', true),
        _ => xlsx_writer::export_visible_xlsx(wb, sheet_idx, path),
    }
}

/// Aktif sayfayı yazdırılabilir / PDF'e dönüştürülebilir tek dosya HTML5 raporu olarak dışa aktarır.
pub fn export_html_report(
    wb: &Workbook,
    sheet_idx: usize,
    path: &Path,
    visible_only: bool,
) -> Result<usize, IoError> {
    html_export::export_sheet_html(wb, sheet_idx, path, visible_only)
}

/// Yazdırma seçenekleriyle doğrudan yerel çok sayfalı `.pdf` dosyası üretir.
pub fn export_excel_pdf(
    wb: &Workbook,
    sheet_idx: usize,
    path: &Path,
    opts: &html_export::ExcelPrintOptions,
) -> Result<usize, IoError> {
    pdf_export::export_excel_print_pdf(wb, sheet_idx, path, opts)
}

/// Yazdırma seçenekleriyle (kapsam, ölçekleme, başlıklar, siyah-beyaz, otomatik yazdır) HTML üretir.
pub fn export_excel_print(
    wb: &Workbook,
    sheet_idx: usize,
    path: &Path,
    opts: &html_export::ExcelPrintOptions,
) -> Result<usize, IoError> {
    html_export::export_excel_print_html(wb, sheet_idx, path, opts)
}
