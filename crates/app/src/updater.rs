//! GitHub Releases API tabanlı Windows otomatik güncelleme modülü.
//! Çalışan `.exe` dosyasını `.old.exe` olarak yeniden adlandırıp yeni sürümü yerine koyar
//! ve uygulamayı açık dosyayı koruyarak yeniden başlatır.

use semver::Version;
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::mpsc::Sender;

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
}

#[derive(Debug)]
pub enum UpdateEvent {
    UpToDate,
    Available(ReleaseInfo),
    Error(String),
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

/// Removes leftover `RustExcel.old.exe` created during a previous self-update.
pub fn cleanup_old_binary() {
    if let Ok(exe) = std::env::current_exe() {
        let old = exe.with_extension("old.exe");
        if old.exists() {
            let _ = std::fs::remove_file(old);
        }
    }
}

/// Checks GitHub Releases API in a background thread for newer versions.
pub fn check_for_updates_async(tx: Sender<UpdateEvent>) {
    std::thread::spawn(move || {
        let url = format!(
            "https://api.github.com/repos/{}/{}/releases/latest",
            GITHUB_OWNER, GITHUB_REPO
        );
        let resp = ureq::get(&url)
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
                            let exe_asset = rel.assets.iter().find(|a| {
                                let low = a.name.to_lowercase();
                                low.ends_with(".exe") && low.contains("rustexcel")
                            }).or_else(|| {
                                rel.assets.iter().find(|a| a.name.to_lowercase().ends_with(".exe"))
                            });

                            let _ = tx.send(UpdateEvent::Available(ReleaseInfo {
                                version: l.to_string(),
                                tag_name: rel.tag_name,
                                html_url: rel.html_url,
                                notes: rel.body.unwrap_or_default(),
                                download_url: exe_asset.map(|a| a.browser_download_url.clone()),
                                asset_name: exe_asset.map(|a| a.name.clone()),
                            }));
                            return;
                        }
                    }
                    let _ = tx.send(UpdateEvent::UpToDate);
                }
                Err(e) => {
                    let _ = tx.send(UpdateEvent::Error(format!("Sürüm bilgisi okunamadı: {}", e)));
                }
            },
            Err(ureq::Error::Status(404, _)) => {
                // No release published yet
                let _ = tx.send(UpdateEvent::UpToDate);
            }
            Err(e) => {
                let _ = tx.send(UpdateEvent::Error(format!("Güncelleme kontrolü başarısız: {}", e)));
            }
        }
    });
}

/// Downloads the new `.exe` release asset and hot-swaps it on Windows.
pub fn download_and_install_async(download_url: String, tx: Sender<UpdateEvent>) {
    std::thread::spawn(move || {
        let exe_path = match std::env::current_exe() {
            Ok(p) => p,
            Err(e) => {
                let _ = tx.send(UpdateEvent::DownloadError(e.to_string()));
                return;
            }
        };

        let new_path = exe_path.with_extension("new.exe");
        let resp = ureq::get(&download_url)
            .set("User-Agent", &format!("RustExcel/{}", CURRENT_VERSION))
            .call();

        let resp = match resp {
            Ok(r) => r,
            Err(e) => {
                let _ = tx.send(UpdateEvent::DownloadError(format!("İndirme hatası: {}", e)));
                return;
            }
        };

        let mut reader = resp.into_reader();
        let mut out_file = match std::fs::File::create(&new_path) {
            Ok(f) => f,
            Err(e) => {
                let _ = tx.send(UpdateEvent::DownloadError(format!("Dosya yazılamadı: {}", e)));
                return;
            }
        };

        if let Err(e) = std::io::copy(&mut reader, &mut out_file) {
            let _ = std::fs::remove_file(&new_path);
            let _ = tx.send(UpdateEvent::DownloadError(format!("İndirme kesildi: {}", e)));
            return;
        }
        drop(out_file);

        // Windows allows renaming a currently running executable!
        let old_path = exe_path.with_extension("old.exe");
        let _ = std::fs::remove_file(&old_path);
        if let Err(e) = std::fs::rename(&exe_path, &old_path) {
            let _ = tx.send(UpdateEvent::DownloadError(format!(
                "Mevcut uygulama yeniden adlandırılamadı: {}",
                e
            )));
            return;
        }
        if let Err(e) = std::fs::rename(&new_path, &exe_path) {
            let _ = std::fs::rename(&old_path, &exe_path);
            let _ = tx.send(UpdateEvent::DownloadError(format!(
                "Yeni sürüm yerleştirilemedi: {}",
                e
            )));
            return;
        }

        let _ = tx.send(UpdateEvent::DownloadFinished(exe_path));
    });
}
