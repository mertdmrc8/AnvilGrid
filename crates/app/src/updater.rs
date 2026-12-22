//! GitHub Releases API tabanlı Windows otomatik güncelleme modülü.
//! - Kurulum paketi (`RustExcel-Setup-*.exe`) mevcutsa `%TEMP%` klasörüne indirip
//!   Windows UAC (`RunAs`) ile `/SILENT /CLOSEAPPLICATIONS /RESTARTAPPLICATIONS` başlatır
//!   (`C:\Program Files\RustExcel` içinde sorunsuz güncellenir).
//! - Yalnızca taşınabilir `.exe` varsa mevcut dosyayı `.old.exe` olarak yeniden adlandırıp değiştirir.

use semver::Version;
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::Arc;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

/// Windows Schannel (`native-tls`) destekli HTTPS istemcisi oluşturur.
fn build_https_agent() -> Result<ureq::Agent, String> {
    let tls = native_tls::TlsConnector::new()
        .map_err(|e| format!("TLS bağlantısı başlatılamadı: {}", e))?;
    Ok(ureq::AgentBuilder::new()
        .tls_connector(Arc::new(tls))
        .build())
}

pub const GITHUB_OWNER: &str = "mertdmrc8";
pub const GITHUB_REPO: &str = "RustExcel";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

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

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    html_url: String,
    body: Option<String>,
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

/// Önceki taşınabilir güncellemeden kalan `RustExcel.old.exe` dosyasını temizler.
pub fn cleanup_old_binary() {
    if let Ok(exe) = std::env::current_exe() {
        let old = exe.with_extension("old.exe");
        if old.exists() {
            let _ = std::fs::remove_file(old);
        }
    }
}

/// Senkron sürüm sorgusu (hem arka plan iş parçacığında hem testlerde kullanılır).
pub fn fetch_latest_release_event() -> UpdateEvent {
    let agent = match build_https_agent() {
        Ok(a) => a,
        Err(e) => return UpdateEvent::Error(e),
    };
    let url = format!(
        "https://api.github.com/repos/{}/{}/releases/latest",
        GITHUB_OWNER, GITHUB_REPO
    );
    let resp = agent
        .get(&url)
        .set("User-Agent", &format!("RustExcel/{}", CURRENT_VERSION))
        .set("Accept", "application/vnd.github+json")
        .call();

    match resp {
        Ok(r) => match r.into_json::<GhRelease>() {
            Ok(rel) => {
                let clean_tag = rel.tag_name.trim_start_matches('v').trim();
                let cur = Version::parse(CURRENT_VERSION).ok();
                let latest = Version::parse(clean_tag).ok();
                if let (Some(c), Some(l)) = (cur, latest) {
                    if l > c {
                        let setup_asset = rel.assets.iter().find(|a| {
                            let low = a.name.to_lowercase();
                            low.ends_with(".exe") && low.contains("setup")
                        });
                        let (chosen, is_setup) = if let Some(s) = setup_asset {
                            (Some(s), true)
                        } else {
                            let portable = rel
                                .assets
                                .iter()
                                .find(|a| {
                                    let low = a.name.to_lowercase();
                                    low.ends_with(".exe") && low.contains("rustexcel")
                                })
                                .or_else(|| {
                                    rel.assets
                                        .iter()
                                        .find(|a| a.name.to_lowercase().ends_with(".exe"))
                                });
                            (portable, false)
                        };

                        return UpdateEvent::Available(ReleaseInfo {
                            version: l.to_string(),
                            tag_name: rel.tag_name,
                            html_url: rel.html_url,
                            notes: rel.body.unwrap_or_default(),
                            download_url: chosen.map(|a| a.browser_download_url.clone()),
                            asset_name: chosen.map(|a| a.name.clone()),
                            is_setup_installer: is_setup,
                        });
                    }
                }
                UpdateEvent::UpToDate
            }
            Err(e) => UpdateEvent::Error(format!("Sürüm bilgisi okunamadı: {}", e)),
        },
        Err(ureq::Error::Status(404, _)) => UpdateEvent::UpToDate,
        Err(e) => UpdateEvent::Error(format!("Güncelleme kontrolü başarısız: {}", e)),
    }
}

/// Arka plan iş parçacığında GitHub Releases API üzerinden yeni sürüm kontrolü yapar
/// ve sonuç geldiğinde `ctx.request_repaint()` ile arayüzü anında uyandırır.
pub fn check_for_updates_async(tx: Sender<UpdateEvent>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let ev = fetch_latest_release_event();
        let _ = tx.send(ev);
        ctx.request_repaint();
    });
}

