use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use rustexcel_core::{
    col_index_to_letters, CellStyle, ColorRgb, ColumnData, CondFormatKind, HAlign, NumberFormat,
    Sheet, ValidationKind, Workbook,
};

use crate::IoError;

/// Streams a `Workbook` directly into an MS Excel-compatible `.xlsx` archive with minimal RAM overhead.
/// Uses `wb.string_pool` directly as `xl/sharedStrings.xml` (1-pass, zero string duplication!).
pub fn write_xlsx(wb: &Workbook, path: &Path) -> Result<(), IoError> {
    write_xlsx_internal(wb, path, None)
}

/// Exports ONLY the currently visible (filtered) rows of `sheet_idx` to a new `.xlsx` file.
pub fn export_visible_xlsx(wb: &Workbook, sheet_idx: usize, path: &Path) -> Result<(), IoError> {
    write_xlsx_internal(wb, path, Some(sheet_idx))
}

fn write_xlsx_internal(
    wb: &Workbook,
    path: &Path,
    only_visible_sheet: Option<usize>,
) -> Result<(), IoError> {
    let file = File::create(path)?;
    let mut zip = ZipWriter::new(BufWriter::with_capacity(512 * 1024, file));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    let sheet_indices: Vec<usize> = match only_visible_sheet {
        Some(idx) => vec![idx],
        None => (0..wb.sheets.len()).collect(),
    };

    // 1. [Content_Types].xml
    zip.start_file("[Content_Types].xml", opts)?;
    write!(
        zip,
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
  <Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>
  <Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/>"#
    )?;
    for i in 1..=sheet_indices.len() {
        write!(
            zip,
            r#"
  <Override PartName="/xl/worksheets/sheet{i}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#
        )?;
    }
    write!(zip, "\n</Types>")?;

    // 2. _rels/.rels
    zip.start_file("_rels/.rels", opts)?;
    write!(
        zip,
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#
    )?;

    // 3. xl/workbook.xml
    zip.start_file("xl/workbook.xml", opts)?;
    let active_tab = if only_visible_sheet.is_some() {
        0
    } else {
        wb.active_sheet.min(sheet_indices.len().saturating_sub(1))
    };
    write!(
        zip,
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <bookViews><workbookView activeTab="{active_tab}"/></bookViews>
  <sheets>"#
    )?;
    for (pos, &s_idx) in sheet_indices.iter().enumerate() {
        let id = pos + 1;
        let name = escape_xml(&wb.sheets[s_idx].name);
        write!(
            zip,
            "\n    <sheet name=\"{name}\" sheetId=\"{id}\" r:id=\"rId{id}\"/>"
        )?;
    }
    write!(zip, "\n  </sheets>")?;
    if !wb.defined_names.is_empty() {
        write!(zip, "\n  <definedNames>")?;
        for (name, refers_to) in &wb.defined_names {
            write!(
                zip,
                "\n    <definedName name=\"{}\">{}</definedName>",
                escape_xml(name),
                escape_xml(refers_to)
            )?;
        }
        write!(zip, "\n  </definedNames>")?;
    }
    write!(zip, "\n</workbook>")?;

    // 4. xl/_rels/workbook.xml.rels
    zip.start_file("xl/_rels/workbook.xml.rels", opts)?;
    write!(
        zip,
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#
    )?;
    for i in 1..=sheet_indices.len() {
        write!(
            zip,
            "\n  <Relationship Id=\"rId{i}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{i}.xml\"/>"
        )?;
    }
    let styles_rid = sheet_indices.len() + 1;
    let sst_rid = sheet_indices.len() + 2;
    write!(
        zip,
        "\n  <Relationship Id=\"rId{styles_rid}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>"
    )?;
    write!(
        zip,
        "\n  <Relationship Id=\"rId{sst_rid}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings\" Target=\"sharedStrings.xml\"/>"
    )?;
    write!(zip, "\n</Relationships>")?;

    // 5. xl/styles.xml (özel sayı biçimleri + font/dolgu/kenarlık + koşullu biçimlendirme dxfs)
    let mut dxf_list: Vec<(Option<ColorRgb>, Option<ColorRgb>)> = Vec::new();
    let mut sheet_cf_dxf_ids: Vec<Vec<Option<usize>>> = Vec::with_capacity(sheet_indices.len());
    for &s_idx in &sheet_indices {
        let mut ids = Vec::new();
        for rule in &wb.sheets[s_idx].cond_formats {
            if matches!(
                rule.kind,
                CondFormatKind::DataBar { .. } | CondFormatKind::ColorScale3 { .. }
            ) {
                ids.push(None);
            } else {
                let id = dxf_list.len();
                dxf_list.push((rule.fill_color, rule.text_color));
                ids.push(Some(id));
            }
        }
        sheet_cf_dxf_ids.push(ids);
    }
    zip.start_file("xl/styles.xml", opts)?;
    write_styles_xml(&mut zip, wb.style_table.all(), &dxf_list)?;

    // 6. xl/sharedStrings.xml (streamed directly from StringPool!)
    zip.start_file("xl/sharedStrings.xml", opts)?;
    let pool_len = wb.string_pool.len();
    write!(
        zip,
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<sst xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" count=\"{pool_len}\" uniqueCount=\"{pool_len}\">"
    )?;
    for id in 0..pool_len as u32 {
        let s = wb.string_pool.get(id);
        write!(zip, "<si><t xml:space=\"preserve\">")?;
        write_escaped_xml(&mut zip, s)?;
        write!(zip, "</t></si>")?;
    }
    write!(zip, "</sst>")?;

    // 7. xl/worksheets/sheet{i}.xml (+ varsa harici köprüler için _rels/sheet{i}.xml.rels)
    for (pos, &s_idx) in sheet_indices.iter().enumerate() {
        let entry_name = format!("xl/worksheets/sheet{}.xml", pos + 1);
        zip.start_file(&entry_name, opts)?;
        let visible_only = only_visible_sheet.is_some();
        let is_active = pos == active_tab;
        let ext_rels = write_sheet_xml(
            &mut zip,
            &wb.sheets[s_idx],
            &wb.string_pool,
            visible_only,
            is_active,
            &sheet_cf_dxf_ids[pos],
        )?;
        if !ext_rels.is_empty() {
            let rels_name = format!("xl/worksheets/_rels/sheet{}.xml.rels", pos + 1);
            zip.start_file(&rels_name, opts)?;
            write!(
                zip,
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">"
            )?;
            for (rid, url) in ext_rels {
                write!(
                    zip,
                    "\n  <Relationship Id=\"{rid}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"{}\" TargetMode=\"External\"/>",
                    escape_xml(&url)
                )?;
            }
            write!(zip, "\n</Relationships>")?;
        }
    }

    zip.finish()?;
    Ok(())
}

