//! 签名 HTML → 模型：复用 rich-text 的 html5ever DOM 与 CSS 值解析，只保留签名白名单。

use base64::Engine as _;
use waftmail_rich_text::html::css::{normalize_color, parse_css_number, StyleDecl};
use waftmail_rich_text::html::dom::{parse_body_raw, Dom, NodeId};

use super::{
    Align, Block, CellPadding, Image, ImageMime, ImageSource, ImageValidator, Inline, List, Paragraph, ParagraphProps,
    SignatureDocument, Table, TableCell, TextStyle, VerticalAlign, Width, MAX_HTML_BYTES, MAX_IMAGES, MAX_IMAGE_BYTES,
    MAX_NESTING, MAX_TOTAL_IMAGE_BYTES,
};

const IGNORED_TAGS: &[&str] = &[
    "script", "style", "head", "title", "noscript", "template", "iframe", "frame", "frameset", "object", "embed", "applet",
    "svg", "math", "meta", "link", "base", "form", "input", "button", "textarea", "select", "option", "video", "audio",
    "source", "track", "canvas", "dialog", "portal", "o:p",
];

const BLOCK_TAGS: &[&str] = &[
    "p", "div", "h1", "h2", "h3", "h4", "h5", "h6", "blockquote", "section", "article", "header", "footer", "main", "aside",
    "nav", "pre", "address", "figure", "figcaption", "center", "dl", "dt", "dd", "fieldset", "details", "summary", "li", "tr",
    "td", "th", "tbody", "thead", "tfoot", "caption",
];

const FONT_SIZE_ATTR_PT: [f32; 7] = [7.5, 9.75, 12.0, 13.5, 18.0, 24.0, 36.0];

fn is_ignored(tag: &str) -> bool {
    IGNORED_TAGS.contains(&tag)
}

fn is_block_tag(tag: &str) -> bool {
    BLOCK_TAGS.contains(&tag)
}

fn is_collapsible_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}')
}

fn nesting_error() -> String {
    format!("签名 HTML 嵌套超过 {MAX_NESTING} 层上限")
}

