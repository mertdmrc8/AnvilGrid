//! Kapsamlı OOXML gömülü görsel (tüm formatlar, oneCellAnchor/absoluteAnchor,
//! AlternateContent tekilleştirme, Excel 365 richData Place-in-Cell, HTML base64 export)
//! ve tam Excel dosya biçimi uyumluluğu (`.xltx`/`.xltm`, ZIP/HTML/MHTML/XML/TSV kılıklı `.xls`)
//! entegrasyon testleri.

use std::io::{Read, Write};

use base64::Engine as _;
use encoding_rs::WINDOWS_1254;
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

use anvilgrid_core::{CellValue, EmbeddedImage, NumberFormat, Sheet, Workbook};
use anvilgrid_io::{export_html_report, open_workbook, save_workbook};

const MIN_PNG: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D',
    b'R', 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
    0x77, 0x53, 0xDE,
];
const MIN_JPG: &[u8] = &[
    0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0x01, 0x00, 0x00,
    0x01, 0x00, 0x01, 0x00, 0x00, 0xFF, 0xD9,
];
const MIN_WEBP: &[u8] = &[
    b'R', b'I', b'F', b'F', 0x14, 0x00, 0x00, 0x00, b'W', b'E', b'B', b'P', b'V', b'P', b'8',
    b' ', 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];
const MIN_BMP: &[u8] = &[
    b'B', b'M', 0x3A, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x36, 0x00, 0x00, 0x00,
];
const MIN_GIF: &[u8] = b"GIF89a\x01\x00\x01\x00\x00\x00\x00;";
const MIN_ICO: &[u8] = &[0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x10, 0x10];
const MIN_TIFF: &[u8] = &[0x49, 0x49, 0x2A, 0x00, 0x08, 0x00, 0x00, 0x00];