fn write_styles_xml<W: Write>(
    w: &mut W,
    styles: &[CellStyle],
    dxfs: &[(Option<ColorRgb>, Option<ColorRgb>)],
) -> Result<(), IoError> {
    write!(
        w,
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#
    )?;

    // Custom numFmts (id >= 164: CurrencyTry, CurrencyUsd, DateTr, DateIso, Custom)
    let mut custom_fmts: Vec<(u32, String)> = Vec::new();
    let mut style_nf_ids: Vec<u32> = Vec::with_capacity(styles.len());
    for st in styles {
        let id = match &st.num_fmt {
            NumberFormat::General => 0,
            NumberFormat::Integer => 3,      // #,##0
            NumberFormat::Decimal2 => 4,     // #,##0.00
            NumberFormat::Percent => 10,     // 0.00%
            NumberFormat::CurrencyTry => {
                intern_num_fmt(&mut custom_fmts, "#,##0.00\" ₺\"")
            }
            NumberFormat::CurrencyUsd => {
                intern_num_fmt(&mut custom_fmts, "\"$\"#,##0.00")
            }
            NumberFormat::DateTr => intern_num_fmt(&mut custom_fmts, "dd.mm.yyyy"),
            NumberFormat::DateIso => intern_num_fmt(&mut custom_fmts, "yyyy-mm-dd"),
            NumberFormat::Custom(code) => intern_num_fmt(&mut custom_fmts, code),
        };
        style_nf_ids.push(id);
    }
    if !custom_fmts.is_empty() {
        write!(w, "\n  <numFmts count=\"{}\">", custom_fmts.len())?;
        for (id, code) in &custom_fmts {
            write!(
                w,
                "\n    <numFmt numFmtId=\"{id}\" formatCode=\"{}\"/>",
                escape_xml(code)
            )?;
        }
        write!(w, "\n  </numFmts>")?;
    }

    // Fonts (1 per style for exact mapping)
    write!(w, "\n  <fonts count=\"{}\">", styles.len())?;
    for st in styles {
        write!(w, "\n    <font>")?;
        if st.bold {
            write!(w, "<b/>")?;
        }
        if st.italic {
            write!(w, "<i/>")?;
        }
        if st.underline {
            write!(w, "<u/>")?;
        }
        write!(w, "<sz val=\"{}\"/>", st.font_size)?;
        if let Some(c) = st.font_color {
            write!(w, "<color rgb=\"{}\"/>", c.to_argb_hex())?;
        }
        let fname = if st.font_name.is_empty() {
            "Calibri"
        } else {
            &st.font_name
        };
        write!(w, "<name val=\"{}\"/></font>", escape_xml(fname))?;
    }
    write!(w, "\n  </fonts>")?;

    // Fills (0=none, 1=gray125 required by Excel, 2..=solid fills)
    let mut fill_indices = Vec::with_capacity(styles.len());
    let mut custom_fills = Vec::new();
    for st in styles {
        if let Some(bg) = st.bg_color {
            let idx = 2 + custom_fills.len();
            custom_fills.push(bg);
            fill_indices.push(idx);
        } else {
            fill_indices.push(0);
        }
    }
    write!(w, "\n  <fills count=\"{}\">", 2 + custom_fills.len())?;
    write!(
        w,
        "\n    <fill><patternFill patternType=\"none\"/></fill>\n    <fill><patternFill patternType=\"gray125\"/></fill>"
    )?;
    for bg in custom_fills {
        write!(
            w,
            "\n    <fill><patternFill patternType=\"solid\"><fgColor rgb=\"{}\"/><bgColor indexed=\"64\"/></patternFill></fill>",
            bg.to_argb_hex()
        )?;
    }
    write!(w, "\n  </fills>")?;

    // Borders (her stilin 4 kenarlı özel kenarlık ve rengini tam olarak yazar!)
    let mut border_indices = Vec::with_capacity(styles.len());
    let mut custom_borders = Vec::new();
    for st in styles {
        if st.borders.any() {
            let idx = 1 + custom_borders.len();
            custom_borders.push(st.borders);
            border_indices.push(idx);
        } else {
            border_indices.push(0);
        }
    }
    write!(w, "\n  <borders count=\"{}\">", 1 + custom_borders.len())?;
    write!(
        w,
        "\n    <border><left/><right/><top/><bottom/><diagonal/></border>"
    )?;
    for b in custom_borders {
        let color_xml = b
            .color
            .map(|c| format!("<color rgb=\"{}\"/>", c.to_argb_hex()))
            .unwrap_or_default();
        write!(w, "\n    <border>")?;
        for (tag, line) in [
            ("left", b.left),
            ("right", b.right),
            ("top", b.top),
            ("bottom", b.bottom),
        ] {
            if let Some(st_name) = line.xlsx_style() {
                write!(w, "<{tag} style=\"{st_name}\">{color_xml}</{tag}>")?;
            } else {
                write!(w, "<{tag}/>")?;
            }
        }
        write!(w, "<diagonal/></border>")?;
    }
    write!(
        w,
        "\n  </borders>\n  <cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>"
    )?;

    // cellXfs
    write!(w, "\n  <cellXfs count=\"{}\">", styles.len())?;
    for (idx, st) in styles.iter().enumerate() {
        let nf = style_nf_ids[idx];
        let border_id = border_indices[idx];
        let fill_id = fill_indices[idx];
        let has_align = st.h_align != HAlign::General || st.wrap_text;
        write!(
            w,
            "\n    <xf numFmtId=\"{nf}\" fontId=\"{idx}\" fillId=\"{fill_id}\" borderId=\"{border_id}\" xfId=\"0\" applyNumberFormat=\"{}\" applyFont=\"1\" applyFill=\"{}\" applyBorder=\"{}\" applyAlignment=\"{}\">",
            if nf > 0 { 1 } else { 0 },
            if fill_id > 0 { 1 } else { 0 },
            if border_id > 0 { 1 } else { 0 },
            if has_align { 1 } else { 0 }
        )?;
        if has_align {
            let h = match st.h_align {
                HAlign::General => "general",
                HAlign::Left => "left",
                HAlign::Center => "center",
                HAlign::Right => "right",
            };
            write!(
                w,
                "<alignment horizontal=\"{h}\" wrapText=\"{}\"/>",
                if st.wrap_text { 1 } else { 0 }
            )?;
        }
        write!(w, "</xf>")?;
    }
    write!(
        w,
        "\n  </cellXfs>\n  <cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles>"
    )?;
    if !dxfs.is_empty() {
        write!(w, "\n  <dxfs count=\"{}\">", dxfs.len())?;
        for &(fill_c, text_c) in dxfs {
            write!(w, "\n    <dxf>")?;
            if let Some(tc) = text_c {
                write!(w, "<font><color rgb=\"{}\"/></font>", tc.to_argb_hex())?;
            }
            if let Some(fc) = fill_c {
                write!(
                    w,
                    "<fill><patternFill><bgColor rgb=\"{}\"/></patternFill></fill>",
                    fc.to_argb_hex()
                )?;
            }
            write!(w, "</dxf>")?;
        }
        write!(w, "\n  </dxfs>")?;
    }
    write!(w, "\n</styleSheet>")?;
    Ok(())
}