fn is_paragraph_tag(tag: &str) -> bool {
    matches!(tag, "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "pre" | "li" | "dt" | "dd")
}

fn make_paragraph(align: Align, mut inlines: Vec<Inline>, props: &ParagraphProps) -> Paragraph {
    if *props != ParagraphProps::default() {
        inlines.insert(0, Inline::ParagraphProps(props.clone()));
    }
    Paragraph { align, inlines }
}

fn empty_paragraph(ctx: &Ctx) -> Block {
    Block::Paragraph(make_paragraph(ctx.align, Vec::new(), &ctx.props))
}

#[derive(Clone, Default)]
struct Ctx {
    style: TextStyle,
    align: Align,
    props: ParagraphProps,
}

impl Ctx {
    fn for_element(&self, dom: &Dom, id: NodeId) -> Ctx {
        let mut ctx = self.clone();
        let Some(tag) = dom.tag(id) else { return ctx };
        let tag = tag.to_ascii_lowercase();
        match tag.as_str() {
            "b" | "strong" => ctx.style.bold = true,
            "i" | "em" => ctx.style.italic = true,
            "u" | "ins" => ctx.style.underline = true,
            "s" | "strike" | "del" => ctx.style.strike = true,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => ctx.style.bold = true,
            "center" => ctx.align = Align::Center,
            "a" => {
                if let Some(href) = dom.attr(id, "href") {
                    ctx.style.link = safe_href(href);
                }
            }
            "font" => apply_font_attrs(&mut ctx.style, dom, id),
            _ => {}
        }
        if let Some(style_attr) = dom.attr(id, "style") {
            let decl = StyleDecl::parse(style_attr);
            apply_style_decl(&mut ctx.style, &decl);
            if let Some(align) = parse_align(decl.get("text-align")) {
                ctx.align = align;
            }
            if is_paragraph_tag(&tag) {
                ctx.props.font_size_pt = ctx.style.font_size_pt;
                if is_zero_margin(decl.get("margin")) {
                    ctx.props.margin_zero = true;
                }
                let bg = if !decl.get("background-color").is_empty() {
                    decl.get("background-color")
                } else {
                    decl.get("background")
                };
                if !bg.is_empty() {
                    ctx.props.background = normalize_color(bg).filter(|v| !is_clear_color_keyword(v));
                }
            }
        } else if is_paragraph_tag(&tag) {
            ctx.props.font_size_pt = ctx.style.font_size_pt;
        }
        ctx
    }
}

fn is_zero_length(raw: &str) -> bool {
    let v = raw.trim().to_ascii_lowercase();
    if v == "0" {
        return true;
    }
    let num = ["px", "pt", "cm", "mm", "in"].iter().find_map(|unit| v.strip_suffix(*unit));
    num.and_then(parse_css_number).is_some_and(|n| n == 0.0)
}

fn is_zero_margin(raw: &str) -> bool {
    let tokens: Vec<&str> = raw.split_whitespace().collect();
    !tokens.is_empty() && tokens.len() <= 4 && tokens.iter().all(|token| is_zero_length(token))
}

fn parse_align(value: &str) -> Option<Align> {
    match value {
        "left" | "justify" | "start" => Some(Align::Left),
        "center" => Some(Align::Center),
        "right" | "end" => Some(Align::Right),
        _ => None,
    }
}

fn is_clear_color_keyword(value: &str) -> bool {
    matches!(value, "inherit" | "initial" | "unset" | "revert" | "revert-layer" | "currentcolor" | "transparent")
}

pub(super) fn sanitize_color(raw: &str) -> Option<String> {
    normalize_color(raw).filter(|v| !is_clear_color_keyword(v))
}

fn apply_font_attrs(style: &mut TextStyle, dom: &Dom, id: NodeId) {
    if let Some(color) = dom.attr(id, "color") {
        style.color = normalize_color(color).filter(|v| !is_clear_color_keyword(v));
    }
    if let Some(face) = dom.attr(id, "face") {
        if let Some(family) = sanitize_font_family(face) {
            style.font_family = Some(family);
        }
    }
    if let Some(size) = dom.attr(id, "size").and_then(|s| s.trim().parse::<usize>().ok()) {
        if (1..=7).contains(&size) {
            style.font_size_pt = Some(FONT_SIZE_ATTR_PT[size - 1]);
        }
    }
}

fn apply_style_decl(style: &mut TextStyle, decl: &StyleDecl) {
    if let Some(weight) = apply_font_weight(decl.get("font-weight")) {
        style.bold = weight;
    }
    match decl.get("font-style") {
        "italic" | "oblique" => style.italic = true,
        v if v.starts_with("oblique ") => style.italic = true,
        "normal" => style.italic = false,
        _ => {}
    }
    let decoration = decl.get("text-decoration");
    if !decoration.is_empty() {
        let tokens: Vec<&str> = decoration.split_whitespace().collect();
        let underline = tokens.contains(&"underline");
        let strike = tokens.contains(&"line-through");
        if underline || strike || tokens.contains(&"none") {
            style.underline = underline;
            style.strike = strike;
        }
    }
    let color = decl.get("color");
    if !color.is_empty() {
        style.color = normalize_color(color).filter(|v| !is_clear_color_keyword(v));
    }
    let bg = decl.get("background-color");
    if !bg.is_empty() {
        style.background = normalize_color(bg).filter(|v| !is_clear_color_keyword(v));
    } else if !decl.get("background").is_empty() {
        style.background = normalize_color(decl.get("background")).filter(|v| !is_clear_color_keyword(v));
    }
    if let Some(size) = parse_font_size(decl.get("font-size")) {
        style.font_size_pt = Some(size);
    }
    if let Some(family) = sanitize_font_family(decl.get("font-family")) {
        style.font_family = Some(family);
    }
}

fn apply_font_weight(value: &str) -> Option<bool> {
    match value {
        "" => None,
        "bold" | "bolder" => Some(true),
        "normal" | "lighter" => Some(false),
        v => {
            let n = parse_css_number(v)?;
            Some(n >= 500.0)
        }
    }
}

pub(super) fn parse_font_size(raw: &str) -> Option<f32> {
    let v = raw.trim().to_ascii_lowercase();
    let (num, px) = if let Some(n) = v.strip_suffix("pt") {
        (n, false)
    } else if let Some(n) = v.strip_suffix("px") {
        (n, true)
    } else {
        return None;
    };
    let n = parse_css_number(num)?;
    let pt = if px { n * 0.75 } else { n };
    if !(1.0..=200.0).contains(&pt) {
        return None;
    }
    Some(((pt * 100.0).round() / 100.0) as f32)
}

pub(super) fn sanitize_font_family(raw: &str) -> Option<String> {
    let mut families: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for c in raw.chars() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else if c == '\\' || c.is_control() {
                    return None;
                } else {
                    current.push(c);
                }
            }
            None => match c {
                '"' | '\'' => quote = Some(c),
                ',' => {
                    push_font_family(&mut families, &mut current)?;
                }
                _ => current.push(c),
            },
        }
    }
    if quote.is_some() {
        return None;
    }
    push_font_family(&mut families, &mut current)?;
    if families.is_empty() || families.len() > 6 {
        return None;
    }
    let joined = families.join(", ");
    if joined.chars().count() > 200 {
        return None;
    }
    Some(joined)
}

