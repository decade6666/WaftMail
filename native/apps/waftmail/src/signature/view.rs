//! 签名的 GPUI 编辑视图与只读预览：复用 `waftmail_rich_text::EditorTheme` 的配色与
//! 系统文本整形，支持中文 IME、鼠标选区、工具栏格式命令状态与只读预览。

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use gpui::{
    div, fill, point, prelude::*, px, relative, size, App, AvailableSpace, Bounds, ClipboardEntry, ClipboardItem, Context, Corners,
    CursorStyle, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, Font,
    FontFeatures, FontStyle, FontWeight, GlobalElementId, Hsla, Image, ImageFormat, InspectorElementId, IntoElement, KeyDownEvent,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Render, ScrollHandle, SharedString,
    Rgba, ShapedLine, StrikethroughStyle, Style, Styled, Subscription, Task, TextAlign, TextRun, UTF16Selection, UnderlineStyle,
    WrappedLine, Window, WindowAppearance,
};
use waftmail_rich_text::view::parse_css_color;
use waftmail_rich_text::EditorTheme;

use super::clipboard::{read_clipboard_snapshot, ClipboardSnapshot};
use super::edit::{FormatState, SelectionState, SignatureEdit};
use super::{
    Align, Block, ImageMime, ImageSource, Inline, Paragraph, ParagraphProps, SignatureDocument, Table, TableCell, TextStyle,
    VerticalAlign, Width,
};

const DEFAULT_FONT_SIZE: f32 = super::DEFAULT_FONT_PT * 96. / 72.;
const DEFAULT_LINE_HEIGHT: f32 = DEFAULT_FONT_SIZE * 1.5;
const LINE_HEIGHT_FACTOR: f32 = 1.5;
const COMPACT_LINE_HEIGHT_FACTOR: f32 = 1.2;
const CARET_WIDTH: f32 = 2.0;
const BLINK_INTERVAL: Duration = Duration::from_millis(500);
const CELL_PADDING: f32 = 6.0;
const TABLE_BORDER: f32 = 1.0;
const LIST_INDENT: f32 = 20.0;
const IMAGE_ATOM: char = '\u{FFFC}';

const WRAP_OPTIONS: gpui::WrapOptions = gpui::WrapOptions {
    word_break: gpui::WordBreak::Normal,
    overflow_wrap: gpui::OverflowWrap::BreakWord,
    break_spaces: true,
};

#[derive(Clone, Debug)]
pub(crate) enum SignatureEditorEvent {
    Changed,
    SelectionChanged,
    Focused,
    Blurred,
    Error(String),
}

#[derive(Clone, PartialEq)]
struct LayoutKey {
    version: u64,
    width: Pixels,
    marked: Option<Range<usize>>,
    theme: EditorTheme,
    placeholder: bool,
}

// ---------------------------------------------------------------------------------------------
// Layout

struct Row {
    start: usize,
    end: usize,
    y: Pixels,
    offset_x: Pixels,
    start_x: Pixels,
    line_width: Pixels,
}

struct TextBox {
    global_start: usize,
    text: String,
    origin: Point<Pixels>,
    width: Pixels,
    align: TextAlign,
    line: WrappedLine,
    line_height: Pixels,
    rows: Vec<Row>,
}

impl TextBox {
    fn row_for(&self, off: usize) -> usize {
        for (i, row) in self.rows.iter().enumerate() {
            if off >= row.start && off <= row.end {
                if off == row.end && self.rows.get(i + 1).is_some_and(|n| n.start == off) {
                    return i + 1;
                }
                return i;
            }
        }
        self.rows.len().saturating_sub(1)
    }

    fn x_for(&self, row: &Row, off: usize) -> Pixels {
        let off = off.min(self.text.len());
        let ux = self.line.unwrapped_layout.x_for_index(off) - row.start_x;
        self.origin.x + row.offset_x + ux
    }

    fn offset_for_x(&self, row: &Row, x: Pixels) -> usize {
        let ux = x - self.origin.x - row.offset_x + row.start_x;
        let idx = if ux <= row.start_x {
            row.start
        } else {
            (self.line.unwrapped_layout.closest_index_for_x(ux)).clamp(row.start, row.end)
        };
        floor_char_boundary(&self.text, idx)
    }
}

struct ImageBox {
    global_offset: usize,
    origin: Point<Pixels>,
    size: gpui::Size<Pixels>,
    source: Option<(ImageMime, Vec<u8>)>,
    alt: String,
}

struct MissingBox {
    global_offset: usize,
    origin: Point<Pixels>,
    size: gpui::Size<Pixels>,
    lines: Vec<WrappedLine>,
    line_height: Pixels,
}

enum LayoutItem {
    Text(TextBox),
    Image(ImageBox),
    Missing(MissingBox),
    Background { bounds: Bounds<Pixels>, color: Hsla },
}

struct Marker {
    line: ShapedLine,
    at: Point<Pixels>,
    line_height: Pixels,
}

struct SignatureLayout {
    height: Pixels,
    items: Vec<LayoutItem>,
    cells: Vec<Bounds<Pixels>>,
    markers: Vec<Marker>,
    placeholder: Option<(Vec<WrappedLine>, Point<Pixels>, Pixels)>,
    empty_lines: Vec<(usize, Bounds<Pixels>)>,
}

impl SignatureLayout {
    fn build(edit: &SignatureEdit, width: Pixels, theme: EditorTheme, marked: Option<Range<usize>>, placeholder: Option<&str>, window: &mut Window) -> SignatureLayout {
        let width = width.max(px(1.));
        let ranges = edit.unit_ranges();
        let mut builder = FlowBuilder::new(theme, &ranges, marked);
        if edit.document().blocks.is_empty() {
            builder.empty_lines.push((0, Bounds::new(point(px(0.), px(0.)), size(width, px(DEFAULT_LINE_HEIGHT)))));
            builder.y = px(DEFAULT_LINE_HEIGHT);
        } else {
            let mut unit_cursor = 0usize;
            builder.layout_blocks(&edit.document().blocks, px(0.), width, &mut unit_cursor, window);
        }
        let height = builder.y.max(px(DEFAULT_LINE_HEIGHT));
        let placeholder = placeholder.filter(|p| !p.is_empty()).and_then(|text| {
            if ranges.len() > 1 || !builder.items.is_empty() || !builder.cells.is_empty() { return None; }
            let (_, line) = builder.empty_lines.first()?;
            let (origin, w) = (line.origin, line.size.width);
            let run = placeholder_run(text.len(), &theme);
            let lines = window
                .text_system()
                .shape_text_with_options(SharedString::from(text.to_string()), px(DEFAULT_FONT_SIZE), &[run], Some(w), None, WRAP_OPTIONS)
                .ok()?
                .into_vec();
            Some((lines, origin, w))
        });
        SignatureLayout { height, items: builder.items, cells: builder.cells, markers: builder.markers, placeholder, empty_lines: builder.empty_lines }
    }

    fn caret_bounds(&self, offset: usize) -> Option<Bounds<Pixels>> {
        for item in &self.items {
            match item {
                LayoutItem::Text(t) => {
                    let end = t.global_start + t.text.len();
                    if offset >= t.global_start && offset <= end {
                        let local = offset - t.global_start;
                        let row_ix = t.row_for(local);
                        let row = &t.rows[row_ix];
                        let x = t.x_for(row, local);
                        return Some(Bounds::new(point(x, t.origin.y + row.y), size(px(0.), t.line_height)));
                    }
                }
                LayoutItem::Image(img) => {
                    if offset == img.global_offset {
                        return Some(Bounds::new(img.origin, size(px(0.), img.size.height)));
                    }
                    if offset == img.global_offset + IMAGE_ATOM.len_utf8() {
                        return Some(Bounds::new(point(img.origin.x + img.size.width, img.origin.y), size(px(0.), img.size.height)));
                    }
                }
                LayoutItem::Missing(m) => {
                    if offset == m.global_offset {
                        return Some(Bounds::new(m.origin, size(px(0.), m.size.height)));
                    }
                    if offset == m.global_offset + IMAGE_ATOM.len_utf8() {
                        return Some(Bounds::new(point(m.origin.x + m.size.width, m.origin.y), size(px(0.), m.size.height)));
                    }
                }
                LayoutItem::Background { .. } => {}
            }
        }
        self.empty_lines.iter().find(|(start, _)| *start == offset)
            .map(|(_, line)| Bounds::new(line.origin, size(px(0.), line.size.height)))
    }

