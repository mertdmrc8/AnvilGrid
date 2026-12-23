//! Sistem ve MS Office (`CloudFonts`) font tarayıcısı ve anlık (lazy-load) font yöneticisi.
//!
//! - Başlangıçta yalnızca `C:\Windows\Fonts`, `%LOCALAPPDATA%\Microsoft\Windows\Fonts` ve
//!   `%LOCALAPPDATA%\Microsoft\FontCache\4\CloudFonts` (Aptos, Aptos Narrow vb.) dizinlerindeki
//!   TTF/OTF dosyalarının yalnızca `head` (54 byte) ve `name` (~4 KB) tablolarını diskten okuyarak
//!   aile adlarını indeksler — tüm font dosyasını RAM'e yüklemediği için boşta RAM artışı ~0 MB'tır!
//! - Yalnızca ekranda gerçekten kullanılan veya kullanıcının seçtiği fontlar anlık olarak
//!   `egui::FontDefinitions` içine yüklenir.

use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily, FontId};

static FLUENT_ICONS_LOADED: AtomicBool = AtomicBool::new(false);

pub fn has_fluent_icons() -> bool {
    FLUENT_ICONS_LOADED.load(Ordering::Relaxed)
}

#[derive(Clone, Debug, Default)]
pub struct FontVariantPaths {
    pub regular: Option<PathBuf>,
    pub bold: Option<PathBuf>,
    pub italic: Option<PathBuf>,
    pub bold_italic: Option<PathBuf>,
}

impl FontVariantPaths {
    fn pick(&self, bold: bool, italic: bool) -> Option<&PathBuf> {
        match (bold, italic) {
            (true, true) => self
                .bold_italic
                .as_ref()
                .or(self.bold.as_ref())
                .or(self.italic.as_ref())
                .or(self.regular.as_ref()),
            (true, false) => self.bold.as_ref().or(self.regular.as_ref()),
            (false, true) => self.italic.as_ref().or(self.regular.as_ref()),
            (false, false) => self
                .regular
                .as_ref()
                .or(self.bold.as_ref())
                .or(self.italic.as_ref()),
        }
    }
}

pub struct SystemFontManager {
    /// Kurulumlu tüm font aileleri (alfabetik): `"Aptos Narrow"`, `"Calibri"`, `"Arial"`, ...
    families: BTreeMap<String, FontVariantPaths>,
    /// Arayüzde hızlı arama/listeleme için önbellekli alfabetik isim listesi.
    pub family_names: Vec<String>,
    /// `egui`'ye şu ana kadar yüklenmiş font tanımları.
    font_defs: FontDefinitions,
    /// Diskten okunup `font_defs`'e eklenmiş varyant anahtarları (`"calibri::b"` vb.).
    staged_keys: HashSet<String>,
    /// `ctx.set_fonts(...)` ile GPU atlasına gerçekten aktarılmış, güvenle çizilebilir anahtarlar.
    uploaded_keys: HashSet<String>,
    /// Yeni font yüklendiğinde bir sonraki karede `ctx.set_fonts` çağrılması gerekir.
    needs_upload: bool,
}

impl SystemFontManager {
    /// Sistem + MS Office CloudFonts fontlarını sıfır bellek şişmesiyle tarar ve temel UI fontlarını yükler.
    pub fn discover_and_init(ctx: &egui::Context) -> Self {
        let mut families: BTreeMap<String, FontVariantPaths> = BTreeMap::new();
        let mut scratch = Vec::with_capacity(16 * 1024);

        // 1. Windows sistem fontları
        scan_dir_fonts(Path::new("C:\\Windows\\Fonts"), false, &mut scratch, &mut families);

        // 2. Kullanıcı fontları + MS Office 365 CloudFonts (Aptos, Aptos Narrow, Aptos Display vb.)
        if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
            let user_fonts = PathBuf::from(&local_app).join("Microsoft\\Windows\\Fonts");
            scan_dir_fonts(&user_fonts, false, &mut scratch, &mut families);

            let cloud_fonts =
                PathBuf::from(&local_app).join("Microsoft\\FontCache\\4\\CloudFonts");
            scan_dir_fonts(&cloud_fonts, true, &mut scratch, &mut families);
        }

        let family_names: Vec<String> = families.keys().cloned().collect();
        let font_defs = build_base_ui_fonts();