fn push_font_family(families: &mut Vec<String>, current: &mut String) -> Option<()> {
    let raw = std::mem::take(current);
    let mut out = String::new();
    let mut last_space = false;
    for c in raw.trim().chars() {
        if c.is_whitespace() {
            if !last_space && !out.is_empty() {
                out.push(' ');
            }
            last_space = true;
            continue;
        }
        last_space = false;
        if c.is_control()
            || matches!(c, ';' | '{' | '}' | '(' | ')' | '<' | '>' | '"' | '\'' | '&' | '\\' | ':' | '/' | '*' | '`')
        {
            return None;
        }
        out.push(c);
    }
    let out = out.trim().to_string();
    if out.is_empty() {
        return Some(());
    }
    if out.chars().count() > 80 {
        return None;
    }
    families.push(out);
    Some(())
}

/// 链接只允许 http/https/mailto/tel；其他协议或相对地址直接丢弃链接标记。
pub(super) fn safe_href(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 || trimmed.chars().any(|c| c.is_control()) {
        return None;
    }
    let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    let lower = compact.to_ascii_lowercase();
    const PREFIXES: [&str; 4] = ["http://", "https://", "mailto:", "tel:"];
    if PREFIXES.iter().any(|p| lower.starts_with(p)) {
        Some(trimmed.to_string())
    } else {
        None
    }
}

#[derive(Default)]
struct Flow {
    pending: Vec<Inline>,
    at_line_start: bool,
    last_space: bool,
}

impl Flow {
    fn new() -> Self {
        Flow { pending: Vec::new(), at_line_start: true, last_space: false }
    }

    fn push_char(&mut self, c: char, style: &TextStyle) {
        if let Some(Inline::Text { text, style: existing }) = self.pending.last_mut() {
            if *existing == *style {
                text.push(c);
                return;
            }
        }
        self.pending.push(Inline::Text { text: c.to_string(), style: style.clone() });
    }

    fn push_text(&mut self, raw: &str, style: &TextStyle) {
        for c in raw.chars() {
            if is_collapsible_ws(c) {
                if self.at_line_start || self.last_space {
                    continue;
                }
                self.last_space = true;
                self.push_char(' ', style);
            } else {
                self.at_line_start = false;
                self.last_space = false;
                self.push_char(c, style);
            }
        }
    }

