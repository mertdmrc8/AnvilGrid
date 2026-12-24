use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use quick_xml::events::Event;
use quick_xml::Reader;
use zip::ZipArchive;

use anvilgrid_core::{
    parse_a1_ref, AHashSet, BorderLine, CellBorders, CellStyle, CellValue, ColorRgb,
    ColumnFilterRule, CondFormatKind, CondFormatRule, DataValidation, FilterCondition, HAlign,
    NumberFormat, ScenarioSpec, Sheet, StyleId, ValidationKind, Workbook,
};

use crate::IoError;

struct ParsedStyles {
    /// Maps Excel `cellXfs` index (`s="..."`) -> our interned `StyleId`.
    xf_to_style: Vec<StyleId>,
    /// True if Excel `cellXfs` index represents a date/time format.
    xf_is_date: Vec<bool>,
    /// Differential formats (`<dxfs>`) for Conditional Formatting `(fill_color, font_color)`.
    dxfs: Vec<(Option<ColorRgb>, Option<ColorRgb>)>,
}

/// High-speed streaming `.xlsx` / `.xlsm` reader.
/// Avoids building an XML DOM or dense `Vec<Data>` matrix; streams cells directly into columnar buffers.
pub fn read_xlsx(path: &Path) -> Result<Workbook, IoError> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(BufReader::with_capacity(256 * 1024, file))?;

    let mut wb = Workbook::new_empty();
    wb.sheets.clear();
    wb.file_path = Some(path.to_path_buf());

    // 1. Parse sharedStrings.xml directly into wb.string_pool
    let sst_map = if archive.by_name("xl/sharedStrings.xml").is_ok() {
        let entry = archive.by_name("xl/sharedStrings.xml")?;
        parse_shared_strings(BufReader::with_capacity(256 * 1024, entry), &mut wb)?
    } else {
        Vec::new()
    };

    // 2. Parse styles.xml into wb.style_table
    let parsed_styles = if archive.by_name("xl/styles.xml").is_ok() {
        let entry = archive.by_name("xl/styles.xml")?;
        parse_styles(BufReader::with_capacity(128 * 1024, entry), &mut wb)?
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
        parse_workbook_rels(BufReader::new(entry))?
    } else {
        Vec::new()
    };

    let sheet_entries = if archive.by_name("xl/workbook.xml").is_ok() {
        let entry = archive.by_name("xl/workbook.xml")?;
        parse_workbook_sheets(BufReader::new(entry), &rels, &mut wb)?
    } else {
        vec![("Sayfa1".to_string(), "xl/worksheets/sheet1.xml".to_string(), false)]
    };

    // 4. Stream each worksheet directly into columnar storage
    for (name, xml_path, is_hidden) in sheet_entries {
        let lower = xml_path.to_lowercase();
        let resolved = (0..archive.len()).find_map(|i| {
            let n = archive.name_for_index(i)?;
            if n == xml_path || n.to_lowercase() == lower {
                Some(n.to_string())
            } else {
                None
            }
        });
        let Some(actual_path) = resolved else {
            continue;
        };
        // Varsa sayfa bazlı _rels dosyasını oku (harici köprüler için)
        let rels_path = if let Some((dir_part, fname)) = actual_path.rsplit_once('/') {
            format!("{}/_rels/{}.rels", dir_part, fname)
        } else {
            format!("_rels/{}.rels", actual_path)
        };
        let sheet_rels = if archive.by_name(&rels_path).is_ok() {
            let re = archive.by_name(&rels_path)?;
            parse_sheet_rels(BufReader::new(re))?
        } else {
            Vec::new()
        };
        let entry = archive.by_name(&actual_path)?;
        let mut sheet = parse_worksheet(
            name,
            BufReader::with_capacity(512 * 1024, entry),
            &sst_map,
            &parsed_styles,
            &sheet_rels,
            &mut wb,
        )?;
        sheet.hidden = is_hidden;
        // Varsa sayfanın gerçek Excel Tablolarını (`xl/tables/table*.xml`) ve gömülü görsellerini (`xl/media/*`) yükle!
        load_sheet_tables_and_images(&mut archive, &sheet_rels, &mut sheet);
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
                    let id = wb.string_pool.intern("");
                    sst_map.push(id);
                }
            }
            Ok(Event::End(ref e)) => match e.local_name().as_ref() {
                b"si" => {
                    in_si = false;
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
            Err(e) => return Err(IoError::Xml(e.to_string())),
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
                    if let Some(v) = attr_str(e, b"val").and_then(|s| s.parse::<f32>().ok()) {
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
                    if attr_str(e, b"wrapText").as_deref() == Some("1") {
                        cur_xf_wrap = true;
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
                    );
                    xf_to_style.push(wb.style_table.intern(st));
                    xf_is_date.push(is_date);
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(e) => return Err(IoError::Xml(e.to_string())),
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

fn build_cell_style(
    font: Option<&FontDef>,
    bg_color: Option<ColorRgb>,
    borders: CellBorders,
    num_fmt_id: u32,
    custom_num_fmts: &std::collections::HashMap<u32, String>,
    h_align: HAlign,
    v_align: anvilgrid_core::VAlign,
    wrap_text: bool,
) -> (CellStyle, bool) {
    let mut style = CellStyle {
        bg_color,
        borders,
        h_align,
        v_align,
        wrap_text,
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
        14..=22 | 45..=47 => (NumberFormat::DateTr, true),
        9 | 10 => (NumberFormat::Percent, false),
        1 | 3 => (NumberFormat::Integer, false),
        2 | 4 => (NumberFormat::Decimal2, false),
        _ => {
            if let Some(code) = custom {
                // Tırnaklı sabit metinleri (`"bottle"`, `"added"`) ve `[Red]`/`[$₺-41F]` köşeli bloklarını ayıkla!
                let mut stripped = String::with_capacity(code.len());
                let mut in_q = false;
                let mut in_br = false;
                let mut has_tr_currency_br = false;
                let mut has_usd_currency_br = false;
                let mut br_buf = String::new();
                for ch in code.chars() {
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
                    if ch == '[' {
                        in_br = true;
                        br_buf.clear();
                        continue;
                    }
                    stripped.push(ch);
                }
                let low = stripped.to_lowercase();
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
            Err(e) => return Err(IoError::Xml(e.to_string())),
            _ => {}
        }
        buf.clear();
    }
    Ok(rels)
}

fn parse_workbook_sheets<R: Read>(
    reader: BufReader<R>,
    rels: &[(String, String)],
    wb: &mut Workbook,
) -> Result<Vec<(String, String, bool)>, IoError> {
    let mut xml = Reader::from_reader(reader);
    let mut buf = Vec::with_capacity(2048);
    let mut sheets = Vec::new();
    let mut cur_def_name: Option<String> = None;
    let mut cur_def_val = String::new();
    loop {
        match xml.read_event_into(&mut buf) {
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
                cur_def_val.clear();
            }
            Ok(Event::Text(ref e)) if cur_def_name.is_some() => {
                if let Ok(t) = e.unescape() {
                    cur_def_val.push_str(&t);
                }
            }
            Ok(Event::End(ref e)) if e.local_name().as_ref() == b"definedName" => {
                if let Some(dn) = cur_def_name.take() {
                    // Dahili Excel adlarını (_xlnm.Print_Area vb.) atla, kullanıcı adlarını yükle
                    if !dn.starts_with("_xlnm.") && !cur_def_val.trim().is_empty() {
                        wb.defined_names
                            .insert(dn.trim().to_uppercase(), cur_def_val.trim().to_string());
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(IoError::Xml(e.to_string())),
            _ => {}
        }
        buf.clear();
    }
    Ok(sheets)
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
            Err(e) => return Err(IoError::Xml(e.to_string())),
            _ => {}
        }
        buf.clear();
    }
    Ok(rels)
}

fn parse_worksheet<R: Read>(
    name: String,
    reader: BufReader<R>,
    sst_map: &[u32],
    styles: &ParsedStyles,
    sheet_rels: &[(String, String)],
    wb: &mut Workbook,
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

    loop {
        match xml.read_event_into(&mut buf) {
            Ok(Event::Empty(ref e)) => match e.local_name().as_ref() {
                b"row" => {
                    if let Some(r_1based) = attr_usize(e, b"r") {
                        cur_row = r_1based.saturating_sub(1);
                    }
                    if let Some(ht) = attr_str(e, b"ht").and_then(|s| s.parse::<f32>().ok()) {
                        sheet.set_row_height(cur_row, (ht / 0.75).clamp(14.0, 320.0));
                    }
                    if attr_str(e, b"hidden").as_deref() == Some("1") {
                        sheet.hidden_rows.insert(cur_row as u32);
                    }
                    cur_row += 1;
                }
                b"col" => {
                    if let (Some(min), Some(max)) =
                        (attr_usize(e, b"min"), attr_usize(e, b"max"))
                    {
                        let end = max.min(1024);
                        if let Some(w) = attr_str(e, b"width").and_then(|s| s.parse::<f32>().ok()) {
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
                b"pane" => {
                    if let Some(ys) = attr_str(e, b"ySplit").and_then(|s| s.parse::<f32>().ok()) {
                        sheet.freeze_rows = ys.round().max(0.0) as usize;
                    }
                    if let Some(xs) = attr_str(e, b"xSplit").and_then(|s| s.parse::<f32>().ok()) {
                        sheet.freeze_cols = xs.round().max(0.0) as usize;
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
                    // Empty styled cell
                    let (r, c) = resolve_cell_coords(e, cur_row, &mut next_col);
                    if let Some(xf) = attr_usize(e, b"s") {
                        if let Some(&sid) = styles.xf_to_style.get(xf) {
                            if sid != 0 {
                                sheet.ensure_dimensions(r + 1, c + 1);
                                sheet.styles[c].push_at(r, sid);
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
                    if let Some(ht) = attr_str(e, b"ht").and_then(|s| s.parse::<f32>().ok()) {
                        sheet.set_row_height(cur_row, (ht / 0.75).clamp(14.0, 320.0));
                    }
                    if attr_str(e, b"hidden").as_deref() == Some("1") {
                        sheet.hidden_rows.insert(cur_row as u32);
                    }
                    next_col = 0;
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
                    in_c = true;
                    let (r, c) = resolve_cell_coords(e, cur_row, &mut next_col);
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
                    cur_row += 1;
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
                                    .map(CondFormatKind::GreaterThan),
                                "lessThan" => cur_cf_formulas
                                    .first()
                                    .and_then(|s| s.trim().parse::<f64>().ok())
                                    .map(CondFormatKind::LessThan),
                                "between" => match (
                                    cur_cf_formulas.first().and_then(|s| s.trim().parse::<f64>().ok()),
                                    cur_cf_formulas.get(1).and_then(|s| s.trim().parse::<f64>().ok()),
                                ) {
                                    (Some(a), Some(b)) => Some(CondFormatKind::Between(a, b)),
                                    _ => None,
                                },
                                "equal" => cur_cf_formulas
                                    .first()
                                    .map(|s| CondFormatKind::EqualsText(s.trim().trim_matches('"').to_string())),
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
                            let clean = cur_dv_f1.trim().trim_matches('"');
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
                                        sheet.set_cell_raw(
                                            cur_row,
                                            cur_col,
                                            CellValue::Date(v),
                                            &mut wb.string_pool,
                                        );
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
                                        sheet.set_cell_raw(
                                            cur_row,
                                            cur_col,
                                            CellValue::Float(fv),
                                            &mut wb.string_pool,
                                        );
                                    }
                                } else if let Ok(fv) = trimmed.parse::<f64>() {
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

                    if sid != 0 {
                        sheet.ensure_dimensions(cur_row + 1, cur_col + 1);
                        sheet.styles[cur_col].push_at(cur_row, sid);
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(e) => return Err(IoError::Xml(e.to_string())),
            _ => {}
        }
        buf.clear();
    }

    if sheet.row_count == 0 {
        sheet.ensure_dimensions(100, 26);
    } else {
        sheet.finalize_dimensions();
    }
    Ok(sheet)
}

fn parse_ooxml_custom_filters(conds: &[(String, String)], is_and: bool) -> Option<FilterCondition> {
    if is_and && conds.len() == 2 {
        let (op1, v1) = &conds[0];
        let (op2, v2) = &conds[1];
        if op1 == "greaterThanOrEqual" && op2 == "lessThanOrEqual" {
            if let (Ok(a), Ok(b)) = (v1.parse::<f64>(), v2.parse::<f64>()) {
                return Some(FilterCondition::Between(a, b));
            }
        }
    }
    let (op, val) = conds.first()?;
    match op.as_str() {
        "greaterThan" => val.parse::<f64>().ok().map(FilterCondition::GreaterThan),
        "greaterThanOrEqual" => val.parse::<f64>().ok().map(FilterCondition::GreaterOrEqual),
        "lessThan" => val.parse::<f64>().ok().map(FilterCondition::LessThan),
        "lessThanOrEqual" => val.parse::<f64>().ok().map(FilterCondition::LessOrEqual),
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
) -> (usize, usize) {
    if let Some(r_attr) = attr_str(e, b"r") {
        if let Some((r, c)) = parse_a1_ref(&r_attr) {
            *next_col = c + 1;
            return (r, c);
        }
    }
    let c = *next_col;
    *next_col += 1;
    (cur_row, c)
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

/// Sayfa ilişkilerinden (`sheet*.xml.rels`) gerçek Excel Tablolarını (`xl/tables/*.xml`)
/// ve DrawingML gömülü görsellerini (`xl/media/*`) okur.
fn load_sheet_tables_and_images(
    archive: &mut ZipArchive<BufReader<File>>,
    sheet_rels: &[(String, String)],
    sheet: &mut Sheet,
) {
    for (_rid, target) in sheet_rels {
        let clean_target = target.trim_start_matches('/').replace('\\', "/");
        let resolved_xl = if let Some(rest) = clean_target.strip_prefix("../") {
            format!("xl/{rest}")
        } else if clean_target.starts_with("xl/") {
            clean_target.clone()
        } else {
            format!("xl/worksheets/{clean_target}")
        };

        if resolved_xl.contains("/tables/") && resolved_xl.ends_with(".xml") {
            if let Ok(entry) = archive.by_name(&resolved_xl) {
                if let Some((tbl, tbl_rules)) = parse_table_xml(BufReader::new(entry)) {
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
        } else if resolved_xl.contains("/drawings/") && resolved_xl.ends_with(".xml") {
            let draw_rels_path = if let Some((dir, fname)) = resolved_xl.rsplit_once('/') {
                format!("{dir}/_rels/{fname}.rels")
            } else {
                continue;
            };
            let draw_rels = if let Ok(re) = archive.by_name(&draw_rels_path) {
                parse_sheet_rels(BufReader::new(re)).unwrap_or_default()
            } else {
                Vec::new()
            };
            for (_drid, dtarget) in draw_rels {
                let low = dtarget.to_lowercase();
                if low.contains("media/") && (low.ends_with(".png") || low.ends_with(".jpg") || low.ends_with(".jpeg")) {
                    let media_path = if let Some(rest) = dtarget.strip_prefix("../") {
                        format!("xl/{rest}")
                    } else if dtarget.starts_with("xl/") {
                        dtarget.clone()
                    } else {
                        format!("xl/drawings/{dtarget}")
                    };
                    if let Ok(mut me) = archive.by_name(&media_path) {
                        let mut bytes = Vec::new();
                        if me.read_to_end(&mut bytes).is_ok() && !bytes.is_empty() && bytes.len() <= 16 * 1024 * 1024 {
                            let ext = media_path
                                .rsplit('.')
                                .next()
                                .unwrap_or("png")
                                .to_lowercase();
                            let name = media_path
                                .rsplit('/')
                                .next()
                                .unwrap_or("image.png")
                                .to_string();
                            sheet.images.push(anvilgrid_core::EmbeddedImage {
                                name,
                                ext,
                                anchor_row: 1,
                                anchor_col: 1,
                                width_px: 240,
                                height_px: 160,
                                bytes,
                            });
                        }
                    }
                }
            }
        }
    }
}

fn parse_table_xml<R: Read>(
    reader: BufReader<R>,
) -> Option<(anvilgrid_core::TableSpec, Vec<(usize, ColumnFilterRule)>)> {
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
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    let (r0, c0, r1, c1) = range?;
    Some((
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
    ))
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
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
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
