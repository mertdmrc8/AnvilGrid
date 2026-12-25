//! GitHub Releases tabanlı, API kota sınırsız (403'süz) Windows otomatik güncelleme modülü.
//!
//! `api.github.com` (saatte 60 istek sınırı olan API) yerine doğrudan
//! `https://github.com/{owner}/{repo}/releases/latest` yönlendirmesini okuyarak en son sürümü
//! tespit eder — ortak ofis/şirket IP'lerinde asla `403 Rate Limit` hatasına takılmaz!

use semver::Version;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Duration;

pub const GITHUB_OWNER: &str = "mertdmrc8";
pub const GITHUB_REPO: &str = "AnvilGrid";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const MIN_VALID_PE_BYTES: u64 = 100 * 1024; // > 100 KB
const MAX_DOWNLOAD_BYTES: u64 = 256 * 1024 * 1024; // 256 MiB üst sınırı

/// Windows Schannel (`native-tls`) destekli, zaman aşımlı HTTPS istemcisi oluşturur.
fn build_https_agent() -> Result<ureq::Agent, String> {
    let tls = native_tls::TlsConnector::new()
        .map_err(|e| format!("TLS bağlantısı başlatılamadı: {}", e))?;
    Ok(ureq::AgentBuilder::new()
        .tls_connector(Arc::new(tls))
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(30))
        .build())
}

fn parse_https_host_and_path(url: &str) -> Option<(String, &str)> {
    let u = url.trim();
    if u.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let rest = u.strip_prefix("https://")?;
    let slash_idx = rest.find('/')?;
    let authority = &rest[..slash_idx];
    let path_and_query = &rest[slash_idx..];
    if authority.is_empty() || authority.contains('@') || authority.contains('\\') {
        return None;
    }
    let path_only = path_and_query.split(['?', '#']).next().unwrap_or("");
    if path_only.contains('\\') || path_only.contains("..") {
        return None;
    }
    let lower_path = path_only.to_ascii_lowercase();
    if lower_path.contains("%2e") || lower_path.contains("%2f") || lower_path.contains("%5c") {
        return None;
    }
    Some((authority.to_ascii_lowercase(), path_only))
}

/// İndirme adresinin yalnızca güvenilir HTTPS GitHub Releases kaynaklarına işaret ettiğini doğrular (HTTP düşüşü ve yol geçişi yasak!).
pub fn is_trusted_download_url(url: &str) -> bool {
    let Some((host, path)) = parse_https_host_and_path(url) else {
        return false;
    };
    match host.as_str() {
        "github.com" => {
            let expected_path = format!("/{}/{}/releases/download/", GITHUB_OWNER, GITHUB_REPO);
            path.starts_with(&expected_path) && path.len() > expected_path.len()
        }
        "objects.githubusercontent.com"
        | "release-assets.githubusercontent.com"
        | "github-releases.githubusercontent.com" => path.len() > 1,
        _ => false,
    }
}