    fn trim_trailing_space(&mut self) {
        let remove = match self.pending.last_mut() {
            Some(Inline::Text { text, .. }) if text.ends_with(' ') => {
                text.pop();
                text.is_empty()
            }
            _ => false,
        };
        if remove {
            self.pending.pop();
        }
        self.last_space = false;
    }

    fn push_break(&mut self) {
        self.trim_trailing_space();
        self.pending.push(Inline::Break);
        self.at_line_start = true;
        self.last_space = false;
    }

    fn push_image(&mut self, image: Image) {
        self.pending.push(Inline::Image(image));
        self.at_line_start = false;
        self.last_space = false;
    }

    fn flush(&mut self, blocks: &mut Vec<Block>, ctx: &Ctx) {
        self.trim_trailing_space();
        if !self.pending.is_empty() {
            blocks.push(Block::Paragraph(make_paragraph(ctx.align, std::mem::take(&mut self.pending), &ctx.props)));
        }
        self.at_line_start = true;
        self.last_space = false;
    }
}

struct Parser<'d, 'v> {
    dom: &'d Dom,
    validate_image: ImageValidator<'v>,
    image_count: usize,
    image_bytes: usize,
}

impl<'d, 'v> Parser<'d, 'v> {
    fn flow(
        &mut self,
        parent: NodeId,
        ctx: &Ctx,
        depth: usize,
        state: &mut Flow,
        blocks: &mut Vec<Block>,
    ) -> Result<(), String> {
        for child in self.dom.children(parent).to_vec() {
            if let Some(text) = self.dom.text(child) {
                state.push_text(text, &ctx.style);
                continue;
            }
            if !self.dom.is_element(child) {
                continue;
            }
            let Some(tag) = self.dom.tag(child) else { continue };
            let tag = tag.to_ascii_lowercase();
            if is_ignored(&tag) {
                continue;
            }
            let child_depth = depth + 1;
            if child_depth > MAX_NESTING {
                return Err(nesting_error());
            }
            if tag == "span" && self.dom.attr(child, "data-missing-image").is_some() {
                let text = collect_text(self.dom, child, child_depth)?;
                let alt = if text.trim().is_empty() { "图片缺失".to_string() } else { text };
                state.push_image(Image { source: ImageSource::Missing, alt: Some(alt), width: None, height: None });
                continue;
            }
            match tag.as_str() {
                "br" => state.push_break(),
                "img" => {
                    let image = self.image(child)?;
                    state.push_image(image);
                }
                "hr" => {}
                "table" => {
                    state.flush(blocks, ctx);
                    let table_ctx = ctx.for_element(self.dom, child);
                    if let Some(table) = self.table(child, &table_ctx, child_depth)? {
                        blocks.push(Block::Table(table));
                    }
                }
                "ul" | "ol" => {
                    state.flush(blocks, ctx);
                    let list_ctx = ctx.for_element(self.dom, child);
                    let list = self.list(child, &list_ctx, child_depth, tag == "ol")?;
                    blocks.push(Block::List(list));
                }
                _ if is_block_tag(&tag) => {
                    state.flush(blocks, ctx);
                    let before = blocks.len();
                    let child_ctx = ctx.for_element(self.dom, child);
                    self.flow(child, &child_ctx, child_depth, state, blocks)?;
                    state.flush(blocks, &child_ctx);
                    if blocks.len() == before {
                        blocks.push(empty_paragraph(&child_ctx));
                    }
                }
                _ => {
                    let child_ctx = ctx.for_element(self.dom, child);
                    self.flow(child, &child_ctx, child_depth, state, blocks)?;
                }
            }
        }
        Ok(())
    }