    fn hit(&self, local: Point<Pixels>) -> Option<usize> {
        if let Some((start, _)) = self.empty_lines.iter().find(|(_, line)| line.contains(&local)) {
            return Some(*start);
        }
        // A shaped run knows the whole wrapping width, not just the ink it occupies.
        // Hit-test the actual visual row, otherwise the first run eats the rest of the line.
        let mut best = None;
        for item in &self.items {
            let (origin, extent, index) = match item {
                LayoutItem::Text(t) => {
                    let row_ix = (((local.y - t.origin.y) / t.line_height).floor().max(0.) as usize).min(t.rows.len() - 1);
                    let row = &t.rows[row_ix];
                    let start = t.origin + point(row.offset_x, row.y);
                    let end = start.x + row.line_width.min(t.width);
                    let offset = if local.x <= start.x { row.start } else if local.x >= end { row.end }
                        else { t.offset_for_x(row, local.x) };
                    (start, size(end - start.x, t.line_height), t.global_start + offset)
                }
                LayoutItem::Image(img) => (img.origin, img.size, image_hit(local.x, img.origin.x, img.size.width, img.global_offset)),
                LayoutItem::Missing(m) => (m.origin, m.size, image_hit(local.x, m.origin.x, m.size.width, m.global_offset)),
                LayoutItem::Background { .. } => continue,
            };
            let dx = (origin.x - local.x).max(local.x - origin.x - extent.width).max(px(0.));
            let dy = (origin.y - local.y).max(local.y - origin.y - extent.height).max(px(0.));
            if dx == px(0.) && dy == px(0.) {
                return Some(index);
            }
            if best.is_none_or(|(distance, _)| (dy, dx) < distance) {
                best = Some(((dy, dx), index));
            }
        }
        best.map(|(_, index)| index)
    }
}

fn image_hit(x: Pixels, left: Pixels, width: Pixels, start: usize) -> usize {
    if x < left + width / 2. { start } else { start + IMAGE_ATOM.len_utf8() }
}

#[cfg(test)]
mod signature_layout_tests {
    use super::*;

    #[test]
    fn placeholder_is_distinct_from_saved_text_in_both_themes() {
        for theme in [EditorTheme::light(), EditorTheme::dark()] {
            assert_eq!(placeholder_run(5, &theme).color, theme.ink_3);
            assert_eq!(text_run(5, &TextStyle::default(), &theme, false).color, theme.ink);
        }
    }

    #[test]
    fn default_text_matches_the_toolbar_font_and_twelve_point_size() {
        let style = TextStyle::default();
        assert_eq!(font_size_px(&style), 16.);
        let run = text_run(1, &style, &EditorTheme::light(), false);
        assert_eq!(run.font.family.as_ref(), "Microsoft YaHei");
    }

    #[test]
    fn a_short_text_run_does_not_intercept_clicks_on_the_logo_after_it() {
        let text = LayoutItem::Text(TextBox {
            global_start: 0, text: "A".into(), origin: point(px(0.), px(0.)),
            width: px(200.), align: TextAlign::Left, line: WrappedLine::default(), line_height: px(20.),
            rows: vec![Row { start: 0, end: 1, y: px(0.), offset_x: px(0.), start_x: px(0.), line_width: px(12.) }],
        });
        let logo = LayoutItem::Image(ImageBox {
            global_offset: 1, origin: point(px(12.), px(0.)), size: size(px(40.), px(20.)),
            source: None, alt: "logo".into(),
        });
        let layout = SignatureLayout {
            height: px(20.), items: vec![text, logo], cells: vec![], markers: vec![],
            placeholder: None, empty_lines: vec![],
        };
        assert_eq!(layout.hit(point(px(48.), px(10.))), Some(1 + IMAGE_ATOM.len_utf8()));
    }

    #[test]
    fn clicking_an_empty_table_cell_places_the_caret_in_that_cell() {
        let line = |x| Bounds::new(point(px(x), px(5.)), size(px(90.), px(20.)));
        let layout = SignatureLayout {
            height: px(32.), items: vec![], cells: vec![], markers: vec![],
            placeholder: None, empty_lines: vec![(0, line(5.)), (1, line(105.))],
        };
        assert_eq!(layout.hit(point(px(120.), px(12.))), Some(1));
        assert_eq!(layout.caret_bounds(1).unwrap().origin, point(px(105.), px(5.)));
    }
}


