//! Çift dilli (Türkçe ↔ İngilizce) MS Excel fonksiyon sözlüğü ve sözdizimi çeviricisi.
//!
//! Tüm formüller dahili bellekte ve `.xlsx` dosyalarında standart İngilizce kanonik biçimde
//! (`=IF(A1>10, SUM(B1:B10), 0)`) saklanır. Kullanıcı Türkçe veya İngilizce giriş yapabilir;
//! arayüz tercihine göre Türkçe (`=EĞER(A1>10; TOPLA(B1:B10); 0)`) veya İngilizce gösterilir.

/// Bir Excel fonksiyonunun iki dilli meta verisi (otomatik tamamlama ve `fx` kataloğu için).
#[derive(Clone, Copy, Debug)]
pub struct FuncMeta {
    pub en: &'static str,
    pub tr: &'static str,
    pub category: &'static str,
    pub syntax_tr: &'static str,
    pub syntax_en: &'static str,
    pub description_tr: &'static str,
}

/// Desteklenen tüm Excel fonksiyonlarının kanonik İngilizce ↔ Türkçe eşleme tablosu.
pub const FUNCTION_CATALOG: &[FuncMeta] = &[
    // Matematik & İstatistik
    FuncMeta { en: "SUM", tr: "TOPLA", category: "Matematik", syntax_tr: "TOPLA(sayı1; [sayı2]; ...)", syntax_en: "SUM(number1, [number2], ...)", description_tr: "Verilen hücre veya aralıktaki sayıların toplamını hesaplar." },
    FuncMeta { en: "SUMSQ", tr: "TOPKARE", category: "Matematik", syntax_tr: "TOPKARE(sayı1; [sayı2]; ...)", syntax_en: "SUMSQ(number1, [number2], ...)", description_tr: "Bağımsız değişkenlerin karelerinin toplamını döndürür." },
    FuncMeta { en: "SUBTOTAL", tr: "ALTTOPLAM", category: "Matematik", syntax_tr: "ALTTOPLAM(işlev_sayısı; başvuru1; ...)", syntax_en: "SUBTOTAL(function_num, ref1, ...)", description_tr: "Filtrelenmiş listede yalnızca görünür satırlar üzerinde toplama/ortalama/sayma yapar (ör. 109 = TOPLA)." },
    FuncMeta { en: "AVERAGE", tr: "ORTALAMA", category: "İstatistik", syntax_tr: "ORTALAMA(sayı1; [sayı2]; ...)", syntax_en: "AVERAGE(number1, [number2], ...)", description_tr: "Sayısal değerlerin aritmetik ortalamasını döndürür." },
    FuncMeta { en: "COUNT", tr: "SAY", category: "İstatistik", syntax_tr: "SAY(değer1; [değer2]; ...)", syntax_en: "COUNT(value1, [value2], ...)", description_tr: "Aralıktaki sayı içeren hücrelerin sayısını döndürür." },
    FuncMeta { en: "COUNTA", tr: "BAĞ_DEĞ_DOLU_SAY", category: "İstatistik", syntax_tr: "BAĞ_DEĞ_DOLU_SAY(değer1; ...)", syntax_en: "COUNTA(value1, ...)", description_tr: "Boş olmayan tüm hücrelerin sayısını döndürür." },
    FuncMeta { en: "COUNTBLANK", tr: "BOŞLUKSAY", category: "İstatistik", syntax_tr: "BOŞLUKSAY(aralık)", syntax_en: "COUNTBLANK(range)", description_tr: "Aralıktaki boş hücre sayısını döndürür." },
    FuncMeta { en: "MIN", tr: "MİN", category: "İstatistik", syntax_tr: "MİN(sayı1; [sayı2]; ...)", syntax_en: "MIN(number1, [number2], ...)", description_tr: "En küçük sayısal değeri döndürür." },
    FuncMeta { en: "MAX", tr: "MAK", category: "İstatistik", syntax_tr: "MAK(sayı1; [sayı2]; ...)", syntax_en: "MAX(number1, [number2], ...)", description_tr: "En büyük sayısal değeri döndürür." },
    FuncMeta { en: "MEDIAN", tr: "ORTANCA", category: "İstatistik", syntax_tr: "ORTANCA(sayı1; ...)", syntax_en: "MEDIAN(number1, ...)", description_tr: "Verilen sayıların medyanını (ortanca değerini) hesaplar." },
    FuncMeta { en: "ROUND", tr: "YUVARLA", category: "Matematik", syntax_tr: "YUVARLA(sayı; basamak_sayısı)", syntax_en: "ROUND(number, num_digits)", description_tr: "Sayıyı belirtilen ondalık basamağa yuvarlar." },
    FuncMeta { en: "ROUNDUP", tr: "YUKARIYUVARLA", category: "Matematik", syntax_tr: "YUKARIYUVARLA(sayı; basamak)", syntax_en: "ROUNDUP(number, num_digits)", description_tr: "Sayıyı sıfırdan uzağa doğru yukarı yuvarlar." },
    FuncMeta { en: "ROUNDDOWN", tr: "AŞAĞIYUVARLA", category: "Matematik", syntax_tr: "AŞAĞIYUVARLA(sayı; basamak)", syntax_en: "ROUNDDOWN(number, num_digits)", description_tr: "Sayıyı sıfıra doğru aşağı yuvarlar." },
    FuncMeta { en: "INT", tr: "TAMSAYI", category: "Matematik", syntax_tr: "TAMSAYI(sayı)", syntax_en: "INT(number)", description_tr: "Sayıyı en yakın küçük tamsayıya aşağı yuvarlar." },
    FuncMeta { en: "ABS", tr: "MUTLAK", category: "Matematik", syntax_tr: "MUTLAK(sayı)", syntax_en: "ABS(number)", description_tr: "Bir sayının mutlak değerini döndürür." },
    FuncMeta { en: "MOD", tr: "MOD", category: "Matematik", syntax_tr: "MOD(sayı; bölen)", syntax_en: "MOD(number, divisor)", description_tr: "Bölme işleminden kalanı döndürür." },
    FuncMeta { en: "POWER", tr: "KUVVET", category: "Matematik", syntax_tr: "KUVVET(sayı; üs)", syntax_en: "POWER(number, power)", description_tr: "Sayının belirtilen kuvvetini hesaplar." },
    FuncMeta { en: "SQRT", tr: "KAREKÖK", category: "Matematik", syntax_tr: "KAREKÖK(sayı)", syntax_en: "SQRT(number)", description_tr: "Pozitif sayının karekökünü döndürür." },
    FuncMeta { en: "PRODUCT", tr: "ÇARPIM", category: "Matematik", syntax_tr: "ÇARPIM(sayı1; [sayı2]; ...)", syntax_en: "PRODUCT(number1, ...)", description_tr: "Verilen tüm sayıların çarpımını döndürür." },
    FuncMeta { en: "SUMPRODUCT", tr: "TOPLA.ÇARPIM", category: "Matematik", syntax_tr: "TOPLA.ÇARPIM(dizi1; dizi2; ...)", syntax_en: "SUMPRODUCT(array1, array2, ...)", description_tr: "Karşılık gelen elemanları çarpıp toplamını döndürür." },

    // Koşullu İstatistik
    FuncMeta { en: "COUNTIF", tr: "EĞERSAY", category: "Koşullu", syntax_tr: "EĞERSAY(aralık; ölçüt)", syntax_en: "COUNTIF(range, criteria)", description_tr: "Belirtilen ölçüte uyan hücreleri sayar (ör. \">100\", \"AKTIF\")." },
    FuncMeta { en: "COUNTIFS", tr: "ÇOKEĞERSAY", category: "Koşullu", syntax_tr: "ÇOKEĞERSAY(aralık1; ölçüt1; ...)", syntax_en: "COUNTIFS(range1, criteria1, ...)", description_tr: "Birden fazla ölçüte aynı anda uyan satırları sayar." },
    FuncMeta { en: "SUMIF", tr: "ETOPLA", category: "Koşullu", syntax_tr: "ETOPLA(aralık; ölçüt; [toplam_aralığı])", syntax_en: "SUMIF(range, criteria, [sum_range])", description_tr: "Ölçüte uyan hücrelerin toplamını hesaplar." },
    FuncMeta { en: "SUMIFS", tr: "ÇOKETOPLA", category: "Koşullu", syntax_tr: "ÇOKETOPLA(toplam_aralığı; ölçüt_aralık1; ölçüt1; ...)", syntax_en: "SUMIFS(sum_range, criteria_range1, criteria1, ...)", description_tr: "Birden fazla koşulu sağlayan satırları toplar." },
    FuncMeta { en: "AVERAGEIF", tr: "EĞERORTALAMA", category: "Koşullu", syntax_tr: "EĞERORTALAMA(aralık; ölçüt; [ort_aralığı])", syntax_en: "AVERAGEIF(range, criteria, [avg_range])", description_tr: "Ölçüte uyan hücrelerin ortalamasını hesaplar." },

    // Mantıksal
    FuncMeta { en: "IF", tr: "EĞER", category: "Mantıksal", syntax_tr: "EĞER(koşul; doğruysa; [yanlışsa])", syntax_en: "IF(logical_test, value_if_true, [value_if_false])", description_tr: "Koşul doğruysa birinci, yanlışsa ikinci değeri döndürür." },
    FuncMeta { en: "IFS", tr: "ÇOKEĞER", category: "Mantıksal", syntax_tr: "ÇOKEĞER(koşul1; değer1; koşul2; değer2; ...)", syntax_en: "IFS(test1, val1, test2, val2, ...)", description_tr: "Birden çok koşulu sırayla kontrol edip ilk doğru sonucu döndürür." },
    FuncMeta { en: "AND", tr: "VE", category: "Mantıksal", syntax_tr: "VE(mantıksal1; [mantıksal2]; ...)", syntax_en: "AND(logical1, [logical2], ...)", description_tr: "Tüm bağımsız değişkenler DOĞRU ise DOĞRU döndürür." },
    FuncMeta { en: "OR", tr: "YADA", category: "Mantıksal", syntax_tr: "YADA(mantıksal1; [mantıksal2]; ...)", syntax_en: "OR(logical1, [logical2], ...)", description_tr: "En az bir bağımsız değişken DOĞRU ise DOĞRU döndürür." },
    FuncMeta { en: "NOT", tr: "DEĞİL", category: "Mantıksal", syntax_tr: "DEĞİL(mantıksal)", syntax_en: "NOT(logical)", description_tr: "Mantıksal değeri tersine çevirir." },
    FuncMeta { en: "XOR", tr: "ÖZELVEYA", category: "Mantıksal", syntax_tr: "ÖZELVEYA(mantıksal1; ...)", syntax_en: "XOR(logical1, ...)", description_tr: "Tek sayıda DOĞRU argüman varsa DOĞRU döndürür." },
    FuncMeta { en: "IFERROR", tr: "EĞERHATA", category: "Mantıksal", syntax_tr: "EĞERHATA(değer; hatalıysa_değer)", syntax_en: "IFERROR(value, value_if_error)", description_tr: "Formül hata verirse yedek değeri, yoksa sonucu döndürür." },
    FuncMeta { en: "IFNA", tr: "EĞERYOKSA", category: "Mantıksal", syntax_tr: "EĞERYOKSA(değer; yoksa_değer)", syntax_en: "IFNA(value, value_if_na)", description_tr: "Sonuç #YOK (#N/A) ise yedek değeri döndürür." },
    FuncMeta { en: "SWITCH", tr: "DEĞİŞTİR", category: "Mantıksal", syntax_tr: "DEĞİŞTİR(ifade; değer1; sonuç1; ...; [varsayılan])", syntax_en: "SWITCH(expr, val1, res1, ..., [default])", description_tr: "Bir ifadeyi değer listesiyle eşleştirip karşılığını döndürür." },
    FuncMeta { en: "TRUE", tr: "DOĞRU", category: "Mantıksal", syntax_tr: "DOĞRU()", syntax_en: "TRUE()", description_tr: "Mantıksal TRUE (DOĞRU) değerini döndürür." },
    FuncMeta { en: "FALSE", tr: "YANLIŞ", category: "Mantıksal", syntax_tr: "YANLIŞ()", syntax_en: "FALSE()", description_tr: "Mantıksal FALSE (YANLIŞ) değerini döndürür." },

    // Arama & Başvuru
    FuncMeta { en: "VLOOKUP", tr: "DÜŞEYARA", category: "Arama", syntax_tr: "DÜŞEYARA(aranan; tablo; sütun_indis; [aralık_bak])", syntax_en: "VLOOKUP(lookup_value, table_array, col_index, [range_lookup])", description_tr: "Tablonun ilk sütununda değeri arar, aynı satırdaki hedef sütunu döndürür." },
    FuncMeta { en: "HLOOKUP", tr: "YATAYARA", category: "Arama", syntax_tr: "YATAYARA(aranan; tablo; satır_indis; [aralık_bak])", syntax_en: "HLOOKUP(lookup_value, table_array, row_index, [range_lookup])", description_tr: "Tablonun ilk satırında değeri arar, hedef satırdaki sonucu döndürür." },
    FuncMeta { en: "XLOOKUP", tr: "ÇAPRAZARA", category: "Arama", syntax_tr: "ÇAPRAZARA(aranan; arama_dizisi; dönüş_dizisi; [bulunamazsa]; [eşleştirme]; [arama])", syntax_en: "XLOOKUP(lookup, lookup_array, return_array, [if_not_found], [match_mode], [search_mode])", description_tr: "Modern arama fonksiyonu: herhangi bir yönde arar ve tek veya çok sütunlu taşma (spill) sonucu döndürür." },
    FuncMeta { en: "FILTER", tr: "FİLTRE", category: "Dinamik Dizi", syntax_tr: "FİLTRE(dizi; dahil_et; [boşsa])", syntax_en: "FILTER(array, include, [if_empty])", description_tr: "Koşulu sağlayan satır veya sütunları dinamik dizi (spill) olarak filtreler." },
    FuncMeta { en: "UNIQUE", tr: "BENZERSİZ", category: "Dinamik Dizi", syntax_tr: "BENZERSİZ(dizi; [sütuna_göre]; [tam_bir_kez])", syntax_en: "UNIQUE(array, [by_col], [exactly_once])", description_tr: "Aralıktaki benzersiz satır veya değerleri dinamik dizi (spill) olarak döndürür." },
    FuncMeta { en: "SORT", tr: "SIRALA", category: "Dinamik Dizi", syntax_tr: "SIRALA(dizi; [sıralama_dizini]; [sıralama_düzeni]; [sütuna_göre])", syntax_en: "SORT(array, [sort_index], [sort_order], [by_col])", description_tr: "Bir aralığı veya dinamik diziyi artan (1) ya da azalan (-1) sırayla sıralar." },
    FuncMeta { en: "SEQUENCE", tr: "SIRALI", category: "Dinamik Dizi", syntax_tr: "SIRALI(satırlar; [sütunlar]; [başlangıç]; [adım])", syntax_en: "SEQUENCE(rows, [columns], [start], [step])", description_tr: "Ardışık sayılardan oluşan dinamik bir matris (spill) üretir." },
    FuncMeta { en: "INDEX", tr: "İNDİS", category: "Arama", syntax_tr: "İNDİS(dizi; satır_sayısı; [sütun_sayısı])", syntax_en: "INDEX(array, row_num, [col_num])", description_tr: "Aralıktaki belirli satır ve sütun kesişimindeki değeri döndürür." },
    FuncMeta { en: "MATCH", tr: "KAÇINCI", category: "Arama", syntax_tr: "KAÇINCI(aranan; aralık; [eşleştir_tür])", syntax_en: "MATCH(lookup_value, lookup_array, [match_type])", description_tr: "Değerin aralık içindeki 1-tabanlı konumunu döndürür." },
    FuncMeta { en: "INDIRECT", tr: "DOLAYLI", category: "Arama", syntax_tr: "DOLAYLI(başvuru_metni; [a1])", syntax_en: "INDIRECT(ref_text, [a1])", description_tr: "Metin dizesiyle belirtilen hücre veya aralık başvurusunu dinamik olarak döndürür." },
    FuncMeta { en: "OFFSET", tr: "KAYDIR", category: "Arama", syntax_tr: "KAYDIR(başvuru; satırlar; sütunlar; [yükseklik]; [genişlik])", syntax_en: "OFFSET(reference, rows, cols, [height], [width])", description_tr: "Verilen başvurudan belirli satır ve sütun uzaklığındaki hücre/aralığı döndürür." },
    FuncMeta { en: "ROW", tr: "SATIR", category: "Arama", syntax_tr: "SATIR([başvuru])", syntax_en: "ROW([reference])", description_tr: "Başvurunun satır numarasını döndürür." },
    FuncMeta { en: "COLUMN", tr: "SÜTUN", category: "Arama", syntax_tr: "SÜTUN([başvuru])", syntax_en: "COLUMN([reference])", description_tr: "Başvurunun sütun numarasını döndürür." },
    FuncMeta { en: "ROWS", tr: "SATIRSAY", category: "Arama", syntax_tr: "SATIRSAY(aralık)", syntax_en: "ROWS(array)", description_tr: "Aralıktaki satır sayısını döndürür." },
    FuncMeta { en: "COLUMNS", tr: "SÜTUNSAY", category: "Arama", syntax_tr: "SÜTUNSAY(aralık)", syntax_en: "COLUMNS(array)", description_tr: "Aralıktaki sütun sayısını döndürür." },

    // Metin
    FuncMeta { en: "CONCAT", tr: "ARALIKBİRLEŞTİR", category: "Metin", syntax_tr: "ARALIKBİRLEŞTİR(metin1; ...)", syntax_en: "CONCAT(text1, ...)", description_tr: "Birden çok metni ve aralığı birleştirir." },
    FuncMeta { en: "CONCATENATE", tr: "BİRLEŞTİR", category: "Metin", syntax_tr: "BİRLEŞTİR(metin1; metin2; ...)", syntax_en: "CONCATENATE(text1, text2, ...)", description_tr: "Verilen metinleri art arda birleştirir." },
    FuncMeta { en: "TEXTJOIN", tr: "METİNBİRLEŞTİR", category: "Metin", syntax_tr: "METİNBİRLEŞTİR(ayırıcı; boşları_yoksay; metin1; ...)", syntax_en: "TEXTJOIN(delimiter, ignore_empty, text1, ...)", description_tr: "Metinleri belirtilen ayırıcı ile birleştirir." },
    FuncMeta { en: "LEFT", tr: "SOLDAN", category: "Metin", syntax_tr: "SOLDAN(metin; [karakter_sayısı])", syntax_en: "LEFT(text, [num_chars])", description_tr: "Metnin solundan belirtilen sayıda karakter alır." },
    FuncMeta { en: "RIGHT", tr: "SAĞDAN", category: "Metin", syntax_tr: "SAĞDAN(metin; [karakter_sayısı])", syntax_en: "RIGHT(text, [num_chars])", description_tr: "Metnin sağından belirtilen sayıda karakter alır." },
    FuncMeta { en: "MID", tr: "PARÇAAL", category: "Metin", syntax_tr: "PARÇAAL(metin; başlangıç; sayı)", syntax_en: "MID(text, start_num, num_chars)", description_tr: "Metnin içinden belirli konumdan başlayarak parça alır." },
    FuncMeta { en: "LEN", tr: "UZUNLUK", category: "Metin", syntax_tr: "UZUNLUK(metin)", syntax_en: "LEN(text)", description_tr: "Metindeki karakter sayısını döndürür." },
    FuncMeta { en: "TRIM", tr: "KIRP", category: "Metin", syntax_tr: "KIRP(metin)", syntax_en: "TRIM(text)", description_tr: "Baş/son ve fazla boşlukları temizler." },
    FuncMeta { en: "UPPER", tr: "BÜYÜKHARF", category: "Metin", syntax_tr: "BÜYÜKHARF(metin)", syntax_en: "UPPER(text)", description_tr: "Metni büyük harfe çevirir." },
    FuncMeta { en: "LOWER", tr: "KÜÇÜKHARF", category: "Metin", syntax_tr: "KÜÇÜKHARF(metin)", syntax_en: "LOWER(text)", description_tr: "Metni küçük harfe çevirir." },
    FuncMeta { en: "PROPER", tr: "YAZIM.DÜZENİ", category: "Metin", syntax_tr: "YAZIM.DÜZENİ(metin)", syntax_en: "PROPER(text)", description_tr: "Her kelimenin ilk harfini büyük yapar." },
    FuncMeta { en: "SUBSTITUTE", tr: "YERİNEKOY", category: "Metin", syntax_tr: "YERİNEKOY(metin; eski; yeni; [örnek])", syntax_en: "SUBSTITUTE(text, old, new, [instance])", description_tr: "Metin içindeki alt metni yenisiyle değiştirir." },
    FuncMeta { en: "FIND", tr: "BUL", category: "Metin", syntax_tr: "BUL(aranan; metin; [başlangıç])", syntax_en: "FIND(find_text, within_text, [start])", description_tr: "Büyük/küçük harf duyarlı arama yapıp 1-tabanlı konumu döndürür." },
    FuncMeta { en: "SEARCH", tr: "MBUL", category: "Metin", syntax_tr: "MBUL(aranan; metin; [başlangıç])", syntax_en: "SEARCH(find_text, within_text, [start])", description_tr: "Büyük/küçük harf duyarsız arama yapıp 1-tabanlı konumu döndürür." },
    FuncMeta { en: "VALUE", tr: "SAYIYAÇEVİR", category: "Metin", syntax_tr: "SAYIYAÇEVİR(metin)", syntax_en: "VALUE(text)", description_tr: "Metin biçimindeki sayıyı sayısal değere dönüştürür." },
    FuncMeta { en: "REPT", tr: "YİNELE", category: "Metin", syntax_tr: "YİNELE(metin; sayı)", syntax_en: "REPT(text, number_times)", description_tr: "Metni belirtilen kez tekrarlar." },

    // Tarih & Bilgi
    FuncMeta { en: "TODAY", tr: "BUGÜN", category: "Tarih", syntax_tr: "BUGÜN()", syntax_en: "TODAY()", description_tr: "Bugünün tarih seri numarasını döndürür." },
    FuncMeta { en: "NOW", tr: "ŞİMDİ", category: "Tarih", syntax_tr: "ŞİMDİ()", syntax_en: "NOW()", description_tr: "Güncel tarih ve saati döndürür." },
    FuncMeta { en: "DATE", tr: "TARİH", category: "Tarih", syntax_tr: "TARİH(yıl; ay; gün)", syntax_en: "DATE(year, month, day)", description_tr: "Yıl, ay ve günden tarih seri numarası oluşturur." },
    FuncMeta { en: "YEAR", tr: "YIL", category: "Tarih", syntax_tr: "YIL(seri_no)", syntax_en: "YEAR(serial_number)", description_tr: "Tarihten yıl bilgisini çıkarır." },
    FuncMeta { en: "MONTH", tr: "AY", category: "Tarih", syntax_tr: "AY(seri_no)", syntax_en: "MONTH(serial_number)", description_tr: "Tarihten ay bilgisini (1-12) çıkarır." },
    FuncMeta { en: "DAY", tr: "GÜN", category: "Tarih", syntax_tr: "GÜN(seri_no)", syntax_en: "DAY(serial_number)", description_tr: "Tarihten gün bilgisini (1-31) çıkarır." },
    FuncMeta { en: "ISBLANK", tr: "EBOŞSA", category: "Bilgi", syntax_tr: "EBOŞSA(değer)", syntax_en: "ISBLANK(value)", description_tr: "Hücre boşsa DOĞRU döndürür." },
    FuncMeta { en: "ISNUMBER", tr: "ESAYIYSA", category: "Bilgi", syntax_tr: "ESAYIYSA(değer)", syntax_en: "ISNUMBER(value)", description_tr: "Değer sayı ise DOĞRU döndürür." },
    FuncMeta { en: "ISTEXT", tr: "EMETİNSE", category: "Bilgi", syntax_tr: "EMETİNSE(değer)", syntax_en: "ISTEXT(value)", description_tr: "Değer metin ise DOĞRU döndürür." },
    FuncMeta { en: "ISERROR", tr: "EHATALIYSA", category: "Bilgi", syntax_tr: "EHATALIYSA(değer)", syntax_en: "ISERROR(value)", description_tr: "Değer herhangi bir formül hatası ise DOĞRU döndürür." },
    FuncMeta { en: "ISNA", tr: "EYOKSA", category: "Bilgi", syntax_tr: "EYOKSA(değer)", syntax_en: "ISNA(value)", description_tr: "Değer #N/A ise DOĞRU döndürür." },
    FuncMeta { en: "ISLOGICAL", tr: "EMANTIKSALSA", category: "Bilgi", syntax_tr: "EMANTIKSALSA(değer)", syntax_en: "ISLOGICAL(value)", description_tr: "Değer DOĞRU/YANLIŞ mantıksal türü ise DOĞRU döndürür." },
    FuncMeta { en: "ISFORMULA", tr: "EFORMÜLSE", category: "Bilgi", syntax_tr: "EFORMÜLSE(başvuru)", syntax_en: "ISFORMULA(reference)", description_tr: "Hücrede canlı bir formül varsa DOĞRU döndürür." },

    // Finansal (v4.0 & v9.1)
    FuncMeta { en: "PMT", tr: "DEVRESEL_ÖDEME", category: "Finansal", syntax_tr: "DEVRESEL_ÖDEME(oran; dönem_sayısı; bd; [gd]; [tür])", syntax_en: "PMT(rate, nper, pv, [fv], [type])", description_tr: "Sabit faiz ve ödemeli kredi taksit tutarını hesaplar." },
    FuncMeta { en: "RATE", tr: "FAİZ_ORANI", category: "Finansal", syntax_tr: "FAİZ_ORANI(dönem_sayısı; devresel_ödeme; bd; [gd]; [tür]; [tahmin])", syntax_en: "RATE(nper, pmt, pv, [fv], [type], [guess])", description_tr: "Bir yatırım veya kredinin dönem başına faiz oranını hesaplar." },
    FuncMeta { en: "IPMT", tr: "FAİZTUTARI", category: "Finansal", syntax_tr: "FAİZTUTARI(oran; dönem; dönem_sayısı; bd; [gd]; [tür])", syntax_en: "IPMT(rate, per, nper, pv, [fv], [type])", description_tr: "Belirli bir dönemdeki faiz ödemesi tutarını hesaplar." },
    FuncMeta { en: "PPMT", tr: "ANA_PARA_ÖDEMESİ", category: "Finansal", syntax_tr: "ANA_PARA_ÖDEMESİ(oran; dönem; dönem_sayısı; bd; [gd]; [tür])", syntax_en: "PPMT(rate, per, nper, pv, [fv], [type])", description_tr: "Belirli bir dönemdeki anapara ödemesi tutarını hesaplar." },
    FuncMeta { en: "SLN", tr: "DA", category: "Finansal", syntax_tr: "DA(maliyet; hurda; ömür)", syntax_en: "SLN(cost, salvage, life)", description_tr: "Bir varlığın tek dönemlik doğrusal (eşit paylı) amortismanını hesaplar." },
    FuncMeta { en: "DB", tr: "AZALANBAKİYE", category: "Finansal", syntax_tr: "AZALANBAKİYE(maliyet; hurda; ömür; dönem; [ay])", syntax_en: "DB(cost, salvage, life, period, [month])", description_tr: "Sabit azalan bakiye yöntemiyle belirli dönem amortismanını hesaplar." },
    FuncMeta { en: "DDB", tr: "ÇİFTAZALANBAKİYE", category: "Finansal", syntax_tr: "ÇİFTAZALANBAKİYE(maliyet; hurda; ömür; dönem; [çarpan])", syntax_en: "DDB(cost, salvage, life, period, [factor])", description_tr: "Çift azalan bakiye yöntemiyle hızlandırılmış amortisman hesaplar." },
    FuncMeta { en: "FV", tr: "GD", category: "Finansal", syntax_tr: "GD(oran; dönem_sayısı; devresel_ödeme; [bd]; [tür])", syntax_en: "FV(rate, nper, pmt, [pv], [type])", description_tr: "Bir yatırımın gelecekteki değerini hesaplar." },
    FuncMeta { en: "PV", tr: "BD", category: "Finansal", syntax_tr: "BD(oran; dönem_sayısı; devresel_ödeme; [gd]; [tür])", syntax_en: "PV(rate, nper, pmt, [fv], [type])", description_tr: "Bir yatırımın bugünkü değerini hesaplar." },
    FuncMeta { en: "NPV", tr: "NBD", category: "Finansal", syntax_tr: "NBD(oran; değer1; [değer2]; ...)", syntax_en: "NPV(rate, value1, [value2], ...)", description_tr: "Nakit akışlarının net bugünkü değerini hesaplar." },
    FuncMeta { en: "NPER", tr: "TAKSİT_SAYISI", category: "Finansal", syntax_tr: "TAKSİT_SAYISI(oran; ödeme; bd; [gd]; [tür])", syntax_en: "NPER(rate, pmt, pv, [fv], [type])", description_tr: "Bir yatırım veya kredi için toplam dönem sayısını hesaplar." },

    // İleri Matematik & Trigonometri (v4.0)
    FuncMeta { en: "CEILING", tr: "TAVANAYUVARLA", category: "Matematik", syntax_tr: "TAVANAYUVARLA(sayı; anlamlılık)", syntax_en: "CEILING(number, significance)", description_tr: "Sayıyı belirtilen katına yukarı yuvarlar." },
    FuncMeta { en: "FLOOR", tr: "TABANAYUVARLA", category: "Matematik", syntax_tr: "TABANAYUVARLA(sayı; anlamlılık)", syntax_en: "FLOOR(number, significance)", description_tr: "Sayıyı belirtilen katına aşağı yuvarlar." },
    FuncMeta { en: "SIGN", tr: "İŞARET", category: "Matematik", syntax_tr: "İŞARET(sayı)", syntax_en: "SIGN(number)", description_tr: "Pozitif için 1, sıfır için 0, negatif için -1 döndürür." },
    FuncMeta { en: "PI", tr: "Pİ", category: "Matematik", syntax_tr: "Pİ()", syntax_en: "PI()", description_tr: "Pi sabitini (3.14159265358979) döndürür." },
    FuncMeta { en: "LN", tr: "LN", category: "Matematik", syntax_tr: "LN(sayı)", syntax_en: "LN(number)", description_tr: "Sayının doğal logaritmasını döndürür." },
    FuncMeta { en: "LOG", tr: "LOG", category: "Matematik", syntax_tr: "LOG(sayı; [taban])", syntax_en: "LOG(number, [base])", description_tr: "Sayının belirtilen tabandaki logaritmasını döndürür." },
    FuncMeta { en: "LOG10", tr: "LOG10", category: "Matematik", syntax_tr: "LOG10(sayı)", syntax_en: "LOG10(number)", description_tr: "Sayının 10 tabanında logaritmasını döndürür." },
    FuncMeta { en: "EXP", tr: "ÜS", category: "Matematik", syntax_tr: "ÜS(sayı)", syntax_en: "EXP(number)", description_tr: "e sayısının verilen üssünü döndürür." },
    FuncMeta { en: "SIN", tr: "SİN", category: "Matematik", syntax_tr: "SİN(radyan)", syntax_en: "SIN(number)", description_tr: "Radyan cinsinden açının sinüsünü döndürür." },
    FuncMeta { en: "COS", tr: "COS", category: "Matematik", syntax_tr: "COS(radyan)", syntax_en: "COS(number)", description_tr: "Radyan cinsinden açının kosinüsünü döndürür." },
    FuncMeta { en: "TAN", tr: "TAN", category: "Matematik", syntax_tr: "TAN(radyan)", syntax_en: "TAN(number)", description_tr: "Radyan cinsinden açının tanjantını döndürür." },
    FuncMeta { en: "DEGREES", tr: "DERECE", category: "Matematik", syntax_tr: "DERECE(radyan)", syntax_en: "DEGREES(angle)", description_tr: "Radyanı dereceye çevirir." },
    FuncMeta { en: "RADIANS", tr: "RADYAN", category: "Matematik", syntax_tr: "RADYAN(derece)", syntax_en: "RADIANS(angle)", description_tr: "Dereceyi radyana çevirir." },
    FuncMeta { en: "FACT", tr: "ÇARPINIM", category: "Matematik", syntax_tr: "ÇARPINIM(sayı)", syntax_en: "FACT(number)", description_tr: "Sayının faktöriyelini (n!) hesaplar." },
    FuncMeta { en: "RAND", tr: "S_SAYI_ÜRET", category: "Matematik", syntax_tr: "S_SAYI_ÜRET()", syntax_en: "RAND()", description_tr: "0 ile 1 arasında rastgele ondalık sayı üretir." },
    FuncMeta { en: "RANDBETWEEN", tr: "RASTGELEARADA", category: "Matematik", syntax_tr: "RASTGELEARADA(alt; üst)", syntax_en: "RANDBETWEEN(bottom, top)", description_tr: "İki tamsayı arasında rastgele tamsayı üretir." },

    // İleri İstatistik & Koşullu (v4.0)
    FuncMeta { en: "LARGE", tr: "BÜYÜK", category: "İstatistik", syntax_tr: "BÜYÜK(dizi; k)", syntax_en: "LARGE(array, k)", description_tr: "Aralıktaki k'ıncı en büyük sayıyı döndürür." },
    FuncMeta { en: "SMALL", tr: "KÜÇÜK", category: "İstatistik", syntax_tr: "KÜÇÜK(dizi; k)", syntax_en: "SMALL(array, k)", description_tr: "Aralıktaki k'ıncı en küçük sayıyı döndürür." },
    FuncMeta { en: "RANK", tr: "RANK", category: "İstatistik", syntax_tr: "RANK(sayı; başvuru; [düzen])", syntax_en: "RANK(number, ref, [order])", description_tr: "Sayının liste içindeki sıralamasını döndürür." },
    FuncMeta { en: "STDEV", tr: "STDSAPMA", category: "İstatistik", syntax_tr: "STDSAPMA(sayı1; ...)", syntax_en: "STDEV(number1, ...)", description_tr: "Örneklem standart sapmasını hesaplar." },
    FuncMeta { en: "STDEV.P", tr: "STDSAPMAP", category: "İstatistik", syntax_tr: "STDSAPMAP(sayı1; ...)", syntax_en: "STDEV.P(number1, ...)", description_tr: "Popülasyon standart sapmasını hesaplar." },
    FuncMeta { en: "VAR", tr: "VAR", category: "İstatistik", syntax_tr: "VAR(sayı1; ...)", syntax_en: "VAR(number1, ...)", description_tr: "Örneklem varyansını hesaplar." },
    FuncMeta { en: "PERCENTILE", tr: "YÜZDEBİRLİK", category: "İstatistik", syntax_tr: "YÜZDEBİRLİK(dizi; k)", syntax_en: "PERCENTILE(array, k)", description_tr: "Veri kümesinin k (0..1) yüzdebirlik değerini döndürür." },
    FuncMeta { en: "AVERAGEIFS", tr: "ÇOKORTALAMAEĞER", category: "Koşullu", syntax_tr: "ÇOKORTALAMAEĞER(ort_aralığı; ölçüt_aralığı1; ölçüt1; ...)", syntax_en: "AVERAGEIFS(avg_range, crit_range1, crit1, ...)", description_tr: "Birden fazla koşula uyan satırların ortalamasını hesaplar." },
    FuncMeta { en: "MAXIFS", tr: "ÇOKEĞERMAK", category: "Koşullu", syntax_tr: "ÇOKEĞERMAK(mak_aralığı; ölçüt_aralığı1; ölçüt1; ...)", syntax_en: "MAXIFS(max_range, crit_range1, crit1, ...)", description_tr: "Birden fazla koşula uyan satırlar içindeki en büyük değeri bulur." },
    FuncMeta { en: "MINIFS", tr: "ÇOKEĞERMİN", category: "Koşullu", syntax_tr: "ÇOKEĞERMİN(min_aralığı; ölçüt_aralığı1; ölçüt1; ...)", syntax_en: "MINIFS(min_range, crit_range1, crit1, ...)", description_tr: "Birden fazla koşula uyan satırlar içindeki en küçük değeri bulur." },

    // İleri Tarih, Metin & Arama (v4.0)
    FuncMeta { en: "EOMONTH", tr: "SERİAY", category: "Tarih", syntax_tr: "SERİAY(başlangıç_tarihi; ay)", syntax_en: "EOMONTH(start_date, months)", description_tr: "Belirtilen ay öncesi/sonrasındaki ayın son gününü döndürür." },
    FuncMeta { en: "EDATE", tr: "SERİTARİH", category: "Tarih", syntax_tr: "SERİTARİH(başlangıç_tarihi; ay)", syntax_en: "EDATE(start_date, months)", description_tr: "Başlangıç tarihine belirtilen sayıda ay ekler/çıkarır." },
    FuncMeta { en: "WEEKDAY", tr: "HAFTANINGÜNÜ", category: "Tarih", syntax_tr: "HAFTANINGÜNÜ(seri_no; [dönüş_türü])", syntax_en: "WEEKDAY(serial_number, [return_type])", description_tr: "Tarihin haftanın kaçıncı günü olduğunu döndürür." },
    FuncMeta { en: "NETWORKDAYS", tr: "TAMİŞGÜNÜ", category: "Tarih", syntax_tr: "TAMİŞGÜNÜ(başlangıç; bitiş)", syntax_en: "NETWORKDAYS(start_date, end_date)", description_tr: "İki tarih arasındaki hafta sonu hariç iş günü sayısını döndürür." },
    FuncMeta { en: "TEXT", tr: "METNEÇEVİR", category: "Metin", syntax_tr: "METNEÇEVİR(değer; biçim_metni)", syntax_en: "TEXT(value, format_text)", description_tr: "Sayıyı veya tarihi özel sayı biçiminde metne dönüştürür." },
    FuncMeta { en: "EXACT", tr: "ÖZDEŞ", category: "Metin", syntax_tr: "ÖZDEŞ(metin1; metin2)", syntax_en: "EXACT(text1, text2)", description_tr: "İki metin büyük/küçük harf duyarlı olarak birebir aynıysa DOĞRU döndürür." },
    FuncMeta { en: "CLEAN", tr: "TEMİZ", category: "Metin", syntax_tr: "TEMİZ(metin)", syntax_en: "CLEAN(text)", description_tr: "Metinden yazdırılamayan kontrol karakterlerini kaldırır." },
    FuncMeta { en: "CHOOSE", tr: "ELEMAN", category: "Arama", syntax_tr: "ELEMAN(dizin_sayısı; değer1; [değer2]; ...)", syntax_en: "CHOOSE(index_num, value1, [value2], ...)", description_tr: "Sıra numarasına göre verilen değerlerden ilgili olanı seçer." },
];