/// İndirilen akışı 64 KB tamponla benzersiz geçici dosyaya yazar; PE `MZ` sihirli başlığını, `> 100 KB` alt sınırını,
/// `<= 256 MiB` üst sınırını ve varsa `Content-Length` tam eşitliğini doğrular. Hata durumunda geçici dosyayı siler!
pub(crate) fn stream_and_verify_pe(
    reader: impl Read,
    dst_path: &Path,
    expected_len: Option<u64>,
) -> Result<u64, String> {
    if let Some(exp) = expected_len {
        if exp <= MIN_VALID_PE_BYTES {
            return Err(format!(
                "Sunucu beklenenden küçük dosya bildirdi ({} bayt); indirme reddedildi.",
                exp
            ));
        }
        if exp > MAX_DOWNLOAD_BYTES {
            return Err(format!(
                "Güncelleme dosyası 256 MB güvenlik sınırını aşıyor ({} bayt).",
                exp
            ));
        }
    }

    let mut out_file = std::fs::File::create(dst_path)
        .map_err(|e| format!("Geçici güncelleme dosyası oluşturulamadı: {}", e))?;
    let mut limited = reader.take(MAX_DOWNLOAD_BYTES + 1);
    let mut buf = vec![0u8; 64 * 1024];
    let mut total_written: u64 = 0;
    let mut magic = [0u8; 2];
    let mut magic_len = 0usize;

    loop {
        match limited.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                total_written += n as u64;
                if total_written > MAX_DOWNLOAD_BYTES {
                    drop(out_file);
                    let _ = std::fs::remove_file(dst_path);
                    return Err("İndirme 256 MB güvenlik sınırını aştığı için iptal edildi.".to_string());
                }
                if magic_len < 2 {
                    let take = (2 - magic_len).min(n);
                    magic[magic_len..magic_len + take].copy_from_slice(&buf[..take]);
                    magic_len += take;
                }
                if let Err(e) = out_file.write_all(&buf[..n]) {
                    drop(out_file);
                    let _ = std::fs::remove_file(dst_path);
                    return Err(format!("İndirme yazma hatası: {}", e));
                }
            }
            Err(e) => {
                drop(out_file);
                let _ = std::fs::remove_file(dst_path);
                return Err(format!("İndirme kesildi: {}", e));
            }
        }
    }

    if let Err(e) = out_file.flush().and_then(|_| out_file.sync_all()) {
        drop(out_file);
        let _ = std::fs::remove_file(dst_path);
        return Err(format!("Disk eşitleme hatası: {}", e));
    }
    drop(out_file);

    if let Some(exp) = expected_len {
        if total_written != exp {
            let _ = std::fs::remove_file(dst_path);
            return Err(format!(
                "İndirme eksik veya kesilmiş (beklenen {} bayt, alınan {} bayt).",
                exp, total_written
            ));
        }
    }

    if magic_len < 2 || &magic[..2] != b"MZ" {
        let _ = std::fs::remove_file(dst_path);
        return Err("İndirilen dosya geçerli bir Windows PE (MZ) çalıştırılabilir dosyası değil.".to_string());
    }
    if total_written <= MIN_VALID_PE_BYTES {
        let _ = std::fs::remove_file(dst_path);
        return Err(format!(
            "İndirilen dosya beklenenden küçük ({} bayt); bozuk veya eksik indirme reddedildi.",
            total_written
        ));
    }
    Ok(total_written)
}

fn unique_update_tag() -> String {
    let pid = std::process::id();
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{pid}-{ts}")
}

#[derive(Clone, Debug)]
pub struct ReleaseInfo {
    pub version: String,
    pub tag_name: String,
    pub html_url: String,
    pub notes: String,
    pub download_url: Option<String>,
    pub asset_name: Option<String>,
    pub is_setup_installer: bool,
}

#[derive(Debug)]
pub enum UpdateEvent {
    UpToDate,
    Available(ReleaseInfo),
    Error(String),
    /// Kurulum sihirbazı UAC ile başlatıldı — uygulama kapanıp güncellemeye izin vermeli.
    InstallerLaunched,
    /// Taşınabilir `.exe` güncellendi — yeni binary yeniden başlatılabilir.
    DownloadFinished(PathBuf),
    DownloadError(String),
}