    fn list(&mut self, id: NodeId, ctx: &Ctx, depth: usize, ordered: bool) -> Result<List, String> {
        let start = if ordered {
            self.dom
                .attr(id, "start")
                .and_then(|s| s.trim().parse::<u32>().ok())
                .filter(|n| (1..=999_999).contains(n))
                .unwrap_or(1)
        } else {
            1
        };
        let mut items = Vec::new();
        for child in self.dom.element_children(id) {
            if self.dom.tag(child) != Some("li") {
                continue;
            }
            let item_depth = depth + 1;
            if item_depth > MAX_NESTING {
                return Err(nesting_error());
            }
            let item_ctx = ctx.for_element(self.dom, child);
            let mut state = Flow::new();
            let mut blocks = Vec::new();
            self.flow(child, &item_ctx, item_depth, &mut state, &mut blocks)?;
            state.flush(&mut blocks, &item_ctx);
            if blocks.is_empty() {
                blocks.push(empty_paragraph(&item_ctx));
            }
            items.push(blocks);
        }
        Ok(List { ordered, start, items })
    }

    fn table(&mut self, id: NodeId, ctx: &Ctx, depth: usize) -> Result<Option<Table>, String> {
        let mut rows = Vec::new();
        self.collect_rows(id, ctx, depth, &mut rows)?;
        if rows.is_empty() {
            return Ok(None);
        }
        let borderless = self.dom.attr(id, "border").is_some_and(|v| v.trim() == "0");
        let cell_padding = self
            .dom
            .attr(id, "cellpadding")
            .and_then(|v| v.trim().parse::<u32>().ok())
            .filter(|n| *n <= 50);
        let width = table_width(self.dom, id);
        Ok(Some(Table { rows, width, borderless, cell_padding }))
    }

