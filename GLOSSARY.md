# RustExcel Domain Glossary & Module Seams

Bu sözlük projedeki temel alan terimlerini ve test edilen derin modül sınırlarını (**seams**) tanımlar.

## Domain Terms

- **Workbook (`rustexcel-core`)**: Çok sayfalı elektronik tablo belgesi; ortak `StringPool`, tekilleştirilmiş `StyleTable` ve disk taşmalı LZ4 `UndoStack` barındırır.
- **Sheet (`rustexcel-core`)**: Sütun tabanlı (`ColumnData`) depolama, RLE stil sütunları (`RleStyleColumn`), 1-bit `BitMask`, `SheetFilter`, birleşik hücreler (`MergeRange`), koşullu biçimlendirme kuralları (`CondFormatRule`), veri doğrulama kuralları (`DataValidation`), hücre notları (`comments`) ve grafik tanımları (`ChartSpec`) içeren çalışma sayfası.
- **Physical Row vs Visual Row**: `Physical Row`, verinin sütunlardaki gerçek indeksidir (`0..row_count`). `Visual Row`, aktif `SheetFilter` altında ekranda görünen satır indeksidir (`0..visible_rows.len()`).
- **FormulaEngine (`rustexcel-formula`)**: Çift dilli (Türkçe ↔ İngilizce) Excel formül çözümleyici, değerlendirici ve artımlı bağımlılık grafiği (DAG) motoru. Formüller dahili bellekte ve `.xlsx` içinde kanonik İngilizce biçimde saklanır, arayüz tercihine göre TR veya EN gösterilir.
- **PivotEngine (`rustexcel-core`)**: Ham veri sayfasından milisaniyede gruplanmış özet tablo (Satır / Sütun / Toplam-Sayı-Ortalama-Min-Mak) üreten analitik motor.
- **XlsxCodec (`rustexcel-io`)**: Akış tabanlı (streaming) `.xlsx`/`.xlsm` okuyucu ve yazıcı; veriler, stiller, kenarlıklar, formüller (`<f>`), birleşik hücreler (`<mergeCells>`), otomatik filtreler (`<autoFilter>`), donmuş bölmeler ve sütun genişliklerini round-trip korur.
- **AppState (`rustexcel-app`)**: `egui` arayüzünün tek gerçeklik kaynağı; başsız (headless) `egui::Context` test sınırı üzerinden tam tıklama/klavye/kapatma senaryolarıyla test edilir.

## Pre-Agreed Test Seams

1. **`FormulaEngine` seam** (`crates/formula/tests/`): Çift dilli sözdizimi, 70+ Excel işlevi, DAG artımlı yeniden hesaplama, döngü koruması (`#CYCLE!`), `ALTTOPLAM`/`SUBTOTAL` filtre uyumu, sayfalar arası başvurular ve referans kaydırma (`shift_formula_references`).
2. **`Workbook` & `PivotEngine` seam** (`crates/core/`, `crates/io/tests/`): 1M satır bellek/hız bütçesi, kademeli AutoFilter, gizli satırları koruyan silme, birleşik hücreler, koşullu biçimlendirme değerlendirmesi, veri doğrulama, çoklu sıralama, sütun/satır işlemleri ve özet tablo üretimi.
3. **`XlsxCodec` & Export seam** (`crates/io/tests/`): `.xlsx` (formül + stil + kenarlık + birleşik hücre + filtre), `.csv` (UTF-8 / Windows-1254) ve HTML/rapor dışa aktarma round-trip doğrulaması (`calamine` ile bağımsız doğrulama dahil).
4. **Headless `AppState` UI seam** (`crates/app/src/main.rs`): Gerçek fare/klavye/kapatma olayları, 177+ sistem/Office fontu, açılır pencereler, formül otomatik tamamlama, doldurma tutamacı ve komut paleti.