/// Türkçe karakter duyarlı büyük harf dönüşümü (`i` -> `İ`, `ı` -> `I`).
pub fn to_upper_tr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            'i' => out.push('İ'),
            'ı' => out.push('I'),
            'ş' => out.push('Ş'),
            'ğ' => out.push('Ğ'),
            'ü' => out.push('Ü'),
            'ö' => out.push('Ö'),
            'ç' => out.push('Ç'),
            other => {
                for up in other.to_uppercase() {
                    out.push(up);
                }
            }
        }
    }
    out
}

/// Türkçe aksan duyarsız arama normalleştiricisi (`ç→c, ğ→g, ı/İ/I→i, ö→o, ş→s, ü→u`).
pub fn normalize_tr_search(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            'ç' | 'Ç' => out.push('c'),
            'ğ' | 'Ğ' => out.push('g'),
            'ı' | 'I' | 'İ' | 'i' => out.push('i'),
            'ö' | 'Ö' => out.push('o'),
            'ş' | 'Ş' => out.push('s'),
            'ü' | 'Ü' => out.push('u'),
            other => {
                for lc in other.to_lowercase() {
                    out.push(lc);
                }
            }
        }
    }
    out
}

/// Excel uyumluluk öneklerini (`_xlfn.`, `_xlws.`, ör. `_xlfn._xlws.FILTER`)
/// büyük/küçük harf duyarsız ve yinelemeli olarak soyar.
pub fn strip_xl_func_prefixes(mut name: &str) -> &str {
    loop {
        let b = name.as_bytes();
        if b.len() >= 6
            && (b[..6].eq_ignore_ascii_case(b"_xlfn.")
                || b[..6].eq_ignore_ascii_case(b"_xlws."))
        {
            name = &name[6..];
        } else {
            break;
        }
    }
    name
}

