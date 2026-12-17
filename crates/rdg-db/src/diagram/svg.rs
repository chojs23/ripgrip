//! Writes a diagram as a picture. It is always light, as it is often printed or put into
//! a document.

use std::fmt::Write;

use super::{ARROW, Diagram, GLYPH_WIDTH, MARK_WIDTH, PADDING, Point, ROW_HEIGHT, TEXT_SIZE, TITLE_HEIGHT};

const MARGIN: f32 = 24.;
const TEXT: &str = "#1e1f22";
const FAINT: &str = "#6c707e";
const EDGE: &str = "#c9ccd6";
const LINE: &str = "#818594";
const TITLE: &str = "#e3ebfe";

pub fn write(diagram: &Diagram) -> String {
    let (corner, (width, height)) = diagram.extent();
    // Lines that go around a box reach out of the extent.
    let (width, height) = (width + 2. * MARGIN + 60., height + 2. * MARGIN);
    let (left, top) = (corner.x - MARGIN, corner.y - MARGIN);
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width:.0}\" height=\"{height:.0}\" \
         viewBox=\"{left:.1} {top:.1} {width:.1} {height:.1}\" font-family=\"'JetBrains Mono', Menlo, Consolas, \
         monospace\" font-size=\"{TEXT_SIZE}\">\n\
         <rect x=\"{left:.1}\" y=\"{top:.1}\" width=\"100%\" height=\"100%\" fill=\"#ffffff\"/>\n"
    );
    for link in &diagram.links {
        let _ = write_link(&mut out, diagram, link);
    }
    for table in &diagram.boxes {
        let _ = write_box(&mut out, table);
    }
    out.push_str("</svg>\n");
    out
}

fn write_link(out: &mut String, diagram: &Diagram, link: &super::Link) -> std::fmt::Result {
    let line = diagram.line(link);
    let (start, end, tip) = (line.points[0], line.points[line.points.len() - 1], line.tip);
    write!(out, "<g stroke=\"{LINE}\" fill=\"none\"><title>{}</title>", escape(&link.name))?;
    write!(out, "<path d=\"M{:.1} {:.1}", start.x, start.y)?;
    for [a, b, to] in line.curves() {
        write!(out, " C{:.1} {:.1} {:.1} {:.1} {:.1} {:.1}", a.x, a.y, b.x, b.y, to.x, to.y)?;
    }
    let Point { x, y } = tip;
    let half = ARROW / 2.;
    write!(
        out,
        "\"/><path fill=\"{LINE}\" d=\"M{x:.1} {y:.1} L{:.1} {:.1} L{:.1} {:.1} Z\"/>",
        end.x,
        y - half,
        end.x,
        y + half
    )?;
    writeln!(out, "<circle fill=\"{LINE}\" cx=\"{:.1}\" cy=\"{:.1}\" r=\"2.5\"/></g>", start.x, start.y)
}

fn write_box(out: &mut String, table: &super::TableBox) -> std::fmt::Result {
    let super::TableBox { x, y, width, height, .. } = table;
    // The baseline of a text in a row.
    let baseline = |top: f32, height: f32| top + height / 2. + TEXT_SIZE * 0.36;
    writeln!(
        out,
        "<g><rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{width:.1}\" height=\"{height:.1}\" rx=\"6\" fill=\"#ffffff\"/>\
         <path fill=\"{TITLE}\" d=\"M{x:.1} {:.1} v{:.1} a6 6 0 0 1 6 -6 h{:.1} a6 6 0 0 1 6 6 v{:.1} Z\"/>\
         <rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{width:.1}\" height=\"{height:.1}\" rx=\"6\" fill=\"none\" stroke=\"{EDGE}\"/>",
        y + TITLE_HEIGHT,
        6. - TITLE_HEIGHT,
        width - 12.,
        TITLE_HEIGHT - 6.,
    )?;
    let title_y = baseline(*y, TITLE_HEIGHT);
    writeln!(
        out,
        "<text x=\"{:.1}\" y=\"{title_y:.1}\" fill=\"{TEXT}\" font-weight=\"600\">{}</text>",
        x + PADDING,
        escape(&table.title)
    )?;
    for (index, row) in table.rows.iter().enumerate() {
        let y = baseline(y + TITLE_HEIGHT + index as f32 * ROW_HEIGHT, ROW_HEIGHT);
        let mark = match (row.is_primary, row.is_foreign) {
            (true, _) => Some(("PK", "#a56906")),
            (_, true) => Some(("FK", "#2f5eb9")),
            _ => None,
        };
        if let Some((mark, color)) = mark {
            writeln!(
                out,
                "<text x=\"{:.1}\" y=\"{y:.1}\" fill=\"{color}\" font-size=\"9\">{mark}</text>",
                x + PADDING
            )?;
        }
        let name_x = x + PADDING + MARK_WIDTH;
        let type_x = x + width - PADDING - row.type_name.chars().count() as f32 * GLYPH_WIDTH;
        writeln!(
            out,
            "<text x=\"{name_x:.1}\" y=\"{y:.1}\" fill=\"{TEXT}\">{}</text>\
             <text x=\"{type_x:.1}\" y=\"{y:.1}\" fill=\"{FAINT}\">{}</text>",
            escape(&row.name),
            escape(&row.type_name)
        )?;
    }
    out.push_str("</g>\n");
    Ok(())
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