fn write_zip_entries(path: &std::path::Path, entries: &[(&str, &[u8])]) {
    let f = std::fs::File::create(path).unwrap();
    let mut zip = ZipWriter::new(f);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for &(name, data) in entries {
        zip.start_file(name, opts).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn test_xlsx_multi_format_images_roundtrip_content_types_and_html_export() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Medya");
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Görsel Testi".into()), &mut wb.string_pool);

    let fixtures: &[(&str, &str, &[u8], usize, usize)] = &[
        ("foto1.jpg", "jpg", MIN_JPG, 1, 0),
        ("foto2.jpeg", "jpeg", MIN_JPG, 2, 1),
        ("foto3.jfif", "jfif", MIN_JPG, 3, 2),
        ("grafik.webp", "webp", MIN_WEBP, 4, 3),
        ("bitmap.bmp", "bmp", MIN_BMP, 5, 4),
        ("anim.gif", "gif", MIN_GIF, 6, 5),
        ("ikon.ico", "ico", MIN_ICO, 7, 6),
        ("taranmis.tiff", "tiff", MIN_TIFF, 8, 7),
        ("logo.png", "png", MIN_PNG, 9, 8),
        // Aynı uzantıdan 2. örnek -> [Content_Types].xml içinde yinelenen <Default> olmamalı!
        ("foto_ek.jpg", "jpg", MIN_JPG, 10, 0),
    ];

    for &(name, ext, bytes, r, c) in fixtures {
        wb.sheets[0].images.push(EmbeddedImage {
            name: name.to_string(),
            ext: ext.to_string(),
            anchor_row: r,
            anchor_col: c,
            width_px: 200,
            height_px: 120,
            bytes: bytes.to_vec(),
        });
    }
    wb.sheets[0].finalize_dimensions();

    let dir = tempfile::tempdir().unwrap();
    let xlsx_path = dir.path().join("all_images.xlsx");
    save_workbook(&wb, &xlsx_path).unwrap();

    // 1. [Content_Types].xml kontrolü: her uzantı doğru MIME ile ve tam olarak 1 kez yazılmalı
    let mut ct_xml = String::new();
    {
        let f = std::fs::File::open(&xlsx_path).unwrap();
        let mut arc = ZipArchive::new(f).unwrap();
        arc.by_name("[Content_Types].xml")
            .unwrap()
            .read_to_string(&mut ct_xml)
            .unwrap();
    }
    for (ext, mime) in [
        ("png", "image/png"),
        ("jpg", "image/jpeg"),
        ("jpeg", "image/jpeg"),
        ("jfif", "image/jpeg"),
        ("webp", "image/webp"),
        ("bmp", "image/bmp"),
        ("gif", "image/gif"),
        ("ico", "image/x-icon"),
        ("tiff", "image/tiff"),
    ] {
        let needle = format!(r#"<Default Extension="{ext}" ContentType="{mime}"/>"#);
        assert_eq!(
            ct_xml.matches(&needle).count(),
            1,
            "[Content_Types].xml içinde {needle} tam 1 kez bulunmalı!\n{ct_xml}"
        );
    }

    // 2. Kayıpsız round-trip doğrulaması
    let loaded = open_workbook(&xlsx_path).unwrap();
    assert_eq!(loaded.sheets[0].images.len(), fixtures.len());
    for (idx, &(_, ext, bytes, r, c)) in fixtures.iter().enumerate() {
        let img = &loaded.sheets[0].images[idx];
        assert_eq!(img.ext, ext, "Uzantı korunmadı (index {idx})");
        assert_eq!(img.bytes.as_slice(), bytes, "Baytlar kayıpsız korunmadı (index {idx})");
        assert_eq!((img.anchor_row, img.anchor_col), (r, c));
    }

    // 3. HTML dışa aktarımında base64 data URI doğrulaması (+ geçersiz baytların güvenle atlanması)
    let mut wb_html = loaded;
    wb_html.sheets[0].images.push(EmbeddedImage {
        name: "bozuk.png".into(),
        ext: "png".into(),
        anchor_row: 11,
        anchor_col: 0,
        width_px: 100,
        height_px: 100,
        bytes: b"not-a-valid-image-payload".to_vec(),
    });
    let html_path = dir.path().join("all_images.html");
    export_html_report(&wb_html, 0, &html_path, false).unwrap();
    let html = std::fs::read_to_string(&html_path).unwrap();
    let b64_jpg = base64::engine::general_purpose::STANDARD.encode(MIN_JPG);
    let b64_webp = base64::engine::general_purpose::STANDARD.encode(MIN_WEBP);
    let b64_bmp = base64::engine::general_purpose::STANDARD.encode(MIN_BMP);
    let b64_gif = base64::engine::general_purpose::STANDARD.encode(MIN_GIF);
    let b64_ico = base64::engine::general_purpose::STANDARD.encode(MIN_ICO);
    let b64_png = base64::engine::general_purpose::STANDARD.encode(MIN_PNG);

    assert!(html.contains(&format!("src=\"data:image/jpeg;base64,{b64_jpg}\"")));
    assert!(html.contains(&format!("src=\"data:image/webp;base64,{b64_webp}\"")));
    assert!(html.contains(&format!("src=\"data:image/bmp;base64,{b64_bmp}\"")));
    assert!(html.contains(&format!("src=\"data:image/gif;base64,{b64_gif}\"")));
    assert!(html.contains(&format!("src=\"data:image/x-icon;base64,{b64_ico}\"")));
    assert!(html.contains(&format!("src=\"data:image/png;base64,{b64_png}\"")));
    assert!(!html.contains("data:image/tiff"), "Tarayıcı desteklemeyen TIFF HTML'e gömülmemeli");
    assert!(!html.contains("bozuk.png"), "Geçersiz görsel baytları HTML çıktısından atlanmalı");
}

#[test]
fn test_xlsx_magic_byte_image_fallback_for_extensionless_media() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("magic_media.xlsx");

    let wb_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="Sihirli" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#;
    let wb_rels = br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#;
    let sheet_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData>
  <drawing r:id="rIdD1"/>
</worksheet>"#;
    let sheet_rels = br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rIdD1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/>
</Relationships>"#;
    let draw_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"
          xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"
          xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <xdr:oneCellAnchor>
    <xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>
    <xdr:ext cx="1905000" cy="952500"/>
    <xdr:pic><xdr:blipFill><a:blip r:embed="rId1"/></xdr:blipFill></xdr:pic>
  </xdr:oneCellAnchor>
  <xdr:oneCellAnchor>
    <xdr:from><xdr:col>3</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>2</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>
    <xdr:ext cx="1428750" cy="952500"/>
    <xdr:pic><xdr:blipFill><a:blip r:embed="rId2"/></xdr:blipFill></xdr:pic>
  </xdr:oneCellAnchor>
</xdr:wsDr>"#;
    let draw_rels = br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/photo_no_ext"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/banner.dat"/>
  <Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/garbage.bin"/>
</Relationships>"#;

    write_zip_entries(
        &path,
        &[
            ("xl/workbook.xml", wb_xml),
            ("xl/_rels/workbook.xml.rels", wb_rels),
            ("xl/worksheets/sheet1.xml", sheet_xml),
            ("xl/worksheets/_rels/sheet1.xml.rels", sheet_rels),
            ("xl/drawings/drawing1.xml", draw_xml),
            ("xl/drawings/_rels/drawing1.xml.rels", draw_rels),
            ("xl/media/photo_no_ext", MIN_JPG),
            ("xl/media/banner.dat", MIN_WEBP),
            ("xl/media/garbage.bin", b"not an image at all"),
        ],
    );

    let wb = open_workbook(&path).unwrap();
    let imgs = &wb.sheets[0].images;
    assert_eq!(imgs.len(), 2, "Sadece sihirli baytı eşleşen 2 görsel yüklenmeli");
    assert_eq!(imgs[0].ext, "jpg");
    assert_eq!(imgs[0].bytes, MIN_JPG);
    assert_eq!((imgs[0].width_px, imgs[0].height_px), (200, 100));
    assert_eq!(imgs[1].ext, "webp");
    assert_eq!(imgs[1].bytes, MIN_WEBP);
    assert_eq!((imgs[1].width_px, imgs[1].height_px), (150, 100));
}

#[test]
fn test_xlsx_drawing_one_cell_absolute_and_alternate_content_dedup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("anchors_and_alt.xlsx");

    let wb_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="Anchors" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#;
    let wb_rels = br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#;
    let sheet_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData>
  <drawing r:id="rIdD1"/>
</worksheet>"#;
    let sheet_rels = br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rIdD1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/>
</Relationships>"#;

    // 1. oneCellAnchor: (row=4, col=2), ext = 300x150 px (2857500 x 1428750 EMU), spPr/a:ext=0
    // 2. absoluteAnchor: pos = (160px, 66px) -> (col=2, row=3), ext = 400x200 px (3810000 x 1905000 EMU)
    // 3. mc:AlternateContent with Choice (rId3 -> png) + Fallback (rId4 -> jpg): only Choice loaded!
    // 4. mc:AlternateContent where Choice has NO blip -> Fallback (rId5 -> bmp) IS loaded!
    let draw_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"
          xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"
          xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"
          xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006">
  <xdr:oneCellAnchor>
    <xdr:from><xdr:col>2</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>4</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>
    <xdr:ext cx="2857500" cy="1428750"/>
    <xdr:pic>
      <xdr:blipFill><a:blip r:embed="rId1"/></xdr:blipFill>
      <xdr:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></a:xfrm></xdr:spPr>
    </xdr:pic>
  </xdr:oneCellAnchor>
  <xdr:absoluteAnchor>
    <xdr:pos x="1524000" y="628650"/>
    <xdr:ext cx="3810000" cy="1905000"/>
    <xdr:pic>
      <xdr:blipFill><a:blip r:embed="rId2"/></xdr:blipFill>
    </xdr:pic>
  </xdr:absoluteAnchor>
  <mc:AlternateContent>
    <mc:Choice Requires="a14">
      <xdr:oneCellAnchor>
        <xdr:from><xdr:col>5</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>6</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>
        <xdr:ext cx="952500" cy="952500"/>
        <xdr:pic><xdr:blipFill><a:blip r:embed="rId3"/></xdr:blipFill></xdr:pic>
      </xdr:oneCellAnchor>
    </mc:Choice>
    <mc:Fallback>
      <xdr:oneCellAnchor>
        <xdr:from><xdr:col>5</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>6</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>
        <xdr:ext cx="952500" cy="952500"/>
        <xdr:pic><xdr:blipFill><a:blip r:embed="rId4"/></xdr:blipFill></xdr:pic>
      </xdr:oneCellAnchor>
    </mc:Fallback>
  </mc:AlternateContent>
  <xdr:oneCellAnchor>
    <xdr:from><xdr:col>7</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>8</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>
    <xdr:ext cx="1143000" cy="762000"/>
    <mc:AlternateContent>
      <mc:Choice Requires="am3d"><xdr:sp/></mc:Choice>
      <mc:Fallback>
        <xdr:pic><xdr:blipFill><a:blip r:embed="rId5"/></xdr:blipFill></xdr:pic>
      </mc:Fallback>
    </mc:AlternateContent>
  </xdr:oneCellAnchor>
</xdr:wsDr>"#;
    let draw_rels = br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/one_cell.jpg"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/abs.webp"/>
  <Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/choice.png"/>
  <Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/fallback_dup.jpg"/>
  <Relationship Id="rId5" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/fallback_only.bmp"/>
</Relationships>"#;

    write_zip_entries(
        &path,
        &[
            ("xl/workbook.xml", wb_xml),
            ("xl/_rels/workbook.xml.rels", wb_rels),
            ("xl/worksheets/sheet1.xml", sheet_xml),
            ("xl/worksheets/_rels/sheet1.xml.rels", sheet_rels),
            ("xl/drawings/drawing1.xml", draw_xml),
            ("xl/drawings/_rels/drawing1.xml.rels", draw_rels),
            ("xl/media/one_cell.jpg", MIN_JPG),
            ("xl/media/abs.webp", MIN_WEBP),
            ("xl/media/choice.png", MIN_PNG),
            ("xl/media/fallback_dup.jpg", MIN_JPG),
            ("xl/media/fallback_only.bmp", MIN_BMP),
        ],
    );

    let wb = open_workbook(&path).unwrap();
    let imgs = &wb.sheets[0].images;
    assert_eq!(imgs.len(), 4, "Fallback kopyası atlanmalı, toplam 4 görsel olmalı");

    let one = imgs.iter().find(|i| i.name == "one_cell.jpg").unwrap();
    assert_eq!((one.anchor_row, one.anchor_col), (4, 2));
    assert_eq!((one.width_px, one.height_px), (300, 150));

    let abs = imgs.iter().find(|i| i.name == "abs.webp").unwrap();
    assert_eq!((abs.anchor_row, abs.anchor_col), (3, 2));
    assert_eq!((abs.width_px, abs.height_px), (400, 200));

    assert!(imgs.iter().any(|i| i.name == "choice.png"));
    assert!(!imgs.iter().any(|i| i.name == "fallback_dup.jpg"));

    let fb_only = imgs.iter().find(|i| i.name == "fallback_only.bmp").unwrap();
    assert_eq!((fb_only.anchor_row, fb_only.anchor_col), (8, 7));
    assert_eq!((fb_only.width_px, fb_only.height_px), (120, 80));
}