/// Türkçe veya İngilizce fonksiyon adını kanonik İngilizce adına çevirir.
pub fn resolve_canonical_func_name(name: &str) -> String {
    let name = strip_xl_func_prefixes(name);
    let up_en = name.to_ascii_uppercase();
    let up_tr = to_upper_tr(name);

    // Ek Türkçe kısaltma takma adları
    match up_tr.as_str() {
        "BOŞSA" | "BOSSA" => return "ISBLANK".to_string(),
        "SAYIYSA" => return "ISNUMBER".to_string(),
        "METİNSE" | "METINSE" => return "ISTEXT".to_string(),
        "HATALIYSA" => return "ISERROR".to_string(),
        "DÜŞEYARA" | "DUSEYARA" => return "VLOOKUP".to_string(),
        "ÇAPRAZARA" | "CAPRAZARA" => return "XLOOKUP".to_string(),
        "EĞER" | "EGER" => return "IF".to_string(),
        "ÇOKEĞER" | "COKEGER" => return "IFS".to_string(),
        "EĞERSAY" | "EGERSAY" => return "COUNTIF".to_string(),
        "ÇOKEĞERSAY" | "COKEGERSAY" => return "COUNTIFS".to_string(),
        "ÇOKETOPLA" | "COKETOPLA" => return "SUMIFS".to_string(),
        "EĞERHATA" | "EGERHATA" => return "IFERROR".to_string(),
        "İNDİS" | "INDIS" => return "INDEX".to_string(),
        "KAÇINCI" | "KACINCI" => return "MATCH".to_string(),
        "BİRLEŞTİR" | "BIRLESTIR" => return "CONCATENATE".to_string(),
        "MİN" | "MIN" => return "MIN".to_string(),
        "MAKS" | "MAK" => return "MAX".to_string(),
        "BAĞ_DEĞ_SAY" | "BAG_DEG_SAY" => return "COUNT".to_string(),
        "BAĞ_DEĞ_DOLU_SAY" | "BAG_DEG_DOLU_SAY" => return "COUNTA".to_string(),
        "ÇARPIM" | "CARPIM" => return "PRODUCT".to_string(),
        "FİLTRE" | "FILTRE" => return "FILTER".to_string(),
        "BENZERSİZ" | "BENZERSIZ" => return "UNIQUE".to_string(),
        "SIRALA" => return "SORT".to_string(),
        "SIRALI" => return "SEQUENCE".to_string(),
        "FAİZ_ORANI" | "FAIZ_ORANI" => return "RATE".to_string(),
        "FAİZTUTARI" | "FAIZTUTARI" => return "IPMT".to_string(),
        "ANA_PARA_ÖDEMESİ" | "ANA_PARA_ODEMESI" | "ANAPARA_ÖDEMESİ" | "ANAPARA_ODEMESI" => {
            return "PPMT".to_string();
        }
        "DA" => return "SLN".to_string(),
        "AZALANBAKİYE" | "AZALANBAKIYE" => return "DB".to_string(),
        "ÇİFTAZALANBAKİYE" | "CIFTAZALANBAKIYE" => return "DDB".to_string(),
        "DOLAYLI" => return "INDIRECT".to_string(),
        "KAYDIR" => return "OFFSET".to_string(),
        "TOPKARE" => return "SUMSQ".to_string(),
        _ => {}
    }

    for meta in FUNCTION_CATALOG {
        if meta.en == up_en || meta.tr == up_tr {
            return meta.en.to_string();
        }
    }
    up_en
}

