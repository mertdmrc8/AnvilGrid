# RustExcel v3.0.0

**Saf Native Rust (`egui` / `glow`)** ile geliştirilen, MS Excel 365 arayüzüne ve çalışma mantığına sadık, **ultra düşük RAM tüketimli** yüksek performanslı elektronik tablo uygulaması.

> MS Excel'de 1 milyon satırlık bir dosyada filtreleyip satır silmek **10–12 GB RAM** tüketebilirken, RustExcel 1 milyon satır × 8 sütunda yalnızca **~76.8 MB veri belleği** kullanır ve 500.000 filtrelenmiş satırı **~150 ms** içinde silerek belleği **40.3 MB**'ye düşürür. Üretilen `.xlsx` dosyaları gerçek **Microsoft Excel** tarafından **0 onarım uyarısı** ile açılır.

## Öne Çıkan Özellikler (v3.0.0)
- **Çift Dilli Canlı Formül Motoru (71 TR ↔ EN İşlev):**
  - `TOPLA`/`SUM`, `ORTALAMA`/`AVERAGE`, `EĞER`/`IF`, `EĞERHATA`/`IFERROR`, `ÇOKEĞER`/`IFS`, `DÜŞEYARA`/`VLOOKUP`, `ÇAPRAZARA`/`XLOOKUP`, `İNDİS`/`INDEX`, `KAÇINCI`/`MATCH`, `ETOPLA`/`SUMIF`, `ÇOKETOPLA`/`SUMIFS`, `EĞERSAY`/`COUNTIF`, filtreye duyarlı `ALTTOPLAM`/`SUBTOTAL(101..109)`, metin/tarih/mantık/bilgi işlevleri
  - Artımlı DAG bağımlılık grafiği, `#CYCLE!` döngü koruması, canlı otomatik tamamlama, `fx` kataloğu, `Formülleri Göster`, `F4` (`$A$1` kilidi), `Alt+=` Otomatik Toplam ve tam OOXML `<f>` + `<v>` okuma/yazma
- **Özet Tablo (Pivot Table) & Canlı Etkileşimli Grafikler:**
  - `Ekle → Özet Tablo (Pivot)`: Satır/sütun gruplama (`Toplam`, `Say`, `Ortalama`, `Min`, `Mak`), aktif filtreye duyarlı otomatik özet sayfası
  - `Ekle → Sütun / Çizgi / Pasta Grafiği`: Fare üzeri değer/yüzde baloncuklu, yeniden boyutlandırılabilir canlı grafik penceresi
- **MS Excel 365 Arayüzü, Sağ Tık Menüleri & 177+ Sistem/Office Fontu:**
  - Koyu ve Açık mod, 8 tam fonksiyonel sekme, 40 renkli Office paletleri, 9 kenarlık türü + renkleri, `Aptos` / `Aptos Narrow` dahil tüm Windows ve Office CloudFonts desteği (lazy-load, sıfır RAM şişmesi)
  - Bağlam duyarlı **Hücre / Satır Başlığı / Sütun Başlığı Sağ Tık Menüleri** + **Mini Biçimlendirme Çubuğu** (`Menülerde ara`, `Seçili Hücre Değerine Göre Filtrele`, `Aşağı Açılan Listeden Al`, `Sırala`, `Yeni Not`, `Ekle/Sil`)
  - `Ctrl+K` Hızlı Komut Paleti, kaydedilmemiş değişiklik koruması (Kapat / Yeni Kitap / Dosya Aç)
- **Koşullu Biçimlendirme, Birleştirme, Akıllı Doldurma & Veri Doğrulama:**
  - 8 koşullu biçimlendirme kuralı (`>`, `<`, `Arasında`, `Eşittir`, `İçerir`, `Yinelenenler`, `Veri Çubuğu`, `3 Renkli Isı Ölçeği`)
  - Hücre birleştirme ve ortalama (`<mergeCells>` tam uyumlu), hücre notları (kırmızı köşe üçgeni + hover baloncuk)
  - Sürüklenebilir **Doldurma Tutamacı (Fill Handle)** + `Ctrl+D`/`Ctrl+R` (formül kaydırma, aritmetik seri, `SHP-40001 → SHP-40002` kod serisi)
  - Veri Doğrulama (Açılır Liste `▾` ve Sayı Aralığı), 3 düzeyli Çoklu Sıralama, `Ctrl+Yön Tuşları` veri bloğu zıplama
- **Çoklu Format, AutoFilter & Yazdırılabilir HTML/PDF Rapor:**
  - `.xlsx` / `.xlsm`, `.csv` / `.tsv` (`UTF-8` & `Windows-1254`), `.xls` / `.xlsb` / `.ods`
  - **Filtrelenen Satırları Sil** / **Sadece Tut** / **Seçili Satırları Sil** (gizli satırları korur, disk taşmalı LZ4 Undo)
  - `Dosya → HTML Rapor / Yazdır`: Stilleri, birleşik hücreleri ve `@media print` düzeniyle tek dosya rapor
  - Türkçe **Windows Setup Kurulumu** (`Program Files\RustExcel`, Program Ekle/Kaldır destekli) ve GitHub Releases otomatik güncelleme

## Mimari
- `crates/core` — Sütun bazlı (`ColumnData`) veri motoru, `StringPool`, RLE stil sıkıştırma, 1-bit `BitMask` AutoFilter, disk taşmalı `UndoStack`, Koşullu Biçimlendirme, Veri Doğrulama ve Pivot motoru
- `crates/formula` — Çift dilli (TR↔EN) Lexer/Parser, 71 işlevli değerlendirici, DAG artımlı yeniden hesaplama ve formül başvuru kaydırıcı
- `crates/io` — Akışlı MS Excel uyumlu `.xlsx`/`.xlsm` okuyucu/yazıcı, `memmap2` CSV/TSV, `.xls`/`.xlsb`/`.ods` adaptörü ve HTML5 rapor dışa aktarıcısı
- `crates/app` — Saf native `eframe`/`egui` (`glow`) arayüzü, sağ tık menüleri + Mini Toolbar, canlı grafikler ve GitHub otomatik güncelleyici

## Derleme ve Test
```bash
cargo build --release -p rustexcel-app
cargo test --workspace --release -- --nocapture
```
