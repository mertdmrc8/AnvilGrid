use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use anvilgrid_core::{
    col_index_to_letters, CellStyle, ChartKind, ChartSpec, ColorRgb, ColumnData, CondFormatKind,
    EmbeddedImage, FilterCondition, HAlign, NumberFormat, Sheet, TableSpec, ValidationKind,
    Workbook,
};

use crate::IoError;

/// Streams a `Workbook` directly into a standard `.xlsx` archive with minimal RAM overhead.
/// Writes atomically via a sibling temp file + sync_all + atomic replace so mid-write errors never truncate existing files.
pub fn write_xlsx(wb: &Workbook, path: &Path) -> Result<(), IoError> {
    write_xlsx_atomic(wb, path, None)
}

/// Exports ONLY the currently visible (filtered & unhidden) rows/cols of `sheet_idx` to a new `.xlsx` file.
pub fn export_visible_xlsx(wb: &Workbook, sheet_idx: usize, path: &Path) -> Result<(), IoError> {
    write_xlsx_atomic(wb, path, Some(sheet_idx))
}

fn write_xlsx_atomic(
    wb: &Workbook,
    path: &Path,
    only_visible_sheet: Option<usize>,
) -> Result<(), IoError> {
    crate::atomic_write_file(path, |tmp_path| {
        write_xlsx_internal(wb, tmp_path, only_visible_sheet)
    })
}

