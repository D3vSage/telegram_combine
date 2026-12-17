//! Text-only cells. Never interpret public channel titles as formulas.
use std::io::{Seek, Write};
use tauri_plugin_dialog::DialogExt;

fn sheet<W: Write + Seek>(out: W, rows: &[Vec<String>]) -> std::io::Result<()> {
    let mut zip = zip::ZipWriter::new(out);
    let options = zip::write::SimpleFileOptions::default();
    for (name, xml) in [
        (
            "[Content_Types].xml",
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
        ),
        (
            "xl/workbook.xml",
            r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Report" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
        ),
    ] {
        zip.start_file(name, options)?;
        zip.write_all(xml.as_bytes())?;
    }
    zip.start_file("xl/worksheets/sheet1.xml", options)?;
    write!(
        zip,
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>"#
    )?;
    for row in rows {
        write!(zip, "<row>")?;
        for cell in row {
            let value: String = cell
                .chars()
                .filter(|c| !c.is_control() || *c == '\n')
                .collect();
            let text = value
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            write!(
                zip,
                r#"<c t="inlineStr"><is><t xml:space="preserve">{text}</t></is></c>"#
            )?;
        }
        write!(zip, "</row>")?;
    }
    write!(zip, "</sheetData></worksheet>")?;
    zip.finish()?;
    Ok(())
}

#[tauri::command]
pub async fn export_report(
    app: tauri::AppHandle,
    ext: String,
    text: String,
    rows: Vec<Vec<String>>,
) -> Result<bool, String> {
    if !matches!(ext.as_str(), "xlsx" | "csv" | "json" | "txt") {
        return Err("Invalid format".into());
    }
    tokio::task::spawn_blocking(move || {
        let Some(file) = app
            .dialog()
            .file()
            .add_filter("Report", &[&ext])
            .set_file_name(format!("combine.{ext}"))
            .blocking_save_file()
        else {
            return Ok(false);
        };
        let path = file.into_path().map_err(|_| "File path")?;
        if path.extension().and_then(|e| e.to_str()) != Some(&ext) {
            return Err("Check file extension".into());
        }
        crate::persistence::replace(&path, |file| {
            if ext == "xlsx" {
                sheet(file, &rows)
            } else {
                file.write_all(text.as_bytes())
            }
        })
        .map_err(|_| "Export failed")?;
        Ok(true)
    })
    .await
    .map_err(|_| "Export failed")?
}
