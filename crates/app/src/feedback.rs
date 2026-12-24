//! Sorun Bildir / Geri Bildirim penceresi (`FeedbackModal`) ve saf Markdown / GitHub Issue yardımcıları.

use egui::{Align2, Color32, CornerRadius, Frame, Margin, RichText, Stroke, Vec2};

use crate::state::AppState;
use crate::theme::{bold_font, fluent_primary_btn, fluent_secondary_btn, regular_font};
use crate::updater;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FeedbackCategory {
    #[default]
    Bug,
    Feature,
    Performance,
    General,
}

impl FeedbackCategory {
    pub const ALL: &'static [FeedbackCategory] = &[
        FeedbackCategory::Bug,
        FeedbackCategory::Feature,
        FeedbackCategory::Performance,
        FeedbackCategory::General,
    ];

    pub fn label_tr(self) -> &'static str {
        match self {
            FeedbackCategory::Bug => "Hata Bildir",
            FeedbackCategory::Feature => "Özellik Önerisi",
            FeedbackCategory::Performance => "Performans / Çökme",
            FeedbackCategory::General => "Genel Görüş",
        }
    }

    pub fn github_label(self) -> &'static str {
        match self {
            FeedbackCategory::Bug => "bug",
            FeedbackCategory::Feature => "enhancement",
            FeedbackCategory::Performance => "performance",
            FeedbackCategory::General => "feedback",
        }
    }
}

pub struct FeedbackDialogState {
    pub open: bool,
    pub category: FeedbackCategory,
    pub title: String,
    pub description: String,
    pub include_system_info: bool,
}

impl Default for FeedbackDialogState {
    fn default() -> Self {
        Self {
            open: false,
            category: FeedbackCategory::Bug,
            title: String::new(),
            description: String::new(),
            include_system_info: true,
        }
    }
}

/// Sistem bilgi özet bloğunu üretir (`AnvilGrid v8.9.0`, Windows, Tema, RAM, `multisampling=0`).
pub fn build_system_info_block(theme_label: &str, ram_mb: f64) -> String {
    let os_name = match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "macOS",
        "linux" => "Linux",
        other => other,
    };
    format!(
        "- Uygulama: AnvilGrid v{}\n- İşletim Sistemi: {} ({})\n- Tema: {}\n- Bellek Kullanımı: {:.1} MB\n- Grafik Ayarı: glow / multisampling=0",
        updater::CURRENT_VERSION,
        os_name,
        std::env::consts::ARCH,
        theme_label,
        ram_mb.max(0.0),
    )
}

/// Geri bildirim formundan biçimli Markdown raporu oluşturur.
pub fn build_feedback_markdown(
    category: FeedbackCategory,
    title: &str,
    description: &str,
    include_system_info: bool,
    theme_label: &str,
    ram_mb: f64,
) -> String {
    let clean_title = if title.trim().is_empty() {
        format!("AnvilGrid — {}", category.label_tr())
    } else {
        title.trim().to_string()
    };
    let clean_desc = if description.trim().is_empty() {
        "(Açıklama girilmedi)".to_string()
    } else {
        description.trim().to_string()
    };

    let mut out = String::with_capacity(512);
    out.push_str(&format!("# {}\n\n", clean_title));
    out.push_str(&format!("**Kategori:** {}\n\n", category.label_tr()));
    out.push_str("## Açıklama\n\n");
    out.push_str(&clean_desc);
    out.push('\n');
    if include_system_info {
        out.push_str("\n## Sistem Bilgileri\n\n");
        out.push_str(&build_system_info_block(theme_label, ram_mb));
        out.push('\n');
    }
    out
}

/// RFC 3986 uyumlu UTF-8 URL percent-encoding (Türkçe karakterler dahil eksiksiz kodlar).
pub fn percent_encode_uri(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for &b in input.as_bytes() {
        let unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
        if unreserved {
            out.push(b as char);
        } else {
            out.push('%');
            let hi = b >> 4;
            let lo = b & 0x0F;
            out.push(hex_nibble(hi));
            out.push(hex_nibble(lo));
        }
    }
    out
}

fn hex_nibble(n: u8) -> char {
    match n {
        0..=9 => (b'0' + n) as char,
        10..=15 => (b'A' + (n - 10)) as char,
        _ => '0',
    }
}

/// GitHub Issues oluşturma URL'sini (`https://github.com/mertdmrc8/AnvilGrid/issues/new?...`) üretir.
pub fn build_github_issue_url(
    category: FeedbackCategory,
    title: &str,
    description: &str,
    include_system_info: bool,
    theme_label: &str,
    ram_mb: f64,
) -> String {
    let issue_title = if title.trim().is_empty() {
        format!("[{}] AnvilGrid Geri Bildirimi", category.label_tr())
    } else {
        title.trim().to_string()
    };
    let mut body = String::new();
    body.push_str(&format!("**Kategori:** {}\n\n", category.label_tr()));
    if !description.trim().is_empty() {
        body.push_str(description.trim());
        body.push('\n');
    }
    if include_system_info {
        body.push_str("\n### Sistem Bilgileri\n");
        body.push_str(&build_system_info_block(theme_label, ram_mb));
        body.push('\n');
    }
    format!(
        "https://github.com/mertdmrc8/AnvilGrid/issues/new?title={}&body={}&labels={}",
        percent_encode_uri(&issue_title),
        percent_encode_uri(&body),
        percent_encode_uri(category.github_label()),
    )
}

/// Tarayıcıda GitHub Issues bağlantısını açar (testlerde sistem komutu tetiklemez).
fn open_url_in_browser(url: &str) {
    #[cfg(target_os = "windows")]
    if !cfg!(test) {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(not(target_os = "windows"))]
    let _ = url;
}