fn paragraph_props(paragraph: &Paragraph) -> ParagraphProps {
    paragraph
        .inlines
        .iter()
        .find_map(|inline| match inline {
            Inline::ParagraphProps(props) => Some(props.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

fn paragraph_base_height(props: &ParagraphProps, factor: f32) -> Pixels {
    let size = props.font_size_pt.map(|pt| pt * 96.0 / 72.0).unwrap_or(DEFAULT_FONT_SIZE);
    px(size * factor)
}

fn width_to_px(width: Width, available: Pixels) -> Pixels {
    match width {
        Width::Px(value) => px(value),
        Width::Pt(value) => px(value * 96.0 / 72.0),
        Width::Percent(value) => px(f32::from(available) * value / 100.0),
    }
}

pub(super) fn resolved_table_width(width: Option<Width>, available: Pixels) -> Pixels {
    let available = available.max(px(1.));
    let requested = width.map(|value| width_to_px(value, available)).unwrap_or(available);
    requested.min(available).max(px(1.))
}

/// Two-column contact tables often specify only the table width. Reserve enough space for
/// each short label and its padding instead of giving half the line to e.g. “电话”.
fn label_width(table: &Table) -> Option<f32> {
    if !table.borderless || table.rows.len() < 2 {
        return None;
    }
    let mut widest = 0.0_f32;
    for row in &table.rows {
        let [label, _] = row.as_slice() else { return None };
        let [Block::Paragraph(p)] = label.blocks.as_slice() else { return None };
        let pad = cell_padding_px(table, Some(label));
        let mut width = f32::from(pad.left + pad.right) + 2.;
        let mut count = 0;
        for inline in &p.inlines {
            match inline {
                Inline::ParagraphProps(_) => continue,
                Inline::Text { text, style } => {
                    for ch in text.chars() {
                        count += 1;
                        if count > 10 { return None; }
                        width += font_size_px(style) * if ch.is_ascii() { 0.7 } else { 1.05 };
                    }
                }
                _ => return None,
            }
        }
        widest = widest.max(width.ceil());
    }
    Some(widest)
}

pub(super) fn column_widths(table: &Table, cols: usize, table_width: Pixels, border: Pixels) -> Vec<Pixels> {
    let total = (f32::from(table_width) - f32::from(border) * (cols as f32 + 1.)).max(1.0);
    let mut fixed: Vec<Option<f32>> = vec![None; cols];
    for row in &table.rows {
        for (c, cell) in row.iter().enumerate() {
            if c >= cols || fixed[c].is_some() {
                continue;
            }
            if let Some(width) = cell.width {
                let value = match width {
                    Width::Px(v) => v,
                    Width::Pt(v) => v * 96.0 / 72.0,
                    Width::Percent(v) => total * v / 100.0,
                };
                fixed[c] = Some(value.clamp(1.0, total));
            }
        }
    }
    if cols == 2 && fixed.iter().all(Option::is_none) {
        fixed[0] = label_width(table).map(|w| w.min(total * 0.4));
    }
    let used: f32 = fixed.iter().flatten().sum();
    let unspecified = fixed.iter().filter(|slot| slot.is_none()).count();
    let mut widths: Vec<f32> = fixed.iter().map(|slot| slot.unwrap_or(0.0)).collect();
    if unspecified > 0 {
        let share = (total - used).max(1.0) / unspecified as f32;
        for (i, slot) in fixed.iter().enumerate() {
            if slot.is_none() {
                widths[i] = share;
            }
        }
    }
    let assigned = widths.iter().sum::<f32>();
    if assigned > total {
        let scale = total / assigned;
        for width in &mut widths {
            *width *= scale;
        }
    }
    widths.into_iter().map(|w| px(w.max(1.0))).collect()
}

#[derive(Clone, Copy)]
pub(super) struct PaddingPx {
    pub(super) top: Pixels,
    pub(super) right: Pixels,
    pub(super) bottom: Pixels,
    pub(super) left: Pixels,
}

pub(super) fn cell_padding_px(table: &Table, cell: Option<&TableCell>) -> PaddingPx {
    if let Some(padding) = cell.and_then(|cell| cell.padding) {
        let pt = |value: f32| px(value * 96.0 / 72.0);
        return PaddingPx { top: pt(padding.top), right: pt(padding.right), bottom: pt(padding.bottom), left: pt(padding.left) };
    }
    let uniform = |value: f32| PaddingPx { top: px(value), right: px(value), bottom: px(value), left: px(value) };
    if let Some(padding) = table.cell_padding {
        return uniform(padding as f32);
    }
    uniform(if table.borderless { 0.0 } else { CELL_PADDING })
}

struct FlowBuilder<'a> {
    theme: EditorTheme,
    ranges: &'a [(usize, usize)],
    marked: Option<Range<usize>>,
    items: Vec<LayoutItem>,
    cells: Vec<Bounds<Pixels>>,
    markers: Vec<Marker>,
    empty_lines: Vec<(usize, Bounds<Pixels>)>,
    y: Pixels,
}

impl<'a> FlowBuilder<'a> {
    fn new(theme: EditorTheme, ranges: &'a [(usize, usize)], marked: Option<Range<usize>>) -> Self {
        FlowBuilder { theme, ranges, marked, items: Vec::new(), cells: Vec::new(), markers: Vec::new(), empty_lines: Vec::new(), y: px(0.) }
    }

    fn offset(&mut self, dx: Pixels, dy: Pixels) {
        for item in &mut self.items {
            match item {
                LayoutItem::Text(t) => t.origin += point(dx, dy),
                LayoutItem::Image(img) => img.origin += point(dx, dy),
                LayoutItem::Missing(m) => m.origin += point(dx, dy),
                LayoutItem::Background { bounds, .. } => bounds.origin += point(dx, dy),
            }
        }
        for cell in &mut self.cells {
            cell.origin += point(dx, dy);
        }
        for marker in &mut self.markers {
            marker.at += point(dx, dy);
        }
        for (_, line) in &mut self.empty_lines {
            line.origin += point(dx, dy);
        }
    }

    fn layout_blocks(&mut self, blocks: &[Block], x: Pixels, width: Pixels, unit_cursor: &mut usize, window: &mut Window) {
        for block in blocks {
            match block {
                Block::Paragraph(p) => {
                    let unit_index = *unit_cursor;
                    *unit_cursor += 1;
                    self.layout_paragraph(p, unit_index, x, width, window);
                }
                Block::List(list) => {
                    let mut number = list.start;
                    for item in &list.items {
                        let marker_text = if list.ordered { format!("{number}. ") } else { "• ".to_string() };
                        let marker_y = self.y;
                        let indent = px(LIST_INDENT);
                        self.layout_blocks(item, x + indent, (width - indent).max(px(1.)), unit_cursor, window);
                        let run = text_run(marker_text.len(), &TextStyle::default(), &self.theme, false);
                        let line = window.text_system().shape_line(SharedString::from(marker_text), px(DEFAULT_FONT_SIZE), &[run], None);
                        self.markers.push(Marker { line, at: point(x, marker_y), line_height: px(DEFAULT_LINE_HEIGHT) });
                        number += 1;
                    }
                }
                Block::Table(table) => self.layout_table(table, x, width, unit_cursor, window),
            }
        }
    }

    fn layout_table(&mut self, table: &Table, x: Pixels, width: Pixels, unit_cursor: &mut usize, window: &mut Window) {
        let cols = table.rows.iter().map(Vec::len).max().unwrap_or(0);
        if cols == 0 {
            return;
        }
        let table_width = resolved_table_width(table.width, width);
        let border = if table.borderless { px(0.) } else { px(TABLE_BORDER) };
        let col_widths = column_widths(table, cols, table_width, border);
        let mut col_x = Vec::with_capacity(cols);
        let mut cursor = x + border;
        for col_width in &col_widths {
            col_x.push(cursor);
            cursor += *col_width + border;
        }
        for row in &table.rows {
            let row_top = self.y;
            let mut children = Vec::new();
            let mut max_h = px(0.);
            for c in 0..cols {
                let mut child = FlowBuilder::new(self.theme, self.ranges, self.marked.clone());
                let cell = row.get(c);
                let pad = cell_padding_px(table, cell);
                let inner_width = (col_widths[c] - pad.left - pad.right).max(px(1.));
                if let Some(cell) = cell {
                    child.layout_blocks(&cell.blocks, px(0.), inner_width, unit_cursor, window);
                }
                let content_h = if table.borderless { child.y } else { child.y.max(px(DEFAULT_LINE_HEIGHT)) };
                let box_h = content_h + pad.top + pad.bottom;
                max_h = max_h.max(box_h);
                children.push((c, child, pad, content_h));
            }
            for (c, mut child, pad, content_h) in children {
                let valign = row.get(c).and_then(|cell| cell.vertical_align).unwrap_or(VerticalAlign::Top);
                let dy = match valign {
                    VerticalAlign::Top => row_top + pad.top,
                    VerticalAlign::Middle => row_top + (max_h - content_h) / 2.,
                    VerticalAlign::Bottom => row_top + max_h - content_h - pad.bottom,
                };
                if !table.borderless {
                    self.cells.push(Bounds::new(point(col_x[c], row_top), size(col_widths[c], max_h)));
                }
                child.offset(col_x[c] + pad.left, dy);
                self.items.extend(child.items);
                self.empty_lines.extend(child.empty_lines);
                self.cells.extend(child.cells);
                self.markers.extend(child.markers);
            }
            self.y = row_top + max_h + border;
        }
    }

    fn layout_paragraph(&mut self, p: &Paragraph, unit_index: usize, x0: Pixels, width: Pixels, window: &mut Window) {
        let align = match p.align {
            Align::Left => TextAlign::Left,
            Align::Center => TextAlign::Center,
            Align::Right => TextAlign::Right,
        };
        let props = paragraph_props(p);
        let factor = if props.margin_zero { COMPACT_LINE_HEIGHT_FACTOR } else { LINE_HEIGHT_FACTOR };
        let base_h = paragraph_base_height(&props, factor);
        let (unit_start, unit_len) = self.ranges.get(unit_index).copied().unwrap_or((0, 0));
        let marked_local = self.marked.as_ref().and_then(|m| {
            let start = m.start.max(unit_start);
            let end = m.end.min(unit_start + unit_len);
            (start < end).then(|| start - unit_start..end - unit_start)
        });
        let first_item = self.items.len();
        let start_y = self.y;
        let mut cursor_x = x0;
        let mut line_h = px(0.);
        let mut local_pos = 0usize;
        let mut has_content = false;
        let finish_line = |y: &mut Pixels, cursor_x: &mut Pixels, line_h: &mut Pixels| {
            let h = if *line_h > px(0.) { *line_h } else { base_h };
            *y += h;
            *cursor_x = x0;
            *line_h = px(0.);
        };
        for inline in &p.inlines {
            match inline {
                Inline::ParagraphProps(_) => {}
                Inline::Text { text, style } => {
                    let mut first = true;
                    for part in text.split('\n') {
                        if !first {
                            finish_line(&mut self.y, &mut cursor_x, &mut line_h);
                            local_pos += 1;
                        }
                        first = false;
                        if part.is_empty() {
                            continue;
                        }
                        let part_len = part.len();
                        let seg_marked = marked_local.as_ref().and_then(|m| {
                            let a = m.start.max(local_pos);
                            let b = m.end.min(local_pos + part_len);
                            (a < b).then(|| a - local_pos..b - local_pos)
                        });
                        let consumed = self.layout_text_segment(
                            part, style, unit_start + local_pos, x0, width, &mut cursor_x, &mut line_h, align, seg_marked, factor,
                            window,
                        );
                        local_pos += part_len;
                        has_content |= consumed;
                    }
                }
                Inline::Break => {
                    finish_line(&mut self.y, &mut cursor_x, &mut line_h);
                    local_pos += 1;
                    has_content = true;
                }
                Inline::Image(image) => {
                    self.layout_image(image, unit_start + local_pos, x0, width, &mut cursor_x, &mut line_h, base_h, window);
                    local_pos += IMAGE_ATOM.len_utf8();
                    has_content = true;
                }
            }
        }
        if align != TextAlign::Left {
            align_inline_rows(&mut self.items[first_item..], width, align);
        }
        let empty = !has_content && p.inlines.iter().all(|inline| matches!(inline, Inline::ParagraphProps(_)));
        if cursor_x > x0 || line_h > px(0.) {
            let h = if line_h > px(0.) { line_h } else { base_h };
            self.y += h;
        } else if empty {
            self.empty_lines.push((unit_start, Bounds::new(point(x0, start_y), size(width, base_h))));
            self.y += base_h;
        } else if self.y == start_y {
            self.y += base_h;
        }
        if let Some(background) = props.background.as_deref().and_then(parse_css_color) {
            let height = (self.y - start_y).max(px(1.));
            self.items.push(LayoutItem::Background {
                bounds: Bounds::new(point(x0, start_y), size(width, height)),
                color: background,
            });
        }
    }

    fn layout_text_segment(
        &mut self,
        text: &str,
        style: &TextStyle,
        global_start: usize,
        x0: Pixels,
        width: Pixels,
        cursor_x: &mut Pixels,
        line_h: &mut Pixels,
        align: TextAlign,
        marked: Option<Range<usize>>,
        factor: f32,
        window: &mut Window,
    ) -> bool {
        let font_size = font_size_px(style);
        let line_height = px(font_size * factor);
        let runs = build_runs(text, style, &self.theme, marked);
        let Ok(lines) = window.text_system().shape_text_with_options(SharedString::from(text.to_string()), px(font_size), &runs, Some(width), None, WRAP_OPTIONS) else {
            return false;
        };
        let Some(line) = lines.into_iter().next() else { return false };
        let wrapped = !line.wrap_boundaries.is_empty();
        let line_width = line.unwrapped_layout.width;
        if wrapped {
            if *cursor_x > x0 || *line_h > px(0.) {
                let h = (*line_h).max(line_height);
                self.y += h;
                *cursor_x = x0;
                *line_h = px(0.);
            }
            let rows = compute_rows(&line, text.len(), line_height, width, align);
            let height = line_height * rows.len() as f32;
            self.items.push(LayoutItem::Text(TextBox {
                global_start,
                text: text.to_string(),
                origin: point(x0, self.y),
                width,
                align,
                line,
                line_height,
                rows,
            }));
            self.y += height;
            *cursor_x = x0;
            *line_h = px(0.);
            return true;
        }
        if *cursor_x > x0 && *cursor_x + line_width > x0 + width {
            let h = (*line_h).max(line_height);
            self.y += h;
            *cursor_x = x0;
            *line_h = px(0.);
        }
        let at_line_start = *cursor_x == x0;
        let paint_align = if at_line_start { align } else { TextAlign::Left };
        let offset_x = if at_line_start {
            match align {
                TextAlign::Left => px(0.),
                TextAlign::Center => (width - line_width) / 2.,
                TextAlign::Right => width - line_width,
            }
        } else {
            px(0.)
        };
        let rows = vec![Row { start: 0, end: text.len(), y: px(0.), offset_x, start_x: px(0.), line_width }];
        self.items.push(LayoutItem::Text(TextBox {
            global_start,
            text: text.to_string(),
            origin: point(*cursor_x, self.y),
            width,
            align: paint_align,
            line,
            line_height,
            rows,
        }));
        *cursor_x += line_width;
        *line_h = (*line_h).max(line_height);
        true
    }

    fn layout_image(
        &mut self,
        image: &super::Image,
        global_offset: usize,
        x0: Pixels,
        width: Pixels,
        cursor_x: &mut Pixels,
        line_h: &mut Pixels,
        base_h: Pixels,
        window: &mut Window,
    ) {
        let (intrinsic_w, intrinsic_h, source) = match &image.source {
            ImageSource::Data { mime, base64, .. } => {
                let bytes = base64::engine::general_purpose::STANDARD.decode(base64).ok();
                let dims = bytes.as_ref().and_then(|b| waftmail_core::AccountProfile::validate_signature_image(b).ok());
                let (w, h) = dims.map(|(_, w, h)| (w as f32, h as f32)).unwrap_or((160.0, 40.0));
                (w, h, bytes.map(|b| (*mime, b)))
            }
            ImageSource::Missing => (160.0, 36.0, None),
        };
        let (mut w, mut h) = (image.width.map(|v| v as f32).unwrap_or(intrinsic_w), image.height.map(|v| v as f32).unwrap_or(intrinsic_h));
        if w <= 0.0 || h <= 0.0 {
            w = 160.0;
            h = 40.0;
        }
        let avail = f32::from(width);
        if w > avail {
            h = (h * avail / w).max(1.0);
            w = avail;
        }
        let box_size = size(px(w), px(h));
        if *cursor_x > x0 && *cursor_x + box_size.width > x0 + width {
            let lh = (*line_h).max(px(DEFAULT_LINE_HEIGHT));
            self.y += lh;
            *cursor_x = x0;
            *line_h = px(0.);
        }
        let origin = point(*cursor_x, self.y);
        match &image.source {
            ImageSource::Missing => {
                let alt = image.alt.clone().unwrap_or_else(|| "图片缺失".to_string());
                let inner_width = (box_size.width - px(12.)).max(px(1.));
                let run = text_run(alt.len(), &TextStyle::default(), &self.theme, false);
                let lines = window
                    .text_system()
                    .shape_text_with_options(SharedString::from(alt), px(12.0), &[run], Some(inner_width), None, WRAP_OPTIONS)
                    .map(|l| l.into_vec())
                    .unwrap_or_default();
                self.items.push(LayoutItem::Missing(MissingBox { global_offset, origin, size: box_size, lines, line_height: px(16.) }));
            }
            ImageSource::Data { .. } => {
                let alt = image.alt.clone().unwrap_or_default();
                self.items.push(LayoutItem::Image(ImageBox { global_offset, origin, size: box_size, source, alt }));
            }
        }
        *cursor_x += box_size.width;
        *line_h = (*line_h).max(box_size.height);
    }
}

// Position adjacent styles and logos as one row. Wrapped runs already align per line.
fn align_inline_rows(items: &mut [LayoutItem], width: Pixels, align: TextAlign) {
    let geometry = |item: &LayoutItem| match item {
        LayoutItem::Text(t) => (t.origin.y, t.rows[0].line_width),
        LayoutItem::Image(img) => (img.origin.y, img.size.width),
        LayoutItem::Missing(m) => (m.origin.y, m.size.width),
        LayoutItem::Background { bounds, .. } => (bounds.origin.y, px(0.)),
    };
    for row in items.chunk_by_mut(|a, b| geometry(a).0 == geometry(b).0) {
        if matches!(row.first(), Some(LayoutItem::Text(t)) if t.rows.len() > 1) { continue; }
        let used = row.iter().fold(px(0.), |w, item| w + geometry(item).1);
        let slack = (width - used).max(px(0.));
        let shift = if align == TextAlign::Center { slack / 2. } else { slack };
        for item in row {
            match item {
                LayoutItem::Text(t) => {
                    t.origin.x += shift;
                    t.align = TextAlign::Left;
                    t.rows[0].offset_x = px(0.);
                }
                LayoutItem::Image(img) => img.origin.x += shift,
                LayoutItem::Missing(m) => m.origin.x += shift,
                LayoutItem::Background { bounds, .. } => bounds.origin.x += shift,
            }
        }
    }
}

fn compute_rows(line: &WrappedLine, len: usize, line_height: Pixels, width: Pixels, align: TextAlign) -> Vec<Row> {
    let layout = &line.unwrapped_layout;
    let boundaries: Vec<(usize, Pixels)> = line
        .wrap_boundaries
        .iter()
        .map(|b| {
            let g = &layout.runs[b.run_ix].glyphs[b.glyph_ix];
            (g.index, g.position.x)
        })
        .collect();
    let mut rows = Vec::new();
    let mut row_start = (0usize, px(0.));
    let mut y = px(0.);
    for i in 0..=boundaries.len() {
        let row_end = boundaries.get(i).copied().unwrap_or((len, layout.width));
        let line_width = row_end.1 - row_start.1;
        let offset_x = match align {
            TextAlign::Left => px(0.),
            TextAlign::Center => (width - line_width) / 2.,
            TextAlign::Right => width - line_width,
        };
        rows.push(Row { start: row_start.0, end: row_end.0, y, offset_x, start_x: row_start.1, line_width });
        y += line_height;
        row_start = row_end;
    }
    rows
}

fn placeholder_run(len: usize, theme: &EditorTheme) -> TextRun {
    TextRun { color: theme.ink_3, ..text_run(len, &TextStyle::default(), theme, false) }
}

fn font_size_px(style: &TextStyle) -> f32 {
    style.font_size_pt.map(|pt| pt * 96.0 / 72.0).unwrap_or(DEFAULT_FONT_SIZE)
}

fn is_light_color(color: Hsla) -> bool {
    let rgba = Rgba::from(color);
    let channel = |c: f32| if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    let luminance = 0.2126 * channel(rgba.r) + 0.7152 * channel(rgba.g) + 0.0722 * channel(rgba.b);
    luminance > 0.5
}

fn text_run(len: usize, style: &TextStyle, theme: &EditorTheme, marked: bool) -> TextRun {
    let background_raw = style.background.as_deref().and_then(parse_css_color);
    let background = background_raw.map(|c| theme.shown(c));
    // 浅色底（如 Office 分隔条/色块）在深色主题里保持深色字，避免把黑字映射成浅色后看不清。
    let on_light = background_raw.is_some_and(is_light_color);
    let mut color = theme.ink;
    if style.link.is_some() {
        color = theme.accent_text;
    }
    if let Some(c) = style.color.as_deref().and_then(parse_css_color) {
        color = if on_light { c } else { theme.shown(c) };
    } else if on_light {
        let light = EditorTheme::light();
        color = if style.link.is_some() { light.accent_text } else { light.ink };
    }
    let underline = if style.underline || style.link.is_some() || marked {
        Some(UnderlineStyle { thickness: px(1.), color: Some(color), wavy: false })
    } else {
        None
    };
    let strikethrough = style.strike.then_some(StrikethroughStyle { thickness: px(1.), color: Some(color) });
    let family = style
        .font_family
        .as_deref()
        .and_then(|f| f.split(',').next())
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .map(SharedString::from)
        .unwrap_or_else(|| SharedString::new_static(super::DEFAULT_FONT_FAMILY));
    TextRun {
        len,
        font: Font {
            family,
            features: FontFeatures::default(),
            fallbacks: None,
            weight: if style.bold { FontWeight::BOLD } else { FontWeight::NORMAL },
            style: if style.italic { FontStyle::Italic } else { FontStyle::Normal },
        },
        color,
        background_color: background,
        underline,
        strikethrough,
        letter_spacing: Default::default(),
    }
}

fn build_runs(text: &str, style: &TextStyle, theme: &EditorTheme, marked: Option<Range<usize>>) -> Vec<TextRun> {
    let base = text_run(text.len(), style, theme, false);
    let Some(marked) = marked.filter(|m| m.end > m.start && m.start < text.len()) else {
        return vec![base];
    };
    let start = floor_char_boundary(text, marked.start);
    let end = floor_char_boundary(text, marked.end.min(text.len()));
    let mut runs = Vec::new();
    if start > 0 {
        runs.push(TextRun { len: start, ..base.clone() });
    }
    if end > start {
        runs.push(TextRun { len: end - start, underline: Some(UnderlineStyle { thickness: px(1.), color: Some(base.color), wavy: false }), ..base.clone() });
    }
    if end < text.len() {
        runs.push(TextRun { len: text.len() - end, ..base });
    }
    runs
}

fn floor_char_boundary(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn utf16_to_byte(s: &str, utf16: usize) -> usize {
    let mut units = 0usize;
    for (i, c) in s.char_indices() {
        if units >= utf16 {
            return i;
        }
        units += c.len_utf16();
    }
    s.len()
}

fn byte_to_utf16(s: &str, byte: usize) -> usize {
    s[..floor_char_boundary(s, byte)].encode_utf16().count()
}

fn text_for_utf16_range(s: &str, start: usize, end: usize) -> (String, Range<usize>) {
    let a = utf16_to_byte(s, start);
    let b = utf16_to_byte(s, end).max(a);
    (s[a..b].to_string(), byte_to_utf16(s, a)..byte_to_utf16(s, b))
}

// ---------------------------------------------------------------------------------------------
// Editable view

pub(crate) struct SignatureEditor {
    edit: SignatureEdit,
    focus_handle: FocusHandle,
    placeholder: SharedString,
    theme: Option<EditorTheme>,
    min_height: Pixels,
    marked: Option<Range<usize>>,
    last_bounds: Option<Bounds<Pixels>>,
    layout_cache: Option<(LayoutKey, Rc<SignatureLayout>)>,
    scroll_handle: Option<ScrollHandle>,
    autoscroll: bool,
    caret_visible: bool,
    blink_epoch: usize,
    blink_task: Option<Task<()>>,
    drag: Option<usize>,
    seen_version: u64,
    seen_selection: SelectionState,
    seen_format: FormatState,
    last_error: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SignatureEditorEvent> for SignatureEditor {}

impl Focusable for SignatureEditor {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl SignatureEditor {
    pub(crate) fn new(initial: SignatureDocument, placeholder: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let edit = SignatureEdit::new(initial);
        let seen_version = edit.version();
        let seen_selection = edit.selection();
        let seen_format = edit.format_state();
        let subscriptions = vec![
            cx.on_focus(&focus_handle, window, |this, _window, cx| {
                this.restart_blink(cx);
                cx.emit(SignatureEditorEvent::Focused);
                cx.notify();
            }),
            cx.on_blur(&focus_handle, window, |this, _window, cx| {
                this.blink_task = None;
                this.drag = None;
                if this.marked.take().is_some() {
                    cx.notify();
                }
                cx.emit(SignatureEditorEvent::Blurred);
                cx.notify();
            }),
        ];
        SignatureEditor {
            edit,
            focus_handle,
            placeholder: placeholder.into(),
            theme: None,
            min_height: px(96.),
            marked: None,
            last_bounds: None,
            layout_cache: None,
            scroll_handle: None,
            autoscroll: false,
            caret_visible: true,
            blink_epoch: 0,
            blink_task: None,
            drag: None,
            seen_version,
            seen_selection,
            seen_format,
            last_error: None,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn document(&self) -> &SignatureDocument {
        self.edit.document()
    }

    pub(crate) fn html(&self) -> String {
        self.edit.html()
    }

    pub(crate) fn text(&self) -> String {
        self.edit.text()
    }

    pub(crate) fn flat_text(&self) -> String {
        self.edit.flat_text()
    }

    pub(crate) fn selection_state(&self) -> SelectionState {
        self.edit.selection()
    }

    pub(crate) fn selection_text(&self) -> String {
        self.edit.selection_text()
    }

    pub(crate) fn format_state(&self) -> FormatState {
        self.edit.format_state()
    }

    pub(crate) fn is_composing(&self) -> bool {
        self.marked.is_some()
    }

    pub(crate) fn has_missing_image(&self) -> bool {
        self.edit.has_missing_image()
    }

    pub(crate) fn select_first_missing_image(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let changed = self.edit.select_first_missing_image();
        if changed {
            self.after_edit(window, cx);
        }
        changed
    }

    pub(crate) fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let had_content = !self.edit.document().blocks.is_empty();
        self.edit.select_all();
        self.edit.insert_text("");
        self.after_edit(window, cx);
        had_content
    }

    pub(crate) fn take_error(&mut self) -> Option<String> {
        self.last_error.take()
    }

    pub(crate) fn set_document(&mut self, doc: SignatureDocument, window: &mut Window, cx: &mut Context<Self>) {
        self.edit.set_document(doc);
        self.marked = None;
        self.drag = None;
        self.layout_cache = None;
        self.seen_version = self.edit.version();
        self.seen_selection = self.edit.selection();
        self.seen_format = self.edit.format_state();
        self.autoscroll = true;
        window.invalidate_character_coordinates();
        cx.emit(SignatureEditorEvent::SelectionChanged);
        cx.notify();
    }

    pub(crate) fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus_handle, cx);
    }

    pub(crate) fn is_focused(&self, window: &Window) -> bool {
        self.focus_handle.is_focused(window)
    }

    pub(crate) fn set_placeholder(&mut self, placeholder: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.placeholder = placeholder.into();
        self.layout_cache = None;
        cx.notify();
    }

    pub(crate) fn set_theme(&mut self, theme: Option<EditorTheme>, cx: &mut Context<Self>) {
        self.theme = theme;
        self.layout_cache = None;
        cx.notify();
    }

    pub(crate) fn set_min_height(&mut self, min_height: Pixels, cx: &mut Context<Self>) {
        self.min_height = min_height;
        cx.notify();
    }

    pub(crate) fn set_scroll_handle(&mut self, handle: Option<ScrollHandle>) {
        self.scroll_handle = handle;
    }

    fn theme_for(&self, window: &Window) -> EditorTheme {
        self.theme.unwrap_or_else(|| match window.appearance() {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => EditorTheme::dark(),
            _ => EditorTheme::light(),
        })
    }

    fn layout_for(&mut self, width: Pixels, window: &mut Window) -> Rc<SignatureLayout> {
        let key = LayoutKey {
            version: self.edit.version(),
            width,
            marked: self.marked.clone(),
            theme: self.theme_for(window),
            placeholder: !self.placeholder.is_empty(),
        };
        if let Some((k, layout)) = &self.layout_cache {
            if *k == key {
                return layout.clone();
            }
        }
        let placeholder = key.placeholder.then(|| self.placeholder.to_string());
        let layout = Rc::new(SignatureLayout::build(&self.edit, width, key.theme, key.marked.clone(), placeholder.as_deref(), window));
        self.layout_cache = Some((key, layout.clone()));
        layout
    }

    fn current_layout(&mut self, window: &mut Window) -> Option<Rc<SignatureLayout>> {
        let width = self.last_bounds?.size.width;
        Some(self.layout_for(width, window))
    }

    fn restart_blink(&mut self, cx: &mut Context<Self>) {
        self.caret_visible = true;
        self.blink_epoch += 1;
        let epoch = self.blink_epoch;
        self.blink_task = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(BLINK_INTERVAL).await;
            let alive = this
                .update(cx, |this, cx| {
                    if this.blink_epoch != epoch {
                        return false;
                    }
                    this.caret_visible = !this.caret_visible;
                    cx.notify();
                    true
                })
                .unwrap_or(false);
            if !alive {
                break;
            }
        }));
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let version = self.edit.version();
        let selection = self.edit.selection();
        let format = self.edit.format_state();
        let doc_changed = version != self.seen_version;
        let selection_changed = selection != self.seen_selection;
        let format_changed = format != self.seen_format;
        if doc_changed {
            self.seen_version = version;
            cx.emit(SignatureEditorEvent::Changed);
        }
        if selection_changed {
            self.seen_selection = selection;
        }
        if format_changed {
            self.seen_format = format;
        }
        if selection_changed || format_changed || doc_changed {
            cx.emit(SignatureEditorEvent::SelectionChanged);
        }
        if doc_changed || selection_changed {
            self.autoscroll = true;
            if self.focus_handle.is_focused(window) {
                self.restart_blink(cx);
            }
            window.invalidate_character_coordinates();
        }
        cx.notify();
    }

    fn after_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync(window, cx);
        if let Some(error) = self.take_error() {
            cx.emit(SignatureEditorEvent::Error(error));
        }
    }

    // Commands for the settings toolbar. Each applies to the stored selection, so clicking
    // a toolbar button does not lose the selection.

    pub(crate) fn toggle_bold(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let changed = self.edit.toggle_bold();
        self.after_edit(window, cx);
        changed
    }

    pub(crate) fn toggle_italic(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let changed = self.edit.toggle_italic();
        self.after_edit(window, cx);
        changed
    }

    pub(crate) fn toggle_underline(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let changed = self.edit.toggle_underline();
        self.after_edit(window, cx);
        changed
    }

    pub(crate) fn toggle_strike(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let changed = self.edit.toggle_strike();
        self.after_edit(window, cx);
        changed
    }

    pub(crate) fn set_font_family(&mut self, family: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let result = self.edit.set_font_family(family);
        self.record_result(&result);
        self.after_edit(window, cx);
        result
    }

    pub(crate) fn set_font_size_pt(&mut self, size: Option<f32>, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let result = self.edit.set_font_size_pt(size);
        self.record_result(&result);
        self.after_edit(window, cx);
        result
    }

    pub(crate) fn set_text_color(&mut self, color: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let result = self.edit.set_text_color(color);
        self.record_result(&result);
        self.after_edit(window, cx);
        result
    }

    pub(crate) fn set_background_color(&mut self, color: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let result = self.edit.set_background_color(color);
        self.record_result(&result);
        self.after_edit(window, cx);
        result
    }

    pub(crate) fn set_alignment(&mut self, align: Align, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let changed = self.edit.set_alignment(align);
        self.after_edit(window, cx);
        changed
    }

    pub(crate) fn toggle_bullet_list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let changed = self.edit.toggle_bullet_list();
        self.after_edit(window, cx);
        changed
    }

    pub(crate) fn toggle_ordered_list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let changed = self.edit.toggle_ordered_list();
        self.after_edit(window, cx);
        changed
    }

    pub(crate) fn clear_formatting(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let changed = self.edit.clear_formatting();
        self.after_edit(window, cx);
        changed
    }

    pub(crate) fn set_link(&mut self, href: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let result = self.edit.set_link(href);
        self.record_result(&result);
        self.after_edit(window, cx);
        result
    }

    pub(crate) fn remove_link(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let changed = self.edit.remove_link();
        self.after_edit(window, cx);
        changed
    }

    pub(crate) fn insert_image_bytes(&mut self, bytes: &[u8], window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let result = self.edit.insert_image_bytes(bytes);
        self.record_result(&result);
        self.after_edit(window, cx);
        result
    }

    pub(crate) fn replace_image_bytes(&mut self, bytes: &[u8], window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let result = self.edit.replace_image_bytes(bytes);
        self.record_result(&result);
        self.after_edit(window, cx);
        result
    }

    pub(crate) fn remove_image(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let changed = self.edit.remove_image();
        self.after_edit(window, cx);
        changed
    }

    pub(crate) fn scale_image_to_width(&mut self, width: u32, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let result = self.edit.scale_image_to_width(width);
        self.record_result(&result);
        self.after_edit(window, cx);
        result
    }

    pub(crate) fn insert_card(&mut self, name: &str, email: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let result = self.edit.insert_card(name, email);
        self.record_result(&result);
        self.after_edit(window, cx);
        result
    }

    pub(crate) fn insert_table(&mut self, rows: usize, cols: usize, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let result = self.edit.insert_table(rows, cols);
        self.record_result(&result);
        self.after_edit(window, cx);
        result
    }

    pub(crate) fn remove_table(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let changed = self.edit.remove_table();
        self.after_edit(window, cx);
        changed
    }

    pub(crate) fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let changed = self.edit.undo();
        self.after_edit(window, cx);
        changed
    }

    pub(crate) fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let changed = self.edit.redo();
        self.after_edit(window, cx);
        changed
    }

    pub(crate) fn select_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit.select_all();
        self.after_edit(window, cx);
    }

    pub(crate) fn insert_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let changed = self.edit.insert_text(text);
        self.after_edit(window, cx);
        changed
    }

    pub(crate) fn paste_plain(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let changed = self.edit.paste_plain(text);
        self.after_edit(window, cx);
        changed
    }

    pub(crate) fn paste_snapshot(&mut self, snapshot: &ClipboardSnapshot, window: &mut Window, cx: &mut Context<Self>) -> Result<bool, String> {
        let result = self.edit.paste_snapshot(snapshot);
        self.record_result(&result);
        self.after_edit(window, cx);
        result
    }

    pub(crate) fn paste_html_source(&mut self, html: &str, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.edit.paste_html_source(html);
        self.record_result(&result);
        self.after_edit(window, cx);
    }

    pub(crate) fn paste_item(&mut self, item: &ClipboardItem, window: &mut Window, cx: &mut Context<Self>) -> Result<bool, String> {
        let snapshot = snapshot_from_item(item);
        self.paste_snapshot(&snapshot, window, cx)
    }

    pub(crate) fn paste_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<bool, String> {
        #[cfg(target_os = "windows")]
        let snapshot = read_clipboard_snapshot();
        #[cfg(not(target_os = "windows"))]
        let snapshot = ClipboardSnapshot::default();
        if snapshot.cf_html.is_none() && snapshot.plain_text.is_none() && snapshot.png.is_none() && snapshot.dib.is_none() {
            if let Some(item) = cx.read_from_clipboard() {
                return self.paste_item(&item, window, cx);
            }
        }
        self.paste_snapshot(&snapshot, window, cx)
    }

    /// Ctrl+Shift+V：只取剪贴板纯文本按文字粘贴，不解析 HTML。
    pub(crate) fn paste_clipboard_plain(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        #[cfg(target_os = "windows")]
        let snapshot = read_clipboard_snapshot();
        #[cfg(not(target_os = "windows"))]
        let snapshot = ClipboardSnapshot::default();
        let text = snapshot.plain_text.or_else(|| cx.read_from_clipboard().and_then(|item| item.text()));
        match text {
            Some(text) => self.paste_plain(&text, window, cx),
            None => false,
        }
    }

    pub(crate) fn copy_selection(&mut self, cx: &mut Context<Self>) {
        let text = self.selection_text();
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    pub(crate) fn cut_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.selection_text();
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.edit.insert_text("");
            self.after_edit(window, cx);
        }
    }

    fn record_result<T>(&mut self, result: &Result<T, String>) {
        if let Err(err) = result {
            self.last_error = Some(err.clone());
        }
    }

    fn input_range(&mut self, range: Option<Range<usize>>) -> (usize, usize) {
        let flat = self.edit.flat_text();
        if let Some(r) = range {
            let a = utf16_to_byte(&flat, r.start);
            let b = utf16_to_byte(&flat, r.end);
            return (a.min(b), a.max(b));
        }
        if let Some(m) = &self.marked {
            return (m.start, m.end);
        }
        let sel = self.edit.selection();
        (sel.from().min(flat.len()), sel.to().min(flat.len()))
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_composing() {
            return;
        }
        let ks = &ev.keystroke;
        let m = ks.modifiers;
        let cmd = m.platform || m.control;
        if cmd && !m.alt {
            match ks.key.as_str() {
                "b" if !m.shift => {
                    cx.stop_propagation();
                    self.toggle_bold(window, cx);
                    return;
                }
                "i" if !m.shift => {
                    cx.stop_propagation();
                    self.toggle_italic(window, cx);
                    return;
                }
                "u" if !m.shift => {
                    cx.stop_propagation();
                    self.toggle_underline(window, cx);
                    return;
                }
                "z" => {
                    cx.stop_propagation();
                    if m.shift {
                        self.redo(window, cx);
                    } else {
                        self.undo(window, cx);
                    }
                    return;
                }
                "y" => {
                    cx.stop_propagation();
                    self.redo(window, cx);
                    return;
                }
                "c" => {
                    cx.stop_propagation();
                    self.copy_selection(cx);
                    return;
                }
                "x" => {
                    cx.stop_propagation();
                    self.cut_selection(window, cx);
                    return;
                }
                "v" if m.shift => {
                    cx.stop_propagation();
                    self.paste_clipboard_plain(window, cx);
                    return;
                }
                "v" => {
                    cx.stop_propagation();
                    let _ = self.paste_clipboard(window, cx);
                    return;
                }
                "a" => {
                    cx.stop_propagation();
                    self.select_all(window, cx);
                    return;
                }
                _ => {}
            }
        }
        match ks.key.as_str() {
            "backspace" => {
                cx.stop_propagation();
                if self.edit.backspace() {
                    self.after_edit(window, cx);
                }
            }
            "delete" => {
                cx.stop_propagation();
                if self.edit.delete_forward() {
                    self.after_edit(window, cx);
                }
            }
            "enter" => {
                cx.stop_propagation();
                self.edit.insert_text("\n");
                self.after_edit(window, cx);
            }
            "left" | "right" | "home" | "end" | "up" | "down" => {
                cx.stop_propagation();
                self.move_caret(ks.key.as_str(), m.shift, window, cx);
            }
            _ => {}
        }
    }

    fn move_caret(&mut self, key: &str, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        let flat = self.edit.flat_text();
        let sel = self.edit.selection();
        if !extend && !sel.is_collapsed() && matches!(key, "left" | "right" | "home" | "end" | "up" | "down") {
            let p = if matches!(key, "left" | "up" | "home") { sel.from() } else { sel.to() };
            self.edit.set_selection(p, p);
            self.after_edit(window, cx);
            return;
        }
        let head = sel.head.min(flat.len());
        let line_start = flat[..head].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let line_end = flat[head..].find('\n').map(|i| head + i).unwrap_or(flat.len());
        let target = match key {
            "left" => {
                let mut p = head.saturating_sub(1);
                while p > 0 && !flat.is_char_boundary(p) {
                    p -= 1;
                }
                p
            }
            "right" => {
                let mut p = (head + 1).min(flat.len());
                while p < flat.len() && !flat.is_char_boundary(p) {
                    p += 1;
                }
                p
            }
            "home" => line_start,
            "end" => line_end,
            "up" => {
                if line_start == 0 {
                    0
                } else {
                    let prev_end = line_start - 1;
                    let prev_start = flat[..prev_end].rfind('\n').map(|i| i + 1).unwrap_or(0);
                    let col = head - line_start;
                    floor_char_boundary(&flat, prev_start + col.min(prev_end - prev_start))
                }
            }
            "down" => {
                if line_end >= flat.len() {
                    flat.len()
                } else {
                    let next_start = line_end + 1;
                    let next_end = flat[next_start..].find('\n').map(|i| next_start + i).unwrap_or(flat.len());
                    let col = head - line_start;
                    floor_char_boundary(&flat, next_start + col.min(next_end - next_start))
                }
            }
            _ => head,
        };
        let anchor = if extend { sel.anchor.min(flat.len()) } else { target };
        self.edit.set_selection(anchor, target);
        self.after_edit(window, cx);
    }

    fn hit_offset(&mut self, position: Point<Pixels>, window: &mut Window) -> Option<usize> {
        let bounds = self.last_bounds?;
        let layout = self.current_layout(window)?;
        let local = position - bounds.origin;
        layout.hit(local).or_else(|| Some(self.edit.flat_text().len()))
    }

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        window.focus(&self.focus_handle, cx);
        let Some(offset) = self.hit_offset(ev.position, window) else { return };
        if ev.modifiers.shift && !self.edit.selection().is_collapsed() {
            let anchor = self.edit.selection().anchor;
            self.edit.set_selection(anchor, offset);
            self.drag = Some(anchor);
        } else if ev.modifiers.shift {
            let anchor = self.edit.selection().anchor;
            self.edit.set_selection(anchor, offset);
            self.drag = Some(anchor);
        } else {
            self.edit.set_selection(offset, offset);
            self.drag = Some(offset);
        }
        self.after_edit(window, cx);
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            return;
        }
        let Some(anchor) = self.drag else { return };
        let Some(offset) = self.hit_offset(ev.position, window) else { return };
        if self.edit.selection() != SelectionState::new(anchor, offset) {
            self.edit.set_selection(anchor, offset);
            self.after_edit(window, cx);
        }
    }

    fn on_mouse_up(&mut self, _ev: &MouseUpEvent, _window: &mut Window, _cx: &mut Context<Self>) {
        self.drag = None;
    }
}

