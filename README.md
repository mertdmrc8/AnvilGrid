# RustExcel

**Saf Native Rust (`egui` / `glow`)** ile geliştirilen, MS Excel 365 arayüzüne ve çalışma mantığına sadık, **ultra düşük RAM tüketimli** yüksek performanslı elektronik tablo uygulaması.

> MS Excel'de 1 milyon satırlık bir dosyada filtreleyip satır silmek **10–12 GB RAM** tüketebilirken, RustExcel boş sayfada yalnızca **~82 MB RAM** (tek dosya `6.37 MB .exe`), 1 milyon satır × 8 sütunda ise yalnızca **~77 MB veri belleği** kullanır ve 500.000 filtrelenmiş satırı **< 1 saniyede** silerek belleği **40 MB**'ye düşürür.

## Öne Çıkan Özellikler (v0.2.0)
- **Çoklu Format Desteği:**
  - `.xlsx` / `.xlsm` — Özel akışlı (streaming) `zip` + `quick-xml` okuyucu ve yazıcı
  - `.csv` / `.tsv` — `memmap2` tabanlı yüksek hızlı okuma, otomatik ayırıcı (`,`, `;`, `\t`, `|`) ve Türkçe `UTF-8` / `Windows-1254` kodlama algılama
  - `.xls` / `.xlsb` / `.ods` — `calamine` entegrasyonu ile eski Excel ve LibreOffice uyumluluğu
- **MS Excel 365 Arayüzü (WebView'suz Saf Native — Koyu ve Açık Mod):**
  - MS Excel 365 sekmeleri (`Dosya`, `Giriş`, `Ekle`, `Sayfa Düzeni`, `Formüller`, `Veri`, `Gözden Geçir`, `Görünüm`), vektörel çizgi simgeleri ve alt grup başlıkları (`Pano`, `Yazı Tipi`, `Hizalama`, `Sayı`, `Hücreler`, `Düzenleme`, `Sırala ve Filtre Uygula`, `Veri Araçları`, `Koyu Mod`)
  - Keskin piksel hizalı Windows `Segoe UI` + `Segoe UI Semibold` yazı tipleri (MSAA bulanıklığı olmadan)
  - Ad Kutusu (`A500000` yazıp atlama), `× / ✓ / fx` Formül Çubuğu, Sayfa Sekmeleri ve Durum Çubuğu (`Ortalama`, `Sayı`, `Toplam`, canlı **RAM MB** göstergesi)
  - 64-bit sanal kaydırmalı GPU ızgara (ekranda yalnızca görünür hücreler çizilir)
- **Excel AutoFilter & Sıfır-Şişme Toplu Silme:**
  - Sütun başlığından arama kutulu benzersiz değer listesi, metin/sayı/boşluk koşul filtreleri, A→Z / Z→A paralel sıralama
  - **Filtrelenen (Görünür) Satırları Sil** & **Sadece Filtrelenenleri Tut** — sütunları tek tek yerinde sıkıştırır; 25.000+ satırlık silmelerin Geri Al (`Ctrl+Z`) kaydı LZ4 ile sıkıştırılarak geçici diske yazılır
  - **Görünür Satırları Dışa Aktar** — aktif filtre sonucunu tek tıkla yeni `.xlsx` veya `.csv` olarak kaydeder
- **GitHub Releases Otomatik Güncelleme:**
  - Açılışta ve `Dosya -> Güncellemeleri Denetle` üzerinden yeni sürümü kontrol eder, Windows üzerinde tek tıkla indirip günceller ve yeniden başlatır.

## Mimari
- `crates/core` — Sütun bazlı (`ColumnData`) veri motoru, sıfır kopyalı `StringPool`, RLE stil sıkıştırma (`RleStyleColumn`), 1-bit `BitMask` AutoFilter ve disk taşmalı `UndoStack`
- `crates/io` — Akışlı `.xlsx`/`.xlsm` okuyucu/yazıcı, `memmap2` CSV/TSV ve `.xls`/`.xlsb`/`.ods` adaptörü
- `crates/app` — `eframe` / `egui` (`wgpu`) native masaüstü arayüzü ve GitHub otomatik güncelleyici

## Derleme ve Çalıştırma
```bash
cargo build --release -p rustexcel-app
./target/release/RustExcel.exe
```

## Test ve 1 Milyon Satır Performans Testi
```bash
cargo test --workspace --release -- --nocapture
```

## Yol Haritası
- **Faz 1 (Tamamlandı):** Saf Native Excel arayüzü, tüm formatlarda açma/kaydetme, AutoFilter, düşük RAM toplu satır silme, disk taşmalı Undo, otomatik güncelleme.
- **Faz 2 (Sıradaki):** Çift dilli (Türkçe `TOPLA`/`EĞER`/`DÜŞEYARA`/`ALTTOPLAM` ↔ İngilizce `SUM`/`IF`/`VLOOKUP`/`SUBTOTAL`) formül motoru ve DAG bağımlılık grafiği.
- **Faz 3:** İleri koşullu biçimlendirme, kenarlık/font düzenleyiciler, metni sütunlara dönüştürme ve pivot özetleri.