/// Önceki güncellemelerden kalan `AnvilGrid.old.exe` ve `%TEMP%\AnvilGrid-Setup-Update-*.exe` artıklarını temizler.
pub fn cleanup_old_binary() {
    if let Ok(exe) = std::env::current_exe() {
        let old = exe.with_extension("old.exe");
        if old.exists() {
            let _ = std::fs::remove_file(old);
        }
    }
    if let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) {
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str() {
                if name.starts_with("AnvilGrid-Setup-Update-") && name.ends_with(".exe") {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
    }
}

/// API kotasına takılmadan (`api.github.com` kullanmadan) en son GitHub Release etiketini sorgular.
pub fn fetch_latest_release_event() -> UpdateEvent {
    let agent = match build_https_agent() {
        Ok(a) => a,
        Err(e) => return UpdateEvent::Error(e),
    };

    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let latest_url = format!(
        "https://github.com/{}/{}/releases/latest?_={}",
        GITHUB_OWNER, GITHUB_REPO, ts
    );
    let ua = format!("AnvilGrid/{}", CURRENT_VERSION);

    // `releases/latest` -> 302 yönlendirmesi ile `.../releases/tag/vX.Y.Z` adresine gider (kota sınırı ve CDN gecikmesi YOK!)
    let resp = agent
        .head(&latest_url)
        .set("User-Agent", &ua)
        .set("Cache-Control", "no-cache")
        .set("Pragma", "no-cache")
        .call();
    let final_url = match resp {
        Ok(r) => r.get_url().to_string(),
        Err(ureq::Error::Status(404, _)) => return UpdateEvent::UpToDate,
        Err(e) => {
            return UpdateEvent::Error(format!("Güncelleme sunucusuna ulaşılamadı: {}", e));
        }
    };

    let Some(tag_part) = final_url.rsplit("/releases/tag/").next() else {
        return UpdateEvent::UpToDate;
    };
    let tag_name = tag_part
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    if tag_name.is_empty() || final_url.ends_with("/releases") {
        return UpdateEvent::UpToDate;
    }

    let clean_ver = tag_name.trim_start_matches('v').trim();
    let (Some(cur), Some(latest)) = (
        Version::parse(CURRENT_VERSION).ok(),
        Version::parse(clean_ver).ok(),
    ) else {
        return UpdateEvent::UpToDate;
    };

    if latest <= cur {
        return UpdateEvent::UpToDate;
    }

    // Önce Setup kurulum paketini, yoksa taşınabilir `.exe` dosyasını doğrula
    let setup_name = format!("AnvilGrid-Setup-{}.exe", tag_name);
    let setup_url = format!(
        "https://github.com/{}/{}/releases/download/{}/{}",
        GITHUB_OWNER, GITHUB_REPO, tag_name, setup_name
    );
    let portable_name = "AnvilGrid-windows-x86_64.exe".to_string();
    let portable_url = format!(
        "https://github.com/{}/{}/releases/download/{}/{}",
        GITHUB_OWNER, GITHUB_REPO, tag_name, portable_name
    );

    let (download_url, asset_name, is_setup) =
        if agent.head(&setup_url).set("User-Agent", &ua).call().is_ok() {
            (Some(setup_url), Some(setup_name), true)
        } else if agent
            .head(&portable_url)
            .set("User-Agent", &ua)
            .call()
            .is_ok()
        {
            (Some(portable_url), Some(portable_name), false)
        } else {
            (None, None, false)
        };

    UpdateEvent::Available(ReleaseInfo {
        version: latest.to_string(),
        tag_name,
        html_url: final_url,
        notes: "Yeni sürüm GitHub Releases üzerinde hazır. Tek tıkla indirip kurabilirsiniz."
            .to_string(),
        download_url,
        asset_name,
        is_setup_installer: is_setup,
    })
}

/// Arka plan iş parçacığında yeni sürüm kontrolü yapar ve sonuç geldiğinde arayüzü anında uyandırır.
pub fn check_for_updates_async(tx: Sender<UpdateEvent>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let ev = fetch_latest_release_event();
        let _ = tx.send(ev);
        ctx.request_repaint();
    });
}

/// Yeni sürümü indirir ve kurulum tipine göre Setup'ı UAC (`ShellExecuteExW`) ile başlatır veya `.exe` dosyasını günceller.
pub fn download_and_install_async(
    download_url: String,
    is_setup_installer: bool,
    tx: Sender<UpdateEvent>,
    ctx: egui::Context,
) {
    std::thread::spawn(move || {
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            download_and_install_worker(&download_url, is_setup_installer)
        }));
        let ev = match res {
            Ok(ev) => ev,
            Err(_) => UpdateEvent::DownloadError(
                "Güncelleme indirilirken beklenmeyen bir hata oluştu.".to_string(),
            ),
        };
        let _ = tx.send(ev);
        ctx.request_repaint();
    });
}