fn snapshot_from_item(item: &ClipboardItem) -> ClipboardSnapshot {
    let mut snapshot = ClipboardSnapshot::default();
    for entry in item.entries() {
        match entry {
            ClipboardEntry::String(s) => snapshot.plain_text = Some(s.text.clone()),
            ClipboardEntry::Image(image) => {
                if image.format == ImageFormat::Png {
                    snapshot.png = Some(image.bytes.clone());
                }
            }
            ClipboardEntry::ExternalPaths(_) => {}
        }
    }
    snapshot
}

impl EntityInputHandler for SignatureEditor {
    fn text_for_range(&mut self, range: Range<usize>, adjusted: &mut Option<Range<usize>>, _window: &mut Window, _cx: &mut Context<Self>) -> Option<String> {
        let flat = self.edit.flat_text();
        let (text, real) = text_for_utf16_range(&flat, range.start, range.end);
        *adjusted = Some(real);
        Some(text)
    }

    fn selected_text_range(&mut self, _ignore: bool, _window: &mut Window, _cx: &mut Context<Self>) -> Option<UTF16Selection> {
        let flat = self.edit.flat_text();
        let sel = self.edit.selection();
        let anchor = byte_to_utf16(&flat, sel.anchor.min(flat.len()));
        let head = byte_to_utf16(&flat, sel.head.min(flat.len()));
        Some(UTF16Selection { range: anchor.min(head)..anchor.max(head), reversed: head < anchor })
    }

