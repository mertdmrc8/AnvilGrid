# AnvilGrid v8.2.0

**Anvil Launcher** ekosisteminin **Saf Native Rust (`egui` / `glow`)** ile geliştirilen, MS Excel 365 arayüzüne ve çalışma mantığına tam sadık, **ultra düşük RAM tüketimli** yüksek performanslı elektronik tablo uygulaması.

> MS Excel'de 1 milyon satırlık bir dosyada filtreleyip satır silmek **10–12 GB RAM** tüketebilirken, AnvilGrid 1 milyon satır × 10 sütunda yalnızca **~96 MB veri belleği (~99 MB OS RSS)** kullanır; 3-sütunlu AutoFilter **~7 ms**, 50K dağınık satır silme **~49 ms**, LZ4 disk taşmalı `Ctrl+Z` **~180 ms**, 1M satır çoklu sıralama **~106 ms** sürer. 200.000 satır stilli + formüllü `.xlsx` dosyası **~104 ms** içinde kaydedilir ve gerçek **Microsoft Excel** tarafından **0 onarım uyarısı** ile açılır.

## Öne Çıkan Özellikler (v8.2.0)
- **115 Çift Dilli (TR ↔ EN) Canlı Formül Motoru & Tanımlı Adlar:**
  - Finansal (`DEVRESEL_ÖDEME`/`PMT`, `GD`/`FV`, `BD`/`PV`, `NBD`/`NPV`, `TAKSİT_SAYISI`/`NPER`), Matematik & Trigonometri (`TOPLA`, `ALTTOPLAM`, `TAVANAYUVARLA`, `TABANAYUVARLA`, `KUVVET`, `KAREKÖK`, `LN`, `LOG`, `SİN`/`COS`/`TAN`, `ÇARPINIM`, `RASTGELEARADA`), İstatistik (`ORTALAMA`, `ORTANCA`, `BÜYÜK`, `KÜÇÜK`, `RANK`, `STDSAPMA`, `VAR`, `YÜZDEBİRLİK`, `ETOPLA`, `ÇOKETOPLA`, `ÇOKORTALAMAEĞER`, `ÇOKEĞERMAK`, `ÇOKEĞERMİN`), Arama (`DÜŞEYARA`, `YATAYARA`, `ÇAPRAZARA`, `İNDİS`, `KAÇINCI`, `ELEMAN`), Metin (`METNEÇEVİR`, `METİNBİRLEŞTİR`, `SOLDAN`, `SAĞDAN`, `PARÇAAL`, `YERİNEKOY`, `ÖZDEŞ`, `TEMİZ`), Tarih (`BUGÜN`, `ŞİMDİ`, `SERİAY`, `SERİTARİH`, `HAFTANINGÜNÜ`, `TAMİŞGÜNÜ`)
  - Artımlı DAG bağımlılık grafiği, `#CYCLE!` döngü koruması, `Ad Yöneticisi` (`<definedNames>`), canlı otomatik tamamlama, `fx` kataloğu, `Formülleri Göster`, `F4` (`$A$1`) ve `Alt+=`
- **Formül Denetleme, Hızlı Doldurma (`Ctrl+E`) & Hedef Ara (Goal Seek):**
  - `Formüller → Etkileyenleri İzle / Bağımlıları İzle / Okları Kaldır / Hata Denetimi` — ızgara üzerinde canlı mavi/turuncu vektörel bağımlılık okları
  - `Veri → Hızlı Doldurma (Ctrl+E)`: Örnek hücreden ayırıcı sonek/önek, birleştirme, büyük/küçük harf ve baş harf+soyad örüntülerini otomatik çıkarıp tüm sütunu doldurur
  - `Veri → Hedef Ara (Goal Seek)`: Hedef formül değerine ulaşmak için giriş hücresini sayısal çözücüyle otomatik hesaplar
- **Özet Tablo (Pivot Table), Canlı Grafikler & Tablo Stilleri:**
  - `Ekle → Özet Tablo (Pivot)`: Filtreye duyarlı satır/sütun gruplama (`Toplam`, `Say`, `Ortalama`, `Min`, `Mak`)
  - `Ekle → Sütun / Çizgi / Pasta Grafiği`: Fare üzeri değer ve yüzde baloncuklu, canlı grafik penceresi
  - `Giriş → Tablo Biçimi`: 5 MS Office tablo teması (kalın başlık, zebra satırlar, kenarlık ve AutoFilter)
- **MS Excel 365 Arayüzü, Sağ Tık Menüleri, Özel Yapıştır & 177+ Sistem/Office Fontu:**
  - Bağlam duyarlı **Hücre / Satır Başlığı / Sütun Başlığı Sağ Tık Menüleri** + **Mini Biçimlendirme Çubuğu** (`Menülerde ara`, `Özel Yapıştır...` + **Devrik Dönüşüm**, `Seçili Hücre Değerine Göre Filtrele`, `Aşağı Açılan Listeden Al...`, `Ad Tanımla...`, `Bağlantı / Köprü Aç`, `Satır Yüksekliği...`, `Gizle / Göster`)
  - **Sayfa Sekmesi Sağ Tık Menüsü**: Yeniden Adlandır, Sayfayı Çoğalt, Sola/Sağa Taşı, Sekme Rengi (`<tabColor>`), Sayfayı Sil
  - `Ctrl+K` Hızlı Komut Paleti, akıllı 2D `Bölmeleri Dondur`, kaydedilmemiş değişiklik koruması
- **Tam MS Excel OOXML Kalıcılığı & Çoklu Format:**
  - `.xlsx` / `.xlsm` (özel `<numFmts>` binlik ayırıcılarla `₺`/`$`/`€`, `<definedNames>`, `<mergeCells>`, `<conditionalFormatting>` + `<dxfs>`, `<dataValidations>`, `<hyperlinks>` + harici `_rels`, `<tabColor>`, satır yüksekliği `ht`, gizli satır/sütun `hidden="1"`), `.csv` / `.tsv`, `.xls` / `.xlsb` / `.ods`, yazdırılabilir **HTML5 / PDF Raporu**
  - Türkçe **Windows Setup Kurulumu** (`Program Files\AnvilGrid`, Program Ekle/Kaldır destekli) ve GitHub Releases otomatik güncelleme

## Mimari
- `crates/core` — Sütun bazlı (`ColumnData`) veri motoru, `StringPool`, RLE stil sıkıştırma, 1-bit `BitMask` AutoFilter, LZ4 disk taşmalı `UndoStack`, Koşullu Biçimlendirme, Veri Doğrulama, Pivot, Tablo Biçimi ve Flash Fill motoru
- `crates/formula` — Çift dilli (TR↔EN) Lexer/Parser, 115 işlevli değerlendirici, DAG artımlı yeniden hesaplama, Formül Denetleme (`audit`) ve Hedef Ara (`goal_seek`)
- `crates/io` — Gerçek MS Excel 0-uyarı uyumlu akışlı `.xlsx`/`.xlsm` okuyucu/yazıcı, `memmap2` CSV/TSV, `.xls`/`.xlsb`/`.ods` adaptörü ve HTML5 rapor dışa aktarıcısı
- `crates/app` — Saf native `eframe`/`egui` (`glow`) arayüzü, sağ tık menüleri + Mini Toolbar, canlı grafikler ve GitHub otomatik güncelleyici

## Derleme ve Test
```bash
cargo build --release -p anvilgrid-app
cargo test --workspace --release -- --nocapture
```
