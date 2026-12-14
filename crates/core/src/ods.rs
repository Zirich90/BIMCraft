//! ODS catalogue and workbook exchange, and a spreadsheet of one table as OpenDocument (`.ods`, OASIS ODF 1.2), written by
//! hand as `xlsx.rs` writes a workbook: the `mimetype` first and stored, as ODF asks, then the manifest and the content,
//! deflated. The first row in bold; numbers as numbers a spreadsheet can sum; text with its runs of spaces kept. Nothing is
//! read back.
pub use crate::low_voltage::catalogue::{
    MAX_CELL, MAX_ROWS, apply_catalogue, catalogue_rows, pending_products, placeholder_element, read, transfer_rows, write,
};
pub(crate) use crate::low_voltage::catalogue::{read_workbook, sync_bound, workbook_exists, workbook_path};

use crate::xlsx::{Cell, Part, escape, sheet_name, zip};

const MIMETYPE: &str = "application/vnd.oasis.opendocument.spreadsheet";

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.2"><manifest:file-entry manifest:full-path="/" manifest:version="1.2" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/><manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/></manifest:manifest>"#;

/// A spreadsheet of one table named `name` (cut to what a sheet name may hold), its first row `headings` in bold, then `rows`.
pub fn spreadsheet(name: &str, headings: &[String], rows: &[Vec<Cell>]) -> Vec<u8> {
    styled_spreadsheet(name, headings, rows, None)
}

pub(crate) fn styled_spreadsheet(name: &str, headings: &[String], rows: &[Vec<Cell>], style: Option<&crate::text::TextType>) -> Vec<u8> {
    styled_workbook(name, headings, rows, style, None)
}

pub(crate) struct ExtraSheet {
    pub name: &'static str,
    pub widths_mm: &'static [u16],
    pub headings: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
}
impl ExtraSheet {
    pub fn append(&self, xml: &mut String) {
        append_table(xml, self.name, &self.headings, &self.rows, self.widths_mm);
    }
}
pub(crate) fn styled_workbook(
    name: &str,
    headings: &[String],
    rows: &[Vec<Cell>],
    style: Option<&crate::text::TextType>,
    extra: Option<&ExtraSheet>,
) -> Vec<u8> {
    let content = content(&sheet_name(name), headings, rows, style, extra);
    zip(&[
        Part { name: "mimetype", data: MIMETYPE.as_bytes(), store: true },
        Part { name: "META-INF/manifest.xml", data: MANIFEST.as_bytes(), store: false },
        Part { name: "content.xml", data: content.as_bytes(), store: false },
    ])
}

/// Text as a paragraph holds it: escaped, a run of spaces (which XML would fold into one) kept as `text:s`.
fn paragraph(s: &str) -> String {
    let mut out = String::from("<text:p>");
    let mut spaces = 0;
    let flush = |out: &mut String, n: usize| match n {
        0 => {}
        1 => out.push(' '),
        n => out.push_str(&format!(" <text:s text:c=\"{}\"/>", n - 1)),
    };
    for c in escape(s).chars() {
        if c == ' ' {
            spaces += 1;
            continue;
        }
        flush(&mut out, spaces);
        spaces = 0;
        out.push(c);
    }
    flush(&mut out, spaces);
    out.push_str("</text:p>");
    out
}

