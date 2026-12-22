# RustExcel

**Saf Native Rust (`egui` / `wgpu`)** ile geliştirilen, MS Excel arayüzüne ve çalışma mantığına sadık, **ultra düşük RAM tüketimli** yüksek performanslı elektronik tablo uygulaması.

> MS Excel'de 1 milyon satırlık bir dosyada filtreleyip satır silmek **10–12 GB RAM** tüketebilirken, RustExcel sütun bazlı bellek motoru, bitmask filtreleme ve yerinde (in-place) sıkıştırma sayesinde aynı işlemi **~150–350 MB RAM** bandında ve milisaniyeler içinde tamamlar.

## Öne Çıkan Özellikler (Faz 1)
- **Çoklu Format Desteği:**
  - `.xlsx` / `.xlsm` — Özel akışlı (streaming) `zip` + `quick-xml` okuyucu ve yazıcı
  - `.csv` / `.tsv` — `memmap2` tabanlı yüksek hızlı okuma, otomatik ayırıcı (`,`, `;`, `\t`, `|`) ve Türkçe `UTF-8` / `Windows-1254` kodlama algılama
  - `.xls` / `.xlsb` / `.ods` — `calamine` entegrasyonu ile eski Excel ve LibreOffice uyumluluğu
- **MS Excel Arayüzü (WebView'suz Saf Native):**
  - Excel Yeşili (`#217346`) şerit menü (`Dosya`, `Giriş`, `Veri`, `Formüller`, `Görünüm`)
  - Ad Kutusu (`A500000` yazıp atlama), Formül Çubuğu (`fx`), Sayfa Sekmeleri ve Durum Çubuğu (`Ortalama`, `Sayı`, `Toplam`, canlı **RAM MB** göstergesi)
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