    fn collect_rows(&mut self, parent: NodeId, ctx: &Ctx, depth: usize, rows: &mut Vec<Vec<TableCell>>) -> Result<(), String> {
        for child in self.dom.element_children(parent) {
            let child_depth = depth + 1;
            if child_depth > MAX_NESTING {
                return Err(nesting_error());
            }
            let Some(tag) = self.dom.tag(child) else { continue };
            let tag = tag.to_ascii_lowercase();
            match tag.as_str() {
                "tr" => {
                    let row = self.table_row(child, ctx, child_depth)?;
                    if !row.is_empty() {
                        rows.push(row);
                    }
                }
                "thead" | "tbody" | "tfoot" => self.collect_rows(child, ctx, child_depth, rows)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn table_row(&mut self, tr: NodeId, ctx: &Ctx, depth: usize) -> Result<Vec<TableCell>, String> {
        let mut cells = Vec::new();
        for child in self.dom.element_children(tr) {
            let child_depth = depth + 1;
            if child_depth > MAX_NESTING {
                return Err(nesting_error());
            }
            let Some(tag) = self.dom.tag(child) else { continue };
            let tag = tag.to_ascii_lowercase();
            if tag != "td" && tag != "th" {
                continue;
            }
            let mut cell_ctx = ctx.for_element(self.dom, child);
            if tag == "th" {
                cell_ctx.style.bold = true;
            }
            let (padding, vertical_align, width) = cell_props(self.dom, child);
            let mut state = Flow::new();
            let mut blocks = Vec::new();
            self.flow(child, &cell_ctx, child_depth, &mut state, &mut blocks)?;
            state.flush(&mut blocks, &cell_ctx);
            if blocks.is_empty() {
                blocks.push(empty_paragraph(&cell_ctx));
            }
            cells.push(TableCell { blocks, padding, vertical_align, width });
        }
        Ok(cells)
    }

    fn image(&mut self, id: NodeId) -> Result<Image, String> {
        let alt = self.dom.attr(id, "alt").map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let width = self.dom.attr(id, "width").and_then(parse_dimension).or_else(|| style_dimension(self.dom, id, "width"));
        let height = self.dom.attr(id, "height").and_then(parse_dimension).or_else(|| style_dimension(self.dom, id, "height"));
        let src = self.dom.attr(id, "src").unwrap_or("").trim();
        let missing = |alt: Option<String>| Image {
            source: ImageSource::Missing,
            alt: Some(alt.unwrap_or_else(|| "图片缺失".to_string())),
            width,
            height,
        };
        let Some(rest) = src.get(..5).filter(|p| p.eq_ignore_ascii_case("data:")).map(|_| &src[5..]) else {
            return Ok(missing(alt));
        };
        let Some((meta, payload)) = rest.split_once(',') else {
            return Ok(missing(alt));
        };
        let meta_lower = meta.trim().to_ascii_lowercase();
        let Some(mime_str) = meta_lower.strip_suffix(";base64") else {
            return Ok(missing(alt));
        };
        let mime = match mime_str.trim() {
            "image/png" => ImageMime::Png,
            "image/jpeg" | "image/jpg" => ImageMime::Jpeg,
            _ => return Ok(missing(alt)),
        };
        if payload.is_empty() || payload.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err("签名图片数据无效".into());
        }
        if payload.len() > MAX_IMAGE_BYTES.div_ceil(3) * 4 {
            return Err(format!("签名图片超过 {} MiB 上限", MAX_IMAGE_BYTES / (1024 * 1024)));
        }
        if self.image_count >= MAX_IMAGES {
            return Err(format!("签名最多包含 {MAX_IMAGES} 张图片"));
        }
        let bytes = base64::engine::general_purpose::STANDARD.decode(payload).map_err(|_| "签名图片数据无效".to_string())?;
        if bytes.len() > MAX_IMAGE_BYTES {
            return Err(format!("签名图片超过 {} MiB 上限", MAX_IMAGE_BYTES / (1024 * 1024)));
        }
        if self.image_bytes + bytes.len() > MAX_TOTAL_IMAGE_BYTES {
            return Err(format!("签名图片总大小超过 {} MiB 上限", MAX_TOTAL_IMAGE_BYTES / (1024 * 1024)));
        }
        if !mime.matches_magic(&bytes) {
            return Err("签名图片格式与声明不符".into());
        }
        (self.validate_image)(&bytes)?;
        self.image_count += 1;
        self.image_bytes += bytes.len();
        let base64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        Ok(Image { source: ImageSource::Data { mime, base64, bytes_len: bytes.len() }, alt, width, height })
    }
}

fn collect_text(dom: &Dom, id: NodeId, depth: usize) -> Result<String, String> {
    if depth > MAX_NESTING {
        return Err(nesting_error());
    }
    let mut out = String::new();
    for &child in dom.children(id) {
        if let Some(text) = dom.text(child) {
            out.push_str(text);
        } else if dom.is_element(child) {
            out.push_str(&collect_text(dom, child, depth + 1)?);
        }
    }
    Ok(out)
}

fn style_dimension(dom: &Dom, id: NodeId, prop: &str) -> Option<u32> {
    let style = dom.attr(id, "style")?;
    let decl = StyleDecl::parse(style);
    parse_dimension(decl.get(prop))
}

fn parse_dimension(raw: &str) -> Option<u32> {
    let v = raw.trim().to_ascii_lowercase();
    let num = v.strip_suffix("px").unwrap_or(&v).trim();
    if num.is_empty() || !num.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    num.parse::<u32>().ok().filter(|n| (1..=10_000).contains(n))
}

fn table_width(dom: &Dom, id: NodeId) -> Option<Width> {
    if let Some(style) = dom.attr(id, "style") {
        let decl = StyleDecl::parse(style);
        if let Some(width) = parse_width(decl.get("width"), false) {
            return Some(width);
        }
    }
    dom.attr(id, "width").and_then(|value| parse_width(value, true))
}

fn parse_width(raw: &str, allow_bare_px: bool) -> Option<Width> {
    let v = raw.trim().to_ascii_lowercase();
    let (num, unit) = if let Some(n) = v.strip_suffix('%') {
        (n, "%")
    } else if let Some(n) = v.strip_suffix("pt") {
        (n, "pt")
    } else if let Some(n) = v.strip_suffix("px") {
        (n, "px")
    } else if allow_bare_px {
        (v.as_str(), "px")
    } else {
        return None;
    };
    let n = parse_css_number(num)?;
    if !n.is_finite() {
        return None;
    }
    let n = ((n * 100.0).round() / 100.0) as f32;
    let width = match unit {
        "%" if (1.0..=100.0).contains(&n) => Width::Percent(n),
        "pt" if (1.0..=1500.0).contains(&n) => Width::Pt(n),
        "px" if (1.0..=2000.0).contains(&n) => Width::Px(n),
        _ => return None,
    };
    Some(width)
}

fn parse_vertical_align(raw: &str) -> Option<VerticalAlign> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "top" => Some(VerticalAlign::Top),
        "middle" => Some(VerticalAlign::Middle),
        "bottom" => Some(VerticalAlign::Bottom),
        _ => None,
    }
}