        ctx.set_fonts(font_defs.clone());
        ctx.tessellation_options_mut(|opts| {
            opts.round_text_to_pixels = true;
            opts.round_line_segments_to_pixels = true;
            opts.round_rects_to_pixels = true;
            opts.feathering = true;
            opts.feathering_size_in_pixels = 0.65;
        });

        Self {
            families,
            family_names,
            font_defs,
            staged_keys: HashSet::new(),
            uploaded_keys: HashSet::new(),
            needs_upload: false,
        }
    }

    /// Belirtilen font ailesi + kalın/italik kombinasyonu için `FontId` döndürür;
    /// henüz `egui`'ye yüklenmemişse diskten anlık (lazy) yükler.
    pub fn resolve_cell_font(
        &mut self,
        family_name: &str,
        bold: bool,
        italic: bool,
        size: f32,
    ) -> FontId {
        let sz = size.round().clamp(8.0, 72.0);

        if (family_name.is_empty() || family_name.eq_ignore_ascii_case("Segoe UI")) && !italic {
            return if bold {
                FontId::new(sz, FontFamily::Name("semibold".into()))
            } else {
                FontId::new(sz, FontFamily::Proportional)
            };
        }

        let matched_name = if self.families.contains_key(family_name) {
            Some(family_name.to_string())
        } else {
            let low = family_name.to_lowercase();
            self.families
                .keys()
                .find(|k| k.to_lowercase() == low)
                .cloned()
        };

        let Some(real_name) = matched_name else {
            return if bold {
                FontId::new(sz, FontFamily::Name("semibold".into()))
            } else {
                FontId::new(sz, FontFamily::Proportional)
            };
        };

        let suffix = match (bold, italic) {
            (true, true) => "bi",
            (true, false) => "b",
            (false, true) => "i",
            (false, false) => "r",
        };
        let key = format!("{}::{}", real_name, suffix);

        if !self.staged_keys.contains(&key) {
            if let Some(path) = self
                .families
                .get(&real_name)
                .and_then(|v| v.pick(bold, italic))
                .cloned()
            {
                if let Ok(bytes) = std::fs::read(&path) {
                    self.font_defs
                        .font_data
                        .insert(key.clone(), Arc::new(FontData::from_owned(bytes)));
                    let fam = self
                        .font_defs
                        .families
                        .entry(FontFamily::Name(key.clone().into()))
                        .or_default();
                    fam.clear();
                    fam.push(key.clone());
                    if self.font_defs.font_data.contains_key("ui_regular") {
                        fam.push("ui_regular".to_owned());
                    }
                    if self.font_defs.font_data.contains_key("ui_symbol") {
                        fam.push("ui_symbol".to_owned());
                    }
                    self.staged_keys.insert(key.clone());
                    self.needs_upload = true;
                }
            }
        }

        // `ctx.set_fonts` henüz bu fontu GPU atlasına aktarmadıysa aynı karede panic olmaması için
        // güvenli yerleşik fontla çiz; `flush_if_dirty` hemen bir sonraki karede gerçek fontu boyar!
        if self.uploaded_keys.contains(&key) {
            FontId::new(sz, FontFamily::Name(key.into()))
        } else if bold {
            FontId::new(sz, FontFamily::Name("semibold".into()))
        } else {
            FontId::new(sz, FontFamily::Proportional)
        }
    }

    /// Yeni lazy-load font yüklendiyse kare sonunda `egui::Context`'e tek seferde aktarır.
    pub fn flush_if_dirty(&mut self, ctx: &egui::Context) {
        if self.needs_upload {
            ctx.set_fonts(self.font_defs.clone());
            self.uploaded_keys.extend(self.staged_keys.iter().cloned());
            self.needs_upload = false;
            ctx.request_repaint();
        }
    }
}

