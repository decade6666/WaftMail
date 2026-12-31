//! 签名模型 → 规范 HTML 片段与纯文字。

use waftmail_rich_text::html::serialize::{escape_attr, escape_text};

use super::{
    Align, Block, Image, ImageMime, ImageSource, Inline, List, Paragraph, ParagraphProps, SignatureDocument, Table, TableCell,
    TextStyle, VerticalAlign, Width,
};

fn format_pt(value: f32) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    if rounded.fract() == 0.0 {
        format!("{}", rounded as i64)
    } else {
        let s = format!("{rounded:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn write_text(out: &mut String, text: &str, style: &TextStyle) {
    let mut closers: Vec<&'static str> = Vec::new();
    if let Some(href) = &style.link {
        out.push_str("<a href=\"");
        escape_attr(href, out);
        out.push_str("\">");
        closers.push("a");
    }
    let mut decls: Vec<String> = Vec::new();
    if let Some(family) = &style.font_family {
        decls.push(format!("font-family: {family};"));
    }
    if let Some(size) = style.font_size_pt {
        decls.push(format!("font-size: {}pt;", format_pt(size)));
    }
    if let Some(color) = &style.color {
        decls.push(format!("color: {color};"));
    }
    if let Some(background) = &style.background {
        decls.push(format!("background-color: {background};"));
    }
    if !decls.is_empty() {
        out.push_str("<span style=\"");
        escape_attr(&decls.join(" "), out);
        out.push_str("\">");
        closers.push("span");
    }
    if style.bold {
        out.push_str("<strong>");
        closers.push("strong");
    }
    if style.italic {
        out.push_str("<em>");
        closers.push("em");
    }
    if style.underline {
        out.push_str("<u>");
        closers.push("u");
    }
    if style.strike {
        out.push_str("<s>");
        closers.push("s");
    }
    escape_text(text, out);
    for tag in closers.iter().rev() {
        out.push_str("</");
        out.push_str(tag);
        out.push('>');
    }
}

fn write_image(out: &mut String, image: &Image) {
    match &image.source {
        ImageSource::Data { mime, base64, .. } => {
            out.push_str("<img src=\"data:image/");
            out.push_str(match mime {
                ImageMime::Png => "png",
                ImageMime::Jpeg => "jpeg",
            });
            out.push_str(";base64,");
            out.push_str(base64);
            out.push('"');
            if let Some(alt) = &image.alt {
                out.push_str(" alt=\"");
                escape_attr(alt, out);
                out.push('"');
            }
            if let Some(width) = image.width {
                out.push_str(&format!(" width=\"{width}\""));
            }
            if let Some(height) = image.height {
                out.push_str(&format!(" height=\"{height}\""));
            }
            out.push('>');
        }
        ImageSource::Missing => {
            out.push_str("<span data-missing-image=\"1\">");
            escape_text(image.alt.as_deref().unwrap_or("图片缺失"), out);
            out.push_str("</span>");
        }
    }
}

fn write_inlines(inlines: &[Inline], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Text { text, style } => write_text(out, text, style),
            Inline::Break => out.push_str("<br>"),
            Inline::Image(image) => write_image(out, image),
            Inline::ParagraphProps(_) => {}
        }
    }
}

fn paragraph_props(paragraph: &Paragraph) -> Option<&ParagraphProps> {
    paragraph.inlines.iter().find_map(|inline| match inline {
        Inline::ParagraphProps(props) => Some(props),
        _ => None,
    })
}

fn write_paragraph(paragraph: &Paragraph, out: &mut String) {
    let mut decls: Vec<String> = Vec::new();
    match paragraph.align {
        Align::Left => {}
        Align::Center => decls.push("text-align: center;".to_string()),
        Align::Right => decls.push("text-align: right;".to_string()),
    }
    if let Some(props) = paragraph_props(paragraph) {
        if props.margin_zero {
            decls.push("margin: 0;".to_string());
        }
        if let Some(background) = &props.background {
            decls.push(format!("background-color: {background};"));
        }
        if let Some(size) = props.font_size_pt {
            decls.push(format!("font-size: {}pt;", format_pt(size)));
        }
    }
    if decls.is_empty() {
        out.push_str("<p>");
    } else {
        out.push_str("<p style=\"");
        escape_attr(&decls.join(" "), out);
        out.push_str("\">");
    }
    write_inlines(&paragraph.inlines, out);
    out.push_str("</p>");
}

fn write_list(list: &List, out: &mut String) {
    if list.ordered {
        if list.start != 1 {
            out.push_str(&format!("<ol start=\"{}\">", list.start));
        } else {
            out.push_str("<ol>");
        }
    } else {
        out.push_str("<ul>");
    }
    for item in &list.items {
        out.push_str("<li>");
        if item.is_empty() {
            out.push_str("<p></p>");
        } else {
            write_blocks(item, out);
        }
        out.push_str("</li>");
    }
    out.push_str(if list.ordered { "</ol>" } else { "</ul>" });
}