pub(crate) fn cell_styles(style: Option<&crate::text::TextType>, extra: Option<&ExtraSheet>) -> String {
    let props = style.map_or_else(String::new, |t| {
        format!(r#" fo:font-family="{}" style:text-scale="{}%""#, quick_xml::escape::escape(&t.font), (100. * t.width_factor).round())
    });
    let mut columns = String::new();
    if let Some(sheet) = extra {
        for (i, width) in sheet.widths_mm.iter().enumerate() {
            columns.push_str(&format!(r#"<style:style style:name="extra{i}" style:family="table-column"><style:table-column-properties style:column-width="{width}mm"/></style:style>"#));
        }
    }
    format!(
        r#"<office:automatic-styles>{columns}<style:style style:name="body" style:family="table-cell"><style:text-properties{props}/></style:style><style:style style:name="bold" style:family="table-cell"><style:text-properties fo:font-weight="bold"{props}/></style:style></office:automatic-styles>"#
    )
}

fn content(
    name: &str,
    headings: &[String],
    rows: &[Vec<Cell>],
    style: Option<&crate::text::TextType>,
    extra: Option<&ExtraSheet>,
) -> String {
    let mut out = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" office:version="1.2">"#,
    );
    out.push_str(&cell_styles(style, extra));
    out.push_str("<office:body><office:spreadsheet>");
    append_table(&mut out, name, headings, rows, &[]);
    if let Some(sheet) = extra {
        sheet.append(&mut out);
    }
    out.push_str("</office:spreadsheet></office:body></office:document-content>");
    out
}
fn append_table(out: &mut String, name: &str, headings: &[String], rows: &[Vec<Cell>], widths: &[u16]) {
    let columns = rows.iter().map(Vec::len).chain([headings.len()]).max().unwrap_or(0).max(1);
    out.push_str(&format!("<table:table table:name=\"{}\">", escape(name)));
    if widths.len() == columns {
        for i in 0..columns {
            out.push_str(&format!(r#"<table:table-column table:style-name="extra{i}" table:default-cell-style-name="body"/>"#));
        }
    } else {
        out.push_str(&format!("<table:table-column table:default-cell-style-name=\"body\" table:number-columns-repeated=\"{columns}\"/>"));
    }
    out.push_str("<table:table-row>");
    for h in headings {
        out.push_str(&format!(
            "<table:table-cell table:style-name=\"bold\" office:value-type=\"string\">{}</table:table-cell>",
            paragraph(h)
        ));
    }
    out.push_str("</table:table-row>");
    for row in rows {
        out.push_str("<table:table-row>");
        for cell in row {
            match cell {
                Cell::Text(s) => {
                    out.push_str(&format!("<table:table-cell office:value-type=\"string\">{}</table:table-cell>", paragraph(s)));
                }
                Cell::Number(x) if x.is_finite() => {
                    out.push_str(&format!(
                        "<table:table-cell office:value-type=\"float\" office:value=\"{x}\">{}</table:table-cell>",
                        paragraph(&x.to_string())
                    ));
                }
                Cell::Number(_) | Cell::Empty => out.push_str("<table:table-cell/>"),
            }
        }
        out.push_str("</table:table-row>");
    }
    out.push_str("</table:table>");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spreadsheet_starts_with_its_mimetype_stored_and_holds_its_table() {
        let rows = vec![
            vec![Cell::Text("Living  room <1>".into()), Cell::Number(24.5), Cell::Empty],
            vec![Cell::Text("Total".into()), Cell::Number(f64::NAN)],
        ];
        let b = spreadsheet("Rooms: [all]", &["Name".into(), "Area".into(), "Note".into()], &rows);
        // What ODF asks first: the mimetype, stored, its name at byte 30 and its text right after.
        assert_eq!(&b[..4], &[0x50, 0x4b, 0x03, 0x04]);
        assert_eq!(u16::from_le_bytes([b[8], b[9]]), 0, "stored");
        assert_eq!(&b[30..38], b"mimetype");
        assert_eq!(&b[38..38 + MIMETYPE.len()], MIMETYPE.as_bytes());
        let parts = crate::xlsx::unzip(&b);
        assert_eq!(parts.keys().collect::<Vec<_>>(), ["META-INF/manifest.xml", "content.xml", "mimetype"]);
        let c = &parts["content.xml"];
        assert!(c.contains("table:name=\"Rooms all\""), "a sheet name holds none of []:*?/ {c}");
        assert!(c.contains("table:style-name=\"bold\" office:value-type=\"string\"><text:p>Name</text:p>"));
        assert!(c.contains("<text:p>Living <text:s text:c=\"1\"/>room &lt;1&gt;</text:p>"), "{c}");
        assert!(c.contains("office:value-type=\"float\" office:value=\"24.5\""));
        assert_eq!(c.matches("<table:table-row>").count(), 3);
        assert!(!c.contains("NaN"));
    }
}
