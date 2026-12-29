use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use quick_xml::events::Event;
use quick_xml::Reader;
use zip::ZipArchive;

use anvilgrid_core::{
    parse_a1_ref, AHashSet, BorderLine, CellBorders, CellStyle, CellValue, ChartKind, ChartSpec,
    ColorRgb, ColumnFilterRule, CondFormatKind, CondFormatRule, DataValidation, FilterCondition,
    HAlign, MarginPreset, NumberFormat, PaperSize, ScenarioSpec, Sheet, StyleId, ValidationKind,
    Workbook,
};

use crate::IoError;

/// Tüm çalışma kitabı boyunca toplam açılmış ZIP bayt bütçesi (512 MiB).
pub const MAX_XLSX_TOTAL_DECOMPRESSED_BYTES: u64 = 512 * 1024 * 1024;
/// Tek bir XML girdisi için üst açılmış boyut sınırı (128 MiB).
pub const MAX_XLSX_XML_ENTRY_BYTES: u64 = 128 * 1024 * 1024;
/// Tek bir gömülü görsel (`xl/media/*`) için üst boyut sınırı (16 MiB).
pub const MAX_XLSX_IMAGE_ENTRY_BYTES: u64 = 16 * 1024 * 1024;
/// Çalışma kitabında izin verilen maksimum görsel sayısı.
pub const MAX_XLSX_IMAGES: usize = 256;
/// Çalışma kitabında izin verilen maksimum sayfa sayısı.
pub const MAX_XLSX_SHEETS: usize = 256;
/// `sharedStrings.xml` içinde izin verilen maksimum metin girdisi sayısı.
pub const MAX_XLSX_SST_ENTRIES: usize = 5_000_000;

struct DecompressBudget {
    remaining: u64,
    images_loaded: usize,
}

impl DecompressBudget {
    fn new() -> Self {
        Self {
            remaining: MAX_XLSX_TOTAL_DECOMPRESSED_BYTES,
            images_loaded: 0,
        }
    }
}

struct BudgetedReader<'a, R: Read> {
    inner: std::io::Take<R>,
    entry_limit: u64,
    entry_read: u64,
    budget: &'a mut DecompressBudget,
    entry_name: &'a str,
}

impl<'a, R: Read> BudgetedReader<'a, R> {
    fn new(
        inner: R,
        entry_limit: u64,
        budget: &'a mut DecompressBudget,
        entry_name: &'a str,
    ) -> Self {
        let allowed = entry_limit.min(budget.remaining);
        Self {
            inner: inner.take(allowed.saturating_add(1)),
            entry_limit,
            entry_read: 0,
            budget,
            entry_name,
        }
    }
}

impl<R: Read> Read for BudgetedReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        let n64 = n as u64;
        self.entry_read = self.entry_read.saturating_add(n64);
        if self.entry_read > self.entry_limit {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "Arşiv girdisi ('{}') güvenli boyut sınırını ({} MiB) aşıyor",
                    self.entry_name,
                    self.entry_limit / (1024 * 1024)
                ),
            ));
        }
        if n64 > self.budget.remaining {
            self.budget.remaining = 0;
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "Çalışma kitabı toplam açılmış boyutu güvenli sınırı ({} MiB) aşıyor",
                    MAX_XLSX_TOTAL_DECOMPRESSED_BYTES / (1024 * 1024)
                ),
            ));
        }
        self.budget.remaining -= n64;
        Ok(n)
    }
}

fn map_xml_err(e: quick_xml::Error) -> IoError {
    match e {
        quick_xml::Error::Io(ioe) => {
            IoError::Io(std::io::Error::new(ioe.kind(), ioe.to_string()))
        }
        other => IoError::Xml(other.to_string()),
    }
}

struct ParsedStyles {
    /// Maps Excel `cellXfs` index (`s="..."`) -> our interned `StyleId`.
    xf_to_style: Vec<StyleId>,
    /// True if Excel `cellXfs` index represents a date/time format.
    xf_is_date: Vec<bool>,
    /// Differential formats (`<dxfs>`) for Conditional Formatting `(fill_color, font_color)`.
    dxfs: Vec<(Option<ColorRgb>, Option<ColorRgb>)>,
}

/// Desteklenen gömülü görsel uzantısı olup olmadığını kontrol eder.
pub fn is_supported_image_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "jfif" | "bmp" | "gif" | "webp" | "tif" | "tiff" | "ico"
    )
}

/// Bilinmeyen/uzantısız medya girdileri için sihirli baytlardan görsel uzantısını algılar.
pub fn sniff_image_ext_from_bytes(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 4 && bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return Some("png");
    }
    if bytes.len() >= 3 && bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("jpg");
    }
    if bytes.len() >= 2 && bytes.starts_with(b"BM") {
        return Some("bmp");
    }
    if bytes.len() >= 4 && bytes.starts_with(b"GIF8") {
        return Some("gif");
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("webp");
    }
    if bytes.len() >= 4
        && (bytes.starts_with(&[0x49, 0x49, 0x2A, 0x00])
            || bytes.starts_with(&[0x4D, 0x4D, 0x00, 0x2A]))
    {
        return Some("tiff");
    }
    if bytes.len() >= 4 && bytes.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
        return Some("ico");
    }
    None
}

fn find_archive_entry_name(
    archive: &mut ZipArchive<BufReader<File>>,
    target: &str,
) -> Option<String> {
    if archive.by_name(target).is_ok() {
        return Some(target.to_string());
    }
    let lower = target.to_ascii_lowercase();
    (0..archive.len()).find_map(|i| {
        let n = archive.name_for_index(i)?;
        if n.to_ascii_lowercase() == lower {
            Some(n.to_string())
        } else {
            None
        }
    })
}

/// High-speed streaming `.xlsx` / `.xlsm` / `.xltx` / `.xltm` reader.
/// Avoids building an XML DOM or dense `Vec<Data>` matrix; streams cells directly into columnar buffers.
pub fn read_xlsx(path: &Path) -> Result<Workbook, IoError> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(BufReader::with_capacity(256 * 1024, file))?;

    let mut wb = Workbook::new_empty();
    wb.sheets.clear();
    wb.file_path = Some(path.to_path_buf());
    let mut budget = DecompressBudget::new();

    // 1. Parse sharedStrings.xml directly into wb.string_pool
    let sst_map = if archive.by_name("xl/sharedStrings.xml").is_ok() {
        let entry = archive.by_name("xl/sharedStrings.xml")?;
        let bounded = BudgetedReader::new(
            entry,
            MAX_XLSX_XML_ENTRY_BYTES,
            &mut budget,
            "xl/sharedStrings.xml",
        );
        parse_shared_strings(BufReader::with_capacity(256 * 1024, bounded), &mut wb)?
    } else {
        Vec::new()
    };

    // 2. Parse styles.xml into wb.style_table
    let parsed_styles = if archive.by_name("xl/styles.xml").is_ok() {
        let entry = archive.by_name("xl/styles.xml")?;
        let bounded =
            BudgetedReader::new(entry, MAX_XLSX_XML_ENTRY_BYTES, &mut budget, "xl/styles.xml");
        parse_styles(BufReader::with_capacity(128 * 1024, bounded), &mut wb)?
    } else {
        ParsedStyles {
            xf_to_style: Vec::new(),
            xf_is_date: Vec::new(),
            dxfs: Vec::new(),
        }
    };

    // 3. Parse workbook.xml + workbook.xml.rels to find sheet names & XML paths
    let rels = if archive.by_name("xl/_rels/workbook.xml.rels").is_ok() {
        let entry = archive.by_name("xl/_rels/workbook.xml.rels")?;
        let bounded = BudgetedReader::new(
            entry,
            MAX_XLSX_XML_ENTRY_BYTES,
            &mut budget,
            "xl/_rels/workbook.xml.rels",
        );
        parse_workbook_rels(BufReader::new(bounded))?
    } else {
        Vec::new()
    };

    let wb_meta = if archive.by_name("xl/workbook.xml").is_ok() {
        let entry = archive.by_name("xl/workbook.xml")?;
        let bounded = BudgetedReader::new(
            entry,
            MAX_XLSX_XML_ENTRY_BYTES,
            &mut budget,
            "xl/workbook.xml",
        );
        parse_workbook_sheets(BufReader::new(bounded), &rels, &mut wb)?
    } else {
        WorkbookMeta {
            sheets: vec![("Sayfa1".to_string(), "xl/worksheets/sheet1.xml".to_string(), false)],
            date1904: false,
            print_areas: Vec::new(),
        }
    };

    if wb_meta.sheets.len() > MAX_XLSX_SHEETS {
        return Err(IoError::Xml(format!(
            "Çalışma kitabındaki sayfa sayısı güvenli sınırı ({MAX_XLSX_SHEETS}) aşıyor"
        )));
    }

    // 3b. Varsa Excel 365 Place-in-Cell (`xl/metadata.xml` + `xl/richData/*`) görsel eşlemesini önceden yükle
    let rich_data_vm_map = load_rich_data_image_map(&mut archive, &mut budget)?;

    // 4. Stream each worksheet directly into columnar storage
    let mut seen_sheet_targets: AHashSet<String> = AHashSet::new();
    for (name, xml_path, is_hidden) in wb_meta.sheets {
        let Some(actual_path) = find_archive_entry_name(&mut archive, &xml_path) else {
            continue;
        };
        if !seen_sheet_targets.insert(actual_path.to_lowercase()) {
            continue;
        }
        // Varsa sayfa bazlı _rels dosyasını oku (harici köprüler, yorumlar, tablolar, çizimler için)
        let rels_path = if let Some((dir_part, fname)) = actual_path.rsplit_once('/') {
            format!("{}/_rels/{}.rels", dir_part, fname)
        } else {
            format!("_rels/{}.rels", actual_path)
        };
        let sheet_rels = if let Some(actual_rels) = find_archive_entry_name(&mut archive, &rels_path)
        {
            let re = archive.by_name(&actual_rels)?;
            let bounded =
                BudgetedReader::new(re, MAX_XLSX_XML_ENTRY_BYTES, &mut budget, &actual_rels);
            parse_sheet_rels(BufReader::new(bounded))?
        } else {
            Vec::new()
        };
        let mut vm_cells: Vec<(usize, usize, usize)> = Vec::new();
        let entry = archive.by_name(&actual_path)?;
        let bounded =
            BudgetedReader::new(entry, MAX_XLSX_XML_ENTRY_BYTES, &mut budget, &actual_path);
        let mut sheet = parse_worksheet(
            name,
            BufReader::with_capacity(512 * 1024, bounded),
            &sst_map,
            &parsed_styles,
            &sheet_rels,
            wb_meta.date1904,
            &mut wb,
            &mut vm_cells,
        )?;
        sheet.hidden = is_hidden;
        // Varsa sayfanın gerçek Tablolarını, yorumlarını, grafiklerini ve gömülü görsellerini yükle!
        load_sheet_tables_and_images(&mut archive, &sheet_rels, &mut sheet, &mut budget)?;
        // Varsa Excel 365 Place-in-Cell (`vm="N"`) görsellerini ilgili hücrelere ekle!
        if !vm_cells.is_empty() && !rich_data_vm_map.is_empty() {
            attach_rich_data_cell_images(
                &mut archive,
                &vm_cells,
                &rich_data_vm_map,
                &mut sheet,
                &mut budget,
            )?;
        }
        // G03: Sayfa veya Tablo <autoFilter> kriterlerini uygula; filtre nedeniyle `hidden="1"` olan
        // satırları manuel `hidden_rows` kümesinden çıkar ki "Filtreyi Temizle" tüm satırları geri göstersin!
        if sheet.filter.has_active_rules() {
            sheet.filter.recompute(
                sheet.row_count,
                &sheet.columns,
                &sheet.styles,
                &wb.string_pool,
                &wb.style_table,
            );
            let hdr = sheet.filter.header_row;
            let vis_mask = &sheet.filter.visible_mask;
            sheet
                .hidden_rows
                .retain(|&r| (r as usize) <= hdr || vis_mask.get(r as usize));
        }
        wb.sheets.push(sheet);
    }

    // `_xlnm.Print_Area` tanımlarını ilgili sayfalara uygula
    for (local_sheet_id, raw_val) in wb_meta.print_areas {
        if let Some((target_sheet_name, (r0, c0, r1, c1))) = parse_print_area_formula(&raw_val) {
            let target_idx = local_sheet_id
                .filter(|&idx| idx < wb.sheets.len())
                .or_else(|| {
                    target_sheet_name.as_deref().and_then(|sn| {
                        wb.sheets
                            .iter()
                            .position(|s| s.name.eq_ignore_ascii_case(sn))
                    })
                });
            if let Some(si) = target_idx {
                wb.sheets[si].print_area = Some((r0 as u32, c0 as u32, r1 as u32, c1 as u32));
                wb.sheets[si].page_setup.print_area = Some((r0, c0, r1, c1));
            }
        }
    }

    if wb.sheets.is_empty() {
        let mut s = Sheet::new("Sayfa1");
        s.ensure_dimensions(100, 26);
        wb.sheets.push(s);
    }
    wb.active_sheet = wb.sheets.iter().position(|s| !s.hidden).unwrap_or(0);
    wb.mark_clean();
    Ok(wb)
}