    fn marked_text_range(&self, _window: &mut Window, _cx: &mut Context<Self>) -> Option<Range<usize>> {
        let flat = self.edit.flat_text();
        let marked = self.marked.as_ref()?;
        Some(byte_to_utf16(&flat, marked.start)..byte_to_utf16(&flat, marked.end))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked.take().is_some() {
            self.after_edit(window, cx);
        }
    }

    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (from, to) = self.input_range(range);
        self.marked = None;
        self.edit.replace_range(from, to, text);
        self.after_edit(window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (from, to) = self.input_range(range);
        if new_text.is_empty() {
            if from != to {
                self.edit.replace_range(from, to, "");
            }
            self.marked = None;
        } else {
            self.edit.replace_range(from, to, new_text);
            let flat = self.edit.flat_text();
            let start = floor_char_boundary(&flat, from.min(flat.len()));
            let end = floor_char_boundary(&flat, (start + new_text.len()).min(flat.len()));
            self.marked = Some(start..end);
            if let Some(sel) = new_selected_range {
                let a = utf16_to_byte(new_text, sel.start);
                let b = utf16_to_byte(new_text, sel.end);
                self.edit.set_selection(start + a.min(new_text.len()), start + b.min(new_text.len()));
            }
        }
        self.after_edit(window, cx);
    }