/// Geri Bildirim / Sorun Bildir modal penceresini çizer.
pub fn draw_feedback_dialog(ctx: &egui::Context, state: &mut AppState) {
    if !state.feedback_dialog.open {
        return;
    }
    let pal = state.palette();
    let mut open = true;
    let theme_label = state.theme_mode.label_tr();
    let ram_mb = state.last_ram_mb;

    egui::Window::new("Geri Bildirim / Sorun Bildir — AnvilGrid")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .frame(
            Frame::window(&ctx.style())
                .fill(pal.ribbon_card_bg)
                .stroke(Stroke::new(1.0_f32, pal.ribbon_border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(14)),
        )
        .show(ctx, |ui| {
            ui.set_width(500.0);

            ui.label(
                RichText::new("Kategori Seçin")
                    .font(bold_font(11.5))
                    .color(pal.text_primary),
            );
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                for &cat in FeedbackCategory::ALL {
                    let active = state.feedback_dialog.category == cat;
                    let btn = egui::Button::new(
                        RichText::new(cat.label_tr())
                            .font(if active {
                                bold_font(11.0)
                            } else {
                                regular_font(11.0)
                            })
                            .color(if active {
                                Color32::WHITE
                            } else {
                                pal.text_primary
                            }),
                    )
                    .fill(if active {
                        pal.excel_green
                    } else {
                        pal.input_bg
                    })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if active {
                            pal.excel_green_bright
                        } else {
                            pal.ribbon_border
                        },
                    ))
                    .corner_radius(CornerRadius::same(14));
                    let r = ui.add(btn);
                    if r.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if r.clicked() {
                        state.feedback_dialog.category = cat;
                    }
                }
            });

            ui.add_space(10.0);
            ui.label(
                RichText::new("Başlık")
                    .font(bold_font(11.5))
                    .color(pal.text_primary),
            );
            ui.add_space(2.0);
            ui.add(
                egui::TextEdit::singleline(&mut state.feedback_dialog.title)
                    .desired_width(488.0)
                    .hint_text("Kısa ve açıklayıcı bir başlık yazın..."),
            );

            ui.add_space(8.0);
            ui.label(
                RichText::new("Açıklama")
                    .font(bold_font(11.5))
                    .color(pal.text_primary),
            );
            ui.add_space(2.0);
            ui.add(
                egui::TextEdit::multiline(&mut state.feedback_dialog.description)
                    .desired_width(488.0)
                    .desired_rows(5)
                    .hint_text("Adımları, beklenen davranışı veya önerinizi ayrıntılı yazın..."),
            );

            ui.add_space(8.0);
            ui.checkbox(
                &mut state.feedback_dialog.include_system_info,
                "Sistem bilgilerini otomatik ekle",
            );
            if state.feedback_dialog.include_system_info {
                Frame::new()
                    .fill(pal.grid_bg)
                    .stroke(Stroke::new(1.0_f32, pal.ribbon_border))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.set_width(472.0);
                        ui.label(
                            RichText::new(format!(
                                "AnvilGrid v{}  |  Windows  |  {}  |  RAM: {:.1} MB  |  multisampling=0",
                                updater::CURRENT_VERSION,
                                theme_label,
                                ram_mb.max(0.0)
                            ))
                            .font(regular_font(10.5))
                            .color(pal.text_muted),
                        );
                    });
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if fluent_primary_btn(ui, &pal, "GitHub'da Sorun Aç").clicked() {
                    let url = build_github_issue_url(
                        state.feedback_dialog.category,
                        &state.feedback_dialog.title,
                        &state.feedback_dialog.description,
                        state.feedback_dialog.include_system_info,
                        theme_label,
                        ram_mb,
                    );
                    open_url_in_browser(&url);
                    state.status_message =
                        "GitHub sorun bildirim sayfası tarayıcıda açıldı".to_string();
                }

                if fluent_secondary_btn(ui, &pal, "Raporu Kopyala").clicked() {
                    let md = build_feedback_markdown(
                        state.feedback_dialog.category,
                        &state.feedback_dialog.title,
                        &state.feedback_dialog.description,
                        state.feedback_dialog.include_system_info,
                        theme_label,
                        ram_mb,
                    );
                    ctx.copy_text(md);
                    state.status_message =
                        "Geri bildirim raporu Markdown olarak panoya kopyalandı".to_string();
                }

                if fluent_secondary_btn(ui, &pal, "Dosyaya Kaydet (.md)").clicked() {
                    let md = build_feedback_markdown(
                        state.feedback_dialog.category,
                        &state.feedback_dialog.title,
                        &state.feedback_dialog.description,
                        state.feedback_dialog.include_system_info,
                        theme_label,
                        ram_mb,
                    );
                    if !cfg!(test) {
                        if let Some(mut path) = rfd::FileDialog::new()
                            .set_title("Geri Bildirim Raporunu Kaydet")
                            .set_file_name("anvilgrid_geribildirim.md")
                            .add_filter("Markdown (*.md)", &["md"])
                            .save_file()
                        {
                            if path.extension().is_none() {
                                path.set_extension("md");
                            }
                            match std::fs::write(&path, md) {
                                Ok(_) => {
                                    state.status_message = format!(
                                        "Geri bildirim raporu kaydedildi: {}",
                                        path.file_name()
                                            .and_then(|s| s.to_str())
                                            .unwrap_or("rapor.md")
                                    );
                                }
                                Err(e) => {
                                    state.status_message =
                                        format!("Rapor kaydedilemedi: {}", e);
                                }
                            }
                        }
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fluent_secondary_btn(ui, &pal, "Kapat").clicked() {
                        state.feedback_dialog.open = false;
                    }
                });
            });
        });

    if !open {
        state.feedback_dialog.open = false;
    }
}