/// Yeni sürümü indirir ve kurulum tipine göre Setup'ı UAC ile başlatır veya `.exe` dosyasını günceller.
pub fn download_and_install_async(
    download_url: String,
    is_setup_installer: bool,
    tx: Sender<UpdateEvent>,
    ctx: egui::Context,
) {
    std::thread::spawn(move || {
        let agent = match build_https_agent() {
            Ok(a) => a,
            Err(e) => {
                let _ = tx.send(UpdateEvent::DownloadError(e));
                ctx.request_repaint();
                return;
            }
        };
        let resp = agent
            .get(&download_url)
            .set("User-Agent", &format!("RustExcel/{}", CURRENT_VERSION))
            .call();

        let resp = match resp {
            Ok(r) => r,
            Err(e) => {
                let _ = tx.send(UpdateEvent::DownloadError(format!("İndirme hatası: {}", e)));
                ctx.request_repaint();
                return;
            }
        };

        if is_setup_installer {
            let setup_path = std::env::temp_dir().join("RustExcel-Setup-Update.exe");
            let mut reader = resp.into_reader();
            let mut out_file = match std::fs::File::create(&setup_path) {
                Ok(f) => f,
                Err(e) => {
                    let _ = tx.send(UpdateEvent::DownloadError(format!(
                        "Kurulum dosyası yazılamadı: {}",
                        e
                    )));
                    ctx.request_repaint();
                    return;
                }
            };
            if let Err(e) = std::io::copy(&mut reader, &mut out_file) {
                let _ = std::fs::remove_file(&setup_path);
                let _ = tx.send(UpdateEvent::DownloadError(format!("İndirme kesildi: {}", e)));
                ctx.request_repaint();
                return;
            }
            drop(out_file);

            // Windows'ta `PrivilegesRequired=admin` isteyen Setup'ı UAC ile (Error 740 olmadan!) başlat
            let launch = launch_elevated_setup(&setup_path);
            match launch {
                Ok(()) => {
                    let _ = tx.send(UpdateEvent::InstallerLaunched);
                }
                Err(e) => {
                    let _ = tx.send(UpdateEvent::DownloadError(format!(
                        "Kurulum başlatılamadı: {}",
                        e
                    )));
                }
            }
            ctx.request_repaint();
            return;
        }

        // Taşınabilir `.exe` hot-swap güncelleme
        let exe_path = match std::env::current_exe() {
            Ok(p) => p,
            Err(e) => {
                let _ = tx.send(UpdateEvent::DownloadError(e.to_string()));
                ctx.request_repaint();
                return;
            }
        };
        let new_path = exe_path.with_extension("new.exe");
        let mut reader = resp.into_reader();
        let mut out_file = match std::fs::File::create(&new_path) {
            Ok(f) => f,
            Err(e) => {
                let _ = tx.send(UpdateEvent::DownloadError(format!("Dosya yazılamadı: {}", e)));
                ctx.request_repaint();
                return;
            }
        };
        if let Err(e) = std::io::copy(&mut reader, &mut out_file) {
            let _ = std::fs::remove_file(&new_path);
            let _ = tx.send(UpdateEvent::DownloadError(format!("İndirme kesildi: {}", e)));
            ctx.request_repaint();
            return;
        }
        drop(out_file);

        let old_path = exe_path.with_extension("old.exe");
        let _ = std::fs::remove_file(&old_path);
        if let Err(e) = std::fs::rename(&exe_path, &old_path) {
            let _ = tx.send(UpdateEvent::DownloadError(format!(
                "Mevcut uygulama yeniden adlandırılamadı: {}",
                e
            )));
            ctx.request_repaint();
            return;
        }
        if let Err(e) = std::fs::rename(&new_path, &exe_path) {
            let _ = std::fs::rename(&old_path, &exe_path);
            let _ = tx.send(UpdateEvent::DownloadError(format!(
                "Yeni sürüm yerleştirilemedi: {}",
                e
            )));
            ctx.request_repaint();
            return;
        }

        let _ = tx.send(UpdateEvent::DownloadFinished(exe_path));
        ctx.request_repaint();
    });
}

fn launch_elevated_setup(setup_path: &std::path::Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let escaped = setup_path.display().to_string().replace('\'', "''");
        let ps_cmd = format!(
            "Start-Process -FilePath '{}' -ArgumentList '/SILENT','/CLOSEAPPLICATIONS','/RESTARTAPPLICATIONS' -Verb RunAs",
            escaped
        );
        std::process::Command::new("powershell.exe")
            .creation_flags(CREATE_NO_WINDOW)
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps_cmd])
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new(setup_path)
            .args(["/SILENT", "/CLOSEAPPLICATIONS", "/RESTARTAPPLICATIONS"])
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_github_latest_release_query_no_tls_or_parse_error() {
        let ev = fetch_latest_release_event();
        match ev {
            UpdateEvent::UpToDate | UpdateEvent::Available(_) => {}
            UpdateEvent::Error(e) => panic!("GitHub Releases API failed: {}", e),
            other => panic!("Unexpected event: {:?}", other),
        }
    }
}