fn download_and_install_worker(download_url: &str, is_setup_installer: bool) -> UpdateEvent {
    if !is_trusted_download_url(download_url) {
        return UpdateEvent::DownloadError(
            "Güvenlik reddi: İndirme adresi güvenilir HTTPS GitHub Releases kaynağı değil."
                .to_string(),
        );
    }
    let agent = match build_https_agent() {
        Ok(a) => a,
        Err(e) => return UpdateEvent::DownloadError(e),
    };
    let resp = agent
        .get(download_url)
        .set("User-Agent", &format!("AnvilGrid/{}", CURRENT_VERSION))
        .call();

    let resp = match resp {
        Ok(r) => r,
        Err(e) => return UpdateEvent::DownloadError(format!("İndirme hatası: {}", e)),
    };

    // Yönlendirme sonrası son URL de HTTPS ve güvenilir GitHub/release-assets olmalı (HTTP düşüşü engeli)
    let final_url = resp.get_url().to_string();
    if !is_trusted_download_url(&final_url) {
        return UpdateEvent::DownloadError(
            "Güvenlik reddi: Güncelleme yönlendirmesi güvenilir olmayan bir adrese gitti."
                .to_string(),
        );
    }

    let expected_len = resp
        .header("Content-Length")
        .and_then(|v| v.trim().parse::<u64>().ok());

    let tag = unique_update_tag();
    if is_setup_installer {
        let setup_path =
            std::env::temp_dir().join(format!("AnvilGrid-Setup-Update-{tag}.exe"));
        if let Err(e) = stream_and_verify_pe(resp.into_reader(), &setup_path, expected_len) {
            return UpdateEvent::DownloadError(e);
        }

        return match launch_elevated_setup(&setup_path) {
            Ok(()) => UpdateEvent::InstallerLaunched,
            Err(e) => {
                let _ = std::fs::remove_file(&setup_path);
                UpdateEvent::DownloadError(format!("Kurulum başlatılamadı: {}", e))
            }
        };
    }

    // Taşınabilir `.exe` hot-swap güncelleme
    let exe_path = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => return UpdateEvent::DownloadError(e.to_string()),
    };
    let new_path = exe_path.with_extension(format!("new.{tag}.exe"));
    if let Err(e) = stream_and_verify_pe(resp.into_reader(), &new_path, expected_len) {
        return UpdateEvent::DownloadError(e);
    }

    let old_path = exe_path.with_extension("old.exe");
    let _ = std::fs::remove_file(&old_path);
    if let Err(e) = std::fs::rename(&exe_path, &old_path) {
        let _ = std::fs::remove_file(&new_path);
        return UpdateEvent::DownloadError(format!(
            "Mevcut uygulama yeniden adlandırılamadı: {}",
            e
        ));
    }
    if let Err(e) = std::fs::rename(&new_path, &exe_path) {
        let _ = std::fs::rename(&old_path, &exe_path);
        let _ = std::fs::remove_file(&new_path);
        return UpdateEvent::DownloadError(format!("Yeni sürüm yerleştirilemedi: {}", e));
    }

    UpdateEvent::DownloadFinished(exe_path)
}

fn launch_elevated_setup(setup_path: &std::path::Path) -> Result<(), String> {
    crate::win_icon::launch_elevated_process(setup_path, "/SILENT /CLOSEAPPLICATIONS")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_github_latest_release_query_no_rate_limit() {
        let ev = fetch_latest_release_event();
        match ev {
            UpdateEvent::UpToDate | UpdateEvent::Available(_) => {}
            UpdateEvent::Error(e) => panic!("GitHub Releases check failed: {}", e),
            other => panic!("Unexpected event: {:?}", other),
        }
    }
}
