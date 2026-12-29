//! `anvilgrid-io`: Çok formatlı akışlı (streaming) elektronik tablo G/Ç katmanı.
//!
//! Desteklenen formatlar:
//! - `.xlsx` / `.xlsm` / `.xltx` / `.xltm`: DOM oluşturmadan doğrudan sütun motoruna yazan `zip` + `quick-xml` akışı
//! - `.csv` / `.tsv` / `.txt` / `.prn`: `memmap2` tabanlı hızlı okuma, otomatik ayırıcı ve Türkçe `Windows-1254` / `UTF-8` algılama
//! - `.xls` / `.xlt` / `.xlsb` / `.ods`: `calamine` adaptörü + içerik koklamalı tam Excel uyumluluğu
//! - `.xml` (Excel 2003 SpreadsheetML) ve `.htm` / `.html` / `.mht` / `.mhtml` (HTML/MHTML tabloları)

pub mod csv_io;
pub mod excel_compat_reader;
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

/// Windows'ta 240+ karakterlik uzun yollar için `\\?\` (veya `\\?\UNC\`) öneki uygular.
#[cfg(windows)]
pub fn to_win32_long_path_if_needed(path: &Path) -> PathBuf {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    let orig_wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if orig_wide.len() >= 4
        && orig_wide[0] == b'\\' as u16
        && orig_wide[1] == b'\\' as u16
        && (orig_wide[2] == b'?' as u16 || orig_wide[2] == b'.' as u16)
        && orig_wide[3] == b'\\' as u16
    {
        return path.to_path_buf();
    }
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    };
    if abs.as_os_str().encode_wide().count() < 240 {
        return path.to_path_buf();
    }
    let mut norm = PathBuf::new();
    for comp in abs.components() {
        match comp {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                norm.pop();
            }
            other => norm.push(other.as_os_str()),
        }
    }
    let mut wide: Vec<u16> = norm
        .as_os_str()
        .encode_wide()
        .map(|c| if c == b'/' as u16 { b'\\' as u16 } else { c })
        .collect();
    if wide.len() >= 4
        && wide[0] == b'\\' as u16
        && wide[1] == b'\\' as u16
        && (wide[2] == b'?' as u16 || wide[2] == b'.' as u16)
        && wide[3] == b'\\' as u16
    {
        return PathBuf::from(OsString::from_wide(&wide));
    }
    let mut prefixed = Vec::with_capacity(wide.len() + 8);
    if wide.len() >= 2 && wide[0] == b'\\' as u16 && wide[1] == b'\\' as u16 {
        for b in b"\\\\?\\UNC\\" {
            prefixed.push(*b as u16);
        }
        prefixed.extend_from_slice(&wide[2..]);
    } else {
        for b in b"\\\\?\\" {
            prefixed.push(*b as u16);
        }
        prefixed.append(&mut wide);
    }
    PathBuf::from(OsString::from_wide(&prefixed))
}

#[cfg(not(windows))]
pub fn to_win32_long_path_if_needed(path: &Path) -> PathBuf {
    path.to_path_buf()
}

/// Hedef dosyanın yanında kısa ve benzersiz geçici dosya yolu üretir (240+ karakterlik yollarda `\\?\` önekli).
pub fn make_sibling_temp_path(path: &Path) -> PathBuf {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let pid = std::process::id();
    let seq = ATOMIC_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".ag{pid}_{seq}.tmp"));
    to_win32_long_path_if_needed(&tmp)
}