#[test]
fn test_xlsx_excel365_richdata_place_in_cell_images() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("excel365_place_in_cell.xlsx");

    let wb_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="Urunler" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#;
    let wb_rels = br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#;
    let sheet_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1"><c r="A1" t="inlineStr"><is><t>Ürün</t></is></c></row>
    <row r="3"><c r="B3" t="e" vm="1"><v>#VALUE!</v></c></row>
    <row r="5"><c r="D5" t="e" vm="2"><v>#VALUE!</v></c></row>
  </sheetData>
</worksheet>"#.as_bytes();
    let metadata_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<metadata xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"
          xmlns:xlrd="http://schemas.microsoft.com/office/spreadsheetml/2017/richdata">
  <metadataTypes count="1">
    <metadataType name="XLRICHVALUE" minSupportedVersion="120000" copy="1" pasteAll="1" pasteValues="1" merge="1" splitFirst="1" rowColShift="1" clearFormats="1" clearComments="1" assign="1" coerce="1"/>
  </metadataTypes>
  <futureMetadata name="XLRICHVALUE" count="2">
    <bk><extLst><ext uri="{3E2802C4-A4D2-4D8B-9148-E3BE6C30E623}"><xlrd:rvb i="0"/></ext></extLst></bk>
    <bk><extLst><ext uri="{3E2802C4-A4D2-4D8B-9148-E3BE6C30E623}"><xlrd:rvb i="1"/></ext></extLst></bk>
  </futureMetadata>
  <valueMetadata count="2">
    <bk><rc t="1" v="0"/></bk>
    <bk><rc t="1" v="1"/></bk>
  </valueMetadata>