fn length_to_pt(raw: &str) -> Option<f32> {
    let v = raw.trim().to_ascii_lowercase();
    let (num, factor) = if v == "0" {
        ("0", 1.0)
    } else if let Some(n) = v.strip_suffix("pt") {
        (n, 1.0)
    } else if let Some(n) = v.strip_suffix("px") {
        (n, 0.75)
    } else if let Some(n) = v.strip_suffix("cm") {
        (n, 72.0 / 2.54)
    } else if let Some(n) = v.strip_suffix("mm") {
        (n, 72.0 / 25.4)
    } else if let Some(n) = v.strip_suffix("in") {
        (n, 72.0)
    } else {
        return None;
    };
    let n = parse_css_number(num)?;
    if !n.is_finite() {
        return None;
    }
    let pt = n * factor;
    if !(0.0..=72.0).contains(&pt) {
        return None;
    }
    Some(((pt * 100.0).round() / 100.0) as f32)
}

fn parse_padding(raw: &str) -> Option<CellPadding> {
    let tokens: Vec<&str> = raw.split_whitespace().collect();
    if tokens.is_empty() || tokens.len() > 4 {
        return None;
    }
    let mut values = Vec::with_capacity(4);
    for token in &tokens {
        values.push(length_to_pt(token)?);
    }
    let (top, right, bottom, left) = match values.as_slice() {
        [a] => (*a, *a, *a, *a),
        [a, b] => (*a, *b, *a, *b),
        [a, b, c] => (*a, *b, *c, *b),
        [a, b, c, d] => (*a, *b, *c, *d),
        _ => return None,
    };
    Some(CellPadding { top, right, bottom, left })
}

fn cell_props(dom: &Dom, id: NodeId) -> (Option<CellPadding>, Option<VerticalAlign>, Option<Width>) {
    let mut padding = None;
    let mut vertical_align = None;
    let mut width = None;
    if let Some(style) = dom.attr(id, "style") {
        let decl = StyleDecl::parse(style);
        padding = parse_padding(decl.get("padding"));
        vertical_align = parse_vertical_align(decl.get("vertical-align"));
        width = parse_width(decl.get("width"), false);
    }
    if vertical_align.is_none() {
        vertical_align = dom.attr(id, "valign").and_then(parse_vertical_align);
    }
    if width.is_none() {
        width = dom.attr(id, "width").and_then(|value| parse_width(value, true));
    }
    (padding, vertical_align, width)
}

pub(super) fn parse_html(html: &str, validate_image: ImageValidator<'_>) -> Result<SignatureDocument, String> {
    if html.len() > MAX_HTML_BYTES {
        return Err(format!("签名 HTML 超过 {} MiB 上限", MAX_HTML_BYTES / (1024 * 1024)));
    }
    let (dom, body) = parse_body_raw(html);
    let mut parser = Parser { dom: &dom, validate_image, image_count: 0, image_bytes: 0 };
    let mut state = Flow::new();
    let mut blocks = Vec::new();
    let ctx = Ctx::default();
    parser.flow(body, &ctx, 0, &mut state, &mut blocks)?;
    state.flush(&mut blocks, &ctx);
    Ok(SignatureDocument { blocks })
}
