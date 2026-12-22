use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use quick_xml::events::Event;
use quick_xml::Reader;
use zip::ZipArchive;

use rustexcel_core::{
    parse_a1_ref, BorderLine, CellBorders, CellStyle, CellValue, ColorRgb, HAlign, NumberFormat,
    Sheet, StyleId, Workbook,
};

use crate::IoError;

struct ParsedStyles {
    /// Maps Excel `cellXfs` index (`s="..."`) -> our interned `StyleId`.
    xf_to_style: Vec<StyleId>,
    /// True if Excel `cellXfs` index represents a date/time format.
    xf_is_date: Vec<bool>,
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
        parse_workbook_sheets(BufReader::new(entry), &rels)?
    } else {
        vec![("Sayfa1".to_string(), "xl/worksheets/sheet1.xml".to_string())]
    };

    // 4. Stream each worksheet directly into columnar storage
    for (name, xml_path) in sheet_entries {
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
        let entry = archive.by_name(&actual_path)?;
        let sheet = parse_worksheet(
            name,
            BufReader::with_capacity(512 * 1024, entry),
            &sst_map,
            &parsed_styles,
            &mut wb,
        )?;
        wb.sheets.push(sheet);
    }

    if wb.sheets.is_empty() {
        let mut s = Sheet::new("Sayfa1");
        s.ensure_dimensions(100, 26);
        wb.sheets.push(s);
    }
    wb.active_sheet = 0;
    wb.dirty = false;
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
                b"xf" if in_cell_xfs => {
                    in_xf = true;
                    cur_xf_font = attr_usize(e, b"fontId").unwrap_or(0);
                    cur_xf_fill = attr_usize(e, b"fillId").unwrap_or(0);
                    cur_xf_border = attr_usize(e, b"borderId").unwrap_or(0);
                    cur_xf_numfmt = attr_usize(e, b"numFmtId").unwrap_or(0) as u32;
                    cur_xf_align = HAlign::General;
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
                b"sz" if in_font => {
                    if let Some(v) = attr_str(e, b"val").and_then(|s| s.parse::<f32>().ok()) {
                        cur_font.size = v.round().clamp(6.0, 72.0) as u8;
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
                        false,
                    );
                    xf_to_style.push(wb.style_table.intern(st));
                    xf_is_date.push(is_date);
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
                b"xf" if in_xf => {
                    in_xf = false;
                    let (st, is_date) = build_cell_style(
                        fonts.get(cur_xf_font),
                        fills.get(cur_xf_fill).copied().flatten(),
                        borders.get(cur_xf_border).copied().unwrap_or_default(),
                        cur_xf_numfmt,
                        &custom_num_fmts,
                        cur_xf_align,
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
    })
}

fn build_cell_style(
    font: Option<&FontDef>,
    bg_color: Option<ColorRgb>,
    borders: CellBorders,
    num_fmt_id: u32,
    custom_num_fmts: &std::collections::HashMap<u32, String>,
    h_align: HAlign,
    wrap_text: bool,
) -> (CellStyle, bool) {
    let mut style = CellStyle {
        bg_color,
        borders,
        h_align,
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
                let low = code.to_lowercase();
                if (low.contains("yy") || low.contains("dd"))
                    && (low.contains("mm") || low.contains("dd"))
                    && !low.contains("red")
                {
                    return (NumberFormat::DateTr, true);
                }
                if low.contains('%') {
                    return (NumberFormat::Percent, false);
                }
                if low.contains('₺') || low.contains("tl") {
                    return (NumberFormat::CurrencyTry, false);
                }
                if low.contains('$') {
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
) -> Result<Vec<(String, String)>, IoError> {
    let mut xml = Reader::from_reader(reader);
    let mut buf = Vec::with_capacity(2048);
    let mut sheets = Vec::new();
    loop {
        match xml.read_event_into(&mut buf) {
            Ok(Event::Empty(ref e)) | Ok(Event::Start(ref e))
                if e.local_name().as_ref() == b"sheet" =>
            {
                let name = attr_str(e, b"name").unwrap_or_else(|| format!("Sayfa{}", sheets.len() + 1));
                let rid = attr_str_local(e, b"id");
                let target = rid
                    .and_then(|r| rels.iter().find(|(k, _)| k == &r).map(|(_, v)| v.clone()))
                    .unwrap_or_else(|| format!("xl/worksheets/sheet{}.xml", sheets.len() + 1));
                sheets.push((name, target));
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(IoError::Xml(e.to_string())),
            _ => {}
        }
        buf.clear();
    }
    Ok(sheets)
}

fn parse_worksheet<R: Read>(
    name: String,
    reader: BufReader<R>,
    sst_map: &[u32],
    styles: &ParsedStyles,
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

    loop {
        match xml.read_event_into(&mut buf) {
            Ok(Event::Empty(ref e)) => match e.local_name().as_ref() {
                b"col" => {
                    if let (Some(min), Some(max), Some(w)) = (
                        attr_usize(e, b"min"),
                        attr_usize(e, b"max"),
                        attr_str(e, b"width").and_then(|s| s.parse::<f32>().ok()),
                    ) {
                        let px = (w * 7.5 + 8.0).clamp(28.0, 500.0);
                        let end = max.min(1024);
                        for c in min.saturating_sub(1)..end {
                            sheet.set_col_width(c, px);
                        }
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
                        if let Some((r, _)) = parse_a1_ref(first_part) {
                            sheet.filter.header_row = r;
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
                    sheet.filter.enabled = true;
                    if let Some(ref_str) = attr_str(e, b"ref") {
                        let first_part = ref_str.split(':').next().unwrap_or(&ref_str);
                        if let Some((r, _)) = parse_a1_ref(first_part) {
                            sheet.filter.header_row = r;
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
                    next_col = 0;
                }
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
                }
                b"v" if in_c => {
                    in_v = true;
                    text_buf.clear();
                }
                b"f" if in_c => {
                    in_f = true;
                    formula_buf.clear();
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
                b"v" => in_v = false,
                b"f" => in_f = false,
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
                        sheet
                            .formulas
                            .insert((cur_row as u32, cur_col as u32), format!("={}", formula_buf));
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