    fn bounds_for_range(&mut self, range: Range<usize>, element_bounds: Bounds<Pixels>, window: &mut Window, _cx: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let flat = self.edit.flat_text();
        let a = utf16_to_byte(&flat, range.start);
        let b = utf16_to_byte(&flat, range.end).max(a);
        let layout = self.layout_for(element_bounds.size.width, window);
        let start = layout.caret_bounds(a)?;
        let width = layout
            .caret_bounds(b)
            .filter(|end| end.origin.y == start.origin.y && end.origin.x > start.origin.x)
            .map(|end| end.origin.x - start.origin.x)
            .unwrap_or(px(0.));
        Some(Bounds::new(element_bounds.origin + start.origin, size(width, start.size.height)))
    }

    fn character_index_for_point(&mut self, point: Point<Pixels>, window: &mut Window, _cx: &mut Context<Self>) -> Option<usize> {
        let bounds = self.last_bounds?;
        let layout = self.current_layout(window)?;
        let offset = layout.hit(point - bounds.origin)?;
        Some(byte_to_utf16(&self.edit.flat_text(), offset))
    }

    fn text_length_utf16(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> Option<usize> {
        Some(self.edit.flat_text().encode_utf16().count())
    }
}

impl Render for SignatureEditor {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .track_focus(&self.focus_handle)
            .key_context("SignatureEditor")
            .cursor(CursorStyle::IBeam)
            .w_full()
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .child(SignatureElement::new(cx.entity()))
    }
}