fn write_xlsx_internal(
    wb: &Workbook,
    path: &Path,
    only_visible_sheet: Option<usize>,
) -> Result<(), IoError> {
    let file = File::create(path)?;
    let mut zip = ZipWriter::new(BufWriter::with_capacity(512 * 1024, file));
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(1));

    let sheet_indices: Vec<usize> = match only_visible_sheet {
        Some(idx) => vec![idx],
        None => (0..wb.sheets.len()).collect(),
    };

    let visible_only = only_visible_sheet.is_some();

    // Grafik, gömülü görsel, yorum ve Tablo parçalarının global kimliklerini önceden planla
    struct SheetExtraPlan {
        drawing_id: Option<usize>,
        chart_ids: Vec<usize>,
        image_ids: Vec<(usize, String)>, // (global_img_id, ext)
        table_ids: Vec<usize>,
        comment_id: Option<usize>,
    }
    let mut plans: Vec<SheetExtraPlan> = Vec::with_capacity(sheet_indices.len());
    let mut next_drawing_id = 1usize;
    let mut next_chart_id = 1usize;
    let mut next_image_id = 1usize;
    let mut next_table_id = 1usize;
    let mut next_comment_id = 1usize;
    let mut image_exts: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();

    for &s_idx in &sheet_indices {
        let sh = &wb.sheets[s_idx];
        let mut chart_ids = Vec::new();
        let mut image_ids = Vec::new();
        let mut table_ids = Vec::new();
        let mut comment_id = None;
        if !visible_only {
            for _ in &sh.charts {
                chart_ids.push(next_chart_id);
                next_chart_id += 1;
            }
            for img in &sh.images {
                let ext = normalize_image_ext(&img.ext, &img.bytes);
                if ext != "rels" && ext != "xml" {
                    image_exts.insert(ext.clone());
                }
                image_ids.push((next_image_id, ext));
                next_image_id += 1;
            }
            for _ in &sh.tables {
                table_ids.push(next_table_id);
                next_table_id += 1;
            }
            if !sh.comments.is_empty() {
                comment_id = Some(next_comment_id);
                next_comment_id += 1;
            }
        }
        let drawing_id = if !chart_ids.is_empty() || !image_ids.is_empty() {
            let d = next_drawing_id;
            next_drawing_id += 1;
            Some(d)
        } else {
            None
        };
        plans.push(SheetExtraPlan {
            drawing_id,
            chart_ids,
            image_ids,
            table_ids,
            comment_id,
        });
    }

    // 1. [Content_Types].xml
    zip.start_file("[Content_Types].xml", opts)?;
    write!(
        zip,
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>"#
    )?;
    for ext in &image_exts {
        let mime = image_mime_for_ext(ext);
        write!(
            zip,
            "\n  <Default Extension=\"{ext}\" ContentType=\"{mime}\"/>"
        )?;
    }
    write!(
        zip,
        r#"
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
    for p in &plans {
        if let Some(d) = p.drawing_id {
            write!(
                zip,
                "\n  <Override PartName=\"/xl/drawings/drawing{d}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.drawing+xml\"/>"
            )?;
        }
        for &c in &p.chart_ids {
            write!(
                zip,
                "\n  <Override PartName=\"/xl/charts/chart{c}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.drawingml.chart+xml\"/>"
            )?;
        }
        for &t in &p.table_ids {
            write!(
                zip,
                "\n  <Override PartName=\"/xl/tables/table{t}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml\"/>"
            )?;
        }
        if let Some(cmt) = p.comment_id {
            write!(
                zip,
                "\n  <Override PartName=\"/xl/comments{cmt}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml\"/>"
            )?;
        }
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
        let state_attr = if wb.sheets[s_idx].hidden {
            " state=\"hidden\""
        } else {
            ""
        };
        write!(
            zip,
            "\n    <sheet name=\"{name}\" sheetId=\"{id}\"{state_attr} r:id=\"rId{id}\"/>"
        )?;
    }
    write!(zip, "\n  </sheets>")?;
    let mut print_area_defs: Vec<(usize, String)> = Vec::new();
    if !visible_only {
        for (pos, &s_idx) in sheet_indices.iter().enumerate() {
            let sh = &wb.sheets[s_idx];
            if let Some((r0, c0, r1, c1)) = sh.effective_print_area() {
                let q_sheet = format!("'{}'", sh.name.replace('\'', "''"));
                let ref_str = format!(
                    "{}!${}${}:${}${}",
                    q_sheet,
                    col_index_to_letters(c0),
                    r0 + 1,
                    col_index_to_letters(c1),
                    r1 + 1
                );
                print_area_defs.push((pos, ref_str));
            }
        }
    }
    if !wb.defined_names.is_empty() || !print_area_defs.is_empty() {
        write!(zip, "\n  <definedNames>")?;
        for (name, refers_to) in &wb.defined_names {
            write!(
                zip,
                "\n    <definedName name=\"{}\">{}</definedName>",
                escape_xml(name),
                escape_xml(refers_to)
            )?;
        }
        for (local_sheet_id, ref_str) in &print_area_defs {
            write!(
                zip,
                "\n    <definedName name=\"_xlnm.Print_Area\" localSheetId=\"{local_sheet_id}\">{}</definedName>",
                escape_xml(ref_str)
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
                CondFormatKind::DataBar { .. }
                    | CondFormatKind::ColorScale3 { .. }
                    | CondFormatKind::IconSet3Arrows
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

    // 6. xl/sharedStrings.xml
    // `visible_only == true` iken yalnızca dışa aktarılan GÖRÜNÜR satır ve sütunların metinlerini yaz (gizli satır/sütun sızıntısı SIFIR!)
    let mut visible_sst_remap: Option<std::collections::HashMap<u32, u32>> = None;
    zip.start_file("xl/sharedStrings.xml", opts)?;
    if visible_only {
        let mut remap: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
        let mut used_ids: Vec<u32> = Vec::new();
        for &s_idx in &sheet_indices {
            let sh = &wb.sheets[s_idx];
            // Yalnızca metin barındırabilecek görünür ve boş olmayan sütunları tara (XFD1048576'da 17B döngüyü önle!)
            let active_text_cols: Vec<usize> = (0..sh.col_count())
                .filter(|&c| {
                    !sh.hidden_cols.contains(&c)
                        && !matches!(sh.columns[c], ColumnData::Empty { .. })
                })
                .collect();
            if active_text_cols.is_empty() {
                continue;
            }
            let row_iter_len = if sh.filter.has_active_rules() {
                sh.filter.visible_rows.len()
            } else {
                sh.row_count
            };
            for out_idx in 0..row_iter_len {
                let phys_row = if sh.filter.has_active_rules() {
                    sh.filter.visible_rows[out_idx] as usize
                } else {
                    out_idx
                };
                if sh.hidden_rows.contains(&(phys_row as u32)) {
                    continue;
                }
                for &c in &active_text_cols {
                    if let Some(tid) = sh.columns[c].get_text_id(phys_row) {
                        if !remap.contains_key(&tid) {
                            let new_id = used_ids.len() as u32;
                            remap.insert(tid, new_id);
                            used_ids.push(tid);
                        }
                    }
                }
            }
        }
        let ulen = used_ids.len();
        write!(
            zip,
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<sst xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" count=\"{ulen}\" uniqueCount=\"{ulen}\">"
        )?;
        for orig_id in used_ids {
            let s = wb.string_pool.get(orig_id);
            write!(zip, "<si><t xml:space=\"preserve\">")?;
            write_escaped_xml(&mut zip, s)?;
            write!(zip, "</t></si>")?;
        }
        write!(zip, "</sst>")?;
        visible_sst_remap = Some(remap);
    } else {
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
    }

    // 7. xl/worksheets/sheet{i}.xml (+ _rels, grafikler, görseller ve Excel tabloları)
    let mut emitted_table_names: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    for (pos, &s_idx) in sheet_indices.iter().enumerate() {
        let plan = &plans[pos];
        let sh = &wb.sheets[s_idx];
        let entry_name = format!("xl/worksheets/sheet{}.xml", pos + 1);
        zip.start_file(&entry_name, opts)?;
        let is_active = pos == active_tab;
        let has_drawing = plan.drawing_id.is_some();
        let table_count = plan.table_ids.len();
        let ext_rels = write_sheet_xml(
            &mut zip,
            sh,
            &wb.string_pool,
            visible_only,
            visible_sst_remap.as_ref(),
            is_active,
            &sheet_cf_dxf_ids[pos],
            has_drawing,
            table_count,
        )?;
        if !ext_rels.is_empty() || has_drawing || table_count > 0 || plan.comment_id.is_some() {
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
            if let Some(d_id) = plan.drawing_id {
                write!(
                    zip,
                    "\n  <Relationship Id=\"rIdD1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing\" Target=\"../drawings/drawing{d_id}.xml\"/>"
                )?;
            }
            for (ti, &t_id) in plan.table_ids.iter().enumerate() {
                write!(
                    zip,
                    "\n  <Relationship Id=\"rIdT{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/table\" Target=\"../tables/table{t_id}.xml\"/>",
                    ti + 1
                )?;
            }
            if let Some(cmt_id) = plan.comment_id {
                write!(
                    zip,
                    "\n  <Relationship Id=\"rIdCmt1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments\" Target=\"../comments{cmt_id}.xml\"/>"
                )?;
            }
            write!(zip, "\n</Relationships>")?;
        }

        // Hücre yorumları (xl/comments{id}.xml)
        if let Some(cmt_id) = plan.comment_id {
            let cmt_path = format!("xl/comments{cmt_id}.xml");
            zip.start_file(&cmt_path, opts)?;
            write_comments_xml(&mut zip, sh)?;
        }

        // Gerçek Excel Tablo XML dosyaları (xl/tables/table{id}.xml)
        for (ti, &t_id) in plan.table_ids.iter().enumerate() {
            let tbl = &sh.tables[ti];
            let tbl_path = format!("xl/tables/table{t_id}.xml");
            zip.start_file(&tbl_path, opts)?;
            write_table_xml(
                &mut zip,
                t_id,
                tbl,
                sh,
                &wb.string_pool,
                &wb.style_table,
                &mut emitted_table_names,
            )?;
        }

        // Gerçek Excel Grafikleri & Gömülü Görseller (xl/drawings/drawing{d}.xml + xl/charts/ + xl/media/)
        if let Some(d_id) = plan.drawing_id {
            for (ci, &c_id) in plan.chart_ids.iter().enumerate() {
                let chart_path = format!("xl/charts/chart{c_id}.xml");
                zip.start_file(&chart_path, opts)?;
                write_chart_xml(&mut zip, &sh.name, &sh.charts[ci])?;
            }
            for (ii, (img_id, ext)) in plan.image_ids.iter().enumerate() {
                let media_path = format!("xl/media/image{img_id}.{ext}");
                zip.start_file(&media_path, opts)?;
                zip.write_all(&sh.images[ii].bytes)?;
            }
            let draw_path = format!("xl/drawings/drawing{d_id}.xml");
            zip.start_file(&draw_path, opts)?;
            write_drawing_xml(&mut zip, &sh.charts, &sh.images)?;

            let draw_rels = format!("xl/drawings/_rels/drawing{d_id}.xml.rels");
            zip.start_file(&draw_rels, opts)?;
            write!(
                zip,
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">"
            )?;
            for (ci, &c_id) in plan.chart_ids.iter().enumerate() {
                write!(
                    zip,
                    "\n  <Relationship Id=\"rIdC{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart\" Target=\"../charts/chart{c_id}.xml\"/>",
                    ci + 1
                )?;
            }
            for (ii, (img_id, ext)) in plan.image_ids.iter().enumerate() {
                write!(
                    zip,
                    "\n  <Relationship Id=\"rIdImg{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"../media/image{img_id}.{ext}\"/>",
                    ii + 1
                )?;
            }
            write!(zip, "\n</Relationships>")?;
        }
    }

    let mut bw = zip.finish()?;
    bw.flush()?;
    let file = bw.into_inner().map_err(|e| IoError::Io(e.into_error()))?;
    file.sync_all()?;
    Ok(())
}

fn write_comments_xml<W: Write>(w: &mut W, sheet: &Sheet) -> Result<(), IoError> {
    write!(
        w,
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<comments xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">\n  <authors><author>AnvilGrid</author></authors>\n  <commentList>"
    )?;
    let mut sorted: Vec<((u32, u32), &String)> =
        sheet.comments.iter().map(|(&k, v)| (k, v)).collect();
    sorted.sort_by_key(|&(k, _)| k);
    for ((r, c), txt) in sorted {
        let cell_ref = format!("{}{}", col_index_to_letters(c as usize), r + 1);
        write!(
            w,
            "\n    <comment ref=\"{cell_ref}\" authorId=\"0\"><text><r><t xml:space=\"preserve\">"
        )?;
        write_escaped_xml(w, txt)?;
        write!(w, "</t></r></text></comment>")?;
    }
    write!(w, "\n  </commentList>\n</comments>")?;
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
        if st.strikethrough {
            write!(w, "<strike/>")?;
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
        let has_align = st.h_align != HAlign::General
            || st.v_align != anvilgrid_core::VAlign::Center
            || st.wrap_text;
        let has_prot = !st.locked || st.hidden_formula;
        write!(
            w,
            "\n    <xf numFmtId=\"{nf}\" fontId=\"{idx}\" fillId=\"{fill_id}\" borderId=\"{border_id}\" xfId=\"0\" applyNumberFormat=\"{}\" applyFont=\"1\" applyFill=\"{}\" applyBorder=\"{}\" applyAlignment=\"{}\"{}>",
            if nf > 0 { 1 } else { 0 },
            if fill_id > 0 { 1 } else { 0 },
            if border_id > 0 { 1 } else { 0 },
            if has_align { 1 } else { 0 },
            if has_prot { " applyProtection=\"1\"" } else { "" }
        )?;
        if has_align {
            let h = match st.h_align {
                HAlign::General => "general",
                HAlign::Left => "left",
                HAlign::Center => "center",
                HAlign::Right => "right",
            };
            let v = match st.v_align {
                anvilgrid_core::VAlign::Top => "top",
                anvilgrid_core::VAlign::Center => "center",
                anvilgrid_core::VAlign::Bottom => "bottom",
            };
            write!(
                w,
                "<alignment horizontal=\"{h}\" vertical=\"{v}\" wrapText=\"{}\"/>",
                if st.wrap_text { 1 } else { 0 }
            )?;
        }
        if has_prot {
            write!(
                w,
                "<protection locked=\"{}\" hidden=\"{}\"/>",
                if st.locked { 1 } else { 0 },
                if st.hidden_formula { 1 } else { 0 }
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

#[allow(clippy::too_many_arguments)]
fn write_sheet_xml<W: Write>(
    w: &mut W,
    sheet: &Sheet,
    pool: &anvilgrid_core::StringPool,
    visible_only: bool,
    sst_remap: Option<&std::collections::HashMap<u32, u32>>,
    is_active: bool,
    cf_dxf_ids: &[Option<usize>],
    has_drawing: bool,
    table_count: usize,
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

    let col_count = sheet.col_count();
    let vis_cols: Vec<usize> = if visible_only {
        (0..col_count)
            .filter(|c| !sheet.hidden_cols.contains(c))
            .collect()
    } else {
        (0..col_count).collect()
    };

    // Column widths & hidden columns
    if !sheet.col_widths.is_empty() {
        if visible_only {
            if !vis_cols.is_empty() {
                write!(w, "\n  <cols>")?;
                for (out_ci, &orig_c) in vis_cols.iter().enumerate() {
                    let px = sheet
                        .col_widths
                        .get(orig_c)
                        .copied()
                        .unwrap_or(anvilgrid_core::DEFAULT_COL_WIDTH);
                    let excel_w = ((px - 8.0) / 7.5).max(4.0);
                    let idx1 = out_ci + 1;
                    write!(
                        w,
                        "<col min=\"{idx1}\" max=\"{idx1}\" width=\"{excel_w:.2}\" customWidth=\"1\"/>"
                    )?;
                }
                write!(w, "</cols>")?;
            }
        } else {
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
    }

    // Precompute output column letters once (`A`, `B`, ..., `AA`) to avoid per-cell allocations
    let out_col_count = vis_cols.len();
    let col_letters: Vec<String> = (0..out_col_count).map(col_index_to_letters).collect();

    write!(w, "\n  <sheetData>")?;

    let vis_rows: Vec<usize> = if visible_only {
        if sheet.filter.has_active_rules() {
            sheet
                .filter
                .visible_rows
                .iter()
                .copied()
                .filter(|r| !sheet.hidden_rows.contains(r))
                .map(|r| r as usize)
                .collect()
        } else {
            (0..sheet.row_count)
                .filter(|&r| !sheet.hidden_rows.contains(&(r as u32)))
                .collect()
        }
    } else {
        Vec::new()
    };
    let row_iter_len = if visible_only {
        vis_rows.len()
    } else {
        sheet.row_count
    };

    // Tek 128 KB yeniden kullanılabilir tampon + itoa/ryu: satır/hücre başına SIFIR heap tahsisi!
    let mut xml_buf: Vec<u8> = Vec::with_capacity(131_072);
    let mut ibuf = itoa::Buffer::new();
    let mut rbuf = ryu::Buffer::new();
    let has_formulas = !visible_only && !sheet.formulas.is_empty();
    let has_row_heights = !visible_only && !sheet.row_heights.is_empty();
    let has_filter_hidden = !visible_only && sheet.filter.has_active_rules();
    let has_hidden_rows = !visible_only && (!sheet.hidden_rows.is_empty() || has_filter_hidden);
    let col_has_styles: Vec<bool> = vis_cols
        .iter()
        .map(|&c| sheet.styles.get(c).map(|s| !s.is_empty()).unwrap_or(false))
        .collect();
    let mut col_has_formulas: Vec<bool> = vec![false; col_count];
    if has_formulas {
        for &(_r, c) in sheet.formulas.keys() {
            let cu = c as usize;
            if cu < col_count {
                col_has_formulas[cu] = true;
            }
        }
    }
    // Seyrek optimizasyon: yalnızca veri, stil veya formül içeren sütunları tara!
    // XFD1048576 gibi uzak tek hücrede 17 milyar yerine ~1M kontrol (<5 ms).
    let active_cols: Vec<(usize, usize)> = vis_cols
        .iter()
        .enumerate()
        .filter(|&(out_ci, &c)| {
            !matches!(sheet.columns[c], ColumnData::Empty { .. })
                || col_has_styles[out_ci]
                || col_has_formulas[c]
        })
        .map(|(out_ci, &c)| (out_ci, c))
        .collect();
    let col_bytes: Vec<&[u8]> = col_letters.iter().map(|s| s.as_bytes()).collect();

    #[inline]
    fn push_cell_open(
        buf: &mut Vec<u8>,
        col_b: &[u8],
        row_str: &[u8],
        sid: u32,
        type_attr: Option<&[u8]>,
        ibuf: &mut itoa::Buffer,
    ) {
        buf.extend_from_slice(b"<c r=\"");
        buf.extend_from_slice(col_b);
        buf.extend_from_slice(row_str);
        buf.push(b'"');
        if sid != 0 {
            buf.extend_from_slice(b" s=\"");
            buf.extend_from_slice(ibuf.format(sid).as_bytes());
            buf.push(b'"');
        }
        if let Some(t) = type_attr {
            buf.extend_from_slice(b" t=\"");
            buf.extend_from_slice(t);
            buf.push(b'"');
        }
    }

    #[inline]
    fn push_escaped_xml(buf: &mut Vec<u8>, s: &str) {
        for &b in s.as_bytes() {
            match b {
                b'&' => buf.extend_from_slice(b"&amp;"),
                b'<' => buf.extend_from_slice(b"&lt;"),
                b'>' => buf.extend_from_slice(b"&gt;"),
                b'"' => buf.extend_from_slice(b"&quot;"),
                b'\'' => buf.extend_from_slice(b"&apos;"),
                0x00..=0x08 | 0x0B | 0x0C | 0x0E..=0x1F => {}
                _ => buf.push(b),
            }
        }
    }

    for out_idx in 0..row_iter_len {
        let phys_row = if visible_only {
            vis_rows[out_idx]
        } else {
            out_idx
        };
        let out_row_1based = out_idx + 1;

        // Tamamen boş satırları hızlıca atla (yalnızca `active_cols` taranır!)
        let mut has_any = false;
        for &(out_ci, c) in &active_cols {
            if !sheet.columns[c].is_cell_empty(phys_row)
                || (col_has_styles[out_ci] && sheet.get_style_id(phys_row, c) != 0)
                || (has_formulas && sheet.formulas.contains_key(&(phys_row as u32, c as u32)))
            {
                has_any = true;
                break;
            }
        }
        let custom_ht = if has_row_heights {
            sheet.row_heights.get(&(phys_row as u32)).copied()
        } else {
            None
        };
        let is_filtered_out = has_filter_hidden
            && phys_row > sheet.filter.header_row
            && !sheet.filter.visible_mask.get(phys_row);
        let is_hidden_row = has_hidden_rows
            && (sheet.hidden_rows.contains(&(phys_row as u32)) || is_filtered_out);
        if !has_any && custom_ht.is_none() && !is_hidden_row {
            continue;
        }

        let row_num_str = ibuf.format(out_row_1based);
        let mut row_num_bytes = [0u8; 24];
        let rlen = row_num_str.len();
        row_num_bytes[..rlen].copy_from_slice(row_num_str.as_bytes());
        let row_b = &row_num_bytes[..rlen];

        xml_buf.extend_from_slice(b"<row r=\"");
        xml_buf.extend_from_slice(row_b);
        xml_buf.push(b'"');
        if let Some(px_h) = custom_ht {
            let pt = (px_h * 0.75).clamp(8.0, 409.0);
            let pt_tenths = (pt * 10.0).round() as i64;
            xml_buf.extend_from_slice(b" ht=\"");
            xml_buf.extend_from_slice(ibuf.format(pt_tenths / 10).as_bytes());
            xml_buf.push(b'.');
            xml_buf.extend_from_slice(ibuf.format((pt_tenths % 10).abs()).as_bytes());
            xml_buf.extend_from_slice(b"\" customHeight=\"1\"");
        }
        if is_hidden_row {
            xml_buf.extend_from_slice(b" hidden=\"1\"");
        }
        xml_buf.push(b'>');

        for &(out_ci, c) in &active_cols {
            let col = &sheet.columns[c];
            let sid = if col_has_styles[out_ci] {
                sheet.get_style_id(phys_row, c)
            } else {
                0
            };
            let empty = col.is_cell_empty(phys_row);
            let formula_opt = if has_formulas {
                sheet.formulas.get(&(phys_row as u32, c as u32))
            } else {
                None
            };
            if empty && sid == 0 && formula_opt.is_none() {
                continue;
            }

            let col_b = col_bytes[out_ci];

            if empty {
                push_cell_open(&mut xml_buf, col_b, row_b, sid, None, &mut ibuf);
                if let Some(f) = formula_opt {
                    let body = f.strip_prefix('=').unwrap_or(f);
                    xml_buf.extend_from_slice(b"><f>");
                    push_escaped_xml(&mut xml_buf, body);
                    xml_buf.extend_from_slice(b"</f></c>");
                } else {
                    xml_buf.extend_from_slice(b"/>");
                }
                continue;
            }

            match col {
                ColumnData::Int { values, .. } => {
                    push_cell_open(&mut xml_buf, col_b, row_b, sid, None, &mut ibuf);
                    xml_buf.push(b'>');
                    if let Some(f) = formula_opt {
                        let body = f.strip_prefix('=').unwrap_or(f);
                        xml_buf.extend_from_slice(b"<f>");
                        push_escaped_xml(&mut xml_buf, body);
                        xml_buf.extend_from_slice(b"</f>");
                    }
                    xml_buf.extend_from_slice(b"<v>");
                    xml_buf.extend_from_slice(ibuf.format(values[phys_row]).as_bytes());
                    xml_buf.extend_from_slice(b"</v></c>");
                }
                ColumnData::Float { values, .. } | ColumnData::Date { values, .. } => {
                    let v = values[phys_row];
                    push_cell_open(&mut xml_buf, col_b, row_b, sid, None, &mut ibuf);
                    xml_buf.push(b'>');
                    if let Some(f) = formula_opt {
                        let body = f.strip_prefix('=').unwrap_or(f);
                        xml_buf.extend_from_slice(b"<f>");
                        push_escaped_xml(&mut xml_buf, body);
                        xml_buf.extend_from_slice(b"</f>");
                    }
                    xml_buf.extend_from_slice(b"<v>");
                    if v.is_finite() {
                        xml_buf.extend_from_slice(rbuf.format(v).as_bytes());
                    } else {
                        xml_buf.push(b'0');
                    }
                    xml_buf.extend_from_slice(b"</v></c>");
                }
                ColumnData::Bool { values, .. } => {
                    push_cell_open(&mut xml_buf, col_b, row_b, sid, Some(b"b"), &mut ibuf);
                    xml_buf.push(b'>');
                    if let Some(f) = formula_opt {
                        let body = f.strip_prefix('=').unwrap_or(f);
                        xml_buf.extend_from_slice(b"<f>");
                        push_escaped_xml(&mut xml_buf, body);
                        xml_buf.extend_from_slice(b"</f>");
                    }
                    xml_buf.extend_from_slice(if values.get(phys_row) {
                        b"<v>1</v></c>"
                    } else {
                        b"<v>0</v></c>"
                    });
                }
                ColumnData::Text { ids, .. } => {
                    if let Some(f) = formula_opt {
                        let body = f.strip_prefix('=').unwrap_or(f);
                        let txt = pool.get(ids[phys_row]);
                        push_cell_open(&mut xml_buf, col_b, row_b, sid, Some(b"str"), &mut ibuf);
                        xml_buf.extend_from_slice(b"><f>");
                        push_escaped_xml(&mut xml_buf, body);
                        xml_buf.extend_from_slice(b"</f><v>");
                        push_escaped_xml(&mut xml_buf, txt);
                        xml_buf.extend_from_slice(b"</v></c>");
                    } else {
                        let out_id = sst_remap
                            .and_then(|m| m.get(&ids[phys_row]).copied())
                            .unwrap_or(ids[phys_row]);
                        push_cell_open(&mut xml_buf, col_b, row_b, sid, Some(b"s"), &mut ibuf);
                        xml_buf.extend_from_slice(b"><v>");
                        xml_buf.extend_from_slice(ibuf.format(out_id).as_bytes());
                        xml_buf.extend_from_slice(b"</v></c>");
                    }
                }
                ColumnData::Mixed { values } => {
                    use anvilgrid_core::column::CompactValue;
                    match values[phys_row] {
                        CompactValue::Empty => {
                            if let Some(f) = formula_opt {
                                let body = f.strip_prefix('=').unwrap_or(f);
                                push_cell_open(&mut xml_buf, col_b, row_b, sid, None, &mut ibuf);
                                xml_buf.extend_from_slice(b"><f>");
                                push_escaped_xml(&mut xml_buf, body);
                                xml_buf.extend_from_slice(b"</f></c>");
                            }
                        }
                        CompactValue::Int(v) => {
                            push_cell_open(&mut xml_buf, col_b, row_b, sid, None, &mut ibuf);
                            xml_buf.push(b'>');
                            if let Some(f) = formula_opt {
                                let body = f.strip_prefix('=').unwrap_or(f);
                                xml_buf.extend_from_slice(b"<f>");
                                push_escaped_xml(&mut xml_buf, body);
                                xml_buf.extend_from_slice(b"</f>");
                            }
                            xml_buf.extend_from_slice(b"<v>");
                            xml_buf.extend_from_slice(ibuf.format(v).as_bytes());
                            xml_buf.extend_from_slice(b"</v></c>");
                        }
                        CompactValue::Float(v) | CompactValue::Date(v) => {
                            push_cell_open(&mut xml_buf, col_b, row_b, sid, None, &mut ibuf);
                            xml_buf.push(b'>');
                            if let Some(f) = formula_opt {
                                let body = f.strip_prefix('=').unwrap_or(f);
                                xml_buf.extend_from_slice(b"<f>");
                                push_escaped_xml(&mut xml_buf, body);
                                xml_buf.extend_from_slice(b"</f>");
                            }
                            xml_buf.extend_from_slice(b"<v>");
                            if v.is_finite() {
                                xml_buf.extend_from_slice(rbuf.format(v).as_bytes());
                            } else {
                                xml_buf.push(b'0');
                            }
                            xml_buf.extend_from_slice(b"</v></c>");
                        }
                        CompactValue::Bool(b) => {
                            push_cell_open(&mut xml_buf, col_b, row_b, sid, Some(b"b"), &mut ibuf);
                            xml_buf.push(b'>');
                            if let Some(f) = formula_opt {
                                let body = f.strip_prefix('=').unwrap_or(f);
                                xml_buf.extend_from_slice(b"<f>");
                                push_escaped_xml(&mut xml_buf, body);
                                xml_buf.extend_from_slice(b"</f>");
                            }
                            xml_buf.extend_from_slice(if b {
                                b"<v>1</v></c>"
                            } else {
                                b"<v>0</v></c>"
                            });
                        }
                        CompactValue::Text(id) => {
                            if let Some(f) = formula_opt {
                                let body = f.strip_prefix('=').unwrap_or(f);
                                let txt = pool.get(id);
                                push_cell_open(&mut xml_buf, col_b, row_b, sid, Some(b"str"), &mut ibuf);
                                xml_buf.extend_from_slice(b"><f>");
                                push_escaped_xml(&mut xml_buf, body);
                                xml_buf.extend_from_slice(b"</f><v>");
                                push_escaped_xml(&mut xml_buf, txt);
                                xml_buf.extend_from_slice(b"</v></c>");
                            } else {
                                let out_id = sst_remap
                                    .and_then(|m| m.get(&id).copied())
                                    .unwrap_or(id);
                                push_cell_open(&mut xml_buf, col_b, row_b, sid, Some(b"s"), &mut ibuf);
                                xml_buf.extend_from_slice(b"><v>");
                                xml_buf.extend_from_slice(ibuf.format(out_id).as_bytes());
                                xml_buf.extend_from_slice(b"</v></c>");
                            }
                        }
                        CompactValue::Error(id) => {
                            let err_str = pool.get(id);
                            push_cell_open(&mut xml_buf, col_b, row_b, sid, Some(b"e"), &mut ibuf);
                            xml_buf.push(b'>');
                            if let Some(f) = formula_opt {
                                let body = f.strip_prefix('=').unwrap_or(f);
                                xml_buf.extend_from_slice(b"<f>");
                                push_escaped_xml(&mut xml_buf, body);
                                xml_buf.extend_from_slice(b"</f>");
                            }
                            xml_buf.extend_from_slice(b"<v>");
                            push_escaped_xml(&mut xml_buf, err_str);
                            xml_buf.extend_from_slice(b"</v></c>");
                        }
                    }
                }
                ColumnData::Empty { .. } => {}
            }
        }
        xml_buf.extend_from_slice(b"</row>");
        if xml_buf.len() >= 120 * 1024 {
            w.write_all(&xml_buf)?;
            xml_buf.clear();
        }
    }

    if !xml_buf.is_empty() {
        w.write_all(&xml_buf)?;
        xml_buf.clear();
    }
    write!(w, "</sheetData>")?;

    // Sayfa Koruması (OOXML XSD sırası: sheetData -> sheetProtection -> scenarios -> autoFilter)
    if !visible_only && sheet.protected {
        write!(
            w,
            "\n  <sheetProtection sheet=\"1\" objects=\"1\" scenarios=\"1\"/>"
        )?;
    }

    // G15: Senaryo Yöneticisi (<scenarios>)
    if !visible_only && !sheet.scenarios.is_empty() {
        write!(w, "\n  <scenarios current=\"0\" show=\"0\">")?;
        for sc in &sheet.scenarios {
            write!(
                w,
                "\n    <scenario name=\"{}\" count=\"{}\" locked=\"0\" hidden=\"0\">",
                escape_xml(&sc.name),
                sc.changes.len()
            )?;
            for &(r, c, ref val) in &sc.changes {
                let cell_ref = format!("{}{}", col_index_to_letters(c as usize), r + 1);
                write!(
                    w,
                    "<inputCells r=\"{}\" val=\"{}\"/>",
                    cell_ref,
                    escape_xml(val)
                )?;
            }
            write!(w, "</scenario>")?;
        }
        write!(w, "\n  </scenarios>")?;
    }

    // G03: AutoFilter kriterleri (<filterColumn> / <filters> / <customFilters>)
    if sheet.filter.enabled && out_col_count > 0 && row_iter_len > 0 && (visible_only || table_count == 0)
    {
        let last_col = &col_letters[out_col_count - 1];
        let hdr_row_1 = if visible_only {
            1
        } else {
            (sheet.filter.header_row + 1).min(row_iter_len)
        };
        let ref_str = format!("A{hdr_row_1}:{last_col}{row_iter_len}");
        write_autofilter_xml(w, sheet, &ref_str, visible_only, 0, None)?;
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
                    let esc = escape_xml(&s.replace('"', "\"\""));
                    write!(
                        w,
                        "<cfRule type=\"cellIs\"{dxf_attr} priority=\"{priority}\" operator=\"equal\"><formula>&quot;{esc}&quot;</formula></cfRule>"
                    )?;
                }
                CondFormatKind::ContainsText(s) => {
                    let text_attr_esc = escape_xml(s);
                    let formula_esc = escape_xml(&s.replace('"', "\"\""));
                    let tl = format!("{}{}", col_index_to_letters(rule.c0), rule.r0 + 1);
                    write!(
                        w,
                        "<cfRule type=\"containsText\"{dxf_attr} priority=\"{priority}\" operator=\"containsText\" text=\"{text_attr_esc}\"><formula>NOT(ISERROR(SEARCH(&quot;{formula_esc}&quot;,{tl})))</formula></cfRule>"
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
                CondFormatKind::IconSet3Arrows => {
                    write!(
                        w,
                        "<cfRule type=\"iconSet\" priority=\"{priority}\"><iconSet iconSet=\"3Arrows\"><cfvo type=\"percent\" val=\"0\"/><cfvo type=\"percent\" val=\"33\"/><cfvo type=\"percent\" val=\"67\"/></iconSet></cfRule>"
                    )?;
                }
                CondFormatKind::Formula(f) => {
                    let expr = f.trim().strip_prefix('=').unwrap_or(f.trim());
                    let esc = escape_xml(expr);
                    write!(
                        w,
                        "<cfRule type=\"expression\"{dxf_attr} priority=\"{priority}\"><formula>{esc}</formula></cfRule>"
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
                    let joined = escape_xml(&items.join(",").replace('"', "\"\""));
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

    // Sayfa Düzeni & Baskı Ayarları (OOXML XSD sırası: hyperlinks -> printOptions -> pageMargins -> pageSetup -> rowBreaks -> colBreaks)
    if !visible_only && sheet.page_setup != anvilgrid_core::PageSetup::default() {
        let gl = if sheet.page_setup.print_gridlines { 1 } else { 0 };
        write!(w, "\n  <printOptions gridLines=\"{gl}\"/>")?;
        let (ml, mr, mt, mb) = sheet.page_setup.ooxml_margins_inches();
        write!(
            w,
            "\n  <pageMargins left=\"{ml:.4}\" right=\"{mr:.4}\" top=\"{mt:.4}\" bottom=\"{mb:.4}\" header=\"0.3\" footer=\"0.3\"/>"
        )?;
        let orient = if sheet.page_setup.landscape {
            "landscape"
        } else {
            "portrait"
        };
        let paper = sheet.page_setup.paper_size.ooxml_code();
        let ftw = if sheet.page_setup.fit_to_width { 1 } else { 0 };
        write!(
            w,
            "\n  <pageSetup paperSize=\"{paper}\" orientation=\"{orient}\" fitToWidth=\"{ftw}\" fitToHeight=\"0\"/>"
        )?;
    }

    if !visible_only {
        let mut rbs: Vec<u32> = sheet
            .manual_row_breaks
            .iter()
            .copied()
            .filter(|&r| r > 0)
            .collect();
        rbs.sort_unstable();
        rbs.dedup();
        if !rbs.is_empty() {
            let n = rbs.len();
            write!(w, "\n  <rowBreaks count=\"{n}\" manualBreakCount=\"{n}\">")?;
            for r in rbs {
                write!(w, "<brk id=\"{r}\" max=\"16383\" man=\"1\"/>")?;
            }
            write!(w, "</rowBreaks>")?;
        }

        let mut cbs: Vec<u32> = sheet
            .manual_col_breaks
            .iter()
            .copied()
            .filter(|&c| c > 0)
            .collect();
        cbs.sort_unstable();
        cbs.dedup();
        if !cbs.is_empty() {
            let n = cbs.len();
            write!(w, "\n  <colBreaks count=\"{n}\" manualBreakCount=\"{n}\">")?;
            for c in cbs {
                write!(w, "<brk id=\"{c}\" max=\"1048575\" man=\"1\"/>")?;
            }
            write!(w, "</colBreaks>")?;
        }
    }

    // Çizim / Grafik / Görsel bağlantısı (OOXML XSD sırası: pageSetup -> drawing -> tableParts)
    if !visible_only && has_drawing {
        write!(w, "\n  <drawing r:id=\"rIdD1\"/>")?;
    }

    // Gerçek Excel Tablo bağlantıları (OOXML XSD sırası: drawing -> tableParts)
    if !visible_only && table_count > 0 {
        write!(w, "\n  <tableParts count=\"{table_count}\">")?;
        for ti in 1..=table_count {
            write!(w, "<tablePart r:id=\"rIdT{ti}\"/>")?;
        }
        write!(w, "</tableParts>")?;
    }

    write!(w, "\n</worksheet>")?;
    Ok(ext_rels)
}

/// Gerçek MS Excel Tablo XML dosyası (`xl/tables/table{id}.xml`).
fn write_table_xml<W: Write>(
    w: &mut W,
    table_id: usize,
    tbl: &TableSpec,
    sheet: &Sheet,
    pool: &anvilgrid_core::StringPool,
    style_table: &anvilgrid_core::StyleTable,
    emitted_table_names: &mut std::collections::HashSet<String>,
) -> Result<(), IoError> {
    let ref_str = format!(
        "{}{}:{}{}",
        col_index_to_letters(tbl.c0),
        tbl.r0 + 1,
        col_index_to_letters(tbl.c1),
        tbl.r1 + 1
    );
    let safe_name: String = tbl
        .name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect();
    let base_name = if safe_name.is_empty() || safe_name.chars().next().unwrap().is_ascii_digit() {
        format!("Table{table_id}")
    } else {
        safe_name
    };
    let mut final_name = base_name.clone();
    let mut dup_idx = 2usize;
    while !emitted_table_names.insert(final_name.to_ascii_lowercase()) {
        final_name = format!("{base_name}_{dup_idx}");
        dup_idx += 1;
    }
    let col_cnt = tbl.c1.saturating_sub(tbl.c0) + 1;
    write!(
        w,
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<table xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" id=\"{table_id}\" name=\"{final_name}\" displayName=\"{final_name}\" ref=\"{ref_str}\" totalsRowShown=\"0\">"
    )?;
    if tbl.has_filter {
        write_autofilter_xml(w, sheet, &ref_str, false, tbl.c0, Some(tbl.c1))?;
    }
    write!(w, "\n  <tableColumns count=\"{col_cnt}\">")?;
    let mut used_names: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut buf = String::new();
    for (offset, c) in (tbl.c0..=tbl.c1).enumerate() {
        buf.clear();
        if tbl.r0 < sheet.row_count && c < sheet.col_count() {
            sheet.format_cell_into(tbl.r0, c, pool, style_table, &mut buf);
        }
        let base = if buf.trim().is_empty() {
            format!("Sutun{}", offset + 1)
        } else {
            buf.trim().to_string()
        };
        let mut candidate = base.clone();
        let mut suffix = 2usize;
        while !used_names.insert(candidate.to_lowercase()) {
            candidate = format!("{base}{suffix}");
            suffix += 1;
        }
        write!(
            w,
            "\n    <tableColumn id=\"{}\" name=\"{}\"/>",
            offset + 1,
            escape_xml(&candidate)
        )?;
    }
    write!(w, "\n  </tableColumns>")?;
    let style_name = if tbl.style_name.is_empty() {
        "TableStyleMedium2"
    } else {
        tbl.style_name.as_str()
    };
    write!(
        w,
        "\n  <tableStyleInfo name=\"{}\" showFirstColumn=\"0\" showLastColumn=\"0\" showRowStripes=\"1\" showColumnStripes=\"0\"/>\n</table>",
        escape_xml(style_name)
    )?;
    Ok(())
}

/// Gerçek MS Excel DrawingML grafikleri ve gömülü görselleri yerleştiren `xl/drawings/drawing{id}.xml`.
fn write_drawing_xml<W: Write>(
    w: &mut W,
    charts: &[ChartSpec],
    images: &[EmbeddedImage],
) -> Result<(), IoError> {
    write!(
        w,
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<xdr:wsDr xmlns:xdr=\"http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">"
    )?;
    for (i, ch) in charts.iter().enumerate() {
        let from_col = 6 + (i % 2) * 8;
        let from_row = 1 + (i / 2) * 16;
        let to_col = from_col + 7;
        let to_row = from_row + 14;
        let rid = format!("rIdC{}", i + 1);
        let obj_id = i + 2;
        let title = escape_xml(&ch.title);
        write!(
            w,
            r#"
  <xdr:twoCellAnchor>
    <xdr:from><xdr:col>{from_col}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{from_row}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>
    <xdr:to><xdr:col>{to_col}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{to_row}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>
    <xdr:graphicFrame macro="">
      <xdr:nvGraphicFramePr>
        <xdr:cNvPr id="{obj_id}" name="Grafik {obj_id} — {title}"/>
        <xdr:cNvGraphicFramePr/>
      </xdr:nvGraphicFramePr>
      <xdr:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></xdr:xfrm>
      <a:graphic>
        <a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart">
          <c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="{rid}"/>
        </a:graphicData>
      </a:graphic>
    </xdr:graphicFrame>
    <xdr:clientData/>
  </xdr:twoCellAnchor>"#
        )?;
    }
    for (i, img) in images.iter().enumerate() {
        let from_col = img.anchor_col;
        let from_row = img.anchor_row;
        let to_col = from_col + ((img.width_px.max(96) / 96) as usize).max(2);
        let to_row = from_row + ((img.height_px.max(66) / 22) as usize).max(4);
        let rid = format!("rIdImg{}", i + 1);
        let obj_id = charts.len() + i + 100;
        let name = escape_xml(&img.name);
        write!(
            w,
            r#"
  <xdr:twoCellAnchor>
    <xdr:from><xdr:col>{from_col}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{from_row}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>
    <xdr:to><xdr:col>{to_col}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{to_row}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>
    <xdr:pic>
      <xdr:nvPicPr>
        <xdr:cNvPr id="{obj_id}" name="{name}"/>
        <xdr:cNvPicPr><a:picLocks noChangeAspect="1"/></xdr:cNvPicPr>
      </xdr:nvPicPr>
      <xdr:blipFill>
        <a:blip r:embed="{rid}"/>
        <a:stretch><a:fillRect/></a:stretch>
      </xdr:blipFill>
      <xdr:spPr>
        <a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></a:xfrm>
        <a:prstGeom prst="rect"><a:avLst/></a:prstGeom>
      </xdr:spPr>
    </xdr:pic>
    <xdr:clientData/>
  </xdr:twoCellAnchor>"#
        )?;
    }
    write!(w, "\n</xdr:wsDr>")?;
    Ok(())
}

/// Gerçek MS Excel ChartML dosyası (`xl/charts/chart{id}.xml` — Bar / Line / Pie).
fn write_chart_xml<W: Write>(
    w: &mut W,
    sheet_name: &str,
    spec: &ChartSpec,
) -> Result<(), IoError> {
    let q_sheet = format!("'{}'", sheet_name.replace('\'', "''"));
    let lbl_col = col_index_to_letters(spec.label_col);
    let val_col = col_index_to_letters(spec.value_col);
    let r0 = spec.r0 + 1;
    let r1 = spec.r1.max(spec.r0) + 1;
    let cat_ref = escape_xml(&format!("{q_sheet}!${lbl_col}${r0}:${lbl_col}${r1}"));
    let val_ref = escape_xml(&format!("{q_sheet}!${val_col}${r0}:${val_col}${r1}"));
    let title = escape_xml(if spec.title.trim().is_empty() {
        "Grafik"
    } else {
        spec.title.trim()
    });

    write!(
        w,
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <c:chart>
    <c:title>
      <c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>{title}</a:t></a:r></a:p></c:rich></c:tx>
      <c:overlay val="0"/>
    </c:title>
    <c:plotArea>
      <c:layout/>"#
    )?;

    let ser_xml = format!(
        "<c:ser><c:idx val=\"0\"/><c:order val=\"0\"/><c:tx><c:v>{title}</c:v></c:tx><c:cat><c:strRef><c:f>{cat_ref}</c:f></c:strRef></c:cat><c:val><c:numRef><c:f>{val_ref}</c:f></c:numRef></c:val></c:ser>"
    );

    match spec.kind {
        ChartKind::Bar => {
            write!(
                w,
                r#"
      <c:barChart>
        <c:barDir val="col"/>
        <c:grouping val="clustered"/>
        {ser_xml}
        <c:axId val="100"/>
        <c:axId val="200"/>
      </c:barChart>
      <c:catAx><c:axId val="100"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="b"/><c:tickLblPos val="nextTo"/><c:crossAx val="200"/><c:crosses val="autoZero"/></c:catAx>
      <c:valAx><c:axId val="200"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="l"/><c:tickLblPos val="nextTo"/><c:crossAx val="100"/><c:crosses val="autoZero"/></c:valAx>"#
            )?;
        }
        ChartKind::Line => {
            write!(
                w,
                r#"
      <c:lineChart>
        <c:grouping val="standard"/>
        {ser_xml}
        <c:axId val="100"/>
        <c:axId val="200"/>
      </c:lineChart>
      <c:catAx><c:axId val="100"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="b"/><c:tickLblPos val="nextTo"/><c:crossAx val="200"/><c:crosses val="autoZero"/></c:catAx>
      <c:valAx><c:axId val="200"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="l"/><c:tickLblPos val="nextTo"/><c:crossAx val="100"/><c:crosses val="autoZero"/></c:valAx>"#
            )?;
        }
        ChartKind::Pie => {
            write!(
                w,
                r#"
      <c:pieChart>
        {ser_xml}
      </c:pieChart>"#
            )?;
        }
    }

    write!(
        w,
        r#"
    </c:plotArea>
    <c:legend><c:legendPos val="b"/><c:overlay val="0"/></c:legend>
    <c:plotVisOnly val="1"/>
  </c:chart>
</c:chartSpace>"#
    )?;
    Ok(())
}

fn write_autofilter_xml<W: Write>(
    w: &mut W,
    sheet: &Sheet,
    ref_str: &str,
    visible_only: bool,
    col_offset: usize,
    max_col: Option<usize>,
) -> std::io::Result<()> {
    let matching_rules: Vec<(usize, &anvilgrid_core::ColumnFilterRule)> = if !visible_only
        && sheet.filter.has_active_rules()
    {
        sheet
            .filter
            .rules
            .iter()
            .filter(|(&col_idx, rule)| {
                rule.is_active()
                    && col_idx >= col_offset
                    && max_col.map_or(true, |mc| col_idx <= mc)
            })
            .map(|(&col_idx, rule)| (col_idx, rule))
            .collect()
    } else {
        Vec::new()
    };
    if !matching_rules.is_empty() {
        write!(w, "\n  <autoFilter ref=\"{ref_str}\">")?;
        for (col_idx, rule) in matching_rules {
            let rel_col = col_idx - col_offset;
            write!(w, "\n    <filterColumn colId=\"{rel_col}\">")?;
            if let Some(ref allowed) = rule.allowed_values {
                let blank_attr = if rule.include_blanks {
                    " blank=\"1\""
                } else {
                    ""
                };
                let mut vals: Vec<&String> = allowed.iter().collect();
                vals.sort();
                if vals.is_empty() {
                    write!(w, "<filters{blank_attr}/>")?;
                } else {
                    write!(w, "<filters{blank_attr}>")?;
                    for v in vals {
                        write!(w, "<filter val=\"{}\"/>", escape_xml(v))?;
                    }
                    write!(w, "</filters>")?;
                }
            } else if let Some(ref cond) = rule.condition {
                write_filter_condition_xml(w, cond)?;
            }
            write!(w, "</filterColumn>")?;
        }
        write!(w, "\n  </autoFilter>")?;
    } else {
        write!(w, "\n  <autoFilter ref=\"{ref_str}\"/>")?;
    }
    Ok(())
}

fn write_filter_condition_xml<W: Write>(w: &mut W, cond: &FilterCondition) -> std::io::Result<()> {
    match cond {
        FilterCondition::Equals(s) => write!(
            w,
            "<customFilters><customFilter operator=\"equal\" val=\"{}\"/></customFilters>",
            escape_xml(s)
        ),
        FilterCondition::NotEquals(s) => write!(
            w,
            "<customFilters><customFilter operator=\"notEqual\" val=\"{}\"/></customFilters>",
            escape_xml(s)
        ),
        FilterCondition::Contains(s) => write!(
            w,
            "<customFilters><customFilter operator=\"equal\" val=\"*{}*\"/></customFilters>",
            escape_xml(s)
        ),
        FilterCondition::NotContains(s) => write!(
            w,
            "<customFilters><customFilter operator=\"notEqual\" val=\"*{}*\"/></customFilters>",
            escape_xml(s)
        ),
        FilterCondition::StartsWith(s) => write!(
            w,
            "<customFilters><customFilter operator=\"equal\" val=\"{}*\"/></customFilters>",
            escape_xml(s)
        ),
        FilterCondition::EndsWith(s) => write!(
            w,
            "<customFilters><customFilter operator=\"equal\" val=\"*{}\"/></customFilters>",
            escape_xml(s)
        ),
        FilterCondition::GreaterThan(v) => write!(
            w,
            "<customFilters><customFilter operator=\"greaterThan\" val=\"{v}\"/></customFilters>"
        ),
        FilterCondition::GreaterOrEqual(v) => write!(
            w,
            "<customFilters><customFilter operator=\"greaterThanOrEqual\" val=\"{v}\"/></customFilters>"
        ),
        FilterCondition::LessThan(v) => write!(
            w,
            "<customFilters><customFilter operator=\"lessThan\" val=\"{v}\"/></customFilters>"
        ),
        FilterCondition::LessOrEqual(v) => write!(
            w,
            "<customFilters><customFilter operator=\"lessThanOrEqual\" val=\"{v}\"/></customFilters>"
        ),
        FilterCondition::Between(lo, hi) => write!(
            w,
            "<customFilters and=\"1\"><customFilter operator=\"greaterThanOrEqual\" val=\"{lo}\"/><customFilter operator=\"lessThanOrEqual\" val=\"{hi}\"/></customFilters>"
        ),
        FilterCondition::AboveAverage => write!(w, "<dynamicFilter type=\"aboveAverage\"/>"),
        FilterCondition::BelowAverage => write!(w, "<dynamicFilter type=\"belowAverage\"/>"),
        FilterCondition::IsBlank => write!(w, "<filters blank=\"1\"/>"),
        FilterCondition::IsNotBlank => write!(
            w,
            "<customFilters><customFilter operator=\"notEqual\" val=\"\"/></customFilters>"
        ),
    }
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

fn normalize_image_ext(raw_ext: &str, bytes: &[u8]) -> String {
    let cleaned: String = raw_ext
        .trim()
        .trim_start_matches('.')
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if !cleaned.is_empty() {
        return cleaned;
    }
    crate::xlsx_reader::sniff_image_ext_from_bytes(bytes)
        .unwrap_or("png")
        .to_string()
}

fn image_mime_for_ext(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" | "jpeg" | "jfif" => "image/jpeg",
        "bmp" => "image/bmp",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "tif" | "tiff" => "image/tiff",
        "ico" => "image/x-icon",
        _ => "application/octet-stream",
    }
}