</metadata>"#;
    let rv_struct_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<rvStructures xmlns="http://schemas.microsoft.com/office/spreadsheetml/2017/richdata" count="2">
  <s t="_localImage">
    <k n="_rvRel:LocalImageIdentifier" t="i"/>
    <k n="CalcOrigin" t="i"/>
  </s>
  <s t="_localImage">
    <k n="CalcOrigin" t="i"/>
    <k n="_rvRel:LocalImageIdentifier" t="i"/>
  </s>
</rvStructures>"#;
    let rv_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<rvData xmlns="http://schemas.microsoft.com/office/spreadsheetml/2017/richdata" count="2">
  <rv s="0"><v>0</v><v>5</v></rv>
  <rv s="1"><v>5</v><v>1</v></rv>
</rvData>"#;
    let rv_rel_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<richValueRels xmlns="http://schemas.microsoft.com/office/spreadsheetml/2017/richdata2"
               xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <rel r:id="rId1"/>
  <rel r:id="rId2"/>
</richValueRels>"#;
    let rv_rel_rels = br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/cell_img1.jpg"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/cell_img2.png"/>
</Relationships>"#;

    write_zip_entries(
        &path,
        &[
            ("xl/workbook.xml", wb_xml),
            ("xl/_rels/workbook.xml.rels", wb_rels),
            ("xl/worksheets/sheet1.xml", sheet_xml),
            ("xl/metadata.xml", metadata_xml),
            ("xl/richData/rdrichvaluestructure.xml", rv_struct_xml),
            ("xl/richData/rdrichvalue.xml", rv_xml),
            ("xl/richData/richValueRel.xml", rv_rel_xml),
            ("xl/richData/_rels/richValueRel.xml.rels", rv_rel_rels),
            ("xl/media/cell_img1.jpg", MIN_JPG),
            ("xl/media/cell_img2.png", MIN_PNG),
        ],
    );

    let wb = open_workbook(&path).unwrap();
    let imgs = &wb.sheets[0].images;
    assert_eq!(imgs.len(), 2, "2 adet Excel 365 Place-in-Cell görseli yüklenmeli");

    assert_eq!((imgs[0].anchor_row, imgs[0].anchor_col), (2, 1)); // B3
    assert_eq!(imgs[0].ext, "jpg");
    assert_eq!(imgs[0].bytes, MIN_JPG);

    assert_eq!((imgs[1].anchor_row, imgs[1].anchor_col), (4, 3)); // D5
    assert_eq!(imgs[1].ext, "png");
    assert_eq!(imgs[1].bytes, MIN_PNG);
}