struct SignatureElement {
    editor: Entity<SignatureEditor>,
}

impl SignatureElement {
    fn new(editor: Entity<SignatureEditor>) -> Self {
        SignatureElement { editor }
    }
}

impl Element for SignatureElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<Rc<SignatureLayout>>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _id: Option<&GlobalElementId>, _inspector_id: Option<&InspectorElementId>, window: &mut Window, _cx: &mut App) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let editor = self.editor.clone();
        let id = window.request_measured_layout(style, move |known, available, window, cx| {
            let width = known.width.unwrap_or(match available.width {
                AvailableSpace::Definite(w) => w,
                _ => px(600.),
            });
            editor.update(cx, |this, _| {
                let layout = this.layout_for(width, window);
                size(width, layout.height.max(this.min_height))
            })
        });
        (id, ())
    }

    fn prepaint(&mut self, _id: Option<&GlobalElementId>, _inspector_id: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _request_layout: &mut Self::RequestLayoutState, window: &mut Window, cx: &mut App) -> Self::PrepaintState {
        Some(self.editor.update(cx, |this, _| this.layout_for(bounds.size.width, window)))
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(layout) = prepaint.clone() else { return };
        let entity = self.editor.clone();
        let (focus, theme, selection, caret_visible, autoscroll, scroll) = {
            let this = entity.read(cx);
            (this.focus_handle.clone(), this.theme_for(window), this.edit.selection(), this.caret_visible, this.autoscroll, this.scroll_handle.clone())
        };
        let focused = focus.is_focused(window);
        window.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);
        let origin = bounds.origin;
        let selection_color = if focused { theme.selection } else { theme.selection_inactive };

        paint_table_cells(&layout.cells, origin, theme.border_strong, window);
        paint_text_backgrounds(&layout, origin, window, cx);

        let (from, to) = (selection.from(), selection.to());
        if from != to {
            paint_selection(&layout, origin, from, to, selection_color, window);
        }

        paint_items(&layout, origin, &theme, window, cx);
        for marker in &layout.markers {
            let _ = marker.line.paint(origin + marker.at, marker.line_height, TextAlign::Left, None, window, cx);
        }
        if let Some((lines, at, _)) = &layout.placeholder {
            let mut y = px(0.);
            for line in lines {
                let _ = line.paint(origin + *at + point(px(0.), y), px(DEFAULT_LINE_HEIGHT), TextAlign::Left, None, window, cx);
                y += px(DEFAULT_LINE_HEIGHT);
            }
        }
        if focused && caret_visible {
            if let Some(c) = layout.caret_bounds(selection.head) {
                let color = theme.ink;
                let rect = Bounds::new(origin + c.origin, size(px(CARET_WIDTH), c.size.height));
                window.paint_quad(fill(rect, color));
            }
        }

        if autoscroll {
            if let (Some(handle), Some(c)) = (scroll, layout.caret_bounds(selection.head)) {
                let view = handle.bounds();
                if view.size.height > px(0.) {
                    let (top, bottom) = (origin.y + c.origin.y, origin.y + c.origin.y + c.size.height);
                    let mut offset = handle.offset();
                    let max = handle.max_offset();
                    if bottom > view.origin.y + view.size.height {
                        offset.y -= bottom - (view.origin.y + view.size.height);
                    } else if top < view.origin.y {
                        offset.y += view.origin.y - top;
                    }
                    offset.y = offset.y.min(px(0.)).max(-max.y);
                    if offset != handle.offset() {
                        handle.set_offset(offset);
                        window.refresh();
                    }
                }
            }
        }

        entity.update(cx, |this, _| {
            this.last_bounds = Some(bounds);
            this.autoscroll = false;
        });
    }
}