fn write_width(width: Width) -> String {
    match width {
        Width::Px(value) => format!("{}px", format_pt(value)),
        Width::Pt(value) => format!("{}pt", format_pt(value)),
        Width::Percent(value) => format!("{}%", format_pt(value)),
    }
}

fn write_table(table: &Table, out: &mut String) {
    if table.rows.is_empty() {
        return;
    }
    out.push_str("<table");
    if table.borderless {
        out.push_str(" border=\"0\"");
    }
    if let Some(padding) = table.cell_padding {
        out.push_str(&format!(" cellpadding=\"{padding}\""));
    }
    if let Some(width) = table.width {
        out.push_str(" style=\"width: ");
        out.push_str(&write_width(width));
        out.push_str(";\"");
    }
    out.push_str("><tbody>");
    for row in &table.rows {
        out.push_str("<tr>");
        for cell in row {
            write_cell(cell, out);
        }
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table>");
}

fn write_cell(cell: &TableCell, out: &mut String) {
    let mut decls: Vec<String> = Vec::new();
    if let Some(padding) = cell.padding {
        decls.push(format!(
            "padding: {}pt {}pt {}pt {}pt;",
            format_pt(padding.top),
            format_pt(padding.right),
            format_pt(padding.bottom),
            format_pt(padding.left)
        ));
    }
    if let Some(vertical_align) = cell.vertical_align {
        let value = match vertical_align {
            VerticalAlign::Top => "top",
            VerticalAlign::Middle => "middle",
            VerticalAlign::Bottom => "bottom",
        };
        decls.push(format!("vertical-align: {value};"));
    }
    if let Some(width) = cell.width {
        decls.push(format!("width: {};", write_width(width)));
    }
    out.push_str("<td");
    if !decls.is_empty() {
        out.push_str(" style=\"");
        escape_attr(&decls.join(" "), out);
        out.push_str("\"");
    }
    out.push('>');
    if cell.blocks.is_empty() {
        out.push_str("<p></p>");
    } else {
        write_blocks(&cell.blocks, out);
    }
    out.push_str("</td>");
}

fn write_blocks(blocks: &[Block], out: &mut String) {
    for block in blocks {
        match block {
            Block::Paragraph(paragraph) => write_paragraph(paragraph, out),
            Block::List(list) => write_list(list, out),
            Block::Table(table) => write_table(table, out),
        }
    }
}

pub(super) fn to_html(doc: &SignatureDocument) -> String {
    let mut out = String::new();
    write_blocks(&doc.blocks, &mut out);
    out
}

fn inline_text(inline: &Inline) -> String {
    match inline {
        Inline::Text { text, .. } => text.clone(),
        Inline::Break => "\n".to_string(),
        Inline::Image(image) => match &image.source {
            ImageSource::Data { .. } => image.alt.clone().unwrap_or_default(),
            ImageSource::Missing => image.alt.clone().unwrap_or_else(|| "图片缺失".to_string()),
        },
        Inline::ParagraphProps(_) => String::new(),
    }
}

fn block_text(block: &Block) -> String {
    match block {
        Block::Paragraph(paragraph) => paragraph.inlines.iter().map(inline_text).collect(),
        Block::List(list) => list
            .items
            .iter()
            .map(|blocks| blocks.iter().map(block_text).collect::<Vec<_>>().join("\n"))
            .collect::<Vec<_>>()
            .join("\n"),
        Block::Table(table) => table
            .rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|cell| cell.blocks.iter().map(block_text).collect::<Vec<_>>().join("\n"))
                    .collect::<Vec<_>>()
                    .join("\t")
            })
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

pub(super) fn to_text(doc: &SignatureDocument) -> String {
    doc.blocks.iter().map(block_text).collect::<Vec<_>>().join("\n").replace('\u{a0}', " ")
}

/// 纯文字输入：HTML 标签按字面保留，保留换行与空格。
fn preserve_plain_spaces(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    for (i, &c) in chars.iter().enumerate() {
        if c == ' ' {
            let prev = i > 0 && chars[i - 1] != ' ' && chars[i - 1] != '\u{a0}';
            let next = i + 1 < chars.len() && chars[i + 1] != ' ' && chars[i + 1] != '\u{a0}';
            if prev && next {
                out.push(' ');
            } else {
                out.push('\u{a0}');
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub(super) fn from_plain(text: &str) -> SignatureDocument {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    if normalized.is_empty() {
        return SignatureDocument { blocks: Vec::new() };
    }
    let blocks = normalized
        .split('\n')
        .map(|line| {
            let inlines = if line.is_empty() {
                Vec::new()
            } else {
                vec![Inline::Text { text: preserve_plain_spaces(line), style: TextStyle::default() }]
            };
            Block::Paragraph(Paragraph { align: Align::Left, inlines })
        })
        .collect();
    SignatureDocument { blocks }
}
