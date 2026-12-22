//! Windows çalıştırılabilir dosyasına (`AnvilGrid.exe`) çok çözünürlüklü uygulama simgesini
//! (`installer/anvilgrid.ico`) PE kaynağı olarak gömen derleme betiği.
//! Hem MinGW (`windres`) hem MSVC (`rc.exe`) araç zincirlerinde ek crate gerekmeden çalışır.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=../../installer/anvilgrid.ico");
    println!("cargo:rerun-if-changed=assets/anvilgrid_icon.png");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico_path = manifest_dir
        .join("..")
        .join("..")
        .join("installer")
        .join("anvilgrid.ico");
    if !ico_path.exists() {
        println!(
            "cargo:warning=AnvilGrid simge dosyası bulunamadı: {}",
            ico_path.display()
        );
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc_path = out_dir.join("anvilgrid_icon.rc");
    // Windows `.rc` dosyalarında ileri eğik çizgi hem windres hem rc.exe tarafından güvenle okunur
    let ico_escaped = ico_path
        .canonicalize()
        .unwrap_or(ico_path)
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('\\', "/");
    let rc_content = format!("1 ICON \"{}\"\n", ico_escaped);
    if fs::write(&rc_path, rc_content).is_err() {
        return;
    }

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env == "gnu" {
        let obj_path = out_dir.join("anvilgrid_icon.o");
        let status = Command::new("windres")
            .arg(&rc_path)
            .arg("-O")
            .arg("coff")
            .arg("-o")
            .arg(&obj_path)
            .status();
        if let Ok(st) = status {
            if st.success() {
                println!("cargo:rustc-link-arg={}", obj_path.display());
            }
        }
    } else if target_env == "msvc" {
        let res_path = out_dir.join("anvilgrid_icon.res");
        let status = Command::new("rc.exe")
            .arg("/nologo")
            .arg("/fo")
            .arg(&res_path)
            .arg(&rc_path)
            .status();
        if let Ok(st) = status {
            if st.success() {
                println!("cargo:rustc-link-arg={}", res_path.display());
            }
        }
    }
}