fn paint_table_cells(cells: &[Bounds<Pixels>], origin: Point<Pixels>, color: Hsla, window: &mut Window) {
    for cell in cells {
        let b = Bounds::new(origin + cell.origin, cell.size);
        window.paint_quad(fill(Bounds::new(b.origin, size(b.size.width, px(1.))), color));
        window.paint_quad(fill(Bounds::new(point(b.origin.x, b.origin.y + b.size.height - px(1.)), size(b.size.width, px(1.))), color));
        window.paint_quad(fill(Bounds::new(b.origin, size(px(1.), b.size.height)), color));
        window.paint_quad(fill(Bounds::new(point(b.origin.x + b.size.width - px(1.), b.origin.y), size(px(1.), b.size.height)), color));
    }
}

fn paint_selection(layout: &SignatureLayout, origin: Point<Pixels>, from: usize, to: usize, color: Hsla, window: &mut Window) {
    for item in &layout.items {
        if let LayoutItem::Text(t) = item {
            let box_start = t.global_start;
            let box_end = t.global_start + t.text.len();
            if to <= box_start || from >= box_end {
                continue;
            }
            for row in &t.rows {
                let row_start = box_start + row.start;
                let row_end = box_start + row.end;
                if to <= row_start || from >= row_end {
                    continue;
                }
                let local_from = from.saturating_sub(box_start).clamp(row.start, row.end);
                let local_to = to.saturating_sub(box_start).clamp(row.start, row.end);
                if local_to <= local_from {
                    continue;
                }
                let x0 = t.x_for(row, local_from);
                let x1 = t.x_for(row, local_to);
                if x1 > x0 {
                    let rect = Bounds::new(origin + point(x0, t.origin.y + row.y), size(x1 - x0, t.line_height));
                    window.paint_quad(fill(rect, color));
                }
            }
        }
    }
}

fn paint_text_backgrounds(layout: &SignatureLayout, origin: Point<Pixels>, window: &mut Window, cx: &mut App) {
    for item in &layout.items {
        match item {
            LayoutItem::Text(t) => {
                let _ = t.line.paint_background(origin + t.origin, t.line_height, t.align, None, window, cx);
            }
            LayoutItem::Background { bounds, color } => {
                window.paint_quad(fill(Bounds::new(origin + bounds.origin, bounds.size), *color));
            }
            _ => {}
        }
    }
}

fn paint_items(layout: &SignatureLayout, origin: Point<Pixels>, theme: &EditorTheme, window: &mut Window, cx: &mut App) {
    for item in &layout.items {
        match item {
            LayoutItem::Text(t) => {
                let _ = t.line.paint(origin + t.origin, t.line_height, t.align, None, window, cx);
            }
            LayoutItem::Image(img) => {
                let bounds = Bounds::new(origin + img.origin, img.size);
                paint_image_source(bounds, &img.source, window, cx);
                if img.source.is_none() {
                    paint_missing_frame(bounds, theme, &img.alt, window, cx);
                }
            }
            LayoutItem::Missing(m) => {
                let bounds = Bounds::new(origin + m.origin, m.size);
                paint_missing_frame(bounds, theme, "", window, cx);
                let mut y = px(0.);
                for line in &m.lines {
                    let _ = line.paint(origin + m.origin + point(px(6.), px(6.) + y), m.line_height, TextAlign::Left, None, window, cx);
                    y += m.line_height;
                }
            }
            LayoutItem::Background { .. } => {}
        }
    }
}

fn paint_image_source(bounds: Bounds<Pixels>, source: &Option<(ImageMime, Vec<u8>)>, window: &mut Window, cx: &mut App) {
    let Some((mime, bytes)) = source else { return };
    let format = match mime {
        ImageMime::Png => ImageFormat::Png,
        ImageMime::Jpeg => ImageFormat::Jpeg,
    };
    let image = Arc::new(Image::from_bytes(format, bytes.clone()));
    if let Some(render) = image.use_render_image(window, cx) {
        let _ = window.paint_image(bounds, bounds, Corners::default(), render, 0, false);
    }
}

fn paint_missing_frame(bounds: Bounds<Pixels>, theme: &EditorTheme, _alt: &str, window: &mut Window, cx: &mut App) {
    let _ = cx;
    window.paint_quad(fill(bounds, theme.selection_inactive));
    paint_table_cells(&[Bounds::new(bounds.origin, bounds.size)], point(px(0.), px(0.)), theme.border_strong, window);
}


// ---------------------------------------------------------------------------------------------
// Standalone block layout (compose window)

/// 写信正文的整块排版：按宽度布局一段规范签名 HTML，返回高度与按给定原点绘制的闭包。
/// 函数签名与设计中的 `BlockPainter` 一致；解析失败或空内容返回 0 高度。
pub(crate) fn layout_html_block(
    html: &str,
    width: Pixels,
    theme: EditorTheme,
    window: &mut Window,
) -> (Pixels, Box<dyn Fn(Point<Pixels>, &mut Window, &mut App)>) {
    let doc = match SignatureDocument::from_html(html) {
        Ok(doc) if !doc.blocks.is_empty() => doc,
        _ => return (px(0.), Box::new(|_: Point<Pixels>, _: &mut Window, _: &mut App| {})),
    };
    let edit = SignatureEdit::new(doc);
    let layout = Rc::new(SignatureLayout::build(&edit, width, theme, None, None, window));
    let height = layout.height;
    let paint_layout = layout.clone();
    let paint = move |origin: Point<Pixels>, window: &mut Window, cx: &mut App| {
        paint_table_cells(&paint_layout.cells, origin, theme.border_strong, window);
        paint_text_backgrounds(&paint_layout, origin, window, cx);
        paint_items(&paint_layout, origin, &theme, window, cx);
        for marker in &paint_layout.markers {
            let _ = marker.line.paint(origin + marker.at, marker.line_height, TextAlign::Left, None, window, cx);
        }
    };
    (height, Box::new(paint))
}

// ---------------------------------------------------------------------------------------------
// Read-only preview (compose window)

pub(crate) struct SignaturePreview {
    edit: SignatureEdit,
    theme: Option<EditorTheme>,
    layout_cache: Option<(LayoutKey, Rc<SignatureLayout>)>,
}

impl SignaturePreview {
    pub(crate) fn new(doc: SignatureDocument, cx: &mut Context<Self>) -> Self {
        let _ = cx;
        SignaturePreview { edit: SignatureEdit::new(doc), theme: None, layout_cache: None }
    }

    pub(crate) fn set_document(&mut self, doc: SignatureDocument, cx: &mut Context<Self>) {
        self.edit.set_document(doc);
        self.layout_cache = None;
        cx.notify();
    }

    pub(crate) fn set_theme(&mut self, theme: Option<EditorTheme>, cx: &mut Context<Self>) {
        self.theme = theme;
        self.layout_cache = None;
        cx.notify();
    }

    fn theme_for(&self, window: &Window) -> EditorTheme {
        self.theme.unwrap_or_else(|| match window.appearance() {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => EditorTheme::dark(),
            _ => EditorTheme::light(),
        })
    }

    fn layout_for(&mut self, width: Pixels, window: &mut Window) -> Rc<SignatureLayout> {
        let key = LayoutKey { version: self.edit.version(), width, marked: None, theme: self.theme_for(window), placeholder: false };
        if let Some((k, layout)) = &self.layout_cache {
            if *k == key {
                return layout.clone();
            }
        }
        let layout = Rc::new(SignatureLayout::build(&self.edit, width, key.theme, None, None, window));
        self.layout_cache = Some((key, layout.clone()));
        layout
    }
}

impl Render for SignaturePreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().w_full().child(PreviewElement::new(cx.entity()))
    }
}

struct PreviewElement {
    preview: Entity<SignaturePreview>,
}

impl PreviewElement {
    fn new(preview: Entity<SignaturePreview>) -> Self {
        PreviewElement { preview }
    }
}

impl Element for PreviewElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<Rc<SignatureLayout>>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _id: Option<&GlobalElementId>, _inspector_id: Option<&InspectorElementId>, window: &mut Window, _cx: &mut App) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let preview = self.preview.clone();
        let id = window.request_measured_layout(style, move |known, available, window, cx| {
            let width = known.width.unwrap_or(match available.width {
                AvailableSpace::Definite(w) => w,
                _ => px(600.),
            });
            preview.update(cx, |this, _| {
                let layout = this.layout_for(width, window);
                size(width, layout.height)
            })
        });
        (id, ())
    }

    fn prepaint(&mut self, _id: Option<&GlobalElementId>, _inspector_id: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _request_layout: &mut Self::RequestLayoutState, window: &mut Window, cx: &mut App) -> Self::PrepaintState {
        Some(self.preview.update(cx, |this, _| this.layout_for(bounds.size.width, window)))
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(layout) = prepaint.clone() else { return };
        let theme = self.preview.read(cx).theme_for(window);
        let origin = bounds.origin;
        paint_table_cells(&layout.cells, origin, theme.border_strong, window);
        paint_text_backgrounds(&layout, origin, window, cx);
        paint_items(&layout, origin, &theme, window, cx);
        for marker in &layout.markers {
            let _ = marker.line.paint(origin + marker.at, marker.line_height, TextAlign::Left, None, window, cx);
        }
    }
}