fn build_base_ui_fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::empty();

    for path in [
        "C:\\Windows\\Fonts\\segoeui.ttf",
        "C:\\Windows\\Fonts\\calibri.ttf",
        "C:\\Windows\\Fonts\\arial.ttf",
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("ui_regular".to_owned(), Arc::new(FontData::from_owned(bytes)));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .push("ui_regular".to_owned());
            break;
        }
    }

    for path in [
        "C:\\Windows\\Fonts\\seguisb.ttf",
        "C:\\Windows\\Fonts\\segoeuib.ttf",
        "C:\\Windows\\Fonts\\calibrib.ttf",
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("semibold".to_owned(), Arc::new(FontData::from_owned(bytes)));
            fonts
                .families
                .entry(FontFamily::Name("semibold".into()))
                .or_default()
                .push("semibold".to_owned());
            if fonts.font_data.contains_key("ui_regular") {
                fonts
                    .families
                    .entry(FontFamily::Name("semibold".into()))
                    .or_default()
                    .push("ui_regular".to_owned());
            }
            break;
        }
    }

    if let Ok(bytes) = std::fs::read("C:\\Windows\\Fonts\\consola.ttf") {
        fonts
            .font_data
            .insert("ui_mono".to_owned(), Arc::new(FontData::from_owned(bytes)));
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .push("ui_mono".to_owned());
    } else if fonts.font_data.contains_key("ui_regular") {
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .push("ui_regular".to_owned());
    }

    // Windows sembol yedek fontu (`seguisym.ttf`): UI/formül özel gliflerinin asla `?` kutusu olmaması için!
    if let Ok(bytes) = std::fs::read("C:\\Windows\\Fonts\\seguisym.ttf") {
        fonts
            .font_data
            .insert("ui_symbol".to_owned(), Arc::new(FontData::from_owned(bytes)));
        for fam in [
            FontFamily::Proportional,
            FontFamily::Name("semibold".into()),
            FontFamily::Monospace,
        ] {
            fonts
                .families
                .entry(fam)
                .or_default()
                .push("ui_symbol".to_owned());
        }
    }

    // Windows 11 Segoe Fluent Icons (yedek: Windows 10 Segoe MDL2 Assets)
    let mut loaded_icons = false;
    for path in [
        "C:\\Windows\\Fonts\\SegoeIcons.ttf",
        "C:\\Windows\\Fonts\\segmdl2.ttf",
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            if bytes.len() > 4096 {
                fonts
                    .font_data
                    .insert("fluent_icons".to_owned(), Arc::new(FontData::from_owned(bytes)));
                fonts.families.insert(
                    FontFamily::Name("fluent_icons".into()),
                    vec!["fluent_icons".to_owned()],
                );
                loaded_icons = true;
                break;
            }
        }
    }
    FLUENT_ICONS_LOADED.store(loaded_icons, Ordering::Relaxed);

    fonts
}

fn scan_dir_fonts(
    dir: &Path,
    recursive_one_level: bool,
    scratch: &mut Vec<u8>,
    out: &mut BTreeMap<String, FontVariantPaths>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && recursive_one_level {
            scan_dir_fonts(&path, false, scratch, out);
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext != "ttf" && ext != "otf" {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            if meta.len() > 8 * 1024 * 1024 || meta.len() < 1024 {
                continue;
            }
        }
        if let Some((fam_name, is_bold, is_italic)) = read_sfnt_metadata(&path, scratch) {
            if fam_name.starts_with('.') || fam_name.starts_with('@') {
                continue;
            }
            let slot = out.entry(fam_name).or_default();
            match (is_bold, is_italic) {
                (false, false) => {
                    if slot.regular.is_none() {
                        slot.regular = Some(path);
                    }
                }
                (true, false) => {
                    if slot.bold.is_none() {
                        slot.bold = Some(path);
                    }
                }
                (false, true) => {
                    if slot.italic.is_none() {
                        slot.italic = Some(path);
                    }
                }
                (true, true) => {
                    if slot.bold_italic.is_none() {
                        slot.bold_italic = Some(path);
                    }
                }
            }
        }
    }
}