fn parse_shared_strings<R: Read>(
    reader: BufReader<R>,
    wb: &mut Workbook,
) -> Result<Vec<u32>, IoError> {
    let mut xml = Reader::from_reader(reader);
    xml.config_mut().trim_text(false);
    let mut buf = Vec::with_capacity(8192);
    let mut sst_map = Vec::with_capacity(4096);

    let mut in_si = false;
    let mut in_t = false;
    let mut in_rph = false;
    let mut current = String::with_capacity(128);

    loop {
        match xml.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => match e.local_name().as_ref() {
                b"si" => {
                    in_si = true;
                    current.clear();
                }
                b"rPh" => {
                    in_rph = true;
                }
                b"t" if in_si && !in_rph => {
                    in_t = true;
                }
                _ => {}
            },
            Ok(Event::Empty(ref e)) => {
                if e.local_name().as_ref() == b"si" {
                    if sst_map.len() >= MAX_XLSX_SST_ENTRIES {
                        return Err(IoError::Xml(format!(
                            "Paylaşılan metin tablosu (SST) güvenli sınırı ({MAX_XLSX_SST_ENTRIES}) aşıyor"
                        )));
                    }
                    let id = wb.string_pool.intern("");
                    sst_map.push(id);
                }
            }
            Ok(Event::End(ref e)) => match e.local_name().as_ref() {
                b"si" => {
                    in_si = false;
                    if sst_map.len() >= MAX_XLSX_SST_ENTRIES {
                        return Err(IoError::Xml(format!(
                            "Paylaşılan metin tablosu (SST) güvenli sınırı ({MAX_XLSX_SST_ENTRIES}) aşıyor"
                        )));
                    }
                    let id = wb.string_pool.intern(&current);
                    sst_map.push(id);
                }
                b"rPh" => {
                    in_rph = false;
                }
                b"t" => {
                    in_t = false;
                }
                _ => {}
            },
            Ok(Event::Text(ref e)) if in_t => {
                if let Ok(txt) = e.unescape() {
                    current.push_str(&txt);
                }
            }
            Ok(Event::CData(ref e)) if in_t => {
                if let Ok(txt) = std::str::from_utf8(e.as_ref()) {
                    current.push_str(txt);
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(map_xml_err(e)),
            _ => {}
        }
        buf.clear();
    }
    Ok(sst_map)
}

#[derive(Clone, Default)]
struct FontDef {
    name: String,
    bold: bool,
    italic: bool,
    underline: bool,
    strikethrough: bool,
    size: u8,
    color: Option<ColorRgb>,
}

fn parse_styles<R: Read>(reader: BufReader<R>, wb: &mut Workbook) -> Result<ParsedStyles, IoError> {
    let mut xml = Reader::from_reader(reader);
    xml.config_mut().trim_text(true);
    let mut buf = Vec::with_capacity(4096);

    let mut custom_num_fmts: std::collections::HashMap<u32, String> =
        std::collections::HashMap::new();
    let mut fonts: Vec<FontDef> = Vec::new();
    let mut fills: Vec<Option<ColorRgb>> = Vec::new();
    let mut borders: Vec<CellBorders> = Vec::new();
    let mut xf_to_style: Vec<StyleId> = Vec::new();
    let mut xf_is_date: Vec<bool> = Vec::new();
    let mut dxfs: Vec<(Option<ColorRgb>, Option<ColorRgb>)> = Vec::new();
    let mut in_dxfs = false;
    let mut in_dxf = false;
    let mut in_dxf_font = false;
    let mut in_dxf_fill = false;
    let mut cur_dxf_fill: Option<ColorRgb> = None;
    let mut cur_dxf_font: Option<ColorRgb> = None;

    let mut in_fonts = false;
    let mut in_font = false;
    let mut cur_font = FontDef::default();

    let mut in_fills = false;
    let mut in_fill = false;
    let mut cur_fill: Option<ColorRgb> = None;
    let mut cur_pattern_solid = false;

    let mut in_borders = false;
    let mut in_border = false;
    let mut cur_border = CellBorders::default();

    let mut in_cell_xfs = false;
    let mut in_xf = false;
    let mut cur_xf_font: usize = 0;
    let mut cur_xf_fill: usize = 0;
    let mut cur_xf_border: usize = 0;
    let mut cur_xf_numfmt: u32 = 0;
    let mut cur_xf_align = HAlign::General;
    let mut cur_xf_valign = anvilgrid_core::VAlign::Center;
    let mut cur_xf_wrap = false;
    let mut cur_xf_locked = true;
    let mut cur_xf_hidden_formula = false;

    loop {
        match xml.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => match e.local_name().as_ref() {
                b"fonts" => in_fonts = true,
                b"font" if in_fonts => {
                    in_font = true;
                    cur_font = FontDef {
                        size: 11,
                        ..Default::default()
                    };
                }
                b"fills" => in_fills = true,
                b"fill" if in_fills => {
                    in_fill = true;
                    cur_fill = None;
                    cur_pattern_solid = false;
                }
                b"patternFill" if in_fill => {
                    if let Some(pt) = attr_str(e, b"patternType") {
                        cur_pattern_solid = pt == "solid";
                    }
                }
                b"borders" => in_borders = true,
                b"border" if in_borders => {
                    in_border = true;
                    cur_border = CellBorders::default();
                }
                b"left" if in_border => {
                    if let Some(st) = attr_str(e, b"style") {
                        cur_border.left = BorderLine::from_xlsx_style(&st);
                    }
                }
                b"right" if in_border => {
                    if let Some(st) = attr_str(e, b"style") {
                        cur_border.right = BorderLine::from_xlsx_style(&st);
                    }
                }
                b"top" if in_border => {
                    if let Some(st) = attr_str(e, b"style") {
                        cur_border.top = BorderLine::from_xlsx_style(&st);
                    }
                }
                b"bottom" if in_border => {
                    if let Some(st) = attr_str(e, b"style") {
                        cur_border.bottom = BorderLine::from_xlsx_style(&st);
                    }
                }
                b"cellXfs" => in_cell_xfs = true,
                b"dxfs" => in_dxfs = true,
                b"dxf" if in_dxfs => {
                    in_dxf = true;
                    cur_dxf_fill = None;
                    cur_dxf_font = None;
                }
                b"font" if in_dxf => in_dxf_font = true,
                b"fill" if in_dxf => in_dxf_fill = true,
                b"xf" if in_cell_xfs => {
                    in_xf = true;
                    cur_xf_font = attr_usize(e, b"fontId").unwrap_or(0);
                    cur_xf_fill = attr_usize(e, b"fillId").unwrap_or(0);
                    cur_xf_border = attr_usize(e, b"borderId").unwrap_or(0);
                    cur_xf_numfmt = attr_usize(e, b"numFmtId").unwrap_or(0) as u32;
                    cur_xf_align = HAlign::General;
                    cur_xf_valign = anvilgrid_core::VAlign::Center;
                    cur_xf_wrap = false;
                    cur_xf_locked = true;
                    cur_xf_hidden_formula = false;
                }
                _ => {}
            },
            Ok(Event::Empty(ref e)) => match e.local_name().as_ref() {
                b"numFmt" => {
                    if let (Some(id), Some(code)) =
                        (attr_usize(e, b"numFmtId"), attr_str(e, b"formatCode"))
                    {
                        custom_num_fmts.insert(id as u32, code);
                    }
                }
                b"b" if in_font => cur_font.bold = attr_str(e, b"val").as_deref() != Some("0"),
                b"i" if in_font => cur_font.italic = attr_str(e, b"val").as_deref() != Some("0"),
                b"u" if in_font => cur_font.underline = attr_str(e, b"val").as_deref() != Some("none"),
                b"strike" if in_font => cur_font.strikethrough = attr_str(e, b"val").as_deref() != Some("0"),
                b"sz" if in_font => {
                    if let Some(v) = attr_str(e, b"val")
                        .and_then(|s| s.parse::<f32>().ok())
                        .filter(|v| v.is_finite())
                    {
                        cur_font.size = v.round().clamp(6.0, 72.0) as u8;
                    }
                }
                b"color" if in_dxf_font => {
                    if let Some(rgb) = attr_str(e, b"rgb").and_then(|s| ColorRgb::from_hex(&s)) {
                        cur_dxf_font = Some(rgb);
                    }
                }
                b"bgColor" | b"fgColor" if in_dxf_fill => {
                    if let Some(rgb) = attr_str(e, b"rgb").and_then(|s| ColorRgb::from_hex(&s)) {
                        cur_dxf_fill = Some(rgb);
                    }
                }
                b"color" if in_font => {
                    if let Some(rgb) = attr_str(e, b"rgb").and_then(|s| ColorRgb::from_hex(&s)) {
                        cur_font.color = Some(rgb);
                    }
                }
                b"color" if in_border => {
                    if let Some(rgb) = attr_str(e, b"rgb").and_then(|s| ColorRgb::from_hex(&s)) {
                        cur_border.color = Some(rgb);
                    }
                }
                b"left" if in_border => {
                    if let Some(st) = attr_str(e, b"style") {
                        cur_border.left = BorderLine::from_xlsx_style(&st);
                    }
                }
                b"right" if in_border => {
                    if let Some(st) = attr_str(e, b"style") {
                        cur_border.right = BorderLine::from_xlsx_style(&st);
                    }
                }
                b"top" if in_border => {
                    if let Some(st) = attr_str(e, b"style") {
                        cur_border.top = BorderLine::from_xlsx_style(&st);
                    }
                }
                b"bottom" if in_border => {
                    if let Some(st) = attr_str(e, b"style") {
                        cur_border.bottom = BorderLine::from_xlsx_style(&st);
                    }
                }
                b"border" if in_borders => {
                    borders.push(CellBorders::default());
                }
                b"name" if in_font => {
                    if let Some(nm) = attr_str(e, b"val") {
                        cur_font.name = nm;
                    }
                }
                b"fgColor" if in_fill && cur_pattern_solid => {
                    if let Some(rgb) = attr_str(e, b"rgb").and_then(|s| ColorRgb::from_hex(&s)) {
                        cur_fill = Some(rgb);
                    }
                }
                b"alignment" if in_xf => {
                    if let Some(h) = attr_str(e, b"horizontal") {
                        cur_xf_align = match h.as_str() {
                            "left" => HAlign::Left,
                            "center" => HAlign::Center,
                            "right" => HAlign::Right,
                            _ => HAlign::General,
                        };
                    }
                    if let Some(v) = attr_str(e, b"vertical") {
                        cur_xf_valign = match v.as_str() {
                            "top" => anvilgrid_core::VAlign::Top,
                            "bottom" => anvilgrid_core::VAlign::Bottom,
                            _ => anvilgrid_core::VAlign::Center,
                        };
                    }
                    if matches!(
                        attr_str(e, b"wrapText").as_deref(),
                        Some("1" | "true" | "TRUE")
                    ) {
                        cur_xf_wrap = true;
                    }
                }
                b"protection" if in_xf => {
                    if let Some(lk) = attr_str(e, b"locked") {
                        cur_xf_locked = !matches!(lk.as_str(), "0" | "false" | "FALSE");
                    }
                    if let Some(hd) = attr_str(e, b"hidden") {
                        cur_xf_hidden_formula = matches!(hd.as_str(), "1" | "true" | "TRUE");
                    }
                }
                b"xf" if in_cell_xfs => {
                    let f_id = attr_usize(e, b"fontId").unwrap_or(0);
                    let fill_id = attr_usize(e, b"fillId").unwrap_or(0);
                    let b_id = attr_usize(e, b"borderId").unwrap_or(0);
                    let nf_id = attr_usize(e, b"numFmtId").unwrap_or(0) as u32;
                    let (st, is_date) = build_cell_style(
                        fonts.get(f_id),
                        fills.get(fill_id).copied().flatten(),
                        borders.get(b_id).copied().unwrap_or_default(),
                        nf_id,
                        &custom_num_fmts,
                        HAlign::General,
                        anvilgrid_core::VAlign::Center,
                        false,
                        true,
                        false,
                    );
                    xf_to_style.push(wb.style_table.intern(st));
                    xf_is_date.push(is_date);
                }
                b"font" if in_fonts => {
                    fonts.push(FontDef::default());
                }
                b"fill" if in_fills => {
                    fills.push(None);
                }
                b"dxf" if in_dxfs => {
                    dxfs.push((None, None));
                }
                _ => {}
            },
            Ok(Event::End(ref e)) => match e.local_name().as_ref() {
                b"fonts" => in_fonts = false,
                b"font" if in_font => {
                    in_font = false;
                    fonts.push(cur_font.clone());
                }
                b"fills" => in_fills = false,
                b"fill" if in_fill => {
                    in_fill = false;
                    fills.push(cur_fill);
                }
                b"borders" => in_borders = false,
                b"border" if in_border => {
                    in_border = false;
                    borders.push(cur_border);
                }
                b"cellXfs" => in_cell_xfs = false,
                b"dxfs" => in_dxfs = false,
                b"dxf" if in_dxf => {
                    in_dxf = false;
                    dxfs.push((cur_dxf_fill, cur_dxf_font));
                }
                b"font" if in_dxf_font => in_dxf_font = false,
                b"fill" if in_dxf_fill => in_dxf_fill = false,
                b"xf" if in_xf => {
                    in_xf = false;
                    let (st, is_date) = build_cell_style(
                        fonts.get(cur_xf_font),
                        fills.get(cur_xf_fill).copied().flatten(),
                        borders.get(cur_xf_border).copied().unwrap_or_default(),
                        cur_xf_numfmt,
                        &custom_num_fmts,
                        cur_xf_align,
                        cur_xf_valign,
                        cur_xf_wrap,
                        cur_xf_locked,
                        cur_xf_hidden_formula,
                    );
                    xf_to_style.push(wb.style_table.intern(st));
                    xf_is_date.push(is_date);
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(e) => return Err(map_xml_err(e)),
            _ => {}
        }
        buf.clear();
    }

    Ok(ParsedStyles {
        xf_to_style,
        xf_is_date,
        dxfs,
    })
}

#[allow(clippy::too_many_arguments)]
fn build_cell_style(
    font: Option<&FontDef>,
    bg_color: Option<ColorRgb>,
    borders: CellBorders,
    num_fmt_id: u32,
    custom_num_fmts: &std::collections::HashMap<u32, String>,
    h_align: HAlign,
    v_align: anvilgrid_core::VAlign,
    wrap_text: bool,
    locked: bool,
    hidden_formula: bool,
) -> (CellStyle, bool) {
    let mut style = CellStyle {
        bg_color,
        borders,
        h_align,
        v_align,
        wrap_text,
        locked,
        hidden_formula,
        ..Default::default()
    };
    if let Some(f) = font {
        if !f.name.is_empty() {
            style.font_name = f.name.clone();
        }
        style.bold = f.bold;
        style.italic = f.italic;
        style.underline = f.underline;
        style.strikethrough = f.strikethrough;
        if f.size > 0 {
            style.font_size = f.size;
        }
        style.font_color = f.color;
    }

    let (num_fmt, is_date) = classify_num_fmt(num_fmt_id, custom_num_fmts.get(&num_fmt_id));
    style.num_fmt = num_fmt;
    (style, is_date)
}

fn classify_num_fmt(id: u32, custom: Option<&String>) -> (NumberFormat, bool) {
    match id {
        14..=17 => (NumberFormat::DateTr, true),
        18 => (
            NumberFormat::Custom(
                custom
                    .cloned()
                    .unwrap_or_else(|| "h:mm AM/PM".to_string()),
            ),
            true,
        ),
        19 => (
            NumberFormat::Custom(
                custom
                    .cloned()
                    .unwrap_or_else(|| "h:mm:ss AM/PM".to_string()),
            ),
            true,
        ),
        20 => (
            NumberFormat::Custom(custom.cloned().unwrap_or_else(|| "h:mm".to_string())),
            true,
        ),
        21 => (
            NumberFormat::Custom(custom.cloned().unwrap_or_else(|| "h:mm:ss".to_string())),
            true,
        ),
        22 => (
            NumberFormat::Custom(
                custom
                    .cloned()
                    .unwrap_or_else(|| "dd.mm.yyyy hh:mm".to_string()),
            ),
            true,
        ),
        45 => (
            NumberFormat::Custom(custom.cloned().unwrap_or_else(|| "mm:ss".to_string())),
            true,
        ),
        46 => (
            NumberFormat::Custom(custom.cloned().unwrap_or_else(|| "[h]:mm:ss".to_string())),
            true,
        ),
        47 => (
            NumberFormat::Custom(custom.cloned().unwrap_or_else(|| "mm:ss.0".to_string())),
            true,
        ),
        9 | 10 => (NumberFormat::Percent, false),
        1 | 3 => (NumberFormat::Integer, false),
        2 | 4 => (NumberFormat::Decimal2, false),
        _ => {
            if let Some(code) = custom {
                // Tırnaklı sabit metinleri (`"bottle"`, `"added"`), kaçışları (`\s`) ve `[Red]`/`[$₺-41F]` köşeli bloklarını ayıkla!
                let mut stripped = String::with_capacity(code.len());
                let mut in_q = false;
                let mut in_br = false;
                let mut has_tr_currency_br = false;
                let mut has_usd_currency_br = false;
                let mut has_elapsed_time_br = false;
                let mut br_buf = String::new();
                let mut chars = code.chars();
                while let Some(ch) = chars.next() {
                    if in_q {
                        if ch == '"' {
                            in_q = false;
                        }
                        continue;
                    }
                    if in_br {
                        if ch == ']' {
                            in_br = false;
                            let bl = br_buf.to_lowercase();
                            if bl.contains('₺') || bl.contains("$tl") || bl.contains("try") {
                                has_tr_currency_br = true;
                            } else if bl.contains("$$") || bl.contains("usd") {
                                has_usd_currency_br = true;
                            } else if matches!(bl.as_str(), "h" | "hh" | "m" | "mm" | "s" | "ss") {
                                has_elapsed_time_br = true;
                            }
                            br_buf.clear();
                        } else {
                            br_buf.push(ch);
                        }
                        continue;
                    }
                    if ch == '"' {
                        in_q = true;
                        continue;
                    }
                    if ch == '\\' || ch == '_' || ch == '*' {
                        let _ = chars.next();
                        continue;
                    }
                    if ch == '[' {
                        in_br = true;
                        br_buf.clear();
                        continue;
                    }
                    stripped.push(ch);
                }
                let low = stripped.to_lowercase();
                let has_time_spec = has_elapsed_time_br
                    || low.contains('h')
                    || low.contains("ss")
                    || low.contains(":s")
                    || low.contains(":m")
                    || low.contains("m:");
                if has_time_spec && !low.contains('#') && !low.contains('%') {
                    return (NumberFormat::Custom(code.clone()), true);
                }
                if (low.contains("yy") || low.contains("dd"))
                    && (low.contains("mm") || low.contains("dd"))
                {
                    if low.contains("yyyy-mm-dd") || low.contains("yy-mm-dd") {
                        return (NumberFormat::DateIso, true);
                    }
                    return (NumberFormat::DateTr, true);
                }
                if low.contains('%') {
                    return (NumberFormat::Percent, false);
                }
                if has_tr_currency_br || code.contains('₺') || code.contains("\"TL\"") {
                    return (NumberFormat::CurrencyTry, false);
                }
                if has_usd_currency_br || low.contains('$') || code.contains("\"$\"") {
                    return (NumberFormat::CurrencyUsd, false);
                }
                return (NumberFormat::Custom(code.clone()), false);
            }
            (NumberFormat::General, false)
        }
    }
}

fn parse_workbook_rels<R: Read>(reader: BufReader<R>) -> Result<Vec<(String, String)>, IoError> {
    let mut xml = Reader::from_reader(reader);
    let mut buf = Vec::with_capacity(2048);
    let mut rels = Vec::new();
    loop {
        match xml.read_event_into(&mut buf) {
            Ok(Event::Empty(ref e)) | Ok(Event::Start(ref e))
                if e.local_name().as_ref() == b"Relationship" =>
            {
                if let (Some(id), Some(target)) = (attr_str(e, b"Id"), attr_str(e, b"Target")) {
                    let normalized = if target.starts_with('/') {
                        target.trim_start_matches('/').to_string()
                    } else if target.starts_with("xl/") {
                        target
                    } else {
                        format!("xl/{}", target)
                    };
                    rels.push((id, normalized));
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(map_xml_err(e)),
            _ => {}
        }
        buf.clear();
    }
    Ok(rels)
}

struct WorkbookMeta {
    sheets: Vec<(String, String, bool)>,
    date1904: bool,
    print_areas: Vec<(Option<usize>, String)>,
}

fn parse_workbook_sheets<R: Read>(
    reader: BufReader<R>,
    rels: &[(String, String)],
    wb: &mut Workbook,
) -> Result<WorkbookMeta, IoError> {
    let mut xml = Reader::from_reader(reader);
    let mut buf = Vec::with_capacity(2048);
    let mut sheets = Vec::new();
    let mut date1904 = false;
    let mut print_areas = Vec::new();
    let mut cur_def_name: Option<String> = None;
    let mut cur_def_local_sheet: Option<usize> = None;
    let mut cur_def_val = String::new();
    loop {
        match xml.read_event_into(&mut buf) {
            Ok(Event::Empty(ref e)) | Ok(Event::Start(ref e))
                if e.local_name().as_ref() == b"workbookPr" =>
            {
                if matches!(
                    attr_str(e, b"date1904").as_deref(),
                    Some("1" | "true" | "TRUE")
                ) {
                    date1904 = true;
                }
            }
            Ok(Event::Empty(ref e)) | Ok(Event::Start(ref e))
                if e.local_name().as_ref() == b"sheet" =>
            {
                let name = attr_str(e, b"name").unwrap_or_else(|| format!("Sayfa{}", sheets.len() + 1));
                let is_hidden = matches!(
                    attr_str(e, b"state").as_deref(),
                    Some("hidden" | "veryHidden")
                );
                let rid = attr_str_local(e, b"id");
                let target = rid
                    .and_then(|r| rels.iter().find(|(k, _)| k == &r).map(|(_, v)| v.clone()))
                    .unwrap_or_else(|| format!("xl/worksheets/sheet{}.xml", sheets.len() + 1));
                sheets.push((name, target, is_hidden));
            }
            Ok(Event::Start(ref e)) if e.local_name().as_ref() == b"definedName" => {
                cur_def_name = attr_str(e, b"name");
                cur_def_local_sheet = attr_usize(e, b"localSheetId");
                cur_def_val.clear();
            }
            Ok(Event::Text(ref e)) if cur_def_name.is_some() => {
                if let Ok(t) = e.unescape() {
                    cur_def_val.push_str(&t);
                }
            }
            Ok(Event::End(ref e)) if e.local_name().as_ref() == b"definedName" => {
                if let Some(dn) = cur_def_name.take() {
                    let local_sid = cur_def_local_sheet.take();
                    let val_trim = cur_def_val.trim();
                    if dn.eq_ignore_ascii_case("_xlnm.Print_Area") && !val_trim.is_empty() {
                        print_areas.push((local_sid, val_trim.to_string()));
                    } else if !dn.starts_with("_xlnm.") && !val_trim.is_empty() {
                        wb.defined_names
                            .insert(dn.trim().to_uppercase(), val_trim.to_string());
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(map_xml_err(e)),
            _ => {}
        }
        buf.clear();
    }
    Ok(WorkbookMeta {
        sheets,
        date1904,
        print_areas,
    })
}

fn parse_print_area_formula(raw: &str) -> Option<(Option<String>, (usize, usize, usize, usize))> {
    // İlk baskı alanı parçasını al (virgülle ayrılmış çoklu alan destekli)
    let first = raw.trim().trim_start_matches('=');
    let mut split_idx = first.len();
    let mut in_sq = false;
    for (idx, ch) in first.char_indices() {
        if ch == '\'' {
            in_sq = !in_sq;
        } else if ch == ',' && !in_sq {
            split_idx = idx;
            break;
        }
    }
    let part = first[..split_idx].trim();
    let (sheet_name, coord_part) = if let Some(bang) = part.rfind('!') {
        let sn_raw = part[..bang].trim();
        let sn = if sn_raw.starts_with('\'') && sn_raw.ends_with('\'') && sn_raw.len() >= 2 {
            sn_raw[1..sn_raw.len() - 1].replace("''", "'")
        } else {
            sn_raw.to_string()
        };
        (Some(sn), part[bang + 1..].trim())
    } else {
        (None, part)
    };
    let clean = coord_part.replace('$', "");
    let bounds = parse_sqref_first(&clean)?;
    Some((sheet_name, bounds))
}

fn parse_sheet_rels<R: Read>(reader: BufReader<R>) -> Result<Vec<(String, String)>, IoError> {
    let mut xml = Reader::from_reader(reader);
    let mut buf = Vec::with_capacity(1024);
    let mut rels = Vec::new();
    loop {
        match xml.read_event_into(&mut buf) {
            Ok(Event::Empty(ref e)) | Ok(Event::Start(ref e))
                if e.local_name().as_ref() == b"Relationship" =>
            {
                if let (Some(id), Some(target)) = (attr_str(e, b"Id"), attr_str(e, b"Target")) {
                    rels.push((id, target));
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(map_xml_err(e)),
            _ => {}
        }
        buf.clear();
    }
    Ok(rels)
}

#[allow(clippy::too_many_arguments)]
fn parse_worksheet<R: Read>(
    name: String,
    reader: BufReader<R>,
    sst_map: &[u32],
    styles: &ParsedStyles,
    sheet_rels: &[(String, String)],
    date1904: bool,
    wb: &mut Workbook,
    vm_cells: &mut Vec<(usize, usize, usize)>,
) -> Result<Sheet, IoError> {
    let mut sheet = Sheet::new(name);
    let mut xml = Reader::from_reader(reader);
    xml.config_mut().trim_text(false);
    let mut buf = Vec::with_capacity(16 * 1024);

    let mut cur_row: usize = 0;
    let mut next_col: usize = 0;
    let mut cur_col: usize = 0;
    let mut cell_type: u8 = b'n'; // n=number, s=sharedStr, i=inlineStr, b=bool, e=error, t=str
    let mut cur_xf: usize = 0;
    let mut has_xf = false;

    let mut in_c = false;
    let mut in_v = false;
    let mut in_f = false;
    let mut in_is = false;
    let mut in_t = false;
    let mut text_buf = String::with_capacity(128);
    let mut formula_buf = String::with_capacity(64);

    // v4.0 Koşullu Biçimlendirme & Veri Doğrulama okuma durumu
    let mut cf_sqref: Option<(usize, usize, usize, usize)> = None;
    let mut cur_cf_type = String::new();
    let mut cur_cf_op = String::new();
    let mut cur_cf_text = String::new();
    let mut cur_cf_dxf: Option<usize> = None;
    let mut cur_cf_formulas: Vec<String> = Vec::new();
    let mut cur_cf_colors: Vec<ColorRgb> = Vec::new();
    let mut in_cf_formula = false;
    let mut in_cf_rule = false;

    let mut in_dv = false;
    let mut cur_dv_type = String::new();
    let mut cur_dv_sqref: Option<(usize, usize, usize, usize)> = None;
    let mut cur_dv_f1 = String::new();
    let mut cur_dv_f2 = String::new();
    let mut in_dv_f1 = false;
    let mut in_dv_f2 = false;
    // [C6] MS Excel paylaşımlı formül (`<f t="shared" si="0">`) ana formül tablosu: si -> (master_r, master_c, formula)
    let mut shared_formulas: std::collections::HashMap<usize, (usize, usize, String)> =
        std::collections::HashMap::new();
    let mut cur_f_shared_si: Option<usize> = None;

    // G03: AutoFilter `<filterColumn>` / `<filters>` / `<customFilters>` okuma durumu
    let mut in_autofilter = false;
    let mut af_start_col: usize = 0;
    let mut cur_filter_col: Option<usize> = None;
    let mut in_filters = false;
    let mut cur_filter_vals: AHashSet<String> = AHashSet::new();
    let mut cur_filter_blanks = false;
    let mut in_custom_filters = false;
    let mut cur_custom_and = false;
    let mut cur_custom_conds: Vec<(String, String)> = Vec::new();

    // G15: `<scenarios>` okuma durumu
    let mut in_scenarios = false;
    let mut cur_scenario_name: Option<String> = None;
    let mut cur_scenario_changes: Vec<(u32, u32, String)> = Vec::new();
    let mut in_row_breaks = false;
    let mut in_col_breaks = false;

    loop {
        match xml.read_event_into(&mut buf) {
            Ok(Event::Empty(ref e)) => match e.local_name().as_ref() {
                b"row" => {
                    if let Some(r_1based) = attr_usize(e, b"r") {
                        cur_row = r_1based.saturating_sub(1);
                    }
                    if cur_row < anvilgrid_core::EXCEL_MAX_ROWS {
                        if let Some(ht) = attr_str(e, b"ht")
                            .and_then(|s| s.parse::<f32>().ok())
                            .filter(|v| v.is_finite())
                        {
                            sheet.set_row_height(cur_row, (ht / 0.75).clamp(14.0, 320.0));
                        }
                        if attr_str(e, b"hidden").as_deref() == Some("1") {
                            sheet.hidden_rows.insert(cur_row as u32);
                        }
                    }
                    cur_row = cur_row.saturating_add(1);
                }
                b"col" => {
                    if let (Some(min), Some(max)) =
                        (attr_usize(e, b"min"), attr_usize(e, b"max"))
                    {
                        let end = max.min(1024);
                        if let Some(w) = attr_str(e, b"width")
                            .and_then(|s| s.parse::<f32>().ok())
                            .filter(|v| v.is_finite())
                        {
                            let px = (w * 7.5 + 8.0).clamp(28.0, 500.0);
                            for c in min.saturating_sub(1)..end {
                                sheet.set_col_width(c, px);
                            }
                        }
                        if attr_str(e, b"hidden").as_deref() == Some("1") {
                            for c in min.saturating_sub(1)..end {
                                sheet.hidden_cols.insert(c);
                            }
                        }
                    }
                }
                b"color" if in_cf_rule => {
                    if let Some(rgb) = attr_str(e, b"rgb").and_then(|s| ColorRgb::from_hex(&s)) {
                        cur_cf_colors.push(rgb);
                    }
                }
                b"cfRule" if cf_sqref.is_some() => {
                    if attr_str(e, b"type").as_deref() == Some("duplicateValues") {
                        if let Some((r0, c0, r1, c1)) = cf_sqref {
                            let (fill_c, text_c) = attr_usize(e, b"dxfId")
                                .and_then(|id| styles.dxfs.get(id).copied())
                                .unwrap_or((Some(ColorRgb::new(255, 199, 206)), Some(ColorRgb::new(156, 0, 6))));
                            sheet.cond_formats.push(CondFormatRule {
                                r0,
                                c0,
                                r1,
                                c1,
                                kind: CondFormatKind::Duplicates,
                                fill_color: fill_c,
                                text_color: text_c,
                            });
                        }
                    }
                }
                b"tabColor" => {
                    if let Some(rgb) = attr_str(e, b"rgb").and_then(|s| ColorRgb::from_hex(&s)) {
                        sheet.tab_color = Some(rgb);
                    }
                }
                b"hyperlink" => {
                    if let Some(ref_str) = attr_str(e, b"ref") {
                        let first = ref_str.split(':').next().unwrap_or(&ref_str);
                        if let Some((r, c)) = parse_a1_ref(first) {
                            if let Some(loc) = attr_str(e, b"location") {
                                sheet
                                    .hyperlinks
                                    .insert((r as u32, c as u32), format!("#{}", loc));
                            } else if let Some(rid) = attr_str_local(e, b"id") {
                                if let Some((_, url)) = sheet_rels.iter().find(|(k, _)| k == &rid) {
                                    sheet.hyperlinks.insert((r as u32, c as u32), url.clone());
                                }
                            }
                        }
                    }
                }
                b"sheetProtection" => {
                    if attr_str(e, b"sheet").as_deref() == Some("1") {
                        sheet.protected = true;
                    }
                }
                b"printOptions" => {
                    if let Some(gl) = attr_str(e, b"gridLines") {
                        sheet.page_setup.print_gridlines = matches!(gl.as_str(), "1" | "true" | "TRUE");
                    }
                }
                b"pageMargins" => {
                    apply_ooxml_page_margins(e, &mut sheet.page_setup);
                }
                b"pageSetup" => {
                    apply_ooxml_page_setup(e, &mut sheet.page_setup);
                }
                b"brk" if in_row_breaks => {
                    if let Some(id) = attr_usize(e, b"id") {
                        if id > 0 {
                            sheet.manual_row_breaks.push(id as u32);
                        }
                    }
                }
                b"brk" if in_col_breaks => {
                    if let Some(id) = attr_usize(e, b"id") {
                        if id > 0 {
                            sheet.manual_col_breaks.push(id as u32);
                        }
                    }
                }
                b"pane" => {
                    if let Some(ys) = attr_str(e, b"ySplit")
                        .and_then(|s| s.parse::<f32>().ok())
                        .filter(|v| v.is_finite())
                    {
                        sheet.freeze_rows = ys.round().clamp(0.0, 200.0) as usize;
                    }
                    if let Some(xs) = attr_str(e, b"xSplit")
                        .and_then(|s| s.parse::<f32>().ok())
                        .filter(|v| v.is_finite())
                    {
                        sheet.freeze_cols = xs.round().clamp(0.0, 50.0) as usize;
                    }
                }
                b"autoFilter" => {
                    sheet.filter.enabled = true;
                    if let Some(ref_str) = attr_str(e, b"ref") {
                        let first_part = ref_str.split(':').next().unwrap_or(&ref_str);
                        if let Some((r, c)) = parse_a1_ref(first_part) {
                            sheet.filter.header_row = r;
                            af_start_col = c;
                        }
                    }
                }
                b"filters" if in_autofilter && cur_filter_col.is_some() => {
                    let blank = attr_str(e, b"blank").as_deref() == Some("1");
                    if blank {
                        if let Some(col) = cur_filter_col {
                            sheet.filter.rules.insert(
                                col,
                                ColumnFilterRule {
                                    allowed_values: Some(AHashSet::new()),
                                    include_blanks: true,
                                    condition: None,
                                },
                            );
                        }
                    }
                }
                b"filter" if in_filters => {
                    if let Some(val) = attr_str(e, b"val") {
                        cur_filter_vals.insert(val);
                    }
                }
                b"customFilter" if in_custom_filters => {
                    let op = attr_str(e, b"operator").unwrap_or_else(|| "equal".to_string());
                    let val = attr_str(e, b"val").unwrap_or_default();
                    cur_custom_conds.push((op, val));
                }
                b"dynamicFilter" if in_autofilter && cur_filter_col.is_some() => {
                    if let Some(col) = cur_filter_col {
                        let cond = match attr_str(e, b"type").as_deref() {
                            Some("aboveAverage") => Some(FilterCondition::AboveAverage),
                            Some("belowAverage") => Some(FilterCondition::BelowAverage),
                            _ => None,
                        };
                        if let Some(c) = cond {
                            sheet.filter.rules.insert(
                                col,
                                ColumnFilterRule {
                                    allowed_values: None,
                                    include_blanks: false,
                                    condition: Some(c),
                                },
                            );
                        }
                    }
                }
                b"inputCells" if in_scenarios && cur_scenario_name.is_some() => {
                    if let Some(ref_str) = attr_str(e, b"r") {
                        if let Some((r, c)) = parse_a1_ref(&ref_str) {
                            let val = attr_str(e, b"val").unwrap_or_default();
                            cur_scenario_changes.push((r as u32, c as u32, val));
                        }
                    }
                }
                b"mergeCell" => {
                    if let Some(ref_str) = attr_str(e, b"ref") {
                        let mut parts = ref_str.split(':');
                        if let (Some(a), Some(b)) = (parts.next(), parts.next()) {
                            if let (Some((r0, c0)), Some((r1, c1))) =
                                (parse_a1_ref(a), parse_a1_ref(b))
                            {
                                sheet.merged_ranges.push((
                                    r0.min(r1) as u32,
                                    c0.min(c1) as u32,
                                    r0.max(r1) as u32,
                                    c0.max(c1) as u32,
                                ));
                            }
                        }
                    }
                }
                b"f" if in_c => {
                    // Self-closing paylaşımlı formül takipçisi: `<f t="shared" si="0"/>`
                    if attr_str(e, b"t").as_deref() == Some("shared") {
                        if let Some(si) = attr_usize(e, b"si") {
                            if let Some((mr, mc, mf)) = shared_formulas.get(&si) {
                                let dr = cur_row as isize - *mr as isize;
                                let dc = cur_col as isize - *mc as isize;
                                formula_buf = shift_a1_refs_for_shared(mf, dr, dc);
                            }
                        }
                    }
                }
                b"c" => {
                    // Empty styled cell (sınır dışı koordinatları reddet)
                    if let Some((r, c)) = resolve_cell_coords(e, cur_row, &mut next_col) {
                        if let Some(vm) = attr_usize(e, b"vm") {
                            if vm > 0 {
                                vm_cells.push((r, c, vm));
                            }
                        }
                        if let Some(xf) = attr_usize(e, b"s") {
                            if let Some(&sid) = styles.xf_to_style.get(xf) {
                                if sid != 0 {
                                    sheet.ensure_dimensions(r + 1, c + 1);
                                    sheet.styles[c].push_at(r, sid);
                                }
                            }
                        }
                    }
                }
                _ => {}
            },
            Ok(Event::Start(ref e)) => match e.local_name().as_ref() {
                b"autoFilter" => {
                    in_autofilter = true;
                    sheet.filter.enabled = true;
                    if let Some(ref_str) = attr_str(e, b"ref") {
                        let first_part = ref_str.split(':').next().unwrap_or(&ref_str);
                        if let Some((r, c)) = parse_a1_ref(first_part) {
                            sheet.filter.header_row = r;
                            af_start_col = c;
                        }
                    }
                }
                b"filterColumn" if in_autofilter => {
                    cur_filter_col = attr_usize(e, b"colId").map(|id| af_start_col + id);
                    cur_filter_vals.clear();
                    cur_filter_blanks = false;
                    cur_custom_conds.clear();
                }
                b"filters" if in_autofilter && cur_filter_col.is_some() => {
                    in_filters = true;
                    cur_filter_vals.clear();
                    cur_filter_blanks = attr_str(e, b"blank").as_deref() == Some("1");
                }
                b"filter" if in_filters => {
                    if let Some(val) = attr_str(e, b"val") {
                        cur_filter_vals.insert(val);
                    }
                }
                b"customFilters" if in_autofilter && cur_filter_col.is_some() => {
                    in_custom_filters = true;
                    cur_custom_and = attr_str(e, b"and").as_deref() == Some("1");
                    cur_custom_conds.clear();
                }
                b"customFilter" if in_custom_filters => {
                    let op = attr_str(e, b"operator").unwrap_or_else(|| "equal".to_string());
                    let val = attr_str(e, b"val").unwrap_or_default();
                    cur_custom_conds.push((op, val));
                }
                b"scenarios" => {
                    in_scenarios = true;
                }
                b"scenario" if in_scenarios => {
                    cur_scenario_name = attr_str(e, b"name");
                    cur_scenario_changes.clear();
                }
                b"inputCells" if in_scenarios && cur_scenario_name.is_some() => {
                    if let Some(ref_str) = attr_str(e, b"r") {
                        if let Some((r, c)) = parse_a1_ref(&ref_str) {
                            let val = attr_str(e, b"val").unwrap_or_default();
                            cur_scenario_changes.push((r as u32, c as u32, val));
                        }
                    }
                }
                b"mergeCell" => {
                    if let Some(ref_str) = attr_str(e, b"ref") {
                        let mut parts = ref_str.split(':');
                        if let (Some(a), Some(b)) = (parts.next(), parts.next()) {
                            if let (Some((r0, c0)), Some((r1, c1))) =
                                (parse_a1_ref(a), parse_a1_ref(b))
                            {
                                sheet.merged_ranges.push((
                                    r0.min(r1) as u32,
                                    c0.min(c1) as u32,
                                    r0.max(r1) as u32,
                                    c0.max(c1) as u32,
                                ));
                            }
                        }
                    }
                }
                b"row" => {
                    if let Some(r_1based) = attr_usize(e, b"r") {
                        cur_row = r_1based.saturating_sub(1);
                    }
                    if cur_row < anvilgrid_core::EXCEL_MAX_ROWS {
                        if let Some(ht) = attr_str(e, b"ht")
                            .and_then(|s| s.parse::<f32>().ok())
                            .filter(|v| v.is_finite())
                        {
                            sheet.set_row_height(cur_row, (ht / 0.75).clamp(14.0, 320.0));
                        }
                        if attr_str(e, b"hidden").as_deref() == Some("1") {
                            sheet.hidden_rows.insert(cur_row as u32);
                        }
                    }
                    next_col = 0;
                }
                b"pane" => {
                    if let Some(ys) = attr_str(e, b"ySplit")
                        .and_then(|s| s.parse::<f32>().ok())
                        .filter(|v| v.is_finite())
                    {
                        sheet.freeze_rows = ys.round().clamp(0.0, 200.0) as usize;
                    }
                    if let Some(xs) = attr_str(e, b"xSplit")
                        .and_then(|s| s.parse::<f32>().ok())
                        .filter(|v| v.is_finite())
                    {
                        sheet.freeze_cols = xs.round().clamp(0.0, 50.0) as usize;
                    }
                }
                b"rowBreaks" => {
                    in_row_breaks = true;
                }
                b"colBreaks" => {
                    in_col_breaks = true;
                }
                b"brk" if in_row_breaks => {
                    if let Some(id) = attr_usize(e, b"id") {
                        if id > 0 {
                            sheet.manual_row_breaks.push(id as u32);
                        }
                    }
                }
                b"brk" if in_col_breaks => {
                    if let Some(id) = attr_usize(e, b"id") {
                        if id > 0 {
                            sheet.manual_col_breaks.push(id as u32);
                        }
                    }
                }
                b"printOptions" => {
                    if let Some(gl) = attr_str(e, b"gridLines") {
                        sheet.page_setup.print_gridlines = matches!(gl.as_str(), "1" | "true" | "TRUE");
                    }
                }
                b"pageMargins" => {
                    apply_ooxml_page_margins(e, &mut sheet.page_setup);
                }
                b"pageSetup" => {
                    apply_ooxml_page_setup(e, &mut sheet.page_setup);
                }
                b"conditionalFormatting" => {
                    cf_sqref = attr_str(e, b"sqref").and_then(|s| parse_sqref_first(&s));
                }
                b"cfRule" if cf_sqref.is_some() => {
                    in_cf_rule = true;
                    cur_cf_type = attr_str(e, b"type").unwrap_or_default();
                    cur_cf_op = attr_str(e, b"operator").unwrap_or_default();
                    cur_cf_text = attr_str(e, b"text").unwrap_or_default();
                    cur_cf_dxf = attr_usize(e, b"dxfId");
                    cur_cf_formulas.clear();
                    cur_cf_colors.clear();
                }
                b"formula" if in_cf_rule => {
                    in_cf_formula = true;
                    cur_cf_formulas.push(String::new());
                }
                b"dataValidation" => {
                    in_dv = true;
                    cur_dv_type = attr_str(e, b"type").unwrap_or_default();
                    cur_dv_sqref = attr_str(e, b"sqref").and_then(|s| parse_sqref_first(&s));
                    cur_dv_f1.clear();
                    cur_dv_f2.clear();
                }
                b"formula1" if in_dv => in_dv_f1 = true,
                b"formula2" if in_dv => in_dv_f2 = true,
                b"c" => {
                    if let Some((r, c)) = resolve_cell_coords(e, cur_row, &mut next_col) {
                        if let Some(vm) = attr_usize(e, b"vm") {
                            if vm > 0 {
                                vm_cells.push((r, c, vm));
                            }
                        }
                        in_c = true;
                        cur_row = r;
                        cur_col = c;
                        cell_type = match attr_str(e, b"t").as_deref() {
                            Some("s") => b's',
                            Some("inlineStr") => b'i',
                            Some("str") => b't',
                            Some("b") => b'b',
                            Some("e") => b'e',
                            Some("d") => b'd',
                            _ => b'n',
                        };
                        if let Some(xf) = attr_usize(e, b"s") {
                            cur_xf = xf;
                            has_xf = true;
                        } else {
                            cur_xf = 0;
                            has_xf = false;
                        }
                        text_buf.clear();
                        formula_buf.clear();
                        cur_f_shared_si = None;
                    } else {
                        in_c = false;
                    }
                }
                b"v" if in_c => {
                    in_v = true;
                    text_buf.clear();
                }
                b"f" if in_c => {
                    in_f = true;
                    formula_buf.clear();
                    cur_f_shared_si = if attr_str(e, b"t").as_deref() == Some("shared") {
                        attr_usize(e, b"si")
                    } else {
                        None
                    };
                }
                b"is" if in_c => {
                    in_is = true;
                    text_buf.clear();
                }
                b"t" if in_is => {
                    in_t = true;
                }
                _ => {}
            },
            Ok(Event::Text(ref e)) => {
                if in_v || in_t {
                    if let Ok(txt) = e.unescape() {
                        text_buf.push_str(&txt);
                    }
                } else if in_f {
                    if let Ok(txt) = e.unescape() {
                        formula_buf.push_str(&txt);
                    }
                } else if in_cf_formula {
                    if let (Ok(txt), Some(last)) = (e.unescape(), cur_cf_formulas.last_mut()) {
                        last.push_str(&txt);
                    }
                } else if in_dv_f1 {
                    if let Ok(txt) = e.unescape() {
                        cur_dv_f1.push_str(&txt);
                    }
                } else if in_dv_f2 {
                    if let Ok(txt) = e.unescape() {
                        cur_dv_f2.push_str(&txt);
                    }
                }
            }
            Ok(Event::CData(ref e)) => {
                if in_v || in_t {
                    if let Ok(txt) = std::str::from_utf8(e.as_ref()) {
                        text_buf.push_str(txt);
                    }
                }
            }
            Ok(Event::End(ref e)) => match e.local_name().as_ref() {
                b"row" => {
                    cur_row = cur_row.saturating_add(1);
                }
                b"filters" if in_filters => {
                    in_filters = false;
                    if let Some(col) = cur_filter_col {
                        if !cur_filter_vals.is_empty() || cur_filter_blanks {
                            sheet.filter.rules.insert(
                                col,
                                ColumnFilterRule {
                                    allowed_values: Some(std::mem::take(&mut cur_filter_vals)),
                                    include_blanks: cur_filter_blanks,
                                    condition: None,
                                },
                            );
                        }
                    }
                }
                b"customFilters" if in_custom_filters => {
                    in_custom_filters = false;
                    if let Some(col) = cur_filter_col {
                        if let Some(cond) =
                            parse_ooxml_custom_filters(&cur_custom_conds, cur_custom_and)
                        {
                            sheet.filter.rules.insert(
                                col,
                                ColumnFilterRule {
                                    allowed_values: None,
                                    include_blanks: false,
                                    condition: Some(cond),
                                },
                            );
                        }
                    }
                    cur_custom_conds.clear();
                }
                b"filterColumn" if in_autofilter => {
                    cur_filter_col = None;
                }
                b"autoFilter" if in_autofilter => {
                    in_autofilter = false;
                    cur_filter_col = None;
                }
                b"scenario" if in_scenarios => {
                    if let Some(name) = cur_scenario_name.take() {
                        sheet.scenarios.push(ScenarioSpec {
                            name,
                            changes: std::mem::take(&mut cur_scenario_changes),
                        });
                    }
                }
                b"scenarios" if in_scenarios => {
                    in_scenarios = false;
                }
                b"rowBreaks" => in_row_breaks = false,
                b"colBreaks" => in_col_breaks = false,
                b"conditionalFormatting" => cf_sqref = None,
                b"formula" if in_cf_formula => in_cf_formula = false,
                b"cfRule" if in_cf_rule => {
                    in_cf_rule = false;
                    if let Some((r0, c0, r1, c1)) = cf_sqref {
                        let (fill_c, text_c) = cur_cf_dxf
                            .and_then(|id| styles.dxfs.get(id).copied())
                            .unwrap_or((Some(ColorRgb::new(255, 199, 206)), Some(ColorRgb::new(156, 0, 6))));
                        let kind_opt = match cur_cf_type.as_str() {
                            "cellIs" => match cur_cf_op.as_str() {
                                "greaterThan" => cur_cf_formulas
                                    .first()
                                    .and_then(|s| s.trim().parse::<f64>().ok())
                                    .filter(|v| v.is_finite())
                                    .map(CondFormatKind::GreaterThan),
                                "lessThan" => cur_cf_formulas
                                    .first()
                                    .and_then(|s| s.trim().parse::<f64>().ok())
                                    .filter(|v| v.is_finite())
                                    .map(CondFormatKind::LessThan),
                                "between" => match (
                                    cur_cf_formulas
                                        .first()
                                        .and_then(|s| s.trim().parse::<f64>().ok())
                                        .filter(|v| v.is_finite()),
                                    cur_cf_formulas
                                        .get(1)
                                        .and_then(|s| s.trim().parse::<f64>().ok())
                                        .filter(|v| v.is_finite()),
                                ) {
                                    (Some(a), Some(b)) => Some(CondFormatKind::Between(a, b)),
                                    _ => None,
                                },
                                "equal" => cur_cf_formulas
                                    .first()
                                    .map(|s| CondFormatKind::EqualsText(unescape_excel_quoted_str(s))),
                                _ => None,
                            },
                            "containsText" => Some(CondFormatKind::ContainsText(cur_cf_text.clone())),
                            "duplicateValues" => Some(CondFormatKind::Duplicates),
                            "dataBar" => Some(CondFormatKind::DataBar {
                                color: cur_cf_colors
                                    .first()
                                    .copied()
                                    .unwrap_or(ColorRgb::new(68, 114, 196)),
                            }),
                            "colorScale" => Some(CondFormatKind::ColorScale3 {
                                low: cur_cf_colors.first().copied().unwrap_or(ColorRgb::new(248, 105, 107)),
                                mid: cur_cf_colors.get(1).copied().unwrap_or(ColorRgb::new(255, 235, 132)),
                                high: cur_cf_colors.get(2).copied().unwrap_or(ColorRgb::new(99, 190, 123)),
                            }),
                            "expression" => cur_cf_formulas.first().map(|s| {
                                let t = s.trim();
                                let f = if t.starts_with('=') {
                                    t.to_string()
                                } else {
                                    format!("={}", t)
                                };
                                CondFormatKind::Formula(f)
                            }),
                            _ => None,
                        };
                        if let Some(kind) = kind_opt {
                            sheet.cond_formats.push(CondFormatRule {
                                r0,
                                c0,
                                r1,
                                c1,
                                kind,
                                fill_color: fill_c,
                                text_color: text_c,
                            });
                        }
                    }
                }
                b"formula1" => in_dv_f1 = false,
                b"formula2" => in_dv_f2 = false,
                b"dataValidation" if in_dv => {
                    in_dv = false;
                    if let Some((r0, c0, r1, c1)) = cur_dv_sqref {
                        if cur_dv_type == "list" {
                            let clean = unescape_excel_quoted_str(&cur_dv_f1);
                            let items: Vec<String> = clean
                                .split(',')
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty())
                                .collect();
                            if !items.is_empty() {
                                sheet.validations.push(DataValidation {
                                    r0,
                                    c0,
                                    r1,
                                    c1,
                                    kind: ValidationKind::List(items),
                                });
                            }
                        } else if cur_dv_type == "decimal" || cur_dv_type == "whole" {
                            if let (Ok(min), Ok(max)) = (
                                cur_dv_f1.trim().parse::<f64>(),
                                cur_dv_f2.trim().parse::<f64>(),
                            ) {
                                if min.is_finite() && max.is_finite() {
                                    sheet.validations.push(DataValidation {
                                        r0,
                                        c0,
                                        r1,
                                        c1,
                                        kind: ValidationKind::NumberRange { min, max },
                                    });
                                }
                            }
                        }
                    }
                }
                b"v" => in_v = false,
                b"f" => {
                    in_f = false;
                    if let Some(si) = cur_f_shared_si.take() {
                        if !formula_buf.is_empty() {
                            shared_formulas.insert(si, (cur_row, cur_col, formula_buf.clone()));
                        } else if let Some((mr, mc, mf)) = shared_formulas.get(&si) {
                            let dr = cur_row as isize - *mr as isize;
                            let dc = cur_col as isize - *mc as isize;
                            formula_buf = shift_a1_refs_for_shared(mf, dr, dc);
                        }
                    }
                }
                b"is" => in_is = false,
                b"t" => in_t = false,
                b"c" if in_c => {
                    in_c = false;
                    let sid = if has_xf {
                        styles.xf_to_style.get(cur_xf).copied().unwrap_or(0)
                    } else {
                        0
                    };
                    let is_date = has_xf && styles.xf_is_date.get(cur_xf).copied().unwrap_or(false);

                    if !formula_buf.is_empty() {
                        sheet.ensure_dimensions(cur_row + 1, cur_col + 1);
                        let normalized_f = if formula_buf.starts_with('=') {
                            formula_buf.clone()
                        } else {
                            format!("={}", formula_buf)
                        };
                        sheet
                            .formulas
                            .insert((cur_row as u32, cur_col as u32), normalized_f);
                    }

                    if !text_buf.is_empty() {
                        match cell_type {
                            b's' => {
                                if let Ok(sst_idx) = text_buf.trim().parse::<usize>() {
                                    if let Some(&pool_id) = sst_map.get(sst_idx) {
                                        sheet.set_text_id_raw(cur_row, cur_col, pool_id);
                                    }
                                }
                            }
                            b'i' | b't' => {
                                let pool_id = wb.string_pool.intern(&text_buf);
                                sheet.set_text_id_raw(cur_row, cur_col, pool_id);
                            }
                            b'b' => {
                                let b = text_buf.trim() == "1" || text_buf.eq_ignore_ascii_case("true");
                                sheet.set_cell_raw(cur_row, cur_col, CellValue::Bool(b), &mut wb.string_pool);
                            }
                            b'e' => {
                                sheet.set_cell_raw(
                                    cur_row,
                                    cur_col,
                                    CellValue::Error(text_buf.clone()),
                                    &mut wb.string_pool,
                                );
                            }
                            b'd' => {
                                if let Some(serial) = parse_iso8601_to_excel_serial(text_buf.trim()) {
                                    sheet.set_cell_raw(cur_row, cur_col, CellValue::Date(serial), &mut wb.string_pool);
                                } else {
                                    let pool_id = wb.string_pool.intern(text_buf.trim());
                                    sheet.set_text_id_raw(cur_row, cur_col, pool_id);
                                }
                            }
                            _ => {
                                let trimmed = text_buf.trim();
                                if is_date {
                                    if let Ok(v) = trimmed.parse::<f64>() {
                                        if v.is_finite() {
                                            let adj = if date1904 { v + 1462.0 } else { v };
                                            if adj.is_finite() {
                                                sheet.set_cell_raw(
                                                    cur_row,
                                                    cur_col,
                                                    CellValue::Date(adj),
                                                    &mut wb.string_pool,
                                                );
                                            }
                                        }
                                    }
                                } else if !trimmed.contains('.')
                                    && !trimmed.contains('e')
                                    && !trimmed.contains('E')
                                {
                                    if let Ok(iv) = trimmed.parse::<i64>() {
                                        sheet.set_cell_raw(
                                            cur_row,
                                            cur_col,
                                            CellValue::Int(iv),
                                            &mut wb.string_pool,
                                        );
                                    } else if let Ok(fv) = trimmed.parse::<f64>() {
                                        if fv.is_finite() {
                                            sheet.set_cell_raw(
                                                cur_row,
                                                cur_col,
                                                CellValue::Float(fv),
                                                &mut wb.string_pool,
                                            );
                                        }
                                    }
                                } else if let Ok(fv) = trimmed.parse::<f64>() {
                                    if fv.is_finite() {
                                        sheet.set_cell_raw(
                                            cur_row,
                                            cur_col,
                                            CellValue::Float(fv),
                                            &mut wb.string_pool,
                                        );
                                    }
                                }
                            }
                        }
                    }

                    if sid != 0 {
                        sheet.ensure_dimensions(cur_row + 1, cur_col + 1);
                        sheet.styles[cur_col].push_at(cur_row, sid);
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(e) => return Err(map_xml_err(e)),
            _ => {}
        }
        buf.clear();
    }

    if !sheet.manual_row_breaks.is_empty() {
        sheet.manual_row_breaks.sort_unstable();
        sheet.manual_row_breaks.dedup();
    }
    if !sheet.manual_col_breaks.is_empty() {
        sheet.manual_col_breaks.sort_unstable();
        sheet.manual_col_breaks.dedup();
    }
    if sheet.row_count == 0 {
        sheet.ensure_dimensions(100, 26);
    } else {
        sheet.finalize_dimensions();
    }
    Ok(sheet)
}

fn unescape_excel_quoted_str(raw: &str) -> String {
    let t = raw.trim();
    let inner = t
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(t);
    inner.replace("\"\"", "\"")
}

fn apply_ooxml_page_margins(
    e: &quick_xml::events::BytesStart<'_>,
    ps: &mut anvilgrid_core::PageSetup,
) {
    let to_mm = |key: &[u8]| -> Option<u16> {
        let inches = attr_str(e, key)?.parse::<f64>().ok()?;
        if inches.is_finite() && inches >= 0.0 {
            Some((inches * 25.4).round().clamp(0.0, 80.0) as u16)
        } else {
            None
        }
    };
    let l = to_mm(b"left");
    let r = to_mm(b"right");
    let t = to_mm(b"top");
    let b = to_mm(b"bottom");
    if let (Some(tm), Some(bm), Some(lm), Some(rm)) = (t, b, l, r) {
        let near = |a: u16, b: u16| a.abs_diff(b) <= 1;
        let matches_preset = |p: MarginPreset| -> bool {
            let (pt, pb, pl, pr) = p.margins_mm();
            near(tm, pt) && near(bm, pb) && near(lm, pl) && near(rm, pr)
        };
        if matches_preset(MarginPreset::Normal) {
            ps.apply_margin_preset(MarginPreset::Normal);
        } else if matches_preset(MarginPreset::Narrow) {
            ps.apply_margin_preset(MarginPreset::Narrow);
        } else if matches_preset(MarginPreset::Wide) {
            ps.apply_margin_preset(MarginPreset::Wide);
        } else {
            ps.set_custom_margins_mm(tm, bm, lm, rm);
        }
    }
}

fn apply_ooxml_page_setup(
    e: &quick_xml::events::BytesStart<'_>,
    ps: &mut anvilgrid_core::PageSetup,
) {
    if let Some(orient) = attr_str(e, b"orientation") {
        ps.landscape = orient.eq_ignore_ascii_case("landscape");
    }
    if let Some(code) = attr_usize(e, b"paperSize") {
        ps.paper_size = match code {
            8 => PaperSize::A3,
            1 => PaperSize::Letter,
            _ => PaperSize::A4,
        };
    }
    if let Some(ftw) = attr_str(e, b"fitToWidth") {
        ps.fit_to_width = ftw != "0";
    }
}

fn parse_ooxml_custom_filters(conds: &[(String, String)], is_and: bool) -> Option<FilterCondition> {
    if is_and && conds.len() == 2 {
        let (op1, v1) = &conds[0];
        let (op2, v2) = &conds[1];
        if op1 == "greaterThanOrEqual" && op2 == "lessThanOrEqual" {
            if let (Ok(a), Ok(b)) = (v1.parse::<f64>(), v2.parse::<f64>()) {
                if a.is_finite() && b.is_finite() {
                    return Some(FilterCondition::Between(a, b));
                }
            }
        }
    }
    let (op, val) = conds.first()?;
    match op.as_str() {
        "greaterThan" => val
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(FilterCondition::GreaterThan),
        "greaterThanOrEqual" => val
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(FilterCondition::GreaterOrEqual),
        "lessThan" => val
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(FilterCondition::LessThan),
        "lessThanOrEqual" => val
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(FilterCondition::LessOrEqual),
        "notEqual" => {
            if val.is_empty() {
                Some(FilterCondition::IsNotBlank)
            } else if val.starts_with('*') && val.ends_with('*') && val.len() >= 2 {
                Some(FilterCondition::NotContains(val[1..val.len() - 1].to_string()))
            } else {
                Some(FilterCondition::NotEquals(val.clone()))
            }
        }
        _ => {
            if val.starts_with('*') && val.ends_with('*') && val.len() >= 2 {
                Some(FilterCondition::Contains(val[1..val.len() - 1].to_string()))
            } else if let Some(rest) = val.strip_suffix('*') {
                Some(FilterCondition::StartsWith(rest.to_string()))
            } else if let Some(rest) = val.strip_prefix('*') {
                Some(FilterCondition::EndsWith(rest.to_string()))
            } else {
                Some(FilterCondition::Equals(val.clone()))
            }
        }
    }
}

fn resolve_cell_coords(
    e: &quick_xml::events::BytesStart<'_>,
    cur_row: usize,
    next_col: &mut usize,
) -> Option<(usize, usize)> {
    if let Some(r_attr) = attr_str(e, b"r") {
        let (r, c) = parse_a1_ref(&r_attr)?;
        if r < anvilgrid_core::EXCEL_MAX_ROWS && c < anvilgrid_core::EXCEL_MAX_COLS {
            *next_col = c + 1;
            return Some((r, c));
        }
        return None;
    }
    let c = *next_col;
    *next_col = next_col.saturating_add(1);
    if cur_row < anvilgrid_core::EXCEL_MAX_ROWS && c < anvilgrid_core::EXCEL_MAX_COLS {
        Some((cur_row, c))
    } else {
        None
    }
}

fn attr_str(e: &quick_xml::events::BytesStart<'_>, key: &[u8]) -> Option<String> {
    for a in e.attributes().flatten() {
        if a.key.as_ref() == key {
            return a.unescape_value().ok().map(|v| v.into_owned());
        }
    }
    None
}

fn attr_str_local(e: &quick_xml::events::BytesStart<'_>, local_key: &[u8]) -> Option<String> {
    for a in e.attributes().flatten() {
        if a.key.local_name().as_ref() == local_key {
            return a.unescape_value().ok().map(|v| v.into_owned());
        }
    }
    None
}

fn attr_usize(e: &quick_xml::events::BytesStart<'_>, key: &[u8]) -> Option<usize> {
    attr_str(e, key)?.parse::<usize>().ok()
}

fn attr_u64(e: &quick_xml::events::BytesStart<'_>, key: &[u8]) -> Option<u64> {
    attr_str(e, key)?.trim().parse::<u64>().ok()
}

fn attr_i64(e: &quick_xml::events::BytesStart<'_>, key: &[u8]) -> Option<i64> {
    attr_str(e, key)?.trim().parse::<i64>().ok()
}

fn parse_sqref_first(sqref: &str) -> Option<(usize, usize, usize, usize)> {
    let first = sqref.split_whitespace().next()?;
    if let Some((a, b)) = first.split_once(':') {
        let (r0, c0) = parse_a1_ref(a)?;
        let (r1, c1) = parse_a1_ref(b)?;
        Some((r0.min(r1), c0.min(c1), r0.max(r1), c0.max(c1)))
    } else {
        let (r, c) = parse_a1_ref(first)?;
        Some((r, c, r, c))
    }
}

#[derive(Clone, Debug)]
enum DrawingAnchor {
    TwoCell {
        from_row: usize,
        from_col: usize,
        to_row: usize,
        to_col: usize,
    },
    OneCell {
        from_row: usize,
        from_col: usize,
        ext_cx: Option<u64>,
        ext_cy: Option<u64>,
    },
    Absolute {
        pos_x: u64,
        pos_y: u64,
        ext_cx: Option<u64>,
        ext_cy: Option<u64>,
    },
}

impl DrawingAnchor {
    fn resolve_bounds(&self) -> (usize, usize, u32, u32) {
        match *self {
            DrawingAnchor::TwoCell {
                from_row,
                from_col,
                to_row,
                to_col,
            } => {
                let cols_span = to_col.saturating_sub(from_col).clamp(1, 100) as u32;
                let rows_span = to_row.saturating_sub(from_row).clamp(1, 100) as u32;
                let w = cols_span.saturating_mul(96).clamp(96, 1200);
                let h = rows_span.saturating_mul(22).clamp(66, 800);
                (
                    from_row.min(anvilgrid_core::EXCEL_MAX_ROWS - 1),
                    from_col.min(anvilgrid_core::EXCEL_MAX_COLS - 1),
                    w,
                    h,
                )
            }
            DrawingAnchor::OneCell {
                from_row,
                from_col,
                ext_cx,
                ext_cy,
            } => {
                let w = ext_cx
                    .filter(|&v| v > 0)
                    .map(|emu| (emu / 9525).clamp(16, 4096) as u32)
                    .unwrap_or(240);
                let h = ext_cy
                    .filter(|&v| v > 0)
                    .map(|emu| (emu / 9525).clamp(16, 4096) as u32)
                    .unwrap_or(160);
                (
                    from_row.min(anvilgrid_core::EXCEL_MAX_ROWS - 1),
                    from_col.min(anvilgrid_core::EXCEL_MAX_COLS - 1),
                    w,
                    h,
                )
            }
            DrawingAnchor::Absolute {
                pos_x,
                pos_y,
                ext_cx,
                ext_cy,
            } => {
                let x_px = pos_x / 9525;
                let y_px = pos_y / 9525;
                let anchor_col = (x_px / 80)
                    .min((anvilgrid_core::EXCEL_MAX_COLS - 1) as u64)
                    as usize;
                let anchor_row = (y_px / 22)
                    .min((anvilgrid_core::EXCEL_MAX_ROWS - 1) as u64)
                    as usize;
                let w = ext_cx
                    .filter(|&v| v > 0)
                    .map(|emu| (emu / 9525).clamp(16, 4096) as u32)
                    .unwrap_or(240);
                let h = ext_cy
                    .filter(|&v| v > 0)
                    .map(|emu| (emu / 9525).clamp(16, 4096) as u32)
                    .unwrap_or(160);
                (anchor_row, anchor_col, w, h)
            }
        }
    }
}

#[derive(Default)]
struct ParsedDrawingAnchors {
    entries: Vec<(String, DrawingAnchor)>,
    skipped_fallback_rids: AHashSet<String>,
}

fn filename_ext_lower(path: &str) -> String {
    let fname = path.rsplit('/').next().unwrap_or(path);
    match fname.rsplit_once('.') {
        Some((_, ext)) => ext.to_ascii_lowercase(),
        None => String::new(),
    }
}

fn resolve_ooxml_relative_target(base_dir: &str, target: &str) -> String {
    let clean = target.trim_start_matches('/').replace('\\', "/");
    if clean.starts_with("xl/") {
        return clean;
    }
    let mut parts: Vec<&str> = base_dir
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    for seg in clean.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// Sayfa ilişkilerinden (`sheet*.xml.rels`) gerçek Tabloları (`xl/tables/*.xml`),
/// hücre yorumlarını (`xl/comments*.xml`), DrawingML görsellerini (`xl/media/*` +
/// `<xdr:twoCellAnchor>`, `<xdr:oneCellAnchor>`, `<xdr:absoluteAnchor>`)
/// ve ChartML grafiklerini (`xl/charts/*.xml`) okur.
fn load_sheet_tables_and_images(
    archive: &mut ZipArchive<BufReader<File>>,
    sheet_rels: &[(String, String)],
    sheet: &mut Sheet,
    budget: &mut DecompressBudget,
) -> Result<(), IoError> {
    for (_rid, target) in sheet_rels {
        let resolved_xl = resolve_ooxml_relative_target("xl/worksheets", target);
        let low_xl = resolved_xl.to_ascii_lowercase();

        if low_xl.contains("/tables/") && low_xl.ends_with(".xml") {
            if let Some(actual) = find_archive_entry_name(archive, &resolved_xl) {
                let entry = archive.by_name(&actual)?;
                let bounded =
                    BudgetedReader::new(entry, MAX_XLSX_XML_ENTRY_BYTES, budget, &actual);
                if let Some((tbl, tbl_rules)) = parse_table_xml(BufReader::new(bounded))? {
                    if tbl.has_filter {
                        if !sheet.filter.enabled {
                            sheet.filter.enabled = true;
                            sheet.filter.header_row = tbl.r0;
                        }
                        for (col_idx, rule) in tbl_rules {
                            sheet.filter.rules.entry(col_idx).or_insert(rule);
                        }
                    }
                    sheet.tables.push(tbl);
                }
            }
        } else if low_xl.contains("comments") && low_xl.ends_with(".xml") {
            if let Some(actual) = find_archive_entry_name(archive, &resolved_xl) {
                let entry = archive.by_name(&actual)?;
                let bounded =
                    BudgetedReader::new(entry, MAX_XLSX_XML_ENTRY_BYTES, budget, &actual);
                parse_comments_xml(BufReader::new(bounded), sheet)?;
            }
        } else if low_xl.contains("/drawings/") && low_xl.ends_with(".xml") {
            let parsed_anchors = if let Some(actual_draw) =
                find_archive_entry_name(archive, &resolved_xl)
            {
                let de = archive.by_name(&actual_draw)?;
                let bounded =
                    BudgetedReader::new(de, MAX_XLSX_XML_ENTRY_BYTES, budget, &actual_draw);
                parse_drawing_anchors(BufReader::new(bounded))?
            } else {
                ParsedDrawingAnchors::default()
            };
            let (draw_dir, draw_rels_path) =
                if let Some((dir, fname)) = resolved_xl.rsplit_once('/') {
                    (dir.to_string(), format!("{dir}/_rels/{fname}.rels"))
                } else {
                    continue;
                };
            let draw_rels = if let Some(actual_rels) =
                find_archive_entry_name(archive, &draw_rels_path)
            {
                let re = archive.by_name(&actual_rels)?;
                let bounded =
                    BudgetedReader::new(re, MAX_XLSX_XML_ENTRY_BYTES, budget, &actual_rels);
                parse_sheet_rels(BufReader::new(bounded))?
            } else {
                Vec::new()
            };

            let mut anchor_map: std::collections::HashMap<String, Vec<DrawingAnchor>> =
                std::collections::HashMap::new();
            for (rid, anchor) in parsed_anchors.entries {
                anchor_map.entry(rid).or_default().push(anchor);
            }

            for (drid, dtarget) in draw_rels {
                let low = dtarget.to_ascii_lowercase();
                if low.contains("charts/") && low.ends_with(".xml") {
                    let chart_path = resolve_ooxml_relative_target(&draw_dir, &dtarget);
                    if let Some(actual_chart) = find_archive_entry_name(archive, &chart_path) {
                        let ce = archive.by_name(&actual_chart)?;
                        let bounded = BudgetedReader::new(
                            ce,
                            MAX_XLSX_XML_ENTRY_BYTES,
                            budget,
                            &actual_chart,
                        );
                        if let Some(spec) = parse_chart_xml(BufReader::new(bounded))? {
                            sheet.charts.push(spec);
                        }
                    }
                    continue;
                }

                // <mc:AlternateContent> içinde yalnızca <mc:Fallback> tarafından referans edilen kopyayı atla
                if parsed_anchors.skipped_fallback_rids.contains(&drid)
                    && !anchor_map.contains_key(&drid)
                {
                    continue;
                }

                let media_path = resolve_ooxml_relative_target(&draw_dir, &dtarget);
                let raw_ext = filename_ext_lower(&media_path);
                let known_img_ext = is_supported_image_ext(&raw_ext);
                let is_media_candidate =
                    known_img_ext || low.contains("media/") || anchor_map.contains_key(&drid);
                if !is_media_candidate {
                    continue;
                }

                let Some(actual_media) = find_archive_entry_name(archive, &media_path) else {
                    continue;
                };

                if known_img_ext && budget.images_loaded >= MAX_XLSX_IMAGES {
                    return Err(IoError::Io(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!(
                            "Çalışma kitabındaki görsel sayısı güvenli sınırı ({MAX_XLSX_IMAGES}) aşıyor"
                        ),
                    )));
                }

                let mut bytes = Vec::new();
                {
                    let me = archive.by_name(&actual_media)?;
                    let mut bounded = BudgetedReader::new(
                        me,
                        MAX_XLSX_IMAGE_ENTRY_BYTES,
                        budget,
                        &actual_media,
                    );
                    bounded.read_to_end(&mut bytes)?;
                }
                if bytes.is_empty() {
                    continue;
                }

                let final_ext = if known_img_ext {
                    raw_ext
                } else if let Some(sniffed) = sniff_image_ext_from_bytes(&bytes) {
                    sniffed.to_string()
                } else {
                    continue;
                };

                let base_name = actual_media
                    .rsplit('/')
                    .next()
                    .unwrap_or("image")
                    .to_string();

                let placements: Vec<(usize, usize, u32, u32)> =
                    if let Some(anchors) = anchor_map.get(&drid) {
                        anchors.iter().map(DrawingAnchor::resolve_bounds).collect()
                    } else {
                        vec![(1, 1, 240, 160)]
                    };

                for (idx, (anchor_row, anchor_col, width_px, height_px)) in
                    placements.iter().copied().enumerate()
                {
                    if budget.images_loaded >= MAX_XLSX_IMAGES {
                        return Err(IoError::Io(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            format!(
                                "Çalışma kitabındaki görsel sayısı güvenli sınırı ({MAX_XLSX_IMAGES}) aşıyor"
                            ),
                        )));
                    }
                    budget.images_loaded += 1;
                    let img_bytes = if idx + 1 == placements.len() {
                        std::mem::take(&mut bytes)
                    } else {
                        bytes.clone()
                    };
                    sheet.images.push(anvilgrid_core::EmbeddedImage {
                        name: base_name.clone(),
                        ext: final_ext.clone(),
                        anchor_row,
                        anchor_col,
                        width_px,
                        height_px,
                        bytes: img_bytes,
                    });
                }
            }
        }
    }
    Ok(())
}

/// Excel 365 Place-in-Cell görselleri için `vm` (1-tabanlı) -> `xl/media/*` eşlemesini kurar:
/// `xl/metadata.xml` -> `xl/richData/rdrichvalue.xml` (+ opsiyonel `rdrichvaluestructure.xml`)
/// -> `xl/richData/richValueRel.xml` -> `xl/richData/_rels/richValueRel.xml.rels`.
fn load_rich_data_image_map(
    archive: &mut ZipArchive<BufReader<File>>,
    budget: &mut DecompressBudget,
) -> Result<std::collections::HashMap<usize, String>, IoError> {
    let mut map = std::collections::HashMap::new();
    let Some(meta_path) = find_archive_entry_name(archive, "xl/metadata.xml") else {
        return Ok(map);
    };
    let Some(rel_xml_path) = find_archive_entry_name(archive, "xl/richData/richValueRel.xml")
    else {
        return Ok(map);
    };
    let Some(rel_rels_path) =
        find_archive_entry_name(archive, "xl/richData/_rels/richValueRel.xml.rels")
    else {
        return Ok(map);
    };
    let Some(rv_xml_path) = find_archive_entry_name(archive, "xl/richData/rdrichvalue.xml") else {
        return Ok(map);
    };

    // 1. xl/metadata.xml: vm (1-based) -> rdrichvalue index (0-based)
    let vm_to_rv = {
        let entry = archive.by_name(&meta_path)?;
        let bounded = BudgetedReader::new(entry, MAX_XLSX_XML_ENTRY_BYTES, budget, &meta_path);
        parse_metadata_vm_to_rv(BufReader::new(bounded))?
    };
    if vm_to_rv.is_empty() {
        return Ok(map);
    }

    // 2. Opsiyonel xl/richData/rdrichvaluestructure.xml: structure idx -> LocalImageIdentifier key idx
    let struct_img_key_idx = if let Some(struct_path) =
        find_archive_entry_name(archive, "xl/richData/rdrichvaluestructure.xml")
    {
        let entry = archive.by_name(&struct_path)?;
        let bounded = BudgetedReader::new(entry, MAX_XLSX_XML_ENTRY_BYTES, budget, &struct_path);
        Some(parse_rich_value_structures(BufReader::new(bounded))?)
    } else {
        None
    };

    // 3. xl/richData/rdrichvalue.xml: rv index -> richValueRel index (0-based)
    let rv_to_rel_idx = {
        let entry = archive.by_name(&rv_xml_path)?;
        let bounded = BudgetedReader::new(entry, MAX_XLSX_XML_ENTRY_BYTES, budget, &rv_xml_path);
        parse_rich_values_image_rel_idx(BufReader::new(bounded), struct_img_key_idx.as_deref())?
    };
    if rv_to_rel_idx.is_empty() {
        return Ok(map);
    }

    // 4. xl/richData/richValueRel.xml: rel index -> r:id
    let rel_rids = {
        let entry = archive.by_name(&rel_xml_path)?;
        let bounded = BudgetedReader::new(entry, MAX_XLSX_XML_ENTRY_BYTES, budget, &rel_xml_path);
        parse_rich_value_rels(BufReader::new(bounded))?
    };

    // 5. xl/richData/_rels/richValueRel.xml.rels: r:id -> xl/media/*
    let rel_targets = {
        let entry = archive.by_name(&rel_rels_path)?;
        let bounded =
            BudgetedReader::new(entry, MAX_XLSX_XML_ENTRY_BYTES, budget, &rel_rels_path);
        parse_sheet_rels(BufReader::new(bounded))?
    };
    let rel_dir = rel_xml_path
        .rsplit_once('/')
        .map(|(d, _)| d)
        .unwrap_or("xl/richData");
    let rid_to_target: std::collections::HashMap<String, String> = rel_targets
        .into_iter()
        .map(|(id, tgt)| (id, resolve_ooxml_relative_target(rel_dir, &tgt)))
        .collect();

    for (vm_1based, rv_idx) in vm_to_rv {
        let Some(Some(rel_idx)) = rv_to_rel_idx.get(rv_idx) else {
            continue;
        };
        let Some(rid) = rel_rids.get(*rel_idx) else {
            continue;
        };
        if let Some(target_path) = rid_to_target.get(rid) {
            map.insert(vm_1based, target_path.clone());
        }
    }

    Ok(map)
}

fn attach_rich_data_cell_images(
    archive: &mut ZipArchive<BufReader<File>>,
    vm_cells: &[(usize, usize, usize)],
    vm_to_media: &std::collections::HashMap<usize, String>,
    sheet: &mut Sheet,
    budget: &mut DecompressBudget,
) -> Result<(), IoError> {
    for &(row, col, vm) in vm_cells {
        let Some(media_path) = vm_to_media.get(&vm) else {
            continue;
        };
        let Some(actual_media) = find_archive_entry_name(archive, media_path) else {
            continue;
        };
        let raw_ext = filename_ext_lower(&actual_media);
        let known_ext = is_supported_image_ext(&raw_ext);
        if budget.images_loaded >= MAX_XLSX_IMAGES {
            return Err(IoError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "Çalışma kitabındaki görsel sayısı güvenli sınırı ({MAX_XLSX_IMAGES}) aşıyor"
                ),
            )));
        }

        let mut bytes = Vec::new();
        {
            let me = archive.by_name(&actual_media)?;
            let mut bounded =
                BudgetedReader::new(me, MAX_XLSX_IMAGE_ENTRY_BYTES, budget, &actual_media);
            bounded.read_to_end(&mut bytes)?;
        }
        if bytes.is_empty() {
            continue;
        }
        let final_ext = if known_ext {
            raw_ext
        } else if let Some(sniffed) = sniff_image_ext_from_bytes(&bytes) {
            sniffed.to_string()
        } else {
            continue;
        };

        budget.images_loaded += 1;
        let name = actual_media
            .rsplit('/')
            .next()
            .unwrap_or("cell_image")
            .to_string();
        let anchor_row = row.min(anvilgrid_core::EXCEL_MAX_ROWS - 1);
        let anchor_col = col.min(anvilgrid_core::EXCEL_MAX_COLS - 1);
        let width_px = (sheet.col_width(anchor_col).round() as u32).clamp(64, 320);
        let height_px = (sheet.row_height(anchor_row).round() as u32).clamp(48, 240);
        sheet.images.push(anvilgrid_core::EmbeddedImage {
            name,
            ext: final_ext,
            anchor_row,
            anchor_col,
            width_px,
            height_px,
            bytes,
        });
    }
    Ok(())
}

/// `xl/metadata.xml` dosyasından 1-tabanlı `vm` -> 0-tabanlı `rdrichvalue.xml` `<rv>` indeksi eşlemesini okur.
fn parse_metadata_vm_to_rv<R: Read>(
    reader: BufReader<R>,
) -> Result<std::collections::HashMap<usize, usize>, IoError> {
    let mut xml = Reader::from_reader(reader);
    let mut buf = Vec::with_capacity(2048);

    let mut in_meta_types = false;
    let mut meta_type_idx = 0usize;
    let mut rich_type_indices: AHashSet<usize> = AHashSet::new();

    let mut in_future_rich = false;
    let mut in_future_bk = false;
    let mut cur_future_rv: Option<usize> = None;
    let mut future_rv_indices: Vec<Option<usize>> = Vec::new();

    let mut in_value_meta = false;
    let mut in_value_bk = false;
    let mut cur_vm_rc: Option<(usize, usize)> = None;
    let mut value_meta_entries: Vec<Option<(usize, usize)>> = Vec::new();

    loop {
        match xml.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => match e.local_name().as_ref() {
                b"metadataTypes" => in_meta_types = true,
                b"metadataType" if in_meta_types => {
                    meta_type_idx += 1;
                    if attr_str(e, b"name")
                        .is_some_and(|n| n.eq_ignore_ascii_case("XLRICHVALUE"))
                    {
                        rich_type_indices.insert(meta_type_idx);
                    }
                }
                b"futureMetadata" => {
                    in_future_rich = attr_str(e, b"name")
                        .is_some_and(|n| n.eq_ignore_ascii_case("XLRICHVALUE"));
                }
                b"bk" if in_future_rich => {
                    in_future_bk = true;
                    cur_future_rv = None;
                }
                b"rvb" if in_future_bk => {
                    if let Some(i) = attr_usize(e, b"i") {
                        cur_future_rv = Some(i);
                    }
                }
                b"valueMetadata" => in_value_meta = true,
                b"bk" if in_value_meta => {
                    in_value_bk = true;
                    cur_vm_rc = None;
                }
                b"rc" if in_value_bk => {
                    if let (Some(t), Some(v)) = (attr_usize(e, b"t"), attr_usize(e, b"v")) {
                        if rich_type_indices.is_empty() || rich_type_indices.contains(&t) {
                            cur_vm_rc = Some((t, v));
                        }
                    }
                }
                _ => {}
            },
            Ok(Event::Empty(ref e)) => match e.local_name().as_ref() {
                b"metadataType" if in_meta_types => {
                    meta_type_idx += 1;
                    if attr_str(e, b"name")
                        .is_some_and(|n| n.eq_ignore_ascii_case("XLRICHVALUE"))
                    {
                        rich_type_indices.insert(meta_type_idx);
                    }
                }
                b"rvb" if in_future_bk => {
                    if let Some(i) = attr_usize(e, b"i") {
                        cur_future_rv = Some(i);
                    }
                }
                b"rc" if in_value_bk => {
                    if let (Some(t), Some(v)) = (attr_usize(e, b"t"), attr_usize(e, b"v")) {
                        if rich_type_indices.is_empty() || rich_type_indices.contains(&t) {
                            cur_vm_rc = Some((t, v));
                        }
                    }
                }
                b"bk" if in_future_rich => {
                    future_rv_indices.push(None);
                }
                b"bk" if in_value_meta => {
                    value_meta_entries.push(None);
                }
                _ => {}
            },
            Ok(Event::End(ref e)) => match e.local_name().as_ref() {
                b"metadataTypes" => in_meta_types = false,
                b"futureMetadata" => in_future_rich = false,
                b"bk" if in_future_bk => {
                    in_future_bk = false;
                    future_rv_indices.push(cur_future_rv.take());
                }
                b"valueMetadata" => in_value_meta = false,
                b"bk" if in_value_bk => {
                    in_value_bk = false;
                    value_meta_entries.push(cur_vm_rc.take());
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(quick_xml::Error::Io(ioe)) => {
                return Err(IoError::Io(std::io::Error::new(
                    ioe.kind(),
                    ioe.to_string(),
                )))
            }
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    let mut out = std::collections::HashMap::new();
    for (idx0, entry) in value_meta_entries.into_iter().enumerate() {
        let Some((_t, v)) = entry else {
            continue;
        };
        let rv_idx = if !future_rv_indices.is_empty() {
            match future_rv_indices.get(v).copied().flatten() {
                Some(rv) => rv,
                None => continue,
            }
        } else {
            v
        };
        out.insert(idx0 + 1, rv_idx);
    }
    Ok(out)
}

/// `xl/richData/rdrichvaluestructure.xml` içinden her `<s>` yapısının `LocalImageIdentifier` anahtar indeksini çıkarır.
fn parse_rich_value_structures<R: Read>(reader: BufReader<R>) -> Result<Vec<Option<usize>>, IoError> {
    let mut xml = Reader::from_reader(reader);
    let mut buf = Vec::with_capacity(1024);
    let mut out: Vec<Option<usize>> = Vec::new();
    let mut in_s = false;
    let mut key_idx = 0usize;
    let mut found_img_key: Option<usize> = None;

    loop {
        match xml.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => match e.local_name().as_ref() {
                b"s" => {
                    in_s = true;
                    key_idx = 0;
                    found_img_key = None;
                }
                b"k" if in_s => {
                    if let Some(n) = attr_str(e, b"n") {
                        let low = n.to_ascii_lowercase();
                        if low.contains("localimageidentifier") || low.starts_with("_rvrel:") {
                            found_img_key = Some(key_idx);
                        }
                    }
                    key_idx += 1;
                }
                _ => {}
            },
            Ok(Event::Empty(ref e)) => match e.local_name().as_ref() {
                b"s" => out.push(None),
                b"k" if in_s => {
                    if let Some(n) = attr_str(e, b"n") {
                        let low = n.to_ascii_lowercase();
                        if low.contains("localimageidentifier") || low.starts_with("_rvrel:") {
                            found_img_key = Some(key_idx);
                        }
                    }
                    key_idx += 1;
                }
                _ => {}
            },
            Ok(Event::End(ref e)) => {
                if e.local_name().as_ref() == b"s" && in_s {
                    in_s = false;
                    out.push(found_img_key.take());
                }
            }
            Ok(Event::Eof) => break,
            Err(quick_xml::Error::Io(ioe)) => {
                return Err(IoError::Io(std::io::Error::new(
                    ioe.kind(),
                    ioe.to_string(),
                )))
            }
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}

/// `xl/richData/rdrichvalue.xml` içindeki her `<rv>` için yerel görsel ilişki indeksini (`richValueRel.xml`) okur.
fn parse_rich_values_image_rel_idx<R: Read>(
    reader: BufReader<R>,
    struct_img_keys: Option<&[Option<usize>]>,
) -> Result<Vec<Option<usize>>, IoError> {
    let mut xml = Reader::from_reader(reader);
    let mut buf = Vec::with_capacity(2048);
    let mut out: Vec<Option<usize>> = Vec::new();
    let mut in_rv = false;
    let mut cur_s = 0usize;
    let mut cur_vals: Vec<String> = Vec::new();
    let mut in_v = false;
    let mut v_buf = String::new();

    loop {
        match xml.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => match e.local_name().as_ref() {
                b"rv" => {
                    in_rv = true;
                    cur_s = attr_usize(e, b"s").unwrap_or(0);
                    cur_vals.clear();
                }
                b"v" if in_rv => {
                    in_v = true;
                    v_buf.clear();
                }
                _ => {}
            },
            Ok(Event::Empty(ref e)) => match e.local_name().as_ref() {
                b"rv" => out.push(None),
                b"v" if in_rv => cur_vals.push(String::new()),
                _ => {}
            },
            Ok(Event::Text(ref e)) if in_v => {
                if let Ok(t) = e.unescape() {
                    v_buf.push_str(&t);
                }
            }
            Ok(Event::End(ref e)) => match e.local_name().as_ref() {
                b"v" if in_v => {
                    in_v = false;
                    cur_vals.push(std::mem::take(&mut v_buf));
                }
                b"rv" if in_rv => {
                    in_rv = false;
                    let key_idx_opt = match struct_img_keys {
                        Some(structs) => structs.get(cur_s).copied().flatten(),
                        None => Some(0),
                    };
                    let rel_idx = key_idx_opt
                        .and_then(|ki| cur_vals.get(ki))
                        .and_then(|s| s.trim().parse::<usize>().ok());
                    out.push(rel_idx);
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(quick_xml::Error::Io(ioe)) => {
                return Err(IoError::Io(std::io::Error::new(
                    ioe.kind(),
                    ioe.to_string(),
                )))
            }
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}

/// `xl/richData/richValueRel.xml` içinden sıralı `<rel r:id="..."/>` kimliklerini okur.
fn parse_rich_value_rels<R: Read>(reader: BufReader<R>) -> Result<Vec<String>, IoError> {
    let mut xml = Reader::from_reader(reader);
    let mut buf = Vec::with_capacity(1024);
    let mut out = Vec::new();
    loop {
        match xml.read_event_into(&mut buf) {
            Ok(Event::Empty(ref e)) | Ok(Event::Start(ref e))
                if e.local_name().as_ref() == b"rel" =>
            {
                if let Some(rid) = attr_str_local(e, b"id") {
                    out.push(rid);
                }
            }
            Ok(Event::Eof) => break,
            Err(quick_xml::Error::Io(ioe)) => {
                return Err(IoError::Io(std::io::Error::new(
                    ioe.kind(),
                    ioe.to_string(),
                )))
            }
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}

fn parse_comments_xml<R: Read>(reader: BufReader<R>, sheet: &mut Sheet) -> Result<(), IoError> {
    let mut xml = Reader::from_reader(reader);
    xml.config_mut().trim_text(false);
    let mut buf = Vec::with_capacity(2048);
    let mut cur_coord: Option<(usize, usize)> = None;
    let mut in_t = false;
    let mut cur_text = String::new();
    loop {
        match xml.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => match e.local_name().as_ref() {
                b"comment" => {
                    cur_coord = attr_str(e, b"ref").and_then(|r| parse_a1_ref(&r));
                    cur_text.clear();
                }
                b"t" if cur_coord.is_some() => {
                    in_t = true;
                }
                _ => {}
            },
            Ok(Event::Text(ref e)) if in_t => {
                if let Ok(t) = e.unescape() {
                    cur_text.push_str(&t);
                }
            }
            Ok(Event::End(ref e)) => match e.local_name().as_ref() {
                b"t" => in_t = false,
                b"comment" => {
                    if let Some((r, c)) = cur_coord.take() {
                        if !cur_text.is_empty() {
                            sheet
                                .comments
                                .insert((r as u32, c as u32), std::mem::take(&mut cur_text));
                        }
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(quick_xml::Error::Io(ioe)) => {
                return Err(IoError::Io(std::io::Error::new(
                    ioe.kind(),
                    ioe.to_string(),
                )))
            }
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(())
}

#[derive(Default)]
struct AltContentFrame {
    in_choice: bool,
    in_fallback: bool,
    choice_yielded_blip: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AnchorKind {
    TwoCell,
    OneCell,
    Absolute,
}

/// `<xdr:twoCellAnchor>`, `<xdr:oneCellAnchor>` ve `<xdr:absoluteAnchor>` içinden
/// görsel yerleşimlerini (`r:embed` -> `DrawingAnchor`) okur ve `<mc:AlternateContent>`
/// (`Choice` / `Fallback`) içindeki kopya görselleri tekilleştirir.
fn parse_drawing_anchors<R: Read>(reader: BufReader<R>) -> Result<ParsedDrawingAnchors, IoError> {
    let mut xml = Reader::from_reader(reader);
    let mut buf = Vec::with_capacity(2048);
    let mut out = ParsedDrawingAnchors::default();

    let mut alt_stack: Vec<AltContentFrame> = Vec::new();
    let mut anchor_kind: Option<AnchorKind> = None;
    let mut in_from = false;
    let mut in_to = false;
    let mut in_col = false;
    let mut in_row = false;
    let mut sp_pr_depth: usize = 0;

    let mut from_row = 1usize;
    let mut from_col = 1usize;
    let mut to_row = 5usize;
    let mut to_col = 3usize;
    let mut has_to = false;
    let mut pos_x: u64 = 0;
    let mut pos_y: u64 = 0;
    let mut anchor_ext_cx: Option<u64> = None;
    let mut anchor_ext_cy: Option<u64> = None;
    let mut shape_ext_cx: Option<u64> = None;
    let mut shape_ext_cy: Option<u64> = None;
    let mut embed_rid: Option<String> = None;
    let mut num_buf = String::new();

    let is_skipping_fallback =
        |stack: &[AltContentFrame]| stack.iter().any(|f| f.in_fallback && f.choice_yielded_blip);

    loop {
        match xml.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => match e.local_name().as_ref() {
                b"AlternateContent" => {
                    alt_stack.push(AltContentFrame::default());
                }
                b"Choice" => {
                    if let Some(top) = alt_stack.last_mut() {
                        top.in_choice = true;
                        top.in_fallback = false;
                    }
                }
                b"Fallback" => {
                    if let Some(top) = alt_stack.last_mut() {
                        top.in_fallback = true;
                        top.in_choice = false;
                    }
                }
                b"twoCellAnchor" | b"oneCellAnchor" | b"absoluteAnchor" => {
                    anchor_kind = Some(match e.local_name().as_ref() {
                        b"twoCellAnchor" => AnchorKind::TwoCell,
                        b"oneCellAnchor" => AnchorKind::OneCell,
                        _ => AnchorKind::Absolute,
                    });
                    in_from = false;
                    in_to = false;
                    sp_pr_depth = 0;
                    from_row = 1;
                    from_col = 1;
                    to_row = 5;
                    to_col = 3;
                    has_to = false;
                    pos_x = 0;
                    pos_y = 0;
                    anchor_ext_cx = None;
                    anchor_ext_cy = None;
                    shape_ext_cx = None;
                    shape_ext_cy = None;
                    embed_rid = None;
                }
                b"spPr" if anchor_kind.is_some() => {
                    sp_pr_depth += 1;
                }
                b"from" if anchor_kind.is_some() => in_from = true,
                b"to" if anchor_kind.is_some() => {
                    in_to = true;
                    has_to = true;
                }
                b"col" if in_from || in_to => {
                    in_col = true;
                    num_buf.clear();
                }
                b"row" if in_from || in_to => {
                    in_row = true;
                    num_buf.clear();
                }
                b"pos" if anchor_kind == Some(AnchorKind::Absolute) && sp_pr_depth == 0 => {
                    if let Some(x) = attr_i64(e, b"x") {
                        pos_x = x.max(0) as u64;
                    }
                    if let Some(y) = attr_i64(e, b"y") {
                        pos_y = y.max(0) as u64;
                    }
                }
                b"ext" if anchor_kind.is_some() => {
                    let cx = attr_u64(e, b"cx").filter(|&v| v > 0);
                    let cy = attr_u64(e, b"cy").filter(|&v| v > 0);
                    if sp_pr_depth == 0 {
                        if cx.is_some() {
                            anchor_ext_cx = cx;
                        }
                        if cy.is_some() {
                            anchor_ext_cy = cy;
                        }
                    } else {
                        if cx.is_some() && shape_ext_cx.is_none() {
                            shape_ext_cx = cx;
                        }
                        if cy.is_some() && shape_ext_cy.is_none() {
                            shape_ext_cy = cy;
                        }
                    }
                }
                b"blip" if anchor_kind.is_some() => {
                    if let Some(r) = attr_str_local(e, b"embed") {
                        if is_skipping_fallback(&alt_stack) {
                            out.skipped_fallback_rids.insert(r);
                        } else {
                            if embed_rid.is_none() {
                                embed_rid = Some(r);
                            }
                            for frame in &mut alt_stack {
                                if frame.in_choice {
                                    frame.choice_yielded_blip = true;
                                }
                            }
                        }
                    }
                }
                _ => {}
            },
            Ok(Event::Empty(ref e)) => match e.local_name().as_ref() {
                b"pos" if anchor_kind == Some(AnchorKind::Absolute) && sp_pr_depth == 0 => {
                    if let Some(x) = attr_i64(e, b"x") {
                        pos_x = x.max(0) as u64;
                    }
                    if let Some(y) = attr_i64(e, b"y") {
                        pos_y = y.max(0) as u64;
                    }
                }
                b"ext" if anchor_kind.is_some() => {
                    let cx = attr_u64(e, b"cx").filter(|&v| v > 0);
                    let cy = attr_u64(e, b"cy").filter(|&v| v > 0);
                    if sp_pr_depth == 0 {
                        if cx.is_some() {
                            anchor_ext_cx = cx;
                        }
                        if cy.is_some() {
                            anchor_ext_cy = cy;
                        }
                    } else {
                        if cx.is_some() && shape_ext_cx.is_none() {
                            shape_ext_cx = cx;
                        }
                        if cy.is_some() && shape_ext_cy.is_none() {
                            shape_ext_cy = cy;
                        }
                    }
                }
                b"blip" if anchor_kind.is_some() => {
                    if let Some(r) = attr_str_local(e, b"embed") {
                        if is_skipping_fallback(&alt_stack) {
                            out.skipped_fallback_rids.insert(r);
                        } else {
                            if embed_rid.is_none() {
                                embed_rid = Some(r);
                            }
                            for frame in &mut alt_stack {
                                if frame.in_choice {
                                    frame.choice_yielded_blip = true;
                                }
                            }
                        }
                    }
                }
                _ => {}
            },
            Ok(Event::Text(ref e)) if in_col || in_row => {
                if let Ok(t) = e.unescape() {
                    num_buf.push_str(&t);
                }
            }
            Ok(Event::End(ref e)) => match e.local_name().as_ref() {
                b"AlternateContent" => {
                    alt_stack.pop();
                }
                b"Choice" => {
                    if let Some(top) = alt_stack.last_mut() {
                        top.in_choice = false;
                    }
                }
                b"Fallback" => {
                    if let Some(top) = alt_stack.last_mut() {
                        top.in_fallback = false;
                    }
                }
                b"spPr" if sp_pr_depth > 0 => {
                    sp_pr_depth -= 1;
                }
                b"col" if in_col => {
                    in_col = false;
                    if let Ok(v) = num_buf.trim().parse::<usize>() {
                        if in_from {
                            from_col = v;
                        } else if in_to {
                            to_col = v;
                        }
                    }
                }
                b"row" if in_row => {
                    in_row = false;
                    if let Ok(v) = num_buf.trim().parse::<usize>() {
                        if in_from {
                            from_row = v;
                        } else if in_to {
                            to_row = v;
                        }
                    }
                }
                b"from" => in_from = false,
                b"to" => in_to = false,
                b"twoCellAnchor" | b"oneCellAnchor" | b"absoluteAnchor" => {
                    if let (Some(kind), Some(rid)) = (anchor_kind.take(), embed_rid.take()) {
                        if !is_skipping_fallback(&alt_stack) {
                            let ext_cx = anchor_ext_cx.or(shape_ext_cx);
                            let ext_cy = anchor_ext_cy.or(shape_ext_cy);
                            let anchor = match kind {
                                AnchorKind::TwoCell => DrawingAnchor::TwoCell {
                                    from_row,
                                    from_col,
                                    to_row: if has_to {
                                        to_row
                                    } else {
                                        from_row.saturating_add(7)
                                    },
                                    to_col: if has_to {
                                        to_col
                                    } else {
                                        from_col.saturating_add(3)
                                    },
                                },
                                AnchorKind::OneCell => DrawingAnchor::OneCell {
                                    from_row,
                                    from_col,
                                    ext_cx,
                                    ext_cy,
                                },
                                AnchorKind::Absolute => DrawingAnchor::Absolute {
                                    pos_x,
                                    pos_y,
                                    ext_cx,
                                    ext_cy,
                                },
                            };
                            out.entries.push((rid, anchor));
                        }
                    } else {
                        anchor_kind = None;
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(quick_xml::Error::Io(ioe)) => {
                return Err(IoError::Io(std::io::Error::new(
                    ioe.kind(),
                    ioe.to_string(),
                )))
            }
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}

/// `xl/charts/chart*.xml` dosyasından temel `ChartSpec` (tür, başlık, kategori ve değer aralığı) okur.
fn parse_chart_xml<R: Read>(reader: BufReader<R>) -> Result<Option<ChartSpec>, IoError> {
    let mut xml = Reader::from_reader(reader);
    let mut buf = Vec::with_capacity(2048);
    let mut kind: Option<ChartKind> = None;
    let mut title = String::new();
    let mut cat_f = String::new();
    let mut val_f = String::new();

    let mut in_title = false;
    let mut in_title_t = false;
    let mut in_cat = false;
    let mut in_val = false;
    let mut in_f = false;

    loop {
        match xml.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => match e.local_name().as_ref() {
                b"barChart" | b"bar3DChart" => {
                    if kind.is_none() {
                        kind = Some(ChartKind::Bar);
                    }
                }
                b"lineChart" | b"line3DChart" | b"areaChart" => {
                    if kind.is_none() {
                        kind = Some(ChartKind::Line);
                    }
                }
                b"pieChart" | b"pie3DChart" | b"doughnutChart" => {
                    if kind.is_none() {
                        kind = Some(ChartKind::Pie);
                    }
                }
                b"title" => in_title = true,
                b"t" | b"v" if in_title => in_title_t = true,
                b"cat" => in_cat = true,
                b"val" => in_val = true,
                b"f" if in_cat || in_val => in_f = true,
                _ => {}
            },
            Ok(Event::Text(ref e)) => {
                if in_title_t {
                    if let Ok(t) = e.unescape() {
                        title.push_str(&t);
                    }
                } else if in_f {
                    if let Ok(t) = e.unescape() {
                        if in_cat && cat_f.is_empty() {
                            cat_f.push_str(&t);
                        } else if in_val && val_f.is_empty() {
                            val_f.push_str(&t);
                        }
                    }
                }
            }
            Ok(Event::End(ref e)) => match e.local_name().as_ref() {
                b"title" => {
                    in_title = false;
                    in_title_t = false;
                }
                b"t" | b"v" if in_title_t => in_title_t = false,
                b"cat" => in_cat = false,
                b"val" => in_val = false,
                b"f" => in_f = false,
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(quick_xml::Error::Io(ioe)) => {
                return Err(IoError::Io(std::io::Error::new(
                    ioe.kind(),
                    ioe.to_string(),
                )))
            }
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    let parsed_cat = parse_print_area_formula(&cat_f).map(|(_, b)| b);
    let parsed_val = parse_print_area_formula(&val_f).map(|(_, b)| b);
    let Some(kind) = kind else {
        return Ok(None);
    };
    let (r0, label_col, r1, value_col) = match (parsed_cat, parsed_val) {
        (Some((cr0, cc0, cr1, _)), Some((vr0, vc0, vr1, _))) => {
            (cr0.min(vr0), cc0, cr1.max(vr1), vc0)
        }
        (None, Some((vr0, vc0, vr1, _))) => (vr0, vc0.saturating_sub(1), vr1, vc0),
        (Some((cr0, cc0, cr1, _)), None) => (cr0, cc0, cr1, cc0 + 1),
        (None, None) => return Ok(None),
    };
    let clean_title = title.trim();
    Ok(Some(ChartSpec {
        title: if clean_title.is_empty() {
            "Grafik".to_string()
        } else {
            clean_title.to_string()
        },
        kind,
        label_col,
        value_col,
        r0,
        r1,
        linked_pivot: false,
    }))
}

fn parse_table_xml<R: Read>(
    reader: BufReader<R>,
) -> Result<Option<(anvilgrid_core::TableSpec, Vec<(usize, ColumnFilterRule)>)>, IoError> {
    let mut xml = Reader::from_reader(reader);
    let mut buf = Vec::new();
    let mut name = String::new();
    let mut range: Option<(usize, usize, usize, usize)> = None;
    let mut style_name = "TableStyleMedium2".to_string();
    let mut has_filter = false;

    let mut in_autofilter = false;
    let mut af_start_col: Option<usize> = None;
    let mut cur_filter_col: Option<usize> = None;
    let mut in_filters = false;
    let mut cur_filter_vals: AHashSet<String> = AHashSet::new();
    let mut cur_filter_blanks = false;
    let mut in_custom_filters = false;
    let mut cur_custom_and = false;
    let mut cur_custom_conds: Vec<(String, String)> = Vec::new();
    let mut parsed_rules: Vec<(usize, ColumnFilterRule)> = Vec::new();

    loop {
        match xml.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => match e.local_name().as_ref() {
                b"table" => {
                    name = attr_str(e, b"displayName")
                        .or_else(|| attr_str(e, b"name"))
                        .unwrap_or_else(|| "Tablo1".to_string());
                    if let Some(rstr) = attr_str(e, b"ref") {
                        range = parse_sqref_first(&rstr);
                    }
                }
                b"autoFilter" => {
                    has_filter = true;
                    in_autofilter = true;
                    if let Some(ref_str) = attr_str(e, b"ref") {
                        let first_part = ref_str.split(':').next().unwrap_or(&ref_str);
                        if let Some((_, c)) = parse_a1_ref(first_part) {
                            af_start_col = Some(c);
                        }
                    }
                }
                b"filterColumn" if in_autofilter => {
                    let base_c = af_start_col
                        .or_else(|| range.map(|(_, c0, _, _)| c0))
                        .unwrap_or(0);
                    cur_filter_col = attr_usize(e, b"colId").map(|id| base_c + id);
                    cur_filter_vals.clear();
                    cur_filter_blanks = false;
                    cur_custom_conds.clear();
                }
                b"filters" if in_autofilter && cur_filter_col.is_some() => {
                    in_filters = true;
                    cur_filter_vals.clear();
                    cur_filter_blanks = attr_str(e, b"blank").as_deref() == Some("1");
                }
                b"filter" if in_filters => {
                    if let Some(val) = attr_str(e, b"val") {
                        cur_filter_vals.insert(val);
                    }
                }
                b"customFilters" if in_autofilter && cur_filter_col.is_some() => {
                    in_custom_filters = true;
                    cur_custom_and = attr_str(e, b"and").as_deref() == Some("1");
                    cur_custom_conds.clear();
                }
                b"customFilter" if in_custom_filters => {
                    let op = attr_str(e, b"operator").unwrap_or_else(|| "equal".to_string());
                    let val = attr_str(e, b"val").unwrap_or_default();
                    cur_custom_conds.push((op, val));
                }
                b"tableStyleInfo" => {
                    if let Some(sn) = attr_str(e, b"name") {
                        style_name = sn;
                    }
                }
                _ => {}
            },
            Ok(Event::Empty(ref e)) => match e.local_name().as_ref() {
                b"table" => {
                    name = attr_str(e, b"displayName")
                        .or_else(|| attr_str(e, b"name"))
                        .unwrap_or_else(|| "Tablo1".to_string());
                    if let Some(rstr) = attr_str(e, b"ref") {
                        range = parse_sqref_first(&rstr);
                    }
                }
                b"autoFilter" => {
                    has_filter = true;
                }
                b"filters" if in_autofilter && cur_filter_col.is_some() => {
                    if attr_str(e, b"blank").as_deref() == Some("1") {
                        if let Some(col) = cur_filter_col {
                            parsed_rules.push((
                                col,
                                ColumnFilterRule {
                                    allowed_values: Some(AHashSet::new()),
                                    include_blanks: true,
                                    condition: None,
                                },
                            ));
                        }
                    }
                }
                b"filter" if in_filters => {
                    if let Some(val) = attr_str(e, b"val") {
                        cur_filter_vals.insert(val);
                    }
                }
                b"customFilter" if in_custom_filters => {
                    let op = attr_str(e, b"operator").unwrap_or_else(|| "equal".to_string());
                    let val = attr_str(e, b"val").unwrap_or_default();
                    cur_custom_conds.push((op, val));
                }
                b"dynamicFilter" if in_autofilter && cur_filter_col.is_some() => {
                    if let Some(col) = cur_filter_col {
                        let cond = match attr_str(e, b"type").as_deref() {
                            Some("aboveAverage") => Some(FilterCondition::AboveAverage),
                            Some("belowAverage") => Some(FilterCondition::BelowAverage),
                            _ => None,
                        };
                        if let Some(c) = cond {
                            parsed_rules.push((
                                col,
                                ColumnFilterRule {
                                    allowed_values: None,
                                    include_blanks: false,
                                    condition: Some(c),
                                },
                            ));
                        }
                    }
                }
                b"tableStyleInfo" => {
                    if let Some(sn) = attr_str(e, b"name") {
                        style_name = sn;
                    }
                }
                _ => {}
            },
            Ok(Event::End(ref e)) => match e.local_name().as_ref() {
                b"filters" if in_filters => {
                    in_filters = false;
                    if let Some(col) = cur_filter_col {
                        if !cur_filter_vals.is_empty() || cur_filter_blanks {
                            parsed_rules.push((
                                col,
                                ColumnFilterRule {
                                    allowed_values: Some(std::mem::take(&mut cur_filter_vals)),
                                    include_blanks: cur_filter_blanks,
                                    condition: None,
                                },
                            ));
                        }
                    }
                }
                b"customFilters" if in_custom_filters => {
                    in_custom_filters = false;
                    if let Some(col) = cur_filter_col {
                        if let Some(cond) =
                            parse_ooxml_custom_filters(&cur_custom_conds, cur_custom_and)
                        {
                            parsed_rules.push((
                                col,
                                ColumnFilterRule {
                                    allowed_values: None,
                                    include_blanks: false,
                                    condition: Some(cond),
                                },
                            ));
                        }
                    }
                    cur_custom_conds.clear();
                }
                b"filterColumn" if in_autofilter => {
                    cur_filter_col = None;
                }
                b"autoFilter" if in_autofilter => {
                    in_autofilter = false;
                    cur_filter_col = None;
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(quick_xml::Error::Io(ioe)) => {
                return Err(IoError::Io(std::io::Error::new(
                    ioe.kind(),
                    ioe.to_string(),
                )))
            }
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    let Some((r0, c0, r1, c1)) = range else {
        return Ok(None);
    };
    Ok(Some((
        anvilgrid_core::TableSpec {
            name,
            r0,
            c0,
            r1,
            c1,
            style_name,
            has_filter,
        },
        parsed_rules,
    )))
}

/// MS Excel `<f t="shared" si="N"/>` takipçi hücreleri için ana formüldeki göreli A1 başvurularını `(dr, dc)` kaydırır.
fn shift_a1_refs_for_shared(formula: &str, dr: isize, dc: isize) -> String {
    if dr == 0 && dc == 0 {
        return formula.to_string();
    }
    let chars: Vec<char> = formula.chars().collect();
    let mut out = String::with_capacity(formula.len() + 8);
    let mut i = 0usize;
    let mut in_str = false;
    let mut in_sq = false;
    while i < chars.len() {
        let ch = chars[i];
        if in_str {
            out.push(ch);
            if ch == '"' {
                if i + 1 < chars.len() && chars[i + 1] == '"' {
                    out.push('"');
                    i += 1;
                } else {
                    in_str = false;
                }
            }
            i += 1;
            continue;
        }
        if in_sq {
            out.push(ch);
            if ch == '\'' {
                in_sq = false;
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            in_str = true;
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == '\'' {
            in_sq = true;
            out.push(ch);
            i += 1;
            continue;
        }
        let prev_ident = i > 0
            && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_' || chars[i - 1] == '.');
        // 1. Tam satır aralığı (`$?2:$?5`) kaydırma
        if !prev_ident && (ch == '$' || ch.is_ascii_digit()) {
            let mut j = i;
            let abs_r1 = if chars[j] == '$' {
                j += 1;
                true
            } else {
                false
            };
            let r1_start = j;
            while j < chars.len() && chars[j].is_ascii_digit() {
                j += 1;
            }
            if j > r1_start && j < chars.len() && chars[j] == ':' {
                let r1_str: String = chars[r1_start..j].iter().collect();
                j += 1; // ':'
                if j < chars.len() && (chars[j] == '$' || chars[j].is_ascii_digit()) {
                    let abs_r2 = if chars[j] == '$' {
                        j += 1;
                        true
                    } else {
                        false
                    };
                    let r2_start = j;
                    while j < chars.len() && chars[j].is_ascii_digit() {
                        j += 1;
                    }
                    let bad_after = j < chars.len()
                        && (chars[j] == '('
                            || chars[j] == '!'
                            || chars[j] == '.'
                            || chars[j] == '$'
                            || chars[j].is_alphanumeric()
                            || chars[j] == '_');
                    if j > r2_start && !bad_after {
                        let r2_str: String = chars[r2_start..j].iter().collect();
                        if let (Ok(r1), Ok(r2)) = (r1_str.parse::<usize>(), r2_str.parse::<usize>()) {
                            if r1 >= 1 && r2 >= 1 {
                                let nr1 = if abs_r1 { (r1 - 1) as isize } else { (r1 - 1) as isize + dr };
                                let nr2 = if abs_r2 { (r2 - 1) as isize } else { (r2 - 1) as isize + dr };
                                if nr1 >= 0 && nr2 >= 0 {
                                    if abs_r1 { out.push('$'); }
                                    out.push_str(&(nr1 as usize + 1).to_string());
                                    out.push(':');
                                    if abs_r2 { out.push('$'); }
                                    out.push_str(&(nr2 as usize + 1).to_string());
                                } else {
                                    out.push_str("#REF!");
                                }
                                i = j;
                                continue;
                            }
                        }
                    }
                }
            }
        }
        // 2. Hücre başvurusu (`$?A$?1`) ve tam sütun aralığı (`$?A:$?B`) kaydırma
        if !prev_ident && (ch == '$' || ch.is_ascii_alphabetic()) {
            let mut j = i;
            let abs_c = if chars[j] == '$' {
                j += 1;
                true
            } else {
                false
            };
            let c_start = j;
            while j < chars.len() && chars[j].is_ascii_alphabetic() && (j - c_start) < 3 {
                j += 1;
            }
            // Tam sütun aralığı: `$?A:$?B`
            if j > c_start && j < chars.len() && chars[j] == ':' {
                let col1_str: String = chars[c_start..j].iter().collect();
                let mut k = j + 1;
                if k < chars.len() && (chars[k] == '$' || chars[k].is_ascii_alphabetic()) {
                    let abs_c2 = if chars[k] == '$' {
                        k += 1;
                        true
                    } else {
                        false
                    };
                    let c2_start = k;
                    while k < chars.len() && chars[k].is_ascii_alphabetic() && (k - c2_start) < 3 {
                        k += 1;
                    }
                    let bad_after = k < chars.len()
                        && (chars[k] == '('
                            || chars[k] == '!'
                            || chars[k] == '$'
                            || chars[k].is_alphanumeric()
                            || chars[k] == '_');
                    if k > c2_start && !bad_after {
                        let col2_str: String = chars[c2_start..k].iter().collect();
                        if let (Some(c1), Some(c2)) = (
                            anvilgrid_core::letters_to_col_index(&col1_str),
                            anvilgrid_core::letters_to_col_index(&col2_str),
                        ) {
                            let nc1 = if abs_c { c1 as isize } else { c1 as isize + dc };
                            let nc2 = if abs_c2 { c2 as isize } else { c2 as isize + dc };
                            if nc1 >= 0 && nc2 >= 0 {
                                if abs_c { out.push('$'); }
                                out.push_str(&anvilgrid_core::col_index_to_letters(nc1 as usize));
                                out.push(':');
                                if abs_c2 { out.push('$'); }
                                out.push_str(&anvilgrid_core::col_index_to_letters(nc2 as usize));
                            } else {
                                out.push_str("#REF!");
                            }
                            i = k;
                            continue;
                        }
                    }
                }
            }
            if j > c_start && j < chars.len() && (chars[j] == '$' || chars[j].is_ascii_digit()) {
                let col_str: String = chars[c_start..j].iter().collect();
                let abs_r = if chars[j] == '$' {
                    j += 1;
                    true
                } else {
                    false
                };
                let r_start = j;
                while j < chars.len() && chars[j].is_ascii_digit() {
                    j += 1;
                }
                let bad_after = j < chars.len()
                    && (chars[j] == '('
                        || chars[j] == '!'
                        || chars[j].is_alphanumeric()
                        || chars[j] == '_');
                if j > r_start && !bad_after {
                    let row_str: String = chars[r_start..j].iter().collect();
                    if let (Some(c0), Ok(r1)) =
                        (anvilgrid_core::letters_to_col_index(&col_str), row_str.parse::<usize>())
                    {
                        if r1 >= 1 {
                            let nc = if abs_c {
                                c0 as isize
                            } else {
                                c0 as isize + dc
                            };
                            let nr = if abs_r {
                                (r1 - 1) as isize
                            } else {
                                (r1 - 1) as isize + dr
                            };
                            if nc >= 0 && nr >= 0 {
                                if abs_c {
                                    out.push('$');
                                }
                                out.push_str(&anvilgrid_core::col_index_to_letters(nc as usize));
                                if abs_r {
                                    out.push('$');
                                }
                                out.push_str(&(nr as usize + 1).to_string());
                            } else {
                                out.push_str("#REF!");
                            }
                            i = j;
                            continue;
                        }
                    }
                }
            }
        }
        out.push(ch);
        i += 1;
    }
    out
}

/// ISO 8601 tarih dizesini (`YYYY-MM-DD` veya `YYYY-MM-DDTHH:MM:SS`) Excel seri gün numarasına çevirir.
fn parse_iso8601_to_excel_serial(s: &str) -> Option<f64> {
    let date_part = s.split('T').next()?;
    let mut parts = date_part.split('-');
    let y: i32 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if !(1..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // Howard Hinnant sivil takvim -> gün sayısı; Excel seri 1 = 1900-01-01 (1900 artık yıl +1 uyumlu)
    let y_adj = if m <= 2 { y - 1 } else { y };
    let era = if y_adj >= 0 { y_adj } else { y_adj - 399 } / 400;
    let yoe = (y_adj - era * 400) as u32;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days_since_epoch = era * 146_097 + doe as i32 - 719_468; // 1970-01-01 = 0
    let serial = days_since_epoch + 25_569; // 1970-01-01 = 25569
    Some(serial as f64)
}