#[test]
fn test_open_xltx_xltm_and_zip_disguised_xls() {
    let mut wb = Workbook::new_empty();
    wb.sheets[0] = Sheet::new("Şablon");
    wb.sheets[0].set_cell_raw(0, 0, CellValue::Text("Müşteri Adı".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 0, CellValue::Text("Çağrı Çelik".into()), &mut wb.string_pool);
    wb.sheets[0].set_cell_raw(1, 1, CellValue::Float(2450.75), &mut wb.string_pool);
    wb.sheets[0].finalize_dimensions();

    let dir = tempfile::tempdir().unwrap();
    let base_xlsx = dir.path().join("template_src.xlsx");
    save_workbook(&wb, &base_xlsx).unwrap();
    let bytes = std::fs::read(&base_xlsx).unwrap();

    for fname in ["fatura.xltx", "makrolu.xltm", "zip_kilikli.xls", "sablon_zip.xlt"] {
        let p = dir.path().join(fname);
        std::fs::write(&p, &bytes).unwrap();
        let opened = open_workbook(&p).unwrap_or_else(|e| panic!("{fname} açılamadı: {e}"));
        assert_eq!(opened.sheets[0].name, "Şablon");
        assert_eq!(
            opened.sheets[0].get_cell(1, 0, &opened.string_pool),
            CellValue::Text("Çağrı Çelik".into())
        );
        assert_eq!(
            opened.sheets[0].get_cell(1, 1, &opened.string_pool),
            CellValue::Float(2450.75)
        );
    }
}

#[test]
fn test_open_html_disguised_turkish_xls_windows1254_spans_and_entities() {
    let html_unicode = r#"<!DOCTYPE html>
<html>
<head>
<meta http-equiv="Content-Type" content="text/html; charset=windows-1254">
<title>Banka Ekstresi</title>
<style>td { color: red; }</style>
<script>var secret = "LEAK_ME_NOT";</script>
</head>
<body>
<table>
  <tr>
    <th colspan="2">Şirket &amp; Özet</th>
    <th rowspan="2">Tutar (&#8378;)</th>
    <th rowspan="2">Tarih</th>
  </tr>
  <tr>
    <th>Müşteri</th>
    <th>Açıklama</th>
  </tr>
  <tr>
    <td>&Ccedil;a&#287;r&#305; &Ouml;zt&uuml;rk</td>
    <td>&#304;stanbul &#350;ube &ccedil;al&#351;ma&nbsp;&euro;</td>
    <td>12.500,75 TL</td>
    <td>15.03.2026</td>
  </tr>
  <tr>
    <td style='mso-number-format:"\@"'>05321234567</td>
    <td>&Uuml;r&uuml;n &#286;&#350;</td>
    <td>1.234,56</td>
    <td>18%</td>
  </tr>
</table>
</body>
</html>"#;

    // Windows-1254 baytlarına dönüştürerek gerçek Türk bankası / e-Devlet .xls çıktısını taklit et!
    let (win1254_bytes, _, _) = WINDOWS_1254.encode(html_unicode);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("banka_ekstresi.xls");
    std::fs::write(&path, win1254_bytes.as_ref()).unwrap();

    let wb = open_workbook(&path).unwrap();
    let sh = &wb.sheets[0];
    assert_eq!(sh.name, "Banka Ekstresi");

    // Birleştirilmiş hücreler (colspan="2" ve rowspan="2")
    assert!(sh.merged_ranges.contains(&(0, 0, 0, 1)), "A1:B1 colspan eksik");
    assert!(sh.merged_ranges.contains(&(0, 2, 1, 2)), "C1:C2 rowspan eksik");
    assert!(sh.merged_ranges.contains(&(0, 3, 1, 3)), "D1:D2 rowspan eksik");

    // Türkçe Windows-1254 + named & numeric HTML entity çözümlemesi
    assert_eq!(
        sh.get_cell(0, 0, &wb.string_pool),
        CellValue::Text("Şirket & Özet".into())
    );
    assert_eq!(
        sh.get_cell(1, 0, &wb.string_pool),
        CellValue::Text("Müşteri".into())
    );
    assert_eq!(
        sh.get_cell(1, 1, &wb.string_pool),
        CellValue::Text("Açıklama".into())
    );
    assert_eq!(
        sh.get_cell(2, 0, &wb.string_pool),
        CellValue::Text("Çağrı Öztürk".into())
    );
    assert_eq!(
        sh.get_cell(2, 1, &wb.string_pool),
        CellValue::Text("İstanbul Şube çalşma €".into())
    );

    // Türkçe para birimi, ondalık sayı, tarih, yüzde ve başında 0 olan telefon numarası
    assert_eq!(sh.get_cell(2, 2, &wb.string_pool), CellValue::Float(12500.75));
    assert_eq!(
        wb.style_table.get(sh.get_style_id(2, 2)).num_fmt,
        NumberFormat::CurrencyTry
    );
    match sh.get_cell(2, 3, &wb.string_pool) {
        CellValue::Date(serial) => assert!((serial - 46096.0).abs() < 1e-6, "15.03.2026 serisi yanlış: {serial}"),
        other => panic!("Tarih bekleniyordu, gelen: {other:?}"),
    }
    assert_eq!(
        sh.get_cell(3, 0, &wb.string_pool),
        CellValue::Text("05321234567".into())
    );
    assert_eq!(
        sh.get_cell(3, 1, &wb.string_pool),
        CellValue::Text("Ürün ĞŞ".into())
    );
    assert_eq!(sh.get_cell(3, 2, &wb.string_pool), CellValue::Float(1234.56));
    assert_eq!(sh.get_cell(3, 3, &wb.string_pool), CellValue::Float(0.18));
    assert_eq!(
        wb.style_table.get(sh.get_style_id(3, 3)).num_fmt,
        NumberFormat::Percent
    );
}

#[test]
fn test_open_mhtml_mht_and_disguised_xls_quoted_printable_and_base64() {
    let dir = tempfile::tempdir().unwrap();

    // 1. Multipart MHTML (.mht) — quoted-printable + Windows-1254 Türkçe karakterler
    // Windows-1254: Ç=C7, ğ=F0, ı=FD, İ=DD, ö=F6, ş=FE, ü=FC
    let mht_content = concat!(
        "MIME-Version: 1.0\r\n",
        "Content-Type: multipart/related; boundary=\"----=_NextPart_01\"\r\n",
        "\r\n",
        "------=_NextPart_01\r\n",
        "Content-Type: text/html; charset=\"windows-1254\"\r\n",
        "Content-Transfer-Encoding: quoted-printable\r\n",
        "\r\n",
        "<html><head><title>Rapor_QP</title></head><body>\r\n",
        "<table>\r\n",
        "<tr><th>=DDl</th><th>=DCr=FCn</th><th>Tutar</th></tr>\r\n",
        "<tr><td>=C7anakkale</td><td>Ya=F0murluk =FEemsiye =\r\n",
        "f=FDr=E7a</td><td>2.450,50</td></tr>\r\n",
        "</table></body></html>\r\n",
        "------=_NextPart_01--\r\n"
    );
    let mht_path = dir.path().join("erp_rapor.mht");
    std::fs::write(&mht_path, mht_content.as_bytes()).unwrap();
    let wb_mht = open_workbook(&mht_path).unwrap();
    let sh1 = &wb_mht.sheets[0];
    assert_eq!(sh1.name, "Rapor_QP");
    assert_eq!(sh1.get_cell(0, 0, &wb_mht.string_pool), CellValue::Text("İl".into()));
    assert_eq!(sh1.get_cell(0, 1, &wb_mht.string_pool), CellValue::Text("Ürün".into()));
    assert_eq!(sh1.get_cell(1, 0, &wb_mht.string_pool), CellValue::Text("Çanakkale".into()));
    assert_eq!(
        sh1.get_cell(1, 1, &wb_mht.string_pool),
        CellValue::Text("Yağmurluk şemsiye fırça".into())
    );
    assert_eq!(sh1.get_cell(1, 2, &wb_mht.string_pool), CellValue::Float(2450.5));

    // 2. Base64 kodlu MHTML kılıklı `.xls`
    let inner_html = "<html><head><title>GİB Döküm</title></head><body><table><tr><th>Vergi</th><th>Matrah</th></tr><tr><td>KDV</td><td>9.876,54</td></tr></table></body></html>";
    let b64 = base64::engine::general_purpose::STANDARD.encode(inner_html.as_bytes());
    let mhtml_xls = format!(
        "MIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=\"B_END\"\r\n\r\n--B_END\r\nContent-Type: text/html; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{b64}\r\n--B_END--\r\n"
    );
    let mht_xls_path = dir.path().join("gib_dokum.xls");
    std::fs::write(&mht_xls_path, mhtml_xls.as_bytes()).unwrap();
    let wb_b64 = open_workbook(&mht_xls_path).unwrap();
    assert_eq!(wb_b64.sheets[0].name, "GİB Döküm");
    assert_eq!(
        wb_b64.sheets[0].get_cell(1, 0, &wb_b64.string_pool),
        CellValue::Text("KDV".into())
    );
    assert_eq!(
        wb_b64.sheets[0].get_cell(1, 1, &wb_b64.string_pool),
        CellValue::Float(9876.54)
    );
}

#[test]
fn test_open_excel_2003_spreadsheetml_xml_and_disguised_xls() {
    let xml_doc = r#"<?xml version="1.0" encoding="windows-1254"?>
<?mso-application progid="Excel.Sheet"?>
<Workbook xmlns="urn:schemas-microsoft-com:office:spreadsheet"
          xmlns:ss="urn:schemas-microsoft-com:office:spreadsheet">
  <Worksheet ss:Name="Satış Raporu">
    <Table>
      <Row ss:Index="1">
        <Cell ss:MergeAcross="2" ss:MergeDown="1"><Data ss:Type="String">Yıllık Özet</Data></Cell>
        <Cell><Data ss:Type="String">D1 Hücresi</Data></Cell>
      </Row>
      <Row ss:Index="4">
        <Cell ss:Index="2"><Data ss:Type="Number">1250</Data><Comment><ss:Data>Satır notu</ss:Data></Comment></Cell>
        <Cell><Data ss:Type="Number">99.75</Data></Cell>
        <Cell><Data ss:Type="DateTime">2026-03-15T12:00:00.000</Data></Cell>
        <Cell><Data ss:Type="Boolean">1</Data></Cell>
        <Cell><Data ss:Type="Error">#DIV/0!</Data></Cell>
      </Row>
    </Table>
  </Worksheet>
  <Worksheet ss:Name="İkinci Sayfa">
    <Table>
      <Row><Cell><Data ss:Type="String">Çağrı Öğrenci</Data></Cell></Row>
    </Table>
  </Worksheet>
</Workbook>"#;

    let dir = tempfile::tempdir().unwrap();
    let (win1254_bytes, _, _) = WINDOWS_1254.encode(xml_doc);

    // Hem .xml hem XML-kılıklı .xls olarak açılabilmeli!
    for fname in ["excel2003.xml", "xml_kilikli.xls"] {
        let p = dir.path().join(fname);
        std::fs::write(&p, win1254_bytes.as_ref()).unwrap();
        let wb = open_workbook(&p).unwrap_or_else(|e| panic!("{fname} açılamadı: {e}"));
        assert_eq!(wb.sheets.len(), 2);
        let sh = &wb.sheets[0];
        assert_eq!(sh.name, "Satış Raporu");
        assert!(sh.merged_ranges.contains(&(0, 0, 1, 2)), "A1:C2 merge eksik");
        assert_eq!(sh.get_cell(0, 0, &wb.string_pool), CellValue::Text("Yıllık Özet".into()));
        // MergeAcross=2 sonrası sonraki hücre D1 (col=3) olmalı!
        assert_eq!(sh.get_cell(0, 3, &wb.string_pool), CellValue::Text("D1 Hücresi".into()));
        // Row ss:Index=4 -> row=3, Cell ss:Index=2 -> col=1
        assert_eq!(sh.get_cell(3, 1, &wb.string_pool), CellValue::Int(1250));
        assert_eq!(sh.comments.get(&(3, 1)).map(|s| s.as_str()), Some("Satır notu"));
        assert_eq!(sh.get_cell(3, 2, &wb.string_pool), CellValue::Float(99.75));
        match sh.get_cell(3, 3, &wb.string_pool) {
            CellValue::Date(s) => assert!((s - 46096.5).abs() < 1e-6, "ISO DateTime 12:00 serisi yanlış: {s}"),
            other => panic!("Date bekleniyordu, gelen: {other:?}"),
        }
        assert_eq!(sh.get_cell(3, 4, &wb.string_pool), CellValue::Bool(true));
        assert_eq!(sh.get_cell(3, 5, &wb.string_pool), CellValue::Error("#DIV/0!".into()));
        assert_eq!(wb.sheets[1].name, "İkinci Sayfa");
        assert_eq!(
            wb.sheets[1].get_cell(0, 0, &wb.string_pool),
            CellValue::Text("Çağrı Öğrenci".into())
        );
    }
}

#[test]
fn test_open_tsv_disguised_xls_and_prn() {
    let dir = tempfile::tempdir().unwrap();

    // TSV kılıklı `.xls`
    let tsv_xls = dir.path().join("erp_export.xls");
    std::fs::write(&tsv_xls, "Kod\tÜrün\tAdet\tFiyat\n00123\tÇaydanlık\t15\t420,50\n").unwrap();
    let wb = open_workbook(&tsv_xls).unwrap();
    let sh = &wb.sheets[0];
    assert_eq!(sh.get_cell(0, 1, &wb.string_pool), CellValue::Text("Ürün".into()));
    assert_eq!(sh.get_cell(1, 0, &wb.string_pool), CellValue::Text("00123".into()));
    assert_eq!(sh.get_cell(1, 1, &wb.string_pool), CellValue::Text("Çaydanlık".into()));
    assert_eq!(sh.get_cell(1, 2, &wb.string_pool), CellValue::Int(15));
    assert_eq!(sh.get_cell(1, 3, &wb.string_pool), CellValue::Float(420.5));

    // `.prn` metin tablosu
    let prn_path = dir.path().join("liste.prn");
    std::fs::write(&prn_path, "Ad;Puan\nİbrahim;98\n").unwrap();
    let wb_prn = open_workbook(&prn_path).unwrap();
    assert_eq!(
        wb_prn.sheets[0].get_cell(1, 0, &wb_prn.string_pool),
        CellValue::Text("İbrahim".into())
    );
    assert_eq!(
        wb_prn.sheets[0].get_cell(1, 1, &wb_prn.string_pool),
        CellValue::Int(98)
    );
}