/// Geçici dosyayı hedef dosyanın üzerine atomik olarak taşır (hedef dosyayı önceden ASLA silmez!).
/// Windows'ta paylaşım ihlali / erişim engeli (AV/Indexer/Excel kilidi) durumunda 4 kez (25–75 ms) yeniden dener.
#[cfg(windows)]
pub fn atomic_replace_file(tmp_path: &Path, target_path: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    const MOVEFILE_REPLACE_EXISTING: u32 = 0x0000_0001;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x0000_0008;
    const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileExW(
            lp_existing_file_name: *const u16,
            lp_new_file_name: *const u16,
            dw_flags: u32,
        ) -> i32;
    }
    let src_path = to_win32_long_path_if_needed(tmp_path);
    let dst_path = to_win32_long_path_if_needed(target_path);
    let src: Vec<u16> = src_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let dst: Vec<u16> = dst_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let backoffs_ms = [25u64, 50, 75];
    let mut last_err: Option<std::io::Error> = None;
    for attempt in 0..4 {
        let ok = unsafe {
            MoveFileExW(
                src.as_ptr(),
                dst.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if ok != 0 {
            return Ok(());
        }
        let err = std::io::Error::last_os_error();
        let is_lock = matches!(
            err.raw_os_error(),
            Some(ERROR_SHARING_VIOLATION) | Some(ERROR_ACCESS_DENIED)
        );
        last_err = Some(err);
        if !is_lock || attempt == 3 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(backoffs_ms[attempt]));
    }

    let err = last_err.unwrap_or_else(|| std::io::Error::other("Dosya değiştirilemedi"));
    if matches!(
        err.raw_os_error(),
        Some(ERROR_SHARING_VIOLATION) | Some(ERROR_ACCESS_DENIED)
    ) {
        return Err(std::io::Error::new(
            err.kind(),
            format!(
                "Hedef dosya başka bir program tarafından kilitli veya erişim engellendi ({}). Dosyayı kapatıp tekrar deneyin. [os error {}]",
                target_path.display(),
                err.raw_os_error().unwrap_or(0)
            ),
        ));
    }
    Err(err)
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

/// Opens any Excel-compatible spreadsheet format with smart content-sniffing:
/// `.xlsx`, `.xlsm`, `.xltx`, `.xltm`, `.xls`, `.xlt`, `.xlsb`, `.ods`, `.xml` (SpreadsheetML),
/// `.htm`, `.html`, `.mht`, `.mhtml`, `.csv`, `.tsv`, `.txt`, `.prn`, including disguised `.xls`/`.xlt`
/// files whose actual payload is ZIP/OOXML, Excel 2003 XML, HTML, MHTML, or CSV/TSV.
pub fn open_workbook(path: &Path) -> Result<Workbook, IoError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    match ext.as_str() {
        "xlsx" | "xlsm" | "xltx" | "xltm" => xlsx_reader::read_xlsx(path),
        "csv" | "tsv" | "txt" | "prn" => csv_io::read_csv(path),
        "xlsb" | "ods" => legacy_reader::read_legacy_excel(path),
        "xls" | "xlt" => open_xls_or_xlt_with_sniffing(path),
        "xml" => match excel_compat_reader::sniff_file_header(path)? {
            excel_compat_reader::SniffedFormat::Html => excel_compat_reader::read_html_table(path),
            excel_compat_reader::SniffedFormat::Mhtml => {
                excel_compat_reader::read_mhtml_table(path)
            }
            _ => excel_compat_reader::read_spreadsheetml_xml(path),
        },
        "htm" | "html" => match excel_compat_reader::sniff_file_header(path)? {
            excel_compat_reader::SniffedFormat::Mhtml => {
                excel_compat_reader::read_mhtml_table(path)
            }
            _ => excel_compat_reader::read_html_table(path),
        },
        "mht" | "mhtml" => excel_compat_reader::read_mhtml_table(path),
        other => Err(IoError::UnsupportedFormat(other.to_string())),
    }
}

fn open_xls_or_xlt_with_sniffing(path: &Path) -> Result<Workbook, IoError> {
    use excel_compat_reader::SniffedFormat;

    let sniffed = excel_compat_reader::sniff_file_header(path)?;
    match sniffed {
        SniffedFormat::Zip => xlsx_reader::read_xlsx(path),
        SniffedFormat::SpreadsheetMl => excel_compat_reader::read_spreadsheetml_xml(path),
        SniffedFormat::Mhtml => excel_compat_reader::read_mhtml_table(path),
        SniffedFormat::Html => excel_compat_reader::read_html_table(path),
        SniffedFormat::Ole2 | SniffedFormat::BinaryUnknown => {
            legacy_reader::read_legacy_excel(path)
        }
        SniffedFormat::DelimitedText => match legacy_reader::read_legacy_excel(path) {
            Ok(wb) => Ok(wb),
            Err(_) => csv_io::read_csv(path),
        },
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