/// Kanonik İngilizce fonksiyon adını Türkçe veya İngilizce gösterim adına çevirir.
pub fn display_func_name(canonical_en: &str, turkish: bool) -> &str {
    let clean = strip_xl_func_prefixes(canonical_en);
    if !turkish {
        return clean;
    }
    for meta in FUNCTION_CATALOG {
        if meta.en.eq_ignore_ascii_case(clean) {
            return meta.tr;
        }
    }
    clean
}

/// Kullanıcı girişini (Türkçe veya İngilizce) kanonik İngilizce Excel formülüne dönüştürür.
/// Örnek: `=EĞER(A1>10; TOPLA(B1:B5); 0)` -> `=IF(A1>10, SUM(B1:B5), 0)`
pub fn normalize_to_canonical_en(input: &str) -> String {
    let trimmed = input.trim();
    if !trimmed.starts_with('=') {
        return trimmed.to_string();
    }

    let chars: Vec<char> = trimmed.chars().collect();
    // Dize (`"..."`) ve sayfa adı (`'...'`) dışındaki gerçek ';' argüman ayırıcılarını tara!
    let has_semicolon = {
        let mut s = false;
        let mut q = false;
        let mut found = false;
        let mut k = 0;
        while k < chars.len() {
            let c = chars[k];
            if s {
                if c == '"' {
                    if k + 1 < chars.len() && chars[k + 1] == '"' {
                        k += 1;
                    } else {
                        s = false;
                    }
                }
            } else if q {
                if c == '\'' {
                    if k + 1 < chars.len() && chars[k + 1] == '\'' {
                        k += 1;
                    } else {
                        q = false;
                    }
                }
            } else if c == '"' {
                s = true;
            } else if c == '\'' {
                q = true;
            } else if c == ';' {
                found = true;
                break;
            }
            k += 1;
        }
        found
    };
    let mut out = String::with_capacity(trimmed.len() + 8);
    let mut i = 0;
    let mut in_string = false;
    let mut in_quoted_sheet = false;
    let mut paren_depth = 0usize;

    while i < chars.len() {
        let ch = chars[i];
        if in_string {
            out.push(ch);
            if ch == '"' {
                if i + 1 < chars.len() && chars[i + 1] == '"' {
                    out.push('"');
                    i += 1;
                } else {
                    in_string = false;
                }
            }
            i += 1;
            continue;
        }
        if in_quoted_sheet {
            out.push(ch);
            if ch == '\'' {
                if i + 1 < chars.len() && chars[i + 1] == '\'' {
                    out.push('\'');
                    i += 1;
                } else {
                    in_quoted_sheet = false;
                }
            }
            i += 1;
            continue;
        }

        if ch == '"' {
            in_string = true;
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == '\'' {
            in_quoted_sheet = true;
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == '(' {
            paren_depth += 1;
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == ')' {
            paren_depth = paren_depth.saturating_sub(1);
            out.push(ch);
            i += 1;
            continue;
        }
        // ';' varsa her `rakam,rakam` ondalıktır; parantez dışındaki `=A1*1,18` de kesinlikle Türkçe ondalıktır!
        if ch == ','
            && (has_semicolon || paren_depth == 0)
            && i > 0
            && i + 1 < chars.len()
            && chars[i - 1].is_ascii_digit()
            && chars[i + 1].is_ascii_digit()
        {
            out.push('.');
            i += 1;
            continue;
        }
        if ch == ';' {
            out.push(',');
            i += 1;
            continue;
        }

        // Fonksiyon adı adayı: harfle başlayıp '(' ile biten tanımlayıcılar
        if ch.is_alphabetic() || ch == '_' {
            let start = i;
            while i < chars.len()
                && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '.')
            {
                i += 1;
            }
            let ident: String = chars[start..i].iter().collect();
            let mut j = i;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && chars[j] == '(' {
                out.push_str(&resolve_canonical_func_name(&ident));
            } else {
                // DOĞRU / YANLIŞ sabitleri
                let up_tr = to_upper_tr(&ident);
                if up_tr == "DOĞRU" {
                    out.push_str("TRUE");
                } else if up_tr == "YANLIŞ" {
                    out.push_str("FALSE");
                } else {
                    out.push_str(&ident);
                }
            }
            continue;
        }

        out.push(ch);
        i += 1;
    }

    out
}

/// Kanonik İngilizce formülü kullanıcının seçtiği dile (Türkçe veya İngilizce) biçimlendirir.
/// Örnek (`turkish = true`): `=IF(A1>10, SUM(B1:B5), 0)` -> `=EĞER(A1>10; TOPLA(B1:B5); 0)`
pub fn format_formula_for_display(canonical_en: &str, turkish: bool) -> String {
    if !turkish || !canonical_en.starts_with('=') {
        return canonical_en.to_string();
    }

    let chars: Vec<char> = canonical_en.chars().collect();
    let mut out = String::with_capacity(canonical_en.len() + 8);
    let mut i = 0;
    let mut in_string = false;
    let mut in_quoted_sheet = false;

    while i < chars.len() {
        let ch = chars[i];
        if in_string {
            out.push(ch);
            if ch == '"' {
                if i + 1 < chars.len() && chars[i + 1] == '"' {
                    out.push('"');
                    i += 1;
                } else {
                    in_string = false;
                }
            }
            i += 1;
            continue;
        }
        if in_quoted_sheet {
            out.push(ch);
            if ch == '\'' {
                if i + 1 < chars.len() && chars[i + 1] == '\'' {
                    out.push('\'');
                    i += 1;
                } else {
                    in_quoted_sheet = false;
                }
            }
            i += 1;
            continue;
        }

        if ch == '"' {
            in_string = true;
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == '\'' {
            in_quoted_sheet = true;
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == ',' {
            out.push(';');
            i += 1;
            continue;
        }

        if ch.is_alphabetic() || ch == '_' {
            let start = i;
            while i < chars.len()
                && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '.')
            {
                i += 1;
            }
            let ident: String = chars[start..i].iter().collect();
            let mut j = i;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && chars[j] == '(' {
                out.push_str(display_func_name(&ident, true));
            } else if ident.eq_ignore_ascii_case("TRUE") {
                out.push_str("DOĞRU");
            } else if ident.eq_ignore_ascii_case("FALSE") {
                out.push_str("YANLIŞ");
            } else {
                out.push_str(&ident);
            }
            continue;
        }

        out.push(ch);
        i += 1;
    }

    out
}

/// Otomatik tamamlama için ön ekle eşleşen fonksiyonları döndürür (Türkçe aksan duyarsız).
pub fn autocomplete_functions(prefix: &str, turkish: bool, limit: usize) -> Vec<&'static FuncMeta> {
    if prefix.is_empty() {
        return Vec::new();
    }
    let p_norm = normalize_tr_search(prefix);
    let mut matches: Vec<&'static FuncMeta> = FUNCTION_CATALOG
        .iter()
        .filter(|m| {
            normalize_tr_search(m.tr).starts_with(&p_norm)
                || normalize_tr_search(m.en).starts_with(&p_norm)
        })
        .collect();
    matches.sort_by_key(|m| if turkish { m.tr } else { m.en });
    matches.truncate(limit);
    matches
}