fn intern_num_fmt(list: &mut Vec<(u32, String)>, code: &str) -> u32 {
    if let Some((id, _)) = list.iter().find(|(_, c)| c == code) {
        return *id;
    }
    let id = 164 + list.len() as u32;
    list.push((id, code.to_string()));
    id
}

fn write_sheet_xml<W: Write>(
    w: &mut W,
    sheet: &Sheet,
    pool: &rustexcel_core::StringPool,
    visible_only: bool,
    is_active: bool,
    cf_dxf_ids: &[Option<usize>],
) -> Result<Vec<(String, String)>, IoError> {
    write!(
        w,
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">"#
    )?;

    if let Some(tc) = sheet.tab_color {
        write!(
            w,
            "\n  <sheetPr><tabColor rgb=\"{}\"/></sheetPr>",
            tc.to_argb_hex()
        )?;
    }

    let tab_sel = if is_active { " tabSelected=\"1\"" } else { "" };
    if sheet.freeze_rows > 0 || sheet.freeze_cols > 0 {
        let top_left = format!(
            "{}{}",
            col_index_to_letters(sheet.freeze_cols),
            sheet.freeze_rows + 1
        );
        let active_pane = match (sheet.freeze_cols > 0, sheet.freeze_rows > 0) {
            (true, true) => "bottomRight",
            (true, false) => "topRight",
            (false, true) => "bottomLeft",
            _ => "topLeft",
        };
        let x_attr = if sheet.freeze_cols > 0 {
            format!(" xSplit=\"{}\"", sheet.freeze_cols)
        } else {
            String::new()
        };
        let y_attr = if sheet.freeze_rows > 0 {
            format!(" ySplit=\"{}\"", sheet.freeze_rows)
        } else {
            String::new()
        };
        write!(
            w,
            "\n  <sheetViews><sheetView{tab_sel} workbookViewId=\"0\"><pane{x_attr}{y_attr} topLeftCell=\"{top_left}\" activePane=\"{active_pane}\" state=\"frozen\"/><selection pane=\"{active_pane}\" activeCell=\"{top_left}\" sqref=\"{top_left}\"/></sheetView></sheetViews>"
        )?;
    } else if is_active {
        write!(
            w,
            "\n  <sheetViews><sheetView tabSelected=\"1\" workbookViewId=\"0\"/></sheetViews>"
        )?;
    }

    // Column widths & hidden columns
    if !sheet.col_widths.is_empty() {
        write!(w, "\n  <cols>")?;
        for (i, &px) in sheet.col_widths.iter().enumerate() {
            let excel_w = ((px - 8.0) / 7.5).max(4.0);
            let idx1 = i + 1;
            let hidden_attr = if sheet.hidden_cols.contains(&i) {
                " hidden=\"1\""
            } else {
                ""
            };
            write!(
                w,
                "<col min=\"{idx1}\" max=\"{idx1}\" width=\"{excel_w:.2}\" customWidth=\"1\"{hidden_attr}/>"
            )?;
        }
        write!(w, "</cols>")?;
    }

    // Precompute column letters once (`A`, `B`, ..., `AA`) to avoid per-cell allocations
    let col_count = sheet.col_count();
    let col_letters: Vec<String> = (0..col_count).map(col_index_to_letters).collect();

    write!(w, "\n  <sheetData>")?;

    let row_iter_len = if visible_only && sheet.filter.has_active_rules() {
        sheet.filter.visible_rows.len()
    } else {
        sheet.row_count
    };

    for out_idx in 0..row_iter_len {
        let phys_row = if visible_only && sheet.filter.has_active_rules() {
            sheet.filter.visible_rows[out_idx] as usize
        } else {
            out_idx
        };
        let out_row_1based = out_idx + 1;

        // Quick scan to skip completely empty rows
        let mut has_any = false;
        for c in 0..col_count {
            if !sheet.columns[c].is_cell_empty(phys_row)
                || sheet.get_style_id(phys_row, c) != 0
                || sheet.formulas.contains_key(&(phys_row as u32, c as u32))
            {
                has_any = true;
                break;
            }
        }
        let has_row_meta = !visible_only
            && (sheet.row_heights.contains_key(&(phys_row as u32))
                || sheet.hidden_rows.contains(&(phys_row as u32)));
        if !has_any && !has_row_meta {
            continue;
        }

        let mut row_attrs = format!("r=\"{out_row_1based}\"");
        if !visible_only {
            if let Some(&px_h) = sheet.row_heights.get(&(phys_row as u32)) {
                let pt = (px_h * 0.75).clamp(8.0, 409.0);
                row_attrs.push_str(&format!(" ht=\"{pt:.1}\" customHeight=\"1\""));
            }
            if sheet.hidden_rows.contains(&(phys_row as u32)) {
                row_attrs.push_str(" hidden=\"1\"");
            }
        }
        write!(w, "<row {row_attrs}>")?;
        for c in 0..col_count {
            let col = &sheet.columns[c];
            let sid = sheet.get_style_id(phys_row, c);
            let empty = col.is_cell_empty(phys_row);
            let formula_opt = if !visible_only {
                sheet.formulas.get(&(phys_row as u32, c as u32))
            } else {
                None
            };
            if empty && sid == 0 && formula_opt.is_none() {
                continue;
            }

            let col_ref = &col_letters[c];
            let style_attr = if sid != 0 {
                format!(" s=\"{sid}\"")
            } else {
                String::new()
            };

            let formula_xml = match formula_opt {
                Some(f) => {
                    let body = f.strip_prefix('=').unwrap_or(f);
                    format!("<f>{}</f>", escape_xml(body))
                }
                None => String::new(),
            };

            if empty {
                if formula_xml.is_empty() {
                    write!(w, "<c r=\"{col_ref}{out_row_1based}\"{style_attr}/>")?;
                } else {
                    write!(
                        w,
                        "<c r=\"{col_ref}{out_row_1based}\"{style_attr}>{formula_xml}</c>"
                    )?;
                }
                continue;
            }

            match col {
                ColumnData::Int { values, .. } => {
                    write!(
                        w,
                        "<c r=\"{col_ref}{out_row_1based}\"{style_attr}>{formula_xml}<v>{}</v></c>",
                        values[phys_row]
                    )?;
                }
                ColumnData::Float { values, .. } | ColumnData::Date { values, .. } => {
                    write!(
                        w,
                        "<c r=\"{col_ref}{out_row_1based}\"{style_attr}>{formula_xml}<v>{}</v></c>",
                        values[phys_row]
                    )?;
                }
                ColumnData::Bool { values, .. } => {
                    write!(
                        w,
                        "<c r=\"{col_ref}{out_row_1based}\"{style_attr} t=\"b\">{formula_xml}<v>{}</v></c>",
                        if values.get(phys_row) { 1 } else { 0 }
                    )?;
                }
                ColumnData::Text { ids, .. } => {
                    if formula_xml.is_empty() {
                        write!(
                            w,
                            "<c r=\"{col_ref}{out_row_1based}\"{style_attr} t=\"s\"><v>{}</v></c>",
                            ids[phys_row]
                        )?;
                    } else {
                        let txt = pool.get(ids[phys_row]);
                        write!(
                            w,
                            "<c r=\"{col_ref}{out_row_1based}\"{style_attr} t=\"str\">{formula_xml}<v>{}</v></c>",
                            escape_xml(txt)
                        )?;
                    }
                }
                ColumnData::Mixed { values } => {
                    use rustexcel_core::column::CompactValue;
                    match values[phys_row] {
                        CompactValue::Empty => {
                            if !formula_xml.is_empty() {
                                write!(
                                    w,
                                    "<c r=\"{col_ref}{out_row_1based}\"{style_attr}>{formula_xml}</c>"
                                )?;
                            }
                        }
                        CompactValue::Int(v) => {
                            write!(
                                w,
                                "<c r=\"{col_ref}{out_row_1based}\"{style_attr}>{formula_xml}<v>{v}</v></c>"
                            )?;
                        }
                        CompactValue::Float(v) | CompactValue::Date(v) => {
                            write!(
                                w,
                                "<c r=\"{col_ref}{out_row_1based}\"{style_attr}>{formula_xml}<v>{v}</v></c>"
                            )?;
                        }
                        CompactValue::Bool(b) => {
                            write!(
                                w,
                                "<c r=\"{col_ref}{out_row_1based}\"{style_attr} t=\"b\">{formula_xml}<v>{}</v></c>",
                                if b { 1 } else { 0 }
                            )?;
                        }
                        CompactValue::Text(id) => {
                            if formula_xml.is_empty() {
                                write!(
                                    w,
                                    "<c r=\"{col_ref}{out_row_1based}\"{style_attr} t=\"s\"><v>{id}</v></c>"
                                )?;
                            } else {
                                let txt = pool.get(id);
                                write!(
                                    w,
                                    "<c r=\"{col_ref}{out_row_1based}\"{style_attr} t=\"str\">{formula_xml}<v>{}</v></c>",
                                    escape_xml(txt)
                                )?;
                            }
                        }
                        CompactValue::Error(id) => {
                            let err_str = pool.get(id);
                            write!(
                                w,
                                "<c r=\"{col_ref}{out_row_1based}\"{style_attr} t=\"e\">{formula_xml}<v>{}</v></c>",
                                escape_xml(err_str)
                            )?;
                        }
                    }
                }
                ColumnData::Empty { .. } => {}
            }
        }
        write!(w, "</row>")?;
    }

    write!(w, "</sheetData>")?;

    if sheet.filter.enabled && col_count > 0 && row_iter_len > 0 {
        let last_col = &col_letters[col_count - 1];
        write!(
            w,
            "\n  <autoFilter ref=\"A1:{last_col}{row_iter_len}\"/>"
        )?;
    }

    if !visible_only && !sheet.merged_ranges.is_empty() {
        write!(w, "\n  <mergeCells count=\"{}\">", sheet.merged_ranges.len())?;
        for &(r0, c0, r1, c1) in &sheet.merged_ranges {
            let c0_l = col_index_to_letters(c0 as usize);
            let c1_l = col_index_to_letters(c1 as usize);
            write!(
                w,
                "<mergeCell ref=\"{c0_l}{}:{c1_l}{}\"/>",
                r0 + 1,
                r1 + 1
            )?;
        }
        write!(w, "</mergeCells>")?;
    }

    // Conditional Formatting (OOXML XSD sırası: mergeCells -> conditionalFormatting -> dataValidations)
    if !visible_only && !sheet.cond_formats.is_empty() {
        for (idx, rule) in sheet.cond_formats.iter().enumerate() {
            let sqref = format!(
                "{}{}:{}{}",
                col_index_to_letters(rule.c0),
                rule.r0 + 1,
                col_index_to_letters(rule.c1),
                rule.r1 + 1
            );
            let priority = idx + 1;
            let dxf_attr = cf_dxf_ids
                .get(idx)
                .copied()
                .flatten()
                .map(|id| format!(" dxfId=\"{id}\""))
                .unwrap_or_default();
            write!(w, "\n  <conditionalFormatting sqref=\"{sqref}\">")?;
            match &rule.kind {
                CondFormatKind::GreaterThan(v) => {
                    write!(
                        w,
                        "<cfRule type=\"cellIs\"{dxf_attr} priority=\"{priority}\" operator=\"greaterThan\"><formula>{v}</formula></cfRule>"
                    )?;
                }
                CondFormatKind::LessThan(v) => {
                    write!(
                        w,
                        "<cfRule type=\"cellIs\"{dxf_attr} priority=\"{priority}\" operator=\"lessThan\"><formula>{v}</formula></cfRule>"
                    )?;
                }
                CondFormatKind::Between(a, b) => {
                    write!(
                        w,
                        "<cfRule type=\"cellIs\"{dxf_attr} priority=\"{priority}\" operator=\"between\"><formula>{a}</formula><formula>{b}</formula></cfRule>"
                    )?;
                }
                CondFormatKind::EqualsText(s) => {
                    let esc = escape_xml(s);
                    write!(
                        w,
                        "<cfRule type=\"cellIs\"{dxf_attr} priority=\"{priority}\" operator=\"equal\"><formula>&quot;{esc}&quot;</formula></cfRule>"
                    )?;
                }
                CondFormatKind::ContainsText(s) => {
                    let esc = escape_xml(s);
                    let tl = format!("{}{}", col_index_to_letters(rule.c0), rule.r0 + 1);
                    write!(
                        w,
                        "<cfRule type=\"containsText\"{dxf_attr} priority=\"{priority}\" operator=\"containsText\" text=\"{esc}\"><formula>NOT(ISERROR(SEARCH(&quot;{esc}&quot;,{tl})))</formula></cfRule>"
                    )?;
                }
                CondFormatKind::Duplicates => {
                    write!(
                        w,
                        "<cfRule type=\"duplicateValues\"{dxf_attr} priority=\"{priority}\"/>"
                    )?;
                }
                CondFormatKind::DataBar { color } => {
                    write!(
                        w,
                        "<cfRule type=\"dataBar\" priority=\"{priority}\"><dataBar><cfvo type=\"min\"/><cfvo type=\"max\"/><color rgb=\"{}\"/></dataBar></cfRule>",
                        color.to_argb_hex()
                    )?;
                }
                CondFormatKind::ColorScale3 { low, mid, high } => {
                    write!(
                        w,
                        "<cfRule type=\"colorScale\" priority=\"{priority}\"><colorScale><cfvo type=\"min\"/><cfvo type=\"percentile\" val=\"50\"/><cfvo type=\"max\"/><color rgb=\"{}\"/><color rgb=\"{}\"/><color rgb=\"{}\"/></colorScale></cfRule>",
                        low.to_argb_hex(),
                        mid.to_argb_hex(),
                        high.to_argb_hex()
                    )?;
                }
            }
            write!(w, "</conditionalFormatting>")?;
        }
    }

    // Data Validations (Liste ve Sayı Aralığı — gerçek MS Excel'de doğrudan açılır ok gösterir!)
    if !visible_only && !sheet.validations.is_empty() {
        write!(
            w,
            "\n  <dataValidations count=\"{}\">",
            sheet.validations.len()
        )?;
        for dv in &sheet.validations {
            let sqref = format!(
                "{}{}:{}{}",
                col_index_to_letters(dv.c0),
                dv.r0 + 1,
                col_index_to_letters(dv.c1),
                dv.r1 + 1
            );
            match &dv.kind {
                ValidationKind::List(items) => {
                    let joined = escape_xml(&items.join(","));
                    write!(
                        w,
                        "<dataValidation type=\"list\" allowBlank=\"1\" sqref=\"{sqref}\"><formula1>&quot;{joined}&quot;</formula1></dataValidation>"
                    )?;
                }
                ValidationKind::NumberRange { min, max } => {
                    write!(
                        w,
                        "<dataValidation type=\"decimal\" operator=\"between\" allowBlank=\"1\" sqref=\"{sqref}\"><formula1>{min}</formula1><formula2>{max}</formula2></dataValidation>"
                    )?;
                }
            }
        }
        write!(w, "</dataValidations>")?;
    }

    // Hyperlinks (OOXML XSD sırası: dataValidations -> hyperlinks)
    let mut ext_rels: Vec<(String, String)> = Vec::new();
    if !visible_only && !sheet.hyperlinks.is_empty() {
        let mut sorted: Vec<((u32, u32), &String)> =
            sheet.hyperlinks.iter().map(|(&k, v)| (k, v)).collect();
        sorted.sort_by_key(|&(k, _)| k);
        write!(w, "\n  <hyperlinks>")?;
        for ((r, c), target) in sorted {
            let cell_ref = format!("{}{}", col_index_to_letters(c as usize), r + 1);
            if let Some(loc) = target.strip_prefix('#') {
                write!(
                    w,
                    "<hyperlink ref=\"{cell_ref}\" location=\"{}\"/>",
                    escape_xml(loc)
                )?;
            } else {
                let rid = format!("rIdH{}", ext_rels.len() + 1);
                ext_rels.push((rid.clone(), target.clone()));
                write!(w, "<hyperlink ref=\"{cell_ref}\" r:id=\"{rid}\"/>")?;
            }
        }
        write!(w, "</hyperlinks>")?;
    }

    // Sayfa Düzeni & Baskı Ayarları (OOXML XSD sırası: hyperlinks -> pageMargins -> pageSetup)
    if sheet.page_setup != rustexcel_core::PageSetup::default() {
        let (lr, tb) = sheet.page_setup.margin_preset.ooxml_inches();
        write!(
            w,
            "\n  <pageMargins left=\"{lr}\" right=\"{lr}\" top=\"{tb}\" bottom=\"{tb}\" header=\"0.3\" footer=\"0.3\"/>"
        )?;
        let orient = if sheet.page_setup.landscape {
            "landscape"
        } else {
            "portrait"
        };
        let paper = sheet.page_setup.paper_size.ooxml_code();
        write!(
            w,
            "\n  <pageSetup paperSize=\"{paper}\" orientation=\"{orient}\"/>"
        )?;
    }

    write!(w, "\n</worksheet>")?;
    Ok(ext_rels)
}

fn escape_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if is_valid_xml_char(c) => out.push(c),
            _ => {}
        }
    }
    out
}

fn write_escaped_xml<W: Write>(w: &mut W, s: &str) -> std::io::Result<()> {
    let mut last = 0;
    for (i, ch) in s.char_indices() {
        let esc = match ch {
            '&' => Some("&amp;"),
            '<' => Some("&lt;"),
            '>' => Some("&gt;"),
            '"' => Some("&quot;"),
            '\'' => Some("&apos;"),
            c if !is_valid_xml_char(c) => Some(""),
            _ => None,
        };
        if let Some(rep) = esc {
            if i > last {
                w.write_all(&s.as_bytes()[last..i])?;
            }
            w.write_all(rep.as_bytes())?;
            last = i + ch.len_utf8();
        }
    }
    if last < s.len() {
        w.write_all(&s.as_bytes()[last..])?;
    }
    Ok(())
}

#[inline]
fn is_valid_xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}