/// TrueType/OpenType (`SFNT`) dosyasından yalnızca `head` (54 byte) ve `name` (~4 KB) tablolarını
/// okuyarak `(AileAdı, kalın_mı, italik_mi)` döndürür. Tüm dosyayı RAM'e almaz!
fn read_sfnt_metadata(path: &Path, scratch: &mut Vec<u8>) -> Option<(String, bool, bool)> {
    let mut f = File::open(path).ok()?;
    let mut header = [0u8; 12];
    f.read_exact(&mut header).ok()?;
    let sfnt = &header[0..4];
    if sfnt != b"\x00\x01\x00\x00" && sfnt != b"OTTO" && sfnt != b"true" {
        return None;
    }
    let num_tables = u16::from_be_bytes([header[4], header[5]]) as usize;
    if num_tables == 0 || num_tables > 256 {
        return None;
    }

    let dir_len = num_tables * 16;
    scratch.resize(dir_len, 0);
    f.read_exact(&mut scratch[..dir_len]).ok()?;

    let mut head_loc: Option<(u32, u32)> = None;
    let mut name_loc: Option<(u32, u32)> = None;
    for i in 0..num_tables {
        let base = i * 16;
        let tag = &scratch[base..base + 4];
        let offset = u32::from_be_bytes(scratch[base + 8..base + 12].try_into().ok()?);
        let length = u32::from_be_bytes(scratch[base + 12..base + 16].try_into().ok()?);
        if tag == b"head" {
            head_loc = Some((offset, length));
        } else if tag == b"name" {
            name_loc = Some((offset, length));
        }
    }

    // `head` tablosunun 44. byte'ındaki `macStyle`: bit 0 = Bold, bit 1 = Italic
    let (mut is_bold, mut is_italic) = (false, false);
    if let Some((off, len)) = head_loc {
        if len >= 46 {
            let mut head_buf = [0u8; 46];
            if f.seek(SeekFrom::Start(off as u64)).is_ok() && f.read_exact(&mut head_buf).is_ok() {
                let mac_style = u16::from_be_bytes([head_buf[44], head_buf[45]]);
                is_bold = (mac_style & 0x01) != 0;
                is_italic = (mac_style & 0x02) != 0;
            }
        }
    }

    // `name` tablosu (en fazla 128 KB güvenlik sınırı)
    let (name_off, name_len) = name_loc?;
    if name_len < 6 || name_len > 128 * 1024 {
        return None;
    }
    let nlen = name_len as usize;
    scratch.resize(nlen, 0);
    f.seek(SeekFrom::Start(name_off as u64)).ok()?;
    f.read_exact(&mut scratch[..nlen]).ok()?;

    let count = u16::from_be_bytes([scratch[2], scratch[3]]) as usize;
    let str_storage = u16::from_be_bytes([scratch[4], scratch[5]]) as usize;

    let mut preferred: Option<String> = None; // ID 16: Typographic Family (ör. "Aptos Narrow")
    let mut standard: Option<String> = None; // ID 1: Font Family (ör. "Calibri")
    let mut subfamily: Option<String> = None; // ID 2 / 17: Regular / Bold / Italic

    for i in 0..count {
        let rec = 6 + i * 12;
        if rec + 12 > nlen {
            break;
        }
        let platform = u16::from_be_bytes([scratch[rec], scratch[rec + 1]]);
        let name_id = u16::from_be_bytes([scratch[rec + 6], scratch[rec + 7]]);
        if name_id != 1 && name_id != 2 && name_id != 16 && name_id != 17 {
            continue;
        }
        let len = u16::from_be_bytes([scratch[rec + 8], scratch[rec + 9]]) as usize;
        let off = u16::from_be_bytes([scratch[rec + 10], scratch[rec + 11]]) as usize;
        let start = str_storage.checked_add(off)?;
        let end = start.checked_add(len)?;
        if end > nlen {
            continue;
        }
        let raw = &scratch[start..end];
        let decoded = decode_name_string(platform, raw);
        let Some(text) = decoded else {
            continue;
        };
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        match name_id {
            16 if preferred.is_none() || platform == 3 => preferred = Some(trimmed.to_string()),
            1 if standard.is_none() || platform == 3 => standard = Some(trimmed.to_string()),
            2 | 17 if subfamily.is_none() || platform == 3 => subfamily = Some(trimmed.to_string()),
            _ => {}
        }
    }

    if let Some(sub) = subfamily {
        let low = sub.to_lowercase();
        if low.contains("bold") {
            is_bold = true;
        }
        if low.contains("italic") || low.contains("oblique") {
            is_italic = true;
        }
    }

    let family = preferred.or(standard)?;
    Some((family, is_bold, is_italic))
}

fn decode_name_string(platform: u16, raw: &[u8]) -> Option<String> {
    match platform {
        // Windows (3) veya Unicode (0): UTF-16BE
        0 | 3 => {
            if raw.len() % 2 != 0 {
                return None;
            }
            let u16s: Vec<u16> = raw
                .chunks_exact(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16(&u16s).ok()
        }
        // Mac Roman (1): ASCII
        1 => Some(raw.iter().map(|&b| b as char).collect()),
        _ => None,
    }
}
